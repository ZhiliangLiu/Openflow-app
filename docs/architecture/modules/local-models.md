# `local-models`

> Priority: P2　Owning agent: unassigned　Type: business crate　Location: `crates/local-models/`

## Responsibilities

AI models that run on the user's computer: model catalog and downloads, inference sessions, and pre/post-processing for each kind of task. **Runs in-process**: it starts no child processes and no local services.

- **Model catalog**: model ID, name, version, file name, size, SHA-256, download addresses from multiple sources, dependent resources.
- **Model file management**: download (multi-source fallback, resume, progress, verification), install, delete, status queries, change notifications.
- **Inference runtime**: ONNX (`ort`) session management, execution backend selection (CPU, CoreML, DirectML, CUDA), session cache and reclamation.
- **Tasks**: image (matting, upscaling, depth estimation, normals, contours and line art, inpainting, face and hand detection, portrait segmentation), video (frame interpolation, upscaling, matting, tracking), audio (speech to subtitles, denoising, vocal separation, dialogue pause tightening).
- Every task returns uniform task events (progress, cancellation, result).

## master reference

Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Drop |
|---|---|---|---|
| `apps/server/src/utils/localModel/catalog.ts` | Model catalog `modelAssets`: each entry has `id`, `name`, `displayName`, `version`, `fileName`, `size`, `sha256`, `sources[]`; listed models: `teed`, `animeFace`, `palmDetection`, `handPose`, `anime4kFast/Balanced/Quality`, `rife` (4.25 Lite), `faceDetection`, `personSegmentation`, `realEsrgan` (×4), `depthAnything` (V2 Small), `ormbg`, `migan`, `whisper` (Base Q5_1), `whisperRuntime` (Windows x64 only), and the matting normals, speech denoising and video production resources under `assets/` | **All IDs, file names, sizes, SHA-256 hashes and sources** (files the user has already downloaded are identified by `fileName` and hash and must keep working); source fallback order (Hugging Face, ModelScope, mirror, official) | The messages of `markMessages` (become localization keys in `ui`) |
| `.../assets/sources.ts`, `mattingNormals.ts`, `speech.ts`, `videoProduction.ts` | Source construction (`huggingFaceSources`, `modelScopeSource`, `githubSources`) and the definitions of each resource | Source lists and pinned revisions (against supply-chain drift) | None |
| `.../runners.ts`, `onnx/runner.ts`, `onnx/localModelProcess.ts`, `onnx/format.ts` | Inference runners: `configureModelRunners`, `getDeploymentModelRunner`; ONNX runs in a **separate process** (`process.on("message")`), a message protocol carries tensors, and the process exits when the connection drops | Runner selection semantics; tensor format handling (`format.ts`); session close semantics | The separate process and IPC (the native version runs in-process, see Design) |
| `apps/server/src/utils/localModel/index.ts`, `apps/server/src/utils/localModel/pluginCatalog.ts`, `apps/server/src/utils/localModel/pluginChanges.ts` | `assetPathFor`, `isInstalled`, `installModel` and the plugin model catalog | The `model/` layout, size and SHA-256, and plugin model identity and version isolation | The installation dependencies of the old JS runner |
| `apps/server/src/utils/localModel/audio/speech.ts`, `apps/server/src/routes/localModels/processAudio.ts` | `processSpeech`, `tighten` and the `tightenSpeech.pauseMs` validation | The 200–2500 ms pause threshold, the Silero VAD frame mapping, stitching of the original stereo segments, and the no-dialogue error | The HTTP shell |
| `apps/server/src/utils/localModel/audio/whisper.ts`, `audio/deepFilterNet.ts`, `audio/separation.ts` | `transcribeSpeech`, denoising and vocal separation | Subtitle timelines, and segment stitching for denoising and separation | The command-line wrapper around local inference; media decoding still goes through `media` |
| `.../image/handPose.ts`, `materialNormals.ts`, `parts.ts`, `upscale.ts` | Hand pose, material normals, face parts, upscaling | Pre/post-processing (scaling, normalization, tiling, stitching, thresholds) | None |
| `.../video/processing.ts` | Video frame processing pipeline | The frame-level pipeline and progress | None |
| `apps/server/src/routes/localModels/` | Routes: catalog, download, delete, run | Business behavior: downloads are cancelable, installation requires verification, deleting a user model requires confirmation | The route shell |
| `packages/nodes/videoNode/src/` (`rifeFrames.ts`, `portraitMatting.ts`, `subtitleRepair.ts`, `videoTracking.ts` etc.), `packages/nodes/imageNode/src/` (`handPose.ts`, `imageInpaint.ts`, `materialNormals.ts`) | **Node-side algorithms**: post-processing done directly in the front end | The algorithms themselves (the parts bound to the `ui` canvas are counted separately) | The parts coupled to Vue |

## Boundaries (what it does not do)

- `app` passes in the application data root; through `ModelStore` it hands the staging of models, publication of verified files and confirmed deletions to `workspace`.
- **No interface**: the model management page, progress bars and selection are in `ui`.
- **No cloud inference** (that is in `providers`).
- **No video decoding or encoding** (that is in `media`): the input is already decoded frames or samples, and the output is frames or samples. `app` connects `media` to this module.
- **No dependency on other business crates**.

## Allowed dependencies

Internal: `types`, `logging`. Third-party:

| Purpose | Choice | Notes |
|---|---|---|
| ONNX inference | `ort` (ONNX Runtime bindings) | Execution backends are enabled per platform |
| Speech recognition | `whisper-rs` (whisper.cpp bindings) | In-process; replaces the old Windows executable |
| Denoising | The official DeepFilterNet Rust library (`deep_filter`, evaluation license) | Or run its ONNX export through `ort` |
| Tensors | `ndarray` | Pre/post-processing |
| Images | `image`, `fast_image_resize` | |
| Downloads and verification | `reqwest`, `sha2` | Resume and verification |
| Async | `tokio` | |

## Design

### In-process inference

ONNX runs in-process to avoid transferring tensors across processes; the price is that a crash in the inference library takes the application down with it:

- Inference runs on background threads. Each ONNX call uses its own `RunOptions` and `Session::run_with_options`; cancellation calls `RunOptions::terminate` from another thread. Whisper queries the task's cancellation state through `FullParams::set_abort_callback_safe`. Cancellation is still checked before and after every segment, cancelled output is discarded, and the resources of that inference call are released only after the background call actually returns. Cancellation latency is measured per platform with the CPU and the enabled acceleration backend. [ORT Session](https://docs.rs/ort/latest/ort/session/struct.Session.html) · [Whisper FullParams](https://docs.rs/whisper-rs/latest/whisper_rs/struct.FullParams.html)
- Session cache: cached by (model ID, backend), reclaimed after an idle timeout; when memory exceeds the budget, the least recently used entries are evicted.
- Crash isolation: if the risk is unacceptable, an optional "child process mode" could be kept, but that conflicts with the "no child processes" decision and needs owner confirmation (see Open questions).

### Download and installation

Every model has a list of sources, tried in order with fallback on failure; resume is supported (`Range`); the download goes to a temporary file, is verified against SHA-256 and size, and is installed only on success; on failure the temporary file is deleted. The application data root is the parent directory of the selected `settings.json`. Built-in models live at `model/<fileName>`; plugin models live at `model/plugins/<SHA-256(model ID + ":" + content SHA-256)><original extension>`. Recognition requires a regular file, the exact size, the content hash and the current catalog declaration. Old runtime libraries and unrecognized files are kept. Downloads are cancelable and report progress through `TaskEvent`; catalog changes notify `ui` through a subscription.

### Tasks

Each kind of task takes frames or samples and parameters and returns frames, samples or a structured result. Pre/post-processing follows the old rules. Dialogue pause tightening uses Silero VAD on 16 kHz mono, 512 samples per frame with 64 points of context from the previous frame and recursive state. Detection uses the old 0.50 onset, a pause decision below 0.35, a minimum of five frames, and three frames of margin on each side. The detected ranges are mapped to the original 48 kHz stereo PCM and written to `dialogue.wav`. When no keepable dialogue is detected, it returns `local_models.no_speech`.

## Contracts

### Provided

```rust
pub struct LocalModels { }
impl LocalModels {
    pub fn new(config: LocalModelConfig) -> Self;
    pub fn catalog(&self) -> Vec<ModelItem>;
    pub fn subscribe(&self) -> CatalogChanges;
    pub fn install(&self, model: ModelId, cancel: CancellationToken) -> LocalTask<()>;
    pub async fn remove(&self, approval: ModelRemoval) -> Result<(), LocalModelError>;
    pub fn run_image(&self, task: ImageTask, cancel: CancellationToken) -> LocalTask<ImageOutput>;
    pub fn run_video(&self, task: VideoTask, frames: FrameSource, cancel: CancellationToken) -> LocalTask<VideoOutput>;
    pub fn run_audio(&self, task: AudioTask, cancel: CancellationToken) -> LocalTask<AudioOutput>;
}

pub type LocalTask<Output> = (TaskId, impl Stream<Item = TaskEvent<Output>>);

pub struct ModelItem {
    pub id: ModelId,
    pub name: String,
    pub version: String,
    pub file_name: String,
    pub size: u64,
    pub installed: bool,
    pub installing: bool,
    pub can_run: bool,
    pub required: Vec<ModelId>,
    pub progress: Option<DownloadProgress>,
}

#[non_exhaustive]
pub enum ImageTask { Matting, Upscale { scale: u32 }, Depth, Normals, Lineart, Inpaint, FaceParts, HandPose, FaceDetect, PersonSegment }

#[non_exhaustive]
pub enum VideoTask { Interpolate { factor: u32 }, Upscale, Matting, Track }

#[non_exhaustive]
pub enum AudioTask { Transcribe { language: Option<String> }, Denoise, SeparateVocals, TightenSpeech { pause_ms: u16 } }
```

- `ModelItem.name` and version are technical names (such as `Real-ESRGAN`, `×4`); the **interface name** ("图片与视频高清放大", image and video upscaling) is mapped by `ui` through a localization key derived from `ModelId`.
- `ModelId` reuses the old ID strings (`teed`, `realEsrgan`, ...).

### Required ports

| Port | Implemented by | Purpose |
|---|---|---|
| `ModelStore` | `app` (through `workspace`) | List installed files, install downloaded temporary files, delete; writes follow the data directory rules outside the workspace |
| `PluginModelCatalog` | `app` | Additional model catalog provided by plugins (the old `pluginCatalog.ts`) |

Tests use an in-memory fake `ModelStore` and a local fake download server.

### Events and errors

`LocalModelError` (stable codes): `local_models.not_installed`, `local_models.download_failed`, `local_models.checksum_mismatch`, `local_models.unsupported_backend`, `local_models.out_of_memory`, `local_models.invalid_input`, `local_models.no_speech` (no keepable dialogue), `local_models.inference_failed`, `local_models.cancelled`. Progress stage codes: `downloading`, `verifying`, `installing`, `loading`, `running`.

### Data formats

- Model files: the old directory layout; file names and hashes must match the catalog; unknown files are kept, not deleted.
- Catalog data: built into this crate (Rust constants or JSON shipped with the package), with the same fields as the old `ModelAsset`; the plugin catalog is merged through the port.
- Subtitle output: the timeline format matches the old version (as defined by `whisper.ts`).

### Concurrency and threading

Tasks run on a background thread pool; concurrent calls for the same model follow the borrowing and execution backend limits of the chosen ORT API, and each inference has its own run options; the global concurrency limit and memory budget are set by configuration. Methods do not block the calling thread.

### Stability

Task enums and errors are `#[non_exhaustive]`; adding a model means adding a catalog entry and a task variant.

## Requirements on other modules

- `app` connects frames decoded by `media` to `run_video` and saves the output; it provides `ModelStore`.
- `ui` maps `ModelId` to a localized name and description, and the management page displays `ModelItem`; deleting a model requires user confirmation (`ModelRemoval` is created by `app` after confirmation).
- Logging: model ID, backend, input size, duration, peak memory; input content is never logged.

## Acceptance and testing

The acceptance items are below. Run `cargo test -p local-models` without network access (a local fake server) and with small fake ONNX models or fixed small models:

- **Catalog**: the ID, file name, size and SHA-256 of every entry match the old `catalog.ts` item by item (compare with a table exported from master by script); source order.
- **Download**: multi-source fallback, resume, deletion of the temporary file on verification failure, cancellation, monotonic progress, deduplication of concurrent downloads of the same model.
- **Installation and recognition**: model files already present in the old directory are recognized as installed; files whose hash does not match are not recognized.
- **Inference**: one set of fixed input/output snapshots per task kind (small images, short audio), matching the old version's results within tolerance (old results are generated from master and stored as fixtures); seamless stitching of tiles; with a controllable long call, verify active cancellation of ORT and Whisper, the cancellation error, discarding of late results, task exit and resource release.
- **Memory**: session cache eviction; oversized input returns `out_of_memory` instead of crashing.
- **Dialogue pause tightening**: fixed mono VAD probabilities and stereo fixtures verify both sides of the threshold, short dialogue, segment edges, left and right channels, no dialogue, and cancellation. Compare ranges and WAV duration against the old model output.
- **Subtitles**: recognition results and timeline format for fixed audio.
- **Backends**: execution backend selection and fallback (use the GPU when present, fall back to CPU otherwise), which must be verified on each platform.
- **Logging**: no input content reaches `info` or above.

## Open questions

- **In-process or child-process inference** (owner decision only): in-process is simplest but a crash takes the application down; disallowing child processes is a settled decision. Recommendation: stay in-process with input size and memory limits, and observe the crash rate during phase 0.
- **Execution backends**: whether CoreML, DirectML and CUDA all need support, and how the bundled ONNX Runtime dynamic libraries are distributed and how large they are.
- **DeepFilterNet and Demucs**: the licenses and availability of the libraries, and whether to switch to ONNX-exported models.
- **Plugin model catalog** format and security (download source allowlist).
- **Node-side algorithms** (frame interpolation, subtitle repair, tracking): which stay in `ui` and which move into this module, to be determined after reading the corresponding files under `packages/nodes/*`.
