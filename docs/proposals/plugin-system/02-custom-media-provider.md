# Sprint B · 自定义媒体供应商

本阶段把声明式模板和 Wasm 适配器接入语义项目的模型列表、编译、生成、报价和恢复。[供应商契约](../../migration/modules/providers.md) 定义领域类型、任务检查点和三类来源。第三方实现选择模板覆盖固定 HTTP/JSON 协议，复杂的请求编排或响应转换使用 Sprint A 的 `media-provider-plugin` world。内置 Rust 适配器继续沿用现有接口。浏览器桥接不参与供应商或 DAG 调度。

## 注册与配置

`crates/providers/src/contracts.rs::MediaProviderPlugin` 已含 `descriptor`、`parameter_schema`、`adapter_identity`、`generate/resume/cancel/price/balance` 和 `legacy_task_data`。复用 `ProviderRegistry::register_template`、`register_plugin`、`semantic_model_schema` 和 `crates/providers/src/template.rs::TemplateAdapter`。当前 `app::assemble_media_registry` 可预接已建好的 Rust trait 对象，但未将选中的凭证与配置绑定给该对象。语义运行还有 `AppPorts::semantic_media_provider` 的单注入路径。B 从一份不可变注册表快照查询模型和 adapter，覆盖预览、报价、运行、恢复、设置与 CLI。每个 `provider_id` 只激活一个明确选定的来源，选择冲突时保留上次成功配置。旧恢复读取原来源身份来判定恢复权限。测试注入口走同一注册表，避免出现可报价却无运行适配器的分歧。

存储遵循现有 `settings.mediaProviderConfigs.<id>`，增加明确的来源与修订字段，来源分别为内置 ID、模板摘要、包 ID 加贡献 ID。设置和旧配置未知字段保留。模板导入先预览 ID、origin、认证方式、模型与操作。用户确认后，`app` 写入 `providerTemplates/<sha256>.json` 并用 settings CAS 切换来源指针。SHA-256 计算覆盖完整模板原始字节，包括模型、各模型的内联 schema、网络来源和协议映射。授权、注册快照和任务适配器身份引用同一个模板摘要。一个摘要只对应一份不可变文档。禁用和切换来源后即时撤销新任务入口。模板配置与 A 的插件普通配置分离。

对 `<data>/providers/*.ts` 保留现有 `adapters/legacy_providers.rs::scan_providers` 盘点，显示文件名、有效 ID、摘要、已有配置键。源文件保持原样，提供手动选新来源。模型和表单使用选定来源的声明。用户单独确认时才通过已有删除流程删除指定文件。

## 声明式模板格式

模板为单份 UTF-8 JSON，`format` 固定为 `openflow.media-provider-template`。文件解析时拒绝重复键，协议与 schema 对象使用封闭字段集。导入及激活前校验整份文档，解析、模型、schema 或协议映射中有一项无效即拒绝注册。

| 字段 | 契约 |
| --- | --- |
| `format`、`id`、`models` | 均必填。 `id` 与注册供应商 ID 匹配。 `models` 为非空数组，每项必填 `id`、`type` 和内联 `schema`，可选 `label`。模型 ID 唯一，`type` 为 `image`、`video` 或 `audio`。顶层 `label`、`icon`、`readme`、`rules` 为可选展示元数据 |
| `models[].schema` | 必填 `family`、`parameters`、`inputRoles`、`supportsNegativePrompt`、`requiresPrompt`。采用下节的参数与角色结构，`MediaType` 取模型自身显式声明的 `type`。空数组明确表示无相应能力。拒绝重复参数键或角色名、超限数量、无效默认值和不合法区间。每项直接转换为 `ModelParameterSchema`，`allow_unknown_parameters` 固定为 `false` |
| `baseUrl`、`authentication`、`headers`、`assetOrigins` | 必填固定服务地址与认证方式。认证为 `none`、`bearer` 或固定名称的 `header`，由宿主注入凭证。可选固定请求头和额外产物 origin，校验名称冲突，凭证存储在模板之外。产物 origin 未声明时使用 `baseUrl` 的 origin。服务与产物 origin 都纳入导入授权 |
| `operations`、`balance` | `operations` 必填，按媒体类型组织。每个声明的模型类型必须有 `generate`，可有 `price`，按供应商可选顶层 `balance`。提交使用固定 POST 相对路径。查询使用固定 GET 或 POST 相对路径。复用现有常量及 JSON Pointer 映射语法，预检映射字段与该操作的输入及关联模型 schema。同步响应映射为有序产物。异步响应须提供任务 ID、固定查询操作和互斥终态映射。使用已有请求及下载安全验证 |

模板执行器的协议范围是固定操作和数据映射。模型列表、媒体类型、可用操作和 schema 一起验证，模板模型的 schema 修订沿用整份文档的摘要。预览、报价、语义生成、直接请求都走同一个显式 schema 查询与请求校验。内置和 Wasm 适配器也必须对每个可调用模型提供 schema。未知模型或缺失 schema 返回 `providers.schema_unavailable`。未知参数、角色以及违反边界的值在派发请求前拒绝。声明默认值须通过同一类型校验，模型类型、供应商元数据与输入内容均不得触发通用或推断的 schema。

B 实施时须修订 [供应商模块的模板冻结契约](../../migration/modules/providers.md#declarative-media-templates) 和 [请求路径说明](../../migration/modules/providers.md#three-request-paths)。以本节的单一模板格式替换既有冻结格式，取消无 schema 模板和其直接调用兼容路径。去掉 `ProviderRegistry::model_schema` 的宽松回落，将它与 `semantic_model_schema` 收敛到同一严格实现，并对齐相应数据格式及验收条目。

以下模板为一个接受文本提示和输出数量参数的图像模型。

```json
{
  "format": "openflow.media-provider-template",
  "id": "example",
  "baseUrl": "https://example.invalid",
  "authentication": { "type": "bearer" },
  "models": [
    {
      "id": "image-1",
      "type": "image",
      "schema": {
        "family": "example",
        "parameters": [
          { "key": "n", "type": "integer", "minimum": 1, "maximum": 4, "default": 1 }
        ],
        "inputRoles": [],
        "supportsNegativePrompt": false,
        "requiresPrompt": true
      }
    }
  ],
  "operations": {
    "image": {
      "generate": {
        "request": {
          "method": "POST",
          "path": "images",
          "json": {
            "model": { "from": "/model" },
            "prompt": { "from": "/prompt" },
            "n": { "from": "/n" }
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

## Wasm 适配器

在 `app/src/adapters/media_provider_plugin.rs` 增加 `WasmMediaProvider`，以 `(provider_id, plugin_id, package_digest, connection_revision)` 为实例绑定。先从 `provider_settings.rs::hydrate_media_settings` 及凭证存储解析选定配置，剔除 `apiKey`、`apiKeyRef`、授权头、token 及其它敏感字段。每个配置实例创建独立 Store，在纯激活窗口调用 `bind`。参数只有 provider ID 和配置声明允许的非敏感字段。校验 catalog 后缓存为不可变 Rust 类型，始终以该缓存同步供给 trait 的 `descriptor`、`parameter_schema`、`adapter_identity` 和旧任务映射。Store 淘汰后可按同一绑定重建，重新比对 catalog 摘要。插件、配置或 key 变更建立新 snapshot 和新 Store，撤销旧凭证注入能力。任务只保存适配器身份及 `compute_connection_revision` 的宿主 HMAC（包含有效配置、认证用途和实际 secret，包摘要纳入 adapter identity）。

复用 `app::SystemCredentialStore` 与设置层现存的 `apiKeyRef`，读取旧明文仅供用户确认迁移与现有兼容路径。新配置只接受宿主控制的密钥编辑控件，通过可回滚的引用切换处理 settings CAS 与 OS 凭证写入，避免冲突覆盖正在用的密钥。`host-http.send(use-bound-auth=true)` 只能在当前 provider actor 正在处理 `generate/resume/cancel/price/balance` 且目标为用户批准的精确认证 origin 与路径作用域时使用，认证 scheme 或固定 header 由配置声明决定。宿主过滤 guest 的认证头和响应头，禁止将头转发到重定向或产物 CDN，guest 不接触凭证、存储引用或其它实例的信息。认证服务仍需可信，响应体可能回显上游已收到的数据。限制可读响应、拒绝已知凭证回显并按用户授权描述数据去向，认证和资源 egress 都依 A 的权限校验。支持需要原始密钥计算任意协议的插件属于独立凭证授权设计。

### Wire 数据与转换

| WIT 项 | 宿主映射及约束 |
| --- | --- |
| `guest-media-provider.catalog` | `descriptor-json` 对象包含 `id,label,version,models`，可有 `icon,readme,rules,supportsPrice,supportsBalance,timeouts`。models 使用 [供应商模型字段](../../migration/modules/providers.md#data-format)。timeouts 用 `submitMs,taskMs,downloadMs`，限制在宿主策略。继承 `ProviderRegistry::register_plugin` 的 ID、模型唯一性和大小校验 |
| `model-schemas-json` | 按模型 ID 映射至 `{family,mediaType,parameters,inputRoles,supportsNegativePrompt,requiresPrompt}`，必须逐项覆盖 catalog 声明的模型，`mediaType` 必须匹配该模型的类型。schema 修订由宿主以规范化摘要派生。直接转换为现有的一模型一份 `ModelParameterSchema`。参数 `{key,type,required?,default?,creative?,valueMap?,minimum?,maximum?,maximumCharacters?,values?}` 对应 `ParameterSpec` 和 `ParameterValueType`，type 取 `integer/number/boolean/text/enumeration`，仅允许对应类型的范围与默认值。角色 `{role,mediaType?,minimum,maximum}` 对应 `InputRoleSpec`，映射宿主已知角色。 `mode` 在声明的参数或角色约束内验证 |
| `generate-request` | `MediaRequest` 的已验证 prompt、参数对象、mode、负向提示、引用媒体与顺序。 `reference-order` 为零基下标入 `references`，允许引用同一资产多次且位置稳定。上传由宿主使用媒体 handle 和 multipart 的流式能力执行，验证大小/MIME、引用角色和实际文件版本 |
| `task-data` | `remote-id` 原样映射 `ProviderTaskData.remote_id: Option<String>`，`extra-json` 是有界对象，保存恢复所需最小信息（最多 16 KiB）。拒绝凭证、原始请求/响应、二进制和路径。缺少远端 ID 合法。只有 adapter 声明有可验证的替代恢复证据时才继续查询。没有证据时结果未知，绝不重提 |
| `legacy-mapping` | 激活时缓存有限顶层字段映射。 `format-id` 对应宿主已知的旧 `providerData` 格式，按声明读取作业 ID、模型和媒体类型并验证类型和大小。同步 `legacy_task_data` 仅在已有格式判别、同 ID 与字段检查都成立时返回结构，否则返回 `None`。复杂兼容转换可以后续显式扩展，避免同步 trait 阻塞调用 Wasm |
| `submission/poll/cancel-outcome` | `pending` → `Accepted`，`waiting` → `Pending`（进度为 null 或 0–1），`completed` → `Complete`。明确的远端失败或取消才返回对应终态。 `cancelled` → `Confirmed`，`unsupported` → `NotCancellable`。`unconfirmed` 或 `already-finished` 保留已知状态并走恢复，不伪造已取消 |
| `artifact` | 远程 HTTPS URL 带可选过期时间，由宿主对每跳验证批准的 asset origin、实际连接 IP、大小、内容及 MIME，使用 `MediaClient` 的下载/暂存链路。每次提交返回稳定顺序，宿主赋 index。inline 允许小结果，单项与总量均限 2 MiB，`InlineAssetDelivery` 负责落盘。大文件走流式下载 |
| `price/balance` | `price` 可返回 null 或 `{price,tips,totalAmount?}`。`balance` 可返回 null 或 `{balance,unit,keyBalance,totalConsumption?,totalRecharge?}`，`keyBalance` 为 `{state,value?}`，状态为 `unavailable/unlimited/limited`。数值必须有限，额度与单价符合当前领域范围。无报价为未知，未支持余额映射为 `providers.unsupported` |

两个 catalog JSON 对象以 UTF-8、各 256 KiB 上限和闭合字段集校验。`settings-json`、`parameters-json`、`reference-metadata-json` 分别限 64 KiB。`reference-metadata-json` 是按角色分组的数组映射，条目为 `mimeType,sizeBytes` 及可选的 `width,height,duration,frameRate`，来自 `PriceReference`。multipart 在 B 为 `connectors/src/web.rs::HttpRequest` 的现有字节请求接入有界流式 body，只消费经 `app` 验证的句柄。在此之前，运行时对 multipart 返回 `plugins.capability_unavailable`。扩展字段以新的协议版本承载。模板与 Wasm catalog 复用 `providers` 的领域 schema 解析和校验，由各自的输入结构确定模型类型。`plugins` 对领域数据保持透明。媒体配置在 registry 中仅保存受控配置及修订，`bind`、报价、取消和恢复均从实例绑定获取上下文。

## 调用与恢复

保留 `MediaClient::generate/resume` 对提交与轮询的编排。在调用远端前 `TaskCheckpointSink` 先保存 Prepared。接受后立即保存 provider 证据，再轮询。下载前保存结果索引与可持久化位置。每次 guest 调用有独立截止（出队前起算，submit/poll/cancel 首发最多 30 s、price 8 s、balance 20 s），同时受外层任务剩余预算和共享取消约束。等待远端的整个任务由 `MediaClient` 驱动，多次轮询释放 actor，禁止 guest 在一个调用内长时间等待或自动重试提交。用宿主记录的认证与 HTTP 派发证据区分确定未发送和已进入不确定状态。提交路径发生 trap、超时、断连或无可验证回执时，凡可能已发送都返回 `ResultUnknown`。只有 `NotSubmitted` 可以安全重试。

恢复先验已发布文件与 hash，再按 checkpoint 的任务/连接身份查可用适配器，并走 `resume` 查询而非 `generate`。身份不同默认仅使用原批准来源和可验证的已有产物。新适配器可以在明确的格式兼容与账户匹配证据下接手查询，并受新授权。缺失 `remote_id` 的历史记录仍可读。恢复 `media<sha>.bin` 沿用 `crates/app/src/adapters/media_checkpoint.rs::restore_legacy_blob`。老格式字段无法映射且没有可验证产物则保持结果未知。保持 `files`、未识别字段、下载过期换链次数和 `verified_indices` 去重规则。项目输出由 `app` 通过语义任务账本与发布事务处理，设置或账本中仅存允许的证据，不写 secret 和任意响应内容。

## 实施与验收

| 里程碑 | 文件与接线 | 验收 |
| --- | --- | --- |
| B1 · 模板与来源 | `crates/providers/src/{template,contracts}.rs` 解析内联 schema 并合并两条严格查询。`crates/app/src/{provider_settings,adapters/media_provider_plugin}.rs` 导入、验证、选源和快照。`crates/ui/src/settings/{models,media_and_local_models}.rs` 展示类型、状态和模型规则 | `cargo test -p providers --test template_adapter --test semantic_requests`。覆盖同步和异步、价格与余额、缺失或非法 schema、未知模型和参数、URL 与认证字段冲突、仅改变 schema 时模板摘要变化。验证直接调用与语义入口在无 schema 时均不发请求 |
| B2 · Wasm 与实例绑定 | 复用 A WIT、`PluginHandle` 和 `HostServices`。`app/src/adapters/media_provider_plugin.rs` 转换 catalog 与请求，实现 `WasmMediaProvider`。 `credentials.rs`、`provider_settings.rs` 路由凭证及安全更新 | `cargo test -p providers --test plugin_port` 与 `cargo test -p app --test provider_settings`。离线组件夹具验证两个 provider ID 的配置、密钥、取消、重建与恢复隔离。仅使用可控 HTTP 响应 |
| B3 · 语义生成与恢复 | 将 `crates/app/src/semantic_run.rs` 的预览/报价、`media_generation.rs::semantic_media_registry` 与恢复路由、`platform_entry.rs` 的生成编译和执行接入共享快照。保留 `AppPorts::with_semantic_media_provider` 注入用途，通过相同路径进行验收 | `cargo test -p app --test semantic_generation_compile --test semantic_generation --test semantic_generation_ledger`。`cargo test -p providers --test media_recovery --test media_download`。验证空 remote ID、显式 legacy 映射、准备后未收到回执、轮询中撤权、换来源、恢复已验证输出不重复提交 |

验收夹具使用临时项目、包内示例 schema、假凭证仓及受控协议回放。Colab 等实际第三方运行环境由其适配器仓库独立验证协议、账户授权及中断语义。验收不消耗真实供应商额度。
