use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::ErrorKind;
use std::io::{BufWriter, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};

use crate::contracts::{
    DiagnosticsReport, ExportRange, LogError, LogQuery, LogRecord, RunInfo, now_micros,
    safe_version, time_to_micros,
};
use crate::crash;
use crate::database::Database;

const PAGE_LIMIT: u32 = 256;

struct Export {
    directory: PathBuf,
    directory_identity: Metadata,
    paths: Vec<(PathBuf, Metadata)>,
}

fn same_entry(current: &Metadata, original: &Metadata) -> bool {
    if current.file_type() != original.file_type() {
        return false;
    }
    #[cfg(unix)]
    return (current.dev(), current.ino()) == (original.dev(), original.ino())
        && current.created().ok() == original.created().ok();
    #[cfg(windows)]
    return current.creation_time() == original.creation_time();
    #[cfg(not(any(unix, windows)))]
    return current
        .created()
        .ok()
        .zip(original.created().ok())
        .is_some_and(|(current, original)| current == original);
}

impl Export {
    fn verify_directory(&self) -> Result<(), LogError> {
        let current = fs::symlink_metadata(&self.directory).map_err(|_| LogError::Export)?;
        if same_entry(&current, &self.directory_identity) {
            Ok(())
        } else {
            Err(LogError::Export)
        }
    }

    fn cleanup(&self) -> Result<(), LogError> {
        self.verify_directory()?;
        let mut result = Ok(());
        for (path, original) in &self.paths {
            match fs::symlink_metadata(path) {
                Ok(current) if same_entry(&current, original) => {
                    if fs::remove_file(path).is_err() {
                        result = Err(LogError::Export);
                    }
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Ok(_) | Err(_) => result = Err(LogError::Export),
            }
        }
        if fs::remove_dir(&self.directory).is_err() {
            result = Err(LogError::Export);
        }
        result
    }
    fn new(destination: &Path, id: &str) -> Result<Self, LogError> {
        if !crash::valid_run_id(id)
            || !fs::symlink_metadata(destination).is_ok_and(|metadata| metadata.is_dir())
        {
            return Err(LogError::Export);
        }
        let directory = destination
            .canonicalize()
            .map_err(|_| LogError::Export)?
            .join(format!("openflow-diagnostics-{id}"));
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        builder.create(&directory).map_err(|_| LogError::Export)?;
        let directory_identity = fs::symlink_metadata(&directory).map_err(|_| LogError::Export)?;
        if !directory_identity.is_dir() {
            return Err(LogError::Export);
        }
        Ok(Self {
            directory,
            directory_identity,
            paths: Vec::new(),
        })
    }

    fn create(&mut self, name: &str) -> Result<BufWriter<File>, LogError> {
        self.verify_directory()?;
        let path = self.directory.join(name);
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        options.mode(0o600);
        let file = options.open(&path).map_err(|_| LogError::Export)?;
        let identity = file.metadata().map_err(|_| LogError::Export)?;
        self.paths.push((path, identity));
        Ok(BufWriter::new(file))
    }

    fn verify_files(&self) -> Result<(), LogError> {
        self.verify_directory()?;
        for (path, original) in &self.paths {
            let current = fs::symlink_metadata(path).map_err(|_| LogError::Export)?;
            if !same_entry(&current, original) {
                return Err(LogError::Export);
            }
        }
        Ok(())
    }
}

pub(crate) fn export(
    reader: &Database,
    log_directory: &Path,
    range: &ExportRange,
    destination: &Path,
    id: &str,
) -> Result<DiagnosticsReport, LogError> {
    let mut output = Export::new(destination, id)?;
    let result = write_bundle(&mut output, reader, log_directory, range);
    match result.and_then(|record_count| output.verify_files().map(|()| record_count)) {
        Ok(record_count) => Ok(DiagnosticsReport {
            directory: output.directory,
            record_count,
            files: output.paths.into_iter().map(|(path, _)| path).collect(),
        }),
        Err(error) => {
            output.cleanup()?;
            Err(error)
        }
    }
}

fn write_bundle(
    output: &mut Export,
    reader: &Database,
    log_directory: &Path,
    range: &ExportRange,
) -> Result<u64, LogError> {
    let export_started = now_micros();
    let highest_id = reader.max_record_id().map_err(|_| LogError::Export)?;
    let mut logs = output.create("logs.jsonl")?;
    let mut query = match range {
        ExportRange::Since(since) => LogQuery::new().with_from(*since),
        ExportRange::Run(run_id) => LogQuery::new().with_run_id(run_id),
    }
    .with_limit(PAGE_LIMIT)
    .with_newest_first(false);
    query.to_id = highest_id;
    let mut record_count = 0u64;
    if highest_id.is_some() {
        loop {
            let page = reader.query(&query).map_err(|_| LogError::Export)?;
            for record in page.records() {
                write_json(&mut logs, &record_json(record))?;
                write_bytes(&mut logs, b"\n")?;
                record_count = record_count.saturating_add(1);
            }
            match page.next_cursor() {
                Some(cursor) => query = query.with_cursor(cursor),
                None => break,
            }
        }
    }
    logs.flush().map_err(|_| LogError::Export)?;
    let mut runs = output.create("runs.json")?;
    write_bytes(&mut runs, b"[")?;
    let mut after: Option<String> = None;
    loop {
        let page = reader
            .runs(range, after.as_deref(), PAGE_LIMIT as usize, export_started)
            .map_err(|_| LogError::Export)?;
        if page.is_empty() {
            break;
        }
        for run in page {
            if after.is_some() {
                write_bytes(&mut runs, b",")?;
            }
            let run = safe_run(run)?;
            write_json(&mut runs, &run_json(&run))?;
            if let Some(observed) = run.panic_observed_at
                && matches_range(range, observed)
                && crash::has_report(log_directory, &run.run_id)
            {
                let mut report = output.create(&format!("crash-{}.txt", run.run_id))?;
                write_bytes(&mut report, crash::report_text(&run, observed).as_bytes())?;
                report.flush().map_err(|_| LogError::Export)?;
            }
            after = Some(run.run_id);
        }
    }
    write_bytes(&mut runs, b"]\n")?;
    runs.flush().map_err(|_| LogError::Export)?;
    let mut system = output.create("system.json")?;
    write_json(
        &mut system,
        &json!({"format_version": 1, "os": std::env::consts::OS, "arch": std::env::consts::ARCH}),
    )?;
    system.flush().map_err(|_| LogError::Export)?;
    Ok(record_count)
}

fn matches_range(range: &ExportRange, observed: i64) -> bool {
    match range {
        ExportRange::Since(since) => observed >= time_to_micros(*since),
        ExportRange::Run(_) => true,
    }
}

fn write_bytes(writer: &mut impl Write, bytes: &[u8]) -> Result<(), LogError> {
    writer.write_all(bytes).map_err(|_| LogError::Export)
}

fn write_json(writer: &mut impl Write, value: &impl Serialize) -> Result<(), LogError> {
    serde_json::to_writer(writer, value).map_err(|_| LogError::Export)
}

fn record_json(record: &LogRecord) -> Value {
    json!({
        "id": record.id(),
        "ts": time_to_micros(record.time()),
        "level": record.level().as_str(),
        "target": record.target(),
        "message": record.message(),
        "fields": record.fields(),
        "spans": record.spans(),
        "run_id": record.run_id(),
        "task_id": record.task_id(),
        "session_id": record.session_id(),
        "project_id": record.project_id(),
    })
}

fn safe_run(mut run: RunInfo) -> Result<RunInfo, LogError> {
    if !crash::valid_run_id(&run.run_id) {
        return Err(LogError::Export);
    }
    run.version = safe_version(&run.version);
    if !["macos", "windows", "linux"].contains(&run.os.as_str()) {
        run.os = "unknown".into();
    }
    if !["x86", "x86_64", "arm", "aarch64"].contains(&run.arch.as_str()) {
        run.arch = "unknown".into();
    }
    if run
        .gpu_backend
        .as_deref()
        .is_some_and(|backend| !["metal", "vulkan", "dx12"].contains(&backend))
    {
        run.gpu_backend = None;
    }
    Ok(run)
}

fn run_json(run: &RunInfo) -> Value {
    json!({
        "run_id": run.run_id,
        "started_at": run.started_at,
        "ended_at": run.ended_at,
        "heartbeat": run.heartbeat,
        "panic_observed_at": run.panic_observed_at,
        "version": run.version,
        "os": run.os,
        "arch": run.arch,
        "gpu_backend": run.gpu_backend,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collision_and_cleanup_preserve_foreign_files() -> Result<(), Box<dyn std::error::Error>> {
        let directory = std::env::temp_dir().join(format!(
            "openflow-export-test-{}-{}",
            std::process::id(),
            now_micros()
        ));
        fs::create_dir(&directory)?;
        let id = "0123456789abcdef-0123456789abcdef";
        let mut first = Export::new(&directory, id)?;
        assert!(matches!(Export::new(&directory, id), Err(LogError::Export)));
        let foreign = first.directory.join("foreign.txt");
        fs::write(&foreign, b"foreign")?;
        drop(first.create("owned.txt")?);
        assert!(matches!(first.create("foreign.txt"), Err(LogError::Export)));
        assert_eq!(first.cleanup(), Err(LogError::Export));
        assert!(!first.directory.join("owned.txt").exists());
        assert_eq!(fs::read(&foreign)?, b"foreign");
        fs::remove_file(foreign)?;
        fs::remove_dir(&first.directory)?;
        fs::remove_dir(directory)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_preserves_files_replaced_at_previously_owned_paths()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = std::env::temp_dir().join(format!(
            "openflow-export-replaced-{}-{}",
            std::process::id(),
            now_micros()
        ));
        fs::create_dir(&directory)?;
        let mut export = Export::new(&directory, "0123456789abcdef-0123456789abcdef")?;
        drop(export.create("logs.jsonl")?);
        let original = export.directory.join("logs.jsonl");
        let moved = directory.join("original.jsonl");
        fs::rename(&original, &moved)?;
        fs::write(&original, b"replacement")?;
        assert_eq!(export.verify_files(), Err(LogError::Export));
        assert_eq!(export.cleanup(), Err(LogError::Export));
        assert_eq!(fs::read(&original)?, b"replacement");
        fs::remove_file(original)?;
        fs::remove_file(moved)?;
        fs::remove_dir(export.directory)?;
        fs::remove_dir(directory)?;
        Ok(())
    }
}
