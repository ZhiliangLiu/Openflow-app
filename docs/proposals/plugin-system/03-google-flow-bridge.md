# Sprint C · Google Flow Bridge

## Validation Gate

本阶段是可见浏览器里的单次创作工作流。先执行门禁，再决定是否交付自动填充与下载捕获。该门禁只约束 Sprint C。真实站点验证须先确定 [发布决策 4](README.md#仓库负责人决策)，再使用明确获准的账号、最小必要数据和所需平台。适用的具体服务条款、功能地区与账号计划需在运行前复核。服务方公开说明可能限制由软件控制的浏览器登录。达到账号或风控门槛即停止，记录失败并启用普通浏览器手动流程。能登录或手动安装均不代表具备发布授权。 [Google 服务条款](https://policies.google.com/terms?hl=en-US) [支持的登录浏览器](https://support.google.com/accounts/answer/7675428?hl=en) [Flow credits](https://support.google.com/flow/answer/16526234) [Flow Music credits](https://support.google.com/flow/answer/17083870)。

| 门禁 | 证据与失败处理 |
| --- | --- |
| 运行环境 | 在独立原型先验证受管窗口的非默认 profile、受监督关闭与重启、焦点行为、可信站点登录和经重启的持久性。macOS Keychain 和其他平台凭证后端以实测为准。普通 Chrome 手动路径完全独立，遇到受管登录拒绝，不迁移 Cookie、登录 profile 或凭证来恢复受管访问 |
| 站点交互 | 验证 Flow 图像、视频与 Flow Music 分别可填写 prompt。验证各页面实际支持的参考媒体类型与数量、普通文件控件与动态选择器行为。没有参考输入能力时提示实际限制。测试流程停在提交前，生成、确认参数、验证和选择结果均由用户执行 |
| 下载与限界 | 手动点击下载后按 initiating frame + GUID + 目标租约交付。确认完成事件可观测、内容完整、错误目标不挂载。站点采用独立系统保存对话框、缺少归属证据、或内部下载与用户选择无法可靠区分时，降级为用户选择已下载文件 |
| 安全与可用性 | 本地夹具验证重定向、弹窗、iframe、登录页面、浏览器后台流量、授权边界、WebSocket/UDP 等通路和取消后的越界隔离。允许的真实站点验证以正常创作间隔完成三至五轮人工生成与下载，记录 Chrome 版本、平台、站点类型、会话持续时间与是否有拦截。每种媒体和平台单独判定。缺少可靠 egress 隔离或下载证据的平台关闭对应能力 |

## 进程与目录

`crates/connectors/src/browser.rs` 当前是 Agent 的无头浏览器，`launch` 使用临时 profile，`create_context` 创建临时上下文，`install_document_policy` 做通用导航策略。C 新建 `crates/connectors/src/managed_browser.rs` 和对应合同，复用 `candidate_executables`、`free_port_file_path`、`devtools_websocket` 以及进程组/JobObject 监管和超时控制。实现 C 时须修订 [连接器模块的持久化与浏览器约束](../../migration/modules/connectors.md#browser-and-live-view)，明确临时 profile、固定视口、禁止下载与文件选择的既有规则适用于 Agent BrowserClient，新增受管浏览器的单独契约。通用受管客户端按插件世代惰性分配可见 Chrome 进程，用默认 BrowserContext 保持独立登录状态。省略无头和视口覆写参数，窗口激活由宿主根据用户的明确打开操作决定。共享一个受管会话只限同一插件 owner。应用退出、撤权、profile 冲突、CDP 断开或策略监督失效时关闭该进程组。

目录由 `app` 经 `workspace` 分配。持久 profile 位于 `<data>/plugins/browserProfiles/<id>/<profile-id>/`，按插件及信任域隔离，当前用户专用 ACL 或 0700，首次绑定 package publisher/用户确认的来源。升级须再次确认是否复用持久会话，失去信任即隔离旧 profile。Chrome 进程启动由 app 租约互斥，等待进程退出并由 Chrome 判定 profile 是否占用，禁止硬编码 `SingletonLock` 的跨平台语义或移除系统锁。下载暂存在 `<data>/plugins/staging/<id>/<session-id>/downloads/`，上传快照在同目录的 `uploads/`。临时根限额、拒绝链接和重解析点。应用内 profile 不与系统默认 profile、Agent 或其他插件共享。用户确认前保留登录数据与已发布素材。临时目录按已知应用租约、下载限额与保留期限清理。不持久化下载到节点的租约。崩溃后暂存的完成文件只可经用户重新选择导入。

使用 Chromium `--remote-debugging-port=0` 的 loopback CDP，核对 profile 中 `DevToolsActivePort` 的属主与本次启动 generation、校验连接真实地址及路径，端点不给 guest、页面或日志。系统同一用户的其他原生进程仍处于 OS 信任边界。Chrome 136 起远程调试开关要求非默认用户数据目录。CDP 端点不承担应用 HTTP 或 WebSocket 服务。生产环境的浏览器控制经受监督的本地进程接口传输，受管浏览器禁用任意扩展、完整 CDP 透传、个人 profile 与从包指定 executable。优雅关闭超时后终止本次启动的进程组。 [Chrome 远程调试变更](https://developer.chrome.com/blog/remote-debugging-port)。

## 权限与页面操作

Manifest 分开声明 `browser_control_origins`（可控制）、`browser_external_origins`（静态、上传、资源下载等网络依赖）和 `browser_signin_origins`（仅用户登录导航与必要网络）。Canonical HTTPS origin 精确比较，无默认子域及通配符。连接前对公开 DNS 地址及真实连接地址负责。认证跳转只接受明确批准的站点链、用户发起的导航和有界重定向次数，回到可控 origin 后重新绑定 frame/document。登录页面及其 iframe、弹窗不执行插件命令，插件只看到 `sign-in` 或 `unavailable` 状态，既不读取网页内容，也不接收完整地址、OAuth 代码、Cookie 或密码。未知中间域在宿主提示后重新授权。授权缺失时关闭受控路径。

CDP 导航控制由浏览器层实现，核对 frame、document generation 与权限，控制只作用于主文档的受控执行上下文，重定向或切页时失效。单靠 Fetch 主文档拦截与命令前的 URL 读取无法实施网络边界。受管模式须有操作系统约束或等效隔离，使 Chrome 及子进程的外部连接只能走受控的出站代理，代理对每条实际连接执行 origin/目的策略与公网地址检查，禁止直连和不受控的 UDP、WebRTC、服务工作线程、弹窗及其它出站路径。代理属于本地受监督边界，不暴露给插件和浏览器外客户端。平台没有已验证的约束时禁用受管模式。macOS 原型先证明这条边界，随后才做远程站点接入。

首发控制接口只暴露 `element-present`、`fill-text` 和受控文件挂载等结构化操作。插件提供有界定位器和数据。宿主只操作允许的可编辑元素，避免拼接 JS 源码，校验选中 frame、文档与元素类型，限制一次动作的调用数和输出长度。插件包可以更新定位器，宿主二进制无站点知识。网页事件可能产生站点自己的网络副作用，门禁验证填充操作确实停在用户提交之前。若页面需要复杂站点脚本，再按 [决策 6](README.md#仓库负责人决策) 定范围。回退路径允许用户用普通浏览器打开站点、手动粘贴/upload、生成和选择已下载文件。出现访问拒绝、验证或验证码时交由用户处理。

### CDP 接口与下载归属

沿用并确切锁定 `chromiumoxide = "=0.9.1"`，其生成的 `chromiumoxide_cdp` 同为 0.9.1。 `Browser::event_listener` 订阅 browser 域的下载事件，`Page::event_listener` 订阅 page 域的文件选择事件，必须持续 drain `Handler`。 `chromiumoxide::conn::Connection::connect` 的 WebSocket frame/message 限额为 None，解析后的输出限额不能约束分配峰值。受管连接放在独立、可限制内存和退出时间的 helper 进程，给本地 IPC 加定长头、消息上限和有界队列，或在接入前改用已验证的有界 CDP transport。否则不得把第三方页面的无限制 CDP 消息引入主进程。 [chromiumoxide 0.9.1 源码](https://docs.rs/crate/chromiumoxide/0.9.1/source/src/conn.rs) [生成的 CDP 类型](https://docs.rs/crate/chromiumoxide_cdp/0.9.1/source/src/cdp.rs)。

| 操作 | API 和归属约束 |
| --- | --- |
| 挂载 | 常驻文件控件使用 `DOM.getDocument`、`DOM.querySelector`、`DOM.setFileInputFiles`，路径完全由宿主从作用域受限的媒体句柄取得，经 `workspace` 制作不可变、私有上传快照，校验允许的 MIME 类型、体积/数量和当前版本。动态选择器只在用户主动打开选择动作后，按当前 tab/document 监听 `Page.fileChooserOpened`。`page::EventFileChooserOpened.backend_node_id` 是可选值。用 `page::SetInterceptFileChooserDialogParams { enabled: true, cancel: Some(false) }` 在短窗口接管，超时/完成后恢复。缺后端节点、frame 不匹配、或非 `input[type=file]` 走手动选择 |
| 启用与分派 | `browser::SetDownloadBehaviorParams` 使用 `SetDownloadBehaviorBehavior::AllowAndName`、该进程的 staging 目录、`events_enabled: Some(true)`、默认 context 的 `browser_context_id: None`。下载默认不获得节点。收到 `browser::EventDownloadWillBegin` 时，按 `(session, GUID, frame, document generation)` 关联批准的下载来源、活跃 capture ID 和已确认的目标。URL 源与用户操作无法确认时只提供手动导入。禁止仅凭扩展名或建议文件名将下载自动路由到打开的节点 |
| 完成与取消 | 监听 `browser::EventDownloadProgress`，枚举为 `browser::DownloadProgressState::Completed`。 `file_path` 可缺失或文件仍未就绪，按 `AllowAndName` 的 GUID 名与受约束的本地打开去确认最终常规文件。只在已记录 begin、大小和媒体识别通过时发 `download-completed`，不使用建议名称作为路径。取消或关闭使租约失效，晚到事件只留暂存。下载 GUID、文件和哈希须一一对应，重复事件幂等。内存和暂存磁盘总限额满时拒绝继续捕获 |

对节点自动捕获，宿主需要来源 tab、下载链和用户认可的文件归属三项证据。`downloadWillBegin` 只提供 frame、URL、GUID 和建议名称，无法证明具体点击。首发在归属存在歧义时显示单次确认，确认界面含目标节点与已验证的文件媒体类型，用户可以取消或改用手动导入。禁止把后台定时下载或同源多文件下载默认视为用户所选结果。

## 节点路径与交付

1. `app` 从当前语义画布 `open_semantic_canvas` 和项目索引捕获项目 epoch、节点 `SymbolId`、节点类型及引用/输出基线。用户触发后给插件短期 `node-lease`，动作通过 `host-node.read-input` 得到 prompt 和 media handles。复用 `project_model::compile` 和 `crates/app/src/platform_entry.rs::prepare_semantic_generation` 的事实补齐循环，从 `CompilePlan::slots` 和 `RenderInputs::media_sources` 成对读取角色与媒体源。为桥接配置受约束的中立 schema，绕开供应商连接和报价选择。复用 `semantic_run.rs::compiled_prompt` 的片段投影，按纯文本与槽角色渲染可读 prompt，避免把内部 `{{slot:…}}` 或供应商特定占位符写入网页。角色保留 reference、first frame、last frame 等语义。遇到未解析或未发布的引用时给出诊断。诊断后的手动输入仍可绑定单个已验证目标。
2. 插件设置页提供打开窗口与登录态。对于图像、视频、音频分别选择允许的站点目标。就绪后填充并挂载允许的引用，用户在网页检查并提交，插件给节点启用唯一 capture。缺少定位时报告步骤，仍允许用户手动填写后明确进入捕获。新的节点动作使旧 capture 失效。旧下载的 begin 已绑定旧 lease，之后完成时保留暂存。若上次动作已提交而用户尚未下载，切换后再次从同一 tab 下载存在归属歧义，须确认，交互提示不能自动成为授权。取消、节点删除、项目切换或浏览器关闭立刻撤销。
3. `adopt-download` 只接受一对已绑定的 capture/download handle，内部使用 claim 与宿主生成的交付 ID。准备提交时验证项目 epoch、当前符号及允许媒体类型，比较输入/输出基线和当前 owner。文件由 `workspace` 流式复制到同项目的受保护临时位置，限制 512 MiB（只作用于桥接导入），按内容做 MIME、hash 和扩展校验。 `Workspace::import_external` 当前是 100 MiB 默认导入，复用其 no-follow 与限量复制思想，在 workspace 中用可信入口接显式上限，并在复制循环验证实际字节数。禁止让插件直接调用通用目录写入。
4. 按语义输出布局落盘。`crates/app/src/media_generation.rs::semantic_output_path` 按 `media/outputs/<symbol>-<hash 前 12 位>.<ext>` 决定项目媒体目标，`output_record_bytes` 生成 `results/<symbol>.json` 与素材引用。`adopt_semantic_take_inner` 提供 owner、基线和采用事务的校验逻辑。`project_transaction.rs` 的 `ProjectPatch::MoveFile` 对非语义源且未在当前事务暂存的路径已直接走 `workspace/src/journal.rs` 的文件移动快路径而无需把源加载到内存；流式发布在确认同工作区暂存媒体修订与摘要后复用该移动路径，并与 `results/<symbol>.json` 和外部来源元数据在同一项目事务中原子提交。以独占名写好同工作区暂存媒体，事务验证源仍为同一文件。保留恢复日志所需的路径与修订。需要新增外部来源字段或账本入口时，随 [决策 5](README.md#仓库负责人决策) 以现有记录 schema 的可保留字段表达并验收下游查找。以 app 的事务回执触发索引和预览刷新。CAS 冲突或写入失败保留暂存与明确失败状态。确认提交前不消耗源文件。覆盖已有用户成果适用语义冲突确认。

## 实施与验收

| 步骤 | 文件与职责 | 验收 |
| --- | --- | --- |
| C0 · 门禁 | 私有隔离环境完成开头的检查。真实站点定位器留在独立插件仓库 | 每个功能记录通过、条件降级或停用。评估本地 IPC、Chrome 版本差异和实际请求上限 |
| C1 · 通用浏览器 | `crates/connectors/src/{connectors,contracts,browser}.rs` 与新增 `managed_browser.rs` 挂有头进程、导航与登录边界、CDP 与 staging 捕获。`workspace` 供安全目录和流式文件入口 | `cargo test -p connectors --test browser --test web --test web_tls`。软测本地无服务商标识的页面覆盖跳转、下载竞争、证书/授权拒绝、仅完成可见、agent 无头行为无回归。无 Chrome 机器记录跳过，发包平台须实测 |
| C2 · 宿主装配 | `app/src/adapters/plugin_host.rs` 连接 `host-browser`。`semantic_run.rs`、`platform_entry.rs` 复用中立编译。`media_generation.rs` 和 `project_transaction.rs` 接语义采用。`ui` 走 Sprint A 的状态、捕获确认和错误投影 | `cargo test -p app --test semantic_generation --test semantic_transactions`，`cargo test -p ui --test semantic_canvas`。用两个节点、两个标签页、次序颠倒的 begin/complete、项目切换和失败写入夹具验收 |
| C3 · 独立插件 | 独立仓库维护 `plugin.toml`、`plugin.wasm`、`i18n/{en,zh-CN}.json`、站点 URL、定位器与配置，构建 `.ofplugin` 本地手动安装。Chrome 由系统提供 | 逐类验证参考输入、停在用户提交前、手选下载、落盘、预览和下游引用。卸载后动作、设置与状态消失，profile 和已写入成果仍在 |

Openflow 主仓 `crates/` 的源码、测试、资源及界面字符串禁止出现 Flow 专用代码、URL、脚本和定位器。`docs/proposals/` 可记录产品与外部约束。用 `rg -ni 'labs\.google|Google Flow|Flow Music|send-to-flow' crates/` 和独立插件定位器清单核对源码及构建产物，另检查未安装时无 Flow 入口。默认回归使用受控页面与测试数据。
