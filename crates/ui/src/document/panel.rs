use std::ops::Range;
use std::path::{Component, Path};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::text::TextViewState;
use gpui_kit::base::{ElementExt as _, h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Editor, EditorState, GutterStyle, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{Icon, Selectable as _, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rich_text::{
    CaretSource, EditError, EditorCommand, EditorEvent, ReferenceBounds, RichTextEditor,
    RichTextSession,
};
use rust_i18n::t;
use theme::{SharedAppTheme, StyleTokens, TypographyRole};

use crate::design::controls::{FieldFrameState, field_frame};
use crate::design::dialog::AppDialogWindowExt;
use crate::design::icon_button::markdown_with_code_copy;
use crate::design::icons::{Concept, concept};
use crate::design::reference_details::AttachedOverlay;
use crate::design::{
    AppDialog, DialogActions, DialogSize, DialogVariant, EmptyState, EmptyStateVariant, IconButton,
    InlineAlert, InputField, MentionAcceptance, MentionCandidate, MentionPicker, MentionState,
    ReferenceAnchor, ReferenceDetails, ReferenceDetailsEvent, Row, SegmentedControl,
    SegmentedItem, SelectTrigger, SelectTriggerVariant, StatusTone, action_button,
    apply_reference_edit, check_menu_item, completion_with_recency_in_scope, insert_reference,
    mention_page_size, mention_refinement_marker, recent_mentions, record_recent_mention,
    reference_addresses,
    reference_catalog_in_scope, reopen_closed_chip_for_refinement_in_scope, typography,
    with_description_only,
};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};
use crate::workspace::semantic_library::SemanticLibraryDrag;

fn toolbar_height(style: &StyleTokens) -> Pixels {
    style.space.control_height + style.font.size_lg
}

fn document_horizontal_padding(width: Option<Pixels>, style: &StyleTokens) -> Pixels {
    match width {
        Some(width)
            if width
                < style.layout.reading_width + style.layout.page_padding_x_compact * 2. =>
        {
            style.space.panel_padding
        }
        _ => style.layout.page_padding_x_compact,
    }
}

fn reading_column_left(
    width: Option<Pixels>,
    padding: Pixels,
    reading_width: Pixels,
) -> Pixels {
    let Some(width) = width else {
        return padding;
    };
    let inner = (width - padding * 2.).max(Pixels::ZERO);
    padding + (inner - reading_width).max(Pixels::ZERO) / 2.
}

fn compact_modes_width(style: &StyleTokens) -> Pixels {
    style.layout.reading_width * 0.25
}

const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(400);
const LARGE_DOCUMENT_RICH_TEXT_LIMIT_BYTES: usize = 512 * 1024;

fn is_large_document_bytes(byte_len: usize) -> bool {
    byte_len > LARGE_DOCUMENT_RICH_TEXT_LIMIT_BYTES
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentViewMode {
    RichText,
    Source,
    Preview,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocumentDirtyChanged;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentReferenceJump {
    source: String,
}

impl DocumentReferenceJump {
    pub fn source(&self) -> &str {
        &self.source
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DocumentToolbarGroup {
    Modes,
    InsertAsset,
    Actions,
}

fn toolbar_overflow(
    available: Option<Pixels>,
    inline_left: Option<Pixels>,
    insert_asset: Option<Pixels>,
    actions: Option<Pixels>,
    menu: Pixels,
    compact_modes: Pixels,
    gap: Pixels,
) -> Vec<DocumentToolbarGroup> {
    let (Some(available), Some(inline_left), Some(insert_asset), Some(actions)) =
        (available, inline_left, insert_asset, actions)
    else {
        return Vec::new();
    };
    if inline_left + insert_asset + actions + gap * 2. <= available {
        return Vec::new();
    }
    if inline_left + menu + actions + gap * 2. <= available {
        return vec![DocumentToolbarGroup::InsertAsset];
    }
    if compact_modes + menu + actions + gap * 2. <= available {
        return vec![
            DocumentToolbarGroup::InsertAsset,
            DocumentToolbarGroup::Modes,
        ];
    }
    vec![
        DocumentToolbarGroup::InsertAsset,
        DocumentToolbarGroup::Modes,
        DocumentToolbarGroup::Actions,
    ]
}

fn save_visible(dirty: bool, loaded: bool, conflict: bool) -> bool {
    dirty && loaded && !conflict
}

fn media_reference(path: &app::AssetPath) -> String {
    project_model::Target::media(path.as_str()).as_braced()
}

async fn list_project_media_assets(
    handle: &app::AppHandle,
) -> Result<Vec<app::AssetEntry>, app::AppError> {
    const MAX_ASSET_DIRECTORIES: usize = 128;
    let mut assets = Vec::new();
    let mut pending = vec![app::AssetPath::root()];
    let mut visited = 0usize;
    while let Some(directory) = pending.pop() {
        if visited >= MAX_ASSET_DIRECTORIES {
            break;
        }
        visited += 1;
        let page = handle
            .list_assets(&directory, app::AssetQuery::default())
            .await?;
        for entry in page.entries() {
            match entry.asset_type() {
                app::AssetType::Directory => pending.push(entry.path().clone()),
                app::AssetType::Image | app::AssetType::Video | app::AssetType::Audio => {
                    assets.push(entry.clone());
                }
                _ => {}
            }
        }
    }
    assets.sort_by(|left, right| {
        left.name()
            .to_lowercase()
            .cmp(&right.name().to_lowercase())
            .then_with(|| left.path().as_str().cmp(right.path().as_str()))
    });
    Ok(assets)
}

struct AssetPickerDialog {
    handle: app::AppHandle,
    search: Entity<InputState>,
    entries: Vec<app::AssetEntry>,
    loading: bool,
    error: Option<app::AppError>,
    selected: Option<app::AssetPath>,
    validation_error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl AssetPickerDialog {
    fn new(handle: app::AppHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("doc.asset_picker.search_placeholder").into_owned())
        });
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &search,
            window,
            |picker, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    picker.validation_error = None;
                    cx.notify();
                }
            },
        ));
        Self {
            handle,
            search,
            entries: Vec::new(),
            loading: true,
            error: None,
            selected: None,
            validation_error: None,
            _subscriptions: subscriptions,
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        self.validation_error = None;
        cx.notify();
        let handle = self.handle.clone();
        cx.spawn(async move |this, cx| {
            let result = list_project_media_assets(&handle).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |picker, cx| {
                    picker.loading = false;
                    match result {
                        Ok(entries) => {
                            picker.entries = entries;
                            picker.error = None;
                        }
                        Err(error) => picker.error = Some(error),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

impl Render for AssetPickerDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = SharedAppTheme::get(cx);
        let size = theme.style.default_size;
        let query = self.search.read(cx).value().to_lowercase();
        let matching = self
            .entries
            .iter()
            .filter(|entry| {
                query.is_empty()
                    || entry.name().to_lowercase().contains(&query)
                    || entry.path().as_str().to_lowercase().contains(&query)
            })
            .collect::<Vec<_>>();
        let total = matching.len();
        let shown = matching.into_iter().take(200).collect::<Vec<_>>();
        let has_rows = !shown.is_empty();
        let empty_text = if query.trim().is_empty() {
            t!("doc.asset_picker.empty").into_owned()
        } else {
            t!("doc.asset_picker.no_match").into_owned()
        };
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                InputField::new(&self.search)
                    .aria_label(t!("doc.asset_picker.search_placeholder").into_owned())
                    .w_full(),
            );
        if self.loading {
            body = body.child(
                typography(div(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(t!("doc.asset_picker.loading").into_owned()),
            );
        } else if let Some(error) = &self.error {
            let retry_picker = cx.entity();
            body = body.child(
                InlineAlert::new(
                    "doc-asset-picker-error",
                    crate::i18n::localize_error(error).message,
                )
                .tone(StatusTone::Danger)
                .action(
                    action_button("doc-asset-picker-retry", true, cx)
                        .label(t!("agent.retry.button"))
                        .on_click(move |_, _, cx| {
                            retry_picker.update(cx, |picker, cx| picker.load(cx));
                        }),
                ),
            );
        } else if shown.is_empty() {
            body = body.child(
                EmptyState::new(
                    "doc-asset-picker-empty",
                    Icon::new(concept(Concept::AssetLibrary)),
                    empty_text,
                )
                .variant(EmptyStateVariant::Inline),
            );
        } else {
            let dialog = cx.entity();
            let selected_row = self.selected.clone();
            let rows = shown
                .into_iter()
                .map(|entry| {
                    let path = entry.path().clone();
                    let row_path = path.clone();
                    let row_dialog = dialog.clone();
                    let row_id =
                        ElementId::Name(format!("doc-asset-picker-{}", path.as_str()).into());
                    Row::new(row_id)
                        .with_size(size)
                        .multiline()
                        .selected(selected_row.as_ref() == Some(&path))
                        .label(entry.name().to_owned())
                        .hide_label()
                        .leading(
                            Icon::new(concept(asset_concept(entry.asset_type())))
                                .with_size(size)
                                .text_color(theme.colors.text.muted),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(theme.style.space.field_detail_gap)
                                .child(
                                    typography(
                                        div().min_w_0().truncate(),
                                        TypographyRole::Control,
                                        size,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.primary)
                                    .child(SharedString::from(entry.name().to_owned())),
                                )
                                .child(
                                    typography(
                                        div().min_w_0().truncate(),
                                        TypographyRole::Caption,
                                        size,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.muted)
                                    .child(SharedString::from(path.as_str().to_owned())),
                                ),
                        )
                        .on_click(move |_, _, cx| {
                            row_dialog.update(cx, |picker, cx| {
                                picker.selected = Some(row_path.clone());
                                picker.validation_error = None;
                                cx.notify();
                            });
                        })
                        .into_any_element()
                })
                .collect::<Vec<_>>();
            body = body.child(v_flex().w_full().min_w_0().gap_1().children(rows));
            if total > 200 {
                body = body.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(
                            t!("doc.asset_picker.truncated", shown = 200, total = total)
                                .into_owned(),
                        ),
                );
            }
        }
        if !self.loading && self.error.is_none() {
            if let Some(error) = self.validation_error.as_ref() {
                body = body.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.status.danger)
                        .child(error.clone()),
                );
            } else if self.selected.is_none() && has_rows {
                body = body.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("doc.asset_picker.select_hint").into_owned()),
                );
            }
        }
        body
    }
}

fn picker_anchor(caret: Option<&ReferenceBounds>, fallback: Point<Pixels>) -> ReferenceAnchor {
    match caret.filter(|bounds| bounds.get().is_some()) {
        Some(bounds) => ReferenceAnchor::tracking(bounds.clone()),
        None => ReferenceAnchor::at(fallback),
    }
}

#[derive(Clone, Copy, Default)]
struct MeasuredToolbarWidths {
    available: Option<Pixels>,
    body: Option<Pixels>,
    inline_left: Option<Pixels>,
    insert_asset: Option<Pixels>,
    actions: Option<Pixels>,
}

#[derive(Clone, Copy)]
enum ToolbarWidth {
    Body,
    InlineLeft,
    InsertAsset,
    Actions,
}

impl MeasuredToolbarWidths {
    fn get(&self, slot: ToolbarWidth) -> Option<Pixels> {
        match slot {
            ToolbarWidth::Body => self.body,
            ToolbarWidth::InlineLeft => self.inline_left,
            ToolbarWidth::InsertAsset => self.insert_asset,
            ToolbarWidth::Actions => self.actions,
        }
    }

    fn set(&mut self, slot: ToolbarWidth, width: Pixels) {
        match slot {
            ToolbarWidth::Body => self.body = Some(width),
            ToolbarWidth::InlineLeft => self.inline_left = Some(width),
            ToolbarWidth::InsertAsset => self.insert_asset = Some(width),
            ToolbarWidth::Actions => self.actions = Some(width),
        }
    }
}

fn asset_concept(asset_type: app::AssetType) -> Concept {
    match asset_type {
        app::AssetType::Image => Concept::Image,
        app::AssetType::Video => Concept::Video,
        app::AssetType::Audio => Concept::Audio,
        _ => Concept::AssetLibrary,
    }
}

fn width_recorder(
    state: Entity<MeasuredToolbarWidths>,
    slot: ToolbarWidth,
) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) {
    move |bounds, window, cx| {
        let measured = bounds.size.width;
        if state.read(cx).get(slot) == Some(measured) {
            return;
        }
        let state = state.clone();
        window.defer(cx, move |_, cx| {
            state.update(cx, |state, cx| {
                if state.get(slot) != Some(measured) {
                    state.set(slot, measured);
                    cx.notify();
                }
            });
        });
    }
}

pub struct DocumentPanel {
    path: app::WorkspacePath,
    app_state: Entity<AppState>,
    prefs: Entity<UiPreferences>,
    editor: Option<Entity<RichTextEditor>>,
    source_editor: Entity<EditorState>,
    source_active: bool,
    source_highlighter_plain: bool,
    source_mention_range: Option<Range<usize>>,
    preview: Entity<TextViewState>,
    mention: MentionState,
    mention_target: Option<u64>,
    caret_bounds: Option<ReferenceBounds>,
    reference_details: Entity<ReferenceDetails>,
    document: Option<app::DocumentView>,
    mode: DocumentViewMode,
    error: Option<app::AppError>,
    saved_text: Arc<str>,
    saved_matches_initial: bool,
    saved_revision: Option<u64>,
    in_flight_saves: usize,
    dirty: bool,
    conflict: bool,
    pending_reveal: Option<Range<usize>>,
    autosave_task: Option<Task<()>>,
    editor_subscription: Option<Subscription>,
    load_generation: u64,
    preview_generation: u64,
    save_generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl DocumentPanel {
    pub fn open(
        path: app::WorkspacePath,
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let preview = cx.new(|cx| {
            TextViewState::markdown("", cx)
                .selectable(true)
                .scrollable(true)
        });
        let reference_details = cx.new(|cx| ReferenceDetails::new(app_state.clone(), cx));
        let source_editor = cx.new(|cx| EditorState::new(window, cx).language("markdown"));
        let handle = app_state.read(cx).handle().clone();
        let open_path = path.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.open_document(&open_path).await;
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |panel, window, cx| {
                    match result {
                        Ok(document) => panel.apply_loaded_document(document, window, cx),
                        Err(error) => panel.error = Some(error),
                    }
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "document panel closed before load completed");
            }
        })
        .detach();
        let mut panel = Self {
            path,
            app_state,
            prefs,
            editor: None,
            source_editor,
            source_active: false,
            source_highlighter_plain: false,
            source_mention_range: None,
            preview,
            mention: MentionState::default(),
            mention_target: None,
            caret_bounds: None,
            reference_details,
            document: None,
            mode: DocumentViewMode::RichText,
            error: None,
            saved_text: Arc::from(""),
            saved_matches_initial: true,
            saved_revision: None,
            in_flight_saves: 0,
            dirty: false,
            conflict: false,
            pending_reveal: None,
            autosave_task: None,
            editor_subscription: None,
            load_generation: 0,
            preview_generation: 0,
            save_generation: 0,
            _subscriptions: Vec::new(),
        };
        let state_subscription = cx.subscribe(
            &panel.app_state,
            |this, _, event: &AppStateEvent, cx| match event {
                AppStateEvent::ExternalChange { path, change } => {
                    this.on_external_change(path, change.as_ref(), cx);
                }
                AppStateEvent::SnapshotReplaced => {
                    if let Some(document_id) = this.document.as_ref().map(|document| *document.id())
                    {
                        if let Some(save_state) =
                            this.app_state.read(cx).document_save_state(&document_id)
                        {
                            this.conflict = save_state.external_change().is_some();
                            this.error = save_state.save_error().cloned();
                        } else {
                            this.conflict = false;
                            this.error = None;
                        }
                    }
                    this.refresh_references(cx);
                    this.sync_preview(cx);
                    cx.notify();
                }
                AppStateEvent::ProjectChanged
                | AppStateEvent::ProjectsListChanged
                | AppStateEvent::DocumentChanged
                | AppStateEvent::TasksUpdated
                | AppStateEvent::PendingInteractionsUpdated
                | AppStateEvent::CapabilitiesChanged
                | AppStateEvent::SettingsChanged
                | AppStateEvent::RepositoryChanged
                | AppStateEvent::TrashChanged
                | AppStateEvent::PluginsChanged
                | AppStateEvent::PluginSettingsChanged { .. }
                | AppStateEvent::PluginActivityChanged { .. }
                | AppStateEvent::PluginNodeStatusChanged { .. }
                | AppStateEvent::UpdateChanged
                | AppStateEvent::SessionOpenRequested
                | AppStateEvent::OpenGenerationNode => {}
            },
        );
        panel._subscriptions.push(state_subscription);
        let details_subscription = cx.subscribe_in(
            &panel.reference_details,
            window,
            |panel, _, event: &ReferenceDetailsEvent, window, cx| match event {
                ReferenceDetailsEvent::Jump { source } => {
                    panel.jump_from_details(source.clone(), window, cx);
                }
                ReferenceDetailsEvent::Edit {
                    source,
                    replacement,
                } => {
                    panel.edit_reference(source.clone(), replacement.clone(), window, cx);
                }
                ReferenceDetailsEvent::Dismissed {
                    source,
                    restore_focus: true,
                } => {
                    panel.restore_reference_focus(source.clone(), window, cx);
                    panel.clear_tracked_reference(cx);
                }
                ReferenceDetailsEvent::Dismissed {
                    restore_focus: false,
                    ..
                } => {
                    panel.clear_tracked_reference(cx);
                }
                ReferenceDetailsEvent::AnchorLost { source } => {
                    panel.restore_reference_focus_without_reveal(source.clone(), window, cx);
                    panel.clear_tracked_reference(cx);
                }
            },
        );
        panel._subscriptions.push(details_subscription);
        let source_subscription = cx.subscribe_in(
            &panel.source_editor,
            window,
            |panel, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => panel.on_source_changed(cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::PressEnter { .. } => {}
            },
        );
        panel._subscriptions.push(source_subscription);
        panel
    }

    fn sync_source_highlighter(&mut self, plain: bool, cx: &mut Context<Self>) {
        if self.source_highlighter_plain == plain {
            return;
        }
        self.source_editor.update(cx, |state, cx| {
            state.set_highlighter(if plain { "" } else { "markdown" }, cx);
        });
        self.source_highlighter_plain = plain;
    }

    fn start_rich_text_prepare(
        &mut self,
        text: impl AsRef<str> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_unsupported_error();
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        let matches_saved = text.as_ref() == &*self.saved_text;
        let (snapshot, snapshot_version, project_id) = {
            let app_state = self.app_state.read(cx);
            (
                app_state.semantic_snapshot().cloned(),
                app_state.semantic_snapshot_version(),
                app_state
                    .project()
                    .and_then(|project| project.project_id().map(str::to_owned)),
            )
        };
        let scope = project_model::classify_project_path(self.path.as_str()).0;
        cx.spawn_in(window, async move |this, cx| {
            let prepared = cx
                .background_spawn(async move {
                    let text = text.as_ref();
                    let references = snapshot
                        .as_ref()
                        .map(|snapshot| {
                            let sources = reference_addresses(text);
                            reference_catalog_in_scope(snapshot.core(), &scope, &sources, None)
                        })
                        .unwrap_or_default();
                    RichTextSession::prepare(text, references, project_id)
                })
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |panel, window, cx| {
                    if panel.load_generation == generation {
                        panel.install_prepared(prepared, matches_saved, window, cx);
                        if panel.app_state.read(cx).semantic_snapshot_version() != snapshot_version
                        {
                            panel.refresh_references(cx);
                        }
                        cx.notify();
                    }
                })
            {
                logging::warn!(reason = ?error, "document panel closed before open completed");
            }
        })
        .detach();
    }

    fn clear_unsupported_error(&mut self) {
        if self
            .error
            .as_ref()
            .is_some_and(|error| error.code().as_str() == "doc.unsupported")
        {
            self.error = None;
        }
    }

    fn apply_loaded_document(
        &mut self,
        document: app::DocumentView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = SharedString::from(document.text().clone());
        let large = is_large_document_bytes(text.len());
        self.saved_text = document.text().clone();
        self.saved_matches_initial = true;
        self.saved_revision = None;
        self.path = document.path().clone();
        self.document = Some(document);
        self.conflict = false;
        self.mention.clear();
        self.mention_target = None;
        self.source_mention_range = None;
        self.close_reference_details(cx);
        self.editor = None;
        self.editor_subscription = None;
        self.caret_bounds = None;
        self.error = None;
        self.save_generation = self.save_generation.wrapping_add(1);
        self.load_generation = self.load_generation.wrapping_add(1);
        if large {
            self.mode = DocumentViewMode::Source;
            self.source_active = true;
            self.sync_source_highlighter(true, cx);
            self.source_editor.update(cx, |state, cx| {
                state.set_value(text, window, cx);
            });
            self.refresh_dirty(cx);
            self.reveal_pending_in_source(window, cx);
            return;
        }
        self.sync_source_highlighter(false, cx);
        if self.mode == DocumentViewMode::Source {
            self.source_active = true;
            self.source_editor.update(cx, |state, cx| {
                state.set_value(text.clone(), window, cx);
            });
        } else {
            self.source_active = false;
        }
        self.refresh_dirty(cx);
        self.sync_preview(cx);
        self.start_rich_text_prepare(text, window, cx);
    }

    fn install_prepared(
        &mut self,
        prepared: Result<RichTextSession, EditError>,
        matches_saved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = match prepared {
            Ok(session) => session,
            Err(error) => {
                self.error = Some(app::AppError::new(app::ErrorCode::from_static(
                    "doc.unsupported",
                )));
                logging::warn!(reason = ?error, "rich text document open refused");
                if self.source_active && self.mode == DocumentViewMode::RichText {
                    self.mode = DocumentViewMode::Source;
                    self.reveal_pending_in_source(window, cx);
                }
                return;
            }
        };
        let editor = RichTextEditor::open_session(session, window, cx);
        let paragraph_gap =
            Rems::from_pixels(SharedAppTheme::get(cx).style.space.section_gap, window);
        editor.update(cx, |editor, cx| editor.set_paragraph_gap(paragraph_gap, cx));
        self.editor_subscription = Some(cx.subscribe_in(
            &editor,
            window,
            |panel, editor, event: &EditorEvent, window, cx| match event {
                EditorEvent::Changed => {
                    let panel = cx.weak_entity();
                    cx.defer(move |cx| {
                        if let Some(panel) = panel.upgrade() {
                            panel.update(cx, |panel, cx| panel.on_editor_changed(cx));
                        }
                    });
                }
                EditorEvent::ReferenceActivated(source) => {
                    panel.open_reference_details(editor, source.clone(), window, cx);
                }
                EditorEvent::ReferenceJumpRequested(source) => {
                    panel.jump_from_chip(editor, source.clone(), window, cx);
                }
                EditorEvent::PasteRequested { text, .. } => {
                    if let Some(text) = text.as_ref().filter(|text| !text.is_empty()) {
                        let editor = editor.clone();
                        let text = text.clone();
                        window.defer(cx, move |window, cx| {
                            if let Err(error) = editor.update(cx, |editor, cx| {
                                editor.insert_pasted_text(&text, window, cx)
                            }) {
                                logging::warn!(reason = ?error, "document paste refused");
                            }
                        });
                    }
                }
                EditorEvent::LinkActivated(_) | EditorEvent::ImageRequested(_) => {}
                _ => {}
            },
        ));
        let caret_bounds = editor.read(cx).tracked_caret_bounds();
        let panel = cx.weak_entity();
        caret_bounds.on_change(move |cx| {
            if let Some(panel) = panel.upgrade()
                && panel.read(cx).mention.is_active()
            {
                cx.notify(panel.entity_id());
            }
        });
        self.saved_revision = if self.source_active || !matches_saved {
            None
        } else {
            Some(editor.read(cx).revision())
        };
        if !matches_saved {
            self.saved_matches_initial = false;
        }
        self.caret_bounds = Some(caret_bounds);
        self.editor = Some(editor);
        if self.mode == DocumentViewMode::RichText {
            self.source_active = false;
            self.apply_mode(window, cx);
            self.refresh_dirty(cx);
            self.sync_preview(cx);
            if let Some(range) = self.pending_reveal.take()
                && let Some(editor) = self.editor.clone()
            {
                editor.update(cx, |editor, cx| {
                    editor.reveal_source_range(range, window, cx);
                });
            }
            return;
        }
        self.apply_mode(window, cx);
        self.refresh_dirty(cx);
        self.sync_preview(cx);
    }

    fn on_editor_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_dirty(cx);
        self.sync_preview(cx);
        self.refresh_mention(cx);
        if self.dirty {
            self.schedule_autosave(cx);
        }
    }

    fn on_source_changed(&mut self, cx: &mut Context<Self>) {
        self.source_active = true;
        self.source_mention_range = None;
        self.refresh_dirty(cx);
        self.sync_preview(cx);
        self.refresh_mention(cx);
        if self.dirty {
            self.schedule_autosave(cx);
        }
    }

    pub(crate) fn snapshot_open_reference_picker(
        &mut self,
        source: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        self.open_reference_details(&editor, source.to_owned(), window, cx);
    }

    pub fn snapshot_focus_reference_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mode != DocumentViewMode::RichText {
            return false;
        }
        let Some(editor) = self.editor.clone() else {
            return false;
        };
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        editor.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn snapshot_reference_completion(&self) -> Option<(usize, &MentionCandidate)> {
        if self.mode != DocumentViewMode::RichText || !self.mention.is_active() {
            return None;
        }
        let selected = self.mention.selected()?;
        Some((self.mention.candidates().len(), selected))
    }

    fn open_reference_details(
        &mut self,
        editor: &Entity<RichTextEditor>,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if editor.read(cx).is_composing() {
            return;
        }
        let Some(anchor) = editor.update(cx, |editor, cx| editor.track_reference(&source, cx))
        else {
            return;
        };
        self.reference_details.update(cx, |details, cx| {
            details.open(source, ReferenceAnchor::tracking(anchor), window, cx);
        });
    }

    fn jump_from_chip(
        &mut self,
        editor: &Entity<RichTextEditor>,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if editor.read(cx).is_composing() {
            return;
        }
        self.request_reference_jump(source, window, cx);
    }

    fn jump_from_details(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_tracked_reference(cx);
        self.restore_reference_focus(source.clone(), window, cx);
        self.request_reference_jump(source, window, cx);
    }

    fn request_reference_jump(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).is_composing())
        {
            return;
        }
        let resolution = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .map(|snapshot| snapshot.resolve_reference(&source));
        if resolution.as_ref().is_some_and(|result| result.is_ok()) {
            self.close_reference_details(cx);
            cx.emit(DocumentReferenceJump { source });
            return;
        }
        let Some(editor) = self.editor.clone() else {
            return;
        };
        self.open_reference_details(&editor, source, window, cx);
    }

    fn edit_reference(
        &mut self,
        source: String,
        replacement: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        match apply_reference_edit(&editor, &source, &replacement, window, cx) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                logging::warn!(reason = ?error, "document reference edit refused");
                return;
            }
        }
        self.refresh_references(cx);
        let anchor = editor.update(cx, |editor, cx| editor.track_reference(&replacement, cx));
        match anchor {
            Some(anchor) => self.reference_details.update(cx, |details, cx| {
                details.retarget(replacement, Some(ReferenceAnchor::tracking(anchor)), cx);
            }),
            None => {
                self.close_reference_details(cx);
                self.restore_reference_focus_without_reveal(replacement, window, cx);
            }
        }
    }

    fn restore_reference_focus(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            editor.focus_reference(&source, window, cx);
        });
    }

    fn restore_reference_focus_without_reveal(
        &mut self,
        source: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            if !editor.focus_reference_without_reveal(&source, window, cx) {
                editor.focus(window, cx);
            }
        });
    }

    fn clear_tracked_reference(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| editor.clear_tracked_reference(cx));
    }

    fn close_reference_details(&mut self, cx: &mut Context<Self>) {
        self.clear_tracked_reference(cx);
        self.reference_details
            .update(cx, |details, cx| details.close(cx));
    }

    fn reference_catalog(
        &self,
        source: &str,
        cx: &App,
    ) -> (rich_text::ReferenceCatalog, Option<String>) {
        let catalog = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .cloned()
            .map(|snapshot| {
                let sources = reference_addresses(source);
                let scope = project_model::classify_project_path(self.path.as_str()).0;
                reference_catalog_in_scope(snapshot.core(), &scope, &sources, None)
            })
            .unwrap_or_default();
        let project_id = self
            .app_state
            .read(cx)
            .project()
            .and_then(|project| project.project_id().map(str::to_owned));
        (catalog, project_id)
    }

    fn refresh_references(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let (catalog, project_id) = {
            let source = editor.read(cx);
            self.reference_catalog(source.source_text(), cx)
        };
        editor.update(cx, |editor, cx| {
            editor.set_reference_project(project_id);
            editor.set_references(catalog, cx);
        });
    }

    fn clear_mention(&mut self, cx: &mut Context<Self>) {
        let had_mention = self.mention.is_active()
            || self.mention_target.is_some()
            || self.source_mention_range.is_some();
        self.mention.clear();
        self.mention_target = None;
        self.source_mention_range = None;
        if had_mention {
            cx.notify();
        }
    }

    fn refresh_mention(&mut self, cx: &mut Context<Self>) {
        if self.mode == DocumentViewMode::Preview {
            self.clear_mention(cx);
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            self.clear_mention(cx);
            return;
        };
        let recency = recent_mentions(snapshot.project_id());
        let scope = project_model::classify_project_path(self.path.as_str()).0;
        if self.mode == DocumentViewMode::Source {
            let (composing, value, cursor) = {
                let state = self.source_editor.read(cx);
                (state.is_composing(), state.value(), state.cursor())
            };
            if composing {
                self.clear_mention(cx);
                return;
            }
            if is_large_document_bytes(value.len()) {
                self.clear_mention(cx);
                return;
            }
            let result = completion_with_recency_in_scope(
                snapshot.core(),
                &scope,
                value.as_ref(),
                cursor,
                &recency,
            );
            if result.candidates().is_empty() {
                self.clear_mention(cx);
                return;
            }
            self.mention_target = None;
            self.source_mention_range = Some(result.range().clone());
            let candidates = with_description_only(snapshot.core(), result.candidates().to_vec());
            self.mention.refresh_with_navigation(
                candidates,
                result.range().clone(),
                result.breadcrumb().cloned(),
                result.step_back(),
                result.can_step_back_on_left(),
            );
            cx.notify();
            return;
        }
        let Some(editor) = self.editor.clone() else {
            self.clear_mention(cx);
            return;
        };
        let (composing, caret) = {
            let editor = editor.read(cx);
            (editor.is_composing(), editor.caret_source())
        };
        if composing {
            self.clear_mention(cx);
            return;
        }
        let Some(caret) = caret else {
            self.clear_mention(cx);
            return;
        };
        if caret.in_code() {
            self.clear_mention(cx);
            return;
        }
        let result = completion_with_recency_in_scope(
            snapshot.core(),
            &scope,
            caret.text(),
            caret.offset(),
            &recency,
        );
        if result.candidates().is_empty() {
            self.clear_mention(cx);
            return;
        }
        let range = result.range().clone();
        self.source_mention_range = None;
        self.mention_target = Some(editor.update(cx, |editor, _cx| {
            editor.capture_source_range_at_caret(range)
        }));
        let candidates = with_description_only(snapshot.core(), result.candidates().to_vec());
        self.mention.refresh_with_navigation(
            candidates,
            result.range().clone(),
            result.breadcrumb().cloned(),
            result.step_back(),
            result.can_step_back_on_left(),
        );
        cx.notify();
    }

    fn apply_mention(
        &mut self,
        acceptance: MentionAcceptance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == DocumentViewMode::Source {
            if self.source_editor.read(cx).is_composing() {
                self.clear_mention(cx);
                return;
            }
            if let Some(address) = acceptance.address()
                && let Some(project_id) = self
                    .app_state
                    .read(cx)
                    .semantic_snapshot()
                    .map(|snapshot| snapshot.project_id().to_owned())
            {
                record_recent_mention(&project_id, address);
            }
            let range = self
                .source_mention_range
                .take()
                .unwrap_or_else(|| acceptance.range().clone());
            let replacement = SharedString::from(acceptance.text().to_owned());
            self.source_editor.update(cx, |state, cx| {
                state.set_selected_range(range, cx);
                state.replace(replacement, window, cx);
                state.focus(window, cx);
            });
            self.source_active = true;
            self.refresh_dirty(cx);
            self.sync_preview(cx);
            self.refresh_mention(cx);
            if self.dirty {
                self.schedule_autosave(cx);
            }
            cx.notify();
            return;
        }
        let Some(editor) = self.editor.clone() else {
            return;
        };
        if editor.read(cx).is_composing() {
            self.clear_mention(cx);
            return;
        }
        if let Some(address) = acceptance.address()
            && let Some(project_id) = self
                .app_state
                .read(cx)
                .semantic_snapshot()
                .map(|snapshot| snapshot.project_id().to_owned())
        {
            record_recent_mention(&project_id, address);
        }
        let target = self.mention_target;
        let result = editor.update(cx, |editor, cx| match target {
            Some(target) => {
                editor.replace_captured_source_range(target, acceptance.text(), window, cx)
            }
            None => editor
                .replace_caret_source_range(
                    acceptance.range().clone(),
                    acceptance.text(),
                    window,
                    cx,
                )
                .map(|_| true),
        });
        match result {
            Ok(true) => editor.update(cx, |editor, cx| editor.focus(window, cx)),
            Ok(false) => {}
            Err(error) => logging::warn!(reason = ?error, "mention insertion refused"),
        }
        self.refresh_references(cx);
        self.refresh_mention(cx);
    }

    fn drop_reference(&mut self, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == DocumentViewMode::Source {
            let reference = SharedString::from(format!("@{{{address}}}"));
            self.source_editor.update(cx, |state, cx| {
                state.insert(reference, window, cx);
                state.focus(window, cx);
            });
            self.source_active = true;
            self.refresh_dirty(cx);
            self.sync_preview(cx);
            self.refresh_mention(cx);
            if self.dirty {
                self.schedule_autosave(cx);
            }
            cx.notify();
            return;
        }
        let Some(editor) = self.editor.clone() else {
            return;
        };
        if let Err(error) = insert_reference(&editor, address, window, cx) {
            logging::warn!(reason = ?error, "reference drop refused");
        }
        self.refresh_references(cx);
        self.refresh_mention(cx);
    }

    fn handle_mention_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let source_mode = self.mode == DocumentViewMode::Source;
        if source_mode {
            if self.source_editor.read(cx).is_composing() {
                return false;
            }
        } else {
            let Some(editor) = self.editor.as_ref() else {
                return false;
            };
            if editor.read(cx).is_composing() {
                return false;
            }
        }
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        if self.mention.is_active() {
            if key == "up" {
                self.mention.move_up();
                cx.notify();
                return true;
            }
            if key == "down" {
                self.mention.move_down();
                cx.notify();
                return true;
            }
            if key == "pageup" {
                self.mention.move_page_up(mention_page_size(window, cx));
                cx.notify();
                return true;
            }
            if key == "pagedown" {
                self.mention.move_page_down(mention_page_size(window, cx));
                cx.notify();
                return true;
            }
            if key == "home" {
                self.mention.move_to_first();
                cx.notify();
                return true;
            }
            if key == "end" {
                self.mention.move_to_last();
                cx.notify();
                return true;
            }
            if key == "escape" {
                if let Some(acceptance) = self.mention.escape_restore() {
                    self.apply_mention(acceptance, window, cx);
                }
                self.clear_mention(cx);
                return true;
            }
            if key == "enter" || key == "tab" {
                if let Some(acceptance) = self.mention.acceptance() {
                    self.apply_mention(acceptance, window, cx);
                }
                return true;
            }
            if key == "right" {
                if let Some(acceptance) = self.mention.refinement('/') {
                    self.apply_mention(acceptance, window, cx);
                    return true;
                }
                return false;
            }
            if key == "left" {
                if self.mention.can_step_back_on_left()
                    && let Some(acceptance) = self.mention.step_back()
                {
                    self.apply_mention(acceptance, window, cx);
                    return true;
                }
                return false;
            }
            if let Some(marker) = mention_refinement_marker(key, shift) {
                if let Some(acceptance) = self.mention.refinement(marker) {
                    self.apply_mention(acceptance, window, cx);
                }
                return true;
            }
            return false;
        }
        let Some(marker) = mention_refinement_marker(key, shift) else {
            return false;
        };
        let (caret_text, caret_offset, in_code) = if source_mode {
            let state = self.source_editor.read(cx);
            (state.value().to_string(), state.cursor(), false)
        } else {
            let Some(editor) = self.editor.as_ref() else {
                return false;
            };
            let Some(caret) = editor.read(cx).caret_source() else {
                return false;
            };
            (caret.text().to_owned(), caret.offset(), caret.in_code())
        };
        if in_code {
            return false;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return false;
        };
        let scope = project_model::classify_project_path(self.path.as_str()).0;
        let Some(reopened) = reopen_closed_chip_for_refinement_in_scope(
            snapshot.core(),
            &scope,
            &caret_text,
            caret_offset,
            marker,
        ) else {
            return false;
        };
        self.mention
            .set_reopen_restore(reopened.restore_start(), reopened.restore_text().to_owned());
        let acceptance = reopened.acceptance().clone();
        self.apply_mention(acceptance, window, cx);
        true
    }

    fn on_external_change(
        &mut self,
        path: &app::WorkspacePath,
        change: Option<&app::ExternalFileChange>,
        cx: &mut Context<Self>,
    ) {
        if path != &self.path {
            return;
        }
        let conflict = change.is_some();
        if self.conflict == conflict {
            return;
        }
        self.conflict = conflict;
        cx.notify();
    }

    fn editor_text(&self, cx: &App) -> String {
        if self.source_active {
            return self.source_editor.read(cx).value().to_string();
        }
        self.editor
            .as_ref()
            .map(|editor| editor.read(cx).source_text().to_owned())
            .unwrap_or_else(|| self.saved_text.to_string())
    }

    fn refresh_dirty(&mut self, cx: &mut Context<Self>) {
        let dirty = if self.source_active {
            let state = self.source_editor.read(cx);
            let value = state.value();
            let value_ref: &str = value.as_ref();
            let saved_ref: &str = self.saved_text.as_ref();
            value_ref != saved_ref
        } else {
            self.editor.as_ref().is_some_and(|editor| {
                let editor = editor.read(cx);
                if self.saved_revision == Some(editor.revision()) {
                    return false;
                }
                if self.saved_matches_initial {
                    return editor.is_edited();
                }
                editor.source_text() != &*self.saved_text
            })
        };
        if self.dirty != dirty {
            self.dirty = dirty;
            cx.emit(DocumentDirtyChanged);
            cx.notify();
        }
    }

    fn sync_preview(&mut self, cx: &mut Context<Self>) {
        if self.mode != DocumentViewMode::Preview {
            return;
        }
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let generation = self.preview_generation;
        let text = self.editor_text(cx);
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        cx.spawn(async move |this, cx| {
            let rendered = cx
                .background_spawn(async move {
                    crate::agent::transcript::readable_references_markdown(
                        &text,
                        snapshot.as_ref().map(|snapshot| snapshot.core()),
                    )
                })
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.preview_generation == generation
                        && panel.mode == DocumentViewMode::Preview
                    {
                        panel
                            .preview
                            .update(cx, |preview, cx| preview.set_text(&rendered, cx));
                    }
                });
            }
        })
        .detach();
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.read(cx).autosave()
            || self.document.is_none()
            || !self.dirty
            || self.conflict
        {
            return;
        }
        self.autosave_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AUTOSAVE_DEBOUNCE).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    if panel.dirty && !panel.conflict && panel.document.is_some() {
                        panel.flush_save(cx).detach();
                    }
                });
            }
        }));
    }

    pub fn flush_save(&mut self, cx: &mut Context<Self>) -> Task<Result<(), app::AppError>> {
        let Some(document) = self.document.as_ref() else {
            return Task::ready(Err(app::AppError::new(app::ErrorCode::from_static(
                "app.not_found",
            ))));
        };
        if !self.dirty {
            return Task::ready(Ok(()));
        }
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let saving_revision = if self.source_active {
            None
        } else {
            self.editor
                .as_ref()
                .map(|editor| editor.read(cx).revision())
        };
        let id = *document.id();
        let text = self.editor_text(cx);
        let handle = self.app_state.read(cx).handle().clone();
        self.in_flight_saves = self.in_flight_saves.saturating_add(1);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.save_document(&id, text, None).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.in_flight_saves = panel.in_flight_saves.saturating_sub(1);
                    panel.apply_save_result(id, generation, saving_revision, &result, cx)
                });
            }
            result.map(|_| ())
        })
    }

    pub fn rebind_renamed_path(&mut self, next_path: app::WorkspacePath, cx: &mut Context<Self>) {
        let previous_path = self.path.clone();
        self.path = next_path.clone();
        self.autosave_task = None;
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let saving_revision = if self.source_active {
            None
        } else {
            self.editor
                .as_ref()
                .map(|editor| editor.read(cx).revision())
        };
        let text = self.editor_text(cx);
        let handle = self.app_state.read(cx).handle().clone();
        self.in_flight_saves = self.in_flight_saves.saturating_add(1);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let opened = handle.open_document(&next_path).await;
            let outcome = match opened {
                Ok(document) => {
                    let id = *document.id();
                    let saved = handle.save_document(&id, text, None).await;
                    Ok((document, id, saved))
                }
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.in_flight_saves = panel.in_flight_saves.saturating_sub(1);
                    if panel.save_generation != generation {
                        cx.notify();
                        return;
                    }
                    match outcome {
                        Ok((opened_doc, id, save_result)) => {
                            panel.document = Some(opened_doc);
                            panel.apply_save_result(
                                id,
                                generation,
                                saving_revision,
                                &save_result,
                                cx,
                            );
                            panel.refresh_references(cx);
                            panel.sync_preview(cx);
                        }
                        Err(error) => {
                            panel.path = previous_path;
                            panel.error = Some(error);
                            panel.schedule_autosave(cx);
                            cx.notify();
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn apply_save_result(
        &mut self,
        expected_id: app::DocumentId,
        generation: u64,
        saving_revision: Option<u64>,
        result: &Result<app::DocumentView, app::AppError>,
        cx: &mut Context<Self>,
    ) {
        if self.save_generation != generation
            || self.document.as_ref().map(|document| *document.id()) != Some(expected_id)
        {
            cx.notify();
            return;
        }
        match result {
            Ok(document) => {
                self.saved_text = document.text().clone();
                self.saved_revision = saving_revision;
                if saving_revision.is_none()
                    || self
                        .editor
                        .as_ref()
                        .is_some_and(|editor| editor.read(cx).is_edited())
                {
                    self.saved_matches_initial = false;
                }
                self.path = document.path().clone();
                self.document = Some(document.clone());
                self.conflict = false;
                self.error = None;
                self.refresh_dirty(cx);
                if self.dirty {
                    self.schedule_autosave(cx);
                }
            }
            Err(error) => {
                if error.code().as_str() == "app.conflict" {
                    self.conflict = true;
                    self.error = None;
                } else {
                    self.error = Some(error.clone());
                }
            }
        }
        cx.notify();
    }

    fn file_name(&self) -> String {
        self.path
            .as_str()
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(self.path.as_str())
            .to_owned()
    }

    fn confirm_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.dirty {
            self.reload_from_disk(window, cx);
            return;
        }
        let name = self.file_name();
        let panel = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let target = panel.clone();
            AppDialog::new("doc-reload")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(t!("doc.conflict.reload_title", name = name.clone()).into_owned())
                .subtitle(t!("doc.conflict.reload_body").into_owned())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel").into_owned())
                        .primary(t!("doc.conflict.reload").into_owned()),
                )
                .on_confirm(move |_, window, cx| {
                    target.update(cx, |panel, cx| panel.reload_from_disk(window, cx));
                    true
                })
        });
    }

    fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document.as_ref() else {
            return;
        };
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let id = *document.id();
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .save_document(
                    &id,
                    String::new(),
                    Some(app::SaveResolution::Reload { edit_revision: 0 }),
                )
                .await;
            if let Some(this) = this.upgrade()
                && let Err(error) = this.update_in(cx, |panel, window, cx| {
                    if panel.save_generation != generation
                        || panel.document.as_ref().map(|document| *document.id()) != Some(id)
                    {
                        return;
                    }
                    match result {
                        Ok(document) => {
                            panel.apply_loaded_document(document, window, cx);
                            panel.error = None;
                        }
                        Err(error) => {
                            panel.error = Some(error);
                        }
                    }
                    cx.notify();
                })
            {
                logging::warn!(reason = ?error, "document reload update failed");
            }
        })
        .detach();
    }

    fn confirm_overwrite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.file_name();
        let panel = cx.entity();
        window.open_app_dialog(cx, move |_, _| {
            let target = panel.clone();
            AppDialog::new("doc-overwrite")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(t!("doc.overwrite.title", name = name.clone()).into_owned())
                .subtitle(t!("doc.overwrite.body").into_owned())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel").into_owned())
                        .primary(t!("doc.overwrite.confirm").into_owned()),
                )
                .on_confirm(move |_, _, cx| {
                    target.update(cx, |panel, cx| panel.overwrite(cx));
                    true
                })
        });
    }

    fn overwrite(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.as_ref() else {
            return;
        };
        self.save_generation = self.save_generation.wrapping_add(1);
        let generation = self.save_generation;
        let saving_revision = if self.source_active {
            None
        } else {
            self.editor
                .as_ref()
                .map(|editor| editor.read(cx).revision())
        };
        let id = *document.id();
        let revision = document.revision().clone();
        let text = self.editor_text(cx);
        let handle = self.app_state.read(cx).handle().clone();
        self.in_flight_saves = self.in_flight_saves.saturating_add(1);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle
                .save_document(
                    &id,
                    text,
                    Some(app::SaveResolution::Overwrite {
                        observed_revision: Some(revision),
                    }),
                )
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    panel.in_flight_saves = panel.in_flight_saves.saturating_sub(1);
                    panel.apply_save_result(id, generation, saving_revision, &result, cx)
                });
            }
        })
        .detach();
    }

    fn save_copy(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.document.as_ref() else {
            return;
        };
        let id = *document.id();
        let text = self.editor_text(cx);
        let file_name = copy_file_name(self.path.as_str());
        let Some(project_directory) = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf())
        else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let target = match handle.select_save_file(file_name).await {
                Ok(Some(target)) => target,
                Ok(None) => return,
                Err(error) => {
                    if let Some(this) = this.upgrade() {
                        this.update(cx, |panel, cx| {
                            panel.error = Some(error);
                            cx.notify();
                        });
                    }
                    return;
                }
            };
            let Some(relative) = project_relative(&project_directory, target.path()) else {
                if let Some(this) = this.upgrade() {
                    this.update(cx, |panel, cx| {
                        panel.error = Some(app::AppError::new(app::ErrorCode::from_static(
                            "app.invalid_path",
                        )));
                        cx.notify();
                    });
                }
                return;
            };
            let result = handle
                .save_document(&id, text, Some(app::SaveResolution::SaveCopy(relative)))
                .await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |panel, cx| {
                    match result {
                        Ok(_) => {
                            panel.error = None;
                        }
                        Err(error) => {
                            panel.error = Some(error);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn reveal_source_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_reveal = Some(range);
        if self.mode == DocumentViewMode::Preview {
            let mode = if is_large_document_bytes(self.editor_text(cx).len()) {
                DocumentViewMode::Source
            } else {
                DocumentViewMode::RichText
            };
            self.set_mode(mode, window, cx);
        }
        if self.mode == DocumentViewMode::Source {
            self.reveal_pending_in_source(window, cx);
            return;
        }
        let Some(editor) = self.editor.clone() else {
            return;
        };
        let Some(range) = self.pending_reveal.take() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            editor.reveal_source_range(range, window, cx);
        });
    }

    fn reveal_pending_in_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self.pending_reveal.take() else {
            return;
        };
        self.source_editor.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.focus(window, cx);
        });
    }

    pub fn path(&self) -> &app::WorkspacePath {
        &self.path
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn is_saving(&self) -> bool {
        self.in_flight_saves > 0
    }

    pub fn is_composing(&self, cx: &App) -> bool {
        if self.mode == DocumentViewMode::Source {
            return self.source_editor.read(cx).is_composing();
        }
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.read(cx).is_composing())
    }

    pub fn document_id(&self) -> Option<app::DocumentId> {
        self.document.as_ref().map(|document| *document.id())
    }

    pub fn is_loaded(&self) -> bool {
        self.document.is_some() && (self.editor.is_some() || self.mode == DocumentViewMode::Source)
    }

    pub fn caret_source(&self, cx: &App) -> Option<CaretSource> {
        self.editor.as_ref()?.read(cx).caret_source()
    }

    pub fn set_mode(
        &mut self,
        mode: DocumentViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == mode {
            self.sync_preview(cx);
            self.refresh_mention(cx);
            cx.notify();
            return;
        }
        if mode == DocumentViewMode::RichText && self.source_active {
            let source_text = self.source_editor.read(cx).value();
            let source_ref: &str = source_text.as_ref();
            if let Some(editor) = self.editor.as_ref() {
                if editor.read(cx).source_text() == source_ref {
                    self.source_active = false;
                } else {
                    self.close_reference_details(cx);
                    self.editor = None;
                    self.editor_subscription = None;
                    self.caret_bounds = None;
                }
            }
        }
        if mode == DocumentViewMode::RichText && self.editor.is_none() && self.document.is_some() {
            self.mode = DocumentViewMode::RichText;
            let text = self.editor_text(cx);
            self.start_rich_text_prepare(text, window, cx);
            self.refresh_mention(cx);
            self.refresh_dirty(cx);
            cx.notify();
            return;
        }
        if mode == DocumentViewMode::Source {
            if self.editor.is_none() {
                self.load_generation = self.load_generation.wrapping_add(1);
            }
            if !self.source_active {
                let text = self.editor_text(cx);
                self.sync_source_highlighter(is_large_document_bytes(text.len()), cx);
                self.source_editor.update(cx, |state, cx| {
                    state.set_value(SharedString::from(text), window, cx);
                });
            }
            self.source_mention_range = None;
        }
        self.mode = mode;
        self.apply_mode(window, cx);
        self.sync_preview(cx);
        self.refresh_mention(cx);
        self.refresh_dirty(cx);
        cx.notify();
    }

    fn apply_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.clone() else {
            return;
        };
        editor.update(cx, |editor, cx| editor.set_source_mode(false, window, cx));
    }

    fn open_insert_asset_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.is_none()
            || self.mode == DocumentViewMode::Preview
            || (self.mode == DocumentViewMode::RichText && self.editor.is_none())
        {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let picker = cx.new(|cx| AssetPickerDialog::new(handle, window, cx));
        picker.update(cx, |picker, cx| picker.load(cx));
        let panel_entity = cx.entity();
        let dialog_picker = picker.clone();
        window.open_app_dialog(cx, move |_, _| {
            let confirm_panel = panel_entity.clone();
            let confirm_picker = dialog_picker.clone();
            AppDialog::new("doc-insert-asset")
                .variant(DialogVariant::Form)
                .size(DialogSize::Medium)
                .title(t!("doc.asset_picker.title").into_owned())
                .subtitle(t!("doc.asset_picker.hint").into_owned())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel").into_owned())
                        .primary(t!("doc.asset_picker.insert").into_owned()),
                )
                .on_confirm(move |_, window, cx| {
                    let selected = confirm_picker.update(cx, |picker, cx| {
                        if let Some(path) = picker.selected.clone() {
                            Some(path)
                        } else {
                            picker.validation_error = Some(SharedString::from(
                                t!("doc.asset_picker.select_hint").into_owned(),
                            ));
                            cx.notify();
                            None
                        }
                    });
                    let Some(path) = selected else {
                        return false;
                    };
                    confirm_panel.update(cx, |panel, cx| {
                        panel.insert_asset_reference(&path, window, cx);
                    });
                    true
                })
                .child(dialog_picker.clone())
        });
    }

    fn insert_asset_reference(
        &mut self,
        path: &app::AssetPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mode == DocumentViewMode::Preview {
            return;
        }
        let reference = media_reference(path);
        if self.mode == DocumentViewMode::Source {
            let reference = SharedString::from(reference);
            self.source_editor.update(cx, |state, cx| {
                state.insert(reference, window, cx);
                state.focus(window, cx);
            });
            self.source_active = true;
            self.refresh_dirty(cx);
            self.sync_preview(cx);
            self.refresh_mention(cx);
            if self.dirty {
                self.schedule_autosave(cx);
            }
            cx.notify();
            return;
        }
        let Some(editor) = self.editor.clone() else {
            return;
        };
        if let Err(error) = editor.update(cx, |editor, cx| {
            editor.execute(EditorCommand::InsertText(reference), window, cx)
        }) {
            logging::warn!(reason = ?error, "asset reference insertion refused");
            return;
        }
        editor.update(cx, |editor, cx| editor.focus(window, cx));
        self.refresh_references(cx);
        self.refresh_mention(cx);
        cx.notify();
    }

    fn toolbar_widths(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MeasuredToolbarWidths> {
        window.use_keyed_state(
            (
                ElementId::from(("document-toolbar-widths", cx.entity_id().as_u64())),
                "toolbar-widths",
            ),
            cx,
            |_, _| MeasuredToolbarWidths::default(),
        )
    }

    fn render_toolbar(
        &self,
        overflow: &[DocumentToolbarGroup],
        measured: Entity<MeasuredToolbarWidths>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = SharedAppTheme::get(cx);
        let style = &theme.style;
        let gap = style.space.control_gap;
        let loaded = self.document.is_some();
        let conflict = self.conflict;
        let current_mode = self.mode;
        let save_shown = save_visible(self.dirty, loaded, conflict);
        let modes: [(DocumentViewMode, SharedString); 3] = [
            (
                DocumentViewMode::RichText,
                SharedString::from(t!("doc.mode.rich").into_owned()),
            ),
            (
                DocumentViewMode::Source,
                SharedString::from(t!("doc.mode.source").into_owned()),
            ),
            (
                DocumentViewMode::Preview,
                SharedString::from(t!("doc.mode.preview").into_owned()),
            ),
        ];
        let current_mode_label = modes
            .iter()
            .find(|(mode, _)| *mode == current_mode)
            .map(|(_, label)| label.clone())
            .unwrap_or_default();
        let compact_label = current_mode_label.clone();
        let modes_overflow = overflow.contains(&DocumentToolbarGroup::Modes);
        let insert_overflow = overflow.contains(&DocumentToolbarGroup::InsertAsset);
        let actions_overflow = overflow.contains(&DocumentToolbarGroup::Actions);
        let mode_control = modes
            .iter()
            .fold(
                SegmentedControl::new("doc-modes", current_mode).with_size(style.default_size),
                |control, (mode, label)| control.item(SegmentedItem::text(*mode, label.clone())),
            )
            .on_change(cx.listener(|panel, mode: &DocumentViewMode, window, cx| {
                panel.set_mode(*mode, window, cx)
            }));
        let compact_panel = cx.weak_entity();
        let compact_modes = modes.clone();
        let compact_mode_control = SelectTrigger::new("doc-mode-compact")
            .variant(SelectTriggerVariant::Ghost)
            .with_size(style.default_size)
            .label(current_mode_label)
            .selected(true)
            .accessibility_label(compact_label.clone())
            .tooltip(compact_label)
            .min_w_0()
            .max_w(compact_modes_width(style))
            .dropdown_menu(move |menu, _, cx| {
                compact_modes.iter().fold(menu, |menu, (mode, label)| {
                    let panel = compact_panel.clone();
                    let mode = *mode;
                    menu.item(
                        check_menu_item(label.clone(), mode == current_mode, None, cx).on_click(
                            move |_, window, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |panel, cx| panel.set_mode(mode, window, cx));
                                }
                            },
                        ),
                    )
                })
            });
        let insert_enabled = loaded
            && current_mode != DocumentViewMode::Preview
            && (current_mode == DocumentViewMode::Source || self.editor.is_some());
        let insert_label = SharedString::from(t!("doc.action.insert_asset").into_owned());
        let save_label = SharedString::from(t!("doc.action.save").into_owned());
        let save_copy_label = SharedString::from(t!("doc.conflict.save_copy").into_owned());
        let overwrite_label = SharedString::from(t!("doc.conflict.overwrite").into_owned());
        let more_panel = cx.weak_entity();
        let more_modes = modes;
        let more_insert_label = insert_label.clone();
        let more_save_label = save_label.clone();
        let more_save_copy_label = save_copy_label.clone();
        let more_overwrite_label = overwrite_label.clone();
        let more = IconButton::new("doc-more", concept(Concept::More), t!("doc.action.more"))
            .with_size(style.default_size)
            .dropdown_menu(move |menu, _, cx| {
                let mut menu = more_modes.iter().fold(menu, |menu, (mode, label)| {
                    let panel = more_panel.clone();
                    let mode = *mode;
                    menu.item(
                        check_menu_item(label.clone(), mode == current_mode, None, cx).on_click(
                            move |_, window, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |panel, cx| panel.set_mode(mode, window, cx));
                                }
                            },
                        ),
                    )
                });
                if insert_overflow {
                    let panel = more_panel.clone();
                    let insert_label = more_insert_label.clone();
                    menu = menu.separator().item(
                        check_menu_item(insert_label, false, None, cx)
                            .disabled(!insert_enabled)
                            .on_click(move |_, window, cx| {
                                if let Some(panel) = panel.upgrade() {
                                    panel.update(cx, |panel, cx| {
                                        panel.open_insert_asset_dialog(window, cx)
                                    });
                                }
                            }),
                    );
                }
                if actions_overflow {
                    if conflict {
                        let save_copy_panel = more_panel.clone();
                        let overwrite_panel = more_panel.clone();
                        menu = menu
                            .separator()
                            .item(
                                PopupMenuItem::new(more_save_copy_label.clone())
                                    .disabled(!loaded)
                                    .on_click(move |_, _, cx| {
                                        if !loaded {
                                            return;
                                        }
                                        if let Some(panel) = save_copy_panel.upgrade() {
                                            panel.update(cx, |panel, cx| panel.save_copy(cx));
                                        }
                                    }),
                            )
                            .item(
                                PopupMenuItem::new(more_overwrite_label.clone())
                                    .disabled(!loaded)
                                    .danger()
                                    .on_click(move |_, window, cx| {
                                        if !loaded {
                                            return;
                                        }
                                        if let Some(panel) = overwrite_panel.upgrade() {
                                            panel.update(cx, |panel, cx| {
                                                panel.confirm_overwrite(window, cx)
                                            });
                                        }
                                    }),
                            );
                    } else if save_shown {
                        let save_panel = more_panel.clone();
                        menu = menu.separator().item(
                            check_menu_item(more_save_label.clone(), false, None, cx).on_click(
                                move |_, _, cx| {
                                    if let Some(panel) = save_panel.upgrade() {
                                        panel.update(cx, |panel, cx| {
                                            panel.flush_save(cx).detach();
                                        });
                                    }
                                },
                            ),
                        );
                    }
                }
                menu
            });
        let save = action_button("doc-save", save_shown, cx)
            .label(save_label)
            .on_click(cx.listener(|panel, _, _, cx| panel.flush_save(cx).detach()));
        let save_copy = action_button("doc-save-copy", loaded, cx)
            .label(save_copy_label)
            .on_click(cx.listener(|panel, _, _, cx| panel.save_copy(cx)));
        let overwrite = action_button("doc-overwrite", loaded, cx)
            .outline()
            .danger()
            .label(overwrite_label)
            .on_click(cx.listener(|panel, _, window, cx| panel.confirm_overwrite(window, cx)));
        let insert_asset = action_button("doc-insert-asset", insert_enabled, cx)
            .icon(concept(Concept::Add))
            .label(insert_label)
            .when(current_mode == DocumentViewMode::Preview, |button| {
                button.tooltip(t!("doc.asset_picker.preview_disabled"))
            })
            .on_click(
                cx.listener(|panel, _, window, cx| panel.open_insert_asset_dialog(window, cx)),
            );
        let mode_slot = if modes_overflow {
            compact_mode_control.into_any_element()
        } else {
            div()
                .on_prepaint(width_recorder(measured.clone(), ToolbarWidth::InlineLeft))
                .child(mode_control)
                .into_any_element()
        };
        let show_more = insert_overflow || actions_overflow;
        let left = h_flex()
            .items_center()
            .min_w_0()
            .gap(gap)
            .child(mode_slot)
            .when(show_more, |row| row.child(more));
        let actions = h_flex()
            .items_center()
            .gap(gap)
            .when(conflict, |row| row.child(save_copy).child(overwrite))
            .when(!conflict && save_shown, |row| row.child(save))
            .on_prepaint(width_recorder(measured.clone(), ToolbarWidth::Actions));
        let right = h_flex()
            .items_center()
            .gap(gap)
            .when(!insert_overflow, |row| {
                row.child(
                    div()
                        .on_prepaint(width_recorder(measured, ToolbarWidth::InsertAsset))
                        .child(insert_asset),
                )
            })
            .when(!actions_overflow, |row| row.child(actions));

        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(gap)
            .child(left)
            .child(right)
    }

    fn toolbar(
        &self,
        measured: Entity<MeasuredToolbarWidths>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = SharedAppTheme::get(cx);
        let gap = theme.style.space.control_gap;
        let widths = *measured.read(cx);
        let menu = crate::design::scaled(
            theme
                .style
                .size_metrics(theme.style.default_size)
                .button_height,
            cx,
        );
        let inner_available = widths
            .body
            .or(widths.available)
            .map(|width| (width - theme.style.space.panel_padding * 2.).max(Pixels::ZERO));
        let mut overflow = toolbar_overflow(
            inner_available,
            widths.inline_left,
            widths.insert_asset,
            widths.actions,
            menu,
            compact_modes_width(&theme.style),
            gap,
        );
        if self.conflict
            && inner_available.is_some_and(|width| width < theme.style.layout.dialog_lg)
            && !overflow.contains(&DocumentToolbarGroup::Actions)
        {
            overflow.push(DocumentToolbarGroup::Actions);
        }
        let probe_state = measured.clone();
        let known_available = widths.available;
        let probe = container_query(move |size, window, cx| {
            if known_available != Some(size.width)
                && probe_state.read(cx).available != Some(size.width)
            {
                let width = size.width;
                window.defer(cx, move |_, cx| {
                    probe_state.update(cx, |state, cx| {
                        if state.available != Some(width) {
                            state.available = Some(width);
                            cx.notify();
                        }
                    });
                });
            }
            div()
        })
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h_0();

        h_flex()
            .relative()
            .h(toolbar_height(&theme.style))
            .flex_shrink_0()
            .items_center()
            .px(theme.style.space.panel_padding)
            .bg(theme.colors.surface.panel)
            .border_b(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .child(self.render_toolbar(&overflow, measured, cx))
            .child(probe)
    }
}

fn is_external_link(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once("://") else {
        return false;
    };
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

fn markdown_image_source(uri: &SharedUri) -> ImageSource {
    if uri.starts_with("data:image/") {
        ImageSource::Resource(Resource::Uri(uri.clone()))
    } else {
        ImageSource::Custom(Arc::new(|_, _| None))
    }
}

fn project_relative(project_directory: &Path, target: &Path) -> Option<app::WorkspacePath> {
    let relative = target.strip_prefix(project_directory).ok()?;
    let mut segments = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(segment) => segments.push(segment.to_str()?),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    app::WorkspacePath::parse(&segments.join("/")).ok()
}

fn copy_file_name(path: &str) -> String {
    let name = path
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or("document.md");
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} copy.{extension}"),
        _ => format!("{name} copy"),
    }
}

impl Render for DocumentPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = SharedAppTheme::get(cx);
        let style = &theme.style;
        let colors = &theme.colors;
        let loaded = self.document.is_some();
        let handle = self.app_state.read(cx).handle().clone();
        let size = style.default_size;
        let measured = self.toolbar_widths(window, cx);
        let widths = *measured.read(cx);
        let horizontal_padding = document_horizontal_padding(widths.body, style);
        let column_left =
            reading_column_left(widths.body, horizontal_padding, style.layout.reading_width);
        let waiting_for_editor = self.mode == DocumentViewMode::RichText && self.editor.is_none();
        let content = {
            if (!loaded || waiting_for_editor) && self.error.is_none() {
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(colors.text.muted)
                            .child(t!("doc.status.loading")),
                    )
                    .into_any_element()
            } else {
                match self.mode {
                    DocumentViewMode::RichText => match self.editor.clone() {
                        Some(editor) => typography(
                            v_flex().flex_1().min_h_0().w_full().min_w_0(),
                            TypographyRole::Multiline,
                            size,
                            cx,
                        )
                        .child(editor)
                        .into_any_element(),
                        None => div().into_any_element(),
                    },
                    DocumentViewMode::Source => {
                        let code = style.typography(TypographyRole::Code, Size::Large);
                        let line_number = style.typography(TypographyRole::Code, Size::Small);
                        let source_focused = self
                            .source_editor
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                        let gutter_style = GutterStyle::default()
                            .with_gap(style.space.control_gap)
                            .with_line_number_color(colors.text.muted)
                            .with_active_line_number_color(colors.text.secondary)
                            .with_line_number_font_family(code.family)
                            .with_line_number_font_size(crate::design::scaled(
                                line_number.size,
                                cx,
                            ));
                        let editor = Editor::new(&self.source_editor)
                            .appearance(false)
                            .bordered(false)
                            .aria_label(t!("doc.mode.source").into_owned())
                            .gutter_style(gutter_style)
                            .font_family(code.family)
                            .text_size(crate::design::scaled(code.size, cx))
                            .line_height(crate::design::scaled(code.line_height, cx))
                            .text_color(colors.text.primary)
                            .size_full();
                        field_frame(
                            &theme,
                            FieldFrameState {
                                focused: source_focused,
                                invalid: false,
                                disabled: false,
                            },
                        )
                        .flex_1()
                        .min_h_0()
                        .items_stretch()
                        .overflow_hidden()
                        .child(editor)
                        .into_any_element()
                    }
                    DocumentViewMode::Preview => typography(
                        markdown_with_code_copy(&self.preview, cx),
                        TypographyRole::Multiline,
                        size,
                        cx,
                    )
                    .flex_1()
                    .min_h_0()
                    .image_source(markdown_image_source)
                    .on_link_click(move |url, _, _, cx| {
                        if !is_external_link(url.as_ref()) {
                            return;
                        }
                        let handle = handle.clone();
                        let url = url.to_string();
                        cx.spawn(async move |cx| {
                            if let Err(error) = handle.open_url(&url).await {
                                cx.update(|cx| {
                                    ErrorCenter::report("document.preview_link", error, cx);
                                });
                            }
                        })
                        .detach();
                    })
                    .into_any_element(),
                }
            }
        };
        let picker = self.mention.is_active().then(|| {
            let panel = cx.weak_entity();
            let drill_panel = cx.weak_entity();
            let back_panel = cx.weak_entity();
            let picker = MentionPicker::new("doc-mention-picker", &self.mention)
                .on_pick(move |index, window, cx| {
                    if let Some(panel) = panel.upgrade() {
                        let acceptance = panel.update(cx, |panel, _cx| {
                            panel.mention.select(index);
                            panel.mention.acceptance()
                        });
                        if let Some(acceptance) = acceptance {
                            panel.update(cx, |panel, cx| {
                                panel.apply_mention(acceptance, window, cx);
                            });
                        }
                    }
                })
                .on_drill(move |index, window, cx| {
                    if let Some(panel) = drill_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            if let Some(acceptance) = panel.mention.refinement_at(index, '/') {
                                panel.apply_mention(acceptance, window, cx);
                            }
                        });
                    }
                })
                .on_back(move |window, cx| {
                    if let Some(panel) = back_panel.upgrade() {
                        panel.update(cx, |panel, cx| {
                            if let Some(acceptance) = panel.mention.step_back() {
                                panel.apply_mention(acceptance, window, cx);
                            }
                        });
                    }
                });
            let fallback = point(
                column_left,
                toolbar_height(style) + style.layout.editor_padding_y,
            );
            let anchor = if self.mode == DocumentViewMode::Source {
                picker_anchor(None, fallback)
            } else {
                picker_anchor(self.caret_bounds.as_ref(), fallback)
            };
            deferred(
                AttachedOverlay::new(
                    anchor,
                    None,
                    style.space.panel_padding,
                    style.space.control_gap,
                )
                .child(
                    div()
                        .id("doc-mention-overlay")
                        .test_support()
                        .w(style.layout.popover_width)
                        .max_w(style.layout.popover_width)
                        .min_w_0()
                        .occlude()
                        .child(picker),
                ),
            )
            .into_any_element()
        });
        let conflict_alert =
            InlineAlert::new("doc-conflict", t!("doc.conflict.notice").into_owned())
                .tone(StatusTone::Warning)
                .action(
                    action_button("doc-reload", true, cx)
                        .label(t!("doc.conflict.reload"))
                        .on_click(
                            cx.listener(|panel, _, window, cx| panel.confirm_reload(window, cx)),
                        ),
                );
        let localized_error = self.error.as_ref().map(crate::i18n::localize_error);
        let body = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .capture_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                if panel.handle_mention_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_drop::<SemanticLibraryDrag>(cx.listener(
                |panel, drag: &SemanticLibraryDrag, window, cx| {
                    panel.drop_reference(drag.address(), window, cx);
                },
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .min_w_0()
                    .px(horizontal_padding)
                    .on_prepaint(width_recorder(measured.clone(), ToolbarWidth::Body))
                    .child(
                        v_flex()
                            .id("doc-body")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .min_w_0()
                            .max_w(style.layout.reading_width)
                            .mx_auto()
                            .pt(style.layout.editor_padding_y)
                            .pb(style.layout.editor_padding_y)
                            .gap(style.space.section_gap)
                            .when(self.conflict, |column| column.child(conflict_alert))
                            .when_some(localized_error, |column, error| {
                                column.child(
                                    InlineAlert::new("doc-error", error.message)
                                        .tone(StatusTone::Danger)
                                        .when_some(error.external_quote, |alert, quote| {
                                            alert.detail(quote)
                                        }),
                                )
                            })
                            .child(content)
                            .when_some(picker, |column, picker| column.child(picker))
                            .child(self.reference_details.clone()),
                    ),
            );
        v_flex()
            .size_full()
            .min_h_0()
            .bg(colors.surface.canvas)
            .child(self.toolbar(measured, cx))
            .child(body)
    }
}

impl gpui_kit::EventEmitter<DocumentDirtyChanged> for DocumentPanel {}

impl gpui_kit::EventEmitter<DocumentReferenceJump> for DocumentPanel {}

#[cfg(test)]
mod tests {
    use super::{
        AttachedOverlay, DocumentToolbarGroup, LARGE_DOCUMENT_RICH_TEXT_LIMIT_BYTES, ReferenceAnchor,
        ReferenceBounds, copy_file_name, document_horizontal_padding, is_external_link,
        is_large_document_bytes, media_reference, picker_anchor, project_relative,
        reading_column_left, save_visible, toolbar_overflow,
    };
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Bounds, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, TestSupportExt as _, Window, deferred, div, point, px, size,
    };
    use std::path::Path;
    use theme::{ThemePreference, ThemeRegistry};

    struct OverlayHost {
        anchor: ReferenceAnchor,
    }

    impl Render for OverlayHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(deferred(
                AttachedOverlay::new(self.anchor.clone(), None, px(8.), px(6.)).child(
                    div()
                        .id("doc-mention-overlay-probe")
                        .test_support()
                        .w(px(200.))
                        .h(px(120.)),
                ),
            ))
        }
    }

    #[gpui_kit::test]
    fn preview_resolves_a_new_reference_without_reopening(cx: &mut TestAppContext) {
        use gpui_kit::AppContext as _;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(directory.path().to_path_buf(), "Preview")
                        .with_creative_defaults(app::CreativeDefaults::default()),
                ),
            )
            .expect("project");
        let path = app::WorkspacePath::parse("docs/scene.md").expect("document path");
        let source = "Meet @{hero} and `@{hero}`.";
        runtime
            .block_on(handle.write_project_file(&path, source, None))
            .expect("document");
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
            cx.new(|cx| super::AppState::new(handle.clone(), cx))
        });
        let (panel, window) = cx.add_window_view(|window, cx| {
            let prefs = cx.new(|cx| super::UiPreferences::new(handle.clone(), None, cx));
            let mut panel = super::DocumentPanel::open(path, state.clone(), prefs, window, cx);
            panel.set_mode(super::DocumentViewMode::Preview, window, cx);
            panel
        });
        let wait_for_preview = |window: &mut gpui_kit::VisualTestContext, expected: &str| {
            for _ in 0..200 {
                window.run_until_parked();
                if window.update(|_, cx| {
                    let panel = panel.read(cx);
                    panel
                        .preview
                        .read(cx)
                        .rendered_text()
                        .source()
                        .contains(expected)
                }) {
                    return true;
                }
                runtime.block_on(async {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                });
            }
            false
        };
        assert!(wait_for_preview(window, "Meet "));
        let entity = app::WorkspacePath::parse("entities/hero.xml").expect("entity path");
        let hero = r#"<entity id="hero" kind="character" name="Rae">
  <variant id="default" name="Default"><desc>Hero</desc></variant>
</entity>"#;
        runtime
            .block_on(handle.write_project_file(&entity, hero, None))
            .expect("hero");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot");
        window.update(|_, cx| state.update(cx, |state, cx| state.resync(cx)));
        assert!(wait_for_preview(window, "Meet Rae and `@{hero}`."));
        window.update(|_, cx| assert_eq!(panel.read(cx).editor_text(cx), source));
        for _ in 0..200 {
            window.run_until_parked();
            if window.update(|_, cx| panel.read(cx).editor.is_some()) {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        }
        window.update(|_, cx| assert!(panel.read(cx).editor.is_some()));
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.set_mode(super::DocumentViewMode::Source, window, cx);
                panel.source_editor.update(cx, |state, cx| {
                    state.set_value("# Edited\n\n@{hero} @{villain}", window, cx);
                });
                panel.on_source_changed(cx);
                assert!(panel.is_dirty());
                panel.set_mode(super::DocumentViewMode::RichText, window, cx);
                assert_eq!(panel.mode, super::DocumentViewMode::RichText);
                assert!(panel.editor_text(cx).contains("# Edited"));
                assert!(panel.editor_text(cx).contains("@{hero}"));
                assert!(panel.is_dirty());
            });
        });
        let entity = app::WorkspacePath::parse("entities/villain.xml").expect("entity path");
        let villain = r#"<entity id="villain" kind="character" name="Mira">
  <variant id="default" name="Default"><desc>Villain</desc></variant>
</entity>"#;
        runtime
            .block_on(handle.write_project_file(&entity, villain, None))
            .expect("villain");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot");
        window.update(|_, cx| state.update(cx, |state, cx| state.resync(cx)));
        wait_for_panel(&runtime, window, &panel, |panel, _| panel.editor.is_some());
        window.update(|_, cx| {
            let editor = panel.read(cx).editor.clone().expect("rich text editor");
            let summary = editor.update(cx, |editor, cx| editor.find("Mira", true, true, cx));
            assert_eq!(summary.matches, 1);
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn snapshot_focus_opens_the_reference_picker_with_seeded_rows(cx: &mut TestAppContext) {
        use gpui_kit::AppContext as _;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(directory.path().to_path_buf(), "Picker")
                        .with_creative_defaults(app::CreativeDefaults::default()),
                ),
            )
            .expect("project");
        let entity = app::WorkspacePath::parse("entities/linxiao.xml").expect("entity path");
        let linxiao = r#"<entity id="linxiao" kind="character" name="林霄">
  <summary>主角，左眉尾有一道浅疤</summary>
  <variant id="default" name="少年"><desc>黑发微乱。</desc></variant>
</entity>
"#;
        runtime
            .block_on(handle.write_project_file(&entity, linxiao, None))
            .expect("linxiao");
        let path = app::WorkspacePath::parse("docs/script.md").expect("document path");
        runtime
            .block_on(handle.write_project_file(&path, "Hello\n", None))
            .expect("document");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot");
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
            cx.new(|cx| super::AppState::new(handle.clone(), cx))
        });
        let (panel, window) = cx.add_window_view(|window, cx| {
            let prefs = cx.new(|cx| super::UiPreferences::new(handle.clone(), None, cx));
            super::DocumentPanel::open(path, state.clone(), prefs, window, cx)
        });
        let mut focused = false;
        for _ in 0..200 {
            window.run_until_parked();
            if window.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.snapshot_focus_reference_editor(window, cx)
                })
            }) {
                focused = true;
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        }
        assert!(focused, "snapshot editor focus hook never became ready");
        window.update(|window, cx| {
            window.activate_window();
            window.draw(cx).clear(cx);
        });
        assert!(
            window.update(|_, cx| panel.read(cx).snapshot_reference_completion().is_none()),
            "picker must not be ready before the mention input"
        );
        window.simulate_input("@");
        let mut ready = false;
        for _ in 0..200 {
            window.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            window.run_until_parked();
            let completion = window.update(|_, cx| {
                panel
                    .read(cx)
                    .snapshot_reference_completion()
                    .map(|(count, selected)| {
                        (
                            count,
                            selected.label().to_owned(),
                            selected.address().to_owned(),
                            selected.preview().to_owned(),
                        )
                    })
            });
            let rendered_ready = completion.as_ref().is_some_and(
                |(count, label, address, preview)| {
                    window.update(|window, _| {
                        let visible = |id: &'static str| {
                            window
                                .try_find(id)
                                .is_some_and(|snapshot| snapshot.visible())
                        };
                        let selected_row = format!("doc-mention-picker-{address}");
                        *count > 0
                            && !label.is_empty()
                            && !address.is_empty()
                            && !preview.is_empty()
                            && visible("doc-mention-overlay")
                            && visible("doc-mention-picker")
                            && visible("doc-mention-picker-count")
                            && visible("doc-mention-picker-linxiao")
                            && visible("doc-mention-picker-preview-name")
                            && visible("doc-mention-picker-preview-address")
                            && visible("doc-mention-picker-preview-text")
                            && visible("doc-mention-picker-hint")
                            && window
                                .try_find(selected_row)
                                .is_some_and(|snapshot| {
                                    snapshot.visible() && snapshot.selected() == Some(true)
                                })
                    })
                },
            );
            if rendered_ready {
                ready = true;
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        }
        assert!(
            ready,
            "reference picker did not render its visible candidate count, preview and hints"
        );
        window.update(|_, cx| {
            let panel = panel.read(cx);
            let selected = panel.mention.selected().expect("selected candidate");
            assert!(
                panel
                    .mention
                    .candidates()
                    .iter()
                    .any(|candidate| candidate.address() == "linxiao")
            );
            assert_eq!(selected.address(), "linxiao");
            assert_eq!(selected.label(), "林霄");
            assert_eq!(selected.preview(), "主角，左眉尾有一道浅疤");
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[test]
    fn only_web_links_open_externally() {
        assert!(is_external_link("https://example.com/notes"));
        assert!(is_external_link("HTTPS://example.com"));
        assert!(is_external_link("http://example.com"));
        assert!(!is_external_link("#heading"));
        assert!(!is_external_link("notes/other.md"));
        assert!(!is_external_link("mailto:someone@example.com"));
        assert!(!is_external_link("file:///etc/passwd"));
    }

    #[test]
    fn save_copy_target_must_stay_inside_the_project() {
        let project = Path::new("/projects/one");
        let inside = project_relative(project, Path::new("/projects/one/notes/notes copy.md"));
        assert_eq!(
            inside.as_ref().map(|path| path.as_str()),
            Some("notes/notes copy.md")
        );
        assert!(project_relative(project, Path::new("/projects/two/notes.md")).is_none());
        assert!(project_relative(project, Path::new("/projects/one/../two/notes.md")).is_none());
    }

    #[test]
    fn copy_names_keep_the_extension() {
        assert_eq!(copy_file_name("notes/plan.md"), "plan copy.md");
        assert_eq!(copy_file_name("notes/README"), "README copy");
        assert_eq!(copy_file_name(""), "document copy.md");
    }

    #[test]
    fn reading_column_stays_centered_with_compact_padding_in_narrow_panes() {
        let app_theme =
            ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None);
        let style = &app_theme.style;
        let wide_padding = document_horizontal_padding(Some(px(900.)), style);
        let narrow_padding = document_horizontal_padding(Some(px(360.)), style);
        assert_eq!(wide_padding, style.layout.page_padding_x_compact);
        assert_eq!(narrow_padding, style.space.panel_padding);
        assert_eq!(
            reading_column_left(Some(px(900.)), wide_padding, style.layout.reading_width),
            px(90.)
        );
        assert_eq!(
            reading_column_left(Some(px(360.)), narrow_padding, style.layout.reading_width),
            narrow_padding
        );
    }

    #[test]
    fn narrow_toolbars_move_low_priority_groups_into_the_more_menu() {
        let gap = px(8.);
        assert_eq!(
            toolbar_overflow(
                Some(px(470.)),
                Some(px(314.)),
                Some(px(100.)),
                Some(px(96.)),
                px(32.),
                px(180.),
                gap
            ),
            vec![DocumentToolbarGroup::InsertAsset]
        );
        assert_eq!(
            toolbar_overflow(
                Some(px(420.)),
                Some(px(314.)),
                Some(px(100.)),
                Some(px(96.)),
                px(32.),
                px(180.),
                gap
            ),
            vec![
                DocumentToolbarGroup::InsertAsset,
                DocumentToolbarGroup::Modes
            ]
        );
        assert_eq!(
            toolbar_overflow(
                Some(px(300.)),
                Some(px(314.)),
                Some(px(100.)),
                Some(px(96.)),
                px(32.),
                px(180.),
                gap
            ),
            vec![
                DocumentToolbarGroup::InsertAsset,
                DocumentToolbarGroup::Modes,
                DocumentToolbarGroup::Actions
            ]
        );
    }

    #[test]
    fn narrow_toolbars_keep_the_active_mode_visible_and_actions_inline_when_they_fit() {
        let gap = px(8.);
        assert_eq!(
            toolbar_overflow(
                Some(px(300.)),
                Some(px(314.)),
                Some(px(100.)),
                Some(px(0.)),
                px(32.),
                px(180.),
                gap
            ),
            vec![
                DocumentToolbarGroup::InsertAsset,
                DocumentToolbarGroup::Modes
            ]
        );
        assert_eq!(
            toolbar_overflow(
                Some(px(220.)),
                Some(px(314.)),
                Some(px(100.)),
                Some(px(96.)),
                px(32.),
                px(180.),
                gap
            ),
            vec![
                DocumentToolbarGroup::InsertAsset,
                DocumentToolbarGroup::Modes,
                DocumentToolbarGroup::Actions
            ]
        );
    }

    #[test]
    fn the_toolbar_keeps_its_highest_priority_group_inline() {
        let overflow = toolbar_overflow(
            Some(px(320.)),
            Some(px(420.)),
            Some(px(100.)),
            Some(px(96.)),
            px(32.),
            px(180.),
            px(8.),
        );
        assert!(overflow.contains(&DocumentToolbarGroup::InsertAsset));
        assert!(overflow.contains(&DocumentToolbarGroup::Modes));
    }

    #[test]
    fn save_appears_only_for_dirty_loaded_documents_without_a_conflict() {
        assert!(save_visible(true, true, false));
        assert!(!save_visible(false, true, false));
        assert!(!save_visible(true, false, false));
        assert!(!save_visible(true, true, true));
    }

    #[test]
    fn inserted_media_references_use_canonical_encoding() {
        let path = app::AssetPath::parse("imports/A B}.png").expect("asset path");
        assert_eq!(media_reference(&path), "@{media:imports/A%20B%7D.png}");
    }

    #[test]
    fn measured_groups_keep_modes_inline_at_the_central_width() {
        let gap = px(8.);
        assert!(
            toolbar_overflow(
                Some(px(656.)),
                Some(px(314.)),
                Some(px(100.)),
                Some(px(96.)),
                px(32.),
                px(180.),
                gap
            )
            .is_empty()
        );
        assert_eq!(
            toolbar_overflow(
                Some(px(300.)),
                Some(px(314.)),
                Some(px(100.)),
                Some(px(96.)),
                px(32.),
                px(180.),
                gap
            ),
            vec![
                DocumentToolbarGroup::InsertAsset,
                DocumentToolbarGroup::Modes,
                DocumentToolbarGroup::Actions
            ]
        );
        assert!(toolbar_overflow(None, None, None, None, px(32.), px(180.), gap).is_empty());
        assert!(
            toolbar_overflow(
                Some(px(300.)),
                None,
                Some(px(100.)),
                Some(px(96.)),
                px(32.),
                px(180.),
                gap
            )
            .is_empty()
        );
    }

    #[test]
    fn unmeasured_caret_bounds_fall_back_to_the_document_origin() {
        let fallback = point(px(32.), px(64.));
        assert_eq!(
            picker_anchor(None, fallback).bounds(),
            Some(Bounds::new(fallback, size(px(0.), px(0.))))
        );
        let unmeasured = ReferenceBounds::default();
        assert_eq!(
            picker_anchor(Some(&unmeasured), fallback),
            ReferenceAnchor::at(fallback)
        );
        let anchor = Bounds::new(point(px(120.), px(200.)), size(px(2.), px(18.)));
        let measured = ReferenceBounds::fixed(anchor);
        assert_eq!(
            picker_anchor(Some(&measured), fallback),
            ReferenceAnchor::tracking(measured.clone())
        );
    }

    #[gpui_kit::test]
    fn the_mention_overlay_flips_above_and_clamps_inside_the_window(cx: &mut TestAppContext) {
        let anchor = Bounds::new(point(px(360.), px(260.)), size(px(2.), px(18.)));
        let (_host, test_cx) = cx.add_window_view(|_, _| OverlayHost {
            anchor: ReferenceAnchor::tracking(ReferenceBounds::fixed(anchor)),
        });
        test_cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        test_cx.simulate_resize(size(px(400.), px(300.)));
        test_cx.run_until_parked();
        test_cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let bounds = test_cx.update(|window, _| window.find("doc-mention-overlay-probe").bounds());
        assert!(
            bounds.bottom() <= px(260.),
            "{bounds:?} should flip above the caret"
        );
        assert!(
            bounds.left() >= px(8.) && bounds.right() <= px(392.),
            "{bounds:?} should stay inside the window margins"
        );
        assert!(
            bounds.top() >= px(8.),
            "{bounds:?} should stay inside the top margin"
        );
    }

    #[gpui_kit::test]
    fn the_mention_overlay_clamps_a_fallback_anchor_inside_the_window(cx: &mut TestAppContext) {
        let (_host, test_cx) = cx.add_window_view(|_, _| OverlayHost {
            anchor: ReferenceAnchor::at(point(px(390.), px(290.))),
        });
        test_cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        test_cx.simulate_resize(size(px(400.), px(300.)));
        test_cx.run_until_parked();
        test_cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let bounds = test_cx.update(|window, _| window.find("doc-mention-overlay-probe").bounds());
        assert!(
            (bounds.left() - px(192.)).abs() <= px(1.) && (bounds.top() - px(172.)).abs() <= px(1.),
            "{bounds:?} should clamp to the window margins"
        );
    }

    #[test]
    fn large_document_threshold_is_strictly_above_the_limit() {
        assert!(!is_large_document_bytes(
            LARGE_DOCUMENT_RICH_TEXT_LIMIT_BYTES
        ));
        assert!(is_large_document_bytes(
            LARGE_DOCUMENT_RICH_TEXT_LIMIT_BYTES + 1
        ));
    }

    #[gpui_kit::test]
    fn large_document_opens_in_plain_source_mode_without_rich_text_prepare(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::AppContext as _;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(directory.path().to_path_buf(), "Documents")
                        .with_creative_defaults(app::CreativeDefaults::default()),
                ),
            )
            .expect("project");
        let path = app::WorkspacePath::parse("docs/large.md").expect("document path");
        let large_text = format!("# Large\n\n{}", "Lorem ipsum dolor sit amet.\n".repeat(24_000));
        assert!(is_large_document_bytes(large_text.len()));
        runtime
            .block_on(handle.write_project_file(&path, &large_text, None))
            .expect("document");
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
            cx.new(|cx| super::AppState::new(handle.clone(), cx))
        });
        let (panel, window) = cx.add_window_view(|window, cx| {
            let prefs = cx.new(|cx| super::UiPreferences::new(handle.clone(), None, cx));
            super::DocumentPanel::open(path, state.clone(), prefs, window, cx)
        });
        let mut loaded = false;
        for _ in 0..200 {
            window.run_until_parked();
            if window.update(|_, cx| panel.read(cx).is_loaded()) {
                loaded = true;
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        }
        assert!(loaded, "large document never reported loaded");
        window.run_until_parked();
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(panel.mode, super::DocumentViewMode::Source);
            assert!(panel.editor.is_none());
            assert!(panel.source_active);
            assert!(panel.source_highlighter_plain);
            assert!(panel.is_loaded());
            let value = panel.source_editor.read(cx).value();
            let value: &str = value.as_ref();
            assert_eq!(value, large_text.as_str());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn switching_edited_large_document_to_rich_text_keeps_unsaved_changes(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::AppContext as _;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(directory.path().to_path_buf(), "Documents")
                        .with_creative_defaults(app::CreativeDefaults::default()),
                ),
            )
            .expect("project");
        let path = app::WorkspacePath::parse("docs/large-edit.md").expect("document path");
        let large_text = format!("# Large\n\n{}", "Lorem ipsum dolor sit amet.\n".repeat(24_000));
        runtime
            .block_on(handle.write_project_file(&path, &large_text, None))
            .expect("document");
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
            cx.new(|cx| super::AppState::new(handle.clone(), cx))
        });
        let (panel, window) = cx.add_window_view(|window, cx| {
            let prefs = cx.new(|cx| super::UiPreferences::new(handle.clone(), None, cx));
            super::DocumentPanel::open(path, state.clone(), prefs, window, cx)
        });
        let mut loaded = false;
        for _ in 0..200 {
            window.run_until_parked();
            if window.update(|_, cx| panel.read(cx).is_loaded()) {
                loaded = true;
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        }
        assert!(loaded, "large document never reported loaded");
        let edited_text = "# Edited\n\nEdited body.\n";
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                assert_eq!(panel.mode, super::DocumentViewMode::Source);
                assert!(panel.editor.is_none());
                panel.source_editor.update(cx, |state, cx| {
                    state.set_value(edited_text, window, cx);
                });
                panel.on_source_changed(cx);
                panel.autosave_task = None;
                assert!(panel.is_dirty());
                panel.set_mode(super::DocumentViewMode::RichText, window, cx);
                assert_eq!(panel.mode, super::DocumentViewMode::RichText);
                panel.set_mode(super::DocumentViewMode::Source, window, cx);
                assert_eq!(panel.mode, super::DocumentViewMode::Source);
                assert!(panel.editor.is_none());
                let value = panel.source_editor.read(cx).value();
                let value: &str = value.as_ref();
                assert_eq!(value, edited_text);
                panel.set_mode(super::DocumentViewMode::RichText, window, cx);
                assert_eq!(panel.mode, super::DocumentViewMode::RichText);
            });
        });
        let mut ready = false;
        for _ in 0..200 {
            window.run_until_parked();
            if window.update(|_, cx| panel.read(cx).editor.is_some()) {
                ready = true;
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        }
        assert!(ready, "edited large document rich-text editor never became ready");
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(panel.mode, super::DocumentViewMode::RichText);
            assert!(panel.error.is_none());
            assert!(panel.is_dirty());
            assert!(panel.saved_revision.is_none());
            assert!(!panel.saved_matches_initial);
            assert_eq!(panel.editor_text(cx), edited_text);
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn small_document_stays_in_rich_text_mode_until_switched_to_source(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::AppContext as _;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(directory.path().to_path_buf(), "Documents")
                        .with_creative_defaults(app::CreativeDefaults::default()),
                ),
            )
            .expect("project");
        let path = app::WorkspacePath::parse("docs/small.md").expect("document path");
        let small_text = "Small document.\n";
        runtime
            .block_on(handle.write_project_file(&path, small_text, None))
            .expect("document");
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                theme::ThemeRegistry::with_builtins()
                    .resolve(&theme::ThemePreference::default(), None),
                cx,
            );
            cx.new(|cx| super::AppState::new(handle.clone(), cx))
        });
        let (panel, window) = cx.add_window_view(|window, cx| {
            let prefs = cx.new(|cx| super::UiPreferences::new(handle.clone(), None, cx));
            super::DocumentPanel::open(path, state.clone(), prefs, window, cx)
        });
        let mut ready = false;
        for _ in 0..200 {
            window.run_until_parked();
            if window.update(|_, cx| panel.read(cx).editor.is_some()) {
                ready = true;
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        }
        assert!(ready, "small document rich-text editor never became ready");
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                assert_eq!(panel.mode, super::DocumentViewMode::RichText);
                assert!(!panel.source_active);
                assert!(!panel.source_highlighter_plain);
                panel.set_mode(super::DocumentViewMode::Source, window, cx);
                assert_eq!(panel.mode, super::DocumentViewMode::Source);
                let value = panel.source_editor.read(cx).value();
                let value: &str = value.as_ref();
                assert_eq!(value, small_text);
                assert!(!panel.source_highlighter_plain);
            });
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    fn open_test_panel<'a>(
        cx: &'a mut TestAppContext,
        runtime: &tokio::runtime::Runtime,
        handle: &app::AppHandle,
        directory: &Path,
        text: &str,
    ) -> (
        gpui_kit::Entity<super::DocumentPanel>,
        &'a mut gpui_kit::VisualTestContext,
    ) {
        use gpui_kit::AppContext as _;

        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(directory.to_path_buf(), "Documents")
                        .with_creative_defaults(app::CreativeDefaults::default()),
                ),
            )
            .expect("project");
        let path = app::WorkspacePath::parse("docs/notes.md").expect("document path");
        runtime
            .block_on(handle.write_project_file(&path, text, None))
            .expect("document");
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.new(|cx| super::AppState::new(handle.clone(), cx))
        });
        cx.add_window_view(|window, cx| {
            let prefs = cx.new(|cx| super::UiPreferences::new(handle.clone(), None, cx));
            super::DocumentPanel::open(path, state, prefs, window, cx)
        })
    }

    fn wait_for_panel(
        runtime: &tokio::runtime::Runtime,
        window: &mut gpui_kit::VisualTestContext,
        panel: &gpui_kit::Entity<super::DocumentPanel>,
        ready: impl Fn(&super::DocumentPanel, &gpui_kit::App) -> bool,
    ) {
        for _ in 0..200 {
            window.run_until_parked();
            if window.update(|_, cx| ready(panel.read(cx), cx)) {
                return;
            }
            runtime.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            });
        }
        panic!("document panel never reached the expected state");
    }

    #[gpui_kit::test]
    fn edited_source_opens_in_rich_text_asynchronously_and_survives_refusal(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        let (panel, window) =
            open_test_panel(cx, &runtime, &handle, directory.path(), "Small document.\n");
        wait_for_panel(&runtime, window, &panel, |panel, _| panel.editor.is_some());
        let switch_edited_source_to_rich_text =
            |window: &mut gpui_kit::VisualTestContext, text: &'static str| {
                window.update(|window, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.set_mode(super::DocumentViewMode::Source, window, cx);
                        panel.source_editor.update(cx, |state, cx| {
                            state.set_value(text, window, cx);
                        });
                        panel.on_source_changed(cx);
                        panel.autosave_task = None;
                        panel.set_mode(super::DocumentViewMode::RichText, window, cx);
                        assert_eq!(panel.mode, super::DocumentViewMode::RichText);
                        assert!(panel.editor.is_none());
                        assert!(panel.source_active);
                        assert!(panel.error.is_none());
                        assert!(panel.is_dirty());
                        assert_eq!(panel.editor_text(cx), text);
                    });
                });
            };

        let edited = "# Edited\n\nEdited body.\n";
        switch_edited_source_to_rich_text(window, edited);
        wait_for_panel(&runtime, window, &panel, |panel, _| panel.editor.is_some());
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert!(!panel.source_active);
            assert!(panel.is_dirty());
            assert_eq!(panel.editor_text(cx), edited);
        });

        let stale = "Stale prepare.\n";
        let newer = "Newer source edit.\n";
        switch_edited_source_to_rich_text(window, stale);
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.set_mode(super::DocumentViewMode::Source, window, cx);
                assert_eq!(panel.editor_text(cx), stale);
                panel.source_editor.update(cx, |state, cx| {
                    state.set_value(newer, window, cx);
                });
                panel.on_source_changed(cx);
                panel.autosave_task = None;
            });
        });
        window.run_until_parked();
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(panel.mode, super::DocumentViewMode::Source);
            assert!(panel.source_active);
            assert!(panel.editor.is_none());
            assert!(panel.is_dirty());
            assert_eq!(panel.editor_text(cx), newer);
        });

        let refused =
            "<table><tr><td><table><tr><td>x</td></tr></table></td></tr></table>\n";
        switch_edited_source_to_rich_text(window, refused);
        wait_for_panel(&runtime, window, &panel, |panel, _| panel.error.is_some());
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(
                panel.error.as_ref().map(|error| error.code().as_str()),
                Some("doc.unsupported")
            );
            assert_eq!(panel.mode, super::DocumentViewMode::Source);
            assert!(panel.source_active);
            assert!(panel.is_dirty());
            assert_eq!(panel.editor_text(cx), refused);
        });

        let repaired = "Repaired body.\n";
        switch_edited_source_to_rich_text(window, repaired);
        wait_for_panel(&runtime, window, &panel, |panel, _| panel.editor.is_some());
        window.update(|_, cx| {
            let panel = panel.read(cx);
            assert_eq!(panel.mode, super::DocumentViewMode::RichText);
            assert!(panel.error.is_none());
            assert_eq!(panel.editor_text(cx), repaired);
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn large_document_previews_in_the_background_and_reveals_in_source(
        cx: &mut TestAppContext,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        crate::state::runtime::install(runtime.handle().clone());
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        let text = format!(
            "# Large\n\n{}",
            "Lorem ipsum dolor sit amet.\n\n".repeat(20_000)
        );
        assert!(is_large_document_bytes(text.len()));
        let (panel, window) = open_test_panel(cx, &runtime, &handle, directory.path(), &text);
        wait_for_panel(&runtime, window, &panel, |panel, _| panel.is_loaded());
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.set_mode(super::DocumentViewMode::Preview, window, cx);
                assert!(panel.preview.read(cx).rendered_text().source().is_empty());
            });
        });
        wait_for_panel(&runtime, window, &panel, |panel, cx| {
            panel
                .preview
                .read(cx)
                .rendered_text()
                .source()
                .contains("Lorem ipsum")
        });
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.reveal_source_range(2..7, window, cx);
                assert_eq!(panel.mode, super::DocumentViewMode::Source);
                assert!(panel.editor.is_none());
                assert!(panel.pending_reveal.is_none());
                assert_eq!(
                    panel.source_editor.read(cx).selected_value().as_str(),
                    "Large"
                );
            });
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }
}
