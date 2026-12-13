---
name: template-authoring
description: 'Turn a repeated writing or prompting pattern into a reusable project template saved under .agents/templates.'
metadata:
  version: "1.0.0"
  displayName: Create template
  author: Openflow
---

# Create template

Save a pattern the user reuses as a template the Templates tab and the chat composer can load.

## Where templates live

Write every template the user asks for into the current project at:

`.agents/templates/<category>/<slug>.md`

- Project scope only. Never write to `.openflow/templates` or to the global `templates` directory.
- Use lowercase kebab-case for the category and the slug, with letters, digits and hyphens.
- Prefer a built-in category when it fits: `character`, `doc`, `framing`, `lighting`, `location`, `portrait`, `prop`, `sheet`, `style`, `voice`. Use a new short category otherwise.
- Create missing folders first with `exec_command` (`mkdir -p .agents/templates/<category>`), then add the file with `apply_patch`.
- The template id is the path under the template root without the extension: `character/profile.md` is `character/profile`.

## Format

Start the file with exactly this frontmatter:

```
---
name: Neon rain lighting
kind: fragment
description: 'Wet neon street lighting preset.'
---
```

- `name`: display name in the user's language. `displayName` is accepted as an alias.
- `kind`: `drafting` or `fragment`. Any other value falls back to `drafting`.
- `description`: one sentence for the template list.
- Unknown keys are ignored. Keep the file under 128 KiB.
- `drafting` is a full skeleton the user fills in: entity descriptions, scripts, storyboard tables. The Templates tab groups these under drafting templates.
- `fragment` is prompt text composed into image or video prompts: framing, lighting, portrait and reference-sheet presets.

Write the body in the user's language unless they ask otherwise. Use the built-in conventions:

- `{placeholder}` for a value the user fills in.
- `{a／b}` for an inline choice, with the full-width slash as in the built-in templates.

## Process

1. Ask when the request is vague: purpose, kind, output language and the fields the template should have. Do not guess.
2. Look first. List `.agents/templates` and read related built-in templates with `read_template` (`character/profile`, `portrait/front-closeup`, `doc/storyboard-table` and so on). Reuse their structure and avoid duplicates.
3. Never overwrite an existing template without the user's confirmation.
4. Write the file with `apply_patch`; no special tool is required.
5. Report the saved path and how to use it: `@template:<category>/<slug>` in the composer, or the Templates tab in the Workspace left panel.
