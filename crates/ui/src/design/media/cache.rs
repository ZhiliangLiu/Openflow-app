extern crate gpui_kit as gpui;

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, Cursor, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Instant, UNIX_EPOCH};

use app::{AppHandle, AssetPath, AssetType, WorkspacePath};
use gpui::{
    App, AppContext as _, Context, ElementId, Pixels, RenderImage, Size, Subscription, Task,
    Window, px,
};
use image::codecs::png::{CompressionType, FilterType, PngDecoder, PngEncoder};
use image::{
    AnimationDecoder, DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageError,
    ImageFormat, ImageReader, Limits,
};

use super::frame::{MediaFit, MediaItem, MediaSource, MediaState, default_placeholder};

const RUNGS: [u32; 6] = [128, 256, 384, 512, 1024, 2048];
const VIEWER_FINAL_RUNG: u32 = 4096;
const BROWSE_CEILING: u32 = 1024;
const MAX_JOBS: usize = 6;
const MIN_ENTRY_CAP: usize = 64;
const MAX_INPUT_BYTES: u64 = 104_857_600;
const MAX_SOURCE_PIXELS: u64 = 100_000_000;
const MAX_ALLOC: u64 = 536_870_912;
const DECODER_VERSION: u8 = 1;
const DISK_BASE_RUNG: u32 = 512;
const CACHE_EVICT_EVERY: u64 = 16;
const RECORD_MAGIC: [u8; 4] = *b"OFT1";
const RECORD_ALPHA: u8 = 1;
const RECORD_ICC: u8 = 1 << 1;
const RECORD_FORMATS: [&str; 16] = [
    "image", "png", "jpg", "gif", "webp", "pbm", "tiff", "tga", "dds", "bmp", "ico", "hdr", "exr",
    "ff", "avif", "qoi",
];

static DISK_WRITES: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeTier {
    Thumbnail,
    Viewer,
}

impl DecodeTier {
    fn ceiling(self) -> u32 {
        match self {
            Self::Thumbnail => BROWSE_CEILING,
            Self::Viewer => VIEWER_FINAL_RUNG,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageMetadata {
    dimensions: (u32, u32),
    alpha: bool,
    icc: bool,
    format: &'static str,
}

impl ImageMetadata {
    pub fn dimensions(&self) -> (u32, u32) {
        self.dimensions
    }

    pub fn has_alpha(&self) -> bool {
        self.alpha
    }

    pub fn has_icc_profile(&self) -> bool {
        self.icc
    }

    pub fn format(&self) -> &'static str {
        self.format
    }

    pub(crate) fn oriented_size(&self) -> Option<Size<Pixels>> {
        let (width, height) = self.dimensions;
        (width > 0 && height > 0).then(|| Size {
            width: px(width as f32),
            height: px(height as f32),
        })
    }
}

#[derive(Clone, Debug)]
pub struct ThumbnailRequest {
    pub(crate) item: MediaItem,
    pub(crate) frame: Size<Pixels>,
    pub(crate) scale: f32,
    pub(crate) fit: MediaFit,
    pub(crate) tier: DecodeTier,
}

impl ThumbnailRequest {
    pub fn new(
        item: MediaItem,
        frame: Size<Pixels>,
        scale: f32,
        fit: MediaFit,
        tier: DecodeTier,
    ) -> Self {
        Self {
            item,
            frame,
            scale,
            fit,
            tier,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ThumbnailPresentation {
    state: MediaState,
    image: Option<Arc<RenderImage>>,
    metadata: Option<ImageMetadata>,
    ready_at: Option<Instant>,
    visible_since: Option<Instant>,
}

impl ThumbnailPresentation {
    pub(crate) fn extracted(image: Arc<RenderImage>, width: u32, height: u32) -> Self {
        Self {
            state: MediaState::Ready,
            image: Some(image),
            metadata: Some(ImageMetadata {
                dimensions: (width.max(1), height.max(1)),
                alpha: false,
                icc: false,
                format: "frame",
            }),
            ready_at: None,
            visible_since: None,
        }
    }

    pub fn state(&self) -> &MediaState {
        &self.state
    }

    pub fn image(&self) -> Option<&Arc<RenderImage>> {
        self.image.as_ref()
    }

    pub(crate) fn into_image(self) -> Option<Arc<RenderImage>> {
        self.image
    }

    pub fn image_metadata(&self) -> Option<&ImageMetadata> {
        self.metadata.as_ref()
    }

    pub fn ready_at(&self) -> Option<Instant> {
        self.ready_at
    }

    pub fn visible_since(&self) -> Option<Instant> {
        self.visible_since
    }

    pub fn instant(mut self) -> Self {
        self.ready_at = None;
        self.visible_since = None;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_timing(
        mut self,
        visible_since: Option<Instant>,
        ready_at: Option<Instant>,
    ) -> Self {
        self.visible_since = visible_since;
        self.ready_at = ready_at;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum RevisionSource {
    Asset(AssetPath),
    ProjectFile(WorkspacePath),
    LocalFile(PathBuf),
    Encoded(Arc<[u8]>),
    Placeholder,
}

impl RevisionSource {
    fn new(source: &MediaSource) -> Self {
        match source {
            MediaSource::Asset(path) => Self::Asset(path.clone()),
            MediaSource::ProjectFile(path) => Self::ProjectFile(path.clone()),
            MediaSource::LocalFile(path) => Self::LocalFile(path.clone()),
            MediaSource::Encoded(bytes) => Self::Encoded(bytes.clone()),
            MediaSource::Placeholder(_) => Self::Placeholder,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RevisionKey {
    id: ElementId,
    revision: u64,
    source: RevisionSource,
}

impl RevisionKey {
    fn new(item: &MediaItem) -> Self {
        Self {
            id: item.id().clone(),
            revision: item.revision_tag(),
            source: RevisionSource::new(item.source()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    revision: RevisionKey,
    rung: u32,
}

struct Resident {
    image: Arc<RenderImage>,
    bytes: usize,
    metadata: ImageMetadata,
    requested_at: Option<Instant>,
    ready_at: Instant,
}

struct RunningJob {
    key: CacheKey,
    generation: u64,
    cancel: Arc<AtomicBool>,
    _work: Task<()>,
}

struct DecodedImage {
    image: Arc<RenderImage>,
    bytes: usize,
    metadata: ImageMetadata,
    rung: u32,
}

pub struct ThumbnailCache {
    app: Option<AppHandle>,
    byte_budget: usize,
    bytes_used: usize,
    resident: HashMap<CacheKey, Resident>,
    resident_rungs: HashMap<RevisionKey, Vec<u32>>,
    order: Vec<CacheKey>,
    states: HashMap<RevisionKey, MediaState>,
    metadata: HashMap<RevisionKey, ImageMetadata>,
    visible: Vec<ThumbnailRequest>,
    prefetch: Vec<ThumbnailRequest>,
    visible_since: HashMap<RevisionKey, Instant>,
    requested_at: HashMap<CacheKey, Instant>,
    jobs: Vec<RunningJob>,
    generation: u64,
    evicted_while_requested: HashSet<CacheKey>,
    _release_subscription: Option<Subscription>,
}

impl ThumbnailCache {
    pub fn app_handle(&self) -> Option<&AppHandle> {
        self.app.as_ref()
    }

    pub fn new(app: AppHandle, byte_budget: usize, cx: &mut Context<Self>) -> Self {
        let release_subscription = cx.on_release(|cache, cx| cache.release(cx));
        Self {
            app: Some(app),
            byte_budget,
            bytes_used: 0,
            resident: HashMap::new(),
            resident_rungs: HashMap::new(),
            order: Vec::new(),
            states: HashMap::new(),
            metadata: HashMap::new(),
            visible: Vec::new(),
            prefetch: Vec::new(),
            visible_since: HashMap::new(),
            requested_at: HashMap::new(),
            jobs: Vec::new(),
            generation: 0,
            evicted_while_requested: HashSet::new(),
            _release_subscription: Some(release_subscription),
        }
    }

    pub fn replace_interest(
        &mut self,
        visible: Vec<ThumbnailRequest>,
        prefetch: Vec<ThumbnailRequest>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.matches_interest(&visible, &prefetch) {
            return;
        }
        let now = cx.background_executor().now();
        let visible_keys: HashSet<RevisionKey> = visible
            .iter()
            .map(|request| RevisionKey::new(&request.item))
            .collect();
        self.visible_since
            .retain(|key, _| visible_keys.contains(key));
        for key in &visible_keys {
            self.visible_since.entry(key.clone()).or_insert(now);
        }
        self.visible = visible;
        self.prefetch = prefetch;
        self.prune_superseded();
        self.track_requests(now);
        self.generation = self.generation.wrapping_add(1);
        let interest_keys = self.interest_keys();
        self.prune_evicted(&interest_keys);
        for job in &self.jobs {
            if !interest_keys.contains(&job.key) {
                job.cancel.store(true, Ordering::Relaxed);
            }
        }
        self.launch_jobs(cx);
    }

    fn track_requests(&mut self, now: Instant) {
        let visible: HashSet<CacheKey> = self
            .visible
            .iter()
            .map(|request| self.request_key(request))
            .collect();
        self.requested_at.retain(|key, _| visible.contains(key));
        for key in visible {
            if !self.is_covered(&key) {
                self.requested_at.entry(key).or_insert(now);
            }
        }
    }

    pub fn matches_interest(
        &self,
        visible: &[ThumbnailRequest],
        prefetch: &[ThumbnailRequest],
    ) -> bool {
        requests_equal(&self.visible, visible) && requests_equal(&self.prefetch, prefetch)
    }

    pub fn presentation(&self, request: &ThumbnailRequest) -> ThumbnailPresentation {
        let revision = RevisionKey::new(&request.item);
        let needed = self.needed_rung(request);
        let resident = self.best_resident(&revision, needed);
        let state = match &resident {
            Some(_) => MediaState::Ready,
            None => self.unready_state(&revision, &request.item),
        };
        ThumbnailPresentation {
            state,
            image: resident.map(|resident| resident.image.clone()),
            metadata: resident
                .map(|resident| resident.metadata.clone())
                .or_else(|| self.metadata.get(&revision).cloned()),
            ready_at: resident.map(|resident| resident.ready_at),
            visible_since: self.shown_since(&revision, resident),
        }
    }

    fn shown_since(&self, revision: &RevisionKey, resident: Option<&Resident>) -> Option<Instant> {
        let first_visible = self.visible_since.get(revision).copied()?;
        let requested_at = resident.and_then(|resident| resident.requested_at);
        Some(requested_at.map_or(first_visible, |requested| requested.max(first_visible)))
    }

    pub(crate) fn state(&self, item: &MediaItem) -> MediaState {
        if self.has_resident_image(item) {
            MediaState::Ready
        } else {
            self.unready_state(&RevisionKey::new(item), item)
        }
    }

    fn unready_state(&self, revision: &RevisionKey, item: &MediaItem) -> MediaState {
        self.states
            .get(revision)
            .cloned()
            .unwrap_or_else(|| fallback_state(item))
    }

    pub fn best_contained(&self, item: &MediaItem) -> Option<ThumbnailPresentation> {
        let revision = RevisionKey::new(item);
        let rung = *self.resident_rungs.get(&revision)?.last()?;
        let resident = self.resident.get(&CacheKey {
            revision: revision.clone(),
            rung,
        })?;
        Some(ThumbnailPresentation {
            state: MediaState::Ready,
            image: Some(resident.image.clone()),
            metadata: Some(resident.metadata.clone()),
            ready_at: Some(resident.ready_at),
            visible_since: self.shown_since(&revision, Some(resident)),
        })
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.release(cx);
        cx.notify();
    }

    fn release(&mut self, cx: &mut App) {
        for job in self.jobs.drain(..) {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.generation = self.generation.wrapping_add(1);
        for (_, resident) in self.resident.drain() {
            drop_if_unique(resident.image, None, cx);
        }
        self.resident_rungs.clear();
        self.bytes_used = 0;
        self.order.clear();
        self.states.clear();
        self.metadata.clear();
        self.visible.clear();
        self.prefetch.clear();
        self.visible_since.clear();
        self.requested_at.clear();
        self.evicted_while_requested.clear();
    }

    pub(crate) fn end_session(&mut self, cx: &mut App) {
        let (kept, unversioned) = std::mem::take(&mut self.resident)
            .into_iter()
            .partition(|(key, _)| key.revision.revision != 0);
        self.resident = kept;
        for (key, resident) in unversioned {
            self.forget_resident(&key);
            self.bytes_used = self.bytes_used.saturating_sub(resident.bytes);
            drop_if_unique(resident.image, None, cx);
        }
        self.order.retain(|key| self.resident.contains_key(key));
        self.metadata.retain(|key, _| key.revision != 0);
        self.states.clear();
    }

    pub fn resident_bytes(&self) -> usize {
        self.bytes_used
    }

    pub fn entry_cap(&self) -> usize {
        Self::entry_cap_for(self.interest_keys().len())
    }

    fn entry_cap_for(interest_len: usize) -> usize {
        interest_len.saturating_mul(2).max(MIN_ENTRY_CAP)
    }

    fn interest_keys(&self) -> HashSet<CacheKey> {
        self.visible
            .iter()
            .chain(self.prefetch.iter())
            .map(|request| self.request_key(request))
            .collect()
    }

    fn request_key(&self, request: &ThumbnailRequest) -> CacheKey {
        CacheKey {
            revision: RevisionKey::new(&request.item),
            rung: self.needed_rung(request),
        }
    }

    fn is_covered(&self, key: &CacheKey) -> bool {
        key.rung > 0
            && self
                .resident_rungs
                .get(&key.revision)
                .is_some_and(|rungs| rungs.iter().any(|rung| *rung >= key.rung))
    }

    fn prune_evicted(&mut self, keys: &HashSet<CacheKey>) {
        self.evicted_while_requested
            .retain(|key| keys.contains(key));
    }

    fn prune_superseded(&mut self) {
        let mut latest: HashMap<(ElementId, RevisionSource), u64> = HashMap::new();
        for request in self.visible.iter().chain(self.prefetch.iter()) {
            let revision = request.item.revision_tag();
            let source = RevisionSource::new(request.item.source());
            latest
                .entry((request.item.id().clone(), source))
                .and_modify(|known| *known = (*known).max(revision))
                .or_insert(revision);
        }
        let superseded = |key: &RevisionKey| {
            latest
                .get(&(key.id.clone(), key.source.clone()))
                .is_some_and(|revision| *revision != key.revision)
        };
        self.states.retain(|key, _| !superseded(key));
        self.metadata.retain(|key, _| !superseded(key));
    }

    pub(crate) fn known_needed_rung(&self, request: &ThumbnailRequest) -> Option<u32> {
        let metadata = self.metadata.get(&RevisionKey::new(&request.item))?;
        Some(requested_rung(metadata.dimensions(), request).unwrap_or(0))
    }

    pub(crate) fn has_resident_image(&self, item: &MediaItem) -> bool {
        self.resident_rungs
            .get(&RevisionKey::new(item))
            .is_some_and(|rungs| !rungs.is_empty())
    }

    pub(crate) fn has_failed(&self, item: &MediaItem) -> bool {
        self.states.contains_key(&RevisionKey::new(item))
    }

    pub(crate) fn is_settled(&self, request: &ThumbnailRequest) -> bool {
        let key = self.request_key(request);
        !decodable(&request.item)
            || self.states.contains_key(&key.revision)
            || self.is_covered(&key)
            || self.evicted_while_requested.contains(&key)
    }

    fn needed_rung(&self, request: &ThumbnailRequest) -> u32 {
        self.known_needed_rung(request).unwrap_or(0)
    }

    fn best_resident(&self, revision: &RevisionKey, needed: u32) -> Option<&Resident> {
        self.resident.get(&self.best_key(revision, needed)?)
    }

    fn best_key(&self, revision: &RevisionKey, needed: u32) -> Option<CacheKey> {
        let rungs = self.resident_rungs.get(revision)?;
        let containing = rungs
            .iter()
            .find(|rung| needed > 0 && **rung >= needed)
            .or_else(|| rungs.last())?;
        Some(CacheKey {
            revision: revision.clone(),
            rung: *containing,
        })
    }

    fn launch_jobs(&mut self, cx: &mut Context<Self>) {
        let Some(app) = self.app.clone() else {
            return;
        };
        let plan = self.job_plan(MAX_JOBS.saturating_sub(self.jobs.len()));
        for (key, request) in plan {
            let generation = self.generation;
            let cancel = Arc::new(AtomicBool::new(false));
            let cancel_for_worker = cancel.clone();
            let app = app.clone();
            let completion_key = key.clone();
            let preview = request.tier == DecodeTier::Viewer
                && !self.resident_rungs.contains_key(&key.revision);
            let work = cx.spawn(async move |this, cx| {
                if preview
                    && let Some(decoded) = cx
                        .background_spawn(load_cached_base(app.clone(), request.clone()))
                        .await
                    && let Err(error) = this.update(cx, |cache, cx| {
                        cache.show_preview(&completion_key, generation, decoded, cx);
                    })
                {
                    logging::debug!(reason = %error, "thumbnail preview dropped");
                }
                let loaded = cx
                    .background_spawn({
                        let app = app.clone();
                        async move {
                            if cancel_for_worker.load(Ordering::Relaxed) {
                                return None;
                            }
                            Some(load_and_decode(&app, &request).await)
                        }
                    })
                    .await;
                let result = loaded.map(|loaded| {
                    loaded.map(|(decoded, entries)| {
                        if !entries.is_empty() {
                            cx.background_spawn(persist_entries(app, entries)).detach();
                        }
                        decoded
                    })
                });
                if let Err(error) = this.update(cx, |cache, cx| {
                    cache.complete(completion_key, generation, result, cx);
                }) {
                    logging::debug!(reason = %error, "thumbnail completion dropped");
                }
            });
            self.jobs.push(RunningJob {
                key,
                generation,
                cancel,
                _work: work,
            });
        }
    }

    fn job_plan(&self, limit: usize) -> Vec<(CacheKey, ThumbnailRequest)> {
        let mut started = Vec::new();
        let mut seen = HashSet::new();
        for request in self.visible.iter().chain(self.prefetch.iter()) {
            if started.len() >= limit {
                break;
            }
            let Some((key, request)) = self.job_for(request) else {
                continue;
            };
            if started
                .iter()
                .any(|(started_key, _): &(CacheKey, _)| started_key == &key)
                || !seen.insert(key.clone())
            {
                continue;
            }
            started.push((key, request));
        }
        started
    }

    fn job_for(&self, request: &ThumbnailRequest) -> Option<(CacheKey, ThumbnailRequest)> {
        if !request.scale.is_finite()
            || request.scale <= 0.
            || !request.frame.width.as_f32().is_finite()
            || !request.frame.height.as_f32().is_finite()
            || request.frame.width <= px(0.)
            || request.frame.height <= px(0.)
        {
            return None;
        }
        let item = &request.item;
        let revision = RevisionKey::new(item);
        if !decodable(item) {
            return None;
        }
        if self.states.contains_key(&revision) {
            return None;
        }
        let key = CacheKey {
            revision,
            rung: self.needed_rung(request),
        };
        if self.is_covered(&key)
            || self.jobs.iter().any(|job| job.key == key)
            || self.evicted_while_requested.contains(&key)
        {
            return None;
        }
        Some((key, request.clone()))
    }

    fn complete(
        &mut self,
        key: CacheKey,
        generation: u64,
        result: Option<Result<DecodedImage, MediaState>>,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self
            .jobs
            .iter()
            .position(|job| job.key == key && job.generation == generation)
        else {
            if let Some(Ok(decoded)) = result {
                drop_if_unique(decoded.image, None, cx);
            }
            return;
        };
        let job = self.jobs.remove(index);
        if job.cancel.load(Ordering::Relaxed) {
            if let Some(Ok(decoded)) = result {
                drop_if_unique(decoded.image, None, cx);
            }
            self.launch_jobs(cx);
            return;
        }
        let Some(result) = result else {
            self.launch_jobs(cx);
            return;
        };
        let requested_at = self.requested_at.remove(&key);
        match result {
            Ok(decoded) => {
                self.metadata
                    .insert(key.revision.clone(), decoded.metadata.clone());
                self.states.remove(&key.revision);
                self.store(key.revision, decoded, requested_at, cx);
            }
            Err(state) => {
                self.states.insert(key.revision.clone(), state);
                cx.notify();
            }
        }
        self.launch_jobs(cx);
    }

    fn show_preview(
        &mut self,
        key: &CacheKey,
        generation: u64,
        decoded: DecodedImage,
        cx: &mut Context<Self>,
    ) {
        let wanted = self.jobs.iter().any(|job| {
            job.key == *key
                && job.generation == generation
                && !job.cancel.load(Ordering::Relaxed)
        });
        if wanted {
            let requested_at = self.requested_at.get(key).copied();
            self.store(key.revision.clone(), decoded, requested_at, cx);
        }
    }

    fn store(
        &mut self,
        revision: RevisionKey,
        decoded: DecodedImage,
        requested_at: Option<Instant>,
        cx: &mut Context<Self>,
    ) {
        let resolved = CacheKey {
            revision,
            rung: decoded.rung,
        };
        let resident = Resident {
            image: decoded.image,
            bytes: decoded.bytes,
            metadata: decoded.metadata,
            requested_at,
            ready_at: cx.background_executor().now(),
        };
        self.bytes_used = self.bytes_used.saturating_add(resident.bytes);
        if let Some(previous) = self.resident.insert(resolved.clone(), resident) {
            self.bytes_used = self.bytes_used.saturating_sub(previous.bytes);
            drop_if_unique(previous.image, None, cx);
        }
        self.record_resident(&resolved);
        self.touch(&resolved);
        let dropped = self.enforce_budget();
        for image in dropped {
            drop_if_unique(image, None, cx);
        }
        cx.notify();
    }

    fn touch(&mut self, key: &CacheKey) {
        self.order.retain(|existing| existing != key);
        self.order.push(key.clone());
    }

    fn enforce_budget(&mut self) -> Vec<Arc<RenderImage>> {
        let mut dropped = Vec::new();
        let interest = self.interest_keys();
        let prefetch: HashSet<CacheKey> = self
            .prefetch
            .iter()
            .map(|request| self.request_key(request))
            .collect();
        let cap = Self::entry_cap_for(interest.len());
        while self.bytes_used > self.byte_budget || self.resident.len() > cap {
            let shown = self.shown_keys();
            let Some(candidate) = self.eviction_candidate(&interest, &prefetch, &shown) else {
                break;
            };
            if let Some(resident) = self.resident.remove(&candidate) {
                self.forget_resident(&candidate);
                self.bytes_used = self.bytes_used.saturating_sub(resident.bytes);
                self.order.retain(|key| key != &candidate);
                if interest.contains(&candidate) {
                    self.evicted_while_requested.insert(candidate);
                }
                dropped.push(resident.image);
            } else {
                break;
            }
        }
        dropped
    }

    fn shown_keys(&self) -> HashSet<CacheKey> {
        self.visible
            .iter()
            .filter_map(|request| {
                self.best_key(&RevisionKey::new(&request.item), self.needed_rung(request))
            })
            .collect()
    }

    fn eviction_candidate(
        &self,
        interest: &HashSet<CacheKey>,
        prefetch: &HashSet<CacheKey>,
        shown: &HashSet<CacheKey>,
    ) -> Option<CacheKey> {
        self.order
            .iter()
            .find(|key| !interest.contains(*key) && !shown.contains(*key))
            .or_else(|| {
                self.order
                    .iter()
                    .find(|key| prefetch.contains(*key) && !shown.contains(*key))
            })
            .or_else(|| self.order.iter().find(|key| !interest.contains(*key)))
            .or_else(|| self.order.first())
            .cloned()
    }

    fn record_resident(&mut self, key: &CacheKey) {
        let rungs = self.resident_rungs.entry(key.revision.clone()).or_default();
        if let Err(index) = rungs.binary_search(&key.rung) {
            rungs.insert(index, key.rung);
        }
    }

    fn forget_resident(&mut self, key: &CacheKey) {
        let Some(rungs) = self.resident_rungs.get_mut(&key.revision) else {
            return;
        };
        rungs.retain(|rung| *rung != key.rung);
        if rungs.is_empty() {
            self.resident_rungs.remove(&key.revision);
        }
    }

    #[cfg(test)]
    fn resident_keys(&self) -> Vec<CacheKey> {
        self.order.clone()
    }

    #[cfg(test)]
    fn for_test(byte_budget: usize) -> Self {
        Self {
            app: None,
            byte_budget,
            bytes_used: 0,
            resident: HashMap::new(),
            resident_rungs: HashMap::new(),
            order: Vec::new(),
            states: HashMap::new(),
            metadata: HashMap::new(),
            visible: Vec::new(),
            prefetch: Vec::new(),
            visible_since: HashMap::new(),
            requested_at: HashMap::new(),
            jobs: Vec::new(),
            generation: 0,
            evicted_while_requested: HashSet::new(),
            _release_subscription: None,
        }
    }

    #[cfg(test)]
    fn insert_for_test(&mut self, key: CacheKey, bytes: usize) {
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(
            1, 1,
        ))]));
        let metadata = ImageMetadata {
            dimensions: (1, 1),
            alpha: false,
            icc: false,
            format: "png",
        };
        self.metadata.insert(key.revision.clone(), metadata.clone());
        if let Some(existing) = self.resident.get_mut(&key) {
            self.bytes_used = self.bytes_used.saturating_sub(existing.bytes);
            existing.bytes = bytes;
            existing.image = image;
            existing.metadata = metadata;
            self.bytes_used = self.bytes_used.saturating_add(existing.bytes);
        } else {
            self.resident.insert(
                key.clone(),
                Resident {
                    image,
                    bytes,
                    metadata,
                    requested_at: None,
                    ready_at: Instant::now(),
                },
            );
            self.bytes_used = self.bytes_used.saturating_add(bytes);
        }
        self.record_resident(&key);
        self.touch(&key);
        self.enforce_budget();
    }
}

pub(super) fn drop_if_unique(image: Arc<RenderImage>, window: Option<&mut Window>, cx: &mut App) {
    if Arc::strong_count(&image) == 1 {
        cx.drop_image(image, window);
    }
}

pub(crate) fn request_equals(left: &ThumbnailRequest, right: &ThumbnailRequest) -> bool {
    left.item.id() == right.item.id()
        && left.item.revision_tag() == right.item.revision_tag()
        && left.item.source() == right.item.source()
        && left.frame.width == right.frame.width
        && left.frame.height == right.frame.height
        && left.scale.to_bits() == right.scale.to_bits()
        && left.fit == right.fit
        && left.tier == right.tier
}

fn requests_equal(left: &[ThumbnailRequest], right: &[ThumbnailRequest]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right.iter())
            .all(|(left, right)| request_equals(left, right))
}

fn fallback_state(item: &MediaItem) -> MediaState {
    match item.source() {
        MediaSource::Placeholder(state) => state.clone(),
        MediaSource::Encoded(_) => MediaState::Loading,
        MediaSource::Asset(_) | MediaSource::ProjectFile(_) | MediaSource::LocalFile(_) => {
            default_placeholder(item.asset_type())
        }
    }
}

fn decodable(item: &MediaItem) -> bool {
    match item.source() {
        MediaSource::Placeholder(_) => false,
        MediaSource::Encoded(_) => true,
        MediaSource::Asset(_) | MediaSource::ProjectFile(_) | MediaSource::LocalFile(_) => {
            item.asset_type() == AssetType::Image
        }
    }
}

pub(crate) fn decode_target(
    source_width: u32,
    source_height: u32,
    request: &ThumbnailRequest,
) -> Option<u32> {
    if source_width == 0
        || source_height == 0
        || !request.scale.is_finite()
        || request.scale <= 0.
        || request.frame.width <= px(0.)
        || request.frame.height <= px(0.)
    {
        return None;
    }
    let width = request.frame.width * request.scale;
    let height = request.frame.height * request.scale;
    if !width.as_f32().is_finite()
        || !height.as_f32().is_finite()
        || width <= px(0.)
        || height <= px(0.)
    {
        return None;
    }
    let source_width = source_width as f32;
    let source_height = source_height as f32;
    let needed = match request.fit {
        MediaFit::Cover => (width.as_f32() / source_width).max(height.as_f32() / source_height),
        MediaFit::Contain => (width.as_f32() / source_width).min(height.as_f32() / source_height),
    };
    let needed = needed.min(1.);
    if !needed.is_finite() || needed <= 0. {
        return None;
    }
    let target = (source_width.max(source_height) * needed).ceil();
    if !target.is_finite() || target <= 0. {
        return None;
    }
    u32::try_from(target as u64).ok()
}

fn requested_rung((width, height): (u32, u32), request: &ThumbnailRequest) -> Option<u32> {
    decode_target(width, height, request).map(|target| rung_for(target, request.tier))
}

pub(crate) fn rung_for(target: u32, tier: DecodeTier) -> u32 {
    let ceiling = tier.ceiling();
    RUNGS
        .iter()
        .copied()
        .find(|rung| *rung >= target && *rung <= ceiling)
        .unwrap_or(ceiling)
}

fn rung_dimensions(width: u32, height: u32, rung: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= rung || longest == 0 {
        return (width.max(1), height.max(1));
    }
    let scale = rung as f32 / longest as f32;
    (
        ((width as f32 * scale).round() as u32).max(1),
        ((height as f32 * scale).round() as u32).max(1),
    )
}

struct SourceStamp {
    path: PathBuf,
    size: u64,
    modified: u64,
}

impl SourceStamp {
    fn of_local_file(path: &Path) -> Option<Self> {
        let metadata = path.metadata().ok()?;
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self {
            path: path.to_path_buf(),
            size: metadata.len(),
            modified: modified.as_millis() as u64,
        })
    }

    fn disk_key(&self, rung: u32) -> String {
        let mut hasher = DefaultHasher::new();
        self.path.hash(&mut hasher);
        self.size.hash(&mut hasher);
        self.modified.hash(&mut hasher);
        rung.hash(&mut hasher);
        format!("t{DECODER_VERSION}{:016x}", hasher.finish())
    }
}

struct DiskEntry {
    key: String,
    image: RawImage,
}

struct DiskLookup {
    image: Option<RawImage>,
    has_base: bool,
}

struct DiskRecord<'a> {
    metadata: ImageMetadata,
    thumbnail: (u32, u32),
    payload: &'a [u8],
}

impl DiskRecord<'_> {
    fn decode(&self, rung: u32) -> Option<RawImage> {
        let decoder = PngDecoder::new(Cursor::new(self.payload)).ok()?;
        if decoder.dimensions() != self.thumbnail {
            return None;
        }
        let pixels = DynamicImage::from_decoder(decoder).ok()?;
        Some(RawImage {
            pixels,
            metadata: self.metadata.clone(),
            rung,
        })
    }
}

fn encode_record(image: &RawImage) -> Result<Vec<u8>, ImageError> {
    let (width, height) = (image.pixels.width(), image.pixels.height());
    let mut payload = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut payload, CompressionType::Fast, FilterType::Sub);
    if image.metadata.alpha {
        encoder.write_image(
            image.pixels.to_rgba8().as_raw(),
            width,
            height,
            ExtendedColorType::Rgba8,
        )?;
    } else {
        let rgb = image.pixels.to_rgb8();
        encoder.write_image(rgb.as_raw(), width, height, ExtendedColorType::Rgb8)?;
    }
    let (source_width, source_height) = image.metadata.dimensions;
    let mut flags = 0;
    if image.metadata.alpha {
        flags |= RECORD_ALPHA;
    }
    if image.metadata.icc {
        flags |= RECORD_ICC;
    }
    let format = RECORD_FORMATS
        .iter()
        .position(|name| *name == image.metadata.format)
        .unwrap_or_default();
    let mut record = RECORD_MAGIC.to_vec();
    for dimension in [source_width, source_height, width, height] {
        record.extend_from_slice(&dimension.to_le_bytes());
    }
    record.extend_from_slice(&[flags, format as u8]);
    record.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    record.extend_from_slice(&payload);
    Ok(record)
}

fn parse_record(mut bytes: &[u8], rung: u32) -> Option<DiskRecord<'_>> {
    if take_bytes::<4>(&mut bytes)? != RECORD_MAGIC {
        return None;
    }
    let dimensions = (take_u32(&mut bytes)?, take_u32(&mut bytes)?);
    let thumbnail = (take_u32(&mut bytes)?, take_u32(&mut bytes)?);
    let [flags, format] = take_bytes::<2>(&mut bytes)?;
    let payload_length = take_u32(&mut bytes)?;
    check_dimensions(dimensions.0, dimensions.1).ok()?;
    if rung > BROWSE_CEILING
        || thumbnail != rung_dimensions(dimensions.0, dimensions.1, rung)
        || usize::try_from(payload_length).ok()? != bytes.len()
    {
        return None;
    }
    Some(DiskRecord {
        metadata: ImageMetadata {
            dimensions,
            alpha: flags & RECORD_ALPHA != 0,
            icc: flags & RECORD_ICC != 0,
            format: RECORD_FORMATS.get(usize::from(format)).copied()?,
        },
        thumbnail,
        payload: bytes,
    })
}

fn take_bytes<const LENGTH: usize>(bytes: &mut &[u8]) -> Option<[u8; LENGTH]> {
    let (head, tail) = bytes.split_first_chunk::<LENGTH>()?;
    *bytes = tail;
    Some(*head)
}

fn take_u32(bytes: &mut &[u8]) -> Option<u32> {
    take_bytes::<4>(bytes).map(u32::from_le_bytes)
}

async fn read_entry(app: &AppHandle, stamp: &SourceStamp, rung: u32) -> Option<Vec<u8>> {
    match app.playback_cache_read(&stamp.disk_key(rung)).await {
        Ok(bytes) => bytes,
        Err(error) => {
            logging::debug!(error.code = %error.code(), "thumbnail cache read failed");
            None
        }
    }
}

async fn read_from_disk(
    app: &AppHandle,
    stamp: &SourceStamp,
    request: &ThumbnailRequest,
) -> DiskLookup {
    let missing = DiskLookup {
        image: None,
        has_base: false,
    };
    let Some(bytes) = read_entry(app, stamp, DISK_BASE_RUNG).await else {
        return missing;
    };
    let Some(base) = parse_record(&bytes, DISK_BASE_RUNG) else {
        return missing;
    };
    let Some(rung) = requested_rung(base.metadata.dimensions, request) else {
        return missing;
    };
    if rung <= DISK_BASE_RUNG {
        let image = base.decode(rung);
        return DiskLookup {
            has_base: image.is_some(),
            image,
        };
    }
    let image = if rung <= BROWSE_CEILING {
        read_entry(app, stamp, rung)
            .await
            .and_then(|bytes| parse_record(&bytes, rung)?.decode(rung))
    } else {
        None
    };
    DiskLookup {
        image,
        has_base: true,
    }
}

async fn persist_entries(app: AppHandle, entries: Vec<DiskEntry>) {
    for entry in entries {
        let bytes = match encode_record(&entry.image) {
            Ok(bytes) => bytes,
            Err(error) => {
                logging::debug!(reason = %error, "thumbnail cache encoding failed");
                continue;
            }
        };
        if let Err(error) = app.playback_cache_write(&entry.key, &bytes).await {
            logging::debug!(error.code = %error.code(), "thumbnail cache write failed");
            continue;
        }
        let writes = DISK_WRITES.fetch_add(1, Ordering::Relaxed) + 1;
        if writes.is_multiple_of(CACHE_EVICT_EVERY)
            && let Err(error) = app
                .playback_cache_evict(app::playback::PLAYBACK_DISK_CACHE_BUDGET)
                .await
        {
            logging::debug!(error.code = %error.code(), "thumbnail cache eviction failed");
        }
    }
}

async fn load_cached_base(app: AppHandle, request: ThumbnailRequest) -> Option<DecodedImage> {
    let (_, stamp) = resolve_input(&app, &request.item).await.ok()?;
    let bytes = read_entry(&app, &stamp?, DISK_BASE_RUNG).await?;
    let base = parse_record(&bytes, DISK_BASE_RUNG)?.decode(DISK_BASE_RUNG)?;
    finish_decoding(base).ok()
}

async fn resolve_input(
    app: &AppHandle,
    item: &MediaItem,
) -> Result<(JobInput, Option<SourceStamp>), MediaState> {
    Ok(match item.source() {
        MediaSource::Placeholder(state) => return Err(state.clone()),
        MediaSource::Encoded(bytes) => {
            if bytes.len() as u64 > MAX_INPUT_BYTES {
                return Err(MediaState::TooLarge);
            }
            (JobInput::Bytes(bytes.clone()), None)
        }
        MediaSource::Asset(path) => {
            let source = app
                .asset_file_source(path)
                .await
                .map_err(|error| map_app_error(&error))?;
            if item.revision_tag() != 0 && source.modified_ms() != item.revision_tag() {
                return Err(MediaState::Loading);
            }
            if source.size() > MAX_INPUT_BYTES {
                return Err(MediaState::TooLarge);
            }
            let stamp = SourceStamp {
                path: source.absolute_path().to_path_buf(),
                size: source.size(),
                modified: source.modified_ms(),
            };
            (JobInput::Path(stamp.path.clone()), Some(stamp))
        }
        MediaSource::LocalFile(path) => (
            JobInput::Path(path.clone()),
            SourceStamp::of_local_file(path),
        ),
        MediaSource::ProjectFile(path) => {
            let source = app
                .project_file_source(path)
                .await
                .map_err(|error| map_app_error(&error))?;
            if source.size() > MAX_INPUT_BYTES {
                return Err(MediaState::TooLarge);
            }
            let stamp = SourceStamp {
                path: source.absolute_path().to_path_buf(),
                size: source.size(),
                modified: source.modified_ms(),
            };
            (JobInput::ProjectFile(path.clone()), Some(stamp))
        }
    })
}

async fn load_and_decode(
    app: &AppHandle,
    request: &ThumbnailRequest,
) -> Result<(DecodedImage, Vec<DiskEntry>), MediaState> {
    let (input, stamp) = resolve_input(app, &request.item).await?;
    let Some(stamp) = stamp else {
        let decoded = input.decode(app, request).await?;
        return Ok((finish_decoding(decoded)?, Vec::new()));
    };
    let cached = read_from_disk(app, &stamp, request).await;
    if let Some(image) = cached.image {
        return Ok((finish_decoding(image)?, Vec::new()));
    }
    let mut decoded = input.decode(app, request).await?;
    if let Some(pixels) = decoded.resized(decoded.rung.max(DISK_BASE_RUNG)) {
        decoded.pixels = pixels;
    }
    let base = (!cached.has_base).then_some(DISK_BASE_RUNG);
    let exact =
        (decoded.rung > DISK_BASE_RUNG && decoded.rung <= BROWSE_CEILING).then_some(decoded.rung);
    let entries = base
        .into_iter()
        .chain(exact)
        .map(|rung| DiskEntry {
            key: stamp.disk_key(rung),
            image: RawImage {
                pixels: decoded
                    .resized(rung)
                    .unwrap_or_else(|| decoded.pixels.clone()),
                metadata: decoded.metadata.clone(),
                rung,
            },
        })
        .collect();
    Ok((finish_decoding(decoded)?, entries))
}

enum JobInput {
    Path(PathBuf),
    ProjectFile(WorkspacePath),
    Bytes(Arc<[u8]>),
}

impl JobInput {
    async fn decode(
        self,
        app: &AppHandle,
        request: &ThumbnailRequest,
    ) -> Result<RawImage, MediaState> {
        match self {
            Self::Path(path) => {
                let reader = ImageReader::open(path).map_err(|error| map_io_error(&error))?;
                let format = reader.format();
                let inner = reader.into_inner();
                let metadata = inner
                    .get_ref()
                    .metadata()
                    .map_err(|error| map_io_error(&error))?;
                if metadata.len() > MAX_INPUT_BYTES {
                    return Err(MediaState::TooLarge);
                }
                let reader = match format {
                    Some(format) => ImageReader::with_format(inner, format),
                    None => ImageReader::new(inner),
                };
                decode_reader(reader, request)
            }
            Self::ProjectFile(path) => {
                let bytes = app
                    .read_project_file(&path)
                    .await
                    .map_err(|error| map_app_error(&error))?;
                decode_reader(ImageReader::new(Cursor::new(bytes)), request)
            }
            Self::Bytes(bytes) => decode_reader(ImageReader::new(Cursor::new(bytes)), request),
        }
    }
}

fn decode_reader<R: BufRead + Seek>(
    reader: ImageReader<R>,
    request: &ThumbnailRequest,
) -> Result<RawImage, MediaState> {
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(u32::MAX);
    limits.max_image_height = Some(u32::MAX);
    limits.max_alloc = Some(MAX_ALLOC);
    let mut reader = reader;
    reader.limits(limits.clone());
    let reader = reader
        .with_guessed_format()
        .map_err(|error| map_io_error(&error))?;
    let format = reader
        .format()
        .ok_or_else(|| MediaState::Unsupported("".into()))?;
    let mut decoded = match format {
        ImageFormat::Gif => {
            let mut decoder = image::codecs::gif::GifDecoder::new(reader.into_inner())
                .map_err(map_image_error)?;
            decoder.set_limits(limits).map_err(map_image_error)?;
            let (width, height) = decoder.dimensions();
            check_dimensions(width, height)?;
            animated_frame(decoder)?
        }
        ImageFormat::Png => {
            let decoder =
                PngDecoder::with_limits(reader.into_inner(), limits).map_err(map_image_error)?;
            let (width, height) = decoder.dimensions();
            check_dimensions(width, height)?;
            if decoder.is_apng().map_err(map_image_error)? {
                animated_frame(decoder.apng().map_err(map_image_error)?)?
            } else {
                static_frame(decoder)?
            }
        }
        ImageFormat::WebP => {
            let mut decoder = image::codecs::webp::WebPDecoder::new(reader.into_inner())
                .map_err(map_image_error)?;
            decoder.set_limits(limits).map_err(map_image_error)?;
            let (width, height) = decoder.dimensions();
            check_dimensions(width, height)?;
            if decoder.has_animation() {
                animated_frame(decoder)?
            } else {
                static_frame(decoder)?
            }
        }
        _ => static_frame(reader.into_decoder().map_err(map_image_error)?)?,
    };
    if decoded.metadata.dimensions.0 as u64 * decoded.metadata.dimensions.1 as u64
        > MAX_SOURCE_PIXELS
    {
        return Err(MediaState::TooLarge);
    }
    decoded.metadata.format = format_name(format);
    decoded.rung = decoded.rung.max(resolve_decoded_rung(&decoded, request)?);
    Ok(decoded)
}

struct RawImage {
    pixels: DynamicImage,
    metadata: ImageMetadata,
    rung: u32,
}

impl RawImage {
    fn resized(&self, rung: u32) -> Option<DynamicImage> {
        let (width, height) = self.metadata.dimensions;
        let (width, height) = rung_dimensions(width, height, rung);
        ((width, height) != (self.pixels.width(), self.pixels.height())).then(|| {
            self.pixels
                .resize_exact(width, height, image::imageops::FilterType::Triangle)
        })
    }
}

fn static_frame<D: ImageDecoder>(mut decoder: D) -> Result<RawImage, MediaState> {
    let (width, height) = decoder.dimensions();
    check_dimensions(width, height)?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten().is_some();
    let mut image = DynamicImage::from_decoder(decoder).map_err(map_image_error)?;
    image.apply_orientation(orientation);
    let (width, height) = (image.width(), image.height());
    let mut alpha = false;
    if image.color().has_alpha() {
        let rgba = image.into_rgba8();
        alpha = rgba.pixels().any(|pixel| pixel[3] != u8::MAX);
        image = rgba.into();
    }
    Ok(RawImage {
        pixels: image,
        metadata: ImageMetadata {
            dimensions: (width, height),
            alpha,
            icc,
            format: "",
        },
        rung: 0,
    })
}

fn animated_frame<'a, D: AnimationDecoder<'a>>(decoder: D) -> Result<RawImage, MediaState> {
    let mut frames = decoder.into_frames();
    let frame = frames
        .next()
        .transpose()
        .map_err(map_image_error)?
        .ok_or(MediaState::Broken)?;
    let buffer = frame.into_buffer();
    let (width, height) = buffer.dimensions();
    check_dimensions(width, height)?;
    let alpha = buffer.pixels().any(|pixel| pixel[3] != u8::MAX);
    Ok(RawImage {
        pixels: buffer.into(),
        metadata: ImageMetadata {
            dimensions: (width, height),
            alpha,
            icc: false,
            format: "",
        },
        rung: 0,
    })
}

fn check_dimensions(width: u32, height: u32) -> Result<(), MediaState> {
    if width == 0 || height == 0 || width as u64 * height as u64 > MAX_SOURCE_PIXELS {
        return Err(MediaState::TooLarge);
    }
    Ok(())
}

fn resolve_decoded_rung(decoded: &RawImage, request: &ThumbnailRequest) -> Result<u32, MediaState> {
    requested_rung(decoded.metadata.dimensions, request).ok_or(MediaState::TooLarge)
}

fn finish_decoding(mut decoded: RawImage) -> Result<DecodedImage, MediaState> {
    if let Some(pixels) = decoded.resized(decoded.rung) {
        decoded.pixels = pixels;
    }
    let mut buffer = decoded.pixels.into_rgba8();
    for pixel in buffer.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let bytes = buffer.as_raw().len();
    let frame = image::Frame::new(buffer);
    Ok(DecodedImage {
        image: Arc::new(RenderImage::new(vec![frame])),
        bytes,
        metadata: decoded.metadata,
        rung: decoded.rung,
    })
}

fn format_name(format: ImageFormat) -> &'static str {
    format.extensions_str().first().copied().unwrap_or("image")
}

fn map_image_error(error: ImageError) -> MediaState {
    match error {
        ImageError::Unsupported(_) => MediaState::Unsupported("".into()),
        ImageError::Limits(_) => MediaState::TooLarge,
        ImageError::IoError(error) => map_io_error(&error),
        _ => MediaState::Broken,
    }
}

fn map_io_error(error: &std::io::Error) -> MediaState {
    match error.kind() {
        std::io::ErrorKind::NotFound => MediaState::Missing,
        std::io::ErrorKind::PermissionDenied => MediaState::NoPermission,
        _ => MediaState::Broken,
    }
}

fn map_app_error(error: &app::AppError) -> MediaState {
    let code = error.code().as_str();
    if code.contains("permission") {
        MediaState::NoPermission
    } else if code.contains("not_found") || code.contains("missing") {
        MediaState::Missing
    } else {
        MediaState::Broken
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::time::Duration;

    use app::AssetType;
    use gpui::TestAppContext;

    use image::RgbaImage;

    use super::*;
    use crate::design::media::frame::{MediaItem, MediaSource};

    fn request(frame: Size<Pixels>, fit: MediaFit, tier: DecodeTier) -> ThumbnailRequest {
        ThumbnailRequest::new(
            MediaItem::new(
                "image",
                "image.png",
                AssetType::Image,
                MediaSource::Encoded(Arc::from(vec![0_u8; 4])),
            ),
            frame,
            2.,
            fit,
            tier,
        )
    }

    fn cache(budget: usize) -> ThumbnailCache {
        ThumbnailCache::for_test(budget)
    }

    fn decode_png(orientation: u8, request: &ThumbnailRequest) -> DecodedImage {
        let bytes = png_with_orientation(orientation);
        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .unwrap();
        assert_eq!(reader.format(), Some(ImageFormat::Png));
        let mut decoded =
            static_frame(image::codecs::png::PngDecoder::new(reader.into_inner()).unwrap())
                .unwrap();
        decoded.rung = resolve_decoded_rung(&decoded, request).unwrap();
        finish_decoding(decoded).unwrap()
    }

    #[test]
    fn cover_220_by_124_at_double_scale_selects_512() {
        let frame = Size {
            width: px(220.),
            height: px(124.),
        };
        let request = request(frame, MediaFit::Cover, DecodeTier::Thumbnail);
        let target = decode_target(1920, 1080, &request).unwrap();
        assert_eq!(target, 441);
        assert_eq!(rung_for(target, DecodeTier::Thumbnail), 512);
    }

    #[test]
    fn library_card_132_by_82_5_at_double_scale_selects_384() {
        let frame = Size {
            width: px(132.),
            height: px(82.5),
        };
        let request = request(frame, MediaFit::Cover, DecodeTier::Thumbnail);
        let target = decode_target(1920, 1080, &request).unwrap();
        assert_eq!(target, 294);
        assert_eq!(rung_for(target, DecodeTier::Thumbnail), 384);
    }

    #[test]
    fn contain_and_extreme_aspect_use_oriented_dimensions() {
        let frame = Size {
            width: px(200.),
            height: px(200.),
        };
        let contain = request(frame, MediaFit::Contain, DecodeTier::Thumbnail);
        assert_eq!(decode_target(1920, 1080, &contain).unwrap(), 400);
        assert_eq!(decode_png(6, &contain).metadata.dimensions, (2, 3));
        assert_eq!(decode_png(1, &contain).metadata.dimensions, (3, 2));
        assert_eq!(crate::design::media::frame::extreme_badge(3.), None);
        assert!(crate::design::media::frame::extreme_badge(3.5).is_some());
        assert!(crate::design::media::frame::extreme_badge(0.3).is_some());
    }

    #[test]
    fn invalid_geometry_schedules_nothing() {
        for frame in [
            Size {
                width: px(0.),
                height: px(10.),
            },
            Size {
                width: px(-1.),
                height: px(10.),
            },
            Size {
                width: px(f32::NAN),
                height: px(10.),
            },
        ] {
            assert_eq!(
                decode_target(
                    100,
                    100,
                    &request(frame, MediaFit::Cover, DecodeTier::Thumbnail)
                ),
                None
            );
        }
        let mut invalid_scale = request(
            Size {
                width: px(10.),
                height: px(10.),
            },
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        );
        invalid_scale.scale = f32::INFINITY;
        assert_eq!(decode_target(100, 100, &invalid_scale), None);
        let mut cache = cache(1024);
        cache.visible = vec![request(
            Size {
                width: px(0.),
                height: px(100.),
            },
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        )];
        assert!(cache.job_plan(MAX_JOBS).is_empty());
    }

    #[test]
    fn thumbnail_and_viewer_caps_are_distinct() {
        assert_eq!(rung_for(4096, DecodeTier::Thumbnail), 1024);
        assert_eq!(rung_for(4096, DecodeTier::Viewer), 4096);
        assert_eq!(rung_for(3000, DecodeTier::Viewer), 4096);
        assert_eq!(rung_dimensions(1920, 1080, 1024), (1024, 576));
        assert_eq!(rung_dimensions(64, 32, 128), (64, 32));
    }

    #[test]
    fn applies_all_eight_exif_orientations() {
        let request = request(
            Size {
                width: px(64.),
                height: px(64.),
            },
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        );
        let expected = [
            [1u8, 2, 3, 4, 5, 6],
            [3, 2, 1, 6, 5, 4],
            [6, 5, 4, 3, 2, 1],
            [4, 5, 6, 1, 2, 3],
            [1, 4, 2, 5, 3, 6],
            [4, 1, 5, 2, 6, 3],
            [6, 3, 5, 2, 4, 1],
            [3, 6, 2, 5, 1, 4],
        ];
        for (index, order) in expected.iter().enumerate() {
            let orientation = (index + 1) as u8;
            let decoded = decode_png(orientation, &request);
            let dimensions = if orientation >= 5 { (2, 3) } else { (3, 2) };
            assert_eq!(
                decoded.metadata.dimensions, dimensions,
                "orientation {orientation}"
            );
            let raw = decoded.image.as_bytes(0).unwrap();
            let ids: Vec<u8> = raw
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[2])
                .collect();
            assert_eq!(ids, order.to_vec(), "orientation {orientation}");
            assert!(
                raw.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| pixel[0] == 9 && pixel[1] == 7 && pixel[3] == 255),
                "orientation {orientation} color channels"
            );
        }
    }

    #[test]
    fn palette_transparency_is_reported_as_alpha() {
        let bytes: [u8; 99] = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1,
            8, 3, 0, 0, 0, 195, 252, 143, 184, 0, 0, 0, 6, 80, 76, 84, 69, 255, 0, 0, 0, 255, 0,
            210, 135, 239, 113, 0, 0, 0, 1, 116, 82, 78, 83, 0, 64, 230, 216, 102, 0, 0, 0, 11, 73,
            68, 65, 84, 120, 156, 99, 96, 96, 4, 0, 0, 4, 0, 2, 191, 122, 63, 74, 0, 0, 0, 0, 73,
            69, 78, 68, 174, 66, 96, 130,
        ];
        let image = static_frame(PngDecoder::new(Cursor::new(bytes)).unwrap()).unwrap();
        assert!(image.metadata.alpha);
    }

    fn png_with_orientation(orientation: u8) -> Vec<u8> {
        let image =
            RgbaImage::from_fn(3, 2, |x, y| image::Rgba([(y * 3 + x + 1) as u8, 7, 9, 255]));
        let mut bytes = Vec::new();
        let mut encoder = image::codecs::png::PngEncoder::new(&mut bytes);
        let exif = tiff_orientation(orientation);
        encoder.set_exif_metadata(exif).unwrap();
        encoder
            .write_image(image.as_raw(), 3, 2, image::ExtendedColorType::Rgba8)
            .unwrap();
        bytes
    }

    fn tiff_orientation(orientation: u8) -> Vec<u8> {
        let mut value = vec![b'I', b'I', 42, 0, 8, 0, 0, 0];
        value.extend_from_slice(&[1, 0]);
        value.extend_from_slice(&[0x12, 0x01]);
        value.extend_from_slice(&[3, 0]);
        value.extend_from_slice(&[1, 0, 0, 0]);
        value.extend_from_slice(&[orientation, 0, 0, 0]);
        value.extend_from_slice(&[0, 0, 0, 0]);
        value
    }

    #[test]
    fn animated_decode_keeps_only_first_frame() {
        let request = request(
            Size {
                width: px(64.),
                height: px(64.),
            },
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        );
        let first = [10, 20, 30, 255];
        let second = [200, 100, 50, 255];
        let bytes = two_frame_gif(first, second);
        let decoded = ImageReader::new(Cursor::new(bytes.as_slice()));
        let decoded = finish_decoding(decode_reader(decoded, &request).unwrap()).unwrap();
        let image = decoded.image;
        assert_eq!(image.as_bytes(0).unwrap().len(), 4);
        assert!(image.as_bytes(1).is_none());
        let raw = image.as_bytes(0).unwrap();
        assert_eq!(&raw[0..4], &[30, 20, 10, 255]);
    }

    fn two_frame_gif(first: [u8; 4], second: [u8; 4]) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            encoder
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .unwrap();
            let frame =
                |color: [u8; 4]| image::Frame::new(RgbaImage::from_pixel(1, 1, image::Rgba(color)));
            encoder.encode_frame(frame(first)).unwrap();
            encoder.encode_frame(frame(second)).unwrap();
        }
        bytes
    }

    fn key(id: &str, rev: u64, rung: u32) -> CacheKey {
        CacheKey {
            revision: revision(id, rev),
            rung,
        }
    }

    #[test]
    fn cache_never_exceeds_budget() {
        let mut cache = cache(8);
        cache.insert_for_test(key("a", 1, 128), 4);
        assert_eq!(cache.resident_bytes(), 4);
        cache.insert_for_test(key("b", 1, 128), 4);
        assert_eq!(cache.resident_bytes(), 8);
        assert_eq!(cache.resident_keys().len(), 2);
        cache.insert_for_test(key("c", 1, 128), 4);
        assert_eq!(cache.resident_bytes(), 8);
        assert_eq!(
            cache.resident_keys(),
            vec![key("b", 1, 128), key("c", 1, 128)]
        );
        cache.insert_for_test(key("b", 1, 128), 4);
        assert_eq!(cache.resident_bytes(), 8);
        cache.insert_for_test(key("d", 1, 128), 20);
        assert!(cache.resident_bytes() <= 8);
        assert_eq!(cache.resident_bytes(), 0);
        let mut zero = cache_of_zero();
        zero.insert_for_test(key("e", 1, 128), 1);
        assert_eq!(zero.resident_bytes(), 0);
        assert!(cache.entry_cap() >= 64);
        assert!(cache.entry_cap() >= cache.interest_keys().len() * 2);
    }

    fn cache_of_zero() -> ThumbnailCache {
        cache(0)
    }

    fn revision(id: &str, revision: u64) -> RevisionKey {
        RevisionKey {
            id: ElementId::Name(id.into()),
            revision,
            source: RevisionSource::Encoded(Arc::from(vec![0_u8; 4])),
        }
    }

    fn item(id: &str, revision_tag: u64) -> MediaItem {
        MediaItem::new(
            ElementId::Name(id.into()),
            id,
            AssetType::Image,
            MediaSource::Encoded(Arc::from(vec![0_u8; 4])),
        )
        .revision(revision_tag)
    }

    #[test]
    fn resident_index_tracks_insert_overwrite_and_eviction() {
        let mut cache = cache(1024);
        let alpha = revision("alpha", 1);
        cache.insert_for_test(key("alpha", 1, 256), 4);
        cache.insert_for_test(key("alpha", 1, 384), 8);
        assert_eq!(cache.resident_rungs.get(&alpha), Some(&vec![256, 384]));
        assert_eq!(
            cache
                .best_resident(&alpha, 0)
                .map(|resident| resident.bytes),
            Some(8)
        );
        assert_eq!(
            cache
                .best_resident(&alpha, 300)
                .map(|resident| resident.bytes),
            Some(8)
        );
        assert_eq!(
            cache
                .best_resident(&alpha, 1_000)
                .map(|resident| resident.bytes),
            Some(8)
        );
        assert_eq!(
            cache
                .best_resident(&alpha, 200)
                .map(|resident| resident.bytes),
            Some(4)
        );
        cache.insert_for_test(key("alpha", 1, 256), 6);
        assert_eq!(cache.resident_rungs.get(&alpha), Some(&vec![256, 384]));
        assert_eq!(
            cache
                .best_resident(&alpha, 256)
                .map(|resident| resident.bytes),
            Some(6)
        );
        let contained = cache.best_contained(&item("alpha", 1)).unwrap();
        assert!(contained.image().is_some());
        assert!(cache.best_contained(&item("alpha", 2)).is_none());
    }

    #[test]
    fn resident_index_drops_evicted_rungs() {
        let mut cache = cache(8);
        let alpha = revision("alpha", 1);
        cache.insert_for_test(key("alpha", 1, 256), 4);
        cache.insert_for_test(key("alpha", 1, 384), 4);
        cache.insert_for_test(key("beta", 1, 128), 4);
        assert_eq!(cache.resident_rungs.get(&alpha), Some(&vec![384]));
        assert_eq!(
            cache.resident_rungs.get(&revision("beta", 1)),
            Some(&vec![128])
        );
        assert_eq!(
            cache
                .best_resident(&alpha, 256)
                .map(|resident| resident.bytes),
            Some(4)
        );
        cache.insert_for_test(key("gamma", 1, 256), 4);
        assert!(!cache.resident_rungs.contains_key(&alpha));
        assert!(cache.best_resident(&alpha, 0).is_none());
        assert!(cache.best_contained(&item("alpha", 1)).is_none());
        assert_eq!(
            cache.resident_rungs.get(&revision("beta", 1)),
            Some(&vec![128])
        );
        assert_eq!(
            cache.resident_rungs.get(&revision("gamma", 1)),
            Some(&vec![256])
        );
    }

    #[gpui_kit::test]
    fn resident_index_clears_with_the_cache(cx: &mut TestAppContext) {
        let cache = cx.new(|_| cache(1024));
        cache.update(cx, |cache, _| {
            cache.insert_for_test(key("alpha", 1, 128), 4);
            cache.insert_for_test(key("alpha", 1, 384), 4);
            assert_eq!(
                cache.resident_rungs.get(&revision("alpha", 1)),
                Some(&vec![128, 384])
            );
        });
        cache.update(cx, |cache, cx| cache.clear(cx));
        cache.read_with(cx, |cache, _| {
            assert!(cache.resident_rungs.is_empty());
            assert!(cache.best_resident(&revision("alpha", 1), 0).is_none());
            assert!(cache.best_contained(&item("alpha", 1)).is_none());
        });
    }

    #[gpui_kit::test]
    fn ending_a_session_forgets_failures_and_images_without_a_revision(cx: &mut TestAppContext) {
        let cache = cx.new(|_| cache(1024));
        cache.update(cx, |cache, cx| {
            cache.insert_for_test(key("shared-path", 0, 128), 4);
            cache.insert_for_test(key("versioned", 7, 128), 8);
            cache
                .states
                .insert(revision("failed", 7), MediaState::Missing);
            cache.end_session(cx);
            assert!(!cache.has_resident_image(&item("shared-path", 0)));
            assert!(!cache.metadata.contains_key(&revision("shared-path", 0)));
            assert!(cache.has_resident_image(&item("versioned", 7)));
            assert!(!cache.has_failed(&item("failed", 7)));
            assert_eq!(cache.resident_bytes(), 8);
            assert_eq!(cache.resident_keys(), vec![key("versioned", 7, 128)]);
        });
    }

    #[gpui_kit::test]
    fn cached_preview_shows_while_the_single_full_decode_continues(cx: &mut TestAppContext) {
        let cache = cx.new(|_| cache(1 << 20));
        let request = request(
            Size {
                width: px(900.),
                height: px(900.),
            },
            MediaFit::Contain,
            DecodeTier::Viewer,
        );
        let decoded = || {
            finish_decoding(RawImage {
                rung: DISK_BASE_RUNG,
                ..raw_image(false)
            })
            .expect("decoded image")
        };
        cache.update(cx, |cache, cx| {
            let key = CacheKey {
                revision: RevisionKey::new(&request.item),
                rung: 0,
            };
            cache.visible = vec![request.clone()];
            cache.show_preview(&key, 1, decoded(), cx);
            assert!(!cache.has_resident_image(&request.item));
            cache.jobs.push(running_job(key.clone()));
            cache.show_preview(&key, 1, decoded(), cx);
            assert!(cache.presentation(&request).image().is_some());
            assert!(!cache.is_settled(&request));
            assert!(cache.interest_keys().contains(&key));
            assert!(cache.job_plan(MAX_JOBS).is_empty());
        });
    }

    #[test]
    fn schedules_only_visible_and_prefetch() {
        let mut cache = cache(1024);
        let visible = vec![request(
            Size {
                width: px(100.),
                height: px(100.),
            },
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        )];
        let prefetch = vec![request(
            Size {
                width: px(100.),
                height: px(100.),
            },
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        )];
        cache.visible = visible;
        cache.prefetch = prefetch;
        assert_eq!(cache.job_plan(MAX_JOBS).len(), 1);
        let mut many = Vec::new();
        for index in 0..=MAX_JOBS {
            many.push(ThumbnailRequest::new(
                MediaItem::new(
                    ElementId::Name(format!("item-{index}").into()),
                    "image.png",
                    AssetType::Image,
                    MediaSource::Encoded(Arc::from(vec![0_u8; 4])),
                ),
                Size {
                    width: px(100.),
                    height: px(100.),
                },
                1.,
                MediaFit::Cover,
                DecodeTier::Thumbnail,
            ));
        }
        cache.visible = many.clone();
        assert_eq!(cache.job_plan(MAX_JOBS).len(), MAX_JOBS);
        let unchanged = cache.visible.clone();
        cache.visible = unchanged.clone();
        assert_eq!(cache.job_plan(MAX_JOBS).len(), MAX_JOBS);
        cache.visible.clear();
        cache.prefetch.clear();
        assert!(cache.job_plan(MAX_JOBS).is_empty());
    }

    #[gpui_kit::test]
    fn cancelled_jobs_release_slots_on_worker_exit(cx: &mut TestAppContext) {
        let cache = cx.new(|_| cache(1024));
        cache.update(cx, |cache, cx| {
            let key = key("offscreen", 1, 128);
            let cancel = Arc::new(AtomicBool::new(false));
            cache.jobs.push(RunningJob {
                key: key.clone(),
                generation: 1,
                cancel: cancel.clone(),
                _work: Task::ready(()),
            });
            cache.clear(cx);
            assert!(cache.jobs.is_empty());
            assert!(cancel.load(Ordering::Relaxed));
            cache.complete(key, 1, None, cx);
            assert!(cache.jobs.is_empty());
            assert!(cache.states.is_empty());
        });
    }

    fn running_job(key: CacheKey) -> RunningJob {
        RunningJob {
            key,
            generation: 1,
            cancel: Arc::new(AtomicBool::new(false)),
            _work: Task::ready(()),
        }
    }

    #[gpui_kit::test]
    fn slow_decodes_keep_their_slots_and_are_accepted_late(cx: &mut TestAppContext) {
        let cache = cx.new(|_| cache(1024));
        let request = request(
            Size {
                width: px(64.),
                height: px(64.),
            },
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        );
        let slow = CacheKey {
            revision: RevisionKey::new(&request.item),
            rung: 0,
        };
        cache.update(cx, |cache, _| {
            cache.visible = vec![request.clone()];
            cache.jobs.push(running_job(slow.clone()));
            for index in 1..MAX_JOBS {
                cache
                    .jobs
                    .push(running_job(key(&format!("slow-{index}"), 1, 0)));
            }
        });
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        cache.update(cx, |cache, cx| {
            assert_eq!(cache.jobs.len(), MAX_JOBS);
            assert_eq!(cache.state(&request.item), MediaState::Loading);
            assert!(cache.states.is_empty());
            cache.complete(slow.clone(), 1, Some(Ok(decode_png(1, &request))), cx);
            assert_eq!(cache.jobs.len(), MAX_JOBS - 1);
            assert!(cache.states.is_empty());
            assert_eq!(cache.state(&request.item), MediaState::Ready);
            assert!(cache.presentation(&request).image().is_some());
        });
    }

    #[gpui_kit::test]
    fn successful_decode_clears_an_earlier_failure(cx: &mut TestAppContext) {
        let cache = cx.new(|_| cache(1024));
        let request = request(
            Size {
                width: px(64.),
                height: px(64.),
            },
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        );
        let key = CacheKey {
            revision: RevisionKey::new(&request.item),
            rung: 0,
        };
        cache.update(cx, |cache, cx| {
            cache.jobs.push(running_job(key.clone()));
            cache.complete(key.clone(), 1, Some(Err(MediaState::TooLarge)), cx);
            assert_eq!(cache.state(&request.item), MediaState::TooLarge);
            cache.jobs.push(running_job(key.clone()));
            cache.complete(key.clone(), 1, Some(Ok(decode_png(1, &request))), cx);
            assert!(cache.states.is_empty());
            assert_eq!(cache.state(&request.item), MediaState::Ready);
        });
    }

    #[test]
    fn failure_is_terminal_until_new_revision() {
        let mut cache = cache(1024);
        let request = request(
            Size {
                width: px(100.),
                height: px(100.),
            },
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        );
        let revision = RevisionKey::new(&request.item);
        cache.states.insert(revision.clone(), MediaState::Broken);
        cache.visible = vec![request.clone()];
        assert!(cache.job_plan(MAX_JOBS).is_empty());
        let mut bigger = request.clone();
        bigger.frame = Size {
            width: px(400.),
            height: px(400.),
        };
        cache.visible = vec![bigger];
        assert!(cache.job_plan(MAX_JOBS).is_empty());
        let mut new_revision = request;
        new_revision.item = new_revision.item.revision(2);
        cache.visible = vec![new_revision];
        assert_eq!(cache.job_plan(MAX_JOBS).len(), 1);
    }

    #[test]
    fn replacing_project_file_source_invalidates_cached_revision() {
        let frame = Size {
            width: px(100.),
            height: px(100.),
        };
        let first_path = WorkspacePath::parse("media/imports/first.png").expect("first path");
        let second_path = WorkspacePath::parse("media/imports/second.png").expect("second path");
        let first = ThumbnailRequest::new(
            MediaItem::new(
                "semantic-input-thumb-root-0",
                "first.png",
                AssetType::Image,
                MediaSource::ProjectFile(first_path),
            ),
            frame,
            1.,
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        );
        let second = ThumbnailRequest::new(
            MediaItem::new(
                "semantic-input-thumb-root-0",
                "second.png",
                AssetType::Image,
                MediaSource::ProjectFile(second_path),
            ),
            frame,
            1.,
            MediaFit::Cover,
            DecodeTier::Thumbnail,
        );
        assert_eq!(first.item.id(), second.item.id());
        assert_eq!(first.item.revision_tag(), 0);
        assert_eq!(second.item.revision_tag(), 0);
        let first_revision = RevisionKey::new(&first.item);
        let second_revision = RevisionKey::new(&second.item);
        assert_ne!(first_revision, second_revision);
        let mut cache = cache(1024);
        cache.insert_for_test(
            CacheKey {
                revision: first_revision,
                rung: 128,
            },
            4,
        );
        cache.visible = vec![first.clone()];
        assert!(cache.matches_interest(&[first.clone()], &[]));
        assert!(!cache.matches_interest(&[second.clone()], &[]));
        assert!(cache.presentation(&first).image().is_some());
        assert!(cache.presentation(&second).image().is_none());
        assert!(cache.best_contained(&second.item).is_none());
    }

    fn raw_image(alpha: bool) -> RawImage {
        let opacity = if alpha { 128 } else { u8::MAX };
        RawImage {
            pixels: RgbaImage::from_fn(512, 256, |x, y| {
                image::Rgba([x as u8, y as u8, (x ^ y) as u8, opacity])
            })
            .into(),
            metadata: ImageMetadata {
                dimensions: (4000, 2000),
                alpha,
                icc: !alpha,
                format: "jpg",
            },
            rung: DISK_BASE_RUNG,
        }
    }

    #[test]
    fn disk_records_round_trip_pixels_and_metadata() {
        for alpha in [false, true] {
            let image = raw_image(alpha);
            let bytes = encode_record(&image).unwrap();
            let record = parse_record(&bytes, DISK_BASE_RUNG).unwrap();
            assert_eq!(record.metadata, image.metadata);
            let decoded = record.decode(256).unwrap();
            assert_eq!(decoded.pixels.to_rgba8(), image.pixels.to_rgba8());
            let finished = finish_decoding(decoded).unwrap();
            assert_eq!(finished.rung, 256);
            assert_eq!(finished.bytes, 256 * 128 * 4);
            assert_eq!(finished.metadata.dimensions, (4000, 2000));
        }
    }

    #[test]
    fn damaged_disk_records_are_rejected() {
        let decodes = |bytes: &[u8], rung| {
            parse_record(bytes, rung)
                .and_then(|record| record.decode(rung))
                .is_some()
        };
        let bytes = encode_record(&raw_image(true)).unwrap();
        assert!(decodes(&bytes, DISK_BASE_RUNG));
        assert!(!decodes(&bytes, 1024));
        assert!(!decodes(&[], DISK_BASE_RUNG));
        assert!(!decodes(&bytes[..10], DISK_BASE_RUNG));
        assert!(!decodes(&bytes[..bytes.len() - 1], DISK_BASE_RUNG));
        let mut wrong_magic = bytes.clone();
        wrong_magic[0] = b'X';
        assert!(!decodes(&wrong_magic, DISK_BASE_RUNG));
        let mut oversized = bytes.clone();
        oversized[4..12].fill(u8::MAX);
        assert!(!decodes(&oversized, DISK_BASE_RUNG));
        let mut damaged_payload = bytes.clone();
        let header = bytes.len() - parse_record(&bytes, DISK_BASE_RUNG).unwrap().payload.len();
        damaged_payload[header..header + 32].fill(0);
        assert!(!decodes(&damaged_payload, DISK_BASE_RUNG));
    }

    #[test]
    fn disk_keys_are_valid_and_change_with_every_input() {
        let stamp = |path: &str, size, modified| SourceStamp {
            path: PathBuf::from(path),
            size,
            modified,
        };
        let keys = [
            stamp("/media/a.png", 1, 2).disk_key(512),
            stamp("/media/a.png", 1, 2).disk_key(1024),
            stamp("/media/a.png", 1, 3).disk_key(512),
            stamp("/media/a.png", 2, 2).disk_key(512),
            stamp("/media/b.png", 1, 2).disk_key(512),
        ];
        assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len());
        for key in &keys {
            assert!(key.starts_with("t1"));
            assert_eq!(key.len(), 18);
            assert!(key.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        }
    }

    fn local_request(path: &Path, edge: f32) -> ThumbnailRequest {
        ThumbnailRequest::new(
            MediaItem::new(
                "photo",
                "photo.png",
                AssetType::Image,
                MediaSource::LocalFile(path.to_path_buf()),
            ),
            Size {
                width: px(edge),
                height: px(edge),
            },
            1.,
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        )
    }

    fn write_with_modified(path: &Path, bytes: &[u8], modified: std::time::SystemTime) {
        std::fs::write(path, bytes).expect("source file");
        std::fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| file.set_modified(modified))
            .expect("modification time");
    }

    #[test]
    fn cached_base_rung_replaces_the_original_until_it_is_damaged() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime");
        let harness = runtime
            .block_on(app::test_support::TestAppHarness::start())
            .expect("test app");
        let handle = harness.handle();
        let project = tempfile::tempdir().expect("project directory");
        runtime
            .block_on(
                handle.create_semantic_project(
                    app::NewSemanticProject::new(project.path().to_path_buf(), "Thumbnails")
                        .with_creative_defaults(app::CreativeDefaults::default()),
                ),
            )
            .expect("project");
        let directory = tempfile::tempdir().expect("media directory");
        let path = directory.path().join("photo.png");
        RgbaImage::from_fn(1600, 800, |x, y| {
            image::Rgba([x as u8, y as u8, 40, u8::MAX])
        })
        .save(&path)
        .expect("source image");
        let original = std::fs::read(&path).expect("source bytes");
        let modified = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        write_with_modified(&path, &original, modified);

        let (decoded, entries) = runtime
            .block_on(load_and_decode(&handle, &local_request(&path, 100.)))
            .expect("cold decode");
        assert_eq!(decoded.rung, 128);
        assert_eq!(decoded.bytes, 128 * 64 * 4);
        assert_eq!(entries.len(), 1);
        runtime.block_on(persist_entries(handle.clone(), entries));

        write_with_modified(&path, &vec![0; original.len()], modified);
        let base = runtime
            .block_on(load_cached_base(
                handle.clone(),
                local_request(&path, 4000.),
            ))
            .expect("cached base");
        assert_eq!(base.rung, DISK_BASE_RUNG);
        for (edge, rung) in [(100., 128), (300., 384), (500., 512)] {
            let (decoded, entries) = runtime
                .block_on(load_and_decode(&handle, &local_request(&path, edge)))
                .expect("disk hit");
            assert_eq!(decoded.rung, rung);
            assert_eq!(decoded.bytes as u32, rung * rung / 2 * 4);
            assert_eq!(decoded.metadata.dimensions, (1600, 800));
            assert_eq!(decoded.metadata.format, "png");
            assert!(entries.is_empty());
        }
        assert!(
            runtime
                .block_on(load_and_decode(&handle, &local_request(&path, 900.)))
                .is_err()
        );

        write_with_modified(&path, &original, modified);
        let base_key = SourceStamp::of_local_file(&path)
            .expect("source stamp")
            .disk_key(DISK_BASE_RUNG);
        let (decoded, entries) = runtime
            .block_on(load_and_decode(&handle, &local_request(&path, 900.)))
            .expect("larger rung");
        assert_eq!(decoded.rung, 1024);
        assert_eq!(entries.len(), 1);
        assert!(entries.iter().all(|entry| entry.key != base_key));

        runtime
            .block_on(handle.playback_cache_write(&base_key, b"OFT1 damaged"))
            .expect("damaged entry");
        let (decoded, entries) = runtime
            .block_on(load_and_decode(&handle, &local_request(&path, 300.)))
            .expect("fallback decode");
        assert_eq!(decoded.rung, 384);
        assert!(entries.iter().any(|entry| entry.key == base_key));
        runtime.block_on(harness.shutdown()).expect("test shutdown");
    }

    fn square_request(id: &str, edge: f32) -> ThumbnailRequest {
        ThumbnailRequest::new(
            item(id, 1),
            Size {
                width: px(edge),
                height: px(edge),
            },
            1.,
            MediaFit::Contain,
            DecodeTier::Thumbnail,
        )
    }

    fn large_metadata() -> ImageMetadata {
        ImageMetadata {
            dimensions: (4000, 4000),
            alpha: false,
            icc: false,
            format: "png",
        }
    }

    #[gpui_kit::test]
    fn rung_upgrades_report_their_own_latency(cx: &mut TestAppContext) {
        let cache = cx.new(|_| cache(1024));
        let cx = cx.add_empty_window();
        let small = square_request("alpha", 200.);
        let large = square_request("alpha", 800.);
        let finish = |cache: &mut ThumbnailCache,
                      requested: u32,
                      rung: u32,
                      cx: &mut Context<ThumbnailCache>| {
            let key = key("alpha", 1, requested);
            cache.jobs.push(running_job(key.clone()));
            let decoded = DecodedImage {
                image: Arc::new(RenderImage::new(vec![image::Frame::new(RgbaImage::new(
                    1, 1,
                ))])),
                bytes: 4,
                metadata: large_metadata(),
                rung,
            };
            cache.complete(key, 1, Some(Ok(decoded)), cx);
        };
        let latency = |cache: &ThumbnailCache, request: &ThumbnailRequest| {
            let presentation = cache.presentation(request);
            presentation
                .ready_at()
                .unwrap()
                .checked_duration_since(presentation.visible_since().unwrap())
        };
        cx.update(|window, cx| {
            cache.update(cx, |cache, cx| {
                cache.replace_interest(vec![small.clone()], Vec::new(), window, cx);
            });
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        cache.update(cx, |cache, cx| {
            finish(cache, 0, 256, cx);
            assert_eq!(latency(cache, &small), Some(Duration::from_secs(1)));
        });
        cx.executor().advance_clock(Duration::from_secs(600));
        cx.update(|window, cx| {
            cache.update(cx, |cache, cx| {
                cache.replace_interest(vec![large.clone()], Vec::new(), window, cx);
                assert!(cache.presentation(&large).image().is_some());
                assert_eq!(latency(cache, &large), Some(Duration::from_secs(1)));
            });
        });
        cx.executor().advance_clock(Duration::from_secs(2));
        cache.update(cx, |cache, cx| {
            finish(cache, 1024, 1024, cx);
            assert_eq!(latency(cache, &large), Some(Duration::from_secs(2)));
        });
    }

    #[test]
    fn shown_placeholder_outlives_unrelated_residents_while_its_upgrade_loads() {
        let mut cache = cache(8);
        cache.insert_for_test(key("alpha", 1, 256), 4);
        cache
            .metadata
            .insert(revision("alpha", 1), large_metadata());
        cache.visible = vec![square_request("alpha", 800.)];
        assert_eq!(cache.job_plan(MAX_JOBS).len(), 1);
        cache.insert_for_test(key("beta", 1, 128), 4);
        cache.insert_for_test(key("gamma", 1, 128), 4);
        assert_eq!(
            cache.resident_keys(),
            vec![key("alpha", 1, 256), key("gamma", 1, 128)]
        );
        cache.visible.clear();
        cache.insert_for_test(key("delta", 1, 128), 4);
        assert_eq!(
            cache.resident_keys(),
            vec![key("gamma", 1, 128), key("delta", 1, 128)]
        );
    }

    #[test]
    fn visible_requests_are_planned_before_prefetch() {
        let mut cache = cache(1024);
        cache.visible = vec![square_request("visible", 100.)];
        cache.prefetch = vec![square_request("prefetch", 100.)];
        let planned = |limit| {
            cache
                .job_plan(limit)
                .into_iter()
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        };
        assert_eq!(planned(1), vec![key("visible", 1, 0)]);
        assert_eq!(
            planned(MAX_JOBS),
            vec![key("visible", 1, 0), key("prefetch", 1, 0)]
        );
    }
}
