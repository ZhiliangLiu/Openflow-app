# 外置图片引用与卸载记录没有写入路径

模块：agent

## 来龙去脉

旧版 `master:apps/server/src/agent/runtime/imageAttachments.ts` 的 `saveAgentImage` 会保存原图、生成 2048 边长发送版、维护缓存，并写入 `openflowImageAttachment`；请求预算不足时在 `master:apps/server/src/agent/runtime/requests.ts` 写入 `openflowImageOffload`，同时记录需要丢弃的思考块哈希。

当前 `crates/agent` 已通过 `AttachmentStore::publish`/`read` 读取和构造图片块，`build_context` 也读取这两类记录；但 `runtime.rs` 和 `session.rs` 没有在新图片产生时写入 `openflowImageAttachment`，也没有在预算不足时写 `openflowImageOffload`。

## 当前缺口

- `persist_tool_result` 只把图片发布成文本占位并附加引用，没有追加 `openflowImageAttachment` 自定义记录。
- 请求预算不足时没有卸载路径，也没有记录已卸载的图片 ID 和思考块哈希。
- 重新打开会话时，未落盘的图片引用无法恢复；已卸载决策无法跨请求保持。
- 图片缓存和原图/发送版关系由宿主 `AttachmentStore` 负责，但 agent 没有把返回的引用写回历史。

## 影响

包含工具图片或用户图片的会话在重开后可能重复加载、重复计费或失去图片内容；预算不足的请求不会稳定省略图片，可能再次超过上下文或请求体上限。思考块失效信息丢失后，带签名的推理数据可能被错误回传。

## 建议下一步

1. 在 [AG-6](../docs/migration/tasks/remediation.md#ag-6) 把 `persist_tool_result`（拆分后位于 `crates/agent/src/attachments.rs`）里 `AttachmentStore::publish` 返回的 `ImageReference` 追加为 `openflowImageAttachment`。
2. 按规格的图片预算规则：请求超出预算时从最旧的图片块开始卸载，先追加 `openflowImageOffload { images, thinking }` 再重建请求，同一次请求最多重建 4 次，仍超出返回 `agent.context_overflow`。
3. 让 `openflowImageOffload` 的思考哈希与 assistant 消息内容哈希一致，并在 `build_context` 中继续过滤。
4. 用内存附件端口和脚本模型覆盖首次保存、缓存复用、预算卸载、重建上限、重开恢复、哈希不符和越界引用。
5. 收口条件：`cargo test -p agent --locked --test context` 通过，且重开前后引用一致。

## 相关

- [agent 模块规格](../docs/migration/modules/agent.md)
- [agent 施工单](../docs/migration/tasks/agent.md)
- [修复施工单 AG-6](../docs/migration/tasks/remediation.md#ag-6)
- `master:apps/server/src/agent/runtime/imageAttachments.ts`
- `master:apps/server/src/agent/runtime/requests.ts`
- `crates/agent/src/runtime.rs`
