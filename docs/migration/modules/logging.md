# `logging`

> 状态：契约草案（与 [`../tasks/logging.md`](../tasks/logging.md) 的参考实现一致，待评审冻结）　优先级：**P0，最先开发**　负责 agent：未分配　类型：业务 crate　位置：`crates/logging/`

## 职责

整个应用唯一的日志与诊断基础设施。**日志存进本地 SQLite，默认保留 7 天，过期自动删除。** 除 `types` 和 `library/` 外，所有 crate 都依赖本模块，通过它输出日志。

- **统一入口**：本模块重新导出 `tracing` 的宏与 span 能力，各模块只写 `logging::info!(...)`，不直接依赖 `tracing`。版本和策略由本模块统一。
- **采集**：安装全局 `tracing` 订阅器，同时接管使用 `log` crate 的第三方依赖的输出。作为 `main` 的第一件事初始化，早于 GPUI。
- **存储**：后台写线程批量写入 SQLite（WAL 模式），UI 线程永不因日志 IO 阻塞。
- **保留**：默认 7 天，启动时与每小时清理过期记录；另有总量上限作为兜底。
- **查询**：按时间、级别、模块、任务 / 会话、关键字分页查询，供 UI 日志面板与诊断使用；另有实时订阅。
- **过滤**：默认级别（发行版 `info`，开发版 `debug`），支持按 crate 的指令（如 `agent=debug,media=trace`），设置或环境变量 `OPENFLOW_LOG` 可指定，运行时可改。
- **脱敏**：写入前清洗密钥类字段，并提供 `Secret<T>` 包装类型。
- **运行与崩溃记录**：每次启动记录一条运行信息；panic 与异常退出可在下次启动时被发现。
- **诊断包**：导出脱敏后的日志与运行信息，供用户提交问题。

## master 现状（新版不迁移，是重新设计）

- `apps/desktop/src/bootstrap.ts`：只在 Windows 上把 `console.log/info/warn/error/debug` 追加写入工作目录下的 `app.log`。无分级、无轮转、无脱敏、无保留策略，写入失败只打印到控制台。有一点值得保留：日志先于其余依赖初始化，"依赖加载异常也能留下完整错误"。新版同样保证日志第一个初始化。
- `apps/server/src/app.ts`：`morgan("dev")` 的 HTTP 访问日志，随 HTTP 层一起去掉。
- 供应商调试面板（`apps/server/src/utils/media/debug.ts`、`routes/providers/debug/`、`apps/web/src/components/settings/panels/developer/`）：现有的"开发者调试"入口，新版日志面板可以与之整合。

## 边界（不做什么）

- 不上传日志，不做联网遥测或崩溃上报；诊断包只导出到用户指定的位置。
- 不做界面：日志面板的渲染在 `ui`，本模块只提供查询、订阅与导出。
- 不决定各模块该记什么，规则见 [`../AGENTS.md`](../AGENTS.md) 的 Logging 一节。本模块只提供脱敏机制，不替调用方判断哪些内容是用户内容。
- 不依赖任何内部 crate（包括 `types`），需要的类型自己定义。
- 不负责 `library/` 包：它们不能依赖本模块，直接使用 `tracing` 输出，事件同样会被本模块的订阅器采集。
- 日志库文件不是用户项目数据，写入不经过 `workspace`（`AGENTS.md` 已写明这条例外）。

## 允许的依赖

内部：无。第三方（均需按 `MIGRATION_PLAN.md` §3 的原则在引入前复核，2026-12 数据）：

| 用途 | 选型 | 说明 |
|---|---|---|
| 日志门面与订阅器 | `tracing`、`tracing-subscriber`（`tracing-log` 桥接 `log`） | tokio-rs 维护，`tracing` 约 7.1k★，Rust 异步程序的事实标准 |
| SQLite | **`rusqlite`**（`bundled` 特性，自带 SQLite，不依赖系统库） | 约 4.6k★，约 1.8 亿下载，最近仍在更新，同步 API，适合"专用写线程批量落库"。`sqlx`（约 17.8k★）是异步、依赖更重，这里不需要 |
| 写线程队列 | 标准库 `Mutex` + `VecDeque` + `Condvar`（两条有界队列） | 需要分级丢弃与 flush 计数，`mpsc` 不够用，不引入 `crossbeam-channel` |
| 序列化 | `serde`、`serde_json`、`thiserror` | 字段与 span 存为 JSON；错误类型 |
| 诊断包压缩 | v1 不压缩，导出为目录 | 是否改 zip 待定 |

`bundled` 会编译 SQLite 的 C 代码，构建机需要 C 编译器。纯 Rust 的 SQLite 重写（如 `turso`）未评估稳定性，暂不采用。

依赖规则见 [`../AGENTS.md`](../AGENTS.md)。

## 存储设计

一个 SQLite 文件：`<日志目录>/logs.db`，日志目录由 `app` 传入（见"待定问题"）。打开时设置：`journal_mode=WAL`、`synchronous=NORMAL`、`busy_timeout`、`auto_vacuum=INCREMENTAL`，用 `PRAGMA user_version` 管理版本迁移。

```sql
CREATE TABLE runs (               -- 每次启动一条
  run_id      TEXT PRIMARY KEY,   -- 随机 ID，进程内唯一标识本次运行
  started_at  INTEGER NOT NULL,   -- Unix 微秒，UTC
  ended_at    INTEGER,            -- 正常退出时写入；NULL 表示异常退出或仍在运行
  exit_kind   TEXT,               -- clean | panic | crashed（下次启动时判定为异常退出）| NULL（仍在运行）
  heartbeat   INTEGER NOT NULL,   -- Unix 微秒，写线程每 30 秒更新，用于判断进程是否还活着
  version     TEXT NOT NULL,
  os          TEXT NOT NULL,
  arch        TEXT NOT NULL,
  gpu_backend TEXT                -- GPUI / wgpu 实际使用的后端；v1 暂不写入，保留列
);

CREATE TABLE logs (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  ts          INTEGER NOT NULL,   -- Unix 微秒，UTC
  level       INTEGER NOT NULL,   -- 1 error, 2 warn, 3 info, 4 debug, 5 trace
  target      TEXT NOT NULL,      -- 默认是 crate 名
  message     TEXT NOT NULL,
  fields      TEXT NOT NULL,      -- JSON 数组 [[名, 值], ...]，已脱敏
  spans       TEXT NOT NULL,      -- JSON 数组：外层到内层的 {name, fields}
  run_id      TEXT NOT NULL REFERENCES runs(run_id),
  task_id     TEXT,               -- 从字段 / span 中提升，便于过滤
  session_id  TEXT,
  project_id  TEXT,               -- 调用方传入的项目标识（应为哈希，不是路径）；本模块不做哈希
  thread      TEXT,
  file        TEXT,
  line        INTEGER
);
CREATE INDEX logs_ts          ON logs(ts);
CREATE INDEX logs_level_ts    ON logs(level, ts);
CREATE INDEX logs_target_ts   ON logs(target, ts);
CREATE INDEX logs_task        ON logs(task_id)    WHERE task_id    IS NOT NULL;
CREATE INDEX logs_session     ON logs(session_id) WHERE session_id IS NOT NULL;
CREATE INDEX logs_run         ON logs(run_id);
```

- `task_id`、`session_id`、`project_id` 是约定的字段名：事件或其所在 span 带有同名字段时，写入时自动提升为列。项目路径含用户目录信息，不记录，只记哈希。
- 关键字搜索先用 `LIKE`；日志量大到不够用再评估 FTS5。
- 7 天保留按 `ts` 删除；`runs` 中不再被任何日志引用且已结束的记录一并清理。

## 写入路径

```
 tracing 事件 ──▶ Layer（脱敏、提升字段）──▶ 有界队列 ──▶ 写线程（批量事务）──▶ SQLite
                         │
                         └──▶ 内存环形缓冲（最近 N 条）──▶ 实时订阅（UI 日志面板）
                         └──▶ stderr（仅开发；由脱敏后的记录生成的文本行，不经过未脱敏的格式化层）
```

- 写线程每约 50 ms 取走队列中的全部记录，按每批最多 500 条在单个事务内写入，事务内复用预编译语句。
- **队列满时绝不阻塞调用方**：`error` 与 `warn` 走独立的有界队列，不会被 `debug` / `trace` 洪泛挤掉；其余级别满则丢弃并计数。写线程恢复后补写一条 `warn` 记录丢弃数。
- 退出时 `LogGuard` 的 drop 负责排空队列并写入 `runs.ended_at`；最多等待 3 秒，超时则放弃剩余内容并标记降级。
- 被关闭的级别在订阅器之前就被过滤，不分配、不格式化。

## 保留与清理

- **默认保留 7 天**，可在设置中调整（范围 1 到 90 天，越界返回 `LogError::InvalidRetention`，不改变当前设置）。
- 启动时清理一次，之后每小时清理一次。每批最多删 5000 行并分批提交，避免长时间持锁；清理后执行 `incremental_vacuum` 回收空间。
- **总量兜底**：数据库超过上限（默认 500 MB，可调）时，从最旧的记录开始删除，直到回到上限的 80%。防止 `trace` 级别开启后塞满磁盘。上限数值见"待定问题"。
- 清理只作用于本地日志库，不涉及用户项目数据。

## 故障与降级

日志本身出故障不能让应用起不来，也不能静默丢失。

- **启动早期**：`init` 先打开数据库、再安装订阅器，因此安装之前没有事件需要缓存；`init` 之前的输出不属于本模块。
- **数据库无法打开或已损坏**：把损坏文件改名为 `logs.db.corrupt-<时间>` 并新建；仍失败则降级为 stderr 加一个纯文本回退文件 `fallback.log`（追加写，限制大小）。降级原因通过 `LogHandle` 暴露，由 `app` 通知 `ui`。
- **多个进程同时运行**（例如协议唤起启动了第二个进程）：WAL 加 `busy_timeout` 允许并发写入；`run_id` 区分各进程。
- **panic hook**：panic 时同步尝试刷新队列（有超时），并写一份纯文本 `crash-<run_id>.txt`（panic 信息、回溯、最近的内存缓冲日志），数据库不可用时这份文件仍然存在；`runs.exit_kind` 标记为 `panic`。
- **原生崩溃（段错误等）无法捕获**：下次启动时，上一次的 `runs.ended_at` 为 `NULL` 且 `heartbeat` 已超过 120 秒未更新，就视为"可能异常退出"（并标记为 `crashed`），通过 `previous_run()` 通知 `app`。

## 契约（Contracts）

状态：**草案，未冻结**。先与 `app` 一起评审，冻结后才能开始实现。以下是待评审的形状，不是最终接口。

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
    pub fn new(directory: impl Into<PathBuf>, app_version: impl Into<String>) -> Self;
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
    pub fn flush(&self, timeout: Duration) -> bool;
    pub fn run_maintenance(&self) -> bool;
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
pub struct LogQuery {
    pub from: Option<SystemTime>, pub to: Option<SystemTime>,
    pub min_level: Level,
    pub targets: Vec<String>,
    pub task_id: Option<String>, pub session_id: Option<String>, pub run_id: Option<String>,
    pub text: Option<String>,
    pub cursor: Option<i64>, pub newest_first: bool, pub limit: u32,
}

pub struct LogRecord {
    pub id: i64, pub time: SystemTime, pub level: Level, pub target: String,
    pub message: String, pub fields: Vec<(String, String)>, pub spans: Vec<SpanInfo>,
    pub run_id: String, pub task_id: Option<String>, pub session_id: Option<String>,
}

pub struct LogPage { pub records: Vec<LogRecord>, pub next_cursor: Option<i64> }
pub struct LogStatus {
    pub run_id: String, pub dropped_events: u64, pub degraded: Option<String>,
    pub last_error: Option<String>, pub database_bytes: u64,
}
pub struct PreviousRun {
    pub run_id: String, pub started_at: SystemTime, pub ended_at: Option<SystemTime>,
    pub exit_kind: Option<String>, pub abnormal: bool, pub crash_report: Option<PathBuf>,
}
#[non_exhaustive]
pub struct ExportRange { pub since: Option<SystemTime>, pub run_id: Option<String> }
pub struct DiagnosticsReport { pub directory: PathBuf, pub record_count: u64, pub files: Vec<PathBuf> }
pub struct SpanInfo { pub name: String, pub fields: Vec<(String, String)> }
```

`#[instrument]` 没有重新导出，v1 用 `info_span!` 与 `Instrument`；下游宏展开需要在 `app` 的施工单里加测试验证。`init` 在进程内只能成功一次，第二次返回 `LogError::AlreadyInitialized`。`LogGuard` 必须持有到进程退出。完整字段、默认值与行为见 [`../tasks/logging.md`](../tasks/logging.md) 第 7 节。

### 需要的端口

无。

### 事件与错误

- `LogError`（`#[non_exhaustive]`）：`Directory`、`Database`、`Corrupt`、`InvalidFilter`、`InvalidRetention`、`Export`、`Worker`、`AlreadyInitialized`，不含界面文案。
- 数据库无法打开或损坏时 `init` 仍返回 `Ok`：先改名重建，再不行就降级到 `fallback.log`，原因在 `status().degraded` 中，此时 `query` 返回 `LogError::Database`。日志目录无法创建、过滤规则非法、保留天数越界时 `init` 返回 `Err`，`app` 应改用默认配置重试或在无日志模式下继续启动。

### 数据格式

- 数据库：见"存储设计"，版本由 `PRAGMA user_version` 记录，升级只做向前迁移。
- 诊断包：v1 为目录 `diagnostics-<秒>/`，内含 `logs.jsonl`（脱敏）、`runs.json`、`system.json`、各次 `crash-*.txt`（脱敏）；是否改 zip 见待定问题。

## 对其他模块的要求

- 所有 crate（`types` 与 `library/` 除外）在 `Cargo.toml` 中依赖 `logging`，只用它重新导出的宏输出日志。
- 约定字段名：`task_id`、`session_id`，其值来自 `types` 的 ID 类型的 `Display`；项目用哈希而非路径。
- 密钥使用 `logging::Secret` 包装。
- 日志规则（级别含义、禁止记录的内容、span 用法）见 `../AGENTS.md`。

## 验收与测试

`cargo test -p logging`，不依赖其他业务模块，数据库放临时目录：

- **脱敏**：按字段名、按取值模式、嵌套字段、span 字段、`Secret` 包装；固定样本里的密钥不得出现在数据库、stderr、内存缓冲、回退文件和诊断包的任何一处。
- **保留**：伪造时间戳后验证 7 天以外的记录被删除、范围内的保留；分批删除不长时间持锁；`incremental_vacuum` 后文件缩小。
- **总量兜底**：超过上限后从最旧开始删到 80%。
- **非阻塞**：高频 `debug` 洪泛下调用方不被阻塞；`error` / `warn` 不被挤掉；丢弃数被正确计数并补写。
- **批量写入**：崩溃前已提交的记录不丢，批内崩溃只丢未提交部分（事务保证；未单独测试）。
- **降级**：目录不可写、数据库损坏（人为写坏文件）、无法建库时应用仍能启动，原因可读，损坏文件被改名保留。
- **panic hook**：崩溃文本包含 panic 信息、回溯和最近日志；`exit_kind=panic`；下次启动 `previous_run()` 能发现。
- **异常退出检测**：模拟 `ended_at` 为 NULL 的上一次运行。
- **查询**：各过滤条件组合、keyset 分页稳定、查询期间并发写入不影响结果。
- **实时订阅**：环形缓冲有界，多个订阅者互不影响。
- **运行时改过滤与保留天数**：立即生效；非法值返回错误且不改变当前设置。
- **迁移**：低版本数据库升级、高版本数据库（未来版本写的）拒绝打开并降级。
- **多进程**：两个进程同时写同一个库，互不丢失（v1 未覆盖，列为缺口）。
- **开销**：被关闭的级别不分配、不格式化。
- 三个平台上的路径、文件锁与 WAL 行为（Windows 下杀毒软件或资源管理器占用时仍可写）：需要在各平台手动或 CI 验证，v1 只在开发机上跑过。

已知未覆盖项（与 `../tasks/logging.md` 第 10 节一致）：多进程并发写、查询期间并发写入、低版本库升级、span 字段里的密钥脱敏、`incremental_vacuum` 后文件缩小、`gpu_backend` 写入、全局 `init` 流程与真实 panic 钩子。

## 待定问题

- **日志目录**：建议 macOS `~/Library/Logs/Openflow/`，Windows `%LOCALAPPDATA%\Openflow\logs`，Linux `$XDG_STATE_HOME/openflow/logs`，需与 `workspace` 的数据目录决策一起确认。
- **总量上限默认值**：暂定 500 MB，是否合适。
- **`#[instrument]` 的重新导出**：能否经本模块正常展开，冻结契约前验证。
- **`project_id` 哈希**：用什么算法与盐，保证同一项目稳定、又不能反推路径。
- **崩溃提示的交互**：由 `app` 与 `ui` 决定，本模块只提供 `previous_run()`。
- **诊断包格式**：目前是目录，是否需要 zip 及选哪个库。
- **文件权限**：旧版 `app.log` 为 `0o600`（仅 Windows 启用）。新版没有显式设置 `logs.db`、`fallback.log`、崩溃报告的权限。
- **FTS5**：关键字搜索在 7 天数据量下是否需要。
