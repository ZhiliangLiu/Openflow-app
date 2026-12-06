# `providers`

> 优先级：P1　负责 agent：未分配　类型：业务 crate　位置：`crates/providers/`

## 职责

和模型供应商打交道的全部网络层，不含会话与界面。

- **文本模型**：按协议（`openai-completions`、`openai-responses`、`anthropic-messages`）发请求、流式返回、工具调用分片的拼装、思考增量、用量统计、取消。
- **图片、视频、音频生成**：统一请求形状，提交、轮询、下载、恢复、取消，每个任务独立进度与结果。媒体适配来源包括内置 Rust、声明式模板与 Wasm 插件。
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
| `apps/server/src/utils/media/provider.ts` | 媒体供应商文件管理：用户安装的 `.ts` 源码在数据目录 `providers/`，在 VM 里加载；模型清单可替换而保留函数；密钥放在 `settings.mediaProviderConfigs.<id>.apiKey`；强提醒使用 `terminal` 的源码 | 供应商配置存放位置与字段（见数据格式）；模型清单 `mediaModelsSchema`（ID 唯一、最多 2000 个、`type` 为 `text/image/video/audio`、未知字段保留） | **整个"用户 TS 源码供应商"机制**（替代方式见[供应商迁移](#供应商迁移)） |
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
| LLM 供应商层 | `rig-core` 的协议层，后备 `genai` | 用同一组脱敏响应录制验证三种协议的请求头、图片、思考、工具分片、用量及取消。Rig 有缺口时，用相同用例评估 genai，再决定是否需要补齐特定协议 |
| SSE | `eventsource-stream` 或 `reqwest-eventsource` | 流式解析 |
| 序列化 | `serde`、`serde_json` | |
| 异步 | `tokio`、`futures` | |
| 时间 | `time` 或标准库 | 超时与轮询退避 |
| 错误 | `thiserror` | |

依赖规则见 [`../AGENTS.md`](../AGENTS.md)。

## 设计

### 三条请求路径

1. **文本**：`TextClient::stream(request, cancel)` 返回事件流。事件包括文本增量、思考增量、工具调用开始、工具参数增量、工具调用完成、用量、结束原因、错误。三种协议映射到同一事件类型；工具参数分片按供应商差异拼装后再对外给出完整 JSON。
2. **媒体生成**：`app` 分配任务 ID 后，`MediaClient::generate` 返回 `TaskEvent` 流。同步供应商返回结果，异步供应商提交、保存远端任务标识、轮询、下载。检查点经 `TaskCheckpointSink` 等待确认，恢复从 `resume` 进入。
3. **查询类**：报价、余额、模型列表、更新检查，都是一次请求加结果，可取消。

### 文本协议验收门槛

| 协议 | 请求和模型发现 | 流式差异 |
|---|---|---|
| OpenAI Chat Completions | `/chat/completions`、`/models` | 按选择和工具索引关联调用 ID，合并文本、思考和工具参数增量，接收结束原因后的最终用量。 |
| OpenAI Responses | `/responses`、`/models` | 区分输出项 ID 和供工具结果回传的调用 ID。按输出项合并参数，完整参数事件用于核对已有分片。 |
| Anthropic Messages | `/v1/messages`、`/v1/models` | 按内容块索引关联调用 ID，按起止事件闭合块。模型列表支持游标分页，拒绝缺失或重复游标。 |

协议事件、字段与请求示例参照供应商文档。 [OpenAI Chat Completions](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) · [OpenAI Responses 流事件](https://developers.openai.com/api/reference/resources/responses/streaming-events) · [Anthropic Messages 流事件](https://platform.claude.com/docs/en/build-with-claude/streaming) · [Anthropic 模型列表](https://platform.claude.com/docs/en/api/models/list)

路径拼接沿用 `getProviderBaseUrl` 的旧网关前缀规则。模型查询对旧版 `fetchProviderModels` 验证默认认证及自定义请求头、标签与模型上限映射、去重、取消和 30 秒的总超时。禁用自动重定向。

每个文本请求使用单个输出选择。独立缓冲交错调用的分片，仅对收到协议完成边界且可解析为 JSON 对象的调用发布 `ToolCallFinished`。空参数必须由协议明确表示为空对象。无调用 ID、冲突的完成内容、未闭合的调用、非法 JSON 或缺少结束标记的断流以 `BadResponse` 终止。先归一化最终用量，再发唯一的 `Finished`。失败和取消由错误结束流，保留此前已交付的增量。协议要求后续请求回传的签名或加密推理数据用 `ReasoningReplay` 原样交给调用方，与相应思考块关联，只回传给原协议与供应商，且按会话内容处理。`providers` 管工具参数的线协议解析，`agent` 验证工具 schema 并决定执行时机。

以同一组脱敏请求断言和 SSE 回放测试 Rig。三协议都须通过地址与请求头、推理档位、图片与请求预算、思考增量、交错工具分片、用量、结束原因和取消。任一协议出现缺口时，仅针对该协议用相同矩阵测试 genai。优先使用通过的 Rig 实现，其次使用通过的 genai 实现。两者都失败时记录缺口，限定在现有 HTTP/SSE 层补齐该协议差异，再跑整套矩阵。具体依赖在原型验收后锁定。

### 供应商迁移

| 来源 | 用途 |
|---|---|
| 内置 Rust 适配器 | 为盘点后选定的优先供应商实现定制协议，包含该供应商支持的查询与恢复。 |
| 声明式模板 | 用固定 HTTP 操作和 JSON 字段映射覆盖简单媒体协议。 |
| Wasm 插件 | 通过 `MediaProviderPlugin` 提供模板无法表达的协议。由 `app` 适配 `plugins`。 |

由 `app` 列出旧 `providers/*.ts` 的有效文件名和配置 ID。旧文件原样保留，迁移按供应商 ID 显式选定并验证一种新适配来源，再复用用户已配置的模型、表单与凭据。读取配置或列出旧条目不执行旧脚本。每个 ID 只允许一个活动适配来源。旧检查点先核对已发布产物，再由声明支持该旧格式的同 ID 适配器解析恢复数据。仅同名或只保留旧配置不足以证明可以恢复。

### 声明式媒体模板

版本 1 为 UTF-8 JSON。由 `app` 读取和保存，通过 `ProviderRegistry::register_template` 传入字节及独立凭据。解析和完整校验成功后才允许发送请求。模板文档的形状如下。同一媒体类型在 `operations` 内使用其小写类型名。

| 字段 | 契约 |
|---|---|
| `version`、`id`、`models` | `version` 为 1，ID 与注册项相同。模型沿用媒体模型清单。模型 ID 必须唯一。 |
| `baseUrl`、`headers`、`authentication` | 固定 HTTP(S) 基地址，禁止用户信息、查询和片段。自定义请求头按大小写无关校验。认证支持无凭据、Bearer 或固定名称请求头，凭据由宿主注入，认证头和自定义头重名时拒绝注册。 |
| `operations` | 按图片、视频、音频分别声明 `generate` 和可选的 `price`。至少有一项生成能力，余额使用顶层可选 `balance`，同一供应商只有一个查询定义。 |
| 请求模板 | 生成提交固定为 `POST`，其他操作固定 `GET` 或 `POST`。请求使用固定相对路径，`GET` 只能有查询参数。任务查询的路径可含单独的 `{remoteId}` 段，参数作为单段百分号编码。查询及 JSON 请求体的字段值是常量或来自受支持请求字段的 JSON Pointer。保留值类型，缺失的必需字段报错。 |
| 同步响应映射 | 从 JSON 响应选取有序资源数组；每项映射 URL 与 MIME 类型。 |
| 异步响应映射 | 提交响应映射非空远端任务 ID。固定 `GET` 轮询配置映射状态、可选进度和最终资源。等待、成功和失败状态值均显式且互斥。未知状态及缺失必要字段为响应错误。 |
| 只读响应映射 | 报价映射 `ProviderPrice`，余额映射 `ProviderBalance`。素材引用只允许报价所需的元信息。 |

同步图片模板示例使用占位域名。响应 `{"output":[{"url":"https://example.invalid/image.png","mime":"image/png"}]}` 映射为一项 PNG 产物。

```json
{
  "version": 1,
  "id": "example",
  "baseUrl": "https://example.invalid/v1",
  "authentication": { "type": "bearer" },
  "models": [{ "id": "image-1", "label": "Image", "type": "image" }],
  "operations": {
    "image": {
      "generate": {
        "request": {
          "method": "POST",
          "path": "images",
          "json": {
            "model": { "from": "/model" },
            "prompt": { "from": "/prompt" }
          }
        },
        "response": {
          "type": "sync",
          "assets": "/output",
          "assetUrl": "/url",
          "assetMimeType": "/mime"
        }
      }
    }
  }
}
```

映射值用 `{"from":"/field"}` 引用输入或用 `{"const":value}` 表达常量。允许省略的输入在引用中标 `"optional":true`。轮询型 `generate.response` 使用 `"type":"async"`、`remoteId` 与 `poll`。其中 `poll` 含 `request`、`status`、`pending`、`succeeded`、`failed`，可选 `progress`，以及相同的资源选择字段。状态映射的三个分类各用互斥的非空字符串数组。报价和余额使用相同的 `request` 结构，`response` 的各成员以相应响应字段名映射单个 JSON Pointer。请求相对路径拼接保留基地址前缀，拒绝绝对路径、协议相对路径和解码后可改变路径层次的分隔符或点段。产物下载仅接受与基地址同源或宿主显式授权的固定 HTTPS 来源，逐次校验规范化后的协议、主机和端口，拒绝用户信息及片段。模板导入后由宿主确认该来源，响应内容不能新增网络授权。

版本 1 将字段引用限定为 JSON Pointer 的对象键与数组索引，脚本、表达式、流程跳转以及动态网络目的地均不属于模板格式。提交、轮询和只读请求仅发往配置的基地址；禁用重定向。产物 URL 以无供应商认证的 GET 下载，遵守相同的响应大小约束与取消信号。输入中的远端媒体 URL 可按映射原值交给供应商。模板执行器使用共用媒体流程，远端任务 ID 落盘后才能轮询，超时和未知状态保留检查点。模板版本 1 没有提交幂等能力声明，因此它的结果未知任务只查询或转交用户核对。更换模板、目标地址或凭据后，检查点身份不匹配即停止网络恢复。

### 密钥

密钥只在内存中以 `logging::Secret` 保存与传递，不写日志；设置里的位置与旧版相同（`settings.json`），写入走 `workspace`。错误信息里的密钥与 URL 查询参数在返回前清洗（旧版 `errorMessage` 做同样的事）。

### 取消与超时

所有请求带 `CancellationToken`，取消时中止本地请求并停止轮询。取消前已发送的生成请求仍可能在远端执行。只有送出前确知未提交，或有远端明确取消终态时，才报告确定的取消。读取错误正文最多 16 KiB、3 秒。模型列表和媒体元数据响应按 8 MiB 上限读取，单件媒体的下载或解码上限是旧版的 100 MiB。轮询间隔起始 1 秒、最大 30 秒，总等待上限 30 分钟，超过则保留检查点。只读请求对临时网络错误、429 或 5xx 最多重试两次，并受操作总超时与取消限制。

### 恢复

`MediaCheckpoint` 是由应用保存的版本化恢复记录。保留旧版 `MediaGenerationCheckpoint` 中的供应商数据、产物地址、数量、相对文件路径与哈希，另带提交阶段及适配器支持时的幂等作用域、键与有效期。凭据、原始请求或响应正文、含令牌的下载地址和二进制不写入检查点。无法安全持久化的下载地址由支持的适配器重新取回。

1. `app` 在加载检查点前确认持有任务所属工作区的独占编辑租约，并按 `TaskId` 取得进程内执行权，覆盖首次提交和恢复，直到在途请求完成且本次状态写入结束。首次检查点按全局任务 ID 独占创建，已有检查点使用修订比较，冲突先重读。发送前持久保存准备提交的记录，保存失败时可证明未提交。重启时无持久证据证明未发送的准备记录按结果未知处理。
2. 发送后超时、连接中断、5xx、无法解析确认响应或写检查点失败，将任务置为 `ResultUnknown`。接单后优先把远端任务 ID 持久化，再开始轮询。写入失败时把已知远端 ID 留在当前运行的恢复状态中，明确暴露持久化失败。得到最终资源列表后先保存结果数量、索引及可持久化的资源定位，再下载。已明确的远端失败或取消按对应终态收尾。取消或超时只停止本地等待时保留已知结果证据。
3. `app` 通过工作区核对任务归属和已发布产物的文件身份、相对路径、大小与哈希。已知预期数量且完整覆盖其索引时，`app` 直接复用产物。部分成功时传入已验证索引，`providers` 只返回缺失项，保留从 0 开始的原始索引。恢复得到的结果列表如数量变化、索引重复或越界即中止，保留所有已发布文件。适配器在重新查询或刷新下载地址时必须保持同一任务的产物顺序。
4. 部分恢复的网络请求先验证适配器与原连接身份。优先使用同一任务的已保存资源，再使用已知远端 ID 查询或刷新资源。已知远端 ID 但查询失败、过期或被拒绝时仍保留该证据。仅当阶段为 `Prepared`、从未取得远端 ID 且供应商明确承诺该端点支持幂等提交时，才核验能否重放同一负载。核对适配作用域、原始请求摘要、原键和未过期的有效期。重放使用原键，且仍受同一任务的独占执行权保护。

## 契约（Contracts）

### 对外提供

以下签名使用 `futures::future::BoxFuture` 和 `futures::stream::BoxStream`。

```rust
pub struct TextClient { }
impl TextClient {
    pub fn new(config: ProviderConfig, secret: Secret<String>) -> Result<Self, ProviderError>;
    pub async fn stream(&self, request: TextRequest, cancel: CancellationToken)
        -> Result<BoxStream<'static, Result<TextEvent, ProviderError>>, ProviderError>;
    pub async fn list_models(&self, cancel: CancellationToken) -> Result<Vec<ProviderModel>, ProviderError>;
}

pub struct ProviderConfig {
    pub id: String,
    pub api_url: Url,
    pub protocol: Protocol,
    pub headers: Vec<(String, String)>,
    pub models: Vec<ModelConfig>,
    pub max_request_bytes: Option<u64>,
    pub max_request_image_bytes: Option<u64>,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl ProviderConfig {
    pub fn new(id: String, api_url: Url, protocol: Protocol) -> Self;
    pub fn with_headers(self, headers: Vec<(String, String)>) -> Self;
    pub fn with_models(self, models: Vec<ModelConfig>) -> Self;
    pub fn with_request_limits(self, request_bytes: Option<u64>, image_bytes: Option<u64>) -> Self;
}

pub enum Protocol { OpenAiCompletions, OpenAiResponses, AnthropicMessages }

pub struct ModelConfig {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub reasoning_efforts: ReasoningEfforts,
}

impl ModelConfig {
    pub fn new(id: String, label: String) -> Self;
    pub fn with_output_limits(self, context_window: Option<u64>, max_output_tokens: Option<u64>) -> Self;
    pub fn with_reasoning_efforts(self, reasoning_efforts: ReasoningEfforts) -> Self;
}

pub enum ReasoningEfforts { Inherit, Disabled, Explicit(BTreeMap<ThinkingLevel, Option<String>>) }

pub enum ThinkingLevel { Off, Minimal, Low, Medium, High, Xhigh, Max }

pub fn model_limits(provider_id: &str, model: &ModelConfig) -> ModelLimits;
pub fn model_reasoning(provider_id: &str, model: &ModelConfig, protocol: Protocol) -> ModelReasoning;

pub struct TextRequest {
    model: String,
    system: Option<String>,
    messages: Vec<Message>,
    tools: Vec<ToolDefinition>,
    thinking: ThinkingLevel,
    max_output_tokens: Option<u64>,
}

impl TextRequest {
    pub fn new(model: String, messages: Vec<Message>) -> Self;
    pub fn with_system(self, system: String) -> Self;
    pub fn with_tools(self, tools: Vec<ToolDefinition>) -> Self;
    pub fn with_thinking(self, thinking: ThinkingLevel) -> Self;
    pub fn with_max_output_tokens(self, max_output_tokens: u64) -> Self;
}

#[non_exhaustive]
pub enum TextEvent {
    TextDelta { block_id: String, text: String },
    ThinkingDelta { block_id: String, text: String },
    ReasoningReplay { block_id: String, data: ReasoningReplay },
    ToolCallStarted { id: String, name: String },
    ToolCallArguments { id: String, delta: String },
    ToolCallFinished { id: String, arguments: serde_json::Value },
    Usage(TokenUsage),
    Finished { reason: FinishReason },
}

pub struct TokenUsage { pub input: u64, pub output: u64, pub cache_read: u64, pub cache_write: u64 }

#[non_exhaustive]
pub enum FinishReason { Stop, ToolCalls, Length, ContentFilter, Other(String) }

pub struct ModelLimits { pub context_window: u64, pub max_output_tokens: u64 }
pub struct ModelReasoning { pub levels: Vec<ThinkingLevel>, pub wire_values: BTreeMap<ThinkingLevel, String> }
pub struct ToolDefinition { pub name: String, pub description: String, pub parameters: serde_json::Value }
pub struct Message { pub role: MessageRole, pub blocks: Vec<MessageBlock> }
impl Message { pub fn new(role: MessageRole, blocks: Vec<MessageBlock>) -> Self; }
impl ToolDefinition {
    pub fn new(name: String, description: String, parameters: serde_json::Value) -> Self;
}
pub enum MessageRole { User, Assistant, Tool }
pub struct ReasoningReplay {
    pub provider_id: String,
    pub protocol: Protocol,
    pub data: serde_json::Value,
}
#[non_exhaustive]
pub enum MessageBlock {
    Text(String),
    Image { mime_type: String, input: MediaInput },
    Thinking { text: String, replay: Option<ReasoningReplay> },
    ToolCall { id: String, name: String, arguments: serde_json::Value },
    ToolResult { id: String, text: String, images: Vec<MediaInput>, failed: bool },
}

pub struct MediaClient { }
impl MediaClient {
    pub fn new(registry: ProviderRegistry, checkpoints: Arc<dyn TaskCheckpointSink>) -> Self;
    pub fn generate(&self, task_id: TaskId, request: MediaRequest, cancel: CancellationToken)
        -> impl Stream<Item = TaskEvent<Vec<GeneratedMedia>>>;
    pub fn resume(
        &self,
        task_id: TaskId,
        checkpoint: MediaCheckpoint,
        verified_indices: BTreeSet<usize>,
        verified_request: Option<MediaRequest>,
        cancel: CancellationToken,
    )
        -> impl Stream<Item = TaskEvent<Vec<GeneratedMedia>>>;
    pub async fn price(&self, request: PriceRequest, cancel: CancellationToken) -> Result<Option<ProviderPrice>, ProviderError>;
    pub async fn balance(&self, provider_id: &str, cancel: CancellationToken) -> Result<ProviderBalance, ProviderError>;
    pub async fn check_for_updates(&self, provider_id: &str, cancel: CancellationToken)
        -> Result<Option<ProviderUpdate>, ProviderError>;
}

pub struct ProviderRegistry { }
impl ProviderRegistry {
    pub fn new() -> Self;
    pub fn register_builtin(&mut self, config: MediaProviderConfig, secret: Secret<String>) -> Result<(), ProviderError>;
    pub fn register_template(&mut self, config: MediaProviderConfig, document: &[u8], secret: Secret<String>) -> Result<(), ProviderError>;
    pub fn register_plugin(&mut self, plugin: Arc<dyn MediaProviderPlugin>) -> Result<(), ProviderError>;
    pub fn list_providers(&self) -> Vec<ProviderDescriptor>;
}

pub struct MediaProviderConfig {
    pub id: String,
    pub connection_revision: String,
    pub settings: serde_json::Map<String, serde_json::Value>,
}

#[non_exhaustive]
pub enum MediaSubmission {
    Complete(Vec<GeneratedMedia>),
    Accepted(ProviderTaskData),
}

#[non_exhaustive]
pub enum MediaPoll {
    Pending(Option<f32>),
    Complete(Vec<GeneratedMedia>),
    Failed(ProviderError),
    Cancelled,
}

pub struct ProviderTaskData {
    pub remote_id: String,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[non_exhaustive]
pub enum SubmissionStage { Prepared, Accepted, ResultsAvailable }

pub struct MediaCheckpoint {
    pub version: u32,
    pub provider_id: String,
    pub adapter_identity: String,
    pub connection_revision: String,
    pub stage: SubmissionStage,
    pub provider_data: Option<ProviderTaskData>,
    pub assets: Vec<CheckpointAsset>,
    pub asset_count: Option<usize>,
    pub files: Vec<CheckpointFile>,
    pub idempotency: Option<IdempotencyRecord>,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub struct CheckpointAsset { pub index: usize, pub url: Url, pub mime_type: String }
pub struct CheckpointFile { pub index: usize, pub path: String, pub bytes: u64, pub hash: String }
pub struct IdempotencyRecord {
    pub scope: String,
    pub key: String,
    pub expires_at: i64,
    pub request_hash: String,
}

pub struct ProviderDescriptor {
    pub id: String,
    pub label: String,
    pub version: String,
    pub models: Vec<ProviderModel>,
    pub supports_price: bool,
    pub supports_balance: bool,
}

pub struct ProviderPrice { pub price: String, pub tips: String, pub total_amount: Option<f64> }
pub struct ProviderBalance {
    pub balance: f64,
    pub unit: String,
    pub key_balance: KeyBalance,
    pub total_consumption: Option<f64>,
    pub total_recharge: Option<f64>,
}

pub enum KeyBalance { Unavailable, Unlimited, Limited(f64) }
pub enum MediaKind { Image, Video, Audio }
pub enum MediaInput { Url(Url), Base64(String), Bytes(Vec<u8>) }
pub struct ProviderModel {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub media: Option<MediaKind>,
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub struct PriceReference {
    pub mime_type: String,
    pub size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration: Option<f64>,
    pub frame_rate: Option<f64>,
}

pub struct PriceRequest {
    pub provider_id: String,
    pub model: String,
    pub kind: MediaKind,
    pub parameters: serde_json::Map<String, serde_json::Value>,
    pub references: BTreeMap<String, Vec<PriceReference>>,
}
pub struct ProviderUpdate { pub version: String, pub url: Url }

#[non_exhaustive]
pub enum MediaRequest { Image(ImageRequest), Video(VideoRequest), Audio(AudioRequest) }

pub struct MediaSelection {
    pub provider_id: String,
    pub model: String,
    pub other: serde_json::Map<String, serde_json::Value>,
}

pub struct ImageRequest {
    pub selection: MediaSelection,
    pub prompt: String,
    pub images: Vec<MediaInput>,
    pub mask: Option<MediaInput>,
    pub n: Option<u32>,
    pub ratio: Option<String>,
    pub size: Option<String>,
    pub quality: Option<String>,
    pub output_format: Option<String>,
}

pub struct VideoRequest {
    pub selection: MediaSelection,
    pub prompt: String,
    pub mode: Option<String>,
    pub images: Vec<MediaInput>,
    pub videos: Vec<MediaInput>,
    pub audios: Vec<MediaInput>,
    pub first_frame: Option<MediaInput>,
    pub last_frame: Option<MediaInput>,
    pub duration: Option<f64>,
    pub ratio: Option<String>,
    pub resolution: Option<String>,
    pub generate_audio: Option<bool>,
    pub watermark: Option<bool>,
}

pub struct AudioRequest {
    pub selection: MediaSelection,
    pub text: Option<String>,
    pub prompt: Option<String>,
    pub audios: Vec<AudioReference>,
    pub images: Vec<MediaInput>,
    pub voice: Option<String>,
    pub speed: Option<f64>,
    pub volume: Option<f64>,
    pub pitch: Option<f64>,
    pub emotion: Option<String>,
    pub language: Option<String>,
    pub normalize_text: Option<bool>,
    pub format: Option<String>,
    pub sample_rate: Option<u32>,
    pub bitrate_kbps: Option<u32>,
}

impl MediaSelection {
    pub fn new(provider_id: String, model: String) -> Self;
    pub fn with_other(self, other: serde_json::Map<String, serde_json::Value>) -> Self;
}

impl ImageRequest { pub fn new(selection: MediaSelection, prompt: String) -> Self; }
impl VideoRequest { pub fn new(selection: MediaSelection, prompt: String) -> Self; }
impl AudioRequest {
    pub fn new(selection: MediaSelection, text: Option<String>, prompt: Option<String>)
        -> Result<Self, ProviderError>;
}

pub struct AudioReference { pub input: MediaInput, pub text: Option<String> }

pub struct GeneratedMedia {
    pub index: usize,
    pub kind: MediaKind,
    pub source: MediaSource,
    pub mime_type: String,
}
pub enum MediaSource { Url(Url), Bytes(Vec<u8>) }
```

- `TextRequest::new` 接收已选模型 ID 与模型消息。系统提示和输出上限默认缺省，工具为空，思考档位为 `Off`。用 builder 覆盖这些值。`TextClient::new` 验证供应商配置，`stream` 验证模型、工具名、消息与预算后才发送。模型不支持的请求档位返回 `Unsupported`。
- `ProviderConfig::new` 默认空请求头、空模型、未声明请求上限和空扩展字段。`ModelConfig::new` 默认未声明上限，推理档位为 `Inherit`。通过 settings 读入的扩展字段随配置保留。
- `Message` 的形状描述一次请求需要的角色与内容。会话持久格式由 `agent` 定义。
- `ImageRequest`、`VideoRequest`、`AudioRequest` 字段对应旧版 TS 接口：`prompt`、`images`、`mask`、`n`、`ratio`、`size`、`quality`、`output_format`；视频的 `mode`、首尾帧、各类参考、`duration`、`resolution`、`generate_audio`、`watermark`；音频的 `text`、`prompt`、参考音频与转写、`voice`、`speed`、`volume`、`pitch`、`emotion`、`language`、`normalize_text`、`format`、`sample_rate`、`bitrate_kbps`；每个请求有 `model` 与供应商专属 `other`。
- 跨 crate 的公共数据构造遵循 Rust 约定。媒体请求字段清单描述数据形状，非必填数组默认空，其余非必填字段默认缺省。使用命名 builder 填入对应字段。每种媒体请求带 `MediaSelection`。投影到模板时将其中的 `model` 和 `other` 放在根层，字段名采用旧版请求的 camelCase 形状，`provider_id` 仅用于宿主路由。音频请求至少提供一个非空 `text` 或 `prompt`。传输前校验所选描述符声明的模型、类型与参数选项。媒体请求的 `MediaInput` 保留 `Url`、`Base64`、`Bytes`，模板只接受 URL 和经过限额检查的 Base64，请求字节由模板适配器编码为 Base64。
- `PriceRequest.references` 按生成请求已有的参考字段名分组，顺序与该字段数组一致。参数及参考表联合校验，参数表不允许传入媒体引用字段、任意嵌套扩展或媒体正文，`PriceReference` 只含元信息。
- `ProviderModel` 的旧版输入和输出上限分别投影到 `context_window` 与 `max_output_tokens`。模型规则和媒体扩展字段在 `extra` 中保留。

### 需要的端口

```rust
pub trait MediaProviderPlugin: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;
    fn connection_revision(&self) -> &str;
    fn generate(&self, request: MediaRequest, context: PluginContext)
        -> BoxFuture<'_, Result<MediaSubmission, ProviderError>>;
    fn resume(&self, data: ProviderTaskData, context: PluginContext)
        -> BoxFuture<'_, Result<MediaPoll, ProviderError>>;
    fn price(&self, request: PriceRequest, context: PluginContext)
        -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>>;
    fn balance(&self, context: PluginContext)
        -> BoxFuture<'_, Result<ProviderBalance, ProviderError>>;
    fn check_for_updates(&self, context: PluginContext)
        -> BoxFuture<'_, Result<Option<ProviderUpdate>, ProviderError>>;
}

pub struct PluginContext { pub task_id: Option<TaskId>, pub cancel: CancellationToken }

pub trait TaskCheckpointSink: Send + Sync {
    fn save<'a>(&'a self, task_id: &'a TaskId, checkpoint: &'a MediaCheckpoint)
        -> BoxFuture<'a, Result<(), ProviderError>>;
}
```

- `MediaProviderPlugin` 由 `app` 用 `plugins` 的 Wasm 组件实现并注册。生成端口只发起一次提交并返回结果或远端 ID，恢复端口只查询已接单的任务。此端口未声明幂等重放能力。读端口在未提供能力时返回 `Unsupported`（报价和更新检查可返回 `None`）。测试用脚本化端口，记录每次提交和查询。
- `TaskCheckpointSink` 由 `app` 实现，经 `workspace` 写入并以任务为单位串行合并产物记录。发送前失败返回 `NotSubmitted`。接单后的写入失败由宿主在进程内保留已知远端 ID，并由流报告 `TaskEvent::ResultUnknown`。用内存 fake 注入两类失败，验证发送次数与事件序列。
- `ProviderRegistry` 按 ID 校验注册，冲突返回 `InvalidConfig`。内置适配器清单中不存在的 ID 返回 `Unsupported`。注册完成后的 `MediaClient` 持有不可变注册表；设置变更构造新的客户端，在途任务保留其适配身份。
- `resume` 的 `verified_request` 仅在没有可用远端 ID、宿主能重建已授权原始输入且适配器支持安全重放时提供。仅检查点或同样的文本提示无法证明请求等价。已知远端 ID 和已验证产物总是优先使用。`verified_indices` 由宿主从当前验证结果取得，集合非空时验证预期数量和索引边界，并检查每个索引对应一项检查点产物记录。为空时允许恢复尚未取得结果列表的任务。
- `MediaCheckpoint` 的 `adapter_identity` 由适配器提供，模板以定义内容的 SHA-256 标识。`connection_revision` 是宿主为供应商地址、账户和凭据配置持久保存的非敏感身份标记。相关配置变更后产生新标记，恢复只有两项均匹配才发起外部恢复请求，包括按检查点 URL 重新下载、向供应商发送历史远端任务 ID 或重放提交。旧格式只能由显式声明兼容的适配器及宿主确认其原有连接来源后恢复。幂等记录的期限使用 UTC Unix 毫秒，请求摘要以适配器实际发送的等价内容为依据。作业编号和凭据由宿主分开传递。检查点 `files` 由宿主更新和校验；本模块仅使用显式传入的 `verified_indices` 跳过已验证的项。所有适配器只能提供远端 URL 或字节。
- `TaskEvent::Started` 表示本地流程开始，提交、轮询和下载分别用 `providers.media.submitting`、`providers.media.polling` 和 `providers.media.downloading` 报告进度。供应商流每次调用只发一个终态。已经在本地停止等待、但远端未确认终止时使用 `ResultUnknown`。

### 事件与错误

`ProviderError`（`#[non_exhaustive]`，稳定码）：

| 变体 | 稳定码 | 含义 |
|---|---|---|
| `InvalidConfig` | `providers.invalid_config` | 地址、请求头、协议、模型配置无效 |
| `Unauthorized` | `providers.unauthorized` | 密钥无效或权限不足（401、403） |
| `RateLimited` | `providers.rate_limited` | 限流，带建议重试秒数 |
| `InsufficientBalance` | `providers.insufficient_balance` | 额度不足（402 等） |
| `Network` | `providers.network` | 连接失败、超时 |
| `Server` | `providers.server_error` | 只读或文本操作的 5xx。媒体提交阶段的 5xx 归入 `ResultUnknown` |
| `BadResponse` | `providers.bad_response` | 响应无法解析 |
| `Unsupported` | `providers.unsupported` | 模型或模式不支持，如没有视频生成能力 |
| `RequestTooLarge` | `providers.request_too_large` | 超过 `max_request_bytes` 或图片上限 |
| `NotSubmitted` | `providers.not_submitted` | 宿主确认尚未调用供应商（可安全重试） |
| `ResultUnknown` | `providers.result_unknown` | 请求可能已被接单，含安全的恢复标识（如已知远端任务 ID）。界面提供核对或继续恢复的入口 |
| `TaskFailed` | `providers.task_failed` | 供应商给出明确失败终态 |
| `Cancelled` | `providers.cancelled` | 被取消 |

重试资格由操作阶段及供应商能力共同确定。错误进入日志前清洗凭据和 URL 查询参数。

### 数据格式

- **文本供应商**：`settings.json` 的 `settings.customProviders[]`，字段见 master 参考；未知字段保留；`apiKey` 明文存放（沿用旧格式，是否迁移到系统钥匙串见待定问题）。
- **媒体供应商配置**：`settings.mediaProviderConfigs.<id>`（含 `apiKey` 与供应商规则字段）。
- **媒体供应商源码**（旧版 `<数据目录>/providers/*.ts`）：按[供应商迁移](#供应商迁移)列出并保留原文件。
- **任务检查点**：对照旧 `MediaGenerationCheckpoint` 读取，保留字段名和未知字段。新写入使用 `version: 1`，无版本记录按旧格式读取。旧检查点只有兼容的适配器能解释其远端标识时才恢复。凭据、含敏感信息的未知字段和带令牌的 URL 仅保留于原始记录，不进入新的检查点和诊断。无法解析、无可验证产物且无远端标识的旧在途任务进入结果未知。
- **声明式模板**：`app` 通过工作区读取和保存。兼容格式及验证规则见[声明式媒体模板](#声明式媒体模板)。
- 模型清单 `models[]`：`id`、`label`、`type`、`rules`、`imageSizes`、`imageRatios`、`durationResolutionMap`、`voices`、其余未知字段保留，ID 唯一，最多 2000 个。

### 并发与线程

全部 `async`，运行在 `tokio` 运行时上；调用方不在 UI 线程等待。`TextClient` 与 `MediaClient` 可克隆（内部共享连接池）。`app` 在后台持续消费流并登记终态，界面订阅的释放不改变任务生命周期。取消用令牌并等待可核对的结果。媒体任务并发由调用方控制；本模块对同一供应商的并发请求不做全局限制，但遵守限流响应。

### 稳定性

`TextEvent`、`MediaRequest`、`ProviderError` 为 `#[non_exhaustive]`。新增供应商是新增适配器，不改契约。

## 对其他模块的要求

- `agent` 消费 `TextClient`、`TextRequest`、`TextEvent` 及相关文本类型，媒体能力经 `app` 工具端口交付。
- `app` 分配任务 ID，持久化检查点和终态，把生成结果经 `workspace` 保存与验哈希。供应商的流式成功只表示结果已获得。工作区发布成功后，`app` 才登记任务成功。发布失败后从已有产物或远端任务恢复，保持原提交不变。
- 文本请求以请求跨度记录协议、模型 ID、字节数、耗时和结束原因，媒体使用 `task_id` 跨度记录提交、接单、恢复与完成。结果未知及检查点失败记 `warn`，流分片记 `trace`。凭据、提示词、回复与文件内容不进入日志。
- 验收记录每个协议首事件延迟，记录媒体下载峰值内存及取消收尾耗时。macOS 先验收，Windows 和 Linux 使用相同回放验证 TLS、代理和取消。界面通过稳定码本地化。

## 验收与测试

验收项如下。运行 `cargo test -p providers`，所有 HTTP 用本地假服务器（`wiremock` 或 `httpmock`），不访问真实供应商。下列用例为实现验收目标。

- **文本流**：三种协议各自的真实响应录像（`tests/fixtures/`，已脱敏）回放，事件序列用 `insta` 快照；思考增量、工具参数分片拼装、并行工具调用、用量统计、结束原因。
- **推理档位**：`model_reasoning` 对照 master 的用例：未知模型缺省低中高、显式 `false` 关闭、显式接口值、中转站取交集且接口值一致；Anthropic 显式 effort 的兼容开关。
- **模型限制**：`model_limits` 的优先级与兜底值。
- **请求头与地址**：非法请求头、重复（大小写）、`getProviderBaseUrl` 的各协议规范化。
- **取消与超时**：流进行中取消，连接被关闭；轮询中取消；取消幂等。
- **媒体任务**：假供应商记录每次提交与幂等键。分别注入发送前检查点失败、远端接单后超时、5xx、接单响应后保存失败、产物保存后退出。核对结果未知、同一任务重开、已验证产物先用、已有远端 ID 只查询和下载，以及无幂等支持时零次重复提交。声明幂等支持的假供应商检查同一键与请求重放，验证过期、负载不一致、连接变更和已知远端 ID 均跳过提交。注入伪造检查点产物、重复或越界索引、轮询返回数量变化及并用假宿主模拟任务执行冲突，断言只有经宿主验证的数据可跳过下载。真实项目租约与并行恢复的唯一发起测试由 `app` 验收。
- **适配来源与模板**：按来源分别断言能力声明与实际行为一致。内置 Rust 按已确认清单验证同步或异步、查询、报价、余额及其声明的幂等能力。Wasm fake 验证提交、查询、取消与缺失只读能力。模板同步和异步均覆盖，同时验证它不会从不确定状态重发提交。模板来源的重复 ID、无效映射、无效目标地址、重定向、摘要或连接变化、缺失或未知终态、只读能力、凭据和 URL 分离均有假 HTTP 测试。旧脚本迁移验证仅识别文件名和保留原文件。
- **报价解析**：`getQuoteTotal` 的用例（总价、单价、区间、货币符号、过长小数）与 master 逐项一致。
- **错误清洗**：密钥与 URL 查询参数不出现在错误信息和日志里（固定样本检查）。
- **日志**：没有请求或响应正文进入 `info` 及以上。
- 真实供应商联调不进 CI，只在手动清单里列出。

## 待定问题

- **首批内置媒体适配器**（项目所有者确认）：盘点实际安装且仍使用的媒体供应商，按 ID 和能力记录迁移方式。优先为需要定制逻辑且实际使用的供应商提供内置 Rust 适配器，有标准请求及轮询形状的供应商使用模板。没有可采样的清单时，保留待确认状态并明确剩余数据需求。
- **密钥存放**：`settings.json` 沿用旧格式。本次迁移使用该存储，系统钥匙串是否提供另行决定；接口继续接收独立凭据。
- **内置模型目录**：首次从锁定旧版目录提取本模块依赖的能力字段，保留来源和许可证记录。随发行包更新或独立更新由使用反馈决定，本批采用随版本发布的静态数据。
