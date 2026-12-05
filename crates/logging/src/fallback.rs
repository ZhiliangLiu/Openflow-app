use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;

use crate::contracts::{LogRecord, time_to_micros};

#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

pub(crate) fn append(path: &Path, records: &[Arc<LogRecord>], limit: u64) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "fallback is not a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    options.mode(0o600);
    #[cfg(windows)]
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    let mut file = options.open(path)?;
    let opened = file.metadata()?;
    let current = fs::symlink_metadata(path)?;
    if !opened.is_file() || !current.is_file() {
        return Err(io::Error::from(ErrorKind::InvalidInput));
    }
    #[cfg(unix)]
    if opened.nlink() != 1 || (opened.dev(), opened.ino()) != (current.dev(), current.ino()) {
        return Err(io::Error::from(ErrorKind::InvalidInput));
    }
    file.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => io::Error::from(ErrorKind::WouldBlock),
        TryLockError::Error(error) => error,
    })?;
    let result = append_locked(&mut file, records, limit);
    file.unlock()?;
    result
}

fn append_locked(file: &mut File, records: &[Arc<LogRecord>], limit: u64) -> io::Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let mut bytes = Vec::new();
    let original_length = file.metadata()?.len();
    let complete_length = if original_length <= limit {
        complete_records_length(file, original_length)?
    } else {
        0
    };
    let mut final_length = complete_length;
    let mut replacing = false;
    for record in records {
        let mut line = encode_line(record)?;
        let line_length = line.len() as u64;
        if line_length > limit {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "fallback record exceeds its limit",
            ));
        }
        if line_length > limit.saturating_sub(final_length) {
            bytes.clear();
            final_length = 0;
            replacing = true;
        }
        final_length += line_length;
        bytes.append(&mut line);
    }
    let append_position = if replacing { 0 } else { complete_length };
    if append_position != original_length {
        file.set_len(append_position)?;
    }
    file.seek(SeekFrom::Start(append_position))?;
    if let Err(error) = file.write_all(&bytes) {
        file.set_len(append_position)?;
        return Err(error);
    }
    Ok(())
}

fn complete_records_length(file: &mut File, mut end: u64) -> io::Result<u64> {
    let mut chunk = [0; 4096];
    while end > 0 {
        let start = end.saturating_sub(chunk.len() as u64);
        let length = (end - start) as usize;
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut chunk[..length])?;
        if let Some(newline) = chunk[..length].iter().rposition(|byte| *byte == b'\n') {
            return Ok(start + newline as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

fn encode_line(record: &LogRecord) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(&json!({
        "ts": time_to_micros(record.time),
        "level": record.level.as_str(),
        "target": record.target,
        "message": record.message,
        "fields": record.fields,
        "spans": record.spans,
        "run_id": record.run_id,
        "task_id": record.task_id,
        "session_id": record.session_id,
        "project_id": record.project_id,
    }))?;
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;
    use tracing::Level;

    use crate::contracts::now_micros;

    fn sample(message: &str) -> Arc<LogRecord> {
        Arc::new(LogRecord {
            id: None,
            time: SystemTime::now(),
            level: Level::WARN,
            target: "test".to_owned(),
            message: message.to_owned(),
            fields: Vec::new(),
            spans: Vec::new(),
            run_id: "run".to_owned(),
            task_id: None,
            session_id: None,
            project_id: None,
        })
    }

    #[test]
    fn append_resets_before_overflow_and_rejects_oversize_records() -> io::Result<()> {
        let directory = std::env::temp_dir().join(format!(
            "openflow-logging-fallback-{}-{}",
            std::process::id(),
            now_micros()
        ));
        fs::create_dir(&directory)?;
        let path = directory.join("fallback.log");
        let limit = 512;
        append(
            &path,
            &[
                sample("initial entry"),
                sample("latest entry after overflow".repeat(8).as_str()),
            ],
            limit,
        )?;
        let saved = fs::read(&path)?;
        assert!(saved.len() <= limit as usize);
        let row: serde_json::Value = serde_json::from_slice(&saved)?;
        assert!(
            row.get("message")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|message| message.starts_with("latest entry"))
        );
        let error = append(&path, &[sample("x".repeat(limit as usize).as_str())], limit)
            .expect_err("oversize batch must fail");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(fs::read(&path)?, saved);
        fs::remove_dir_all(directory)
    }

    #[test]
    fn append_repairs_an_interrupted_tail_before_writing_new_records() -> io::Result<()> {
        let directory = std::env::temp_dir().join(format!(
            "openflow-logging-fallback-interrupted-{}-{}",
            std::process::id(),
            now_micros()
        ));
        fs::create_dir(&directory)?;
        let path = directory.join("fallback.log");
        let limit = 8192;
        append(&path, &[sample("complete")], limit)?;
        let complete = fs::read(&path)?;
        {
            let mut file = OpenOptions::new().append(true).open(&path)?;
            file.write_all(b"{\"message\":\"")?;
            file.write_all(&[b'x'; 5000])?;
        }
        append(&path, &[sample("next")], limit)?;
        let contents = fs::read_to_string(&path)?;
        assert!(contents.as_bytes().starts_with(&complete));
        let lines: Vec<serde_json::Value> = contents
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()?;
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines.last().and_then(|row| row.get("message")),
            Some(&json!("next"))
        );
        fs::remove_dir_all(directory)
    }

    #[cfg(unix)]
    #[test]
    fn fallback_refuses_symlink_and_hardlink_without_touching_target() -> io::Result<()> {
        let directory = std::env::temp_dir().join(format!(
            "openflow-logging-fallback-symlink-{}-{}",
            std::process::id(),
            now_micros()
        ));
        fs::create_dir(&directory)?;
        let target = directory.join("unrelated.txt");
        let path = directory.join("fallback.log");
        fs::write(&target, b"keep exactly")?;
        std::os::unix::fs::symlink(&target, &path)?;
        let error = append(&path, &[sample("log entry")], 512).expect_err("symlink must fail");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(fs::read(&target)?, b"keep exactly");
        fs::remove_file(&path)?;
        fs::hard_link(&target, &path)?;
        let error = append(&path, &[sample("log entry")], 512).expect_err("hardlink must fail");
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(fs::read(&target)?, b"keep exactly");
        fs::remove_dir_all(directory)
    }
}
