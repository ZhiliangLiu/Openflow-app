use std::collections::BTreeSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::stream::BoxStream;
use serde_json::Value;
use tokio::time::sleep;
use types::{CancellationToken, StageCode, TaskEvent, TaskId, TaskProgress};

use crate::contracts::*;

const MAX_MEDIA_BYTES: u64 = 100 * 1024 * 1024;

pub(crate) fn http_client() -> Result<reqwest::Client, ProviderError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| ProviderError::Network {
            message: error.to_string(),
        })
}

fn registered(
    client: &MediaClient,
    provider_id: &str,
) -> Option<(
    std::sync::Arc<dyn MediaProviderPlugin>,
    ProviderDescriptor,
    String,
)> {
    let provider = client.registry.get(provider_id)?;
    let adapter = provider.adapter.clone();
    let descriptor = adapter.descriptor();
    Some((
        adapter,
        descriptor,
        provider.config.connection_revision.clone(),
    ))
}

pub(crate) fn generate(
    client: MediaClient,
    task_id: TaskId,
    request: MediaRequest,
    cancel: CancellationToken,
) -> BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>> {
    Box::pin(async_stream::stream! {
        yield TaskEvent::Started { task_id: task_id.clone() };
        let selection = request.selection().clone();
        let media_type = request.media_type();
        logging::info!(task_id = %task_id, provider_id = %selection.provider_id, media_type = media_type.as_str(), "media task started");
        let Some((adapter, descriptor, connection_revision)) = registered(&client, &selection.provider_id) else {
            yield failed(&task_id, ProviderError::unsupported("media provider is not registered"));
            return;
        };
        if let Err(error) = validate_request(&descriptor, &request) {
            yield failed(&task_id, error);
            return;
        }
        let mut checkpoint = MediaCheckpoint::prepared(
            descriptor.id.clone(),
            adapter.adapter_identity().to_owned(),
            connection_revision,
        );
        if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
            yield failed(&task_id, error);
            return;
        }
        let context = PluginContext::new(Some(task_id.clone()), cancel.clone());
        let generated = tokio::time::timeout(
            descriptor.timeouts.submit,
            adapter.generate(request, context),
        ).await;
        let submission = match generated {
            Ok(Ok(submission)) => submission,
            Ok(Err(error)) => {
                yield generate_error(&task_id, error);
                return;
            }
            Err(_) => {
                yield result_unknown(&task_id, ProviderError::ResultUnknown { remote_id: None });
                return;
            }
        };
        match submission {
            MediaSubmission::Complete(assets) => {
                if let Err(error) = validate_assets(&assets, media_type) {
                    yield failed(&task_id, error);
                    return;
                }
                checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
                checkpoint.asset_count = Some(assets.len());
                checkpoint.assets = checkpoint_assets(&assets);
                if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
                    logging::warn!(task_id = %task_id, error.code = error.code(), "media result checkpoint write failed");
                }
                match finish_assets(&client, &task_id, assets, &BTreeSet::new(), &cancel).await {
                    Ok(output) => yield succeeded(&task_id, output),
                    Err(error) => yield finish_error(&task_id, error),
                }
            }
            MediaSubmission::Accepted(data) => {
                if let Err(error) = validate_task_data(&data) {
                    let cancel_context = PluginContext::new(Some(task_id.clone()), cancel.clone());
                    match adapter.cancel(data.clone(), cancel_context).await {
                        Ok(MediaCancel::Confirmed) => {
                            yield failed(&task_id, error);
                            return;
                        }
                        Ok(MediaCancel::NotCancellable) | Err(_) => {
                            yield result_unknown(&task_id, error);
                            return;
                        }
                    }
                }
                checkpoint.stage = Some(SubmissionStage::Accepted);
                checkpoint.provider_data = Some(data.clone());
                if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
                    logging::warn!(task_id = %task_id, error.code = error.code(), "media acceptance checkpoint write failed");
                    let cancel_context = PluginContext::new(Some(task_id.clone()), cancel.clone());
                    match adapter.cancel(data.clone(), cancel_context).await {
                        Ok(MediaCancel::Confirmed) => {
                            yield cancelled(&task_id);
                            return;
                        }
                        Ok(MediaCancel::NotCancellable) | Err(_) => {
                            yield result_unknown(&task_id, ProviderError::ResultUnknown {
                                remote_id: remote_id(&data),
                            });
                            return;
                        }
                    }
                }
                let mut stage = PollStage::new(descriptor.timeouts.task, cancel.clone());
                loop {
                    if cancel.is_cancelled() {
                        yield result_unknown(&task_id, ProviderError::Cancelled);
                        return;
                    }
                    if stage.expired() {
                        yield result_unknown(&task_id, ProviderError::ResultUnknown {
                            remote_id: remote_id(&data),
                        });
                        return;
                    }
                    let context = PluginContext::new(Some(task_id.clone()), cancel.clone());
                    match adapter.resume(data.clone(), context).await {
                        Ok(MediaPoll::Pending(fraction)) => {
                            let mut progress = TaskProgress::new(task_id.clone())
                                .with_stage(StageCode::from_static("providers.polling"));
                            if let Some(fraction) = fraction {
                                progress = progress.with_fraction(f64::from(fraction));
                            }
                            yield TaskEvent::Progress(progress);
                            if stage.sleep_next().await == PollWait::Cancelled {
                                yield result_unknown(&task_id, ProviderError::Cancelled);
                                return;
                            }
                        }
                        Ok(MediaPoll::Complete(assets)) => {
                            if let Err(error) = validate_assets(&assets, media_type) {
                                yield failed(&task_id, error);
                                return;
                            }
                            checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
                            checkpoint.asset_count = Some(assets.len());
                            checkpoint.assets = checkpoint_assets(&assets);
                            if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
                                logging::warn!(task_id = %task_id, error.code = error.code(), "media result checkpoint write failed");
                            }
                            match finish_assets(&client, &task_id, assets, &BTreeSet::new(), &cancel).await {
                                Ok(output) => yield succeeded(&task_id, output),
                                Err(error) => yield finish_error(&task_id, error),
                            }
                            return;
                        }
                        Ok(MediaPoll::Failed(error)) => {
                            yield poll_failed(&task_id, error);
                            return;
                        }
                        Ok(MediaPoll::Cancelled) => {
                            yield cancelled(&task_id);
                            return;
                        }
                        Err(ProviderError::Cancelled) => {
                            if cancel.is_cancelled() {
                                yield result_unknown(&task_id, ProviderError::Cancelled);
                            } else {
                                yield cancelled(&task_id);
                            }
                            return;
                        }
                        Err(error) if error.retryable() => {
                            if stage.sleep_next().await == PollWait::Cancelled {
                                yield result_unknown(&task_id, ProviderError::Cancelled);
                                return;
                            }
                        }
                        Err(error) => {
                            if error.is_local() {
                                yield failed(&task_id, error);
                            } else {
                                yield result_unknown(&task_id, error);
                            }
                            return;
                        }
                    }
                }
            }
        }
    })
}

pub(crate) fn resume(
    client: MediaClient,
    task_id: TaskId,
    mut checkpoint: MediaCheckpoint,
    verified_indices: BTreeSet<usize>,
    cancel: CancellationToken,
) -> BoxStream<'static, TaskEvent<Vec<GeneratedMedia>>> {
    if checkpoint.version == 0 {
        for (index, asset) in checkpoint.assets.iter_mut().enumerate() {
            asset.index = index;
        }
    }
    Box::pin(async_stream::stream! {
        yield TaskEvent::Started { task_id: task_id.clone() };
        if checkpoint.version > 1 {
            yield failed(&task_id, ProviderError::invalid_config(
                "checkpoint version is newer than this build supports",
            ));
            return;
        }
        let Some((adapter, descriptor, connection_revision)) = registered(&client, &checkpoint.provider_id) else {
            yield failed(&task_id, ProviderError::unsupported("media provider is not registered"));
            return;
        };
        if checkpoint.adapter_identity != adapter.adapter_identity()
            || checkpoint.connection_revision != connection_revision
        {
            yield failed(&task_id, ProviderError::invalid_config(
                "checkpoint adapter identity or connection revision changed",
            ));
            return;
        }
        if let (Some(asset_count), true) = (checkpoint.asset_count, !verified_indices.is_empty())
            && verified_indices.iter().any(|index| *index >= asset_count) {
                yield failed(&task_id, ProviderError::invalid_config(
                    "verified asset index is outside the checkpoint asset count",
                ));
                return;
            }
        if checkpoint.effective_stage() == SubmissionStage::Prepared
            && checkpoint.assets.is_empty()
        {
            yield failed(&task_id, ProviderError::NotSubmitted);
            return;
        }
        if let Some(count) = checkpoint.asset_count
            && (checkpoint.assets.len() > count
                || checkpoint.assets.iter().any(|asset| asset.index >= count))
        {
            yield failed(&task_id, ProviderError::invalid_config(
                "checkpoint asset indexes are outside the recorded count",
            ));
            return;
        }
        if let Some(asset_count) = checkpoint.asset_count
            && !verified_indices.is_empty()
            && verified_indices.len() == asset_count
            && verified_indices.iter().all(|index| *index < asset_count)
        {
            yield succeeded(&task_id, Vec::new());
            return;
        }
        if !checkpoint.assets.is_empty() {
            let assets = assets_from_checkpoint(&checkpoint);
            match finish_assets(&client, &task_id, assets, &verified_indices, &cancel).await {
                Ok(output) => yield succeeded(&task_id, output),
                Err(error) => yield finish_error(&task_id, error),
            }
            return;
        }
        let Some(data) = checkpoint.provider_data.clone() else {
            yield failed(&task_id, ProviderError::NotSubmitted);
            return;
        };
        let mut stage = PollStage::new(descriptor.timeouts.task, cancel.clone());
        loop {
            if cancel.is_cancelled() {
                yield result_unknown(&task_id, ProviderError::Cancelled);
                return;
            }
            if stage.expired() {
                yield result_unknown(&task_id, ProviderError::ResultUnknown {
                    remote_id: remote_id(&data),
                });
                return;
            }
            let context = PluginContext::new(Some(task_id.clone()), cancel.clone());
            match adapter.resume(data.clone(), context).await {
                Ok(MediaPoll::Pending(fraction)) => {
                    let mut progress = TaskProgress::new(task_id.clone())
                        .with_stage(StageCode::from_static("providers.polling"));
                    if let Some(fraction) = fraction {
                        progress = progress.with_fraction(f64::from(fraction));
                    }
                    yield TaskEvent::Progress(progress);
                    if stage.sleep_next().await == PollWait::Cancelled {
                        yield result_unknown(&task_id, ProviderError::Cancelled);
                        return;
                    }
                }
                Ok(MediaPoll::Complete(assets)) => {
                    let mut updated = checkpoint.clone();
                    updated.stage = Some(SubmissionStage::ResultsAvailable);
                    updated.asset_count = Some(assets.len());
                    updated.assets = checkpoint_assets(&assets);
                    if let Err(error) = client.checkpoints.save(&task_id, &updated).await {
                        logging::warn!(task_id = %task_id, error.code = error.code(), "media result checkpoint write failed");
                    }
                    match finish_assets(&client, &task_id, assets, &verified_indices, &cancel).await {
                        Ok(output) => yield succeeded(&task_id, output),
                        Err(error) => yield finish_error(&task_id, error),
                    }
                    return;
                }
                Ok(MediaPoll::Failed(error)) => {
                    yield poll_failed(&task_id, error);
                    return;
                }
                Ok(MediaPoll::Cancelled) => {
                    yield cancelled(&task_id);
                    return;
                }
                Err(error) if error.retryable() => {
                    if stage.sleep_next().await == PollWait::Cancelled {
                        yield result_unknown(&task_id, ProviderError::Cancelled);
                        return;
                    }
                }
                Err(error) => {
                    if error.is_local() {
                        yield failed(&task_id, error);
                    } else {
                        yield result_unknown(&task_id, error);
                    }
                    return;
                }
            }
        }
    })
}

pub(crate) async fn price(
    client: &MediaClient,
    request: PriceRequest,
    cancel: CancellationToken,
) -> Result<Option<ProviderPrice>, ProviderError> {
    let Some(provider) = client.registry.get(&request.provider_id) else {
        return Err(ProviderError::unsupported(
            "media provider is not registered",
        ));
    };
    let adapter = provider.adapter.clone();
    let context = PluginContext::new(None, cancel);
    adapter.price(request, context).await
}

pub(crate) async fn balance(
    client: &MediaClient,
    provider_id: &str,
    cancel: CancellationToken,
) -> Result<ProviderBalance, ProviderError> {
    let Some(provider) = client.registry.get(provider_id) else {
        return Err(ProviderError::unsupported(
            "media provider is not registered",
        ));
    };
    let adapter = provider.adapter.clone();
    let context = PluginContext::new(None, cancel);
    adapter.balance(context).await
}

fn validate_assets(assets: &[GeneratedMedia], media_type: MediaType) -> Result<(), ProviderError> {
    let mut seen = BTreeSet::new();
    for asset in assets {
        if asset.kind != media_type {
            return Err(ProviderError::bad_response(
                "media provider returned an unexpected media type",
            ));
        }
        if !seen.insert(asset.index) {
            return Err(ProviderError::bad_response(
                "media provider returned duplicate result indexes",
            ));
        }
    }
    Ok(())
}

fn validate_request(
    descriptor: &ProviderDescriptor,
    request: &MediaRequest,
) -> Result<(), ProviderError> {
    let selection = request.selection();
    let media_type = request.media_type();
    let Some(model) = descriptor
        .models
        .iter()
        .find(|model| model.id == selection.model)
    else {
        return Err(ProviderError::unsupported(
            "selected media model is not available",
        ));
    };
    if model.model_type.media_type() != Some(media_type) {
        return Err(ProviderError::unsupported(
            "selected media model does not match the request type",
        ));
    }
    if request.prompt().trim().is_empty() && media_type != MediaType::Audio {
        return Err(ProviderError::invalid_config("media prompt is empty"));
    }
    Ok(())
}

fn checkpoint_assets(assets: &[GeneratedMedia]) -> Vec<CheckpointAsset> {
    assets
        .iter()
        .filter_map(|asset| match &asset.source {
            MediaSource::Url(url) => {
                let mut checkpoint =
                    CheckpointAsset::new(asset.index, url.clone(), asset.mime_type.clone());
                checkpoint.media_type = Some(asset.kind);
                checkpoint.expires_at = asset.expires_at;
                Some(checkpoint)
            }
            MediaSource::Bytes(_) => None,
        })
        .collect()
}

fn assets_from_checkpoint(checkpoint: &MediaCheckpoint) -> Vec<GeneratedMedia> {
    let mut assets = checkpoint
        .assets
        .iter()
        .map(|asset| {
            let kind = asset
                .media_type
                .or_else(|| media_type_from_mime(&asset.mime_type))
                .unwrap_or(MediaType::Image);
            GeneratedMedia::new(
                asset.index,
                kind,
                MediaSource::Url(asset.url.clone()),
                asset.mime_type.clone(),
            )
            .with_expiry(asset.expires_at)
        })
        .collect::<Vec<_>>();
    assets.sort_by_key(|asset| asset.index);
    assets
}

async fn finish_assets(
    client: &MediaClient,
    task_id: &TaskId,
    assets: Vec<GeneratedMedia>,
    verified_indices: &BTreeSet<usize>,
    cancel: &CancellationToken,
) -> Result<Vec<GeneratedMedia>, ProviderError> {
    if assets.is_empty() {
        return Err(ProviderError::bad_response(
            "media provider returned no results",
        ));
    }
    let mut seen = BTreeSet::new();
    let mut ordered = assets;
    ordered.sort_by_key(|asset| asset.index);
    let mut output = Vec::new();
    for asset in ordered {
        if !seen.insert(asset.index) {
            return Err(ProviderError::bad_response(
                "media provider returned duplicate result indexes",
            ));
        }
        if verified_indices.contains(&asset.index) {
            continue;
        }
        let GeneratedMedia {
            index,
            kind,
            source,
            mime_type,
            expires_at,
        } = asset;
        if media_type_from_mime(&mime_type) != Some(kind) {
            return Err(ProviderError::bad_response(
                "media result mime type does not match its media type",
            ));
        }
        let source = match source {
            MediaSource::Bytes(bytes) => {
                if bytes.is_empty() || bytes.len() as u64 > MAX_MEDIA_BYTES {
                    return Err(ProviderError::bad_response("media result size is invalid"));
                }
                MediaSource::Bytes(bytes)
            }
            MediaSource::Url(url) => {
                let (bytes, mime) =
                    download_asset(client, task_id, &url, &mime_type, cancel).await?;
                output.push(GeneratedMedia {
                    index,
                    kind,
                    source: MediaSource::Bytes(bytes),
                    mime_type: mime,
                    expires_at,
                });
                continue;
            }
        };
        output.push(GeneratedMedia {
            index,
            kind,
            source,
            mime_type,
            expires_at,
        });
    }
    Ok(output)
}

async fn download_asset(
    client: &MediaClient,
    task_id: &TaskId,
    url: &url::Url,
    expected_mime: &str,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, String), ProviderError> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.scheme() == "http" && !is_loopback(url)
    {
        return Err(ProviderError::bad_response("media asset url is invalid"));
    }
    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        response = client
            .http
            .get(url.clone())
            .timeout(Duration::from_secs(120))
            .send() => response.map_err(|error| ProviderError::Network {
                message: crate::redact::sanitize(&error.to_string(), ""),
            })?,
    };
    if !response.status().is_success() {
        return Err(ProviderError::bad_response(format!(
            "media asset download failed with status {}",
            response.status().as_u16()
        )));
    }
    if let Some(length) = response.content_length()
        && length > MAX_MEDIA_BYTES
    {
        return Err(ProviderError::RequestTooLarge {
            budget: RequestBudget::Upstream,
            limit: MAX_MEDIA_BYTES,
            size: Some(length),
            image_index: None,
        });
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or(expected_mime)
        .to_owned();
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| ProviderError::Network {
            message: error.to_string(),
        })?
    {
        if bytes.len() as u64 + chunk.len() as u64 > MAX_MEDIA_BYTES {
            return Err(ProviderError::RequestTooLarge {
                budget: RequestBudget::Upstream,
                limit: MAX_MEDIA_BYTES,
                size: Some(bytes.len() as u64 + chunk.len() as u64),
                image_index: None,
            });
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return Err(ProviderError::bad_response("media asset download is empty"));
    }
    let mime = content_type.split(';').next().unwrap_or("").trim();
    if let (Some(actual), Some(expected)) = (
        media_type_from_mime(mime),
        media_type_from_mime(expected_mime),
    ) {
        if actual != expected {
            return Err(ProviderError::bad_response(
                "media asset content type does not match its media type",
            ));
        }
    } else if !mime.is_empty()
        && mime != "application/octet-stream"
        && !expected_mime.is_empty()
        && !mime.eq_ignore_ascii_case(expected_mime)
    {
        logging::debug!(task_id = %task_id, expected = expected_mime, actual = mime, "media asset content type differs");
    }
    let mime = if mime.is_empty() || mime.eq_ignore_ascii_case("application/octet-stream") {
        expected_mime.to_owned()
    } else {
        mime.to_ascii_lowercase()
    };
    Ok((bytes, mime))
}

fn is_loopback(url: &url::Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1"))
}

fn media_type_from_mime(mime: &str) -> Option<MediaType> {
    let mime = mime.split(';').next()?.trim().to_ascii_lowercase();
    if mime.starts_with("image/") {
        Some(MediaType::Image)
    } else if mime.starts_with("video/") {
        Some(MediaType::Video)
    } else if mime.starts_with("audio/") {
        Some(MediaType::Audio)
    } else {
        None
    }
}

fn failed(task_id: &TaskId, error: ProviderError) -> TaskEvent<Vec<GeneratedMedia>> {
    logging::warn!(task_id = %task_id, error.code = error.code(), "media task failed");
    TaskEvent::Failed {
        task_id: task_id.clone(),
        error: error.into(),
    }
}

fn result_unknown(task_id: &TaskId, error: ProviderError) -> TaskEvent<Vec<GeneratedMedia>> {
    logging::warn!(task_id = %task_id, error.code = error.code(), "media task result unknown");
    TaskEvent::ResultUnknown {
        task_id: task_id.clone(),
        error: error.into(),
    }
}

fn succeeded(task_id: &TaskId, output: Vec<GeneratedMedia>) -> TaskEvent<Vec<GeneratedMedia>> {
    logging::info!(task_id = %task_id, items = output.len(), "media task succeeded");
    TaskEvent::Succeeded {
        task_id: task_id.clone(),
        output,
    }
}

fn cancelled(task_id: &TaskId) -> TaskEvent<Vec<GeneratedMedia>> {
    logging::info!(task_id = %task_id, "media task cancelled");
    TaskEvent::Cancelled {
        task_id: task_id.clone(),
    }
}

fn generate_error(task_id: &TaskId, error: ProviderError) -> TaskEvent<Vec<GeneratedMedia>> {
    match error {
        ProviderError::Cancelled => TaskEvent::Cancelled {
            task_id: task_id.clone(),
        },
        ProviderError::TaskFailed { .. } => failed(task_id, error),
        error if error.is_local() => failed(task_id, error),
        error => result_unknown(task_id, error),
    }
}

fn finish_error(task_id: &TaskId, error: ProviderError) -> TaskEvent<Vec<GeneratedMedia>> {
    match error {
        ProviderError::Cancelled | ProviderError::ResultUnknown { .. } => {
            result_unknown(task_id, error)
        }
        error => failed(task_id, error),
    }
}

fn poll_failed(task_id: &TaskId, error: ProviderError) -> TaskEvent<Vec<GeneratedMedia>> {
    match error {
        ProviderError::ResultUnknown { .. } => result_unknown(task_id, error),
        error => failed(task_id, error),
    }
}

fn validate_task_data(data: &ProviderTaskData) -> Result<(), ProviderError> {
    let encoded = serde_json::to_vec(data).map_err(|error| {
        ProviderError::invalid_config(format!("task data serialization failed: {error}"))
    })?;
    if encoded.len() > 1024 * 1024 {
        return Err(ProviderError::invalid_config(
            "task data must not exceed 1 MiB",
        ));
    }
    if let Some(remote_id) = &data.remote_id {
        validate_task_value(&Value::String(remote_id.clone()), 0)?;
    }
    for value in data.extra.values() {
        validate_task_value(value, 0)?;
    }
    Ok(())
}

fn validate_task_value(value: &Value, depth: usize) -> Result<(), ProviderError> {
    if depth > 32 {
        return Err(ProviderError::invalid_config(
            "task data must not exceed 32 levels",
        ));
    }
    match value {
        Value::Object(object) => {
            for (key, value) in object {
                let normalized = key.replace(['-', '_'], "").to_ascii_lowercase();
                if matches!(
                    normalized.as_str(),
                    "apikey"
                        | "secret"
                        | "token"
                        | "password"
                        | "authorization"
                        | "cookie"
                        | "credential"
                        | "privatekey"
                        | "accesskey"
                        | "accesstoken"
                        | "refreshtoken"
                        | "clientsecret"
                        | "bearertoken"
                        | "signature"
                ) {
                    return Err(ProviderError::invalid_config(
                        "task data must not contain credentials",
                    ));
                }
                validate_task_value(value, depth + 1)?;
            }
        }
        Value::Array(values) => {
            for value in values {
                validate_task_value(value, depth + 1)?;
            }
        }
        Value::String(text) => {
            let lower = text.to_ascii_lowercase();
            if lower.contains("bearer ") || lower.contains("://") && text.contains('@') {
                return Err(ProviderError::invalid_config(
                    "task data must not contain credentials",
                ));
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
    Ok(())
}

fn remote_id(data: &ProviderTaskData) -> Option<String> {
    data.remote_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

pub(crate) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

struct PollStage {
    deadline: Instant,
    cancel: CancellationToken,
    delay: Duration,
}

#[derive(PartialEq, Eq)]
enum PollWait {
    Ready,
    Cancelled,
}

impl PollStage {
    fn new(timeout: Duration, cancel: CancellationToken) -> Self {
        Self {
            deadline: Instant::now() + timeout,
            cancel,
            delay: Duration::from_secs(1),
        }
    }

    fn expired(&self) -> bool {
        Instant::now() >= self.deadline
    }

    async fn sleep_next(&mut self) -> PollWait {
        let delay = self.delay.min(Duration::from_secs(30));
        tokio::select! {
            _ = self.cancel.cancelled() => PollWait::Cancelled,
            _ = sleep(delay) => {
                self.delay = (delay * 2).min(Duration::from_secs(30));
                PollWait::Ready
            }
        }
    }
}
