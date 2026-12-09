# trumanmap task specification

## 1. Overview

`trumanmap` provides blockout scene data, an editor and export, and the desktop app supervises a separate Bevy window. The host connects through [app U16](app.md#u16-white-model-preview-sessions-and-canvas-assembly) to [UI-25b](ui.md#ui-25b-trumanmap-blockout-previs-entry). Product behavior, the private protocol and the boundaries are defined by the [TrumanMap specification](../modules/trumanmap.md).

## 2. Implementer rules

Work in a separate worktree based on `rust` and, for each task, change only the listed files. Code has no comments; production code has no `unwrap`, `panic!` or `unsafe`. Use only the choices that T1 locks and T3 lists explicitly, and do not update unrelated dependencies. For three-platform verification use fixed scenes that are public or generated locally: do not read real user directories and do not access model services. Review the diff with the `code-review-skill`.

## 3. Dependencies and parallelism

T1 first verifies and locks the window, process and dependencies. Production assembly for T2 and T3 requires T1 to pass; T3 depends on the T2 scene contract. T4 depends on T3's snapshot rendering and port implementation. Pure scene-data tests may be developed against a fake transport while T1 performs hardware verification; do not claim UI-25b platform acceptance before all three platforms record a pass. The final U16 connects the real ports; `UI-25a` has no such dependency.

## 4. File ownership

| File | Owner |
|---|---|
| `crates/trumanmap/Cargo.toml`, `Cargo.lock`, `crates/trumanmap/src/{trumanmap,contracts,studio,protocol,main}.rs`, `crates/trumanmap/tests/{studio_protocol,studio_process}.rs` | T1, pre-declaring the other modules and public signatures |
| `crates/trumanmap/src/document.rs`, `crates/trumanmap/tests/document.rs`, `crates/trumanmap/tests/fixtures/scene-v1.json` | T2 |
| `crates/trumanmap/src/editor.rs`, `crates/trumanmap/tests/editor.rs`, `crates/trumanmap/assets/THIRD_PARTY_LICENSES.txt` | T3; during dependency verification T1 records the selected Bevy, navigation and avoidance versions in the manifest |
| `crates/trumanmap/src/export.rs`, `crates/trumanmap/tests/export.rs` | T4 |

Adding the `trumanmap-studio` attribution, installation path and removal acceptance to the install manifest is handled by [app U16](app.md#u16-white-model-preview-sessions-and-canvas-assembly) and the release integration owner.

## 5. Data flow

`app` captures the scene identity and lease → `Studio::run` supervises the Bevy editor → the private pipe carries commands and foreground operations in both directions → `SceneStorage`, `AssistantPort` and `VideoExporter` execute in the host → `workspace` publishes and `app` updates the canvas and registration.

## 6. Tasks

### T1 Bevy companion process and bidirectional pipe

- **Purpose**　Verify the window lifecycle and failure boundaries of two event loops, and avoid calling Bevy as a background thread of GPUI.
- **Prerequisites**　Build the companion program prototype per [Process and window](../modules/trumanmap.md#process-and-window) and prepare desktop environments for macOS, Windows and Linux. Prototype verification may come first; production assembly is gated on owner confirmation and three-platform evidence. Read `openEditor` and `closeEditor` in `master:packages/nodes/trumanMap/src/index.vue` and confirm that the standalone prototype still lets the main app own the session.
- **Files**　Update the Cargo manifest, crate root and contracts from §4; create `studio.rs`, `protocol.rs`, `main.rs` and the two T1 test files. Pre-place empty modules and the entry stubs needed to compile for T2–T4.
- **Interface**　Implement `StudioConfig`, `Studio::run`, `StudioHandle::{take_events,focus,request_save,close}` and `StudioEvent` from the [specification](../modules/trumanmap.md#public-interface), plus the [private pipe protocol](../modules/trumanmap.md#private-pipe-protocol). Use a fixed minimal scene as the fixture before T2.
- **Steps**
  1. Verify and lock the Bevy/winit, glTF, navigation and avoidance combination. In `Cargo.toml` put Bevy and the rendering plugins behind the `studio` feature, and set `required-features = ["studio"]` on `[[bin]] name = "trumanmap-studio"`. Pure model and host library builds must not need Bevy in the default build.
  2. In `main.rs` create the window on the Bevy main thread; feed pipe results received in the background into a bounded queue, wake the window, and process them on the main thread. On the parent side, `studio.rs` starts the fixed binary and supervises replies and child restarts.
  3. In `protocol.rs` validate length, version, session, operation, message number and terminal state uniformly; oversized input, early exit, forged session IDs and a broken pipe each return one failure.
  4. On all three systems use the parent side to open the sample window, close it and raise it, then verify shutdown through abnormal exit, parent disappearance and unsaved cancel. Record the installation path, GPU backend, window responsiveness and the result of each failure mode.
- **Cautions and pitfalls**　The protocol uses only inherited pipes; there is no listening address. The child's stdout is reserved; logs and child errors go to stderr and the parent must not echo them verbatim. No workspace path or credential reaches the child without permission.
- **Logging**　Log startup, shutdown, timeout and stable error codes per session number.
- **i18n**　Operations displayed by the companion program use the corresponding scene editor entries; host errors use `trumanmap.studio_unavailable` and `trumanmap.invalid_protocol`.
- **Tests**　Cover split reads and writes, rejection of oversized input before allocation, wrong sequence numbers, compatible versions, parent EOF and a unique terminal state. Use the `companion_window_lifecycle` ignored test with the `studio` feature to start a real child process.
- **Completion conditions**　`cargo test -p trumanmap --test studio_protocol --locked` passes, and `cargo test -p trumanmap --features studio --test studio_process --locked companion_window_lifecycle -- --ignored` records a pass on all three platforms.

### T2 Legacy scene model and storage ports

- **Purpose**　Read legacy scenes safely and preserve unrecognized data, keeping the save order consistent with canvas references.
- **Prerequisites**　T1 fixes the scene messages. Read `createSceneDocument`, `parseSceneDocument`, `loadScene` and `writeSceneText` in `master:packages/nodes/trumanMap/src/{sceneDocument.ts,sceneValidation.ts,index.vue}`.
- **Files**　Modify `crates/trumanmap/src/document.rs` pre-placed by T1; create `crates/trumanmap/tests/document.rs` and `crates/trumanmap/tests/fixtures/scene-v1.json`.
- **Interface**　Implement `SceneDocument::{parse,to_bytes,empty}` from the specification and the `StudioAssetId` and `SceneSaveBatch` types related to `SceneStorage`.
- **Steps**
  1. Build fixed fixtures in the legacy format, including scenes, assets, missing references and unknown fields. Keep the original bytes when nothing is edited; keep unrecognized fields when saving edits.
  2. Load from the legacy snapshot, the scene path and the empty scene in priority order; reject invalid references and oversized bodies. The current session keeps the loaded revision until the host formally confirms the save.
  3. Coalesce edits for 500 ms, then submit assets and the scene serially; use a fake storage port to observe the order of assets, scene and canvas references and failure retries. Cover a missing or corrupt cover preserving the old cover.
- **Cautions and pitfalls**　The canvas reference must be updated by the host only after the scene write succeeds. Switching directories does not change the identity of an existing session.
- **Logging**　Log byte counts, object counts, revision results and the failing stage; never log file content or paths.
- **i18n**　Use stable codes such as `trumanmap.invalid_scene`, `trumanmap.asset_missing` and `trumanmap.save_failed`.
- **Tests**　Cover legacy scene round trips, unknown fields, out-of-range values, retaining uncommitted state after a save failure, discarding a cancel and retries.
- **Completion conditions**　`cargo test -p trumanmap --test document --locked` exits 0.

### T3 Scene editing operations and AI set dressing

- **Purpose**　Land the legacy scene layout, characters, shooting and AI set dressing features in the Bevy editor.
- **Prerequisites**　T1 and T2. Use `git show master:<path>` to read the viewport, scene, world and director entries in the specification's "master reference", checking `sceneStudio.vue`, `sceneViewport.ts`, `worldLife.ts`, `stageDirector.ts` and `holodeckAgent.ts` in particular.
- **Files**　Modify `crates/trumanmap/src/editor.rs`; create `crates/trumanmap/tests/editor.rs` and the asset attribution manifest.
- **Interface**　Implement the `AssistantPort` requests and events from the specification. Editing operations apply only on the Bevy main thread; scene snapshots come from the T2 data types.
- **Steps**
  1. Implement selection, editing, tracks, object and character browsing, blocking and dialogue, deterministic world simulation, camera and independent undo per the original behavior; verify with fixed scenes.
  2. Load glTF and authorized dependencies from the T2 virtual asset resources and check the asset attribution statements. Do not load unknown external URIs.
  3. Hand the set dressing description, aspect ratio, duration and reference images from the home page or editor to the host `AssistantPort`. The editor applies only validated tool results and does not replay requests after a stop or failure.
- **Cautions and pitfalls**　The AI set dressing modeling engine is locked by the specification owner's decision; the Bevy editor does not start Node.js and does not call model services directly.
- **Logging**　Log only operation types, object counts, simulation steps and durations.
- **i18n**　Use localization keys; prompts and scripted test inputs are not UI copy.
- **Tests**　Verify simulation determinism, camera results, undo and redo, and the completion, failure and cancellation of the fake assistant with fixed scenes.
- **Completion conditions**　`cargo test -p trumanmap --features studio --test editor --locked` passes.

### T4 Storyboards, previs and export

- **Purpose**　Return exported frames, the shot table and storyboards to the host in a stable order, covering cancellation and partial results.
- **Prerequisites**　T3; read `exportItemKeys`, `captureOverview`, `renderProgramVideos`, `previsFps` and `getFilmSize` in `master:packages/nodes/trumanMap/src/{exportBundle.ts,exportRender.ts,cameraDocument.ts}`.
- **Files**　Modify `crates/trumanmap/src/export.rs`; create `crates/trumanmap/tests/export.rs`.
- **Interface**　Implement `ExportRequest`, `ExportOutput` and `VideoExporter` from the specification. T1's `StudioHandle::export` forwards to this module, which produces bounded progress and one terminal state.
- **Steps**
  1. Fix the scene snapshot and shot order, and output storyboards, the shot table, previs and the selected bundle contents on demand.
  2. Request frame by frame and send frames to the host encoding service over a bounded transport; deliver the full result on completion, close the stream on mismatch, cancellation or encoding failure, and clean up this run's staging.
  3. Use a fake encoder to record frame numbers, 24 fps, long-edge and even frame dimensions, order, cancellation and termination. Check static export against a small scene snapshot.
- **Cautions and pitfalls**　The child process does not decide file paths. Do not report success before publication completes, and do not let a cancel overwrite an already determined commit result.
- **Logging**　Log only the task number, artifact type, frame count and duration.
- **i18n**　Only stable codes and task stages; no visible descriptions are generated.
- **Tests**　Test the 720p/1080p protocol parameters (including 1920 × 1440), cancellation, failure, backpressure, PNG and shot order.
- **Completion conditions**　Both `cargo test -p trumanmap --tests --locked` and `cargo test -p trumanmap --features studio --test export --locked` pass.

## 7. Final acceptance

Run `cargo fmt --check`, `cargo build -p trumanmap --locked`, `cargo build -p trumanmap --features studio --bin trumanmap-studio --locked`, `cargo clippy -p trumanmap --all-targets --all-features --locked -- --deny warnings`, `cargo test -p trumanmap --all-features --locked`, `cargo metadata --locked --no-deps --format-version 1` and `git diff --check`; all must exit 0. Verify that the only internal direct dependencies are `types` and `logging`, and that the default dependency graph has no Bevy. T1 checks the process, window and cancellation on all three platforms; T2 checks legacy scenes and atomic saves; T3 checks interaction, attribution and determinism; T4 checks export and failures. The packaged entry point, saving and abnormal removal are covered by [UI platform and release acceptance](../../../issues/ui-platform-verification.md).
