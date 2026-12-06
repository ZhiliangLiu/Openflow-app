# app 尚未装配连接器设置、授权与 Agent 工具

模块：app

## 来龙去脉

`connectors` crate 已实现 MCP、MCPB、A2A、浏览器和网页能力，但 T7 应用装配尚未开始：没有 `crates/app/src/connectors.rs`，没有版本化设置投影、设置修订检查、凭据注入、任务中心操作、浏览器视图和 Agent 工具注册。`workspace` 的可执行包发布前置也还没有完成。

## 当前缺口

- `AppHandle::connector_settings`、`apply_connector_settings`、`start_connector_operation`、`connector_operation_result` 和 `watch_connector_browser` 不存在。
- 没有 `connectors` 设置子树的读取、比较写、冲突重读和旧键保留。
- 没有把 MCP、浏览、搜索和抓取注册为 `agent::Tool`，也没有工具授权、结果投影和 `agent.tool_result_unknown` 处理。
- 没有浏览器视图句柄、帧转发、暂停/重订阅和输入释放。
- 没有 `crates/app/tests/connectors_integration.rs`。

## 影响

用户无法配置或使用连接器，Agent 也拿不到 MCP/搜索/浏览器工具；MCPB 安装和卸载无法完成。影响限于连接器功能，不影响现有项目打开、编辑和保存。

## 建议下一步

1. 在 `crates/app/src/connectors.rs` 装配设置快照、修订、凭据和客户端注册表；复用现有任务中心与审批端口。
2. 在 `crates/app/src/app.rs`/`contracts.rs` 暴露宿主装配契约，注册 Agent 工具并投影结果。
3. 先完成 `crates/workspace/src/archive.rs` 的可执行包发布前置，再接入 MCPB 安装/删除。
4. 在 `crates/app/tests/connectors_integration.rs` 覆盖施工单 T7 的九个场景。
5. 收口条件：`cargo test -p app --locked --test connectors_integration --test save_chain` 退出 0，且 `cargo test -p connectors --locked` 保持通过。

## 相关

- [connectors 模块规格](../docs/migration/modules/connectors.md#宿主装配契约)
- [connectors 施工单](../docs/migration/tasks/connectors.md#t7-应用装配与无界面验收)
- [app 模块规格](../docs/migration/modules/app.md)
- [workspace 可执行包暂存与目录树检查](workspace-executable-archive.md)
