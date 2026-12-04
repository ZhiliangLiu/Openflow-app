# `providers`

> 状态：契约草案　优先级：P1　负责 agent：未分配　类型：业务 crate　位置：`crates/providers/`

## 职责

和模型供应商打交道的全部网络层，不含会话与界面。

- **文本模型**：按协议（`openai-completions`、`openai-responses`、`anthropic-messages`）发请求、流式返回、工具调用分片的拼装、思考增量、用量统计、取消。
- **图片、视频、音频生成**：统一请求形状，提交、轮询、下载、恢复、取消，每个任务独立进度与结果。
- **供应商配置**：自定义供应商（地址、密钥、请求头、协议、模型清单、推理档位映射、上下文上限），模型列表拉取。
- **报价与余额**：生成前的只读估价、账户余额查询。
- **模型能力**：上下文窗口、最大输出、推理档位，以及内置模型目录的推断规则。
- **供应商扩展端口**：第三方供应商适配以 Wasm 插件提供时，通过本模块定义的 trait 接入（实现由 `app` 适配 `plugins`）。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `apps/server/src/utils/ai/provider.ts` | 文本供应商配置结构 `providerSchema`、`getProviderBaseUrl`、推理档位、模型限制 | 配置字段（`apiUrl`、`apiKey`、`headers`、`protocol`、`maxRequestImageBytes`、`maxRequestBytes`、`models[]` 含 `id`、`label`、`contextWindow`、`maxOutputTokens`、`reasoningEfforts`）；请求头校验（名称合法且不区分大小写不重复）；`getProviderBaseUrl` 的规范化（去尾斜杠；Anthropic 去掉末尾 `/v1`，其余根路径补 `/v1`）；推理档位 `off/minimal/low/medium/high/xhigh/max`，缺省为低中高；显式声明的接口值，仅 `off` 可省略；"中转站只继承同 ID 模型共同支持且接口值一致的档位，不猜别名"；`getModelLimits` 的优先级（内置上限表，其次用户配置，其次内置目录同名一致值，兜底 262144 与 32768） | 依赖 `@earendil-works/pi-ai` 的内置模型目录实现（改为自己维护的目录数据） |
| `apps/server/src/utils/ai/modelContextLimits.ts` | 模型上下文与输出上限表，按完整 ID、规范化名与有限别名匹配，具体型号与日期版本优先 | 匹配规则与数据 | 无 |
| `apps/server/src/utils/ai/models.ts` | 拉取供应商模型列表 | 请求头与错误处理 | 无 |
| `apps/server/src/utils/ai/requestFiles.ts`、`billingUsage.ts` | 请求内文件（图片）大小控制、用量 | 图片与请求体大小限制逻辑；用量字段（输入、输出、缓存读、缓存写） | 扣费 |
| `apps/server/src/lib/modelReasoning.ts`、`mediaModelRequest.ts` | 推理档位常量、媒体模型请求构造 | 档位常量 | 无 |
| `packages/providers/types.d.ts`、`index.ts` | **媒体供应商的公共接口**（TS 类型声明）：`ProviderDefinition`（`generateImage/Video/Audio`、`resumeTask`、`processMedia`、`getPrice`、`getBalance`、`checkForUpdates`）、`ImageRequest`、`VideoRequest`、`AudioRequest`、`MediaInput`（`url`、`base64`、`binary`）、`ProviderModel`（模式、尺寸、比例、时长与分辨率映射、音色、`rules` 表单规则）、`ProviderTaskData`（可持久化的恢复数据，禁止含密钥与二进制）、`ProviderPrice`、`ProviderPriceRequest`（参考素材只传元信息）、`ProviderBalance`；`getVideoRatios`（按时长与分辨率合并比例，缺省 16:9、9:16、1:1、4:3、3:4）、`getQuoteTotal`（解析展示价为总额，明确区分"单价"与"总价"） | 请求字段与语义、模式枚举、报价解析规则、恢复语义（接单后立即保存恢复数据，恢复时不重复提交） | 供应商以 TS 源码写成并在 VM 里运行的机制；`this.tool` 里的 `Bun` 与 `fluent-ffmpeg` 工具 |
| `apps/server/src/utils/media/provider.ts` | 媒体供应商文件管理：用户安装的 `.ts` 源码在数据目录 `providers/`，在 VM 里加载；模型清单可替换而保留函数；密钥放在 `settings.mediaProviderConfigs.<id>.apiKey`；强提醒使用 `terminal` 的源码 | 供应商配置存放位置与字段（见数据格式）；模型清单 `mediaModelsSchema`（ID 唯一、最多 2000 个、`type` 为 `text/image/video/audio`、未知字段保留） | **整个"用户 TS 源码供应商"机制**（不兼容，见待定问题） |
| `apps/server/src/utils/media/generation.ts`、`tasks.ts`、`schemas.ts` | 生成流程与任务：检查点 `MediaGenerationCheckpoint`（供应商数据、已得到的 URL 资源、数量、已落盘文件含哈希）；状态 `running/interrupted/succeeded/failed/cancelled`；`isMediaNotSubmitted`（只有宿主确认"尚未调用供应商"才算未提交）；引用媒体顺序处理；只持久化下载地址，二进制直接落盘；失败只回滚本次创建的文件；`resume` 不重复提交；取消幂等 | 检查点语义、恢复、未提交判定、落盘与回滚规则 | 扣费（`billing.ts`、`chargeStatus`、`held`）、多租户身份 |
| `apps/server/src/utils/media/priceReference.ts`、`billing.ts` | 参考素材元信息提取、报价与扣费 | 报价所需元信息 | 扣费 |
| `apps/server/src/routes/ai/`、`routes/providers/`（`media/*`、`models.ts`、`debug/*`） | 路由壳：供应商增删改查、模型列表、调试运行 | 业务行为：保存要带 `revision` 做冲突检测；调试面板入口 | 路由壳 |
| `packages/providerWeb/`、`packages/nodeShared/src/useNodeGeneration.ts`、`mediaModelJob.ts`、`useMediaPrice.ts` | 配置界面数据与节点侧的生成流程 | 参考表单规则与价格提醒的触发条件 | 属于 `ui` / `app` |

## 边界（不做什么）

- **不做会话与 Agent 循环**：消息历史、工具调度、压缩、子 Agent 在 `agent`。本模块只提供"发一次请求、得到流"。
- **不落盘**：生成的字节返回给调用方（`app` 交给 `workspace`）。任务检查点同样以值的形式交给 `app` 持久化。
- **不做界面**：配置表单、价格提醒文案、进度条在 `ui`。
- **不扣费**：账户、网关、计费是多租户范围，不迁移；只保留"报价与余额查询"这类供应商自己的只读能力。
- **不运行供应商脚本**：不嵌入 JS 运行时。第三方供应商适配只能是内置 Rust 适配器、声明式配置，或经端口接入的 Wasm 插件。
- 不依赖 `agent`（反过来 `agent` 可依赖本模块）。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| HTTP | `reqwest`（`rustls`，`stream`） | 与 `MIGRATION_PLAN.md` §3 一致 |
| LLM 供应商层 | `rig`（只用其 provider、streaming、tool 层）；备选自实现 | 阶段 0 验证各供应商的思考增量与工具参数分片；不满足则自实现三种协议 |
| SSE | `eventsource-stream` 或 `reqwest-eventsource` | 流式解析 |
| 序列化 | `serde`、`serde_json` | |
| 异步 | `tokio`、`futures` | |
| 时间 | `time` 或标准库 | 超时与轮询退避 |
| 错误 | `thiserror` | |

依赖规则见 [`../AGENTS.md`](../AGENTS.md)。

## 设计

### 三条请求路径

1. **文本**：`TextClient::stream(request, cancel)` 返回事件流。事件包括文本增量、思考增量、工具调用开始、工具参数增量、工具调用完成、用量、结束原因、错误。三种协议映射到同一事件类型；工具参数分片按供应商差异拼装后再对外给出完整 JSON。
2. **媒体生成**：`MediaClient::generate(request, cancel)` 返回 `TaskEvent` 流（`types`）。同步供应商直接返回结果；异步供应商"提交、保存恢复数据、轮询、下载"。接单成功后立即通过 `TaskEvent` 之外的回调把 `ProviderTaskData` 交给 `app` 持久化（见端口）；恢复时调用 `resume`，不得重复提交。
3. **查询类**：报价、余额、模型列表、更新检查，都是一次请求加结果，可取消。

### 供应商的三种来源

| 来源 | 说明 |
|---|---|
| 内置 Rust 适配器 | 随应用发布的主流供应商（媒体生成各平台）；实现 `MediaProvider` trait |
| 声明式配置 | 文本供应商靠配置（地址、协议、模型、推理档位映射）即可；媒体供应商若协议简单，可用声明式"请求模板加响应映射"（范围待定） |
| 插件适配器 | 通过端口 `MediaProviderPlugin` 接入 Wasm 插件，`app` 把 `plugins` 的组件包装成该 trait |

### 密钥

密钥只在内存中以 `logging::Secret` 保存与传递，不写日志；设置里的位置与旧版相同（`settings.json`），写入走 `workspace`。错误信息里的密钥与 URL 查询参数在返回前清洗（旧版 `errorMessage` 做同样的事）。

### 取消与超时

所有请求带 `CancellationToken`，取消时中止 HTTP 请求并停止轮询。每类请求有默认超时，读取错误正文最多 16 KB、3 秒（与旧版一致）。取消必须幂等。

### 恢复

`ProviderTaskData` 是供应商私有的 JSON（不得含密钥、凭据、二进制、运行时对象）。任务检查点结构保持旧版语义（供应商数据、已得到的 URL 资源、数量、已落盘文件及哈希），以便旧的未完成任务能在新版继续（可行性见待定问题）。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
pub struct TextClient { }
impl TextClient {
    pub fn new(config: ProviderConfig, secret: Secret<String>) -> Result<Self, ProviderError>;
    pub async fn stream(&self, request: TextRequest, cancel: CancellationToken)
        -> Result<impl Stream<Item = Result<TextEvent, ProviderError>>, ProviderError>;
    pub async fn list_models(&self, cancel: CancellationToken) -> Result<Vec<ProviderModel>, ProviderError>;
}

pub struct ProviderConfig {
    pub api_url: Url,
    pub protocol: Protocol,
    pub headers: Vec<(String, String)>,
    pub models: Vec<ModelConfig>,
    pub max_request_bytes: Option<u64>,
    pub max_request_image_bytes: Option<u64>,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub enum Protocol { OpenAiCompletions, OpenAiResponses, AnthropicMessages }

pub struct ModelConfig {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub reasoning_efforts: ReasoningEfforts,
}

pub enum ReasoningEfforts { Inherit, Disabled, Explicit(BTreeMap<ThinkingLevel, Option<String>>) }

pub enum ThinkingLevel { Off, Minimal, Low, Medium, High, Xhigh, Max }

pub fn model_limits(provider_id: &str, model: &ModelConfig) -> ModelLimits;
pub fn model_reasoning(provider_id: &str, model: &ModelConfig, protocol: Protocol) -> ModelReasoning;

#[non_exhaustive]
pub struct TextRequest {
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub thinking: ThinkingLevel,
    pub max_output_tokens: Option<u64>,
}

#[non_exhaustive]
pub enum TextEvent {
    TextDelta { text: String },
    ThinkingDelta { text: String },
    ToolCallStarted { id: String, name: String },
    ToolCallArguments { id: String, delta: String },
    ToolCallFinished { id: String, arguments: serde_json::Value },
    Usage(TokenUsage),
    Finished { reason: FinishReason },
}

pub struct TokenUsage { pub input: u64, pub output: u64, pub cache_read: u64, pub cache_write: u64 }

pub struct MediaClient { }
impl MediaClient {
    pub fn new(registry: ProviderRegistry) -> Self;
    pub fn generate(&self, request: MediaRequest, resume: Option<ProviderTaskData>, cancel: CancellationToken)
        -> (TaskId, impl Stream<Item = TaskEvent<Vec<GeneratedMedia>>>);
    pub async fn price(&self, request: PriceRequest, cancel: CancellationToken) -> Result<Option<ProviderPrice>, ProviderError>;
    pub async fn balance(&self, provider_id: &str, cancel: CancellationToken) -> Result<ProviderBalance, ProviderError>;
}

#[non_exhaustive]
pub enum MediaRequest { Image(ImageRequest), Video(VideoRequest), Audio(AudioRequest) }

pub struct GeneratedMedia { pub kind: MediaKind, pub source: MediaSource, pub mime_type: String }
pub enum MediaSource { Url(Url), Bytes(Vec<u8>) }
```

- `TextRequest.messages` 的 `Message` 形状只描述一次请求需要的内容（角色、文本块、图片、工具调用与结果），不是会话持久化格式；会话格式在 `agent`。
- `ImageRequest`、`VideoRequest`、`AudioRequest` 字段对应旧版 TS 接口：`prompt`、`images`、`mask`、`n`、`ratio`、`size`、`quality`、`output_format`；视频的 `mode`、首尾帧、各类参考、`duration`、`resolution`、`generate_audio`、`watermark`；音频的 `text`、`prompt`、参考音频与转写、`voice`、`speed`、`volume`、`pitch`、`emotion`、`language`、`normalize_text`、`format`、`sample_rate`、`bitrate_kbps`；每个请求有 `model` 与供应商专属 `other`。
- `MediaInput` 的三种来源 `Url`、`Base64`、`Bytes` 保留。

### 需要的端口

```rust
pub trait MediaProviderPlugin: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;
    async fn generate(&self, request: MediaRequest, context: PluginContext) -> Result<Vec<GeneratedMedia>, ProviderError>;
    async fn resume(&self, data: ProviderTaskData, context: PluginContext) -> Result<Vec<GeneratedMedia>, ProviderError>;
    async fn price(&self, request: PriceRequest, context: PluginContext) -> Result<Option<ProviderPrice>, ProviderError>;
    async fn balance(&self, context: PluginContext) -> Result<ProviderBalance, ProviderError>;
}

pub trait TaskCheckpointSink: Send + Sync {
    async fn save(&self, task_id: &TaskId, data: ProviderTaskData) -> Result<(), ProviderError>;
}
```

- `MediaProviderPlugin` 由 `app` 用 `plugins` 的 Wasm 组件实现并注册；测试用内存假实现。
- `TaskCheckpointSink` 由 `app` 实现（写到 `workspace`）；接单后必须等待保存完成再继续轮询。

### 事件与错误

`ProviderError`（`#[non_exhaustive]`，稳定码）：

| 变体 | 稳定码 | 含义 |
|---|---|---|
| `InvalidConfig` | `providers.invalid_config` | 地址、请求头、协议、模型配置无效 |
| `Unauthorized` | `providers.unauthorized` | 密钥无效或权限不足（401、403） |
| `RateLimited` | `providers.rate_limited` | 限流，带建议重试秒数 |
| `InsufficientBalance` | `providers.insufficient_balance` | 额度不足（402 等） |
| `Network` | `providers.network` | 连接失败、超时 |
| `Server` | `providers.server_error` | 5xx，可重试 |
| `BadResponse` | `providers.bad_response` | 响应无法解析 |
| `Unsupported` | `providers.unsupported` | 模型或模式不支持，如没有视频生成能力 |
| `RequestTooLarge` | `providers.request_too_large` | 超过 `max_request_bytes` 或图片上限 |
| `NotSubmitted` | `providers.not_submitted` | 宿主确认尚未调用供应商（可安全重试） |
| `TaskFailed` | `providers.task_failed` | 供应商给出明确失败终态 |
| `Cancelled` | `providers.cancelled` | 被取消 |

每个变体带可重试标记。错误消息进入日志前清洗密钥与 URL 查询参数。

### 数据格式

- **文本供应商**：`settings.json` 的 `settings.customProviders[]`，字段见 master 参考；未知字段保留；`apiKey` 明文存放（沿用旧格式，是否迁移到系统钥匙串见待定问题）。
- **媒体供应商配置**：`settings.mediaProviderConfigs.<id>`（含 `apiKey` 与供应商规则字段）。
- **媒体供应商源码**（旧版 `<数据目录>/providers/*.ts`）：**不兼容**，见待定问题；本模块不读取这些源码，只在迁移界面里把它们列出来。
- **任务检查点**：见 `MediaGenerationCheckpoint` 的结构；字段名保留，未知字段保留。
- 模型清单 `models[]`：`id`、`label`、`type`、`rules`、`imageSizes`、`imageRatios`、`durationResolutionMap`、`voices`、其余未知字段保留，ID 唯一，最多 2000 个。

### 并发与线程

全部 `async`，运行在 `tokio` 运行时上；调用方不在 UI 线程等待。`TextClient` 与 `MediaClient` 可克隆（内部共享连接池）。流可被丢弃以取消，丢弃与 `cancel` 等价。媒体任务并发由调用方控制；本模块对同一供应商的并发请求不做全局限制，但遵守限流响应。

### 稳定性

`TextEvent`、`MediaRequest`、`ProviderError` 为 `#[non_exhaustive]`。新增供应商是新增适配器，不改契约。

## 对其他模块的要求

- `agent` 只依赖 `TextClient`、`TextRequest`、`TextEvent`（这是仅有的内部依赖边）。
- `app` 负责持久化检查点、把生成结果交给 `workspace`，并把价格提醒、余额等转给 `ui`。
- 不在日志中记录提示词、回复与文件内容，只记录模型 ID、协议、字节数、耗时、结束原因、重试次数。

## 验收与测试

`cargo test -p providers`，所有 HTTP 用本地假服务器（`wiremock` 或 `httpmock`），不访问真实供应商：

- **文本流**：三种协议各自的真实响应录像（`tests/fixtures/`，已脱敏）回放，事件序列用 `insta` 快照；思考增量、工具参数分片拼装、并行工具调用、用量统计、结束原因。
- **推理档位**：`model_reasoning` 对照 master 的用例：未知模型缺省低中高、显式 `false` 关闭、显式接口值、中转站取交集且接口值一致；Anthropic 显式 effort 的兼容开关。
- **模型限制**：`model_limits` 的优先级与兜底值。
- **请求头与地址**：非法请求头、重复（大小写）、`getProviderBaseUrl` 的各协议规范化。
- **取消与超时**：流进行中取消，连接被关闭；轮询中取消；取消幂等。
- **媒体任务**：同步与异步供应商；接单后立即写检查点且写完才继续；恢复不重复提交；明确失败终态；`NotSubmitted` 判定；下载分片与哈希；失败回滚。
- **报价解析**：`getQuoteTotal` 的用例（总价、单价、区间、货币符号、过长小数）与 master 逐项一致。
- **错误清洗**：密钥与 URL 查询参数不出现在错误信息和日志里（固定样本检查）。
- **日志**：没有请求或响应正文进入 `info` 及以上。
- 真实供应商联调不进 CI，只在手动清单里列出。

## 待定问题

- **旧 `.ts` 媒体供应商源码**（仅所有者可决定）：不兼容。选项：（a）全部改为内置 Rust 适配器加 Wasm 插件，给出迁移指南与弃用时间表（建议）；（b）提供声明式请求模板格式承接简单供应商。需要决定内置适配器清单（先查看用户实际使用的供应商）。
- **Rig 是否满足**：阶段 0 逐供应商验证思考增量与工具参数分片；不满足时自实现三种协议，范围与工作量需要重估。
- **密钥存放**：沿用 `settings.json` 明文（0600）还是迁移到系统钥匙串（`keyring`）。建议保留文件格式兼容，并提供可选的钥匙串。
- **未完成的旧任务能否恢复**：取决于检查点里供应商私有数据对新适配器是否有意义；建议只恢复内置适配器同名供应商，其他标记为已中断。
- **内置模型目录**：旧版依赖 `pi-ai` 的目录。需要决定数据来源与更新方式（随版本发布的 JSON）。
- **媒体供应商声明式模板的范围**：是否做、做到什么程度。
