# 纯文本附件正文没有进入上下文

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/index.ts` 在发送消息时读取 `text/plain` 附件：文件必须非空且不超过 400000 字节，解码后正文不超过 100000 字符；正文加入本轮上下文，超限直接拒绝。其他附件只保留名称、路径和 MIME，由模型按需读取。

当前 `UserMessage::attachments` 只有 `name`、`path` 和 `mime_type`，`build_context` 把附件列表序列化为 JSON 注脚；没有读取文本文件，也没有正文长度校验。

## 当前缺口

- 纯文本附件正文不会自动进入模型上下文，模型必须额外调用 `read` 才能看到内容。
- 没有旧版的 400000 字节/100000 字符上限和编码错误处理。
- 附件内容可能被重复读取，且无法按旧版在发送阶段拒绝超限输入。

## 影响

用户发送纯文本附件时期望模型直接基于正文回答；当前模型可能只看到路径而忽略内容。超长文本没有在发送阶段拒绝，可能造成上下文膨胀或工具读取失败。

## 建议下一步

1. 在 [AG-6](../docs/migration/tasks/remediation.md#ag-6) 按规格的[提及、附件与技能命令](../docs/migration/modules/agent.md#提及附件与技能命令)：`app` 读取 `text/plain` 附件正文（不超过 400 000 字节、解码后不超过 100 000 字符、去除 BOM、拒绝非法 UTF-8），随附件交给 `agent`；超限在发送阶段拒绝而不截断。
2. 为 `Attachment` 增加受控的 `content` 承载字段，`build_context` 把它放进附件 JSON 的 `content`；非文本附件保持只有路径。
3. 用固定编码、BOM、超限和无效 UTF-8 夹具覆盖。
4. 收口条件：`cargo test -p agent --locked --test context` 通过，并断言请求中的文本块与旧版正文一致。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-6](../docs/migration/tasks/remediation.md#ag-6)
- `master:apps/server/src/agent/runtime/index.ts`
- `crates/agent/src/contracts.rs`
