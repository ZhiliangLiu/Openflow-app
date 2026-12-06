# 缺少供 AI 布景使用的临时会话

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/utils/singleAgent/index.ts` 与 `routes/singleAgent/*` 提供只存在于内存的临时对话：调用方给出工具引用或自带的客户端工具、系统提示词和可选目录，每次运行以流式事件交互，客户端工具通过回传结果完成，支持暂停、恢复、停止、关闭和提问回答。`trumanmap` 模块的 `AssistantPort` 经 `app` 使用它。模块规格的[临时会话](../docs/migration/modules/agent.md#临时会话)定义了原生版的 API。

## 当前缺口

`crates/agent` 没有任何临时会话 API：没有 `create_temporary`、`run_temporary`、`control_temporary`、`submit_client_tool_result`，没有客户端工具的往返事件，也没有暂停与恢复的状态机；`trumanmap` 的 `AssistantPort` 因此没有可适配的对象。

## 影响

AI 布景与对话不可用；`trumanmap` 只能用假端口测试。

## 建议下一步

1. 在 [AG-9](../docs/migration/tasks/remediation.md#ag-9) 新增 `crates/agent/src/temporary.rs`，实现会话表、一次一个运行、客户端工具往返、暂停/恢复/停止/关闭与运行 ID 校验；契约由 [AG-1](../docs/migration/tasks/remediation.md#ag-1) 提供。
2. `app` 创建与删除私有工作目录并适配 `AssistantPort`。
3. 收口条件：`cargo test -p agent --locked --test temporary` 通过，覆盖客户端工具往返、暂停与恢复、停止、关闭时挂起调用被结束、运行 ID 不一致被拒绝、重复运行返回 `agent.run_active`。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-1](../docs/migration/tasks/remediation.md#ag-1)
- [修复施工单 AG-9](../docs/migration/tasks/remediation.md#ag-9)
- [trumanmap 模块规格](../docs/migration/modules/trumanmap.md)
- [remediation APP-11](../docs/migration/tasks/remediation.md#app-11)
