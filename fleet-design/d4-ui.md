I read the plugin-kernel proposal, the UI rules and design docs, and the actual A4 code surface at 953e937f, and produced a code-level native-UI design without changing any file. The design fixes the renderer-to-GPUI-Kit mapping, ElementIds, focus/keyboard/scroll ownership, limits, the home list and install dialogs, the settings plugin page, node-menu actions and node status, the app-side types and events A4 needs from D3, all i18n keys, the tests and exact headless snapshot commands, and every current-code conflict with its resolution. What is left is reconciliation of the assumed D1 `plugins::UiTree` names and D3 `AppHandle`/`AppEvent` names, then implementation in the A4 worktree after A3 types land.

# A4 · Native UI design (Openflow plugin kernel)

Baseline: `953e937f2c054e8778fd5e66cce025e7e4c1fa41` (`origin/fleet/plugin-a/base`), clean worktree, no files changed, no builds or tests run.

## 1. Scope and dependency position

A4 owns only `crates/ui`. It never adds a dependency on the `plugins` crate: `crates/ui/Cargo.toml` stays unchanged, and every plugin type is consumed through `app` re-exports, consistent with `crates/ui/AGENTS.md` rule 15. A4 therefore compiles only after A3 publishes those re-exports and `AppHandle` calls.

The UI has three jobs:

- Render a validated, strongly typed `app::UiTree` into GPUI Kit controls inside the existing settings scroll container.
- Present plugin management on the home `plugins` route and on `settings-plugins`, including install, enable, uninstall and optional data deletion.
- Integrate plugin node actions and transient node status into the existing semantic canvas without touching run orchestration, task state or persisted outputs.

## 2. Assumed app-side contract (reconciliation points for D1/D3)

These are the exact names and fields A4 codes against. D1 owns the raw types in `crates/plugins/src/ui_schema.rs`; D3 re-exports them through `app` and implements the `AppHandle` methods and `AppEvent` variants. If D1 or D3 picks a different name, only the import/alias lines and the call sites listed in section 7 change; the rendering and screen behaviour do not.

### 2.1 Tree and event types (D1 defines, D3 re-exports)

```rust
pub struct UiTree {
    pub root: UiNode,
}

pub struct UiNode {
    pub id: ComponentId,
    pub label: Option<String>,
    pub a11y: Option<String>,
    pub component: UiComponent,
}

pub enum UiComponent {
    Column { spacing: UiSpacing, alignment: UiAlignment, children: Vec<UiNode> },
    Row { spacing: UiSpacing, alignment: UiAlignment, children: Vec<UiNode> },
    Heading,
    Text,
    Divider,
    Badge { tone: UiTone },
    Callout { tone: UiTone },
    Button { variant: UiButtonVariant, disabled: bool },
    Switch { value: bool, disabled: bool },
    TextInput { value: String, disabled: bool },
    Progress { value: Option<f32> },
}

pub enum UiSpacing { Tight, Normal, Loose }
pub enum UiAlignment { Start, Center, End }
pub enum UiTone { Neutral, Success, Warning, Danger }
pub enum UiButtonVariant { Primary, Secondary, Danger }

pub struct ComponentId(String);
impl ComponentId {
    pub fn as_str(&self) -> &str;
}

pub struct UiEvent {
    pub revision: u64,
    pub component: ComponentId,
    pub kind: UiEventKind,
    pub value: UiEventValue,
}

pub enum UiEventKind { Click, Commit }

pub enum UiEventValue {
    Null,
    Bool(bool),
    Text(String),
}
```

`UiTree` carries resolved plain text, not `labelKey`/`a11yKey`. The host adapter (A2/A3) resolves keys from the package `i18n/<locale>.json` with fallback `runtime locale -> base language -> en` before handing the tree to UI, rejects missing keys, and records the request locale in the snapshot so stale-locale snapshots can be replaced. UI renders the strings verbatim as plain text; it never parses HTML, Markdown, URLs or theme values.

`UiComponent` is an exhaustive enum frozen by WIT 1.0.0. Unknown components and unknown keys are rejected during app-side parsing with `plugins.invalid_ui`; UI never sees them. If D1 instead exposes the root as `children: Vec<UiNode>`, `render_ui_tree` iterates that vector and the rest is unchanged.

### 2.2 Plugin summaries and install/grant data

```rust
pub struct PluginSummary {
    pub id: PluginId,
    pub name: String,
    pub version: semver::Version,
    pub enabled: bool,
    pub state: PluginRuntimeState,
    pub settings_page: bool,
    pub origin: PluginOrigin,
    pub installed_at: Option<u64>,
}

pub enum PluginRuntimeState { Pending, Active, Draining, Disabled, Faulted }
pub enum PluginOrigin { Installed, Legacy(LegacyPluginCategory) }
pub enum LegacyPluginCategory { Node, Tool, Extension }

pub enum PluginPermission {
    NetworkOrigin(String),
    NodeRead,
    NodeStatus,
    NodeOutput,
    BrowserControlOrigin(String),
    BrowserExternalOrigin(String),
    BrowserSigninOrigin(String),
    BrowserAttach,
    BrowserCapture,
}

pub struct PendingPluginInstall {
    pub ticket: PluginInstallTicket,
    pub id: PluginId,
    pub name: String,
    pub version: semver::Version,
    pub digest: String,
    pub source_name: String,
    pub permissions: Vec<PluginPermission>,
    pub replaces: Option<semver::Version>,
    pub digest_changed: bool,
}

pub struct PluginSettingsSnapshot {
    pub plugin: PluginId,
    pub plugin_name: String,
    pub generation: u64,
    pub revision: u64,
    pub locale: String,
    pub tree: UiTree,
}

pub struct PluginNodeAction {
    pub id: PluginActionId,
    pub label: String,
    pub plugin_id: PluginId,
    pub plugin_name: String,
    pub media_types: Vec<PluginMediaType>,
    pub destinations: Vec<String>,
}

pub enum PluginMediaType { Image, Video, Audio }

pub struct PluginNodeStatus {
    pub id: PluginNodeStatusId,
    pub node: NodeId,
    pub plugin_id: PluginId,
    pub plugin_name: String,
    pub label: String,
    pub cancellable: bool,
}
```

`PluginNodeAction` contains only actions already permitted by the live manifest, user grants and the active project; UI additionally filters by media type and single selection. `destinations` is the canonical set of origins the action may contact on this invocation; a non-empty list is what triggers the node-action confirmation. `PluginNodeStatus` is already scoped app-side by `(project epoch, canvas, symbol, plugin generation, lease)`; UI keys it by the canvas `NodeId` only.

### 2.3 AppHandle calls (D3)

```rust
impl AppHandle {
    pub async fn list_plugins(&self) -> Result<Vec<PluginSummary>, AppError>;
    pub async fn inspect_plugin_package(&self, path: PathBuf) -> Result<PendingPluginInstall, AppError>;
    pub async fn confirm_plugin_install(&self, ticket: PluginInstallTicket) -> Result<(), AppError>;
    pub async fn set_plugin_enabled(&self, id: &PluginId, enabled: bool) -> Result<(), AppError>;
    pub async fn uninstall_plugin(&self, id: &PluginId, delete_data: bool) -> Result<(), AppError>;
    pub async fn plugin_settings(&self, id: &PluginId, locale: &str) -> Result<PluginSettingsSnapshot, AppError>;
    pub async fn send_plugin_ui_event(&self, id: &PluginId, event: UiEvent) -> Result<(), AppError>;
    pub async fn plugin_node_actions(&self, locale: &str) -> Result<Vec<PluginNodeAction>, AppError>;
    pub async fn invoke_plugin_node_action(&self, action: &PluginActionId, node: &NodeId) -> Result<(), AppError>;
    pub async fn plugin_node_statuses(&self, canvas: &WorkspacePath, locale: &str) -> Result<Vec<PluginNodeStatus>, AppError>;
    pub async fn cancel_plugin_node_status(&self, status: &PluginNodeStatusId) -> Result<(), AppError>;
    pub async fn open_plugin_authoring_guide(&self) -> Result<(), AppError>;
}
```

`inspect_plugin_package` reads the selected file once and returns the single-use, time-bounded ticket bound to the verified bytes, digest, id, version and canonical permission list. `confirm_plugin_install` consumes that exact snapshot. A cancelled install simply drops the ticket; the app expires it.

`uninstall_plugin(id, false)` removes registration and grants and keeps config, credentials, package copy, browser profiles and published project assets. `uninstall_plugin(id, true)` is reached only after the second confirmation and additionally deletes the retained local data listed in the dialog.

### 2.4 App events (D3)

```rust
pub enum AppEvent {
    PluginsChanged,
    PluginUiChanged { plugin: PluginId, generation: u64 },
    PluginNodeStatusChanged { canvas: WorkspacePath },
}
```

`PluginsChanged` covers install, enable, uninstall and grant changes. `PluginUiChanged` is emitted after `on-settings-event` returns a new tree, so one settings page reloads without waking every plugin view. `PluginNodeStatusChanged` is emitted on set/clear/cancel and on generation replacement. All three are scoped app-side by plugin generation and project; A3's `AppSnapshot` does not need plugin fields because the UI caches them in `AppState` and refreshes after `ResyncRequired`.

### 2.5 UI-side cache (A4 adds to `crates/ui/src/state/app_state.rs`)

```rust
pub enum PluginAvailability {
    Loading,
    Ready,
    Unavailable(AppError),
    Failed(AppError),
}

pub enum AppStateEvent {
    PluginsChanged,
    PluginUiChanged { plugin: app::PluginId },
    PluginNodeStatusChanged { canvas: app::WorkspacePath },
}

impl AppState {
    pub fn plugin_availability(&self) -> &PluginAvailability;
    pub fn plugins(&self) -> &[app::PluginSummary];
    pub fn plugin_node_actions(&self) -> &[app::PluginNodeAction];
    pub fn plugin_node_statuses(&self) -> &[app::PluginNodeStatus];
    pub fn refresh_plugins(&mut self, cx: &mut gpui_kit::Context<Self>);
    pub fn refresh_plugin_statuses(&mut self, cx: &mut gpui_kit::Context<Self>);
    pub fn refresh_plugin_labels(&mut self, cx: &mut gpui_kit::Context<Self>);
}
```

`AppState::new` and `AppState::resync` start one plugin refresh. The refresh is generation-guarded, calls `list_plugins`, then `plugin_node_actions(rust_i18n::locale())`, then `plugin_node_statuses(active_canvas, locale)` when a canvas is open, and emits `PluginsChanged` once the coherent cache is stored. `AppEvent::PluginsChanged` triggers the same refresh; `PluginUiChanged` only emits the UI event; `PluginNodeStatusChanged` refreshes statuses when the canvas matches the active one; `SettingsChanged` calls `refresh_plugin_labels` when `rust_i18n::locale()` differs from the locale used by the cache.

## 3. Declarative tree renderer (`crates/ui/src/plugin_ui.rs`)

### 3.1 Validation and limits, before any element is built

`validate_ui_tree(&UiTree) -> Result<(), UiTreeValidationError>` walks the typed tree once and enforces, in this order:

| Check | Rule | Error |
| --- | --- | --- |
| Empty | the tree has no root | `EmptyTree` |
| Node count | every `UiNode` counts 1, including containers, text, dividers and progress; more than 512 rejects the whole tree | `TooManyNodes` |
| Depth | root is depth 1; deeper than 16 rejects the whole tree | `TooDeep` |
| Duplicate ids | `ComponentId` must be unique within the tree | `DuplicateComponentId` |
| Labels | `Heading`, `Text`, `Badge`, `Callout`, `Button`, `Switch`, `TextInput` require `label`; layout containers and `Divider` may omit it | `MissingLabel` |
| Accessible names | `Button`, `Switch`, `TextInput` require `a11y` (label fallback is allowed only when `a11y` is present, not synthesised) | `MissingAccessibleName` |
| String size | every `label`, `a11y` and `TextInput.value` is at most 4096 UTF-8 bytes | `LabelTooLong` |
| Progress | `Some(value)` must be finite and in `0..=1` | `InvalidProgress` |
| Primary buttons | at most one `ButtonVariant::Primary` per tree, so the E0 settings surface keeps one primary action | `MultiplePrimaryButtons` |

```rust
pub enum UiTreeValidationError {
    EmptyTree,
    TooManyNodes,
    TooDeep,
    DuplicateComponentId,
    MissingLabel,
    MissingAccessibleName,
    LabelTooLong,
    InvalidProgress,
    MultiplePrimaryButtons,
}
```

The 256 KiB raw-JSON cap, unknown keys/components, unknown event kinds and invalid bindings are rejected in `plugins` before a typed tree exists; the UI repeats the structural limits defensively because a snapshot can also arrive through a bug or a resync. Validation runs in `PluginsSettingsPage::accept_snapshot`, never inside `render`, so `render` stays pure. A rejected snapshot keeps the last valid tree and shows an inline error; an invalid first snapshot shows the error state with Retry.

`UiTreeValidationError` replaces the current `InvalidComponent`; with a strongly typed enum an unknown component is not representable, so `InvalidComponent` is deleted rather than kept as dead API.

### 3.2 Component mapping

All controls come from `crate::design` or GPUI Kit already used in this repo. No new visual component is introduced.

| WIT `type` | Renderer output | Existing call site to copy |
| --- | --- | --- |
| `column` | `v_flex().w_full().min_w_0().gap(gap).items_start/center/end(alignment)` | `crates/ui/src/design/page.rs:236` (`v_flex().size_full()` page column) |
| `row` | `h_flex().w_full().min_w_0().gap(gap).items_center().justify_start/center/end(alignment).flex_wrap()` | `crates/ui/src/design/page.rs:308` (`h_flex()` in `SectionHeader`) |
| `heading` | `SectionHeader::new(label)` inside a `w_full` wrapper | `crates/ui/src/settings/shell_and_general.rs:2108` (`SectionHeader::new(t!("settings.section.plugins"))`) |
| `text` | `typography(div().min_w_0().whitespace_normal(), TypographyRole::Body, size, cx)` with `text.primary` | `crates/ui/src/settings/connectors.rs:1483` (`read_only_value`) |
| `divider` | `Separator::horizontal().w_full()` | no existing repo use; Kit `gpui_kit::component::separator::Separator` (the only first use) |
| `badge` | `StatusBadge::new(tone, label)` | `crates/ui/src/design/gallery.rs:573` (`StatusBadge::new(*tone, ..)`) |
| `callout` | `InlineAlert::new(id, label).tone(tone)` | `crates/ui/src/canvas/run_bar.rs:1099` (`InlineAlert::new("run-bar-error", ..).tone(StatusTone::Danger)`) |
| `button` | `action_button(id, enabled, cx)` plus `.primary()` / `.outline()` / `.danger()`, `.label(label)`, `.accessibility_label(a11y)`, `.tooltip(plugins.ui.disabled)` when disabled | `crates/ui/src/home/plugins.rs:36` (`action_button(...).ghost()`) |
| `switch` | `selection_switch(id, a11y, size, enabled, checked, cx).disabled(disabled).tab_stop(!disabled)` with the visible `label` rendered beside it in an `h_flex` | `crates/ui/src/settings/shell_and_general.rs:1409` (`selection_switch(...)`) |
| `textInput` | `Field::new(label).child(input_style(Input::new(&state), size, enabled, focused, false, cx).aria_label(a11y))`, using a page-owned `Entity<InputState>` | `crates/ui/src/settings.rs:159` (`input_field`) and `crates/ui/src/design.rs:240` (`input_style`) |
| `progress` | Kit `Progress::new(id).value(value * 100.0)`; `None` renders `.loading(true)` and `.accessibility_label(label)` when present | `crates/ui/src/home/home.rs:2047` (`Progress::new(...)`) |

Tone mapping is one-to-one: `Neutral -> StatusTone::Neutral`, `Success`, `Warning`, `Danger`.

Spacing maps to tokens, not literals: `Tight -> theme.style.space.control_gap`, `Normal -> theme.style.space.section_gap`, `Loose -> theme.style.space.section_gap * 2.0`. Alignment maps to `items_*` for a column (cross axis) and `justify_*` for a row (main axis); rows always align items centre vertically. Button, badge and switch children are wrapped in an `h_flex` so they keep their intrinsic width; text and callouts take the full width.

Signature:

```rust
pub fn render_ui_tree(
    plugin: &app::PluginId,
    tree: &app::UiTree,
    inputs: &HashMap<String, Entity<InputState>>,
    enabled: bool,
    window: &mut Window,
    cx: &mut App,
    on_event: PluginUiEventSink,
) -> AnyElement;
```

```rust
pub type PluginUiEventSink =
    Rc<dyn Fn(PluginUiEventDraft, &mut Window, &mut App)>;

pub struct PluginUiEventDraft {
    pub component: app::ComponentId,
    pub kind: app::UiEventKind,
    pub value: app::UiEventValue,
}
```

The renderer owns no state, creates no entities, subscribes to nothing, and never calls `cx.notify()`. `enabled = false` is used only when the page is read-only (for example a faulted plugin); the single-flight rule is enforced by the page ignoring new events, not by disabling controls, so focus and text editing are not disturbed between a commit and the next snapshot.

### 3.3 Stable ElementId scheme

All ids are `NamedChild` trees, never concatenated strings and never list indices:

```rust
pub fn scoped_element_id(prefix: &'static str, plugin: &app::PluginId) -> ElementId {
    ElementId::from((ElementId::from(prefix), plugin.as_str().to_owned()))
}

pub fn node_element_id(plugin: &app::PluginId, node: &app::ComponentId) -> ElementId {
    ElementId::from((scoped_element_id("plugin-ui", plugin), node.as_str().to_owned()))
}
```

So a node renders as `NamedChild(NamedChild(Name("plugin-ui"), plugin_id), node_id)`. Row controls append a static child name: `ElementId::from((scoped_element_id("plugin-row", plugin), "toggle"))`, `... "configure"`, `... "menu"`. Dialogs use `plugin-install`, `plugin-uninstall`, `plugin-delete-data`, `plugin-action-confirm`; `DialogActions` already appends `-cancel` and `-primary`. Permission rows use the canonical permission token as the child name (`node_read`, `network:<origin>`, ...), so repeated dialog frames keep the same ids. Node-status cancel uses `ElementId::from((node_element_id(plugin, node), status.id.as_str()))`.

Ids are stable across tree revisions and locale changes. They change only when the domain changes (plugin id, node id, permission token), which is exactly when focus must not be retained.

### 3.4 Focus restoration

| Transition | Restore target |
| --- | --- |
| Install dialog opens from the header button | `PluginsView::install_focus` (the header button uses `Button::track_focus`) |
| Install dialog cancel/Escape/success | `install_focus`; if the button no longer renders (capability disappeared), the page `region` |
| Card overflow menu opens | per-plugin `menu` FocusHandle passed through `IconButton::track_focus` (new pass-through, section 7) |
| Card menu dismiss | that plugin's `menu` handle |
| Uninstall / delete-data dialog opens from the menu | the menu handle captured at dialog creation |
| Uninstall success removes the card | one frame later check `FocusHandle::is_rendered`; fall back to the page `region` |
| Settings row menu/dialog | the row's `menu` or `configure` handle, tracked by the row's `IconButton`/`Button` |
| Plugin page opens | `PluginsSettingsPage::page_focus` on the next frame |
| Plugin page back | the row `configure` handle that opened it; if that row is gone, `page_focus` |
| Snapshot refresh removes the focused node | after one frame, if `window.focused(cx)` is `None` or the handle is not rendered, focus `page_focus` |
| Node menu dismiss | `SemanticCanvasPanel::focus_handle` |
| Node action dialog cancel/success | `SemanticCanvasPanel::focus_handle` |

Dialogs capture the restore handle before `window.open_app_dialog`; on `on_cancel` they call `window.defer(move |window, cx| window.focus(&restore, cx))`. On a successful async confirm, they close the dialog and defer the same focus restore. If `window.has_active_dialog(cx)` is already true, the show functions return without opening a second modal.

### 3.5 Keyboard navigation

- Native GPUI tab order, depth-first over the tree. Layout containers, headings, text, badges, callouts and dividers are not tab stops. Buttons, switches and inputs are; disabled controls are removed from the tab order.
- Space or Enter activates a button; Space toggles a switch; Enter commits a text input; Tab and Shift+Tab move between controls. No custom arrow-key roving focus is added inside the tree; arrow keys on menus and selects remain owned by Kit.
- `Escape` inside the page is left to the shell and overlays. The page does not bind `Escape`, so it cannot hijack a dialog or menu close.
- The page container is `track_focus` + `tab_stop(true)` so `F6`/`Shift+F6` region cycling from the shell lands in the settings page, not on an invisible wrapper.
- Menus keep Kit behaviour: Up/Down move, Right opens a submenu, Left returns, Enter activates, Escape closes and restores the trigger.
- The page traps nothing. `Tab` from the last control leaves the plugin tree into the settings shell.

### 3.6 Single scroll ownership

- Home plugins: the only scroll is `PageScaffold`'s content column (`crates/ui/src/design/page.rs:242-257`, `overflow_y_scroll` at `crates/ui/src/design/page.rs:247`). The plugin card grid wraps; it never creates its own scroll.
- Settings list and plugin page: `SettingsShell::render_page` already wraps every section in `PageScaffold` with `PageWidth::Reading` (`crates/ui/src/settings/shell_and_general.rs:2351-2368`). `PluginsSettingsPage` renders flow content only and never calls `overflow_y_scroll`.
- Dialogs: the `AppDialog` body is the only scroller inside the modal (`crates/ui/src/design/dialog.rs:231-251`). Long permission lists and long action-destination lists scroll there.
- Menus: Kit `PopupMenu` owns its own scroll.
- Node status: no scroll; the row truncates and exposes the full text through the accessible name.

### 3.7 Inputs, events and single-flight

`PluginsSettingsPage` owns `HashMap<String, Entity<InputState>>`, keyed by `ComponentId`. `sync_inputs(tree, window, cx)` runs when a snapshot is accepted, never in render:

- removes entries whose ids are no longer `textInput` nodes;
- creates `InputState` for new ids with `InputState::new(window, cx).default_value(value)`;
- for an existing input that is not focused, `set_value` to the host value if it differs;
- for a focused input, leaves the user text untouched until the next commit; the host value replaces it when the next snapshot arrives and the input is no longer focused.

Each input subscribes with `cx.subscribe_in` to `InputEvent`:
- `PressEnter { .. }` and `Blur` call `commit_input(id)`, which sends `UiEventKind::Commit` with the current string only when it differs from the last host value;
- `Change`, `Focus` just notify for redraw and to keep the last-value map current.

Switch `on_change` sends `UiEventKind::Commit` with `UiEventValue::Bool(checked)` immediately. Button click sends `UiEventKind::Click` with `UiEventValue::Null`. Progress sends nothing.

`send_event`:

1. returns immediately if `self.pending.is_some()` (at most one interaction in flight);
2. copies the snapshot `revision`, sets `pending = Some(component)`, and calls `AppHandle::send_plugin_ui_event(&plugin, UiEvent { revision, component, kind, value })` in a `cx.spawn`;
3. on an error, clears `pending`, stores the localized error and notifies;
4. on success, waits for `AppStateEvent::PluginUiChanged { plugin }`; `reload` fetches the new snapshot, and `accept_snapshot` clears `pending`.

While pending, the page renders the last valid tree, adds a small `Spinner` plus `settings.plugins.pending` in the card header, and leaves focus where it is. A second click or commit is ignored, not queued. This satisfies “retaining the last valid tree or displaying an error until the new snapshot arrives” without optimistic mutations of plugin state.

`accept_snapshot` stale rules:
- drop when `generation < current generation`;
- drop when `generation == current` and `revision < current revision`;
- drop when `generation == current`, `revision == current revision` and `locale == current locale`;
- otherwise replace, reset `pending`, `sync_inputs`, and notify.

### 3.8 Page-level states

`PluginSettingsPage` renders exactly one of:

- loading: `h_flex` with `Spinner` and `settings.plugins.loading`;
- no settings page: `InlineAlert Info` with `settings.plugins.no_page`;
- error/invalid tree: `InlineAlert Danger` with the localized `error.plugins.invalid_ui` or the app error, optional quoted `external_message`, and a Retry action (`shell.action.retry`) that refetches;
- ready: optional warning `InlineAlert` above the last valid tree, then one `Surface::Card` with `padding(panel_padding)` containing `render_ui_tree`.

The tree is never wrapped in its own `PageScaffold` or a second card per container; the host card is the only surface so a plugin cannot imitate host chrome.

## 4. Screens

### 4.1 Home `plugins` route — list and install management

Reuses `PageScaffold` (`PageWidth::Wide`), `Surface` Card, `SectionHeader`, `EmptyState`, `InlineAlert`, `StatusBadge`, `selection_switch`, `action_button`, `IconButton`, `AppMenu`, `AppDialog` helpers, `Toast`, `RevealBatch`.

Layout:

```text
plugins-region (focusable, existing id)
└ PageScaffold("plugins-page", Wide)
  ├ title: plugins.title
  ├ count: plugins.count (installed plugins only)
  ├ actions: [Install plugin… primary, tracks install_focus]
  ├ InlineAlert (only when capability unavailable or list load failed)
  ├ EmptyState Page (no installed plugins, icon Concept::Plugins, action Install plugin…)
  ├ Surface Card (legacy group, only when legacy entries exist)
  │  ├ SectionHeader plugins.legacy.title + InlineAlert Info description
  │  └ legacy rows: name, type badge, installed date, Migration guide button
  └ measured grid (columns = clamp((width + gutter) / (280 + gutter), 1, 4))
     └ Surface Card per installed plugin
        ├ h_flex: Puzzle icon, name (Body, truncate with tooltip), spacer, StatusBadge
        ├ Caption: plugins.card.meta (id · version)
        ├ Caption: faulted hint when state = Faulted
        └ h_flex: switch, Configure… (only when settings_page), overflow IconButton
```

Details:

- Ordering: installed plugins by display name case-insensitively, then id; legacy entries last. Stable across refreshes.
- Grid measurement copies `crates/ui/src/design/feature_row.rs:80-110` (`container_query` + `use_keyed_state`) so the minimum card width 280 holds at 960×700 and 1280 without a feature row.
- Install button: `button_state(action_button(...), enabled, installing, cx)` with label `plugins.install` or `plugins.install.running`, icon `Concept::Add`. It calls `cx.prompt_for_paths` with `files: true`, `multiple: false`, then `inspect_plugin_package`; on `Ok(PendingPluginInstall)` it opens the permission dialog; on error it sets the page `InlineAlert Danger` with the localized error and quoted external message; a cancelled picker does nothing; a picker failure shows `Toast` with `plugins.install.picker_failed`.
- Enable switch: `selection_switch` with a11y label `plugins.card.enable`/`plugins.card.disable`; disabled while the plugin state is Pending or Draining, or while that id is busy; on change calls `set_plugin_enabled` and waits for `PluginsChanged`.
- Configure: `action_button(...).outline().label(plugins.card.configure)` emits `OpenPluginSettings(plugin_id)`; Root navigates to `Route::Settings(SettingsSection::Plugins)` and selects the plugin. Keyboard path is the button; the card itself is not clickable.
- Overflow menu: `AppMenu` with `Uninstall…` (`AppMenuItem::new(...).danger()`), and for a legacy entry only `Open migration guide`; menu opens through the shared `plugin_row_menu` helper, focus restored on dismiss.
- Faulted: badge `plugins.state.faulted`, switch remains on so disabling then enabling retries, caption `plugins.faulted.hint`.
- Legacy: no switch; badge `plugins.state.unsupported` (Warning); type caption `plugins.legacy.type.*`; button `plugins.legacy.guide` calls `open_plugin_authoring_guide`.
- Capability unavailable: header install is hidden, grid is replaced by `InlineAlert Info` titled `plugins.unavailable`, detail = localized `error.plugins.capability_unavailable`, action = existing “Open Connectors” button (`plugins.connectors`) navigating to `Settings(Connectors)`.
- List load failure (not capability): `InlineAlert Danger` with the localized error and a Retry action calling `AppState::refresh_plugins`.

### 4.2 Permission confirmation dialog

`AppDialog::new("plugin-install")`, `DialogVariant::Form`, `DialogSize::Medium`, `DialogActions::cancel("shell.action.cancel").primary("plugins.permission.confirm")`, no scrim close (`dirty` false but `on_cancel` explicit).

Content, top to bottom:

- title `plugins.permission.title` with plugin name and version;
- subtitle `plugins.permission.body`;
- `Field` rows for `plugins.permission.source` (file name verbatim), `plugins.permission.id`, and `plugins.permission.digest` (first 16 hex characters in `TypographyRole::Code` plus an `IconButton` labelled `plugins.permission.copy_digest` that copies the full digest);
- when `replaces` is `Some`, `InlineAlert Warning` with `plugins.permission.upgrade`; when `digest_changed`, the same alert adds `plugins.permission.digest_changed`;
- `SectionHeader::new(plugins.permission.permissions)`, then one row per permission in the app-supplied canonical order: `h_flex` with a small `Concept::Check` icon, a `Body` label, and for origin permissions a second line in `TypographyRole::Code` with the origin; the origin is part of the localized template (`plugins.permission.network`, `browser_control`, ...), so the user sees exactly where data is sent;
- `plugins.permission.origin_note` as a caption below origin rows;
- `plugins.permission.none` when the list is empty.

Pressing Install calls `confirm_plugin_install(ticket)` in a spawn with an inline submitting state; on success it closes, shows `Toast::success(plugins.notice.installed)`, and restores focus; on failure it keeps the dialog open and shows the localized error inside the body. Escape and Cancel close and drop the ticket without calling install. At most one modal at a time.

### 4.3 Uninstall and permanent deletion

Two confirmations, both `AppDialog`, never one combined dialog:

1. `plugin-uninstall`, `DialogVariant::Destructive`, `DialogSize::Small`: title `plugins.uninstall.title` (names the plugin), subtitle `plugins.uninstall.body` (states that config, credentials and project content are kept), actions `DialogActions::leading(Delete local data… outline danger).cancel(shell.action.cancel).primary(plugins.uninstall.confirm)`. Confirm calls `uninstall_plugin(id, false)` and closes on success. Cancel restores focus and makes no app call.
2. `plugin-delete-data`, `DialogVariant::Destructive`, `DialogSize::Small`, opened only from the leading button after closing dialog 1: title `plugins.delete_data.title`, subtitle `plugins.delete_data.body` lists exactly what is deleted (installed package copy, configuration, credentials) and what is kept (project content, published media); primary `plugins.delete_data.confirm` calls `uninstall_plugin(id, true)`. Cancel makes no app call. Success shows `Toast::success(plugins.notice.data_deleted)`.

The row menu never exposes deletion directly, so permanent deletion always requires the second confirmation. The destructive dialog has the standard danger icon from `AppDialog`; no “delete all” and no bulk action exists.

### 4.4 `settings-plugins` — list and plugin page

`SettingsShell` keeps ownership of the single `PageScaffold` (`Reading`). A new `PluginsSettingsPage` entity supplies the body, the page title and the back action.

List state (no plugin selected):

```text
Surface Card
├ SectionHeader settings.plugins.installed, trailing plugins.count
├ EmptyState Inline settings.plugins.empty
└ SettingRow per installed plugin
   title: plugin name verbatim
   description: plugins.card.meta (id · version)
   control: switch, Configure… (when settings_page), overflow menu
├ FormActions: secondary “Open plugins page” (settings.plugins.open)
└ Surface Card settings.plugins.media_tools
   SettingRow FFmpeg: description settings.plugins.ffmpeg.description,
     control StatusBadge Neutral settings.plugins.not_available
   SettingRow Local models: description settings.plugins.local_models.description,
     control StatusBadge Neutral settings.plugins.not_available
```

This preserves the existing FFmpeg and local-model entries. Their pages remain owned by their modules and are intentionally not built in A4; `crates/ui/src/settings/media_and_local_models.rs` stays as the stub marker, and the rows are disabled with the “Not available yet” badge.

If plugin support is unavailable, the section renders only `InlineAlert Info` with `settings.plugins.unavailable` and no “Open plugins page” button, exactly as SCREENS.md requires.

Plugin detail state (selected):

```text
PageScaffold title = plugin name
back: settings.plugins.all
body:
├ Caption: id · version, StatusBadge state
├ InlineAlert Danger (error/invalid, optional Retry)
├ InlineAlert Warning (last valid tree retained after a rejected refresh)
└ Surface Card (padding panel_padding)
   └ render_ui_tree(...)
```

Opening a plugin from the settings list stores that row's Configure focus handle as the restore target; opening from the home list passes the settings page focus. Back closes the detail, clears the tree and inputs, and restores the saved target. Leaving the settings Plugins section clears the selection, so re-entering shows the list. A plugin uninstalled or disabled while open closes the detail and shows the list (or the unavailable alert when the whole capability disappears).

### 4.5 Plugin actions in the semantic node menu

Current code: `GraphEvent::ContextMenu` with `GraphTarget::Node` calls `SemanticCanvasPanel::open_node_menu` (`crates/ui/src/canvas/nodes/semantic.rs:3085-3092`), which builds `node_menu(panel, address, multi)` (`:4088-4135`). There is no `node_card.rs` and no `NodeCardAction` in this checkout; the menu is built by that free function. A4 extends that function, it does not create a parallel action enum.

`open_node_menu` computes, before `PopupMenu::build`:

```rust
let media = card_plugin_media_type(&card);
let plugin_actions = if self.selection.nodes().len() == 1 {
    media.map(|media| {
        self.app_state
            .read(cx)
            .plugin_node_actions()
            .iter()
            .filter(|action| action.media_types.contains(&media))
            .cloned()
            .collect::<Vec<_>>()
    }).unwrap_or_default()
} else {
    Vec::new()
};
```

`card_plugin_media_type` maps `Reference` with an `Image`/`Video`/`Audio` generation to that media type, `Media` to `Image`, and `Note`, `Group`, `Previz` or a text generation to `None`. Multi-selection omits plugin actions because the active node is ambiguous; the existing Group/Arrange/Delete/Copy items are unchanged.

`node_menu(panel, address, multi, plugin_actions)` appends one `submenu` after Copy address:

```text
Delete from canvas
Copy address
Plugin actions ▸
  <action label>                         (up to 11)
  <action label>
  <N more actions are hidden>            (disabled, only when truncated)
```

`plugin_ui::plugin_node_actions_menu(actions, on_select) -> Option<AppMenu>` returns `None` when empty. It orders by the app-supplied order, disambiguates equal labels by appending `(<plugin name>)`, and caps at 11 visible plus one disabled overflow row because `AppMenu::debug_assert_shape` allows at most 12 commands (`crates/ui/src/design/menu.rs:11,230-244`). Selecting an action:

- if `action.destinations` is empty, spawns `invoke_plugin_node_action` immediately;
- otherwise opens the node-action confirmation first (section 4.6).

On any error, `ErrorCenter::report("canvas.plugin_action", error, cx)`. The menu subscription changes from `cx.subscribe` to `cx.subscribe_in` so dismissal restores `self.focus_handle`; selecting a dialog-producing action lets the dialog take focus afterwards.

### 4.6 Node-action data prompt

`AppDialog` `Confirm`, `DialogSize::Medium`, id `plugin-action-confirm`:

- title `plugins.action.title` with the action label;
- subtitle `plugins.action.body` with the plugin name;
- `Field` row `plugins.action.node` with the node title (verbatim);
- one `TypographyRole::Code` line per destination, in app order;
- caption `plugins.permission.origin_note`;
- actions Cancel / `plugins.action.confirm`.

Confirm closes and spawns `invoke_plugin_node_action`. This is the same prompt family required for compiled content, output import and browser grants; Sprint B/C reuse the destination-list builder, while A4 ships the node-menu variant.

### 4.7 Read-only transient node status

The semantic card is drawn by `semantic_card_element` (`crates/ui/src/canvas/nodes/semantic.rs:3858-4020`), called from the node renderer (`:3305-3330`). The existing status row exists only for generation cards and derives from `SemanticCardStatus` (freshness/generation). Plugin status must not touch that.

A4 adds:

```rust
plugin_statuses: HashMap<NodeId, app::PluginNodeStatus>,
cancelling_statuses: HashSet<app::PluginNodeStatusId>,
```

`refresh_plugin_statuses` copies `app_state.plugin_node_statuses()` into the map, keeps only nodes still present in `self.projection`, and prunes `cancelling_statuses` to statuses still present. It runs on `AppStateEvent::PluginsChanged`, `PluginNodeStatusChanged`, `SnapshotReplaced` and `ProjectChanged`; project close drops the panel, and generation replacement arrives as a status change.

The node renderer builds `plugin_ui::plugin_status_row(status, cancelling, on_cancel, cx)` and passes it as an extra `Option<AnyElement>` to `semantic_card_element`, which appends it after the existing generation status row. The row is:

```text
h_flex (items_center, gap control_gap)
├ StatusDot(StatusTone::Running)
├ Caption: status.label (truncate, min_w_0)
└ when cancellable: IconButton(Concept::Close, canvas.semantic.plugin_status.cancel)
   when cancelling: Caption canvas.semantic.plugin_status.cancelling, button disabled
```

The accessible name is `canvas.semantic.plugin_status.by` with plugin and label. The cancel button calls `cancel_plugin_node_status` through a panel method that inserts into `cancelling_statuses` before the spawn; on error it removes the entry and reports through `ErrorCenter`. The row is read-only otherwise: no click opens settings, no drag, no persisted state, no interaction with `TaskState`, `RunBarPhase`, `SemanticTaskState`, candidate strips or DAG scheduling.

## 5. UI-side Rust signatures by file

### `crates/ui/src/plugin_ui.rs`

```rust
pub const MAX_UI_TREE_NODES: usize = 512;
pub const MAX_UI_TREE_DEPTH: usize = 16;
pub const MAX_UI_LABEL_BYTES: usize = 4096;
pub const MAX_PLUGIN_NODE_MENU_ACTIONS: usize = 11;

pub enum UiTreeValidationError { EmptyTree, TooManyNodes, TooDeep, DuplicateComponentId, MissingLabel, MissingAccessibleName, LabelTooLong, InvalidProgress, MultiplePrimaryButtons }

pub fn validate_ui_tree(tree: &app::UiTree) -> Result<(), UiTreeValidationError>;
pub fn render_ui_tree(plugin: &app::PluginId, tree: &app::UiTree, inputs: &HashMap<String, Entity<InputState>>, enabled: bool, window: &mut Window, cx: &mut App, on_event: PluginUiEventSink) -> AnyElement;
pub fn scoped_element_id(prefix: &'static str, plugin: &app::PluginId) -> ElementId;
pub fn node_element_id(plugin: &app::PluginId, node: &app::ComponentId) -> ElementId;
pub fn collect_text_inputs(tree: &app::UiTree) -> Vec<(&app::ComponentId, &str, bool)>;
pub fn plugin_node_actions_menu(actions: &[app::PluginNodeAction], on_select: Rc<dyn Fn(&app::PluginActionId, &mut Window, &mut App)>) -> Option<AppMenu>;
pub fn plugin_state_badge(summary: &app::PluginSummary) -> StatusBadge;
pub fn permission_rows(permissions: &[app::PluginPermission], cx: &App) -> Vec<AnyElement>;
pub fn plugin_status_row(status: &app::PluginNodeStatus, cancelling: bool, on_cancel: Rc<dyn Fn(&mut Window, &mut App)>, cx: &App) -> AnyElement;

pub(crate) fn plugin_row_menu(plugin: app::PluginSummary, app_state: Entity<AppState>, restore: FocusHandle, window: &mut Window, cx: &mut App) -> Entity<PopupMenu>;
pub(crate) fn show_install_confirmation(pending: app::PendingPluginInstall, app_state: Entity<AppState>, restore: FocusHandle, window: &mut Window, cx: &mut App) -> Entity<PluginDialogState>;
pub(crate) fn show_uninstall_confirmation(plugin: app::PluginSummary, app_state: Entity<AppState>, restore: FocusHandle, window: &mut Window, cx: &mut App) -> Entity<PluginDialogState>;
pub(crate) fn show_delete_data_confirmation(plugin: app::PluginSummary, app_state: Entity<AppState>, restore: FocusHandle, window: &mut Window, cx: &mut App) -> Entity<PluginDialogState>;
pub(crate) fn show_plugin_action_confirmation(action: app::PluginNodeAction, node: app::NodeId, node_title: SharedString, restore: FocusHandle, window: &mut Window, cx: &mut App, on_confirm: Rc<dyn Fn(&mut Window, &mut App)>);
```

`PluginDialogState` is an entity with `submitting: bool` and `error: Option<LocalizedError>`; it renders the inline error with the quoted external message. The dialog builder closures rebuild from it each frame, so the primary button is disabled while submitting and the error appears without closing.

### `crates/ui/src/home/plugins.rs`

```rust
pub struct OpenPluginSettings(pub app::PluginId);

pub struct PluginsView {
    app_state: Entity<AppState>,
    region: FocusHandle,
    install_focus: FocusHandle,
    card_focus: HashMap<app::PluginId, PluginCardFocus>,
    reveal: RevealBatch,
    installing: bool,
    busy: HashSet<app::PluginId>,
    menu: Option<Entity<PopupMenu>>,
    error: Option<LocalizedError>,
    _subscriptions: Vec<Subscription>,
}

struct PluginCardFocus { configure: FocusHandle, menu: FocusHandle }

impl PluginsView {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub(crate) fn skip_reveal(&mut self, cx: &mut Context<Self>);
    fn sync_plugins(&mut self, cx: &mut Context<Self>);
    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn inspect_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>);
    fn pending_install(&mut self, pending: app::PendingPluginInstall, window: &mut Window, cx: &mut Context<Self>);
    fn set_enabled(&mut self, id: app::PluginId, enabled: bool, cx: &mut Context<Self>);
    fn open_menu(&mut self, plugin: app::PluginSummary, restore: FocusHandle, window: &mut Window, cx: &mut Context<Self>);
    pub(crate) fn snapshot_open_install(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String>;
    pub(crate) fn snapshot_open_uninstall(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String>;
    pub(crate) fn snapshot_open_delete_data(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String>;
}

impl EventEmitter<Navigate> for PluginsView {}
impl EventEmitter<OpenPluginSettings> for PluginsView {}
impl Render for PluginsView {}
```

### `crates/ui/src/settings/plugins.rs` (new logical component)

```rust
pub struct PluginsSettingsPage {
    app_state: Entity<AppState>,
    selected: Option<app::PluginId>,
    snapshot: Option<app::PluginSettingsSnapshot>,
    generation: u64,
    revision: u64,
    locale: String,
    inputs: HashMap<String, Entity<InputState>>,
    input_values: HashMap<String, String>,
    pending: Option<app::ComponentId>,
    load: PluginPageLoad,
    error: Option<PluginPageError>,
    row_focus: HashMap<app::PluginId, PluginCardFocus>,
    menu: Option<Entity<PopupMenu>>,
    page_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

enum PluginPageLoad { Idle, Loading, Ready, Failed }

pub struct PluginPageError { message: SharedString, detail: Option<SharedString> }

impl PluginsSettingsPage {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn open_plugin(&mut self, id: app::PluginId, restore: FocusHandle, cx: &mut Context<Self>);
    pub fn focus_page(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn close_plugin(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn clear(&mut self, cx: &mut Context<Self>);
    pub fn page_title(&self) -> Option<SharedString>;
    pub fn is_detail(&self) -> bool;
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn accept_snapshot(&mut self, snapshot: app::PluginSettingsSnapshot, window: &mut Window, cx: &mut Context<Self>);
    fn sync_inputs(&mut self, tree: &app::UiTree, window: &mut Window, cx: &mut Context<Self>);
    fn send_event(&mut self, component: app::ComponentId, kind: app::UiEventKind, value: app::UiEventValue, cx: &mut Context<Self>);
    fn set_enabled(&mut self, id: app::PluginId, enabled: bool, cx: &mut Context<Self>);
    fn open_menu(&mut self, plugin: app::PluginSummary, restore: FocusHandle, window: &mut Window, cx: &mut Context<Self>);
    pub(crate) fn snapshot_open_plugin(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String>;
}

impl Render for PluginsSettingsPage {}
```

### `crates/ui/src/settings/shell_and_general.rs`

```rust
struct SettingsShell {
    // existing fields
    plugins_page: Entity<PluginsSettingsPage>,
}

impl SettingsShell {
    pub fn open_plugin_settings(&mut self, id: app::PluginId, restore: FocusHandle, window: &mut Window, cx: &mut Context<Self>);
    pub(crate) fn snapshot_open_plugin_settings(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String>;
    fn render_plugins(&mut self, cx: &mut Context<Self>) -> AnyElement;
}
```

`render_page` keeps `PageScaffold::new(section.title())` for the list, and when `plugins_page.is_detail()` uses the plugin name as title and `plugins_page.page_title()` plus `PageScaffold::back(settings.plugins.all, ...)` that calls `close_plugin`. The `render_plugins` body is `self.plugins_page.clone().into_any_element()`; the existing `surface_card`, `SectionHeader` and `InlineAlert` imports are reused.

### `crates/ui/src/canvas/nodes/semantic.rs`

```rust
struct SemanticCanvasPanel {
    // existing fields
    plugin_statuses: HashMap<NodeId, app::PluginNodeStatus>,
    cancelling_statuses: HashSet<app::PluginNodeStatusId>,
}

impl SemanticCanvasPanel {
    fn refresh_plugin_statuses(&mut self, cx: &mut Context<Self>);
    fn plugin_status_element(&self, node: &NodeId, cx: &mut App) -> Option<AnyElement>;
    fn invoke_plugin_action(&mut self, action: app::PluginNodeAction, node: NodeId, window: &mut Window, cx: &mut Context<Self>);
    fn dispatch_plugin_action(&mut self, id: app::PluginActionId, node: NodeId, cx: &mut Context<Self>);
    fn cancel_plugin_status(&mut self, id: app::PluginNodeStatusId, cx: &mut Context<Self>);
}

fn card_plugin_media_type(card: &SemanticCard) -> Option<app::PluginMediaType>;
fn node_menu(panel: WeakEntity<SemanticCanvasPanel>, address: Option<String>, multi: bool, plugin_actions: Vec<app::PluginNodeAction>) -> AppMenu;
```

`Subscribe` adds `AppStateEvent::PluginsChanged | PluginNodeStatusChanged { .. } => self.refresh_plugin_statuses(cx)`; `open_node_menu` reads `plugin_node_actions()` synchronously from the cache; `semantic_card_element` gains one `plugin_status: Option<AnyElement>` parameter.

### `crates/ui/src/shell/root.rs`

```rust
struct AppShell {
    pending_plugin_settings: Option<app::PluginId>,
    // existing fields
}

impl AppShell {
    fn open_plugin_settings(&mut self, id: app::PluginId, cx: &mut Context<Self>);
    pub(crate) fn snapshot_open_plugin_settings(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String>;
}
```

`Route::Plugins` constructs `PluginsView::new(app_state, window, cx)` and adds a second subscription for `OpenPluginSettings` after `ensure_view`, because `ensure_view` only forwards `Navigate`. `open_plugin_settings` stores the id and calls `navigate(Route::Settings(SettingsSection::Plugins), cx)`; the `Route::Settings` arm of `ensure_route_view` sees the pending id after creating or reusing the settings view and calls `settings.update(|settings, cx| settings.open_plugin_settings(id, settings.page_focus(), window, cx))`, then clears the pending field. The AppState event match adds the three new variants as no-ops.

### `crates/ui/src/state/app_state.rs`

Adds the `PluginAvailability`, `PluginCache` and `AppStateEvent` variants from section 2.5; `new` and `resync` start `refresh_plugins`; `apply_event` handles `AppEvent::PluginsChanged`, `PluginUiChanged` and `PluginNodeStatusChanged`; `SettingsChanged` refreshes labels when the locale differs. `refresh_plugins` uses a request generation counter and the existing `cx.spawn`/`WeakEntity` pattern from `refresh_projects` (`crates/ui/src/state/app_state.rs:408-422`).

## 6. i18n keys

All keys use `_version: 2` files and `%{name}` interpolation. English uses typographic apostrophes and `…`; no ASCII three-dot ellipsis.

### `crates/ui/locales/plugins.yml` (add after the existing three keys)

| Key | en | zh-CN |
| --- | --- | --- |
| `plugins.count` | `%{count} plugins` | `%{count} 个插件` |
| `plugins.count_one` | `%{count} plugin` | `%{count} 个插件` |
| `plugins.loading` | `Loading plugins…` | `正在加载插件…` |
| `plugins.install` | `Install plugin…` | `安装插件…` |
| `plugins.install.running` | `Checking package…` | `正在检查安装包…` |
| `plugins.install.picker_failed` | `The file picker could not open.` | `无法打开文件选择器。` |
| `plugins.empty.title` | `No plugins installed` | `尚未安装插件` |
| `plugins.empty.description` | `Plugins add settings pages and node actions to Openflow. Install a package to begin.` | `插件可以为 Openflow 添加设置页和节点操作。安装安装包即可开始。` |
| `plugins.card.meta` | `%{id} · %{version}` | `%{id} · %{version}` |
| `plugins.card.configure` | `Configure…` | `配置…` |
| `plugins.card.enable` | `Enable %{name}` | `启用 %{name}` |
| `plugins.card.disable` | `Disable %{name}` | `停用 %{name}` |
| `plugins.card.menu` | `Plugin actions for %{name}` | `%{name} 的插件操作` |
| `plugins.card.uninstall` | `Uninstall…` | `卸载…` |
| `plugins.card.delete_data` | `Delete local data…` | `删除本地数据…` |
| `plugins.state.pending` | `Starting` | `正在启动` |
| `plugins.state.active` | `Enabled` | `已启用` |
| `plugins.state.draining` | `Stopping` | `正在停止` |
| `plugins.state.disabled` | `Disabled` | `已停用` |
| `plugins.state.faulted` | `Failed` | `运行失败` |
| `plugins.state.unsupported` | `Incompatible` | `不兼容` |
| `plugins.faulted.hint` | `This plugin stopped after an error. Disable and enable it to try again.` | `此插件因错误停止。停用后再启用即可重试。` |
| `plugins.legacy.title` | `Legacy plugins` | `旧版插件` |
| `plugins.legacy.description` | `These JavaScript plugins are read-only in this version and cannot run.` | `这些 JavaScript 插件在此版本中为只读，无法运行。` |
| `plugins.legacy.guide` | `Open migration guide` | `打开迁移指南` |
| `plugins.legacy.installed` | `Installed on %{date}` | `安装于 %{date}` |
| `plugins.legacy.type.node` | `Node` | `节点` |
| `plugins.legacy.type.tool` | `Tool` | `工具` |
| `plugins.legacy.type.extension` | `Extension` | `扩展` |
| `plugins.notice.installed` | `Installed %{name}.` | `已安装 %{name}。` |
| `plugins.notice.uninstalled` | `Uninstalled %{name}.` | `已卸载 %{name}。` |
| `plugins.notice.data_deleted` | `Deleted local data for %{name}.` | `已删除 %{name} 的本地数据。` |
| `plugins.permission.title` | `Install %{name} %{version}?` | `安装 %{name} %{version}？` |
| `plugins.permission.body` | `Review what this plugin can access before installing it.` | `安装前请检查此插件可以访问的内容。` |
| `plugins.permission.source` | `Package` | `安装包` |
| `plugins.permission.id` | `Plugin ID` | `插件 ID` |
| `plugins.permission.digest` | `SHA-256` | `SHA-256` |
| `plugins.permission.copy_digest` | `Copy SHA-256` | `复制 SHA-256` |
| `plugins.permission.permissions` | `Permissions` | `权限` |
| `plugins.permission.none` | `This plugin requests no permissions.` | `此插件未请求任何权限。` |
| `plugins.permission.origin_note` | `Data is sent to these addresses only when you run an action that needs them.` | `仅当你运行需要这些地址的操作时，数据才会发送。` |
| `plugins.permission.upgrade` | `This replaces version %{version}. The new package must be approved again.` | `这将替换版本 %{version}。需要重新批准新的安装包。` |
| `plugins.permission.digest_changed` | `The package differs from the installed version %{version}. Review every permission again.` | `安装包与已安装版本 %{version} 不同。请重新检查所有权限。` |
| `plugins.permission.confirm` | `Install` | `安装` |
| `plugins.permission.network` | `Connect to %{origin}` | `连接 %{origin}` |
| `plugins.permission.node_read` | `Read the prompt and references of the node you act on` | `读取所操作节点的提示词和引用` |
| `plugins.permission.node_status` | `Show action progress on canvas nodes` | `在画布节点上显示操作进度` |
| `plugins.permission.node_output` | `Write action results into the current project` | `将操作结果写入当前项目` |
| `plugins.permission.browser_control` | `Control browser tabs on %{origin}` | `控制 %{origin} 上的浏览器标签页` |
| `plugins.permission.browser_external` | `Open pages from %{origin}` | `打开来自 %{origin} 的页面` |
| `plugins.permission.browser_signin` | `Use your signed-in session on %{origin}` | `在 %{origin} 上使用你的登录会话` |
| `plugins.permission.browser_attach` | `Attach project files to %{origin}` | `向 %{origin} 附加项目文件` |
| `plugins.permission.browser_capture` | `Capture downloads from %{origin}` | `从 %{origin} 捕获下载内容` |
| `plugins.uninstall.title` | `Uninstall %{name}?` | `卸载 %{name}？` |
| `plugins.uninstall.body` | `The plugin stops running and its permissions are revoked. Configuration, credentials and project content are kept.` | `插件将停止运行并撤销权限。配置、凭据和项目内容会保留。` |
| `plugins.uninstall.confirm` | `Uninstall` | `卸载` |
| `plugins.uninstall.delete_data` | `Delete local data…` | `删除本地数据…` |
| `plugins.delete_data.title` | `Delete local data for %{name}?` | `删除 %{name} 的本地数据？` |
| `plugins.delete_data.body` | `This removes the installed package copy, configuration and credentials. Project content and published media are kept. This cannot be undone.` | `这将删除已安装的安装包副本、配置和凭据。项目内容和已发布的媒体会保留。此操作无法撤销。` |
| `plugins.delete_data.confirm` | `Delete data` | `删除数据` |
| `plugins.action.title` | `Run %{action}?` | `运行 %{action}？` |
| `plugins.action.body` | `%{plugin} will read this node and send its content to these addresses:` | `%{plugin} 将读取此节点并将内容发送至以下地址：` |
| `plugins.action.node` | `Node` | `节点` |
| `plugins.action.confirm` | `Run action` | `运行操作` |
| `plugins.ui.disabled` | `This control is unavailable in the current state.` | `此控件在当前状态下不可用。` |

Two existing strings are reworded, because the build now supports plugins and only the environment can be unavailable:

- `plugins.unavailable`: en `Plugin support is unavailable in this environment. Use Connectors to connect external services.`, zh-CN `当前环境不支持插件。你可以在连接器中接入外部服务。`
- `settings.plugins.unavailable`: en `Plugin settings are unavailable in this environment.`, zh-CN `当前环境无法使用插件设置。`

### `crates/ui/locales/settings_general.yml` (add next to the existing `settings.plugins.*`)

| Key | en | zh-CN |
| --- | --- | --- |
| `settings.plugins.installed` | `Installed plugins` | `已安装插件` |
| `settings.plugins.media_tools` | `Media tools` | `媒体工具` |
| `settings.plugins.empty` | `No plugins are installed. Open the plugins page to install one.` | `尚未安装插件。打开插件页进行安装。` |
| `settings.plugins.no_page` | `This plugin has no settings page.` | `此插件没有设置页。` |
| `settings.plugins.loading` | `Loading plugin settings…` | `正在加载插件设置…` |
| `settings.plugins.invalid` | `This plugin’s settings couldn’t be displayed.` | `无法显示此插件的设置。` |
| `settings.plugins.pending` | `Applying…` | `正在应用…` |
| `settings.plugins.all` | `All plugins` | `全部插件` |
| `settings.plugins.ffmpeg.title` | `FFmpeg` | `FFmpeg` |
| `settings.plugins.ffmpeg.description` | `Video and audio processing tools used by media generations.` | `媒体生成使用的视频与音频处理工具。` |
| `settings.plugins.local_models.title` | `Local models` | `本地模型` |
| `settings.plugins.local_models.description` | `Speech recognition and other on-device models.` | `语音识别及其他本地模型。` |
| `settings.plugins.not_available` | `Not available yet` | `暂不可用` |

`settings.plugins.open` already exists and is used for “Open plugins page”. `settings.plugins.retry` is not added; Retry reuses `shell.action.retry`.

### `crates/ui/locales/canvas.yml` (add next to the existing node menu keys)

| Key | en | zh-CN |
| --- | --- | --- |
| `canvas.semantic.plugin_actions` | `Plugin actions` | `插件操作` |
| `canvas.semantic.plugin_actions.overflow` | `%{count} more actions are hidden` | `还有 %{count} 个操作未显示` |
| `canvas.semantic.plugin_status.by` | `%{plugin}: %{label}` | `%{plugin}：%{label}` |
| `canvas.semantic.plugin_status.cancel` | `Cancel plugin action` | `取消插件操作` |
| `canvas.semantic.plugin_status.cancelling` | `Cancelling…` | `正在取消…` |

### `crates/ui/locales/errors.yml`

| Key | en | zh-CN |
| --- | --- | --- |
| `error.plugins.invalid_package` | `The package is not a valid .ofplugin file.` | `安装包不是有效的 .ofplugin 文件。` |
| `error.plugins.incompatible_version` | `This plugin requires a different version of Openflow.` | `此插件需要其他版本的 Openflow。` |
| `error.plugins.not_newer` | `The selected package is not newer than the installed version.` | `所选安装包不比已安装版本更新。` |
| `error.plugins.permission_denied` | `The plugin tried to use a permission it was not granted.` | `插件尝试使用未获授权的权限。` |
| `error.plugins.capability_unavailable` | `This plugin needs a capability that is not available here.` | `此插件需要当前环境不可用的能力。` |
| `error.plugins.resource_limit` | `The plugin exceeded its resource limit and stopped.` | `插件超出资源限制并已停止。` |
| `error.plugins.trap` | `The plugin stopped unexpectedly.` | `插件意外停止。` |
| `error.plugins.timeout` | `The plugin did not finish in time.` | `插件未在规定时间内完成。` |
| `error.plugins.cancelled` | `The plugin operation was cancelled.` | `插件操作已取消。` |
| `error.plugins.legacy_unsupported` | `Legacy JavaScript plugins cannot run in this version.` | `旧版 JavaScript 插件无法在此版本中运行。` |
| `error.plugins.invalid_ui` | `The plugin sent a settings page that could not be displayed.` | `插件发送了无法显示的设置页。` |
| `error.plugins.stale_handle` | `The plugin operation refers to an expired item.` | `插件操作引用了已过期的项目。` |
| `error.plugins.config_conflict` | `The plugin settings changed elsewhere. Reload before saving.` | `插件设置已在别处更改。请重新加载后再保存。` |

## 7. Owned files (ui only)

- `crates/ui/src/plugin_ui.rs` — replace the JSON stub with validation, rendering, dialog helpers, permission rows, status badge/row and node-action menu builder.
- `crates/ui/src/home/plugins.rs` — rewrite `PluginsView`: list, install picker, dialogs, enable, menus, legacy group, `OpenPluginSettings`; keep `Navigate` and `skip_reveal`.
- `crates/ui/src/settings/plugins.rs` — new `PluginsSettingsPage` entity (list + detail, inputs, events, focus).
- `crates/ui/src/settings.rs` — add `pub mod plugins;`.
- `crates/ui/src/settings/shell_and_general.rs` — instantiate the page, dynamic title/back, `open_plugin_settings`, `snapshot_open_plugin_settings`, `render_plugins`.
- `crates/ui/src/shell/root.rs` — construct `PluginsView` with `AppState`, `pending_plugin_settings`, `OpenPluginSettings` subscription, snapshot overlay dispatch, plugin settings snapshot hook, new AppStateEvent arms.
- `crates/ui/src/canvas/nodes/semantic.rs` — plugin status cache/refresh/row, media-type filter, node menu submenu, action confirmation/invocation, cancel, focus restore.
- `crates/ui/src/state/app_state.rs` — plugin cache, availability, new events, refresh/label/status methods.
- `crates/ui/src/snapshot.rs` — five new overlay variants and their slugs/routes (`SnapshotOverlay::ALL` grows from 25 to 30).
- `crates/ui/examples/ui_snapshot.rs` — plugin route fixtures, `PLUGIN_ROUTE_SPECS`, overlay gestures/hooks, semantic fixture preparation, plugin settings wait loop.
- `crates/ui/src/design/icon_button.rs` — add `IconButton::track_focus(&FocusHandle)` pass-through so menu triggers can restore focus.
- `crates/ui/locales/plugins.yml`, `settings_general.yml`, `canvas.yml`, `errors.yml`.
- `crates/ui/tests/plugin_ui.rs` (new), `crates/ui/tests/plugin_screens.rs` (new), `crates/ui/tests/semantic_canvas.rs`.
- `crates/ui/README.md` — new overlay rows and the plugin route slugs.

No `Cargo.toml` change and no `plugins` dependency. Outside the crate, the implementing change also updates `docs/design/COMPONENTS.md` (the `IconButton` API line), `docs/design/SCREENS.md` (new overlay rows), and the bilingual `docs/user-guide/` pages for plugin management, as required by the root AGENTS.md; those are not A4 code ownership.

## 8. Tests

### `crates/ui/tests/plugin_ui.rs`

- `tree_stops_at_512_nodes_before_render`
- `tree_stops_at_16_levels`
- `labels_and_input_values_are_capped_at_4_kib`
- `interactive_nodes_require_a_label_and_accessible_name`
- `duplicate_component_ids_are_rejected`
- `a_second_primary_button_is_rejected`
- `non_finite_or_out_of_range_progress_is_rejected`
- `element_ids_are_named_children_of_plugin_and_node_not_list_indices`
- `every_component_kind_renders_one_element`
- `button_click_emits_click_with_null`
- `switch_change_emits_commit_with_boolean`
- `text_input_commits_on_enter_and_blur_only_when_changed`
- `a_second_event_is_ignored_while_one_is_in_flight`
- `stale_revision_is_ignored_and_a_newer_generation_resets_inputs`
- `snapshot_with_the_same_node_ids_keeps_focus`
- `focus_falls_back_to_the_page_when_the_focused_node_disappears`
- `tab_order_follows_depth_first_tree_order`
- `invalid_tree_keeps_the_last_valid_tree_and_shows_an_error`
- `permission_rows_keep_the_canonical_order_and_origins`
- `plugin_action_menu_caps_at_eleven_plus_one_overflow`
- `equal_action_labels_are_disambiguated_by_plugin_name`

### `crates/ui/tests/plugin_screens.rs`

- `install_flow_shows_digest_id_version_and_every_permission`
- `cancelling_the_permission_dialog_installs_nothing_and_restores_focus`
- `upgrade_with_changed_digest_warns_before_install`
- `uninstall_confirmation_names_the_plugin_and_cancel_keeps_it`
- `cancelling_uninstall_does_not_call_the_host`
- `deleting_local_data_requires_the_second_confirmation`
- `cancelling_the_delete_data_dialog_keeps_the_local_data`
- `plugin_card_configure_opens_the_plugin_settings_page`
- `settings_row_configure_opens_the_plugin_detail_and_back_restores_focus`
- `settings_plugins_open_page_button_navigates_to_the_home_plugins_route`
- `faulted_plugin_can_be_disabled_and_enabled_again`
- `legacy_entry_is_read_only_and_explains_the_incompatibility`
- `settings_plugins_shows_ffmpeg_and_local_models_as_not_available`
- `plugins_changed_event_refreshes_the_cached_list`
- `locale_change_reloads_resolved_plugin_labels`

### `crates/ui/tests/semantic_canvas.rs` (additions)

- `node_menu_lists_plugin_actions_only_for_the_active_single_node_type`
- `node_menu_omits_plugin_actions_for_multi_selection`
- `plugin_action_with_destinations_asks_before_invoking`
- `plugin_action_without_destinations_invokes_directly`
- `plugin_action_cancel_does_not_invoke`
- `plugin_node_status_renders_as_a_read_only_row`
- `plugin_node_status_cancel_shows_cancelling_and_calls_the_host`
- `plugin_node_status_clears_when_the_node_leaves_the_projection`
- `node_menu_dismiss_restores_focus_to_the_canvas`

The existing `plugins_unavailable_action_opens_connectors` test stays, updated for the new `PluginsView::new(app_state, window, cx)` signature and a capability-unavailable fixture; it still asserts the Connectors action emits `Navigate(Settings(Connectors))`.

## 9. Verification commands and snapshots

Targeted tests:

```sh
cargo test -p ui --test style_hygiene --test i18n --test semantic_canvas --test plugin_ui --test plugin_screens
```

The new code must produce zero `style_hygiene` violations without extending the baseline, and `i18n` must see matching `en`/`zh-CN` counts for every added key.

Add snapshot routes and overlays:

- routes: `plugins-installed` (home list with fixture plugins), `settings-plugins-installed` (settings list), `settings-plugin-example` (the `example.preferences` settings tree open);
- overlays: `plugin-permission`, `plugin-uninstall`, `plugin-delete-data`, `plugin-action-permission`, `canvas-plugin-node-menu`.

`settings-plugin-example` uses `FixtureState::PluginsInstalled` and a bounded wait loop (300 × 10 ms plus frame pumps, like `quick-open`) until `PluginsSettingsPage` has a ready snapshot. `canvas-plugin-node-menu` is a right-click on a node followed by `Keystroke` `down` × 3 and `right` through `Window::dispatch_keystroke`, so the plugin submenu is open in the capture. `plugin-action-permission` opens the Workspace canvas and calls `SemanticCanvasPanel::snapshot_open_plugin_action`.

Exact invocations (run from the repository root on the Linux server):

```sh
cargo run -p ui --example ui_snapshot -- \
  --routes plugins-installed,settings-plugins-installed,settings-plugin-example \
  --overlays plugin-permission,plugin-uninstall,plugin-delete-data,plugin-action-permission,canvas-plugin-node-menu,canvas-node-context-menu \
  --modes light,dark --locale en --size 1280x800 \
  --out /tmp/openflow-snapshots/1280x800-en

cargo run -p ui --example ui_snapshot -- \
  --routes plugins-installed,settings-plugins-installed,settings-plugin-example \
  --overlays plugin-permission,plugin-uninstall,plugin-delete-data,plugin-action-permission,canvas-plugin-node-menu,canvas-node-context-menu \
  --modes light,dark --locale en --size 960x700 \
  --out /tmp/openflow-snapshots/960x700-en

cargo run -p ui --example ui_snapshot -- \
  --routes plugins-installed,settings-plugins-installed,settings-plugin-example \
  --overlays plugin-permission,plugin-uninstall,plugin-delete-data,plugin-action-permission,canvas-plugin-node-menu,canvas-node-context-menu \
  --modes light,dark --locale zh-CN --size 1280x800 \
  --out /tmp/openflow-snapshots/1280x800-zh-CN

cargo run -p ui --example ui_snapshot -- \
  --routes plugins-installed,settings-plugins-installed,settings-plugin-example \
  --overlays plugin-permission,plugin-uninstall,plugin-delete-data,plugin-action-permission,canvas-plugin-node-menu,canvas-node-context-menu \
  --modes light,dark --locale zh-CN --size 960x700 \
  --out /tmp/openflow-snapshots/960x700-zh-CN
```

Expected new files include `<out>/<locale>/<mode>/plugins-installed.png`, `settings-plugins-installed.png`, `settings-plugin-example.png`, `overlay-plugin-permission.png`, `overlay-plugin-uninstall.png`, `overlay-plugin-delete-data.png`, `overlay-plugin-action-permission.png`, `overlay-canvas-plugin-node-menu.png` and the existing `overlay-canvas-node-context-menu.png`.

Headless on Linux: `ui_snapshot` uses `HeadlessAppContext` and needs no `DISPLAY` or window manager. Install Mesa's lavapipe software Vulkan driver (`mesa-vulkan-drivers`, `libvulkan1` on Debian/Ubuntu) and `fonts-noto-cjk`; otherwise `zh-CN` captures show missing glyphs. Capture each size into its own `--out` directory because the size is not part of the output path. Focus and cancellation are asserted by `plugin_ui`/`plugin_screens`/`semantic_canvas` tests, not inferred from PNGs.

## 10. Current code versus the proposal, and resolutions

| # | Current code | Proposal / design | Resolution |
| --- | --- | --- | --- |
| 1 | `crates/ui/src/plugin_ui.rs:13-27` validates generic JSON depth/object counts and returns `div()`. | Render a validated, strongly typed tree re-exported by `app`. | Replace the file as in sections 3 and 5; delete the JSON walkers and `InvalidComponent`. |
| 2 | The stub counts every JSON object (including field objects) and every array level, so limits do not correspond to component nodes. | 512 nodes, depth 16. | Count `UiNode`s and container levels only; validate before render. |
| 3 | Nothing enforces duplicate ids, missing labels/a11y, 4 KiB strings, progress range or one primary action. | Stable unique ids, required labels on interactive nodes, bounded strings. | Add the checks in section 3.1. |
| 4 | `Render` would have to create anything dynamic if the stub were completed naively. | Pure render, entities created outside render. | All `InputState`s are created in `sync_inputs` on snapshot acceptance; render only reads the map. |
| 5 | `home/plugins.rs:11-63` always shows “This build doesn’t support plugin management” and has no app data. | Host the plugin list and install management. | Rewrite `PluginsView` with `Entity<AppState>`, grid, install, enable, menus, legacy group and dialogs. |
| 6 | `PluginsView::new(_window, cx)` ignores the window and takes no state. | Needs the app snapshot. | `new(app_state, window, cx)`; update `shell/root.rs:1191` and the existing test. |
| 7 | `settings/shell_and_general.rs:2106-2114` renders one static unavailable card. | `settings.plugin_page` inside the settings scroll container, with plugin entries. | Add `PluginsSettingsPage`, dynamic title/back, list + detail; keep the existing skeleton. |
| 8 | `SettingsSection::Plugins` is a no-op in `load_section` (`:865-872`). | Load plugin settings when the section opens. | The page entity subscribes to `AppState` and starts its own load; `load_section` remains a no-op for Plugins because loading is entity-owned. |
| 9 | `plugins.unavailable` and `settings.plugins.unavailable` say “this build” although A4 makes the build support plugins. | Unavailable means the runtime environment lacks the capability. | Reword both strings; show the localized `error.plugins.capability_unavailable` as the detail. |
| 10 | `settings.plugins.open` exists but is unused. | Button copy states the action; no link when the page is unavailable. | Use it as the settings card's secondary action; hide it when capability is unavailable. |
| 11 | `crates/ui/src/canvas/nodes/node_card.rs` and a `NodeCardAction` enum do not exist in this checkout; node menus are built by `node_menu` at `semantic.rs:4088`. | A4 names that file. | Do not create the file or a parallel enum; extend `node_menu` and `semantic_card_element`. The `node_card.rs` references in design docs are migration-plan text, not current code. |
| 12 | `node_menu` has no plugin slot and takes only panel/address/multi. | Append permitted plugin actions to the semantic node menu. | Add a `plugin_actions` parameter and a “Plugin actions” submenu; filter by media type and single selection in `open_node_menu`. |
| 13 | `AppMenu` allows at most 12 commands and one submenu level (`design/menu.rs:11,230-244`); the manifest has no action cap. | Show every permitted action. | Cap at 11 visible plus one disabled overflow row; state the host-level cap and revisit with a full action picker if needed. |
| 14 | `ContextMenu` with `GraphTarget::Node` (`semantic.rs:3085-3092`) cannot know permissions. | Only permitted actions for the active node type and grants. | App returns only granted actions; UI filters media type; multi-selection omits them. |
| 15 | `semantic_card_element` (`:3858-4020`) has only generation status. | Read-only transient plugin status independent of task state. | Add a separate status row fed by `AppState` plugin statuses; never reuse `SemanticCardStatus`, `RunBarPhase`, `TaskState` or `SemanticTaskState`. |
| 16 | The node renderer (`:3305-3330`) has no status projection. | Clear on node removal, project close, generation replacement. | Add panel cache + refresh on `PluginsChanged`/`PluginNodeStatusChanged`; filter by current projection; app clears on project/generation changes. |
| 17 | `AppStateEvent` has no plugin variants and `root.rs`/`semantic.rs` matches are exhaustive. | AppEvent desynchronization triggers refresh. | Add `PluginsChanged`, `PluginUiChanged`, `PluginNodeStatusChanged`; update both exhaustive matches. |
| 18 | `AppEvent` has no plugin events; `AppState::apply_event` has a wildcard that would silently drop them. | Scoped notifications by generation and project. | D3 adds the three events; `apply_event` handles them explicitly. |
| 19 | `AppHandle` has no plugin queries/commands; `crates/ui/Cargo.toml` has no `plugins` dependency. | UI calls app; leaf binary rule. | Use the assumed methods from section 2.3 through `app`; no dependency change. |
| 20 | `Route`/`Navigate` cannot carry a plugin id. | Configuration opens from plugin entries. | Add `OpenPluginSettings` event + `AppShell::pending_plugin_settings`; the settings page selection is page state, not a route. |
| 21 | `SettingsSection::ALL` is fixed and has no per-plugin variant. | A plugin settings page per plugin. | Keep the ten sections; a selected plugin is `PluginsSettingsPage` state and the title/back change in place. |
| 22 | `crates/ui/src/settings/media_and_local_models.rs` contains empty `FfmpegSettingsTab`/`LocalModelsSettingsTab`. | Preserve the FFmpeg and local-model settings entries. | Render two disabled `SettingRow`s with “Not available yet” and keep their pages owned by their modules; do not delete the stubs. |
| 23 | `IconButton` cannot take a caller focus handle, so menu-trigger focus restoration is impossible. | Escape returns focus to the trigger. | Add `IconButton::track_focus(&FocusHandle)`; update the COMPONENTS.md API line. No visual variant is added, so the gallery story set is unchanged. |
| 24 | `snapshot.rs` has 25 overlays and `ui_snapshot` has no plugin fixtures. | Capture plugin settings, permission dialogs and node menus in Light/Dark, en/zh-CN, 1280 and 960×700. | Add five overlays, three plugin routes, `FixtureState::PluginsInstalled`, fixture installation and the post-gesture key sequence. |
| 25 | `crates/ui/README.md` overlay table has no plugin rows. | Acceptance re-screenshots by slug. | Add the five overlay rows and plugin route slugs. |
| 26 | `tests/semantic_canvas.rs` has no node-menu/status tests. | A4 acceptance includes node menus. | Add the nine tests in section 8. |
| 27 | Existing `plugins_unavailable_action_opens_connectors` assumes the old constructor and always-unavailable page. | Unavailable only when the capability is missing. | Update it for `PluginsView::new(app_state, ..)` and a capability-unavailable fixture; assert the same Connectors navigation. |
| 28 | `docs/design/SCREENS.md` says the 402-high empty box must be removed; the current page already has no such box but also no list. | Standard header, regular grid, no feature row. | The current alert-only page already satisfies “no box”; A4 adds the grid and keeps the page deliberately plain (E1). |
| 29 | `docs/design/SCREENS.md` overlay table has no plugin dialogs. | Native dialogs are part of A4. | Add rows for the five new overlays. |
| 30 | `AppSnapshot` has no plugin fields. | AppEvent desync must refresh. | Keep plugin state in `AppState` and refresh on `ResyncRequired`/`SnapshotReplaced`; no `AppSnapshot` change is required. |
| 31 | `plugin_ui.rs` is declared in `ui.rs:16` but has no call sites. | It is the A4 renderer. | The new settings page calls it; no other module names it. |
| 32 | UI has no permission rendering for the manifest’s nine permission categories. | Explicit canonical permission list with destinations. | Add `permission_rows` and the nine label templates; show origins verbatim. |
| 33 | UI has no install/uninstall flow. | Single-use digest-bound install ticket; separate uninstall and delete confirmations. | `PendingPluginInstall` dialog, then uninstall dialog with a leading second delete confirmation. |
| 34 | `PluginHost::list()` in the module doc returns `PluginSummary` with `PluginKind`; Sprint A manifests use `world` and contributions. | UI must not branch on the legacy kind. | UI uses `PluginOrigin`, `PluginRuntimeState` and `settings_page`; it never matches `PluginKind`. |

## 11. Dependencies on the sibling designs

- D1: owns `plugins::{UiTree, UiNode, UiComponent, ComponentId, UiEvent, UiEventKind, UiEventValue}` and the 256 KiB/4 KiB/unknown-key validation. UI assumes resolved `label`/`a11y` strings and a single root `UiNode`. D1 must keep component ids stable and unique and expose a monotonic `revision` (`u64`) so stale detection is possible.
- D2: owns the wasm fixtures. A4 tests/snapshots need at least `example.preferences` (a settings tree using every component kind) and `example.captions` (an image node action with a network destination and a cancellable status).
- D3: owns `AppHandle` methods, `AppEvent` variants, `PluginSummary`/`PendingPluginInstall`/`PluginPermission`/`PluginNodeAction`/`PluginNodeStatus`/`PluginSettingsSnapshot`, `TestAppHarness::install_plugin_fixture`, and a way to start the harness with the plugin capability unavailable. `PluginSettingsSnapshot.locale` and the `locale` parameters are required so UI can reload resolved plugin copy when the user changes language.
- Coordinator: if D3 names any item differently, reconcile the import lines and the call sites in `state/app_state.rs`, `plugin_ui.rs`, `home/plugins.rs`, `settings/plugins.rs`, `semantic.rs` and `shell/root.rs`. Nothing in the screen layout or copy depends on those names.

## 12. Risks and open edges

- The node menu cannot show more than 11 plugin actions; the disabled overflow row is a deliberate, testable cap. A full action picker would be a follow-up, not an A4 blocker.
- The plugin tree cannot express cards, icons, links or rich text by design; plugin authors must use headings, callouts and spacing. A5 documents this.
- `plugins.permission.digest_changed` and `plugins.permission.upgrade` may both appear on the same replacement; the implementation shows one `InlineAlert` whose text includes both sentences when applicable.
- Node status screenshots are not part of the required capture set; behaviour is covered by `semantic_canvas` tests. If visual review needs a status capture, seed a status in the `workspace` fixture and add a `workspace-plugin-status` route without changing the design.
- The plugin settings page keeps the last valid tree while a refresh is rejected, so a plugin cannot blank the page with an invalid update; the error alert is the only visible change until a valid snapshot arrives.