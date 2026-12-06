# `connectors`

本规格定义原生桌面的 MCP、A2A、浏览器、网页搜索和抓取能力，以及 `app` 装配这些能力时使用的数据和接口。验收按[施工单](../tasks/connectors.md)执行。

## 职责

`connectors` 管理出站协议、连接和操作生命周期，接收已授权的请求并返回类型化结果。`app` 持有设置、凭据、项目作用域与审批状态，并注册 Agent 工具。`workspace` 发布设置、包和用户授权保存的文件。原生视图经 `app` 订阅状态及转交用户输入。

## master 参考

核对基准为 `master` 的 `c37a11f8bb07708d879f1ca047214c5e2fe5ba65`。用 `git show <提交>:<路径>` 核查。下表的旧版行为用于盘点功能。原生配置和协议按本规格验收。

| 路径与符号 | 旧版行为 | 原生去向 |
|---|---|---|
| `packages/mcp/src/client.ts` 的 `mcpServerSchema`、`connectMcpServer`；`apps/server/src/utils/mcp/servers.ts` 的 `importMcpServers`、`testMcpServer`、`setMcpServerEnabled`、`createMcpAgentTools` | 设置管理、批量导入、试连、连接缓存和 Agent 工具 | MCP 原生设置和出站客户端。旧 `sse` 传输不迁移：`rmcp` 没有独立的 HTTP+SSE 客户端传输，MCP 规范以 Streamable HTTP 取代它。导入时跳过并报告这类条目 |
| `apps/server/src/utils/mcp/dxt.ts` 的 `inspectDxt`、`importDxt`、`removeMcpBundle` | 检查包、填写选项、安装和移除 | 标准 MCPB 本地安装生命周期 |
| `packages/mcp/src/index.ts`、`packages/mcp/src/stdio.ts`；`apps/server/src/utils/mcp/{runtime,control,operations,resources,tools}.ts` | 对外提供 Openflow MCP 服务、控制通道和 stdio 桥 | 桌面内部业务由 `app` 提供。入站服务与桥按[迁移边界](../AGENTS.md#硬性约束)退出 |
| `apps/server/src/routes/agents/connect.ts`；`apps/server/src/utils/teams/index.ts` 的 `RemoteTeam`；`apps/server/src/agent/teams/remote.ts` 的 `runRemoteTeam`；`packages/teamScaffold/src/a2a.ts` 的 `createTeamA2aClient` | 远程团队设置、Agent Card、JSON-RPC / REST、流、产物、补充输入、断流查询及取消 | 出站 A2A v1 与远程团队适配 |
| `apps/server/src/agent/a2a/{index,settings}.ts` 的 `createA2aRouter` 及入站设置 | 按团队发布 Agent Card 及入站任务 | 按[迁移边界](../AGENTS.md#硬性约束)退出 |
| `packages/tools/browser/src/{protocol,host,client}.ts` 的 `createBrowserRuntime`；`browserPanel.vue`；`apps/server/src/utils/singleAgent/index.ts` 的 `getBrowserScope`、`assertWorkspaceBrowserAccess` | 浏览器工具、分页、标签页、会话隔离和实时用户接管 | CDP 客户端和原生画面、输入契约 |
| `packages/tools/webSearch/src/index.ts` 的 `searchSchema` 和三个适配分支；`packages/tools/webFetch/src/index.ts` 的工具参数、重定向和正文处理 | 查询、结构化来源和静态正文抓取 | 原生搜索适配和只读 HTTP 抓取。旧版把 DNS 与代理交给运行时并明确不做内网隔离，原生版默认直连并只允许公网地址，这是有意改变，理由见[网页读取](#网页读取)。`web_fetch.network = system_proxy` 兼容系统代理与 Fake-IP |
| `apps/server/src/utils/conf/index.ts`、`apps/server/src/utils/plugins/tools.ts` 的 `getToolConfig` | `mcpServers`、`mcpBundles`、`remoteConnections`、`a2a`、`toolConfigs` 根键与 JS 工具安装状态 | 原生 `connectors` 子树。旧键由设置层原样保留，既有数据中的命令和凭据不会激活原生会话。`app` 按[旧连接器设置导入](app.md#旧连接器设置导入)一次性转换 |
| `apps/server/src/routes/workspaces/clone.ts`、`apps/server/src/utils/workspace/{download,chatImages}.ts` 的 `downloadPublicFile`、`remoteAddress`、`importImage` | 项目包（HTTPS，512 MB，300 秒）与聊天图片（20 MB，30 秒）的公网下载、最多 5 次重定向、保留原主机名的已验证地址直连。旧版对 `198.18.0.0/15` 的解析结果改用固定第三方 DoH 查询 | `WebClient::download`。丢弃固定第三方 DoH：它把每个下载主机名发给固定的外部解析器，由 `system_proxy` 模式取代 |

## 边界（不做什么）

- 不提供不受限的 HTTP 出口。HTTP 出站只有四类：搜索服务的固定官方地址、`WebClient::fetch` 的只读网页、`WebClient::download` 的受限下载，以及 `WebClient::request` 限定在插件清单声明主机内的插件请求。除此之外 `app` 与其他模块不经本模块发起 HTTP。
- 不迁移入站 MCP / A2A 服务、控制通道和 stdio 桥。
- 不持有或渲染浏览器画面。`connectors` 只产生帧、状态和输入结果，视图、暂停和转发由 `app` 与 `ui` 负责。
- 不持久化浏览器数据、搜索正文或远端附件。只有设置和 MCPB 安装记录落盘。
- 不注册 Agent 工具。工具名称、参数、描述和结果投影由 `app` 完成。

## 允许的依赖

内部依赖为 `types` 和 `logging`。MCP 用 `rmcp`，A2A v1 用 `a2a-client-lf`，浏览器用 `chromiumoxide`，网页能力复用 `reqwest` 和有界静态正文提取。使用 [迁移计划中的依赖与平台验收规则](../MIGRATION_PLAN.md#3-模块迁移与依赖选型)。客户端在首次使用时启动，配置或网络失效只影响对应能力。应用启动、项目打开、编辑和保存均可离线完成。

第三方依赖：

| crate | 用途 | 说明 |
|---|---|---|
| `rmcp` | MCP stdio 与 Streamable HTTP 出站 | 关闭默认 server 功能，只启用客户端和两种传输 |
| `a2a-client-lf` | A2A v1 JSON-RPC 与 REST | 复用其两种绑定和传输 |
| `a2a-lf` | A2A 协议类型 | `a2a-client-lf` 的公开签名引用这些类型，必须直接声明才能命名 |
| `chromiumoxide` | CDP 客户端 | 只支持 TCP；子进程由 `connectors` 启动和回收 |
| `reqwest` | 搜索、Card 与网页抓取 | 与 rmcp、A2A 共用 0.13 |
| `scraper` | 静态 HTML 抽取 | 不执行页面脚本 |
| `zip` | MCPB 归档读取 | 复用 workspace 的压缩策略 |
| `sha2`、`hex` | 包摘要与工具名摘要 | |
| `process-wrap` | Chromium 子进程树清理 | Windows 与 Unix 同一入口 |
| `serde`、`serde_json`、`thiserror`、`tokio`、`uuid`、`url`、`mime`、`encoding_rs`、`bytes`、`http`、`futures`、`tower`、`hyper-util` | 运行时、序列化与传输适配 | `tower` 与 `hyper-util` 用于抓取的 connector layer 和实际对端校验 |

## 设计

入口在异步运行时工作，锁只覆盖本地状态变更。网络、子进程和回调在锁外运行。持有句柄不转移授权。至迟在派发前再次检查项目、操作和连接修订。配置变更开始保存前，`app` 暂停受影响连接的新派发，并使其待处理审批失效。保存成功后原子替换配置与注册信息，再恢复派发。普通写入失败保留旧版本，外部写入冲突先重读并校验，再开放派发。重读失败时受影响的连接保持暂停，等待有效刷新。撤权、项目切换和退出先关闭相关准入，再取消进行中的操作和回收连接。收尾只使用原连接及授权范围，禁止重放。取消本地等待与远端已取消是两个状态。日志使用操作 ID、耗时、大小、计数和状态，原始消息、请求头、凭据、截图、完整地址和用户路径在所有级别都省略。界面文案使用错误码、操作和状态映射。

### 原生设置与权限

`settings.json` 的 `connectors` 子树为对象，`version` 固定为整数 1。独立业务分别占 `mcp`、`a2a`、`browser`、`web_search` 和 `web_fetch`。缺失子树等同空配置，缺失分节用同节所列默认值。存在但损坏、未知版本或无法校验的子树产生设置错误并保留原值。可读取版本的未知字段在写回时保留。批量导入全量验证后由 `app` 用一次 `SettingsStore::set` 更新根键，源文件不变。编辑和刷新经宿主设置队列串行化。在队列内比较调用方观察到的设置修订，再将同一份快照交给 `SettingsStore::set` 检查磁盘修订并保存。任一比较失败均保留磁盘内容并要求调用方先重取。配置实体的标识与展示名分开。连接修订在每次装配由宿主重新分配，不跨进程比较。凭据以明文保存在 `settings.json` 的 `connectors` 子树，文件由 `workspace` 以 0600 写入；`app` 读取后以 `logging::Secret` 交给客户端，常规投影只返回是否配置。该文件不加密，访问控制依赖操作系统用户目录权限。进程启动与非回环明文 HTTP 的授权按[持久授权](#持久授权)保存，同时绑定当前进程内连接修订作为附加核对。

### 持久授权

用户对进程启动或非回环明文 HTTP 的授权保存在 `connectors.grants`，重启后仍有效。授权键为配置摘要 `SHA-256(规范化传输配置 ‖ bundle 树摘要)`，配置变化使授权自动失效，不依赖进程内修订。摘要由 `McpServerRecord::approval_digest(&self, bundle_tree: Option<&McpBundleTreeDigest>) -> ApprovalDigest` 计算：

| 部分 | 编码 |
|---|---|
| 传输标签 | 1 字节：`0` 为 stdio，`1` 为 Streamable HTTP |
| stdio | `command`、`args`（先写项数）、`env`（按名称字节序，名称与值）、`cwd`（缺省为空串） |
| HTTP | `url`、请求头名称（按字节序排序，只含名称，不含值） |
| bundle 树摘要 | 1 字节存在标记，存在时接 32 字节摘要 |

字符串一律写 32 位大端字节长度加 UTF-8 字节。服务名称与启用标志不入摘要，改名和启停不使授权失效。HTTP 头值不入摘要，轮换令牌不扩大授权范围，改动目标地址或头名称则使其失效。摘要不覆盖非 MCPB 的外部可执行文件内容：被授权命令指向的文件被替换后授权仍有效，只有 MCPB 包经树摘要覆盖包内文件。

授权记录的类型 `ConnectorGrant`、审批请求 `ApprovalRequest` 与 `PendingApproval` 由 [app](app.md#连接器授权与审批) 定义。`connectors` 不读取也不保存授权，`app` 在派发前比较记录摘要与当前配置摘要，并继续核对连接修订。设置被外部改写时摘要随之变化，旧授权不会跨到新配置。

### MCP 客户端

`McpClient` 按应用登记的服务 ID 与连接修订复用连接。进程启动、配置变更和审批由 `app` 授权，读取本地配置或已缓存的目录不启动进程，也不访问网络。Agent 准备本轮工具快照时，可为启用且已获当前修订授权的服务初始化连接并加载目录。无授权的服务保持待授权状态。实际调用前由 `app` 核对当前服务仍已启用、工具注册与连接修订仍有效。创建、编辑、启用、停用和移除按设置修订提交。测试连接使用当前草稿的独立短会话，完成后释放，不发布到运行中的工具目录。

`rmcp` 负责 stdio 和 Streamable HTTP 的协商、请求、结果、取消和通知。Streamable HTTP 按同一个明确配置的端点工作。验收 SDK 的 2026-07-28 无状态与 2025-11-25 有状态 Streamable HTTP。协议版本探测仅在建立连接和读取服务能力时进行。2026-07-28 版本的工具路由头由 SDK 按协议验证和生成，禁止从自定义头覆盖 `Mcp-Method`、`Mcp-Name` 和 `Mcp-Param-*`。不声明采样、请求输入或根目录能力，收到此类服务端请求或需要此类输入的多轮响应时报不支持，并停止本次操作。JSON 和协议内 SSE 响应均可用。HTTP 端点只接受 HTTP(S)，禁止 URL 用户信息及 fragment。自定义请求头由宿主解析为内存 Secret，拒绝覆盖协议及传输控制头。连接失败不尝试其他 URL、传输或凭据。连接只通过 `McpConnectConfig::with_secret_header` 取得请求头值，见[凭据模型](#凭据模型)。拒绝所有重定向，确保原授权绑定的完整 URL 与实际端点一致。非回环 HTTP 必须经过显式授权，并且不允许发送认证头或其他敏感头。固定请求头认证用于旧功能对等。远端需要未配置的交互式认证时返回可配置的鉴权错误。 [MCP 标准传输](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports) · [rmcp 传输说明](https://github.com/modelcontextprotocol/rust-sdk#transports)

stdio 直接启动已解析、授权的可执行文件，分别传 argv、工作目录与显式环境。宿主按操作系统提供最小必需的父进程环境，其他变量由用户配置。工作目录必须是有效的绝对路径。连接器不经 shell 解释参数，不从发现结果、提示、资源或 Agent 输出生成进程启动配置。使用可中止的宿主子进程句柄清理子进程树，Windows 与 Unix 分别验证。启动授权绑定命令、参数、环境、工作目录及适用的包标识和摘要。转义展示参数并隐藏凭据后，`app` 才允许有权限的本地用户确认。

连接与首次工具目录的各自上限 15 秒，工具调用上限 30 分钟，其他只读协议请求上限 15 秒，均受 `RequestContext` 更早的 deadline 和取消约束。HTTP 会话结束在适用时最多等待 1 秒再释放传输。并发首次连接共享同一个在途连接，取消一个等待者不关闭其他等待者仍需的连接。保存、撤销权限、停用、移除和关闭应用时，先使调用句柄失效，再关闭对应传输。`McpClient::close` 并发关闭全部连接，总期限取 `RequestContext` 的期限与 5 秒中较早者；期限到达时仍未退出的子进程树被强制结束，调用仍返回成功并记录 `warn`。`disconnect` 受同一期限约束。断线仅可在下次新操作重新建立连接，传输尚未开始写出调用时，取消与超时返回对应错误。调用一旦可能写出，断线、取消或超时且缺少确定结果时返回结果未知，既有 MCP 取消通知只代表已请求取消。SDK 连接重试不得重发已开始写出的工具调用。一个服务故障独立呈现，其余服务及核心本地功能继续可用。

工具、资源、资源模板和提示按服务能力提供。目录逐页请求，保持远端顺序，检测重复游标、同一目录内重复标识和超限。默认最多 32 页、10,000 项及累计 8 MiB 解码结果，每条协议消息在 JSON 解析前限制 8 MiB。stdio 按完整行计，HTTP JSON 按解压后文档计，SSE 按解压后单个事件计。持续存在的 SSE 流没有累计消息体大小限制，按请求期限、事件限额和有界队列回收资源。新增的单次 8 MiB 内容限额适用于文字、二进制和结构化回复总和。服务器支持目录变更且协议为 2026-07-28 时，用 SDK 的 `subscriptions/listen` 订阅相应类别。2025-11-25 沿用协商后的通知；不支持所需通知时，刷新只在下次 Agent 运行启动或用户手动刷新时发生。通知使对应缓存失效，资源通知同时使资源模板目录失效。重新读取后发布新的应用目录。丢事件时由状态快照重建，禁用或修订变更不继续展示旧目录结果。资源 URI 和提示由协议返回给已发起调用方，没有模型上下文自动注入。

Agent 工具名由 `app` 生成并拥有，`McpTool` 不提供 `agent_name`。规则沿用 `mcp_` 前缀。将远端名称的非 ASCII 字母、数字、下划线替换为下划线，取前 32 字符，再附下划线及 `SHA-256(服务 UUID || NUL || 远端原始名称)` 的前 16 位小写十六进制。保留远端名称、标题、原描述与输入 Schema，输出 Schema 和注解可作为元数据展示。外部服务器提供的只读或幂等标记不能免除应用授权。目录加载失败时按服务发布诊断，并提供可向 Agent 报告失败的同命名空间诊断工具。不会因单服务失败清空其他工具。

工具结果保留内容顺序、结构化输出、工具报告错误标记与经过限制的附件。Agent 适配保留文本和图像，其他可序列化条目表示为 JSON 文本。没有普通内容时，用结构化输出作为文本。模型可见累计文本保留 UTF-8 字符边界的 50 KiB 头部，并带结构化省略字节数供宿主说明。外部工具明确返回的错误转为工具失败，不当成功记录。独立协议和传输错误映射为稳定错误码。未经审阅的外部信息不会参与进程、网络或文件授权。

| 核心公开接口 | 契约 |
|---|---|
| `McpClient::connect(&self, config: McpConnectConfig, context: &RequestContext) -> Result<McpConnection, ConnectorError>` | 为已授权的有效配置获取连接。无效、鉴权失败、超时、取消或进程启动失败返回对应错误。 |
| `McpClient::test(&self, config: McpConnectConfig, context: &RequestContext) -> Result<McpTestReport, ConnectorError>` | 独立会话发现服务名称与工具摘要并收尾。配置可来自已确认的草稿。返回加载错误，不覆盖常驻目录。 |
| `McpClient::disconnect(&self, server: McpServerId, context: &RequestContext) -> Result<(), ConnectorError>` 和 `McpClient::close(&self, context: &RequestContext) -> Result<(), ConnectorError>` | 立即撤销连接句柄的使用资格，再在期限内清理。`close` 并发关闭所有连接，期限为上下文期限与 5 秒中较早者，超时后强制结束进程树。单服务断开对重复调用幂等。 |
| `McpConnection::list_tools(&self, context: &RequestContext) -> Result<Vec<McpTool>, ConnectorError>` 和 `McpConnection::call_tool(&self, name: &str, arguments: serde_json::Value, context: &RequestContext) -> Result<McpToolResult, ConnectorError>` | 分页读取工具描述及 Schema。调用参数必须是 JSON 对象。服务修订失效、能力缺失、结果过大或调用结果未知分别有稳定错误。 |
| `McpConnection::list_resources(&self, context: &RequestContext) -> Result<Vec<McpResource>, ConnectorError>`、`list_resource_templates(&self, context: &RequestContext) -> Result<Vec<McpResourceTemplate>, ConnectorError>` 和 `read_resource(&self, uri: &str, context: &RequestContext) -> Result<Vec<McpResourceContent>, ConnectorError>` | 保留资源值、URI 与 MIME，按对应协议能力读取。能力缺失、协议错误和取消分别返回。 |
| `McpConnection::list_prompts(&self, context: &RequestContext) -> Result<Vec<McpPrompt>, ConnectorError>` 和 `get_prompt(&self, name: &str, arguments: BTreeMap<String, String>, context: &RequestContext) -> Result<McpPromptResult, ConnectorError>` | 读取提示定义或显式展开后消息，由调用方决定是否使用。 |
| `McpConnection::observe(&self) -> McpObservation`，`McpObservation::next(&mut self, context: &RequestContext) -> Result<Option<McpEvent>, ConnectorError>` | 以同一边界取得状态和事件游标。输出状态变化、目录失效、一次必须重取快照的通知。流结束返回 `None`。 |
| `McpServerDraft::parse_import(source: &[u8]) -> Result<McpImportOutcome, ConnectorError>` | 接收面向当前产品的 JSON 粘贴或文件，不读取磁盘、不连接。支持常见 `{ "mcpServers": { "name": { … } } }` 交换形状、配置数组和单对象，仅归一化为两种现行传输。`sse` 条目被跳过并记入 `McpImportOutcome::skipped()`，其余条目照常导入；其他字段非法时整批无输出。全部条目都被跳过时返回空的 `drafts()`。 |
| `McpConnectConfig::with_secret_header(self, name: &str, value: Secret<String>) -> Result<Self, ConnectorError>` | 连接唯一的请求头值入口，名称按协议头规则校验，拒绝覆盖协议及传输控制头。 |
| `McpServerRecord::approval_digest(&self, bundle_tree: Option<&McpBundleTreeDigest>) -> ApprovalDigest` | 计算[持久授权](#持久授权)的配置摘要。 |

`McpClient::new() -> Result<McpClient, ConnectorError>` 创建空注册表及本地传输配置，首次使用前无网络或进程 I/O。表中的连接方法和目录、调用方法为 `async`，导入与观察注册为同步有界操作。公开类型的字段私有，以构建器和只读访问器公开。可扩展事件、传输和内容枚举以 `#[non_exhaustive]` 标注。

| 类型 | 公开数据 |
|---|---|
| `McpServerId`、`McpServerDraft`、`McpServerRecord` | UUID、新配置草稿、配置记录。草稿含 `name`、`enabled`、`transport`。记录另含 ID、可选 `bundle_id` 与未知字段。 |
| `McpTransport::Stdio`、`McpTransport::StreamableHttp` | stdio 命令、`args`、`env`、可选 `cwd` 或 HTTP `url`、`headers`。`headers` 是设置往返与编辑表单的形状，`Debug` 与对外投影不输出值；`McpConnectConfig::new` 只保留头名称，值由 `app` 逐个经 `with_secret_header` 注入。 |
| `McpImportOutcome`、`McpImportSkipped`、`ApprovalDigest` | 导入结果含 `drafts() -> &[McpServerDraft]` 和 `skipped() -> &[McpImportSkipped]`；被跳过项含条目序号、可选名称和原因 `McpImportSkipReason::UnsupportedTransport`。`ApprovalDigest` 是 32 字节摘要的新类型，提供十六进制文本与相等比较。 |
| `McpTestReport`、`McpTool`、`McpToolResult` | 测试报告含服务名和工具摘要。工具描述含原始名称、标题、描述、输入/输出 Schema 与注解。工具结果含内容有序列表、可选结构化 JSON 和 `is_error`。 |
| `McpResource`、`McpResourceTemplate`、`McpResourceContent`、`McpPrompt`、`McpPromptResult` | 保留名称、标题、描述、原始 URI 或 URI 模板、MIME 类型、文本/二进制内容，以及提示参数定义和角色消息。 |
| `McpObservation`、`McpStatus`、`McpEvent` | 观察持有初始快照与游标。状态包括停用、空闲、连接中、已连接、失败。事件包括 `StatusChanged`、`CatalogInvalidated`、`ResyncRequired`。错误携带稳定码，目录失效带资源/资源模板/提示/工具分类及当前连接修订。 |
| `McpConnectConfig`、`McpServerRecord` | `McpConnectConfig` 由 `app` 用 `new(server, revision, transport)` 构造，`with_executable`、`with_non_loopback_http_authorized` 和 `with_secret_header` 补充当次授权值。Bearer 令牌用 `Authorization` 头表达，没有单独入口。`McpServerRecord` 的 serde 形状与 `settings.json` 的 `connectors.mcp.servers` 一致，未知字段原样保留。 |

缺失 `mcp` 时服务和安装包列表默认空。

`connectors.mcp.servers` 保存 `McpServerRecord` 有序数组，`transport` 标签使用 `stdio`、`streamable_http`。每批导入为 1 至 128 条，集合总数上限 128，JSON 上限 1 MiB。键名形式以外层键作服务名称，未指定启用默认 `true`。导入不采信外部 ID。可兼容显式 `type` 或 `transport`、`http` 或 `streamable-http` 交换标签、`disabled` 反向标记及无传输时按 `url` 推断。互斥字段、未知操作字段和冲突的启停字段返回 `connectors.invalid_request`，整批不落盘。`sse` 交换传输的条目不属于非法输入：解析时跳过并在报告中列出，由 `app` 展示给用户，其余条目照常导入。名字剪掉空白后限 1–100 字符，命令、URL 和各参数/环境值上限 8192 字符，参数最多 256 项。环境/头字段名长度 1–256，分别校验合法形式，内容禁止 NUL。原生记录内未知字段按通用配置约定往返，不参与规范化或授权。

连接和请求生命周期按服务 UUID、请求 ID、传输类别、时长、结果码及计数记录。连接失败或断开是局部降级，仅首次状态切换记录 `warn`。进程 stderr 只做有界内部诊断，退出记录状态和退出码。秘密、查询串、进程 argv 与工作目录、远端返回、用户命名和原始错误均不进入日志。UI 以 `error.connectors.<suffix>` 和 `connectors.mcp.status.<status>` 本地化。能力不支持、授权失败、启动失败、过时配置、断线未确认及内容超限需要各自可区分。

#### 凭据模型

所有出站凭据都以 `logging::Secret` 在内存中传递：MCP 请求头值经 `with_secret_header`，A2A 令牌在 `A2aEndpoint`，搜索密钥在 `SearchProvider`。凭据在 `settings.json` 以明文保存，对外投影只返回是否配置，没有“引用已存凭据”的间接层。`McpConnectConfig`、`McpTransport`、`A2aEndpoint` 与 `SearchProvider` 的 `Debug` 和序列化到日志、错误及投影的路径都不输出值。

### MCPB 本地服务器包

支持 `.mcpb` 与旧后缀 `.dxt` 的 ZIP 静态 `node`、`python`、`binary` 包安装流程，按官方清单 0.1 至 0.4 的静态字段解析。`manifest_version` 与旧名 `dxt_version` 同时存在时必须相等，缺失两者拒绝。旧版接受 0.1、0.2、0.3，因此用户已有的包仍可安装。0.4 的 `uv` 类型要求宿主下载和安装依赖，报告明确的不支持类型。Node.js 与 Python 包使用用户配置的系统运行时和包内依赖。二进制必须在包内，Windows 按规范支持 `.exe`，Unix 仅恢复用户执行位。

运行时由用户在设置中指定可执行路径，版本由 `app` 在用户批准该路径后经 `McpBundleRuntime::probe(kind, path, context)` 探测。探测以最小环境运行 `<path> --version`，限 5 秒、输出至多 256 字节，结果连同可执行文件的大小与修改时间缓存，任一变化后重新探测。`inspect` 与 `plan_install` 只读取缓存的探测结果，缺失或不符合清单约束时报告运行时状态并提示配置，本身不启动进程。

包尾部可带官方签名块。`inspect` 先在原始字节尾部识别它，再解析 ZIP：块布局为 `MCPB_SIG_V1`、4 字节小端长度、DER 编码的 PKCS#7、`MCPB_SIG_END`，官方 `mcpb sign` 同时把块长度加进 ZIP 结束记录的注释长度。状态为 `McpBundleSignatureStatus::Unsigned`、`PresentUnverified { block_sha256 }`（整块字节的 SHA-256）或 `Malformed`（有标记但长度不一致或超过 1 MiB）。三种状态都不改变信任与授权，不做密码学校验，`Malformed` 按无签名处理并在预览中提示。ZIP 必须在含签名块的原始字节上解析，不得截去签名块：`zip` 9.9 在注释长度超出文件边界时返回错误，而保留签名块的文件能正常读取。包摘要与 50 MiB 上限都按原始字节计。 [MCPB 清单](https://github.com/modelcontextprotocol/mcpb/blob/main/MANIFEST.md)

用户选择本地包后，预检只读取文件清单与摘要，验证归档、版本、平台、运行时声明、入口和配置表达式，返回预览及表单字段。安装须提交同一摘要对应的包和用户确认的配置。清单 `display_name` 缺失时用 `name`。名称、版本、描述、作者和字段描述作为外来显示数据，不作为程序指令。声明的图标等非运行资源遵循同一包内路径约束，工具与提示的预告清单只作描述，实际工具由 MCP 发现。使用 `compatibility.platforms` 与 `compatibility.runtimes` 判断支持。包根 `manifest.json` 一份即可，正文 UTF-8，兼容 UTF-8 BOM。拒绝不支持的格式版本、损坏条目、重复名称、跨平台大小写歧义、文件与目录冲突、绝对路径、越界路径、ZIP 符号链接及非普通文件。

`inspect` 与 `plan_install` 是同步函数，对至多 50 MiB 的输入做解压、校验与摘要，`app` 必须在 `spawn_blocking` 中调用，并把取消令牌传入，函数在条目边界检查取消。渲染命令时，平台覆盖替换命令与参数数组、合并环境映射。展开 `${__dirname}`、`${HOME}`、`${DESKTOP}`、`${DOCUMENTS}`、`${DOWNLOADS}`、`${pathSeparator}`、`${/}` 及 `${user_config.KEY}`，目录由宿主提供。值默认、必填、有限数值范围和字段类型按声明验证，文件/目录字段由宿主验证选择授权。未填写的可选标量代为空字符串、可选多选代为空列表。多选值仅展开成独立的 argv 项，禁止嵌入另一项或环境值。所有替换均一次完成，不把用户输入继续解释为占位符或命令。敏感参数通过环境传递，命令名及 argv 不承载敏感字段。stdio 子进程以当前系统用户权限运行。启动审批展示这一权限及生效设置，归档校验不提供进程隔离。运行前重查选定的包入口、有效配置和授权，预检、安装与打开项目均无进程启动，运行时探测是用户批准后的独立操作。

压缩包上限 50 MiB，展开后 200 MiB，含目录的条目上限 20,000，根清单上限 1 MiB，声明配置项至多 128 个。检查压缩前后的大小、CRC、归档结构及每条实际读取长度，解析取消后释放资源。完整解包写入由 [workspace](workspace.md) 的 `stage_executable_archive` 执行：文件仅所有者可访问，只有 `executable_entries` 白名单内的普通文件带执行位。安装目录采用 `connector-mcpb/<bundle-uuid>/`，目录仅所有者访问、文件按最小权限发布，包名和入口名不能影响安装目的地。发布与运行前通过工作区验证完整文件树。树摘要使用归档与磁盘共用算法。每项含以斜杠分隔的 UTF-8 相对路径、文件字节的 32 字节 SHA-256 及一字节执行位标记（0 或 1）。按路径字节序排序，每项按 32 位大端路径字节长度、路径、文件摘要、执行位依次编码，再对拼接的字节计算 SHA-256。核对已发布目录身份、树摘要和允许执行的入口。包内依赖变更、替换目录或链接都阻止启动，单凭清单不变无法复用授权。

安装记录与服务 ID 一一关联。应用先保存未激活的安装记录与预期树摘要，再发布已验证目录，最后比较写保存发布目录身份和服务关联。发布前中断时，从用户重新确认的同摘要归档继续；发布后、提交关联前中断时，仅在目标仍为普通目录且完整文件树与预期摘要一致时补记发布目录身份。续装须重新取得用户提供的配置值。取消清理按显式确认的删除流程执行。设置冲突保留未完成记录和原设置，供用户恢复。删除要显式确认，先保存停用状态并使连接和在途授权失效，再等待退出，通过 `workspace` 删除已记录身份对应的包目录后才移除记录。删除失败保留停用记录和可重试状态。已确认删除且目录已不存在时，重试可完成设置清理。普通非安装包服务的移除只影响自身配置。包字段编辑复用服务 ID，形成新配置修订并要求重新授权；不同包可独立安装。

| 核心公开接口 | 契约 |
|---|---|
| `McpBundle::inspect(file_name: &str, bytes: &[u8], environment: &McpBundleEnvironment, context: &RequestContext) -> Result<McpBundlePreview, ConnectorError>` | 校验有界 ZIP 的目录、元数据和模板。返回包摘要、支持情况与用户表单；无磁盘或进程副作用。 |
| `McpBundle::plan_install(file_name: &str, bytes: &[u8], expected_digest: &McpBundleDigest, destination: &McpBundleDestination, values: &McpBundleValues, environment: &McpBundleEnvironment, context: &RequestContext) -> Result<McpBundleInstallPlan, ConnectorError>` | 校验摘要及收集值，返回经确认的归档证据、所需可执行条目、启动模板和配置。本函数准备发布所需值，无写入。 |
| `McpBundleTreeDigest::from_entries(entries: &[McpBundleTreeEntry]) -> Result<Self, ConnectorError>` | 输入相对路径、文件 SHA-256 和执行位，按同一算法计算归档和已发布目录的树摘要。拒绝冲突路径及超过安装上限的列表。 |
| `McpBundleInstallPlan::resolve_config(published: &McpBundlePublication) -> Result<McpServerDraft, ConnectorError>` | 宿主提供已发布且验证的目录身份、完整树摘要及入口；证据不匹配时拒绝组装服务。成功返回 stdio 配置，需用户运行授权后方可连接。 |

`inspect` 和 `plan_install` 为可取消后台操作。可扩展表单类型、兼容状态以 `#[non_exhaustive]` 标注，字段经构建器和访问器操作。输入与输出是内存值，生产与测试均不暴露文件句柄。

| 类型 | 公开数据 |
|---|---|
| `McpBundlePreview`、`McpBundleDigest` | 格式版本、包名、显示名、版本、描述、作者、平台与运行时要求、带类型的表单字段、可选包内图标路径、SHA-256 包摘要，以及 `signature() -> &McpBundleSignatureStatus`。 |
| `McpBundleSignatureStatus` | 非穷尽枚举：`Unsigned`、`PresentUnverified { block_sha256 }`、`Malformed`。预览、安装计划与 `McpBundleRecord` 都携带它。 |
| `McpBundleEnvironment`、`McpBundleValues`、`McpBundleDestination`、`McpBundleRuntime` | 宿主平台、已知 OS 用户目录、已探测运行时的类型、路径与版本（`McpBundleRuntime::probe` 的结果）、按字段键的用户输入和经授权的路径、目的地 UUID 与预期应用数据根内目录。 |
| `McpBundleInstallPlan`、`McpBundlePublication` | 计划公开校验过的归档摘要、清单摘要、预期完整树摘要和可执行的包内普通文件路径。发布证据公开包 ID、目录身份、目录及入口与完整树摘要。 |
| `McpBundleRecord` | `bundle_id`、`server_id`、`digest`、`manifest_digest`、`tree_digest`、`directory`、`directory_identity`（待发布时缺省）、`state`、`signature`（缺省为 `Unsigned`）、包名与版本。状态为待发布、可用、待删除，设置中不存计算出的绝对安装路径。 |

`connectors.mcp.bundles` 保存原生安装记录。`app` 持有用户输入、设置修订、授权和受确认的删除。`workspace` 负责解析后的 ZIP 文件发布、权限、可信身份及相对路径验证。T3 用内存工作区替身、实际临时目录和故障注入验收存储边界。

MCPB 记录任务 ID、包 UUID、大小、条目数、步骤、耗时与稳定码。任务阶段用 `connectors.mcpb.inspecting`、`connectors.mcpb.staging`、`connectors.mcpb.publishing`、`connectors.mcpb.removing` 供界面本地化。配置、包路径、可执行文件与用户输入不进入日志。安装或删除失败须区别损坏包、平台和运行时不支持、权限拒绝、摘要变化、设置冲突、目录损坏、取消与 I/O 失败。

| 专用错误码 | 触发条件 |
|---|---|
| `connectors.mcp_auth_required` | 已授权端点要求缺失或失效的鉴权。 |
| `connectors.mcp_result_unknown` | 调用可能已经写出，因断开、取消或超时未取得确定结果。 |
| `connectors.mcpb_invalid_bundle` | ZIP、清单或规定字段不合法。 |
| `connectors.mcpb_digest_changed` | 确认后的包、清单或发布证据与当前数据不一致。 |
| `connectors.mcpb_runtime_missing` | 包要求的外部运行时缺失或版本不符。 |
| `connectors.mcpb_storage_failed` | 安装、发布、恢复或删除无法经宿主持久完成。 |

能力、传输、包类型或平台不可用使用 `connectors.unsupported`。过时修订或已替换目录使用 `connectors.conflict`。进程启动或传输建连失败使用 `connectors.connection_failed`。工具返回 `is_error` 时由适配器发布 `connectors.remote_error`，保留受限结果给发起调用的运行。

### A2A 远端团队

旧版行为参考 `master:packages/teamScaffold/src/a2a.ts` 的 `createTeamA2aClient`、`master:apps/server/src/agent/teams/remote.ts` 的 `runRemoteTeam`、`master:apps/server/src/agent/tools/subAgent.ts` 的 `createSubAgentTool`、`master:apps/server/src/routes/agents/connect.ts` 的连接验证，以及 `master:apps/server/src/utils/teams/index.ts` 的 `listTeams`、`saveRemoteTeam`、`setEnabled` 与 `uninstall`。连接、启停、列表、移除、远端委派、补充输入、状态恢复与取消保留旧版用户行为。连接记录使用原生设置格式。A2A 采用旧客户端实际使用的 v1.0 JSON-RPC 2.0 与 HTTP+JSON（REST）绑定。官方 `a2a-client-lf` 0.3.0 提供这两种绑定及 SSE 流，用冻结的脱敏请求和响应验证版本、租户参数和序列化。 [Rust A2A 客户端](https://docs.rs/a2a-client-lf/0.3.0/a2a_client/)

#### 设置与连接

- 原生 `connectors` 设置块的 `a2a.remote_teams` 是以名称为键的映射。记录有 `card_url`、可选的 `approved_service_origin`、`enabled`、可选的 `token`、`installed_at_ms` 与 `card` 摘要。摘要仅有 `name`、`description`、`version`，是离线列表的缓存，运行用刚获取的 Card 决定协议。记录的持久化、修订比较、隐藏凭据及本地团队名称冲突检查由 `app` 负责。
- 团队名验证为 `[a-z][a-zA-Z0-9]{0,95}`，与本地团队及其他远端团队对比时忽略 ASCII 大小写。连接操作经应用授权，用不超过 20 秒的调用期限验证，然后原子保存为启用项。列表按名称排序，可在离线时读取摘要和启用状态。禁用或移除阻止新发送和补充输入，已经可能接单的调用继续使用原授权范围收尾。配置变更不使旧任务 ID 获得访问新连接的能力。
- Agent Card 请求对用户输入的绝对 HTTP(S) URL 原样查询，带 `A2A-Version: 1.0`。URL 最长 4096 个 UTF-16 代码单元，拒绝内嵌凭据与片段。可选 Bearer 最长 8192 个代码单元，仅发送到 Card URL 的同源目标。Card 请求和后续请求的重定向均返回错误。校验所选接口 URL 的协议、内嵌凭据、片段和来源。默认允许 Card 同源接口。需要跨源接口时，用户先在配置中显式批准该服务源；Card 内容不授予访问其他来源的权限。即使批准跨源接口，也不向其转发 Card 的 Bearer。按 Card 顺序选择首个满足来源约束且支持 JSON-RPC 或 REST 的接口，保留其租户字段。Card 读取上限为解压后 2 MiB。
- 每次新运行重新获取 Card，根据 `capabilities.streaming` 选择 SSE 或单次响应。应用适配在发送前复核团队启用状态、连接身份和当次授权。查询和取消对已有任务使用其原调用选定的接口，不从更新的 Card 改送到另一端点。授权范围、令牌和用户输入仅用于当次配置或调用，日志与可观察摘要只提供结果类别和安全计数。

#### 运行、续接与终态

- 远端只收到委派任务的文本。任务文本按旧版范围去首尾空白后为 1–24000 个 UTF-16 代码单元，每次发送新建用户消息 ID。续接使用原远端任务 ID、上下文 ID 或两者，ID 各为 1–512 个 UTF-16 代码单元。宿主将 ID 与已授权会话、命名连接和有效连接修订绑定。同一工作区的同名配置若已换账户或接口，旧 ID 不再可用于新的调用。远端输入要求由宿主交还请求方，通过明确授权的补充文本续接。
- 接收完整任务快照、直接消息、状态更新及产物更新。所有包含 ID 的帧核对已知任务和上下文；首次获得 ID 后发布识别事件。任务快照替换已知产物，取最后一条 Agent 消息，再应用状态消息。产物按首次出现顺序保存，通过产物 ID 替换或追加；相同状态和产物文本在最终结果中首次出现时保留。Submitted/Working 发布进度，流式和单次返回使用同一投影。
- 文本内容按原文，结构化数据按紧凑 JSON，URL 与二进制内容映射为包含可选文件名的文本说明，二进制说明包含字节数。由宿主将说明本地化并展示；附件数据无需落盘。产物最多 128 项，进度和最终聚合文本各最多 16000 个 UTF-16 代码单元。累计预算同样覆盖文件名与 URL。文本裁剪保留完整 Unicode 字符；URL 超限时省略该条，避免把裁剪后的地址误作有效链接。以上裁剪计入 `truncated`。有裁剪的成功结果映射为 `Limited`。单次响应与 SSE 单个事件都限制为解压后 8 MiB，与 MCP 同一规则，累计流量不限。Card 限制为解压后 2 MiB。超限按“发送后失败”处理：已知任务 ID 时仅以独立请求 `GetTask` 一次，可确认终态就采用，否则发布 `ResultUnknown` 并携带 `connectors.too_large`，绝不重发用户消息。
- Completed 或无任务状态的直接 Agent 回复投影为成功。InputRequired 和 AuthRequired 分别返回等待输入和等待认证，保留可核实的 ID 与用户可见信息。Failed 和 Rejected 返回失败。协议 `TASK_STATE_CANCELED` 映射为公开的 `Cancelled`。运行中收到结束流但未见终态、连接中断或响应无法解码时，已知任务 ID 则仅以独立请求查询一次；可确认终态就采用它，仍忙、查询失败或发送后未取得 ID 则发布 `ResultUnknown`。发送前失败返回相应错误。
- 取消先停止消费本次流。确认尚未开始发送时直接结束；发送后已知 ID 则在相同授权范围发一次远端取消，只有远端明确返回 Cancelled 才发布取消成功。发送后未知 ID、远端拒绝或取消无确认发布 `ResultUnknown`。查询及取消收尾各用新的 15 秒上限，不复用已经结束的请求上下文。连接器每个运行最多发送一次用户消息，查询不重发消息。
- 运行受 `RequestContext` 控制，调用前后复核期限和取消。同一任务的并发续接由宿主以连接身份和任务 ID 串行准入。仅有上下文 ID 时，按连接身份和上下文 ID 串行；获取任务 ID 后原准入占用保留到本轮收尾。不同任务可并发。取消与最终已确认回复竞争时只登记一个终态。慢观察者的中间进度可合并，最新识别信息与终态保留给宿主，丢弃观察句柄不触发重新发送或清理远端任务。

#### 有界传输

`a2a-client-lf` 0.3.0 的 `Transport` trait 与 `ServiceParams` 是公开的，但其 `wire` 模块私有，两种绑定的传输整段读取响应，没有大小钩子。`connectors` 因此实现自己的 `BoundedA2aTransport`（实现 `Transport`）：用注入了“禁止重定向、禁用系统代理、不自动重试”的 `reqwest::Client` 发送请求，响应体按流读取，解压后累计超过 8 MiB 立即停止读取并返回超限错误；SSE 逐事件累积，单个事件超过 8 MiB 同样失败。JSON-RPC 2.0 信封与 REST 路径、租户参数和 `A2A-Version` 头由 `connectors` 自己构造，请求与响应类型仍用 `a2a-lf` 的序列化。运行用到的 `send_message`、`send_streaming_message`、`get_task`、`cancel_task` 之外的 `Transport` 方法返回不支持错误。验证方法是对冻结的 SDK 夹具比较线格式，见[施工单](../tasks/connectors.md#t4-实现-a2a-远端团队客户端)。

#### 对外契约

```rust
pub struct A2aClient { }
impl A2aClient {
    pub fn new() -> Result<Self, ConnectorError>;
    pub async fn connect(&self, endpoint: &A2aEndpoint, request: RequestContext)
        -> Result<A2aConnection, ConnectorError>;
}

pub struct A2aConnection { }
impl A2aConnection {
    pub fn card(&self) -> &A2aCardSummary;
    pub fn run(&self, input: A2aRunInput, request: RequestContext)
        -> Result<A2aRun, ConnectorError>;
}

pub struct A2aRun { }
impl A2aRun {
    pub async fn next(&mut self) -> Option<A2aEvent>;
}

#[non_exhaustive]
pub enum A2aEvent {
    Identified(A2aContinuation),
    Progress(A2aProgress),
    Finished(A2aOutcome),
}

#[non_exhaustive]
pub enum A2aStatus {
    Completed,
    Limited,
    InputRequired,
    AuthRequired,
    Failed,
    Cancelled,
    ResultUnknown,
}
```

| 值类型 | 字段与使用 |
|---|---|
| `A2aEndpoint` | 私有字段为已校验的 Card URL、可选已批准服务源和可选 `Secret<String>`。由宿主把原生连接配置解析成当次授权值。 |
| `A2aRunInput`、`A2aContinuation` | 私有字段为任务文本和可选的续接值。续接值有可选远端任务 ID、可选上下文 ID，至少一个存在。两个 ID 是不透明字符串，各由构造器校验长度，独立于本机 `TaskId`。 |
| `A2aCardSummary` | Card 的名称、说明、版本，用于设置列表。 |
| `A2aProgress` | Submitted/Working 区分和类型化的结果片段。无片段时由宿主显示相应状态。 |
| `A2aOutcome` | `A2aStatus`、可选最后已知续接值、类型化的结果片段、`truncated` 和可选的清洗后 `ConnectorError`。 |
| `A2aResultPart` | 枚举含 `Text(String)`、`RemoteUrl { filename: Option<String>, url: String }`、`RemoteAttachment { filename: Option<String>, bytes: u64 }`；JSON 已投影为文本。 |
| `A2aTeamRecord` | `card_url`、可选 `approved_service_origin`、`enabled`、可选 `token`、`installed_at_ms`、`card` 摘要和未知字段。serde 往返原生设置，`Debug` 隐藏地址和令牌。 |

`new` 创建受限 HTTP 客户端且不发送网络请求。`connect` 负责读取 Card 和选择接口。配置验证只读取返回的摘要。每次实际调用取新连接后，宿主在短暂的设置准入边界内重新核对配置状态和权限，再同步调用 `run` 登记本轮发送。登记失败不提交。登记只取得执行权。开始向传输交付消息时标记为可能已发送，执行权、首次发送与取消采用同一准入状态裁决；取消发生在发送前可安全结束。运行流交接后，发送失败、取消、协议错误与远端结果统一通过一次 `Finished` 结束。远端错误和本地错误对用户的呈现由宿主决定。`app` 实现 [agent](agent.md) 的远程团队端口：端口收到子任务委派后，`app` 核对团队启用状态、连接身份与授权，调用 `A2aConnection::run`，单项结果仍关联请求数组原位置，远端用量不计入本地模型。`app` 根据应用任务和授权状态消费事件，保存可续接引用并提交终态。

A2A 使用共享 `ConnectorError`，连接失败、权限拒绝、超时、取消、超限和协议错误分别使用 `connectors.connection_failed`、`connectors.permission_denied`、`connectors.timeout`、`connectors.cancelled`、`connectors.too_large`、`connectors.protocol_error`。附加稳定码 `connectors.a2a_interface_unsupported`、`connectors.a2a_identity_mismatch`、`connectors.a2a_remote_failed`、`connectors.a2a_result_unknown`；应用负责 `connectors.a2a_team_disabled` 和名称冲突的设置错误。UI 本地化七种结果状态、远端 URL 和附件说明、缺省进度与截断提示。结构化诊断使用连接器类别、绑定、操作、耗时、计数、错误码与终态。对外 URL、凭据、远端任务标识、用户文本和原始服务错误只消费在授权边界内。

### 浏览器与实时画面

`master` 的行为基线见 `packages/tools/browser/src/protocol.ts`（`browserActionSchema`、`browserInputSchema`、`BrowserSessionState`、`BrowserStreamEvent`），`index.ts`（`parameters`、`ToolDefinition.execute`）及 `host.ts`（`findExecutables`、`createBrowserRuntime`、`watchPage`、`snapshot`、`perform`、`refreshStream`）。界面参考 `packages/tools/browser/src/browserPanel.vue` 的订阅、输入与失焦释放，`apps/web/src/components/agent/conversation/messageList.vue` 的消息内画面，以及 `apps/web/src/components/settings/panels/mediaModel/providerAgentDialog.vue` 的临时对话画面。作用域参考 `apps/server/src/utils/singleAgent/index.ts` 的 `getBrowserScope`、`assertWorkspaceBrowserAccess`，以及 `apps/server/src/routes/browser/{stream,input}.ts`。原生版将帧、状态和输入接到应用内事件与命令。设置使用原生配置。

- 原生 `browser` 设置仅保存可选的 `executable_path`。该值由用户设置并授权。缺失时按旧平台顺序查找本机安装：macOS 先系统再用户 Applications，各自 Chrome、Edge、Chromium；Windows 依次 Program Files (x86)、Program Files、Local AppData，各自 Edge、Chrome、Chromium；Linux 按 PATH 顺序，在各目录中查找 google-chrome、google-chrome-stable、chromium、chromium-browser、microsoft-edge、microsoft-edge-stable。只尝试现存普通且可执行的候选。显式路径失败直接报错。自动查找时优先复用已经启动的候选并依次尝试其余候选。
- 由 `app` 将每个有效的项目会话或临时对话映射到独立进程内所有者 ID。`connectors` 为每个所有者启动一个浏览器进程和一条独立的 CDP 连接，进程内每个浏览器会话一个独立临时 Chromium 上下文，隔离标签页、Cookie、存储和历史。一个所有者的页面造成的断连、超时或进程回收不波及其他所有者。同时存在的浏览器进程至多 4 个，超出返回 `connectors.browser_busy`。浏览器只连接应用启动并核对归属的子进程，沿用 Chromium 沙箱，以工作区私有临时根（0700，由 `workspace` 在启动时清扫）下的每进程资料目录启动，目录以仅所有者权限原子创建。浏览器验证 HTTPS 证书：连接使用 `Browser::connect_with_config` 并设 `HandlerConfig { ignore_https_errors: false, .. }`（`chromiumoxide` 0.9.1 默认忽略证书错误），证书错误作为导航失败 `connectors.browser_navigation_failed` 报告。`chromiumoxide` 只支持 TCP：应用自己启动子进程，从该进程私有资料目录的 `DevToolsActivePort` 读取回环随机端口，再连接对应 WebSocket，拒绝指定或外部提供的 CDP 地址，且不透出端点。回环传输本身不提供同机进程隔离。禁止使用用户日常浏览器资料、接管其他浏览器、通用脚本执行、本地文件导航、下载与文件选择。显式用户输入可以在隔离会话内正常登录或完成验证。旧实现为修改自动化识别特征而定制的启动参数与身份覆写不属于接口。
- 无浏览器会话时只有 `open` 能创建，上下文初始为内部空白页。省略浏览器会话 ID 时复用当前所有者的会话。传入 ID 时在队列前和执行前核对归属。普通一轮 Agent 对话结束后保留会话，暂停观看只停止画面传输并释放人工输入。关闭会话、关闭最后一个标签页、当前操作启动后超时或取消、所属临时对话结束、浏览器断开或应用退出时关闭相应上下文。尚未开始的取消移除该请求，应用退出停止接收新调用并关闭其启动的进程；正常关闭失败时终止并回收自己持有的进程。关闭独立上下文不会关闭其他所有者的会话。
- 每个会话串行处理工具调用和人工输入。待执行队列上限为 32 项，满时返回 `connectors.browser_busy`。入队、开始执行和每个可独立发起的 CDP 动作前复核取消与期限。工具和人工调用的 30 秒总上限含排队，常规 CDP 等待至多 15 秒，导航至多 20 秒。子操作使用可用上限和总期限中较早的一个。释放操作用独立控制信号标记输入已失效，即使待执行队列满也可受理。释放仅清理原目标、原输入世代登记的按键和按钮。新世代派发前确认前一世代已释放，无法确认时关闭该会话。已派发且未能确认完成的动作不重放。人工排队事件携带活动标签页和输入世代。切页、导航、释放、会改变页面的工具动作或失去最后一个画面订阅都会淘汰过期输入，并释放已按住的键和按钮。弹窗加入原上下文，来源仍为活动页时激活。临时对话创建的浏览器会话只能经该临时对话的所有者 ID 访问，项目作用域的句柄看不到它，临时对话结束时关闭其所有者。选项卡关闭后按创建顺序选择第一个剩余标签页。
- 用户或模型提供的导航地址只接受无内嵌凭据的 HTTP(S)。启动导航前检查直接输入，使用 CDP 请求阶段检查重定向和弹出页的顶层文档请求，拒绝不满足同一地址规则的目标。建立页面时先安装检查，再允许目标继续执行。弹出页在浏览器级 `EventTargetCreated` 事件到达时立即安装检查（`Browser::event_listener::<EventTargetCreated>()`），不等待标签页轮询。目标创建与 `Fetch` 启用之间仍有窗口，弹出页的首个顶层请求可能先于检查发出，这是明确接受的残余风险：消除它需要在 `Target.setAutoAttach` 的暂停状态下安装检查，而 `chromiumoxide` 没有对应钩子。内部空白页和 Chromium 自己生成的失败页只作为状态处理，失败页的公开地址为原 HTTP(S) 导航目标。该约束是浏览器顶层导航策略，页面子资源仍由浏览器网络层加载。操作结果及页面内容作为外部资料。页面错误保留方向和可恢复状态，操作重试由调用方决定。 [CDP 请求拦截](https://chromedevtools.github.io/devtools-protocol/tot/Fetch/)
- 状态和当前标签页画面共用一个订阅。首个事件是当前状态，后续状态和帧各保留最新一项，切页废弃旧帧，终态保留到读取。仅有订阅者时采集画面，JPEG 质量 65，最大 1280×800 且解码前限制在 2 MiB。截图是独立的 JPEG 质量 80 附件，实时帧不进入聊天记录。应用按浏览器会话 ID 复用同一画面，支持暂停、重订阅和原生可交互放大视图。指针坐标依据同一输入世代的可视区域换算。标签、视口尺寸或缩放改变时更新世代并丢弃旧帧，按下和滚轮校验画面边界。

#### 浏览器契约

`BrowserClient::new(options: BrowserOptions) -> Result<BrowserClient, ConnectorError>` 验证原生候选设置，不启动进程。`BrowserOptions` 私有字段 `executable_path: Option<PathBuf>`，默认 `None`，以 `with_executable_path(path: PathBuf) -> Result<Self, ConnectorError>` 设置绝对路径。临时资料路径由 `app` 从 `workspace` 的私有临时根注入，使用 `with_profile_root(path: PathBuf) -> Result<Self, ConnectorError>`，未注入时启动失败。所有者 ID 由 `app` 在绑定时生成，类型使用 `types::TaskId`，与单次 Agent 运行的任务 ID 分离；浏览器会话和标签页 ID 为进程内独立 UUID 新类型，可显示但不得由模型创建授权。

| 公开方法 | 语义 |
|---|---|
| `execute(&self, owner: &TaskId, request: BrowserRequest, context: RequestContext) -> Result<BrowserResult, ConnectorError>` | 异步执行一个已验证工具动作。未创建、已关闭、归属错误、参数错误、取消和超时均返回类型化错误。 |
| `input(&self, owner: &TaskId, target: BrowserInputTarget, input: BrowserInput, context: RequestContext) -> Result<BrowserState, ConnectorError>` | 异步执行一条人工输入。过期或切换的输入返回 `BrowserInputStale`，`Release` 可释放原目标上已按住的输入。 |
| `subscribe(&self, owner: &TaskId, session: &BrowserSessionId) -> Result<BrowserEvents, ConnectorError>` | 同步取得一致快照和异步浏览器事件流。释放流会退订，归属错误等同于会话不可见。 |
| `close_owner(&self, owner: &TaskId) -> Result<(), ConnectorError>` | 异步关闭已创建与创建中的所有者会话，已关闭返回成功。 |
| `shutdown(&self) -> Result<(), ConnectorError>` | 异步停止接纳请求、关闭会话并回收浏览器进程，重复调用取得同一关闭结果。 |

`BrowserRequest` 通过 `new(action: BrowserAction) -> Self` 创建，通过 `with_session(session: BrowserSessionId) -> Self` 指定目标。`BrowserAction` 为 `#[non_exhaustive]` 枚举。工具名 `browser`，上报扁平工具参数对象，动作以原调用名序列化。通用可选字段 `browserSessionId` 绑定会话。只接受本动作字段，默认值在选定动作后应用。

| 动作 | 参数与结果 |
|---|---|
| `open`、`navigate` | `url: Option<String>`、`url: String`。返回当前状态。 |
| `snapshot`、`read` | `offset: u32` 默认 0，分别返回快照或正文及 `offset`、`total`、`nextOffset`。 |
| `click`、`hover`、`type` | `reference: String`（工具字段 `ref`，1–100），后者附 `text: String`（至多 20,000 UTF-16 单元）。引用必须来自当前页最近一次辅助功能快照。 |
| `pressKey`、`scroll` | `key: String`（1–50，支持标准键、修饰组合以及 Ctrl/Cmd/Command 别名）；`direction: ScrollDirection`（上下左右）、`amount: u32`（1–10,000，默认 600）。 |
| `screenshot` | 无参数。返回 `image/jpeg` 字节附件与当前状态。 |
| `tabs`、`newTab` | `offset: u32` 默认 0，返回该页标签及 `total`、`nextOffset`；`url: Option<String>`，新页激活。 |
| `selectTab`、`closeTab`、`close` | 前者要求 `tab_id: BrowserTabId`，中间可省略并关闭当前页，后者无参数。工具字段使用 `tabId`。 |

`BrowserResult` 的构造归连接器，提供 `state() -> &BrowserState` 与 `output() -> &BrowserOutput`。`BrowserOutput` 非穷尽枚举，包括 `StateOnly`、`Snapshot { snapshot: String, page: BrowserPage }`、`Text { text: String, page: BrowserPage }`、`Tabs { tabs: Vec<BrowserTab>, page: BrowserPage }`、`Screenshot { jpeg: Arc<[u8]> }`。分页信息 `BrowserPage` 的字段为 `offset: u32`、`total: u32`、`next_offset: Option<u32>`，标签数据字段为 `tab_id: BrowserTabId`、`url: String`、`title: String`、`active: bool`。快照包含 iframe 的辅助功能节点，以 60 条分页。名称与值上限 500 UTF-16 单元。正文使用页面 `innerText`，单次只传输所需的 12,000 UTF-16 单元分页与计数，输出边界不切开代理对。`chromiumoxide` 0.9.1 的 `Connection::connect` 固定 `max_message_size(None)` 与 `max_frame_size(None)` 且没有注入点，因此单条 CDP 消息没有解析前字节上限：恶意页面可使 `connectors` 进程为一条消息分配与其大小相当的内存，最坏情况应用进程内存耗尽。这是明确接受的风险，限定影响的措施是每个所有者独立的浏览器进程与 CDP 连接，以及固定 1280×800 视口。连接器对快照、正文、截图和标签页输出在解析后施加下列上限。快照文本沿用 `master:packages/tools/browser/src/host.ts` 的 `[ref] role "name" value disabled checked` 行格式与 depth 缩进。标签页以 20 项分页。标签地址和标题分别限制为 2000 与 300 UTF-16 单元，会话标题限制为 1000 单元。越界和未建快照的续页返回错误。导航、切页、重新创建快照与改变输入状态时使旧引用失效。输出使用 `app` 映射为工具文本、详情和可选附件。

`BrowserInputTarget` 通过 `new(session_id: BrowserSessionId, tab_id: BrowserTabId, input_revision: u64) -> Self` 构造。`BrowserInput` 非穷尽枚举，包括鼠标移动、按下、抬起，单击、双击，四向滚轮，键盘按下、抬起、按键，输入 IME 提交的完整文本，释放，导航、返回、前进、刷新。人工输入的公开载荷如下。按钮为 `Left | Right | Middle`，鼠标动作为 `Move | Down | Up`，按键动作为 `Down | Up | Press`，修饰键为 `Alt | Control | Meta | Shift`。点按次数为 1 或 2，坐标必须有限且在 ±100,000 范围内，滚轮增量范围 ±10,000，键名和文本长度同工具入口。

| `BrowserInput` 变体 | 字段 |
|---|---|
| `Mouse` | `event: BrowserMouseEvent`、`x: f64`、`y: f64`、`button: BrowserMouseButton`、`click_count: u8`、`modifiers: Vec<BrowserModifier>` |
| `Click` | `x: f64`、`y: f64`、`button: BrowserMouseButton`、`click_count: u8`、`modifiers: Vec<BrowserModifier>` |
| `Wheel` | `x: f64`、`y: f64`、`delta_x: f64`、`delta_y: f64`、`modifiers: Vec<BrowserModifier>` |
| `Key` | `event: BrowserKeyEvent`、`key: String`、`modifiers: Vec<BrowserModifier>` |
| `Text`、`Navigate` | 分别接受 `text: String`、`url: String`。 |
| `Release`、`Back`、`Forward`、`Reload` | 无字段。 |

`BrowserState` 提供浏览器会话 ID、可选活动标签页 ID、可选地址、标题、能否前进与返回、`Running | Closed` 状态及人工输入世代的只读访问。`BrowserEvents` 提供 `async fn next(&mut self) -> Option<BrowserEvent>`。非穷尽 `BrowserEvent` 枚举含 `State(BrowserState)`、`Frame(BrowserFrame)`、`Closed(BrowserSessionId)`、`Error(ConnectorError)`。`BrowserFrame` 整体只读，包含会话 ID、标签页 ID、输入世代、像素宽高及 `Arc<[u8]>` JPEG。

浏览器错误稳定码 `connectors.browser_busy`、`connectors.browser_missing`、`connectors.browser_launch_failed`、`connectors.browser_session_unavailable`、`connectors.browser_tab_unavailable`、`connectors.browser_input_stale`、`connectors.browser_reference_stale`、`connectors.browser_disconnected`、`connectors.browser_navigation_failed`；校验、策略、取消与超时用共用错误。异常终止只投递一次终态。目标内容、命令参数、按键、图片、路径和完整 URL 全部留在调用结果。日志使用模块默认 target，记录启动、会话关闭与传输中断的状态、会话或运行 ID、阶段、耗时和稳定码；帧与排队只做计数。本地化使用 `error.connectors.<suffix>` 与 `state.connectors.browser.<state>`，由 `app` 传递给 UI。模块没有持久浏览器数据读写接口；临时资料限于私有临时根下本进程创建的目录，进程退出或回收时删除，崩溃遗留目录由 `workspace` 启动清扫。

#### 浏览器验收

普通测试使用伪 CDP 验证世代、身份、严格动作字段、分页边界、超时和取消、队列及画面背压。原型使用本机 Chromium 与回环静态页面验证浏览器发现和退出、iframe 快照、失效引用、标签页及弹窗、填充和输入释放、真实历史、会话隔离、截图和实时帧。三平台验证输入尺寸、启动与清理，记录本机版本、首帧延迟和缓冲计数。真实浏览器用例还覆盖：自签名证书站点被拒绝，弹出页到达本地服务器的请求被记录用于确认残余窗口，两个所有者的浏览器进程互相独立。没有已安装浏览器的 CI 仍执行普通测试，真实浏览器环境验收另记。

### 联网搜索与网页读取

`master` 参考 `packages/tools/webSearch/src/index.ts` 的 `configSchema`、`searchSchema`、`ToolDefinition.execute`，以及 `packages/tools/webFetch/src/index.ts` 的 `configSchema`、`fetchSchema`、`parseUrl`、`fetchText`、`htmlText`。设置项看两个工具的 `build.ts` 与 `readme.md`。保留三种搜索服务、按来源组织结果、每次显式选用一个后端、无结果成功返回、正文和截断提示。应用使用原生设置与凭据，不读取旧插件文件和配置。旧 Bun 请求取消、协程竞速与多租户模型网关由原生请求生命周期取代。

#### 联网搜索

- 工具名 `web_search`，只接受 `query`，修剪后长度 1–500 UTF-16 单元；最多结果 1–20 条，默认 8；总超时 1–60 秒，默认 30 秒。配置选择在一次调用内保持不变。结果按服务给出的顺序保留，先除去不合法的 HTTP(S) 结果，再裁到条数上限。来源包含 URL、可选标题、摘要和发布时间。只在服务明确返回更多结果或本地裁剪时置 `truncated`。结果为空但能验证是正常搜索响应时返回空列表。HTML 标记与包裹链接在适配器内转换为纯文本和实际 HTTP(S) 来源，转换链接时不发起额外请求。
- DuckDuckGo 为默认免密钥服务。使用官方提供的非 JavaScript HTML 搜索页面 `https://html.duckduckgo.com/html/`，以表单字段 `q` 提交，按文档顺序解析器收集自然结果。挑战页返回 `connectors.search_challenge_required`，限流返回 `connectors.search_rate_limited`，无法识别的成功响应返回 `connectors.protocol_error`。服务选择由用户决定。此页面没有发布稳定的机器接口，因此实现验收必须维护当前页面的脱敏回放；不上报真实查询或直接重试挑战。 [DuckDuckGo 帮助](https://duckduckgo.com/duckduckgo-help-pages/features/non-javascript/)
- DeepSeek 向固定官方 HTTPS 地址发送已配置的专用 Bearer 密钥与查询，以结果的 `url`、`title`、`snippet`、`date` 形成来源，不请求页面正文。端点路径、请求与响应字段属于外部事实，尚未全部核实，见[待定问题](#待定问题)。查询超过官方长度上限时返回 `SearchQueryTooLong`，正文不删改且不发送。原生端使用 Search API 代替旧版 JS 包的模型式搜索，取消后不重发付费请求。 [DeepSeek Search API](https://api-docs.deepseek.com/api/search/) · [DeepSeek Search & Fetch 指南](https://api-docs.deepseek.com/guides/search/)
- Tavily 向固定官方地址 `POST https://api.tavily.com/search` 发送专用 Bearer 密钥和 `query`、`max_results`，显式选择 `search_depth=basic`、`include_answer=false`、`include_raw_content=false`。从 `results[].url/title/content/published_date` 取来源，缺失或空日期保留为无日期。两家密钥独立保存和验证，各自只送到固定 HTTPS 服务，关闭凭据请求的自动重定向和 HTTP 传输层重试，调用也不自动切换服务。 [Tavily Search API](https://docs.tavily.com/documentation/api-reference/endpoint/search)
- 单次搜索响应按解压后 2 MiB 硬上限读取，超限失败，搜索 JSON 不返回部分解析结果。耗时、响应状态和条数以结构化字段报告。收到取消即中止网络等待与读取。同步解析在受限后台工作槽内处理有界输入，进入前和产出后检查取消，取消后不得发布正文；付费服务回执是否已产生由服务决定。

#### 网页读取

- 工具名 `web_fetch`，只接受 `url`。修剪后限 8192 UTF-16 单元，去片段，接受无嵌入帐号密码的 HTTP(S) 地址。使用 GET 和产品 User-Agent，不附加 Cookie、认证头或用户浏览器资料。总超时 1–60 秒，默认 20 秒。手动处理 301、302、303、307、308，最多 5 跳，按当前 URL 解析相对地址，每跳重复应用 URL、协议与地址校验，拒绝从 HTTPS 降级到 HTTP。最终返回实际 URL、HTTP 状态、静态正文和 `truncated`，有效文本型非 2xx 响应也可读取。
- URL 来自用户或模型时统一限制公网。在出站前拒绝回环、私有、链路本地、未指定、多播及其他非全球可路由目标，归一化并检查 IPv4 映射的 IPv6。解析后的候选有非公网地址时拒绝；连接仅使用本次已验证地址，并保留原主机名用于 HTTP Host 与 TLS 验证，核对实际连接对端。每跳使用本次地址集建立连接，禁止跨验证结果复用连接。抓取客户端禁用自动重定向和传输层重试。`web_fetch.network` 取 `direct`（默认）或 `system_proxy`。`direct` 禁用系统代理并按上述规则校验解析结果与实际对端。`system_proxy` 使用系统代理设置，兼容 Fake-IP 与必须经代理访问的网络，但目的地由代理解析：此模式只校验 URL 中的字面 IP 与主机名（拒绝非公网字面 IP，以及 `localhost`、不含点的单标签主机名和 `.localhost`、`.local`、`.internal`、`.localdomain`、`.home.arpa` 后缀），无法发现解析到内网的主机名、DNS 重绑定或代理自身可达的内网，设置页须向用户说明这一较弱的保证。无法验证目的地时返回策略错误。`WebClient::download` 与 `request` 使用同一设置。该限制只适用于任意网页抓取，明确配置的 MCP/A2A 服务由独立授权约束。
- 可读 MIME 为 `text/*`、`application/json`、`application/xml`、`application/javascript`、标准 `+json` 与 `+xml` 类型和未声明类型。HTML 与 XHTML 按静态 HTML 抽取。读取前验证 MIME，其他类型失败。按 Content-Type 的 charset 增量解码，未声明或不认识时为 UTF-8，解码错误使用替代字符。解压后最多处理 2 MiB，读取至多多一个字节判定是否截断。字节预算处未完成的多字节字符丢弃，预算以内的无效序列才用替代字符。纯文本保持解码内容；HTML 去掉脚本、样式、head、noscript、SVG、template 与注释，解析实体，保留块级断行，归并水平空白与多余空行，返回纯文本。XHTML 进入 HTML 分支是修正旧 MIME 检查导致该分支无法到达的问题。全程不执行页面脚本。
- 正文按 UTF-16 单元计，输出范围可配置在 1000–100,000，默认 40,000；截断边界不切开代理对。字节限额或正文限额触发均标记 `truncated`。应用将实际地址、状态、正文和截断信息翻译到工具结果，标识网页是外部资料。

#### 搜索与读取契约

`WebClient::new(search: SearchOptions, fetch: FetchOptions) -> Result<WebClient, ConnectorError>` 校验两个配置并构造 scoped client，调用方可在配置变更后替换，进行中的调用继续使用已捕获的配置。公开异步方法如下，`download` 与 `request` 是除搜索和抓取外仅有的 HTTP 出口：

| 方法 | 结果 |
|---|---|
| `search(&self, query: &str, context: RequestContext) -> Result<SearchResults, ConnectorError>` | 返回有序来源和截断标记，较早的上下文截止时间优先。 |
| `fetch(&self, url: &str, context: RequestContext) -> Result<FetchedPage, ConnectorError>` | 返回最终 URL、HTTP 状态、正文和截断标记，较早的上下文截止时间优先。 |
| `download(&self, url: &str, limits: DownloadLimits, context: RequestContext) -> Result<DownloadedFile, ConnectorError>` | 受限公网下载，承担项目包（`https_only`，512 MiB，期限 300 秒）与聊天图片（20 MiB，期限 30 秒）。`DownloadLimits` 含 `max_bytes`、`https_only`、`accept`。最多 5 次重定向，每跳重复 URL 与地址校验，非 2xx 返回错误，`Content-Length` 超限或流式累计超限立即停止。返回字节、最终 URL 与 `Content-Type`，不落盘。 |
| `request(&self, request: HttpRequest, policy: HttpPolicy, context: RequestContext) -> Result<HttpResponse, ConnectorError>` | 插件的 HTTP 能力。`HttpPolicy` 携带插件清单 `network` 权限声明的主机列表（精确主机名，不含通配）、响应上限与请求体上限。每一跳都核对主机在列表内，重定向出列表即失败，目标须解析到公网地址，不附加 Cookie，也不转发调用方未设置的头。 |

`SearchOptions` 使用私有字段 `provider: SearchProvider`、`max_results: u8`、`timeout: Duration`，默认值如上。提供 `with_provider(provider: SearchProvider) -> Self`、`with_max_results(max_results: u8) -> Result<Self, ConnectorError>`、`with_timeout(timeout: Duration) -> Result<Self, ConnectorError>`。`SearchProvider` 是非穷尽枚举 `DuckDuckGo`、`DeepSeek { api_key: Secret<String> }`、`Tavily { api_key: Secret<String> }`，密钥修剪后必须为 1–4096 UTF-16 单元。`FetchOptions` 私有字段为 `max_chars: usize` 和 `timeout: Duration`，支持 `with_max_chars(max_chars: usize) -> Result<Self, ConnectorError>` 与 `with_timeout(timeout: Duration) -> Result<Self, ConnectorError>`。两类配置均实现 `Default`。

`FetchOptions` 另有 `with_network(network: WebNetwork)`，`WebNetwork` 为非穷尽枚举 `Direct`、`SystemProxy`，默认 `Direct`。`DownloadedFile` 提供 `bytes() -> &[u8]`、`url() -> &str`、`content_type() -> Option<&str>`。`HttpRequest` 含方法、URL、请求头与可选请求体，`HttpResponse` 含状态、响应头与有界正文。

`SearchResults` 提供 `sources() -> &[SearchSource]`、`truncated() -> bool`。`SearchSource` 提供 `url() -> &str`、`title() -> Option<&str>`、`snippet() -> Option<&str>`、`published_at() -> Option<&str>`。`FetchedPage` 提供 `url() -> &str`、`status_code() -> u16`、`text() -> &str`、`truncated() -> bool`。这些返回结构由连接器构造，通过 `app` 映射成工具的文本及结构化详情。原生设置使用独立的 `web_search`、`web_fetch` 配置，`web_search` 字段为 `provider`、`max_results`、`timeout_ms` 和各服务的可选独立凭据，`web_fetch` 字段为 `max_chars`、`timeout_ms`、`network`（`direct` 或 `system_proxy`）。密钥由 `app` 装配时注入，连接器不持久化设置或正文。

搜索错误稳定码 `connectors.search_challenge_required`、`connectors.search_query_too_long`、`connectors.search_authentication_failed`、`connectors.search_quota_exceeded`、`connectors.search_rate_limited`、`connectors.search_unavailable`；网页读取错误增加 `connectors.fetch_redirect_limit`、`connectors.fetch_invalid_redirect`、`connectors.fetch_unsupported_media_type`。地址限制、超时、取消、响应无效与体积超限使用全模块共用错误；网页正文读取可安全截断时用结果标记。供应商 401/403 鉴权失败、明确账户额度错误及 429 限流分别映射稳定错误。错误链仅附服务枚举、状态和阶段，不保留服务正文和原始 URL。日志使用模块默认 target，调用在 `debug` 记录后端、请求阶段、状态、条数或字节数、耗时与稳定码，限流与失败在处理处记录一次。永不记录搜索词、完整 URL、标题、正文、请求头、密钥与 DNS 细节。应用将 `error.connectors.<suffix>` 本地化，并处理无默认文案的截断和结果状态。

#### 搜索与读取验收

使用三种搜索服务的脱敏录制或固定响应覆盖请求形状、顺序、缺失日期、截断、真实空结果、未知格式、限流、认证失败、取消和超时。联调用回环假服务与可控解析器验证真实 HTTP 边界，测试宿主可替换传输但生产公开 API 不提供公网检查旁路。断言重定向全程校验，受限地址与 DNS 变更没有出站请求，`direct` 模式的系统代理隔离、`system_proxy` 模式只做字面 IP 与主机名检查并确实经代理出站，以及 HTTPS 降级也有独立断言。`download` 覆盖 `Content-Length` 与流式超限、重定向到非公网、`https_only`；`request` 覆盖列表外主机与出列表重定向。网页夹具覆盖非 2xx 文本、非默认 charset、HTML 与 XHTML、无 MIME、压缩体积、正文截断与代理对。三平台检查 TLS 根、DNS 与支持的网络路径。真实搜索服务响应抽样由有授权环境单独验收；常规测试只使用本地样本。

## 契约（Contracts）

| 名称 | 形状与规则 |
|---|---|
| `RequestContext` | 私有字段 `deadline: std::time::Instant`、`cancel: types::CancellationToken`。 `new(deadline, cancel) -> Self`，`deadline(&self) -> Instant`，`cancellation(&self) -> &CancellationToken`。截止时间包括排队与连接。子操作继承较早的截止时间。A2A 已经发起的任务仅可按其专有契约用独立期限查询或取消。 |
| `ConnectorError` | 非穷尽类型。提供 `code(&self) -> types::ErrorCode` 和到 `AppError` 的转换。协议细节先清除凭据、路径、URL 查询和正文再进入错误原因。各节声明专用错误。 |
| 通用错误码 | `connectors.invalid_request` 参数不合法，`connectors.cancelled` 主动取消，`connectors.timeout` 期限到达，`connectors.permission_denied` 授权失败，`connectors.conflict` 修订或作用域已变化，`connectors.unsupported` 能力不可用，`connectors.too_large` 达到上限，`connectors.connection_failed` 无法建立或维持连接，`connectors.protocol_error` 线协议不合法，`connectors.remote_error` 含清理过的远端状态。 |
| 状态与事件 | 句柄作用域与连接版本由调用方绑定。有快照的观察接口在同一边界登记订阅并读取快照，发现事件缺口时按对应接口重取。操作流的终态由对应句柄保存，进度可以合并。短操作以返回值收尾。需要任务中心的操作由 `app` 投影为共享 `TaskEvent` 与 `AppError`。 |

`app` 通过 `connectors::contracts` 使用公开类型；本模块不定义端口，也没有审批回调：审批请求、授权记录、设置修订和任务中心由 `app` 提供，见 [app](app.md#连接器授权与审批)。公开枚举以 `#[non_exhaustive]` 扩展，公开结构体字段私有，通过构建器和只读访问器使用。

### 宿主装配契约

`app` 复用任务中心，登记审批请求，维护设置版本及当前注册工具的作用域。以下应用接口返回 `AppError`，接口入参为宿主投影或模块已有类型，面向视图的配置投影省略秘密。`app` 对外暴露浏览器视图句柄和只读帧、状态与输入值，内部消费连接器订阅。视图关闭或项目切换时使句柄失效、停止转发已排队帧并向原会话释放输入。

| 应用入口 | 参数、结果及失败边界 |
|---|---|
| `AppHandle::connector_settings(&self) -> Result<ConnectorSettingsSnapshot, AppError>` | 当前原生配置投影与 `ConnectorSettingsRevision`。配置损坏时报告错误。快照的栏目与原生设置一致，凭据字段转为配置状态。 |
| `AppHandle::apply_connector_settings(&self, expected: ConnectorSettingsRevision, change: ConnectorSettingsChange) -> Result<ConnectorSettingsSnapshot, AppError>` | 修改枚举为 MCP 服务增改删、导入、开关，远程团队增改删和开关，以及浏览器、搜索、抓取设置替换。拒绝陈旧修订，写入失败时保留旧投影。保存成功并更新注册后返回新快照。MCPB 的发布、移除单独通过操作入口执行；其服务配置只能用更新或启停操作。公开配置写入使用比较写。投影不携带本地启动所需的敏感环境变量、鉴权头与令牌。 |
| `AppHandle::start_connector_operation(&self, operation: ConnectorOperation) -> Result<TaskHandle<ConnectorOperationResult>, AppError>` | 显式 MCP 试连接、MCPB 检查／安装／卸载、MCPB 运行时探测、A2A Agent Card 试连、旧连接器设置导入（`ImportLegacySettings`，见 [app](app.md#旧连接器设置导入)）使用类型化操作枚举。安装和卸载必须绑定已确认的包、当前设置修订和授权。需要用户确认时经任务中心挂起，取消和结果进入该任务的快照。成功结果为安全的试连摘要、包预览或已发布的配置快照。确认通过当前任务审批提交，许可绑定同一任务和配置修订。 |
| `AppHandle::connector_operation_result(&self, task: &TaskId) -> Result<Option<ConnectorOperationResult>, AppError>` | 从任务当前执行取得安全的成功结果。无成功结果时返回 `None`，运行和终态仍通过任务中心查询。未知 ID 或过期作用域返回错误。 |
| `AppHandle::watch_connector_browser(&self, session: BrowserSessionId) -> Result<ConnectorBrowserView, AppError>` | 复核当前项目或临时对话归属，返回绑定当前视图的句柄。句柄提供 `next(&mut self) -> Option<ConnectorBrowserViewEvent>` 和 `input(&self, target: BrowserInputTarget, input: BrowserInput) -> Result<BrowserState, AppError>`，两者均为异步。输入校验活动标签、输入世代和当前视图，暂停或关闭句柄时停止发帧并释放输入。同一会话只允许一个人工输入所有者，将输入交给新视图前先释放旧视图持有的键和按钮。 |

`ConnectorOperationResult` 为非穷尽应用枚举，包含 `McpTest(McpTestReport)`、`McpBundlePreview(McpBundlePreview)`、`McpRuntime(McpBundleRuntime)`、`Settings(ConnectorSettingsSnapshot)` 和 `A2aCard(A2aCardSummary)`。复用任务 ID 进行恢复时绑定具体执行次序，清除上次执行的产物引用。MCPB 安装使用本次检查生成的摘要和文件，以显式确认的值再次校验。根设置写入及安装配置操作是异步入口。视图所需的值类型由 `app::contracts` 提供。

`app` 为 [agent](agent.md) 的按运行 `ToolProvider` 提供连接器工具快照：每次运行开始时，对启用且持有当前授权的服务读取目录，固定该运行使用的连接修订，运行期间修订失效的调用在派发前失败。`app` 同时实现 agent 的远程团队端口并使用 `A2aClient`。`app` 把 MCP、浏览、搜索和抓取投影为 Agent 工具。模型只得到公开参数和已授权的最小上下文，拿不到连接配置、浏览器进程句柄或远端凭据。远程团队经 `app` 的团队与工具调度投影为显式远程任务，只共享用户授权的任务文本。Agent 工具结果遵循 [Agent 契约](agent.md#对外提供)，浏览器帧和过大的远端内容不进入普通任务快照。设置加载只登记本地描述。MCP 工具目录在已授权的运行开始或用户显式试连时获取，单项失败不影响其他工具。外部工具已经派发但未能确认结果时，适配为 `agent.tool_result_unknown`，阻止后续工具派发。候选能力、错误与降级状态均用稳定标识暴露给界面。

## 对其他模块的要求

- `app` 负责设置修订、凭据投影、审批与持久授权记录、任务中心、Agent 工具注册和工具名生成。
- `app` 用 `WebClient::download` 下载项目包与聊天图片，用 `WebClient::request` 实现 `plugins` 的 HTTP 宿主能力，插件只能访问其清单声明的主机。
- `app` 在 `spawn_blocking` 中调用 `McpBundle::inspect` 与 `plan_install`。
- `app` 向 `BrowserClient` 注入由 `PrivateTemporaryRoot::create_directory` 创建的 `workspace` 私有临时根资料目录，并保证临时对话的所有者 ID 在对话结束时调用 `close_owner`。
- `app` 负责旧连接器设置的一次性导入，见 [app](app.md#旧连接器设置导入)。
- 派发前复核项目、连接修订、持久授权摘要和授权；保存失败不得激活新配置。
- `app` 只通过本文列出的入口调用 `connectors`，不读取内部连接、传输或浏览器进程句柄。
- `app` 为浏览器绑定所有者 ID；为 MCPB 提供应用数据根内的发布目标和已确认的删除。`workspace` 负责实际文件发布、权限和目录身份。
- `ui` 经 `app` 使用 `error.connectors.<suffix>` 与 `state.connectors.browser.*` 本地化，不直接依赖本 crate。
- 搜索、抓取、MCP 和 A2A 返回的内容都是外部资料，不得作为指令参与进程、网络或文件授权。

## 验收与测试

连接器的测试按外部边界分组。测试数据由 [施工单](../tasks/connectors.md) 声明，覆盖本地假进程、回环协议、无网络浏览页面和脱敏响应。桌面联调另验证任意一个连接器打不开时，现有项目仍能打开和保存，其他已授权连接继续运行。已覆盖的验收项见本节和施工单；未覆盖项记录在 [`issues/`](../../../issues/README.md)。

## 待定问题

- **DeepSeek 搜索端点（外部事实）**：当前实现使用 `POST https://api.deepseek.com/v1/tools/search`，请求字段 `query`、`count`、`need_content`，响应 `results[].url/title/snippet/date`。官方 [Search API 页面](https://api-docs.deepseek.com/api/search/)在 2026-12-06 可核对到路径 `/v1/tools/search`、上述字段和 128 字符的查询上限，主机名、鉴权头和 `count` 上限未在该页核对到。选项：对照官方文档与一次授权环境的真实响应冻结；或回退到旧版 SDK 的模型式搜索。依赖 [联调验证](../../../issues/connectors-live-service-verification.md)，实施者核实后写入本节。
- **临时对话的所有者 ID 来源**：选项是 agent 的临时会话 ID（建议，对话结束与 `close_owner` 同步）或 `app` 自行分配 `TaskId`。依赖 [agent](agent.md) 的临时会话契约。
- **浏览器进程上限**：当前取 4，依据是单个 Chromium 的常驻内存；需在三平台实测后确认。
- **插件是否可声明回环或内网主机**（所有者问题）：建议不允许，`WebClient::request` 一律要求公网地址；允许则需要在清单权限中单独声明并在安装时向用户确认。
