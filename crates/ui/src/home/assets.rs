use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, v_virtual_list};
use gpui_kit::component::ActiveTheme;
use gpui_kit::component::breadcrumb::{Breadcrumb, BreadcrumbItem};
use gpui_kit::component::button::{Button, ButtonVariants, DropdownButton};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;

use crate::canvas::node_card::{ThumbnailCache, ThumbnailKey};
use crate::shell::root::{Navigate, Route, control_size};
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const QUERY_DEBOUNCE: Duration = Duration::from_millis(180);
const GRID_COLUMNS: usize = 4;
const GRID_ROW_HEIGHT: f32 = 148.0;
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
            generation: 0,
            _subscriptions: vec![query_subscription],
        };
        let state_subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(event, AppStateEvent::ProjectChanged) {
                this.reload(cx);
            }
        });
        view._subscriptions.push(state_subscription);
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

    fn refresh_visible(&mut self) {
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| self.matches_filter(entry))
            .map(|(index, _)| index)
            .collect();
        let row_count = self.row_count();
        self.rows = Rc::new(vec![Size::new(px(0.0), px(GRID_ROW_HEIGHT)); row_count]);
        if let Some(selected) = &self.selected
            && !self.entries.iter().any(|entry| entry.path() == selected)
        {
            self.selected = None;
        }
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
        if self.sidebar { 2 } else { GRID_COLUMNS }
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
        self.selected = Some(entry.path().clone());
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
                        Button::new("assets-undo-add")
                            .outline()
                            .with_size(control_size(cx))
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
                        window.push_notification(notification, cx);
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
        window.open_alert_dialog(cx, move |alert, _, _| {
            let handle = handle.clone();
            let path = path.clone();
            let view = view.clone();
            alert
                .title(t!("assets.delete.title", name = name).into_owned())
                .description(if recursive {
                    t!("assets.delete.folder_body").into_owned()
                } else {
                    t!("assets.delete.body").into_owned()
                })
                .confirm()
                .ok_text(t!("assets.action.delete"))
                .on_ok(move |_, _, cx| {
                    let handle = handle.clone();
                    let path = path.clone();
                    let view = view.clone();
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
                                logging::warn!(
                                    error.code = %error.code(),
                                    "asset deletion failed"
                                );
                                cx.update(|cx| {
                                    ErrorCenter::report("assets.delete", error, cx);
                                });
                            }
                        },
                    )
                    .detach();
                    true
                })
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

    fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .w_full()
            .gap_2()
            .items_center()
            .child(Input::new(&self.query).flex_1())
            .child(
                Button::new("assets-new-folder")
                    .ghost()
                    .with_size(control_size(cx))
                    .icon(Icon::new(IconName::FolderPlus))
                    .label(t!("assets.action.new_folder"))
                    .on_click(cx.listener(|this, _, _, cx| this.create_folder(cx))),
            )
            .child(
                Button::new("assets-import")
                    .primary()
                    .with_size(control_size(cx))
                    .icon(Icon::new(IconName::FilePlus))
                    .label(t!("assets.action.import"))
                    .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
            )
            .child(self.render_sort(cx))
            .into_any_element()
    }

    fn render_sort(&self, cx: &mut Context<Self>) -> AnyElement {
        let label = SharedString::from(sort_label(self.sort));
        let selected = self.sort;
        let view = cx.weak_entity();
        DropdownButton::new("assets-sort")
            .button(Button::new("assets-sort-label").ghost().label(label))
            .with_size(control_size(cx))
            .dropdown_menu(move |menu, _, _| {
                [
                    app::AssetSort::Name,
                    app::AssetSort::ModifiedNewest,
                    app::AssetSort::Size,
                ]
                .iter()
                .fold(menu, |menu, sort| {
                    let sort = *sort;
                    let view = view.clone();
                    let option_label = SharedString::from(sort_label(sort));
                    menu.item(
                        PopupMenuItem::new(option_label)
                            .checked(selected == sort)
                            .on_click(move |_, _, cx| {
                                if let Some(view) = view.upgrade() {
                                    view.update(cx, |view, cx| view.set_sort(sort, cx));
                                }
                            }),
                    )
                })
            })
            .into_any_element()
    }

    fn render_filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut row = h_flex().flex_wrap().gap_1();
        for (index, filter) in FILTERS.iter().copied().enumerate() {
            let label = SharedString::from(
                t!(
                    "assets.filter.with_count",
                    label = filter_label(filter),
                    count = self.counts.count(filter)
                )
                .into_owned(),
            );
            let selected = self.filter == filter;
            row = row.child(
                Button::new(SharedString::from(format!("assets-filter-{index}")))
                    .map(|button| {
                        if selected {
                            button.primary()
                        } else {
                            button.ghost()
                        }
                    })
                    .with_size(control_size(cx))
                    .label(label)
                    .on_click(cx.listener(move |view, _, _, cx| view.set_filter(filter, cx))),
            );
        }
        row.into_any_element()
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
                cells.push(div().flex_1().into_any_element());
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
            return div().flex_1().into_any_element();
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
        v_flex()
            .id(SharedString::from(format!("asset-cell-{}", path.as_str())))
            .flex_1()
            .min_w_0()
            .gap_1()
            .p_2()
            .h(px(GRID_ROW_HEIGHT))
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if selected {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .map(|cell| {
                if selected {
                    cell.bg(cx.theme().accent)
                } else {
                    cell
                }
            })
            .on_click(cx.listener(move |view, event, window, cx| {
                view.activate(open_entry.clone(), double_clicked(event), window, cx);
            }))
            .child(
                div()
                    .w_full()
                    .h(px(84.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary)
                    .overflow_hidden()
                    .when_some(thumbnail, |frame, image| {
                        frame.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    })
                    .when(!has_thumbnail, |frame| {
                        frame.child(
                            Icon::new(asset_type_icon(asset_type))
                                .with_size(gpui_kit::component::Size::Large),
                        )
                    }),
            )
            .child(Label::new(name).text_sm())
            .child(
                Label::new(meta)
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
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
        v_flex()
            .id("asset-detail")
            .w(px(260.0))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .gap_2()
            .p_3()
            .border_l_1()
            .border_color(cx.theme().border)
            .overflow_y_scroll()
            .when_some(selected, |panel, entry| {
                panel.child(self.render_detail_body(&entry, cx))
            })
            .when(!has_selection, |panel| {
                panel.child(
                    Label::new(t!("assets.detail.empty"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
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
        let has_thumbnail = thumbnail.is_some();
        let previewable = matches!(asset_type, app::AssetType::Image | app::AssetType::Video);
        let directory = matches!(asset_type, app::AssetType::Directory);
        let open_entry = entry.clone();
        let add_entry = entry.clone();
        let reveal_entry = entry.clone();
        let delete_entry = entry.clone();
        let enter_entry = entry.clone();
        v_flex()
            .gap_2()
            .child(
                div()
                    .w_full()
                    .h(px(150.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary)
                    .overflow_hidden()
                    .when_some(thumbnail, |frame, image| {
                        frame.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    })
                    .when(!has_thumbnail, |frame| {
                        frame.child(Icon::new(asset_type_icon(asset_type)))
                    }),
            )
            .child(Label::new(entry.name().to_owned()).text_sm())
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
                            Button::new("assets-detail-preview")
                                .ghost()
                                .with_size(control_size(cx))
                                .label(t!("assets.action.preview"))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.open_entry(open_entry.clone(), window, cx);
                                })),
                        )
                    })
                    .when(directory, |row| {
                        row.child(
                            Button::new("assets-detail-open")
                                .ghost()
                                .with_size(control_size(cx))
                                .label(t!("assets.action.open"))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.activate(enter_entry.clone(), true, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("assets-detail-add")
                            .primary()
                            .with_size(control_size(cx))
                            .label(t!("assets.action.add_to_canvas"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.add_to_canvas(add_entry.clone(), window, cx);
                            })),
                    )
                    .child(
                        Button::new("assets-detail-reveal")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("assets.action.reveal"))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.reveal(reveal_entry.clone(), cx);
                            })),
                    )
                    .child(
                        Button::new("assets-detail-delete")
                            .ghost()
                            .with_size(control_size(cx))
                            .label(t!("assets.action.delete"))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.delete(delete_entry.clone(), window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn detail_row(label: String, value: String, cx: &App) -> AnyElement {
    v_flex()
        .gap_1()
        .child(
            Label::new(label)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .child(Label::new(value).text_sm())
        .into_any_element()
}

impl gpui_kit::EventEmitter<Navigate> for AssetLibraryView {}

impl Render for AssetLibraryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.visible.is_empty() {
            v_flex()
                .flex_1()
                .h_full()
                .gap_2()
                .items_center()
                .justify_center()
                .child(Label::new(t!("assets.empty")).text_sm())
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
        v_flex()
            .id("assets-page")
            .size_full()
            .min_h_0()
            .gap_3()
            .when(self.sidebar, |page| page.p_2())
            .when(!self.sidebar, |page| page.p_4())
            .when(!self.sidebar, |page| {
                page.child(Label::new(t!("assets.title")).text_2xl())
            })
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(self.render_breadcrumb(cx))
                    .child(
                        Label::new(t!("assets.count.items", count = self.visible.len()))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(self.render_filters(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .child(content)
                    .when(self.selected.is_some(), |row| {
                        row.child(self.render_detail(cx))
                    }),
            )
            .when(self.cursor.is_some(), |page| {
                page.child(
                    Button::new("assets-load-more")
                        .ghost()
                        .with_size(control_size(cx))
                        .label(t!("assets.action.load_more"))
                        .on_click(cx.listener(|this, _, _, cx| this.load_more(cx))),
                )
            })
            .when(!self.sidebar, |page| {
                page.child(
                    Label::new(t!("assets.detail.drag_hint"))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                )
            })
            .when(!self.sidebar, |page| {
                page.child(
                    Button::new("assets-back")
                        .ghost()
                        .with_size(control_size(cx))
                        .label(t!("shell.sidebar.home"))
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(Navigate(Route::Home));
                        })),
                )
            })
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
