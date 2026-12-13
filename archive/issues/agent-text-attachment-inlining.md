# Plain-text attachment bodies do not enter the context

Module: agent

## Background

In the old version, `master:apps/server/src/agent/runtime/index.ts` reads `text/plain` attachments when sending a message: the file must be non-empty and no larger than 400,000 bytes, and the decoded body must be no larger than 100,000 characters; the body is added to the current turn's context, and an over-limit input is rejected outright. Other attachments keep only name, path and MIME type, and the model reads them on demand.

Today `UserMessage::attachments` has only `name`, `path` and `mime_type`, and `build_context` serializes the attachment list into a JSON footnote; it does not read text files or validate body length.

## Current gap

- A plain-text attachment body does not automatically enter the model context; the model must make an extra `read` call to see the content.
- The old version's 400,000-byte/100,000-character limits and encoding error handling are missing.
- Attachment content may be read repeatedly, and over-limit input cannot be rejected at send time as in the old version.

## Impact

When a user sends a plain-text attachment, they expect the model to answer directly from the body; today the model may see only the path and ignore the content. Over-long text is not rejected at send time, which may inflate the context or make the tool read fail.

## Suggested next steps

1. In [AG-6](../../docs/migration/tasks/remediation.md#ag-6), follow the specification's [mentions, attachments and skill commands](../../docs/architecture/modules/agent.md#mentions-attachments-and-skill-commands): `app` reads the `text/plain` attachment body (no larger than 400,000 bytes, no larger than 100,000 characters after decoding, strips the BOM, rejects invalid UTF-8) and hands it to `agent` with the attachment; over-limit input is rejected at send time rather than truncated.
2. Add a controlled `content` carrier field to `Attachment`, and have `build_context` put it into the attachment JSON as `content`; non-text attachments keep only a path.
3. Cover fixed encodings, BOM, over-limit and invalid UTF-8 fixtures.
4. Closing condition: `cargo test -p agent --locked --test integration context::` passes and asserts that the text block in the request matches the old version's body.

## Related

- [agent module specification](../../docs/architecture/modules/agent.md)
- [agent work order](../../docs/migration/tasks/agent.md)
- [remediation work order AG-6](../../docs/migration/tasks/remediation.md#ag-6)
- `master:apps/server/src/agent/runtime/index.ts`
- `crates/agent/src/contracts.rs`
