wit_bindgen::generate!({
    path: "wit",
    world: "media-provider-plugin",
});

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use exports::openflow::plugin::guest_media_provider::{
    Artifact, Binding, CancelOutcome, Catalog, GenerateRequest, Guest as MediaProviderGuest, Poll,
    PriceRequest, StagedArtifact, Submission, TaskData,
};
use openflow::plugin::host_http::{self, Body, Header, Method, Request as HttpRequest};
use openflow::plugin::host_media;
use openflow::plugin::types::{Failure, HostEvent, MediaHandle, MediaType, Reference};

const PROVIDER_ID: &str = "fake-media-v12";
const IMAGE_MODEL: &str = "fake-image";
const VIDEO_MODEL: &str = "fake-video";
const READ_CHUNK_BYTES: u32 = 1024 * 1024;
const UPLOAD_PATH: &str = "/upload/";
const DOWNLOAD_PATH: &str = "/download/";
const UPLOAD_URL_HEADER: &str = "x-goog-upload-url";
const FIXTURE_KEY_HEADER: &str = "x-fixture-key";
const GUEST_AUTH_HEADER: &str = "authorization";
const GUEST_AUTH_VALUE: &str = "Bearer fixture-guest-token";
const PRICE_JSON: &str = r#"{"price":"$0.01","tips":"offline fixture","totalAmount":0.01}"#;
static DEFERRED_ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(not(feature = "failure-unknown-staging"))]
const ARTIFACT_BYTES: usize = 3 * 1024 * 1024;

#[cfg(not(feature = "failure-malformed-catalog"))]
const DESCRIPTOR_JSON: &str = r#"{
  "id": "fake-media-v12",
  "label": "Offline Media 1.2",
  "version": "1.2.0",
  "readme": "Offline fixture provider for the Openflow 1.2 media ABI.",
  "supportsPrice": true,
  "supportsBalance": false,
  "timeouts": {"submitMs": 30000, "generateMs": 60000, "readinessMs": 1800000, "taskMs": 900000, "downloadMs": 120000},
  "auth": {
    "header": "Authorization",
    "scheme": "Bearer",
    "originFromSetting": "baseUrl",
    "pathPrefixes": ["/upload/", "/download/"]
  },
  "rules": [
    {"field": "fixtureKey", "type": "input", "label": "Fixture key", "value": "offline-key", "required": true},
    {"field": "baseUrl", "type": "input", "label": "Loopback base URL", "value": ""},
    {"field": "batch", "type": "number", "label": "Batch size", "value": 1, "minimum": 1, "maximum": 4},
    {"field": "watermark", "type": "boolean", "label": "Watermark", "value": false},
    {"field": "region", "type": "select", "label": "Region", "value": "global", "options": [{"value": "global", "label": "Global"}, {"value": "eu", "label": "Europe"}]},
    {"field": "stage", "type": "select", "label": "Staging", "value": "remote", "options": [{"value": "remote", "label": "Remote"}, {"value": "local", "label": "Local"}]},
    {"field": "deferOnce", "type": "boolean", "label": "Defer once", "value": false}
  ],
  "models": [
    {"id": "fake-image", "label": "Fake image", "type": "image"},
    {"id": "fake-video", "label": "Fake video", "type": "video"}
  ]
}"#;

#[cfg(not(feature = "failure-malformed-catalog"))]
const MODEL_SCHEMAS_JSON: &str = r#"{
  "fake-image": {
    "family": "fake-image",
    "mediaType": "image",
    "parameters": [
      {"key": "size", "type": "enumeration", "values": ["512x512", "1024x1024"], "default": "1024x1024"},
      {"key": "ratio", "type": "text", "maximumCharacters": 16, "default": "1:1"},
      {"key": "n", "type": "integer", "minimum": 1, "maximum": 4, "default": 1}
    ],
    "inputRoles": [
      {"role": "reference-image", "mediaType": "image", "minimum": 0, "maximum": 14}
    ],
    "supportsNegativePrompt": true,
    "requiresPrompt": true
  },
  "fake-video": {
    "family": "fake-video",
    "mediaType": "video",
    "parameters": [
      {"key": "duration", "type": "number", "minimum": 1, "maximum": 10, "default": 4},
      {"key": "resolution", "type": "enumeration", "values": ["720p", "1080p"], "default": "720p"},
      {"key": "ratio", "type": "text", "maximumCharacters": 16, "default": "16:9"}
    ],
    "inputRoles": [
      {"role": "first-frame", "mediaType": "image", "minimum": 0, "maximum": 1},
      {"role": "last-frame", "mediaType": "image", "minimum": 0, "maximum": 1},
      {"role": "reference-image", "mediaType": "image", "minimum": 0, "maximum": 14},
      {"role": "reference-video", "mediaType": "video", "minimum": 0, "maximum": 4}
    ],
    "supportsNegativePrompt": true,
    "requiresPrompt": true
  }
}"#;

#[derive(Clone, Default)]
struct Settings {
    base_url: Option<String>,
    fixture_key: Option<String>,
    stage: Option<String>,
    defer_once: bool,
}

impl Settings {
    fn from_json(json: &str) -> Self {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            return Self::default();
        };
        let Some(object) = value.as_object() else {
            return Self::default();
        };
        Self {
            base_url: text_field(object.get("baseUrl")),
            fixture_key: text_field(object.get("fixtureKey")),
            stage: text_field(object.get("stage")),
            defer_once: object
                .get("deferOnce")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        }
    }

    fn endpoint(&self, path: &str) -> Option<String> {
        self.base_url
            .as_deref()
            .map(|base| format!("{}{path}", base.trim_end_matches('/')))
    }
}

fn text_field(value: Option<&serde_json::Value>) -> Option<String> {
    value
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

#[derive(Clone)]
struct Task {
    media_type: MediaType,
    settings: Settings,
    polls: u32,
}

#[derive(Default)]
struct State {
    next_id: u64,
    tasks: BTreeMap<String, Task>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn configured_settings() -> &'static Mutex<Settings> {
    static SETTINGS: OnceLock<Mutex<Settings>> = OnceLock::new();
    SETTINGS.get_or_init(|| Mutex::new(Settings::default()))
}

fn lock_settings() -> MutexGuard<'static, Settings> {
    match configured_settings().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn lock_state() -> MutexGuard<'static, State> {
    match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        detail_key: None,
    }
}

fn expected_model(media_type: &MediaType) -> Option<&'static str> {
    match media_type {
        MediaType::Image => Some(IMAGE_MODEL),
        MediaType::Video => Some(VIDEO_MODEL),
        MediaType::Audio => None,
    }
}

fn mime_type(media_type: &MediaType) -> &'static str {
    match media_type {
        MediaType::Image => "image/png",
        MediaType::Video => "video/mp4",
        MediaType::Audio => "audio/wav",
    }
}

fn header_value<'a>(headers: &'a [Header], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|header| header.name.eq_ignore_ascii_case(name))
        .map(|header| header.value.as_str())
}

fn request_headers(settings: &Settings) -> Vec<Header> {
    let mut headers = vec![Header {
        name: GUEST_AUTH_HEADER.to_owned(),
        value: GUEST_AUTH_VALUE.to_owned(),
    }];
    if let Some(key) = &settings.fixture_key {
        headers.push(Header {
            name: FIXTURE_KEY_HEADER.to_owned(),
            value: key.clone(),
        });
    }
    headers
}

fn read_references(references: &[Reference]) -> Result<(u64, Option<MediaHandle>), Failure> {
    let mut total = 0_u64;
    for reference in references {
        let info = host_media::info(&reference.media)?;
        let mut offset = 0_u64;
        while offset < info.size_bytes {
            let remaining = info.size_bytes - offset;
            let length = u32::try_from(remaining.min(u64::from(READ_CHUNK_BYTES)))
                .map_err(|_| failure("providers.bad_response"))?;
            let chunk = host_media::read(&reference.media, offset, length)?;
            if chunk.is_empty() {
                return Err(failure("providers.bad_response"));
            }
            offset = offset.saturating_add(chunk.len() as u64);
            total = total.saturating_add(chunk.len() as u64);
        }
    }
    Ok((
        total,
        references.first().map(|reference| reference.media.clone()),
    ))
}

fn upload(settings: &Settings, reference: Option<MediaHandle>) -> Result<(), Failure> {
    let Some(url) = settings.endpoint(UPLOAD_PATH) else {
        return Ok(());
    };
    let Some(media) = reference else {
        return Ok(());
    };
    let request = HttpRequest {
        method: Method::Post,
        url,
        headers: request_headers(settings),
        body: Body::Media(media),
        use_bound_auth: true,
    };
    let response = host_http::send(&request)?;
    if !(200..300).contains(&response.status) {
        return Err(failure("providers.server_error"));
    }
    if header_value(&response.headers, UPLOAD_URL_HEADER).is_none() {
        return Err(failure("providers.bad_response"));
    }
    Ok(())
}

#[cfg(feature = "failure-unknown-staging")]
fn staged_result(task: &Task) -> Result<Artifact, Failure> {
    let token = task
        .settings
        .endpoint(DOWNLOAD_PATH)
        .unwrap_or_else(|| format!("{}-staging", mime_type(&task.media_type)));
    Ok(Artifact::Staged(StagedArtifact {
        staging: openflow::plugin::types::StagingHandle { token },
    }))
}

#[cfg(not(feature = "failure-unknown-staging"))]
fn staged_result(task: &Task) -> Result<Artifact, Failure> {
    if task.settings.stage.as_deref() != Some("local")
        && let Some(url) = task.settings.endpoint(DOWNLOAD_PATH)
    {
        let request = HttpRequest {
            method: Method::Get,
            url,
            headers: request_headers(&task.settings),
            body: Body::Empty,
            use_bound_auth: true,
        };
        let response = host_http::send_staged(&request)?;
        if !(200..300).contains(&response.status) {
            return Err(failure("providers.server_error"));
        }
        return Ok(Artifact::Staged(StagedArtifact {
            staging: response.staging,
        }));
    }
    let bytes = artifact_bytes();
    let staging = host_media::stage(task.media_type, mime_type(&task.media_type), &bytes)?;
    Ok(Artifact::Staged(StagedArtifact { staging }))
}

#[cfg(not(feature = "failure-unknown-staging"))]
fn artifact_bytes() -> Vec<u8> {
    let mut bytes = png_prefix();
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    while bytes.len() < ARTIFACT_BYTES {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        bytes.push((state >> 33) as u8);
    }
    bytes
}

#[cfg(not(feature = "failure-unknown-staging"))]
fn png_prefix() -> Vec<u8> {
    let width = 64_u32;
    let height = 64_u32;
    let mut raw = Vec::with_capacity((height * (1 + width * 3)) as usize);
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.push((x * 4) as u8);
            raw.push((y * 4) as u8);
            raw.push(0x40);
        }
    }
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    png_chunk(b"IHDR", &header, &mut png);
    png_chunk(b"IDAT", &zlib_stored(&raw), &mut png);
    png_chunk(b"IEND", &[], &mut png);
    png
}

#[cfg(not(feature = "failure-unknown-staging"))]
fn png_chunk(kind: &[u8; 4], data: &[u8], target: &mut Vec<u8>) {
    target.extend_from_slice(&(data.len() as u32).to_be_bytes());
    target.extend_from_slice(kind);
    target.extend_from_slice(data);
    let mut crc_input = kind.to_vec();
    crc_input.extend_from_slice(data);
    target.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

#[cfg(not(feature = "failure-unknown-staging"))]
fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut zlib = vec![0x78, 0x01];
    let mut position = 0;
    while position < raw.len() {
        let length = (raw.len() - position).min(65_535);
        let last = position + length == raw.len();
        zlib.push(u8::from(last));
        zlib.extend_from_slice(&(length as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(length as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[position..position + length]);
        position += length;
    }
    zlib.extend_from_slice(&adler32(raw).to_be_bytes());
    zlib
}

#[cfg(not(feature = "failure-unknown-staging"))]
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[cfg(not(feature = "failure-unknown-staging"))]
fn adler32(bytes: &[u8]) -> u32 {
    let mut low = 1_u32;
    let mut high = 0_u32;
    for byte in bytes {
        low = (low + u32::from(*byte)) % 65_521;
        high = (high + low) % 65_521;
    }
    (high << 16) | low
}

fn catalog() -> Catalog {
    #[cfg(feature = "failure-malformed-catalog")]
    {
        let descriptor_json = r#"{
          "id": "fake-media-v12",
          "label": "Offline Media 1.2",
          "version": "1.0.0",
          "supportsPrice": true,
          "rules": [{"field": "region", "type": "mystery", "label": "Region"}],
          "models": [{"id": "fake-image", "label": "Fake image", "type": "image"}]
        }"#;
        Catalog {
            descriptor_json: descriptor_json.to_owned(),
            model_schemas_json: "{}".to_owned(),
            legacy_mappings: Vec::new(),
        }
    }
    #[cfg(not(feature = "failure-malformed-catalog"))]
    {
        Catalog {
            descriptor_json: DESCRIPTOR_JSON.to_owned(),
            model_schemas_json: MODEL_SCHEMAS_JSON.to_owned(),
            legacy_mappings: Vec::new(),
        }
    }
}

struct Plugin;

impl LifecycleGuest for Plugin {
    fn activate() -> Result<(), Failure> {
        Ok(())
    }

    fn deactivate() {
        lock_state().tasks.clear();
        DEFERRED_ONCE.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    fn on_host_event(_event: HostEvent) -> Result<(), Failure> {
        Ok(())
    }
}

impl MediaProviderGuest for Plugin {
    fn bind(binding: Binding) -> Result<Catalog, Failure> {
        if binding.provider_id != PROVIDER_ID {
            return Err(failure("providers.unauthorized"));
        }
        *lock_settings() = Settings::from_json(&binding.settings_json);
        Ok(catalog())
    }

    fn generate(request: GenerateRequest) -> Result<Submission, Failure> {
        let Some(expected) = expected_model(&request.media_type) else {
            return Err(failure("providers.unsupported"));
        };
        if request.model_id != expected {
            return Err(failure("providers.invalid_config"));
        }
        if request.reference_order.iter().any(|index| {
            usize::try_from(*index).map_or(true, |position| position >= request.references.len())
        }) {
            return Err(failure("providers.bad_response"));
        }
        let settings = lock_settings().clone();
        if settings.defer_once && !DEFERRED_ONCE.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Ok(Submission::Deferred(Some(1.0)));
        }
        let (total, reference) = read_references(&request.references)?;
        if settings.stage.as_deref() != Some("local") {
            upload(&settings, reference)?;
        }
        let mut state = lock_state();
        state.next_id += 1;
        let remote_id = format!("task-{}", state.next_id);
        state.tasks.insert(
            remote_id.clone(),
            Task {
                media_type: request.media_type.clone(),
                settings,
                polls: 0,
            },
        );
        Ok(Submission::Pending(TaskData {
            remote_id: Some(remote_id),
            extra_json: format!(
                "{{\"refs\":{},\"bytes\":{}}}",
                request.references.len(),
                total
            ),
        }))
    }

    fn resume(task: TaskData) -> Result<Poll, Failure> {
        let Some(remote_id) = task.remote_id else {
            return Err(failure("providers.task_failed"));
        };
        let mut state = lock_state();
        let Some(entry) = state.tasks.get_mut(&remote_id) else {
            return Err(failure("providers.task_failed"));
        };
        entry.polls += 1;
        if entry.polls == 1 {
            return Ok(Poll::Waiting(Some(0.5)));
        }
        let entry = entry.clone();
        state.tasks.remove(&remote_id);
        drop(state);
        Ok(Poll::Completed(vec![staged_result(&entry)?]))
    }

    fn cancel(task: TaskData) -> Result<CancelOutcome, Failure> {
        let Some(remote_id) = task.remote_id else {
            return Ok(CancelOutcome::AlreadyFinished);
        };
        let removed = lock_state().tasks.remove(&remote_id);
        if removed.is_some() {
            Ok(CancelOutcome::Cancelled)
        } else {
            Ok(CancelOutcome::AlreadyFinished)
        }
    }

    fn price(_request: PriceRequest) -> Result<Option<String>, Failure> {
        Ok(Some(PRICE_JSON.to_owned()))
    }

    fn balance() -> Result<Option<String>, Failure> {
        Ok(None)
    }
}

export!(Plugin);
