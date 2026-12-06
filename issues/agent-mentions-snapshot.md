# 提及没有校验与快照，视频附件没有请求投影

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/mentions.ts` 校验提及的结构、类型与值、正文里的 `{{mention:<id>}}` 标记，并把媒体与素材类提及复制到工作区 `assets/chat/` 后写入快照；视频附件与视频提及在请求时被加载为视频输入（`master:apps/server/src/agent/runtime/index.ts`）。模块规格的[提及、附件与技能命令](../docs/migration/modules/agent.md#提及附件与技能命令)规定了原生版。

## 当前缺口

`crates/agent` 的 `apply_mentions` 只把标记替换成 `@标签`，没有校验（UUID、来源、`dataType` 与值的匹配、深度与长度上限、数量上限、标记与列表一一对应），没有快照复制与失败清理，`AttachmentStore` 没有 `snapshot_media`；`providers::MessageBlock` 没有视频块，`build_context` 也不会把视频附件或视频提及投影为视频输入。

## 影响

失效或伪造的提及会进入模型上下文；媒体提及引用的文件被改动或删除后，历史会话里的引用失效；视频附件只剩路径，模型无法看到画面。

## 建议下一步

1. [AG-1](../docs/migration/tasks/remediation.md#ag-1) 增加 `AttachmentStore::snapshot_media`、`MentionMedia` 与 `agent.mention_invalid`；`providers` 的视频与文档块由 [PRV-1](../docs/migration/tasks/remediation.md#prv-1) 提供。
2. [AG-6](../docs/migration/tasks/remediation.md#ag-6) 实现 `mentions.rs` 的校验与快照、`context.rs` 的视频投影；`app` 实现 `snapshot_media`（非空且不超过 100 MB、复制后复核、失败清理本次副本）。
3. 收口条件：`cargo test -p agent --locked --test context mention` 通过，覆盖规格列出的每条校验规则、快照复制与清理、视频块与不支持视频时的说明文本。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-1](../docs/migration/tasks/remediation.md#ag-1)
- [修复施工单 AG-6](../docs/migration/tasks/remediation.md#ag-6)
- [修复施工单 PRV-1](../docs/migration/tasks/remediation.md#prv-1)
- [providers 模块规格](../docs/migration/modules/providers.md)
