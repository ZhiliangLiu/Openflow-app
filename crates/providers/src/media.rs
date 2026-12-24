use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::stream::BoxStream;
use serde_json::Value;
use tokio::time::{Instant, sleep};
use types::{CancellationToken, StageCode, TaskEvent, TaskId, TaskProgress};
use url::Url;

use crate::contracts::*;

const MAX_MEDIA_BYTES: u64 = 100 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const MAX_DOWNLOAD_ATTEMPTS: usize = 3;
const INITIAL_DOWNLOAD_BACKOFF: Duration = Duration::from_millis(500);
const MAX_POLL_BACKOFF: Duration = Duration::from_secs(30);
const ACCEPTED_CANCEL_TIMEOUT: Duration = Duration::from_secs(35);
const MEDIA_EXTENSIONS: [&str; 20] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "image/avif",
    "image/bmp",
    "image/tiff",
    "video/mp4",
    "video/webm",
    "video/quicktime",
    "video/ogg",
    "audio/mpeg",
    "audio/wav",
    "audio/ogg",
    "audio/webm",
    "audio/flac",
    "audio/aac",
    "audio/mp4",
    "audio/opus",
    "audio/pcm",
];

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
        let started = Instant::now();
        yield TaskEvent::Started { task_id: task_id.clone() };
        let selection = request.selection().clone();
        let media_type = request.media_type();
        logging::info!(task_id = %task_id, provider_id = %selection.provider_id, media_type = media_type.as_str(), "providers.media_task_started");
        let Some((adapter, descriptor, connection_revision)) = registered(&client, &selection.provider_id) else {
            yield failed(&task_id, started, ProviderError::unsupported("media provider is not registered"));
            return;
        };
        let schema = match client.registry.semantic_model_schema(&selection.provider_id, &selection.model) {
            Ok(schema) => schema,
            Err(_) => {
                yield failed(&task_id, started, ProviderError::unsupported("selected media model has no parameter schema"));
                return;
            }
        };
        if let Err(error) = validate_request(&descriptor, &request, &schema) {
            yield failed(&task_id, started, error);
            return;
        }
        let diagnostics = schema.validate_generation_request(&request);
        if !diagnostics.is_empty() {
            let summary = validation_diagnostic_summary(&diagnostics);
            logging::warn!(
                task_id = %task_id,
                provider_id = %selection.provider_id,
                model_id = %selection.model,
                error.message = %summary,
                "providers.media_request_validation_failed"
            );
            yield failed(&task_id, started, ProviderError::invalid_config(format!(
                "media request parameters are invalid: {summary}"
            )));
            return;
        }
        let mut checkpoint = MediaCheckpoint::prepared(
            descriptor.id.clone(),
            adapter.adapter_identity().to_owned(),
            connection_revision,
        );
        if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
            logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_prepared_checkpoint_write_failed");
            yield failed_event(&task_id, ProviderError::NotSubmitted);
            return;
        }
        if cancel.is_cancelled() {
            yield cancelled(&task_id, started);
            return;
        }
        yield stage_progress(&task_id, PROGRESS_SUBMITTING);
        let context = PluginContext::new(Some(task_id.clone()), cancel.clone());
        let generated = tokio::time::timeout(
            descriptor.timeouts.generate_budget(),
            adapter.generate(request, context),
        ).await;
        let submission = match generated {
            Ok(Ok(submission)) => submission,
            Ok(Err(error)) => {
                yield generate_error(&task_id, started, error, cancel.is_cancelled());
                return;
            }
            Err(_) => {
                yield result_unknown(&task_id, started, ProviderError::ResultUnknown { remote_id: None });
                return;
            }
        };
        match submission {
            MediaSubmission::Complete(assets) => {
                if let Err(error) = validate_assets(&assets, media_type) {
                    yield failed(&task_id, started, error);
                    return;
                }
                checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
                checkpoint.asset_count = Some(assets.len());
                checkpoint.assets = checkpoint_assets(&assets);
                checkpoint.files = checkpoint_files(&assets);
                if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
                    logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_result_checkpoint_write_failed");
                    if let Err(delivery) = deliver_inline_assets(&client, &task_id, &assets).await {
                        logging::warn!(task_id = %task_id, error.code = delivery.code(), "providers.media_inline_asset_delivery_failed");
                    }
                    yield result_unknown(&task_id, started, ProviderError::ResultUnknown { remote_id: None });
                    return;
                }
                let verified = BTreeSet::new();
                if downloads_needed(&assets, &verified) {
                    yield stage_progress(&task_id, PROGRESS_DOWNLOADING);
                }
                let source = DownloadSource {
                    adapter: &adapter,
                    timeouts: descriptor.timeouts,
                };
                match finish_assets(&client, &task_id, &source, assets, &verified, &mut checkpoint, &cancel).await {
                    Ok(output) => match deliver_inline_assets(&client, &task_id, &output).await {
                        Ok(()) => yield succeeded(&task_id, started, output),
                        Err(error) => {
                            logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_inline_asset_delivery_failed");
                            yield result_unknown(&task_id, started, ProviderError::ResultUnknown {
                                remote_id: remote_identifier(&checkpoint),
                            });
                        }
                    },
                    Err(error) => yield download_error(&task_id, started, error, remote_identifier(&checkpoint)),
                }
            }
            MediaSubmission::Accepted(data) => {
                let remote = remote_id(&data);
                if let Err(error) = validate_task_data(&data) {
                    let cancel_context = PluginContext::new(Some(task_id.clone()), cancel.clone());
                    let cancel_outcome = tokio::select! {
                        _ = cancel.cancelled() => None,
                        result = tokio::time::timeout(
                            descriptor.timeouts.submit,
                            adapter.cancel(data.clone(), cancel_context),
                        ) => result.ok(),
                    };
                    match cancel_outcome {
                        Some(Ok(MediaCancel::Confirmed)) => {
                            yield failed(&task_id, started, error);
                            return;
                        }
                        Some(Ok(MediaCancel::NotCancellable)) | Some(Err(_)) | None => {
                            yield result_unknown(&task_id, started, ProviderError::ResultUnknown { remote_id: remote });
                            return;
                        }
                    }
                }
                checkpoint.stage = Some(SubmissionStage::Accepted);
                checkpoint.provider_data = Some(data.clone());
                if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
                    logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_acceptance_checkpoint_write_failed");
                    yield stage_progress(&task_id, PROGRESS_CHECKPOINT_UNSAVED);
                }
                let mut stage = PollStage::new(cancel.clone());
                let request_timeout = poll_request_timeout(descriptor.timeouts);
                let mut retry = PollRetry::new();
                loop {
                    if cancel.is_cancelled() {
                        yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                        return;
                    }
                    let context = PluginContext::new(Some(task_id.clone()), cancel.clone());
                    let poll_result = tokio::select! {
                        _ = cancel.cancelled() => {
                            yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                            return;
                        }
                        result = tokio::time::timeout(
                            request_timeout,
                            adapter.resume(data.clone(), context),
                        ) => match result {
                            Ok(result) => result,
                            Err(_) => Err(poll_timeout()),
                        }
                    };
                    match poll_result {
                        Ok(MediaPoll::Pending(fraction)) => {
                            if retry.reset() {
                                stage.reset_backoff();
                            }
                            yield polling_progress(&task_id, fraction);
                            if stage.sleep_next().await == PollWait::Cancelled {
                                yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                                return;
                            }
                        }
                        Ok(MediaPoll::Complete(assets)) => {
                            if let Err(error) = validate_assets(&assets, media_type) {
                                yield accepted_result_unknown(&task_id, started, error, remote.clone());
                                return;
                            }
                            checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
                            checkpoint.asset_count = Some(assets.len());
                            checkpoint.assets = checkpoint_assets(&assets);
                            checkpoint.files = checkpoint_files(&assets);
                            if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
                                logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_result_checkpoint_write_failed");
                                if let Err(delivery) = deliver_inline_assets(&client, &task_id, &assets).await {
                                    logging::warn!(task_id = %task_id, error.code = delivery.code(), "providers.media_inline_asset_delivery_failed");
                                }
                                yield result_unknown(&task_id, started, ProviderError::ResultUnknown {
                                    remote_id: remote.clone(),
                                });
                                return;
                            }
                            let verified = BTreeSet::new();
                            if downloads_needed(&assets, &verified) {
                                yield stage_progress(&task_id, PROGRESS_DOWNLOADING);
                            }
                            let source = DownloadSource {
                                adapter: &adapter,
                                timeouts: descriptor.timeouts,
                            };
                            match finish_assets(&client, &task_id, &source, assets, &verified, &mut checkpoint, &cancel).await {
                                Ok(output) => match deliver_inline_assets(&client, &task_id, &output).await {
                                    Ok(()) => yield succeeded(&task_id, started, output),
                                    Err(error) => {
                                        logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_inline_asset_delivery_failed");
                                        yield result_unknown(&task_id, started, ProviderError::ResultUnknown {
                                            remote_id: remote_identifier(&checkpoint),
                                        });
                                    }
                                },
                                Err(error) => yield download_error(&task_id, started, error, remote_identifier(&checkpoint)),
                            }
                            return;
                        }
                        Ok(MediaPoll::Failed(error)) => {
                            yield poll_failed(&task_id, started, error, remote.clone());
                            return;
                        }
                        Ok(MediaPoll::Cancelled) => {
                            yield cancelled(&task_id, started);
                            return;
                        }
                        Err(ProviderError::Cancelled) => {
                            if cancel.is_cancelled() {
                                yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                            } else {
                                yield cancelled(&task_id, started);
                            }
                            return;
                        }
                        Err(error) if error.is_task_failed() => {
                            yield failed(&task_id, started, error);
                            return;
                        }
                        Err(error) => {
                            retry.record_failure(&task_id, &error);
                            yield stage_progress(&task_id, PROGRESS_RECONNECTING);
                            if stage.sleep_for(error_retry_after_seconds(&error)).await == PollWait::Cancelled {
                                yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                                return;
                            }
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
        let started = Instant::now();
        yield TaskEvent::Started { task_id: task_id.clone() };
        if checkpoint.version > 1 {
            yield failed(&task_id, started, ProviderError::invalid_config(
                "checkpoint version is newer than this build supports",
            ));
            return;
        }
        let Some((adapter, descriptor, connection_revision)) = registered(&client, &checkpoint.provider_id) else {
            yield failed(&task_id, started, ProviderError::unsupported("media provider is not registered"));
            return;
        };
        let identity_changed = !checkpoint.adapter_identity.is_empty()
            && checkpoint.adapter_identity != adapter.adapter_identity();
        let revision_changed = checkpoint.connection_revision != connection_revision;
        if identity_changed || revision_changed {
            logging::debug!(
                task_id = %task_id,
                adapter_identity_changed = identity_changed,
                connection_revision_changed = revision_changed,
                "providers.media_checkpoint_identity_differs_resuming_saved_state_without_resubmitting"
            );
        }
        if !verified_indices.is_empty() {
            let Some(asset_count) = checkpoint.asset_count else {
                yield failed(&task_id, started, ProviderError::invalid_config(
                    "verified asset indexes require a recorded asset count",
                ));
                return;
            };
            if verified_indices.iter().any(|index| *index >= asset_count) {
                yield failed(&task_id, started, ProviderError::invalid_config(
                    "verified asset index is outside the checkpoint asset count",
                ));
                return;
            }
        }
        if let Some(count) = checkpoint.asset_count
            && (checkpoint.assets.iter().any(|asset| asset.index >= count)
                || checkpoint.files.iter().any(|file| file.index >= count))
        {
            yield failed(&task_id, started, ProviderError::invalid_config(
                "checkpoint asset indexes are outside the recorded count",
            ));
            return;
        }
        if let Some(asset_count) = checkpoint.asset_count
            && !verified_indices.is_empty()
            && verified_indices.len() == asset_count
            && verified_indices.iter().all(|index| *index < asset_count)
        {
            yield succeeded(&task_id, started, Vec::new());
            return;
        }
        let missing_remote_id = checkpoint
            .provider_data
            .as_ref()
            .and_then(remote_id)
            .is_none();
        if missing_remote_id
            && let Some(mapped) = legacy_task_data(&adapter, &checkpoint)
        {
            checkpoint.provider_data = Some(mapped);
        }
        if !checkpoint.assets.is_empty() || !checkpoint.files.is_empty() {
            let assets = assets_from_checkpoint(&checkpoint);
            if downloads_needed(&assets, &verified_indices) {
                yield stage_progress(&task_id, PROGRESS_DOWNLOADING);
            }
            let source = DownloadSource {
                adapter: &adapter,
                timeouts: descriptor.timeouts,
            };
            match finish_assets(&client, &task_id, &source, assets, &verified_indices, &mut checkpoint, &cancel).await {
                Ok(output) => match deliver_inline_assets(&client, &task_id, &output).await {
                    Ok(()) => yield succeeded(&task_id, started, output),
                    Err(error) => {
                        logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_inline_asset_delivery_failed");
                        yield result_unknown(&task_id, started, ProviderError::ResultUnknown {
                            remote_id: remote_identifier(&checkpoint),
                        });
                    }
                },
                Err(error) => yield download_error(&task_id, started, error, remote_identifier(&checkpoint)),
            }
            return;
        }
        let Some(data) = checkpoint.provider_data.clone() else {
            yield result_unknown(&task_id, started, ProviderError::ResultUnknown { remote_id: None });
            return;
        };
        let remote = remote_id(&data);
        if remote.is_none() {
            yield result_unknown(&task_id, started, ProviderError::ResultUnknown { remote_id: None });
            return;
        }
        let mut stage = PollStage::new(cancel.clone());
        let request_timeout = poll_request_timeout(descriptor.timeouts);
        let mut retry = PollRetry::new();
        loop {
            if cancel.is_cancelled() {
                yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                return;
            }
            let context = PluginContext::new(Some(task_id.clone()), cancel.clone());
            let poll_result = tokio::select! {
                _ = cancel.cancelled() => {
                    yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                    return;
                }
                result = tokio::time::timeout(
                    request_timeout,
                    adapter.resume(data.clone(), context),
                ) => match result {
                    Ok(result) => result,
                    Err(_) => Err(poll_timeout()),
                }
            };
            match poll_result {
                Ok(MediaPoll::Pending(fraction)) => {
                    if retry.reset() {
                        stage.reset_backoff();
                    }
                    yield polling_progress(&task_id, fraction);
                    if stage.sleep_next().await == PollWait::Cancelled {
                        yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                        return;
                    }
                }
                Ok(MediaPoll::Complete(assets)) => {
                    let Some(kind) = assets.first().map(|asset| asset.kind) else {
                        yield failed(&task_id, started, ProviderError::bad_response(
                            "media provider returned no results",
                        ));
                        return;
                    };
                    if let Err(error) = validate_assets(&assets, kind) {
                        yield accepted_result_unknown(&task_id, started, error, remote.clone());
                        return;
                    }
                    let count_changed = checkpoint
                        .asset_count
                        .is_some_and(|expected| assets.len() != expected);
                    let index_out_of_range = checkpoint.asset_count.is_some_and(|expected| {
                        assets.iter().any(|asset| asset.index >= expected)
                    });
                    if count_changed || index_out_of_range {
                        logging::debug!(
                            task_id = %task_id,
                            expected = checkpoint.asset_count,
                            actual = assets.len(),
                            "providers.media_resume_result_set_changed"
                        );
                        yield result_unknown(&task_id, started, ProviderError::ResultUnknown {
                            remote_id: remote.clone(),
                        });
                        return;
                    }
                    checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
                    checkpoint.asset_count = Some(assets.len());
                    checkpoint.assets = checkpoint_assets(&assets);
                    checkpoint.files = checkpoint_files(&assets);
                    if let Err(error) = client.checkpoints.save(&task_id, &checkpoint).await {
                        logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_result_checkpoint_write_failed");
                        if let Err(delivery) = deliver_inline_assets(&client, &task_id, &assets).await {
                            logging::warn!(task_id = %task_id, error.code = delivery.code(), "providers.media_inline_asset_delivery_failed");
                        }
                        yield result_unknown(&task_id, started, ProviderError::ResultUnknown {
                            remote_id: remote.clone(),
                        });
                        return;
                    }
                    if downloads_needed(&assets, &verified_indices) {
                        yield stage_progress(&task_id, PROGRESS_DOWNLOADING);
                    }
                    let source = DownloadSource {
                        adapter: &adapter,
                        timeouts: descriptor.timeouts,
                    };
                    match finish_assets(&client, &task_id, &source, assets, &verified_indices, &mut checkpoint, &cancel).await {
                        Ok(output) => match deliver_inline_assets(&client, &task_id, &output).await {
                            Ok(()) => yield succeeded(&task_id, started, output),
                            Err(error) => {
                                logging::warn!(task_id = %task_id, error.code = error.code(), "providers.media_inline_asset_delivery_failed");
                                yield result_unknown(&task_id, started, ProviderError::ResultUnknown {
                                    remote_id: remote_identifier(&checkpoint),
                                });
                            }
                        },
                        Err(error) => yield download_error(&task_id, started, error, remote_identifier(&checkpoint)),
                    }
                    return;
                }
                Ok(MediaPoll::Failed(error)) => {
                    yield poll_failed(&task_id, started, error, remote.clone());
                    return;
                }
                Ok(MediaPoll::Cancelled) => {
                    yield cancelled(&task_id, started);
                    return;
                }
                Err(ProviderError::Cancelled) => {
                    if cancel.is_cancelled() {
                        yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                    } else {
                        yield cancelled(&task_id, started);
                    }
                    return;
                }
                Err(error) if error.is_task_failed() => {
                    yield failed(&task_id, started, error);
                    return;
                }
                Err(error) => {
                    retry.record_failure(&task_id, &error);
                    yield stage_progress(&task_id, PROGRESS_RECONNECTING);
                    if stage.sleep_for(error_retry_after_seconds(&error)).await == PollWait::Cancelled {
                        yield cancel_accepted_task(&adapter, &task_id, started, data.clone(), remote.clone()).await;
                        return;
                    }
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
    let schema = client
        .registry
        .semantic_model_schema(&request.provider_id, &request.model)
        .map_err(|_| ProviderError::unsupported("selected media model has no parameter schema"))?;
    if request
        .kind
        .is_some_and(|kind| schema.media_type != Some(kind))
    {
        return Err(ProviderError::unsupported(
            "selected media model does not match the price request type",
        ));
    }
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
    if assets.is_empty() {
        return Err(ProviderError::bad_response(
            "media provider returned no results",
        ));
    }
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

const MAX_PROMPT_CHARS: usize = 100_000;
const MAX_MEDIA_INPUTS_PER_TYPE: usize = 64;
const MAX_VIDEO_DURATION_SECONDS: f64 = 3600.0;
const MAX_REFERENCE_ORDER_ENTRIES: usize = 256;
const MAX_REFERENCE_MODE_COUNT: u16 = 256;
const MAX_MODEL_ID_CHARS: usize = 256;
const MAX_PROVIDER_ID_CHARS: usize = 96;

fn validate_request(
    descriptor: &ProviderDescriptor,
    request: &MediaRequest,
    schema: &ModelParameterSchema,
) -> Result<(), ProviderError> {
    let selection = request.selection();
    if selection.provider_id.is_empty()
        || selection.provider_id.chars().count() > MAX_PROVIDER_ID_CHARS
    {
        return Err(ProviderError::invalid_config(
            "media provider id exceeds its length limit",
        ));
    }
    if selection.model.is_empty() || selection.model.chars().count() > MAX_MODEL_ID_CHARS {
        return Err(ProviderError::invalid_config(
            "media model id exceeds 256 characters",
        ));
    }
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
    if request.prompt().trim().is_empty()
        && media_type != MediaType::Audio
        && schema.requires_prompt
    {
        return Err(ProviderError::invalid_config("media prompt is empty"));
    }
    if request.prompt().chars().count() > MAX_PROMPT_CHARS {
        return Err(ProviderError::invalid_config(
            "media prompt exceeds 100000 characters",
        ));
    }
    match request {
        MediaRequest::Image(image) => {
            if image
                .negative_prompt
                .as_deref()
                .is_some_and(|text| text.chars().count() > MAX_PROMPT_CHARS)
            {
                return Err(ProviderError::invalid_config(
                    "image negative prompt exceeds 100000 characters",
                ));
            }
            if image.images.len() > MAX_MEDIA_INPUTS_PER_TYPE {
                return Err(ProviderError::invalid_config(
                    "image request exceeds 64 images",
                ));
            }
        }
        MediaRequest::Video(video) => {
            if video
                .negative_prompt
                .as_deref()
                .is_some_and(|text| text.chars().count() > MAX_PROMPT_CHARS)
            {
                return Err(ProviderError::invalid_config(
                    "video negative prompt exceeds 100000 characters",
                ));
            }
            if video.images.len() > MAX_MEDIA_INPUTS_PER_TYPE
                || video.videos.len() > MAX_MEDIA_INPUTS_PER_TYPE
                || video.audios.len() > MAX_MEDIA_INPUTS_PER_TYPE
            {
                return Err(ProviderError::invalid_config(
                    "video request exceeds 64 media inputs per type",
                ));
            }
            if video.duration.is_some_and(|seconds| {
                !seconds.is_finite() || seconds <= 0.0 || seconds > MAX_VIDEO_DURATION_SECONDS
            }) {
                return Err(ProviderError::invalid_config(
                    "video duration must be finite and at most 3600 seconds",
                ));
            }
            if video.reference_order.len() > MAX_REFERENCE_ORDER_ENTRIES {
                return Err(ProviderError::invalid_config(
                    "video reference_order exceeds 256 entries",
                ));
            }
            if let Some(VideoMode::References(modes)) = &video.mode
                && modes
                    .iter()
                    .any(|mode| mode.count == 0 || mode.count > MAX_REFERENCE_MODE_COUNT)
            {
                return Err(ProviderError::invalid_config(
                    "video reference mode count must be between 1 and 256",
                ));
            }
        }
        MediaRequest::Audio(audio) => {
            if audio
                .text
                .as_deref()
                .is_some_and(|text| text.chars().count() > MAX_PROMPT_CHARS)
            {
                return Err(ProviderError::invalid_config(
                    "audio text exceeds 100000 characters",
                ));
            }
            if audio
                .prompt
                .as_deref()
                .is_some_and(|text| text.chars().count() > MAX_PROMPT_CHARS)
            {
                return Err(ProviderError::invalid_config(
                    "audio prompt exceeds 100000 characters",
                ));
            }
            if audio.images.len() > MAX_MEDIA_INPUTS_PER_TYPE
                || audio.audios.len() > MAX_MEDIA_INPUTS_PER_TYPE
            {
                return Err(ProviderError::invalid_config(
                    "audio request exceeds 64 media inputs per type",
                ));
            }
        }
    }
    Ok(())
}

const MAX_VALIDATION_DIAGNOSTICS_IN_SUMMARY: usize = 4;
const MAX_DIAGNOSTIC_FIELD_CHARACTERS: usize = 48;

fn validation_diagnostic_summary(diagnostics: &[SchemaDiagnostic]) -> String {
    let mut parts = diagnostics
        .iter()
        .take(MAX_VALIDATION_DIAGNOSTICS_IN_SUMMARY)
        .map(|diagnostic| {
            format!(
                "{} {} at {}",
                diagnostic_field(&diagnostic.parameter),
                diagnostic.code.as_str(),
                diagnostic_field(&diagnostic.location)
            )
        })
        .collect::<Vec<_>>();
    if diagnostics.len() > MAX_VALIDATION_DIAGNOSTICS_IN_SUMMARY {
        parts.push(format!(
            "+{} more",
            diagnostics.len() - MAX_VALIDATION_DIAGNOSTICS_IN_SUMMARY
        ));
    }
    parts.join("; ")
}

fn diagnostic_field(value: &str) -> String {
    let filtered = value
        .chars()
        .filter(|character| character.is_ascii_graphic())
        .take(MAX_DIAGNOSTIC_FIELD_CHARACTERS)
        .collect::<String>();
    if filtered.is_empty() {
        "unknown".to_owned()
    } else {
        filtered
    }
}

async fn deliver_inline_assets(
    client: &MediaClient,
    task_id: &TaskId,
    assets: &[GeneratedMedia],
) -> Result<(), ProviderError> {
    if !assets.iter().any(|asset| {
        matches!(
            asset.source,
            MediaSource::Bytes(_) | MediaSource::Staged { .. }
        )
    }) {
        return Ok(());
    }
    let Some(delivery) = client.inline_assets.as_ref() else {
        return Ok(());
    };
    delivery.stage(task_id, assets).await
}

fn checkpoint_assets(assets: &[GeneratedMedia]) -> Vec<CheckpointAsset> {
    if assets
        .iter()
        .any(|asset| matches!(asset.source, MediaSource::Bytes(_)))
    {
        return Vec::new();
    }
    assets
        .iter()
        .filter_map(|asset| {
            if let MediaSource::Url(url) = &asset.source {
                let mut checkpoint =
                    CheckpointAsset::new(asset.index, url.clone(), asset.mime_type.clone());
                checkpoint.media_type = Some(asset.kind);
                checkpoint.expires_at = asset.expires_at;
                Some(checkpoint)
            } else {
                None
            }
        })
        .collect()
}

fn checkpoint_files(assets: &[GeneratedMedia]) -> Vec<CheckpointFile> {
    if assets
        .iter()
        .any(|asset| matches!(asset.source, MediaSource::Bytes(_)))
    {
        return Vec::new();
    }
    assets
        .iter()
        .filter_map(|asset| {
            if let MediaSource::Staged { path, hash, size } = &asset.source {
                Some(CheckpointFile::new(
                    asset.index,
                    path.clone(),
                    *size,
                    hash.clone(),
                    asset.mime_type.clone(),
                    Some(asset.kind),
                ))
            } else {
                None
            }
        })
        .collect()
}

fn assets_from_checkpoint(checkpoint: &MediaCheckpoint) -> Vec<GeneratedMedia> {
    let mut assets = BTreeMap::new();
    for asset in &checkpoint.assets {
        let kind = asset
            .media_type
            .or_else(|| media_type_from_mime(&asset.mime_type))
            .unwrap_or(MediaType::Image);
        assets.insert(
            asset.index,
            GeneratedMedia::new(
                asset.index,
                kind,
                MediaSource::Url(asset.url.clone()),
                asset.mime_type.clone(),
            )
            .with_expiry(asset.expires_at),
        );
    }
    for file in &checkpoint.files {
        let kind = file
            .media_type
            .or_else(|| media_type_from_mime(&file.mime_type))
            .unwrap_or(MediaType::Image);
        assets.insert(
            file.index,
            GeneratedMedia::new(
                file.index,
                kind,
                MediaSource::Staged {
                    path: file.path.clone(),
                    hash: file.hash.clone(),
                    size: file.bytes,
                },
                file.mime_type.clone(),
            ),
        );
    }
    assets.into_values().collect()
}

fn downloads_needed(assets: &[GeneratedMedia], verified_indices: &BTreeSet<usize>) -> bool {
    assets.iter().any(|asset| match &asset.source {
        MediaSource::Url(_) => !verified_indices.contains(&asset.index),
        MediaSource::Bytes(_) | MediaSource::Staged { .. } => false,
    })
}

struct DownloadSource<'a> {
    adapter: &'a std::sync::Arc<dyn MediaProviderPlugin>,
    timeouts: MediaTimeouts,
}

async fn finish_assets(
    client: &MediaClient,
    task_id: &TaskId,
    source: &DownloadSource<'_>,
    assets: Vec<GeneratedMedia>,
    verified_indices: &BTreeSet<usize>,
    checkpoint: &mut MediaCheckpoint,
    cancel: &CancellationToken,
) -> Result<Vec<GeneratedMedia>, ProviderError> {
    if assets.is_empty() {
        return Err(ProviderError::bad_response(
            "media provider returned no results",
        ));
    }
    let mut ordered = assets;
    ordered.sort_by_key(|asset| asset.index);
    let mut seen = BTreeSet::new();
    for asset in &ordered {
        if !seen.insert(asset.index) {
            return Err(ProviderError::bad_response(
                "media provider returned duplicate result indexes",
            ));
        }
    }
    let mut output: Vec<GeneratedMedia> = Vec::new();
    let mut refreshed = false;
    let mut position = 0;
    while position < ordered.len() {
        let Some(current) = ordered.get(position) else {
            break;
        };
        let index = current.index;
        let kind = current.kind;
        let mime_type = current.mime_type.clone();
        let expires_at = current.expires_at;
        let staged = match &current.source {
            MediaSource::Staged { path, hash, size } => Some((path.clone(), hash.clone(), *size)),
            MediaSource::Url(_) | MediaSource::Bytes(_) => None,
        };
        if output.iter().any(|asset| asset.index == index) || verified_indices.contains(&index) {
            position += 1;
            continue;
        }
        if media_type_from_mime(&mime_type) != Some(kind) {
            return Err(ProviderError::bad_response(
                "media result mime type does not match its media type",
            ));
        }
        if matches!(ordered[position].source, MediaSource::Url(_)) {
            let asset = ordered[position].clone();
            match download_asset(client, task_id, &asset, source.timeouts, cancel).await {
                Ok((bytes, mime)) => {
                    output.push(GeneratedMedia {
                        index,
                        kind,
                        source: MediaSource::Bytes(bytes),
                        mime_type: mime,
                        expires_at,
                    });
                    position += 1;
                }
                Err(DownloadFailure::Expired) => {
                    if refreshed {
                        return Err(ProviderError::ResultUnknown {
                            remote_id: remote_identifier(checkpoint),
                        });
                    }
                    refreshed = true;
                    ordered = refresh_assets(
                        client,
                        task_id,
                        source.adapter,
                        checkpoint,
                        &ordered,
                        source.timeouts.task,
                        cancel,
                    )
                    .await?;
                    position = 0;
                }
                Err(DownloadFailure::Retryable(error)) | Err(DownloadFailure::Fatal(error)) => {
                    return Err(error);
                }
            }
            continue;
        }
        if let Some((path, hash, size)) = staged {
            if size == 0 || size > MAX_MEDIA_BYTES {
                return Err(ProviderError::bad_response("media result size is invalid"));
            }
            output.push(GeneratedMedia {
                index,
                kind,
                source: MediaSource::Staged { path, hash, size },
                mime_type,
                expires_at,
            });
            position += 1;
            continue;
        }
        let mut bytes = Vec::new();
        if let Some(asset) = ordered.get_mut(position)
            && let MediaSource::Bytes(stored) = &mut asset.source
        {
            bytes = std::mem::take(stored);
        }
        if bytes.is_empty() || bytes.len() as u64 > MAX_MEDIA_BYTES {
            return Err(ProviderError::bad_response("media result size is invalid"));
        }
        output.push(GeneratedMedia {
            index,
            kind,
            source: MediaSource::Bytes(bytes),
            mime_type,
            expires_at,
        });
        position += 1;
    }
    output.sort_by_key(|asset| asset.index);
    Ok(output)
}

async fn refresh_assets(
    client: &MediaClient,
    task_id: &TaskId,
    adapter: &std::sync::Arc<dyn MediaProviderPlugin>,
    checkpoint: &mut MediaCheckpoint,
    current: &[GeneratedMedia],
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<Vec<GeneratedMedia>, ProviderError> {
    let Some(data) = checkpoint.provider_data.clone() else {
        return Err(ProviderError::ResultUnknown { remote_id: None });
    };
    let Some(remote) = remote_id(&data) else {
        return Err(ProviderError::ResultUnknown { remote_id: None });
    };
    let context = PluginContext::new(Some(task_id.clone()), cancel.clone());
    let poll = tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        result = tokio::time::timeout(timeout, adapter.resume(data, context)) => match result {
            Ok(Ok(poll)) => poll,
            Ok(Err(ProviderError::Cancelled)) => return Err(ProviderError::Cancelled),
            Ok(Err(_)) | Err(_) => {
                return Err(ProviderError::ResultUnknown {
                    remote_id: Some(remote),
                });
            }
        },
    };
    let assets = match poll {
        MediaPoll::Complete(assets) => assets,
        MediaPoll::Pending(_) => {
            return Err(ProviderError::ResultUnknown {
                remote_id: Some(remote),
            });
        }
        MediaPoll::Failed(error) if error.is_task_failed() => return Err(error),
        MediaPoll::Failed(_) => {
            return Err(ProviderError::ResultUnknown {
                remote_id: Some(remote),
            });
        }
        MediaPoll::Cancelled => return Err(ProviderError::Cancelled),
    };
    let Some(kind) = current.first().map(|asset| asset.kind) else {
        return Err(ProviderError::ResultUnknown {
            remote_id: Some(remote),
        });
    };
    if validate_assets(&assets, kind).is_err() {
        return Err(ProviderError::ResultUnknown {
            remote_id: Some(remote),
        });
    }
    let mut refreshed = assets;
    refreshed.sort_by_key(|asset| asset.index);
    let expected = current
        .iter()
        .map(|asset| asset.index)
        .collect::<BTreeSet<_>>();
    let actual = refreshed
        .iter()
        .map(|asset| asset.index)
        .collect::<BTreeSet<_>>();
    if refreshed.len() != current.len() || actual != expected {
        logging::debug!(
            task_id = %task_id,
            expected = current.len(),
            actual = refreshed.len(),
            "providers.media_asset_refresh_changed_the_result_set"
        );
        return Err(ProviderError::ResultUnknown {
            remote_id: Some(remote),
        });
    }
    checkpoint.stage = Some(SubmissionStage::ResultsAvailable);
    checkpoint.asset_count = Some(refreshed.len());
    checkpoint.assets = checkpoint_assets(&refreshed);
    checkpoint.files = checkpoint_files(&refreshed);
    if client.checkpoints.save(task_id, checkpoint).await.is_err() {
        return Err(ProviderError::ResultUnknown {
            remote_id: Some(remote),
        });
    }
    logging::info!(task_id = %task_id, count = refreshed.len(), "providers.media_asset_urls_refreshed");
    Ok(refreshed)
}

enum DownloadFailure {
    Expired,
    Retryable(ProviderError),
    Fatal(ProviderError),
}

async fn download_asset(
    client: &MediaClient,
    task_id: &TaskId,
    asset: &GeneratedMedia,
    timeouts: MediaTimeouts,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, String), DownloadFailure> {
    let MediaSource::Url(url) = &asset.source else {
        return Err(DownloadFailure::Fatal(ProviderError::bad_response(
            "media result is not a download url",
        )));
    };
    let deadline = Instant::now() + timeouts.download;
    let mut backoff = INITIAL_DOWNLOAD_BACKOFF;
    let mut attempt = 1;
    loop {
        match download_once(client, task_id, asset, url, deadline, cancel).await {
            Ok(result) => return Ok(result),
            Err(DownloadFailure::Retryable(error)) if attempt < MAX_DOWNLOAD_ATTEMPTS => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(DownloadFailure::Retryable(error));
                }
                let wait = match &error {
                    ProviderError::RateLimited {
                        retry_after_seconds: Some(seconds),
                    } => backoff.max(Duration::from_secs(*seconds)),
                    _ => backoff,
                };
                if wait > remaining {
                    return Err(DownloadFailure::Retryable(error));
                }
                tokio::select! {
                    _ = cancel.cancelled() => return Err(DownloadFailure::Fatal(ProviderError::Cancelled)),
                    _ = sleep(wait) => {}
                }
                backoff *= 2;
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}

fn hop_allows_loopback(allow_loopback_downloads: bool, url: &Url) -> bool {
    allow_loopback_downloads && is_loopback_host(url)
}

async fn download_once(
    client: &MediaClient,
    task_id: &TaskId,
    asset: &GeneratedMedia,
    url: &Url,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<(Vec<u8>, String), DownloadFailure> {
    let initial_allow_loopback = hop_allows_loopback(client.allow_loopback_downloads, url);
    validate_download_url(url, initial_allow_loopback).map_err(DownloadFailure::Fatal)?;
    let mut current = url.clone();
    let mut redirects = 0;
    let mut headers = reqwest::header::HeaderMap::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(DownloadFailure::Retryable(download_timeout()));
        }
        let hop_allow_loopback = hop_allows_loopback(client.allow_loopback_downloads, &current);
        let hop_http =
            resolve_and_pin_client(&current, hop_allow_loopback, remaining, cancel).await?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(DownloadFailure::Retryable(download_timeout()));
        }
        let response = tokio::select! {
            _ = cancel.cancelled() => return Err(DownloadFailure::Fatal(ProviderError::Cancelled)),
            result = tokio::time::timeout(
                remaining,
                hop_http
                    .get(current.clone())
                    .headers(headers.clone())
                    .send(),
            ) => match result {
                Ok(Ok(response)) => response,
                Ok(Err(error)) => {
                    return Err(DownloadFailure::Retryable(ProviderError::Network {
                        message: crate::redact::sanitize(&error.to_string(), ""),
                    }));
                }
                Err(_) => return Err(DownloadFailure::Retryable(download_timeout())),
            },
        };
        let status = response.status();
        if status.is_redirection() {
            if redirects >= MAX_REDIRECTS {
                return Err(DownloadFailure::Fatal(ProviderError::bad_response(
                    "media download followed too many redirects",
                )));
            }
            let Some(location) = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
            else {
                return Err(DownloadFailure::Fatal(ProviderError::bad_response(
                    "media download redirect is missing its location",
                )));
            };
            let next = current.join(location).map_err(|_| {
                DownloadFailure::Fatal(ProviderError::bad_response(
                    "media download redirect is not a valid url",
                ))
            })?;
            let next_allow_loopback = hop_allows_loopback(client.allow_loopback_downloads, &next);
            validate_download_url(&next, next_allow_loopback).map_err(DownloadFailure::Fatal)?;
            apply_download_headers(&mut headers, &current, &next);
            redirects += 1;
            current = next;
            continue;
        }
        if is_expired_status(status.as_u16()) {
            return Err(DownloadFailure::Expired);
        }
        if status.is_server_error() {
            return Err(DownloadFailure::Retryable(ProviderError::Server {
                status: status.as_u16(),
            }));
        }
        if status.as_u16() == 429 {
            return Err(DownloadFailure::Retryable(ProviderError::RateLimited {
                retry_after_seconds: retry_after_seconds(&response),
            }));
        }
        if !status.is_success() {
            return Err(DownloadFailure::Fatal(ProviderError::bad_response(
                format!("media download failed with status {}", status.as_u16()),
            )));
        }
        if let Some(length) = response.content_length()
            && length > MAX_MEDIA_BYTES
        {
            return Err(DownloadFailure::Fatal(ProviderError::RequestTooLarge {
                budget: RequestBudget::Upstream,
                limit: MAX_MEDIA_BYTES,
                size: Some(length),
                image_index: None,
            }));
        }
        let header_mime = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(normalize_mime);
        let bytes = read_download_body(response, deadline, cancel).await?;
        let declared = header_mime.or_else(|| normalize_mime(&asset.mime_type));
        let hint = declared.as_deref().unwrap_or("");
        let mime = detect_mime(&bytes, hint)
            .map(str::to_owned)
            .or(declared)
            .ok_or_else(|| {
                DownloadFailure::Fatal(ProviderError::bad_response(
                    "media download has no recognizable media type",
                ))
            })?;
        if !MEDIA_EXTENSIONS.contains(&mime.as_str())
            || media_type_from_mime(&mime) != Some(asset.kind)
        {
            return Err(DownloadFailure::Fatal(ProviderError::bad_response(
                "media download is not a supported file for the requested media type",
            )));
        }
        logging::debug!(task_id = %task_id, redirects, bytes = bytes.len() as u64, "providers.media_asset_downloaded");
        return Ok((bytes, mime));
    }
}

async fn read_download_body(
    mut response: reqwest::Response,
    deadline: Instant,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, DownloadFailure> {
    let mut bytes = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(DownloadFailure::Retryable(download_timeout()));
        }
        let chunk = tokio::select! {
            _ = cancel.cancelled() => return Err(DownloadFailure::Fatal(ProviderError::Cancelled)),
            result = tokio::time::timeout(remaining, response.chunk()) => match result {
                Ok(Ok(chunk)) => chunk,
                Ok(Err(error)) => {
                    return Err(DownloadFailure::Retryable(ProviderError::Network {
                        message: crate::redact::sanitize(&error.to_string(), ""),
                    }));
                }
                Err(_) => return Err(DownloadFailure::Retryable(download_timeout())),
            },
        };
        let Some(chunk) = chunk else {
            break;
        };
        let total = bytes.len() as u64 + chunk.len() as u64;
        if total > MAX_MEDIA_BYTES {
            return Err(DownloadFailure::Fatal(ProviderError::RequestTooLarge {
                budget: RequestBudget::Upstream,
                limit: MAX_MEDIA_BYTES,
                size: Some(total),
                image_index: None,
            }));
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        return Err(DownloadFailure::Fatal(ProviderError::bad_response(
            "media download is empty",
        )));
    }
    Ok(bytes)
}

fn apply_download_headers(headers: &mut reqwest::header::HeaderMap, previous: &Url, next: &Url) {
    let same_origin = previous.scheme() == next.scheme()
        && previous.host_str() == next.host_str()
        && previous.port_or_known_default() == next.port_or_known_default();
    if !same_origin {
        for name in [
            reqwest::header::AUTHORIZATION,
            reqwest::header::PROXY_AUTHORIZATION,
            reqwest::header::COOKIE,
        ] {
            headers.remove(name);
        }
    }
}

async fn resolve_and_pin_client(
    url: &Url,
    allow_loopback: bool,
    remaining: Duration,
    cancel: &CancellationToken,
) -> Result<reqwest::Client, DownloadFailure> {
    let domain = match url.host() {
        Some(url::Host::Ipv4(_)) | Some(url::Host::Ipv6(_)) => {
            return reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(30))
                .no_proxy()
                .build()
                .map_err(|error| {
                    DownloadFailure::Fatal(ProviderError::Network {
                        message: crate::redact::sanitize(&error.to_string(), ""),
                    })
                });
        }
        Some(url::Host::Domain(domain)) => domain.to_owned(),
        None => {
            return Err(DownloadFailure::Fatal(ProviderError::bad_response(
                "media download url is missing its host",
            )));
        }
    };
    let port = url.port_or_known_default().ok_or_else(|| {
        DownloadFailure::Fatal(ProviderError::bad_response(
            "media download url has an unsupported scheme",
        ))
    })?;
    let host_for_lookup = domain.clone();
    let resolved: Vec<SocketAddr> = tokio::select! {
        _ = cancel.cancelled() => return Err(DownloadFailure::Fatal(ProviderError::Cancelled)),
        result = tokio::time::timeout(
            remaining,
            tokio::task::spawn_blocking(move || {
                (host_for_lookup.as_str(), port)
                    .to_socket_addrs()
                    .map(|addrs| addrs.collect::<Vec<_>>())
            }),
        ) => match result {
            Ok(Ok(Ok(addrs))) => addrs,
            Ok(Ok(Err(error))) => {
                return Err(DownloadFailure::Retryable(ProviderError::Network {
                    message: crate::redact::sanitize(&error.to_string(), ""),
                }));
            }
            Ok(Err(error)) => {
                return Err(DownloadFailure::Retryable(ProviderError::Network {
                    message: crate::redact::sanitize(&error.to_string(), ""),
                }));
            }
            Err(_) => return Err(DownloadFailure::Retryable(download_timeout())),
        },
    };
    if resolved.is_empty() {
        return Err(DownloadFailure::Retryable(ProviderError::Network {
            message: "media download host resolved to no addresses".to_owned(),
        }));
    }
    if resolved
        .iter()
        .any(|addr| forbidden_ip(addr.ip(), allow_loopback))
    {
        return Err(DownloadFailure::Fatal(ProviderError::bad_response(
            "media download url resolved to a private, link-local or loopback address",
        )));
    }
    if url.scheme() == "http" && resolved.iter().any(|addr| !is_loopback_ip(addr.ip())) {
        return Err(DownloadFailure::Fatal(ProviderError::bad_response(
            "plain http media download url must resolve only to loopback addresses",
        )));
    }
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .no_proxy()
        .resolve_to_addrs(&domain, &resolved)
        .build()
        .map_err(|error| {
            DownloadFailure::Fatal(ProviderError::Network {
                message: crate::redact::sanitize(&error.to_string(), ""),
            })
        })
}

fn validate_download_url(url: &Url, allow_loopback: bool) -> Result<(), ProviderError> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ProviderError::bad_response(
            "media download url contains credentials",
        ));
    }
    if url.fragment().is_some() {
        return Err(ProviderError::bad_response(
            "media download url contains a fragment",
        ));
    }
    let scheme_supported = match url.scheme() {
        "https" => true,
        "http" => allow_loopback && is_loopback_host(url),
        _ => false,
    };
    if !scheme_supported {
        return Err(ProviderError::bad_response(
            "media download url must use https or loopback http",
        ));
    }
    if url.host().is_none() {
        return Err(ProviderError::bad_response(
            "media download url is missing its host",
        ));
    }
    if is_forbidden_host(url, allow_loopback) {
        return Err(ProviderError::bad_response(
            "media download url targets a private, link-local or loopback address",
        ));
    }
    Ok(())
}

pub(crate) fn is_localhost_domain(domain: &str) -> bool {
    let trimmed = domain.trim_end_matches('.');
    trimmed.eq_ignore_ascii_case("localhost")
        || trimmed
            .rsplit_once('.')
            .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("localhost"))
}

fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(address) => address.is_loopback(),
        IpAddr::V6(address) => {
            address.is_loopback()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|ipv4| ipv4.is_loopback())
        }
    }
}

fn is_loopback_host(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => is_loopback_ip(IpAddr::V6(address)),
        Some(url::Host::Domain(domain)) => is_localhost_domain(domain),
        None => false,
    }
}

fn is_forbidden_host(url: &Url, allow_loopback: bool) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => forbidden_ip(IpAddr::V4(address), allow_loopback),
        Some(url::Host::Ipv6(address)) => forbidden_ip(IpAddr::V6(address), allow_loopback),
        Some(url::Host::Domain(domain)) => !allow_loopback && is_localhost_domain(domain),
        None => true,
    }
}

fn forbidden_ip(ip: IpAddr, allow_loopback: bool) -> bool {
    if allow_loopback && is_loopback_ip(ip) {
        return false;
    }
    match ip {
        IpAddr::V4(address) => forbidden_ipv4(address),
        IpAddr::V6(address) => forbidden_ipv6(address),
    }
}

fn forbidden_ipv4(address: Ipv4Addr) -> bool {
    let octets = address.octets();
    !(!address.is_private()
        && !address.is_loopback()
        && !address.is_link_local()
        && !address.is_broadcast()
        && !address.is_documentation()
        && !address.is_multicast()
        && octets[0] != 0
        && !(octets[0] == 100 && (octets[1] & 0xc0) == 64)
        && !(octets[0] == 198 && (octets[1] & 0xfe) == 18)
        && !(octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
        && !(octets[0] == 192 && octets[1] == 88 && octets[2] == 99)
        && octets[0] < 240)
}

fn forbidden_ipv6(address: Ipv6Addr) -> bool {
    if let Some(ipv4) = address.to_ipv4_mapped() {
        return forbidden_ipv4(ipv4);
    }
    let segments = address.segments();
    if segments[0] == 0x0064 && segments[1] == 0xff9b {
        if segments[2] == 0x0001 {
            return true;
        }
        if segments[2] == 0 && segments[3] == 0 && segments[4] == 0 && segments[5] == 0 {
            let embedded = Ipv4Addr::new(
                (segments[6] >> 8) as u8,
                segments[6] as u8,
                (segments[7] >> 8) as u8,
                segments[7] as u8,
            );
            return forbidden_ipv4(embedded);
        }
    }
    if segments[0] == 0x2002 {
        let embedded = Ipv4Addr::new(
            (segments[1] >> 8) as u8,
            segments[1] as u8,
            (segments[2] >> 8) as u8,
            segments[2] as u8,
        );
        return forbidden_ipv4(embedded);
    }
    if (segments[0] & 0xe000) != 0x2000 {
        return true;
    }
    if segments[0] == 0x2001 && (segments[1] == 0x0db8 || segments[1] <= 0x01ff) {
        return true;
    }
    if segments[0] == 0x3fff && (segments[1] & 0xf000) == 0 {
        return true;
    }
    if segments[0] == 0x0100 && segments[1] == 0 && segments[2] == 0 && segments[3] == 0 {
        return true;
    }
    address.is_loopback()
        || address.is_unspecified()
        || address.is_multicast()
        || address.is_unique_local()
        || address.is_unicast_link_local()
}

fn is_expired_status(status: u16) -> bool {
    matches!(status, 401 | 403 | 404 | 410)
}

fn retry_after_seconds(response: &reqwest::Response) -> Option<u64> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
}

fn download_timeout() -> ProviderError {
    ProviderError::Network {
        message: "media download timed out".to_owned(),
    }
}

fn normalize_mime(value: &str) -> Option<String> {
    let mime = value.split(';').next()?.trim().to_ascii_lowercase();
    if mime.is_empty() || mime == "application/octet-stream" {
        return None;
    }
    Some(match mime.as_str() {
        "image/jpg" | "image/pjpeg" => "image/jpeg".to_owned(),
        "audio/mp3" => "audio/mpeg".to_owned(),
        "audio/x-wav" | "audio/wave" => "audio/wav".to_owned(),
        "audio/x-flac" => "audio/flac".to_owned(),
        "audio/x-m4a" => "audio/mp4".to_owned(),
        _ => mime,
    })
}

fn detect_mime(bytes: &[u8], hint: &str) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") {
        match &bytes[8..12] {
            b"WEBP" => return Some("image/webp"),
            b"WAVE" => return Some("audio/wav"),
            _ => {}
        }
    }
    if bytes.starts_with(b"fLaC") {
        return Some("audio/flac");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let brand = &bytes[8..12];
        if brand == b"avif" || brand == b"avis" {
            return Some("image/avif");
        }
        if brand == b"M4A " || brand == b"M4B " || hint.starts_with("audio/") {
            return Some("audio/mp4");
        }
        if brand == b"qt  " {
            return Some("video/quicktime");
        }
        return Some("video/mp4");
    }
    if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return Some(if hint.starts_with("audio/") {
            "audio/webm"
        } else {
            "video/webm"
        });
    }
    if bytes.starts_with(b"OggS") {
        return Some(if hint.starts_with("video/") {
            "video/ogg"
        } else if hint == "audio/opus" {
            "audio/opus"
        } else {
            "audio/ogg"
        });
    }
    if bytes.len() >= 2 && bytes[0] == 0xff && (bytes[1] & 0xf6) == 0xf0 {
        return Some("audio/aac");
    }
    if bytes.starts_with(b"ID3")
        || (bytes.len() >= 2
            && bytes[0] == 0xff
            && (bytes[1] & 0xe0) == 0xe0
            && (bytes[1] & 0x06) != 0)
    {
        return Some("audio/mpeg");
    }
    if bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return Some("image/tiff");
    }
    None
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

fn stage_progress(task_id: &TaskId, stage: &'static str) -> TaskEvent<Vec<GeneratedMedia>> {
    TaskEvent::Progress(
        TaskProgress::new(task_id.clone()).with_stage(StageCode::from_static(stage)),
    )
}

fn polling_progress(task_id: &TaskId, fraction: Option<f32>) -> TaskEvent<Vec<GeneratedMedia>> {
    let mut progress =
        TaskProgress::new(task_id.clone()).with_stage(StageCode::from_static("providers.polling"));
    if let Some(fraction) = fraction {
        progress = progress.with_fraction(f64::from(fraction));
    }
    TaskEvent::Progress(progress)
}

fn failed_event(task_id: &TaskId, error: ProviderError) -> TaskEvent<Vec<GeneratedMedia>> {
    TaskEvent::Failed {
        task_id: task_id.clone(),
        error: error.into(),
    }
}

fn failed(
    task_id: &TaskId,
    started: Instant,
    error: ProviderError,
) -> TaskEvent<Vec<GeneratedMedia>> {
    logging::warn!(
        task_id = %task_id,
        error.code = error.code(),
        duration_ms = started.elapsed().as_millis() as u64,
        "providers.media_task_failed"
    );
    failed_event(task_id, error)
}

fn unknown_event(task_id: &TaskId, error: ProviderError) -> TaskEvent<Vec<GeneratedMedia>> {
    TaskEvent::ResultUnknown {
        task_id: task_id.clone(),
        error: error.into(),
    }
}

fn result_unknown(
    task_id: &TaskId,
    started: Instant,
    error: ProviderError,
) -> TaskEvent<Vec<GeneratedMedia>> {
    logging::warn!(
        task_id = %task_id,
        error.code = error.code(),
        duration_ms = started.elapsed().as_millis() as u64,
        "providers.media_task_result_unknown"
    );
    unknown_event(task_id, error)
}

fn succeeded(
    task_id: &TaskId,
    started: Instant,
    output: Vec<GeneratedMedia>,
) -> TaskEvent<Vec<GeneratedMedia>> {
    logging::info!(
        task_id = %task_id,
        items = output.len(),
        duration_ms = started.elapsed().as_millis() as u64,
        "providers.media_task_succeeded"
    );
    TaskEvent::Succeeded {
        task_id: task_id.clone(),
        output,
    }
}

fn cancelled(task_id: &TaskId, started: Instant) -> TaskEvent<Vec<GeneratedMedia>> {
    logging::info!(
        task_id = %task_id,
        duration_ms = started.elapsed().as_millis() as u64,
        "providers.media_task_cancelled"
    );
    TaskEvent::Cancelled {
        task_id: task_id.clone(),
    }
}

fn generate_error(
    task_id: &TaskId,
    started: Instant,
    error: ProviderError,
    locally_cancelled: bool,
) -> TaskEvent<Vec<GeneratedMedia>> {
    match error {
        ProviderError::Cancelled => {
            if locally_cancelled {
                result_unknown(
                    task_id,
                    started,
                    ProviderError::ResultUnknown { remote_id: None },
                )
            } else {
                cancelled(task_id, started)
            }
        }
        error if error.is_task_failed() => failed(task_id, started, error),
        error if error.is_local() => failed(task_id, started, error),
        error if error.code() == "providers.rate_limited" => failed(task_id, started, error),
        error => result_unknown(task_id, started, error),
    }
}

fn download_error(
    task_id: &TaskId,
    started: Instant,
    error: ProviderError,
    remote_id: Option<String>,
) -> TaskEvent<Vec<GeneratedMedia>> {
    match error {
        ProviderError::Cancelled => {
            result_unknown(task_id, started, ProviderError::ResultUnknown { remote_id })
        }
        ProviderError::ResultUnknown {
            remote_id: existing,
        } => result_unknown(
            task_id,
            started,
            ProviderError::ResultUnknown {
                remote_id: existing.or(remote_id),
            },
        ),
        ProviderError::Network { .. }
        | ProviderError::Server { .. }
        | ProviderError::RateLimited { .. } => {
            result_unknown(task_id, started, ProviderError::ResultUnknown { remote_id })
        }
        error => failed(task_id, started, error),
    }
}

fn poll_failed(
    task_id: &TaskId,
    started: Instant,
    error: ProviderError,
    remote_id: Option<String>,
) -> TaskEvent<Vec<GeneratedMedia>> {
    match error {
        error if error.is_task_failed() => failed(task_id, started, error),
        error => accepted_result_unknown(task_id, started, error, remote_id),
    }
}

fn accepted_result_unknown(
    task_id: &TaskId,
    started: Instant,
    error: ProviderError,
    remote_id: Option<String>,
) -> TaskEvent<Vec<GeneratedMedia>> {
    let remote_id = match error {
        ProviderError::ResultUnknown {
            remote_id: existing,
        } => existing.or(remote_id),
        _ => remote_id,
    };
    result_unknown(task_id, started, ProviderError::ResultUnknown { remote_id })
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
    validate_task_object(&data.extra, 0)?;
    Ok(())
}

fn validate_task_object(
    object: &serde_json::Map<String, Value>,
    depth: usize,
) -> Result<(), ProviderError> {
    if depth > 32 {
        return Err(ProviderError::invalid_config(
            "task data must not exceed 32 levels",
        ));
    }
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
    Ok(())
}

fn validate_task_value(value: &Value, depth: usize) -> Result<(), ProviderError> {
    if depth > 32 {
        return Err(ProviderError::invalid_config(
            "task data must not exceed 32 levels",
        ));
    }
    match value {
        Value::Object(object) => validate_task_object(object, depth)?,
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

fn legacy_task_data(
    adapter: &std::sync::Arc<dyn MediaProviderPlugin>,
    checkpoint: &MediaCheckpoint,
) -> Option<ProviderTaskData> {
    if let Some(data) = checkpoint
        .extra
        .get("providerData")
        .and_then(Value::as_object)
        && let Some(mapped) = adapter.legacy_task_data(data)
    {
        return Some(mapped);
    }
    let data = checkpoint.provider_data.as_ref()?;
    if data.extra.is_empty() {
        return None;
    }
    adapter.legacy_task_data(&data.extra)
}

fn remote_id(data: &ProviderTaskData) -> Option<String> {
    data.remote_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

fn remote_identifier(checkpoint: &MediaCheckpoint) -> Option<String> {
    checkpoint.provider_data.as_ref().and_then(remote_id)
}

pub(crate) fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

struct PollStage {
    cancel: CancellationToken,
    delay: Duration,
}

#[derive(PartialEq, Eq)]
enum PollWait {
    Ready,
    Cancelled,
}

impl PollStage {
    fn new(cancel: CancellationToken) -> Self {
        Self {
            cancel,
            delay: Duration::from_secs(1),
        }
    }

    fn reset_backoff(&mut self) {
        self.delay = Duration::from_secs(1);
    }

    async fn sleep_next(&mut self) -> PollWait {
        self.sleep_for(None).await
    }

    async fn sleep_for(&mut self, retry_after_seconds: Option<u64>) -> PollWait {
        let base_delay = self.delay.min(MAX_POLL_BACKOFF);
        let delay = retry_after_seconds
            .map(Duration::from_secs)
            .map_or(base_delay, |server_delay| base_delay.max(server_delay))
            .min(MAX_POLL_BACKOFF);
        tokio::select! {
            _ = self.cancel.cancelled() => PollWait::Cancelled,
            _ = sleep(delay) => {
                self.delay = (base_delay * 2).min(MAX_POLL_BACKOFF);
                PollWait::Ready
            }
        }
    }
}

struct PollRetry {
    logged: bool,
}

impl PollRetry {
    fn new() -> Self {
        Self { logged: false }
    }

    fn record_failure(&mut self, task_id: &TaskId, error: &ProviderError) {
        if !self.logged {
            self.logged = true;
            logging::warn!(
                task_id = %task_id,
                error.code = error.code(),
                "providers.media_poll_retrying"
            );
        }
    }

    fn reset(&mut self) -> bool {
        std::mem::replace(&mut self.logged, false)
    }
}

fn poll_request_timeout(timeouts: MediaTimeouts) -> Duration {
    timeouts.task.max(timeouts.download)
}

async fn cancel_accepted_task(
    adapter: &std::sync::Arc<dyn MediaProviderPlugin>,
    task_id: &TaskId,
    started: Instant,
    data: ProviderTaskData,
    remote_id: Option<String>,
) -> TaskEvent<Vec<GeneratedMedia>> {
    let cancel = CancellationToken::new();
    let context = PluginContext::new(Some(task_id.clone()), cancel);
    match tokio::time::timeout(ACCEPTED_CANCEL_TIMEOUT, adapter.cancel(data, context)).await {
        Ok(Ok(MediaCancel::Confirmed)) => cancelled(task_id, started),
        Ok(Ok(MediaCancel::NotCancellable)) | Ok(Err(_)) | Err(_) => {
            result_unknown(task_id, started, ProviderError::ResultUnknown { remote_id })
        }
    }
}

fn poll_timeout() -> ProviderError {
    ProviderError::Network {
        message: "media poll timed out".to_owned(),
    }
}

fn error_retry_after_seconds(error: &ProviderError) -> Option<u64> {
    match error {
        ProviderError::RateLimited {
            retry_after_seconds,
        } => *retry_after_seconds,
        ProviderError::Detailed { error, .. } => error_retry_after_seconds(error),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    use types::ParamValue;

    fn parse(value: &str) -> Url {
        Url::parse(value).unwrap()
    }

    #[test]
    fn private_link_local_and_loopback_download_targets_are_rejected() {
        for value in [
            "https://10.0.0.1/file.png",
            "https://172.16.4.1/file.png",
            "https://192.168.1.2/file.png",
            "https://127.0.0.1/file.png",
            "https://169.254.1.1/file.png",
            "https://[::1]/file.png",
            "https://[fd00::1]/file.png",
            "https://[fe80::1]/file.png",
            "https://localhost/file.png",
            "https://localhost./file.png",
            "https://sub.localhost/file.png",
            "https://sub.localhost./file.png",
        ] {
            assert!(
                validate_download_url(&parse(value), false).is_err(),
                "{value}"
            );
        }
    }

    #[test]
    fn transition_and_reserved_addresses_are_forbidden() {
        for value in [
            "198.18.0.1",
            "192.0.0.1",
            "192.88.99.1",
            "240.0.0.1",
            "2001::1",
            "2001:2::1",
            "2001:10::1",
            "2001:20::1",
            "2001:db8::1",
            "2002:7f00:1::",
            "2002:c0a8:101::",
            "100::1",
            "3fff::1",
            "::ffff:0:127.0.0.1",
        ] {
            let address = value.parse::<IpAddr>().expect("address");
            assert!(forbidden_ip(address, false), "{value}");
        }
        for value in ["8.8.8.8", "2606:4700:4700::1111", "64:ff9b::808:808"] {
            let address = value.parse::<IpAddr>().expect("address");
            assert!(!forbidden_ip(address, false), "{value}");
        }
    }

    #[test]
    fn loopback_initial_urls_reject_private_and_metadata_redirects() {
        assert!(validate_download_url(&parse("https://10.0.0.1/file.png"), true).is_err());
        assert!(
            validate_download_url(&parse("https://169.254.169.254/latest/meta-data"), true)
                .is_err()
        );
        assert!(validate_download_url(&parse("http://127.0.0.1:8080/file.png"), true).is_ok());
        assert!(validate_download_url(&parse("https://localhost./file.png"), true).is_ok());
        assert!(validate_download_url(&parse("http://sub.localhost/file.png"), true).is_ok());
        assert!(validate_download_url(&parse("https://[::1]/file.png"), true).is_ok());
        assert!(
            validate_download_url(&parse("https://cdn.example.invalid/file.png"), false).is_ok()
        );
    }

    #[test]
    fn validate_assets_rejects_empty_results() {
        assert!(validate_assets(&[], MediaType::Image).is_err());
    }

    #[test]
    fn download_urls_reject_credentials_plain_http_and_fragments() {
        assert!(
            validate_download_url(&parse("https://user:key@example.invalid/a.png"), false).is_err()
        );
        assert!(validate_download_url(&parse("http://example.invalid/a.png"), false).is_err());
        assert!(
            validate_download_url(&parse("https://example.invalid/a.png#part"), false).is_err()
        );
        assert!(validate_download_url(&parse("file:///tmp/a.png"), false).is_err());
    }

    #[test]
    fn submission_rate_limit_is_a_failure_not_result_unknown() {
        let task_id = TaskId::new();
        let started = Instant::now();
        for error in [
            ProviderError::RateLimited {
                retry_after_seconds: Some(30),
            },
            ProviderError::Detailed {
                error: Box::new(ProviderError::RateLimited {
                    retry_after_seconds: None,
                }),
                detail_key: "providers.rate_limited".to_owned(),
            },
        ] {
            let event = generate_error(&task_id, started, error, false);
            assert!(
                matches!(
                    &event,
                    TaskEvent::Failed { error, .. }
                        if error.code().as_str() == "providers.rate_limited"
                ),
                "unexpected event: {event:?}"
            );
        }
    }

    #[test]
    fn magic_numbers_take_precedence_over_declared_media_types() {
        assert_eq!(
            detect_mime(
                &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0],
                "video/mp4"
            ),
            Some("image/png")
        );
        assert_eq!(
            detect_mime(&[0xff, 0xd8, 0xff, 0xe0], ""),
            Some("image/jpeg")
        );
        let mut audio = vec![0, 0, 0, 0x20];
        audio.extend_from_slice(b"ftypM4A ");
        assert_eq!(detect_mime(&audio, "video/mp4"), Some("audio/mp4"));
        let mut video = vec![0, 0, 0, 0x18];
        video.extend_from_slice(b"ftypisom");
        assert_eq!(detect_mime(&video, ""), Some("video/mp4"));
        assert_eq!(detect_mime(b"not a media file", ""), None);
    }

    #[test]
    fn hop_loopback_allowance_does_not_persist_to_external_redirects() {
        let initial = parse("http://127.0.0.1:8080/start");
        let external_http = parse("http://attacker.example/rebind");
        let external_https = parse("https://attacker.example/file.png");
        assert!(hop_allows_loopback(true, &initial));
        assert!(!hop_allows_loopback(true, &external_http));
        assert!(!hop_allows_loopback(true, &external_https));
        assert!(
            validate_download_url(&external_http, hop_allows_loopback(true, &external_http))
                .is_err()
        );
        assert!(
            validate_download_url(&external_https, hop_allows_loopback(true, &external_https))
                .is_ok()
        );
    }

    struct ValidationSink;

    impl TaskCheckpointSink for ValidationSink {
        fn save<'a>(
            &'a self,
            _task_id: &'a TaskId,
            _checkpoint: &'a MediaCheckpoint,
        ) -> futures::future::BoxFuture<'a, Result<(), ProviderError>> {
            Box::pin(async { Ok(()) })
        }
    }

    struct ValidationSchemaPlugin {
        descriptor: ProviderDescriptor,
        schema: ModelParameterSchema,
    }

    impl MediaProviderPlugin for ValidationSchemaPlugin {
        fn descriptor(&self) -> ProviderDescriptor {
            self.descriptor.clone()
        }

        fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
            (model_id == self.schema.model).then(|| self.schema.clone())
        }

        fn adapter_identity(&self) -> &str {
            "validation-schema-1"
        }

        fn generate(
            &self,
            _request: MediaRequest,
            _context: PluginContext,
        ) -> futures::future::BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
            Box::pin(async { Err(ProviderError::unsupported("not used")) })
        }

        fn resume(
            &self,
            _data: ProviderTaskData,
            _context: PluginContext,
        ) -> futures::future::BoxFuture<'_, Result<MediaPoll, ProviderError>> {
            Box::pin(async { Ok(MediaPoll::Pending(None)) })
        }

        fn cancel(
            &self,
            _data: ProviderTaskData,
            _context: PluginContext,
        ) -> futures::future::BoxFuture<'_, Result<MediaCancel, ProviderError>> {
            Box::pin(async { Ok(MediaCancel::NotCancellable) })
        }

        fn price(
            &self,
            _request: PriceRequest,
            _context: PluginContext,
        ) -> futures::future::BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
            Box::pin(async { Ok(None) })
        }

        fn balance(
            &self,
            _context: PluginContext,
        ) -> futures::future::BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
            Box::pin(async { Err(ProviderError::unsupported("not used")) })
        }
    }

    #[tokio::test]
    async fn generate_reports_schema_diagnostics_when_parameters_are_invalid() {
        let model_id = "gemini-omni-1.2-flash";
        let schema = ModelParameterSchema::new("test", model_id, "video", MediaType::Video)
            .with_parameter(ParameterSpec::new(
                "duration",
                ParameterValueType::Integer {
                    minimum: Some(1),
                    maximum: Some(30),
                },
            ));
        let mut descriptor = ProviderDescriptor::new("test", "Test", "1");
        descriptor.models = vec![ProviderModel::new(
            model_id,
            "Video",
            ProviderModelType::Video,
        )];
        let mut registry = ProviderRegistry::new();
        registry
            .register_plugin(
                MediaProviderConfig::new("test", "revision-1"),
                std::sync::Arc::new(ValidationSchemaPlugin { descriptor, schema }),
            )
            .unwrap();
        let client = MediaClient::new(registry, std::sync::Arc::new(ValidationSink)).unwrap();
        let mut video = VideoRequest::new(MediaSelection::new("test", model_id), "waves at sunset");
        video.duration = Some(8.5);
        let events = client
            .generate(
                TaskId::new(),
                MediaRequest::Video(video),
                CancellationToken::new(),
            )
            .collect::<Vec<_>>()
            .await;
        let Some(TaskEvent::Failed { error, .. }) = events.last() else {
            panic!("expected a failed terminal event");
        };
        assert_eq!(error.code().as_str(), "providers.invalid_config");
        let Some(ParamValue::Text(message)) = error.params().get("message") else {
            panic!("expected an invalid config message");
        };
        assert!(message.contains("duration"), "{message}");
        assert!(message.contains("providers.parameter_invalid"), "{message}");
        assert!(message.contains("at params.duration"), "{message}");
        assert!(!message.contains("waves at sunset"), "{message}");
    }

    #[test]
    fn validate_task_data_rejects_top_level_credential_keys() {
        let mut extra = serde_json::Map::new();
        extra.insert("apiKey".to_owned(), Value::String("plain-value".to_owned()));
        let data = ProviderTaskData::new("remote-1").with_extra(extra);
        assert!(matches!(
            validate_task_data(&data),
            Err(ProviderError::InvalidConfig { .. })
        ));
    }
}
