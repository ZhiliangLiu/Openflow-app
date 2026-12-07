# 团队定义、subAgent 参数与工具中间进度与旧版不一致

模块：agent

## 来龙去脉

旧版 `team.json` 包含入口成员、每个成员的 `delegates`、`tools`、`skills`、`knowledge`，以及团队私有工具和 `teamResources`、`delegate`、`requestInput` 三个成员工具（`master:apps/server/src/agent/teams/index.ts`）；`subAgent` 工具的参数是 `tasks[]`，每项含 `name`、`task`、可选 `team`、`taskId`、`contextId`，远程 A2A 团队由 `teams/remote.ts` 调用；工具执行期间通过 `onUpdate` 发出中间结果并返回 `details` 与累计 `usage`。模块规格的[团队与子 Agent](../docs/migration/modules/agent.md#团队与子-agent)把子 Agent 改为复制的 multi-agent v2 工具，`spawn_agent` 带 `team`、`taskId`、`contextId`，团队成员映射为 Agent 角色。

## 当前缺口

- `TeamMember` 只有 `file`、`name`、`task`、模型三项与 `knowledge`，`TeamDefinition` 没有入口、委派关系、成员工具与技能、团队私有工具和资源范围；`TeamCatalog` 没有 `list` 与资源写入。
- `crates/agent/src/runtime.rs` 的 `SubAgentTool` 参数是单个 `{name, task}`（`task` 上限 8000），没有 `team`、`taskId`、`contextId`，也不是 multi-agent v2 的 `spawn_agent`。
- 没有 `delegate`、`teamResources`、`requestInput` 成员工具，也没有远程团队端口。
- `ToolOutput` 只有 `content` 与 `failed`，没有 `details`、`usage`，`ToolContext` 没有 `progress`，所以子 Agent 的进展不能作为中间结果发出，用量也不能归并。

## 影响

团队只能当成一次性的单任务子 Agent 使用；旧团队文件里的成员分工、私有资料和远程团队不可用，并行委派、进展显示与用量统计缺失。

## 建议下一步

1. [AG-1](../docs/migration/tasks/remediation.md#ag-1) 扩展 `TeamDefinition`、`TeamSummary`、`TeamCatalog::{list, write_resource}`、`RemoteTeamPort`、`ToolUpdate`、`ToolOutput::{details, usage}` 与 `ToolContext::progress`。
2. 按 [agent 施工单](../docs/migration/tasks/agent.md)的 AGX-10 实现 `spawn_agent` 的 `team` 参数、团队成员到 Agent 角色的映射、成员工具、本地团队运行、远程团队续接与进展/用量归并。
3. `app` 适配 `TeamCatalog`（读写团队文件）与 `RemoteTeamPort`（经 `connectors` 的 A2A）。
4. 收口条件：`cargo test -p agent --locked --test team` 通过，使用 `storyboardTeam` 的 `team.json` 夹具覆盖入口委派、授权范围外的资料访问被拒、远程团队 `inputRequired` 续接和用量归并。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-1](../docs/migration/tasks/remediation.md#ag-1)
- [agent-team-peer-messaging](agent-team-peer-messaging.md)
- [connectors 模块规格](../docs/migration/modules/connectors.md)
