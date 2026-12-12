# Desktop Visual Redesign Work Plan

Acceptance is based on the [Design Spec](../design/DESIGN_SPEC.md) and the Figma PNGs in it. All paths are relative to the repository root. Each file has exactly one writing work package; files touched by several features complete their entire visual migration inside the owning work package. Manual acceptance starts with Graphite Light / Dark, then checks Tactile, Paper, Tide, and existing custom accent colors. Every work package preserves actions, shortcuts, localization, validation, and failure feedback.

Figma board exports (`figma/*.png`) referenced below are local reference exports not committed to Git.

## 1. Theme and Kit Projection

**Goal** Make the existing palettes, the two geometry styles, and component sizes available from a single resolution result, and fix the Kit projection that makes surfaces, text, and interaction states converge.

**Exclusive path** `library/theme/src/`.

**Contract and Prerequisites** This package lands first. Keep `ThemeRegistry::resolve`, `theme::install`, `cx.global::<theme::AppTheme>()`, `AppTheme::shadow(Elevation)`, and `top_highlight()`. Downstream work builds on the existing `AppTheme.colors.*`, `style.radius/border/space/font/elevation/canvas`, and `style.default_size`. Add the following read-only APIs; other packages may write calls against the signatures before the implementation merges.

- `AppTheme::accent_pressed(&self) -> Hsla`, compositing the pressed overlay onto accent.hover.
- `StyleTokens::focus_ring_width(&self) -> Pixels` and `disabled_opacity(&self) -> f32`, reading 2 px and 0.45 respectively.
- `StyleTokens::size_metrics(&self, size: Size) -> SizeMetrics`, with field names matching the Size table in the design spec. Kit custom size checks keep using their existing rules.
- `StyleTokens::typography(&self, role: TypographyRole, size: Size) -> TypographyMetrics`, returning family, size, line_height, and weight from the typography table. App font installation and platform fallback are read at the existing initialization entry point.
- `apply_to_kit` uniformly sets the Kit primary color, the semantic colors needed for disabled derivatives, surfaces, control shadows, and fonts. Kit already syncs the base theme through `Theme::update`; keep using that same entry.

**Matches** Tokens and palette (`figma/themeTokens.png`), Button and control states (`figma/themeCore.png`), Panels in both styles (`figma/themeWorkspace.png`).

**Acceptance** All six built-in palette groups match the table item by item, and the existing custom palette import format and theme preference remain readable. Roles for the normal layer, sunken layer, popover layer, status bar, and focus are correct. After switching Palette, Style, or Appearance, ordinary Kit controls and custom-drawn controls refresh together. Tactile pushes borders, shadows, and inner highlights through the existing elevation path.

## 2. Shared Controls and States

**Goal** Handle states, sizes, accessible names, and clickable areas at the shared Kit styling entry, and give the remaining packages control styles they can adopt directly.

**Exclusive files** `crates/ui/src/ui.rs` (module entry and the necessary global font wiring), `crates/ui/src/design.rs` (new, the shared style entry). If shared styles genuinely need to be split, this package owns `crates/ui/src/design/`.

**Contract and Prerequisites** Depends on P1. The `crate::design` entry used by P3–P7 centralizes button and interactive-row styles, inputs, menu rows, and Dialog / AlertDialog styles. Keep Kit control types and the FluentBuilder call chain. The first call surfaces are `action_button(id, enabled, cx) -> Button`, `menu_item(label, enabled, cx) -> PopupMenuItem`, `dialog_style(dialog, preferred_width, cx) -> Dialog`, and `alert_dialog_style(dialog, preferred_width, cx) -> AlertDialog`. Menu rows keep attaching existing actions or callbacks, a11y labels, check marks, and so on, and the adapter supports icons and shortcuts. Labels and list items apply the same actionable style at the existing Kit style extension points.

Cursors follow [Design Language · Cursors](../design/DESIGN_LANGUAGE.md#cursors): Kit 0.12.0's `Button::render` defaults to the arrow and gives the pointing hand only to link/text variants, and the shared layer does not override an instance cursor. PopupMenu's plain Item has no instance style attachment point; prefer `PopupMenuItem::element` to reuse Kit's focus, selection, and action model, and check the hit areas at the row start, row end, and outer padding. If native menu item padding or the built-in trigger exceeds the extension points, collect it into this package's shared menu adapter and fix all callers at once. Existing native system menus follow platform rules.

**Matches** Buttons (`figma/familyButtonStates.png`), Inputs (`figma/familyInputStates.png`), Switches and choices (`figma/familyChoices.png`), Menus (`figma/familyMenus.png`), Dialogs (`figma/familyDialogs.png`), Tags (`figma/familyTags.png`), Feedback (`figma/familyFeedback.png`).

**Acceptance** Buttons, available Tabs, menu items, and selectable list rows keep the arrow; links get the pointing hand. Text editing, dragging, and static states keep their cursor. Disabled states are not clickable, and focus, hover, pressed, and persistent selection are distinguishable. Adopt existing theme control capabilities incrementally without adding dependencies. Notification close buttons and outlines match the reference, and keyboard navigation and screen-reader names work.

## 3. New Project and Shared Modal Instances

**Goal** Fix the A4 clipping, and make the standalone document preview, media, and project-level modals use the same size constraint.

**Exclusive files**

- `crates/ui/src/home/new_project.rs`, `crates/ui/src/home/asset_viewer.rs`
- `crates/ui/src/shell/menu_and_window.rs`, `crates/ui/src/canvas/save_status.rs`

**Prerequisites and Handoffs** Depends on P1 and P2; shared Dialog / AlertDialog styles come from P2. P5 owns the file tree and document instances, P6 owns settings instances, and P7 owns the project list, asset list, and instances inlined in the app shell. This package changes only the files above; the new-project caller keeps the existing `show_new_project_dialog` entry.

**Matches** A4 New project (`figma/screenA4NewProjectLight.png`), A8 Existing content (`figma/screenA8ExistingFolderDark.png`), C5 Image (`figma/screenC5ImagePreviewLight.png`), C6 Video (`figma/screenC6VideoPreviewDark.png`), B3 Run result (`figma/screenB3ReviewRunLight.png`), Modal components (`figma/familyDialogs.png`).

**Acceptance** Use A4's 440 outer width and 398 inner width as the wide-window baseline. Remove the dialog sub-content's fixed 520 constraint; paths use `flex_1().min_w_0()`, and Choose keeps its natural width or wraps. The Textarea matches the body width, and the footer Create / Cancel stays fully visible. Choosing and submitting still work in narrow windows, with long paths, long locale labels, and an existing folder. Media viewing, run-result confirmation, and workspace split confirmation close, switch, and operate within the viewport.

## 4. Canvas Overlays, Toolbars, and the Global Command Palette

**Goal** Unify the canvas context menu, Add node, the global command palette, and floating tool containers. Position, tools, and shortcuts on the canvas use existing interaction signals.

**Exclusive files** `crates/ui/src/canvas/panel.rs`, `crates/ui/src/shell/command_palette.rs`.

**Prerequisites and Handoffs** Depends on P1 and P2. P4 calls the shared menu components and keeps the Canvas graph event positioning mapping. P5 adopts the same components for the remaining workspace and node files, and P6/P7 migrate their dropdown and popover entries. P4 owns `graph_element`, `toolbar`, `zoom_controls`, and the context menu inside `CanvasPanel`; P5 provides the underlying drawing with the same theme.

**Matches** Menus (`figma/familyMenus.png`), Overlays (`figma/familyPopovers.png`), B1 Toolbar (`figma/screenB1WorkspaceDark.png`), B2 Add node (`figma/screenB2AddNodeDark.png`), A7 Global command (`figma/screenA7GlobalCommandLight.png`).

**Acceptance** Add node, Undo, and Redo are left-aligned in the empty-space context menu, with the corresponding icons, grouping, and registered shortcuts. Clicking a node or connection shows the applicable actions, and dangerous actions have the correct color. Menus display fully in all four corners; submenus, Esc, outside-click dismissal, and focus restoration work; Add node still inserts at the original world coordinates. Background, toolbar, zoom, minimap, and command palette are distinguishable in both appearances.

## 5. Workspace, File Tree, Nodes, Documents, and AI

**Goal** Complete the three-column workspace hierarchy and its content components, preserving editing, orchestration, and conversation state.

**Exclusive paths**

- `crates/ui/src/workspace.rs`, `crates/ui/src/workspace/`
- `crates/ui/src/canvas/node_card.rs`, `crates/ui/src/canvas/nodes.rs`, `crates/ui/src/canvas/nodes/`
- `crates/ui/src/agent.rs`, `crates/ui/src/agent/`, `crates/ui/src/document.rs`, `crates/ui/src/document/`
- `library/node-graph/src/render.rs`, `library/node-graph/src/minimap.rs`, `library/rich-text/src/editor.rs`, `library/rich-text/src/input.rs`, `library/rich-text/src/table_view.rs` (only when changes are needed, limited to theme consumption and drawing)

**Prerequisites and Handoffs** Depends on P1 and P2; uses P4's canvas and popover appearance and P3's modal acceptance rules. This package follows up on the file tree menu, workspace tab menu, search, file rename/delete confirmation, document conflict/overwrite confirmation, AI history menu, model/reasoning selection, and mention menu.

**Matches** B1 Three columns (`figma/screenB1WorkspaceLight.png`), Custom-drawn components (`figma/familyCanvas.png`), Sidebar (`figma/familyShell.png`), Messages and attachments (`figma/familyMessages.png`), C1 Document (`figma/screenC1RichTextLight.png`), C2 Split (`figma/screenC2DocumentSplitLight.png`), C3 Save conflict (`figma/screenC3SaveConflictDark.png`), C7 Asset drag-in (`figma/screenC7DragAssetDark.png`), C8 Overwrite (`figma/screenC8OverwriteDocumentLight.png`).

**Acceptance** The top bar, Files/Outline/Assets/Skills, center content, AI panel, and status bar are clearly layered; file-tree hierarchy, selection, expansion, and clickable states are easy to identify. Workspace tabs, search, and splits do not squeeze the right-side actions at narrow widths. Ordinary nodes, selected nodes, ports, and connections are distinguishable; canvas zoom, dragging, and cursor feedback remain. The AI composer, model bar, messages, approvals, and status cards have their own hierarchy. Document splitting, conflicts, and overwrite actions match the corresponding boards.

## 6. Settings Shell, All Settings Pages, and In-Page Modals

**Goal** Unify settings navigation, content width, group cards, list/detail, top labels, and the action area, and fix the connector fields that squeeze the label, the stretching input, and save onto one line.

**Exclusive path** `crates/ui/src/settings.rs`, `crates/ui/src/settings/`.

**Prerequisites and Handoffs** Depends on P1 and P2. Apply P3's modal rules to settings instances and reuse P4's menu behavior conventions. Call P7's existing `brand_header`, navigation, and back interfaces. Covers General, TextModels, MediaModels, Appearance, Personalization, Connectors, Plugins, Developer, Logs, and About in `SettingsSection::ALL`. Includes adding, editing, and deleting providers/models plus fetch results for Models; MCP add/delete and details plus A2A for Connectors; the Logs export flow; and the general and personalization confirmations.

**Matches** Settings components (`figma/familySettings.png`), Form groups (`figma/familyForms.png`), D1 Providers and models (`figma/screenD1ModelOverviewDark.png`), D4 Appearance (`figma/screenD4AppearanceLight.png`), D5 Connectors (`figma/screenD5ConnectorsDark.png`), D6 Logs (`figma/screenD6DiagnosticsLight.png`), D9 MCP (`figma/screenD9AddMcpServerLight.png`), D12 Text models (`figma/screenD12TextModelsLight.png`), D13 Media models (`figma/screenD13MediaModelsDark.png`), and the other D-series boards listed in the design spec. The existing general, personalization, plugins, developer, and about pages reuse the settings components.

**Acceptance** Browser paths, Web Search, and Web Fetch each form their own group; top labels and width-capped controls occupy their own column, and save sits after the field block, aligned right. Controls of different heights, errors, and descriptions align, and result notifications are distinguishable. After scrolling the same page, content and navigation stay reachable, and modals, list details, and action areas work at narrow widths and with long copy, errors, and loading states. Model and connector read/write, test connection, log filtering, and export still go through the original actions.

## 7. App Shell, Home, Projects, Assets, Plugins, Welcome, and Previz

**Goal** Unify the sidebar, content layers, cards, empty states, and page entries outside the workspace, covering existing pages that were not drawn separately.

**Exclusive files**

- `crates/ui/src/shell/root.rs`
- `crates/ui/src/home.rs`, `crates/ui/src/home/home.rs`, `crates/ui/src/home/projects.rs`, `crates/ui/src/home/assets.rs`, `crates/ui/src/home/plugins.rs`, `crates/ui/src/home/welcome.rs`
- `crates/ui/src/i18n.rs`, `crates/ui/src/state/errors.rs` (limited to the existing notification chrome and presentation)

**Prerequisites and Handoffs** Depends on P1 and P2. Calls P3's new-project and asset-preview entries and P4's command palette; keeps `control_size`, `brand_header`, routing, and the back convention for P5/P6. This package owns the appearance of project rename, asset delete, in-shell inline confirmations, and in-page menus.

**Matches** A1 Home (`figma/screenA1HomeDark.png`), A2 Project grid (`figma/screenA2ProjectGridLight.png`), A3 Project list (`figma/screenA3ProjectListDark.png`), A5 Welcome (`figma/screenA5WelcomeLight.png`), A6 Empty state (`figma/screenA6EmptyProjectsDark.png`), C4 Asset library (`figma/screenC4AssetLibraryLight.png`), C9 Asset added (`figma/screenC9AssetAddedDark.png`), plus Project card (`figma/projectCard.png`), Project table row (`figma/projectTableRow.png`), and Asset grid item (`figma/assetGridItem.png`). Plugins and Previz take their existing content and apply the same shell, components, and empty states.

**Acceptance** The sidebar and main surface are layered, and navigation selection, project list/grid switching, asset selection, and button states follow the spec. The home composer, recent projects, and activity area keep their own hierarchy, and welcome and empty states have a clear primary action. The plugins page and Previz keep their current entry and content. Opening a project, browsing assets, the file-already-exists prompt, language switching, and app notifications remain operable.

## Integration Order

P1 provides the theme contract, and P2 publishes the shared control call surface first. P3–P7 may modify their owned files in parallel against the documented signatures; after merging, each package rechecks the Kit calls and hand-written in-page interactions in its own files. Final acceptance walks the actual screens in paired light and dark boards, and covers states outside the artwork with narrow windows, long text, keyboard, disabled, and runtime mode switching. The shared acceptance criteria are the actual cursor hit areas, clickability, width constraints, and visual hierarchy.
