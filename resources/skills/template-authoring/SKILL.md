---
name: template-authoring
description: 'Turn a repeated writing or prompting pattern into a reusable project template saved under .agents/templates. Use for "save this as a template", "create a reusable template", or "make a lighting/framing preset".'
metadata:
  version: "1.0.0"
  displayName: Create template
  author: Openflow
---

# Create template

Save a reusable pattern as a template the Templates tab and chat composer can load. Write it into the current project at `.agents/templates/<category>/<slug>.md` — project scope only, never `.openflow/templates` (`.openflow/` is app-owned and protected from agent edits) or the global `templates` directory (global templates sit outside the project workspace).

Use lowercase kebab-case letters, digits and hyphens; prefer a built-in category (`character`, `doc`, `framing`, `lighting`, `location`, `portrait`, `prop`, `sheet`, `style`, `voice`) or a new short one. Add the file with `apply_patch` (it creates missing folders); the template id is the path under the template root without extension (`character/profile.md` is `character/profile`).

Start the file with front matter of this exact shape:

```
---
name: Neon rain lighting
kind: fragment
description: 'Wet neon street lighting preset.'
---
```

`name` is the display name in the user's language, `kind` is `drafting` or `fragment` (any other value falls back to `drafting`), `description` is one sentence for the template list, unknown keys are ignored and files stay under 128 KiB.

`drafting` is a full fill-in skeleton (entity descriptions, scripts, storyboard tables) grouped under drafting templates; `fragment` is prompt text composed into image or video prompts (framing, lighting, portrait, reference-sheet presets). Write the body in the user's language unless asked otherwise, using `{placeholder}` and `{a／b}` choices with the full-width slash as in built-in templates.

Process: ask when purpose, kind, output language or fields are vague; do not guess. List `.agents/templates` (it may not exist yet) and read related built-in templates with `read_template` (`character/profile`, `portrait/front-closeup`, `doc/storyboard-table`, etc.), reusing structure without duplicates.

Never overwrite an existing template without the user's confirmation. Write with `apply_patch`, then report the saved path and usage: `@template:<category>/<slug>` in the composer or the Templates tab in the Workspace left panel.
