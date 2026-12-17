# `project-model`

> Priority: P0　Owning agent: unassigned　Type: business crate　Location: `crates/project-model/`

## Decision summary

This section collects the key decisions; no item currently awaits sign-off. The sections below are the specifications for these decisions.

### Key decisions

| # | Decision | Rationale |
|---|---|---|
| 1 | The project root is a Git repository, and text files are the only source of truth. Entities and generation nodes use XML, one object per file; scripts, storyboards and lore use Markdown with YAML front matter; canvas JSON stores only the view. | Agents can edit these files directly, and can diff and restore them. The canvas is only a view and no longer carries data. |
| 2 | Owner decision (Q5): refuse to open legacy projects and legacy canvases in place; the app does not run legacy-format converters. Users can bring migratable content into a new project through the [AI migration guide](#ai-migration-of-legacy-projects) shipped with the app; the source stays read-only. | The model interprets legacy files; the app maintains authorization and write boundaries. |
| 3 | No drafts. A new object is written to its file immediately; text fields flush to disk after about 300 ms of idle time or on blur, while the UI updates memory first. | The atomic write of one small file completes in the background; the budget is in [Acceptance and testing](#acceptance-and-testing). |
| 4 | One undo stack per project. One user gesture is one step; all file writes within one agent turn merge into one step. Multi-file commits go through the `.openflow/journal/` write-ahead journal. Changes from external editors, shells and Git do not enter the stack. | Canvas, docs and XML undo behave the same. External changes cannot be reliably reversed, so they do not enter the stack. |
| 5 | A reference is a small DSL: `@{root/member#selector}`. `/` addresses only members declared in the file, and `#` is used only for built-in selectors. The grammar is LL(1), single-pass, with no backtracking. The AST is small and carries spans. The language service runs in-process and does not start an LSP process. | Accuracy and parse speed come first. Completion, hover and rename all need the span of every segment. |
| 6 | The same reference compiles per occurrence site. The pure function `reference_effect` decides the output text, the bound slot and the fallback. The policy table is the spec, tested with `insta` snapshots. | Meets the requirement for context-dependent compilation; previews and actual requests come from the same place. |
| 7 | Agents edit files directly with existing file tools. The app never rewrites the bytes an agent just wrote. After a write, diagnostics return in the same turn: line and column, a stable code and fix suggestions. The only new tools are `semantic_query` and `semantic_rename`. | String-replacement edits require the on-disk content to match what the agent read. |
| 8 | Machine state does not go into files the LLM edits. Input digests, take IDs, candidate takes and task records live in `.openflow/tasks/`; the Git-tracked `results/` holds only adopted results. | Avoids the LLM corrupting or copying hashes, and avoids a copied node also claiming the source node's output. |
| 9 | Deciding staleness extracts no frames and re-reads no media. Source-file BLAKE3 hashes are cached by `(path, size, mtime)`; fingerprints combine per member as a Merkle tree. | Changing a digest or an unrelated variant does not make downstream stale, and the check does zero decoding. |
| 10 | Git uses in-process `gix`, so users need not install Git. Owner decision (Q2): when the worktree has changes, create checkpoints automatically before the first write of each agent turn, when the project closes, after 5 minutes of idle, and before starting a cascade run. Users can also create them manually. Version restore is one undoable project transaction, not a reset or checkout. | No external runtime dependency. Undo handles fine-grained in-session operations; Git handles durable history across sessions. |
| 11 | Replaced or removed media moves into `.openflow/trash/` and is kept for 7 days; expired items are purged when a project opens and closes. A file still referenced by any symbol, canvas or the current HEAD never enters the trash. | Binaries do not go into Git and need a separate safety net. |
| 12 | The canvas has a `layout` map for generation cards plus three free-form node kinds, `media`, `note` and `previz`, and stores no edges. Every line on the canvas is a projection of a semantic dependency; dragging a line writes `<inputs>`. | No more "visual lines" and "data lines" that look the same but mean different things. |
| 13 | Entities are created and edited beside the canvas. The left "Library" tab creates new objects quickly; the right "Inspector／assistant" tab keeps editing docked; dropping onto the canvas creates a generation node bound to the object. Creation plus layout counts as one undo step. | No modal covers the canvas, and it stays usable at 960×700. |
| 14 | Owner decision (Q1): entities and generation nodes use XML. Markdown + YAML is used for semantic docs such as scripts. | In the [first evaluation round](../../migration/evals/project-model/results.md) the three formats tied on accuracy; the rule keeps XML, and XML patches are smaller. |
| 15 | Openflow is Apache-2.0. The editor, completion, diagnostics, indexing, watching, undo and panels follow Zed `f15d484` ([comparison table](#zed-reference-implementation)). Zed's related crates are almost all GPL-3.0, so only the design is borrowed and the implementation is our own; fuzzy matching depends directly on `nucleo-matcher` (MPL-2.0), which Zed also uses. | The same GPUI stack and the same problems already have mature answers; the license limits what can be copied. |
| 16 | Owner decision (Q4): cross-project paste supports plain text and media files. Pasting a `ref` chip warns that the reference resolves only within its source project, and refuses the paste. | Addresses depend on the symbols of the source project. |
| 18 | Each project root has a single `openflow.toml` holding a stable project ID, metadata and creative defaults; local UI state within the project is stored in `.openflow/state.json`. | Moving a project keeps its identity, and everyday navigation and viewport changes produce no Git diff. |
| 19 | Owner decision (Q3): the first batch of complete parameter schemas covers the models of built-in adapters. Models without a declared schema cannot generate, and the UI shows 「参数规格不可用」(parameter spec unavailable). | Build requests against verifiable model contracts. |
| 20 | Owner decision: each entity has exactly one base variant with `id="default"`. A bare reference is equivalent to an explicit reference to the base variant. There is no 「设为默认」(set as default). | Reference identity is fixed; adding or removing alternate variants does not change existing dependencies; swapping IDs would rewrite references across the whole project. |
| 21 | Owner decision: video outputs, an entity's video media and raw video paths all support `#first` and `#last`, including structural inputs. | Selectors use the same displayed-frame semantics across sources. |
| 22 | Objects are identified by an ASCII `id` and displayed by a `name` in the project's content language. Aliases are added to the lookup index only. | File paths stay stable across platforms, and prompts do not change when search aliases change. |
| 23 | When converting a name to an ID, Han characters become pinyin and other scripts are transliterated to ASCII; when no valid word remains, a category prefix and a short random ID are generated. | Creation stays uninterrupted, and common names still produce readable addresses. |
| 24 | A reference chip is deleted with one key press, and a partial selection expands to the whole reference. | Every visible chip maps to one undo action, which avoids deleting half of the source. |
| 25 | The editor shows names by default and offers a separate 「显示源码」(show source) toggle. | Users can inspect or edit the exact address while keeping the same edit buffer. |
| 26 | The clipboard exposes name text; the private format keeps the source and the source project ID. | Readable when pasted into other apps, and references survive pasting within the same project. |
| 27 | Find matches display names by default and can switch to source; text replacement skips reference spans. | Users can find the text they see and the exact address, and replacement never breaks references. |
| 28 | The manifest's model-defaults table is named `[model_defaults]`. | The name states its purpose, so it is distinguishable at a glance beside `[creative_defaults]`. |
| 29 | XML attribute names are always lowercase with hyphens; creative overrides in `params` are written as `aspect-ratio`, `resolution`, `fps` and `language`, and parameter schemas declare keys with the same spelling. | One spelling convention per file kind, so the LLM need not guess between underscore and hyphen. |
| 30 | Project directories the app creates, clone targets and suggested project-package filenames use a short ASCII name generated from the name (same transliteration rule, with a suffix on conflict in the same directory); the UUID identifies the project only in the manifest. | Readable in Finder, terminals and Git, while still avoiding Unicode filename normalization differences. |
| 31 | Owner decision (Q7): MPL-2.0 crates (such as `nucleo-matcher`) may be added as unmodified crates.io dependencies; MPL code is not copied or adapted into Openflow files, and the crates are listed in third-party notices. The rule is in [`MIGRATION_PLAN.md` §3](../../migration/MIGRATION_PLAN.md#33-reference-projects-for-in-house-controls). | MPL-2.0 is file-level weak copyleft; unmodified dependencies do not affect the license of Openflow's own files. |

## Responsibilities

- Define the project manifest, entity and generation-node XML, semantic Markdown, output records, the canvas view protocol and the reference DSL, and provide incremental symbol, reference and diagnostic indexes.
- Compile prompts by reference position and model capability, producing platform-independent slots, media-facts requirements and input fingerprints.
- Plan renames and generation dependencies. File transactions, views, history and runs are coordinated by `app`.

## master reference

| Path and entry points | Behavior kept | Data path replaced |
|---|---|---|
| `packages/nodes/textNode/src/index.vue`, `generateText`, `textPath` | Editing Markdown, streaming generation | Replaced by Markdown docs and text-gen nodes; the canvas text snapshot and the `assets/<node-id>/content.md` convention are removed. |
| `apps/server/src/utils/media/tasks.ts`, `start`, `status`, `cancel`, `wait` | Querying, cancelling and resuming paid tasks | Replaced by in-project task records and explicit adoption. |
| `apps/server/src/agent/mentionSources.ts`, `queryMentionNodes`, `createCanvasMention` | Searching, previewing and referencing project assets | Replaced by project symbols and media references. |

Legacy projects are rejected at registration, before any write. Redacted legacy samples are used for rejection tests, behavior comparison and AI migration replay.

## Boundaries

`project-model` handles pure data only and does no I/O. Project editing, unified undo, task scheduling, snapshots and agent wiring belong to `app`. File authorization, directory leases, revisions, journaled publishing, Git operations and watching belong to `workspace`. Markdown source location belongs to `text`, media facts and extraction to `media`, and model parameter rules and request rendering to `providers`. `canvas` manages view documents and layout commands; `ui` edits and presents through `AppHandle`.

## Allowed dependencies

Internal dependencies are only `types` and `logging`. Business crates exchange values through `app`. Versions and licenses in the table below were checked on 2026-12-10; re-check against `MIGRATION_PLAN.md` §3 before adding a dependency.

| Purpose | Choice |
|---|---|
| XML | Use `roxmltree 0.21.2` already in the lock file, with position information enabled and DTD disabled. Canonical output is a small amount of hand-written code; the structure is fixed, so `quick-xml` is not added. [Version](https://docs.rs/crate/roxmltree/0.21.2) |
| Markdown lexing (only `text`) | Reuse `markdown =1.0.0` (markdown-rs) already pinned by `rich-text`, build with the same GFM plus front matter as the editor, and read an mdast with source positions, so the editor and the index agree on the same text. Read front matter source through the positioned events of `yaml-rust2 0.13.2`, accepting only a restricted YAML subset. [Release and maintenance](https://docs.rs/crate/yaml-rust2/0.13.2) |
| Manifest and index | Reuse Serde and TOML already in the workspace. Snapshots hold shared records in bucketed copy-on-write maps; adjust once performance acceptance results are in. |
| Fuzzy matching | `nucleo-matcher 0.3.1`, MPL-2.0, the published crate used by Zed and Helix; per decision 31 it is added as an unmodified dependency and listed in third-party notices (see [Z3](#zed-reference-implementation)). [Version](https://docs.rs/crate/nucleo-matcher/0.3.1) |
| Other text transliteration | `deunicode 1.6.2`, BSD-3-Clause, pure Rust. Checked on 2026-12-11: upstream is not archived, about 95 stars, last push 2025-04-27. Re-check maintenance status before locking the dependency in 1A, and use the same transliteration fixture on all three platforms. [Repository](https://github.com/kornelski/deunicode) · [License and version](https://docs.rs/crate/deunicode/1.6.2/source/Cargo.toml) |
| Pinyin | Pin `pinyin 0.11.0`, MIT licensed, no runtime dependencies. Enable the toneless readings and heteronym features. [Release notes](https://docs.rs/crate/pinyin/0.11.0) · [License](https://docs.rs/crate/pinyin/0.11.0/source/Cargo.toml) |
| Fingerprint | Use the official `blake3` under the Apache-2.0 license. The SHA-256 already in the lock file is left for external protocols; for cold reads of large media inside a project, BLAKE3's SIMD streaming hash is faster. Before adding it, compare throughput and CPU on the same set of cold-read and hot-read samples. [Implementation and license](https://github.com/BLAKE3-team/BLAKE3) |
| Git (only `workspace`) | In-process `gix 0.91.0`, MIT or Apache-2.0, an actively maintained cross-platform Rust implementation. Enable only the features needed for local objects, references and indexes; disable system Git config discovery, hooks, external filters and network transport. The system Git CLI is more mature but needs an extra executable and must handle install discovery, subprocesses and environment variables on Windows; the in-process implementation also works on machines without Git. Before locking the version, verify local transactions in a Git-free environment on all three platforms, and check the license, MSRV and security advisories. [Repository and license](https://github.com/GitoxideLabs/gitoxide) · [Feature scope](https://github.com/GitoxideLabs/gitoxide/blob/main/crate-status.md) |
| Testing | Reuse `insta`, `criterion` and `proptest` already in the lock file, plus a `cargo-fuzz` entry point. |

## Design

### Zed reference implementation

Openflow and Zed use the same GPUI stack and solve the same problems. The table below maps this design's subsystems to Zed's crates, modules and main types, for reference during implementation. Versions checked: `zed-industries/zed` at `f15d484002262ecfe82c9c801a99a37d0dd0abd4` (2026-12-10) and the `zed-industries/gpui` it pins, `72729192efec27c9f1072f5fba3c272dc38ee2fa`. Licenses are determined from each crate's `Cargo.toml` and `LICENSE-*` at that version.

Openflow is Apache-2.0. GPL and AGPL code is for design reference only; type definitions and tests must also be written by us. When copying or adapting Apache-2.0 or MIT code, follow "Copied upstream code" in `crates/AGENTS.md`: keep the upstream license and copyright notices and the accompanying NOTICE, and record the upstream path, version and `verbatim` or `adapted`. When a published crate Zed uses meets the need and its license allows it, depend on it directly instead of rewriting it.

| # | Subsystem | Zed counterpart (crate · module · main types) | License | Adopted or different |
|---|---|---|---|---|
| Z1 | `@` reference selector and completion menu | `agent_ui` · `completion_provider.rs` · `PromptCompletionProvider` (implements `editor::CompletionProvider`), `mention_set.rs` · `MentionSet`; `acp_thread` · `mention.rs` · `MentionUri`; `editor` · `code_context_menus.rs` · `CompletionsMenu` | Design reference only (GPL/AGPL): all GPL-3.0-or-later | Adopted: re-filter the already-fetched candidates on every keystroke instead of re-querying; show a preview beside the menu; insert one mention that can be moved and deleted as a whole. Different: Zed stores mention identity outside the editor, in `MentionSet`; an Openflow mention is the `@{…}` text in the source itself, because files are edited directly by the LLM and external tools and cannot rely on hidden state. |
| Z2 | Display of reference chips and anchor labels | `editor` · `display_map/crease_map.rs` · `Crease`, `CreaseMap`; `display_map/fold_map.rs` · `FoldPlaceholder`; `display_map/inlay_map.rs` · `InlayMap` | Design reference only (GPL/AGPL) | Adopted the crease idea: the source text is unchanged, and the display layer folds a span into custom rendering; the cursor skips a chip as a whole, backspace deletes it as a whole, and copying yields the source text. Heading anchors `{#id}` are likewise shown as read-only labels via crease. Openflow needs no inlay (displaying content that is not in the source text). |
| Z3 | Fuzzy matching | `fuzzy` · `strings.rs` · `match_strings`, `StringMatchCandidate`, `char_bag.rs` · `CharBag`; `fuzzy_nucleo`, wrapping the published `nucleo-matcher 0.3` | `fuzzy` and `fuzzy_nucleo` are design reference only (GPL/AGPL); `nucleo-matcher 0.3.1` is MPL-2.0 and usable as an unmodified dependency | Adopted: depend directly on `nucleo-matcher 0.3.1` for the fuzzy tier instead of writing a matcher. `SearchForms` precomputes the normalized name, aliases, ID and detail text, every pinyin reading form with its initials and syllable boundaries, and an ASCII presence bitmask; one pass assigns every candidate its best tier score. Fuzzy matches are the sixth tier, below direct name, alias, ID, pinyin and substring matches and above detail-text matches. |
| Z4 | Diagnostic storage and display | `language` · `diagnostic_set.rs` · `DiagnosticSet`, `DiagnosticEntry`, `DiagnosticGroup`, `Summary`; the `diagnostics` crate's project diagnostics view | Design reference only (GPL/AGPL) | Adopted: diagnostics per file are stored sorted by span; one primary diagnostic with several related locations forms a group (for example `ref.root_ambiguous` with candidate files); counts are precomputed by severity for the status bar. Different: Zed uses anchors that move with edits; Openflow uses UTF-8 byte spans plus a file revision, because a file may be replaced wholesale by an external process, and diagnostics are recomputed when the revision changes. |
| Z5 | LSP-shaped language service API | `project` · `lsp_store.rs` · `LspStore`; the `lsp` crate, using the published `lsp-types` | `project` and `lsp` are design reference only (GPL/AGPL); `lsp-types` is MIT and already in the lock file (0.97.0) | The in-process API uses its own types (UTF-8 byte spans, no JSON-RPC); a later `openflow-lsp` adapter uses `lsp-types` for conversion and does not bring it into the core. |
| Z6 | Project index and immutable snapshots | `worktree` · `worktree.rs` · `LocalWorktree`, `Snapshot`, `LocalSnapshot`, `BackgroundScanner`, `UpdatedEntriesSet`; `sum_tree` (gpui repo) · `SumTree` | `worktree` is design reference only (GPL/AGPL); `sum_tree` can be copied/adapted (Apache-2.0) | Adopted: a background scanner maintains snapshots, events carry the set of changed paths, the UI holds cheap clones of an immutable snapshot, and rendering takes no locks. Snapshot structural sharing starts with bucketed copy-on-write maps; if the 5k and 30k incremental budgets are not met, then introduce or adapt `sum_tree`. |
| Z7 | File watching | `fs` · `fs.rs` · `Fs`, `Watcher`, `PathEvent`, `RealFs`, `FakeFs`; `worktree` · `BackgroundScanner::process_events` | Design reference only (GPL/AGPL) | Adopted: events are hints only; always re-read bytes to verify the revision; rescan everything on overflow or when the location cannot be determined (`workspace` already has `RescanRequired`); tests use a fake file system with injectable events. Different: keep `workspace`'s existing watcher implementation and `notify 9.0.0` from the lock file. |
| Z8 | Undo and transactions | `text` · `text.rs` · `History`, `Transaction`, `HistoryEntry` (`group_interval` 300 ms), `undo_map.rs` · `UndoMap`; `multi_buffer` · `transaction.rs` · cross-buffer `History` | Design reference only (GPL/AGPL) | Adopted: consecutive edits merge into one step at a 300 ms interval (matching this design's flush interval); one transaction can span multiple buffers, matching this design's cross-file transactions. Different: Zed implements undo in any order with CRDT operation counts; Openflow files may be rewritten wholesale by external processes, so a CRDT cannot be maintained; patches carry the expected original text, and a conflicting step is not executed at all. |
| Z9 | Docks and panels | `workspace` · `dock.rs` · `Dock`, `DockPosition`, `Panel`, `PanelHandle`, `PanelSizeState`, `PanelButtons` | Design reference only (GPL/AGPL) | Adopted: each panel remembers its own size (matching the independent width of the Library tab); several panels share one dock position and switch by button or tab (matching the right column's Inspector／assistant). Different: reuse Openflow's existing `AppSplit` and `fit_side_panels` instead of Zed's dock. |
| Z10 | Search list | `picker` · `picker.rs` · `Picker`, `PickerDelegate` | Design reference only (GPL/AGPL) | Adopted the delegate split: matching logic is separate from list rendering, and the list renders only visible items. Used for Library search and the relink candidate list. |
| Z11 | Git | `git` · `repository.rs` · `GitRepository` (system Git CLI and `git2`) | Design reference only (GPL/AGPL) | Different: Openflow uses in-process `gix` and does not depend on system Git, see [Allowed dependencies](#allowed-dependencies). |
| Z12 | GPUI and general utilities | `gpui` (gpui repo); `util`, `collections` | Can be copied/adapted (Apache-2.0) | Openflow uses the `gpui-kit 0.12` release. The standard library and existing dependencies already cover the general functionality needed, so these crates are not copied for now. |

### Project directories and the manifest

```text
.git/
.gitignore
openflow.toml
entities/**/<id>.xml
nodes/**/<id>.xml
docs/**/<id>.md
results/<node-id>.json           Media output
results/<node-id>.md             Text output
canvases/**/<id>.json
scenes/<scene-id>/scene.json     Previz scene; the format is owned by the previz module
media/imports/
media/outputs/
.agent/                          Project instructions and skills, tracked by Git
.openflow/state.json
.openflow/cache/
.openflow/tasks/
.openflow/sessions/
.openflow/attachments/
.openflow/journal/
.openflow/trash/
.openflow/scratch/<session>/nodes/
.openflow/scratch/<session>/results/
```

A new project can be created only in an authorized empty directory. The application creates the fixed directories, the Git repository and the initial commit, and registers the project only after all of them succeed. Creation is recorded in phases: a failure can be retried, or only the content this creation produced whose file identity is unchanged is cleaned up; unfamiliar content in the directory is kept and reported. Opening an existing directory requires a valid manifest and a repository at the same root; legacy formats, bare repositories, external Git directories and linked Git worktrees are rejected. Entity, generation node, doc and canvas directories all allow recursive subdirectories. Object files the application creates are named by ID. Changing a display name writes only the definition field; a transaction that changes an ID also renames the file and every use. Moving files by hand or changing a file name externally does not affect the ID inside the file.

#### `openflow.toml`

A project created by the application has exactly one `openflow.toml` at its root; it is both the project marker and the only source of project metadata. Opening validates the root file and the Git repository in the same directory; a file of the same name in a subdirectory does not take part in project discovery. Below is the canonical example containing every key.

```toml
schema_version = 2
id = "01a25f49-c5c0-7012-8b56-4f90d9b941a2"
name = "客栈"
aliases = ["The Inn"]
description = "一段发生在雨夜客栈的故事。"
cover = "media/imports/cover.png"
created_at = "2026-12-10T09:30:00Z"
created_with = "0.1.0"

[creative_defaults]
aspect_ratio = "16:9"
resolution = "1080p"
fps = 24
language = "zh-CN"

[model_defaults]
text_provider = "studio"
text_model = "script-preview"
image_provider = "studio"
image_model = "poster-preview"
video_provider = "studio"
video_model = "video-preview"
audio_provider = "studio"
audio_model = "voice-preview"
```

New files use the key order below, LF line endings and one trailing newline. Interactive changes replace only the target field. In the table, "User, Agent" means the user edits the field through project properties, and an Agent may also modify it inside the managed-file write queue; "Application" means neither the user nor an Agent has write permission for that field.

| Key | Type and constraints | Required | New-project default | Writer |
|---|---|---|---|---|
| `schema_version` | Integer, currently `2` | Yes | `2` | Application |
| `id` | Lowercase, hyphenated UUID v7 | Yes | Generated at creation | Application |
| `name` | Non-empty string, in the project content language | Yes | Filled in by the user | User, Agent |
| `aliases` | String array, see [Object identity and display names](#object-identity-and-display-name) | No | Omitted | User, Agent |
| `description` | UTF-8 string | No | Omitted | User, Agent |
| `cover` | Project-relative image path, limited to `media/imports/` or `media/outputs/` | No | Omitted; the home page generates a cover from the project ID | User, Agent |
| `created_at` | String, RFC 3339; the application writes UTC `Z` | Yes | Creation time | Application |
| `created_with` | String, application version at creation | Yes | Current application version | Application |
| `creative_defaults` | Table containing the four keys below | Yes | Prefilled by the creation form | User, Agent |
| `creative_defaults.aspect_ratio` | String, two positive integers separated by `:` | Yes | `"16:9"` | User, Agent |
| `creative_defaults.resolution` | String, short-side pixel tier, a positive integer plus `p`, such as `"1080p"` | Yes | `"1080p"` | User, Agent |
| `creative_defaults.fps` | Positive integer, frames per second | Yes | `24` | User, Agent |
| `creative_defaults.language` | String, BCP 47 content language tag, such as `"zh-CN"` | Yes | The creation form prefills the current interface language; editable | User, Agent |
| `model_defaults` | Table of model defaults, containing zero or more provider and model pairs | No | Omitted | User, Agent |
| `model_defaults.text_provider` | Non-empty string, text provider ID | Paired | Omitted | User, Agent |
| `model_defaults.text_model` | Non-empty string, text model ID | Paired | Omitted | User, Agent |
| `model_defaults.image_provider` | Non-empty string, image provider ID | Paired | Omitted | User, Agent |
| `model_defaults.image_model` | Non-empty string, image model ID | Paired | Omitted | User, Agent |
| `model_defaults.video_provider` | Non-empty string, video provider ID | Paired | Omitted | User, Agent |
| `model_defaults.video_model` | Non-empty string, video model ID | Paired | Omitted | User, Agent |
| `model_defaults.audio_provider` | Non-empty string, audio provider ID | Paired | Omitted | User, Agent |
| `model_defaults.audio_model` | Non-empty string, audio model ID | Paired | Omitted | User, Agent |

**Validation.** Unknown keys, unknown versions, duplicate keys, wrong types, missing required keys and incomplete model pairs are rejected. A diagnostic returns the path, line and column, UTF-8 byte range, stable code and an actionable correction. An unknown key points at the key, an invalid value at the value, a missing half of a pair at the other half that exists, and a missing required key at the insertion point in its table. An invalid manifest is neither registered nor used to start generation; an open project can be displayed with its last valid metadata while the original text and diagnostics are kept. Compatibility depends only on `schema_version`; `created_at` and `created_with` are for display only. Version 2 manifests, canvases and output records are upgraded together. Credentials, endpoints and user settings do not go into the manifest.

**Identity and copies.** The recent project registry, local project state and task records are joined by `id`; the authorized directory in a registration is used only for location and leases. The application assigns an ID once at creation, and a retry after failure reuses that assignment. Equivalent paths to the same directory are merged by file-system identity. When opening, if the same ID is already registered at another path, both locations are shown and 「作为副本打开」 (Open as a copy) is offered. After confirmation the new directory's edit lease is taken and the manifest and directory version are revalidated. If the copy contains an unfinished WAL, recovery must be completed in the original project before copying; a copy never replays the original project's transactions. Otherwise the manifest ID for that directory is replaced at the expected revision and the directory is then registered under the new ID; the original registration and directory are kept and other metadata carries over. Local state for the new ID starts from defaults. Copied old tasks may remain on disk; they are not restored, adopted or submitted further. If the original path is no longer available, the user can explicitly choose 「重新定位原项目」 (Relocate the original project), which updates the original registration after checking the ID and keeps the identity. Cancelling writes to no directory. History restoration and Agent edits keep `id` and the creation-source fields; when external tampering with identity is detected, writes under the original session stop and `manifest.identity_changed` is returned.

**Local state.** The application atomically writes the ignored `.openflow/state.json` through `workspace`. It records the current `project_id`, the last opened canvas, each canvas's viewport, panel widths and current tabs, open doc tabs, each editor's source mode, and local trash and evaluation settings. When the file is missing, corrupted or its ID does not match, the project opens from default state; a corrupted file is kept and reported. Changes to viewport, panel state and related settings do not trigger project undo, a Git checkpoint or a semantic index refresh. Trash files and task records remain in their own directories.

The complete initial `.gitignore` is below. The extension patterns match case with character groups because Git on Linux is case-sensitive by default:

```gitignore
/media/
/.openflow/
*.[pP][nN][gG]
*.[jJ][pP][gG]
*.[jJ][pP][eE][gG]
*.[gG][iI][fF]
*.[wW][eE][bB][pP]
*.[bB][mM][pP]
*.[tT][iI][fF]
*.[tT][iI][fF][fF]
*.[aA][vV][iI][fF]
*.[hH][eE][iI][cC]
*.[hH][eE][iI][fF]
*.[iI][cC][oO]
*.[sS][vV][gG]
*.[eE][xX][rR]
*.[mM][pP]4
*.[mM]4[vV]
*.[mM][oO][vV]
*.[wW][eE][bB][mM]
*.[mM][kK][vV]
*.[aA][vV][iI]
*.[mM][pP][eE][gG]
*.[mM][pP][gG]
*.[wW][mM][vV]
*.[fF][lL][vV]
*.[mM]2[tT][sS]
*.[mM][tT][sS]
*.3[gG][pP]
*.[wW][aA][vV]
*.[mM][pP]3
*.[mM]4[aA]
*.[aA][aA][cC]
*.[fF][lL][aA][cC]
*.[oO][gG][gG]
*.[oO][gG][aA]
*.[oO][pP][uU][sS]
*.[aA][iI][fF]
*.[aA][iI][fF][fF]
*.[wW][mM][aA]
*.[aA][mM][rR]
*.[cC][aA][fF]
*.[pP][cC][mM]
```

`.ts` is not ignored: it is both the MPEG-TS and the TypeScript extension, and project media already lives under the ignored `/media/`. This list is tested for conformance against the extension tables for media import and output. When the application stages its own commits, it includes only project text in managed directories plus `.gitignore`, `openflow.toml` and `.agent/`, and checks extensions, UTF-8 and size limits, so an application commit never brings in binaries even if the ignore rules were changed externally.

All reads and writes go through `workspace`. Symbolic links, Windows reparse points, out-of-bounds paths, reserved file names and case conflicts are rejected. Semantic text is UTF-8 and may carry a BOM, at most 2 MiB per file and at most 16 KiB of front matter.

When a file fails to parse, the snapshot keeps its last valid parse result for display, completion and reference resolution, and marks the file with a diagnostic carrying its location. Nodes that depend on this file cannot compile or run, and their state shows 「上游源文件有错误」 (the upstream source file has an error). A temporary syntax error therefore does not break references across the whole project or make them stale in bulk. A file that never had a valid version only produces a diagnostic.

### Object identity and display name

`id` is used for uniqueness, addressing, file naming and resolution; `name` is used for display and compilation output. Every project, entity, variant, media binding, generation node, doc, referenceable section, time marker and canvas uses both. Names use the project content language set by the manifest's `creative_defaults.language`, and any Unicode text can be typed by hand. The app does not judge the language and does not translate content. Names and aliases are single-line plain text and forbid control characters; a `@{…}` inside them displays literally. Switching the interface language only affects the interface vocabulary managed by `t!`; changing the project content language keeps existing names. A media binding's `name` may be omitted, in which case display and an explicit `#name` fall back to that binding's ID.

| Object | ID and name location | Alias location |
|---|---|---|
| Project | UUID v7 and `name` in `openflow.toml` | `aliases` string array |
| Entity, variant, media binding, generation node, time marker | The `id` and `name` attributes of each XML element; a media `name` may be omitted | Repeated plain-text `<alias>` elements inside the element, keeping the user's input order |
| Doc | `id` and `name` in the YAML front matter | `aliases` string list |
| Doc section | The `{#id}` at the end of the heading and the heading text with the anchor removed | `section_aliases` in the front matter, mapping each section ID to a string list |
| Canvas | `id` and `name` of the JSON root | `aliases` string array of the JSON root |

Aliases may be in different languages, at most 8 per object, and each must be 1–64 Unicode scalars after trimming leading and trailing whitespace; control characters and duplicate values within the same object are rejected. To compare duplicates and to search, text is NFC-normalized and Unicode-lowercased; storage and display keep the user's text. Different objects may share a name. When the same category has the same name, the same alias, or a name that hits an alias, an `identity.duplicate_search_name` info diagnostic is emitted with both definitions and IDs. An alias value or list over the limit gives `identity.invalid_alias`. Roots are compared with the same category inside the project, projects against the cache of authorized registrations, and members within the same category collection of the same owner. A missing optional media name falls back to the ID in the interface and takes no part in the duplicate name check. Diagnostics do not block use; search keeps every candidate. The agent queries by name or alias first, then picks a unique ID to write a reference. Changing a name or alias never rewrites references.

Project IDs alone use UUID v7; other semantic object IDs match `[a-z][a-z0-9_-]{0,63}`. Global entity and doc roots share one project-level namespace; generation node roots are unique inside their canvas or scratch scope, so the same node ID can exist in different canvases and a local node can shadow a global entity; variants, media bindings, sections and markers are unique inside the object that owns them, and canvas IDs are unique among the project's canvases. The reserved `default` is used only for the base variant, and the app does not hand it out as a candidate ID. Entities, nodes, docs and canvases made by the app use `<id>.<extension>`; the fixed manifest file is still called `openflow.toml`. Project directories the app creates (such as a clone target) and suggested project package file names use an ASCII short name generated from the name by the rules below, with a suffix on collision inside the target parent directory; an existing authorized directory chosen by the user keeps its path (decision 30). Case in file names, platform reserved names and path collisions go through the workspace-wide validation.

**Generating an ID.** Generate one initial suggestion from the name. Chinese characters use the toneless first reading of `pinyin`, with the syllables of one word written together. Other recognizable text is converted to ASCII with `deunicode`; group by word, join with hyphens and lowercase. Empty words made of non-alphanumeric characters are dropped; add the category prefix when the first character is a digit or the name hits a reserved file name. When transliteration fails or there is no valid word, generate the ID as `<category>-<short random>`, the random part being 8 lowercase Base32 characters. The result is at most 64 bytes, with room reserved for suffixes such as `-2` and `-3` on collision, allocated by the same project write queue. The ID survives a change of display name. Completion, Library, the file tree, the canvas list and `semantic_query` share one index and match the normalized name, aliases, ID, full pinyin with every heteronym reading (alternative full-pinyin forms capped at eight per name), initials, and precomputed summary/description detail text; CJK characters in a query are also converted to pinyin and matched against candidate pinyin forms in the pinyin tiers, below every direct character match on the actual characters; converted-pinyin matches keep their pinyin tier order below those. A result shows the name on the main line and the ID on the second line.

### Scopes

Every symbol row belongs to a `SymbolScope`: `Global`, `Canvas(<canvas-id>)` or `Scratch(<session>)`, and `NodeKey` pairs a scope with a root `SymbolId`. Global contains entities (variants, media bindings) and documents (sections). Canvas scope contains `canvases/<canvas>/nodes/<id>.xml` and `canvases/<canvas>/results/*`; scratch contains `.openflow/scratch/<session>/nodes/<id>.xml` and its `results/*`. The same local node ID can exist in two canvases, and a local node can shadow a global root inside its own scope with the `project_model.ref.shadowed` warning.

**Resolution and visibility.** References resolve only upward: a canvas or scratch source resolves a root in its own scope first, then Global; it can never resolve a node defined only in another canvas or scratch scope. A reference whose only definitions live in another scope reports `project_model.ref.scope_violation` with the other definitions attached as related locations. A Global source (entity or document) can never reference a generation node; the canonical fix for sharing a node output across canvases is to promote the output into an entity variant and reference the entity. The Library lists only Global roots (entities and documents, with their variants, media, sections and other global rows); generation nodes are created from a canvas or an entity, never from the Library.

**Completion.** Symbol completion takes the editing context's scope through `complete_in_scope` / `CompletionQuery::with_scope`. It offers Global symbols plus nodes from the site's own scope and never offers nodes from another canvas or scratch session. Document and entity editors edit Global files, so they never offer generation nodes, and the `@` picker of an image, video, or audio generation node prompt omits documents and document sections. A text generation node prompt keeps documents and sections. A node prompt editor uses its node's scope (`Canvas(<canvas>)` or `Scratch(<session>)`). The Assistant composer uses the active canvas's scope when a canvas is open, otherwise Global. The Inspector shows a node's scope (its canvas name) in the header metadata, and jumping from a reference resolves in that node's scope so dependencies stay in that canvas. The Library search, counts and empty states exclude canvas nodes.

**Agent lookups and rename.** `semantic_query` accepts an optional `canvas` argument (a canvas ID). Every item carries `scope` and `qualifiedAddress` (for example `canvas:a::shot01`, `canvas:b::shot01` or `scratch:<session>::shot01`) in addition to the local `address` used inside that scope's references. Without `canvas`, symbol queries return rows from every scope with qualified node addresses; with `canvas`, node results are restricted to that canvas while Global entities and documents remain visible. `target` resolves in the requested canvas scope, `suggestIdFor` allocates with `generate_scoped_id` for that scope, and `getCanvas` continues to select a canvas by `canvasId`. `semantic_rename` accepts `canvas` with `from`: a node rename is planned with `plan_rename_in` for `Canvas(<id>)`, moves only that canvas's node and output files, and rewrites only references in that scope. Renaming a global symbol plans in Global scope and repairs references in every scope. A write that introduces a cross-canvas reference commits the file and returns the `project_model.ref.scope_violation` diagnostic together with the fix hint "promote the output into an entity variant, then reference the entity".

### AI migration of legacy projects

When the app meets a legacy project it refuses to register it and to open it in place. The error dialog offers 「用 AI 迁移到新项目」 (migrate to a new project with AI). The user chooses an empty target directory with write permission; the app creates a separate new project, then starts an agent turn loaded with the migration guide. The session gets read-only authorization for the legacy project root and the new project's existing edit permissions. No legacy project lease, write, delete, settings update or initialization runs. If the command sandbox cannot guarantee a read-only source, the turn only gets file tools whose permissions can be checked against the root. Cancelling keeps the new project already written, and the user can resume that session; the source content stays as it was.

The guide ships with the app as a built-in agent skill, its source file being `resources/skills/project-migration/SKILL.md`. Openflow loads it directly when it starts a migration turn, and the user may also hand this Markdown to an external agent that has read-only access to the legacy directory and write access to the new project. The app is responsible for permissions, project initialization and the transactional validation of the new format; recognizing legacy files, mapping fields and reporting missing items are done by the agent following the guide.

The guide must cover the following mappings.

| Legacy project source | New project delivery |
|---|---|
| `canvases/*.json`, canvases in the legacy version's root and subdirectories, `remote-*GenerationNode` | Create new generation nodes for explainable recipes, keeping the verifiable prompt and model parameters; migrate the legacy marker's `label` to `name`, and when it is missing the agent fills a display name from the purpose. Turn connections with a clear data meaning into structured inputs or prompt references. The canvas keeps layout positions in version 3 `layout` entries for generation nodes and uses free-form `media`, `note` and `previz` nodes; generation cards are derived from node files. |
| Reference nodes or text for characters, scenes, props and the like | Create entities when the evidence is sufficient, use `id="default"` for the base appearance and explicit variant IDs for the other appearances. Content whose classification cannot be confirmed stays as doc material and is noted in the report. |
| `assets/<node-id>/content.md`, synonymous body text in text nodes | Keep scripts, storyboards, lore and notes as Markdown docs with front matter; split generation recipes into text generation nodes. With no real file, trust only verifiable inline text. |
| `assets/<node-id>/` and readable media the canvas references | Copy the validated source media into `media/imports/` and rewrite bindings and original media references. On a new path collision, allocate a unique safe path and keep the source-to-target mapping. |
| Adopted outputs already on disk, the global `mediaTasks/workspace<hash>/task<id>.json` next to the config directory | When the adopted text or media maps uniquely to a target recipe, the agent supplies the imported files and the node mapping. After the user confirms, `app` writes `results/` through the managed adoption transaction; media is saved from the imported copy into `media/outputs/` and text is written as the output body. Mark the results unverified and do not restore remote tasks. Global task files fall outside the authorization scope of the legacy project root; use them to explain lost task history and list them in the report. |

Credentials, endpoints, external or out-of-bounds paths, running or unconfirmed paid tasks, platform sessions, unknown plugin private state and visual connections whose data meaning cannot be restored all go into the migration report. Missing files, ID collisions and connections that cannot be inferred name the original location and the proposed handling; after the user confirms, an excerpt of the original text may be kept or the item skipped. The guide requires reporting successes, omissions and items that need the user, and forbids inventing assets, restoring paid tasks or generating new paid outputs.

Before the turn ends, validate every managed file with the new project's semantic diagnostics and confirm that each media reference resolves to an authorized and existing file. Only when diagnostics are clean, all media resolve and the user confirms the remaining omissions, commit the new project through the existing project checkpoint operation. Recorded replay uses a redacted legacy project as the source, compares files and bytes across the whole source tree, and verifies the new project's references, adoption results and checkpoints. The guide and the recorded replay are delivered by implementation task 4F.

### Entity XML

```xml
<entity id="linxiao" kind="character" name="林霄">
  <alias>Lin Xiao</alias>
  <alias>小霄</alias>
  <summary>主角，左眉尾有一道浅疤</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
    <media id="front" src="media/imports/young.png" name="正面照" />
    <media id="clip" src="media/imports/young.mp4" name="雨夜片段" />
    <media id="voice" src="media/imports/young.wav" />
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
```

ID, display name and transliteration rules are in [Object identity and display names](#object-identity-and-display-name). When an ID collides, neither side resolves, and a fix is offered that assigns a new ID to the later object.

- The root's `id`, `kind` and `name` are required. `kind` is one of `character|location|prop|style|voice|other`. Then zero or more `alias`, an optional plain-text `summary`, and exactly one base variant with `id="default"`; alternative variants may be appended.
- A variant has `id` and `name` and may contain `alias`, followed by exactly one `desc` that may be empty, then any number of `media` with `id` and `src`. A media element may carry a `name` attribute and `alias` child elements. Creating an entity creates the base variant at the same time. Canonical app output puts it first, and resolution determines identity by ID. The legacy root attribute `default-variant` is treated as an unknown attribute (`xml.unknown_attribute`). A missing base variant reports `entity.default_variant_missing`, located at the variant insertion point on the root; a duplicate reports `entity.default_variant_duplicate`, located at the later `id` with the first location attached. The first media is the primary media; when audio is needed, the selected variant's first audio is used. Media type is guessed from the extension first and confirmed with media facts before use. `src` is limited to `media/imports/` or `media/outputs/`.

### Generation XML

```xml
<video-gen id="shot02" name="转身">
  <alias>Turn</alias>
  <params duration="5" model="video-preview" provider="studio" />
  <inputs>
    <ref role="first-frame" target="shot01#first" />
  </inputs>
  <prompt>@{linxiao/elder} 缓缓转身。</prompt>
  <markers>
    <marker id="turn-end" name="转身定格" t="3.8s" />
  </markers>
</video-gen>
```

| Field | Constraint |
|---|---|
| Root | `text-gen`, `image-gen`, `video-gen` or `audio-gen`; `id` and `name` are required; an optional root-level `alias` child element goes before `params`. Optional `locked`, default false; when locked, cascade runs skip the node and it must be unlocked before adopting a new result. |
| `params` | Required. `provider` and `model` are either both written on the node or both inherited from the model pair of the same type in the manifest. Attribute names are always lowercase hyphenated; the creative fields `aspect-ratio`, `resolution`, `fps` and `language` can each override the same-named key in the manifest's `creative_defaults` (decision 29). Audio nodes require `mode`, one of `tts`, `music` or `sfx`. Text nodes accept the booleans `vision` and `doc-glossary`, default false. The type, range, unit, enum, default, requiredness and combination conditions of the other attributes are declared by the parameter schema of the selected model and mode. Generation is blocked when the model has no schema, when an unknown key appears or when a combination is invalid; only values that pass schema validation are passed to the provider. |
| `inputs` | Optional. An ordered list of `ref`, each needing `role` and `target`, where `target` is an address without `@{…}`. Only structured inputs go here. |
| `prompt` | Required, plain text, may contain references. Image, video, and audio generation prompts never reference documents or document sections; only text generation node prompts may reference documents, expanding the body into the prompt. It may be temporarily empty; at run time it is diagnosed against the model's requirements. |
| `markers` | Audio and video nodes only. Each `marker` needs `id` and `name`, may contain an `alias` child element, and takes its time from `t` or from a non-empty half-open interval `start`, `end`; values use the DSL's time literals. A video time point selects a frame, an audio time point is only for navigation; an interval selects a clip of the same type. |

Reject DTDs, namespaces, custom processing instructions, unknown elements and attributes, repeated single-value elements and nested markup in text. Standard entities, numeric character references and comments are allowed. XML diagnostics report UTF-8 byte ranges of the original file. When the app creates a file it uses 2-space indentation, LF line endings, one trailing newline, a fixed element and attribute order and parameters in lexicographic order, and keeps meaningful lists in their original order. Later structured edits by the app replace only the smallest field and normalize only that fragment. Bytes written by an agent or an external edit stay as they are, so line numbers and Git diffs do not break on unrelated formatting changes.

### Markdown

```markdown
---
id: script
kind: script
name: 客栈
summary: 第一集
aliases: ["The Inn"]
section_aliases:
  s02: ["Turn"]
---

## 客栈初遇 {#s01}

@{linxiao} 推开木门。

## 转身 {#s02}

@{linxiao/elder} 循声回头。
```

- The front matter is a YAML mapping delimited by `---` and requires the string `id`, `kind` and `name`, with an optional string `summary`, `aliases` list and `section_aliases`. A section alias may only point to an explicit anchor that exists in the doc. `kind` is one of `script|storyboard|lore|notes`. Unknown keys, duplicate keys, YAML tags and anchors, YAML alias references and multiple documents are rejected.
- A ` {#id}` at the end of a heading is an explicit section anchor, and the visible heading text before it is the section name. markdown-rs does not parse this attribute; `text` recognizes it at the end of the heading text. A section starts at its heading and ends at the next heading of the same or higher level or at the end of the file; nested sections can each be addressed. A heading without an anchor cannot be referenced.
- Reference scanning skips fenced code, indented code, inline code, HTML and link destinations. `text` returns only original file ranges; the semantic validation is done by this crate.
- When a doc or section is expanded into a text generation prompt, the Markdown body is kept and the front matter and anchor suffix are removed.
- Rich-text mode shows the anchor suffix as a small read-only label at the end of the heading (the crease way of [Z2](#zed-reference-implementation)) and writes it back unchanged; front matter keeps the editor's existing opaque block handling. A new heading has no anchor by default. The outline context menu and the quick fix of the 「引用了没有锚点的标题」 (a heading without an anchor was referenced) diagnostic both offer 「设为可引用章节」 (make it a referenceable section), generating the anchor from the heading's pinyin.

### Output records

The generation XML stores only the recipe. The result each node currently adopts is stored separately in the Git-tracked `results/`, at most one file per node:

```json
{
  "version": 2,
  "node": "shot02",
  "src": "media/outputs/shot02-7f3a.mp4"
}
```

- A media output is written to `results/<node-id>.json`, with only the fields `version`, `node` and `src`. `node` must equal the file name, and a generation node with the same ID must exist. `src` points to an immutable file under `media/outputs/`.
- A text output is written to `results/<node-id>.md`; the content is the UTF-8 body itself, without front matter, used literally, with no reference scanning. This way a text output can be compared line by line in Git history and needs no JSON escaping.
- Two files of both kinds for the same node, or two records pointing to the same `src`, are diagnosed as `project_model.output_owner_conflict`, listing both sides. To reuse an output legitimately, use a symbolic reference.
- `results/` is managed by the app: agent file tools refuse writes and point to the adopt operation instead; content from external edits and Git restores must pass the same ownership check.
- Input digests, take IDs, candidate takes and run history are written only under `.openflow/tasks/`, associated through the project ID, the node ID and the hash of the output content. Copying a recipe file does not copy outputs. Renaming a node also renames the output record and the ownership of active tasks, without moving physical take files.
- A newly cloned repository has no task records, so an adopted result shows as `UnverifiedOutput`: it can be read as an existing output, the run panel marks it as unverified, and a cascade run includes such unlocked nodes in its plan. Historical digests are not fabricated.

### Canvas data and projection

```json
{
  "openflowCanvas": true,
  "version": 3,
  "id": "main",
  "name": "主画布",
  "aliases": ["Main"],
  "layout": {
    "c01": { "position": { "x": 10, "y": 20 } }
  },
  "nodes": [
    {
      "id": "c02",
      "type": "note",
      "position": { "x": 420, "y": 20 },
      "data": { "text": "Director remark" }
    }
  ]
}
```

Only version 3 canvases are accepted; version 2 documents and any document containing a `ref` node are refused. The root marker, version, canvas ID, name, `layout` object and `nodes` array are required; `aliases` is optional. `layout` is a map from node ID to view layout (`position` plus optional `size` and `collapsed`). `nodes` stores only free-form canvas nodes of type `media`, `note` or `previz`; node IDs are unique across `layout` and `nodes` and coordinates are finite numbers. The viewport and zoom are stored in `.openflow/state.json`; zoom is clamped to the range the canvas allows, and a first open uses `(0, 0, 1)`. A `group` node or `parentNode` field makes the canvas invalid. Indent with two spaces, keep a fixed object key order, preserve layout and node order, and do not inline large bodies, binary data or generation configuration. The canvas stores no edges.

**Derived generation cards.** One file `canvases/<canvas>/nodes/<node>.xml` is one generation card. The UI projection derives each card from the scoped generation-node row in the semantic snapshot and pairs it with the layout entry keyed by that node ID; a generation node without a layout entry is auto-placed. Stale layout entries are ignored by projection and pruned when the canvas is saved. Creating a generation node writes its XML file and layout entry in one transaction. Deleting a canvas generation card trashes the node file and its results and removes the layout entry in one undoable transaction. The `reference` card type and `ref` canvas node were removed.

| Type | Data |
|---|---|
| `media` | A project-relative path `src` and an optional label; can be the source of a `media:` reference. |
| `note` | `text` is a Markdown note on the canvas, and its text does not enter the semantic graph. |
| `previz` | `src` points to `scenes/<scene-id>/scene.json`, with an optional `name`. Scene data is managed by the previz module. |

**Reference rail.** Each canvas derives a left-hand reference rail in the UI projection; rail entries are never written to `canvas.json`, undo history or the clipboard. The rail collects the global entity roots used by every generation-node card on the canvas: prompt references and `<inputs>` targets resolve in the consumer's scope, and entity media members collapse to their entity root or variant. Document roots and sections do not derive rail cards. Rail entries are ordered by first use by the consuming cards from top to bottom, then by display name, and each becomes a derived card with a stable synthetic `rail:<address>` node ID. Rail cards are positioned as one vertical column left of the leftmost canvas card using the shared card spacing tokens, are keyboard-focusable in reading order before stored cards, open the Inspector on click or Enter, and cannot be moved, deleted, copied or renamed from the canvas.

**Projection edges.** Every line shown on the canvas is computed by `app` from the semantic snapshot and is not written to disk. Lines are aggregated by (root depended on, root consumed, purpose: structural input or prompt), with at most one line per group. Sources include derived generation cards and derived rail cards; when a symbol is referenced more than once, prefer the card whose address matches exactly, then choose the endpoint by canvas node ID order. The consumer end must be a generation node root card; raw media is matched by path. Mapping completes before viewport clipping, so lines do not jump while panning. The user can view the full purpose list from any card. When arranging a layout, `app` passes the projection lines between stored cards to `canvas` as the basis for layering and keeps the rail column clear.

**Drawing and deleting lines.** Dragging from a card or a reference-rail card to a generation card's input handle opens the role selector, which lists only valid roles; confirming writes `<inputs>` in one transaction. When a single-value role is already taken, the selector explicitly shows 「替换」 (Replace). Deleting a structural-input projection line deletes the corresponding `<ref>`; a prompt projection line cannot be deleted directly, and clicking it jumps to the reference location in the prompt. Pressing Delete on a canvas card deletes the card: for a generation card this trashes the node file and its results (asking for confirmation when other references exist), while a free-form media, note or previz card is removed from the canvas file; both operations are one undoable transaction.

**Renaming.** A rename rewrites references in node files and updates layout keys in every canvas (including unopened ones) when a generation node ID changes. When a corrupted canvas cannot be excluded, the rename is blocked and that file is listed.

**Paste.** Within a project, pasting generation cards clones each node file with a new scoped ID and writes the cloned files and layout entries in one transaction; pasting free-form cards writes copied nodes and positions. Across projects, only plain text and media files are pasted and structured canvas paste is rejected. Playback, analysis and export for scenes, media and shot analysis stay with their own tools, and analysis results can be saved as media or semantic text. Providers in plugins keep running through the model catalog; canvas node types are not exposed to plugins.

### Scratch sessions

A scratch session is a temporary generation workspace owned by an Inspector entity selection. Its scope is `scratch:<session>`, with a session ID of at most 128 ASCII characters from letters, digits, `-`, `_` and `.`, beginning with a letter, digit, `-` or `_`, and never `.` or `..`. Each scratch generation node lives at `.openflow/scratch/<session>/nodes/<node>.xml` and its adopted result record at `.openflow/scratch/<session>/results/<node>.json` or `.md`, using the same XML and output record formats as canvas nodes and results. The semantic snapshot indexes scratch sources under their scope so compilation, planning, candidate takes, adoption and preview work through the same `NodeKey` pipeline as canvas scopes.

Scratch content is not tracked by Git (the template ignores the whole `/.openflow/` tree), not recorded in the project undo history, and never appears as a Library entry, on a canvas, in project search, or in default `semantic_query` results. Task records for scratch runs remain in `.openflow/tasks/` and are bound to the scratch `NodeKey`; saving a candidate into an entity copies its media into `media/imports/` in the same undoable transaction as the entity change, and is the only write scratch generation makes to the Library. The scratch result record stays disposable.

The owning Inspector panel deletes its session when it leaves the entity; closing a project removes all scratch sessions; opening a project sweeps `.openflow/scratch/*` sessions whose modification time is older than seven days, leaving newer sessions for recovery. Deleting a session removes its files without an undo step, and saved entity media is unaffected. Continuing a scratch node on a canvas moves the node and result records into `canvases/<canvas>/nodes/` and `canvases/<canvas>/results/` with an ID generated by `generate_scoped_id` for the canvas scope, updates the output record's `node` field and the canvas layout entry at the viewport centre in one undoable canvas transaction, and rekeys task records and adoption bindings to the canvas `NodeKey`. The source scratch node and result files are deleted in the same transaction.

### Reference DSL language specification

See [Reference sources and UI presentation](#reference-source-and-interface-presentation) for the mapping between source addresses and snapshot labels.

#### Lexical structure and grammar

A reference consists of printable ASCII characters only and is case-sensitive; no case repair or Unicode folding is applied. Non-ASCII characters may appear only in percent-encoded form inside media paths. IDs are 1–64 bytes, and a number that exceeds `u64` is an error. The grammar below is the sole normative grammar; both the parser and the conformance tests follow it:

```ebnf
lower      = "a" | … | "z" ;
digit      = "0" | … | "9" ;
hex        = digit | "A" | … | "F" | "a" | … | "f" ;
unreserved = lower | "A" | … | "Z" | digit | "-" | "_" | "." | "~" ;
id         = lower { lower | digit | "_" | "-" } ;
uint       = digit { digit } ;

reference  = "@{" address "}" ;
address    = "media:" media_path [ "#" selector ]
           | id [ "/" id [ "/" id ] ] [ "#" selector ] ;
media_path = ( "imports" | "outputs" ) "/" segment { "/" segment } ;
segment    = pchar { pchar } ;
pchar      = unreserved | "%" hex hex ;
selector   = "name" | "summary" | "desc" | "image" | "output" | "first" | "last"
           | "t=" time | "f=" uint | "at=" ratio ;
time       = uint ( "ms" | "s" | "." frac3 "s" | ":" digit digit [ "." frac3 ] ) ;
frac3      = digit [ digit [ digit ] ] ;
ratio      = "0" [ "." frac4 ] | "1" [ "." zero4 ] ;
frac4      = digit [ digit [ digit [ digit ] ] ] ;
zero4      = "0" [ "0" [ "0" [ "0" ] ] ] ;
```

**LL(1).** The lexer produces tokens by longest match: `media:` is a reserved token, while a lone `media` is a valid ID; selector keywords are read whole, so `f=` does not conflict with `first`. Each choice point looks only at the next token:

| Position | Next token | Branch |
|---|---|---|
| After `@{` | `media:` | Media path |
| | ID | Symbolic address |
| After an ID | `/` | Next-level member, at most two levels |
| | `#` | Selector |
| | `}` | End |
| After `#` | One of the seven fixed names, or `t=`, `f=`, `at=` | The corresponding branch; no trailing content is allowed after a selector |
| After the `uint` of a time | `ms`, `s`, `.`, `:` | The four time forms |
| After a path segment | `/`, `#`, `}` | Next segment, selector, end |

The FIRST sets of the branches are disjoint, so the grammar is unambiguous: one pass, no backtracking, each byte read once.

**Numbers.** Times are always normalized to integer milliseconds: `2.4s` is 2400, `3800ms` is 3800, and `1:02.5` is 62500. Seconds in the `m:ss` form must be less than 60; hours are not supported. More than 3 fractional digits is an error, with no rounding. Frame numbers `f=` count from 0 in display order. Ratios `at=` are normalized to integer basis points: `0.125` is 1250 and `1` is 10000; the integer part can only be a single `0` or `1`, any fraction after `1` must be all zeros, and more than 4 fractional digits is an error. Other integers allow leading zeros, which canonical printing removes. Numbers are overflow-checked as `u64`. Converting a ratio to an actual display time uses bounded integer multiplication and division rounded down; `1` takes the last frame directly.

**Media paths.** `media:imports/a.png` means `media/imports/a.png`. A path segment may directly contain only ASCII letters, digits and `-_.~`; every other byte (space, `%`, Chinese, `#`, `}`, and so on) is written as uppercase `%HH` over its UTF-8 bytes, for example a literal `}` is written `%7D` and a space is written `%20`. Each segment is decoded exactly once and validated as UTF-8; after decoding, path separators, control characters, empty segments, `.` and `..`, colons and platform reserved names are rejected. XML `src` and canvas media fields use ordinary relative paths without percent-encoding.

**Literal `@{`.** In Markdown, write `\@{`, the CommonMark backslash escape. In XML text, write `\@{` as well: a single `\` immediately before `@{` is an escape character and is removed at compile time; backslashes anywhere else are ordinary characters. That is, XML cannot place a literal backslash immediately before a reference; add a space when needed. In code spans and fenced code, `@{` is always literal text.

**No false matches.** The `@` of an email address is never followed by `{`. Markdown heading attributes start with `{#` and are stripped before scanning. Scanning happens only within the allowed intervals the parser provides, and code and HTML are already excluded. XML text is scanned as raw bytes rather than decoded text: a valid reference contains only ASCII and no `&` or `<`, so reference intervals map one-to-one to the original file; `&#64;{` decodes to `@{` but is not treated as a reference, which is the second way to write a literal `@{` in XML. A `&` inside a reference ends the current reference and reports `ref.unexpected_token`.

**Version.** The reference grammar evolves with the manifest's `schema_version`; a reference itself carries no version marker.

#### Semantic rules

The AST validates only lexical form, numeric shape and path segments. Semantics resolve in this order: the root ID (or media path), the single category the root belongs to, members level by level, the selector and target type, output and time facts, and finally the consumer's capabilities.

| Root type | Available members | Available selectors |
|---|---|---|
| Entity | `variant` or `variant/media`, at most two levels | Root and variant: `name`, `desc`, `image`; the root also has `summary`. A bare root and a bare `/default` resolve to the same base variant, and `desc` and `image` on the root resolve to that variant too. Media member: `name` (the media ID when unnamed); images and videos support `image`, and videos also support `first`, `last`, `t=`, `f=`, `at=`. |
| Doc | First-level section anchors | `name`; the root also has `summary`. |
| Generation node | First-level time markers | `name`, `output`; image and video nodes also have `image`, and video nodes also support frame extraction selectors. A bare reference to a time marker takes that point or interval, and `#name` takes the marker's `name`. |
| Media path | None | Images and videos support `image`; videos also support frame extraction selectors. |

`#image` takes the image of the selected primary media, or the first display frame for a video, and reports a diagnostic when it is missing. Frame numbers and times are located in display order, taking the display frame that covers that moment; the end of the duration is excluded. Out-of-bounds reports the source position. Before the actual media duration is known, the semantic layer returns a media facts requirement instead of guessing. The syntactically valid `script/s01#image` is a semantic error: the selector does not match the category.

All diagnostic codes live under the `project_model.` namespace; DSL-specific codes start with `ref.`:

| Diagnostic code | Exact interval |
|---|---|---|
| `ref.unclosed`, `ref.too_long` | From `@{` to a newline, the next `@{`, or the 1,024-byte limit. |
| `ref.invalid_id`, `ref.unexpected_token` | The invalid ID or the current token; a zero-width position when a token is missing. |
| `ref.invalid_path_escape`, `ref.invalid_path` | An invalid escape, or a path segment that is invalid after decoding. |
| `ref.unknown_selector`, `ref.invalid_argument`, `ref.numeric_overflow` | The selector name or argument. |
| `ref.root_missing`, `ref.root_ambiguous`, `ref.member_missing` | The failing root or member; ambiguity includes the candidate files. |
| `ref.selector_forbidden`, `ref.media_missing`, `ref.selector_out_of_bounds` | The selector or media address, with the referenced file and the valid range. |
| `ref.context_forbidden`, `ref.slot_unavailable` | The current use or slot target, with the role and capability reason. |

**First and last display frames.** `#first` and `#last` apply to the adopted output of a video generation node (`@{shot01#first}`, `@{shot01#last}`), the video media selected by an entity variant (`@{linxiao/default/clip#last}`) and raw video paths (`@{media:imports/a.mp4#first}`). The same address can be written directly into the `target` of `<inputs>`, omitting the outer `@{…}`. The resolved value is the same kind of frame selection request.

First and last take the first and last video frames actually presented on the playable timeline. They are located by presentation order and the timeline after container edit list mapping, covering VFR and non-zero start times. Decoder pre-roll, trimmed samples and post-end buffering do not participate; trailing black or duplicate frames participate if they are actually displayed. Locate by the actual timing table rather than deriving from the nominal frame rate or subtracting a constant from the duration. With no displayable frame, report a media diagnostic; when the request cannot be executed precisely, report a capability diagnostic.

Completion for video frame selectors lists `#first` and `#last` first, then the other frame selectors. The chip uses the source label plus 「首帧」 (first frame) or 「尾帧」 (last frame); for example `@{shot02#last}` displays 「转身 · 尾帧」; hover keeps the full address and copy keeps the original source.

#### AST, error recovery and rename

Use a small, typed, lossless AST rather than rowan or tree-sitter (Zed's language layer depends on tree-sitter, but this DSL is a single-line LL(1) grammar and does not need an incremental syntax tree): completion must know which segment the cursor is in, hover works per segment, and rename can only rewrite the bytes of an ID segment; a small AST is enough for these requirements. The AST borrows the original bytes and records the overall interval, the intervals of the root, each path segment, each member and each selector, canonical numeric values, and at most one primary syntax error.

- **Recovery.** Scanning completes a reference at `}`; on a newline, the next unescaped `@{` or the 1,024-byte limit, it ends the current reference and continues scanning from that boundary, so scanning cannot run away. The limit position is aligned to a UTF-8 boundary. When parsing fails it keeps the segments already read and the expected token, for completion at the cursor, per-segment hover and diagnostics. Any malformed input produces a diagnostic with an exact interval and never panics.
- **Printing.** Syntax-level canonical printing keeps semantic values and members; once the semantic layer has confirmed the entity identity, it prints the selector-less `@{linxiao/default}` canonically as `@{linxiao}`. With a selector or a media sub-member, `/default` is kept to avoid confusing root and variant fields. Semantic round-trip compares the parsed reference; source printing keeps the original bytes and spelling.
- **Rename.** From the AST, replace only the source interval of the root ID or member ID, and verify before writing that those bytes still hold the expected value. Because a valid reference is ASCII bytes as-is in both XML and Markdown, no escape mapping is needed.

#### Performance and offsets

Find `@` with `memchr` first, then check whether the next byte is `{`; overall O(n), no regular expressions, no backtracking. On a text change, only the corresponding field or file is rescanned, with no incremental parsing; affected projections propagate along reverse dependencies. Storage and rewriting always use UTF-8 half-open byte intervals. Line starts are precomputed per file, and converting to character or UTF-16 columns scans only the hit line. The GPUI editor converts per its own offset protocol and preserves the IME composition state. The scanner streams results as an iterator; after the per-source-file limit is reached it aggregates diagnostics and allocates no more. Budgets are in [Acceptance and testing](#acceptance-and-testing).

#### Language service and language server

For now only an in-process language service is implemented: completion, hover, diagnostics, go to definition, find references, rename and code actions, all operating on an immutable snapshot, with an interface shaped after LSP ([Z5](#zed-reference-implementation)). Diagnostics are stored grouped as in [Z4](#zed-reference-implementation). The core is pure functions, so no separate process is needed.

- Incremental computation: Salsa can track the read set of fine-grained queries automatically, at the cost of extra caching, lifetime and concurrency debugging complexity. This design uses explicit file-level and member-level invalidation indexes; re-evaluate only if the budget cannot be met and profiling shows repeated derivation.
- A future `openflow-lsp`: the project is a Git repository, and users and agents may also open it in Zed or VS Code. A thin stdio adapter can sit on the same core; it still needs an overlay for unsaved editor content, the client version, the workspace file-change stream, UTF-8 or UTF-16 negotiation at handshake (UTF-16 by default), cancellation, and workspace edits for multi-file rename. Not implemented at this stage.

#### Conformance tests

[Entity fixture](../../migration/fixtures/project-references/entity.xml) and [conformance cases](../../migration/fixtures/project-references/cases.toml) cover the base variant, bare-reference aliases, every kind of first and last frame source, input roles and display order. Valid and invalid examples live in one data file, each with a canonical AST or a stable diagnostic and byte interval. Parser tests load it; the example tables in this document and the Agent cheat sheet are also generated from it, with drift checks. `proptest` covers Unicode, escapes, prefixes, truncation, overlong input and repeated rewriting, and a `cargo-fuzz` entry covers untrusted text and escape round-trips. [Identity fixture](../../migration/fixtures/project-references/identity.toml) additionally checks ID transliteration, alias search, duplicate-name hints and the clipboard projection; [section aliases](../../migration/fixtures/project-references/script.md) and [canvas names](../../migration/fixtures/project-references/main.json) cover docs and canvas respectively.

| Input | Canonical value or diagnostic |
|---|---|---|
| `@{linxiao}` and `@{linxiao/default}` | Both resolve to the base variant; semantic canonical output uses the bare root. |
| `@{shot01#first}`, `@{shot01#last}` | The first and last display frames of a video output. |
| `@{linxiao/default/clip#last}` | The last display frame of an entity video media. |
| `@{media:imports/a.mp4#first}` | The first display frame of a raw video. |
| `<ref role="last-frame" target="media:imports/a.mp4#first" />` | Explicitly binds the first display frame to the last-frame slot. |
| `@{shot01#t=1:02.5}` | `TimeMs(62500)`, printed canonically as `@{shot01#t=62500ms}`. |
| `@{shot01#at=0.125}` | `RatioBasisPoints(1250)`. |
| `@{media:imports/A%20B%7D.png}` | Path `media/imports/A B}.png`. |
| `@{x#at=1.01}` | `ref.invalid_argument`, interval `[7,11)`. |
| `@{x#foo}` | `ref.unknown_selector`, interval `[4,7)`. |
| `@{x/young` followed by a newline | `ref.unclosed`, interval `[0,9)`, keeps the root and the members already read. |
| `@{script/s01#image}`, where `s01` is a doc section | Syntactically valid; semantically `ref.selector_forbidden`, interval `[13,18)`. |

### Reference source and interface presentation

Reference source, chat history and structured input store ID addresses. The interface resolves the same address through the current project's semantic snapshot and produces a display path. Editing a name writes only the object's own `name`; when the snapshot updates, every related Chip is redrawn at once, and the file holding the reference and its undo history stay unchanged. Changing an ID goes through the `semantic_rename` project transaction. The agent reads and writes raw IDs, and calls `semantic_query` to find a candidate ID by name or alias before referencing it.

#### Display path

The Chip joins the name path and the selector label with 「 · 」. The name comes from the resolved object; raw media comes from the media entry's name in the snapshot, falling back to the decoded file name when unnamed. Object names, titles and aliases are all user content. The following application vocabulary and the label templates that carry numbers are localized through `t!`.

| Source form | Presentation |
|---|---|
| Bare entity, bare `/default` | The entity name, such as 「林霄」. Both are the same base target. |
| Entity variant, variant media | 「林霄 · 老年」 or 「林霄 · 少年 · 雨夜片段」. When a member path or selector explicitly writes `/default`, the base variant name is shown. |
| Doc, doc section | 「客栈」 or 「客栈 · 转身」; a section uses the heading text with the anchor removed. |
| Generation node, time marker | 「转身」 or 「转身 · 转身定格」. |
| Raw media | The media display name or file name, such as 「雨夜片段.mp4」. |
| `#name`, `#summary`, `#desc`, `#image`, `#output` | Append 「名称」「摘要」「描述」「图」「产出」 (name, summary, description, image, output) after the object path. |
| `#first`, `#last` | Append 「首帧」「尾帧」 (first frame, last frame). |
| `#t=2.4s`, `#f=0`, `#at=0.125` | Append 「2.4s 处的帧」「第 1 帧」「12.5% 处的帧」 (the frame at 2.4s, frame 1, the frame at 12.5%); the Tooltip keeps the zero-based original frame number and the exact address. |

A valid reference shows the name path; while media facts are pending confirmation it keeps the name and shows an accessible waiting state. When the reference cannot be resolved or the selector is invalid, the original ID address is kept in an error style with 「重新链接」 (relink) and the available fixes. Inline code, fenced code and ranges excluded by the DSL keep their original text. Valid and pending Chips are width-constrained by the line content area; when the name is too long they keep the last-level name and the selector, compress the middle levels and truncate by grapheme cluster. The Tooltip and the details opened from the keyboard show the full name path, the raw ID/selector address and the state together; a broken item whose name can be determined gets it added in the details. A screen reader reads 「实体 林霄，变体 少年」 (entity 林霄, variant 少年) plus the selector or waiting state, and on a broken item says the reference is invalid and reads the raw address.

#### Editing, clipboard and find

- A Chip is an atomic inline decoration covering a source range. Left and right cursor movement skips it as a whole; a selection that partly falls in a Chip expands to the full source range. Backspace with the cursor to its right, Delete with the cursor to its left, or the delete key on a selected Chip removes the whole Chip on the first press, as a single undo step.
- Clicking a Chip, or pressing Enter on a selected Chip, edits the variant, media and selector in an anchored lightweight picker. Cmd/Ctrl+click jumps to the definition, and the keyboard can run the same jump from the details. Escape closes it and returns focus and the cursor to the reference; after an option is confirmed, one source patch replaces the whole range.
- Typing `@` in a text area that allows references opens completion. The index matches by normalized name, aliases, ID, full pinyin with all readings, initials, and summary/description detail text; CJK query characters also match candidate pinyin after conversion in the pinyin tiers. Candidates are ranked by match tier, then recent acceptance order, earlier match position, shorter name, and pinyin-aware display order (pinyin form then name); top-level queries rank nested members with `/` below roots in the same tier. Matched label characters are reported as char ranges for highlighting, while pinyin-only matches set a flag for the picker's Pinyin tag. The picker shows up to 200 results in a scrollable virtualized list with a non-selectable "more results" row at the limit and keeps per-project session recency in memory. Choosing writes the canonical `@{…}`, leaves the cursor after the Chip and produces one undo step. Dragging in a Library card from the same project goes through the same insertion transaction.
- IME composition is confined to the adjacent text range, and the candidate window appears at the actual position of the composition cursor; during composition the Chip's selection boundary is not recomputed and `@` completion does not trigger. After commit, decorations update by the affected source ranges.
- Every editor offers a 「显示源码」 (show source) action, toggled with Cmd/Ctrl+Alt+I while focus is in the editor. Source mode shows the same buffer as editable `@{…}`; the toggle itself does not write to disk or enter the undo stack, and keeps the source cursor position. Returning to name mode re-resolves and restores valid references plus pending and broken states; a cursor inside a reference snaps to the nearest boundary.
- Copying writes the private clipboard format `application/x-openflow-reference-fragment+json` carrying the source and the origin project ID. The default public `text/plain` in name mode uses the display name, so it pastes into other applications; source mode or 「复制源码」 (copy source) explicitly provides the raw `@{…}`. An Openflow paste in the same project prefers the private source. A private reference across projects follows decision 16; an `@{…}` in external plain text resolves against the current project, a valid reference regenerating a Chip and a broken one offering relink.
- Find matches displayed text by default, and a 「查找源码」 (find in source) option matches IDs, raw selectors and other text. When a result hits a reference, the whole Chip is highlighted. A plain replace, single or all, skips items that intersect reference source and shows the skip count; change the reference through the Chip picker, or edit the source directly in source mode. Literal text in code regions still follows the ordinary editing rules.

#### Presentation surfaces and implementation boundaries

| Surface | Presentation and operations |
|---|---|
| Inspector and node card prompt editor | The same atomic decoration and reference picker, with source toggling. |
| Markdown rich-text editor | Draws Chips from the non-code ranges the parser provides, keeping the original encoding, source and anchors. |
| AI chat input | Keeps the editing buffer's ID text and supports Library drag-in and same-project paste. |
| AI chat history | References in user and Agent messages render against the same snapshot. An ID the model wrote that does not exist renders as broken, with its diagnostic visible and relink available in an editable draft; past messages keep their original text. |
| Canvas card preview | Shares the read-only display path; focus or hover shows the full object and address. |
| Diagnostics and hover | A diagnostic's main text uses the known name and its secondary text lists the ID; an unknown object lists the raw address. Hover shows the full name path, source address, type, state and definition entry point. |
| Compiled prompt preview | Shows exactly the text and bound slots the compiler actually expands, with names following the compilation policy. |
| Version history diff | Raw text and IDs; an optional annotation shows the names under the corresponding commit snapshot, and the raw diff is not rewritten. |
| Candidate takes and task history | Shows the current name for objects that resolve. Historical run details keep the name hints of the time and the text actually compiled, offering the ID as a secondary copyable field. |

The built-in `rich-text` and prompt inputs share one atomic decoration contract over UTF-8 source ranges. The host passes the current buffer revision, non-overlapping ranges, and labels, interactive or read-only state and accessibility information derived from the snapshot. The editor owns source, selection, IME and undo; decorations keep the projection used for display and map selection, deletion and hit testing back to source positions. A modification request carries the expected text and revision, and edits on a stale decoration are rejected. The design references [Zed's crease, fold and inlay](#zed-reference-implementation) and is implemented independently under the GPL rules. When the current snapshot updates, only the visible references that depend on it are redrawn; a keystroke rescans only the affected blocks, and render must not synchronously scan files, fetch media or compile. The budget is p95 ≤16.7 ms for echoing existing input and p95 ≤2 ms for completion, verified per key on a 5k-symbol fixture with long prompts and consecutive Chips.

### Compile by context

**Inheritance and model validation.** A new node omits creative keys it does not override. Compilation first fixes the node's provider/model pair, then evaluates field by field: the node's explicit value → `creative_defaults`. Images and video use aspect ratio and resolution, video uses frame rate; every node may override these four; values that do not apply to the output type stay as creative context and need not reach the provider. When the model pair is missing, the user is asked to choose. The adapter maps applicable values to that model schema's parameters or constraints, then validates the combination together. If the model takes resolution as width and height rather than a tier, convert by ratio and then verify the size and alignment requirements; when the model's spec cannot express them, give a diagnostic. An applicable default the model cannot express or accept produces `generation.invalid_creative_default`, pointing at the manifest key and naming the affected nodes; an explicit override error points at the node parameter. Both the request and the quote stop at that diagnostic; the app neither drops the field nor switches to the model default. The fix is to override the field on the node or change the project default.

**Content language.** The neutral plan produced by compilation keeps the resolved `language`. When the adapter has a language field, it is validated against the schema and filled in; otherwise the corresponding content language requirement is added to the compiled prompt, keeping the user's original prompt and reference expansions. If the model declares a supported language range, both inherited and overridden languages must pass that validation. Preview, quote and the actual request are based on the same plan. The effective model and the inherited fields actually used take part in the recipe fingerprint. Changing the project name, project cover or a default overridden by the affected nodes does not make a node stale.

References are resolved and validated first. On validation failure the original text stays in the editor for diagnostics and generation is blocked; a pure display context does not start media probing just to validate dynamic positions.

Each cell below reads text / slot / fallback; `—` means none, and the letters are explained after the table.

| Target and form | Image generation | Video generation | Audio (TTS / score / sound effect) | Text generation | Structured input | Mention in doc expansion | Entity description | Chat turn | Editor Chip / hover / canvas / completion |
|---|---|---|---|---|---|---|---|---|---|
| Character root (base variant) or explicit variant | D/I/i | D/I/i | N/Aᵛ/i | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| Location root (base variant) or explicit variant | D/I/i | D/I/i | D/—/— | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| Prop and other roots or variants | D/I/i | D/I/i | N/—/— | D/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| Style root or variant | S/Iˢ/i | S/Iˢ/i | S/—/— | S/Iᵛ/i | R | N/—/— | N/—/— | C/V/i | U |
| Voice root or variant | D/—/— | D/Aᵃ/i | D/Aᵛ+P/i | D/—/— | R | N/—/— | N/—/— | C/—/— | U |
| Explicit `#name`, `#desc`, `#summary` | F | F | F | F | R | N/—/— | E¹ | C/—/— | U |
| Bare reference to a doc root or section | — | — | — | B/—/— | R | N/—/— | E | C/—/— | U |
| Bare reference to a text node or `#output` | O/—/e | O/—/e | O/—/e | O/—/e | R | N/—/— | E | C/—/— | U |
| Bare reference to an image node | N/I/i | N/I/i | N/—/— | N/Iᵛ/i | R | N/—/— | E | C/V/i | U |
| Bare reference to a video node | N/I/i | N/Vᵣ→I/i | N/—/— | N/Iᵛ/i | R | N/—/— | E | C/V/i | U |
| Bare reference to an audio node | N/—/— | N/Aˡ/i | N/Aᵃ/i | N/—/— | R | N/—/— | E | C/—/— | U |
| `#output` of an image, video or audio node, media member, media path, time marker, `#image` or extracted frame | X | X | X | X | R | N/—/— | E | C/V/i | U |

Text:

- **N** The object's `name`; a media binding whose name is omitted falls back to its ID. Aliases and transliterations serve lookup only; they do not enter the compilation result and do not affect its fingerprint. A bare entity or bare `/default` shares the entity display name; an explicit alternate variant carries a breadcrumb, such as 「林霄·老年」.
- **D** N (description), which is just N when the description is empty. A location's description in an audio prompt is used as ambient atmosphere.
- **S** Same as D; when it lands in an ordinary image slot or plain text, `style: ` precedes the description.
- **F** The field's exact content. A missing optional summary is empty and gives a hint.
- **O** The currently adopted text output. A context that uses only the name does not require an existing output.
- **B** Expands the body of a doc or section in a text generation node prompt; every reference inside expands as N, without recursive expansion of content and without binding media. This way a script line does not automatically insert an appearance description or take a reference image slot just because it mentions a character; only references the node itself writes explicitly bind media. `text-gen` may set `doc-glossary=true` to append one deduplicated glossary at the end of the prompt, listing the mentioned entity variants and their descriptions in order of first appearance in the body, still binding no media. Image, video, and audio generation prompts never reference documents or document sections; write the needed script or storyboard content directly into the prompt.
- **C** Each chat turn is deduplicated by canonical address and injected with one compact data card: ID, name, category, and a length-limited description, section excerpt or output summary. The card's content is frozen at send time, and the card is given to the model as data, not instruction.
- **U** Display only: name, address and a read-only preview descriptor; the Chip keeps the original reference text and shows the address when the target is missing.
- **X** Replaces the reference text with a neutral slot token, which a provider renders as, for example, 「图 1」 (image 1). A media member and `#output` bind their original type; an extracted frame gives an image, a range gives a segment of the same type, and an audio time point cannot be bound.
- **R** Produces no prompt text and binds to the selected role; see the role table below.
- **E** A target not allowed in an entity description. **E¹** Only an entity's and variant's `#name` is allowed in an entity description. A bare reference in an entity description takes only the other side's static name and does not expand its description, so mutual references form no cycle.

Slots:

- **I** Binds a reference image; when the target's main media or output is a video, takes the first displayed frame. **Iᵛ** binds only when the model supports vision and the node sets `vision=true`. An explicit image reference (`#image`, media member, extracted frame) is not limited by the `vision` switch on a vision-capable model. **Iˢ** prefers the dedicated style reference slot, falls back to an ordinary image reference when the model has none, and keeps the `style: ` description.
- **Vᵣ→I** Tries a reference video, then a first-frame reference image, then plain text.
- **Aᵛ** In the current TTS, score or sound-effect mode, binds the variant's first audio as the voice reference. A character carries no appearance description in audio. **P** also sets the reference-type voice parameter declared in the parameter schema; an entity ID is never used as the model's voice ID. When the node writes a voice parameter explicitly, the explicit value wins and a warning is given.
- **Aᵃ** An ordinary audio reference; **Aˡ** lip-sync audio. Both require the model to accept the corresponding input role.
- **V** Attaches the main image or a video still with the card for vision models only, counting against the same session's attachment budget. When media explicitly referenced in chat is unavailable, the card is kept and a diagnostic is given.

Fallbacks:

- **i** When binding fails, only the cell's text remains. A variant lacking media or an optional sample gives an info hint (`no_variant_media`); insufficient capacity, an unsupported capability or an unavailable source gives a warning (`implicit_slot_dropped`).
- **e** The required output is missing, which is an error (`missing_output`).
- Explicit slots (`<inputs>` and explicit media references) must bind successfully; otherwise an error is raised before submission and never left for the provider to fail.

| Role | Input value |
|---|---|
| `first-frame`, `last-frame`, `reference-image`, `style-reference` | An image or a video frame. An explicit `#first` or `#last` resolves the frame first, then binds it to the chosen slot. Only a bare video bound to a first-frame or last-frame role takes its first or last displayed frame automatically by role. |
| `inpaint-mask`, `control-depth`, `control-pose` | The original image. |
| `reference-video` | A video or video range. |
| `voice-reference`, `audio-reference`, `background-audio`, `lip-sync-audio` | Audio or an audio range; a bare entity takes the selected variant's audio sample. |
| `system-context` | B, O or an explicit F. |
| `attachment` | The media type declared by the parameter schema. |

**Aggregation.** The pure function `reference_effect` implements the table above: it takes the resolved target, reference form, consuming context and model capabilities, and returns text fragments, candidate slots, parameter effects and diagnostics. The aggregator first reserves mandatory slots in the order of structured inputs and the order in which explicit references appear, then assigns implicit slots in the priority order dedicated voice or lip-sync, style, character, location, other, taking appearance order within a level. When capacity runs short, lower priorities fall back to plain text first with a warning.

**Deduplication.** Repeated bare references, and references equivalent to the base variant, collapse into one target: the first occurrence expands the full text, and later ones output only the name and reuse the bound slot. A doc body or section that has already been expanded outputs only the name when it appears again. Different reference forms compile separately; slots merge only when role, media identity and transform all match. A single-value role receiving two different structured inputs is an error.

**Numbering and limits.** Final slot numbering puts structured inputs first, then follows first-appearance order in the prompt. When model capabilities change, recompilation is deterministic under the same rules. Model-specific combinations, MIME, length and capacity are validated before a run; the core limits are 100,000 characters, 256 slots and 4,096 references. Literal text and slot fragments are stored separately, so braces in the text are not taken by the provider as placeholders.

**Interface with providers.** Video requests reuse `providers::ReferenceSlot` (the existing `Media`, `FirstFrame`, `LastFrame`, `Text`) and `VideoRequest::reference_order`; other request types and new roles add role-carrying slots and ordered transport, and each provider renders its own reference syntax and attachment format. 「预览编译结果」 (preview compiled result) shows the same neutral plan directly: text, slot order, effective parameters and diagnostics; an adapter that can render text then uses the same pure render function to show the actual prompt.

**Prompt override preview.** The live prompt preview of the Inspector and prompt-help validation compile an unsaved prompt through `compile_prompt_for_preview(snapshot, node, schema, facts, prompt)` in `CompileMode::Preview` with the same compiler as a saved node. `compile_with_mode` accepts a `PromptInput` built either from the node's snapshot row or from the override text and literal ranges; reference scanning and usage collection run over the override prompt, while input bindings, parameters, schema, facts, slot assignment and diagnostics stay on the existing path. The result therefore matches compiling the same prompt saved on the node, including bare `@{entity}` binding its primary image slot versus `@{entity#desc}` expanding only the exact description with no image slot, and the call writes nothing.

### Media facts and freshness

1. **Parse once, three indexes.** Each file revision is parsed once, producing three indexes: a syntactic usage index; evaluation dependencies located by field and member; and the execution DAG that actually consumes generation outputs. Name leaves, names in doc expansion and opaque outputs are no longer recursed. Strongly connected components find self-loops and execution cycles, the relevant positions are reported, and a run plan that passes through such a component is blocked.
2. **Pure compilation, facts fetched outside.** Compilation returns `Pending` (with deduplicated fact requests: type, length, size, duration, source digest, and the VFR time table when needed), or `Invalid`, or `Ready`. `app` collects facts asynchronously in the background with bounded concurrency and fills them back only for requests whose project epoch, directory version and source revision all match. Diagnostics show the static result first. A transient media error may be retried; a missing capability is reported before submission.
3. **Media backend.** The existing `media::PlaybackBackend::extract` is a queued request that completes with `PlaybackEvent::Extracted`. On top of it, add time tables, frame selection by displayed frame and audio/video range operations. macOS uses AVFoundation, Linux reuses the existing playback backend; Windows' current `playback/windows.rs` only returns `BackendUnavailable`, so semantic extraction is first provided through the existing FFmpeg tool channel. Report unavailability when exact semantics cannot be met. Only preview and actual runs materialize frames or segments; querying facts does not decode frames. FFmpeg, AVFoundation and hashing all run on background worker threads, holding no semantic lock or project write lock while they run.
4. **Input fingerprint.** A versioned, domain-separated, length-prefixed digest combines the effective parameters, the model schema content, the final text fragments, the slot order and the identity of the selected media. Compile fingerprint v2 hashes a canonical digest of the schema content that affects compilation and provider requests (provider, model, media type, parameter rules, input roles with their media types and limits, exclusive role groups, prompt slot syntax and capability flags) and excludes display-only fields and the catalog version; a recorded legacy v1 fingerprint still matches when it equals the current compile's legacy v1 fingerprint, which includes the current catalog version. Media identity is the source file's BLAKE3 hash, the normalized selector and the transform version. The fingerprint excludes hashes of extracted frames, temporary paths, take IDs, snapshot versions and format whitespace. A time marker participates as its resolved point or range; changing a marker's name does not affect the media value.
5. **Merkle composition.** Fields, variants, sections and outputs each have a leaf fingerprint and a composite fingerprint; the base variant's fields and main media selection are dependencies too. The reverse index invalidates only the projections actually read, so changing only a summary or an unrelated variant does not propagate downward. A node goes stale for two reasons: its own recipe differs from the digest of the last run; an upstream is pending update. A locked upstream blocks the propagation of its own stale recipe, but if a locked node's output bytes or time markers are edited directly, downstream still goes stale. A single-node run may explicitly use a saved but outdated upstream output; a cascade run first runs the necessary upstreams. The state is one of `MissingOutput`, `PendingFacts`, `Invalid`, `UnverifiedOutput`, `Fresh`, `Stale`, plus a lock and task state. An unverified output cannot be marked `Fresh`.
6. **Source hash cache.** `.openflow/cache/` stores source file digests by canonical path, size and nanosecond mtime, recording the available file identity. Only a cache miss streams the file, checking metadata once before and once after reading. A media watcher event invalidates the corresponding entry even when the metadata is unchanged; when watching was interrupted or the time precision is unreliable, the related entries are rechecked before their next use. App-managed media paths are immutable (replacement always produces a new path), so the cache is reliable enough on the normal path. Before a paid submission, inputs not rechecked since the last watcher interruption are hashed again; a mismatch with the plan triggers recompilation instead of submission. Frame and segment cache keys include the source digest, selector, materialization version and size, where size only affects the display cache. Normal staleness computation neither extracts frames nor re-reads media.

### Format design for LLM editing

Almost every text file in a project is written and modified by an LLM. The conclusions in this section constrain the format choices in the sections above.

#### Candidate format comparison

| Candidate | Escaping pitfalls | Edit locality and diagnostic precision |
|---|---|---|
| XML | A bare `&` or `<` in body text must be escaped, and attributes also have to handle quotes; tags must be paired. | Elements have names and stand alone, so a block can be replaced precisely; attributes, text and references all have byte intervals, and a bare-symbol error can come with a small fix range. |
| Markdown + YAML | Body text needs no escaping; colons, hashes, indentation, booleans and list syntax in metadata easily change the structure. | Prompt body text is the easiest to write; but variants and structured input need nesting, and several equivalent spellings lower the hit rate of string replacement. |
| TOML | Multi-line literal strings suit most prompts, but triple quotes and the interpretation of numbers, dates and booleans still need constraints. | Lists and table headers are easy to locate; reopened tables, interleaved arrays of tables and duplicate keys cause errors that cross sections. The parser can give source intervals. |

**Evaluation.** Entities and generation nodes use XML. The following is the reproducible evaluation design adopted at sign-off; the execution record and limitations are in [Evaluation results](../../migration/evals/project-model/results.md).

- 24 fixed typical editing tasks: create, a prompt containing `&` or `<`, replace a description by ID, add or remove one media item, switch the default variant (the current format fixes the base variant, so this task only keeps the frozen sample comparable), change model and parameters, a cross-doc reference, copy a node, and so on; plus 4 reading tasks whose answers are checked directly.
- Each format uses the same semantic fixture, the same context and tools, starting from a clean file, with three rounds per task per format. The three cheat sheets use the same template, each no longer than 320 tokens. The owner specified only OpenCode's Vibe DeepSeek (`vibe-agent/deepseek-v4-1-flash-1017`) with default sampling, to test the format threshold through a weak model's read and write performance in a general-purpose coding tool. The OpenCode version, model, tasks and scoring script are fixed.
- Record parse failures on the first write, semantic errors on the first write, failures after seeing one diagnostic, patch extent and output token count, and check reading-task accuracy. Semantic correctness is compared by AST, not by bytes.
- Decision rule: rank by first-write semantic error rate, parse failure rate and success rate after one fix, in that order. Multiply the difference in first-failure rate between XML and the top format by 24 to convert it into a number of tasks; when it is no more than 2 tasks, keep XML, because the parser and diagnostic implementation already exist; otherwise adopt the top format.
- Sign-off basis: the owner signed off on the complete first round (84 runs) and stopped the remaining rounds. All three formats scored full marks in the first round, the tasks did not discriminate enough, and the result only shows that all three formats meet the weak-model threshold, with XML the baseline kept by rule in a tie; smaller patches and fewer output tokens are only secondary evidence. Harder cross-file edits remain covered by the 3D Agent regression cases.

**Bare `&` and `<` in XML.** When a lexical error can be pinned to the text of `prompt` or `desc`, and replacing just that character with `&amp;` or `&lt;` makes the whole file parse, the diagnostic carries this exact fix. When it cannot be told whether the character is markup or body text, give only the position and a rewrite example. The app does not fix automatically: the fix comes from the Agent's next edit or an explicit user click to apply. Diagnostics plus a fix were chosen over lenient parsing because lenient parsing would give the same file two meanings in the app, in Git and in editors.

#### Machine fields stay out of edit text

Input summaries, take IDs, candidate takes, checkpoints and recipe history live only in `.openflow/tasks/`; Git tracks only the minimal adoption pointer or text in the [output record](#output-records). The LLM never sees or copies these values. Copying a node file does not copy outputs; when two records point to the same output, report `output_owner_conflict`.

#### Do not silently change bytes the Agent wrote

The app never rewrites a file the Agent has just written: it does not normalize the format, fix automatically, or reorder attributes. The app's own structural changes replace only the relevant fragment, with a definite and stable format, so what the Agent reads afterwards matches what it wrote, and later string replacements do not fail because the format drifted.

#### The write, validate, fix loop

- An Agent write is always published unless there is a revision conflict, a protected path was written (`.git/`, `.agent/`, `.openflow/`, `results/`) or an app-only field of the manifest was modified. A multi-file change is necessarily inconsistent in the middle, so a write is not rejected for diagnostics. A whole-file write computes a text-interval patch against the revision the Agent read and replays it on the latest revision; it counts as a revision conflict only when it overlaps a later change.
- After a write, syntax, duplicate ID, unknown parameter and broken-reference diagnostics run synchronously against the just-published content and the latest snapshot, and the results go in the same tool return: the written revision, plus `file:line:column [code] message`, with a concrete replacement suggestion where one can be given, for example 「是否想写 `@{linxiao/default}`？」 (Did you mean this reference?). Errors touched by this write are listed first, at most 20, with the omitted count and how to query further. Diagnostics that depend on media facts may be marked `pending` and queried later.
- On a revision conflict, return the current revision, the current content (with a readable fragment range when it exceeds the tool limit) and the conflicting fields, so the Agent does not retry blindly with old content.
- When the Agent changes a root ID by hand and breaks references, if two revisions of the same path uniquely prove this was a rename, offer 「修复上次改名的引用」 (fix references to the last rename); otherwise offer Relink candidates. To change a definition and every use of it, always go through `semantic_rename`.

#### No guessing

- `semantic_query` returns valid symbols, members, available selectors and usable new ID suggestions (not reserved) with short fields, supports search and pagination, and defaults to 20 entries. It accepts an optional `canvas` scope as described under [Scopes](#scopes); items carry local `address`, `scope` and `qualifiedAddress`. Entity members put `id: "default"` first, mark `is_default: true` and give the bare root `canonical_address`; alternative variants give an explicit address, and `default` never enters ID suggestions. Video frame selectors are returned in the order starting with `first`, `last`. On create and rename, the transaction still verifies uniqueness.
- `semantic_rename` is the only semantic multi-file rename tool. A node rename takes `canvas` with `from` and stays within that canvas; a global rename repairs references in every scope. The base variant's reserved ID `default` must not be used as a rename source or target.
- Inject a cheat sheet of no more than 320 tokens into the system prompt; a turn has at most 20 data cards, with at most 2,000 tokens of text in total; visual attachments follow the model's and chat's existing budget. The project overview gives the project name, the length-limited `description` (if any), per-category counts and the symbols the user explicitly selected. The description is a reference to project data; the whole file is provided only when the Agent reads it on purpose.

Query responses return `id`, `name`, `aliases` and the canonical address; matching by name or alias keeps all candidates. Entity members are ordered in the following shape.

```json
{
  "id": "linxiao",
  "name": "林霄",
  "aliases": ["Lin Xiao", "小霄"],
  "members": [
    { "id": "default", "name": "少年", "is_default": true, "canonical_address": "linxiao" },
    { "id": "elder", "name": "老年", "is_default": false, "canonical_address": "linxiao/elder" }
  ]
}
```

The cheat sheet's content is as follows; the error examples come from the conformance fixture:

| File / task | Minimal example |
|---|---|
| `openflow.toml` | Editable: `name/aliases/description/cover`, `[creative_defaults]` (aspect ratio, resolution, frame rate, language) and the paired models in `[model_defaults]`. A node override writes `<params aspect-ratio="9:16" />`. The app writes version, identity and creation source. |
| Entity | `<entity id="hero" kind="character" name="阿罗"><alias>Hero</alias><variant id="default" name="日常"><desc /></variant></entity>` |
| Generation node | `<text-gen id="draft" name="Draft"><params provider="p" model="m" /><prompt>@{hero#desc}</prompt></text-gen>` |
| Markdown | `---\nid: script\nkind: script\nname: Script\n---\n## Opening {#s1}\n@{hero}` |
| Canvas | `{"openflowCanvas":true,"version":3,"id":"main","name":"主画布","layout":{},"nodes":[]}` |
| Output | Managed by the app; do not write `results/` directly. |
| Reference | `@{hero} = @{hero/default}`; `@{script/s1}`; `@{shot02#first}`, `@{media:imports/a.mp4#last}`. Names and aliases are for querying, references write IDs; input omits the outer markup; change an ID with rename; escape `&` and `<` in XML. |

#### Structure that is easy to edit

- One object per file; files are small, lines short, nesting shallow and order stable.
- The base variant keeps the fixed ID `default`, and every alternative appearance is addressed by its own variant ID. 「设为默认」 (Set as default) is removed, which keeps base references stable and saves rewriting project-wide references when IDs would be swapped. The user can edit the base description and media.
- The main media is still the first media item in the variant: this matches the gallery's drag-to-reorder gesture, and a single media item is usually one line, so moving it costs little.
- Prompts may span multiple lines; parameters may put one attribute per line; media records stay flat. Canvas JSON is indented two spaces, has a fixed key order and never inlines large data.

### Project transactions, WAL and session undo

**Transactions.** A `ProjectTransaction` corresponds to one gesture or one explicit command and consists of a set of patches. There are four kinds of patch, each with a precondition:

| Patch | Addressing and precondition |
|---|---|
| Structured field | XML is addressed by root, member and field, Markdown front matter by key, and canvas by node ID and attribute; carries the expected old value. |
| Text interval | Addressed by interval, with the expected original text and surrounding context; used for Markdown body text, prompt body text and the Agent's text edits. |
| File create, delete, move | Carries the expected file identity and content revision (creation requires the target not to exist). |
| Media inbound, outbound | Carries the path, content hash and trash entry. |

The single-project write queue serializes transactions by authorization epoch. Every patch is validated against the file's latest revision: non-overlapping changes replay safely; overlap, a missing anchor or an unprovable position counts as a conflict. Adoption, rename and role binding re-check semantics after replay. Operations that need to scan the whole project (such as rename) also check the directory listing and watcher generation, and recompute or report when they find external changes.

**Write timing.** Creation allocates an ID and queues the write immediately; a generation node's file and layout entry are written in the same transaction. The UI updates memory first, and the new card shows 「保存中」 (Saving). Text input is merged to disk when idle for about 300 ms or on blur; a run, rename, manual save, project switch and undo all flush first. A drag writes only on release. After each viewport gesture, the final viewport is merged into local state. A failed write keeps the buffer and does not overwrite the on-disk version.

**Publishing.** A transaction that touches only one file uses `workspace`'s existing `write_checked` for atomic replacement, with no journal; this covers the great majority of typing flushes. A transaction that touches multiple files or moves media goes through the write-ahead journal:

| WAL stage | Action |
|---|---|
| Prepare | Stage the new content and the necessary before/after images or move records on the same volume, record the transaction ID, paths, file identity, revisions and fingerprints, and persist the intent and directory. Enter the decision only after every file check passes. Cancellation is possible before the decision. |
| Publish | Synchronously write the commit marker, verify and replace each file in a fixed order, then sync the affected directories. Publish the in-memory snapshot and events at once. The watcher defers reads of paths in in-flight transactions. |
| Recover | After opening the project and taking the lease, replay the journal first. Records without a commit marker discard their staged content; records with a commit marker continue idempotently from the before and after state. When content written by a third party is found, keep the file and the recovery evidence, show the recovery screen and pause writes that depend on these files. Clean up the journal only after a full publish. |
| External processes | The lease only serializes Openflow's own writes. Git, an editor or a shell may see intermediate states on disk; checked replacement, before/after revision checks and conflict preservation are the fallback, and an independent external process cannot see cross-file atomicity. |

**Undo stack.** Each open project session has one undo stack, recording in the order things happen:

- Each user gesture or command: create, delete, edit a variant, reorder media, bind a role, draw a connection, rename, adopt, restore a version, canvas operation.
- All file writes of each Agent turn, combined into one step when the turn ends, shown in the menu as 「撤销 助手修改 N 个文件」 (Undo the assistant's changes to N files).
- Consecutive text flushes of the same field or the same doc, combined into one step until focus leaves or another file changes.

Operations that do not enter the stack include viewport and panel adjustments, files changed by shell commands (learned through the watcher), Git operations and external editor changes. When focus is in a text editor, `Cmd/Ctrl+Z` undoes only that editor's own history (including IME composition), matching current rich-text behavior; when focus is not in a text editor, it acts on the project stack. Merging intervals and the trade-offs of cross-file transactions are in [Z8](#zed-reference-implementation).

Undo and redo both apply the inverse or forward patch to the latest content and go through the same publishing path. A new user action or Agent step truncates the redo stack. If any patch conflicts, the whole step does not run, its entry stays on the stack, and the app shows which file is occupied by what change; the user can choose 「丢弃此撤销项」 (Discard this undo item). A paid task is not rolled back by an undo; outputs and media in the trash can be restored with the inverse patch. The stack keeps at most 256 steps or 64 MiB of inverse patches, whichever comes first. It is cleared when the project closes; history across sessions comes from Git.

**Concurrent editing.** When the user and the Agent change different fields of the same file, they merge automatically by field. When they change the same field, the later party conflicts: the Agent receives the conflict and the current content; the user sees 「已被助手修改」 (Changed by the assistant) in the Inspector or editor, can compare the diff and then choose 「保留我的」 (Keep mine) or 「采用磁盘版本」 (Use disk version), and the revision is re-checked after the choice.

### Git commits, history and recovery

**Commits.** Creating a project is equivalent to running `git init` at the root and committing: default branch `main`, and the initial commit contains the manifest, ignore rules and an empty canvas `canvases/main.json`. No system Git installation is required.

| Trigger | Condition | Commit title |
|---|---|---|
| Create project | Always | `Initialize project` |
| Before an Agent turn writes files for the first time | Working tree has changes relative to HEAD | `Auto: before assistant edit` |
| Close project | Working tree has changes relative to HEAD | `Auto: on close` |
| Project idle for 5 minutes | Working tree has changes relative to HEAD | `Auto: on idle` |
| Before a confirmed cascade run starts | Working tree has changes relative to HEAD | `Auto: before cascade` |
| User chooses 「创建检查点」 (create checkpoint) | Changes exist; the title is editable | `Checkpoint: <title>` |
| After a version restore, the user chooses to commit | Changes exist | `Restore: <short commit ID>` |

Automatic commits use the `Openflow <openflow@localhost>` identity; manual commits use the identity from app settings, falling back to the same local identity when none is set. No diff means no commit. Before committing, flush pending write transactions and build the tree from stable file revisions. If externally staged changes, an unfinished merge or a HEAD change during that window is detected, ask the user to finish the operation outside the app and do not commit. After the commit is published, update the index entries for the paths in this commit to the new blobs, leaving other index entries unchanged, so an external `git status` reports the correct state. Publish the index and HEAD through lock files and expected reference values; after a power loss, verify against the previous and new versions recorded in the journal, and ask the user to resolve unfamiliar states. The app only reads authorized local Git objects; it rejects symlinks, submodule worktree writes and unsafe paths, and runs no repository hooks or external filters.

**Idle and cascades.** Count 5 minutes from the most recent user action in the project, the end of an Agent turn or a managed file change. A user gesture or an Agent turn still in progress does not count as idle. Check once per entry into idle. A cascade checks once after confirmation and before the first batch of tasks is dispatched; later layers reuse that checkpoint. The history panel collapses consecutive automatic checkpoints by default and lets the user expand them to browse and restore one by one; manual commits and external commits stay individually visible.

**Relationship to undo.** The two are complementary: the undo stack is in-session and fine-grained, and is cleared when the project closes; Git is cross-session persistent history at checkpoint granularity.

**Version history.** Paginate the commits reachable from the current HEAD and show title, time, author and short commit ID. Selecting a commit shows added, deleted and modified ranges in text files; the read-only preview also shows whether related media currently exists, is in the trash or has been purged. Restoring a single file or the whole project is a `ProjectTransaction` that previews first and confirms afterwards: read blobs from the selected tree, patch them onto the current revision and write them back to the working tree, and handle media; the user then decides whether to create a checkpoint. Files outside HEAD, the branch and managed directories are left alone. A whole-project restore lists the managed text that does not exist in the target version and will be deleted. With conflicts or uncommitted changes, the user can create a checkpoint first. A restore is itself undoable. The app never resets, and never runs pull, merge or checkout on the user's behalf.

**External Git operations.** Detect the Git locks and the HEAD and index changes caused by an external checkout or pull, and once they settle rescan managed files in batches; while a Git lock is held show 「更新中」 (updating), keep accepting edit buffers and check revisions before publishing. Watchers can miss events, so verify Git references and the watch generation before the window regains focus and before a commit, restore or cleanup. On a merge conflict, keep the source, recognize Git's unmerged index state, mark the conflict marker ranges in XML, Markdown and JSON, and report `git_conflict`; the affected source stays out of the runnable graph and comes back once the text is fixed and reindexed. Suppress the app's own write echoes only when path, identity and revision all match; handle Git reference changes separately.

**Media referenced by an older version no longer exists.** On restore, look up the original path and hash in the trash and restore the file along with the version when it is still there; for purged media keep the reference, show 「媒体缺失」 (media missing) and allow relinking, with the `media_purged` diagnostic. References brought back by an external checkout can also restore media from the trash with the same command: once the working tree is stable, a unique matching entry is restored automatically and ambiguous ones are left to the user.

### Media trash

**When to check.** A managed media path is immutable once assigned, so replacing an image or adopting a new take always produces a new path. These operations trigger a reference check: a variant is removed or its image replaced, a node or entity is deleted, an old take is superseded by a newly adopted one, a candidate take is not adopted.

**Reference roots.** To decide whether a file has no references, check the current manifest cover, all current symbols, all canvases, managed media in scenes, the text tree of the current Git HEAD, the inputs of running tasks and unfinished file moves in the journal. Cache the HEAD reference set by commit ID and recompute it in the background when HEAD changes. Count exactly by project-relative path; content hashes only verify, and references to different paths are never merged. Media that HEAD still references but the working tree does not stays in place and is re-evaluated after the next commit or checkout. When conflicts, corrupted files or an unreadable HEAD prevent proving zero references, defer the decision.

**Entry.** In one transaction, verify path, content hash, revision and reference generation, then move the file to `.openflow/trash/files/<trash-id>/<basename>` and write `.openflow/trash/entries/<trash-id>.json` with `version`, `original_path`, `blake3`, `size`, `reason`, `removed_at` (UTC) and, when applicable, `symbol` and the candidate ID. Items in the undo stack reference media through the trash ID and do not block entry. Undo moves the file back from the trash to its original place; new conflicts are found by the transaction-wide preflight. When the original path has been externally replaced with different content, or the trash holds several entries for the same path, emit a diagnostic and let the user choose.

**Candidate takes.** After a task ends, candidate takes that were not adopted go straight to the trash and start a 7-day clock from their entry time; the candidate UI still browses them through the trash path and shows the remaining days. Adopting a candidate take moves it back to `media/outputs/` in the same transaction and writes the output record.

**Purge.** An entry expires 7 days after it entered the trash. Check only when a project is opened or closed, never on an idle timer. Before permanent deletion, re-verify HEAD, the working tree, active tasks and the journal; entries that have been referenced again are restored or kept. Manual 「立即清空」 (empty now) shows the entry count, the bytes and the candidate takes that will break, and runs after confirmation. The undo stack is cleared when the project closes, so automatic purge never invalidates an undo item; after a manual purge, affected undo items fail with `media_purged` when executed. The trash page shows space used, reasons and remaining days. Task history offers usable previews only while the media exists; after expiry it keeps the task outcome.

### Scheduling, snapshots and the Agent

**Scheduling.** Generating a single node from the Inspector plans only that node (`AppHandle::plan_semantic_node`) and runs it in `CascadeMode::Single`: it does not add prerequisites, does not skip an up-to-date target, does not create a cascade checkpoint, and stores results only as candidate takes. When an upstream generation node is stale, the Inspector asks for confirmation once and continues with the current upstream output after approval; a recipe that cannot compile reports its diagnostic instead. Multi-target runs from the canvas run bar (`AppHandle::plan_semantic_run`) derive a deterministic layered order from the dependency graph of the selected targets, skipping reusable outputs and available locked outputs. Before confirmation the run bar lists the node count, skipped items, known quotes and unknown costs; after confirmation it binds the plan revision and source/output baselines; when a multi-layer run starts it saves a dirty working tree first, per the [checkpoint rules](#git-commits-history-and-recovery). The run bar shows one `Run` action plus a `Pause after each layer` checkbox for plans with more than one layer; when checked, the run waits after each layer for the user to choose candidate takes and adjust time markers, then recomputes the next layer. Without it, every layer is adopted and executed automatically. Actual provider prices replace the planned quote when they differ without another confirmation. A failure blocks only its downstream branches, and successful candidate takes are kept. Cancelling stops unsubmitted tasks and tries to cancel running ones. Late results are stored only as candidate takes; adoption verifies the current recipe, lock state and output baseline, and results the user explicitly selects anyway are shown as stale.

**Task records.** `.openflow/tasks/<task-id>.json` stores `project_id`, the state (pending, running, submission result unknown, ready, failed, cancelled, adopted) and the fixed provider, model, compiled text, parameters, source digest, input digest, checkpoint and candidate list. On recovery, verify `project_id` against the manifest ID first, then use the existing checkpoint and idempotent delivery under the project's permissions; never pay twice without remote confirmation. Cache entries expire and are evicted under a byte budget.

**Snapshots.** `app` consumes file batches, directory changes and media facts, updates the `Arc<SemanticSnapshot>` shared by member structure in the background, and pushes the project epoch, a monotonic version number, the snapshot and the changed paths and symbols through events. When an event is missed, the project switches or a panel reopens, read the current value with `semantic_snapshot()`; discard results from older tasks. The UI synchronously reads precomputed search forms (normalized name, aliases, ID, summary/description detail, every heteronym full-pinyin form capped at eight alternatives and initial form with syllable boundaries, and an ASCII presence mask), runs one `SearchMatcher` pass over every candidate, and ranks by best tier: exact normalized name/alias/ID, name/alias/ID prefix, full-pinyin or initials prefix, name/alias substring including CJK, pinyin match at a syllable boundary, `nucleo-matcher` fuzzy match, then summary/description substring. Mixed or CJK queries are converted to pinyin and matched in the pinyin tiers, below every direct character match on the actual characters; converted-pinyin matches keep their pinyin tier order below those. Within a tier, ties rank recent canonical addresses first (`CompletionQuery::with_recency`), then earlier match positions and shorter names, then pinyin-aware display order (pinyin form then name); for a top-level query nested members rank below roots in the same tier, and an empty query lists recent items first with the rest in pinyin-aware order. The matcher reuses its buffers and respects the caller limit, up to 200 results for the mention picker ([Z3](#zed-reference-implementation), [Z6](#zed-reference-implementation)); `CompletionItem` carries the label's matched char ranges and a pinyin-only flag, and non-snapshot mention candidates (canvas images, templates, canvas files and node outputs) use the same shared `SearchForms`, `SearchQuery` and `SearchMatcher` functions. Hover, diagnostics and underlines use the same snapshot and check the source revision. Thumbnails and frame previews are requested by path, version and size, with a placeholder shown first. Typing scans inside the edit block first, and background compilation updates the actual result. Rendering does no I/O and compiles nothing. Indexing covers all managed files whether they are open or not; changes under `.openflow/` do not trigger semantic updates.

**Agent.** Add revision checks, transactions and diagnostic returns to the cross-platform workspace file tools (`write` and `edit` in `adapters/canvas_tools.rs`), instead of putting that part in the macOS-only execution host. On macOS the patch tool's writes go through the same entry point. Shell changes within permissions are learned through the watcher. The new semantic tools are only query and rename; the existing canvas tools stay for layout and generation-node creation and deletion, and their commands also go through project transactions. References in Agent messages freeze data cards and authorized media per turn. References in model replies are diagnosed first and applied to nodes only when the user explicitly does so. Project sessions move from `.agent/sessions/` to `.openflow/sessions/`, and attachments and mention snapshots move from `.agent/attachments/` and `assets/chat/` to `.openflow/attachments/`; project instructions and skills stay in `.agent/`.

### User experience and interaction flows

The editor, history and previews follow the same [reference sources and UI presentation](#reference-source-and-interface-presentation) contract.

Follow [LAYOUT](../../design/LAYOUT.md), [PATTERNS](../../design/PATTERNS.md), [SCREENS](../../design/SCREENS.md) and [UX_GUIDELINES](../../design/UX_GUIDELINES.md), using shared controls, the theme, existing drag thresholds, focus rules and localization. The panel, completion menu, Chip and search list follow [Z9, Z1, Z2, Z10](#zed-reference-implementation) respectively. Editing always happens in the docked area; only operations that need confirmation use an overlay.

#### Layout and sizing

| Area | Rule |
|---|---|
| Left column | Tabs: Files, Outline, Assets, Skills, Library. 「素材」 (Assets) browses only raw media files (the project's `media/imports/` and the global asset library); 「库」 (Library) lists global semantic objects (entities and documents) with an ID. The Library tab remembers its width separately: default 280, range 220–420. Other tabs keep 180–420 with a default of 232. |
| Right column | Tabs: Inspector, Assistant. Width 320–640, default 400; width and current tab are remembered per project. Creating, double-clicking or selecting a generation card switches to the Inspector automatically; a running turn in the Assistant is unaffected and does not steal focus. |
| Center | At least 420. |
| 960×700 | The sum of the three minimum widths (220 + 420 + 320) plus the dividers already exceeds 960, so the left column collapses automatically while the Inspector is open, leaving about 640 for the center and 320 for the Inspector. In that state the Library opened with `Cmd/Ctrl+B` or the command palette appears as an overlay under the existing Compact rules; starting a drag from the Library collapses the overlay and reveals the canvas. When the Inspector closes, the auto-collapsed left column comes back. Panels the user collapsed manually never reopen automatically. |
| Inspector vertical | A window 700 high leaves about 598 after the 44 top bar, 34 tab strip and 24 status bar. The entity editor stacks: name and category 72, variant tabs 34, description about 120, two-column media grid about 290, 「被 N 处引用」 (referenced N times) 40, about 556 in total; it scrolls as a whole when it overflows. |

#### Flows

| Flow | Entry point, actions and result | State and keyboard |
|---|---|---|
| Create project | The new-project form collects a name, an optional description, an empty target directory and creative defaults. Aspect ratio, resolution and frame rate are prefilled with 16:9, 1080p and 24 fps; the language is prefilled with the current UI language. | After the fields and the directory validate, the app creates the manifest, the initial canvas and a Git commit, and the project appears in recent projects. |
| Home project card | Shows the name, optional description and cover from the manifest of an authorized project. Without a cover, or when the file is missing or fails to decode, it shows a generated cover seeded from the project ID. | When the directory is unavailable, it keeps the registered name and last-opened time and offers a relocate entry point. |
| Browse the Library | 「库」 (Library) in the left column. The top holds category filters (each entity category, doc) and a search box that supports Chinese, full pinyin and initials; below is a virtualized grid of thumbnail cards. | Empty Library: two entry points, 「新建实体」 (new entity) and 「导入图片」 (import image). No results: 「清除筛选」 (clear filters). Refresh keeps the current selection; thumbnails show a placeholder first. Arrow keys move between cards, Enter opens the Inspector. |
| Quick create in the Library | Click 「新建」 (new) or 「新建实体」 (new entity) in the command palette to expand a row at the top of the Library: name, category Chip, image drop area. Enter writes the file and creates the card, selects it, switches to the Inspector and focuses the name. | With an empty name, Enter is unavailable and a hint appears. Escape collapses the row and keeps the search term. While writing, the card shows 「保存中」 (saving) and announces it to assistive technology. Without a pointer, Space in the drop area opens the file picker. |
| Drop images to batch create | Drag system images onto the Library; names are prefilled from the file names and the current category, and after confirmation each image creates one entity. | Each item shows importing, an ID conflict (a suffix is added automatically) or the failure reason, and failed items can be retried. Keyboard users multi-select in the file picker. |
| Inspector entity editing | In order: name and category, inline-editable aliases, variant tabs, description, media grid, 「被 N 处引用」 (referenced N times). The base variant tab is pinned first and allows editing the display name, description and media, but cannot be deleted and its ID cannot change; alternate variants can be renamed and deleted. The description is written on blur or after 300 ms idle, dragging media reorders it, and the first item is the primary image. | Multi-select shows the count and batch operations. The media grid's keyboard menu offers move up, move down and set as primary image. Save state appears in the panel title; on conflict it shows 「已被助手修改」 (modified by the Assistant) and offers compare, keep mine and take the disk version. Leave the selected item only after committing the buffer. |
| Create from the Library | Drag a Library entity, document, or generation node card (or the Inspector header icon or category tag) onto empty canvas space to create a generation node at the drop point (world coordinates) with the object bound or referenced; dragging a multi-selection creates nodes in a row at the drop point in Library order, as one undo step. Dropping other Library categories shows an invalid-drop notice. | Keyboard: with cards selected, copy and paste on the canvas. The drop target highlights what will happen; Escape or a refused drop writes nothing. |
| Drop into a prompt | Drop onto any prompt or doc editor to write a reference Chip at the insertion point; drop onto the body of a generation card to append a reference at the end of its prompt, previewing the change first; drop onto an input handle to open the role selector. | Typing `@` in the editor gives the same result. |
| Create on the canvas | The B2 menu, a double-click on empty space or the keyboard opens 「添加节点」 (add node) with the 「媒体」 (media) submenu for plain media nodes and import, plus the generation node entries; creating a generation node writes its XML and layout entry in one transaction and opens the Inspector. Dragging system images, video or audio onto the canvas imports them directly as plain media nodes. Entities are created from the Library. | Cancelling midway leaves no half transaction. |
| Edit a generation node | The card shows the name, type, currently adopted result, state and run button; a placeholder appears while there is no result. The Inspector builds its form from the parameter schema of the selected model and, after a model change, marks fields that are no longer compatible and offers a fix. The prompt editor has Chips, jump to source, inline diagnostics and 「预览编译结果」 (preview compiled result): the actual text, bound slots and reasons for unbound ones. | After a recipe change the old result can still be previewed and the state becomes 「过时」 (stale). Click the state badge to see the reason: its own recipe changed, or which upstream is waiting for an update. The lock badge means a cascade skips it and adoption needs an unlock first; unlocking re-evaluates it and never runs it automatically. |
| Choose a candidate take | The card shows running, awaiting verification, awaiting choice or failed, with the retries that are available. Open the candidate strip: for each candidate take, a preview, time, cost, remaining days in the trash and 「采纳」 (adopt). Adoption updates every derived card showing the node and enters the undo stack. | Arrow keys switch candidate takes, Enter adopts. |
| Multi-node run | The run bar first lists affected nodes, items skipped as reusable or locked, and costs, then offers `Run` and, for plans with more than one layer, the `Pause after each layer` checkbox. Checking it stops after each layer and allows continue, cancel, choosing candidate takes and adjusting time markers. Single-node generation from the Inspector stays in the Inspector and asks for one confirmation when an upstream result is stale. | Skipped and blocked reasons are shown, and clicking one locates the node. |
| Names and IDs | The Inspector edits `name` and aliases inline and shows the ID separately; objects that allow renaming offer 「改 ID」 (change ID), while the project UUID and the base variant ID are read-only. The canvas list and file tree lead with the name and show the real ID or path on a second line or in a hint. A created file takes the object ID, and the suggested project package name takes an ASCII short form of the project name; the user can still choose an explicit export path in the system save panel. | A normal rename only updates the definition; 「改 ID」 first previews the references and physical file names that will change, then runs `semantic_rename` after confirmation. Copy path returns the actual path; unmanaged files keep using filesystem operations. |
| Broken link repair | A card whose target is missing shows the ID and 「重新链接」 (relink); missing media shows the path plus 「从回收站恢复」 (restore from trash) when the entry still exists, or 「替换」 (replace). Relinking opens a candidate list filtered by type, with 「只改这张卡」 (change only this card) and 「改所有引用」 (change all references) as two entry points. | Deleting a canvas generation card trashes the node file and its results in one undoable transaction and asks for confirmation when references exist; deleting a semantic source from the Library shows the reference count and offers undo afterwards. |
| Doc editing | Open a doc from the Library or the file tree into a center tab; source and rich-text modes share reference Chips. Typing `@` opens completion: up and down preview, `/` enters members, `#` picks a built-in selector, Enter inserts, Escape returns to the original focus. | An invalid reference shows valid alternatives; `@{` inside a code region stays literal. |
| Work with the Assistant | 「发送到助手」 (send to Assistant) in the Inspector adds the current object to the Assistant's input draft and switches to the Assistant tab. References in Assistant replies can be previewed; applying them to nodes needs user confirmation. The Library, canvas and editor use the same set of addresses; no jump interrupts typing in progress. | — |
| Version history and trash | 「版本历史」 (version history) for Git checkpoints and 「对话历史」 (conversation history) for Assistant sessions are two separate entry points in the top bar. Version history lists checkpoints in a docked panel, collapses consecutive automatic checkpoints by default, opens read-only diffs and lets the user choose the restore scope; the trash shows space used, reasons and remaining days, and supports single-item restore and empty-after-confirmation. | Everything works from the keyboard; a restore can be undone. |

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
pub struct FileTextEdits { }
pub struct FreshnessInput { }

#[non_exhaustive]
pub enum NodeCompileState {
    Pending,
    Invalid,
    Ready {
        fingerprint: String,
        legacy_fingerprint: Option<String>,
        content_bound: bool,
    },
}

#[non_exhaustive]
pub enum OutputVerification {
    Missing,
    Unverified,
    Verified,
    Mismatched,
}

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
pub fn compile_prompt_for_preview(snapshot: &SemanticSnapshot, node: &SymbolId, schema: &ModelSchema, facts: &MediaFacts, prompt: &str) -> CompileResult;
pub fn plan_rename(snapshot: &SemanticSnapshot, from: &RenameSubject, to: &SymbolId) -> Result<RenamePlan, Diagnostic>;
pub fn plan_reference_repair(snapshot: &SemanticSnapshot, from: &SymbolId, to: &SymbolId) -> Result<Vec<FileTextEdits>, Diagnostic>;
pub fn check_manifest_agent_write(before: &str, after: &str, revision: &str) -> Result<(), Vec<Diagnostic>>;
pub fn plan_run(snapshot: &SemanticSnapshot, targets: &[SymbolId]) -> Result<RunLayers, Diagnostic>;
```

| Public value | Read/write contract |
|---|---|
| `SourceFile`, `FileDelta` | `SourceFile::new(path: String, revision: String, bytes: Arc<[u8]>) -> Self`, `FileDelta::remove(path: String) -> Self`. A delta contains the valid source, diagnostics for an invalid source, or a removal. `MarkdownSourceView` holds the front matter fields, headings, anchors and scannable body ranges of the same revision. |
| `SpannedReference`, `Target` | Exposes the raw text, the segment ranges and the canonical address, or the primary error and the expected token. `Target::as_str(&self) -> &str` returns the canonical address. |
| `SemanticUpdate` | File additions and removals, directory revisions, media fact results and freshness inputs in one consistent batch. A result carries the version of the original request; the caller discards stale values. `with_freshness_input` attaches a node's current freshness input and `without_freshness_input` removes one. |
| `SemanticSnapshot` | `version(&self) -> u64`, `diagnostics(&self, path: &str) -> &[Diagnostic]`, `references(&self, target: &Target) -> &[Usage]`, `freshness(&self, node: &SymbolId) -> Option<Freshness>`, `symbols(&self) -> impl Iterator<Item = &SymbolRow>`. A usage item contains the origin, the range, the role and the target. Freshness compares the supplied `FreshnessInput` with the adopted output record and keeps lock-aware dependency propagation; duplicate IDs and output-owner conflicts are `Invalid`. |
| `FreshnessInput`, `NodeCompileState`, `OutputVerification` | `FreshnessInput::new(node: SymbolId, compile: NodeCompileState, output: OutputVerification) -> Self` and `with_run_fingerprint(fingerprint: impl Into<String>) -> Self`. `NodeCompileState::ready(fingerprint: impl Into<String>) -> Self` wraps a current content-bound compile fingerprint, `NodeCompileState::unbound` marks a plan that is suitable only for previews, `with_legacy_fingerprint` adds the current compile's legacy v1 fingerprint, and `Pending` or `Invalid` block reuse. `OutputVerification` reports whether the observed output bytes match the recorded run digest. `freshness` returns `Fresh` only when the current fingerprint or its legacy v1 fingerprint equals the run fingerprint, the plan is content-bound and the output is `Verified`; a fingerprint or output mismatch is `Stale`, and a missing run record or unbound plan is `UnverifiedOutput`. |
| `CompletionQuery`, `CompletionItem` | `CompletionQuery::new(source: &str, cursor_byte: usize, limit: usize) -> Self` and `.with_recency(recent: &[String]) -> Self`, where recent holds canonical addresses most recent first. `CompletionItem` contains the insertion range, the canonical address, the label, the category, the matched segments, `match_ranges()` char ranges of the label, `pinyin_only()`, and the preview descriptor. `SearchForms::for_candidate(name, aliases, id, detail)`, `SearchQuery::new(query)` and `SearchMatcher::match_forms(forms, query)` expose the shared tier matcher and return `SearchMatch` with `score()`, `label_ranges()`, `pinyin_only()` and `matched()`. An invalid cursor offset returns an empty list. |
| `ResolvedTarget`, `RenamePlan`, `RunLayers` | A target provides display information, the definition location and the projection. A rename plan gives the minimal source changes with their expected revisions; `app` adds the canvas and output record usages. A canvas ID rename also goes through this tool: the transaction changes the root ID and file names and rekeys project-local state and open tabs; canvas IDs do not enter the DSL root namespace. A run plan provides ordered node IDs and the reasons for reuse and skipping. |
| `ModelSchema` | Consists of the model selection, mode, catalog version, parameter rules, composition constraints, input roles and capacity limits, plus a cached canonical schema-content digest used by compile fingerprint v2; the catalog version participates only in legacy v1 fingerprints. Generation and preview use the same adapter version. |
| `MediaFacts`, `MediaFactRequest` | A request consists of a path, a revision and a fact category; the result is a subset of MIME, size, source digest, dimensions, duration and frame schedule, or a typed error. |
| `ReferenceEffect` | Outputs `PromptPart` text or slot fragments, candidate slots with their fallback order, parameter effects and diagnostics. A candidate slot carries its role, source identity, transformation and whether it is required. |
| `CompilePlan` | `node(&self) -> &SymbolId`, `fingerprint(&self) -> &str`, `legacy_fingerprint(&self) -> &str`, `matches_recorded(&self, recorded: &str) -> bool`, `content_bound(&self) -> bool`, `prompt(&self) -> &[PromptPart]`, `slots(&self) -> &[BoundSlot]`, `params(&self) -> &TypedParams`, `diagnostics(&self) -> &[Diagnostic]`. `fingerprint` is the v2 content digest; `legacy_fingerprint` is the v1 digest with the current catalog version; `matches_recorded` accepts either. A slot contains its index, role, source chain, transformation and expected digest. `content_bound` is true only when every selected media and text output contributed its observed content identity to the fingerprint. |
| `compile_prompt_for_preview` | Compiles `prompt` as the prompt override for `node` in preview mode without writing the node. Reference scanning and slot assignment use the override text; parameters, schema, input bindings, media facts and diagnostics follow the same path as `compile`. A bare `@{entity}` binds the primary image slot when the model accepts it, while `@{entity#desc}` expands the exact description only and binds no image slot. `app` re-exports it through `app::contracts` for prompt preview and validation. |
| `Diagnostic` | The diagnostic code, severity, UTF-8 half-open range, file revision, related items and an optional point fix. The tool layer converts this to 1-based line and column. |

- `check_manifest_agent_write` compares only the root app-owned manifest values (`schema_version`, `id`, `created_at`, `created_with`) by typed semantics. A removed, duplicated, nested-shadowed or changed app-owned field returns `manifest.read_only_field` with its field span. A parseable manifest with invalid editable content passes and is reported by `parse_manifest`; unparseable text fails closed with the TOML diagnostic and an explicit protected-field verification reason.
- `plan_reference_repair` returns source edits for every raw usage of the replaced root ID, including usages that no longer resolve, while preserving selectors and exact byte ranges. It rewrites only when the old root is absent, the new root is unique and the relocated target resolves; ambiguous or stale roots return a diagnostic and no edits.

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

- `app` re-exports `SemanticSnapshot`, `compile_prompt_for_preview` and the language service functions (completion, hover, definition, code action) to `ui`; `ui` calls them synchronously on the main thread and only performs bounded queries.
- `preview_compilation` finishes only after `app` has collected the media facts, and its result is always `Ready` or `Invalid`.
- `ProjectTransaction::new(project, patches)` takes the project epoch and ordered patches; patch shapes are in [project transactions](#project-transactions-wal-and-session-undo). A receipt contains the transaction ID, version, affected paths and undo/redo state.
- A quote carries the run scope, the upstream and downstream versions and its expiry time. Version history paginates from a fixed HEAD cursor. A restore plan carries the target commit, expected version, added and removed text and media disposition. The trash list carries usage, status and expiry time (UTC); a purge approval contains the project, the entries and the digest at confirmation.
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
- [previz](previz.md) scene files move to `scenes/<scene-id>/scene.json`.

## Acceptance and testing

- The base manifest fixture is [valid.toml](../../migration/fixtures/project-manifest/valid.toml). Each case in [cases.toml](../../migration/fixtures/project-manifest/cases.toml) replaces one line independently and checks the diagnostic code and field. Coverage includes valid fields, unknown keys and versions, missing and invalid IDs, dates, out-of-range covers, invalid defaults, half model pairs and misplaced local state. Also verify copies and relocation of registered IDs, legacy task isolation, missing-cover fallback, and that only recipes using the defaults are invalidated.
- Snapshot valid and invalid samples of XML, Markdown, manifests, output records and the canvas, covering ranges with Unicode and escapes, code region exclusion, path and ID ambiguity, member renames and file moves. Opening a legacy project writes nothing.
- Every row of the policy table and every consumer has an `insta` snapshot, covering visual switches, glossary, duplicate references, audio modes, capacity and fallback; a fake provider compares preview with the actual request. Exceeding a budget commits nothing. A prompt override compiled through `compile_prompt_for_preview` produces the same prompt text, slots and diagnostics as compiling the same prompt saved on the node, including bare `@{entity}` versus `@{entity#desc}`, and never writes the node.
- Test VFR, last frames and clips on three platforms. Staleness checks decode nothing; editing an unrelated variant, digest, time marker label or canvas layout does not make unrelated nodes stale. A watcher replacement with identical metadata invalidates the digest. When a source file has a syntax error, references still resolve against the last valid version, and dependent nodes show `upstream_source_invalid`.
- Inject a crash at every WAL step; test overlapping and non-overlapping external edits, renames of a canvas that is not open, cross-panel undo, Agent turn undo, Git locks and conflict markers, and version restore. Power-loss recovery never publishes half a batch of events. Test in an environment without system Git, verifying HEAD reference protection, expiry and manual purge, with all still-referenced media retained.
- Simulate an unknown paid response, restart recovery, late tasks, branch failure and cancellation, and confirm that nothing is submitted twice. Verify adopting and undoing a candidate take, reference counts and remaining days before reclamation.
- UI integration covers keyboard and IME, instant creation, dragging a prompt in, multi-select, focus in a narrow window, switching between the Inspector and the assistant, trash and version history, and events lagging their version. Generate the relevant snapshots in en and zh-CN, light and dark themes, at 1280 wide and 960×700.

Performance is measured as p95 in release builds: macOS on Apple Silicon with an SSD, Windows and Linux on CI reference machines, reported separately. Fixtures contain 5,000 files / 20 MiB of text, 5,000 symbols, and a stress group of 30,000 members.

| Budget | Verification method |
|---|---|
| Completion: 5k symbols <2 ms, 30k members ≤5 ms | Replay 1,000 Chinese, path, full-pinyin and initial-letter queries, at most 200 results each, including cursor parsing and ranking, with no I/O. |
| Hover and diagnostic queries <1 ms | The same fixture, one query. |
| Open a project with 5k files: first snapshot cold ≤1.5 s, warm ≤600 ms, resident increment ≤96 MiB | Record cold and warm separately, including Markdown and XML, without hashing or decoding media. After reading the manifest and finishing journal recovery, show an interactive shell within 100 ms. |
| Single-file incremental update ≤20 ms; 5k reverse fan-out ≤250 ms | The first is a file under 16 KiB affecting at most 50 nodes; the second is a full fan-out stress run. Record the number of cloned records, shared unchanged records and the effect on UI frames. |
| Single-node compile (facts cached) ≤5 ms | A node with 50 references and 16 slots. |
| Input echo ≤16.7 ms; small file to disk ≤50 ms | File under 16 KiB, timed from 300 ms after typing stops, including directory sync. With an injected 250 ms disk stall, input echo still completes within the next frame. |
| Repeated staleness queries read no media | Count bytes read, fact probes and frame decodes per file. Compare cold read speed of SHA-256 and BLAKE3 on 16 KiB and 1 GiB corpora. |
| DSL: one reference <2 µs; sparse 1 MiB text scan <0.8 ms | Criterion, over valid and erroneous samples; with doubled input densely filled with `@{`, record time and memory and check linearity. |

## Implementation plan

The baseline is `c90e88e`, with paths relative to the repository root. Tests marked new are created with their task. Each task edits only the files it lists; within a phase, tasks with different dependencies and no overlapping files can run in parallel. Old and new paths coexist until 5A, which switches over in one step and deletes the old code, so `cargo test --workspace` keeps passing after every merged task. Every dependency change touches `Cargo.lock`, so only tasks that list `Cargo.lock` may add or remove dependencies, and those tasks run serially along the dependency chain.

Difficulty: hard means cross-module, new public interfaces, concurrency or performance-critical work; the rest are simple. The see-Zn note in a task points to [the Zed reference implementation](#zed-reference-implementation); GPL/AGPL lines can inform the design only and must not be copied.

| Task | Difficulty and dependencies | File ownership and delivery | Independent verification |
|---|---|---|---|
| 0A LLM editing evaluation | Simple; none | Add a minimal `crates/project-model`, evaluation dependencies in `Cargo.lock`, `docs/migration/evals/project-model/{tasks.md,cases.json,fixtures/,sheets/,runs/,results.md,run.py}`, `crates/project-model/{tests/format_eval.rs,tests/evaluation/,tests/fixtures/evaluation/,examples/format_diagnostics.rs}`. Single-model evaluation with model runs separate from parsing and scoring; the scoring tests and repair diagnostics share the parser. | `cargo test -p project-model --test integration format_eval::` reproduces `results.md` from the records; XML was settled from the complete first round (decision 14). |
| 1A Core formats | Hard; 0A | `Cargo.toml`, `Cargo.lock`, extending `crates/project-model/Cargo.toml` and `src/project_model.rs`, adding `src/schema.rs` and `src/contracts.rs`. Register core implementation dependencies (including `pinyin`, `deunicode`, `blake3`, `nucleo-matcher` and test dependencies). Strict manifest schema, creative defaults and paired models, fixed base variant, entity and node XML, output records, UUID v7 project IDs, semantic object ID transliteration, name and alias schema, and ASCII file names in every namespace. | Add `crates/project-model/tests/formats.rs` and manifest conformance fixture snapshots; `cargo test -p project-model --test integration formats::`. |
| 1B DSL | Hard; 1A | Add `crates/project-model/src/syntax.rs`, `tests/reference_language.rs`, `tests/reference_examples.json`, `benches/references.rs`, `fuzz/Cargo.toml`, `fuzz/fuzz_targets/references.rs`; modify `src/project_model.rs` to wire them in. | `cargo test -p project-model --test integration reference_language::`; `cargo bench -p project-model --bench references`; run `cargo fuzz run references` in the fuzz directory. |
| 1C Markdown source ranges | Hard; 1A (lockfile order) | `Cargo.toml`, `Cargo.lock`, `crates/text/Cargo.toml`, `crates/text/src/text.rs`, `crates/text/src/contracts.rs`, adding `crates/text/src/markdown.rs`. Use mdast positions from `markdown =1.0.0` and `yaml-rust2` to return front matter, heading anchors and scannable ranges. | `cargo test -p text`, covering front matter, anchors and code region skipping. |
| 2A Workspace transactions | Hard; none | `crates/workspace/src/{workspace,files,operations,contracts,watch,settings}.rs`, adding `crates/workspace/src/journal.rs` and `crates/workspace/tests/project_journal.rs`. Stable directory manifests, multi-file publication, revisions, recovery and fault injection. Provide checked reads and writes for project ID registration and local state. See Z7. | `cargo test -p workspace --test integration project_journal::`, covering sync, restart and external replacement. |
| 2B Local Git | Hard; 2A, 1C | `Cargo.toml`, `Cargo.lock`, `crates/workspace/Cargo.toml`, `crates/workspace/src/{workspace,contracts,watch}.rs`, adding `crates/workspace/src/repository.rs` and `crates/workspace/tests/project_repository.rs`. Z11 only describes the differences from Zed. | `cargo test -p workspace --test integration project_repository::`, running init, commit, index update, history, blob read and external lock tests on three platforms with no Git on PATH. |
| 2C Compilation, dependency graph and language service | Hard; 1B | `crates/project-model/src/{project_model,contracts}.rs`, adding `src/{compiler,graph,language}.rs`, `tests/compile_policy.rs`, `benches/semantic_snapshot.rs` and policy snapshots. Inherit creative defaults per field, determine the content language, the base variant alias and cross-source frame reference dependencies. See Z3, Z4, Z5, Z6. | `cargo test -p project-model --test integration compile_policy::`; `cargo bench -p project-model --bench semantic_snapshot`. |
| 2D Media facts | Hard; none | `crates/media/src/{media,playback,contracts}.rs`, `crates/media/src/playback/{macos,windows,linux}.rs`, adding `crates/media/tests/semantic_media.rs`. | `cargo test -p media --test integration semantic_media::`, with real fixtures and fake backends on each platform, covering VFR, edit lists, black frames and duplicate frames. |
| 2E Provider parameter schema and slot rendering | Hard; 2C | `crates/providers/src/{providers,contracts,media,builtin,template}.rs`, adding `crates/providers/tests/semantic_requests.rs`. The first full parameter schema covers built-in adapters; plugins declare models in their manifest, and undeclared models cannot generate. `model_catalog.json` is only a text-model catalog and does not change. | `cargo test -p providers --test integration semantic_requests::`, verifying inheritance and override validation in the parameter schema, invalid default diagnostics and neutral fragment rendering. |
| 2F Canvas version 3 | Hard; none | `crates/canvas/src/{canvas,contracts,document,clipboard,session,structure,layout,query}.rs`, adding `crates/canvas/tests/semantic_canvas.rs`. Add version 3 documents, layout plus free-form node kinds and view patches; layout accepts externally supplied projection lines; the viewport moves to local project state. | `cargo test -p canvas --test integration semantic_canvas::`. |
| 3A Project sessions, snapshots and transactions | Hard; 2B, 2C, 2F | `Cargo.lock`, `crates/app/Cargo.toml`, `crates/app/src/{app,contracts,runtime,project,project_checks,project_library,project_overview,watcher,documents,operations,save,canvas_slot,text_search}.rs`, `crates/app/src/adapters/{project_clone,project_export}.rs`, adding `crates/app/src/{semantic,project_transaction}.rs` and `crates/app/tests/semantic_transactions.rs`. Create the canonical manifest, register and restore projects by ID, and handle copies and relocation. Manage local state, cover fallback, snapshots, transactions, the undo stack and watcher echo suppression. See Z6, Z7, Z8. | `cargo test -p app --test integration semantic_transactions::`: copy identity and lease, manifest field revisions, external edits, event versions and journal replay. |
| 3B Version history and trash | Hard; 3A | `crates/app/src/{app,contracts}.rs`, adding `crates/app/src/{project_history,project_trash}.rs` and `crates/app/tests/semantic_history.rs`. The four automatic triggers from decision 10, manual checkpoints, history, restore, and moving entries into the trash and purging them. | `cargo test -p app --test integration semantic_history::`: the four automatic triggers commit only a dirty worktree, idle timing and a cascade checks only once, manifest cover and HEAD reference protection, expiry, manual purge, and retrieving media from the trash on restore. |
| 3C Generation wiring | Hard; 3B, 2D, 2E | `crates/app/src/{contracts,canvas_run,media_generation,tasks,asset_library,platform_entry}.rs`, `crates/app/src/adapters/{media_checkpoint,media_provider_plugin,task_checkpoint_sink}.rs`, adding `crates/app/tests/semantic_generation.rs`. Media fact collection, compilation, quote, both cascades, candidate takes and adoption, and task record validation by project ID. | `cargo test -p app --test integration semantic_generation::`: fake provider, take ownership, both cascades, when candidate takes arrive, and no duplicate submissions. |
| 3D Agent wiring | Hard; 3C | `crates/app/src/{adapters,agent_queries,contracts}.rs`, `crates/app/src/adapters/{execution_host,tool_provider,canvas_tools,session_store,attachment_store}.rs`, adding `crates/app/src/adapters/semantic_tools.rs`; `crates/agent/src/{contracts,turn,context,attachments,execution,patch}.rs`; adding `crates/app/tests/semantic_agent.rs`. | `cargo test -p app --test integration semantic_agent::`: raw byte preservation, revision conflicts, protected paths and manifest fields, turn undo, project description context, data cards and tool returns; replay recorded cross-file edits (add a node that references an entity, copy a node, fix references after changing the root ID by hand) and check the diagnostics in the same turn. |
| 4A Workspace shell, Library and entity Inspector | Hard; 3A | `crates/ui/src/workspace.rs`, `crates/ui/src/workspace/{workspace,file_tree}.rs`, `crates/ui/src/home/{home,new_project,projects}.rs`, `crates/ui/src/state/app_state.rs`, `crates/ui/src/shell/{root,menu_and_window,command_palette}.rs`, adding `crates/ui/src/workspace/{semantic_library,semantic_inspector}.rs` and `crates/ui/tests/semantic_workspace.rs`. `crates/ui/locales/{workspace,home,projects,file_tree}.yml`. Creation form, home cover and description, duplicate ID handling, local UI state, fixed base variant tabs, name and alias editing, and ID paths in the file tree. See Z9, Z10. | `cargo test -p ui --test integration semantic_workspace::`: project creation presets and validation, home cover fallback, tab width memory, 960×700 collapse, keyboard paths. |
| 4B Reference editor | Hard; 3D | `library/rich-text/src/{contracts,editor,document}.rs`, `crates/ui/src/{design,document}.rs`, `crates/ui/src/document/panel.rs`, `crates/ui/src/agent/{composer,transcript}.rs`, `docs/design/COMPONENTS.md`, `crates/ui/locales/{document,agent,agent_transcript}.yml`, adding `crates/ui/src/design/mention_picker.rs`, `crates/ui/locales/semantic_diagnostics.yml` (all `project_model.*` diagnostic strings) and `crates/ui/tests/semantic_mentions.rs`. Shared atomic source decorations, name-first completion, source toggle, clipboard and find/replace, accessibility labels and read-only transcript presentation. See Z1, Z2. | `cargo test -p ui --test integration semantic_mentions::` and `cargo test -p rich-text`: keyboard navigation and atomic deletion, partial selection, IME, clipboard round trip, find/replace protection, source toggle, accessibility names and per-key render budget. |
| 4C Canvas and generation cards | Hard; 4A, 4B, 3C | `crates/ui/src/canvas.rs`, `crates/ui/src/canvas/{panel,projection,nodes,node_card}.rs`, `crates/ui/src/canvas/nodes/{basic,generation,media_nodes,previz}.rs`, `crates/ui/src/workspace/semantic_inspector.rs` (generation node form), `crates/ui/locales/{canvas,canvas_nodes,scene}.yml`, adding `crates/ui/src/canvas/nodes/semantic.rs` and `crates/ui/tests/semantic_canvas.rs`. | `cargo test -p ui --test integration semantic_canvas::`: projection lines, role selection, layout persistence, derived generation cards, delete trash and paste cloning, status badges, candidate bar, run bar. |
| 4D Version history and trash UI | Simple; 4A, 3B | `crates/ui/src/workspace.rs`, `crates/ui/src/workspace/workspace.rs`, adding `crates/ui/src/workspace/{project_history,project_trash}.rs`, `crates/ui/locales/project_history.yml` and `crates/ui/tests/semantic_history_ui.rs`. History collapses consecutive automatic checkpoints by default. No file overlap with 4C, so the tasks can run in parallel. | `cargo test -p ui --test integration semantic_history_ui::`. |
| 4E UI snapshots | Simple; 4C, 4D, 4F | `crates/ui/examples/ui_snapshot.rs`. Each UI task carries its own localization keys: each task edits only the `crates/ui/locales/*.yml` files listed above, so the `i18n` test passes on merge; legacy string keys are found in `resources/i18n/`. | `cargo test -p ui --test integration -- style_hygiene:: i18n::`; generate snapshots of the workspace, B2, Inspector, Library, version history and trash per the UI guide. |
| 4F Legacy project AI migration guide | Hard; 3B, 3D, 4A | Add `resources/skills/project-migration/SKILL.md`, `crates/app/tests/project_migration.rs` and `crates/app/tests/fixtures/project_migration/`; modify `crates/app/src/{project,project_checks,project_library,contracts}.rs`, `crates/app/src/adapters/{execution_host,tool_provider}.rs`, `crates/ui/src/home/{home,new_project,projects}.rs` and `crates/ui/locales/{home,projects}.yml`. Wire the legacy format error dialog, Agent authorization and migration result confirmation, reusing the import and adoption transactions. | `cargo test -p app --test integration project_migration::`: replay a migration, check the new project diagnostics, media and Git checkpoints, and assert zero writes across the whole legacy directory tree. |
| 5A Cutover and deletion | Hard; all (including 4F) | Enable the new format and delete the legacy paths listed in the next section and the open-in-place cases. Per decision 2, rewrite Data compatibility and Required coverage in `crates/AGENTS.md`, `docs/migration/AGENTS.md` and the module compatibility and acceptance rules it links: refuse to open a legacy project in place and use the built-in guide for read-only AI migration. | `cargo test --workspace`; zero writes when a legacy project is refused, and the recorded guide cases pass. |

Every task runs the repository's `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- --deny warnings` and its own tests; 5A runs `cargo test --workspace` last. Check free disk space before building, and clean build output per the workspace rules after verification.

### Legacy paths deleted at cutover

- In `crates/canvas/src/document.rs`, the unversioned legacy format acceptance and lenient parsing `parse_legacy_json`; the local undo and redo stacks in `session.rs`; the `canvasGroup` type written by `structure.rs`; the rewriting of `referenceOrder`, `promptModel` and `mediaTask` and the node asset directory moves in `clipboard.rs`; canvas connection storage, `Connect`-style commands and connection queries; serialization rules for JavaScript number compatibility.
- The canvas node types `remote-textNode` (used for both text and generation), `remote-llmNode`, `remote-imageGenerationNode`, `remote-videoGenerationNode`, `remote-audioGenerationNode`, `remote-imageNode`, `remote-videoNode` and `remote-audioNode`, plus `classify_node` in `crates/ui/src/canvas/nodes.rs`, which guesses the type from a string. `remote-frameAnalysisNode` is no longer a canvas node; shot analysis stays in the media tools. `remote-trumanMap` is replaced by the `previz` node and the `scenes/` path.
- `text_request`, `media_request`, `pending_media_task` and the `resume_pending_node_tasks` restored when a canvas opens in `crates/app/src/canvas_run.rs`, plus the branch that infers generation inputs from port values. Code in `platform_entry.rs`, `asset_library.rs` and `agent_queries.rs` that creates, parses or injects the canvas node `textSnapshot`, `textPath`, `outputs` and the node-private `assets/<node-id>/`.
- The global `MEDIA_TASKS_V2_DIR`, `legacy_task_paths`, `adapt_legacy_v1_record` and `extract_legacy_provider_and_model` in `crates/app/src/media_generation.rs` and `adapters/media_provider_plugin.rs`; the legacy blob recovery path in `adapters/media_checkpoint.rs`. The per-canvas `undo` and `redo` in `crates/app/src/save.rs`. The read-only fallback for legacy project session files.
- Drafts, promotion, cross-project draft downgrade, draft reference diagnostics and `PromoteDraft` do not enter the new schema. Canvas generation cards do not store `cachedPath` or `rootKind`.
