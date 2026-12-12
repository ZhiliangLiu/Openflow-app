# scene task sheet

## 1. Overview

`scene` provides panorama, lighting and multi-angle previews, and outputs CPU RGBA8 plus panorama capture PNGs. It is connected through [app U15](app.md#u15-offscreen-scene-preview-and-framing) to [UI-25a](ui.md#ui-25a-panorama-lighting-and-multi-angle-offscreen-preview). Full behavior is in the [scene spec](../../architecture/modules/scene.md).

## 2. Implementer rules

Implement in a separate `rust` worktree under the file ownership below. Code has no comments; production code has no `unwrap`, `panic!` or `unsafe`; the crate builds each time an item is complete. Use only the dependencies in the S1 list. Record real-GPU test results and automated results separately. Review the diff with the `code-review-skill`.

## 3. Dependencies and parallelism

The S1 shared contracts land first. S2 implements the device and readback, and S3 implements the renderers and capture after S2 lands. Version lockfile changes for this crate land serially with other crates' dependency changes.

## 4. File ownership

| File | Task |
|---|---|
| `crates/scene/Cargo.toml`, `Cargo.lock`, `crates/scene/src/{scene,contracts,parameters}.rs`, `crates/scene/tests/parameters.rs`, `crates/scene/tests/fixtures/parameters.json` | S1 |
| `crates/scene/src/device.rs` | S2; S1 only pre-creates an empty module and a compilable entry point |
| `crates/scene/src/renderers.rs`, `crates/scene/assets/{panorama,lighting,multi_angle}.wgsl`, `crates/scene/tests/{render,capture}.rs`, `crates/scene/tests/fixtures/{asymmetric-panorama,lighting-reference,multi-angle-reference}.png` | S3; S1 only pre-creates renderer stubs |

## 5. Data flow

Authorized source image bytes and legacy parameters → renderers → bounded offscreen requests → CPU RGBA8; capture encodes the readback into PNGs in legacy order and returns them in a single call. Writing to disk and node commands belong to `app`.

## 6. Tasks

### S1 Parameters and contracts

- **Purpose** Pin down cross-module types and legacy parameters so `app` and `ui` do not interpret angles, sizes or settings fields on their own.
- **Prerequisites** Read `getPanoramaViews`, `readLightingSettings`, `readMultiAngleSettings` and the preset and prompt-building functions in `master:packages/nodes/imageNode/src/{imagePanorama.ts,imageLighting.ts,imageMultiAngle.ts}`.
- **Files** Modify the manifest, crate root and contracts listed in §4; create `parameters.rs`, `device.rs` and `renderers.rs`. Create the parameter integration tests and the parameter fixture.
- **Interfaces** Implement the parameter, construction and validation methods of the [scene contracts](../../architecture/modules/scene.md#public-interface). Device and rendering stubs return `scene.gpu_unavailable`; renderer public types and signatures sit in the files that own them and are re-exported by `contracts.rs`.
- **Steps**
  1. Declare `wgpu = "=30.0.2"`, `image = "=0.25.10"` and the workspace `serde`, `serde_json` in the lockfile; declare `glam = "=0.34.3"`. Enable only the formats decoding needs plus wgpu's native backends and WGSL. Update the lockfile with a targeted resolution.
  2. Record legacy geometry, normalization, preset and prompt results as sanitized fixtures; test defaults and the fallback for an invalid single field.
  3. Implement the `PreviewSize::new` and `PreviewFrame::from_rgba8` checks in `contracts.rs`; zero dimensions, a product over the limit and a mismatched byte length return `scene.invalid_size`.
- **Cautions and pitfalls** Never let coefficients or angle units drift from the legacy version. Prompts are model input and do not go through UI localization.
- **Logging** Pure computation writes no logs.
- **i18n** Public errors use `scene.*` and are mapped by the UI.
- **Tests** `parameters.rs` verifies fixtures, presets, sizes and error branches.
- **Done criteria** `cargo build -p scene --locked` and `cargo test -p scene --test parameters --locked` both exit 0.

### S2 Standalone device and bounded asynchronous readback

- **Purpose** Establish a CPU frame path that does not block the UI, so slow consumers, cancellation and device problems do not accumulate staging resources.
- **Prerequisites** S1's `PreviewSize`, `PreviewFrame` and scene error type.
- **Files** Modify `crates/scene/src/device.rs` and test the private readback interface in the same file; the public rendering integration tests are implemented by S3.
- **Interfaces** Implement `SceneContext::new`. Within `device.rs`, provide `SceneContext::readback(&self, target: &wgpu::Texture, size: PreviewSize, cancel: CancellationToken) -> impl Future<Output = Result<PreviewFrame, SceneError>>`; the target is created by the same device and is a single-sample RGBA8 target.
- **Steps**
  1. Create the adapter and device on a background thread. Maintain the two rental slots and the 32 MiB total staging limit from the [readback spec](../../architecture/modules/scene.md#device-and-preview-readback).
  2. Manage GPU polling and the map completion callback. Align row strides to 256 bytes and copy into tight frames.
  3. Cancellation ends the wait first, then releases the corresponding rental slot after the callback completes. Both the device-lost and cancellation paths close their pending result channels.
- **Cautions and pitfalls** BGRA conversion is done by the UI; the GPU returns RGBA. Never reuse a buffer the GPU is writing after cancellation.
- **Logging** Record the device backend and readback duration; failures report only the stable code and never record pixels.
- **i18n** `scene.gpu_unavailable` and `scene.preview_busy` map to unavailable and merge-and-retry respectively.
- **Tests** Verify stripping of a 65-pixel-wide padding, slot saturation, resource return after cancellation, color channel order and adapter unavailability. The pool and row tests that need no GPU are regular tests; the real readback is an ignored case named `gpu_readback`.
- **Done criteria** `cargo test -p scene --lib --locked device::tests` passes; with a software adapter or GPU available, run `cargo test -p scene --lib --locked gpu_readback -- --ignored` and record the backend.

### S3 Offscreen rendering and capture

- **Purpose** Deliver real panoramas, lighting and multi-angle previews, plus panorama capture results that can be written to a canvas.
- **Prerequisites** S2; check `master:packages/nodes/imageNode/src/components/{imagePanoramaPreview.vue,imageLightingStage.vue,imageMultiAngleStage.vue}`, and `usePanoramaCapture` and the legacy `capture` in `master:packages/nodes/imageNode/src/usePanoramaCapture.ts`.
- **Files** Modify `crates/scene/src/renderers.rs`; create the WGSL, render and capture tests and image fixtures from §4.
- **Interfaces** Fill in `PanoramaRenderer`, `LightingRenderer` and `MultiAngleRenderer`, keeping S1's signatures and `PanoramaLayout`.
- **Steps**
  1. Reject oversized image headers, then decode the authorized source; replace the panorama texture only after success.
  2. Implement spherical and cylindrical sampling, reference subject with two lights, and subject with three camera geometries respectively. The offscreen color target shares the device with readback.
  3. Render capture PNGs one by one in legacy order, test the single, the separate and the composite layouts, and discard everything not yet delivered on cancellation or overflow.
- **Cautions and pitfalls** Preview size limits apply only to GPU output. Large grids are stitched on the CPU and never submitted as a large texture; separate exports do not keep all decoded pixels.
- **Logging** At debug level, record the renderer, capture count and duration; errors record only stable codes.
- **i18n** Shader, image and encoding errors are localized by the UI.
- **Tests** Color channel, geometry and grid size tests that need no GPU run normally; the fixed-viewpoint pixel comparison runs as an ignored case named `gpu_render`.
- **Done criteria** `cargo test -p scene --locked` passes; with a software adapter or GPU available, run `cargo test -p scene --test render --locked gpu_render -- --ignored` and record the backend.

## 7. Final acceptance

Run `cargo fmt --check`, `cargo build -p scene --locked`, `cargo clippy -p scene --all-targets --locked -- --deny warnings`, `cargo test -p scene --locked`, `cargo metadata --locked --no-deps --format-version 1` and `git diff --check`; all exit 0. Check that the only internal direct dependencies are `types` and `logging`. S1 proves legacy settings compatibility, S2 proves limits, cancellation and failure paths, and S3 proves the output format. Record the platform, backend and readback results with the S2/S3 real-device cases and the [UI real-window performance acceptance](../../../issues/ui-real-window-performance.md).
