# 损坏会话只返回只读摘要，没有可确认条目的部分历史

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/sessions.ts` 在删除和分支时使用严格 JSONL 校验，拒绝损坏行；`SessionManager` 的容错读取会跳过破损行。模块规格要求“展示损坏文件时只用可确认的条目”，同时不能据容错解析证明可以重写。

当前 `crates/agent/src/session.rs` 的 `SessionDocument::parse` 遇到无效 JSON、重复 ID、父节点缺失或非字符串时间戳时直接返回 `agent.session_invalid`。`crates/agent/src/runtime.rs` 的 `list_sessions` 只在 `SessionStore::load` 本身失败时生成只读摘要；`load` 成功但内容无法解析时，对 `SessionDocument::parse` 的 `?` 会让整个列表返回错误，一个损坏文件就使整个工作区的历史面板失败。

## 当前缺口

- 一个内容损坏的文件使 `list_sessions` 整体失败，而不是只让该文件显示为只读。
- 解析失败时没有构建只读的部分历史，用户无法查看损坏前的对话；`open_session` 失败，UI 没有可投影的 `SessionSnapshot`。
- 读失败时只读摘要的会话 ID 取自文件名，文件名不是合法 ID 时同样使整个列表失败。
- 重写保护已具备：解析失败时不会写回；但缺少“确认条目”模型。

## 影响

会话文件一行损坏时，用户无法从应用内查看已有对话内容；只能从磁盘复制或手工修复。损坏文件不会丢失，但可用性下降。

## 建议下一步

1. 在 [AG-4](../../docs/migration/tasks/remediation.md#ag-4) 给 `SessionDocument` 增加只读的部分解析：按行收集结构可确认的前缀条目，遇到首个无法确认的行即停止，保留原始字节与错误位置。
2. `list_sessions` 对单个坏文件不再失败，给出带可确认 header 信息的只读条目；[AG-7](../../docs/migration/tasks/remediation.md#ag-7) 让 `open_session` 对只读文档返回句柄，快照只投影确认条目，所有写命令返回 `agent.session_invalid`，原文件字节不变。
3. 用截断行、坏 JSON、重复 ID、未来版本和重复父节点夹具覆盖，同时包含一个坏文件和多个好文件的目录。
4. 收口条件：`cargo test -p agent --locked --test session_files` 通过，断言列表仍返回全部好文件、坏文件为只读条目、原文件字节不变。

## 相关

- [agent 模块规格](../../docs/migration/modules/agent.md)
- [agent 施工单](../../docs/migration/tasks/agent.md)
- [修复施工单 AG-4](../../docs/migration/tasks/remediation.md#ag-4)
- [修复施工单 AG-7](../../docs/migration/tasks/remediation.md#ag-7)
- `master:apps/server/src/agent/runtime/sessions.ts`
- `crates/agent/src/session.rs`
