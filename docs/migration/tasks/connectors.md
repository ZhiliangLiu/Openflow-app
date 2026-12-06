# connectors 施工单

## 概览

实现[连接器规格](../modules/connectors.md)的 MCP、A2A、浏览器、网页搜索与抓取。各能力在临时目录和本地假服务中独立验收。`app` 在模块验收后接入设置、权限与工具注册。

## 实现约定

在独立 worktree 施工。遵循 [Rust 规则](../../../crates/AGENTS.md) 与 [迁移规则](../AGENTS.md)。只修改本任务所列文件，依赖按迁移计划核验和锁定。源文件不写注释，测试之外禁用 `unwrap`、`panic!` 和 `unsafe`。测试中禁用真实网络服务、真实凭据与用户目录。对比旧行为时读取规格固定的 `master` 提交。已知缺口统一记录在 [`issues/README.md`](../../../issues/README.md)，施工单不重复。

## 依赖图与文件归属

| 波次 | 任务与交付 |
|---|---|
| 1 | T1 共享边界，拥有连接器 crate 根、清单、锁文件和共享契约 |
| 2 | T2 MCP、T4 A2A、T5 浏览器、T6 网页能力。各自拥有下表实现和测试 |
| 3 | T3 MCPB 依赖 T2 的 stdio 设置和发布契约。可以和 T4–T6 并行 |
| 4 | T7 装配与整体验收。装配由 `app` 所有者按上表适配器文件实施，与连接器构建验收分别提交 |

| 文件路径 | 职责 |
|---|---|
| `crates/connectors/{Cargo.toml,src/connectors.rs,src/contracts.rs}` 与根 `Cargo.lock` | crate 根、共享值、模块声明、直接依赖与重导出 |
| `crates/connectors/src/{mcp,mcp_bundle,a2a,browser,web}.rs` | 对应分支的业务行为和该分支公开契约 |
| `crates/connectors/tests/{mcp,mcp_bundle,a2a,browser,web}.rs` 和同目录 `fixtures/` | 协议回放、取消、失败注入和受限输入 |
| `crates/app/src/adapters/{connector_settings,connector_approvals,connector_tools,remote_team,browser_view,plugin_http,legacy_import}.rs`、`crates/app/tests/connectors_integration.rs` | 宿主装配和无界面验收；`app.rs`、`contracts.rs`、`adapters.rs`、`crates/app/Cargo.toml` 与根 `Cargo.lock` 由 app 脚手架任务独占，可执行包发布策略由 workspace 施工单拥有 |

实现模块在 T1 创建空文件并声明，T2–T6 各自补齐所拥有的模块。T1 拥有连接器依赖解析。app 脚手架任务在同步 T1 的锁文件后仅解析应用新增依赖。若候选验证决定更换依赖，先独立更新相应规格与依赖清单，再同步这些分支。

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
- **注意事项**　取消由请求入口继承，业务网络和进程操作写在对应任务。错误码映射到 `error.connectors.<suffix>`。本任务无运行日志。`rmcp` 的 `reinit_on_expired_session` 必须在 T2 关闭；浏览器子进程用 `process-wrap` 启动，再用 `chromiumoxide::Browser::connect_with_config` 并设 `HandlerConfig { ignore_https_errors: false, .. }` 接管（默认配置忽略证书错误）。
- **验收**　`cargo test -p connectors --locked --lib contracts` 覆盖已取消、过期及期限继承，错误转换覆盖稳定码和清理的原因。`cargo test -p connectors --locked --test dependencies` 编译并运行依赖 spike。`cargo build -p connectors --locked` 和 `cargo metadata --locked --no-deps --format-version 1` 退出 0。

### T2 实现 MCP 连接、目录与调用

- **目的**　使已授权服务的能力可发现和调用，并把单个服务故障限制在自身连接。
- **前置**　T1 公共错误、`RequestContext`、原生设置结构和依赖版本锁定。旧行为以固定 `master` 的 `packages/mcp/src/client.ts`（`mcpServerSchema`、`connectMcpServer`）、`apps/server/src/utils/mcp/servers.ts`（`importMcpServers`、`testMcpServer`、`createMcpAgentTools`）与 `apps/web/src/components/settings/panels/pluginMarket/mcpServers.vue` 的设置行为为准。
- **文件**　修改 `crates/connectors/src/mcp.rs`，新增 `crates/connectors/tests/mcp.rs`、`crates/connectors/tests/fixtures/mcp/`。共享契约文件与依赖归 T1，MCP 设置写入和 Agent 注册归宿主装配任务。
- **接口**　按规格实现 `McpServerDraft::parse_import`（返回 `McpImportOutcome`，`sse` 条目跳过并报告）、`McpClient`、`McpConnection`、`McpObservation`、`McpConnectConfig::with_secret_header`（唯一的请求头值入口，没有 `with_bearer_token`）、`McpServerRecord::approval_digest` 和所有目录、调用、只读及变更方法。`McpTool` 不含 `agent_name`，工具名由 `app` 生成。`McpClient::close` 并发关闭，总期限取上下文期限与 5 秒中较早者，超时强制结束进程树。导入解析与 `McpServerRecord` 的新格式编码测试共用一组脱敏夹具。
- **连接**　规范化手填或导入输入。把外部 JSON 导入、配置验证和解析后执行配置分开。以配置修订隔离在途连接及目录，用 SDK 的现代 stdio、现代无状态和既有有状态 Streamable HTTP。HTTP 测试在回环起假服务，stdio 测试用测试二进制的子进程模式。仅用户授权的草稿可测试。停止、换修订及关闭应用后清理连接。绑定有限时的子进程树退出和 HTTP 会话收尾。
- **调用**　目录请求先验能力，再有界分页和清理重复数据。保留正确的 Schema、MIME 和协议内容顺序，限制并脱敏错误。捕获通知，发布初始状态、目录失效与重取事件。实现宿主可投影的错误结果、状态和取消语义。调用可能送出后遇断线、取消或超时，保持一次发送计数并报告结果未知。长期 SSE 流对单个解压后事件限额，在解码前验证，不累计流量作为失败阈值。
- **测试**　`mcp.rs` 的 `json_import_is_validated_as_one_batch` 覆盖对象映射、数组、单条、别名、ID 重发、数量限额、字段冲突，以及 `sse` 条目被跳过并出现在报告中、其余条目照常导入。 `test_connection_is_temporary` 覆盖连接草稿、可见工具摘要与不污染运行目录。 `streamable_http_negotiates_supported_versions` 覆盖现代与既有 Streamable HTTP、JSON/SSE 回复、长期事件流、合法和被拒路由头、非回环 HTTP 敏感头、重定向、仅在无副作用的发现阶段协商版本，以及拒绝未声明的交互式输入。 `stdio_uses_approved_argv_and_closes_process_tree` 验证特殊字符、最小环境、非法目录、进程清理和 stderr 限额。 `catalog_lists_tools_resources_and_prompts` 验证分页限额、快照、能力缺失、两种协议的通知订阅、通知重新加载和落后重取。 `mcp_preserves_tool_results_and_reports_failures` 验证文字、图片、结构化结果、显式工具失败、UTF-8 边界和限额。 `connection_revision_prevents_stale_calls` 验证共享连接、取消隔离、服务停用、连接重新配置、不确定结果不重发及局部故障隔离。 `diagnostics_do_not_expose_credentials` 捕获日志与公共错误。`approval_digest_tracks_configuration` 验证命令、参数、环境、工作目录、URL、头名称、bundle 树摘要变化使摘要变化，名称、启用标志与头值变化不改变摘要。`close_runs_connections_concurrently_within_deadline` 用忽略终止信号的假子进程验证总耗时不超过期限并强制结束进程树。
- **完成条件**　`cargo test -p connectors --locked --test mcp` 通过。在 macOS、Windows 和 Linux 分别执行子进程正常退出与取消测试。记录结果和未测平台，测试只使用回环、临时文件和假凭据。

### T3 实现 MCPB 包预检、配置与发布交接

- **目的**　让用户在显式安装和启动前审阅可验证的包与运行配置。
- **前置**　T1 公共契约与官方 MCPB 静态格式基线，T2 的 stdio 配置构造器。核对 `master:apps/server/src/utils/mcp/dxt.ts`（`readDxt`、`inspectDxt`、`importDxt`、`removeMcpBundle`）和 `apps/server/src/utils/plugins/install.ts`（`skillZip`、`skillPath`）。区分官方当前格式与旧代码接受的内容。
- **文件**　修改 `crates/connectors/src/mcp_bundle.rs`，新增 `crates/connectors/tests/mcp_bundle.rs` 和 `crates/connectors/tests/fixtures/mcpb/`。经 T1 声明的 ZIP 检查依赖复用 workspace 生态，实际写入能力与装配由 `workspace`、`app` 负责。
- **接口**　实现 `McpBundle::{inspect,plan_install}`、`McpBundleInstallPlan::resolve_config` 与待发布、可用、待删除原生投影。公开计划给出归档、清单和完整树的 SHA-256 摘要、可执行相对路径和宿主需要的文件发布证据。
- **预检和计划**　用有界读取和取消验证 ZIP 中央目录、实际条目、类型、路径、名称冲突、清单及入口。按版本解析 0.1 至 0.4 静态包（`manifest_version` 与 `dxt_version` 同时存在须相等），先在原始字节尾部识别 `MCPB_SIG_V1`…`MCPB_SIG_END` 签名块得到 `McpBundleSignatureStatus`，再在含签名块的原始字节上解析 ZIP（不得截去签名块），分离不运行的预览与收集用户值后的计划。实现 `McpBundleRuntime::probe`（最小环境运行 `<path> --version`，5 秒，输出至多 256 字节）；`inspect` 与 `plan_install` 只读取已探测的运行时。两者是同步函数，由 `app` 在 `spawn_blocking` 中调用。验证平台覆盖、运行时、字段规则和占位符。用户确认后重验包摘要、运行时和已授权路径。命令、参数和环境各自输出为相应字段，无 shell 展开。
- **宿主交接**　明确 `workspace` 暂存与发布的私有权限、可执行位、标识复核和取消边界。测试使用内存发布证据代替真实文件。由宿主装配任务验收带设置修订的待发布登记、实际发布、启用授权、损坏恢复与关闭后删除；删除失败保留待删除记录。外部工具由 T2 统一管理。
- **测试**　`mcp_bundle.rs` 的 `static_mcpb_manifests_preview_without_execution` 检查 Node、Python、二进制、多平台、0.1 至 0.4 各版本（含 `dxt_version`）以及 0.4 的不支持运行方式。`mcpb_signature_block_is_reported_without_trust` 用官方 `mcpb sign` 生成的样本（EOCD 注释长度已调整）与追加未调整的样本，断言 `Unsigned`、`PresentUnverified`、`Malformed` 三种状态，且签名块存在时 ZIP 仍可解析。 `manifest_values_expand_to_bounded_stdio_configuration` 验证平台覆盖、表单默认和必填、变量、多选 argv、Windows `.exe`、秘密字段与运行时状态。 `mcpb_rejects_malformed_unsafe_and_oversized_archives` 验证 CRC、链接、大小写及目录冲突、越界、清单/压缩限额和取消。 `install_plan_checks_confirmed_digest_and_publication_identity` 验证变更包、错误目录身份、摘要、入口或权限证据时无法组装可运行配置，并覆盖清单相同但普通文件或执行位变化的包。 `pending_bundle_records_round_trip` 验证新格式各安装状态和未知字段存续。
- **完成条件**　`cargo test -p connectors --locked --test mcp_bundle` 通过。包预检及参数展开以生成的合成 ZIP 和发布的公开清单示例验收。实际平台权限、包发布失败和删除恢复纳入宿主实测。

### T4 实现 A2A 远端团队客户端

- **目的**　提供可继续、可查询、可取消的远程团队委派。
- **前置**　共享请求上下文与错误映射可用。读取 `master:packages/teamScaffold/src/a2a.ts` 的 Card 客户端、`master:apps/server/src/agent/teams/remote.ts` 的远端投影和断流处理、`master:apps/server/src/agent/tools/subAgent.ts` 的工具参数和远端分派、`master:apps/server/src/routes/agents/connect.ts` 的验证保存流程。记录 `master` 提交及 `@a2a-js/sdk` 1.2.0 的锁文件来源。
- **文件**　实现 `crates/connectors/src/a2a.rs` 和 `crates/connectors/tests/a2a.rs`，夹具放入 `crates/connectors/tests/fixtures/a2a/card.json`、`jsonrpc.sse`、`rest.sse` 与 `direct-message.json`，分别固定 Card、两种事件流及普通回复。由共享契约任务声明公开类型和依赖，由应用装配任务实现设置与工具适配。
- **协议验证**　用本地 HTTP 假端点分别回放 v1.0 JSON-RPC 和 REST。固定 Card 绝对 URL、协议头、绑定顺序、租户、接口来源授权、Bearer 同源和禁止重定向。请求侧用 `a2a-lf` 类型序列化。Card 由连接器自己的受限 HTTP 客户端按原样获取，运行使用 `connectors` 自己实现的 `BoundedA2aTransport`（实现公开的 `a2a_client::Transport`；SDK 的 `wire` 模块私有，两种绑定的线格式自行构造），注入禁止重定向、禁用系统代理和不自动重试的 `reqwest::Client`。单次响应与 SSE 单事件解压后限 8 MiB，超限停止读取，按规格的断流规则查询一次 `GetTask`，不重发消息。用 SDK 的 `JsonRpcTransport` / `RestTransport` 对同一假端点的请求作为线格式对照夹具。
- **运行实现**　为 `connect` 应用最多 20 秒的 Card 验证预算并生成安全摘要；为 `run` 实现单次提交、流与普通回复共用投影、续接 ID 验证、产物替换与追加，以及唯一终态。保留状态快照的身份和终态；中间进度允许在观察落后时合并。断流与取消的独立 15 秒收尾只查询或取消同一任务，统计请求次数证明用户消息没有重发。稳定错误码和结构化日志使用模块规格。
- **验收**　`cargo test -p connectors --locked --test a2a` 通过以下测试。真实远端和系统账户不参与自动化。
  - `resolves_exact_card_and_selects_jsonrpc_or_rest` 覆盖 URL 精确读取、两种绑定、Card 顺序、租户、流与普通回复和不支持的接口。
  - `rejects_redirects_and_cross_origin_bearer` 覆盖 Card 与接口重定向、HTTP(S) URL 验证、未经授权的跨源候选、已批准接口仍不收 Card 凭据、Card 超过 2 MiB 和日志脱敏。
  - `projects_direct_reply_and_streamed_task` 覆盖直接回复、最新快照、状态消息、追加产物、有界 UTF-16 结果、二进制附件元信息及输出顺序。
  - `continues_same_task_after_input_and_rejects_mismatched_ids` 覆盖补充输入、等待认证、原任务与上下文 ID、错配拒绝和仅有上下文 ID 时的串行准入。每轮都有独立用户消息 ID。
  - `checks_known_task_after_disconnect_without_resending` 覆盖查询到各终态、远端仍忙、查询超时、无任务 ID 和结果未知。
  - `requires_remote_confirmation_before_reporting_cancelled` 覆盖发送前取消、发送后取消时有无 ID、确认或拒绝、独立期限、截止后迟到结果及只发布一次终态。
  - `rejects_oversized_response_and_event` 覆盖解压后超过 8 MiB 的单次响应和单个 SSE 事件、压缩炸弹、已知与未知任务 ID 两种后续、仅一次 `GetTask` 和用户消息只发送一次。
  - 应用集成验收另覆存储与列表摘要、同名冲突、启停与移除、迟到结果、连接修订、会话作用域、远端任务结果顺序和本地用量不变。

### T5 浏览器工具与实时画面

- **目的**　用一个有界浏览器运行时同时支持 Agent 操作和用户在原生画面上的人工输入。
- **前置**　T1 公开契约与依赖，`RequestContext`、`ConnectorError` 和已确认的 Chromium/CDP 原型。用 `git show master:<路径>` 读取规格列出的 `browser/src/{protocol,index,host}.ts`、`browserPanel.vue`、`routes/browser/{input,stream}.ts` 与临时会话宿主。
- **文件**　修改 `crates/connectors/src/browser.rs` 的 `BrowserClient` 与私有运行时。创建 `crates/connectors/tests/browser.rs`、`crates/connectors/tests/fixtures/browser/index.html`、`crates/connectors/tests/fixtures/browser/frame.html`，分别覆盖运行时契约、交互页面与 iframe。公共声明、crate 根、依赖和锁文件由 T1 负责。
- **接口**　实现规格的 `BrowserClient::{new,execute,input,subscribe,close_owner,shutdown}` 与 `BrowserEvents::next`。接受 `app` 已绑定的所有者 ID、私有临时资料根和请求上下文，返回版本化状态及受限的帧；原型内部伪 CDP 与真 CDP 使用同一状态机。后续 `app` 绑定项目或临时对话并对 UI 暴露只读画面与人工输入句柄。
- **步骤**
  1. 在 `browser.rs` 解析绝对程序路径或依既定平台顺序发现，用 `process-wrap` 为每个所有者启动一个 Chromium 子进程（工作区私有临时根下以 0700 原子创建的资料目录、`--remote-debugging-port=0`），从 `DevToolsActivePort` 读取回环端口，再用 `chromiumoxide::Browser::connect_with_config` 并设 `ignore_https_errors: false` 接管 CDP 通道；同时存在的进程至多 4 个，超出返回 `connectors.browser_busy`；进程内每个会话一个隔离上下文，测试探测和关闭失败。
  2. 在 `browser.rs` 实现作用域查找、有界串行队列、导航请求拦截、规格中的动作、分页与引用失效。用 `Browser::event_listener::<EventTargetCreated>()` 在弹出页目标创建时立即安装 `Fetch` 检查，不等待标签页轮询。真实 CDP 使用浏览器生成的页面及无障碍树，所有外部参数走同一校验。
  3. 在 `browser.rs` 实现人工输入世代、释放路径、活动页订阅和 JPEG 发布。采集与流量控制先于 UI，稳定状态与终态从订阅恢复。
  4. 在 `browser.rs` 接入启动、关闭、取消及断开日志，按规格记录会话 ID、阶段、耗时、稳定码与缓冲计数。错误及会话状态映射到 `error.connectors.*` 与 `state.connectors.browser.*`，不生成界面文案。
- **要点**　复用进程仍须隔离资料和会话。常规 Agent 轮次完成保留会话，所有者关闭或已派发操作取消的清理不同。保证人工输入没有跨导航或跨标签残留，慢订阅者只接最新有效帧。脚本执行与任意 CDP 命令没有公开入口。页面和实时画面采用有界读取，帧不落盘。
- **测试**　`browser.rs` 验证跨所有者访问、动作字段错误、UTF-16 分页、输出上限、引用世代、队列饱和时释放、视口变化后丢弃旧帧、暂停重订阅、慢消费者、已派发取消、排队取消和临时所有者退出。`tls_errors_fail_navigation` 用自签名证书的回环 HTTPS 服务验证导航失败为 `connectors.browser_navigation_failed`。`owners_use_separate_processes` 验证两个所有者的进程互相独立、一方被终止不影响另一方、第 5 个所有者得到 `connectors.browser_busy`。真实浏览器测试标为 `#[ignore]` 并使用本地页面验证禁用目标未发起顶层请求、导航历史、iframe、悬停与填充、弹窗与最后一页、截图和实时帧、退出无遗留受管进程。
- **完成条件**　`cargo test -p connectors --locked --test browser` 通过；分别在 macOS、Windows、Linux 安装受支持浏览器后运行 `cargo test -p connectors --locked --test browser -- --ignored`，记录浏览器版本和验收结果。

### T6 联网搜索与网页读取

- **目的**　迁移三个搜索服务及静态抓取，使应用能向 Agent 提供来源、正文与明确的截断状态。
- **前置**　T1 公共契约与依赖，`RequestContext`、`ConnectorError`。用 `git show master:<路径>` 读取两个工具的 `src/index.ts`、`build.ts` 与 `readme.md`；核对规格链接的三个服务。旧工具的输入限制、来源结构和静态正文行为用于固定本地样本。
- **文件**　修改 `crates/connectors/src/web.rs` 中的两类客户端操作。创建 `crates/connectors/tests/web.rs` 及 `crates/connectors/tests/fixtures/web/{duckduckgo.html,deepseek.json,tavily.json,article.html}`。服务响应记录移除查询、凭据、用户资料和真实业务地址。公开声明、crate 根、依赖和锁文件由 T1 负责。
- **接口**　实现规格的 `WebClient::{new,search,fetch}`，及 `SearchOptions` 和 `FetchOptions` 的验证与默认值；结果按规格提供受限文本和来源。设置变更交由 `app` 管理，通过替换客户端生效。私有测试传输与解析器共用生产校验状态。
- **步骤**
  1. 在 `web.rs` 实现 DuckDuckGo HTML 解析、DeepSeek Search JSON 与 Tavily basic JSON，设置各自固定端点、独立 Bearer 配置、严格的响应大小、取消和截止时间，保持来源顺序。DeepSeek 端点与字段是尚未全部核实的外部事实：实现前对照官方 Search API 文档核对路径、主机名、鉴权头与字段，把结果记入[模块待定问题](../modules/connectors.md#待定问题)，核对不一致时不得写入夹具。
  2. 在 `web.rs` 实现网页抓取的地址校验、每跳按已核验地址新建直连、禁用自动重试、拒绝重定向协议降级。`WebNetwork::Direct` 禁用代理并用 `reqwest` 的 `connector_layer` 包装 `Connected` 的 `HttpInfo` 校验实际对端；`WebNetwork::SystemProxy` 使用系统代理，只校验字面 IP 与主机名（规格列出的后缀与单标签规则）。连接读取上限基于解压后字节数。
  2a. 在 `web.rs` 实现 `WebClient::download`（`DownloadLimits`：`max_bytes`、`https_only`、`accept`；最多 5 次重定向、每跳重复校验、`Content-Length` 与流式累计限额）和 `WebClient::request`（`HttpPolicy` 的主机列表逐跳核对、重定向出列表即失败、响应与请求体限额、目标须为公网地址）。两者与 `fetch` 共用地址校验与 `network` 设置。
  3. 在 `web.rs` 按响应编码增量解码，做静态纯文本抽取和 UTF-16 截断。将最终 URL、真实 HTTP 状态和截断标记交给应用。
  4. 在 `web.rs` 加入安全的阶段日志、稳定码映射与资源上限检测。应用映射 `error.connectors.*` 和截断标记，无业务文案进入 crate。
- **要点**　DeepSeek 128 Unicode 字符限制先于网络；禁自动切换和重发付费搜索。区分挑战页、缺失结果结构与有效空列表。抓取使用已验证公网地址直接连接，连接池与环境代理不能替换目标。抓取最终 4xx/5xx 可包含可读正文；搜索保留规格映射的认证、额度和限流错误，其余失败按后端状态和响应类别映射。
- **测试**　`web.rs` 测三个后端使用各自固定请求和鉴权、响应整形、未知字段、条数限制、日期和空结果、挑战、取消及限流；测试首地址及重定向拒绝非公网、验证后解析变化不改写连接目标、`direct` 模式系统代理不接收请求、`system_proxy` 模式请求经假代理出站且字面 IP 与主机名规则生效、`download` 的限额与 `https_only`、`request` 的主机列表与重定向出列表、拒绝 HTTPS 降级、不同编码、静态抽取快照、压缩体积限制、多字节字符落在字节上限与 UTF-16 截断。日志采样确认没有输入词、URL、正文或密钥。
- **完成条件**　`cargo test -p connectors --locked --test web` 通过。使用本地 HTTP 与受控证书的 HTTPS 夹具在三个目标平台验证相同的 DNS、TLS 与取消行为，真实服务抽样与 DuckDuckGo 页面结构验证由有权限环境另行记录。

### T7 应用装配与无界面验收

装配分为 [remediation 施工单](remediation.md) 的 `APP-1`（脚手架，唯一编辑 `app.rs`、`contracts.rs`、`adapters.rs` 与 `crates/app/Cargo.toml`）、`APP-7`、`APP-8`、`APP-9`，各自只拥有 `crates/app/src/adapters/<port>.rs` 下列出的文件。本节不再编辑 `app.rs`、`contracts.rs`。

- **前置**　T1–T6；`workspace` 的 `stage_executable_archive`、`inspect_executable_archive`、`SettingsStore::revision` 与 `set_if`、私有临时根（接口见 [workspace 规格](../modules/workspace.md)，测试命令 `cargo test -p workspace --locked --lib archive`）；`agent` 的按运行 `ToolProvider`、`ModelResolver`、远程团队端口（见 [agent 规格](../modules/agent.md)）；`app` 的运行时桥接与任务中心（`APP-2`、[app 施工单](app.md#i1-接入应用任务与审批)）。
- **目的**　将四类客户端装配进桌面进程，保证设置、授权、工具发布与项目生命周期归属一致。
- **文件**　创建 `crates/app/src/adapters/{connector_settings,connector_approvals,connector_tools,remote_team,browser_view,plugin_http,legacy_import}.rs` 与 `crates/app/tests/connectors_integration.rs`。共享文件由脚手架任务预先声明。
- **接口**　`AppHandle` 按 [宿主装配契约](../modules/connectors.md#宿主装配契约)公开设置读取、设置更新与操作入口。`connector_tools.rs` 实现 `agent` 的 `ToolProvider` 连接器部分并生成 `mcp_` 工具名，`remote_team.rs` 实现远程团队端口，`plugin_http.rs` 用 `WebClient::request` 实现插件 HTTP 宿主能力。
- **步骤**　先装配版本化设置和安全投影，再将持久授权（按配置摘要）、凭据（`with_secret_header`）和连接修订注入对应客户端。将客户端输出变成 Agent 内容或面向视图的状态。按规格为受影响连接关闭派发，设置发布成功后原子切换注册表。磁盘冲突时重读设置再打开派发。已有连接只用于收尾。应用退出停止新派发，取消会话，回收由应用启动的进程。项目切换时对旧项目的浏览器所有者调用 `close_owner`。全程使用当前项目、运行和连接修订重新核对延迟回传。
- **注意事项**　应用启动、设置列表和本地描述注册不连网、不启动进程。MCP 实际目录数据按规格在获准运行中获取。独立试连接即用即关；只在具有当前授权的运行或显式用户操作中创建客户端会话。`inspect` 与 `plan_install` 在 `spawn_blocking` 中调用。MCPB 文件发布在设置引用前完成，卸载按包任务的恢复顺序执行。审批和任务复用既有本地化，协议错误透传已清理的码，不重复记录原因。成功激活、禁用、关闭记录 `info`，孤立的连接降级记录 `warn`，用户级失败在宿主处理处记录 `error`。日志只含本地 ID、计数和耗时。
- **测试与完成条件**　`cargo test -p app --locked --test connectors_integration` 退出 0。覆盖 `starts_offline_with_inert_legacy_settings`、`rejects_stale_configuration_and_approval`、`persists_grant_by_digest_and_invalidates_on_change`、`blocks_dispatch_during_settings_publish_and_conflict`、`registers_only_authorized_current_revision_tools`、`projects_agent_results_without_credentials`、`closes_project_scoped_browser_on_switch`、`revokes_browser_view_before_delivering_queued_frames`、`stops_tool_dispatch_on_unknown_remote_result`、`round_trips_opaque_settings_without_connecting`、`imports_legacy_settings_with_report`。使用假服务和临时设置验证一个服务失败不会注销健康服务。已有保存链路测试必须通过。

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
