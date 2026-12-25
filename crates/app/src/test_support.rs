use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use futures::future::BoxFuture;
use providers::{
    DiscoveredModel, GeneratedMedia, MediaCancel, MediaPoll, MediaProviderPlugin, MediaRequest,
    MediaSubmission, PluginContext, PriceRequest, ProviderBalance, ProviderDescriptor,
    ProviderPrice, ProviderTaskData,
};

use crate::*;

pub use providers::{ProviderError, TextEvent, TextRequest};

pub fn session_snapshot(messages: Vec<SessionMessage>) -> SessionSnapshot {
    agent::test_support::session_snapshot(messages)
}

#[derive(Default)]
struct Recorder {
    directory: Option<PathBuf>,
    file: Option<PathBuf>,
    save: Option<SaveTarget>,
    confirmation: bool,
    clipboard: Option<String>,
    revealed: Vec<PathBuf>,
    urls: Vec<String>,
    notifications: Vec<Notification>,
    confirmations: Vec<ConfirmationRequest>,
    clipboard_writes: Vec<String>,
}

#[derive(Clone)]
pub struct RecordingPlatformPorts {
    inner: Arc<Mutex<Recorder>>,
}

impl Default for RecordingPlatformPorts {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordingPlatformPorts {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Recorder::default())),
        }
    }

    pub fn with_directory_selection(self, path: Option<PathBuf>) -> Self {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .directory = path;
        self
    }

    pub fn with_file_selection(self, path: Option<PathBuf>) -> Self {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .file = path;
        self
    }

    pub fn with_save_target(self, target: Option<SaveTarget>) -> Self {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .save = target;
        self
    }

    pub fn with_confirmation(self, answer: bool) -> Self {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .confirmation = answer;
        self
    }

    pub fn with_clipboard_text(self, text: Option<String>) -> Self {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clipboard = text;
        self
    }

    pub fn ports(&self) -> PlatformPorts {
        PlatformPorts::default()
            .with_dialogs(Arc::new(self.clone()))
            .with_file_manager(Arc::new(self.clone()))
            .with_url_opener(Arc::new(self.clone()))
            .with_notifications(Arc::new(self.clone()))
            .with_clipboard(Arc::new(self.clone()))
    }

    pub fn revealed_paths(&self) -> Vec<PathBuf> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .revealed
            .clone()
    }

    pub fn opened_urls(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .urls
            .clone()
    }

    pub fn notifications(&self) -> Vec<Notification> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .notifications
            .clone()
    }

    pub fn confirmations(&self) -> Vec<ConfirmationRequest> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .confirmations
            .clone()
    }

    pub fn clipboard_writes(&self) -> Vec<String> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clipboard_writes
            .clone()
    }
}

impl Dialogs for RecordingPlatformPorts {
    fn select_directory(&self) -> PortFuture<'_, Option<PathBuf>> {
        let value = self
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .directory
            .clone();
        Box::pin(async move { value })
    }

    fn select_file(&self) -> PortFuture<'_, Option<PathBuf>> {
        let value = self
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .file
            .clone();
        Box::pin(async move { value })
    }

    fn select_save_file(&self, _file_name: String) -> PortFuture<'_, Option<SaveTarget>> {
        let value = self
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .save
            .as_ref()
            .map(|target| SaveTarget::new(target.path().to_path_buf()));
        Box::pin(async move { value })
    }

    fn confirm(&self, request: ConfirmationRequest) -> PortFuture<'_, bool> {
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        inner.confirmations.push(request);
        let answer = inner.confirmation;
        drop(inner);
        Box::pin(async move { answer })
    }
}

impl FileManager for RecordingPlatformPorts {
    fn reveal(&self, path: PathBuf) -> PortFuture<'_, Result<(), AppError>> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .revealed
            .push(path);
        Box::pin(async { Ok(()) })
    }
}

impl UrlOpener for RecordingPlatformPorts {
    fn open(&self, url: String) -> PortFuture<'_, Result<(), AppError>> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .urls
            .push(url);
        Box::pin(async { Ok(()) })
    }
}

impl Notifications for RecordingPlatformPorts {
    fn notify(&self, notification: Notification) -> PortFuture<'_, Result<(), AppError>> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .notifications
            .push(notification);
        Box::pin(async { Ok(()) })
    }
}

impl ClipboardAccess for RecordingPlatformPorts {
    fn read_text(&self) -> PortFuture<'_, Result<Option<String>, AppError>> {
        let value = self
            .inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clipboard
            .clone();
        Box::pin(async move { Ok(value) })
    }

    fn write_text(&self, text: String) -> PortFuture<'_, Result<(), AppError>> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clipboard_writes
            .push(text);
        Box::pin(async { Ok(()) })
    }
}

pub struct ScriptedTextStep {
    outcome: Result<Vec<TextEvent>, ProviderError>,
}

impl ScriptedTextStep {
    pub fn events(events: Vec<TextEvent>) -> Self {
        Self {
            outcome: Ok(events),
        }
    }

    pub fn error(error: ProviderError) -> Self {
        Self {
            outcome: Err(error),
        }
    }
}

pub struct ScriptedTextProvider {
    steps: Mutex<VecDeque<ScriptedTextStep>>,
    title_steps: Mutex<VecDeque<ScriptedTextStep>>,
    models: Mutex<Vec<DiscoveredModel>>,
    requests: Mutex<Vec<TextRequest>>,
}

impl Default for ScriptedTextProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptedTextProvider {
    pub fn new() -> Self {
        Self {
            steps: Mutex::new(VecDeque::new()),
            title_steps: Mutex::new(VecDeque::new()),
            models: Mutex::new(Vec::new()),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn push_step(&self, step: ScriptedTextStep) {
        self.steps
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(step);
    }

    pub fn push_title_step(&self, step: ScriptedTextStep) {
        self.title_steps
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(step);
    }

    pub fn set_discovered_models(&self, models: Vec<DiscoveredModel>) {
        *self
            .models
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = models;
    }

    pub fn recorded_requests(&self) -> Vec<TextRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(crate) fn record_request(&self, request: TextRequest) {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(request);
    }

    pub(crate) fn discovered_models(&self) -> Vec<DiscoveredModel> {
        self.models
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(crate) fn next_step(&self) -> Option<ScriptedTextStep> {
        self.steps
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
    }

    pub(crate) fn next_title_step(&self) -> Option<ScriptedTextStep> {
        self.title_steps
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
    }
}

impl ScriptedTextStep {
    pub(crate) fn into_outcome(self) -> Result<Vec<TextEvent>, ProviderError> {
        self.outcome
    }
}

enum ScriptedMediaGeneration {
    Complete(Result<Vec<GeneratedMedia>, ProviderError>),
    Accepted(String),
    Gated {
        release: Arc<tokio::sync::Notify>,
        outcome: Result<Vec<GeneratedMedia>, ProviderError>,
    },
}

pub struct ScriptedMediaProvider {
    descriptor: ProviderDescriptor,
    generations: Mutex<VecDeque<ScriptedMediaGeneration>>,
    schema: Mutex<Option<providers::ModelParameterSchema>>,
    schemas: Mutex<BTreeMap<String, providers::ModelParameterSchema>>,
    price: Mutex<Result<Option<ProviderPrice>, ProviderError>>,
    balance: Mutex<Result<ProviderBalance, ProviderError>>,
    requests: Mutex<Vec<MediaRequest>>,
    resume_pending: AtomicBool,
    resume_calls: AtomicUsize,
    cancel_calls: AtomicUsize,
    cancel_confirmed: AtomicBool,
    cancel_entered: Mutex<Option<Arc<tokio::sync::Notify>>>,
    cancel_release: Mutex<Option<Arc<tokio::sync::Notify>>>,
    cancel_context_was_cancelled: AtomicBool,
}

impl ScriptedMediaProvider {
    pub fn new(descriptor: ProviderDescriptor) -> Self {
        Self {
            descriptor,
            generations: Mutex::new(VecDeque::new()),
            schema: Mutex::new(None),
            schemas: Mutex::new(BTreeMap::new()),
            price: Mutex::new(Ok(None)),
            balance: Mutex::new(Ok(ProviderBalance::new(
                0.0,
                "credits",
                providers::KeyBalance::Unlimited,
            ))),
            requests: Mutex::new(Vec::new()),
            resume_pending: AtomicBool::new(false),
            resume_calls: AtomicUsize::new(0),
            cancel_calls: AtomicUsize::new(0),
            cancel_confirmed: AtomicBool::new(false),
            cancel_entered: Mutex::new(None),
            cancel_release: Mutex::new(None),
            cancel_context_was_cancelled: AtomicBool::new(false),
        }
    }

    pub fn with_schema(self, schema: providers::ModelParameterSchema) -> Self {
        *self
            .schema
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(schema);
        self
    }

    pub fn with_empty_schema(self, model_id: &str, media_type: MediaType) -> Self {
        self.with_input_roles(model_id, media_type, &[])
    }

    pub fn with_input_roles(
        self,
        model_id: &str,
        media_type: MediaType,
        roles: &[providers::ReferenceRole],
    ) -> Self {
        let provider_id = self.descriptor.id.clone();
        let mut schema =
            providers::ModelParameterSchema::new(provider_id, model_id, "scripted", media_type);
        schema.allow_unknown_parameters = true;
        schema.input_roles = roles
            .iter()
            .copied()
            .map(providers::InputRoleSpec::single)
            .collect();
        self.schemas
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(model_id.to_owned(), schema);
        self
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "test helper names each enum parameter property explicitly"
    )]
    pub fn with_enum_parameter(
        self,
        model_id: &str,
        media_type: providers::MediaType,
        key: &str,
        label: Option<&str>,
        values: &[&str],
        default: Option<&str>,
        resolution_creative: bool,
    ) -> Self {
        let mut parameter = providers::ParameterSpec::new(
            key,
            providers::ParameterValueType::Enumeration {
                values: values
                    .iter()
                    .map(|value| serde_json::Value::String((*value).to_owned()))
                    .collect(),
            },
        );
        if let Some(label) = label {
            parameter = parameter.with_label(label);
        }
        if let Some(default) = default {
            parameter = parameter.with_default(serde_json::Value::String(default.to_owned()));
        }
        if resolution_creative {
            parameter = parameter.with_creative(providers::CreativeField::Resolution);
        }
        self.with_parameter(model_id, media_type, parameter)
    }

    pub fn with_boolean_parameter(
        self,
        model_id: &str,
        media_type: providers::MediaType,
        key: &str,
        default: bool,
    ) -> Self {
        let parameter =
            providers::ParameterSpec::new(key, providers::ParameterValueType::Boolean)
                .with_default(serde_json::Value::Bool(default));
        self.with_parameter(model_id, media_type, parameter)
    }

    fn with_parameter(
        self,
        model_id: &str,
        media_type: providers::MediaType,
        parameter: providers::ParameterSpec,
    ) -> Self {
        let provider_id = self.descriptor.id.clone();
        let mut schemas = self
            .schemas
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let schema = schemas
            .entry(model_id.to_owned())
            .or_insert_with(|| {
                providers::ModelParameterSchema::new(
                    provider_id,
                    model_id,
                    "scripted",
                    media_type,
                )
            });
        *schema = schema.clone().with_parameter(parameter);
        schema.allow_unknown_parameters = true;
        drop(schemas);
        self
    }

    pub fn push_generation(&self, outcome: Result<Vec<GeneratedMedia>, ProviderError>) {
        self.generations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(ScriptedMediaGeneration::Complete(outcome));
    }

    pub fn push_accepted_generation(&self, remote_id: impl Into<String>) {
        self.generations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(ScriptedMediaGeneration::Accepted(remote_id.into()));
    }

    pub fn push_gated_generation(
        &self,
        release: Arc<tokio::sync::Notify>,
        outcome: Result<Vec<GeneratedMedia>, ProviderError>,
    ) {
        self.generations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(ScriptedMediaGeneration::Gated { release, outcome });
    }

    pub fn set_resume_pending(&self, pending: bool) {
        self.resume_pending.store(pending, Ordering::SeqCst);
    }

    pub fn configure_cancel(
        &self,
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
        confirmed: bool,
    ) {
        self.cancel_confirmed.store(confirmed, Ordering::SeqCst);
        *self
            .cancel_entered
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(entered);
        *self
            .cancel_release
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(release);
    }

    pub fn resume_calls(&self) -> usize {
        self.resume_calls.load(Ordering::SeqCst)
    }

    pub fn cancel_calls(&self) -> usize {
        self.cancel_calls.load(Ordering::SeqCst)
    }

    pub fn cancel_context_was_cancelled(&self) -> bool {
        self.cancel_context_was_cancelled.load(Ordering::SeqCst)
    }

    pub fn set_price(&self, price: Result<Option<ProviderPrice>, ProviderError>) {
        *self.price.lock().unwrap_or_else(|error| error.into_inner()) = price;
    }

    pub fn set_balance(&self, balance: Result<ProviderBalance, ProviderError>) {
        *self
            .balance
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = balance;
    }

    pub fn recorded_requests(&self) -> Vec<MediaRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

impl MediaProviderPlugin for ScriptedMediaProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn adapter_identity(&self) -> &str {
        "scripted"
    }

    fn parameter_schema(&self, model_id: &str) -> Option<providers::ModelParameterSchema> {
        if let Some(schema) = self
            .schemas
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(model_id)
            .cloned()
        {
            return Some(schema);
        }
        self.schema
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn generate(
        &self,
        request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(request);
        let outcome = self
            .generations
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pop_front()
            .unwrap_or_else(|| {
                ScriptedMediaGeneration::Complete(Err(ProviderError::unsupported(
                    "no scripted generation",
                )))
            });
        Box::pin(async move {
            match outcome {
                ScriptedMediaGeneration::Complete(result) => {
                    result.map(MediaSubmission::Complete)
                }
                ScriptedMediaGeneration::Accepted(remote_id) => {
                    Ok(MediaSubmission::Accepted(ProviderTaskData::new(remote_id)))
                }
                ScriptedMediaGeneration::Gated { release, outcome } => {
                    release.notified().await;
                    outcome.map(MediaSubmission::Complete)
                }
            }
        })
    }

    fn resume(
        &self,
        _data: providers::ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        self.resume_calls.fetch_add(1, Ordering::SeqCst);
        if self.resume_pending.load(Ordering::SeqCst) {
            return Box::pin(async {
                std::future::pending::<Result<MediaPoll, ProviderError>>().await
            });
        }
        Box::pin(async { Ok(MediaPoll::Failed(ProviderError::unsupported("no resume"))) })
    }

    fn cancel(
        &self,
        _data: providers::ProviderTaskData,
        context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        self.cancel_calls.fetch_add(1, Ordering::SeqCst);
        if context.cancel.is_cancelled() {
            self.cancel_context_was_cancelled.store(true, Ordering::SeqCst);
        }
        let entered = self
            .cancel_entered
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let release = self
            .cancel_release
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let confirmed = self.cancel_confirmed.load(Ordering::SeqCst);
        Box::pin(async move {
            if let Some(entered) = entered {
                entered.notify_one();
            }
            if let Some(release) = release {
                release.notified().await;
            }
            Ok(if confirmed {
                MediaCancel::Confirmed
            } else {
                MediaCancel::NotCancellable
            })
        })
    }

    fn price(
        &self,
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        let value = self
            .price
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        Box::pin(async move { value })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        let value = self
            .balance
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        Box::pin(async move { value })
    }
}

#[derive(Default)]
struct CredentialRecorder {
    values: std::collections::HashMap<String, String>,
    fail: bool,
}

#[derive(Clone, Default)]
pub struct RecordingCredentialStore {
    inner: Arc<Mutex<CredentialRecorder>>,
}

impl RecordingCredentialStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_failure(self, fail: bool) -> Self {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .fail = fail;
        self
    }

    pub fn value(&self, key: &str) -> Option<String> {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values
            .get(key)
            .cloned()
    }

    pub fn contains(&self, key: &str) -> bool {
        self.value(key).is_some()
    }
}

impl crate::CredentialStore for RecordingCredentialStore {
    fn get(&self, key: &crate::CredentialKey) -> Result<Option<logging::Secret<String>>, AppError> {
        let inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        if inner.fail {
            return Err(credential_error());
        }
        Ok(inner
            .values
            .get(key.as_str())
            .cloned()
            .map(logging::Secret::new))
    }

    fn set(
        &self,
        key: &crate::CredentialKey,
        secret: &logging::Secret<String>,
    ) -> Result<(), AppError> {
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        if inner.fail {
            return Err(credential_error());
        }
        inner
            .values
            .insert(key.as_str().to_owned(), secret.expose().clone());
        Ok(())
    }

    fn delete(&self, key: &crate::CredentialKey) -> Result<(), AppError> {
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        if inner.fail {
            return Err(credential_error());
        }
        inner.values.remove(key.as_str());
        Ok(())
    }
}

fn credential_error() -> AppError {
    AppError::new(ErrorCode::from_static("app.credential_store_unavailable"))
}

const ASSISTANT_FIXTURE_MANIFEST: &str = r#"schema_version = 1
id = "example.assistant"
name = "Prompt Kit"
version = "1.4.0"
world = "interactive-plugin"
wit_version = "1.4.0"

[permissions]
network_origins = ["https://prompts.example.com"]
assistant_prompt = true
assistant_prompt_replace = true
assistant_input = true
assistant_observe = true
assistant_tools = true
assistant_commands = true

[contributions.assistant]
short_name = "promptkit"
skills = true
teams = true

[contributions.assistant.sections]
scopes = ["main", "child", "scheduled", "prompt-help"]
on_failure = "skip"
timeout_secs = 5
replace_all = true

[contributions.assistant.before_turn]
scopes = ["main"]
on_failure = "skip"
timeout_secs = 5

[contributions.assistant.after_assistant]
scopes = ["main"]
on_failure = "skip"
timeout_secs = 5

[[contributions.assistant.tools]]
name = "lookup"
description_key = "tools.lookup.description"
parameters_schema = "tools/lookup.schema.json"
access = "read"
scopes = ["main"]
timeout_secs = 30

[[contributions.assistant.tools]]
name = "add_note"
description_key = "tools.add_note.description"
parameters_schema = "tools/add-note.schema.json"
access = "write"
scopes = ["main"]
timeout_secs = 60

[[contributions.assistant.commands]]
name = "mode"
label_key = "commands.mode.label"
description_key = "commands.mode.description"

[[contributions.assistant.commands]]
name = "polish"
label_key = "commands.polish.label"
description_key = "commands.polish.description"
"#;

const ASSISTANT_TWO_FIXTURE_MANIFEST: &str = r#"schema_version = 1
id = "example.assistant-two"
name = "Style Notes"
version = "1.4.0"
world = "interactive-plugin"
wit_version = "1.4.0"

[permissions]
assistant_prompt = true
assistant_prompt_replace = true
assistant_input = true
assistant_observe = true

[contributions.assistant]
short_name = "style"

[contributions.assistant.sections]
scopes = ["main"]
on_failure = "skip"
timeout_secs = 5
replace_all = true

[contributions.assistant.before_turn]
scopes = ["main"]
on_failure = "skip"
timeout_secs = 5

[contributions.assistant.after_assistant]
scopes = ["main"]
on_failure = "skip"
timeout_secs = 5
"#;

const ASSISTANT_FIXTURE_LOCALE_EN: &str = r#"{"tools.lookup.description":"Look up a saved prompt note","tools.add_note.description":"Save a prompt note","commands.mode.label":"Mode","commands.mode.description":"Switch the prompt mode","commands.polish.label":"Polish","commands.polish.description":"Polish the draft prompt"}"#;
const ASSISTANT_FIXTURE_LOCALE_ZH_CN: &str = r#"{"tools.lookup.description":"查找已保存的提示词笔记","tools.add_note.description":"保存提示词笔记","commands.mode.label":"模式","commands.mode.description":"切换提示词模式","commands.polish.label":"润色","commands.polish.description":"润色草稿提示词"}"#;
const ASSISTANT_FIXTURE_LOOKUP_SCHEMA: &str =
    r#"{"type":"object","properties":{"query":{"type":"string"}}}"#;
const ASSISTANT_FIXTURE_ADD_NOTE_SCHEMA: &str =
    r#"{"type":"object","properties":{"title":{"type":"string"},"body":{"type":"string"}},"required":["title"]}"#;
const ASSISTANT_FIXTURE_SKILL: &str = "---\nname: prompt-review\ndescription: 'Review a draft prompt for clarity and missing constraints.'\n---\n\n# Prompt review\n\nCheck the draft prompt for its goal, audience, constraints and output format, then list the missing details before rewriting.\n";
const ASSISTANT_FIXTURE_TEAM: &str = r#"{"name":"rewrite-crew","displayName":"Rewrite crew","description":"Turns rough briefs into clear prompts.","version":"1.0.0","entry":"lead","members":{"lead":{"description":"Coordinates the rewrite and checks the result.","instructions":"lead.md","delegates":[],"tools":[],"skills":[],"knowledge":[]}}}"#;
const ASSISTANT_FIXTURE_TEAM_MEMBER: &str =
    "# Lead\n\nTurn the brief into a clear prompt and keep every user constraint.\n";

fn fixture_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = if crc & 1 != 0 { 0xedb8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    !crc
}

fn fixture_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let name = name.as_bytes();
        let crc = fixture_crc32(data);
        let size = data.len() as u32;
        out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&(0o100_644_u32 << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

fn assistant_fixture_package(manifest: &str, with_resources: bool) -> Vec<u8> {
    let component = plugins::test_support::interactive_v1_4_minimal();
    let locale_en = if with_resources {
        ASSISTANT_FIXTURE_LOCALE_EN
    } else {
        "{}"
    };
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("plugin.toml", manifest.as_bytes()),
        ("plugin.wasm", component.as_slice()),
        ("i18n/en.json", locale_en.as_bytes()),
    ];
    if with_resources {
        entries.push((
            "i18n/zh-CN.json",
            ASSISTANT_FIXTURE_LOCALE_ZH_CN.as_bytes(),
        ));
        entries.push(("tools/lookup.schema.json", ASSISTANT_FIXTURE_LOOKUP_SCHEMA.as_bytes()));
        entries.push((
            "tools/add-note.schema.json",
            ASSISTANT_FIXTURE_ADD_NOTE_SCHEMA.as_bytes(),
        ));
        entries.push(("skills/prompt-review/SKILL.md", ASSISTANT_FIXTURE_SKILL.as_bytes()));
        entries.push(("teams/rewrite-crew/team.json", ASSISTANT_FIXTURE_TEAM.as_bytes()));
        entries.push((
            "teams/rewrite-crew/lead.md",
            ASSISTANT_FIXTURE_TEAM_MEMBER.as_bytes(),
        ));
    }
    fixture_stored_zip(&entries)
}

pub struct TestAppHarness {
    app: Option<App>,
    handle: AppHandle,
    data_directory: tempfile::TempDir,
    installation_directory: tempfile::TempDir,
    ports: RecordingPlatformPorts,
    credentials: RecordingCredentialStore,
    runtime: Option<tokio::runtime::Runtime>,
    _plugin_lease: Option<ProjectEditLease>,
}

impl TestAppHarness {
    pub async fn start() -> Result<Self, AppError> {
        Self::start_with_ports(RecordingPlatformPorts::new()).await
    }

    pub async fn start_with_ports(ports: RecordingPlatformPorts) -> Result<Self, AppError> {
        Self::start_with_ports_and_filter(ports, None).await
    }

    pub async fn start_for_snapshot(log_filter: impl Into<String>) -> Result<Self, AppError> {
        Self::start_with_ports_and_filter(RecordingPlatformPorts::new(), Some(log_filter.into()))
            .await
    }

    pub async fn start_with_plugin_capability_unavailable() -> Result<Self, AppError> {
        let data_directory = tempfile::tempdir().map_err(io_error)?;
        let lock_directory = data_directory.path().join("locks");
        let root = WorkspaceRoot::open_or_create(data_directory.path()).await?;
        let lease = root
            .try_lock_editing(&lock_directory.join("plugins"))
            .await?;
        Self::start_configured(
            RecordingPlatformPorts::new(),
            None,
            data_directory,
            Some(lease),
        )
        .await
    }

    pub async fn install_plugin_package(
        &self,
        bytes: Vec<u8>,
    ) -> Result<InstalledPlugin, AppError> {
        let path = self.data_directory.path().join(format!(
            "incoming-{}.ofplugin",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::write(&path, &bytes).map_err(io_error)?;
        let inspection = self
            .handle
            .inspect_plugin_package(path, "en".to_owned(), CancellationToken::new())
            .await?;
        let request = PluginInstallRequest::new(inspection.ticket().clone()).approve_permissions();
        self.handle
            .confirm_plugin_install(request, CancellationToken::new())
            .await
    }

    pub fn plugin_fixture_package(name: &str) -> Result<Vec<u8>, AppError> {
        if name == "example.media-provider-v11" {
            return Ok(include_bytes!(
                "../tests/fixtures/plugins/example-media-provider-1.1.ofplugin"
            )
            .to_vec());
        }
        let (manifest, component, locales) = match name {
            "example.preferences" => (
                plugins::test_support::SETTINGS_MANIFEST,
                plugins::test_support::interactive_minimal(),
                &[("en", plugins::test_support::SETTINGS_LOCALE_EN)][..],
            ),
            "example.captions" => (
                plugins::test_support::NODE_ACTION_MANIFEST,
                plugins::test_support::interactive_minimal(),
                &[
                    ("en", plugins::test_support::NODE_ACTION_LOCALE_EN),
                    ("zh-CN", plugins::test_support::NODE_ACTION_LOCALE_ZH_CN),
                ][..],
            ),
            "example.media" => (
                plugins::test_support::MEDIA_MANIFEST,
                plugins::test_support::media_minimal(),
                &[("en", plugins::test_support::MEDIA_LOCALE_EN)][..],
            ),
            "example.assistant" => {
                return Ok(assistant_fixture_package(ASSISTANT_FIXTURE_MANIFEST, true))
            }
            "example.assistant-two" => {
                return Ok(assistant_fixture_package(ASSISTANT_TWO_FIXTURE_MANIFEST, false))
            }
            _ => return Err(app_error("app.not_found")),
        };
        Ok(plugins::test_support::package(manifest, &component, locales))
    }

    pub async fn install_plugin_fixture(&self, name: &str) -> Result<InstalledPlugin, AppError> {
        let bytes = Self::plugin_fixture_package(name)?;
        self.install_plugin_package(bytes).await
    }

    async fn start_with_ports_and_filter(
        ports: RecordingPlatformPorts,
        log_filter: Option<String>,
    ) -> Result<Self, AppError> {
        let data_directory = tempfile::tempdir().map_err(io_error)?;
        Self::start_configured(ports, log_filter, data_directory, None).await
    }

    async fn start_configured(
        ports: RecordingPlatformPorts,
        log_filter: Option<String>,
        data_directory: tempfile::TempDir,
        _plugin_lease: Option<ProjectEditLease>,
    ) -> Result<Self, AppError> {
        let installation_directory = tempfile::tempdir().map_err(io_error)?;
        let log_directory = data_directory.path().join("logs");
        if log_filter.is_none() {
            std::fs::create_dir_all(&log_directory).map_err(io_error)?;
        }
        let mut log_config = LogConfig::new(log_directory, "test").with_stderr(false);
        if let Some(filter) = log_filter {
            log_config = log_config.with_filter(filter);
        }
        let credentials = RecordingCredentialStore::new();
        let config = AppConfig::new(
            data_directory.path().to_path_buf(),
            installation_directory.path().to_path_buf(),
            log_config,
        )
        .with_user_directory(data_directory.path().join("user"))
        .with_lock_directory(data_directory.path().join("locks"))
        .with_credential_store(Arc::new(credentials.clone()))
        .with_update_config(UpdateConfig::development());
        let runtime = match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                let app = App::start(config.with_runtime(handle), ports.ports()).await?;
                return Ok(Self {
                    handle: app.handle(),
                    app: Some(app),
                    data_directory,
                    installation_directory,
                    ports,
                    credentials,
                    runtime: None,
                    _plugin_lease,
                });
            }
            Err(_) => tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(io_error)?,
        };
        let app = runtime.block_on(App::start(
            config.with_runtime(runtime.handle().clone()),
            ports.ports(),
        ))?;
        Ok(Self {
            handle: app.handle(),
            app: Some(app),
            data_directory,
            installation_directory,
            ports,
            credentials,
            runtime: Some(runtime),
            _plugin_lease,
        })
    }

    pub fn handle(&self) -> AppHandle {
        self.handle.clone()
    }

    pub fn data_directory(&self) -> &Path {
        self.data_directory.path()
    }

    pub fn installation_directory(&self) -> &Path {
        self.installation_directory.path()
    }

    pub fn ports(&self) -> &RecordingPlatformPorts {
        &self.ports
    }

    pub fn credentials(&self) -> &RecordingCredentialStore {
        &self.credentials
    }

    pub fn install_text_provider(&self, provider: Arc<ScriptedTextProvider>) {
        install_text_provider(&self.handle.0, provider);
    }

    pub fn install_media_provider(&self, provider: Arc<ScriptedMediaProvider>) {
        self.handle.0.media.install_plugin(provider);
    }

    pub fn seed_snapshot_logs(&self) -> Result<(), AppError> {
        let handle = self
            .handle
            .logs()
            .handle()
            .cloned()
            .ok_or_else(|| app_error("app.logging_unavailable"))?;
        let emit = |record: &dyn Fn()| {
            record();
            handle.flush(Duration::from_secs(2));
        };
        emit(
            &|| logging::debug!(target: "app::snapshot_fixture", count = 6, "app.workspace_indexed"),
        );
        emit(
            &|| logging::info!(target: "app::snapshot_fixture", count = 1, "app.project_registered"),
        );
        emit(&|| logging::info!(target: "app::snapshot_fixture", count = 4, "app.settings_loaded"));
        emit(
            &|| logging::info!(target: "app::snapshot_fixture", count = 2, "app.media_providers_ready"),
        );
        emit(&|| logging::warn!(target: "app::snapshot_fixture", count = 1, "app.plugin_skipped"));
        emit(&|| {
            logging::error!(
                target: "app::snapshot_fixture",
                duration_ms = 1850_u64,
                error.code = "app.lock_unavailable",
                "app.project_open_failed"
            )
        });
        let span = logging::info_span!(
            target: "app::snapshot_fixture",
            "run",
            session_id = "session-1",
            task_id = "task-1",
            project_id = "project-1"
        );
        let entered = span.enter();
        emit(
            &|| logging::warn!(
                target: "app::snapshot_fixture",
                duration_ms = 1420_u64,
                "app.media_providers_ready"
            ),
        );
        drop(entered);
        let query = logging::LogQuery::new()
            .with_min_level(logging::Level::TRACE)
            .with_newest_first(true)
            .with_limit(32);
        for _ in 0..40 {
            if let Ok(page) = handle.query(query.clone())
                && page
                    .records()
                    .iter()
                    .filter(|record| record.fields().iter().any(|(name, _)| name == "count"))
                    .count()
                    == 5
            {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(app_error("app.logging_unavailable"))
    }

    pub fn seed_snapshot_tasks(&self) {
        let (source, completed_result) = self.snapshot_activity_source();
        let generation_source = |label: &str, node: &str| {
            let source = match NodeId::parse(node) {
                Ok(node) => source.clone().with_node(node),
                Err(_) => source.clone(),
            };
            source.with_node_label(label)
        };
        let accepted_error = AppError::builder(ErrorCode::from_static("providers.result_unknown"))
            .param("remote_id", "snapshot-remote")
            .build();
        let snapshots = vec![
            snapshot_task(
                TaskState::Running,
                "",
                TaskType::ProviderSetup,
                Some("providers.downloading"),
                Some(0.35),
                source.clone(),
                None,
            ),
            snapshot_task(
                TaskState::Running,
                "",
                TaskType::ProviderSetup,
                Some("providers.polling"),
                Some(0.7),
                source.clone(),
                None,
            ),
            snapshot_task(
                TaskState::Queued,
                "",
                TaskType::ProviderSetup,
                Some("providers.submitting"),
                None,
                source.clone(),
                None,
            ),
            snapshot_task(
                TaskState::Succeeded,
                "",
                TaskType::AssetImport,
                None,
                Some(1.0),
                source.clone(),
                completed_result,
            ),
            snapshot_task(
                TaskState::Failed(AppError::new(ErrorCode::from_static("workspace.io"))),
                "",
                TaskType::TextSearch,
                None,
                Some(0.45),
                source.clone(),
                None,
            ),
            snapshot_task(
                TaskState::ResultUnknown(accepted_error),
                "Hero shot",
                TaskType::ImageGeneration,
                None,
                None,
                generation_source("Hero shot", "hero"),
                None,
            ),
            snapshot_task(
                TaskState::ResultUnknown(AppError::new(ErrorCode::from_static(
                    "providers.result_unknown",
                ))),
                "Opening shot",
                TaskType::VideoGeneration,
                None,
                None,
                generation_source("Opening shot", "opening"),
                None,
            ),
        ];
        self.handle.state().tasks.seed_snapshot_tasks(snapshots);
    }

    pub fn seed_task_center_snapshot_tasks(&self) {
        let (source, _) = self.snapshot_activity_source();
        let generation_source = |label: &str, node: &str| {
            let source = match NodeId::parse(node) {
                Ok(node) => source.clone().with_node(node),
                Err(_) => source.clone(),
            };
            source.with_node_label(label)
        };
        let accepted_error = AppError::builder(ErrorCode::from_static("providers.result_unknown"))
            .param("remote_id", "snapshot-remote")
            .build();
        let snapshots = vec![
            snapshot_task(
                TaskState::ResultUnknown(accepted_error),
                "Hero shot",
                TaskType::ImageGeneration,
                None,
                None,
                generation_source("Hero shot", "hero"),
                None,
            ),
            snapshot_task(
                TaskState::ResultUnknown(AppError::new(ErrorCode::from_static(
                    "providers.result_unknown",
                ))),
                "Opening shot",
                TaskType::VideoGeneration,
                None,
                None,
                generation_source("Opening shot", "opening"),
                None,
            ),
            snapshot_task(
                TaskState::Succeeded,
                "",
                TaskType::AssetImport,
                None,
                Some(1.0),
                source.clone(),
                None,
            ),
        ];
        self.handle.state().tasks.seed_snapshot_tasks(snapshots);
    }

    pub fn seed_snapshot_completed_activity(&self) {
        let (source, completed_result) = self.snapshot_activity_source();
        self.handle
            .state()
            .tasks
            .seed_snapshot_tasks(vec![snapshot_task(
                TaskState::Succeeded,
                "",
                TaskType::AssetImport,
                None,
                Some(1.0),
                source,
                completed_result,
            )]);
    }

    fn snapshot_activity_source(&self) -> (TaskSource, Option<TaskResult>) {
        let project_source = {
            let state = self.handle.state();
            state
                .project
                .as_ref()
                .map(|project| TaskSource::project(project.id, project.summary.name.clone()))
        };
        let result_asset = AssetPath::parse("images/snapshot.png").ok();
        let source = project_source
            .or_else(|| {
                result_asset
                    .clone()
                    .map(|path| TaskSource::default().with_asset(path))
            })
            .unwrap_or_default();
        let completed_result = result_asset
            .map(|path| TaskResult::media(vec![TaskResultMedia::asset(path, AssetType::Image)]));
        (source, completed_result)
    }

    pub fn clear_snapshot_tasks(&self) {
        self.handle.state().tasks.clear_snapshot_tasks();
    }

    pub fn remove_snapshot_task(&self, task: TaskId) -> bool {
        self.handle.remove_tasks(&[task]) > 0
    }

    pub async fn shutdown(mut self) -> Result<FlushOutcome, AppError> {
        let mut app = self
            .app
            .take()
            .ok_or_else(|| app_error("app.shutdown_in_progress"))?;
        match self.runtime.take() {
            Some(runtime) => runtime.block_on(app.shutdown()),
            None => app.shutdown().await,
        }
    }
}

fn snapshot_task(
    state: TaskState,
    name: &'static str,
    task_type: TaskType,
    stage: Option<&'static str>,
    fraction: Option<f64>,
    source: TaskSource,
    result: Option<TaskResult>,
) -> TaskSnapshot {
    let id = TaskId::new();
    let mut progress = TaskProgress::new(id.clone());
    if let Some(stage) = stage {
        progress = progress.with_stage(StageCode::from_static(stage));
    }
    if let Some(fraction) = fraction {
        progress = progress.with_fraction(fraction);
    }
    let retryable = matches!(state, TaskState::Failed(_));
    let finished = matches!(
        state,
        TaskState::Succeeded
            | TaskState::Failed(_)
            | TaskState::Cancelled
            | TaskState::Interrupted
            | TaskState::ResultUnknown(_)
    );
    let mut display = TaskDisplay::new(name.to_owned(), task_type, source);
    display.retryable = retryable;
    display.finished_at = finished.then(Instant::now);
    display.result = result;
    TaskSnapshot {
        id,
        display: Box::new(display),
        progress: Some(progress),
        cancellation_requested: false,
        state,
    }
}

pub(crate) fn install_text_provider(shared: &crate::Shared, provider: Arc<ScriptedTextProvider>) {
    *shared
        .scripted_text
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(provider);
}

fn io_error(error: std::io::Error) -> AppError {
    AppError::builder(ErrorCode::from_static("app.io"))
        .source(error)
        .build()
}
