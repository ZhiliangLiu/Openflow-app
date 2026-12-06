# `types`

> 优先级：P0（与 `logging` 同批验证）　负责 agent：未分配　类型：业务 crate　位置：`crates/types/`

## 职责

整个工作区共享的极小契约，让互不依赖的模块能用同一套"词"交换数据。**只放数据形状和保证这些形状合法的校验，不放业务行为。**

- **标识符**：任务、会话、运行和错误的 ID 新类型。字符集保证可安全用作文件名片段和日志字段，写入交换或持久化格式时按字符串编码。
- **稳定码**：`ErrorCode` 与 `StageCode` 共用一套 `<crate>.<name>` 语法，是 `ui` 查找本地化文案的唯一依据。
- **任务协议**：长任务统一的进度与事件（开始、进度、成功、失败、取消、中断、结果未知），所有模块的长任务都按这一形状返回，`ui` 因此能用同一套进度与取消组件。
- **取消令牌**：协作式取消的统一句柄，跨 crate 传递。
- **通用错误**：`AppError` 是越过模块边界后到达 `ui`、任务事件、持久化检查点或插件的唯一错误形态。它携带稳定错误码、可重试标记、本地化参数、可序列化的原因码链和用于关联日志的错误编号。各 crate 内部仍使用自己的类型化错误枚举，在边界处转换为 `AppError`。

## master 参考

无直接对应，旧版任务与事件散落在各处，各用各的形状。读它们是为了知道新协议要覆盖哪些状态和 ID 形状：

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/utils/media/tasks.ts` | `recordSchema` 的 `taskId: z.uuid()`、`state: running \| interrupted \| succeeded \| failed \| cancelled`；`taskPath` 先校验 UUID，再去掉连字符并转成小写；取消经 `AbortController`；`snapshot` 与 `status` 对 `interrupted` 同时返回 `resumable` 与带原因的 `result`（任务记录不存在时 `resumable: false`、404；缺少恢复凭据时 409） | `interrupted` 结束当次执行、任务记录可另起恢复，并带“能否恢复”和原因；取消幂等；`TaskId::parse` 原样接受旧 UUID。所属模块查找既有记录时沿用完整的 `taskPath` 校验与转换。 | 扣费状态（`chargeId`、`chargeStatus`）、多租户身份（`AuthIdentity`、`ownerUserId`）、`result.message` 的中文句子 |
| `apps/server/src/utils/localModel/events.ts`、`packages/pluginServer/src/localModels.ts` | 模型变更推送 `id` 加可选 `progress: { phase: downloading \| importing \| verifying; received; total }`，用 `AbortSignal` 结束订阅 | 阶段加完成量与总量的进度形状，对应 `StageCode` 与 `completed`/`total` | `EventEmitter` 订阅机制 |
| `apps/server/src/utils/localModel/video/processing.ts`（`upscaleFrame`）、`apps/server/src/utils/localModel/image/parts.ts` | 只报 0 到 1 比例或 `(completed, total)` 的两种进度上报 | 两种进度都要能表达 | 无 |
| `apps/server/src/lib/responseFormat.ts` | `ApiResponse { code, data, message }`：`code` 是 HTTP 风格数字（成功 200，默认失败 400）；`errorFromCause` 把 zod 校验失败映射为 400，把 `ENOENT`、`ENOTDIR` 映射为 404，`EEXIST`、`ENOTEMPTY` 为 409，`EACCES`、`EPERM` 为 403，其余为 500，并给出中文句子 | 无。HTTP 状态分类是有意丢弃的：失败类别由 `<crate>.<name>` 稳定码表达，是否重试由 `retryable` 表达，界面动作由 `ui` 按码决定，没有第二套数字分类，也没有服务端写好的中文句子。`errno` 到稳定码的映射归 `workspace` 等拥有该 IO 的 crate。 | 状态码、`data` 载荷、本地化句子 |
| `apps/server/src/agent/runtime/types.ts`、`apps/server/src/agent/runtime/delegation.ts` | `AgentAutomationRun.status` 含 `interrupted`、`cancelled`；委派失败可先发 `error` 再发流结束的 `done` | 发布方按执行结果确定一个终态 | `accepted` 是消息确认，`error` 和 `done` 是 agent 事件，留在 `agent` |
| `apps/server/src/agent/runtime/sessions.ts`、`apps/server/src/agent/runtime/agentTeam.ts`、`apps/server/src/agent/runtime/schedule.ts` | 会话文件名匹配 `^[\w-]+\.jsonl$`；自动化来源的 `taskId`、`runId` 用 `z.uuid()` 校验 | 会话标识是文件名去掉 `.jsonl` 后的部分，字符集为 ASCII `[A-Za-z0-9_-]`，旧规则无长度上限；运行 ID 是 UUID | `.jsonl` 后缀与目录拼接（归 `agent`、`workspace`） |

## 边界（不做什么）

- 不放业务类型和业务 ID：画布节点、消息、供应商配置、`CanvasId`、`ModelId`、`WorkspacePath` 各自留在所属 crate，需要共享时先走端口，由 `app` 转换。`TaskSnapshot`、`TaskState` 属于 `app`。
- 不放行为：没有任务调度、重试、超时、事件通道或流类型；任务如何执行、如何投递事件由各模块决定。
- 不放界面文案，也不放 GPUI 类型。`AppError` 不携带本地化句子，唯一不参与本地化模板的原始文本是来自外部、无法本地化的 `ExternalMessage`。
- 不集中登记错误码与阶段码：每个业务 crate 在自己的 crate 里以 `pub const` 定义，本 crate 只提供类型和语法校验。
- `ExternalMessage` 与 `params` 的文本值去控制字符、格式字符和行分隔符后截断。构造它们的 crate 必须先清洗密钥、请求头、URL 查询参数和路径。
- 内部依赖和日志均无。
- 不读写磁盘，不创建线程或异步运行时。

## 允许的依赖

内部：无。第三方（版本为 2026-12-05 的 crates.io 主版本，引入时以 `cargo build` 解析结果为准）：

| 用途 | 选型 | 说明 |
|---|---|---|
| 序列化 | `serde` 1（`derive`） | 标识符、稳定码与 `AppError` 的稳定线上形状。反序列化的规整逻辑用 `serde` 的 `Visitor` 写成，不依赖 `serde_json` |
| 标识生成 | `uuid` 1（`v4`） | 新任务、会话、运行和错误的随机 ID，与旧媒体任务和运行 ID 形状一致 |
| 错误派生 | `thiserror` 2 | `IdentifierError`、`CodeError` 的 `std::error::Error` 实现，与 `logging` 同一主版本 |
| 取消令牌 | `tokio-util` 0.7（`default-features = false`） | 只使用 `tokio_util::sync::CancellationToken`，不需要可选特性，不创建运行时 |
| 测试 | `serde_json` 1、`insta` 1（`json`、`redactions`），仅 `dev-dependencies` | 线上形状往返与快照，`redactions` 屏蔽随机的 `id` |

依赖规则见 [`../AGENTS.md`](../AGENTS.md)。

## 设计

### 为什么校验放在类型里

ID 和码会经过多个 crate，用于文件名、日志字段或本地化键。`parse` 与反序列化共用校验，保证外部输入在各入口得到同一结论。业务 crate 的码常量遵循[稳定码](#稳定码)的验证规则。

### 标识符

| 类型 | `new()` | `parse` 与反序列化接受 | 用途 |
|---|---|---|---|
| `TaskId` | 小写带连字符 UUID v4 | 仅 36 字节带连字符 UUID | 一次长任务，跨恢复保持不变 |
| `SessionId` | 小写带连字符 UUID v4 | 非空安全标识，沿用旧会话文件名的字符规则 | 一个 agent 会话，旧会话是文件名去掉 `.jsonl` 的部分 |
| `RunId` | 小写带连字符 UUID v4 | 仅 36 字节带连字符 UUID | 会话中的一次运行 |
| `ErrorId` | 小写带连字符 UUID v4 | 仅 36 字节带连字符 UUID | 一次错误实例，与日志关联 |

**安全标识**只含 ASCII `A-Z a-z 0-9 _ -`，字符集排除路径分隔符和点组件。`SessionId` 沿用旧会话文件名的字符规则，不额外限制长度。任务、运行和错误 ID 只接受带连字符的 UUID，与旧任务、运行和日志 ID 的形状一致；UUID 的 36 字节固定长度满足文件名和检查点要求。

四类 ID 都保留原始大小写并按字节比较。文件名的设备名、长度、大小写别名和路径授权由实际访问文件的模块处理，见[对其他模块的要求](#对其他模块的要求)。

`ErrorId` 只接受 UUID，因为 `logging` 的 `error.id` 字段白名单只放行 36 字节带连字符的十六进制 UUID（`crates/logging/src/redact.rs` 的 `uuid`）。接受其他形状会让错误编号在日志中静默丢失，用户报告的编号就无法定位。十六进制字母大小写均接受并原样保留。

外部系统的标识（A2A 远端任务 ID、供应商任务 ID）不是本 crate 的 ID，由所属模块以自己的字段保存。

### 稳定码

`ErrorCode` 与 `StageCode` 共用同一语法：恰为两段 `<crate>.<name>`，两段都匹配 `[a-z][a-z0-9_]*`，总长不超过 96 字节；crate 段把包名中的 `-` 写成 `_`（`local-models` 的码以 `local_models.` 开头）。这与 `logging` 对 `error.code`、`error.causes` 的校验完全一致（`crates/logging/src/redact.rs` 的 `error_code`）。两段式保证码按 crate 分区，不会在模块之间撞名。

| 类型 | `ui` 本地化键 | 示例 |
|---|---|---|
| `ErrorCode` | `error.<code>` | `workspace.path_outside_root` |
| `StageCode` | `task.stage.<code>` | `local_models.downloading` |

两个类型分开是为了让编译器阻止把阶段码当作错误码传递。码一旦发布不得改名或改变含义，废弃的码继续保留在 `ui` 的映射里以便显示旧检查点。

`from_static` 是供业务 crate 声明码常量使用的无校验构造函数。动态或外部输入必须走 `parse` 或反序列化。每个定义码的 crate 必须有测试对自己的全部 `pub const` 码调用 `parse` 并断言成功。

### 任务协议

```mermaid
stateDiagram-v2
    [*] --> Started
    [*] --> Cancelled: 排队中已确认取消
    Started --> Progress
    Progress --> Progress
    Started --> Succeeded
    Started --> Failed
    Started --> Cancelled
    Started --> Interrupted
    Started --> ResultUnknown
    Progress --> Succeeded
    Progress --> Failed
    Progress --> Cancelled
    Progress --> Interrupted
    Progress --> ResultUnknown
```

- 生产者为每次执行发布且仅发布一个终态。已开始执行时，先发一次 `Started`，再发零或多次 `Progress`，最后发终态。排队中已确认取消时，只发 `Cancelled`。终态后不再发送事件。
- `Succeeded` 与 `Failed` 是确定结果，取消请求到达时若已有确定结果，保留该结果。`Cancelled` 表示操作已确认取消。`Interrupted` 表示执行被打断。`resumable` 为真表示所属模块现在可以经自己的恢复入口继续这个任务（恢复凭据齐全），为假表示只能由用户确认外部状态后另行处理；可选的 `error` 说明打断或不可恢复的原因，`resumable` 为假时生产者应给出它。`ResultUnknown` 表示可能发生外部副作用但无法确认结果，用 `AppError` 描述原因。仅停止本地等待时，仍按实际可确认的结果选取终态。
- 恢复是一次新的执行，重用同一个 `TaskId`，发出新的 `Started`。`Interrupted` 之后是否恢复由 `app` 按 `resumable` 决定，本 crate 不调度恢复。
- 本 crate 不定义事件流类型。各模块以 `impl Stream<Item = TaskEvent<Output>>` 或自有通道返回，以免本 crate 绑定异步运行时。

`TaskProgress` 由生产者用无失败的构建器生成。生产者常在热路径里以浮点或计数上报，构建失败会迫使每个调用点处理一个对用户毫无意义的错误，所以非法值存为 `None`（会清空之前设置的有效比例），而不是报错：

| 字段 | 设置 | 规整 |
|---|---|---|
| `stage` | `with_stage(StageCode)` | 类型已保证合法 |
| `completed` | `with_completed(u64)` | 原样保存 |
| `total` | `with_total(u64)` | `0` 视为总量未知，存为 `None` |
| `fraction` | `with_fraction(f64)` | 非有限值和区间 `[0, 1]` 之外的值存为 `None`；`-0.0` 存为 `0.0` |

读取端调用 `fraction()`：显式设置过有效比例时返回它；否则 `completed` 与 `total` 都已知时返回 `min(completed / total, 1.0)`；否则返回 `None`，`ui` 显示不确定进度。`completed` 大于 `total` 时 `completed()` 与 `total()` 仍返回原值，只有派生比例被夹到 `1.0`，因为下载等场景的总量来自不可信的远端声明，丢掉原值会掩盖问题。真正零工作量的任务把 `total` 设为 `0` 后只会显示不确定进度，生产者应改为显式设置 `fraction(1.0)`。

### 通用错误

`AppError` 内部是一个 `Arc` 指向的私有结构，自身只占一个指针：`Result<_, AppError>` 不触发 clippy 的 `result_large_err`，克隆不复制字段并共享 `source`。字段含义：

| 字段 | 含义与约束 |
|---|---|
| `id` | 构造时生成的 `ErrorId`，`app` 记日志时写入，`ui` 显示为错误编号，用户反馈时据此在日志和诊断包中定位。 |
| `code` | 稳定错误码，`ui` 据此选择本地化文案和用户可执行的动作。 |
| `retryable` | 操作所属模块给出的重试提示，默认 `false`。执行前仍须检查幂等与恢复条件。`ResultUnknown` 必须按所属模块的恢复协议处理。 |
| `params` | 本地化模板的参数，键匹配 `[a-z][a-z0-9_]*` 且不超过 48 字节，至多 16 项，`Text` 值至多 256 个 Unicode 标量值。只放状态、数量、上限、耗时等标量，不放路径、密钥、用户内容。 |
| `external_message` | 外部系统（供应商接口、用户脚本）返回的、无法本地化的原文，见 `ExternalMessage`。只在 `ui` 中作为引文显示在本地化句子下方，不进入日志、诊断包和 `Debug` 输出。业务 crate 不得用它放自己写的提示句。 |
| `causes` | 从直接原因到根因的错误码链，至多 8 项。只放错误码，因此可安全序列化和记录。 |
| `source` | 原始错误，供进程内检查原因链，克隆时共享。序列化与应用日志均只使用各自允许的字段。反序列化得到的错误没有 `source`。 |

`AppError` 不携带任务、会话 ID 和发生时间：任务与会话由承载它的 `TaskEvent`、`AgentEvent`、检查点和日志 span 给出，时间由日志按 `id` 关联得到，需要持久化时间的格式自己记录（见 [app](app.md) 的数据格式）。

**规整规则**由构建器与反序列化共用，构造错误永不因输入非法而失败：

1. 参数键不合法时丢弃该项。同一键重复设置时后者覆盖前者，不占新名额。已有 16 个键时丢弃新键。
2. `Text` 值先删除[文本清洗](#文本清洗)列出的全部字符（含 `\n`），再按 Unicode 标量值截断到 256 个，不会切断 UTF-8 字符。
3. `ExternalMessage` 先删除除 `\n` 以外的[文本清洗](#文本清洗)字符，再截断到 1024 个 Unicode 标量值。空结果视为没有外部消息。
4. `causes` 超过 8 项时保留前 8 项。反序列化必须校验数组中的每一项。
5. 反序列化时，`params` 保留字符串、布尔值及 JSON 解析器解码为 `i64` 范围内整数的数字。其余成功解析的值被丢弃。合法重复参数键保留最后一个有效值。`id`、`code` 或任一 `causes` 项不合法时整体失败，避免错误编号失联或匹配错误文案。

`Display` 只输出 `<code> (<id>)`，`Debug` 只输出 `id`、`code`、`retryable`、`causes`。`source()` 返回原始错误。

#### 文本清洗

`ExternalMessage` 与 `params` 的 `Text` 值显示在本地化句子里，来源可能是不可信的外部系统。控制字符、双向控制字符和不可见格式字符可以让文本在界面上被重排、隐藏或伪装成另一段文字，因此删除下列字符：

| 类别 | 字符 |
|---|---|
| Unicode `Cc` | `char::is_control` 为真的全部字符，含 `\r`、`\t`、`\0`、U+0085。`ExternalMessage` 保留 `\n`，`params` 不保留 |
| 行、段分隔符 | U+2028、U+2029 |
| 双向控制 | U+061C、U+200E、U+200F、U+202A 至 U+202E、U+2066 至 U+2069 |
| 零宽与不可见格式 | U+00AD、U+180E、U+200B 至 U+200D、U+2060 至 U+2064、U+206A 至 U+206F、U+FEFF、U+FFF9 至 U+FFFB |
| 标签字符 | U+E0001、U+E0020 至 U+E007F |

清洗发生在构造与反序列化两处，读取旧检查点时同样生效。U+200C、U+200D 也在删除之列，代价是波斯语等书写系统的连字控制和 emoji 的 ZWJ 序列被拆开。

类型化错误到 `AppError` 的转换由拥有该错误的 crate 以 `impl From<XError> for AppError` 实现，调用方可直接用 `?`；转换把原错误放入 `source`。`logging` 没有内部依赖，`LogError` 与 `AppError` 对 `app` 都是外部类型，受孤儿规则限制不能实现 `From`，由 `app` 用普通函数转换。转换时不得复制外部错误的 `to_string()`，因为它常含路径；用固定错误码和 `params` 表达。

### 横切要求

| 项 | 处理 |
|---|---|
| 日志 | 不适用。本 crate 不依赖 `logging`，不打日志。`AppError` 的记录方式见"对其他模块的要求"。 |
| i18n | 本 crate 不产生文案，也不定义任何错误码或阶段码。`IdentifierError` 与 `CodeError` 只在消费方解析输入时出现，由消费方转换为自己的错误码后再到达 `ui`。`ui` 的键规则见上方"稳定码"。 |
| 数据安全 | `SessionId` 的字符集排除路径分隔符和点组件；任务、运行和错误 ID 只接受 UUID。实际访问仍须经 `workspace` 验证路径和权限。 |
| 取消与进度 | 本 crate 定义形状，见"任务协议"。 |
| 失败与降级 | 构建器与 `TaskProgress` 无失败，非法输入存为 `None` 或丢弃。只有解析与反序列化返回错误。 |
| 性能 | `AppError` 克隆共享同一份数据；ID 与码的校验是线性扫描，除保存结果的字符串外不分配内存。`TaskProgress` 构建时移入 ID，节流由生产者负责。 |
| 平台 | 三平台共用校验规则，文件系统限制由访问文件的模块处理。 |
| 安全与隐私 | ID 和码的格式化会输出原字符串，只有通过日志白名单的 ID 能入库。`IdentifierError` 与 `CodeError` 的文本不回显待校验的字符串。`AppError` 与 `ExternalMessage` 的格式化遵循各自字段规则。 |

## 契约（Contracts）

### 对外提供

```rust
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TaskId(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RunId(String);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ErrorId(String);

impl TaskId {
    pub fn new() -> Self;
    pub fn parse(text: &str) -> Result<Self, IdentifierError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum IdentifierError {
    Empty,
    InvalidCharacter,
    InvalidUuid,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ErrorCode(Cow<'static, str>);
impl ErrorCode {
    pub const fn from_static(value: &'static str) -> Self;
    pub fn parse(text: &str) -> Result<Self, CodeError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StageCode(Cow<'static, str>);
impl StageCode {
    pub const fn from_static(value: &'static str) -> Self;
    pub fn parse(text: &str) -> Result<Self, CodeError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CodeError {
    Empty,
    TooLong,
    SegmentCount,
    InvalidSegment,
}

pub use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, PartialEq)]
pub struct TaskProgress { }
impl TaskProgress {
    pub fn new(task_id: TaskId) -> Self;
    pub fn with_stage(self, stage: StageCode) -> Self;
    pub fn with_completed(self, completed: u64) -> Self;
    pub fn with_total(self, total: u64) -> Self;
    pub fn with_fraction(self, fraction: f64) -> Self;
    pub fn task_id(&self) -> &TaskId;
    pub fn stage(&self) -> Option<&StageCode>;
    pub fn completed(&self) -> Option<u64>;
    pub fn total(&self) -> Option<u64>;
    pub fn fraction(&self) -> Option<f64>;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TaskEvent<Output> {
    Started { task_id: TaskId },
    Progress(TaskProgress),
    Succeeded { task_id: TaskId, output: Output },
    Failed { task_id: TaskId, error: AppError },
    ResultUnknown { task_id: TaskId, error: AppError },
    Cancelled { task_id: TaskId },
    Interrupted {
        task_id: TaskId,
        resumable: bool,
        error: Option<AppError>,
    },
}
impl<Output> TaskEvent<Output> {
    pub fn task_id(&self) -> &TaskId;
    pub fn is_terminal(&self) -> bool;
    pub fn map_output<Mapped>(self, map: impl FnOnce(Output) -> Mapped) -> TaskEvent<Mapped>;
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ParamValue {
    Text(String),
    Integer(i64),
    Bool(bool),
}
impl From<String> for ParamValue;
impl From<&str> for ParamValue;
impl From<i64> for ParamValue;
impl From<bool> for ParamValue;

#[derive(Clone, PartialEq, Eq)]
pub struct ExternalMessage(String);
impl ExternalMessage {
    pub fn new(text: &str) -> Option<Self>;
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
    pub fn param(self, key: &str, value: impl Into<ParamValue>) -> Self;
    pub fn external_message(self, text: &str) -> Self;
    pub fn cause(self, code: ErrorCode) -> Self;
    pub fn source(self, source: impl std::error::Error + Send + Sync + 'static) -> Self;
    pub fn build(self) -> AppError;
}
```

| 项 | 说明与失败行为 |
|---|---|
| `TaskId`、`SessionId`、`RunId`、`ErrorId` | 四者方法相同（上面只写出 `TaskId`）。另实现 `Default`（等同 `new()`）、`Display`（输出内部字符串）、`AsRef<str>`、`FromStr`（等同 `parse`）、`Serialize`（字符串）与 `Deserialize`（经 `parse`，失败时返回 `serde` 自定义错误）。规则见"设计 › 标识符"。 |
| `IdentifierError` | `Empty` 空串；`InvalidCharacter` 含安全字符集外的字节，只由 `SessionId` 返回；`InvalidUuid` 表示非空值不符合 36 字节带连字符 UUID 形状，由 `TaskId`、`RunId`、`ErrorId` 返回。`Display` 为固定英文描述，不含输入。 |
| `ErrorCode`、`StageCode` | 另实现 `Display`、`AsRef<str>`、`FromStr`、`Serialize`、`Deserialize`。`from_static` 不校验，传入非法值会在日志中被丢弃并在 `ui` 显示通用文案，由各 crate 的码测试拦截。不实现 `Ord`，避免消费方依赖字典序。 |
| `CodeError` | `Empty` 空串；`TooLong` 超过 96 字节；`SegmentCount` 不是恰好两段；`InvalidSegment` 某段为空或不匹配 `[a-z][a-z0-9_]*`。 |
| `CancellationToken` | `tokio-util` 的类型原样再导出，消费方不必直接依赖 `tokio-util`。 |
| `TaskProgress` | 规则见"设计 › 任务协议"。不实现 `Serialize`。 |
| `TaskEvent` | `Interrupted` 的 `resumable` 与 `error` 含义见[任务协议](#任务协议)。`task_id()` 返回任一变体携带的任务 ID（`Progress` 取自其 `TaskProgress`）。`is_terminal()` 对 `Started`、`Progress` 返回 `false`，其余返回 `true`。`map_output` 只变换 `Succeeded` 的 `output`，其余变体原样搬移，供 `app` 把模块输出包装成自己的输出类型。不实现 `Serialize`。 |
| `ParamValue` | 序列化为不带标签的 JSON 字符串、整数或布尔值。不实现 `Eq`，以便将来增加浮点变体。 |
| `ExternalMessage` | `new` 按"规整规则"第 3 条和[文本清洗](#文本清洗)清洗，清洗后为空返回 `None`。`Debug` 输出 `ExternalMessage([redacted])`，实现字符串序列化。 |
| `AppError` | 另实现 `Display`、`Debug`、`Serialize`、`Deserialize`，规则见"设计 › 通用错误"。`new(code)` 等同 `builder(code).build()`。 |
| `AppErrorBuilder` | 每个方法都无失败，按规整规则处理非法值。`cause` 按调用顺序追加。`source` 重复调用时后者覆盖前者。`Debug` 只输出 `code`。 |

### 需要的端口

无。

### 事件与错误

- `IdentifierError`、`CodeError` 是本 crate 仅有的错误类型，只由 `parse`、`FromStr` 与反序列化返回。
- 每个长任务使用同一个 `TaskId`、一个执行事件流和一个取消令牌。各模块契约明确 ID 和令牌的提供方。模块分配 ID 时，先返回 ID 与尚未启动工作的事件流，由 `app` 登记后再开始轮询。进程异常退出或流提前断开时，由 `app` 根据检查点归档状态。终态发布后由 `app` 保持可重取。事件序列见 [任务协议](#任务协议)。

### 数据格式

- ID 与码序列化为 JSON 字符串，内容即内部字符串。读取用同一校验，往返逐字节一致。
- `TaskEvent<Output>`、`TaskProgress` 及 `CancellationToken` 是进程内接口，不序列化。`app` 需要跨重启恢复时，以自有持久化结构记录所需状态。
- `AppError` 的 JSON 线上形状用于应用写入的检查点及明确采用它的交换协议。诊断包沿用 [logging 的字段白名单](logging.md#对其他模块的要求)。

| 字段 | JSON 类型 | 缺省时 |
|---|---|---|
| `id` | 字符串，UUID | 必填 |
| `code` | 字符串，`<crate>.<name>` | 必填 |
| `retryable` | 布尔 | 为 `false` 时不输出，读取缺失为 `false` |
| `params` | 对象，值为字符串、整数或布尔 | 为空时不输出，读取缺失为空 |
| `external_message` | 字符串 | 无时不输出，读取缺失为 `None` |
| `causes` | 字符串数组 | 为空时不输出，读取缺失为空 |

  `params` 按键的字节序输出（`BTreeMap`）。顶层必须为 JSON 对象。读取时忽略未知字段，拒绝缺失必填字段、重复的已知顶层字段、类型错误的已知顶层字段（含显式 `null`）及无效 JSON。从原始 JSON 直接反序列化，以保留字段出现顺序并检出重复字段。参数对象内部的规整遵循[通用错误](#通用错误)。新增字段只能是可选字段，改名或改变含义须新建类型。模块自有格式里的 `error?: string` 一类旧字段仍是字符串，由所属模块在读取时转为 `AppError`。

### 并发与线程

全部类型 `Send + Sync + 'static`（`TaskEvent<Output>` 在 `Output` 满足同样约束时）。本 crate 不做文件或网络 IO。`CancellationToken` 可克隆并跨线程，内部同步由 `tokio-util` 提供。`cancel()` 发出请求，接收方在检查点协作停止。 [取消令牌接口](https://docs.rs/tokio-util/0.7.18/tokio_util/sync/struct.CancellationToken.html)

### 稳定性

- 枚举与 `AppError` 字段只增不改。`IdentifierError`、`CodeError`、`TaskEvent`、`ParamValue` 为 `#[non_exhaustive]`。
- `Interrupted` 增加 `resumable` 与 `error` 后，按 `Interrupted { task_id }` 构造或穷尽解构的代码须补全字段或加 `..`。受影响的生产方与消费方是 [providers](providers.md)（媒体恢复）、[local-models](local-models.md)、[media](media.md)、[trumanmap](trumanmap.md) 的任务流，以及 [app](app.md) 的任务中心投影。
- 给 `ParamValue` 增加变体会改变反序列化结果（原先被丢弃的值开始保留），属于线上形状变更，需同时更新本文档的规整规则和 `ui` 的参数格式化。
- `SessionId` 的安全标识字符集与稳定码语法不得放宽或收紧：放宽会让新数据无法被已发布版本读取，收紧会让旧数据无法打开。

## 对其他模块的要求

- 长任务流用 `TaskEvent::Progress` 上报进度，阶段用所属 crate 的 `pub const` `StageCode` 表达。模型目录等长期可查询的业务快照由所属模块定义。`TaskEvent` 的 `Debug` 会输出成功结果 `Output`，只用于测试和进程内诊断，不得写入日志；记录任务时使用 `TaskId` 和状态。
- 越过模块边界、到达 `ui`、任务事件或持久化的失败必须是 `AppError`，带稳定的 `ErrorCode`，`ui` 才能本地化。业务 crate 不得把自己写的句子放进 `external_message`。
- 每个定义 `ErrorCode` 或 `StageCode` 常量的 crate，测试中必须对全部常量调用 `parse` 并断言成功，模块文档的"事件与错误"列出全部码。
- 外部响应或插件回传的错误由所属适配器转换为宿主 `AppError`。使用宿主生成的 `ErrorId`、适配器定义的码与重试策略，只带入协议允许的参数及已清洗的外部消息。`Deserialize` 只校验形状与限值。输入解析失败时记录宿主错误码与编号，Serde 错误原文只在进程内检查。
- 错误在处理处只记一次日志，使用 `"error.code" = %error.code()`、`"error.id" = %error.id()`、`"error.causes"`（`causes()` 用逗号连接）。日志只记录允许的字段，原始错误通过 `source()` 在进程内检查。
- ID 记入日志时用 `task_id = %id`、`session_id = %id`。`logging` 只放行 1 至 20 位十进制数字、相应前缀加这些数字和 UUID 形状的值。其余旧会话名会被过滤。存在关联任务时可用通过白名单的 `task_id` 关联记录。`logging` 自带的 `run_id` 标识应用进程运行；`RunId` 记为 `agent_run_id = %id`，见 [logging 事件词表](logging.md#事件词表)。
- 必须按所属模块的持久化规则访问既有文件，保留文件名。用 `SessionId` 拼接新文件名时加固定前缀；任务、运行和错误 ID 是 UUID，自身符合命名要求。Windows 的保留设备名加扩展名后仍受保留规则约束。 [Windows 文件命名规则](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file)
- 任务被打断时发布 `Interrupted`：能经自己的恢复入口继续时 `resumable` 为真，否则为假并附带 `error`（缺少恢复凭据、任务记录不存在等）。
- 取消必须传播给子任务（用 `child_token()`），并释放占用的资源（文件、子进程、网络请求）。
- 外部系统的标识用所属模块自己的字段保存，不强塞进 `TaskId`。

## 验收与测试

运行 `cargo test -p types`，不依赖其他模块。单元测试在各源文件末尾，线上形状的往返与快照在 `crates/types/tests/types.rs`，快照用 `insta` 的 JSON 快照并屏蔽 `id`。施工单见 [`../tasks/types.md`](../tasks/types.md)。

| 覆盖项 | 通过条件 |
|---|---|
| 标识符 | 四种 ID 的 `new()` 生成小写 UUID v4 且可被 `parse` 接受。混合大小写 UUID 原样往返；旧会话名样本和超过 128 字节的合法会话名可由 `SessionId` 原样往返。`TaskId`、`RunId`、`ErrorId` 拒绝非 UUID 字符串，`SessionId` 拒绝空值及字符集外输入。错误的 `Display` 不含输入。 |
| 稳定码 | `workspace.path_outside_root`、`local_models.downloading` 等合法样本被接受；`a.b.c`、`Agent.x`、`agent.`、`.agent`、`agent.x y`、`agent-x.y`、97 字节样本各返回对应 `CodeError`；与 `logging` 的码校验样本结论一致。 |
| 进度 | 未设置时 `fraction()` 为 `None`；`0.0`、`1.0` 被接受，`-0.0` 规整为 `0.0`；`NaN`、`±inf`、`-0.1`、`1.1` 存为 `None`，设置无效值会清空旧比例；`total == 0` 存为 `None`；`completed > total` 时派生比例为 `1.0` 且原值保留；显式比例优先于派生比例；`with_stage` 保存阶段码。 |
| 任务事件 | 七个变体的 `task_id()` 与 `is_terminal()`；`map_output` 只变换 `Succeeded`，`Interrupted` 的 `resumable` 与 `error` 原样保留。 |
| 取消令牌 | 子令牌随父令牌取消，取消子令牌不影响父令牌。 |
| `AppError` | JSON 往返与快照；`size_of::<AppError>()` 等于一个指针；缺省字段不输出；非法 `id`、`code`、任一 `causes` 项使反序列化失败；浮点、`null`、超出 `i64` 的整数参数被丢弃而整体成功；超限的参数个数、参数文本、原因链和外部消息被截断且不使构建失败，多字节字符不被切断；`ExternalMessage` 的控制字符被删除且保留换行，`params` 文本连换行一并删除；文本清洗表中的双向控制、零宽与不可见格式、行段分隔和标签字符在构造与反序列化中均被删除；`ExternalMessage` 的 `Debug` 固定输出 `ExternalMessage([redacted])`；`Display`、`Debug` 不含参数、外部消息和 `source` 的文本；克隆共享 `source`；反序列化结果无 `source`。 |
| 线程与依赖 | 全部公共类型满足 `Send + Sync + 'static`；`cargo metadata` 显示 `types` 无工作区内部依赖。 |

全部为平台无关测试，CI 的任一平台即可覆盖。`app` 的集成测试负责排队取消只发布一次 `Cancelled`、提前断流、取消与完成竞争、结果未知和终态重取。

## 待定问题

- **完整 `Cf` 判定（所有者问题）**：[文本清洗](#文本清洗)只列出可用于伪装显示的字符，未覆盖 Unicode `Cf` 类的全部成员（如阿拉伯数字标记 U+0600 至 U+0605）。选项：保持现有名单，无新依赖；或改用 `unicode-general-category` 判定整个 `Cf` 类，该 crate 已在 `Cargo.lock` 中由 `rmcp` 引入，许可证 Apache-2.0，引入前须按 [迁移计划 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型) 复核。建议保持名单。
- **保留 U+200C、U+200D（所有者问题）**：保留可避免波斯语等书写系统的文本损坏，代价是 ZWJ 可用于拼接不可见序列。建议删除，与当前规则一致。
- **`Output` 大对象**：成功结果若是大字节块，是否改为返回句柄而不是值，留给 `media` 与 `providers` 的文档决定。本 crate 对 `Output` 无约束，两种做法都不需要改动这里。
