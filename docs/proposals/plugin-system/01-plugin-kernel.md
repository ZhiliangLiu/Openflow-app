# Sprint A · 插件内核

本阶段交付本地安装、运行、授权、设置页、节点动作与节点状态，并冻结媒体供应商 ABI。业务适配器在 `app`，`plugins` 只依赖 `types`、`logging` 和基础库。当前 `crates/plugins/src/{plugins,contracts}.rs` 是空壳，`crates/app/Cargo.toml` 还未依赖 `plugins`。实现 A 时同步对齐 [模块插件 world 契约](../../migration/modules/plugins.md#plugin-worlds)。按 [已决定的范围](README.md#已决定)，后续通过新增 world 支持自定义节点类型、文档扩展、第三方 Agent 工具和后台服务。内置节点、工具和文件关联继续由原入口提供。

## 包、权限与存储

- `.ofplugin` 是 ZIP，根节点只有一个 `plugin.toml` 和一个原始 Component Model `plugin.wasm`，可含 `i18n/<locale>.json` 和 `assets/`。压缩包、每条目和累计展开各限 20 MiB、2000 个条目，只接受 Stored/Deflate。校验目录与本地头一致、区间无重叠、长度与 CRC 一致。拒绝 ZIP64、多卷、加密、符号链接和特殊文件、绝对路径、盘符、反斜杠、空段、点段、保留设备名、大小写或规范化后碰撞、文件与目录前缀冲突。实际读取时再次逐条与累计限流。资源按规范路径从已验证的包中读取，整包始终作为原始字节保存。
- `schema_version = 1`，`id` 为长度 3–96 的小写 ASCII 分段标识，至少两段，以点连接，每段以字母开头，允许字母、数字及段内短横线。`version` 为 SemVer，升级严格比较优先级，构建元数据单独变化不算升级。`world` 取 WIT 中的 world 名称，`wit_version` 为 SDK 编译时的接口版本，`name` 为包展示名。`[permissions]` 声明 `network_origins`、`node_read`、`node_status`、`node_output` 及 `browser_control_origins`、`browser_external_origins`、`browser_signin_origins`、`browser_attach`、`browser_capture`。权限默认空。HTTPS 源按规范化后的 scheme/IDNA host/port 精确匹配，V1 仅接受公开 DNS 名和默认端口。布尔权限默认 false。
- `[contributions]` 声明 `settings_page`，`[[contributions.node_actions]]` 含唯一 `id`、`label_key`、`node_types`（image、video、audio），`[[contributions.media_providers]]` 含唯一 `id`。`[config.fields.<key>]` 以 `type`（string、boolean、integer）、可选 `default` 与 `required` 声明本地普通配置，字符串限 4 KiB、配置对象限 64 KiB。未知 key 与类型不符的写入拒绝。能力由 world 与贡献声明推导，环境缺失报告 `plugins.capability_unavailable`。设置可用性与当前项目/节点操作可用性分别计算。校验导入与导出实例类型、声明的 world 与接口版本，拒绝未知导入、未知权限和不匹配的贡献。所有 host call 按实时有效的声明、用户批准与调用目的取交集，拒绝 `plugins.permission_denied`。访问节点菜单、编译内容、导入输出及浏览器的授权明示数据会去向哪里。选择动作授予本次指定节点访问。
- 用户手动选择本地包，安装确认绑定已验证字节的 SHA-256、ID、版本和规范权限清单。文件选择后只读一次。`AppHandle` 签发单次、限时的待安装确认票据，提交消费同一份快照。对已安装的同一 ID，任何摘要变化都要重新确认，包括权限清单相同的更新。包签名在引入远程分发后再设计。安装、启用、撤权、升级和卸载按插件 ID 串行操作，使用 revision CAS 核对磁盘状态。成功持久化后发布新 generation。升级先做候选 ABI 校验，停用旧 generation，候选激活成功才提交新活动指针。失败恢复旧版本的授权、配置指针和运行状态，旧世代的调用与租约失效。激活只允许读配置和描述贡献，期间不允许外部副作用。崩溃后以原子目录索引指向的版本为准。

| 数据 | 持久化所有者和位置 |
| --- | --- |
| 已安装包 | `app` 用数据目录的 `Workspace` 写入 `plugins/packages/<id>/<digest>.ofplugin`，独占创建。编译缓存按摘要与引擎版本留内存，禁止反序列化包内原生代码 |
| 安装索引与授权 | `plugins/registry.json`，含 schema、活动摘要、版本、启用标志、已批准的规范权限和安装时间。限制为当前用户访问，原子覆盖 |
| 插件普通配置 | `plugins/config/<id>/<digest>.json`，启用时只读 host 校验通过的配置，按包提供的数据字段声明校验并通过 `expected-revision` 写入。更新时旧配置按同名兼容字段生成候选配置，失败可回读旧版本 |
| 插件凭证 | `app::SystemCredentialStore` 持有，账户键含插件 ID、批准的用途和实例。设置只存宿主创建的引用，使用原生密钥输入，guest 配置和 UI 树永远不返回密钥。A 无任意密钥导入，B 由宿主代发认证请求。更新失败保留旧引用，密钥变更先暂存新键再切换引用 |
| 项目数据与短期资源 | 业务数据仍由语义项目与 `workspace` 持有。浏览器 profile、下载和上传临时目录见 [Sprint C](03-google-flow-bridge.md#进程与目录) |

以下 manifest 只启用设置页。插件仍实现该 world 的全部导出，未声明的节点动作由宿主拒绝派发。

```toml
schema_version = 1
id = "example.preferences"
name = "Example Preferences"
version = "1.0.0"
world = "interactive-plugin"
wit_version = "1.0.0"

[contributions]
settings_page = true

[config.fields.compact]
type = "boolean"
default = false
```

停用或撤权先封闭入口、吊销调用授权和句柄，再清理 UI、队列和外部资源。卸载移除注册和授权，保留普通配置、浏览器 profile、已发布项目素材及凭证，另用明确确认执行可选的本地删除。保留配置只在用户重新安装并确认复用后绑定，旧权限必须重新批准。未引用候选包和应用自建临时文件由 `workspace` 的已知所有者目录回收。所有文件写入遵循 [工作区原子写入与删除契约](../../migration/modules/workspace.md#atomic-writes)。

旧版 `nodes/*.umd.js`、`tools/*.tool.js`、`ext/*.ext.js` 与 `ext/ext-*.umd.js` 从明确的数据根以名称、类型、启用映射和安装时间只读盘点，读取 `.disabled` 标记，源保持原样。具体目录从 `master:apps/server/src/utils/plugins/{nodes,tools,ext}.ts` 核对，跳过链接、目录和不可读项，展示 `plugins.legacy_unsupported` 与迁移入口。按项目实际可打开格式保留未知节点及属性，历史 JS 类型从可执行菜单隐藏。`nodeConfigs`、`toolConfigs`、`extConfigs`、`pluginInstalledAt`、`disabledSkills`、`settings.general.nodeMenu` 和未知字段按原位置保留。沿用 `master:apps/server/src/lib/nodeMenu.ts` 的菜单规范化语义，包括超过三层时提升后代并保留隐藏状态。Skill 的 Markdown、ZIP、TAR、TAR.GZ 安装沿用 [技能安全规则](../../migration/modules/plugins.md#data-format)，Team 保留 `team.json`、成员 Markdown 和知识库，用 [Agent 的 Skill/Team 内容目录](../../migration/modules/agent.md#teams-and-subagents) 消费。Team 引用的旧 JS 工具显示不可用。仓库内置同名内容更新只触及宿主持有的内置副本。

## WIT 1.0.0

将以下完整定义保存为 `crates/plugins/wit/plugin.wit`。WIT 的 world 列出的导出为必需项，manifest 只决定各 world 内贡献的可见性和授权。一个包声明一个 world。设置、节点动作、媒体供应商与浏览器通过具体组合 world 共用接口。宿主按 world 生成绑定，使用链接前类型校验。支持同一个主版本下独立新增接口或组合 world。现有接口的签名、枚举和 record 字段视为冻结。破坏性版本发布时并行支持现行和前一主版本，以不同版本的绑定运行。A 实现 `interactive-plugin` 和 `media-provider-plugin` 的运行时及 ABI 夹具，B 接业务适配器。`browser-plugin` 是 C 的通用接口方案，C 通过门禁前没有可激活的宿主实现。若 C 调整边界，发布单独的新接口与 world，A/B 的 world 无变更。

```wit
package openflow:plugin@1.0.0;

interface types {
  record failure {
    code: string,
    detail-key: option<string>,
  }

  record config {
    revision: string,
    json: string,
  }

  record node-lease {
    token: string,
  }

  record media-handle {
    token: string,
  }

  record tab-lease {
    token: string,
  }

  record capture-lease {
    token: string,
  }

  record download-handle {
    token: string,
  }

  enum media-type {
    image,
    video,
    audio,
  }

  record reference {
    role: string,
    media: media-handle,
    media-type: media-type,
  }

  record action-input {
    node: node-lease,
    media-type: media-type,
  }

  record node-input {
    prompt: string,
    references: list<reference>,
  }

  record download-ready {
    capture: capture-lease,
    download: download-handle,
    media-type: media-type,
    size-bytes: u64,
  }

  variant host-event {
    node-cancelled(node-lease),
    download-completed(download-ready),
    browser-closed,
  }
}

interface host-core {
  use types.{config, failure};
  get-config: func() -> result<config, failure>;
  set-config: func(expected-revision: string, json: string) -> result<config, failure>;
}

interface host-node {
  use types.{failure, node-input, node-lease};
  read-input: func(node: node-lease) -> result<node-input, failure>;
  set-status: func(node: node-lease, label-key: string, cancellable: bool) -> result<_, failure>;
  clear-status: func(node: node-lease) -> result<_, failure>;
}

interface host-http {
  use types.{failure, media-handle};

  enum method {
    get,
    post,
    put,
    patch,
    delete,
  }

  record header {
    name: string,
    value: string,
  }

  variant part-data {
    text(string),
    media(media-handle),
  }

  record part {
    name: string,
    data: part-data,
  }

  variant body {
    empty,
    bytes(list<u8>),
    multipart(list<part>),
  }

  record request {
    method: method,
    url: string,
    headers: list<header>,
    body: body,
    use-bound-auth: bool,
  }

  record response {
    status: u16,
    headers: list<header>,
    body: list<u8>,
  }

  send: func(value: request) -> result<response, failure>;
}

interface host-browser {
  use types.{capture-lease, download-handle, failure, media-handle, node-lease, tab-lease};

  enum page-state {
    ready,
    sign-in,
    unavailable,
  }

  open-tab: func(url: string) -> result<tab-lease, failure>;
  query-state: func(tab: tab-lease) -> result<page-state, failure>;
  element-present: func(tab: tab-lease, selector: string) -> result<bool, failure>;
  fill-text: func(tab: tab-lease, selector: string, value: string) -> result<_, failure>;
  attach-files: func(tab: tab-lease, selector: string, files: list<media-handle>) -> result<_, failure>;
  arm-capture: func(tab: tab-lease, node: node-lease) -> result<capture-lease, failure>;
  disarm-capture: func(capture: capture-lease) -> result<_, failure>;
  adopt-download: func(capture: capture-lease, download: download-handle) -> result<_, failure>;
}

interface guest-lifecycle {
  use types.{failure, host-event};
  activate: func() -> result<_, failure>;
  deactivate: func();
  on-host-event: func(event: host-event) -> result<_, failure>;
}

interface guest-ui {
  use types.{failure};
  render-settings: func() -> result<string, failure>;
  on-settings-event: func(event-json: string) -> result<string, failure>;
}

interface guest-node-actions {
  use types.{action-input, failure};
  invoke: func(action-id: string, input: action-input) -> result<_, failure>;
}

interface guest-media-provider {
  use types.{failure, media-type, reference};

  record binding {
    provider-id: string,
    settings-json: string,
  }

  record legacy-mapping {
    format-id: string,
    remote-id-key: option<string>,
    model-key: option<string>,
    media-type-key: string,
  }

  record catalog {
    descriptor-json: string,
    model-schemas-json: string,
    legacy-mappings: list<legacy-mapping>,
  }

  record generate-request {
    model-id: string,
    media-type: media-type,
    prompt: string,
    negative-prompt: option<string>,
    mode: string,
    parameters-json: string,
    references: list<reference>,
    reference-order: list<u32>,
  }

  record task-data {
    remote-id: option<string>,
    extra-json: string,
  }

  record remote-artifact {
    url: string,
    expires-at-unix-ms: option<u64>,
  }

  record inline-artifact {
    media-type: media-type,
    bytes: list<u8>,
  }

  variant artifact {
    remote(remote-artifact),
    inline(inline-artifact),
  }

  variant submission {
    pending(task-data),
    completed(list<artifact>),
  }

  variant poll {
    waiting(option<f32>),
    completed(list<artifact>),
    failed,
    cancelled,
  }

  enum cancel-outcome {
    cancelled,
    already-finished,
    unsupported,
    unconfirmed,
  }

  record price-request {
    model-id: string,
    media-type: option<media-type>,
    parameters-json: string,
    reference-metadata-json: string,
  }

  bind: func(value: binding) -> result<catalog, failure>;
  generate: func(request: generate-request) -> result<submission, failure>;
  resume: func(task: task-data) -> result<poll, failure>;
  cancel: func(task: task-data) -> result<cancel-outcome, failure>;
  price: func(request: price-request) -> result<option<string>, failure>;
  balance: func() -> result<option<string>, failure>;
}

world interactive-plugin {
  import host-core;
  import host-node;
  import host-http;
  export guest-lifecycle;
  export guest-ui;
  export guest-node-actions;
}

world media-provider-plugin {
  import host-core;
  import host-http;
  export guest-lifecycle;
  export guest-media-provider;
}

world browser-plugin {
  include interactive-plugin;
  import host-browser;
}
```

Rust 端 `bindgen!({ path: "wit", world: "interactive-plugin", imports: { default: async | trappable }, exports: { default: async } })` 为同步 WIT 函数生成异步 Rust 宿主调用和导出调用。guest 不使用 Component Model 的 `async func`、stream 或 future。固定 `wasmtime = "=48.0.11"`（LTS 48，MSRV 1.95，Apache-2.0 WITH LLVM-exception，关闭默认 feature，开启 `component-model`、`async`、`cranelift`、`runtime`、`std`），`wit-bindgen = "=0.57.1"`（与仓库现有锁版本一致）。SDK 使用 `wasm32-unknown-unknown` 的 Rust `cdylib`，`wit_bindgen::generate!` 和 `export!`，再用 `wasm-tools 1.248.0 component new` 包装。组件签名检查拒绝所有 WASI 导入。guest 依赖不应期望文件、时钟、随机数、线程或 socket。以 `wasm-tools component wit` 检查实际导入导出，包括工具链自己引入的导入。宿主不编译 WAT 文本形式的第三方包。 [Wasmtime 发布政策](https://docs.wasmtime.dev/stability-release.html) [固定版本绑定宏](https://docs.rs/wasmtime/48.0.11/wasmtime/component/macro.bindgen.html) [wit-bindgen 0.57.1](https://docs.rs/wit-bindgen/0.57.1/wit_bindgen/)。

## 生命周期与能力

1. `PluginHost` 持有共享 Engine 和有界编译队列。每个激活世代的 actor 独占 Store，供应商每个配置实例单独实例化。应用索引以短锁复制句柄或快照后立即释放。队列工作进入 Store 前再次校验 generation 和 deadline。guest 导出触发的 import 不回入同一 actor，异步事件完成后另行入队。跨插件共享缓存组件和不可变 catalog，隔离 Store、租约和授予信息。
2. `Pending → Active → Draining → Disabled/Faulted`。scope 在同一短锁内检查 phase 并登记同步撤销和异步清理句柄，避免撤销后登记。停用先关闭 admission、移除贡献、失效 generation 和句柄，取消在途/排队工作，再按逆序提取并释放锁后清理。独立监管任务确认子进程、流和下载关闭。正常停用可在独立短预算下调用 `deactivate`，只允许纯 guest 清理。故障或中断时丢弃 Store，清理不依赖 guest 回调。可按需启动新 Store，故障反复发生时保留 Faulted 直至明确重启。不得自动重放调用。副作用穿过原子发布边界后，等待应用核对提交结果并报告，晚到结果不得重新挂载已退役的 UI。
3. deadline 在入队前以单调时钟计算。首发默认操作 10 s、激活 5 s、停用 500 ms，媒体按 [Sprint B](02-custom-media-provider.md#调用与恢复) 限制。每世代队列 32，应用在途 8、编译 1，运行中最多 16 个 Store，空闲供应商实例可驱逐。初始每 Store 64 MiB 合计线性内存、1 MiB Wasm 栈、每调用 1000 万 fuel。计量工具选择实际交付基线，宿主侧另限队列、编译、资源表和复制数据的容量。单靠 `StoreLimitsBuilder::memory_size` 只限每块内存。实现 `Store::limiter` 的 `ResourceLimiter`，限制内存和表的数目、单体及累计量，分配失败须区分上限与其他错误。并发编译隔离于请求线程池，取消停止排队或丢弃结果。进程内编译无法承诺强制抢占，记录编译耗时并对畸形或高复杂度包作预算预检。
4. 开启 `Config::epoch_interruption(true)`、`consume_fuel(true)`，启动独立 20 ms epoch tick，`Store::set_fuel` 设预算，`fuel_async_yield_interval` 做协作切片。`set_epoch_deadline(1)` 配合 `epoch_deadline_callback`，按 Store 的绝对时间和取消令牌决定增加 epoch 或返回错误。tick 提供粗粒度抢占，异步 import 同时监听共享 deadline 和 cancel，且子操作只取剩余预算。`Config::async_support` 在锁定版本是弃用的空操作。`Store` 被取消、中断或 trap 后销毁。不把写入已经发生归类成可安全重试。 [Wasmtime 48.0.11 Config](https://docs.rs/wasmtime/48.0.11/wasmtime/struct.Config.html) [Store](https://docs.rs/wasmtime/48.0.11/wasmtime/struct.Store.html) [ResourceLimiter](https://docs.rs/wasmtime/48.0.11/wasmtime/trait.ResourceLimiter.html)。
5. WIT 的 token 是由宿主随机生成、可被 guest 复制的能力引用，授权全在宿主。虽然 Component Model 支持 `resource`、`borrow<T>` 和 `own<T>`，Wasmtime 的 `Resource<T>`、`ResourceTable` 负责组件资源的生命周期，仍需额外验证项目、世代和授权。这里采用可撤销 token，以便宿主事件跨调用寻址。表项绑定插件摘要/世代、实例、项目 epoch、符号或 tab/frame、动作/捕获 ID、用途和过期时间。过期、撤权、场景切换或作用域结束释放。项目路径和原始 CDP provenance 永远停留在宿主。下载提交使用 claim → commit → consume，重复 token 返回同一已提交结果或可诊断错误。 [Wasmtime 组件 Resource](https://docs.rs/wasmtime/48.0.11/wasmtime/component/struct.Resource.html)。
6. `host-http` 从宿主当前 grant 与 provider 绑定取目标权限，复用 `connectors::WebClient::request`，以 `RequestContext` 传实际 deadline/cancel。增加只用于插件的严格策略，包括禁止 `WebClient::request` 当前的手动重定向循环、使用不读取代理环境的直连 transport，校验目标规范 origin、DNS 全部候选及实际连接地址，拒绝回环、私网、链路本地和其它非公网地址，禁止系统代理绕过校验。对请求头用白名单，凭证由宿主注入，与浏览器 profile 无交集。响应最多 2 MiB、只返回约定响应头，multipart 的 media 必须绑定本次调用和指定 origin，应用按已验证来源流式上传。使用 `AppHandle::plugin_http_request` 的策略接缝前，须将其固定超时、新取消令牌和调用者自传的许可列表改成宿主构造的上下文。
7. 错误包括 `plugins.invalid_package`、`plugins.incompatible_version`、`plugins.not_newer`、`plugins.permission_denied`、`plugins.capability_unavailable`、`plugins.resource_limit`、`plugins.trap`、`plugins.timeout`、`plugins.cancelled`、`plugins.legacy_unsupported`、`plugins.invalid_ui`、`plugins.stale_handle`、`plugins.config_conflict`。guest 返回的 `failure` 经 allowlist 映射。`detail-key` 只选包字典已有项。记录插件 ID、版本、调用类型、耗时、fuel、稳定错误码。引擎背迹、原始异常、参数、URL、路径、脚本/页面内容和凭证均不进入任何等级日志。

## 声明式界面与画布

`guest-ui` 两个导出返回完整 JSON 树，`on-settings-event` 输入 `{revision,id,kind,value}`，revision 由宿主分配并校验。树节点字段为 `id`、`type`、`labelKey`、`a11yKey`，其余字段下表列举。ID 在槽内稳定且唯一。解析前限 256 KiB，深度 16、节点 512、单文本 4 KiB，拒绝未知键、组件、事件类型和无效绑定。失效 revision 直接丢弃，使用已验证的新快照。交互一项在途，快照未更新前保留最后有效树或显示错误。

| `type` | 附加字段与事件 |
| --- | --- |
| `column`、`row` | `children`、`spacing`（tight、normal、loose）、`alignment`（start、center、end） |
| `heading`、`text`、`divider` | 标题与正文使用对应文字角色。分割线无文字 |
| `badge`、`callout` | `tone`（neutral、success、warning、danger） |
| `button` | `variant`（primary、secondary、danger）、`disabled`。click 的 value 为 null |
| `switch`、`textInput` | `value` 分别为布尔和字符串，`disabled`。commit 送对应类型，文本确认提交时发送 |
| `progress` | `value` 为 null 或 0–1 有限数 |

所有可见插件文字从包内 `i18n/<locale>.json` 查键，纯文本，无富文本解释，使用 `zh-CN`、`en` 文件名，按运行时 locale → 基语言 → en 查找。安装时校验静态贡献使用的 en 键。运行时缺失的必填键拒绝新快照。名称和包元数据原样显示。宿主 chrome、确认、错误和图标说明使用本机 `rust-i18n`，错误为 `error.<code>`。

状态只能从本次允许的动作设置。UI 取消时先撤销宿主侧能力，再异步通知 guest。设置树的 `labelKey` 与 `a11yKey` 指向插件字典，交互节点要求两者。布局容器和分割线可省略标签。状态返回与 UI 事件体都不接受宿主路径、URL、HTML 或任意主题值。

`settings.plugin_page` 使用设置页现有滚动容器和设计组件。`canvas.node_menu` 只显示当前语义节点类型与授权可用的菜单项。`canvas.node_status` 只读展示 `(project epoch, canvas, symbol, plugin generation, lease)` 的瞬时状态，由宿主取消后尽力发送定向事件。状态与 `NodeRunState`、持久化输出和 DAG 调度独立。节点移除、项目关闭和替换世代清理瞬时投影。GPUI 事件处理调用 `AppHandle`，渲染只消费缓存快照，按 `AppEvent` 失步重新取数。现有 `crates/ui/src/plugin_ui.rs::validate_and_render_ui_tree` 只验证通用 JSON 深度后返回空元素，应替换为对 `app` 重导出的强类型树进行纯渲染。设置页的插件导航遵循 `settings-plugins`，首页 `plugins` 承载列表及安装管理，配置从插件条目打开。沿用设置导航的 FFmpeg 与本地模型入口。使用 GPUI Kit 和 `AppTheme`，E0 设置层级、稳定 ElementId、焦点回退、键盘、单滚动所有者和主题语义色，详见 [界面规则](../../../crates/ui/AGENTS.md)、[组件](../../design/COMPONENTS.md) 与 [屏幕规范](../../design/SCREENS.md)。安装用原生 `Dialogs` 加明确权限确认，卸载和可选的永久删除分别确认。

## 实施与验收

| 步骤 | 文件与接线 | 验收 |
| --- | --- | --- |
| A1 · 包与 ABI | `Cargo.toml`、`crates/plugins/Cargo.toml`、`src/plugins.rs`、`src/contracts.rs`。新增同 crate 的 `package.rs`、`manifest.rs`、`wit/plugin.wit`。定义 `VerifiedPackage`、`PermissionGrants`、`PluginError`。公开 `PluginHost::inspect` 只读取校验结果。复用 `crates/connectors/Cargo.toml` 与 `crates/workspace/Cargo.toml` 当前的 ZIP 版本与最小 feature，复用已有 SemVer 与摘要依赖，锁文件只更新相关解析项 | 检查两种 A world 的最小组件、未知导入拒绝、实际导入导出与摘要一致。用合法包与越界、链接、ZIP64、重名、展开超限样本手动走安装 |
| A2 · 运行与实例 | `crates/plugins/src/{runtime,scope,ui_schema}.rs`。实现 `PluginHost::load/unload`、`PluginHandle`、`PluginScope`、`HostServices` 及 typed world 调用。验证假宿主下 provider bind 与轮询响应的 ABI | 组件夹具覆盖无限循环、内存增长、排队取消、挂起 import、trap、关闭期间登记、运行中撤权与两插件互不影响。运行现有 `cargo check -p plugins` |
| A3 · 装配与语义作用域 | `crates/app/Cargo.toml` 添加 workspace 插件依赖，`crates/app/src/{app,runtime,startup,contracts}.rs` 在 `Shared` 持协调器。遵循 app 的启动顺序，取得数据目录租约、读全局设置并恢复上次项目后，在业务端口装配时加载与发布启用插件，退出按逆序关闭。新增 `plugins_runtime.rs` 和 `adapters/plugin_host.rs`。暴露 inspect/install/list/set-enabled/revoke/uninstall、settings 查询/事件、节点动作/状态查询/取消。`AppEvent` 按插件世代及项目作用域通知。定义由 `app` 实现的 `PluginStorage` 端口，并通过 `semantic_run.rs::SemanticRunScope` 和 `semantic_canvas.rs::open_semantic_canvas` 验证当前符号与动作的可见性。C 接实际外部交付 | `cargo check -p app`。`cargo test -p workspace --test settings --test operations`。用临时数据目录验证同意后的包替换、升级失败、未知设置字段往返、只读旧版盘点、项目切换和安装授权 |
| A4 · 原生 UI | `crates/ui/src/plugin_ui.rs`、`home/plugins.rs::PluginsView`、`settings/shell_and_general.rs::render_plugins` 和 `canvas/nodes/semantic.rs::SemanticCanvasPanel::open_node_menu`（由 `handle_event` 的 `GraphEvent::ContextMenu` 节点分支触发），在现有节点菜单中追加 `app` 提供的插件动作 | `cargo test -p ui --test style_hygiene --test i18n --test semantic_canvas`。使用现有 `ui_snapshot`，验收插件设置、权限弹窗和节点菜单的深浅主题、中英文、1280 与 960×700，检查焦点与取消 |
| A5 · 插件编写指南 | A1 至 A4 落地后，从宿主实际使用的 WIT、manifest 与包校验实现核对契约，在 `docs/plugins/authoring.md` 交付面向外部作者与 LLM 的自包含英文 Markdown。指南包含项目脚手架、`plugin.toml` 全部字段及约束、完整 WIT 与各 world 的必需导出和可用状态、权限、错误码、声明式 UI 组件表、`i18n/` 文件、常见拒收原因，以及构建、校验、打包、安装与运行命令。列出实际 Wasm 目标的 `cargo build`、`wasm-tools component new`、`wasm-tools validate` 和用 `zip` 生成 `.ofplugin` 的步骤。设置页、节点动作、媒体供应商三个可运行示例各自独立放在 `examples/plugins/{settingsPage,nodeAction,mediaProvider}/`，指南内附可复制的完整文件内容 | 给首次接触项目的 LLM agent 仅提供指南，在空目录按文档从零构建并打包插件，由实际宿主安装并运行。设置页和节点动作通过原生入口验证，媒体供应商通过 A 阶段的 ABI 验收入口调用，业务接入见 Sprint B。修正文档中发现的每一处遗漏并重新从零验证 |

验收夹具使用离线包、最小 WIT 组件、恢复出厂的临时用户目录、脱敏 legacy 设置和隔离项目。覆盖配置冲突、跨项目 token 重放、超时之后副作用状态及日志中无敏感字段。夹具供软测和手动验收，开发改动执行仓库已有检查入口。SDK 检查命令为 `cargo build --locked --target wasm32-unknown-unknown`、`wasm-tools component new <core.wasm> -o <plugin.wasm>`、`wasm-tools validate <plugin.wasm>`。宿主检查为 `cargo fmt --check`、`cargo clippy --workspace --all-targets --all-features -- --deny warnings` 和 `cargo metadata --locked --no-deps --format-version 1`。
