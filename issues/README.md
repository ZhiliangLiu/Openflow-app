# 迁移缺口

本目录每个文件记录一个尚未实现、尚未验证或有意推迟的迁移缺口，文件内说明来龙去脉、影响和建议的收口方式。编写与修复规则见 [`AGENTS.md`](AGENTS.md)。新增缺口时复制现有文件的写法，并在下方索引登记；不要在一个文件里混放多个缺口。

| 文件 | 模块 | 缺口 |
|---|---|---|
| [`agent-automation-model-config.md`](agent-automation-model-config.md) | agent | 自动化运行固定协议和上下文上限，没有解析真实供应商模型配置。 |
| [`agent-automation-serial-dispatch.md`](agent-automation-serial-dispatch.md) | agent | 自动化调度器串行等待单次运行收尾，其他到期任务被阻塞。 |
| [`agent-automation-tool.md`](agent-automation-tool.md) | agent | 缺少 manageAutomation 工具，模型不能管理自动化。 |
| [`agent-corrupted-session-projection.md`](agent-corrupted-session-projection.md) | agent | 损坏会话只返回只读摘要，没有可确认条目的部分历史。 |
| [`agent-cross-platform-verification.md`](agent-cross-platform-verification.md) | agent | 数据根租约、休眠恢复、时区与退出期限只在 macOS 验证。 |
| [`agent-event-resubscribe-coverage.md`](agent-event-resubscribe-coverage.md) | agent | 快照与事件重订阅、落后恢复、在途提问和终态没有并发用例。 |
| [`agent-image-attachment-persistence.md`](agent-image-attachment-persistence.md) | agent | `openflowImageAttachment` 与 `openflowImageOffload` 只读取，没有新图片和预算卸载的写入路径。 |
| [`agent-legacy-fixtures.md`](agent-legacy-fixtures.md) | agent | 旧会话与自动化夹具仍是合成样本，缺少真实录制和压缩/CJK 对照。 |
| [`agent-logging-redaction.md`](agent-logging-redaction.md) | agent | 日志字段没有提示词/回复/附件正文/工具参数不泄露的回归测试。 |
| [`agent-mentions-snapshot.md`](agent-mentions-snapshot.md) | agent | 提及没有校验与快照，视频附件没有请求投影。 |
| [`agent-pi-patch-coverage.md`](agent-pi-patch-coverage.md) | agent | Pi 补丁的队列、取消、重试、压缩和 CJK 估算行为没有逐条用例。 |
| [`agent-prompt-snapshot.md`](agent-prompt-snapshot.md) | agent | 系统提示词条件块、插值和长度上限没有快照验收。 |
| [`agent-reasoning-replay-coverage.md`](agent-reasoning-replay-coverage.md) | agent | 推理回传的供应商/协议/连接修订范围与排除没有自动化验证。 |
| [`agent-retry-deadline.md`](agent-retry-deadline.md) | agent | 重试等待没有上限，插话唤醒后仍重发旧请求。 |
| [`agent-retry-fragment-persistence.md`](agent-retry-fragment-persistence.md) | agent | 失败 assistant 片段没有持久化，重试成功后也不写 `openflowRetriedMessage`。 |
| [`agent-run-preparation.md`](agent-run-preparation.md) | agent | 运行准备阶段缺少会话命名、思考档语义、技能命令与资源优先级。 |
| [`agent-runtime-state-release.md`](agent-runtime-state-release.md) | agent | 会话与运行状态没有关闭/清理路径，长期运行会持续增长。 |
| [`agent-session-list-full-loads.md`](agent-session-list-full-loads.md) | agent | 会话列表逐文件读取完整 JSONL，大会话历史面板开销高。 |
| [`agent-team-definition.md`](agent-team-definition.md) | agent | 团队定义、subAgent 参数与工具中间进度与旧版不一致。 |
| [`agent-team-peer-messaging.md`](agent-team-peer-messaging.md) | agent | 团队 `listAgents`、`sendAgentMessage`、同伴消息持久化和 `inputRequired` 未接入。 |
| [`agent-temporary-session.md`](agent-temporary-session.md) | agent | 缺少供 AI 布景使用的临时会话。 |
| [`agent-text-attachment-inlining.md`](agent-text-attachment-inlining.md) | agent | 纯文本附件正文没有进入上下文，也没有旧版大小/字符上限。 |
| [`agent-token-rate-timing.md`](agent-token-rate-timing.md) | agent | `openflowTiming` 的 `decodeMs` 恒为 0，`tokens_per_second` 不可用。 |
| [`agent-tool-scope-and-provider.md`](agent-tool-scope-and-provider.md) | agent | 宿主工具是静态列表，内置工具没有按会话作用域注册。 |
| [`app-agent-port-integration.md`](app-agent-port-integration.md) | app | `app` 尚未装配 Agent 宿主端口、模型流、画布工具和集成验收。 |
| [`app-canvas-lock-latency.md`](app-canvas-lock-latency.md) | app | 画布命令和视图克隆在应用状态锁内同步执行，大画布可能阻塞 GPUI 线程。 |
| [`app-connectors-boundary.md`](app-connectors-boundary.md) | app | 连接器边界与 app、plugins、workspace 的 HTTP 与审批装配描述不一致。 |
| [`app-connectors-integration.md`](app-connectors-integration.md) | app | `app` 尚未装配连接器设置、授权、任务操作、浏览器视图和 Agent 工具。 |
| [`app-contract-alignment.md`](app-contract-alignment.md) | app | app 公开契约与连接器、任务与设置契约不一致。 |
| [`app-legacy-connector-import.md`](app-legacy-connector-import.md) | app | 旧连接器设置没有导入流程。 |
| [`app-lock-directory-platforms.md`](app-lock-directory-platforms.md) | app | 项目锁目录硬编码 macOS 路径，Windows/Linux 未实现。 |
| [`app-master-route-entrypoints.md`](app-master-route-entrypoints.md) | app | master 的工作区文件、导出、下载与桌面入口没有 app 入口。 |
| [`app-project-lifecycle-coverage.md`](app-project-lifecycle-coverage.md) | app | 缺少新建项目、重定位、移出最近列表和离开项目时的在途操作协调。 |
| [`app-project-location-ancestors.md`](app-project-location-ancestors.md) | app | 项目根可以是数据目录、锁目录或启动记录目录的祖先。 |
| [`app-runtime-bridge.md`](app-runtime-bridge.md) | app | app 在 GPUI 执行器上调用会触发 Tokio panic。 |
| [`app-startup-degrade.md`](app-startup-degrade.md) | app | 日志初始化失败阻止启动，且锁目录先于日志解析。 |
| [`app-watcher-refresh-scope.md`](app-watcher-refresh-scope.md) | app | 文件监听对所有变更刷新全部已打开画布，且不区分大小写规则。 |
| [`canvas-app-ui-integration.md`](canvas-app-ui-integration.md) | canvas | GPUI 操作、真实剪贴板令牌、素材授权和冲突/取消联调未验收。 |
| [`canvas-clipboard-data-patches.md`](canvas-clipboard-data-patches.md) | canvas | 剪贴板只接受文本快照，节点复制钩子的数据补丁和引用键缺失。 |
| [`canvas-group-order.md`](canvas-group-order.md) | canvas | `FinishGroupDrag` 不重排扁平节点列表，旧版顺序语义未验证。 |
| [`canvas-layout-verification.md`](canvas-layout-verification.md) | canvas | 排版只验证单行小图，多行/高组件和三平台 `rust-sugiyama` 几何未覆盖。 |
| [`canvas-legacy-fixtures.md`](canvas-legacy-fixtures.md) | canvas | 旧画布和旧 Dagre 布局只有合成夹具，真实文件未验证。 |
| [`canvas-legacy-number-precision.md`](canvas-legacy-number-precision.md) | canvas | 编辑旧画布后异常大数或特殊数字字面量会被归一化。 |
| [`canvas-missing-commands.md`](canvas-missing-commands.md) | canvas | 缺少 DuplicateNodes、PatchNodeData 和 SetNodeStyle 命令。 |
| [`canvas-performance.md`](canvas-performance.md) | canvas | 2k/5k 节点的解析、编辑、撤销和保存耗时与内存未测。 |
| [`canvas-snapshot-sharing.md`](canvas-snapshot-sharing.md) | canvas | 会话每次发布快照都深拷贝整份文档。 |
| [`canvas-undo-atomicity.md`](canvas-undo-atomicity.md) | canvas | 撤销与重做不是原子的，且内容修订号不对外公开。 |
| [`connectors-a2a-run-response-limit.md`](connectors-a2a-run-response-limit.md) | connectors | A2A 运行响应和 SSE 事件没有解析前 8 MiB 上限。 |
| [`connectors-browser-cdp-message-limit.md`](connectors-browser-cdp-message-limit.md) | connectors | 浏览器缺少 CDP 消息解析前 8 MiB 上限。 |
| [`connectors-browser-popup-first-navigation.md`](connectors-browser-popup-first-navigation.md) | connectors | 弹出页首个顶层请求可能绕过导航策略。 |
| [`connectors-browser-profile-temp.md`](connectors-browser-profile-temp.md) | connectors | 浏览器资料目录不在私有临时根下原子创建。 |
| [`connectors-browser-tls-ignored.md`](connectors-browser-tls-ignored.md) | connectors | 浏览器默认忽略 HTTPS 证书错误。 |
| [`connectors-close-deadline.md`](connectors-close-deadline.md) | connectors | McpClient::close 顺序关闭连接且不受期限约束。 |
| [`connectors-credential-model.md`](connectors-credential-model.md) | connectors | MCP 凭据有三条进入连接的路径，与统一的 Secret 模型不一致。 |
| [`connectors-cross-platform-verification.md`](connectors-cross-platform-verification.md) | connectors | MCP 与浏览器子进程只在 macOS 验证。 |
| [`connectors-durable-approval.md`](connectors-durable-approval.md) | connectors | 连接器授权没有按配置摘要持久化。 |
| [`connectors-live-service-verification.md`](connectors-live-service-verification.md) | connectors | 真实 MCP、A2A 和搜索服务未做脱敏联调。 |
| [`connectors-mcp-host-contract.md`](connectors-mcp-host-contract.md) | connectors | MCP 导入整批拒绝 sse 条目，且 McpTool 携带应用侧工具名。 |
| [`connectors-mcp-stdio-test-server.md`](connectors-mcp-stdio-test-server.md) | connectors | MCP stdio 集成测试使用 Unix shell 假服务。 |
| [`connectors-mcpb-compat.md`](connectors-mcpb-compat.md) | connectors | MCPB 只接受清单 0.3 与 0.4，且没有运行时探测。 |
| [`connectors-mcpb-signature-status.md`](connectors-mcpb-signature-status.md) | connectors | MCPB 预览不报告包签名状态。 |
| [`connectors-web-egress.md`](connectors-web-egress.md) | connectors | 网页能力没有代理模式、受限下载和插件 HTTP 出口。 |
| [`connectors-web-tls-verification.md`](connectors-web-tls-verification.md) | connectors | 网页抓取的 TLS 对端校验没有端到端夹具。 |
| [`logging-diagnostics-export.md`](logging-diagnostics-export.md) | logging | 接近容量阈值时诊断导出的耗时、峰值内存、压缩和取消未验证。 |
| [`logging-event-vocabulary.md`](logging-event-vocabulary.md) | logging | logging 的消息与字段白名单写死在代码里，业务 crate 的事件几乎全被丢弃。 |
| [`logging-export-contract.md`](logging-export-contract.md) | logging | logging 诊断导出写入调用方指定目录，缺少上界、记录上限和取消。 |
| [`logging-filter-precedence.md`](logging-filter-precedence.md) | logging | logging 的 OPENFLOW_LOG 只在初始化时生效，且非法值使初始化失败。 |
| [`logging-performance.md`](logging-performance.md) | logging | GPUI 生产负载、队列饱和、慢盘延迟和关键词 `LIKE` 查询未测。 |
| [`logging-platform-coverage.md`](logging-platform-coverage.md) | logging | Windows/Linux 权限、WAL、文件占用、退出期限和断电未实测。 |
| [`logging-query-project-filter.md`](logging-query-project-filter.md) | logging | logging 查询不能按项目筛选。 |
| [`logging-run-evidence-api.md`](logging-run-evidence-api.md) | logging | logging 的运行证据没有完整的公共接口：panic 标记不可读、图形后端无法写入。 |
| [`logging-startup-failure-file.md`](logging-startup-failure-file.md) | logging | logging 初始化失败后没有任何可见记录。 |
| [`providers-builtin-model-scope.md`](providers-builtin-model-scope.md) | providers | 首批内置只覆盖 Seedance 2.5 和 Seedream 5.5，其他模型依赖用户覆盖模型 ID，且没有报价、余额和更新检查。 |
| [`providers-builtin-ui-localization.md`](providers-builtin-ui-localization.md) | providers | 内置火山供应商的规则标题、校验消息和说明是 crate 内的中文文案，没有走 `ui` 的本地化键。 |
| [`providers-colab-wasm-host.md`](providers-colab-wasm-host.md) | providers | Colab 供应商尚未做成 Rust WIT 组件；`plugins` 的 provider 世界和宿主二进制 HTTP、本地端口权限、配置注入与取消能力未定义。 |
| [`providers-cross-platform-network.md`](providers-cross-platform-network.md) | providers | TLS、代理和取消只在 macOS 本地验证，Windows 和 Linux 没有相同回放结果。 |
| [`providers-download-validation.md`](providers-download-validation.md) | providers | 媒体产物下载未执行期限、重定向与内容校验规则。 |
| [`providers-files-upload.md`](providers-files-upload.md) | providers | 文本请求缺少 DeepSeek 文件上传与缓存。 |
| [`providers-legacy-checkpoint.md`](providers-legacy-checkpoint.md) | providers | 完整旧检查点与 `app` 任务记录的恢复链路未验证，旧 Colab 的 `jobId + kind` 恢复数据也未接入。 |
| [`providers-legacy-typescript-migration.md`](providers-legacy-typescript-migration.md) | providers | 旧 `.ts` 供应商文件保留但不可执行，缺少按 ID 选择内置/模板/Wasm 的迁移入口和替代更新流程。 |
| [`providers-performance-metrics.md`](providers-performance-metrics.md) | providers | 首事件延迟、100 MiB 下载峰值内存和取消收尾耗时没有测量记录。 |
| [`providers-plugin-config-binding.md`](providers-plugin-config-binding.md) | providers | 插件供应商的配置与密钥没有绑定到实例。 |
| [`providers-read-only-retries.md`](providers-read-only-retries.md) | providers | 报价、余额等只读请求没有按规格对瞬时错误、429 和 5xx 做两次重试。 |
| [`providers-real-protocol-fixtures.md`](providers-real-protocol-fixtures.md) | providers | 三协议使用按文档构造的合成 SSE，尚无真实供应商脱敏录像和手动联调证据。 |
| [`providers-recovery-semantics.md`](providers-recovery-semantics.md) | providers | 媒体任务的恢复与检查点保存失败语义不一致。 |
| [`providers-request-coverage.md`](providers-request-coverage.md) | providers | 文本与媒体请求缺少旧版的字段、上限与错误细节。 |
| [`providers-signed-url-refresh.md`](providers-signed-url-refresh.md) | providers | 签名产物 URL 过期后不会用检查点里的远端任务 ID 重新查询刷新，Seedance 恢复可能因此失败。 |
| [`providers-template-v1-limits.md`](providers-template-v1-limits.md) | providers | 模板 v1 不支持 POST 轮询、动态认证/签名、模型列表、取消和幂等重放，复杂供应商必须走内置或 Wasm。 |
| [`types-interrupted-resumability.md`](types-interrupted-resumability.md) | types | TaskEvent::Interrupted 不带可恢复标记和原因。 |
| [`types-text-format-characters.md`](types-text-format-characters.md) | types | ExternalMessage 和错误参数文本保留双向控制与不可见格式字符。 |
| [`workspace-contract-gaps.md`](workspace-contract-gaps.md) | workspace | workspace 缺数据目录、素材库、私有临时根和删除身份的公开接口。 |
| [`workspace-executable-archive.md`](workspace-executable-archive.md) | workspace | 缺少可执行包暂存、目录树检查和删除身份比对。 |
| [`workspace-hard-link-alias.md`](workspace-hard-link-alias.md) | workspace | 同一 inode 多硬链接的别名拼写被拒绝，用户路径和替代方案未定义。 |
| [`workspace-legacy-fixtures.md`](workspace-legacy-fixtures.md) | workspace | 旧设置和旧项目包只有合成夹具，真实旧版数据未验证。 |
| [`workspace-performance.md`](workspace-performance.md) | workspace | 10 万条枚举、1 GB 读取和别名线性扫描成本未测。 |
| [`workspace-platform-coverage.md`](workspace-platform-coverage.md) | workspace | Windows/Linux、大小写敏感 APFS、ACL、断电和外部修改竞态未验证。 |
| [`workspace-project-export.md`](workspace-project-export.md) | workspace | workspace 没有项目导出 ZIP 和克隆目录命名。 |
| [`workspace-published-file-mode.md`](workspace-published-file-mode.md) | workspace | 写入接口缺 WriteOptions 与 owner_only，复制、导入和解包的发布模式没有统一测试。 |
| [`workspace-registry-rename-scenes.md`](workspace-registry-rename-scenes.md) | workspace | ProjectRegistry 缺改名和场景登记操作。 |
| [`workspace-settings-external-change.md`](workspace-settings-external-change.md) | workspace | SettingsStore 缺修订号查询、条件写入和外部修改监听。 |
| [`workspace-structural-alias-intersection.md`](workspace-structural-alias-intersection.md) | workspace | 尚不存在叶子的别名拼写不共享结构许可，可能并发执行相交操作。 |
| [`workspace-temporary-file-visibility.md`](workspace-temporary-file-visibility.md) | workspace | 暂存文件和目录对枚举与监听可见，遗留暂存物无清理。 |

模块文档和施工单不再重复缺口记录；本目录是唯一入口。
