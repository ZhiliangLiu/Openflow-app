# logging 任务拆解

模块文档：[`../modules/logging.md`](../modules/logging.md)。写作规则：[`AGENTS.md`](AGENTS.md)。本文是按顺序、可并行执行的施工单；设计理由在模块文档里，这里只写怎么做。

## 1. 概述

`logging` 是所有业务 crate 共用的日志模块（P0，最先交付）。它把 `tracing` 事件脱敏后写入本地 SQLite（默认保留 7 天），同时提供实时订阅、查询、崩溃记录和诊断导出。除 `types` 与 `library/` 外，所有 crate 都依赖它，并只通过它再导出的宏（`logging::info!` 等）打日志。

本文的全部代码已在独立工程中验证：`cargo fmt --check`、`cargo clippy --all-targets -- --deny warnings` 通过，`cargo test` 共 46 个测试通过，并且按第 4 节的并行批次顺序逐批构建、测试过（批 1 后 28 个，批 2 后 32 个，批 3 后 35 个，批 4 后 46 个）。

## 2. 给实现者的规则（每个子任务都适用）

1. **代码里不允许任何注释**（`//`、`///`、`//!`、`/* */`）。解释写在文档里。
2. 只修改所在任务「文件」表里列出的文件，不要碰其他 crate、根 `Cargo.toml`、`AGENTS.md`、模块文档。
3. 文件内容**逐字**写入，不要改名、不要"优化"、不要换格式。写完运行 `cargo fmt`，不应产生任何改动。
4. 不要新增依赖，不要改版本，不要打开 rusqlite 的其他 feature。
5. 非测试代码里没有 `unwrap`、`expect`、`panic!`、`unsafe`、`let _ =` 丢弃错误。测试代码允许 `unwrap()`，这是对仓库规则的有意例外。
6. 只用 debug 构建与 `cargo` 命令验证，不要 release。
7. 不要用 `#[allow]` 压制警告。脚手架阶段之后，如果出现 `dead_code` 警告，说明你写错了或者别的任务还没完成；`cargo clippy` 的最终验收只在批 4 之后执行。
8. 不要自己加字段、方法或文件。需要改契约，按 `../AGENTS.md` 的「Contracts first」另提变更。
9. 与文档结果不一致时，先逐字对照文档，不要改逻辑。

## 3. 最终文件结构

| 文件 | 作用 |
|---|---|
| `crates/logging/Cargo.toml` | 依赖清单 |
| `crates/logging/src/logging.rs` | crate 根：声明模块，再导出公开契约和入口 |
| `crates/logging/src/contracts.rs` | 全部公开类型、常量、错误、再导出的 `tracing` 宏 |
| `crates/logging/src/redact.rs` | `Secret<T>`；敏感字段名与密钥形态值的脱敏 |
| `crates/logging/src/live.rs` | 内存环形缓冲与订阅流 `LogStream` |
| `crates/logging/src/database.rs` | SQLite：建库迁移、批量写入、查询、清理、容量上限、上次运行判定 |
| `crates/logging/src/fallback.rs` | 数据库不可用时的 JSON 行降级文件 |
| `crates/logging/src/writer.rs` | 有界队列与单写线程；保留期、容量、心跳维护；flush；退出标记 |
| `crates/logging/src/layer.rs` | `tracing` 采集层：事件/span → 记录，脱敏，分发到缓冲与队列 |
| `crates/logging/src/crash.rs` | panic 钩子与崩溃报告文件 |
| `crates/logging/src/diagnostics.rs` | 诊断包导出（目录） |
| `crates/logging/src/handle.rs` | `init`、`LogHandle`、`LogGuard`，把以上模块装配起来 |

## 4. 依赖关系与并行批次

任务间依赖：

* T1（脚手架）：无。
* T2 redact、T3 live、T4 database、T5 fallback：只需要 T1。
* T6 writer：需要 T4、T5（用 `database::*`、`FallbackFile`）和 T3（`live::lock`）。
* T7 diagnostics：需要 T4、T2。
* T8 layer：需要 T2、T3、T4、T6（用 `Shared`）。
* T9 crash：需要 T2、T3、T6。
* T10 handle：需要 T3 到 T9 全部。

并行批次（同一批内的任务改不同文件，可以同时由不同子任务执行）：

| 批 | 任务 | 开始前需完成 | 结束时的验收 |
|---|---|---|---|
| 0 | T1 脚手架 | 无 | `cargo build -p logging` 通过 |
| 1 | T2 redact、T3 live、T4 database、T5 fallback（4 路并行） | 批 0 | `cargo test -p logging` 通过 28 个 |
| 2 | T6 writer、T7 diagnostics（2 路并行） | 批 1 | 通过 32 个 |
| 3 | T8 layer、T9 crash（2 路并行） | 批 2 | 通过 35 个 |
| 4 | T10 handle 与最终验收 | 批 3 | fmt、clippy、46 个测试 |

文件归属：每个任务只拥有自己列出的文件。`logging.rs`、`contracts.rs`、`Cargo.toml` 只在 T1 写入，之后任何任务都不得修改。脚手架里为 T2 到 T10 预先放了会编译的占位文件，各任务**整个替换**自己的那一个文件。合并方式：各子任务把文件写进同一工作树即可，互不冲突；每批结束由负责人跑该批的验收命令。

## 5. 日志与 i18n 方案

**日志**：`logging` 本身是日志实现，所以：

* 本模块内部**不调用** `logging::info!` 之类的宏（会递归写自己）。唯一的例外是 `crash.rs` 里 panic 钩子发的一条 `error`，目标为 `panic`，字段 `location`，这是为了让崩溃出现在日志里。
* 内部异常通过状态上报而不是日志：写库失败设置 `LogStatus.degraded`，其他后台错误设置 `LogStatus.last_error`，丢弃事件写一条目标为 `logging` 的 `warn` 记录（`dropped N log events because the queue was full`，字段 `dropped`）。
* 脱敏是第二道防线：业务代码仍须遵守 `../AGENTS.md` 的 Logging 一节。

**i18n**：本 crate 不产生任何界面文案。它只返回稳定的类型化错误和状态，由 `ui` 的任务映射成本地化文案。下表供 `ui` 的施工单使用（键、`en`、`zh-CN`；旧版没有对应键，`resources/i18n/` 里不存在可复用的日志相关键）：

| 来源 | 键 | en | zh-CN |
|---|---|---|---|
| `LogError::Directory` | `log.error.directory` | Cannot access the log folder. | 无法访问日志目录。 |
| `LogError::Database` | `log.error.database` | The log database failed. | 日志数据库出错。 |
| `LogError::Corrupt` | `log.error.corrupt` | The log database was damaged and has been reset. | 日志数据库已损坏，已重建。 |
| `LogError::InvalidFilter` | `log.error.invalid_filter` | The log filter is not valid. | 日志过滤规则无效。 |
| `LogError::InvalidRetention` | `log.error.invalid_retention` | Retention must be between 1 and 90 days. | 保留天数必须在 1 到 90 之间。 |
| `LogError::Export` | `log.error.export` | Exporting diagnostics failed. | 导出诊断信息失败。 |
| `LogError::Worker` | `log.error.worker` | The logging worker stopped. | 日志写入线程已停止。 |
| `LogError::AlreadyInitialized` | `log.error.already_initialized` | Logging was already initialized. | 日志已初始化。 |
| `LogStatus.degraded` 非空 | `log.status.degraded` | Logs are being saved to a fallback file. | 日志正在写入降级文件。 |
| `PreviousRun.abnormal` | `log.previous_run.abnormal` | The app did not close normally last time. Export diagnostics? | 上次未正常退出，是否导出诊断信息？ |
| 导出成功 | `log.export.done` | Diagnostics exported. | 诊断信息已导出。 |

## 6. master 参考

新版是重新设计，不迁移旧数据。旧版只有一处相关代码：

* `master:apps/desktop/src/bootstrap.ts`，第 5 到 19 行：把 `console.log/info/warn/error/debug` 包装后以 `[ISO时间] [方法] 内容` 追加写入 `app.log`，文件权限 `0o600`。读它的目的是了解旧行为。
* 旧版只在 Windows 上启用（`process.platform === "win32"`）；新版所有平台一致。
* 要保留的意图：日志先于其余依赖初始化；文件仅当前用户可读（见第 10 节未决问题）。
* 要丢弃的：覆写 `console`、纯文本格式、单文件无限增长、没有保留期和脱敏。旧的 `app.log` 不导入、不迁移。
* 其余 `console.error(...)` 调用点（`apps/desktop/src/index.ts`、`apps/server/src/utils/**` 等）由各业务模块自己的施工单改成 `logging::error!`，不在本任务范围。

读法：`git show master:apps/desktop/src/bootstrap.ts | sed -n 1,30p`。

## 7. 公开接口总表

全部定义在 T1 的 `contracts.rs` 和 T10 的 `handle.rs` 中，其他 crate 只使用这些：

| 项 | 签名 | 说明 |
|---|---|---|
| 宏 | `logging::{error,warn,info,debug,trace,span,event,*_span}!`、`Level`、`Span`、`Instrument` | `tracing` 的再导出 |
| `Secret<T>` | `new(T)`、`expose(&self) -> &T`、`into_inner(self) -> T` | `Debug`、`Display` 只输出 `[redacted]` |
| `LogConfig` | `LogConfig::new(directory, app_version)`；公开字段 `directory`、`filter`（默认 `info`）、`retention_days`（默认 7）、`max_database_bytes`（默认 500 MiB）、`stderr`、`live_buffer`（默认 5000）、`app_version` | `#[non_exhaustive]` |
| `init` | `init(LogConfig) -> Result<(LogHandle, LogGuard), LogError>` | 进程内只能成功一次；设置全局订阅者、`log` 桥、panic 钩子 |
| `LogGuard` | 丢弃时停止写线程并把本次运行标为 `clean` | 必须持有到进程退出 |
| `LogHandle`（可克隆） | `set_filter(&str)`、`set_retention_days(u32)`、`subscribe() -> LogStream`、`query(LogQuery) -> Result<LogPage, LogError>`、`previous_run() -> Option<PreviousRun>`、`status() -> LogStatus`、`flush(Duration) -> bool`、`run_maintenance() -> bool`、`export_diagnostics(ExportRange, &Path) -> Result<DiagnosticsReport, LogError>`、`database_path() -> &Path` | |
| `LogStream` | `try_next() -> Option<LogRecord>`、`next_timeout(Duration) -> Option<LogRecord>`、`dropped() -> u64` | |
| `LogQuery` | `LogQuery::new()`；字段 `from`、`to`、`min_level`、`targets`、`task_id`、`session_id`、`run_id`、`text`、`cursor`、`newest_first`、`limit` | `limit` 被限制在 1 到 1000 |
| 其他 | `LogRecord`、`SpanInfo`、`LogPage`、`LogStatus`、`PreviousRun`、`ExportRange`、`DiagnosticsReport`、`LogError`（8 个变体） | |
| 环境变量 | `OPENFLOW_LOG` | 非空时覆盖 `LogConfig.filter` |

## 8. 数据流

```
logging::info!(..) ──► tracing ──► Registry
                                     ├─ reload::Layer<EnvFilter>   运行时改过滤规则
                                     ├─ StoreLayer (layer.rs)
                                     │    ├─ 脱敏，构造 RawRecord
                                     │    ├─ LiveBuffer.push        (live.rs，UI 订阅)
                                     │    └─ Shared.push            (writer.rs，有界队列，不做 IO)
                                          └─ stderr 文本行（脱敏后）     仅 stderr = true

写线程 logging-writer (writer.rs)
   约每 50ms 取一批 → database::insert_batch（单事务）
   每小时或手动：purge_before(保留天数) + enforce_size_cap + incremental_vacuum
   每 30 秒：runs.heartbeat
   写库失败 → 切换到 fallback.log
   退出：写完剩余 → runs.exit_kind = clean | panic
```


---

## T1：脚手架：清单、crate 根、公开契约、占位文件（批 0）

**目的**：把依赖、模块声明和全部公开类型一次性定下来，并为 T2 到 T10 预先放好会编译的占位文件。这样后面各任务只整体替换自己的那一个文件，可以并行，且互不修改共享文件。

**前置**：无。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/Cargo.toml` | 替换 | 依赖清单 |
| `crates/logging/src/logging.rs` | 替换 | 声明全部模块，再导出契约与入口 |
| `crates/logging/src/contracts.rs` | 替换 | 公开类型、常量、错误、`tracing` 再导出 |
| `crates/logging/src/redact.rs` | 创建 | 占位，T2 整体替换 |
| `crates/logging/src/live.rs` | 创建 | 占位，T3 整体替换 |
| `crates/logging/src/handle.rs` | 创建 | 占位，T10 整体替换 |
| `crates/logging/src/crash.rs、database.rs、diagnostics.rs、fallback.rs、layer.rs、writer.rs` | 创建 | 空文件，分别由 T9、T4、T7、T5、T8、T6 整体替换 |

**接口**：

接口见第 7 节。`contracts.rs` 同时再导出 `crate::live::LogStream` 与 `crate::redact::Secret`，所以占位文件必须提供这两个名字；`logging.rs` 再导出 `handle::{LogGuard, LogHandle, init}`，所以 `handle.rs` 占位也必须提供它们。

**步骤**：

1. 写 `Cargo.toml`。
2. 写 `src/logging.rs`。
3. 写 `src/contracts.rs`。
4. 写三个有内容的占位文件。
5. 创建六个空文件。
6. 运行 `cargo fmt`（空文件会被格式化为只含一个换行，正常），再 `cargo build -p logging`。

`Cargo.toml`（整个文件）：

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
tempfile = "3"
```

`src/logging.rs`（整个文件）：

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
pub use handle::{LogGuard, LogHandle, init};
```

`src/contracts.rs`（整个文件）：

```rust
use std::path::PathBuf;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

pub use tracing::{
    Instrument, Level, Span, debug, debug_span, error, error_span, event, info, info_span, span,
    trace, trace_span, warn, warn_span,
};

pub use crate::live::LogStream;
pub use crate::redact::Secret;

pub const DEFAULT_RETENTION_DAYS: u32 = 7;
pub const MAX_RETENTION_DAYS: u32 = 90;
pub const DEFAULT_MAX_DATABASE_BYTES: u64 = 500 * 1024 * 1024;
pub const DEFAULT_LIVE_BUFFER: usize = 5000;

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LogConfig {
    pub directory: PathBuf,
    pub filter: String,
    pub retention_days: u32,
    pub max_database_bytes: u64,
    pub stderr: bool,
    pub live_buffer: usize,
    pub app_version: String,
}

impl LogConfig {
    pub fn new(directory: impl Into<PathBuf>, app_version: impl Into<String>) -> Self {
        Self {
            directory: directory.into(),
            filter: "info".to_owned(),
            retention_days: DEFAULT_RETENTION_DAYS,
            max_database_bytes: DEFAULT_MAX_DATABASE_BYTES,
            stderr: false,
            live_buffer: DEFAULT_LIVE_BUFFER,
            app_version: app_version.into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LogError {
    #[error("log directory unavailable: {0}")]
    Directory(String),
    #[error("database error: {0}")]
    Database(String),
    #[error("database is corrupt: {0}")]
    Corrupt(String),
    #[error("invalid filter: {0}")]
    InvalidFilter(String),
    #[error("retention days must be between 1 and {MAX_RETENTION_DAYS}, got {0}")]
    InvalidRetention(u32),
    #[error("export failed: {0}")]
    Export(String),
    #[error("logging worker failed: {0}")]
    Worker(String),
    #[error("logging is already initialized")]
    AlreadyInitialized,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanInfo {
    pub name: String,
    pub fields: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct LogRecord {
    pub id: i64,
    pub time: SystemTime,
    pub level: Level,
    pub target: String,
    pub message: String,
    pub fields: Vec<(String, String)>,
    pub spans: Vec<SpanInfo>,
    pub run_id: String,
    pub task_id: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LogQuery {
    pub from: Option<SystemTime>,
    pub to: Option<SystemTime>,
    pub min_level: Level,
    pub targets: Vec<String>,
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub run_id: Option<String>,
    pub text: Option<String>,
    pub cursor: Option<i64>,
    pub newest_first: bool,
    pub limit: u32,
}

impl LogQuery {
    pub fn new() -> Self {
        Self {
            from: None,
            to: None,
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

impl Default for LogQuery {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
pub struct LogPage {
    pub records: Vec<LogRecord>,
    pub next_cursor: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct LogStatus {
    pub run_id: String,
    pub dropped_events: u64,
    pub degraded: Option<String>,
    pub last_error: Option<String>,
    pub database_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct PreviousRun {
    pub run_id: String,
    pub started_at: SystemTime,
    pub ended_at: Option<SystemTime>,
    pub exit_kind: Option<String>,
    pub abnormal: bool,
    pub crash_report: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct ExportRange {
    pub since: Option<SystemTime>,
    pub run_id: Option<String>,
}

impl ExportRange {
    pub fn all() -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone)]
pub struct DiagnosticsReport {
    pub directory: PathBuf,
    pub record_count: u64,
    pub files: Vec<PathBuf>,
}
```

`src/redact.rs`（占位）：

```rust
pub struct Secret<T>(T);
```

`src/live.rs`（占位）：

```rust
pub struct LogStream;
```

`src/handle.rs`（占位）：

```rust
pub struct LogGuard;

pub struct LogHandle;

pub fn init() {}
```

其余六个文件内容为空。

**注意事项**：

* `Cargo.toml` 里的 `version.workspace = true` 等继承自根 `Cargo.toml`，不要写具体版本号。
* `rusqlite` 的 `bundled` feature 会编译自带的 SQLite，首次构建较慢，属正常。
* `tracing-subscriber` 关闭了默认 feature，只开 `env-filter`、`registry`、`std`；不要加 `fmt`、`json`、`ansi` 等。
* 占位阶段编译会有 `dead_code` 或未使用警告，不要处理。
* `LogConfig`、`LogQuery`、`ExportRange`、`LogError` 带 `#[non_exhaustive]`，外部 crate 必须用 `::new()` / `::all()` 构造。

**日志与 i18n**：无日志、无 i18n：只有声明与占位。

**测试**：

无新增测试。

**完成标志**：

`cargo build -p logging` 成功（允许警告）。


---

## T2：脱敏与 Secret：redact.rs（批 1）

**目的**：保证密钥不会被写进日志：既按字段名屏蔽，也按值的形态屏蔽，并提供不会被打印出来的 `Secret<T>`。这是日志里最后一道防线，漏掉会造成真实泄露。

**前置**：T1。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/redact.rs` | 整体替换 | `Secret<T>`；`is_sensitive_name`、`redact_text`、`redact_field` |

**接口**：

* `pub struct Secret<T>`：`new(T)`、`expose(&self) -> &T`、`into_inner(self) -> T`；实现 `Debug`、`Display`（只输出 `[redacted]`）、`Clone`。
* `pub(crate) fn is_sensitive_name(&str) -> bool`
* `pub(crate) fn redact_text(&str) -> String`：隐藏 `Bearer` 之后的词，以及 `sk-`、`ghp_`、`gho_`、`ghs_`、`github_pat_`、`xox` 开头且长度 ≥ 20、`AKIA` 加 16 位大写字母数字、JWT 形态的词。
* `pub(crate) fn redact_field(name, value) -> String`：名字敏感则整体替换为 `[redacted]`，否则对值调用 `redact_text`。

**步骤**：

1. 打开 `src/redact.rs`。
2. 整体替换为下面内容。
3. 运行 `cargo test -p logging redact::`。

`src/redact.rs`（整个文件）：

```rust
use std::fmt;

pub const REDACTED: &str = "[redacted]";

const EXACT_NAMES: [&str; 12] = [
    "authorization",
    "proxy_authorization",
    "cookie",
    "set_cookie",
    "password",
    "passwd",
    "secret",
    "token",
    "apikey",
    "credential",
    "credentials",
    "bearer",
];

const SUFFIX_NAMES: [&str; 9] = [
    "_token",
    "_secret",
    "_password",
    "_passwd",
    "_secret_key",
    "_private_key",
    "_access_key",
    "_authorization",
    "_cookie",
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

impl<T: Clone> Clone for Secret<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

pub(crate) fn is_sensitive_name(name: &str) -> bool {
    let normalized = name.to_ascii_lowercase().replace('-', "_");
    EXACT_NAMES.contains(&normalized.as_str())
        || SUFFIX_NAMES
            .iter()
            .any(|suffix| normalized.ends_with(suffix))
        || normalized.contains("api_key")
}

fn is_token_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
}

fn looks_like_secret(token: &str) -> bool {
    let length = token.len();
    let prefixed = ["sk-", "ghp_", "gho_", "ghs_", "github_pat_", "xox"]
        .iter()
        .any(|prefix| token.starts_with(prefix));
    let aws_key = token.starts_with("AKIA")
        && length == 20
        && token
            .chars()
            .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit());
    let jwt = token.starts_with("eyJ") && token.matches('.').count() == 2 && length >= 30;
    (prefixed && length >= 20) || aws_key || jwt
}

pub(crate) fn redact_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut previous_word = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let start = rest.find(is_token_character).unwrap_or(rest.len());
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        if rest.is_empty() {
            break;
        }
        let end = rest
            .find(|character| !is_token_character(character))
            .unwrap_or(rest.len());
        let token = &rest[..end];
        if previous_word.eq_ignore_ascii_case("bearer") || looks_like_secret(token) {
            output.push_str(REDACTED);
        } else {
            output.push_str(token);
        }
        previous_word.clear();
        previous_word.push_str(token);
        rest = &rest[end..];
    }
    output
}

pub(crate) fn redact_field(name: &str, value: &str) -> String {
    if is_sensitive_name(name) {
        REDACTED.to_owned()
    } else {
        redact_text(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_names_are_detected() {
        for name in [
            "api_key",
            "OPENAI_API_KEY",
            "authorization",
            "access_token",
            "refresh-token",
            "password",
            "client_secret",
            "Cookie",
        ] {
            assert!(is_sensitive_name(name), "{name}");
        }
    }

    #[test]
    fn counters_and_ordinary_names_are_not_sensitive() {
        for name in [
            "max_tokens",
            "token_count",
            "tokens_used",
            "task_id",
            "path",
            "duration_ms",
        ] {
            assert!(!is_sensitive_name(name), "{name}");
        }
    }

    #[test]
    fn key_like_values_are_redacted() {
        let cases = [
            "sk-abcdefghijklmnopqrstuvwxyz",
            "ghp_abcdefghijklmnopqrstuvwxyz0123",
            "AKIAABCDEFGHIJKLMNOP",
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signaturesignature",
        ];
        for secret in cases {
            let redacted = redact_text(&format!("request failed with {secret} and more"));
            assert!(!redacted.contains(secret), "{redacted}");
            assert!(redacted.contains(REDACTED));
            assert!(redacted.starts_with("request failed with "));
            assert!(redacted.ends_with(" and more"));
        }
    }

    #[test]
    fn bearer_value_is_redacted() {
        let redacted = redact_text("Authorization: Bearer abc123def456");
        assert_eq!(redacted, "Authorization: Bearer [redacted]");
    }

    #[test]
    fn ordinary_text_is_untouched() {
        let text = "export finished in 120 ms (3 files, skip-list=none)";
        assert_eq!(redact_text(text), text);
    }

    #[test]
    fn redact_field_uses_the_name_first() {
        assert_eq!(redact_field("api_key", "anything"), REDACTED);
        assert_eq!(redact_field("path", "a/b"), "a/b");
    }

    #[test]
    fn secret_never_prints_its_value() {
        let secret = Secret::new("sk-abcdefghijklmnopqrstuvwxyz".to_owned());
        assert_eq!(format!("{secret}"), REDACTED);
        assert_eq!(format!("{secret:?}"), REDACTED);
        assert_eq!(secret.expose(), "sk-abcdefghijklmnopqrstuvwxyz");
    }
}
```

**注意事项**：

* 名字规则是精确名单加后缀名单加包含 `api_key`；`max_tokens`、`token_count` 不能被误判（测试覆盖），否则统计字段会被抹掉。
* 名字比较前转小写并把 `-` 换成 `_`。
* `redact_text` 按字符边界切分，字符串里有中文也不会 panic，不要改成按字节索引。

**日志与 i18n**：无日志：本文件是脱敏本身，不能递归；无 i18n：不含界面文案。

**测试**：

文件内 7 个测试：敏感名、计数类名不敏感、密钥形态被隐藏、`Bearer` 值被隐藏、普通文本原样、`redact_field` 先看名字、`Secret` 不打印值。

**完成标志**：

`cargo test -p logging redact::` 通过 7 个。


---

## T3：实时缓冲：live.rs（批 1）

**目的**：让 UI 能在不查库的情况下实时看到新日志，并且给 panic 报告提供「最近 N 条」。日志高频时订阅者慢不能拖慢写日志的线程，所以全程有界、丢旧不阻塞。

**前置**：T1。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/live.rs` | 整体替换 | `lock` 辅助、`LiveBuffer`、`LogStream` |

**接口**：

* `pub(crate) fn lock<T>(&Mutex<T>) -> MutexGuard<T>`：中毒也取回内部值，日志模块不能因别处 panic 而 panic。
* `pub struct LogStream`：`try_next() -> Option<LogRecord>`、`next_timeout(Duration) -> Option<LogRecord>`、`dropped() -> u64`。
* `pub(crate) struct LiveBuffer`：`new(capacity)`、`push(LogRecord)`、`recent(count) -> Vec<LogRecord>`、`subscribe() -> LogStream`。

**步骤**：

1. 打开 `src/live.rs`。
2. 整体替换为下面内容。
3. 运行 `cargo test -p logging live::`。

`src/live.rs`（整个文件）：

```rust
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::Duration;

use crate::contracts::LogRecord;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct StreamShared {
    queue: Mutex<VecDeque<LogRecord>>,
    wake: Condvar,
    capacity: usize,
    dropped: AtomicU64,
}

pub struct LogStream {
    shared: Arc<StreamShared>,
}

impl LogStream {
    pub fn try_next(&self) -> Option<LogRecord> {
        lock(&self.shared.queue).pop_front()
    }

    pub fn next_timeout(&self, timeout: Duration) -> Option<LogRecord> {
        let mut queue = lock(&self.shared.queue);
        if queue.is_empty() {
            queue = self
                .shared
                .wake
                .wait_timeout(queue, timeout)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        queue.pop_front()
    }

    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }
}

pub(crate) struct LiveBuffer {
    capacity: usize,
    recent: Mutex<VecDeque<LogRecord>>,
    streams: Mutex<Vec<Weak<StreamShared>>>,
}

impl LiveBuffer {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            recent: Mutex::new(VecDeque::new()),
            streams: Mutex::new(Vec::new()),
        }
    }

    pub(crate) fn push(&self, record: LogRecord) {
        {
            let mut recent = lock(&self.recent);
            if recent.len() >= self.capacity {
                recent.pop_front();
            }
            recent.push_back(record.clone());
        }
        let mut streams = lock(&self.streams);
        streams.retain(|weak| match weak.upgrade() {
            Some(shared) => {
                let mut queue = lock(&shared.queue);
                if queue.len() >= shared.capacity {
                    queue.pop_front();
                    shared.dropped.fetch_add(1, Ordering::Relaxed);
                }
                queue.push_back(record.clone());
                drop(queue);
                shared.wake.notify_one();
                true
            }
            None => false,
        });
    }

    pub(crate) fn recent(&self, count: usize) -> Vec<LogRecord> {
        let recent = lock(&self.recent);
        let skip = recent.len().saturating_sub(count);
        recent.iter().skip(skip).cloned().collect()
    }

    pub(crate) fn subscribe(&self) -> LogStream {
        let shared = Arc::new(StreamShared {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            capacity: self.capacity,
            dropped: AtomicU64::new(0),
        });
        lock(&self.streams).push(Arc::downgrade(&shared));
        LogStream { shared }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;
    use tracing::Level;

    fn record(message: &str) -> LogRecord {
        LogRecord {
            id: 0,
            time: SystemTime::now(),
            level: Level::INFO,
            target: "t".to_owned(),
            message: message.to_owned(),
            fields: Vec::new(),
            spans: Vec::new(),
            run_id: "r".to_owned(),
            task_id: None,
            session_id: None,
        }
    }

    #[test]
    fn recent_is_bounded_and_ordered() {
        let buffer = LiveBuffer::new(3);
        for n in 0..5 {
            buffer.push(record(&n.to_string()));
        }
        let messages: Vec<_> = buffer.recent(10).into_iter().map(|r| r.message).collect();
        assert_eq!(messages, ["2", "3", "4"]);
        assert_eq!(buffer.recent(2).len(), 2);
    }

    #[test]
    fn stream_receives_new_records_and_drops_the_oldest_when_full() {
        let buffer = LiveBuffer::new(2);
        let stream = buffer.subscribe();
        for n in 0..4 {
            buffer.push(record(&n.to_string()));
        }
        assert_eq!(stream.dropped(), 2);
        assert_eq!(stream.try_next().unwrap().message, "2");
        assert_eq!(stream.try_next().unwrap().message, "3");
        assert!(stream.try_next().is_none());
    }

    #[test]
    fn subscribers_are_independent_and_cleaned_up() {
        let buffer = LiveBuffer::new(10);
        let first = buffer.subscribe();
        {
            let second = buffer.subscribe();
            buffer.push(record("a"));
            assert_eq!(second.try_next().unwrap().message, "a");
        }
        buffer.push(record("b"));
        assert_eq!(first.try_next().unwrap().message, "a");
        assert_eq!(first.try_next().unwrap().message, "b");
        assert_eq!(lock(&buffer.streams).len(), 1);
    }

    #[test]
    fn next_timeout_returns_none_when_idle() {
        let buffer = LiveBuffer::new(2);
        let stream = buffer.subscribe();
        assert!(stream.next_timeout(Duration::from_millis(20)).is_none());
    }
}
```

**注意事项**：

* 订阅者队列满时丢最旧的一条并累加 `dropped`，绝不能阻塞 `push`。
* 订阅者用 `Weak` 保存，`LogStream` 被丢弃后下次 `push` 自动清理。
* `LiveBuffer.capacity` 至少为 1。
* `lock` 也被 T6、T9、T10 使用，签名不要改。

**日志与 i18n**：无日志：不能递归；无 i18n：订阅流只传数据。

**测试**：

4 个测试：环形缓冲有界且有序、订阅流满时丢最旧、订阅者互相独立且被清理、空闲时超时返回 `None`。

**完成标志**：

`cargo test -p logging live::` 通过 4 个。


---

## T4：SQLite 存储：database.rs（批 1）

**目的**：全模块的核心：建库与迁移、批量写入、查询与分页、保留期清理、容量上限、上次运行是否异常的判定。其他任务都通过它读写数据库。

**前置**：T1。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/database.rs` | 整体替换 | `RawRecord`、打开与恢复、写入、查询、清理、运行记录 |

**接口**：

* `pub(crate) struct RawRecord`：`time_micros`、`level`（1=error … 5=trace）、`target`、`message`、`fields`、`spans`、`task_id`、`session_id`、`project_id`、`thread`、`file`、`line`；方法 `to_log_record(&self, run_id) -> LogRecord`。
* `open(&Path) -> Result<Connection, LogError>`、`open_with_recovery(&Path)`（损坏则改名为 `logs.db.corrupt-<秒>` 再重建）、`open_reader(&Path)`。
* `insert_run`、`heartbeat`、`finish_run`、`mark_exit_kind`、`insert_batch(&mut Connection, run_id, &[RawRecord])`。
* `purge_before(&Connection, cutoff_micros, current_run_id) -> Result<u64>`、`enforce_size_cap(&Connection, max_bytes) -> Result<u64>`、`used_bytes`。
* `query(&Connection, &LogQuery) -> Result<LogPage>`、`previous_run(&Connection, current_run_id) -> Result<Option<PreviousRun>>`、`all_runs_json`。
* 时间与级别辅助：`now_micros`、`time_to_micros`、`micros_to_time`、`level_to_int`、`level_from_int`。
* 常量 `SCHEMA_VERSION = 1`、`PURGE_BATCH = 5000`、`HEARTBEAT_STALE_MICROS = 120_000_000`。

**步骤**：

1. 打开 `src/database.rs`。
2. 整体替换为下面内容。
3. 运行 `cargo test -p logging database::tests`。

`src/database.rs`（整个文件）：

```rust
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, params, params_from_iter};
use serde_json::json;

use crate::contracts::{LogError, LogPage, LogQuery, LogRecord, PreviousRun, SpanInfo};
use tracing::Level;

pub(crate) const SCHEMA_VERSION: i64 = 1;
pub(crate) const PURGE_BATCH: i64 = 5000;
pub(crate) const HEARTBEAT_STALE_MICROS: i64 = 120_000_000;
const MAX_QUERY_LIMIT: u32 = 1000;

const SCHEMA: &str = "
CREATE TABLE runs (
    run_id TEXT PRIMARY KEY,
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    exit_kind TEXT,
    heartbeat INTEGER NOT NULL,
    version TEXT NOT NULL,
    os TEXT NOT NULL,
    arch TEXT NOT NULL,
    gpu_backend TEXT
);
CREATE TABLE logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts INTEGER NOT NULL,
    level INTEGER NOT NULL,
    target TEXT NOT NULL,
    message TEXT NOT NULL,
    fields TEXT NOT NULL,
    spans TEXT NOT NULL,
    run_id TEXT NOT NULL REFERENCES runs(run_id),
    task_id TEXT,
    session_id TEXT,
    project_id TEXT,
    thread TEXT,
    file TEXT,
    line INTEGER
);
CREATE INDEX logs_ts ON logs(ts);
CREATE INDEX logs_level_ts ON logs(level, ts);
CREATE INDEX logs_target_ts ON logs(target, ts);
CREATE INDEX logs_task ON logs(task_id) WHERE task_id IS NOT NULL;
CREATE INDEX logs_session ON logs(session_id) WHERE session_id IS NOT NULL;
CREATE INDEX logs_run ON logs(run_id);
";

#[derive(Debug, Clone)]
pub(crate) struct RawRecord {
    pub time_micros: i64,
    pub level: i64,
    pub target: String,
    pub message: String,
    pub fields: Vec<(String, String)>,
    pub spans: Vec<SpanInfo>,
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub project_id: Option<String>,
    pub thread: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
}

impl RawRecord {
    pub(crate) fn to_log_record(&self, run_id: &str) -> LogRecord {
        LogRecord {
            id: 0,
            time: micros_to_time(self.time_micros),
            level: level_from_int(self.level),
            target: self.target.clone(),
            message: self.message.clone(),
            fields: self.fields.clone(),
            spans: self.spans.clone(),
            run_id: run_id.to_owned(),
            task_id: self.task_id.clone(),
            session_id: self.session_id.clone(),
        }
    }
}

impl LogRecord {
    pub(crate) fn to_json(&self) -> serde_json::Value {
        json!({
            "id": self.id,
            "time_micros": time_to_micros(self.time),
            "level": self.level.as_str(),
            "target": self.target,
            "message": self.message,
            "fields": self.fields,
            "spans": self.spans,
            "run_id": self.run_id,
            "task_id": self.task_id,
            "session_id": self.session_id,
        })
    }
}

pub(crate) fn now_micros() -> i64 {
    time_to_micros(SystemTime::now())
}

pub(crate) fn time_to_micros(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_micros() as i64)
        .unwrap_or(0)
}

pub(crate) fn micros_to_time(micros: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_micros(micros.max(0) as u64)
}

pub(crate) fn level_to_int(level: Level) -> i64 {
    if level == Level::ERROR {
        1
    } else if level == Level::WARN {
        2
    } else if level == Level::INFO {
        3
    } else if level == Level::DEBUG {
        4
    } else {
        5
    }
}

pub(crate) fn level_from_int(value: i64) -> Level {
    match value {
        1 => Level::ERROR,
        2 => Level::WARN,
        3 => Level::INFO,
        4 => Level::DEBUG,
        _ => Level::TRACE,
    }
}

pub(crate) fn database_error(error: rusqlite::Error) -> LogError {
    match &error {
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(
                failure.code,
                ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt
            ) =>
        {
            LogError::Corrupt(error.to_string())
        }
        _ => LogError::Database(error.to_string()),
    }
}

pub(crate) fn open(path: &Path) -> Result<Connection, LogError> {
    let connection = Connection::open(path).map_err(database_error)?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(database_error)?;
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(database_error)?;
    if version > SCHEMA_VERSION {
        return Err(LogError::Database(format!(
            "schema version {version} is newer than supported version {SCHEMA_VERSION}"
        )));
    }
    if version == 0 {
        connection
            .pragma_update(None, "auto_vacuum", "INCREMENTAL")
            .map_err(database_error)?;
    }
    connection
        .pragma_update(None, "journal_mode", "WAL")
        .map_err(database_error)?;
    connection
        .pragma_update(None, "synchronous", "NORMAL")
        .map_err(database_error)?;
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(database_error)?;
    if version == 0 {
        let transaction = connection.unchecked_transaction().map_err(database_error)?;
        transaction.execute_batch(SCHEMA).map_err(database_error)?;
        transaction
            .pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(database_error)?;
        transaction.commit().map_err(database_error)?;
    }
    Ok(connection)
}

pub(crate) fn open_with_recovery(path: &Path) -> Result<Connection, LogError> {
    match open(path) {
        Err(LogError::Corrupt(_)) => {
            quarantine(path)?;
            open(path)
        }
        other => other,
    }
}

fn quarantine(path: &Path) -> Result<(), LogError> {
    let stamp = now_micros() / 1_000_000;
    for suffix in ["", "-wal", "-shm"] {
        let mut source = path.as_os_str().to_owned();
        source.push(suffix);
        let source = std::path::PathBuf::from(source);
        if !source.exists() {
            continue;
        }
        let mut target = path.as_os_str().to_owned();
        target.push(format!(".corrupt-{stamp}{suffix}"));
        std::fs::rename(&source, std::path::PathBuf::from(target))
            .map_err(|error| LogError::Directory(error.to_string()))?;
    }
    Ok(())
}

pub(crate) fn open_reader(path: &Path) -> Result<Connection, LogError> {
    let connection = Connection::open(path).map_err(database_error)?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(database_error)?;
    Ok(connection)
}

pub(crate) fn insert_run(
    connection: &Connection,
    run_id: &str,
    version: &str,
) -> Result<(), LogError> {
    let now = now_micros();
    connection
        .execute(
            "INSERT INTO runs (run_id, started_at, heartbeat, version, os, arch)
             VALUES (?1, ?2, ?2, ?3, ?4, ?5)",
            params![
                run_id,
                now,
                version,
                std::env::consts::OS,
                std::env::consts::ARCH
            ],
        )
        .map_err(database_error)?;
    Ok(())
}

pub(crate) fn heartbeat(connection: &Connection, run_id: &str) -> Result<(), LogError> {
    connection
        .execute(
            "UPDATE runs SET heartbeat = ?2 WHERE run_id = ?1",
            params![run_id, now_micros()],
        )
        .map_err(database_error)?;
    Ok(())
}

pub(crate) fn finish_run(
    connection: &Connection,
    run_id: &str,
    exit_kind: &str,
) -> Result<(), LogError> {
    connection
        .execute(
            "UPDATE runs SET ended_at = ?2, exit_kind = ?3, heartbeat = ?2 WHERE run_id = ?1",
            params![run_id, now_micros(), exit_kind],
        )
        .map_err(database_error)?;
    Ok(())
}

pub(crate) fn mark_exit_kind(
    connection: &Connection,
    run_id: &str,
    exit_kind: &str,
) -> Result<(), LogError> {
    connection
        .execute(
            "UPDATE runs SET exit_kind = ?2 WHERE run_id = ?1",
            params![run_id, exit_kind],
        )
        .map_err(database_error)?;
    Ok(())
}

fn pairs_to_json(pairs: &[(String, String)]) -> String {
    serde_json::to_string(pairs).unwrap_or_else(|_| "[]".to_owned())
}

fn spans_to_json(spans: &[SpanInfo]) -> String {
    serde_json::to_string(spans).unwrap_or_else(|_| "[]".to_owned())
}

pub(crate) fn insert_batch(
    connection: &mut Connection,
    run_id: &str,
    records: &[RawRecord],
) -> Result<(), LogError> {
    let transaction = connection.transaction().map_err(database_error)?;
    {
        let mut statement = transaction
            .prepare(
                "INSERT INTO logs (ts, level, target, message, fields, spans, run_id,
                                   task_id, session_id, project_id, thread, file, line)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            )
            .map_err(database_error)?;
        for record in records {
            statement
                .execute(params![
                    record.time_micros,
                    record.level,
                    record.target,
                    record.message,
                    pairs_to_json(&record.fields),
                    spans_to_json(&record.spans),
                    run_id,
                    record.task_id,
                    record.session_id,
                    record.project_id,
                    record.thread,
                    record.file,
                    record.line,
                ])
                .map_err(database_error)?;
        }
    }
    transaction.commit().map_err(database_error)
}

pub(crate) fn purge_before(
    connection: &Connection,
    cutoff_micros: i64,
    current_run_id: &str,
) -> Result<u64, LogError> {
    let mut removed = 0u64;
    loop {
        let count = connection
            .execute(
                "DELETE FROM logs WHERE id IN
                 (SELECT id FROM logs WHERE ts < ?1 ORDER BY id LIMIT ?2)",
                params![cutoff_micros, PURGE_BATCH],
            )
            .map_err(database_error)?;
        removed += count as u64;
        if (count as i64) < PURGE_BATCH {
            break;
        }
    }
    connection
        .execute(
            "DELETE FROM runs WHERE run_id != ?1 AND started_at < ?2
             AND NOT EXISTS (SELECT 1 FROM logs WHERE logs.run_id = runs.run_id)",
            params![current_run_id, cutoff_micros],
        )
        .map_err(database_error)?;
    connection
        .execute_batch("PRAGMA incremental_vacuum;")
        .map_err(database_error)?;
    Ok(removed)
}

pub(crate) fn used_bytes(connection: &Connection) -> Result<u64, LogError> {
    let page_count: i64 = connection
        .pragma_query_value(None, "page_count", |row| row.get(0))
        .map_err(database_error)?;
    let freelist: i64 = connection
        .pragma_query_value(None, "freelist_count", |row| row.get(0))
        .map_err(database_error)?;
    let page_size: i64 = connection
        .pragma_query_value(None, "page_size", |row| row.get(0))
        .map_err(database_error)?;
    Ok(((page_count - freelist).max(0) * page_size) as u64)
}

pub(crate) fn enforce_size_cap(connection: &Connection, max_bytes: u64) -> Result<u64, LogError> {
    let used = used_bytes(connection)?;
    if used <= max_bytes {
        return Ok(0);
    }
    let target = max_bytes / 5 * 4;
    let total: i64 = connection
        .query_row("SELECT COUNT(*) FROM logs", [], |row| row.get(0))
        .map_err(database_error)?;
    let ratio = (used - target) as f64 / used as f64;
    let mut remaining = ((total as f64 * ratio).ceil() as i64).clamp(0, total);
    let mut removed = 0u64;
    while remaining > 0 {
        let batch = remaining.min(PURGE_BATCH);
        let count = connection
            .execute(
                "DELETE FROM logs WHERE id IN (SELECT id FROM logs ORDER BY id LIMIT ?1)",
                params![batch],
            )
            .map_err(database_error)?;
        if count == 0 {
            break;
        }
        removed += count as u64;
        remaining -= count as i64;
    }
    connection
        .execute_batch("PRAGMA incremental_vacuum;")
        .map_err(database_error)?;
    Ok(removed)
}

fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn parse_pairs(text: &str) -> Vec<(String, String)> {
    serde_json::from_str(text).unwrap_or_default()
}

fn parse_spans(text: &str) -> Vec<SpanInfo> {
    serde_json::from_str(text).unwrap_or_default()
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<LogRecord> {
    let fields: String = row.get("fields")?;
    let spans: String = row.get("spans")?;
    Ok(LogRecord {
        id: row.get("id")?,
        time: micros_to_time(row.get("ts")?),
        level: level_from_int(row.get("level")?),
        target: row.get("target")?,
        message: row.get("message")?,
        fields: parse_pairs(&fields),
        spans: parse_spans(&spans),
        run_id: row.get("run_id")?,
        task_id: row.get("task_id")?,
        session_id: row.get("session_id")?,
    })
}

pub(crate) fn query(connection: &Connection, query: &LogQuery) -> Result<LogPage, LogError> {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();
    let bind = |values: &mut Vec<Value>, value: Value| -> usize {
        values.push(value);
        values.len()
    };
    if let Some(from) = query.from {
        let index = bind(&mut values, Value::Integer(time_to_micros(from)));
        clauses.push(format!("ts >= ?{index}"));
    }
    if let Some(to) = query.to {
        let index = bind(&mut values, Value::Integer(time_to_micros(to)));
        clauses.push(format!("ts <= ?{index}"));
    }
    let index = bind(&mut values, Value::Integer(level_to_int(query.min_level)));
    clauses.push(format!("level <= ?{index}"));
    if !query.targets.is_empty() {
        let mut placeholders = Vec::new();
        for target in &query.targets {
            let index = bind(&mut values, Value::Text(target.clone()));
            placeholders.push(format!("?{index}"));
        }
        clauses.push(format!("target IN ({})", placeholders.join(", ")));
    }
    for (column, value) in [
        ("task_id", &query.task_id),
        ("session_id", &query.session_id),
        ("run_id", &query.run_id),
    ] {
        if let Some(value) = value {
            let index = bind(&mut values, Value::Text(value.clone()));
            clauses.push(format!("{column} = ?{index}"));
        }
    }
    if let Some(text) = &query.text {
        let index = bind(&mut values, Value::Text(format!("%{}%", escape_like(text))));
        clauses.push(format!(
            "(message LIKE ?{index} ESCAPE '\\' OR fields LIKE ?{index} ESCAPE '\\')"
        ));
    }
    if let Some(cursor) = query.cursor {
        let index = bind(&mut values, Value::Integer(cursor));
        let operator = if query.newest_first { "<" } else { ">" };
        clauses.push(format!("id {operator} ?{index}"));
    }
    let limit = query.limit.clamp(1, MAX_QUERY_LIMIT);
    let order = if query.newest_first { "DESC" } else { "ASC" };
    let sql = format!(
        "SELECT * FROM logs WHERE {} ORDER BY id {order} LIMIT {}",
        clauses.join(" AND "),
        limit + 1
    );
    let mut statement = connection.prepare(&sql).map_err(database_error)?;
    let rows = statement
        .query_map(params_from_iter(values.iter()), row_to_record)
        .map_err(database_error)?;
    let mut records = Vec::new();
    for row in rows {
        records.push(row.map_err(database_error)?);
    }
    let next_cursor = if records.len() > limit as usize {
        records.truncate(limit as usize);
        records.last().map(|record| record.id)
    } else {
        None
    };
    Ok(LogPage {
        records,
        next_cursor,
    })
}

pub(crate) fn previous_run(
    connection: &Connection,
    current_run_id: &str,
) -> Result<Option<PreviousRun>, LogError> {
    let row = connection
        .query_row(
            "SELECT run_id, started_at, ended_at, exit_kind, heartbeat FROM runs
             WHERE run_id != ?1 ORDER BY started_at DESC LIMIT 1",
            params![current_run_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            },
        )
        .map(Some)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err(other),
        })
        .map_err(database_error)?;
    let Some((run_id, started, ended, exit_kind, heartbeat)) = row else {
        return Ok(None);
    };
    let stale = now_micros() - heartbeat > HEARTBEAT_STALE_MICROS;
    let abnormal = match exit_kind.as_deref() {
        Some("panic") | Some("crashed") => true,
        Some(_) => false,
        None => ended.is_none() && stale,
    };
    let exit_kind = if abnormal && exit_kind.is_none() {
        mark_exit_kind(connection, &run_id, "crashed")?;
        Some("crashed".to_owned())
    } else {
        exit_kind
    };
    Ok(Some(PreviousRun {
        run_id,
        started_at: micros_to_time(started),
        ended_at: ended.map(micros_to_time),
        exit_kind,
        abnormal,
        crash_report: None,
    }))
}

pub(crate) fn all_runs_json(
    connection: &Connection,
    since_micros: Option<i64>,
) -> Result<serde_json::Value, LogError> {
    let mut statement = connection
        .prepare(
            "SELECT run_id, started_at, ended_at, exit_kind, version, os, arch, gpu_backend
             FROM runs WHERE started_at >= ?1 ORDER BY started_at",
        )
        .map_err(database_error)?;
    let rows = statement
        .query_map(params![since_micros.unwrap_or(0)], |row| {
            Ok(json!({
                "run_id": row.get::<_, String>(0)?,
                "started_at": row.get::<_, i64>(1)?,
                "ended_at": row.get::<_, Option<i64>>(2)?,
                "exit_kind": row.get::<_, Option<String>>(3)?,
                "version": row.get::<_, String>(4)?,
                "os": row.get::<_, String>(5)?,
                "arch": row.get::<_, String>(6)?,
                "gpu_backend": row.get::<_, Option<String>>(7)?,
            }))
        })
        .map_err(database_error)?;
    let mut runs = Vec::new();
    for row in rows {
        runs.push(row.map_err(database_error)?);
    }
    Ok(serde_json::Value::Array(runs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(time_micros: i64, level: i64, target: &str, message: &str) -> RawRecord {
        RawRecord {
            time_micros,
            level,
            target: target.to_owned(),
            message: message.to_owned(),
            fields: vec![("key".to_owned(), "value".to_owned())],
            spans: vec![SpanInfo {
                name: "outer".to_owned(),
                fields: vec![("task_id".to_owned(), "t1".to_owned())],
            }],
            task_id: None,
            session_id: None,
            project_id: None,
            thread: Some("main".to_owned()),
            file: Some("a.rs".to_owned()),
            line: Some(7),
        }
    }

    fn database(directory: &Path) -> Connection {
        let connection = open(&directory.join("logs.db")).unwrap();
        insert_run(&connection, "run-a", "0.0.0").unwrap();
        connection
    }

    #[test]
    fn open_creates_schema_and_pragmas() {
        let directory = tempfile::tempdir().unwrap();
        let connection = database(directory.path());
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        let mode: String = connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        let vacuum: i64 = connection
            .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(mode, "wal");
        assert_eq!(vacuum, 2);
    }

    #[test]
    fn reopening_keeps_data() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("logs.db");
        {
            let mut connection = open(&path).unwrap();
            insert_run(&connection, "run-a", "0.0.0").unwrap();
            insert_batch(&mut connection, "run-a", &[record(1, 3, "t", "first")]).unwrap();
        }
        let connection = open(&path).unwrap();
        let page = query(&connection, &LogQuery::new()).unwrap();
        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].message, "first");
    }

    #[test]
    fn newer_schema_is_rejected_without_touching_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("logs.db");
        {
            let connection = Connection::open(&path).unwrap();
            connection
                .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
                .unwrap();
        }
        let error = open(&path).unwrap_err();
        assert!(matches!(error, LogError::Database(_)), "{error:?}");
        assert!(path.exists());
    }

    #[test]
    fn corrupt_file_is_renamed_and_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("logs.db");
        std::fs::write(&path, vec![b'x'; 4096]).unwrap();
        let connection = open_with_recovery(&path).unwrap();
        insert_run(&connection, "run-a", "0.0.0").unwrap();
        let quarantined: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".corrupt-"))
            .collect();
        assert_eq!(quarantined.len(), 1);
    }

    #[test]
    fn insert_and_query_round_trip() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = database(directory.path());
        insert_batch(
            &mut connection,
            "run-a",
            &[
                record(10, 2, "agent", "hello"),
                record(20, 3, "media", "world"),
            ],
        )
        .unwrap();
        let page = query(&connection, &LogQuery::new()).unwrap();
        assert_eq!(page.records.len(), 2);
        assert_eq!(page.records[0].message, "world");
        assert_eq!(
            page.records[1].fields,
            vec![("key".to_owned(), "value".to_owned())]
        );
        assert_eq!(page.records[1].spans[0].name, "outer");
        assert_eq!(page.records[1].level, Level::WARN);
        assert_eq!(page.records[1].run_id, "run-a");
    }

    #[test]
    fn query_filters_combine() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = database(directory.path());
        let mut with_task = record(30, 3, "agent", "task done");
        with_task.task_id = Some("t9".to_owned());
        insert_batch(
            &mut connection,
            "run-a",
            &[
                record(10, 1, "agent", "boom"),
                record(20, 4, "media", "detail"),
                with_task,
            ],
        )
        .unwrap();
        let mut by_level = LogQuery::new();
        by_level.min_level = Level::INFO;
        assert_eq!(query(&connection, &by_level).unwrap().records.len(), 2);
        let mut by_target = LogQuery::new();
        by_target.targets = vec!["media".to_owned()];
        assert_eq!(query(&connection, &by_target).unwrap().records.len(), 1);
        let mut by_task = LogQuery::new();
        by_task.task_id = Some("t9".to_owned());
        assert_eq!(
            query(&connection, &by_task).unwrap().records[0].message,
            "task done"
        );
        let mut by_text = LogQuery::new();
        by_text.text = Some("boo".to_owned());
        assert_eq!(query(&connection, &by_text).unwrap().records.len(), 1);
        let mut by_time = LogQuery::new();
        by_time.from = Some(micros_to_time(15));
        by_time.to = Some(micros_to_time(25));
        assert_eq!(query(&connection, &by_time).unwrap().records.len(), 1);
    }

    #[test]
    fn like_wildcards_in_text_are_escaped() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = database(directory.path());
        insert_batch(
            &mut connection,
            "run-a",
            &[record(1, 3, "t", "100% done"), record(2, 3, "t", "plain")],
        )
        .unwrap();
        let mut query_text = LogQuery::new();
        query_text.text = Some("%".to_owned());
        let page = query(&connection, &query_text).unwrap();
        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].message, "100% done");
    }

    #[test]
    fn pagination_walks_all_records_once() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = database(directory.path());
        let batch: Vec<_> = (0..25)
            .map(|n| record(n, 3, "t", &format!("m{n}")))
            .collect();
        insert_batch(&mut connection, "run-a", &batch).unwrap();
        let mut seen = Vec::new();
        let mut request = LogQuery::new();
        request.limit = 10;
        request.newest_first = false;
        loop {
            let page = query(&connection, &request).unwrap();
            seen.extend(page.records.iter().map(|record| record.message.clone()));
            match page.next_cursor {
                Some(cursor) => request.cursor = Some(cursor),
                None => break,
            }
        }
        let expected: Vec<_> = (0..25).map(|n| format!("m{n}")).collect();
        assert_eq!(seen, expected);
    }

    #[test]
    fn purge_removes_only_old_rows_and_orphan_runs() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = database(directory.path());
        insert_batch(
            &mut connection,
            "run-a",
            &[record(100, 3, "t", "old"), record(10_000, 3, "t", "new")],
        )
        .unwrap();
        let removed = purge_before(&connection, 5_000, "run-a").unwrap();
        assert_eq!(removed, 1);
        let page = query(&connection, &LogQuery::new()).unwrap();
        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].message, "new");
        let runs: i64 = connection
            .query_row("SELECT COUNT(*) FROM runs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(runs, 1);
    }

    #[test]
    fn purge_runs_in_batches() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = database(directory.path());
        let batch: Vec<_> = (0..(PURGE_BATCH as usize * 2 + 10))
            .map(|n| record(n as i64, 3, "t", "old"))
            .collect();
        insert_batch(&mut connection, "run-a", &batch).unwrap();
        let removed = purge_before(&connection, i64::MAX, "run-a").unwrap();
        assert_eq!(removed as usize, batch.len());
    }

    #[test]
    fn size_cap_deletes_oldest_first() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = database(directory.path());
        let big = "x".repeat(2000);
        let batch: Vec<_> = (0..500)
            .map(|n| record(n, 3, "t", &format!("{n}{big}")))
            .collect();
        insert_batch(&mut connection, "run-a", &batch).unwrap();
        let before = used_bytes(&connection).unwrap();
        let removed = enforce_size_cap(&connection, before / 2).unwrap();
        assert!(removed > 0);
        assert!(used_bytes(&connection).unwrap() < before);
        let mut ascending = LogQuery::new();
        ascending.newest_first = false;
        ascending.limit = 1;
        let first = query(&connection, &ascending).unwrap().records.remove(0);
        assert!(first.message.starts_with(|c: char| c.is_ascii_digit()));
        assert_ne!(first.message.trim_end_matches('x'), "0");
    }

    #[test]
    fn size_cap_does_nothing_under_the_limit() {
        let directory = tempfile::tempdir().unwrap();
        let mut connection = database(directory.path());
        insert_batch(&mut connection, "run-a", &[record(1, 3, "t", "x")]).unwrap();
        assert_eq!(enforce_size_cap(&connection, u64::MAX).unwrap(), 0);
    }

    #[test]
    fn previous_run_detects_unfinished_stale_run() {
        let directory = tempfile::tempdir().unwrap();
        let connection = database(directory.path());
        connection
            .execute(
                "UPDATE runs SET heartbeat = heartbeat - ?1 WHERE run_id = 'run-a'",
                params![HEARTBEAT_STALE_MICROS * 2],
            )
            .unwrap();
        let previous = previous_run(&connection, "run-b").unwrap().unwrap();
        assert!(previous.abnormal);
        assert_eq!(previous.exit_kind.as_deref(), Some("crashed"));
    }

    #[test]
    fn previous_run_ignores_a_fresh_unfinished_run() {
        let directory = tempfile::tempdir().unwrap();
        let connection = database(directory.path());
        let previous = previous_run(&connection, "run-b").unwrap().unwrap();
        assert!(!previous.abnormal);
    }

    #[test]
    fn previous_run_reports_panic_and_clean_exit() {
        let directory = tempfile::tempdir().unwrap();
        let connection = database(directory.path());
        finish_run(&connection, "run-a", "panic").unwrap();
        assert!(
            previous_run(&connection, "run-b")
                .unwrap()
                .unwrap()
                .abnormal
        );
        finish_run(&connection, "run-a", "clean").unwrap();
        assert!(
            !previous_run(&connection, "run-b")
                .unwrap()
                .unwrap()
                .abnormal
        );
    }
}
```

**注意事项**：

* 只用 `connection.prepare`，不要用 `prepare_cached`（需要 rusqlite 的 `cache` feature，没开）。
* `auto_vacuum=INCREMENTAL` 必须在建表之前、`user_version == 0` 时设置，对已有库设置无效；测试断言它等于 2。
* 库的 `user_version` 高于支持版本时拒绝打开，且不能改动文件（用户可能降级了程序）。
* `LIKE` 查询必须转义 `%`、`_`、`\`，SQL 里带 `ESCAPE '\'`；不要把用户文本拼进 SQL，一律用参数绑定。
* 分页用 `id` 游标，多取一行来判断是否还有下一页。
* 判定上次运行异常：`exit_kind` 为 `panic` 或 `crashed`，或没有 `ended_at` 且心跳超过 120 秒；后一种会把它标成 `crashed`。
* 清理按批删除（每批 5000），避免长时间持写锁；容量上限删最旧的行直到约 80%。
* `journal_mode=WAL` 与 `synchronous=NORMAL` 是性能与安全的折中，不要改成 FULL。

**日志与 i18n**：无日志：库层只返回 `LogError`，由调用方设置状态；无 i18n：`LogError::Directory`、`Database`、`Corrupt` 的文案键见第 5 节，由 `ui` 映射。

**测试**：

15 个测试：建库与 PRAGMA、重开保留数据、新版本被拒绝且文件不动、损坏文件被改名后重建、写入与查询往返、多条件过滤、`LIKE` 通配符转义、分页不重不漏、清理旧行与孤立运行、分批清理、容量上限删最旧、未超限不动、上次运行异常判定（陈旧、新鲜、panic 与正常退出）。

**完成标志**：

`cargo test -p logging database::tests` 通过 15 个。


---

## T5：降级文件：fallback.rs（批 1）

**目的**：数据库打不开或写失败时，日志也不能丢：落到一个按 JSON 行追加的文件，超过上限就轮转，防止磁盘被写满。

**前置**：T1。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/fallback.rs` | 整体替换 | `FallbackFile` |

**接口**：

* `pub(crate) struct FallbackFile`：`new(path: PathBuf, max_bytes: u64)`、`append(&self, line: &str) -> std::io::Result<()>`。

**步骤**：

1. 打开 `src/fallback.rs`。
2. 整体替换为下面内容。
3. 运行 `cargo test -p logging fallback::`。

`src/fallback.rs`（整个文件）：

```rust
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

pub(crate) struct FallbackFile {
    path: PathBuf,
    max_bytes: u64,
}

impl FallbackFile {
    pub(crate) fn new(path: PathBuf, max_bytes: u64) -> Self {
        Self { path, max_bytes }
    }

    pub(crate) fn append(&self, line: &str) -> std::io::Result<()> {
        let length = std::fs::metadata(&self.path)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        if length >= self.max_bytes {
            let mut rotated = self.path.as_os_str().to_owned();
            rotated.push(".1");
            std::fs::rename(&self.path, PathBuf::from(rotated))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(file, "{line}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_lines() {
        let directory = tempfile::tempdir().unwrap();
        let file = FallbackFile::new(directory.path().join("fallback.log"), 1024);
        file.append("one").unwrap();
        file.append("two").unwrap();
        let text = std::fs::read_to_string(directory.path().join("fallback.log")).unwrap();
        assert_eq!(text, "one\ntwo\n");
    }

    #[test]
    fn rotates_when_the_limit_is_reached() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("fallback.log");
        let file = FallbackFile::new(path.clone(), 10);
        file.append("0123456789ab").unwrap();
        file.append("next").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "next\n");
        assert!(directory.path().join("fallback.log.1").exists());
    }
}
```

**注意事项**：

* 轮转是把当前文件改名为 `<path>.1`（覆盖旧的 `.1`），只保留两份。
* 每次追加都重新打开文件，不持有句柄，降级路径要最简单。

**日志与 i18n**：无日志：降级文件本身就是日志的最后去处；无 i18n。

**测试**：

2 个测试：追加换行分隔；达到上限后轮转。

**完成标志**：

`cargo test -p logging fallback::` 通过 2 个。


---

## T6：写线程与队列：writer.rs（批 2）

**目的**：保证写日志永远不阻塞调用线程：调用方只入队，一个后台线程成批落盘并做保留期、容量、心跳维护；写库失败自动降级，退出时可靠收尾。

**前置**：T3（`live::lock`）、T4（`database::*`）、T5（`FallbackFile`）。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/writer.rs` | 整体替换 | `Shared` 队列状态、`Sink`、`WriterSettings`、写线程主循环 |

**接口**：

* `pub(crate) struct Shared`：`new(retention_days)`、`push(RawRecord)`、`flush(Duration) -> bool`、`request_stop()`、`wait_stopped(Duration) -> bool`、`request_maintenance()`、`dropped_total()`、`degraded()`、`last_error()`、`mark_degraded(String)`；公开字段 `panicked: AtomicBool`、`retention_days: AtomicU32`。
* `pub(crate) enum Sink { Database(Connection), Fallback(FallbackFile) }`。
* `pub(crate) struct WriterSettings { run_id, max_database_bytes, fallback_path, fallback_max_bytes }`。
* `pub(crate) fn run(Arc<Shared>, Sink, WriterSettings)`：线程主循环。
* `pub(crate) fn run_retention(...)`。常量 `URGENT_CAPACITY = 2048`、`NORMAL_CAPACITY = 8192`。

**步骤**：

1. 打开 `src/writer.rs`。
2. 整体替换为下面内容。
3. 运行 `cargo test -p logging writer::`。

`src/writer.rs`（整个文件）：

```rust
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::database::{self, RawRecord, now_micros};
use crate::fallback::FallbackFile;
use crate::live::lock;

pub(crate) const URGENT_CAPACITY: usize = 2048;
pub(crate) const NORMAL_CAPACITY: usize = 8192;
const IDLE_WAIT: Duration = Duration::from_millis(200);
const BATCH_DELAY: Duration = Duration::from_millis(50);
const CHUNK_SIZE: usize = 500;
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const RETENTION_INTERVAL: Duration = Duration::from_secs(3600);
const SIZE_CHECK_INTERVAL: Duration = Duration::from_secs(60);
const MAX_URGENT_LEVEL: i64 = 2;

struct QueueState {
    urgent: VecDeque<RawRecord>,
    normal: VecDeque<RawRecord>,
    stop: bool,
    flush_target: u64,
    flush_done: u64,
    stopped: bool,
}

pub(crate) struct Shared {
    state: Mutex<QueueState>,
    wake: Condvar,
    done: Condvar,
    dropped_pending: AtomicU64,
    dropped_total: AtomicU64,
    pub(crate) panicked: AtomicBool,
    pub(crate) retention_days: AtomicU32,
    maintenance_requested: AtomicBool,
    degraded: Mutex<Option<String>>,
    last_error: Mutex<Option<String>>,
}

impl Shared {
    pub(crate) fn new(retention_days: u32) -> Self {
        Self {
            state: Mutex::new(QueueState {
                urgent: VecDeque::new(),
                normal: VecDeque::new(),
                stop: false,
                flush_target: 0,
                flush_done: 0,
                stopped: false,
            }),
            wake: Condvar::new(),
            done: Condvar::new(),
            dropped_pending: AtomicU64::new(0),
            dropped_total: AtomicU64::new(0),
            panicked: AtomicBool::new(false),
            retention_days: AtomicU32::new(retention_days),
            maintenance_requested: AtomicBool::new(false),
            degraded: Mutex::new(None),
            last_error: Mutex::new(None),
        }
    }

    pub(crate) fn push(&self, record: RawRecord) {
        let mut state = lock(&self.state);
        if record.level <= MAX_URGENT_LEVEL {
            if state.urgent.len() >= URGENT_CAPACITY {
                state.urgent.pop_front();
                self.count_dropped();
            }
            state.urgent.push_back(record);
        } else if state.normal.len() >= NORMAL_CAPACITY {
            self.count_dropped();
            return;
        } else {
            state.normal.push_back(record);
        }
        drop(state);
        self.wake.notify_one();
    }

    fn count_dropped(&self) {
        self.dropped_pending.fetch_add(1, Ordering::Relaxed);
        self.dropped_total.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn dropped_total(&self) -> u64 {
        self.dropped_total.load(Ordering::Relaxed)
    }

    pub(crate) fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = lock(&self.state);
        state.flush_target += 1;
        let target = state.flush_target;
        self.wake.notify_all();
        while state.flush_done < target {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            state = self
                .done
                .wait_timeout(state, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        true
    }

    pub(crate) fn wait_stopped(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = lock(&self.state);
        while !state.stopped {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            state = self
                .done
                .wait_timeout(state, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        true
    }

    fn mark_stopped(&self) {
        lock(&self.state).stopped = true;
        self.done.notify_all();
    }

    pub(crate) fn request_stop(&self) {
        lock(&self.state).stop = true;
        self.wake.notify_all();
    }

    pub(crate) fn request_maintenance(&self) {
        self.maintenance_requested.store(true, Ordering::SeqCst);
        self.wake.notify_all();
    }

    pub(crate) fn degraded(&self) -> Option<String> {
        lock(&self.degraded).clone()
    }

    pub(crate) fn last_error(&self) -> Option<String> {
        lock(&self.last_error).clone()
    }

    fn set_degraded(&self, reason: String) {
        *lock(&self.degraded) = Some(reason);
    }

    fn set_last_error(&self, error: String) {
        *lock(&self.last_error) = Some(error);
    }

    pub(crate) fn mark_degraded(&self, reason: String) {
        self.set_degraded(reason);
    }

    fn take(&self) -> (Vec<RawRecord>, bool, u64) {
        let mut state = lock(&self.state);
        let idle = |state: &QueueState| {
            state.urgent.is_empty()
                && state.normal.is_empty()
                && !state.stop
                && state.flush_target == state.flush_done
                && !self.maintenance_requested.load(Ordering::SeqCst)
        };
        if idle(&state) {
            state = self
                .wake
                .wait_timeout(state, IDLE_WAIT)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        let urgent_request = state.stop || state.flush_target != state.flush_done;
        if !urgent_request && !(state.urgent.is_empty() && state.normal.is_empty()) {
            drop(state);
            std::thread::sleep(BATCH_DELAY);
            state = lock(&self.state);
        }
        let mut batch: Vec<RawRecord> = state.urgent.drain(..).collect();
        batch.extend(state.normal.drain(..));
        (batch, state.stop, state.flush_target)
    }

    fn finish_flush(&self, target: u64) {
        let mut state = lock(&self.state);
        state.flush_done = state.flush_done.max(target);
        drop(state);
        self.done.notify_all();
    }
}

pub(crate) enum Sink {
    Database(Connection),
    Fallback(FallbackFile),
}

pub(crate) struct WriterSettings {
    pub run_id: String,
    pub max_database_bytes: u64,
    pub fallback_path: PathBuf,
    pub fallback_max_bytes: u64,
}

fn dropped_notice(count: u64) -> RawRecord {
    RawRecord {
        time_micros: now_micros(),
        level: 2,
        target: "logging".to_owned(),
        message: format!("dropped {count} log events because the queue was full"),
        fields: vec![("dropped".to_owned(), count.to_string())],
        spans: Vec::new(),
        task_id: None,
        session_id: None,
        project_id: None,
        thread: None,
        file: None,
        line: None,
    }
}

fn write_fallback(file: &FallbackFile, run_id: &str, records: &[RawRecord], shared: &Shared) {
    for record in records {
        let line = record.to_log_record(run_id).to_json().to_string();
        if let Err(error) = file.append(&line) {
            shared.set_last_error(format!("fallback write failed: {error}"));
            return;
        }
    }
}

fn write_records(
    sink: &mut Sink,
    settings: &WriterSettings,
    shared: &Shared,
    records: &[RawRecord],
) {
    if records.is_empty() {
        return;
    }
    for chunk in records.chunks(CHUNK_SIZE) {
        let failure = match sink {
            Sink::Database(connection) => {
                database::insert_batch(connection, &settings.run_id, chunk).err()
            }
            Sink::Fallback(file) => {
                write_fallback(file, &settings.run_id, chunk, shared);
                None
            }
        };
        if let Some(error) = failure {
            let file =
                FallbackFile::new(settings.fallback_path.clone(), settings.fallback_max_bytes);
            shared.set_degraded(format!("database write failed: {error}"));
            write_fallback(&file, &settings.run_id, chunk, shared);
            *sink = Sink::Fallback(file);
        }
    }
}

pub(crate) fn run_retention(
    connection: &Connection,
    run_id: &str,
    retention_days: u32,
    max_database_bytes: u64,
) -> Result<(), crate::contracts::LogError> {
    let window = i64::from(retention_days) * 86_400 * 1_000_000;
    database::purge_before(connection, now_micros() - window, run_id)?;
    database::enforce_size_cap(connection, max_database_bytes)?;
    Ok(())
}

pub(crate) fn run(shared: Arc<Shared>, mut sink: Sink, settings: WriterSettings) {
    let mut last_retention: Option<Instant> = None;
    let mut last_size_check = Instant::now();
    let mut last_heartbeat = Instant::now();
    loop {
        let (mut records, stop, flush_target) = shared.take();
        let dropped = shared.dropped_pending.swap(0, Ordering::Relaxed);
        if dropped > 0 {
            records.push(dropped_notice(dropped));
        }
        records.sort_by_key(|record| record.time_micros);
        write_records(&mut sink, &settings, &shared, &records);
        if let Sink::Database(connection) = &sink {
            if shared.panicked.load(Ordering::SeqCst)
                && let Err(error) = database::mark_exit_kind(connection, &settings.run_id, "panic")
            {
                shared.set_last_error(error.to_string());
            }
            let requested = shared.maintenance_requested.swap(false, Ordering::SeqCst);
            let retention_due =
                last_retention.is_none_or(|moment| moment.elapsed() >= RETENTION_INTERVAL);
            let size_due = last_size_check.elapsed() >= SIZE_CHECK_INTERVAL;
            if requested || retention_due {
                last_retention = Some(Instant::now());
                last_size_check = Instant::now();
                let days = shared.retention_days.load(Ordering::SeqCst);
                if let Err(error) = run_retention(
                    connection,
                    &settings.run_id,
                    days,
                    settings.max_database_bytes,
                ) {
                    shared.set_last_error(error.to_string());
                }
            } else if size_due {
                last_size_check = Instant::now();
                if let Err(error) =
                    database::enforce_size_cap(connection, settings.max_database_bytes)
                {
                    shared.set_last_error(error.to_string());
                }
            }
            if last_heartbeat.elapsed() >= HEARTBEAT_INTERVAL {
                last_heartbeat = Instant::now();
                if let Err(error) = database::heartbeat(connection, &settings.run_id) {
                    shared.set_last_error(error.to_string());
                }
            }
        }
        shared.finish_flush(flush_target);
        if stop {
            if let Sink::Database(connection) = &sink {
                let exit_kind = if shared.panicked.load(Ordering::SeqCst) {
                    "panic"
                } else {
                    "clean"
                };
                if let Err(error) = database::finish_run(connection, &settings.run_id, exit_kind) {
                    shared.set_last_error(error.to_string());
                }
            }
            break;
        }
    }
    shared.mark_stopped();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(level: i64, message: &str) -> RawRecord {
        RawRecord {
            time_micros: now_micros(),
            level,
            target: "t".to_owned(),
            message: message.to_owned(),
            fields: Vec::new(),
            spans: Vec::new(),
            task_id: None,
            session_id: None,
            project_id: None,
            thread: None,
            file: None,
            line: None,
        }
    }

    #[test]
    fn wait_stopped_times_out_until_the_worker_finishes() {
        let shared = Shared::new(7);
        assert!(!shared.wait_stopped(Duration::from_millis(20)));
        shared.mark_stopped();
        assert!(shared.wait_stopped(Duration::from_millis(20)));
    }

    #[test]
    fn push_never_blocks_and_counts_drops_for_normal_levels() {
        let shared = Shared::new(7);
        for n in 0..(NORMAL_CAPACITY + 100) {
            shared.push(raw(4, &n.to_string()));
        }
        assert_eq!(shared.dropped_total(), 100);
    }

    #[test]
    fn urgent_records_are_not_displaced_by_a_flood() {
        let shared = Shared::new(7);
        for n in 0..(NORMAL_CAPACITY * 2) {
            shared.push(raw(5, &n.to_string()));
        }
        shared.push(raw(1, "important"));
        let (batch, _, _) = shared.take();
        assert!(batch.iter().any(|record| record.message == "important"));
    }

    #[test]
    fn urgent_queue_keeps_the_newest_when_full() {
        let shared = Shared::new(7);
        for n in 0..(URGENT_CAPACITY + 5) {
            shared.push(raw(1, &n.to_string()));
        }
        assert_eq!(shared.dropped_total(), 5);
        let (batch, _, _) = shared.take();
        assert_eq!(batch.len(), URGENT_CAPACITY);
        assert!(
            batch
                .iter()
                .any(|record| record.message == (URGENT_CAPACITY + 4).to_string())
        );
        assert!(!batch.iter().any(|record| record.message == "0"));
    }
}
```

**注意事项**：

* `push` 里只入队，不做任何 IO，不等待写线程。
* error 与 warn 走紧急队列，满了丢最旧的；其余走普通队列，满了丢新来的；两者都累加丢弃计数，下一批写一条 `logging` 目标的 `warn` 说明丢了多少。
* 写失败切换到降级文件并设置 `degraded`，不重试、不 panic。
* `flush` 用计数推进而不是轮询；写线程每轮结束才推进，调用方必须带超时。
* 退出时要把队列写完，再把运行标成 `clean`（已经 panic 则标 `panic`），最后调用 `mark_stopped`；调用方用 `wait_stopped` 最多等 3 秒，超时就放弃剩余内容并标记降级，不能无限 `join`。
* 锁的持有时间要短：不要在持锁时睡眠或做数据库操作（`take` 里睡眠前已经释放锁）。

**日志与 i18n**：不调用日志宏；丢弃与写失败通过 `warn` 记录（目标 `logging`）和 `LogStatus.degraded` / `last_error` 上报；`ui` 用 `log.status.degraded` 展示。

**测试**：

4 个测试：普通队列满时不阻塞并计数、洪水不会挤掉紧急记录、紧急队列满时保留最新、停止等待在写线程结束前超时返回。

**完成标志**：

`cargo test -p logging writer::` 通过 4 个；批 2 完成后 `cargo test -p logging` 共 32 个通过。


---

## T7：诊断导出：diagnostics.rs（批 2）

**目的**：让用户一键导出可以发给开发者的诊断包。内容必须再脱敏一遍，因为历史记录或崩溃报告里可能残留敏感信息。

**前置**：T2（`redact_*`）、T4（`database::query`、`all_runs_json`）。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/diagnostics.rs` | 整体替换 | 导出目录的写入 |

**接口**：

* `pub(crate) fn export(&Connection, log_directory: &Path, app_version: &str, &ExportRange, destination: &Path) -> Result<DiagnosticsReport, LogError>`：在 `destination` 下创建 `diagnostics-<秒>/`，写 `logs.jsonl`、`runs.json`、`system.json`，并复制脱敏后的 `crash-*.txt`。

**步骤**：

1. 打开 `src/diagnostics.rs`。
2. 整体替换为下面内容。
3. 运行 `cargo build -p logging`。

`src/diagnostics.rs`（整个文件）：

```rust
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::json;

use crate::contracts::{DiagnosticsReport, ExportRange, LogError, LogQuery, LogRecord};
use crate::database::{self, now_micros, time_to_micros};
use crate::redact::{redact_field, redact_text};

const EXPORT_PAGE: u32 = 1000;

fn export_error(error: impl std::fmt::Display) -> LogError {
    LogError::Export(error.to_string())
}

fn redacted(record: &LogRecord) -> LogRecord {
    let mut clean = record.clone();
    clean.message = redact_text(&clean.message);
    clean.fields = clean
        .fields
        .iter()
        .map(|(name, value)| (name.clone(), redact_field(name, value)))
        .collect();
    for span in &mut clean.spans {
        span.fields = span
            .fields
            .iter()
            .map(|(name, value)| (name.clone(), redact_field(name, value)))
            .collect();
    }
    clean
}

fn copy_crash_reports(
    log_directory: &Path,
    target: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<(), LogError> {
    let entries = std::fs::read_dir(log_directory).map_err(export_error)?;
    for entry in entries {
        let entry = entry.map_err(export_error)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("crash-") && name.ends_with(".txt") {
            let text = std::fs::read_to_string(entry.path()).map_err(export_error)?;
            let destination = target.join(&name);
            std::fs::write(&destination, redact_text(&text)).map_err(export_error)?;
            files.push(destination);
        }
    }
    Ok(())
}

pub(crate) fn export(
    connection: &Connection,
    log_directory: &Path,
    app_version: &str,
    range: &ExportRange,
    destination: &Path,
) -> Result<DiagnosticsReport, LogError> {
    let target = destination.join(format!("diagnostics-{}", now_micros() / 1_000_000));
    std::fs::create_dir_all(&target).map_err(export_error)?;
    let mut files = Vec::new();

    let logs_path = target.join("logs.jsonl");
    let mut lines = String::new();
    let mut record_count = 0u64;
    let mut request = LogQuery::new();
    request.from = range.since;
    request.run_id = range.run_id.clone();
    request.newest_first = false;
    request.limit = EXPORT_PAGE;
    loop {
        let page = database::query(connection, &request)?;
        for record in &page.records {
            lines.push_str(&redacted(record).to_json().to_string());
            lines.push('\n');
            record_count += 1;
        }
        match page.next_cursor {
            Some(cursor) => request.cursor = Some(cursor),
            None => break,
        }
    }
    std::fs::write(&logs_path, lines).map_err(export_error)?;
    files.push(logs_path);

    let runs_path = target.join("runs.json");
    let runs = database::all_runs_json(connection, range.since.map(time_to_micros))?;
    std::fs::write(&runs_path, runs.to_string()).map_err(export_error)?;
    files.push(runs_path);

    let system_path = target.join("system.json");
    let system = json!({
        "app_version": app_version,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "exported_at_micros": now_micros(),
    });
    std::fs::write(&system_path, system.to_string()).map_err(export_error)?;
    files.push(system_path);

    copy_crash_reports(log_directory, &target, &mut files)?;
    Ok(DiagnosticsReport {
        directory: target,
        record_count,
        files,
    })
}
```

**注意事项**：

* v1 导出为目录而不是 zip，避免新增依赖；是否改 zip 是待定问题。
* 所有 IO 错误转成 `LogError::Export`，不要 panic。
* 按 1000 条分页读库，不要一次性读全部。
* 导出目录路径含时间戳，不会覆盖旧导出；不要删除任何已有文件。

**日志与 i18n**：不调用日志宏；失败返回 `LogError::Export`，`ui` 用 `log.error.export` 和 `log.export.done`。

**测试**：

本文件没有自带测试，行为由 T10 的 `export_writes_redacted_files` 覆盖。

**完成标志**：

`cargo build -p logging` 通过。


---

## T8：采集层：layer.rs（批 3）

**目的**：把 `tracing` 的事件和 span 变成可落盘的记录：提取字段、脱敏、继承任务/会话/项目 ID，并同时送给实时缓冲和写队列。业务代码的每一条日志都经过这里。

**前置**：T2、T3、T4（`RawRecord`）、T6（`Shared`）。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/layer.rs` | 整体替换 | `StoreLayer`、字段访问器 |

**接口**：

* `pub(crate) fn format_stderr_line(&RawRecord) -> String`：`<微秒时间> <级别> <target>: <消息> k=v ...`，由已脱敏的记录生成。
* `pub(crate) struct StoreLayer`：`new(Arc<Shared>, Arc<LiveBuffer>, Arc<str>, stderr: bool)`；实现 `tracing_subscriber::Layer`（`on_new_span`、`on_record`、`on_event`）。

**步骤**：

1. 打开 `src/layer.rs`。
2. 整体替换为下面内容。
3. 运行 `cargo test -p logging layer::`。

`src/layer.rs`（整个文件）：

```rust
use std::fmt;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};
use tracing_log::NormalizeEvent;
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

use crate::contracts::SpanInfo;
use crate::database::{RawRecord, level_from_int, level_to_int, now_micros};
use crate::live::LiveBuffer;
use crate::redact::{redact_field, redact_text};
use crate::writer::Shared;

#[derive(Default)]
struct FieldVisitor {
    message: Option<String>,
    fields: Vec<(String, String)>,
}

impl FieldVisitor {
    fn push(&mut self, name: &str, value: String) {
        if name == "message" {
            self.message = Some(value);
        } else if !name.starts_with("log.") {
            self.fields
                .push((name.to_owned(), redact_field(name, &value)));
        }
    }
}

impl Visit for FieldVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.push(field.name(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.push(field.name(), format!("{value:?}"));
    }
}

struct SpanFields(Vec<(String, String)>);

fn find_identifier(name: &str, fields: &[(String, String)], spans: &[SpanInfo]) -> Option<String> {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
        .or_else(|| {
            spans.iter().rev().find_map(|span| {
                span.fields
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            })
        })
}

fn build_record(metadata: &Metadata<'_>, visitor: FieldVisitor, spans: Vec<SpanInfo>) -> RawRecord {
    let thread = std::thread::current().name().map(str::to_owned);
    RawRecord {
        time_micros: now_micros(),
        level: level_to_int(*metadata.level()),
        target: metadata.target().to_owned(),
        message: redact_text(&visitor.message.unwrap_or_default()),
        task_id: find_identifier("task_id", &visitor.fields, &spans),
        session_id: find_identifier("session_id", &visitor.fields, &spans),
        project_id: find_identifier("project_id", &visitor.fields, &spans),
        fields: visitor.fields,
        spans,
        thread,
        file: metadata.file().map(str::to_owned),
        line: metadata.line(),
    }
}

pub(crate) fn format_stderr_line(record: &RawRecord) -> String {
    let mut line = format!(
        "{} {} {}: {}",
        record.time_micros,
        level_from_int(record.level),
        record.target,
        record.message
    );
    for (name, value) in &record.fields {
        line.push_str(&format!(" {name}={value}"));
    }
    line.push('\n');
    line
}

pub(crate) struct StoreLayer {
    shared: Arc<Shared>,
    live: Arc<LiveBuffer>,
    run_id: Arc<str>,
    stderr: AtomicBool,
}

impl StoreLayer {
    pub(crate) fn new(
        shared: Arc<Shared>,
        live: Arc<LiveBuffer>,
        run_id: Arc<str>,
        stderr: bool,
    ) -> Self {
        Self {
            shared,
            live,
            run_id,
            stderr: AtomicBool::new(stderr),
        }
    }
}

impl<S> Layer<S> for StoreLayer
where
    S: Subscriber + for<'lookup> LookupSpan<'lookup>,
{
    fn on_new_span(&self, attributes: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let mut visitor = FieldVisitor::default();
        attributes.record(&mut visitor);
        if let Some(span) = context.span(id) {
            span.extensions_mut().insert(SpanFields(visitor.fields));
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, context: Context<'_, S>) {
        let mut visitor = FieldVisitor::default();
        values.record(&mut visitor);
        if let Some(span) = context.span(id)
            && let Some(stored) = span.extensions_mut().get_mut::<SpanFields>()
        {
            stored.0.extend(visitor.fields);
        }
    }

    fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
        let normalized = event.normalized_metadata();
        let metadata = normalized.as_ref().unwrap_or_else(|| event.metadata());
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        let mut spans = Vec::new();
        if let Some(scope) = context.event_scope(event) {
            for span in scope.from_root() {
                let fields = span
                    .extensions()
                    .get::<SpanFields>()
                    .map(|stored| stored.0.clone())
                    .unwrap_or_default();
                spans.push(SpanInfo {
                    name: span.name().to_owned(),
                    fields,
                });
            }
        }
        let record = build_record(metadata, visitor, spans);
        if self.stderr.load(Ordering::Relaxed)
            && std::io::stderr()
                .lock()
                .write_all(format_stderr_line(&record).as_bytes())
                .is_err()
        {
            self.stderr.store(false, Ordering::Relaxed);
        }
        self.live.push(record.to_log_record(&self.run_id));
        self.shared.push(record);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stderr_line_is_built_from_the_redacted_record() {
        let record = RawRecord {
            time_micros: 5,
            level: 2,
            target: "agent".to_owned(),
            message: "slow".to_owned(),
            fields: vec![("api_key".to_owned(), "[redacted]".to_owned())],
            spans: Vec::new(),
            task_id: None,
            session_id: None,
            project_id: None,
            thread: None,
            file: None,
            line: None,
        };
        assert_eq!(
            format_stderr_line(&record),
            "5 WARN agent: slow api_key=[redacted]\n"
        );
    }
}
```

**注意事项**：

* `task_id`、`session_id`、`project_id` 先取事件自己的字段，再从最内层 span 向外找，所以业务只要在 span 上带这些字段即可。
* `log` crate 的事件经 `NormalizeEvent` 还原真实 target，`log.*` 内部字段不入库。
* span 字段在记录时就脱敏，事件里复制出去的已经是安全值。
* `on_event` 不能 panic、不能阻塞：只做内存操作和入队。
* 不要在这里调用 `logging::info!`（递归）。
* stderr 输出必须由已脱敏的记录生成，不能用 `tracing_subscriber::fmt` 层，那样会把未脱敏的原始字段打到终端；写 stderr 失败后自动关闭 stderr 输出。

**日志与 i18n**：不调用日志宏（会递归）；stderr 输出走脱敏后的记录；无 i18n。

**测试**：

1 个测试：stderr 行由已脱敏的记录生成。其余行为由 T10 的 `events_spans_and_redaction_reach_the_database` 覆盖。

**完成标志**：

`cargo test -p logging layer::` 通过 1 个。


---

## T9：崩溃处理：crash.rs（批 3）

**目的**：程序 panic 时留下证据：把 panic 作为一条 error 写进日志、尽量刷盘、生成带最近日志的崩溃报告，并让本次运行被标成 `panic`，下次启动能提示用户。

**前置**：T2、T3、T6。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/crash.rs` | 整体替换 | panic 钩子与崩溃报告 |

**接口**：

* `pub(crate) fn crash_file_path(&Path, run_id) -> PathBuf`：`<目录>/crash-<run_id>.txt`。
* `pub(crate) fn crash_report_text(run_id, location, payload, backtrace, &[LogRecord]) -> String`（已脱敏）。
* `pub(crate) fn handle_panic(&Shared, &LiveBuffer, &Path, run_id, location, payload, backtrace)`。
* `pub(crate) fn install_panic_hook(Arc<Shared>, Arc<LiveBuffer>, PathBuf, Arc<str>)`：保留并最后调用原来的钩子。

**步骤**：

1. 打开 `src/crash.rs`。
2. 整体替换为下面内容。
3. 运行 `cargo test -p logging crash::`。

`src/crash.rs`（整个文件）：

```rust
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::contracts::LogRecord;
use crate::database::time_to_micros;
use crate::live::LiveBuffer;
use crate::redact::redact_text;
use crate::writer::Shared;

const CRASH_LOG_LINES: usize = 200;
const FLUSH_TIMEOUT: Duration = Duration::from_millis(1500);

pub(crate) fn crash_file_path(directory: &Path, run_id: &str) -> PathBuf {
    directory.join(format!("crash-{run_id}.txt"))
}

pub(crate) fn crash_report_text(
    run_id: &str,
    location: &str,
    payload: &str,
    backtrace: &str,
    recent: &[LogRecord],
) -> String {
    let mut text = format!(
        "run: {run_id}\nlocation: {location}\npanic: {payload}\n\nbacktrace:\n{backtrace}\n\nrecent log records:\n"
    );
    for record in recent {
        text.push_str(&format!(
            "{} {} {} {}\n",
            time_to_micros(record.time),
            record.level,
            record.target,
            record.message
        ));
    }
    redact_text(&text)
}

pub(crate) fn handle_panic(
    shared: &Shared,
    live: &LiveBuffer,
    directory: &Path,
    run_id: &str,
    location: &str,
    payload: &str,
    backtrace: &str,
) {
    tracing::error!(target: "panic", location = %location, "panic: {payload}");
    shared.panicked.store(true, Ordering::SeqCst);
    shared.flush(FLUSH_TIMEOUT);
    let text = crash_report_text(
        run_id,
        location,
        payload,
        backtrace,
        &live.recent(CRASH_LOG_LINES),
    );
    if let Err(error) = std::fs::write(crash_file_path(directory, run_id), text) {
        shared.mark_degraded(format!("crash report write failed: {error}"));
    }
}

pub(crate) fn install_panic_hook(
    shared: Arc<Shared>,
    live: Arc<LiveBuffer>,
    directory: PathBuf,
    run_id: Arc<str>,
) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|location| format!("{}:{}", location.file(), location.line()))
            .unwrap_or_else(|| "unknown".to_owned());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "non-string panic payload".to_owned());
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        handle_panic(
            &shared, &live, &directory, &run_id, &location, &payload, &backtrace,
        );
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_contains_the_important_parts_and_is_redacted() {
        let text = crash_report_text(
            "run1",
            "src/a.rs:3",
            "boom sk-abcdefghijklmnopqrstuvwxyz",
            "frame 0",
            &[],
        );
        assert!(text.contains("run: run1"));
        assert!(text.contains("location: src/a.rs:3"));
        assert!(text.contains("frame 0"));
        assert!(!text.contains("sk-abcdefghijklmnopqrstuvwxyz"));
    }

    #[test]
    fn crash_path_is_inside_the_directory() {
        let path = crash_file_path(Path::new("/logs"), "abc");
        assert_eq!(path, PathBuf::from("/logs/crash-abc.txt"));
    }
}
```

**注意事项**：

* 刷盘最多等 1.5 秒，不能无限等待，进程正在崩溃。
* 钩子里不能再 panic；写报告失败只设置 `degraded`。
* 报告全文经过 `redact_text`。
* 必须调用先前的钩子，否则默认的 panic 输出会丢失。
* `handle_panic` 是独立函数，是为了测试时不必真的 panic。

**日志与 i18n**：唯一允许的日志：panic 钩子里一条 `error`（目标 `panic`，字段 `location`）；`ui` 用 `log.previous_run.abnormal` 提示用户。

**测试**：

2 个测试：报告包含关键信息且已脱敏；崩溃文件路径。完整 panic 流程由 T10 的 `panic_is_recorded_and_the_crash_report_is_written` 覆盖。

**完成标志**：

`cargo test -p logging crash::` 通过 2 个；批 3 完成后 `cargo test -p logging` 共 35 个通过。


---

## T10：装配与初始化：handle.rs，最终验收（批 4）

**目的**：把所有部分接起来，给其他 crate 一个入口：`init` 设置全局订阅者、`log` 桥和 panic 钩子；`LogHandle` 提供运行时过滤、查询、订阅、导出等；`LogGuard` 保证退出时收尾。

**前置**：T3 到 T9 全部完成。

**文件**：

| 路径 | 操作 | 作用 |
|---|---|---|
| `crates/logging/src/handle.rs` | 整体替换 | `init`、`LogHandle`、`LogGuard`、装配逻辑与集成测试 |

**接口**：

见第 7 节。内部 `assemble(LogConfig) -> Result<(LogHandle, Dispatch), LogError>` 不设置全局状态，供测试在并行测试里使用 `tracing::dispatcher::with_default`。

**步骤**：

1. 打开 `src/handle.rs`。
2. 整体替换为下面内容。
3. 运行最终验收命令（见完成标志）。

`src/handle.rs`（整个文件，含测试）：

```rust
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use rusqlite::Connection;
use tracing::Dispatch;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{EnvFilter, Registry, reload};

use crate::contracts::{
    DiagnosticsReport, ExportRange, LogConfig, LogError, LogPage, LogQuery, LogStatus,
    MAX_RETENTION_DAYS, PreviousRun,
};
use crate::crash::{crash_file_path, install_panic_hook};
use crate::database::{self, now_micros};
use crate::diagnostics;
use crate::fallback::FallbackFile;
use crate::layer::StoreLayer;
use crate::live::{LiveBuffer, LogStream, lock};
use crate::writer::{self, Shared, Sink, WriterSettings};

const DATABASE_FILE: &str = "logs.db";
const FALLBACK_FILE: &str = "fallback.log";
const FALLBACK_MAX_BYTES: u64 = 5 * 1024 * 1024;
const FILTER_ENVIRONMENT_VARIABLE: &str = "OPENFLOW_LOG";
const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

type ReloadFilter = Box<dyn Fn(EnvFilter) -> Result<(), LogError> + Send + Sync>;

struct Inner {
    shared: Arc<Shared>,
    live: Arc<LiveBuffer>,
    reader: Mutex<Option<Connection>>,
    reload: ReloadFilter,
    run_id: Arc<str>,
    directory: PathBuf,
    database_path: PathBuf,
    app_version: String,
    previous_run: Option<PreviousRun>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
pub struct LogHandle {
    inner: Arc<Inner>,
}

pub struct LogGuard {
    handle: LogHandle,
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        self.handle.shutdown();
    }
}

pub(crate) fn resolve_filter(configured: &str, environment: Option<String>) -> String {
    environment
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| configured.to_owned())
}

fn parse_filter(directives: &str) -> Result<EnvFilter, LogError> {
    EnvFilter::try_new(directives).map_err(|error| LogError::InvalidFilter(error.to_string()))
}

fn generate_run_id() -> String {
    let random = RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", now_micros() as u64, random)
}

fn validate_retention(days: u32) -> Result<(), LogError> {
    if (1..=MAX_RETENTION_DAYS).contains(&days) {
        Ok(())
    } else {
        Err(LogError::InvalidRetention(days))
    }
}

struct OpenedStorage {
    sink: Sink,
    reader: Option<Connection>,
    degraded: Option<String>,
    previous_run: Option<PreviousRun>,
}

fn open_storage(
    database_path: &Path,
    fallback_path: &Path,
    run_id: &str,
    app_version: &str,
) -> OpenedStorage {
    let fallback = || {
        Sink::Fallback(FallbackFile::new(
            fallback_path.to_path_buf(),
            FALLBACK_MAX_BYTES,
        ))
    };
    let attempt = database::open_with_recovery(database_path).and_then(|connection| {
        database::insert_run(&connection, run_id, app_version)?;
        let previous = database::previous_run(&connection, run_id)?;
        let reader = database::open_reader(database_path)?;
        Ok((connection, previous, reader))
    });
    match attempt {
        Ok((connection, previous, reader)) => OpenedStorage {
            sink: Sink::Database(connection),
            reader: Some(reader),
            degraded: None,
            previous_run: previous,
        },
        Err(error) => OpenedStorage {
            sink: fallback(),
            reader: None,
            degraded: Some(format!("database unavailable: {error}")),
            previous_run: None,
        },
    }
}

pub(crate) fn assemble(config: LogConfig) -> Result<(LogHandle, Dispatch), LogError> {
    validate_retention(config.retention_days)?;
    std::fs::create_dir_all(&config.directory)
        .map_err(|error| LogError::Directory(error.to_string()))?;
    let directives = resolve_filter(
        &config.filter,
        std::env::var(FILTER_ENVIRONMENT_VARIABLE).ok(),
    );
    let filter = parse_filter(&directives)?;
    let run_id: Arc<str> = Arc::from(generate_run_id());
    let database_path = config.directory.join(DATABASE_FILE);
    let fallback_path = config.directory.join(FALLBACK_FILE);

    let mut storage = open_storage(&database_path, &fallback_path, &run_id, &config.app_version);
    if let Some(previous) = storage.previous_run.as_mut() {
        let report = crash_file_path(&config.directory, &previous.run_id);
        if report.exists() {
            previous.crash_report = Some(report);
        }
    }
    let shared = Arc::new(Shared::new(config.retention_days));
    if let Some(reason) = storage.degraded.clone() {
        shared.mark_degraded(reason);
    }
    let live = Arc::new(LiveBuffer::new(config.live_buffer));

    let (filter_layer, filter_handle) = reload::Layer::new(filter);
    let reload: ReloadFilter = Box::new(move |filter| {
        filter_handle
            .reload(filter)
            .map_err(|error| LogError::InvalidFilter(error.to_string()))
    });
    let subscriber = Registry::default().with(filter_layer).with(StoreLayer::new(
        shared.clone(),
        live.clone(),
        run_id.clone(),
        config.stderr,
    ));
    let dispatch = Dispatch::new(subscriber);

    let settings = WriterSettings {
        run_id: run_id.to_string(),
        max_database_bytes: config.max_database_bytes,
        fallback_path,
        fallback_max_bytes: FALLBACK_MAX_BYTES,
    };
    let worker = std::thread::Builder::new()
        .name("logging-writer".to_owned())
        .spawn({
            let shared = shared.clone();
            let sink = storage.sink;
            move || writer::run(shared, sink, settings)
        })
        .map_err(|error| LogError::Worker(error.to_string()))?;

    let handle = LogHandle {
        inner: Arc::new(Inner {
            shared,
            live,
            reader: Mutex::new(storage.reader),
            reload,
            run_id,
            directory: config.directory,
            database_path,
            app_version: config.app_version,
            previous_run: storage.previous_run,
            worker: Mutex::new(Some(worker)),
        }),
    };
    Ok((handle, dispatch))
}

pub fn init(config: LogConfig) -> Result<(LogHandle, LogGuard), LogError> {
    let (handle, dispatch) = assemble(config)?;
    if tracing::dispatcher::set_global_default(dispatch).is_err()
        || tracing_log::LogTracer::init().is_err()
    {
        handle.shutdown();
        return Err(LogError::AlreadyInitialized);
    }
    install_panic_hook(
        handle.inner.shared.clone(),
        handle.inner.live.clone(),
        handle.inner.directory.clone(),
        handle.inner.run_id.clone(),
    );
    let guard = LogGuard {
        handle: handle.clone(),
    };
    Ok((handle, guard))
}

impl LogHandle {
    pub fn set_filter(&self, directives: &str) -> Result<(), LogError> {
        (self.inner.reload)(parse_filter(directives)?)
    }

    pub fn set_retention_days(&self, days: u32) -> Result<(), LogError> {
        validate_retention(days)?;
        self.inner
            .shared
            .retention_days
            .store(days, std::sync::atomic::Ordering::SeqCst);
        self.inner.shared.request_maintenance();
        Ok(())
    }

    pub fn subscribe(&self) -> LogStream {
        self.inner.live.subscribe()
    }

    pub fn query(&self, query: LogQuery) -> Result<LogPage, LogError> {
        let reader = lock(&self.inner.reader);
        match reader.as_ref() {
            Some(connection) => database::query(connection, &query),
            None => Err(LogError::Database("database unavailable".to_owned())),
        }
    }

    pub fn previous_run(&self) -> Option<PreviousRun> {
        self.inner.previous_run.clone()
    }

    pub fn status(&self) -> LogStatus {
        let database_bytes = lock(&self.inner.reader)
            .as_ref()
            .and_then(|connection| database::used_bytes(connection).ok())
            .unwrap_or(0);
        LogStatus {
            run_id: self.inner.run_id.to_string(),
            dropped_events: self.inner.shared.dropped_total(),
            degraded: self.inner.shared.degraded(),
            last_error: self.inner.shared.last_error(),
            database_bytes,
        }
    }

    pub fn flush(&self, timeout: Duration) -> bool {
        self.inner.shared.flush(timeout)
    }

    pub fn run_maintenance(&self) -> bool {
        self.inner.shared.request_maintenance();
        self.inner.shared.flush(FLUSH_TIMEOUT)
    }

    pub fn export_diagnostics(
        &self,
        range: ExportRange,
        destination: &Path,
    ) -> Result<DiagnosticsReport, LogError> {
        self.inner.shared.flush(FLUSH_TIMEOUT);
        let reader = lock(&self.inner.reader);
        let connection = reader
            .as_ref()
            .ok_or_else(|| LogError::Database("database unavailable".to_owned()))?;
        diagnostics::export(
            connection,
            &self.inner.directory,
            &self.inner.app_version,
            &range,
            destination,
        )
    }

    pub fn database_path(&self) -> &Path {
        &self.inner.database_path
    }

    pub(crate) fn shutdown(&self) {
        self.inner.shared.request_stop();
        let worker = lock(&self.inner.worker).take();
        let Some(worker) = worker else {
            return;
        };
        if !self.inner.shared.wait_stopped(SHUTDOWN_TIMEOUT) {
            self.inner
                .shared
                .mark_degraded("logging worker did not stop in time".to_owned());
            return;
        }
        if worker.join().is_err() {
            self.inner
                .shared
                .mark_degraded("logging worker panicked".to_owned());
        }
    }

    #[cfg(test)]
    pub(crate) fn shared(&self) -> Arc<Shared> {
        self.inner.shared.clone()
    }

    #[cfg(test)]
    pub(crate) fn live(&self) -> Arc<LiveBuffer> {
        self.inner.live.clone()
    }

    #[cfg(test)]
    pub(crate) fn run_id(&self) -> Arc<str> {
        self.inner.run_id.clone()
    }

    #[cfg(test)]
    pub(crate) fn directory(&self) -> PathBuf {
        self.inner.directory.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::Level;
    use crate::crash::handle_panic;

    fn config(directory: &Path) -> LogConfig {
        LogConfig::new(directory, "0.0.0-test")
    }

    #[test]
    fn events_spans_and_redaction_reach_the_database() {
        let directory = tempfile::tempdir().unwrap();
        let (handle, dispatch) = assemble(config(directory.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            let span = tracing::info_span!("task", task_id = "t42");
            let _entered = span.enter();
            tracing::info!(api_key = "plain-secret", size = 5, "export finished");
            tracing::warn!("saw sk-abcdefghijklmnopqrstuvwxyz in text");
            tracing::debug!("not captured at info");
        });
        assert!(handle.flush(Duration::from_secs(5)));
        let page = handle.query(LogQuery::new()).unwrap();
        assert_eq!(page.records.len(), 2);
        let finished = page
            .records
            .iter()
            .find(|record| record.message == "export finished")
            .unwrap();
        assert_eq!(finished.task_id.as_deref(), Some("t42"));
        assert_eq!(finished.level, Level::INFO);
        assert_eq!(finished.spans[0].name, "task");
        assert!(
            finished
                .fields
                .contains(&("api_key".to_owned(), "[redacted]".to_owned()))
        );
        assert!(
            finished
                .fields
                .contains(&("size".to_owned(), "5".to_owned()))
        );
        let warned = page
            .records
            .iter()
            .find(|record| record.level == Level::WARN)
            .unwrap();
        assert!(!warned.message.contains("sk-abcdefghijklmnopqrstuvwxyz"));
        handle.shutdown();
    }

    #[test]
    fn set_filter_changes_what_is_captured() {
        let directory = tempfile::tempdir().unwrap();
        let (handle, dispatch) = assemble(config(directory.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::debug!("before");
            handle.set_filter("debug").unwrap();
            tracing::debug!("after");
        });
        handle.flush(Duration::from_secs(5));
        let page = handle.query(LogQuery::new()).unwrap();
        let messages: Vec<_> = page
            .records
            .iter()
            .map(|record| record.message.as_str())
            .collect();
        assert_eq!(messages, ["after"]);
        assert!(matches!(
            handle.set_filter("info[["),
            Err(LogError::InvalidFilter(_))
        ));
        handle.shutdown();
    }

    #[test]
    fn invalid_retention_is_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let mut bad = config(directory.path());
        bad.retention_days = 0;
        assert!(matches!(assemble(bad), Err(LogError::InvalidRetention(0))));
        let (handle, _dispatch) = assemble(config(directory.path())).unwrap();
        assert!(handle.set_retention_days(91).is_err());
        assert!(handle.set_retention_days(30).is_ok());
        handle.shutdown();
    }

    #[test]
    fn live_stream_receives_events() {
        let directory = tempfile::tempdir().unwrap();
        let (handle, dispatch) = assemble(config(directory.path())).unwrap();
        let stream = handle.subscribe();
        tracing::dispatcher::with_default(&dispatch, || tracing::info!("live"));
        assert_eq!(
            stream.next_timeout(Duration::from_secs(2)).unwrap().message,
            "live"
        );
        handle.shutdown();
    }

    #[test]
    fn clean_shutdown_marks_the_run_and_next_start_sees_it() {
        let directory = tempfile::tempdir().unwrap();
        let (first, dispatch) = assemble(config(directory.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::info!("one"));
        first.shutdown();
        let (second, _dispatch) = assemble(config(directory.path())).unwrap();
        let previous = second.previous_run().unwrap();
        assert!(!previous.abnormal);
        assert_eq!(previous.exit_kind.as_deref(), Some("clean"));
        second.shutdown();
    }

    #[test]
    fn panic_is_recorded_and_the_crash_report_is_written() {
        let directory = tempfile::tempdir().unwrap();
        let (first, dispatch) = assemble(config(directory.path())).unwrap();
        let run_id = first.run_id();
        tracing::dispatcher::with_default(&dispatch, || {
            handle_panic(
                &first.shared(),
                &first.live(),
                &first.directory(),
                &run_id,
                "src/x.rs:1",
                "boom",
                "frames",
            );
        });
        first.shutdown();
        assert!(crash_file_path(directory.path(), &run_id).exists());
        let (second, _dispatch) = assemble(config(directory.path())).unwrap();
        let previous = second.previous_run().unwrap();
        assert!(previous.abnormal);
        assert_eq!(previous.exit_kind.as_deref(), Some("panic"));
        assert!(previous.crash_report.is_some());
        second.shutdown();
    }

    #[test]
    fn corrupt_database_degrades_to_the_fallback_file_only_when_recovery_fails() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join(DATABASE_FILE), vec![b'x'; 4096]).unwrap();
        let (handle, dispatch) = assemble(config(directory.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::info!("still logging"));
        handle.flush(Duration::from_secs(5));
        assert!(handle.status().degraded.is_none());
        assert_eq!(handle.query(LogQuery::new()).unwrap().records.len(), 1);
        handle.shutdown();
    }

    #[test]
    fn unwritable_database_falls_back_to_a_file() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join(DATABASE_FILE)).unwrap();
        let (handle, dispatch) = assemble(config(directory.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::error!("fallback me"));
        handle.flush(Duration::from_secs(5));
        assert!(handle.status().degraded.is_some());
        let text = std::fs::read_to_string(directory.path().join(FALLBACK_FILE)).unwrap();
        assert!(text.contains("fallback me"));
        assert!(handle.query(LogQuery::new()).is_err());
        handle.shutdown();
    }

    #[test]
    fn export_writes_redacted_files() {
        let directory = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let (handle, dispatch) = assemble(config(directory.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!(authorization = "Bearer abc", "hello");
        });
        let report = handle
            .export_diagnostics(ExportRange::all(), destination.path())
            .unwrap();
        assert_eq!(report.record_count, 1);
        let logs = std::fs::read_to_string(report.directory.join("logs.jsonl")).unwrap();
        assert!(logs.contains("hello"));
        assert!(!logs.contains("Bearer abc"));
        assert!(report.directory.join("runs.json").exists());
        assert!(report.directory.join("system.json").exists());
        handle.shutdown();
    }

    #[test]
    fn maintenance_purges_old_rows() {
        let directory = tempfile::tempdir().unwrap();
        let (first, dispatch) = assemble(config(directory.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::info!("old"));
        first.flush(Duration::from_secs(5));
        first.shutdown();
        let connection = Connection::open(directory.path().join(DATABASE_FILE)).unwrap();
        connection
            .execute("UPDATE logs SET ts = ts - 8 * 86400 * 1000000", [])
            .unwrap();
        drop(connection);
        let (second, dispatch) = assemble(config(directory.path())).unwrap();
        tracing::dispatcher::with_default(&dispatch, || tracing::info!("new"));
        assert!(second.run_maintenance());
        let messages: Vec<_> = second
            .query(LogQuery::new())
            .unwrap()
            .records
            .into_iter()
            .map(|record| record.message)
            .collect();
        assert_eq!(messages, ["new"]);
        second.shutdown();
    }

    #[test]
    fn resolve_filter_prefers_the_environment() {
        assert_eq!(resolve_filter("info", Some("debug".to_owned())), "debug");
        assert_eq!(resolve_filter("info", Some("  ".to_owned())), "info");
        assert_eq!(resolve_filter("info", None), "info");
    }
}
```

**注意事项**：

* `init` 只能成功一次；第二次返回 `LogError::AlreadyInitialized`，并先关闭刚创建的写线程。
* `OPENFLOW_LOG` 环境变量优先于 `LogConfig.filter`。
* 打开数据库失败不是致命错误：进入降级模式，`query` 返回 `LogError::Database`，写入走 `fallback.log`。
* 损坏的库先改名为 `logs.db.corrupt-<秒>` 再重建；只有重建也失败才降级。
* `LogGuard::drop` 最多等写线程 3 秒再 join，所以 `LogGuard` 要持有到进程退出，不要提前丢弃。
* `set_retention_days` 只接受 1 到 90 天。
* `LogHandle` 可以克隆，克隆共享同一份内部状态。

**日志与 i18n**：不调用日志宏；所有 `LogError` 变体由 `ui` 映射到 `log.error.*`（第 5 节）。

**测试**：

11 个集成测试：事件、span 与脱敏落库；运行时改过滤规则；保留天数校验；实时流；正常退出后下次启动可见；panic 后下次启动异常且有崩溃报告；损坏库被重建；库路径是目录时降级到文件；导出内容已脱敏；维护删除过期记录；环境变量覆盖过滤规则。

**完成标志**：

在仓库根目录执行：

```sh
cargo fmt --check
cargo clippy -p logging --all-targets -- --deny warnings
cargo test -p logging
grep -rnE '^\s*//|/\*' crates/logging/src
cargo metadata --format-version 1 --no-deps
```

期望：前两条无输出或无警告；测试共 46 个通过（redact 7、live 4、database 15、fallback 2、writer 4、crash 2、layer 1、handle 11）；`grep` 没有任何输出；`cargo metadata` 里 `logging` 的依赖只有 rusqlite、serde、serde_json、thiserror、tracing、tracing-log、tracing-subscriber，开发依赖只有 log、tempfile，没有任何 workspace 内的 crate。


---

## 9. 最终验收（对应 `../AGENTS.md` 的完成定义）

| 要求 | 证明 |
|---|---|
| 契约与代码一致 | `contracts.rs` 与第 7 节一致；`modules/logging.md` 状态改为 `delivered` |
| fmt、clippy、测试 | T10 的三条命令 |
| 模块验收项 | 保留期清理、容量上限、降级、崩溃记录、脱敏、分页查询、导出分别由 `database::tests`、`writer::tests`、`handle::tests` 覆盖 |
| 依赖边 | `cargo metadata` 检查，见 T10 |
| 取消、失败、进度路径 | 写失败降级、库损坏重建、队列溢出、新版本库拒绝、导出 IO 错误；本模块无长任务，故无取消与进度 |
| 未决问题如实列出 | 见下一节 |

## 10. 未决问题与已知缺口

* **日志目录**：各系统放哪里由 `app` 传入 `LogConfig.directory`，本模块不决定。`app` 的施工单需要定。
* **容量上限默认 500 MiB**：是否合适待定。
* **文件权限**：旧版 `app.log` 为 `0o600`。本版没有显式设置 `logs.db`、`fallback.log` 与崩溃报告的权限，依赖日志目录自身的权限；是否需要显式 `0o600`（以及 Windows 对应做法）待定。
* **诊断包格式**：目前是目录而非 zip。
* **`#[instrument]` 宏**：未再导出，v1 用 `info_span!` 和 `Instrument`；下游宏展开是否可用需要在 `app` 的施工单里加一个测试验证。
* **未被测试覆盖**：`init` 本身（全局订阅者、`log` 桥、真实 panic 钩子；全局状态只能设置一次，不适合放进并行测试）、每小时的定时清理与 30 秒心跳的时序、进程被强杀时的最后一批日志（上限为一个批次与约 50 毫秒窗口）。
* **与模块文档的对照**：多进程并发写同一个库、查询期间并发写入、低版本库升级（目前只有版本 1）、span 字段里的密钥脱敏、`incremental_vacuum` 后文件缩小、`gpu_backend` 列（目前从不写入）都没有对应测试或实现。
* **半初始化**：`init` 在设置全局订阅者成功但安装 `log` 桥失败时会返回 `AlreadyInitialized`，此时全局订阅者已指向被关闭的写线程；正常使用只调用一次，暂不处理。
* **项目标识**：`project_id` 目前只是从字段中取值，不做哈希；业务如何填写由各自施工单规定，路径不得直接放入 `info` 及以上日志。
* **崩溃提示的交互**：`PreviousRun.abnormal` 之后界面如何提示属于 `ui`，键见第 5 节。
