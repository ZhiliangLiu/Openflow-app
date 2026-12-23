use std::error::Error;
use std::fs::{self, DirBuilder};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use logging::{
    ExportRange, FilterSource, FlushOutcome, GpuBackend, Level, LogConfig, LogError, LogEvents,
    LogQuery, MaintenanceTrigger, RunExit, record_startup_failure,
};

const CHILD_MODE: &str = "OPENFLOW_LOG_TEST_MODE";
const CHILD_DIRECTORY: &str = "OPENFLOW_LOG_TEST_DIRECTORY";
const PRIVACY_MARKER: &str = "PRIVATE_PASSWORD_MARKER";
const TIMEOUT: Duration = Duration::from_secs(10);

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("openflow-logging-{}-{number}", std::process::id()));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("test directory cleanup failed: {}", error.kind());
        }
    }
}

fn child(mode: &str, directory: &Path) -> io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .args(["--exact", "logging::subprocess", "--nocapture"])
        .env_remove("OPENFLOW_LOG")
        .env(CHILD_MODE, mode)
        .env(CHILD_DIRECTORY, directory)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn child_with_env(mode: &str, directory: &Path, name: &str, value: &str) -> io::Result<Child> {
    Command::new(std::env::current_exe()?)
        .args(["--exact", "logging::subprocess", "--nocapture"])
        .env_remove("OPENFLOW_LOG")
        .env(CHILD_MODE, mode)
        .env(CHILD_DIRECTORY, directory)
        .env(name, value)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

fn await_child(mut child: Child) -> Result<(), Box<dyn Error>> {
    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            let output = child.wait_with_output()?;
            assert!(
                output.status.success(),
                "subprocess failed: {:?}: {}",
                output.stdout,
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(!String::from_utf8_lossy(&output.stderr).contains(PRIVACY_MARKER));
            return Ok(());
        }
        if start.elapsed() >= TIMEOUT {
            child.kill()?;
            child.wait()?;
            return Err("logging subprocess timed out".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn public_api_sanitizes_all_sinks_and_retains_query_fields() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("capture", &directory.0)?)
}

#[test]
fn bridge_conflict_preserves_tracing() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("bridge-conflict", &directory.0)?)
}

#[test]
fn global_subscriber_conflict_returns_already_initialized() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("subscriber-conflict", &directory.0)?)
}

#[test]
fn future_schema_preserves_database_and_uses_safe_fallback() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("fallback", &directory.0)?)
}

#[test]
fn competing_processes_query_and_maintain_one_database() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("seed", &directory.0)?)?;
    let first = child("write", &directory.0)?;
    let second = child("write", &directory.0)?;
    await_child(first)?;
    await_child(second)
}

#[test]
fn clean_shutdown_takes_precedence_over_a_recorded_panic() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("panic", &directory.0)?)?;
    await_child(child("previous", &directory.0)?)
}

#[test]
fn environment_filter_wins_and_pins_set_filter() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child_with_env(
        "filter-env",
        &directory.0,
        "OPENFLOW_LOG",
        "warn",
    )?)
}

#[test]
fn invalid_environment_filter_is_ignored() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child_with_env(
        "filter-invalid",
        &directory.0,
        "OPENFLOW_LOG",
        "bad!!",
    )?)
}

#[test]
fn invalid_events_fail_init_without_global_state() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("invalid-events", &directory.0)?)
}

#[test]
fn startup_failure_file_has_fixed_content() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("startup-failure", &directory.0)?)
}

#[cfg(unix)]
#[test]
fn startup_failure_rejects_links() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("startup-link", &directory.0)?)
}

#[test]
fn init_creates_missing_parent_directories() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("nested-directory", &directory.0)?)
}

#[test]
fn gpu_backend_reaches_diagnostics() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("gpu", &directory.0)?)
}

#[test]
fn export_goes_to_exports_directory_and_can_cancel() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("export-cancel", &directory.0)?)
}

#[test]
fn set_filter_applies_without_environment() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("filter-config", &directory.0)?)
}

#[test]
fn default_filter_drops_third_party_noise_and_keeps_warnings() -> Result<(), Box<dyn Error>> {
    let directory = TestDirectory::new()?;
    await_child(child("default-filter", &directory.0)?)
}

struct OtherLogger;

impl log::Log for OtherLogger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        false
    }
    fn log(&self, _: &log::Record<'_>) {}
    fn flush(&self) {}
}

#[test]
fn subprocess() -> Result<(), Box<dyn Error>> {
    let Ok(mode) = std::env::var(CHILD_MODE) else {
        return Ok(());
    };
    let directory =
        PathBuf::from(std::env::var_os(CHILD_DIRECTORY).ok_or("missing child directory")?);
    let mut config = LogConfig::new(&directory, "1.2.3").with_stderr(mode == "capture");
    if mode == "filter-env" {
        config = config.with_filter("debug");
    }
    if mode == "startup-link" {
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let foreign = directory.join("foreign.txt");
            fs::write(&foreign, b"foreign")?;
            let target = directory.join("openflow-startup-failure.txt");
            symlink(&foreign, &target)?;
            assert_eq!(
                record_startup_failure(&directory, "1.2.3", LogError::Directory),
                Err(LogError::Directory)
            );
            assert_eq!(fs::read(&foreign)?, b"foreign");
            fs::remove_file(&target)?;
            fs::hard_link(&foreign, &target)?;
            assert_eq!(
                record_startup_failure(&directory, "1.2.3", LogError::Directory),
                Err(LogError::Directory)
            );
            assert_eq!(fs::read(&foreign)?, b"foreign");
        }
        return Ok(());
    }
    if mode == "startup-failure" {
        let path = record_startup_failure(
            &directory,
            "1.2.3+PRIVATE_PASSWORD_MARKER",
            LogError::Directory,
        )?;
        let text = fs::read_to_string(&path)?;
        assert_eq!(text.lines().count(), 5);
        assert!(text.starts_with("version=1.2.3\n"));
        assert!(!text.contains(PRIVACY_MARKER));
        let path_text = directory.to_string_lossy();
        assert!(!text.contains(path_text.as_ref()));
        #[cfg(unix)]
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        let replaced = record_startup_failure(&directory, "2.0.0", LogError::Worker)?;
        assert_eq!(replaced, path);
        let updated = fs::read_to_string(&replaced)?;
        assert_eq!(updated.lines().count(), 5);
        assert!(updated.starts_with("version=2.0.0\n"));
        assert!(updated.contains(&format!("failure={}\n", LogError::Worker)));
        assert!(!updated.contains("version=1.2.3\n"));
        return Ok(());
    }
    if mode == "subscriber-conflict" {
        tracing::subscriber::set_global_default(tracing::subscriber::NoSubscriber::default())?;
        assert_eq!(
            logging::init(config).err(),
            Some(LogError::AlreadyInitialized)
        );
        assert!(!directory.join("logs.db").exists());
        return Ok(());
    }
    let old_database = if mode == "fallback" {
        let path = directory.join("logs.db");
        let connection = rusqlite::Connection::open(&path)?;
        connection.execute_batch("CREATE TABLE future (id INTEGER); PRAGMA user_version = 99;")?;
        connection.close().map_err(|(_, error)| error)?;
        Some(fs::read(path)?)
    } else {
        None
    };
    if mode == "invalid-events" {
        assert_eq!(
            logging::init(config.clone().with_events(LogEvents::new(&["Bad.name"]))).err(),
            Some(LogError::InvalidEvents)
        );
    }
    if mode == "nested-directory" {
        config = LogConfig::new(directory.join("missing-parent").join("logs"), "1.2.3");
    }
    if mode == "bridge-conflict" {
        log::set_logger(&OtherLogger)?;
    }
    if mode == "capture" {
        fs::write(directory.join("app.log"), b"legacy log")?;
        assert_eq!(
            logging::init(config.clone().with_retention_days(0)).err(),
            Some(LogError::InvalidRetention),
        );
    }
    let (logging, guard) = logging::init(config.clone())?;
    match mode.as_str() {
        "capture" => {
            assert_eq!(
                logging::init(config).err(),
                Some(LogError::AlreadyInitialized)
            );
            assert_eq!(
                logging.set_filter("broken=[a]"),
                Err(LogError::InvalidFilter)
            );
            assert_eq!(
                logging.set_retention_days(91),
                Err(LogError::InvalidRetention)
            );
            assert!(logging.status().latest_maintenance().is_some());
            let stream = logging.subscribe();
            let span = logging::info_span!(target: "app", "task", task_id = "task-1", password = PRIVACY_MARKER);
            let entered = span.enter();
            logging::info!(target: "app", state = "running", body = PRIVACY_MARKER, "{}", PRIVACY_MARKER);
            drop(entered);
            let record = stream.next_timeout(TIMEOUT).ok_or("missing live record")?;
            assert_eq!(record.task_id(), Some("task-1"));
            assert!(record.id().is_none());
            assert!(!format!("{record:?}").contains(PRIVACY_MARKER));
            logging.set_filter("error")?;
            logging::info!(target: "app", task_id = "filtered");
            assert!(stream.try_next().is_none());
            logging.set_filter("info")?;
            log::warn!(target: "third_party", "{PRIVACY_MARKER}");
            let external = stream
                .next_timeout(TIMEOUT)
                .ok_or("missing bridged record")?;
            assert!(!format!("{external:?}").contains(PRIVACY_MARKER));
            assert_eq!(logging.flush(TIMEOUT), FlushOutcome::Written);
            let page = logging.query(
                LogQuery::new()
                    .with_task_id("task-1")
                    .with_min_level(Level::INFO),
            )?;
            assert_eq!(page.records().len(), 1);
            assert!(
                page.records()
                    .first()
                    .and_then(|record| record.id())
                    .is_some()
            );
            for path in [
                logging.database_path().to_path_buf(),
                directory.join("logs.db-wal"),
            ] {
                let contents = fs::read(path)?;
                assert!(
                    !contents
                        .windows(PRIVACY_MARKER.len())
                        .any(|part| part == PRIVACY_MARKER.as_bytes())
                );
            }
            assert_eq!(
                logging.run_maintenance()?.trigger(),
                MaintenanceTrigger::Manual
            );
            assert_eq!(
                logging
                    .status()
                    .latest_maintenance()
                    .map(|report| report.trigger()),
                Some(MaintenanceTrigger::Manual)
            );
            let export = logging.export_diagnostics(
                ExportRange::new().with_run(logging.status().run_id()),
                &|| false,
            )?;
            assert_eq!(export.record_count(), 2);
            for file in export.files() {
                assert!(!fs::read_to_string(file)?.contains(PRIVACY_MARKER));
            }
            assert_eq!(fs::read(directory.join("app.log"))?, b"legacy log");
        }
        "bridge-conflict" => {
            assert!(logging.status().bridge_degraded());
            logging::warn!(target: "app", state = "running");
            assert_eq!(logging.flush(TIMEOUT), FlushOutcome::Written);
            assert_eq!(logging.query(LogQuery::new())?.records().len(), 1);
        }
        "fallback" => {
            logging::warn!(target: "app", state = "running", password = PRIVACY_MARKER);
            assert_eq!(logging.flush(TIMEOUT), FlushOutcome::Degraded);
            let fallback = fs::read_to_string(directory.join("fallback.log"))?;
            assert!(!fallback.is_empty());
            assert!(!fallback.contains(PRIVACY_MARKER));
            assert_eq!(Some(fs::read(logging.database_path())?), old_database);
        }
        "filter-env" => {
            assert_eq!(logging.status().filter_source(), FilterSource::Environment);
            assert_eq!(logging.set_filter("info"), Err(LogError::FilterPinned));
            logging::debug!(target: "app", state = "filtered");
            logging::warn!(target: "app", state = "kept");
            assert_eq!(logging.flush(TIMEOUT), FlushOutcome::Written);
            let page = logging.query(LogQuery::new().with_min_level(Level::DEBUG))?;
            assert_eq!(page.records().len(), 1);
            assert_eq!(
                page.records().first().map(|record| record.level()),
                Some(Level::WARN)
            );
        }
        "filter-config" => {
            assert_eq!(
                logging.status().filter_source(),
                FilterSource::Configuration
            );
            logging.set_filter("error")?;
            logging::warn!(target: "app", state = "filtered");
            logging.set_filter("debug")?;
            logging::debug!(target: "app", state = "kept");
            assert_eq!(logging.flush(TIMEOUT), FlushOutcome::Written);
            let page = logging.query(LogQuery::new().with_min_level(Level::DEBUG))?;
            assert_eq!(page.records().len(), 1);
            assert_eq!(
                page.records().first().map(|record| record.level()),
                Some(Level::DEBUG)
            );
        }
        "export-cancel" => {
            logging::warn!(target: "app", state = "running");
            assert_eq!(logging.flush(TIMEOUT), FlushOutcome::Written);
            let range = ExportRange::new().with_run(logging.status().run_id());
            let completed = logging.export_diagnostics(range.clone(), &|| false)?;
            let exports = directory.join("exports").canonicalize()?;
            assert_eq!(completed.directory().parent(), Some(exports.as_path()));
            assert_eq!(completed.record_count(), 1);
            let cancelled = logging.export_diagnostics(range, &|| true);
            assert!(matches!(cancelled, Err(LogError::ExportCancelled)));
            assert_eq!(fs::read_dir(&exports)?.count(), 1);
        }
        "default-filter" => {
            log::debug!(target: "naga::front::wgsl", "wgsl debug noise");
            log::info!(target: "wgpu_core::instance", "wgpu core info noise");
            log::debug!(target: "wgpu_hal::metal", "wgpu hal debug noise");
            log::debug!(target: "cranelift_codegen::context", "cranelift debug noise");
            log::info!(target: "cranelift_codegen::context", "cranelift info noise");
            logging::debug!(target: "h2::codec", "h2 debug noise");
            logging::info!(target: "h2::codec", "h2 info noise");
            log::warn!(target: "cranelift_codegen::context", "cranelift warning kept");
            logging::warn!(target: "h2::codec", "h2 warning kept");
            log::warn!(target: "naga::front::wgsl", "naga warning kept");
            log::warn!(target: "wgpu_core::instance", "wgpu core warning kept");
            log::warn!(target: "wgpu_hal::metal", "wgpu hal warning kept");
            logging::info!(target: "app", state = "running");
            logging::info!(target: "document::perf", state = "running");
            logging::info!(target: "node_graph", state = "running");
            logging::info!(target: "workspace", state = "running");
            logging::debug!(target: "app", state = "running");
            logging::debug!(target: "document::perf", state = "running");
            logging::debug!(target: "node_graph", state = "running");
            logging::debug!(target: "workspace", state = "running");
            assert_eq!(logging.flush(TIMEOUT), FlushOutcome::Written);
            let page = logging.query(LogQuery::new().with_min_level(Level::TRACE))?;
            let third_party: Vec<_> = page
                .records()
                .iter()
                .filter(|record| record.target() == "third_party")
                .collect();
            assert_eq!(third_party.len(), 5);
            assert!(
                third_party
                    .iter()
                    .all(|record| record.level() == Level::WARN)
            );
            let enabled_levels: &[Level] = if cfg!(debug_assertions) {
                &[Level::INFO, Level::DEBUG]
            } else {
                &[Level::INFO]
            };
            let modules = ["app", "document", "node_graph", "workspace"];
            for module in modules {
                for level in enabled_levels {
                    assert!(
                        page.records().iter().any(|record| {
                            record.level() == *level
                                && record.target() == module
                                && record
                                    .fields()
                                    .iter()
                                    .any(|(key, value)| key == "state" && value == "running")
                        }),
                        "missing {level} record for {module}"
                    );
                }
            }
            assert_eq!(
                page.records().len(),
                third_party.len() + modules.len() * enabled_levels.len()
            );
        }
        "filter-invalid" => {
            assert_eq!(
                logging.status().filter_source(),
                FilterSource::EnvironmentRejected
            );
            assert_eq!(logging.set_filter("info"), Ok(()));
            assert_eq!(
                logging.status().filter_source(),
                FilterSource::Configuration
            );
        }
        "invalid-events" => {}
        "gpu" => {
            logging.set_gpu_backend(GpuBackend::Dx12)?;
            let export = logging.export_diagnostics(
                ExportRange::new().with_run(logging.status().run_id()),
                &|| false,
            )?;
            let runs = export
                .files()
                .iter()
                .find(|path| path.ends_with("runs.json"))
                .ok_or("missing runs.json")?;
            assert!(fs::read_to_string(runs)?.contains("\"gpu_backend\":\"dx12\""));
        }
        "nested-directory" => {
            let nested = directory
                .join("missing-parent")
                .join("logs")
                .canonicalize()?;
            assert_eq!(logging.database_path().parent(), Some(nested.as_path()));
            #[cfg(unix)]
            assert_eq!(fs::metadata(&nested)?.permissions().mode() & 0o777, 0o700);
        }
        "seed" => {}
        "write" => {
            for _ in 0..64 {
                logging::warn!(target: "app", state = "running");
            }
            assert_ne!(logging.flush(TIMEOUT), FlushOutcome::TimedOut);
            assert!(!logging.query(LogQuery::new())?.records().is_empty());
            logging.run_maintenance()?;
        }
        "panic" => {
            assert!(std::panic::catch_unwind(|| panic!("{PRIVACY_MARKER}")).is_err());
            let started = Instant::now();
            while fs::read_dir(&directory)?
                .filter_map(Result::ok)
                .all(|file| !file.file_name().to_string_lossy().starts_with("crash-"))
            {
                if started.elapsed() >= TIMEOUT {
                    return Err("worker did not observe panic".into());
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        "previous" => {
            let previous = logging.previous_run().ok_or("previous run missing")?;
            assert_eq!(previous.exit(), RunExit::Clean);
            assert!(previous.panic_observed());
            let report = previous.crash_report().ok_or("panic report missing")?;
            assert!(!fs::read_to_string(report)?.contains(PRIVACY_MARKER));
            let panic_record = logging.query(LogQuery::new())?.records().iter().any(|record| {
                record.message() == "logging.panic_observed"
                    && record
                        .fields()
                        .iter()
                        .any(|(key, value)| key == "error.message" && value == PRIVACY_MARKER)
            });
            assert!(panic_record, "panic message was not stored");
            let since = SystemTime::UNIX_EPOCH;
            logging.export_diagnostics(ExportRange::new().with_from(since), &|| false)?;
            #[cfg(unix)]
            {
                let foreign = directory.join("foreign.txt");
                fs::write(&foreign, PRIVACY_MARKER)?;
                fs::remove_file(report)?;
                std::os::unix::fs::symlink(&foreign, report)?;
                assert!(
                    logging
                        .previous_run()
                        .is_some_and(|run| run.crash_report().is_none())
                );
                let bundle =
                    logging.export_diagnostics(ExportRange::new().with_from(since), &|| false)?;
                assert_eq!(bundle.files().len(), 3);
                fs::remove_file(report)?;
                fs::hard_link(&foreign, report)?;
                assert!(
                    logging
                        .previous_run()
                        .is_some_and(|run| run.crash_report().is_none())
                );
                let bundle =
                    logging.export_diagnostics(ExportRange::new().with_from(since), &|| false)?;
                assert_eq!(bundle.files().len(), 3);
                assert_eq!(fs::read_to_string(foreign)?, PRIVACY_MARKER);
            }
        }
        _ => return Err("unknown child mode".into()),
    }
    drop(guard);
    Ok(())
}
