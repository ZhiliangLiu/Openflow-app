# Experience Review

This document defines the opt-in experience review for Openflow screens and flows: how to gather evidence, assess whether a user can understand and complete the task on the rendered screens, and report findings. Rule conformance stays with [REVIEW_CHECKLIST.md](REVIEW_CHECKLIST.md), [`crates/ui/tests/integration/style_hygiene.rs`](../../crates/ui/tests/integration/style_hygiene.rs), the [i18n test](../../crates/ui/tests/integration/i18n.rs), and `ui_snapshot`; the experience review asks a different question: can a user understand and complete the task on the rendered screens?

An experience review is opt-in and runs on one narrow target per run: one route or overlay slug, a small set of slugs, or a named user flow. It is not run for ordinary style tweaks or single-string copy changes. Suggested occasions are a new page or flow landing, a substantial change to a page's structure, or users reporting confusion. `docs/design/` remains the only rule source: findings link to the owning section and never restate rule values.

## Workflow

1. **Scope and goals.** Take the target's row in [SCREENS.md](SCREENS.md) for its goal, archetype, and expressiveness tier, and the [user guide](../user-guide/en/README.md) chapter covering the flow.
2. **Evidence.** Capture the target with `ui_snapshot` at Light and Dark, in both `en` and `zh-CN`, at 1280x800, plus 960x700; capture 1920x1080 or 2560x1080 only when wide layout is in question. Run once per locale and size; each size needs its own `--out`, because the size is not part of the output path ([ui snapshot flags](../../crates/ui/README.md#flags)). Also read the target's `crates/ui` source.

   ```sh
   cargo run -p ui --example ui_snapshot -- --routes ... --overlays ... --locale ... --size ... --out ...
   ```
3. **Assessment.** Judge the screenshots, source, and product context against the dimensions below before reading any machine output, so observed layout and wording are not anchored by prior tool results. Use an isolated reviewer context where possible; a single-context run is marked as such in the report.
4. **Machine facts.** Record only facts visible in the screenshots, such as overflow, truncation, or a missing or wrong state. Do not run tests as part of an experience review; the root `AGENTS.md` reserves tests for explicit requests.
5. **Report.** Fill the template below and deliver it in the PR description or the session output. Reports are not committed to the repository.
6. **Follow-up.** P0 and P1 findings enter the next UI change. A finding that is deliberately deferred becomes one file `issues/ui-<slug>.md` following [issues/AGENTS.md](../../issues/AGENTS.md), one gap per file, registered in [issues/README.md](../../issues/README.md).

## Evidence Matrix

| Assessment dimension or check | Evidence source |
| --- | --- |
| Design specificity: composition against the screen's personality source and the sameness test | `screenshot`, `source` |
| Design specificity: could an unrelated product use the screen unchanged | `screenshot` |
| Cognitive load: single focus; chunking; grouping; visual hierarchy; one thing at a time | `screenshot` |
| Cognitive load: minimal choices; working-memory demand | `screenshot`, `source`; multi-step sequences need `interactive run` |
| Cognitive load: progressive disclosure | `screenshot`, `source` |
| Heuristic H1 visibility of system status | `screenshot`, `source`; transitions and progress need `interactive run` |
| Heuristic H2 match between system and the real world | `screenshot`, `source` |
| Heuristic H3 user control and freedom | `screenshot`, `source`; Escape, focus return, and undo paths need `interactive run` |
| Heuristic H4 consistency and standards | `screenshot`, `source` |
| Heuristic H5 error prevention | `screenshot`, `source`; validation timing and submit behavior need `interactive run` |
| Heuristic H6 recognition rather than recall | `screenshot`, `source` |
| Heuristic H7 flexibility and efficiency of use | `source`; keyboard paths, command palette, and batch operations need `interactive run` |
| Heuristic H8 aesthetic and minimalist design | `screenshot` |
| Heuristic H9 help users recognize, diagnose, and recover from errors | `screenshot`, `source`; provoking real failures needs `interactive run` |
| Heuristic H10 help and documentation | `screenshot`, `source`; tooltips and hover disclosure need `interactive run` |
| Emotional journey | `screenshot`, `source` for visible states and copy; first-run, generation, export, and failure recovery need `interactive run` |
| Persona: story creator | `screenshot`, `source`; cross-surface transitions need `interactive run` |
| Persona: visual iterator | `screenshot`, `source`; keyboard, command palette, undo, and batch operations need `interactive run` |
| Persona: first-time setup | `screenshot`, `source`; wizard transitions and provider connection need `interactive run` |
| Persona: constrained operator | `screenshot` at 960x700 and `source` for focus handles and motion policy; keyboard reachability, focus movement, and reduced motion need `interactive run` |
| Machine facts | `screenshot` |

Static PNGs cannot show transitions, keyboard reachability, focus movement, reduced motion, progress or cancel behavior of long tasks, IME candidate windows, or multi-step flows that need a live model provider. Those checks are `interactive run`: driving a built app on macOS, an exclusive and costly resource, and out of scope unless the run explicitly includes an interactive session. Screen-reader behavior is unverifiable in this process and is excluded; see [issues/rich-text-screen-reader-verification.md](../../issues/rich-text-screen-reader-verification.md).

## Assessment Dimensions

### Design Specificity

Ask whether an unrelated product could use the screen unchanged. Check the screen against [Design Language · Preventing Sameness](DESIGN_LANGUAGE.md#preventing-sameness) and the target's personality source in [SCREENS.md · Page Archetypes and Expressiveness](SCREENS.md#page-archetypes-and-expressiveness). Record one specificity verdict.

### Cognitive Load

Use eight checks: single focus; chunking; grouping; visual hierarchy; one thing at a time; minimal choices; working-memory demand; progressive disclosure. Report only the failed items. Apply minimal choices and working-memory demand only at decision points (dialogs, wizard steps, empty states, first run), not to tool-layer surfaces such as toolbars, canvas context menus, or settings forms, where density is intentional ([Design Language · Principles](DESIGN_LANGUAGE.md#principles)).

### Usability Heuristics

Use Nielsen's ten heuristics as the checklist and as the tag on every finding. No numeric scores are given.

| Tag | Heuristic |
| --- | --- |
| H1 | Visibility of system status |
| H2 | Match between system and the real world |
| H3 | User control and freedom |
| H4 | Consistency and standards |
| H5 | Error prevention |
| H6 | Recognition rather than recall |
| H7 | Flexibility and efficiency of use |
| H8 | Aesthetic and minimalist design |
| H9 | Help users recognize, diagnose, and recover from errors |
| H10 | Help and documentation |

### Emotional Journey

Assess peak-end, reassurance at high-stakes moments, and failure recovery. Expect this dimension for first-run ([Common Patterns · First Run and Empty Projects](PATTERNS.md#first-run-and-empty-projects)), generation, and export flows ([Common Patterns · Long Tasks and Queues](PATTERNS.md#long-tasks-and-queues)); treat it as optional for settings-style pages. Mark checks that need an interactive session as `interactive run`.

### Persona Walkthrough

Each persona walks the target's primary action and reports concrete red flags only. The personas are grounded in the user guide:

| Persona | Grounding in the user guide | Red flags |
| --- | --- | --- |
| Story creator | Brings a script or document and works through documents and scripts → semantic library and entities → canvas generation: [Documents and Scripts](../user-guide/en/05-documents-and-scripts.md), [Semantic Library and Entities](../user-guide/en/03-semantic-library-and-entities.md), [Canvas and Generation](../user-guide/en/04-canvas-and-generation.md) | No clear next step from a document to entities; entity consistency controls hidden; generation inputs hard to trace. |
| Visual iterator | Generates on the canvas, compares, regenerates, and organizes assets, using keyboard shortcuts, the command palette, undo, and batch operations: [Canvas and Generation](../user-guide/en/04-canvas-and-generation.md), [Assets and Media Viewer](../user-guide/en/09-assets-and-media-viewer.md), [Projects and Workspace](../user-guide/en/02-projects-and-workspace.md), [Shortcuts and Troubleshooting](../user-guide/en/12-shortcuts-and-troubleshooting.md) | No keyboard path for a primary action; forced confirmation for a low-risk action; results hard to compare or roll back. |
| First-time setup | Runs the welcome wizard and connects a model provider, plugins, or local models before the first generation: [Getting Started](../user-guide/en/01-getting-started.md), [Models, Connectors, and Plugins](../user-guide/en/10-models-connectors-and-plugins.md) | First step not clear within five seconds; unexplained jargon (provider, connector, token); icon-only controls without label or tooltip; no next step after a failure. |
| Constrained operator | Works keyboard-only, with low vision, reduced motion, or a 960x700 window: [Getting Started](../user-guide/en/01-getting-started.md), [Settings and Customization](../user-guide/en/11-settings-and-customization.md), [Shortcuts and Troubleshooting](../user-guide/en/12-shortcuts-and-troubleshooting.md) | Focus invisible or lost; disabled control without a reason; overflow or truncated text. Mark keyboard and motion parts `interactive run`. |

Bilingual coverage is not a persona: both `en` and `zh-CN` are always in the evidence matrix.

## Severity

| Level | Meaning |
| --- | --- |
| P0 | Blocks task completion. |
| P1 | Causes significant difficulty; fix before release. |
| P2 | Annoyance with a workaround; next pass. |
| P3 | Polish. |

A rule violation found along the way is reported against [REVIEW_CHECKLIST.md](REVIEW_CHECKLIST.md), not as an experience-review severity.

## Report Template

```markdown
# Experience Review: <target>

## Target and Evidence
- Routes or overlays: <slugs, or named flow with its slugs>
- Sizes: <1280x800, 960x700, and a wide size when used>
- Appearances: <Light, Dark>
- Locales: <en, zh-CN>
- Commit: <sha>
- Method: <isolated reviewer context | single-context run>

## Specificity Verdict
<verdict>

## Cognitive Load
- Failed items: <items, or none>

## Heuristic Checklist
- H1 Visibility of system status: <ok | finding IDs | n/a>
- H2 Match between system and the real world: <ok | finding IDs | n/a>
- H3 User control and freedom: <ok | finding IDs | n/a>
- H4 Consistency and standards: <ok | finding IDs | n/a>
- H5 Error prevention: <ok | finding IDs | n/a>
- H6 Recognition rather than recall: <ok | finding IDs | n/a>
- H7 Flexibility and efficiency of use: <ok | finding IDs | n/a>
- H8 Aesthetic and minimalist design: <ok | finding IDs | n/a>
- H9 Help users recognize, diagnose, and recover from errors: <ok | finding IDs | n/a>
- H10 Help and documentation: <ok | finding IDs | n/a>

## Persona Red Flags
- Story creator: <red flags, or none>
- Visual iterator: <red flags, or none>
- First-time setup: <red flags, or none>
- Constrained operator: <red flags, or none>

## Findings P0-P1
- **<ID>** · <H tag and name> · <route or overlay> (<file>:<line>) · Rule: <owning rule link or none> — <finding>. Fix: <concrete fix>.

## Findings P2-P3
- **<ID>** · <H tag and name> · <route or overlay> (<file>:<line>) · Rule: <owning rule link or none> — <finding>. Fix: <concrete fix>.

## Positive Findings
- <positive finding>

## Machine Facts
- <fact visible in the screenshots>

## Next Steps
1. <next step>
2. <optional next step>
3. <optional next step>
```

## Exclusions

Web-only checks do not apply to this GPUI desktop app:

| Check | Reason |
| --- | --- |
| ARIA semantics | GPUI interfaces do not use web markup or ARIA attributes; real screen-reader behavior is excluded ([issue](../../issues/rich-text-screen-reader-verification.md)). |
| CSS breakpoints | Layout uses GPUI window size classes and container queries, not CSS media queries ([Page Layout · Window Sizes](LAYOUT.md#window-sizes)). |
| RTL directional properties | No CSS logical or directional properties; both supported locales are left-to-right. |
| 44 px touch targets | Desktop pointer and keyboard interface; touch layouts do not apply ([Common Patterns · Patterns That Do Not Apply](PATTERNS.md#patterns-that-do-not-apply)). |
| Browser lazy loading | Native desktop app with no browser document or loading attribute. |
| Bundle size | Native binary with no web bundle. |

The `ui-ux-pro-max` skill's web-oriented guidance is not a rule source for this critique.

## Source Attribution

The rubric in this document — cognitive-load checklist, heuristic usage, P0–P3 severities, persona walkthrough, and assessment isolation — is adapted from [Impeccable](https://github.com/pbakaus/impeccable) by Paul Bakaus, under the Apache-2.0 license. The wording and process are written for Openflow; Impeccable is not a rule source for Openflow design.
