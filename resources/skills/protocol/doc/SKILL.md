---
name: protocol/doc
description: 'Openflow V3 document format under docs/**/*.md: YAML front matter, symbol IDs, heading anchors, and scope-aware references.'
metadata:
  version: "3.0.0"
  displayName: Document Markdown protocol
  author: Openflow
---

# Document Protocol (`docs/**/*.md`)

Documents are global Library objects. They live anywhere under `docs/` and are visible from every canvas. A document should not contain generation recipes or model parameters; write executable recipes as generation nodes under [protocol/gen-node](../gen-node/SKILL.md).

## Front matter

UTF-8 Markdown files under `docs/` (`.md`) require YAML front matter delimited by `---`. Accepted keys:

- `id` (required): globally unique symbol ID matching the project ID rules; it shares the project namespace with entity roots.
- `kind` (required): one of `script`, `storyboard`, `lore`, or `notes`.
- `name` (required): display title.
- `summary` (optional): one-line summary string.
- `aliases` (optional): list of alternate search names, at most 8.
- `section_aliases` (optional): mapping from an existing explicit section anchor ID to its list of aliases.

Unknown keys, duplicate keys, YAML tags or anchors, YAML alias references, and multiple documents are rejected.

## Sections and references

- A heading is addressable only when it ends with an explicit ` {#<id>}` anchor, for example `## Opening {#s01}`; `@{<doc-id>/<anchor>}` targets that section and `@{<doc-id>}` targets the document root, valid only in text generation node prompts and documents. A heading without an anchor cannot be referenced. Keep referenced anchors stable.
- A section starts at its heading and ends at the next heading of the same or higher level or the end of the file; nested sections can each be addressed. The visible heading text before the anchor is the section name.
- Phrases that look like references inside fenced code, indented code, inline code, HTML, and link destinations are not references. Write a literal `@{` in Markdown as `\@{`.
- References follow [protocol/mentions](../mentions/SKILL.md). Text generation nodes may reference documents and sections with `@{<doc-id>}` or `@{<doc-id>/<anchor>}`; image, video, and audio generation prompts never reference documents or document sections. A reference from a document to a generation node is diagnosed as `project_model.ref.scope_violation` (or `project_model.ref.root_missing` after the node moves); fix it by removing the document reference.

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
