# `app`

> Priority: P0 (first save chain), P1 (tasks)　Owning agent: unassigned　Type: business crate (composition root)　Location: `crates/app/`

## Responsibilities

The composition root, with no GPUI: it holds application state, assembles all business modules, implements the ports defined by each module, orchestrates cross-module flows, and exposes **one** interface-facing API to `ui`. It can run integration tests headlessly.

- **Startup and shutdown**: initialize `logging`, open the `workspace`, construct each module and inject the port adapters; on shutdown, stop tasks, save and stop `logging` last, in that order.
- **Projects and canvas sessions**: open and close projects, manage the `CanvasSession` of each open canvas, and handle saving, conflict detection and unsaved-content protection.
- **Port adaptation**: connect one module's needs to another module (see the table below).
- **Flow orchestration**: media generation (`providers` → `workspace` → `canvas`), Agent tools (`agent` → `canvas`/`workspace`/`media`/`connectors`), import and export, document saving, plugin installation.
- **Task center**: registration, progress aggregation, cancellation and result delivery of all long tasks (`TaskEvent`), providing re-readable tasks and pending interaction state.
- **Settings**: read and write global and project settings, and distribute configuration changes to each module.
- **Interface-facing API**: `AppHandle`, whose methods are commands and queries and whose events are `AppEvent`; it contains no GPUI types.


## master reference

`app` migrates business orchestration that is spread across the desktop shell, services and front-end state. Paths are relative to the repository root; view them with `git show master:<path>`.

| Path | Content | Keep | Drop |
|---|---|---|---|
| `apps/web/src/pages/workspace/panels/canvas/index.vue`, `apps/web/src/pages/workspace/panels/canvas/canvasHost.vue` | `saveCanvas`, `scheduleCanvasSave`, `flushCanvasSave`, `flushSave`, `ensureCanvas`, `performFileAction`, `checkNodeResources` | 500 ms trailing debounce for saving, writes in order, and an old snapshot completing must not clear newer edits. An opened canvas is kept until the project is left. Coordinate saving across rename, move and delete; asset paths still held by active tasks or undo history must not be moved. | Vue lifecycle and reactive state |
| `apps/web/src/pages/workspace/index.vue`, `apps/server/src/routes/workspaces/files/write.ts` | `flushSave`, leave-project guard, `expectedRevision` of write requests | Finish in-flight writes before switching, and keep the current edits on failure. Native canvas saving also compares content revisions. | Vue route guards and the HTTP shell |
| `apps/server/src/utils/workspace/files.ts`, `apps/web/src/pages/workspace/panels/canvas/canvasFiles.ts` | `removeWorkspaceFile`, `hasCanvasFile`, `findRemainingCanvas`, `copyCanvasFiles` | A project keeps at least one canvas; exclude `assets`, `.agent` and the path being deleted; copy and update asset references before saving file copies. | The HTTP file interface |
| `apps/web/src/stores/workspace.ts`, `apps/web/src/stores/settings.ts` | `useWorkspaceStore`, `settingsStorage` | Restore the recent projects and scenes of `settings.stores["openflow.projectList"]`, and keep other settings when updating one item. | Pinia and web caching |
| `apps/server/src/agent/bridge/canvas.ts`, `apps/server/src/agent/bridge/question.ts` | `createCanvasContext`, `finishCanvasCall`, `createQuestionContext`, `answerQuestion` | Tool arguments and call ownership; a question can be suspended, its answer validated and then resumed or cancelled. A reply completes only the active question in the project it belongs to. | HTTP transport |
| `apps/server/src/utils/media/tasks.ts`, `apps/web/src/pages/workspace/panels/canvas/useMediaToolResults.ts` | `start`, `status`, `cancel`, `wait`, `getSnapshot` | The same task state can be queried by ID. Media results do not enter normal canvas snapshots before they are complete and usable on the canvas. Keep resumable task semantics; see [providers](providers.md) for details. | HTTP polling and the old server-side billing wrapper |
| `apps/desktop/src/index.ts`, `apps/desktop/src/connection.ts`, `apps/desktop/src/protocol.ts` | `dataDirectory`, `createDesktopConnection`, `parseInstallUrl` | Development mode uses the repository's `data/`. Attach automation scheduling to the application lifecycle, and keep the install link queue and confirmation semantics. | Electrobun, WebView and the local listening port |
| `apps/web/src/pages/home/index.vue`, `apps/web/src/stores/workspace.ts` | `createProject`, `openProject(path, previousDirectory)`, `removeProject`, `pendingAgentMessage` | Choose an empty folder to create a project with exclusive writes of `画布1.json` (canvas 1.json, the legacy canvas file; empty canvas `{"openflowCanvas":true,"nodes":[],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}`); the entry point with a prompt requires the folder to be empty; when a folder is missing, reselect it and replace the original item in the recent list; remove a project from the recent list; carry the prompt and attachments into the new project as a pending message. | Pinia, routing and loading animations |
| `apps/web/src/pages/workspace/index.vue` | `onBeforeRouteLeave`, `saveBusy` | Refuse to leave while canvas operations are unfinished; when saving fails, the user chooses to stay or to discard unsaved changes and leave. | Vue route guards |
| `apps/server/src/routes/workspaces/{check,clone}.ts`, `routes/workspaces/files/{export,reveal,link,stream,importImage,copy,mkdir}.ts`, `apps/server/src/utils/workspace/{download,chatImages}.ts` | Directory check, project package clone (HTTPS, 512 MB, 20 000 entries, 300 seconds), project export ZIP (1 GB, 10 000 entries), reveal in the file manager, signed file links and streams, chat image import (20 MB, 30 seconds, magic-number detection of PNG/JPEG/WebP/GIF/AVIF/BMP, SHA-256 by URL cached under `assets/chatImages`), copy, create directory | All behavior is kept; the entry points are in [Legacy route entries](#legacy-route-entries). | The HTTP shell, signed links and Range streaming: the native view reads validated files directly |
| `apps/server/src/routes/desktop/{openUrl,saveFile,selectSaveFile,providerFile/*}.ts`, `apps/desktop/src/saveFile.ts` | Open external links, a one-time token that selects a save location before writing, file name validation (≤240 characters, no path or control characters, no trailing dot or space), selection of legacy `.ts` provider files | Link and file name validation, a single save dialog, and a save location that authorizes exactly one write. Legacy provider file selection is used only for catalog registration in [providers](providers.md) and does not read source code for execution. | The HTTP round trip through the token broker |
| `apps/server/src/routes/workspaces/files/read.ts` (`snapshot`, `maxBytes`), `readTextSnapshot` and `writeTextSnapshot` in `apps/web/src/lib/workspaceFiles.ts`, `createDocumentSession` in `apps/web/src/pages/workspace/panels/document/documentSession.ts` | Text snapshot reading (at most 20 MiB, detecting `utf-8`, `utf-8-bom`, `utf-16le` and `utf-16be` by BOM, strict decoding, treating any `\0` as binary), and write-back with `expectedRevision` in the original encoding | The size limit, encoding detection and write-back that preserves the encoding, refusing to open what cannot be decoded without changing the original file, and binding a save to the revision at open time; see [Document sessions](#document-sessions) | The HTTP shell and the SHA-256 revision string (replaced by `FileRevision`) |
| `getAssetsDirectory`, `writeAssetFile`, `createAssetDirectory`, `moveAsset`, `removeAsset`, `importAssetFile` and `queryAssets` in `apps/server/src/utils/assets/index.ts`; `apps/server/src/routes/assets/{list,mkdir,read,remove,rename,save}.ts` | Global asset library: `assets/` under the data directory, 100 MB per file, moving a folder must not enter its own subtree, queries paginate at most 50 items per page, scan at most 2000 items per page, match names and paths case-insensitively by substring, and go at most 64 levels deep | The root location, limits, move and delete rules and query semantics; see [Global asset library](#global-asset-library) | The in-process cursor table and the HTTP routes |
| `importCanvasSource`, `importCanvasFiles` and `getCanvasFileType` in `apps/web/src/pages/workspace/panels/canvas/canvasDrop.ts`; `uploadNodeFile` in `packages/nodeScaffold/src/workspaceFiles.ts`; `saveAsset` and `uploadFiles` in `apps/web/src/pages/workspace/panels/canvas/components/assetLibrary.vue` | Putting assets or external files onto a canvas: classify by MIME and extension into image, audio, video and text, copy to `assets/<node ID>/<UUID>.<extension>` and create a `remote-<kind>Node`, offset each of several files by 32 px, and embed text files as `textSnapshot`; saving node output to the asset library: in batch mode name by label with a ` (n)` suffix, without overwriting existing files | The node types, data fields, on-disk paths, offsets, and that one item failing does not affect the rest; see [Global asset library](#global-asset-library) | Browser drag-and-drop data types and `File` objects |
| `customProviders`, `getMediaCostReminder`, and the `customProviders` and `mediaProviderConfigs` fields written on save in `apps/web/src/stores/settings.ts`; `fetchModels` and the request header and URL validation in `apps/web/src/components/settings/panels/languageModel/addCustomProviderDialog.vue`; `apps/web/src/components/settings/panels/mediaModel/index.vue` | Add, modify and delete text providers and fetch model lists; media provider configuration and deletion of legacy `.ts` providers; the cost reminder `mediaCostReminders.<provider ID>` (`remindersEnabled` defaults to true, `reminderAmount` defaults to 30) | The settings keys and fields, validation rules, and the defaults and trigger conditions of the cost reminder; see [Provider and model settings](#provider-and-model-settings) | The server-side cache for fetching `aiModels`, multi-tenant fields, media provider source editing |
| `useNodeGeneration` in `packages/nodeShared/src/useNodeGeneration.ts`, `confirmMediaCost` in `apps/web/src/lib/mediaCostReminder.ts`, `generateText` in `packages/nodes/textNode/src/index.vue`, `handles` and `node.data` in `packages/nodes/*/src/index.vue` | Node-level generation: the task states of media nodes (`submitting`, running, interrupted, result unknown, failed, cancelled) and when they are saved; text nodes stream generation into the body by `prompt`, `model` and incoming-edge references; asking for confirmation when the quoted total exceeds the reminder value | The input ports and data fields of each node kind, not submitting when referenced content is missing, and the cost confirmation semantics; see [Canvas run orchestration](#canvas-run-orchestration) | Vue composables and in-node tool registration |
| `removeConversation` in `apps/web/src/components/agent/index.vue`, `renameHistory` in `apps/web/src/components/agent/menu.vue` | Renaming and removing history conversations (deleting `.agent/sessions/<file>`) | Renaming, and returning to an empty conversation after removing the current one; see [UI support interfaces](#ui-support-interfaces) | File name regex validation becomes `SessionFile` validation |
| `findMatches`, `search`, `replaceSelected` and `isCanvasText` in `apps/web/src/pages/workspace/panels/document/components/workspaceSearch.vue`; `replaceSearchFile` in `apps/web/src/pages/workspace/panels/document/index.vue` | Workspace on-disk full-text search (literal matching, case toggle, skipping known binary extensions / content containing `\0` / unsupported encodings / canvas JSON / files over 2 MiB; hard limits of 1000 directories, 1000 files, 20 MiB of text and 500 matches; cancellation returns partial results and the first 5 read errors) and per-file replace (verifying the original text and revision, skipping over-limit files, rejecting canvas JSON, and not rolling back completed files when stopped) | Match semantics, the various skip rules, the four hard limits, partial results, no rollback on cancellation, and the per-file result categories; the native version intentionally also skips `.agent/` (case-insensitive) to avoid searching or replacing internal session data; see [Project full-text search and replace](#project-full-text-search-and-replace) | Vue dialog state and the pure front-end serial HTTP scan |
| `readDocument`, `saveDocument`, `isMemoryEnabled` and `maxDocumentLength` in `apps/server/src/utils/personalization.ts`; `apps/server/src/routes/settings/personalization/{get,save}.ts`; `createAgentResources` in `apps/server/src/agent/runtime/resources.ts`; `deleteMemory` in `apps/web/src/components/settings/panels/personalization/index.vue` | Reading and writing `AGENTS.md` and `memories/memory.md` under the data directory (20 000 character limit, stripping a UTF-8 BOM on read, rejecting symbolic links and non-regular files, and not overwriting on a revision conflict), the `personalization.memoryEnabled` switch (default `true`) and clearing local memory | The file locations, the 20 000 character limit, BOM stripping, symbolic link and file type validation, revision conflict semantics, and that disabling `personalization.memoryEnabled` injects no memory and deletes no file; the native version deletes memory through `workspace` (idempotent success when missing) and no longer writes an empty placeholder file; see [Personalization documents and local memory](#personalization-documents-and-local-memory) | HTTP routes, the `x-openflow-workspace` header and direct `node:crypto` file operations |
| `queryMentionNodes`, `mentionNodeOutputs`, `createCanvasMention` and `mentionAssetType` in `apps/server/src/agent/mentionSources.ts`; `listMentionCanvases`, `queryStoredMentionNodes`, `storedMentionOutput` and `selectMentionAsset` in `apps/server/src/agent/mentionFiles.ts`; `apps/web/src/components/agent/mentionMenu.vue` | Paged `@` mention candidates (nodes of the current canvas, the list and nodes of other canvases, directories and files of the global asset library; 20 per page by default, at most 50, scanning at most 2000 nodes per page; at most 2 offline canvases cached / 256 MiB; the cursor binds the revision and query text) and resolving them into an `AgentMention` (text at most 400 000 bytes / 100 000 characters, assets non-empty and at most 100 MiB) | Source partitioning, label truncation and output expansion rules, pagination and scan limits, cursor invalidation conditions, mention size limits and the resolved shape; see [UI support interfaces](#ui-support-interfaces) | HTTP routes and Vue virtual list state |
| `renameProject` and `exportProject` in `apps/web/src/pages/home/pages/projects/index.vue`; `apps/web/src/stores/workspace.ts` | Renaming in the project list (changes only the registered display name; blank names are rejected), exporting an unopened project to a ZIP, and sanitizing the suggested export file name (illegal and control characters become `_`, truncation at 120 characters, trailing dots and spaces removed, and an empty name or Windows reserved name falls back to `Openflow` plus `.zip`) | The display name update rules, lease-free read-only export of unopened projects, and the file name sanitization regex and reserved name list; see [UI support interfaces](#ui-support-interfaces) | Axios / Blob download wrappers and browser save triggers |
| `nodeToolPermissionsSchema` and `isNodeToolAllowed` in `packages/tools/canvas/src/runtime.ts`; `agentNodeTools` in `apps/web/src/stores/settings.ts` | The settings key `agentNodeTools`: `allowImage`, `allowVideo`, `allowAudio` (all default `true`) and `imageToolNames`, `videoToolNames`, `audioToolNames` (at most 100 names each, matching `^[a-z][a-zA-Z0-9]{0,63}$`); when checking a tool name, strip a leading `node:` and control the built-in `generateImage`/`generateVideo`/`generateAudio` and the corresponding additional lists separately | The exact settings key names, field defaults, name validation and the `node:` prefix stripping logic; see [Agent assembly](#agent-assembly) | Zod schema wrapping and Vue computed properties |

## Boundaries (what it does not do)

- **Does not draw and does not hold window or view state**: `ui` does. `app` does not depend on `gpui`.
- **Does not implement business algorithms**: canvas rules, provider protocols, the Agent loop and transcoding live in their own crates; `app` only assembles and orchestrates.
- **Does not write the disk directly**: all writes of user data go through `workspace`.
- **Produces no UI copy**: it emits only typed events and errors, and `ui` localizes them.
- **Interface business entry points** are provided through `AppHandle`, and the business data types the views need are re-exported by `app`.

## Allowed dependencies

Async work uses Tokio. All business crates are allowed (`types`, `logging`, `canvas`, `workspace`, `agent`, `providers`, `media`, `local-models`, `text`, `connectors`, `plugins`, `scene`, `previz`). `scene` provides offscreen rendering, and `previz` provides scene interfaces and consumer ports. `app`'s dependency graph is isolated from GPUI, `ui` and the general widget packages. Third-party dependencies are below.

| Purpose | Choice | Notes |
|---|---|---|
| Async | `tokio` | Task runtime |
| Event channels | `tokio::sync` (`mpsc`, `broadcast`, `watch`) | Pushing to `ui` |
| Serialization | `serde`, `serde_json` | Recovery records and legacy settings values that must be written to disk |
| Errors | `types`'s `AppError` | Returned directly by the public API; no separate error type is defined |
| File changes | Notifications provided by [workspace](workspace.md) | External change notices; saving still verifies the content revision |
| Project deletion | `trash` 5.4.1 | MIT; moves a project folder to the system Trash or Recycle Bin. macOS uses `DeleteMethod::NsFileManager` so deletion needs no Automation permission (2026-12-13) |

## Design

### Assembly diagram

```
ui ──AppHandle(commands/queries)──▶ app ──▶ canvas / workspace / providers / agent / media / ...
ui ◀─AppEvent(event stream)──────── app ◀── task events, port callbacks
```

### Port adaptation table

| Port (defined in) | Purpose | `app`'s adapter implementation |
|---|---|---|
| `CanvasTool` (`agent`'s `Tool` trait, `agent`) | Agent reads and writes the canvas | Convert arguments into `CanvasCommand`/`CanvasQuery`, and supply the selection, project canvas list and available node types that `CanvasQueryContext` needs. Edits enter the same undo stack, and the tool list and permissions are supplied by `app`. |
| `ToolProvider` (`agent`, takes a tool snapshot per run) | The tool set available to this Agent run | Aggregates canvas, `WorkspaceTool` (all platforms provide `read`, `ls`, `find`, `grep`, and non-read-only mode adds `write`, `edit`, `downloadImage`), `MediaTool`, connector and plugin tools. Connector tools include the MCP resource tools `list_mcp_resources`, `list_mcp_resource_templates` and `read_mcp_resource`, invoked through `McpConnection`'s resource interface and visible only for enabled and authorized servers. Authorization and connection revisions are fixed at the start of each run, and permissions and confirmations are decided by `app`. |
| `SessionStore`, `AttachmentStore`, `SkillCatalog`, `TeamCatalog`, `AutomationStore`, `Clock`, `QuestionSink` (`agent`) | Session and attachment persistence, skills, teams, time, and asking the user questions and approvals | The project session is written by `workspace` to `.openflow/sessions/`; attachments are saved per the session authorization. Automation configuration and claim state use `agentAutomations.json` in the data directory, and the scheduler holds a process-level exclusive lease on that directory. Register the question or approval first, then notify `ui` and wait for the answer; the replies to `approve` are only approve, deny and abort. |
| `ExecutionHost`, `WorkspaceFiles` (`agent`) | Execution environment for commands and patches, and the restricted file port | Assembled only on macOS. Returns the project root, the protected paths `.git/`, `.agent/`, `.openflow/` and `results/` (canvas files are no longer protected; a write returns a diagnostic from [semantic validation](project-model.md#format-design-for-llm-editing)), and a private temporary directory; `WorkspaceFiles` writes go through `workspace`'s atomic publication and revision comparison, paths are validated component by component, and paths outside the root or protected paths return an error. Other platforms do not set `execution_host`, so `agent` registers no command or patch tools. |
| `ModelResolver`, `ModelStream` (`agent`) | Resolve the model selection and open a model stream | `ModelResolver` is shared by automation, teams and sub-agents and resolves the provider and model from validated settings; `ModelStream` sends requests with `providers::TextClient`. |
| Remote team port (`agent`) | Delegate subtasks to an A2A remote team | After checking the team enabled state, connection identity and authorization, call `connectors::A2aClient`, and project the events as the sub-agent results of `agent`. |
| `RunAdmission` (`agent`) | Register sub-agent and automation runs | Check the parent run and its authorization, or the persistent claim and project permission. Bind the run to the application task and register `RunCompletion` before confirming the binding. Clean up the temporary registration on failure. |
| `MediaProviderPlugin`, `TaskCheckpointSink` (`providers`) | Plugin providers, task checkpoints | `plugins`'s `media-provider-plugin` world through `ProviderHandle`; the checkpoint of each `TaskId` is written atomically through `workspace`, failures are passed back to the provider, and observed remote IDs are kept in-process. |
| `FileCache` (`providers`) | File upload ID cache for text requests | Cache files live in the data directory and are read and written through `workspace`; the key includes the provider connection revision and stores no keys; expiry and invalidation retry rules are in [providers](providers.md) |
| Temporary sessions (`agent`'s `create_temporary` etc.) | One-off conversations without project files, used by entry points such as AI staging | Create a private directory for each temporary session through `PrivateTemporaryRoot::create_directory` and clean it up at the end; `previz`'s `AssistantPort` calls it, and the owner ID is assigned by `app`. |
| `ModelStore` (`local-models`) | Model file storage | Through the data directory of `workspace` |
| `HostServices`, `PluginStorage` (`plugins`) | Plugin host capabilities and storage | `AppPluginHost` and `DataPluginStorage` in `crates/app/src/adapters/plugin_host.rs`; configuration, node input and status, packages and the registry go through `workspace`; HTTP goes through `crates/app/src/adapters/plugin_http.rs`, where the host-constructed `PluginHttpCall` carries the call deadline, cancellation and effective grants and only granted HTTPS origins are reachable. Storage layout is in [plugins](plugins.md#data-format) |
| Approvals (`app`'s own, not a port) | Confirmations for launching external programs, non-loopback plaintext HTTP, MCPB installation and removal, and so on | Register the [pending approval](#connector-grants-and-approvals) with its owning object, then notify `ui`. Only the currently valid request can be resolved. `connectors` defines no port and does not call back. |
| `SceneStorage`, `AssistantPort`, `VideoExporter` (`previz`) | Scene persistence, AI staging, video export | Through `workspace`, save the scene and assets first, then update the canvas references. A failed save keeps the old references and originals. The assistant and export use `agent` and `media`. |
| Scene preview (`scene`) | Preview rendering and compositing | `app` passes the size and camera input to `scene`'s offscreen renderer and hands the preview frames to `ui` for compositing. See [scene](scene.md) for details. |
| Plugin interface (`plugins`) | Declarative description and interaction | `PluginCoordinator` in `crates/app/src/plugins_runtime.rs` holds installed generations. `AppHandle` exposes `plugin_inventory`, `inspect_plugin_package`, `confirm_plugin_install`, `set_plugin_enabled`, `revoke_plugin_grants`, `uninstall_plugin`, `plugin_deletion_target`, `delete_plugin_data`, `legacy_plugin_inventory`, `plugin_settings_view`, `plugin_settings_event`, `plugin_node_actions`, `plugin_node_statuses`, `invoke_plugin_node_action`, `cancel_plugin_node_action` and `cancel_plugin_node_status`. It publishes `AppEvent::PluginsChanged`, `PluginSettingsChanged` and `PluginNodeStatusChanged`. See [plugins](plugins.md) for details. |

Adapters live in `crates/app/src/adapters/<port>.rs`, one file per port, declared by `adapters.rs`; they are the part of `app` most in need of integration tests. Shared files (`app.rs`, `contracts.rs`, `adapters.rs`) are edited only by the scaffolding task, and each port task modifies only its own adapter file.

### Runtime and canvas slots

GPUI's executor does not run inside the Tokio runtime. `tokio::spawn`, `spawn_blocking`, `tokio::time` and `tokio::fs` panic when called outside a runtime ([`tokio::spawn` documentation](https://docs.rs/tokio/latest/tokio/task/fn.spawn.html#panics)), whereas `tokio::sync` locks and channels do not depend on a runtime. `Shared` therefore holds a `tokio::runtime::Handle`, provided by `AppConfig::with_runtime`; when it is not provided, `App::start` takes `Handle::try_current()` and returns `app.runtime_unavailable` if that fails. The rules:

- An asynchronous `AppHandle` method calls `runtime.spawn(...)` first and then awaits the `JoinHandle`; the `JoinHandle` does not depend on the caller's executor. Timers, `spawn_blocking` and file operations in the method body all run in this task.
- Synchronous methods (`subscribe`, `canvas_view`, `task`, `cancel` and so on) must be O(1): they start no tasks, use no timers and perform no I/O.
- The save debounce timer is created in a runtime task, not on the caller's thread.

Each open canvas corresponds to one `Arc<CanvasSlot>`, stored in a `HashMap<CanvasId, Arc<CanvasSlot>>`:

| Field | Notes |
|---|---|
| `session` | `tokio::sync::Mutex<CanvasSession>`; canvas commands and reload are serialized inside this lock |
| `published` | `std::sync::Mutex<Arc<CanvasView's shared snapshot>>`, replaced inside the slot lock after each commit; the lock is held only to copy the pointer |
| Save state | That canvas's disk revision, pending project transaction and conflict and error state |

`canvas_view` and save snapshots read `published`, an O(1) `Arc` clone that relies on [canvas](canvas.md)'s copy-on-write `Arc<CanvasDocument>` snapshots. The lock order is fixed: slot lock first, then global state lock; the global state lock is used only to allocate sequence numbers, publish events and read or write project registrations, and while it is held no canvas command is called, no I/O is performed and no `await` occurs. A long command on one canvas does not block other canvases, nor does it block `subscribe` and `canvas_view`.

### Project opening and locks

The semantic cutover validates `openflow.toml` together with the local repository. Compare the manifest's `id` with the registered path of the recent project; on a conflict, the user chooses to open it as a copy or relocate it. After the identity and lease are confirmed, restore the applicable journal, then start semantic discovery and the watcher. Legacy projects are refused before any write and never enter the registry. When the user issues an AI migration instruction, create a new authorized target project and mount the old directory as a read-only source, then start an Agent turn with the built-in guide loaded; the source takes no part in the write queue or recovery. The migration performs a managed import from the mapping the Agent submits and an adoption the user confirms, reusing the new project's checkpoints. See [AI migration of legacy projects](project-model.md#ai-migration-of-legacy-projects). The index covers every managed file, independently of open panels. See [Project directory and manifest](project-model.md#project-directories-and-the-manifest).

The lock directory is resolved by the pure function `lock_directory(environment: &DirectoryEnvironment) -> Result<PathBuf, AppError>`; `DirectoryEnvironment` is a value snapshot of environment variables and platform identifiers, and the function does not read the process environment, so it is unit-testable. On macOS it is `$HOME/Library/Application Support/Openflow Locks/projects`, on Windows `%LOCALAPPDATA%\Openflow\locks\projects`, and on Linux `$XDG_STATE_HOME/openflow/locks/projects`, falling back to `$HOME/.local/state/openflow/locks/projects` when `XDG_STATE_HOME` is unset or not an absolute path. A missing, empty or non-absolute variable returns `app.lock_directory_unavailable`. Resolution happens after logging has started; a failure only makes `open_project` return that error and records it in the capability snapshot, while the rest of the application keeps running. The lock directory location is independent of `OPENFLOW_DATA_DIR` and does not move with the project or data directory; the directory and lock files are accessible only to the current OS user (Windows file locking and SID checks are implemented by [workspace](workspace.md)). The lock only excludes multiple instances of the same OS user: different OS users editing the same project at the same time are not excluded, and multi-user scenarios sharing a project directory are not supported.

The chosen project must be outside the installation directory and must not be an ancestor of, or the same directory as, the installation, data or lock directory, otherwise it returns `app.project_contains_application_directory`; a project inside the installation directory returns `app.project_in_installation`. The comparison uses the directory identity and path of `WorkspaceRoot`, following the case rules of the underlying filesystem. After opening the root, first compare its filesystem identity with the current project. If the identity is the same, reuse the current session and its lease; otherwise call `WorkspaceRoot::try_lock_editing`, and register the project and start watching only after that succeeds. When another instance holds the same project, it returns `workspace.project_in_use` and the project list and current session stay as they were. Different projects can be edited by different processes. When switching or closing, stop accepting edits for the current project, wait for dispatched writes and save the remaining changes immediately. If saving or registration fails, the project session, undo stack and edit lease are still held; accept commands again and allow retry. After a successful close, stop watching and release the lease. An explicit close clears the current project registration and keeps the recent list; quitting the application keeps the current registration for the next start.

### Saving and conflicts

Semantic sources, output records and canvases all go through the [project transaction](project-model.md#project-transactions-wal-and-session-undo). `app` serializes transactions by authorization epoch, validates every patch against the latest revision, publishes through `workspace`, and keeps one project undo stack per open project. Each panel manages its own edit buffer; a drag writes on release, and text is merged when it stays idle for about 300 ms or loses focus. The watcher suppresses only echoes whose revision matches. Project-level viewport, tab and panel state are written by ID to the ignored `.openflow/state.json`, separately from semantic publishing.

`app` binds each transaction to the project session, the canvas session where one is involved, and the directory entry key and content revision read at open. A single-file transaction uses `write_checked`; a transaction that touches several files or moves media goes through the write-ahead journal. Before publication, every patch is checked against the current content; after a successful publication, the edit baseline advances only for the content that was committed. A failed write keeps the buffer and the error, and an overlapping external change returns a conflict without overwriting the disk version. Reload and save-copy bind the transaction to the revision observed when the user confirms; save-copy keeps the original canvas unsaved. If the user confirms rebuilding a moved-away target, only exclusive publication is allowed, and a newly appearing file is still protected.

`Workspace::watch` notifies a single path change or requests a rescan. A path notification affects only open canvases whose path equals or lies under that path, and after pending transactions for that path publish it re-reads and compares the content revision; changes under an `.agent` or `assets` directory segment are ignored unless an open canvas lies inside it. Path comparison follows the case rules of the filesystem. A notification that matches no canvas triggers no read, and only a rescan notification checks all open files. A revision equal to the known disk baseline, including saves already committed by this application, clears the old notice and avoids creating a new one. When the revision differs or the target is missing, record the external change and publish `ExternalChange`. A read failure publishes `CanvasCheckFailed`, and an unverified notification does not update the save baseline. Discard notifications from closed or replaced projects. The user decides whether to reload an open buffer, and unsaved edits are protected by the same conflict rules.

When watching is unavailable or the stream ends, record `app.workspace_watcher_unavailable` in the capability snapshot and publish `CapabilityUnavailable`. Saving still compares content revisions. Ordinary I/O errors keep the edits and support manual retry. Scheduled tasks, immediate requests and committed snapshots must never write across a closed project.

### Project library operations

- **Create a project.** `create_project` takes a name, an optional description and creative defaults. It writes the canonical manifest, the initial canvas and the first Git commit into the authorized empty directory, then registers by manifest ID. After a failed creation, recheck what was written and the originally allocated ID, and continue this creation. The pending first Agent message is handed to the UI through `take_pending_agent_message` after a successful open.
- **Relocate.** `relocate_project` accepts the authorized directory the user selects again, verifies that its manifest ID matches the original registration, then replaces the path for that ID. If both the old and new directories exist with different file identities, treat it as a copy.
- **Delete a project.** `delete_project(directory, move_to_trash)` removes the registration by directory. With `move_to_trash` false it keeps the directory and files, exactly like `forget_project`. With `move_to_trash` true it first validates that the directory is registered, is not a symlink, is not the open project, is not the user's home directory or an ancestor of it, is not held by another instance's edit lease and is not an application data or installation directory, checks that it still contains the `openflow.toml` manifest, then moves the folder to the system Trash or Recycle Bin. The registration is removed only after the move succeeds; a failed move returns `app.project_trash_failed` and keeps the registration. A folder that is already gone only loses its registration. The currently open project returns `app.project_is_open`.
- **Leave the project**: on close or switch, first stop accepting new operations, then wait for in-flight canvas operations (saving, arrangement, canvas copy, asset attachment, deletion) to finish, for at most 10 seconds; cancellable operations that still have not finished are cancelled, and non-cancellable writes keep waiting for their end. Then call `close_session` on each Agent session of the project to release run state. If saving fails, the project stays open and an error is returned; only after the user explicitly chooses to discard unsaved changes does `close_project_discarding_unsaved` drop them and close.

### Legacy route entries

Each legacy route or desktop entry maps to one `AppHandle` method or `PlatformPorts` port, and its arguments are first validated through `WorkspacePath` and the root directory.

| Legacy entry | Native entry | Notes |
|---|---|---|
| `workspaces/list`, `workspaces/check`, `selectDirectory` | `list_projects`, `check_project_directory(directory) -> ProjectDirectoryStatus`, `Dialogs::select_directory` | The status covers existence, emptiness and writability |
| `workspaces/clone` | `clone_project(request) -> TaskHandle<ProjectSummary>` | Obtain the package through `WebClient::download` (HTTPS, 512 MiB, 300 seconds), then validate and publish per [Project file operations](#project-file-operations); the deadline and cancellation follow the task |
| `files/list`, `read`, `write`, `rename`, `remove` | `list_project_entries`, `read_project_file`, the canvas save chain, `rename_project_entry`, `delete_project_entry` | Writes go only through the save chain and `workspace`; writing a non-canvas file must carry a content revision |
| `files/copy`, `mkdir` | `copy_project_entry(source, target)`, `create_project_directory(path)` | Protect the project root; report already published content when a copy partially fails |
| `files/link`, `files/stream` | `project_file_source(path) -> ProjectFileSource`, `project_file_revision(path)` | No signed links or HTTP; returns a validated read-only source (canonical path, file identity, size, modification time, MIME) that the view reads directly. The source carries the cached content revision when the project already recorded it; `project_file_revision` resolves the revision on demand and reuses the metadata and content cache instead of hashing unchanged files again. A trash request built from the source compares the listed identity before the move and streams the file through the revision and BLAKE3 digests instead of sending the media bytes to the view |
| `files/export` | `export_project(target) -> TaskHandle<ProjectExport>` | Executed by `workspace`'s project export ZIP; the target `SaveTarget` comes from `Dialogs::select_save_file` and authorizes exactly one write |
| `files/reveal` | `reveal_project_entry(path)`, `FileManager::reveal` | Validate that the path is inside the project, then hand it to the platform port |
| `files/importImage` | `import_chat_image(url) -> ImportedImage` | Through `WebClient::download` (20 MiB, 30 seconds); detect the format by magic number and reject SVG; write to `assets/chatImages` through `workspace` under the SHA-256 of the URL |
| `desktop/openUrl` | `open_url(url)`, `UrlOpener::open` | Accepts only HTTP(S) without embedded credentials |
| `desktop/selectSaveFile`, `saveFile` | `Dialogs::select_save_file(file_name) -> Option<SaveTarget>`, `save_project_file_as(path, target)` | File name validation is the same as the legacy version; only one save dialog at a time |
| `desktop/providerFile/*` | `Dialogs::select_file` | Only for registering the catalog of legacy `.ts` providers |
| `desktop/clipboard`, `notification` | `ClipboardAccess`, `Notifications` | Platform ports |

### Connector grants and approvals

`ApprovalRequest` is `app`'s non-exhaustive enum; the connector-related variants are `ProcessLaunch { server, digest }`, `NonLoopbackHttp { server, digest }`, `BundleInstall { plan }`, `BundleRemoval { bundle }` and `RuntimeProbe { kind, path }`; the Agent-related variants are `AgentCommand { approval }` and `AgentPatch { approval }`, carrying `agent`'s `CommandApproval` and `PatchApproval` respectively and converted by the adapter of `QuestionSink::approve`; `agent`'s own `ApprovalRequest` is not re-exported. The cost confirmation variant of canvas runs is `GenerationCost`, see [Canvas run orchestration](#canvas-run-orchestration). `PendingApproval` holds the request ID, the owning project, task or session, and the `ApprovalRequest`, and is written to the pending table before `ui` is notified. `ConnectorGrant { server, scope, digest, granted_at_ms }` is the persistent grant record in `connectors.grants`, where `scope` is `ProcessLaunch` or `NonLoopbackHttp` and `digest` is the `ApprovalDigest` of [connectors](connectors.md#durable-approval).

After the user approves, `app` writes the grant record with `SettingsStore::set_if` using the expected revision; before dispatch it recomputes the current configuration digest and compares it with the record, treating a mismatch as not granted, and also verifies the in-process connection revision. Deleting a server also deletes its grant. A grant does not cover changes to the content of external executables, and the interface must state this.

### Legacy connector settings import

`ConnectorOperation::ImportLegacySettings` is a one-off task after user confirmation and does not run automatically at startup. The input is the legacy settings root keys `mcpServers`, `mcpBundles`, `remoteConnections` and `webSearch`, `webFetch`, `browser` under `toolConfigs`; `a2a` (inbound settings) is not imported.

| Legacy data | Conversion |
|---|---|
| `mcpServers` | Convert to import JSON and call `McpServerDraft::parse_import`; `http` maps to Streamable HTTP, `sse` entries are skipped and reported; everything is imported disabled with an empty grant record and must be re-approved by the user one by one; legacy IDs are not reused |
| Services corresponding to `mcpBundles` | Imported as ordinary stdio services without establishing an MCPB association; the legacy package directory `<settings directory>/mcpBundles/<bundleId>` is deleted only after the user approves `BundleRemoval`, and the import itself deletes nothing; the user can reinstall the original `.mcpb` to obtain full tree digest protection |
| `remoteConnections` | Written to `a2a.remote_teams`, with `cardUrl`, `token` and `enabled` carried over and `approved_service_origin` unset; the import task re-fetches the Agent Card of each team, and teams that fail stay disabled and are reported |
| `toolConfigs.webSearch` | `provider`, `apiKey` (DeepSeek), `tavilyApiKey`, `maxResults` and `timeoutMs` map to `web_search`'s `provider`, each service's key, `max_results` and `timeout_ms` |
| `toolConfigs.webFetch` | `timeoutMs` and `maxChars` map to `web_fetch`, and `network` is `direct` |
| `toolConfigs.browser` | `executablePath` maps to `browser.executable_path`, and the path must be authorized by the user |

All conversions are committed in one `set_if`, the legacy keys are kept as they are, the completion marker is written last, and repeated execution deduplicates by service name and transport configuration. The task result `LegacyImportReport` lists imported items and skipped items with reasons.

### Project file operations

- `CanvasId` identifies an open instance within the process; after a project switch, close or canvas reload, an old identifier must not point at a new session. The relative path is read through `CanvasView::path`. Paths are validated through `WorkspacePath` before IO, and filesystem-equivalent paths share one open instance. Compatibility rules for node IDs inside a canvas are in [canvas](canvas.md#document-model).
- When a rename, move or delete involves an open canvas, pause its pending project transactions and wait for in-progress writes before completing the file operation. On success, update the session index with the actual target path and directory entry key, or discard the pending snapshot. On failure, keep the session and unsaved content and restore saving capability along the path that still exists. Keep the legacy asset protection: intersecting asset paths still held by active nodes and undo history must not be moved. An ordinary canvas switch keeps open sessions and background tasks.
- First record the identity and scope of the target to be confirmed through `Workspace::prepare_deletion`. After the user confirms, convert the `DeletionTarget` into a one-time `DeletionApproval`, re-check the target and perform the deletion in a project-level exclusive operation. Scan the target and the remaining project paths, skipping `assets` and `.agent` in both (directory names case-insensitive), and excluding the subtree of the target being deleted from the remaining paths. Count a canvas as retained only after confirming it is openable per [canvas](canvas.md#validation); when only corrupted files remain, refuse to delete the last openable canvas. When a read failure prevents confirmation, suspend the deletion and report. Share this coordination with in-application file operations that might remove the remaining canvases; after a confirmed deletion succeeds, unregister that session and its pending snapshot to avoid recreating the file in the background. Deletion affects only the approved target and keeps its assets. The concrete file operation is performed by `Workspace::remove`.
- `app` keeps the node clipboard snapshot of only the latest operation in the current process, together with the source project identity. Read the snapshot only when the token matches exactly, then check node plugin availability and the cross-project restrictions described in [canvas](canvas.md#clipboard), and on success submit one paste command. The token text itself does not authorize reading files.
- When copying nodes, read the accessible bodies per the selection and supply `ClipboardPayload::copy` with embeddable body snapshots. When copying a canvas, supply `CanvasDocument::copy_with_remap` with the new node IDs and the owned asset directory and body path mappings validated by `workspace`. Publish the assets the copy needs first, then publish the canvas exclusively. Partial failures report already published content.
- Before cleaning up assets, collect `retained_nodes` of all canvases in the current project and of open sessions, and compute unreferenced owned directory candidates. Skip cleanup when the scan is incomplete. Re-verify ownership of the candidates and execute deletion through the file deletion flow after confirming each one.
- Canvas arrangement first takes `CanvasDocument::arrangement_input`, and the background computation is bound to the session identity and edit revision at the start. On returning to the session queue, re-check the identity, then validate the revision through `CanvasCommand::Arrange` and commit one structural edit. A stale result is discarded and returns `canvas.stale_arrangement`.
- Project package download uses the HTTPS, package size and deadline constraints listed in [workspace's legacy reference](workspace.md#master-reference). Hand the package to `Workspace::stage_project_archive`, read candidates whose size is at most 20 MiB and whose extension is `.json` through the staged view, skip files whose path contains an `assets` directory segment, compare all case-insensitively in ASCII, and call `StagedProject::publish` only when at least one passes `CanvasDocument::parse`. When none pass, call `StagedProject::discard` and return `app.invalid_project_archive`; a cleanup failure records a structured warning and keeps the validation error. Cancellation during validation also triggers explicit cleanup. Open and register the target project only after publication succeeds.

### Task center

A `TaskId` handed to callers is assigned by `app` or restored from a validated checkpoint, and is registered before dispatch. When a module provides an ID, `app` registers it before the first poll of its event stream. The task table holds the latest progress, the cancellation request, the resume state and the terminal summary, and a terminal state remains queryable by ID within the current application process. Large result bytes are carried by the responsible module or the workspace, and the task table keeps only a summary or reference. Closing a view or subscription only removes the observation. One execution commits a terminal state exactly once, and races between cancellation and an already determined result are handled per the [task protocol](types.md#task-protocol).

Resuming keeps the original `TaskId` and registers the new execution instance in the same state update. Events, terminal commits and `TaskHandle` are all bound to the execution instance that created them. An old handle can read the terminal state of the original execution, and cancelling an old handle does not affect the new execution. `AppHandle::cancel` finds the current execution by ID when handling the call and cancels it. Late updates from an old execution cannot change the new execution's snapshot or persistent record.

Questions and approvals include the owning project, task or session and the request ID of this request, and are written to the pending table before the event is sent. A valid user reply, or cancellation or completion of the owning operation, removes the entry atomically; stale, duplicate or non-owning replies return a typed error. Project switching and application exit invalidate the associated approvals. If work restored after a restart still needs an approval, it must produce a new request.

`AppHandle::subscribe` obtains the snapshot, the cursor and the subsequent event subscription in one state read. Each update commits its state before publishing an incrementing sequence number. When a full channel causes lost events, it returns `ResyncRequired` to that subscriber; the caller re-obtains the snapshot and a new subscription, then consumes events strictly later than the snapshot cursor. The correctness of terminal states, approvals and questions comes from re-fetchable state, and progress or streaming increments may be lost. Canvas or session details needed after re-subscription use their own current snapshots.

### Media recovery

Recovery handles tasks by project and symbol identity, and adoption writes `results/<node-id>.json`. Each candidate take is first published safely to the media workspace, then kept or moved into the trash per [Tasks and reclamation](project-model.md#media-trash); it is never written back to the canvas's `data.outputs`.

`app` passes the same `TaskId` to `MediaClient::generate` or `resume`, and waits through `TaskCheckpointSink` for the submission intent and checkpoint to be written to disk. Provider idempotent retries are used only where explicitly allowed. If writing the checkpoint fails after the task is accepted, keep the observed remote ID so that this run can continue querying. A restart uses only persisted remote IDs or other verifiable records, verifies and reuses artifacts that have already been saved. `TaskEvent::ResultUnknown` means local waiting has ended while the remote result is still to be checked; keep the checkpoint and offer a query or manual disposition. Cancelling only the local wait must not show such a task as cancelled. See [providers](providers.md) for details.

Media tasks are bound to the project identity and the project edit lease. A new task may be submitted only after its native record has been created exclusively. Recovery reads or imports records while holding the original project lease and merges concurrent requests for the same `TaskId` within the process. When a project closes or switches, stop accepting submissions and resumes for that project, cancel in-flight waits, and release the lease only after the persistent updates already started have completed. An unfinished task must not keep writing after another process obtains the same project lease.

After the provider finishes, each candidate is validated and published through `workspace`. Adapter results may be remote URLs, inline bytes or host-staged files under `.openflow/tasks/staging/`; a staged file is re-validated (size and BLAKE3 hash), copied to the candidate path exactly like inline bytes, and removed after the task record is durably `Ready`. Recovery rechecks the output identity, size, hash and candidate take index, and existing files can be reused; `checkpoint.files` is itself acceptance evidence, so a crash after staging resumes from the recorded files without another guest call or download. A bounded sweep removes staging entries older than 24 hours when a media task is opened or resumed, including files written by a stage call that the plugin host then rejected. Before adoption it checks the original output/lock and the current recipe; when it cannot confirm, it keeps the candidate take and reports a conflict. Scene saving keeps the module's existing publication order.

`MediaRegistryService` holds one immutable snapshot per `(settings revision, plugin generation)`, shared by settings, quotes, compile, execution and recovery. The snapshot registers explicitly selected Wasm plugin sources first, then test-injected adapters, templates and built-ins; a configured plugin source that is disabled or cannot be bound is recorded as a failure instead of falling back. Each `WasmMediaProvider` binds one plugin provider with only its non-secret rule fields, caches the parsed catalog, and keeps the plugin, manifest version and package digest in `adapter_identity` (the connection revision uses the same HMAC scheme as the other adapters). A declared auth secret is read from the credential store into `ProviderAuth`; a missing secret moves the provider to `pending` and appears as `Needs configuration`, and 1.0.0 components never receive bound auth. Any settings or plugin lifecycle change invalidates the snapshot and revokes old credential injection; in-flight calls keep the adapter they started with.

`app` protects configuration updates with `workspace`'s settings revision and hands credentials to the clients for use. `SelectPlugin` writes only the plugin source pointer (plugin, provider and package digest) after checking the active plugin, contribution and digest; switching an id to a different plugin is rejected. Migration information for legacy `.ts` providers supplies the file name, provider ID and migration state, and the original files and configuration are kept for the user to migrate. Resume verifies a checkpoint against the original provider and task identity. When an adapter is not installed or cannot interpret legacy recovery data, keep the checkpoint and written artifacts and hand the unknown result to the task center. Only after `app` rebuilds and verifies the original request from authorized input does it pass a request usable for idempotent retry to `MediaClient::resume`.

The host computes a `connection_revision` for the provider connection actually used. It computes HMAC-SHA-256 over an unambiguous encoding of the resolved connection configuration (provider ID, protocol, target address, account and actual authentication material) with a locally verified key and stores only the authentication marker. The key is created exclusively by the host through `workspace` in a private data directory with restricted access, and all processes read the same published key. It is recomputed from the actually effective configuration at each assembly, preventing a wrong judgment of the connection when an external edit leaves an old marker. Recovery verifies the marker and adapter identity; when the marker is missing or does not match, it reuses only the verified local artifacts and keeps the remaining results unknown. Changing unrelated settings does not affect the marker. The original configuration and the key never enter task records, session projections or logs.

### Agent assembly

Semantic mentions use the [semantic snapshot](project-model.md#scheduling-snapshots-and-the-agent) and symbol addresses. File tools go through validation and the project transaction; only `semantic_query` and `semantic_rename` are added. The project Agent session moves to `.openflow/sessions/`.

`app` resolves the Agent session, canvas and authorized resources from the current project session. For a new run, `agent` first returns a pending handle, and `app` binds the task and run ID to the verified scope before calling `RunHandle::start`. If binding fails, abandon or cancel the handle. Sub-agents inherit the authorization ceiling of the parent run, and automation verifies the project binding at persistent claim time; both must also complete their own run registration before dispatch. The model configuration is resolved by `ModelResolver` from the selected provider and model, and the real model stream is connected through `TextClient`. The tool set of each run is fixed by `ToolProvider` at run start. Tools re-check the project, run and capability authorization before every submission. Canvas tools turn arguments into existing commands, submit them in the same session queue, and results enter the project undo stack. During a read-only plan, tool execution and delegation are both bound by the same read-only authorization.

Session, attachment and automation ports open the corresponding project root or data root through `workspace`. Existing directories are validated level by level, and `Workspace::create_directory` is used when a directory is missing. Session updates are bound to the file identity and content revision at read time, and a conflict keeps the disk version and reports. The automation scheduling lease and the project edit lease use separate lock namespaces, and closing the application stops dispatch first and waits for runs to finish. Questions and approvals use the scope and snapshot contract of the [task center](#task-center), and stale replies and old tool submissions after a project switch both fail.

Commands and patches: at the start of every run, `ExecutionHost::environment` returns the execution environment for the scope, with the protected paths `.git/`, `.agent/`, `.openflow/` and `results/`. `AgentCommand` and `AgentPatch` approvals are registered as pending approvals and accept only approve, deny and abort; there is no session-level or prefix-level allow. Cancellation, timeout, project switch and run end invalidate them, and later replies return `agent.approval_invalid`. `Scheduled` runs have no approval channel, and `app` registers no approvals for them. Project files modified by a command inside the sandbox are equivalent to external changes for `app`: after the command ends, `app` performs one revision comparison equivalent to a rescan notification on every open canvas (see the watcher rules in [Project opening and locks](#project-opening-and-locks)), and canvases with unsaved edits go through the same conflict protection. `apply_patch` writes through `WorkspaceFiles` and are not external changes.

Cancellation reaches the corresponding run through the task ID. Canvas commands enter the existing edit queue and re-check the cancellation state and authorization before committing. Already committed session entries and canvas commands are kept, and committed canvas operations still use the normal project undo entry point. When a tool returns `agent.tool_result_unknown`, keep the result-unknown state and stop dispatching further tools. After a lost subscription, tasks and approvals are restored from the application snapshot, and content being generated is restored from the Agent session snapshot.

Text model adaptation reuses the connection marker rule. When a connection configuration with the same ID changes, the adapter refuses to send a request carrying replay data from the old connection's reasoning over the new connection. Request validation and construction use the same validated configuration snapshot, preventing the send target from being swapped after validation.

At the start of each run, `ToolProvider` reads the settings path `["settings", "agentNodeTools"]` (also accepting a top-level `agentNodeTools` fallback when reading; `allowImage`, `allowVideo` and `allowAudio` all default to `true`; `imageToolNames`, `videoToolNames` and `audioToolNames` all default to empty arrays, at most 100 items each, and each item must match `^[a-z][a-zA-Z0-9]{0,63}$`). To decide whether a node tool is allowed, first strip the optional leading `node:` prefix: when `allowImage` is `false`, reject `generateImage` and the tools in `imageToolNames`; when `allowVideo` is `false`, reject `generateVideo` and the tools in `videoToolNames`; when `allowAudio` is `false`, reject `generateAudio` and the tools in `audioToolNames`. When a settings item has an invalid format, ignore the invalid entries without loosening switches that are already off. The global instructions and local memory in the prompt resources come from the same set of paths defined by [Personalization documents and local memory](#personalization-documents-and-local-memory).

Prompt help sessions bind one generation node to `.openflow/sessions/prompt-help-<node>.jsonl` through `SessionFile::prompt_help`. `open_prompt_help_session` verifies that the node is a generation node, reuses the listed file through `open_session(Some(file))` or creates an in-memory named draft with `create_session_with_file`, and tracks the handle in `AgentManager`; the inline Inspector bar and the Assistant share the handle and file. Sending uses `AgentMessage.prompt_help` (`PromptHelpTurn { node, live_prompt, intent }`) with the live editor draft; without it, for example an automation turn, `app` uses the saved node prompt and intent `Refine`. Inside `on_runtime`, `send_agent_message` verifies the session project, requires the node to exist and be unlocked (`app.prompt_help_target_missing`, `app.prompt_help_target_locked`), refuses a prompt-help message while the session runs (`app.prompt_help_session_running`; the UI queues turns locally), builds the context pack with `crate::prompt_help::build_turn_context` from the current snapshot, `prompt_decisions` and live prompt, snapshots images through `AttachmentStore::snapshot_media`, and passes the `FrozenProjectContext` to `AgentRuntime::send_with_context`. `AppRunAdmission` and `bind_and_start_run` derive `ToolScope::PromptHelp` from the session file and record `PromptHelpRunContext { node, base_prompt }` in `ActiveRunBinding`. `AppProjectAgentContext::freeze` builds the same pack from the saved prompt for non-UI prompt-help runs. `AppCanvasAndWorkspaceToolProvider` returns read-only semantic tools (`read`, `ls`, `find`, `grep`, `semantic_query`, `semantic_canvas_query`), `ReadSkillTool`, `ReadTemplateTool` and `ProposePromptTool` for `PromptHelp` and excludes mutating semantic tools; `GracefulConnectorToolProvider` returns no tools. `AppQuestionSink` needs no approvals in this scope.

`ProposePromptTool` (`propose_prompt`, `ToolAccess::ReadOnly`, sequential) validates the proposed prompt through `validate_proposed_prompt` without writing or asking for approval, checks that the `RunRegistry` prompt-help binding for the run matches the session node and returns `app.prompt_help_tool_context_missing` otherwise, and returns the JSON result with `status`, `node`, `basePrompt`, `summary`, `diagnostics` and `warnings`; invalid proposals set `failed` so the model can repair and retry in the same turn. `validate_proposed_prompt` checks the generation node, lock state, session match, the `MAX_PROMPT_CHARACTERS` 100,000-character limit, XML parse and `generation_delta`, reference scan and resolution against the node schema through `compile_prompt_for_preview`, and blocking compile errors; when the model schema is unavailable, a neutral schema still blocks parse and reference errors and model unavailability becomes a warning. `preview_compilation_for_prompt` and `preview_semantic_generation_with_prompt` reuse `compile_with_mode_and_prompt` with the normal preview path, resolve the node schema, fall back to a neutral schema when the model is unavailable and a prompt override is set, and never write. `app` re-exports `compile_prompt_for_preview` through `app::contracts`.

`prompt_proposals_from_snapshot` projects `PromptProposal` values from `propose_prompt` tool parts and `openflowPromptDecision` records, with `Pending`, `Valid`, `Invalid`, `Accepted`, `Discarded` and `Superseded` statuses; only the last call in the latest assistant turn is actionable. `accept_prompt_help_proposal` requires an idle session, an existing unlocked node, a proposal that is valid and undecided, and `live_prompt == proposal.base_prompt` (otherwise `app.prompt_help_stale`), validates again (`app.prompt_help_proposal_invalid`), skips the node write when the saved prompt already equals the proposed prompt, otherwise applies one project transaction through `update_semantic_generation_recipe` with `SemanticGenerationRecipeEdit::new().with_prompt(...)`, and appends `AgentCommand::PromptDecision Accepted`; retry is idempotent and `project_model.revision_conflict` leaves the node unchanged. `discard_prompt_help_proposal` appends `PromptDecision Discarded` without writing the node. `semantic.rs::rename_symbol` and `rename_for_agent` move the prompt-help session file after a generation node ID rename, and `delete_semantic_symbol_permanently` detaches it to a regular `session-<uuid>.jsonl`; a running session is skipped with a warning, an existing target detaches the source instead of overwriting, and failures never fail the node operation. Display-name edits leave the file unchanged.

### Document sessions

Managed Markdown, including source edits, commits scoped patches and shares project undo with canvases and XML. Edits to ordinary project text documents must also preserve their original encoding and revision checks.

A document session is an open instance of a project text file other than a canvas (Markdown, plain text, subtitles and so on), used by the document panel of [ui](ui.md). Like `CanvasId`, `DocumentId` is valid only within the current process; after a project switch, close or reload, an old ID no longer points at a new session; one filesystem-equivalent path shares one open instance.

| Owner | Content |
|---|---|
| `app` | Relative path, directory entry key at open, disk content revision `FileRevision`, encoding, external change and the latest save error |
| `ui` | Edit buffer, whether there are unsaved changes, undo history, view mode |

- **Open**: read at most 20 MiB through `Workspace::read_limited`, returning `workspace.file_too_large` when exceeded. Detect `utf-16le` (`FF FE`), `utf-16be` (`FE FF`) and `utf-8-bom` (`EF BB BF`) from the leading BOM, treating no BOM as `utf-8`, and decode strictly in pure Rust (following [text](text.md)'s encoding conventions): UTF-8 / UTF-8 BOM reject illegal byte sequences and `\0` bytes; UTF-16 LE / UTF-16 BE strip the 2-byte BOM and decode strictly through `char::decode_utf16`, rejecting an odd byte length, lone surrogates and a decoded `\0` character (which also blocks the UTF-32 LE BOM `FF FE 00 00`). When decoding fails or the encoding is unsupported, return `app.unsupported_text_encoding` and do not modify the original file.
- **Save**: `save_document` receives the complete text from `ui`, writes it back in the encoding from open time and strictly preserves the corresponding BOM (`utf-8` without BOM, `utf-8-bom` writes `EF BB BF`, `utf-16le` writes `FF FE` plus little-endian `str::encode_utf16` bytes, `utf-16be` writes `FE FF` plus big-endian `str::encode_utf16` bytes), uses the known disk revision as `WriteMode::Overwrite.expected` and validates the directory entry key through `Workspace::write_checked`. On success, update the disk baseline and publish `DocumentSaved`; a revision mismatch returns `app.conflict`, and `DocumentSaveState::external_change` gives the verified disk state. The three dispositions of `SaveResolution` are the same as for canvases: `Reload` re-reads and issues a new `DocumentId` (`edit_revision` is unused for documents and passed as 0), `SaveCopy` creates a copy exclusively, and `Overwrite` overwrites only the revision observed at confirmation. Debouncing and autosave are decided by `ui`, `app` serializes writes to the same document, and a later write waits for the in-flight write to finish and then compares against the new disk baseline.
- **External change**: the watcher rules of [Project opening and locks](#project-opening-and-locks) also cover open documents: a path notification reads only matching documents, and when the revision differs or the target is missing, publish `ExternalChange { path, change }` and write `DocumentSaveState::external_change`. `app` holds no edit buffer, so it only reports disk changes, and `ui` decides whether to reload based on whether there are unsaved changes.
- **Close**: `close_document` releases the session and waits for in-flight writes. Closing and switching projects do not check documents for unsaved changes; `ui` must handle its own buffers first. Closing a project unregisters all document sessions.
- **File operations**: renaming, moving or deleting an open document follows the canvas coordination of [Project file operations](#project-file-operations): pause writes to the document, and on success update the session path or unregister the session.

### Global asset library

The global asset library is the `assets/` directory under the data directory, unrelated to the `assets/` inside projects. `app` creates it on first use through `workspace` and obtains an independent root through `Workspace::open_directory_root`; all reads and writes inside this root validate paths and symbolic links. `AssetPath` is a relative path inside the asset library root with the same syntax as `WorkspacePath`; the empty path means the root directory, and the root directory itself cannot be renamed or deleted (`workspace.protected`).

| Operation | Rule |
|---|---|
| `list_assets` | With no query text, list the direct children of one directory sorted by `AssetSort` (directories first; `Name` ascending by name, `ModifiedNewest` descending by modification time, `Size` descending by file byte size with directories having no size, all with ascending name as the tie order); `ModifiedNewest` and `Size` sorting require `stat` of each item, at most 5000 items per directory, and beyond that only the first 5000 are returned with `truncated` set. With query text, search recursively through `Workspace::list_page` (semantics in [workspace](workspace.md#data-directory-asset-library-and-private-temporary-root)), returning only files, at most 50 items per page; an expired cursor returns `workspace.stale_cursor` and the caller queries again. `AssetTypeFilter` classifies by extension and MIME into image, video, audio, document, 3D and other. |
| `asset_file_source` | Returns a validated read-only source (canonical absolute path, size, MIME, modification time) that the view reads directly, the same as `project_file_source` |
| `import_assets` | Copies each external file chosen by the user into the target directory through `Workspace::import_external`, 100 MiB per file; on a name collision a ` (n)` suffix is appended without overwriting. The task reports each item's success and failure, one item failing does not affect the rest, and files already imported when cancelled are kept. |
| `create_asset_directory`, `rename_asset` | Exclusive creation; renaming is moving, an existing target returns `workspace.already_exists`, and moving a folder into its own subtree returns `app.asset_move_into_self` |
| `delete_asset` | The same as `delete_project_entry`: `prepare_deletion` first, then execution per the confirmation `ui` has already obtained; deleting a folder requires `recursive` to be true |
| `add_asset_to_canvas`, `import_files_to_canvas` | Puts assets or external files onto the current project's canvas. Classify by MIME and extension into image, audio, video and text; other types return `app.asset_unsupported_type`; when the available canvas nodes lack the corresponding `remote-<kind>Node`, return `app.node_type_unavailable`. Media files are copied to the project's `assets/<node ID>/<UUID>.<extension>`, and the node `data` is `{ label: file name, outputs: { <kind>: { dataType, value: { url, mimeType } } } }`; text files are read into `textSnapshot`. Several files are each offset by 32 px from the drop point, and all nodes are submitted in one `CanvasCommand::Batch`, entering one undo item; when copying one item fails, delete the files already copied for that item and report it in the result, while the rest are created as usual |
| `save_selection_to_assets` | Writes the output of selected nodes into an asset library directory: media output copies the original file, and text output is written as a file. When `SaveToAssets::output_id` is `Some(id)`, export only that single output of a multi-output node; when it is `None`, export all usable outputs of the selected nodes. A single output uses the caller-provided file name; in batch mode, names come from the node label with a ` (n)` suffix appended, all written with exclusive creation, and a name collision is reported as a single-item failure |

Changes to the asset library publish no `AppEvent`: the asset library page re-lists the current directory after each operation returns. Modifications made by external programs to the asset library are visible only on the next listing. The origin of an asset (which node generated it) is not recorded, and `AssetEntry` provides only information about the file itself; image dimensions and media duration are obtained by `ui` when decoding the preview.

### Canvas run orchestration

Semantic nodes store generation XML. `canvas_run.rs` adapts the generation DAG, quotes, approvals and cancellation per [scheduling](project-model.md#scheduling-snapshots-and-the-agent), and run state is tracked by project and symbol. A canvas mount is only an entry point; closing the canvas does not stop a run inside the project. Keep the provider quote query of `quote_generation` and no longer derive inputs or recovery targets from canvas ports, `data.mediaTask`, `textPath` and so on. After a cascade is confirmed, create a [Git checkpoint](project-model.md#git-commits-history-and-recovery) for the dirty worktree before the first batch of tasks is sent, and later layers reuse that checkpoint.

### UI support interfaces

The following interfaces only let `ui` read or modify existing data and introduce no new business rules.

- **Reading pending interactions.** `QuestionChanged` and `ApprovalChanged` carry only IDs. `pending_question` and `pending_approval` are O(1) synchronous reads that return the entries still pending and `None` for finished ones.
- **Progress coalescing.** The 50 ms window is timed independently per task (`TaskId`): a `TaskChanged` that changes only `TaskProgress` of the same task updates only the task table when less than 50 ms have passed since that task's last publication, and publishes the latest snapshot once at the end of the 50 ms window; `TaskState` changes, terminal states, questions and approvals are published immediately and never coalesced. `NodeRunChanged` updates that change only progress are coalesced by `(CanvasId, NodeId)` with the same rule. Together with `run_canvas`'s limit of at most 4 concurrently active nodes, the progress event rate at any moment is at most `4 × 20 = 80` per second, so that large canvases (for example 1000 nodes run in batches of 4) do not make the 256-capacity event channel frequently return `ResyncRequired`.
- **Sessions, skills and automation.** `list_agent_sessions` calls `agent`'s `list_sessions` to list the current project's sessions; session files from `master` and the old `.agent/sessions` directory stay outside project session loading. Renaming first calls `open_agent_session(Some(file))`, then sends `AgentCommand::Rename`. `delete_agent_session` first closes the session, then deletes the corresponding `.jsonl` file under `.openflow/sessions/` through `prepare_deletion`, with confirmation obtained by `ui` beforehand; a running session returns `app.session_running`, and the project's only session returns `app.last_session`. `fork_agent_session` verifies that the source belongs to the current project, asks `agent` to copy the active projection into a new session file and opens it; the new session is tracked like `create_agent_session` and appears in the list. `ForkPoint::Through` returns the source conversation through the selected assistant reply, and `ForkPoint::Before` returns the conversation before the selected user message together with its `UserMessageDraft` for the composer. A fork while the source runs returns `agent.run_active`, and an unknown or mismatched entry ID returns `agent.fork_point_invalid`. `list_skills` returns the skills that `SkillCatalog` loaded for the current project. `automations` and `update_automation` forward the same-named methods of `agent`, acting on the current project.
- **Prompt help.** `open_prompt_help_session` opens or creates the node-bound prompt-help session for a generation node and returns its handle for the existing `subscribe_agent_session`; a missing or non-generation node returns `app.prompt_help_target_missing`. `preview_compilation_for_prompt` returns a cancellable `TaskHandle<CompileResult>` for an unsaved prompt without writing the node. `prompt_help_proposals` loads the snapshot and returns `prompt_proposals_from_snapshot`; the pure `AppHandle::prompt_proposals_from_snapshot(snapshot, node)` parser is usable without I/O by the Inspector and Assistant. `accept_prompt_help_proposal(session, node, call_id, live_prompt)` and `discard_prompt_help_proposal(session, node, call_id)` return the updated snapshot; rejections use `app.prompt_help_target_missing`, `app.prompt_help_target_locked`, `app.prompt_help_stale`, `app.prompt_help_proposal_invalid`, `app.prompt_help_proposal_decided` and `app.prompt_help_session_running`. `rename_prompt_help_session(from, to)` and `detach_prompt_help_session(node)` move or detach the conversation file best-effort. A prompt-help file is not written before the first user message; changing the node display name leaves the file unchanged; changing the node ID moves the conversation to the new key; deleting the node detaches the conversation to a regular session file so it stays in Assistant history while a new node with the same ID starts fresh. Both surfaces pass the live editor draft in `AgentMessage::with_prompt_help`; the Assistant uses the shared draft when the node is open and the saved prompt otherwise.
- **Mention candidates.** `mention_candidates` pages the references that can be inserted into the input box from the semantic symbols of the current project (entities, generation nodes and docs) and the directories and files of the global asset library. Symbols match the query text by display name and alias from the semantic snapshot, multi-output nodes expand into one item per output, and output types come from the compile plan. Each page has at most 50 items (default 20), the cursor binds the project epoch and the query text, and after the project changes it returns `app.stale_cursor`; the asset source uses the search and cursor of `list_assets`. `resolve_mention` turns a candidate into an `AgentMention`: a symbol candidate resolves to `REFERENCE` with its canonical semantic address as the value, and a text output reads the resolved output body; an asset candidate identifies its asset path. A candidate object that no longer exists, or a reference node whose target does not resolve in the current project, returns `app.not_found`, and a node without usable output returns `app.node_input_missing`. Behavior follows [reference source and interface presentation](project-model.md#reference-source-and-interface-presentation).
- **Semantic project overview.** `project_overview` reads `openflow.toml` through the authorized directory, checks the registration ID, and returns the name, optional description and cover location. The project card shows an image when the cover parses safely and decodes, and otherwise generates a stable cover from the project ID; no media scan is needed to find a replacement image. A missing directory can still show a relocate entry from the registration cache. `rename_project` submits a checked field change to the manifest `name` and refreshes the registration cache after a successful publish. The suggested name of a project package is an ASCII short name generated from the project name plus `.zip` ([Project model decision 30](project-model.md#key-decisions)), and the save panel still accepts the destination the user selects.
- **Project overview.** `project_overview` performs a read-only, bounded scan of a registered project directory: under the project's `assets/` (at most 4 levels, 2000 items) it finds the most recently modified image as the cover, counts canvas files identified by the canvas header in the root and subdirectories (same limits, skipping `assets` and `.agent`), and takes the last opened time from the project registration's `last_opened_at`. A missing directory returns `app.not_found`; when a scan reaches its limit the count is a lower bound and `truncated` is set. It does not open the project or acquire a lease. `ProjectsChanged` is published after a project registration change (create, open, relocate, remove, rename). `rename_project` changes only the display name in the project registration (`ProjectRegistry::rename`) without changing the directory or files, and a blank name returns `workspace.invalid_name`. `export_registered_project` exports a registered, not necessarily open project: it opens its root read-only and calls the same project export ZIP as `export_project`, without acquiring an edit lease; for the currently open project it first waits for in-flight saves and then exports. `project_export_file_name` produces the suggested file name for the save dialog: replace `<>:"/\|?*` and control characters with `_`, truncate to 120 characters, remove trailing dots and spaces, and use `Openflow` when the result is empty or is a Windows reserved name (`con`, `prn`, `aux`, `nul`, `com1`–`com9`, `lpt1`–`lpt9`, case-insensitive, optionally with an extension), then append `.zip`.
- **Creating a canvas and arrangement.** `create_canvas` writes an empty canvas with an exclusive create (same content as `画布1.json` for a new project), then opens it per `open_canvas`. `arrange_canvas` follows the arrangement rules of [Project file operations](#project-file-operations), and `measured` holds the node sizes measured by `ui`.
- **Provider and model settings** are in the next section.
- **Balance.** `media_balance` calls `MediaClient::balance` with a 20-second deadline; `app` keeps the most recent snapshot per provider and connection revision, returns the snapshot directly when `fresh` is false (`from_cache() == true`), and queries again and updates the snapshot when `fresh` is true or there is no snapshot. When the provider does not support balance queries, it returns `providers.unsupported`.
- **UI test support (`test-support` feature).** Enabling the Cargo feature `test-support` exposes the `app::test_support` module: a fake `PlatformPorts` that records calls and provides preset responses (`RecordingPlatformPorts`), a test harness that starts the real `App` with a temporary data directory and installation directory (`TestAppHarness`), and scripted text/media provider hooks (`ScriptedTextProvider`, `ScriptedMediaProvider`), for `ui`'s offline integration tests to assemble. The default build does not compile this module and pulls in no test-only dependencies.

#### Provider and model settings

All client settings compatible with `master` are stored under the top-level `"settings"` object of `settings.json` (the full path convention is in [Data formats](#data-formats)): text providers are at `["settings", "customProviders"]`, media provider configuration at `["settings", "mediaProviderConfigs", <provider ID>]`, and cost reminders at `["settings", "mediaCostReminders", <provider ID>]` (reads accept a top-level fallback of the same name, and writes uniformly go to `["settings", ...]`); fields and compatibility rules are in [providers data formats](providers.md#data-format). Reads and writes go through `workspace`'s settings revision and `set_if`, changing only the paths and entries involved; all sibling keys, unknown root keys and unknown fields inside entries are preserved; a changed revision returns `app.conflict`.

- `text_provider_settings` returns all text providers (`ProviderConfig` plus whether a key is stored, never the key itself) and the settings revision. `apply_text_provider_settings` receives a `TextProviderChange`: add or replace a provider (including the model list and an optional new key, keeping the stored key when the key is omitted), delete a provider, or modify a model. Before committing, validate per the rules in [providers](providers.md#master-reference): the URL (HTTP(S) only, no credentials, query or fragment), the Provider ID format (`^[A-Za-z0-9][A-Za-z0-9._-]*$`) and case-insensitive uniqueness across providers, request header names and values, and model ID uniqueness within a provider; failures return `providers.invalid_config`.
- `discover_text_models` calls `TextClient::list_models` with the draft configuration (unsaved address, protocol, request headers and key), and the result is not written to settings. It also serves as key verification: `providers.unauthorized` means the key is invalid or lacks permission. When the draft's key is omitted, the stored key with the same ID is used.
- `media_provider_settings` returns each media provider's `ProviderDescriptor` from the current registry snapshot, the configuration in `["settings", "mediaProviderConfigs"]` (without key values), its `MediaProviderSource` (`Builtin`, `Template`, `Plugin` or `Unavailable` with the failure), missing required fields and `is_ready()`, the cost reminder, and the legacy `.ts` provider list (file name, provider ID, SHA-256, configuration keys). Pending plugin providers are listed with their parsed catalog and `missing_fields = ["apiKey"]`; a configured id whose plugin or contribution is gone is listed as `Unavailable` without deleting its configuration. `apply_media_provider_settings` receives a `MediaProviderChange`: write or clear one provider's configuration fields and key, select a plugin source, modify the cost reminder, or delete one legacy `.ts` provider file (`confirmation` must equal the file name, otherwise return `app.legacy_provider_confirmation_required`). `Configure` accepts only descriptor rule fields, requires every rule declared with `"required": true`, validates their types and ranges, never accepts a secret from `settings`, and stages the keyring write so a settings conflict rolls it back. The submitted settings replace the provider's stored rule fields instead of merging, so a field cleared in the settings editor is removed; the stored source and key reference are preserved.
- `plugin_media_provider_choices` enumerates the active, enabled, published media-provider contributions and binds each with an empty settings object; it returns the plugin name and version, provider label, rules, `requires_secret` and model labels for the Add-provider flow. A bind failure is logged and omitted; `MediaModelsPage` reloads on `AppEvent::PluginsChanged`.

The settings interfaces for plugins, local models, media processing and scenes are assembled with their modules; connector operations are in `archive/issues/app-connectors-integration.md`.

### Project full-text search and replace

Performs literal substring search over the on-disk text files of the currently open project and per-file batch replace; all file reads and writes go through `workspace` and do not follow symbolic links. Both require an open project (otherwise `app.no_project`) and non-empty query text (otherwise `app.invalid_search_query`).

**Search (`search_project_text`).**

- **Matching**: literal substring matching (not regular expressions), with case sensitivity controlled by `case_sensitive`; case-insensitive mode uses Unicode lowercase folding and keeps the exact match range in the original UTF-8 bytes.
- **Traversal and skipping**: traverse breadth-first from the project root (the same directory sorted by `WorkspacePath` lexicographic order), skipping:
  - directories named `.agent` (ASCII case-insensitive; unlike `master`, the native version explicitly excludes `.agent/` to avoid searching or rewriting Agent sessions and attachment data);
  - known binary extensions (content is not read, and they count directly as `skipped_binary`): `png`, `jpg`, `jpeg`, `webp`, `gif`, `bmp`, `avif`, `ico`, `tif`, `tiff`, `pdf`, `mp3`, `mp4`, `wav`, `flac`, `ogg`, `m4a`, `m4v`, `webm`, `mov`, `avi`, `mkv`, `zip`, `rar`, `7z`, `gz`, `tar`, `exe`, `dll`, `bin`, `wasm`, `woff`, `woff2`, `ttf`, `otf`, `sqlite`, `db`, `doc`, `docx`, `xls`, `xlsx`, `ppt`, `pptx`, `psd` (ASCII case-insensitive);
  - files larger than `2 MiB` (`2 * 1024 * 1024` bytes) (determined by `Workspace::read_limited`, counted as `skipped_large`);
  - files containing `\0` or that cannot be strictly decoded with the text encodings supported by [Document sessions](#document-sessions) (counted as `skipped_binary`);
  - canvas JSON files (a `.json` extension that is a canvas by `canvas::is_canvas_header` or a top-level `"openflowCanvas": true`, counted as `skipped_canvas`).
- **Hard limits**: each search lists at most `1000` directories, checks `1000` files, reads a cumulative `20 MiB` (`20 * 1024 * 1024` bytes) of decoded text, and collects `500` matches. Reaching any limit stops the traversal, sets `truncated() == true` and records the triggered `TextSearchLimit`. When a file cannot collect all its matches because the total match limit was reached, that file's `exceeded_cap()` is `true`.
- **Results, errors and cancellation**: each matched file returns its `WorkspacePath`, `FileRevision`, `TextEncoding`, `matches` (1-based `line` and `column`, the UTF-8 byte range `match_range`, and a `snippet` with at most 60 characters before and 100 after the match) and `exceeded_cap`. A single-directory or single-file read failure does not interrupt the traversal; failures accumulate in `read_failures` and the first 5 `TextSearchReadError`s are kept. Cancellation through `TaskHandle::cancel()`, a project switch or closing stops the traversal immediately, the task center records `TaskState::Cancelled`, and `TaskHandle::result()` returns `Ok(TextSearchReport)` (carrying the collected partial results with `cancelled() == true`). Progress is published with `StageCode` `"app.text_search"` coalesced over 50 ms.

**Replace (`replace_project_text`).**

- **Serial execution and validation**: process files one by one in request order, first verifying that the file is not canvas JSON, is not marked `exceeded_cap`, and that `expected_matches` is non-empty with ordered, non-overlapping ranges (a violation returns `ReplaceFileOutcome::Failed(AppError)` with the error code `app.replace_mismatch`). Then read the current disk snapshot through `workspace`, first comparing `expected_revision` (a mismatch or missing file returns `ReplaceFileOutcome::SkippedConflict`), then decoding and checking the content of each `expected_matches` item in the current text (a mismatch or out-of-range span returns `ReplaceFileOutcome::SkippedMismatch`), and after all match, encoding in the original `TextEncoding` and writing atomically with `Workspace::write_checked` (binding the `WorkspaceEntryKey` from the read and `WriteMode::Overwrite { expected: Some(expected_revision) }`); a concurrent conflict returns `ReplaceFileOutcome::SkippedConflict`, and other write errors return `ReplaceFileOutcome::Failed(error)`.
- **Coordination with open document sessions**: if the target file matches an open [document session](#document-sessions) in the current project (the same `WorkspaceEntryKey` or an equivalent path), the replace operation first waits for that document's in-flight `save_document` to finish and performs validation and writing inside the same document serial lock. Because the edit buffer is held by `ui`, after a successful write `app` does not silently advance the session's disk baseline revision but writes the new revision into `DocumentSaveState::external_change` and publishes `AppEvent::ExternalChange { path, change: Some(ExternalFileChange::Modified { revision }) }`: document tabs without unsaved changes are reloaded automatically by `ui`, and tabs with unsaved changes show a disk change notice without losing the user's draft.
- **Stopping and no rollback**: check the cancellation signal and project ownership before each file starts; when stopped through `TaskHandle::cancel()`, a project switch or closing, files already written are **not rolled back**, unstarted files are marked `ReplaceFileOutcome::NotProcessed`, `stopped()` is `true`, the task center records `TaskState::Cancelled`, and `TaskHandle::result()` returns `Ok(TextReplaceReport)`. A single file already in the atomic write phase finishes that write before subsequent files are stopped. Progress is published with `StageCode` `"app.text_replace"` coalesced over 50 ms.

### Personalization documents and local memory

`app` is the sole owner of the two cross-project personalization Markdown documents under the data directory; the settings page and the `SkillCatalog` adapter of [Agent assembly](#agent-assembly) share the read/write logic of this section, and all operations are performed through `workspace`'s data directory root:

| Target enum | Relative path (under the data directory) | Corresponding `PromptResources` field |
|---|---|---|
| `PersonalizationDocument::Agents` | `AGENTS.md` | `global_instructions` |
| `PersonalizationDocument::Memory` | `memories/memory.md` | `memory` |

The in-project instruction file (`<project root>/.agent/AGENTS.md` or `<project root>/AGENTS.md`) is still read from the current project root by `SkillCatalog` into `PromptResources::instructions`, separate from the two global documents above.

- **Security and format constraints**: `workspace` validates paths component by component and rejects any symbolic link (including the `memories` directory and the target file itself) and any non-regular file, returning `workspace.symlink_rejected` or `workspace.unsupported_entry`. On read, a missing file is treated as a valid empty document (`content` is `""`, `exists() == false`, and the revision is the missing sentinel `PersonalizationRevision::missing()`); when present, first limit it to at most `20_000 * 4 + 3` bytes through `Workspace::read_limited` (exceeding returns `app.document_too_large`), decode strictly as UTF-8 (illegal bytes return `app.invalid_utf8`), strip a leading UTF-8 BOM (`\u{feff}`), and then verify that the Unicode character count is at most `20_000` (exceeding returns `app.document_too_large`). Before writing, likewise strip a leading UTF-8 BOM and verify the character count is at most `20_000`, writing BOM-less UTF-8; before writing `Memory`, create the `memories/` directory through `Workspace::create_directory` as needed.
- **Reading and concurrent saving**: `personalization_document` returns a `PersonalizationSnapshot`. `save_personalization_document` serializes operations on the same target within the process: when `expected` is the missing sentinel, write with `WriteMode::CreateNew`, and a file that appeared in the meantime returns `app.conflict`; when `expected` holds a `FileRevision`, replace atomically with `WriteMode::Overwrite { expected: Some(revision) }`, and a changed disk revision or a deleted file returns `app.conflict` without overwriting the disk content. On success, return a `PersonalizationSnapshot` with the normalized text and the latest revision.
- **Deleting local memory**: `delete_local_memory` is called after `ui` obtains explicit user confirmation and deletes `<data directory>/memories/memory.md` through `workspace`'s `prepare_deletion` and `remove`, leaving `AGENTS.md` untouched; when the target file did not exist, it returns `Ok(())` idempotently. If the path is a symbolic link or a non-regular file, reject the operation and return the corresponding `workspace.*` error.
- **Switch and Agent assembly**: the local memory switch is stored at the settings path `["settings", "personalization", "memoryEnabled"]` (reads also accept a top-level `personalization.memoryEnabled` fallback; a boolean, default `true`). Setting the switch to `false` does not delete `memories/memory.md`; it only makes `SkillCatalog::load` set `PromptResources::memory` to `None`. When `AGENTS.md` or `memories/memory.md` cannot be read because of corruption, excessive length or an illegal encoding, `SkillCatalog::load` logs a structured `warn` (only `error.code`, not the body or path) and omits that content, avoiding blocking the conversation.

### Player and media tool assembly

`MediaInput` accepts only project-relative paths, global asset-relative paths, or the output ID of a specified canvas and node. Project and node sources bind the project identity, canvas session, node and output when the call is accepted; `workspace` is used to resolve relative paths, check that they are regular files, and obtain the directory entry key and content revision. Asset library paths use their own authorization root. Historical output is still resolved by the same node output rules, and external URLs, absolute paths or the UI's `ProjectFileSource::absolute_path` are never handed to a decoder.

Cross-process decoding uses a private session directory opened by `PrivateTemporaryRoot`, into which `workspace` writes the authorized file snapshot exclusively; `media` receives only this staging path or size-limited bytes. Media files over the 100 MiB input limit are rejected, subtitle input is at most 8 MiB, and empty files are rejected. The application generates staging file names from supported extensions, acquires a concurrency slot before copying, always allows only one media source snapshot to be copied in memory, and releases the read buffer after writing completes. Path escapes, symbolic links, non-regular files and revision mismatches return stable errors; replacing a file during playback does not change the snapshot already opened.

`open_media_player` prepares the snapshot on Tokio and calls the [media player contract](media.md#playback). The player handle holds the temporary directory and the cancellation token, and the staging is removed only after shutdown; releasing the handle, leaving the project or closing the canvas terminates the owning session. The global asset library player is independent of project exit and is released when the viewer closes or the application quits. Control methods and single-subscriber latest-snapshot reads can be called on the GPUI executor. `seek` returns the seek generation requested immediately; both the player and the UI reject snapshots older than the current seek generation, and frame ownership travels with the snapshot. High-frequency frames and waveforms use separate return values, and writing pixels or audio samples into `AppEvent` is forbidden. The existing `auto/system` mode can use a detected FFmpeg without requiring the FFmpeg settings or the download/install feature to be opened first. When direct decoding is impossible and safe transcoding conditions exist, the same playback session prepares a compatible preview bounded by [media](media.md), progress is published with the player state, and cancellation stops the conversion.

**Processing and publication.** `start_media_operation` hands a typed tool to `media`, a text model, a generation provider or a local model; the second source of `AlignSubtitles` is validated independently through `MediaInput`. Long operations are managed by the [task center](#task-center). At the start it captures the source file revision, the target canvas session, and the associated source nodes and outputs; results land only in the private output directory of this task. Before publication it re-verifies the type, dimensions and size, file count, relative paths, project lease, canvas session and bound sources; an old session, a deleted target, or changed source output or disk revision returns `app.stale_edit`. Asset publication and `CanvasCommand::Batch` are completed serially in the current session queue, reusing the [data fields for putting files onto a canvas](#global-asset-library), with one undo item per batch. Cancellation is accepted before publication starts; once publication has started, the current batch is finished to avoid dangling references. On failure, only the artifacts exclusively created by this task and not referenced by the canvas are cleaned up, while source files and edits are always kept; a cleanup failure is logged separately as a structured error.

**Frame analysis.** Before the task starts, choose the key frames, video segments and original audio track outputs, and complete detection and the chosen artifacts from the same authorized source snapshot. Following the legacy rule, number the scenes and group them into sets of 12 items, generate the `S01`, `M01` and `A01` series outputs, and publish them in the same batch of commands. AI assistance is performed by the already selected text model, with reference prompts of at most 2000 Unicode scalars; local detection is completed before the assistance runs, and when there is no model or it fails, the local report and error state are kept. Transcription uses the assembled Whisper and uses the local model only for this operation; when it is not assembled or not ready, return that module's stable error. Clip retake uses the existing generation, quoting, cost confirmation and result-unknown chain; submission is allowed only when the real provider supports retake, and local cropping is not a substitute.

### Offscreen scene preview and framing

`render_scene_preview` checks the preview type against the open canvas and node. The panorama source comes from that node's currently authorized image output; limited image bytes are read by file revision, and external or parent-relative paths are not accepted. Lighting and multi-angle use the corresponding `scene` types. A shared device is created lazily in the background, and requests for the same preview are processed serially by canvas, node and input revision. Results are discarded after cancellation, a node change, or the canvas being replaced or closed; budgets, byte formats and GPU errors follow the contract of [scene](scene.md#device-and-preview-readback). What is handed to the UI is the `PreviewFrame` of one request, with no platform texture, queue or window handle. A device failure degrades the scene preview capability, and the rest of the UI and media playback keep working.

`start_scene_capture` uses `scene` to compute a fixed 1280×720 1-, 4- or 12-cell framing and the chosen collage layout. After the PNGs are produced in the background, it verifies the original canvas, source nodes and source revision, and finds positions for the whole group of results near the original node following the legacy avoidance rules. It publishes exclusively through `workspace` and creates image nodes with one `CanvasCommand::Batch`, applying the same cancellation and cleanup boundaries as the player assembly. The result returns only node IDs and does not put rendered bytes into the task center. Preview alone needs no previz session, and needs no media or Bevy runtime.

### Previz sessions and canvas assembly

The home page list is managed directly through `ProjectRegistry::{scenes,register_scene,rename_scene,forget_scene}`. Renaming changes only the display name in the list; removal only unregisters. Explicit creation or generation uses the chosen empty folder; `WorkspaceRoot::open` binds the directory identity and a session-specific edit lease, and the same directory cannot become two editing sessions at once. An existing scene only reads and parses `白模预演.json` (previz.json); a corrupted file returns `previz.invalid_scene` and keeps the original. The generation path hands the validated description, aspect ratio, duration and reference images to the existing Agent assembly, publishing an empty scene exclusively before registering it to avoid registering an empty shell. Any failed step reports the files already written exclusively; a retry first validates the existing files and refuses to overwrite foreign modifications. Attached images are validated at 4 images, 10 MiB each and 20 MiB per round, with actual formats limited to PNG/JPEG/WebP/GIF; the suggestion text and the legacy model/reasoning tier use the existing provider configuration.

`open_previz_studio` starts the companion program shipped with the application through the [Previz process protocol](previz.md#process-and-window). Only the fixed executable validated against the installation root is allowed. Opening the same session again activates the existing window. For a canvas source, it binds the original project edit lease, `CanvasId`, node ID and scene directory entry; saving publishes the validated assets through `SceneStorage` first, then saves the scene atomically by revision, and finally submits the old-field reference update in the same original canvas session. A failed save keeps the unsaved edits and the original reference; a failed canvas commit allows a safe retry against the same saved scene. A home page source only updates the scene directory and has no right to export into any currently open canvas. The cover is read only from the fixed `previz-cover.png` in the committed scene directory; an in-node scene uses `assets/<node ID>/previz-cover.png`. `app` reads the existing 320×180 PNG through `workspace` validation, returns `None` when the cover is missing, and neither starts the editor nor depends on scene.

On close, project switch or exit, the application asks the companion program to close and waits for a normal save or a user cancel; on cancel or save failure the original session is kept. When the companion process crashes, only the last committed scene is restored, the invalidation is recorded and this session's staging is cleaned up, without automatically replaying the save or restarting. Shutdown is bounded, and the scene-specific lease is released only after the child process and pipes have been reclaimed. When the companion program is not shipped or the GPU is unavailable, only previz is degraded.

Export is divided into saving to a user-chosen `SaveTarget` and explicitly exporting from a canvas node source into the original canvas. Formats are validated separately: PNG, MP4, UTF-8 Markdown or HTML; exporting to a canvas uses only supported image, video and text nodes and does not treat HTML as an executable interface. Temporary output is verified by `app` and published through `workspace`. Batch export to a canvas uses a layout of a scene overview column with one row per shot, avoiding existing nodes next to the target original node, following the single submission and failure cleanup of [Player and media tool assembly](#player-and-media-tool-assembly). A verified standalone scene file can only be exported to a user-chosen save target.

### Lifecycle

The startup order is: resolve the startup record directory, open the installation directory, initialize process-level logging, resolve the lock directory, open the plugin storage under the data directory, read global settings and restore the last active project, assemble business modules and start the plugin coordinator with its enabled generations. Automation scheduling starts only in the instance that holds the data directory lease, and dispatch is allowed only after a persistent claim per the contract of [agent](agent.md); on restart, unfinished claims are re-checked and operations with unknown results are not re-executed.

On shutdown, first stop accepting new work, stop scheduling and cancel cancellable active tasks. Wait for terminal states and checkpoints with a time limit, and keep the checkpoint of paid results still awaiting confirmation. The next start rebuilds recoverable state, and a provider network recovery is initiated explicitly through `resume_generation`. When a save fails, return an error and keep the session so that the caller can dispose of it and retry. On shutdown, close connectors first: stop new dispatch and reclaim child processes within the deadline through `McpClient::close` and `BrowserClient::shutdown`. A project switch likewise calls `close_owner` on the browser owner of the old project scope and invalidates its browser view handles. After closing the business modules, `flush` the logs in the background within bounds, distinguish a complete write, degradation and timeout per the result of [logging](logging.md), and then release the log guard.

### Data directory, credentials and updates

The default data directory is the platform's standard user directory: on macOS `$HOME/Library/Application Support/Openflow`, on Windows `%LOCALAPPDATA%\Openflow\data`, and on Linux `${XDG_DATA_HOME:-$HOME/.local/share}/openflow/data`. An explicit `--data-dir` accepts only an absolute path and takes precedence over the default; a development build that needs the repository's `data/` has the launcher pass it explicitly. It does not detect, copy or migrate Toonflow or a `data/` beside an old installation; existing files stay as they are, and the user can explicitly designate the data root and open projects. `StoragePaths` returns the actual data, installation and log directories, and the launcher and "About" display that result directly.

Provider API keys and connector secrets are stored by `app` in `<data dir>/credentials.json` with mode 0600 on Unix and atomic replacement through a temporary file in the same directory. The text and media provider entries in `settings.json` store only opaque `apiKeyRef` values (`keyring:v1:text-provider:<id>` / `keyring:v1:media-provider:<id>`); the scheme name is kept for compatibility and does not itself imply a system keychain. On read they are retrieved through `CredentialStore`, and the runtime path uses the in-memory `Secret`. A plaintext `apiKey` in legacy data remains readable and is migrated into the credentials file and rewritten as a reference when that provider is first saved successfully. Existing keychain entries are read on a file miss, written to the file, and then removed from the keychain; a failed migration or cleanup is logged and does not fail the read. An unreadable, corrupt or unknown-version credentials file returns `app.credential_store_unavailable`, keeps its bytes untouched, and never falls back to writing the key into settings. Connector credentials use the same rule: Web Search keys, A2A team tokens and MCP stdio environment values or Streamable HTTP headers are stored in `CredentialStore`, while the `connectors` subtree keeps only `keyring:v1:...` references; legacy plaintext values migrate on the first successful connector settings save. Secrets never enter `settings.json`, project files or logs.

The update channel, current version, update endpoint and signing public key are injected by build-time metadata. After `app` starts, the UI triggers the check; the supported channels use the manifest, download and minisign signature verification of `cargo-packager-updater`, `.deb` offers no in-application update, and development builds show no update source. Update checks, downloads and installations are background tasks that can be cancelled through a `TaskHandle`; a failure keeps the current installation and version, and the state is published through `AppEvent::UpdateChanged`. Production signing keys, release manifests and installation artifacts are outside this round of acceptance.

### Degradation and failures

Failures of project watching, restoring the last project at startup, or reading settings degrade through `CapabilityUnavailable` and are kept in the current capability snapshot. A failure to initialize logging does not prevent startup: the application continues without logging, the capability snapshot records `app.logging_unavailable`, and `logging::record_startup_failure` is called to write a startup failure file into the startup record directory (file name, content and overwrite rules are in [logging](logging.md#startup-failure-file)). The startup record directory is resolved before logging initialization by `startup_directory(environment)` (macOS `$HOME/Library/Application Support/Openflow Startup`, Windows `%LOCALAPPDATA%\Openflow\startup`, Linux `$XDG_STATE_HOME/openflow/startup` or `$HOME/.local/state/openflow/startup`). A write failure is only recorded in the capability snapshot. When `workspace` cannot open a project, keep the no-project state and show the reason. Missing settings start normally with initial values. Corrupted settings show `workspace.settings_corrupt`, the original stays at its path, and the application runs with temporary default settings and suspends persistence. Permission and other read failures show their respective IO errors, and the item is reopened after recovery. Updates to global settings and the project registration are merged and saved through [workspace](workspace.md#settings-file-and-project-list).

## Contracts

The interfaces cover the semantic project save and task delivery chains.

### Provided

The new semantic snapshot, project edit/history, cross-file rename, generation plan, Git checkpoint/recovery and media reclamation entry points follow the [project-model contracts](project-model.md#contracts). Canvas save and undo enter through the project transaction and project undo contracts; the canvas view, attachment and generation interfaces below remain the canvas module boundary.

The project and canvas interfaces are below. `app` resolves the data directory, installation directory and log directory and hands them to the launcher, and the application resolves the lock directory after logging starts. Each process initializes logging and the application once.

```rust
pub struct StoragePaths { }
impl StoragePaths {
    pub fn resolve(data_directory: Option<PathBuf>) -> Result<Self, AppError>;
    pub fn data(&self) -> &Path;
    pub fn installation(&self) -> &Path;
    pub fn logs(&self) -> &Path;
}

pub struct AppConfig { }
impl AppConfig {
    pub fn new(data_directory: PathBuf, installation_directory: PathBuf, log_config: LogConfig) -> Self;
    pub fn with_runtime(self, runtime: tokio::runtime::Handle) -> Self;
}

#[derive(Default)]
#[non_exhaustive]
pub struct PlatformPorts { }

pub struct ProjectLocation { }
impl ProjectLocation {
    pub fn new(directory: PathBuf) -> Self;
}

pub struct App { }
impl App {
    pub async fn start(config: AppConfig, ports: PlatformPorts) -> Result<App, AppError>;
    pub fn handle(&self) -> AppHandle;
    pub async fn shutdown(&mut self) -> Result<FlushOutcome, AppError>;
}

#[derive(Clone)]
pub struct AppHandle { }
impl AppHandle {
    pub async fn open_project(&self, location: ProjectLocation) -> Result<ProjectSummary, AppError>;
    pub async fn close_project(&self) -> Result<(), AppError>;
    pub async fn list_projects(&self) -> Result<Vec<ProjectSummary>, AppError>;
    pub async fn open_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError>;
    pub fn canvas_view(&self, canvas: &CanvasId) -> Result<CanvasView, AppError>;
    pub async fn apply_canvas(&self, canvas: &CanvasId, command: CanvasCommand) -> Result<CanvasChange, AppError>;
    pub async fn save_canvas(&self, canvas: &CanvasId, resolution: Option<SaveResolution>) -> Result<(), AppError>;
    pub fn subscribe(&self) -> (AppSnapshot, AppEvents);
}

pub struct ProjectSummary { }
impl ProjectSummary {
    pub fn directory(&self) -> &Path;
    pub fn name(&self) -> &str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CanvasId { }
impl CanvasId {
    pub fn as_u64(self) -> u64;
}
impl std::fmt::Display for CanvasId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
}
pub struct CanvasView { }
impl CanvasView {
    pub fn id(&self) -> &CanvasId;
    pub fn path(&self) -> &WorkspacePath;
    pub fn document(&self) -> &CanvasDocument;
    pub fn edit_revision(&self) -> u64;
    pub fn content_revision(&self) -> u64;
}

#[non_exhaustive]
pub enum SaveResolution {
    Reload { edit_revision: u64 },
    SaveCopy(WorkspacePath),
    Overwrite { observed_revision: Option<FileRevision> },
}

pub struct CanvasSaveState { }
impl CanvasSaveState {
    pub fn canvas(&self) -> &CanvasId;
    pub fn is_modified(&self) -> bool;
    pub fn save_error(&self) -> Option<&AppError>;
    pub fn external_change(&self) -> Option<&ExternalFileChange>;
}

pub struct AppSnapshot { }
impl AppSnapshot {
    pub fn sequence(&self) -> u64;
    pub fn project(&self) -> Option<&ProjectSummary>;
    pub fn canvases(&self) -> &[CanvasSaveState];
    pub fn unavailable_capabilities(&self) -> &[AppError];
}

pub struct AppEvents { }
impl AppEvents {
    pub async fn next(&mut self) -> Option<AppEventDelivery>;
}

#[non_exhaustive]
pub enum AppEventDelivery {
    Event { sequence: u64, event: AppEvent },
    ResyncRequired,
}

#[non_exhaustive]
pub enum AppEvent {
    ProjectChanged(Option<ProjectSummary>),
    CanvasOpened { canvas: CanvasId },
    CanvasChanged { canvas: CanvasId, change: CanvasChange },
    CanvasDirty { canvas: CanvasId, dirty: bool },
    CanvasReloaded { previous: CanvasId, canvas: CanvasId },
    SaveFailed { canvas: CanvasId, error: AppError },
    SaveSucceeded { canvas: CanvasId },
    CanvasCheckFailed { canvas: CanvasId, error: AppError },
    ExternalChange { path: WorkspacePath, change: Option<ExternalFileChange> },
    CapabilityUnavailable(AppError),
    UpdateChanged {
        status: UpdateStatus,
    },
}

#[non_exhaustive]
pub enum ExternalFileChange {
    Modified { revision: FileRevision },
    Removed,
}
```

An ordinary save passes `None`. The caller reads the verified disk revision or missing state from `CanvasSaveState::external_change` and the latest failure from `save_error`. A stable error is returned when there is no project or the session has ended, and a command that produced no change schedules no save. When a subscription lags, re-subscribe and then use `canvas_view` to obtain the current document. The snapshot's `unavailable_capabilities` provides `AppError`s with stable codes.

The task, project library, legacy route entry, Agent, media, connector and settings interfaces are below.

```rust
impl AppHandle {
    pub fn storage_paths(&self) -> StoragePaths;
    pub async fn create_project(&self, request: NewProject) -> Result<ProjectSummary, AppError>;
    pub async fn relocate_project(&self, previous: &Path, location: ProjectLocation) -> Result<ProjectSummary, AppError>;
    pub async fn forget_project(&self, directory: &Path) -> Result<(), AppError>;
    pub async fn delete_project(&self, directory: &Path, move_to_trash: bool) -> Result<(), AppError>;
    pub async fn close_project_discarding_unsaved(&self) -> Result<(), AppError>;
    pub fn take_pending_agent_message(&self) -> Option<PendingAgentMessage>;
    pub async fn check_project_directory(&self, directory: &Path) -> Result<ProjectDirectoryStatus, AppError>;
    pub fn clone_project(&self, request: CloneProjectRequest) -> Result<TaskHandle<ProjectSummary>, AppError>;
    pub fn export_project(&self, target: SaveTarget) -> Result<TaskHandle<ProjectExport>, AppError>;
    pub async fn list_project_entries(&self, path: &WorkspacePath) -> Result<Vec<ProjectEntry>, AppError>;
    pub async fn read_project_file(&self, path: &WorkspacePath) -> Result<Vec<u8>, AppError>;
    pub async fn create_project_file(&self, path: &WorkspacePath) -> Result<(), AppError>;
    pub async fn write_project_file(&self, path: &WorkspacePath, text: &str, expected: Option<FileRevision>) -> Result<FileRevision, AppError>;
    pub async fn import_attachment(&self, source: PathBuf) -> Result<Attachment, AppError>;
    pub async fn import_node_file(&self, canvas: &CanvasId, node: &NodeId, source: PathBuf, expected_content_revision: u64) -> Result<CanvasChange, AppError>;
    pub async fn rename_project_entry(&self, from: &WorkspacePath, to: &WorkspacePath) -> Result<(), AppError>;
    pub async fn copy_project_entry(&self, source: &WorkspacePath, target: &WorkspacePath) -> Result<(), AppError>;
    pub async fn create_project_directory(&self, path: &WorkspacePath) -> Result<(), AppError>;
    pub async fn project_file_source(&self, path: &WorkspacePath) -> Result<ProjectFileSource, AppError>;
    pub async fn project_file_revision(&self, path: &WorkspacePath) -> Result<Option<FileRevision>, AppError>;
    pub async fn reveal_project_entry(&self, path: &WorkspacePath) -> Result<(), AppError>;
    pub async fn import_chat_image(&self, url: &str) -> Result<ImportedImage, AppError>;
    pub async fn save_project_file_as(&self, path: &WorkspacePath, target: SaveTarget) -> Result<(), AppError>;
    pub async fn open_url(&self, url: &str) -> Result<(), AppError>;
    pub async fn delete_project_entry(&self, path: &WorkspacePath, recursive: bool) -> Result<(), AppError>;
    pub async fn copy_canvas_nodes(&self, canvas: &CanvasId, selection: &[NodeId]) -> Result<(), AppError>;
    pub async fn paste_canvas_nodes(&self, canvas: &CanvasId, token: &str, position: Point) -> Result<CanvasChange, AppError>;

    pub fn generate(&self, request: GenerationRequest) -> Result<TaskHandle<GenerationOutput>, AppError>;
    pub fn resume_generation(&self, task: &TaskId) -> Result<TaskHandle<GenerationOutput>, AppError>;
    pub async fn open_agent_session(&self, file: Option<SessionFile>) -> Result<SessionHandle, AppError>;
    pub async fn subscribe_agent_session(&self, session: &SessionHandle) -> Result<(SessionSnapshot, EventStream), AppError>;
    pub async fn send_agent_message(&self, request: AgentMessage) -> Result<TaskHandle<AgentOutput>, AppError>;
    pub async fn apply_agent_command(&self, session: &SessionHandle, command: AgentCommand) -> Result<AgentCommandResult, AppError>;
    pub async fn fork_agent_session(&self, source: &SessionHandle, entry_id: &str, point: ForkPoint) -> Result<ForkedSession, AppError>;
    pub async fn fork_agent_session_at_end(&self, file: &SessionFile) -> Result<ForkedSession, AppError>;
    pub fn task(&self, task: &TaskId) -> Option<TaskSnapshot>;
    pub fn retry(&self, task: &TaskId) -> Result<TaskId, AppError>;
    pub fn open_result(&self, task: &TaskId) -> Result<Option<TaskResult>, AppError>;
    pub fn cancel(&self, task: &TaskId) -> Result<(), AppError>;
    pub fn answer_question(&self, id: QuestionId, answer: QuestionAnswer) -> Result<(), AppError>;
    pub fn answer_approval(&self, id: ApprovalId, decision: ApprovalDecision) -> Result<(), AppError>;

    pub async fn settings(&self) -> Result<Settings, AppError>;
    pub async fn update_settings(&self, expected: SettingsRevision, patch: SettingsPatch) -> Result<Settings, AppError>;

    pub async fn connector_settings(&self) -> Result<ConnectorSettingsSnapshot, AppError>;
    pub async fn apply_connector_command(&self, expected: ConnectorSettingsRevision, command: ConnectorSettingsCommand) -> Result<ConnectorSettingsSnapshot, AppError>;
    pub fn start_connector_operation(&self, operation: ConnectorOperation) -> Result<TaskHandle<ConnectorOperationResult>, AppError>;
    pub fn connector_operation_result(&self, task: &TaskId) -> Result<Option<ConnectorOperationResult>, AppError>;
    pub async fn watch_connector_browser(&self, session: BrowserSessionId) -> Result<ConnectorBrowserView, AppError>;
    pub fn update_status(&self) -> UpdateStatus;
    pub fn check_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError>;
    pub fn download_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError>;
    pub fn install_update(&self) -> Result<TaskHandle<UpdateStatus>, AppError>;
    pub fn logs(&self) -> LogsHandle;
}

impl AppSnapshot {
    pub fn tasks(&self) -> &[TaskSnapshot];
    pub fn pending_questions(&self) -> &[PendingQuestion];
    pub fn pending_approvals(&self) -> &[PendingApproval];
}

pub struct TaskHandle<T> { }
impl<T> TaskHandle<T> {
    pub fn id(&self) -> &TaskId;
    pub fn cancel(&self);
    pub async fn result(self) -> Result<T, AppError>;
}

#[non_exhaustive]
pub enum ApprovalRequest {
    ProcessLaunch { server: McpServerId, digest: ApprovalDigest },
    NonLoopbackHttp { server: McpServerId, digest: ApprovalDigest },
    BundleInstall { plan: McpBundleDigest },
    BundleRemoval { bundle: Uuid },
    RuntimeProbe { kind: McpBundleRuntimeKind, path: PathBuf },
    AgentCommand { approval: CommandApproval },
    AgentPatch { approval: PatchApproval },
    GenerationCost {
        canvas: CanvasId,
        node: NodeId,
        provider: String,
        total: f64,
        price: String,
        reminder: CostReminder,
    },
}

pub struct PendingApproval { }
impl PendingApproval {
    pub fn id(&self) -> &ApprovalId;
    pub fn request(&self) -> &ApprovalRequest;
    pub fn project(&self) -> Option<&ProjectSummary>;
    pub fn task(&self) -> Option<&TaskId>;
    pub fn session(&self) -> Option<&SessionHandle>;
}

pub struct ConnectorGrant { }
impl ConnectorGrant {
    pub fn server(&self) -> &McpServerId;
    pub fn scope(&self) -> ConnectorGrantScope;
    pub fn digest(&self) -> &ApprovalDigest;
}

pub struct TaskSnapshot { }
impl TaskSnapshot {
    pub fn id(&self) -> &TaskId;
    pub fn name(&self) -> &str;
    pub fn task_type(&self) -> TaskType;
    pub fn source(&self) -> &TaskSource;
    pub fn elapsed(&self, now: Instant) -> Duration;
    pub fn retryable(&self) -> bool;
    pub fn result(&self) -> Option<&TaskResult>;
    pub fn progress(&self) -> Option<&TaskProgress>;
    pub fn cancellation_requested(&self) -> bool;
    pub fn state(&self) -> &TaskState;
}

#[non_exhaustive]
pub enum TaskType {
    ImageGeneration,
    VideoGeneration,
    AudioGeneration,
    CanvasRun,
    AgentRun,
    AssetImport,
    ProjectExport,
    ProjectClone,
    TextSearch,
    TextReplace,
    Quote,
    ProviderSetup,
    Update,
    Other,
}

pub struct TaskSource { }
impl TaskSource {
    pub fn project(project_id: u64, project_name: impl Into<String>) -> Self;
    pub fn with_canvas(self, canvas: CanvasId) -> Self;
    pub fn with_node(self, canvas: CanvasId, node: NodeId) -> Self;
    pub fn with_node_label(self, label: impl Into<String>) -> Self;
    pub fn with_asset(self, asset: AssetPath) -> Self;
    pub fn project_name(&self) -> Option<&str>;
    pub fn node(&self) -> Option<&NodeId>;
    pub fn node_label(&self) -> Option<&str>;
    pub fn asset(&self) -> Option<&AssetPath>;
}

pub struct TaskResult { }
impl TaskResult {
    pub fn media(media: Vec<TaskResultMedia>) -> Self;
    pub fn media_items(&self) -> &[TaskResultMedia];
    pub fn is_empty(&self) -> bool;
}

pub struct TaskResultMedia { }
impl TaskResultMedia {
    pub fn project_file(path: WorkspacePath, asset_type: AssetType) -> Self;
    pub fn asset(path: AssetPath, asset_type: AssetType) -> Self;
    pub fn path(&self) -> &TaskResultPath;
    pub fn asset_type(&self) -> AssetType;
}

#[non_exhaustive]
pub enum TaskResultPath {
    ProjectFile(WorkspacePath),
    Asset(AssetPath),
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct SettingsPatch { }
impl SettingsPatch {
    pub fn new(values: Map<String, Value>) -> Self;
    pub fn with_value(self, key: impl Into<String>, value: Value) -> Self;
    pub fn with_path(self, path: Vec<String>, value: Value) -> Self;
    pub fn values(&self) -> &Map<String, Value>;
    pub fn paths(&self) -> &[(Vec<String>, Value)];
}

#[non_exhaustive]
pub enum TaskState {
    Queued,
    Running,
    Succeeded,
    Failed(AppError),
    Cancelled,
    Interrupted,
    ResultUnknown(AppError),
}

pub trait CredentialStore: Send + Sync {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret<String>>, AppError>;
    fn set(&self, key: &CredentialKey, secret: &Secret<String>) -> Result<(), AppError>;
    fn delete(&self, key: &CredentialKey) -> Result<(), AppError>;
}

#[non_exhaustive]
pub enum UpdateStatus {
    Unavailable { channel: String, reason: String },
    PackageManager { channel: String },
    Idle { channel: String, checked_at_ms: Option<u64> },
    Checking { channel: String },
    UpToDate { channel: String, version: String, checked_at_ms: u64 },
    Available { channel: String, version: String, notes: Option<String> },
    Downloading { channel: String, version: String, received: u64, total: Option<u64> },
    Downloaded { channel: String, version: String },
    Installing { channel: String, version: String },
    Failed { channel: String, error: AppError },
}
```

- `TaskSnapshot` provides the latest progress, cancellation state and terminal summary, plus the display name, task type, source, elapsed time, retry availability and result reference for the task center. `elapsed(now)` is computed from the stored start and finish instants at render time and is never stored as a growing value; a task registered directly in a terminal state reports zero elapsed. `Failed` and `ResultUnknown` carry an `AppError`. `PendingQuestion` and `PendingApproval` provide the request ID, the owning object and the form or approval content. `CanvasSaveState` provides the canvas ID, whether the current edit is unsaved, the latest save error and the verified external change. `None` in a change event means the previous change notice has been cleared, and re-subscription can read the latest state from the snapshot.
- `retry` accepts a failed, interrupted or result-unknown task only while its registration still holds the original inputs and the task still belongs to the current project. It starts a new execution through the normal entry point and returns the new task ID; a result-unknown generation is retried through `resume_generation` with the original task ID. A started retry consumes the stored inputs, so the same snapshot cannot be retried twice; a retry attempt that fails to start keeps them. Tasks registered without inputs return `app.task_not_retryable`.
- `open_result` returns the media targets recorded by a succeeded task so the UI can open them in the media viewer; a running, failed or cancelled task returns `app.task_not_finished`, and a succeeded task whose kind produces no result returns `None`.
- The arguments, failure boundaries and `ConnectorOperationResult` of the five connector methods are defined by [connectors](connectors.md#host-assembly-contract) and listed and implemented by `app` here; `ConnectorOperation` additionally includes `ImportLegacySettings`, and the result additionally includes `LegacyImport(LegacyImportReport)`. `ConnectorSettingsSnapshot::view()` returns a typed projection without credentials; the UI modifies MCP servers, A2A registrations, browser, search and fetch settings through `ConnectorSettingsCommand` and does not assemble `connectors` private JSON. `ConnectorSettingsChange` is kept for internal migration and contract tests.
- `CredentialStore` is the credential backend port held by `app`; the default implementation reads and writes the local `credentials.json` file and uses `keyring` only to read and remove legacy entries, and `TestAppHarness` injects an in-memory stand-in. Provider keys appear in settings only as opaque `apiKeyRef` values.
- `UpdateStatus`, `UpdateConfig` and the three update task entry points are in [Data directory, credentials and updates](#data-directory-credentials-and-updates); build-time variables in `Cargo.toml` provide the channel, endpoint and public key.
- `TaskHandle<T>` is the uniform return of every long task entry point; `send_agent_message`, `generate`, `clone_project`, `export_project` and connector operations all return it, with `T` being their respective output type.
- `update_settings` and `apply_connector_settings` use the revision observed by the caller. A changed revision returns `app.conflict` and nothing is written. `SettingsPatch` supports writing a single-segment root key with `with_value` (keeping backward compatibility) and a multi-segment nested path with `with_path` (such as `["settings", "ui", "theme"]`). Root keys are applied in `values()` iteration order, then nested paths in `paths()` insertion order. Submit once through [`SettingsStore::set_many_if`](workspace.md#settings-file-and-project-list), preserving unrelated fields. An empty path or empty path segment in `with_path`, or a non-object intermediate segment in the path, returns `workspace.invalid_settings_value` and the whole patch is not written. An empty patch still verifies the disk revision.
- `resume_generation` queries by the existing task ID, verifies the artifacts or resumes the attachment. Concurrent requests share an already running resume task. Without recovery evidence it returns `app.task_not_resumable` and keeps the result-unknown state.
- `open_agent_session` opens the specified session in the current project, or creates a session when `file` is empty. Session files from `master` and the old `.agent/sessions` directory are outside project session loading. A supported file with an unsupported record version or damage is listed as read-only, and opening it returns `agent.session_invalid`. `SessionFile`, `SessionHandle`, `SessionSnapshot`, `EventStream` and `SessionDelivery` are re-exported through `app`. Subscribing and sending both verify that the session belongs to the current project. An Agent session subscription that lags returns `SessionDelivery::ResyncRequired`, and a new snapshot and stream are obtained through `subscribe_agent_session`.
- `AgentMessage` binds the opened session, the optional current canvas, the message, the run options and an optional `PromptHelpTurn` for a prompt-help session (`with_prompt_help`, `prompt_help`). `UserMessage` and `RunOptions` are re-exported through `app`. `SendOutcome::Prepared` allocates a new application task ID, and `Queued` returns the task handle of an already registered run. `AgentOutput` returns the run ID, the session and a terminal summary. `PromptHelpTurn` carries `node`, `live_prompt` and `PromptHelpIntent`; `PromptProposal` exposes `call_id`, `node`, `base_prompt`, `proposed_prompt`, `summary`, `diagnostics` and `status`, and `PromptProposalDiagnostic` exposes `code`, `severity`, `message`, `field`, `expected` and `range` (severity is the stable `error` or `warning` string). `open_prompt_help_session` opens or creates the node-bound session, and the other prompt-help methods follow the lifecycle in [UI support interfaces](#ui-support-interfaces) and the acceptance path in [Agent assembly](#agent-assembly).
- `apply_agent_command` verifies that the session still belongs to the current project and re-exports `AgentCommand`. `AgentCommandResult` returns `SessionChanged(SessionSnapshot)`, `Branched(SessionHandle)` or `Started(TaskHandle<AgentOutput>)`. Start-class commands and sending share the task registration, scope binding and start order of the pending handle.
- `AppEvents::next` returning `None` means the subscription has ended. After `ResyncRequired`, stop delivering increments from the old subscription. The recovery flow has `ui` call `subscribe` again and update the interface with the new snapshot.
- `None` in `SaveResolution::Overwrite` only means the target was missing when the user confirmed; submission still uses exclusive creation. When a live change invalidates a pending conflict, a new conflict is returned.
- The remaining methods are completed per the corresponding business contracts.
- `PlatformPorts` are ports provided by `ui`/the platform to keep `app` free of GPUI; tests use fakes. The ports are in [Required ports](#required-ports).
- `AppError` is the general error of [types](types.md). Each business crate's typed error implements `From` in its own crate; `logging`'s `LogError` is converted by `app` with a plain function that keeps the stable code and records the cause chain as `causes`; `app`'s own failures use `app.*` codes. `ui` localizes by code.

The UI support interfaces are below; the designs are in [Document sessions](#document-sessions), [Global asset library](#global-asset-library), [Canvas run orchestration](#canvas-run-orchestration), [UI support interfaces](#ui-support-interfaces), [Project full-text search and replace](#project-full-text-search-and-replace) and [Personalization documents and local memory](#personalization-documents-and-local-memory). The business types `ui` needs for rendering are re-exported as well; logging types are not re-exported, and `ui` depends on `logging` directly.

```rust
pub use types::{ErrorCode, ErrorId, ExternalMessage, ParamValue, StageCode};
pub use canvas::{ArrangeScope, Node, NodeStyle, Size};
pub use agent::{
    AgentMention, AgentQueue, AgentStats, Automation, AutomationCommand, AutomationInput,
    AutomationRun, AutomationRunStatus, AutomationSchedule, AutomationSource, Checklist,
    ChecklistItem, ChecklistStatus, CommandStream, ContextUsage, DeliveryMode, ForkPoint,
    ForkedSession, GoalCommand, GoalState, GoalStatus, MentionSource, MessagePart, ModelSelection,
    PatchFileView, PatchPhase, PeerMessageView, PlanState, QueueCommand, QueuedMessage,
    QuestionField, ReportView, SessionMessage, SessionMessageRole, SessionRevision, SessionSummary,
    SkillEntry, SubAgentStatus, SubAgentView, ToolCallView, ToolStatus, UserMessageDraft,
    UserMessageView,
};
pub use providers::{
    AudioReference, AudioRequest, DiscoveredModel, ImageRequest, KeyBalance, MediaInput,
    MediaInputSource, MediaProviderConfig, MediaSelection, MediaSource, MediaTimeouts, MediaType,
    ModelConfig, Protocol, ProviderBalance, ProviderConfig, ProviderDescriptor, ProviderModel,
    ProviderModelType, ProviderPrice, ReasoningEfforts, ReferenceMode, ReferenceSlot,
    ThinkingLevel, VideoMode, VideoRequest,
};

pub fn project_export_file_name(name: &str) -> String;

impl AppHandle {
    pub fn pending_question(&self, id: &QuestionId) -> Option<PendingQuestion>;
    pub fn pending_approval(&self, id: &ApprovalId) -> Option<PendingApproval>;

    pub async fn list_agent_sessions(&self) -> Result<Vec<SessionSummary>, AppError>;
    pub async fn delete_agent_session(&self, file: &SessionFile) -> Result<(), AppError>;
    pub async fn list_skills(&self) -> Result<Vec<SkillEntry>, AppError>;
    pub async fn automations(&self) -> Result<Vec<Automation>, AppError>;
    pub async fn update_automation(&self, command: AutomationCommand) -> Result<Vec<Automation>, AppError>;
    pub async fn mention_candidates(&self, query: MentionQuery) -> Result<MentionPage, AppError>;
    pub async fn resolve_mention(&self, candidate: MentionCandidateRef) -> Result<AgentMention, AppError>;
    pub async fn open_prompt_help_session(&self, node: SymbolId) -> Result<SessionHandle, AppError>;
    pub fn preview_compilation_for_prompt(&self, node: SymbolId, prompt: String) -> Result<TaskHandle<CompileResult>, AppError>;
    pub async fn prompt_help_proposals(&self, session: &SessionHandle, node: &SymbolId) -> Result<Vec<PromptProposal>, AppError>;
    pub fn prompt_proposals_from_snapshot(snapshot: &SessionSnapshot, node: &SymbolId) -> Vec<PromptProposal>;
    pub async fn accept_prompt_help_proposal(&self, session: &SessionHandle, node: SymbolId, call_id: String, live_prompt: String) -> Result<SessionSnapshot, AppError>;
    pub async fn discard_prompt_help_proposal(&self, session: &SessionHandle, node: SymbolId, call_id: String) -> Result<SessionSnapshot, AppError>;
    pub async fn rename_prompt_help_session(&self, from: SymbolId, to: SymbolId) -> Result<(), AppError>;
    pub async fn detach_prompt_help_session(&self, node: SymbolId) -> Result<(), AppError>;

    pub async fn text_provider_settings(&self) -> Result<TextProviderSettings, AppError>;
    pub async fn apply_text_provider_settings(&self, expected: SettingsRevision, change: TextProviderChange) -> Result<TextProviderSettings, AppError>;
    pub fn discover_text_models(&self, draft: TextProviderDraft) -> Result<TaskHandle<Vec<DiscoveredModel>>, AppError>;
    pub async fn media_provider_settings(&self) -> Result<MediaProviderSettings, AppError>;
    pub async fn apply_media_provider_settings(&self, expected: SettingsRevision, change: MediaProviderChange) -> Result<MediaProviderSettings, AppError>;
    pub fn media_balance(&self, provider: &str, fresh: bool) -> Result<TaskHandle<ProviderBalanceSnapshot>, AppError>;

    pub async fn open_document(&self, path: &WorkspacePath) -> Result<DocumentView, AppError>;
    pub fn document_view(&self, document: &DocumentId) -> Result<DocumentView, AppError>;
    pub async fn save_document(&self, document: &DocumentId, text: String, resolution: Option<SaveResolution>) -> Result<DocumentView, AppError>;
    pub async fn close_document(&self, document: &DocumentId) -> Result<(), AppError>;

    pub async fn create_canvas(&self, path: &WorkspacePath) -> Result<CanvasView, AppError>;
    pub async fn arrange_canvas(&self, canvas: &CanvasId, scope: ArrangeScope, measured: Vec<(NodeId, Size)>, available: Option<Size>) -> Result<CanvasChange, AppError>;
    pub async fn project_overview(&self, directory: &Path) -> Result<ProjectOverview, AppError>;
    pub async fn rename_project(&self, directory: &Path, name: &str) -> Result<ProjectSummary, AppError>;
    pub fn export_registered_project(&self, directory: &Path, target: SaveTarget) -> Result<TaskHandle<ProjectExport>, AppError>;

    pub async fn list_assets(&self, directory: &AssetPath, query: AssetQuery) -> Result<AssetPage, AppError>;
    pub async fn asset_file_source(&self, path: &AssetPath) -> Result<AssetFileSource, AppError>;
    pub fn import_assets(&self, sources: Vec<PathBuf>, directory: AssetPath) -> Result<TaskHandle<AssetImportReport>, AppError>;
    pub async fn create_asset_directory(&self, path: &AssetPath) -> Result<(), AppError>;
    pub async fn rename_asset(&self, from: &AssetPath, to: &AssetPath) -> Result<(), AppError>;
    pub async fn delete_asset(&self, path: &AssetPath, recursive: bool) -> Result<(), AppError>;
    pub async fn add_asset_to_canvas(&self, canvas: &CanvasId, assets: Vec<AssetPath>, position: Point) -> Result<CanvasImportReport, AppError>;
    pub async fn import_files_to_canvas(&self, canvas: &CanvasId, sources: Vec<PathBuf>, position: Point) -> Result<CanvasImportReport, AppError>;
    pub async fn save_selection_to_assets(&self, canvas: &CanvasId, request: SaveToAssets) -> Result<AssetSaveReport, AppError>;

    pub fn run_canvas(&self, canvas: &CanvasId, scope: RunScope) -> Result<TaskHandle<CanvasRunOutput>, AppError>;
    pub fn node_run_states(&self, canvas: &CanvasId) -> Result<Vec<(NodeId, NodeRunState)>, AppError>;
    pub fn quote_generation(&self, request: GenerationRequest, fresh: bool) -> Result<TaskHandle<Option<ProviderPrice>>, AppError>;

    pub fn search_project_text(&self, request: TextSearchRequest) -> Result<TaskHandle<TextSearchReport>, AppError>;
    pub fn replace_project_text(&self, request: TextReplaceRequest) -> Result<TaskHandle<TextReplaceReport>, AppError>;

    pub async fn personalization_document(&self, target: PersonalizationDocument) -> Result<PersonalizationSnapshot, AppError>;
    pub async fn save_personalization_document(&self, target: PersonalizationDocument, expected: &PersonalizationRevision, text: String) -> Result<PersonalizationSnapshot, AppError>;
    pub async fn delete_local_memory(&self) -> Result<(), AppError>;
}

impl AppSnapshot {
    pub fn documents(&self) -> &[DocumentSaveState];
}

impl GenerationRequest {
    pub fn with_target(self, canvas: CanvasId, node: NodeId) -> Self;
    pub fn target(&self) -> Option<(&CanvasId, &NodeId)>;
}

pub struct TextProviderSettings { }
impl TextProviderSettings {
    pub fn revision(&self) -> &SettingsRevision;
    pub fn providers(&self) -> &[TextProviderEntry];
}

pub struct TextProviderEntry { }
impl TextProviderEntry {
    pub fn config(&self) -> &ProviderConfig;
    pub fn has_api_key(&self) -> bool;
}

#[non_exhaustive]
pub enum TextProviderChange {
    Upsert { config: ProviderConfig, api_key: Option<String> },
    Remove { provider: String },
    UpdateModel { provider: String, model: ModelConfig },
}

pub struct TextProviderDraft { }
impl TextProviderDraft {
    pub fn new(config: ProviderConfig) -> Self;
    pub fn with_api_key(self, api_key: String) -> Self;
}

pub struct MediaProviderSettings { }
impl MediaProviderSettings {
    pub fn revision(&self) -> &SettingsRevision;
    pub fn providers(&self) -> &[MediaProviderEntry];
    pub fn legacy_providers(&self) -> &[LegacyMediaProvider];
}

pub struct MediaProviderEntry { }
impl MediaProviderEntry {
    pub fn descriptor(&self) -> &ProviderDescriptor;
    pub fn settings(&self) -> &Map<String, Value>;
    pub fn has_api_key(&self) -> bool;
    pub fn available_models(&self) -> &[String];
    pub fn cost_reminder(&self) -> CostReminder;
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CostReminder {
    pub enabled: bool,
    pub amount: f64,
}
impl CostReminder {
    pub fn new(enabled: bool, amount: f64) -> Self;
}
impl Default for CostReminder {
    fn default() -> Self;
}

pub struct LegacyMediaProvider { }
impl LegacyMediaProvider {
    pub fn file_name(&self) -> &str;
    pub fn provider(&self) -> Option<&str>;
    pub fn sha256(&self) -> &str;
    pub fn config_keys(&self) -> &[String];
}

#[non_exhaustive]
pub enum MediaProviderChange {
    Configure { provider: String, settings: Map<String, Value>, api_key: Option<String> },
    Clear { provider: String },
    SetCostReminder { provider: String, reminder: CostReminder },
    RemoveLegacy { file_name: String, confirmation: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId { }
impl DocumentId {
    pub fn as_u64(self) -> u64;
}
impl std::fmt::Display for DocumentId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result;
}
pub struct DocumentView { }
impl DocumentView {
    pub fn id(&self) -> &DocumentId;
    pub fn path(&self) -> &WorkspacePath;
    pub fn text(&self) -> &Arc<str>;
    pub fn encoding(&self) -> TextEncoding;
    pub fn revision(&self) -> &FileRevision;
}

#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

pub struct DocumentSaveState { }
impl DocumentSaveState {
    pub fn document(&self) -> &DocumentId;
    pub fn path(&self) -> &WorkspacePath;
    pub fn save_error(&self) -> Option<&AppError>;
    pub fn external_change(&self) -> Option<&ExternalFileChange>;
}

pub struct ProjectOverview { }
impl ProjectOverview {
    pub fn cover(&self) -> Option<&Path>;
    pub fn canvas_count(&self) -> usize;
    pub fn last_opened_ms(&self) -> Option<u64>;
    pub fn truncated(&self) -> bool;
}

pub struct AssetPath { }
impl AssetPath {
    pub fn root() -> Self;
    pub fn parse(text: &str) -> Result<Self, AppError>;
    pub fn as_str(&self) -> &str;
}

#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct AssetQuery {
    pub text: Option<String>,
    pub types: AssetTypeFilter,
    pub sort: AssetSort,
    pub cursor: Option<AssetCursor>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetTypeFilter {
    #[default]
    All,
    Only(AssetType),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetType {
    Directory,
    Image,
    Video,
    Audio,
    Document,
    Model3d,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum AssetSort {
    #[default]
    Name,
    ModifiedNewest,
    Size,
}

pub struct AssetCursor { }
pub struct AssetPage { }
impl AssetPage {
    pub fn entries(&self) -> &[AssetEntry];
    pub fn next(&self) -> Option<&AssetCursor>;
    pub fn truncated(&self) -> bool;
}

pub struct AssetEntry { }
impl AssetEntry {
    pub fn path(&self) -> &AssetPath;
    pub fn name(&self) -> &str;
    pub fn asset_type(&self) -> AssetType;
    pub fn size(&self) -> Option<u64>;
    pub fn modified_ms(&self) -> Option<u64>;
    pub fn mime_type(&self) -> Option<&str>;
}

pub struct AssetFileSource { }
impl AssetFileSource {
    pub fn path(&self) -> &AssetPath;
    pub fn absolute_path(&self) -> &Path;
    pub fn size(&self) -> u64;
    pub fn mime_type(&self) -> &str;
    pub fn modified_ms(&self) -> u64;
}

pub struct AssetImportReport { }
impl AssetImportReport {
    pub fn imported(&self) -> &[AssetPath];
    pub fn failed(&self) -> &[(PathBuf, AppError)];
}

pub struct CanvasImportReport { }
impl CanvasImportReport {
    pub fn change(&self) -> Option<&CanvasChange>;
    pub fn nodes(&self) -> &[NodeId];
    pub fn failed(&self) -> &[(String, AppError)];
}

#[non_exhaustive]
pub struct SaveToAssets {
    pub nodes: Vec<NodeId>,
    pub directory: AssetPath,
    pub file_name: Option<String>,
    pub output_id: Option<String>,
}
impl SaveToAssets {
    pub fn new(nodes: Vec<NodeId>, directory: AssetPath) -> Self;
    pub fn with_file_name(self, file_name: String) -> Self;
    pub fn with_output_id(self, output_id: String) -> Self;
}

pub struct AssetSaveReport { }
impl AssetSaveReport {
    pub fn saved(&self) -> &[AssetPath];
    pub fn failed(&self) -> &[(String, AppError)];
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RunScope {
    Node(NodeId),
    Downstream(NodeId),
    All,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum NodeRunState {
    Waiting,
    Running { task: Option<TaskId>, progress: Option<TaskProgress> },
    Succeeded,
    Failed(AppError),
    ResultUnknown { task: TaskId, error: AppError },
    Cancelled,
    Blocked,
    Skipped,
}

pub struct CanvasRunOutput { }
impl CanvasRunOutput {
    pub fn nodes(&self) -> &[(NodeId, NodeRunState)];
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MentionScope {
    CurrentCanvas { canvas: CanvasId },
    ProjectCanvases,
    CanvasFile { path: WorkspacePath },
    Assets { directory: AssetPath },
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MentionQuery {
    pub scope: MentionScope,
    pub text: Option<String>,
    pub limit: Option<usize>,
    pub cursor: Option<MentionCursor>,
}
impl MentionQuery {
    pub fn new(scope: MentionScope) -> Self;
    pub fn with_text(self, text: impl Into<String>) -> Self;
    pub fn with_limit(self, limit: usize) -> Self;
    pub fn with_cursor(self, cursor: MentionCursor) -> Self;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCursor { }

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MentionCandidateRef {
    CanvasOutput {
        canvas: WorkspacePath,
        node: NodeId,
        output_id: Option<String>,
    },
    CanvasFile {
        path: WorkspacePath,
    },
    AssetFile {
        path: AssetPath,
    },
    AssetDirectory {
        path: AssetPath,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionThumbnail { }
impl MentionThumbnail {
    pub fn path(&self) -> &str;
    pub fn mime_type(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionCandidate { }
impl MentionCandidate {
    pub fn reference(&self) -> &MentionCandidateRef;
    pub fn label(&self) -> &str;
    pub fn detail(&self) -> Option<&str>;
    pub fn data_type(&self) -> Option<&str>;
    pub fn available(&self) -> bool;
    pub fn thumbnail(&self) -> Option<&MentionThumbnail>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionPage { }
impl MentionPage {
    pub fn items(&self) -> &[MentionCandidate];
    pub fn next(&self) -> Option<&MentionCursor>;
}

#[non_exhaustive]
pub enum PromptHelpIntent { Refine, WriteFully, AddDetail, MoreCinematic, Shorter, ChangeScene }

pub struct PromptHelpTurn { }
impl PromptHelpTurn {
    pub fn new(node: SymbolId, live_prompt: impl Into<String>, intent: PromptHelpIntent) -> Self;
    pub fn node(&self) -> &SymbolId;
    pub fn live_prompt(&self) -> &str;
    pub fn intent(&self) -> PromptHelpIntent;
}

#[non_exhaustive]
pub enum PromptProposalStatus { Pending, Valid, Invalid, Accepted, Discarded, Superseded }

pub struct PromptProposalDiagnostic { }
impl PromptProposalDiagnostic {
    pub fn code(&self) -> &str;
    pub fn severity(&self) -> &str;
    pub fn message(&self) -> &str;
    pub fn field(&self) -> Option<&str>;
    pub fn expected(&self) -> Option<&str>;
    pub fn range(&self) -> Option<&Range<usize>>;
}

pub struct PromptProposal { }
impl PromptProposal {
    pub fn call_id(&self) -> &str;
    pub fn node(&self) -> &SymbolId;
    pub fn base_prompt(&self) -> &str;
    pub fn proposed_prompt(&self) -> &str;
    pub fn summary(&self) -> Option<&str>;
    pub fn diagnostics(&self) -> &[PromptProposalDiagnostic];
    pub fn status(&self) -> PromptProposalStatus;
}

impl AgentMessage {
    pub fn with_prompt_help(self, turn: PromptHelpTurn) -> Self;
    pub fn prompt_help(&self) -> Option<&PromptHelpTurn>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderBalanceSnapshot { }
impl ProviderBalanceSnapshot {
    pub fn provider(&self) -> &str;
    pub fn balance(&self) -> &ProviderBalance;
    pub fn fetched_at_ms(&self) -> u64;
    pub fn from_cache(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextSearchRequest {
    pub query: String,
    pub case_sensitive: bool,
}
impl TextSearchRequest {
    pub fn new(query: impl Into<String>) -> Self;
    pub fn with_case_sensitive(self, case_sensitive: bool) -> Self;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TextSearchLimit {
    DirectoryCap,
    FileCap,
    BytesCap,
    MatchCap,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMatchSnippet { }
impl TextMatchSnippet {
    pub fn before(&self) -> &str;
    pub fn matched(&self) -> &str;
    pub fn after(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSearchMatch { }
impl TextSearchMatch {
    pub fn line(&self) -> usize;
    pub fn column(&self) -> usize;
    pub fn match_range(&self) -> Range<usize>;
    pub fn snippet(&self) -> &TextMatchSnippet;
}

#[derive(Clone, Debug)]
pub struct TextSearchFileResult { }
impl TextSearchFileResult {
    pub fn path(&self) -> &WorkspacePath;
    pub fn revision(&self) -> &FileRevision;
    pub fn encoding(&self) -> TextEncoding;
    pub fn matches(&self) -> &[TextSearchMatch];
    pub fn exceeded_cap(&self) -> bool;
}

#[derive(Clone, Debug)]
pub struct TextSearchReadError { }
impl TextSearchReadError {
    pub fn path(&self) -> &WorkspacePath;
    pub fn error(&self) -> &AppError;
}

#[derive(Clone, Debug)]
pub struct TextSearchReport { }
impl TextSearchReport {
    pub fn files(&self) -> &[TextSearchFileResult];
    pub fn scanned_files(&self) -> usize;
    pub fn total_matches(&self) -> usize;
    pub fn skipped_binary(&self) -> usize;
    pub fn skipped_large(&self) -> usize;
    pub fn skipped_canvas(&self) -> usize;
    pub fn read_failures(&self) -> usize;
    pub fn read_errors(&self) -> &[TextSearchReadError];
    pub fn truncated(&self) -> bool;
    pub fn limit_reached(&self) -> Option<TextSearchLimit>;
    pub fn cancelled(&self) -> bool;
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TextReplaceExpectedMatch {
    pub match_range: Range<usize>,
    pub expected_text: String,
}
impl TextReplaceExpectedMatch {
    pub fn new(match_range: Range<usize>, expected_text: impl Into<String>) -> Self;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextReplaceFile {
    pub path: WorkspacePath,
    pub expected_revision: FileRevision,
    pub expected_matches: Vec<TextReplaceExpectedMatch>,
    pub exceeded_cap: bool,
}
impl TextReplaceFile {
    pub fn new(
        path: WorkspacePath,
        expected_revision: FileRevision,
        expected_matches: Vec<TextReplaceExpectedMatch>,
    ) -> Self;
    pub fn with_exceeded_cap(self, exceeded_cap: bool) -> Self;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TextReplaceRequest {
    pub query: String,
    pub case_sensitive: bool,
    pub replacement: String,
    pub files: Vec<TextReplaceFile>,
}
impl TextReplaceRequest {
    pub fn new(
        query: impl Into<String>,
        replacement: impl Into<String>,
        files: Vec<TextReplaceFile>,
    ) -> Self;
    pub fn with_case_sensitive(self, case_sensitive: bool) -> Self;
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum ReplaceFileOutcome {
    Replaced {
        count: usize,
        revision: FileRevision,
    },
    SkippedMismatch,
    SkippedConflict {
        current_revision: Option<FileRevision>,
    },
    Failed(AppError),
    NotProcessed,
}

#[derive(Clone, Debug)]
pub struct TextReplaceFileReport { }
impl TextReplaceFileReport {
    pub fn path(&self) -> &WorkspacePath;
    pub fn outcome(&self) -> &ReplaceFileOutcome;
}

#[derive(Clone, Debug)]
pub struct TextReplaceReport { }
impl TextReplaceReport {
    pub fn files(&self) -> &[TextReplaceFileReport];
    pub fn replaced_files(&self) -> usize;
    pub fn replaced_matches(&self) -> usize;
    pub fn stopped(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PersonalizationDocument {
    Agents,
    Memory,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalizationRevision { }
impl PersonalizationRevision {
    pub fn missing() -> Self;
    pub fn file(&self) -> Option<&FileRevision>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonalizationSnapshot { }
impl PersonalizationSnapshot {
    pub fn target(&self) -> PersonalizationDocument;
    pub fn content(&self) -> &str;
    pub fn revision(&self) -> &PersonalizationRevision;
    pub fn exists(&self) -> bool;
}

#[cfg(feature = "test-support")]
pub mod test_support {
    pub use providers::{ProviderError, TextEvent, TextRequest};

    pub struct RecordingPlatformPorts { }
    impl RecordingPlatformPorts {
        pub fn new() -> Self;
        pub fn with_directory_selection(self, path: Option<PathBuf>) -> Self;
        pub fn with_file_selection(self, path: Option<PathBuf>) -> Self;
        pub fn with_save_target(self, target: Option<SaveTarget>) -> Self;
        pub fn with_confirmation(self, answer: bool) -> Self;
        pub fn with_clipboard_text(self, text: Option<String>) -> Self;
        pub fn ports(&self) -> PlatformPorts;
        pub fn revealed_paths(&self) -> Vec<PathBuf>;
        pub fn opened_urls(&self) -> Vec<String>;
        pub fn notifications(&self) -> Vec<Notification>;
        pub fn confirmations(&self) -> Vec<ConfirmationRequest>;
        pub fn clipboard_writes(&self) -> Vec<String>;
    }

    pub struct ScriptedTextStep { }
    impl ScriptedTextStep {
        pub fn events(events: Vec<TextEvent>) -> Self;
        pub fn error(error: ProviderError) -> Self;
    }

    pub struct ScriptedTextProvider { }
    impl ScriptedTextProvider {
        pub fn new() -> Self;
        pub fn push_step(&self, step: ScriptedTextStep);
        pub fn set_discovered_models(&self, models: Vec<DiscoveredModel>);
        pub fn recorded_requests(&self) -> Vec<TextRequest>;
    }

    pub struct ScriptedMediaProvider { }
    impl ScriptedMediaProvider {
        pub fn new(descriptor: ProviderDescriptor) -> Self;
        pub fn push_generation(&self, outcome: Result<Vec<GeneratedMedia>, ProviderError>);
        pub fn set_price(&self, price: Result<Option<ProviderPrice>, ProviderError>);
        pub fn set_balance(&self, balance: Result<ProviderBalance, ProviderError>);
        pub fn recorded_requests(&self) -> Vec<MediaRequest>;
    }

    pub struct TestAppHarness { }
    impl TestAppHarness {
        pub async fn start() -> Result<Self, AppError>;
        pub async fn start_with_ports(ports: RecordingPlatformPorts) -> Result<Self, AppError>;
        pub fn handle(&self) -> AppHandle;
        pub fn data_directory(&self) -> &Path;
        pub fn installation_directory(&self) -> &Path;
        pub fn ports(&self) -> &RecordingPlatformPorts;
        pub fn install_text_provider(&self, provider: Arc<ScriptedTextProvider>);
        pub fn install_media_provider(&self, provider: Arc<ScriptedMediaProvider>);
        pub async fn shutdown(self) -> Result<FlushOutcome, AppError>;
    }
}
```

`AppEvent` has the following variants in addition to those listed above:

```rust
#[non_exhaustive]
pub enum AppEvent {
    TaskChanged { task: TaskSnapshot },
    QuestionChanged { id: QuestionId },
    ApprovalChanged { id: ApprovalId },
    SettingsChanged { settings: Settings },
    ProjectsChanged,
    DocumentSaved { document: DocumentId, revision: FileRevision },
    DocumentSaveFailed { document: DocumentId, error: AppError },
    DocumentReloaded { previous: DocumentId, document: DocumentId },
    NodeRunChanged { canvas: CanvasId, node: NodeId, state: NodeRunState },
    PrevizStudioChanged { studio: PrevizStudioId, state: PrevizStudioState },
    PluginsChanged { generation: PluginGeneration },
    PluginSettingsChanged { plugin: plugins::PluginId, generation: PluginGeneration, revision: u64 },
    PluginNodeStatusChanged {
        project: ProjectEpoch,
        canvas: WorkspacePath,
        node: SymbolId,
        plugin: plugins::PluginId,
        generation: PluginGeneration,
        lease: PluginNodeLease,
        present: bool,
    },
}
```

- `pending_question` and `pending_approval` read the current pending table without waiting and without I/O; an answered, invalidated or nonexistent ID returns `None`.
- `delete_agent_session` shows no confirmation dialog; the caller confirms with the user first. A target not in the current project returns `app.not_found`, a running session returns `app.session_running`, and the project's only session returns `app.last_session`.
- `mention_candidates` pages the mentionable candidates by `MentionScope`; `CurrentCanvas`, `ProjectCanvases` and `CanvasFile` require an open project (otherwise `app.no_project`), while `Assets` does not. The page size is clamped to `1..=50` (default 20), at most 2000 nodes are scanned per page, and continuing with an old cursor after the canvas revision, asset directory or query text changes returns `app.stale_cursor`. `resolve_mention` resolves `CanvasOutput` or `AssetFile` into an `AgentMention`; passing a directory or canvas file reference returns `agent.mention_invalid`, a missing target returns `app.not_found`, a node without usable output returns `app.node_input_missing`, and text or assets over the limit return `app.file_too_large`.
- `discover_text_models` accesses the network only inside the task, and the result is not written to settings; cancelling the handle aborts the request. Failures use `providers.*` stable codes.
- `TextProviderChange::Upsert` with `api_key` as `None` keeps the stored key; `Some("")` clears it. The same applies to `MediaProviderChange::Configure`. Return values contain no key.
- `media_balance` validates that the provider is non-empty (blank returns `providers.invalid_config`), then returns `TaskHandle<ProviderBalanceSnapshot>` with a 20-second limit per query; when `fresh` is false and the cache hits for the same connection revision, it completes immediately (`from_cache() == true`); when the provider does not support it, it returns `providers.unsupported`; cancelling the handle aborts the request and returns `app.cancelled`.
- `open_document` returns the same `DocumentId` for the same filesystem-equivalent path; `save_document` with `resolution` as `None` performs an ordinary save, and a conflict returns `app.conflict`; after a successful `Reload`, the old ID expires and `DocumentReloaded` is published. `document_view` returns `app.not_found` for an expired ID. Both `CanvasId` and `DocumentId` provide `as_u64` and `Display` (a decimal unsigned integer) so that `ui` can build stable `ElementId`s.
- `project_overview` does not require the project to be open; `cover` is an absolute path inside the project directory and is only for the view to read thumbnails.
- `rename_project` updates only the display name in the project registration; a blank name returns `workspace.invalid_name`, and an unregistered directory returns `workspace.not_found`; on success it publishes `ProjectsChanged` (and for the currently open project it also updates the session summary and publishes `ProjectChanged`).
- `export_registered_project` exports a ZIP of any registered project, with the same target validation as `export_project`; an unregistered directory returns `app.not_found`. If the target is the currently open project, wait for in-flight saves of open canvases before packaging; otherwise open its root read-only without acquiring an edit lease. Cancelling the handle aborts packaging and returns `app.cancelled`.
- `project_export_file_name` is a pure function that accesses no filesystem or state and returns a sanitized suggested file name with the `.zip` suffix.
- `AssetPath::parse` rejects absolute paths, `..` and platform reserved names, with the error code `workspace.invalid_path`. Asset library interfaces do not require an open project; `add_asset_to_canvas`, `import_files_to_canvas` and `save_selection_to_assets` require the canvas to belong to the current project, otherwise they return `app.no_project` or `app.not_found`. `SaveToAssets::with_output_id` selects a single output to save on a multi-output node; when not specified, all usable outputs of the selected nodes are exported.
- `add_asset_to_canvas` and `import_files_to_canvas` return `CanvasImportReport::change` when at least one item succeeds, and the first error when everything fails; the strings in `failed` are file names, not full paths.
- `run_canvas` validates the canvas and scope and returns the handle immediately; a cycle, an unrunnable single node and a running single node report an error before the handle is returned. `CanvasRunOutput` is given after all nodes finish, and cancelling the handle still returns the terminal states of finished nodes. `node_run_states` is an O(1) read, and a closed canvas returns `app.not_found`.
- `quote_generation` builds a metadata-only `PriceRequest` from the `GenerationRequest` and calls `MediaClient::price` with an 8-second timeout; successes are cached for 30 seconds and failures for 5 seconds (at most 500 items, and cancellation does not enter the cache), and `fresh` bypasses the cache. A provider that offers no quote returns `Ok(None)`, and cancelling the handle returns `app.cancelled`.
- `ApprovalRequest::GenerationCost` is registered in the pending table like other approvals; `price` is the display price text given by the provider and `total` is the parsed total. Only `Approve`, `Deny` and `Abort` are accepted, and the latter two make the node `Cancelled`.
- `search_project_text` and `replace_project_text` validate an open project (`app.no_project`) and non-empty query text (`app.invalid_search_query`) before returning the handle. Both support `TaskHandle::cancel()`, and after cancellation return the collected partial report (`cancelled() == true` or `stopped() == true`) with the task state recorded as `TaskState::Cancelled`; replace does not roll back written files, concurrent modifications are reported as `SkippedConflict` or `SkippedMismatch` respectively, and canvas JSON, over-limit files and invalid ranges are reported as `Failed(app.replace_mismatch)` in the corresponding file result.
- `personalization_document`, `save_personalization_document` and `delete_local_memory` do not require an open project and all execute through `workspace` on the data directory root. More than 20 000 characters returns `app.document_too_large`, illegal UTF-8 returns `app.invalid_utf8`, a save revision mismatch returns `app.conflict`, and a symbolic link or non-regular file returns a `workspace.*` error; `delete_local_memory` returns `Ok(())` idempotently for a missing file.
- The `test_support` module is compiled only when the `test-support` feature is enabled and exposes no test doubles or temporary directory dependencies to production builds.

`AppHandle` is at the crate root; the corresponding data types come from `app::media_view`, `app::scene_view` and `app::previz_studio` respectively. Only the following values without path authority are re-exported directly: from `media`, `PlayerOptions`, `PlayerState`, `PlayerSnapshot`, `PlayerEvents`, `VideoFrame`, `MediaInfo`, `FramePosition`, `FrameAnalysisOptions`, `FrameAnalysisReport` and `SubtitleAnchor`; from `scene`, `PreviewSize`, `PreviewFrame`, `PanoramaMode`, `PanoramaView`, `PanoramaCount`, `PanoramaLayout`, `LightingSettings`, `MultiAngleSettings` and `OrbitCamera`. Previz's `ExportRequest` is re-exported as `PrevizExportRequest`.

```rust
#[non_exhaustive]
pub enum MediaInput {
    ProjectFile(WorkspacePath),
    Asset(AssetPath),
    NodeOutput { canvas: CanvasId, node: NodeId, output_id: String },
}

pub struct MediaPlayback { }
impl MediaPlayback {
    pub fn snapshot(&self) -> PlayerSnapshot;
    pub fn subscribe(&self) -> PlayerEvents;
    pub fn play(&self);
    pub fn pause(&self);
    pub fn seek(&self, position: Duration) -> Option<u64>;
    pub fn set_volume(&self, volume: f32);
    pub fn set_muted(&self, muted: bool);
    pub fn set_rate(&self, rate: f32);
    pub fn set_looping(&self, looping: bool);
    pub fn close(&self);
}

#[non_exhaustive]
pub enum MediaOperation {
    CaptureFrame { position: FramePosition },
    ExtractAudio,
    SplitAudioVideo,
    Trim { start: Duration, end: Duration },
    ChangeSpeed { rate: f32 },
    AdjustColor { brightness: f32, contrast: f32, saturation: f32, temperature: f32, sharpness: f32 },
    AlignSubtitles { subtitle: MediaInput, first: SubtitleAnchor, second: Option<SubtitleAnchor> },
    AnalyzeFrames { options: FrameAnalysisOptions, assistant: Option<FrameAnalysisAssistant> },
    Transcribe { language: Option<String> },
    Retake { request: MediaRequest },
}

pub struct FrameAnalysisAssistant { }
impl FrameAnalysisAssistant {
    pub fn new(model: String, focus: String) -> Self;
}

pub struct MediaAnalysis { }
impl MediaAnalysis {
    pub fn report(&self) -> &FrameAnalysisReport;
    pub fn assistant_error(&self) -> Option<&AppError>;
}

pub struct MediaOperationRequest { }
impl MediaOperationRequest {
    pub fn new(input: MediaInput, operation: MediaOperation) -> Self;
    pub fn with_canvas_target(self, canvas: CanvasId, node: NodeId) -> Self;
}

pub struct MediaOperationOutput { }
impl MediaOperationOutput {
    pub fn nodes(&self) -> &[NodeId];
    pub fn analysis(&self) -> Option<&MediaAnalysis>;
}

#[non_exhaustive]
pub enum ScenePreview {
    Panorama { mode: PanoramaMode, view: PanoramaView },
    Lighting { settings: LightingSettings, camera: OrbitCamera },
    MultiAngle { settings: MultiAngleSettings, camera: OrbitCamera },
}

pub struct ScenePreviewRequest { }
impl ScenePreviewRequest {
    pub fn new(canvas: CanvasId, node: NodeId, size: PreviewSize, view: ScenePreview) -> Self;
}

pub struct SceneCaptureRequest { }
impl SceneCaptureRequest {
    pub fn new(canvas: CanvasId, node: NodeId, mode: PanoramaMode, view: PanoramaView, count: PanoramaCount, layout: PanoramaLayout) -> Self;
}

pub struct SceneCaptureOutput { }
impl SceneCaptureOutput {
    pub fn nodes(&self) -> &[NodeId];
}

pub struct RegisteredScene { }
impl RegisteredScene {
    pub fn name(&self) -> &str;
    pub fn directory(&self) -> &Path;
    pub fn last_opened_at(&self) -> u64;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PrevizStudioId { }

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum PrevizStudioState {
    Ready,
    Closing,
    Closed,
    Failed(AppError),
}

#[non_exhaustive]
pub enum PrevizSource {
    Registered(RegisteredScene),
    CanvasNode { canvas: CanvasId, node: NodeId },
}

pub struct PrevizPrompt { }
impl PrevizPrompt {
    pub fn new(description: String, aspect_ratio: String) -> Self;
    pub fn with_duration(self, seconds: u16) -> Self;
    pub fn with_model(self, model: String, reasoning_effort: Option<String>) -> Self;
    pub fn with_reference_images(self, images: Vec<PrevizReferenceImage>) -> Self;
}

pub struct PrevizReferenceImage { }
impl PrevizReferenceImage {
    pub fn new(bytes: Vec<u8>, mime_type: String) -> Self;
}

#[non_exhaustive]
pub enum PrevizExportTarget {
    Save(SaveTarget),
    SourceCanvas,
}

pub struct PrevizExportOutput { }
impl PrevizExportOutput {
    pub fn nodes(&self) -> &[NodeId];
}

impl AppHandle {
    pub async fn open_media_player(&self, input: MediaInput, options: PlayerOptions, cancel: CancellationToken) -> Result<MediaPlayback, AppError>;
    pub async fn media_probe(&self, input: MediaInput, cancel: CancellationToken) -> Result<MediaInfo, AppError>;
    pub async fn media_waveform(&self, input: MediaInput, bars: u16, cancel: CancellationToken) -> Result<Vec<f32>, AppError>;
    pub fn start_media_operation(&self, request: MediaOperationRequest) -> Result<TaskHandle<MediaOperationOutput>, AppError>;

    pub async fn render_scene_preview(&self, request: ScenePreviewRequest, cancel: CancellationToken) -> Result<PreviewFrame, AppError>;
    pub fn start_scene_capture(&self, request: SceneCaptureRequest) -> Result<TaskHandle<SceneCaptureOutput>, AppError>;

    pub async fn previz_scenes(&self) -> Result<Vec<RegisteredScene>, AppError>;
    pub async fn previz_cover(&self, source: PrevizSource, cancel: CancellationToken) -> Result<Option<Vec<u8>>, AppError>;
    pub async fn create_previz_scene(&self, directory: PathBuf, prompt: Option<PrevizPrompt>) -> Result<PrevizStudioId, AppError>;
    pub async fn rename_previz_scene(&self, scene: RegisteredScene, name: String) -> Result<RegisteredScene, AppError>;
    pub async fn forget_previz_scene(&self, scene: RegisteredScene) -> Result<(), AppError>;
    pub async fn open_previz_studio(&self, source: PrevizSource) -> Result<PrevizStudioId, AppError>;
    pub async fn close_previz_studio(&self, studio: PrevizStudioId) -> Result<(), AppError>;
    pub fn previz_studio_state(&self, studio: &PrevizStudioId) -> Option<PrevizStudioState>;
    pub fn start_previz_export(&self, studio: PrevizStudioId, request: PrevizExportRequest, target: PrevizExportTarget) -> Result<TaskHandle<PrevizExportOutput>, AppError>;
}
```

`MediaAnalysis`, `RegisteredScene` and `PrevizStudioId` can only be obtained from a valid result. Even with a handle, subsequent operations still verify the current root, session identity, asset revision and granted permissions. A media operation that creates output nodes must specify `with_canvas_target`, and a retake must also verify that the request matches that node. Cancellation still uses the existing task or session token; real-time previews do not register long tasks. Previz export `Save` uses a one-time file grant, and `SourceCanvas` can only be bound to a session that came from a canvas node.

After a successful open, register `Ready` first, then emit `PrevizStudioChanged`. The user closing the companion window directly also goes `Closing` → `Closed`; a cancel or save failure keeps the session and restores `Ready`. An abnormal exit commits `Failed` and then emits the event; each session publishes a terminal state only once, and the most recent 32 terminal states are kept in-process. When a subscription lags, `previz_studio_state` synchronously reads the given session's latest state, and an unknown or evicted session returns `None` without I/O.

### Required ports

`PlatformPorts` contains `Dialogs` (`select_directory`, `select_file`, `select_save_file(file_name) -> Option<SaveTarget>`, operation confirmation), `FileManager::reveal(path)`, `UrlOpener::open(url)`, `Notifications` and `ClipboardAccess`, implemented by `ui`. `SaveTarget` is a one-time save grant, valid for exactly one write. The other ports are adapted by `app` itself, see the table above.

### Events and errors

| Stable code | Meaning |
|---|---|
| `app.no_project`, `app.not_found` | The operation needs an open project, or the object no longer exists |
| `app.stale_edit`, `app.canvas_already_open` | New edits occurred after a confirmed reload, media or scene work results no longer belong to the original source and canvas, or reloading would open the same directory entry twice |
| `app.conflict` | Revision conflict (canvas save, document save, settings write, personalization document save); `external_change` of canvases and documents provides the verified disk revision or missing state |
| `app.lock_directory_unavailable`, `app.project_in_installation`, `app.project_contains_application_directory` | The fixed lock directory of the current user cannot be determined; the candidate project is inside the application installation directory; the candidate project is an ancestor of, or the same directory as, the installation, data or lock directory |
| `app.runtime_unavailable` | No Tokio runtime was provided and none could be obtained |
| `app.project_not_empty`, `app.project_is_open` | Creation with an initial message requires an empty folder; the current project cannot be deleted |
| `app.project_not_registered`, `app.project_not_openflow` | The folder is not in the project registry, or it no longer contains the `openflow.toml` manifest, so deletion refuses to touch it |
| `app.project_trash_failed` | The folder could not be moved to the system Trash or Recycle Bin; the registration is kept |
| `app.project_is_home_directory` | The folder is the user's home directory or an ancestor of it, so deletion refuses to move it to the system Trash or Recycle Bin |
| `app.operation_in_progress` | A non-cancellable canvas operation had not finished within the deadline when leaving the project |
| `app.logging_unavailable`, `app.worker_failed` | Logging initialization failed (the application degrades and continues, recorded in the capability snapshot), or an asynchronous task owned by the application could not complete |
| `app.workspace_watcher_unavailable` | Project file change watching is unavailable; manual reload and save conflict checks remain |
| `app.invalid_project_archive` | The project package has no openable canvas |
| `media.*`, `scene.*`, `previz.*`, `local_models.*` | Propagate the stable codes of the corresponding modules through `app`; see [media](media.md#events-and-errors), [offscreen scene](scene.md#events-and-errors), [previz](previz.md#events-and-errors) and [local models](local-models.md#events-and-errors) |
| `workspace.project_in_use` | Another Openflow process is editing the same project |
| `app.last_canvas` | The deletion would remove the project's last openable canvas |
| `app.clipboard_expired`, `app.clipboard_project_mismatch` | The token has expired, or the snapshot still references files of another project |
| `app.task_not_found`, `app.task_not_resumable`, `app.request_expired` | The task does not exist, evidence required for safe recovery is missing, or the question or approval has ended and is being answered again |
| `app.capability_unavailable`, `app.shutdown_in_progress` | The capability is unavailable, or the application has stopped accepting new commands |
| `workspace.settings_corrupt`, `workspace.permission_denied`, `workspace.io` | Reported respectively for corrupted settings content, missing permission and other IO errors |
| `providers.result_unknown` | The request may already have been submitted and the remote result needs to be checked |
| `app.cancelled` | An application task (project clone, export, asset import, canvas run, model discovery, balance and quote queries, project full-text search and replace) was cancelled before completion, or the user closed a selection dialog the task needed |
| `app.port_unavailable`, `app.unavailable` | The launcher did not provide a required platform port (dialog, file manager, link opening); the application has not finished assembly or has closed, so the interface is temporarily unavailable |
| `app.settings_unavailable` | Settings failed to load and the application runs with temporary defaults, so writing settings is refused |
| `app.io` | A filesystem check of the application itself (directory status, project overview scan) failed |
| `app.invalid_path`, `app.invalid_file_name`, `app.invalid_url` | The export target path is invalid; the save file name does not follow the rules of [Legacy route entries](#legacy-route-entries); the project package address is not credential-free HTTPS |
| `app.invalid_chat_image` | The chat image is not a supported bitmap format or exceeds the size limit |
| `app.approval_not_found`, `app.invalid_approval_decision` | The approval ID does not exist or has ended; the reply is not one of the options allowed for that approval |
| `app.connector_operation_unavailable`, `app.connectors_invalid_settings` | The connector operation is unavailable under the current assembly; the connector settings content cannot be parsed |
| `app.credential_store_unavailable`, `app.invalid_credential_reference` | The local credentials file is unavailable, unreadable or corrupt, or the credential reference is invalid |
| `app.update_source_unavailable`, `app.update_source_invalid`, `app.update_not_available`, `app.update_failed` | The update source is not configured or is invalid, there is no update to install, or check/download/install failed |
| `app.credential_store_unavailable`, `app.invalid_credential_reference` | The local credentials file is unavailable, unreadable or corrupt, or the key reference format is invalid; settings never store plaintext |
| `app.update_source_unavailable`, `app.update_source_invalid`, `app.update_not_available`, `app.update_failed` | The build provides no update source, the update source or public key is invalid, there is no checked update to install, or check, download, signature verification or installation failed |
| `app.legacy_provider_invalid`, `app.legacy_provider_confirmation_required` | The legacy `.ts` media provider file name or directory is invalid; the confirmation for deleting the legacy provider file does not match the file name |
| `app.project_changed`, `app.edit_target_not_found`, `app.file_too_large`, `app.invalid_utf8` | The project switched during the operation; the original text to replace is not in the file; the file or referenced text read exceeds the limit; the file or personalization document is not legal UTF-8 text |
| `app.unsupported_text_encoding` | The document is not decodable text and the original file is unchanged |
| `app.session_running`, `app.last_session` | A running Agent session cannot be deleted; the deletion would remove the project's only Agent session |
| `app.stale_cursor` | The paging cursor of `@` mention candidates has expired (the canvas revision, asset directory or query text changed) and the query must be repeated |
| `app.prompt_help_target_missing`, `app.prompt_help_target_locked`, `app.prompt_help_stale`, `app.prompt_help_proposal_invalid`, `app.prompt_help_proposal_decided`, `app.prompt_help_tool_context_missing`, `app.prompt_help_session_running` | Prompt-help proposal operations: the target node is missing or does not match the session, the node is locked, the live prompt differs from the proposal base prompt, validation failed, the proposal was already decided, the `propose_prompt` call has no bound prompt-help run context, or the session has an active run. Existing `agent.run_active` and `project_model.revision_conflict` codes are reused where they already apply. |
| `app.invalid_search_query`, `app.replace_mismatch` | The query text of project full-text search or replace is empty; the full-text replace target is unsupported or the match range is invalid (canvas JSON, over-limit file, empty match set, or overlapping/out-of-range range) |
| `app.document_too_large` | The personalization document exceeds the 20 000 character limit |
| `app.asset_move_into_self`, `app.asset_unsupported_type`, `app.node_type_unavailable` | An asset folder cannot be moved into its own subtree; the file type cannot be put onto a canvas; the canvas lacks the node type that carries the file |
| `app.canvas_cycle`, `app.node_not_runnable`, `app.node_running`, `app.node_input_missing` | The connections in the run scope form a cycle; the node type is not runnable or lacks a prompt and model; the node is already running; an upstream or referenced node has no usable output |
| `workspace.*`, `canvas.*`, `providers.*`, `agent.*`, `plugins.*` etc. | Module errors pass through their stable codes and cause chains |

`TaskHandle` provides the task ID, cancellation and `result().await`. The caller can read the latest task state at any time through `AppHandle::task`. Cancelling an already finished known task is idempotent. Invalid replies to approvals and questions keep the request pending and return a typed error. Whether an approval timeout or a cancellation is retryable is decided by the corresponding operation.

### Data formats

Canvases, settings, sessions and automation use the formats of their modules. `app` also persists media checkpoints and artifact references, whose format is versioned separately and written through `workspace`. A persisted terminal state that carries an `AppError` also records the terminal time (UTC Unix microseconds), because `AppError` carries no time and logs are kept for only 7 days. Project canvases switch to version 2; the global settings format follows its own contract. Canvas session IDs, application events and subscription cursors are valid only within the current process. Task summaries and pending approvals are enabled with the corresponding business and are also managed per process. Startup rebuilds recoverable state from checkpoints, automation records and session JSONL.

All client settings in `settings.json` that are compatible with `master` are stored under the top-level `"settings"` object, consistent with `crates/workspace/tests/fixtures/legacy-settings.json` and `master:apps/web/src/stores/settings.ts`; writes are uniformly submitted through `SettingsStore::set_if` (or `SettingsPatch::with_path`) by nested path, preserving all sibling keys and unknown root/nested fields:

| Nested path | Purpose |
|---|---|
| `["settings", "ui", ...]` | Interface preferences such as theme, language, zoom, corner radius, startup animation and document autosave |
| `["settings", "general", ...]` | General and canvas settings, shortcuts, node menus, default expansion state of the asset tree |
| `["settings", "customProviders"]` | Array of text model providers (`model_stream` / `model_resolver` read it with priority, and also accept a top-level fallback and the legacy `providers` / `ai.providers` / `stores["openflow.providers"]`) |
| `["settings", "mediaProviderConfigs", <provider>]` | Media provider configuration object (`media_provider_plugin` reads it with priority, and also accepts a top-level fallback and legacy configuration keys) |
| `["settings", "mediaCostReminders", <provider>]` | Media provider cost reminders (`remindersEnabled`, `reminderAmount`) |
| `["settings", "personalization", "memoryEnabled"]` | Local memory injection switch (default `true`) |
| `["settings", "agentNodeTools"]` | Agent node tool permission switches and additional tool lists |
| `["settings", "documentExtensions"]` | Document open extension preferences |
| `["settings", "agentSystemPrompt"]` | Agent system prompt settings |

Semantic task records live in `.openflow/tasks/<task-id>.json`; candidate takes and checkpoints are bound to the provider identity ([providers](providers.md#recovery)) and the project task ledger ([project-model](project-model.md#scheduling-snapshots-and-the-agent)). The global `mediaTasks/v2/` and the legacy task version fallback do not enter project loading. Edit history, version recovery, staging and garbage collection follow the boundaries of [project-model](project-model.md).

### Concurrency and threading

`AppHandle` is cloneable and `Send + Sync`, its methods do not block the GPUI thread and do not require the caller to be inside a Tokio runtime; the rules are in [Runtime and canvas slots](#runtime-and-canvas-slots). Canvas commands are handled per `CanvasSlot`, disk writes are serialized per file, and file operations that protect the last canvas are serialized per project. A bounded event channel serves view increments, and snapshot reads and subscription registration share the order with state commits. The global state lock is released before I/O, user confirmation or module calls, and the save queue and file operation permits span their own asynchronous flows.

### Stability

`AppHandle` methods only grow and never change. Public events and disposition enums are `#[non_exhaustive]`.

## Requirements on other modules

- Each business module defines its ports in its own `contracts.rs` and writes fake implementations; the adapter unit tests of `app` use these fakes.
- `ui` accesses business only through `AppHandle`/`AppEvent`; it must not construct business module objects directly.
- Logging: every stage of startup and shutdown, adapter errors (recorded once where handled), task lifecycle (`info`), save conflicts (`warn`). Cross-module spans carry the applicable `task_id` and `session_id` that pass the allowlist. The application process's `run_id` is attached by `logging`. [Identifier and error logging rules](types.md#requirements-for-other-modules)
- i18n: `app` produces no text; `ui` maps `AppError` codes and the states in `AppEvent` to keys.

## Acceptance and testing

Covers semantic projects and settings, project transactions and undo, save ordering and conflicts, project locks and watching, retrying after a failed close, subscription recovery and dependency boundaries. Filesystem acceptance uses macOS's default case-insensitive APFS.

The acceptance items are below; run `cargo test -p app`. Use module fakes, temporary directories, semantic project fixtures, and sanitized legacy project copies for refusal and migration replay. Verify race conditions with a virtual clock and controlled completion ordering.

| Scenario | Acceptance |
|---|---|
| Open, edit, undo, save, reopen | Create and reopen a semantic project, edit a version 2 canvas through project transactions and undo, and verify the manifest, references and local state. Refuse legacy projects and canvases with zero writes. Replay AI migration into a separate new project and verify validation, media and checkpointing. Round-trip supported global settings separately. |
| Write ordering and conflicts | Verify the about 300 ms merge, the flush on focus loss, the project stack and that an old write acknowledgement does not lose the new buffer; inject renames, external overlap, write failure and close conflicts. |
| Project locks and watching | Aliases of the same root cannot bypass the cross-process edit lock. Another project can be opened, and a retry is possible after the original process exits. Cover the application's own saves, external replacement and deletion, rescan, watcher interruption and late events from an old project. |
| Project package | Nothing appears at the target when there is no valid version 2 canvas. Cover cancellation, corrupt candidates, competing targets with the same name, complete publication of a valid project package, refusal of a legacy package with zero writes, and registration after publication. |
| File operations | Deleting two canvases concurrently can only succeed once. Cover recursive deletion, ignoring asset and session directories, corrupt or unreadable candidates, expired approvals, and pending snapshots still present after deletion. Moving assets used by active nodes or undo history is rejected. |
| Clipboard | The latest token, expired tokens, tokens from an old runtime. Keep relative references within the same project, and across projects only allow snapshots without workspace file references. Verify node plugin unavailability, copying body snapshots, and that rejecting a paste leaves the canvas unchanged. |
| Settings recovery | Missing files allow startup; corruption, permission failures and other IO failures are each visible. On failure the original is intact, with no automatic overwrite and no temporary defaults written to disk. |
| Tasks and approvals | With fakes that return IDs from modules, verify registration before the first poll. Cancelling a queued task publishes `Cancelled` only once; cancellation racing with an already determined success or failure keeps the original result. Publishers can keep writing, and a slow bounded subscription returns `ResyncRequired`. Re-obtaining the current cursor shows the latest progress, pending approvals and finished tasks at the same time. Also cover subscription boundaries, duplicate answers, project switching and closing a view. |
| Agent and semantic projects | Use a fake provider to verify file edit diagnostics, session byte preservation, cross-platform semantic tools, external change merging and cancellation. Legacy projects are refused before any write and legacy sessions stay outside project session loading. macOS commands and patches still verify the existing approvals and sandbox. A fork creates a listed new session without changing the source file, keeps the whole assistant reply and its tool pairs for `ForkPoint::Through`, returns the user message as a draft for `ForkPoint::Before`, and rejects a running source with `agent.run_active` and an unknown entry with `agent.fork_point_invalid`. |
| Prompt help | Context packs include the required sections, obey the 65,536-byte budget and exact drop order, and cap and order images (20 per turn, snapshot through `AttachmentStore`, low-to-high priority for agent offload, omitted notes). Prompt-help runs get `ToolScope::PromptHelp` with only the read-only host tools (`read`, `ls`, `find`, `grep`, `semantic_query`, `semantic_canvas_query`, `read_skill`, `read_template`, `propose_prompt`), no connector tools and no mutating tool offered; the node file bytes and revision are unchanged before Accept. `prompt_proposals_from_snapshot` covers `Pending`, `Valid`, `Invalid`, `Accepted`, `Discarded` and `Superseded`, latest-call selection, `basePrompt`, old-session empty decisions and parse/validation diagnostics including the neutral-schema model-unavailable warning. Session lifecycle covers `prompt-help-<node>.jsonl` open-or-create without writing before the first user message, display rename keeping the file, ID rename moving it, permanent delete detaching it to a regular session and a fresh session for a reused ID, Assistant history listing and opening the same file. Accept writes the node prompt in one project transaction, `undo_project`/`redo_project` round-trip it, workspace revision changes once, stale/locked/missing/running/invalid/conflict rejections write nothing, the Accepted decision record is appended, retry is idempotent, and discard records Discarded without writing the node. |
| Media and scene recovery | A fake provider simulates a timeout after submission, 5xx and checkpoint write failure, keeping the result-unknown state and not resubmitting automatically except for idempotent retries the provider explicitly supports. A restart prefers remote IDs and verified artifacts. Scenes and media write files before changing references, and recovery continues after injected partial failures. |
| Startup and exit | Module failures can degrade. The scheduling instance is exclusive, dispatch happens after the claim is on disk, and a forced exit and restart does not replay automation with unknown results. Logs are flushed with a bound last and report degradation or timeout. |
| Runtime bridge and canvas slots | All asynchronous `AppHandle` methods do not panic when called from an executor without a Tokio context (`futures::executor::block_on`); while a long command on one canvas is executing, `subscribe`, `canvas_view` and commands on other canvases are not blocked; the snapshot returned by `canvas_view` is `Arc::ptr_eq` with the snapshot published by the slot. Command durations and view read times for 2k and 5k node canvases are recorded in the change description. |
| Lock and startup directories | Three-platform environment snapshot cases for `lock_directory` and `startup_directory`, including missing, empty and relative paths; when logging initialization fails the application still starts, the capability snapshot includes `app.logging_unavailable`, and the startup failure file exists; a lock directory resolution failure only makes `open_project` fail. |
| Project root and watch scope | Ancestors of the installation, data and lock directories are rejected; changes under `.agent` and `assets` do not trigger reads of open canvases; paths that differ only in case are equivalent on a case-insensitive filesystem. |
| Project library | Creating an empty canvas uses exclusive creation, a non-empty folder with a message is rejected, relocation replaces the list item; deletion with the Trash option unchecked removes only the registration and keeps the files, with it checked moves the folder to the system Trash only after the registration, symlink, open-project, home-directory, lease and manifest checks and removes the registration only after the move succeeds; a failed move keeps the registration and a missing folder only loses its registration; leaving the project waits for and cancels in-flight operations, and discarding then closes. |
| Legacy route entries | Success, out-of-root paths, cancellation and failure for each entry; export, clone and chat images use a local fake service and temporary directories. |
| Connector assembly | Persistent grants are saved by digest and invalidated after a configuration change; the mapping table of the legacy connector settings import is asserted row by row, `sse` is skipped and legacy keys are kept; the remaining scenarios are in the [assembly work order](../../migration/tasks/connectors.md#t7-application-assembly-and-headless-acceptance). |
| Document sessions | Text in the four encodings written by `master` opens as-is, and after saving the bytes are unchanged except at the edit (the BOM is preserved); the 20 MiB limit and files containing `\0` or with an illegal encoding are rejected with the original file unchanged. External modification, moving away, the three dispositions of save conflicts, reload issuing a new ID, path aliases sharing a session, renaming and deleting an open document, and project close unregistering sessions. |
| Global asset library | With a copy of a `master` asset library directory, verify listing, the three sorts (name, most recently modified, size), type filtering, recursive search paging and cursor expiry, import name suffixing and single-item failures, creation and renaming, rejection of moving into its own subtree, and confirmation required for recursive deletion. Put onto a canvas: the node types, data fields, on-disk paths and 32 px offset of the four file categories match `master`; a single item failing deletes only the files copied for that item, and the whole batch is one undo. Save to the asset library: single items, precise saving of a multi-output node by `output_id`, batch naming, and no overwriting. |
| Canvas run orchestration | With fake text and fake media providers, cover the topological order of the three scopes, rejection of cycles before submission, same-layer concurrency of at most 4, failures and unknown results blocking only downstream, downstream not submitting when a source node has no output, the same node not being submitted twice by two runs, cancelling a run cancelling in-flight nodes, and closing the canvas cancelling runs. Quoting and cost confirmation: `quote_generation` 30 s success cache / 5 s failure cache / 500-item limit / `fresh` bypass / 8 s timeout / cancellation not entering the cache; below the reminder value no question, a failed quote means no question, approval, deny and abort of `ApprovalRequest::GenerationCost`, and asking the same provider in order while adopting the new reminder value. The text node body is streamed and finally saved, media node artifacts are attached before success, and `open_canvas` resumes the unfinished `data.mediaTask`. `node_run_states` restores all states after a subscription lags. |
| UI support interfaces | Synchronous reads of pending interactions correspond to the event IDs; when 4 concurrently active tasks (and a 1000-node run executed in batches of 4) each emit dozens of progress updates per second, per-task 50 ms coalescing (≤ 80 per second) keeps a single subscriber on a 256-capacity channel from triggering `ResyncRequired`, and terminal states, questions and approvals are never coalesced. `SettingsPatch` atomically submits a mix of root keys and nested paths, preserving all sibling keys and unknown fields. Invalid paths and revision conflicts write nothing, and an empty patch only verifies the revision. Session listing, renaming, deletion confirmation, rejection while running (`app.session_running`) and rejection of the only session (`app.last_session`); skill and automation forwarding; `mention_candidates` paging across the semantic reference sources and assets, the 2000-node scan limit, and `app.stale_cursor` on cursor expiry, with `resolve_mention` resolving symbol output and assets and intercepting missing / output-less / over-limit cases. Provider settings reads and writes land in `["settings", ...]` while preserving unknown keys and unknown fields, keys never appear in return values, a stale revision returns `app.conflict`, a URL query / illegal Provider ID / cross-provider case duplicate / duplicate model ID returns `providers.invalid_config`, model list fetching and key errors, deletion of a legacy `.ts` file requires file name confirmation, `media_balance` caches by connection revision and `fresh` forces a refresh, an unsupported provider returns `providers.unsupported`, and `model_stream`/`media_provider_plugin` immediately read newly written configuration. Project overview cover, canvas count and scan limits, with registration changes publishing `ProjectsChanged`; `rename_project` changes only the display name and rejects blank names; `export_registered_project` exports an unopened project without a lease and waits for in-flight saves first on the currently open project; `project_export_file_name` covers illegal characters, control characters, 120-character truncation, trailing dots and spaces, and Windows reserved names. Creating a canvas uses exclusive creation, and an arrangement result is committed once. |
| Project full-text search and replace | Literal matching and the case toggle; skipping `.agent/`, known binary extensions, content containing `\0`, unsupported encodings, files over 2 MiB and canvas JSON; verify the four hard limits of 1000 directories / 1000 files / 20 MiB of text / 500 matches and the per-file `exceeded_cap`; verify that cancellation returns partial results with `cancelled` set and that read failures keep the first 5 errors. Replace executes in file order, verifying revision conflicts (`SkippedConflict`), text drift (`SkippedMismatch`), rejection of canvas JSON / over-limit files / invalid ranges (`Failed(app.replace_mismatch)`), no rollback of completed files after stopping with unprocessed files as `NotProcessed`, and serial writing to open document sessions with the `ExternalChange` notification. |
| Personalization documents and local memory | Reading and writing `<data directory>/AGENTS.md` and `<data directory>/memories/memory.md`: missing treated as empty, stripping a UTF-8 BOM, rejecting more than 20 000 characters (`app.document_too_large`), illegal UTF-8 (`app.invalid_utf8`), symbolic links and non-regular files, and a revision conflict returning `app.conflict` without overwriting the disk; `delete_local_memory` deletes the memory file and keeps `AGENTS.md`, idempotently succeeding when missing. `["settings", "personalization", "memoryEnabled"]` defaults to `true`, and when set to `false` `SkillCatalog` omits `memory` and deletes no file. `ToolProvider` reads `["settings", "agentNodeTools"]` to control built-in and additional node tools and strip the `node:` prefix. |
| UI test support | Run `cargo test -p app --features test-support` with the `test-support` feature: verify that `TestAppHarness` starts and shuts down with a temporary data directory, that `RecordingPlatformPorts` records calls and returns preset responses, and that `ScriptedTextProvider` and `ScriptedMediaProvider` drive offline conversations, model discovery, quoting, balance and generation flows; the default-feature build does not compile `test_support` or `tempfile`. |
| Agent tools and built-in skills | The built-in `image-prompting` skill is registered in `builtin_skills()` with category `Creative` and its content, and `propose_prompt` validation and `ToolProvider` scope selection match the prompt-help contract. |
| Dependency boundaries | Verify `app`'s direct dependencies with `cargo metadata --locked --no-deps`. Verify the absence of `gpui`, `ui` and `library/*`. |

Dialogs, notifications and the `openflow://` protocol registration are accepted in [ui](ui.md) and the platform layer.

Headless overall acceptance of providers and the Agent must use the real `providers`, `agent`, `canvas` and `workspace`, with local fake providers controlling protocol responses and submission counts. Optional external capabilities are injected as test doubles through their ports. The executed items are in the [assembly work order](../../migration/tasks/app.md#8-provider-and-agent-assembly) and the [UI support interfaces work order](../../migration/tasks/app.md#9-ui-support-interfaces).

Media and scene assembly additionally runs the real adapters and scripted host acceptance of [app work order §10](../../migration/tasks/app.md#10-media-and-scene-assembly). It must cover unauthorized bad paths, stale source file revisions, late results after closing or switching projects, task cancellation, batch atomic boundaries, previz process or save failures, and that degraded capabilities do not block each other.

## Open questions

- Location and format of the **recovery copy of unsaved content**: it is user data, and writing it must go through `workspace`; the recommendation is the project's `.openflow/recovery/` (directory convention pending owner confirmation). Recovery copies are not yet part of this specification's data formats or any save semantics.
- **Protocol link `openflow://`**: platform registration, startup argument forwarding and the entry queue before the home page is ready are handled by `ui`. The business validation and confirmation of plugin installation links are provided by `app` with plugin assembly.
- **How Previz is assembled with the main application** is described in the [Previz window plan](previz.md#process-and-window).
