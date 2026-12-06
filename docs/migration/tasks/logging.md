# logging 可执行施工单

## 1. 概述

`logging` 提供 P0 结构化日志采集、脱敏与 SQLite 后台写入。它为调用方提供实时流、历史查询、保留维护、降级状态和诊断导出。接口语义、数据格式及平台验收以 [logging 模块规格](../modules/logging.md) 为准。

## 2. 实施规则

1. 在独立 git worktree 实施。只改分配到的路径。T1 引入下列清单所列的已批准依赖并生成锁文件，后续任务沿用这些依赖。
2. 从仓库根复制每个标明路径的完整内容。代码无注释，生产源文件禁止 `unwrap()`、`panic!` 和 `unsafe`。所有测试使用合成数据、临时目录和独立子进程，真实日志全局状态只在子进程中安装。
3. 每项任务运行 `cargo build -p logging --locked` 和本任务列出的测试。全部任务完成后执行 §7。只用 debug 构建。中间阶段因尚未接入的类型和函数可能有 Rust `dead_code` 警告，完成后要通过 Clippy，途中不要压掉这些警告。
4. 日志初始化要先于桌面入口加载。用 `git show master:apps/desktop/src/bootstrap.ts` 核对 Windows `console` 包装与其后的 `import("./index")`。旧 `app.log` 原位保留，T10 用合成旧文件检查。用 `git show master:apps/server/src/utils/media/debug.ts` 读 `runProviderSource`，延续有界采集和脱敏原则。原生版日志字段、存储和诊断包采用 [logging 契约](../modules/logging.md)。
5. 实际注册、受控故障和生命周期由 `logging` 独立验证。它无外部业务端口。`app` 在 GPUI 前调用 `init` 并持有 guard，接入和 UI 文案的测试见 §7。
6. 事件词表、过滤规则优先级、诊断导出（目的地、范围、记录上限、取消）、启动失败文件、`GpuBackend`、`LogQuery::with_project_id` 与 `PreviousRun::panic_observed` 以 [模块规格](../modules/logging.md) 为准。T1、T2、T4、T6、T7、T8、T10 的代码块按这些规则改写，对应任务见 [修复施工单](remediation.md#logging) 的 LOG-1 至 LOG-5。

## 3. 依赖图与并行批次

| 批次 | 同批可并行 | 前置及交接 |
|---|---|---|
| 0 | T1 脚手架 | 提供公共数据类型、模块声明、占位和锁文件。 |
| 1 | T2 脱敏、T3 实时环、T4 SQLite、T5 回退、T9 panic | 各依赖 T1。仅替换各自占位。 |
| 2 | T6 写线程、T7 诊断导出 | T6 依赖 T3 的持锁测试探针及 T4、T5、T9 的生产接口。T7 依赖 T1 的版本白名单和 T4、T9 的生产接口。 |
| 3 | T8 采集层 | T2、T3、T6。 |
| 4 | T10 装配与验收 | T1–T9。T10 独占集成测试文件。 |

每项任务的代理提交所负责文件。模块负责人按批合并，在每批末尾运行本批测试和 `cargo build -p logging --locked`。T1 统一更改 crate 根、共享契约、清单和锁文件。其余任务不得并发改动这些文件。

## 4. 最终文件树

| 仓库根路径 | 职责 |
|---|---|
| `Cargo.lock` | 记录已解析的依赖和源校验。 |
| `crates/logging/Cargo.toml` | 声明依赖与 crate 根。 |
| `crates/logging/src/logging.rs` | 声明模块，公开契约。 |
| `crates/logging/src/contracts.rs` | 公共数据类型、结果、配置和读写共用转换。 |
| `crates/logging/src/redact.rs` | `Secret`、结构化字段及元数据白名单。 |
| `crates/logging/src/live.rs` | 共享实时环与订阅游标。 |
| `crates/logging/src/database.rs` | SQLite、运行证据、短读、保留和恢复。 |
| `crates/logging/src/fallback.rs` | 有界回退文本。 |
| `crates/logging/src/writer.rs` | 两路队列、flush 屏障、维护调度及后台落盘。 |
| `crates/logging/src/diagnostics.rs` | 有界导出和失败清理。 |
| `crates/logging/src/layer.rs` | `tracing` 字段访问与采集。 |
| `crates/logging/src/crash.rs` | 无锁 panic 标志及白名单报告。 |
| `crates/logging/src/handle.rs` | 全局装配和 `LogHandle`、`LogGuard`。 |
| `crates/logging/tests/logging.rs` | 独立进程与公共 API 验收。 |

## 5. 数据流

`tracing` 和桥接后的 `log` 经 T8 过滤并由 T2 清洗。同一份安全记录进入 T3 的共享环和 T6 的分级队列。T6 经 T4 提交 SQLite，失败时经 T5 尝试回退。T9 的 hook 只设置标志，由 T6 生成固定结构的报告并保存运行证据。T7 通过 T4 分批查询已落库的日志与运行证据，由 T10 暴露公共接口。

## 6. 任务

每项任务的完整代码块给出该步引入的类型、函数和精确签名。段落中的调用方和结果约定适用于后续任务。命令输出中的测试数按当前平台和测试目标解释。

### T1 脚手架与共享契约

- **目的**　固定后续各任务共享的数据和公共签名，让每批能独立编译。
- **前置**　从 `rust` 的 logging 占位 crate 开始。
- **文件与接口**　修改 `crates/logging/Cargo.toml`、`crates/logging/src/logging.rs`、`crates/logging/src/contracts.rs` 和根 `Cargo.lock`。创建本节列出的占位文件。公共接口由 `contracts.rs` 导出。内部 `RunInfo` 保存 UTC Unix 微秒的运行证据，`LogRecord` 的内存行 ID 可空，`LogQuery` 的内部上界用于诊断分页。`safe_version(&str) -> String` 为诊断、panic 报告和初始化保留数字版本核心。
- **步骤**
  1. 将 `crates/logging/Cargo.toml`、crate 根和 `contracts.rs` 整体替换为下列内容。
  2. 创建 `crates/logging/src/redact.rs`、`crates/logging/src/live.rs`、`crates/logging/src/handle.rs` 为下列占位内容。创建 `crates/logging/src/crash.rs`、`crates/logging/src/database.rs`、`crates/logging/src/diagnostics.rs`、`crates/logging/src/fallback.rs`、`crates/logging/src/layer.rs`、`crates/logging/src/writer.rs` 为空文件。后续任务整体替换各自占位。
  3. 执行 `cargo build -p logging` 为新增依赖更新根 `Cargo.lock`。检查锁文件仅增加 logging 所需的依赖，提交锁文件。再次执行 `cargo build -p logging --locked`。
- **注意事项**　占位的 `init` 固定返回 `LogError::Worker`。类型化错误只带安全类别。配置在 T10 验证，内部时间转换与旧运行判断由 T4、T6 和 T10 调用。无业务日志，工作线程尚未装配。无新增 UI 文案，错误映射见本节末。
- **测试**　`contracts::tests::run_exit_uses_persisted_evidence_before_stale_heartbeat` 覆盖四种退出判定、120 秒严格边界和强证据优先级。另用临时下游 crate 只声明 `logging` 路径依赖，检查 `info_span!`、`Span`、`Instrument`、`event!` 和 `info!` 可编译。
- **完成条件**　`cargo test -p logging --locked --lib contracts::tests` 通过 1 项，`cargo build -p logging --locked` 及下游 `cargo check` 退出 0。

**代码**

#### `crates/logging/Cargo.toml`

```toml
[package]
name = "logging"
version.workspace = true
edition.workspace = true
license.workspace = true
publish.workspace = true

[lib]
path = "src/logging.rs"

[dependencies]
rusqlite = { version = "0.43", features = ["bundled"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
tracing = "0.1"
tracing-log = "0.2"
tracing-subscriber = { version = "0.3", default-features = false, features = ["env-filter", "registry", "std"] }

[dev-dependencies]
log = "0.4"
```

#### `crates/logging/src/logging.rs`

```rust
mod crash;
mod database;
mod diagnostics;
mod fallback;
mod handle;
mod layer;
mod live;
mod redact;
mod writer;

pub mod contracts;

pub use contracts::*;
```

#### `crates/logging/src/contracts.rs`

```rust
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub use tracing::{
    Instrument, Level, Span, debug, debug_span, error, error_span, event, info, info_span, span,
    trace, trace_span, warn, warn_span,
};

pub use crate::handle::{LogGuard, LogHandle, init};
pub use crate::live::LogStream;
pub use crate::redact::Secret;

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
}

impl LogConfig {
    pub fn new(directory: impl Into<PathBuf>, app_version: impl Into<String>) -> Self {
        Self {
            directory: directory.into(),
            app_version: app_version.into(),
            filter: if cfg!(debug_assertions) {
                "debug"
            } else {
                "info"
            }
            .into(),
            retention_days: 7,
            max_database_bytes: 500_000_000,
            live_capacity: 5000,
            urgent_capacity: 2048,
            normal_capacity: 8192,
            fallback_bytes: 5_000_000,
            stderr: cfg!(debug_assertions),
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
    #[error("Diagnostic export failed")]
    Export,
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
pub enum ExportRange {
    Since(SystemTime),
    Run(String),
}

#[derive(Debug, Clone)]
pub struct DiagnosticsReport {
    pub(crate) directory: PathBuf,
    pub(crate) record_count: u64,
    pub(crate) files: Vec<PathBuf>,
}

impl DiagnosticsReport {
    pub fn directory(&self) -> &Path {
        &self.directory
    }
    pub fn record_count(&self) -> u64 {
        self.record_count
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
}
```

#### `crates/logging/src/redact.rs`（T1 占位）

```rust
pub struct Secret<T>(T);

impl<T> Secret<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &T {
        &self.0
    }

    pub fn into_inner(self) -> T {
        self.0
    }
}
```

#### `crates/logging/src/live.rs`（T1 占位）

```rust
use std::time::Duration;

use crate::LogRecord;

pub struct LogStream;

impl LogStream {
    pub fn try_next(&self) -> Option<LogRecord> {
        None
    }

    pub fn next_timeout(&self, _timeout: Duration) -> Option<LogRecord> {
        None
    }

    pub fn dropped(&self) -> u64 {
        0
    }
}
```

#### `crates/logging/src/handle.rs`（T1 占位）

```rust
use std::path::Path;
use std::time::Duration;

use crate::{
    DiagnosticsReport, ExportRange, FlushOutcome, LogConfig, LogError, LogPage, LogQuery,
    LogStatus, LogStream, MaintenanceReport, PreviousRun,
};

#[derive(Clone)]
pub struct LogHandle {
    status: LogStatus,
    stream: fn() -> LogStream,
}

pub struct LogGuard;

pub fn init(_config: LogConfig) -> Result<(LogHandle, LogGuard), LogError> {
    Err(LogError::Worker)
}

impl LogHandle {
    pub fn set_filter(&self, _directives: &str) -> Result<(), LogError> {
        Err(LogError::Worker)
    }

    pub fn set_retention_days(&self, _days: u32) -> Result<(), LogError> {
        Err(LogError::Worker)
    }

    pub fn subscribe(&self) -> LogStream {
        (self.stream)()
    }

    pub fn query(&self, _query: LogQuery) -> Result<LogPage, LogError> {
        Err(LogError::Worker)
    }

    pub fn previous_run(&self) -> Option<PreviousRun> {
        None
    }

    pub fn status(&self) -> LogStatus {
        self.status.clone()
    }

    pub fn flush(&self, _timeout: Duration) -> FlushOutcome {
        FlushOutcome::Degraded
    }

    pub fn run_maintenance(&self) -> Result<MaintenanceReport, LogError> {
        Err(LogError::Worker)
    }

    pub fn export_diagnostics(
        &self,
        _range: ExportRange,
        _destination: &Path,
    ) -> Result<DiagnosticsReport, LogError> {
        Err(LogError::Worker)
    }

    pub fn database_path(&self) -> &Path {
        Path::new("")
    }
}
```


### T2 有界脱敏

- **目的**　从入口限制可进入任何落点的内容，防止录下密钥、任意文本和用户路径。
- **前置**　T1 的契约和 `Secret` 占位。
- **文件与接口**　修改 `crates/logging/src/redact.rs`。替换 `Secret<T>` 并提供 T8 的有界白名单函数。
- **步骤**
  1. 用下列完整内容替换 `crates/logging/src/redact.rs`。
  2. 执行本项测试与 debug 构建。
- **注意事项**　来自调用方的自定义 `Debug` 由 T8 丢弃；白名单文本字段的格式化值在 T8 有界格式化后仍按这里的形状校验。安全 ID 使用白名单形状，版本只保留数字版本核心。无日志，无 i18n，纯转换。
- **测试**　验证 `Secret` 的固定格式、不支持或敏感字段、允许的 ID 与元数据形状。
- **完成条件**　`cargo test -p logging --locked --lib redact::tests` 通过 3 项，debug 构建退出 0。

**代码**

#### `crates/logging/src/redact.rs`

```rust
use std::fmt;

const REDACTED: &str = "[redacted]";
const MODULES: &[&str] = &[
    "agent",
    "app",
    "canvas",
    "connectors",
    "local_models",
    "logging",
    "media",
    "node_graph",
    "plugins",
    "providers",
    "rich_text",
    "scene",
    "text",
    "trumanmap",
    "types",
    "ui",
    "workspace",
];

pub struct Secret<T>(T);

impl<T> Secret<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &T {
        &self.0
    }

    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> fmt::Debug for Secret<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(REDACTED)
    }
}

impl<T> fmt::Display for Secret<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(REDACTED)
    }
}

pub(crate) fn safe_module(target: &str) -> Option<&'static str> {
    MODULES.iter().copied().find(|module| {
        target == *module
            || target
                .strip_prefix(*module)
                .is_some_and(|suffix| suffix.starts_with("::"))
    })
}

fn decimal_identifier(value: &str) -> bool {
    (1..=20).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn safe_identifier(value: &str, prefix: &str) -> bool {
    decimal_identifier(value)
        || value.strip_prefix(prefix).is_some_and(decimal_identifier)
        || uuid(value)
}

fn error_code_segment(value: &str) -> bool {
    value
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn error_code(value: &str) -> bool {
    if value.len() > 96 {
        return false;
    }
    let mut segments = value.split('.');
    let Some(module) = segments.next() else {
        return false;
    };
    let Some(name) = segments.next() else {
        return false;
    };
    segments.next().is_none() && error_code_segment(module) && error_code_segment(name)
}

fn error_causes(value: &str) -> bool {
    if value.is_empty() {
        return true;
    }
    let mut count = 0;
    for code in value.split(',') {
        count += 1;
        if count > 8 || !error_code(code) {
            return false;
        }
    }
    true
}

pub(crate) fn identifier_field(name: &str) -> bool {
    matches!(name, "task_id" | "session_id" | "project_id")
}

pub(crate) fn text_field_name(name: &str) -> bool {
    matches!(
        name,
        "task_id"
            | "session_id"
            | "project_id"
            | "state"
            | "status"
            | "error.code"
            | "error.id"
            | "error.causes"
    )
}

pub(crate) fn safe_text_field(name: &str, value: &str) -> bool {
    match name {
        "task_id" => safe_identifier(value, "task-"),
        "session_id" => safe_identifier(value, "session-"),
        "project_id" => safe_identifier(value, "project-"),
        "error.code" => error_code(value),
        "error.id" => uuid(value),
        "error.causes" => error_causes(value),
        "state" | "status" => matches!(
            value,
            "starting"
                | "running"
                | "queued"
                | "waiting"
                | "completed"
                | "success"
                | "failed"
                | "error"
                | "cancelled"
                | "stopped"
                | "degraded"
                | "retrying"
        ),
        _ => false,
    }
}

pub(crate) fn safe_number_field(name: &str) -> bool {
    matches!(
        name,
        "attempt"
            | "bytes"
            | "count"
            | "duration_ms"
            | "duration_us"
            | "elapsed_ms"
            | "elapsed_us"
            | "retry_count"
            | "size"
            | "size_bytes"
            | "status_code"
    )
}

pub(crate) fn safe_message(value: &str) -> Option<&str> {
    match value {
        "app started" | "app stopped" | "project opened" | "project saved" | "task started"
        | "task finished" | "task cancelled" | "request finished" | "export finished" => {
            Some(value)
        }
        _ => None,
    }
}

pub(crate) fn safe_span_name(value: &str) -> &str {
    match value {
        "task" | "session" | "run" | "query" | "request" | "export" => value,
        _ => "span",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::safe_version;

    #[test]
    fn secret_formatting_does_not_require_formatting_the_inner_value() {
        struct NoFormatting;

        let secret = Secret::new(NoFormatting);
        assert_eq!(format!("{secret:?} {secret}"), "[redacted] [redacted]");
        let _: &NoFormatting = secret.expose();
        let NoFormatting = secret.into_inner();
    }

    #[test]
    fn text_and_identifier_allowlists_reject_sensitive_shapes() {
        assert!(safe_text_field("task_id", "task-1"));
        assert!(safe_text_field(
            "session_id",
            "423a8e7c-fe86-4fa2-afe6-350d64aff801"
        ));
        assert!(safe_text_field("state", "running"));
        for marker in [
            "SYNTHETIC_MARKER",
            "/home/test/project",
            "https://example.test/?key=synthetic",
            "sk-synthetic",
            "ghp_synthetic",
            "task-secret",
            "Bearer synthetic",
            "a".repeat(65).as_str(),
        ] {
            assert!(!safe_text_field("task_id", marker), "{marker}");
        }
        assert!(safe_text_field("error.code", "workspace.path_outside_root"));
        assert!(safe_text_field(
            "error.code",
            "local_models.model_unavailable"
        ));
        assert!(safe_text_field(
            "error.id",
            "423a8e7c-fe86-4fa2-afe6-350d64aff801"
        ));
        assert!(safe_text_field(
            "error.causes",
            "agent.provider_error,providers.timeout"
        ));
        assert!(safe_text_field("error.causes", ""));
        for marker in [
            "PRIVATE_MARKER",
            "/private/path",
            "https://example.test/?key=synthetic",
            "a.b.c",
            "Agent.provider_error",
            "agent.provider error",
            "agent.",
            ".agent",
            "agent.provider_error,",
        ] {
            assert!(!safe_text_field("error.code", marker), "{marker}");
        }
        assert!(!safe_text_field("error.id", "PRIVATE_MARKER"));
        assert!(!safe_text_field(
            "error.causes",
            "agent.a,agent.b,agent.c,agent.d,agent.e,agent.f,agent.g,agent.h,agent.i"
        ));
        assert!(!safe_text_field("body", "running"));
        assert!(!safe_number_field("api_key"));
        assert_eq!(safe_message("private prompt"), None);
        assert!(text_field_name("error.code"));
        assert!(!text_field_name("error.source"));
    }

    #[test]
    fn metadata_uses_fixed_names_and_the_numeric_version_core() {
        assert_eq!(safe_version("1.2.3+SYNTHETIC_MARKER"), "1.2.3");
        assert_eq!(safe_version("PRIVATE_MARKER"), "unknown");
        assert_eq!(safe_module("agent::handler"), Some("agent"));
        assert_eq!(safe_module("/private/path"), None);
        assert_eq!(safe_span_name("PRIVATE_MARKER"), "span");
    }
}
```


### T3 共享实时环

- **目的**　在历史库暂不可用时仍提供实时进度，慢订阅者只承担自身的落后计数。
- **前置**　T1 的 `LogRecord` 和 `LogStream` 占位。
- **文件与接口**　修改 `crates/logging/src/live.rs`。 `LiveBuffer::new(usize) -> Self`、`publish(Arc<LogRecord>)` 和 `subscribe(self: &Arc<Self>) -> LogStream` 供 T8/T10 调用。T6 使用仅测试可见的持锁探针。
- **步骤**
  1. 用下列完整内容替换 `crates/logging/src/live.rs`。
  2. 执行本项测试与 debug 构建。
- **注意事项**　订阅从当前末尾开始。发布和 `try_next` 遇到环锁争用立即返回。活跃订阅者的 `dropped()` 包含发布因争用跳过的记录和游标落后导致的覆盖丢失，与写队列计数分开。读者等待用单调时钟计算剩余时间。无日志，无 i18n，调用方消费计数。
- **测试**　两个订阅者分别追踪覆盖丢失，争用时跳过实时发布并计数，等待可被发布唤醒，空环会到期。
- **完成条件**　`cargo test -p logging --locked --lib live::tests` 通过 3 项，debug 构建退出 0。

**代码**

#### `crates/logging/src/live.rs`

```rust
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use crate::contracts::LogRecord;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

#[derive(Default)]
struct Ring {
    end: u64,
    records: VecDeque<Arc<LogRecord>>,
}

#[derive(Default)]
struct Cursor {
    next: u64,
    dropped: u64,
}

impl Cursor {
    fn reconcile(&mut self, ring: &Ring) -> usize {
        let available = ring.end.wrapping_sub(self.next);
        let stored = ring.records.len() as u64;
        let overwritten = available.saturating_sub(stored);
        self.dropped = self.dropped.saturating_add(overwritten);
        self.next = self.next.wrapping_add(overwritten);
        ring.records.len() - available.min(stored) as usize
    }

    fn read(&mut self, ring: &Ring) -> Option<Arc<LogRecord>> {
        let record = ring.records.get(self.reconcile(ring))?.clone();
        self.next = self.next.wrapping_add(1);
        Some(record)
    }
}

pub(crate) struct LiveBuffer {
    capacity: usize,
    ring: Mutex<Ring>,
    changed: Condvar,
    skipped: AtomicU64,
}

impl LiveBuffer {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            ring: Mutex::new(Ring::default()),
            changed: Condvar::new(),
            skipped: AtomicU64::new(0),
        }
    }

    pub(crate) fn subscribe(self: &Arc<Self>) -> LogStream {
        let ring = lock(&self.ring);
        LogStream {
            buffer: self.clone(),
            cursor: Mutex::new(Cursor {
                next: ring.end,
                dropped: 0,
            }),
            skipped_at_subscription: self.skipped.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn publish(&self, record: Arc<LogRecord>) {
        let Some(mut ring) = try_lock(&self.ring) else {
            self.skipped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        let evicted = if ring.records.len() == self.capacity {
            ring.records.pop_front()
        } else {
            None
        };
        ring.records.push_back(record);
        ring.end = ring.end.wrapping_add(1);
        drop(ring);
        self.changed.notify_all();
        drop(evicted);
    }

    #[cfg(test)]
    pub(crate) fn with_locked_ring(&self, run: impl FnOnce()) {
        let _ring = lock(&self.ring);
        run();
    }
}

pub struct LogStream {
    buffer: Arc<LiveBuffer>,
    cursor: Mutex<Cursor>,
    skipped_at_subscription: u64,
}

impl LogStream {
    pub fn try_next(&self) -> Option<LogRecord> {
        let ring = try_lock(&self.buffer.ring)?;
        let record = try_lock(&self.cursor)?.read(&ring)?;
        drop(ring);
        Some((*record).clone())
    }

    pub fn next_timeout(&self, timeout: Duration) -> Option<LogRecord> {
        if timeout.is_zero() {
            return self.try_next();
        }
        let started = Instant::now();
        let mut ring = lock(&self.buffer.ring);
        loop {
            let record = lock(&self.cursor).read(&ring);
            if let Some(record) = record {
                drop(ring);
                return Some((*record).clone());
            }
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return None;
            }
            (ring, _) = self
                .buffer
                .changed
                .wait_timeout(ring, remaining)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn dropped(&self) -> u64 {
        let ring = lock(&self.buffer.ring);
        let mut cursor = lock(&self.cursor);
        cursor.reconcile(&ring);
        let skipped = self
            .buffer
            .skipped
            .load(Ordering::Relaxed)
            .wrapping_sub(self.skipped_at_subscription);
        cursor.dropped.saturating_add(skipped)
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use tracing::Level;

    use super::*;

    fn record(message: &str) -> Arc<LogRecord> {
        Arc::new(LogRecord {
            id: None,
            time: SystemTime::UNIX_EPOCH,
            level: Level::INFO,
            target: String::from("logging"),
            message: message.to_owned(),
            fields: Vec::new(),
            spans: Vec::new(),
            run_id: String::from("run-1"),
            task_id: None,
            session_id: None,
            project_id: None,
        })
    }

    #[test]
    fn subscriptions_keep_independent_loss_counts() {
        let buffer = Arc::new(LiveBuffer::new(2));
        let slow = buffer.subscribe();
        let fast = buffer.subscribe();
        for value in ["first", "second", "third"] {
            buffer.publish(record(value));
            assert_eq!(
                fast.try_next().map(|entry| (entry.message, entry.id)),
                Some((value.to_owned(), None))
            );
        }
        let late = buffer.subscribe();
        assert_eq!(slow.dropped(), 1);
        assert_eq!(fast.dropped(), 0);
        assert_eq!(late.dropped(), 0);
        assert!(late.try_next().is_none());
        assert_eq!(
            slow.try_next().map(|entry| entry.message).as_deref(),
            Some("second")
        );
        assert_eq!(
            slow.try_next().map(|entry| entry.message).as_deref(),
            Some("third")
        );
        assert!(slow.try_next().is_none());
    }

    #[test]
    fn next_timeout_wakes_for_publication_and_expires_with_no_record() {
        let buffer = Arc::new(LiveBuffer::new(2));
        let stream = buffer.subscribe();
        std::thread::scope(|scope| {
            scope.spawn(|| buffer.publish(record("queued")));
            assert_eq!(
                stream
                    .next_timeout(Duration::from_secs(2))
                    .map(|entry| entry.message)
                    .as_deref(),
                Some("queued")
            );
        });
        assert!(stream.next_timeout(Duration::from_millis(1)).is_none());
    }

    #[test]
    fn contention_skips_live_record_without_waiting_or_charging_later_subscribers() {
        let buffer = Arc::new(LiveBuffer::new(1));
        let existing = buffer.subscribe();
        let (finished, received) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let held_ring = lock(&buffer.ring);
            scope.spawn(|| {
                buffer.publish(record("skipped"));
                finished
                    .send(existing.try_next().is_none())
                    .expect("report");
            });
            let result = received.recv_timeout(Duration::from_secs(2));
            drop(held_ring);
            assert!(result.expect("publish and try_next did not wait"));
        });

        let later = buffer.subscribe();
        buffer.publish(record("evicted"));
        buffer.publish(record("kept"));
        assert_eq!(existing.dropped(), 2);
        assert_eq!(later.dropped(), 1);
        assert_eq!(
            later.try_next().map(|entry| entry.message).as_deref(),
            Some("kept")
        );
    }
}
```


### T4 SQLite、保留与恢复

- **目的**　保证并发读写、保留和损坏恢复有明确安全边界，提供可以核对的实际容量与维护结果。
- **前置**　T1 的数据结构、时间转换和错误。
- **文件与接口**　修改 `crates/logging/src/database.rs`。 `open_reader/open_writer(&Path) -> Result<Database, StorageFailure>` 取得连接及恢复租约。T6 调用 `insert_run`、`write_batch`、`update_run`、`maintain` 和 `file_sizes`。T7/T10 调用 `query`、`max_record_id`、`runs`、`previous_run`。语句执行、测量、锁争用和隔离分别映射为类型化类别。
- **步骤**
  1. 用下列完整内容替换 `crates/logging/src/database.rs`。
  2. 执行本项测试与 debug 构建。
- **注意事项**　建库时同时写入应用标识和模式版本，已有库的标识不符时使用降级路径，保留原库。初始化后验证 WAL 和 `synchronous=NORMAL`。恢复租约覆盖连接寿命。只在打开或检查得到明确损坏且重新取得排他租约时隔离。保留 `logs.recovery-pending` 表示中途失败，拒绝启动新库。限制删除与回收预算，报出实际 DB/WAL 字节。勿将 checkpoint 受读者阻塞当作可继续删行的依据。无递归日志，映射 `Database`、`Corrupt`、`Directory` 和维护状态。
- **测试**　合成数据库覆盖链接 SQLite 版本、参数绑定和分页、保留边界、WAL 越线与长读事务、未来版本、同版本非本模块数据库的原样保留、重复登记、Unix 硬链接及隔离失败。
- **完成条件**　`cargo test -p logging --locked --lib database::tests` 通过 10 项（Unix，Windows 跳过 Unix 硬链接用例），debug 构建退出 0。

**代码**

#### `crates/logging/src/database.rs`

```rust
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::types::{Type, Value};
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Row, params, params_from_iter,
};

use crate::contracts::{
    ExportRange, FileSizes, LogPage, LogQuery, LogRecord, MaintenanceOutcome, MaintenanceReport,
    MaintenanceTrigger, RunInfo, StorageFailure, level_number, micros_to_time, now_micros,
    number_level, time_to_micros,
};

const SCHEMA_VERSION: i64 = 1;
const APPLICATION_ID: i64 = 0x4f46_4c47;
const BUSY_TIMEOUT: Duration = Duration::from_millis(100);
const MAINTENANCE_TIME: Duration = Duration::from_millis(500);
const MAINTENANCE_BATCHES: u8 = 8;
const EXPIRATION_BATCH: usize = 5000;
const CAPACITY_BATCH: usize = 128;
const RECOVERY_FILES: [&str; 4] = ["-wal", "-shm", "-journal", ""];
const LEASE_FILE: &str = "logs.recovery-lock";
const PENDING_FILE: &str = "logs.recovery-pending";
const MAINTENANCE_FILE: &str = "logs.maintenance-lock";
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

const SCHEMA: &str = "
CREATE TABLE runs (
    run_id TEXT PRIMARY KEY,
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    heartbeat INTEGER,
    panic_observed_at INTEGER,
    version TEXT NOT NULL,
    os TEXT NOT NULL,
    arch TEXT NOT NULL,
    gpu_backend TEXT
);
CREATE TABLE logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL,
    level INTEGER NOT NULL CHECK (level BETWEEN 1 AND 5),
    target TEXT NOT NULL,
    message TEXT NOT NULL,
    fields TEXT NOT NULL,
    spans TEXT NOT NULL,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    task_id TEXT,
    session_id TEXT,
    project_id TEXT
);
CREATE INDEX logs_oldest ON logs(ts, id);
CREATE INDEX logs_run_time ON logs(run_id, ts);
CREATE INDEX runs_started ON runs(started_at, run_id);
";

pub(crate) struct Database {
    connection: Connection,
    path: PathBuf,
    _lease: File,
}

fn sqlite_failure(error: rusqlite::Error) -> StorageFailure {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => StorageFailure::Corrupt,
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => StorageFailure::Busy,
        Some(ErrorCode::PermissionDenied | ErrorCode::ReadOnly) => StorageFailure::Permission,
        Some(ErrorCode::DiskFull) => StorageFailure::Full,
        _ => StorageFailure::Database,
    }
}

fn io_failure(error: io::Error) -> StorageFailure {
    match error.kind() {
        ErrorKind::PermissionDenied => StorageFailure::Permission,
        ErrorKind::StorageFull => StorageFailure::Full,
        ErrorKind::WouldBlock => StorageFailure::Busy,
        _ => StorageFailure::Directory,
    }
}

fn lock_failure(error: TryLockError) -> StorageFailure {
    match error {
        TryLockError::WouldBlock => StorageFailure::Busy,
        TryLockError::Error(error) => io_failure(error),
    }
}

fn optional_metadata(path: &Path) -> Result<Option<Metadata>, StorageFailure> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            #[cfg(unix)]
            if metadata.nlink() != 1 {
                return Err(StorageFailure::Directory);
            }
            Ok(Some(metadata))
        }
        Ok(_) => Err(StorageFailure::Directory),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_failure(error)),
    }
}

fn private_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    #[cfg(windows)]
    options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    options
}

fn lock_file(path: &Path) -> Result<File, StorageFailure> {
    optional_metadata(path)?;
    let file = private_file_options()
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(io_failure)?;
    let opened = file.metadata().map_err(io_failure)?;
    let current = optional_metadata(path)?.ok_or(StorageFailure::Directory)?;
    if !opened.is_file() || !current.is_file() {
        return Err(StorageFailure::Directory);
    }
    #[cfg(unix)]
    if opened.nlink() != 1 || (opened.dev(), opened.ino()) != (current.dev(), current.ino()) {
        return Err(StorageFailure::Directory);
    }
    Ok(file)
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn check_files(path: &Path) -> Result<Option<Metadata>, StorageFailure> {
    if optional_metadata(&path.with_file_name(PENDING_FILE))
        .map_err(|_| StorageFailure::Isolation)?
        .is_some()
    {
        return Err(StorageFailure::Isolation);
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        optional_metadata(&sidecar(path, suffix))?;
    }
    optional_metadata(path)
}

fn connect(path: &Path, writable: bool) -> Result<Connection, StorageFailure> {
    let mode = if writable {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let connection = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)
        .map_err(sqlite_failure)?;
    connection
        .busy_timeout(BUSY_TIMEOUT)
        .map_err(sqlite_failure)?;
    Ok(connection)
}

fn version(connection: &Connection) -> Result<i64, StorageFailure> {
    let version = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(sqlite_failure)?;
    if version <= SCHEMA_VERSION {
        Ok(version)
    } else {
        Err(StorageFailure::FutureSchema)
    }
}

fn application_id(connection: &Connection) -> Result<i64, StorageFailure> {
    connection
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .map_err(sqlite_failure)
}

fn check_application_id(connection: &Connection) -> Result<(), StorageFailure> {
    if application_id(connection)? == APPLICATION_ID {
        Ok(())
    } else {
        Err(StorageFailure::Database)
    }
}

fn connect_versioned(path: &Path, writable: bool) -> Result<Option<Connection>, StorageFailure> {
    if check_files(path)?.is_none() {
        return Ok(None);
    }
    let reader = connect(path, false)?;
    if version(&reader)? != SCHEMA_VERSION {
        return Ok(None);
    }
    check_application_id(&reader)?;
    let connection = if writable {
        drop(reader);
        let connection = connect(path, true)?;
        configure_wal(&connection)?;
        connection
            .execute_batch("PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")
            .map_err(sqlite_failure)?;
        connection
    } else {
        reader
    };
    Ok(Some(connection))
}

fn open_versioned(
    path: &Path,
    lease: File,
    writable: bool,
) -> Result<Option<Database>, StorageFailure> {
    match connect_versioned(path, writable) {
        Ok(Some(connection)) => Ok(Some(Database {
            connection,
            path: path.to_owned(),
            _lease: lease,
        })),
        result => {
            lease.unlock().map_err(io_failure)?;
            result.map(|_| None)
        }
    }
}

pub(crate) fn open_reader(path: &Path) -> Result<Database, StorageFailure> {
    let lease = lock_file(&path.with_file_name(LEASE_FILE))?;
    lease.try_lock_shared().map_err(lock_failure)?;
    open_versioned(path, lease, false)?.ok_or(StorageFailure::Database)
}

pub(crate) fn open_writer(path: &Path) -> Result<Database, StorageFailure> {
    let lease = lock_file(&path.with_file_name(LEASE_FILE))?;
    lease.try_lock_shared().map_err(lock_failure)?;
    match open_versioned(path, lease, true) {
        Ok(Some(database)) => return Ok(database),
        Ok(None) | Err(StorageFailure::Corrupt) => {}
        Err(error) => return Err(error),
    }

    let exclusive = lock_file(&path.with_file_name(LEASE_FILE))?;
    exclusive.try_lock().map_err(lock_failure)?;
    let initialized = initialize_or_recover(path);
    exclusive.unlock().map_err(io_failure)?;
    initialized?;
    drop(exclusive);

    let lease = lock_file(&path.with_file_name(LEASE_FILE))?;
    lease.try_lock_shared().map_err(lock_failure)?;
    open_versioned(path, lease, true)?.ok_or(StorageFailure::Database)
}

fn initialize_or_recover(path: &Path) -> Result<(), StorageFailure> {
    if check_files(path)?.is_some() {
        match schema_needs_initialization(path) {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            Err(StorageFailure::Corrupt) => quarantine(path)?,
            Err(error) => return Err(error),
        }
    }

    if optional_metadata(path)?.is_none() {
        for suffix in ["-wal", "-shm", "-journal"] {
            if optional_metadata(&sidecar(path, suffix))?.is_some() {
                return Err(StorageFailure::Isolation);
            }
        }
        private_file_options()
            .create_new(true)
            .open(path)
            .map_err(io_failure)?;
    }

    let mut connection = connect(path, true)?;
    connection
        .pragma_update(None, "auto_vacuum", "INCREMENTAL")
        .map_err(sqlite_failure)?;
    let auto_vacuum: i64 = connection
        .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
        .map_err(sqlite_failure)?;
    if auto_vacuum != 2 {
        return Err(StorageFailure::Database);
    }
    configure_wal(&connection)?;
    connection
        .pragma_update(None, "synchronous", "NORMAL")
        .map_err(sqlite_failure)?;
    let transaction = connection.transaction().map_err(sqlite_failure)?;
    transaction.execute_batch(SCHEMA).map_err(sqlite_failure)?;
    transaction
        .pragma_update(None, "application_id", APPLICATION_ID)
        .map_err(sqlite_failure)?;
    transaction
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .map_err(sqlite_failure)?;
    transaction.commit().map_err(sqlite_failure)
}

fn schema_needs_initialization(path: &Path) -> Result<bool, StorageFailure> {
    let connection = connect(path, false)?;
    match version(&connection)? {
        SCHEMA_VERSION => check_application_id(&connection).map(|()| false),
        0 => {
            if application_id(&connection)? != 0 {
                return Err(StorageFailure::Database);
            }
            let empty = connection
                .query_row(
                    "SELECT NOT EXISTS (SELECT 1 FROM sqlite_schema)",
                    [],
                    |row| row.get(0),
                )
                .map_err(sqlite_failure)?;
            if empty {
                Ok(true)
            } else {
                Err(StorageFailure::Database)
            }
        }
        _ => Err(StorageFailure::Database),
    }
}

fn configure_wal(connection: &Connection) -> Result<(), StorageFailure> {
    let journal: String = connection
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .map_err(sqlite_failure)?;
    if journal == "wal" {
        Ok(())
    } else {
        Err(StorageFailure::Database)
    }
}

fn quarantine(path: &Path) -> Result<(), StorageFailure> {
    quarantine_with(path, |source, target| fs::rename(source, target))
}

fn quarantine_with(
    path: &Path,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
) -> Result<(), StorageFailure> {
    let destination = path.with_file_name(format!(
        "logs.corrupt-{}-{}",
        now_micros(),
        std::process::id()
    ));
    let builder = DirBuilder::new();
    #[cfg(unix)]
    let builder = {
        let mut builder = builder;
        builder.mode(0o700);
        builder
    };
    builder
        .create(&destination)
        .map_err(|_| StorageFailure::Isolation)?;
    let pending = path.with_file_name(PENDING_FILE);
    private_file_options()
        .create_new(true)
        .open(&pending)
        .and_then(|file| file.sync_all())
        .map_err(|_| StorageFailure::Isolation)?;
    for suffix in RECOVERY_FILES {
        let source = sidecar(path, suffix);
        if optional_metadata(&source)
            .map_err(|_| StorageFailure::Isolation)?
            .is_some()
        {
            let name = source.file_name().ok_or(StorageFailure::Isolation)?;
            rename(&source, &destination.join(name)).map_err(|_| StorageFailure::Isolation)?;
        }
    }
    rename(&pending, &destination.join("isolation-complete")).map_err(|_| StorageFailure::Isolation)
}

pub(crate) fn file_sizes(path: &Path) -> Result<FileSizes, StorageFailure> {
    Ok(FileSizes {
        database: optional_metadata(path)?
            .ok_or(StorageFailure::Database)?
            .len(),
        wal: optional_metadata(&sidecar(path, "-wal"))?.map_or(0, |metadata| metadata.len()),
    })
}

fn json_column<T: serde::de::DeserializeOwned>(
    row: &Row<'_>,
    position: usize,
) -> rusqlite::Result<T> {
    let json: String = row.get(position)?;
    serde_json::from_str(&json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(position, Type::Text, Box::new(error))
    })
}

fn row_record(row: &Row<'_>) -> rusqlite::Result<LogRecord> {
    let level = row.get::<_, i64>(2)?;
    Ok(LogRecord {
        id: Some(row.get(0)?),
        time: micros_to_time(row.get(1)?),
        level: usize::try_from(level)
            .ok()
            .and_then(number_level)
            .ok_or(rusqlite::Error::IntegralValueOutOfRange(2, level))?,
        target: row.get(3)?,
        message: row.get(4)?,
        fields: json_column(row, 5)?,
        spans: json_column(row, 6)?,
        run_id: row.get(7)?,
        task_id: row.get(8)?,
        session_id: row.get(9)?,
        project_id: row.get(10)?,
    })
}

fn row_run(row: &Row<'_>) -> rusqlite::Result<RunInfo> {
    Ok(RunInfo {
        run_id: row.get(0)?,
        started_at: row.get(1)?,
        ended_at: row.get(2)?,
        heartbeat: row.get(3)?,
        panic_observed_at: row.get(4)?,
        version: row.get(5)?,
        os: row.get(6)?,
        arch: row.get(7)?,
        gpu_backend: row.get(8)?,
    })
}

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

impl Database {
    pub(crate) fn insert_run(&mut self, run: &RunInfo) -> Result<(), StorageFailure> {
        let inserted = self
            .connection
            .execute(
                "INSERT INTO runs (run_id, started_at, ended_at, heartbeat,
                    panic_observed_at, version, os, arch, gpu_backend)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(run_id) DO NOTHING",
                params![
                    run.run_id,
                    run.started_at,
                    run.ended_at,
                    run.heartbeat,
                    run.panic_observed_at,
                    run.version,
                    run.os,
                    run.arch,
                    run.gpu_backend,
                ],
            )
            .map_err(sqlite_failure)?;
        if inserted == 1 {
            return Ok(());
        }
        let same_run = self
            .connection
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM runs WHERE run_id = ?1 AND started_at = ?2
                AND version = ?3 AND os = ?4 AND arch = ?5 AND gpu_backend IS ?6)",
                params![
                    run.run_id,
                    run.started_at,
                    run.version,
                    run.os,
                    run.arch,
                    run.gpu_backend
                ],
                |row| row.get(0),
            )
            .map_err(sqlite_failure)?;
        if same_run {
            Ok(())
        } else {
            Err(StorageFailure::Database)
        }
    }

    pub(crate) fn update_run(
        &mut self,
        run_id: &str,
        heartbeat: i64,
        ended_at: Option<i64>,
        panic_observed_at: Option<i64>,
    ) -> Result<(), StorageFailure> {
        let changed = self
            .connection
            .execute(
                "UPDATE runs SET heartbeat = ?2, ended_at = COALESCE(?3, ended_at),
                    panic_observed_at = COALESCE(panic_observed_at, ?4)
                 WHERE run_id = ?1",
                params![run_id, heartbeat, ended_at, panic_observed_at],
            )
            .map_err(sqlite_failure)?;
        if changed == 1 {
            Ok(())
        } else {
            Err(StorageFailure::Database)
        }
    }

    pub(crate) fn write_batch(&mut self, records: &[Arc<LogRecord>]) -> Result<(), StorageFailure> {
        let transaction = self.connection.transaction().map_err(sqlite_failure)?;
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO logs (ts, level, target, message, fields, spans,
                        run_id, task_id, session_id, project_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )
                .map_err(sqlite_failure)?;
            for record in records {
                let fields =
                    serde_json::to_string(&record.fields).map_err(|_| StorageFailure::Database)?;
                let spans =
                    serde_json::to_string(&record.spans).map_err(|_| StorageFailure::Database)?;
                insert
                    .execute(params![
                        time_to_micros(record.time),
                        level_number(record.level) as i64,
                        record.target,
                        record.message,
                        fields,
                        spans,
                        record.run_id,
                        record.task_id,
                        record.session_id,
                        record.project_id,
                    ])
                    .map_err(sqlite_failure)?;
            }
        }
        transaction.commit().map_err(sqlite_failure)
    }

    pub(crate) fn query(&self, query: &LogQuery) -> Result<LogPage, StorageFailure> {
        let mut conditions = Vec::new();
        let mut values = Vec::new();
        if let Some(from) = query.from {
            conditions.push("ts >= ?".to_owned());
            values.push(Value::Integer(time_to_micros(from)));
        }
        if let Some(to) = query.to {
            conditions.push("ts <= ?".to_owned());
            values.push(Value::Integer(time_to_micros(to)));
        }
        conditions.push("level <= ?".to_owned());
        values.push(Value::Integer(level_number(query.min_level) as i64));
        if !query.targets.is_empty() {
            conditions.push(format!(
                "target IN ({})",
                vec!["?"; query.targets.len()].join(", ")
            ));
            values.extend(query.targets.iter().cloned().map(Value::Text));
        }
        for (column, value) in [
            ("task_id", &query.task_id),
            ("session_id", &query.session_id),
            ("run_id", &query.run_id),
        ] {
            if let Some(value) = value {
                conditions.push(format!("{column} = ?"));
                values.push(Value::Text(value.clone()));
            }
        }
        if let Some(text) = &query.text {
            conditions.push("(message LIKE ? ESCAPE '\\' OR fields LIKE ? ESCAPE '\\')".to_owned());
            let pattern = format!("%{}%", escape_like(text));
            values.push(Value::Text(pattern.clone()));
            values.push(Value::Text(pattern));
        }

        if let Some(to_id) = query.to_id {
            conditions.push("id <= ?".to_owned());
            values.push(Value::Integer(to_id));
        }
        if let Some(cursor) = query.cursor {
            let operator = if query.newest_first { "<" } else { ">" };
            conditions.push(format!("id {operator} ?"));
            values.push(Value::Integer(cursor));
        }
        let order = if query.newest_first { "DESC" } else { "ASC" };
        let limit = query.limit.clamp(1, 1000) as usize;
        values.push(Value::Integer((limit + 1) as i64));
        let sql = format!(
            "SELECT id, ts, level, target, message, fields, spans, run_id, task_id,
                session_id, project_id FROM logs WHERE {} ORDER BY id {order} LIMIT ?",
            conditions.join(" AND ")
        );
        let mut statement = self.connection.prepare(&sql).map_err(sqlite_failure)?;
        let rows = statement
            .query_map(params_from_iter(&values), row_record)
            .map_err(sqlite_failure)?;
        let mut records = rows
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(sqlite_failure)?;
        let next_cursor = if records.len() > limit {
            records.truncate(limit);
            records.last().and_then(|record| record.id)
        } else {
            None
        };
        Ok(LogPage {
            records,
            next_cursor,
        })
    }

    pub(crate) fn max_record_id(&self) -> Result<Option<i64>, StorageFailure> {
        self.connection
            .query_row("SELECT MAX(id) FROM logs", [], |row| row.get(0))
            .map_err(sqlite_failure)
    }

    pub(crate) fn previous_run(
        &self,
        current_run_id: &str,
    ) -> Result<Option<RunInfo>, StorageFailure> {
        self.connection
            .query_row(
                "SELECT run_id, started_at, ended_at, heartbeat, panic_observed_at,
                    version, os, arch, gpu_backend FROM runs
                 WHERE run_id != ?1 ORDER BY started_at DESC, run_id DESC LIMIT 1",
                [current_run_id],
                row_run,
            )
            .optional()
            .map_err(sqlite_failure)
    }

    pub(crate) fn runs(
        &self,
        range: &ExportRange,
        after: Option<&str>,
        limit: usize,
        export_started: i64,
    ) -> Result<Vec<RunInfo>, StorageFailure> {
        let (condition, range) = match range {
            ExportRange::Since(start) => (
                "(runs.started_at >= ?1 OR runs.panic_observed_at >= ?1 OR EXISTS (
                    SELECT 1 FROM logs WHERE logs.run_id = runs.run_id AND logs.ts >= ?1
                ))",
                Value::Integer(time_to_micros(*start)),
            ),
            ExportRange::Run(run_id) => ("runs.run_id = ?1", Value::Text(run_id.clone())),
        };
        let sql = format!(
            "SELECT run_id, started_at, ended_at, heartbeat, panic_observed_at,
                version, os, arch, gpu_backend FROM runs
             WHERE {condition} AND (?2 IS NULL OR run_id > ?2) AND started_at <= ?3
             ORDER BY run_id LIMIT ?4"
        );
        let mut statement = self.connection.prepare(&sql).map_err(sqlite_failure)?;
        let rows = statement
            .query_map(
                params![range, after, export_started, limit.clamp(1, 1000) as i64],
                row_run,
            )
            .map_err(sqlite_failure)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(sqlite_failure)
    }

    pub(crate) fn maintain(
        &mut self,
        now: i64,
        retention_days: u32,
        max_bytes: u64,
        trigger: MaintenanceTrigger,
    ) -> MaintenanceReport {
        let started = Instant::now();
        let mut report = MaintenanceReport {
            trigger,
            elapsed: Duration::ZERO,
            expired_rows: 0,
            capacity_rows: 0,
            before: None,
            after: None,
            outcome: MaintenanceOutcome::Complete,
            still_over_threshold: None,
            checkpoint_blocked: None,
            reclaimed_pages: 0,
        };
        let result =
            self.maintain_with_report(now, retention_days, max_bytes, started, &mut report);
        let final_sizes = file_sizes(&self.path);
        if let Ok(sizes) = &final_sizes {
            report.still_over_threshold = Some(sizes.total() > max_bytes);
        }
        report.outcome = match (result, final_sizes) {
            (Ok(completed), Ok(sizes)) => {
                report.after = Some(sizes);
                if completed {
                    MaintenanceOutcome::Complete
                } else if report.expired_rows != 0
                    || report.capacity_rows != 0
                    || report
                        .before
                        .as_ref()
                        .zip(report.after.as_ref())
                        .is_some_and(|(before, after)| before.total() > after.total())
                {
                    MaintenanceOutcome::Partial
                } else {
                    MaintenanceOutcome::Unreclaimed
                }
            }
            (Err(error), sizes) => {
                report.after = sizes.ok();
                MaintenanceOutcome::Failed(error)
            }
            (Ok(_), Err(error)) => MaintenanceOutcome::Failed(error),
        };
        report.elapsed = started.elapsed();
        report
    }

    fn maintain_with_report(
        &self,
        now: i64,
        retention_days: u32,
        max_bytes: u64,
        started: Instant,
        report: &mut MaintenanceReport,
    ) -> Result<bool, StorageFailure> {
        let lock = lock_file(&self.path.with_file_name(MAINTENANCE_FILE))?;
        lock.try_lock().map_err(lock_failure)?;
        let result = self.maintain_locked(now, retention_days, max_bytes, started, report);
        lock.unlock().map_err(io_failure)?;
        result
    }

    fn maintain_locked(
        &self,
        now: i64,
        retention_days: u32,
        max_bytes: u64,
        started: Instant,
        report: &mut MaintenanceReport,
    ) -> Result<bool, StorageFailure> {
        report.before = Some(file_sizes(&self.path)?);
        let cutoff = now.saturating_sub(i64::from(retention_days).saturating_mul(86_400_000_000));
        let mut batches = 0;
        let mut expired_complete = false;
        while batches < MAINTENANCE_BATCHES && started.elapsed() < MAINTENANCE_TIME {
            let removed = self
                .connection
                .execute(
                    "DELETE FROM logs WHERE id IN (
                        SELECT id FROM logs WHERE ts < ?1 ORDER BY ts, id LIMIT ?2
                    )",
                    params![cutoff, EXPIRATION_BATCH as i64],
                )
                .map_err(sqlite_failure)?;
            batches += 1;
            report.expired_rows += removed as u64;
            if removed < EXPIRATION_BATCH {
                expired_complete = true;
                break;
            }
        }

        if started.elapsed() < MAINTENANCE_TIME {
            let removed = self
                .connection
                .execute(
                    "DELETE FROM runs WHERE run_id IN (
                    SELECT run_id FROM runs
                    WHERE ended_at < ?1 AND NOT EXISTS (
                        SELECT 1 FROM logs WHERE logs.run_id = runs.run_id
                    )
                    ORDER BY ended_at, run_id LIMIT ?2
                )",
                    params![cutoff, EXPIRATION_BATCH as i64],
                )
                .map_err(sqlite_failure)?;
            expired_complete &= removed < EXPIRATION_BATCH;
        } else {
            expired_complete = false;
        }

        let mut bytes = file_sizes(&self.path)?.total();
        let over_limit = bytes > max_bytes;
        if !over_limit && report.expired_rows == 0 {
            return Ok(expired_complete);
        }
        if started.elapsed() >= MAINTENANCE_TIME || self.reclaim(started, report)? {
            return Ok(false);
        }
        if !over_limit {
            return Ok(expired_complete);
        }

        let target = max_bytes - max_bytes.div_ceil(5);
        bytes = file_sizes(&self.path)?.total();
        let mut unchanged = 0;
        while bytes > target
            && batches < MAINTENANCE_BATCHES
            && started.elapsed() < MAINTENANCE_TIME
        {
            let removed = self
                .connection
                .execute(
                    "DELETE FROM logs WHERE id IN (
                    SELECT id FROM logs ORDER BY ts, id LIMIT ?1
                )",
                    [CAPACITY_BATCH as i64],
                )
                .map_err(sqlite_failure)?;
            if removed == 0 {
                break;
            }
            batches += 1;
            report.capacity_rows += removed as u64;
            if self.reclaim(started, report)? {
                return Ok(false);
            }
            let next = file_sizes(&self.path)?.total();
            if next >= bytes {
                unchanged += 1;
                if unchanged == 2 {
                    break;
                }
            } else {
                unchanged = 0;
            }
            bytes = next;
        }
        Ok(bytes <= target && expired_complete)
    }

    fn checkpoint(&self, report: &mut MaintenanceReport) -> Result<bool, StorageFailure> {
        let busy = self
            .connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                row.get::<_, u32>(0)
            })
            .map_err(sqlite_failure)?
            != 0;
        report.checkpoint_blocked = Some(busy);
        Ok(busy)
    }

    fn reclaim(
        &self,
        started: Instant,
        report: &mut MaintenanceReport,
    ) -> Result<bool, StorageFailure> {
        if started.elapsed() >= MAINTENANCE_TIME || self.checkpoint(report)? {
            return Ok(true);
        }
        let freelist_before: u32 = self
            .connection
            .pragma_query_value(None, "freelist_count", |row| row.get(0))
            .map_err(sqlite_failure)?;
        if freelist_before == 0 {
            return Ok(false);
        }
        if started.elapsed() >= MAINTENANCE_TIME {
            return Ok(true);
        }
        self.connection
            .execute_batch("PRAGMA incremental_vacuum(256);")
            .map_err(sqlite_failure)?;
        let freelist_after: u32 = self
            .connection
            .pragma_query_value(None, "freelist_count", |row| row.get(0))
            .map_err(sqlite_failure)?;
        report.reclaimed_pages += u64::from(freelist_before.saturating_sub(freelist_after));
        if started.elapsed() >= MAINTENANCE_TIME {
            return Ok(true);
        }
        self.checkpoint(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tracing::Level;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let parent = std::env::temp_dir().canonicalize().expect("temporary root");
            loop {
                let number = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = parent.join(format!(
                    "openflow-logging-database-{}-{number}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                    Err(error) => panic!("temporary directory: {}", error.kind()),
                }
            }
        }

        fn database_path(&self) -> PathBuf {
            self.0.join("logs.db")
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            if let Err(error) = fs::remove_dir_all(&self.0)
                && !std::thread::panicking()
            {
                panic!("temporary directory cleanup: {}", error.kind());
            }
        }
    }

    fn run(run_id: &str, time: i64, ended_at: Option<i64>) -> RunInfo {
        RunInfo {
            run_id: run_id.to_owned(),
            started_at: time,
            ended_at,
            heartbeat: Some(time),
            panic_observed_at: None,
            version: "0.1.0".to_owned(),
            os: "test-os".to_owned(),
            arch: "test-arch".to_owned(),
            gpu_backend: None,
        }
    }

    fn record(run_id: &str, time: i64, message: impl Into<String>) -> Arc<LogRecord> {
        Arc::new(LogRecord {
            id: None,
            time: micros_to_time(time),
            level: Level::INFO,
            target: "test".to_owned(),
            message: message.into(),
            fields: vec![("count".to_owned(), "5".to_owned())],
            spans: Vec::new(),
            run_id: run_id.to_owned(),
            task_id: Some("task-a".to_owned()),
            session_id: None,
            project_id: None,
        })
    }

    #[test]
    fn bundled_sqlite_uses_fixed_wal_and_expected_pragmas() {
        let directory = TestDirectory::new();
        let database = open_writer(&directory.database_path()).expect("new database");
        let connection = &database.connection;
        let sqlite_version: String = connection
            .query_row("SELECT sqlite_version()", [], |row| row.get(0))
            .expect("SQLite version");
        assert_eq!(sqlite_version, rusqlite::version());
        assert!(rusqlite::version_number() >= 3_051_003);
        let journal: String = connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .expect("journal mode");
        let synchronous: i64 = connection
            .pragma_query_value(None, "synchronous", |row| row.get(0))
            .expect("synchronous level");
        let auto_vacuum: i64 = connection
            .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
            .expect("auto vacuum");
        assert_eq!((journal.as_str(), synchronous, auto_vacuum), ("wal", 1, 2));
    }

    #[test]
    fn bound_filter_and_id_cursor_survive_insert_between_pages() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let mut writer = open_writer(&path).expect("new database");
        writer.insert_run(&run("run-a", 1, None)).expect("run");
        writer
            .write_batch(&[
                record("run-a", 2, "100%"),
                record("run-a", 3, "unrelated"),
                record("run-a", 4, "200%"),
            ])
            .expect("initial records");
        let reader = open_reader(&path).expect("reader");
        let before = reader.max_record_id().expect("upper ID");
        let mut query = LogQuery::new()
            .with_task_id("task-a")
            .with_text("%")
            .with_newest_first(false)
            .with_limit(1);
        query.to_id = before;
        let first = reader.query(&query).expect("first page");
        assert_eq!(
            first.records().first().map(LogRecord::message),
            Some("100%")
        );
        query.cursor = first.next_cursor();
        writer
            .write_batch(&[record("run-a", 5, "300%")])
            .expect("new record");
        let second = reader.query(&query).expect("second page");
        assert_eq!(
            second.records().first().map(LogRecord::message),
            Some("200%")
        );
        assert_eq!(second.next_cursor(), None);
    }

    #[test]
    fn reopening_preserves_run_evidence_and_rejects_identity_collision() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let original = run("run-a", 1, None);
        {
            let mut writer = open_writer(&path).expect("new database");
            writer.insert_run(&original).expect("initial run");
            writer
                .update_run("run-a", 9, None, Some(7))
                .expect("run evidence");
        }
        let mut writer = open_writer(&path).expect("reopen database");
        writer.insert_run(&original).expect("resume same run");
        assert_eq!(
            writer.insert_run(&run("run-a", 2, None)),
            Err(StorageFailure::Database)
        );
        let persisted = writer
            .previous_run("new-run")
            .expect("query run")
            .expect("existing run");
        assert_eq!(persisted.heartbeat, Some(9));
        assert_eq!(persisted.panic_observed_at, Some(7));
    }

    #[test]
    fn expires_rows_strictly_before_cutoff_and_keeps_unfinished_runs() {
        let directory = TestDirectory::new();
        let mut writer = open_writer(&directory.database_path()).expect("new database");
        writer
            .insert_run(&run("ended", 1, Some(1)))
            .expect("ended run");
        writer
            .insert_run(&run("active", 1, None))
            .expect("active run");
        writer
            .write_batch(&[record("ended", 1, "old"), record("active", 2, "at cutoff")])
            .expect("records");
        let now = 2 + 7 * 86_400_000_000;
        let report = writer.maintain(now, 7, u64::MAX, MaintenanceTrigger::Manual);
        assert_eq!(report.expired_rows(), 1);
        assert_eq!(report.capacity_rows(), 0);
        assert_eq!(report.outcome(), MaintenanceOutcome::Complete);
        assert_eq!(
            writer
                .query(&LogQuery::new())
                .expect("remaining records")
                .records()
                .first()
                .map(LogRecord::message),
            Some("at cutoff")
        );
        assert_eq!(
            writer
                .previous_run("active")
                .expect("previous run")
                .map(|run| run.run_id),
            None
        );
    }

    #[test]
    fn wal_pressure_with_long_reader_does_not_delete_capacity_rows() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let mut writer = open_writer(&path).expect("new database");
        writer.insert_run(&run("run", 1, None)).expect("run");
        let reader = open_reader(&path).expect("reader");
        reader
            .connection
            .execute_batch("BEGIN")
            .expect("start read transaction");
        reader
            .connection
            .query_row("SELECT COUNT(*) FROM logs", [], |row| row.get::<_, i64>(0))
            .expect("pin read snapshot");
        let records: Vec<_> = (0..64)
            .map(|time| record("run", time, "sample".repeat(400)))
            .collect();
        writer
            .write_batch(&records)
            .expect("append behind read snapshot");
        let sizes = file_sizes(&path).expect("physical DB and WAL lengths");
        assert!(sizes.wal() > 1);
        let threshold = sizes.database() + sizes.wal() / 2;
        let blocked = writer.maintain(100, 7, threshold, MaintenanceTrigger::Capacity);
        assert_eq!(blocked.checkpoint_blocked(), Some(true));
        assert_eq!(blocked.capacity_rows(), 0);
        assert_eq!(blocked.still_over_threshold(), Some(true));
        reader
            .connection
            .execute_batch("COMMIT")
            .expect("release read snapshot");
        let retried = writer.maintain(100, 7, threshold, MaintenanceTrigger::Capacity);
        assert_eq!(retried.checkpoint_blocked(), Some(false));
        assert!(
            retried
                .after()
                .is_some_and(|after| after.total() < sizes.total())
        );
    }

    #[test]
    fn future_schema_keeps_original_database() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        {
            let connection = Connection::open(&path).expect("fixture database");
            connection
                .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
                .expect("future version");
        }
        let before = fs::read(&path).expect("original bytes");
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::FutureSchema));
        assert_eq!(fs::read(&path).expect("preserved bytes"), before);
    }

    #[test]
    fn matching_version_does_not_identify_an_unrelated_database() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        {
            let connection = Connection::open(&path).expect("fixture database");
            connection
                .execute_batch(
                    "CREATE TABLE unrelated (value TEXT); INSERT INTO unrelated VALUES ('keep');",
                )
                .expect("unrelated data");
            connection
                .pragma_update(None, "user_version", SCHEMA_VERSION)
                .expect("matching version");
        }
        let before = fs::read(&path).expect("original bytes");
        assert_eq!(open_reader(&path).err(), Some(StorageFailure::Database));
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::Database));
        assert_eq!(fs::read(&path).expect("preserved bytes"), before);
        assert!(!sidecar(&path, "-wal").exists());
    }

    #[cfg(unix)]
    #[test]
    fn hardlinked_wal_is_rejected_before_sqlite_opens_the_database() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        drop(open_writer(&path).expect("new database"));
        let target = directory.0.join("unrelated.txt");
        fs::write(&target, b"keep exactly").expect("unrelated file");
        fs::hard_link(&target, sidecar(&path, "-wal")).expect("hardlinked WAL");
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::Directory));
        assert_eq!(fs::read(&target).expect("unrelated file"), b"keep exactly");
    }

    #[test]
    fn corruption_requires_exclusive_lease_and_preserves_database_group() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        fs::write(&path, b"corrupt original").expect("malformed database fixture");
        let wal = sidecar(&path, "-wal");
        fs::write(&wal, b"original WAL").expect("WAL fixture");
        let lease = lock_file(&path.with_file_name(LEASE_FILE)).expect("competing lease");
        lease.try_lock_shared().expect("hold shared lease");
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::Busy));
        assert_eq!(
            fs::read(&path).expect("untouched database"),
            b"corrupt original"
        );
        assert_eq!(fs::read(&wal).expect("untouched WAL"), b"original WAL");
        lease.unlock().expect("release competing lease");

        let writer = open_writer(&path).expect("recover under exclusive lease");
        assert_eq!(writer.max_record_id().expect("empty replacement"), None);
        let isolated = fs::read_dir(&directory.0)
            .expect("temporary directory")
            .map(|entry| entry.expect("isolated directory item"))
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("logs.corrupt-")
            })
            .expect("isolated database directory")
            .path();
        assert_eq!(
            fs::read(isolated.join("logs.db")).expect("preserved database"),
            b"corrupt original"
        );
        assert_eq!(
            fs::read(isolated.join("logs.db-wal")).expect("preserved WAL"),
            b"original WAL"
        );
    }

    #[test]
    fn partial_isolation_blocks_current_and_later_database_creation() {
        let directory = TestDirectory::new();
        let path = directory.database_path();
        let wal = sidecar(&path, "-wal");
        fs::write(&path, b"corrupt original").expect("malformed database fixture");
        fs::write(&wal, b"original WAL").expect("WAL fixture");
        let attempt = quarantine_with(&path, |source, target| {
            if source == path {
                return Err(io::Error::from(ErrorKind::PermissionDenied));
            }
            fs::rename(source, target)
        });
        assert_eq!(attempt, Err(StorageFailure::Isolation));
        assert!(!wal.exists());
        assert_eq!(open_writer(&path).err(), Some(StorageFailure::Isolation));
        assert_eq!(
            fs::read(&path).expect("unreplaced database"),
            b"corrupt original"
        );
    }
}
```


### T5 回退文件

- **目的**　SQLite 暂不可用时提供有界本地落点，并把回退失败交给写线程处理。
- **前置**　T1 的安全记录和时间转换。
- **文件与接口**　修改 `crates/logging/src/fallback.rs`。T6 调用 `append(&Path, &[Arc<LogRecord>], u64) -> io::Result<()>`，按字节限制 JSONL 批次。
- **步骤**
  1. 用下列完整内容替换 `crates/logging/src/fallback.rs`。
  2. 执行本项测试与 debug 构建。
- **注意事项**　只接收安全记录。取得文件锁后再测大小和写入，清理未写完的 JSONL 尾部并保留完整行。追加将超额时重置本模块管理的回退文件。拒绝不安全的文件类型。无递归日志，T6 报告回退失败。无专属 i18n 键。
- **测试**　覆盖中断尾部修复、换代、过大记录和 Unix 不安全链接，使用合成记录和临时文件。
- **完成条件**　`cargo test -p logging --locked --lib fallback::tests` 通过 3 项（Unix，Windows 跳过 Unix 链接用例），debug 构建退出 0。

**代码**

#### `crates/logging/src/fallback.rs`

```rust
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
```


### T9 panic 标志与安全报告

- **目的**　让发生 panic 的线程只负责通知，避免因持有日志锁而卡死。
- **前置**　T1 的 `RunInfo` 和 `safe_version`。
- **文件与接口**　修改 `crates/logging/src/crash.rs`。T10 调用 `install_panic_hook()`，T6 轮询 `take_observation() -> bool` 并调用 `write_report`。T7 和 T10 用 `has_report(&Path, &str) -> bool` 筛选安全路径。
- **步骤**
  1. 用下列完整内容替换 `crates/logging/src/crash.rs`。
  2. 执行本项测试与 debug 构建。
- **注意事项**　hook 只做原子写入，省略默认 hook。后台独占新建报告，保存安全运行 ID、版本、平台与观察时间。无事件日志，报告写失败由 T6 的后台固定 stderr 提示处理。UI 通过 `RunExit::PanicObserved` 映射。
- **测试**　报告路径验证、版本脱敏、重复写不覆盖。真实持锁进程测试由 T6 验证。
- **完成条件**　`cargo test -p logging --locked --lib crash::tests` 通过 2 项，debug 构建退出 0。

**代码**

#### `crates/logging/src/crash.rs`

```rust
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::contracts::{RunInfo, safe_version};

static OBSERVED_PANIC: AtomicBool = AtomicBool::new(false);

pub(crate) fn install_panic_hook() {
    std::panic::set_hook(Box::new(|_| OBSERVED_PANIC.store(true, Ordering::Relaxed)));
}

pub(crate) fn take_observation() -> bool {
    OBSERVED_PANIC.swap(false, Ordering::Relaxed)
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
    format!(
        "run_id={}\nversion={version}\nos={}\narch={}\nobserved_at={observed_at}\n",
        run.run_id,
        std::env::consts::OS,
        std::env::consts::ARCH,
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
```


### T6 写线程、flush 与维护调度

- **目的**　在非阻塞入队后按有界事务处理记录，提供包含在途批次的可观察进度。
- **前置**　T1、T4、T5、T9 的公开 crate 内接口，及 T3 的持锁测试探针。
- **文件与接口**　修改 `crates/logging/src/writer.rs`。T8 只调用 `Shared::enqueue(Arc<LogRecord>)`。T10 通过 `spawn`、`flush`、`shutdown`、`maintenance`、`set_retention_days`、`status` 及降级方法装配。维护不能送达 worker 时返回 `LogError::Worker`。
- **步骤**
  1. 用下列完整内容替换 `crates/logging/src/writer.rs`。
  2. 执行本项测试与 debug 构建。
- **注意事项**　两个 FIFO 的接受序号确定公平批次，队列和提交进度分离。控制路径在同一调用期限内建立屏障和等待确认，后续入队不得延后已捕获的屏障。恢复后直接写固定 WARN `log delivery losses`，记录 run ID、各级别丢弃和写失败。回退或 panic 报告失败用后台固定 stderr。UI 映射降级与超时。
- **测试**　覆盖独立队列、接受顺序、两段超时与在途继续、已完成屏障在 worker 退出后仍可确认、关闭时的运行证据与丢失汇总、回退失败状态、worker 不可用及持日志锁时子进程 panic。
- **完成条件**　`cargo test -p logging --locked --lib writer::tests` 通过 8 项，debug 构建退出 0。

**代码**

#### `crates/logging/src/writer.rs`

```rust
use std::collections::VecDeque;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
use std::thread::{self, Thread};
use std::time::{Duration, Instant, SystemTime};

use tracing::Level;

use crate::contracts::{
    FileSizes, FlushOutcome, LogError, LogRecord, LogStatus, MaintenanceOutcome, MaintenanceReport,
    MaintenanceTrigger, RunInfo, StorageFailure, level_number, now_micros,
};
use crate::{crash, database, fallback};

const BATCH_LIMIT: usize = 500;
const BATCH_INTERVAL: Duration = Duration::from_millis(50);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(3600);
const CAPACITY_RETRY_INTERVAL: Duration = Duration::from_secs(60);
const REOPEN_INTERVAL: Duration = Duration::from_secs(1);
const POLL_INTERVAL: Duration = Duration::from_millis(1);

struct Barrier {
    accepted: u64,
    dropped: bool,
}

struct QueuedRecord {
    sequence: u64,
    record: Arc<LogRecord>,
}

#[derive(Default)]
struct Queues {
    accepted: u64,
    urgent: VecDeque<QueuedRecord>,
    normal: VecDeque<QueuedRecord>,
}

impl Queues {
    fn next(&mut self) -> Option<QueuedRecord> {
        match (self.urgent.front(), self.normal.front()) {
            (Some(urgent), Some(normal)) if urgent.sequence < normal.sequence => {
                self.urgent.pop_front()
            }
            (Some(_), None) => self.urgent.pop_front(),
            (None | Some(_), Some(_)) => self.normal.pop_front(),
            (None, None) => None,
        }
    }
}

#[derive(Default)]
struct Status {
    storage_failure: Option<StorageFailure>,
    read_failure: Option<StorageFailure>,
    fallback_failed: bool,
    latest_maintenance: Option<MaintenanceReport>,
    file_sizes: Option<FileSizes>,
}

type MaintenanceReply = SyncSender<MaintenanceReport>;

pub(crate) struct Shared {
    queues: Mutex<Queues>,
    urgent_capacity: usize,
    normal_capacity: usize,
    completed: AtomicU64,
    first_storage_failure: AtomicU64,
    dropped: [AtomicU64; 5],
    write_failures: [AtomicU64; 5],
    retention_days: AtomicU32,
    status: Mutex<Status>,
    bridge_degraded: AtomicBool,
    maintenance_sender: SyncSender<MaintenanceReply>,
    maintenance_receiver: Mutex<Option<Receiver<MaintenanceReply>>>,
    stop: AtomicBool,
    stopped: AtomicBool,
    worker: OnceLock<Thread>,
}

impl Shared {
    pub(crate) fn new(retention_days: u32, urgent_capacity: usize, normal_capacity: usize) -> Self {
        let (maintenance_sender, maintenance_receiver) = mpsc::sync_channel(1);
        Self {
            queues: Mutex::new(Queues::default()),
            urgent_capacity,
            normal_capacity,
            completed: AtomicU64::new(0),
            first_storage_failure: AtomicU64::new(0),
            dropped: std::array::from_fn(|_| AtomicU64::new(0)),
            write_failures: std::array::from_fn(|_| AtomicU64::new(0)),
            retention_days: AtomicU32::new(retention_days),
            status: Mutex::new(Status::default()),
            bridge_degraded: AtomicBool::new(false),
            maintenance_sender,
            maintenance_receiver: Mutex::new(Some(maintenance_receiver)),
            stop: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            worker: OnceLock::new(),
        }
    }

    pub(crate) fn enqueue(&self, record: Arc<LogRecord>) {
        let level = level_number(record.level) - 1;
        if let Some(mut queues) = try_lock(&self.queues)
            && !self.stop.load(Ordering::Acquire)
        {
            let urgent = level <= 1;
            let available = if urgent {
                queues.urgent.len() < self.urgent_capacity
            } else {
                queues.normal.len() < self.normal_capacity
            };
            if available {
                queues.accepted += 1;
                let sequence = queues.accepted;
                let queue = if urgent {
                    &mut queues.urgent
                } else {
                    &mut queues.normal
                };
                queue.push_back(QueuedRecord { sequence, record });
                drop(queues);
                self.wake();
                return;
            }
        }
        self.dropped[level].fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn flush(&self, timeout: Duration) -> FlushOutcome {
        let started = Instant::now();
        let barrier = match self.establish_barrier(started, timeout) {
            Ok(barrier) => barrier,
            Err(outcome) => return outcome,
        };
        self.wake();
        if !timeout.is_zero() && started.elapsed() >= timeout {
            return FlushOutcome::TimedOut;
        }
        self.await_barrier(barrier, started, timeout)
    }

    fn establish_barrier(
        &self,
        started: Instant,
        timeout: Duration,
    ) -> Result<Barrier, FlushOutcome> {
        loop {
            if self.stopped.load(Ordering::Acquire) {
                return Err(FlushOutcome::Degraded);
            }
            if let Some(queues) = try_lock(&self.queues) {
                return Ok(Barrier {
                    accepted: queues.accepted,
                    dropped: self
                        .dropped
                        .iter()
                        .any(|count| count.load(Ordering::SeqCst) != 0),
                });
            }
            if !wait_tick(started, timeout) || started.elapsed() >= timeout {
                return Err(FlushOutcome::TimedOut);
            }
        }
    }

    fn await_barrier(&self, barrier: Barrier, started: Instant, timeout: Duration) -> FlushOutcome {
        loop {
            let stopped = self.stopped.load(Ordering::Acquire);
            if self.completed.load(Ordering::Acquire) >= barrier.accepted {
                let failure = self.first_storage_failure.load(Ordering::Relaxed);
                return if barrier.dropped || (failure != 0 && failure <= barrier.accepted) {
                    FlushOutcome::Degraded
                } else {
                    FlushOutcome::Written
                };
            }
            if stopped {
                return FlushOutcome::Degraded;
            }
            if !wait_tick(started, timeout) || started.elapsed() >= timeout {
                return FlushOutcome::TimedOut;
            }
        }
    }

    pub(crate) fn shutdown(&self, timeout: Duration) {
        let started = Instant::now();
        self.stop.store(true, Ordering::Release);
        self.wake();
        loop {
            if self.stopped.load(Ordering::Acquire) || !wait_tick(started, timeout) {
                break;
            }
        }
    }

    pub(crate) fn set_retention_days(&self, days: u32) {
        self.retention_days.store(days, Ordering::Relaxed);
    }

    pub(crate) fn maintenance(&self) -> Result<MaintenanceReport, LogError> {
        let (reply, receive) = mpsc::sync_channel(1);
        if self.stopped.load(Ordering::Acquire) || self.stop.load(Ordering::Acquire) {
            return Err(LogError::Worker);
        }
        self.maintenance_sender
            .send(reply)
            .map_err(|_| LogError::Worker)?;
        self.wake();
        receive.recv().map_err(|_| LogError::Worker)
    }

    pub(crate) fn status(&self, run_id: &str) -> LogStatus {
        let status = lock(&self.status);
        LogStatus {
            run_id: run_id.to_owned(),
            dropped: counts(&self.dropped),
            write_failures: counts(&self.write_failures).into_iter().sum(),
            storage_failure: status.storage_failure.or(status.read_failure),
            bridge_degraded: self.bridge_degraded.load(Ordering::Relaxed),
            fallback_failed: status.fallback_failed,
            latest_maintenance: status.latest_maintenance.clone(),
            file_sizes: status.file_sizes,
        }
    }

    pub(crate) fn set_bridge_degraded(&self) {
        self.bridge_degraded.store(true, Ordering::Relaxed);
    }

    pub(crate) fn set_read_failure(&self, failure: StorageFailure) {
        lock(&self.status).read_failure = Some(failure);
    }

    pub(crate) fn clear_read_failure(&self) {
        lock(&self.status).read_failure = None;
    }

    fn wake(&self) {
        if let Some(worker) = self.worker.get() {
            worker.unpark();
        }
    }

    fn take_batch(&self, batch: &mut Vec<QueuedRecord>) {
        let mut queues = lock(&self.queues);
        for _ in 0..BATCH_LIMIT {
            match queues.next() {
                Some(record) => batch.push(record),
                None => break,
            }
        }
    }

    fn complete(&self, batch: &[QueuedRecord], committed: bool) {
        if !committed && let Some(first) = batch.first() {
            if self.first_storage_failure.load(Ordering::Relaxed) == 0 {
                self.first_storage_failure
                    .store(first.sequence, Ordering::Relaxed);
            }
            for queued in batch {
                self.write_failures[level_number(queued.record.level) - 1]
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
        if let Some(last) = batch.last() {
            self.completed.store(last.sequence, Ordering::Release);
        }
    }
}

fn wait_tick(started: Instant, timeout: Duration) -> bool {
    let remaining = timeout.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        return false;
    }
    thread::sleep(remaining.min(POLL_INTERVAL));
    true
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

pub(crate) struct WriterSettings {
    pub(crate) database_path: PathBuf,
    pub(crate) fallback_path: PathBuf,
    pub(crate) max_bytes: u64,
    pub(crate) fallback_bytes: u64,
    pub(crate) stderr: bool,
    pub(crate) run: RunInfo,
}

struct Worker<'a> {
    settings: WriterSettings,
    shared: &'a Shared,
    database: Option<database::Database>,
    next_reopen: Instant,
    next_capacity_check: Instant,
    pending_panic: Option<i64>,
    recorded_panic: bool,
    summarized_drops: [u64; 5],
    summarized_failures: [u64; 5],
}

struct MarkStopped<'a>(&'a Shared);

impl Drop for MarkStopped<'_> {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
        self.0.stopped.store(true, Ordering::Release);
    }
}

pub(crate) fn spawn(shared: Arc<Shared>, settings: WriterSettings) -> Result<(), LogError> {
    let maintenance = lock(&shared.maintenance_receiver)
        .take()
        .ok_or(LogError::Worker)?;
    let (ready, receive) = mpsc::sync_channel(0);
    thread::Builder::new()
        .name("logging-writer".to_owned())
        .spawn(move || {
            let _stopped = MarkStopped(&shared);
            if shared.worker.set(thread::current()).is_err() {
                return;
            }
            match Worker::new(&shared, settings) {
                Ok(mut worker) => {
                    if ready.send(Ok(())).is_ok() {
                        worker.run(&maintenance);
                    }
                }
                Err(error) => {
                    if ready.send(Err(error)).is_err() {
                        shared.stop.store(true, Ordering::Release);
                    }
                }
            }
        })
        .map_err(|_| LogError::Worker)?;
    receive.recv().map_err(|_| LogError::Worker)?
}

impl<'a> Worker<'a> {
    fn new(shared: &'a Shared, settings: WriterSettings) -> Result<Self, LogError> {
        let now = Instant::now();
        let mut worker = Self {
            shared,
            settings,
            database: None,
            next_reopen: now,
            next_capacity_check: now,
            pending_panic: None,
            recorded_panic: false,
            summarized_drops: [0; 5],
            summarized_failures: [0; 5],
        };
        worker.reopen(now);
        if worker.database.is_none()
            && fallback::append(
                &worker.settings.fallback_path,
                &[],
                worker.settings.fallback_bytes,
            )
            .is_err()
        {
            let failure = lock(&worker.shared.status).storage_failure;
            return Err(failure.map_or(LogError::Directory, LogError::from));
        }
        worker.maintain(MaintenanceTrigger::Startup);
        Ok(worker)
    }

    fn run(&mut self, maintenance: &Receiver<MaintenanceReply>) {
        let mut batch = Vec::with_capacity(BATCH_LIMIT);
        let mut next_heartbeat = Instant::now() + HEARTBEAT_INTERVAL;
        let mut next_maintenance = Instant::now() + MAINTENANCE_INTERVAL;
        loop {
            let now = Instant::now();
            let stop = self.shared.stop.load(Ordering::Acquire);
            self.reopen(now);
            self.shared.take_batch(&mut batch);
            if !batch.is_empty() {
                let records: Vec<_> = batch.iter().map(|queued| queued.record.clone()).collect();
                let committed = self.write(&records);
                self.shared.complete(&batch, committed);
                batch.clear();
                if !self.shared.stop.load(Ordering::Acquire) {
                    self.check_capacity(now);
                }
            } else if stop {
                self.observe_panic(Some(now_micros()));
                self.summarize();
                break;
            }
            if self.shared.stop.load(Ordering::Acquire) {
                continue;
            }
            self.observe_panic(None);
            self.summarize();
            if now >= next_heartbeat {
                self.update_run(None);
                next_heartbeat = now + HEARTBEAT_INTERVAL;
            }
            if let Ok(reply) = maintenance.try_recv() {
                let report = self.maintain(MaintenanceTrigger::Manual);
                if reply.send(report).is_err() {
                    self.shared.wake();
                }
            }
            if now >= next_maintenance {
                self.maintain(MaintenanceTrigger::Periodic);
                next_maintenance = now + MAINTENANCE_INTERVAL;
            }
            thread::park_timeout(BATCH_INTERVAL);
        }
    }

    fn reopen(&mut self, now: Instant) {
        if self.database.is_some() || now < self.next_reopen {
            return;
        }
        self.next_reopen = now + REOPEN_INTERVAL;
        match database::open_writer(&self.settings.database_path).and_then(|mut database| {
            database.insert_run(&self.settings.run)?;
            Ok(database)
        }) {
            Ok(database) => {
                self.database = Some(database);
                let mut status = lock(&self.shared.status);
                status.storage_failure = None;
                status.fallback_failed = false;
                status.read_failure = None;
            }
            Err(failure) => self.mark_storage_failure(failure),
        }
    }

    fn mark_storage_failure(&mut self, failure: StorageFailure) {
        self.database = None;
        lock(&self.shared.status).storage_failure = Some(failure);
    }

    fn write(&mut self, records: &[Arc<LogRecord>]) -> bool {
        if self.settings.stderr && emit_stderr(records).is_err() {
            self.settings.stderr = false;
        }
        if let Some(database) = &mut self.database {
            match database.write_batch(records) {
                Ok(()) => return true,
                Err(failure) => self.mark_storage_failure(failure),
            }
        }
        let failed = fallback::append(
            &self.settings.fallback_path,
            records,
            self.settings.fallback_bytes,
        )
        .is_err();
        lock(&self.shared.status).fallback_failed = failed;
        if failed && writeln!(io::stderr().lock(), "logging: fallback write failed").is_err() {
            self.settings.stderr = false;
        }
        false
    }

    fn summarize(&mut self) {
        let dropped = counts(&self.shared.dropped);
        let failed = counts(&self.shared.write_failures);
        if (dropped == self.summarized_drops && failed == self.summarized_failures)
            || self.database.is_none()
        {
            return;
        }
        let record = Arc::new(LogRecord {
            id: None,
            time: SystemTime::now(),
            level: Level::WARN,
            target: "logging".to_owned(),
            message: "log delivery losses".to_owned(),
            fields: ["error", "warn", "info", "debug", "trace"]
                .into_iter()
                .zip(dropped.into_iter().zip(failed))
                .zip(
                    self.summarized_drops
                        .into_iter()
                        .zip(self.summarized_failures),
                )
                .flat_map(
                    |((level, (dropped, failed)), (previous_drops, previous_failures))| {
                        [
                            (
                                format!("dropped_{level}"),
                                (dropped - previous_drops).to_string(),
                            ),
                            (
                                format!("write_failed_{level}"),
                                (failed - previous_failures).to_string(),
                            ),
                        ]
                    },
                )
                .collect(),
            spans: Vec::new(),
            run_id: self.settings.run.run_id.clone(),
            task_id: None,
            session_id: None,
            project_id: None,
        });
        if self.write(&[record]) {
            self.summarized_drops = dropped;
            self.summarized_failures = failed;
        }
    }

    fn observe_panic(&mut self, ended_at: Option<i64>) {
        let observation = if crash::take_observation() && !self.recorded_panic {
            self.recorded_panic = true;
            let observed = now_micros();
            self.pending_panic = Some(observed);
            Some(observed)
        } else {
            None
        };
        if self.pending_panic.is_some() || ended_at.is_some() {
            self.update_run(ended_at);
        }
        if let Some(observed) = observation {
            let directory = self
                .settings
                .database_path
                .parent()
                .unwrap_or_else(|| Path::new("."));
            if crash::write_report(directory, &self.settings.run, observed).is_err()
                && writeln!(io::stderr().lock(), "logging: panic report write failed").is_err()
            {
                self.settings.stderr = false;
            }
        }
    }

    fn update_run(&mut self, ended_at: Option<i64>) {
        if let Some(database) = &mut self.database {
            match database.update_run(
                &self.settings.run.run_id,
                now_micros(),
                ended_at,
                self.pending_panic,
            ) {
                Ok(()) => self.pending_panic = None,
                Err(failure) => self.mark_storage_failure(failure),
            }
        }
    }

    fn check_capacity(&mut self, now: Instant) {
        if self.database.is_none() || now < self.next_capacity_check {
            return;
        }
        match database::file_sizes(&self.settings.database_path) {
            Ok(sizes) => {
                lock(&self.shared.status).file_sizes = Some(sizes);
                if sizes.total() > self.settings.max_bytes {
                    self.maintain(MaintenanceTrigger::Capacity);
                    self.next_capacity_check = now + CAPACITY_RETRY_INTERVAL;
                }
            }
            Err(failure) => {
                lock(&self.shared.status).read_failure = Some(failure);
                self.maintain(MaintenanceTrigger::Capacity);
                self.next_capacity_check = now + CAPACITY_RETRY_INTERVAL;
            }
        }
    }

    fn maintain(&mut self, trigger: MaintenanceTrigger) -> MaintenanceReport {
        let report = if let Some(database) = &mut self.database {
            database.maintain(
                now_micros(),
                self.shared.retention_days.load(Ordering::Relaxed),
                self.settings.max_bytes,
                trigger,
            )
        } else {
            let sizes = database::file_sizes(&self.settings.database_path).ok();
            MaintenanceReport {
                trigger,
                elapsed: Duration::ZERO,
                expired_rows: 0,
                capacity_rows: 0,
                before: sizes,
                after: sizes,
                outcome: MaintenanceOutcome::Failed(
                    lock(&self.shared.status)
                        .storage_failure
                        .unwrap_or(StorageFailure::Database),
                ),
                still_over_threshold: sizes.map(|sizes| sizes.total() > self.settings.max_bytes),
                checkpoint_blocked: None,
                reclaimed_pages: 0,
            }
        };
        let mut status = lock(&self.shared.status);
        if let Some(sizes) = report.after {
            status.file_sizes = Some(sizes);
        }
        status.latest_maintenance = Some(report.clone());
        report
    }
}

fn counts(counters: &[AtomicU64; 5]) -> [u64; 5] {
    std::array::from_fn(|index| counters[index].load(Ordering::Relaxed))
}

fn emit_stderr(records: &[Arc<LogRecord>]) -> io::Result<()> {
    let mut output = io::stderr().lock();
    for record in records {
        writeln!(
            output,
            "{} {} {} {:?}",
            record.level, record.target, record.message, record.fields
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{MarkStopped, REOPEN_INTERVAL, Shared, Worker, WriterSettings, lock};
    use crate::contracts::{FlushOutcome, LogError, LogQuery, LogRecord, RunInfo, now_micros};
    use crate::crash;
    use crate::live::LiveBuffer;
    use std::error::Error;
    use std::process::{self, Command, Stdio};
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};
    use std::{env, fs, io, panic};
    use tracing::Level;

    fn event(level: Level) -> Arc<LogRecord> {
        Arc::new(LogRecord {
            id: None,
            time: SystemTime::UNIX_EPOCH,
            level,
            target: "logging".to_owned(),
            message: "test event".to_owned(),
            fields: Vec::new(),
            spans: Vec::new(),
            run_id: "0123456789abcdef-fedcb98765432101".to_owned(),
            task_id: None,
            session_id: None,
            project_id: None,
        })
    }

    fn run(started_at: i64) -> RunInfo {
        RunInfo {
            run_id: "0123456789abcdef-fedcb98765432101".to_owned(),
            started_at,
            ended_at: None,
            heartbeat: Some(started_at),
            panic_observed_at: None,
            version: "1.0.0".to_owned(),
            os: env::consts::OS.to_owned(),
            arch: env::consts::ARCH.to_owned(),
            gpu_backend: None,
        }
    }

    #[test]
    fn each_queue_reserves_capacity_and_dequeue_preserves_acceptance_order() {
        let shared = Shared::new(7, 1, 1);
        shared.enqueue(event(Level::INFO));
        shared.enqueue(event(Level::DEBUG));
        shared.enqueue(event(Level::WARN));
        shared.enqueue(event(Level::ERROR));
        let mut batch = Vec::new();
        shared.take_batch(&mut batch);
        assert_eq!(
            batch
                .iter()
                .map(|queued| queued.record.level)
                .collect::<Vec<_>>(),
            [Level::INFO, Level::WARN],
        );
        assert_eq!(shared.status("test").dropped, [1, 0, 0, 1, 0]);
        shared.complete(&batch, true);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
    }

    #[test]
    fn timed_out_controls_leave_records_eligible_for_commit() {
        let shared = Shared::new(7, 1, 1);
        shared.enqueue(event(Level::INFO));
        let held = lock(&shared.queues);
        let budget = Duration::from_millis(2);
        let started = Instant::now();
        assert_eq!(shared.flush(budget), FlushOutcome::TimedOut);
        assert!(started.elapsed() >= budget);
        drop(held);
        let mut batch = Vec::new();
        shared.take_batch(&mut batch);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::TimedOut);
        shared.complete(&batch, true);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Written);
    }

    #[test]
    fn accepted_later_events_and_losses_do_not_delay_existing_barrier() -> Result<(), FlushOutcome>
    {
        let shared = Shared::new(7, 1, 1);
        let mut batch = Vec::new();
        shared.enqueue(event(Level::INFO));
        shared.take_batch(&mut batch);
        let started = Instant::now();
        let barrier = shared.establish_barrier(started, Duration::ZERO)?;
        shared.enqueue(event(Level::WARN));
        shared.enqueue(event(Level::ERROR));
        shared.complete(&batch, true);
        assert_eq!(
            shared.await_barrier(barrier, started, Duration::ZERO),
            FlushOutcome::Written
        );
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::TimedOut);
        batch.clear();
        shared.take_batch(&mut batch);
        shared.complete(&batch, false);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        assert_eq!(shared.status("test").write_failures, 1);
        Ok(())
    }

    #[test]
    fn unavailable_worker_cannot_acknowledge_flush_or_maintenance() {
        let shared = Shared::new(7, 1, 1);
        drop(MarkStopped(&shared));
        shared.enqueue(event(Level::INFO));
        let mut pending = Vec::new();
        shared.take_batch(&mut pending);
        assert!(pending.is_empty());
        assert_eq!(shared.status("test").dropped, [0, 0, 1, 0, 0]);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        assert!(matches!(shared.maintenance(), Err(LogError::Worker)));
    }

    #[test]
    fn settled_barrier_keeps_its_outcome_when_worker_stops() -> Result<(), FlushOutcome> {
        let shared = Shared::new(7, 1, 1);
        shared.enqueue(event(Level::INFO));
        let started = Instant::now();
        let barrier = shared.establish_barrier(started, Duration::ZERO)?;
        let mut pending = Vec::new();
        shared.take_batch(&mut pending);
        shared.complete(&pending, true);
        drop(MarkStopped(&shared));
        assert_eq!(
            shared.await_barrier(barrier, started, Duration::ZERO),
            FlushOutcome::Written
        );
        Ok(())
    }

    #[test]
    fn shutdown_after_database_recovery_writes_final_loss_summary() -> Result<(), Box<dyn Error>> {
        let started_at = now_micros();
        let directory = env::temp_dir().canonicalize()?.join(format!(
            "openflow-logging-writer-{}-{started_at}",
            process::id()
        ));
        fs::create_dir(&directory)?;
        let path = directory.join("logs.db");
        fs::create_dir(&path)?;
        let fallback_path = directory.join("fallback.log");
        let shared = Shared::new(7, 1, 1);
        let mut worker = Worker::new(
            &shared,
            WriterSettings {
                database_path: path.clone(),
                fallback_path: fallback_path.clone(),
                max_bytes: 500_000_000,
                fallback_bytes: 8192,
                stderr: false,
                run: run(started_at),
            },
        )?;
        assert!(shared.status("test").storage_failure.is_some());
        shared.enqueue(event(Level::INFO));
        let mut pending = Vec::new();
        shared.take_batch(&mut pending);
        let record = &pending.first().ok_or("event was not queued")?.record;
        let committed = worker.write(std::slice::from_ref(record));
        assert!(!committed);
        shared.complete(&pending, committed);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        assert!(fs::metadata(fallback_path)?.len() > 0);
        worker.pending_panic = Some(started_at);
        fs::remove_dir(path)?;

        worker.reopen(Instant::now() + REOPEN_INTERVAL);
        assert!(shared.status("test").storage_failure.is_none());
        shared.shutdown(Duration::ZERO);
        let (_maintenance, requests) = mpsc::sync_channel(1);
        worker.run(&requests);
        let database = worker.database.as_ref().ok_or("storage did not reopen")?;
        let run = database
            .previous_run("another-run")
            .map_err(LogError::from)?
            .ok_or("run was not recorded")?;
        assert!(run.ended_at.is_some());
        assert_eq!(run.panic_observed_at, Some(started_at));
        let page = database.query(&LogQuery::new()).map_err(LogError::from)?;
        let [summary] = page.records.as_slice() else {
            return Err("missing single loss summary".into());
        };
        assert_eq!(summary.message, "log delivery losses");
        assert!(
            summary
                .fields
                .iter()
                .any(|(key, value)| key == "write_failed_info" && value == "1")
        );
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        drop(worker);
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn fallback_failure_marks_degraded_status_and_counts_write_loss() -> Result<(), Box<dyn Error>>
    {
        let started_at = now_micros();
        let directory = env::temp_dir().canonicalize()?.join(format!(
            "openflow-logging-fallback-failure-{}-{started_at}",
            process::id()
        ));
        fs::create_dir(&directory)?;
        let fallback_path = directory.join("fallback.log");
        let shared = Shared::new(7, 1, 1);
        let mut worker = Worker::new(
            &shared,
            WriterSettings {
                database_path: directory.join("logs.db"),
                fallback_path: fallback_path.clone(),
                max_bytes: 500_000_000,
                fallback_bytes: 8192,
                stderr: false,
                run: run(started_at),
            },
        )?;
        worker.database = None;
        if fallback_path.exists() {
            fs::remove_file(&fallback_path)?;
        }
        fs::create_dir(&fallback_path)?;
        shared.enqueue(event(Level::INFO));
        let mut batch = Vec::new();
        shared.take_batch(&mut batch);
        let record = &batch.first().ok_or("event was not queued")?.record;
        let committed = worker.write(std::slice::from_ref(record));
        assert!(!committed);
        shared.complete(&batch, committed);
        let status = shared.status("test");
        assert!(status.fallback_failed);
        assert_eq!(status.write_failures, 1);
        assert_eq!(shared.flush(Duration::ZERO), FlushOutcome::Degraded);
        fs::remove_dir(&fallback_path)?;
        drop(worker);
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn process_hook_observes_panics_while_log_locks_are_held() -> Result<(), Box<dyn Error>> {
        const CHILD: &str = "OPENFLOW_WRITER_PANIC_CHILD";
        const PAYLOAD: &str = "OPENFLOW_PRIVATE_PANIC_PAYLOAD";
        if std::env::var_os(CHILD).is_some() {
            crash::install_panic_hook();

            let writer = Shared::new(7, 1, 1);
            {
                let _queue = lock(&writer.queues);
                assert!(panic::catch_unwind(|| panic!("{PAYLOAD}")).is_err());
                assert!(crash::take_observation());
            }

            let live = LiveBuffer::new(1);
            live.with_locked_ring(|| {
                assert!(panic::catch_unwind(|| panic!("{PAYLOAD}")).is_err());
                assert!(crash::take_observation());
            });

            let (ready, held) = mpsc::sync_channel(0);
            let (release, wait) = mpsc::sync_channel(0);
            let lock_owner = thread::spawn(move || {
                let _stderr = io::stderr().lock();
                if ready.send(()).is_ok() {
                    assert!(wait.recv().is_ok());
                }
            });
            held.recv()?;
            let panicked = panic::catch_unwind(|| panic!("{PAYLOAD}")).is_err();
            release.send(())?;
            assert!(lock_owner.join().is_ok());
            assert!(panicked);
            assert!(crash::take_observation());
        } else {
            let mut child = Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "writer::tests::process_hook_observes_panics_while_log_locks_are_held",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            let started = Instant::now();
            while child.try_wait()?.is_none() {
                if started.elapsed() >= Duration::from_secs(5) {
                    child.kill()?;
                    child.wait()?;
                    return Err("panic hook subprocess exceeded deadline".into());
                }
                thread::sleep(Duration::from_millis(5));
            }
            let output = child.wait_with_output()?;
            assert!(output.status.success());
            assert!(!String::from_utf8_lossy(&output.stderr).contains(PAYLOAD));
            assert!(!String::from_utf8_lossy(&output.stdout).contains(PAYLOAD));
        }
        Ok(())
    }
}
```


### T7 诊断包

- **目的**　生成可交给用户的脱敏诊断包，保护现存文件并能在导出错误时收尾。
- **前置**　T1 的公共类型和版本清洗、T4 的短读和 T9 的安全报告接口。
- **文件与接口**　修改 `crates/logging/src/diagnostics.rs`。T10 调用 `export(&Database, &Path, &ExportRange, &dyn Fn() -> bool, &str) -> Result<DiagnosticsReport, LogError>`，日志目录由第二个参数给出。打开、序列化、写入和清理失败归为 `LogError::Export`，取消归为 `LogError::ExportCancelled`。
- **步骤**
  1. 用下列完整内容替换 `crates/logging/src/diagnostics.rs`。
  2. 执行本项测试与 debug 构建。
- **注意事项**　在 `<日志目录>/exports/` 下独占创建诊断目录，不接受调用方指定的目的地，范围、记录上限与取消按 [模块规格 › 诊断导出](../modules/logging.md#诊断导出)。先取最大行 ID，随后用短事务分页，持续写日志时也能结束，不保证导出期间未被维护删除的行仍可见。成功返回与错误清理均核对目录和文件身份，文件在原路径被替换时保留替代项。从白名单运行证据重建符合条件的 panic 报告。无日志，UI 映射导出结果。
- **测试**　验证独占冲突和失败清理只移除本次文件，Unix 验证原路径被替换时保留替代项。T10 覆盖公共导出、隐私和报告链接。
- **完成条件**　`cargo test -p logging --locked --lib diagnostics::tests` 通过 2 项（Unix，Windows 跳过原路径替换用例），debug 构建退出 0。

**代码**

#### `crates/logging/src/diagnostics.rs`

```rust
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
```


### T8 tracing 采集层

- **目的**　将事件和 span 变为有界安全记录，实时订阅和后台写入使用同一份数据。
- **前置**　T2 白名单、T3 环与 T6 入队。
- **文件与接口**　修改 `crates/logging/src/layer.rs`。T10 以 `StoreLayer::new(Arc<LiveBuffer>, Arc<Shared>, Arc<str>)` 构造采集层。订阅器回调收集白名单字段和跨度。
- **步骤**
  1. 用下列完整内容替换 `crates/logging/src/layer.rs`。
  2. 执行本项测试与 debug 构建。
- **注意事项**　字段约束先于格式化。用直接结构化字段传递状态和数字或字符串 ID。白名单文本字段的 `Display` 值先做有界格式化，再按字段形状校验；其余 `Debug`、自由格式消息和超长格式化值丢弃。固定事件名用 `message = "task started"` 等允许值。字段容量不足时优先保留关联 ID；span 深度超出上限时仍从完整 scope 提取关联 ID。过滤策略见 T10。前台不进行文件 IO，不等待写队列和实时环锁。此任务只采集调用方事件。无 i18n。
- **测试**　局部订阅器覆盖字段、span、未知来源和宽深上限。实际 `log` 桥接由 T10 验证。
- **完成条件**　`cargo test -p logging --locked --lib layer::tests` 通过 3 项，debug 构建退出 0。

**代码**

#### `crates/logging/src/layer.rs`

```rust
use std::fmt::{self, Write};
use std::sync::Arc;
use std::time::SystemTime;

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Subscriber};
use tracing_log::NormalizeEvent;
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

use crate::contracts::{LogRecord, SpanInfo};
use crate::live::LiveBuffer;
use crate::redact::{
    identifier_field, safe_message, safe_module, safe_number_field, safe_span_name,
    safe_text_field, text_field_name,
};
use crate::writer::Shared;

const MAX_FIELDS: usize = 12;
const MAX_SPANS: usize = 8;
const MAX_TEXT_BYTES: usize = 1024;

struct BoundedText {
    value: String,
}

impl Write for BoundedText {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if self.value.len() + text.len() > MAX_TEXT_BYTES {
            return Err(fmt::Error);
        }
        self.value.push_str(text);
        Ok(())
    }
}

fn formatted_text(value: &dyn fmt::Debug) -> Option<String> {
    let mut text = BoundedText {
        value: String::new(),
    };
    write!(text, "{value:?}").ok()?;
    Some(text.value)
}

#[derive(Default)]
struct Fields(Vec<(String, String)>);

impl Fields {
    fn set(&mut self, name: &str, value: impl FnOnce() -> String) {
        if let Some((_, old_value)) = self.0.iter_mut().find(|(key, _)| key == name) {
            *old_value = value();
        } else if self.0.len() < MAX_FIELDS {
            self.0.push((name.to_owned(), value()));
        } else if identifier_field(name)
            && let Some(field) = self
                .0
                .iter_mut()
                .rev()
                .find(|(key, _)| !identifier_field(key))
        {
            *field = (name.to_owned(), value());
        }
    }

    fn get(&self, name: &str) -> Option<&str> {
        field_value(&self.0, name)
    }
}

#[derive(Default)]
struct FieldVisitor {
    message: Option<String>,
    fields: Fields,
}

impl FieldVisitor {
    fn number(&mut self, field: &Field, value: impl fmt::Display) {
        if safe_number_field(field.name()) {
            self.fields.set(field.name(), || value.to_string());
        }
    }

    fn integer(&mut self, field: &Field, value: u128) {
        let name = field.name();
        if identifier_field(name) {
            if let Ok(identifier) = u64::try_from(value) {
                self.fields.set(name, || identifier.to_string());
            }
        } else {
            self.number(field, value);
        }
    }
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let name = field.name();
        if !text_field_name(name) {
            return;
        }
        let Some(text) = formatted_text(value) else {
            return;
        };
        if safe_text_field(name, &text) {
            self.fields.set(name, || text);
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        let name = field.name();
        if name == "message" {
            self.message = safe_message(value).map(str::to_owned);
        } else if safe_text_field(name, value) {
            self.fields.set(name, || value.to_owned());
        }
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        if let Ok(value) = u128::try_from(value) {
            self.integer(field, value);
        }
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.integer(field, u128::from(value));
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        if let Ok(value) = u128::try_from(value) {
            self.integer(field, value);
        }
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        self.integer(field, value);
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        if (0.0..=u64::MAX as f64).contains(&value) {
            self.number(field, format_args!("{value:.3}"));
        }
    }
}

fn field_value<'a>(fields: &'a [(String, String)], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

#[derive(Default)]
struct SpanIdentifiers {
    task_id: Option<String>,
    session_id: Option<String>,
    project_id: Option<String>,
}

impl SpanIdentifiers {
    fn record(&mut self, fields: &[(String, String)]) {
        if self.task_id.is_none() {
            self.task_id = field_value(fields, "task_id").map(str::to_owned);
        }
        if self.session_id.is_none() {
            self.session_id = field_value(fields, "session_id").map(str::to_owned);
        }
        if self.project_id.is_none() {
            self.project_id = field_value(fields, "project_id").map(str::to_owned);
        }
    }

    fn get(&self, name: &str) -> Option<&str> {
        match name {
            "task_id" => self.task_id.as_deref(),
            "session_id" => self.session_id.as_deref(),
            "project_id" => self.project_id.as_deref(),
            _ => None,
        }
    }
}

fn identifier(fields: &Fields, spans: &SpanIdentifiers, name: &str) -> Option<String> {
    fields
        .get(name)
        .or_else(|| spans.get(name))
        .map(str::to_owned)
}

fn source_module(target: &str, module_path: Option<&str>) -> Option<&'static str> {
    safe_module(module_path?)?;
    safe_module(target)
}

pub(crate) struct StoreLayer {
    live: Arc<LiveBuffer>,
    writer: Arc<Shared>,
    run_id: Arc<str>,
}

impl StoreLayer {
    pub(crate) fn new(live: Arc<LiveBuffer>, writer: Arc<Shared>, run_id: Arc<str>) -> Self {
        Self {
            live,
            writer,
            run_id,
        }
    }
}

impl<S> Layer<S> for StoreLayer
where
    S: Subscriber + for<'lookup> LookupSpan<'lookup>,
{
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        if let Some(span) = context.span(id)
            && source_module(span.metadata().target(), span.metadata().module_path()).is_some()
        {
            let mut visitor = FieldVisitor::default();
            attributes.record(&mut visitor);
            span.extensions_mut().insert(visitor.fields);
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, context: Context<'_, S>) {
        if let Some(span) = context.span(id)
            && source_module(span.metadata().target(), span.metadata().module_path()).is_some()
        {
            let mut visitor = FieldVisitor::default();
            values.record(&mut visitor);
            if let Some(fields) = span.extensions_mut().get_mut::<Fields>() {
                for (name, value) in visitor.fields.0 {
                    fields.set(&name, || value);
                }
            }
        }
    }

    fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
        let metadata = event.metadata();
        let module = if event.is_log() {
            None
        } else {
            source_module(metadata.target(), metadata.module_path())
        };

        let mut visitor = FieldVisitor::default();
        if module.is_some() {
            event.record(&mut visitor);
        }

        let mut spans = Vec::new();
        let mut identifiers = SpanIdentifiers::default();
        if let Some(scope) = context.event_scope(event) {
            for span in scope {
                if let Some(fields) = span.extensions().get::<Fields>() {
                    identifiers.record(&fields.0);
                    if spans.len() < MAX_SPANS {
                        spans.push(SpanInfo {
                            name: safe_span_name(span.name()).to_owned(),
                            fields: fields.0.clone(),
                        });
                    }
                }
            }
            spans.reverse();
        }
        let record = Arc::new(LogRecord {
            id: None,
            time: SystemTime::now(),
            level: *metadata.level(),
            target: module.unwrap_or("third_party").to_owned(),
            message: visitor.message.unwrap_or_else(|| match module {
                Some(_) => "log event".to_owned(),
                None => "third-party log event".to_owned(),
            }),
            task_id: identifier(&visitor.fields, &identifiers, "task_id"),
            session_id: identifier(&visitor.fields, &identifiers, "session_id"),
            project_id: identifier(&visitor.fields, &identifiers, "project_id"),
            fields: visitor.fields.0,
            spans,
            run_id: self.run_id.to_string(),
        });
        self.live.publish(record.clone());
        self.writer.enqueue(record);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tracing::field;
    use tracing_subscriber::{Registry, prelude::*};

    use super::*;

    struct RawValue<'a>(&'a AtomicBool);

    impl fmt::Debug for RawValue<'_> {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.0.store(true, Ordering::Relaxed);
            formatter.write_str("SYNTHETIC_RAW_MARKER")
        }
    }

    #[test]
    fn event_and_span_fields_are_sanitized_before_publishing() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber = Registry::default().with(StoreLayer::new(live, writer, "run-1".into()));
        let formatted = AtomicBool::new(false);

        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!(
                target: "agent::work",
                "task",
                task_id = field::Empty,
                raw = ?RawValue(&formatted),
                api_key = "SYNTHETIC_API_KEY"
            );
            span.record("task_id", "task-1");
            let _entered = span.enter();
            tracing::info!(
                target: "agent::work",
                message = "task started",
                state = "running",
                count = 4_u64,
                project_id = "/private/SYNTHETIC_PATH",
                prompt = "SYNTHETIC_PROMPT",
                raw = ?RawValue(&formatted),
                session_id = "session-1"
            );
            tracing::error!(
                target: "agent",
                message = "task finished",
                "error.code" = "agent.tool_failed",
                "error.id" = "423a8e7c-fe86-4fa2-afe6-350d64aff801",
                "error.causes" = "providers.timeout",
                project_id = %"project-7",
                "error.source" = "SYNTHETIC_SOURCE"
            );
            tracing::info!(target: "agent", "{:?}", RawValue(&formatted));
        });

        let entry = stream.try_next().expect("captured event");
        assert_eq!(entry.target, "agent");
        assert_eq!(entry.message, "task started");
        assert_eq!(entry.task_id.as_deref(), Some("task-1"));
        assert_eq!(entry.session_id.as_deref(), Some("session-1"));
        assert_eq!(entry.project_id, None);
        assert_eq!(
            entry.spans.first().map(|span| span.name.as_str()),
            Some("task")
        );
        assert_eq!(
            entry.fields,
            [
                ("state".into(), "running".into()),
                ("count".into(), "4".into()),
                ("session_id".into(), "session-1".into())
            ]
        );
        assert!(!format!("{entry:?}").contains("SYNTHETIC"));
        let failure = stream.try_next().expect("captured failure");
        assert_eq!(failure.message, "task finished");
        assert_eq!(failure.project_id.as_deref(), Some("project-7"));
        assert_eq!(
            failure.fields,
            [
                ("error.code".into(), "agent.tool_failed".into()),
                (
                    "error.id".into(),
                    "423a8e7c-fe86-4fa2-afe6-350d64aff801".into()
                ),
                ("error.causes".into(), "providers.timeout".into()),
                ("project_id".into(), "project-7".into())
            ]
        );
        assert!(!format!("{failure:?}").contains("SYNTHETIC"));
        let opaque = stream.try_next().expect("captured opaque message");
        assert_eq!(opaque.message, "log event");
        assert!(!formatted.load(Ordering::Relaxed));
    }

    #[test]
    fn unknown_target_and_fields_reduce_to_fixed_metadata() {
        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber = Registry::default().with(StoreLayer::new(live, writer, "run-1".into()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(
                target: "/private/SYNTHETIC_TARGET",
                message = "SYNTHETIC_MESSAGE",
                task_id = "task-1",
                status_code = 400_u64
            );
        });

        let entry = stream.try_next().expect("captured third-party event");
        assert_eq!(entry.target, "third_party");
        assert_eq!(entry.message, "third-party log event");
        assert!(entry.fields.is_empty());
        assert_eq!(entry.task_id, None);
        assert_eq!(entry.level, tracing::Level::WARN);
        assert_eq!(source_module("agent", Some("external::library")), None);
        assert_eq!(source_module("agent", None), None);
    }

    #[test]
    fn capture_bounds_span_depth_and_field_count() {
        fn nested(remaining: usize) {
            if remaining == 0 {
                tracing::info!(
                    target: "agent",
                    attempt = 1,
                    bytes = 1,
                    count = 1,
                    duration_ms = 1,
                    duration_us = 1,
                    elapsed_ms = 1,
                    elapsed_us = 1,
                    retry_count = 1,
                    size = 1,
                    size_bytes = 1,
                    status_code = 200,
                    session_id = 2_u64,
                    project_id = 3_u128
                );
            } else {
                let span = tracing::info_span!(
                    target: "agent",
                    "task",
                    count = remaining,
                    task_id = field::Empty
                );
                if remaining == MAX_SPANS + 2 {
                    span.record("task_id", "task-1");
                }
                let _entered = span.enter();
                nested(remaining - 1);
            }
        }

        let live = Arc::new(LiveBuffer::new(4));
        let stream = live.subscribe();
        let writer = Arc::new(Shared::new(7, 8, 8));
        let subscriber = Registry::default().with(StoreLayer::new(live, writer, "run-1".into()));
        tracing::subscriber::with_default(subscriber, || nested(MAX_SPANS + 2));

        let entry = stream.try_next().expect("captured event");
        assert_eq!(entry.fields.len(), MAX_FIELDS);
        assert_eq!(entry.spans.len(), MAX_SPANS);
        assert_eq!(entry.task_id.as_deref(), Some("task-1"));
        assert_eq!(entry.session_id.as_deref(), Some("2"));
        assert_eq!(entry.project_id.as_deref(), Some("3"));
        assert_eq!(
            entry
                .spans
                .last()
                .and_then(|span| field_value(&span.fields, "count")),
            Some("1")
        );
    }
}
```


### T10 公共装配与集成验收

- **目的**　在日志落点就绪之后安装进程全局采集，并让应用获得可控的关闭和诊断接口。
- **前置**　T1–T9 合并。
- **文件与接口**　修改 `crates/logging/src/handle.rs`，创建 `crates/logging/tests/logging.rs`。 `init(LogConfig) -> Result<(LogHandle, LogGuard), LogError>` 验证配置，注册进程级订阅器、桥接和 hook。 `LogHandle` 方法实现 T1 的全部公开签名。
- **步骤**
  1. 用下列内容替换 `crates/logging/src/handle.rs`。验证目录，完成落点启动后注册进程订阅器。将桥接冲突记为部分降级。
  2. 创建 `crates/logging/tests/logging.rs` 为下列内容。通过当前测试二进制的子进程运行涉及全局状态的场景。
  3. 执行 §7。
- **注意事项**　调用方按目标和级别指定过滤。非法规则不替换旧过滤配置。初始过滤规则的优先级与 `FilterPinned` 见 [模块规格 › 过滤规则优先级](../modules/logging.md#过滤规则优先级)。`record_startup_failure` 与 `init` 同在 `handle.rs`，见 [启动失败文件](../modules/logging.md#启动失败文件)。对已有日志目录先验证类型和权限，再使用规范路径。guard 在后台释放，最多等待 3 秒。无递归日志。调用方通过下面的稳定键本地化。
- **测试**　公共 API 子进程覆盖全局状态、桥接干净路径和冲突、旧 app.log 原样保留、安全字段、数据库/WAL/实时/导出/stderr/回退隐私、并发进程和正常退出优先级。Unix 验证报告链接不会被复制。
- **完成条件**　`cargo test -p logging --locked --test logging` 通过 7 项，随后执行最终验收。

**代码**

#### `crates/logging/src/handle.rs`

```rust
use std::collections::hash_map::RandomState;
use std::fs::{self, DirBuilder};
use std::hash::BuildHasher;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tracing_subscriber::filter::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{Registry, reload};

use crate::contracts::{
    DiagnosticsReport, ExportRange, FlushOutcome, LogConfig, LogError, LogPage, LogQuery,
    LogStatus, MaintenanceReport, PreviousRun, RunInfo, now_micros, safe_version,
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
    #[cfg(unix)]
    builder.mode(0o700);
    match builder.create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(LogError::Directory),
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
    let directives = std::env::var("OPENFLOW_LOG")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(config.filter);
    let (layer, reload) = reload::Layer::new(filter(&directives)?);
    let directory = private_directory(&config.directory)?;
    let run = new_run(&config.app_version);
    let database_path = directory.join("logs.db");
    let shared = Arc::new(Shared::new(
        config.retention_days,
        config.urgent_capacity,
        config.normal_capacity,
    ));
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
        self.0
            .filter
            .reload(filter(directives)?)
            .map_err(|_| LogError::Worker)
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

    pub fn previous_run(&self) -> Option<PreviousRun> {
        let run = self
            .read(|reader| reader.previous_run(&self.0.run.run_id))
            .ok()??;
        let crash_report = run.panic_observed_at.and_then(|_| {
            crash::has_report(&self.0.directory, &run.run_id)
                .then(|| crash::report_path(&self.0.directory, &run.run_id))
        });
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

    pub fn export_diagnostics(
        &self,
        range: ExportRange,
        destination: &Path,
    ) -> Result<DiagnosticsReport, LogError> {
        let reader = database::open_reader(&self.0.database_path).map_err(|failure| {
            self.0.shared.set_read_failure(failure);
            LogError::Export
        })?;
        diagnostics::export(
            &reader,
            &self.0.directory,
            &range,
            destination,
            &new_run("").run_id,
        )
        .inspect(|_| self.0.shared.clear_read_failure())
    }

    pub fn database_path(&self) -> &Path {
        &self.0.database_path
    }
}
```

#### `crates/logging/tests/logging.rs`

```rust
use std::error::Error;
use std::fs::{self, DirBuilder};
use std::io;
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use logging::{
    ExportRange, FlushOutcome, Level, LogConfig, LogError, LogQuery, MaintenanceTrigger, RunExit,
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
        .args(["--exact", "subprocess", "--nocapture"])
        .env_remove("OPENFLOW_LOG")
        .env(CHILD_MODE, mode)
        .env(CHILD_DIRECTORY, directory)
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
    let config = LogConfig::new(&directory, "1.2.3").with_stderr(mode == "capture");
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
                ExportRange::Run(logging.status().run_id().into()),
                &directory,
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
            let report = previous.crash_report().ok_or("panic report missing")?;
            assert!(!fs::read_to_string(report)?.contains(PRIVACY_MARKER));
            let since = SystemTime::UNIX_EPOCH;
            logging.export_diagnostics(ExportRange::Since(since), &directory)?;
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
                let bundle = logging.export_diagnostics(ExportRange::Since(since), &directory)?;
                assert_eq!(bundle.files().len(), 3);
                fs::remove_file(report)?;
                fs::hard_link(&foreign, report)?;
                assert!(
                    logging
                        .previous_run()
                        .is_some_and(|run| run.crash_report().is_none())
                );
                let bundle = logging.export_diagnostics(ExportRange::Since(since), &directory)?;
                assert_eq!(bundle.files().len(), 3);
                assert_eq!(fs::read_to_string(foreign)?, PRIVACY_MARKER);
            }
        }
        _ => return Err("unknown child mode".into()),
    }
    drop(guard);
    Ok(())
}
```


### UI 本地化交接

`logging` 经 `app` 提供类型化结果。编写 `ui` 施工单时登记这些键与文案。旧版 `resources/i18n/` 的 `桌面日志写入失败：` 对应后台写入故障提示，参考实现只输出固定安全文本。

| 来源 | 键 | en | zh-CN |
|---|---|---|---|
| `LogError::Directory` | `log.error.directory` | Cannot access the log folder. | 无法访问日志目录。 |
| `LogError::Database` | `log.error.database` | The log database is unavailable. | 日志数据库不可用。 |
| `LogError::Corrupt` | `log.error.corrupt` | The log database is damaged. | 日志数据库已损坏。 |
| `LogError::InvalidFilter` | `log.error.invalid_filter` | The log filter is not valid. | 日志过滤规则无效。 |
| `LogError::InvalidRetention` | `log.error.invalid_retention` | Retention must be between 1 and 90 days. | 保留天数必须在 1 到 90 之间。 |
| `LogError::InvalidSizeThreshold` | `log.error.invalid_size_threshold` | The log size threshold is not valid. | 日志容量阈值无效。 |
| `LogError::Export` | `log.error.export` | Exporting diagnostics failed. | 导出诊断信息失败。 |
| `LogError::Worker` | `log.error.worker` | The logging worker is unavailable. | 日志写入线程不可用。 |
| `LogError::AlreadyInitialized` | `log.error.already_initialized` | Logging was already initialized. | 日志已初始化。 |
| `LogError::InvalidEvents` | `log.error.invalid_events` | The log event list is not valid. | 日志事件列表无效。 |
| `LogError::FilterPinned` | `log.error.filter_pinned` | The log filter is fixed by the OPENFLOW_LOG environment variable. | 日志过滤规则由环境变量 OPENFLOW_LOG 固定。 |
| `LogError::ExportCancelled` | `log.error.export_cancelled` | Exporting diagnostics was cancelled. | 已取消导出诊断信息。 |
| 存储降级 | `log.status.storage_degraded` | The log database is unavailable. New logs use a fallback file when possible. | 日志数据库不可用，新日志会尝试写入回退文件。 |
| 回退文件失败 | `log.status.fallback_failed` | Logs could not be written to the database or the fallback file. | 日志无法写入数据库或回退文件。 |
| `FilterSource::EnvironmentRejected` | `log.status.filter_environment_rejected` | The OPENFLOW_LOG value is not valid and was ignored. | OPENFLOW_LOG 的值无效，已忽略。 |
| 日志初始化失败 | `log.startup.unavailable` | Logging could not start. Details were saved to the startup failure file. | 日志无法启动，详情已写入启动失败文件。 |
| `log` 桥接注册冲突 | `log.status.bridge_degraded` | Some third-party logs cannot be captured. | 部分第三方日志无法采集。 |
| `FlushOutcome::Degraded` | `log.status.flush_degraded` | The log writer could not confirm that all logs reached the database. | 日志写入线程无法确认所有日志均已写入数据库。 |
| `FlushOutcome::TimedOut` | `log.status.flush_timed_out` | The log writer did not respond in time. | 日志写入线程未及时响应。 |
| `RunExit::PanicObserved` | `log.previous_run.panic_observed` | An application error was recorded during the previous run. | 上次运行期间记录到应用异常。 |
| `RunExit::SuspectedAbnormal` | `log.previous_run.suspected_abnormal` | The previous run may have ended unexpectedly. | 上次运行可能异常退出。 |
| 导出成功 | `log.export.done` | Diagnostics exported. | 诊断信息已导出。 |
| 导出被记录上限截断 | `log.export.truncated` | Only the newest records were exported. | 只导出了最新的记录。 |
| `PreviousRun::panic_observed` | `log.previous_run.panic_recorded` | An application error was recorded during the previous run, although it exited normally. | 上次运行虽然正常退出，期间仍记录到应用异常。 |

## 7. 最终验收

在仓库根执行以下命令。初次解析依赖后提交锁文件。已有缓存时可加 `--offline`。

```sh
cargo build -p logging --locked
cargo fmt --check
cargo clippy -p logging --locked --all-targets -- --deny warnings
cargo test -p logging --locked
cargo metadata --locked --format-version 1 --no-deps
```

检查元数据的 `packages` 中 `logging` 的所有依赖项及 `workspace_members` 对应目录。 `dependencies[].path` 不得指向工作区成员，含构建、测试、重命名和目标平台限定依赖。使用 [模块验收表](../modules/logging.md#验收与测试) 对照以下证据。

| 验收 | 证据 |
|---|---|
| 公共接口与数据 | T1 下游编译测试、T4 SQLite 配置与分页、T10 公共接口和合成旧 `app.log`。 |
| 隐私 | T2/T8 白名单与边界、T7 导出清理、T10 逐个检查 SQLite、WAL、实时流、stderr、回退、导出及报告。 |
| 写入、维护、恢复 | T4 的独立故障用例，T6 的分级队列、全期限 flush、回退后重连与回退失败，T10 的进程并发和手动维护报告。 |
| panic 与退出 | T1 的运行证据优先级，T6 的真实持锁子进程，T10 的后台持久化和关闭后重开。 |
| 应用与性能 | `app`/ `ui` 接入后确认日志初始化先于 GPUI，日志初始化失败仍能启动。查询、维护、上次运行读取、导出、等待订阅和关闭等待在后台。测关闭、正常高频、队列饱和和慢盘四档生产端时延、队列峰值与同机 GPUI 输入时延。 |
| 平台与设备 | macOS、Windows、Linux 各运行上述命令，抽测本地目录和 ACL、文件占用、WAL/回退、关闭期限。分别执行进程强杀和设备断电场景，按 `synchronous=NORMAL` 判断持久性。 |

验证环境：macOS 15.8.3 x86_64、Rust 1.100.1、SQLite 3.54.1。验证结果：build、fmt、Clippy 与全量 logging 测试报告单元测试 35 项、集成测试 7 项、文档测试 0 项。工作区 Cargo 清单报告未使用的 `ui` workspace 依赖。锁文件 SHA-256 为 `28d9a8a8fe1bce66bb98c5a458c59fdfe82359e17a3e26a4c178ec4a08bafd76`。
