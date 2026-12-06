# 运行准备阶段缺少会话命名、思考档语义、技能命令与资源优先级

模块：agent

## 来龙去脉

旧版运行准备阶段做了几件事（`master:apps/server/src/agent/runtime/index.ts`、`model.ts`、`resources.ts`）：首条消息满足条件时持久化会话名；校验思考档并处理 `off`/未指定；对没有消息的分支返回"暂无可压缩的上下文"；把 `/skill:<名>` 展开成技能块；只读取工作区根目录的 `AGENTS.md`；以设置 `agentSystemPrompt` 作为默认系统提示词。规格的[会话命名与思考档](../docs/migration/modules/agent.md#会话命名与思考档)和[提及、附件与技能命令](../docs/migration/modules/agent.md#提及附件与技能命令)写明了原生版规则。

## 当前缺口

- `crates/agent` 只在重命名命令里写 `session_info`，首条消息不会持久化名称；`SessionSummary` 靠 `summary_name` 即时推导。
- 没有思考档校验：`off` 不归一，模型不支持的档位不会返回 `agent.unsupported_reasoning_effort`，未指定时也不写 `openflowReasoning: null`。
- 显式压缩在没有消息的分支上不会返回 `agent.nothing_to_compact`；`/skill:` 命令不展开，`SkillEntry` 没有 `display_name`。
- `HostEnvironment` 与 `PromptResources` 的优先级没有写进契约；工作区根目录 `AGENTS.md` 的读取规则（只读根目录、缺失按空、读取失败报错）没有在 `SkillCatalog` 契约里约定。

## 影响

首条消息带附件或技能的会话在历史面板里没有稳定名称；不支持的思考档会被供应商拒绝而不是在发送前给出明确提示；技能命令被当成普通文本。

## 建议下一步

1. [AG-1](../docs/migration/tasks/remediation.md#ag-1) 增加错误码、`SkillEntry::display_name` 与优先级契约；[AG-7](../docs/migration/tasks/remediation.md#ag-7) 实现自动命名、思考档校验与空分支压缩错误；[AG-6](../docs/migration/tasks/remediation.md#ag-6) 实现 `/skill:` 展开与资源优先级。
2. `app` 的 `SkillCatalog` 按规格读取工作区根目录 `AGENTS.md`，把设置 `agentSystemPrompt` 放进 `HostEnvironment`。
3. 收口条件：`cargo test -p agent --locked --test lifecycle naming` 与 `cargo test -p agent --locked --test context skill` 通过，覆盖四种自动命名触发、60 字符截断、`off` 归一、不支持档位、空分支压缩和技能展开。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-1](../docs/migration/tasks/remediation.md#ag-1)
- [修复施工单 AG-6](../docs/migration/tasks/remediation.md#ag-6)
- [修复施工单 AG-7](../docs/migration/tasks/remediation.md#ag-7)
