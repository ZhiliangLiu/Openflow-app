use std::fs::{self, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::contracts::{RunInfo, safe_version};

const MESSAGE_LIMIT: usize = 2048;

static OBSERVED_PANIC: AtomicBool = AtomicBool::new(false);
static PANIC_DETAILS: Mutex<Option<PanicDetails>> = Mutex::new(None);

pub(crate) struct Observation {
    pub(crate) message: String,
    pub(crate) location: Option<String>,
}

struct PanicDetails {
    message: String,
    location: Option<String>,
}

pub(crate) fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let Ok(mut details) = PANIC_DETAILS.try_lock() else {
            OBSERVED_PANIC.store(true, Ordering::Release);
            return;
        };
        if details.is_none() {
            *details = Some(PanicDetails {
                message: panic_message(info),
                location: info.location().map(|location| {
                    format!(
                        "{}:{}:{}",
                        location.file(),
                        location.line(),
                        location.column()
                    )
                }),
            });
        }
        OBSERVED_PANIC.store(true, Ordering::Release);
    }));
}

fn panic_message(info: &PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    let text = if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_owned()
    };
    if text.chars().count() <= MESSAGE_LIMIT {
        return text;
    }
    text.chars().take(MESSAGE_LIMIT).collect()
}

pub(crate) fn take_observation() -> Option<Observation> {
    if !OBSERVED_PANIC.swap(false, Ordering::Acquire) {
        return None;
    }
    let details = PANIC_DETAILS
        .try_lock()
        .ok()
        .and_then(|mut slot| slot.take());
    let (message, location) = match details {
        Some(details) => (details.message, details.location),
        None => ("panic details were unavailable".to_owned(), None),
    };
    Some(Observation { message, location })
}

pub(crate) fn valid_run_id(run_id: &str) -> bool {
    let Some((left, right)) = run_id.split_once('-') else {
        return false;
    };
    [left, right]
        .into_iter()
        .all(|part| part.len() == 16 && part.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

pub(crate) fn report_path(directory: &Path, run_id: &str) -> PathBuf {
    directory.join(format!("crash-{run_id}.txt"))
}

pub(crate) fn has_report(directory: &Path, run_id: &str) -> bool {
    if !valid_run_id(run_id) {
        return false;
    }
    let Ok(metadata) = fs::symlink_metadata(report_path(directory, run_id)) else {
        return false;
    };
    #[cfg(unix)]
    if metadata.nlink() != 1 {
        return false;
    }
    metadata.is_file()
}

pub(crate) fn report_text(run: &RunInfo, observed_at: i64) -> String {
    let version = safe_version(&run.version);
    let os = match run.os.as_str() {
        "macos" | "windows" | "linux" => run.os.as_str(),
        _ => std::env::consts::OS,
    };
    let arch = match run.arch.as_str() {
        "x86" | "x86_64" | "arm" | "aarch64" => run.arch.as_str(),
        _ => std::env::consts::ARCH,
    };
    format!(
        "run_id={}\nversion={version}\nos={os}\narch={arch}\nobserved_at={observed_at}\n",
        run.run_id,
    )
}

pub(crate) fn write_report(directory: &Path, run: &RunInfo, observed_at: i64) -> io::Result<()> {
    if !valid_run_id(&run.run_id) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(report_path(directory, &run.run_id))?;
    file.write_all(report_text(run, observed_at).as_bytes())?;
    file.sync_data()
}

#[cfg(test)]
mod tests {
    use super::{has_report, report_path, valid_run_id, write_report};
    use crate::contracts::{RunInfo, now_micros};
    use std::{env, fs, process};

    #[test]
    fn report_identifiers_are_path_components() {
        assert!(valid_run_id("0123456789abcdef-fedcb98765432101"));
        assert!(!valid_run_id("../0123456789abcdef-0123456789abcdef"));
    }

    #[test]
    fn report_ignores_invalid_version_and_never_overwrites() -> std::io::Result<()> {
        let directory = env::temp_dir().join(format!(
            "openflow-logging-crash-{}-{}",
            process::id(),
            now_micros()
        ));
        fs::create_dir(&directory)?;
        let run = RunInfo {
            run_id: "0123456789abcdef-fedcb98765432101".to_owned(),
            started_at: 1,
            ended_at: None,
            heartbeat: Some(1),
            panic_observed_at: None,
            version: "PRIVATEPAYLOAD".to_owned(),
            os: "other\npayload".to_owned(),
            arch: "other\npayload".to_owned(),
            gpu_backend: None,
        };
        assert!(!has_report(&directory, &run.run_id));
        write_report(&directory, &run, 42)?;
        assert!(has_report(&directory, &run.run_id));
        let path = report_path(&directory, &run.run_id);
        let report = fs::read_to_string(&path)?;
        assert_eq!(
            report,
            format!(
                "run_id={}\nversion=unknown\nos={}\narch={}\nobserved_at=42\n",
                run.run_id,
                std::env::consts::OS,
                std::env::consts::ARCH,
            )
        );
        assert!(write_report(&directory, &run, 43).is_err());
        assert_eq!(fs::read_to_string(&path)?, report);
        #[cfg(unix)]
        {
            let other = directory.join("other.txt");
            fs::hard_link(&path, &other)?;
            assert!(!has_report(&directory, &run.run_id));
            fs::remove_file(other)?;
        }
        fs::remove_file(path)?;
        fs::remove_dir(directory)
    }
}
