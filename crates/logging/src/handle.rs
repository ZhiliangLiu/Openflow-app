use std::collections::hash_map::RandomState;
use std::fs::{self, DirBuilder, OpenOptions};
use std::hash::BuildHasher;
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tracing_subscriber::filter::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{Registry, reload};

use crate::contracts::{
    DiagnosticsReport, ExportRange, FilterSource, FlushOutcome, GpuBackend, LogConfig, LogError,
    LogPage, LogQuery, LogStatus, LogSummary, MaintenanceReport, PreviousRun, RunInfo, now_micros,
    safe_version,
};
use crate::crash;
use crate::database;
use crate::diagnostics;
use crate::layer::StoreLayer;
use crate::live::{LiveBuffer, LogStream};
use crate::writer::{self, Shared, WriterSettings};

static INITIALIZED: Mutex<bool> = Mutex::new(false);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

struct Inner {
    shared: Arc<Shared>,
    live: Arc<LiveBuffer>,
    filter: reload::Handle<EnvFilter, Registry>,
    run: RunInfo,
    directory: PathBuf,
    database_path: PathBuf,
}

#[derive(Clone)]
pub struct LogHandle(Arc<Inner>);

pub struct LogGuard(Arc<Shared>);

impl Drop for LogGuard {
    fn drop(&mut self) {
        self.0.shutdown(SHUTDOWN_TIMEOUT);
    }
}

fn filter(directives: &str) -> Result<EnvFilter, LogError> {
    if directives.trim().is_empty()
        || directives.len() > 2048
        || !directives
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_,=:-. ".contains(&byte))
    {
        return Err(LogError::InvalidFilter);
    }
    EnvFilter::builder()
        .with_regex(false)
        .parse(directives)
        .map_err(|_| LogError::InvalidFilter)
}

fn private_directory(path: &Path) -> Result<PathBuf, LogError> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    if builder.create(path).is_err() {
        return Err(LogError::Directory);
    }
    let metadata = fs::symlink_metadata(path).map_err(|_| LogError::Directory)?;
    if !metadata.is_dir() {
        return Err(LogError::Directory);
    }
    #[cfg(unix)]
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(LogError::Directory);
    }
    path.canonicalize().map_err(|_| LogError::Directory)
}

pub fn init(config: LogConfig) -> Result<(LogHandle, LogGuard), LogError> {
    let mut initialized = INITIALIZED.lock().map_err(|_| LogError::Worker)?;
    if *initialized || tracing::dispatcher::has_been_set() {
        return Err(LogError::AlreadyInitialized);
    }
    if !(1..=90).contains(&config.retention_days) {
        return Err(LogError::InvalidRetention);
    }
    if config.max_database_bytes == 0 || config.fallback_bytes == 0 {
        return Err(LogError::InvalidSizeThreshold);
    }
    let environment = std::env::var("OPENFLOW_LOG")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let (initial_filter, filter_source) = match environment {
        Some(value) => match filter(&value) {
            Ok(filter) => (filter, FilterSource::Environment),
            Err(_) => (filter(&config.filter)?, FilterSource::EnvironmentRejected),
        },
        None => (filter(&config.filter)?, FilterSource::Configuration),
    };
    let (layer, reload) = reload::Layer::new(initial_filter);
    let vocabulary = Arc::new(crate::redact::Vocabulary::build(&config.events)?);
    let directory = private_directory(&config.directory)?;
    let run = new_run(&config.app_version);
    let database_path = directory.join("logs.db");
    let shared = Arc::new(Shared::new(
        config.retention_days,
        config.urgent_capacity,
        config.normal_capacity,
    ));
    shared.set_filter_source(filter_source);
    let live = Arc::new(LiveBuffer::new(config.live_capacity));
    writer::spawn(
        shared.clone(),
        WriterSettings {
            database_path: database_path.clone(),
            fallback_path: directory.join("fallback.log"),
            max_bytes: config.max_database_bytes,
            fallback_bytes: config.fallback_bytes,
            stderr: config.stderr,
            run: run.clone(),
        },
    )?;
    let guard = LogGuard(shared.clone());
    let subscriber = Registry::default().with(layer).with(StoreLayer::new(
        live.clone(),
        shared.clone(),
        Arc::from(run.run_id.as_str()),
        vocabulary,
    ));
    tracing::subscriber::set_global_default(subscriber)
        .map_err(|_| LogError::AlreadyInitialized)?;
    if tracing_log::LogTracer::init().is_err() {
        shared.set_bridge_degraded();
    }
    crash::install_panic_hook();
    *initialized = true;
    Ok((
        LogHandle(Arc::new(Inner {
            shared,
            live,
            filter: reload,
            run,
            directory,
            database_path,
        })),
        guard,
    ))
}

pub fn record_startup_failure(
    directory: &Path,
    app_version: &str,
    failure: LogError,
) -> Result<PathBuf, LogError> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    match builder.create(directory) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(LogError::Directory),
    }
    if !fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(LogError::Directory);
    }
    let target = directory.join("openflow-startup-failure.txt");
    if let Ok(metadata) = fs::symlink_metadata(&target) {
        if !metadata.is_file() {
            return Err(LogError::Directory);
        }
        #[cfg(unix)]
        if metadata.nlink() != 1 {
            return Err(LogError::Directory);
        }
    }
    let temporary = directory.join("openflow-startup-failure.txt.tmp");
    match fs::remove_file(&temporary) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(LogError::Directory),
    }
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(&temporary).map_err(|_| LogError::Directory)?;
    let version = safe_version(app_version);
    let os = match std::env::consts::OS {
        "macos" | "windows" | "linux" => std::env::consts::OS,
        _ => "unknown",
    };
    let arch = match std::env::consts::ARCH {
        "x86" | "x86_64" | "arm" | "aarch64" => std::env::consts::ARCH,
        _ => "unknown",
    };
    let content = format!(
        "version={version}\nos={os}\narch={arch}\nfailure={failure}\nat={}\n",
        now_micros()
    );
    if file.write_all(content.as_bytes()).is_err() || file.sync_data().is_err() {
        drop(file);
        return match fs::remove_file(&temporary) {
            Ok(()) | Err(_) => Err(LogError::Directory),
        };
    }
    drop(file);
    if fs::rename(&temporary, &target).is_err() {
        return match fs::remove_file(&temporary) {
            Ok(()) | Err(_) => Err(LogError::Directory),
        };
    }
    Ok(target)
}

fn new_run(version: &str) -> RunInfo {
    let started_at = now_micros();
    let first = RandomState::new().hash_one((std::process::id(), started_at));
    let second = RandomState::new().hash_one(first);
    RunInfo {
        run_id: format!("{first:016x}-{second:016x}"),
        started_at,
        ended_at: None,
        heartbeat: Some(started_at),
        panic_observed_at: None,
        version: safe_version(version),
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        gpu_backend: None,
    }
}

impl LogHandle {
    pub fn set_filter(&self, directives: &str) -> Result<(), LogError> {
        if self.0.shared.filter_source() == FilterSource::Environment {
            return Err(LogError::FilterPinned);
        }
        self.0
            .filter
            .reload(filter(directives)?)
            .map_err(|_| LogError::Worker)?;
        self.0.shared.set_filter_source(FilterSource::Configuration);
        Ok(())
    }

    pub fn set_retention_days(&self, days: u32) -> Result<(), LogError> {
        if !(1..=90).contains(&days) {
            return Err(LogError::InvalidRetention);
        }
        self.0.shared.set_retention_days(days);
        Ok(())
    }

    pub fn subscribe(&self) -> LogStream {
        self.0.live.subscribe()
    }

    pub fn query(&self, query: LogQuery) -> Result<LogPage, LogError> {
        self.read(|reader| reader.query(&query))
    }

    pub fn summary(&self, query: LogQuery, slow_threshold_ms: u64) -> Result<LogSummary, LogError> {
        self.read(|reader| reader.summarize(&query, slow_threshold_ms))
    }

    pub fn previous_run(&self) -> Option<PreviousRun> {
        let run = self
            .read(|reader| reader.previous_run(&self.0.run.run_id))
            .ok()??;
        let crash_report = crash::has_report(&self.0.directory, &run.run_id)
            .then(|| crash::report_path(&self.0.directory, &run.run_id));
        Some(PreviousRun {
            run,
            observed_at: now_micros(),
            crash_report,
        })
    }

    fn read<Value>(
        &self,
        operation: impl FnOnce(&database::Database) -> Result<Value, crate::StorageFailure>,
    ) -> Result<Value, LogError> {
        match database::open_reader(&self.0.database_path).and_then(|reader| operation(&reader)) {
            Ok(value) => {
                self.0.shared.clear_read_failure();
                Ok(value)
            }
            Err(failure) => {
                self.0.shared.set_read_failure(failure);
                Err(failure.into())
            }
        }
    }

    pub fn status(&self) -> LogStatus {
        self.0.shared.status(&self.0.run.run_id)
    }

    pub fn flush(&self, timeout: Duration) -> FlushOutcome {
        self.0.shared.flush(timeout)
    }

    pub fn run_maintenance(&self) -> Result<MaintenanceReport, LogError> {
        self.0.shared.maintenance()
    }

    pub fn set_gpu_backend(&self, backend: GpuBackend) -> Result<(), LogError> {
        self.0.shared.set_gpu_backend(backend)
    }

    pub fn export_diagnostics(
        &self,
        range: ExportRange,
        should_cancel: &dyn Fn() -> bool,
    ) -> Result<DiagnosticsReport, LogError> {
        self.export_diagnostics_with_progress(range, should_cancel, &|_| {})
    }

    pub fn export_diagnostics_with_progress(
        &self,
        range: ExportRange,
        should_cancel: &dyn Fn() -> bool,
        on_progress: &dyn Fn(f32),
    ) -> Result<DiagnosticsReport, LogError> {
        let reader = database::open_reader(&self.0.database_path).map_err(|failure| {
            self.0.shared.set_read_failure(failure);
            LogError::Export
        })?;
        diagnostics::export_with_progress(
            &reader,
            &self.0.directory,
            &range,
            should_cancel,
            &new_run("").run_id,
            on_progress,
        )
        .inspect(|_| self.0.shared.clear_read_failure())
    }

    pub fn database_path(&self) -> &Path {
        &self.0.database_path
    }
}
