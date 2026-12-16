---
name: protocol/doc
description: 'Openflow V3 document format under docs/*.md: YAML front matter, symbol IDs, heading anchors, and cross-references.'
metadata:
  version: "2.0.0"
  displayName: Document Markdown protocol
  author: Openflow
---

# Document Protocol (`docs/*.md`)

## Schema

- Documents under `docs/` are UTF-8 Markdown (`.md`) files with required YAML front matter delimited by `---`.
- Front matter fields:
  - `id`: globally unique symbol ID (lowercase ASCII slug, not `default`).
  - `kind`: one of `script`, `storyboard`, `lore`, `notes`.
  - `name`: human-readable document title.
  - `aliases`: optional YAML list of alternate search names (at most 8).
  - `summary`: optional one-line summary.
- Section anchors:
  - A heading is addressable only when it ends with an explicit `{#<anchor>}` token, as `@{<doc-id>/<anchor>}`.
  - A heading without an anchor cannot be referenced.
  - Keep anchors stable once referenced by generation nodes.
- Scope:
  - Use `docs/*.md` for scripts, storyboards, outlines, lore, and production notes.
  - Do not store generation recipes or model parameters in `docs/`; place executable recipes in `canvases/<canvas>/nodes/*.xml`.

## Minimal Valid Example

```markdown
---
id: ep01-script
kind: script
name: Episode 1 Script
aliases:
  - EP01
summary: Rainy night arrival at the inn.
---

## s01 {#s01}

Exterior, inn entrance, night. @{linxiao} steps under the eaves.
```

## Common Errors

- Writing XML files under `docs/` instead of Markdown.
- Omitting required `id`, `kind` or `name` front matter.
- Omitting the `{#anchor}` token on a heading that other files reference.
- Reusing a symbol `id` already taken by an entity or generation node.
- Renaming anchors without updating `@{<doc-id>/<anchor>}` callers (use `semantic_rename` when renaming symbols).
