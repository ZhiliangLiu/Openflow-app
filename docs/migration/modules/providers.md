# `providers`

> 优先级：P1　负责 agent：未分配　类型：业务 crate　位置：`crates/providers/`

## 职责

和模型供应商打交道的全部网络层，不含会话与界面。

- **文本模型**：按协议（`openai-completions`、`openai-responses`、`anthropic-messages`）发请求、流式返回、工具调用分片的拼装、思考增量、用量统计、取消。
- **图片、视频、音频生成**：统一请求形状，提交、轮询、下载、恢复、取消，每个任务独立进度与结果。媒体适配来源包括内置 Rust、声明式模板与 Wasm 插件。
- **供应商配置**：自定义供应商（地址、密钥、请求头、协议、模型清单、推理档位映射、上下文上限），文本模型列表拉取。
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
| `apps/server/src/utils/ai/requestFiles.ts`、`billingUsage.ts` | 请求内文件（图片）大小控制、用量 | 图片与请求体大小限制逻辑；用量字段（输入、输出、缓存读、缓存写）；默认预算：单次请求图片总量 20 MiB、请求体 32 MiB，可由供应商配置覆盖 | 扣费 |
| `apps/server/src/utils/ai/files.ts` | 文本请求的文件上传适配：仅 DeepSeek（来源 `https://api.deepseek.com`，路径为空、`/v1`、`/anthropic`、`/anthropic/v1`，三种协议）；图片上传后以文件 ID 引用；上传带 7 天过期，返回的过期时间须晚于当前一小时以后；单文件 64 MiB、总量 200 MiB、600 张；按内容哈希缓存文件 ID；供应商以 400/404/422 并在错误体中指明文件过期、删除或不存在时，替换失效 ID 并重试一次；上传请求带 `Connection: close`；DeepSeek 不接收视频，返回说明文本 | 适配器范围、限额、过期与重试规则、缓存键 | 进程内待上传表；没有 Anthropic Files 适配器，不新增 |
| `apps/server/src/utils/ai/index.ts`（`portableTools`） | 发给供应商前的工具参数处理：剥离 `$defs` 与 `definitions` 引用，展开为自包含 schema | 剥离规则 | 无 |
| `apps/server/src/routes/ai/generate.ts` | 非 agent 的单次文本生成：校验上限（消息 2000 条、单条内容块 1000 个、工具 32 个、工具参数 JSON 100 KB、系统提示 100 000 字符、引用 32 个、整个上下文 8 MB），按 `references` 读取工作区素材后发送 | 上限与校验 | 计费、SSE 壳、多租户路由 |
| `apps/server/src/utils/media/billing.ts` | 报价与余额的调用方式：报价 8 秒、余额 20 秒的单次期限；报价结果最多 500 项、30 秒缓存（失败结果 5 秒），`fresh` 绕过缓存；余额按账户保存快照并在刷新时合并 | 期限与缓存数值 | 扣费 |
| `apps/server/src/routes/providers/debug/*`、`utils/media/provider.ts`（`processMedia`） | 调试面板对 TS 源码的检视与试运行；供应商在提交前改写请求的 `processMedia` 钩子 | 无 | 全部不迁移：二者都依附于 TS 源码机制。请求预处理由各适配器在自己的 `generate` 内完成 |
| `apps/server/src/lib/modelReasoning.ts`、`mediaModelRequest.ts` | 推理档位常量、媒体模型请求构造 | 档位常量 | 无 |
| `packages/providers/types.d.ts`、`index.ts` | **媒体供应商的公共接口**（TS 类型声明）：`ProviderDefinition`（`generateImage/Video/Audio`、`resumeTask`、`processMedia`、`getPrice`、`getBalance`）、`ImageRequest`、`VideoRequest`、`AudioRequest`、`MediaInput`（`url`、`base64`、`binary`）、`ProviderModel`（模式、尺寸、比例、时长与分辨率映射、音色、`rules` 表单规则）、`ProviderTaskData`（可持久化的恢复数据，禁止含密钥与二进制）、`ProviderPrice`、`ProviderPriceRequest`（参考素材只传元信息）、`ProviderBalance`；`getVideoRatios`（按时长与分辨率合并比例，缺省 16:9、9:16、1:1、4:3、3:4）、`getQuoteTotal`（解析展示价为总额，明确区分"单价"与"总价"） | 请求字段与语义、模式枚举、报价解析规则、恢复语义（接单后立即保存恢复数据，恢复时不重复提交） | 供应商以 TS 源码写成并在 VM 里运行的机制；`this.tool` 里的 `Bun` 与 `fluent-ffmpeg` 工具 |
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
- **不保存查询缓存**：报价缓存与余额快照由 `app` 持有；本模块的 `price` 与 `balance` 每次都发起一次真实查询。
- 不依赖 `agent`（反过来 `agent` 可依赖本模块）。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| HTTP | `reqwest`（`rustls`，`stream`） | 与 `MIGRATION_PLAN.md` §3 一致 |
| SSE | `eventsource-stream` | 逐事件解析，禁用自动重连；三协议直接映射到 `TextEvent` |
| 模板与校验 | `url`、`sha2`、`base64`、`regex`、`unicode-normalization` | 路径与来源校验、模板摘要、媒体编码、模型限制规则 |
| 媒体流 | `async-stream` | 组合检查点与轮询步骤 |
| 序列化 | `serde`、`serde_json` | |
| 异步 | `tokio`、`futures` | |
| 时间 | 标准库 `Duration` + `tokio::time` | 超时与轮询退避 |

依赖规则见 [`../AGENTS.md`](../AGENTS.md)。

## 设计

### 三条请求路径

1. **文本**：`TextClient::stream(request, cancel)` 返回事件流。事件包括文本增量、思考增量、工具调用开始、工具参数增量、工具调用完成、用量、结束原因、错误。三种协议映射到同一事件类型；工具参数分片按供应商差异拼装后再对外给出完整 JSON。
2. **媒体生成**：`app` 分配任务 ID 后，`MediaClient::generate` 返回 `TaskEvent` 流。同步供应商返回结果，异步供应商提交、保存远端任务标识、轮询、下载。检查点经 `TaskCheckpointSink` 等待确认，恢复从 `resume` 进入。
3. **查询类**：报价、余额、文本模型列表，都是一次请求加结果，可取消。

### 文本协议验收门槛

| 协议 | 请求和模型发现 | 流式差异 |
|---|---|---|
| OpenAI Chat Completions | `/chat/completions`、`/models` | 按选择和工具索引关联调用 ID，合并文本、思考和工具参数增量，接收结束原因后的最终用量。 |
| OpenAI Responses | `/responses`、`/models` | 区分输出项 ID 和供工具结果回传的调用 ID。按输出项合并参数，完整参数事件用于核对已有分片。 |
| Anthropic Messages | `/v1/messages`、`/v1/models` | 按内容块索引关联调用 ID，按起止事件闭合块。模型列表支持游标分页，拒绝缺失或重复游标。 |

协议事件、字段与请求示例参照供应商文档。 [OpenAI Chat Completions](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) · [OpenAI Responses 流事件](https://developers.openai.com/api/reference/resources/responses/streaming-events) · [Anthropic Messages 流事件](https://platform.claude.com/docs/en/build-with-claude/streaming) · [Anthropic 模型列表](https://platform.claude.com/docs/en/api/models/list)

路径拼接沿用 `getProviderBaseUrl` 的旧网关前缀规则。模型查询对旧版 `fetchProviderModels` 验证默认认证及自定义请求头、标签与模型上限映射、去重、取消和 30 秒的总超时。禁用自动重定向。

每个文本请求使用单个输出选择。独立缓冲交错调用的分片，仅对收到协议完成边界且可解析为 JSON 对象的调用发布 `ToolCallFinished`。空参数必须由协议明确表示为空对象。无调用 ID、冲突的完成内容、未闭合的调用、非法 JSON 或缺少结束标记的断流以 `BadResponse` 终止。先归一化最终用量，再发唯一的 `Finished`。失败和取消由错误结束流，保留此前已交付的增量。协议要求后续请求回传的签名或加密推理数据用 `ReasoningReplay` 原样交给调用方，与相应思考块关联，只回传给原协议与供应商，且按会话内容处理。`providers` 管工具参数的线协议解析，`agent` 验证工具 schema 并决定执行时机。

三协议直接建立在 `reqwest` 与 `eventsource-stream` 上，保证请求头、地址规范化、图片预算、思考增量、交错工具分片、用量、结束原因和取消都有同一套测试。夹具按官方文档构造并脱敏。

### 供应商迁移

| 来源 | 用途 |
|---|---|
| 内置 Rust 适配器 | 火山方舟 `volcengine`：Seedream 图片与 Seedance 视频，包含端点覆盖、异步轮询与取消。 |
| 声明式模板 | 用固定 HTTP 操作和 JSON 字段映射覆盖简单媒体协议。 |
| Wasm 插件 | 通过 `MediaProviderPlugin` 提供模板无法表达的协议。Colab 供应商按此方式由 `app` 适配 `plugins`；本 crate 只定义端口并用 fake 验收。 |

旧 `providers/*.ts` 只做清单：`app` 列出有效文件名、供应商 ID、文件 SHA-256 与 `settings.mediaProviderConfigs.<id>` 中出现的配置键，不解析源码，不执行脚本，也不从源码中读取模型清单或表单。没有 TS 解析器，JS 运行时又不在范围内，所以旧 TS 里的模型与表单不能复用；用户为每个 ID 选定新的适配来源（内置、模板或 Wasm 插件）后，模型清单与表单规则以新来源为准，凭据仍沿用 `settings.mediaProviderConfigs.<id>.apiKey`。旧文件原样保留，只有用户逐文件确认后才由 `app` 删除。每个 ID 只允许一个活动适配来源。

旧检查点先核对已发布产物，再由声明支持该旧格式的同 ID 适配器解析恢复数据：适配器实现可选方法 `legacy_task_data`，把旧 `providerData` 映射为 `ProviderTaskData`，缺省返回 `None`。仅同名或只保留旧配置不足以证明可以恢复。旧版把检查点存成 `media<sha>.bin` 的情形（不超过 140 MiB）由 `app` 在恢复前还原为检查点 JSON 与已发布文件，再交给 `resume`；本模块不读取旧 blob。

### 声明式媒体模板

版本 1 为 UTF-8 JSON。由 `app` 读取和保存，通过 `ProviderRegistry::register_template` 传入字节及独立凭据。解析和完整校验成功后才允许发送请求。模板文档的形状如下。同一媒体类型在 `operations` 内使用其小写类型名。

| 字段 | 契约 |
|---|---|
| `version`、`id`、`label`、`icon`、`readme`、`rules`、`models` | `version` 为 1，ID 与注册项相同；`label` 缺省为 ID。`icon`、`readme` 与 `rules` 是界面元数据，`providers` 原样交给宿主。模型沿用媒体模型清单，ID 必须唯一。 |
| `baseUrl`、`headers`、`authentication`、`assetOrigins` | 固定 HTTP(S) 基地址，禁止用户信息、查询和片段。自定义请求头按大小写无关校验。认证支持无凭据、Bearer 或固定名称请求头，凭据由宿主注入，认证头和自定义头重名时拒绝注册。`assetOrigins` 额外授权的产物来源；未声明时只允许基地址同源。 |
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

映射值用 `{"from":"/field"}` 引用输入或用 `{"const":value}` 表达常量。允许省略的输入在引用中标 `"optional":true`。轮询型 `generate.response` 使用 `"type":"async"`、`remoteId` 与 `poll`。其中 `poll` 含 `request`、`status`、`pending`、`succeeded`、`failed`，可选 `progress`，以及相同的资源选择字段。状态映射的三个分类各用互斥的非空字符串数组。报价和余额使用相同的 `request` 结构，`response` 的各成员以相应响应字段名映射单个 JSON Pointer。请求相对路径拼接保留基地址前缀，拒绝绝对路径、协议相对路径和解码后可改变路径层次的分隔符或点段。产物下载只接受与基地址同源或 `assetOrigins` 声明的固定 HTTPS 来源（回环地址可使用 HTTP），逐次校验规范化后的协议、主机和端口，拒绝用户信息及片段。模板导入后由宿主确认该来源，响应内容不能新增网络授权。

版本 1 将字段引用限定为 JSON Pointer 的对象键与数组索引，脚本、表达式、流程跳转以及动态网络目的地均不属于模板格式。提交、轮询和只读请求仅发往配置的基地址，不跟随重定向。产物 URL 以无供应商认证的 GET 下载，遵守相同的响应大小约束与取消信号；下载按[下载](#下载)一节的规则处理重定向。输入中的远端媒体 URL 可按映射原值交给供应商。模板执行器使用共用媒体流程，远端任务 ID 落盘后才能轮询，超时和未知状态保留检查点。模板版本 1 没有提交幂等能力声明，因此它的结果未知任务只查询或转交用户核对。更换模板、目标地址或凭据后，检查点身份不匹配即停止网络恢复。模板取消只返回 `NotCancellable`。

版本 1 冻结，能力边界如下；超出边界的协议用 Wasm 插件实现：

| 能力 | 版本 1 |
|---|---|
| 提交方式 | 单次 JSON `POST`；不支持 multipart 与先上传文件再引用的两步流程 |
| 认证 | 无凭据、Bearer 或固定名称请求头；不支持令牌刷新、签名计算或按请求动态认证 |
| 请求字段 | 常量或 JSON Pointer 取值；不支持表达式、拼接、条件与循环 |
| 轮询 | 单个固定 `GET`，状态映射三分类；不支持多步轮询与分页结果 |
| 幂等 | 没有提交幂等声明，结果未知任务只查询或转交用户核对 |
| 模型清单 | 内联在模板里；不支持远程拉取 |

不兼容的新能力以新的 `version` 提供，版本 1 的解析规则不再变化。

### 密钥

密钥只在内存中以 `logging::Secret` 保存与传递，不写日志；设置里的位置与旧版相同（`settings.json`），写入走 `workspace`。错误信息里的密钥与 URL 查询参数在返回前清洗（旧版 `errorMessage` 做同样的事）。

### 取消与超时

所有请求带 `CancellationToken`，取消时中止本地请求并停止轮询。取消前已发送的生成请求仍可能在远端执行。只有送出前确知未提交，或有远端明确取消终态时，才报告确定的取消。读取错误正文最多 16 KiB、3 秒。模型列表和媒体元数据响应按 8 MiB 上限读取，单件媒体的下载或解码上限是旧版的 100 MiB。轮询间隔起始 1 秒、最大 30 秒；提交、任务与下载三个期限由适配器的 `MediaTimeouts` 声明并全部生效，火山视频与 Colab 视频的任务期限为 45 分钟，模板默认 30 分钟，超过则保留检查点。

只读请求对临时网络错误、429 或 5xx 最多重试两次。每次操作有总期限：模型列表 30 秒，报价 8 秒，余额 20 秒，期限覆盖全部重试与等待。重试间隔取 `Retry-After` 与退避中较大者，但超过剩余期限的等待不发生，此时直接返回最近一次错误，`RateLimited` 的建议秒数原样给出。取消随时终止等待。

### 下载

适配器返回的产物地址由 `MediaClient` 统一下载，适配器不自行下载。

- 每件产物的下载（含重定向与重试）受 `MediaTimeouts.download` 限制，超时后按下文规则处理。
- 最多跟随 5 次重定向。初始地址必须通过适配器的来源校验；重定向目标须为 HTTPS（回环地址可用 HTTP），不得含用户信息，不得指向私网、链路本地或回环地址（初始地址本身为回环的测试配置除外）。重定向目标不要求出现在 `assetOrigins` 中，因为 CDN 跳转由源站决定；跨主机跳转后不再发送任何供应商认证头。
- 体积上限 100 MiB，响应头声明超限或实际累计超限都中止。
- MIME 类型以内容魔数检测为准；检测不出时才采用响应头，其次采用适配器声明。结果必须属于请求的媒体类型，且 MIME 在扩展名白名单内：`image/png`、`image/jpeg`、`image/webp`、`image/gif`、`image/avif`、`image/bmp`、`image/tiff`、`video/mp4`、`video/webm`、`video/quicktime`、`video/ogg`、`audio/mpeg`、`audio/wav`、`audio/ogg`、`audio/webm`、`audio/flac`、`audio/aac`、`audio/mp4`、`audio/opus`、`audio/pcm`。其余返回 `BadResponse`。
- 返回 401、403、404、410 视为签名地址过期。检查点带 `provider_data` 时，`MediaClient` 调用适配器的恢复端口重新取回资源列表，按原索引替换地址并保存，再继续下载；一次任务内只刷新一次，刷新后数量变化即中止。没有远端 ID 的同步结果（如 Seedream）无法刷新，返回 `ResultUnknown`，保留已保存的资产记录。
- 其他下载失败（网络、5xx、超时）在重试用尽后返回 `ResultUnknown`，检查点保持 `ResultsAvailable`；远端已产出结果，不得报告为普通失败。已下载并通过 `verified_indices` 的项不重复下载。

### 恢复

`MediaCheckpoint` 是由应用保存的版本化恢复记录。保留旧版 `MediaGenerationCheckpoint` 中的供应商数据、产物地址、数量、相对文件路径与哈希，另带提交阶段和签名产物地址的过期时间。凭据、原始请求或响应正文和二进制不写入检查点；签名 URL 可以保存在本地任务记录中，但不得进入日志。无法安全持久化的下载地址由支持的适配器重新取回。

1. `app` 在加载检查点前确认持有任务所属工作区的独占编辑租约，并按 `TaskId` 取得进程内执行权，覆盖首次提交和恢复，直到在途请求完成且本次状态写入结束。首次检查点按全局任务 ID 独占创建，已有检查点使用修订比较，冲突先重读。发送前持久保存准备提交的记录，保存失败时可证明未提交。重启时无持久证据证明未发送的准备记录按结果未知处理。
2. 发送后超时、连接中断、5xx 或无法解析确认响应，将任务置为 `ResultUnknown`。接单后优先把远端任务 ID 持久化，再开始轮询。得到最终资源列表后先保存结果数量、索引及可持久化的资源定位，再下载。已明确的远端失败或取消按对应终态收尾。取消或超时只停止本地等待时保留已知结果证据。

   检查点保存失败只有三种处理，按失败发生的时机区分：

   | 时机 | 处理 |
   |---|---|
   | 发送前（`Prepared`） | 返回 `NotSubmitted`，不发送请求，可安全重试 |
   | 接单后（`Accepted`） | 把远端 ID 保留在本次运行的内存里，继续轮询与下载，不尝试远端取消；通过进度码 `providers.checkpoint_unsaved` 向宿主暴露持久化失败，终态事件仍照常发出 |
   | 结果列表（`ResultsAvailable`） | 返回 `ResultUnknown` 并带上远端 ID，不再下载 |

   资源列表同时含 URL 与字节时，只有全部为 URL 才写入检查点的 `assets`；含字节时只写 `asset_count`，字节结果直接下载或交给宿主发布，不进入检查点。

   检查点字段由两方共同维护，合并规则如下：

   | 字段 | 写入方 | 合并 |
   |---|---|---|
   | `version`、`provider_id`、`adapter_identity`、`connection_revision` | `MediaClient` 首次保存时写入 | 宿主原样保存，不改写 |
   | `stage`、`provider_data`、`assets`、`asset_count` | `MediaClient` | `TaskCheckpointSink::save` 以传入值整体替换 |
   | `files` | 宿主，在产物发布并验哈希后写入 | 保存 `MediaClient` 的检查点时保留已存的 `files`，不得被覆盖或清空 |
   | `extra` | 双方各有自己的键 | 按键合并，未知键保留
3. `app` 通过工作区核对任务归属和已发布产物的文件身份、相对路径、大小与哈希。已知预期数量且完整覆盖其索引时，`app` 直接复用产物。部分成功时传入已验证索引，`providers` 只返回缺失项，保留从 0 开始的原始索引。恢复得到的结果列表如数量变化、索引重复或越界即中止，保留所有已发布文件。适配器在重新查询或刷新下载地址时必须保持同一任务的产物顺序。
4. 恢复先核对 `provider_id`。`adapter_identity` 或 `connection_revision` 与当前不同时仍允许恢复：优先使用同一任务的已保存资源，再用已知远端 ID 查询或刷新资源；身份变化只禁止重新提交。旧检查点没有 `adapter_identity` 时按空值读取，空值跳过身份比较。已知远端 ID 但查询失败、过期或被拒绝时仍保留该证据。阶段为 `Prepared` 且从未取得远端 ID 时不重放提交，`resume` 返回 `ResultUnknown`，宿主只能引导用户重新发起新的操作；`ResultUnknown` 的远端标识始终保留在任务记录中。

## 契约（Contracts）

### 对外提供

公开契约以 `crates/providers/src/contracts.rs` 为准。以下列出调用方依赖的签名与稳定语义；字段、默认值与 builder 以该文件为准。

```rust
pub struct TextClient;
impl TextClient {
    pub fn new(config: ProviderConfig, secret: Secret<String>) -> Result<Self, ProviderError>;
    pub async fn stream(&self, request: TextRequest, cancel: CancellationToken)
        -> Result<BoxStream<'static, Result<TextEvent, ProviderError>>, ProviderError>;
    pub async fn list_models(&self, cancel: CancellationToken)
        -> Result<Vec<DiscoveredModel>, ProviderError>;
}

pub struct ProviderConfig {
    pub id: String,
    pub label: String,
    pub api_url: Url,
    pub protocol: Protocol,
    pub headers: Vec<(String, String)>,
    pub models: Vec<ModelConfig>,
    pub max_request_bytes: Option<u64>,
    pub max_request_image_bytes: Option<u64>,
    pub extra: Map<String, Value>,
}
impl ProviderConfig {
    pub fn new(id: impl Into<String>, api_url: Url, protocol: Protocol) -> Self;
    pub fn with_label(self, label: impl Into<String>) -> Self;
    pub fn with_headers(self, headers: Vec<(String, String)>) -> Self;
    pub fn with_models(self, models: Vec<ModelConfig>) -> Self;
    pub fn with_request_limits(self, request_bytes: Option<u64>, image_bytes: Option<u64>) -> Self;
    pub fn validate(&self) -> Result<(), ProviderError>;
}

pub struct ModelConfig {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub reasoning_efforts: ReasoningEfforts,
    pub extra: Map<String, Value>,
}
impl ModelConfig {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self;
    pub fn with_output_limits(self, context_window: Option<u64>, max_output_tokens: Option<u64>) -> Self;
    pub fn with_reasoning_efforts(self, reasoning_efforts: ReasoningEfforts) -> Self;
}

pub enum Protocol { OpenAiCompletions, OpenAiResponses, AnthropicMessages }
pub enum ThinkingLevel { Off, Minimal, Low, Medium, High, Xhigh, Max }
pub enum ReasoningEfforts { Inherit, Disabled, Explicit(BTreeMap<ThinkingLevel, Option<String>>) }

pub fn provider_config_from_value(value: &Value) -> Result<(ProviderConfig, Secret<String>), ProviderError>;
pub fn model_limits(provider_id: &str, model: &ModelConfig) -> ModelLimits;
pub fn model_reasoning(provider_id: &str, model: &ModelConfig, protocol: Protocol) -> ModelReasoning;
pub fn video_ratios(mappings: &[VideoRatioMapping], duration: Option<f64>, resolution: Option<&str>) -> Vec<String>;
pub fn quote_total(price: &str, details: &str) -> Option<f64>;

pub struct TextRequest {
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub thinking: ThinkingLevel,
    pub max_output_tokens: Option<u64>,
}
impl TextRequest { pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self; }

pub enum TextEvent {
    TextDelta { block_id: String, text: String },
    ThinkingDelta { block_id: String, text: String },
    ReasoningReplay { block_id: String, data: ReasoningReplay },
    ToolCallStarted { block_id: String, call_id: String, name: String },
    ToolCallArguments { block_id: String, delta: String },
    ToolCallFinished { block_id: String, call_id: String, arguments: Value },
    Usage(TokenUsage),
    Finished { reason: FinishReason },
}

pub struct MediaInput {
    pub mime_type: String,
    pub name: Option<String>,
    pub source: MediaInputSource,
}
pub enum MediaInputSource { Url(Url), Base64(String), Bytes(Vec<u8>) }

pub enum MediaRequest { Image(ImageRequest), Video(VideoRequest), Audio(AudioRequest) }
pub enum MediaType { Image, Video, Audio }
pub struct GeneratedMedia {
    pub index: usize,
    pub kind: MediaType,
    pub source: MediaSource,
    pub mime_type: String,
    pub expires_at: Option<i64>,
}
pub enum MediaSource { Url(Url), Bytes(Vec<u8>) }

pub struct MediaSelection {
    pub provider_id: String,
    pub model: String,
    pub other: Map<String, Value>,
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
    pub mode: Option<VideoMode>,
    pub reference_order: Vec<ReferenceSlot>,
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

pub enum VideoMode { Named(String), References(Vec<ReferenceMode>) }
pub struct ReferenceMode { pub media_type: MediaType, pub count: u16 }
pub enum ReferenceSlot { Media { media_type: MediaType, index: usize }, FirstFrame, LastFrame, Text }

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

pub struct AudioReference { pub input: MediaInput, pub text: Option<String> }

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
    pub kind: Option<MediaType>,
    pub parameters: Map<String, Value>,
    pub references: BTreeMap<String, Vec<PriceReference>>,
}

pub struct ProviderPrice { pub price: String, pub tips: String, pub total_amount: Option<f64> }
pub enum KeyBalance { Unavailable, Unlimited, Limited(f64) }
pub struct ProviderBalance {
    pub balance: f64,
    pub unit: String,
    pub key_balance: KeyBalance,
    pub total_consumption: Option<f64>,
    pub total_recharge: Option<f64>,
}
impl ProviderBalance {
    pub fn new(balance: f64, unit: impl Into<String>, key_balance: KeyBalance) -> Self;
}

pub struct MediaProviderConfig {
    pub id: String,
    pub connection_revision: String,
    pub settings: Map<String, Value>,
}

pub enum ProviderModelType { Text, Image, Video, Audio }
pub struct DiscoveredModel {
    pub id: String,
    pub label: String,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
}
pub struct MediaTimeouts { pub submit: Duration, pub task: Duration, pub download: Duration }

pub struct TokenUsage { pub input: u64, pub output: u64, pub cache_read: u64, pub cache_write: u64 }
pub enum FinishReason { Stop, ToolCalls, Length, ContentFilter, Other(String) }
pub struct Message { pub role: MessageRole, pub blocks: Vec<MessageBlock> }
pub enum MessageRole { User, Assistant, Tool }
pub enum MessageBlock {
    Text(String),
    Image { input: MediaInput },
    Thinking { text: String, replay: Option<ReasoningReplay> },
    ToolCall { id: String, name: String, arguments: Value },
    ToolResult { id: String, text: String, images: Vec<MediaInput>, failed: bool },
    Video { input: MediaInput },
    Document { input: MediaInput },
}
pub struct ReasoningReplay { pub provider_id: String, pub protocol: Protocol, pub data: Value }
pub struct ToolDefinition { pub name: String, pub description: String, pub parameters: Value }
```

`MessageBlock` 为 `#[non_exhaustive]`，外部 crate 通过 `text`、`image`、`video`、`document`、`thinking`、`tool_call`、`tool_result` 构造器创建块；`Video` 与 `Document` 的 `mime_type` 必须属于相应类别，协议不支持该类别的供应商在发送前返回 `Unsupported`；块结束事件由调用方在 `Finished` 前统一收尾。

```rust

pub struct MediaClient;
impl MediaClient {
    pub fn new(registry: ProviderRegistry, checkpoints: Arc<dyn TaskCheckpointSink>) -> Result<Self, ProviderError>;
    pub fn generate(&self, task_id: TaskId, request: MediaRequest, cancel: CancellationToken)
        -> BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>>;
    pub fn resume(&self, task_id: TaskId, checkpoint: MediaCheckpoint, verified_indices: BTreeSet<usize>, cancel: CancellationToken)
        -> BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>>;
    pub async fn price(&self, request: PriceRequest, cancel: CancellationToken) -> Result<Option<ProviderPrice>, ProviderError>;
    pub async fn balance(&self, provider_id: &str, cancel: CancellationToken) -> Result<ProviderBalance, ProviderError>;
}

pub struct ProviderRegistry;
impl ProviderRegistry {
    pub fn new() -> Self;
    pub fn register_builtin(&mut self, config: MediaProviderConfig, secret: Secret<String>) -> Result<(), ProviderError>;
    pub fn register_template(&mut self, config: MediaProviderConfig, document: &[u8], secret: Secret<String>) -> Result<(), ProviderError>;
    pub fn register_plugin(&mut self, config: MediaProviderConfig, plugin: Arc<dyn MediaProviderPlugin>) -> Result<(), ProviderError>;
    pub fn list_providers(&self) -> Vec<ProviderDescriptor>;
}

pub struct ProviderDescriptor {
    pub id: String,
    pub label: String,
    pub icon: Option<String>,
    pub readme: Option<String>,
    pub version: String,
    pub models: Vec<ProviderModel>,
    pub rules: Vec<Value>,
    pub supports_price: bool,
    pub supports_balance: bool,
    pub timeouts: MediaTimeouts,
}

pub struct ProviderModel {
    pub id: String,
    pub label: String,
    pub model_type: ProviderModelType,
    pub context_window: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub extra: Map<String, Value>,
}

pub struct ProviderTaskData { pub remote_id: Option<String>, pub extra: Map<String, Value> }
pub enum SubmissionStage { Prepared, Accepted, ResultsAvailable }
pub struct CheckpointAsset {
    pub index: usize,
    pub url: Url,
    pub mime_type: String,
    pub media_type: Option<MediaType>,
    pub expires_at: Option<i64>,
    pub extra: Map<String, Value>,
}
pub struct CheckpointFile {
    pub index: usize,
    pub path: String,
    pub bytes: u64,
    pub hash: String,
    pub mime_type: String,
    pub media_type: Option<MediaType>,
    pub extra: Map<String, Value>,
}

pub struct MediaCheckpoint {
    pub version: u32,
    pub provider_id: String,
    pub adapter_identity: String,
    pub connection_revision: String,
    pub stage: Option<SubmissionStage>,
    pub provider_data: Option<ProviderTaskData>,
    pub assets: Vec<CheckpointAsset>,
    pub asset_count: Option<usize>,
    pub files: Vec<CheckpointFile>,
    pub extra: Map<String, Value>,
}
impl MediaCheckpoint { pub fn effective_stage(&self) -> SubmissionStage; }

pub enum MediaSubmission { Complete(Vec<GeneratedMedia>), Accepted(ProviderTaskData) }
pub enum MediaPoll { Pending(Option<f32>), Complete(Vec<GeneratedMedia>), Failed(ProviderError), Cancelled }
pub enum MediaCancel { Confirmed, NotCancellable }
```

- `TextRequest::new` 接收已选模型 ID 与消息；系统提示、工具、思考档位与输出上限由 builder 补全。`TextClient::new` 验证配置，`stream` 在发送前验证模型、工具、消息与预算。
- `ToolCallStarted` 同时给出协议块 ID 与调用 ID。块 ID 只用于关联同一流内的增量；调用 ID 用于回传工具结果。OpenAI Responses 的两者分别对应输出项 ID 与 `call_id`，其余协议可相同。
- `MediaInput` 的 `mime_type` 是必填的媒体类型；`name` 只用于展示或上传命名。`Bytes` 只在进程内传递，模板会把受限额检查的字节编码为 Base64。
- `ProviderConfig.label` 与 `ModelConfig.extra` 保留旧设置中的显示名和未知字段；自定义请求头可能含凭据，不得写入日志。
- `MediaCheckpoint` 使用 camelCase 持久化；旧版无 `version` 的记录按 `effective_stage` 推断阶段。`CheckpointAsset` 允许保存带过期时间的签名 URL，但不得包含供应商凭据。
- `MediaClient::generate` 与 `resume` 返回的流以 `Started` 开始、以唯一终态结束；`Succeeded` 的产物已下载为字节，`Url` 只存在于检查点和适配器内部。
- `ProviderDescriptor.rules`、`icon` 与 `readme` 由适配器提供给界面；`providers` 不解释表单规则。更新检查不在本模块；适配器更新随应用或插件分发。内置适配器的 `rules` 只含本地化键（规则标题用 `titleKey`，校验消息用 `messageKey`，键名带供应商 ID 前缀），不含任何自然语言文案，由 `ui` 按键解析；模板与插件提供的 `rules` 保持不透明，原样交给界面，不参与宿主本地化。
- `MediaTimeouts` 由适配器声明提交、任务与下载上限；`colab` 的视频任务上限为 45 分钟，模板默认 30 分钟。

### 需要的端口

```rust
pub trait MediaProviderPlugin: Send + Sync {
    fn descriptor(&self) -> ProviderDescriptor;
    fn adapter_identity(&self) -> &str;
    fn generate(&self, request: MediaRequest, context: PluginContext)
        -> BoxFuture<'_, Result<MediaSubmission, ProviderError>>;
    fn resume(&self, data: ProviderTaskData, context: PluginContext)
        -> BoxFuture<'_, Result<MediaPoll, ProviderError>>;
    fn cancel(&self, data: ProviderTaskData, context: PluginContext)
        -> BoxFuture<'_, Result<MediaCancel, ProviderError>>;
    fn price(&self, request: PriceRequest, context: PluginContext)
        -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>>;
    fn balance(&self, context: PluginContext)
        -> BoxFuture<'_, Result<ProviderBalance, ProviderError>>;
    fn legacy_task_data(&self, data: &Map<String, Value>) -> Option<ProviderTaskData> { None }
}

pub struct PluginContext { pub task_id: Option<TaskId>, pub cancel: CancellationToken }

pub trait FileCache: Send + Sync {
    fn get<'a>(&'a self, key: &'a FileCacheKey) -> BoxFuture<'a, Option<CachedFile>>;
    fn put<'a>(&'a self, key: &'a FileCacheKey, file: CachedFile) -> BoxFuture<'a, ()>;
    fn remove<'a>(&'a self, key: &'a FileCacheKey) -> BoxFuture<'a, ()>;
}
pub struct FileCacheKey { pub provider_id: String, pub content_sha256: String }
pub struct CachedFile { pub file_id: String, pub expires_at: i64 }

pub struct TextRequestLimits {
    pub messages: usize,
    pub blocks_per_message: usize,
    pub tools: usize,
    pub tool_parameters_bytes: usize,
    pub system_characters: usize,
    pub total_bytes: u64,
}
impl TextRequestLimits { pub fn node_generation() -> Self; }
impl TextRequest { pub fn validate_limits(&self, limits: &TextRequestLimits) -> Result<(), ProviderError>; }
impl TextClient { pub fn with_file_cache(self, cache: Arc<dyn FileCache>) -> Self; }

pub trait TaskCheckpointSink: Send + Sync {
    fn save<'a>(&'a self, task_id: &'a TaskId, checkpoint: &'a MediaCheckpoint)
        -> BoxFuture<'a, Result<(), ProviderError>>;
}
```

- `MediaProviderPlugin` 由内置适配器、声明式模板和 `app` 适配的 Wasm 组件实现。生成端口只发起一次提交并返回结果或远端 ID，恢复端口只查询已接单的任务。生成或恢复端口返回 `Cancelled` 前必须确认远端已取消，或确认提交从未离开本机；否则返回 `ResultUnknown`。
- `adapter_identity` 标识适配器定义：内置 Rust 使用版本，模板使用定义内容的 SHA-256，Wasm 使用插件版本与组件哈希。`connection_revision` 由宿主保存在 `MediaProviderConfig`，表示供应商地址、账户和凭据配置，与 `adapter_identity` 相互独立，注册时不得由其中一项推导另一项。两项的用途是检查点身份记录与重新提交的守卫：身份不同时禁止重新提交，不阻止用已保存资源或远端 ID 恢复。
- 插件实例在构建时绑定自己的配置与密钥，`register_plugin` 只登记已绑定的实例及其 `MediaProviderConfig`，注册表只提供带配置的登记方式。设置变更后由 `app` 重新构建实例并构造新的注册表。
- `legacy_task_data` 默认返回 `None`；适配器声明支持旧 `MediaGenerationCheckpoint.providerData` 时返回映射结果。`ProviderTaskData.remote_id` 为空表示适配器没有远端任务标识（例如同步结果），此时恢复只能依赖已保存的 `assets`。
- `TaskCheckpointSink` 由 `app` 实现，经 `workspace` 写入并以任务为单位串行合并产物记录，合并规则见[恢复](#恢复)。保存失败的三种处理见同一节的表格：发送前返回 `NotSubmitted`，接单后保留内存中的远端 ID 并继续，结果列表保存失败返回 `ResultUnknown`。
- `ProviderRegistry` 按 ID 校验注册，冲突返回 `InvalidConfig`。内置清单不存在的 ID 返回 `Unsupported`。注册完成后的 `MediaClient` 持有不可变注册表；设置变更构造新客户端，在途任务保留原适配身份。
- `resume` 只使用检查点里的远端 ID、可重下载的产物地址或已验证索引，不重放提交。`verified_indices` 由宿主从当前验证结果取得；集合非空时验证数量和索引边界，已通过的索引不返回。为空时允许恢复尚未取得结果列表的任务。
- 检查点 `files` 由宿主更新和校验；本模块只使用显式传入的 `verified_indices` 跳过已验证项。所有适配器只提供远端 URL 或字节。
- `TaskEvent::Started` 表示本地流程开始，提交、轮询和下载分别用 `providers.submitting`、`providers.polling` 和 `providers.downloading` 报告进度，接单后检查点保存失败用 `providers.checkpoint_unsaved` 报告。每次调用只发一个终态。远端未确认终止时使用 `ResultUnknown`。
- 视频请求的 `reference_order` 只传给在描述符中声明支持引用顺序的适配器；传入时校验每个槽位指向的素材存在，且提示词里每个 `{{ref N}}` 都有对应槽位（`reference_order[0]` 对应 `{{ref 1}}`）。请求上限：提示词 100 000 字符，图片、视频、音频各 64 个，时长不超过 3600 秒，`reference_order` 不超过 256 项，`ReferenceMode.count` 取 1 到 256，供应商 ID 匹配 `^[a-z][a-zA-Z0-9]{0,95}$`，模型 ID 不超过 256 字符。
- 文本请求默认预算：单次请求内图片总量 20 MiB、请求体 32 MiB，可由 `ProviderConfig` 的两项限额覆盖。`FileCache` 由 `app` 实现并落盘到应用数据目录；`TextClient` 在未设置缓存时仍可上传，只是不复用。DeepSeek 文件上传的范围、限额与重试见[master 参考](#master-参考)，调用顺序为：查缓存、上传、替换请求中的文件引用；供应商指明文件失效时，移除缓存项、重新上传并重试一次，仍失败按供应商错误返回。
- 文本请求发送前剥离工具参数 schema 中的 `$defs` 与 `definitions` 引用。`TextRequestLimits::node_generation()` 给出 master 单次文本生成路径的上限（消息 2000、每条内容块 1000、工具 32、单个工具参数 100 KB、系统提示 100 000 字符、整个请求 8 MB），由走该路径的调用方显式校验，`agent` 的会话请求不套用。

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
| `RequestTooLarge` | `providers.request_too_large` | 超过请求预算。带 `budget`（请求体、图片总量、文件上传或上游 413 四种之一）、预算上限、实际字节数（上游 413 时未知）和超限的图片索引，界面据此提示减少哪一部分 |
| `NotSubmitted` | `providers.not_submitted` | 宿主确认尚未调用供应商（可安全重试） |
| `ResultUnknown` | `providers.result_unknown` | 请求可能已被接单，含安全的恢复标识（如已知远端任务 ID）。界面提供核对或继续恢复的入口 |
| `TaskFailed` | `providers.task_failed` | 供应商给出明确失败终态 |
| `Cancelled` | `providers.cancelled` | 被取消 |

`RequestTooLarge` 为 `#[non_exhaustive]` 结构变体，新增的字段是增量变化；上游返回 413 时映射到它而不是 `BadResponse`。重试资格由操作阶段及供应商能力共同确定。错误进入日志前清洗凭据和 URL 查询参数。

### 数据格式

- **文本供应商**：`settings.json` 的 `settings.customProviders[]`，字段见 master 参考；未知字段保留；`apiKey` 明文存放（沿用旧格式，是否迁移到系统钥匙串见待定问题）。
- **媒体供应商配置**：`settings.mediaProviderConfigs.<id>`（含 `apiKey` 与供应商规则字段）。
- **媒体供应商源码**（旧版 `<数据目录>/providers/*.ts`）：只做清单（文件名、供应商 ID、SHA-256、配置键）并保留原文件，见[供应商迁移](#供应商迁移)。
- **任务检查点**：camelCase 持久化，字段与旧 `MediaGenerationCheckpoint` 同名，保留未知字段。新写入使用 `version: 1`；无 `version` 的记录按旧格式读取，并由 `effective_stage` 从 `providerData`、`assets`、`files` 推断阶段。旧 `files` 缺少 `bytes` 时按 0 读取，旧 `assets` 缺少索引时按数组顺序补齐；高于 1 的版本拒绝恢复；无 `adapterIdentity` 的旧记录按空值读取。`remote_id` 缺失合法。签名产物 URL 可保存在任务记录中，并带 `expiresAt`；凭据、请求正文和二进制不写入检查点。无法解析、无可验证产物且无远端标识的旧在途任务进入结果未知。
- **声明式模板**：`app` 通过工作区读取和保存。兼容格式及验证规则见[声明式媒体模板](#声明式媒体模板)。模板可声明 `label`、`icon`、`readme`、`rules` 与 `assetOrigins`；`rules` 对 `providers` 是不透明 JSON。
- 模型清单 `models[]`：`id`、`label`、`type`（`text/image/video/audio`）、`rules`、`imageSizes`、`imageRatios`、`durationResolutionMap`、`voices`、其余未知字段保留，ID 唯一，最多 2000 个。媒体请求只接受 `image/video/audio` 模型，`text` 条目保留在清单中但不参与媒体路由。

### 并发与线程

全部 `async`，运行在 `tokio` 运行时上；调用方不在 UI 线程等待。`TextClient` 与 `MediaClient` 可克隆（内部共享连接池）。`app` 在后台持续消费流并登记终态，界面订阅的释放不改变任务生命周期。取消用令牌并等待可核对的结果。媒体任务并发由调用方控制；本模块对同一供应商的并发请求不做全局限制，但遵守限流响应。

### 稳定性

所有跨 crate 的公开数据结构为 `#[non_exhaustive]`；新增事件、错误、媒体字段和供应商是增量变化。删除字段或改变稳定错误码是破坏性变更。

## 对其他模块的要求

- `agent` 消费 `TextClient`、`TextRequest`、`TextEvent` 及相关文本类型，媒体能力经 `app` 工具端口交付。
- `app` 分配任务 ID，持久化检查点和终态，把生成结果经 `workspace` 保存与验哈希。供应商的流式成功只表示结果已获得。工作区发布成功后，`app` 才登记任务成功。发布失败后从已有产物或远端任务恢复，保持原提交不变。
- `app` 持有报价缓存（最多 500 项、30 秒，失败结果 5 秒，`fresh` 绕过）与余额快照；`price` 与 `balance` 不缓存。`app` 实现 `FileCache`、检查点合并（`files` 以已存值为准）、旧 `media<sha>.bin` 的还原和旧 TS 供应商清单，并在身份或连接修订变化时仍把检查点交给 `resume`。
- 连接器、插件与日志词表的相应改动由对应文档说明：`plugins` 的 Wasm 适配需按 `remote_id: Option<String>`、`legacy_task_data` 与按实例绑定配置调整；`logging` 词表需收录 `providers.checkpoint_unsaved`；`types` 的 `TaskProgress` 阶段码沿用既有结构，无需变更。
- 文本请求以 `debug` 记录 provider、模型与协议；媒体以 `task_id` 记录开始、轮询、检查点失败、取消与终态。结果未知及检查点失败记 `warn`，不记录凭据、提示词、回复或文件内容。
- 首事件延迟、媒体下载峰值内存和取消收尾耗时列入手动验收。界面通过稳定码本地化。

## 验收与测试

验收项如下。运行 `cargo test -p providers`，所有 HTTP 用本地 `wiremock`，不访问真实供应商。下列用例为实现验收目标。

- **文本流**：三种协议按官方文档构造的脱敏 SSE 回放；覆盖文本、思考增量、交错工具分片拼装、并行工具调用、用量统计、结束原因与断流错误。
- **推理档位**：`model_reasoning` 对照 master 的用例：未知模型缺省低中高、显式 `false` 关闭、显式接口值、中转站取交集且接口值一致；Anthropic 显式 effort 的兼容开关。
- **模型限制**：`model_limits` 的优先级与兜底值。
- **请求头与地址**：非法请求头、重复（大小写）、基地址规范化、图片与请求体预算、取消。
- **取消与超时**：预取消的文本请求返回 `Cancelled`；流进行中取消停止读取；媒体接单后本地取消进入 `ResultUnknown`；适配器超时保留检查点。
- **媒体任务**：假适配器记录提交、查询与取消次数。覆盖发送前检查点失败、接单后保存失败并取消远端、适配器身份或连接变更、任务超时、重复结果索引、已验证产物跳过下载，以及检查点产物字段的旧 camelCase 读取。
- **适配来源**：内置 `volcengine` 覆盖 Seedream 同步出图、Seedance 异步提交/轮询/取消；模板覆盖同步、异步轮询、报价、余额、重复模型、无效路径与认证冲突；Wasm 端口用脚本化 fake 覆盖提交、恢复、取消和缺失只读能力。
- **报价与比例**：`quote_total` 的总价、单价、区间、货币符号和过长小数用例；`video_ratios` 的时长/分辨率合并与缺省比例。
- **文本配置**：`model_reasoning` 的未知模型缺省低中高、显式关闭、显式接口值、中转站交集与 Anthropic adaptive 开关；`model_limits` 的上限表、目录、用户配置和兜底优先级；三协议请求头的重复与非法值校验。
- **旧检查点**：`CheckpointAsset` 的 camelCase 字段往返；无 `adapterIdentity`、无 `version`、`remote_id` 缺失的记录可读；`legacy_task_data` 的映射。
- **恢复语义**：`Prepared` 且无远端 ID 的 `resume` 返回 `ResultUnknown`；身份或连接修订变化时仍用已保存资源恢复且不提交；保存失败三种时机各得到表中结果；混有字节的结果不写 `assets`；`files` 不被后续保存覆盖。
- **下载**：`MediaTimeouts.download` 生效；重定向跟随、跨主机不带认证、私网目标拒绝；魔数检测与扩展名白名单；401/403/404/410 触发一次刷新；下载失败返回 `ResultUnknown`。
- **请求**：`VideoMode` 数组、`reference_order` 与 `{{ref N}}` 校验、各项上限；`RequestTooLarge` 的预算种类与图片索引、上游 413 映射；`MessageBlock` 的视频与文档块；工具 schema 的 `$defs` 剥离；`node_generation` 上限。
- **文件上传**：DeepSeek 三种协议的上传、缓存命中、过期时间校验、失效 ID 重试一次、64 MiB/200 MiB/600 张上限。
- **只读期限**：模型列表 30 秒、报价 8 秒、余额 20 秒；`Retry-After` 超过剩余期限不重试。
- **真实协议**：对真实供应商的验证不进入默认测试，见 `issues/providers-real-protocol-fixtures.md`。

## 待定问题

- **密钥存放**：`settings.json` 沿用旧格式。本次迁移使用该存储，系统钥匙串是否提供另行决定；接口继续接收独立凭据。
- **火山首批模型范围（需所有者决定）**：首批内置 `volcengine` 只带 Seedance 2.5 与 Seedream 5.5，是否补充旧项目用到的其他型号与 Endpoint，取决于所有者实际开通的清单；清单保持可覆盖，不写死账号相关的 Endpoint ID。
- **模板远程模型清单（需所有者决定）**：master 的 TS 供应商可声明 `modelsUrl` 拉取模型。模板版本 1 已冻结且只含内联清单，是否以不兼容的新版本增加 `models` 的 GET 映射，或只让 Wasm 插件提供，由所有者决定。
- **重定向目标范围**：下载重定向拒绝私网目标的判定是否与 `connectors` 的网页抓取共用同一套规则，由两个模块的所有者确认；确认前各自实现，规则取严。
- **TLS 信任根（需所有者决定）**：`reqwest` 的 `rustls-tls` 只使用内置的 webpki 根证书，企业根证书或系统信任库里的自签根不会被采用；改用系统信任库需要启用 `rustls-tls-native-roots`，会改变各平台的证书行为。是否切换，由所有者结合 Windows/Linux 的验证结果决定。
- **内置模型目录**：`model_catalog.json` 与 `model_limits.json` 从 `@earendil-works/pi-ai@0.85.1`（MIT）和旧版上限表提取，保留来源说明；随发行包更新或独立更新由使用反馈决定，本批采用随版本发布的静态数据。
