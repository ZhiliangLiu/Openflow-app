extern crate gpui_kit as gpui;

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use app::playback::{
    ExtractionId, ExtractionRequest, ExtractionResult, PixelSize, PlaybackError, PlaybackMetadata,
};
use app::{AppHandle, AssetType};
use gpui::{
    App, AppContext as _, Context, ElementId, Entity, Global, RenderImage, SharedString,
    Subscription,
};

use super::cache::{ThumbnailCache, ThumbnailPresentation, ThumbnailRequest};
use super::card::frame_presentation;
use super::frame::{MediaItem, MediaSource};
use super::playback::{PlaybackRuntime, PlaybackState};

const MEMORY_BUDGET: usize = 32 << 20;
const POSTER_SIZE: u32 = 256;
const SCRUB_COUNT: u16 = 10;
const SCRUB_SIZE: u32 = 160;
const WAVEFORM_BINS: u16 = 512;
const MAX_FRAME_EDGE: u32 = 1024;
const MAX_FRAME_COUNT: u32 = 10;
const MAX_WAVEFORM_BINS: u32 = 2048;
const CACHE_EVICT_EVERY: u64 = 16;

pub type ScrubFrames = Arc<[(Duration, Arc<RenderImage>)]>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ExtractionKind {
    Metadata,
    Poster,
    Frames,
    Waveform,
}

impl ExtractionKind {
    fn as_byte(self) -> u8 {
        match self {
            Self::Metadata => 1,
            Self::Poster => 2,
            Self::Frames => 3,
            Self::Waveform => 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ItemKey {
    id: ElementId,
    revision: u64,
}

impl ItemKey {
    fn new(item: &MediaItem) -> Self {
        Self {
            id: item.id().clone(),
            revision: item.revision_tag(),
        }
    }
}

#[derive(Clone, Debug)]
struct SourceStamp {
    path: PathBuf,
    size: u64,
    modified: u64,
    cacheable: bool,
}

#[derive(Default)]
struct ItemEntry {
    duration: Option<Duration>,
    metadata_probed: bool,
    poster: Option<Arc<RenderImage>>,
    poster_bytes: usize,
    frames: Option<ScrubFrames>,
    frames_bytes: usize,
    peaks: Option<Arc<[f32]>>,
    peaks_bytes: usize,
    bytes: usize,
    touched: u64,
}

struct PendingRequest {
    key: ItemKey,
    kind: ExtractionKind,
    disk_key: Option<String>,
}

pub struct MediaExtractionState {
    service: Entity<ExtractionService>,
}

impl Global for MediaExtractionState {}

pub struct ExtractionService {
    app: Option<AppHandle>,
    runtime: Entity<PlaybackRuntime>,
    entries: HashMap<ItemKey, ItemEntry>,
    requested: HashSet<(ItemKey, ExtractionKind)>,
    failed: HashSet<(ItemKey, ExtractionKind)>,
    pending: HashMap<ExtractionId, PendingRequest>,
    active: HashMap<SharedString, HashSet<ElementId>>,
    activity_scoped: bool,
    bytes: usize,
    touched: u64,
    writes: u64,
    generation: u64,
    _observe: Subscription,
    _release: Subscription,
}

impl ExtractionService {
    pub fn clear_global(cx: &mut App) {
        let Some(state) = cx.try_global::<MediaExtractionState>() else {
            return;
        };
        let service = state.service.clone();
        service.update(cx, |service, cx| service.clear(cx));
    }

    pub fn ensure(cx: &mut App, app: Option<AppHandle>) -> Entity<Self> {
        if let Some(state) = cx.try_global::<MediaExtractionState>() {
            return state.service.clone();
        }
        let runtime = PlaybackState::ensure(cx);
        let service = cx.new(|cx| Self::new(app, runtime, cx));
        cx.set_global(MediaExtractionState {
            service: service.clone(),
        });
        service
    }

    fn new(
        app: Option<AppHandle>,
        runtime: Entity<PlaybackRuntime>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&runtime, |this, runtime, cx| this.drain(&runtime, cx));
        let release = cx.on_release(|service, cx| service.release(cx));
        Self {
            app,
            runtime,
            entries: HashMap::new(),
            requested: HashSet::new(),
            failed: HashSet::new(),
            pending: HashMap::new(),
            active: HashMap::new(),
            activity_scoped: false,
            bytes: 0,
            touched: 0,
            writes: 0,
            generation: 0,
            _observe: observe,
            _release: release,
        }
    }

    pub fn duration(&self, item: &MediaItem) -> Option<Duration> {
        self.entry(item).and_then(|entry| entry.duration)
    }

    pub fn poster(&self, item: &MediaItem) -> Option<Arc<RenderImage>> {
        self.entry(item).and_then(|entry| entry.poster.clone())
    }

    pub(crate) fn poster_failed(&self, item: &MediaItem) -> bool {
        self.failed
            .contains(&(ItemKey::new(item), ExtractionKind::Poster))
    }

    pub fn frames(&self, item: &MediaItem) -> Option<ScrubFrames> {
        self.entry(item).and_then(|entry| entry.frames.clone())
    }

    pub fn peaks(&self, item: &MediaItem) -> Option<Arc<[f32]>> {
        self.entry(item).and_then(|entry| entry.peaks.clone())
    }

    fn entry(&self, item: &MediaItem) -> Option<&ItemEntry> {
        self.entries.get(&ItemKey::new(item))
    }

    pub fn request_items(&mut self, items: &[MediaItem], cx: &mut Context<Self>) {
        for item in items {
            match item.asset_type() {
                AssetType::Video => {
                    self.request(item.clone(), ExtractionKind::Metadata, cx);
                    self.request(item.clone(), ExtractionKind::Poster, cx);
                }
                AssetType::Audio => {
                    self.request(item.clone(), ExtractionKind::Metadata, cx);
                    self.request(item.clone(), ExtractionKind::Waveform, cx);
                }
                AssetType::Image
                | AssetType::Directory
                | AssetType::Document
                | AssetType::Model3d
                | AssetType::Other => {}
                _ => {}
            }
        }
    }

    pub fn request_frames(&mut self, item: MediaItem, cx: &mut Context<Self>) {
        if item.asset_type() == AssetType::Video {
            self.request(item, ExtractionKind::Frames, cx);
        }
    }

    pub(crate) fn request_metadata(&mut self, item: MediaItem, cx: &mut Context<Self>) {
        self.request(item, ExtractionKind::Metadata, cx);
    }

    pub(crate) fn metadata_requested(&self, item: &MediaItem) -> bool {
        let key = ItemKey::new(item);
        self.has(&key, ExtractionKind::Metadata)
            || self
                .requested
                .contains(&(key.clone(), ExtractionKind::Metadata))
            || self.failed.contains(&(key, ExtractionKind::Metadata))
    }

    pub fn set_active(
        &mut self,
        owner: impl Into<SharedString>,
        ids: Vec<ElementId>,
        cx: &mut Context<Self>,
    ) {
        let owner = owner.into();
        let active: HashSet<ElementId> = ids.into_iter().collect();
        let previous = if active.is_empty() {
            self.active.remove(&owner).unwrap_or_default()
        } else {
            self.active.insert(owner, active.clone()).unwrap_or_default()
        };
        self.activity_scoped = true;
        if previous == active {
            return;
        }
        let retired: Vec<ElementId> = previous
            .into_iter()
            .filter(|id| !active.contains(id) && !self.is_active(id))
            .collect();
        if retired.is_empty() {
            return;
        }
        let stale: Vec<ExtractionId> = self
            .pending
            .iter()
            .filter(|(_, pending)| retired.contains(&pending.key.id))
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            if let Some(pending) = self.pending.remove(&id) {
                self.requested.remove(&(pending.key, pending.kind));
                self.runtime
                    .update(cx, |runtime, _| runtime.cancel_extraction(id));
            }
        }
    }

    fn is_active(&self, id: &ElementId) -> bool {
        self.active.values().any(|active| active.contains(id))
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.release(cx);
        cx.notify();
    }

    fn release(&mut self, cx: &mut App) {
        self.generation = self.generation.wrapping_add(1);
        let stale: Vec<ExtractionId> = self.pending.keys().copied().collect();
        if !stale.is_empty()
            && let Err(error) = self.runtime.downgrade().update(cx, |runtime, _| {
                for id in stale {
                    runtime.cancel_extraction(id);
                }
            })
        {
            logging::debug!(reason = %error, "media extraction service released after runtime");
        }
        self.pending.clear();
        self.requested.clear();
        self.failed.clear();
        self.active.clear();
        self.activity_scoped = false;
        let images = self.take_images();
        for image in images {
            cx.drop_image(image, None);
        }
        self.entries.clear();
        self.bytes = 0;
    }

    fn is_request_current(&self, generation: u64, key: &ItemKey, kind: ExtractionKind) -> bool {
        self.generation == generation
            && self.requested.contains(&(key.clone(), kind))
            && (!self.activity_scoped || self.is_active(&key.id))
    }

    fn request(&mut self, item: MediaItem, kind: ExtractionKind, cx: &mut Context<Self>) {
        let key = ItemKey::new(&item);
        if self.has(&key, kind)
            || self.requested.contains(&(key.clone(), kind))
            || self.failed.contains(&(key.clone(), kind))
        {
            return;
        }
        self.requested.insert((key.clone(), kind));
        let generation = self.generation;
        let app = self.app.clone();
        cx.spawn(async move |this, cx| {
            let Some(stamp) = resolve_stamp(app.as_ref(), &item).await else {
                let result = this.update(cx, |service, cx| {
                    if service.generation != generation {
                        return;
                    }
                    if !service.is_request_current(generation, &key, kind) {
                        service.requested.remove(&(key, kind));
                        return;
                    }
                    service.requested.remove(&(key.clone(), kind));
                    service.failed.insert((key, kind));
                    cx.notify();
                });
                if let Err(error) = result {
                    logging::debug!(reason = %error, "media extraction request dropped");
                }
                return;
            };
            let still_current = match this.update(cx, |service, _| {
                if service.generation != generation {
                    return false;
                }
                if !service.is_request_current(generation, &key, kind) {
                    service.requested.remove(&(key.clone(), kind));
                    return false;
                }
                true
            }) {
                Ok(current) => current,
                Err(error) => {
                    logging::debug!(reason = %error, "media extraction request dropped");
                    return;
                }
            };
            if !still_current {
                return;
            }
            let disk_key = disk_key(&stamp, kind);
            let cached = match (app.as_ref(), disk_key.as_ref()) {
                (Some(app), Some(disk_key)) => app
                    .playback_cache_read(disk_key)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|bytes| decode_result(kind, &bytes)),
                (Some(_), None) | (None, _) => None,
            };
            let result = this.update(cx, |service, cx| {
                if service.generation != generation {
                    return;
                }
                if !service.is_request_current(generation, &key, kind) {
                    service.requested.remove(&(key, kind));
                    return;
                }
                if let Some(result) = cached {
                    service.requested.remove(&(key.clone(), kind));
                    service.apply(key, result, cx);
                    return;
                }
                service.start(item, kind, stamp, disk_key, cx);
            });
            if let Err(error) = result {
                logging::debug!(reason = %error, "media extraction request dropped");
            }
        })
        .detach();
    }

    fn has(&self, key: &ItemKey, kind: ExtractionKind) -> bool {
        let Some(entry) = self.entries.get(key) else {
            return false;
        };
        match kind {
            ExtractionKind::Metadata => entry.metadata_probed,
            ExtractionKind::Poster => entry.poster.is_some(),
            ExtractionKind::Frames => entry.frames.is_some(),
            ExtractionKind::Waveform => entry.peaks.is_some(),
        }
    }

    fn start(
        &mut self,
        item: MediaItem,
        kind: ExtractionKind,
        stamp: SourceStamp,
        disk_key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let key = ItemKey::new(&item);
        let path = stamp.path.clone();
        let request = extraction_request(kind);
        let extraction = self
            .runtime
            .update(cx, |runtime, cx| runtime.extract(path, request, cx));
        let Some(extraction) = extraction else {
            self.requested.remove(&(key.clone(), kind));
            self.failed.insert((key, kind));
            cx.notify();
            return;
        };
        self.pending.insert(
            extraction,
            PendingRequest {
                key,
                kind,
                disk_key,
            },
        );
    }

    fn drain(&mut self, runtime: &Entity<PlaybackRuntime>, cx: &mut Context<Self>) {
        let runtime = runtime.clone();
        let service = cx.entity().downgrade();
        cx.defer(move |cx| {
            let mut completions = Vec::new();
            runtime.update(cx, |runtime, _| {
                while let Some(completion) = runtime.take_extraction() {
                    completions.push(completion);
                }
            });
            if completions.is_empty() {
                return;
            }
            let Some(service) = service.upgrade() else {
                return;
            };
            service.update(cx, |service, cx| {
                for (id, result) in completions {
                    service.complete(id, result, cx);
                }
            });
        });
    }

    fn complete(
        &mut self,
        id: ExtractionId,
        result: Result<ExtractionResult, PlaybackError>,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pending.remove(&id) else {
            return;
        };
        self.requested.remove(&(pending.key.clone(), pending.kind));
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                logging::debug!(error = ?error, "media extraction failed");
                self.failed.insert((pending.key, pending.kind));
                cx.notify();
                return;
            }
        };
        if let Some(bytes) = encode_result(&result)
            && let (Some(app), Some(disk_key)) = (self.app.clone(), pending.disk_key.clone())
        {
            self.writes = self.writes.saturating_add(1);
            let evict = self.writes.is_multiple_of(CACHE_EVICT_EVERY);
            cx.background_spawn(async move {
                if let Err(error) = app.playback_cache_write(&disk_key, &bytes).await {
                    logging::debug!(error.code = %error.code(), "playback cache write failed");
                }
                if evict
                    && let Err(error) = app
                        .playback_cache_evict(app::playback::PLAYBACK_DISK_CACHE_BUDGET)
                        .await
                {
                    logging::debug!(error.code = %error.code(), "playback cache eviction failed");
                }
            })
            .detach();
        }
        self.apply(pending.key, result, cx);
    }

    fn apply(&mut self, key: ItemKey, result: ExtractionResult, cx: &mut Context<Self>) {
        let touched = self.touch();
        let mut replaced_images = Vec::new();
        let mut changed = false;
        let (old_bytes, new_bytes) = {
            let entry = self.entries.entry(key).or_default();
            let old_bytes = entry.bytes;
            match result {
                ExtractionResult::Metadata(metadata) => {
                    changed = !entry.metadata_probed || entry.duration != metadata.duration;
                    entry.metadata_probed = true;
                    entry.duration = metadata.duration;
                }
                ExtractionResult::Poster(_, frame) => {
                    if let Some((image, bytes)) = render_frame(frame) {
                        changed = true;
                        if let Some(previous) = entry.poster.replace(image) {
                            replaced_images.push(previous);
                        }
                        entry.poster_bytes = bytes;
                    }
                }
                ExtractionResult::ScrubFrames(frames) => {
                    let mut images = Vec::new();
                    let mut frame_bytes = 0usize;
                    for (position, frame) in frames {
                        if let Some((image, bytes)) = render_frame(frame) {
                            frame_bytes = frame_bytes.saturating_add(bytes);
                            images.push((position, image));
                        }
                    }
                    if !images.is_empty() {
                        changed = true;
                        if let Some(previous) = entry.frames.replace(Arc::from(images)) {
                            replaced_images.extend(previous.iter().map(|(_, image)| image.clone()));
                        }
                        entry.frames_bytes = frame_bytes;
                    }
                }
                ExtractionResult::Waveform(peaks) => {
                    changed = entry.peaks.as_deref() != Some(&*peaks);
                    entry.peaks_bytes = peaks.len().saturating_mul(4);
                    entry.peaks = Some(peaks);
                }
            }
            entry.bytes = entry
                .poster_bytes
                .saturating_add(entry.frames_bytes)
                .saturating_add(entry.peaks_bytes);
            entry.touched = touched;
            (old_bytes, entry.bytes)
        };
        if !changed {
            return;
        }
        self.bytes = self
            .bytes
            .saturating_sub(old_bytes)
            .saturating_add(new_bytes);
        for image in replaced_images {
            cx.drop_image(image, None);
        }
        self.enforce_budget(cx);
        cx.notify();
    }

    fn touch(&mut self) -> u64 {
        self.touched = self.touched.saturating_add(1);
        self.touched
    }

    fn enforce_budget(&mut self, cx: &mut Context<Self>) {
        if self.bytes <= MEMORY_BUDGET {
            return;
        }
        let mut candidates: Vec<(ItemKey, u64, usize)> = self
            .entries
            .iter()
            .filter(|(key, _)| !self.is_active(&key.id))
            .map(|(key, entry)| (key.clone(), entry.touched, entry.bytes))
            .collect();
        candidates.sort_by_key(|(_, touched, _)| *touched);
        let mut dropped = Vec::new();
        for (key, _, _) in candidates {
            if self.bytes <= MEMORY_BUDGET {
                break;
            }
            if let Some(entry) = self.entries.remove(&key) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                dropped.extend(entry.images());
            }
        }
        for image in dropped {
            cx.drop_image(image, None);
        }
    }

    fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.entries.values().flat_map(ItemEntry::images).collect()
    }
}

pub(crate) fn semantic_thumbnail_presentation(
    request: &ThumbnailRequest,
    thumbnails: &Entity<ThumbnailCache>,
    extraction: &Entity<ExtractionService>,
    cx: &App,
) -> ThumbnailPresentation {
    if request.item.asset_type() == AssetType::Video
        && let Some(poster) = extraction.read(cx).poster(&request.item)
    {
        return frame_presentation(&poster);
    }
    thumbnails.read(cx).presentation(request)
}

impl ItemEntry {
    fn images(&self) -> Vec<Arc<RenderImage>> {
        let mut images = Vec::new();
        if let Some(poster) = &self.poster {
            images.push(poster.clone());
        }
        if let Some(frames) = &self.frames {
            images.extend(frames.iter().map(|(_, image)| image.clone()));
        }
        images
    }
}

fn extraction_request(kind: ExtractionKind) -> ExtractionRequest {
    match kind {
        ExtractionKind::Metadata => ExtractionRequest::Metadata,
        ExtractionKind::Poster => ExtractionRequest::Poster {
            max_size: PixelSize(POSTER_SIZE, POSTER_SIZE),
        },
        ExtractionKind::Frames => ExtractionRequest::ScrubFrames {
            count: SCRUB_COUNT,
            max_size: PixelSize(SCRUB_SIZE, SCRUB_SIZE),
        },
        ExtractionKind::Waveform => ExtractionRequest::Waveform {
            bins: WAVEFORM_BINS,
        },
    }
}

async fn resolve_stamp(app: Option<&AppHandle>, item: &MediaItem) -> Option<SourceStamp> {
    match item.source() {
        MediaSource::Asset(path) => {
            let source = app?.asset_file_source(path).await.ok()?;
            if item.revision_tag() != 0 && source.modified_ms() != item.revision_tag() {
                return None;
            }
            Some(SourceStamp {
                path: source.absolute_path().to_path_buf(),
                size: source.size(),
                modified: source.modified_ms(),
                cacheable: true,
            })
        }
        MediaSource::ProjectFile(path) => {
            let source = app?.project_file_source(path).await.ok()?;
            Some(SourceStamp {
                path: source.absolute_path().to_path_buf(),
                size: source.size(),
                modified: source.modified_ms(),
                cacheable: true,
            })
        }
        MediaSource::LocalFile(path) => Some(SourceStamp {
            path: path.clone(),
            size: 0,
            modified: 0,
            cacheable: false,
        }),
        MediaSource::Encoded(_) | MediaSource::Placeholder(_) => None,
    }
}

fn disk_key(stamp: &SourceStamp, kind: ExtractionKind) -> Option<String> {
    if !stamp.cacheable {
        return None;
    }
    let mut hasher = DefaultHasher::new();
    stamp.path.hash(&mut hasher);
    stamp.size.hash(&mut hasher);
    stamp.modified.hash(&mut hasher);
    kind.as_byte().hash(&mut hasher);
    Some(format!("e{}{:016x}", kind.as_byte(), hasher.finish()))
}

fn render_frame(frame: app::playback::BgraFrame) -> Option<(Arc<RenderImage>, usize)> {
    let (PixelSize(width, height), bytes) = frame.into_parts();
    let pixels = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?;
    let buffer = image::RgbaImage::from_raw(width, height, bytes)?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]));
    Some((image, pixels.checked_mul(4)?))
}

fn encode_result(result: &ExtractionResult) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    match result {
        ExtractionResult::Metadata(metadata) => {
            bytes.push(ExtractionKind::Metadata.as_byte());
            let duration = metadata
                .duration
                .map(|duration| duration.as_millis() as u64)
                .unwrap_or(u64::MAX);
            bytes.extend_from_slice(&duration.to_le_bytes());
        }
        ExtractionResult::Poster(position, frame) => {
            bytes.push(ExtractionKind::Poster.as_byte());
            bytes.extend_from_slice(&(position.as_millis() as u64).to_le_bytes());
            encode_frame(frame, &mut bytes)?;
        }
        ExtractionResult::ScrubFrames(frames) => {
            bytes.push(ExtractionKind::Frames.as_byte());
            let count = u32::try_from(frames.len()).ok()?;
            bytes.extend_from_slice(&count.to_le_bytes());
            for (position, frame) in frames {
                bytes.extend_from_slice(&(position.as_millis() as u64).to_le_bytes());
                encode_frame(frame, &mut bytes)?;
            }
        }
        ExtractionResult::Waveform(peaks) => {
            bytes.push(ExtractionKind::Waveform.as_byte());
            let count = u32::try_from(peaks.len()).ok()?;
            bytes.extend_from_slice(&count.to_le_bytes());
            for peak in peaks.iter() {
                bytes.extend_from_slice(&peak.to_le_bytes());
            }
        }
    }
    Some(bytes)
}

fn encode_frame(frame: &app::playback::BgraFrame, bytes: &mut Vec<u8>) -> Option<()> {
    let PixelSize(width, height) = frame.size();
    if width == 0 || height == 0 || height > MAX_FRAME_EDGE || width > MAX_FRAME_EDGE {
        return None;
    }
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(frame.bytes());
    Some(())
}

fn millis_duration(millis: u64) -> Duration {
    Duration::from_nanos(millis.saturating_mul(1_000_000))
}

fn decode_result(kind: ExtractionKind, bytes: &[u8]) -> Option<ExtractionResult> {
    if bytes.first().copied()? != kind.as_byte() {
        return None;
    }
    let mut reader = Reader::new(&bytes[1..]);
    match kind {
        ExtractionKind::Metadata => {
            let millis = reader.u64()?;
            let mut metadata = PlaybackMetadata::default();
            if millis != u64::MAX {
                metadata.duration = Some(millis_duration(millis));
            }
            Some(ExtractionResult::Metadata(metadata))
        }
        ExtractionKind::Poster => {
            let position = millis_duration(reader.u64()?);
            Some(ExtractionResult::Poster(position, reader.frame()?))
        }
        ExtractionKind::Frames => {
            let count = reader.u32()?;
            if count > MAX_FRAME_COUNT {
                return None;
            }
            let mut frames = Vec::with_capacity(count as usize);
            for _ in 0..count {
                let position = millis_duration(reader.u64()?);
                frames.push((position, reader.frame()?));
            }
            Some(ExtractionResult::ScrubFrames(frames))
        }
        ExtractionKind::Waveform => {
            let count = reader.u32()?;
            if count > MAX_WAVEFORM_BINS {
                return None;
            }
            let mut peaks = Vec::with_capacity(count as usize);
            for _ in 0..count {
                peaks.push(reader.f32()?);
            }
            Some(ExtractionResult::Waveform(Arc::from(peaks)))
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.position.checked_add(length)?;
        let slice = self.bytes.get(self.position..end)?;
        self.position = end;
        Some(slice)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn frame(&mut self) -> Option<app::playback::BgraFrame> {
        let width = self.u32()?;
        let height = self.u32()?;
        if width == 0 || height == 0 || width > MAX_FRAME_EDGE || height > MAX_FRAME_EDGE {
            return None;
        }
        let length = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        let pixels = self.take(length)?.to_vec();
        app::playback::BgraFrame::new(PixelSize(width, height), pixels).ok()
    }
}

#[cfg(test)]
mod tests {
    use app::playback::BgraFrame;
    use gpui::TestAppContext;

    use super::super::playback::test_support;
    use super::*;

    fn frame(width: u32, height: u32) -> app::playback::BgraFrame {
        app::playback::BgraFrame::new(
            PixelSize(width, height),
            vec![17u8; width as usize * height as usize * 4],
        )
        .expect("frame")
    }

    #[test]
    fn cache_key_changes_with_source_stamp_and_kind() {
        let stamp = SourceStamp {
            path: PathBuf::from("/media/clip.webm"),
            size: 10,
            modified: 100,
            cacheable: true,
        };
        let poster = disk_key(&stamp, ExtractionKind::Poster);
        assert_eq!(poster, disk_key(&stamp, ExtractionKind::Poster));
        assert_ne!(poster, disk_key(&stamp, ExtractionKind::Frames));
        let mut resized = stamp.clone();
        resized.size = 11;
        assert_ne!(poster, disk_key(&resized, ExtractionKind::Poster));
        let mut touched = stamp;
        touched.modified = 101;
        assert_ne!(poster, disk_key(&touched, ExtractionKind::Poster));
    }

    #[test]
    fn local_files_without_stamps_skip_the_disk_cache() {
        let stamp = SourceStamp {
            path: PathBuf::from("/media/clip.webm"),
            size: 0,
            modified: 0,
            cacheable: false,
        };
        assert_eq!(disk_key(&stamp, ExtractionKind::Poster), None);
        assert_eq!(disk_key(&stamp, ExtractionKind::Frames), None);
    }

    #[test]
    fn waveform_and_frames_round_trip() {
        let waveform: Arc<[f32]> = Arc::from(vec![0., 0.5, -1.]);
        let encoded = encode_result(&ExtractionResult::Waveform(waveform.clone())).expect("encode");
        let decoded = decode_result(ExtractionKind::Waveform, &encoded).expect("decode");
        match decoded {
            ExtractionResult::Waveform(peaks) => assert_eq!(&*peaks, &*waveform),
            _ => panic!("waveform result"),
        }
        let frames = ExtractionResult::ScrubFrames(vec![
            (Duration::from_millis(0), frame(2, 2)),
            (Duration::from_millis(400), frame(2, 2)),
        ]);
        let encoded = encode_result(&frames).expect("encode");
        let decoded = decode_result(ExtractionKind::Frames, &encoded).expect("decode");
        match decoded {
            ExtractionResult::ScrubFrames(frames) => assert_eq!(frames.len(), 2),
            _ => panic!("frame result"),
        }
    }

    #[gpui_kit::test]
    fn extraction_caches_frames_and_invalidates_on_revision(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("clip.webm");
        std::fs::write(&path, b"first").expect("fixture");
        let (_runtime, fake) = cx.update(test_support::install);
        let service = cx.update(|cx| ExtractionService::ensure(cx, None));
        let item = MediaItem::new(
            "extract-video",
            "clip.webm",
            AssetType::Video,
            MediaSource::LocalFile(path.clone()),
        );
        cx.update(|cx| {
            service.update(cx, |service, cx| service.request_frames(item.clone(), cx));
        });
        cx.run_until_parked();
        let ids = fake.extraction_ids();
        assert_eq!(ids.len(), 1);
        fake.complete_extraction(
            ids[0],
            Ok(ExtractionResult::ScrubFrames(vec![(
                Duration::ZERO,
                BgraFrame::new(PixelSize(2, 2), vec![9u8; 16]).expect("frame"),
            )])),
        );
        cx.run_until_parked();
        assert!(cx.update(|cx| service.read(cx).frames(&item).is_some()));
        cx.update(|cx| {
            service.update(cx, |service, cx| service.request_frames(item.clone(), cx));
        });
        cx.run_until_parked();
        assert!(fake.extraction_ids().is_empty());

        std::fs::write(&path, b"second revision").expect("fixture");
        let changed = item.revision(999);
        cx.update(|cx| {
            service.update(cx, |service, cx| service.request_frames(changed, cx));
        });
        cx.run_until_parked();
        assert_eq!(fake.extraction_ids().len(), 1);
    }

    #[gpui_kit::test]
    fn unknown_duration_is_terminal_and_does_not_request_again(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("clip.webm");
        std::fs::write(&path, b"fixture").expect("fixture");
        let (_runtime, fake) = cx.update(test_support::install);
        let service = cx.update(|cx| ExtractionService::ensure(cx, None));
        let item = MediaItem::new(
            "extract-unknown-duration",
            "clip.webm",
            AssetType::Video,
            MediaSource::LocalFile(path),
        );
        cx.update(|cx| {
            service.update(cx, |service, cx| {
                service.request_items(std::slice::from_ref(&item), cx);
            });
        });
        cx.run_until_parked();
        let ids = fake.extraction_ids();
        assert_eq!(ids.len(), 2, "metadata and poster are requested");
        fake.complete_extraction(
            ids[0],
            Ok(ExtractionResult::Metadata(PlaybackMetadata::default())),
        );
        cx.run_until_parked();
        let ids = fake.extraction_ids();
        assert_eq!(ids.len(), 1, "the poster is still queued");
        fake.complete_extraction(
            ids[0],
            Ok(ExtractionResult::Poster(Duration::ZERO, frame(2, 2))),
        );
        cx.run_until_parked();
        assert!(fake.extraction_ids().is_empty());
        cx.update(|cx| {
            service.update(cx, |service, cx| {
                service.request_items(std::slice::from_ref(&item), cx);
            });
        });
        cx.run_until_parked();
        assert!(
            fake.extraction_ids().is_empty(),
            "a probed file without a duration is not requested again"
        );
    }

    #[gpui_kit::test]
    fn scoped_active_sets_keep_other_views_extractions_pending(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().expect("temporary directory");
        let first_path = directory.path().join("first.webm");
        let second_path = directory.path().join("second.webm");
        std::fs::write(&first_path, b"first").expect("fixture");
        std::fs::write(&second_path, b"second").expect("fixture");
        let (_runtime, fake) = cx.update(test_support::install);
        let service = cx.update(|cx| ExtractionService::ensure(cx, None));
        let first = MediaItem::new(
            "scoped-first",
            "first.webm",
            AssetType::Video,
            MediaSource::LocalFile(first_path),
        );
        let second = MediaItem::new(
            "scoped-second",
            "second.webm",
            AssetType::Video,
            MediaSource::LocalFile(second_path),
        );
        cx.update(|cx| {
            service.update(cx, |service, cx| {
                service.set_active("grid", vec![first.id().clone()], cx);
                service.request_items(std::slice::from_ref(&first), cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(fake.extraction_ids().len(), 2);
        cx.update(|cx| {
            service.update(cx, |service, cx| {
                service.set_active("inspector", vec![second.id().clone()], cx);
            });
        });
        assert_eq!(
            fake.extraction_ids().len(),
            2,
            "another view's active set must not cancel pending extractions"
        );
        cx.update(|cx| {
            service.update(cx, |service, cx| {
                service.set_active("grid", Vec::new(), cx);
            });
        });
        assert!(
            fake.extraction_ids().is_empty(),
            "retiring an owner's items cancels pending extractions no other view needs"
        );
        cx.update(|cx| {
            service.update(cx, |service, cx| {
                service.set_active("inspector", Vec::new(), cx);
            });
        });
        assert!(cx.update(|cx| service.read(cx).active.is_empty()));
    }

    #[test]
    fn rejects_truncated_and_oversized_payloads() {
        let encoded = encode_result(&ExtractionResult::Poster(
            Duration::from_millis(100),
            frame(4, 4),
        ))
        .expect("encode");
        assert!(decode_result(ExtractionKind::Poster, &encoded[..8]).is_none());
        assert!(decode_result(ExtractionKind::Frames, &encoded).is_none());
        let mut oversized = vec![ExtractionKind::Frames.as_byte()];
        oversized.extend_from_slice(&(MAX_FRAME_COUNT + 1).to_le_bytes());
        assert!(decode_result(ExtractionKind::Frames, &oversized).is_none());
    }
}
