use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, v_virtual_list};
use gpui_kit::component::breadcrumb::{Breadcrumb, BreadcrumbItem};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::canvas::node_card::{ThumbnailCache, ThumbnailKey};
use crate::design::{
    action_button, alert_dialog_style, clickable, danger_menu_item, dialog_width, icon_button,
    input_style, menu_item, notification_style, typography,
};
use crate::shell::root::Navigate;
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const QUERY_DEBOUNCE: Duration = Duration::from_millis(180);
const GRID_ROW_HEIGHT: f32 = 174.0;
const GRID_MIN_CELL_WIDTH: f32 = 190.0;
const GRID_GAP: f32 = 8.0;
const PAGE_SIDE_INSET: f32 = 328.0;
const FOLDER_PANEL_WIDTH: f32 = 216.0;
const DETAIL_PANEL_WIDTH: f32 = 260.0;
const PANEL_GAP: f32 = 16.0;
const THUMBNAIL_BUCKET_PX: u16 = 160;

const FILTERS: [Option<app::AssetType>; 7] = [
    None,
    Some(app::AssetType::Image),
    Some(app::AssetType::Video),
    Some(app::AssetType::Audio),
    Some(app::AssetType::Document),
    Some(app::AssetType::Model3d),
    Some(app::AssetType::Other),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AssetTypeCounts {
    image: usize,
    video: usize,
    audio: usize,
    document: usize,
    model3d: usize,
    other: usize,
}

impl AssetTypeCounts {
    fn from_entries(entries: &[app::AssetEntry]) -> Self {
        let mut counts = Self::default();
        for entry in entries {
            match entry.asset_type() {
                app::AssetType::Image => counts.image += 1,
                app::AssetType::Video => counts.video += 1,
                app::AssetType::Audio => counts.audio += 1,
                app::AssetType::Document => counts.document += 1,
                app::AssetType::Model3d => counts.model3d += 1,
                app::AssetType::Directory => {}
                _ => counts.other += 1,
            }
        }
        counts
    }

    fn count(self, filter: Option<app::AssetType>) -> usize {
        match filter {
            None => {
                self.image + self.video + self.audio + self.document + self.model3d + self.other
            }
            Some(app::AssetType::Image) => self.image,
            Some(app::AssetType::Video) => self.video,
            Some(app::AssetType::Audio) => self.audio,
            Some(app::AssetType::Document) => self.document,
            Some(app::AssetType::Model3d) => self.model3d,
            Some(app::AssetType::Other) => self.other,
            Some(app::AssetType::Directory) => 0,
            Some(_) => 0,
        }
    }
}

fn unique_folder_name(existing: &[&str], base: &str) -> String {
    let taken = |candidate: &str| {
        existing
            .iter()
            .any(|name| name.eq_ignore_ascii_case(candidate))
    };
    if !taken(base) {
        return base.to_owned();
    }
    let mut number = 2usize;
    while number <= existing.len().saturating_add(2) {
        let candidate = format!("{base} {number}");
        if !taken(&candidate) {
            return candidate;
        }
        number += 1;
    }
    format!("{base} {number}")
}

fn thumbnail_rows(visible: Range<usize>, row_count: usize) -> Range<usize> {
    let screen = visible.len();
    let start = visible.start.saturating_sub(screen);
    let end = visible.end.saturating_add(screen).min(row_count);
    start..end
}

fn available_columns(width: Pixels) -> usize {
    let width = f32::from(width);
    let per_column = GRID_MIN_CELL_WIDTH + GRID_GAP;
    (((width + GRID_GAP) / per_column).floor() as usize).clamp(1, 6)
}

fn double_clicked(event: &ClickEvent) -> bool {
    match event {
        ClickEvent::Mouse(mouse) => mouse.down.click_count >= 2,
        ClickEvent::Keyboard(_) => false,
        ClickEvent::Touch(touch) => touch.tap_count >= 2,
    }
}

fn filter_label(filter: Option<app::AssetType>) -> String {
    let key = match filter {
        None => "assets.filter.all",
        Some(app::AssetType::Image) => "assets.filter.image",
        Some(app::AssetType::Video) => "assets.filter.video",
        Some(app::AssetType::Audio) => "assets.filter.audio",
        Some(app::AssetType::Document) => "assets.filter.document",
        Some(app::AssetType::Model3d) => "assets.filter.model3d",
        Some(app::AssetType::Directory) => "assets.filter.folder",
        Some(app::AssetType::Other) => "assets.filter.other",
        Some(_) => "assets.filter.other",
    };
    t!(key).into_owned()
}

fn sort_label(sort: app::AssetSort) -> String {
    let key = match sort {
        app::AssetSort::Name => "assets.sort.name",
        app::AssetSort::ModifiedNewest => "assets.sort.modified",
        app::AssetSort::Size => "assets.sort.size",
        _ => "assets.sort.name",
    };
    t!(key).into_owned()
}

fn asset_type_icon(asset_type: app::AssetType) -> IconName {
    match asset_type {
        app::AssetType::Directory => IconName::Folder,
        app::AssetType::Image => IconName::Image,
        app::AssetType::Video => IconName::Play,
        app::AssetType::Audio => IconName::Mic,
        app::AssetType::Document => IconName::FileText,
        app::AssetType::Model3d => IconName::Box,
        app::AssetType::Other => IconName::File,
        _ => IconName::File,
    }
}

fn type_label(asset_type: app::AssetType) -> String {
    filter_label(Some(asset_type))
}

fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        return t!("assets.size.bytes", value = bytes).into_owned();
    }
    let mut value = bytes as f64 / 1024.0;
    let mut key = "assets.size.kb";
    if value >= 1024.0 {
        value /= 1024.0;
        key = "assets.size.mb";
    }
    if value >= 1024.0 {
        value /= 1024.0;
        key = "assets.size.gb";
    }
    t!(key, value = format!("{value:.1}")).into_owned()
}

fn format_modified(modified_ms: Option<u64>) -> Option<String> {
    let millis = modified_ms?;
    let timestamp = std::time::UNIX_EPOCH.checked_add(Duration::from_millis(millis))?;
    Some(
        chrono::DateTime::<chrono::Local>::from(timestamp)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    )
}

fn thumbnail_key(entry: &app::AssetEntry) -> ThumbnailKey {
    ThumbnailKey {
        path: SharedString::from(entry.path().as_str()),
        revision_tag: SharedString::from(entry.modified_ms().unwrap_or_default().to_string()),
        bucket_px: THUMBNAIL_BUCKET_PX,
    }
}

pub struct AssetLibraryView {
    app_state: Entity<AppState>,

    thumbnails: Entity<ThumbnailCache>,
    observed_thumbnails: Option<EntityId>,
    cache_subscription: Option<Subscription>,
    assets_root: PathBuf,
    sidebar: bool,
    query: Entity<InputState>,
    query_task: Option<Task<()>>,
    entries: Vec<app::AssetEntry>,
    visible: Vec<usize>,
    rows: Rc<Vec<Size<Pixels>>>,
    counts: AssetTypeCounts,
    cursor: Option<app::AssetCursor>,
    current: app::AssetPath,
    filter: Option<app::AssetType>,
    sort: app::AssetSort,
    selected: Option<app::AssetPath>,
    content_width: Pixels,
    columns: usize,
    generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl AssetLibraryView {
    pub fn new_page(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(app_state, prefs, false, window, cx)
    }

    pub fn new_sidebar_browser(
        app_state: Entity<AppState>,
        prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(app_state, prefs, true, window, cx)
    }

    fn new(
        app_state: Entity<AppState>,
        _prefs: Entity<UiPreferences>,
        sidebar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let assets_root = app_state
            .read(cx)
            .handle()
            .storage_paths()
            .data()
            .join("assets");
        let thumbnails = cx.new(|_| ThumbnailCache::new(128 * 1024 * 1024));
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("assets.search.placeholder").into_owned())
        });
        let query_subscription = cx.subscribe_in(&query, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule_query(window, cx);
            }
        });
        let bounds_subscription =
            cx.observe_window_bounds(window, |this, window, cx| this.update_layout(window, cx));
        let mut view = Self {
            app_state: app_state.clone(),
            thumbnails,
            observed_thumbnails: None,
            cache_subscription: None,
            assets_root,
            sidebar,
            query,
            query_task: None,
            entries: Vec::new(),
            visible: Vec::new(),
            rows: Rc::new(Vec::new()),
            counts: AssetTypeCounts::default(),
            cursor: None,
            current: app::AssetPath::root(),
            filter: None,
            sort: app::AssetSort::default(),
            selected: None,
            content_width: px(0.),
            columns: if sidebar { 2 } else { 4 },
            generation: 0,
            _subscriptions: vec![query_subscription, bounds_subscription],
        };
        let state_subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(event, AppStateEvent::ProjectChanged) {
                this.reload(cx);
            }
        });
        view._subscriptions.push(state_subscription);
        view.update_layout(window, cx);
        view.reload(cx);
        view
    }

    pub fn with_thumbnails(mut self, thumbnails: Entity<ThumbnailCache>) -> Self {
        self.thumbnails = thumbnails;
        self.observed_thumbnails = None;
        self.cache_subscription = None;
        self
    }

    fn ensure_cache_subscription(&mut self, cx: &mut Context<Self>) {
        if self.observed_thumbnails == Some(self.thumbnails.entity_id()) {
            return;
        }
        self.observed_thumbnails = Some(self.thumbnails.entity_id());
        let thumbnails = self.thumbnails.clone();
        self.cache_subscription = Some(cx.observe(&thumbnails, |_, _, cx| cx.notify()));
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.ensure_cache_subscription(cx);
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        let query = self.query.read(cx).value().to_string();
        let sort = self.sort;
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let mut request = app::AssetQuery::default();
            if !query.trim().is_empty() {
                request.text = Some(query);
            }
            request.sort = sort;
            let result = handle.list_assets(&directory, request).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.generation != generation {
                        return;
                    }
                    match result {
                        Ok(page) => {
                            view.entries = page.entries().to_vec();
                            view.cursor = page.next().cloned();
                            view.counts = AssetTypeCounts::from_entries(&view.entries);
                            view.refresh_visible();
                        }
                        Err(error) => {
                            ErrorCenter::report("assets.list", error, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        let Some(cursor) = self.cursor.clone() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        let query_text = self.query.read(cx).value().to_string();
        let sort = self.sort;
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let mut request = app::AssetQuery::default();
            if !query_text.trim().is_empty() {
                request.text = Some(query_text);
            }
            request.cursor = Some(cursor);
            request.sort = sort;
            let result = handle.list_assets(&directory, request).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.generation != generation {
                        return;
                    }
                    match result {
                        Ok(page) => {
                            view.entries.extend(page.entries().iter().cloned());
                            view.cursor = page.next().cloned();
                            view.counts = AssetTypeCounts::from_entries(&view.entries);
                            view.refresh_visible();
                        }
                        Err(error) => {
                            ErrorCenter::report("assets.list", error, cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn schedule_query(&mut self, _window: &Window, cx: &mut Context<Self>) {
        self.generation = self.generation.saturating_add(1);
        let generation = self.generation;
        self.query_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUERY_DEBOUNCE).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.generation == generation {
                        view.reload(cx);
                    }
                });
            }
        }));
    }

    fn update_layout(&mut self, window: &Window, cx: &mut Context<Self>) {
        let viewport_width = window.viewport_size().width;
        let content_width = if self.sidebar {
            viewport_width
        } else {
            (viewport_width - px(PAGE_SIDE_INSET)).max(px(0.))
        };
        if self.content_width != content_width {
            self.content_width = content_width;
            self.refresh_visible();
            cx.notify();
        }
    }

    fn show_folder_panel(&self) -> bool {
        !self.sidebar && self.content_width >= px(900.)
    }

    fn show_detail_panel(&self) -> bool {
        !self.sidebar && self.selected.is_some() && self.content_width >= px(560.)
    }

    fn sync_columns(&mut self) {
        self.columns = if self.sidebar {
            2
        } else {
            let mut width = self.content_width;
            if self.show_folder_panel() {
                width -= px(FOLDER_PANEL_WIDTH + PANEL_GAP);
            }
            if self.show_detail_panel() {
                width -= px(DETAIL_PANEL_WIDTH + PANEL_GAP);
            }
            available_columns(width)
        };
    }

    fn refresh_visible(&mut self) {
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| self.matches_filter(entry))
            .map(|(index, _)| index)
            .collect();
        if let Some(selected) = &self.selected
            && !self.entries.iter().any(|entry| entry.path() == selected)
        {
            self.selected = None;
        }
        self.sync_columns();
        let row_count = self.row_count();
        self.rows = Rc::new(vec![Size::new(px(0.0), px(GRID_ROW_HEIGHT)); row_count]);
    }

    fn matches_filter(&self, entry: &app::AssetEntry) -> bool {
        if matches!(entry.asset_type(), app::AssetType::Directory) {
            return true;
        }
        match self.filter {
            None => true,
            Some(filter) => filter == entry.asset_type(),
        }
    }

    fn columns(&self) -> usize {
        self.columns
    }

    fn row_count(&self) -> usize {
        self.visible.len().div_ceil(self.columns())
    }

    fn set_filter(&mut self, filter: Option<app::AssetType>, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.refresh_visible();
        cx.notify();
    }

    fn set_sort(&mut self, sort: app::AssetSort, cx: &mut Context<Self>) {
        if self.sort == sort {
            return;
        }
        self.sort = sort;
        self.reload(cx);
    }

    fn enter_directory(&mut self, directory: app::AssetPath, cx: &mut Context<Self>) {
        self.current = directory;
        self.selected = None;
        self.cursor = None;
        self.entries.clear();
        self.refresh_visible();
        self.reload(cx);
        cx.notify();
    }

    fn activate(
        &mut self,
        entry: app::AssetEntry,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.selected.as_ref() != Some(entry.path());
        self.selected = Some(entry.path().clone());
        if changed {
            self.refresh_visible();
        }
        if open {
            if matches!(entry.asset_type(), app::AssetType::Directory) {
                self.enter_directory(entry.path().clone(), cx);
                return;
            }
            self.open_entry(entry, window, cx);
        }
        cx.notify();
    }

    fn thumbnail(
        &self,
        entry: &app::AssetEntry,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let key = thumbnail_key(entry);
        let source = self.assets_root.join(entry.path().as_str());
        self.thumbnails.update(cx, |cache, cx| {
            cache.mark_visible(key.clone());
            cache.request(key, source, cx)
        })
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        cx.spawn(async move |this, cx| {
            let Some(files) = rfd::AsyncFileDialog::new().pick_files().await else {
                return;
            };
            let sources = files
                .into_iter()
                .map(|file| file.path().to_path_buf())
                .collect();
            let result = match handle.import_assets(sources, directory) {
                Ok(task) => task.result().await.map(|_| ()),
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if let Err(error) = result {
                        ErrorCenter::report("assets.import", error, cx);
                    }
                    view.reload(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn create_folder(&mut self, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        let existing = self
            .entries
            .iter()
            .map(|entry| entry.name().to_owned())
            .collect::<Vec<_>>();
        let existing = existing.iter().map(String::as_str).collect::<Vec<_>>();
        let name = unique_folder_name(&existing, &t!("assets.folder.new_name"));
        cx.spawn(async move |this, cx| {
            let path = format!("{}/{}", directory.as_str(), name);
            let path = app::AssetPath::parse(path.trim_start_matches('/'));
            let result = match path {
                Ok(path) => handle.create_asset_directory(&path).await,
                Err(error) => Err(error),
            };
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if let Err(error) = result {
                        ErrorCenter::report("assets.create_folder", error, cx);
                    }
                    view.reload(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn add_to_canvas(
        &mut self,
        entry: app::AssetEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(canvas) = self
            .app_state
            .read(cx)
            .snapshot()
            .canvases()
            .first()
            .map(|state| *state.canvas())
        else {
            ErrorCenter::report(
                "assets.add_to_canvas",
                app::AppError::new(app::ErrorCode::from_static("app.no_project")),
                cx,
            );
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let path = entry.path().clone();
        let Ok(position) = app::Point::new(0.0, 0.0) else {
            return;
        };
        cx.spawn_in(window, async move |_this, cx| {
            let result = handle
                .add_asset_to_canvas(&canvas, vec![path], position)
                .await;
            match result {
                Ok(_) => {
                    let added = SharedString::from(t!("assets.notice.added").into_owned());
                    let undo_label = SharedString::from(t!("assets.action.undo").into_owned());
                    let undo_handle = handle.clone();
                    let notification = Notification::success(added).action(move |_, _, cx| {
                        let undo_handle = undo_handle.clone();
                        let undo_label = undo_label.clone();
                        action_button("assets-undo-add", true, cx)
                            .outline()
                            .label(undo_label)
                            .on_click(move |_, _, cx| {
                                let undo_handle = undo_handle.clone();
                                cx.spawn(async move |_cx| {
                                    if let Err(error) = undo_handle.undo(&canvas).await {
                                        logging::warn!(
                                            reason = ?error,
                                            "canvas undo after adding an asset failed"
                                        );
                                    }
                                })
                                .detach();
                            })
                    });
                    if let Err(error) = cx.update(|window, cx| {
                        window.push_notification(notification_style(notification, cx), cx);
                    }) {
                        logging::warn!(
                            reason = ?error,
                            "asset notification window unavailable"
                        );
                    }
                }
                Err(error) => {
                    logging::warn!(
                        error.code = %error.code(),
                        "adding an asset to the canvas failed"
                    );
                    if let Err(error) = cx.update(|_window, cx| {
                        ErrorCenter::report("assets.add_to_canvas", error, cx);
                    }) {
                        logging::warn!(reason = ?error, "asset error window unavailable");
                    }
                }
            }
        })
        .detach();
    }

    fn reveal(&mut self, entry: app::AssetEntry, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = entry.path().clone();
        let directory_path = self.assets_root.join(entry.path().as_str());
        let directory = matches!(entry.asset_type(), app::AssetType::Directory);
        cx.spawn(async move |_this, cx| {
            let target = if directory {
                directory_path
            } else {
                match handle.asset_file_source(&path).await {
                    Ok(source) => source.absolute_path().to_path_buf(),
                    Err(error) => {
                        cx.update(|cx| {
                            ErrorCenter::report("assets.reveal", error, cx);
                        });
                        return;
                    }
                }
            };
            if let Err(error) = handle.reveal_storage_path(target).await {
                logging::warn!(error.code = %error.code(), "asset reveal failed");
                cx.update(|cx| {
                    ErrorCenter::report("assets.reveal", error, cx);
                });
            }
        })
        .detach();
    }

    fn open_entry(&mut self, entry: app::AssetEntry, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        match entry.asset_type() {
            app::AssetType::Image => {
                let paths = self
                    .entries
                    .iter()
                    .filter(|candidate| matches!(candidate.asset_type(), app::AssetType::Image))
                    .map(|candidate| candidate.path().clone())
                    .collect::<Vec<_>>();
                let index = paths
                    .iter()
                    .position(|path| path == entry.path())
                    .unwrap_or(0);
                crate::home::asset_viewer::open_image_viewer(handle, paths, index, window, cx);
            }
            app::AssetType::Video => {
                let path = entry.path().clone();
                cx.spawn_in(window, async move |_this, cx| {
                    let source = match handle.asset_file_source(&path).await {
                        Ok(source) => source,
                        Err(error) => {
                            if let Err(error) = cx.update(|_window, cx| {
                                ErrorCenter::report("assets.preview", error, cx);
                            }) {
                                logging::warn!(
                                    reason = ?error,
                                    "asset error window unavailable"
                                );
                            }
                            return;
                        }
                    };
                    let viewer_handle = handle.clone();
                    if let Err(error) = cx.update(move |window, cx| {
                        crate::home::asset_viewer::open_video_viewer(
                            source,
                            viewer_handle,
                            window,
                            cx,
                        );
                    }) {
                        logging::warn!(reason = ?error, "video viewer window closed");
                    }
                })
                .detach();
            }
            app::AssetType::Directory
            | app::AssetType::Audio
            | app::AssetType::Document
            | app::AssetType::Model3d
            | app::AssetType::Other => {}
            _ => {}
        }
    }

    fn delete(&mut self, entry: app::AssetEntry, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = entry.path().clone();
        let recursive = matches!(entry.asset_type(), app::AssetType::Directory);
        let name = entry.name().to_owned();
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, window, cx| {
            let width = dialog_width(px(440.), window);
            let ok_handle = handle.clone();
            let ok_path = path.clone();
            let ok_view = view.clone();
            let delete_handle = handle.clone();
            let delete_path = path.clone();
            let delete_view = view.clone();
            alert_dialog_style(alert, width, cx)
                .title(t!("assets.delete.title", name = name).into_owned())
                .description(if recursive {
                    t!("assets.delete.folder_body").into_owned()
                } else {
                    t!("assets.delete.body").into_owned()
                })
                .confirm()
                .on_ok(move |_, _, cx| {
                    delete_asset_async(
                        ok_handle.clone(),
                        ok_path.clone(),
                        recursive,
                        ok_view.clone(),
                        cx,
                    );
                    true
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            action_button("assets-delete-cancel", true, cx)
                                .outline()
                                .label(t!("shell.action.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            action_button("assets-delete-confirm", true, cx)
                                .danger()
                                .label(t!("assets.action.delete"))
                                .on_click(move |_, window, cx| {
                                    delete_asset_async(
                                        delete_handle.clone(),
                                        delete_path.clone(),
                                        recursive,
                                        delete_view.clone(),
                                        cx,
                                    );
                                    window.close_dialog(cx);
                                }),
                        ),
                )
        });
    }

    fn render_breadcrumb(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut breadcrumb = Breadcrumb::new().child(
            BreadcrumbItem::new(SharedString::from(t!("assets.title").into_owned())).on_click(
                cx.listener(|view, _, _, cx| view.enter_directory(app::AssetPath::root(), cx)),
            ),
        );
        let mut prefix = String::new();
        for segment in self
            .current
            .as_str()
            .split('/')
            .filter(|part| !part.is_empty())
        {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(segment);
            let Ok(path) = app::AssetPath::parse(&prefix) else {
                continue;
            };
            let label = SharedString::from(segment.to_owned());
            breadcrumb = breadcrumb.child(BreadcrumbItem::new(label).on_click(
                cx.listener(move |view, _, _, cx| view.enter_directory(path.clone(), cx)),
            ));
        }
        breadcrumb.into_any_element()
    }

    fn render_folder_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        let root_selected = self.current.as_str().is_empty();
        let root = clickable(
            h_flex()
                .id("assets-folder-root")
                .w_full()
                .h(px(28.))
                .gap_2()
                .items_center()
                .px_2()
                .rounded(style.radius.sm)
                .text_color(if root_selected {
                    colors.accent.text
                } else {
                    colors.text.primary
                })
                .when(root_selected, |row| row.bg(colors.state.selected)),
            true,
        )
        .hover(move |row| row.bg(colors.state.hover))
        .active(move |row| row.bg(colors.state.pressed))
        .child(Icon::new(IconName::Folder).small())
        .child(
            typography(
                Label::new(t!("assets.title")),
                TypographyRole::Control,
                size,
                cx,
            )
            .truncate(),
        )
        .on_click(cx.listener(|view, _, _, cx| {
            view.enter_directory(app::AssetPath::root(), cx);
        }));
        let mut rows = v_flex().w_full().gap_0p5().child(root);
        for (index, entry) in self
            .entries
            .iter()
            .filter(|entry| matches!(entry.asset_type(), app::AssetType::Directory))
            .enumerate()
        {
            let selected = self.current == *entry.path();
            let target = entry.path().clone();
            rows = rows.child(
                clickable(
                    h_flex()
                        .id(("assets-folder", index))
                        .w_full()
                        .h(px(28.))
                        .gap_2()
                        .items_center()
                        .px_2()
                        .rounded(style.radius.sm)
                        .text_color(if selected {
                            colors.accent.text
                        } else {
                            colors.text.primary
                        })
                        .when(selected, |row| row.bg(colors.state.selected)),
                    true,
                )
                .hover(move |row| row.bg(colors.state.hover))
                .active(move |row| row.bg(colors.state.pressed))
                .child(Icon::new(IconName::Folder).small())
                .child(
                    typography(
                        Label::new(entry.name().to_owned()),
                        TypographyRole::Control,
                        size,
                        cx,
                    )
                    .truncate(),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.enter_directory(target.clone(), cx);
                })),
            );
        }
        v_flex()
            .id("asset-folders")
            .w(px(216.0))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .gap_2()
            .p_3()
            .bg(colors.surface.panel)
            .border(style.border.width)
            .border_color(colors.border.default)
            .rounded(style.radius.md)
            .overflow_y_scroll()
            .child(typography(
                Label::new(t!("assets.filter.folder")),
                TypographyRole::FieldLabel,
                size,
                cx,
            ))
            .child(rows)
            .into_any_element()
    }

    fn render_toolbar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let focused = self.query.read(cx).focus_handle(cx).is_focused(window);
        let view = cx.weak_entity();
        let counts = self.counts;
        let current_filter = self.filter;
        let filter_menu = {
            let view = view.clone();
            move |menu: gpui_kit::component::menu::PopupMenu,
                  _: &mut Window,
                  cx: &mut Context<gpui_kit::component::menu::PopupMenu>| {
                FILTERS.iter().copied().fold(menu, |menu, filter| {
                    let view = view.clone();
                    let label = SharedString::from(
                        t!(
                            "assets.filter.with_count",
                            label = filter_label(filter),
                            count = counts.count(filter)
                        )
                        .into_owned(),
                    );
                    menu.item(
                        menu_item(label, true, cx)
                            .checked(current_filter == filter)
                            .on_click(move |_, _, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |view, cx| view.set_filter(filter, cx));
                                }
                            }),
                    )
                })
            }
        };
        let sort_menu = {
            let view = view.clone();
            let selected = self.sort;
            move |menu: gpui_kit::component::menu::PopupMenu,
                  _: &mut Window,
                  cx: &mut Context<gpui_kit::component::menu::PopupMenu>| {
                [
                    app::AssetSort::Name,
                    app::AssetSort::ModifiedNewest,
                    app::AssetSort::Size,
                ]
                .into_iter()
                .fold(menu, |menu, sort| {
                    let view = view.clone();
                    let label = SharedString::from(sort_label(sort));
                    menu.item(
                        menu_item(label, true, cx)
                            .checked(selected == sort)
                            .on_click(move |_, _, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |view, cx| view.set_sort(sort, cx));
                                }
                            }),
                    )
                })
            }
        };
        h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(
                input_style(Input::new(&self.query), size, true, focused, false, cx).w(px(240.0)),
            )
            .child(
                action_button("assets-filter", true, cx)
                    .outline()
                    .label(filter_label(current_filter))
                    .dropdown_caret(true)
                    .dropdown_menu(filter_menu),
            )
            .child(div().flex_1())
            .child(
                action_button("assets-sort", true, cx)
                    .outline()
                    .label(sort_label(self.sort))
                    .dropdown_caret(true)
                    .dropdown_menu(sort_menu),
            )
            .into_any_element()
    }

    fn render_grid_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let row_count = self.row_count();
        let columns = self.columns();
        for row in thumbnail_rows(range.clone(), row_count) {
            let start = row * columns;
            for slot in start..start + columns {
                let Some(index) = self.visible.get(slot).copied() else {
                    continue;
                };
                let Some(entry) = self.entries.get(index) else {
                    continue;
                };
                if matches!(entry.asset_type(), app::AssetType::Image) {
                    self.thumbnail(entry, cx);
                }
            }
        }
        let rows = range
            .filter_map(|row| self.render_grid_row(row, cx))
            .collect();
        self.thumbnails
            .update(cx, |cache, _| cache.flush_visibility());
        rows
    }

    fn render_grid_row(&self, row: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let columns = self.columns();
        let start = row * columns;
        let end = (start + columns).min(self.visible.len());
        if start >= end {
            return None;
        }
        let mut cells = Vec::with_capacity(columns);
        for slot in start..start + columns {
            if slot < end {
                cells.push(self.render_cell(slot, cx));
            } else {
                cells.push(filler_cell());
            }
        }
        Some(
            h_flex()
                .w_full()
                .gap_2()
                .items_stretch()
                .children(cells)
                .into_any_element(),
        )
    }

    fn render_cell(&self, slot: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(entry) = self
            .visible
            .get(slot)
            .and_then(|index| self.entries.get(*index))
        else {
            return filler_cell();
        };
        let path = entry.path().clone();
        let name = SharedString::from(entry.name().to_owned());
        let asset_type = entry.asset_type();
        let selected = self.selected.as_ref() == Some(entry.path());
        let directory = matches!(asset_type, app::AssetType::Directory);
        let thumbnail = if matches!(asset_type, app::AssetType::Image) {
            self.thumbnail(entry, cx)
        } else {
            None
        };
        let has_thumbnail = thumbnail.is_some();
        let meta = if directory {
            t!("assets.filter.folder").into_owned()
        } else {
            let type_name = type_label(asset_type);
            match entry.size() {
                Some(size) => format!("{type_name} · {}", format_size(size)),
                None => type_name,
            }
        };
        let open_entry = entry.clone();
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        clickable(
            v_flex()
                .id(SharedString::from(format!("asset-cell-{}", path.as_str())))
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .p_2()
                .h(px(GRID_ROW_HEIGHT))
                .bg(colors.surface.panel)
                .rounded(style.radius.md)
                .border(style.border.width)
                .border_color(if selected {
                    colors.border.focus
                } else {
                    colors.border.default
                }),
            true,
        )
        .hover(move |cell| cell.bg(colors.surface.panel.blend(colors.state.hover)))
        .active(move |cell| cell.bg(colors.surface.panel.blend(colors.state.pressed)))
        .on_click(cx.listener(move |view, event, window, cx| {
            view.activate(open_entry.clone(), double_clicked(event), window, cx);
        }))
        .child(
            div()
                .w_full()
                .h(px(110.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(style.radius.sm)
                .bg(colors.surface.sunken)
                .text_color(colors.text.muted)
                .overflow_hidden()
                .when_some(thumbnail, |frame, image| {
                    frame.child(img(image).size_full().object_fit(ObjectFit::Cover))
                })
                .when(!has_thumbnail, |frame| {
                    frame.child(Icon::new(asset_type_icon(asset_type)).small())
                }),
        )
        .child(
            typography(Label::new(name), TypographyRole::Caption, size, cx)
                .font_weight(FontWeight::MEDIUM)
                .truncate(),
        )
        .child(
            typography(Label::new(meta), TypographyRole::Caption, size, cx)
                .text_color(colors.text.muted)
                .truncate(),
        )
        .into_any_element()
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected = self
            .selected
            .as_ref()
            .and_then(|path| self.entries.iter().find(|entry| entry.path() == path))
            .cloned();
        let has_selection = selected.is_some();
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        let panel = colors.surface.panel;
        let border = colors.border.default;
        let muted = colors.text.muted;
        let radius = style.radius.md;
        let border_width = style.border.width;
        let padding = style.space.panel_padding;
        v_flex()
            .id("asset-detail")
            .w(px(260.0))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .gap(px(12.))
            .p(padding)
            .bg(panel)
            .border(border_width)
            .border_color(border)
            .rounded(radius)
            .overflow_y_scroll()
            .when_some(selected, |panel, entry| {
                panel.child(self.render_detail_body(&entry, cx))
            })
            .when(!has_selection, |panel| {
                panel.child(
                    typography(
                        Label::new(t!("assets.detail.empty")),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(muted),
                )
            })
            .into_any_element()
    }

    fn render_detail_body(&self, entry: &app::AssetEntry, cx: &mut Context<Self>) -> AnyElement {
        let asset_type = entry.asset_type();
        let thumbnail = if matches!(asset_type, app::AssetType::Image) {
            self.thumbnail(entry, cx)
        } else {
            None
        };
        let theme = cx.global::<AppTheme>();
        let colors = &theme.colors;
        let style = &theme.style;
        let size = style.default_size;
        let has_thumbnail = thumbnail.is_some();
        let previewable = matches!(asset_type, app::AssetType::Image | app::AssetType::Video);
        let directory = matches!(asset_type, app::AssetType::Directory);
        let open_entry = entry.clone();
        let add_entry = entry.clone();
        let enter_entry = entry.clone();
        let reveal_entry = entry.clone();
        let delete_entry = entry.clone();
        let view = cx.weak_entity();
        let menu = icon_button(
            "assets-detail-menu",
            Icon::new(IconName::Ellipsis),
            t!("projects.card.more"),
            true,
            cx,
        )
        .xsmall()
        .dropdown_menu({
            let view = view.clone();
            let reveal_entry = reveal_entry.clone();
            let delete_entry = delete_entry.clone();
            move |menu, _, cx| {
                let reveal_view = view.clone();
                let reveal_target = reveal_entry.clone();
                let delete_view = view.clone();
                let delete_target = delete_entry.clone();
                menu.item(menu_item(t!("assets.action.reveal"), true, cx).on_click(
                    move |_, _, cx| {
                        if let Some(view) = reveal_view.upgrade() {
                            view.update(cx, |view, cx| {
                                view.reveal(reveal_target.clone(), cx);
                            });
                        }
                    },
                ))
                .item(
                    danger_menu_item(t!("assets.action.delete"), true, cx).on_click(
                        move |_, window, cx| {
                            if let Some(view) = delete_view.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.delete(delete_target.clone(), window, cx);
                                });
                            }
                        },
                    ),
                )
            }
        });
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        typography(
                            Label::new(entry.name().to_owned()),
                            TypographyRole::Control,
                            size,
                            cx,
                        )
                        .font_weight(FontWeight::MEDIUM)
                        .truncate(),
                    )
                    .child(menu),
            )
            .child(
                div()
                    .w_full()
                    .h(px(150.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(style.radius.sm)
                    .bg(colors.surface.sunken)
                    .text_color(colors.text.muted)
                    .overflow_hidden()
                    .when_some(thumbnail, |frame, image| {
                        frame.child(img(image).size_full().object_fit(ObjectFit::Cover))
                    })
                    .when(!has_thumbnail, |frame| {
                        frame.child(Icon::new(asset_type_icon(asset_type)).small())
                    }),
            )
            .child(detail_row(
                t!("assets.detail.type").into_owned(),
                type_label(asset_type),
                cx,
            ))
            .when_some(entry.size(), |body, size| {
                body.child(detail_row(
                    t!("assets.detail.size").into_owned(),
                    format_size(size),
                    cx,
                ))
            })
            .when_some(format_modified(entry.modified_ms()), |body, text| {
                body.child(detail_row(
                    t!("assets.detail.modified").into_owned(),
                    text,
                    cx,
                ))
            })
            .child(detail_row(
                t!("assets.detail.location").into_owned(),
                entry.path().as_str().to_owned(),
                cx,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .when(previewable, |row| {
                        row.child(
                            action_button("assets-detail-preview", true, cx)
                                .outline()
                                .label(t!("assets.action.preview"))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.open_entry(open_entry.clone(), window, cx);
                                })),
                        )
                    })
                    .when(directory, |row| {
                        row.child(
                            action_button("assets-detail-open", true, cx)
                                .outline()
                                .label(t!("assets.action.open"))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.activate(enter_entry.clone(), true, window, cx);
                                })),
                        )
                    })
                    .child(
                        action_button("assets-detail-add", true, cx)
                            .ghost()
                            .label(t!("assets.action.add_to_canvas"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.add_to_canvas(add_entry.clone(), window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn delete_asset_async(
    handle: app::AppHandle,
    path: app::AssetPath,
    recursive: bool,
    view: WeakEntity<AssetLibraryView>,
    cx: &mut App,
) {
    cx.spawn(
        async move |cx| match handle.delete_asset(&path, recursive).await {
            Ok(()) => {
                if let Some(view) = view.upgrade() {
                    cx.update(|cx| {
                        view.update(cx, |view, cx| {
                            view.selected = None;
                            view.reload(cx);
                            cx.notify();
                        });
                    });
                }
            }
            Err(error) => {
                logging::warn!(error.code = %error.code(), "asset deletion failed");
                cx.update(|cx| ErrorCenter::report("assets.delete", error, cx));
            }
        },
    )
    .detach();
}

fn filler_cell() -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .p_2()
        .border(px(1.))
        .border_color(gpui_kit::transparent_white())
        .into_any_element()
}

fn detail_row(label: String, value: String, cx: &App) -> AnyElement {
    let theme = cx.global::<AppTheme>();
    let size = theme.style.default_size;
    h_flex()
        .w_full()
        .min_w_0()
        .gap_4()
        .justify_between()
        .child(
            typography(Label::new(label), TypographyRole::Eyebrow, size, cx)
                .text_color(theme.colors.text.muted)
                .flex_shrink_0(),
        )
        .child(
            typography(Label::new(value), TypographyRole::Caption, size, cx)
                .min_w_0()
                .truncate(),
        )
        .into_any_element()
}

impl gpui_kit::EventEmitter<Navigate> for AssetLibraryView {}

impl Render for AssetLibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<AppTheme>();
        let size = theme.style.default_size;
        let panel = theme.colors.surface.panel;
        let border = theme.colors.border.default;
        let border_width = theme.style.border.width;
        let radius = theme.style.radius.lg;
        let muted = theme.colors.text.muted;
        let empty = Empty::new()
            .border_0()
            .header(
                EmptyHeader::new()
                    .media(
                        EmptyMedia::new()
                            .with_variant(EmptyMediaVariant::Icon)
                            .child(Icon::new(IconName::Images).small()),
                    )
                    .description(
                        EmptyDescription::new().child(
                            typography(
                                Label::new(t!("assets.empty")),
                                TypographyRole::Caption,
                                size,
                                cx,
                            )
                            .text_color(muted),
                        ),
                    ),
            )
            .child(
                action_button("assets-empty-import", true, cx)
                    .primary()
                    .icon(Icon::new(IconName::FilePlus))
                    .label(t!("assets.action.import"))
                    .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
            );
        let content = if self.visible.is_empty() {
            v_flex()
                .w_full()
                .h(px(402.))
                .items_center()
                .justify_center()
                .bg(panel)
                .border(border_width)
                .border_color(border)
                .rounded(radius)
                .child(empty)
                .into_any_element()
        } else {
            v_virtual_list(
                cx.entity(),
                "assets-grid",
                self.rows.clone(),
                |view, range, _window, cx| view.render_grid_rows(range, cx),
            )
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_2()
            .into_any_element()
        };
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_4()
            .child(typography(
                Label::new(t!("assets.title")),
                TypographyRole::PageTitle,
                size,
                cx,
            ))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        action_button("assets-new-folder", true, cx)
                            .outline()
                            .icon(Icon::new(IconName::FolderPlus))
                            .label(t!("assets.action.new_folder"))
                            .on_click(cx.listener(|this, _, _, cx| this.create_folder(cx))),
                    )
                    .child(
                        action_button("assets-import", true, cx)
                            .primary()
                            .icon(Icon::new(IconName::FilePlus))
                            .label(t!("assets.action.import"))
                            .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
                    ),
            );
        let content_column = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_3()
            .child(self.render_toolbar(window, cx))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(self.render_breadcrumb(cx))
                    .child(
                        typography(
                            Label::new(t!("assets.count.items", count = self.visible.len())),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .text_color(muted),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .gap(px(16.))
                    .child(content)
                    .when(self.show_detail_panel(), |row| {
                        row.child(self.render_detail(cx))
                    }),
            )
            .when(self.cursor.is_some(), |column| {
                column.child(
                    action_button("assets-load-more", true, cx)
                        .ghost()
                        .label(t!("assets.action.load_more"))
                        .on_click(cx.listener(|this, _, _, cx| this.load_more(cx))),
                )
            })
            .when(!self.sidebar, |column| {
                column.child(
                    typography(
                        Label::new(t!("assets.detail.drag_hint")),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(muted),
                )
            });
        if self.sidebar {
            v_flex()
                .id("assets-page")
                .size_full()
                .min_h_0()
                .p_2()
                .child(content_column)
        } else {
            v_flex()
                .id("assets-page")
                .size_full()
                .min_h_0()
                .pt(px(48.))
                .px(px(48.))
                .pb(px(40.))
                .gap(px(20.))
                .child(header)
                .child(
                    h_flex()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .items_stretch()
                        .gap(px(16.))
                        .when(self.show_folder_panel(), |row| {
                            row.child(self.render_folder_panel(cx))
                        })
                        .child(content_column),
                )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{thumbnail_rows, unique_folder_name};

    #[test]
    fn folder_names_are_unique() {
        assert_eq!(unique_folder_name(&[], "Folder"), "Folder");
        assert_eq!(unique_folder_name(&["Folder"], "Folder"), "Folder 2");
        assert_eq!(
            unique_folder_name(&["Folder", "Folder 2"], "Folder"),
            "Folder 3"
        );
        assert_eq!(unique_folder_name(&["folder"], "Folder"), "Folder 2");
        assert_eq!(unique_folder_name(&["Other"], "Folder"), "Folder");
    }

    #[test]
    fn thumbnail_rows_cover_visible_rows_and_one_screen_more() {
        assert_eq!(thumbnail_rows(0..3, 10), 0..6);
        assert_eq!(thumbnail_rows(4..7, 10), 1..10);
        assert_eq!(thumbnail_rows(0..2, 3), 0..3);
        assert_eq!(thumbnail_rows(8..10, 10), 6..10);
        assert_eq!(thumbnail_rows(0..0, 10), 0..0);
    }
}
