# `logging`

> Priority: **P0, developed first**　Owner agent: unassigned　Type: business crate　Location: `crates/logging/`

## Responsibilities

- Collect structured logs and spans uniformly, bridge third-party `log` events, and write them to local SQLite in batches from a background thread.
- Keep 7 days by default, trigger maintenance by a soft capacity threshold, and provide paged queries, live subscription, run records and diagnostics export.
- Record queue drops, write degradation, actual maintenance results and suspected abnormal exits so `app` can tell the user how available logging is.

## master status (not migrated, redesigned)

- `apps/desktop/src/bootstrap.ts`: the `process.platform === "win32"` branch wraps five `console` methods, writing `app.log` in the working directory in append mode and requesting permission `0o600`. Keep the order of initializing logging first, then loading the desktop entry point. The old `app.log` has no rotation or redaction and stays in place unchanged.
- `apps/server/src/utils/media/debug.ts`: `runProviderSource` limits the number of debug records and response read time and cleans configuration keys, request headers and URL query parameters. The native version keeps the bounded capture and redaction principles, and the provider debug view and script execution are handled per the `ui` and `providers` contracts respectively.
- `apps/desktop/native/startupLauncher.cs`: when the child process fails or exits abnormally, the Windows launcher appends the phase, error code and message to `app.log`, merges the failure reason into the prompt when the write fails, then shows a message box; no dialog is shown during update transactions. The native version has no separate launcher: log initialization failures are recorded by the [startup failure file](#startup-failure-file) and prompt display is handled by `app` and `ui`; a write failure does not change the startup result.
- `apps/desktop/installer/installer.nsi` (`logInstallFailure` writes `%TEMP%\openflowInstall.log`) and `apps/desktop/native/runtimeDownloader.cs` (`download.log`): installer and runtime download logs, keeping only the most recent failure. In the native version the installer is produced by packaging (packaging is `ui`'s responsibility, see [ui](ui.md)), installer logs do not go through `logging`, and the diagnostics bundle does not include them.

## Boundaries (what this module does not do)

- `ui` owns the log panel, run prompts and localization. Diagnostics export is triggered explicitly by the user and writes only to `exports/` inside the log directory; showing the export result in the file manager is handled by `app` and `ui`.
- Each business module decides which structured state to record. Content safety starts with the caller, and redaction is the second line of defense; rules are in the [migration rules](../../migration/AGENTS.md#logging).
- The log directory is passed in by `app` with authorization. The log database, companion files, diagnostics exports under `<log directory>/exports/` and the [startup failure file](#startup-failure-file) are the write boundaries listed separately by the migration rules; projects, settings and assets are still managed by `workspace`. This module never writes outside the log directory.
- The settings keys, persistence and migration for retention days and filter rules are defined by `app`, see [app data formats](app.md#data-formats); this module only receives values.
- Logs from the installer and from runtime downloads during installation are not part of this module.

## Allowed dependencies

Internal dependencies: none. Introduction criteria are in [dependency selection principles](../../migration/MIGRATION_PLAN.md#3-module-migration-and-dependency-selection).

| Purpose | Choice, maintenance, license and platform | Selection criteria |
|---|---|---|
| Logging facade, subscriber and bridge | the `tracing` family, about 7.1k stars, MIT; `tracing` 0.1.45 released 2026-12-14, `tracing-subscriber` 0.3.24 released 2026-12-14; the capture interface does not depend on a platform backend. [Upstream repository](https://github.com/tokio-rs/tracing) · [tracing release](https://docs.rs/crate/tracing/0.1.45) · [subscriber release](https://docs.rs/crate/tracing-subscriber/0.3.24) | Verify macro re-exports, dynamic filtering and the `tracing-log` bridge on macOS, Windows and Linux. |
| SQLite | `rusqlite` with the `bundled` feature, about 4.6k stars, MIT; 0.43.0 released 2026-11-15, building on three platforms needs a C toolchain. [Upstream repository](https://github.com/rusqlite/rusqlite) · [release and dependencies](https://docs.rs/crate/rusqlite/0.43.0) | Use `SELECT sqlite_version()` to confirm the actually linked version includes the WAL-reset fix (3.51.3 or later, or backports explicitly listed upstream), and run the WAL and concurrency acceptance on each platform's local file system. [SQLite WAL](https://www.sqlite.org/wal.html#the_wal_reset_bug) |
| Bounded write queue | the standard library, two bounded queues and a single writer thread; follow the drop-count semantics of `tracing-appender`. [tracing-appender](https://docs.rs/tracing-appender/latest/tracing_appender/non_blocking/index.html) | Make tiered capacity, SQLite commit acknowledgement, timeouts and degraded state the acceptance criteria. |
| JSON and errors | `serde`, `serde_json` and `thiserror` from the migration plan. | Log fields, export formats and stable error variants are accepted through the contracts. |

## Design

### Storage

`<log directory>/logs.db` runs in WAL mode on the local file system. Enable `auto_vacuum=INCREMENTAL` before creating tables in a new database, configure a bounded `busy_timeout` on the write connection, and use short transactions on read connections. The version is managed by `PRAGMA user_version`. What counts as a successful SQLite commit depends on the actual synchronization level. v1 uses `synchronous=NORMAL`, accepting application process crashes and device power loss separately; power loss may lose the most recent commits. [SQLite WAL](https://www.sqlite.org/wal.html#performance_considerations)

| Table | Main columns |
|---|---|
| `runs` | `run_id` primary key, `started_at`, nullable `ended_at`, `heartbeat`, nullable `panic_observed_at`, `version`, `os`, `arch`, nullable `gpu_backend`. Heartbeats and confirmed exit evidence are stored separately. |
| `logs` | `id` auto-increment primary key, `ts`, `level` (1 to 5 mapping to error through trace), `target`, `message`, JSON `fields` and `spans`, `run_id` referencing `runs`, nullable `task_id`, `session_id`, `project_id`. |

All time columns use UTC Unix microseconds. Prefer time retention and oldest-first cleanup in the deterministic order `(ts, id)`. Queries use `id` keyset cursors and filter by time, level, module, task, session, run and keyword. Run filters and `LIKE` searches with bound parameters first, and measure query latency before evaluating FTS5.

### Collection and writing

1. Filter by level, limit individual record size and redact before any output. Fields and spans accept only cleaned records, and the live in-memory ring, SQLite, fallback, development stderr and diagnostics export all share the same safe data.
2. The collection path does no file IO, and enqueueing never waits for queue capacity or for the worker to write a batch. It takes the queue lock with a blocking acquisition, and every holder of that lock performs only in-memory queue operations, so brief contention delays a record instead of dropping it. Two bounded queues give `warn/error` and the other levels independent capacity. A record is dropped only when its queue is full or the writer is stopping, counted per level in the process' cumulative counters. Live-subscription lag is counted separately and is not merged into write drops.
3. The writer thread targets about 50 ms per batch and at most 500 records per transaction, so that neither path starves for long. After writing recovers, the worker writes one summary record directly, containing the counts and levels that could not be delivered this time, bypassing the collection queue. On failure the summary counts are retained and the state stays queryable.
4. `flush` establishes a barrier from the records already enqueued at call time, covering both queues and the batch being committed, and captures the drop counts that had already occurred at call time. Control paths have capacity independent of the log queues, so continuous enqueueing cannot postpone an established barrier indefinitely. The call deadline covers the time from establishing the barrier to receiving acknowledgement. Normal shutdown requests draining in the background and attempts to record the end time, and `LogGuard` cleanup waits at most 3 seconds. The writer thread or OS IO may still complete later, so callers should call `flush` explicitly first to obtain a result.

### Event vocabulary

The collection layer keeps only content inside a closed set: messages must be registered event names, fields must be in the list in the table below, all other messages are replaced with fixed text, and all other fields are dropped. The set consists of built-in rules and the vocabularies published by each crate.

| Item | Rule |
|---|---|
| Event names | `<crate>.<event>`, both segments match `[a-z][a-z0-9_]*`, total length at most 96 bytes, the same syntax as [types' stable codes](types.md#stable-codes). The event message is the event name itself. The crate segment must equal the target module emitting the event, otherwise the message is replaced with `log event`. Unregistered messages are likewise replaced, and third-party events are fixed to `third-party log event`. |
| Vocabulary sources | Every crate that depends on `logging` publishes `pub const LOG_EVENTS: LogEvents`, listing all of its event names and extra numeric fields. `app` injects them one by one with `LogConfig::with_events` before initialization. `library/` packages do not depend on `logging`, and `app` registers their events with `LogEvents::new` on their behalf. An invalid event name or field name at initialization returns `LogError::InvalidEvents`, and duplicate registrations of the same event name are merged. |
| Built-in events | `logging.delivery_losses` (`warn`): the summary record written directly by the writer thread after writing recovers, with fields `dropped_<level>` and `write_failed_<level>` for each level, where `<level>` is `error`, `warn`, `info`, `debug` or `trace`. Built-in events bypass the collection layer and do not occupy the vocabulary. |
| Built-in numeric fields | `attempt`, `bytes`, `count`, `duration_ms`, `duration_us`, `elapsed_ms`, `elapsed_us`, `retry_count`, `size`, `size_bytes`, `status_code`. Extra numeric fields are registered with the vocabulary, their names match `[a-z][a-z0-9_]*` and are at most 48 bytes, and they must not share a name with the text fields below. Numeric fields accept only non-negative integers and finite non-negative floats. |
| Text fields | Only the names below, and values must match their shapes, otherwise the field is dropped. |

| Text field | Value shape |
|---|---|
| `task_id`, `session_id`, `project_id` | 1 to 20 decimal digits, `task-`／`session-`／`project-` followed by those digits, or a 36-byte hyphenated UUID. Also written to the column of the same name in the database. |
| `agent_run_id` | A 36-byte hyphenated UUID, i.e. [types' `RunId`](types.md#identifiers). It does not correspond to a database column; it is stored with `fields` and `spans`, and lookup by run uses `LogQuery::with_text`. `run_id` is reserved for this module's process run, and a caller-written `run_id` is dropped. |
| `state`, `status` | One of `starting`, `running`, `queued`, `waiting`, `completed`, `success`, `failed`, `error`, `cancelled`, `stopped`, `degraded`, `retrying`. |
| `error.code`, `error.id`, `error.causes` | Shapes are in [requirements for other modules](#requirements-for-other-modules). |

A single record keeps at most 12 fields and 8 levels of spans, and formatted text is at most 1024 bytes. Span names allow only `task`, `session`, `run`, `query`, `request` and `export`; all others are recorded as `span`.

### Filter rule precedence

The initial rule takes the first available value in this order: a non-empty, valid `OPENFLOW_LOG` environment variable, `LogConfig::with_filter` (the persisted setting passed by `app`), the default. The default allows `warn` and above for every target and lowers the level to `info` in release builds and `debug` in development builds only for the Openflow modules in `redact::MODULES`, so third-party `info` and `debug` events are filtered out. Directives match targets by prefix. A new crate that logs must be added to `redact::MODULES`, otherwise its events below `warn` are filtered out and the rest are recorded as third-party. A non-empty but invalid `OPENFLOW_LOG` is ignored, initialization still completes, and `LogStatus::filter_source()` is `EnvironmentRejected`. While `OPENFLOW_LOG` is in effect, `set_filter` returns `LogError::FilterPinned` and keeps the current rule, `filter_source()` is `Environment`, and `ui` disables the filter setting accordingly. `set_retention_days` is not affected by the environment variable.

### Retention and cleanup

- Keep 7 days by default, configurable from 1 to 90 days. Check retention and file capacity at startup and hourly; a write batch over the threshold may schedule maintenance early, coalescing duplicate requests. Expired logs are committed in batches of at most 5000 rows, and ended runs past retention with no logs referencing them may be cleaned up along with them.
- **500 MB (500,000,000 bytes) is the soft threshold that triggers cleanup.** Measure the actual byte sizes of `logs.db` and `logs.db-wal`, allowing the WAL file to be absent and counting 0 then; other measurement failures are counted in the result. The companion `-shm`, quarantine databases, fallback file and export directory are managed separately.
- After exceeding the threshold, first try checkpointing and incremental reclamation, and delete from the oldest records within each maintenance round's time and batch budget when necessary. 80% is the reclamation target. Long read transactions, pages still in use or IO errors can keep files oversized. Record deleted rows attributed separately to expiry and capacity, along with the main database and WAL byte sizes before and after maintenance, the checkpoint / reclamation results and whether the threshold is still exceeded. When a reader blocks reclamation or capacity shows no improvement over consecutive rounds, stop capacity deletion for that round and retry reclamation later. [SQLite WAL](https://www.sqlite.org/wal.html#avoiding_excessively_large_wal_files) · [SQLite PRAGMA](https://www.sqlite.org/pragma.html#pragma_wal_checkpoint)
- `fallback.log` has its own size limit. Normal cleanup applies only to logs managed by this module. Quarantined corrupt files and the export directory are left as they are and handled by explicit user action.

### Failures, privacy and run recovery

- Collection, formatting and storage may fail, and must not recursively use the same log subscriber to report their own failures. Validate the configuration before startup. When SQLite cannot be opened or a write fails at runtime, switch to a bounded redacted text fallback; when the fallback fails, record the loss and make a best-effort fixed stderr hint in the background. `app` reads `status()` to show degradation. When `init` returns an error, no subscriber has been installed, the application continues starting without logging, and leaves a record per the [startup failure file](#startup-failure-file). Windows GUI programs have no visible stderr, so the stderr hint on fallback failure is invisible, and the only visible degradation signal is `status()` and the startup failure file.
- Only when SQLite reports explicit corruption, access to the original database has stopped and cross-process exclusive recovery permission is obtained, quarantine the main database and its WAL companions, keep a set of recovery materials and create a new database. Permission errors, lock contention, a full disk and future versions use the degraded path and keep the original files. When recovery is incomplete, stop rebuilding and report the specific safe error category.
- Log fields record only the state, IDs, counts and durations allowed by the [event vocabulary](#event-vocabulary). Third-party events keep only explicitly allowed diagnostic fields, and other events use fixed messages and safe metadata. Run and system information in the diagnostics bundle is generated from a field allowlist, excluding environment variables, raw user paths and request bodies.
- The panic hook replaces the default output and does not forward to the default hook. Record only lock-free flags, avoiding the panic payload, dynamic backtraces, historical logs, queues, any lock the current thread may hold and synchronous IO. If the background can still run, generate `crash-<run_id>.txt` from a fixed allowlist (run ID, version, OS, architecture, background observation time) and record `panic_observed_at`. If the writer thread itself panics, the process is terminated immediately or the file system is unavailable, the flags may not be saved in time; that path is best-effort. [Rust panic hook](https://doc.rust-lang.org/std/panic/fn.set_hook.html)
- The writer thread updates this run's heartbeat about every 30 seconds. If the previous run has a normal end record, report `Clean`; if it has persisted panic evidence and no end record, report `PanicObserved`. If both are absent and the heartbeat is older than 120 seconds, report only `SuspectedAbnormal`; when the time is missing or not yet expired, report `Unknown`. Sleep, process suspension, shared library write contention and system time changes can all delay the heartbeat. The inference is never written back as a confirmed exit fact, and later reads prefer the recovered heartbeat and strong evidence. A captured panic and a later normal shutdown can both exist.
- Multiple processes on the same machine each allocate a `run_id` and have their own writer thread, but SQLite WAL still allows only one writer to commit at a time. Lock contention enters bounded waiting and degradation and must not be taken as corruption evidence. [SQLite WAL](https://www.sqlite.org/wal.html#concurrency)

### Diagnostics export

Export is triggered explicitly by the user and always writes to `<log directory>/exports/openflow-diagnostics-<id>/`. `exports/` and the export directory are created with 0700, the export directory is created exclusively, and failure occurs without overwriting when an item with the same name exists. Callers cannot specify the destination, so this module never writes outside the log directory ([migration rules](../../migration/AGENTS.md#hard-constraints)). `app` hands the export result to `ui` to show in the file manager. The export directory is excluded from the 500 MB capacity accounting and is not deleted by retention cleanup.

| Item | Rule |
|---|---|
| Scope | `ExportRange` sets at least one of `from`, `to` and `run`, otherwise it returns `Export`. `from` and `to` are inclusive, `run` selects one process run, and when all three are given the intersection is used. |
| Record limit | `max_records` defaults to 100,000 and is at most 1,000,000. When the scope holds more records, keep the newest `max_records` and still write them in ascending id order, with `DiagnosticsReport::truncated()` true. |
| Streaming writes | First take the current maximum row ID in the scope as the snapshot upper bound, then page by id, at most 256 rows per batch, reading and writing one batch at a time with short read transactions, with only one batch of records in memory. |
| Cancellation | `should_cancel` is called before every batch and before every file creation; when it returns `true`, clean up the files and directory created by this export and return `LogError::ExportCancelled`. Verify directory and file identity before cleanup, and leave replaced items as they are. |
| Progress | No progress stream. `ui` shows indeterminate progress and `record_count` on completion. |

### Startup failure file

When `init` fails before installing the subscriber, there are no logs to consult. Before calling `init`, `app` resolves a fixed user directory through `startup_directory` (see [app](app.md#degradation-and-failures), path computation only, no IO); when `init` returns an error it calls `record_startup_failure` and then continues starting.

| Item | Rule |
|---|---|
| Location | `<directory>/openflow-startup-failure.txt`, keeping only the most recent failure. Create `directory` if it does not exist, with permissions 0700 and file permissions 0600. |
| Content | Five fixed `key=value` lines: `version` (numeric version core), `os`, `arch`, `failure` (the fixed English description of `LogError`), `at` (UTC Unix microseconds). No paths, environment variables or underlying error text. |
| Writing | Reject when the target path exists and is not a regular file with one link. Write a temporary file in the same directory first, then rename it into place. |
| Failure | Returns `LogError::Directory`; the caller does not retry and does not block startup because of it. |

## Contracts

The public interfaces and behavior follow. Constructors, accessors and implementation steps are in the [work order](../../migration/tasks/logging.md).

### Public interface

```rust
pub use tracing::{
    Instrument, Level, Span, debug, debug_span, error, error_span, event, info, info_span, span,
    trace, trace_span, warn, warn_span,
};

pub struct Secret<T>(T);
impl<T> Secret<T> {
    pub fn new(value: T) -> Self;
    pub fn expose(&self) -> &T;
    pub fn into_inner(self) -> T;
}

pub fn init(config: LogConfig) -> Result<(LogHandle, LogGuard), LogError>;

pub fn record_startup_failure(directory: &Path, app_version: &str, failure: LogError)
    -> Result<PathBuf, LogError>;

#[derive(Clone, Copy, Debug)]
pub struct LogEvents { }
impl LogEvents {
    pub const fn new(events: &'static [&'static str]) -> Self;
    pub const fn with_numeric_fields(self, fields: &'static [&'static str]) -> Self;
}

impl LogConfig {
    pub fn new(directory: impl Into<PathBuf>, app_version: impl Into<String>) -> Self;
    pub fn with_filter(self, directives: impl Into<String>) -> Self;
    pub fn with_retention_days(self, days: u32) -> Self;
    pub fn with_events(self, events: LogEvents) -> Self;
}

#[derive(Clone)]
pub struct LogHandle;
impl LogHandle {
    pub fn set_filter(&self, directives: &str) -> Result<(), LogError>;
    pub fn set_retention_days(&self, days: u32) -> Result<(), LogError>;
    pub fn subscribe(&self) -> LogStream;
    pub fn query(&self, query: LogQuery) -> Result<LogPage, LogError>;
    pub fn previous_run(&self) -> Option<PreviousRun>;
    pub fn status(&self) -> LogStatus;
    pub fn flush(&self, timeout: Duration) -> FlushOutcome;
    pub fn run_maintenance(&self) -> Result<MaintenanceReport, LogError>;
    pub fn set_gpu_backend(&self, backend: GpuBackend) -> Result<(), LogError>;
    pub fn export_diagnostics(&self, range: ExportRange, should_cancel: &dyn Fn() -> bool)
        -> Result<DiagnosticsReport, LogError>;
    pub fn database_path(&self) -> &Path;
}

pub struct LogGuard;

pub struct LogStream;
impl LogStream {
    pub fn try_next(&self) -> Option<LogRecord>;
    pub fn next_timeout(&self, timeout: Duration) -> Option<LogRecord>;
    pub fn dropped(&self) -> u64;
}

#[non_exhaustive]
pub enum FlushOutcome {
    Written,
    Degraded,
    TimedOut,
}

#[non_exhaustive]
pub enum RunExit {
    Clean,
    PanicObserved,
    SuspectedAbnormal,
    Unknown,
}

#[non_exhaustive]
pub enum GpuBackend {
    Metal,
    Vulkan,
    Dx12,
}

#[non_exhaustive]
pub enum FilterSource {
    Configuration,
    Environment,
    EnvironmentRejected,
}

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

#[non_exhaustive]
pub enum MaintenanceTrigger {
    Startup,
    Periodic,
    Capacity,
    Manual,
}

#[non_exhaustive]
pub enum MaintenanceOutcome {
    Complete,
    Partial,
    Unreclaimed,
    Failed(StorageFailure),
}

pub struct FileSizes { }
impl FileSizes {
    pub fn database(&self) -> u64;
    pub fn wal(&self) -> u64;
    pub fn total(&self) -> u64;
}

impl LogStatus {
    pub fn run_id(&self) -> &str;
    pub fn dropped(&self, level: Level) -> u64;
    pub fn write_failures(&self) -> u64;
    pub fn storage_failure(&self) -> Option<StorageFailure>;
    pub fn bridge_degraded(&self) -> bool;
    pub fn fallback_failed(&self) -> bool;
    pub fn filter_source(&self) -> FilterSource;
    pub fn latest_maintenance(&self) -> Option<&MaintenanceReport>;
    pub fn file_sizes(&self) -> Option<FileSizes>;
}

impl MaintenanceReport {
    pub fn trigger(&self) -> MaintenanceTrigger;
    pub fn elapsed(&self) -> Duration;
    pub fn expired_rows(&self) -> u64;
    pub fn capacity_rows(&self) -> u64;
    pub fn before(&self) -> Option<FileSizes>;
    pub fn after(&self) -> Option<FileSizes>;
    pub fn outcome(&self) -> MaintenanceOutcome;
    pub fn still_over_threshold(&self) -> Option<bool>;
    pub fn checkpoint_blocked(&self) -> Option<bool>;
    pub fn reclaimed_pages(&self) -> u64;
}

impl PreviousRun {
    pub fn run_id(&self) -> &str;
    pub fn started_at(&self) -> SystemTime;
    pub fn ended_at(&self) -> Option<SystemTime>;
    pub fn heartbeat(&self) -> Option<SystemTime>;
    pub fn crash_report(&self) -> Option<&Path>;
    pub fn panic_observed(&self) -> bool;
    pub fn exit(&self) -> RunExit;
}

#[non_exhaustive]
pub struct ExportRange { }
impl ExportRange {
    pub fn new() -> Self;
    pub fn with_from(self, from: SystemTime) -> Self;
    pub fn with_to(self, to: SystemTime) -> Self;
    pub fn with_run(self, run_id: impl Into<String>) -> Self;
    pub fn with_max_records(self, max_records: u64) -> Self;
}

impl DiagnosticsReport {
    pub fn directory(&self) -> &Path;
    pub fn record_count(&self) -> u64;
    pub fn truncated(&self) -> bool;
    pub fn files(&self) -> &[PathBuf];
}

impl LogQuery {
    pub fn new() -> Self;
    pub fn with_from(self, from: SystemTime) -> Self;
    pub fn with_to(self, to: SystemTime) -> Self;
    pub fn with_min_level(self, level: Level) -> Self;
    pub fn with_targets(self, targets: impl IntoIterator<Item = impl Into<String>>) -> Self;
    pub fn with_task_id(self, task_id: impl Into<String>) -> Self;
    pub fn with_session_id(self, session_id: impl Into<String>) -> Self;
    pub fn with_project_id(self, project_id: impl Into<String>) -> Self;
    pub fn with_run_id(self, run_id: impl Into<String>) -> Self;
    pub fn with_text(self, text: impl Into<String>) -> Self;
    pub fn with_cursor(self, cursor: i64) -> Self;
    pub fn with_newest_first(self, newest_first: bool) -> Self;
    pub fn with_limit(self, limit: u32) -> Self;
}
```

| Item | Parameters, return values and constraints |
|---|---|
| `Secret<T>` | `Debug` and `Display` output only a fixed redaction marker. Business code exposes the value explicitly only where the original is needed, such as sending a request. |
| `LogConfig` | Private fields, constructed by `new`. Filter rule precedence is in [filter rule precedence](#filter-rule-precedence); retention is 7 days, the soft capacity threshold is 500 MB and the live ring capacity defaults to 5000. `with_events` may be called multiple times and vocabularies accumulate. Other parameters are configured through builders, and the file capacity threshold must be greater than 0. |
| `LogEvents` | One crate's event names and extra numeric fields, see [event vocabulary](#event-vocabulary). Constructed with `const fn` so each crate can publish it as `pub const LOG_EVENTS`. |
| `init`, `LogGuard` | Register the subscriber with the process once the worker thread or degraded sink is ready. A repeated call returns `AlreadyInitialized`. An invalid vocabulary returns `InvalidEvents`. A `log` bridge registration conflict is a visible partial degradation: keep the installed subscriber and the normal writer thread. When an error is returned, no global state has been installed. `app` holds the guard until exit. |
| `record_startup_failure` | Write one startup failure to the [startup failure file](#startup-failure-file) and return the file path. Does not depend on `init` and can be called in a process without logging. Failure returns `Directory`. |
| `set_filter`, `set_retention_days` | Change the in-process filter and retention configuration. Invalid input returns a typed error and keeps the old value; while `OPENFLOW_LOG` is in effect, `set_filter` returns `FilterPinned`. The settings keys and persistence are defined by `app` and written through `workspace`, see [app data formats](app.md#data-formats). |
| `set_gpu_backend` | Write the current run's graphics backend to `runs.gpu_backend`, accepting only the three `GpuBackend` values, and export it in the bundle's `runs.json`. Call once after `ui` determines the graphics backend; a repeated call takes the last value. Returns `Worker` when the writer thread is unavailable. |
| `LogQuery`, `LogPage` | Query parameters set through builders: optional start and end times (inclusive), minimum level, targets, task / session / project / run IDs, keyword, sort order (newest first by default), page size (200 by default, from 1 to 1000) and cursor. The cursor is the row ID of the last record on the previous page, and rows older or newer are taken per the sort direction, so newly written rows neither duplicate nor skip already-fetched pages. Returns `records` and a nullable `next_cursor`. Returns a typed error when SQLite is unavailable. |
| `LogRecord`, `SpanInfo` | Read-only time, level, target, message, redacted fields and spans, run and task identity, and so on. Live records may lack the database row ID; on-disk records have one. |
| `LogStream` | `try_next` returns `None` when no event is readable; `next_timeout` waits until a record arrives or the timeout expires. Records overwritten in the ring are counted per subscriber, and the portion already persisted can be fetched with a historical query. |
| `LogStatus` | Read-only run ID, per-level cumulative enqueue drops, write failure count, `StorageFailure` degradation cause, whether the `log` bridge is degraded, whether the fallback file failed, the filter rule source, the latest completed maintenance report and the most recently measured current main-database and WAL sizes. Calls return an in-memory snapshot. |
| `StorageFailure` | Storage failure categories, without paths or underlying messages. `Directory` corresponds to `LogError::Directory`, `Corrupt` and `Isolation` to `Corrupt`, and the rest to `Database`. |
| `MaintenanceReport` | Records the trigger (`MaintenanceTrigger`), elapsed time, expired and capacity-deleted row counts, available DB / WAL bytes before and after maintenance (`FileSizes`, 0 when WAL is absent), whether the checkpoint was blocked, pages reclaimed, whether the threshold is still exceeded and the outcome (`MaintenanceOutcome`: complete, partially reclaimed, unreclaimed, or failed with `StorageFailure`). Startup, periodic and manual maintenance all update the latest report. A failed reclamation may still return a report; when the maintenance request cannot be submitted to the worker, returns `LogError::Worker`. |
| `FlushOutcome` | `Written` means all records enqueued before the barrier have been committed to SQLite and there are no known drops or write failures in that range. `Degraded` means the barrier is confirmed processed or the writer thread is unavailable and the barrier range includes fallback, drops or write failures. Drop ranges count from the start of this run. `TimedOut` means the barrier was not confirmed by the deadline and in-flight writes continue. |
| `previous_run` and `PreviousRun` | Return the most recent other run's read-only ID, start and end times, heartbeat, exit determination and `panic_observed()`, plus a nullable redacted report path. `panic_observed()` is true when a panic was recorded, even if that run later shut down normally and `exit()` is `Clean`; `ui` still warns that an application exception was recorded during the previous run based on this. Returns `None` when the available records are missing; query the failure reason from `status()`. `previous_run()` may block while reading run evidence and must only be called in the background. |
| `ExportRange`, `DiagnosticsReport` | Scope, limit, streaming writes and cancellation rules are in [diagnostics export](#diagnostics-export). Returns the export directory, log record count, whether the record limit truncated it and the generated files. An empty scope, a conflict with an existing name or an IO failure returns `Export` without overwriting existing files; cancellation returns `ExportCancelled`. |
| `database_path` | Borrow the configured main database path; the path itself does not mean the database is queryable. |

Cross-crate data structures keep private fields and take parameters through constructors or builders and read results through accessors. v1 uses `info_span!` and `Instrument`, and downstream compilation verifies the macro re-exports.

### Required ports

None. The configuration directory is passed in by `app`, and tests use temporary directories and injectable clocks, writers and failure environments.

### Events and errors

- `LogError` (`#[non_exhaustive]`) provides `Directory`, `Database`, `Corrupt`, `InvalidFilter`, `InvalidRetention`, `InvalidSizeThreshold`, `InvalidEvents`, `FilterPinned`, `Export`, `ExportCancelled`, `Worker`, `AlreadyInitialized`. Query, export, startup and maintenance failures are distinguished by type, and caller-facing descriptions carry no raw paths, underlying messages or content.
- Drop, degradation, maintenance and suspected-abnormal states are passed by `app` to `ui`, which localizes them by type. Events related to writing the database never loop back to the subscriber.

### Data format

- The startup failure file is a five-line `key=value` text at `<directory>/openflow-startup-failure.txt`, see [startup failure file](#startup-failure-file).
- SQLite identifies this module's database with `application_id = 0x4f464c47` and manages the version with `user_version`. A database with a mismatched identifier or a newer version is kept as it is and reported unreadable. The old `app.log` has no import dependency.
- Diagnostics bundle v1 is a directory created exclusively under `<log directory>/exports/`, containing `logs.jsonl`, `runs.json`, `system.json` and redacted `crash-*.txt` files matching the filter scope. `gpu_backend` in `runs.json` is only `metal`, `vulkan`, `dx12` or empty. Each structure is generated from an allowlist and reads only non-symlink files created by this module. On failure, only unfinished files created by this export are cleaned up.

### Concurrency and threading

- `LogHandle` is shareable across threads. The write connection is owned by the writer thread; read queries and exports use short read transactions and run in the background. Queries, exports, `next_timeout`, maintenance, flush and normal shutdown while holding the guard never wait on the GPUI foreground thread.
- Logging methods and live streams have no dependency on waiting for the database. Maintenance proceeds in bounded batches, and the first phase has no public progress stream. Diagnostics export is limited to the time or run scope the user selected, has a record limit, and checks the cancellation callback between batches.

### Stability

Keep the meaning of errors and results stable; new states are carried by extensible types. The workspace implementation is delivered per this contract and the on-disk formats.

## Requirements for other modules

- Use the re-exported logging macros, except in `types`, `logging` itself and `library/`. `library/` may use `tracing` from the same dependency source directly.
- `ui` registers the canvas performance vocabulary from `crates/ui/src/canvas/perf.rs`: events `canvas.perf_frame`, `canvas.perf_frame_content`, `canvas.perf_gesture`, `canvas.perf_hit_test`, `canvas.perf_projection`, `canvas.perf_graph`, `canvas.perf_thumbnail`, `canvas.perf_thumbnail_failed`, `canvas.perf_minimap`, `canvas.perf_open`, `canvas.perf_open_read`, `canvas.perf_save`, `canvas.perf_save_detail`, `canvas.perf_history`, `canvas.perf_paste`, `canvas.perf_import`, `canvas.perf_interaction`, `canvas.perf_slow_frame` and `canvas.perf_slow_operation`, all on the target `canvas::perf`. `canvas.md` owns their fields, levels, thresholds and record modes; this module only validates and stores them.
- Use `task_id` and `session_id` to correlate execution chains; `project_id` uses an identifier that contains no local paths. Secrets are held by `Secret`, and raw secrets and user content are excluded at every level.
- Every crate publishes `pub const LOG_EVENTS: LogEvents`, registers all of its event names and extra numeric fields, and asserts in tests that every event name and field name has valid syntax. The message is the event name itself (`info!(task_id = %id, "providers.task_started")`). Field values use direct values or formatted values of allowlisted text fields (such as `task_id = %id`); `logging` formats with bounds first and then validates against the fixed shape. Unregistered messages, `Debug` of non-allowlisted fields, free-form messages and overlong formatted values are dropped. When a new text field value is needed, do not widen the allowlist; distinguish the case with an event name instead (`connectors.a2a_card_fetched`).
- The agent's run identity `RunId` is logged as `agent_run_id = %id`. `run_id` is reserved for this module's process run and must not be written by callers.
- When logging `AppError`, use `error.code`, `error.id` and `error.causes`: `error.code` is `<crate>.<name>`, `error.id` is a UUID, and `error.causes` is a comma-separated list of at most 8 error codes. Dotted field names are written as `"error.code" = value` in `tracing` macros, and the field list may be wrapped in `{ ... }`. Do not log `external_message`, and do not put the text of `source` into these fields.
- `app` initializes logging before GPUI and holds the `LogGuard`. It reads results when initiating diagnostics export and during normal shutdown; `ui` distinguishes degraded, timed out, panic observed and suspected abnormal.
- Before `init`, `app` injects every crate's `LOG_EVENTS` through `LogConfig::with_events`, and passes the persisted filter rules and retention days through `with_filter` and `with_retention_days`; the settings keys are defined by `app` ([app data formats](app.md#data-formats)).
- When `init` returns an error, `app` calls `record_startup_failure` (with `app`'s `startup_directory` as the directory) and continues starting, records the application state `app.logging_unavailable`, and `ui` shows a hint and an entry point to open that directory. Failures before the window appears can only rely on the startup failure file.
- When `set_filter` returns `FilterPinned`, `app` does not rewrite the persisted filter setting, and `ui` disables the filter setting per `filter_source()` and explains that it comes from the environment variable.
- After the graphics backend is determined, `app` calls `set_gpu_backend` once.
- Diagnostics export runs in the background, `app` supplies the cancellation callback, and on success hands `DiagnosticsReport::directory()` to `ui` to show in the file manager.

## Acceptance and testing

Acceptance conditions follow. Tests run in temporary directories or child processes and use handcrafted logs and secret markers.

| Coverage item | Execution and passing conditions |
|---|---|
| Privacy | Inject synthetic secrets, project paths and content into events, spans, third-party messages and panic payloads. Search for them one by one in SQLite, WAL, subscriptions, stderr, fallback and exports, expecting every marker to be absent. Also check that useful fields remain queryable using retained state and ID samples. |
| Expiry and capacity | Drive 7-day retention and hourly maintenance with a clock, create samples where only the WAL pushes the total over the line, and verify the maintenance report reflects actual row counts and before/after byte sizes. When a long read transaction blocks the checkpoint, report partial reclamation or still over threshold, then verify reclaimable bytes after the read transaction is released, without blindly deleting on repeated triggers. |
| Drops and flush | Pause the writer, fill both queues and create an ordinary event flood, and check high-priority capacity retention, two-level counting, the recovery summary and commit order. The barrier covers in-flight transactions and both queues; synthesize commit, fallback failure, abandoned writes and timeouts and observe the three outcomes respectively. |
| Recovery and concurrency | Two processes on the same machine query, write and maintain concurrently; separately simulate SQLite locks, no permission, disk write failures, explicit corruption and a future version, confirming the original database and WAL are kept per each branch. Verify query paging and independent counting per subscriber. |
| Panic and heartbeat | A standalone test binary installs the real hook, triggers a panic while holding logging-related locks, uses a parent-process deadline to detect deadlocks, and checks that the payload produces no output. When evidence can be saved, verify the panic marker and the redacted report. Simulate normal exit, forced termination, sleep / suspension and heartbeat renewal, distinguishing confirmed evidence, suspected and unknown. |
| Event vocabulary | Registered event names and numeric fields are stored as-is, unregistered messages become `log event`; event names whose crate segment does not match the target module are replaced; an invalid vocabulary makes `init` return `InvalidEvents`; `agent_run_id` accepts only UUIDs; caller-written `run_id` is dropped; `logging.delivery_losses` fields are queryable. |
| Filter rules | A valid `OPENFLOW_LOG` outranks `with_filter` and `set_filter` returns `FilterPinned`; an invalid `OPENFLOW_LOG` lets `init` succeed and reports `EnvironmentRejected`; when unset, `set_filter` takes effect and keeps the old value on invalid input. |
| Diagnostics export | The export directory appears only under `<log directory>/exports/` with permissions 0700; an empty scope or a same-name directory fails without overwriting; `max_records` truncation keeps the newest records and sets `truncated()`; the cancellation callback takes effect between batches, cleans up this export's files and preserves replaced items; the `to` upper bound intersects with `run`. |
| Startup failure file | After `init` fails on an unusable log directory or an invalid retention value, `record_startup_failure` writes five fixed lines that contain no paths; symlinks and multi-link targets are rejected; repeated writes keep only the most recent. |
| Initialization and platform | Use separate processes to cover the global subscriber, bridge registration conflicts, dynamic filtering and invalid settings. Test log directory permissions, files in use, WAL, the stderr hint when the fallback file fails and the exit deadline on macOS, Windows and Linux respectively. |
| Performance | Openflow same-machine baselines are in the [migration plan](../../migration/MIGRATION_PLAN.md#12-metrics-measure-the-baseline-first-then-set-targets). Measure production call latency, queue peaks and GPUI input latency separately with logging off, under normal high frequency, with queues saturated and with the writer thread blocked; measure keyword `LIKE` query latency on 7 days of retained data; measure diagnostics export duration and peak memory against a log database close to the 500 MB capacity threshold, and confirm the default record limit from that. macOS 15.8.3 / Intel Core i5-8259U / rustc 1.100.1 / debug measurements: logging off p99 0.092 µs; normal p99 32.4 µs, max 18.9 ms; saturated p99 8.6 µs, max 11.8 ms, 1,581,386 records dropped; writer blocked p99 9.8 µs, flush returns `Degraded`. 7-day 2-million-row database: keyword p95 437 ms, `project_id` 22 ms, `task_id` 180 ms. Diagnostics export (release): before the `logs(run_id, id)` index, a 1,075,000-row / 483,095,904-byte database takes 67.19 s for the default 100,000 records and 1,438.19 s for the 1,000,000 limit; after adding the index the same database takes 1.74 s and 12.47 s respectively, peak RSS 6.62–6.67 MiB, cancellation response 0.31 s, and the original database size is unchanged before and after export; a rebuilt 959,500-row / 482,776,656-byte database exports all 959,500 records at the limit in 15.15 s. The default and maximum limits stay at 100,000 / 1,000,000. GPUI input latency is still measured jointly by `app`/`ui`. |

## Open questions

- **Log directory and permissions (project owner decision)**: recommended are macOS `~/Library/Logs/Openflow/`, Windows `%LOCALAPPDATA%\Openflow\logs`, Linux `$XDG_STATE_HOME/openflow/logs`. Once chosen, verify directory and file permissions readable only by the authorized user.
- **Project identity**: if a stable ID must be derived from a path, `app` evaluates the on-machine salt and anonymous export behavior.
