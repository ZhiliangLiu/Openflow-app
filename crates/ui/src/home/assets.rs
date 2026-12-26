use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use app::{
    AppError, AssetPath, AssetType, MediaTrashCandidate, MediaTrashRequest, SemanticMediaImport,
    SemanticMediaMount, TrashReason, WorkspacePath,
};
use gpui_kit::assets::IconName;
#[cfg(test)]
use gpui_kit::base::Root;
use gpui_kit::base::{ElementExt as _, ResizableState, Side, h_flex, v_flex};
use gpui_kit::component::breadcrumb::{Breadcrumb, BreadcrumbItem};
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    Disableable as _, Icon, Selectable as _, Sizable as _, Size as ControlSize, WindowExt as _,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Pixels, Render,
    ScrollHandle, SharedString, Size, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, WeakEntity, Window, div, px,
};
use rust_i18n::t;
use theme::{AppTheme, TypographyRole};

use crate::assets::{EmptyArtScene, empty_art_path};
use crate::design::dialog::AppDialogWindowExt as _;
use crate::design::icons::{Concept, asset_type as asset_type_icon, concept};
use crate::design::media::cache::{DecodeTier, ThumbnailCache, ThumbnailRequest};
use crate::design::media::card::Density;
use crate::design::media::frame::{
    MediaFit, MediaFrame, MediaItem, MediaMetadata, MediaSource, MediaState, RevealTarget,
};
use crate::design::media::grid::{MediaGrid, MediaGridState, MediaSortColumn, MediaView};
use crate::design::media::info::MediaInfo;
use crate::design::media::viewer::{MediaViewer, ViewerOpenResult, ViewerOrigin};
use crate::design::overlay_panel::claim_right_details;
use crate::design::toast::Toast;
use crate::design::{
    AppDialog, AppMenu, AppMenuItem, AppSplit, ArtTone, DialogActions, DialogSize, DialogVariant,
    DropZone, EmptyState, EmptyStateVariant, FilterBar, FilterChip, GenerativeArt,
    HoldToConfirmButton, IconButton, InlineAlert, OverlayHeader, OverlayPanel, PageScaffold,
    PageWidth, Row, ScrollRegion, SearchField, SegmentedControl, SegmentedItem, SelectTrigger,
    SelectionBar, SplitPanel, StatusTone, Surface, SurfaceVariant, ToolbarSeparator,
    action_button, action_button_sized, contain_vertical_scroll, link_button,
};
use crate::format;
use crate::home::projects::RevealBatch;
use crate::i18n::localize_error;
use crate::layout::WindowClass;
use crate::shell::root::Navigate;
use crate::state::{AppState, AppStateEvent, ErrorCenter, UiPreferences};

const QUERY_DEBOUNCE: Duration = Duration::from_millis(180);
const GRID_CACHE_BYTES: usize = 134_217_728;
const DETAIL_CACHE_BYTES: usize = 33_554_432;
const FOLDER_PANEL_WIDTH: f32 = 216.0;
const DETAIL_MIN_WIDTH: f32 = 260.0;
const DETAIL_MAX_WIDTH: f32 = 420.0;
const FOLDER_PANEL_MIN_CONTENT: f32 = 900.0;
const DETAIL_SPLIT_MIN_CONTENT: f32 = 1100.0;
const COMPACT_SLOT_WIDTH: f32 = 240.0;
const DETAIL_FRAME_ASPECT: f32 = 4.0 / 3.0;
const VIEW_KEY: &str = "view";
const DENSITY_KEY: &str = "density";
const PAGE_SIZE: usize = 200;
const MAX_LISTED_ENTRIES: usize = 5_000;
const IMPORTS_ROOT: &str = "media/imports";
const OUTPUTS_ROOT: &str = "media/outputs";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MediaSection {
    Imports,
    Outputs,
}

impl MediaSection {
    const ALL: [MediaSection; 2] = [MediaSection::Imports, MediaSection::Outputs];

    fn path(self) -> &'static str {
        match self {
            MediaSection::Imports => IMPORTS_ROOT,
            MediaSection::Outputs => OUTPUTS_ROOT,
        }
    }

    fn label(self) -> SharedString {
        match self {
            MediaSection::Imports => t!("assets.section.imports").into_owned().into(),
            MediaSection::Outputs => t!("assets.section.outputs").into_owned().into(),
        }
    }
}

fn media_section(path: &AssetPath) -> Option<MediaSection> {
    MediaSection::ALL.into_iter().find(|section| {
        path.as_str() == section.path()
            || path
                .as_str()
                .strip_prefix(section.path())
                .is_some_and(|remainder| remainder.starts_with('/'))
    })
}

type DropdownBuilder = Box<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

const FILTERS: [Option<AssetType>; 7] = [
    None,
    Some(AssetType::Image),
    Some(AssetType::Video),
    Some(AssetType::Audio),
    Some(AssetType::Document),
    Some(AssetType::Model3d),
    Some(AssetType::Other),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TypeFilterTone {
    Selected,
    Muted,
    Available,
}

fn type_filter_tone(count: usize, selected: bool) -> TypeFilterTone {
    if selected {
        TypeFilterTone::Selected
    } else if count == 0 {
        TypeFilterTone::Muted
    } else {
        TypeFilterTone::Available
    }
}

fn type_filter_id(filter: Option<AssetType>) -> ElementId {
    let suffix = match filter {
        None => "all",
        Some(AssetType::Image) => "image",
        Some(AssetType::Video) => "video",
        Some(AssetType::Audio) => "audio",
        Some(AssetType::Document) => "document",
        Some(AssetType::Model3d) => "model3d",
        Some(AssetType::Directory) => "directory",
        Some(AssetType::Other) => "other",
        Some(_) => "other",
    };
    ElementId::from(SharedString::from(format!("assets-type-{suffix}")))
}

fn view_mode_id(view: MediaView) -> &'static str {
    match view {
        MediaView::Grid => "assets-view-grid",
        MediaView::Rows => "assets-view-rows",
        MediaView::List => "assets-view-list",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct AssetPreferences {
    view: MediaView,
    density: Density,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AssetTypeCounts {
    image: usize,
    video: usize,
    audio: usize,
    document: usize,
    model3d: usize,
    other: usize,
}

impl AssetTypeCounts {
    fn from_types(types: impl IntoIterator<Item = AssetType>) -> Self {
        let mut counts = Self::default();
        for asset_type in types {
            match asset_type {
                AssetType::Image => counts.image += 1,
                AssetType::Video => counts.video += 1,
                AssetType::Audio => counts.audio += 1,
                AssetType::Document => counts.document += 1,
                AssetType::Model3d => counts.model3d += 1,
                AssetType::Directory => {}
                _ => counts.other += 1,
            }
        }
        counts
    }

    fn from_entries(entries: &[MediaEntry]) -> Self {
        Self::from_types(entries.iter().map(MediaEntry::asset_type))
    }

    fn count(&self, filter: Option<AssetType>) -> usize {
        match filter {
            None => {
                self.image + self.video + self.audio + self.document + self.model3d + self.other
            }
            Some(AssetType::Image) => self.image,
            Some(AssetType::Video) => self.video,
            Some(AssetType::Audio) => self.audio,
            Some(AssetType::Document) => self.document,
            Some(AssetType::Model3d) => self.model3d,
            Some(AssetType::Other) => self.other,
            Some(AssetType::Directory) => 0,
            Some(_) => 0,
        }
    }
}

struct MountOutcome {
    mounted: usize,
    error: Option<AppError>,
    receipt: Option<app::SemanticCanvasReceipt>,
}

async fn mount_media_paths(
    handle: &app::AppHandle,
    canvas: &WorkspacePath,
    paths: &[AssetPath],
) -> MountOutcome {
    if paths.is_empty() {
        return MountOutcome {
            mounted: 0,
            error: None,
            receipt: None,
        };
    }
    let view = match handle.open_semantic_canvas(canvas).await {
        Ok(view) => view,
        Err(error) => {
            return MountOutcome {
                mounted: 0,
                error: Some(error),
                receipt: None,
            };
        }
    };
    let mut requests = Vec::with_capacity(paths.len());
    for (index, path) in paths.iter().enumerate() {
        let offset = index as f64 * 32.0;
        let position = match app::Point::new(offset, offset) {
            Ok(position) => position,
            Err(error) => {
                return MountOutcome {
                    mounted: 0,
                    error: Some(error.into()),
                    receipt: None,
                };
            }
        };
        let media = match WorkspacePath::parse(path.as_str()) {
            Ok(media) => media,
            Err(error) => {
                return MountOutcome {
                    mounted: 0,
                    error: Some(error.into()),
                    receipt: None,
                };
            }
        };
        requests.push(SemanticMediaMount::new(
            canvas.clone(),
            view.revision().clone(),
            media,
            position,
        ));
    }
    match handle
        .mount_semantic_media_batch(requests, Default::default())
        .await
    {
        Ok(receipt) => MountOutcome {
            mounted: paths.len(),
            error: None,
            receipt: Some(receipt),
        },
        Err(error) => MountOutcome {
            mounted: 0,
            error: Some(error),
            receipt: None,
        },
    }
}

#[derive(Clone, Debug)]
struct MediaEntry {
    path: AssetPath,
    name: String,
    asset_type: AssetType,
    size: Option<u64>,
    modified_ms: Option<u64>,
    mime_type: Option<String>,
    revision: Option<app::FileRevision>,
    file_info: Option<app::FileInfo>,
}

impl MediaEntry {
    fn path(&self) -> &AssetPath {
        &self.path
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn asset_type(&self) -> AssetType {
        self.asset_type
    }

    fn size(&self) -> Option<u64> {
        self.size
    }

    fn modified_ms(&self) -> Option<u64> {
        self.modified_ms
    }

    fn mime_type(&self) -> Option<&str> {
        self.mime_type.as_deref()
    }

    fn revision(&self) -> Option<&app::FileRevision> {
        self.revision.as_ref()
    }

    fn file_info(&self) -> Option<&app::FileInfo> {
        self.file_info.as_ref()
    }
}

fn media_asset_type(mime_type: &str, path: &str) -> AssetType {
    if mime_type.starts_with("image/") {
        return AssetType::Image;
    }
    if mime_type.starts_with("video/") {
        return AssetType::Video;
    }
    if mime_type.starts_with("audio/") {
        return AssetType::Audio;
    }
    let extension = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    match extension.as_str() {
        "md" | "markdown" | "txt" | "json" | "xml" | "toml" | "yml" | "yaml" => AssetType::Document,
        "glb" | "gltf" | "obj" | "fbx" | "stl" => AssetType::Model3d,
        _ => AssetType::Other,
    }
}

fn media_entry(entry: &app::ProjectEntry) -> Option<MediaEntry> {
    let name = entry
        .path()
        .as_str()
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())?
        .to_owned();
    let asset_path = AssetPath::parse(entry.path().as_str()).ok()?;
    let asset_type = if entry.is_directory() {
        AssetType::Directory
    } else {
        media_asset_type("", entry.path().as_str())
    };
    Some(MediaEntry {
        path: asset_path,
        name,
        asset_type,
        size: None,
        modified_ms: None,
        mime_type: None,
        revision: None,
        file_info: None,
    })
}

async fn list_media_entries(
    handle: &app::AppHandle,
    directory: &AssetPath,
) -> Result<(Vec<MediaEntry>, bool), AppError> {
    let roots = match media_section(directory) {
        Some(section) if directory.as_str() == section.path() => vec![section.path().to_owned()],
        Some(_) => vec![directory.as_str().to_owned()],
        None => MediaSection::ALL
            .into_iter()
            .map(|section| section.path().to_owned())
            .collect(),
    };
    let mut entries = Vec::new();
    let mut truncated = false;
    for root in roots {
        let path = WorkspacePath::parse(&root)?;
        let listed = match handle.list_project_entries(&path).await {
            Ok(listed) => listed,
            Err(error) if error.code().as_str() == "workspace.not_found" => continue,
            Err(error) => return Err(error),
        };
        for entry in listed {
            if entries.len() >= MAX_LISTED_ENTRIES {
                truncated = true;
                break;
            }
            if let Some(entry) = media_entry(&entry) {
                entries.push(entry);
            }
        }
        if truncated {
            break;
        }
    }
    entries.sort_by_key(|entry| entry.name.to_lowercase());
    Ok((entries, truncated))
}

fn apply_project_file_source(entry: &mut MediaEntry, source: &app::ProjectFileSource) {
    entry.asset_type = media_asset_type(source.mime_type(), entry.path.as_str());
    entry.size = Some(source.size());
    entry.modified_ms = Some(source.modified_ms());
    entry.mime_type = Some(source.mime_type().to_owned());
    entry.revision = source.revision().cloned();
    entry.file_info = Some(source.info().clone());
}

fn filter_label(filter: Option<AssetType>) -> SharedString {
    let key = match filter {
        None => "assets.filter.all",
        Some(AssetType::Image) => "assets.filter.image",
        Some(AssetType::Video) => "assets.filter.video",
        Some(AssetType::Audio) => "assets.filter.audio",
        Some(AssetType::Document) => "assets.filter.document",
        Some(AssetType::Model3d) => "assets.filter.model3d",
        Some(AssetType::Directory) => "assets.filter.folder",
        Some(AssetType::Other) => "assets.filter.other",
        Some(_) => "assets.filter.other",
    };
    t!(key).into_owned().into()
}

fn sort_label(column: MediaSortColumn) -> SharedString {
    let key = match column {
        MediaSortColumn::Name => "assets.sort.name",
        MediaSortColumn::Modified => "assets.sort.modified",
        MediaSortColumn::Size => "assets.sort.size",
        MediaSortColumn::Type => "assets.sort.type",
        MediaSortColumn::Extent => "assets.sort.extent",
    };
    t!(key).into_owned().into()
}

fn default_sort_descending(column: MediaSortColumn) -> bool {
    matches!(column, MediaSortColumn::Modified | MediaSortColumn::Size)
}

fn type_order(asset_type: AssetType) -> usize {
    match asset_type {
        AssetType::Directory => 0,
        AssetType::Image => 1,
        AssetType::Video => 2,
        AssetType::Audio => 3,
        AssetType::Document => 4,
        AssetType::Model3d => 5,
        AssetType::Other => 6,
        _ => 7,
    }
}

#[derive(Clone, Copy, Debug)]
struct SortRow<'a> {
    name: &'a str,
    path: &'a str,
    asset_type: AssetType,
    size: Option<u64>,
    modified_ms: Option<u64>,
    dimensions: Option<(u32, u32)>,
}

fn sort_row(entry: &MediaEntry) -> SortRow<'_> {
    SortRow {
        name: entry.name(),
        path: entry.path().as_str(),
        asset_type: entry.asset_type(),
        size: entry.size(),
        modified_ms: entry.modified_ms(),
        dimensions: None,
    }
}

fn ordered_option<T: Ord>(
    left: Option<T>,
    right: Option<T>,
    descending: bool,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (left, right) {
        (Some(left), Some(right)) => {
            if descending {
                right.cmp(&left)
            } else {
                left.cmp(&right)
            }
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare_sort_rows(
    left: &SortRow<'_>,
    right: &SortRow<'_>,
    column: MediaSortColumn,
    descending: bool,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let directory = right
        .asset_type
        .eq(&AssetType::Directory)
        .cmp(&left.asset_type.eq(&AssetType::Directory));
    if directory != Ordering::Equal {
        return directory;
    }
    let primary = match column {
        MediaSortColumn::Name => {
            let ordering = left.name.to_lowercase().cmp(&right.name.to_lowercase());
            if descending {
                ordering.reverse()
            } else {
                ordering
            }
        }
        MediaSortColumn::Modified => {
            ordered_option(left.modified_ms, right.modified_ms, descending)
        }
        MediaSortColumn::Size => ordered_option(left.size, right.size, descending),
        MediaSortColumn::Type => {
            let ordering = type_order(left.asset_type).cmp(&type_order(right.asset_type));
            if descending {
                ordering.reverse()
            } else {
                ordering
            }
        }
        MediaSortColumn::Extent => ordered_option(
            left.dimensions
                .map(|(width, height)| width as u64 * height as u64),
            right
                .dimensions
                .map(|(width, height)| width as u64 * height as u64),
            descending,
        ),
    };
    primary
        .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        .then_with(|| left.path.cmp(right.path))
}

#[derive(Clone, Debug)]
struct AssetRef {
    id: ElementId,
    path: AssetPath,
    name: String,
    directory: bool,
    revision: Option<app::FileRevision>,
    file_info: Option<app::FileInfo>,
}

impl AssetRef {
    fn from_entry(entry: &MediaEntry) -> Self {
        Self {
            id: entry_id(entry.path()),
            path: entry.path().clone(),
            name: entry.name().to_owned(),
            directory: entry.asset_type() == AssetType::Directory,
            revision: entry.revision().cloned(),
            file_info: entry.file_info().cloned(),
        }
    }

    fn is_root(&self) -> bool {
        self.path.as_str().is_empty()
    }
}

fn entry_id(path: &AssetPath) -> ElementId {
    ElementId::from(SharedString::from(path.as_str().to_owned()))
}

fn frozen_targets(
    selected: &[ElementId],
    lookup: impl FnMut(&ElementId) -> Option<AssetRef>,
    bulk: bool,
) -> Vec<AssetRef> {
    selected
        .iter()
        .filter_map(lookup)
        .filter(|target| !target.is_root())
        .filter(|target| !bulk || !target.directory)
        .collect()
}

fn scope_matches(
    targets: &[AssetRef],
    current: &AssetPath,
    selected: &[ElementId],
    lookup: impl FnMut(&ElementId) -> Option<AssetRef>,
) -> bool {
    if targets.is_empty() || targets.iter().any(AssetRef::is_root) {
        return false;
    }
    let prefix = current.as_str();
    if targets.iter().any(|target| {
        !prefix.is_empty()
            && !(target.path.as_str() == prefix
                || target.path.as_str().starts_with(&format!("{prefix}/")))
    }) {
        return false;
    }
    let current_targets: Vec<AssetRef> = selected.iter().filter_map(lookup).collect();
    if current_targets.len() != targets.len() {
        return false;
    }
    targets.iter().all(|expected| {
        current_targets
            .iter()
            .any(|target| target.id == expected.id && target.path == expected.path)
    })
}

async fn freeze_delete_identity(
    handle: &app::AppHandle,
    targets: Vec<AssetRef>,
) -> Result<Vec<AssetRef>, AppError> {
    let mut frozen = Vec::with_capacity(targets.len());
    for mut target in targets {
        if target.directory || target.revision.is_some() || target.file_info.is_some() {
            frozen.push(target);
            continue;
        }
        let path = WorkspacePath::parse(target.path.as_str())?;
        let source = handle.project_file_source(&path).await?;
        target.revision = source.revision().cloned();
        target.file_info = Some(source.info().clone());
        frozen.push(target);
    }
    Ok(frozen)
}

fn retain_visible(selected: &mut Vec<ElementId>, visible: &[ElementId]) {
    selected.retain(|id| visible.contains(id));
}

fn selection_mode_after(previous: bool, ids: &[ElementId]) -> bool {
    if ids.is_empty() {
        false
    } else if ids.len() >= 2 {
        true
    } else {
        previous
    }
}

fn selection_mode_after_refresh(
    selection_mode: bool,
    had_selection: bool,
    remaining: usize,
) -> bool {
    selection_mode && !(had_selection && remaining == 0)
}

#[derive(Clone, Debug)]
struct PageState<Cursor> {
    generation: u64,
    cursor: Option<Cursor>,
    loaded_cursor: Option<Cursor>,
    truncated: bool,
}

impl<Cursor> Default for PageState<Cursor> {
    fn default() -> Self {
        Self {
            generation: 0,
            cursor: None,
            loaded_cursor: None,
            truncated: false,
        }
    }
}

impl<Cursor: Clone + PartialEq> PageState<Cursor> {
    fn begin(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.cursor = None;
        self.loaded_cursor = None;
        self.truncated = false;
        self.generation
    }

    fn accept_first(&mut self, generation: u64, next: Option<Cursor>, truncated: bool) -> bool {
        if generation != self.generation {
            return false;
        }
        self.cursor = next;
        self.loaded_cursor = None;
        self.truncated = truncated;
        true
    }
}

#[derive(Default)]
struct PreferenceQueue {
    pending: Option<AssetPreferences>,
    saving: bool,
    serial: u64,
}

impl PreferenceQueue {
    fn record(&mut self, preferences: AssetPreferences) {
        self.serial = self.serial.saturating_add(1);
        self.pending = Some(preferences);
    }

    fn begin_save(&mut self) -> Option<AssetPreferences> {
        if self.saving {
            return None;
        }
        let pending = self.pending.take()?;
        self.saving = true;
        Some(pending)
    }

    fn finish(&mut self, sent: AssetPreferences, succeeded: bool) -> bool {
        self.saving = false;
        if !succeeded && self.pending.is_none() {
            self.pending = Some(sent);
            return false;
        }
        self.pending.is_some()
    }
}

fn preference_path(key: &str) -> Vec<String> {
    vec![
        "settings".to_owned(),
        "ui".to_owned(),
        "assets".to_owned(),
        key.to_owned(),
    ]
}

fn preference_patch(preferences: AssetPreferences) -> app::SettingsPatch {
    app::SettingsPatch::default()
        .with_path(
            preference_path(VIEW_KEY),
            serde_json::Value::String(view_key(preferences.view).to_owned()),
        )
        .with_path(
            preference_path(DENSITY_KEY),
            serde_json::Value::String(density_key(preferences.density).to_owned()),
        )
}

fn view_key(view: MediaView) -> &'static str {
    match view {
        MediaView::Grid => "grid",
        MediaView::Rows => "rows",
        MediaView::List => "list",
    }
}

fn density_key(density: Density) -> &'static str {
    match density {
        Density::Compact => "compact",
        Density::Standard => "standard",
        Density::Comfortable => "comfortable",
    }
}

fn view_from_key(key: &str) -> Option<MediaView> {
    match key {
        "grid" => Some(MediaView::Grid),
        "rows" => Some(MediaView::Rows),
        "list" => Some(MediaView::List),
        _ => None,
    }
}

fn density_from_key(key: &str) -> Option<Density> {
    match key {
        "compact" => Some(Density::Compact),
        "standard" => Some(Density::Standard),
        "comfortable" => Some(Density::Comfortable),
        _ => None,
    }
}

fn decode_preferences(values: &serde_json::Map<String, serde_json::Value>) -> AssetPreferences {
    let assets = values
        .get("settings")
        .and_then(|settings| settings.get("ui"))
        .and_then(|ui| ui.get("assets"));
    AssetPreferences {
        view: assets
            .and_then(|assets| assets.get(VIEW_KEY))
            .and_then(serde_json::Value::as_str)
            .and_then(view_from_key)
            .unwrap_or_default(),
        density: assets
            .and_then(|assets| assets.get(DENSITY_KEY))
            .and_then(serde_json::Value::as_str)
            .and_then(density_from_key)
            .unwrap_or_default(),
    }
}

async fn persist_preferences(
    handle: app::AppHandle,
    preferences: AssetPreferences,
) -> Result<(), AppError> {
    let mut settings = handle.settings().await?;
    let mut revision = settings.revision().clone();
    let mut last_error = None;
    for attempt in 0..3 {
        let result = handle
            .update_settings(revision.clone(), preference_patch(preferences))
            .await;
        match result {
            Ok(_) => return Ok(()),
            Err(error) => {
                let conflict = error.code().as_str() == "app.conflict";
                if conflict && attempt < 2 {
                    settings = handle.settings().await?;
                    revision = settings.revision().clone();
                    last_error = Some(error);
                    continue;
                }
                return Err(error);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| AppError::new(app::ErrorCode::from_static("app.conflict"))))
}

fn metadata_for(entry: &MediaEntry) -> MediaMetadata {
    let mut metadata = MediaMetadata::default();
    if let Some(bytes) = entry.size() {
        metadata = metadata.bytes(bytes);
    }
    if let Some(modified) = entry.modified_ms() {
        metadata = metadata.modified_ms(modified);
    }
    metadata
}

fn project_media_source(entry: &MediaEntry) -> MediaSource {
    match WorkspacePath::parse(entry.path().as_str()) {
        Ok(path) => MediaSource::ProjectFile(path),
        Err(_) => MediaSource::Placeholder(MediaState::Broken),
    }
}

fn media_item(entry: &MediaEntry) -> MediaItem {
    let source = match entry.asset_type() {
        AssetType::Directory => MediaSource::Placeholder(MediaState::Ready),
        _ => project_media_source(entry),
    };
    let item = MediaItem::new(
        entry_id(entry.path()),
        entry.name().to_owned(),
        entry.asset_type(),
        source,
    )
    .revision(entry.modified_ms().unwrap_or_default())
    .metadata(metadata_for(entry));
    match WorkspacePath::parse(entry.path().as_str()) {
        Ok(path) => item.reveal_target(RevealTarget::ProjectFile(path)),
        Err(_) => item,
    }
}

fn viewer_sequence(items: &[MediaItem], selected: &ElementId) -> Option<(Vec<MediaItem>, usize)> {
    let media: Vec<MediaItem> = items
        .iter()
        .filter(|item| {
            matches!(
                item.asset_type(),
                AssetType::Image | AssetType::Video | AssetType::Audio
            )
        })
        .cloned()
        .collect();
    let index = media.iter().position(|item| item.id() == selected)?;
    Some((media, index))
}

fn supports_bulk_canvas(entry: &MediaEntry) -> bool {
    if entry.asset_type() == AssetType::Directory {
        return false;
    }
    match entry.mime_type().unwrap_or_default() {
        mime if mime.starts_with("image/") => true,
        mime if mime.starts_with("audio/") => true,
        mime if mime.starts_with("video/") => true,
        mime if mime.starts_with("text/") => true,
        "application/json" | "application/xml" | "text/javascript" => true,
        _ => false,
    }
}

fn import_feedback(_imported: usize, failed: usize) -> Option<&'static str> {
    (failed > 0).then_some("assets.import.skipped")
}

fn retained_notice(count: usize) -> Option<String> {
    (count > 0).then(|| {
        let key = if count == 1 {
            "assets.notice.retained_one"
        } else {
            "assets.notice.retained"
        };
        t!(key, count = format::integer(count as i64)).into_owned()
    })
}

#[derive(Clone, Copy, Default)]
struct MeasuredGeometry {
    root: Option<Bounds<Pixels>>,
    body: Option<Bounds<Pixels>>,
    scale_factor: f32,
}

fn schedule_geometry(
    view: WeakEntity<AssetLibraryView>,
    pending: Rc<Cell<bool>>,
    window: &mut Window,
    cx: &mut App,
) {
    if pending.replace(true) {
        return;
    }
    window.defer(cx, move |window, cx| {
        pending.set(false);
        let result = view.update(cx, |view, cx| view.settle_geometry(window, cx));
        if let Err(error) = result {
            logging::debug!(reason = ?error, "asset geometry update dropped");
        }
    });
}

pub struct AssetLibraryView {
    app_state: Entity<AppState>,
    project_directory: Option<PathBuf>,
    sidebar: bool,
    active: bool,
    query: Entity<InputState>,
    _query_task: Option<Task<()>>,
    reveal: RevealBatch,
    reveal_on_load: bool,
    grid_cache: Entity<ThumbnailCache>,
    details_cache: Entity<ThumbnailCache>,
    grid_state: Entity<MediaGridState>,
    split_state: Entity<ResizableState>,
    entries: Vec<MediaEntry>,
    child_entries: Vec<MediaEntry>,
    page: PageState<()>,
    visible_limit: usize,
    metadata_loading: bool,
    metadata_failed: HashSet<AssetPath>,
    loading: bool,
    appending: bool,
    no_project: bool,
    load_error: Option<AppError>,
    append_error: Option<AppError>,
    folder_error: Option<AppError>,
    import_error: Option<SharedString>,
    viewer_error: bool,
    viewer_reveal: Option<AssetPath>,
    current: AssetPath,
    filter: Option<AssetType>,
    sort_column: MediaSortColumn,
    sort_descending: bool,
    view: MediaView,
    density: Density,
    selected: Vec<ElementId>,
    selection_mode: bool,
    delete_in_flight: bool,
    view_model: Arc<[MediaItem]>,
    matched_count: usize,
    counts: AssetTypeCounts,
    preferences: AssetPreferences,
    preference_queue: PreferenceQueue,
    preference_loading: bool,
    preference_error: bool,
    content_width: Pixels,
    body_width: Pixels,
    content_height: Pixels,
    split: bool,
    detail_open: bool,
    exiting_details: Option<Vec<MediaEntry>>,
    detail_width: Pixels,
    detail_frame: Option<Size<Pixels>>,
    measured: Rc<RefCell<MeasuredGeometry>>,
    geometry_pending: Rc<Cell<bool>>,
    collection_focus: FocusHandle,
    folder_focus: FocusHandle,
    detail_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl AssetLibraryView {
    pub fn new_page(
        app_state: Entity<AppState>,
        _prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(app_state, false, true, window, cx)
    }

    pub fn new_sidebar_browser(
        app_state: Entity<AppState>,
        _prefs: Entity<UiPreferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(app_state, true, true, window, cx)
    }

    pub(crate) fn new_sidebar(
        app_state: Entity<AppState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(app_state, true, false, window, cx)
    }

    fn new(
        app_state: Entity<AppState>,
        sidebar: bool,
        active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let handle = app_state.read(cx).handle().clone();
        let project_directory = app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let query = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("assets.search.placeholder").into_owned())
        });
        let query_subscription = cx.subscribe_in(&query, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule_query(window, cx);
            }
        });
        let grid_cache = cx.new(|cx| ThumbnailCache::new(handle.clone(), GRID_CACHE_BYTES, cx));
        let details_cache = cx.new(|cx| ThumbnailCache::new(handle, DETAIL_CACHE_BYTES, cx));
        let grid_state = cx.new(|cx| MediaGridState::new(grid_cache.clone(), cx));
        let grid_subscription = cx.observe(&grid_cache, |_, _, cx| cx.notify());
        let grid_state_subscription = cx.observe(&grid_state, |this, _, cx| {
            this.schedule_load_more(cx);
            cx.notify();
        });
        let details_subscription = cx.observe(&details_cache, |_, _, cx| cx.notify());
        let split_state = cx.new(|_| ResizableState::default());
        let collection_focus = grid_state.read(cx).root_focus();
        let detail_width = cx.global::<AppTheme>().style.layout.activity_width;
        let mut view = Self {
            app_state: app_state.clone(),
            project_directory,
            sidebar,
            active,
            query,
            _query_task: None,
            reveal: RevealBatch::default(),
            reveal_on_load: false,
            grid_cache,
            details_cache,
            grid_state,
            split_state,
            entries: Vec::new(),
            child_entries: Vec::new(),
            page: PageState::default(),
            visible_limit: PAGE_SIZE,
            metadata_loading: false,
            metadata_failed: HashSet::new(),
            loading: false,
            appending: false,
            no_project: false,
            load_error: None,
            append_error: None,
            folder_error: None,
            import_error: None,
            viewer_error: false,
            viewer_reveal: None,
            current: AssetPath::root(),
            filter: None,
            sort_column: MediaSortColumn::Name,
            sort_descending: false,
            view: MediaView::Grid,
            density: if sidebar {
                Density::Compact
            } else {
                Density::default()
            },
            selected: Vec::new(),
            selection_mode: false,
            delete_in_flight: false,
            view_model: Arc::from(Vec::<MediaItem>::new()),
            matched_count: 0,
            counts: AssetTypeCounts::default(),
            preferences: AssetPreferences::default(),
            preference_queue: PreferenceQueue::default(),
            preference_loading: false,
            preference_error: false,
            content_width: px(0.),
            body_width: px(0.),
            content_height: px(0.),
            split: false,
            detail_open: false,
            exiting_details: None,
            detail_width,
            detail_frame: None,
            measured: Rc::new(RefCell::new(MeasuredGeometry::default())),
            geometry_pending: Rc::new(Cell::new(false)),
            collection_focus,
            folder_focus: cx.focus_handle(),
            detail_focus: cx.focus_handle(),
            _subscriptions: vec![
                query_subscription,
                grid_subscription,
                grid_state_subscription,
                details_subscription,
            ],
        };
        let state_subscription = cx.subscribe(&app_state, |this, _, event: &AppStateEvent, cx| {
            if matches!(
                event,
                AppStateEvent::ProjectChanged | AppStateEvent::SnapshotReplaced
            ) {
                this.sync_project(cx);
                this.reload(cx);
            } else if matches!(
                event,
                AppStateEvent::TrashChanged | AppStateEvent::ExternalChange { .. }
            ) {
                this.reload(cx);
            } else if matches!(event, AppStateEvent::SettingsChanged) {
                this.on_settings_changed(cx);
            }
        });
        view._subscriptions.push(state_subscription);
        if !sidebar {
            view.load_preferences(cx);
        }
        if active {
            view.reload(cx);
        }
        view
    }

    pub(crate) fn refresh_on_open(&mut self, cx: &mut Context<Self>) {
        if !self.sidebar {
            self.load_preferences(cx);
        }
        if !self.loading {
            self.reload(cx);
        }
    }

    pub(crate) fn snapshot_ready(&self, cx: &App) -> bool {
        if !self.active || self.loading || self.metadata_loading {
            return false;
        }
        if self.no_project || self.load_error.is_some() || self.view_model.is_empty() {
            return true;
        }
        let grid_state = self.grid_state.read(cx);
        let cache = self.grid_cache.read(cx);
        let scale_factor = {
            let scale_factor = self.measured.borrow().scale_factor;
            if scale_factor.is_finite() && scale_factor > 0. {
                scale_factor
            } else {
                1.
            }
        };
        let aspect = self.density.aspect().max(0.01);
        let mut has_visible_item = false;
        for item in self.view_model.iter() {
            let Some(bounds) = grid_state.visible_frame(item.id()) else {
                continue;
            };
            has_visible_item = true;
            if item.asset_type() != AssetType::Image {
                continue;
            }
            let width = bounds.size.width.max(px(1.));
            let request = ThumbnailRequest::new(
                item.clone(),
                Size {
                    width,
                    height: px(width.as_f32() / aspect),
                },
                scale_factor,
                MediaFit::Cover,
                DecodeTier::Thumbnail,
            );
            if matches!(cache.presentation(&request).state(), MediaState::Loading) {
                return false;
            }
        }
        has_visible_item
    }

    pub(crate) fn set_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.active == active {
            return;
        }
        self.active = active;
        if active {
            self.refresh_on_open(cx);
        } else {
            self.page.begin();
            self.loading = false;
            self.metadata_loading = false;
            self.appending = false;
        }
    }

    pub(crate) fn skip_reveal(&mut self, cx: &mut Context<Self>) {
        self.reveal.cancel();
        self.reveal_on_load = false;
        cx.notify();
    }

    fn start_reveal(&mut self, cx: &App) {
        if !self.sidebar && self.trimmed_query(cx).is_empty() {
            self.reveal
                .start(self.view_model.iter().map(|item| item.id().clone()), cx);
        }
    }

    fn sync_project(&mut self, cx: &App) {
        let directory = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        if directory == self.project_directory {
            return;
        }
        self.no_project = directory.is_none();
        self.project_directory = directory;
        self.current = AssetPath::root();
        self.entries.clear();
        self.child_entries.clear();
        self.view_model = Arc::from(Vec::<MediaItem>::new());
        self.matched_count = 0;
        self.selected.clear();
        self.selection_mode = false;
        self.detail_open = false;
        self.exiting_details = None;
        self.viewer_error = false;
        self.viewer_reveal = None;
        self.import_error = None;
        self.filter = None;
    }

    fn trimmed_query(&self, cx: &App) -> String {
        self.query.read(cx).value().trim().to_owned()
    }

    fn schedule_query(&mut self, _window: &Window, cx: &mut Context<Self>) {
        self.skip_reveal(cx);
        let generation = self.page.begin();
        self._query_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUERY_DEBOUNCE).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.page.generation == generation {
                        view.reload(cx);
                    }
                });
            }
        }));
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let generation = self.page.begin();
        if self.sidebar && !self.active {
            self.loading = false;
            self.metadata_loading = false;
            self.appending = false;
            return;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let directory = self.current.clone();
        self.no_project = self.app_state.read(cx).project().is_none();
        if self.no_project {
            self.loading = false;
            self.metadata_loading = false;
            self.metadata_failed.clear();
            self.entries.clear();
            self.child_entries.clear();
            self.view_model = Arc::from(Vec::<MediaItem>::new());
            self.matched_count = 0;
            self.counts = AssetTypeCounts::default();
            self.selected.clear();
            self.load_error = None;
            self.append_error = None;
            self.folder_error = None;
            cx.notify();
            return;
        }
        self.loading = true;
        self.metadata_loading = false;
        self.metadata_failed.clear();
        self.visible_limit = PAGE_SIZE;
        self.matched_count = 0;
        self.appending = false;
        self.load_error = None;
        self.append_error = None;
        self.folder_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = list_media_entries(&handle, &directory).await;
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.page.generation != generation {
                        return;
                    }
                    view.loading = false;
                    match result {
                        Ok((all, truncated)) => {
                            view.page.accept_first(generation, None, truncated);
                            view.child_entries = all.clone();
                            view.entries = all;
                            view.sort_and_refresh(cx);
                            if std::mem::take(&mut view.reveal_on_load)
                                || (view.reveal.is_initial() && !view.view_model.is_empty())
                            {
                                view.start_reveal(cx);
                            }
                            view.load_metadata(cx);
                        }
                        Err(error) => {
                            view.entries.clear();
                            view.child_entries.clear();
                            view.load_error = Some(error);
                            view.sort_and_refresh(cx);
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn schedule_load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.page.cursor.is_none() {
            return;
        }
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| view.load_more_if_at_end(cx));
            }
        });
    }

    fn load_more_if_at_end(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.page.cursor.is_none() {
            return;
        }
        let Some(last) = self.view_model.last() else {
            return;
        };
        if self.grid_state.read(cx).visible_frame(last.id()).is_some() {
            self.load_more(cx);
        }
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.page.cursor.is_none() {
            return;
        }
        self.visible_limit = self.visible_limit.saturating_add(PAGE_SIZE);
        self.skip_reveal(cx);
        self.refresh_model(cx);
        self.load_metadata(cx);
        cx.notify();
    }

    fn load_metadata(&mut self, cx: &mut Context<Self>) {
        if self.metadata_loading || (self.sidebar && !self.active) {
            return;
        }
        let generation = self.page.generation;
        let query = self.trimmed_query(cx).to_lowercase();
        let wanted: Vec<(AssetPath, WorkspacePath)> = self
            .entries
            .iter()
            .filter(|entry| self.matches_query(entry, &query))
            .filter(|entry| {
                entry.asset_type != AssetType::Directory
                    && entry.mime_type.is_none()
                    && !self.metadata_failed.contains(&entry.path)
            })
            .take(PAGE_SIZE)
            .filter_map(|entry| {
                let path = WorkspacePath::parse(entry.path.as_str()).ok()?;
                Some((entry.path.clone(), path))
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.metadata_loading = true;
        let handle = self.app_state.read(cx).handle().clone();
        cx.spawn(async move |this, cx| {
            let mut loaded = Vec::new();
            let mut failed = Vec::new();
            for (asset, path) in wanted {
                let current = match this.update(cx, |view, _| view.page.generation == generation) {
                    Ok(current) => current,
                    Err(_) => return,
                };
                if !current {
                    return;
                }
                match handle.project_file_source(&path).await {
                    Ok(source) => loaded.push((asset, source)),
                    Err(error) => {
                        logging::debug!(error.code = %error.code(), "asset metadata unavailable");
                        failed.push(asset);
                    }
                }
            }
            if let Some(this) = this.upgrade() {
                this.update(cx, |view, cx| {
                    if view.page.generation != generation {
                        return;
                    }
                    view.metadata_loading = false;
                    view.metadata_failed.extend(failed);
                    for (asset, source) in loaded {
                        if let Some(entry) =
                            view.entries.iter_mut().find(|entry| entry.path == asset)
                        {
                            apply_project_file_source(entry, &source);
                        }
                    }
                    view.sort_and_refresh(cx);
                    view.load_metadata(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn settle_geometry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let measured = *self.measured.borrow();
        if self.sidebar {
            let Some(root) = measured.root else {
                return;
            };
            let width = root.size.width;
            if (f32::from(self.body_width) - f32::from(width)).abs() > 0.5 {
                self.body_width = width;
                self.content_width = width;
                cx.notify();
            }
            return;
        }
        let (Some(root), Some(body)) = (measured.root, measured.body) else {
            return;
        };
        let theme = cx.global::<AppTheme>().clone();
        let layout = &theme.style.layout;
        let padding_x = match WindowClass::from_width(window.viewport_size().width) {
            WindowClass::Compact => layout.page_padding_x_compact,
            WindowClass::Regular | WindowClass::Wide | WindowClass::Ultra => layout.page_padding_x,
        };
        let content_width = (root.size.width - padding_x - padding_x).max(px(0.));
        let available =
            (root.origin.y + root.size.height - body.origin.y - layout.page_padding_bottom)
                .max(px(0.));
        let split = !self.sidebar && content_width >= px(DETAIL_SPLIT_MIN_CONTENT);
        let mut changed = false;
        if (f32::from(content_width) - f32::from(self.content_width)).abs() > 0.5 {
            self.content_width = content_width;
            changed = true;
        }
        if (f32::from(body.size.width) - f32::from(self.body_width)).abs() > 0.5 {
            self.body_width = body.size.width;
            changed = true;
        }
        if split != self.split {
            self.split = split;
            if split {
                self.detail_open = false;
                self.exiting_details = None;
            }
            changed = true;
        }
        if (f32::from(available) - f32::from(self.content_height)).abs() > 0.5 {
            self.content_height = available;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn sort_and_refresh(&mut self, cx: &mut Context<Self>) {
        let column = self.sort_column;
        let descending = self.sort_descending;
        self.entries.sort_by(|left, right| {
            compare_sort_rows(&sort_row(left), &sort_row(right), column, descending)
        });
        self.child_entries.sort_by(|left, right| {
            compare_sort_rows(
                &sort_row(left),
                &sort_row(right),
                MediaSortColumn::Name,
                false,
            )
        });
        self.counts = AssetTypeCounts::from_entries(&self.entries);
        self.refresh_model(cx);
    }

    fn matches_filter(&self, entry: &MediaEntry, searched: bool) -> bool {
        if entry.asset_type() == AssetType::Directory {
            return !searched && self.filter.is_none();
        }
        match self.filter {
            None => true,
            Some(filter) => filter == entry.asset_type(),
        }
    }

    fn matches_query(&self, entry: &MediaEntry, query: &str) -> bool {
        query.is_empty() || entry.name().to_lowercase().contains(query)
    }

    fn entry_visible(&self, entry: &MediaEntry, query: &str) -> bool {
        if entry.asset_type() == AssetType::Directory && self.current.as_str().is_empty() {
            return false;
        }
        let searched = !query.is_empty();
        self.matches_filter(entry, searched) && self.matches_query(entry, query)
    }

    fn refresh_model(&mut self, cx: &mut Context<Self>) {
        let query = self.trimmed_query(cx).to_lowercase();
        let matched_count = self
            .entries
            .iter()
            .filter(|entry| self.entry_visible(entry, &query))
            .count();
        let visible_entries: Vec<&MediaEntry> = self
            .entries
            .iter()
            .filter(|entry| self.entry_visible(entry, &query))
            .take(self.visible_limit)
            .collect();
        self.matched_count = matched_count;
        self.page.cursor = (matched_count > visible_entries.len()).then_some(());
        let visible_ids: Vec<ElementId> = visible_entries
            .iter()
            .map(|entry| entry_id(entry.path()))
            .collect();
        let had_selection = !self.selected.is_empty();
        retain_visible(&mut self.selected, &visible_ids);
        self.selection_mode =
            selection_mode_after_refresh(self.selection_mode, had_selection, self.selected.len());
        let items: Vec<MediaItem> = visible_entries.iter().copied().map(media_item).collect();
        let items: Arc<[MediaItem]> = Arc::from(items);
        self.grid_state
            .update(cx, |state, cx| state.prepare(&items, cx));
        self.view_model = items;
    }

    fn set_filter(&mut self, filter: Option<AssetType>, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        self.visible_limit = PAGE_SIZE;
        self.refresh_model(cx);
        if self.loading {
            self.reveal_on_load = !self.sidebar && self.trimmed_query(cx).is_empty();
        } else {
            self.start_reveal(cx);
        }
        self.load_metadata(cx);
        cx.notify();
    }

    fn set_sort_column(&mut self, column: MediaSortColumn, cx: &mut Context<Self>) {
        if self.sort_column == column {
            self.sort_descending = !self.sort_descending;
        } else {
            self.sort_column = column;
            self.sort_descending = default_sort_descending(column);
        }
        self.sort_and_refresh(cx);
        self.load_metadata(cx);
        cx.notify();
    }

    fn set_view(&mut self, view: MediaView, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.queue_preferences(cx);
        cx.notify();
    }

    fn set_density(&mut self, density: Density, cx: &mut Context<Self>) {
        if self.density == density {
            return;
        }
        self.density = density;
        self.queue_preferences(cx);
        cx.notify();
    }

    fn enter_directory(&mut self, directory: AssetPath, cx: &mut Context<Self>) {
        if self.current == directory {
            return;
        }
        if !directory.as_str().is_empty() && media_section(&directory).is_none() {
            return;
        }
        let changes_section = media_section(&self.current) != media_section(&directory);
        self.skip_reveal(cx);
        self.reveal_on_load = !self.sidebar && changes_section && self.trimmed_query(cx).is_empty();
        self.current = directory;
        self.dismiss_details(cx);
        self.selected.clear();
        self.selection_mode = false;
        self.entries.clear();
        self.child_entries.clear();
        self.viewer_error = false;
        self.reload(cx);
        cx.notify();
    }

    fn change_selection(
        &mut self,
        ids: Vec<ElementId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selection_mode = selection_mode_after(self.selection_mode, &ids);
        self.selected = ids;
        self.update_detail_interest(window, cx);
        cx.notify();
    }

    fn clear_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected.clear();
        self.selection_mode = false;
        self.update_detail_interest(window, cx);
        cx.notify();
    }

    fn open_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        claim_right_details(
            cx.entity_id(),
            move |_, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |view, cx| view.dismiss_details(cx));
                }
            },
            window,
            cx,
        );
        self.detail_open = true;
        self.exiting_details = None;
        let open_view = cx.weak_entity();
        let focus = self.detail_focus.clone();
        window.defer(cx, move |window, cx| {
            if let Some(view) = open_view.upgrade()
                && view.read(cx).detail_open
            {
                focus.focus(window, cx);
            }
        });
        cx.notify();
    }

    fn dismiss_details(&mut self, cx: &mut Context<Self>) {
        if self.detail_open {
            self.exiting_details = Some(self.selected_entries().into_iter().cloned().collect());
            self.detail_open = false;
            cx.notify();
        }
    }

    fn close_detail_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.detail_open && !self.split {
            self.dismiss_details(cx);
            self.collection_focus.focus(window, cx);
        }
    }

    fn entry_by_id(&self, id: &ElementId) -> Option<&MediaEntry> {
        let text = id.to_string();
        self.entries
            .iter()
            .find(|entry| entry.path().as_str() == text)
    }

    fn selected_entries(&self) -> Vec<&MediaEntry> {
        self.selected
            .iter()
            .filter_map(|id| self.entry_by_id(id))
            .collect()
    }

    fn detail_entries(&self) -> Vec<&MediaEntry> {
        match &self.exiting_details {
            Some(entries) => entries.iter().collect(),
            None => self.selected_entries(),
        }
    }

    fn open_by_id(&mut self, id: &ElementId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_by_id(id).cloned() else {
            return;
        };
        if !self.selected.contains(id) {
            self.selected = vec![id.clone()];
            self.selection_mode = false;
            self.update_detail_interest(window, cx);
        }
        if entry.asset_type() == AssetType::Directory {
            self.enter_directory(entry.path().clone(), cx);
            return;
        }
        self.preview(&entry, true, window, cx);
    }

    fn preview(
        &mut self,
        entry: &MediaEntry,
        from_collection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match entry.asset_type() {
            AssetType::Image | AssetType::Video | AssetType::Audio => {
                self.open_media(entry, from_collection, window, cx)
            }
            AssetType::Directory => self.enter_directory(entry.path().clone(), cx),
            AssetType::Document | AssetType::Model3d | AssetType::Other | _ => {}
        }
    }

    fn focus_viewer_source(&mut self, id: &ElementId, window: &mut Window, cx: &mut Context<Self>) {
        let visible = self.grid_state.read(cx).visible_frame(id).is_some();
        if visible {
            self.grid_state
                .update(cx, |state, cx| state.focus_item(id, window, cx));
        } else {
            self.collection_focus.focus(window, cx);
        }
    }

    fn open_media(
        &mut self,
        entry: &MediaEntry,
        from_collection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = entry_id(entry.path());
        let Some((items, index)) = viewer_sequence(&self.view_model, &id) else {
            return;
        };
        self.focus_viewer_source(&id, window, cx);
        let origin = items
            .get(index)
            .and_then(|item| {
                let (bounds, presentation) = from_collection
                    .then(|| self.grid_state.read(cx).visible_raster(item))
                    .flatten()
                    .or_else(|| {
                        let presentation = [&self.details_cache, &self.grid_cache]
                            .into_iter()
                            .find_map(|cache| cache.read(cx).best_contained(item))?;
                        Some((Bounds::default(), presentation))
                    })?;
                let focus = window.focused(cx)?;
                let grid = self.grid_state.downgrade();
                let item = item.clone();
                let restore_view = cx.weak_entity();
                let restore_id = id.clone();
                Some(
                    ViewerOrigin::new(id, bounds, focus)
                        .thumbnail(presentation)
                        .current_bounds(move |_, cx| {
                            grid.upgrade()
                                .filter(|_| from_collection)?
                                .read(cx)
                                .visible_raster(&item)
                                .map(|(bounds, _)| bounds)
                        })
                        .on_restore_focus(move |window, cx| {
                            if let Some(view) = restore_view.upgrade() {
                                view.update(cx, |view, cx| {
                                    view.focus_viewer_source(&restore_id, window, cx);
                                });
                            }
                        }),
                )
            });
        let handle = self.app_state.read(cx).handle().clone();
        let result =
            crate::home::asset_viewer::open_image_viewer(handle, items, index, origin, window, cx);
        match result {
            ViewerOpenResult::Opened => {
                self.viewer_error = false;
                self.viewer_reveal = None;
                cx.notify();
            }
            ViewerOpenResult::Empty | ViewerOpenResult::OverlayActive => {}
            ViewerOpenResult::HostUnavailable => {
                self.viewer_error = true;
                self.viewer_reveal = Some(entry.path().clone());
                cx.notify();
            }
        }
    }

    fn reveal(&mut self, entry: &MediaEntry, cx: &mut Context<Self>) {
        let handle = self.app_state.read(cx).handle().clone();
        let path = entry.path().clone();
        let directory = entry.asset_type() == AssetType::Directory;
        let project_directory = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        cx.spawn(async move |_this, cx| {
            let target = if directory {
                let Some(root) = project_directory else {
                    return;
                };
                root.join(path.as_str())
            } else {
                let workspace_path = match WorkspacePath::parse(path.as_str()) {
                    Ok(path) => path,
                    Err(error) => {
                        cx.update(|cx| {
                            ErrorCenter::report("assets.reveal", error.into(), cx);
                        });
                        return;
                    }
                };
                match handle.project_file_source(&workspace_path).await {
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

    fn show_import_error(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.import_error = Some(message);
        cx.notify();
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(t!("assets.action.import").into_owned())),
        });
        let view = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = receiver.await;
            let paths = match result {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                Ok(Err(_)) => {
                    logging::warn!("asset file picker failed");
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |view, cx| {
                            view.show_import_error(
                                SharedString::from(t!("assets.import.picker_failed").into_owned()),
                                cx,
                            );
                        });
                    }
                    return;
                }
                Err(_) => {
                    logging::warn!("asset file picker dropped");
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |view, cx| {
                            view.show_import_error(
                                SharedString::from(t!("assets.import.picker_failed").into_owned()),
                                cx,
                            );
                        });
                    }
                    return;
                }
            };
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| view.import_paths(paths, cx));
            }
        })
        .detach();
    }

    fn import_paths(&mut self, sources: Vec<PathBuf>, cx: &mut Context<Self>) {
        if sources.is_empty() {
            return;
        }
        let project_directory = self
            .app_state
            .read(cx)
            .project()
            .map(|project| project.directory().to_path_buf());
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            return;
        };
        self.import_error = None;
        let view = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let mut imported = 0usize;
            let mut failed = 0usize;
            let mut first_error = None;
            let mut interrupted = false;
            for source in sources {
                let same_project = handle.project_epoch().is_ok_and(|current| {
                    current.project() == epoch.project() && current.session() == epoch.session()
                });
                if !same_project {
                    interrupted = true;
                    break;
                }
                let request = SemanticMediaImport::new(source);
                match handle
                    .import_semantic_media(request, Default::default())
                    .await
                {
                    Ok(_) => imported += 1,
                    Err(error) => {
                        logging::warn!(error.code = %error.code(), "asset import failed");
                        failed += 1;
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
            }
            if interrupted {
                return;
            }
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| {
                    let current_directory = view
                        .app_state
                        .read(cx)
                        .project()
                        .map(|project| project.directory().to_path_buf());
                    if current_directory != project_directory {
                        return;
                    }
                    if imported == 0
                        && let Some(error) = first_error
                    {
                        ErrorCenter::report("assets.import", error, cx);
                    } else if let Some(key) = import_feedback(imported, failed) {
                        view.import_error = Some(SharedString::from(t!(key).into_owned()));
                    }
                    view.reload(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn active_canvas_path(&self, cx: &App) -> Option<app::WorkspacePath> {
        self.app_state.read(cx).active_canvas()
    }

    fn can_add_single(&self, entry: &MediaEntry, cx: &App) -> (bool, SharedString) {
        if entry.asset_type() == AssetType::Directory {
            return (false, t!("assets.detail.file_required").into_owned().into());
        }
        if self.active_canvas_path(cx).is_none() {
            return (false, t!("assets.detail.no_canvas").into_owned().into());
        }
        (true, SharedString::default())
    }

    fn add_to_canvas(
        &mut self,
        paths: Vec<AssetPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let Some(canvas) = self.active_canvas_path(cx) else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let epoch = handle.project_epoch().ok();
        cx.spawn_in(window, async move |_this, cx| {
            let outcome = mount_media_paths(&handle, &canvas, &paths).await;
            let applied = cx.update(|window, cx| {
                let MountOutcome {
                    mounted,
                    error,
                    receipt,
                } = outcome;
                if let (Some(receipt), Some(epoch)) = (receipt, epoch) {
                    let undo_handle = handle.clone();
                    let undo_transaction = receipt.transaction().clone();
                    Toast::success(t!("assets.notice.added"))
                        .action(t!("assets.action.undo"), move |_, cx| {
                            let handle = undo_handle.clone();
                            let epoch = epoch.clone();
                            let transaction = undo_transaction.clone();
                            cx.spawn(async move |cx| {
                                if let Err(error) =
                                    handle.undo_project_transaction(epoch, transaction).await
                                {
                                    logging::warn!(
                                        error.code = %error.code(),
                                        "canvas undo after adding an asset failed"
                                    );
                                    cx.update(|cx| {
                                        ErrorCenter::report("assets.undo", error, cx);
                                    });
                                }
                            })
                            .detach();
                        })
                        .push(window, cx);
                }
                if let Some(error) = error {
                    logging::warn!(
                        error.code = %error.code(),
                        mounted,
                        "adding an asset to the canvas failed"
                    );
                    ErrorCenter::report("assets.add_to_canvas", error, cx);
                }
            });
            if let Err(error) = applied {
                logging::warn!(reason = ?error, "asset error window unavailable");
            }
        })
        .detach();
    }

    fn open_single_delete(
        &mut self,
        entry: &MediaEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = AssetRef::from_entry(entry);
        if target.is_root() || target.directory {
            return;
        }
        self.close_detail_overlay(window, cx);
        let directory = self.current.clone();
        let generation = self.page.generation;
        let name = target.name.clone();
        let recursive = target.directory;
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            return;
        };
        let view = cx.weak_entity();
        cx.spawn_in(window, async move |_this, cx| {
            let mut targets = match freeze_delete_identity(&handle, vec![target]).await {
                Ok(targets) => targets,
                Err(error) => {
                    if let Err(update_error) = cx.update(|_, cx| {
                        ErrorCenter::report("assets.delete", error, cx);
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |view, cx| view.reload(cx));
                        }
                    }) {
                        logging::debug!(
                            reason = %update_error,
                            "asset delete window unavailable"
                        );
                    }
                    return;
                }
            };
            let Some(target) = targets.pop() else {
                return;
            };
            let opened = cx.update(|window, cx| {
                let same_project = handle.project_epoch().is_ok_and(|current| {
                    current.project() == epoch.project() && current.session() == epoch.session()
                });
                let still_current = same_project
                    && view.upgrade().is_some_and(|view| {
                        let state = view.read(cx);
                        state.current == directory && state.page.generation == generation
                    });
                if !still_current {
                    return;
                }
                let confirm_view = view.clone();
                let confirm_target = target.clone();
                let confirm_directory = directory.clone();
                let confirm_epoch = epoch.clone();
                window.open_app_dialog(cx, move |_window, _cx| {
                    let confirm_view = confirm_view.clone();
                    let confirm_target = confirm_target.clone();
                    let confirm_directory = confirm_directory.clone();
                    let confirm_epoch = confirm_epoch.clone();
                    let hold = HoldToConfirmButton::new(
                        "asset-delete-hold",
                        crate::i18n::localize_count("assets.delete.hold", 1),
                    )
                    .on_confirm(move |window, cx| {
                        let Some(confirm_view) = confirm_view.upgrade() else {
                            return;
                        };
                        if !confirm_view.update(cx, |view, cx| {
                            view.confirm_delete(
                                std::slice::from_ref(&confirm_target),
                                &confirm_directory,
                                generation,
                                &confirm_epoch,
                                window,
                                cx,
                            )
                        }) {
                            logging::debug!("asset single delete skipped");
                        }
                        window.close_dialog(cx);
                    });
                    AppDialog::new("asset-delete")
                        .variant(DialogVariant::Destructive)
                        .size(DialogSize::Small)
                        .title(t!("assets.delete.title", name = name.clone()))
                        .subtitle(if recursive {
                            t!("assets.delete.folder_body").into_owned()
                        } else {
                            t!("assets.delete.body").into_owned()
                        })
                        .actions(DialogActions::new().cancel(t!("shell.action.cancel")))
                        .child(hold)
                });
            });
            if let Err(error) = opened {
                logging::warn!(reason = ?error, "asset delete window unavailable");
            }
        })
        .detach();
    }

    fn open_bulk_delete(
        &mut self,
        targets: Vec<AssetRef>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty()
            || targets
                .iter()
                .any(|target| target.directory || target.is_root())
        {
            return;
        }
        self.close_detail_overlay(window, cx);
        let count = targets.len();
        let names: Vec<String> = targets.iter().map(|target| target.name.clone()).collect();
        let view = cx.weak_entity();
        let directory = self.current.clone();
        let generation = self.page.generation;
        let handle = self.app_state.read(cx).handle().clone();
        let Ok(epoch) = handle.project_epoch() else {
            return;
        };
        cx.spawn_in(window, async move |_this, cx| {
            let targets = match freeze_delete_identity(&handle, targets).await {
                Ok(targets) => targets,
                Err(error) => {
                    if let Err(update_error) = cx.update(|_, cx| {
                        ErrorCenter::report("assets.delete", error, cx);
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |view, cx| view.reload(cx));
                        }
                    }) {
                        logging::debug!(
                            reason = %update_error,
                            "asset delete window unavailable"
                        );
                    }
                    return;
                }
            };
            let opened = cx.update(|window, cx| {
                let same_project = handle.project_epoch().is_ok_and(|current| {
                    current.project() == epoch.project() && current.session() == epoch.session()
                });
                let still_current = same_project
                    && view.upgrade().is_some_and(|view| {
                        let state = view.read(cx);
                        state.current == directory && state.page.generation == generation
                    });
                if !still_current {
                    return;
                }
                let confirm_view = view.clone();
                let confirm_targets = targets.clone();
                let confirm_directory = directory.clone();
                let confirm_epoch = epoch.clone();
                let names_scroll = ScrollHandle::new();
                window.open_app_dialog(cx, move |_window, cx| {
                    let names_scroll = names_scroll.clone();
                    let confirm_view = confirm_view.clone();
                    let confirm_targets = confirm_targets.clone();
                    let confirm_directory = confirm_directory.clone();
                    let confirm_epoch = confirm_epoch.clone();
                    let hold = HoldToConfirmButton::new(
                        "assets-bulk-delete-hold",
                        t!("assets.delete.hold", count = format::integer(count as i64)),
                    )
                    .on_confirm(move |window, cx| {
                        window.close_dialog(cx);
                        let Some(confirm_view) = confirm_view.upgrade() else {
                            return;
                        };
                        confirm_view.update(cx, |view, cx| {
                            view.confirm_delete(
                                &confirm_targets,
                                &confirm_directory,
                                generation,
                                &confirm_epoch,
                                window,
                                cx,
                            );
                        });
                    });
                    let name_rows: Vec<AnyElement> = names
                        .iter()
                        .map(|name| {
                            crate::design::typography(
                                div().min_w_0().truncate(),
                                TypographyRole::Caption,
                                cx.global::<AppTheme>().style.default_size,
                                cx,
                            )
                            .child(SharedString::from(name.clone()))
                            .into_any_element()
                        })
                        .collect();
                    AppDialog::new("asset-bulk-delete")
                        .variant(DialogVariant::Destructive)
                        .size(DialogSize::Medium)
                        .title(t!(
                            "assets.delete.bulk_title",
                            count = format::integer(count as i64)
                        ))
                        .subtitle(t!("assets.delete.bulk_body"))
                        .actions(DialogActions::new().cancel(t!("shell.action.cancel")))
                        .child(
                            v_flex()
                                .id("assets-bulk-delete-names")
                                .w_full()
                                .max_h(px(200.))
                                .overflow_y_scroll()
                                .track_scroll(&names_scroll)
                                .on_scroll({
                                    let names_scroll = names_scroll.clone();
                                    move |event, window, cx| {
                                        contain_vertical_scroll(&names_scroll, event, window, cx)
                                    }
                                })
                                .gap(theme_control_gap(cx))
                                .children(name_rows),
                        )
                        .child(hold)
                });
            });
            if let Err(error) = opened {
                logging::warn!(reason = ?error, "asset delete window unavailable");
            }
        })
        .detach();
    }

    fn confirm_delete(
        &mut self,
        targets: &[AssetRef],
        directory: &AssetPath,
        generation: u64,
        epoch: &app::ProjectEpoch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.delete_in_flight || directory != &self.current || generation != self.page.generation
        {
            return false;
        }
        if targets.iter().any(|target| {
            !target.directory && target.revision.is_none() && target.file_info.is_none()
        }) {
            return false;
        }
        let selected = self.selected.clone();
        let current = self.current.clone();
        let entries = self.entries.clone();
        let lookup = |id: &ElementId| {
            entries
                .iter()
                .find(|entry| entry_id(entry.path()) == *id)
                .map(AssetRef::from_entry)
        };
        if !scope_matches(targets, &current, &selected, lookup) {
            return false;
        }
        let handle = self.app_state.read(cx).handle().clone();
        let same_epoch = handle
            .project_epoch()
            .is_ok_and(|current| &current == epoch);
        if !same_epoch {
            return false;
        }
        self.delete_in_flight = true;
        let targets = targets.to_vec();
        let epoch = epoch.clone();
        let view = cx.weak_entity();
        cx.spawn_in(window, async move |_this, cx| {
            let mut failures: Vec<(String, AppError)> = Vec::new();
            let mut deleted = 0usize;
            let mut removed: Vec<String> = Vec::new();
            let mut retained: Vec<String> = Vec::new();
            let mut trashed: Vec<app::TrashId> = Vec::new();
            let mut interrupted = false;
            let active_inputs = handle.active_media_inputs().await.unwrap_or_else(|error| {
                logging::warn!(
                    error.code = %error.code(),
                    "active media inputs unavailable"
                );
                Vec::new()
            });
            for target in &targets {
                if target.directory {
                    continue;
                }
                let same_project = handle.project_epoch().is_ok_and(|current| {
                    current.project() == epoch.project() && current.session() == epoch.session()
                });
                if !same_project {
                    interrupted = true;
                    break;
                }
                let workspace_path = match WorkspacePath::parse(target.path.as_str()) {
                    Ok(path) => path,
                    Err(error) => {
                        failures.push((target.name.clone(), error.into()));
                        continue;
                    }
                };
                let candidate = match (&target.revision, &target.file_info) {
                    (Some(revision), _) => MediaTrashCandidate::new(
                        workspace_path,
                        revision.clone(),
                        TrashReason::Manual,
                    ),
                    (None, Some(info)) => {
                        MediaTrashCandidate::from_listing(info.clone(), TrashReason::Manual)
                    }
                    (None, None) => {
                        failures.push((
                            target.name.clone(),
                            AppError::new(app::ErrorCode::from_static("app.stale_edit")),
                        ));
                        continue;
                    }
                };
                let request = MediaTrashRequest::new()
                    .with_candidate(candidate)
                    .with_active_inputs(active_inputs.iter().cloned())
                    .with_epoch(epoch.clone());
                match handle.trash_media(request, Default::default()).await {
                    Ok(report) => {
                        if !report.entries().is_empty() {
                            deleted += 1;
                            removed.push(target.path.as_str().to_owned());
                            trashed.extend(report.entries().iter().map(|entry| entry.id().clone()));
                        }
                        if report
                            .retained()
                            .iter()
                            .any(|path| path.as_str() == target.path.as_str())
                        {
                            retained.push(target.name.clone());
                        }
                    }
                    Err(error) => {
                        logging::warn!(error.code = %error.code(), "asset deletion failed");
                        failures.push((target.name.clone(), error));
                    }
                }
            }
            let frozen: Vec<(String, String)> = failures
                .iter()
                .map(|(name, error)| (name.clone(), localize_error(error).message))
                .collect();
            let applied = cx.update(|window, cx| {
                for path in &removed {
                    crate::design::media::playback::stop_matching_path(
                        cx,
                        std::path::Path::new(path.as_str()),
                    );
                }
                let Some(view) = view.upgrade() else {
                    return;
                };
                view.update(cx, |view, cx| {
                    view.delete_in_flight = false;
                    view.selected.clear();
                    view.selection_mode = false;
                    view.reload(cx);
                    cx.notify();
                });
                if interrupted {
                    return;
                }
                let deleted_count = deleted;
                let deleted = format::integer(deleted as i64);
                if frozen.is_empty() {
                    if deleted_count > 0 {
                        let mut toast =
                            Toast::success(t!("assets.delete.success", count = deleted));
                        if !trashed.is_empty() {
                            let restore_handle = handle.clone();
                            let restore_view = view.clone();
                            let restore_epoch = epoch.clone();
                            let entries = trashed.clone();
                            toast = toast.action(t!("assets.action.undo"), move |_, cx| {
                                let handle = restore_handle.clone();
                                let view = restore_view.clone();
                                let restore_epoch = restore_epoch.clone();
                                let entries = entries.clone();
                                cx.spawn(async move |cx| {
                                    for entry in entries {
                                        let same_project =
                                            handle.project_epoch().is_ok_and(|current| {
                                                current.project() == restore_epoch.project()
                                                    && current.session() == restore_epoch.session()
                                            });
                                        if !same_project {
                                            return;
                                        }
                                        if let Err(error) =
                                            handle.restore_trashed_media(entry).await
                                        {
                                            logging::warn!(
                                                error.code = %error.code(),
                                                "asset restore failed"
                                            );
                                            cx.update(|cx| {
                                                ErrorCenter::report("assets.restore", error, cx);
                                            });
                                            break;
                                        }
                                    }
                                    cx.update(|cx| {
                                        view.update(cx, |view, cx| view.reload(cx));
                                    });
                                })
                                .detach();
                            });
                        }
                        toast.push(window, cx);
                    }
                } else {
                    let failure_count = format::integer(frozen.len() as i64);
                    let toast = Toast::error(t!(
                        "assets.delete.partial",
                        deleted = deleted,
                        failed = failure_count
                    ))
                    .action(
                        t!("assets.action.view_failures"),
                        move |window, cx| {
                            open_failure_dialog(
                                t!("assets.delete.failures").into(),
                                frozen.clone(),
                                window,
                                cx,
                            );
                        },
                    );
                    toast.push(window, cx);
                }
                if let Some(notice) = retained_notice(retained.len()) {
                    Toast::info(notice).push(window, cx);
                }
            });
            if let Err(error) = applied {
                logging::warn!(reason = ?error, "asset delete window unavailable");
            }
        })
        .detach();
        true
    }

    fn load_preferences(&mut self, cx: &mut Context<Self>) {
        if self.preference_loading {
            return;
        }
        self.preference_loading = true;
        let handle = self.app_state.read(cx).handle().clone();
        let serial = self.preference_queue.serial;
        let view = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = handle.settings().await;
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| {
                    view.preference_loading = false;
                    if view.preference_queue.serial != serial
                        || view.preference_queue.pending.is_some()
                        || view.preference_queue.saving
                    {
                        return;
                    }
                    match result {
                        Ok(settings) => {
                            let preferences = decode_preferences(settings.values());
                            if preferences != view.preferences {
                                view.preferences = preferences;
                                view.view = preferences.view;
                                view.density = preferences.density;
                                cx.notify();
                            }
                        }
                        Err(error) => {
                            logging::warn!(
                                error.code = %error.code(),
                                "asset preferences unavailable"
                            );
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn queue_preferences(&mut self, cx: &mut Context<Self>) {
        if self.sidebar {
            return;
        }
        self.preferences = AssetPreferences {
            view: self.view,
            density: self.density,
        };
        self.preference_error = false;
        self.preference_queue.record(self.preferences);
        self.flush_preferences(cx);
    }

    fn flush_preferences(&mut self, cx: &mut Context<Self>) {
        let Some(pair) = self.preference_queue.begin_save() else {
            return;
        };
        let handle = self.app_state.read(cx).handle().clone();
        let view = cx.weak_entity();
        cx.spawn(async move |_this, cx| {
            let result = persist_preferences(handle, pair).await;
            if let Some(view) = view.upgrade() {
                view.update(cx, |view, cx| {
                    let saved = result.is_ok();
                    match result {
                        Ok(()) => {
                            view.preference_error = false;
                        }
                        Err(error) => {
                            logging::warn!(
                                error.code = %error.code(),
                                "asset preferences save failed"
                            );
                            view.preference_error = true;
                        }
                    }
                    let next = view.preference_queue.finish(pair, saved);
                    if next {
                        view.flush_preferences(cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn on_settings_changed(&mut self, cx: &mut Context<Self>) {
        if self.sidebar || self.preference_queue.saving || self.preference_queue.pending.is_some() {
            return;
        }
        self.load_preferences(cx);
    }

    fn update_detail_interest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.current_detail_request(window);
        self.details_cache.update(cx, |cache, cx| {
            cache.replace_interest(request.into_iter().collect(), Vec::new(), window, cx);
        });
    }

    fn detail_request_size(&self) -> Size<Pixels> {
        self.detail_frame.unwrap_or_else(|| Size {
            width: self.detail_width,
            height: px(f32::from(self.detail_width) / DETAIL_FRAME_ASPECT),
        })
    }

    fn current_detail_request(&self, window: &Window) -> Option<ThumbnailRequest> {
        let selected = self.detail_entries();
        let entry = match selected.as_slice() {
            [entry] => *entry,
            _ => return None,
        };
        if entry.asset_type() != AssetType::Image {
            return None;
        }
        Some(ThumbnailRequest::new(
            media_item(entry),
            self.detail_request_size(),
            window.scale_factor(),
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        ))
    }

    fn observe_detail_frame(
        &mut self,
        size: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.detail_frame.is_none_or(|current| {
            (f32::from(current.width) - f32::from(size.width)).abs() > 0.5
                || (f32::from(current.height) - f32::from(size.height)).abs() > 0.5
        });
        if !changed {
            return;
        }
        self.detail_frame = Some(size);
        self.update_detail_interest(window, cx);
        cx.notify();
    }

    fn detail_item(&self, entry: &MediaEntry, cx: &App) -> MediaItem {
        let item = media_item(entry);
        if entry.asset_type() != AssetType::Image {
            return item;
        }
        let Some(presentation) = self.grid_cache.read(cx).best_contained(&item) else {
            return item;
        };
        let Some(metadata) = presentation.image_metadata() else {
            return item;
        };
        let (width, height) = metadata.dimensions();
        let enriched = metadata_for(entry)
            .image(metadata.clone())
            .dimensions(width, height)
            .format(metadata.format());
        item.metadata(enriched)
    }

    fn show_folders(&self) -> bool {
        !self.sidebar && self.content_width >= px(FOLDER_PANEL_MIN_CONTENT)
    }

    fn folder_rows(&self) -> Vec<&MediaEntry> {
        self.child_entries
            .iter()
            .filter(|entry| entry.asset_type() == AssetType::Directory)
            .collect()
    }

    fn section_rows(&self) -> Vec<(MediaSection, AssetPath, bool)> {
        MediaSection::ALL
            .into_iter()
            .filter_map(|section| {
                let path = AssetPath::parse(section.path()).ok()?;
                let selected = self.current == path;
                Some((section, path, selected))
            })
            .collect()
    }

    fn has_query_or_filter(&self, cx: &App) -> bool {
        !self.trimmed_query(cx).is_empty() || self.filter.is_some()
    }

    fn incomplete_results(&self) -> bool {
        self.page.truncated
    }

    fn folder_trigger_label(&self) -> SharedString {
        if self.current == AssetPath::root() {
            return t!("assets.folders.title").into_owned().into();
        }
        if let Some(section) = media_section(&self.current)
            && self.current.as_str() == section.path()
        {
            return section.label();
        }
        self.current
            .as_str()
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .map(|name| SharedString::from(name.to_owned()))
            .unwrap_or_else(|| t!("assets.folders.title").into_owned().into())
    }

    fn render_type_filter_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.weak_entity();
        let selected = self.filter;
        let label = filter_label(selected);
        let menu = move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let entries = FILTERS
                .into_iter()
                .fold(AppMenu::new(), |app_menu, filter| {
                    let view = view.clone();
                    app_menu.item(
                        AppMenuItem::new(filter_label(filter))
                            .checked(selected == filter)
                            .on_select(move |_, _, cx| {
                                if let Some(view) = view.upgrade() {
                                    apply_to_view(&view, cx, |view, cx| {
                                        view.set_filter(filter, cx);
                                    });
                                }
                            }),
                    )
                });
            entries.build_in(menu, window, cx)
        };
        SelectTrigger::new("assets-sidebar-type")
            .with_size(ControlSize::Small)
            .label(label.clone())
            .tooltip(label)
            .w_full()
            .dropdown_menu(menu)
            .into_any_element()
    }

    fn render_header_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .gap(theme_control_gap(cx))
            .child(
                action_button("assets-import", true, cx)
                    .primary()
                    .icon(Icon::new(IconName::FilePlus))
                    .label(t!("assets.action.import"))
                    .on_click(cx.listener(|view, _, _, cx| view.import(cx))),
            )
            .into_any_element()
    }

    fn render_type_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let counts = self.counts.clone();
        let selected = self.filter;
        let chips = FILTERS
            .iter()
            .copied()
            .map(|filter| {
                let view = cx.weak_entity();
                let count = counts.count(filter);
                let tone = type_filter_tone(count, selected == filter);
                let category = match filter {
                    None => None,
                    Some(asset_type) => asset_type_icon(asset_type).1,
                };
                let dot_color = match tone {
                    TypeFilterTone::Muted => theme.colors.text.muted,
                    TypeFilterTone::Selected | TypeFilterTone::Available => category
                        .map(|category| theme.category(category))
                        .unwrap_or(theme.colors.text.muted),
                };
                let label = SharedString::from(format!(
                    "{} {}",
                    filter_label(filter),
                    format::integer(count as i64)
                ));
                FilterChip::new(type_filter_id(filter), label.clone())
                    .selected(selected == filter)
                    .leading(
                        div()
                            .size(px(6.))
                            .flex_shrink_0()
                            .rounded(theme.style.radius.full)
                            .bg(dot_color),
                    )
                    .tooltip(label)
                    .on_click(move |_, _, cx| {
                        if let Some(view) = view.upgrade() {
                            apply_to_view(&view, cx, |view, cx| view.set_filter(filter, cx));
                        }
                    })
            })
            .collect::<Vec<_>>();
        let count = self.count_label();
        h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap(theme.style.space.section_gap)
            .when(self.current != AssetPath::root(), |row| {
                row.child(self.render_breadcrumb(cx))
            })
            .when(!self.show_folders() || self.sidebar, |row| {
                row.child(self.render_folders_menu(cx))
            })
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(theme_control_gap(cx))
                    .children(chips),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .items_end()
                    .gap(theme.style.space.control_gap)
                    .child(
                        crate::design::typography(
                            div().min_w_0().truncate(),
                            TypographyRole::Metadata,
                            size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(count),
                    )
                    .when(self.incomplete_results(), |column| {
                        column.child(
                            crate::design::typography(
                                div().min_w_0().truncate(),
                                TypographyRole::Metadata,
                                size,
                                cx,
                            )
                            .text_color(theme.colors.text.muted)
                            .child(SharedString::from(t!("assets.count.loaded").into_owned())),
                        )
                    }),
            )
            .into_any_element()
    }

    fn count_label(&self) -> SharedString {
        let key = if self.matched_count == 1 {
            "assets.count.items_one"
        } else {
            "assets.count.items"
        };
        SharedString::from(t!(key, count = format::integer(self.matched_count as i64)).into_owned())
    }

    fn sort_menu(&self, cx: &mut Context<Self>) -> DropdownBuilder {
        let view = cx.weak_entity();
        let selected = self.sort_column;
        Box::new(move |menu, window, cx| {
            let entries = [
                MediaSortColumn::Name,
                MediaSortColumn::Modified,
                MediaSortColumn::Size,
                MediaSortColumn::Type,
                MediaSortColumn::Extent,
            ]
            .into_iter()
            .fold(AppMenu::new(), |app_menu, column| {
                let view = view.clone();
                app_menu.item(
                    AppMenuItem::new(sort_label(column))
                        .checked(selected == column)
                        .on_select(move |_, _, cx| {
                            if let Some(view) = view.upgrade() {
                                apply_to_view(&view, cx, |view, cx| {
                                    view.set_sort_column(column, cx)
                                });
                            }
                        }),
                )
            });
            entries.build_in(menu, window, cx)
        })
    }

    fn density_menu(&self, cx: &mut Context<Self>) -> DropdownBuilder {
        let view = cx.weak_entity();
        let selected = self.density;
        Box::new(move |menu, window, cx| {
            let entries = [
                (Density::Compact, "assets.density.compact"),
                (Density::Standard, "assets.density.standard"),
                (Density::Comfortable, "assets.density.comfortable"),
            ]
            .into_iter()
            .fold(AppMenu::new(), |app_menu, (density, key)| {
                let view = view.clone();
                app_menu.item(
                    AppMenuItem::new(SharedString::from(t!(key).into_owned()))
                        .checked(selected == density)
                        .on_select(move |_, _, cx| {
                            if let Some(view) = view.upgrade() {
                                apply_to_view(&view, cx, |view, cx| view.set_density(density, cx));
                            }
                        }),
                )
            });
            entries.build_in(menu, window, cx)
        })
    }

    fn render_filter_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let reading = theme.style.layout.reading_width;
        let narrow = self.body_width < reading;
        let sort_label = sort_label(self.sort_column);
        let sort_tooltip =
            SharedString::from(t!("assets.sort.tooltip", column = sort_label.clone()).into_owned());
        let sort_trigger = SelectTrigger::new("assets-sort")
            .label(sort_label)
            .tooltip(sort_tooltip)
            .dropdown_menu(self.sort_menu(cx));
        let search = SearchField::new(&self.query).clearable(true);
        let filters = h_flex()
            .gap(theme.style.space.control_gap)
            .child(sort_trigger);
        let controls = self.render_view_controls(size, cx);
        if narrow {
            v_flex()
                .w_full()
                .min_w_0()
                .gap(theme.style.space.control_gap)
                .child(
                    FilterBar::new("assets-filter-bar")
                        .search(search)
                        .filters(filters),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap(theme.style.space.control_gap)
                        .child(controls),
                )
                .into_any_element()
        } else {
            FilterBar::new("assets-filter-bar")
                .search(search)
                .filters(filters)
                .view(controls)
                .into_any_element()
        }
    }

    fn render_view_controls(&self, size: ControlSize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let view = SegmentedControl::new("assets-view", self.view)
            .with_size(size)
            .item(
                SegmentedItem::icon(
                    MediaView::Grid,
                    Icon::new(IconName::LayoutGrid),
                    t!("assets.view.grid"),
                )
                .id(view_mode_id(MediaView::Grid)),
            )
            .item(
                SegmentedItem::icon(
                    MediaView::Rows,
                    Icon::new(IconName::GalleryVerticalEnd),
                    t!("assets.view.rows"),
                )
                .id(view_mode_id(MediaView::Rows)),
            )
            .item(
                SegmentedItem::icon(
                    MediaView::List,
                    Icon::new(IconName::List),
                    t!("assets.view.list"),
                )
                .id(view_mode_id(MediaView::List)),
            )
            .on_change(cx.listener(|view, value: &MediaView, _, cx| {
                view.set_view(*value, cx);
            }));
        let density_tooltip = SharedString::from(t!("assets.density.label").into_owned());
        let density = SelectTrigger::new("assets-density")
            .with_size(size)
            .label(density_label(self.density))
            .tooltip(density_tooltip)
            .dropdown_menu(self.density_menu(cx));
        let select = action_button("assets-select", true, cx)
            .ghost()
            .icon(Icon::new(IconName::MousePointer2))
            .label(t!("assets.action.select"))
            .on_click(cx.listener(|view, _, _, cx| {
                view.selection_mode = true;
                cx.notify();
            }));
        h_flex()
            .items_center()
            .gap(theme.style.space.control_gap)
            .child(select)
            .child(ToolbarSeparator::new())
            .child(view)
            .child(density)
            .when(!self.split, |row| {
                row.child(ToolbarSeparator::new())
                    .child(self.render_details_action(size, cx))
            })
            .into_any_element()
    }

    fn render_details_action(&self, _size: ControlSize, cx: &mut Context<Self>) -> AnyElement {
        if self.split {
            return div().into_any_element();
        }
        let tooltip = SharedString::from(t!("assets.action.show_details").into_owned());
        action_button("assets-details", true, cx)
            .ghost()
            .icon(Icon::new(concept(Concept::Inspector)))
            .label(t!("assets.action.show_details"))
            .tooltip(tooltip)
            .on_click(cx.listener(|view, _, window, cx| view.open_details(window, cx)))
            .into_any_element()
    }

    fn render_selection_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let selected = self.selected_entries();
        let images: Vec<&MediaEntry> = selected
            .iter()
            .copied()
            .filter(|entry| entry.asset_type() == AssetType::Image)
            .collect();
        let all_files = !selected.is_empty()
            && selected
                .iter()
                .all(|entry| entry.asset_type() != AssetType::Directory);
        let bulk_add = all_files
            && selected.iter().all(|entry| supports_bulk_canvas(entry))
            && self.active_canvas_path(cx).is_some();
        let compare =
            selected.len() == 2 && images.len() == 2 && images[0].path() != images[1].path();
        let delete = all_files.then(|| {
            action_button("assets-bulk-delete", true, cx)
                .danger()
                .label(t!("assets.action.delete"))
                .on_click(cx.listener(|view, _, window, cx| {
                    let targets = view.frozen_selected(true);
                    view.open_bulk_delete(targets, window, cx);
                }))
                .into_any_element()
        });
        let actions = h_flex()
            .gap(theme.style.space.control_gap)
            .when(compare, |row| {
                row.child(
                    action_button("assets-compare", true, cx)
                        .label(t!("assets.action.compare"))
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.compare_selected(window, cx);
                        })),
                )
            })
            .when(bulk_add, |row| {
                row.child(
                    action_button("assets-bulk-add", true, cx)
                        .label(t!("assets.action.add_to_canvas"))
                        .on_click(cx.listener(|view, _, window, cx| {
                            let paths = view
                                .selected_entries()
                                .into_iter()
                                .filter(|entry| supports_bulk_canvas(entry))
                                .map(|entry| entry.path().clone())
                                .collect::<Vec<_>>();
                            view.add_to_canvas(paths, window, cx);
                        })),
                )
            })
            .child(self.render_details_action(size, cx));
        SelectionBar::new("assets-selection", self.selected.len())
            .on_clear(cx.listener(|view, _, window, cx| view.clear_selection(window, cx)))
            .actions(actions)
            .when_some(delete, |bar, danger| bar.danger(danger))
            .into_any_element()
    }

    fn frozen_selected(&self, bulk: bool) -> Vec<AssetRef> {
        let entries = self.entries.clone();
        frozen_targets(
            &self.selected,
            |id| {
                entries
                    .iter()
                    .find(|entry| entry_id(entry.path()) == *id)
                    .map(AssetRef::from_entry)
            },
            bulk,
        )
    }

    fn compare_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pair = {
            let selected = self.selected_entries();
            let images: Vec<&MediaEntry> = selected
                .into_iter()
                .filter(|entry| entry.asset_type() == AssetType::Image)
                .collect();
            let (Some(before), Some(after)) = (images.first().copied(), images.get(1).copied())
            else {
                return;
            };
            if before.path() == after.path() {
                return;
            }
            (
                self.detail_item(before, cx),
                self.detail_item(after, cx),
                before.path().clone(),
            )
        };
        let (before_item, after_item, reveal) = pair;
        self.close_detail_overlay(window, cx);
        let handle = self.app_state.read(cx).handle().clone();
        let result = MediaViewer::open_compare(handle, before_item, after_item, None, window, cx);
        match result {
            ViewerOpenResult::Opened => {
                self.viewer_error = false;
                self.viewer_reveal = None;
                cx.notify();
            }
            ViewerOpenResult::Empty | ViewerOpenResult::OverlayActive => {}
            ViewerOpenResult::HostUnavailable => {
                self.viewer_error = true;
                self.viewer_reveal = Some(reveal);
                cx.notify();
            }
        }
    }

    fn render_breadcrumb(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut breadcrumb =
            Breadcrumb::new().child(BreadcrumbItem::new(t!("assets.section.all")).on_click(
                cx.listener(|view, _, _, cx| {
                    view.enter_directory(AssetPath::root(), cx);
                }),
            ));
        let Some(section) = media_section(&self.current) else {
            return breadcrumb.into_any_element();
        };
        let section_path = match AssetPath::parse(section.path()) {
            Ok(path) => path,
            Err(_) => return breadcrumb.into_any_element(),
        };
        if self.current == section_path {
            return breadcrumb
                .child(BreadcrumbItem::new(section.label()))
                .into_any_element();
        }
        breadcrumb = breadcrumb.child(BreadcrumbItem::new(section.label()).on_click(cx.listener(
            move |view, _, _, cx| {
                view.enter_directory(section_path.clone(), cx);
            },
        )));
        let remainder = self
            .current
            .as_str()
            .strip_prefix(section.path())
            .unwrap_or_default()
            .trim_start_matches('/');
        let mut prefix = section.path().to_owned();
        let segments: Vec<&str> = remainder
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        for (index, segment) in segments.iter().enumerate() {
            prefix.push('/');
            prefix.push_str(segment);
            let Ok(path) = AssetPath::parse(&prefix) else {
                continue;
            };
            let label = SharedString::from((*segment).to_owned());
            if index + 1 == segments.len() {
                breadcrumb = breadcrumb.child(BreadcrumbItem::new(label));
            } else {
                breadcrumb = breadcrumb.child(BreadcrumbItem::new(label).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.enter_directory(path.clone(), cx);
                    },
                )));
            }
        }
        breadcrumb.into_any_element()
    }

    fn render_folders_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.weak_entity();
        let root_current = self.current == AssetPath::root();
        let folder_failed = self.folder_error.is_some();
        let sections = self.section_rows();
        let folder_entries = if self.current.as_str().is_empty() {
            Vec::new()
        } else {
            self.folder_rows()
        };
        let rows: Vec<(AssetPath, String, bool)> = folder_entries
            .into_iter()
            .map(|entry| {
                (
                    entry.path().clone(),
                    entry.name().to_owned(),
                    self.current == *entry.path(),
                )
            })
            .collect();
        let menu = move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let root_view = view.clone();
            let mut app_menu = AppMenu::new().item(
                AppMenuItem::new(t!("assets.section.all"))
                    .checked(root_current)
                    .on_select(move |_, _, cx| {
                        if let Some(view) = root_view.upgrade() {
                            apply_to_view(&view, cx, |view, cx| {
                                view.enter_directory(AssetPath::root(), cx);
                            });
                        }
                    }),
            );
            for (section, path, selected) in &sections {
                let view = view.clone();
                let path = path.clone();
                let selected = *selected;
                let label = section.label();
                app_menu = app_menu.item(AppMenuItem::new(label).checked(selected).on_select(
                    move |_, _, cx| {
                        if let Some(view) = view.upgrade() {
                            let path = path.clone();
                            apply_to_view(&view, cx, |view, cx| {
                                view.enter_directory(path.clone(), cx);
                            });
                        }
                    },
                ));
            }
            if folder_failed {
                app_menu =
                    app_menu.item(AppMenuItem::new(t!("assets.folders.failed")).disabled(true));
            }
            for (path, name, selected) in &rows {
                let view = view.clone();
                let path = path.clone();
                let selected = *selected;
                let name = name.clone();
                app_menu = app_menu.item(AppMenuItem::new(name).checked(selected).on_select(
                    move |_, _, cx| {
                        if let Some(view) = view.upgrade() {
                            let path = path.clone();
                            apply_to_view(&view, cx, |view, cx| {
                                view.enter_directory(path.clone(), cx);
                            });
                        }
                    },
                ));
            }
            app_menu.build_in(menu, window, cx)
        };
        let label = self.folder_trigger_label();
        let size = if self.sidebar {
            ControlSize::Small
        } else {
            cx.global::<AppTheme>().style.default_size
        };
        SelectTrigger::new("assets-folders")
            .with_size(size)
            .icon(Icon::new(concept(Concept::Folder)))
            .label(label)
            .tooltip(t!("assets.folders.title"))
            .when(self.sidebar, |trigger| trigger.w_full())
            .dropdown_menu(menu)
            .into_any_element()
    }

    fn render_folder_panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let region_focused = self.folder_focus.is_focused(window);
        let root_selected = self.current == AssetPath::root();
        let root_view = cx.weak_entity();
        let root_row = Row::new("assets-folder-root")
            .leading(Icon::new(concept(Concept::Folder)))
            .label(t!("assets.section.all"))
            .selected(root_selected)
            .region_focused(region_focused)
            .focus_handle(&self.folder_focus)
            .on_click(move |_, _, cx| {
                if let Some(view) = root_view.upgrade() {
                    apply_to_view(&view, cx, |view, cx| {
                        view.enter_directory(AssetPath::root(), cx);
                    });
                }
            });
        let sections = self.section_rows().into_iter().fold(
            v_flex().w_full().gap_0p5().child(root_row),
            |rows, (section, path, selected)| {
                let view = cx.weak_entity();
                rows.child(
                    Row::new(ElementId::from(SharedString::from(format!(
                        "assets-folder-section-{}",
                        section.path()
                    ))))
                    .leading(Icon::new(concept(Concept::Folder)))
                    .label(section.label())
                    .selected(selected)
                    .region_focused(region_focused)
                    .focus_handle(&self.folder_focus)
                    .on_click(move |_, _, cx| {
                        if let Some(view) = view.upgrade() {
                            let path = path.clone();
                            apply_to_view(&view, cx, |view, cx| {
                                view.enter_directory(path.clone(), cx);
                            });
                        }
                    }),
                )
            },
        );
        let folder_entries: Vec<&MediaEntry> = if self.current.as_str().is_empty() {
            Vec::new()
        } else {
            self.folder_rows()
        };
        let rows = folder_entries.into_iter().fold(sections, |rows, entry| {
            let view = cx.weak_entity();
            let path = entry.path().clone();
            let selected = self.current == path;
            let id = ElementId::from(SharedString::from(format!(
                "assets-folder-{}",
                entry.path().as_str()
            )));
            rows.child(
                Row::new(id)
                    .leading(Icon::new(concept(Concept::Folder)))
                    .label(entry.name().to_owned())
                    .selected(selected)
                    .region_focused(region_focused)
                    .focus_handle(&self.folder_focus)
                    .on_click(move |_, _, cx| {
                        if let Some(view) = view.upgrade() {
                            let path = path.clone();
                            apply_to_view(&view, cx, |view, cx| {
                                view.enter_directory(path.clone(), cx);
                            });
                        }
                    }),
            )
        });
        v_flex()
            .id("assets-folder-panel")
            .w(px(FOLDER_PANEL_WIDTH))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .gap(theme.style.space.control_gap)
            .p(theme.style.space.panel_padding)
            .bg(theme.colors.surface.panel)
            .border(theme.style.border.width)
            .border_color(theme.colors.border.subtle)
            .rounded(theme.style.radius.md)
            .track_focus(&self.folder_focus)
            .focusable()
            .child(
                crate::design::typography(
                    div().min_w_0().truncate(),
                    TypographyRole::Eyebrow,
                    size,
                    cx,
                )
                .text_color(theme.colors.text.secondary)
                .child(t!("assets.folders.title")),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(ScrollRegion::new("assets-folders-scroll").child(rows)),
            )
            .when_some(self.folder_error.as_ref(), |panel, error| {
                panel.child(
                    InlineAlert::new(
                        "assets-folders-error",
                        SharedString::from(localize_error(error).message),
                    )
                    .title(t!("assets.folders.failed"))
                    .tone(StatusTone::Danger)
                    .action(
                        action_button("assets-folders-retry", true, cx)
                            .label(t!("assets.action.retry"))
                            .on_click(cx.listener(|view, _, _, cx| view.reload(cx))),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_viewer_error(&self, cx: &mut Context<Self>) -> AnyElement {
        let reveal = self.viewer_reveal.clone();
        let alert = InlineAlert::new("assets-viewer-unavailable", t!("assets.viewer.unavailable"))
            .tone(StatusTone::Danger)
            .dismissible(true)
            .on_close(cx.listener(|view, _, _, cx| {
                view.viewer_error = false;
                cx.notify();
            }))
            .action(
                action_button("assets-viewer-reveal", reveal.is_some(), cx)
                    .ghost()
                    .label(t!("assets.action.reveal"))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(path) = reveal.clone()
                            && let Some(entry) = view
                                .entries
                                .iter()
                                .find(|entry| entry.path() == &path)
                                .cloned()
                        {
                            view.reveal(&entry, cx);
                        }
                    })),
            );
        alert.into_any_element()
    }

    fn render_import_error(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.import_error.clone() {
            Some(message) => InlineAlert::new("assets-import-error", message)
                .tone(StatusTone::Warning)
                .dismissible(true)
                .on_close(cx.listener(|view, _, _, cx| {
                    view.import_error = None;
                    cx.notify();
                }))
                .into_any_element(),
            None => div().into_any_element(),
        }
    }

    fn render_preference_error(&self, cx: &mut Context<Self>) -> AnyElement {
        if !self.preference_error {
            return div().into_any_element();
        }
        InlineAlert::new("assets-preferences-error", t!("assets.preferences.failed"))
            .tone(StatusTone::Warning)
            .action(
                action_button("assets-preferences-retry", true, cx)
                    .label(t!("assets.action.retry"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.preference_queue.record(view.preferences);
                        view.flush_preferences(cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let action_size = if self.sidebar {
            ControlSize::Small
        } else {
            size
        };
        let page_variant = if self.sidebar {
            EmptyStateVariant::Inline
        } else {
            EmptyStateVariant::Page
        };
        if self.no_project {
            let mut state = EmptyState::new(
                "assets-empty-no-project",
                Icon::new(concept(Concept::AssetLibrary)),
                t!("assets.empty.no_project"),
            )
            .variant(page_variant)
            .description(t!("assets.empty.no_project_description"));
            if !self.sidebar {
                state = state
                    .artwork(empty_art_path(EmptyArtScene::Assets, theme.mode))
                    .art(Some(GenerativeArt::new(202).tone(ArtTone::Soft)));
            }
            return v_flex()
                .size_full()
                .min_h_0()
                .items_center()
                .justify_center()
                .bg(theme.colors.surface.panel)
                .child(state)
                .into_any_element();
        }
        let filtered = self.has_query_or_filter(cx);
        let empty = if filtered {
            EmptyState::new(
                "assets-empty-filtered",
                Icon::new(concept(Concept::Search)),
                t!("assets.empty.filtered"),
            )
            .variant(EmptyStateVariant::Inline)
            .action(
                action_button_sized("assets-clear-filters", true, action_size, cx)
                    .ghost()
                    .label(t!("assets.action.clear_filters"))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.filter = None;
                        view.query.update(cx, |input, cx| input.clean(window, cx));
                        view.reload(cx);
                        cx.notify();
                    })),
            )
        } else {
            let mut state = EmptyState::new(
                "assets-empty",
                Icon::new(concept(Concept::AssetLibrary)),
                t!("assets.empty"),
            )
            .variant(page_variant)
            .description(t!("assets.empty.drop"))
            .action(
                action_button_sized("assets-empty-import", true, action_size, cx)
                    .label(t!("assets.action.import"))
                    .on_click(cx.listener(|view, _, _, cx| view.import(cx))),
            );
            if !self.sidebar {
                state = state
                    .artwork(empty_art_path(EmptyArtScene::Assets, theme.mode))
                    .art(Some(GenerativeArt::new(202).tone(ArtTone::Soft)));
            }
            state
        };
        v_flex()
            .size_full()
            .min_h_0()
            .items_center()
            .justify_center()
            .bg(theme.colors.surface.panel)
            .child(empty)
            .into_any_element()
    }

    fn render_grid(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        if self.loading && self.entries.is_empty() {
            return v_flex()
                .size_full()
                .min_h_0()
                .items_center()
                .justify_center()
                .gap(theme.style.space.control_gap)
                .child(Spinner::new().with_size(ControlSize::Size(px(14.))))
                .child(
                    crate::design::typography(div(), TypographyRole::Caption, size, cx)
                        .text_color(theme.colors.text.secondary)
                        .child(t!("assets.loading")),
                )
                .into_any_element();
        }
        if let Some(error) = self.load_error.as_ref() {
            let message = localize_error(error).message;
            return v_flex()
                .size_full()
                .min_h_0()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w_full()
                        .max_w(theme.style.layout.reading_width)
                        .child(
                            InlineAlert::new("assets-list-error", SharedString::from(message))
                                .title(t!("assets.list.failed"))
                                .tone(StatusTone::Danger)
                                .action(
                                    action_button("assets-list-retry", true, cx)
                                        .label(t!("assets.action.retry"))
                                        .on_click(cx.listener(|view, _, _, cx| view.reload(cx))),
                                ),
                        ),
                )
                .into_any_element();
        }
        if self.view_model.is_empty() {
            return self.render_empty(cx);
        }
        let view = cx.weak_entity();
        let reveal = self.reveal.clone();
        MediaGrid::new("assets-media-grid", self.grid_state.clone())
            .view(self.view)
            .density(self.density)
            .items(self.view_model.clone())
            .selected_ids(Arc::from(self.selected.clone()))
            .selection_mode(self.selection_mode)
            .sort(self.sort_column, self.sort_descending)
            .when(!self.sidebar, |grid| {
                grid.map_item(move |id, item, window, cx| reveal.item(id, item, window, cx))
            })
            .on_open({
                let view = view.clone();
                move |id, window, cx| {
                    if let Some(view) = view.upgrade() {
                        let id = id.clone();
                        apply_to_view(&view, cx, |view, cx| view.open_by_id(&id, window, cx));
                    }
                }
            })
            .on_change({
                let view = view.clone();
                move |ids, window, cx| {
                    if let Some(view) = view.upgrade() {
                        let ids = ids.clone();
                        apply_to_view(&view, cx, |view, cx| view.change_selection(ids, window, cx));
                    }
                }
            })
            .on_sort({
                let view = view.clone();
                move |column, _, cx| {
                    if let Some(view) = view.upgrade() {
                        let column = *column;
                        apply_to_view(&view, cx, |view, cx| view.set_sort_column(column, cx));
                    }
                }
            })
            .into_any_element()
    }

    fn render_collection_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .when_some(self.append_error.as_ref(), |column, error| {
                column.child(
                    InlineAlert::new(
                        "assets-append-error",
                        SharedString::from(localize_error(error).message),
                    )
                    .tone(StatusTone::Danger)
                    .action(
                        action_button("assets-append-retry", true, cx)
                            .label(t!("assets.action.retry"))
                            .on_click(cx.listener(|view, _, _, cx| view.load_more(cx))),
                    ),
                )
            })
            .when(
                self.metadata_loading && self.page.cursor.is_some(),
                |column| {
                    column.child(
                        h_flex()
                            .w_full()
                            .justify_center()
                            .child(Spinner::new().with_size(ControlSize::Size(px(14.)))),
                    )
                },
            )
            .when(
                self.page.cursor.is_some() && !self.metadata_loading && self.append_error.is_none(),
                |column| {
                    column.child(
                        action_button("assets-load-more", true, cx)
                            .ghost()
                            .label(t!("assets.action.load_more"))
                            .on_click(cx.listener(|view, _, _, cx| view.load_more(cx))),
                    )
                },
            )
            .when(self.page.truncated, |column| {
                column.child(
                    crate::design::typography(
                        div().min_w_0().truncate(),
                        TypographyRole::Metadata,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.muted)
                    .child(SharedString::from(
                        t!("assets.count.truncated").into_owned(),
                    )),
                )
            })
            .into_any_element()
    }

    fn render_collection(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let inner_height = (self.content_height
            - theme.style.space.panel_padding
            - theme.style.space.panel_padding
            - theme.style.border.width
            - theme.style.border.width)
            .max(px(0.));
        let empty = self.view_model.is_empty();
        let view = cx.weak_entity();
        let skipped_view = cx.weak_entity();
        let collection = v_flex()
            .w_full()
            .h(inner_height)
            .min_h_0()
            .gap(theme.style.space.control_gap)
            .when(self.viewer_error, |column| {
                column.child(self.render_viewer_error(cx))
            })
            .when(self.preference_error, |column| {
                column.child(self.render_preference_error(cx))
            })
            .when(self.import_error.is_some(), |column| {
                column.child(self.render_import_error(cx))
            })
            .child(
                div()
                    .id("assets-grid-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .on_scroll(cx.listener(|view, _, _, cx| view.schedule_load_more(cx)))
                    .child(self.render_grid(cx)),
            )
            .when(
                self.page.cursor.is_some() || self.append_error.is_some() || self.page.truncated,
                |column| column.child(self.render_collection_footer(cx)),
            );
        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .gap(theme.style.space.control_gap)
            .child(
                DropZone::new("assets-drop")
                    .frameless()
                    .p(theme.style.space.panel_padding)
                    .rounded(theme.style.radius.md)
                    .bg(theme.colors.surface.panel)
                    .border(theme.style.border.width)
                    .border_color(if empty {
                        theme.colors.border.subtle
                    } else {
                        theme.colors.border.subtle.alpha(0.)
                    })
                    .when(empty, |zone| zone.border_dashed())
                    .accepts(vec![
                        AssetType::Image,
                        AssetType::Video,
                        AssetType::Audio,
                        AssetType::Document,
                        AssetType::Model3d,
                        AssetType::Other,
                    ])
                    .on_drop_paths(move |paths, _, cx| {
                        if let Some(view) = view.upgrade() {
                            let paths = paths.to_vec();
                            apply_to_view(&view, cx, |view, cx| view.import_paths(paths, cx));
                        }
                    })
                    .on_skipped_paths(move |_, _, cx| {
                        if let Some(view) = skipped_view.upgrade() {
                            apply_to_view(&view, cx, |view, cx| {
                                view.show_import_error(
                                    SharedString::from(t!("assets.import.skipped").into_owned()),
                                    cx,
                                );
                            });
                        }
                    })
                    .child(collection),
            )
            .into_any_element()
    }

    fn render_split(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let folder_width = if self.show_folders() {
            px(FOLDER_PANEL_WIDTH) + theme.style.space.panel_gap
        } else {
            px(0.)
        };
        let available = (self.body_width - folder_width).max(px(0.));
        let main_min = px(COMPACT_SLOT_WIDTH) + theme.style.layout.grid_gutter_compact;
        let view = cx.weak_entity();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                AppSplit::horizontal("assets-detail-split", &self.split_state)
                    .available(available)
                    .main(main_min, self.render_collection(cx))
                    .panel(
                        SplitPanel::new("asset-details")
                            .side(Side::Right)
                            .default(self.detail_width)
                            .range(px(DETAIL_MIN_WIDTH)..px(DETAIL_MAX_WIDTH))
                            .child(self.render_detail(window, cx)),
                    )
                    .on_persist(move |widths, cx| {
                        let Some(width) = widths.last().copied() else {
                            return;
                        };
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |view, cx| {
                                view.detail_width = width;
                                cx.notify();
                            });
                        }
                    }),
            )
            .into_any_element()
    }

    fn render_overlay(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.render_collection(cx))
            .child(self.detail_overlay("assets-detail-overlay", window, cx))
            .into_any_element()
    }

    fn render_body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let view = cx.weak_entity();
        let pending = self.geometry_pending.clone();
        let measured = self.measured.clone();
        v_flex()
            .id("assets-body")
            .w_full()
            .h(self.content_height)
            .min_w_0()
            .min_h_0()
            .gap(theme.style.space.panel_gap)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .items_stretch()
                    .gap(theme.style.space.panel_gap)
                    .when(self.show_folders(), |row| {
                        row.child(self.render_folder_panel(window, cx))
                    })
                    .child(if self.split {
                        self.render_split(window, cx)
                    } else {
                        self.render_overlay(window, cx)
                    }),
            )
            .on_prepaint(move |bounds, window, cx| {
                let changed = {
                    let mut current = measured.borrow_mut();
                    if current.body == Some(bounds) {
                        false
                    } else {
                        current.body = Some(bounds);
                        true
                    }
                };
                if changed {
                    schedule_geometry(view.clone(), pending.clone(), window, cx);
                }
            })
            .into_any_element()
    }

    fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let control_gap = theme.style.space.control_gap;
        let size = theme.style.default_size;
        let import_label: SharedString = t!("assets.action.import").into_owned().into();
        let select_label: SharedString = t!("assets.action.select").into_owned().into();
        let details_label: SharedString = t!("assets.action.show_details").into_owned().into();
        let selection_active = self.selection_mode || !self.selected.is_empty();
        let details = IconButton::new(
            "assets-details",
            Icon::new(concept(Concept::Inspector)),
            details_label.clone(),
        )
        .with_size(ControlSize::Small)
        .tooltip(details_label)
        .on_click(cx.listener(|view, _, window, cx| view.open_details(window, cx)));
        let import = IconButton::new(
            "assets-sidebar-import",
            Icon::new(IconName::FilePlus),
            import_label.clone(),
        )
        .with_size(ControlSize::Small)
        .tooltip(import_label)
        .on_click(cx.listener(|view, _, _, cx| view.import(cx)));
        let select = IconButton::new(
            "assets-sidebar-select",
            Icon::new(IconName::MousePointer2),
            select_label.clone(),
        )
        .with_size(ControlSize::Small)
        .tooltip(select_label)
        .selected(selection_active)
        .on_click(cx.listener(|view, _, _, cx| {
            view.selection_mode = true;
            cx.notify();
        }));
        let view_for_prepaint = cx.weak_entity();
        let pending = self.geometry_pending.clone();
        let measured = self.measured.clone();
        let skipped_view = cx.weak_entity();
        let drop_view = cx.weak_entity();
        div()
            .id("assets-sidebar-view")
            .relative()
            .size_full()
            .min_h_0()
            .on_prepaint(move |bounds, window, cx| {
                let changed = {
                    let mut current = measured.borrow_mut();
                    current.scale_factor = window.scale_factor();
                    if current.root == Some(bounds) {
                        false
                    } else {
                        current.root = Some(bounds);
                        true
                    }
                };
                if changed {
                    schedule_geometry(view_for_prepaint.clone(), pending.clone(), window, cx);
                }
            })
            .child(
                v_flex()
                    .id("assets-sidebar-column")
                    .size_full()
                    .min_h_0()
                    .gap(control_gap)
                    .child(
                        SearchField::new(&self.query)
                            .clearable(true)
                            .with_size(ControlSize::Small),
                    )
                    .child(self.render_folders_menu(cx))
                    .child(self.render_type_filter_menu(cx))
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap(control_gap)
                            .child(import)
                            .child(select)
                            .when(selection_active, |row| row.child(details)),
                    )
                    .when(selection_active, |column| {
                        let count = format::integer(self.selected.len() as i64);
                        column.child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .justify_between()
                                .gap(control_gap)
                                .child(
                                    crate::design::typography(
                                        div().min_w_0().truncate(),
                                        TypographyRole::Caption,
                                        size,
                                        cx,
                                    )
                                    .text_color(theme.colors.text.secondary)
                                    .child(SharedString::from(
                                        t!("design.selection.count", count = count).into_owned(),
                                    )),
                                )
                                .child(
                                    link_button("assets-sidebar-deselect", true, cx)
                                        .label(t!("design.selection.deselect"))
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.clear_selection(window, cx);
                                        })),
                                ),
                        )
                    })
                    .when_some(self.folder_error.as_ref(), |column, error| {
                        column.child(
                            InlineAlert::new(
                                "assets-sidebar-folders-error",
                                SharedString::from(localize_error(error).message),
                            )
                            .title(t!("assets.folders.failed"))
                            .tone(StatusTone::Danger)
                            .action(
                                action_button("assets-sidebar-folders-retry", true, cx)
                                    .label(t!("assets.action.retry"))
                                    .on_click(cx.listener(|view, _, _, cx| view.reload(cx))),
                            ),
                        )
                    })
                    .when(self.viewer_error, |column| {
                        column.child(self.render_viewer_error(cx))
                    })
                    .when(self.import_error.is_some(), |column| {
                        column.child(self.render_import_error(cx))
                    })
                    .child(
                        DropZone::new("assets-sidebar-drop")
                            .frameless()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .accepts(vec![
                                AssetType::Image,
                                AssetType::Video,
                                AssetType::Audio,
                                AssetType::Document,
                                AssetType::Model3d,
                                AssetType::Other,
                            ])
                            .on_drop_paths(move |paths, _, cx| {
                                if let Some(view) = drop_view.upgrade() {
                                    let paths = paths.to_vec();
                                    apply_to_view(&view, cx, |view, cx| {
                                        view.import_paths(paths, cx)
                                    });
                                }
                            })
                            .on_skipped_paths(move |_, _, cx| {
                                if let Some(view) = skipped_view.upgrade() {
                                    apply_to_view(&view, cx, |view, cx| {
                                        view.show_import_error(
                                            SharedString::from(
                                                t!("assets.import.skipped").into_owned(),
                                            ),
                                            cx,
                                        );
                                    });
                                }
                            })
                            .child(
                                div()
                                    .id("assets-sidebar-grid-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .on_scroll(cx.listener(|view, _, _, cx| {
                                        view.schedule_load_more(cx)
                                    }))
                                    .child(self.render_grid(cx)),
                            ),
                    )
                    .when(
                        self.page.cursor.is_some()
                            || self.append_error.is_some()
                            || self.page.truncated,
                        |column| column.child(self.render_collection_footer(cx)),
                    ),
            )
            .child(self.detail_overlay("assets-sidebar-detail", window, cx))
            .into_any_element()
    }

    fn detail_overlay(
        &self,
        id: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> OverlayPanel {
        let dismiss = cx.weak_entity();
        let exit = cx.weak_entity();
        let overlay_width = if self.sidebar {
            sidebar_overlay_width(self.body_width, self.detail_width)
        } else {
            self.detail_width
        };
        OverlayPanel::new(id, Side::Right)
            .header(OverlayHeader::Close)
            .width(overlay_width)
            .present(self.detail_open)
            .focus_handle(self.detail_focus.clone())
            .restore_focus(self.collection_focus.clone())
            .on_dismiss(move |_, cx| {
                if let Some(view) = dismiss.upgrade() {
                    view.update(cx, |view, cx| view.dismiss_details(cx));
                }
            })
            .when(self.exiting_details.is_some(), |panel| {
                panel.on_exited(move |window, cx| {
                    if let Some(view) = exit.upgrade() {
                        view.update(cx, |view, cx| {
                            if !view.detail_open && view.exiting_details.take().is_some() {
                                view.update_detail_interest(window, cx);
                                cx.notify();
                            }
                        });
                    }
                })
            })
            .when(
                self.detail_open || self.exiting_details.is_some(),
                |panel| panel.child(self.render_detail(window, cx)),
            )
    }

    fn render_detail(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let selected = self.detail_entries();
        let body: AnyElement = match selected.as_slice() {
            [] => crate::design::typography(div().min_w_0(), TypographyRole::Caption, size, cx)
                .text_color(theme.colors.text.muted)
                .child(t!("assets.detail.empty"))
                .into_any_element(),
            [entry] => self.render_detail_single(entry, window, cx),
            entries => {
                let images: Vec<&MediaEntry> = entries
                    .iter()
                    .copied()
                    .filter(|entry| entry.asset_type() == AssetType::Image)
                    .collect();
                let all_files = entries
                    .iter()
                    .all(|entry| entry.asset_type() != AssetType::Directory);
                let bulk_add = all_files
                    && entries.iter().all(|entry| supports_bulk_canvas(entry))
                    && self.active_canvas_path(cx).is_some();
                let compare = entries.len() == 2
                    && images.len() == 2
                    && images[0].path() != images[1].path();
                let add_paths: Vec<AssetPath> = entries
                    .iter()
                    .map(|entry| entry.path().clone())
                    .collect();
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .child(
                        crate::design::typography(
                            div().min_w_0(),
                            TypographyRole::Caption,
                            size,
                            cx,
                        )
                        .child(SharedString::from(t!(
                            "design.selection.count",
                            count = format::integer(entries.len() as i64)
                        ))),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .gap(theme.style.space.control_gap)
                            .when(compare, |row| {
                                row.child(
                                    action_button("assets-detail-compare", true, cx)
                                        .ghost()
                                        .icon(Icon::new(concept(Concept::Compare)))
                                        .label(t!("assets.action.compare"))
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            view.compare_selected(window, cx);
                                        })),
                                )
                            })
                            .when(bulk_add, |row| {
                                let add_paths = add_paths.clone();
                                row.child(
                                    action_button("assets-detail-bulk-add", true, cx)
                                        .ghost()
                                        .icon(Icon::new(concept(Concept::Add)))
                                        .label(t!("assets.action.add_to_canvas"))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.add_to_canvas(add_paths.clone(), window, cx);
                                        })),
                                )
                            })
                            .when(all_files, |row| {
                                row.child(
                                    action_button("assets-detail-bulk-delete", true, cx)
                                        .ghost()
                                        .icon(Icon::new(concept(Concept::Delete)))
                                        .text_color(theme.colors.status.danger)
                                        .label(t!("assets.action.delete"))
                                        .on_click(cx.listener(|view, _, window, cx| {
                                            let targets = view.frozen_selected(true);
                                            view.open_bulk_delete(targets, window, cx);
                                        })),
                                )
                            }),
                    )
                    .into_any_element()
            }
        };
        Surface::new()
            .variant(SurfaceVariant::Card)
            .size_full()
            .min_h_0()
            .child(
                ScrollRegion::new("asset-details-scroll").child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .gap(theme.style.space.section_gap)
                        .child(body),
                ),
            )
            .into_any_element()
    }

    fn render_detail_single(
        &self,
        entry: &MediaEntry,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<AppTheme>().clone();
        let size = theme.style.default_size;
        let item = self.detail_item(entry, cx);
        let image = entry.asset_type() == AssetType::Image;
        let presentation = if image {
            let request = ThumbnailRequest::new(
                item.clone(),
                self.detail_request_size(),
                window.scale_factor(),
                MediaFit::Contain,
                DecodeTier::Thumbnail,
            );
            Some(self.details_cache.read(cx).presentation(&request))
        } else {
            None
        };
        let source = if image {
            project_media_source(entry)
        } else {
            MediaSource::Placeholder(MediaState::PosterUnavailable)
        };
        let mut media_frame = MediaFrame::new("asset-detail-frame", source)
            .asset_type(entry.asset_type())
            .fit(MediaFit::Contain)
            .aspect(Some(DETAIL_FRAME_ASPECT));
        if let Some(presentation) = presentation {
            media_frame = media_frame.presentation(presentation);
        }
        let (add_enabled, add_reason) = self.can_add_single(entry, cx);
        let reveal_entry = entry.clone();
        let preview_entry = entry.clone();
        let add_entry = entry.clone();
        let delete_entry = entry.clone();
        let frame_measurer = cx.weak_entity();
        let frame = div()
            .w_full()
            .min_w_0()
            .on_prepaint(move |bounds, window, cx| {
                let Some(view) = frame_measurer.upgrade() else {
                    return;
                };
                let size = bounds.size;
                window.defer(cx, move |window, cx| {
                    view.update(cx, |view, cx| {
                        view.observe_detail_frame(size, window, cx);
                    });
                });
            })
            .child(media_frame);
        let previewable = matches!(
            entry.asset_type(),
            AssetType::Image | AssetType::Video | AssetType::Audio
        );
        let deletable = entry.asset_type() != AssetType::Directory;
        let add_tooltip = add_reason.clone();
        v_flex()
            .w_full()
            .min_w_0()
            .gap(theme.style.space.control_gap)
            .child(
                crate::design::typography(
                    div().min_w_0().truncate(),
                    TypographyRole::SectionTitle,
                    size,
                    cx,
                )
                .child(SharedString::from(entry.name().to_owned())),
            )
            .child(frame)
            .when_some(media_section(entry.path()), |column, section| {
                column.child(
                    crate::design::typography(
                        div().min_w_0().truncate(),
                        TypographyRole::Caption,
                        size,
                        cx,
                    )
                    .text_color(theme.colors.text.secondary)
                    .child(SharedString::from(
                        t!("assets.detail.section", section = section.label()).into_owned(),
                    )),
                )
            })
            .child(
                MediaInfo::new(item)
                    .now_ms(crate::snapshot::snapshot_now_millis())
                    .provenance(None),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap(theme.style.space.control_gap)
                    .when(previewable, |row| {
                        row.child(
                            action_button("assets-detail-preview", true, cx)
                                .ghost()
                                .icon(Icon::new(concept(Concept::Preview)))
                                .label(t!("assets.action.preview"))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.preview_from_detail(preview_entry.clone(), window, cx);
                                })),
                        )
                    })
                    .child(
                        action_button("assets-detail-add", add_enabled, cx)
                            .ghost()
                            .icon(Icon::new(concept(Concept::Add)))
                            .label(t!("assets.action.add_to_canvas"))
                            .when(!add_enabled, |button| button.tooltip(add_tooltip.clone()))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.add_to_canvas(vec![add_entry.path().clone()], window, cx);
                            })),
                    )
                    .child(
                        action_button("assets-detail-reveal", true, cx)
                            .ghost()
                            .icon(Icon::new(concept(Concept::Reveal)))
                            .label(t!("assets.action.reveal"))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.reveal(&reveal_entry, cx);
                            })),
                    )
                    .when(deletable, |row| {
                        row.child(
                            action_button("assets-detail-delete", true, cx)
                                .ghost()
                                .icon(Icon::new(concept(Concept::Delete)))
                                .text_color(theme.colors.status.danger)
                                .label(t!("assets.action.delete"))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.open_single_delete(&delete_entry, window, cx);
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    fn preview_from_detail(
        &mut self,
        entry: MediaEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.detail_open && !self.split {
            self.close_detail_overlay(window, cx);
            let path = entry.path().clone();
            let directory = self.current.clone();
            let generation = self.page.generation;
            let view = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                let Some(view) = view.upgrade() else {
                    return;
                };
                view.update(cx, |view, cx| {
                    if view.page.generation != generation || view.current != directory {
                        return;
                    }
                    let Some(entry) = view
                        .entries
                        .iter()
                        .find(|entry| entry.path() == &path)
                        .cloned()
                    else {
                        return;
                    };
                    view.preview(&entry, false, window, cx);
                });
            });
            return;
        }
        self.preview(&entry, false, window, cx);
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .min_w_0()
            .gap(cx.global::<AppTheme>().style.space.control_gap)
            .child(self.render_type_strip(cx))
            .child(if self.selection_mode {
                self.render_selection_bar(cx)
            } else {
                self.render_filter_bar(cx)
            })
            .into_any_element()
    }
}

fn density_label(density: Density) -> SharedString {
    let key = match density {
        Density::Compact => "assets.density.compact",
        Density::Standard => "assets.density.standard",
        Density::Comfortable => "assets.density.comfortable",
    };
    t!(key).into_owned().into()
}

fn sidebar_overlay_width(available: Pixels, detail_width: Pixels) -> Pixels {
    if available > px(0.) {
        detail_width.min(available)
    } else {
        detail_width
    }
}

fn apply_to_view(
    view: &Entity<AssetLibraryView>,
    cx: &mut App,
    update: impl FnOnce(&mut AssetLibraryView, &mut Context<AssetLibraryView>),
) {
    view.update(cx, update);
}

fn theme_control_gap(cx: &App) -> Pixels {
    cx.global::<AppTheme>().style.space.control_gap
}

pub(crate) fn open_failure_dialog(
    title: SharedString,
    failures: Vec<(String, String)>,
    window: &mut Window,
    cx: &mut App,
) {
    let failures = Rc::new(failures);
    let list_scroll = ScrollHandle::new();
    window.open_app_dialog(cx, move |_window, cx| {
        let list_scroll = list_scroll.clone();
        let theme = cx.global::<AppTheme>().clone();
        let rows: Vec<AnyElement> = failures
            .iter()
            .map(|(name, reason)| {
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap(theme.style.space.control_gap)
                    .justify_between()
                    .child(
                        crate::design::typography(
                            div().min_w_0().truncate(),
                            TypographyRole::Caption,
                            theme.style.default_size,
                            cx,
                        )
                        .child(SharedString::from(name.clone())),
                    )
                    .child(
                        crate::design::typography(
                            div().min_w_0().truncate(),
                            TypographyRole::Metadata,
                            theme.style.default_size,
                            cx,
                        )
                        .text_color(theme.colors.text.muted)
                        .child(SharedString::from(reason.clone())),
                    )
                    .into_any_element()
            })
            .collect();
        AppDialog::new("asset-delete-failures")
            .variant(DialogVariant::Confirm)
            .size(DialogSize::Medium)
            .title(title.clone())
            .actions(DialogActions::new().cancel(t!("shell.action.close")))
            .child(
                v_flex()
                    .id("assets-delete-failures-list")
                    .w_full()
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .track_scroll(&list_scroll)
                    .on_scroll({
                        let list_scroll = list_scroll.clone();
                        move |event, window, cx| {
                            contain_vertical_scroll(&list_scroll, event, window, cx)
                        }
                    })
                    .gap(theme.style.space.control_gap)
                    .children(rows),
            )
    });
}

impl gpui_kit::EventEmitter<Navigate> for AssetLibraryView {}

impl Render for AssetLibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.sidebar {
            return self.render_sidebar(window, cx);
        }
        let view = cx.weak_entity();
        let pending = self.geometry_pending.clone();
        let measured = self.measured.clone();
        let page = PageScaffold::new("assets-page")
            .width(PageWidth::Browse)
            .title(t!("assets.title"))
            .actions(self.render_header_actions(cx))
            .toolbar(self.render_toolbar(cx))
            .child(self.render_body(window, cx));
        div()
            .id("assets-route")
            .size_full()
            .min_h_0()
            .on_prepaint(move |bounds, window, cx| {
                let changed = {
                    let mut current = measured.borrow_mut();
                    current.scale_factor = window.scale_factor();
                    if current.root == Some(bounds) {
                        false
                    } else {
                        current.root = Some(bounds);
                        true
                    }
                };
                if changed {
                    schedule_geometry(view.clone(), pending.clone(), window, cx);
                }
            })
            .child(page)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use app::test_support::TestAppHarness;
    use app::{CreativeDefaults, NewSemanticProject};
    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{
        Context, FocusHandle, IntoElement, MouseButton, Render, ScrollDelta, TestAppContext, Window,
        div, point, px, size,
    };
    use serde_json::{Map, Value};
    use theme::{ThemePreference, ThemeRegistry};

    use super::*;

    fn id(value: &str) -> ElementId {
        ElementId::from(SharedString::from(value.to_owned()))
    }

    const ASSET_WAIT_DEADLINE: Duration = Duration::from_secs(120);

    fn pump_assets_until(
        runtime: &tokio::runtime::Runtime,
        window: &mut gpui_kit::VisualTestContext,
        view: &Entity<AssetLibraryView>,
        condition: impl Fn(&AssetLibraryView) -> bool,
        message: &str,
    ) {
        let deadline = Instant::now() + ASSET_WAIT_DEADLINE;
        loop {
            window.run_until_parked();
            window.update(|window, cx| window.render_frame(cx));
            window.run_until_parked();
            if window.update(|_, cx| condition(view.read(cx))) {
                return;
            }
            assert!(Instant::now() < deadline, "{message}");
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
        }
    }

    fn path(value: &str) -> AssetPath {
        AssetPath::parse(value).expect("asset path")
    }

    fn sort_row_for(
        name: &'static str,
        path: &'static str,
        asset_type: AssetType,
        size: Option<u64>,
        modified_ms: Option<u64>,
    ) -> SortRow<'static> {
        SortRow {
            name,
            path,
            asset_type,
            size,
            modified_ms,
            dimensions: None,
        }
    }

    fn asset_ref(path_value: &str, name: &str, directory: bool) -> AssetRef {
        AssetRef {
            id: entry_id(&path(path_value)),
            path: path(path_value),
            name: name.to_owned(),
            directory,
            revision: None,
            file_info: None,
        }
    }

    fn frozen_asset_ref(
        handle: &app::AppHandle,
        runtime: &tokio::runtime::Runtime,
        path_value: &str,
        name: &str,
    ) -> AssetRef {
        let workspace_path = WorkspacePath::parse(path_value).expect("workspace path");
        let source = runtime
            .block_on(handle.project_file_source(&workspace_path))
            .expect("file source");
        let mut target = asset_ref(path_value, name, false);
        target.revision = source.revision().cloned();
        target.file_info = Some(source.info().clone());
        target
    }

    fn wait_for_dialog(
        runtime: &tokio::runtime::Runtime,
        window: &mut gpui_kit::VisualTestContext,
    ) {
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            window.run_until_parked();
            if window.update(|window, cx| window.has_active_dialog(cx)) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "delete confirmation never opened"
            );
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
    }

    fn preference_values(pair: AssetPreferences) -> Map<String, Value> {
        let mut map = Map::new();
        for (path, value) in preference_patch(pair).paths() {
            let (last, parents) = path.split_last().expect("path segment");
            let mut cursor = &mut map;
            for segment in parents {
                let entry = cursor
                    .entry(segment.clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                cursor = entry.as_object_mut().expect("object");
            }
            cursor.insert(last.clone(), value.clone());
        }
        map
    }

    #[test]
    fn asset_preferences_default_and_round_trip_all_values() {
        assert_eq!(
            decode_preferences(&Map::new()),
            AssetPreferences {
                view: MediaView::Grid,
                density: Density::Standard,
            }
        );
        let pairs = [
            (MediaView::Grid, Density::Compact),
            (MediaView::Grid, Density::Standard),
            (MediaView::Grid, Density::Comfortable),
            (MediaView::Rows, Density::Compact),
            (MediaView::Rows, Density::Standard),
            (MediaView::Rows, Density::Comfortable),
            (MediaView::List, Density::Compact),
            (MediaView::List, Density::Standard),
            (MediaView::List, Density::Comfortable),
        ];
        for (view, density) in pairs {
            let pair = AssetPreferences { view, density };
            let patch = preference_patch(pair);
            assert_eq!(patch.paths().len(), 2);
            assert_eq!(
                patch.paths()[0].0,
                vec![
                    "settings".to_owned(),
                    "ui".to_owned(),
                    "assets".to_owned(),
                    "view".to_owned(),
                ]
            );
            assert_eq!(
                patch.paths()[1].0,
                vec![
                    "settings".to_owned(),
                    "ui".to_owned(),
                    "assets".to_owned(),
                    "density".to_owned(),
                ]
            );
            assert_eq!(decode_preferences(&preference_values(pair)), pair);
        }
        let mut ui = preference_values(AssetPreferences {
            view: MediaView::List,
            density: Density::Compact,
        });
        let assets = ui
            .get_mut("settings")
            .and_then(Value::as_object_mut)
            .and_then(|settings| settings.get_mut("ui"))
            .and_then(Value::as_object_mut)
            .and_then(|ui| ui.get_mut("assets"))
            .and_then(Value::as_object_mut)
            .expect("assets settings");
        assets.insert("unrelated".to_owned(), Value::String("keep".to_owned()));
        let decoded = decode_preferences(&ui);
        assert_eq!(decoded.view, MediaView::List);
        assert_eq!(decoded.density, Density::Compact);
        assert_eq!(
            ui.get("settings")
                .and_then(|settings| settings.get("ui"))
                .and_then(|ui| ui.get("assets"))
                .and_then(|assets| assets.get("unrelated"))
                .and_then(Value::as_str),
            Some("keep")
        );

        let mut invalid_assets = Map::new();
        invalid_assets.insert("view".to_owned(), Value::String("tiles".to_owned()));
        invalid_assets.insert("density".to_owned(), Value::String("roomy".to_owned()));
        invalid_assets.insert("unrelated".to_owned(), Value::Bool(true));
        let mut invalid_ui = Map::new();
        invalid_ui.insert("assets".to_owned(), Value::Object(invalid_assets));
        let mut invalid_settings = Map::new();
        invalid_settings.insert("ui".to_owned(), Value::Object(invalid_ui));
        let mut invalid = Map::new();
        invalid.insert("settings".to_owned(), Value::Object(invalid_settings));
        let decoded = decode_preferences(&invalid);
        assert_eq!(decoded.view, MediaView::Grid);
        assert_eq!(decoded.density, Density::Standard);
    }

    #[test]
    fn explicit_selection_mode_survives_a_refresh_without_a_selection() {
        assert!(selection_mode_after_refresh(true, false, 0));
        assert!(selection_mode_after_refresh(true, true, 2));
        assert!(!selection_mode_after_refresh(true, true, 0));
        assert!(!selection_mode_after_refresh(false, false, 0));
    }

    #[test]
    fn asset_listing_accepts_only_the_latest_generation() {
        let mut page = PageState::<()>::default();
        let first = page.begin();
        assert!(page.accept_first(first, None, false));

        let second = page.begin();
        assert!(!page.accept_first(first, None, false));
        assert!(page.accept_first(second, None, false));

        let mut selected = vec![id("a"), id("b"), id("c")];
        retain_visible(&mut selected, &[id("b"), id("c")]);
        assert_eq!(selected, vec![id("b"), id("c")]);
    }

    #[test]
    fn retained_media_reports_a_localized_count() {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        assert_eq!(retained_notice(0), None);
        assert_eq!(
            retained_notice(1).as_deref(),
            Some(rust_i18n::t!("assets.notice.retained_one", count = 1).as_ref())
        );
        assert_eq!(
            retained_notice(2).as_deref(),
            Some(rust_i18n::t!("assets.notice.retained", count = 2).as_ref())
        );
    }

    #[gpui_kit::test]
    fn assets_page_without_a_project_shows_the_empty_state(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let asset_view: Rc<RefCell<Option<Entity<AssetLibraryView>>>> = Rc::new(RefCell::new(None));
        let captured = asset_view.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let preferences = cx.new(|cx| UiPreferences::new(handle.clone(), None, cx));
            let view = cx.new(|cx| AssetLibraryView::new_page(state, preferences, window, cx));
            *captured.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = asset_view
            .borrow()
            .clone()
            .expect("asset library view attached");
        for _ in 0..40 {
            window.run_until_parked();
            if !window.update(|_, cx| view.read(cx).loading) {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        window.update(|_, cx| {
            let view = view.read(cx);
            assert!(view.no_project);
            assert!(view.load_error.is_none());
            assert!(view.entries.is_empty());
            assert!(view.view_model.is_empty());
        });
        window.update(|window, cx| {
            window.resize(size(px(960.), px(700.)));
            window.bounds_changed(cx);
        });
        for _ in 0..4 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window.run_until_parked();
        }
        window.update(|window, _| {
            for control in [
                "assets-type-all",
                "assets-type-image",
                "assets-type-video",
                "assets-type-audio",
                "assets-type-document",
                "assets-type-model3d",
                "assets-type-other",
                "assets-sort",
                "assets-select",
                "assets-view-grid",
                "assets-view-rows",
                "assets-view-list",
                "assets-density",
                "assets-details",
            ] {
                assert!(
                    window.try_find(control).is_some(),
                    "toolbar control {control} is missing"
                );
            }
            assert!(
                window.try_find("assets-type-filter").is_none(),
                "the type dropdown duplicates the type chip strip"
            );
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn sidebar_asset_view_loads_only_while_active(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        seed_media_project(&handle, &runtime, directory.path());
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let asset_view: Rc<RefCell<Option<Entity<AssetLibraryView>>>> = Rc::new(RefCell::new(None));
        let captured = asset_view.clone();
        let view_handle = handle.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let state = cx.new(|cx| AppState::new(view_handle.clone(), cx));
            let view = cx.new(|cx| AssetLibraryView::new_sidebar(state, window, cx));
            *captured.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = asset_view
            .borrow()
            .clone()
            .expect("asset library view attached");
        window.update(|_, cx| {
            let view = view.read(cx);
            assert!(!view.active);
            assert!(!view.loading);
            assert!(view.entries.is_empty());
        });
        window.update(|_, cx| {
            view.update(cx, |view, cx| view.set_active(true, cx));
            assert!(view.read(cx).loading);
        });
        for _ in 0..100 {
            window.run_until_parked();
            if !window.update(|_, cx| {
                let view = view.read(cx);
                view.loading || view.metadata_loading
            }) {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        window.update(|_, cx| {
            {
                let state = view.read(cx);
                assert!(!state.entries.is_empty());
                assert!(state.entries.iter().all(|entry| {
                    entry.asset_type == AssetType::Document && entry.mime_type.is_some()
                }));
            }
            view.update(cx, |view, cx| view.set_active(false, cx));
            assert!(!view.read(cx).snapshot_ready(cx));
            view.update(cx, |view, cx| view.reload(cx));
            assert!(!view.read(cx).loading);
            assert!(!view.read(cx).metadata_loading);
        });
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[test]
    fn media_sections_cover_only_managed_media_roots() {
        assert_eq!(media_section(&path("")), None);
        assert_eq!(
            media_section(&path("media/imports")),
            Some(MediaSection::Imports)
        );
        assert_eq!(
            media_section(&path("media/imports/folder")),
            Some(MediaSection::Imports)
        );
        assert_eq!(
            media_section(&path("media/outputs")),
            Some(MediaSection::Outputs)
        );
        assert_eq!(media_section(&path("media")), None);
        assert_eq!(media_section(&path("assets/imports")), None);
        assert_eq!(MediaSection::Imports.path(), "media/imports");
        assert_eq!(MediaSection::Outputs.path(), "media/outputs");
    }

    #[test]
    fn asset_sort_preserves_directories_and_puts_missing_last() {
        let directory = sort_row_for("Zulu", "zulu", AssetType::Directory, None, None);
        let missing = sort_row_for("Bravo", "bravo.png", AssetType::Image, None, None);
        let small = sort_row_for("Alpha", "alpha.png", AssetType::Image, Some(1), Some(1));
        let mut rows = [missing, small, directory];

        rows.sort_by(|left, right| compare_sort_rows(left, right, MediaSortColumn::Size, true));
        assert_eq!(rows[0].asset_type, AssetType::Directory);
        assert_eq!(rows[1].name, "Alpha");
        assert_eq!(rows[2].name, "Bravo");

        rows.sort_by(|left, right| compare_sort_rows(left, right, MediaSortColumn::Size, false));
        assert_eq!(rows[0].asset_type, AssetType::Directory);
        assert_eq!(rows[1].name, "Alpha");
        assert_eq!(rows[2].name, "Bravo");

        let tied_b = sort_row_for("Same", "b.png", AssetType::Image, Some(2), Some(2));
        let tied_a = sort_row_for("same", "a.png", AssetType::Image, Some(2), Some(2));
        let mut ties = [tied_b, tied_a];
        ties.sort_by(|left, right| compare_sort_rows(left, right, MediaSortColumn::Name, false));
        assert_eq!(ties[0].path, "a.png");
    }

    #[test]
    fn type_counts_ignore_folders_and_active_type_filter() {
        let counts = AssetTypeCounts::from_types([
            AssetType::Image,
            AssetType::Image,
            AssetType::Directory,
            AssetType::Video,
            AssetType::Other,
        ]);
        assert_eq!(counts.count(None), 4);
        assert_eq!(counts.count(Some(AssetType::Image)), 2);
        assert_eq!(counts.count(Some(AssetType::Video)), 1);
        assert_eq!(counts.count(Some(AssetType::Other)), 1);
        assert_eq!(counts.count(Some(AssetType::Directory)), 0);

        let appended = AssetTypeCounts::from_types([
            AssetType::Image,
            AssetType::Image,
            AssetType::Directory,
            AssetType::Video,
            AssetType::Other,
            AssetType::Audio,
        ]);
        assert_eq!(appended.count(None), 5);
        assert_eq!(appended.count(Some(AssetType::Audio)), 1);
    }

    #[test]
    fn zero_count_type_filters_are_muted_unless_selected() {
        assert_eq!(type_filter_tone(0, false), TypeFilterTone::Muted);
        assert_eq!(type_filter_tone(2, false), TypeFilterTone::Available);
        assert_eq!(type_filter_tone(0, true), TypeFilterTone::Selected);
    }

    #[test]
    fn type_and_view_controls_keep_stable_ids() {
        let ids: Vec<ElementId> = FILTERS.iter().copied().map(type_filter_id).collect();
        for (index, id) in ids.iter().enumerate() {
            assert!(
                ids[index + 1..].iter().all(|other| other != id),
                "duplicate type filter id"
            );
        }
        assert_eq!(type_filter_id(None), id("assets-type-all"));
        assert_eq!(
            type_filter_id(Some(AssetType::Image)),
            id("assets-type-image")
        );
        assert_eq!(view_mode_id(MediaView::Grid), "assets-view-grid");
        assert_eq!(view_mode_id(MediaView::Rows), "assets-view-rows");
        assert_eq!(view_mode_id(MediaView::List), "assets-view-list");
    }

    #[test]
    fn sidebar_detail_overlay_fits_the_available_panel_width() {
        assert_eq!(sidebar_overlay_width(px(0.), px(300.)), px(300.));
        assert_eq!(sidebar_overlay_width(px(220.), px(300.)), px(220.));
        assert_eq!(sidebar_overlay_width(px(320.), px(300.)), px(300.));
        assert_eq!(sidebar_overlay_width(px(420.), px(300.)), px(300.));
    }

    #[test]
    fn managed_media_items_reveal_their_project_file() {
        let entry = MediaEntry {
            path: path("media/imports/one.txt"),
            name: "one.txt".to_owned(),
            asset_type: AssetType::Other,
            size: None,
            modified_ms: None,
            mime_type: None,
            revision: None,
            file_info: None,
        };
        let item = media_item(&entry);
        assert_eq!(
            item.reveal(),
            Some(&RevealTarget::ProjectFile(
                WorkspacePath::parse("media/imports/one.txt").expect("project path")
            ))
        );
    }

    #[test]
    fn viewer_sequence_includes_images_video_and_audio_only() {
        let items = vec![
            MediaItem::new(
                id("a.png"),
                "a.png",
                AssetType::Image,
                MediaSource::Placeholder(MediaState::Ready),
            ),
            MediaItem::new(
                id("clip.mp4"),
                "clip.mp4",
                AssetType::Video,
                MediaSource::Placeholder(MediaState::Ready),
            ),
            MediaItem::new(
                id("folder"),
                "folder",
                AssetType::Directory,
                MediaSource::Placeholder(MediaState::Ready),
            ),
            MediaItem::new(
                id("b.png"),
                "b.png",
                AssetType::Image,
                MediaSource::Placeholder(MediaState::Ready),
            ),
        ];
        let (media, index) = viewer_sequence(&items, &id("b.png")).expect("image sequence");
        assert_eq!(media.len(), 3);
        assert_eq!(media[0].id(), &id("a.png"));
        assert_eq!(media[1].id(), &id("clip.mp4"));
        assert_eq!(media[2].id(), &id("b.png"));
        assert_eq!(index, 2);
        let (video, video_index) =
            viewer_sequence(&items, &id("clip.mp4")).expect("video sequence");
        assert_eq!(video.len(), 3);
        assert_eq!(video_index, 1);
        assert!(viewer_sequence(&items, &id("missing.png")).is_none());
    }

    #[test]
    fn bulk_target_keeps_order_and_rejects_stale_scope() {
        let first = asset_ref("a.png", "a.png", false);
        let second = asset_ref("b.png", "b.png", false);
        let folder = asset_ref("folder", "folder", true);
        let entries = [first.clone(), second.clone(), folder.clone()];
        let lookup = |wanted: &ElementId| entries.iter().find(|entry| entry.id == *wanted).cloned();

        let single = frozen_targets(
            &[second.id.clone(), folder.id.clone(), first.id.clone()],
            lookup,
            false,
        );
        assert_eq!(
            single
                .iter()
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>(),
            vec![second.path.clone(), folder.path.clone(), first.path.clone()]
        );
        let bulk = frozen_targets(
            &[second.id.clone(), folder.id.clone(), first.id.clone()],
            lookup,
            true,
        );
        assert_eq!(bulk.len(), 2);
        assert!(bulk.iter().all(|entry| !entry.directory));

        let root = AssetRef {
            id: entry_id(&AssetPath::root()),
            path: AssetPath::root(),
            name: String::new(),
            directory: true,
            revision: None,
            file_info: None,
        };
        let root_scope = frozen_targets(
            std::slice::from_ref(&root.id),
            |_| Some(root.clone()),
            false,
        );
        assert!(root_scope.is_empty());

        assert!(scope_matches(
            &[first.clone(), second.clone()],
            &AssetPath::root(),
            &[second.id.clone(), first.id.clone()],
            lookup,
        ));
        assert!(!scope_matches(
            &[first.clone(), second.clone()],
            &path("nested"),
            &[second.id.clone(), first.id.clone()],
            lookup,
        ));
        assert!(!scope_matches(
            &[first.clone(), second.clone()],
            &AssetPath::root(),
            std::slice::from_ref(&second.id),
            lookup,
        ));
    }

    #[test]
    fn assets_import_results_and_preference_retry() {
        assert_eq!(import_feedback(0, 0), None);
        assert_eq!(import_feedback(2, 0), None);
        assert_eq!(import_feedback(1, 1), Some("assets.import.skipped"));

        let mut queue = PreferenceQueue::default();
        let first = AssetPreferences {
            view: MediaView::Rows,
            density: Density::Comfortable,
        };
        let latest = AssetPreferences {
            view: MediaView::List,
            density: Density::Compact,
        };
        queue.record(first);
        let inflight = queue.begin_save().expect("first save");
        assert_eq!(inflight, first);
        queue.record(latest);
        assert!(queue.begin_save().is_none());
        assert!(queue.finish(inflight, true));
        let sent = queue.begin_save().expect("latest save");
        assert_eq!(sent, latest);
        assert!(!queue.finish(sent, false));
        let retry = queue.begin_save().expect("retry save");
        assert_eq!(retry, latest);
        assert!(!queue.finish(retry, false));
    }

    struct ViewerHost {
        trigger: FocusHandle,
    }

    impl Render for ViewerHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("viewer-host")
                .size_full()
                .track_focus(&self.trigger)
                .focusable()
                .child(div().id("viewer-region"))
        }
    }

    fn viewer_image(name: &str) -> MediaItem {
        MediaItem::new(
            id(&format!("{name}.png")),
            format!("{name}.png"),
            AssetType::Image,
            MediaSource::Placeholder(MediaState::Broken),
        )
    }

    fn add_sidebar_asset_view<'a>(
        cx: &'a mut TestAppContext,
        handle: &app::AppHandle,
    ) -> (Entity<AssetLibraryView>, &'a mut gpui_kit::VisualTestContext) {
        let captured: Rc<RefCell<Option<Entity<AssetLibraryView>>>> =
            Rc::new(RefCell::new(None));
        let slot = captured.clone();
        let view_handle = handle.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let state = cx.new(|cx| AppState::new(view_handle.clone(), cx));
            let view = cx.new(|cx| AssetLibraryView::new_sidebar(state, window, cx));
            *slot.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = captured.borrow().clone().expect("asset library view attached");
        (view, window)
    }

    fn create_sidebar_project(
        handle: &app::AppHandle,
        runtime: &tokio::runtime::Runtime,
        directory: &std::path::Path,
    ) {
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.to_path_buf(), "Sidebar Assets")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        std::fs::create_dir_all(directory.join("media/imports")).expect("media directory");
    }

    #[gpui_kit::test]
    fn sidebar_snapshot_ready_waits_for_the_visible_image_cache(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        create_sidebar_project(&handle, &runtime, directory.path());
        image::RgbaImage::from_pixel(8, 8, image::Rgba([92, 126, 158, 255]))
            .save(directory.path().join("media/imports/photo.png"))
            .expect("image fixture");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (view, window) = add_sidebar_asset_view(cx, &handle);
        window.update(|window, cx| {
            window.activate_window();
            window.resize(size(px(232.), px(700.)));
            window.bounds_changed(cx);
            assert!(!view.read(cx).snapshot_ready(cx));
            view.update(cx, |view, cx| view.set_active(true, cx));
            assert!(view.read(cx).loading);
            assert!(!view.read(cx).snapshot_ready(cx));
        });
        for _ in 0..100 {
            window.run_until_parked();
            if !window.update(|_, cx| {
                let view = view.read(cx);
                view.loading || view.metadata_loading
            }) {
                break;
            }
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
            });
        }
        window.update(|_, cx| {
            let state = view.read(cx);
            assert!(state.entries.iter().any(|entry| {
                entry.path == path("media/imports/photo.png")
                    && entry.asset_type == AssetType::Image
                    && entry.mime_type.is_some()
            }));
            assert!(
                !state.snapshot_ready(cx),
                "metadata alone must not satisfy visible image readiness"
            );
        });
        let deadline = Instant::now() + ASSET_WAIT_DEADLINE;
        loop {
            window.run_until_parked();
            window.update(|window, cx| window.render_frame(cx));
            window.run_until_parked();
            if window.update(|_, cx| view.read(cx).snapshot_ready(cx)) {
                break;
            }
            assert!(Instant::now() < deadline, "visible sidebar image never became ready");
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
        }
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        window.update(|_, cx| {
            let state = view.read(cx);
            let item = state
                .view_model
                .iter()
                .find(|item| item.id() == &id("media/imports/photo.png"))
                .expect("visible image item");
            assert_eq!(item.asset_type(), AssetType::Image);
            assert!(state.grid_cache.read(cx).has_resident_image(item));
            assert!(state.grid_state.read(cx).visible_frame(item.id()).is_some());
            let (_, presentation) = state
                .grid_state
                .read(cx)
                .visible_raster(item)
                .expect("visible image raster");
            assert!(presentation.image().is_some());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    #[gpui_kit::test]
    fn sidebar_snapshot_ready_accepts_a_broken_visible_image(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        create_sidebar_project(&handle, &runtime, directory.path());
        std::fs::write(
            directory.path().join("media/imports/broken.png"),
            b"\x89PNG\r\n\x1a\nnot a png",
        )
        .expect("broken image fixture");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let (view, window) = add_sidebar_asset_view(cx, &handle);
        window.update(|window, cx| {
            window.activate_window();
            view.update(cx, |view, cx| view.set_active(true, cx));
            assert!(!view.read(cx).snapshot_ready(cx));
        });
        let deadline = Instant::now() + ASSET_WAIT_DEADLINE;
        loop {
            window.run_until_parked();
            window.update(|window, cx| window.render_frame(cx));
            window.run_until_parked();
            if window.update(|_, cx| view.read(cx).snapshot_ready(cx)) {
                break;
            }
            assert!(Instant::now() < deadline, "broken visible image never settled");
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
        }
        window.update(|_, cx| {
            let state = view.read(cx);
            let item = state
                .view_model
                .iter()
                .find(|item| item.id() == &id("media/imports/broken.png"))
                .expect("visible broken image item");
            assert_eq!(item.asset_type(), AssetType::Image);
            assert!(!state.grid_cache.read(cx).has_resident_image(item));
            let request = ThumbnailRequest::new(
                item.clone(),
                Size {
                    width: px(1.),
                    height: px(1.),
                },
                1.,
                MediaFit::Cover,
                DecodeTier::Thumbnail,
            );
            let presentation = state.grid_cache.read(cx).presentation(&request);
            assert!(!matches!(presentation.state(), MediaState::Loading));
            assert!(presentation.image().is_none());
        });
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    fn seed_media_project(
        handle: &app::AppHandle,
        runtime: &tokio::runtime::Runtime,
        directory: &std::path::Path,
    ) {
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.to_path_buf(), "Assets")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        for (name, contents) in [
            ("one.txt", "one"),
            ("two.txt", "two"),
            ("three.txt", "three"),
        ] {
            let path = WorkspacePath::parse(&format!("media/imports/{name}")).expect("media path");
            runtime
                .block_on(handle.write_project_file(&path, contents, None))
                .expect("media fixture");
        }
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
    }

    #[gpui_kit::test]
    fn adding_semantic_media_mounts_it_on_the_project_canvas(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    NewSemanticProject::new(directory.path().to_path_buf(), "Media Mount")
                        .with_creative_defaults(CreativeDefaults::default()),
                ),
            )
            .expect("project created");
        let media = WorkspacePath::parse("media/imports/photo.png").expect("media path");
        runtime
            .block_on(handle.write_project_file(&media, "portrait", None))
            .expect("media written");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        runtime
            .block_on(handle.update_local_project_state(|local_state| {
                local_state.set_last_canvas(Some("canvases/main/canvas.json"));
                Ok(())
            }))
            .expect("persisted canvas");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let asset_view: Rc<RefCell<Option<Entity<AssetLibraryView>>>> = Rc::new(RefCell::new(None));
        let captured_view = asset_view.clone();
        let view_handle = handle.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let state = cx.new(|cx| AppState::new(view_handle.clone(), cx));
            let preferences = cx.new(|cx| UiPreferences::new(view_handle.clone(), None, cx));
            let view = cx.new(|cx| AssetLibraryView::new_page(state, preferences, window, cx));
            *captured_view.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = asset_view
            .borrow()
            .clone()
            .expect("asset library view attached");
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.add_to_canvas(vec![path("media/imports/photo.png")], window, cx);
            });
        });
        let canvas_path = WorkspacePath::parse("canvases/main/canvas.json").expect("canvas path");
        let mut mounted = false;
        for _ in 0..200 {
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            window.run_until_parked();
            let bytes = match runtime.block_on(handle.read_project_file(&canvas_path)) {
                Ok(bytes) => bytes,
                Err(_) => continue,
            };
            if let Ok(document) = app::CanvasDocument::parse(&bytes)
                && !document.nodes().is_empty()
            {
                mounted = true;
                break;
            }
        }
        assert!(mounted, "the media mounts on the project canvas");
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn asset_paging_counts_matches_and_sorts_every_listed_entry(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        seed_media_project(&handle, &runtime, directory.path());
        let output = WorkspacePath::parse("media/outputs/results.png").expect("output path");
        let output_bytes = "x".repeat(100);
        runtime
            .block_on(handle.write_project_file(&output, &output_bytes, None))
            .expect("output fixture");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let asset_view: Rc<RefCell<Option<Entity<AssetLibraryView>>>> = Rc::new(RefCell::new(None));
        let captured_view = asset_view.clone();
        let view_handle = handle.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let state = cx.new(|cx| AppState::new(view_handle.clone(), cx));
            let preferences = cx.new(|cx| UiPreferences::new(view_handle.clone(), None, cx));
            let view = cx.new(|cx| AssetLibraryView::new_page(state, preferences, window, cx));
            *captured_view.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = asset_view
            .borrow()
            .clone()
            .expect("asset library view attached");
        for _ in 0..100 {
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            window.run_until_parked();
            if window.update(|_, cx| {
                let view = view.read(cx);
                view.entries.len() == 4
                    && view
                        .entries
                        .iter()
                        .all(|entry| entry.size.is_some() && entry.mime_type.is_some())
            }) {
                break;
            }
        }
        let (listed, loaded) = window.update(|_, cx| {
            let view = view.read(cx);
            (
                view.entries.len(),
                view.entries
                    .iter()
                    .all(|entry| entry.size.is_some() && entry.mime_type.is_some()),
            )
        });
        assert_eq!(listed, 4, "both managed media roots are listed");
        assert!(loaded, "the first page loads its metadata");

        let (matched, shown, has_more, incomplete) = window.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.visible_limit = 2;
                view.refresh_model(cx);
                (
                    view.matched_count,
                    view.view_model.len(),
                    view.page.cursor.is_some(),
                    view.incomplete_results(),
                )
            })
        });
        assert_eq!(matched, 4, "the item count covers every match");
        assert_eq!(shown, 2, "the grid shows one page");
        assert!(has_more);
        assert!(!incomplete);

        window.update(|window, cx| window.draw(cx).clear(cx));
        window.run_until_parked();
        window.update(|_, cx| {
            view.update(cx, |view, cx| view.schedule_load_more(cx));
        });
        window.run_until_parked();
        let (matched, shown, has_more) = window.update(|_, cx| {
            let view = view.read(cx);
            (
                view.matched_count,
                view.view_model.len(),
                view.page.cursor.is_some(),
            )
        });
        assert_eq!(matched, 4);
        assert_eq!(shown, 4, "scrolling to the end loads the next page");
        assert!(!has_more);

        let generation = window.update(|_, cx| view.read(cx).page.generation);
        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                for entry in &mut view.entries {
                    entry.mime_type = None;
                    entry.size = None;
                    entry.modified_ms = None;
                }
                view.metadata_failed.clear();
                view.visible_limit = 1;
                view.set_sort_column(MediaSortColumn::Size, cx);
            });
        });
        assert_eq!(
            window.update(|_, cx| view.read(cx).page.generation),
            generation,
            "sorting does not relist the directory"
        );
        for _ in 0..100 {
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            window.run_until_parked();
            if window.update(|_, cx| {
                view.read(cx)
                    .entries
                    .iter()
                    .all(|entry| entry.size.is_some() && entry.mime_type.is_some())
            }) {
                break;
            }
        }
        let first = window.update(|_, cx| {
            view.read(cx)
                .entries
                .first()
                .map(|entry| entry.path.as_str().to_owned())
        });
        assert_eq!(
            first.as_deref(),
            Some("media/outputs/results.png"),
            "size sorting loads metadata beyond the visible page"
        );

        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.set_filter(Some(AssetType::Document), cx)
            });
        });
        let (matched, limited) = window.update(|_, cx| {
            let view = view.read(cx);
            (view.matched_count, view.visible_limit)
        });
        assert_eq!(matched, 3, "the type filter counts every match");
        assert_eq!(limited, PAGE_SIZE, "filtering returns to the first page");

        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                for entry in &mut view.entries {
                    entry.asset_type = AssetType::Other;
                    entry.mime_type = None;
                    entry.size = None;
                    entry.modified_ms = None;
                }
                view.metadata_failed.clear();
                view.set_filter(Some(AssetType::Image), cx);
            });
        });
        for _ in 0..100 {
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            window.run_until_parked();
            if window.update(|_, cx| view.read(cx).matched_count == 1) {
                break;
            }
        }
        let (matched, shown, images) = window.update(|_, cx| {
            let view = view.read(cx);
            (
                view.matched_count,
                view.view_model.len(),
                view.counts.count(Some(AssetType::Image)),
            )
        });
        assert_eq!(
            matched, 1,
            "the filter loads metadata for entries it cannot classify yet"
        );
        assert_eq!(shown, 1);
        assert_eq!(images, 1, "the type counts include the loaded image");
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn assets_select_filter_details_and_cancel_delete(cx: &mut TestAppContext) {
        let _locale_guard =
            crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let directory = tempfile::tempdir().expect("project directory");
        seed_media_project(&harness.handle(), &runtime, directory.path());
        let assets_directory = directory.path().join("media/imports");
        let hold = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
            cx.global::<AppTheme>().style.motion.hold
        });
        let handle = harness.handle();
        let asset_view: Rc<RefCell<Option<Entity<AssetLibraryView>>>> = Rc::new(RefCell::new(None));
        let captured_view = asset_view.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let state = cx.new(|cx| AppState::new(handle.clone(), cx));
            let preferences = cx.new(|cx| UiPreferences::new(handle.clone(), None, cx));
            let view = cx.new(|cx| AssetLibraryView::new_page(state, preferences, window, cx));
            *captured_view.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = asset_view
            .borrow()
            .clone()
            .expect("asset library view attached");
        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.current = path("media/imports");
                view.reload(cx);
            });
        });
        window.update(|window, cx| {
            window.resize(size(px(960.), px(700.)));
            window.bounds_changed(cx);
        });
        pump_assets_until(
            &runtime,
            window,
            &view,
            |view| view.entries.len() >= 3,
            "assets loaded",
        );
        pump_assets_until(
            &runtime,
            window,
            &view,
            |view| !view.loading && !view.metadata_loading && !view.preference_loading,
            "assets settled",
        );

        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.change_selection(vec![id("media/imports/one.txt")], window, cx);
            });
        });
        assert_eq!(
            window.update(|_, cx| view.read(cx).selected.clone()),
            vec![id("media/imports/one.txt")]
        );

        window.update(|window, cx| window.click("assets-details", cx));
        assert!(window.update(|_, cx| view.read(cx).detail_open));
        window.update(|window, cx| window.press("escape", cx));
        assert!(!window.update(|_, cx| view.read(cx).detail_open));
        window.update(|window, cx| {
            assert!(view.read(cx).collection_focus.is_focused(window));
            window.press("escape", cx);
        });
        assert!(window.update(|_, cx| view.read(cx).selected.is_empty()));

        window.update(|window, cx| window.click("assets-select", cx));
        assert!(window.update(|_, cx| view.read(cx).selection_mode));
        window.update(|_, cx| view.update(cx, |view, cx| view.reload(cx)));
        pump_assets_until(
            &runtime,
            window,
            &view,
            |view| view.entries.len() >= 3 && !view.loading && !view.metadata_loading,
            "assets reload without a selection",
        );
        assert!(
            window.update(|_, cx| view.read(cx).selection_mode),
            "an explicit selection mode survives a refresh without a selection"
        );
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.change_selection(
                    vec![id("media/imports/one.txt"), id("media/imports/two.txt")],
                    window,
                    cx,
                );
            });
        });
        assert_eq!(window.update(|_, cx| view.read(cx).selected.len()), 2);

        window.update(|window, cx| window.click("assets-bulk-delete", cx));
        wait_for_dialog(&runtime, window);
        assert!(window.update(|window, cx| window.has_active_dialog(cx)));
        assert!(assets_directory.join("one.txt").exists());
        window.update(|window, cx| window.click("asset-bulk-delete-cancel", cx));
        assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
        assert!(assets_directory.join("one.txt").exists());
        assert!(assets_directory.join("two.txt").exists());

        window.update(|window, cx| window.click("assets-bulk-delete", cx));
        wait_for_dialog(&runtime, window);
        window.update(|window, cx| window.click("assets-bulk-delete-hold", cx));
        assert!(assets_directory.join("one.txt").exists());
        assert!(assets_directory.join("two.txt").exists());
        window.update(|window, cx| window.click("asset-bulk-delete-cancel", cx));

        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.change_selection(vec![id("media/imports/one.txt")], window, cx);
                view.collection_focus.focus(window, cx);
            });
            window.render_frame(cx);
            window.press("escape", cx);
        });
        assert!(window.update(|_, cx| view.read(cx).selected.is_empty()));
        assert!(!window.update(|_, cx| view.read(cx).selection_mode));
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.change_selection(vec![id("media/imports/one.txt")], window, cx);
            });
        });
        window.update(|window, cx| {
            view.update(cx, |view, cx| view.open_details(window, cx));
        });
        window.update(|window, cx| {
            window.render_frame(cx);
            let delete = window.find("assets-detail-delete").bounds();
            let scroll = window.find("asset-details-scroll").bounds();
            let delta = scroll.center().y - delete.center().y;
            if delta != px(0.) {
                window.scroll(
                    "asset-details-scroll",
                    ScrollDelta::Pixels(point(px(0.), delta)),
                    cx,
                );
            }
            window.render_frame(cx);
        });
        window.update(|window, cx| window.click("assets-detail-delete", cx));
        wait_for_dialog(&runtime, window);
        assert!(window.update(|window, cx| window.has_active_dialog(cx)));
        window.update(|window, cx| window.click("asset-delete-cancel", cx));
        assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
        assert!(assets_directory.join("one.txt").exists());

        for media_view in [MediaView::Rows, MediaView::List, MediaView::Grid] {
            window.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.view = media_view;
                    cx.notify();
                });
            });
            window.update(|window, cx| window.render_frame(cx));
        }

        window.update(|window, cx| window.click("assets-select", cx));
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.change_selection(
                    vec![id("media/imports/one.txt"), id("media/imports/two.txt")],
                    window,
                    cx,
                );
            });
        });
        assert_eq!(
            window.update(|_, cx| view.read(cx).selected.len()),
            2,
            "both files selected for the bulk hold"
        );
        window.update(|window, cx| window.click("assets-bulk-delete", cx));
        wait_for_dialog(&runtime, window);
        window.run_until_parked();
        window
            .background_executor
            .advance_clock(Duration::from_millis(300));
        window.run_until_parked();
        let center = window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.find("assets-bulk-delete-hold").bounds().center()
        });
        window.update(|window, cx| window.pointer_down(center, MouseButton::Left, cx));
        window
            .background_executor
            .advance_clock(hold + Duration::from_millis(80));
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        window.update(|window, cx| window.pointer_up(center, MouseButton::Left, cx));
        pump_assets_until(
            &runtime,
            window,
            &view,
            |_| {
                !assets_directory.join("one.txt").exists()
                    && !assets_directory.join("two.txt").exists()
            },
            "a completed hold deletes both frozen targets",
        );
        assert!(
            !assets_directory.join("one.txt").exists(),
            "a completed hold deletes the first frozen target"
        );
        assert!(
            !assets_directory.join("two.txt").exists(),
            "a completed hold deletes the second frozen target"
        );
        pump_assets_until(
            &runtime,
            window,
            &view,
            |view| !view.delete_in_flight && !view.loading && !view.metadata_loading,
            "assets settle after delete",
        );

        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn delete_confirmation_keeps_the_identity_frozen_before_display(cx: &mut TestAppContext) {
        let _locale_guard =
            crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        seed_media_project(&handle, &runtime, directory.path());
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
        });
        let asset_view: Rc<RefCell<Option<Entity<AssetLibraryView>>>> = Rc::new(RefCell::new(None));
        let captured_view = asset_view.clone();
        let view_handle = handle.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let state = cx.new(|cx| AppState::new(view_handle.clone(), cx));
            let preferences = cx.new(|cx| UiPreferences::new(view_handle.clone(), None, cx));
            let view = cx.new(|cx| AssetLibraryView::new_page(state, preferences, window, cx));
            *captured_view.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = asset_view
            .borrow()
            .clone()
            .expect("asset library view attached");
        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.current = path("media/imports");
                view.reload(cx);
            });
        });
        for _ in 0..40 {
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            window.run_until_parked();
            if window.update(|_, cx| view.read(cx).entries.len() >= 3) {
                break;
            }
        }
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                if let Some(entry) = view
                    .entries
                    .iter_mut()
                    .find(|entry| entry.path.as_str() == "media/imports/one.txt")
                {
                    entry.revision = None;
                    entry.file_info = None;
                }
                view.change_selection(vec![id("media/imports/one.txt")], window, cx);
            });
        });
        window.update(|window, cx| {
            view.update(cx, |view, cx| view.open_details(window, cx));
        });
        window.update(|window, cx| window.click("assets-detail-delete", cx));
        wait_for_dialog(&runtime, window);
        std::fs::write(
            directory.path().join("media/imports/one.txt"),
            b"replaced identity",
        )
        .expect("replacement");
        window
            .background_executor
            .advance_clock(Duration::from_millis(300));
        window.run_until_parked();
        let hold = window.update(|_, cx| cx.global::<AppTheme>().style.motion.hold);
        let center = window.update(|window, cx| {
            window.activate_window();
            window.render_frame(cx);
            window.find("asset-delete-hold").bounds().center()
        });
        window.update(|window, cx| window.pointer_down(center, MouseButton::Left, cx));
        window
            .background_executor
            .advance_clock(hold + Duration::from_millis(80));
        window.run_until_parked();
        window.update(|window, cx| window.render_frame(cx));
        window.update(|window, cx| window.pointer_up(center, MouseButton::Left, cx));
        for _ in 0..60 {
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
            });
            window.update(|window, cx| window.render_frame(cx));
            window.run_until_parked();
            if window.update(|_, cx| !view.read(cx).delete_in_flight) {
                break;
            }
        }
        assert_eq!(
            std::fs::read(directory.path().join("media/imports/one.txt")).expect("replacement"),
            b"replaced identity",
            "the confirmed target is the frozen identity, not the replaced file"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn referenced_media_deletion_is_retained_and_reported(cx: &mut TestAppContext) {
        let _locale_guard = crate::i18n::scope_locale(crate::i18n::LocalePreference::En, None);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        let handle = harness.handle();
        let directory = tempfile::tempdir().expect("project directory");
        seed_media_project(&handle, &runtime, directory.path());
        let document = WorkspacePath::parse("docs/references.md").expect("document path");
        runtime
            .block_on(handle.write_project_file(
                &document,
                "---\nid: references\nkind: doc\nname: References\n---\n\nThe source lives at media/imports/one.txt\n",
                None,
            ))
            .expect("reference document");
        runtime
            .block_on(handle.refresh_semantic_snapshot())
            .expect("snapshot refreshed");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            crate::design::toast::ToastLayer::register(cx);
        });
        let asset_view: Rc<RefCell<Option<Entity<AssetLibraryView>>>> = Rc::new(RefCell::new(None));
        let captured_view = asset_view.clone();
        let view_handle = handle.clone();
        let (_, window) = cx.add_window_view(move |window, cx| {
            let state = cx.new(|cx| AppState::new(view_handle.clone(), cx));
            let preferences = cx.new(|cx| UiPreferences::new(view_handle.clone(), None, cx));
            let view = cx.new(|cx| AssetLibraryView::new_page(state, preferences, window, cx));
            *captured_view.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = asset_view
            .borrow()
            .clone()
            .expect("asset library view attached");
        window.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.current = path("media/imports");
                view.reload(cx);
            });
        });
        pump_assets_until(
            &runtime,
            window,
            &view,
            |view| view.entries.len() >= 3,
            "assets loaded for the retained deletion",
        );
        window.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.change_selection(vec![id("media/imports/one.txt")], window, cx);
            });
        });
        let started = window.update(|window, cx| {
            view.update(cx, |view, cx| {
                let target =
                    frozen_asset_ref(&handle, &runtime, "media/imports/one.txt", "one.txt");
                let epoch = handle.project_epoch().expect("epoch");
                view.confirm_delete(
                    std::slice::from_ref(&target),
                    &path("media/imports"),
                    view.page.generation,
                    &epoch,
                    window,
                    cx,
                )
            })
        });
        assert!(started, "deletion starts from the current selection");
        pump_assets_until(
            &runtime,
            window,
            &view,
            |view| !view.delete_in_flight,
            "referenced deletion settles",
        );
        assert!(
            directory.path().join("media/imports/one.txt").exists(),
            "referenced media stays on disk"
        );
        window.update(|window, cx| window.render_frame(cx));
        window.run_until_parked();
        let label = window.update(|window, _| {
            (0..8).find_map(|sequence| {
                window
                    .try_find(ElementId::NamedChild(
                        Arc::new(ElementId::NamedInteger("toast".into(), sequence)),
                        "toast-card".into(),
                    ))
                    .and_then(|card| card.label().map(str::to_owned))
            })
        });
        assert_eq!(
            label.as_deref(),
            Some(rust_i18n::t!("assets.notice.retained_one", count = format::integer(1)).as_ref()),
            "the retained notice names the count"
        );
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }

    #[gpui_kit::test]
    fn assets_viewer_opens_and_restores_source(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime.block_on(TestAppHarness::start()).expect("test app");
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::install(
                ThemeRegistry::with_builtins().resolve(&ThemePreference::default(), None),
                cx,
            );
            cx.set_reduce_motion(true);
            MediaViewer::register(cx);
        });
        let trigger = cx.update(|cx| cx.focus_handle());
        let host = {
            let trigger = trigger.clone();
            cx.update(|cx| cx.new(|_| ViewerHost { trigger }))
        };
        let (_, window) = cx.add_window_view(move |window, cx| Root::new(host, window, cx));
        window.update(|window, cx| {
            trigger.focus(window, cx);
            assert!(trigger.is_focused(window));
        });
        window.update(|window, cx| {
            let result = crate::home::asset_viewer::open_image_viewer(
                harness.handle(),
                vec![viewer_image("first"), viewer_image("second")],
                1,
                None,
                window,
                cx,
            );
            assert_eq!(result, ViewerOpenResult::Opened);
        });
        for _ in 0..6 {
            window.update(|window, cx| {
                window.activate_window();
                window.render_frame(cx);
            });
            window
                .background_executor
                .advance_clock(Duration::from_millis(600));
            window.run_until_parked();
        }
        window.update(|window, cx| window.press("escape", cx));
        window.run_until_parked();
        for _ in 0..6 {
            window.update(|window, cx| window.render_frame(cx));
            window
                .background_executor
                .advance_clock(Duration::from_millis(600));
            window.run_until_parked();
        }
        window.update(|window, _| assert!(trigger.is_focused(window)));
        runtime.block_on(harness.shutdown()).expect("shutdown");
    }
}
