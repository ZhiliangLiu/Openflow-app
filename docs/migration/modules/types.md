# `types`

> 优先级：P0（与 `logging` 同批验证）　负责 agent：未分配　类型：业务 crate　位置：`crates/types/`

## 职责

整个工作区共享的极小契约，让互不依赖的模块能用同一套"词"交换数据。**只放数据形状，不放行为。**

- **标识符**：任务、会话、运行的 ID 新类型，需要写入交换或持久化格式时按字符串编码。
- **任务协议**：长任务统一的事件（进度、完成、失败、取消、中断、结果未知）与终态，所有模块的长任务都按这一形状返回，`ui` 因此能用同一套进度与取消组件。
- **取消令牌**：协作式取消的统一句柄，跨 crate 传递。
- **通用错误**：`AppError` 是越过模块边界后到达 `ui`、任务事件、持久化检查点或插件的唯一错误形态。它携带稳定错误码、可重试标记、本地化参数、可序列化的原因码链和用于关联日志的错误编号。各 crate 内部仍使用自己的类型化错误枚举，在边界处转换为 `AppError`。

## master 参考

无直接对应，旧版任务与事件散落在各处，各用各的形状。读它们是为了知道新协议要覆盖哪些状态：

- `apps/server/src/utils/media/tasks.ts`：`TaskRecord`、`status`、`cancel` 的媒体任务状态 `running | interrupted | succeeded | failed | cancelled`，取消通过 `AbortController`，按 `taskId` 轮询状态。要保留：`interrupted`（上次执行中断，可恢复）结束当次执行，任务记录可另起恢复；取消幂等。要丢弃：扣费状态（`chargeStatus`、`held`）和多租户身份（`AuthIdentity`）。
- `apps/server/src/utils/localModel/events.ts`：模型变更的进度推送（`id` 加可选 `progress`），用 `AbortSignal` 结束订阅。
- `apps/server/src/agent/runtime/types.ts`：`AgentEvent` 的联合类型，其中 `done`、`error`、`accepted` 对应通用的终态与确认事件。`agent` 自己的事件留在 `agent`，不进入 `types`。

## 边界（不做什么）

- 不放业务类型：画布节点、消息、供应商配置各自留在所属 crate，需要共享时先走端口，由 `app` 转换。
- 不放行为：没有任务调度、重试、超时；任务如何执行由各模块决定。
- 不放界面文案，也不放 GPUI 类型。`AppError` 不携带本地化句子，唯一的自由文本是来自外部、无法本地化的 `ExternalMessage`。
- 不集中登记错误码：每个业务 crate 在自己的 crate 里以 `pub const` 定义其错误码，本 crate 只提供类型。
- 不依赖任何内部 crate，包括 `logging`（日志本身依赖本 crate 之外的一切，所以本 crate 不打日志）。

## 允许的依赖

内部：无。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 序列化 | `serde`（`derive`） | 标识符与 `AppError` 的稳定线上形状 |
| 任务与错误标识 | `uuid`（v4） | 新任务和新错误的随机 ID，与旧媒体任务 ID 形状一致 |
| 错误派生 | `thiserror` | `IdentifierError`、`ErrorCodeError` 与 `AppError` 的 `std::error::Error` 实现 |
| 测试 | `serde_json`、`insta`（`json`、`redactions`），仅 `dev-dependencies` | 线上形状往返与快照，`redactions` 屏蔽随机的 `id` |
| 取消令牌 | `tokio-util`（`rt` 提供 `CancellationToken`） | 支持子令牌与异步等待。类型本身不创建运行时 |

依赖规则见 [`../AGENTS.md`](../AGENTS.md)。

## 契约（Contracts）

### 对外提供

```rust
pub struct TaskId(String);
pub struct SessionId(String);
pub struct RunId(String);

impl TaskId {
    pub fn new() -> Self;
    pub fn parse(text: &str) -> Result<Self, IdentifierError>;
    pub fn as_str(&self) -> &str;
}

pub use tokio_util::sync::CancellationToken;

pub struct TaskProgress { }
impl TaskProgress {
    pub fn new(task_id: TaskId) -> Self;
}

#[non_exhaustive]
pub enum TaskEvent<Output> {
    Started { task_id: TaskId },
    Progress(TaskProgress),
    Succeeded { task_id: TaskId, output: Output },
    Failed { task_id: TaskId, error: AppError },
    ResultUnknown { task_id: TaskId, error: AppError },
    Cancelled { task_id: TaskId },
    Interrupted { task_id: TaskId },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ErrorCode(Cow<'static, str>);
impl ErrorCode {
    pub const fn from_static(value: &'static str) -> Self;
    pub fn parse(text: &str) -> Result<Self, ErrorCodeError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ErrorId(String);
impl ErrorId {
    pub fn new() -> Self;
    pub fn parse(text: &str) -> Result<Self, IdentifierError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ParamValue {
    Text(String),
    Integer(i64),
    Bool(bool),
}

pub struct ExternalMessage(String);
impl ExternalMessage {
    pub fn new(text: &str) -> Self;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone)]
pub struct AppError { }
impl AppError {
    pub fn new(code: ErrorCode) -> Self;
    pub fn builder(code: ErrorCode) -> AppErrorBuilder;
    pub fn id(&self) -> &ErrorId;
    pub fn code(&self) -> &ErrorCode;
    pub fn retryable(&self) -> bool;
    pub fn params(&self) -> &BTreeMap<String, ParamValue>;
    pub fn external_message(&self) -> Option<&ExternalMessage>;
    pub fn causes(&self) -> &[ErrorCode];
}
impl std::error::Error for AppError {}

pub struct AppErrorBuilder { }
impl AppErrorBuilder {
    pub fn retryable(self, retryable: bool) -> Self;
    pub fn param(self, key: &str, value: ParamValue) -> Self;
    pub fn external_message(self, text: &str) -> Self;
    pub fn cause(self, code: ErrorCode) -> Self;
    pub fn source(self, source: impl std::error::Error + Send + Sync + 'static) -> Self;
    pub fn build(self) -> AppError;
}
```

- `TaskId`、`SessionId`、`RunId` 的字符串形式：新 `TaskId` 用 UUID v4 小写，读取时兼容旧媒体任务使用的 UUID。按会话格式保存的 `SessionId` 保留旧标识，文件名的校验与到存储路径的映射由 `agent`、`workspace` 负责。`Display`、`Serialize` 都输出内部字符串，保证和旧数据兼容。
- `TaskProgress` 创建时进度未知，构建器分别填写阶段码、完成量与总量、有限的 0 到 1 比例，读取端使用访问器。阶段码用于本地化。
- `ErrorCode` 的字符串形式必须恰为两段 `<crate>.<name>`，两段都匹配 `[a-z][a-z0-9_]*`，总长不超过 96 字节；crate 段把包名中的 `-` 写成 `_`（`local-models` 的码以 `local_models.` 开头）。取值范围由各模块文档列出（例如 `workspace.path_outside_root`），由该 crate 以 `pub const` 定义，一旦发布不得改名；`ui` 以 `error.<code>` 为键查本地化文案。`from_static` 不校验，只供 `const` 定义使用，每个 crate 的测试必须对自己的全部错误码调用 `parse` 验证。`parse` 与反序列化拒绝其他形式。
- `AppError` 内部是一个 `Arc` 指向的私有结构，自身只占一个指针：`Result<_, AppError>` 不触发 clippy 的 `result_large_err`，克隆不复制字段并共享 `source`。字段含义：

| 字段 | 含义与约束 |
|---|---|
| `id` | 构造时生成的 UUID v4，`app` 记日志时写入，`ui` 显示为错误编号，用户反馈时据此在日志和诊断包中定位。 |
| `code` | 稳定错误码，`ui` 据此选择本地化文案和用户可执行的动作。 |
| `retryable` | 重复同一操作可能成功。是否真的重试、重试几次由拥有该操作的模块和 `ui` 决定。默认 `false`。 |
| `params` | 本地化模板的参数，键匹配 `[a-z][a-z0-9_]*` 且不超过 48 字节，至多 16 项，`Text` 值至多 256 个字符。只放状态、数量、上限、耗时等标量，不放路径、密钥、用户内容。参数与日志共用同一份安全数据。 |
| `external_message` | 外部系统（供应商接口、用户脚本）返回的、无法本地化的原文，至多 1024 个字符，去除控制字符（保留换行）。它只在 `ui` 中作为引文显示在本地化句子下方，不进入日志、诊断包和 `Debug` 输出。构造它的 crate 必须先清洗密钥、请求头、URL 查询参数和路径，本 crate 不做脱敏。业务 crate 不得用它放自己写的提示句。 |
| `causes` | 从直接原因到根因的错误码链，至多 8 项。只放错误码，因此可安全序列化和记录。 |
| `source` | 原始错误，仅进程内保留，不序列化，克隆时共享。只供处理处的单次日志在 `debug` 级别使用，不得写入更高级别。反序列化得到的错误没有 `source`。 |

- `AppError` 不携带任务、会话 ID 和发生时间：任务与会话由承载它的 `TaskEvent`、`AgentEvent`、检查点和日志 span 给出，时间由日志按 `id` 关联得到。

- 构建器是无失败的：构造错误不允许因输入非法而失败。超出上述数量与长度上限的项被丢弃或截断，非法的参数键被丢弃。反序列化使用同一套规整，未知字段被忽略，不是字符串、整数或布尔值的参数被丢弃；仅非法的 `id`、`code` 与 `causes` 中的码使整体失败。
- `Display` 只输出 `<code> (<id>)`，`Debug` 只输出 `id`、`code`、`retryable`、`causes`，二者都不含 `params`、`external_message` 和 `source`。`source()` 返回原始错误。
- 类型化错误到 `AppError` 的转换由拥有该错误的 crate 以 `impl From<XError> for AppError` 实现，调用方可直接用 `?`。`logging` 没有内部依赖，`LogError` 与 `AppError` 对 `app` 都是外部类型，受孤儿规则限制不能实现 `From`，由 `app` 用普通函数转换。转换时不得复制外部错误的 `to_string()`，因为它常含路径；用固定错误码和 `params` 表达。

### 需要的端口

无。

### 事件与错误

- `IdentifierError` 表示无效标识，如空串、分隔符、`.`、`..` 或超出所属格式限制。`ErrorCodeError` 表示不符合 `ErrorCode` 形式的字符串。
- 每个长任务使用同一个 `TaskId`、一个执行事件流和一个取消令牌。各模块契约明确 ID 与令牌由调用方传入或由启动操作返回。仍存活的生产者对一次执行只发一个终态。进程异常退出或流提前断开时，由 `app` 根据检查点归档状态。
- `Succeeded` 与 `Failed` 表示确定结果。`Cancelled` 表示操作已确认取消，取消信号本身无终态含义。`Interrupted` 表示执行被打断且可按所属模块规则恢复。`ResultUnknown` 表示可能发生外部副作用但无法确认结果，使用 `AppError` 描述原因。终态发布后保持可重取，只有显式恢复才启动新的执行并重用该任务 ID。

### 数据格式

- 序列化承诺限于各版本化文件或交换协议明确采用的字段，如持久化检查点中的 ID 字符串。模块拥有自己的版本、未知字段保留和旧状态映射。
- `TaskEvent<Output>`、`TaskProgress` 及 `CancellationToken` 是进程内接口。`app` 需要跨重启恢复时，以自有持久化结构记录所需状态。
- `AppError` 与 `ErrorCode`、`ErrorId`、`ParamValue`、`ExternalMessage` 有稳定的 JSON 线上形状，可写入检查点、诊断数据与插件交换。字段名为 `id`、`code`、`retryable`、`params`、`external_message`、`causes`；`retryable` 为 `false`、`params` 与 `causes` 为空、其余可选字段缺失时不输出，读取时各自取默认值；`ParamValue` 直接序列化为字符串、整数或布尔值。读取忽略未知字段，新增字段只能是可选字段，改名或改变含义须新建类型。模块自有格式里的 `error?: string` 一类旧字段仍是字符串，由所属模块在读取时转为 `AppError`。

### 并发与线程

全部类型 `Send + Sync + 'static`（`Output` 满足同样约束时）。`CancellationToken` 可克隆并跨线程；取消是协作式的，接收方在检查点响应，不保证立即停止。

## 对其他模块的要求

- 长任务统一用 `TaskEvent`，不得再自定义"进度"形状。
- 越过模块边界、到达 `ui`、任务事件或持久化的失败必须是 `AppError`，带稳定的 `ErrorCode`，`ui` 才能本地化。业务 crate 不得把自己写的句子放进 `external_message`。
- 错误在处理处只记一次日志，字段为 `error.code`、`error.id`、`error.causes`，不记录 `external_message`。
- 取消必须传播给子任务（用子令牌），并释放占用的资源（文件、子进程、网络请求）。

## 验收与测试

验收项如下。运行 `cargo test -p types`，不依赖其他模块：

- ID 的解析、显示和 `serde` 往返；旧会话文件名能解析；含 `/`、`..`、空串被拒绝。
- 进度的未知值、边界值和无效数值。`app` 的集成测试验证提前断流、取消与已完成竞争、结果未知和终态重取。
- 取消令牌：子令牌随父令牌取消，反向不影响。
- `AppError`：JSON 往返与快照（快照屏蔽 `id`）；`size_of::<AppError>()` 等于一个指针；非法 `code`、空 `id` 使反序列化失败；超限的参数、原因链和外部消息被截断且不使构建失败；`Display`、`Debug` 不含 `source` 与 `external_message` 的文本；克隆共享 `source`，反序列化结果无 `source`；`ErrorCode::parse` 的合法与非法样本；类型满足 `Send + Sync + 'static`。

## 待定问题

- **`Output` 大对象**：成功结果若是大字节块，是否改为返回句柄而不是值，留给 `media` 与 `providers` 的文档决定。
