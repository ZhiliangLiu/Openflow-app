# `logging`

> 优先级：**P0，最先开发**　负责 agent：未分配　类型：业务 crate　位置：`crates/logging/`

## 职责

- 统一采集结构化日志与 span，接入第三方 `log` 事件，由后台线程批量写入本地 SQLite。
- 默认保留 7 天，按容量软阈值触发维护，提供分页查询、实时订阅、运行记录与诊断导出。
- 记录排队丢弃、写入降级、维护实际结果和疑似异常退出，让 `app` 能向用户说明日志可用程度。

## master 现状（不迁移，重新设计）

- `apps/desktop/src/bootstrap.ts`：`process.platform === "win32"` 分支包装五个 `console` 方法，以追加模式写工作目录的 `app.log`，请求权限为 `0o600`。保留先初始化日志、再加载桌面入口的顺序。旧 `app.log` 无轮转或脱敏，原样留在原位置。
- `apps/server/src/utils/media/debug.ts`：`runProviderSource` 限制调试记录数量和响应读取时长，并清洗配置密钥、请求头和 URL 查询参数。原生版延续有界采集与脱敏原则，供应商调试视图和脚本执行分别按 `ui`、`providers` 的契约处理。
- `apps/desktop/native/startupLauncher.cs`：Windows 启动器在子进程失败或异常退出时把阶段、错误码和消息追加到 `app.log`，写入失败时把原因并入提示，再弹出消息框；更新事务期间不弹框。原生版没有独立启动器，日志初始化失败由[启动失败文件](#启动失败文件)记录，提示由 `app` 与 `ui` 显示；写入失败不改变启动结果。
- `apps/desktop/installer/installer.nsi`（`logInstallFailure` 写 `%TEMP%\openflowInstall.log`）、`apps/desktop/native/runtimeDownloader.cs`（`download.log`）：安装器与运行时下载日志，只保留最近一次失败。原生版的安装器由打包产生（[ui](ui.md) 的打包职责），安装器日志不经 `logging`，诊断包也不收录。

## 边界（不做什么）

- `ui` 负责日志面板、运行提示和本地化。诊断导出由用户显式触发，只写入日志目录内的 `exports/`，在文件管理器中显示导出结果由 `app` 与 `ui` 负责。
- 各业务模块决定记录哪些结构化状态。内容安全从调用方开始，脱敏是第二道防线，规则见 [迁移规范](../AGENTS.md#日志)。
- 日志目录由 `app` 授权传入。日志库、伴随文件、`<日志目录>/exports/` 下的诊断导出和[启动失败文件](#启动失败文件)属于迁移规范单列的写入边界，项目、设置和素材仍由 `workspace` 管理。本模块不向日志目录之外写入。
- 保留天数与过滤规则的设置键、持久化与迁移由 `app` 定义，见 [app 数据格式](app.md#数据格式)；本模块只接收值。
- 安装器与安装期运行时下载的日志不属于本模块。

## 允许的依赖

内部依赖无。引入条件见 [选型原则](../MIGRATION_PLAN.md#3-模块迁移与依赖选型)。

| 用途 | 选型、维护、许可证与平台 | 选用条件 |
|---|---|---|
| 日志门面、订阅器与桥接 | `tracing` 系列，约 7.1k Star，MIT；`tracing` 0.1.44 发布于 2025-12-18，`tracing-subscriber` 0.3.23 发布于 2026-03-13；采集接口不依赖平台后端。 [上游仓库](https://github.com/tokio-rs/tracing) · [tracing 发布](https://docs.rs/crate/tracing/0.1.44) · [订阅器发布](https://docs.rs/crate/tracing-subscriber/0.3.23) | 验证 macOS、Windows、Linux 上宏再导出、动态过滤及 `tracing-log` 桥接。 |
| SQLite | `rusqlite` 的 `bundled` 特性，约 4.6k Star，MIT；0.43.0 发布于 2026-11-15，三平台构建需 C 工具链。 [上游仓库](https://github.com/rusqlite/rusqlite) · [发布与依赖](https://docs.rs/crate/rusqlite/0.43.0) | 用 `SELECT sqlite_version()` 核对实际链接版本包含 WAL-reset 修复（3.51.3 或以后，或上游明确列出的回移版本），运行三平台本机文件系统的 WAL 与并发验收。 [SQLite WAL](https://www.sqlite.org/wal.html#the_wal_reset_bug) |
| 有界写队列 | 标准库，两条有界队列与单一写线程；参考 `tracing-appender` 的丢弃计数语义。 [tracing-appender](https://docs.rs/tracing-appender/latest/tracing_appender/non_blocking/index.html) | 以分级容量、SQLite 提交确认、超时和降级状态作为验收条件。 |
| JSON 和错误 | 沿用迁移计划的 `serde`、`serde_json`、`thiserror`。 | 日志字段、导出格式与稳定错误变体通过契约验收。 |

## 设计

### 存储

`<日志目录>/logs.db` 在本地文件系统以 WAL 模式运行。新库建表前启用 `auto_vacuum=INCREMENTAL`，写连接配置有界 `busy_timeout`，读连接使用短事务。版本由 `PRAGMA user_version` 管理。SQLite 成功提交的定义以实际同步级别为准。v1 采用 `synchronous=NORMAL`，应用进程崩溃与设备断电分别验收，断电可丢失最近提交。 [SQLite WAL](https://www.sqlite.org/wal.html#performance_considerations)

| 表 | 主要列 |
|---|---|
| `runs` | `run_id` 主键、`started_at`、可空 `ended_at`、`heartbeat`、可空 `panic_observed_at`、`version`、`os`、`arch`、可空 `gpu_backend`。心跳和确认的退出证据分别保存。 |
| `logs` | `id` 自增主键、`ts`、`level`（1 到 5 对应 error 到 trace）、`target`、`message`、JSON `fields` 和 `spans`、指向 `runs` 的 `run_id`、可空 `task_id`、`session_id`、`project_id`。 |

所有时间列用 UTC Unix 微秒。优先按确定顺序 `(ts, id)` 做时间保留和最旧优先清理。查询沿用 `id` keyset 游标，筛选时间、级别、模块、任务、会话、运行和关键词。先用参数绑定执行筛选与 `LIKE` 搜索，先测查询耗时再评估 FTS5。

### 采集与写入

1. 在所有输出前过滤级别、限制单条记录大小、脱敏。字段与 span 只接受经过清洗的记录，实时内存环、SQLite、回退、开发 stderr 和诊断导出共用同一份安全数据。
2. 采集路径不做文件 IO，入队不等待容量或 worker。两条有界队列让 `warn/error` 与其他级别拥有独立容量。任一路已满或立即入队失败都可以丢弃，按级别计入本进程累计值。实时订阅落后另计，不并入写入丢弃数。
3. 写线程以约 50 ms 为批处理目标，单次事务最多 500 条，避免任一路长期饥饿。写入恢复后由 worker 直接写一条汇总记录，包含本次未成功投递的数量与级别，绕开采集队列。失败时保留汇总计数，状态仍可查询。
4. `flush` 从调用时已入队的记录建立屏障，包含两条队列和正在提交的批次，并捕获调用时已发生的丢弃数。控制路径与日志队列容量独立，连续入队不能无限延后已设立的屏障。调用期限包含建立屏障到取得确认的时间。正常关闭在后台请求排空并尝试记录结束时间，`LogGuard` 清理至多等待 3 秒。写线程或操作系统 IO 仍可能在之后完成，调用者应先显式 `flush` 获取结果。

### 事件词表

采集层只保留封闭集合内的内容：消息必须是已登记的事件名，字段必须在下表的名单内，其余消息被固定文本取代，其余字段被丢弃。集合由内置规则与各 crate 发布的词表组成。

| 项 | 规则 |
|---|---|
| 事件名 | `<crate>.<event>`，两段都匹配 `[a-z][a-z0-9_]*`，总长不超过 96 字节，语法与 [types 的稳定码](types.md#稳定码)一致。事件消息就是事件名本身。crate 段必须等于发出事件的目标模块，否则消息被替换为 `log event`。未登记的消息同样被替换，第三方事件固定为 `third-party log event`。 |
| 词表来源 | 每个依赖 `logging` 的 crate 发布 `pub const LOG_EVENTS: LogEvents`，列出自己的全部事件名和额外数值字段。`app` 在初始化前用 `LogConfig::with_events` 逐个注入。`library/` 包不依赖 `logging`，其事件由 `app` 用 `LogEvents::new` 代为登记。初始化时事件名或字段名非法返回 `LogError::InvalidEvents`，同名事件重复登记合并。 |
| 内置事件 | `logging.delivery_losses`（`warn`）：写入恢复后由写线程直接写入的汇总记录，字段为每个级别的 `dropped_<level>` 与 `write_failed_<level>`，`<level>` 取 `error`、`warn`、`info`、`debug`、`trace`。内置事件不经采集层，不占用词表。 |
| 内置数值字段 | `attempt`、`bytes`、`count`、`duration_ms`、`duration_us`、`elapsed_ms`、`elapsed_us`、`retry_count`、`size`、`size_bytes`、`status_code`。额外数值字段随词表登记，名称匹配 `[a-z][a-z0-9_]*` 且不超过 48 字节，不得与下方文本字段同名。数值字段只接受非负整数和有限的非负浮点数。 |
| 文本字段 | 只有下列名称，值必须符合各自形状，否则该字段被丢弃。 |

| 文本字段 | 值形状 |
|---|---|
| `task_id`、`session_id`、`project_id` | 1 至 20 位十进制数字、`task-`／`session-`／`project-` 加这些数字，或 36 字节带连字符 UUID。同时写入数据库的同名列。 |
| `agent_run_id` | 36 字节带连字符 UUID，即 [types 的 `RunId`](types.md#标识符)。不对应数据库列，随 `fields` 与 `spans` 保存，按运行查找用 `LogQuery::with_text`。`run_id` 保留给本模块的进程运行，调用方写入的 `run_id` 被丢弃。 |
| `state`、`status` | `starting`、`running`、`queued`、`waiting`、`completed`、`success`、`failed`、`error`、`cancelled`、`stopped`、`degraded`、`retrying` 之一。 |
| `error.code`、`error.id`、`error.causes` | 形状见[对其他模块的要求](#对其他模块的要求)。 |

单条记录至多保留 12 个字段、8 层 span，格式化文本至多 1024 字节。span 名称只放行 `task`、`session`、`run`、`query`、`request`、`export`，其余记为 `span`。

### 过滤规则优先级

初始规则按以下顺序取第一个可用值：非空且合法的环境变量 `OPENFLOW_LOG`、`LogConfig::with_filter`（`app` 传入的持久化设置）、默认值（发行构建 `info`，开发构建 `debug`）。`OPENFLOW_LOG` 非空但不合法时被忽略，初始化照常完成，`LogStatus::filter_source()` 为 `EnvironmentRejected`。`OPENFLOW_LOG` 生效期间 `set_filter` 返回 `LogError::FilterPinned` 并保持当前规则，`filter_source()` 为 `Environment`，`ui` 据此禁用过滤设置。`set_retention_days` 不受环境变量影响。

### 保留与清理

- 默认保留 7 天，可设 1 到 90 天。启动与每小时检查保留期和文件容量，超阈值的写入批次可提前安排一次维护，合并重复请求。过期日志以最多 5000 行一批提交，过了保留期且没有日志引用的已结束运行可一并清理。
- **500 MB（500,000,000 字节）是触发清理的软阈值。** 统计 `logs.db` 与 `logs.db-wal` 的实际字节数，允许 WAL 文件不存在，此时记 0；其他测量失败计入结果。伴随的 `-shm`、隔离库、回退文件和导出目录分开管理。
- 超额后先尝试 checkpoint 与增量回收，必要时在每轮维护的时间与批次数预算内从最旧记录开始删除。80% 为回收目标。长读事务、仍在使用的页或 IO 错误可使文件保持偏大。记录被删行数分别归因于到期与容量，附维护前后主库与 WAL 字节数、checkpoint / 回收结果和是否仍超阈值。遇到 reader 阻止回收或容量连续无改善，本轮停止容量删行，稍后重试回收。 [SQLite WAL](https://www.sqlite.org/wal.html#avoiding_excessively_large_wal_files) · [SQLite PRAGMA](https://www.sqlite.org/pragma.html#pragma_wal_checkpoint)
- `fallback.log` 独立限制大小。正常清理仅作用于本模块管理的日志。隔离的损坏文件和导出目录保留原样，由明确的用户操作处理。

### 故障、隐私和运行恢复

- 收集、格式化与存储允许失败，不能递归使用同一日志订阅器报告自身故障。启动前验证配置。SQLite 打不开或运行时写失败时切换到有界脱敏文本回退，回退失败时记录丢失并在后台尽力发出固定的 stderr 提示。由 `app` 读取 `status()` 显示降级。`init` 返回错误时没有安装任何订阅器，应用在没有日志的情况下继续启动，并按[启动失败文件](#启动失败文件)留下记录。Windows 图形程序没有可见的 stderr，回退失败时的 stderr 提示不可见，可见的降级信号只有 `status()` 与启动失败文件。
- 仅在 SQLite 报告明确损坏、已停止对原库访问且取得跨进程排他恢复权限时，隔离主库及其 WAL 等伴随文件，保留一组恢复材料后新建库。权限、锁竞争、磁盘满和未来版本使用降级路径，保留原文件。恢复不完整时停止重建，报告具体安全错误类别。
- 日志字段仅记录[事件词表](#事件词表)允许的状态、ID、计数和耗时。第三方事件只保存已明确允许的诊断字段，其余事件采用固定消息和安全元数据。诊断包中的运行与系统信息由字段白名单生成，排除环境变量、原始用户路径和请求正文。
- panic hook 替换默认输出，不转发默认 hook。只记录无锁标志，避开 panic payload、动态回溯、历史日志、队列、可能被当前线程持有的任何锁和同步 IO。后台若仍可运行，从固定白名单（运行 ID、版本、OS、架构、后台观测时间）生成 `crash-<run_id>.txt` 并记录 `panic_observed_at`。写线程自身 panic、立即终止或文件系统不可用，都可能来不及保存标志；该路径是尽力记录。 [Rust panic hook](https://doc.rust-lang.org/std/panic/fn.set_hook.html)
- 写线程约每 30 秒更新本次运行的心跳。上次运行有正常结束记录时报告 `Clean`，有已持久化 panic 证据且无结束记录时报告 `PanicObserved`。两者都缺失且心跳超过 120 秒时仅报告 `SuspectedAbnormal`，时间缺失或未过期时报告 `Unknown`。休眠、进程挂起、共享库写入争用和系统时间变化都可能延迟心跳。推断结果不回写成已确认的退出事实，后续读取优先使用恢复后的心跳与强证据。已捕获的 panic 与后来的正常关闭可以同时存在。
- 本机多个进程分别分配 `run_id`，各有写线程，SQLite WAL 仍只允许一个写者在同一时刻提交。锁竞争进入有界等待与降级，不能作为损坏证据。 [SQLite WAL](https://www.sqlite.org/wal.html#concurrency)

### 诊断导出

导出由用户显式触发，输出固定在 `<日志目录>/exports/openflow-diagnostics-<id>/`。`exports/` 与导出目录以 0700 创建，导出目录独占创建，存在同名项时失败而不覆盖。调用方不能指定目的地，因此本模块不向日志目录之外写入（[迁移规范](../AGENTS.md#硬性约束)）。导出结果由 `app` 交给 `ui` 在文件管理器中显示。导出目录不计入 500 MB 容量统计，也不被保留清理删除。

| 项 | 规则 |
|---|---|
| 范围 | `ExportRange` 至少设置 `from`、`to`、`run` 之一，否则返回 `Export`。`from`、`to` 含边界，`run` 选定一次进程运行，三者同时给出时取交集。 |
| 记录上限 | `max_records` 默认 100,000，最大 1,000,000。范围内记录更多时保留最新的 `max_records` 条，仍按 id 升序写出，`DiagnosticsReport::truncated()` 为真。 |
| 流式写出 | 先取范围内当前最大行 ID 作为快照上界，再按 id 分页，每批至多 256 行，用短读事务取一批、写一批，内存只含一批记录。 |
| 取消 | `should_cancel` 在每一批之前和每个文件创建之前调用，返回 `true` 时清理本次创建的文件与目录并返回 `LogError::ExportCancelled`。清理前核对目录与文件身份，被替换的项原样保留。 |
| 进度 | 无进度流。`ui` 显示不确定进度，完成后显示 `record_count`。 |

### 启动失败文件

`init` 在安装订阅器之前失败时没有日志可查。`app` 在调用 `init` 之前经 `startup_directory` 解析一个固定的用户目录（见 [app](app.md#降级与失败)，只做路径计算，不做 IO），`init` 返回错误时调用 `record_startup_failure`，随后继续启动。

| 项 | 规则 |
|---|---|
| 位置 | `<directory>/openflow-startup-failure.txt`，只保留最近一次失败。`directory` 不存在时创建，权限 0700，文件权限 0600。 |
| 内容 | 固定五行 `key=value`：`version`（数字版本核心）、`os`、`arch`、`failure`（`LogError` 的固定英文描述）、`at`（UTC Unix 微秒）。不含路径、环境变量和底层错误文本。 |
| 写入 | 目标路径存在且不是链接数为 1 的普通文件时拒绝。先写同目录临时文件，再重命名替换。 |
| 失败 | 返回 `LogError::Directory`，调用方不重试，也不因此阻止启动。 |

## 契约（Contracts）

以下是公共接口与行为。构造器、访问器和实现步骤见 [施工单](../tasks/logging.md)。

### 对外提供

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

| 项 | 参数、返回值与约束 |
|---|---|
| `Secret<T>` | `Debug` 和 `Display` 只输出固定脱敏标记。业务代码仅在发送请求等需要原值的位置显式取值。 |
| `LogConfig` | 私有字段，由 `new` 构造。过滤规则的优先级见[过滤规则优先级](#过滤规则优先级)；保留 7 天，容量软阈值 500 MB，实时环容量默认 5000。`with_events` 可多次调用，词表累加。其他参数通过 builder 配置，文件容量阈值须大于 0。 |
| `LogEvents` | 一个 crate 的事件名与额外数值字段，见[事件词表](#事件词表)。`const fn` 构造，使各 crate 以 `pub const LOG_EVENTS` 发布。 |
| `init`、`LogGuard` | 工作线程或降级落点就绪后向进程注册订阅器。重复调用返回 `AlreadyInitialized`。词表非法返回 `InvalidEvents`。`log` 桥接注册冲突作为可见的部分降级，保留已安装的订阅器和正常写线程。返回错误时没有安装任何全局状态。`app` 持有 guard 至退出。 |
| `record_startup_failure` | 把一次启动失败写入[启动失败文件](#启动失败文件)，返回文件路径。不依赖 `init`，可在没有日志的进程里调用。失败返回 `Directory`。 |
| `set_filter`、`set_retention_days` | 修改进程内过滤和保留配置。非法输入返回类型化错误并保留旧值；`OPENFLOW_LOG` 生效时 `set_filter` 返回 `FilterPinned`。设置键与持久化由 `app` 定义并通过 `workspace` 写入，见 [app 数据格式](app.md#数据格式)。 |
| `set_gpu_backend` | 把当前运行的图形后端写入 `runs.gpu_backend`，只接受 `GpuBackend` 的三个值，随诊断包的 `runs.json` 导出。只在 `ui` 确定图形后端后调用一次，重复调用以最后一次为准。写线程不可用返回 `Worker`。 |
| `LogQuery`、`LogPage` | 查询参数通过 builder 设置可选起止时间（含边界）、最低级别、targets、任务 / 会话 / 项目 / 运行 ID、关键词、排序（默认最新优先）、页大小（默认 200，限 1 到 1000）和游标。游标是上一页最后一条记录的行 ID，按排序方向取更旧或更新的行，新写入的行不使已取的页重复或漏取。返回 `records` 与可空 `next_cursor`。SQLite 不可用时返回类型化错误。 |
| `LogRecord`、`SpanInfo` | 只读时间、级别、目标、消息、脱敏字段与 span、运行与任务标识等。实时记录的数据库行 ID 可以缺失，磁盘记录有行 ID。 |
| `LogStream` | `try_next` 无可读事件时返回 `None`；`next_timeout` 等待至有记录或到期。环覆盖的记录按订阅者独立计数，可用历史查询补取已落库部分。 |
| `LogStatus` | 只读运行 ID、按级别累计的入队丢弃数、写入失败数、`StorageFailure` 降级原因、`log` 桥接是否降级、回退文件是否失败、过滤规则来源、最近一次已完成维护报告及当前主库与 WAL 最近实测容量。调用返回内存快照。 |
| `StorageFailure` | 存储失败类别，不含路径或底层消息。`Directory` 对应 `LogError::Directory`，`Corrupt`、`Isolation` 对应 `Corrupt`，其余对应 `Database`。 |
| `MaintenanceReport` | 记录触发原因（`MaintenanceTrigger`）、耗时、到期与容量删除行数、维护前后可用的 DB / WAL 字节数（`FileSizes`，WAL 不存在记 0）、checkpoint 是否被阻止、回收的页数、是否仍超阈值与执行结果（`MaintenanceOutcome`：完成、部分回收、未回收或失败及 `StorageFailure`）。启动、周期和手动维护均更新最近报告。回收失败可返回报告，无法向 worker 提交维护请求时返回 `LogError::Worker`。 |
| `FlushOutcome` | `Written` 表示屏障之前已入队记录都已提交 SQLite，且该范围内无已知丢弃或写失败。`Degraded` 表示已确认屏障处理完毕或写线程不可用，屏障范围含回退、丢弃或写入失败。丢弃范围从本次运行开始计数。`TimedOut` 表示截止时屏障尚未确认，在途写入继续。 |
| `previous_run` 和 `PreviousRun` | 返回最近一次其他运行的只读 ID、起止时间、心跳、结束判断与 `panic_observed()`，附可空的已脱敏报告路径。`panic_observed()` 在记录过 panic 时为真，即使该次运行后来正常关闭、`exit()` 为 `Clean`，`ui` 据此仍提示上次运行期间记录到应用异常。可用记录缺失时返回 `None`，故障原因从 `status()` 查询。`previous_run()` 读取运行证据时可阻塞，仅在后台调用。 |
| `ExportRange`、`DiagnosticsReport` | 范围、上限、流式写出与取消规则见[诊断导出](#诊断导出)。返回导出目录、日志条数、是否被记录上限截断与生成文件。范围为空、与现有名称冲突或 IO 失败返回 `Export`，不覆盖现有文件；取消返回 `ExportCancelled`。 |
| `database_path` | 借用配置的主库路径，路径本身不表示数据库可查询。 |

跨 crate 数据结构保留私有字段，通过构造器或 builder 接收参数、访问器读取结果。v1 使用 `info_span!` 和 `Instrument`，宏再导出由下游编译验证。

### 需要的端口

无。配置目录由 `app` 传入，测试使用临时目录和可注入的时钟、写入与故障环境。

### 事件与错误

- `LogError`（`#[non_exhaustive]`）提供 `Directory`、`Database`、`Corrupt`、`InvalidFilter`、`InvalidRetention`、`InvalidSizeThreshold`、`InvalidEvents`、`FilterPinned`、`Export`、`ExportCancelled`、`Worker`、`AlreadyInitialized`。查询、导出、启动和维护的故障以类型区分，面向调用方的描述不携带原始路径、底层消息或内容。
- 丢弃、降级、维护和疑似异常状态由 `app` 转给 `ui`，`ui` 根据类型本地化。与写库相关的事件不会绕回订阅器。

### 数据格式

- 启动失败文件为 `<directory>/openflow-startup-failure.txt` 的五行 `key=value` 文本，见[启动失败文件](#启动失败文件)。
- SQLite 以 `application_id = 0x4f464c47` 标识本模块数据库，以 `user_version` 管理版本。标识不符或版本更新的数据库原样保留并报告不可读。旧版 `app.log` 无导入依赖。
- 诊断包 v1 是 `<日志目录>/exports/` 下独占新建的目录，包含 `logs.jsonl`、`runs.json`、`system.json` 及与筛选范围匹配的脱敏 `crash-*.txt`。`runs.json` 的 `gpu_backend` 只会是 `metal`、`vulkan`、`dx12` 或空。每种结构按白名单生成，只读取本模块创建的非符号链接文件。报告失败时只清理由本次导出创建的未完成文件。

### 并发与线程

- `LogHandle` 可跨线程共享。写连接由写线程持有，读查询和导出使用短读事务并在后台执行。查询、导出、`next_timeout`、维护、flush 与持有 guard 的正常关闭都不在 GPUI 前台线程等待。
- 日志方法与实时流无等待数据库的依赖。维护按有界批次推进，首阶段无公开进度流。诊断导出限定为用户选定的时间或运行范围，有记录上限，每批之间检查取消回调。

### 稳定性

保持稳定的错误与结果含义；新增状态用可扩展类型承载。工作区实现按本文契约和盘上格式交付。

## 对其他模块的要求

- 除 `types`、`logging` 自身与 `library/` 外使用再导出的日志宏。`library/` 可直接使用同一依赖来源的 `tracing`。
- 使用 `task_id`、`session_id` 关联执行链；`project_id` 使用不含本地路径的标识。密钥由 `Secret` 保存，任何级别都排除原始密钥和用户内容。
- 每个 crate 发布 `pub const LOG_EVENTS: LogEvents`，登记自己的全部事件名和额外数值字段，并在测试中对每个事件名与字段名断言语法合法。消息写作事件名本身（`info!(task_id = %id, "providers.task_started")`）。字段值用直接值或白名单文本字段的格式化值（如 `task_id = %id`）；`logging` 先做有界格式化再按固定形状校验。未登记的消息、非白名单字段的 `Debug`、自由格式消息和超长格式化值被丢弃。需要新的文本字段值时不要放宽白名单，改用事件名区分情形（`connectors.a2a_card_fetched`）。
- agent 的运行标识 `RunId` 以 `agent_run_id = %id` 记录。`run_id` 保留给本模块的进程运行，不得由调用方写入。
- 记录 `AppError` 时使用 `error.code`、`error.id`、`error.causes`：`error.code` 为 `<crate>.<name>` 形式，`error.id` 为 UUID，`error.causes` 为逗号分隔的至多 8 个错误码。点号字段名在 `tracing` 宏中写作 `"error.code" = value`，字段列表可用 `{ ... }` 包裹。不要记录 `external_message`，也不要把 `source` 的文本放入这些字段。
- `app` 在 GPUI 前初始化日志并持有 `LogGuard`。发起诊断导出与正常关闭时读取结果，`ui` 区分降级、超时、已观察到 panic 与疑似异常。
- `app` 在 `init` 之前把全部 crate 的 `LOG_EVENTS` 经 `LogConfig::with_events` 注入，把持久化的过滤规则与保留天数经 `with_filter`、`with_retention_days` 传入，设置键由 `app` 定义（[app 数据格式](app.md#数据格式)）。
- `init` 返回错误时，`app` 调用 `record_startup_failure`（目录为 `app` 的 `startup_directory`）并继续启动，应用状态记 `app.logging_unavailable`，`ui` 显示提示并提供打开该目录的入口。窗口出现之前的失败只能依靠启动失败文件。
- `set_filter` 返回 `FilterPinned` 时 `app` 不改写持久化的过滤设置，`ui` 按 `filter_source()` 禁用过滤设置并说明来自环境变量。
- 图形后端确定后 `app` 调用 `set_gpu_backend` 一次。
- 诊断导出在后台执行，`app` 提供取消回调，成功后把 `DiagnosticsReport::directory()` 交给 `ui` 显示在文件管理器中。

## 验收与测试

验收条件如下。测试在临时目录或子进程运行，使用人工构造的日志和密钥标记。

| 覆盖项 | 执行与通过条件 |
|---|---|
| 隐私 | 将合成密钥、项目路径和正文注入事件、span、第三方消息与 panic payload。在 SQLite、WAL、订阅、stderr、回退和导出里逐一查找，预期标记全部缺失。提供保留的状态和 ID 样本同时检查有用字段仍可查。 |
| 过期与容量 | 用时钟驱动 7 天保留和小时维护，制造仅 WAL 使合计越线的样本，验证维护结果反映实际行数与前后字节。长读事务阻碍 checkpoint 时报告部分回收或仍超阈值，释放读事务后再验证可回收字节，不因重复触发盲目删除。 |
| 丢弃与 flush | 暂停 writer、灌满两路队列并制造普通事件洪泛，核对高优先级容量保留、两级计数、恢复汇总与提交顺序。屏障覆盖在途事务和两条队列，合成提交、回退失败、放弃写入与超时，分别观察三个结果。 |
| 恢复与并发 | 在同机两进程并发查询、写入和维护，单独模拟 SQLite 锁、无权限、磁盘写失败、明确损坏与未来版本，确认原库及 WAL 按各分支保留。验证查询分页与多订阅者独立计数。 |
| panic 与心跳 | 独立测试二进制安装真实 hook，在持有日志相关锁时触发 panic，用父进程期限检出死锁，检查 payload 无输出。可存证时验证 panic 标记与脱敏报告。模拟正常退出、强行终止、休眠 / 暂停与心跳续期，区分确定证据、疑似和未知。 |
| 事件词表 | 登记的事件名与数值字段原样入库，未登记的消息变为 `log event`；crate 段与目标模块不符的事件名被替换；非法词表使 `init` 返回 `InvalidEvents`；`agent_run_id` 只接受 UUID；调用方写入的 `run_id` 被丢弃；`logging.delivery_losses` 的字段可查询。 |
| 过滤规则 | `OPENFLOW_LOG` 合法时高于 `with_filter`，且 `set_filter` 返回 `FilterPinned`；`OPENFLOW_LOG` 非法时 `init` 成功并报告 `EnvironmentRejected`；未设置时 `set_filter` 生效并保留旧值于非法输入。 |
| 诊断导出 | 导出目录只出现在 `<日志目录>/exports/` 下且权限为 0700；空范围、同名目录失败且不覆盖；`max_records` 截断保留最新记录并置 `truncated()`；取消回调在批间生效并清理本次文件、保留被替换的项；`to` 上界与 `run` 取交集。 |
| 启动失败文件 | 对不可用日志目录、非法保留天数调用 `init` 失败后，`record_startup_failure` 写出五行固定内容且不含路径；符号链接与多链接目标被拒绝；重复写入只保留最近一次。 |
| 初始化与平台 | 用独立进程覆盖全局订阅器、桥接注册冲突、动态过滤和非法设置。macOS、Windows、Linux 分别测试日志目录权限、文件被占用、WAL、回退文件失效时的 stderr 提示和退出期限。 |
| 性能 | Openflow 同机基线见 [迁移计划](../MIGRATION_PLAN.md#12-指标先测基线再定目标)。分别测试日志关闭、正常高频、队列饱和和写线程阻塞时的生产调用延迟、队列峰值与 GPUI 输入延迟；在 7 天留存数据上测关键词 `LIKE` 查询延迟；用接近 500 MB 容量阈值的日志库测诊断导出的耗时和峰值内存，据此确认记录上限默认值。macOS 15.8.3 / Intel Core i5-8259U / rustc 1.100.1 / debug 实测：关闭档 p99 0.092 µs；正常档 p99 32.4 µs、最大 18.9 ms；饱和档 p99 8.6 µs、最大 11.8 ms、丢弃 1,581,386 条；写线程阻塞档 p99 9.8 µs、flush 返回 `Degraded`。7 天 200 万行库：关键词 p95 437 ms、`project_id` 22 ms、`task_id` 180 ms。诊断导出（release）：`logs(run_id, id)` 索引前，1,075,000 行 / 483,095,904 字节库默认 100,000 条 67.19 s、上限 1,000,000 条 1,438.19 s；加索引后同一库分别 1.74 s、12.47 s，峰值 RSS 6.62–6.67 MiB，取消响应 0.31 s，导出前后原库字节不变；重建的 959,500 行 / 482,776,656 字节库上限导出全部 959,500 条 15.15 s。默认与最大上限保持 100,000 / 1,000,000。GPUI 输入延迟仍由 `app`/`ui` 联调测量。 |

## 待定问题

- **日志目录与权限（项目所有者决策）**：建议 macOS `~/Library/Logs/Openflow/`、Windows `%LOCALAPPDATA%\Openflow\logs`、Linux `$XDG_STATE_HOME/openflow/logs`。选定后验证仅授权用户可读的目录和文件权限。
- **项目标识**：如需从路径派生稳定 ID，由 `app` 评估本机盐与匿名导出行为。
