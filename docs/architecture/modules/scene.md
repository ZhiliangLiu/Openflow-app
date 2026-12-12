# `scene`

> Priority: P3 (preview part of track C)　Owner agent: unassigned　Type: business crate　Location: `crates/scene/`

## Entry point in a semantic project

Panorama, lighting and multi-angle preview are provided by the image-gen Inspector. When a framing image is adopted, `app` writes the image to `media/imports/` and adds the corresponding address to the generation node's structured input. See [project model decision 17](project-model.md#key-decisions).

## Responsibilities

The **3D auxiliary preview** inside image nodes: it provides wgpu rendering and parameter models for the "panorama", "lighting" and "multi-angle" nodes, and outputs preview frames and framing images. It does not include Previz (the separate `previz` module).

- **Panorama preview and framing**: viewing panoramic images in spherical and cylindrical projections (`sphere`, `cylinder`); capturing 1, 4 or 12 views by yaw and pitch.
- **Lighting preview**: key light and rim light (azimuth, elevation, brightness, color), eight presets; a lighting indication on a reference model or plane.
- **Multi-angle preview**: camera azimuth, elevation, distance, focal length (standard 50, wide 24), and visualization of three cameras (overview, target, frustum).
- **Prompt parameters**: normalization of render-related settings, and generation of the prompt description for the image model from those settings.
- **Output**　After offscreen rendering, read back preview frames or encoded framing images; `app` hands them to the interface and the generation flow respectively.

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`. `master` uses three.js (`WebGLRenderer`, `OrbitControls`, `PerspectiveCamera`); `scene` uses wgpu.

| Path | Content | Keep | Discard |
|---|---|---|---|
| `packages/nodes/imageNode/src/imagePanorama.ts` | `PanoramaMode = "sphere" \| "cylinder"`; `getPanoramaViews(mode, count: 1\|4\|12, yaw, pitch)`: computes framing views; `buildPanoramaPrompt(mode)` | View calculation formulas and prompt text (prompts are for the model, not UI copy) | None |
| `packages/nodes/imageNode/src/usePanoramaCapture.ts`, `packages/nodes/imageNode/src/components/imagePanoramaPreview.vue` | `usePanoramaCapture`, `capture`: single image, separate export, combined grid and canvas placement | Each image a 1280 × 720 PNG, 2 × 2 or 4 × 3 grid; the canvas previews at 240 high, reserves 300 high and shifts the whole group down to avoid it (implemented by `app` and `canvas`) | Vue, WebGL |
| `.../imageLighting.ts` | `lightingPresets` (8: 柔曝胶片 (soft-exposure film), 冰蓝背光 (ice-blue backlight), 经典肖像 (classic portrait), 霓虹夜色 (neon night), 暮色暖调 (dusk warm tone), 暗影悬疑 (shadow suspense), 金色柔光 (golden soft light), 冷灰银幕 (cool-gray screen), each with an English `prompt` and `settings`); `lightingSchema` (`azimuth` normalized to -180..180, `elevation` clamped to -90..90, `brightness` 0..100, color `#rrggbb` defaulting to `#ffffff`, `rimLight`, `rimAzimuth` defaulting to -180, `rimElevation` defaulting to 20, `rimBrightness`, `rimColor`, `preset`, `smartMode`, `smartDesc`, `model`, `size`, `ratio`, with invalid values falling back to defaults); `getLightingPosition`, `getLightingDirection`, `buildLightingPrompt` | **All normalization and defaults** (these are what node data `data` stores), preset data, position and direction calculations, prompt generation | `zod` |
| `.../imageMultiAngle.ts` | `multiAnglePresets`, `multiAngleFocalLengths` (standard 50, wide 24), `multiAngleSchema`, `getMultiAngleShot(distance)`, `getMultiAngleCameraPosition`, `buildMultiAnglePrompt` | Same as above | Same as above |
| `.../components/imageLightingStage.vue` (442 lines), `imageMultiAngleStage.vue` (397), `imagePanoramaPreview.vue` (599), `imageLighting.vue`, `imageMultiAngle.vue`, `imagePanorama.vue` | three.js stage: lighting indication, three cameras and frustums, panorama sphere and cylinder (with a color-corrected offscreen target at 2× sampling), orbit controls (mouse drag, zoom); `devicePixelRatio` capped at 2; `unavailable` state (degraded when WebGL is absent) | Interaction feel (orbit control parameters), visual element inventory, degradation behavior | three.js code (rewritten in WGSL) |
| `.../materialNormals.ts` | Material normals: `NormalOptions { convention: openGl \| directX, strength }`; `predictNormals` (grayscale → model), `storeNormal`, `makeNormalPixels` | Convention and strength semantics (inference lives in `local-models`; pixel computation lives here or in `local-models`, see open questions) | None |
| Related previews in `packages/nodeShared/src/components/` | Shared preview components | Reference | Belongs to `ui` |

## Boundaries (what this module does not do)

- **No Previz** (`previz`, Bevy).
- **No AI inference or generation**: smart-mode generation and normal prediction live in `providers` and `local-models`.
- `scene` owns the offscreen rendering device and queue; `ui` owns the window and compositing.
- **Does not save node data**: parameters are values; saving is done by `canvas` (node `data`) and `app`.
- **Does not handle input events**: for orbit control, `ui` translates mouse events into camera parameter commands.
- Does not depend on other business crates.

## Allowed dependencies

Internal: `types`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| Rendering | `wgpu` | A separate offscreen device, WGSL shaders. Verify the compositing path per platform |
| Math | [`glam 0.34.3`](https://docs.rs/crate/glam/0.34.3) | Scene cameras, vectors and azimuth conversion; pass plain arrays or scene parameters across module boundaries |
| Images | `image` | Panorama decoding and output encoding |
| Serialization | `serde` | Parameters |

## Design

### Device and preview readback

`scene` creates and holds the `wgpu::Device`, queue and offscreen targets in the background, and multiple previews share a pool of staging buffers. Preview width and height are each 1–1920, and the product is at most 2,073,600 pixels. GPU copies are row-aligned to 256 bytes; readback strips row padding and delivers sRGB RGBA8 with a top-left origin, tightly packed rows and four bytes per pixel. `shared_rgba8` returns a shared handle to the same read-only allocation, so the UI's bounded pending-consumption slot can retain frames. Byte counts and row strides use checked multiplication. `PreviewFrame::from_rgba8` rejects frames whose length does not match the pixel count.

Each device allows at most two in-flight readbacks, with staging buffers totaling at most 32 MiB (including row padding). A slot must be leased before GPU work is submitted; when the quota is exhausted, return `scene.preview_busy` immediately. Cancellation ends the caller's wait immediately, and the background returns the slot after the GPU work completes; device loss stops scheduling and reports `scene.gpu_unavailable`, and reopening the device can initialize it again. Each call delivers exactly one frame. `app` reuses renderers per node and source file revision; `ui` keeps at most one in-flight frame and one latest intent per visible target; only frames whose ownership and request sequence still match may update the picture. Old frames are recycled after replacement; for the GPUI atlas lifecycle see [UI specification acceptance and testing](ui.md#acceptance-and-tests).

Prototype texture handoff separately on Metal, Windows and Linux, recording device compatibility, synchronization, resource lifetimes and cost differences against the readback baseline. Only after validation, consider adding a native texture path per platform. [GPUI texture interface discussion](https://github.com/zed-industries/zed/discussions/54236)

### Renderers

Three renderers, each with one WGSL shader and parameter structure:

- `PanoramaRenderer`: the panorama is a texture on the inner surface of a sphere or cylinder, with a perspective camera at the center and adjustable yaw, pitch and field of view; color correction goes through an offscreen target; outputs one or more framing images.
- `LightingRenderer`: a procedural sphere and ground plane plus two lights, at Lambert and Blinn-Phong level of approximation; light positions show handles (hit areas are drawn by `ui`).
- `MultiAngleRenderer`: geometric indication of the central subject and three cameras (camera frustums, target lines), rendered from the overview camera.

### Panorama framing

Render 1, 4 or 12 views serially in the legacy order of `panorama_views`. Each image is fixed at 1280 × 720. Separate export returns PNGs in the same order; combined export stitches one PNG in row-major order, 2 × 2 for 4 images and 4 × 3 for 12, and 1 image matches separate export. The combined buffer is allocated only at the target size, and each readback frame is released after being written. A single framing run outputs at most 64 MiB of encoded bytes in total; exceeding that returns `scene.out_of_memory` and delivers no partial results. Cancellation discards content not yet delivered. `app` checks the source file and node revision once all PNGs are available, then publishes them with the same batch of canvas commands; when the source image has been replaced, they must not be written into the new node session by mistake. [App framing assembly](../../migration/tasks/app.md#u15-offscreen-scene-preview-and-framing)

### Settings normalization

Each settings type is a `serde` structure whose deserialization falls back to defaults field by field (a missing field or invalid value in legacy data falls back instead of failing the whole document); range clamping and angle normalization match the legacy version. The settings are exactly the fields stored in node `data`.

## Contracts

### Public interface

```rust
#[derive(Default)]
pub struct SceneConfig { }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewSize { }
impl PreviewSize {
    pub fn new(width: u32, height: u32) -> Result<Self, SceneError>;
    pub fn width(&self) -> u32;
    pub fn height(&self) -> u32;
}

pub struct SceneContext { }
impl SceneContext {
    pub async fn new(config: SceneConfig) -> Result<Self, SceneError>;
}

pub struct PreviewFrame { }
impl PreviewFrame {
    pub fn from_rgba8(size: PreviewSize, rgba8: Vec<u8>) -> Result<Self, SceneError>;
    pub fn size(&self) -> PreviewSize;
    pub fn rgba8(&self) -> &[u8];
    pub fn shared_rgba8(&self) -> std::sync::Arc<[u8]>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanoramaMode { #[default] Sphere, Cylinder }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanoramaCount { #[default] One, Four, Twelve }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanoramaLayout { #[default] Separate, Combined }

#[derive(Clone, Copy, Debug)]
pub struct PanoramaView { }
impl PanoramaView {
    pub fn new(yaw: f32, pitch: f32, fov_degrees: f32) -> Self;
    pub fn with_fov(self, fov_degrees: f32) -> Self;
    pub fn yaw(&self) -> f32;
    pub fn pitch(&self) -> f32;
    pub fn fov_degrees(&self) -> f32;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OrbitCamera { }
impl OrbitCamera {
    pub fn new(azimuth: f32, elevation: f32, distance: f32) -> Self;
}

#[derive(Clone, Debug, Default)]
pub struct LightingSettings { }
#[derive(Clone, Debug, Default)]
pub struct LightingPreset { }
#[derive(Clone, Debug, Default)]
pub struct MultiAngleSettings { }
#[non_exhaustive]
pub enum LightSource { Key, Rim }

pub struct PanoramaRenderer { }
impl PanoramaRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub fn set_image(&mut self, image_bytes: &[u8], mode: PanoramaMode) -> Result<(), SceneError>;
    pub async fn render(&mut self, view: PanoramaView, size: PreviewSize, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
    pub async fn capture(&mut self, views: &[PanoramaView], layout: PanoramaLayout, cancel: CancellationToken) -> Result<Vec<Vec<u8>>, SceneError>;
}

pub struct LightingRenderer { }
impl LightingRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub async fn render(&mut self, settings: &LightingSettings, camera: OrbitCamera, size: PreviewSize, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
}

pub struct MultiAngleRenderer { }
impl MultiAngleRenderer {
    pub fn new(context: &SceneContext) -> Result<Self, SceneError>;
    pub async fn render(&mut self, settings: &MultiAngleSettings, camera: OrbitCamera, size: PreviewSize, cancel: CancellationToken) -> Result<PreviewFrame, SceneError>;
}

pub fn panorama_views(mode: PanoramaMode, count: PanoramaCount, yaw: f32, pitch: f32) -> Vec<PanoramaView>;
pub fn build_panorama_prompt(mode: PanoramaMode) -> &'static str;

pub fn read_lighting_settings(value: &serde_json::Value) -> LightingSettings;
pub fn lighting_presets() -> &'static [LightingPreset];
pub fn lighting_position(azimuth: f32, elevation: f32) -> [f32; 3];
pub fn lighting_direction(azimuth: f32, elevation: f32, source: LightSource) -> [f32; 3];
pub fn build_lighting_prompt(settings: &LightingSettings) -> String;

pub fn read_multi_angle_settings(value: &serde_json::Value) -> MultiAngleSettings;
pub fn multi_angle_camera_position(settings: &MultiAngleSettings) -> [f32; 3];
pub fn build_multi_angle_prompt(settings: &MultiAngleSettings) -> String;
```

- `SceneContext::new` initializes the shared offscreen device. A preview size over the limit returns `scene.invalid_size`; a saturated queue returns `scene.preview_busy`. `app` validates and supplies the panorama source image bytes; before decoding, check the image header and resource limits (8192 per side, 16,777,216 pixels in total, 100 MiB encoded), and a decode failure does not replace the old texture. Settings and presets are plain data and use `#[non_exhaustive]`.
- Angles in `PanoramaView` and `OrbitCamera` are in degrees. Panorama views are normalized per the legacy `setView`, `minFov` and `maxFov`; the default FOV is 60° and pitch is 0 for cylinders. Framing views keep the current FOV.
- Prompt functions return text for the model, not UI copy.

### Required ports

None. The device and queue are owned by this module.

### Events and errors

`SceneError` (stable codes): `scene.gpu_unavailable` (corresponding to the legacy `unavailable` degradation), `scene.shader_failed`, `scene.invalid_image`, `scene.out_of_memory`, `scene.readback_failed`, `scene.invalid_size`, `scene.preview_busy`, `scene.cancelled`. The port returns the result of one preview or framing run.

### Data format

The settings field names in node `data` match the legacy version: `azimuth`, `elevation`, `brightness`, `lightColor`, `rimLight`, `rimAzimuth`, `rimElevation`, `rimBrightness`, `rimColor`, `preset`, `smartMode`, `smartDesc`, `model`, `size`, `ratio` (lighting); the multi-angle and panorama fields are completed per `imageMultiAngle.ts` and `imagePanorama.ts`. `#[serde(rename = "...")]` preserves legacy names; unknown fields are preserved by `canvas`.

### Concurrency and threading

Rendering and device polling run on the background executor that owns the device. Readback uses `map_async` and hands over through a bounded queue. Cancellation ends the caller's wait, and the background reclaims buffers that are still in the GPU.

### Stability

Adding fields to settings structures does not break legacy data (field-by-field fallback to defaults); renderer interfaces are stable, and a new preview type is a new renderer.

## Requirements for other modules

- `ui` submits sizes and camera parameters through `app`, composites the latest frame delivered by `app` in the window, and shows a localized degradation notice when there is no GPU.
- `app` calls this module's offscreen renderers and delivers `PreviewFrame` to `ui`. After framing it hands the output bytes to `workspace` for persistence and has `canvas` create image nodes. See [U15](../../migration/tasks/app.md#u15-offscreen-scene-preview-and-framing) for the assembly.
- Logging: renderer creation (backend, adapter name), shader compilation failures, readback duration; image contents are not recorded.

## Acceptance and testing

The acceptance items follow. Run `cargo test -p scene`; GPU tests use `wgpu`'s software adapter (such as `llvmpipe`/WARP) or ignored tests marked as requiring a GPU, and state:

- **Settings normalization**: all legacy `lightingSchema` cases (angle normalization, range clamping, invalid colors, missing fields, preset validity); the same for multi-angle and panorama; real node `data` samples (from master) read back with correct fallbacks.
- **Computation functions**: `getLightingPosition`, `getLightingDirection`, `getMultiAngleCameraPosition` and `getPanoramaViews` match master item by item over a set of inputs (tolerance 1e-5).
- **Prompts**: `buildLightingPrompt`, `buildMultiAnglePrompt` and `buildPanoramaPrompt` produce the same output text as master for the same inputs (snapshots).
- **Rendering**: offscreen rendering with fixed parameters stays within the pixel-difference threshold against reference images (software adapter; snapshots live in `tests/fixtures/`); framing output sizes and counts; without a GPU the result is `gpu_unavailable` rather than a panic.
- **Readback**: cover the 256-byte row-alignment padding caused by a 65-pixel width, an asymmetric red/blue test image, the two-slot limit, slow consumers and cancellation. Over-quota requests return a recoverable error immediately, and previews can continue after cancellation.
- **Framing**: check angles and PNG counts item by item for the legacy 1/4/12 views; verify 1280 × 720 separate output and 2560 × 1440 and 5120 × 2160 grid sizes and order, with no partial results on failure or cancellation. See the [scene work order](../../migration/tasks/scene.md) for implementation.
- **Performance**: record render, map and upload/composite durations and peak memory for 1080p and multi-node scenes, and compare against migration plan §1.2. Review texture prototype synchronization, picture and cost per platform before deciding whether to adopt it.
- The wgpu backends (Metal, DX12, Vulkan) must be verified on their respective platforms.

## Open questions

- **Native texture path**: after a single-platform prototype passes, fix that platform's interface and fallback conditions. Initial contract acceptance is based on asynchronous readback.
- **Ownership of normal computation**: whether the pixel computation from `materialNormals.ts` belongs here or in `local-models`; the recommendation is `local-models` (pure image processing), leaving only rendering in this module.
- **Smart mode**: the legacy "smart lighting" calls a model for generation; that flow lives in `app`, and this module only provides prompts.
