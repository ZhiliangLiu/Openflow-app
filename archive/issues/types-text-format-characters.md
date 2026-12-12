# ExternalMessage and error parameter text keep bidirectional controls and invisible format characters

Module: types

## Background

Text values in `ExternalMessage` and `AppError::params` come from external systems and are displayed next to localized sentences. The module specification requires removing `Cc`, line and paragraph separators, bidirectional controls, zero-width and invisible format characters and tag characters; see [text sanitization](../../docs/architecture/modules/types.md#text-sanitization). The old version had no such sanitization (`master:apps/server/src/lib/responseFormat.ts` passed messages straight to the interface).

## Current gap

- `ExternalMessage::new` in `crates/types/src/error.rs` filters only with `char::is_control()`, preserving characters such as U+202E, U+200B, U+FEFF and U+2028.
- Parameter `Text` values (`insert_param`) are only truncated, not sanitized, so newlines and control characters are also preserved.
- Deserializing old checkpoints takes the same path, so it does not sanitize either.

## Impact

Text returned by an external provider or script can reverse display order, hide content or masquerade as another piece of text in an error message.

## Suggested next steps

1. TYP-2: add a sanitization function in `error.rs`, shared by `ExternalMessage::new` and `insert_param`, sanitizing before truncating.
2. Update unit tests and add a deserialization sanitization test in `crates/types/tests/types.rs`.
3. Closing condition: `cargo test -p types --locked` passes, and the new tests cover every character category in the specification table.

## Related

- [types module specification › text sanitization](../../docs/architecture/modules/types.md#text-sanitization)
- [types work order](../../docs/migration/tasks/types.md)
- Fix task: [TYP-2](../../docs/migration/tasks/remediation.md#typ-2)
- [Error implementation](../../crates/types/src/error.rs)
