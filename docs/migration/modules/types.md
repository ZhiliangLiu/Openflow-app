# `types`

> 状态：契约草案　优先级：P0（与 `logging` 同批验证）　负责 agent：未分配　类型：业务 crate　位置：`crates/types/`

## 职责

整个工作区共享的极小契约，让互不依赖的模块能用同一套"词"交换数据。**只放数据形状，不放行为。**

- **标识符**：任务、会话、运行的 ID 新类型，需要写入交换或持久化格式时按字符串编码。
- **任务协议**：长任务统一的事件（进度、完成、失败、取消、中断、结果未知）与终态，所有模块的长任务都按这一形状返回，`ui` 因此能用同一套进度与取消组件。
- **取消令牌**：协作式取消的统一句柄，跨 crate 传递。
- **错误码**：跨模块的稳定错误码与可重试标记，供 `ui` 映射为本地化文案。

## master 参考

无直接对应，旧版任务与事件散落在各处，各用各的形状。读它们是为了知道新协议要覆盖哪些状态：

- `apps/server/src/utils/media/tasks.ts`：`TaskRecord`、`status`、`cancel` 的媒体任务状态 `running | interrupted | succeeded | failed | cancelled`，取消通过 `AbortController`，按 `taskId` 轮询状态。要保留：`interrupted`（上次执行中断，可恢复）结束当次执行，任务记录可另起恢复；取消幂等。要丢弃：扣费状态（`chargeStatus`、`held`）和多租户身份（`AuthIdentity`）。
- `apps/server/src/utils/localModel/events.ts`：模型变更的进度推送（`id` 加可选 `progress`），用 `AbortSignal` 结束订阅。
- `apps/server/src/agent/runtime/types.ts`：`AgentEvent` 的联合类型，其中 `done`、`error`、`accepted` 对应通用的终态与确认事件。`agent` 自己的事件留在 `agent`，不进入 `types`。

## 边界（不做什么）

- 不放业务类型：画布节点、消息、供应商配置各自留在所属 crate，需要共享时先走端口，由 `app` 转换。
- 不放行为：没有任务调度、重试、超时；任务如何执行由各模块决定。
- 不放界面文案，也不放 GPUI 类型。
- 不依赖任何内部 crate，包括 `logging`（日志本身依赖本 crate 之外的一切，所以本 crate 不打日志）。

## 允许的依赖

内部：无。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| 序列化 | `serde` | 只给出现在版本化磁盘或交换格式中的标识符提供稳定字符串表示 |
| 任务标识 | `uuid`（v4） | 新任务的随机 ID，与旧媒体任务 ID 形状一致 |
| 错误派生 | `thiserror` | 类型化错误 |
| 取消令牌 | `tokio-util`（`rt` 提供 `CancellationToken`） | 支持子令牌与异步等待。类型本身不创建运行时 |

依赖规则见 [`../AGENTS.md`](../AGENTS.md)。

## 契约（Contracts）

状态：**草案，未冻结**。冻结前其他模块不得按此编码。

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
    Failed { task_id: TaskId, failure: TaskFailure },
    ResultUnknown { task_id: TaskId, failure: TaskFailure },
    Cancelled { task_id: TaskId },
    Interrupted { task_id: TaskId },
}

pub struct TaskFailure { }
impl TaskFailure {
    pub fn new(code: ErrorCode) -> Self;
    pub fn code(&self) -> ErrorCode;
}

pub struct ErrorCode(&'static str);
```

- `TaskId`、`SessionId`、`RunId` 的字符串形式：新 `TaskId` 用 UUID v4 小写，读取时兼容旧媒体任务使用的 UUID。按会话格式保存的 `SessionId` 保留旧标识，文件名的校验与到存储路径的映射由 `agent`、`workspace` 负责。`Display`、`Serialize` 都输出内部字符串，保证和旧数据兼容。
- `TaskProgress` 创建时进度未知，构建器分别填写阶段码、完成量与总量、有限的 0 到 1 比例，读取端使用访问器。阶段码用于本地化。
- `TaskFailure` 可带经过清洗的技术详情，由构建器填写。发起恢复或重试由拥有该操作的模块根据其状态决定。
- `ErrorCode` 的取值范围由各模块文档列出（例如 `workspace.path_outside_root`），命名形如 `<crate>.<snake_case>`，一旦发布不得改名；`ui` 以它为键查本地化文案。

### 需要的端口

无。

### 事件与错误

- `IdentifierError` 表示无效标识，如空串、分隔符、`.`、`..` 或超出所属格式限制。
- 每个长任务使用同一个 `TaskId`、一个执行事件流和一个取消令牌。各模块契约明确 ID 与令牌由调用方传入或由启动操作返回。仍存活的生产者对一次执行只发一个终态。进程异常退出或流提前断开时，由 `app` 根据检查点归档状态。
- `Succeeded` 与 `Failed` 表示确定结果。`Cancelled` 表示操作已确认取消，取消信号本身无终态含义。`Interrupted` 表示执行被打断且可按所属模块规则恢复。`ResultUnknown` 表示可能发生外部副作用但无法确认结果，使用 `TaskFailure` 描述原因。终态发布后保持可重取，只有显式恢复才启动新的执行并重用该任务 ID。

### 数据格式

- 序列化承诺限于各版本化文件或交换协议明确采用的字段，如持久化检查点中的 ID 字符串。模块拥有自己的版本、未知字段保留和旧状态映射。
- `TaskEvent<Output>`、`TaskProgress`、`TaskFailure`、`ErrorCode` 的包装及 `CancellationToken` 均是进程内接口。`app` 需要跨重启恢复时，以自有持久化结构记录所需状态。对外稳定的是文档中的错误码字符串。

### 并发与线程

全部类型 `Send + Sync + 'static`（`Output` 满足同样约束时）。`CancellationToken` 可克隆并跨线程；取消是协作式的，接收方在检查点响应，不保证立即停止。

## 对其他模块的要求

- 长任务统一用 `TaskEvent`，不得再自定义"进度"形状。
- 面向用户的失败必须带稳定的 `ErrorCode`，`ui` 才能本地化。
- 取消必须传播给子任务（用子令牌），并释放占用的资源（文件、子进程、网络请求）。

## 验收与测试

以下验收待实现。运行 `cargo test -p types`，不依赖其他模块：

- ID 的解析、显示和 `serde` 往返；旧会话文件名能解析；含 `/`、`..`、空串被拒绝。
- 进度的未知值、边界值和无效数值。`app` 的集成测试验证提前断流、取消与已完成竞争、结果未知和终态重取。
- 取消令牌：子令牌随父令牌取消，反向不影响。

## 待定问题

- **`ErrorCode` 的集中登记**：各模块各自定义还是集中在 `types`。建议各模块自己定义、`types` 只提供类型，避免 `types` 成为所有模块变更的瓶颈。
- **`Output` 大对象**：成功结果若是大字节块，是否改为返回句柄而不是值，留给 `media` 与 `providers` 的文档决定。
