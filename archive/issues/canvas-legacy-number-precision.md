# After editing a legacy canvas, number literals may differ from the values read by old JavaScript

Module: canvas

## Background

`canvas` round-trips legacy canvas files in place. To avoid changing the number shape of `serde_json`'s `to_value` across the whole workspace, `crates/canvas/Cargo.toml` enables only `preserve_order`, not `arbitrary_precision`. The [canvas module specification](../../docs/architecture/modules/canvas.md#number-representation) defines the compatibility baseline as the values JavaScript reads: enable `float_roundtrip` so decimals round correctly per IEEE 754, integers beyond `u64` round to `f64`, `-0` is written as `-0.0`, overflow literals such as `1e400` make the whole file return a `Json` error, and `1e-400` becomes `0.0`.

## Current gap

- `Cargo.toml` does not enable `float_roundtrip`, so long decimals may differ by one bit from the values JavaScript reads after an edit.
- There are no fixtures and tests covering large integers, the `u64` boundary, integers beyond `u64`, 17-digit decimals, exponent forms, `-0`, `1e-400` and `1e400`, nor a test that "after editing an unrelated field, number fields match the specification table".
- It is not verified that `to_bytes` returns the original bytes for these literals when unedited.

## Impact

Coordinates, sizes or custom node data in a legacy canvas change precision or representation after a single edit, causing layout drift; overflow literals that are not rejected per the specification may be silently rewritten.

## Suggested next steps

1. In `crates/canvas/Cargo.toml`, add `float_roundtrip` for `serde_json`, and regress the whole workspace with `cargo test --workspace --locked` (features take effect uniformly in the same build); implementation per [CV-2](../../docs/migration/tasks/remediation.md#cv-2).
2. Add number fixtures and tests asserting every row of the specification table, including `1e400` returning `Json`.
3. Closing condition: `cargo test -p canvas --locked --test number_forms` passes; `cargo test --workspace --locked` has no regressions; assert values by cross-checking against Node's `JSON.parse` result for the same literal and record it in the PR description outside test comments.

## Related

- [canvas module specification](../../docs/architecture/modules/canvas.md#number-representation)
- [canvas work order](../../docs/migration/tasks/canvas.md)
- [remediation work order CV-2](../../docs/migration/tasks/remediation.md#cv-2)
- [canvas manifest](../../crates/canvas/Cargo.toml)
- [document.rs](../../crates/canvas/src/document.rs)
