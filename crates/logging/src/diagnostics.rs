use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::ErrorKind;
use std::io::{BufWriter, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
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
    return {
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        current.creation_time() != 0
            && current.creation_time() == original.creation_time()
            && (current.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0
            && current.file_attributes() == original.file_attributes()
            && current.last_write_time() >= original.last_write_time()
            && (!current.is_file() || current.file_size() >= original.file_size())
    };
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
    fn new(log_directory: &Path, id: &str) -> Result<Self, LogError> {
        if !crash::valid_run_id(id) {
            return Err(LogError::Export);
        }
        let exports = log_directory.join("exports");
        let mut exports_builder = DirBuilder::new();
        #[cfg(unix)]
        exports_builder.mode(0o700);
        match exports_builder.create(&exports) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return Err(LogError::Export),
        }
        let exports_metadata = fs::symlink_metadata(&exports).map_err(|_| LogError::Export)?;
        if !exports_metadata.is_dir() {
            return Err(LogError::Export);
        }
        #[cfg(unix)]
        if exports_metadata.permissions().mode() & 0o077 != 0 {
            return Err(LogError::Export);
        }
        let directory = exports.join(format!("openflow-diagnostics-{id}"));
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

#[cfg(test)]
pub(crate) fn export(
    reader: &Database,
    log_directory: &Path,
    range: &ExportRange,
    should_cancel: &dyn Fn() -> bool,
    id: &str,
) -> Result<DiagnosticsReport, LogError> {
    export_with_progress(reader, log_directory, range, should_cancel, id, &|_| {})
}

pub(crate) fn export_with_progress(
    reader: &Database,
    log_directory: &Path,
    range: &ExportRange,
    should_cancel: &dyn Fn() -> bool,
    id: &str,
    on_progress: &dyn Fn(f32),
) -> Result<DiagnosticsReport, LogError> {
    if range.from().is_none() && range.to().is_none() && range.run().is_none() {
        return Err(LogError::Export);
    }
    on_progress(0.);
    let mut output = Export::new(log_directory, id)?;
    let result = write_bundle(
        &mut output,
        reader,
        log_directory,
        range,
        should_cancel,
        on_progress,
    )
    .and_then(|(record_count, truncated)| {
        output.verify_files().map(|()| (record_count, truncated))
    });
    match result {
        Ok((record_count, truncated)) => {
            on_progress(1.);
            Ok(DiagnosticsReport {
                directory: output.directory,
                record_count,
                truncated,
                files: output.paths.into_iter().map(|(path, _)| path).collect(),
            })
        }
        Err(LogError::ExportCancelled) => match output.cleanup() {
            Ok(()) | Err(_) => Err(LogError::ExportCancelled),
        },
        Err(error) => {
            output.cleanup()?;
            Err(error)
        }
    }
}

fn check_cancel(should_cancel: &dyn Fn() -> bool) -> Result<(), LogError> {
    if should_cancel() {
        Err(LogError::ExportCancelled)
    } else {
        Ok(())
    }
}

fn log_progress(written: u64, target: u64) -> f32 {
    if target == 0 {
        return 0.85;
    }
    let ratio = (written.min(target) as f32) / (target as f32);
    0.05 + 0.8 * ratio
}

fn write_bundle(
    output: &mut Export,
    reader: &Database,
    log_directory: &Path,
    range: &ExportRange,
    should_cancel: &dyn Fn() -> bool,
    on_progress: &dyn Fn(f32),
) -> Result<(u64, bool), LogError> {
    let export_started = now_micros();
    let highest_id = reader.max_record_id().map_err(|_| LogError::Export)?;
    let mut query = LogQuery::new()
        .with_limit(PAGE_LIMIT)
        .with_newest_first(false);
    if let Some(from) = range.from() {
        query = query.with_from(from);
    }
    if let Some(to) = range.to() {
        query = query.with_to(to);
    }
    if let Some(run_id) = range.run() {
        query = query.with_run_id(run_id);
    }
    query.to_id = highest_id;
    let mut truncated = false;
    let target_records = if highest_id.is_some() {
        let total = reader.count(&query).map_err(|_| LogError::Export)?;
        if total > range.max_records() {
            let offset = range.max_records().saturating_sub(1);
            if let Some(lower) = reader
                .id_at_offset(&query, offset)
                .map_err(|_| LogError::Export)?
            {
                query = query.with_cursor(lower.saturating_sub(1));
                truncated = true;
            }
        }
        total.min(range.max_records())
    } else {
        0
    };
    on_progress(0.05);
    check_cancel(should_cancel)?;
    let mut logs = output.create("logs.jsonl")?;
    let mut record_count = 0u64;
    if highest_id.is_some() {
        loop {
            check_cancel(should_cancel)?;
            let page = reader.query(&query).map_err(|_| LogError::Export)?;
            for record in page.records() {
                write_json(&mut logs, &record_json(record))?;
                write_bytes(&mut logs, b"\n")?;
                record_count = record_count.saturating_add(1);
            }
            on_progress(log_progress(record_count, target_records));
            match page.next_cursor() {
                Some(cursor) => query = query.with_cursor(cursor),
                None => break,
            }
        }
    }
    logs.flush().map_err(|_| LogError::Export)?;
    on_progress(0.85);
    check_cancel(should_cancel)?;
    let mut runs = output.create("runs.json")?;
    write_bytes(&mut runs, b"[")?;
    let mut after: Option<String> = None;
    loop {
        check_cancel(should_cancel)?;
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
                check_cancel(should_cancel)?;
                let mut report = output.create(&format!("crash-{}.txt", run.run_id))?;
                write_bytes(&mut report, crash::report_text(&run, observed).as_bytes())?;
                report.flush().map_err(|_| LogError::Export)?;
            }
            after = Some(run.run_id);
        }
    }
    write_bytes(&mut runs, b"]\n")?;
    runs.flush().map_err(|_| LogError::Export)?;
    on_progress(0.95);
    check_cancel(should_cancel)?;
    let mut system = output.create("system.json")?;
    write_json(
        &mut system,
        &json!({"format_version": 1, "os": std::env::consts::OS, "arch": std::env::consts::ARCH}),
    )?;
    system.flush().map_err(|_| LogError::Export)?;
    Ok((record_count, truncated))
}

fn matches_range(range: &ExportRange, observed: i64) -> bool {
    range
        .from()
        .is_none_or(|from| observed >= time_to_micros(from))
        && range.to().is_none_or(|to| observed <= time_to_micros(to))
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
    use std::io::Read;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant, SystemTime};

    use tracing::Level;

    use super::*;

    const RUN_ID: &str = "0123456789abcdef-0123456789abcdef";
    const THRESHOLD_BYTES: u64 = 480_000_000;
    const THRESHOLD_BATCH: u64 = 500;
    const THRESHOLD_MESSAGE: &str = "logging.threshold";
    const THRESHOLD_BASELINE: &str = "logs.db.baseline";
    const THRESHOLD_FIELDS: [&str; 8] = [
        "attempt",
        "bytes",
        "count",
        "duration_ms",
        "duration_us",
        "elapsed_ms",
        "elapsed_us",
        "retry_count",
    ];
    const CANCEL_DELAY: Duration = Duration::from_secs(1);
    const CANCEL_TARGET: Duration = Duration::from_secs(2);

    fn test_directory(name: &str) -> PathBuf {
        std::env::temp_dir()
            .canonicalize()
            .expect("temporary root")
            .join(format!(
                "openflow-diagnostics-{name}-{}-{}",
                std::process::id(),
                now_micros()
            ))
    }

    fn run_info() -> RunInfo {
        RunInfo {
            run_id: RUN_ID.to_owned(),
            started_at: 1,
            ended_at: None,
            heartbeat: Some(1),
            panic_observed_at: None,
            version: "1.0.0".to_owned(),
            os: "macos".to_owned(),
            arch: "x86_64".to_owned(),
            gpu_backend: None,
        }
    }

    fn record_at(seconds: u64, message: impl Into<String>) -> Arc<LogRecord> {
        Arc::new(LogRecord {
            id: None,
            time: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
            level: Level::INFO,
            target: "test".to_owned(),
            message: message.into(),
            fields: Vec::new(),
            spans: Vec::new(),
            run_id: RUN_ID.to_owned(),
            task_id: None,
            session_id: None,
            project_id: None,
        })
    }

    fn record(message: impl Into<String>) -> Arc<LogRecord> {
        record_at(1, message)
    }

    fn seed(directory: &Path, count: usize) -> Result<Database, LogError> {
        fs::create_dir(directory).map_err(|_| LogError::Directory)?;
        let mut database =
            crate::database::open_writer(&directory.join("logs.db")).map_err(LogError::from)?;
        database.insert_run(&run_info()).map_err(LogError::from)?;
        let records = (0..count)
            .map(|index| record(format!("record-{index}")))
            .collect::<Vec<_>>();
        database.write_batch(&records).map_err(LogError::from)?;
        Ok(database)
    }

    fn cleanup(report: &DiagnosticsReport, directory: &Path) -> std::io::Result<()> {
        fs::remove_dir_all(report.directory())?;
        fs::remove_dir(directory.join("exports"))?;
        fs::remove_dir_all(directory)
    }

    #[test]
    fn log_progress_stays_inside_the_logs_band() {
        assert_eq!(log_progress(0, 0), 0.85);
        assert!((log_progress(2, 2) - 0.85).abs() < 1e-6);
        assert!((log_progress(1, 2) - 0.45).abs() < 1e-6);
        assert!((log_progress(4, 2) - 0.85).abs() < 1e-6);
        assert!(log_progress(1, 4) > 0.05);
    }

    #[test]
    fn export_reports_progress_from_start_to_finish() -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory("progress");
        let database = seed(&directory, 5)?;
        let progress = std::sync::Mutex::new(Vec::new());
        let report = export_with_progress(
            &database,
            &directory,
            &ExportRange::new().with_run(RUN_ID),
            &|| false,
            RUN_ID,
            &|value| {
                progress
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .push(value)
            },
        )?;
        assert_eq!(report.record_count(), 5);
        let progress = progress
            .into_inner()
            .unwrap_or_else(|error| error.into_inner());
        assert_eq!(progress.first(), Some(&0.));
        assert_eq!(progress.last(), Some(&1.));
        assert!(progress.windows(2).all(|pair| pair[0] <= pair[1]));
        fs::remove_dir_all(report.directory())?;
        fs::remove_dir(directory.join("exports"))?;
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn export_is_created_under_exports_directory() -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory("under-exports");
        let database = seed(&directory, 0)?;
        let report = export(
            &database,
            &directory,
            &ExportRange::new().with_run(RUN_ID),
            &|| false,
            RUN_ID,
        )?;
        assert_eq!(
            report.directory().parent(),
            Some(directory.join("exports").as_path())
        );
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(report.directory())?.permissions().mode() & 0o777,
            0o700
        );
        cleanup(&report, &directory)?;
        Ok(())
    }

    #[test]
    fn empty_range_is_rejected() -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory("empty-range");
        fs::create_dir(&directory)?;
        let database =
            crate::database::open_writer(&directory.join("logs.db")).map_err(LogError::from)?;
        assert!(matches!(
            export(
                &database,
                &directory,
                &ExportRange::new(),
                &|| false,
                RUN_ID
            ),
            Err(LogError::Export)
        ));
        assert!(!directory.join("exports").exists());
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn max_records_keeps_newest_and_marks_truncated() -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory("max-records");
        let database = seed(&directory, 10)?;
        let report = export(
            &database,
            &directory,
            &ExportRange::new().with_run(RUN_ID).with_max_records(3),
            &|| false,
            RUN_ID,
        )?;
        assert_eq!(report.record_count(), 3);
        assert!(report.truncated());
        let logs = fs::read_to_string(report.directory().join("logs.jsonl"))?;
        let messages = logs
            .lines()
            .map(|line| {
                serde_json::from_str::<Value>(line).expect("record json")["message"]
                    .as_str()
                    .expect("message")
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(messages, ["record-7", "record-8", "record-9"]);
        cleanup(&report, &directory)?;
        Ok(())
    }

    #[test]
    fn cancel_between_batches_cleans_up() -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory("cancel");
        let database = seed(&directory, 300)?;
        let calls = AtomicUsize::new(0);
        let result = export(
            &database,
            &directory,
            &ExportRange::new().with_run(RUN_ID),
            &|| calls.fetch_add(1, Ordering::SeqCst) >= 2,
            RUN_ID,
        );
        assert!(matches!(result, Err(LogError::ExportCancelled)));
        let exports = directory.join("exports");
        assert_eq!(fs::read_dir(&exports)?.count(), 0);
        fs::remove_dir(exports)?;
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn from_to_and_run_intersect() -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory("intersection");
        fs::create_dir(&directory)?;
        let mut database =
            crate::database::open_writer(&directory.join("logs.db")).map_err(LogError::from)?;
        database.insert_run(&run_info()).map_err(LogError::from)?;
        database
            .write_batch(&[
                record_at(1, "one"),
                record_at(2, "two"),
                record_at(3, "three"),
                record_at(4, "four"),
            ])
            .map_err(LogError::from)?;
        let from = SystemTime::UNIX_EPOCH + Duration::from_secs(2);
        let to = SystemTime::UNIX_EPOCH + Duration::from_secs(4);
        let report = export(
            &database,
            &directory,
            &ExportRange::new()
                .with_from(from)
                .with_to(to)
                .with_run(RUN_ID),
            &|| false,
            RUN_ID,
        )?;
        assert_eq!(report.record_count(), 3);
        let logs = fs::read_to_string(report.directory().join("logs.jsonl"))?;
        let messages = logs
            .lines()
            .map(|line| {
                serde_json::from_str::<Value>(line).expect("record json")["message"]
                    .as_str()
                    .expect("message")
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(messages, ["two", "three", "four"]);
        cleanup(&report, &directory)?;
        Ok(())
    }

    #[test]
    fn run_and_time_bounds_intersect_for_crash_report() -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory("crash-intersection");
        fs::create_dir(&directory)?;
        let mut database =
            crate::database::open_writer(&directory.join("logs.db")).map_err(LogError::from)?;
        let observed = time_to_micros(SystemTime::UNIX_EPOCH + Duration::from_secs(10));
        let mut run = run_info();
        run.panic_observed_at = Some(observed);
        database.insert_run(&run).map_err(LogError::from)?;
        crash::write_report(&directory, &run, observed)?;

        let outside = export(
            &database,
            &directory,
            &ExportRange::new()
                .with_run(RUN_ID)
                .with_from(SystemTime::UNIX_EPOCH + Duration::from_secs(20))
                .with_to(SystemTime::UNIX_EPOCH + Duration::from_secs(30)),
            &|| false,
            "0123456789abcdef-0123456789abcde1",
        )?;
        assert!(
            !outside
                .files()
                .iter()
                .any(|path| path.ends_with(format!("crash-{RUN_ID}.txt")))
        );

        let inside = export(
            &database,
            &directory,
            &ExportRange::new()
                .with_run(RUN_ID)
                .with_from(SystemTime::UNIX_EPOCH + Duration::from_secs(5))
                .with_to(SystemTime::UNIX_EPOCH + Duration::from_secs(15)),
            &|| false,
            "0123456789abcdef-0123456789abcde2",
        )?;
        assert!(
            inside
                .files()
                .iter()
                .any(|path| path.ends_with(format!("crash-{RUN_ID}.txt")))
        );

        fs::remove_dir_all(outside.directory())?;
        cleanup(&inside, &directory)?;
        Ok(())
    }

    #[test]
    fn existing_directory_is_not_overwritten() -> Result<(), Box<dyn std::error::Error>> {
        let directory = test_directory("existing");
        let database = seed(&directory, 0)?;
        let existing = directory
            .join("exports")
            .join(format!("openflow-diagnostics-{RUN_ID}"));
        fs::create_dir_all(&existing)?;
        fs::write(existing.join("foreign"), b"foreign")?;
        assert!(matches!(
            export(
                &database,
                &directory,
                &ExportRange::new().with_run(RUN_ID),
                &|| false,
                RUN_ID
            ),
            Err(LogError::Export)
        ));
        assert_eq!(fs::read(existing.join("foreign"))?, b"foreign");
        fs::remove_dir_all(directory)?;
        Ok(())
    }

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
        fs::remove_dir(directory.join("exports"))?;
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
        fs::remove_dir(directory.join("exports"))?;
        fs::remove_dir(directory)?;
        Ok(())
    }

    fn threshold_record(index: u64) -> Arc<LogRecord> {
        let value = format!("{index:019}");
        Arc::new(LogRecord {
            id: None,
            time: SystemTime::UNIX_EPOCH + Duration::from_micros(index),
            level: Level::INFO,
            target: "logging".to_owned(),
            message: THRESHOLD_MESSAGE.to_owned(),
            fields: THRESHOLD_FIELDS
                .iter()
                .map(|name| ((*name).to_owned(), value.clone()))
                .collect(),
            spans: Vec::new(),
            run_id: RUN_ID.to_owned(),
            task_id: None,
            session_id: None,
            project_id: None,
        })
    }

    fn threshold_same_bytes(left: &Path, right: &Path) -> std::io::Result<bool> {
        let mut left = fs::File::open(left)?;
        let mut right = fs::File::open(right)?;
        let mut left_buffer = [0u8; 64 * 1024];
        let mut right_buffer = [0u8; 64 * 1024];
        loop {
            let left_read = left.read(&mut left_buffer)?;
            let right_read = right.read(&mut right_buffer)?;
            if left_read != right_read || left_buffer[..left_read] != right_buffer[..right_read] {
                return Ok(false);
            }
            if left_read == 0 {
                return Ok(true);
            }
        }
    }

    fn threshold_directory_size(path: &Path) -> std::io::Result<u64> {
        let mut total = 0u64;
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let metadata = fs::symlink_metadata(entry.path())?;
            if metadata.is_file() {
                total += metadata.len();
            }
        }
        Ok(total)
    }

    fn threshold_build(
        directory: &Path,
        database_path: &Path,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut database = crate::database::open_writer(database_path).map_err(LogError::from)?;
        database.insert_run(&run_info()).map_err(LogError::from)?;
        let mut records_written = 0u64;
        let mut sizes = crate::database::file_sizes(database_path).map_err(LogError::from)?;
        while sizes.total() < THRESHOLD_BYTES {
            let records = (0..THRESHOLD_BATCH)
                .map(|offset| threshold_record(records_written + offset))
                .collect::<Vec<_>>();
            database.write_batch(&records).map_err(LogError::from)?;
            records_written += THRESHOLD_BATCH;
            sizes = crate::database::file_sizes(database_path).map_err(LogError::from)?;
        }
        println!(
            "phase=build records={records_written} database={} wal={} total={}",
            sizes.database(),
            sizes.wal(),
            sizes.total()
        );
        drop(database);
        let closed = crate::database::file_sizes(database_path).map_err(LogError::from)?;
        fs::copy(database_path, directory.join(THRESHOLD_BASELINE))?;
        println!(
            "phase=build closed database={} wal={}",
            closed.database(),
            closed.wal()
        );
        Ok(())
    }

    fn threshold_export(
        directory: &Path,
        database_path: &Path,
        max_records: Option<u64>,
        cancel: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let baseline = directory.join(THRESHOLD_BASELINE);
        assert!(
            threshold_same_bytes(database_path, &baseline)?,
            "database changed before the phase"
        );
        let reader = crate::database::open_reader(database_path).map_err(LogError::from)?;
        let mut range = ExportRange::new().with_run(RUN_ID);
        if let Some(max_records) = max_records {
            range = range.with_max_records(max_records);
        }
        let id = format!("{:016x}-{:016x}", now_micros() as u64, std::process::id());
        let started = Instant::now();
        let should_cancel = || cancel && started.elapsed() >= CANCEL_DELAY;
        let result = export(&reader, directory, &range, &should_cancel, &id);
        let elapsed = started.elapsed();
        assert!(
            threshold_same_bytes(database_path, &baseline)?,
            "database changed by the phase"
        );
        match result {
            Ok(report) => {
                assert!(!cancel, "export finished before cancellation");
                let export_bytes = threshold_directory_size(report.directory())?;
                println!(
                    "phase=export elapsed_s={:.3} records={} truncated={} export_bytes={export_bytes}",
                    elapsed.as_secs_f64(),
                    report.record_count(),
                    report.truncated()
                );
                assert!(report.record_count() <= range.max_records());
                assert!(!report.truncated() || report.record_count() == range.max_records());
            }
            Err(LogError::ExportCancelled) => {
                assert!(cancel, "export cancelled when it should not be");
                let response = elapsed.checked_sub(CANCEL_DELAY);
                println!(
                    "phase=cancel elapsed_s={:.3} response_s={:.3}",
                    elapsed.as_secs_f64(),
                    response.map_or(0.0, |response| response.as_secs_f64())
                );
                assert!(response.is_some_and(|response| response <= CANCEL_TARGET));
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    #[ignore]
    #[test]
    fn threshold_export_phase() -> Result<(), Box<dyn std::error::Error>> {
        let directory = PathBuf::from(
            std::env::var_os("OPENFLOW_LOG_THRESHOLD_DIR")
                .ok_or("OPENFLOW_LOG_THRESHOLD_DIR is required")?,
        );
        let phase = std::env::var("OPENFLOW_LOG_THRESHOLD_PHASE")
            .map_err(|_| "OPENFLOW_LOG_THRESHOLD_PHASE is required")?;
        let max_records = std::env::var("OPENFLOW_LOG_THRESHOLD_MAX")
            .ok()
            .map(|value| value.parse::<u64>())
            .transpose()?;
        fs::create_dir_all(&directory)?;
        let directory = directory.canonicalize()?;
        let database_path = directory.join("logs.db");
        match phase.as_str() {
            "build" => threshold_build(&directory, &database_path),
            "export" => threshold_export(&directory, &database_path, max_records, false),
            "cancel" => threshold_export(&directory, &database_path, max_records, true),
            _ => Err("unknown OPENFLOW_LOG_THRESHOLD_PHASE".into()),
        }
    }
}
