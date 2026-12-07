# 迁移缺口

本目录每个文件记录一个尚未实现、尚未验证或有意推迟的迁移缺口，文件内说明来龙去脉、影响和建议的收口方式。编写与修复规则见 [`AGENTS.md`](AGENTS.md)。新增缺口时复制现有文件的写法，并在下方索引登记；不要在一个文件里混放多个缺口。

| 文件 | 模块 | 缺口 |
|---|---|---|
| [`agent-automation-model-config.md`](agent-automation-model-config.md) | agent | 自动化运行固定协议和上下文上限，没有解析真实供应商模型配置。 |
| [`agent-cross-platform-verification.md`](agent-cross-platform-verification.md) | agent | 数据根租约、休眠恢复、时区与退出期限只在 macOS 验证。 |
| [`agent-event-resubscribe-coverage.md`](agent-event-resubscribe-coverage.md) | agent | 快照与事件重订阅、落后恢复、在途提问和终态没有并发用例。 |
| [`agent-image-attachment-persistence.md`](agent-image-attachment-persistence.md) | agent | `openflowImageAttachment` 与 `openflowImageOffload` 只读取，没有新图片和预算卸载的写入路径。 |
| [`agent-legacy-fixtures.md`](agent-legacy-fixtures.md) | agent | 旧自动化夹具仍是合成样本，缺少真实录制。 |
| [`agent-lock-poison-panics.md`](agent-lock-poison-panics.md) | agent | 会话状态锁 49 处 `expect`，锁中毒后同一会话的每次调用都 panic。 |
| [`agent-logging-redaction.md`](agent-logging-redaction.md) | agent | 日志字段没有提示词/回复/附件正文/工具参数不泄露的回归测试。 |
| [`agent-mentions-snapshot.md`](agent-mentions-snapshot.md) | agent | 提及没有校验与快照，视频附件没有请求投影。 |
| [`agent-patch-grammar.md`](agent-patch-grammar.md) | agent | `apply_patch` 只支持 Codex 补丁语法的核心子集。 |
| [`agent-prompt-snapshot.md`](agent-prompt-snapshot.md) | agent | 系统提示词条件块、插值和长度上限没有快照验收。 |
| [`agent-reasoning-replay-coverage.md`](agent-reasoning-replay-coverage.md) | agent | 推理回传的供应商/协议/连接修订范围与排除没有自动化验证。 |
| [`agent-run-preparation.md`](agent-run-preparation.md) | agent | 运行准备阶段缺少会话命名、思考档语义、技能命令与资源优先级。 |
| [`agent-run-queue-delivery.md`](agent-run-queue-delivery.md) | agent | 最后一轮的插话和收尾窗口内受理的消息不投递，写入失败时已出队的插话丢失。 |
| [`agent-spawn-wait.md`](agent-spawn-wait.md) | agent | `spawn_agent` 等待子 Agent 结束才返回，缺少并行生成路径。 |
| [`agent-session-list-full-loads.md`](agent-session-list-full-loads.md) | agent | 会话列表逐文件读取完整 JSONL，大会话历史面板开销高。 |
| [`agent-team-definition.md`](agent-team-definition.md) | agent | 团队定义、subAgent 参数与工具中间进度与旧版不一致。 |
| [`agent-team-peer-messaging.md`](agent-team-peer-messaging.md) | agent | 团队 `listAgents`、`sendAgentMessage`、同伴消息持久化和 `inputRequired` 未接入。 |
| [`agent-write-stdin.md`](agent-write-stdin.md) | agent | `write_stdin` 无法向 `exec_command` 留下的会话写入。 |
| [`agent-temporary-session.md`](agent-temporary-session.md) | agent | 缺少供 AI 布景使用的临时会话。 |
| [`agent-text-attachment-inlining.md`](agent-text-attachment-inlining.md) | agent | 纯文本附件正文没有进入上下文，也没有旧版大小/字符上限。 |
| [`app-connectors-boundary.md`](app-connectors-boundary.md) | app | 连接器边界与 app、plugins、workspace 的 HTTP 与审批装配描述不一致。 |
| [`app-connectors-integration.md`](app-connectors-integration.md) | app | `app` 尚未装配连接器设置、授权、任务操作、浏览器视图和 Agent 工具。 |
| [`app-lock-directory-platforms.md`](app-lock-directory-platforms.md) | app | 三平台锁目录已解析，Windows/Linux 的项目锁竞争与 Windows 租约未验证。 |
| [`canvas-app-ui-integration.md`](canvas-app-ui-integration.md) | canvas | GPUI 操作、真实剪贴板令牌、素材授权和冲突/取消联调未验收。 |
| [`canvas-layout-verification.md`](canvas-layout-verification.md) | canvas | 排版只验证单行小图，多行/高组件和三平台 `rust-sugiyama` 几何未覆盖。 |
| [`canvas-performance.md`](canvas-performance.md) | canvas | 2k/5k 节点的解析、编辑、撤销和保存耗时与内存未测。 |
| [`connectors-browser-popup-first-navigation.md`](connectors-browser-popup-first-navigation.md) | connectors | 弹出页首个顶层请求可能绕过导航策略。 |
| [`connectors-browser-profile-temp.md`](connectors-browser-profile-temp.md) | connectors | 浏览器资料目录的启动清扫未接入，删除失败只记 `debug` 日志，Windows 未核对 ACL。 |
| [`connectors-cross-platform-verification.md`](connectors-cross-platform-verification.md) | connectors | MCP 与浏览器子进程只在 macOS 验证。 |
| [`connectors-live-service-verification.md`](connectors-live-service-verification.md) | connectors | 真实 MCP、A2A 和搜索服务未做脱敏联调。 |
| [`connectors-web-tls-verification.md`](connectors-web-tls-verification.md) | connectors | 网页抓取的 TLS 对端校验没有端到端夹具。 |
| [`logging-diagnostics-export.md`](logging-diagnostics-export.md) | logging | 接近容量阈值时诊断导出的耗时、峰值内存、压缩和取消未验证。 |
| [`logging-event-vocabulary.md`](logging-event-vocabulary.md) | logging | logging 的消息与字段白名单写死在代码里，业务 crate 的事件几乎全被丢弃。 |
| [`logging-performance.md`](logging-performance.md) | logging | GPUI 生产负载、队列饱和、慢盘延迟和关键词 `LIKE` 查询未测。 |
| [`logging-platform-coverage.md`](logging-platform-coverage.md) | logging | Windows/Linux 权限、WAL、文件占用、退出期限和断电未实测。 |
| [`providers-anthropic-empty-tool-result-text.md`](providers-anthropic-empty-tool-result-text.md) | providers | Anthropic 工具结果和 assistant 消息会写入空文本块，旧版从不发送。 |
| [`providers-anthropic-redacted-thinking.md`](providers-anthropic-redacted-thinking.md) | providers | Anthropic 流丢弃 `redacted_thinking`，后续请求无法原样回传。 |
| [`providers-builtin-model-scope.md`](providers-builtin-model-scope.md) | providers | 首批内置只覆盖 Seedance 2.5 和 Seedream 5.5，其他模型依赖用户覆盖模型 ID，且没有报价、余额和更新检查。 |
| [`providers-chat-tool-call-index.md`](providers-chat-tool-call-index.md) | providers | Chat Completions 分片缺 `index` 时归入 0，并行工具调用被合并后流以 `BadResponse` 失败。 |
| [`providers-colab-wasm-host.md`](providers-colab-wasm-host.md) | providers | Colab 供应商尚未做成 Rust WIT 组件；`plugins` 的 provider 世界和宿主二进制 HTTP、本地端口权限、配置注入与取消能力未定义。 |
| [`providers-cross-platform-network.md`](providers-cross-platform-network.md) | providers | TLS、代理和取消只在 macOS 本地验证，Windows 和 Linux 没有相同回放结果。 |
| [`providers-legacy-checkpoint.md`](providers-legacy-checkpoint.md) | providers | 完整旧检查点与 `app` 任务记录的恢复链路未验证，旧 Colab 的 `jobId + kind` 恢复数据也未接入。 |
| [`providers-legacy-typescript-migration.md`](providers-legacy-typescript-migration.md) | providers | 旧 `.ts` 供应商文件保留但不可执行，缺少按 ID 选择内置/模板/Wasm 的迁移入口和替代更新流程。 |
| [`providers-performance-metrics.md`](providers-performance-metrics.md) | providers | 首事件延迟、100 MiB 下载峰值内存和取消收尾耗时没有测量记录。 |
| [`providers-real-protocol-fixtures.md`](providers-real-protocol-fixtures.md) | providers | 三协议使用按文档构造的合成 SSE，尚无真实供应商脱敏录像和手动联调证据。 |
| [`node-graph-performance-baseline.md`](node-graph-performance-baseline.md) | node-graph | 2k/5k 帧耗时与端口查询没有和旧版基线对照。 |
| [`node-graph-platform-verification.md`](node-graph-platform-verification.md) | node-graph | Windows 与 Linux 真实窗口输入和渲染未验收。 |
| [`rich-text-ime-candidate-window.md`](rich-text-ime-candidate-window.md) | rich-text | 真实中文输入法候选窗没有三平台验证。 |
| [`rich-text-performance-baseline.md`](rich-text-performance-baseline.md) | rich-text | 10 万字文档与长表格性能没有和旧版基线对照。 |
| [`rich-text-platform-verification.md`](rich-text-platform-verification.md) | rich-text | Windows 与 Linux 真实窗口、输入法和高 DPI 未验收。 |
| [`rich-text-screen-reader-verification.md`](rich-text-screen-reader-verification.md) | rich-text | 表格导航与选区没有用真实屏幕阅读器验证。 |
| [`theme-platform-verification.md`](theme-platform-verification.md) | theme | Windows 与 Linux 的窗口和系统外观未验收。 |
| [`ui-real-window-performance.md`](ui-real-window-performance.md) | ui | 缺少 1000 节点、3000 连线和 100 万字会话的真实窗口基准结果。 |
| [`ui-prototype-verification.md`](ui-prototype-verification.md) | ui | 缺少首轮 114 帧的亮暗截图记录，C6 的两帧需要接入真实视频播放后核对。 |
| [`ui-platform-verification.md`](ui-platform-verification.md) | ui | 缺少 macOS、Windows、Linux 的真机输入法、DPI、菜单、协议转发、单实例和安装生命周期记录。 |
| [`workspace-performance.md`](workspace-performance.md) | workspace | 10 万条枚举、1 GB 读取和别名线性扫描成本未测。 |
| [`workspace-platform-coverage.md`](workspace-platform-coverage.md) | workspace | Windows/Linux、大小写敏感 APFS、ACL、断电和外部修改竞态未验证。 |
| [`workspace-published-file-mode.md`](workspace-published-file-mode.md) | workspace | 写入接口缺 WriteOptions 与 owner_only，复制、导入和解包的发布模式没有统一测试。 |

模块文档和施工单不再重复缺口记录；本目录是唯一入口。
