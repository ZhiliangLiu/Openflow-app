# Executable work order for media

## 1. Overview

`media` owns local media probing, playback and processing. This document delivers the decoding, waveform, compatible preview, media tools and frame analysis needed by [UI-22](ui.md#ui-22-videoaudio-playback-c6-and-media-built-in-nodes-video--audio--frame-analysis), plus the preview video encoding used by UI-25. Contracts, limits and security boundaries are in the [media module specification](../../architecture/modules/media.md); calling and artifact publication are handled by the [app assembly](app.md).

## 2. Implementer rules

- Modify only the files listed for each task. Code carries no comments, and production code uses no `unwrap`, `panic!` or `unsafe`; Rust modules use sibling files.
- Use the dependencies chosen in the specification, and let the lock file resolve only the required changes; satisfy the build, format, Clippy, test and dependency checks required by the [migration rules](../AGENTS.md#completion-conditions-delivered-in-isolation).
- Do not execute arbitrary external commands, scripts or user-supplied argument templates. Media processing consumes only authorized snapshots and an exclusive staging directory. Tests use temporary directories, synthetic media and fake player clocks / sample output; the network and real user directories never enter tests.

## 3. Dependency graph and parallel work

| Wave | Task | Prerequisite |
|---|---|---|
| 1 | M1 input validation, probing and compatible preview | None |
| 2 | M2 playback and waveform, M3 typed tools and frame analysis, M4 preview video encoding; these may run in parallel | M1 |

M1 owns the manifest, the lock file, the crate root and the contract files, declares them in the first wave, and pre-creates compilable playback and tool stubs. M2–M4 each fill their own implementation and test files; after merging, the module owner runs §7. The root lock file is synced serially with other crates being implemented at the same time.

## 4. Final file tree

| File | Owner and purpose |
|---|---|
| `Cargo.lock`, `crates/media/Cargo.toml` | M1, dependency resolution |
| `crates/media/src/media.rs`, `crates/media/src/contracts.rs` | M1, crate entry, public interface, validated builders, stable error codes |
| `crates/media/src/ffmpeg.rs` | M1, fixed argument construction, authorized input limits, executor, probing and compatible preview |
| `crates/media/src/playback.rs` | Stub created by M1, filled by M2: playback, audio devices, state subscription, waveform |
| `crates/media/src/tools.rs`, `crates/media/src/scene_detection.rs` | Stubs created by M1, filled by M3: processing tools, shot analysis and reports |
| `crates/media/src/video_export.rs` | Stub created by M1, filled by M4: preview RGBA video encoding |
| `crates/media/tests/fixtures/generate.sh` | M1, generates reproducible media fixtures with the local FFmpeg |
| `crates/media/tests/ffmpeg.rs` | M1, self-contained probing, preview, limit and cancellation tests |
| `crates/media/tests/playback.rs` | M2, synthetic media and virtual playback clock cases |
| `crates/media/tests/tools.rs` | M3, argument mapping, artifact verification and shot report compatibility |
| `crates/media/tests/video_export.rs` | M4, preview stream encoding, order verification and cancellation |

## 5. Data flow

```text
app leases the input snapshot → media safety probe → player → latest snapshot → app → UI
                                                     ├─ waveform → normalized peaks
                                                     └─ processing tools → staging artifacts and report → app verifies and publishes
previz → app controlled frame stream → media encoder → MP4 staging artifact → app publishes
```

## 6. Tasks

### M1 Input validation, probing and compatible preview

- **Purpose** Establish one FFmpeg input policy for both the player and the tools, verify media size, format and output, and only then deliver results to the host.
- **Prerequisites** Read `createPreview` and `acquirePreview` in `master:apps/server/src/utils/media/preview.ts`, and keep the preview concurrency, wait deadline, protocol and container constraints, encoding and output limits. Compare with the existing `process-wrap` wiring for Unix process groups and the Windows Job Object in `crates/connectors/src/browser.rs`.
- **Files** Modify `Cargo.lock` and `crates/media/Cargo.toml` (add `process-wrap 11.0.0`, `crossbeam-queue 0.3.14`, Tokio, Serde/JSON and `cpal 0.18.2`, all consistent with the existing lock file; reuse the existing `tempfile` version for private intermediate directories); modify `crates/media/src/{media,contracts}.rs` (module declarations, contracts); create `crates/media/src/ffmpeg.rs` and the entry stubs for later tasks in `crates/media/src/{playback,tools,scene_detection,video_export}.rs`; create `crates/media/tests/ffmpeg.rs` and `crates/media/tests/fixtures/generate.sh`.
- **Interfaces** Implement `MediaConfig`, `MediaEngine::{new,probe,preview}`, `MediaTask::{id,next}`, `MediaSource`, `MediaInfo`, `PreviewKind` and `PreviewOutput` from the [media specification's public API](../../architecture/modules/media.md#provided). M1 writes every public type, builder and method signature that M2–M4 depend on; methods that are not filled in yet return a typed unavailable error, and a successful empty result is forbidden. The internal entry `pub(crate) async fn player_input(&self, source: &MediaSource, cancel: &CancellationToken) -> Result<LocalInput, MediaError>` used by M2/M3 validates the input and holds the file lease. The internal `LocalInput` exposes only the checked input path and fixed demuxer arguments, and probing, preview, decoding and export all start through the same `ffmpeg.rs` child-process wrapper.
- **Steps**
  1. Define the stable error conversions and types in `contracts.rs`; check cancellation first at the entry points. Resolve the required dependencies with `crates/media/Cargo.toml`.
  2. Reuse the per-platform `process-wrap` safety modes in `ffmpeg.rs`. Apply one check for format, size, MOV external references and read deadlines to allowed inputs. Use fixed paths inside an exclusive directory and never concatenate command lines. When a task is cancelled, kill the process tree, then wait for exit, pipe closure and staging release.
  3. Read probe output as bounded JSON (at most 1 MiB, at most 32 streams) and extract only the specification fields. Compatible preview keeps the transcoding arguments of `createPreview`, with 2 concurrent conversions, a 120-second queue limit and a 120-second run limit. Fail when the output limit is reached or the artifact is empty.
  4. In the fixture generator, build tiny self-contained H.264/AAC MP4, audio-only WAV, video-only variable-frame-rate MP4 and a probe sample with a broken external reference. Use purely synthetic patterns and test tones; download nothing.
- **Caveats and pitfalls** A path suffix or MIME type cannot replace actual container detection. Do not hand FFmpeg output file names, environment variables, raw stderr or truncated artifacts to the UI.
- **Logging** Probe start and completion log format, byte count, duration and stable error code; preview logs task ID, stage, cancellation and exit code. Source paths, URLs and content must never be logged.
- **i18n** No business copy. Errors and stages are presented through the stable codes and stage mapping of [UI-22](ui.md#ui-22-videoaudio-playback-c6-and-media-built-in-nodes-video--audio--frame-analysis).
- **Tests** `ffmpeg.rs` covers real local probing, the three kinds of compatible preview, wrong formats, no media streams, playlists and MOV external references, input and output limits, cancellation while queued, and terminating the child process while running. No hardware participates.
- **Completion criteria** `cargo build -p media --locked` and `cargo test -p media --test ffmpeg --locked` succeed, and the tests actually run rather than silently passing because FFmpeg is missing.

### M2 Playback and waveform

- **Purpose** Deliver audio/video playback, latest-frame and waveform interfaces that are independent of the UI lifecycle.
- **Prerequisites** M1. Read `handleKeydown` and `destroyPlayer` in `master:apps/web/src/components/videoPlayer.vue`, and `getWaveformPeaks` in `master:packages/nodes/audioNode/src/audioWaveform.ts`. Compare with `detectScenes` in `master:packages/nodes/frameAnalysisNode/src/videoAnalysis.ts` and reuse its frame timestamp and byte alignment rules.
- **Files** Fill the interfaces pre-created by M1 in `crates/media/src/playback.rs`; create `crates/media/tests/playback.rs`.
- **Interfaces** Fill `MediaEngine::{open_player,waveform}`, the `Player` methods, `PlayerEvents::next` and the `PlayerSnapshot` state updates specified by the [playback contract](../../architecture/modules/media.md#playback). Reuse the `VideoFrame::new` builder from M1 and the restricted input wrapper.
- **Steps**
  1. In `playback.rs`, start a single player session that holds the decoding child process and the CPAL audio device under a dedicated owner; generate data in the background, and let callbacks take only from pre-allocated fixed-capacity queues.
  2. Align audio and video by media PTS, advance time with actual device sample progress, coalesce snapshots as specified, bound the decode queue, discard results from stale seeks and handle end of stream, rate changes, muting and looping.
  3. Implement `waveform` to stream peaks into the requested number of buckets. Inject a controllable consumed-sample clock in player tests so that states and synchronization behavior are reproducible without a real audio device.
- **Caveats and pitfalls** VFR PTS cannot be inferred from an average FPS. Do not wait or allocate inside the audio callback. Seeking again after a pause must and need only show the target's first frame. Closing terminates all player processes, and observing a subscription must not keep the session alive.
- **Logging** `debug` logs open, seek request coalescing, end of stream and cancellation, with session ID, sequence number, media time, duration and stable error code. No source paths or sample content.
- **i18n** No business copy. UI-22 maps media device errors and player states.
- **Tests** `playback.rs` verifies audio/video sync against a virtual device clock, discarding stale frames on rapid seeks, the last frame, pause, rate change, looping, video and audio-only, resources returning to zero on shutdown, and waveform peaks. At least one case uses real VFR media generated by M1 rather than an all-fake decoder.
- **Completion criteria** `cargo test -p media --test playback --locked` succeeds. Real output devices and on-screen presentation are completed according to the three-platform requirements of UI acceptance.

### M3 Typed media tools and frame analysis

- **Purpose** Let the UI safely submit media processing requests and receive complete artifacts and shot reports that `app` can publish uniformly.
- **Prerequisites** M1. Read `run` in `master:packages/nodes/videoNode/src/components/videoActions.vue`, `runPicture` in `master:packages/nodes/videoNode/src/videoPicture.ts`, `runProductionTool` in `master:packages/nodes/videoNode/src/videoProductionTools.ts`, `analyzeVideo` in `master:packages/nodes/frameAnalysisNode/src/videoAnalysis.ts` and `createSceneDetector` in the adjacent `sceneDetector.ts`. Keep the old argument bounds, cropping and report fields.
- **Files** Fill `crates/media/src/tools.rs` and `crates/media/src/scene_detection.rs`; create `crates/media/tests/tools.rs` and also `crates/media/tests/fixtures/frame_analysis_manifest.json` holding the redacted shape of an old report. If `master` has no versioned report sample, build an equivalent synthetic fixture from its `analyzeVideo` output fields and state explicitly that it is synthetic data.
- **Interfaces** Implement [media tools and frame analysis](../../architecture/modules/media.md#media-tools-and-frame-analysis) and `MediaEngine::run_tool`, the `MediaToolOutput` assembly and `MediaToolProgress` advancement from the public contract. M3 uses the fixed argument types and input wrapper defined by M1.
- **Steps**
  1. In `tools.rs`, match every `MediaTool` exhaustively and first validate the source, ranges, second input, artifact target and cancellation. Derive fixed arguments and staging file names from the request, use exclusive creation, and hand directory cleanup back after any abnormal termination.
  2. `scene_detection.rs` implements the old shot detection and actual sampling on low-resolution frame-by-frame VFR PTS, streaming away already processed samples; `tools.rs` exports only the selected artifacts and assembles the old-format manifest and the typed report.
  3. Validate every artifact's size and type individually, then return the report and result manifest in one go. Cancellation, limit violations, a dead process or a missing artifact must not return partial success. The source video, source audio track or subtitles are never overwritten in place.
- **Caveats and pitfalls** Color, time and paths come only from validated arguments. Subtitle timing reads and writes SRT/VTT data and never executes a shell or user-supplied filters. Artifact grouping, canvas writes, paid retakes, AI descriptions and file transcription are assembled by `app`; the media tools themselves call no provider and modify no project.
- **Logging** Log task type, stage, artifact count, duration, exit code and stable error code. Never log subtitles, report content, raw FFmpeg logs or file paths.
- **i18n** No business copy. UI-22 maps `media.probing`, `media.analyzing`, `media.exporting` and `media.transcoding`, plus invalid argument, decoding and encoding errors.
- **Tests** `tools.rs` uses synthetic input to verify current/first/last frame, audio extraction, splitting, trimming, speed change, color adjustment, timing correction, shot detection and multi-artifact reports. Cover type/range rejection, compatibility of old report byte fields, audio-only requests, missing audio tracks, cancellation, output limits and that source data is not overwritten.
- **Completion criteria** `cargo test -p media --test tools --locked` succeeds, including real local FFmpeg execution and assertions on reproducible output.

### M4 Preview video encoding

- **Purpose** Provide a verifiable frame-by-frame MP4 encoding interface for [Previz video export](../../architecture/modules/previz.md#export).
- **Prerequisites** M1, reusing the verified FFmpeg process wrapper and probing. Read `previsFps` and `renderProgramVideos` in the legacy scene node's export rendering and `getFilmSize` in its camera document on `master`; keep 24 fps, the frame aspect, the long edge and even dimensions.
- **Files** Fill `crates/media/src/video_export.rs`; create `crates/media/tests/video_export.rs`.
- **Interfaces** Implement `MediaEngine::encode_rgba_video` from [preview video encoding](../../architecture/modules/media.md#previz-video-encoding), consume frames one by one through `RgbaVideoFrames` and return one `MediaArtifact`.
- **Steps**
  1. In `video_export.rs`, validate the frame aspect, the exclusive staging directory and cancellation. The encoder always uses raw RGBA input, 24 fps, H.264, `yuv420p` and `faststart`, and the output carries no audio track.
  2. Validate the sequence number and length of every frame, and read the next frame only after the current one has been written. Wait for a clean terminal state and a successful encoder exit within a bounded time, then verify the artifact's frame rate, frame count and dimensions with FFprobe.
  3. On cancellation or failure, close the pipes and kill the process tree; the caller finishes cleanup of the directory. Return the staging file only after verification passes.
- **Caveats and pitfalls** EOF must be confirmed as a successful terminal state through the adapter. Portrait and 4:3 aspects must not reuse a fixed 1920×1080 sequence. Accept only composed pixels, with no external file or network input.
- **Logging** Log dimensions, frame count, duration and error code; never log any frame's pixels or file paths.
- **i18n** Reuse the stable codes for missing FFmpeg, encoding failure, limits and cancellation; UI-25 maps them.
- **Tests** Export a short sequence with a bounded fake frame source and the local FFmpeg, and verify MP4, 24 fps, dimensions, frame count and order. Cover the source disconnecting early, frame number jumps, invalid pixel length, an empty sequence and cancellation.
- **Completion criteria** `cargo test -p media --test video_export --locked` succeeds and the tests actually run FFmpeg.

## 7. Final acceptance

```sh
cargo fmt --check
cargo build -p media --locked
cargo clippy -p media --all-targets --locked -- --deny warnings
cargo test -p media --locked
cargo metadata --locked --no-deps --format-version 1
git diff --check
```

All commands succeed. The metadata confirms that the workspace direct dependencies are only `types` and `logging`. Verify the contracts for probing, preview, playback, tool invocation, errors and cancellation item by item. Evidence exists for media end-to-end artifacts and for reading and writing old reports; real windows, audio devices and platform process trees are proven separately by three-platform run records. All cross-layer publication and canvas undo are verified in app and UI integration tests.
