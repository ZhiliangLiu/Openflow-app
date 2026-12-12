# Sprint B · 自定义媒体供应商

本阶段把声明式模板和 Wasm 适配器接入语义项目的模型列表、编译、生成、报价和恢复。[供应商契约](../../migration/modules/providers.md) 定义领域类型、任务检查点和三类来源。第三方实现选择模板覆盖固定 HTTP/JSON 协议，复杂的请求编排或响应转换使用 Sprint A 的 `media-provider-plugin` world。内置 Rust 适配器继续沿用现有接口。浏览器桥接不参与供应商或 DAG 调度。

## 注册与配置

`crates/providers/src/contracts.rs::MediaProviderPlugin` 已含 `descriptor`、`parameter_schema`、`adapter_identity`、`generate/resume/cancel/price/balance` 和 `legacy_task_data`。复用 `ProviderRegistry::register_template`、`register_plugin`、`semantic_model_schema` 和 `crates/providers/src/template.rs::TemplateAdapter`。当前 `app::assemble_media_registry` 可预接已建好的 Rust trait 对象，但未将选中的凭证与配置绑定给该对象。语义运行还有 `AppPorts::semantic_media_provider` 的单注入路径。B 从一份不可变注册表快照查询模型和 adapter，覆盖预览、报价、运行、恢复、设置与 CLI。每个 `provider_id` 只激活一个明确选定的来源，选择冲突时保留上次成功配置。旧恢复读取原来源身份来判定恢复权限。测试注入口走同一注册表，避免出现可报价却无运行适配器的分歧。

存储遵循现有 `settings.mediaProviderConfigs.<id>`，增加明确的来源与修订字段，来源分别为内置 ID、模板摘要、包 ID 加贡献 ID。设置和旧配置未知字段保留。模板导入先预览 ID、origin、认证方式、模型与操作。用户确认后，`app` 写入 `providerTemplates/<sha256>.json` 并用 settings CAS 切换来源指针。SHA-256 计算覆盖完整模板原始字节，包括模型、各模型的内联 schema、网络来源和协议映射。授权、注册快照和任务适配器身份引用同一个模板摘要。一个摘要只对应一份不可变文档。禁用和切换来源后即时撤销新任务入口。模板配置与 A 的插件普通配置分离。

Sprint B 移除旧版 TS 供应商支持。删除 `crates/app/src/adapters/legacy_providers.rs::scan_providers` 及同模块的 `delete_provider`，去掉 `provider_settings.rs` 的装配调用、`MediaProviderSettings::legacy_providers`、`LegacyMediaProvider` 与 `MediaProviderChange::RemoveLegacy`。在 `crates/ui/src/settings/models.rs` 移除 `MediaModelsPage::render_page` 中读取 `settings.legacy_providers()` 的区块及 `LegacyDeleteEditor`、`open_legacy_delete`、`delete_legacy` 和对应文案。现存 TS 文件留在磁盘，应用停止枚举和处理。有配置但无现行来源的 `settings.mediaProviderConfigs.<id>` 项在设置展示、注册、凭证读取和运行时均跳过，原值留在 `settings.json`。继续通过按路径 CAS 保留未知字段及同级键。

实施时同步更新 [providers.md 的来源迁移](../../migration/modules/providers.md#provider-migration)、[数据格式](../../migration/modules/providers.md#data-format) 和 [宿主要求](../../migration/modules/providers.md#requirements-for-other-modules)。在 [app.md](../../migration/modules/app.md) 移除旧 TS 选择与目录注册的承诺，包括 `master reference` 中对应的兼容行为、[旧路由映射](../../migration/modules/app.md#legacy-route-entries) 的 `desktop/providerFile/*`、[媒体恢复](../../migration/modules/app.md#media-recovery) 的盘点描述、[供应商设置](../../migration/modules/app.md#provider-and-model-settings) 及相应公开接口、错误与验收。同步清理 [ui.md 媒体模型设置](../../migration/modules/ui.md#settings-sections) 中的对应操作。历史任务的检查点、已落盘成果和明确支持的恢复映射仍按 [调用与恢复](#调用与恢复) 处理。

## 声明式模板格式

模板为单份 UTF-8 JSON，`format` 固定为 `openflow.media-provider-template`。文件解析时拒绝重复键，协议与 schema 对象使用封闭字段集。导入及激活前校验整份文档，解析、模型、schema 或协议映射中有一项无效即拒绝注册。

| 字段 | 契约 |
| --- | --- |
| `format`、`id`、`models` | 均必填。 `id` 与注册供应商 ID 匹配。 `models` 为非空数组，每项必填 `id`、`type` 和内联 `schema`，可选 `label`。模型 ID 唯一，`type` 为 `image`、`video` 或 `audio`。顶层 `label`、`icon`、`readme` 为可选展示元数据。`rules` 为可选的供应商连接配置字段，格式见 [配置表单](#配置表单) |
| `models[].schema` | 必填 `family`、`parameters`、`inputRoles`、`supportsNegativePrompt`、`requiresPrompt`。采用下节的参数与角色结构，`MediaType` 取模型自身显式声明的 `type`。空数组明确表示无相应能力。拒绝重复参数键或角色名、超限数量、无效默认值和不合法区间。每项直接转换为 `ModelParameterSchema`，`allow_unknown_parameters` 固定为 `false` |
| `baseUrl`、`authentication`、`headers`、`assetOrigins` | 必填固定服务地址与认证方式。认证为 `none`、`bearer` 或固定名称的 `header`，由宿主注入凭证。可选固定请求头和额外产物 origin，校验名称冲突，凭证存储在模板之外。产物 origin 未声明时使用 `baseUrl` 的 origin。服务与产物 origin 都纳入导入授权 |
| `operations`、`balance` | `operations` 必填，按媒体类型组织。每个声明的模型类型必须有 `generate`，可有 `price`，按供应商可选顶层 `balance`。提交使用固定 POST 相对路径。查询使用固定 GET 或 POST 相对路径。复用现有常量及 JSON Pointer 映射语法，预检映射字段与该操作的输入及关联模型 schema。同步响应映射为有序产物。异步响应须提供任务 ID、固定查询操作和互斥终态映射。使用已有请求及下载安全验证 |

模板执行器的协议范围是固定操作和数据映射。模型列表、媒体类型、可用操作和 schema 一起验证，模板模型的 schema 修订沿用整份文档的摘要。预览、报价、语义生成、直接请求都走同一个显式 schema 查询与请求校验。内置和 Wasm 适配器也必须对每个可调用模型提供 schema。未知模型或缺失 schema 返回 `providers.schema_unavailable`。未知参数、角色以及违反边界的值在派发请求前拒绝。声明默认值须通过同一类型校验，模型类型、供应商元数据与输入内容均不得触发通用或推断的 schema。

B 实施时须修订 [供应商模块的模板冻结契约](../../migration/modules/providers.md#declarative-media-templates) 和 [请求路径说明](../../migration/modules/providers.md#three-request-paths)。以本节的单一模板格式替换既有冻结格式，取消无 schema 模板和其直接调用兼容路径。`ProviderRegistry::model_schema` 已委托给 `semantic_model_schema`，B 同步移除 `TemplateAdapter::parameter_schema` 构造 `allow_unknown_parameters(true)` 宽松 schema 的回落路径，并对齐相应数据格式及验收条目。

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

在 `app/src/adapters/media_provider_plugin.rs` 增加 `WasmMediaProvider`，以 `(provider_id, plugin_id, package_digest, connection_revision)` 为实例绑定。先从 `provider_settings.rs::hydrate_media_settings` 及凭证存储解析选定配置，剔除 `apiKey`、`apiKeyRef`、授权头、token 及其它敏感字段。每个配置实例创建独立 Store，在纯激活窗口调用 `bind`。参数只有 provider ID 和配置声明允许的非敏感字段。校验 catalog 后缓存为不可变 Rust 类型，始终以该缓存同步供给 trait 的 `descriptor`、`parameter_schema`、`adapter_identity` 和旧任务映射。Store 淘汰后可按同一绑定重建，重新比对 catalog 摘要。插件、配置或 key 变更建立新 snapshot 和新 Store，撤销旧凭证注入能力。任务只保存适配器身份及 `adapters/media_provider_plugin.rs::compute_connection_revision` 的宿主 HMAC（包含有效配置、认证用途和实际 secret，包摘要纳入 adapter identity）。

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

恢复先验已发布文件与 hash，再按 checkpoint 的任务/连接身份查可用适配器，并走 `resume` 查询而非 `generate`。身份不同默认仅使用原批准来源和可验证的已有产物。新适配器可以在明确的格式兼容与账户匹配证据下接手查询，并受新授权。缺失 `remote_id` 的历史记录仍可读。恢复围绕 `crates/app/src/media_generation.rs` 中的原生语义任务检查点运行，仅在适配器通过 `MediaProviderPlugin::legacy_task_data` 显式映射已知旧 `providerData` 字段时参与接管；老格式字段无法映射且没有可验证产物则保持结果未知。保持 `files`、未识别字段、下载过期换链次数和 `verified_indices` 去重规则。项目输出由 `app` 通过语义任务账本与发布事务处理，设置或账本中仅存允许的证据，不写 secret 和任意响应内容。

## 界面与用户体验

沿用 `crates/ui/src/settings/models.rs::MediaModelsPage` 的筛选、选中行、表下详情及 revision 刷新。 `settings-media-models` 采用 E0 的 Reading 宽度、`Surface`、`SectionHeader` 和单滚动容器。使用 `AppTheme` 与已有共有组件，表单加载、空列表、错误和禁用都给出明确状态。页面仅页头「添加供应商」为 Primary。打开对话框后，背景页不可操作，对话框自身最多一个 Primary。危险操作放详情下方的「危险区」，不可逆操作用 `AppDialog` 的 Destructive 变体，标题写明对象，取消后焦点回到触发控件。业务操作经 `AppHandle`，视图根据 revision 与事件更新，忽略与当前选择不匹配的异步结果。 [屏幕规范](../../design/SCREENS.md#settings) [共有组件](../../design/COMPONENTS.md#shared-components) [UI 规则](../../../crates/ui/AGENTS.md)

### 添加与试跑

1. **入口。** 「添加供应商」打开一个 `AppDialog`。用两项 `SegmentedControl` 选择「导入模板文件」或「使用插件供应商」。模板页通过 `app` 的 `Dialogs` 选择本地 JSON，取消文件选择回到此页。插件页用 `Select` 列出已安装且已启用的媒体贡献，按插件名、供应商 ID 和包版本标识，显示必需权限的可用性。空状态和已有选项旁均可通过「打开插件设置」转到 `settings-plugins`，转场前关闭当前对话框。安装与启用走 Sprint A 的插件页。选择和预览均在同一对话框中切换内容。
2. **模板预览。** 选择文件后进入加载态，再在同一对话框按三个 `FormSection` 展示：身份与连接包含供应商 ID、标签、服务 origin、产物 origins 和认证类型。模型表展示 ID、名称、媒体类型，以及必填参数、默认值、有效范围、必需引用角色等摘要，选中行展开完整 schema。操作区展示对应媒体类型的同步或异步生成、轮询及价格与余额支持情况。预览使用已校验的不可变草稿，绑定摘要和当前设置修订，导入不重新读取文件路径。
3. **校验失败。** 用 `InlineAlert` 显示首个错误和错误总数，列表为每项保留 JSONPath，例如 `$.models[0].schema.parameters[1].default`，以及稳定错误码 `providers.invalid_config`。能定位到预览字段时用 `Field::error`，不可解析时显示根路径 `$` 和行列。错误文字由宿主生成，避免回显字段值或原始解析器错误。确认和测试禁用，仅可换文件或取消。配置、授权与目录均无部分提交。
4. **一次真实试跑。** 「测试」是 Outline 动作，用户先在预览里选择一个模型，填写试跑提示词、该模型的必填参数和宿主遮罩密钥字段（认证为 `none` 时省略）。紧贴按钮展示目标服务、可能收费及取消后的账单风险。用户明确点击后才使用当前草稿授权发一次生成提交，允许时输出数量设为 1。需参考媒体的模型显示按 schema 列出的必需角色，用原生文件选择器逐项选取。只接受模板支持且通过大小、MIME 和角色校验的显式素材，上传前展示选中的文件名与目的 origin。缺项或映射无法携带该引用时禁用测试，并指出具体原因。已完整静态验证的模板可由用户直接确认导入。
5. **试跑状态。** 同步结果经产物验证后用 `MediaFrame` 或现有媒体播放器预览。异步结果在同一对话框显示提交、轮询、下载的 `StageProgress` 及可见的「取消测试」。单次提交后按模板轮询，在宿主时限内取消本地请求和等待，模板当前能力只承诺本地停止。显示远端仍可能完成或计费。检查到失去提交回执或超时且远端状态不明时，显示结果未知与本次已知的远端任务号。用户另行发起试跑前再次看到收费提示。映射错误通过 `error.<code>` 本地化。全程使用临时凭证、内存任务证据及宿主管理的临时产物，未确认前不写模板、授权、系统凭证或正式项目账本。换草稿、取消或关闭时释放这些临时对象。运行中禁止重复点击和提交，退出遵循显式取消流程。只有确认导入才原子发布来源和配置，用户可选择把当前输入的密钥保存在系统凭证库。

### 来源选择与运行中变更

同 ID 存在内置、一个或多个模板摘要或插件贡献时，在详情的「来源」 `SettingRow` 中放 `Select`，单一来源时为只读。候选标签为「内置」「模板 · 摘要前 12 位」或「插件 · 名称与包版本」，完整标识可查。当前来源有「当前使用」标签。选择候选只形成待切换项，明确点击「切换来源」后校验权限、实例、schema 与当前修订；若缺凭证或必填字段，在同一对话框引导完成配置。校验或写入失败，原选择、凭证和注册表快照仍生效。确认另一份模板或插件贡献时，若同 ID 已有活动来源，先登记为候选，详情仍显示原来源。

| 操作 | 新任务 | 在途任务与恢复 |
| --- | --- | --- |
| 切换来源 | 发布新快照，使旧报价失效。开始前重新编译并报价 | 已提交任务保留原来源、连接修订和有效授权。只完成原任务的查询、下载或取消，尚未派发的旧计划停止并要求重新报价。恢复只用原身份的授权证据或已验证产物，兼容接手遵循 [调用与恢复](#调用与恢复) |
| 停用或撤权 | 从可调用列表移除，存在受影响节点时显示原因 | 确认前列出受影响任务数。生效后停止相关插件世代及其网络操作，清理本地等待。保留已发布或已验证产物及任务证据。收到远端取消确认才显示「已取消」，提交可能已发生且无法核实则显示「结果未知」 |
| 卸载插件 | 插件管理页按 Sprint A 卸载。有替代候选时提示显式选择。无候选的 ID 从设置表移除，引用该 ID 的画布节点显示来源不可用 | 与撤权采用相同回收策略。不自动切到候选。通过原授权恢复时仍需同身份且可用的实例，或仅采用已有验证产物 |

普通来源切换允许旧运行用原有有效授权收尾。若用户撤销该授权，立即应用停用规则。涉及停用、撤权、卸载或清除配置时在对应宿主界面的危险区显示影响，已保存结果和历史证据继续可见。

### 配置表单

模板和插件媒体供应商的连接表单统一由 `ProviderDescriptor.rules` 声明。模板顶层 `rules` 映射到该字段，Wasm 从已验证的 catalog 提供。沿用 `MediaModelsPage::open_configure_dialog` 的 `Field` 与原生密钥控件。选用该字段是因为表单绑定具体供应商与来源，一个多贡献插件可分别配置各连接。Sprint A 的 `config.fields` 继续用于包级设置。

字段由 `field`、`type`、可选 `label`、`description`、`required` 和默认值 `value` 描述。支持 `input`、`number`、`boolean`、`select`，分别映射到文本框、带边界的数值输入、开关、固定选项的 `Select`。数值范围为可选 `minimum/maximum`，选项为非空 `options: [{value,label}]`。宿主验证字段类型、唯一性、默认值与选项边界。密钥字段由认证契约决定，规则不可声明宿主保留的密钥或认证字段。已配置的密钥显示「已保存」，输入框为空，保存空输入时保留现值；清除密钥从危险区单独确认。同 ID 切换来源时，配置与凭证按来源及认证作用域选取，禁止把旧密钥自动发送到新 origin。

宿主文案用 `t!`。插件的 `titleKey` 与说明键可从该包字典查找，并按 Sprint A 规则回落。模板提供的标签、说明与模型名按原文以纯文本呈现，缺少标签时显示字段键或模型 ID。保留第三方语言原样，允许省略过长的展示文字并可在详情中查看全文。保存前的校验写在 `Field::error`，CAS 冲突保留草稿并提示重新加载当前配置。

### 模型表与详情

保留供应商 `Select`、类型 `SegmentedControl` 与 `SimpleTable`。来源标签放在供应商单元内，详情显示完整来源和模型 ID，窄窗时筛选和标签换行。行 ID 使用供应商和模型 ID，活动来源变化后只有同 ID 模型仍存在时才保留选中。状态由注册快照和配置结果决定。

| 状态 | 展示与交互 |
| --- | --- |
| 就绪 | Success badge。要求来源可用、schema 有效、必填配置和所需授权就绪。无认证模型可直接就绪 |
| 待配置 | Neutral badge。详情指出缺少的配置或授权，提供配置入口 |
| 缺少 schema／不可调用 | Warning badge。显示原因和被阻断的功能。保留已知模型元数据供诊断，编译及运行入口禁用 |
| 来源已停用 | Neutral badge。显示上次已知活动来源，导向插件设置或来源选择，不发请求 |

详情复用 `refresh_balance` 和 `CostReminderEditor`。支持余额的已就绪供应商可手动刷新，显示更新时间和单位，挂起时禁用重复刷新。失败保留上次有效数值并标记过期，异步结果须匹配来源身份和连接修订。成本提醒继续走现有设置契约，适用于可报价来源。没有可靠价格时显示「价格未知」，保持提醒阈值原值，界面解释本次无法按该阈值比较。

### 语义画布与任务恢复

`workspace/semantic_inspector.rs::SemanticInspector::generation_form` 用选中模型的 schema 生成参数、角色、必填提示与默认值，规则错误跟随字段标出。来源或模型变化使之前的预览和报价失效，保留编辑草稿并标出不兼容参数。通过现有 `canvas/run_bar.rs::RunBar` 预览运行范围、所用来源与价格，在用户确认后统一提交。报价过期或来源修订不同则需重新报价。价格未知时保持明确标记和现有成本确认路径。生成卡显示排队、提交、轮询、下载与写入状态，已知进度用确定进度，未知用不定进度。取消通过任务句柄，收到实际终态前显示「正在取消」。

结果未知在语义节点的生成卡和运行结果使用一致的 Warning 状态。通过 `canvas/nodes/semantic.rs` 的卡片投影显示最后确认阶段、时间和可安全展示的远端任务号，以及「可能已提交；请先检查远端」的说明。当前动作固定如下。

| 动作 | 行为 |
| --- | --- |
| 再次检查远端 | 通过 `AppHandle::resume_semantic_generation` 执行只查状态与结果的恢复。原授权或远端证据不足时禁用并给出原因。查询期间显示进度，失败保留未知状态与证据 |
| 采用已验证文件 | 有与当前任务匹配的经哈希验证暂存文件时才出现。经 `canvas/candidate_strip.rs::CandidateStrip` 预览并选择，以现有语义采用事务写入结果。已失效或有冲突时保留卡片和待处理文件，报告对应原因 |
| 标记为失败 | 放任务详情危险区，用确认对话框说明这是本地标记，远端可能仍在运行或计费。提交后记录本地处置并保留远端证据、日志安全字段和产物，不覆盖其他运行 |

在恢复过程中保留同一任务 ID。 `ResultUnknown` 禁止自动重新提交。用户要另行创建一次新生成时，沿用运行栏的明确确认与费用提示。

### 本地化与界面验收

新增设置文案放 `crates/ui/locales/settings_models.yml`，任务文案放 `canvas_nodes.yml`，稳定错误在 `errors.yml`。以下列出新增核心键。取消、保存、余额刷新、成本提醒、就绪与待配置沿用现有键。其他新可见文案，包括字段标签、测试警示和危险确认，均按同一域补齐两种语言。

| 键 | zh-CN | en |
| --- | --- | --- |
| `models.media.add_provider` | 添加供应商 | Add provider |
| `models.media.import_template` | 导入模板文件 | Import template file |
| `models.media.use_plugin_provider` | 使用插件供应商 | Use a plugin provider |
| `models.media.open_plugin_settings` | 打开插件设置 | Open plugin settings |
| `models.media.template_preview` | 模板预览 | Template preview |
| `models.media.template_service_origin` | 服务来源 | Service origin |
| `models.media.template_asset_origins` | 产物来源 | Asset origins |
| `models.media.template_authentication` | 认证方式 | Authentication |
| `models.media.template_operations` | 支持的操作 | Supported operations |
| `models.media.template_field_error` | {path}：{message}（{code}） | {path}: {message} ({code}) |
| `models.media.template_test` | 测试 | Test |
| `models.media.template_test_prompt` | 测试提示词 | Test prompt |
| `models.media.template_test_cost` | 测试会向 {origin} 发送一次生成请求，可能产生费用。 | The test sends one generation request to {origin} and may incur a charge. |
| `models.media.template_test_reference` | 选择{role}参考媒体 | Choose reference media for {role} |
| `models.media.template_test_cancel` | 取消测试 | Cancel test |
| `models.media.template_test_remote_pending` | 已停止本地等待，远端任务可能继续运行并计费。 | Local waiting has stopped. The remote task may still run and incur a charge. |
| `models.media.template_confirm_import` | 确认导入 | Confirm import |
| `models.media.source` | 来源 | Source |
| `models.media.source_builtin` | 内置 | Built-in |
| `models.media.source_template` | 模板 · {digest} | Template · {digest} |
| `models.media.source_plugin` | 插件 · {name} {version} | Plugin · {name} {version} |
| `models.media.source_active` | 当前使用 | Active |
| `models.media.switch_source` | 切换来源 | Switch source |
| `models.media.source_disabled` | 来源已停用 | Source disabled |
| `models.media.source_active_tasks` | 此来源有 {count} 个进行中的任务。 | This source has {count} active tasks. |
| `models.media.schema_unavailable` | 缺少 schema，无法调用 | Schema unavailable |
| `models.media.not_callable` | 不可调用 | Unavailable |
| `models.media.price_unknown` | 价格未知 | Price unknown |
| `models.media.balance_stale` | 余额为上次成功查询的数值 | Showing the last confirmed balance |
| `models.media.clear_credential` | 清除密钥 | Clear credential |
| `node.run.check_remote` | 再次检查远端 | Check remote again |
| `node.run.use_verified_file` | 采用已验证文件 | Use verified file |
| `node.run.mark_failed` | 标记为失败 | Mark as failed |
| `node.run.mark_failed_scope` | 仅更新本地状态，远端任务可能仍在运行并计费。 | This updates the local status. The remote task may still run and incur a charge. |

用现有 `ui_snapshot` 捕获 `settings-media-models`、`settings-plugins`、`semantic-inspector` 和 `semantic-generation`，复用 `settings-media-configure`、`settings-media-cost-reminder` overlay。为需要的新场景在现有快照入口增添 `settings-media-add-provider`、`settings-media-template-preview`、`settings-media-template-error`、`settings-media-template-testing`、`settings-media-switch-source` 和 `semantic-generation-result-unknown` 捕获项。预览场景含一次已完成的离线试跑结果。切换场景含同 ID 三类候选，恢复卡包含可采用暂存产物。每项覆盖 Light/Dark × `zh-CN/en` × {1280×800、960×700} 的八种组合。快照使用现有假供应商和隔离项目，核对长标签、窄窗焦点、空态、状态颜色、错误路径及关闭后焦点回退。真实试跑由用户在明确授权后从导入对话框发起。 [快照命令与路由](../../../crates/ui/README.md)

## 实施与验收

| 里程碑 | 文件与接线 | 验收 |
| --- | --- | --- |
| B1 · 模板与来源 | `crates/providers/src/{template,contracts}.rs` 解析内联 schema、校验连接字段并移除 `TemplateAdapter::parameter_schema` 的宽松回落。 `crates/app/src/{provider_settings,adapters/media_provider_plugin}.rs` 接入来源快照、导入预检、单次试跑和导入确认 | `cargo test -p providers --test template_adapter --test semantic_requests`。覆盖同步和异步、价格与余额、缺失或非法 schema、未知模型和参数、URL 与认证字段冲突、仅改变 schema 时模板摘要变化。验证缺失 schema 不发请求，试跑取消或关闭后没有持久化模板和密钥。用受控响应验收 |
| B2 · Wasm 与实例绑定 | 复用 A WIT、`PluginHandle` 和 `HostServices`。 `crates/app/src/adapters/media_provider_plugin.rs` 转换 catalog 与请求并校验连接字段。 `credentials.rs`、`provider_settings.rs` 路由凭证与切换 | `cargo test -p providers --test plugin_port` 与 `cargo test -p app --test provider_settings`。离线组件夹具验证两个 provider ID 的配置、密钥隔离与来源切换失败的回退。仅使用可控 HTTP 响应 |
| B3 · 语义生成与恢复 | `crates/app/src/{semantic_run,media_generation,platform_entry,contracts}.rs` 接共享快照、报价、取消、恢复和本地处置。 `crates/ui/src/workspace/semantic_inspector.rs`、`canvas/run_bar.rs`、`canvas/nodes/semantic.rs` 和 `canvas/candidate_strip.rs` 接配置来源及生成、恢复交互。保留 `AppPorts::with_semantic_media_provider` 注入用途 | `cargo test -p app --test semantic_generation_compile --test semantic_generation --test semantic_generation_ledger`、`cargo test -p providers --test media_recovery --test media_download`、`cargo test -p ui --test semantic_generation_ui`。验证空 remote ID、旧任务显式恢复映射、提交未获回执、切换后旧任务收尾、停用和卸载中断、采用已验证产物及结果未知时没有重复提交 |
| B4 · 媒体设置与旧入口移除 | `crates/ui/src/settings/models.rs::MediaModelsPage` 增加添加、预览试跑、配置和切换流程。补齐 `crates/ui/locales/{settings_models,canvas_nodes,errors}.yml` 与现有快照入口。清理 `legacy_providers.rs`、`adapters.rs`、`provider_settings.rs`、`contracts.rs` 的对应端口并同步更新模块规范 | `cargo test -p app --test provider_settings` 与 `cargo test -p ui --test style_hygiene --test i18n`。在隔离目录使用无来源配置和保留的 TS 文件验证 UI 无旧入口、注册表不消费该配置、设置往返保留原字段。按 [界面验收](#本地化与界面验收) 抓取快照并确认取消、焦点与费用提示 |

验收夹具使用临时项目、包内示例 schema、假凭证仓及受控协议回放。Colab 等实际第三方运行环境由其适配器仓库独立验证协议、账户授权及中断语义。验收不消耗真实供应商额度。
