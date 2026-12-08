# app 连接器设置与授权已接入，运行操作和 Agent 工具尚待装配

模块：app

## 来龙去脉

`connectors` crate 已实现 MCP、MCPB、A2A、浏览器和网页能力。`app` 现已提供 `connector_settings()`、类型化 `ConnectorSettingsCommand`/`McpServerInput`、修订冲突检查和持久授权审批；MCP 测试、MCPB 安装、A2A 远程团队运行、浏览器视图和 Agent `ToolProvider` 注册仍未装配，UI 对这些操作显示真实不可用。

## 当前缺口

- `AppHandle::connector_settings`、`apply_connector_settings`、`start_connector_operation`、`connector_operation_result` 和 `watch_connector_browser` 不存在。
- 没有 `connectors` 设置子树的读取、比较写、冲突重读和旧键保留，没有 `connectors.grants`。
- 没有 `agent` 按运行 `ToolProvider` 的连接器部分、远程团队端口实现和 `agent.tool_result_unknown` 处理。
- 没有浏览器视图句柄、帧转发、暂停/重订阅、输入释放，项目切换与关闭时没有 `close_owner` 与 `McpClient::close`。
- 没有 `crates/app/tests/connectors_integration.rs`。

## 影响

用户无法配置或使用连接器，Agent 也拿不到 MCP/搜索/浏览器工具；MCPB 安装和卸载无法完成。影响限于连接器功能。

## 建议下一步

1. 前置条件：(1) `workspace` 的 `stage_executable_archive`、`inspect_executable_archive`、`SettingsStore::set_if`、私有临时根（[workspace 可执行包问题](../archive/issues/workspace-executable-archive.md)）；(2) `agent` 的按运行 `ToolProvider`、`ModelResolver`、远程团队端口；(3) [`APP-1`](../docs/migration/tasks/remediation.md#app-1) 脚手架与 [`APP-2`](../docs/migration/tasks/remediation.md#app-2) 运行时桥接；(4) `app` 任务中心（[app 施工单 I1](../docs/migration/tasks/app.md#i1-接入应用任务与审批)）；(5) [`CN-2`](../docs/migration/tasks/remediation.md#cn-2)、[`CN-3`](../docs/migration/tasks/remediation.md#cn-3)、[`CN-5`](../docs/migration/tasks/remediation.md#cn-5) 的连接器契约。
2. 依次施工 [`APP-7`](../docs/migration/tasks/remediation.md#app-7)（设置与审批）、[`APP-8`](../docs/migration/tasks/remediation.md#app-8)（工具、远程团队、浏览器视图、关闭）、[`APP-9`](../docs/migration/tasks/remediation.md#app-9)（旧设置导入）。
3. 收口条件：`cargo test -p app --locked --test connectors_integration --test save_chain` 退出 0，且 `cargo test -p connectors --locked` 保持通过。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#宿主装配契约)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t7-应用装配与无界面验收)
- [app 模块规格](../docs/migration/modules/app.md#连接器授权与审批)
- [remediation APP-7](../docs/migration/tasks/remediation.md#app-7)
- [remediation APP-8](../docs/migration/tasks/remediation.md#app-8)
- [remediation APP-9](../docs/migration/tasks/remediation.md#app-9)
- [workspace 可执行包暂存与目录树检查](../archive/issues/workspace-executable-archive.md)
- [app-connectors-boundary](app-connectors-boundary.md)
