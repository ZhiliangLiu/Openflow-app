# `connectors`

> 状态：契约草案　优先级：P2　负责 agent：未分配　类型：业务 crate　位置：`crates/connectors/`

## 职责

**出站**连接外部能力的客户端，把它们暴露为一致的"可调用能力"，由 `app` 包装成 Agent 工具。

- **MCP 客户端**：连接外部 MCP 服务（标准输入输出与 Streamable HTTP），列出与调用工具、资源、提示；连接生命周期、重连、取消、超时。
- **A2A 客户端**：连接远程 Agent（出站），发送任务、接收流式更新、补充输入、取消。
- **浏览器（CDP）**：启动或连接 Chromium，页面导航、读取、点击、输入、截图、执行页面脚本、等待。
- **网页搜索与抓取**：搜索引擎查询，抓取网页并抽取正文转 Markdown。

入站的 MCP 与 A2A 服务**不迁移**（见 `../AGENTS.md`）。

## master 参考

路径相对仓库根目录，用 `git show master:<路径>` 查看。

| 路径 | 内容 | 保留 | 丢弃 |
|---|---|---|---|
| `packages/mcp/src/client.ts`、`apps/server/src/utils/mcp/servers.ts` | `mcpServerSchema`、`SavedMcpServer`、`connectMcpServer`、`importMcpServers`、`createMcpAgentTools` | 配置和导入形状、服务 ID、禁用状态、连接缓存与隔离故障 | 独立 HTTP+SSE 客户端，旧记录按下方规则保留 |
| `packages/mcp/src/stdio.ts`、`packages/mcp/src/index.ts`、`apps/server/src/utils/mcp/runtime.ts` | `stdio.ts` 的内置 HTTP 桥接使用 `StreamableHTTPClientTransport`，`createMcpRouter` 使用 `NodeStreamableHTTPServerTransport` | 内置外连使用官方 Rust SDK 的支持传输 | 旧进程间桥接与入站路由 |
| `apps/server/src/agent/a2a/`（`index.ts`、`settings.ts`）、`routes/agents/a2a/` | **入站** A2A 服务（任务保存在内存，重启后重新发起；认证；工作区解析）；`A2aSettings` | 无（入站） | 全部入站 |
| `apps/server/src/agent/teams/remote.ts`、`apps/server/src/utils/teams/index.ts` 中的 `RemoteTeam` | 出站：`runRemoteTeam` 通过 A2A 使用 JSON-RPC；`remoteConnections` 位于 JSON 根 | 远程连接的保存格式与调用方式 | 无 |
| `apps/server/src/utils/browser/index.ts`、`routes/browser/`、`packages/tools/browser/src/`（`client.ts`、`host.ts`、`protocol.ts`、`index.ts`） | 浏览器能力：宿主与客户端通过协议通信，由面板展示 | 工具的操作集合与参数；安全规则（本机浏览器、域限制）以代码为准 | `browserPanel.vue`（`ui`）、宿主 HTTP 协议 |
| `packages/tools/webSearch/src/index.ts` | 搜索：请求取消用信号销毁请求并竞速返回 | 参数与结果形状 | `needle` 取消 workaround |
| `packages/tools/webFetch/src/index.ts` | 抓取：只提取静态 HTML 正文，需要 JS 渲染的页面另接浏览器；**不提供内网隔离**，DNS 与代理交给运行环境以兼容 Fake-IP | 提取规则；"不做内网隔离"是已知取舍，新版需要重新决定（见待定问题） | 无 |
| `apps/server/src/utils/conf/index.ts`、`apps/server/src/utils/mcp/dxt.ts` | `conf` 根层级与 `removeMcpBundle` | `mcpServers` 数组、`mcpBundles` 的服务 ID → 包 ID 映射及 `mcpBundles/` 目录 | JS 配置库 |

## 边界（不做什么）

- **不做入站服务**：不监听端口，不提供 MCP 或 A2A 服务器。
- **不决定哪些工具可用**：把连接器能力注册成 Agent 工具、权限提示、用户授权在 `app` 与 `ui`。
- **不渲染浏览器画面**：截图以字节返回；内嵌浏览器面板不在计划内（见待定问题）。
- **不存储凭据**：服务器配置与密钥由 `app` 通过 `workspace` 存取，本模块只在内存里用 `Secret` 持有。
- **不依赖其他业务 crate**。

## 允许的依赖

内部：`types`、`logging`。第三方：

| 用途 | 选型 | 说明 |
|---|---|---|
| MCP | `rmcp`（官方 Rust SDK） | 客户端；传输：标准输入输出（子进程）与 Streamable HTTP |
| A2A | 官方 [A2A Rust SDK](https://a2a-protocol.org/latest/sdk/rust/) 的 [`a2a-client-lf`](https://docs.rs/crate/a2a-client-lf/latest) | 先用旧远端团队记录验证 Agent Card、JSON-RPC 流式与非流式响应、补充输入、查任务及取消 |
| 浏览器 | `chromiumoxide` | 异步，和 `tokio` 一致 |
| 抓取与抽取 | `reqwest`、`scraper`、`htmd`（HTML 转 Markdown） | 静态 HTML 正文抽取 |
| 搜索 | 各搜索引擎的 HTTP 接口，经 `reqwest` | 具体引擎见待定问题 |
| 子进程 | `tokio::process` | MCP 标准输入输出服务；进程树终止 |

MCP stdio 仅为用户配置的外部 MCP 服务启动子进程，经 `app` 的既有授权流程。依赖核查见 [迁移方案 §3](../MIGRATION_PLAN.md#3-模块迁移与依赖选型)。

## 设计

### 统一能力形状

每个连接器暴露 `Capability` 列表（名称、描述、参数 JSON Schema、是否只读、执行模式），`app` 把它们包装成 `agent::Tool`。调用返回 JSON 值与可选的二进制附件（截图）。

### 连接生命周期

- MCP 与 A2A 连接按配置懒连接，断线重连有退避上限。MCP 缓存 `list_tools` 结果并响应变更通知。A2A 已发送任务的流断开时，按已有远端任务 ID 查询状态。无 ID 时报告状态未知，并保留上下文，禁止自动重发有副作用的消息。
- MCP 仅通过 `rmcp` 建立 stdio 与 Streamable HTTP。读到旧 `transport: "sse"` 时，列表和编辑入口显示升级提示，测试连接和 Agent 能力注册均跳过该配置，直接连接请求返回 `LegacySseUpgradeRequired`。保留旧记录的 `enabled` 和原始字段，用户显式改为支持的端点后才连接。Streamable HTTP 自身的 SSE 响应流仍由 SDK 处理。若发现内置出站路径依赖独立 SSE，实现时用 SDK 支持的传输重写并加入回归测试。
- 浏览器会话绑定到一个任务或会话；任务结束或取消时关闭页面；浏览器进程在最后一个会话结束后空闲超时关闭；应用退出时确保关闭。
- 所有调用带 `CancellationToken` 与超时；取消时中止请求，必要时终止子进程树。

### 安全

- MCP stdio 命令以参数数组启动，不经过 shell；环境变量显式传入。
- 浏览器：使用独立的用户数据目录；可配置允许的域名；下载与文件对话框默认拒绝。
- 抓取：限制响应大小、重定向次数、内容类型；默认拒绝回环与内网地址（是否放开见待定问题）。
- 凭据只以 `Secret` 在内存中存在，不进入日志。

## 契约（Contracts）

状态：**草案，未冻结**。

### 对外提供

```rust
pub struct Connectors { }
impl Connectors {
    pub fn new(config: ConnectorsConfig) -> Self;
    pub async fn mcp_connect(&self, server: McpServerConfig, cancel: CancellationToken) -> Result<McpConnection, ConnectorError>;
    pub async fn a2a_connect(&self, remote: RemoteAgentConfig, cancel: CancellationToken) -> Result<A2aConnection, ConnectorError>;
    pub async fn browser(&self, options: BrowserOptions, cancel: CancellationToken) -> Result<BrowserSession, ConnectorError>;
    pub async fn web_search(&self, query: SearchQuery, cancel: CancellationToken) -> Result<SearchResults, ConnectorError>;
    pub async fn web_fetch(&self, request: FetchRequest, cancel: CancellationToken) -> Result<FetchedPage, ConnectorError>;
}

pub struct McpConnection { }
impl McpConnection {
    pub fn capabilities(&self) -> Vec<Capability>;
    pub async fn call(&self, name: &str, arguments: serde_json::Value, cancel: CancellationToken) -> Result<CallOutput, ConnectorError>;
    pub async fn resources(&self) -> Result<Vec<ResourceInfo>, ConnectorError>;
    pub async fn read_resource(&self, uri: &str) -> Result<ResourceContent, ConnectorError>;
    pub fn changes(&self) -> ConnectionChanges;
    pub async fn close(self);
}

pub struct A2aConnection { }
impl A2aConnection {
    pub fn card(&self) -> &AgentCard;
    pub fn send(&self, message: A2aMessage, cancel: CancellationToken) -> (TaskId, impl Stream<Item = A2aEvent>);
    pub async fn provide_input(&self, task: &TaskId, input: A2aMessage) -> Result<(), ConnectorError>;
}

pub struct BrowserSession { }
impl BrowserSession {
    pub async fn navigate(&self, url: &str) -> Result<PageSnapshot, ConnectorError>;
    pub async fn snapshot(&self) -> Result<PageSnapshot, ConnectorError>;
    pub async fn click(&self, target: ElementRef) -> Result<(), ConnectorError>;
    pub async fn type_text(&self, target: ElementRef, text: &str) -> Result<(), ConnectorError>;
    pub async fn screenshot(&self, options: ScreenshotOptions) -> Result<Vec<u8>, ConnectorError>;
    pub async fn evaluate(&self, script: &str) -> Result<serde_json::Value, ConnectorError>;
    pub async fn close(self);
}

pub struct Capability { pub name: String, pub description: String, pub parameters: serde_json::Value, pub read_only: bool }
```

具体操作集合以 `packages/tools/browser/src/protocol.ts` 为准，读完后补全。

### 需要的端口

| 端口 | 由谁实现 | 作用 |
|---|---|---|
| `ApprovalPrompt` | `app` → `ui` | 启动外部命令、导航到新域、执行页面脚本前的用户确认（若需要） |

### 事件与错误

`ConnectorError`（稳定码）：`connectors.not_connected`、`connectors.connect_failed`、`connectors.server_exited`、`connectors.timeout`、`connectors.protocol_error`、`connectors.tool_error`（工具自己报错，带原因）、`connectors.blocked`（被安全策略拒绝，如内网地址）、`connectors.too_large`、`connectors.browser_missing`（找不到 Chromium，`ui` 引导安装）、`connectors.cancelled`、`connectors.legacy_sse_upgrade_required`（`LegacySseUpgradeRequired`，由 `ui` 显示升级提示）。

### 数据格式

- `settings.json` 根层级保留 `mcpServers`（数组）、`mcpBundles`（服务 ID → 安装包 ID 映射）、`remoteConnections`（名称 → 记录映射）及未知字段。根层级的 `a2a` 是旧入站设置，保留原数据供往返。
- `SavedMcpServer` 的公共字段为 `id`、`name`、`enabled`、`transport`。stdio 保存 `command`、可选 `args`、`env`、`cwd`。HTTP 与旧 SSE 保存 `url`、可选 `headers`。外部导入的 `{ "mcpServers": { ... } }` 是以名称为键的配置映射，与磁盘上的数组分开处理。导入的 `streamable-http` 规范化为旧磁盘值 `http`。
- 本模块不写文件。

### 并发与线程

全部 `async` 在 `tokio`；一个连接可被并发调用，浏览器会话内的操作串行化；子进程输出在后台任务读取，缓冲有界；不阻塞调用线程。

### 稳定性

`Capability` 结构稳定；操作集合与错误为 `#[non_exhaustive]`。

## 对其他模块的要求

- `app` 把能力注册为工具，把 `ApprovalPrompt` 接到 `ui`，并负责持久化服务器配置。
- 日志：服务器名称（用户命名）、连接状态、调用名与耗时；**不记录**参数、返回内容、网页文本、截图、凭据与完整 URL 查询串。

## 验收与测试

以下验收待实现。运行 `cargo test -p connectors`，使用本地假服务器与假子进程：

- **MCP**：用内置的假 MCP 服务器（stdio 与 HTTP）测试列工具、调用、资源、变更通知、取消、超时、服务器崩溃重连、参数含特殊字符的命令启动（不经 shell）。
- **A2A**：假远程 Agent 的任务流、补充输入、取消、断线。
- **浏览器**：本地静态页面测试导航、点击、输入、截图、脚本；浏览器缺失的错误；取消后无残留进程；需要 Chromium 的用例标记为需要环境，CI 可跳过并说明。
- **搜索与抓取**：假服务器返回固定 HTML；正文抽取与 `htmd` 转换快照；响应大小、重定向、内容类型限制；内网与回环拒绝。
- **安全**：密钥不出现在日志与错误里；URL 查询参数在日志中被遮蔽。
- **兼容**：旧设置根层级中三种 MCP 传输和远端团队记录往返，保留未知字段和包映射。假 stdio、Streamable HTTP 服务器可连接，含 SSE 响应的 Streamable HTTP 正常运行。旧 SSE 在加载、连接测试、自动重连及工具注册均产生零次连接，只在手动升级后联通。内置 HTTP 桥接客户端的使用路径用同一测试验证。

## 待定问题

- **抓取的内网策略**：旧版"不提供内网隔离"。建议新版默认拒绝回环与私有地址，可在设置中放开；需所有者确认，且要兼容 Fake-IP 代理。
- **搜索引擎**：旧版 `webSearch` 用的是哪些引擎与是否需要密钥，读完源码后列出。
- **内嵌浏览器画面**：旧版 `browserPanel.vue` 有面板；新版是否要在 GPUI 内显示页面（需要 WebView，与"无 WebView"冲突），建议只返回截图与结构快照。
- **浏览器二进制来源**：使用系统 Chrome/Edge，或下载固定版本。
