# AGENTS.md — Maintaining the Product User Guide (`docs/user-guide/`)

Applies to every document under `docs/user-guide/`. Both the repository root `AGENTS.md` and `docs/AGENTS.md` apply as well. This file adds rules specific to the bilingual end-user Product User Guide.

## Mandatory Bilingual Sync

Whenever a user-facing feature, UI screen, dialog, setting, keyboard shortcut, or workflow is added, changed, or removed, update **both** `docs/user-guide/en/` and `docs/user-guide/zh-CN/` in the same change.

- Never leave English and Simplified Chinese guides out of sync across commits.
- When a UI label, shortcut, default value, or error recovery path changes in code, update every chapter in both languages that references it.

## Directory and Chapter Parity

`docs/user-guide/en/` and `docs/user-guide/zh-CN/` maintain a strict 1:1 mirror:

```text
docs/user-guide/
├── AGENTS.md
├── README.md
├── assets/
│   └── screenshots/
│       ├── en/
│       └── zh-CN/
├── en/
│   ├── README.md
│   ├── 01-getting-started.md
│   └── ...
└── zh-CN/
    ├── README.md
    ├── 01-getting-started.md
    └── ...
```

- Filenames, chapter numbering, major section order, and screenshot IDs must match 1:1 between `en/` and `zh-CN/`.
- When adding, renaming, or removing a chapter, update `docs/user-guide/en/README.md`, `docs/user-guide/zh-CN/README.md`, `docs/user-guide/README.md`, and the Previous / Index / Next footer links of adjacent chapters in both languages.

## Terminology Sourcing

Verify every visible UI string against the live locale files in `crates/ui/locales/*.yml` (`en` and `zh-CN` keys) before writing or updating documentation.

- Never guess UI translations or invent English or Chinese button, tab, or status labels.
- Never rely on legacy `resources/i18n/*.json` files; `crates/ui/locales/*.yml` is the single source of truth for runtime strings.
- Use exact casing and punctuation from `crates/ui/locales/*.yml` (for example, `Home`, `Projects`, `Assets`, `Plugins`, `Previz`, `Settings`, `Workspace`, `Files`, `Outline`, `Skills`, `Templates`, `Library`, `Assistant`, `Inspector`, `Automatic cascade`, `Step with gate`, `Version history`, `Trash`, `Background tasks`).
- When documenting keyboard shortcuts, verify bindings in `crates/ui/src/shell/menu_and_window.rs`, `crates/ui/src/workspace/workspace.rs`, and the owning view module.

## Feature Availability and Honesty

Describe only what currently works in the application, and clearly mark unavailable or stubbed surfaces:

- **`Plugins` screen**: Currently displays an unavailability notice and directs users to `Settings` -> `Connectors` for external services.
- **`Previz` sidebar route**: Standalone previz generation is not yet enabled; `Previz` nodes on the semantic canvas exist as scene/previz cards.
- **`Local Models`**: Local model execution is currently disabled (`Local model · Off` in the sidebar); cloud providers and configured connectors handle generation.
- **Windows native video playback**: Platform playback support differs on Windows compared with macOS/Linux; note platform limitations wherever playback is described.

As soon as any stubbed or restricted feature ships, remove the limitation note and document the live workflow in both `en/` and `zh-CN/` in the same change.

## Screenshot Workflow and Placeholder Format

Every screenshot is listed once in [screenshots.toml](screenshots.toml) and rendered headlessly by `ui_snapshot` through `scripts/user-guide-screenshots.py`; [SCREENSHOT_CHECKLIST.md](SCREENSHOT_CHECKLIST.md) describes the fields and the workflow. Never keep a second list of screenshots anywhere else.

- After a UI change, run `python3 scripts/user-guide-screenshots.py` (or `--only <id>,<id>`) once the final build/test pass is green, then review the changed PNGs.
- Before committing any change under `docs/user-guide/`, run `python3 scripts/user-guide-screenshots.py --check`; it needs no build and must pass.
- To add a screenshot, add a `[[screenshot]]` entry, link it from the same chapter in both `en/` and `zh-CN/` with identical `<id>` values, and generate it with `--only <id>`. Screenshots that `ui_snapshot` cannot reach get a new route or overlay in `crates/ui/examples/ui_snapshot.rs`; hand-captured PNGs are not committed.

Do **not** write broken Markdown image links (`![](...)`) for screenshots that do not exist on disk yet. Until a PNG is generated, insert the exact standardized placeholder blockquote below at the target location:

```markdown
> **[Screenshot Placeholder: `<id>`]**
>
> - **Target path:** `docs/user-guide/assets/screenshots/<locale>/<id>.png`
> - **Capture method:** `Add to docs/user-guide/screenshots.toml, then run python3 scripts/user-guide-screenshots.py --only <id>`
> - **What to show:** <precise description of the UI state to capture>
> - **Replace this block with:** `![<alt text>](../assets/screenshots/<locale>/<id>.png)`
```

Once the PNG exists, replace the entire placeholder blockquote with `![<alt text>](../assets/screenshots/<locale>/<id>.png)`; `--check` fails while a placeholder remains for an existing PNG.

## Link Hygiene and `docs/AGENTS.md` Compliance

- Follow all rules in `docs/AGENTS.md`: write present-tense truth, use tables for enumerable controls and options, and never include document dates, version numbers, edition tags, review statuses, or changelogs.
- Verify that every relative link (including chapter Previous / Index / Next links, cross-chapter references, and committed image paths) resolves to an existing file or heading.
- Never leave unfinished prose, TODOs, or placeholder text outside the standardized screenshot placeholder blockquotes.
