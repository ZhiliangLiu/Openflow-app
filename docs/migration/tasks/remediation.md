# 设计修订施工单

## 1. 概览

本施工单把已交付模块（logging、types、workspace、canvas、providers、agent、connectors、app）在设计修订后的代码改动拆成可独立执行的任务。每个任务落实对应模块规格中的一段设计，并关闭 `issues/` 中的一个或多个缺口。各模块原施工单（[logging](logging.md)、[types](types.md)、[workspace](workspace.md)、[canvas](canvas.md)、[providers](providers.md)、[agent](agent.md)、[connectors](connectors.md)、[app](app.md)）仍描述首次交付的构建步骤；两者冲突时以模块规格和本施工单为准。

设计来源：[logging](../modules/logging.md)、[types](../modules/types.md)、[workspace](../modules/workspace.md)、[canvas](../modules/canvas.md)、[providers](../modules/providers.md)、[agent](../modules/agent.md)、[connectors](../modules/connectors.md)、[app](../modules/app.md)。缺口清单见 [issues/README.md](../../../issues/README.md)，本文件不重复缺口描述。

## 2. 实施者规则

- 在独立 worktree（基于 `rust`）里实施，只修改任务“文件”栏列出的路径。
- 代码、示例签名和测试中不写任何注释；生产代码不用 `unwrap`、`expect`、`panic!`、`todo!`、`unreachable!`、`unsafe`。
- 不新增依赖。需要新增的依赖已在对应任务中点名（CN-4 的 `async-trait`、CN-10 的 dev-dependencies），其余一律不加；确需新依赖时停止并说明。
- 日志只用 `logging::{error,warn,info,debug,trace}!`，消息写作已登记的事件名；绝不记录密钥或用户内容。业务 crate 不产生 UI 字符串，错误用稳定码，`ui` 负责本地化。
- 修复完成时，同一变更里把对应 issue 文件移入 `archive/issues/`、从 `issues/README.md` 删除对应行，并确认模块规格与代码一致（见 [issues/AGENTS.md](../../../issues/AGENTS.md#修复规则)）。不新增 issue、TODO 或 `shortcut:` 注释。
- 用本文件列出的命令验证；命令失败时修复，不要放宽检查。

## 3. 依赖图与并行

波次：1 契约与脚手架，2 模块内修复，3 app 装配，4 验证与收口。同一波次内，前置栏列出的任务必须先完成；没有前置关系且文件互不相交的任务可并行。共享文件（`Cargo.toml`、`Cargo.lock`、crate 根模块）只由脚手架任务编辑。

| 波次 | 内容 | 任务 |
|---|---|---|
| 1 | 契约与脚手架 | TYP-1、TYP-2、LOG-1、WS-1、CV-1、PRV-1、AG-1、AG-2、CN-1、CN-2、CN-3、APP-1 |
| 2 | 模块内修复 | LOG-2、LOG-3、LOG-4、LOG-5、WS-2、WS-3、WS-4、WS-5、WS-6、WS-7、WS-8、CV-2、CV-3、CV-4、CV-5、CV-6、PRV-2、PRV-3、PRV-4、PRV-5、AG-3、AG-4、AG-5、AG-6、AG-7、AG-8、AG-9、CN-4、CN-5、CN-6、CN-7、APP-2、APP-3 |
| 3 | app 装配 | APP-4、APP-5、APP-6、APP-7、APP-8、APP-9、APP-11 |
| 4 | 验证与收口 | LOG-6、LOG-7、LOG-8、LOG-9、WS-9、WS-10、WS-11、CV-7、CV-8、CV-9、PRV-6、PRV-7、PRV-8、PRV-9、AG-10、AG-11、AG-12、AG-13、AG-14、CN-8、CN-9、CN-10、APP-10 |

| 任务 | 模块 | 波次 | 前置 | 触及的 crates 文件 |
|---|---|---|---|---|
| TYP-1 | types | 1 | 无 | `crates/types/src/task.rs` |
| TYP-2 | types | 1 | 无 | `crates/types/src/error.rs`、`crates/types/tests/types.rs` |
| LOG-1 | logging | 1 | 无 | `crates/logging/src/contracts.rs`、`crates/logging/src/handle.rs`、`crates/logging/src/diagnostics.rs`（仅编译适配）、`crates/logging/src/database.rs`（仅编译适配）、`crates/logging/tests/logging.rs`（仅编译适配） |
| LOG-2 | logging | 2 | LOG-1 | `crates/logging/src/redact.rs`、`crates/logging/src/layer.rs` |
| LOG-3 | logging | 2 | LOG-1、LOG-2、LOG-4、LOG-5 | `crates/logging/src/handle.rs`、`crates/logging/tests/logging.rs` |
| LOG-4 | logging | 2 | LOG-1 | `crates/logging/src/database.rs`、`crates/logging/src/writer.rs` |
| LOG-5 | logging | 2 | LOG-1、LOG-4 | `crates/logging/src/diagnostics.rs` |
| LOG-6 | logging | 4 | LOG-3、LOG-5 | `crates/logging/src/diagnostics.rs`（仅 `#[cfg(test)]` 模块） |
| LOG-7 | logging | 4 | LOG-2、LOG-3、LOG-4 | `crates/logging/tests/load.rs`（创建）、`crates/logging/src/database.rs`（仅 `#[cfg(test)]` 模块） |
| LOG-8 | logging | 4 | LOG-3 | `crates/logging/tests/platform.rs`（创建）、`crates/logging/tests/power_loss.rs`（创建） |
| LOG-9 | logging | 4 | LOG-3、WS-8、CV-6、PRV-5、AG-9、CN-7、APP-9 | 各 crate 的 `src/*.rs` 中含 `logging::{trace,debug,info,warn,error}!` 的文件、各 crate 根模块文件、`crates/<crate>/tests/log_events.rs`（创建）、`crates/app/src/startup.rs` |
| WS-1 | workspace | 1 | 无 | `crates/workspace/Cargo.toml`、`src/workspace.rs`、`src/contracts.rs`、`src/error.rs`、创建 `src/private_temporary.rs`、`src/directories.rs`、`src/export.rs`、`src/settings_watch.rs`；修改 `src/files.rs`、`src/operations.rs`、`src/archive.rs`、`src/settings.rs` 的占位签名 |
| WS-2 | workspace | 2 | WS-1 | `src/files.rs`、`src/operations.rs`、`src/watch.rs`、`tests/files.rs`、`tests/operations.rs`、`tests/watch.rs`、`tests/archive.rs` |
| WS-3 | workspace | 2 | WS-2 | `src/access.rs`、`src/files.rs`、`tests/operations.rs` |
| WS-4 | workspace | 2 | WS-2、WS-3、WS-6 | `src/directories.rs`、`src/private_temporary.rs`、`src/operations.rs`、创建 `tests/directories.rs`、`tests/private_temporary.rs` |
| WS-5 | workspace | 2 | WS-4 | `src/archive.rs`、`tests/archive.rs` |
| WS-6 | workspace | 2 | WS-3 | `src/platform.rs`、`src/files.rs`、`tests/paths.rs`、`tests/files.rs` |
| WS-7 | workspace | 2 | WS-1 | `src/settings.rs`、`src/settings_watch.rs`、`tests/settings.rs` |
| WS-8 | workspace | 2 | WS-2、WS-4 | `src/export.rs`、创建 `tests/export.rs` |
| WS-9 | workspace | 4 | WS-1 至 WS-8 | 创建 `.github/workflows/workspace-platform.yml`；必要时修改 `crates/workspace/src/*.rs` 中的平台分支与 `tests/*.rs` |
| WS-10 | workspace | 4 | WS-7、WS-5 | `crates/workspace/tests/fixtures/` 新增文件、`tests/settings.rs`、`tests/archive.rs` |
| WS-11 | workspace | 4 | WS-4 | 创建 `crates/workspace/tests/performance.rs` |
| CV-1 | canvas | 1 | 无 | `crates/canvas/src/session.rs`、`src/error.rs`、`src/contracts.rs`、`tests/session.rs`、`crates/app/src/save.rs` |
| CV-2 | canvas | 2 | 无 | `crates/canvas/Cargo.toml`、`Cargo.lock`、创建 `crates/canvas/tests/number_forms.rs`、`tests/fixtures/number-forms.json` |
| CV-3 | canvas | 2 | CV-1 | `crates/canvas/src/session.rs`、`tests/session.rs`、`tests/structure.rs` |
| CV-4 | canvas | 2 | CV-1 | `crates/canvas/src/clipboard.rs`、`tests/clipboard.rs`、`crates/app/src/` 中调用 `ClipboardPayload::copy` 与 `has_workspace_references` 的位置 |
| CV-5 | canvas | 2 | CV-1、CV-3 | `crates/canvas/src/session.rs`、`src/contracts.rs`、`tests/session.rs` |
| CV-6 | canvas | 2 | CV-4、CV-5 | `crates/canvas/src/document.rs`、`src/session.rs`、`src/query.rs`、`src/structure.rs`、`src/clipboard.rs`、`tests/document.rs`、`tests/session.rs` |
| CV-7 | canvas | 4 | CV-3 | `crates/canvas/tests/layout.rs`、`tests/fixtures/layout-multirow.json`、`crates/canvas/src/layout.rs`（仅当测试暴露缺陷） |
| CV-8 | canvas | 4 | CV-2 | `crates/canvas/tests/fixtures/` 新增文件、`tests/document.rs`、`tests/query.rs` |
| CV-9 | canvas | 4 | CV-6 | 创建 `crates/canvas/tests/performance.rs` |
| PRV-1 | providers | 1 | 无 | `crates/providers/src/contracts.rs`、`crates/providers/src/providers.rs`、`crates/providers/src/readonly.rs`（新）；为通过编译对 `media.rs`、`template.rs`、`builtin.rs`、`text.rs` 与现有 `tests/*.rs` 做仅限签名的机械改动 |
| PRV-2 | providers | 2 | PRV-1 | `crates/providers/src/media.rs`、`crates/providers/tests/media_recovery.rs`、`crates/providers/tests/media_download.rs`（新） |
| PRV-3 | providers | 2 | PRV-1 | `crates/providers/src/text.rs`、`crates/providers/tests/text_protocols.rs`、`crates/providers/tests/text_files.rs`（新） |
| PRV-4 | providers | 2 | PRV-1 | `crates/providers/src/template.rs`、`crates/providers/tests/template_adapter.rs`（新） |
| PRV-5 | providers | 2 | PRV-1 | `crates/providers/src/builtin.rs`、`crates/providers/tests/builtin_adapter.rs`（新） |
| PRV-6 | providers | 4 | PRV-2 | `crates/providers/tests/legacy_checkpoint.rs`（新）、`crates/providers/tests/fixtures/legacy/`（新） |
| PRV-7 | providers | 4 | PRV-2、PRV-3 | `crates/providers/tests/platform_network.rs`（新） |
| PRV-8 | providers | 4 | PRV-3 | `crates/providers/tests/real_replay.rs`（新）、`crates/providers/tests/fixtures/real/`（新） |
| PRV-9 | providers | 4 | PRV-1、PRV-2 | `crates/providers/tests/plugin_port.rs`（新） |
| AG-1 | agent | 1 | 无 | `crates/agent/src/contracts.rs`、`crates/agent/src/agent.rs`；为通过编译对 `runtime.rs`、`automation.rs` 与现有 `tests/*.rs` 做仅限签名的机械改动 |
| AG-2 | agent | 1 | AG-1 | `crates/agent/src/runtime.rs`（拆分）、`crates/agent/src/agent.rs`、新建 `turn.rs`、`context.rs`、`builtin_tools.rs`、`session_list.rs`、`attachments.rs`、`mentions.rs`、`team.rs`、`temporary.rs`、`automation_tool.rs` |
| AG-3 | agent | 2 | AG-1、AG-2 | `crates/agent/src/automation.rs`、`crates/agent/src/schedule.rs`、`crates/agent/src/automation_tool.rs`、`crates/agent/tests/automation.rs` |
| AG-4 | agent | 2 | AG-1、AG-2 | `crates/agent/src/session.rs`、`crates/agent/src/session_list.rs`、`crates/agent/tests/session_files.rs`（新） |
| AG-5 | agent | 2 | AG-2 | `crates/agent/src/turn.rs`、`crates/agent/tests/retry.rs`（新） |
| AG-6 | agent | 2 | AG-1、AG-2、PRV-1 | `crates/agent/src/context.rs`、`crates/agent/src/attachments.rs`、`crates/agent/src/mentions.rs`、`crates/agent/tests/context.rs`（新） |
| AG-7 | agent | 2 | AG-1、AG-2 | `crates/agent/src/runtime.rs`、`crates/agent/src/modes.rs`、`crates/agent/tests/lifecycle.rs`（新） |
| AG-8 | agent | 2 | AG-1、AG-2 | `crates/agent/src/builtin_tools.rs`、`crates/agent/src/team.rs`、`crates/agent/tests/team.rs`（新）、`crates/agent/tests/fixtures/storyboard-team/`（新） |
| AG-9 | agent | 2 | AG-1、AG-2 | `crates/agent/src/temporary.rs`、`crates/agent/tests/temporary.rs`（新） |
| AG-10 | agent | 4 | AG-4 | `crates/agent/tests/legacy.rs`（新）、`crates/agent/tests/fixtures/` 下的真实录制样本与 `README.md` |
| AG-11 | agent | 4 | AG-5、AG-6 | `crates/agent/tests/patches.rs`（新）、`crates/agent/tests/prompt.rs`（新）、`crates/agent/tests/snapshots/`（新） |
| AG-12 | agent | 4 | AG-5、AG-7 | `crates/agent/tests/replay.rs`（新）、`crates/agent/tests/resubscribe.rs`（新） |
| AG-13 | agent | 4 | AG-3、AG-5 | `crates/agent/tests/logging.rs`（新） |
| AG-14 | agent | 4 | AG-3 | `crates/agent/tests/automation_process.rs`（新） |
| CN-1 | connectors | 1 | 无 | `crates/connectors/src/browser.rs`、`crates/connectors/tests/browser.rs` |
| CN-2 | connectors | 1 | 无 | `crates/connectors/src/mcp.rs`、`crates/connectors/tests/mcp.rs`、`crates/connectors/tests/fixtures/mcp/` |
| CN-3 | connectors | 1 | 无 | `crates/connectors/src/mcp_bundle.rs`、`crates/connectors/tests/mcp_bundle.rs`、`crates/connectors/tests/fixtures/mcp_bundle/` |
| CN-4 | connectors | 2 | CN-3 | `crates/connectors/src/a2a.rs`、`crates/connectors/tests/a2a.rs`、`crates/connectors/Cargo.toml`、根 `Cargo.lock` |
| CN-5 | connectors | 2 | CN-2 | `crates/connectors/src/web.rs`、`crates/connectors/tests/web.rs` |
| CN-6 | connectors | 2 | CN-2 | `crates/connectors/src/mcp.rs`、`crates/connectors/tests/mcp.rs` |
| CN-7 | connectors | 2 | CN-1 | `crates/connectors/src/browser.rs`、`crates/connectors/tests/browser.rs` |
| CN-8 | connectors | 4 | CN-2、CN-7 | `crates/connectors/tests/mcp.rs`、`crates/connectors/tests/browser.rs` |
| CN-9 | connectors | 4 | CN-4、CN-5 | `crates/connectors/tests/{mcp,a2a,web}_replay.rs`、`crates/connectors/tests/fixtures/live/` |
| CN-10 | connectors | 4 | CN-5 | `crates/connectors/tests/web_tls.rs`、`crates/connectors/tests/fixtures/tls/`、`crates/connectors/Cargo.toml`、根 `Cargo.lock` |
| APP-1 | app | 1 | 无 | `crates/app/src/{app,contracts,adapters}.rs`、`crates/app/src/adapters/*.rs`（桩）、`crates/app/src/{startup,directories,watcher,project_checks,operations,project_library,platform_entry,runtime,canvas_slot}.rs`（桩）、`crates/app/Cargo.toml`、根 `Cargo.lock` |
| APP-2 | app | 2 | APP-1、CV-1、CV-6 | `crates/app/src/{runtime,canvas_slot,project,save}.rs`、`crates/app/tests/runtime_bridge.rs` |
| APP-3 | app | 2 | APP-1 | `crates/app/src/{startup,directories}.rs`、`crates/app/tests/{startup,directories}.rs` |
| APP-4 | app | 3 | APP-2 | `crates/app/src/{watcher,project_checks}.rs`、`crates/app/tests/project_scope.rs` |
| APP-5 | app | 3 | APP-2 | `crates/app/src/{project_library,operations}.rs`、`crates/app/tests/project_lifecycle.rs` |
| APP-6 | app | 3 | APP-2、CN-5 | `crates/app/src/platform_entry.rs`、`crates/app/src/adapters/{dialogs,file_manager,url_opener,project_export,project_clone,chat_image}.rs`、`crates/app/tests/route_entrypoints.rs` |
| APP-7 | app | 3 | APP-2、CN-2、CN-3 | `crates/app/src/adapters/{connector_settings,connector_approvals}.rs`、`crates/app/tests/connectors_integration.rs` |
| APP-8 | app | 3 | APP-7、CN-5、CN-6、CN-7 | `crates/app/src/adapters/{connector_tools,remote_team,browser_view,plugin_http}.rs`、`crates/app/tests/connectors_tools.rs` |
| APP-9 | app | 3 | APP-7、CN-2 | `crates/app/src/adapters/legacy_import.rs`、`crates/app/tests/legacy_import.rs`、`crates/app/tests/fixtures/legacy-connectors.json` |
| APP-10 | app | 4 | APP-3、APP-5 | `crates/app/tests/lock_contention.rs` |
| APP-11 | app | 3 | APP-1、APP-2、AG-9、PRV-2、PRV-3 | `crates/app/src/adapters/{model_resolver,tool_provider,remote_team,session_store,attachment_store,team_catalog,file_cache,temporary_session,legacy_providers,media_checkpoint}.rs`、`crates/app/tests/agent_providers_ports.rs` |

跨模块顺序：

- `workspace`（WS-1 起）、`canvas`（CV-1、CV-6）和 `agent`/`providers` 的契约任务先于 `app` 的 APP-2 及之后的装配任务。
- `connectors` 的 CN-5 提供 `WebClient::download`/`request`，先于 APP-6、APP-8。
- LOG-9 在各 crate 的模块内修复和 app 装配之后统一改写日志调用点，避免与其他任务争用同一文件。
- 根 `Cargo.lock` 由 APP-1、CV-2、CN-4、CN-10 更新，按此顺序串行合并，后一方先同步前一方的锁文件。

## 4. 最终文件树

新增或拆分的源文件（其余为既有文件的修改）：

~~~
crates/types/       task.rs、error.rs（修改）
crates/logging/     contracts.rs、handle.rs、redact.rs、layer.rs、database.rs、diagnostics.rs（修改）；tests/load.rs、platform.rs、power_loss.rs（创建）
crates/workspace/   private_temporary.rs、directories.rs、export.rs、settings_watch.rs（创建）；files.rs、operations.rs、archive.rs、settings.rs、access.rs、platform.rs（修改）
crates/canvas/      session.rs、clipboard.rs、document.rs、query.rs、structure.rs（修改）；tests/number_forms.rs、performance.rs（创建）
crates/providers/   readonly.rs（创建）；contracts.rs、media.rs、text.rs、template.rs、builtin.rs（修改）
crates/agent/       turn.rs、context.rs、builtin_tools.rs、session_list.rs、attachments.rs、mentions.rs、team.rs、temporary.rs、automation_tool.rs（从 runtime.rs 拆分创建）；contracts.rs、automation.rs、session.rs（修改）
crates/connectors/  browser.rs、mcp.rs、mcp_bundle.rs、a2a.rs、web.rs（修改）
crates/app/         runtime.rs、canvas_slot.rs、startup.rs、directories.rs、watcher.rs、project_checks.rs、operations.rs、project_library.rs、platform_entry.rs、adapters/*.rs（创建）；app.rs、project.rs、save.rs（修改）
.github/workflows/  workspace-platform.yml（创建）
~~~

## 5. 数据流

~~~
契约任务（波次 1）      types / workspace / canvas / providers / agent / connectors 的公开类型与端口
        │
模块内修复（波次 2）    各 crate 在自己的文件内实现新语义，用假实现测试
        │
app 装配（波次 3）      app 实现 ModelResolver、ToolProvider、RemoteTeamPort、FileCache、审批与授权，
        │               运行时桥接与按画布加锁，启动降级与目录解析
        │
验证与收口（波次 4）    夹具、跨平台、性能、真实服务回放；LOG-9 统一事件词表
~~~

## 6. 任务

每个任务的“关闭的 issue”只在对应修复全部完成并通过完成条件时归档。通用验收命令：

~~~sh
cargo fmt --check
cargo clippy -p <crate> --locked --all-targets -- --deny warnings
cargo test -p <crate> --locked
cargo metadata --locked --no-deps --format-version 1
~~~

各 crate 的依赖边必须符合 [迁移规则](../AGENTS.md#工作区布局与依赖规则)：业务 crate 之间无直接依赖，唯一例外是 `agent → providers`。


## types

### TYP-1
**标题**　TaskEvent::Interrupted 增加 resumable 与 error

- **目的**　让 `app` 能区分可恢复与需用户确认的中断并展示原因。缺少它任务中心无法表达旧版 `interrupted` 的 `resumable` 与原因。
- **前置**　无。
- **文件**　修改 `crates/types/src/task.rs`（含该文件末尾的单元测试）。
- **接口**　`Interrupted { task_id: TaskId, resumable: bool, error: Option<AppError> }`。`task_id()`、`is_terminal()`（仍为真）、`map_output`（原样搬移两个新字段）。
- **步骤**
  1. 读 [模块规格 › 任务协议](../modules/types.md#任务协议) 与 `git show master:apps/server/src/utils/media/tasks.ts` 的 `status`、`resumable`。
  2. 改枚举定义与三个方法中对 `Interrupted` 的匹配（保持穷尽匹配，不加通配）。
  3. 更新现有测试 `task_event_reports_identity_and_terminal_state`、`map_output_changes_only_success` 中的构造与匹配。
  4. 新增测试。
- **注意事项与陷阱**　工作区中除 `types` 外没有构造或解构 `Interrupted` 的代码（`grep -rn "Interrupted" crates --include='*.rs'` 的命中均为 agent 自己的枚举）；若实施时发现新增调用点，按新字段补全。不要给变体加默认值或 `Option` 之外的包装。
- **测试**　`interrupted_carries_resumability_and_reason`（`task.rs`）：构造 `resumable: true, error: None` 与 `resumable: false, error: Some(AppError::new(ErrorCode::from_static("types.test")))`，断言 `task_id()`、`is_terminal()`，`map_output` 后 `resumable` 与错误编号不变。
- **日志**　无日志（`types` 不依赖 `logging`）。**i18n**　无。
- **来源 master**　`master:apps/server/src/utils/media/tasks.ts` 的 `status`（`resumable: false`、404、409 文本）与 `snapshot`。保留：`resumable` 标记与原因；丢弃：HTTP 状态码与中文句子。
- **完成条件**　通用验收（`<crate>` = `types`）通过；`cargo test -p types --locked --lib task::tests` 报告 8 passed；依赖图检查（`types`）输出 `0`；`cargo build --workspace --locked` 退出 0。
- **关闭的 issue**　`types-interrupted-resumability`。

### TYP-2
**标题**　ExternalMessage 与参数文本清洗双向控制和不可见格式字符

- **目的**　防止外部文本在界面里重排、隐藏或伪装。缺少它外部消息可携带 U+202E 等字符。
- **前置**　无。
- **文件**
  - 修改 `crates/types/src/error.rs`（含单元测试）。
  - 修改 `crates/types/tests/types.rs`（新增一个集成测试，快照文件不变）。
- **接口**
  - 私有函数 `fn removable(character: char) -> bool`：`character.is_control()`，或 U+2028、U+2029、U+061C、U+200E、U+200F、U+202A 至 U+202E、U+2066 至 U+2069、U+00AD、U+180E、U+200B 至 U+200D、U+2060 至 U+2064、U+206A 至 U+206F、U+FEFF、U+FFF9 至 U+FFFB、U+E0001、U+E0020 至 U+E007F。
  - `ExternalMessage::new`：过滤掉 `removable(c) && c != '\n'` 的字符，再取前 1024 个 `char`。
  - `insert_param`：`Text` 值先过滤掉全部 `removable` 字符，再截断到 256 个 `char`。
- **步骤**
  1. 读 [模块规格 › 文本清洗](../modules/types.md#文本清洗)。
  2. 在 `error.rs` 加 `removable`，改 `ExternalMessage::new` 与 `insert_param`。反序列化走同一函数：核对 `ParamValueVisitor::visit_str`、`visit_string` 已经通过 `insert_param` 最终入库，截断逻辑保持在 `insert_param` 内，不在两处重复。
  3. 新增单元测试与集成测试。
- **注意事项与陷阱**
  - 先过滤再截断，使被删除字符不占上限。
  - 参数文本连 `\n` 也删除，`ExternalMessage` 保留 `\n`。
  - 不新增依赖，`removable` 用 `matches!` 写区间。
- **测试**
  - `error.rs`：`param_text_strips_controls_and_format_characters`、`external_message_strips_format_and_separator_characters`（输入输出见 `docs/migration/tasks/types.md` T4 的测试表）。
  - `tests/types.rs`：`deserialization_strips_format_characters`（见 T6 测试表）。
- **日志**　无。**i18n**　无。
- **来源 master**　`master:apps/server/src/lib/responseFormat.ts`（`errorFromCause` 直接把消息交给界面）；本任务是有意新增的防护，没有旧行为需要保留。
- **完成条件**　通用验收（`<crate>` = `types`）通过；`cargo test -p types --locked --lib error::tests` 报告 16 passed；`cargo test -p types --locked --test types` 报告 7 passed；依赖图检查（`types`）输出 `0`。
- **关闭的 issue**　`types-text-format-characters`。

## logging

### LOG-1
**标题**　契约脚手架：词表、导出、过滤来源、运行证据与启动失败的公共签名

- **目的**　一次性固定其余 LOG 任务共享的公共类型与签名，使第 2 波任务只改各自文件即可编译。缺少它，LOG-2、LOG-3、LOG-4、LOG-5 会同时修改 `contracts.rs`。
- **前置**　无。
- **文件**
  - 修改 `crates/logging/src/contracts.rs`：新增类型与方法，见下。
  - 修改 `crates/logging/src/handle.rs`：新增 `set_gpu_backend` 与 `record_startup_failure` 的占位实现，改 `export_diagnostics` 签名。
  - 修改 `crates/logging/src/diagnostics.rs`：把对 `ExportRange` 变体的匹配改为读取访问器，行为不变。
  - 修改 `crates/logging/src/database.rs`：同上，只改 `runs` 函数中对 `ExportRange` 的匹配。
- **接口**（全部在 `contracts.rs`，经 `pub use contracts::*` 导出，与 [模块规格 › 对外提供](../modules/logging.md#对外提供) 一致）
  - `LogEvents`：`#[derive(Clone, Copy, Debug)]` 结构体，私有字段 `events: &'static [&'static str]`、`numeric_fields: &'static [&'static str]`；`pub const fn new(events: &'static [&'static str]) -> Self`；`pub const fn with_numeric_fields(self, fields: &'static [&'static str]) -> Self`；crate 内访问器 `pub(crate) fn events(&self)`、`pub(crate) fn numeric_fields(&self)`。
  - `LogConfig` 新字段 `pub(crate) events: Vec<LogEvents>`（`new` 中为空），`pub fn with_events(mut self, events: LogEvents) -> Self` 追加。
  - `LogError` 新增变体 `InvalidEvents`、`FilterPinned`、`ExportCancelled`，`#[error]` 文本分别为 `Invalid log events`、`Log filter fixed by environment`、`Diagnostic export cancelled`，不含路径。
  - `FilterSource`：`#[derive(Debug, Clone, Copy, PartialEq, Eq)] #[non_exhaustive]`，变体 `Configuration`、`Environment`、`EnvironmentRejected`；`LogStatus` 新字段 `pub(crate) filter_source: FilterSource` 与访问器 `filter_source(&self) -> FilterSource`。`writer.rs` 里构造 `LogStatus` 的位置暂时填 `FilterSource::Configuration`。
  - `GpuBackend`：同样派生，变体 `Metal`、`Vulkan`、`Dx12`；`pub(crate) fn as_str(self) -> &'static str` 返回 `metal`、`vulkan`、`dx12`。
  - `PreviousRun::panic_observed(&self) -> bool`：`self.run.panic_observed_at.is_some()`。
  - `LogQuery` 新字段 `project_id: Option<String>`、`pub fn with_project_id(mut self, project_id: impl Into<String>) -> Self`；`Default` 为 `None`。
  - `ExportRange`：改为 `#[derive(Debug, Clone, Default)] #[non_exhaustive] pub struct`，私有字段 `from: Option<SystemTime>`、`to: Option<SystemTime>`、`run: Option<String>`、`max_records: u64`；`Default` 的 `max_records` 为 `100_000`；`new()`、`with_from`、`with_to`、`with_run`、`with_max_records(self, n: u64)`（夹到 `1..=1_000_000`）；crate 内访问器 `from()`、`to()`、`run()`、`max_records()`。
  - `DiagnosticsReport` 新字段 `truncated: bool` 与访问器 `truncated(&self) -> bool`。
  - `handle.rs`：`pub fn export_diagnostics(&self, range: ExportRange, should_cancel: &dyn Fn() -> bool) -> Result<DiagnosticsReport, LogError>`；`pub fn set_gpu_backend(&self, backend: GpuBackend) -> Result<(), LogError>` 占位返回 `Err(LogError::Worker)`；`pub fn record_startup_failure(directory: &Path, app_version: &str, failure: LogError) -> Result<PathBuf, LogError>` 占位返回 `Err(LogError::Directory)`，并在 `contracts.rs` 里 `pub use crate::handle::record_startup_failure`。
- **步骤**
  1. 读 [模块规格 › 对外提供](../modules/logging.md#对外提供) 的代码块与表格。
  2. 在 `contracts.rs` 按“接口”加类型与方法。
  3. 在 `diagnostics.rs`、`database.rs` 把 `ExportRange::Since(s)` 改为：`from()` 有值时用原“自 s 起”条件，`run()` 有值时用原“运行 ID”条件；两者都无时返回空结果。保持现有测试通过。
  4. 在 `handle.rs` 改 `export_diagnostics`：忽略 `should_cancel`，把目的地设为 `<日志目录>/exports`（若不存在，用 `DirBuilder` 0700 创建，Unix 之外用默认权限），其余沿用现有导出调用。加 `set_gpu_backend`、`record_startup_failure` 占位。
  5. 更新 `crates/logging/tests/logging.rs` 中使用 `ExportRange::Since`、`ExportRange::Run`、`export_diagnostics(range, dir)` 的调用点为新签名（该文件在本任务内只做编译适配，LOG-3 之后再扩展）。
- **注意事项与陷阱**
  - 代码中不写注释，不用 `unwrap`、`panic!`、`unsafe`。
  - `#[non_exhaustive]` 结构体在 crate 内仍可直接构造；crate 外只能用构建器。
  - `LogEvents` 的方法必须是 `const fn`，否则下游无法写 `pub const LOG_EVENTS`。
  - 不要在本任务实现词表放行、过滤优先级、gpu 写入、范围上界、记录上限、取消、启动失败文件，那是 LOG-2 至 LOG-5 的内容。占位值不得 `panic!`。
  - 破坏面：`ExportRange` 由枚举改为结构体，`export_diagnostics` 删除 `destination` 参数。工作区中当前没有 `logging` 之外的调用点（`grep -rn "export_diagnostics\|ExportRange" crates --include='*.rs'` 只命中 `crates/logging`），`app` 尚未接入导出。
- **测试**　在 `contracts.rs` 的 `tests` 模块新增：`export_range_defaults_and_clamps`（默认 `max_records == 100_000`，`with_max_records(0)` 为 1，`with_max_records(2_000_000)` 为 1_000_000）；`previous_run_reports_panic_after_clean_exit`（构造 `ended_at` 与 `panic_observed_at` 都有值的 `PreviousRun`，`exit() == Clean` 且 `panic_observed()` 为真）；`log_events_are_const_constructible`（`const EVENTS: LogEvents = LogEvents::new(&["logging.sample"]).with_numeric_fields(&["models"]);` 并读取访问器）。
- **日志**　无新增日志。**i18n**　新增错误变体的键见 `docs/migration/tasks/logging.md` 的 UI 本地化交接表（`log.error.invalid_events`、`log.error.filter_pinned`、`log.error.export_cancelled`），本任务不改 `ui`。
- **来源 master**　无（新契约）。
- **完成条件**　通用验收（`<crate>` = `logging`）通过；依赖图检查输出 `0`；`cargo test -p logging --locked --lib contracts::tests` 报告 4 passed（原 1 项加 3 项新增）。
- **关闭的 issue**　部分推进 `logging-event-vocabulary`、`logging-export-contract`、`logging-startup-failure-file`、`logging-filter-precedence`、`logging-run-evidence-api`、`logging-query-project-filter`；这些 issue 在各自列出的全部任务完成后才收口。

### LOG-2
**标题**　采集层按事件词表放行消息与数值字段，新增 agent_run_id

- **目的**　让业务 crate 登记的事件名和数值字段入库，同时保持“未登记即丢弃”，缺少它业务日志仍全部显示为 `log event`。
- **前置**　LOG-1 的 `LogEvents`、`LogConfig::events`。
- **文件**
  - 修改 `crates/logging/src/redact.rs`：词表数据结构与放行函数。
  - 修改 `crates/logging/src/layer.rs`：`StoreLayer` 与 `FieldVisitor` 使用词表。
- **接口**
  - `redact.rs`：`pub(crate) struct Vocabulary`，字段 `events: HashSet<String>`、`numeric_fields: HashSet<String>`；`pub(crate) fn Vocabulary::build(events: &[LogEvents]) -> Result<Self, LogError>`：事件名须满足 `<crate>.<event>` 语法（两段、各段 `[a-z][a-z0-9_]*`、总长 ≤ 96），数值字段名须匹配 `[a-z][a-z0-9_]*`、≤ 48 字节且不等于任一文本字段名（`task_id`、`session_id`、`project_id`、`agent_run_id`、`state`、`status`、`error.code`、`error.id`、`error.causes`、`message`、`run_id`），否则返回 `LogError::InvalidEvents`；重复项合并。`pub(crate) fn Vocabulary::message<'a>(&self, value: &'a str, module: &str) -> Option<&'a str>`：`value` 已登记且 `<crate>` 段等于 `module`（`module` 中的 `-` 已按 `_` 处理）时返回它。`pub(crate) fn Vocabulary::numeric_field(&self, name: &str) -> bool`：内置 11 个字段或已登记。
  - `agent_run_id`：加入 `text_field_name` 与 `safe_text_field`（值必须是 36 字节带连字符 UUID，复用现有 `uuid` 函数）。不是 `identifier_field`，不写数据库列。
  - 删除 `safe_message`（9 条固定短语）与 `safe_number_field` 的固定匹配，改走 `Vocabulary`。保留 `safe_span_name` 与 `safe_module`。
  - `StoreLayer::new` 增加参数 `vocabulary: Arc<Vocabulary>`；`FieldVisitor` 持有 `&Vocabulary` 与当前目标模块。
- **步骤**
  1. 读 [模块规格 › 事件词表](../modules/logging.md#事件词表)。
  2. 在 `redact.rs` 加 `Vocabulary` 与 `agent_run_id`，调整 `text_field_name`、`safe_text_field`，更新该文件测试。
  3. 在 `layer.rs` 的 `FieldVisitor::record_str`：`message` 字段经 `vocabulary.message(value, module)`，未通过则 `visitor.message` 为 `None`（现有回退为 `log event`）。`FieldVisitor::number` 改用 `vocabulary.numeric_field`。
  4. 在 `on_event` 里把 `module`（`safe_module` 的结果）传给访问器；`event.is_log()` 与第三方路径保持固定文本 `third-party log event`。
  5. 更新 `layer.rs` 现有测试：把 `message = "task started"` 一类的断言改成登记的事件名（测试里用 `Vocabulary::build(&[LogEvents::new(&["agent.task_started"]).with_numeric_fields(&["models"])])`）。
- **注意事项与陷阱**
  - 事件名比较必须精确相等，不做前缀或大小写归一。
  - `LogEvents` 只在 `init` 时构建一次词表，运行时无锁读取（`Arc<Vocabulary>`）。
  - 数值字段仍要求非负整数或有限非负浮点，现有 `record_*` 逻辑保持。
  - `MAX_FIELDS`（12）、`MAX_SPANS`（8）、`MAX_TEXT_BYTES`（1024）不变。
  - `Vocabulary::build` 的调用在 LOG-3 的 `init` 里，本任务测试直接调用它。
- **测试**（`redact.rs`、`layer.rs` 的 `tests`）
  - `vocabulary_rejects_invalid_names`：`Bad.name`、`agent.`、`a.b.c`、97 字节名、数值字段 `task_id` 各返回 `InvalidEvents`。
  - `registered_event_and_numeric_field_are_kept`：登记 `agent.task_started` 与 `models`，`target: "agent"` 的事件保留消息与 `models = 3_u64`。
  - `event_from_other_crate_is_replaced`：消息 `agent.task_started` 来自 `target: "connectors"` 时变为 `log event`。
  - `unregistered_message_and_field_are_dropped`：未登记消息变为 `log event`，未登记数值字段 `phase_count` 被丢弃。
  - `agent_run_id_accepts_only_uuid`：UUID 保留；`run-1`、路径、`task-1` 被丢弃；调用方写入的 `run_id` 被丢弃。
- **日志**　无新增日志（本模块不记录自己的采集决定）。**i18n**　无。
- **来源 master**　无。
- **完成条件**　通用验收通过；`cargo test -p logging --locked --lib redact::tests layer::tests` 报告全部通过（至少 8 项）；依赖图检查输出 `0`。
- **关闭的 issue**　与 LOG-1、LOG-4 一起关闭 `logging-event-vocabulary`（另需各业务 crate 的发布与改写任务，见 [app 模块规格](../modules/app.md)）。

### LOG-4
**标题**　存储侧：项目筛选、图形后端写入、导出范围上界与汇总事件名

- **目的**　补齐数据库与写线程对新契约的支持：`project_id` 筛选、`runs.gpu_backend` 更新、导出范围的 `to` 上界，以及汇总记录使用内置事件名。
- **前置**　LOG-1。
- **文件**
  - 修改 `crates/logging/src/database.rs`：`query`、`runs`、新增 `set_gpu_backend`。
  - 修改 `crates/logging/src/writer.rs`：新增写线程命令与 `Shared` 方法，汇总记录消息改名。
- **接口**
  - `Database::query`：当 `query.project_id` 有值时追加 `project_id = ?` 条件（参数绑定）。
  - `Database::runs`：`range.from()`、`range.to()`、`range.run()` 都有值时取交集。时间条件沿用原条件（运行开始、panic 观测或有日志落在范围内），上界为 `runs.started_at <= to`；`run()` 条件为 `runs.run_id = ?`。三者都空时返回空结果。
  - `Database::update_gpu_backend(&mut self, run_id: &str, backend: &str) -> Result<(), StorageFailure>`：`UPDATE runs SET gpu_backend = ?2 WHERE run_id = ?1`，影响行数不为 1 返回 `StorageFailure::Database`。
  - `Shared::set_gpu_backend(&self, backend: GpuBackend) -> Result<(), LogError>`（`pub(crate)`）：通过现有控制通道向写线程发送命令并等待确认（带期限，沿用 `flush` 的屏障机制的等待方式）；写线程已停止返回 `LogError::Worker`；写库失败时返回 `LogError::Database`。
  - 汇总记录：`writer.rs` 中 `message: "log delivery losses"` 改为 `"logging.delivery_losses"`，字段名不变（`dropped_<level>`、`write_failed_<level>`）。
- **步骤**
  1. 读 `writer.rs` 里 `flush` 的控制消息枚举与 `Worker` 主循环，照其方式增加 `SetGpuBackend` 命令，由写线程用自己的写连接执行 `update_gpu_backend`。
  2. 在 `database.rs` 加 `project_id` 条件与 `update_gpu_backend`，改 `runs`。
  3. 改汇总记录消息，更新 `writer.rs` 中断言 `"log delivery losses"` 的测试。
  4. 写测试。
- **注意事项与陷阱**
  - 只有写线程持有写连接，不要在调用线程另开写连接。
  - `gpu_backend` 只来自 `GpuBackend::as_str`，数据库层不接受任意字符串之外的校验由调用方保证。
  - `LIKE` 与既有 `escape_like` 不变；`project_id` 用等值，不用 `LIKE`。
  - `runs` 的 `to` 条件按 `started_at <= to` 过滤运行，日志行的上界仍由 `LogQuery::with_to` 在 LOG-5 里传入。
- **测试**（`database.rs`、`writer.rs` 的 `tests`）
  - `project_filter_selects_only_matching_records`：两个项目各写入记录，`with_project_id` 只返回对应项目，与 `with_limit(1)` 分页组合时 `next_cursor` 正确。
  - `runs_respect_from_to_and_run_intersection`：三个运行，按 `from`、`to`、`run` 的组合返回预期运行；三者都空返回空。
  - `gpu_backend_update_is_visible_to_readers`：`set_gpu_backend(GpuBackend::Metal)` 后读连接的 `runs` 含 `metal`；写线程停止后返回 `Worker`。
  - `delivery_losses_use_builtin_event_name`：修改后的汇总记录消息为 `logging.delivery_losses`。
- **日志**　无新增。**i18n**　无。
- **来源 master**　无。
- **完成条件**　通用验收通过；`cargo test -p logging --locked --lib database::tests writer::tests` 全部通过；依赖图检查输出 `0`。
- **关闭的 issue**　`logging-query-project-filter`（含 LOG-1）；与 LOG-1、LOG-3 一起关闭 `logging-run-evidence-api`。

### LOG-5
**标题**　诊断导出：固定 exports 目录、范围交集、记录上限与批间取消

- **目的**　让导出只写日志目录内，并对大日志库有上限与取消，缺少它导出可写到任意目录且无法中止。
- **前置**　LOG-1、LOG-4（`Database::runs` 的新范围语义）。
- **文件**　修改 `crates/logging/src/diagnostics.rs`。
- **接口**
  - `pub(crate) fn export(reader: &Database, log_directory: &Path, range: &ExportRange, should_cancel: &dyn Fn() -> bool, id: &str) -> Result<DiagnosticsReport, LogError>`：目的地固定为 `log_directory.join("exports")`，函数内用 `DirBuilder`（Unix 0700）创建（已存在则校验为非符号链接目录，Unix 校验权限无 `0o077` 位）；导出目录 `openflow-diagnostics-<id>` 沿用现有独占创建与身份校验。
  - `range` 三项都空返回 `LogError::Export`。
  - 取消：每批查询前和每个文件 `create` 前调用 `should_cancel()`，为真则 `cleanup()` 后返回 `LogError::ExportCancelled`；`cleanup()` 失败时仍返回 `ExportCancelled`（保留被替换的项，沿用现有清理核对）。
  - 记录上限：先用与分页相同的筛选取范围内 `id <= highest_id` 的记录总数；超过 `range.max_records()` 时取第 `max_records` 新的记录的 `id` 作为下界（`SELECT id ... ORDER BY id DESC LIMIT 1 OFFSET max_records-1`），把该下界并入查询的 `cursor`（升序，`id >= 下界`），`DiagnosticsReport.truncated = true`。
  - 日志查询：`with_from`、`with_to`、`with_run_id` 取自范围，`with_limit(256)`、升序，`to_id` 为快照上界，同现有实现。
  - `matches_range`：panic 报告按 `from`、`to` 判断观测时间，`run` 不为空时仅包含该运行。
- **步骤**
  1. 读 [模块规格 › 诊断导出](../modules/logging.md#诊断导出)。
  2. 改 `Export::new`：目的地参数改为日志目录，先建 `exports/`。
  3. 改 `write_bundle`：空范围检查、截断下界、批间取消。
  4. 更新原有两个测试，新增下列测试。
- **注意事项与陷阱**
  - `Database` 查询需要 `LogQuery` 的内部字段 `to_id` 与 `cursor`；游标含义是“`id >` 游标”，下界要用 `下界 - 1` 作为起始游标。
  - 取消必须在一个批次写完后、下一次查询前检查，不要在 `BufWriter` 缓冲中途返回导致半行。清理会删除本次创建的全部文件。
  - 截断时 `record_count` 等于实际写出行数，不是总数。
  - 不要接受任何调用方路径。
- **测试**（`diagnostics.rs` 的 `tests`，用临时目录，沿用现有测试的构造方式）
  - `export_is_created_under_exports_directory`：返回的 `directory()` 的父目录为 `<日志目录>/exports`，Unix 权限为 0700。
  - `empty_range_is_rejected`：`ExportRange::new()` 返回 `Export`，目录下无新文件。
  - `max_records_keeps_newest_and_marks_truncated`：写 10 条，上限 3，`record_count == 3`、`truncated()` 为真，写出的是 id 最大的 3 条且升序。
  - `from_to_and_run_intersect`：时间区间与运行 ID 同时给出时只导出交集。
  - `cancel_between_batches_cleans_up`：`should_cancel` 在第二次调用返回真，结果为 `ExportCancelled`，导出目录与文件已删除；替换文件的既有测试保持。
  - `existing_directory_is_not_overwritten`：同名导出目录存在时返回 `Export`。
- **日志**　无新增日志（失败由调用方记录）。**i18n**　键 `log.error.export`、`log.error.export_cancelled`、`log.export.truncated` 已列在 `docs/migration/tasks/logging.md` 的交接表。
- **来源 master**　无。
- **完成条件**　通用验收通过；`cargo test -p logging --locked --lib diagnostics::tests` 报告全部通过（至少 8 项）；依赖图检查输出 `0`。
- **关闭的 issue**　与 LOG-1、LOG-3 一起关闭 `logging-export-contract`。

### LOG-3
**标题**　装配：过滤规则优先级、词表校验、启动失败文件、gpu 与导出接线

- **目的**　把 LOG-2、LOG-4、LOG-5 的内部接口接到公共入口，并实现 `init` 与启动失败文件。缺少它，公共接口仍是占位。
- **前置**　LOG-1、LOG-2、LOG-4、LOG-5。
- **文件**
  - 修改 `crates/logging/src/handle.rs`。
  - 修改 `crates/logging/tests/logging.rs`（独占，新增下列子进程测试）。
- **接口**
  - `init`：初始过滤规则取第一个可用值：非空且 `filter()` 解析成功的 `OPENFLOW_LOG`、`config.filter`。`OPENFLOW_LOG` 非空但解析失败时忽略它，来源为 `FilterSource::EnvironmentRejected`；有效时为 `Environment`；否则 `Configuration`。`Inner` 保存 `filter_source`。词表：`Vocabulary::build(&config.events)?`，失败返回 `InvalidEvents`，并传给 `StoreLayer::new`。`LogStatus.filter_source` 由 `Inner` 提供。
  - `set_filter`：`filter_source == Environment` 时返回 `LogError::FilterPinned`，不重载；否则沿用现有行为。
  - `set_gpu_backend`：调用 `Shared::set_gpu_backend`。
  - `export_diagnostics(range, should_cancel)`：调用 `diagnostics::export(&reader, &self.0.directory, &range, should_cancel, &new_run("").run_id)`。
  - `record_startup_failure(directory, app_version, failure)`：见下“步骤 4”。
- **步骤**
  1. 读 [模块规格 › 过滤规则优先级](../modules/logging.md#过滤规则优先级) 与 [启动失败文件](../modules/logging.md#启动失败文件)。
  2. 改 `init` 与 `Inner`。保证 `init` 失败时没有安装订阅器：所有可能失败的步骤（过滤、词表、目录、`writer::spawn`）先于 `set_global_default`，现有顺序保持。
  3. 改 `set_filter`、`set_gpu_backend`、`export_diagnostics`、`status` 的来源字段。
  4. 实现 `record_startup_failure`：校验 `app_version` 经 `safe_version`；用 `DirBuilder` 0700（`recursive(true)`）创建 `directory`；目标路径 `directory/openflow-startup-failure.txt` 用 `symlink_metadata` 检查，存在且不是普通文件或 Unix 链接数不为 1 时返回 `LogError::Directory`；以 `create_new` 写 `directory/openflow-startup-failure.txt.tmp`（Unix 0600，先删除遗留同名临时文件），内容固定五行 `version=`、`os=`、`arch=`、`failure=`（`failure.to_string()`）、`at=`（`now_micros()`），`sync_data` 后 `rename` 到目标；任一步失败返回 `LogError::Directory`，并尽力删除临时文件。`os`、`arch` 用 `std::env::consts` 并限定在 `macos|windows|linux`、`x86|x86_64|arm|aarch64`，否则 `unknown`。
  5. 在 `tests/logging.rs` 加测试。
- **注意事项与陷阱**
  - 全局状态只能在子进程测试中安装，沿用该文件现有 `CHILD_MODE` 机制。
  - `OPENFLOW_LOG` 在子进程里用 `Command::env` 设置，不要在测试进程里改环境变量。
  - 启动失败文件内容不得含路径、环境变量或底层错误文本。
  - 一般不要为 `LogGuard` 增加新的等待。
- **测试**（`tests/logging.rs`，子进程）
  - `environment_filter_wins_and_pins_set_filter`：`OPENFLOW_LOG=warn` 且 `with_filter("debug")`，`status().filter_source()` 为 `Environment`，`set_filter("info")` 返回 `FilterPinned`，`debug` 事件不入库。
  - `invalid_environment_filter_is_ignored`：`OPENFLOW_LOG=bad!!`，`init` 成功，来源为 `EnvironmentRejected`，`set_filter("info")` 成功。
  - `set_filter_applies_without_environment`：无环境变量时 `set_filter("error")` 生效，非法输入返回 `InvalidFilter` 并保留旧规则。
  - `invalid_events_fail_init`：`LogEvents::new(&["Bad.name"])` 使 `init` 返回 `InvalidEvents`，随后同一进程可再次 `init`（无全局状态残留）。
  - `startup_failure_file_has_fixed_content`：对 `LogError::Directory` 调用，文件五行齐全、不含临时目录路径，Unix 权限 0600；再次调用以新内容替换。
  - `startup_failure_rejects_links`（Unix）：目标是符号链接或硬链接数为 2 时返回 `Directory` 且原文件不变。
  - `gpu_backend_reaches_diagnostics`：`set_gpu_backend(Dx12)` 后导出的 `runs.json` 含 `"gpu_backend":"dx12"`。
  - `panic_then_clean_shutdown_reports_panic_observed`：沿用现有 `clean_shutdown_takes_precedence_over_a_recorded_panic` 的构造，增加 `previous_run().panic_observed()` 为真且 `exit() == Clean`。
  - `export_goes_to_exports_directory_and_can_cancel`：导出目录位于 `<日志目录>/exports`；取消回调返回真时得到 `ExportCancelled` 且无残留。
  - 现有 7 个集成测试保持通过。
- **日志**　无新增事件。**i18n**　键见交接表：`log.error.filter_pinned`、`log.error.invalid_events`、`log.status.filter_environment_rejected`、`log.startup.unavailable`、`log.previous_run.panic_recorded`。
- **来源 master**　启动失败的记录思路来自 `master:apps/desktop/native/startupLauncher.cs`（`File.AppendAllText(app.log)`，写入失败只附加到提示，更新事务期间不弹提示）。保留：失败写固定位置、写入失败不影响结果；丢弃：弹消息框（归 `ui`）、中文句子、运行时下载逻辑。无夹具。
- **完成条件**　通用验收通过；`cargo test -p logging --locked --test logging` 全部通过（原 7 项加至少 9 项）；依赖图检查输出 `0`。
- **关闭的 issue**　`logging-filter-precedence`、`logging-startup-failure-file`（`app` 侧调用另由 app 的修复任务承担，该任务完成后才可归档）；与 LOG-1、LOG-4 一起关闭 `logging-run-evidence-api`；与 LOG-1、LOG-5 一起关闭 `logging-export-contract`。

### LOG-6
**标题**　验证：接近 500 MB 日志库的诊断导出耗时、峰值内存与取消响应

- **目的**　确认记录上限默认值和批间取消在真实容量下可用。
- **前置**　LOG-3、LOG-5。
- **文件**　修改 `crates/logging/src/diagnostics.rs`，只在文件末尾 `#[cfg(test)] mod tests` 内新增 `#[ignore]` 测试。
- **接口**　新增测试 `threshold_export_phase`，由环境变量控制：`OPENFLOW_LOG_THRESHOLD_DIR`（工作目录，必填）、`OPENFLOW_LOG_THRESHOLD_PHASE`（`build`、`export`、`cancel`）、`OPENFLOW_LOG_THRESHOLD_MAX`（可选，传给 `with_max_records`）。
- **步骤**
  1. `build` 阶段：用 `database::open_writer` 在 `<DIR>/logs.db` 建库，插入一个运行，再以每批 500 条调用 `write_batch` 写入合成记录（消息 `logging.threshold`，每条 `fields` 含 8 个数值字段，约 300 字节），直到 `logs.db` 加 WAL 达到 480,000,000 字节以上，随后 `maintain` 之外不做其他操作，打印行数与文件大小。
  2. `export` 阶段：`database::open_reader` 打开同一库，调用 `export`，范围为该运行，`should_cancel` 恒为假，打印耗时、`record_count`、`truncated`、导出目录大小。
  3. `cancel` 阶段：同上，`should_cancel` 在启动 1 秒后返回真，打印从置位到函数返回的耗时。
  4. 在每个阶段结束后断言原库字节数与 `build` 阶段结束时一致。
- **注意事项与陷阱**
  - 测试必须 `#[ignore]`，常规 `cargo test` 不运行。
  - 测量峰值内存要在运行测试二进制的进程外用 `time`，不要在 `cargo` 外层测，否则含编译器。
  - 只用 debug 构建（根 `AGENTS.md` 规定）；若耗时超出目标，按“仅为复现性能问题”可改用 `--release` 并在记录中说明。
  - 数据全部合成，不含真实内容。
- **测试 / 执行命令**（macOS 与 Linux；Windows 不要求）
  ```sh
  DIR=$(mktemp -d)
  BIN=$(cargo test -p logging --locked --lib --no-run --message-format=json | jq -r 'select(.executable != null and .target.name == "logging") | .executable')
  OPENFLOW_LOG_THRESHOLD_DIR=$DIR OPENFLOW_LOG_THRESHOLD_PHASE=build "$BIN" diagnostics::tests::threshold_export_phase --ignored --nocapture
  OPENFLOW_LOG_THRESHOLD_DIR=$DIR OPENFLOW_LOG_THRESHOLD_PHASE=export /usr/bin/time -l "$BIN" diagnostics::tests::threshold_export_phase --ignored --nocapture
  OPENFLOW_LOG_THRESHOLD_DIR=$DIR OPENFLOW_LOG_THRESHOLD_PHASE=export OPENFLOW_LOG_THRESHOLD_MAX=1000000 /usr/bin/time -l "$BIN" diagnostics::tests::threshold_export_phase --ignored --nocapture
  OPENFLOW_LOG_THRESHOLD_DIR=$DIR OPENFLOW_LOG_THRESHOLD_PHASE=cancel "$BIN" diagnostics::tests::threshold_export_phase --ignored --nocapture
  ```
  Linux 把 `/usr/bin/time -l` 换成 `/usr/bin/time -v`，读取 “Maximum resident set size”。
- **预期结果（目标，实施者按实测确认并更新模块规格验收的性能行）**　默认上限（100,000）导出耗时 ≤ 60 秒、峰值常驻内存 ≤ 256 MiB；上限 1,000,000 时耗时 ≤ 300 秒、峰值常驻内存 ≤ 256 MiB；取消响应 ≤ 2 秒；各阶段后原库字节数不变。超出目标时调整 `ExportRange` 的默认与最大上限并同步 [模块规格 › 诊断导出](../modules/logging.md#诊断导出)。
- **日志**　无。**i18n**　无。
- **来源 master**　无。
- **完成条件**　通用验收（`cargo test -p logging --locked` 不运行 `#[ignore]` 测试，仍通过）；上面的命令在 macOS 与 Linux 各运行一次，数据写入模块规格验收的性能行。
- **关闭的 issue**　`logging-diagnostics-export`。

### LOG-7
**标题**　验证：生产调用延迟、队列饱和、写线程阻塞与 7 天留存查询延迟

- **目的**　为“日志不阻塞调用方”提供数据，缺少它无法判断有界队列与丢弃策略是否满足性能门槛。
- **前置**　LOG-2、LOG-3、LOG-4。
- **文件**
  - 创建 `crates/logging/tests/load.rs`：子进程负载测试，全部 `#[ignore]`。
  - 修改 `crates/logging/src/database.rs`：只在末尾 `tests` 模块新增 `#[ignore]` 测试 `seven_day_query_latency`。
- **接口**　`tests/load.rs` 沿用 `tests/logging.rs` 的子进程模式（环境变量 `OPENFLOW_LOG_TEST_MODE` 选择档位），档位：`off`（过滤规则为 `error`，调用 `info!` 100 万次）、`steady`（20 万次 `info!`，登记事件 `logging.load`，每次间隔 ≤ 50 微秒）、`saturated`（200 万次 `info!` 不间隔）、`blocked`（另一线程用 `rusqlite` 打开同一 `logs.db` 并 `BEGIN IMMEDIATE` 持有 5 秒，期间生产 20 万次，释放后 `flush(10 秒)`，再 drop guard）。每个档位记录每次调用耗时（`Instant`），输出 p50、p99、最大值，`status()` 的各级丢弃数与写入失败数，flush 结果，drop guard 耗时。
- **步骤**
  1. 创建 `tests/load.rs`，每个档位一个 `#[ignore]` 测试，在子进程里 `init`（`with_stderr(false)`，`with_events` 登记 `logging.load`）。
  2. 在 `database.rs` 的测试里用 `Database::write_batch` 合成 7 天数据（200 万行，时间均匀分布在 7 天内，`project_id` 取 20 个值，消息含少量稀有关键词），测下列查询的耗时：`with_text("RARE_KEYWORD")`、`with_project_id(p)`、`with_task_id(t)`，各 10 次取 p95，打印；`/usr/bin/time` 读取峰值内存。
  3. 把测得数据写入模块规格验收的性能行。
- **注意事项与陷阱**
  - 全局订阅器只能在子进程里装；父测试只负责拉起并读取子进程的标准输出。
  - `blocked` 档用 `rusqlite` 直接开库，库路径是日志目录下的 `logs.db`；持锁线程要 `busy_timeout` 为 0，并在 5 秒后 `COMMIT`。
  - 不要把任何内容写入真实用户目录，全部用临时目录。
  - GPUI 输入到绘制延迟不在本任务内，由 `app`、`ui` 接入后的验证任务测量（见 [app 模块规格](../modules/app.md)），`logging-performance` 在该数据写入验收之后才可归档。
- **测试 / 执行命令**
  ```sh
  cargo test -p logging --locked --test load -- --ignored --nocapture --test-threads=1
  BIN=$(cargo test -p logging --locked --lib --no-run --message-format=json | jq -r 'select(.executable != null and .target.name == "logging") | .executable')
  /usr/bin/time -l "$BIN" database::tests::seven_day_query_latency --ignored --nocapture
  ```
- **预期结果（目标，实施者按迁移计划基线确认）**　`off` 档每次调用 p99 ≤ 5 微秒；`steady` 与 `saturated` 档 p99 ≤ 1 毫秒、最大值 ≤ 50 毫秒；`saturated` 与 `blocked` 档丢弃数大于 0 而进程不崩溃，状态可查询；`blocked` 档释放锁后 `flush` 返回 `Written` 或 `Degraded`，不返回挂起，drop guard ≤ 3.5 秒；关键词查询 p95 ≤ 2 秒，`project_id` 与 `task_id` 筛选 p95 ≤ 500 毫秒。超出时按顺序调整队列容量、批量提交，仍不满足再评估 FTS5 或 `project_id`、`task_id` 索引。
- **日志**　无。**i18n**　无。
- **来源 master**　无。
- **完成条件**　上面的命令在 macOS 与 Linux 各运行一次，数据写入模块规格验收；`cargo test -p logging --locked` 不含 `#[ignore]` 测试仍通过。
- **关闭的 issue**　`logging-performance`（含 GPUI 输入延迟数据）；为 `logging-query-project-filter` 提供查询耗时。

### LOG-8
**标题**　验证：Windows 与 Linux 的权限、文件占用与 WAL，以及进程强杀和断电后的恢复

- **目的**　取得非 macOS 平台和断电场景的证据，缺少它不能声称日志在这些场景可靠。
- **前置**　LOG-3。
- **文件**
  - 创建 `crates/logging/tests/platform.rs`：`#[cfg(windows)]` 与 `#[cfg(target_os = "linux")]` 平台测试。
  - 创建 `crates/logging/tests/power_loss.rs`：两阶段 `#[ignore]` 测试。
- **接口**
  - `platform.rs`：`windows_log_directory_acl_excludes_other_principals`（仅 Windows）：创建临时日志目录，`init` 后用 `Command::new("icacls")` 取目录与 `logs.db`、`exports` 的 ACL 文本，断言不含 `Everyone`、`BUILTIN\Users`、`Authenticated Users`。`log_file_held_open_does_not_block_shutdown`：另一进程以独占方式打开 `fallback.log`（Windows 用 `OpenOptions::share_mode(0)`，Linux 用 `File::try_lock`），写入若干事件后 drop guard，`LogGuard` 清理在 4 秒内返回。`read_only_directory_degrades_without_panicking`：只读目录上 `init` 返回 `Directory` 或降级成功，调用 `record_startup_failure` 到另一可写目录得到文件。
  - `power_loss.rs`：环境变量 `OPENFLOW_LOG_POWER_DIR`、`OPENFLOW_LOG_POWER_PHASE`（`write` 或 `verify`）。`write` 阶段 `init`，以固定节奏写入带递增序号 `count` 的 `logging.power` 事件并每秒 `flush(2 秒)`，把最近一次 `Written` 的序号追加到目录外的 `acknowledged.txt`（`sync_all`），无限循环直到被终止。`verify` 阶段只读打开 `logs.db`，执行 `PRAGMA integrity_check`，读最大 `count`，对照 `acknowledged.txt` 最后一行，打印丢失条数。
- **步骤**
  1. 创建两个测试文件，事件登记 `logging.power` 与数值字段 `count`。
  2. 在 Windows 与 Linux 的 CI（`windows-latest`、`ubuntu-latest`）加入命令（CI 配置由 WS-9 建立）。
  3. 执行进程强杀与断电流程并把结果写入模块规格验收。
- **注意事项与陷阱**
  - ACL 测试的临时目录必须在 `%LOCALAPPDATA%\Temp` 下（默认 `std::env::temp_dir()`），否则继承的 ACL 不同。
  - 断电只能在虚拟机上做硬断电（如 `virsh destroy`、VirtualBox “关闭电源”），不要用干净关机。
  - 进程强杀：Unix `kill -9`，Windows `taskkill /F /PID`。
  - 不使用 `unsafe`，不写入真实用户目录。
- **测试 / 执行命令**
  ```sh
  cargo test -p logging --locked --test platform
  OPENFLOW_LOG_POWER_DIR=$DIR OPENFLOW_LOG_POWER_PHASE=write cargo test -p logging --locked --test power_loss -- --ignored --nocapture
  OPENFLOW_LOG_POWER_DIR=$DIR OPENFLOW_LOG_POWER_PHASE=verify cargo test -p logging --locked --test power_loss -- --ignored --nocapture
  ```
  第一条在 `windows-latest` 与 `ubuntu-latest` 上运行。第二、三条之间先终止第二条的进程（强杀），再分别在虚拟机断电重启后重复一次。
- **预期结果**　`platform` 测试全部通过。`verify` 阶段 `integrity_check` 输出 `ok`，强杀后丢失条数不超过一个 flush 周期内的记录，断电后记录丢失范围并写入模块规格（`synchronous=NORMAL` 允许丢失最近提交，但库不得损坏）。
- **日志**　无。**i18n**　无。
- **来源 master**　无。
- **完成条件**　上面命令在三个平台运行并把结果写入模块规格验收；未通过的平台在模块规格中明确标注不支持。
- **关闭的 issue**　`logging-platform-coverage`。

### LOG-9
**各业务 crate 发布 `LOG_EVENTS` 并改写日志调用点**

- **目的**　事件词表是封闭集合，调用点的消息不是已登记的事件名时整条记录被替换为 `log event`，业务事件几乎全部丢失；本任务让每个 crate 登记词表并改写调用点。
- **前置**　LOG-3，以及各 crate 的模块内修复全部合并：WS-8、CV-6、PRV-5、AG-9、CN-7、APP-9。
- **文件**　对 `workspace`、`canvas`、`providers`、`agent`、`connectors`、`app` 各一次提交：
  - 在 crate 根模块（`crates/<crate>/src/<crate>.rs`）发布 `pub const LOG_EVENTS: LogEvents`。
  - 修改 `crates/<crate>/src/*.rs` 中含 `logging::{trace,debug,info,warn,error}!` 的文件（用 `grep -rln 'logging::\(trace\|debug\|info\|warn\|error\)!' crates/<crate>/src` 列出）。
  - 创建 `crates/<crate>/tests/log_events.rs`。
  - 修改 `crates/app/src/startup.rs`，在 `logging::init` 之前对每个 crate 的 `LOG_EVENTS` 调用 `LogConfig::with_events`。
- **接口**　`LogEvents::new(&[...])` 与 `with_numeric_fields(&[...])`，见 [logging 事件词表](../modules/logging.md#事件词表)。事件名为 `<crate>.<event>`，`<crate>` 段等于发出事件的 crate 名。
- **步骤**
  1. 列出该 crate 全部日志调用，给每个调用起一个事件名（动词过去式或名词，小写加下划线），登记到 `LOG_EVENTS`。
  2. 把调用的消息字符串改为事件名本身；字段只用词表允许的名称：`task_id`、`session_id`、`project_id`、`agent_run_id`、`state`、`status`、`error.code`、`error.id`、`error.causes` 与内置及登记的数值字段。需要区分情形时用不同事件名，不要放宽字段白名单。
  3. `agent` 中的 `run_id` 改为 `agent_run_id`。
  4. 在 `tests/log_events.rs` 里初始化日志到临时目录，触发该 crate 的每个事件（用其公开 API 的最小成功或失败路径），断言实时环里没有 `log event` 替换记录，且每个登记的事件名都出现过至少一次。
- **注意事项与陷阱**　不要在 `info` 及以上记录提示词、回复、路径、URL 或密钥；`library/` 包不依赖 `logging`，其事件由 `app` 用 `LogEvents::new` 代为登记；不要新增字段名绕过白名单。
- **测试**　各 crate 的 `tests/log_events.rs`；`logging` 已有的词表语法测试保持通过。
- **完成条件**　对每个 crate：`cargo test -p <crate> --locked --test log_events`、`cargo clippy -p <crate> --all-targets --locked -- --deny warnings`、`cargo fmt --check` 全部通过。
- **日志**　本任务本身就是日志改写；无新增事件之外的日志。**i18n**　无。
- **来源 master**　无。
- **关闭的 issue**　[logging-event-vocabulary](../../../issues/logging-event-vocabulary.md)（与 LOG-1、LOG-2 一起）。

## workspace

### WS-1

**标题**　声明 workspace 的新增公开类型、错误变体与占位签名

- **目的**　先把模块规格新增的全部公开项一次性放进 crate，使 WS-2 至 WS-8 只替换实现、不再改 `contracts.rs`、`workspace.rs`、`error.rs` 与清单，避免并行冲突。
- **前置**　无。先读 [workspace 模块规格“对外提供”](../modules/workspace.md#对外提供)和“事件与错误”。
- **文件**
  - 修改 `crates/workspace/Cargo.toml`：把 `serde_json = "1"` 改为 `serde_json = { version = "1", features = ["preserve_order"] }`。`notify`、`zip`、`rustix`、`uuid` 已在清单中，不改。
  - 修改 `crates/workspace/src/error.rs`：增加变体 `AmbiguousAlias`、`InvalidName`、`StaleCursor`，稳定码依次为 `workspace.ambiguous_alias`、`workspace.invalid_name`、`workspace.stale_cursor`。
  - 修改 `crates/workspace/src/workspace.rs`：为下面四个新文件增加 `mod` 行。
  - 修改 `crates/workspace/src/contracts.rs`：再导出本任务新增的全部公开类型。
  - 创建 `crates/workspace/src/private_temporary.rs`（`PrivateTemporaryRoot`、`PrivateTemporaryDirectory`）、`crates/workspace/src/directories.rs`（`DirectoryPageRequest`、`DirectoryPage`、`DirectoryCursor`、`open_or_create` 等方法所在的 `impl` 块）、`crates/workspace/src/export.rs`（`ExportOptions`、`ExportSummary`、`ArchiveProgress`、`ArchiveProgressSink`、`project_directory_name`）、`crates/workspace/src/settings_watch.rs`（`SettingsWatcher`、`SettingsChange`）。
  - 修改 `crates/workspace/src/files.rs`、`operations.rs`、`archive.rs`、`settings.rs`：只增加占位方法，不改既有代码。
- **接口**　全部签名以模块规格“契约”的 Rust 代码块为准，逐项照抄，不得增删。要点：
  - 值类型（可直接完整实现）：`WriteOptions`（`#[non_exhaustive]`、`Default`，方法 `owner_only`、`with_cancel`、`with_expected_entry`）、`DirectoryIdentity`（`as_str`、`parse`，`parse` 只验证文本形状）、`ArchiveTreeEntry`、`ArchiveTreeInspection`、`ExportOptions`、`ExportSummary`、`ArchiveProgress`、`DirectoryPageRequest`（`new(limit)` 把 `limit` 限制在 1 到 50）、`DirectoryPage`、`DirectoryCursor`、`SettingsRevision`、`SettingsChange`（`#[non_exhaustive]`）。
  - 句柄类型：`PrivateTemporaryRoot`、`PrivateTemporaryDirectory`、`SettingsWatcher` 只定义含私有字段的结构体。
  - 占位方法（返回 `Result` 的一律让占位体返回 `Err(WorkspaceError::UnsupportedFilesystem)`）：`WorkspaceRoot::open_or_create`、`Workspace::{read_limited, list_page, write_with_options, create_private_directory, open_directory_root, prepare_deletion_expecting, remove_stale_temporaries, stage_executable_archive, inspect_executable_archive, export_project_archive}`、`SettingsStore::{set_if, watch}`、`ProjectRegistry::{rename, scenes, register_scene, rename_scene, forget_scene}`、`PrivateTemporaryRoot::{open, sweep_abandoned, create_directory}`、`PrivateTemporaryDirectory::remove`、`project_directory_name` 的占位体除外（见下）。
  - 不返回 `Result` 的方法：`SettingsStore::revision` 占位体返回 `SettingsRevision(None)`；`PrivateTemporaryDirectory::path` 返回结构体中保存的 `PathBuf` 的引用；`SettingsWatcher::next` 占位体返回 `None`；`project_directory_name` 在 WS-1 不是占位，由 WS-8 实现，WS-1 只在 `export.rs` 里声明函数并返回 `WorkspacePath::parse("Openflow")` 的结果（解析成功是已知的，用 `match` 处理失败分支时返回该函数能构造的最小合法路径，不用 `unwrap`）。
- **步骤**
  1. 改清单，运行 `cargo build -p workspace`（不带 `--locked`）更新锁文件，审查 `Cargo.lock` 差异只含 `serde_json` 特性变化。
  2. 在 `error.rs` 增加三个变体，并补全稳定码映射和现有错误码表测试的期望。
  3. 创建四个新文件，写入类型与占位方法；`workspace.rs` 加 `mod`；`contracts.rs` 加 `pub use`。
  4. 在 `files.rs`、`operations.rs`、`archive.rs`、`settings.rs` 末尾（现有 `impl` 块之后、`#[cfg(test)]` 之前）追加占位方法。
  5. 为 `WriteOptions`、`DirectoryPageRequest`、`DirectoryIdentity::parse`、`DirectoryCursor::parse` 写单元测试。
- **注意事项与陷阱**
  - 新增枚举、选项结构体必须 `#[non_exhaustive]`，公开数据类型字段私有，用构建器访问，这是仓库的公共数据类型规则。
  - `DirectoryIdentity::parse` 与 `DirectoryCursor::parse` 对形状错误的输入返回 `InvalidPath` 与 `StaleCursor`，不 panic。
  - `serde_json` 特性在整个 cargo workspace 内统一生效；改完后运行 `cargo build --workspace --locked`，确认其他 crate 仍编译。
  - 占位方法在 WS-2 至 WS-8 被替换，替换者必须删除占位体。
- **日志与 i18n**　无日志，脚手架不执行 IO。i18n：三个新错误码需要 `ui` 键 `error.workspace.ambiguous_alias`、`error.workspace.invalid_name`、`error.workspace.stale_cursor`（默认 `en` 与 `zh-CN` 文本由 `ui` 施工单填写）；旧版没有对应键。
- **master 来源**　无，纯契约。
- **关闭的 issue**　无；为 `workspace-contract-gaps.md`、`workspace-settings-external-change.md`、`workspace-published-file-mode.md`、`workspace-hard-link-alias.md` 提供类型前提。
- **测试**　`crates/workspace/src/contracts.rs` 的单元测试：`write_options_default_is_not_owner_only`、`directory_page_limit_is_clamped_to_fifty`、`directory_identity_rejects_malformed_text`、`directory_cursor_rejects_malformed_text`、`error_codes_are_stable`（断言三个新码字符串）。
- **完成条件**
  - `cargo fmt --check` 退出 0。
  - `cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p workspace --locked` 全部通过且包含上列五个新测试。
  - `cargo build --workspace --locked` 退出 0。
  - 依赖图检查输出 `logging,types`。

### WS-2

**标题**　隐藏暂存名、清理遗留暂存物并统一发布文件权限

- **目的**　暂存文件和目录不属于用户数据，必须对枚举、监听、复制不可见，崩溃遗留物要有安全的清理入口；同时让写入选项（`owner_only`）可用，并用测试固定 Unix 上发布文件一律 `0600`。
- **前置**　WS-1。
- **文件**
  - 修改 `crates/workspace/src/files.rs`：`list` 过滤；`write_with_options` 实现；`write` 与 `write_checked` 内部改为经默认 `WriteOptions` 调用。
  - 修改 `crates/workspace/src/operations.rs`：复制遍历过滤；`remove_stale_temporaries` 实现；创建一个 `pub(crate) fn is_temporary_name(name: &str) -> bool`，供各处共用。
  - 修改 `crates/workspace/src/watch.rs`：监听事件过滤。
  - 修改 `crates/workspace/tests/{files,operations,watch,archive}.rs`。
- **接口**
  - `pub(crate) fn is_temporary_name(name: &str) -> bool`：对 `.openflow-<UUID>.tmp`、`.openflow-<UUID>.stage`、`.write-<UUID>.tmp` 返回真，`<UUID>` 是小写带连字符的 36 字符 UUID；其他名称（包括以 `.openflow-` 开头但格式不符的）返回假。调用者：`list`、`list_page`（WS-4）、`watch`、`export_project_archive`（WS-8）、项目复制。
  - `Workspace::remove_stale_temporaries(&self, older_than: Duration, cancel: &CancellationToken) -> Result<u64, WorkspaceError>`：遍历项目树，删除名称满足 `is_temporary_name`、最后修改时间早于 `now - older_than` 的普通文件和 `.stage` 目录，返回删除条目数。调用者：`app` 在取得编辑租约后调用，保留时长 24 小时。
  - `Workspace::write_with_options(&self, path, bytes, mode, options: WriteOptions) -> Result<FileRevision, WorkspaceError>`。
- **步骤**
  1. 阅读 `files.rs` 的 `write_prepared`（现有 `permissions: Option<u32>` 内部参数，缺省 `0o600`）。让 `write_with_options` 调用同一内部路径，`owner_only` 在 Unix 上使用 `0o600`（已是缺省）；`with_cancel` 的令牌替换调用方传入的令牌；`with_expected_entry` 等同 `write_checked`。
  2. 在 `operations.rs` 增加 `is_temporary_name`。写成手工解析：前缀与后缀匹配后，中间部分用 `uuid::Uuid::parse_str` 解析并要求其小写连字符形式等于原文本。
  3. 在 `list`（`files.rs`）的逐条目循环里，对 `is_temporary_name(name)` 为真的条目 `continue`，位置紧接现有跳过不可表示条目之后。
  4. 在 `watch.rs` 的事件路径上，对最后一段名称满足 `is_temporary_name` 的事件丢弃；不改变其他事件。
  5. 在 `operations.rs` 的递归复制遍历里同样跳过这些名称。
  6. 实现 `remove_stale_temporaries`：用已打开的项目根句柄逐目录遍历（不跟随链接）；对每个满足名称与年龄条件的条目，先用 `symlink_metadata` 风格的句柄元数据确认是普通文件或目录，再删除；`.stage` 目录用不跟随链接的递归删除（目录内无论何种类型一并移除，不进入符号链接）；每次迭代检查取消。
  7. 为下列测试写代码，运行并修正。
- **注意事项与陷阱**
  - 暂存和析构路径本身不得凭名称回收目录，只有 `remove_stale_temporaries` 可以，且调用方保证已持有该项目编辑租约；本函数不检查租约（租约由 `app` 持有），文档注释写在规格里，代码里不加注释。
  - 年龄用文件的最后修改时间；时钟回拨导致的未来时间视为“不够老”，不删除。
  - 不要把 `.openflow-` 前缀的所有名称都当临时名：用户可能有同前缀的文件。必须匹配完整的 UUID 形状。
  - Windows 分支不在本任务范围；平台调用保持 `cfg(unix)` 既有结构。
  - 写入选项的 `owner_only` 在 Windows 上返回 `UnsupportedFilesystem` 的实现属于 Windows 方案决定之后（见模块规格“待定问题”），本任务只实现 Unix 路径，Windows 路径留现有的缺省行为不变。
- **日志与 i18n**　`remove_stale_temporaries` 在结束时记录一条 `info`：消息 `stale temporaries removed`，字段 `count`、`duration_ms`，继承调用方的项目会话 span；单个条目删除失败记录 `warn`，字段 `error.code`，不含路径。i18n：无新增用户可见文本。
- **master 来源**　`master:packages/file/src/index.ts` 的 `writeAtomic`（临时名 `.write-<UUID>.tmp`、默认模式 `0600`）。保留：默认 `0600`、临时名约定。丢弃：Node 与 Bun 的转发层。
- **关闭的 issue**　`workspace-temporary-file-visibility.md`、`workspace-published-file-mode.md`（Unix 部分）。
- **测试**
  - `crates/workspace/tests/operations.rs`：`list_hides_temporary_names`、`copy_skips_temporary_names`、`stale_temporaries_older_than_threshold_are_removed`、`stale_temporaries_newer_than_threshold_are_kept`、`stale_cleanup_does_not_follow_symlinks_inside_stage_directory`（在 `.stage` 目录里放指向项目外临时目录的符号链接，断言外部目录内容保留）、`names_with_openflow_prefix_but_bad_uuid_are_kept`。
  - `crates/workspace/tests/watch.rs`：`temporary_names_do_not_emit_events`。
  - `crates/workspace/tests/files.rs`：`written_file_mode_is_owner_only`、`overwrite_resets_mode_to_owner_only`（先建 `0644` 文件再覆盖，断言 `0600`）、`write_with_options_cancel_before_publish_leaves_old_content`。
  - `crates/workspace/tests/archive.rs`：`unpacked_files_are_owner_only`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p workspace --locked` 通过，新增测试全部出现在输出的 `ok` 列表里。
  - 依赖图检查输出 `logging,types`。

### WS-3

**标题**　不存在叶子的结构许可按最深已存在祖先目录身份登记

- **目的**　`Assets/New.txt` 与 `assets/new.txt` 在大小写不敏感卷上是同一目标，却因拼写不同得到两张结构许可，可并发执行并破坏互斥。
- **前置**　WS-2（同改 `files.rs`）。
- **文件**　修改 `crates/workspace/src/access.rs`（结构许可键）、`crates/workspace/src/files.rs`（`resolve_lock_path` 返回祖先身份）、`crates/workspace/tests/operations.rs`。
- **接口**　`access.rs` 的结构许可键由规范化字符串改为枚举 `StructuralKey::Existing(String)` 与 `StructuralKey::Missing { ancestor: WorkspaceEntryKey }`，其中 `ancestor` 是最深已存在祖先目录的目录项键（来自 `platform.rs` 的身份）。同一 `ancestor` 下，任意两个含不存在路径段的结构操作互斥，后到者返回 `WorkspaceError::Busy`。该类型为 crate 内部，不进入公开契约。
- **步骤**
  1. 读 `files.rs` 的 `resolve_lock_path`：逐段解析已有路径段为磁盘真实名称，遇到不存在的段停止。
  2. 让它同时返回“已解析的磁盘名称前缀”和“最深已存在祖先目录的目录项键”，并标明剩余的不存在段数。
  3. 在 `access.rs` 的结构许可注册表里：剩余段数为 0 用 `Existing(磁盘名称路径)`；大于 0 用 `Missing { ancestor }`。相交判断：`Missing` 与同 `ancestor` 的任何 `Missing` 相交；`Missing` 与其子树内的 `Existing` 不会同时出现（因为 `Existing` 的祖先已存在，路径更深时其前缀是该 `ancestor`，规则：若 `Existing` 路径以该祖先路径为前缀，则相交）。
  4. 更新所有调用点，写测试。
- **注意事项与陷阱**
  - 目录项键来自文件系统身份，不得用小写路径或 inode 数字拼接。
  - 返回 `Busy` 而不是等待：结构操作的现有语义是遇到相交立即 `Busy`。
  - 不要让不存在叶子的许可越过符号链接：`resolve_lock_path` 在遇到链接时已经返回错误，保持这一点。
  - 大小写敏感卷上 `Assets/New.txt` 与 `assets/new.txt` 是不同目标，但按本规则同祖先下仍互斥，这是设计接受的保守结果，测试在两种卷上都应该得到 `Busy`。
- **日志与 i18n**　无日志（`Busy` 由调用方处理时记录）；i18n 无新增（`workspace.busy` 已存在）。
- **master 来源**　`master:apps/server/src/utils/workspace/files.ts` 的 `lockWorkspaceFiles`（相交路径加锁）。保留：相交即互斥。丢弃：按字符串前缀判断（大小写不敏感卷上不成立）。
- **关闭的 issue**　`workspace-structural-alias-intersection.md`。
- **测试**　`crates/workspace/tests/operations.rs`：`alias_spelled_missing_leaf_conflicts`（两个任务分别对 `Assets/New.txt`、`assets/new.txt` 做 `create_directory`，用屏障让第一个持有许可，第二个返回 `Busy`）、`missing_leaves_in_different_parents_do_not_conflict`、`existing_target_alias_still_resolves_to_disk_spelling`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p workspace --locked` 通过。
  - 依赖图检查输出 `logging,types`。

### WS-4

**标题**　数据目录创建、素材库根、分页检索、私有临时根与删除身份比对

- **目的**　`app` 与 `connectors` 需要创建数据目录、把 `assets/` 当作独立根使用、分页检索素材、为浏览器资料建私有目录并在启动时清扫，以及按已记录身份删除目录。
- **前置**　WS-2（`is_temporary_name`、`operations.rs`）、WS-3（许可模型）、WS-6（`platform.rs` 的 `directory_identity`）。
- **文件**　修改 `crates/workspace/src/directories.rs`、`src/private_temporary.rs`、`src/operations.rs`（`prepare_deletion_expecting`）；创建 `crates/workspace/tests/directories.rs`、`tests/private_temporary.rs`。
- **接口**　全部沿用 WS-1 的签名；规则见 [模块规格“数据目录、素材库与私有临时根”](../modules/workspace.md#数据目录素材库与私有临时根)。要点：
  - `WorkspaceRoot::open_or_create(path)`：路径必须绝对（否则 `InvalidPath`）；逐级创建缺失目录，新建目录 `0700`，已存在的目录权限不变；最终目标已存在但不是目录返回 `AlreadyExists`，是链接返回 `Symlink`。
  - `Workspace::create_private_directory(path)`：在根内按同样规则逐层创建 `0700` 目录。
  - `Workspace::open_directory_root(path)`：句柄相对打开子目录，返回与父根共享协调器的 `WorkspaceRoot`。
  - `Workspace::read_limited(path, max_bytes, cancel)`：元数据与分段读取两个阶段都检查上限，超限返回 `FileTooLarge`（该变体已存在）。
  - `Workspace::list_page(path, request, cancel)`：`limit` 1 到 50；每页最多扫描 2000 个条目；带检索词时递归（深度不超过 64），仅返回名称与路径小写后包含检索词的文件；条目按路径字节序深度优先；游标绑定根身份、起始目录和检索词，记录最后返回的路径。
  - `Workspace::prepare_deletion_expecting(target, recursive, expected: &DirectoryIdentity)`：当前目录身份与 `expected` 不同返回 `Conflict`。
  - `PrivateTemporaryRoot::open(data_directory: &WorkspaceRoot)`：创建或打开 `tmp/`（`0700`）。
  - `PrivateTemporaryRoot::create_directory(prefix)`：创建 `<prefix>-<UUID>/`，其中创建 `.owner` 文件并对其持有 `File::try_lock` 独占锁，直到 `PrivateTemporaryDirectory` 被移除或丢弃。`prefix` 必须是单个合法路径段。
  - `PrivateTemporaryRoot::sweep_abandoned(cancel)`：只删除能取得 `.owner` 锁的目录（属主已退出），以及缺少 `.owner` 且创建超过 60 秒的目录；删除不跟随链接，目录内的链接、套接字等直接移除；返回删除数。
  - `PrivateTemporaryDirectory::{path, remove}`：`remove` 显式清理并报告失败；丢弃时安排后台清理。
- **步骤**
  1. `open_or_create`：对绝对路径逐段处理，已存在则以不跟随链接方式确认是目录，缺失则 `mkdir`（`0700`）；最后以现有 `open` 的句柄方式打开。
  2. `create_private_directory`、`open_directory_root`：复用 WS-3 的结构许可，创建后再句柄相对打开。
  3. `read_limited`：先读元数据，大于 `max_bytes` 立即返回超限；再分段读取并累计，超限即停。
  4. `list_page`：用深度优先迭代器，游标内容编码“根身份、起始目录、检索词、最后路径”，用 URL 安全 base64 或十六进制文本；解析失败、根身份不符、目录或检索词不符都返回 `StaleCursor`。续页从最后路径之后（路径字节序大于它的第一个条目）继续。跳过 `is_temporary_name` 的名称。
  5. `prepare_deletion_expecting`：先用 WS-6 的 `directory_identity` 取目标当前身份，与 `expected` 比较，一致才走现有 `prepare_deletion` 路径。
  6. `PrivateTemporaryRoot`：`create_directory` 先创建目录再创建 `.owner` 并加锁（`std::fs::File::try_lock`，稳定于 Rust 1.89），锁文件句柄存入 `PrivateTemporaryDirectory`。`sweep_abandoned` 对每个子目录尝试打开 `.owner` 并 `try_lock`：拿到锁说明属主已退出，删除；拿不到锁跳过；没有 `.owner` 时检查目录修改时间是否超过 60 秒。
  7. 写测试。
- **注意事项与陷阱**
  - 多个 Openflow 进程可同时运行，所以不能在启动时无条件清空 `tmp/`，否则会删除另一个进程仍在使用的浏览器资料目录；必须靠 `.owner` 锁判断存活。
  - `.owner` 锁文件不要用 `lock()`（阻塞），只用 `try_lock`。
  - 删除不得跟随符号链接：浏览器资料目录内可能含指向外部的链接或套接字；使用不跟随链接的递归删除，遇到非普通条目直接 `unlink`。
  - 分页的“最后路径之后”要按与排序相同的比较规则，否则翻页重复或遗漏。
  - 游标不透明，调用方不得解析；不得包含绝对路径。
  - Windows 上相关调用在方案决定前返回 `UnsupportedFilesystem`。
- **日志与 i18n**　`sweep_abandoned` 记录一条 `info`：消息 `private temporary directories swept`，字段 `count`、`duration_ms`；单个删除失败 `warn`，字段 `error.code`。其余无日志。i18n：`StaleCursor` 已由 WS-1 登记，无新增。
- **master 来源**　`master:apps/server/src/utils/workspace/index.ts`（`getWorkspaceRoot`，`0700`）；`master:apps/server/src/utils/assets/index.ts`（`getAssetsDirectory`、`readAssetFile`、`queryAssets`：每页最多 50、默认 20、扫描最多 2000、递归深度 64、名称与路径小写子串、游标绑定目录与检索词）。保留：这些上限与语义。丢弃：进程内迭代器缓存与 HTTP 外壳；浏览器资料目录是新增需求，旧版无对应物。
- **关闭的 issue**　`workspace-contract-gaps.md`、`workspace-executable-archive.md`（删除身份部分，剩余由 WS-5 完成）。
- **测试**
  - `crates/workspace/tests/directories.rs`：`open_or_create_builds_missing_parents_with_owner_only_mode`、`open_or_create_rejects_symlink_leaf`、`open_directory_root_shares_coordinator`、`read_limited_rejects_by_metadata`、`read_limited_rejects_while_streaming`、`list_page_caps_limit_at_fifty`、`list_page_scan_cap_returns_cursor`、`list_page_search_is_recursive_and_case_insensitive`、`list_page_depth_cap_is_sixty_four`、`list_page_cursor_survives_insertions_without_duplicates`、`list_page_cursor_with_other_query_is_stale`、`prepare_deletion_expecting_rejects_replaced_directory`。
  - `crates/workspace/tests/private_temporary.rs`：`create_directory_holds_owner_lock`、`sweep_skips_directory_locked_by_live_holder`（同一测试里再开一个句柄持锁）、`sweep_removes_directory_of_exited_holder`（子进程创建后被 `kill -9`，用 `std::process::Command` 启动测试自身的辅助模式）、`sweep_removes_symlinks_and_sockets_inside`、`sweep_keeps_young_directory_without_owner_file`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p workspace --locked --test directories --test private_temporary` 报告全部通过；随后 `cargo test -p workspace --locked` 通过。
  - 依赖图检查输出 `logging,types`。

### WS-5

**标题**　可执行包的暂存与目录树检查

- **目的**　`connectors` 的 MCPB 安装需要发布一个可执行目录树，并在启动前确认磁盘上的树仍是安装时的树。
- **前置**　WS-4（含其传递前置 WS-6 提供的 `directory_identity`）。
- **文件**　修改 `crates/workspace/src/archive.rs`、`crates/workspace/tests/archive.rs`。
- **接口**　`stage_executable_archive(&self, archive: &[u8], target: &WorkspacePath, limits: ArchiveLimits, executable_entries: &[WorkspacePath], cancel) -> Result<StagedProject, WorkspaceError>` 与 `inspect_executable_archive(&self, target, limits, executable_entries, cancel) -> Result<ArchiveTreeInspection, WorkspaceError>`，规则见 [模块规格“可执行包”](../modules/workspace.md#可执行包)。
- **步骤**
  1. 阅读 `archive.rs` 现有的项目归档暂存（逐条目校验、逐段写入同步、独占发布）。让可执行包复用同一暂存与 `StagedProject::publish`，增加参数 `executable_entries`。
  2. 校验 `executable_entries`：每项必须出现在归档内、是普通文件（不是目录、链接或重解析点），且在大小写折叠后不重复；违反返回 `InvalidPath`（不在归档内或重复）或 `UnsupportedEntry`（目录或链接）。
  3. Unix 权限：暂存目录及所有子目录 `0700`，普通文件 `0600`，白名单文件 `0700`；用显式 `fchmod`，不依赖 umask。
  4. `inspect_executable_archive`：用能力句柄遍历已发布目录，对每个普通文件计算 SHA-256，记录相对路径、哈希、可执行位（执行位是否存在，且只当它在白名单里时为真，不读取归档里的模式），按路径字节序排序；拒绝链接，拒绝权限异常（目录非 `0700`、文件非 `0600`/`0700`），超出 `ArchiveLimits` 返回 `ArchiveLimit`；遍历期间目录身份变化返回 `Conflict`。返回 `ArchiveTreeInspection::identity` 为遍历前后一致的 `DirectoryIdentity`。
  5. 写测试。
- **注意事项与陷阱**
  - 可执行位不能来自 ZIP 条目自带的 Unix 模式，那是不可信输入；只依据 `executable_entries`。
  - 树摘要的编码和比较归 `connectors`，本任务不解释条目含义，也不实现摘要拼接。
  - 暂存目录的遗留物只由 `remove_stale_temporaries` 清理（WS-2），失败路径只清理本次确认归属的暂存目录。
  - Windows 上校验“仅当前用户”的方案属于模块规格“待定问题”，决定前返回 `UnsupportedFilesystem`。
  - 大小写不敏感卷上两个仅大小写不同的条目会互相覆盖，必须在暂存阶段按折叠后的名称检测重复并拒绝。
- **日志与 i18n**　复用项目归档的 `info`（成功条目数、字节数、`duration_ms`）；无新增 i18n（使用已有错误码）。
- **master 来源**　无旧版对应物（MCPB 是新功能）；保留项目归档的 ZIP 规则：`master:apps/server/src/routes/workspaces/clone.ts`（上限 512 MiB、20 000 条目）。可执行包的上限由 `connectors` 通过 `ArchiveLimits` 传入（50 MiB 压缩、200 MiB 解压、20 000 条目）。
- **关闭的 issue**　`workspace-executable-archive.md`。
- **测试**　`crates/workspace/tests/archive.rs`：`executable_archive_sets_expected_modes`、`executable_entry_missing_from_archive_is_rejected`、`executable_entry_that_is_directory_is_rejected`、`executable_entry_that_is_symlink_is_rejected`、`case_duplicate_executable_entries_are_rejected`、`inspect_reports_sorted_digests_and_executable_bits`、`inspect_detects_replaced_file_content`、`inspect_detects_changed_directory_identity`、`inspect_rejects_symlink_and_bad_mode`、`stage_cancel_leaves_no_target`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p workspace --locked --test archive` 通过。
  - 依赖图检查输出 `logging,types`。

### WS-6

**标题**　硬链接别名拼写返回 AmbiguousAlias

- **目的**　同一 inode 有多个硬链接且请求名称不是磁盘拼写时，当前返回含糊的 `UnsupportedFilesystem`，调用方无法区分并重试。
- **前置**　WS-3（同改 `files.rs`）。
- **文件**　修改 `crates/workspace/src/platform.rs`、`crates/workspace/src/files.rs`、`crates/workspace/tests/paths.rs`、`crates/workspace/tests/files.rs`。
- **接口**　`platform.rs` 的真实名称解析（`actual_name_for_identity`）在多候选时返回 `WorkspaceError::AmbiguousAlias`；磁盘拼写的请求总能成功。同时在 `platform.rs` 增加 `pub(crate) fn directory_identity(handle) -> DirectoryIdentity`（由设备号与对象编号生成文本形式），供 WS-4 与 WS-5 使用；所以 WS-4 以 WS-6 为前置。
- **步骤**
  1. 读 `platform.rs` 中 `candidate.is_some()` 的分支：把返回的错误改为 `AmbiguousAlias`。
  2. 确认请求名称恰等于某个候选的磁盘拼写时直接返回该名称，不进入歧义分支。
  3. 增加 `directory_identity` 辅助（`DirectoryIdentity` 的内部文本为 `<设备号十六进制>:<对象编号十六进制>`）。
  4. 写测试。
- **注意事项与陷阱**
  - 只在“请求名称不是磁盘拼写”时才有歧义；精确拼写必须成功，否则所有硬链接文件都打不开。
  - `AmbiguousAlias` 不得被其他分支吞成 `NotFound`。
  - 大小写不敏感卷与敏感卷上行为一致：以磁盘拼写为准的精确比较优先。
  - `app` 的“用 `list` 返回的拼写重试”属于 `app`，本任务不实现。
- **日志与 i18n**　无日志（错误交给调用方）。i18n：键 `error.workspace.ambiguous_alias` 已由 WS-1 登记。
- **master 来源**　无旧版对应物（旧版按路径字符串工作）。
- **关闭的 issue**　`workspace-hard-link-alias.md`。
- **测试**　`crates/workspace/tests/files.rs`：`hard_link_exact_spelling_reads_and_writes`、`hard_link_alias_spelling_is_ambiguous`（大小写不同的请求名称，在大小写不敏感卷上有两个硬链接时）、`ambiguous_alias_is_not_not_found`；`crates/workspace/tests/paths.rs`：`ambiguous_alias_error_code_is_stable`。在大小写敏感卷上，别名拼写本来就是不同名称，相关测试以 `cfg` 或运行时探测跳过并打印原因。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p workspace --locked --test paths --test files` 通过。
  - 依赖图检查输出 `logging,types`。

### WS-7

**标题**　设置修订号、条件写入、外部修改监听与项目和场景登记

- **目的**　`connectors` 的审批摘要和 `app` 的设置队列需要乐观并发检查；用户在外部编辑设置要立即可见；项目改名和最近场景需要登记接口。
- **前置**　WS-1。
- **文件**　修改 `crates/workspace/src/settings.rs`（`revision`、`set_if`、`ProjectRegistry` 新方法）、`crates/workspace/src/settings_watch.rs`（`SettingsWatcher`）、`crates/workspace/tests/settings.rs`。
- **接口**　全部沿用 WS-1 签名，规则见 [模块规格“设置文件与项目列表”](../modules/workspace.md#设置文件与项目列表)。要点：
  - `SettingsStore::revision()`：返回缓存对应的 `SettingsRevision`；文件不存在为空。
  - `set_if(expected, path, value)`：先比较 `expected` 与缓存修订，不同返回 `Conflict`，不写盘；相同再按 `set` 的规则校验磁盘修订并写入。
  - `SettingsStore::watch()`：监听数据目录里的 `settings.json`（目录级、非递归、只关注该名称，忽略自身写入引起的事件），去抖后自动 `reload`，成功发 `SettingsChange::Reloaded(revision)`，读取或解析失败保留上一份缓存并发 `ReloadFailed(error)`；后端不可用时 `watch` 返回错误。
  - `ProjectRegistry::rename(directory, name)`：去首尾空白，空名称 `InvalidName`，未登记目录 `NotFound`，同目录的当前项目同步更新，返回更新后的 `ProjectEntry`。
  - `scenes()`、`register_scene(root)`、`rename_scene`、`forget_scene`：`sceneList` 条目与项目条目同形（`directory`、`name`、`lastOpenedAt`）；`register_scene` 以规范目录去重并置首，保留已有名称，缺省名称取目录名；各操作保留未知字段和另一份列表。
- **步骤**
  1. 在 `settings.rs` 读现有的 `set`：它已在写入时校验磁盘修订，`SettingsRevision` 只是对该修订的包装。实现 `revision` 与 `set_if`，复用 `set` 的内部写入函数。
  2. 在 `settings_watch.rs` 用 `notify`（清单已有）建立监听；事件到达后等待 200 毫秒（去抖），再调用内部的 `reload`；用 `tokio::sync::mpsc` 通道把结果交给 `SettingsWatcher::next`；丢弃 `SettingsWatcher` 即取消监听任务。
  3. 对自身写入引起的事件：记录最近一次自己写入的修订，事件触发后的 `reload` 若得到的修订与缓存相同则不发 `Reloaded`。
  4. 在 `ProjectRegistry` 增加五个方法；沿用 `register` 内部的读改写与去重辅助，不要复制规范化逻辑。
  5. 写测试。
- **注意事项与陷阱**
  - `serde_json` 必须启用 `preserve_order`（WS-1 已声明）；单独运行 `cargo test -p workspace` 也要保序，测试里用键序断言覆盖。
  - 监听任务不得持有设置写锁；`reload` 与 `set` 串行，沿用现有互斥。
  - `settings.json` 内容损坏时 `reload` 失败，缓存必须保留，原文件不得被改写。
  - `watch` 的去抖间隔是内部常量，不暴露为公共选项。
  - 日志中不记录设置值或完整路径。
- **日志与 i18n**　`watch` 建立与结束各一条 `debug`；自动重载成功 `info`（消息 `settings reloaded`，字段 `duration_ms`）；失败 `warn`（字段 `error.code`）。i18n：`InvalidName` 键已登记；`SettingsChange::ReloadFailed` 的界面提示键 `settings.reload_failed`（默认 `en` 文本与 `zh-CN` 文本由 `ui` 施工单填写，旧版无对应键）。
- **master 来源**　`master:apps/server/src/utils/conf/index.ts`（`conf` 每次读取重读磁盘，`watch: true`）；`master:apps/web/src/stores/workspace.ts` 的 `renameProject`、`addScene`、`renameScene`、`removeScene`；`master:apps/web/src/stores/settings.ts`。保留：重读与监听语义，改名去空白不得为空，场景与项目分开存放。丢弃：浏览器 `localStorage` 适配。
- **关闭的 issue**　`workspace-settings-external-change.md`、`workspace-registry-rename-scenes.md`。
- **测试**　`crates/workspace/tests/settings.rs`：`revision_changes_after_set`、`set_if_with_stale_revision_conflicts_without_writing`、`set_if_with_current_revision_writes`、`external_edit_emits_reloaded`、`corrupt_external_edit_emits_reload_failed_and_keeps_cache`、`own_write_does_not_emit_reloaded`、`key_order_is_preserved_when_only_workspace_is_built`、`rename_trims_and_rejects_blank_name`、`rename_unknown_directory_is_not_found`、`rename_updates_current_project`、`scene_register_dedupes_and_moves_to_front`、`scene_rename_and_forget_keep_other_lists`、`scene_operations_preserve_unknown_fields`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p workspace --locked --test settings` 通过。
  - `cargo tree -p workspace -e features -i serde_json` 输出含 `preserve_order`。
  - 依赖图检查输出 `logging,types`。

### WS-8

**标题**　项目导出 ZIP 与克隆目录命名

- **目的**　用户需要把项目导出为 ZIP；克隆项目需要安全、可预测的目标目录名。
- **前置**　WS-2（`is_temporary_name`）、WS-4（打开目标目录根的方法与许可模型）。
- **文件**　修改 `crates/workspace/src/export.rs`；创建 `crates/workspace/tests/export.rs`。
- **接口**　沿用 WS-1 签名，规则见 [模块规格“项目导出”](../modules/workspace.md#项目导出)与“ZIP 项目发布”。要点：
  - `Workspace::export_project_archive(&self, destination: &WorkspaceRoot, file_name: &WorkspacePath, options: ExportOptions, cancel) -> Result<ExportSummary, WorkspaceError>`：目标目录的规范路径位于项目根之内（含相等）返回 `InvalidPath`；默认上限且最大：条目 10 000、文件字节总数 1 GiB、产出 ZIP 1 GiB，`ExportOptions::with_limits` 只能收紧；逐目录枚举，拒绝含 `\` 或 `:` 的名称（`InvalidPath`）、符号链接（`Symlink`）、特殊文件（`UnsupportedEntry`），跳过 `is_temporary_name`；文件以不跟随链接的句柄打开，打开后比对设备号与对象编号与枚举时一致，否则 `Conflict`；读取字节计入上限，超限 `ArchiveLimit`；ZIP 按流写入暂存文件（Deflate 快速级别），每个条目和至少每 1 MiB 读取后检查取消并回调 `ArchiveProgress`；同步后发布，`overwrite` 为假时目标存在返回 `AlreadyExists`，为真则原子替换；失败或取消清理暂存且不留目标；导出文件使用 Unix 默认新文件权限（`0666` 去 umask）。
  - `project_directory_name(display_name: &str) -> WorkspacePath`：把 `<>:"/\|?*` 与控制字符替换为 `_`，去掉结尾的点和空格，截为 80 个字符；结果为空或其主干（首个 `.` 之前）是 Windows 保留设备名（`CON`、`PRN`、`AUX`、`NUL`、`COM1` 至 `COM9`、`LPT1` 至 `LPT9`，不区分大小写）时改用 `Openflow`；再追加 `-` 与 8 位小写十六进制随机后缀；返回值总能通过 `WorkspacePath::parse`。
- **步骤**
  1. 实现 `project_directory_name`：先逐字符替换，再裁剪结尾，再按字符（不是字节）截断到 80，再判断空与保留名，最后追加随机后缀（用 `uuid::Uuid::new_v4` 的前 8 个十六进制字符）。
  2. 实现导出：先校验目标不在项目内；打开暂存文件（目标目录内的 `.openflow-<UUID>.tmp`，`0666` 去 umask 的模式）；用 `zip` 的流式写入器；遍历时检查条目数与字节数；ZIP 完成后同步，再按 `overwrite` 选择独占发布或覆盖发布。
  3. 取消与失败时删除暂存文件。
  4. 写测试。
- **注意事项与陷阱**
  - 80 个字符按 `char` 计，不要在多字节字符中间截断。
  - 目录项在枚举与打开之间可能被替换为链接或另一文件：必须用打开后的句柄元数据比对设备号与对象编号，不要信任枚举结果。
  - 进度回调在阻塞线程上执行，不得持有内部锁时调用。
  - 导出的 ZIP 文件由用户保管，不要设为 `0600`。
  - 项目目录里的 `.agent/` 会话目录与 `assets/` 一并导出，沿用旧版（旧版导出整棵项目目录）。
  - 目标名称（`file_name`）必须是单段合法 `WorkspacePath`。
- **日志与 i18n**　导出完成 `info`：消息 `project exported`，字段 `entries`、`bytes`、`archive_bytes`、`duration_ms`；失败由调用方记录。i18n：导出相关提示（进度、完成、失败）由 `ui` 施工单登记；`ArchiveLimit`、`AlreadyExists` 等错误码已存在。
- **master 来源**　`master:apps/server/src/routes/workspaces/files/export.ts`（导出，上限、拒绝规则、设备号与 inode 比对、可取消）；`master:apps/server/src/routes/workspaces/clone.ts`（目录名净化、保留设备名、80 字符、随机后缀、300 秒期限）。保留：全部上限与拒绝规则、命名规则。丢弃：整包内存缓冲、HTTP 响应与下载文件名；300 秒期限由 `app` 通过取消令牌实现，不在本模块内部计时。
- **关闭的 issue**　`workspace-project-export.md`。
- **测试**　`crates/workspace/tests/export.rs`：`exported_archive_round_trips_project_bytes`、`export_rejects_entry_count_over_limit`、`export_rejects_byte_total_over_limit`、`export_rejects_backslash_and_colon_names`、`export_rejects_symlink_and_special_files`、`export_rejects_file_replaced_after_enumeration`（用测试钩子在打开前替换文件）、`export_rejects_destination_inside_project`、`export_cancel_leaves_no_target`、`export_existing_target_requires_overwrite`、`export_skips_temporary_names`、`export_reports_progress`；`project_directory_name` 单元测试放在 `export.rs`：`illegal_characters_become_underscores`、`trailing_dots_and_spaces_are_trimmed`、`long_names_are_truncated_by_chars`、`reserved_device_names_fall_back`、`empty_name_falls_back`、`result_always_parses_as_workspace_path`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p workspace --locked --test export` 通过，`cargo test -p workspace --locked --lib` 通过。
  - 依赖图检查输出 `logging,types`。

### WS-9

**标题**　在 Linux、大小写敏感 APFS 与断电模拟下验证 workspace

- **目的**　当前只在 macOS 默认（大小写不敏感）APFS 运行过测试；路径别名、独占发布和租约在其他文件系统上的行为必须被实际验证。
- **前置**　WS-1 至 WS-8 合并。
- **文件**　创建 `.github/workflows/workspace-platform.yml`；若测试失败，修改对应的 `crates/workspace/src/*.rs` 与 `tests/*.rs`。
- **接口**　无新增公共接口。
- **步骤**
  1. 创建 GitHub Actions 工作流：触发于 `pull_request` 与 `push` 到 `rust`；两个任务：`ubuntu-latest` 与 `macos-latest`；步骤为 `actions/checkout`、`dtolnay/rust-toolchain@stable`、运行 `cargo test -p workspace --locked`。Linux 任务额外运行 `cargo clippy -p workspace --all-targets --locked -- --deny warnings`。
  2. 在 macOS 开发机创建大小写敏感 APFS 卷并运行同一套测试：
     - `hdiutil create -size 1g -fs "Case-sensitive APFS" -volname OFCS "$TMPDIR/ofcs.dmg"`
     - `hdiutil attach "$TMPDIR/ofcs.dmg"`
     - `TMPDIR=/Volumes/OFCS cargo test -p workspace --locked`
     - 结束后 `hdiutil detach /Volumes/OFCS`。
  3. 对每个失败项判断：测试假设了大小写不敏感（改为运行时探测并跳过，打印原因），或实现有缺陷（修复）。
  4. 增加强杀测试：`crates/workspace/tests/files.rs` 的 `killed_writer_leaves_target_intact`：启动子进程写入一个大文件，在发布前 `kill -9`，断言目标要么是旧内容要么完整新内容，暂存名不出现在 `list` 结果里，`remove_stale_temporaries` 用 `Duration::ZERO` 可以清理。
  5. 在 PR 说明里记录：运行的文件系统、挂载选项、通过与跳过的测试数量、Windows 状态（见模块规格“待定问题”）。
- **注意事项与陷阱**
  - 不要把测试中的路径硬编码为 `/tmp`；使用 `tempfile`，它遵循 `TMPDIR`。
  - Windows 不在本任务范围：Windows 方案（ACL 与独占发布原语）由所有者问题决定；不要添加 `windows-latest` 任务，否则会因没有 Windows 实现而失败。
  - 断电持久性无法在 CI 模拟，只验证强杀。
- **日志与 i18n**　无日志；无 i18n（仅测试与 CI）。
- **master 来源**　无。
- **关闭的 issue**　`workspace-platform-coverage.md`（Linux、大小写敏感 APFS 与强杀部分；Windows 部分保持打开，由所有者问题决定后另立任务）。
- **测试**　上述 CI 任务与强杀测试。
- **完成条件**
  - GitHub Actions 的 `ubuntu-latest` 与 `macos-latest` 两个任务显示通过。
  - 在大小写敏感 APFS 卷上 `TMPDIR=/Volumes/OFCS cargo test -p workspace --locked` 退出 0。
  - `cargo fmt --check` 退出 0。

### WS-10

**标题**　用旧版代码生成设置与项目包夹具并重跑兼容测试

- **目的**　合成夹具来自对旧格式的推断；用旧版代码真实写出的字节核对未知字段、键序和 ZIP 边界条目。
- **前置**　WS-5、WS-7。
- **文件**　创建 `crates/workspace/tests/fixtures/legacy-settings-written.json`、`crates/workspace/tests/fixtures/legacy-project-written.zip`；修改 `crates/workspace/tests/settings.rs`、`tests/archive.rs`。生成脚本放在 `/private/tmp/claude-501/s/723532236768/scratchpad/` 之外的临时目录，不进入仓库。
- **接口**　无。
- **步骤**
  1. 取旧代码：`git worktree add ../Openflow-app-master-fixtures master`（在仓库同级，完成后 `git worktree remove ../Openflow-app-master-fixtures`）。
  2. 在 `master` 工作树的 `apps/server` 里安装依赖（`pnpm install --frozen-lockfile`），写一个一次性 Node 脚本：用 `conf@15.1.0`（与 `master:apps/server/package.json` 一致）创建 `settings.json`，写入虚构值，覆盖：未知顶层键、`stores["openflow.projectList"]` 的 `project`、`projectList`、`sceneList` 与额外字段、嵌套未知值、非 ASCII 键；用 `fflate@0.8.3` 的 `zipSync` 生成项目 ZIP，包含画布 JSON、`assets/` 子目录、空目录条目、非 ASCII 文件名、一个大于 20 MiB 的非画布文件。所有路径与内容使用 `/example/` 之类的虚构值。
  3. 把生成的两个文件复制到仓库夹具目录。
  4. 在 `tests/settings.rs` 增加 `written_settings_round_trip_preserves_unknown_fields_and_key_order`：读入夹具，`set` 一个无关键后回读，断言除目标键外字节等价（按解析后的有序结构比较）。
  5. 在 `tests/archive.rs` 增加 `written_project_archive_unpacks_byte_for_byte`：解包后逐文件比较内容哈希与脚本记录的清单。
  6. PR 说明写明生成命令、脱敏方式与未覆盖的旧字段。
- **注意事项与陷阱**
  - 夹具不得含真实路径、凭据、用户内容；脚本里所有值手写。
  - `conf` 的序列化缩进是 `\t`；测试不比对缩进，只比对解析后的有序结构。
  - 夹具文件名与旧合成夹具不同，保留旧夹具。
  - 完成后确认 `git worktree list` 不再包含临时 worktree。
- **日志与 i18n**　无日志；无 i18n。
- **master 来源**　`master:apps/server/src/utils/conf/index.ts`、`master:apps/server/package.json`（`conf ^15.1.0`、`fflate ^0.8.3`）、`master:apps/server/src/routes/workspaces/clone.ts`、`master:apps/server/src/routes/workspaces/files/export.ts`（旧版 ZIP 的写出形状）。
- **关闭的 issue**　`workspace-legacy-fixtures.md`。
- **测试**　上述两个测试。
- **完成条件**
  - `cargo test -p workspace --locked --test settings --test archive` 通过，输出包含两个新测试名。
  - `git worktree list` 不含临时 worktree。
  - `cargo fmt --check` 退出 0。

### WS-11

**标题**　测量 10 万条目录、1 GB 区间读取与分页检索的耗时和内存

- **目的**　迁移计划要求先测基线再定目标；当前没有 workspace 的任何性能数据。
- **前置**　WS-4。
- **文件**　创建 `crates/workspace/tests/performance.rs`。
- **接口**　无公共接口；测试用 `#[ignore]` 标记。
- **步骤**
  1. 在测试里用 `tempfile` 在 `TMPDIR` 生成：一个含 100 000 个小文件的目录（`std::fs::File::create`，写 1 字节）；一个 1 GiB 稀疏文件（`File::set_len`）。
  2. 对下列操作各运行 5 次取中位数，打印 `name=<操作> median_ms=<毫秒> peak_rss_kb=<峰值>`：`list`（整目录）、精确名称 `read`、别名拼写 `read`（大小写不敏感卷）、`read_range` 读 4 KiB（文件中部）、`list_page` 逐页翻完 100 000 条（`limit=50`）、带检索词的 `list_page`、`remove_stale_temporaries`（目录中放 1 000 个过期暂存文件）。
  3. 峰值内存用 `getrusage(RUSAGE_SELF).ru_maxrss`（通过 `rustix::process::getrusage`，`rustix` 已是依赖；macOS 单位字节，Linux 千字节，输出里注明）。
  4. 基线对照：在 `master` 工作树用 Node 对同一目录运行 `fs.readdir` 与 `queryAssets` 等价逻辑，记录耗时，写入 PR 说明。
  5. 结果超过迁移计划门槛（[迁移计划 §1.2](../MIGRATION_PLAN.md#12-指标先测基线再定目标)）时，评估按父目录身份缓存真实名称，记录结论，不在本任务内实现。
- **注意事项与陷阱**
  - 必须 `--release`，调试构建的数据无意义。
  - 测试不在默认 `cargo test` 中运行，避免拖慢 CI；用 `-- --ignored` 触发。
  - 不要读取整个 1 GiB 文件进内存；只读区间。
  - 每次测量前后清理，避免文件系统缓存状态混入；记录“热缓存”的前提。
- **日志与 i18n**　无日志；无 i18n。
- **master 来源**　`master:apps/server/src/utils/assets/index.ts`（`queryAssets`）作为对照基线。
- **关闭的 issue**　`workspace-performance.md`。
- **测试**　`crates/workspace/tests/performance.rs`：`measure_directory_listing`、`measure_range_read_in_large_file`、`measure_alias_lookup`、`measure_paged_search`、`measure_stale_cleanup`。
- **完成条件**
  - `cargo test -p workspace --release --test performance -- --ignored --nocapture` 在 macOS 退出 0 并输出五行 `median_ms`。
  - 数字写入 PR 说明。
  - `cargo fmt --check`、`cargo clippy -p workspace --all-targets --locked -- --deny warnings` 退出 0。

## canvas

### CV-1

**标题**　撤销与重做改为原子预检并公开内容修订号

- **目的**　记录与文档不一致时（例如外部重载后残留的历史），撤销可能部分应用后失败，破坏画布；`app` 也需要读取内容修订号。
- **前置**　无。读 [canvas 模块规格“命令与撤销”](../modules/canvas.md#命令与撤销)。
- **文件**
  - 修改 `crates/canvas/src/session.rs`：`undo`、`redo`、`content_revision`、预检。
  - 修改 `crates/canvas/src/error.rs`：增加 `HistoryConflict`（码 `canvas.history_conflict`）与 `SourceChanged`（码 `canvas.source_changed`）。`SourceChanged` 由 CV-5 使用，本任务只声明。
  - 修改 `crates/canvas/src/contracts.rs`：再导出（如需）。
  - 修改 `crates/canvas/tests/session.rs`；单元测试写在 `session.rs` 底部的测试模块。
  - 修改 `crates/app/src/save.rs`：第 20 至 21 行 `undo`，以及同函数组里的 `redo`，适配新签名。这是跨 crate 的最小改动，因为签名变更使 `app` 无法编译。
- **接口**
  - `pub fn undo(&mut self) -> Result<Option<CanvasChange>, CanvasError>`，`pub fn redo(&mut self) -> Result<Option<CanvasChange>, CanvasError>`：栈空 `Ok(None)`；预检失败 `Err(HistoryConflict)`，文档、两个栈和修订号保持不变。
  - `pub fn content_revision(&self) -> u64`（由 `pub(crate)` 改为公开）。
- **步骤**
  1. 读 `session.rs` 的 `Edit`、`EditOperation`、`apply`：撤销是对栈顶记录的反向应用，重做是前向应用。
  2. 新增私有函数 `preflight(document: &CanvasDocument, edit: &Edit, direction) -> Result<(), CanvasError>`：对记录里每个操作检查（节点或连线存在、列表位置有效、字段路径可写）；任何一项不满足返回 `HistoryConflict`；不修改文档。
  3. 把 `undo`、`redo` 改为先 `preflight`，通过才弹出记录并应用；应用在预检通过后不再返回错误（现有 `apply` 若可能失败，把失败检查全部前移到 `preflight`）。
  4. 把 `content_revision` 设为公开。
  5. 更新 `crates/app/src/save.rs`：把 `Ok(session.undo())` 改为 `session.undo().map_err(...)` 并映射到 `AppError`（沿用该文件现有的 `CanvasError` 到 `AppError` 转换；若不存在，使用 `?` 和 `From`）。
  6. 写测试。
- **注意事项与陷阱**
  - 预检必须与应用使用同一套判断，否则预检通过而应用失败；做法是让应用过程复用预检的定位结果，或者在应用前先克隆文档应用一次验证（大文档不宜）；优先复用定位逻辑。
  - 预检失败时不得改变 `content_revision`、`edit_revision` 或保存标记。
  - 栈顶记录保留，用户可以继续其他编辑；不要因为冲突清空历史（这样会丢失可撤销的其他记录）。
  - `app` 对 `HistoryConflict` 的界面处理由 `app`/`ui` 施工单承接。
- **日志与 i18n**　`HistoryConflict` 由调用方处理，`canvas` 不记录；无日志。i18n：键 `error.canvas.history_conflict` 与 `error.canvas.source_changed`（默认 `en` 与 `zh-CN` 文本由 `ui` 施工单填写；旧版无对应键）。
- **master 来源**　`master:apps/web/src/pages/workspace/panels/canvas/useCanvasHistory.ts` 的 `restore`（旧版快照式历史，无冲突概念）。保留：撤销栈 100 步、视口不入历史。改变：撤销与重做为带预检的记录式，原因是原生版用字段级记录而非整图快照。
- **关闭的 issue**　`canvas-undo-atomicity.md`。
- **测试**　`crates/canvas/src/session.rs` 单元测试：`undo_with_inconsistent_record_returns_history_conflict_and_changes_nothing`、`redo_with_inconsistent_record_returns_history_conflict_and_changes_nothing`、`conflict_keeps_both_stacks`；`crates/canvas/tests/session.rs`：`empty_stacks_return_ok_none`、`content_revision_is_public_and_ignores_viewport`。这些测试写在 `session.rs` 底部的 `#[cfg(test)]` 模块里（可访问私有栈）：构造不一致记录的方法是向撤销栈直接压入一条移除不存在节点的 `Edit`，或把栈顶记录对应的节点从 `session.document` 里删掉后再撤销。`crates/canvas/tests/session.rs` 只保留 `empty_stacks_return_ok_none` 与 `content_revision_is_public_and_ignores_viewport` 两个公共接口测试。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p canvas --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p canvas --locked` 与 `cargo test -p app --locked` 通过。
  - 依赖图检查输出 `logging,types`。

### CV-2

**标题**　启用 float_roundtrip 并按规格表固定数字写出

- **目的**　旧画布数字在编辑后必须与 JavaScript 读到的值一致；默认 `serde_json` 小数解析可能差一位，溢出字面量必须被拒绝。
- **前置**　无。读 [canvas 模块规格“数字表示”](../modules/canvas.md#数字表示)。
- **文件**　修改 `crates/canvas/Cargo.toml`、根 `Cargo.lock`；创建 `crates/canvas/tests/number_forms.rs`、`crates/canvas/tests/fixtures/number-forms.json`。
- **接口**　无公共接口变化。
- **步骤**
  1. 在 `crates/canvas/Cargo.toml` 把 `serde_json` 特性改为 `["preserve_order", "float_roundtrip"]`，不得启用 `arbitrary_precision`。
  2. 运行 `cargo build --workspace`（不带 `--locked`）更新锁文件，审查差异只含特性变化。
  3. 生成 JavaScript 参照值：在仓库外临时目录运行 `node -e` 对每个字面量输出 `JSON.stringify(JSON.parse(literal))`，记录结果。字面量：`9007199254740993`、`18446744073709551615`、`18446744073709551616`、`123456789012345678901234567890`、`0.1`、`1.7976931348623157e308`、`0.30000000000000004`、`1E2`、`2.5e-3`、`-0`、`-0.0`、`1e-400`。
  4. 把这些字面量作为一个画布的节点 `data` 字段值写入 `number-forms.json`。
  5. 写测试：解析 → 编辑一个无关字段（`rename` 节点）→ `to_bytes` → 把输出用 `serde_json` 重新解析，按规格表断言每个字段：不超出 `i64`/`u64` 的整数保持整数；超出的整数解析为 `f64` 且写出最短往返形式；小数往返相等；`-0` 写出 `-0.0`；`1e-400` 为 `0.0`。
  6. 单独测试 `1e400`：构造含 `1e400` 的画布字节，`CanvasDocument::parse` 返回 `CanvasError::Json`。
  7. 未编辑时 `to_bytes` 返回原字节。
- **注意事项与陷阱**
  - `serde_json` 特性在整个 cargo workspace 统一生效；`float_roundtrip` 只改变解析精度与速度，不改变序列化，但要运行 `cargo test --workspace --locked` 确认无回归。
  - 不要启用 `arbitrary_precision`：它会让 `serde_json::to_value` 把整数变成私有数字对象，破坏 `types::AppError` 的参数。
  - `-0` 写为 `-0.0` 而不是 `-0`：这是 `serde_json` 对 `F64(-0.0)` 的输出，JavaScript 读到的是同一个负零。
  - 断言值必须来自 Node 的参照输出，不要凭记忆写。
- **日志与 i18n**　无日志；无 i18n。
- **master 来源**　`master:apps/web/src/pages/workspace/canvasFile.ts`（旧版 `JSON.stringify` 写文件，非有限数写为 `null`）。保留：JavaScript 读到的值作为兼容基线。
- **关闭的 issue**　`canvas-legacy-number-precision.md`。
- **测试**　`crates/canvas/tests/number_forms.rs`：`integers_within_u64_stay_integers`、`integers_beyond_u64_round_like_javascript`、`decimals_round_trip_like_javascript`、`negative_zero_is_written_as_negative_zero`、`underflow_becomes_zero`、`overflow_literal_fails_to_open`、`unedited_document_returns_original_bytes_with_odd_numbers`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p canvas --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p canvas --locked --test number_forms` 报告 7 个测试通过。
  - `cargo test --workspace --locked` 通过。
  - 依赖图检查输出 `logging,types`。

### CV-3

**标题**　FinishGroupDrag 换父后重排节点列表并固定 MergeGroups 位置

- **目的**　旧版依赖扁平数组的“父先于子、深度优先”顺序；不重排会改变绘制层级和序列化顺序。
- **前置**　CV-1（同改 `session.rs`）。读 [canvas 模块规格“命令与撤销”](../modules/canvas.md#命令与撤销)。
- **文件**　修改 `crates/canvas/src/session.rs`、`crates/canvas/tests/session.rs`、`crates/canvas/tests/structure.rs`。
- **接口**　无公共签名变化；`FinishGroupDrag` 与 `MergeGroups` 的行为变化。
- **步骤**
  1. 读 `master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts` 与 `selectionNodes.ts` 的 `finishGroupDrag`、`getSelectionTree`、`mergeGroups`。
  2. 在 `session.rs` 的 `FinishGroupDrag` 规划中：若至少一个节点换了父级，计算重排后的顺序：顶层节点按原相对顺序，每个节点之后紧跟其后代（深度优先，同级保持原相对顺序）；把“从原顺序到新顺序”表达为同一条 `Edit` 的列表操作（沿用现有批次内“按文档顺序生成列表操作”的方式）。
  3. 没有换父时不生成重排操作。
  4. 在 `MergeGroups` 规划中，把合并后的组插入其第一个子节点之前；没有子节点时放在列表末尾。
  5. 撤销必须恢复原列表顺序。
  6. 写测试。
- **注意事项与陷阱**
  - 重排必须与换父、贴合同属一条历史记录，否则撤销会分两步。
  - 未涉及节点的相对顺序保持不变。
  - 列表操作的下标在应用时按当前列表校正（现有机制）；不要保存原始下标。
  - 不要把“深度优先”实现成按 ID 排序。
- **日志与 i18n**　无日志；无 i18n。
- **master 来源**　`master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`（`finishGroupDrag`）、`master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`（`getSelectionTree`、`groupNodes`、`mergeGroups`）。保留：重排结果与旧版一致。
- **关闭的 issue**　`canvas-group-order.md`。
- **测试**　`crates/canvas/tests/session.rs`：`finish_group_drag_reorders_parent_before_children`、`finish_group_drag_without_reparent_keeps_order`、`finish_group_drag_reorder_is_one_undo_step`、`finish_group_drag_cross_group_reorders`、`finish_group_drag_leave_group_reorders`；`crates/canvas/tests/structure.rs`：`merge_groups_inserts_before_first_child`、`merge_groups_without_children_appends`。每个测试的期望顺序由对 `master` 同一输入的手工推导得出，写在测试的断言里。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p canvas --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p canvas --locked --test session --test structure` 通过。
  - 依赖图检查输出 `logging,types`。

### CV-4

**标题**　剪贴板改用数据补丁与引用键

- **目的**　旧版节点复制钩子返回数据补丁，覆盖文本、TrumanMap、镜头分析；当前只有文本快照，跨项目引用检查写死文本键。
- **前置**　CV-1。读 [canvas 模块规格“剪贴板”](../modules/canvas.md#剪贴板)。
- **文件**　修改 `crates/canvas/src/clipboard.rs`、`crates/canvas/tests/clipboard.rs`，以及 `crates/app/src/` 中调用 `ClipboardPayload::copy` 与 `has_workspace_references` 的位置（先 `grep -rn "ClipboardPayload::copy\|has_workspace_references" crates/app/src`，当前没有调用点则不改）。
- **接口**
  - `ClipboardPayload::copy(..., data_patches: &HashMap<NodeId, serde_json::Map<String, serde_json::Value>>) -> Result<Self, CanvasError>`：替换原 `text_snapshots: &HashMap<NodeId, String>`；补丁是浅合并进该节点副本的 `data` 的对象，值为 `null` 的键从副本中删除；补丁的目标节点不在选区树内返回 `ClipboardInvalid`。
  - `has_workspace_references(&self, reference_keys: &[&str]) -> bool`：副本含相对媒体输出，或任一节点的 `data` 含所列键且值为非空字符串时返回真；被补丁删除的键不再计入。
- **步骤**
  1. 读 `clipboard.rs` 现有 `copy` 对 `text_snapshots` 的处理（写入 `textSnapshot` 并删除 `textPath`）。
  2. 替换为通用补丁合并：对每个有补丁的节点，逐键写入，`null` 删除。
  3. 校验补丁目标属于选区树（含后代），否则 `ClipboardInvalid`。
  4. 改 `has_workspace_references` 为参数化版本，其他逻辑（相对媒体输出判定沿用 `isNodeOutput` 与非协议、非 `//` URL）不变。
  5. 更新调用点与测试。
- **注意事项与陷阱**
  - `null` 在补丁里表示“删除该键”，对应旧版钩子返回的 `undefined`；不要把 `null` 写入副本。
  - 键名由节点自己定义，`canvas` 不解释；不要在 `canvas` 里写死 `textSnapshot`、`trumanMapSnapshot`、`frameAnalysis`。
  - 浅合并只覆盖顶层键，不递归。
  - 此签名变更是破坏性的，调用点必须在同一变更中改完。
- **日志与 i18n**　无日志；无 i18n（`ClipboardInvalid` 已存在）。
- **master 来源**　`master:apps/web/src/pages/workspace/panels/canvas/nodeClipboard.ts`、`master:packages/nodeScaffold/src/nodeEvent.ts`、`master:packages/nodes/textNode/src/index.vue`、`master:packages/nodes/trumanMap/src/index.vue`、`master:packages/nodes/frameAnalysisNode/src/index.vue`。保留：三类节点的补丁形状与删除语义。丢弃：Vue 事件系统。
- **关闭的 issue**　`canvas-clipboard-data-patches.md`；与 `canvas-app-ui-integration.md` 的复制钩子部分。
- **测试**　`crates/canvas/tests/clipboard.rs`：`text_patch_sets_snapshot_and_removes_path`、`truman_map_patch_sets_snapshot_and_removes_path`、`frame_analysis_patch_sets_value`、`null_patch_value_removes_key`、`patch_for_node_outside_selection_is_rejected`、`reference_keys_block_cross_project_paste`、`removed_reference_key_is_not_counted`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p canvas --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p canvas --locked --test clipboard` 通过，`cargo test -p app --locked` 通过。
  - 依赖图检查输出 `logging,types`。

### CV-5

**标题**　增加 DuplicateNodes、PatchNodeData 与 SetNodeStyle 命令

- **目的**　创建副本、局部更新节点数据和组颜色必须是一步可撤销的命令，拖动复制要能与 `FinishGroupDrag` 同批提交。
- **前置**　CV-1（`SourceChanged`、`content_revision`）、CV-3（同改 `session.rs`，且 `FinishGroupDrag` 的重排已就位）。
- **文件**　修改 `crates/canvas/src/session.rs`、`crates/canvas/src/contracts.rs`、`crates/canvas/tests/session.rs`。
- **接口**　规则见 [模块规格“命令与撤销”](../modules/canvas.md#命令与撤销)；签名以模块规格“契约”代码块为准：
  - `CanvasCommand::DuplicateNodes { ids, copy_ids, data_patches, measured, copy_incoming_edges, label_suffix, fallback_label, expected_content_revision }`
  - `CanvasCommand::PatchNodeData { id, set, remove }`
  - `CanvasCommand::SetNodeStyle { styles: Vec<(NodeId, NodeStyle)> }`
  - `NodeStyle`（`#[non_exhaustive]`，`new`、`with_group_color`、`with_group_opacity`）
- **步骤**
  1. 读 `master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts` 的 `duplicateNodes`、`startDragCopy`，以及 `selectionNodes.ts` 的 `changeGroupColor`、`getSelectionTree`。
  2. 增加 `NodeStyle`：`with_group_color` 只接受 `#` 加六位十六进制，`with_group_opacity` 只接受 0 到 100，否则 `InvalidCommand`；至少设置一项。
  3. 实现 `PatchNodeData`：`set` 的键写入或替换，`remove` 的键删除，同一键同时出现在两者返回 `InvalidCommand`；节点的 `data` 缺失时创建对象，非对象时 `InvalidCommand`；涉及 `label` 的变化进入结构历史，与 `UpdateNodeData` 一致，其余键不进入。
  4. 实现 `SetNodeStyle`：只对 `canvasGroup` 节点修改 `style["--groupColor"]` 与 `style["--groupOpacity"]`（`25%` 形式），其余样式键保留；非组节点 `InvalidCommand`；可撤销。
  5. 实现 `DuplicateNodes`：先比较 `expected_content_revision` 与当前内容修订号，不同返回 `SourceChanged`，不产生变更；校验 `copy_ids` 与选区树节点一一对应、新 ID 合法且不与现有 ID 或彼此重复（`InvalidCommand`），`measured` 覆盖选区树全部节点（`MissingDimensions`），`data_patches` 的键属于选区树（`InvalidCommand`）；每个副本的 `data` 先浅合并补丁（`null` 删除），再清除 `mediaTask`、重映射 `referenceOrder` 与 `promptModel` 的引用，运行态字段按剪贴板规则清除；选区根的位置在父坐标系内向右平移“选区树包围盒宽度 + 64”，后代保持相对位置；副本沿用原节点的父级；`data.label` 为原名称（缺失或为空取 `fallback_label`）加 `label_suffix`；`copy_incoming_edges` 为真时复制目标在选区树内的连线（来源在树内的改指副本，来源在树外但存在的保持原来源，新连线 ID 生成），为假时不复制任何连线。
  6. 确认 `Batch` 内 `DuplicateNodes` 后的 `FinishGroupDrag` 可以引用 `copy_ids` 里的新 ID，整批为一步历史。
  7. 写测试。
- **注意事项与陷阱**
  - 副本 ID 由调用方给出，不是内部生成，这样同批的后续命令才能引用它们。
  - 包围盒宽度来自 `measured` 与节点位置，不是节点的原始宽度字段。
  - `copy_incoming_edges` 为假时，选区内部的连线也不复制（与旧版一致）。
  - 偏移是父坐标系内的，不要换算为画布绝对坐标。
  - 新增命令变体和类型是增量变更（`CanvasCommand` 为 `#[non_exhaustive]`）；对 `app`/`node-graph`/`ui` 的影响见模块规格“对其他模块的要求”，本任务不修改它们的文档。
- **日志与 i18n**　无日志；i18n：`SourceChanged` 键已由 CV-1 登记。
- **master 来源**　`master:apps/web/src/pages/workspace/panels/canvas/useCanvasTools.ts`（`duplicateNodes`、`startDragCopy`）、`master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`（`changeGroupColor`）。保留：偏移公式（包围盒宽度加 64）、副本沿用父级、标签后缀、入边规则。
- **关闭的 issue**　`canvas-missing-commands.md`。
- **测试**　`crates/canvas/tests/session.rs`：`duplicate_offsets_roots_by_bounds_plus_sixty_four`、`duplicate_uses_caller_supplied_ids`、`duplicate_appends_label_suffix_with_fallback`、`duplicate_copies_internal_and_external_incoming_edges_when_requested`、`duplicate_copies_no_edges_when_not_requested`、`duplicate_merges_patches_and_removes_null_keys`、`duplicate_with_stale_content_revision_returns_source_changed`、`duplicate_rejects_duplicate_ids`、`duplicate_then_finish_group_drag_is_one_undo_step`、`patch_node_data_changes_only_listed_keys`、`patch_node_data_rejects_overlapping_keys`、`set_node_style_changes_only_group_style_keys`、`set_node_style_rejects_non_group`、`set_node_style_is_undoable`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p canvas --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p canvas --locked --test session` 通过。
  - 依赖图检查输出 `logging,types`。

### CV-6

**标题**　以共享所有权实现文档快照并提供 shared_document

- **目的**　`app` 为刷新视图和保存深拷贝整份文档，成本随节点数线性增长且发生在状态锁内。
- **前置**　CV-5（避免与新命令的 `session.rs` 改动冲突）、CV-4（同样修改 `clipboard.rs`）。读 [模块规格“共享快照”](../modules/canvas.md#共享快照)。
- **文件**　修改 `crates/canvas/src/document.rs`、`session.rs`、`query.rs`、`structure.rs`、`clipboard.rs`、`tests/document.rs`、`tests/session.rs`。
- **接口**
  - `CanvasSession::shared_document(&self) -> std::sync::Arc<CanvasDocument>`：O(1)，返回当前文档的共享快照；已发出的快照永不改变。
  - `CanvasDocument` 的节点与连线字段为共享所有权（`Arc`），克隆只复制指针和索引；原始字节为 `Arc<[u8]>`。
  - 会话内部持有 `Arc<CanvasDocument>`，改动经 `Arc::make_mut`。
- **步骤**
  1. 读 `document.rs` 里 `original_bytes: Option<Vec<u8>>` 与节点、连线容器；列出所有读取与修改它们的位置。
  2. 把 `original_bytes` 改为 `Option<Arc<[u8]>>`；节点与连线的存储改为 `Arc<Node>`、`Arc<Connection>`（或等价的共享容器），修改处使用 `Arc::make_mut` 复制被改动的节点。
  3. 会话持有 `Arc<CanvasDocument>`；所有可变入口通过 `Arc::make_mut`。当有快照存活时，首次编辑复制文档外壳（指针级），只复制被改动的节点或连线。
  4. 增加 `shared_document`；保留 `document()`（返回引用），避免破坏调用方。
  5. 保证 `to_bytes` 对未编辑文档仍返回原字节（`Arc<[u8]>` 的内容）。
  6. 更新测试，增加快照语义测试。
- **注意事项与陷阱**
  - 不要对每个节点的内部 JSON 值再包一层 `Arc`；共享粒度是节点与连线。
  - `Arc::make_mut` 在引用计数大于 1 时才复制，快照存活期间编辑不应复制未被改动的节点。
  - 序列化顺序与 `preserve_order` 行为不得改变。
  - `app` 改用 `shared_document` 属于 `app` 施工单；本任务不修改 `app`。
  - 指针相等断言用 `Arc::ptr_eq`。
- **日志与 i18n**　无日志；无 i18n。
- **master 来源**　无（性能设计，旧版为浏览器内存对象）。
- **关闭的 issue**　`canvas-snapshot-sharing.md`。
- **测试**　`crates/canvas/tests/document.rs`：`clone_shares_node_storage`、`unedited_bytes_are_shared_not_copied`；`crates/canvas/tests/session.rs`：`snapshot_is_unchanged_by_later_edits`、`snapshot_is_unchanged_by_undo`、`edit_with_live_snapshot_copies_only_touched_node`（用 `Arc::ptr_eq` 比较未改动节点）、`shared_document_is_constant_time_shape`（节点数 5 000 时调用不克隆节点：断言返回后节点 `Arc` 强引用计数增加 0）。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p canvas --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p canvas --locked` 通过（既有测试全部保持通过）。
  - 依赖图检查输出 `logging,types`。

### CV-7

**标题**　多行、多分量与高节点的排版几何验证

- **目的**　现有布局测试只覆盖单行小图；规格要求按层级、间距下限和无重叠验收。
- **前置**　CV-3（`session.rs` 的排版与组命令行为稳定后再验证）。
- **文件**　修改 `crates/canvas/tests/layout.rs`；创建 `crates/canvas/tests/fixtures/layout-multirow.json`；若测试暴露缺陷，修改 `crates/canvas/src/layout.rs`。
- **接口**　无。
- **步骤**
  1. 创建夹具：至少 3 个互不连通的分量，其中一个分量有 4 层、每层 2 至 3 个节点；节点高度从 80 到 600 不等；含一个组及其子节点。节点尺寸写入夹具。
  2. 在 `tests/layout.rs` 增加测试：运行全图排版，断言：所有节点两两矩形不重叠；同一 rank 内相邻节点的间距不小于 `nodeGap`；rank 之间的间距不小于 `rankGap`；每个分量的外框互不相交；同 rank 节点顶部对齐（`rankalign: top`）。
  3. 生成旧 Dagre 的参照：在仓库外临时目录 `npm init -y && npm install @dagrejs/dagre@3.1.1`，写 Node 脚本读取同一夹具，按 `master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts` 的参数（`rankdir: "LR"`、`rankalign: "top"`、`nodesep`、`ranksep`、`edgesep: 32`；`nodeGap`、`rankGap` 的数值读取该文件）运行布局，输出每个节点的 rank 与顺序。
  4. 在测试里断言 Rust 布局的 rank 分配与参照一致（只比较层级与同层相对顺序，不比较坐标）；差异写入 PR 说明。
  5. 在 macOS 本机运行；Linux 由 WS-9 建立的 CI 之外，canvas 需要同类 CI 时在 PR 说明里在 CV-9 的 PR 说明里请求追加 canvas CI 任务（本任务不修改 `.github/`，避免与 WS-9 冲突）。
- **注意事项与陷阱**
  - `rust-sugiyama` 只有统一的 `vertex_spacing`，无法分别表达旧版的 `nodesep`、`ranksep`、`edgesep`；测试断言“不小于”，不比较精确间距。
  - 不要比较逐点坐标；布局库不同，坐标本就允许变化。
  - Node 脚本和 `node_modules` 不进入仓库。
  - 若无法满足旧图约束，在同一变更中记录并评估 Dagre 移植，并更新模块规格“待定问题”（本任务不改模块文档）。
- **日志与 i18n**　无日志；无 i18n。
- **master 来源**　`master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts`、`master:apps/web/src/pages/workspace/panels/canvas/arrangeSelection.ts`、`master:apps/web/package.json`（`@dagrejs/dagre ^3.1.1`）。保留：几何规则。丢弃：精确坐标。
- **关闭的 issue**　`canvas-layout-verification.md`（macOS 部分；Windows 与 Linux 需对应 CI）。
- **测试**　`crates/canvas/tests/layout.rs`：`multirow_layout_has_no_overlaps`、`multirow_layout_respects_gap_floors`、`components_do_not_cross`、`tall_nodes_are_top_aligned_per_rank`、`rank_assignment_matches_dagre_reference`。
- **完成条件**
  - `cargo fmt --check`、`cargo clippy -p canvas --all-targets --locked -- --deny warnings` 退出 0。
  - `cargo test -p canvas --locked --test layout` 在 macOS 通过，输出含上列五个测试名。
  - PR 说明列出 Dagre 参照与 Rust 布局的 rank 差异。

### CV-8

**标题**　用旧版代码生成画布夹具并重跑兼容与查询测试

- **目的**　合成夹具不覆盖真实旧项目的字段形状；用旧版代码写出的画布核对往返、未知字段与查询字段。
- **前置**　CV-2。
- **文件**　创建 `crates/canvas/tests/fixtures/legacy-canvas-written.json`、`legacy-layout-reference.json`；修改 `crates/canvas/tests/document.rs`、`tests/query.rs`。
- **接口**　无。
- **步骤**
  1. 若项目负责人提供了脱敏旧画布，直接放入夹具目录并跳到第 4 步；否则：`git worktree add ../Openflow-app-master-canvas master`。
  2. 阅读 `master:apps/web/src/pages/workspace/canvasFile.ts` 与 `canvasFiles.ts` 的写出路径；写一个一次性 Node 脚本，用虚构内容构造包含分组、端口、`referenceOrder`、`promptModel`、`mediaTask`、旧式连线 ID、嵌套未知值的画布，经与旧版相同的序列化路径（`JSON.stringify`，缩进与旧版一致）写出。
  3. 用同一内容调用 `master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts` 的 `getCanvas`、`findCanvasNodes`、`getCanvasNodes`、`getCanvasEdges`，输出到 `legacy-layout-reference.json` 或旁路快照文件；完成后 `git worktree remove ../Openflow-app-master-canvas`。
  4. 在 `tests/document.rs` 用新夹具重跑 `legacy_canvas_round_trips`、`legacy_edge_identifiers_round_trip`、`unedited_document_returns_original_bytes`（对新夹具的版本）；在 `tests/query.rs` 对照旧版查询输出字段，记录逐项差异。
  5. PR 说明写明样本来源、脱敏方式和与旧版响应的差异。
- **注意事项与陷阱**
  - 夹具内容全部手写虚构，不含真实路径、凭据、用户内容。
  - 旧夹具保留，新夹具用新文件名。
  - 查询差异是预期内的（如分页游标形式），记录而不抹平，除非差异违反模块规格。
  - 完成后确认 `git worktree list` 不含临时 worktree。
- **日志与 i18n**　无日志；无 i18n。
- **master 来源**　`master:apps/web/src/pages/workspace/canvasFile.ts`、`canvasFiles.ts`、`master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts`。
- **关闭的 issue**　`canvas-legacy-fixtures.md`。
- **测试**　新夹具上的三个往返测试加 `query_fields_match_legacy_reference`。
- **完成条件**
  - `cargo test -p canvas --locked --test document --test query` 通过，输出含上述测试名。
  - `git worktree list` 不含临时 worktree。
  - `cargo fmt --check` 退出 0。

### CV-9

**标题**　测量 2k 与 5k 节点画布的解析、编辑与快照耗时

- **目的**　迁移计划要求有基线；共享快照后需要证明成本。
- **前置**　CV-6。
- **文件**　创建 `crates/canvas/tests/performance.rs`。
- **接口**　无；测试用 `#[ignore]` 标记。
- **步骤**
  1. 在测试里程序化生成 2 000 与 5 000 节点的画布 JSON（每节点含 2 KiB 左右的 `data`，每 5 个节点一条连线）。
  2. 对每个规模各运行 5 次取中位数，打印 `name=<操作> nodes=<n> median_ms=<毫秒>`：`parse`、`move_one_node`、`move_one_hundred_nodes`、`undo_then_redo`、`to_bytes`、`shared_document`、`edit_with_live_snapshot`。
  3. 峰值内存用 `rustix::process::getrusage` 的 `ru_maxrss`（若 `canvas` 清单没有 `rustix`，改用 `/usr/bin/time -l cargo test ...` 的外部测量并写入 PR 说明，不新增依赖）。
  4. 与旧版基线对照：在 `master` 工作树用 Node 对同样的 JSON 做 `JSON.parse` 与 `JSON.stringify`，记录耗时，写入 PR 说明。
  5. 超过迁移计划门槛时，在同一次修复中优化并重测。
- **注意事项与陷阱**
  - 必须 `--release`。
  - 不在默认 `cargo test` 运行，用 `-- --ignored`。
  - 记录设备型号、系统版本、Rust 版本。
  - `shared_document` 应当与节点数无关；若随规模增长，说明 CV-6 有深拷贝缺陷。
- **日志与 i18n**　无日志；无 i18n。
- **master 来源**　无逐项来源；基线用 `JSON.parse`/`JSON.stringify` 对照。
- **关闭的 issue**　`canvas-performance.md`。
- **测试**　`crates/canvas/tests/performance.rs`：`measure_parse_and_serialize`、`measure_moves_and_history`、`measure_shared_snapshot`。
- **完成条件**
  - `cargo test -p canvas --release --test performance -- --ignored --nocapture` 在 macOS 退出 0 并输出每个规模的七行 `median_ms`。
  - 数字写入 PR 说明。
  - `cargo fmt --check`、`cargo clippy -p canvas --all-targets --locked -- --deny warnings` 退出 0。

## providers

### PRV-1

**契约层：恢复、请求、文件缓存与只读重试的类型**

- **目的**：先固定所有后续任务共用的类型与端口，让 PRV-2 至 PRV-5 在不同文件里并行实现。缺少它们，恢复语义、下载、文本上传与适配器无法独立编译。
- **前置**：无。读 [providers 模块规格](../modules/providers.md) 的[恢复](../modules/providers.md#恢复)、[契约](../modules/providers.md#契约contracts)与[事件与错误](../modules/providers.md#事件与错误)。
- **文件**：
  - 修改 `crates/providers/src/contracts.rs`：类型与 trait。
  - 修改 `crates/providers/src/providers.rs`：新增 `mod readonly;`。
  - 创建 `crates/providers/src/readonly.rs`：只读重试辅助。
  - 修改 `crates/providers/src/media.rs`、`template.rs`、`builtin.rs`、`text.rs` 和 `crates/providers/tests/*.rs`：只改因签名变化而无法编译的调用点，不改行为。
- **接口**：
  - `ProviderTaskData.remote_id: Option<String>`。
  - `MediaProviderPlugin::legacy_task_data(&self, &Map<String, Value>) -> Option<ProviderTaskData>`，默认返回 `None`。
  - `ProviderRegistry::register_plugin(&mut self, config: MediaProviderConfig, plugin: Arc<dyn MediaProviderPlugin>)`；删除原不带配置的 `register_plugin`，原 `register_plugin_with_config` 改名为 `register_plugin`；`connection_revision` 取 `config.connection_revision`，不再等于 `adapter_identity`。
  - `VideoMode { Named(String), References(Vec<ReferenceMode>) }`、`ReferenceMode { media_type, count }`、`ReferenceSlot { Media { media_type, index }, FirstFrame, LastFrame, Text }`；`VideoRequest.mode: Option<VideoMode>`、`VideoRequest.reference_order: Vec<ReferenceSlot>`。
  - `MessageBlock::Video { input }`、`MessageBlock::Document { input }` 及构造器 `video`、`document`。
  - `ProviderError::RequestTooLarge` 增加 `budget: RequestBudget`（`Request`、`Images`、`Upload`、`Upstream`）、`image_index: Option<usize>`，`size` 改为 `Option<u64>`；稳定码不变。
  - `FileCache`、`FileCacheKey`、`CachedFile`、`TextClient::with_file_cache`、`TextRequestLimits`、`TextRequestLimits::node_generation()`、`TextRequest::validate_limits`（只声明与默认值，实现留给 PRV-3）。
  - `readonly::retry<T>(deadline: Duration, cancel: &CancellationToken, operation: impl FnMut() -> BoxFuture<Result<T, ProviderError>>) -> Result<T, ProviderError>`：最多重试两次，退避起点 500 毫秒翻倍，429 的 `retry_after_seconds` 与退避取较大者，超出剩余期限的等待不发生并返回最近一次错误。
  - 进度码常量 `providers.submitting`、`providers.downloading`、`providers.checkpoint_unsaved`。
- **步骤**：
  1. 在 `contracts.rs` 按上列修改类型，所有新增结构体与枚举加 `#[non_exhaustive]` 与构造器。
  2. 创建 `readonly.rs`，实现 `retry` 和 `DEFAULT_*` 期限常量（模型列表 30 秒、报价 8 秒、余额 20 秒）。
  3. 修复编译：`remote_id` 的读写处用 `Option`，`register_plugin` 的调用点补 `MediaProviderConfig`，`RequestTooLarge` 的构造点补新字段（`budget` 按现有语义填写）。
  4. 在 `contracts.rs` 的单元测试覆盖：新类型的 serde 往返（`remote_id` 缺失、`VideoMode` 两种形式）、`ProviderError::RequestTooLarge` 的稳定码与 `AppError` 参数。
  5. 在 `readonly.rs` 的单元测试用 `tokio::time::pause` 覆盖：一次成功、两次后成功、期限耗尽、取消、`Retry-After` 超出剩余期限。
- **注意事项与陷阱**：
  - 行为改动留给 PRV-2 至 PRV-5；本任务只让它们有类型可用。
  - 序列化字段名保持 camelCase 与旧检查点兼容，`remote_id` 缺失不能当作错误。
  - `register_plugin` 改名是破坏性变更，`crates/app` 若已调用需由 app 任务同步；本任务不修改 `crates/app`，只在 PR 描述列出受影响调用点。
- **测试**：上述单元测试；现有 `tests/media_recovery.rs`、`media_adapters.rs`、`text_protocols.rs`、`text_config.rs` 仅改签名后全部仍通过。
- **日志**：`readonly::retry` 每次重试记 `debug`（字段 `attempt`、`wait_ms`、`error.code`），不记 URL 与正文。
- **i18n**：新增 `RequestTooLarge` 的参数 `budget`、`limit`、`size`、`image_index` 与进度码 `providers.checkpoint_unsaved`、`providers.submitting`、`providers.downloading`，由 `ui` 增加对应键。
- **来源 master**：`apps/server/src/utils/media/schemas.ts`、`utils/ai/files.ts`、`utils/ai/models.ts`、`utils/media/billing.ts`、`packages/providers/types.d.ts`。
- **完成条件**：通用命令（providers）全部退出 0；`cargo test -p providers --locked --lib` 报告新增的 contracts 与 readonly 用例通过；在 `rg "register_plugin_with_config" crates/providers` 无输出。
- **关闭的 issue**：`providers-plugin-config-binding`（契约部分）、`providers-read-only-retries`（辅助部分）、`providers-recovery-semantics`（契约部分）、`providers-request-coverage`（契约部分）、`providers-files-upload`（契约部分）。

### PRV-2

**恢复状态机与下载规则**

- **目的**：让 `MediaClient` 的恢复、保存失败、下载与刷新与规格一致，避免重复付费和丢失已产出的结果。
- **前置**：PRV-1。
- **文件**：修改 `crates/providers/src/media.rs`；修改 `crates/providers/tests/media_recovery.rs`；创建 `crates/providers/tests/media_download.rs`。
- **接口**：
  - 无新增公开签名；行为按规格的[下载](../modules/providers.md#下载)与[恢复](../modules/providers.md#恢复)。
  - 内部：`download_asset(client, task_id, asset, timeouts, cancel)`、`refresh_assets`（经适配器恢复端口）、`detect_mime(bytes, hint)`、`MEDIA_EXTENSIONS` 白名单。
- **步骤**：
  1. `resume`：核对 `provider_id`；`adapter_identity`、`connection_revision` 不同时不再返回 `InvalidConfig`，改为记录 `debug` 并继续；空 `adapter_identity` 跳过比较；`Prepared` 且无远端 ID、无资产时返回 `ResultUnknown`，不是 `NotSubmitted`。
  2. 保存失败按规格表统一：`Prepared` 保存失败返回 `NotSubmitted`；`Accepted` 保存失败保留内存远端 ID、不调用 `cancel`、发出进度码 `providers.checkpoint_unsaved` 并继续轮询；同步结果与 `ResultsAvailable` 保存失败返回 `ResultUnknown`，不下载。
  3. 提交前发 `providers.submitting` 进度，下载前发 `providers.downloading` 进度。
  4. 资源列表同时含 URL 与字节时，只在全部为 URL 时写 `assets`，否则只写 `asset_count`。
  5. 下载：共享 `reqwest` 客户端改为自定义重定向策略（最多 5 次、目标必须 HTTPS 或回环 HTTP、无用户信息、拒绝私网/链路本地/回环目标除非初始地址本身是回环，跨主机后移除认证头）；整次下载受 `MediaTimeouts.download` 限制；累计超过 100 MiB 中止；魔数检测 MIME，类型须属于请求的媒体类型且在白名单内，否则 `BadResponse`。
  6. 401/403/404/410：有 `provider_data` 时经适配器恢复端口刷新一次并按原索引替换，刷新后数量变化即中止；没有远端 ID 返回 `ResultUnknown`；其他下载失败在重试用尽后返回 `ResultUnknown` 并保持 `ResultsAvailable`。
  7. 旧检查点：`provider_data` 缺失但存在旧 `providerData` 的 `extra` 时调用 `legacy_task_data`。
  8. 同步更新 `tests/media_recovery.rs` 中与旧行为相反的用例，补新用例。
- **注意事项与陷阱**：
  - 下载不得对供应商认证头做跨主机转发；自定义重定向策略要在每一跳重新检查，不能只检查最终地址。
  - 刷新只做一次，同一任务内第二次失败直接 `ResultUnknown`。
  - 所有 `wiremock` 服务只监听回环；私网拒绝测试用单元测试直接调用判定函数，不去访问真实私网地址。
  - 不得把签名 URL 写入日志与错误文本。
- **测试**：
  - `media_recovery.rs`：`Prepared` 无远端 ID 的 `resume`；身份变化与空身份仍恢复且调用提交次数为 0；三种保存失败；混有字节的结果不写 `assets`；`files` 不被覆盖（用内存 sink 实现合并语义）；`legacy_task_data` 路径。
  - `media_download.rs`：重定向成功、跨主机不带认证、超过 5 次、重定向到私网被拒、下载期限超时、伪装 MIME、超过 100 MiB、白名单外 MIME、过期后刷新成功、刷新后数量变化、无远端 ID 返回 `ResultUnknown`、进度码顺序。
- **日志**：`task_id` span 内记录提交、轮询、下载、刷新、终态；`checkpoint_unsaved` 与 `ResultUnknown` 记 `warn`；不记录 URL、提示词与正文；错误只在处理它的这里记一次。
- **i18n**：沿用 `providers.*` 稳定码；新增进度码键见 PRV-1。
- **来源 master**：`apps/server/src/utils/media/generation.ts`（`downloadAsset`、`assetBytes`、`resumableAssets`）、`utils/media/priceReference.ts`（`detectMimeType`）、`utils/media/tasks.ts`。
- **完成条件**：通用命令（providers）退出 0；`cargo test -p providers --locked --test media_recovery --test media_download` 报告全部用例通过。
- **关闭的 issue**：`providers-recovery-semantics`、`providers-download-validation`、`providers-signed-url-refresh`、`providers-legacy-checkpoint`（解析与恢复部分）、`providers-plugin-config-binding`。

### PRV-3

**文本路径：文件上传、请求上限与只读重试**

- **目的**：补齐旧版 DeepSeek 文件上传、请求预算细节、工具 schema 处理与模型列表重试。
- **前置**：PRV-1。
- **文件**：修改 `crates/providers/src/text.rs`；修改 `crates/providers/tests/text_protocols.rs`；创建 `crates/providers/tests/text_files.rs`。
- **接口**：实现 PRV-1 声明的 `TextClient::with_file_cache`、`TextRequestLimits::node_generation()`、`TextRequest::validate_limits`；内部 `DeepSeekFiles`（来源识别、上传、替换引用）。
- **步骤**：
  1. 来源识别：`api_url` 为 `https://api.deepseek.com`，路径为空、`/v1`、`/anthropic`、`/anthropic/v1`，无用户信息、查询与片段，协议为三协议之一。
  2. 上传：图片（jpeg/png/gif/webp）单文件 ≤64 MiB、总量 ≤200 MiB、≤600 张；`POST https://api.deepseek.com/files`，表单字段 `purpose=user_data`、`expires_after[anchor]=created_at`、`expires_after[seconds]=604800`、文件名 `openflow-<内容 SHA-256 前 16 位>.<扩展名>`，请求头 `Connection: close`；响应须含非空 `id` 与 `expires_at`（秒），且晚于当前时间一小时以上，否则 `BadResponse`；Anthropic 协议加 `anthropic-beta: files-api-2025-04-14`（与已有值合并去重）。
  3. 引用：OpenAI Chat 用 `{type:"file", file_id}`，Responses 用 `{type:"input_image", file_id}`，Anthropic 用 `{type:"image", source:{type:"file", file_id}}`；上传后的文件不再占内联图片预算。
  4. 缓存：键为（provider_id, 内容 SHA-256），命中且过期时间晚于当前一小时以上才复用；失效响应（HTTP 400/404/422 且错误体指明文件过期、删除、不存在或不属于该账户）时移除缓存项、重传并重试一次，仍失败按供应商错误返回。视频输入返回说明文本（"当前 DeepSeek 接口不接收视频输入"之类，作为稳定的内部文本块，不是 UI 文案）。
  5. 请求预算：默认图片 20 MiB、请求体 32 MiB；超限返回 `RequestTooLarge`，带预算种类、上限、实际字节数与首个超限图片索引；上游 413 映射到 `RequestBudget::Upstream`。
  6. 工具 schema：发送前剥离 `$defs` 与 `definitions` 引用并内联为自包含 schema。
  7. 实现 `validate_limits` 与 `node_generation()`（消息 2000、每条块 1000、工具 32、工具参数 100 KB、系统提示 100 000 字符、整体 8 MB）。
  8. 序列化 `MessageBlock::Video` 与 `Document`：协议不支持时返回 `Unsupported`。
  9. `list_models` 经 `readonly::retry`，期限 30 秒。
- **注意事项与陷阱**：
  - 上传失败不能静默回退为内联，否则会触碰预算且掩盖错误。
  - 缓存键只含内容哈希与供应商 ID，不含密钥。
  - `agent` 的会话请求不套用 `node_generation()` 上限。
  - 文件内容与文件名中的哈希不得写入日志。
- **测试**：`text_files.rs` 用 `wiremock` 覆盖三协议的上传与引用、缓存命中、过期、失效 ID 重试一次、超限、`FileCache` 内存假实现；`text_protocols.rs` 补 `$defs` 剥离、413 映射、预算字段、`list_models` 重试（一次成功、两次后成功、期限耗尽）、视频块 `Unsupported`。
- **日志**：`debug` 记录来源识别结果、上传字节数、缓存命中；失效重试记 `debug`；不记请求正文。
- **i18n**：`providers.request_too_large` 参数键见 PRV-1；无其他用户可见文本。
- **来源 master**：`apps/server/src/utils/ai/files.ts`、`requestFiles.ts`、`utils/ai/index.ts`（`portableTools`）、`routes/ai/generate.ts`、`utils/ai/models.ts`。
- **完成条件**：通用命令（providers）退出 0；`cargo test -p providers --locked --test text_protocols --test text_files` 全部通过。
- **关闭的 issue**：`providers-files-upload`、`providers-request-coverage`（文本部分）、`providers-read-only-retries`（模型列表）。

### PRV-4

**声明式模板：边界执行与只读重试**

- **目的**：让版本 1 的能力边界被测试证明，并让报价与余额遵守只读期限与重试。
- **前置**：PRV-1。
- **文件**：修改 `crates/providers/src/template.rs`；创建 `crates/providers/tests/template_adapter.rs`。
- **接口**：无新公开签名；模板解析对边界外字段返回 `InvalidConfig`。
- **步骤**：
  1. 报价与余额请求经 `readonly::retry`（报价 8 秒、余额 20 秒）。
  2. 解析时拒绝边界外内容：multipart 或非 JSON 提交体、表达式与拼接、POST 轮询、远程 `models` 映射、令牌刷新字段、未知的认证类型；错误消息只含字段名。
  3. 提交、轮询与只读请求保持不跟随重定向；下载由 `MediaClient` 统一处理（PRV-2），模板只返回 URL。
  4. 保持 `adapter_identity` 为定义内容的 SHA-256，`connection_revision` 来自注册配置。
- **注意事项与陷阱**：
  - 不得放宽版本 1 的任何解析规则；新增能力必须走新版本，且需所有者决定（见模块规格待定问题）。
  - 拒绝用例要断言错误变体与字段名，而不是只断言"失败"。
- **测试**：`template_adapter.rs`：边界表每一行一个拒绝用例；报价一次成功、两次后成功、期限耗尽、取消；余额同上；`Retry-After` 超出剩余期限不重试。
- **日志**：模板未知字段记 `debug`；重试记 `debug`；不记 URL 查询与凭据。
- **i18n**：沿用 `providers.invalid_config`；无新增。
- **来源 master**：`packages/providers/types.d.ts`（`modelsUrl`、`processMedia` 为不迁移项）、`utils/media/billing.ts`。
- **完成条件**：通用命令（providers）退出 0；`cargo test -p providers --locked --test template_adapter --test media_adapters` 通过。
- **关闭的 issue**：`providers-template-v1-limits`、`providers-read-only-retries`（模板部分）。

### PRV-5

**内置火山适配器：本地化键、模式与引用顺序**

- **目的**：移除业务 crate 中的界面文案，并让内置适配器处理新的请求字段。
- **前置**：PRV-1。
- **文件**：修改 `crates/providers/src/builtin.rs`；创建 `crates/providers/tests/builtin_adapter.rs`。
- **接口**：描述符 `rules` 中的字符串全部是本地化键，字段名 `titleKey`、`messageKey`，键名以 `providers.rules.volcengine.` 开头。
- **步骤**：
  1. 把 `builtin.rs` 中中文规则标题、校验消息和说明改为键，descriptor 内不留 CJK 字符。
  2. 适配器按 `VideoMode` 数组与 `reference_order` 处理 Seedance 的多参考；描述符声明是否支持引用顺序，不支持时忽略该字段。
  3. 提交、任务、下载期限继续由 `MediaTimeouts` 声明（提交 300 秒、任务 45 分钟、下载 120 秒）。
  4. 模型清单保持可被设置覆盖；是否补充其他型号待所有者决定（见模块规格待定问题），本任务不新增型号。
- **注意事项与陷阱**：供应商名称等专有名词的 `label` 可保留原文；规则标题、校验消息和说明一律用键，不得残留 CJK 字符。
- **测试**：`builtin_adapter.rs`：遍历描述符的所有字符串断言不含 CJK；`VideoMode::References` 映射；`reference_order` 不支持时被忽略；模型覆盖设置生效。
- **日志**：无新增日志。
- **i18n**：向 `ui` 提供键、`en` 与 `zh-CN` 文本；旧文案对应的旧键从 `resources/i18n/` 查出并在新键旁列出。
- **来源 master**：旧 TS 火山供应商的规则表单（已不可复用，仅作文案来源）、`packages/providers/types.d.ts`（`rules`）。
- **完成条件**：通用命令（providers）退出 0；`cargo test -p providers --locked --test builtin_adapter --test media_adapters` 通过。
- **关闭的 issue**：`providers-builtin-ui-localization`；`providers-builtin-model-scope` 在所有者给出清单并补条目后关闭；`providers-request-coverage`（内置适配器部分）。

### PRV-6

**旧检查点夹具与恢复验证**

- **目的**：用脱敏的真实旧数据证明旧任务能恢复，并证明每个 ID 只有一个活动来源。
- **前置**：PRV-2。
- **文件**：创建 `crates/providers/tests/legacy_checkpoint.rs`；创建 `crates/providers/tests/fixtures/legacy/*.json`。
- **接口**：无。
- **步骤**：
  1. 夹具来源：维护者从旧版数据目录复制真实的 `MediaGenerationCheckpoint` JSON（含 `providerData`、`assets`、`assetCount`、`files`），去除密钥、签名 URL 查询参数、路径与提示词，保留字段顺序与未知字段；在 `crates/providers/tests/fixtures/legacy/README.md` 记录样本来源与脱敏规则，不记录个人信息。
  2. 覆盖：完整产物、部分产物、URL 过期、适配器身份缺失、无远端标识、只有 `providerData` 的 Colab 样式（`jobId + kind`）。
  3. 用假适配器实现 `legacy_task_data`，断言恢复不提交；同一 ID 注册第二个来源返回 `InvalidConfig`。
- **注意事项与陷阱**：夹具不得含真实签名 URL；README 之外不写样本路径。
- **测试**：`legacy_checkpoint.rs`：每个夹具一个用例，断言终态、提交次数为 0、已验证索引被跳过。
- **日志**：无。
- **i18n**：无。
- **来源 master**：`apps/server/src/utils/media/generation.ts`、`tasks.ts`。
- **完成条件**：通用命令（providers）退出 0；`cargo test -p providers --locked --test legacy_checkpoint` 报告全部通过；`app` 的集成测试用同一批夹具通过（由 app 任务验证）。
- **关闭的 issue**：`providers-legacy-checkpoint`（与 app 集成测试一起）、`providers-legacy-typescript-migration`（单活动来源部分；清单与界面由 app 任务）。

### PRV-7

**跨平台网络、取消与性能测量**

- **目的**：在三平台记录 TLS 根证书来源、环境代理、取消收尾与性能数字，为是否切换系统信任库提供证据。
- **前置**：PRV-2、PRV-3。
- **文件**：创建 `crates/providers/tests/platform_network.rs`。
- **接口**：无。
- **步骤**：
  1. 用 `wiremock` 与测试内的本地 TCP 代理（`tokio::net::TcpListener`；若该特性在 dev-dependencies 中不可见，在 `crates/providers/Cargo.toml` 的 `tokio` dev 依赖增加 `net` 特性，不新增依赖）覆盖：环境变量代理下的文本流、轮询与下载；长 SSE 的取消；100 MiB 下载的取消。
  2. 增加 `#[ignore]` 的 `measure_*` 测试，输出首事件延迟、下载峰值内存（读取进程 RSS）和取消到流结束的耗时，不做断言。
  3. 在 Windows、Linux、macOS 各运行一次，把结果与差异写入 `issues/providers-cross-platform-network.md` 与 `issues/providers-performance-metrics.md` 的正文（保留文件结构）。
- **注意事项与陷阱**：不访问外网；TLS 根证书行为（`rustls-tls` 只用内置 webpki 根）只记录，不在本任务改变。
- **测试**：同上。
- **日志**：无新增。
- **i18n**：无。
- **来源 master**：无（新增验证）。
- **完成条件**：三个平台上 `cargo test -p providers --locked --test platform_network` 通过；`cargo test -p providers --locked --test platform_network -- --ignored --nocapture measure` 在三个平台运行成功并记录输出。仓库内没有 CI 配置，平台结果记录在 PR 描述与上述 issue 文件。
- **关闭的 issue**：`providers-cross-platform-network`、`providers-performance-metrics`。

### PRV-8

**真实供应商协议录像回放**

- **目的**：用真实脱敏录像检验三协议解析，补齐只靠合成夹具的盲区。
- **前置**：PRV-3。
- **文件**：创建 `crates/providers/tests/real_replay.rs`；创建 `crates/providers/tests/fixtures/real/<协议>-<供应商>.sse`。
- **接口**：无。
- **步骤**：
  1. 夹具来源：持有真实密钥的维护者对每个实际使用的供应商、每种协议各录一次流式响应（含一次工具调用与一次思考），删除密钥、账户、请求 ID，回复与提示词正文替换为占位文本，保留事件顺序与字段结构，并在同目录 `README.md` 记录录制命令的形式（不含密钥）。
  2. `real_replay.rs` 用 `wiremock` 回放，断言 `TextEvent` 序列、用量与结束原因。
- **注意事项与陷阱**：录像不进入默认的联网测试；真实联调留在手动清单。
- **测试**：每个录像一个回放用例。
- **日志**：无。
- **i18n**：无。
- **来源 master**：无。
- **完成条件**：`cargo test -p providers --locked --test real_replay` 通过，且 `crates/providers/tests/fixtures/real/` 下每种协议至少一份真实录像。
- **关闭的 issue**：`providers-real-protocol-fixtures`。

### PRV-9

**Wasm 插件端口的脚本化验证**

- **目的**：在真实 Colab 组件存在前，用脚本化 fake 固定插件端口的行为基线。
- **前置**：PRV-1、PRV-2。
- **文件**：创建 `crates/providers/tests/plugin_port.rs`。
- **接口**：无。
- **步骤**：
  1. 实现脚本化 `MediaProviderPlugin`：构造时绑定配置与密钥，`remote_id` 形如 `jobId`，`provider_data.extra` 带 `kind`。
  2. 覆盖旧 `providers.test.mjs` 的场景：提交、轮询、恢复、接单后保存失败继续（不取消远端）、取消不取消远端、重试、`legacy_task_data`。
- **注意事项与陷阱**：真实 Colab 组件与 plugins 的 provider 世界不在本任务。
- **测试**：同上。
- **日志**：无。
- **i18n**：无。
- **来源 master**：旧 Colab 适配仓库的 `providers/colab.ts` 与 `providers.test.mjs`（外部仓库，见 issue 来龙去脉）。
- **完成条件**：通用命令（providers）退出 0；`cargo test -p providers --locked --test plugin_port` 通过；真实组件在 `app` 集成测试中通过同一组场景（由 plugins 与 app 任务承接）。
- **关闭的 issue**：`providers-colab-wasm-host`（providers 一侧的基线；组件与宿主由 plugins/app 承接，在两处完成前该 issue 不移出）。

## agent

### AG-1

**契约层：端口、作用域、团队模型与错误码**

- **目的**：固定 `ModelResolver`、`ToolProvider`、`RemoteTeamPort`、`close_session`、临时会话 API 等契约，让 AG-3 至 AG-9 各自独立实现。
- **前置**：无。读 [agent 模块规格](../modules/agent.md) 的[契约](../modules/agent.md#契约contracts)与[运行装配与工具作用域](../modules/agent.md#运行装配与工具作用域)。
- **文件**：修改 `crates/agent/src/contracts.rs`；修改 `crates/agent/src/agent.rs`（重导出）。
- **接口**：按规格契约节声明：`ModelResolver`、`ModelResolveRequest`、`ToolProvider`、`ToolRequest`、`ToolScope`、`RemoteTeamPort`、`RemoteTeamRequest`、`RemoteTeamReply`、`TeamSummary`、`TeamCatalog::{list, write_resource}`、扩展后的 `TeamDefinition`（入口、成员的委派/工具/技能/知识、团队私有工具、资源范围）、`SessionListing`、`SessionStore::list` 新返回类型、`AttachmentStore::snapshot_media`、`MentionMedia`、`ToolContext::{plan_active, progress}`、`ToolUpdate`、`ToolOutput::{details, usage}`、`SkillEntry::display_name`、`AgentRuntime::close_session`、临时会话 API（`create_temporary`、`run_temporary`、`control_temporary`、`submit_client_tool_result`）及其类型，新增错误码 `agent.unsupported_reasoning_effort`、`agent.mention_invalid`、`agent.nothing_to_compact`；`AgentDependencies` 用 `tool_provider`、`model_resolver`、`remote_teams` 取代静态 `tools`；`RunOutcome` 只保留一处定义。
- **步骤**：
  1. 在 `contracts.rs` 按接口列表添加类型与 trait，新增公开类型加 `#[non_exhaustive]` 与构造器，`AgentError` 新变体加稳定码与 `AppError` 映射。
  2. 新方法的实现先返回 `AgentError::InvalidCommand`（临时会话与 `close_session`）或空实现，使 crate 可编译；行为由后续任务填入。
  3. 修改现有测试与 `runtime.rs`、`automation.rs` 中因 `tools` 字段、`SessionStore::list` 返回类型变化而无法编译的调用点，只做机械改动；`tests/runtime.rs` 中构造依赖的辅助函数改为使用一个返回固定工具集的假 `ToolProvider`。
  4. 在 `contracts.rs` 单元测试覆盖：新错误码的稳定码字符串、`ToolScope` 与 `ToolRequest` 构造器、`TeamDefinition` 的 serde 往返（用 `storyboardTeam` 的 `team.json` 形状）。
- **注意事项与陷阱**：
  - 不改行为；`AgentDependencies` 变更是破坏性的，受影响的只有实例化它的代码（`crates/app` 与测试），PR 描述列出调用点。
  - `ToolOutput` 新字段必须有 `Default`，旧构造器 `text`/`failure` 保持可用。
  - 不要在契约里写任何界面文案。
- **测试**：上述单元测试；现有 `cargo test -p agent --locked` 全部通过。
- **日志**：契约声明无 IO，无日志。
- **i18n**：新增三个错误码键（`agent.unsupported_reasoning_effort`、`agent.mention_invalid`、`agent.nothing_to_compact`），由 `ui` 增加。
- **来源 master**：`apps/server/src/agent/runtime/types.ts`、`teams/index.ts`、`tools/subAgent.ts`、`utils/singleAgent/index.ts`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --lib contracts` 通过。
- **关闭的 issue**：契约部分——`agent-tool-scope-and-provider`、`agent-automation-model-config`、`agent-runtime-state-release`、`agent-session-list-full-loads`、`agent-team-definition`、`agent-temporary-session`、`agent-mentions-snapshot`、`agent-run-preparation`。

### AG-2

**拆分 runtime.rs（不改行为）**

- **目的**：`runtime.rs` 近 5000 行，后续任务无法并行。先按职责拆文件，使 AG-3 至 AG-9 的文件互不相交。
- **前置**：AG-1。
- **文件**：修改 `crates/agent/src/runtime.rs`、`crates/agent/src/agent.rs`；创建 `crates/agent/src/turn.rs`、`context.rs`、`builtin_tools.rs`、`session_list.rs`、`attachments.rs`、`mentions.rs`、`team.rs`、`temporary.rs`、`automation_tool.rs`。
- **接口**：无新增；所有移动的函数保持原签名，可见性改为 `pub(crate)`。
- **步骤**：
  1. 把 `model_turn`、`publish_retry`、`retry_wait`、`consume_turn`、流式文本更新函数与 `persist_assistant` 移到 `turn.rs`。
  2. 把 `build_request`、`build_context`、`image_blocks`、`apply_mentions`、`reasoning_replay`、`build_system_prompt` 及其辅助函数移到 `context.rs`。
  3. 把 `PlanTool`、`GoalGetTool`、`GoalUpdateTool`、`SubAgentTool`、`ReportTool`、`SessionQuestionSink` 及子 Agent 辅助函数移到 `builtin_tools.rs`。
  4. 把 `list_sessions` 的主体移到 `session_list.rs`，`AgentRuntime::list_sessions` 只调用它。
  5. 把 `persist_tool_result` 移到 `attachments.rs`。
  6. 创建 `mentions.rs`、`team.rs`、`temporary.rs`、`automation_tool.rs` 为只含模块文档句的空文件，并在 `agent.rs` 声明。
  7. 运行全部现有测试，确认全部通过且没有断言被修改。
- **注意事项与陷阱**：不得合并或重排逻辑；`use` 路径调整以编译通过为准；测试文件不改。
- **测试**：现有 `cargo test -p agent --locked` 全部通过，用例数量与拆分前一致（在 PR 描述中给出前后数字）。
- **日志**：不改任何日志语句。
- **i18n**：无。
- **来源 master**：无。
- **完成条件**：通用命令（agent）退出 0；`git diff --stat` 显示 `runtime.rs` 行数下降，移动的代码未改动（用 `git diff --color-moved` 复核）。
- **关闭的 issue**：无（为后续任务的前置）。

### AG-3

**自动化管理器重构与 manageAutomation 工具**

- **目的**：让多个自动化并行运行、运行期间可更新与取消、按解析出的模型运行，并让模型能管理自动化。
- **前置**：AG-1、AG-2。
- **文件**：修改 `crates/agent/src/automation.rs`、`schedule.rs`；修改 `crates/agent/src/automation_tool.rs`；修改 `crates/agent/tests/automation.rs`。
- **接口**：
  - `manageAutomation` 工具（`ToolDefinition` 名称同旧版），参数 `command` 为带 `action` 的联合：`list`、`create`、`edit`、`pause`、`resume`、`run`、`cancel`、`delete`。
  - 内部 `AutomationManager`：持有文档与租约、`active: HashMap<RunId, JoinHandle>`。
- **步骤**：
  1. 管理器始终持有文档与租约；认领是一次短读改写，冲突时重读；认领时把该任务 `runs` 截为最近 30 条。
  2. 每个 `RunId` 一个收尾任务，完成后把结果合并进重新加载的快照；调度循环认领后不等待运行完成。
  3. 认领前检查绑定会话是否忙，忙则约 3 秒后重试；存储读写错误按递增间隔退避（起点 1 秒，上限 30 秒）。
  4. `run_options` 经 `ModelResolver` 解析模型，删除固定的 `openai-completions`、`262144`、`32768`；无法解析时保留记录并以 `agent.automation_unavailable` 之类的类型化状态报告。
  5. 目录匹配统一走 `AutomationStore::workspace_for_directory`，删除其他路径比较。
  6. 运行期间 `update_automation` 的更新、暂停与取消按 `id` 与 `revision` 生效；取消向对应运行传播。
  7. `stop_automations` 向全部在途运行传播取消，在同一个总期限内等待，超时返回 `agent.shutdown_timeout`。
  8. 在 `automation_tool.rs` 实现 `manageAutomation`：`after` 秒数转为 `once`，`once` 取带偏移的 ISO 时间，`interval` 至少 300 秒，`destination` 为 `current` 或 `new`，变更需 `id` 与 `revision`，计划模式下（`ToolContext::plan_active`）拒绝变更，输出含时区、本地时间与任务列表。
- **注意事项与陷阱**：
  - 租约只在管理器内部，运行任务拿不到；运行收尾不得持有文档超过一次读改写。
  - 重启时遗留的 `running` 按规格修复，不得自动重放。
  - 该工具只在 `Main` 作用域注册（AG-7 接入），本任务只提供工具实现。
- **测试**：`tests/automation.rs`：两个任务同时到期且两个模型请求都在第一个结束前开始；运行期间更新与取消；忙会话 3 秒后重试；存储错误退避；认领后 `runs` ≤30；`stop_automations` 全部取消并在期限内返回；`manageAutomation` 各动作、修订冲突、`after`、`destination`、计划模式拒绝；`ModelResolver` 返回的协议与上限被使用。
- **日志**：认领、取消、结束在同一运行 span 记 `info`（字段 `run_id`、`task_id`、耗时、稳定码）；恢复发现的故障记 `warn`；不记提示词与回复。
- **i18n**：沿用 `agent.automation_*` 与 `agent.shutdown_timeout`；无新增。
- **来源 master**：`apps/server/src/agent/runtime/automations.ts`、`schedule.ts`、`tools/automation.ts`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test automation` 通过。
- **关闭的 issue**：`agent-automation-serial-dispatch`、`agent-automation-model-config`、`agent-automation-tool`。

### AG-4

**会话文件：损坏会话的只读投影与列表缓存**

- **目的**：一个坏文件不再使整个列表失败；列表不再逐个重复解析未变化的文件。
- **前置**：AG-1、AG-2。
- **文件**：修改 `crates/agent/src/session.rs`、`crates/agent/src/session_list.rs`；创建 `crates/agent/tests/session_files.rs`。
- **接口**：`SessionDocument::parse_confirmed_prefix(bytes: &[u8]) -> ConfirmedSession`（含确认条目、原始字节、错误位置）；`session_list::list(...)` 按（文件，修订）缓存 `SessionSummary`。
- **步骤**：
  1. 实现只读部分解析：逐行解析，收集结构、ID 与父节点都可确认的前缀条目，遇到首个无法确认的行停止。
  2. `session_list::list`：调用 `SessionStore::list` 取 `SessionListing`；修订未变化的文件用缓存摘要；变化或未缓存的才 `load` 并解析。解析失败或读失败的文件给出 `readonly: true` 的摘要，会话 ID 与名称取自能确认的 header 与前缀条目，header 不可确认时用文件名。
  3. 打开损坏会话返回只读文档（由 AG-7 接入 `open_session`）。
- **注意事项与陷阱**：不得因部分解析而允许重写；只读文档的所有写命令返回 `agent.session_invalid`，原文件字节不变。
- **测试**：`session_files.rs`：目录里含截断行、坏 JSON、重复 ID、未来版本、重复父节点文件与多个好文件，列表返回全部好文件并含只读条目；二次列表不再调用 `load`（用计数的假 `SessionStore`）；修订变化后只重读该文件；原字节不变。
- **日志**：`debug` 记录缓存命中数与重读数；损坏文件记 `warn`（字段 `file`、`error.code`），不记内容。
- **i18n**：沿用 `agent.session_invalid`。
- **来源 master**：`apps/server/src/agent/runtime/sessions.ts`（`listAgentSessions`、`getAgentSession`）。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test session_files` 通过。
- **关闭的 issue**：`agent-corrupted-session-projection`（与 AG-7 一起）、`agent-session-list-full-loads`。

### AG-5

**回合：重试上限、插话重建、失败片段持久化与解码计时**

- **目的**：重试等待有上限、插话进入下一次请求，失败片段按旧版持久化并抑制，生成速度统计可用。
- **前置**：AG-2。
- **文件**：修改 `crates/agent/src/turn.rs`；创建 `crates/agent/tests/retry.rs`。
- **接口**：内部：`retry_wait` 返回 `RetryWake { Elapsed, Steered, Cancelled }`；`model_turn` 在 `Steered` 时重建请求。
- **步骤**：
  1. `retry_wait`：供应商建议等待超过 60 秒时不等待，直接返回该次错误；否则按建议值或 2、4、8 秒退避。
  2. 只有队列中新增 `steering` 用户消息才唤醒退避；`followUp` 不唤醒。唤醒后调用上下文重建，用最新上下文生成新请求，不复用等待前的请求。
  3. `consume_turn` 遇到可恢复的流错误时保留已收集的 `Turn`，经 `persist_assistant` 写入 `stopReason: "error"` 的 assistant 消息与用量；下一次尝试的首个事件到来时追加 `openflowRetriedMessage { messageId }`。
  4. 记录首个内容增量的单调时间，流结束计算 `decode_ms`；`persist_assistant` 仅在输出 token >0 且 `decode_ms` >0 时追加 `openflowTiming`。
- **注意事项与陷阱**：
  - 取消时不写 `openflowRetriedMessage`；已提交记录保留。
  - 失败片段的用量要计入统计，但不显示在历史投影里。
- **测试**：`tests/retry.rs`：`Retry-After` 为 59、60、61 秒；`followUp` 不唤醒；`steering` 唤醒后请求包含插话；首事件失败、中途失败、退避中取消、重试成功后重开快照不显示被抑制片段；计时用例（首 token 延迟、长流、取消、空输出、只有工具调用）断言快照 `tokens_per_second` 非空。
- **日志**：重试记 `debug`（字段 `attempt`、`wait_ms`、`error.code`）；放弃重试记 `warn`；不记请求与回复内容。
- **i18n**：沿用 `agent.provider_error`；无新增。
- **来源 master**：`apps/server/src/agent/runtime/requests.ts`、`sessions.ts`（`getAgentStats`）、`index.ts`（`openflowTiming`）；Pi 0.85.1 `settings-manager.js` 的 `maxRetryDelayMs` 默认 60000。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test retry` 通过。
- **关闭的 issue**：`agent-retry-fragment-persistence`、`agent-retry-deadline`、`agent-token-rate-timing`。

### AG-6

**上下文：附件、图片预算、提及快照与技能命令**

- **目的**：恢复旧版发送阶段的附件与提及处理，并让图片引用可持久、可重开。
- **前置**：AG-1、AG-2、PRV-1（`MessageBlock` 的视频与文档块）。
- **文件**：修改 `crates/agent/src/context.rs`、`attachments.rs`、`mentions.rs`；创建 `crates/agent/tests/context.rs`。
- **接口**：`mentions::validate(prompt, mentions) -> Result<(), AgentError>`、`mentions::snapshot(store, workspace, mentions, saved) -> Result<SnapshotResult, AgentError>`；`Attachment` 增加 `content: Option<String>`（只对 `text/plain`）。
- **步骤**：
  1. 提及校验按规格逐条实现（UUID、来源、`dataType` 与值匹配、深度≤32、元素≤10 000、序列化≤100 000、最多 20 条、总长度≤500 000、正文标记与列表一一对应），失败返回 `agent.mention_invalid`。
  2. 提及快照：经 `AttachmentStore::snapshot_media` 复制媒体与素材提及，已按同一内容保存的不重复复制，失败时清理本次副本；结果写入 `openflowUserMessage`。
  3. 文本附件：`build_context` 把 `content` 放进附件 JSON；超限与非法 UTF-8 在发送阶段由 `app` 拒绝，`agent` 对超限 `content` 返回 `agent.attachment_invalid`。
  4. 视频附件与视频提及投影为 `MessageBlock::Video`；供应商不支持时发说明文本。
  5. `persist_tool_result` 经 `AttachmentStore::publish` 外置图片并追加 `openflowImageAttachment`。
  6. 图片预算：按图片块计，超预算时最旧的先卸载，先追加 `openflowImageOffload { images, thinking }` 再重建请求，最多重建 4 次，仍超出返回 `agent.context_overflow`；思考哈希与 assistant 消息内容哈希一致。
  7. `/skill:<名>` 展开为 `<skill name location>` 块并后接参数；技能不存在则原样发送；`SkillEntry::display_name` 用于界面。
  8. 资源优先级：`PromptResources` 非空字段覆盖 `HostEnvironment`，其次宿主环境，最后内置默认。
- **注意事项与陷阱**：非文本附件不得读入内存；`openflowImageOffload` 记录必须先于重建的请求落盘；提及快照失败必须清理已复制的文件。
- **测试**：`tests/context.rs`：提及每条规则、快照与清理、文本附件（BOM、超限、无效 UTF-8）、视频块与不支持说明、图片首次保存与缓存复用、预算卸载与 4 次上限、重开恢复、哈希不符与越界引用、`/skill:` 展开、资源优先级。
- **日志**：`debug` 记录卸载的图片数与重建次数；不记附件正文与路径之外的内容。
- **i18n**：`agent.mention_invalid`、`agent.attachment_invalid`、`agent.context_overflow` 沿用或新增键。
- **来源 master**：`apps/server/src/agent/runtime/mentions.ts`、`index.ts`、`requests.ts`、`imageAttachments.ts`、`resources.ts`、`skills/index.ts`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test context` 通过。
- **关闭的 issue**：`agent-text-attachment-inlining`、`agent-image-attachment-persistence`、`agent-mentions-snapshot`、`agent-run-preparation`（技能与资源部分）。

### AG-7

**运行装配、作用域、生命周期与运行准备**

- **目的**：按作用域注册工具、释放会话与运行状态、实现准备阶段的命名与思考档规则。
- **前置**：AG-1、AG-2。
- **文件**：修改 `crates/agent/src/runtime.rs`、`crates/agent/src/modes.rs`；创建 `crates/agent/tests/lifecycle.rs`。
- **接口**：实现 `AgentRuntime::close_session`；`run_tools` 通过 `ToolProvider` 取得宿主工具并按规格作用域表注册内置工具。
- **步骤**：
  1. `run_tools` 向 `ToolProvider` 发 `ToolRequest`；宿主工具与内置工具重名时返回 `agent.tool_duplicate`。
  2. 内置工具按作用域表注册；子会话上的压缩、目标启动与自动化命令返回 `agent.invalid_command`。
  3. 计划模式限制在调度入口统一执行，`ToolContext::plan_active` 返回当前分支状态，子运行继承。
  4. 用户运行不经 `RunAdmission`（只有 `InternalRun`），保持现有行为并在文档中已写明。
  5. `close_session`：停止接受新运行，等待在途运行收尾后释放会话状态；运行登记终态后以弱引用保留到 `Done` 被取走再释放；`stop` 对已释放运行返回 `agent.run_not_found`；`open_session` 对损坏文件返回只读句柄（接 AG-4）。
  6. 首条消息自动命名（由自动化发起、带附件、带提及或以 `/skill:` 开头时持久化 `session_info`，60 字符截断，名称来源顺序见规格）。
  7. 思考档：`Some(Off)` 而模型没有 `off` 档按 `None`；不在模型档位内返回 `agent.unsupported_reasoning_effort`；`None` 时有效档位 `Off` 且 `openflowReasoning` 写 `null`。
  8. 空分支的显式压缩返回 `agent.nothing_to_compact`。
- **注意事项与陷阱**：关闭会话必须先让运行收尾再释放，否则收尾写入会失败；弱引用释放不能让 `RunCompletion` 丢失终态。
- **测试**：`tests/lifecycle.rs`：`tool_scope`（四种作用域的内置工具集合、宿主工具重名、子会话命令拒绝、计划模式在子运行继承）；打开/关闭/重开、终态重取、关闭后发送、运行中关闭、大量运行清理；`naming`（四种触发与截断）；思考档归一与错误；空分支压缩。
- **日志**：会话打开与关闭记 `info`（字段 `session_id`、耗时）；释放数量记 `debug`；不记消息内容。
- **i18n**：`agent.unsupported_reasoning_effort`、`agent.nothing_to_compact` 等键见 AG-1。
- **来源 master**：`apps/server/src/agent/runtime/index.ts`、`sessions.ts`、`model.ts`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test lifecycle` 通过。
- **关闭的 issue**：`agent-tool-scope-and-provider`、`agent-runtime-state-release`、`agent-corrupted-session-projection`（与 AG-4）、`agent-run-preparation`。

### AG-8

**团队与子 Agent**

- **目的**：实现完整团队模型、`subAgent` 的 `tasks[]` 形态、成员工具、同伴消息与 `inputRequired`。
- **前置**：AG-1、AG-2。
- **文件**：修改 `crates/agent/src/builtin_tools.rs`、`crates/agent/src/team.rs`；创建 `crates/agent/tests/team.rs` 与 `crates/agent/tests/fixtures/storyboard-team/`（复制 `packages/teams/storyboardTeam` 的 `team.json` 与成员文件的脱敏副本）。
- **接口**：`subAgent` 参数 `tasks[]`（`name`≤80、`task`≤24 000、可选 `team`、`taskId`、`contextId`）；`delegate`、`teamResources`、`requestInput`、`listAgents`、`sendAgentMessage` 工具。
- **步骤**：
  1. `SubAgentTool` 改为 `tasks[]`，同批并发执行，经 `ToolContext::progress` 发出每项的最新进展，返回状态与累计用量（按运行 ID 归并一次）。
  2. 本地团队：经 `TeamCatalog::load` 解析入口成员，成员运行获得 `teamResources`（仅授权路径，写入经 `write_resource`）、有 `delegates` 时获得 `delegate`、允许补充输入时获得 `requestInput`；成员指令作为系统提示追加段。
  3. 远程团队：`team` 指向远程团队时经 `RemoteTeamPort`，`taskId`、`contextId` 只对远程团队有效；`InputRequired` 映射为 `inputRequired` 并保留 ID。
  4. `listAgents` 与 `sendAgentMessage`：复用 `modes.rs` 的父子身份校验，写入目标会话的 `agentMessage`，`startsTurn` 为真时发起一轮。
  5. 子会话有待回答提问时，父运行报告 `inputRequired` 并暂停同批后续操作。
- **注意事项与陷阱**：成员工具不得扩大宿主权限；伪造或损坏的父子关系拒绝授权；并行任务不得修改同一文件由模型约束，不是本任务强制。
- **测试**：`tests/team.rs`：`storyboard-team` 夹具的入口委派、授权范围外资料访问被拒、`tasks[]` 并发与进展、远程 `inputRequired` 续接、同伴消息往返、伪造父子关系拒绝、用量归并；`tests/runtime.rs` 的 `subagent_delegates_and_records_result` 不回归。
- **日志**：记录父子运行 ID、状态与耗时（`info`），拒绝授权记稳定码；不记任务正文。
- **i18n**：沿用 `agent.*`；无新增文本。
- **来源 master**：`apps/server/src/agent/teams/index.ts`、`teams/remote.ts`、`tools/subAgent.ts`、`tools/agentTeam.ts`、`runtime/agentTeam.ts`、`runtime/subAgent.ts`、`runtime/delegation.ts`、`packages/teams/storyboardTeam/team.json`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test team --test runtime` 通过。
- **关闭的 issue**：`agent-team-peer-messaging`、`agent-team-definition`。

### AG-9

**临时会话**

- **目的**：提供供 `trumanmap` 的 `AssistantPort` 经 `app` 使用的内存临时会话。
- **前置**：AG-1、AG-2。
- **文件**：修改 `crates/agent/src/temporary.rs`；创建 `crates/agent/tests/temporary.rs`。
- **接口**：`create_temporary`、`run_temporary`、`control_temporary`、`submit_client_tool_result`（见规格[临时会话](../modules/agent.md#临时会话)）。
- **步骤**：
  1. 会话表（仅内存）；一次只允许一个运行，重复返回 `agent.run_active`。
  2. 工具引用经 `ToolProvider`（`Temporary` 作用域）解析，名称重复整体拒绝；客户端工具只有定义，执行时发 `ClientTool` 事件并等待 `submit_client_tool_result`。
  3. 状态机 `Idle`、`Running`、`Pausing`、`Paused`；暂停在下一次工具调用或模型请求前生效，等在途动作结束才进入 `Paused`。
  4. `Stop` 取消当前运行并等待收尾；`Close` 取消运行、结束挂起的客户端调用并释放会话；控制请求运行 ID 不一致返回 `agent.invalid_command`。
  5. 运行选项：图片≤16 张、单张≤10 MiB、总量≤64 MiB，`include_tool_results`，`compaction` 默认关闭；模型错误、长度截断与取消以稳定码收尾。
- **注意事项与陷阱**：不写会话文件与 `openflow*` 记录；私有工作目录由 `app` 创建与删除。
- **测试**：`tests/temporary.rs`：客户端工具往返、增量结果、暂停与恢复、停止、关闭时挂起调用被结束、运行 ID 不一致、重复运行、名称重复、图片上限。
- **日志**：会话创建与关闭记 `info`，不记提示词与工具参数。
- **i18n**：沿用 `agent.*`。
- **来源 master**：`apps/server/src/utils/singleAgent/index.ts`、`routes/singleAgent/*`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test temporary` 通过。
- **关闭的 issue**：`agent-temporary-session`。

### AG-10

**旧会话与自动化夹具的真实样本**

- **目的**：用真实旧数据证明格式兼容与压缩切点。
- **前置**：AG-4。
- **文件**：创建 `crates/agent/tests/legacy.rs`；替换 `crates/agent/tests/fixtures/` 下的合成样本并更新 `README.md`。
- **接口**：无。
- **步骤**：
  1. 使用 `bun.lock` 锁定的 Pi 0.85.1 与 Openflow 补丁，在临时工作区离线录制 v1/v2/v3、分支、压缩、自定义条目、子 Agent、目标轮次与 `agentAutomations.json`。
  2. 按 README 的脱敏规则处理，保留记录顺序与未知字段，README 记录来源与 SHA-256。
  3. 同一批样本比较叶、投影、压缩摘要与 CJK 估算，记录差异。
- **注意事项与陷阱**：不放任何路径、密钥与个人内容。
- **测试**：`legacy.rs`：每个样本的打开、续写、重开与原字节往返。
- **日志**：无。
- **i18n**：无。
- **来源 master**：`apps/server/src/agent/runtime/sessions.ts`、`patches/*`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test legacy` 通过；README 含来源、校验和与压缩切点对照。
- **关闭的 issue**：`agent-legacy-fixtures`。

### AG-11

**Pi 补丁逐条回归与提示词快照**

- **目的**：补丁行为与提示词输出有可对照的测试。
- **前置**：AG-5、AG-6。
- **文件**：创建 `crates/agent/tests/patches.rs`、`crates/agent/tests/prompt.rs`、`crates/agent/tests/snapshots/`。
- **接口**：无。
- **步骤**：
  1. 从 `patches/piAgentCore.patch` 与 `patches/piCodingAgent.patch` 提取行为清单，每条一个用例，用例名带条目标识。
  2. CJK 估算与普通字符的固定样本比较，记录与旧版压缩切点的差异。
  3. 用 `insta` 快照固定默认、无工具、有技能、计划模式、定时任务与宿主环境优先级下的 `build_system_prompt` 输出，覆盖 50000 字符上限、空自定义提示词与资源追加顺序。
- **注意事项与陷阱**：快照需人工审阅后再提交；`insta` 已是 agent 的测试依赖，不新增依赖。
- **测试**：同上。
- **日志**：无。
- **i18n**：无（系统提示词不是界面文案）。
- **来源 master**：`patches/piAgentCore.patch`、`patches/piCodingAgent.patch`、`apps/server/src/agent/runtime/prompt.ts`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test patches --test prompt` 通过。
- **关闭的 issue**：`agent-pi-patch-coverage`、`agent-prompt-snapshot`。

### AG-12

**推理回传范围与事件重订阅并发**

- **目的**：证明推理数据只在正确范围回传，快照与增量在并发下一致。
- **前置**：AG-5、AG-7。
- **文件**：创建 `crates/agent/tests/replay.rs`、`crates/agent/tests/resubscribe.rs`。
- **接口**：无。
- **步骤**：
  1. `replay.rs`：可记录 `TextRequest` 的脚本模型，覆盖同供应商同协议重开、切换供应商、协议、连接修订、失败流、取消流；对快照、`AgentEvent`、日志断言不含 `data`。
  2. `resubscribe.rs`：阻塞模型与可控广播容量，覆盖快照与增量并发、落后后的 `ResyncRequired`、提问挂起、取消、失败终态、子 Agent 事件转发；最终快照与持久 JSONL 的投影一致。
- **注意事项与陷阱**：并发测试用确定性的通道与暂停点，不用 `sleep` 竞争。
- **测试**：同上。
- **日志**：日志捕获复用 AG-13 的捕获器（若 AG-13 未完成，在本文件内自建）。
- **i18n**：无。
- **来源 master**：`apps/server/src/agent/runtime/requests.ts`、`apps/web/src/components/agent/replyStream.ts`。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test replay --test resubscribe` 通过。
- **关闭的 issue**：`agent-reasoning-replay-coverage`、`agent-event-resubscribe-coverage`。

### AG-13

**日志脱敏回归**

- **目的**：防止提示词、回复、附件正文与工具参数进入 `info` 及以上日志。
- **前置**：AG-3、AG-5。
- **文件**：创建 `crates/agent/tests/logging.rs`。
- **接口**：无。
- **步骤**：用 `tracing` 捕获器记录运行日志，覆盖正常、工具失败、模型失败、重试、压缩、取消与自动化认领；断言 `info` 及以上只含 ID、计数、字节数、耗时与稳定码，`debug` 不含外部消息原文。
- **注意事项与陷阱**：捕获器按线程局部订阅，异步测试用 `tracing::subscriber::with_default` 与 `#[tokio::test(flavor = "current_thread")]`。
- **测试**：同上。
- **日志**：本任务即日志验证。
- **i18n**：无。
- **来源 master**：无。
- **完成条件**：通用命令（agent）退出 0；`cargo test -p agent --locked --test logging` 通过。
- **关闭的 issue**：`agent-logging-redaction`。

### AG-14

**数据根租约、休眠与退出期限的跨进程与跨平台验证**

- **目的**：用真实文件租约与子进程验证认领独占、休眠恢复与退出期限。
- **前置**：AG-3。
- **文件**：创建 `crates/agent/tests/automation_process.rs`。
- **接口**：无。
- **步骤**：
  1. 用 `std::process::Command` 启动测试二进制自身的子进程模式，两个进程竞争同一临时数据根的文件锁（锁实现用 `app` 的 `AutomationStore` 适配的最小测试版本，放在测试内），断言只有一个认领成功。
  2. 可推进的时钟覆盖 `next_schedule_at`、60 秒复查与 `stop_automations(timeout)` 在运行中请求、工具与提问等待下的收口。
  3. 在 macOS、Windows、Linux 运行同一组样本并记录差异。
- **注意事项与陷阱**：不新增依赖；子进程模式用环境变量区分，不依赖外部命令。
- **测试**：同上。
- **日志**：无。
- **i18n**：无。
- **来源 master**：`apps/server/src/agent/runtime/automations.ts`。
- **完成条件**：三个平台上 `cargo test -p agent --locked --test automation_process --test automation` 通过；`cargo test -p app --locked` 通过（由 app 任务承接）。仓库内没有 CI 配置，平台结果记录在 PR 描述与 `issues/agent-cross-platform-verification.md`。
- **关闭的 issue**：`agent-cross-platform-verification`。

## connectors

### CN-1
**浏览器验证 HTTPS 证书**

- **目的**：`chromiumoxide` 0.9.1 的默认配置忽略证书错误，改为显式验证。
- **前置**：无。
- **文件**：修改 `crates/connectors/src/browser.rs`、`crates/connectors/tests/browser.rs`。
- **接口**：不新增公开项；证书失败映射为既有 `connectors.browser_navigation_failed`。
- **步骤**：
  1. 在 `RealBackend` 连接处把 `Browser::connect(&websocket)` 换成 `Browser::connect_with_config(&websocket, HandlerConfig { ignore_https_errors: false, ..HandlerConfig::default() })`。
  2. 导航结果里把证书错误文本归入 `browser_navigation_failed`，公共错误不含 URL。
  3. 用测试构造的自签名 HTTPS 站点（CN-10 的证书夹具之前，本任务在伪后端层断言配置值）验证配置被传入。
- **注意事项与陷阱**：`HandlerConfig` 字段在 0.9.1 中公开，不要用 `..Default::default()` 之外的私有字段；`Browser::connect` 保留给不再使用的路径，不能再被调用。
- **测试**：`tls_errors_fail_navigation`（伪后端断言配置 `ignore_https_errors == false`，导航错误映射为稳定码）；真实浏览器版本放在 `-- --ignored` 用例，用回环自签名 HTTPS 服务。
- **完成条件**：`cargo test -p connectors --locked --test browser tls_errors_fail_navigation` 通过；`cargo test -p connectors --locked --test browser -- --ignored tls_errors_fail_navigation` 在 macOS 通过。通用完成条件（crate `connectors`）。
- **日志**：沿用模块默认 target，导航失败记录稳定码，不记录 URL。
- **i18n**：沿用 `error.connectors.browser_navigation_failed`，无新键。
- **master 来源**：`apps/server/src/agent/tools/browser/`（旧浏览器启动与导航处理，未使用忽略证书参数）。
- **关闭的 issue**：[connectors-browser-tls-ignored](../../../issues/connectors-browser-tls-ignored.md)。

### CN-2
**MCP 凭据、导入结果与持久授权摘要**

- **目的**：统一凭据入口，让 `parse_import` 报告被跳过的 `sse` 条目，移除 `agent_name`，提供授权摘要。
- **前置**：无。
- **文件**：修改 `crates/connectors/src/mcp.rs`、`crates/connectors/tests/mcp.rs`，创建或修改 `crates/connectors/tests/fixtures/mcp/`。
- **接口**（新增 `McpImportOutcome`、`McpImportSkipped`、`McpImportSkipReason`、`ApprovalDigest`、`McpServerRecord::approval_digest`、`McpConnectConfig::with_secret_header`；删除 `McpConnectConfig::with_bearer_token`、`McpTool::agent_name`）：
  - 破坏：`parse_import` 返回类型由 `Vec<McpServerDraft>` 改为 `McpImportOutcome`；`McpTool` 少一个字段。消费方：`app`（[connectors 装配施工单 T7](../tasks/connectors.md#t7-应用装配与无界面验收)、APP-7、APP-8、APP-9）。
- **步骤**：
  1. `McpTransport::StreamableHttp` 的 `headers` 只保存头名称；头值只经 `with_secret_header(name, Secret)` 进入连接。
  2. `parse_import` 对 `sse` 条目生成 `McpImportSkipped`，其余照常导入。
  3. 删除 `agent_name` 与 `agent_tool_name`，其命名测试在 APP-8 迁入 `connector_tools.rs`。
  4. `approval_digest`：对规范化的传输配置（命令、参数、环境名与值哈希、工作目录、URL、头名称）与 bundle 树摘要计算 SHA-256；名称、启用标志与头值不进入摘要。
- **注意事项与陷阱**：规范化必须稳定（排序、`BTreeMap`）；不要把 `Secret` 的值写入摘要输入的日志；删除 `with_bearer_token` 前 grep 全部调用方。
- **测试**：`json_import_is_validated_as_one_batch`（改为 `sse` 条目被跳过）、`diagnostics_do_not_expose_credentials`、`approval_digest_tracks_configuration`。
- **完成条件**：上述三个用例在 `cargo test -p connectors --locked --test mcp` 中通过，通用完成条件。
- **日志**：不新增日志；摘要与凭据不记录。
- **i18n**：无。
- **master 来源**：`apps/server/src/mcp/` 的 `mcpServerSchema`、旧导入解析。
- **关闭的 issue**：[connectors-credential-model](../../../issues/connectors-credential-model.md)、[connectors-durable-approval](../../../issues/connectors-durable-approval.md)（连接器侧）、[connectors-mcp-host-contract](../../../issues/connectors-mcp-host-contract.md)。

### CN-3
**MCPB 清单 0.1 至 0.4、签名状态与运行时探测**

- **目的**：接受全部官方清单版本，报告签名状态，提供不属于预检的运行时探测。
- **前置**：无。
- **文件**：修改 `crates/connectors/src/mcp_bundle.rs`、`crates/connectors/tests/mcp_bundle.rs`，创建 `crates/connectors/tests/fixtures/mcp_bundle/`。
- **接口**（新增 `McpBundleSignatureStatus`、`McpBundleRuntime::probe`；`McpBundlePreview`、`McpBundleInstallPlan`、`McpBundleRecord` 增加签名状态字段，属增量变更，调用方为 `app`）。
- **步骤**：
  1. `manifest_format_version` 接受 0.1、0.2、0.3、0.4，`manifest_version` 与 `dxt_version` 同时存在须相等。
  2. 在原始字节尾部识别 `MCPB_SIG_V1`、4 字节小端长度、PKCS#7、`MCPB_SIG_END`，得到 `Unsigned`、`PresentUnverified { block_sha256 }` 或 `Malformed`，不做密码学校验。
  3. 在含签名块的原始字节上解析 ZIP，不得截去签名块（`zip` 9.9 在结束记录注释长度超出文件时报错）。
  4. `McpBundleRuntime::probe(kind, path)`：最小环境运行 `<path> --version`，5 秒，输出至多 256 字节；`inspect` 与 `plan_install` 只读取已探测运行时，且是同步函数。
- **注意事项与陷阱**：签名块不被视为信任依据，界面必须显示“未验证”；官方 `mcpb sign` 会把块长度加进结束记录注释长度，样本里须同时覆盖已调整与未调整两种。
- **测试**：`static_mcpb_manifests_preview_without_execution`（四版本与 `dxt_version`）、`mcpb_signature_block_is_reported_without_trust`、`runtime_probe_reads_version_with_minimal_environment`（假可执行文件）。
- **完成条件**：三个用例在 `cargo test -p connectors --locked --test mcp_bundle` 通过，通用完成条件。
- **日志**：`probe` 只记录运行时类型、耗时、稳定码；不记录路径。
- **i18n**：沿用 `error.connectors.*`；签名状态文案键由 `ui` 定义，不属本任务。
- **master 来源**：`apps/server/src/mcp/bundle/` 的 `readDxt`（接受 0.1 至 0.3）。
- **关闭的 issue**：[connectors-mcpb-signature-status](../../../issues/connectors-mcpb-signature-status.md)、[connectors-mcpb-compat](../../../issues/connectors-mcpb-compat.md)。

### CN-4
**A2A 有界传输**

- **目的**：单次响应与 SSE 单事件解压后不超过 8 MiB。
- **前置**：CN-3（`Cargo.lock` 与 `mcp_bundle.rs` 已稳定，避免锁文件冲突）。
- **文件**：修改 `crates/connectors/src/a2a.rs`、`crates/connectors/tests/a2a.rs`、`crates/connectors/Cargo.toml`、根 `Cargo.lock`。
- **接口**：新增 `BoundedA2aTransport`，实现公开的 `a2a_client::Transport`（`a2a-client-lf` 0.3.0）；`Transport` 与 `ServiceParams` 公开，SDK 的 `wire` 模块私有，两种绑定的线格式必须自行构造。新增依赖 `async-trait`（版本与 `Cargo.lock` 已有的 0.1.92 一致）。
- **步骤**：
  1. 用 `a2a-lf` 的请求与响应类型自行序列化 JSON-RPC 与 REST 请求；响应按流读取，解压后累计超过 8 MiB 即停止读取。
  2. SSE 按事件边界读取，单事件超限即终止流。
  3. 超限处理：已知任务 ID 时查询一次 `GetTask`，未知则 `ResultUnknown`，用户消息只发送一次。
  4. 保留禁止重定向、禁用系统代理、不自动重试的 `reqwest::Client`。
  5. 用 SDK 的 `JsonRpcTransport`、`RestTransport` 对同一假端点的请求作为线格式对照夹具。
- **注意事项与陷阱**：压缩炸弹必须以解压后字节计数；`Cargo.toml` 变更须同步 `Cargo.lock` 的 `connectors` 依赖列表，用 `cargo metadata --no-deps --format-version 1` 生成后再以 `--locked` 复核；不要在传输层重试。
- **测试**：`rejects_oversized_response_and_event`（超限响应、超限事件、压缩炸弹、已知与未知任务 ID、仅一次 `GetTask`、用户消息只发送一次）、`wire_format_matches_sdk_transports`。
- **完成条件**：两个用例在 `cargo test -p connectors --locked --test a2a` 通过，`cargo metadata --locked --no-deps --format-version 1` 退出 0，通用完成条件。
- **日志**：超限记录 `warn`（稳定码、事件序号、字节数），不含内容。
- **i18n**：沿用既有 A2A 错误键，无新键。
- **master 来源**：`apps/server/src/agent/remote/` 与 `packages/a2a` 的客户端读取逻辑（旧实现无上限）。
- **关闭的 issue**：[connectors-a2a-run-response-limit](../../../issues/connectors-a2a-run-response-limit.md)。

### CN-5
**网页出口：网络模式、受限下载与插件 HTTP**

- **目的**：实现 `web_fetch.network`、`WebClient::download`、`WebClient::request`。
- **前置**：CN-2（请求头值统一为 `Secret`）。
- **文件**：修改 `crates/connectors/src/web.rs`、`crates/connectors/tests/web.rs`。
- **接口**（新增 `WebNetwork`、`FetchOptions::with_network`、`DownloadLimits`、`DownloadedFile`、`HttpRequest`、`HttpPolicy`、`HttpResponse`、`WebClient::{download, request}`；增量变更，消费方为 `app` 的 APP-6、APP-8、APP-9）。
- **步骤**：
  1. `WebNetwork::Direct`（默认）沿用禁用代理与连接后对端校验；`SystemProxy` 使用系统代理，只做字面 IP 与主机名规则（规格列出的后缀与单标签），文档化较弱保证。
  2. `download`：`DownloadLimits { max_bytes, https_only, accept }`，最多 5 次重定向且每跳重复校验，`Content-Length` 与流式累计都限额。
  3. `request`：`HttpPolicy` 的主机列表逐跳核对，重定向出列表即失败，请求与响应体限额，目标必须解析到公网地址。
  4. 三者共用地址校验和 `network` 设置。
  5. DeepSeek Search 端点路径、主机名、鉴权头、字段在实现前对照官方文档核对，结果写入模块待定问题；不一致则不写夹具。
- **注意事项与陷阱**：`198.18.0.0/15`（Fake-IP）在 `direct` 模式下被拒绝；`system_proxy` 下不能再声称防 DNS 重绑定；`request` 不得跟随到列表外主机。
- **测试**：`direct_mode_never_uses_system_proxy`、`system_proxy_mode_applies_literal_ip_and_hostname_rules`、`download_enforces_limits_and_https_only`、`request_enforces_host_list_and_redirect_exit`、既有 `fetch` 用例。
- **完成条件**：用例在 `cargo test -p connectors --locked --test web` 通过，通用完成条件。
- **日志**：记录模式、阶段、耗时、稳定码，不记录 URL 与响应内容。
- **i18n**：新增 `error.connectors.web_*` 稳定码文案由 `ui`/`app` 定义；本任务只新增稳定码。
- **master 来源**：`apps/server/src/utils/workspace/download.ts`（`downloadPublicFile`，含 `198.18.0.0/15` 的 DoH 回退，原生版不保留 DoH）、`apps/server/src/agent/tools/web/`。
- **关闭的 issue**：[connectors-web-egress](../../../issues/connectors-web-egress.md)。

### CN-6
**MCP 并发关闭与期限**

- **目的**：`McpClient::close` 并发关闭，总期限取上下文期限与 5 秒中较早者。
- **前置**：CN-2。
- **文件**：修改 `crates/connectors/src/mcp.rs`、`crates/connectors/tests/mcp.rs`。
- **接口**：`close` 与 `disconnect` 开始使用 `RequestContext`；无签名变化。
- **步骤**：
  1. 用 `FuturesUnordered` 或 `join_all` 并发 `shutdown` 全部连接。
  2. 在 `tokio::time::timeout_at` 内等待；超时后对仍存活的连接强制结束进程树。
  3. 单个连接的 `CLEANUP_TIMEOUT` 不再顺序累加。
- **注意事项与陷阱**：强制结束后仍要等待进程退出以免僵尸进程；超时不得 panic。
- **测试**：`close_runs_connections_concurrently_within_deadline`（用忽略终止信号的假子进程，总耗时不超过期限）。
- **完成条件**：用例通过，通用完成条件。
- **日志**：超时强制结束记录 `warn`（连接数、耗时）。
- **i18n**：无。
- **master 来源**：`apps/server/src/mcp/` 的客户端关闭逻辑。
- **关闭的 issue**：[connectors-close-deadline](../../../issues/connectors-close-deadline.md)。

### CN-7
**浏览器：每所有者一进程、事件级弹出页策略、私有资料目录**

- **目的**：落实 CDP 限额的缓解措施和弹出页策略。
- **前置**：CN-1。
- **文件**：修改 `crates/connectors/src/browser.rs`、`crates/connectors/tests/browser.rs`。
- **接口**：`BrowserClient` 公开方法不变；新增稳定错误场景 `connectors.browser_busy`（进程数）；`BrowserClient::close_owner` 回收对应进程。
- **步骤**：
  1. `RealBackend` 由单个 `BrowserSlot` 改为按所有者的进程表，同时存在至多 4 个，超出返回 `connectors.browser_busy`。
  2. 资料目录用 `DirBuilder` 以 0700 原子创建于注入的私有临时根下，创建后核对。
  3. 每个进程订阅 `Browser::event_listener::<EventTargetCreated>()`，事件到达立即对弹出页启用 `Fetch` 检查；保留标签页轮询作为补偿。
  4. 残余窗口（目标创建与 `Fetch` 启用之间）和 CDP 单消息无上限作为已接受的风险，保持在规格中。
- **注意事项与陷阱**：事件处理任务随进程回收而停止；一个所有者进程崩溃不得影响他人；进程数上限 4 是待定值，改动前先确认。
- **测试**：`owners_use_separate_processes`、`popup_policy_installs_on_target_created`、`profile_directory_is_private`；真实浏览器用例标 `#[ignore]`。
- **完成条件**：非忽略用例在 `cargo test -p connectors --locked --test browser` 通过，通用完成条件。
- **日志**：进程启动、回收、数量上限命中记录状态、所有者作用域 ID、耗时，不记录路径与 URL。
- **i18n**：沿用 `error.connectors.browser_busy`。
- **master 来源**：`apps/server/src/agent/tools/browser/` 的浏览器会话管理（旧版单浏览器），弹出页处理为新增行为。
- **关闭的 issue**：[connectors-browser-cdp-message-limit](../../../issues/connectors-browser-cdp-message-limit.md)、[connectors-browser-popup-first-navigation](../../../issues/connectors-browser-popup-first-navigation.md)、[connectors-browser-profile-temp](../../../issues/connectors-browser-profile-temp.md)（connectors 侧）。

### CN-8
**stdio 假服务可移植化与三平台验证**

- **目的**：去掉 POSIX shell 假服务，在三平台验证 MCP 子进程树与浏览器清理。
- **前置**：CN-2、CN-7。
- **文件**：修改 `crates/connectors/tests/mcp.rs`、`crates/connectors/tests/browser.rs`。
- **接口**：无。
- **步骤**：
  1. 在 `tests/mcp.rs` 增加 `stdio_server_mode` 测试：环境变量 `CONNECTORS_STDIO_SERVER=1` 时进入最小 JSON-RPC 回显服务循环；其他测试经 `std::env::current_exe()` 加参数 `--exact stdio_server_mode --nocapture` 启动自身作为假 MCP 服务。
  2. 替换全部 `/bin/sh` 假服务；覆盖特殊字符 argv、显式环境、非法工作目录、stderr 限额、取消后进程树清理。
  3. 在 macOS、Windows、Linux 各运行验收命令并记录结果表。
- **注意事项与陷阱**：测试二进制模式必须在非服务模式下立即返回；Windows 路径含空格；浏览器验证需要本机安装 Chrome/Chromium/Edge。
- **测试 / 执行**（夹具来源：测试二进制自身与本地回环页面）：
  - 命令：`cargo test -p connectors --locked --test mcp`；`cargo test -p connectors --locked --test browser -- --ignored`。
  - 预期：全部通过；运行后 `ps`/任务管理器中遗留的 `connectors` 测试子进程与 Chromium 子进程数为 0。
  - 平台：macOS、Windows、Linux 各一次，结果表（系统版本、浏览器版本、遗留进程数）写入变更说明。
- **完成条件**：上述命令三平台退出 0；`grep -n '/bin/sh' crates/connectors/tests/mcp.rs` 无输出。通用完成条件。
- **日志**：无。
- **i18n**：无。
- **master 来源**：无（新增验证）。
- **关闭的 issue**：[connectors-mcp-stdio-test-server](../../../issues/connectors-mcp-stdio-test-server.md)、[connectors-cross-platform-verification](../../../issues/connectors-cross-platform-verification.md)。

### CN-9
**真实服务脱敏联调与回放夹具**

- **目的**：用真实 MCP、A2A、搜索服务的脱敏录像建立回放测试。
- **前置**：CN-4、CN-5。
- **文件**：创建 `crates/connectors/tests/{mcp,a2a,web}_replay.rs`、`crates/connectors/tests/fixtures/live/`。
- **接口**：无。
- **步骤**：
  1. 在授权的隔离环境用自备账号分别录制：一个公开的流式 HTTP MCP 服务、一个公开 A2A 团队 Card 与流、DuckDuckGo HTML 页、DeepSeek Search 与 Tavily（需用户提供 API 密钥，录制后立即作废或删除）。
  2. 脱敏：去掉密钥、账号、个人数据与可识别主机，保留结构与状态码。
  3. 编写回放测试，从夹具提供本地假端点。
  4. 回写 DeepSeek 待定问题为已核实或已回退。
- **注意事项与陷阱**：密钥只经环境变量提供，不进仓库；录像文件不得含 `Authorization`、Cookie。
- **测试 / 执行**（夹具来源：`tests/fixtures/live/`；平台：macOS）：
  - 命令：`cargo test -p connectors --locked --test mcp_replay --test a2a_replay --test web_replay`。
  - 预期：全部通过，429、空结果、挑战页各有一个用例。
- **完成条件**：命令退出 0；手工联调记录附变更说明；通用完成条件。
- **日志**：无。
- **i18n**：无。
- **master 来源**：`apps/server/src/agent/tools/web/`（搜索服务的请求与解析）。
- **关闭的 issue**：[connectors-live-service-verification](../../../issues/connectors-live-service-verification.md)。

### CN-10
**网页抓取 TLS 夹具**

- **目的**：在 TLS 连接上端到端验证对端地址与证书校验。
- **前置**：CN-5。
- **文件**：创建 `crates/connectors/tests/web_tls.rs`、`crates/connectors/tests/fixtures/tls/`（提交的本地 CA 与服务端证书 PEM），修改 `crates/connectors/Cargo.toml`（dev-dependencies 加入 `tokio-rustls`、`rustls-pki-types`，版本与根 `Cargo.lock` 中已有的 0.26.6、1.16.0 一致）、根 `Cargo.lock`。
- **接口**：无。
- **步骤**：
  1. 用 `tokio-rustls` 起回环 TLS 服务，证书由提交的本地 CA 签发。
  2. 通过测试构造的 `WebClient` 信任该 CA，验证允许对端、错误对端、证书失败、`direct` 与 `system_proxy` 路径、取消收尾。
  3. 在三平台运行。
- **注意事项与陷阱**：PEM 必须是长期有效的测试证书（有效期足够长），私钥仅用于测试且在文件名与说明中标明；不得提交真实密钥。
- **测试 / 执行**（夹具：`tests/fixtures/tls/`）：
  - 命令：`cargo test -p connectors --locked --test web_tls`。
  - 预期：全部通过；平台：macOS、Windows、Linux。
- **完成条件**：三平台命令退出 0，`cargo metadata --locked --no-deps --format-version 1` 退出 0，通用完成条件。
- **日志**：无。
- **i18n**：无。
- **master 来源**：无。
- **关闭的 issue**：[connectors-web-tls-verification](../../../issues/connectors-web-tls-verification.md)。

## app

### APP-1
**app 脚手架与契约对齐**

- **目的**：一次性声明全部公开类型、方法桩、适配器桩与依赖，使后续任务不再修改共享文件。
- **前置**：无。
- **文件**：修改 `crates/app/src/app.rs`、`crates/app/src/contracts.rs`、`crates/app/Cargo.toml`、根 `Cargo.lock`；创建 `crates/app/src/{adapters,startup,directories,watcher,project_checks,operations,project_library,platform_entry,runtime,canvas_slot}.rs` 与 `crates/app/src/adapters/{connector_settings,connector_approvals,connector_tools,remote_team,browser_view,plugin_http,legacy_import,dialogs,file_manager,url_opener,project_export,project_clone,chat_image,session_store,attachment_store,skill_catalog,team_catalog,automation_store,clock,question_sink,model_resolver,model_stream,run_admission,canvas_tools,tool_provider,task_checkpoint_sink,media_provider_plugin,file_cache,temporary_session,legacy_providers,media_checkpoint}.rs`（可编译桩）。
- **接口**：规格[对外提供](../modules/app.md#契约contracts)列出的全部新增类型与方法，包括 `AppConfig::with_runtime`、`TaskHandle<T>`、`ApprovalRequest`、`PendingApproval`、`ConnectorGrant`、`PlatformPorts` 的五个端口、`create_project` 等项目库方法、旧路由入口方法、连接器五方法、`update_settings(expected, patch)`。均为新增或加参，`update_settings` 的签名变化破坏现有调用方（`tests/save_chain.rs` 与 `ui`）。
- **步骤**：
  1. 把 `app.rs` 中的状态、启动、监听代码按桩文件划分搬出，`app.rs` 只保留声明与重导出；行为不变。
  2. 声明所有公开类型；方法体在桩中返回 `app.unavailable` 类错误，不加注释。
  3. `Cargo.toml` 加入 `connectors.workspace = true`，dev-dependencies 加入 `futures`（版本与根 `Cargo.lock` 已有 0.3.34 一致）。
  4. 保证 `app` 仍不依赖 `gpui`、`ui`、`library/*`。
- **注意事项与陷阱**：只搬移，不改行为；`tests/save_chain.rs` 在本任务内更新为新签名；`tokio` 的 feature 在 `app` 的 `Cargo.toml` 一并补齐（`rt-multi-thread` 用于 dev）。
- **测试**：既有 `save_chain` 全部通过；增加编译期检查 `contracts_compile`（引用所有新增类型）。
- **完成条件**：`cargo test -p app --locked --test save_chain` 通过；`cargo metadata --locked --no-deps --format-version 1` 退出 0；通用完成条件（crate `app`）。
- **日志**：无新增。
- **i18n**：无。
- **master 来源**：`apps/server/src/routes/` 全部路由（用于方法清单，见 app 规格旧路由入口表）。
- **关闭的 issue**：[app-contract-alignment](../../../issues/app-contract-alignment.md)。

### APP-2
**运行时桥接、画布槽位与快照**

- **目的**：让 `AppHandle` 在非 Tokio 执行器上可调用，画布命令不再持有全局状态锁。
- **前置**：APP-1。
- **文件**：修改 `crates/app/src/{runtime,canvas_slot,project,save}.rs`，创建 `crates/app/tests/runtime_bridge.rs`。
- **接口**：`AppConfig::with_runtime`（APP-1 已声明）；`app.runtime_unavailable`；`CanvasSlot` 为内部类型。
- **步骤**：
  1. `Shared` 持有 `Handle`；`App::start` 取 `Handle::try_current()` 失败返回 `app.runtime_unavailable`。
  2. 异步方法 `runtime.spawn` 后等待 `JoinHandle`；同步方法 O(1)，不启动任务；防抖定时器在运行时任务内创建。
  3. 每个已打开画布一个 `Arc<CanvasSlot>`：`session`（`tokio::sync::Mutex`）、`published`（`std::sync::Mutex<Arc<快照>>`）、保存通道；锁顺序先槽位后全局。
  4. `canvas_view` 与保存快照读取 `published`，依赖 canvas 的 `Arc<CanvasDocument>` 快照。
- **注意事项与陷阱**：`tokio::fs`、`spawn_blocking`、`tokio::time` 在运行时外同样 panic；全局状态锁内不得 `await`、不得调用画布命令；canvas 快照契约未交付时本任务不能开工。
- **测试**：`async_methods_work_outside_tokio`（`futures::executor::block_on`）、`long_command_does_not_block_other_slots_or_subscribe`、`canvas_view_shares_published_snapshot`（`Arc::ptr_eq`）；记录 2k、5k 节点画布的命令与视图耗时。
- **完成条件**：`cargo test -p app --locked --test runtime_bridge` 通过，通用完成条件。
- **日志**：运行时缺失只记录稳定码。
- **i18n**：新增稳定码 `app.runtime_unavailable`，文案由 `ui` 定义。
- **master 来源**：无（原生运行时约束）。
- **关闭的 issue**：[app-runtime-bridge](../../../issues/app-runtime-bridge.md)、[app-canvas-lock-latency](../../../issues/app-canvas-lock-latency.md)。

### APP-3
**启动顺序、目录解析与日志降级**

- **目的**：日志失败不阻止启动；锁目录在日志启动后解析；提供可测试的目录函数。
- **前置**：APP-1。
- **文件**：修改 `crates/app/src/{startup,directories}.rs`，创建 `crates/app/tests/{startup,directories}.rs`。
- **接口**：`lock_directory(&DirectoryEnvironment)`、`startup_directory(&DirectoryEnvironment)`、`DirectoryEnvironment` 为内部类型；错误码 `app.lock_directory_unavailable`、`app.logging_unavailable`。
- **步骤**：
  1. 启动顺序：解析启动记录目录、打开安装目录、`logging::init`、解析锁目录、读设置并恢复项目、装配模块。
  2. 日志失败：登记能力快照 `app.logging_unavailable`，调用 `logging::record_startup_failure(startup_directory, app_version, error)`（文件名与内容由 logging 规定，写失败只记入快照）。
  3. 锁目录失败只让 `open_project` 返回错误。
  4. 三平台路径规则见[项目打开与锁](../modules/app.md#项目打开与锁)。
- **注意事项与陷阱**：`DirectoryEnvironment` 是值快照，函数不读 `std::env`；变量缺失、空、相对路径都返回错误；文件内容不含路径。
- **测试**：`lock_directory_per_platform`、`startup_directory_per_platform`、`logging_failure_degrades_and_writes_startup_file`、`lock_directory_failure_only_fails_open_project`。
- **完成条件**：`cargo test -p app --locked --test startup --test directories` 通过，通用完成条件。
- **日志**：日志可用后记录降级信息；日志不可用时只写启动失败文件。
- **i18n**：沿用稳定码。
- **master 来源**：`apps/desktop/src/index.ts`（数据目录与启动流程）。
- **关闭的 issue**：[app-startup-degrade](../../../issues/app-startup-degrade.md)、[app-lock-directory-platforms](../../../issues/app-lock-directory-platforms.md)（目录函数部分，三平台竞争见 APP-10）。

### APP-4
**监听范围与项目根祖先检查**

- **目的**：路径变更只刷新匹配画布；拒绝包含应用目录的项目根。
- **前置**：APP-2。
- **文件**：修改 `crates/app/src/{watcher,project_checks}.rs`，创建 `crates/app/tests/project_scope.rs`。
- **接口**：`app.project_contains_application_directory`、`app.project_in_installation`。
- **步骤**：
  1. `PathChanged` 只作用于路径相等或位于其下的已打开画布；`.agent`、`assets` 目录段下的变更被忽略（有已打开画布在其中除外）。
  2. 没有匹配画布的通知不触发读取；只有重扫通知检查全部。
  3. 路径比较遵循文件系统大小写规则（使用 `WorkspaceRoot` 的身份与路径）。
  4. 项目根是安装、数据、锁、启动记录目录的祖先或同一目录时拒绝。
- **注意事项与陷阱**：符号链接以规范路径比较；macOS 默认不区分大小写。
- **测试**：`agent_directory_changes_do_not_refresh_canvases`、`case_insensitive_paths_match`、`rescan_refreshes_all`、`ancestors_of_application_directories_are_rejected`。
- **完成条件**：`cargo test -p app --locked --test project_scope` 通过，通用完成条件。
- **日志**：忽略与拒绝只记录计数与稳定码。
- **i18n**：新稳定码。
- **master 来源**：`apps/server/src/utils/workspace/index.ts`（拒绝安装目录）。
- **关闭的 issue**：[app-watcher-refresh-scope](../../../issues/app-watcher-refresh-scope.md)、[app-project-location-ancestors](../../../issues/app-project-location-ancestors.md)。

### APP-5
**项目库操作与离开项目**

- **目的**：新建、重定位、移出最近列表，离开项目时协调在途操作。
- **前置**：APP-2。
- **文件**：修改 `crates/app/src/{project_library,operations}.rs`，创建 `crates/app/tests/project_lifecycle.rs`。
- **接口**：`create_project`、`relocate_project`、`forget_project`、`close_project_discarding_unsaved`、`take_pending_agent_message`；错误码 `app.project_not_empty`、`app.project_is_open`、`app.operation_in_progress`。
- **步骤**：按[项目库操作](../modules/app.md#项目库操作)实现；在途操作登记表支持取消；关闭等待最多 10 秒，不可取消写入继续等待。
- **注意事项与陷阱**：新建时空画布独占创建，失败不留文件；`forget` 不删文件；丢弃后关闭前仍须停止受理新操作。
- **测试**：`create_empty_non_empty_and_with_message`、`relocate_replaces_recent_entry`、`forget_keeps_files_and_rejects_open_project`、`leave_waits_and_cancels_in_flight_operations`、`discard_then_close`。
- **完成条件**：`cargo test -p app --locked --test project_lifecycle` 通过，通用完成条件。
- **日志**：创建、重定位、移除、关闭记录 `info`（项目作用域 ID），不记录路径。
- **i18n**：新增稳定码文案由 `ui` 定义。
- **master 来源**：`apps/web/src/pages/home/index.vue`、`apps/web/src/stores/workspace.ts`、`apps/web/src/pages/workspace/index.vue`。
- **关闭的 issue**：[app-project-lifecycle-coverage](../../../issues/app-project-lifecycle-coverage.md)。

### APP-6
**旧路由入口与平台端口**

- **目的**：把 master 的文件、导出、下载与桌面入口实现为 `AppHandle` 方法和 `PlatformPorts` 端口。
- **前置**：APP-2、CN-5，以及 workspace 的项目导出 ZIP 与文件操作接口。
- **文件**：修改 `crates/app/src/platform_entry.rs`、`crates/app/src/adapters/{dialogs,file_manager,url_opener,project_export,project_clone,chat_image}.rs`，创建 `crates/app/tests/route_entrypoints.rs`。
- **接口**：见 app 规格[旧路由入口](../modules/app.md#旧路由入口)表，含 `SaveTarget`。
- **步骤**：逐行实现映射表；克隆与聊天图片经 `WebClient::download`，导出经 `workspace`；保存位置只授权一次写入。
- **注意事项与陷阱**：所有路径先经 `WorkspacePath`；聊天图片按魔数识别并拒绝 SVG；克隆目录名规则以 workspace 规格为准。
- **测试**：每个入口的成功、越界路径、取消、失败；用本地假服务与临时目录。
- **完成条件**：`cargo test -p app --locked --test route_entrypoints` 通过，通用完成条件。
- **日志**：任务级记录开始与终态，不记录路径与 URL。
- **i18n**：沿用稳定码。
- **master 来源**：`apps/server/src/routes/workspaces/**`、`apps/server/src/routes/desktop/**`、`apps/server/src/utils/workspace/{download,chatImages}.ts`。
- **关闭的 issue**：[app-master-route-entrypoints](../../../issues/app-master-route-entrypoints.md)、[app-connectors-boundary](../../../issues/app-connectors-boundary.md)（下载部分，插件 HTTP 见 APP-8）。

### APP-7
**连接器设置与持久授权**

- **目的**：连接器设置的读取、带修订更新、持久授权与审批登记。
- **前置**：APP-2、CN-2、CN-3，以及 workspace 的 `SettingsStore::revision` 与 `set_if`。
- **文件**：修改 `crates/app/src/adapters/{connector_settings,connector_approvals}.rs`，创建 `crates/app/tests/connectors_integration.rs`。
- **接口**：`connector_settings`、`apply_connector_settings`、`start_connector_operation`、`connector_operation_result`；`ConnectorGrant`、`ApprovalRequest`、`PendingApproval`。
- **步骤**：按[连接器授权与审批](../modules/app.md#连接器授权与审批)实现；授权记录按 `ApprovalDigest` 保存，派发前重算并核对进程内修订；服务删除时同时删授权。
- **注意事项与陷阱**：设置读取与描述注册不联网、不启动进程；冲突时重读而不覆盖；`inspect`/`plan_install` 在 `spawn_blocking` 中调用。
- **测试**：`starts_offline_with_inert_legacy_settings`、`rejects_stale_configuration_and_approval`、`persists_grant_by_digest_and_invalidates_on_change`、`round_trips_opaque_settings_without_connecting`。
- **完成条件**：`cargo test -p app --locked --test connectors_integration` 通过，通用完成条件。
- **日志**：成功激活、禁用记录 `info`，冲突 `warn`，只含本地 ID、计数、耗时。
- **i18n**：审批文案由 `ui` 定义。
- **master 来源**：`apps/server/src/mcp/`、`apps/server/src/routes/settings/`。
- **关闭的 issue**：[app-connectors-integration](../../../issues/app-connectors-integration.md)（设置与授权部分）、[connectors-durable-approval](../../../issues/connectors-durable-approval.md)（app 侧）。

### APP-8
**连接器工具、远程团队、浏览器视图与关闭**

- **目的**：把连接器接入 Agent 工具、远程团队端口、浏览器视图、项目切换与退出。
- **前置**：APP-7、CN-5、CN-6、CN-7，以及 `agent` 的按运行 `ToolProvider` 与远程团队端口。
- **文件**：修改 `crates/app/src/adapters/{connector_tools,remote_team,browser_view,plugin_http}.rs`，创建 `crates/app/tests/connectors_tools.rs`。
- **接口**：`watch_connector_browser`、`ToolProvider` 的连接器部分、插件 `HostServices` HTTP。
- **步骤**：生成 `mcp_` 工具名；每次运行固定授权与连接修订；`agent.tool_result_unknown` 后停止派发；浏览器视图撤销先于排队帧投递；项目切换调用 `close_owner`，退出调用 `McpClient::close` 与 `BrowserClient::shutdown`；浏览器资料目录使用 `workspace` 私有临时根；插件 HTTP 经 `WebClient::request`，主机来自清单 `network`。
- **注意事项与陷阱**：一个服务失败不得注销其他服务；延迟回传前复核项目、运行与连接修订。
- **测试**：`registers_only_authorized_current_revision_tools`、`projects_agent_results_without_credentials`、`closes_project_scoped_browser_on_switch`、`revokes_browser_view_before_delivering_queued_frames`、`stops_tool_dispatch_on_unknown_remote_result`、`plugin_http_restricted_to_manifest_hosts`。
- **完成条件**：`cargo test -p app --locked --test connectors_tools --test connectors_integration --test save_chain` 通过，通用完成条件。
- **日志**：浏览器与连接的状态变化记录 `info`，降级 `warn`。
- **i18n**：沿用 `state.connectors.browser.<state>`。
- **master 来源**：`apps/server/src/agent/tools/`、`apps/server/src/agent/remote/`。
- **关闭的 issue**：[app-connectors-integration](../../../issues/app-connectors-integration.md)（工具部分）、[app-connectors-boundary](../../../issues/app-connectors-boundary.md)（插件 HTTP 部分）、[connectors-browser-profile-temp](../../../issues/connectors-browser-profile-temp.md)（app 侧）、[app-agent-port-integration](../../../issues/app-agent-port-integration.md)（连接器部分以外的端口由 [app 施工单 I2](../tasks/app.md#i2-装配-agent-会话与工具) 完成）。

### APP-9
**旧连接器设置导入**

- **目的**：用户确认后一次性导入旧连接器设置。
- **前置**：APP-7、CN-2。
- **文件**：修改 `crates/app/src/adapters/legacy_import.rs`，创建 `crates/app/tests/legacy_import.rs`、`crates/app/tests/fixtures/legacy-connectors.json`（脱敏）。
- **接口**：`ConnectorOperation::ImportLegacySettings`、`LegacyImportReport`、`RemoveLegacyBundleDirectory`。
- **步骤**：按[旧连接器设置导入](../modules/app.md#旧连接器设置导入)映射表实现；一次 `set_if` 提交，旧键保留，完成标记最后写入，重复执行去重。
- **注意事项与陷阱**：全部服务以停用状态导入，授权为空；`sse` 条目跳过并报告；远程团队重新取得 Agent Card，失败的保持停用。
- **测试**：`imports_legacy_settings_with_report`（映射表逐行断言、旧键保留、重复导入去重）。
- **完成条件**：`cargo test -p app --locked --test legacy_import` 通过，通用完成条件。
- **日志**：记录导入与跳过的计数。
- **i18n**：报告原因的文案键由 `ui` 定义。
- **master 来源**：`apps/server/src/utils/conf/index.ts`（设置根键）、`apps/server/src/mcp/`。
- **关闭的 issue**：[app-legacy-connector-import](../../../issues/app-legacy-connector-import.md)。

### APP-10
**项目锁三平台竞争验证**

- **目的**：在 macOS、Windows、Linux 验证两个进程竞争同一项目。
- **前置**：APP-3、APP-5，以及 workspace 的租约实现。
- **文件**：创建 `crates/app/tests/lock_contention.rs`。
- **接口**：无。
- **步骤**：测试经 `std::env::current_exe()` 启动自身为子进程，两个进程同时 `open_project` 同一临时项目，一个成功，另一个得到租约冲突错误，结束后锁可再次获取。
- **注意事项与陷阱**：用唯一临时目录与独立 `HOME`/`LOCALAPPDATA`/`XDG_STATE_HOME`，避免污染真实锁目录。
- **测试 / 执行**（夹具：临时项目目录；平台：三平台各一次）：
  - 命令：`cargo test -p app --locked --test lock_contention`。
  - 预期：恰好一个进程成功；退出后锁目录无遗留持有。
- **完成条件**：三平台命令退出 0，结果记入变更说明；通用完成条件。
- **日志**：无。
- **i18n**：无。
- **master 来源**：无（新增验证）。
- **关闭的 issue**：[app-lock-directory-platforms](../../../issues/app-lock-directory-platforms.md)（竞争验证部分）。

### APP-11
**供应商与 Agent 新端口的 app 侧补充适配**

- **目的**　`app` 施工单的 I2、I3 已装配会话、工具和媒体任务；本任务补上修订设计新增、I2/I3 未覆盖的适配：文件上传缓存、临时会话、旧供应商清单、旧检查点 blob 还原、报价与余额缓存。
- **前置**　APP-1（桩文件）、APP-2、AG-9、PRV-2、PRV-3。
- **文件**　填充脚手架桩 `crates/app/src/adapters/{file_cache,temporary_session,legacy_providers,media_checkpoint}.rs`，创建 `crates/app/tests/agent_providers_ports.rs`。不修改共享文件。
- **接口**　实现 `providers::FileCache`（落盘缓存，键与过期见 [providers 规格](../modules/providers.md)）；`agent` 的 `create_temporary`、`run_temporary`、`control_temporary`、`submit_client_tool_result` 所需的私有目录与 `AssistantPort` 适配；旧 TS 供应商清单（文件名、ID、SHA-256、配置键，逐文件确认才可删除）；恢复前把旧 `media<sha>.bin`（不超过 140 MiB）还原到任务数据；报价缓存（500 项、30 秒，失败结果 5 秒）与余额快照。
- **步骤**
  1. `file_cache.rs`：把上传得到的文件 ID 写入应用数据目录下由 `workspace` 管理的缓存文件，过期按 providers 规格。
  2. `temporary_session.rs`：为临时会话创建与删除私有目录（经 `workspace` 的私有临时根），调用 `agent` 的临时会话 API。
  3. `legacy_providers.rs`：只列清单并给出删除入口，删除前需要调用方的逐文件确认；不解析 TypeScript 源码。
  4. `media_checkpoint.rs`：检查点合并时 `files` 以已存值为准；身份变化时仍把检查点交给 `resume`；还原旧 blob。
- **注意事项与陷阱**　所有磁盘写入经 `workspace`；缓存不保存密钥；删除用户文件必须有针对该文件的明确确认。
- **测试**　`tests/agent_providers_ports.rs`：用假供应商验证缓存命中与过期、临时会话目录创建与清理、清单不含源码内容、blob 还原与大小上限、报价缓存命中和失败缓存。
- **完成条件**　`cargo test -p app --locked --test agent_providers_ports` 通过，加通用验收命令。
- **日志**　事件登记在 LOG-9：缓存命中与未命中、blob 还原、清单生成，字段只含 ID、大小、计数；不记录文件名以外的路径与内容。**i18n**　`ui` 为清单与删除确认提供键。
- **来源 master**　`master:apps/server/src/utils/ai/files.ts`、`master:apps/server/src/utils/media/tasks.ts`（`prepareBlobs`/`restoreBlobs`）、`master:apps/server/src/utils/singleAgent/index.ts`。
- **关闭的 issue**　[providers-files-upload](../../../issues/providers-files-upload.md)、[agent-temporary-session](../../../issues/agent-temporary-session.md)、[providers-legacy-typescript-migration](../../../issues/providers-legacy-typescript-migration.md)（app 侧部分）、[providers-legacy-checkpoint](../../../issues/providers-legacy-checkpoint.md)（app 侧部分）。

## 7. 最终验收

~~~sh
cargo fmt --check
cargo build --workspace --locked
cargo clippy --workspace --locked --all-targets -- --deny warnings
cargo test --workspace --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
~~~

所有命令退出 0。依赖图检查：业务 crate 之间只有 `agent → providers`，`app` 不依赖 `gpui`、`ui`、`library/*`，`providers`、`workspace`、`canvas`、`connectors`、`logging` 的内部依赖只有 `logging`、`types`。

完成条件映射（见 [迁移规则](../AGENTS.md#完成条件独立交付)）：

| 完成条件 | 证明 |
|---|---|
| 契约与代码一致 | 各模块波次 1 任务的接口栏与模块规格逐项对照；LOG-9 的词表测试 |
| fmt、clippy、test | 各任务完成条件中的命令 |
| 验收项与旧数据往返 | 波次 4 的夹具任务：WS-10、CV-8、PRV-6、PRV-8、AG-10、CN-9、APP-9 |
| 依赖边 | 本节依赖图检查 |
| 取消、失败、进度路径 | 各任务测试栏中的取消与失败用例，AG-12、CN-8 |
| 待定问题如实列出 | 模块规格的待定问题章节 |
| 范围检查 | 任务不引入服务器、租户或必需的外部服务 |

## 8. 待定问题

- GPUI 输入到绘制延迟需要 `ui` 的施工单提供测量任务；`logging-performance` 的该部分数据由它写入模块规格验收后才可归档（见 LOG-7）。
- 其余设计问题（Windows ACL 与独占发布原语、插件能否访问本机或内网地址、浏览器进程数上限、默认数据目录位置、临时会话归属标识、恢复副本位置、首批内置供应商模型范围、`types` 的 Cf 字符范围）在各模块规格的“待定问题”章节，由项目所有者决定，实施者不代为决定。
