use std::path::PathBuf;

use app::AssetType;
use app::TrashEntry;
use app::TrashId;
use app::TrashPurgeApproval;
use app::TrashQuery;
use app::TrashReason;
use chrono::Utc;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::design::dialog::{
    AppDialog, AppDialogWindowExt, DialogActions, DialogSize, DialogVariant,
};
use crate::design::icons::{Concept, asset_type, concept};
use crate::design::{
    EmptyState, EmptyStateVariant, InlineAlert, Row, ScrollRegion, StatusTone, action_button,
    action_button_sized, typography,
};
use crate::i18n::{localize_count, localize_error};
use crate::state::runtime::{run_task, runtime_unavailable};
use crate::state::{AppState, AppStateEvent};

const SECONDS_PER_DAY: i64 = 86_400;

pub struct ProjectTrashPanel {
    app_state: Entity<AppState>,
    project: Option<PathBuf>,
    entries: Vec<TrashEntry>,
    used_bytes: u64,
    digest: String,
    load_generation: u64,
    selected: Option<TrashId>,
    loading: bool,
    busy: bool,
    active: bool,
    notice: Option<SharedString>,
    error: Option<SharedString>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ProjectTrashPanel {
    pub fn new(app_state: Entity<AppState>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle().tab_stop(true);
        let project = app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let mut panel = Self {
            app_state: app_state.clone(),
            project,
            entries: Vec::new(),
            used_bytes: 0,
            digest: String::new(),
            load_generation: 0,
            selected: None,
            loading: false,
            busy: false,
            active: false,
            notice: None,
            error: None,
            focus_handle,
            _subscriptions: Vec::new(),
        };
        let subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            this.sync_project(cx);
            if this.active
                && matches!(
                    event,
                    AppStateEvent::ProjectChanged
                        | AppStateEvent::SnapshotReplaced
                        | AppStateEvent::TrashChanged
                )
            {
                this.refresh(cx);
            }
            cx.notify();
        });
        panel._subscriptions.push(subscription);
        panel
    }

    pub fn focus_handle(&self) -> FocusHandle {
        self.focus_handle.clone()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        self.active = active;
        if active {
            self.refresh(cx);
        }
    }

    fn sync_project(&mut self, cx: &App) {
        let project = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        if project != self.project {
            self.project = project;
            self.clear_project_state();
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.sync_project(cx);
        if self.project.is_none() {
            self.clear_project_state();
            cx.notify();
            return;
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        let handle = self.app_state.read(cx).handle().clone();
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = run_task(handle.project_trash(TrashQuery::new()));
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(runtime_unavailable()),
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.load_generation != generation {
                    return;
                }
                panel.loading = false;
                match result {
                    Ok(page) => {
                        panel.entries = page.entries().to_vec();
                        panel.used_bytes = page.used_bytes();
                        panel.digest = page.digest().to_owned();
                        panel.error = None;
                        if let Some(selected) = panel.selected.as_ref()
                            && !panel.entries.iter().any(|entry| entry.id() == selected)
                        {
                            panel.selected = None;
                        }
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "trash refresh failed");
            }
        })
        .detach();
    }

    fn clear_project_state(&mut self) {
        self.load_generation = self.load_generation.wrapping_add(1);
        self.entries.clear();
        self.used_bytes = 0;
        self.digest.clear();
        self.selected = None;
        self.loading = false;
        self.busy = false;
        self.notice = None;
        self.error = None;
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn used_bytes(&self) -> u64 {
        self.used_bytes
    }

    pub fn selected_entry_id(&self) -> Option<&TrashId> {
        self.selected.as_ref()
    }

    pub fn select_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let id = self.entries.get(index).map(|entry| entry.id().clone());
        if let Some(id) = id {
            self.selected = Some(id);
            cx.notify();
        }
    }

    fn move_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.entries.is_empty() {
            return;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|selected| self.entries.iter().position(|entry| entry.id() == selected));
        let index = match current {
            Some(index) if step < 0 => index.saturating_sub(1),
            Some(index) => (index + 1).min(self.entries.len() - 1),
            None => 0,
        };
        if let Some(entry) = self.entries.get(index) {
            self.selected = Some(entry.id().clone());
            cx.notify();
        }
    }

    fn activate_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(selected) = self.selected.clone() {
            self.restore_entry(selected, cx);
        }
    }

    pub fn restore_entry(&mut self, id: TrashId, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(entry) = self.entries.iter().find(|entry| entry.id() == &id) else {
            return;
        };
        let path = entry.original_path().as_str().to_owned();
        let handle = self.app_state.read(cx).handle().clone();
        let project = self.project.clone();
        self.busy = true;
        self.error = None;
        self.notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = handle.restore_trashed_media(id).await;
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.project != project {
                    return;
                }
                panel.busy = false;
                match result {
                    Ok(_) => {
                        panel.notice = Some(
                            t!("project_trash.restored", path = path.clone())
                                .into_owned()
                                .into(),
                        );
                        panel.refresh(cx);
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "trash restore update failed");
            }
        })
        .detach();
    }

    pub fn confirm_purge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.entries.is_empty() || self.busy {
            return;
        }
        let count = self.entries.len();
        let bytes = self.used_bytes;
        let candidate_count = self
            .entries
            .iter()
            .filter(|entry| entry.candidate().is_some())
            .count();
        let title = localize_count("project_trash.purge.title", count);
        let mut body = t!(
            "project_trash.purge.body",
            size = crate::format::size(bytes)
        )
        .into_owned();
        if candidate_count > 0 {
            body.push_str(&localize_count(
                "project_trash.purge.candidates",
                candidate_count,
            ));
        }
        let panel = cx.entity();
        let panel_project = self.project.clone();
        let digest = self.digest.clone();
        let entries = self
            .entries
            .iter()
            .map(|entry| entry.id().clone())
            .collect::<Vec<_>>();
        window.open_app_dialog(cx, move |_, _| {
            let panel = panel.clone();
            let panel_project = panel_project.clone();
            let digest = digest.clone();
            let entries = entries.clone();
            AppDialog::new("project-trash-purge")
                .variant(DialogVariant::Destructive)
                .size(DialogSize::Small)
                .title(title.clone())
                .subtitle(body.clone())
                .actions(
                    DialogActions::new()
                        .cancel(t!("shell.action.cancel"))
                        .primary(t!("project_trash.purge.action")),
                )
                .on_confirm(move |_, _, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.purge_entries(
                            panel_project.clone(),
                            entries.clone(),
                            digest.clone(),
                            cx,
                        )
                    });
                    true
                })
        });
    }

    fn purge_entries(
        &mut self,
        panel_project: Option<PathBuf>,
        entries: Vec<TrashId>,
        digest: String,
        cx: &mut Context<Self>,
    ) {
        if self.busy || entries.is_empty() || self.project != panel_project {
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let project = match handle.project_epoch() {
            Ok(epoch) => epoch.project().clone(),
            Err(error) => {
                self.error = Some(localize_error(&error).message.into());
                cx.notify();
                return;
            }
        };
        let approval = TrashPurgeApproval::new(project, entries, digest);
        self.busy = true;
        self.error = None;
        self.notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let receiver = run_task(handle.purge_project_trash(approval));
            let result = match receiver.await {
                Ok(result) => result,
                Err(_) => Err(runtime_unavailable()),
            };
            if let Err(error) = this.update(cx, |panel, cx| {
                if panel.project != panel_project {
                    return;
                }
                panel.busy = false;
                match result {
                    Ok(report) => {
                        let mut notice = t!(
                            "project_trash.purge.done",
                            size = crate::format::size(report.bytes())
                        )
                        .into_owned();
                        if !report.retained().is_empty() {
                            notice.push(' ');
                            notice.push_str(&localize_count(
                                "project_trash.purge.retained",
                                report.retained().len(),
                            ));
                        }
                        panel.notice = Some(notice.into());
                        panel.selected = None;
                        panel.refresh(cx);
                    }
                    Err(error) => {
                        panel.error = Some(localize_error(&error).message.into());
                    }
                }
                cx.notify();
            }) {
                logging::warn!(reason = ?error, "trash purge update failed");
            }
        })
        .detach();
    }
}

fn reason_label(reason: TrashReason) -> SharedString {
    match reason {
        TrashReason::Replaced => t!("project_trash.reason.replaced").into(),
        TrashReason::VariantRemoved => t!("project_trash.reason.variant_removed").into(),
        TrashReason::SourceDeleted => t!("project_trash.reason.source_deleted").into(),
        TrashReason::TakeSuperseded => t!("project_trash.reason.take_superseded").into(),
        TrashReason::CandidateNotAdopted => t!("project_trash.reason.candidate_not_adopted").into(),
        TrashReason::Manual => t!("project_trash.reason.manual").into(),
        TrashReason::Unknown => t!("project_trash.reason.unknown").into(),
        _ => t!("project_trash.reason.unknown").into(),
    }
}

fn remaining_days(expires_at: chrono::DateTime<Utc>, now: chrono::DateTime<Utc>) -> i64 {
    let seconds = (expires_at - now).num_seconds();
    if seconds <= 0 {
        seconds / SECONDS_PER_DAY
    } else {
        seconds.saturating_add(SECONDS_PER_DAY - 1) / SECONDS_PER_DAY
    }
}

fn expiry_label(entry: &TrashEntry) -> String {
    let days = remaining_days(entry.expires_at(), Utc::now());
    if days <= 0 {
        t!("project_trash.expired").into_owned()
    } else if days == 1 {
        t!("project_trash.expires_today").into_owned()
    } else {
        localize_count("project_trash.days_left", days as usize)
    }
}

impl Render for ProjectTrashPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let region_focused = self.focus_handle.contains_focused(window, cx);
        let entries = self.entries.clone();
        let entry_count = entries.len();
        let selected = self.selected.clone();
        let busy = self.busy;
        let notice = self.notice.clone();
        let error = self.error.clone();
        let summary_key = if entry_count == 1 {
            "project_trash.summary_one"
        } else {
            "project_trash.summary"
        };
        let summary = t!(
            summary_key,
            count = entry_count,
            size = crate::format::size(self.used_bytes)
        )
        .into_owned();
        let rows = entries
            .iter()
            .map(|entry| {
                let selected = selected.as_ref().is_some_and(|id| id == entry.id());
                trash_entry_row(entry, selected, busy, region_focused, cx)
            })
            .collect::<Vec<AnyElement>>();
        v_flex()
            .id("project-trash")
            .test_support()
            .size_full()
            .min_h_0()
            .gap(theme.style.space.section_gap)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "up" => {
                        this.move_selection(-1, cx);
                        cx.stop_propagation();
                    }
                    "down" => {
                        this.move_selection(1, cx);
                        cx.stop_propagation();
                    }
                    "enter" => {
                        this.activate_selected(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                v_flex()
                    .w_full()
                    .gap(theme.style.space.control_gap)
                    .pb(theme.style.space.control_gap)
                    .border_b(theme.style.border.divider_width)
                    .border_color(theme.border_hairline())
                    .child(
                        typography(
                            div().w_full().min_w_0().truncate(),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(summary),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap(theme.style.space.control_gap)
                            .child(
                                action_button(
                                    "project-trash-purge-all",
                                    !busy && entry_count > 0,
                                    cx,
                                )
                                .danger()
                                .outline()
                                .icon(Icon::new(concept(Concept::Delete)))
                                .label(t!("project_trash.purge.action"))
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.confirm_purge(window, cx);
                                    },
                                )),
                            ),
                    ),
            )
            .when_some(error, |panel, error| {
                panel.child(
                    InlineAlert::new("project-trash-error", error)
                        .tone(StatusTone::Danger)
                        .title(t!("project_trash.error.title")),
                )
            })
            .when_some(notice, |panel, notice| {
                panel.child(
                    InlineAlert::new("project-trash-notice", notice).tone(StatusTone::Success),
                )
            })
            .child(
                ScrollRegion::new("project-trash-scroll")
                    .restore_key("project-trash-scroll")
                    .child(
                        v_flex()
                            .w_full()
                            .gap(theme.style.space.field_detail_gap)
                            .when(self.loading && entry_count == 0, |list| {
                                list.child(
                                    typography(div(), TypographyRole::Caption, size, cx)
                                        .text_color(theme.colors.text.muted)
                                        .child(t!("project_trash.loading")),
                                )
                            })
                            .when(!self.loading && entry_count == 0, |list| {
                                list.child(
                                    EmptyState::new(
                                        "project-trash-empty",
                                        Icon::new(concept(Concept::Delete)),
                                        t!("project_trash.empty_title"),
                                    )
                                    .variant(EmptyStateVariant::Inline)
                                    .description(t!("project_trash.empty_body")),
                                )
                            })
                            .when(entry_count > 0, |list| list.children(rows)),
                    ),
            )
    }
}

fn entry_asset_type(path: &str) -> AssetType {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "svg" => AssetType::Image,
        "mp4" | "webm" | "mov" => AssetType::Video,
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "weba" => AssetType::Audio,
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "usdz" => AssetType::Model3d,
        "md" | "txt" | "csv" | "log" | "json" | "xml" | "html" | "css" | "js" | "ts" | "pdf" => {
            AssetType::Document
        }
        _ => AssetType::Other,
    }
}

fn trash_entry_row(
    entry: &TrashEntry,
    selected: bool,
    busy: bool,
    region_focused: bool,
    cx: &mut Context<ProjectTrashPanel>,
) -> AnyElement {
    let theme = cx.global::<AppTheme>().clone();
    let size = Size::Small;
    let id = entry.id().clone();
    let (icon, category) = asset_type(entry_asset_type(entry.original_path().as_str()));
    let icon_color = category
        .map(|category| theme.category(category))
        .unwrap_or(theme.colors.text.muted);
    let restore_id = SharedString::from(format!("project-trash-restore-{}", id.as_str()));
    let restore_entry_id = id.clone();
    let restore = action_button_sized(restore_id, !busy, Size::Small, cx)
        .label(t!("project_trash.restore_action"))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.restore_entry(restore_entry_id.clone(), cx);
        }));
    let meta = t!(
        "project_trash.row_meta",
        reason = reason_label(entry.reason()).to_string(),
        size = crate::format::size(entry.size()),
        expiry = expiry_label(entry)
    )
    .into_owned();
    Row::new(SharedString::from(format!(
        "project-trash-entry-{}",
        id.as_str()
    )))
    .with_size(size)
    .multiline()
    .leading(Icon::new(icon).small().text_color(icon_color))
    .child(
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                typography(div().truncate(), TypographyRole::Control, size, cx)
                    .text_color(theme.colors.text.primary)
                    .child(entry.original_path().as_str().to_owned()),
            )
            .child(
                typography(div().truncate(), TypographyRole::Caption, size, cx)
                    .text_color(theme.colors.text.muted)
                    .child(meta),
            ),
    )
    .trailing(restore)
    .region_focused(region_focused)
    .selected(selected)
    .on_click(cx.listener(move |this, _, _, cx| {
        this.select_entry_by_id(id.clone(), cx);
    }))
    .into_any_element()
}

impl ProjectTrashPanel {
    fn select_entry_by_id(&mut self, id: TrashId, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&id) {
            self.selected = Some(id);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use app::AssetType;
    use chrono::DateTime;
    use chrono::Duration;

    use super::{entry_asset_type, remaining_days};

    #[test]
    fn entry_asset_type_classifies_a_trashed_path_by_extension() {
        assert_eq!(entry_asset_type("media/old.PNG"), AssetType::Image);
        assert_eq!(entry_asset_type("media/clip.mp4"), AssetType::Video);
        assert_eq!(entry_asset_type("media/voice.wav"), AssetType::Audio);
        assert_eq!(entry_asset_type("media/model.glb"), AssetType::Model3d);
        assert_eq!(entry_asset_type("docs/notes.md"), AssetType::Document);
        assert_eq!(entry_asset_type("media/archive.zip"), AssetType::Other);
        assert_eq!(entry_asset_type("media/no-extension"), AssetType::Other);
    }

    #[test]
    fn translated_trash_metadata_uses_caption_typography() {
        let source = include_str!("project_trash.rs");
        let production = source.split("#[cfg(test)]").next().unwrap_or(source);
        assert!(!production.contains("TypographyRole::Metadata"));
    }

    #[test]
    fn remaining_days_rounds_partial_days_up() {
        let now = DateTime::from_timestamp(0, 0).expect("timestamp");
        assert_eq!(remaining_days(now + Duration::days(7), now), 7);
        assert_eq!(
            remaining_days(now + Duration::seconds(7 * 86_400 - 1), now),
            7
        );
        assert_eq!(remaining_days(now + Duration::seconds(86_400 + 1), now), 2);
        assert_eq!(remaining_days(now + Duration::seconds(86_400), now), 1);
        assert_eq!(remaining_days(now, now), 0);
        assert_eq!(remaining_days(now - Duration::seconds(1), now), 0);
        assert_eq!(remaining_days(now - Duration::days(1), now), -1);
        assert_eq!(remaining_days(now - Duration::days(8), now), -8);
    }
}
