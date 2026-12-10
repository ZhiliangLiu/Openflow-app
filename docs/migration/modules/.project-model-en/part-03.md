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

Project IDs alone use UUID v7; other semantic object IDs match `[a-z][a-z0-9_-]{0,63}`. Entity, generation node and doc roots share one project-level namespace; variants, media bindings, sections and markers are unique inside the object that owns them, and canvas IDs are unique among the project's canvases. The reserved `default` is used only for the base variant, and the app does not hand it out as a candidate ID. Entities, nodes, docs and canvases made by the app use `<id>.<扩展名>`; the fixed manifest file is still called `openflow.toml`. Project directories the app creates (such as a clone target) and suggested project package file names use an ASCII short name generated from the name by the rules below, with a suffix on collision inside the target parent directory; an existing authorized directory chosen by the user keeps its path (decision 30). Case in file names, platform reserved names and path collisions go through the workspace-wide validation.

**Generating an ID.** Generate one initial suggestion from the name. Chinese characters use the toneless first reading of `pinyin`, with the syllables of one word written together. Other recognizable text is converted to ASCII with `deunicode`; group by word, join with hyphens and lowercase. Empty words made of non-alphanumeric characters are dropped; add the category prefix when the first character is a digit or the name hits a reserved file name. When transliteration fails or there is no valid word, generate the ID as `<category>-<short random>`, the random part being 8 lowercase Base32 characters. The result is at most 64 bytes, with room reserved for suffixes such as `-2` and `-3` on collision, allocated by the same project write queue. The ID survives a change of display name. Completion, Library, the file tree, the canvas list and `semantic_query` share one index and match the original name, pinyin or full transliteration, initials, aliases and ID; a result shows the name on the main line and the ID on the second line.

### AI migration of legacy projects

When the app meets a legacy project it refuses to register it and to open it in place. The error dialog offers 「用 AI 迁移到新项目」 (migrate to a new project with AI). The user chooses an empty target directory with write permission; the app creates a separate new project, then starts an agent turn loaded with the migration guide. The session gets read-only authorization for the legacy project root and the new project's existing edit permissions. No legacy project lease, write, delete, settings update or initialization runs. If the command sandbox cannot guarantee a read-only source, the turn only gets file tools whose permissions can be checked against the root. Cancelling keeps the new project already written, and the user can resume that session; the source content stays as it was.

The guide ships with the app as a built-in agent skill, its source file being `resources/skills/project-migration/SKILL.md`. Openflow loads it directly when it starts a migration turn, and the user may also hand this Markdown to an external agent that has read-only access to the legacy directory and write access to the new project. The app is responsible for permissions, project initialization and the transactional validation of the new format; recognizing legacy files, mapping fields and reporting missing items are done by the agent following the guide.

The guide must cover the following mappings.

| Legacy project source | New project delivery |
|---|---|
| `canvases/*.json`, canvases in the legacy version's root and subdirectories, `remote-*GenerationNode` | Create new generation nodes for explainable recipes, keeping the verifiable prompt and model parameters; migrate the legacy marker's `label` to `name`, and when it is missing the agent fills a display name from the purpose. Turn connections with a clear data meaning into structured inputs or prompt references. The canvas keeps positions and grouping, mounts new semantic objects with `ref`, and still uses `media` for pure media. |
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

ID, display name and transliteration rules are in [Object identity and display names](#对象标识与显示名). When an ID collides, neither side resolves, and a fix is offered that assigns a new ID to the later object.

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
  <prompt>延续 @{script/s02}，@{linxiao/elder} 缓缓转身。</prompt>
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
| `prompt` | Required, plain text, may contain references. It may be temporarily empty; at run time it is diagnosed against the model's requirements. |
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
- When a doc or section is expanded into a prompt, the Markdown body is kept and the front matter and anchor suffix are removed.
- Rich-text mode shows the anchor suffix as a small read-only label at the end of the heading (the crease way of [Z2](#参考-zed-的实现)) and writes it back unchanged; front matter keeps the editor's existing opaque block handling. A new heading has no anchor by default. The outline context menu and the quick fix of the 「引用了没有锚点的标题」 (a heading without an anchor was referenced) diagnostic both offer 「设为可引用章节」 (make it a referenceable section), generating the anchor from the heading's pinyin.

