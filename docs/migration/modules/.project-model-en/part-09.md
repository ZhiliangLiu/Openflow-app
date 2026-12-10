## Contracts

Only the new public boundaries are listed below; changes to existing interfaces are in the implementation plan. The core holds immutable values only, and constructor functions establish private field types. Every field-level source range carries its path and revision.

```rust
pub struct SymbolId { }
pub struct Target { }
pub struct SourceFile { }
pub struct MarkdownSourceView { }
pub struct FileDelta { }
pub struct SemanticUpdate { }
pub struct SemanticSnapshot { }
pub struct ResolvedTarget { }
pub struct ReferenceEffect { }
pub struct CompilePlan { }
pub struct ModelSchema { }
pub struct MediaFacts { }
pub struct MediaFactRequest { }
pub struct Diagnostic { }
pub struct RenamePlan { }

#[non_exhaustive]
pub enum RenameSubject {
    Reference(Target),
    Canvas(SymbolId),
}
pub struct RunLayers { }

pub enum Consumer {
    ImagePrompt,
    VideoPrompt,
    AudioPrompt(AudioMode),
    TextPrompt(TextPromptPolicy),
    Input(InputRole),
    ExpandedDocument,
    EntityDescription,
    Chat,
    Display,
}

pub enum CompileResult {
    Pending(Vec<MediaFactRequest>),
    Invalid(Vec<Diagnostic>),
    Ready(CompilePlan),
}

pub fn parse_id(value: &str) -> Result<SymbolId, Diagnostic>;
pub fn parse_target(value: &str) -> Result<Target, Diagnostic>;
pub fn scan_references<'a>(source: &'a str, ranges: &'a [Range<usize>]) -> impl Iterator<Item = SpannedReference<'a>> + 'a;
pub fn parse_source(file: SourceFile, markdown: Option<MarkdownSourceView>) -> FileDelta;
pub fn update_snapshot(previous: Option<&SemanticSnapshot>, update: SemanticUpdate) -> SemanticSnapshot;
pub fn complete(snapshot: &SemanticSnapshot, query: CompletionQuery<'_>) -> Vec<CompletionItem>;
pub fn hover(snapshot: &SemanticSnapshot, target: &Target) -> Result<HoverData, Diagnostic>;
pub fn definition(snapshot: &SemanticSnapshot, target: &Target) -> Result<SourceLocation, Diagnostic>;
pub fn code_actions(snapshot: &SemanticSnapshot, diagnostic: &Diagnostic) -> Vec<Repair>;
pub fn resolve(snapshot: &SemanticSnapshot, target: &Target) -> Result<ResolvedTarget, Diagnostic>;
pub fn reference_effect(target: &ResolvedTarget, form: &Target, consumer: Consumer, model: &ModelSchema) -> ReferenceEffect;
pub fn compile(snapshot: &SemanticSnapshot, node: &SymbolId, schema: &ModelSchema, facts: &MediaFacts) -> CompileResult;
pub fn plan_rename(snapshot: &SemanticSnapshot, from: &RenameSubject, to: &SymbolId) -> Result<RenamePlan, Diagnostic>;
pub fn plan_run(snapshot: &SemanticSnapshot, targets: &[SymbolId]) -> Result<RunLayers, Diagnostic>;
```

| Public value | Read/write contract |
|---|---|
| `SourceFile`, `FileDelta` | `SourceFile::new(path: String, revision: String, bytes: Arc<[u8]>) -> Self`, `FileDelta::remove(path: String) -> Self`. A delta contains the valid source, diagnostics for an invalid source, or a removal. `MarkdownSourceView` holds the front matter fields, headings, anchors and scannable body ranges of the same revision. |
| `SpannedReference`, `Target` | Exposes the raw text, the segment ranges and the canonical address, or the primary error and the expected token. `Target::as_str(&self) -> &str` returns the canonical address. |
| `SemanticUpdate` | File additions and removals, directory revisions and media fact results in one consistent batch. A result carries the version of the original request; the caller discards stale values. |
| `SemanticSnapshot` | `version(&self) -> u64`, `diagnostics(&self, path: &str) -> &[Diagnostic]`, `references(&self, target: &Target) -> &[Usage]`, `freshness(&self, node: &SymbolId) -> Option<Freshness>`, `symbols(&self) -> impl Iterator<Item = &SymbolRow>`. A usage item contains the origin, the range, the role and the target. |
| `CompletionQuery`, `CompletionItem` | `CompletionQuery::new(source: &str, cursor_byte: usize, limit: usize) -> Self`. The result contains the insertion range, the canonical address, the label, the category, the matched segments and the preview descriptor. An invalid cursor offset returns an empty list. |
| `ResolvedTarget`, `RenamePlan`, `RunLayers` | A target provides display information, the definition location and the projection. A rename plan gives the minimal source changes with their expected revisions; `app` adds the canvas and output record usages. A canvas ID rename also goes through this tool: the transaction changes the root ID and file names and rekeys project-local state and open tabs; canvas IDs do not enter the DSL root namespace. A run plan provides ordered node IDs and the reasons for reuse and skipping. |
| `ModelSchema` | Consists of the model selection, mode, catalog version, parameter rules, composition constraints, input roles and capacity limits. Generation and preview use the same adapter version. |
| `MediaFacts`, `MediaFactRequest` | A request consists of a path, a revision and a fact category; the result is a subset of MIME, size, source digest, dimensions, duration and frame schedule, or a typed error. |
| `ReferenceEffect` | Outputs `PromptPart` text or slot fragments, candidate slots with their fallback order, parameter effects and diagnostics. A candidate slot carries its role, source identity, transformation and whether it is required. |
| `CompilePlan` | `node(&self) -> &SymbolId`, `fingerprint(&self) -> &str`, `prompt(&self) -> &[PromptPart]`, `slots(&self) -> &[BoundSlot]`, `params(&self) -> &TypedParams`, `diagnostics(&self) -> &[Diagnostic]`. A slot contains its index, role, source chain, transformation and expected digest. |
| `Diagnostic` | The diagnostic code, severity, UTF-8 half-open range, file revision, related items and an optional point fix. The tool layer converts this to 1-based line and column. |

```rust
impl AppHandle {
    pub fn semantic_snapshot(&self) -> Result<Arc<SemanticSnapshot>, AppError>;
    pub async fn commit_project_edit(&self, edit: ProjectTransaction, cancel: CancellationToken) -> Result<TransactionReceipt, AppError>;
    pub async fn undo_project(&self) -> Result<Option<TransactionReceipt>, AppError>;
    pub async fn redo_project(&self) -> Result<Option<TransactionReceipt>, AppError>;
    pub async fn rename_symbol(&self, from: RenameSubject, to: SymbolId, cancel: CancellationToken) -> Result<TransactionReceipt, AppError>;
    pub fn preview_compilation(&self, node: SymbolId) -> Result<TaskHandle<CompileResult>, AppError>;
    pub fn plan_semantic_run(&self, targets: Vec<SymbolId>) -> Result<TaskHandle<RunQuote>, AppError>;
    pub fn run_semantic_plan(&self, quote: RunQuote, mode: CascadeMode) -> Result<TaskHandle<RunSummary>, AppError>;
    pub fn checkpoint_project(&self, title: String) -> Result<TaskHandle<CommitSummary>, AppError>;
    pub fn project_history(&self, query: HistoryQuery) -> Result<TaskHandle<HistoryPage>, AppError>;
    pub fn preview_project_restore(&self, target: RestoreTarget) -> Result<TaskHandle<RestorePlan>, AppError>;
    pub async fn restore_project(&self, plan: RestorePlan, cancel: CancellationToken) -> Result<TransactionReceipt, AppError>;
    pub fn project_trash(&self, query: TrashQuery) -> Result<TaskHandle<TrashPage>, AppError>;
    pub async fn restore_trashed_media(&self, entry: TrashId) -> Result<TransactionReceipt, AppError>;
    pub fn purge_project_trash(&self, approval: TrashPurgeApproval) -> Result<TaskHandle<TrashReport>, AppError>;
}
```

- `app` re-exports `SemanticSnapshot` and the language service functions (completion, hover, definition, code action) to `ui`; `ui` calls them synchronously on the main thread and only performs bounded queries.
- `preview_compilation` finishes only after `app` has collected the media facts, and its result is always `Ready` or `Invalid`.
- `ProjectTransaction::new(project, patches)` takes the project epoch and ordered patches; patch shapes are in [project transactions](#项目事务wal-与会话撤销). A receipt contains the transaction ID, version, affected paths and undo/redo state.
- A quote carries the run scope, the upstream and downstream versions and a price cap. Version history paginates from a fixed HEAD cursor. A restore plan carries the target commit, expected version, added and removed text and media disposition. The trash list carries usage, status and expiry time (UTC); a purge approval contains the project, the entries and the digest at confirmation.
- Preview, quote, layered execution, restore scans and history queries are cancellable tasks; once the journal persists a decision, the operation either completes publication or remains recoverable. Step with Gate uses the existing app approval interface and carries the candidate list.

### Required ports

| Provider | Required capability and test double |
|---|---|
| workspace | `read/list/watch`; safe multi-file publication `publish_batch(batch, cancel)` and `recover_project()`; local `init_repository()`, `checkpoint_tree(expected_head, entries)`, history pagination and blob reads. Tests use a temporary approved root and inject power loss and file identity replacement. |
| text | `scan_markdown(source)` returns front matter fields, headings, anchors and the ranges where references can be scanned. Tests provide fixed ranges. |
| media | `probe_facts(source, requirements, cancel)`, plus a new request type for the existing cancellable `extract`. The simulator records probe, decode and materialization counts separately. |
| providers | `model_schema(selection)`, `render_generation(parts, slots, parameters)`. A scripted provider checks messages, attachments, slot order and the actual request. |
| agent | The existing file tools pass the expected revision and receive bounded diagnostics; the semantic tools cover query and rename. Tests capture operations from the same writer and frozen cards. |

The rich-text library provides generic inline decoration ranges and actions through the host, and a semantic chip keeps the raw text. Core compilation and diagnostics accept only values returned by the ports above and never call back or wait. These structures cross tasks, so they must be `Send + Sync`. Disk, Git, parsing, encoding and network work stays in the background; the UI only performs bounded synchronous queries. Progress reuses the `types` task events, covering scanning, fact collection, staging, commit, restore, adoption and the final result.

### Events and errors

`app` publishes `SemanticSnapshotChanged { project, version, snapshot, paths, symbols }`, `ProjectHistoryChanged { project, version, can_undo, can_redo }`, `ProjectEditConflict { project, transaction, paths }`, `RepositoryChanged { project, head, status }` and `ProjectTrashChanged { project, version }`. A subscriber that falls behind recovers from the snapshot.

| Stable code under `project_model.` | Condition |
|---|---|
| `unsupported_project`, `invalid_manifest`, `invalid_xml`, `invalid_markdown`, `invalid_schema` | Format or structure error. Reference-specific codes are in the DSL section. |
| `identity.invalid_alias` | The alias is duplicated, contains control characters, is empty, or exceeds the length or count limit. |
| `identity.duplicate_search_name` | Another object of the same category has the same name or alias. An informational diagnostic that carries each definition location and ID. |
| `entity.default_variant_missing`, `entity.default_variant_duplicate` | The base variant is missing, or the entity defines two or more `default` variants. |
| `xml.unknown_attribute` | An XML field uses an unknown attribute, including the legacy entity attribute `default-variant`. |
| `manifest.unknown_key`, `manifest.required_field`, `manifest.invalid_value` | The manifest has an unknown key, a missing required field or an invalid value. |
| `manifest.unsupported_version`, `manifest.model_pair`, `manifest.identity_changed` | The format version is unavailable, the model pair is incomplete, or the manifest identity changed unexpectedly. |
| `manifest.read_only_field` | A write tries to modify a version, identity or creation origin field maintained by the application. |
| `generation.invalid_creative_default` | An applicable project creative default fails parameter validation for the selected model and mode. |
| `upstream_source_invalid` | A source file it depends on currently has a syntax error; the last valid version is used, and the node cannot compile or run. |
| `duplicate_id`, `dependency_cycle`, `missing_output`, `output_owner_conflict`, `output_unverified` | Root or member conflict, generation cycle, no usable output, output ownership conflict, no run record. |
| `model_unavailable`, `invalid_parameter`, `required_slot_unavailable`, `limit_exceeded` | A pre-run check failed. |
| `implicit_slot_dropped`, `no_variant_media` | Warning for implicit slot fallback; notice that a variant has no media. |
| `revision_conflict`, `recovery_required`, `stale_plan`, `cancelled` | Write, recovery, run plan or cancellation. |
| `git_conflict`, `git_unavailable`, `media_purged` | Merge or staging conflict, repository unavailable, media purged. |

The UI maps diagnostic codes, states and actions to en and zh-CN strings. Logs record only levels, counts, durations, stages and stable codes; they do not record paths, work titles, prompts, credentials or raw remote errors. An incompatible format change requires raising `schema_version`.

## Requirements on other modules

- [app](app.md), [workspace](workspace.md) and [canvas](canvas.md) share one write and undo path; Git history and file patches are explicitly coordinated.
- [text](text.md) and [ui](ui.md) preserve the raw text and ranges; the UI does not read files around `app`.
- [providers](providers.md) provides the parameter schema and slot rendering; [media](media.md) provides cancellable fact queries and materialization.
- The [agent](agent.md) file tools return revisions and semantic diagnostics; tools, display and rich-text editing never format each other implicitly.
- [trumanmap](trumanmap.md) scene files move to `scenes/<scene-id>/scene.json`.

## Acceptance and testing

- The base manifest fixture is [valid.toml](../fixtures/project-manifest/valid.toml). Each case in [cases.toml](../fixtures/project-manifest/cases.toml) replaces one line independently and checks the diagnostic code and field. Coverage includes valid fields, unknown keys and versions, missing and invalid IDs, dates, out-of-range covers, invalid defaults, half model pairs and misplaced local state. Also verify copies and relocation of registered IDs, legacy task isolation, missing-cover fallback, and that only recipes using the defaults are invalidated.
- Snapshot valid and invalid samples of XML, Markdown, manifests, output records and the canvas, covering ranges with Unicode and escapes, code region exclusion, path and ID ambiguity, member renames and file moves. Opening a legacy project writes nothing.
- Every row of the policy table and every consumer has an `insta` snapshot, covering visual switches, glossary, duplicate references, audio modes, capacity and fallback; a fake provider compares preview with the actual request. Exceeding a budget commits nothing.
- Test VFR, last frames and clips on three platforms. Staleness checks decode nothing; editing an unrelated variant, digest, time marker label or canvas layout does not make unrelated nodes stale. A watcher replacement with identical metadata invalidates the digest. When a source file has a syntax error, references still resolve against the last valid version, and dependent nodes show `upstream_source_invalid`.
- Inject a crash at every WAL step; test overlapping and non-overlapping external edits, renames of a canvas that is not open, cross-panel undo, Agent turn undo, Git locks and conflict markers, and version restore. Power-loss recovery never publishes half a batch of events. Test in an environment without system Git, verifying HEAD reference protection, expiry and manual purge, with all still-referenced media retained.
- Simulate an unknown paid response, restart recovery, late tasks, branch failure and cancellation, and confirm that nothing is submitted twice. Verify adopting and undoing a candidate take, reference counts and remaining days before reclamation.
- UI integration covers keyboard and IME, instant creation, dragging a prompt in, multi-select, focus in a narrow window, switching between the Inspector and the assistant, trash and version history, and events lagging their version. Generate the relevant snapshots in en and zh-CN, light and dark themes, at 1280 wide and 960×700.

Performance is measured as p95 in release builds: macOS on Apple Silicon with an SSD, Windows and Linux on CI reference machines, reported separately. Fixtures contain 5,000 files / 20 MiB of text, 5,000 symbols, and a stress group of 30,000 members.

| Budget | Verification method |
|---|---|
| Completion: 5k symbols <2 ms, 30k members ≤5 ms | Replay 1,000 Chinese, path, full-pinyin and initial-letter queries, at most 50 results each, including cursor parsing and ranking, with no I/O. |
| Hover and diagnostic queries <1 ms | The same fixture, one query. |
| Open a project with 5k files: first snapshot cold ≤1.5 s, warm ≤600 ms, resident increment ≤96 MiB | Record cold and warm separately, including Markdown and XML, without hashing or decoding media. After reading the manifest and finishing journal recovery, show an interactive shell within 100 ms. |
| Single-file incremental update ≤20 ms; 5k reverse fan-out ≤250 ms | The first is a file under 16 KiB affecting at most 50 nodes; the second is a full fan-out stress run. Record the number of cloned records, shared unchanged records and the effect on UI frames. |
| Single-node compile (facts cached) ≤5 ms | A node with 50 references and 16 slots. |
| Input echo ≤16.7 ms; small file to disk ≤50 ms | File under 16 KiB, timed from 300 ms after typing stops, including directory sync. With an injected 250 ms disk stall, input echo still completes within the next frame. |
| Repeated staleness queries read no media | Count bytes read, fact probes and frame decodes per file. Compare cold read speed of SHA-256 and BLAKE3 on 16 KiB and 1 GiB corpora. |
| DSL: one reference <2 µs; sparse 1 MiB text scan <0.8 ms | Criterion, over valid and erroneous samples; with doubled input densely filled with `@{`, record time and memory and check linearity. |

## Implementation plan

The baseline is `c90e88e`, with paths relative to the repository root. Tests marked new are created with their task. Each task edits only the files it lists; within a phase, tasks with different dependencies and no overlapping files can run in parallel. Old and new paths coexist until 5A, which switches over in one step and deletes the old code, so `cargo test --workspace` keeps passing after every merged task. Every dependency change touches `Cargo.lock`, so only tasks that list `Cargo.lock` may add or remove dependencies, and those tasks run serially along the dependency chain.

Difficulty: hard means cross-module, new public interfaces, concurrency or performance-critical work; the rest are simple. The see-Zn note in a task points to [the Zed reference implementation](#参考-zed-的实现); GPL/AGPL lines can inform the design only and must not be copied.

| Task | Difficulty and dependencies | File ownership and delivery | Independent verification |
|---|---|---|---|
| 0A LLM editing evaluation | Simple; none | Add a minimal `crates/project-model`, evaluation dependencies in `Cargo.lock`, `docs/migration/evals/project-model/{tasks.md,cases.json,fixtures/,sheets/,runs/,results.md,run.py}`, `crates/project-model/{tests/format_eval.rs,tests/evaluation/,tests/fixtures/evaluation/,examples/format_diagnostics.rs}`. Single-model evaluation with model runs separate from parsing and scoring; the scoring tests and repair diagnostics share the parser. | `cargo test -p project-model --test format_eval` reproduces `results.md` from the records; XML was settled from the complete first round (decision 14). |
| 1A Core formats | Hard; 0A | `Cargo.toml`, `Cargo.lock`, extending `crates/project-model/Cargo.toml` and `src/project_model.rs`, adding `src/schema.rs` and `src/contracts.rs`. Register core implementation dependencies (including `pinyin`, `deunicode`, `blake3`, `nucleo-matcher` and test dependencies). Strict manifest schema, creative defaults and paired models, fixed base variant, entity and node XML, output records, UUID v7 project IDs, semantic object ID transliteration, name and alias schema, and ASCII file names in every namespace. | Add `crates/project-model/tests/formats.rs` and manifest conformance fixture snapshots; `cargo test -p project-model --test formats`. |
| 1B DSL | Hard; 1A | Add `crates/project-model/src/syntax.rs`, `tests/reference_language.rs`, `tests/reference_examples.json`, `benches/references.rs`, `fuzz/Cargo.toml`, `fuzz/fuzz_targets/references.rs`; modify `src/project_model.rs` to wire them in. | `cargo test -p project-model --test reference_language`; `cargo bench -p project-model --bench references`; run `cargo fuzz run references` in the fuzz directory. |
| 1C Markdown source ranges | Hard; 1A (lockfile order) | `Cargo.toml`, `Cargo.lock`, `crates/text/Cargo.toml`, `crates/text/src/text.rs`, `crates/text/src/contracts.rs`, adding `crates/text/src/markdown.rs`. Use mdast positions from `markdown =1.0.0` and `yaml-rust2` to return front matter, heading anchors and scannable ranges. | `cargo test -p text`, covering front matter, anchors and code region skipping. |
| 2A Workspace transactions | Hard; none | `crates/workspace/src/{workspace,files,operations,contracts,watch,settings}.rs`, adding `crates/workspace/src/journal.rs` and `crates/workspace/tests/project_journal.rs`. Stable directory manifests, multi-file publication, revisions, recovery and fault injection. Provide checked reads and writes for project ID registration and local state. See Z7. | `cargo test -p workspace --test project_journal`, covering sync, restart and external replacement. |
| 2B Local Git | Hard; 2A, 1C | `Cargo.toml`, `Cargo.lock`, `crates/workspace/Cargo.toml`, `crates/workspace/src/{workspace,contracts,watch}.rs`, adding `crates/workspace/src/repository.rs` and `crates/workspace/tests/project_repository.rs`. Z11 only describes the differences from Zed. | `cargo test -p workspace --test project_repository`, running init, commit, index update, history, blob read and external lock tests on three platforms with no Git on PATH. |
| 2C Compilation, dependency graph and language service | Hard; 1B | `crates/project-model/src/{project_model,contracts}.rs`, adding `src/{compiler,graph,language}.rs`, `tests/compile_policy.rs`, `benches/semantic_snapshot.rs` and policy snapshots. Inherit creative defaults per field, determine the content language, the base variant alias and cross-source frame reference dependencies. See Z3, Z4, Z5, Z6. | `cargo test -p project-model --test compile_policy`; `cargo bench -p project-model --bench semantic_snapshot`. |
| 2D Media facts | Hard; none | `crates/media/src/{media,playback,contracts}.rs`, `crates/media/src/playback/{macos,windows,linux}.rs`, adding `crates/media/tests/semantic_media.rs`. | `cargo test -p media --test semantic_media`, with real fixtures and fake backends on each platform, covering VFR, edit lists, black frames and duplicate frames. |
| 2E Provider parameter schema and slot rendering | Hard; 2C | `crates/providers/src/{providers,contracts,media,builtin,template}.rs`, adding `crates/providers/tests/semantic_requests.rs`. The first full parameter schema covers built-in adapters; plugins declare models in their manifest, and undeclared models cannot generate. `model_catalog.json` is only a text-model catalog and does not change. | `cargo test -p providers --test semantic_requests`, verifying inheritance and override validation in the parameter schema, invalid default diagnostics and neutral fragment rendering. |
| 2F Canvas version 2 | Hard; none | `crates/canvas/src/{canvas,contracts,document,clipboard,session,structure,layout,query}.rs`, adding `crates/canvas/tests/semantic_canvas.rs`. Add version 2 documents, five node kinds and view patches alongside the legacy format; layout accepts externally supplied projection lines; the viewport moves to local project state. | `cargo test -p canvas --test semantic_canvas`. |
| 3A Project sessions, snapshots and transactions | Hard; 2B, 2C, 2F | `Cargo.lock`, `crates/app/Cargo.toml`, `crates/app/src/{app,contracts,runtime,project,project_checks,project_library,project_overview,watcher,documents,operations,save,canvas_slot,text_search}.rs`, `crates/app/src/adapters/{project_clone,project_export}.rs`, adding `crates/app/src/{semantic,project_transaction}.rs` and `crates/app/tests/semantic_transactions.rs`. Create the canonical manifest, register and restore projects by ID, and handle copies and relocation. Manage local state, cover fallback, snapshots, transactions, the undo stack and watcher echo suppression. See Z6, Z7, Z8. | `cargo test -p app --test semantic_transactions`: copy identity and lease, manifest field revisions, external edits, event versions and journal replay. |
| 3B Version history and trash | Hard; 3A | `crates/app/src/{app,contracts}.rs`, adding `crates/app/src/{project_history,project_trash}.rs` and `crates/app/tests/semantic_history.rs`. The four automatic triggers from decision 10, manual checkpoints, history, restore, and moving entries into the trash and purging them. | `cargo test -p app --test semantic_history`: the four automatic triggers commit only a dirty worktree, idle timing and a cascade checks only once, manifest cover and HEAD reference protection, expiry, manual purge, and retrieving media from the trash on restore. |
| 3C Generation wiring | Hard; 3B, 2D, 2E | `crates/app/src/{contracts,canvas_run,media_generation,tasks,asset_library,platform_entry}.rs`, `crates/app/src/adapters/{media_checkpoint,media_provider_plugin,task_checkpoint_sink}.rs`, adding `crates/app/tests/semantic_generation.rs`. Media fact collection, compilation, quote, both cascades, candidate takes and adoption, and task record validation by project ID. | `cargo test -p app --test semantic_generation`: fake provider, take ownership, both cascades, when candidate takes arrive, and no duplicate submissions. |
| 3D Agent wiring | Hard; 3C | `crates/app/src/{adapters,agent_queries,contracts}.rs`, `crates/app/src/adapters/{execution_host,tool_provider,canvas_tools,session_store,attachment_store}.rs`, adding `crates/app/src/adapters/semantic_tools.rs`; `crates/agent/src/{contracts,turn,context,attachments,execution,patch}.rs`; adding `crates/app/tests/semantic_agent.rs`. | `cargo test -p app --test semantic_agent`: raw byte preservation, revision conflicts, protected paths and manifest fields, turn undo, project description context, data cards and tool returns; replay recorded cross-file edits (add a node that references an entity, copy a node, fix references after changing the root ID by hand) and check the diagnostics in the same turn. |
| 4A Workspace shell, Library and entity Inspector | Hard; 3A | `crates/ui/src/workspace.rs`, `crates/ui/src/workspace/{workspace,file_tree}.rs`, `crates/ui/src/home/{home,new_project,projects}.rs`, `crates/ui/src/state/app_state.rs`, `crates/ui/src/shell/{root,menu_and_window,command_palette}.rs`, adding `crates/ui/src/workspace/{semantic_library,semantic_inspector}.rs` and `crates/ui/tests/semantic_workspace.rs`. `crates/ui/locales/{workspace,home,projects,file_tree}.yml`. Creation form, home cover and description, duplicate ID handling, local UI state, fixed base variant tabs, name and alias editing, and ID paths in the file tree. See Z9, Z10. | `cargo test -p ui --test semantic_workspace`: project creation presets and validation, home cover fallback, tab width memory, 960×700 collapse, keyboard paths. |
| 4B Reference editor | Hard; 3D | `library/rich-text/src/{contracts,editor,document}.rs`, `crates/ui/src/{design,document}.rs`, `crates/ui/src/document/panel.rs`, `crates/ui/src/agent/{composer,transcript}.rs`, `docs/design/COMPONENTS.md`, `crates/ui/locales/{document,agent,agent_transcript}.yml`, adding `crates/ui/src/design/mention_picker.rs`, `crates/ui/locales/semantic_diagnostics.yml` (all `project_model.*` diagnostic strings) and `crates/ui/tests/semantic_mentions.rs`. Shared atomic source decorations, name-first completion, source toggle, clipboard and find/replace, accessibility labels and read-only transcript presentation. See Z1, Z2. | `cargo test -p ui --test semantic_mentions` and `cargo test -p rich-text`: keyboard navigation and atomic deletion, partial selection, IME, clipboard round trip, find/replace protection, source toggle, accessibility names and per-key render budget. |
| 4C Canvas and generation cards | Hard; 4A, 4B, 3C | `crates/ui/src/canvas.rs`, `crates/ui/src/canvas/{panel,projection,nodes,node_card}.rs`, `crates/ui/src/canvas/nodes/{basic,generation,media_nodes,scene_nodes,truman_map}.rs`, `crates/ui/src/workspace/semantic_inspector.rs` (generation node form), `crates/ui/locales/{canvas,canvas_nodes,scene}.yml`, adding `crates/ui/src/canvas/nodes/semantic.rs` and `crates/ui/tests/semantic_canvas.rs`. | `cargo test -p ui --test semantic_canvas`: projection lines, role selection, rejection of cross-project reference cards, duplicate mounts, status badges, candidate bar, run bar and the image-gen Inspector scene tool. |
| 4D Version history and trash UI | Simple; 4A, 3B | `crates/ui/src/workspace.rs`, `crates/ui/src/workspace/workspace.rs`, adding `crates/ui/src/workspace/{project_history,project_trash}.rs`, `crates/ui/locales/project_history.yml` and `crates/ui/tests/semantic_history_ui.rs`. History collapses consecutive automatic checkpoints by default. No file overlap with 4C, so the tasks can run in parallel. | `cargo test -p ui --test semantic_history_ui`. |
| 4E UI snapshots | Simple; 4C, 4D, 4F | `crates/ui/examples/ui_snapshot.rs`. Each UI task carries its own localization keys: each task edits only the `crates/ui/locales/*.yml` files listed above, so the `i18n` test passes on merge; legacy string keys are found in `resources/i18n/`. | `cargo test -p ui --test style_hygiene --test i18n`; generate snapshots of the workspace, B2, Inspector, Library, version history and trash per the UI guide. |
| 4F Legacy project AI migration guide | Hard; 3B, 3D, 4A | Add `resources/skills/project-migration/SKILL.md`, `crates/app/tests/project_migration.rs` and `crates/app/tests/fixtures/project_migration/`; modify `crates/app/src/{project,project_checks,project_library,contracts}.rs`, `crates/app/src/adapters/{execution_host,tool_provider}.rs`, `crates/ui/src/home/{home,new_project,projects}.rs` and `crates/ui/locales/{home,projects}.yml`. Wire the legacy format error dialog, Agent authorization and migration result confirmation, reusing the import and adoption transactions. | `cargo test -p app --test project_migration`: replay a migration, check the new project diagnostics, media and Git checkpoints, and assert zero writes across the whole legacy directory tree. |
| 5A Cutover and deletion | Hard; all (including 4F) | Enable the new format and delete the legacy paths listed in the next section and the open-in-place cases. Per decision 2, rewrite Data compatibility and Required coverage in `crates/AGENTS.md`, `docs/migration/AGENTS.md` and the module compatibility and acceptance rules it links: refuse to open a legacy project in place and use the built-in guide for read-only AI migration. | `cargo test --workspace`; zero writes when a legacy project is refused, and the recorded guide cases pass. |

Every task runs the repository's `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- --deny warnings` and its own tests; 5A runs `cargo test --workspace` last. Check free disk space before building, and clean build output per the workspace rules after verification.

### Legacy paths deleted at cutover

- In `crates/canvas/src/document.rs`, the unversioned legacy format acceptance and lenient parsing `parse_legacy_json`; the local undo and redo stacks in `session.rs`; the `canvasGroup` type written by `structure.rs`; the rewriting of `referenceOrder`, `promptModel` and `mediaTask` and the node asset directory moves in `clipboard.rs`; canvas connection storage, `Connect`-style commands and connection queries; serialization rules for JavaScript number compatibility.
- The canvas node types `remote-textNode` (used for both text and generation), `remote-llmNode`, `remote-imageGenerationNode`, `remote-videoGenerationNode`, `remote-audioGenerationNode`, `remote-imageNode`, `remote-videoNode` and `remote-audioNode`, plus `classify_node` in `crates/ui/src/canvas/nodes.rs`, which guesses the type from a string. `remote-frameAnalysisNode` is no longer a canvas node; shot analysis stays in the media tools. `remote-trumanMap` is replaced by the `trumanmap` node and the `scenes/` path.
- `text_request`, `media_request`, `pending_media_task` and the `resume_pending_node_tasks` restored when a canvas opens in `crates/app/src/canvas_run.rs`, plus the branch that infers generation inputs from port values. Code in `platform_entry.rs`, `asset_library.rs` and `agent_queries.rs` that creates, parses or injects the canvas node `textSnapshot`, `textPath`, `outputs` and the node-private `assets/<node-id>/`.
- The global `MEDIA_TASKS_V2_DIR`, `legacy_task_paths`, `adapt_legacy_v1_record` and `extract_legacy_provider_and_model` in `crates/app/src/media_generation.rs` and `adapters/media_provider_plugin.rs`; the legacy blob recovery path in `adapters/media_checkpoint.rs`. The per-canvas `undo` and `redo` in `crates/app/src/save.rs`. The read-only fallback for legacy project session files.
- Drafts, promotion, cross-project draft downgrade, draft reference diagnostics and `PromoteDraft` do not enter the new schema. Canvas `ref` does not store `cachedPath` or `rootKind`.
