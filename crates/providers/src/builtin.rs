use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use types::CancellationToken;
use url::Url;

use crate::contracts::*;
use crate::media::{http_client, now_millis};
use logging::Secret;

const PROVIDER_ID: &str = "volcengine";
const DEFAULT_BASE_URL: &str = "https://ark.cn-beijing.volces.com/api/v3/";
const DEFAULT_VIDEO_MODEL: &str = "doubao-seedance-2-5-260628";
const DEFAULT_IMAGE_MODEL: &str = "doubao-seedream-5-5-261028";
const MAX_IMAGE_BYTES: u64 = 30 * 1024 * 1024;
const ASSET_TTL_MILLIS: i64 = 24 * 60 * 60 * 1000;
const DECLARES_REFERENCE_ORDER: bool = true;
const VIDEO_RATIOS: [&str; 7] = ["16:9", "4:3", "1:1", "3:4", "9:16", "21:9", "adaptive"];
const VIDEO_RESOLUTIONS: [&str; 4] = ["480p", "720p", "1080p", "4k"];
const VIDEO_FRAME_RATES: [u64; 1] = [24];
const VIDEO_OUTPUT_FORMATS: [&str; 2] = ["mp4", "mov"];
const IMAGE_RATIOS: [&str; 8] = ["1:1", "4:3", "3:4", "16:9", "9:16", "3:2", "2:3", "21:9"];
const IMAGE_SIZES: [&str; 3] = ["1K", "1.5K", "2K"];
const IMAGE_TIER_1K_MAX_SHORT_SIDE: u32 = 960;
const IMAGE_TIER_1_5K_MAX_SHORT_SIDE: u32 = 1344;
const IMAGE_TIER_2K_MAX_SHORT_SIDE: u32 = 2048;

pub(crate) fn create_builtin(
    config: &MediaProviderConfig,
    secret: Secret<String>,
) -> Result<Option<Arc<dyn MediaProviderPlugin>>, ProviderError> {
    if config.id != PROVIDER_ID {
        return Ok(None);
    }
    Ok(Some(Arc::new(VolcengineAdapter::new(config, secret)?)))
}

struct VolcengineAdapter {
    base_url: Url,
    secret: Arc<Secret<String>>,
    http: reqwest::Client,
    video_model: String,
    image_model: String,
    descriptor: ProviderDescriptor,
}

impl VolcengineAdapter {
    fn new(config: &MediaProviderConfig, secret: Secret<String>) -> Result<Self, ProviderError> {
        let base_url = config
            .settings
            .get("baseUrl")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_BASE_URL);
        let base_url = normalize_base_url(base_url)?;
        let video_model = config
            .settings
            .get("videoModel")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(DEFAULT_VIDEO_MODEL)
            .to_owned();
        let image_model = config
            .settings
            .get("imageModel")
            .and_then(Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .unwrap_or(DEFAULT_IMAGE_MODEL)
            .to_owned();
        let descriptor = descriptor(&video_model, &image_model);
        Ok(Self {
            base_url,
            secret: Arc::new(secret),
            http: http_client()?,
            video_model,
            image_model,
            descriptor,
        })
    }

    fn secret(&self) -> &str {
        self.secret.expose()
    }

    async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
        cancel: &CancellationToken,
        is_submission: bool,
    ) -> Result<Value, ProviderError> {
        self.send_with_status(method, path, body, timeout, cancel, is_submission)
            .await
            .map_err(|(_, error)| error)
    }

    async fn send_with_status(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
        cancel: &CancellationToken,
        is_submission: bool,
    ) -> Result<Value, (Option<u16>, ProviderError)> {
        let url = self.base_url.join(path).map_err(|error| {
            (
                None,
                ProviderError::invalid_config(format!("invalid request url: {error}")),
            )
        })?;
        if cancel.is_cancelled() {
            return Err((None, ProviderError::Cancelled));
        }
        let mut request = self
            .http
            .request(method, url)
            .timeout(timeout)
            .header(reqwest::header::ACCEPT, "application/json");
        if !self.secret().is_empty() {
            let mut auth_value =
                reqwest::header::HeaderValue::from_str(&format!("Bearer {}", self.secret()))
                    .map_err(|_| {
                        (
                            None,
                            ProviderError::invalid_config(
                                "provider secret contains invalid header characters",
                            ),
                        )
                    })?;
            auth_value.set_sensitive(true);
            request = request.header(reqwest::header::AUTHORIZATION, auth_value);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let cancel_error = || {
            if is_submission {
                ProviderError::ResultUnknown { remote_id: None }
            } else {
                ProviderError::Cancelled
            }
        };
        let response = tokio::select! {
            _ = cancel.cancelled() => return Err((None, cancel_error())),
            response = request.send() => response,
        };
        let response = response.map_err(|error| {
            (
                None,
                ProviderError::Network {
                    message: crate::redact::sanitize(&error.to_string(), self.secret()),
                },
            )
        })?;
        let status = response.status();
        if !status.is_success() {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok());
            let text = read_body(response).await;
            return Err((
                Some(status.as_u16()),
                map_status(status.as_u16(), retry_after, &text, self.secret()),
            ));
        }
        let bytes = read_limited_body(
            response,
            64 * 1024 * 1024,
            cancel,
            self.secret(),
            is_submission,
        )
        .await
        .map_err(|error| (None, error))?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|error| {
            (
                None,
                ProviderError::bad_response(crate::redact::sanitize(
                    &format!("provider response is not valid JSON: {error}"),
                    self.secret(),
                )),
            )
        })
    }

    async fn generate_image(
        &self,
        request: ImageRequest,
        context: PluginContext,
    ) -> Result<MediaSubmission, ProviderError> {
        if request.selection.model != self.image_model {
            return Err(ProviderError::unsupported(
                "selected image model is not available",
            ));
        }
        if request
            .negative_prompt
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty())
        {
            return Err(ProviderError::unsupported(
                "this image model does not accept a negative prompt",
            ));
        }
        if request.prompt.trim().is_empty() {
            return Err(ProviderError::invalid_config("image prompt is empty"));
        }
        if request.n.unwrap_or(1) > 1 {
            return Err(ProviderError::unsupported(
                "this image model does not support multiple outputs",
            ));
        }
        if request.images.len() > 10 {
            return Err(ProviderError::invalid_config(
                "image model accepts at most 10 reference images",
            ));
        }
        let output_format = request
            .output_format
            .clone()
            .or_else(|| string_other(&request.selection.other, "output-format"))
            .unwrap_or_else(|| "png".to_owned());
        if !matches!(output_format.as_str(), "png" | "jpeg") {
            return Err(ProviderError::invalid_config(
                "unsupported image output format",
            ));
        }
        let mut body = request.selection.other.clone();
        for key in [
            "response-format",
            "output-format",
            "aspect-ratio",
            "resolution",
            "image-count",
        ] {
            body.remove(key);
        }
        body.insert(
            "model".to_owned(),
            Value::String(request.selection.model.clone()),
        );
        body.insert("prompt".to_owned(), Value::String(request.prompt.clone()));
        let size = request
            .size
            .clone()
            .or_else(|| string_other(&request.selection.other, "size"))
            .unwrap_or_else(|| "2K".to_owned());
        let ratio = request
            .ratio
            .clone()
            .or_else(|| string_other(&request.selection.other, "ratio"));
        let size = image_pixel_size(&size, ratio.as_deref())?.unwrap_or(size);
        body.insert("size".to_owned(), Value::String(size));
        body.insert(
            "output_format".to_owned(),
            Value::String(output_format.clone()),
        );
        let response_format = string_other(&request.selection.other, "response-format")
            .unwrap_or_else(|| "url".to_owned());
        body.insert("response_format".to_owned(), Value::String(response_format));
        body.insert(
            "watermark".to_owned(),
            Value::Bool(
                request
                    .selection
                    .other
                    .get("watermark")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ),
        );
        if !request.images.is_empty() {
            let values = request
                .images
                .iter()
                .map(|image| {
                    ensure_kind(image, MediaType::Image)?;
                    image_url(image, true)
                })
                .collect::<Result<Vec<_>, _>>()?;
            let image = if values.len() == 1 {
                Value::String(values[0].clone())
            } else {
                Value::Array(values.into_iter().map(Value::String).collect())
            };
            body.insert("image".to_owned(), image);
        }
        if let Some(seed) = request.selection.other.get("seed").cloned() {
            body.insert("seed".to_owned(), seed);
        }
        let body_bytes = serde_json::to_vec(&body).map_err(|error| {
            ProviderError::invalid_config(format!("image request serialization failed: {error}"))
        })?;
        if body_bytes.len() as u64 > 64 * 1024 * 1024 {
            return Err(ProviderError::RequestTooLarge {
                budget: RequestBudget::Request,
                limit: 64 * 1024 * 1024,
                size: Some(body_bytes.len() as u64),
                image_index: None,
            });
        }
        let response = self
            .send(
                reqwest::Method::POST,
                "images/generations",
                Some(Value::Object(body)),
                Duration::from_secs(300),
                &context.cancel,
                true,
            )
            .await?;
        let data = response
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| ProviderError::bad_response("image response is missing data"))?;
        if data.is_empty() {
            return Err(ProviderError::bad_response(
                "image response contains no results",
            ));
        }
        let mut assets = Vec::new();
        for (index, item) in data.iter().enumerate() {
            if let Some(error) = item.get("error") {
                let message = error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("image generation failed");
                return Err(ProviderError::task_failed(crate::redact::sanitize(
                    message,
                    self.secret(),
                )));
            }
            if let Some(encoded) = item.get("b64_json").and_then(Value::as_str) {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|_| {
                        ProviderError::bad_response("image response contains invalid base64")
                    })?;
                assets.push(GeneratedMedia::new(
                    index,
                    MediaType::Image,
                    MediaSource::Bytes(bytes),
                    format!("image/{output_format}"),
                ));
                continue;
            }
            let url = item
                .get("url")
                .and_then(Value::as_str)
                .and_then(|value| Url::parse(value).ok())
                .ok_or_else(|| {
                    ProviderError::bad_response("image response item is missing a url")
                })?;
            assets.push(
                GeneratedMedia::new(
                    index,
                    MediaType::Image,
                    MediaSource::Url(url),
                    format!("image/{output_format}"),
                )
                .with_expiry(Some(now_millis() + ASSET_TTL_MILLIS)),
            );
        }
        Ok(MediaSubmission::Complete(assets))
    }

    async fn generate_video(
        &self,
        request: VideoRequest,
        context: PluginContext,
    ) -> Result<MediaSubmission, ProviderError> {
        if request.selection.model != self.video_model {
            return Err(ProviderError::unsupported(
                "selected video model is not available",
            ));
        }
        if request
            .negative_prompt
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty())
        {
            return Err(ProviderError::unsupported(
                "this video model does not accept a negative prompt",
            ));
        }
        if request.prompt.trim().is_empty() {
            return Err(ProviderError::invalid_config("video prompt is empty"));
        }
        validate_reference_markers(&request.prompt, request.reference_order.len())?;
        let has_frames = request.first_frame.is_some() || request.last_frame.is_some();
        if has_frames
            && (!request.images.is_empty()
                || !request.videos.is_empty()
                || !request.audios.is_empty())
        {
            return Err(ProviderError::invalid_config(
                "first and last frames cannot be combined with reference media",
            ));
        }
        let content = video_content(&request, has_frames)?;
        let duration = match request.duration {
            Some(value) if value.fract() == 0.0 => value as i64,
            Some(_) => {
                return Err(ProviderError::invalid_config(
                    "video duration must be whole seconds",
                ));
            }
            None => -1,
        };
        let mut body = request.selection.other.clone();
        for key in ["output-format", "aspect-ratio", "generate-audio", "fps"] {
            body.remove(key);
        }
        if let Some(output_format) = request.selection.other.get("output-format").cloned() {
            body.insert("output_format".to_owned(), output_format);
        }
        body.insert(
            "model".to_owned(),
            Value::String(request.selection.model.clone()),
        );
        body.insert("content".to_owned(), Value::Array(content));
        body.insert(
            "resolution".to_owned(),
            Value::String(request.resolution.unwrap_or_else(|| "720p".to_owned())),
        );
        body.insert(
            "ratio".to_owned(),
            Value::String(request.ratio.unwrap_or_else(|| "adaptive".to_owned())),
        );
        body.insert("duration".to_owned(), Value::from(duration));
        body.insert(
            "generate_audio".to_owned(),
            Value::Bool(request.generate_audio.unwrap_or(true)),
        );
        body.insert(
            "watermark".to_owned(),
            Value::Bool(request.watermark.unwrap_or(false)),
        );
        let response = self
            .send(
                reqwest::Method::POST,
                "contents/generations/tasks",
                Some(Value::Object(body)),
                Duration::from_secs(300),
                &context.cancel,
                true,
            )
            .await?;
        let id = response
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| valid_task_id(id))
            .ok_or_else(|| ProviderError::bad_response("video response is missing a task id"))?;
        let data = ProviderTaskData::new(id).with_extra({
            let mut extra = Map::new();
            extra.insert("kind".to_owned(), Value::String("video".to_owned()));
            extra
        });
        Ok(MediaSubmission::Accepted(data))
    }
}

impl MediaProviderPlugin for VolcengineAdapter {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        if model_id == self.video_model {
            Some(seedance_schema(&self.descriptor.id, model_id))
        } else if model_id == self.image_model {
            Some(seedream_schema(&self.descriptor.id, model_id))
        } else {
            None
        }
    }

    fn adapter_identity(&self) -> &str {
        "volcengine-1"
    }

    fn generate(
        &self,
        request: MediaRequest,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        Box::pin(async move {
            match request {
                MediaRequest::Image(request) => self.generate_image(request, context).await,
                MediaRequest::Video(request) => self.generate_video(request, context).await,
                MediaRequest::Audio(_) => Err(ProviderError::unsupported(
                    "volcengine does not expose audio generation",
                )),
            }
        })
    }

    fn resume(
        &self,
        data: ProviderTaskData,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async move {
            if data.extra.get("kind").and_then(Value::as_str) != Some("video") {
                return Err(ProviderError::unsupported(
                    "volcengine task is not a video task",
                ));
            }
            let Some(remote_id) = data.remote_id.as_deref().filter(|id| valid_task_id(id)) else {
                return Err(ProviderError::bad_response("video task id is invalid"));
            };
            let path = format!("contents/generations/tasks/{remote_id}");
            let response = match self
                .send_with_status(
                    reqwest::Method::GET,
                    &path,
                    None,
                    Duration::from_secs(60),
                    &context.cancel,
                    false,
                )
                .await
            {
                Ok(response) => response,
                Err((Some(404), _)) => {
                    return Ok(MediaPoll::Failed(ProviderError::task_failed(
                        "video task was not found or has expired",
                    )));
                }
                Err((_, error)) => return Err(error),
            };
            match response.get("status").and_then(Value::as_str).unwrap_or("") {
                "queued" | "running" => Ok(MediaPoll::Pending(None)),
                "succeeded" => {
                    let url = response
                        .get("content")
                        .and_then(|content| content.get("video_url"))
                        .and_then(Value::as_str)
                        .and_then(|value| Url::parse(value).ok())
                        .ok_or_else(|| {
                            ProviderError::bad_response("video task is missing its output url")
                        })?;
                    Ok(MediaPoll::Complete(vec![
                        GeneratedMedia::new(
                            0,
                            MediaType::Video,
                            MediaSource::Url(url),
                            "video/mp4",
                        )
                        .with_expiry(Some(now_millis() + ASSET_TTL_MILLIS)),
                    ]))
                }
                "cancelled" => Ok(MediaPoll::Cancelled),
                "failed" | "expired" => {
                    let message = response
                        .get("error")
                        .and_then(|error| error.get("message"))
                        .and_then(Value::as_str)
                        .unwrap_or("video task failed");
                    Ok(MediaPoll::Failed(ProviderError::task_failed(
                        crate::redact::sanitize(message, self.secret()),
                    )))
                }
                other => Ok(MediaPoll::Failed(ProviderError::bad_response(format!(
                    "video task returned unknown status {other}"
                )))),
            }
        })
    }

    fn cancel(
        &self,
        data: ProviderTaskData,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        Box::pin(async move {
            if data.extra.get("kind").and_then(Value::as_str) != Some("video") {
                return Ok(MediaCancel::NotCancellable);
            }
            let Some(remote_id) = data.remote_id.as_deref().filter(|id| valid_task_id(id)) else {
                return Ok(MediaCancel::NotCancellable);
            };
            let path = format!("contents/generations/tasks/{remote_id}");
            match self
                .send_with_status(
                    reqwest::Method::DELETE,
                    &path,
                    None,
                    Duration::from_secs(30),
                    &context.cancel,
                    false,
                )
                .await
            {
                Ok(_) => Ok(MediaCancel::Confirmed),
                Err((Some(404), _)) => Ok(MediaCancel::Confirmed),
                Err((Some(409), _)) => Ok(MediaCancel::NotCancellable),
                Err((_, error)) => Err(error),
            }
        })
    }

    fn price(
        &self,
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        Box::pin(async { Ok(None) })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async {
            Err(ProviderError::unsupported(
                "volcengine does not expose a balance endpoint",
            ))
        })
    }
}

fn video_content(request: &VideoRequest, has_frames: bool) -> Result<Vec<Value>, ProviderError> {
    let mut content = vec![json!({ "type": "text", "text": request.prompt })];
    let mut images = BTreeSet::new();
    let mut videos = BTreeSet::new();
    let mut audios = BTreeSet::new();
    let mut used_first_frame = false;
    let mut used_last_frame = false;
    if uses_reference_order(request) {
        for slot in &request.reference_order {
            match slot {
                ReferenceSlot::Text => {}
                ReferenceSlot::FirstFrame => {
                    if !used_first_frame {
                        let frame = request.first_frame.as_ref().ok_or_else(|| {
                            ProviderError::invalid_config(
                                "video reference order points to a missing first frame",
                            )
                        })?;
                        push_frame(&mut content, frame, "first_frame")?;
                        used_first_frame = true;
                    }
                }
                ReferenceSlot::LastFrame => {
                    if !used_last_frame {
                        let frame = request.last_frame.as_ref().ok_or_else(|| {
                            ProviderError::invalid_config(
                                "video reference order points to a missing last frame",
                            )
                        })?;
                        push_frame(&mut content, frame, "last_frame")?;
                        used_last_frame = true;
                    }
                }
                ReferenceSlot::Media { media_type, index }
                | ReferenceSlot::Role {
                    media_type, index, ..
                } => match media_type {
                    MediaType::Image => {
                        let image = request.images.get(*index).ok_or_else(|| {
                            ProviderError::invalid_config(
                                "video reference order points to a missing image",
                            )
                        })?;
                        if images.insert(*index) {
                            push_image_reference(&mut content, image)?;
                        }
                    }
                    MediaType::Video => {
                        let video = request.videos.get(*index).ok_or_else(|| {
                            ProviderError::invalid_config(
                                "video reference order points to a missing video",
                            )
                        })?;
                        if videos.insert(*index) {
                            push_video_reference(&mut content, video)?;
                        }
                    }
                    MediaType::Audio => {
                        let audio = request.audios.get(*index).ok_or_else(|| {
                            ProviderError::invalid_config(
                                "video reference order points to a missing audio",
                            )
                        })?;
                        if audios.insert(*index) {
                            push_audio_reference(&mut content, audio)?;
                        }
                    }
                },
            }
        }
    }
    if !uses_reference_order(request)
        && let Some(VideoMode::References(references)) = &request.mode
    {
        for reference in references {
            for index in 0..usize::from(reference.count) {
                match reference.media_type {
                    MediaType::Image => {
                        let image = request.images.get(index).ok_or_else(|| {
                            ProviderError::invalid_config(
                                "video reference mode expects more images than provided",
                            )
                        })?;
                        if images.insert(index) {
                            push_image_reference(&mut content, image)?;
                        }
                    }
                    MediaType::Video => {
                        let video = request.videos.get(index).ok_or_else(|| {
                            ProviderError::invalid_config(
                                "video reference mode expects more videos than provided",
                            )
                        })?;
                        if videos.insert(index) {
                            push_video_reference(&mut content, video)?;
                        }
                    }
                    MediaType::Audio => {
                        let audio = request.audios.get(index).ok_or_else(|| {
                            ProviderError::invalid_config(
                                "video reference mode expects more audios than provided",
                            )
                        })?;
                        if audios.insert(index) {
                            push_audio_reference(&mut content, audio)?;
                        }
                    }
                }
            }
        }
    }
    for (index, image) in request.images.iter().enumerate() {
        if images.insert(index) {
            push_image_reference(&mut content, image)?;
        }
    }
    for (index, video) in request.videos.iter().enumerate() {
        if videos.insert(index) {
            push_video_reference(&mut content, video)?;
        }
    }
    for (index, audio) in request.audios.iter().enumerate() {
        if audios.insert(index) {
            push_audio_reference(&mut content, audio)?;
        }
    }
    if has_frames {
        if !used_first_frame && let Some(frame) = &request.first_frame {
            push_frame(&mut content, frame, "first_frame")?;
        }
        if !used_last_frame && let Some(frame) = &request.last_frame {
            push_frame(&mut content, frame, "last_frame")?;
        }
    }
    Ok(content)
}

fn uses_reference_order(request: &VideoRequest) -> bool {
    DECLARES_REFERENCE_ORDER
        && matches!(request.mode, Some(VideoMode::References(_)))
        && !request.reference_order.is_empty()
}

fn push_image_reference(content: &mut Vec<Value>, image: &MediaInput) -> Result<(), ProviderError> {
    ensure_kind(image, MediaType::Image)?;
    content.push(json!({
        "type": "image_url",
        "image_url": { "url": image_url(image, true)? },
        "role": "reference_image",
    }));
    Ok(())
}

fn push_video_reference(content: &mut Vec<Value>, video: &MediaInput) -> Result<(), ProviderError> {
    ensure_kind(video, MediaType::Video)?;
    if !matches!(video.source, MediaInputSource::Url(_)) {
        return Err(ProviderError::unsupported(
            "video references must be public urls",
        ));
    }
    content.push(json!({
        "type": "video_url",
        "video_url": { "url": image_url(video, false)? },
        "role": "reference_video",
    }));
    Ok(())
}

fn push_audio_reference(content: &mut Vec<Value>, audio: &MediaInput) -> Result<(), ProviderError> {
    ensure_kind(audio, MediaType::Audio)?;
    content.push(json!({
        "type": "audio_url",
        "audio_url": { "url": image_url(audio, true)? },
        "role": "reference_audio",
    }));
    Ok(())
}

fn push_frame(
    content: &mut Vec<Value>,
    frame: &MediaInput,
    role: &str,
) -> Result<(), ProviderError> {
    ensure_kind(frame, MediaType::Image)?;
    content.push(json!({
        "type": "image_url",
        "image_url": { "url": image_url(frame, true)? },
        "role": role,
    }));
    Ok(())
}

fn image_pixel_size(size: &str, ratio: Option<&str>) -> Result<Option<String>, ProviderError> {
    let Some(ratio) = ratio else {
        return Ok(None);
    };
    let total_pixels = match size {
        "1K" => 1_048_576.0,
        "1.5K" => 2_359_296.0,
        "2K" => 4_194_304.0,
        _ => return Ok(None),
    };
    let (width_units, height_units) = aspect_ratio_units(ratio)?;
    let width = (total_pixels * width_units / height_units).sqrt();
    let height = width * height_units / width_units;
    let width = round_to_16(width);
    let height = round_to_16(height);
    let pixels = width * height;
    if !(921_600..=8_294_400).contains(&pixels) {
        return Err(ProviderError::invalid_config(
            "image size is outside the model bounds",
        ));
    }
    Ok(Some(format!("{width}x{height}")))
}

fn aspect_ratio_units(ratio: &str) -> Result<(f64, f64), ProviderError> {
    let Some((width, height)) = ratio.split_once(':') else {
        return Err(ProviderError::invalid_config("aspect ratio is not a pair"));
    };
    let width = width.trim().parse::<u64>().map_err(|_| {
        ProviderError::invalid_config("aspect ratio width is not a positive integer")
    })?;
    let height = height.trim().parse::<u64>().map_err(|_| {
        ProviderError::invalid_config("aspect ratio height is not a positive integer")
    })?;
    if width == 0 || height == 0 {
        return Err(ProviderError::invalid_config(
            "aspect ratio terms must be positive",
        ));
    }
    let value = width as f64 / height as f64;
    if !(1.0 / 16.0..=16.0).contains(&value) {
        return Err(ProviderError::invalid_config(
            "aspect ratio is outside the model bounds",
        ));
    }
    Ok((width as f64, height as f64))
}

fn round_to_16(value: f64) -> u64 {
    ((value / 16.0).round() as u64).saturating_mul(16).max(16)
}

fn validate_reference_markers(prompt: &str, slots: usize) -> Result<(), ProviderError> {
    let mut remainder = prompt;
    while let Some(start) = remainder.find("{{ref ") {
        let opened = &remainder[start + "{{ref ".len()..];
        let Some(end) = opened.find("}}") else {
            return Err(ProviderError::invalid_config(
                "video prompt has an unterminated reference marker",
            ));
        };
        let marker = opened[..end].trim();
        let Ok(index) = marker.parse::<usize>() else {
            return Err(ProviderError::invalid_config(
                "video prompt has an invalid reference marker",
            ));
        };
        if index == 0 || index > slots {
            return Err(ProviderError::invalid_config(
                "video prompt references a slot that does not exist",
            ));
        }
        remainder = &opened[end + "}}".len()..];
    }
    Ok(())
}

fn seedance_schema(provider_id: &str, model: &str) -> ModelParameterSchema {
    ModelParameterSchema::new(provider_id, model, "seedance", MediaType::Video)
        .with_parameter(ParameterSpec::new("duration", video_duration_enumeration()))
        .with_parameter(
            ParameterSpec::new("aspect-ratio", string_enumeration(&VIDEO_RATIOS))
                .with_default(Value::String("adaptive".to_owned()))
                .with_creative(CreativeField::AspectRatio),
        )
        .with_parameter(
            ParameterSpec::new("resolution", string_enumeration(&VIDEO_RESOLUTIONS))
                .with_default(Value::String("720p".to_owned()))
                .with_creative(CreativeField::Resolution),
        )
        .with_parameter(
            ParameterSpec::new("fps", number_enumeration(&VIDEO_FRAME_RATES))
                .with_default(Value::from(24u64))
                .with_creative(CreativeField::FramesPerSecond),
        )
        .with_parameter(
            ParameterSpec::new("generate-audio", ParameterValueType::Boolean)
                .with_default(Value::Bool(true)),
        )
        .with_parameter(
            ParameterSpec::new("watermark", ParameterValueType::Boolean)
                .with_default(Value::Bool(false)),
        )
        .with_parameter(
            ParameterSpec::new("output-format", string_enumeration(&VIDEO_OUTPUT_FORMATS))
                .with_default(Value::String("mp4".to_owned())),
        )
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 30))
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceVideo, 10))
        .with_input_role(InputRoleSpec::new(ReferenceRole::AudioReference, 10))
        .with_input_role(InputRoleSpec::single(ReferenceRole::FirstFrame))
        .with_input_role(InputRoleSpec::single(ReferenceRole::LastFrame))
}

fn seedream_schema(provider_id: &str, model: &str) -> ModelParameterSchema {
    ModelParameterSchema::new(provider_id, model, "seedream", MediaType::Image)
        .with_parameter(
            ParameterSpec::new("aspect-ratio", string_enumeration(&IMAGE_RATIOS))
                .with_creative(CreativeField::AspectRatio),
        )
        .with_parameter(
            ParameterSpec::new("resolution", string_enumeration(&IMAGE_SIZES))
                .with_default(Value::String("2K".to_owned()))
                .with_creative(CreativeField::Resolution)
                .with_value_map(image_size_value_map()),
        )
        .with_parameter(
            ParameterSpec::new("output-format", string_enumeration(&["png", "jpeg"]))
                .with_default(Value::String("png".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "image-count",
                ParameterValueType::Integer {
                    minimum: Some(1),
                    maximum: Some(1),
                },
            )
            .with_default(Value::from(1u64)),
        )
        .with_parameter(
            ParameterSpec::new("response-format", string_enumeration(&["url", "b64_json"]))
                .with_default(Value::String("url".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new("watermark", ParameterValueType::Boolean)
                .with_default(Value::Bool(false)),
        )
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 10))
}

fn video_duration_enumeration() -> ParameterValueType {
    let mut values = vec![Value::from(-1i64)];
    values.extend((4u64..=30).map(Value::from));
    ParameterValueType::Enumeration { values }
}

fn string_enumeration(values: &[&str]) -> ParameterValueType {
    ParameterValueType::Enumeration {
        values: values
            .iter()
            .map(|value| Value::String((*value).to_owned()))
            .collect(),
    }
}

fn number_enumeration(values: &[u64]) -> ParameterValueType {
    ParameterValueType::Enumeration {
        values: values.iter().map(|value| Value::from(*value)).collect(),
    }
}

fn image_size_value_map() -> BTreeMap<String, String> {
    let mut map: BTreeMap<String, String> = (1u32..=IMAGE_TIER_2K_MAX_SHORT_SIDE)
        .map(|short_side| {
            let tier = if short_side <= IMAGE_TIER_1K_MAX_SHORT_SIDE {
                "1K"
            } else if short_side <= IMAGE_TIER_1_5K_MAX_SHORT_SIDE {
                "1.5K"
            } else {
                "2K"
            };
            (format!("{short_side}p"), tier.to_owned())
        })
        .collect();
    for tier in IMAGE_SIZES {
        map.insert(tier.to_owned(), tier.to_owned());
    }
    map
}

fn descriptor(video_model: &str, image_model: &str) -> ProviderDescriptor {
    let mut descriptor = ProviderDescriptor::new(PROVIDER_ID, "Volcengine", "1");
    descriptor.icon = None;
    descriptor.readme = Some("providers.rules.volcengine.readme".to_owned());
    descriptor.rules = vec![
        json!({
            "type": "input",
            "field": "apiKey",
            "titleKey": "providers.rules.volcengine.apiKey",
            "value": "",
            "props": { "type": "password", "showPassword": true, "autocomplete": "off" },
            "validate": [{
                "required": true,
                "whitespace": true,
                "messageKey": "providers.rules.volcengine.apiKeyRequired"
            }],
        }),
        json!({
            "type": "input",
            "field": "baseUrl",
            "titleKey": "providers.rules.volcengine.baseUrl",
            "value": DEFAULT_BASE_URL,
            "props": { "autocomplete": "off" },
        }),
        json!({
            "type": "input",
            "field": "videoModel",
            "titleKey": "providers.rules.volcengine.videoModel",
            "value": DEFAULT_VIDEO_MODEL,
        }),
        json!({
            "type": "input",
            "field": "imageModel",
            "titleKey": "providers.rules.volcengine.imageModel",
            "value": DEFAULT_IMAGE_MODEL,
        }),
    ];
    descriptor.timeouts = MediaTimeouts::new(
        Duration::from_secs(300),
        Duration::from_secs(45 * 60),
        Duration::from_secs(120),
    );
    let video_extra = json!({
        "mode": ["text", "singleImage", "multiReference"],
        "referenceOrder": DECLARES_REFERENCE_ORDER,
        "audio": true,
        "durationResolutionMap": [{
            "duration": [4, 5, 6, 8, 10, 12, 15, 20, 30],
            "resolution": ["480p", "720p", "1080p", "4k"],
            "ratio": ["16:9", "4:3", "1:1", "3:4", "9:16", "21:9", "adaptive"],
        }],
    });
    let image_extra = json!({
        "mode": ["text", "singleImage", "multiReference"],
        "imageSizes": ["1K", "1.5K", "2K"],
        "imageRatios": ["1:1", "4:3", "3:4", "16:9", "9:16", "3:2", "2:3", "21:9"],
        "rules": [{
            "type": "select",
            "field": "output_format",
            "titleKey": "providers.rules.volcengine.outputFormat",
            "value": "png",
            "options": [
                { "label": "PNG", "value": "png" },
                { "label": "JPEG", "value": "jpeg" }
            ],
        }],
    });
    descriptor.models = vec![
        ProviderModel::new(video_model, "Seedance 2.5", ProviderModelType::Video)
            .with_extra(as_map(video_extra)),
        ProviderModel::new(image_model, "Seedream 5.5", ProviderModelType::Image)
            .with_extra(as_map(image_extra)),
    ];
    descriptor
}

fn as_map(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn normalize_base_url(value: &str) -> Result<Url, ProviderError> {
    let mut url = Url::parse(value)
        .map_err(|error| ProviderError::invalid_config(format!("invalid base url: {error}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ProviderError::invalid_config(
            "base url must use http or https",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ProviderError::invalid_config(
            "base url must not contain credentials",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ProviderError::invalid_config(
            "base url must not contain a query or fragment",
        ));
    }
    let mut path = url.path().trim_end_matches('/').to_owned();
    path.push('/');
    url.set_path(&path);
    Ok(url)
}

fn valid_task_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn string_other(other: &Map<String, Value>, key: &str) -> Option<String> {
    other.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn ensure_kind(input: &MediaInput, expected: MediaType) -> Result<(), ProviderError> {
    if input.kind() != Some(expected) {
        return Err(ProviderError::invalid_config(
            "media input type does not match its request field",
        ));
    }
    Ok(())
}

fn image_url(input: &MediaInput, allow_inline: bool) -> Result<String, ProviderError> {
    let mime = input
        .mime_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime.is_empty() {
        return Err(ProviderError::invalid_config(
            "media input mime type is empty",
        ));
    }
    match &input.source {
        MediaInputSource::Url(url) => Ok(url.as_str().to_owned()),
        MediaInputSource::Base64(data) => {
            if !allow_inline {
                return Err(ProviderError::unsupported(
                    "this media reference must be a public url",
                ));
            }
            let encoded = data.split_once(',').map(|(_, data)| data).unwrap_or(data);
            if (encoded.len() as u64).div_ceil(4) * 3 > MAX_IMAGE_BYTES {
                return Err(ProviderError::RequestTooLarge {
                    budget: RequestBudget::Images,
                    limit: MAX_IMAGE_BYTES,
                    size: Some((encoded.len() as u64).div_ceil(4) * 3),
                    image_index: None,
                });
            }
            if data.starts_with("data:") {
                Ok(data.clone())
            } else {
                Ok(format!("data:{mime};base64,{data}"))
            }
        }
        MediaInputSource::Bytes(bytes) => {
            if !allow_inline {
                return Err(ProviderError::unsupported(
                    "this media reference must be a public url",
                ));
            }
            if bytes.len() as u64 > MAX_IMAGE_BYTES {
                return Err(ProviderError::RequestTooLarge {
                    budget: RequestBudget::Images,
                    limit: MAX_IMAGE_BYTES,
                    size: Some(bytes.len() as u64),
                    image_index: None,
                });
            }
            Ok(format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            ))
        }
    }
}

async fn read_body(response: reqwest::Response) -> String {
    let mut response = response;
    let mut bytes = Vec::new();
    let read = async {
        while let Some(chunk) = response.chunk().await.ok().flatten() {
            let remaining = 16 * 1024 - bytes.len();
            if remaining == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        }
    };
    if tokio::time::timeout(Duration::from_secs(3), read)
        .await
        .is_err()
    {
        logging::debug!(
            bytes = bytes.len(),
            "providers.timed_out_reading_provider_error_body"
        );
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

async fn read_limited_body(
    response: reqwest::Response,
    limit: u64,
    cancel: &CancellationToken,
    secret: &str,
    cancel_unknown: bool,
) -> Result<Vec<u8>, ProviderError> {
    let mut response = response;
    let mut bytes = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => {
                if cancel_unknown {
                    return Err(ProviderError::ResultUnknown { remote_id: None });
                }
                return Err(ProviderError::Cancelled);
            }
            chunk = response.chunk() => chunk,
        };
        let chunk = chunk.map_err(|error| ProviderError::Network {
            message: crate::redact::sanitize(&error.to_string(), secret),
        })?;
        let Some(chunk) = chunk else {
            break;
        };
        if bytes.len() as u64 + chunk.len() as u64 > limit {
            return Err(ProviderError::RequestTooLarge {
                budget: RequestBudget::Upstream,
                limit,
                size: Some(bytes.len() as u64 + chunk.len() as u64),
                image_index: None,
            });
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn map_status(status: u16, retry_after: Option<u64>, body: &str, secret: &str) -> ProviderError {
    let message = error_message(body, secret);
    match status {
        401 | 403 => ProviderError::Unauthorized { status },
        402 => ProviderError::InsufficientBalance { status },
        413 => ProviderError::RequestTooLarge {
            budget: RequestBudget::Upstream,
            limit: 64 * 1024 * 1024,
            size: None,
            image_index: None,
        },
        429 => ProviderError::RateLimited {
            retry_after_seconds: retry_after,
        },
        500..=599 => ProviderError::Server { status },
        _ => ProviderError::bad_response(message),
    }
}

fn error_message(body: &str, secret: &str) -> String {
    let text = match serde_json::from_str::<Value>(body) {
        Ok(value) => value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .or_else(|| value.get("message").and_then(Value::as_str))
            .map(str::to_owned)
            .unwrap_or_else(|| body.to_owned()),
        Err(_) => body.to_owned(),
    };
    crate::redact::sanitize(&text, secret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_pixel_size_converts_tiers_at_the_creative_ratio() {
        assert_eq!(
            image_pixel_size("1.5K", Some("16:9")).unwrap(),
            Some("2048x1152".to_owned())
        );
        assert_eq!(
            image_pixel_size("2K", Some("21:9")).unwrap(),
            Some("3136x1344".to_owned())
        );
        assert_eq!(image_pixel_size("1K", None).unwrap(), None);
        assert_eq!(image_pixel_size("1024x1024", Some("16:9")).unwrap(), None);
    }

    #[test]
    fn seedream_resolution_accepts_declared_tiers() {
        let schema = seedream_schema(PROVIDER_ID, DEFAULT_IMAGE_MODEL);
        for tier in IMAGE_SIZES {
            let resolved =
                schema.resolve(&CreativeValues::new().with_resolution(tier), &Map::new());
            assert!(resolved.diagnostics.is_empty(), "{tier}");
            assert_eq!(
                resolved.values.get("resolution").and_then(Value::as_str),
                Some(tier),
                "{tier}"
            );
        }
    }

    #[test]
    fn image_pixel_size_rejects_unexpressible_ratios() {
        assert!(image_pixel_size("2K", Some("32:1")).is_err());
        assert!(image_pixel_size("2K", Some("16:0")).is_err());
        assert!(image_pixel_size("2K", Some("wide")).is_err());
    }

    #[test]
    fn reference_markers_must_resolve_to_declared_slots() {
        assert!(validate_reference_markers("use {{ref 1}} and {{ref 2}}", 2).is_ok());
        assert!(validate_reference_markers("no markers", 0).is_ok());
        assert!(validate_reference_markers("use {{ref 3}}", 2).is_err());
        assert!(validate_reference_markers("use {{ref 0}}", 2).is_err());
        assert!(validate_reference_markers("use {{ref one}}", 2).is_err());
        assert!(validate_reference_markers("use {{ref 1", 2).is_err());
    }
}
