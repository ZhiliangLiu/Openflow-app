# External image references and offload records have no write path

Module: agent

## Background

In the old version, `saveAgentImage` in `master:apps/server/src/agent/runtime/imageAttachments.ts` saves the original image, generates a 2048-long-edge send version, maintains the cache and writes `openflowImageAttachment`; when the request budget is insufficient, `master:apps/server/src/agent/runtime/requests.ts` writes `openflowImageOffload` and records the hashes of thinking blocks that must be discarded.

Today `crates/agent` already reads and builds image blocks through `AttachmentStore::publish`/`read`, and `build_context` reads both kinds of record; but `runtime.rs` and `session.rs` do not write `openflowImageAttachment` when a new image is produced, and do not write `openflowImageOffload` when the budget is insufficient.

## Current gap

- `persist_tool_result` only publishes the image as a text placeholder with a reference, and does not append an `openflowImageAttachment` custom record.
- There is no offload path when the request budget is insufficient, and no record of offloaded image IDs and thinking-block hashes.
- When a session is reopened, image references that were not persisted cannot be restored, and offload decisions cannot persist across requests.
- The host `AttachmentStore` owns the image cache and the original/send-version relationship, but the agent does not write the returned reference back into history.

## Impact

Sessions containing tool images or user images may reload duplicates, be billed twice or lose image content after reopening; requests over budget will not reliably omit images and may again exceed the context or request-body limit. If thinking-block invalidation information is lost, signed reasoning data may be sent back incorrectly.

## Suggested next steps

1. In [AG-6](../../docs/migration/tasks/remediation.md#ag-6), append the `ImageReference` returned by `AttachmentStore::publish` in `persist_tool_result` (which after the split lives in `crates/agent/src/attachments.rs`) as `openflowImageAttachment`.
2. Follow the image budget rules in the specification: when a request exceeds the budget, offload starting from the oldest image block, append `openflowImageOffload { images, thinking }` before rebuilding the request, rebuild at most 4 times for the same request, and still return `agent.context_overflow` if the budget is still exceeded.
3. Make the thinking hashes in `openflowImageOffload` match the assistant message content hashes, and keep filtering them in `build_context`.
4. Cover first save, cache reuse, budget offload, rebuild limit, reopen recovery, hash mismatch and out-of-range references with an in-memory attachment port and a scripted model.
5. Closing condition: `cargo test -p agent --locked --test integration context::` passes, and references are identical before and after reopening.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-6](../../docs/migration/tasks/remediation.md#ag-6)
- `master:apps/server/src/agent/runtime/imageAttachments.ts`
- `master:apps/server/src/agent/runtime/requests.ts`
- `crates/agent/src/runtime.rs`
