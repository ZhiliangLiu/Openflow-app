use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use futures::future::BoxFuture;
use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use types::CancellationToken;
use url::Url;

use crate::contracts::*;
use crate::media::{http_client, now_millis};
use crate::readonly::{DEFAULT_BALANCE_DEADLINE, DEFAULT_PRICE_DEADLINE, retry};
use logging::Secret;

const TEMPLATE_VERSION: u32 = 1;
const UNSUPPORTED_TOP_LEVEL_FIELDS: [&str; 5] = [
    "modelsUrl",
    "refreshToken",
    "refreshUrl",
    "tokenUrl",
    "oauth",
];
const UNSUPPORTED_MAPPING_FIELDS: [&str; 5] = ["expression", "expr", "concat", "join", "script"];

pub(crate) struct TemplateAdapter {
    base_url: Url,
    headers: Vec<(String, String)>,
    authentication: TemplateAuth,
    secret: Arc<Secret<String>>,
    http: reqwest::Client,
    descriptor: ProviderDescriptor,
    identity: String,
    operations: Operations,
    balance: Option<ReadOperation>,
    asset_origins: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum TemplateAuth {
    None,
    Bearer,
    Header { name: String },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemplateDocument {
    version: u32,
    id: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    readme: Option<String>,
    base_url: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    authentication: TemplateAuth,
    #[serde(default)]
    models: Vec<Value>,
    #[serde(default)]
    rules: Vec<Value>,
    operations: Operations,
    #[serde(default)]
    balance: Option<ReadOperation>,
    #[serde(default)]
    asset_origins: Vec<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Operations {
    #[serde(default)]
    image: Option<MediaOperations>,
    #[serde(default)]
    video: Option<MediaOperations>,
    #[serde(default)]
    audio: Option<MediaOperations>,
}

impl Operations {
    fn get(&self, media_type: MediaType) -> Option<&MediaOperations> {
        match media_type {
            MediaType::Image => self.image.as_ref(),
            MediaType::Video => self.video.as_ref(),
            MediaType::Audio => self.audio.as_ref(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
struct MediaOperations {
    #[serde(default)]
    generate: Option<GenerateOperation>,
    #[serde(default)]
    price: Option<ReadOperation>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GenerateOperation {
    request: RequestTemplate,
    response: ResponseTemplate,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ResponseTemplate {
    Sync {
        assets: String,
        #[serde(rename = "assetUrl")]
        asset_url: String,
        #[serde(rename = "assetMimeType", default)]
        asset_mime_type: Option<String>,
    },
    Async {
        #[serde(rename = "remoteId")]
        remote_id: String,
        poll: Box<PollTemplate>,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PollTemplate {
    request: RequestTemplate,
    status: String,
    pending: Vec<String>,
    succeeded: Vec<String>,
    failed: Vec<String>,
    #[serde(default)]
    progress: Option<String>,
    assets: String,
    asset_url: String,
    #[serde(default)]
    asset_mime_type: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct ReadOperation {
    request: RequestTemplate,
    response: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
struct RequestTemplate {
    method: String,
    path: String,
    #[serde(default)]
    query: Option<Map<String, Value>>,
    #[serde(default)]
    json: Option<Value>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl TemplateAdapter {
    pub(crate) fn parse(
        config: &MediaProviderConfig,
        document: &[u8],
        secret: Secret<String>,
    ) -> Result<Arc<dyn MediaProviderPlugin>, ProviderError> {
        let digest: String = Sha256::digest(document)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let identity = format!("template-{digest}");
        let value: Value = serde_json::from_slice(document).map_err(|error| {
            ProviderError::invalid_config(format!("template is not valid JSON: {error}"))
        })?;
        validate_document_boundary(&value)?;
        let document: TemplateDocument = serde_json::from_value(value).map_err(|error| {
            ProviderError::invalid_config(format!("template is not valid JSON: {error}"))
        })?;
        let adapter = Self::from_document(config, document, secret, identity)?;
        Ok(Arc::new(adapter))
    }

    fn from_document(
        config: &MediaProviderConfig,
        document: TemplateDocument,
        secret: Secret<String>,
        identity: String,
    ) -> Result<Self, ProviderError> {
        if document.version != TEMPLATE_VERSION {
            return Err(ProviderError::invalid_config(format!(
                "unsupported template version {}",
                document.version
            )));
        }
        if document.id != config.id {
            return Err(ProviderError::invalid_config(
                "template id does not match its registration id",
            ));
        }
        if document.id.trim().is_empty() {
            return Err(ProviderError::invalid_config("template id is empty"));
        }
        if document
            .label
            .as_ref()
            .is_some_and(|label| label.trim().is_empty())
        {
            return Err(ProviderError::invalid_config("template label is empty"));
        }
        if document.rules.len() > 1000
            || document
                .readme
                .as_ref()
                .is_some_and(|readme| readme.len() > 100_000)
        {
            return Err(ProviderError::invalid_config(
                "template metadata exceeds its size limit",
            ));
        }
        if !document.extra.is_empty() {
            logging::debug!(provider_id = %config.id, "providers.template_contains_unknown_top_level_fields");
        }
        let base_url = normalize_base_url(&document.base_url)?;
        let asset_origins = document
            .asset_origins
            .iter()
            .map(|origin| origin_key(origin))
            .collect::<Result<Vec<_>, _>>()?;
        let headers = validate_headers(&document.headers)?;
        validate_authentication(&document.authentication, &headers)?;
        let models = template_models(&document.models)?;
        validate_operations(&document.operations)?;
        if let Some(balance) = &document.balance {
            validate_balance(balance)?;
        }
        let supports_price = [
            &document.operations.image,
            &document.operations.video,
            &document.operations.audio,
        ]
        .into_iter()
        .flatten()
        .any(|operation| operation.price.is_some());
        let mut descriptor = ProviderDescriptor::new(
            document.id.clone(),
            document.label.unwrap_or_else(|| document.id.clone()),
            "1",
        );
        descriptor.icon = document.icon;
        descriptor.readme = document.readme;
        descriptor.models = models;
        descriptor.rules = document.rules;
        descriptor.supports_price = supports_price;
        descriptor.supports_balance = document.balance.is_some();
        descriptor.timeouts = MediaTimeouts::new(
            Duration::from_secs(120),
            Duration::from_secs(30 * 60),
            Duration::from_secs(120),
        );
        Ok(Self {
            base_url,
            headers,
            authentication: document.authentication,
            secret: Arc::new(secret),
            http: http_client()?,
            descriptor,
            identity,
            operations: document.operations,
            balance: document.balance,
            asset_origins,
        })
    }

    fn secret(&self) -> &str {
        self.secret.expose()
    }

    async fn send(
        &self,
        request: &RequestTemplate,
        input: &Value,
        cancel: &CancellationToken,
        is_submission: bool,
    ) -> Result<Value, ProviderError> {
        let method = request
            .method
            .parse::<reqwest::Method>()
            .map_err(|_| ProviderError::invalid_config("template request method is invalid"))?;
        if method == reqwest::Method::GET && request.json.is_some() {
            return Err(ProviderError::invalid_config(
                "GET template requests cannot have a JSON body",
            ));
        }
        let path = render_path(&request.path, input)?;
        let mut url = self.base_url.join(&path).map_err(|error| {
            ProviderError::invalid_config(format!("template request path is invalid: {error}"))
        })?;
        if url.origin() != self.base_url.origin() {
            return Err(ProviderError::invalid_config(
                "template request path escaped base origin",
            ));
        }
        if let Some(query) = &request.query {
            let mut pairs = url.query_pairs_mut();
            for (name, value) in query {
                let Some(value) = resolve_template(value, input)? else {
                    continue;
                };
                let value = match value {
                    Value::String(value) => value,
                    Value::Number(number) => number.to_string(),
                    Value::Bool(value) => value.to_string(),
                    _ => {
                        return Err(ProviderError::invalid_config(
                            "template query values must be scalar",
                        ));
                    }
                };
                pairs.append_pair(name, &value);
            }
        }
        let mut builder = self
            .http
            .request(method, url)
            .timeout(Duration::from_secs(120));
        builder = builder.header(reqwest::header::ACCEPT, "application/json");
        if let Some(json) = &request.json {
            let Some(body) = resolve_template(json, input)? else {
                return Err(ProviderError::invalid_config(
                    "template JSON body resolved to nothing",
                ));
            };
            let encoded = serde_json::to_vec(&body).map_err(|error| {
                ProviderError::invalid_config(format!(
                    "template JSON body serialization failed: {error}"
                ))
            })?;
            if encoded.len() as u64 > 64 * 1024 * 1024 {
                return Err(ProviderError::RequestTooLarge {
                    budget: RequestBudget::Request,
                    limit: 64 * 1024 * 1024,
                    size: Some(encoded.len() as u64),
                    image_index: None,
                });
            }
            builder = builder.json(&body);
        }
        for (name, value) in &self.headers {
            let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| ProviderError::invalid_config("template header name is invalid"))?;
            let value = reqwest::header::HeaderValue::from_str(value)
                .map_err(|_| ProviderError::invalid_config("template header value is invalid"))?;
            builder = builder.header(name, value);
        }
        match &self.authentication {
            TemplateAuth::None => {}
            TemplateAuth::Bearer => {
                if !self.secret().is_empty() {
                    let mut value = reqwest::header::HeaderValue::from_str(&format!(
                        "Bearer {}",
                        self.secret()
                    ))
                    .map_err(|_| {
                        ProviderError::invalid_config(
                            "template secret contains invalid header characters",
                        )
                    })?;
                    value.set_sensitive(true);
                    builder = builder.header(reqwest::header::AUTHORIZATION, value);
                }
            }
            TemplateAuth::Header { name } => {
                let name =
                    reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| {
                        ProviderError::invalid_config("template auth header is invalid")
                    })?;
                let mut value =
                    reqwest::header::HeaderValue::from_str(self.secret()).map_err(|_| {
                        ProviderError::invalid_config(
                            "template secret contains invalid header characters",
                        )
                    })?;
                value.set_sensitive(true);
                builder = builder.header(name, value);
            }
        }
        if cancel.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        let response = tokio::select! {
            _ = cancel.cancelled() => {
                if is_submission {
                    return Err(ProviderError::ResultUnknown { remote_id: None });
                }
                return Err(ProviderError::Cancelled);
            }
            response = builder.send() => response,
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
        let bytes = read_limited_body(
            response,
            8 * 1024 * 1024,
            cancel,
            self.secret(),
            is_submission,
        )
        .await?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|error| {
            ProviderError::bad_response(crate::redact::sanitize(
                &format!("template response is not valid JSON: {error}"),
                self.secret(),
            ))
        })
    }

    async fn generate(
        &self,
        request: MediaRequest,
        context: PluginContext,
    ) -> Result<MediaSubmission, ProviderError> {
        let media_type = request.media_type();
        let Some(operations) = self.operations.get(media_type) else {
            return Err(ProviderError::unsupported(
                "template does not declare this media type",
            ));
        };
        let Some(generate) = &operations.generate else {
            return Err(ProviderError::unsupported(
                "template does not declare generation for this media type",
            ));
        };
        let input = template_request_value(&request)?;
        let response = self
            .send(&generate.request, &input, &context.cancel, true)
            .await?;
        match &generate.response {
            ResponseTemplate::Sync {
                assets,
                asset_url,
                asset_mime_type,
            } => {
                let assets = read_assets(
                    &response,
                    assets,
                    asset_url,
                    asset_mime_type.as_deref(),
                    media_type,
                    &self.asset_origins,
                    &self.base_url,
                )?;
                Ok(MediaSubmission::Complete(assets))
            }
            ResponseTemplate::Async { remote_id, poll } => {
                let id = lookup_pointer(&response, remote_id)
                    .and_then(Value::as_str)
                    .filter(|id| !id.trim().is_empty())
                    .ok_or_else(|| {
                        ProviderError::bad_response("template response is missing a remote id")
                    })?;
                validate_remote_id(id)?;
                if poll
                    .request
                    .method
                    .parse::<reqwest::Method>()
                    .map_err(|_| ProviderError::invalid_config("template poll method is invalid"))?
                    != reqwest::Method::GET
                {
                    return Err(ProviderError::invalid_config("template poll must use GET"));
                }
                let mut extra = Map::new();
                extra.insert(
                    "kind".to_owned(),
                    Value::String(media_type.as_str().to_owned()),
                );
                Ok(MediaSubmission::Accepted(
                    ProviderTaskData::new(id).with_extra(extra),
                ))
            }
        }
    }

    async fn resume(
        &self,
        data: ProviderTaskData,
        context: PluginContext,
    ) -> Result<MediaPoll, ProviderError> {
        let Some(kind) = data.extra.get("kind").and_then(Value::as_str) else {
            return Err(ProviderError::invalid_config(
                "template task data is missing a media type",
            ));
        };
        let media_type = match kind {
            "image" => MediaType::Image,
            "video" => MediaType::Video,
            "audio" => MediaType::Audio,
            _ => {
                return Err(ProviderError::invalid_config(
                    "template task data has an invalid media type",
                ));
            }
        };
        let Some(operations) = self.operations.get(media_type) else {
            return Err(ProviderError::unsupported(
                "template does not declare this media type",
            ));
        };
        let Some(generate) = &operations.generate else {
            return Err(ProviderError::unsupported(
                "template does not declare generation for this media type",
            ));
        };
        let ResponseTemplate::Async { poll, .. } = &generate.response else {
            return Err(ProviderError::unsupported(
                "template generation is not resumable",
            ));
        };
        let Some(remote_id) = data.remote_id.as_deref() else {
            return Err(ProviderError::bad_response("template remote id is invalid"));
        };
        validate_remote_id(remote_id)?;
        let input = serde_json::json!({
            "remoteId": remote_id,
            "kind": kind,
            "task": data.extra,
        });
        let response = self
            .send(&poll.request, &input, &context.cancel, false)
            .await?;
        let status = lookup_pointer(&response, &poll.status)
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ProviderError::bad_response("template poll response is missing a status")
            })?;
        if poll.pending.iter().any(|value| value == status) {
            let progress = poll
                .progress
                .as_ref()
                .and_then(|pointer| lookup_pointer(&response, pointer))
                .and_then(Value::as_f64)
                .map(|value| {
                    if value <= 1.0 {
                        value as f32
                    } else {
                        (value / 100.0) as f32
                    }
                });
            return Ok(MediaPoll::Pending(progress));
        }
        if poll.succeeded.iter().any(|value| value == status) {
            let assets = read_assets(
                &response,
                &poll.assets,
                &poll.asset_url,
                poll.asset_mime_type.as_deref(),
                media_type,
                &self.asset_origins,
                &self.base_url,
            )?;
            return Ok(MediaPoll::Complete(assets));
        }
        if poll.failed.iter().any(|value| value == status) {
            return Ok(MediaPoll::Failed(ProviderError::task_failed(format!(
                "template task failed with status {status}"
            ))));
        }
        Ok(MediaPoll::Failed(ProviderError::bad_response(format!(
            "template task returned unknown status {status}"
        ))))
    }

    async fn price(
        &self,
        request: PriceRequest,
        context: PluginContext,
    ) -> Result<Option<ProviderPrice>, ProviderError> {
        let Some(kind) = request.kind else {
            return Err(ProviderError::invalid_config(
                "price request is missing a media type",
            ));
        };
        let Some(operations) = self.operations.get(kind) else {
            return Ok(None);
        };
        let Some(operation) = &operations.price else {
            return Ok(None);
        };
        let input = price_request_value(&request);
        let response = retry(DEFAULT_PRICE_DEADLINE, &context.cancel, || {
            Box::pin(self.send(&operation.request, &input, &context.cancel, false))
        })
        .await?;
        let price = operation
            .response
            .get("price")
            .and_then(|pointer| lookup_pointer(&response, pointer))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let Some(price) = price else {
            return Ok(None);
        };
        let tips = operation
            .response
            .get("tips")
            .and_then(|pointer| lookup_pointer(&response, pointer))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let total_amount = operation
            .response
            .get("totalAmount")
            .and_then(|pointer| lookup_pointer(&response, pointer))
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite() && *value >= 0.0);
        Ok(Some(ProviderPrice {
            price,
            tips,
            total_amount,
        }))
    }

    async fn balance(&self, context: PluginContext) -> Result<ProviderBalance, ProviderError> {
        let Some(operation) = &self.balance else {
            return Err(ProviderError::unsupported(
                "template does not expose a balance operation",
            ));
        };
        let input = Value::Object(Map::new());
        let response = retry(DEFAULT_BALANCE_DEADLINE, &context.cancel, || {
            Box::pin(self.send(&operation.request, &input, &context.cancel, false))
        })
        .await?;
        let balance = operation
            .response
            .get("balance")
            .and_then(|pointer| lookup_pointer(&response, pointer))
            .and_then(Value::as_f64)
            .ok_or_else(|| {
                ProviderError::bad_response("template balance response is missing balance")
            })?;
        let unit = operation
            .response
            .get("unit")
            .and_then(|pointer| lookup_pointer(&response, pointer))
            .and_then(Value::as_str)
            .filter(|unit| !unit.trim().is_empty())
            .ok_or_else(|| {
                ProviderError::bad_response("template balance response is missing unit")
            })?
            .to_owned();
        let key_balance = operation
            .response
            .get("keyBalance")
            .and_then(|pointer| lookup_pointer(&response, pointer))
            .map(|value| match value {
                Value::Null => KeyBalance::Unlimited,
                Value::Number(number) => number
                    .as_f64()
                    .map(KeyBalance::Limited)
                    .unwrap_or(KeyBalance::Unavailable),
                _ => KeyBalance::Unavailable,
            })
            .unwrap_or(KeyBalance::Unavailable);
        let total_consumption = operation
            .response
            .get("totalConsumption")
            .and_then(|pointer| lookup_pointer(&response, pointer))
            .and_then(Value::as_f64);
        let total_recharge = operation
            .response
            .get("totalRecharge")
            .and_then(|pointer| lookup_pointer(&response, pointer))
            .and_then(Value::as_f64);
        Ok(ProviderBalance {
            balance,
            unit,
            key_balance,
            total_consumption,
            total_recharge,
        })
    }
}

impl MediaProviderPlugin for TemplateAdapter {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        let model = self
            .descriptor
            .models
            .iter()
            .find(|model| model.id == model_id)?;
        let media_type = match model.model_type {
            ProviderModelType::Text => return None,
            ProviderModelType::Image => MediaType::Image,
            ProviderModelType::Video => MediaType::Video,
            ProviderModelType::Audio => MediaType::Audio,
        };
        let mut schema =
            ModelParameterSchema::new(&self.descriptor.id, model_id, "template", media_type)
                .allow_unknown_parameters(true);
        schema.supports_negative_prompt = media_type != MediaType::Audio;
        schema = match media_type {
            MediaType::Image => schema
                .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 64))
                .with_input_role(InputRoleSpec::new(ReferenceRole::StyleReference, 8))
                .with_input_role(InputRoleSpec::single(ReferenceRole::InpaintMask))
                .with_input_role(InputRoleSpec::new(ReferenceRole::Attachment, 64)),
            MediaType::Video => schema
                .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 64))
                .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceVideo, 16))
                .with_input_role(InputRoleSpec::new(ReferenceRole::AudioReference, 16))
                .with_input_role(InputRoleSpec::single(ReferenceRole::FirstFrame))
                .with_input_role(InputRoleSpec::single(ReferenceRole::LastFrame))
                .with_input_role(InputRoleSpec::new(ReferenceRole::Attachment, 16)),
            MediaType::Audio => schema
                .with_input_role(InputRoleSpec::new(ReferenceRole::VoiceReference, 4))
                .with_input_role(InputRoleSpec::new(ReferenceRole::AudioReference, 16))
                .with_input_role(InputRoleSpec::new(ReferenceRole::BackgroundAudio, 4))
                .with_input_role(InputRoleSpec::new(ReferenceRole::LipSyncAudio, 2))
                .with_input_role(InputRoleSpec::new(ReferenceRole::Attachment, 16)),
        };
        Some(schema)
    }

    fn adapter_identity(&self) -> &str {
        &self.identity
    }

    fn generate(
        &self,
        request: MediaRequest,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        Box::pin(self.generate(request, context))
    }

    fn resume(
        &self,
        data: ProviderTaskData,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(self.resume(data, context))
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        Box::pin(async { Ok(MediaCancel::NotCancellable) })
    }

    fn price(
        &self,
        request: PriceRequest,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        Box::pin(self.price(request, context))
    }

    fn balance(
        &self,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(self.balance(context))
    }
}

fn template_models(models: &[Value]) -> Result<Vec<ProviderModel>, ProviderError> {
    if models.is_empty() {
        return Err(ProviderError::invalid_config(
            "template must declare at least one model",
        ));
    }
    if models.len() > 2000 {
        return Err(ProviderError::invalid_config(
            "template must not declare more than 2000 models",
        ));
    }
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for model in models {
        let object = model
            .as_object()
            .ok_or_else(|| ProviderError::invalid_config("template model must be an object"))?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| ProviderError::invalid_config("template model is missing an id"))?;
        if !seen.insert(id.to_owned()) {
            return Err(ProviderError::invalid_config(
                "template model ids must be unique",
            ));
        }
        let label = object
            .get("label")
            .and_then(Value::as_str)
            .filter(|label| !label.trim().is_empty())
            .ok_or_else(|| ProviderError::invalid_config("template model is missing a label"))?;
        let model_type = match object.get("type").and_then(Value::as_str) {
            Some("text") => ProviderModelType::Text,
            Some("image") => ProviderModelType::Image,
            Some("video") => ProviderModelType::Video,
            Some("audio") => ProviderModelType::Audio,
            _ => {
                return Err(ProviderError::invalid_config(
                    "template model type is invalid",
                ));
            }
        };
        let mut extra = object.clone();
        extra.remove("id");
        extra.remove("label");
        extra.remove("type");
        result.push(ProviderModel::new(id, label, model_type).with_extra(extra));
    }
    Ok(result)
}

fn unsupported_field(field: &str) -> ProviderError {
    ProviderError::invalid_config(format!("template version 1 does not support field {field}"))
}

fn validate_document_boundary(document: &Value) -> Result<(), ProviderError> {
    let Some(object) = document.as_object() else {
        return Err(ProviderError::invalid_config(
            "template document must be an object",
        ));
    };
    for field in UNSUPPORTED_TOP_LEVEL_FIELDS {
        if object.contains_key(field) {
            return Err(unsupported_field(field));
        }
    }
    if let Some(models) = object.get("models")
        && !models.is_array()
    {
        return Err(unsupported_field("models"));
    }
    if let Some(authentication) = object.get("authentication") {
        let Some(authentication) = authentication.as_object() else {
            return Err(unsupported_field("authentication"));
        };
        let allowed: &[&str] = match authentication.get("type").and_then(Value::as_str) {
            Some("none" | "bearer") => &["type"],
            Some("header") => &["type", "name"],
            _ => return Err(unsupported_field("authentication.type")),
        };
        if let Some(field) = authentication
            .keys()
            .find(|key| !allowed.contains(&key.as_str()))
        {
            return Err(unsupported_field(field));
        }
    }
    Ok(())
}

fn validate_operations(operations: &Operations) -> Result<(), ProviderError> {
    if operations
        .image
        .as_ref()
        .and_then(|operation| operation.generate.as_ref())
        .is_none()
        && operations
            .video
            .as_ref()
            .and_then(|operation| operation.generate.as_ref())
            .is_none()
        && operations
            .audio
            .as_ref()
            .and_then(|operation| operation.generate.as_ref())
            .is_none()
    {
        return Err(ProviderError::invalid_config(
            "template must declare at least one generation operation",
        ));
    }
    for operation in [&operations.image, &operations.video, &operations.audio]
        .into_iter()
        .flatten()
    {
        if let Some(generate) = &operation.generate {
            validate_request(&generate.request, true)?;
            if generate.request.method != "POST" {
                return Err(ProviderError::invalid_config(
                    "template generation requests must use POST",
                ));
            }
            match &generate.response {
                ResponseTemplate::Sync {
                    assets,
                    asset_url,
                    asset_mime_type,
                } => {
                    validate_pointer(assets)?;
                    validate_pointer(asset_url)?;
                    if let Some(pointer) = asset_mime_type {
                        validate_pointer(pointer)?;
                    }
                }
                ResponseTemplate::Async { remote_id, poll } => {
                    validate_pointer(remote_id)?;
                    validate_request(&poll.request, false)?;
                    if poll.request.method != "GET" {
                        return Err(unsupported_field("poll.request.method"));
                    }
                    validate_pointer(&poll.status)?;
                    validate_pointer(&poll.assets)?;
                    validate_pointer(&poll.asset_url)?;
                    if let Some(pointer) = &poll.asset_mime_type {
                        validate_pointer(pointer)?;
                    }
                    if let Some(pointer) = &poll.progress {
                        validate_pointer(pointer)?;
                    }
                    if poll.pending.is_empty()
                        || poll.succeeded.is_empty()
                        || poll.failed.is_empty()
                        || poll
                            .pending
                            .iter()
                            .chain(poll.succeeded.iter())
                            .chain(poll.failed.iter())
                            .any(|status| status.trim().is_empty())
                        || poll.pending.iter().any(|status| {
                            poll.succeeded.contains(status) || poll.failed.contains(status)
                        })
                        || poll
                            .succeeded
                            .iter()
                            .any(|status| poll.failed.contains(status))
                    {
                        return Err(ProviderError::invalid_config(
                            "template poll statuses must be non-empty and mutually exclusive",
                        ));
                    }
                }
            }
        }
        if let Some(price) = &operation.price {
            validate_request(&price.request, false)?;
            validate_pointer(price.response.get("price").ok_or_else(|| {
                ProviderError::invalid_config("template price mapping is missing price")
            })?)?;
            for pointer in price.response.values() {
                validate_pointer(pointer)?;
            }
        }
    }
    Ok(())
}

fn validate_balance(balance: &ReadOperation) -> Result<(), ProviderError> {
    validate_request(&balance.request, false)?;
    for field in ["balance", "unit"] {
        validate_pointer(balance.response.get(field).ok_or_else(|| {
            ProviderError::invalid_config(format!("template balance mapping is missing {field}"))
        })?)?;
    }
    for pointer in balance.response.values() {
        validate_pointer(pointer)?;
    }
    Ok(())
}

fn validate_request(request: &RequestTemplate, generate: bool) -> Result<(), ProviderError> {
    if let Some(field) = request.extra.keys().next() {
        return Err(unsupported_field(field));
    }
    let method = request
        .method
        .parse::<reqwest::Method>()
        .map_err(|_| ProviderError::invalid_config("template request method is invalid"))?;
    if generate && method != reqwest::Method::POST {
        return Err(ProviderError::invalid_config(
            "template generation requests must use POST",
        ));
    }
    if !generate && !matches!(method, reqwest::Method::GET | reqwest::Method::POST) {
        return Err(ProviderError::invalid_config(
            "template read requests must use GET or POST",
        ));
    }
    validate_path(&request.path)?;
    if method == reqwest::Method::GET && request.json.is_some() {
        return Err(ProviderError::invalid_config(
            "GET template requests cannot have a JSON body",
        ));
    }
    if let Some(json) = &request.json {
        validate_mapping(json)?;
    }
    if let Some(query) = &request.query {
        for value in query.values() {
            validate_mapping(value)?;
        }
    }
    Ok(())
}

fn validate_mapping(value: &Value) -> Result<(), ProviderError> {
    match value {
        Value::Array(values) => {
            for value in values {
                validate_mapping(value)?;
            }
        }
        Value::Object(object) => {
            if let Some(field) = object
                .keys()
                .find(|key| UNSUPPORTED_MAPPING_FIELDS.contains(&key.as_str()))
            {
                return Err(unsupported_field(field));
            }
            if object.contains_key("from") {
                let pointer = object.get("from").and_then(Value::as_str).ok_or_else(|| {
                    ProviderError::invalid_config("template mapping is missing a pointer")
                })?;
                validate_pointer(pointer)?;
                if let Some(field) = object
                    .keys()
                    .find(|key| key.as_str() != "from" && key.as_str() != "optional")
                {
                    return Err(unsupported_field(field));
                }
                if let Some(optional) = object.get("optional")
                    && !optional.is_boolean()
                {
                    return Err(ProviderError::invalid_config(
                        "template mapping optional must be a boolean",
                    ));
                }
            } else if object.contains_key("const") {
                if let Some(field) = object.keys().find(|key| key.as_str() != "const") {
                    return Err(unsupported_field(field));
                }
            } else {
                for value in object.values() {
                    validate_mapping(value)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_pointer(pointer: &str) -> Result<(), ProviderError> {
    if !pointer.starts_with('/') {
        return Err(ProviderError::invalid_config(
            "template pointer must start with a slash",
        ));
    }
    if pointer.contains("//") {
        return Err(ProviderError::invalid_config(
            "template pointer has an empty segment",
        ));
    }
    Ok(())
}

fn validate_path(path: &str) -> Result<(), ProviderError> {
    if path.trim().is_empty()
        || path.starts_with('/')
        || path.contains("://")
        || path.contains('?')
        || path.contains('#')
        || path.contains('\\')
    {
        return Err(ProviderError::invalid_config(
            "template request path is invalid",
        ));
    }
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(ProviderError::invalid_config(
                "template request path contains an invalid segment",
            ));
        }
        let lower = segment.to_ascii_lowercase();
        if lower.contains("%2f")
            || lower.contains("%5c")
            || lower.contains("%2e")
            || lower.contains("%00")
        {
            return Err(ProviderError::invalid_config(
                "template request path contains an encoded separator",
            ));
        }
        if segment.contains("{remoteId}") && segment != "{remoteId}" {
            return Err(ProviderError::invalid_config(
                "template remote id placeholder must be a full path segment",
            ));
        }
    }
    Ok(())
}

fn validate_headers(
    headers: &BTreeMap<String, String>,
) -> Result<Vec<(String, String)>, ProviderError> {
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if !seen.insert(lower) {
            return Err(ProviderError::invalid_config(
                "template headers must not repeat ignoring case",
            ));
        }
        reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ProviderError::invalid_config("template header name is invalid"))?;
        reqwest::header::HeaderValue::from_str(value)
            .map_err(|_| ProviderError::invalid_config("template header value is invalid"))?;
        result.push((name.clone(), value.clone()));
    }
    Ok(result)
}

fn validate_authentication(
    authentication: &TemplateAuth,
    headers: &[(String, String)],
) -> Result<(), ProviderError> {
    let name = match authentication {
        TemplateAuth::None => return Ok(()),
        TemplateAuth::Bearer => "authorization",
        TemplateAuth::Header { name } => name.as_str(),
    };
    if headers
        .iter()
        .any(|(header, _)| header.eq_ignore_ascii_case(name))
    {
        return Err(ProviderError::invalid_config(
            "template authentication header conflicts with a custom header",
        ));
    }
    Ok(())
}

fn normalize_base_url(value: &str) -> Result<Url, ProviderError> {
    let mut url = Url::parse(value).map_err(|error| {
        ProviderError::invalid_config(format!("invalid template base url: {error}"))
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ProviderError::invalid_config(
            "template base url must use http or https",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ProviderError::invalid_config(
            "template base url must not contain credentials",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ProviderError::invalid_config(
            "template base url must not contain a query or fragment",
        ));
    }
    let mut path = url.path().trim_end_matches('/').to_owned();
    path.push('/');
    url.set_path(&path);
    Ok(url)
}

fn origin_key(value: &str) -> Result<String, ProviderError> {
    let url = Url::parse(value)
        .map_err(|error| ProviderError::invalid_config(format!("invalid asset origin: {error}")))?;
    if url.scheme() != "https" && url.scheme() != "http" {
        return Err(ProviderError::invalid_config(
            "asset origin must use http or https",
        ));
    }
    if url.scheme() == "http" && !is_loopback(&url) {
        return Err(ProviderError::invalid_config(
            "asset origin must use https unless it is a loopback address",
        ));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ProviderError::invalid_config(
            "asset origin must not contain credentials",
        ));
    }
    let port = url.port_or_known_default().unwrap_or(0);
    Ok(format!(
        "{}://{}:{port}",
        url.scheme(),
        url.host_str().unwrap_or("")
    ))
}

fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => {
            address.is_loopback()
                || address
                    .to_ipv4_mapped()
                    .is_some_and(|ipv4| ipv4.is_loopback())
        }
        Some(url::Host::Domain(domain)) => crate::media::is_localhost_domain(domain),
        None => false,
    }
}

fn validate_asset_url(url: &Url, allowed: &[String], base: &Url) -> Result<(), ProviderError> {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.scheme() == "http" && !is_loopback(url)
    {
        return Err(ProviderError::bad_response("template asset url is invalid"));
    }
    let port = url.port_or_known_default().unwrap_or(0);
    let key = format!("{}://{}:{port}", url.scheme(), url.host_str().unwrap_or(""));
    let base_port = base.port_or_known_default().unwrap_or(0);
    let base_key = format!(
        "{}://{}:{base_port}",
        base.scheme(),
        base.host_str().unwrap_or("")
    );
    if key == base_key || allowed.contains(&key) {
        Ok(())
    } else {
        Err(ProviderError::bad_response(
            "template asset url is not on an allowed origin",
        ))
    }
}

fn resolve_template(value: &Value, input: &Value) -> Result<Option<Value>, ProviderError> {
    match value {
        Value::Array(values) => {
            let mut result = Vec::new();
            for value in values {
                if let Some(value) = resolve_template(value, input)? {
                    result.push(value);
                }
            }
            Ok(Some(Value::Array(result)))
        }
        Value::Object(object) => {
            if let Some(pointer) = object.get("from").and_then(Value::as_str) {
                let optional = object
                    .get("optional")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                return match pointer_get(input, pointer) {
                    Some(value) => Ok(Some(value.clone())),
                    None if optional => Ok(None),
                    None => Err(ProviderError::invalid_config(format!(
                        "template input is missing {pointer}"
                    ))),
                };
            }
            if let Some(value) = object.get("const") {
                return Ok(Some(value.clone()));
            }
            let mut result = Map::new();
            for (key, value) in object {
                if let Some(value) = resolve_template(value, input)? {
                    result.insert(key.clone(), value);
                }
            }
            Ok(Some(Value::Object(result)))
        }
        _ => Ok(Some(value.clone())),
    }
}

fn pointer_get<'a>(value: &'a Value, pointer: &str) -> Option<&'a Value> {
    let mut current = value;
    for segment in pointer.trim_start_matches('/').split('/') {
        if segment.is_empty() {
            continue;
        }
        let segment = segment.replace("~1", "/").replace("~0", "~");
        current = match current {
            Value::Object(object) => object.get(&segment)?,
            Value::Array(array) => array.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

fn render_path(path: &str, input: &Value) -> Result<String, ProviderError> {
    let mut segments = Vec::new();
    for segment in path.split('/') {
        if segment == "{remoteId}" {
            let id = pointer_get(input, "/remoteId")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    ProviderError::invalid_config("template path is missing remoteId")
                })?;
            validate_remote_id(id)?;
            segments.push(encode_segment(id));
        } else {
            segments.push(segment.to_owned());
        }
    }
    Ok(segments.join("/"))
}

fn encode_segment(value: &str) -> String {
    if value == "." {
        return "%2E".to_owned();
    }
    if value == ".." {
        return "%2E%2E".to_owned();
    }
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

fn validate_remote_id(id: &str) -> Result<(), ProviderError> {
    if id.is_empty() || id.len() > 256 || id == "." || id == ".." {
        return Err(ProviderError::bad_response("template remote id is invalid"));
    }
    Ok(())
}

fn template_request_value(request: &MediaRequest) -> Result<Value, ProviderError> {
    let mut map = request.selection().other.clone();
    match request {
        MediaRequest::Image(request) => {
            map.insert(
                "model".to_owned(),
                Value::String(request.selection.model.clone()),
            );
            map.insert("prompt".to_owned(), Value::String(request.prompt.clone()));
            map.insert("images".to_owned(), media_inputs(&request.images)?);
            if let Some(negative_prompt) = &request.negative_prompt {
                map.insert(
                    "negativePrompt".to_owned(),
                    Value::String(negative_prompt.clone()),
                );
            }
            if let Some(mask) = &request.mask {
                map.insert("mask".to_owned(), media_input(mask)?);
            }
            insert_option(&mut map, "n", request.n.map(Value::from));
            insert_option(&mut map, "ratio", request.ratio.clone().map(Value::String));
            insert_option(&mut map, "size", request.size.clone().map(Value::String));
            insert_option(
                &mut map,
                "quality",
                request.quality.clone().map(Value::String),
            );
            insert_option(
                &mut map,
                "outputFormat",
                request.output_format.clone().map(Value::String),
            );
        }
        MediaRequest::Video(request) => {
            map.insert(
                "model".to_owned(),
                Value::String(request.selection.model.clone()),
            );
            map.insert("prompt".to_owned(), Value::String(request.prompt.clone()));
            if let Some(negative_prompt) = &request.negative_prompt {
                map.insert(
                    "negativePrompt".to_owned(),
                    Value::String(negative_prompt.clone()),
                );
            }
            insert_option(
                &mut map,
                "mode",
                request.mode.as_ref().map(video_mode_value),
            );
            map.insert("images".to_owned(), media_inputs(&request.images)?);
            map.insert("videos".to_owned(), media_inputs(&request.videos)?);
            map.insert("audios".to_owned(), media_inputs(&request.audios)?);
            if let Some(frame) = &request.first_frame {
                map.insert("firstFrame".to_owned(), media_input(frame)?);
            }
            if let Some(frame) = &request.last_frame {
                map.insert("lastFrame".to_owned(), media_input(frame)?);
            }
            insert_option(&mut map, "duration", request.duration.map(Value::from));
            insert_option(&mut map, "frameRate", request.frame_rate.map(Value::from));
            insert_option(&mut map, "ratio", request.ratio.clone().map(Value::String));
            insert_option(
                &mut map,
                "resolution",
                request.resolution.clone().map(Value::String),
            );
            insert_option(
                &mut map,
                "generateAudio",
                request.generate_audio.map(Value::Bool),
            );
            insert_option(&mut map, "watermark", request.watermark.map(Value::Bool));
        }
        MediaRequest::Audio(request) => {
            map.insert(
                "model".to_owned(),
                Value::String(request.selection.model.clone()),
            );
            insert_option(&mut map, "text", request.text.clone().map(Value::String));
            insert_option(
                &mut map,
                "prompt",
                request.prompt.clone().map(Value::String),
            );
            let audios = request
                .audios
                .iter()
                .map(audio_reference)
                .collect::<Result<Vec<_>, _>>()?;
            map.insert("audios".to_owned(), Value::Array(audios));
            map.insert("images".to_owned(), media_inputs(&request.images)?);
            insert_option(&mut map, "voice", request.voice.clone().map(Value::String));
            insert_option(&mut map, "speed", request.speed.map(Value::from));
            insert_option(&mut map, "volume", request.volume.map(Value::from));
            insert_option(&mut map, "pitch", request.pitch.map(Value::from));
            insert_option(
                &mut map,
                "emotion",
                request.emotion.clone().map(Value::String),
            );
            insert_option(
                &mut map,
                "language",
                request.language.clone().map(Value::String),
            );
            insert_option(
                &mut map,
                "normalizeText",
                request.normalize_text.map(Value::Bool),
            );
            insert_option(
                &mut map,
                "format",
                request.format.clone().map(Value::String),
            );
            insert_option(&mut map, "sampleRate", request.sample_rate.map(Value::from));
            insert_option(
                &mut map,
                "bitrateKbps",
                request.bitrate_kbps.map(Value::from),
            );
        }
    }
    Ok(Value::Object(map))
}

fn video_mode_value(mode: &VideoMode) -> Value {
    match mode {
        VideoMode::Named(name) => Value::String(name.clone()),
        VideoMode::References(references) => Value::Array(
            references
                .iter()
                .map(|reference| {
                    Value::String(format!(
                        "{}Reference:{}",
                        reference.media_type.as_str(),
                        reference.count
                    ))
                })
                .collect(),
        ),
    }
}

fn media_inputs(inputs: &[MediaInput]) -> Result<Value, ProviderError> {
    Ok(Value::Array(
        inputs
            .iter()
            .map(media_input)
            .collect::<Result<Vec<_>, _>>()?,
    ))
}

fn media_input(input: &MediaInput) -> Result<Value, ProviderError> {
    let mut map = Map::new();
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
        MediaInputSource::Url(url) => {
            map.insert("type".to_owned(), Value::String("url".to_owned()));
            map.insert("url".to_owned(), Value::String(url.as_str().to_owned()));
        }
        MediaInputSource::Base64(data) => {
            map.insert("type".to_owned(), Value::String("base64".to_owned()));
            let data = data.split_once(',').map(|(_, data)| data).unwrap_or(data);
            map.insert("data".to_owned(), Value::String(data.to_owned()));
        }
        MediaInputSource::Bytes(bytes) => {
            map.insert("type".to_owned(), Value::String("base64".to_owned()));
            map.insert(
                "data".to_owned(),
                Value::String(base64::engine::general_purpose::STANDARD.encode(bytes)),
            );
        }
    }
    map.insert("mimeType".to_owned(), Value::String(mime));
    if let Some(name) = &input.name {
        map.insert("name".to_owned(), Value::String(name.clone()));
    }
    Ok(Value::Object(map))
}

fn audio_reference(reference: &AudioReference) -> Result<Value, ProviderError> {
    let mut value = media_input(&reference.input)?;
    if let Value::Object(map) = &mut value
        && let Some(text) = &reference.text
    {
        map.insert("text".to_owned(), Value::String(text.clone()));
    }
    Ok(value)
}

fn insert_option(map: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value);
    }
}

fn price_request_value(request: &PriceRequest) -> Value {
    let mut map = request.parameters.clone();
    map.insert("model".to_owned(), Value::String(request.model.clone()));
    let kind = request.kind.map(MediaType::as_str).unwrap_or("").to_owned();
    map.insert("type".to_owned(), Value::String(kind));
    let mut references = Map::new();
    for (name, values) in &request.references {
        references.insert(
            name.clone(),
            Value::Array(values.iter().map(price_reference).collect::<Vec<_>>()),
        );
    }
    map.insert("references".to_owned(), Value::Object(references));
    Value::Object(map)
}

fn price_reference(reference: &PriceReference) -> Value {
    let mut map = Map::new();
    map.insert(
        "mimeType".to_owned(),
        Value::String(reference.mime_type.clone()),
    );
    map.insert("sizeBytes".to_owned(), Value::from(reference.size_bytes));
    if let Some(width) = reference.width {
        map.insert("width".to_owned(), Value::from(width));
    }
    if let Some(height) = reference.height {
        map.insert("height".to_owned(), Value::from(height));
    }
    if let Some(duration) = reference.duration {
        map.insert("duration".to_owned(), Value::from(duration));
    }
    if let Some(frame_rate) = reference.frame_rate {
        map.insert("frameRate".to_owned(), Value::from(frame_rate));
    }
    Value::Object(map)
}

fn read_assets(
    response: &Value,
    assets_pointer: &str,
    url_pointer: &str,
    mime_pointer: Option<&str>,
    media_type: MediaType,
    allowed_origins: &[String],
    base_url: &Url,
) -> Result<Vec<GeneratedMedia>, ProviderError> {
    let values = lookup_pointer(response, assets_pointer)
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ProviderError::bad_response("template response is missing its asset array")
        })?;
    if values.is_empty() {
        return Err(ProviderError::bad_response(
            "template response contains no assets",
        ));
    }
    let mut result = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let url = lookup_pointer(value, url_pointer)
            .and_then(Value::as_str)
            .and_then(|value| Url::parse(value).ok())
            .ok_or_else(|| ProviderError::bad_response("template asset is missing a url"))?;
        validate_asset_url(&url, allowed_origins, base_url)?;
        let mime = mime_pointer
            .and_then(|pointer| lookup_pointer(value, pointer))
            .and_then(Value::as_str)
            .map(|value| {
                value
                    .split(';')
                    .next()
                    .unwrap_or(value)
                    .trim()
                    .to_ascii_lowercase()
            })
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| infer_mime(&url, media_type));
        if !mime.starts_with(media_type.mime_prefix()) {
            return Err(ProviderError::bad_response(
                "template asset media type does not match the request",
            ));
        }
        result.push(
            GeneratedMedia::new(index, media_type, MediaSource::Url(url), mime)
                .with_expiry(Some(now_millis() + 24 * 60 * 60 * 1000)),
        );
    }
    Ok(result)
}

fn infer_mime(url: &Url, media_type: MediaType) -> String {
    let extension = url
        .path()
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "tiff" => "image/tiff",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "weba" => "audio/webm",
        "flac" => "audio/flac",
        "aac" => "audio/aac",
        "m4a" => "audio/mp4",
        "opus" => "audio/opus",
        "pcm" => "audio/pcm",
        _ => "",
    };
    if mime.starts_with(media_type.mime_prefix()) {
        mime.to_owned()
    } else {
        format!("{}{}", media_type.mime_prefix(), "octet-stream")
    }
}

fn lookup_pointer<'a>(value: &'a Value, pointer: &str) -> Option<&'a Value> {
    pointer_get(value, pointer)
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
            "providers.timed_out_reading_template_error_body"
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
            limit: 32 * 1024 * 1024,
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
    fn validate_operations_rejects_invalid_sync_asset_mime_type_pointer() {
        let operations = Operations {
            image: Some(MediaOperations {
                generate: Some(GenerateOperation {
                    request: RequestTemplate {
                        method: "POST".to_owned(),
                        path: "v1/generate".to_owned(),
                        query: None,
                        json: None,
                        extra: Map::new(),
                    },
                    response: ResponseTemplate::Sync {
                        assets: "/data".to_owned(),
                        asset_url: "/url".to_owned(),
                        asset_mime_type: Some("mime_type".to_owned()),
                    },
                }),
                price: None,
            }),
            video: None,
            audio: None,
        };
        assert!(validate_operations(&operations).is_err());

        let valid = Operations {
            image: Some(MediaOperations {
                generate: Some(GenerateOperation {
                    request: RequestTemplate {
                        method: "POST".to_owned(),
                        path: "v1/generate".to_owned(),
                        query: None,
                        json: None,
                        extra: Map::new(),
                    },
                    response: ResponseTemplate::Sync {
                        assets: "/data".to_owned(),
                        asset_url: "/url".to_owned(),
                        asset_mime_type: Some("/mime_type".to_owned()),
                    },
                }),
                price: None,
            }),
            video: None,
            audio: None,
        };
        assert!(validate_operations(&valid).is_ok());
    }
}
