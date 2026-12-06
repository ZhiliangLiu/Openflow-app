# connectors 施工单

## 概览

实现[连接器规格](../modules/connectors.md)的 MCP、A2A、浏览器、网页搜索与抓取。各能力在临时目录和本地假服务中独立验收。`app` 在模块验收后接入设置、权限与工具注册。

## 实现约定

在独立 worktree 施工。遵循 [Rust 规则](../../../crates/AGENTS.md) 与 [迁移规则](../AGENTS.md)。只修改本任务所列文件，依赖按迁移计划核验和锁定。源文件不写注释，测试之外禁用 `unwrap`、`panic!` 和 `unsafe`。测试中禁用真实网络服务、真实凭据与用户目录。对比旧行为时读取规格固定的 `master` 提交。

## 依赖图与文件归属

| 波次 | 任务与交付 |
|---|---|
| 1 | T1 共享边界，拥有连接器 crate 根、清单、锁文件和共享契约 |
| 2 | T2 MCP、T4 A2A、T5 浏览器、T6 网页能力。各自拥有下表实现和测试 |
| 3 | T3 MCPB 依赖 T2 的 stdio 设置和发布契约。可以和 T4–T6 并行 |
| 4 | T7 装配与整体验收。装配由 `app` 所有者实施，与连接器构建验收分别提交 |

| 文件路径 | 职责 |
|---|---|
| `crates/connectors/{Cargo.toml,src/connectors.rs,src/contracts.rs}` 与根 `Cargo.lock` | crate 根、共享值、模块声明、直接依赖与重导出 |
| `crates/connectors/src/{mcp,mcp_bundle,a2a,browser,web}.rs` | 对应分支的业务行为和该分支公开契约 |
| `crates/connectors/tests/{mcp,mcp_bundle,a2a,browser,web}.rs` 和同目录 `fixtures/` | 协议回放、取消、失败注入和受限输入 |
| `crates/workspace/src/archive.rs` | 原有项目归档路径之外的私有可执行包发布策略和单元测试，公开值在 `crates/workspace/src/contracts.rs` 导出 |
| `crates/app/src/{app,contracts,connectors}.rs`、`crates/app/Cargo.toml`、根 `Cargo.lock`、`crates/app/tests/connectors_integration.rs` | 宿主装配和无界面验收 |

实现模块在 T1 创建空文件并声明，T2–T6 各自补齐所拥有的模块。T1 拥有连接器依赖解析。T7 在同步 T1 的锁文件后仅解析应用新增依赖。若候选验证决定更换依赖，先独立更新相应规格与依赖清单，再同步这些分支。

T2–T6 合并后，由集成者在同一 worktree 把各模块的公开类型从 `contracts.rs` 重导出，并把实际签名补进模块规格，再运行整体验收。各分支不得修改 `contracts.rs`、`connectors.rs` 或模块规格。

`app` 读取原生设置并取得授权，创建 `RequestContext` 后调用连接器。连接器向远端发出操作并返回类型化数据。需要落盘或注册为工具的结果交回 `app`，写入由 `workspace` 处理。

## 数据流

```
settings.json ──app──▶ 授权与连接修订 ──▶ McpClient / A2aClient / BrowserClient / WebClient
                                              │
Agent 工具调用 ──app──▶ RequestContext ────────┤
                                              ▼
                                  类型化结果 / 事件 / ConnectorError
                                              │
                        app 投影为工具结果、TaskEvent、设置状态或浏览器视图
```

设置和凭据只由 `app` 读取；连接器不持久化设置、浏览器数据或页面正文。

## 任务

### T1 共享契约与依赖

- **目的**　为五项能力建立统一取消、错误、状态和构建边界。
- **前置**　读取模块规格、`types::CancellationToken`、`types::AppError` 及 `SettingsStore::set`；按迁移计划核验候选依赖的客户端模式、TLS、代理与平台支持。
- **文件**　修改 `crates/connectors/{Cargo.toml,src/connectors.rs,src/contracts.rs}` 与根 `Cargo.lock`，创建上表五个实现模块和 `crates/connectors/tests/dependencies.rs`。共享契约测试放在 `src/contracts.rs` 末尾。
- **接口**　只声明 `RequestContext`、`ConnectorError`、通用错误码、模块树和空模块；各能力的公开类型由 T2–T6 在自己的模块文件声明，合并后由契约冻结步骤统一从 `contracts` 重导出。错误使用稳定码和安全原因，业务路径仅使用 `types` 已有的取消与错误类型。
- **步骤**　先声明模块，再实现共享值和转换，再写依赖 spike。spike 覆盖 `rmcp` stdio 与 Streamable HTTP 类型、`a2a-client-lf` 两种绑定、`chromiumoxide` 连接、`process-wrap` 子进程包装和 `reqwest::ClientBuilder::connector_layer` 的 peer 校验路径。依赖限定为计划内功能且不启用服务端入口；记录构建和试验命令。本任务是 T1–T6 中唯一写根锁文件的任务。
- **注意事项**　取消由请求入口继承，业务网络和进程操作写在对应任务。错误码映射到 `error.connectors.<suffix>`。本任务无运行日志。`rmcp` 的 `reinit_on_expired_session` 必须在 T2 关闭；浏览器子进程用 `process-wrap` 启动，再用 `chromiumoxide::Browser::connect` 接管。
- **验收**　`cargo test -p connectors --locked --lib contracts` 覆盖已取消、过期及期限继承，错误转换覆盖稳定码和清理的原因。`cargo test -p connectors --locked --test dependencies` 编译并运行依赖 spike。`cargo build -p connectors --locked` 和 `cargo metadata --locked --no-deps --format-version 1` 退出 0。

### T2 实现 MCP 连接、目录与调用

- **目的**　使已授权服务的能力可发现和调用，并把单个服务故障限制在自身连接。
- **前置**　T1 公共错误、`RequestContext`、原生设置结构和依赖版本锁定。旧行为以固定 `master` 的 `packages/mcp/src/client.ts`（`mcpServerSchema`、`connectMcpServer`）、`apps/server/src/utils/mcp/servers.ts`（`importMcpServers`、`testMcpServer`、`createMcpAgentTools`）与 `apps/web/src/components/settings/panels/pluginMarket/mcpServers.vue` 的设置行为为准。
- **文件**　修改 `crates/connectors/src/mcp.rs`，新增 `crates/connectors/tests/mcp.rs`、`crates/connectors/tests/fixtures/mcp/`。共享契约文件与依赖归 T1，MCP 设置写入和 Agent 注册归宿主装配任务。
- **接口**　按规格实现 `McpServerDraft::parse_import`、`McpClient`、`McpConnection`、`McpObservation` 和所有目录、调用、只读及变更方法。导入解析与 `McpServerRecord` 的新格式编码测试共用一组脱敏夹具。
- **连接**　规范化手填或导入输入。把外部 JSON 导入、配置验证和解析后执行配置分开。以配置修订隔离在途连接及目录，用 SDK 的现代 stdio、现代无状态和既有有状态 Streamable HTTP。HTTP 测试在回环起假服务，stdio 测试用测试二进制的子进程模式。仅用户授权的草稿可测试。停止、换修订及关闭应用后清理连接。绑定有限时的子进程树退出和 HTTP 会话收尾。
- **调用**　目录请求先验能力，再有界分页和清理重复数据。保留正确的 Schema、MIME 和协议内容顺序，限制并脱敏错误。捕获通知，发布初始状态、目录失效与重取事件。实现宿主可投影的错误结果、状态和取消语义。调用可能送出后遇断线、取消或超时，保持一次发送计数并报告结果未知。长期 SSE 流对单个解压后事件限额，在解码前验证，不累计流量作为失败阈值。
- **测试**　`mcp.rs` 的 `json_import_is_validated_as_one_batch` 覆盖对象映射、数组、单条、别名、ID 重发、数量限额、字段冲突和不支持的传输。 `test_connection_is_temporary` 覆盖连接草稿、可见工具摘要与不污染运行目录。 `streamable_http_negotiates_supported_versions` 覆盖现代与既有 Streamable HTTP、JSON/SSE 回复、长期事件流、合法和被拒路由头、非回环 HTTP 敏感头、重定向、仅在无副作用的发现阶段协商版本，以及拒绝未声明的交互式输入。 `stdio_uses_approved_argv_and_closes_process_tree` 验证特殊字符、最小环境、非法目录、进程清理和 stderr 限额。 `catalog_lists_tools_resources_and_prompts` 验证分页限额、快照、能力缺失、两种协议的通知订阅、通知重新加载和落后重取。 `mcp_preserves_tool_results_and_reports_failures` 验证文字、图片、结构化结果、显式工具失败、UTF-8 边界和限额。 `connection_revision_prevents_stale_calls` 验证共享连接、取消隔离、服务停用、连接重新配置、不确定结果不重发及局部故障隔离。 `diagnostics_do_not_expose_credentials` 捕获日志与公共错误。
- **完成条件**　`cargo test -p connectors --locked --test mcp` 通过。在 macOS、Windows 和 Linux 分别执行子进程正常退出与取消测试。记录结果和未测平台，测试只使用回环、临时文件和假凭据。

### T3 实现 MCPB 包预检、配置与发布交接

- **目的**　让用户在显式安装和启动前审阅可验证的包与运行配置。
- **前置**　T1 公共契约与官方 MCPB 静态格式基线，T2 的 stdio 配置构造器。核对 `master:apps/server/src/utils/mcp/dxt.ts`（`readDxt`、`inspectDxt`、`importDxt`、`removeMcpBundle`）和 `apps/server/src/utils/plugins/install.ts`（`skillZip`、`skillPath`）。区分官方当前格式与旧代码接受的内容。
- **文件**　修改 `crates/connectors/src/mcp_bundle.rs`，新增 `crates/connectors/tests/mcp_bundle.rs` 和 `crates/connectors/tests/fixtures/mcpb/`。经 T1 声明的 ZIP 检查依赖复用 workspace 生态，实际写入能力与装配由 `workspace`、`app` 负责。
- **接口**　实现 `McpBundle::{inspect,plan_install}`、`McpBundleInstallPlan::resolve_config` 与待发布、可用、待删除原生投影。公开计划给出归档、清单和完整树的 SHA-256 摘要、可执行相对路径和宿主需要的文件发布证据。
- **预检和计划**　用有界读取和取消验证 ZIP 中央目录、实际条目、类型、路径、名称冲突、清单及入口。按版本解析 0.3 和 0.4 静态包，分离不运行的预览与收集用户值后的计划。验证平台覆盖、运行时、字段规则和占位符。用户确认后重验包摘要、运行时和已授权路径。命令、参数和环境各自输出为相应字段，无 shell 展开。
- **宿主交接**　明确 `workspace` 暂存与发布的私有权限、可执行位、标识复核和取消边界。测试使用内存发布证据代替真实文件。由宿主装配任务验收带设置修订的待发布登记、实际发布、启用授权、损坏恢复与关闭后删除；删除失败保留待删除记录。外部工具由 T2 统一管理。
- **测试**　`mcp_bundle.rs` 的 `static_mcpb_manifests_preview_without_execution` 检查 Node、Python、二进制、多平台以及 0.4 的不支持运行方式。 `manifest_values_expand_to_bounded_stdio_configuration` 验证平台覆盖、表单默认和必填、变量、多选 argv、Windows `.exe`、秘密字段与运行时状态。 `mcpb_rejects_malformed_unsafe_and_oversized_archives` 验证 CRC、链接、大小写及目录冲突、越界、清单/压缩限额和取消。 `install_plan_checks_confirmed_digest_and_publication_identity` 验证变更包、错误目录身份、摘要、入口或权限证据时无法组装可运行配置，并覆盖清单相同但普通文件或执行位变化的包。 `pending_bundle_records_round_trip` 验证新格式各安装状态和未知字段存续。
- **完成条件**　`cargo test -p connectors --locked --test mcp_bundle` 通过。包预检及参数展开以生成的合成 ZIP 和发布的公开清单示例验收。实际平台权限、包发布失败和删除恢复纳入宿主实测。

### T4 实现 A2A 远端团队客户端

- **目的**　提供可继续、可查询、可取消的远程团队委派。
- **前置**　共享请求上下文与错误映射可用。读取 `master:packages/teamScaffold/src/a2a.ts` 的 Card 客户端、`master:apps/server/src/agent/teams/remote.ts` 的远端投影和断流处理、`master:apps/server/src/agent/tools/subAgent.ts` 的工具参数和远端分派、`master:apps/server/src/routes/agents/connect.ts` 的验证保存流程。记录 `master` 提交及 `@a2a-js/sdk` 1.2.0 的锁文件来源。
- **文件**　实现 `crates/connectors/src/a2a.rs` 和 `crates/connectors/tests/a2a.rs`，夹具放入 `crates/connectors/tests/fixtures/a2a/card.json`、`jsonrpc.sse`、`rest.sse` 与 `direct-message.json`，分别固定 Card、两种事件流及普通回复。由共享契约任务声明公开类型和依赖，由应用装配任务实现设置与工具适配。
- **协议验证**　用本地 HTTP 假端点分别回放 v1.0 JSON-RPC 和 REST。固定 Card 绝对 URL、协议头、绑定顺序、租户、接口来源授权、Bearer 同源和禁止重定向。请求侧用官方 SDK 类型序列化。Card 由连接器自己的受限 HTTP 客户端按原样获取，运行使用 SDK 的 `JsonRpcTransport` / `RestTransport`，两者都注入禁止重定向、禁用系统代理和不自动重试的 `reqwest::Client`。运行响应和 SSE 事件不设解析前字节上限，按模块规格的待定问题记录。
- **运行实现**　为 `connect` 应用最多 20 秒的 Card 验证预算并生成安全摘要；为 `run` 实现单次提交、流与普通回复共用投影、续接 ID 验证、产物替换与追加，以及唯一终态。保留状态快照的身份和终态；中间进度允许在观察落后时合并。断流与取消的独立 15 秒收尾只查询或取消同一任务，统计请求次数证明用户消息没有重发。稳定错误码和结构化日志使用模块规格。
- **验收**　`cargo test -p connectors --locked --test a2a` 通过以下测试。真实远端和系统账户不参与自动化。
  - `resolves_exact_card_and_selects_jsonrpc_or_rest` 覆盖 URL 精确读取、两种绑定、Card 顺序、租户、流与普通回复和不支持的接口。
  - `rejects_redirects_and_cross_origin_bearer` 覆盖 Card 与接口重定向、HTTP(S) URL 验证、未经授权的跨源候选、已批准接口仍不收 Card 凭据、Card 超过 2 MiB 和日志脱敏。
  - `projects_direct_reply_and_streamed_task` 覆盖直接回复、最新快照、状态消息、追加产物、有界 UTF-16 结果、二进制附件元信息及输出顺序。
  - `continues_same_task_after_input_and_rejects_mismatched_ids` 覆盖补充输入、等待认证、原任务与上下文 ID、错配拒绝和仅有上下文 ID 时的串行准入。每轮都有独立用户消息 ID。
  - `checks_known_task_after_disconnect_without_resending` 覆盖查询到各终态、远端仍忙、查询超时、无任务 ID 和结果未知。
  - `requires_remote_confirmation_before_reporting_cancelled` 覆盖发送前取消、发送后取消时有无 ID、确认或拒绝、独立期限、截止后迟到结果及只发布一次终态。
  - 应用集成验收另覆存储与列表摘要、同名冲突、启停与移除、迟到结果、连接修订、会话作用域、远端任务结果顺序和本地用量不变。

### T5 浏览器工具与实时画面

- **目的**　用一个有界浏览器运行时同时支持 Agent 操作和用户在原生画面上的人工输入。
- **前置**　T1 公开契约与依赖，`RequestContext`、`ConnectorError` 和已确认的 Chromium/CDP 原型。用 `git show master:<路径>` 读取规格列出的 `browser/src/{protocol,index,host}.ts`、`browserPanel.vue`、`routes/browser/{input,stream}.ts` 与临时会话宿主。
- **文件**　修改 `crates/connectors/src/browser.rs` 的 `BrowserClient` 与私有运行时。创建 `crates/connectors/tests/browser.rs`、`crates/connectors/tests/fixtures/browser/index.html`、`crates/connectors/tests/fixtures/browser/frame.html`，分别覆盖运行时契约、交互页面与 iframe。公共声明、crate 根、依赖和锁文件由 T1 负责。
- **接口**　实现规格的 `BrowserClient::{new,execute,input,subscribe,close_owner,shutdown}` 与 `BrowserEvents::next`。接受 `app` 已绑定的所有者 ID、私有临时资料根和请求上下文，返回版本化状态及受限的帧；原型内部伪 CDP 与真 CDP 使用同一状态机。后续 `app` 绑定项目或临时对话并对 UI 暴露只读画面与人工输入句柄。
- **步骤**
  1. 在 `browser.rs` 解析绝对程序路径或依既定平台顺序发现，用 `process-wrap` 启动应用持有的 Chromium 子进程（私有资料目录、`--remote-debugging-port=0`），从 `DevToolsActivePort` 读取回环端口，再用 `chromiumoxide::Browser::connect` 接管 CDP 通道；为空闲所有者创建隔离上下文，测试探测和关闭失败。
  2. 在 `browser.rs` 实现作用域查找、有界串行队列、导航请求拦截、规格中的动作、分页与引用失效。真实 CDP 使用浏览器生成的页面及无障碍树，所有外部参数走同一校验。
  3. 在 `browser.rs` 实现人工输入世代、释放路径、活动页订阅和 JPEG 发布。采集与流量控制先于 UI，稳定状态与终态从订阅恢复。
  4. 在 `browser.rs` 接入启动、关闭、取消及断开日志，按规格记录会话 ID、阶段、耗时、稳定码与缓冲计数。错误及会话状态映射到 `error.connectors.*` 与 `state.connectors.browser.*`，不生成界面文案。
- **要点**　复用进程仍须隔离资料和会话。常规 Agent 轮次完成保留会话，所有者关闭或已派发操作取消的清理不同。保证人工输入没有跨导航或跨标签残留，慢订阅者只接最新有效帧。脚本执行与任意 CDP 命令没有公开入口。页面和实时画面采用有界读取，帧不落盘。
- **测试**　`browser.rs` 验证跨所有者访问、动作字段错误、UTF-16 分页、输出上限、引用世代、队列饱和时释放、视口变化后丢弃旧帧、暂停重订阅、慢消费者、已派发取消、排队取消和临时所有者退出。真实浏览器测试标为 `#[ignore]` 并使用本地页面验证禁用目标未发起顶层请求、导航历史、iframe、悬停与填充、弹窗与最后一页、截图和实时帧、退出无遗留受管进程。
- **完成条件**　`cargo test -p connectors --locked --test browser` 通过；分别在 macOS、Windows、Linux 安装受支持浏览器后运行 `cargo test -p connectors --locked --test browser -- --ignored`，记录浏览器版本和验收结果。

### T6 联网搜索与网页读取

- **目的**　迁移三个搜索服务及静态抓取，使应用能向 Agent 提供来源、正文与明确的截断状态。
- **前置**　T1 公共契约与依赖，`RequestContext`、`ConnectorError`。用 `git show master:<路径>` 读取两个工具的 `src/index.ts`、`build.ts` 与 `readme.md`；核对规格链接的三个服务。旧工具的输入限制、来源结构和静态正文行为用于固定本地样本。
- **文件**　修改 `crates/connectors/src/web.rs` 中的两类客户端操作。创建 `crates/connectors/tests/web.rs` 及 `crates/connectors/tests/fixtures/web/{duckduckgo.html,deepseek.json,tavily.json,article.html}`。服务响应记录移除查询、凭据、用户资料和真实业务地址。公开声明、crate 根、依赖和锁文件由 T1 负责。
- **接口**　实现规格的 `WebClient::{new,search,fetch}`，及 `SearchOptions` 和 `FetchOptions` 的验证与默认值；结果按规格提供受限文本和来源。设置变更交由 `app` 管理，通过替换客户端生效。私有测试传输与解析器共用生产校验状态。
- **步骤**
  1. 在 `web.rs` 实现 DuckDuckGo HTML 解析、DeepSeek Search JSON 与 Tavily basic JSON，设置各自固定端点、独立 Bearer 配置、严格的响应大小、取消和截止时间，保持来源顺序。
  2. 在 `web.rs` 实现网页抓取的地址校验、每跳按已核验地址新建直连、禁用代理和自动重试、拒绝重定向协议降级。用 `reqwest` 的 `connector_layer` 包装 `Connected` 的 `HttpInfo` 校验实际对端，每跳新建客户端。连接读取上限基于解压后字节数。
  3. 在 `web.rs` 按响应编码增量解码，做静态纯文本抽取和 UTF-16 截断。将最终 URL、真实 HTTP 状态和截断标记交给应用。
  4. 在 `web.rs` 加入安全的阶段日志、稳定码映射与资源上限检测。应用映射 `error.connectors.*` 和截断标记，无业务文案进入 crate。
- **要点**　DeepSeek 128 Unicode 字符限制先于网络；禁自动切换和重发付费搜索。区分挑战页、缺失结果结构与有效空列表。抓取使用已验证公网地址直接连接，连接池与环境代理不能替换目标。抓取最终 4xx/5xx 可包含可读正文；搜索保留规格映射的认证、额度和限流错误，其余失败按后端状态和响应类别映射。
- **测试**　`web.rs` 测三个后端使用各自固定请求和鉴权、响应整形、未知字段、条数限制、日期和空结果、挑战、取消及限流；测试首地址及重定向拒绝非公网、验证后解析变化不改写连接目标、系统代理不接收请求、拒绝 HTTPS 降级、不同编码、静态抽取快照、压缩体积限制、多字节字符落在字节上限与 UTF-16 截断。日志采样确认没有输入词、URL、正文或密钥。
- **完成条件**　`cargo test -p connectors --locked --test web` 通过。使用本地 HTTP 与受控证书的 HTTPS 夹具在三个目标平台验证相同的 DNS、TLS 与取消行为，真实服务抽样与 DuckDuckGo 页面结构验证由有权限环境另行记录。

### T7 应用装配与无界面验收

包发布开始前由 `workspace` 所有者扩展现有暂存和身份校验。按下列次序验收，再装配应用。

1. 在 `crates/workspace/src/archive.rs` 增加异步 `Workspace::stage_executable_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, executable_entries: &[WorkspacePath], cancel: &CancellationToken) -> Result<StagedProject, WorkspaceError>`。复用 ZIP 暂存与 `StagedProject::publish`。拒绝归档外、目录、链接、重解析点及大小写重复的执行条目。Unix 暂存目录为 0700，普通文件为 0600，白名单文件为 0700。Windows 校验应用私有根和单用户访问。先校验、写入并同步，再独占发布。失败清理暂存。
2. 同文件增加异步 `Workspace::inspect_executable_archive(&self, target: &WorkspacePath, limits: ArchiveLimits, executable_entries: &[WorkspacePath], cancel: &CancellationToken) -> Result<ArchiveTreeInspection, WorkspaceError>`。以能力句柄遍历受限目录，返回不透明且可序列化的目录身份及排序后的 `(相对路径, 文件 SHA-256, 可执行位)`；拒绝链接、异常权限、超限或遍历期间身份变更。`app` 将这组条目映射为 `McpBundleTreeEntry`，调用连接器的 `McpBundleTreeDigest::from_entries`。删除复用工作区已批准删除流程，并在删除边界比对选中的包目录身份，出现替换时报冲突。新类型经 `crates/workspace/src/contracts.rs` 导出。
3. 用 `cargo test -p workspace --locked --lib archive` 验证权限、树内容替换、路径复用、取消和原项目解包回归。

- **目的**　将四类客户端装配进桌面进程，保证设置、授权、工具发布与项目生命周期归属一致。
- **前置**　T1–T6。复用 [Agent 装配](app.md#8-供应商与-agent-装配)的运行作用域、工具注册、任务及审批接口，并核对 `SettingsStore::set` 的冲突语义。
- **文件**　修改 `crates/app/{Cargo.toml,src/app.rs,src/contracts.rs}` 与根 `Cargo.lock`，新增 `crates/app/src/connectors.rs` 与 `crates/app/tests/connectors_integration.rs`。同一装配提交串行更新根锁文件。
- **接口**　`AppHandle` 按 [宿主装配契约](../modules/connectors.md#宿主装配契约)公开设置读取、设置更新与操作入口。Agent 工具适配实现 `agent::Tool`，媒体、画布和已有的工具适配沿用各自作用域。
- **步骤**　先装配版本化设置和安全投影，再将授权和凭据随连接修订注入对应客户端。将客户端输出变成 Agent 内容或面向视图的状态。按规格为受影响连接关闭派发，设置发布成功后原子切换注册表。磁盘冲突时重读设置再打开派发。已有连接只用于收尾。应用退出停止新派发，取消会话，回收由应用启动的进程。全程使用当前项目、运行和连接修订重新核对延迟回传。
- **注意事项**　应用启动、设置列表和本地描述注册不连网、不启动进程。MCP 实际目录数据按规格在获准运行中获取。独立试连接即用即关；只在具有当前授权的运行或显式用户操作中创建客户端会话。MCPB 文件发布在设置引用前完成，卸载按包任务的恢复顺序执行。审批和任务复用既有本地化，协议错误透传已清理的码，不重复记录原因。成功激活、禁用、关闭记录 `info`，孤立的连接降级记录 `warn`，用户级失败在宿主处理处记录 `error`。日志只含本地 ID、计数和耗时。
- **测试与完成条件**　`cargo test -p app --locked --test connectors_integration` 退出 0。覆盖 `starts_offline_with_inert_legacy_settings`、`rejects_stale_configuration_and_approval`、`blocks_dispatch_during_settings_publish_and_conflict`、`registers_only_authorized_current_revision_tools`、`projects_agent_results_without_credentials`、`closes_project_scoped_browser_on_switch`、`revokes_browser_view_before_delivering_queued_frames`、`stops_tool_dispatch_on_unknown_remote_result`、`round_trips_opaque_settings_without_connecting`。使用假服务和临时设置验证一个服务失败不会注销健康服务。已有保存链路测试必须通过。

## 整体验收

```sh
cargo fmt --check
cargo build -p connectors --locked
cargo clippy -p connectors --locked --all-targets -- --deny warnings
cargo test -p connectors --locked
cargo test -p app --locked --test connectors_integration --test save_chain
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

命令均应退出 0。`cargo metadata` 中 `connectors` 仅依赖业务工作区的 `types` 和 `logging`，`app` 组合客户端，`ui` 经 `app` 调用。独立记录 macOS、Windows、Linux 的进程启动与回收、系统浏览器路径及字节流行为；测试机缺少的浏览器和平台在记录中逐项标明。真实服务的手工验证在隔离环境进行，仓库只保留脱敏输入和重放结果。

## 待定问题与已知缺口

- 浏览器没有 CDP 消息前置大小限制，A2A 运行响应和 SSE 事件也没有解析前大小上限。两者与 `master` 的 Puppeteer / `fetch` 行为相同，已记入模块规格；需要收紧时替换内部传输实现，公共 API 不变。
- `reqwest` 的连接后 peer 校验由 T1 的 `connector_layer` spike 决定；不可行时改为自写 hyper/rustls connector，T6 相应延期。
- 通用 HTTP 出口和项目包下载留在 `app`；`plugins.md` 与 `workspace.md` 的相关表述由各自所有者修正，本施工单不修改那两个文件。
- Windows 和 Linux 的浏览器启动、子进程回收和真实搜索服务验收需要对应平台与授权环境；本机只记录 macOS 结果。
- MCP stdio 集成测试当前使用 Unix shell 假服务；Windows 的 `JobObject` 与 Linux 的真实子进程清理尚未执行。真实浏览器测试只在 macOS + Chrome 运行。
