# `types`

> 状态：契约草案　优先级：P0（与 `logging` 同时冻结）　负责 agent：未分配　类型：业务 crate　位置：`crates/types/`

## 职责

整个工作区共享的极小契约，让互不依赖的模块能用同一套"词"交换数据。**只放数据形状，不放行为。**

- **标识符**：任务、会话、运行的 ID 新类型，序列化为字符串。
- **任务协议**：长任务统一的事件（进度、完成、失败、取消）与终态，所有模块的长任务都按这一形状返回，`ui` 因此能用同一套进度与取消组件。
- **取消令牌**：协作式取消的统一句柄，跨 crate 传递。
- **错误码**：跨模块的稳定错误码与可重试标记，供 `ui` 映射为本地化文案。

## master 参考

无直接对应，旧版任务与事件散落在各处，各用各的形状。读它们是为了知道新协议要覆盖哪些状态：

- `apps/server/src/utils/media/tasks.ts`：媒体任务状态 `running | interrupted | succeeded | failed | cancelled`，取消通过 `AbortController`，按 `taskId` 轮询状态。要保留：`interrupted`（进程重启后任务被中断、可恢复）作为独立终态之外的状态；取消幂等。要丢弃：扣费状态（`chargeStatus`、`held`）和多租户身份（`AuthIdentity`）。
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
| 序列化 | `serde` | 所有类型可序列化 |
| 错误派生 | `thiserror` | 类型化错误 |
| 取消令牌 | `tokio-util`（仅 `sync::CancellationToken`，不开运行时特性） | 社区事实标准，支持子令牌与异步等待；不引入 `tokio` 运行时本身 |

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

#[non_exhaustive]
pub struct TaskProgress {
    pub task_id: TaskId,
    pub fraction: Option<f32>,
    pub stage: Option<String>,
    pub completed: Option<u64>,
    pub total: Option<u64>,
}

#[non_exhaustive]
pub enum TaskEvent<Output> {
    Started { task_id: TaskId },
    Progress(TaskProgress),
    Succeeded { task_id: TaskId, output: Output },
    Failed { task_id: TaskId, failure: TaskFailure },
    Cancelled { task_id: TaskId },
    Interrupted { task_id: TaskId },
}

#[non_exhaustive]
pub struct TaskFailure {
    pub code: ErrorCode,
    pub retryable: bool,
    pub detail: Option<String>,
}

pub struct ErrorCode(&'static str);
```

- `TaskId`、`SessionId`、`RunId` 的字符串形式：`TaskId` 用 UUID v4 小写；`SessionId` 在旧数据中是会话文件名，因此 `parse` 接受任意非空、不含路径分隔符的字符串，不强制 UUID。`Display`、`Serialize` 都输出内部字符串，保证和旧数据兼容。
- `fraction` 在 0 到 1 之间；未知进度用 `None`，`stage` 是稳定的阶段码（如 `"uploading"`），不是文案。
- `detail` 只放给开发者看的技术信息，不得进入界面，也不得含密钥和用户内容。
- `ErrorCode` 的取值范围由各模块文档列出（例如 `workspace.path_outside_root`），命名形如 `<crate>.<snake_case>`，一旦发布不得改名；`ui` 以它为键查本地化文案。

### 需要的端口

无。

### 事件与错误

- `IdentifierError`：空串、含路径分隔符、超长。
- 约定的任务形状：长任务调用返回 `(TaskId, 事件流, CancellationToken)`，事件流以 `Succeeded | Failed | Cancelled | Interrupted` 之一结束且只结束一次。取消后必须发出 `Cancelled`，已经完成的任务取消是空操作且不改变结果。
- `Interrupted` 只用于进程重启后恢复出来的任务，表示"上次运行时被打断"，是否可恢复由对应模块文档说明。

### 数据格式

- 所有类型 `serde` 往返稳定；枚举带 `#[serde(tag = "type")]`，字段名 `snake_case`；`#[non_exhaustive]` 使新增字段与变体不算破坏性变更。
- 旧数据中的任务状态字符串（`running`、`interrupted`、`succeeded`、`failed`、`cancelled`）由各模块在自己的格式层映射到本协议，`types` 不读旧文件。
- 不保留未知字段：这里的类型不是持久化格式，只是进程内与跨模块的数据形状。

### 并发与线程

全部类型 `Send + Sync + 'static`（`Output` 满足同样约束时）。`CancellationToken` 可克隆并跨线程；取消是协作式的，接收方在检查点响应，不保证立即停止。

## 对其他模块的要求

- 长任务统一用 `TaskEvent`，不得再自定义"进度"形状。
- 面向用户的失败必须带稳定的 `ErrorCode`，`ui` 才能本地化。
- 取消必须传播给子任务（用子令牌），并释放占用的资源（文件、子进程、网络请求）。

## 验收与测试

`cargo test -p types`，不依赖其他模块：

- ID 的解析、显示和 `serde` 往返；旧会话文件名能解析；含 `/`、`..`、空串被拒绝。
- `TaskEvent` 的 `serde` 往返，快照测试固定 JSON 形状（`insta`）。
- 取消令牌：子令牌随父令牌取消，反向不影响。
- 新增变体不破坏已有 JSON（`non_exhaustive` 加反序列化未知变体返回错误而非 panic）。

## 待定问题

- **`tokio-util` 是否可接受**：它会拉入 `tokio` 的 `sync` 部分。备选是只用标准库自写令牌，但失去异步等待。建议接受。
- **`ErrorCode` 的集中登记**：各模块各自定义还是集中在 `types`。建议各模块自己定义、`types` 只提供类型，避免 `types` 成为所有模块变更的瓶颈。
- **`Output` 大对象**：成功结果若是大字节块，是否改为返回句柄而不是值，留给 `media` 与 `providers` 的文档决定。
