# 插件系统架构审查

## 目的与范围

审查覆盖《Openflow 插件系统与 Google Flow Bridge 完整需求与架构设计文档》（下称《需求架构》）和《Openflow 插件系统与 Google Flow Bridge 代码级详细设计文档》（下称《详细设计》）。范围包括包和授权、Component Model ABI、生命周期、跨 crate 装配、语义画布、媒体供应商与真实浏览器边界。代码基线为当前 `rust` 分支。

## 总体判断

Wasm 组件、显式能力和声明式 GPUI 是合理的首发方案。把插件运行、业务接线和界面投影分层也符合仓库依赖方向。两份草案的问题集中在授权与执行边界、交付顺序，以及当前语义项目中的实际接口。插件内核需先交付稳定的供应商 ABI 和可撤销生命周期。浏览器桥接的可交付范围由其独立门禁决定。

## 具体问题

### 严重

1. **CDP 白名单只覆盖了导航的一部分。** 《需求架构》§2.2 H1、§4.2 和《详细设计》Step 2.2 允许从可控域跳转到通用认证域，并用当前页面 URL 作为脚本闸门。 `crates/connectors/src/browser.rs::enable_document_policy` 实际只拦截 Document，`allowed_document_url` 检查 HTTP(S) 与 URL 凭证，不是按租约约束的网络出口策略。重定向、登录弹窗、跨域 frame、页面子资源和 CDP 命令之间存在独立边界。只检查 URL 无法保证凭证、内网与文件隔离。分设可控、网络与登录 origin，关联 frame/document epoch，以隔离 egress 为部署门槛。 [Sprint C · 权限与页面操作](03-google-flow-bridge.md#权限与页面操作)。
2. **现有浏览器的安全契约与草案目标冲突。** 《需求架构》§4 和《详细设计》Step 2.1–2.5 修改持久 profile、下载、通用脚本和选文件。 [连接器规范](../../migration/modules/connectors.md#browser-and-live-view) 的 BrowserClient 明确限制这些能力，`crates/connectors/src/browser.rs::launch`、`create_context` 采用临时 profile/上下文与禁止下载配置，深度检查临时根的装配还须看 `crates/app/src/adapters/browser_view.rs`。C 独立实现受管连接器并同步修订模块规范边界。 `chromiumoxide 0.9.1` 连接默认无 CDP 消息上限，程序内响应裁剪无法阻止解析内存耗尽。 [Sprint C · 进程与目录](03-google-flow-bridge.md#进程与目录) [CDP 接口与下载归属](03-google-flow-bridge.md#cdp-接口与下载归属)。
3. **捕获只看完成时的当前节点会写错素材。** 《需求架构》§2.2 C1–C4、§7.1 和《详细设计》Step 2.4、3.3 没有关联发起下载的 frame、GUID 与节点，也过早消费下载句柄。 `chromiumoxide_cdp 0.9.1` 的 `browser::EventDownloadProgress` 只提供 GUID、状态等字段，`file_path` 可为空且可指向尚未可读的文件。晚到事件、目标切换、重启、同源后台下载和恶意建议名称都会影响归属。以 begin 时的 capture 身份绑定，输出通过幂等 claim/commit/consume，歧义交给用户确认。 [Sprint C · 节点路径与交付](03-google-flow-bridge.md#节点路径与交付)。
4. **Wasm 的中断不会自动撤回宿主副作用。** 《需求架构》§3.3 和《详细设计》Step 1.5、1.7 把释放外部资源交给同步 LIFO 闭包，并将原子标志和登记分开。`crates/plugins/src/plugins.rs` 仅声明模块，相关运行时全待实现。 `crates/app/src/adapters/plugin_http.rs::AppHandle::plugin_http_request` 自建 30 s 和新的取消令牌。组合后无法兑现共享 deadline、异步关闭或并发停用。先封闭入口及吊销世代，取消排队和在途操作，再独立清理。区分清理结束、已经跨提交边界及结果未知，避免自动重放。 [Sprint A · 生命周期与能力](01-plugin-kernel.md#生命周期与能力)。
5. **注册与权限没有绑定到同一份包。** 《详细设计》Step 3.4、4.3 的 inspect 与 install 各传文件路径，确认与实际安装之间可发生文件替换。《需求架构》§3.1 的权限声明也未规定更新、撤权和仍在执行的调用如何失效。 `crates/workspace/src/operations.rs::Workspace::import_external` 与 settings 层已有安全文件入口和修订模式，`plugins` 尚无存储实现。确认消费一次性摘要快照，授权随 generation 失效，原子 registry 指针决定崩溃重启可见版本。 [Sprint A · 包、权限与存储](01-plugin-kernel.md#包权限与存储)。
6. **真实站点准入与本地内核验证被绑在一起。** 《需求架构》§8.2、《详细设计》Step 5.1 要求先通过 Flow 门禁，`crates/plugins/src/contracts.rs` 空壳与 `crates/app/Cargo.toml` 的依赖现状表明内核和 providers 装配能独立推进。Google 账户限制、Chrome 持久登录和下载方式均需真实环境确认，普通 Chrome 共用同一 profile 并不能保证通过登录或 Keychain。A/B 仅使用离线依赖。C 严格按允许的用法验证，出现站点拒绝时走独立的手动浏览器路径。 [实施总览](README.md) [Sprint C · Validation Gate](03-google-flow-bridge.md#validation-gate)。

### 高

7. **WIT 只列接口，没有可编译的可选导出机制。** 《需求架构》§3.2 未定义 world。《详细设计》Step 1.4 把导出写成可选。 [插件模块规范](../../migration/modules/plugins.md#plugin-worlds) 当前规定四种互斥 world，而 WIT world 中的导出均是合同要求。 `crates/plugins` 尚无 WIT 文件或 Wasmtime 依赖。以有限 world 组合共享接口，manifest 选择 world，类型检查确认 ABI，接口变更按版本增加。Sprint A 含完整供应商 ABI。 [Sprint A · WIT](01-plugin-kernel.md#wit-100)。
8. **草案的 Wasmtime 异步方案使用了不同 API 代际。** 《详细设计》Step 1.4、1.7 的 `async: true` 和 `Config::async_support(true)` 不适用于选定版本。仓库 `Cargo.lock` 无 `wasmtime`，`wit-bindgen 0.57.1` 仅为传递依赖。`ResourceLimiter` 也不限制所有 Wasmtime 和宿主分配。锁定 48.0.11 的绑定标记和编译 feature，区别 Rust 异步和 WIT 异步，使用 fuel 与 epoch 约束执行、宿主限额约束复制和并发。 [Sprint A · WIT](01-plugin-kernel.md#wit-100) [生命周期与能力](01-plugin-kernel.md#生命周期与能力)。
9. **供应商 adapter 缺少语义 schema、绑定和恢复形状。** 《需求架构》§3.2、§5.3 把 provider 接口推迟，也漏掉 `parameter_schema`、`balance`、`legacy_task_data`。真实端口在 `crates/providers/src/contracts.rs::MediaProviderPlugin`，`ProviderTaskData.remote_id` 是可空字段。 `crates/app/src/adapters/media_provider_plugin.rs::assemble_media_registry` 接收预建的 trait 对象，不能自动把设置与凭证绑定给它。`media_generation.rs::semantic_media_registry` 另依赖单个 `AppPorts::semantic_media_provider`。A 定 ABI，B 统一来源选择与缓存 schema，并给每个配置独立的 Store、身份和认证注入。 [Sprint B · 注册与配置](02-custom-media-provider.md#注册与配置) [Wasm 适配器](02-custom-media-provider.md#wasm-适配器)。
10. **Prompt、参考输入与输出使用了 v1 画布链。** 《需求架构》§5.1、《详细设计》Step 3.3 依赖的 `crates/app/src/canvas_run.rs::{gather_inputs,attach_media}` 已随 v1 画布移除。当前语义画布用 `project_model::compile`、`crates/app/src/platform_entry.rs::prepare_semantic_generation`、`semantic_run.rs::{compiled_prompt,RenderInputs}`。媒体输出通过 `media_generation.rs::{adopt_semantic_take_inner,semantic_output_path,output_record_bytes}` 发布至 `media/outputs/`，并生成 `results/<node>.json`。节点动作复用中立编译和语义采用的权限、基线与输出所有权。外部下载有自己的采用入口。 [Sprint C · 节点路径与交付](03-google-flow-bridge.md#节点路径与交付)。
11. **大文件会撞到复制上限或占满内存。** 《需求架构》§5.1 和《详细设计》Step 0.2 只改变 metadata 上限。 `crates/workspace/src/operations.rs::import_file` 的循环仍检查 100 MiB 硬上限；`crates/app/src/project_transaction.rs` 的 `ProjectPatch::MoveFile` 已对非语义源且未在当前事务暂存的文件走 `workspace/src/journal.rs` 的移动快路径，仅对语义源或同事务暂存路径读入内存。延后到 C 的真实媒体需求，限制实际复制字节与磁盘上限，复用该带修订的移动路径。默认外部导入行为维持 100 MiB。 [Sprint C · 节点路径与交付](03-google-flow-bridge.md#节点路径与交付)。
12. **句柄缺少作用域和销毁条件。** 《需求架构》§3.2、§5.1 和《详细设计》Step 3.3 的 UUID → PathBuf 表没有项目世代、来源、操作或版本验证，guest 可以重用旧目标。 `crates/app/src/semantic_run.rs::SemanticRunScope` 已有项目 epoch 和读版本，`semantic_canvas.rs::SemanticCanvasView` 另有画布修订。以宿主可撤销的能力引用附加这些边界，做安全打开和类型、版本校验。 [Sprint A · 生命周期与能力](01-plugin-kernel.md#生命周期与能力)。

### 中

13. **声明式 UI 缺少事件和宿主布局边界。** 《需求架构》§6 与《详细设计》Step 4.1–4.3 假定当前具备声明式树和节点菜单。 `crates/ui/src/plugin_ui.rs::validate_and_render_ui_tree` 仅返回空元素。`settings/shell_and_general.rs::render_plugins` 仅提供不可用提示。`canvas/nodes/semantic.rs::SemanticCanvasPanel` 的右键处理虽已通过 `open_node_menu` 识别节点，但仅渲染内置语义节点动作，未接入插件菜单槽位。以有界快照、稳定 ID 及宿主 revision 防止滞后事件或不受限 patch。新菜单接在语义画布，设置与首页遵循设计路线。 [Sprint A · 声明式界面与画布](01-plugin-kernel.md#声明式界面与画布)。
14. **兼容和持久化只有字段清单。** 《需求架构》§2.1、§3.2 和《详细设计》Step 1.1 的 `get_config/set_config` 缺少 schema、修订和秘钥隔离。 `crates/workspace/tests/settings.rs` 仅覆盖未知顶层键保留。`crates/app/src/credentials.rs::SystemCredentialStore` 已提供密钥存储。`master:apps/server/src/utils/plugins/{nodes,tools,ext}.ts` 有各自命名和停用规则。采用只读 legacy 清单、配置 CAS、原生凭证与内容类型 Skills/Teams 的独立数据面，沿用旧菜单与未知键保留。 [Sprint A · 包、权限与存储](01-plugin-kernel.md#包权限与存储)。
15. **部分实施步骤引用了不存在的函数。** 《详细设计》Step 1.2、2.1、4.1–4.2 中的 `require_newer_version` 与 `render_ui_tree` 尚无实现，Chrome 探测是 `crates/connectors/src/browser.rs::candidate_executables`，v1 画布的 `crates/ui/src/canvas/panel.rs::handle_node_action` 已移除，语义节点菜单派发现位于 `crates/ui/src/canvas/nodes/semantic.rs::SemanticCanvasPanel::open_node_menu`。 `crates/workspace/src/archive.rs::ArchiveLimits` 的默认限制用于项目归档，与插件限额不同。按当前符号和消费入口组织里程碑，配套白名单夹具与实际现有命令。 [Sprint A · 实施与验收](01-plugin-kernel.md#实施与验收) [Sprint C · 实施与验收](03-google-flow-bridge.md#实施与验收)。

## 验证方式与局限

以两份草案、Rust 模块文档、当前源码及必要的 `master` 兼容实现交叉核对。CDP 查本机锁定版本的生成类型和连接源码，WIT 宿主绑定以独立临时 Cargo 项目对选定 Wasmtime 版本进行编译检查，应用仓库只有文档。仓库运行时、guest 组件包装与实例化、GPUI 快照、浏览器进程隔离、登录持久化及真实站点交付均列为对应 Sprint 的验收项。真实站点条款、地区、账号计划与交互能力可变，以 Sprint C 门禁为准。
