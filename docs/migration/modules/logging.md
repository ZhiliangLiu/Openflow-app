# `logging`

> 优先级：**P0，最先开发**　负责 agent：未分配　类型：业务 crate　位置：`crates/logging/`

## 职责

- 统一采集结构化日志与 span，接入第三方 `log` 事件，由后台线程批量写入本地 SQLite。
- 默认保留 7 天，按容量软阈值触发维护，提供分页查询、实时订阅、运行记录与诊断导出。
- 记录排队丢弃、写入降级、维护实际结果和疑似异常退出，让 `app` 能向用户说明日志可用程度。

## master 现状（不迁移，重新设计）

- `apps/desktop/src/bootstrap.ts`：`process.platform === "win32"` 分支包装五个 `console` 方法，以追加模式写工作目录的 `app.log`，请求权限为 `0o600`。保留先初始化日志、再加载桌面入口的顺序。旧 `app.log` 无轮转或脱敏，原样留在原位置。
- `apps/server/src/utils/media/debug.ts`：`runProviderSource` 限制调试记录数量和响应读取时长，并清洗配置密钥、请求头和 URL 查询参数。原生版延续有界采集与脱敏原则，供应商调试视图和脚本执行分别按 `ui`、`providers` 的契约处理。

## 边界（不做什么）

- `ui` 负责日志面板、运行提示和本地化。诊断导出由用户显式触发，模块只写本地文件。
- 各业务模块决定记录哪些结构化状态。内容安全从调用方开始，脱敏是第二道防线，规则见 [迁移规范](../AGENTS.md#logging)。
- 日志目录由 `app` 授权传入。日志库、伴随文件和诊断导出属于迁移规范单列的写入边界，项目、设置和素材仍由 `workspace` 管理。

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

### 保留与清理

- 默认保留 7 天，可设 1 到 90 天。启动与每小时检查保留期和文件容量，超阈值的写入批次可提前安排一次维护，合并重复请求。过期日志以最多 5000 行一批提交，过了保留期且没有日志引用的已结束运行可一并清理。
- **500 MB（500,000,000 字节）是触发清理的软阈值。** 统计 `logs.db` 与 `logs.db-wal` 的实际字节数，允许 WAL 文件不存在，此时记 0；其他测量失败计入结果。伴随的 `-shm`、隔离库、回退文件和导出目录分开管理。
- 超额后先尝试 checkpoint 与增量回收，必要时在每轮维护的时间与批次数预算内从最旧记录开始删除。80% 为回收目标。长读事务、仍在使用的页或 IO 错误可使文件保持偏大。记录被删行数分别归因于到期与容量，附维护前后主库与 WAL 字节数、checkpoint / 回收结果和是否仍超阈值。遇到 reader 阻止回收或容量连续无改善，本轮停止容量删行，稍后重试回收。 [SQLite WAL](https://www.sqlite.org/wal.html#avoiding_excessively_large_wal_files) · [SQLite PRAGMA](https://www.sqlite.org/pragma.html#pragma_wal_checkpoint)
- `fallback.log` 独立限制大小。正常清理仅作用于本模块管理的日志。隔离的损坏文件和导出目录保留原样，由明确的用户操作处理。

### 故障、隐私和运行恢复

- 收集、格式化与存储允许失败，不能递归使用同一日志订阅器报告自身故障。启动前验证配置。SQLite 打不开或运行时写失败时切换到有界脱敏文本回退，回退失败时记录丢失并在后台尽力发出固定的 stderr 提示。由 `app` 读取 `status()` 显示降级。日志启动失败时应用可在没有日志的情况下继续启动。
- 仅在 SQLite 报告明确损坏、已停止对原库访问且取得跨进程排他恢复权限时，隔离主库及其 WAL 等伴随文件，保留一组恢复材料后新建库。权限、锁竞争、磁盘满和未来版本使用降级路径，保留原文件。恢复不完整时停止重建，报告具体安全错误类别。
- 日志字段仅记录允许的状态、ID、计数和耗时。第三方事件只保存已明确允许的诊断字段，其余事件采用固定消息和安全元数据。诊断包中的运行与系统信息由字段白名单生成，排除环境变量、原始用户路径和请求正文。
- panic hook 替换默认输出，不转发默认 hook。只记录无锁标志，避开 panic payload、动态回溯、历史日志、队列、可能被当前线程持有的任何锁和同步 IO。后台若仍可运行，从固定白名单（运行 ID、版本、OS、架构、后台观测时间）生成 `crash-<run_id>.txt` 并记录 `panic_observed_at`。写线程自身 panic、立即终止或文件系统不可用，都可能来不及保存标志；该路径是尽力记录。 [Rust panic hook](https://doc.rust-lang.org/std/panic/fn.set_hook.html)
- 写线程约每 30 秒更新本次运行的心跳。上次运行有正常结束记录时报告 `Clean`，有已持久化 panic 证据且无结束记录时报告 `PanicObserved`。两者都缺失且心跳超过 120 秒时仅报告 `SuspectedAbnormal`，时间缺失或未过期时报告 `Unknown`。休眠、进程挂起、共享库写入争用和系统时间变化都可能延迟心跳。推断结果不回写成已确认的退出事实，后续读取优先使用恢复后的心跳与强证据。已捕获的 panic 与后来的正常关闭可以同时存在。
- 本机多个进程分别分配 `run_id`，各有写线程，SQLite WAL 仍只允许一个写者在同一时刻提交。锁竞争进入有界等待与降级，不能作为损坏证据。 [SQLite WAL](https://www.sqlite.org/wal.html#concurrency)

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
    pub fn export_diagnostics(&self, range: ExportRange, destination: &Path)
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

impl PreviousRun {
    pub fn exit(&self) -> RunExit;
}
```

| 项 | 参数、返回值与约束 |
|---|---|
| `Secret<T>` | `Debug` 和 `Display` 只输出固定脱敏标记。业务代码仅在发送请求等需要原值的位置显式取值。 |
| `LogConfig` | 私有字段。由 `LogConfig::new(directory: impl Into<PathBuf>, app_version: impl Into<String>) -> Self` 构造。过滤规则默认发行 `info`、开发 `debug`，非空 `OPENFLOW_LOG` 优先；保留 7 天，容量软阈值 500 MB，实时环容量默认 5000。其他参数通过 builder 配置，文件容量阈值须大于 0。 |
| `init`、`LogGuard` | 工作线程或降级落点就绪后向进程注册订阅器。重复调用返回 `AlreadyInitialized`。`log` 桥接注册冲突作为可见的部分降级，保留已安装的订阅器和正常写线程。`app` 持有 guard 至退出。 |
| `set_filter`、`set_retention_days` | 修改进程内过滤和保留配置。非法输入返回类型化错误并保留旧值，保留设置由 `app` 通过 `workspace` 持久化。 |
| `LogQuery`、`LogPage` | 查询参数通过 builder 设置可选起止时间、级别、targets、任务 / 会话 / 运行 ID、关键词、排序、页大小（1 到 1000）和游标。返回 `records` 与可空 `next_cursor`。SQLite 不可用时返回类型化错误。 |
| `LogRecord`、`SpanInfo` | 只读时间、级别、目标、消息、脱敏字段与 span、运行与任务标识等。实时记录的数据库行 ID 可以缺失，磁盘记录有行 ID。 |
| `LogStream` | `try_next` 无可读事件时返回 `None`；`next_timeout` 等待至有记录或到期。环覆盖的记录按订阅者独立计数，可用历史查询补取已落库部分。 |
| `LogStatus` | 只读运行 ID、按级别累计的入队丢弃数、写入失败数、类型化降级原因、最近一次已完成维护报告及当前主库与 WAL 最近实测容量。调用返回内存快照。 |
| `MaintenanceReport` | 记录触发原因、耗时、到期与容量删除行数、维护前后可用的 DB / WAL 字节数与已知执行结果（完成、部分回收、未回收或失败及原因）。启动、周期和手动维护均更新最近报告。回收失败可返回报告，无法向 worker 提交维护请求时返回 `LogError::Worker`。 |
| `FlushOutcome` | `Written` 表示屏障之前已入队记录都已提交 SQLite，且该范围内无已知丢弃或写失败。`Degraded` 表示已确认屏障处理完毕或写线程不可用，屏障范围含回退、丢弃或写入失败。丢弃范围从本次运行开始计数。`TimedOut` 表示截止时屏障尚未确认，在途写入继续。 |
| `previous_run` 和 `PreviousRun` | 返回最近一次其他运行的只读 ID、起止时间、心跳与结束判断，附可空的已脱敏报告路径。可用记录缺失时返回 `None`，故障原因从 `status()` 查询。`previous_run()` 读取运行证据时可阻塞，仅在后台调用。 |
| `ExportRange`、`DiagnosticsReport` | 筛选起始时间或运行 ID，导出到用户指定目录下新建的子目录，返回路径、日志条数与生成文件。与现有名称冲突或 IO 失败返回 `Export`，不覆盖现有文件。 |
| `database_path` | 借用配置的主库路径，路径本身不表示数据库可查询。 |

跨 crate 数据结构保留私有字段，通过构造器或 builder 接收参数、访问器读取结果。v1 使用 `info_span!` 和 `Instrument`，宏再导出由下游编译验证。

### 需要的端口

无。配置目录由 `app` 传入，测试使用临时目录和可注入的时钟、写入与故障环境。

### 事件与错误

- `LogError`（`#[non_exhaustive]`）提供 `Directory`、`Database`、`Corrupt`、`InvalidFilter`、`InvalidRetention`、`InvalidSizeThreshold`、`Export`、`Worker`、`AlreadyInitialized`。查询、导出、启动和维护的故障以类型区分，面向调用方的描述不携带原始路径、底层消息或内容。
- 丢弃、降级、维护和疑似异常状态由 `app` 转给 `ui`，`ui` 根据类型本地化。与写库相关的事件不会绕回订阅器。

### 数据格式

- SQLite 以 `application_id = 0x4f464c47` 标识本模块数据库，以 `user_version` 管理版本。标识不符或版本更新的数据库原样保留并报告不可读。旧版 `app.log` 无导入依赖。
- 诊断包 v1 为独占新建目录，包含 `logs.jsonl`、`runs.json`、`system.json` 及与筛选范围匹配的脱敏 `crash-*.txt`。每种结构按白名单生成，只读取本模块创建的非符号链接文件。报告失败时只清理由本次导出创建的未完成文件。

### 并发与线程

- `LogHandle` 可跨线程共享。写连接由写线程持有，读查询和导出使用短读事务并在后台执行。查询、导出、`next_timeout`、维护、flush 与持有 guard 的正常关闭都不在 GPUI 前台线程等待。
- 日志方法与实时流无等待数据库的依赖。维护按有界批次推进，首阶段无公开进度流。诊断导出限定为用户选定的时间或运行范围。确定该接口前用接近容量阈值的样本测耗时与内存，再决定是否需要导出取消和进度。

### 稳定性

保持稳定的错误与结果含义；新增状态用可扩展类型承载。工作区实现按本文契约和盘上格式交付。

## 对其他模块的要求

- 除 `types`、`logging` 自身与 `library/` 外使用再导出的日志宏。`library/` 可直接使用同一依赖来源的 `tracing`。
- 使用 `task_id`、`session_id` 关联执行链；`project_id` 使用不含本地路径的标识。密钥由 `Secret` 保存，任何级别都排除原始密钥和用户内容。
- 字段值用直接值或白名单文本字段的格式化值（如 `task_id = %id`）；`logging` 先做有界格式化再按固定形状校验。非白名单字段的 `Debug`、自由格式消息和超长格式化值被丢弃，固定事件名用 `message = "..."` 的允许值。
- 记录 `AppError` 时使用 `error.code`、`error.id`、`error.causes`：`error.code` 为 `<crate>.<name>` 形式，`error.id` 为 UUID，`error.causes` 为逗号分隔的至多 8 个错误码。点号字段名在 `tracing` 宏中写作 `"error.code" = value`，字段列表可用 `{ ... }` 包裹。不要记录 `external_message`，也不要把 `source` 的文本放入这些字段。
- `app` 在 GPUI 前初始化日志并持有 `LogGuard`。发起诊断导出与正常关闭时读取结果，`ui` 区分降级、超时、已观察到 panic 与疑似异常。

## 验收与测试

验收条件如下。测试在临时目录或子进程运行，使用人工构造的日志和密钥标记。

| 覆盖项 | 执行与通过条件 |
|---|---|
| 隐私 | 将合成密钥、项目路径和正文注入事件、span、第三方消息与 panic payload。在 SQLite、WAL、订阅、stderr、回退和导出里逐一查找，预期标记全部缺失。提供保留的状态和 ID 样本同时检查有用字段仍可查。 |
| 过期与容量 | 用时钟驱动 7 天保留和小时维护，制造仅 WAL 使合计越线的样本，验证维护结果反映实际行数与前后字节。长读事务阻碍 checkpoint 时报告部分回收或仍超阈值，释放读事务后再验证可回收字节，不因重复触发盲目删除。 |
| 丢弃与 flush | 暂停 writer、灌满两路队列并制造普通事件洪泛，核对高优先级容量保留、两级计数、恢复汇总与提交顺序。屏障覆盖在途事务和两条队列，合成提交、回退失败、放弃写入与超时，分别观察三个结果。 |
| 恢复与并发 | 在同机两进程并发查询、写入和维护，单独模拟 SQLite 锁、无权限、磁盘写失败、明确损坏与未来版本，确认原库及 WAL 按各分支保留。验证查询分页与多订阅者独立计数。 |
| panic 与心跳 | 独立测试二进制安装真实 hook，在持有日志相关锁时触发 panic，用父进程期限检出死锁，检查 payload 无输出。可存证时验证 panic 标记与脱敏报告。模拟正常退出、强行终止、休眠 / 暂停与心跳续期，区分确定证据、疑似和未知。 |
| 初始化与平台 | 用独立进程覆盖全局订阅器、桥接注册冲突、动态过滤和非法设置。macOS、Windows、Linux 分别测试日志目录权限、文件被占用、WAL、回退文件失效时的 stderr 提示和退出期限。 |
| 性能 | Openflow 同机基线见 [迁移计划](../MIGRATION_PLAN.md#12-指标先测基线再定目标)。分别测试日志关闭、正常高频、队列饱和和慢磁盘时的生产调用延迟、队列峰值与 GPUI 输入延迟。 |

## 待定问题

- **日志目录与权限（项目所有者决策）**：建议 macOS `~/Library/Logs/Openflow/`、Windows `%LOCALAPPDATA%\Openflow\logs`、Linux `$XDG_STATE_HOME/openflow/logs`。选定后验证仅授权用户可读的目录和文件权限。
- **诊断导出**：先测目录版的耗时与峰值内存，再决定是否需要压缩及独立任务进度与取消。
- **项目标识**：如需从路径派生稳定 ID，由 `app` 评估本机盐与匿名导出行为。
- **关键词查询**：先测 7 天留存数据上的 `LIKE`，超出查询预算再评估 FTS5。
