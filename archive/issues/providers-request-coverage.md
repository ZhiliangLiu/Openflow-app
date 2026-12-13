# Text and media requests lack the old version's fields, limits and error details

Module: providers

## Background

Old media requests supported a `mode` array, `referenceOrder` and `{{ref N}}` markers in prompts, and limited prompts to 100 000 characters, each reference type to 64, and duration to no more than 3600 seconds (`master:apps/server/src/utils/media/schemas.ts`); the text path stripped `$defs` from tool schemas, and a single text generation path had message, tool and request body limits (`utils/ai/index.ts`, `routes/ai/generate.ts`). The contract section of the module specification already writes these fields, limits and `RequestTooLarge` details.

## Current gap

`crates/providers/src/contracts.rs` and the text and media implementations lack:

- `VideoRequest.mode` is still `Option<String>` and cannot express an `imageReference:N` array; there is no `reference_order` or `{{ref N}}` validation;
- Limits on prompt, reference count, duration and ID format are not validated uniformly;
- `MessageBlock` has no video block or document block, so `agent` cannot hand video attachments and documents to the protocol layer;
- `ProviderError::RequestTooLarge` has only `size` and `limit`, does not say whether the request body or the total image size was exceeded, has no image index, and upstream 413 is not mapped to it;
- Text requests do not strip `$defs`/`definitions`; there is no `TextRequestLimits::node_generation()` or `validate_limits`.

## Impact

Nodes in legacy projects that use multi-reference video cannot submit; users see "request too large" without knowing which part to reduce; tool schemas containing `$defs` are rejected by some providers; non-agent text paths lack the old version's input protection.

## Suggested next steps

1. [PRV-1](../../docs/migration/tasks/remediation.md#prv-1) adds `VideoMode`, `ReferenceSlot`, `MessageBlock::Video` and `MessageBlock::Document`, the new `RequestTooLarge` fields, and `TextRequestLimits`.
2. [PRV-3](../../docs/migration/tasks/remediation.md#prv-3) implements schema stripping, limit validation, 413 mapping and video/document block serialization on the text side; [PRV-5](../../docs/migration/tasks/remediation.md#prv-5) makes built-in adapters handle the new `mode` and `reference_order`.
3. Closing condition: `cargo test -p providers --locked --test integration -- text_protocols:: text_config:: builtin_adapter::` passes, including cases for each field and limit.

## Related

- [providers module specification](../../docs/architecture/modules/providers.md)
- [providers work order](../../docs/migration/tasks/providers.md)
- [remediation work order PRV-1](../../docs/migration/tasks/remediation.md#prv-1)
- [remediation work order PRV-3](../../docs/migration/tasks/remediation.md#prv-3)
- [remediation work order PRV-5](../../docs/migration/tasks/remediation.md#prv-5)
