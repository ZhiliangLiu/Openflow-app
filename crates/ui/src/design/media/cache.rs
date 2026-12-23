extern crate gpui_kit as gpui;

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Cursor, Seek};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use app::{AppHandle, AssetPath, AssetType, WorkspacePath};
use gpui::{
    App, AppContext as _, Context, ElementId, Pixels, RenderImage, Size, Subscription, Task,
    Window, px,
};
use image::{
    AnimationDecoder, DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits,
    RgbaImage,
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
            visible_since: self.visible_since.get(&revision).copied(),
        }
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
        let visible_since = self.visible_since.get(&revision).copied();
        let resident = self.resident.get(&CacheKey { revision, rung })?;
        Some(ThumbnailPresentation {
            state: MediaState::Ready,
            image: Some(resident.image.clone()),
            metadata: Some(resident.metadata.clone()),
            ready_at: Some(resident.ready_at),
            visible_since,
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
            cx.drop_image(resident.image, None);
        }
        self.resident_rungs.clear();
        self.bytes_used = 0;
        self.order.clear();
        self.states.clear();
        self.metadata.clear();
        self.visible.clear();
        self.prefetch.clear();
        self.visible_since.clear();
        self.evicted_while_requested.clear();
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
            .map(|request| {
                let revision = RevisionKey::new(&request.item);
                CacheKey {
                    revision,
                    rung: self.needed_rung(request),
                }
            })
            .collect()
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
        let (width, height) = metadata.dimensions();
        Some(
            decode_target(width, height, request)
                .map(|target| rung_for(target, request.tier))
                .unwrap_or(0),
        )
    }

    pub(crate) fn has_resident_image(&self, item: &MediaItem) -> bool {
        self.resident_rungs
            .get(&RevisionKey::new(item))
            .is_some_and(|rungs| !rungs.is_empty())
    }

    fn needed_rung(&self, request: &ThumbnailRequest) -> u32 {
        self.known_needed_rung(request).unwrap_or(0)
    }

    fn best_resident(&self, revision: &RevisionKey, needed: u32) -> Option<&Resident> {
        let rungs = self.resident_rungs.get(revision)?;
        let mut largest = None;
        let mut containing = None;
        for rung in rungs {
            let resident = self.resident.get(&CacheKey {
                revision: revision.clone(),
                rung: *rung,
            });
            if let Some(resident) = resident {
                largest = Some(resident);
                if containing.is_none() && *rung >= needed {
                    containing = Some(resident);
                }
            }
        }
        if needed == 0 {
            largest
        } else {
            containing.or(largest)
        }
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
            let work = cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn({
                        let cancel_for_worker = cancel_for_worker.clone();
                        async move {
                            if cancel_for_worker.load(Ordering::Relaxed) {
                                return None;
                            }
                            let result = load_and_decode(&app, &request).await;
                            if cancel_for_worker.load(Ordering::Relaxed) {
                                return None;
                            }
                            Some(result)
                        }
                    })
                    .await;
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
            if self.jobs.iter().any(|job| job.key == key)
                || started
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
        let needed = self.needed_rung(request);
        if needed > 0 {
            let covered = self
                .resident_rungs
                .get(&revision)
                .is_some_and(|rungs| rungs.iter().any(|rung| *rung >= needed));
            if covered {
                return None;
            }
        } else {
            let pending = self
                .jobs
                .iter()
                .any(|job| job.key.revision == revision && job.key.rung == 0);
            if pending {
                return None;
            }
        }
        let key = CacheKey {
            revision,
            rung: needed,
        };
        if self.evicted_while_requested.contains(&key) {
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
                cx.drop_image(decoded.image, None);
            }
            return;
        };
        let job = self.jobs.remove(index);
        if job.cancel.load(Ordering::Relaxed) {
            if let Some(Ok(decoded)) = result {
                cx.drop_image(decoded.image, None);
            }
            self.launch_jobs(cx);
            return;
        }
        let Some(result) = result else {
            self.launch_jobs(cx);
            return;
        };
        match result {
            Ok(decoded) => {
                self.metadata
                    .insert(key.revision.clone(), decoded.metadata.clone());
                let resolved = CacheKey {
                    revision: key.revision.clone(),
                    rung: decoded.rung,
                };
                self.states.remove(&key.revision);
                if let Some(existing) = self.resident.get_mut(&resolved) {
                    self.bytes_used = self.bytes_used.saturating_sub(existing.bytes);
                    let previous = std::mem::replace(&mut existing.image, decoded.image);
                    cx.drop_image(previous, None);
                    existing.bytes = decoded.bytes;
                    existing.metadata = decoded.metadata;
                    existing.ready_at = cx.background_executor().now();
                    self.bytes_used = self.bytes_used.saturating_add(existing.bytes);
                } else {
                    let resident = Resident {
                        image: decoded.image,
                        bytes: decoded.bytes,
                        metadata: decoded.metadata,
                        ready_at: cx.background_executor().now(),
                    };
                    self.resident.insert(resolved.clone(), resident);
                    self.bytes_used = self.bytes_used.saturating_add(decoded.bytes);
                }
                self.record_resident(&resolved);
                self.touch(&resolved);
                let dropped = self.enforce_budget();
                for image in dropped {
                    cx.drop_image(image, None);
                }
                cx.notify();
            }
            Err(state) => {
                self.states.insert(key.revision.clone(), state);
                cx.notify();
            }
        }
        self.launch_jobs(cx);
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
            .map(|request| CacheKey {
                revision: RevisionKey::new(&request.item),
                rung: self.needed_rung(request),
            })
            .collect();
        let cap = Self::entry_cap_for(interest.len());
        while self.bytes_used > self.byte_budget || self.resident.len() > cap {
            let Some(candidate) = self.eviction_candidate(&interest, &prefetch) else {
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

    fn eviction_candidate(
        &self,
        interest: &HashSet<CacheKey>,
        prefetch: &HashSet<CacheKey>,
    ) -> Option<CacheKey> {
        self.order
            .iter()
            .find(|key| !interest.contains(*key))
            .or_else(|| self.order.iter().find(|key| prefetch.contains(*key)))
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
            jobs: Vec::new(),
            generation: 0,
            evicted_while_requested: HashSet::new(),
            _release_subscription: None,
        }
    }

    #[cfg(test)]
    fn insert_for_test(&mut self, key: CacheKey, bytes: usize) {
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(RgbaImage::new(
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

async fn load_and_decode(
    app: &AppHandle,
    request: &ThumbnailRequest,
) -> Result<DecodedImage, MediaState> {
    let item = &request.item;
    let input = match item.source() {
        MediaSource::Placeholder(state) => return Err(state.clone()),
        MediaSource::Encoded(bytes) => {
            if bytes.len() as u64 > MAX_INPUT_BYTES {
                return Err(MediaState::TooLarge);
            }
            JobInput::Bytes(bytes.clone())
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
            JobInput::Path(source.absolute_path().to_path_buf())
        }
        MediaSource::LocalFile(path) => JobInput::Path(path.clone()),
        MediaSource::ProjectFile(path) => {
            let source = app
                .project_file_source(path)
                .await
                .map_err(|error| map_app_error(&error))?;
            if source.size() > MAX_INPUT_BYTES {
                return Err(MediaState::TooLarge);
            }
            let bytes = app
                .read_project_file(path)
                .await
                .map_err(|error| map_app_error(&error))?;
            JobInput::Bytes(Arc::from(bytes))
        }
    };
    input.decode(request)
}

enum JobInput {
    Path(PathBuf),
    Bytes(Arc<[u8]>),
}

impl JobInput {
    fn decode(self, request: &ThumbnailRequest) -> Result<DecodedImage, MediaState> {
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
            Self::Bytes(bytes) => {
                let reader = ImageReader::new(Cursor::new(bytes));
                decode_reader(reader, request)
            }
        }
    }
}

fn decode_reader<R: BufRead + Seek>(
    reader: ImageReader<R>,
    request: &ThumbnailRequest,
) -> Result<DecodedImage, MediaState> {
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
            let decoder = image::codecs::png::PngDecoder::with_limits(reader.into_inner(), limits)
                .map_err(map_image_error)?;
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
    finish_decoding(decoded)
}

struct RawImage {
    rgba: RgbaImage,
    metadata: ImageMetadata,
    rung: u32,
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
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    let alpha = rgba.pixels().any(|pixel| pixel[3] != u8::MAX);
    Ok(RawImage {
        rgba,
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
        rgba: buffer,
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
    let Some(target) = decode_target(
        decoded.metadata.dimensions.0,
        decoded.metadata.dimensions.1,
        request,
    ) else {
        return Err(MediaState::TooLarge);
    };
    Ok(rung_for(target, request.tier))
}

fn finish_decoding(mut decoded: RawImage) -> Result<DecodedImage, MediaState> {
    let (width, height) = decoded.metadata.dimensions;
    let (target_width, target_height) = rung_dimensions(width, height, decoded.rung);
    if (target_width, target_height) != (width, height) {
        decoded.rgba = image::imageops::resize(
            &decoded.rgba,
            target_width,
            target_height,
            image::imageops::FilterType::Triangle,
        );
    }
    let mut buffer = decoded.rgba;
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
    use image::ImageEncoder as _;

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
        let decoded = decode_reader(decoded, &request).unwrap();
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
}
