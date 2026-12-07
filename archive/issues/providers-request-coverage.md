# 文本与媒体请求缺少旧版的字段、上限与错误细节

模块：providers

## 来龙去脉

旧版媒体请求支持 `mode` 数组、`referenceOrder` 与提示词里的 `{{ref N}}` 标记，并限定提示词 100 000 字符、每类引用 64 个、时长不超过 3600 秒（`master:apps/server/src/utils/media/schemas.ts`）；文本路径会剥离工具 schema 中的 `$defs`，单次文本生成路径有消息、工具与请求体上限（`utils/ai/index.ts`、`routes/ai/generate.ts`）。模块规格的契约部分已写入这些字段、上限和 `RequestTooLarge` 的细节。

## 当前缺口

`crates/providers/src/contracts.rs` 与文本、媒体实现缺少：

- `VideoRequest.mode` 仍是 `Option<String>`，不能表达 `imageReference:N` 数组；没有 `reference_order` 与 `{{ref N}}` 校验；
- 提示词、引用个数、时长与 ID 格式的上限没有统一校验；
- `MessageBlock` 没有视频块与文档块，`agent` 无法把视频附件和文档交给协议层；
- `ProviderError::RequestTooLarge` 只有 `size` 与 `limit` 两个字段，不说明超出的是请求体还是图片总量，也没有图片索引，上游 413 没有映射到它；
- 文本请求没有剥离 `$defs`/`definitions`；没有 `TextRequestLimits::node_generation()` 与 `validate_limits`。

## 影响

旧项目里使用多参考视频的节点无法提交；用户看到"请求过大"却不知道该减哪一部分；带 `$defs` 的工具 schema 会被部分供应商拒绝；非 agent 文本路径缺少旧版的输入保护。

## 建议下一步

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) 增加 `VideoMode`、`ReferenceSlot`、`MessageBlock::Video` 与 `MessageBlock::Document`、`RequestTooLarge` 新字段、`TextRequestLimits`。
2. [PRV-3](../../docs/migration/tasks/remediation.md#prv-3) 实现文本侧的 schema 剥离、上限校验、413 映射和视频/文档块序列化；[PRV-5](../../docs/migration/tasks/remediation.md#prv-5) 让内置适配器处理新的 `mode` 与 `reference_order`。
3. 收口条件：`cargo test -p providers --locked --test text_protocols --test text_config --test builtin_adapter` 通过，其中包含每项字段与上限的用例。

## 相关

- [providers 模块规格](../../docs/migration/modules/providers.md)
- [providers 施工单](../../docs/migration/tasks/providers.md)
- [修复施工单 PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [修复施工单 PRV-3](../../docs/migration/tasks/remediation.md#prv-3)
- [修复施工单 PRV-5](../../docs/migration/tasks/remediation.md#prv-5)
