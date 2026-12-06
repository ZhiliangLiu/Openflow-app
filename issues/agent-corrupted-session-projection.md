# 损坏会话只返回只读摘要，没有可确认条目的部分历史

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/sessions.ts` 在删除和分支时使用严格 JSONL 校验，拒绝损坏行；`SessionManager` 的容错读取会跳过破损行。模块规格要求“展示损坏文件时只用可确认的条目”，同时不能据容错解析证明可以重写。

当前 `crates/agent/src/session.rs` 的 `SessionDocument::parse` 遇到无效 JSON、重复 ID、父节点缺失或非字符串时间戳时直接返回 `agent.session_invalid`；`list_sessions` 对解析失败只生成只读摘要，无法打开或投影已确认的前缀条目。

## 当前缺口

- 解析失败时没有构建只读的部分历史，用户无法查看损坏前的对话。
- 列表可显示只读项，但 `open_session` 失败，UI 没有可投影的 `SessionSnapshot`。
- 重写保护已具备：解析失败时不会写回；但缺少“确认条目”模型。

## 影响

会话文件一行损坏时，用户无法从应用内查看已有对话内容；只能从磁盘复制或手工修复。损坏文件不会丢失，但可用性下降。

## 建议下一步

1. 在 `SessionDocument` 增加只读解析模式，按行收集结构可确认的前缀条目，遇到首个无法确认的行后停止；保留原始字节和错误位置。
2. 让 `open_session` 对只读文档返回句柄，快照只投影确认条目；所有 `apply`/`send` 继续返回 `agent.session_invalid`。
3. 列表中的只读摘要与打开后的快照使用同一会话 ID 和文件名。
4. 用截断行、坏 JSON、重复 ID、未来版本和重复父节点夹具覆盖；收口条件为 `cargo test -p agent --locked session` 通过，并断言原文件字节不变。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `master:apps/server/src/agent/runtime/sessions.ts`
- `crates/agent/src/session.rs`
