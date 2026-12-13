# wgpu stays on 30.x until GPUI moves to wgpu 31

Module: scene

## Background

wgpu 31 is released, but the GPUI renderer pulled in through `gpui-kit` depends on `gpui-pre-wgpu`, which requires `wgpu ^30.0.1` in both 0.3.15 and 0.3.16. `crates/scene` uses wgpu directly (`crates/scene/Cargo.toml`, workspace pin `wgpu = "=30.0.2"` in the root `Cargo.toml`). The dependency upgrade to `gpui-kit` 0.13 deliberately kept wgpu on the newest 30.x so that the dependency graph has a single wgpu.

## Current gap

`wgpu` cannot move to 31 without either GPUI publishing a release on wgpu 31, or `crates/scene` linking a second wgpu next to GPUI's.

## Impact

None for users today. A second wgpu would double GPU-stack compile time and binary size and make scene and GPUI GPU types incompatible, so forcing the upgrade is worse than waiting. wgpu 31 fixes and features are unavailable until then.

## Suggested next steps

1. When a new `gpui-kit` / `gpui-pre` release is published, check `gpui-pre-wgpu`'s wgpu requirement on crates.io.
2. Once it requires wgpu 31, upgrade `gpui-kit` and the workspace `wgpu` pin together and migrate `crates/scene` to the wgpu 31 API.
3. Closing condition: `cargo tree -d -e normal` shows one `wgpu` version, and `cargo test -p scene` plus the `ui_snapshot` scene routes pass.

## Related

- [scene module specification](../docs/architecture/modules/scene.md)
- [scene work order](../docs/migration/tasks/scene.md)
