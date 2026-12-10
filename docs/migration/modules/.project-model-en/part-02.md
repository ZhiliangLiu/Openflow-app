### Project directories and the manifest

```text
.git/
.gitignore
openflow.toml
entities/**/<id>.xml
nodes/**/<id>.xml
docs/**/<id>.md
results/<node-id>.json          媒体产出
results/<node-id>.md            文本产出
canvases/**/<id>.json
scenes/<scene-id>/scene.json    TrumanMap 场景，格式归 trumanmap 模块
media/imports/
media/outputs/
.agent/                         项目指令和技能，Git 跟踪
.openflow/state.json
.openflow/cache/
.openflow/tasks/
.openflow/sessions/
.openflow/attachments/
.openflow/journal/
.openflow/trash/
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
| `aliases` | String array, see [Object identity and display names](#对象标识与显示名) | No | Omitted | User, Agent |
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

