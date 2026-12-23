use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub use tracing::{
    Instrument, Level, Span, debug, debug_span, error, error_span, event, info, info_span, span,
    trace, trace_span, warn, warn_span,
};

pub use crate::handle::{LogGuard, LogHandle, init, record_startup_failure};
pub use crate::live::LogStream;
pub use crate::redact::Secret;

use crate::redact::MODULES;

fn default_filter() -> String {
    let level = if cfg!(debug_assertions) {
        "debug"
    } else {
        "info"
    };
    let mut directives = String::from("warn");
    for module in MODULES {
        directives.push_str(&format!(",{module}={level}"));
    }
    directives
}

#[derive(Clone, Copy, Debug)]
pub struct LogEvents {
    events: &'static [&'static str],
    numeric_fields: &'static [&'static str],
}

impl LogEvents {
    pub const fn new(events: &'static [&'static str]) -> Self {
        Self {
            events,
            numeric_fields: &[],
        }
    }

    pub const fn with_numeric_fields(mut self, fields: &'static [&'static str]) -> Self {
        self.numeric_fields = fields;
        self
    }

    pub(crate) fn events(&self) -> &'static [&'static str] {
        self.events
    }

    pub(crate) fn numeric_fields(&self) -> &'static [&'static str] {
        self.numeric_fields
    }
}

#[derive(Debug, Clone)]
pub struct LogConfig {
    pub(crate) directory: PathBuf,
    pub(crate) app_version: String,
    pub(crate) filter: String,
    pub(crate) retention_days: u32,
    pub(crate) max_database_bytes: u64,
    pub(crate) live_capacity: usize,
    pub(crate) urgent_capacity: usize,
    pub(crate) normal_capacity: usize,
    pub(crate) fallback_bytes: u64,
    pub(crate) stderr: bool,
    pub(crate) events: Vec<LogEvents>,
}

impl LogConfig {
    pub fn new(directory: impl Into<PathBuf>, app_version: impl Into<String>) -> Self {
        Self {
            directory: directory.into(),
            app_version: app_version.into(),
            filter: default_filter(),
            retention_days: 7,
            max_database_bytes: 500_000_000,
            live_capacity: 5000,
            urgent_capacity: 2048,
            normal_capacity: 8192,
            fallback_bytes: 5_000_000,
            stderr: cfg!(debug_assertions),
            events: Vec::new(),
        }
    }

    pub fn with_filter(mut self, directives: impl Into<String>) -> Self {
        self.filter = directives.into();
        self
    }

    pub fn with_retention_days(mut self, days: u32) -> Self {
        self.retention_days = days;
        self
    }

    pub fn with_max_database_bytes(mut self, bytes: u64) -> Self {
        self.max_database_bytes = bytes;
        self
    }

    pub fn with_live_capacity(mut self, capacity: usize) -> Self {
        self.live_capacity = capacity.max(1);
        self
    }

    pub fn with_queue_capacities(mut self, urgent: usize, normal: usize) -> Self {
        self.urgent_capacity = urgent.max(1);
        self.normal_capacity = normal.max(1);
        self
    }

    pub fn with_fallback_bytes(mut self, bytes: u64) -> Self {
        self.fallback_bytes = bytes;
        self
    }

    pub fn with_stderr(mut self, enabled: bool) -> Self {
        self.stderr = enabled;
        self
    }

    pub fn with_events(mut self, events: LogEvents) -> Self {
        self.events.push(events);
        self
    }

    pub fn directory(&self) -> &std::path::Path {
        &self.directory
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LogError {
    #[error("Log directory unavailable")]
    Directory,
    #[error("Log database unavailable")]
    Database,
    #[error("Log database damaged")]
    Corrupt,
    #[error("Invalid log filter")]
    InvalidFilter,
    #[error("Invalid log retention")]
    InvalidRetention,
    #[error("Invalid log capacity threshold")]
    InvalidSizeThreshold,
    #[error("Invalid log events")]
    InvalidEvents,
    #[error("Log filter fixed by environment")]
    FilterPinned,
    #[error("Diagnostic export failed")]
    Export,
    #[error("Diagnostic export cancelled")]
    ExportCancelled,
    #[error("Logging worker unavailable")]
    Worker,
    #[error("Logging already initialized")]
    AlreadyInitialized,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StorageFailure {
    Directory,
    Busy,
    Permission,
    Full,
    Corrupt,
    Isolation,
    FutureSchema,
    Database,
}

impl From<StorageFailure> for LogError {
    fn from(failure: StorageFailure) -> Self {
        match failure {
            StorageFailure::Directory => Self::Directory,
            StorageFailure::Corrupt | StorageFailure::Isolation => Self::Corrupt,
            StorageFailure::Busy
            | StorageFailure::Permission
            | StorageFailure::Full
            | StorageFailure::FutureSchema
            | StorageFailure::Database => Self::Database,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanInfo {
    pub(crate) name: String,
    pub(crate) fields: Vec<(String, String)>,
}

impl SpanInfo {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn fields(&self) -> &[(String, String)] {
        &self.fields
    }
}

#[derive(Debug, Clone)]
pub struct LogRecord {
    pub(crate) id: Option<i64>,
    pub(crate) time: SystemTime,
    pub(crate) level: Level,
    pub(crate) target: String,
    pub(crate) message: String,
    pub(crate) fields: Vec<(String, String)>,
    pub(crate) spans: Vec<SpanInfo>,
    pub(crate) run_id: String,
    pub(crate) task_id: Option<String>,
    pub(crate) session_id: Option<String>,
    pub(crate) project_id: Option<String>,
}

impl LogRecord {
    pub fn id(&self) -> Option<i64> {
        self.id
    }
    pub fn time(&self) -> SystemTime {
        self.time
    }
    pub fn level(&self) -> Level {
        self.level
    }
    pub fn target(&self) -> &str {
        &self.target
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn fields(&self) -> &[(String, String)] {
        &self.fields
    }
    pub fn spans(&self) -> &[SpanInfo] {
        &self.spans
    }
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
    pub fn task_id(&self) -> Option<&str> {
        self.task_id.as_deref()
    }
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }
    pub fn project_id(&self) -> Option<&str> {
        self.project_id.as_deref()
    }
}

#[derive(Debug, Clone)]
pub struct LogQuery {
    pub(crate) from: Option<SystemTime>,
    pub(crate) to: Option<SystemTime>,
    pub(crate) to_id: Option<i64>,
    pub(crate) min_level: Level,
    pub(crate) targets: Vec<String>,
    pub(crate) task_id: Option<String>,
    pub(crate) session_id: Option<String>,
    pub(crate) project_id: Option<String>,
    pub(crate) run_id: Option<String>,
    pub(crate) text: Option<String>,
    pub(crate) cursor: Option<i64>,
    pub(crate) newest_first: bool,
    pub(crate) limit: u32,
}

impl LogQuery {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_from(mut self, from: SystemTime) -> Self {
        self.from = Some(from);
        self
    }
    pub fn with_to(mut self, to: SystemTime) -> Self {
        self.to = Some(to);
        self
    }
    pub fn with_min_level(mut self, level: Level) -> Self {
        self.min_level = level;
        self
    }
    pub fn with_targets(mut self, targets: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.targets = targets.into_iter().map(Into::into).collect();
        self
    }
    pub fn with_task_id(mut self, task_id: impl Into<String>) -> Self {
        self.task_id = Some(task_id.into());
        self
    }
    pub fn with_session_id(mut self, session_id: impl Into<String>) -> Self {
        self.session_id = Some(session_id.into());
        self
    }
    pub fn with_project_id(mut self, project_id: impl Into<String>) -> Self {
        self.project_id = Some(project_id.into());
        self
    }
    pub fn with_run_id(mut self, run_id: impl Into<String>) -> Self {
        self.run_id = Some(run_id.into());
        self
    }
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }
    pub fn with_cursor(mut self, cursor: i64) -> Self {
        self.cursor = Some(cursor);
        self
    }
    pub fn with_newest_first(mut self, newest_first: bool) -> Self {
        self.newest_first = newest_first;
        self
    }
    pub fn with_limit(mut self, limit: u32) -> Self {
        self.limit = limit.clamp(1, 1000);
        self
    }
}

impl Default for LogQuery {
    fn default() -> Self {
        Self {
            from: None,
            to: None,
            to_id: None,
            min_level: Level::TRACE,
            targets: Vec::new(),
            task_id: None,
            session_id: None,
            project_id: None,
            run_id: None,
            text: None,
            cursor: None,
            newest_first: true,
            limit: 200,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LogPage {
    pub(crate) records: Vec<LogRecord>,
    pub(crate) next_cursor: Option<i64>,
}

impl LogPage {
    pub fn records(&self) -> &[LogRecord] {
        &self.records
    }
    pub fn next_cursor(&self) -> Option<i64> {
        self.next_cursor
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueCount {
    pub(crate) key: String,
    pub(crate) count: u64,
}

impl IssueCount {
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn count(&self) -> u64 {
        self.count
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlowOperationSummary {
    pub(crate) target: String,
    pub(crate) message: String,
    pub(crate) count: u64,
    pub(crate) max_duration_ms: u64,
}

impl SlowOperationSummary {
    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn max_duration_ms(&self) -> u64 {
        self.max_duration_ms
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogSummary {
    pub(crate) total_records: u64,
    pub(crate) error_count: u64,
    pub(crate) warn_count: u64,
    pub(crate) slow_count: u64,
    pub(crate) max_duration_ms: Option<u64>,
    pub(crate) top_errors: Vec<IssueCount>,
    pub(crate) top_slow: Vec<SlowOperationSummary>,
    pub(crate) sampled: bool,
}

impl LogSummary {
    pub fn total_records(&self) -> u64 {
        self.total_records
    }

    pub fn error_count(&self) -> u64 {
        self.error_count
    }

    pub fn warn_count(&self) -> u64 {
        self.warn_count
    }

    pub fn slow_count(&self) -> u64 {
        self.slow_count
    }

    pub fn max_duration_ms(&self) -> Option<u64> {
        self.max_duration_ms
    }

    pub fn top_errors(&self) -> &[IssueCount] {
        &self.top_errors
    }

    pub fn top_slow(&self) -> &[SlowOperationSummary] {
        &self.top_slow
    }

    pub fn sampled(&self) -> bool {
        self.sampled
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FlushOutcome {
    Written,
    Degraded,
    TimedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunExit {
    Clean,
    PanicObserved,
    SuspectedAbnormal,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GpuBackend {
    Metal,
    Vulkan,
    Dx12,
}

impl GpuBackend {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Metal => "metal",
            Self::Vulkan => "vulkan",
            Self::Dx12 => "dx12",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FilterSource {
    Configuration,
    Environment,
    EnvironmentRejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MaintenanceTrigger {
    Startup,
    Periodic,
    Capacity,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MaintenanceOutcome {
    Complete,
    Partial,
    Unreclaimed,
    Failed(StorageFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSizes {
    pub(crate) database: u64,
    pub(crate) wal: u64,
}

impl FileSizes {
    pub fn database(&self) -> u64 {
        self.database
    }
    pub fn wal(&self) -> u64 {
        self.wal
    }
    pub fn total(&self) -> u64 {
        self.database.saturating_add(self.wal)
    }
}

#[derive(Debug, Clone)]
pub struct MaintenanceReport {
    pub(crate) trigger: MaintenanceTrigger,
    pub(crate) elapsed: Duration,
    pub(crate) expired_rows: u64,
    pub(crate) capacity_rows: u64,
    pub(crate) before: Option<FileSizes>,
    pub(crate) after: Option<FileSizes>,
    pub(crate) outcome: MaintenanceOutcome,
    pub(crate) still_over_threshold: Option<bool>,
    pub(crate) checkpoint_blocked: Option<bool>,
    pub(crate) reclaimed_pages: u64,
}

impl MaintenanceReport {
    pub fn trigger(&self) -> MaintenanceTrigger {
        self.trigger
    }
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }
    pub fn expired_rows(&self) -> u64 {
        self.expired_rows
    }
    pub fn capacity_rows(&self) -> u64 {
        self.capacity_rows
    }
    pub fn before(&self) -> Option<FileSizes> {
        self.before
    }
    pub fn after(&self) -> Option<FileSizes> {
        self.after
    }
    pub fn outcome(&self) -> MaintenanceOutcome {
        self.outcome
    }
    pub fn still_over_threshold(&self) -> Option<bool> {
        self.still_over_threshold
    }
    pub fn checkpoint_blocked(&self) -> Option<bool> {
        self.checkpoint_blocked
    }
    pub fn reclaimed_pages(&self) -> u64 {
        self.reclaimed_pages
    }
}

#[derive(Debug, Clone)]
pub struct LogStatus {
    pub(crate) run_id: String,
    pub(crate) dropped: [u64; 5],
    pub(crate) write_failures: u64,
    pub(crate) storage_failure: Option<StorageFailure>,
    pub(crate) bridge_degraded: bool,
    pub(crate) fallback_failed: bool,
    pub(crate) filter_source: FilterSource,
    pub(crate) latest_maintenance: Option<MaintenanceReport>,
    pub(crate) file_sizes: Option<FileSizes>,
}

impl LogStatus {
    pub fn run_id(&self) -> &str {
        &self.run_id
    }
    pub fn dropped(&self, level: Level) -> u64 {
        self.dropped
            .get(level_number(level).saturating_sub(1))
            .copied()
            .unwrap_or_default()
    }
    pub fn write_failures(&self) -> u64 {
        self.write_failures
    }
    pub fn storage_failure(&self) -> Option<StorageFailure> {
        self.storage_failure
    }
    pub fn bridge_degraded(&self) -> bool {
        self.bridge_degraded
    }
    pub fn fallback_failed(&self) -> bool {
        self.fallback_failed
    }
    pub fn filter_source(&self) -> FilterSource {
        self.filter_source
    }
    pub fn latest_maintenance(&self) -> Option<&MaintenanceReport> {
        self.latest_maintenance.as_ref()
    }
    pub fn file_sizes(&self) -> Option<FileSizes> {
        self.file_sizes
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RunInfo {
    pub(crate) run_id: String,
    pub(crate) started_at: i64,
    pub(crate) ended_at: Option<i64>,
    pub(crate) heartbeat: Option<i64>,
    pub(crate) panic_observed_at: Option<i64>,
    pub(crate) version: String,
    pub(crate) os: String,
    pub(crate) arch: String,
    pub(crate) gpu_backend: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PreviousRun {
    pub(crate) run: RunInfo,
    pub(crate) observed_at: i64,
    pub(crate) crash_report: Option<PathBuf>,
}

impl PreviousRun {
    pub fn run_id(&self) -> &str {
        &self.run.run_id
    }
    pub fn started_at(&self) -> SystemTime {
        micros_to_time(self.run.started_at)
    }
    pub fn ended_at(&self) -> Option<SystemTime> {
        self.run.ended_at.map(micros_to_time)
    }
    pub fn heartbeat(&self) -> Option<SystemTime> {
        self.run.heartbeat.map(micros_to_time)
    }
    pub fn crash_report(&self) -> Option<&Path> {
        self.crash_report.as_deref()
    }
    pub fn panic_observed(&self) -> bool {
        self.run.panic_observed_at.is_some()
    }
    pub fn exit(&self) -> RunExit {
        if self.run.ended_at.is_some() {
            RunExit::Clean
        } else if self.run.panic_observed_at.is_some() {
            RunExit::PanicObserved
        } else if self
            .run
            .heartbeat
            .is_some_and(|heartbeat| self.observed_at.saturating_sub(heartbeat) > 120_000_000)
        {
            RunExit::SuspectedAbnormal
        } else {
            RunExit::Unknown
        }
    }
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct ExportRange {
    from: Option<SystemTime>,
    to: Option<SystemTime>,
    run: Option<String>,
    max_records: u64,
}

impl ExportRange {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_from(mut self, from: SystemTime) -> Self {
        self.from = Some(from);
        self
    }

    pub fn with_to(mut self, to: SystemTime) -> Self {
        self.to = Some(to);
        self
    }

    pub fn with_run(mut self, run_id: impl Into<String>) -> Self {
        self.run = Some(run_id.into());
        self
    }

    pub fn with_max_records(mut self, max_records: u64) -> Self {
        self.max_records = max_records.clamp(1, 1_000_000);
        self
    }

    pub(crate) fn from(&self) -> Option<SystemTime> {
        self.from
    }

    pub(crate) fn to(&self) -> Option<SystemTime> {
        self.to
    }

    pub(crate) fn run(&self) -> Option<&str> {
        self.run.as_deref()
    }

    pub(crate) fn max_records(&self) -> u64 {
        self.max_records
    }
}

impl Default for ExportRange {
    fn default() -> Self {
        Self {
            from: None,
            to: None,
            run: None,
            max_records: 100_000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DiagnosticsReport {
    pub(crate) directory: PathBuf,
    pub(crate) record_count: u64,
    pub(crate) truncated: bool,
    pub(crate) files: Vec<PathBuf>,
}

impl DiagnosticsReport {
    pub fn directory(&self) -> &Path {
        &self.directory
    }
    pub fn record_count(&self) -> u64 {
        self.record_count
    }
    pub fn truncated(&self) -> bool {
        self.truncated
    }
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }
}

pub(crate) fn now_micros() -> i64 {
    time_to_micros(SystemTime::now())
}

pub(crate) fn safe_version(version: &str) -> String {
    let release = version.split(['-', '+']).next().unwrap_or_default();
    let mut components = release.split('.');
    if (0..3).all(|_| {
        components.next().is_some_and(|component| {
            !component.is_empty()
                && component.len() <= 5
                && component.bytes().all(|byte| byte.is_ascii_digit())
        })
    }) && components.next().is_none()
    {
        release.to_owned()
    } else {
        "unknown".to_owned()
    }
}

pub(crate) fn time_to_micros(time: SystemTime) -> i64 {
    let signed = match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => {
            i128::from(duration.as_secs()) * 1_000_000 + i128::from(duration.subsec_micros())
        }
        Err(error) => {
            let duration = error.duration();
            -(i128::from(duration.as_secs()) * 1_000_000 + i128::from(duration.subsec_micros()))
        }
    };
    i64::try_from(signed).unwrap_or(if signed < 0 { i64::MIN } else { i64::MAX })
}

pub(crate) fn micros_to_time(micros: i64) -> SystemTime {
    let duration = Duration::from_micros(micros.unsigned_abs());
    if micros < 0 {
        UNIX_EPOCH.checked_sub(duration).unwrap_or(UNIX_EPOCH)
    } else {
        UNIX_EPOCH.checked_add(duration).unwrap_or(UNIX_EPOCH)
    }
}

pub(crate) fn level_number(level: Level) -> usize {
    match level {
        Level::ERROR => 1,
        Level::WARN => 2,
        Level::INFO => 3,
        Level::DEBUG => 4,
        Level::TRACE => 5,
    }
}

pub(crate) fn number_level(level: usize) -> Option<Level> {
    match level {
        1 => Some(Level::ERROR),
        2 => Some(Level::WARN),
        3 => Some(Level::INFO),
        4 => Some(Level::DEBUG),
        5 => Some(Level::TRACE),
        _ => None,
    }
}

pub fn format_error_causes<'a>(causes: impl IntoIterator<Item = &'a str>) -> String {
    let mut joined = String::new();
    for (index, code) in causes.into_iter().take(8).enumerate() {
        if index > 0 {
            joined.push(',');
        }
        joined.push_str(code);
    }
    joined
}

#[macro_export]
macro_rules! log_app_error {
    (error, $err:expr, $event:literal) => {{
        let err_ref = &$err;
        let causes = $crate::format_error_causes(err_ref.causes().iter().map(|c| c.as_str()));
        if causes.is_empty() {
            $crate::error!(
                error.code = %err_ref.code(),
                error.id = %err_ref.id(),
                retryable = err_ref.retryable(),
                $event
            );
        } else {
            $crate::error!(
                error.code = %err_ref.code(),
                error.id = %err_ref.id(),
                error.causes = %causes,
                retryable = err_ref.retryable(),
                $event
            );
        }
    }};
    (error, $err:expr, $($field:tt)+) => {{
        let err_ref = &$err;
        let causes = $crate::format_error_causes(err_ref.causes().iter().map(|c| c.as_str()));
        if causes.is_empty() {
            $crate::error!(
                error.code = %err_ref.code(),
                error.id = %err_ref.id(),
                retryable = err_ref.retryable(),
                $($field)+
            );
        } else {
            $crate::error!(
                error.code = %err_ref.code(),
                error.id = %err_ref.id(),
                error.causes = %causes,
                retryable = err_ref.retryable(),
                $($field)+
            );
        }
    }};
    (warn, $err:expr, $event:literal) => {{
        let err_ref = &$err;
        let causes = $crate::format_error_causes(err_ref.causes().iter().map(|c| c.as_str()));
        if causes.is_empty() {
            $crate::warn!(
                error.code = %err_ref.code(),
                error.id = %err_ref.id(),
                retryable = err_ref.retryable(),
                $event
            );
        } else {
            $crate::warn!(
                error.code = %err_ref.code(),
                error.id = %err_ref.id(),
                error.causes = %causes,
                retryable = err_ref.retryable(),
                $event
            );
        }
    }};
    (warn, $err:expr, $($field:tt)+) => {{
        let err_ref = &$err;
        let causes = $crate::format_error_causes(err_ref.causes().iter().map(|c| c.as_str()));
        if causes.is_empty() {
            $crate::warn!(
                error.code = %err_ref.code(),
                error.id = %err_ref.id(),
                retryable = err_ref.retryable(),
                $($field)+
            );
        } else {
            $crate::warn!(
                error.code = %err_ref.code(),
                error.id = %err_ref.id(),
                error.causes = %causes,
                retryable = err_ref.retryable(),
                $($field)+
            );
        }
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_exit_uses_persisted_evidence_before_stale_heartbeat() {
        let mut previous = PreviousRun {
            run: RunInfo {
                run_id: String::new(),
                started_at: 0,
                ended_at: None,
                heartbeat: None,
                panic_observed_at: None,
                version: String::new(),
                os: String::new(),
                arch: String::new(),
                gpu_backend: None,
            },
            observed_at: 120_000_001,
            crash_report: None,
        };
        assert_eq!(previous.exit(), RunExit::Unknown);
        previous.run.heartbeat = Some(0);
        assert_eq!(previous.exit(), RunExit::SuspectedAbnormal);
        previous.run.heartbeat = Some(1);
        assert_eq!(previous.exit(), RunExit::Unknown);
        previous.run.panic_observed_at = Some(1);
        assert_eq!(previous.exit(), RunExit::PanicObserved);
        previous.run.ended_at = Some(2);
        assert_eq!(previous.exit(), RunExit::Clean);
    }

    #[test]
    fn export_range_defaults_and_clamps() {
        assert_eq!(ExportRange::new().max_records(), 100_000);
        assert_eq!(ExportRange::new().with_max_records(0).max_records(), 1);
        assert_eq!(
            ExportRange::new().with_max_records(2_000_000).max_records(),
            1_000_000
        );
    }

    #[test]
    fn previous_run_reports_panic_after_clean_exit() {
        let previous = PreviousRun {
            run: RunInfo {
                run_id: String::new(),
                started_at: 0,
                ended_at: Some(1),
                heartbeat: Some(0),
                panic_observed_at: Some(1),
                version: String::new(),
                os: String::new(),
                arch: String::new(),
                gpu_backend: None,
            },
            observed_at: 2,
            crash_report: None,
        };
        assert_eq!(previous.exit(), RunExit::Clean);
        assert!(previous.panic_observed());
    }

    #[test]
    fn log_events_are_const_constructible() {
        const EVENTS: LogEvents =
            LogEvents::new(&["logging.sample"]).with_numeric_fields(&["models"]);
        assert_eq!(EVENTS.events(), ["logging.sample"].as_slice());
        assert_eq!(EVENTS.numeric_fields(), ["models"].as_slice());
    }

    #[test]
    fn format_error_causes_joins_and_caps_at_eight() {
        assert_eq!(format_error_causes(std::iter::empty::<&str>()), "");
        assert_eq!(format_error_causes(["app.io"]), "app.io");
        assert_eq!(
            format_error_causes(["a.one", "b.two", "c.three"]),
            "a.one,b.two,c.three"
        );
        let ten = [
            "a.one", "a.two", "a.three", "a.four", "a.five", "a.six", "a.seven", "a.eight",
            "a.nine", "a.ten",
        ];
        assert_eq!(
            format_error_causes(ten),
            "a.one,a.two,a.three,a.four,a.five,a.six,a.seven,a.eight"
        );
    }
}
