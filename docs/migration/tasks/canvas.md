# canvas task breakdown

## 1. Overview

`canvas` turns legacy canvas bytes into an editable in-process document. It first delivers the interfaces for open, move, rename, undo, save and reopen, then the remaining commands, copying, queries and arrangement. Behavior, data formats and public signatures follow the [canvas specification](../../architecture/modules/canvas.md).

This work order records the implementation steps delivered before the semantic cutover. Task 5A in the [project-model implementation plan](../../architecture/modules/project-model.md#implementation-plan) removes the legacy open-in-place paths: the application accepts only version 2 canvases and refuses legacy canvases before any write, and the built-in AI migration guide moves legacy content into a new project. Current compatibility rules are in [MIGRATION_PLAN §4](../MIGRATION_PLAN.md#4-data-compatibility-and-performance-acceptance).

## 2. Implementation rules

- Modify only the files listed for the current task. Code carries no comments and no `unwrap`, `panic!` or `unsafe`, except in tests. Use only the dependencies listed in T1. Whole-graph layout dependencies are wired in after T8 validates them.
- Read the legacy behavior named for each item with `git show master:<path>`. Keep the behavior and data shapes described in the specification; leave HTTP, Vue Flow state, WebView and disk IO to their respective boundaries.
- Re-export the contract per the specification and convert errors to `AppError` through `ErrorCode`, keeping `source`. [ui i18n](../../architecture/modules/ui.md#localization) provides the `error.canvas.*` copy; business crates carry no copy.
- Each item runs its listed acceptance commands. Tests use only temporary directories, redacted fixtures and in-process doubles.

## 3. Dependency graph and parallel batches

T1 → T2 → T3; T3 → {T4, T7}; T4 → {T6, T8}; {T4, T6, T8} → T5; {T5, T7} → T9.

| Batch | Parallel within the batch | Prerequisites and handover |
|---|---|---|
| A | T1 scaffolding and errors | Provides file declarations, dependencies and error conversion. |
| B | T2 documents, file header and fixtures | Provides the legacy format and typed accessors. |
| C | T3 core editing and revisions | Provides the document, command and session interfaces that the first save chain can use. |
| D | T4 structure and grouping, T7 queries | Both read the delivered documents and sessions and write their own files. |
| E | T6 copy and assets, T8 arrangement | Both read T4's selection and boundary computation. |
| F | T5 complete command wiring | Merges the editing plans of T4, T6 and T8; before T8 is done, wire in the non-`Arrange` commands first. |
| G | T9 acceptance | Verifies source, contract, dependencies, tests and integration boundaries. |

The T1 implementer exclusively owns `canvas.rs` and `contracts.rs`; after `contracts.rs` glob-re-exports the six modules, later tasks do not need to modify these two files. T1 and T8 serialize their changes to the canvas manifest and `Cargo.lock` with the task in `workspace` that updates the lock file. T3 and T5 write `session.rs` serially. T7 adds an independent query implementation for the session in `query.rs`; internal functions awaiting wiring may produce unused warnings in the meantime, which are cleared after merging. The canvas module has no consumer ports; `app` first verifies save state with a workspace port double, then runs integration acceptance with the real `workspace` and a temporary project.

## 4. Final file tree

| File | Purpose |
|---|---|
| `Cargo.lock` | Pins dependencies. |
| `crates/canvas/Cargo.toml` | Library and dependencies. |
| `crates/canvas/src/canvas.rs` | Private module declarations and the root re-export of `contracts`. |
| `crates/canvas/src/contracts.rs` | Glob re-exports of `error` and the six implementation modules. |
| `crates/canvas/src/error.rs` | Typed errors, stable codes and error conversion. |
| `crates/canvas/src/document.rs` | Documents, compatibility validation, indexing and codec. |
| `crates/canvas/src/session.rs` | Command transactions, changes, history and revision numbers. |
| `crates/canvas/src/structure.rs` | Structural editing, selection trees and group geometry. |
| `crates/canvas/src/clipboard.rs` | Selections, document copying and asset candidates. |
| `crates/canvas/src/query.rs` | Query projection, budgets and pagination. |
| `crates/canvas/src/layout.rs` | Arrangement input, computation and layout adaptation. |
| `crates/canvas/tests/document.rs` | Legacy format round trips, validation and detection. |
| `crates/canvas/tests/session.rs` | Core commands, revisions and transactions. |
| `crates/canvas/tests/structure.rs` | Groups, edges and structural commands. |
| `crates/canvas/tests/clipboard.rs` | Clipboard, document copying and asset candidates. |
| `crates/canvas/tests/query.rs` | Tool arguments, responses, cursors and budgets. |
| `crates/canvas/tests/layout.rs` | Layout constraints and stale submissions. |
| `crates/canvas/tests/fixtures/legacy-canvas.json` | A redacted canvas synthesized in the legacy format. |
| `crates/canvas/tests/fixtures/legacy-layout.json` | Synthetic layout input and the geometry output produced by the old Dagre algorithm. |
| `crates/canvas/tests/snapshots/query__legacy_query_pages.snap` | Query response snapshot generated by tests. |

## 5. Data flow

`workspace` returns bytes and the disk revision, and `app` calls `CanvasDocument::parse` to open a session. The session outputs changes and the edit revision. `app` captures the bytes of the same revision, submits a conditional write and calls `mark_saved` on success. Layout reads geometry snapshots. Queries and copies return only plain data; actual IO is orchestrated by `app`.

## 6. Tasks

### T1 Contracts and errors

- **Purpose** Define the canvas public surface and stable error codes in one place for later tasks and the UI to consume.
- **Prerequisites** The public surface of `types` and `logging`.
- **Files** Modify `crates/canvas/Cargo.toml`, `Cargo.lock`, `crates/canvas/src/canvas.rs` and `crates/canvas/src/contracts.rs`. Create `crates/canvas/src/error.rs` and the six private modules in the file tree. Leave empty shells for `CanvasCommand`, `CanvasChange` and `CanvasSession` in `session.rs`, and leave the `NewConnection`, `ClipboardPayload` and `Arrangement` types in `structure.rs`, `clipboard.rs` and `layout.rs`, whose fields are completed with their own implementations.
- **Interfaces** Define `CanvasError`, `CanvasError::code(&self) -> ErrorCode` and `From<CanvasError> for AppError` per the specification. `InvalidDocument(&'static str)` carries the fixed reason code `nodes`, `edges` or `viewport`, `Json(serde_json::Error)` carries the underlying error, and the other variants have no payload.
- **Steps** 1. In the manifest keep the workspace `logging` and `types`, declare `serde`, `serde_json`, `uuid`, `sha2`, `thiserror` and the dev dependency `insta`, using pinned compatible versions and the specification features; `serde_json` enables `preserve_order` and `float_roundtrip` (do not enable `arbitrary_precision`, which would change the numeric shape of `to_value` across the whole workspace), and `insta` enables `json` and `redactions`. 2. Declare `error` and the six private modules in `canvas.rs`, and `pub use contracts::*`. 3. Glob-re-export `error` and the six modules from `contracts.rs`; the six modules are first created as empty files, and later tasks only add public items to their own modules without modifying `contracts.rs` again. 4. Implement the errors in `error.rs` and re-export them from `contracts.rs`. After adding the dependencies, run `cargo test --workspace --locked` to confirm that unifying the serde_json features has not changed existing behavior; running only `-p logging -p types` would not enable canvas's features and could not detect the unified effect.
- **Notes** Stable codes use fixed literals. Error conversion carries no node IDs, paths or opaque text and logs nothing. The legacy localization keys in `master:packages/i18n/src/locales/{en,zhCn}.json` are `画布文件格式无效` (invalid canvas file format), `节点不存在` (node does not exist), `节点不允许移动：{0}` (node cannot be moved: {0}), `节点剪贴数据格式错误，请重新复制` (node clipboard data is malformed; please copy again) and `节点尚未完成尺寸测量，请稍后重试` (node size measurement is not finished; please retry later). Hand over the new keys per the UI table.
- **Tests** Add `canvas_error_codes_are_stable` in `crates/canvas/src/error.rs`, checking that every code parses, is the same after conversion and that the error source is accessible.
- **Completion criteria** `cargo test -p canvas --lib canvas_error_codes_are_stable` passes, `cargo test --workspace --locked` passes, and `cargo build -p canvas` succeeds.

### T2 Documents, file header and fixtures

- **Purpose** Open legacy files and preserve the literal fields that do not take part in editing.
- **Prerequisites** T1's error types, dependencies and module declarations.
- **Files** Modify `crates/canvas/src/document.rs`. Create `crates/canvas/tests/document.rs` and `crates/canvas/tests/fixtures/legacy-canvas.json`.
- **Interfaces** Implement the specification's `CanvasHeader`, `is_canvas_header`, the base methods of `CanvasDocument`, `NodeId`, `EdgeId`, `Node`, `Edge`, `Point`, `Size` and `Viewport`. `copy_with_remap` and `arrangement_input` are left to T6/T8. The document holds the ordered root fields, the viewport fields, the node vector, the edge vector, a `HashMap<NodeId, usize>` and the raw bytes from parsing. Nodes and edges both keep their ordered original objects and the known IDs that can be borrowed, and implement `Clone` for history to record exiting content. Internally provide:
```rust
impl CanvasDocument {
    pub(crate) fn root_fields(&self) -> &serde_json::Map<String, serde_json::Value>;
    pub(crate) fn node_index(&self, id: &NodeId) -> Option<usize>;
    pub(crate) fn node_mut(&mut self, id: &NodeId) -> Option<&mut Node>;
    pub(crate) fn insert_node(&mut self, index: usize, node: Node) -> Result<(), CanvasError>;
    pub(crate) fn remove_node_at(&mut self, index: usize) -> Option<Node>;
    pub(crate) fn edge_at(&self, index: usize) -> Option<&Edge>;
    pub(crate) fn insert_edge(&mut self, index: usize, edge: Edge);
    pub(crate) fn remove_edge_at(&mut self, index: usize) -> Option<Edge>;
    pub(crate) fn set_viewport(&mut self, viewport: &Viewport);
    pub(crate) fn from_parts(
        root: serde_json::Map<String, serde_json::Value>,
        nodes: Vec<Node>,
        edges: Vec<Edge>,
    ) -> Result<Self, CanvasError>;
    pub(crate) fn invalidate_original_bytes(&mut self);
}
impl Node {
    pub(crate) fn from_fields(fields: serde_json::Map<String, serde_json::Value>) -> Result<Self, CanvasError>;
    pub(crate) fn fields_mut(&mut self) -> &mut serde_json::Map<String, serde_json::Value>;
}
impl Edge {
    pub(crate) fn from_fields(fields: serde_json::Map<String, serde_json::Value>) -> Result<Self, CanvasError>;
}
```
The document helper methods only modify content and do not automatically invalidate the original bytes; `node_mut` and `fields_mut` only lend out content. T3 calls `invalidate_original_bytes` after committing a non-empty `Edit` or a `SetViewport` that actually changes a value; a batch with no change keeps the original bytes. `from_parts` does not preserve the original bytes.
- **Steps** 1. Read `isCanvasFile` in `master:apps/web/src/pages/workspace/canvasFile.ts`, `readCanvasFiles` in `master:apps/web/src/pages/workspace/panels/canvas/canvasFiles.ts`, and `applyCanvas` and `createCanvasFile` in `components/canvasMenu.vue` in the same directory. 2. In `document.rs`, first judge the root marker and root arrays, then build the node index and validate edge endpoints. Output writes the marker as the first key; positions, viewport, nodes and edges preserve unknown data. 3. In `document.rs`, implement the fast first-key path for the 4096-byte range. Complete input with other key orders goes through root object confirmation, a truncated object prefix is handed to a full read, and nested markers do not count. 4. Hand-write a redacted synthetic fixture in the legacy format containing nodes, groups, edge ports, runtime fields and reference fields; remove personal content, credentials and absolute paths, leaving portable relative paths.
- **Notes** Missing or duplicate legacy edge IDs are not fabricated; the projectability of legacy coordinates and the readability of legacy documents are separate. `NodeId::parse` validates only a single ID's shape; uniqueness within the document is checked in `CanvasDocument::parse`. Numbers are parsed and written per the specification's [Number Representation](../../architecture/modules/canvas.md#number-representation): integers beyond `u64` round to `f64`, `-0` is written as `-0.0`, and an overflow literal such as `1e400` makes the whole file return `Json`; when testing coordinates, convert to `f64` first or use snapshots, and do not `assert_eq!` over an entire edited tree. Return business errors; `app` handles error logging, and i18n is described in T1.
- **Tests** Add `legacy_canvas_round_trips`, `legacy_edge_identifiers_round_trip`, `unedited_document_returns_original_bytes`, `new_document_has_empty_shape`, `constructors_reject_invalid_values`, `headers_require_root_marker` and `invalid_structure_is_rejected` in `crates/canvas/tests/document.rs`. Compare semantic trees and nested key order, covering bad viewports, illegal and duplicate IDs, dangling edges, truncation and unedited bytes. Derive invalid inputs from the fixture.
- **Completion criteria** `cargo test -p canvas --test document` passes and `cargo build -p canvas` succeeds.

### T3 Core editing, history and save revisions

- **Purpose** The first chain must be able to move, rename, undo, capture save snapshots and reopen.
- **Prerequisites** T2's document, field projection and node index, and T1's errors.
- **Files** Modify `crates/canvas/src/session.rs`. Create `crates/canvas/tests/session.rs`.
- **Interfaces** Implement the specification's `CanvasSession` (except `query`), `CanvasChange` and all variants of `CanvasCommand`, wiring `MoveNodes`, `RenameNodes` and `SetViewport` in this batch. T1 leaves private field placeholders for the corresponding payload types in the structure, copy and layout modules, and T4, T6 and T8 supplement their definitions respectively. The internal `Edit` is the only history record and stores the absolute before/after values of affected fields, exiting objects and list positions:
```rust
pub(crate) struct Edit {
    operations: Vec<EditOperation>,
}
impl Edit {
    pub(crate) fn new() -> Self;
    pub(crate) fn is_empty(&self) -> bool;
    pub(crate) fn set_node_field(
        &mut self,
        document: &CanvasDocument,
        id: &NodeId,
        path: &[&str],
        value: Option<serde_json::Value>,
    ) -> Result<(), CanvasError>;
    pub(crate) fn insert_node(&mut self, index: usize, node: Node);
    pub(crate) fn remove_node(&mut self, document: &CanvasDocument, id: &NodeId) -> Result<(), CanvasError>;
    pub(crate) fn insert_edge(&mut self, index: usize, edge: Edge);
    pub(crate) fn remove_edge(&mut self, document: &CanvasDocument, index: usize) -> Result<(), CanvasError>;
    pub(crate) fn set_viewport(&mut self, before: Viewport, after: Viewport);
    pub(crate) fn append(&mut self, other: Edit);
    pub(crate) fn apply(&mut self, document: &mut CanvasDocument, forward: bool) -> CanvasChange;
}
impl CanvasSession {
    pub(crate) fn query_session_id(&self) -> uuid::Uuid;
}
```
`set_node_field` returns `InvalidCommand` when the node does not exist or the path cannot be created; when the path points at the name it changes only `data.label` without replacing the rest of the data; a path starting with `id` returns `InvalidCommand`, since a node ID is not changed through field editing. When a node or edge exits, `Edit` stores its full current content; before it exits again, that record is updated with the current document content. `apply` restores or forward-applies the record when the `Edit` is non-empty, and a node or edge that is replaced while keeping the same ID counts as `changed`. The public method `content_revision` increments after persistent changes other than the viewport, after undo and after redo; viewport updates increment only the edit revision.
- **Steps** 1. Read `capture`, `commit`, `restore` and the drag callbacks in `master:apps/web/src/pages/workspace/panels/canvas/useCanvasHistory.ts`, `saveCanvas` and the viewport observation in `index.vue` in the same directory, and `moveNodes` and `renameNodes` in `useCanvasTools.ts`. 2. In `session.rs`, validate all targets first, then modify the known position keys, `data.label` or the known viewport keys. Coordinates are relative to the current parent and are submitted in one call by the caller at release. 3. In `session.rs`, maintain 100 steps of structural history, the edit revision, the content revision, the saved revision and the net change. Push to history only for actual structural changes and clear redo; the default state of restored data is compatible with the current content. 4. In `session.rs`, record the fixed `debug` messages `canvas command applied`, `canvas undo applied` and `canvas redo applied` when submitting, undoing and redoing; reuse the caller's session span and include only `count` and `duration_ms`.
- **Notes** The viewport is persisted only, and structural undo does not roll it back. Undoing a rename deletes only data shells created entirely by this operation and currently holding no other content. An ordinary move does not deep-copy the whole graph or large node content. An older save marker does not clear newer edits. When `Edit` deletes a node or edge, it relocates by the recorded object identity, and the insertion position is corrected against the current list when applying; within the same batch, merge field changes of the same object first, then generate list operations in document order, avoiding stale original indices. Command variants not yet wired return `InvalidCommand` before T5; do not use `todo!()` or `unimplemented!()`. There is no cancellation or progress; i18n is described in T1.
- **Tests** Add `drag_undo_and_viewport_are_independent`, `bulk_move_is_atomic`, `undo_history_keeps_one_hundred_edits`, `saved_snapshot_does_not_clear_newer_edits` and `rename_writes_only_data_label` in `crates/canvas/tests/session.rs`; add `content_revision_ignores_viewport_updates` to the `session.rs` unit tests; use T2's sample to compare write-back and reopen.
- **Completion criteria** `cargo test -p canvas --test session` passes and `cargo build -p canvas` succeeds. The public commands, change accessors and save markers are handed to `app`.

### T4 Structural commands, selections and grouping

- **Purpose** Plan the other structural edits while preserving edges, group coordinates, history and unknown data.
- **Prerequisites** T2's document, T3's field history and `Edit`.
- **Files** Modify `crates/canvas/src/structure.rs`. Create `crates/canvas/tests/structure.rs`.
- **Interfaces** Implement `NewConnection::new` and the internal functions. T3 has already declared all command variants, and T5 completes the wiring:
```rust
pub(crate) fn selection_roots(document: &CanvasDocument, selection: &[NodeId]) -> Result<Vec<NodeId>, CanvasError>;
pub(crate) fn selection_tree(document: &CanvasDocument, selection: &[NodeId]) -> Result<Vec<NodeId>, CanvasError>;
pub(crate) fn world_position(document: &CanvasDocument, id: &NodeId) -> Result<Point, CanvasError>;
pub(crate) fn fit_group_bounds(
    document: &CanvasDocument,
    groups: &std::collections::HashSet<NodeId>,
    measured: &std::collections::HashMap<NodeId, Size>,
    edit: &mut Edit,
) -> Result<(), CanvasError>;
pub(crate) fn plan_structure(document: &CanvasDocument, command: CanvasCommand) -> Result<Edit, CanvasError>;
```
Selection roots filter out nodes whose ancestor is already selected, in selection order; the selection tree lists roots before descendants, and children in document order depth-first. `world_position` returns `InvalidCommand` on a missing parent, a cycle in the parent chain, or a node not in the document. `fit_group_bounds` is reused by T8: it processes deeper groups first and writes the position changes of the group and its direct children plus group sizes into `edit`. `plan_structure` handles only add, delete, resize, connect, edge deletion, group, ungroup, merge and drag end; `Paste` and `Arrange` return `InvalidCommand` and are dispatched by T5.
- **Steps** 1. Read the grouping commands in `master:apps/web/src/pages/workspace/panels/canvas/selectionNodes.ts`, `selectionConnections.ts` and `components/selectionToolbar.vue`, and the add/delete and connection commands in `useCanvasTools.ts` in the same directory. 2. In `structure.rs`, plan add, delete, resize, connect and edge deletion. Legacy edges record all their data by position; specifying an ID that matches zero or several edges reports an error respectively. New edges use unique UUIDs, and duplicate endpoint quadruples are deduplicated. Before deleting nodes, check that all their direct children are in the batch and that the related nodes and edges allow deletion. 3. In `structure.rs`, implement selection trees, world coordinates, fitting and grouping plans. Leave 24 px on the left, right and bottom edges and 40 px on the top, fitting deeper groups first; fitting writes the group position, the relative positions of direct children and the group size at the same time. Grouping follows the rectangle at release time, preferring the deeper level and smaller area of visible groups. 4. In `structure.rs`, implement the remaining group commands, preserving world coordinates and endpoints; when regrouping, delete the `extent` key and write `expandParent: false`.
- **Notes** Path and port authorization are on the caller. Positions and sizes are input, and persisted fields use the legacy shapes. Logging is recorded with the command submissions of T5, failures are handled by the caller, and i18n is described in T1.
- **Tests** Add `ambiguous_edge_edit_is_atomic`, `deleting_node_restores_edges_without_ids`, `group_operations_keep_world_positions` and `group_drop_is_one_edit` in `crates/canvas/tests/structure.rs`.
- **Completion criteria** `cargo build -p canvas --lib` succeeds; after T5 is wired in, `cargo test -p canvas --test structure` passes.

### T5 Complete commands and transactions

- **Purpose** Let all commands share the same persistence change and history rules.
- **Prerequisites** T3's session, T4's structure plans, T6's paste plans and T8's layout results.
- **Files** Modify `crates/canvas/src/session.rs` and `crates/canvas/tests/session.rs`.
- **Interfaces** Complete the specification's `CanvasCommand` variants and `CanvasSession::retained_nodes`. The public method signatures keep the shapes from T3.
- **Steps** 1. In `session.rs`, wire in structure, paste and arrangement. Verify the arrangement edit revision; the same session identity is verified by `app`. Before T8 is done, wire in the non-`Arrange` commands first and wire `Arrange` last. 2. Implement `UpdateNodeData` in `session.rs`; replace the data as a whole, and history records only name field changes, while non-name fields are preserved across undo by the current data outside `Edit`. 3. In `session.rs`, stage and validate batches in order: call the same planning function on the staged copy, so that later subcommands see earlier state; on failure discard the copy and the `Edit`. On success, first apply the data replacements to nodes that existed at the start of the batch, so that exiting snapshots capture the values of that moment, then commit the merged net structural `Edit`, and finally apply the data replacements to the nodes that still exist at the end; data replacements do not enter history, and undoing a batch keeps the data values of that moment. 4. In `session.rs`, store full content and list positions for exiting and restored objects in history, and capture the actual object's new data before redo. `retained_nodes` iterates the nodes recoverable in the current state and in both history directions.
- **Notes** Save state is affected only by actual persistent changes. Do not replace the current data with an old whole-graph snapshot; a batch may stage on a copy, but the committed history must be `Edit`. Logging follows T3, and errors and i18n follow T1.
- **Tests** Add `failed_batch_keeps_document_and_history`, `nested_batch_is_one_edit`, `net_zero_batch_is_ignored`, `net_zero_data_batch_is_ignored`, `net_zero_field_is_not_reported_as_changed`, `batch_rejects_arrange_after_content_change`, `batch_data_before_delete_is_restored`, `undo_preserves_later_node_data`, `redo_reuses_current_node_data`, `content_and_viewport_keep_redo_available` and `retained_nodes_include_removed_history` in `crates/canvas/tests/session.rs`. Run the tests of the remaining command targets.
- **Completion criteria** `cargo test -p canvas --test session --test structure --test clipboard --test integration layout::` passes and `cargo build -p canvas` succeeds.

### T6 Clipboard, copying and asset candidates

- **Purpose** Copy a selection or the whole document while preserving configuration, nested positions and asset ownership.
- **Prerequisites** T2's field accessors, T4's selection tree and T3's edit records.
- **Files** Modify `crates/canvas/src/clipboard.rs`. Create `crates/canvas/tests/clipboard.rs`.
- **Interfaces** Implement the specification's `ClipboardPayload` (implementing `Clone`), `CanvasDocument::copy_with_remap` and `removable_asset_directories`. Provide the internal `plan_paste(document: &CanvasDocument, payload: ClipboardPayload, at: Point) -> Result<Edit, CanvasError>` to give T5 the new objects and insertion positions. The node mapping of `copy_with_remap` must correspond one-to-one with the source document's node set; a missing node, an extra ID, a duplicate target ID, an empty asset prefix or an empty asset target returns `InvalidCommand`.
- **Steps** 1. Read `master:apps/web/src/pages/workspace/panels/canvas/nodeClipboard.ts`, `pasteClipboardNode` in `index.vue` in the same directory, `copyCanvasFiles` and `remapNodeReferences` in `canvasFiles.ts`, `getCanvasAssetDirectories` in `master:apps/web/src/pages/workspace/canvasFile.ts`, `isNodeOutput` in `master:packages/nodeScaffold/src/values.ts`, and the copy hook in `master:packages/nodes/textNode/src/index.vue`. 2. In `clipboard.rs`, generate persistent clipboard data, uniformly removing runtime fields of nodes and edges as well as the node's `data.mediaTask` per the specification table, preserving unknown fields and keeping only edges whose endpoints are inside the selection. Selection roots detach from external parent relationships by deleting the `extent` key, writing `expandParent: false` and converting to world coordinates. Data patches supplied by copy hooks (`data_patches`, where `null` deletes a key) are shallow-merged into the copy's `data`. 3. In `clipboard.rs`, construct the target positions and UUID mappings, rewriting parent relationships and endpoints, known references and mapped asset paths. 4. In `clipboard.rs`, identify valid media output and known body references. Keep references to `assets/<directory>` in the data tree, deduplicate case-conservatively and only produce candidates. `copy_with_remap` also clears runtime fields but preserves shared asset paths.
- **Notes** A path does not grant read permission. Unmapped references, shared assets and the source document stay unchanged. Clearing `extent` deletes the key rather than writing `null`. Tokens and the source project identity are maintained by the caller; this task has no IO, progress or separate logging. Failures are handled by the caller, and i18n is described in T1.
- **Tests** Add `clipboard_remaps_groups_ports_and_references`, `clipboard_flags_relative_media_and_text`, `clipboard_rejects_parent_cycles`, `clipboard_detaches_external_parent`, `copy_clears_runtime_fields`, `copy_preserves_root_and_viewport_fields`, `copy_requires_complete_node_mapping`, `copy_keeps_shared_assets`, `copy_remaps_references_and_edges` and `cleanup_keeps_referenced_or_retained_directories` in `crates/canvas/tests/clipboard.rs`; add `html_reference_remap_skips_bad_attributes` to the `clipboard.rs` unit tests. Use synthetic fixtures and slimmed derived data.
- **Completion criteria** `cargo test -p canvas --test clipboard` passes; after T5 is wired in, verify that pasting can be undone. `cargo build -p canvas` succeeds.

### T7 Canvas queries

- **Purpose** Provide tools with bounded reads, summaries and page continuation compatible with the legacy format.
- **Prerequisites** T2's document projection, T3's session identifier, edit revision and content revision.
- **Files** Modify `crates/canvas/src/query.rs`. Create `crates/canvas/tests/query.rs`, and have `insta` generate `crates/canvas/tests/snapshots/query__legacy_query_pages.snap`.
- **Interfaces** Implement `CanvasQuery`, `CanvasQueryContext`, `CanvasQueryResult` and `impl CanvasSession::query`. Parse requests with the legacy tool arguments and return legacy response JSON; the internal cursor shape is not exposed to callers.
- **Steps** 1. Read `createCanvasQueries`, `projectValue`, `canvasNodeSummary` and `canvasEdgeSummary` in `master:apps/web/src/pages/workspace/panels/canvas/canvasQueries.ts` and the four canvas query schemas in `master:packages/tools/canvas/src/runtime.ts`. 2. In `query.rs`, validate legacy input arguments, scope, defaults, projection and pagination limits. Nodes and edges follow source order, and the selection follows the current page state; count total items, scanned items and actual results. Overview paginates only the requested canvases and node types. The node summary falls back in the order `data.label`, the top-level `label`, ID; missing legacy edge IDs, handles and node coordinates are omitted per legacy JSON semantics, and explicit `null` is still emitted as `null`. 3. In `query.rs`, project node data with a 36 KiB node value budget, 256 visited items and object depth 6. Keep the `text`, `entries`, `budget`, `depth`, `keyTooLong`, `pathBytesLimit` and `pathDepthLimit` reasons plus the continuation position. If `textLimit=1` would cut a surrogate pair in half, allow 2 code units to emit a complete character, still within the byte budget. 4. In `query.rs`, serialize the arguments parsed from the legacy schema in a fixed field order and compute the SHA-256 digest together with the external metadata; bind the cursor to the session, canvas, operation, argument digest and content revision. Viewport and selection changes do not invalidate the cursor. Check the original 64 KiB full response budget before outputting each page.
- **Notes** Queries do not copy the whole graph. No query content is logged. `getNodeTools` and permissions are orchestrated by `app`, and the selection also comes from `app`. i18n is described in T1.
- **Tests** Add `legacy_query_pages`, `empty_type_filter_matches_all_nodes`, `sparse_page_can_continue`, `cursor_rejects_changed_document_or_filters`, `cursor_survives_viewport_change`, `value_projection_reports_utf16_offsets` and `query_respects_serialized_budget` in `crates/canvas/tests/query.rs`. The snapshot normalizes the cursor, and page continuation is verified separately with the original cursor.
- **Completion criteria** `cargo test -p canvas --test query` passes and the snapshot has been reviewed; `cargo build -p canvas` succeeds.

### T8 Arrangement input and computation

- **Purpose** Compute geometry changes under the legacy constraints in the background, avoiding stale results polluting the session.
- **Prerequisites** T2's document and T4's group geometry. The [dependency selection gate](../MIGRATION_PLAN.md#3-module-migration-and-dependency-selection) is a prerequisite for whole-graph layout; the selection algorithms can be implemented in parallel.
- **Files** Modify `crates/canvas/src/layout.rs`, `crates/canvas/Cargo.toml` and `Cargo.lock`. Create `crates/canvas/tests/layout.rs` and `crates/canvas/tests/fixtures/legacy-layout.json`.
- **Interfaces** Implement the specification's `ArrangeScope`, `CanvasDocument::arrangement_input`, `ArrangementInput::compute` and `Arrangement`. `Arrangement` stores the root node positions, the positions of affected groups and their direct children, and the sizes of affected groups, not the whole document. Provide the internal `Arrangement::into_edit(self, document: &CanvasDocument) -> Result<Edit, CanvasError>` so that T5 can commit the computed result as one edit.
- **Steps** 1. Read `master:apps/web/src/pages/workspace/panels/canvas/arrangeCanvas.ts`, `arrangeSelection.ts` and `fitGroupBounds` in `selectionNodes.ts`. Start with hand-written geometry fixtures, and in a temporary directory install `@dagrejs/dagre` and run the same algorithm as the old `arrangeCanvas.ts` to generate layout results; the generation script and the temporary dependency are not committed. 2. In `layout.rs`, build an independent input from the document, the measurements and the available space, first validating positions, measurements, movability and the related parent relationships; `measured` covers the roots, visible groups and direct children of affected groups required by the specification, and a missing one returns `MissingDimensions`. Implement the selection per the specification's three modes and fitting algorithm, with all position changes of groups and direct children entering `Arrangement`. 3. Verify `rust-sugiyama`'s build and size callback on the three platforms; use `from_vertices_and_edges` to supply sizes and connected components, and inside `layout.rs` sort components in source document order and break rows, without adding a direct `petgraph` dependency. Pin the corresponding dependency once the constraints are met; when they are not, follow the specification's alternative process. For whole-graph layout, project root edges, traverse components stably, break rows after layout, and use the specification's spacing and origin. 4. In `layout.rs`, return the complete position changes and the sizes of affected groups; log the fixed `debug` message `canvas arrangement completed` when the background computation finishes, reusing the span and including only `count` and `duration_ms`. `app` discards the result when the session is replaced, the request is cancelled or the revision changes. Before T8 is done, T5 wires in the non-`Arrange` commands first.
- **Notes** Acceptance compares geometry constraints and allows point-by-point coordinates to differ. Viewport fitting is computed by `ui` and saved separately. Failures are handled by the caller, and i18n is described in T1.
- **Tests** Add `layout_preserves_rank_and_component_rules`, `selection_layout_preserves_parent_links_and_group_bounds`, `layout_refuses_missing_dimensions_or_immovable_nodes` and `layout_fixture_is_usable` in `crates/canvas/tests/layout.rs`, and enable `stale_layout_cannot_be_applied` when T5 is merged.
- **Completion criteria** The layout library meets the threshold, the computation cases of `cargo test -p canvas --test integration layout::` pass, and `cargo build -p canvas` succeeds. Stale submission cases are verified after T5 is wired in. Record the three-platform results and the actually pinned dependencies.

### T9 Dependencies and delivery acceptance

- **Purpose** Confirm that every implemented capability builds and can be verified, and that the first save path is still compatible with legacy projects.
- **Prerequisites** T1 through T8.
- **Files** None. If errors are found, hand them back to the owner of the corresponding file to fix.
- **Interfaces** No additions. Check the public signatures and error codes item by item.
- **Steps** 1. Run §7 to check tests and dependency edges. 2. On the same device and with the same project data, record the 2k/5k node parse, move and undo durations and memory for the legacy and native versions. 3. Verify open, edit, undo, save and reopen with `app`, plus stale snapshots, conflicts, stale arrangement and the cancellation path.
- **Notes** Performance thresholds are based on the baseline. Tests use no real user data. No new logging or i18n.
- **Tests** Run the full module test suite and compare against the temporary-directory integration tests of `app`'s save chain.
- **Completion criteria** §7 passes and the on-site results are recorded, clearly noting platforms not accepted and the reason.

## 7. Final acceptance

- `cargo fmt --check`, `cargo build -p canvas`, `cargo clippy -p canvas --all-targets -- --deny warnings` and `cargo test -p canvas` succeed.
- The `canvas` package in `cargo metadata --locked --no-deps --format-version 1` has only two workspace dependencies, `logging` and `types`.
- Every public signature, error code, legacy format, structure and history, geometry, clipboard, copy, query and failure path in the specification has a corresponding test. The synthetic legacy format and layout results are first validated against the `master` algorithm.
- The application layer verifies the first save path, conflicts, concurrent editing and layout cancellation through temporary directories; canvas synchronous operations need no task events.
- Three-platform builds and performance baselines are recorded. The project can be edited and saved offline, and business canvas tests use no real user data.
- Complete the [independent delivery acceptance of the migration rules](../AGENTS.md#completion-conditions-delivered-in-isolation) and check the module boundaries.
