# 缺少 manageAutomation 工具，模型不能管理自动化

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/tools/automation.ts` 的 `manageAutomation` 让模型在主会话里列出、创建、编辑、暂停、恢复、立即运行、取消和删除本项目的定时器与自动化任务（动作 `list`、`create`、`edit`、`pause`、`resume`、`run`、`cancel`、`delete`；`destination` 取 `current` 或 `new`；`after` 秒数调度；变更必须带 `id` 与 `revision`；计划模式下拒绝变更）。该工具不在定时运行和子会话里注册。

## 当前缺口

`crates/agent` 没有 `manageAutomation`：`AgentRuntime::update_automation` 只供宿主界面调用，模型无法通过工具安排任务；也没有 `after` 相对秒数调度的解析、`destination` 与当前会话文件的绑定，以及计划模式拒绝。

## 影响

用户在对话里说"十分钟后提醒我"之类的需求在新应用里不可用，只能手动去自动化面板创建。

## 建议下一步

1. 在 [AG-3](../../docs/migration/tasks/remediation.md#ag-3) 新增 `crates/agent/src/automation_tool.rs`，实现该工具的参数 schema、动作语义、`ToolContext::plan_active` 拒绝和输出（`timeZone`、本地时间、任务列表），经 `AgentRuntime::update_automation` 提交。
2. 按规格作用域表只在 `Main` 作用域注册（由 [AG-7](../../docs/migration/tasks/remediation.md#ag-7) 接入）。
3. 收口条件：`cargo test -p agent --locked --test automation manage_automation` 通过，覆盖各动作、修订冲突、`after` 调度、`destination` 与计划模式拒绝。

## 相关

- [agent 模块规格](../../docs/migration/modules/agent.md)
- [agent 施工单](../../docs/migration/tasks/agent.md)
- [修复施工单 AG-3](../../docs/migration/tasks/remediation.md#ag-3)
- [修复施工单 AG-7](../../docs/migration/tasks/remediation.md#ag-7)
