---
name: protocol/doc
description: 'Openflow V3 document format under docs/**/*.md: YAML front matter, symbol IDs, heading anchors, and scope-aware references.'
metadata:
  version: "3.0.0"
  displayName: Document Markdown protocol
  author: Openflow
---

# Document Protocol (`docs/**/*.md`)

Documents are global Library objects under `docs/`, visible from every canvas. A document holds no generation recipes or model parameters; write executable recipes as generation nodes under `protocol/gen-node`.

## Front matter

UTF-8 Markdown files under `docs/` (`.md`) require YAML front matter delimited by `---`. Accepted keys:

- `id` (required): globally unique symbol ID matching the project ID rules; it shares the project namespace with entity roots.
- `kind` (required): one of `script`, `storyboard`, `lore`, `notes`, or `source`. `source` holds the unchanged text of an imported novel or other original, one chapter per file under `docs/source/`; `import_novel_source` creates these files. Write adaptations and comments in other documents so that the source stays quotable.
- `name` (required): display title.
- `summary` (optional): one-line summary string.
- `aliases` (optional): list of alternate search names, at most 8.
- `section_aliases` (optional): mapping from an existing explicit section anchor ID to its list of aliases.

Unknown keys, duplicate keys, YAML tags or anchors, YAML alias references, and multiple documents are rejected.

## Sections and references

- A heading is addressable only when it ends with an explicit ` {#<id>}` anchor, for example `## Opening {#s01}`; `@{<doc-id>/<anchor>}` targets that section and `@{<doc-id>}` targets the document root, valid only in text generation node prompts and documents. A heading without an anchor cannot be referenced. Keep referenced anchors stable.
- In an imported `source` chapter each anchor is the number of the first paragraph in its section: `@{novel-ch001/p07}` covers paragraph 7 up to the next anchor. Cite it from scripts, outlines, and the `source_ref` of continuity events to show where a fact comes from; renaming these anchors breaks that provenance.
- A section starts at its heading and ends at the next heading of the same or higher level or the end of the file; nested sections can each be addressed. The visible heading text before the anchor is the section name.
- Phrases that look like references inside fenced code, indented code, inline code, HTML, and link destinations are not references. Write a literal `@{` in Markdown as `\@{`.
- References follow `protocol/mentions`. Text generation nodes may reference documents and sections with `@{<doc-id>}` or `@{<doc-id>/<anchor>}`; image, video, and audio generation prompts never reference documents or document sections.
- A reference from a document to a generation node is diagnosed as `project_model.ref.scope_violation` (or `project_model.ref.root_missing` after the node moves); fix it by removing the document reference.

## Minimal example

```markdown
---
id: ep01-script
kind: script
name: Episode 1 Script
aliases:
  - EP01
summary: Rainy night arrival at the inn.
---

## Opening {#s01}

Exterior, inn entrance, night. @{linxiao} steps under the eaves.
```

## Common errors

- Writing XML files under `docs/` instead of Markdown.
- Omitting required `id`, `kind`, or `name`.
- Referencing a heading without `{#anchor}`, or renaming an anchor without updating callers (use `semantic_rename` for symbols and sections).
- Reusing a symbol `id` already taken by another global document or entity root.
- Putting generation recipes or model parameters in a document instead of a generation node.
