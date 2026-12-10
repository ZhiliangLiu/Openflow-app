use std::ops::Range;
use std::time::Duration;

use gpui_kit::base::{Selectable as _, h_flex, v_flex};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Icon, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::icons::{Concept, concept};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::frame::{MediaFit, MediaFrame, MediaItem, MediaSource, MediaState};
use crate::design::toast::Toast;
use crate::design::{
    EmptyState, EmptyStateVariant, Field, HoldToConfirmButton, InlineAlert, ScrollRegion,
    StatusTone, Surface, SurfaceVariant, action_button, check_menu_item, icon_button, input_style,
    tab_style, textarea_style, typography,
};
use crate::state::{AppState, ErrorCenter};
use crate::workspace::semantic_library::EntityCategory;

const DESCRIPTION_DEBOUNCE: Duration = Duration::from_millis(300);
const THUMBNAIL_BUDGET: usize = 33_554_432;
const MEDIA_THUMBNAIL_WIDTH: f32 = 144.;
const MEDIA_THUMBNAIL_ASPECT: f32 = 1.4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticInspectorEvent {
    SendToAssistant { reference: String },
}

pub struct SemanticInspector {
    app_state: Entity<AppState>,
    selected: Option<String>,
    selected_variant: Option<String>,
    selected_media: Option<String>,
    name_input: Entity<InputState>,
    alias_input: Entity<InputState>,
    variant_name_input: Entity<InputState>,
    description_input: Entity<TextareaState>,
    rename_input: Entity<InputState>,
    thumbnails: Entity<ThumbnailCache>,
    last_saved_name: String,
    last_saved_aliases: Vec<String>,
    last_saved_description: String,
    last_saved_variant_name: String,
    snapshot_version: Option<u64>,
    description_timer: Option<Task<()>>,
    updating_inputs: bool,
    renaming: bool,
    rename_error: Option<SharedString>,
    error: Option<SharedString>,
    saving: bool,
    media_generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl SemanticInspector {
    pub fn new(app_state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("workspace.inspector.name").into_owned())
        });
        let alias_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.alias_placeholder").into_owned())
        });
        let variant_name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.variant_name").into_owned())
        });
        let description_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("workspace.inspector.description_placeholder").into_owned())
                .auto_grow(3, 8)
        });
        let rename_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("workspace.inspector.new_id_placeholder").into_owned())
        });
        let name_subscription = cx.subscribe_in(
            &name_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change | InputEvent::Focus => cx.notify(),
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.commit_name(window, cx),
            },
        );
        let alias_subscription = cx.subscribe_in(
            &alias_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.add_alias(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let variant_name_subscription = cx.subscribe_in(
            &variant_name_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    this.commit_variant_name(window, cx)
                }
                InputEvent::Change | InputEvent::Focus => cx.notify(),
            },
        );
        let description_subscription = cx.subscribe_in(
            &description_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    if !this.updating_inputs {
                        this.schedule_description_commit(window, cx);
                    }
                    cx.notify();
                }
                InputEvent::Blur => this.commit_description(window, cx),
                InputEvent::Focus | InputEvent::PressEnter { .. } => cx.notify(),
            },
        );
        let rename_subscription = cx.subscribe_in(
            &rename_input,
            window,
            |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.confirm_rename(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let state_subscription = cx.subscribe_in(
            &app_state,
            window,
            |this, _, event: &crate::state::AppStateEvent, window, cx| match event {
                crate::state::AppStateEvent::ProjectChanged => {
                    this.clear(window, cx);
                }
                crate::state::AppStateEvent::SnapshotReplaced => {
                    this.sync_from_snapshot(window, cx);
                }
                crate::state::AppStateEvent::ProjectsListChanged
                | crate::state::AppStateEvent::CanvasChanged { .. }
                | crate::state::AppStateEvent::CanvasSaveStateChanged { .. }
                | crate::state::AppStateEvent::DocumentChanged
                | crate::state::AppStateEvent::NodeRunBatchUpdated { .. }
                | crate::state::AppStateEvent::TasksUpdated
                | crate::state::AppStateEvent::PendingInteractionsUpdated
                | crate::state::AppStateEvent::ExternalChange { .. }
                | crate::state::AppStateEvent::CapabilitiesChanged
                | crate::state::AppStateEvent::LocalModelsChanged
                | crate::state::AppStateEvent::SettingsChanged
                | crate::state::AppStateEvent::UpdateChanged => {}
            },
        );
        let observed = cx.observe_in(&app_state, window, |this, _, window, cx| {
            let version = this.app_state.read(cx).semantic_snapshot_version();
            if version != this.snapshot_version {
                this.sync_from_snapshot(window, cx);
            }
        });
        let handle = app_state.read(cx).handle().clone();
        let thumbnails = cx.new(|_| ThumbnailCache::new(handle, THUMBNAIL_BUDGET));
        Self {
            app_state,
            selected: None,
            selected_variant: None,
            selected_media: None,
            name_input,
            alias_input,
            variant_name_input,
            description_input,
            rename_input,
            thumbnails,
            last_saved_name: String::new(),
            last_saved_aliases: Vec::new(),
            last_saved_description: String::new(),
            last_saved_variant_name: String::new(),
            snapshot_version: None,
            description_timer: None,
            updating_inputs: false,
            renaming: false,
            rename_error: None,
            error: None,
            saving: false,
            media_generation: 0,
            _subscriptions: vec![
                name_subscription,
                alias_subscription,
                variant_name_subscription,
                description_subscription,
                rename_subscription,
                state_subscription,
                observed,
            ],
        }
    }

    pub fn select(
        &mut self,
        address: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let address = address.into();
        let variant = self
            .app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| default_variant(snapshot, &address));
        self.selected = Some(address);
        self.selected_variant = variant;
        self.selected_media = None;
        self.error = None;
        self.renaming = false;
        self.rename_error = None;
        self.sync_from_snapshot(window, cx);
        cx.notify();
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = None;
        self.selected_variant = None;
        self.selected_media = None;
        self.last_saved_name.clear();
        self.last_saved_aliases.clear();
        self.last_saved_description.clear();
        self.last_saved_variant_name.clear();
        self.error = None;
        self.renaming = false;
        self.rename_error = None;
        self.name_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.alias_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.rename_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.set_description("", window, cx);
        cx.notify();
    }

    pub fn selected_address(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn focus_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name_input
            .update(cx, |input, cx| input.focus_handle(cx).focus(window, cx));
        cx.notify();
    }

    pub fn edit_name(
        &mut self,
        name: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name_input.update(cx, |input, cx| {
            input.set_value(name.into(), window, cx);
        });
        self.commit_name(window, cx);
    }

    pub fn add_alias_value(
        &mut self,
        alias: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.alias_input.update(cx, |input, cx| {
            input.set_value(alias.into(), window, cx);
        });
        self.add_alias(window, cx);
    }

    pub fn set_category_value(
        &mut self,
        category: EntityCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_category(category, window, cx);
    }

    pub fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        self.renaming = true;
        self.rename_error = None;
        self.rename_input.update(cx, |input, cx| {
            input.set_value(row.root().as_str().to_owned(), window, cx);
        });
        cx.notify();
        self.rename_input
            .update(cx, |input, cx| input.focus_handle(cx).focus(window, cx));
    }

    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = false;
        self.rename_error = None;
        cx.notify();
    }

    pub fn rename_to(&mut self, new_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = true;
        self.rename_input.update(cx, |input, cx| {
            input.set_value(new_id.to_owned(), window, cx);
        });
        self.confirm_rename(window, cx);
    }

    pub fn edit_variant_name(
        &mut self,
        name: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.variant_name_input.update(cx, |input, cx| {
            input.set_value(name.into(), window, cx);
        });
        self.commit_variant_name(window, cx);
    }

    pub fn edit_description(
        &mut self,
        description: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_description(&description.into(), window, cx);
        self.commit_description(window, cx);
    }

    pub fn last_error(&self) -> Option<&SharedString> {
        self.error.as_ref().or(self.rename_error.as_ref())
    }

    pub fn reference_count_for_selected(&self, cx: &App) -> usize {
        let Some(address) = self.selected.as_deref() else {
            return 0;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot() else {
            return 0;
        };
        reference_count(snapshot, address)
    }

    pub fn send_to_assistant(&mut self, cx: &mut Context<Self>) {
        let Some(address) = self.selected.clone() else {
            return;
        };
        cx.emit(SemanticInspectorEvent::SendToAssistant {
            reference: format!("@{{{address}}}"),
        });
    }

    pub fn restore_media(
        &mut self,
        media_id: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let media_id = media_id.to_owned();
        let path = path.to_owned();
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let page = handle
                    .project_trash(app::TrashQuery::new())?
                    .result()
                    .await?;
                let entry = page
                    .entries()
                    .iter()
                    .find(|entry| entry.original_path().as_str() == path)
                    .ok_or_else(|| {
                        app::AppError::new(app::ErrorCode::from_static("app.media_purged"))
                    })?;
                handle.restore_trashed_media(entry.id().clone()).await
            }
            .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.media_generation = inspector.media_generation.wrapping_add(1);
                        inspector.error = None;
                    }
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector restore update failed");
            }
        })
        .detach();
        if let Some(media) = self.selected_media.as_deref()
            && media == media_id
        {
            cx.notify();
        }
    }

    pub fn replace_media(&mut self, media_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some((range, expected)) = media_source_attribute(&source, media_id) else {
            self.error = Some(t!("workspace.inspector.media_source_unavailable").into());
            cx.notify();
            return;
        };
        let file = row.file().to_owned();
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let handle = self.app_state.read(cx).handle().clone();
        let media_id = media_id.to_owned();
        let variant = self.selected_variant.clone().unwrap_or_default();
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let Some(path) = handle.select_file().await? else {
                    return Ok(None);
                };
                let attachment = handle.import_attachment(path).await?;
                let attachment_path = app::WorkspacePath::parse(attachment.path())?;
                let bytes = handle.read_project_file(&attachment_path).await?;
                let attachment_revision = app::FileRevision::from_bytes(&bytes);
                let extension = attachment
                    .path()
                    .rsplit_once('.')
                    .map(|(_, extension)| extension.to_owned())
                    .unwrap_or_else(|| "png".to_owned());
                let target = app::WorkspacePath::parse(&format!(
                    "media/imports/{}-{}-{}.{extension}",
                    row.root().as_str(),
                    variant,
                    media_id
                ))?;
                let epoch = handle.project_epoch()?;
                let path = app::WorkspacePath::parse(&file)?;
                let transaction = app::ProjectTransaction::new(epoch)
                    .with_patch(app::ProjectPatch::move_file(
                        attachment_path,
                        target.clone(),
                        attachment_revision,
                    ))
                    .with_patch(app::ProjectPatch::text(
                        path,
                        revision,
                        range,
                        expected,
                        escape_xml_attribute(target.as_str()),
                    ));
                handle
                    .commit_project_edit(transaction, Default::default())
                    .await?;
                Ok(Some(()))
            }
            .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(Some(())) => {
                        inspector.media_generation = inspector.media_generation.wrapping_add(1);
                        inspector.error = None;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector replace update failed");
            }
        })
        .detach();
    }

    fn sync_from_snapshot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        self.snapshot_version = snapshot.as_ref().map(|snapshot| snapshot.version());
        let Some(address) = self.selected.clone() else {
            return;
        };
        let Some(snapshot) = snapshot else {
            return;
        };
        let Some(row) = snapshot.row(&address) else {
            return;
        };
        let name = row.display_name().to_owned();
        let aliases = row.aliases().to_vec();
        let variant = self
            .selected_variant
            .clone()
            .filter(|variant| variant_exists(&snapshot, &address, variant))
            .or_else(|| default_variant(&snapshot, &address));
        self.selected_variant = variant.clone();
        let focused = self.name_input.read(cx).focus_handle(cx).is_focused(window);
        if !focused && self.name_input.read(cx).value() != name {
            self.name_input.update(cx, |input, cx| {
                input.set_value(name.clone(), window, cx);
            });
        }
        self.last_saved_name = name;
        self.last_saved_aliases = aliases;
        self.sync_variant_inputs(&snapshot, &address, variant.as_deref(), window, cx);
        cx.notify();
    }

    fn sync_variant_inputs(
        &mut self,
        snapshot: &app::SemanticSnapshot,
        address: &str,
        variant: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let variant_name = variant
            .and_then(|variant| {
                variants(snapshot, address)
                    .into_iter()
                    .find(|(id, _)| id == variant)
                    .map(|(_, name)| name)
            })
            .unwrap_or_default();
        let description = variant
            .and_then(|variant| variant_description(snapshot, address, variant))
            .unwrap_or_default();
        let variant_focused = self
            .variant_name_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if !variant_focused && self.variant_name_input.read(cx).value() != variant_name {
            self.variant_name_input.update(cx, |input, cx| {
                input.set_value(variant_name.clone(), window, cx);
            });
        }
        let description_focused = self
            .description_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if !description_focused && self.description_input.read(cx).value().as_ref() != description {
            self.set_description(&description, window, cx);
        }
        self.last_saved_variant_name = variant_name;
        self.last_saved_description = description;
    }

    fn set_description(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.updating_inputs = true;
        self.description_input.update(cx, |input, cx| {
            input.set_value(value.to_owned(), window, cx);
        });
        self.updating_inputs = false;
    }

    fn selected_row(&self, cx: &App) -> Option<app::SymbolRow> {
        let address = self.selected.as_deref()?;
        self.app_state
            .read(cx)
            .semantic_snapshot()
            .and_then(|snapshot| snapshot.row(address).cloned())
    }

    fn commit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.selected.is_none() {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let name = self.name_input.read(cx).value().trim().to_owned();
        if name == self.last_saved_name {
            return;
        }
        if let Some(message) = validate_name(&name) {
            self.error = Some(SharedString::from(t!(message).into_owned()));
            cx.notify();
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.error = Some(t!("workspace.inspector.diagnostic_source_unavailable").into());
            cx.notify();
            return;
        };
        let Some(range) = entity_name_value_range(&source) else {
            self.error = Some(t!("workspace.inspector.diagnostic_name_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let replacement = escape_xml_attribute(&name);
        let outcome = PatchOutcome::Name {
            name: name.clone(),
            aliases: self.last_saved_aliases.clone(),
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            outcome,
            window,
            cx,
        );
    }

    fn add_alias(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || self.selected.is_none() {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let alias = self.alias_input.read(cx).value().trim().to_owned();
        if let Some(message) = validate_alias(&self.last_saved_aliases, &alias) {
            self.error = Some(SharedString::from(t!(message).into_owned()));
            cx.notify();
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            self.error = Some(t!("workspace.inspector.diagnostic_source_unavailable").into());
            cx.notify();
            return;
        };
        let mut aliases = self.last_saved_aliases.clone();
        aliases.push(alias);
        let Some((range, replacement)) = alias_replacement(&source, &aliases) else {
            self.error = Some(t!("workspace.inspector.diagnostic_alias_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let outcome = PatchOutcome::Aliases {
            name: self.last_saved_name.clone(),
            aliases,
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            outcome,
            window,
            cx,
        );
        self.alias_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
    }

    fn remove_alias(&mut self, alias: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let aliases = self
            .last_saved_aliases
            .iter()
            .filter(|existing| existing.as_str() != alias)
            .cloned()
            .collect::<Vec<_>>();
        let Some((range, replacement)) = alias_replacement(&source, &aliases) else {
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let outcome = PatchOutcome::Aliases {
            name: self.last_saved_name.clone(),
            aliases,
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            outcome,
            window,
            cx,
        );
    }

    fn commit_category(
        &mut self,
        category: EntityCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some(range) = entity_attribute_value_range(&source, "kind") else {
            self.error = Some(t!("workspace.inspector.category_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            escape_xml_attribute(category.as_str()),
            PatchOutcome::None,
            window,
            cx,
        );
    }

    fn commit_variant_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(variant) = self.selected_variant.clone() else {
            return;
        };
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let name = self.variant_name_input.read(cx).value().trim().to_owned();
        if name == self.last_saved_variant_name {
            return;
        }
        if let Some(message) = validate_name(&name) {
            self.error = Some(SharedString::from(t!(message).into_owned()));
            cx.notify();
            return;
        }
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some((range, expected)) = variant_name_attribute(&source, &variant) else {
            self.error = Some(t!("workspace.inspector.variant_unavailable").into());
            cx.notify();
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            escape_xml_attribute(&name),
            PatchOutcome::VariantName { name },
            window,
            cx,
        );
    }

    fn schedule_description_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.description_timer = None;
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(DESCRIPTION_DEBOUNCE).await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.commit_description(window, cx);
            }) {
                logging::warn!(reason = ?error, "inspector description timer update failed");
            }
        });
        self.description_timer = Some(task);
    }

    fn commit_description(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(variant) = self.selected_variant.clone() else {
            return;
        };
        if self.description_input.read(cx).value().to_string().trim()
            == self.last_saved_description.trim()
        {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let description = self
            .description_input
            .read(cx)
            .value()
            .to_string()
            .trim()
            .to_owned();
        let Some((range, replacement)) = description_replacement(&source, &variant, &description)
        else {
            self.error = Some(t!("workspace.inspector.variant_unavailable").into());
            cx.notify();
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        self.commit_patch(
            row.file(),
            range,
            expected,
            replacement,
            PatchOutcome::Description {
                description: description.clone(),
            },
            window,
            cx,
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The inspector commits one text patch with the state it updates."
    )]
    fn commit_patch(
        &mut self,
        file: &str,
        range: Range<usize>,
        expected: String,
        replacement: String,
        outcome: PatchOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = match app::WorkspacePath::parse(file) {
            Ok(path) => path,
            Err(error) => {
                ErrorCenter::report("workspace.inspector", error.into(), cx);
                return;
            }
        };
        let Ok(epoch) = handle.project_epoch() else {
            self.error = Some(t!("workspace.inspector.diagnostic_project_unavailable").into());
            cx.notify();
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(file) else {
            return;
        };
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let transaction = app::ProjectTransaction::new(epoch).with_patch(app::ProjectPatch::text(
            path,
            revision,
            range,
            expected,
            replacement,
        ));
        self.saving = true;
        self.error = None;
        window.refresh();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .commit_project_edit(transaction, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(_) => inspector.apply_outcome(outcome),
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector update failed");
            }
        })
        .detach();
    }

    fn apply_outcome(&mut self, outcome: PatchOutcome) {
        match outcome {
            PatchOutcome::Name { name, aliases } => {
                self.last_saved_name = name;
                self.last_saved_aliases = aliases;
            }
            PatchOutcome::Aliases { name, aliases } => {
                self.last_saved_name = name;
                self.last_saved_aliases = aliases;
            }
            PatchOutcome::VariantName { name } => {
                self.last_saved_variant_name = name;
            }
            PatchOutcome::Description { description } => {
                self.last_saved_description = description;
            }
            PatchOutcome::None => {}
        }
    }

    fn select_variant(&mut self, variant: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_variant.as_deref() != Some(variant.as_str()) {
            self.selected_variant = Some(variant);
            self.selected_media = None;
            let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
            let selected_variant = self.selected_variant.clone();
            if let (Some(snapshot), Some(address)) = (snapshot, self.selected.clone()) {
                self.sync_variant_inputs(
                    &snapshot,
                    &address,
                    selected_variant.as_deref(),
                    window,
                    cx,
                );
            }
            cx.notify();
        }
    }

    fn confirm_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || !self.renaming {
            return;
        }
        let Some(address) = self.selected.clone() else {
            return;
        };
        let value = self.rename_input.read(cx).value().trim().to_owned();
        let new_id = match app::SymbolId::parse(&value) {
            Ok(id) => id,
            Err(_) => {
                self.rename_error = Some(t!("workspace.inspector.invalid_id").into());
                cx.notify();
                return;
            }
        };
        if new_id.as_str() == address {
            self.renaming = false;
            cx.notify();
            return;
        }
        let Ok(target) = app::Target::parse(&address) else {
            self.rename_error = Some(t!("workspace.inspector.missing").into());
            cx.notify();
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let from = app::RenameSubject::Reference(target);
        let renamed_to = new_id.as_str().to_owned();
        self.saving = true;
        self.rename_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle.rename_symbol(from, new_id, Default::default()).await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.renaming = false;
                        inspector.rename_error = None;
                        inspector.selected = Some(renamed_to.clone());
                        inspector.selected_variant = None;
                    }
                    Err(error) => {
                        inspector.rename_error =
                            Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector rename update failed");
            }
        })
        .detach();
    }

    fn delete_variant(&mut self, variant: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || variant == "default" {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Some(range) = variant_element_range(&source, &variant) else {
            return;
        };
        let Some(expected) = source.get(range.clone()).map(str::to_owned) else {
            return;
        };
        let outcome = PatchOutcome::None;
        self.commit_patch(
            row.file(),
            range,
            expected,
            String::new(),
            outcome,
            window,
            cx,
        );
        self.selected_variant = None;
    }

    fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(row) = self.selected_row(cx) else {
            return;
        };
        let Some(snapshot) = self.app_state.read(cx).semantic_snapshot().cloned() else {
            return;
        };
        let Some(source) = snapshot.text(row.file()).map(str::to_owned) else {
            return;
        };
        let Ok(path) = app::WorkspacePath::parse(row.file()) else {
            return;
        };
        let Ok(epoch) = self.app_state.read(cx).handle().project_epoch() else {
            return;
        };
        let revision = app::FileRevision::from_bytes(source.as_bytes());
        let transaction = app::ProjectTransaction::new(epoch)
            .with_patch(app::ProjectPatch::delete(path, revision));
        let handle = self.app_state.read(cx).handle().clone();
        let name = row.display_name().to_owned();
        self.saving = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = handle
                .commit_project_edit(transaction, Default::default())
                .await;
            if let Err(error) = this.update_in(cx, |inspector, window, cx| {
                inspector.saving = false;
                match result {
                    Ok(_) => {
                        inspector.selected = None;
                        inspector.selected_variant = None;
                        inspector.selected_media = None;
                        let undo_handle = handle.clone();
                        Toast::success(t!("workspace.inspector.deleted", name = name.clone()))
                            .action(t!("workspace.inspector.undo"), move |_, cx| {
                                let handle = undo_handle.clone();
                                cx.spawn(async move |_cx| {
                                    if let Err(error) = handle.undo_project().await {
                                        logging::warn!(reason = ?error, "inspector undo failed");
                                    }
                                })
                                .detach();
                            })
                            .push(window, cx);
                    }
                    Err(error) => {
                        inspector.error = Some(crate::i18n::localize_error(&error).message.into());
                    }
                }
                window.refresh();
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "inspector delete update failed");
            }
        })
        .detach();
    }
}

enum PatchOutcome {
    Name { name: String, aliases: Vec<String> },
    Aliases { name: String, aliases: Vec<String> },
    VariantName { name: String },
    Description { description: String },
    None,
}

fn entity_kind_label(row: &app::SymbolRow) -> SharedString {
    match row.category() {
        app::SymbolCategory::Entity => {
            EntityCategory::from_kind(row.entity_kind().map(|kind| kind.as_str())).label()
        }
        app::SymbolCategory::GenerationNode => t!("workspace.library.kind.generation_node").into(),
        app::SymbolCategory::Document => t!("workspace.library.kind.document").into(),
        app::SymbolCategory::Project
        | app::SymbolCategory::Variant
        | app::SymbolCategory::Media
        | app::SymbolCategory::Section
        | app::SymbolCategory::TimeMarker => t!("workspace.inspector.kind.other").into(),
        _ => t!("workspace.inspector.kind.other").into(),
    }
}

fn default_variant(snapshot: &app::SemanticSnapshot, address: &str) -> Option<String> {
    variants(snapshot, address)
        .into_iter()
        .next()
        .map(|(variant, _)| variant)
}

fn variant_exists(snapshot: &app::SemanticSnapshot, address: &str, variant: &str) -> bool {
    variants(snapshot, address)
        .iter()
        .any(|(id, _)| id == variant)
}

fn variants(snapshot: &app::SemanticSnapshot, address: &str) -> Vec<(String, String)> {
    let Some(root) = snapshot.row(address) else {
        return Vec::new();
    };
    let mut variants = snapshot
        .core()
        .symbols()
        .filter(|row| row.category() == app::SymbolCategory::Variant && row.root() == root.root())
        .filter_map(|row| {
            row.members().first().map(|variant| {
                (
                    variant.as_str().to_owned(),
                    row.display_name().to_owned(),
                    row.definition().start,
                )
            })
        })
        .collect::<Vec<_>>();
    variants.sort_by(|left, right| {
        (left.0 != "default")
            .cmp(&(right.0 != "default"))
            .then_with(|| left.2.cmp(&right.2))
    });
    variants
        .into_iter()
        .map(|(id, name, _)| (id, name))
        .collect()
}

fn variant_description(
    snapshot: &app::SemanticSnapshot,
    address: &str,
    variant: &str,
) -> Option<String> {
    let root = snapshot.row(address)?;
    snapshot
        .core()
        .symbols()
        .find(|row| {
            row.category() == app::SymbolCategory::Variant
                && row.root() == root.root()
                && row
                    .members()
                    .first()
                    .is_some_and(|id| id.as_str() == variant)
        })
        .and_then(|row| {
            row.description()
                .or_else(|| row.summary())
                .map(str::to_owned)
        })
}

struct MediaEntry {
    id: String,
    name: String,
    source: String,
}

fn media_rows(snapshot: &app::SemanticSnapshot, address: &str, variant: &str) -> Vec<MediaEntry> {
    let Some(root) = snapshot.row(address) else {
        return Vec::new();
    };
    let mut rows = snapshot
        .core()
        .symbols()
        .filter(|row| row.category() == app::SymbolCategory::Media && row.root() == root.root())
        .filter(|row| {
            row.members()
                .first()
                .is_some_and(|id| id.as_str() == variant)
        })
        .filter_map(|row| {
            let source = row.media_source()?.to_owned();
            let id = row
                .members()
                .get(1)
                .map(|id| id.as_str().to_owned())
                .unwrap_or_default();
            Some((
                row.definition().start,
                MediaEntry {
                    name: row.display_name().to_owned(),
                    id,
                    source,
                },
            ))
        })
        .collect::<Vec<_>>();
    rows.sort_by_key(|(position, _)| *position);
    rows.into_iter().map(|(_, row)| row).collect()
}

fn reference_count(snapshot: &app::SemanticSnapshot, address: &str) -> usize {
    app::Target::parse(address)
        .map(|target| snapshot.references(&target).len())
        .unwrap_or_default()
}

impl gpui_kit::EventEmitter<SemanticInspectorEvent> for SemanticInspector {}

impl Render for SemanticInspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let snapshot = self.app_state.read(cx).semantic_snapshot().cloned();
        let Some(snapshot) = snapshot else {
            return no_selection(cx);
        };
        let Some(address) = self.selected.clone() else {
            return no_selection(cx);
        };
        let Some(row) = snapshot.row(&address).cloned() else {
            return v_flex()
                .id("semantic-inspector")
                .test_support()
                .size_full()
                .p(theme.style.space.panel_padding)
                .child(
                    InlineAlert::new(
                        "semantic-inspector-missing",
                        t!("workspace.inspector.missing"),
                    )
                    .tone(StatusTone::Warning)
                    .detail(address),
                )
                .into_any_element();
        };
        let variants = variants(&snapshot, &address);
        let selected_variant = self
            .selected_variant
            .clone()
            .filter(|variant| variants.iter().any(|(id, _)| id == variant))
            .or_else(|| variants.first().map(|(id, _)| id.clone()));
        let selected_variant_name = variants
            .iter()
            .find(|(id, _)| Some(id) == selected_variant.as_ref())
            .map(|(_, name)| name.clone());
        let media = selected_variant
            .as_deref()
            .map(|variant| media_rows(&snapshot, &address, variant))
            .unwrap_or_default();
        let diagnostics = snapshot.diagnostics(row.file());
        let references = reference_count(&snapshot, &address);
        let alias_chips = self
            .last_saved_aliases
            .iter()
            .map(|alias| {
                let alias_name = alias.clone();
                let remove = alias.clone();
                h_flex()
                    .items_center()
                    .gap_1()
                    .rounded(theme.style.radius.sm)
                    .bg(theme.colors.surface.sunken)
                    .px_2()
                    .py_1()
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(alias_name),
                    )
                    .child(
                        icon_button(
                            format!("semantic-alias-remove-{alias}"),
                            Icon::new(concept(Concept::Close)),
                            t!("workspace.inspector.remove_alias", name = alias),
                            !self.saving,
                            cx,
                        )
                        .xsmall()
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.remove_alias(&remove, window, cx);
                            },
                        )),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let variant_tabs = {
            let selected_index = selected_variant
                .as_deref()
                .and_then(|selected| variants.iter().position(|(id, _)| id == selected))
                .unwrap_or_default();
            let variants_for_click = variants.clone();
            let tabs = variants
                .iter()
                .map(|(id, name)| {
                    let label = if id == "default" {
                        t!("workspace.inspector.base_variant", name = name).into_owned()
                    } else {
                        name.clone()
                    };
                    tab_style(Tab::new(), Size::XSmall, true, cx).label(label)
                })
                .collect::<Vec<_>>();
            TabBar::new("semantic-inspector-variants")
                .underline()
                .with_size(Size::XSmall)
                .selected_index(selected_index)
                .children(tabs)
                .on_click(cx.listener(move |this, index: &usize, window, cx| {
                    if let Some((id, _)) = variants_for_click.get(*index) {
                        this.select_variant(id.clone(), window, cx);
                    }
                }))
                .into_any_element()
        };
        let category = entity_kind_label(&row);
        let is_entity = row.category() == app::SymbolCategory::Entity;
        let category_editor = if is_entity {
            let category_value =
                EntityCategory::from_kind(row.entity_kind().map(|kind| kind.as_str()));
            action_button("semantic-inspector-category", !self.saving, cx)
                .xsmall()
                .outline()
                .dropdown_caret(true)
                .label(category)
                .dropdown_menu({
                    let panel = cx.entity().downgrade();
                    move |menu, _, cx| {
                        EntityCategory::all().into_iter().fold(menu, |menu, kind| {
                            let panel = panel.clone();
                            menu.item(
                                check_menu_item(kind.label(), kind == category_value, None, cx)
                                    .on_click(move |_, window, cx| {
                                        if let Some(panel) = panel.upgrade() {
                                            panel.update(cx, |inspector, cx| {
                                                inspector.set_category_value(kind, window, cx);
                                            });
                                        }
                                    }),
                            )
                        })
                    }
                })
                .into_any_element()
        } else {
            typography(div(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.secondary)
                .child(category)
                .into_any_element()
        };
        let selected_media = self.selected_media.clone();
        let media_cards = media
            .iter()
            .enumerate()
            .map(|(index, media)| self.media_card(media, index, &selected_media, window, cx))
            .collect::<Vec<_>>();
        let media_list = if media_cards.is_empty() {
            typography(div(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(t!("workspace.inspector.no_media"))
                .into_any_element()
        } else {
            div()
                .grid()
                .grid_cols(2)
                .w_full()
                .gap_2()
                .children(media_cards)
                .into_any_element()
        };
        let diagnostics_view = h_flex()
            .w_full()
            .flex_col()
            .gap_1()
            .children(diagnostics.iter().map(|diagnostic| {
                let detail = diagnostic
                    .expected()
                    .map(str::to_owned)
                    .or_else(|| diagnostic.field().map(str::to_owned));
                InlineAlert::new(
                    SharedString::from(format!(
                        "semantic-inspector-diagnostic-{}-{}",
                        diagnostic.code().as_str(),
                        diagnostic.range().start
                    )),
                    t!(
                        "workspace.inspector.diagnostic",
                        code = diagnostic.code().as_str()
                    ),
                )
                .tone(if diagnostic.has_error() {
                    StatusTone::Danger
                } else {
                    StatusTone::Warning
                })
                .when_some(detail, |alert, detail| alert.detail(detail))
                .into_any_element()
            }))
            .into_any_element();
        let variant_name = selected_variant_name.unwrap_or_default();
        let has_variant = selected_variant.is_some();
        let selected_variant_value = selected_variant.clone().unwrap_or_default();
        let is_base_variant = selected_variant_value == "default";
        let variant_delete = (!is_base_variant && has_variant).then(|| {
            let variant = selected_variant_value.clone();
            let panel = cx.entity().downgrade();
            HoldToConfirmButton::new(
                "semantic-inspector-delete-variant",
                t!(
                    "workspace.inspector.delete_variant",
                    name = variant_name.clone()
                ),
            )
            .on_confirm(move |window, cx| {
                if let Some(panel) = panel.upgrade() {
                    let variant = variant.clone();
                    panel.update(cx, |inspector, cx| {
                        inspector.delete_variant(variant, window, cx);
                    });
                }
            })
            .xsmall()
            .into_any_element()
        });
        let id_row = if self.renaming {
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1()
                .child(input_style(
                    Input::new(&self.rename_input)
                        .w_full()
                        .aria_label(t!("workspace.inspector.new_id").into_owned()),
                    size,
                    !self.saving,
                    self.rename_input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window),
                    false,
                    cx,
                ))
                .child(
                    typography(div(), TypographyRole::Caption, Size::Small, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!(
                            "workspace.inspector.rename_preview",
                            count = references,
                            file = row.file()
                        )),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            action_button("semantic-inspector-rename-confirm", !self.saving, cx)
                                .xsmall()
                                .label(t!("workspace.inspector.rename_confirm"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.confirm_rename(window, cx);
                                })),
                        )
                        .child(
                            action_button("semantic-inspector-rename-cancel", !self.saving, cx)
                                .xsmall()
                                .outline()
                                .label(t!("workspace.inspector.rename_cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.cancel_rename(cx);
                                })),
                        ),
                )
                .when_some(self.rename_error.clone(), |panel, error| {
                    panel.child(
                        typography(div(), TypographyRole::Caption, Size::Small, cx)
                            .text_color(theme.colors.status.danger)
                            .child(error),
                    )
                })
                .into_any_element()
        } else {
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    typography(
                        div().flex_1().min_w_0().truncate(),
                        TypographyRole::Code,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(row.root().as_str().to_owned()),
                )
                .child(
                    action_button("semantic-inspector-rename", !self.saving, cx)
                        .xsmall()
                        .outline()
                        .label(t!("workspace.inspector.rename_id"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.begin_rename(window, cx);
                        })),
                )
                .into_any_element()
        };
        let media_interests = media
            .iter()
            .filter_map(|media| self.media_request(media, window))
            .collect::<Vec<_>>();
        let interest_cache = self.thumbnails.clone();
        let inspector = v_flex()
            .on_children_prepainted(move |_, window, cx| {
                interest_cache.update(cx, |cache, cx| {
                    cache.replace_interest(media_interests.clone(), Vec::new(), window, cx);
                });
            })
            .w_full()
            .min_w_0()
            .gap(theme.style.space.section_gap)
            .child(
                Field::new(t!("workspace.inspector.name")).child(input_style(
                    Input::new(&self.name_input)
                        .w_full()
                        .aria_label(t!("workspace.inspector.name").into_owned()),
                    size,
                    !self.saving,
                    self.name_input.read(cx).focus_handle(cx).is_focused(window),
                    false,
                    cx,
                )),
            )
            .child(
                Field::new(t!("workspace.inspector.id"))
                    .description(t!("workspace.inspector.id_hint"))
                    .child(
                        v_flex().w_full().min_w_0().gap_1().child(id_row).child(
                            typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                                .text_color(theme.colors.text.muted)
                                .child(t!(
                                    "workspace.inspector.project_id",
                                    id = snapshot.project_id()
                                )),
                        ),
                    ),
            )
            .child(Field::new(t!("workspace.inspector.category")).child(category_editor))
            .child(
                Field::new(t!("workspace.inspector.aliases"))
                    .description(t!("workspace.inspector.aliases_hint"))
                    .child(
                        v_flex()
                            .w_full()
                            .gap_1()
                            .child(h_flex().flex_wrap().gap_1().children(alias_chips))
                            .child(input_style(
                                Input::new(&self.alias_input)
                                    .w_full()
                                    .aria_label(t!("workspace.inspector.add_alias").into_owned()),
                                size,
                                !self.saving,
                                self.alias_input
                                    .read(cx)
                                    .focus_handle(cx)
                                    .is_focused(window),
                                false,
                                cx,
                            )),
                    ),
            )
            .when(has_variant, |panel| {
                panel
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(variant_tabs)
                            .child(
                                typography(div().truncate(), TypographyRole::Caption, size, cx)
                                    .text_color(theme.colors.text.muted)
                                    .child(t!(
                                        "workspace.inspector.variant_id",
                                        id = selected_variant_value.clone()
                                    )),
                            ),
                    )
                    .child(
                        Field::new(t!("workspace.inspector.variant_name"))
                            .description(t!("workspace.inspector.variant_name_hint"))
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div().flex_1().min_w_0().child(input_style(
                                            Input::new(&self.variant_name_input)
                                                .w_full()
                                                .aria_label(
                                                    t!("workspace.inspector.variant_name")
                                                        .into_owned(),
                                                ),
                                            size,
                                            !self.saving,
                                            self.variant_name_input
                                                .read(cx)
                                                .focus_handle(cx)
                                                .is_focused(window),
                                            false,
                                            cx,
                                        )),
                                    )
                                    .when_some(variant_delete, |row, delete| row.child(delete)),
                            ),
                    )
                    .child(
                        Field::new(t!("workspace.inspector.description")).child(textarea_style(
                            Textarea::new(&self.description_input).w_full(),
                            !self.saving,
                            self.description_input
                                .read(cx)
                                .focus_handle(cx)
                                .is_focused(window),
                            false,
                            cx,
                        )),
                    )
            })
            .child(Field::new(t!("workspace.inspector.media")).child(media_list))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        typography(div(), TypographyRole::Caption, size, cx)
                            .text_color(theme.colors.text.secondary)
                            .child(t!(
                                "workspace.inspector.reference_count",
                                count = references
                            )),
                    )
                    .child(
                        action_button("semantic-inspector-send-assistant", true, cx)
                            .xsmall()
                            .outline()
                            .label(t!("workspace.inspector.send_to_assistant"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.send_to_assistant(cx);
                            })),
                    ),
            )
            .when(!diagnostics.is_empty(), |panel| {
                panel.child(
                    Field::new(t!("workspace.inspector.diagnostics")).child(diagnostics_view),
                )
            })
            .when_some(self.error.clone(), |panel, error| {
                panel.child(
                    InlineAlert::new("semantic-inspector-error", error).tone(StatusTone::Danger),
                )
            })
            .when(self.saving, |panel| {
                panel.child(
                    typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.muted)
                        .child(t!("workspace.inspector.saving")),
                )
            })
            .child({
                let panel = cx.entity().downgrade();
                let name = row.display_name().to_owned();
                HoldToConfirmButton::new(
                    "semantic-inspector-delete",
                    t!(
                        "workspace.inspector.delete_object",
                        name = name,
                        count = references
                    ),
                )
                .on_confirm(move |window, cx| {
                    if let Some(panel) = panel.upgrade() {
                        panel.update(cx, |inspector, cx| {
                            inspector.delete_selected(window, cx);
                        });
                    }
                })
                .xsmall()
                .into_any_element()
            });
        ScrollRegion::new("semantic-inspector-scroll")
            .child(
                v_flex()
                    .id("semantic-inspector")
                    .test_support()
                    .w_full()
                    .min_w_0()
                    .p(theme.style.space.panel_padding)
                    .child(inspector),
            )
            .into_any_element()
    }
}

impl SemanticInspector {
    fn media_request(&self, media: &MediaEntry, window: &Window) -> Option<ThumbnailRequest> {
        let path = app::WorkspacePath::parse(&media.source).ok()?;
        Some(ThumbnailRequest::new(
            MediaItem::new(
                SharedString::from(format!("semantic-inspector-media-{}", media.id)),
                media.name.clone(),
                image_asset_type(&media.source),
                MediaSource::ProjectFile(path),
            )
            .revision(self.media_generation),
            gpui_kit::Size {
                width: px(MEDIA_THUMBNAIL_WIDTH),
                height: px(MEDIA_THUMBNAIL_WIDTH / MEDIA_THUMBNAIL_ASPECT),
            },
            window.scale_factor(),
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        ))
    }

    fn media_card(
        &self,
        media: &MediaEntry,
        index: usize,
        selected_media: &Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let source = app::WorkspacePath::parse(&media.source).ok();
        let request = self.media_request(media, window);
        let presentation = request
            .as_ref()
            .map(|request| self.thumbnails.read(cx).presentation(request));
        let missing = presentation
            .as_ref()
            .map(|presentation| presentation.state() == &MediaState::Missing)
            .unwrap_or(false);
        let selected = selected_media.as_deref() == Some(media.id.as_str());
        let media_id = media.id.clone();
        let panel = cx.entity();
        let preview = match source {
            Some(path) => MediaFrame::new(
                SharedString::from(format!("semantic-inspector-frame-{}", media.id)),
                MediaSource::ProjectFile(path),
            )
            .asset_type(image_asset_type(&media.source))
            .fit(MediaFit::Cover)
            .aspect(Some(MEDIA_THUMBNAIL_ASPECT))
            .when_some(presentation, |frame, presentation| {
                frame.presentation(presentation)
            })
            .into_any_element(),
            None => div()
                .w_full()
                .aspect_ratio(MEDIA_THUMBNAIL_ASPECT)
                .rounded(theme.style.radius.md)
                .bg(theme.colors.surface.sunken)
                .into_any_element(),
        };
        let restore = missing.then(|| {
            let panel = panel.clone();
            let media_id = media_id.clone();
            let path = media.source.clone();
            action_button(
                SharedString::from(format!("semantic-media-restore-{}", media.id)),
                !self.saving,
                cx,
            )
            .xsmall()
            .outline()
            .label(t!("workspace.inspector.restore_media"))
            .on_click(move |_, window, cx| {
                let media_id = media_id.clone();
                let path = path.clone();
                panel.update(cx, |inspector, cx| {
                    inspector.restore_media(&media_id, &path, window, cx);
                });
            })
            .into_any_element()
        });
        let replace = missing.then(|| {
            let panel = panel.clone();
            let media_id = media_id.clone();
            action_button(
                SharedString::from(format!("semantic-media-replace-{}", media.id)),
                !self.saving,
                cx,
            )
            .xsmall()
            .outline()
            .label(t!("workspace.inspector.replace_media"))
            .on_click(move |_, window, cx| {
                let media_id = media_id.clone();
                panel.update(cx, |inspector, cx| {
                    inspector.replace_media(&media_id, window, cx);
                });
            })
            .into_any_element()
        });
        let primary = index == 0;
        Surface::new()
            .variant(SurfaceVariant::Card)
            .padding(theme.style.space.control_gap)
            .interactive(SharedString::from(format!(
                "semantic-media-card-{}",
                media.id
            )))
            .selected(selected)
            .min_w_0()
            .gap_1()
            .child(preview)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                            .child(media.name.clone()),
                    )
                    .when(primary, |row| {
                        row.child(
                            typography(div(), TypographyRole::Caption, Size::Small, cx)
                                .text_color(theme.colors.accent.text)
                                .child(t!("workspace.inspector.primary_media")),
                        )
                    }),
            )
            .child(
                typography(div().truncate(), TypographyRole::Caption, Size::Small, cx)
                    .text_color(theme.colors.text.muted)
                    .child(media.source.clone()),
            )
            .when(missing, |card| {
                card.child(
                    InlineAlert::new(
                        SharedString::from(format!("semantic-media-missing-{}", media.id)),
                        t!("workspace.inspector.media_missing"),
                    )
                    .tone(StatusTone::Warning)
                    .detail(media.source.clone()),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .when_some(restore, |row, restore| row.child(restore))
                        .when_some(replace, |row, replace| row.child(replace)),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected_media = Some(media_id.clone());
                cx.notify();
            }))
            .into_any_element()
    }
}

fn image_asset_type(source: &str) -> app::AssetType {
    let extension = source
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => app::AssetType::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" => app::AssetType::Audio,
        _ => app::AssetType::Image,
    }
}

fn no_selection(cx: &mut Context<SemanticInspector>) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    v_flex()
        .id("semantic-inspector")
        .test_support()
        .size_full()
        .items_center()
        .justify_center()
        .p(theme.style.space.panel_padding)
        .child(
            EmptyState::new(
                "semantic-inspector-empty",
                Icon::new(concept(Concept::Projects)),
                t!("workspace.inspector.empty_title"),
            )
            .variant(EmptyStateVariant::Inline)
            .description(t!("workspace.inspector.empty_body")),
        )
        .into_any_element()
}

fn validate_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("workspace.inspector.name_required");
    }
    if name.chars().any(char::is_control) {
        return Some("workspace.inspector.invalid_text");
    }
    None
}

fn validate_alias(existing: &[String], alias: &str) -> Option<&'static str> {
    if alias.is_empty() {
        return Some("workspace.inspector.alias_required");
    }
    if alias.chars().any(char::is_control) || alias.chars().count() > 64 {
        return Some("workspace.inspector.alias_invalid");
    }
    if existing.len() >= 8 {
        return Some("workspace.inspector.alias_limit");
    }
    let normalized = alias.to_lowercase();
    if existing
        .iter()
        .any(|value| value.trim().to_lowercase() == normalized)
    {
        return Some("workspace.inspector.alias_duplicate");
    }
    None
}

fn opening_tag_end(source: &str) -> Option<usize> {
    let start = source.find("<entity")?;
    source
        .get(start..)?
        .find('>')
        .map(|offset| start + offset + 1)
}

fn attribute_value_range(
    source: &str,
    tag_start: usize,
    tag_end: usize,
    attribute: &str,
) -> Option<Range<usize>> {
    let tag = source.get(tag_start..tag_end)?;
    let mut search_from = 0;
    while let Some(offset) = tag.get(search_from..)?.find(attribute) {
        let position = search_from + offset;
        let before_ok = position == 0
            || tag
                .as_bytes()
                .get(position - 1)
                .is_some_and(|byte| byte.is_ascii_whitespace());
        let after_position = position + attribute.len();
        let after_ok = tag
            .as_bytes()
            .get(after_position)
            .is_some_and(|byte| byte.is_ascii_whitespace() || *byte == b'=');
        if !before_ok || !after_ok {
            search_from = after_position;
            continue;
        }
        let mut cursor = after_position;
        while tag
            .as_bytes()
            .get(cursor)
            .is_some_and(u8::is_ascii_whitespace)
        {
            cursor += 1;
        }
        if tag.as_bytes().get(cursor) != Some(&b'=') {
            search_from = after_position;
            continue;
        }
        cursor += 1;
        while tag
            .as_bytes()
            .get(cursor)
            .is_some_and(u8::is_ascii_whitespace)
        {
            cursor += 1;
        }
        let quote = *tag.as_bytes().get(cursor)?;
        if quote != b'"' && quote != b'\'' {
            search_from = after_position;
            continue;
        }
        cursor += 1;
        let value_start = tag_start + cursor;
        let value_end = source.get(value_start..)?.find(quote as char)? + value_start;
        return Some(value_start..value_end);
    }
    None
}

fn entity_attribute_value_range(source: &str, attribute: &str) -> Option<Range<usize>> {
    let start = source.find("<entity")?;
    let end = opening_tag_end(source)?;
    attribute_value_range(source, start, end, attribute)
}

pub fn entity_name_value_range(source: &str) -> Option<Range<usize>> {
    entity_attribute_value_range(source, "name")
}

fn variant_element(source: &str, variant: &str) -> Option<(usize, usize, usize)> {
    let mut search_from = 0;
    while let Some(offset) = source.get(search_from..)?.find("<variant") {
        let start = search_from + offset;
        let open_end = source
            .get(start..)?
            .find('>')
            .map(|offset| start + offset + 1)?;
        let id_range = attribute_value_range(source, start, open_end, "id")?;
        if source.get(id_range)? == variant {
            let close_start = source
                .get(open_end..)?
                .find("</variant>")
                .map(|offset| open_end + offset)?;
            let close_end = close_start + "</variant>".len();
            return Some((start, open_end, close_end));
        }
        search_from = open_end;
    }
    None
}

fn variant_name_attribute(source: &str, variant: &str) -> Option<(Range<usize>, String)> {
    let (start, open_end, _) = variant_element(source, variant)?;
    let range = attribute_value_range(source, start, open_end, "name")?;
    let expected = source.get(range.clone())?.to_owned();
    Some((range, expected))
}

fn description_replacement(
    source: &str,
    variant: &str,
    description: &str,
) -> Option<(Range<usize>, String)> {
    let (_, open_end, close_end) = variant_element(source, variant)?;
    let close_start = close_end - "</variant>".len();
    let body = source.get(open_end..close_start)?;
    if let Some(offset) = body.find("<desc") {
        let start = open_end + offset;
        let tag_end = source
            .get(start..)?
            .find('>')
            .map(|offset| start + offset + 1)?;
        let self_closing = source.get(start..tag_end)?.trim_end().ends_with("/>");
        if self_closing {
            let replacement = if description.is_empty() {
                "<desc />".to_owned()
            } else {
                format!("<desc>{}</desc>", escape_xml_text(description))
            };
            return Some((start..tag_end, replacement));
        }
        let inner_start = tag_end;
        let inner_end = source
            .get(inner_start..)?
            .find("</desc>")
            .map(|offset| inner_start + offset)?;
        let end = inner_end + "</desc>".len();
        let replacement = if description.is_empty() {
            "<desc />".to_owned()
        } else {
            format!("<desc>{}</desc>", escape_xml_text(description))
        };
        return Some((start..end, replacement));
    }
    let indent = source
        .get(open_end..close_start)?
        .lines()
        .next()
        .map(|line| {
            line.chars()
                .take_while(|character| *character == ' ' || *character == '\t')
                .collect::<String>()
        })
        .unwrap_or_default();
    let element = if description.is_empty() {
        "<desc />".to_owned()
    } else {
        format!("<desc>{}</desc>", escape_xml_text(description))
    };
    let replacement = format!("\n{indent}{element}");
    Some((close_start..close_start, replacement))
}

fn variant_element_range(source: &str, variant: &str) -> Option<Range<usize>> {
    let (start, _, close_end) = variant_element(source, variant)?;
    let mut end = close_end;
    if source
        .get(close_end..)
        .is_some_and(|rest| rest.starts_with('\n'))
    {
        end += 1;
    }
    let line_start = source
        .get(..start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(0);
    let start = if source
        .get(line_start..start)?
        .chars()
        .all(char::is_whitespace)
    {
        line_start
    } else {
        start
    };
    Some(start..end)
}

fn media_source_attribute(source: &str, media_id: &str) -> Option<(Range<usize>, String)> {
    let mut search_from = 0;
    while let Some(offset) = source.get(search_from..)?.find("<media") {
        let start = search_from + offset;
        let open_end = source
            .get(start..)?
            .find('>')
            .map(|offset| start + offset + 1)?;
        if let Some(id_range) = attribute_value_range(source, start, open_end, "id")
            && source.get(id_range)? == media_id
        {
            let range = attribute_value_range(source, start, open_end, "src")?;
            let expected = source.get(range.clone())?.to_owned();
            return Some((range, expected));
        }
        search_from = open_end;
    }
    None
}

pub fn alias_replacement(source: &str, aliases: &[String]) -> Option<(Range<usize>, String)> {
    let open_end = opening_tag_end(source)?;
    let boundary = ["<summary", "<variant", "<desc"]
        .iter()
        .filter_map(|marker| {
            source
                .get(open_end..)?
                .find(marker)
                .map(|offset| open_end + offset)
        })
        .min()
        .unwrap_or(source.len());
    let section = source.get(open_end..boundary)?;
    let mut ranges = Vec::new();
    let mut cursor = 0;
    while let Some(offset) = section.get(cursor..)?.find("<alias") {
        let start = cursor + offset;
        let close = section.get(start..)?.find("</alias>")? + start + "</alias>".len();
        ranges.push(start..close);
        cursor = close;
    }
    let elements = aliases
        .iter()
        .map(|alias| format!("<alias>{}</alias>", escape_xml_text(alias)))
        .collect::<Vec<_>>();
    let Some(first) = ranges.first() else {
        let mut insert_at = open_end;
        let mut after_newline = false;
        if source
            .get(insert_at..)
            .is_some_and(|rest| rest.starts_with("\r\n"))
        {
            insert_at += 2;
            after_newline = true;
        } else if source
            .get(insert_at..)
            .is_some_and(|rest| rest.starts_with('\n'))
        {
            insert_at += 1;
            after_newline = true;
        }
        let replacement = if elements.is_empty() {
            String::new()
        } else if after_newline {
            format!("  {}\n", elements.join("\n  "))
        } else {
            format!("\n  {}\n", elements.join("\n  "))
        };
        return Some((insert_at..insert_at, replacement));
    };
    let last = ranges.last()?;
    let first_start = first.start;
    let same_line = !source
        .get(open_end..open_end + first_start)
        .is_some_and(|between| between.contains('\n'));
    if same_line {
        let replacement = elements.join("");
        return Some((open_end + first_start..open_end + last.end, replacement));
    }
    let line_start = source
        .get(..open_end + first_start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(open_end);
    let absolute_last_end = open_end + last.end;
    let line_end = source
        .get(absolute_last_end..)?
        .find('\n')
        .map(|offset| absolute_last_end + offset + 1)
        .unwrap_or(source.len());
    let prefix_is_whitespace = source
        .get(line_start..open_end + first_start)?
        .chars()
        .all(char::is_whitespace);
    let suffix_end = source
        .get(absolute_last_end..)?
        .find('\n')
        .map(|offset| absolute_last_end + offset)
        .unwrap_or(source.len());
    let suffix_is_whitespace = source
        .get(absolute_last_end..suffix_end)?
        .chars()
        .all(char::is_whitespace);
    if !prefix_is_whitespace || !suffix_is_whitespace {
        let replacement = elements.join("");
        return Some((open_end + first_start..open_end + last.end, replacement));
    }
    let indent = source
        .get(line_start..open_end + first_start)?
        .chars()
        .take_while(|character| *character == ' ' || *character == '\t')
        .collect::<String>();
    let replacement = if elements.is_empty() {
        String::new()
    } else {
        elements
            .iter()
            .map(|element| format!("{indent}{element}\n"))
            .collect::<String>()
    };
    Some((line_start..line_end, replacement))
}

fn escape_xml_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_xml_attribute(value: &str) -> String {
    escape_xml_text(value).replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::{
        alias_replacement, description_replacement, entity_name_value_range, escape_xml_attribute,
        variant_element_range, variant_name_attribute,
    };

    #[test]
    fn name_attribute_range_targets_the_value_only() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"Lin &amp; Xiao\">\n</entity>";
        let range = entity_name_value_range(source).expect("name range");
        assert_eq!(&source[range], "Lin &amp; Xiao");
        assert_eq!(escape_xml_attribute("A & B"), "A &amp; B");
    }

    #[test]
    fn alias_replacement_inserts_replaces_and_removes_root_aliases() {
        let empty =
            "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <summary>S</summary>\n</entity>";
        let (range, replacement) = alias_replacement(empty, &["One".to_owned()]).expect("insert");
        assert_eq!(&empty[range.clone()], "");
        assert_eq!(replacement, "  <alias>One</alias>\n");
        let updated = format!(
            "{}{}{}",
            &empty[..range.start],
            replacement,
            &empty[range.end..]
        );
        assert!(updated.contains("<alias>One</alias>"));
        let (range, replacement) =
            alias_replacement(&updated, &["Two".to_owned()]).expect("replace");
        assert_eq!(&updated[range], "  <alias>One</alias>\n");
        assert_eq!(replacement, "  <alias>Two</alias>\n");
        let (range, replacement) = alias_replacement(&updated, &[]).expect("remove");
        assert_eq!(&updated[range], "  <alias>One</alias>\n");
        assert_eq!(replacement, "");
    }

    #[test]
    fn alias_replacement_never_removes_a_following_variant() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <alias>One</alias><variant id=\"default\" name=\"B\"><desc /></variant>\n</entity>";
        let (range, replacement) = alias_replacement(source, &[]).expect("remove");
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        assert!(updated.contains("<variant id=\"default\""));
        assert!(!updated.contains("<alias>One</alias>"));
    }

    #[test]
    fn alias_replacement_keeps_variant_aliases_untouched() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"B\">\n    <alias>Inner</alias>\n  </variant>\n</entity>";
        let (_, replacement) = alias_replacement(source, &["Outer".to_owned()]).expect("insert");
        assert!(replacement.contains("Outer"));
        assert!(!replacement.contains("Inner"));
    }

    #[test]
    fn description_replacement_edits_the_selected_variant_only() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc>Old</desc>\n  </variant>\n  <variant id=\"alt\" name=\"Alt\">\n    <desc>Keep</desc>\n  </variant>\n</entity>";
        let (range, replacement) =
            description_replacement(source, "default", "New").expect("description");
        let updated = format!(
            "{}{}{}",
            &source[..range.start],
            replacement,
            &source[range.end..]
        );
        assert!(updated.contains("<desc>New</desc>"));
        assert!(updated.contains("<desc>Keep</desc>"));
    }

    #[test]
    fn variant_elements_expose_names_and_ranges() {
        let source = "<entity id=\"a\" kind=\"character\" name=\"A\">\n  <variant id=\"default\" name=\"Base\">\n    <desc />\n  </variant>\n  <variant id=\"alt\" name=\"Alt\">\n    <desc />\n  </variant>\n</entity>";
        let (range, expected) = variant_name_attribute(source, "alt").expect("name range");
        assert_eq!(&source[range.clone()], "Alt");
        assert_eq!(expected, "Alt");
        let range = variant_element_range(source, "alt").expect("variant range");
        assert!(!source[range.clone()].contains("id=\"default\""));
        assert!(source[range].contains("id=\"alt\""));
    }
}
