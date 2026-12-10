# `trumanmap`

> Priority: P4 (track E, separate project)　Owner agent: unassigned　Type: business crate　Location: `crates/trumanmap/`

## Responsibilities

"白模预演 (White-Model Previz) TrumanMap": build sets in a 3D white-model scene, arrange character blocking and dialogue, automatically storyboard camera moves, and export previz previews, shot lists and storyboard images. Built on Bevy, validated and delivered under track E. The development prototype builds and runs independently. The production feature is started and supervised by the Openflow main application; whether it may be missing at the mainline switch is covered in open questions.

- **Scene model**: data structures and read/write for scene files (terrain, buildings, furniture, characters, lighting, paths, dialogue, timeline, shots).
- **World simulation**: character blocking and animation, dialogue timing, crowd avoidance, world lighting (day, dusk, night, overcast, rainy night).
- **Director**: automatic storyboarding (camera position, shot size, focal length, camera move) and storyboarding by dialogue.
- **AI set dressing**: call agents and models to build scenes, modeling tools; at most 4 reference images each time.
- **Asset library**: procedural white-model assets (buildings, furniture, characters), animation library.
- **Export**: previz previews (MP4, 720p or 1080p), shot list (a web page with screenshots, saveable as PDF), storyboard images to the canvas.
- **Editor**: object drag and marquee selection, rotate, duplicate, undo and redo, camera roam (scroll to dolly toward the mouse, right-drag to look around, WASD).

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`. `packages/nodes/trumanMap/` is about 2.3 MB of source and the largest single module; enter the source through the entry points in the table below.

| Path | Content | Keep | Discard |
|---|---|---|---|
| `packages/nodes/trumanMap/src/index.vue` | `sceneFilePath`, `writeSceneText`, `flushSceneWrite`, `loadScene` | save the scene before updating the canvas reference, old path, copy snapshot, recovery fields, 500 ms debounce and write ordering | Vue and host HTTP error shapes |
| `packages/nodes/trumanMap/readme.md` | Feature and usage notes, licenses (the Holodeck-derived part is MIT, its examples data CC0; Quaternius Universal Animation Library CC0; fzstd MIT); scenes are saved in the workspace at `assets/<node ID>/scene.json` and generated models live in the same directory | **license and attribution notices must be kept with the package**; where and in what format scenes and models are saved; interaction feel | downloading the modeling engine and Node.js 22.2 dependencies over the network |
| `packages/nodes/trumanMap/src/sceneStudio.vue`, `sceneViewport.ts`, `worldLife.ts`, `stageDirector.ts`, `holodeckAgent.ts`, `setTemplates.ts`, `performanceTimeline.vue` | Main editor body, viewport, world life (characters and crowds), director, AI set-dressing agent, film set templates, performance timeline | scene model fields, director rules (shot size, focal length, camera move), template data, performance timeline semantics | Vue and three.js rendering code |
| `.../src/ai*.ts` (`aiScene.ts`, `aiTerrain.ts`, `aiPlacement.ts`, `aiModelParts.ts`), `agentConversation*`, `agentHost.ts`, `agentSessions.ts` | AI set dressing: scene generation, terrain, placement, model parts; the agent chat interface and sessions built into the node | the AI tool set and parameters (terrain, placement, modeling); sessions use `agent`'s session format | the chat UI bundled in the node (use the `ui` agent chat component instead) |
| `.../src/architecture*.ts`, `asset*.ts` | Architecture catalog (civilian, garden, industrial, structural), asset catalog, metadata, previews | procedural asset definitions (original procedural geometry), asset metadata and language files | none |
| `.../animationDataCompaction.ts`, `nodeCompression.ts`, `extractI18n.ts` | Animation data compression, node compression (fzstd), copy extraction | the format of compressed animation data (referenced by old scenes) | extraction scripts |
| `packages/tools/trumanMap/` | Agent tools: modeling tools, scene operation tools | tool names and parameters | the form of tools as TS plugins |
| `apps/web/src/pages/home/pages/trumanMap/index.vue`, `sceneProject.vue` | `createScene`, `renameScene`, `generate`, `projectPath` | the ordinary canvas format `白模预演.json` (White-Model Previz), keeping IDs, old scene nodes and directory registration; the description becomes the editor AI's first message | Vue and the plugin HTTP entry point |
| `packages/nodes/trumanMap/src/sceneDocument.ts`, `sceneValidation.ts` | `createSceneDocument`, `parseSceneDocument` | old scene types, validation, defaults and compatibility samples | the browser runtime |
| `packages/nodes/trumanMap/src/exportBundle.ts`, `exportRender.ts`, `cameraDocument.ts` | `exportItemKeys`, `captureOverview`, `renderProgramVideos`, `previsFps`, `getFilmSize` | export items, storyboard order, output frame size and 24 fps previz | the browser Canvas and encoder |
| `patches/` | Unrelated to TrumanMap | — | — |

## Boundaries (what this module does not do)

- **Desktop integration**: `ui` owns the Openflow interface entry point and host window, and `app` coordinates editor sessions and business operations. `trumanmap` provides scenes, editing operations and Bevy rendering.
- **Does not call models directly**: AI set dressing calls `agent` through a port (adapted by `app`); video export calls `media` through a port; disk writes go through `workspace`.
- **Does not do main-canvas node logic**: thumbnails and covers of nodes on the canvas are handled by `ui` and `canvas`; this module provides only scenes and rendering.
- Does not depend on other business crates (rule 1); Bevy rendering ships inside this crate and does not depend on GPUI.

## Allowed dependencies

Internal: `types`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| Engine | `bevy` (pinned version) | ECS, rendering, glTF loading, animation; consistent with `MIGRATION_PLAN.md` §3 |
| Pathfinding and navigation | `rerecast` + `polyanya` / `vleue_navigator`; crowd avoidance `dodgy_2d` | already on the open-source review checklist; must verify Bevy version compatibility |
| Serialization | `serde`, `serde_json`, `zstd` (compression) | scene files |
| Math | `glam` (bundled with Bevy) | |
| Companion process supervision | `tokio` (`process`, `io-util`, `sync`, `time`), `futures-core`, `uuid` (v4) | bounded pipes, asynchronous process supervision and session identity, reusing locked versions |
| Video | through a port, no direct dependency | |

## Design

### Process and window

The baseline is a `trumanmap-studio` companion process installed with Openflow, started and supervised by the main application from a fixed path inside the install directory. The companion process owns a separate native Bevy window and always runs the Bevy event loop on its process main thread while the GPUI process keeps its own main loop. At most one active editor at a time. Opening the same scene again activates the existing window; opening a different scene first completes the original session's save or confirms discarding it. The companion process only requests business operations from the main application; authoritative state, project leases, user files, model keys, generation and encoding services all live in the main application. This assembly is a supervised tool of the desktop application: it does not listen on the network and is not released independently. The owner decision on the separate-window approach and the three-platform T1 verification are prerequisites for delivery. [Bevy window event loop](https://docs.rs/bevy/latest/bevy/winit/struct.WinitPlugin.html)

`Studio::run` starts the process from the fixed, verified install path handed to it; the working directory does not point at the project, the inherited environment is cleared and only the platform window, desktop and localization variables required to start Bevy/winit are passed; logs do not travel over the protocol stream. The parent keeps the child process handle and two private inherited pipes (child stdin/stdout); stderr is collected separately and with bounds, and logs record only categorized events and error codes. The parent sends the first `Open` header over the inherited stdin (main protocol version and a random session nonce), and the child returns `Hello` with the same fields. After verifying, the parent sends the scene body and returns open success to the UI only after receiving `Ready` within 10 seconds. A version mismatch, timeout, malformed frame or early exit ends the session, waits for the child to be reaped, and returns `trumanmap.studio_unavailable` or `trumanmap.invalid_protocol`. A normal close first requests the Bevy window to end and obtains a save-or-discard decision; a failed save does not close. When the main application is forced to exit, it waits at most 5 seconds for saving to finish, then terminates and reaps the child process; unconfirmed writes must never be marked as saved. The child exits after reading that the parent pipe is closed.

#### Private pipe protocol

Each message is a little-endian `u32` length, a single-byte record type and a payload. The length includes the type byte; zero length, unknown types, invalid state transitions and oversized data are rejected, and the length is checked before allocating. Type 1 is a UTF-8 JSON header of at most 64 KiB with fields `version`, `session`, `messageId`, `replyTo` (on replies), `operation` and `body`; type 2 is a binary chunk whose payload holds a little-endian `u64` transfer ID, a `u64` byte offset and at most 1 MiB of content. Starting a transfer declares its purpose, transfer ID and total length; the receiver validates offsets and total length in order and applies backpressure with per-chunk acknowledgements. Scene bodies are at most 32 MiB and a single asset at most 100 MiB; binary data is never inlined in JSON. Video frames are consumed frame by frame and never accumulated at once; the wait queue holds at most 8 control requests and 1 unacknowledged data chunk per direction. Lifecycle and cancellation signals are not blocked by larger data chunks.

Parent-to-child commands are `Open`, `Focus`, `Save`, `Export`, `Close`, `Cancel`, `Asset` and `AssistantEvent`; child-to-parent messages are `Hello`, `Ready`, `Modified`, `SaveDocument`, `GetAsset`, `AssistantRequest`, `ExportFrame`, `ExportArtifact`, `ExportProgress`, `Closed` and `Error`. Both sides correlate replies and errors with `replyTo`, and reject duplicate terminal states or records from other sessions; flow control uses bounded queues and numbered replies, with no connection retries or automatic replay. Concurrency sequence numbers and session numbers are valid for the lifetime of the run and are cleared after close.

The parent accepts only asset IDs registered for this session, verified by `SceneStorage` against the workspace root, scene ownership, relative path and revision. The child sends and receives asset bytes and logical IDs, with no directories chosen by the main application and no arbitrary read/write paths. glTF is read only from the virtual asset resources provided for this session, and unregistered external URIs are rejected. Process isolation serves the event loop and the failure boundary; the verifiable constraint on file permissions is the host port and protocol rejecting overreach.

### Scene files

After the semantic project cutover, scene files live at `scenes/<scene-id>/scene.json` (Git-tracked), the canvas `trumanmap` node points to it with `src`, and `trumanMapPath`, the copy snapshot and the node asset directory no longer exist, see [project-model](project-model.md#canvas-data-and-projection). The rest of this section describes the format before the cutover.

Keep `assets/<node ID>/scene.json` and preserve the old `trumanMapPath`, the copy snapshot `trumanMapSnapshot`, `trumanMapRecovery` and unknown fields. Path reads and writes are validated through `workspace`; an old reference that cannot be opened stays in the node data and reports an error. Scenes without edits keep their original bytes, and edited scenes keep unknown fields. Undo uses an independent scene command stack.

Debounce for 500 ms and commit serially per scene, capturing the original workspace and node identity. Through `SceneStorage`, write the verified assets first, then commit the scene atomically. Only after the scene write succeeds does `app` commit the canvas command that updates the canvas reference and clears the corresponding copy snapshot. When the scene fails, keep the original reference and unsaved edits; when the canvas fails, keep the written scene and the old canvas or snapshot, and offer a retry. A retry first checks the current revisions of the project, node, scene and canvas. The editor may supply a 320 × 180 PNG cover of at most 512 KiB with a save; after a successful save the host writes it to `assets/<node ID>/truman-cover.png` through `workspace`. A cover error does not fail the scene save and keeps the previous valid image; with no cover, an icon is shown. Reading covers uses the existing authorized image source and does not need to start the companion process.

The home page uses the existing `workspace::ProjectRegistry` scene registry; only a parsable `白模预演.json` (White-Model Previz) can be registered as a previz project. Creating one confirms an empty directory, then creates that canvas with an exclusive write, keeping `openflowCanvas: true`, the initial viewport and a single node of the unique old type `remote-trumanMap`; if a file with the same name exists, it is opened after validation as an old canvas format and is never overwritten. After the new scene completes the editor handshake, the description, frame size, duration and at most four validated reference images are delivered as the first AI set-dressing request; a failed or cancelled open keeps the successfully created files, allows reopening, and does not automatically resend the generation. Renaming changes only the registered display name; removal only unregisters, keeping the original file.

### World simulation

Characters move along paths whose anchors carry arrival time, speed and stops; actions come from the animation library (retargeted to a unified skeleton); dialogue is triggered by the timeline. Crowd avoidance uses `dodgy_2d`, and paths use the navigation mesh. The simulation must be deterministic: the same scene at the same point in time yields the same result, and exported shots match the preview.

### Director

Generate the shot sequence from rules over the scene and dialogue: camera position, shot size, focal length, camera move; output as shot objects on the timeline, adjustable by hand.

### Export

Capture the editor's current scene snapshot and the target canvas identity, preserving order and timestamps when exporting. The previz video is read frame by frame at 24 fps and encoded through `app`'s `VideoExporter` service. The long sides of the 720p and 1080p tiers are 1280 and 1920, and the short side is computed from the scene frame size by rounding to an even number per the old `getFilmSize`, including 720 × 1280 portrait, 1280 × 536 widescreen and 1920 × 1440 4:3. Each independent artifact starts at frame 0 and increases continuously, with RGBA8 frames; the stream returns normal EOF only when the producer explicitly ends successfully. Abnormal disconnection and cancellation require the encoder to terminate and clean up. Storyboards, shot lists, selected clips and export bundles follow the old export items and are sent to the canvas, asset library or an explicitly chosen export location per the user's selection. The child returns bytes or produces data through a bounded frame stream, and the parent stages it privately through `workspace` and publishes after full verification. Cancellation cleans up this run's staging, and half-finished nodes are never committed. If the canvas target switches, is deleted or has a revision mismatch, canvas commits stop and existing data stays unchanged; when a retry is needed, the user starts a new operation.

## Contracts

### Public interface

```rust
pub struct SceneDocument { }
impl SceneDocument {
    pub fn parse(bytes: &[u8]) -> Result<Self, SceneError>;
    pub fn to_bytes(&self) -> Result<Vec<u8>, SceneError>;
    pub fn empty() -> Self;
}

pub struct StudioConfig { }
impl StudioConfig {
    pub fn new(executable: std::path::PathBuf, locale: String) -> Self;
}

pub struct StudioServices { }
impl StudioServices {
    pub fn new(
        storage: std::sync::Arc<dyn SceneStorage>,
        assistant: std::sync::Arc<dyn AssistantPort>,
        video: std::sync::Arc<dyn VideoExporter>,
    ) -> Self;
}

pub struct Studio { }
impl Studio {
    pub async fn run(config: StudioConfig, services: StudioServices, document: SceneDocument) -> Result<StudioHandle, StudioError>;
}

pub type StudioEvents = StudioStream<StudioEvent>;

pub struct StudioHandle { }
impl StudioHandle {
    pub fn take_events(&mut self) -> Option<StudioEvents>;
    pub async fn focus(&self) -> Result<(), StudioError>;
    pub async fn request_save(&self) -> Result<(), StudioError>;
    pub async fn close(&self) -> Result<(), StudioError>;
    pub fn export(&self, request: ExportRequest, cancel: CancellationToken) -> (TaskId, StudioStream<TaskEvent<ExportOutput>>);
}

#[non_exhaustive]
pub enum StudioEvent { Saved, SaveFailed(StudioError), Modified, Closed, Failed(StudioError) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resolution { Hd720, FullHd1080 }

#[non_exhaustive]
pub enum ExportRequest { Preview { resolution: Resolution }, ShotList, Storyboard, Bundle(ExportPicks) }

#[derive(Clone, Debug, Default)]
pub struct ExportPicks { }
impl ExportPicks {
    pub fn with_item(self, item: ExportItem, included: bool) -> Self;
    pub fn includes(&self, item: ExportItem) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportItem { Overview, Frames, Views, Clips, Script, Previs, ShotList, Edl }
```

`take_events` can obtain the receiver only once. Save and close wait for the child's reply; if the user cancels during close, it returns `trumanmap.cancelled` and keeps the session. `ExportPicks::default` uses the old default selection. The export stream sends exactly one terminal state, progress may be coalesced, and the cached editor frame is reused across commands. Non-interactive verification and encoding run in the background, and GPUI handles only business snapshots and state.

### Required ports

Port futures and streams use the stable task and cancellation semantics and may be called across threads:

```rust
pub type StudioFuture<'a, T> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, StudioError>> + Send + 'a>>;
pub type StudioStream<T> = std::pin::Pin<Box<dyn futures_core::Stream<Item = T> + Send>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StudioAssetId { }
impl StudioAssetId {
    pub fn new(id: u64) -> Self;
    pub fn as_u64(&self) -> u64;
}

pub struct SceneSaveBatch { }
impl SceneSaveBatch {
    pub fn document(&self) -> &[u8];
    pub fn assets(&self) -> &[(StudioAssetId, Vec<u8>)];
    pub fn cover_png(&self) -> Option<&[u8]>;
}

pub struct VideoExportRequest { }
impl VideoExportRequest {
    pub fn resolution(&self) -> Resolution;
    pub fn width(&self) -> u32;
    pub fn height(&self) -> u32;
    pub fn frames_per_second(&self) -> u32;
}

pub struct VideoFrame { }
impl VideoFrame {
    pub fn index(&self) -> u64;
    pub fn rgba8(&self) -> &[u8];
    pub fn shared_rgba8(&self) -> std::sync::Arc<[u8]>;
}

pub trait SceneStorage: Send + Sync {
    fn load_asset(&self, asset: StudioAssetId, cancel: CancellationToken) -> StudioFuture<'_, Vec<u8>>;
    fn save(&self, batch: SceneSaveBatch, cancel: CancellationToken) -> StudioFuture<'_, ()>;
}

pub trait AssistantPort: Send + Sync {
    fn send(&self, request: AssistantRequest, cancel: CancellationToken) -> StudioStream<AssistantEvent>;
}

pub trait VideoExporter: Send + Sync {
    fn encode(&self, request: VideoExportRequest, frames: StudioStream<VideoFrame>, cancel: CancellationToken)
        -> StudioFuture<'_, ExportOutput>;
}
```

`SceneSaveBatch` contains only the current scene document bytes, the session-allocated asset slots whose publication is needed, and an optional cover; the target workspace, node and expected revision are held by the host session. `VideoFrame` is tightly packed RGBA8 with a frame number, and the resolution is specified by `VideoExportRequest`. `shared_rgba8` clones the same pixel allocation. Encoding adaptation is in [media M4](../tasks/media.md#m4-preview-video-encoding). The parent's staging service manages where `ExportOutput` artifacts are stored; the child neither chooses file names and paths nor returns directly usable absolute paths.

| Port | Implemented by | Purpose |
|---|---|---|
| `SceneStorage` | `app` (through `workspace`, `canvas`) | read scenes and models, and commit saves in the order assets → scene → canvas reference. Test doubles record order and can inject failure at each step |
| `AssistantPort` | `app` (through `agent`) | AI set dressing and conversation: send requests, receive events, return tool results |
| `VideoExporter` | `app` (through `media`) | encode the rendered frame sequence as MP4 |

### Events and errors

`StudioError` (stable codes): `trumanmap.invalid_scene`, `trumanmap.unsupported_version`, `trumanmap.gpu_unavailable`, `trumanmap.asset_missing`, `trumanmap.save_failed` (keeps the unfinished save state and returns the failing step), `trumanmap.export_failed`, `trumanmap.cancelled`, `trumanmap.studio_unavailable` (process start, abnormal exit or no reply), `trumanmap.invalid_protocol` (version mismatch, malformed or cross-session message). Export is a long task and uses `TaskEvent`.

### Data format

- **Scene**: `assets/<node ID>/scene.json`, the old format; unchanged parts remain byte-identical after a read-write round trip, and unknown fields are preserved.
- **Animation data**: the compressed format (defined by `animationDataCompaction.ts`), read compatibly.
- **Export**: MP4 (720p, 1080p), shot list web page (with a screenshot per shot), storyboard images (PNG).

### Concurrency and threading

Bevy always runs on its child process main thread. Parent and child both read and write the bounded pipes in the background and wake the window through message passing; the business terminal states of close, cancellation and failure are emitted by the parent alone.

### Stability

Scene file version field upgrades are forward-compatible only; ports are `#[non_exhaustive]`.

## Requirements for other modules

- `app` handles port adaptation for launch, save, AI and export, and requests thumbnails when node covers need them. Assembly is in [U16](../tasks/app.md#u16-white-model-preview-sessions-and-canvas-assembly).
- `ui` owns the host window entry point and the TrumanMap node view on the main canvas, and calls editor operations through `app`.
- Logging: scene size, object count, simulation steps, exported frame count, duration; do not log dialogue or script content.

## Acceptance and testing

Acceptance items below. Run `cargo test -p trumanmap`, using headless offscreen rendering or a software adapter for rendering:

- **Scene round trip**: real `master` scenes (redacted) in `tests/fixtures/` are read and written back, unchanged parts stay unchanged, and unknown fields are preserved.
- **References and saves**: verify old references and copy snapshots, keeping missing items, the write order assets / scene / reference, retrying after exiting between two writes, and that a save completed during a project switch still points at the original workspace. A release without the Bevy editor must also keep old canvases and scene files.
- **Simulation determinism**: character positions and animation frames of a fixed scene at fixed points in time match the reference (within tolerance).
- **Director**: snapshot of the shot sequence generated from fixed dialogue and scenes.
- **Undo**: undo and redo of editing commands.
- **Export**: export video, shot list and storyboard images for a small scene; cancellation; `VideoExporter` uses a fake implementation.
- **AI port**: use a scripted fake `AssistantPort` to test the applied results of tool calls (terrain, placement, modeling).
- **Licenses**: the package contains the license and attribution texts of Holodeck, Quaternius and fzstd (a test checks the files exist).
- **Performance**: frame rate and memory of a medium scene, against `MIGRATION_PLAN.md` §1.
- Start the companion process from the development or install path through the main application on macOS, Windows and Linux respectively, and check startup timeout, close/focus switching, continued main-window responsiveness, decode failures, abnormal child process exit, child process reaping after the parent closes, and user data retention. See the [TrumanMap work order](../tasks/trumanmap.md).

## Open questions

- **Whether the feature may be missing at the mainline switch** (owner-only decision): the recommendation is to allow it, with track E scheduled independently; the native version shows "暂不可用" (temporarily unavailable) and keeps scene files.
- **Window approach** (owner question, affects UI-25b delivery): the recommendation is to confirm the supervised Bevy companion process packaged with the application and move to product assembly once T1 passes on all three platforms. If it must run in the same process as GPUI, first verify dual event loops and failure recovery on all three platforms, then update the contracts and work order.
- **Bevy version and ecosystem**: independently verify version compatibility of Bevy with the navigation and avoidance crates, three-platform builds and runtime. If integrated into the GPUI window, verify the renderer handoff as well.
- **All fields of old scenes**: use real scenes to document the format (large in volume).
- **The modeling engine for AI set dressing**: the old version downloads the modeling engine over the network on first use and depends on Node.js; the native version must remove the Node.js dependency, to be confirmed by the owner. The recommendation is to first implement the procedural modeling and placement already defined in the old tool set in Rust, avoiding binding T3 to a plugin runtime; if a Wasm plugin is chosen, first freeze the modeling tools' source, license and host contract.
