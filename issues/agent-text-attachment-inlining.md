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

1. 在 `crates/agent/src/contracts.rs` 为附件增加受控的文本正文承载方式，或在 `app` 的发送流程中读取正文后以独立上下文块传入。
2. 在 `append_user`/`build_context` 中按旧版上限校验并解码文本；超限返回 `agent.invalid_command` 或附件错误码。
3. 保留非文本附件的路径语义，不把所有文件读入内存。
4. 用固定编码、BOM、超限和无效 UTF-8 夹具覆盖；收口条件为 `cargo test -p agent --locked attachment` 通过，并断言请求中的文本块与旧版正文一致。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- `master:apps/server/src/agent/runtime/index.ts`
- `crates/agent/src/contracts.rs`
