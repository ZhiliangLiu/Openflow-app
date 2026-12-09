# 宿主工具是静态列表，内置工具没有按会话作用域注册

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/index.ts` 按会话种类注册工具：`report` 只在子会话，计划与目标工具只在主会话，`manageAutomation` 只在主会话且不是定时运行，团队通讯与 `subAgent` 在所有非命令运行里；宿主工具每次运行按工作区重新创建。模块规格的[运行装配与工具作用域](../../docs/migration/modules/agent.md#run-assembly-and-tool-scopes)把它写成 `ToolProvider` 端口加作用域表。

## 当前缺口

- `AgentDependencies` 持有静态的 `tools: Vec<Arc<dyn Tool>>`，没有 `ToolProvider`、`ToolRequest` 与 `ToolScope`，不同工作区或运行不能得到不同工具。
- `crates/agent/src/runtime.rs` 的 `run_tools` 对所有运行统一注册计划、目标、`subAgent` 与 `report`，不区分主会话、子会话和定时运行；子会话也能调用计划与目标工具，主会话也能看到 `report`。
- 计划模式的只读限制只在 `execute_one_tool` 检查，包装其他能力的工具（`subAgent`）看不到 `ToolContext` 里的计划状态。
- 显式压缩、目标启动与自动化命令在子会话没有统一拒绝。

## 影响

没有按作用域注册意味着子 Agent 可能自行制定计划、改目标或收到不属于它的上报入口；宿主无法按工作区限定工具，`app` 只能在启动时一次性决定全局工具表。

## 建议下一步

1. [AG-1](../../docs/migration/tasks/remediation.md#ag-1) 在契约中增加 `ToolProvider`、`ToolRequest`、`ToolScope`、`ToolContext::plan_active`，以 `tool_provider` 取代 `AgentDependencies::tools`。
2. [AG-7](../../docs/migration/tasks/remediation.md#ag-7) 实现按作用域注册与子会话命令拒绝，计划模式限制在调度入口统一执行并由子运行继承。
3. `app` 实现 `ToolProvider`，把 `connectors` 的工具目录与自有工具汇总。
4. 收口条件：`cargo test -p agent --locked --test lifecycle tool_scope` 通过，断言四种作用域的内置工具集合与规格表一致。

## 相关

- [agent 模块规格](../../docs/migration/modules/agent.md)
- [agent 施工单](../../docs/migration/tasks/agent.md)
- [修复施工单 AG-1](../../docs/migration/tasks/remediation.md#ag-1)
- [修复施工单 AG-7](../../docs/migration/tasks/remediation.md#ag-7)
