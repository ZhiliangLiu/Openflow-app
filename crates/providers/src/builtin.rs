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
    ) -> Result<Value, ProviderError> {
        let url = self.base_url.join(path).map_err(|error| {
            ProviderError::invalid_config(format!("invalid request url: {error}"))
        })?;
        let mut request = self
            .http
            .request(method, url)
            .timeout(timeout)
            .header(reqwest::header::ACCEPT, "application/json");
        if !self.secret().is_empty() {
            request = request.bearer_auth(self.secret());
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            response = request.send() => response,
        };
        let response = response.map_err(|error| ProviderError::Network {
            message: crate::redact::sanitize(&error.to_string(), self.secret()),
        })?;
        let status = response.status();
        if !status.is_success() {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok());
            let text = read_body(response).await;
            return Err(map_status(
                status.as_u16(),
                retry_after,
                &text,
                self.secret(),
            ));
        }
        let bytes = read_limited_body(response, 64 * 1024 * 1024, cancel).await?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|error| {
            ProviderError::bad_response(crate::redact::sanitize(
                &format!("provider response is not valid JSON: {error}"),
                self.secret(),
            ))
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
            .or_else(|| string_other(&request.selection.other, "output_format"))
            .unwrap_or_else(|| "png".to_owned());
        if !matches!(output_format.as_str(), "png" | "jpeg") {
            return Err(ProviderError::invalid_config(
                "unsupported image output format",
            ));
        }
        let mut body = request.selection.other.clone();
        body.insert(
            "model".to_owned(),
            Value::String(request.selection.model.clone()),
        );
        body.insert("prompt".to_owned(), Value::String(request.prompt.clone()));
        body.insert(
            "size".to_owned(),
            Value::String(
                request
                    .size
                    .clone()
                    .or_else(|| string_other(&request.selection.other, "size"))
                    .unwrap_or_else(|| "2K".to_owned()),
            ),
        );
        body.insert(
            "output_format".to_owned(),
            Value::String(output_format.clone()),
        );
        body.insert(
            "response_format".to_owned(),
            Value::String(
                string_other(&request.selection.other, "response_format")
                    .unwrap_or_else(|| "url".to_owned()),
            ),
        );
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
        if request.prompt.trim().is_empty() {
            return Err(ProviderError::invalid_config("video prompt is empty"));
        }
        let mut content = vec![json!({ "type": "text", "text": request.prompt })];
        let has_frames = request.first_frame.is_some() || request.last_frame.is_some();
        if has_frames {
            if !request.images.is_empty()
                || !request.videos.is_empty()
                || !request.audios.is_empty()
            {
                return Err(ProviderError::invalid_config(
                    "first and last frames cannot be combined with reference media",
                ));
            }
            if let Some(frame) = &request.first_frame {
                ensure_kind(frame, MediaType::Image)?;
                content.push(json!({
                    "type": "image_url",
                    "image_url": { "url": image_url(frame, true)? },
                    "role": "first_frame",
                }));
            }
            if let Some(frame) = &request.last_frame {
                ensure_kind(frame, MediaType::Image)?;
                content.push(json!({
                    "type": "image_url",
                    "image_url": { "url": image_url(frame, true)? },
                    "role": "last_frame",
                }));
            }
        } else {
            for image in &request.images {
                ensure_kind(image, MediaType::Image)?;
                content.push(json!({
                    "type": "image_url",
                    "image_url": { "url": image_url(image, true)? },
                    "role": "reference_image",
                }));
            }
            for video in &request.videos {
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
            }
            for audio in &request.audios {
                ensure_kind(audio, MediaType::Audio)?;
                content.push(json!({
                    "type": "audio_url",
                    "audio_url": { "url": image_url(audio, true)? },
                    "role": "reference_audio",
                }));
            }
        }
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
                Duration::from_secs(120),
                &context.cancel,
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
                .send(
                    reqwest::Method::GET,
                    &path,
                    None,
                    Duration::from_secs(60),
                    &context.cancel,
                )
                .await
            {
                Ok(response) => response,
                Err(ProviderError::Server { status: 404 }) => {
                    return Ok(MediaPoll::Failed(ProviderError::task_failed(
                        "video task was not found or has expired",
                    )));
                }
                Err(error) => return Err(error),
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
                .send(
                    reqwest::Method::DELETE,
                    &path,
                    None,
                    Duration::from_secs(30),
                    &context.cancel,
                )
                .await
            {
                Ok(_) => Ok(MediaCancel::Confirmed),
                Err(ProviderError::Server { status: 404 }) => Ok(MediaCancel::Confirmed),
                Err(ProviderError::Server { status: 409 }) => Ok(MediaCancel::NotCancellable),
                Err(error) => Err(error),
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

fn descriptor(video_model: &str, image_model: &str) -> ProviderDescriptor {
    let mut descriptor = ProviderDescriptor::new(PROVIDER_ID, "火山方舟", "1");
    descriptor.icon = None;
    descriptor.readme = Some(
        "火山方舟 Seedance 与 Seedream。API Key 来自方舟控制台；沙箱或自建网关可通过服务地址和模型 ID 覆盖。"
            .to_owned(),
    );
    descriptor.rules = vec![
        json!({
            "type": "input",
            "field": "apiKey",
            "title": "API Key",
            "value": "",
            "props": { "type": "password", "showPassword": true, "autocomplete": "off" },
            "validate": [{ "required": true, "whitespace": true, "message": "请填写火山方舟 API Key" }],
        }),
        json!({
            "type": "input",
            "field": "baseUrl",
            "title": "服务地址",
            "value": DEFAULT_BASE_URL,
            "props": { "autocomplete": "off" },
        }),
        json!({
            "type": "input",
            "field": "videoModel",
            "title": "Seedance 模型 ID",
            "value": DEFAULT_VIDEO_MODEL,
        }),
        json!({
            "type": "input",
            "field": "imageModel",
            "title": "Seedream 模型 ID",
            "value": DEFAULT_IMAGE_MODEL,
        }),
    ];
    descriptor.timeouts = MediaTimeouts {
        submit: Duration::from_secs(300),
        task: Duration::from_secs(45 * 60),
        download: Duration::from_secs(120),
    };
    let video_extra = json!({
        "mode": ["text", "singleImage", "multiReference"],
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
            "title": "输出格式",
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
    let _ = tokio::time::timeout(Duration::from_secs(3), read).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

async fn read_limited_body(
    response: reqwest::Response,
    limit: u64,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, ProviderError> {
    let mut response = response;
    let mut bytes = Vec::new();
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            chunk = response.chunk() => chunk,
        };
        let chunk = chunk.map_err(|error| ProviderError::Network {
            message: error.to_string(),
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
        404 => ProviderError::Server { status },
        409 => ProviderError::Server { status },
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
