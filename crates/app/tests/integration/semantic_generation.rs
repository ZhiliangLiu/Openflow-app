use crate::common;
use crate::prompt_help::{
    FakeProviderServer, ScriptedResponse, configure_test_provider, request_text,
    request_tool_names, set_prompt_translation, sse_finished_text_response, sse_text_response,
};

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use app::{
    App, AppConfig, AppEvent, AppEventDelivery, AppHandle, CascadeMode, CreativeDefaults,
    EntityImageSource, EntityMediaPlacement, EntityMediaTarget, FileRevision, ManifestEdit,
    ManifestField, ManifestValue, ModelTask, NewSemanticProject, PlatformPorts, ProjectPatch,
    ProjectSummary, ProjectTransaction, RenameSubject, RunDisposition, RunQuote, RunQuoteReason,
    RunQuoteState, SaveEntityImageRequest, SkipReason, SymbolId, Target,
};
use futures::future::BoxFuture;
use media::contracts::{
    ExtractedFrame, FakeMediaFactsBackend, FrameExtractionRequest, MediaFactRequest, MediaFacts,
    MediaFactsBackend,
};
use media::playback::{PixelSize, PlaybackError};
use providers::{
    CreativeField, InputRoleSpec, KeyBalance, MediaCancel, MediaPoll, MediaProviderPlugin,
    MediaRequest, MediaSubmission, MediaType, ModelParameterSchema, ParameterSpec,
    ParameterValueType, PluginContext, PriceRequest, PromptLanguage, PromptPolicy, ProviderBalance,
    ProviderDescriptor, ProviderError, ProviderModel, ProviderModelType, ProviderPrice,
    ProviderTaskData, ReferenceExpansion, ReferenceRole, ServerRewrite, VideoPromptFormat,
};
use serde_json::Value;
use types::{CancellationToken, TaskId};

async fn create_semantic_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
) -> (ProjectSummary, PathBuf) {
    let directory = temp.path().join(name);
    std::fs::create_dir_all(&directory).expect("project directory");
    let summary = handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), name)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    (summary, directory)
}

async fn write_file(handle: &AppHandle, text: &str, body: &str) {
    let path = app::WorkspacePath::parse(text).expect("workspace path");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path,
                body.as_bytes().to_vec(),
                None,
            )),
            CancellationToken::new(),
        )
        .await
        .expect("write file");
}

async fn plan(handle: &AppHandle, targets: Vec<app::NodeKey>) -> Result<RunQuote, app::AppError> {
    handle
        .plan_semantic_run(targets)
        .expect("plan handle")
        .result()
        .await
}

fn symbol(value: &str) -> SymbolId {
    SymbolId::parse(value).expect("symbol")
}

fn node_key(value: &str) -> app::NodeKey {
    app::NodeKey::new(app::SymbolScope::Canvas(symbol("main")), symbol(value))
}

fn locked_node() -> &'static str {
    r#"<image-gen id="hero" name="主角" locked="true">
  <params provider="studio" model="image-preview" />
  <prompt>主角站在门口。</prompt>
</image-gen>
"#
}

fn document() -> &'static str {
    "---\nid: script\nkind: script\nname: Script\n---\n\n## Intro {#s01}\n\nBody.\n"
}

#[tokio::test]
async fn invalid_generation_parameter_carries_schema_detail_in_the_plan() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) =
        start_with_ports(&temp, semantic_ports(Arc::new(TestFacts::new()), provider)).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "parameter-detail").await;
    write_text(
        &handle,
        "canvases/main/nodes/bad-param.xml",
        r#"<image-gen id="bad-param" name="Bad Param">
  <params provider="studio" model="image-preview" resolution="768p" />
  <prompt>paint a doorway</prompt>
</image-gen>
"#,
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let quote = plan(&handle, vec![node_key("bad-param")])
        .await
        .expect("plan invalid parameter");
    let entry = quote
        .entries()
        .iter()
        .find(|entry| entry.node() == &node_key("bad-param"))
        .expect("target entry");
    assert_eq!(entry.diagnostics().len(), 1);
    let diagnostic = &entry.diagnostics()[0];
    assert_eq!(diagnostic.code().as_str(), "providers.parameter_invalid");
    assert_eq!(diagnostic.field(), Some("resolution"));
    assert_eq!(diagnostic.value(), Some("768p"));
    assert_eq!(diagnostic.expected(), Some("1080p, 720p"));
    assert_eq!(
        diagnostic.allowed_values(),
        &["1080p".to_owned(), "720p".to_owned()]
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn plan_rejects_unknown_targets_and_non_generation_nodes() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "targets").await;
    let error = plan(&handle, vec![node_key("missing")])
        .await
        .expect_err("unknown target");
    assert_eq!(error.code().as_str(), "project_model.ref.root_missing");
    write_file(&handle, "docs/script.md", document()).await;
    let error = plan(&handle, vec![app::NodeKey::global(symbol("script"))])
        .await
        .expect_err("document is not a generation node");
    assert_eq!(error.code().as_str(), "app.node_not_runnable");
    let error = plan(&handle, Vec::new())
        .await
        .expect_err("empty targets are rejected");
    assert_eq!(error.code().as_str(), "app.node_not_runnable");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn preview_rejects_unknown_and_non_generation_nodes() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "preview").await;
    let result = handle
        .preview_compilation(node_key("missing"))
        .expect("preview handle")
        .result()
        .await
        .expect("compiled result");
    assert!(matches!(result, app::CompileResult::Invalid(_)));
    if let app::CompileResult::Invalid(diagnostics) = result {
        assert_eq!(
            diagnostics[0].code().as_str(),
            "project_model.ref.root_missing"
        );
    }
    write_file(&handle, "docs/script.md", document()).await;
    let result = handle
        .preview_compilation(node_key("script"))
        .expect("preview handle")
        .result()
        .await
        .expect("compiled result");
    assert!(matches!(result, app::CompileResult::Invalid(_)));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn locked_targets_quote_as_skipped_and_run_reports_locked() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "locked").await;
    write_file(&handle, "canvases/main/nodes/hero.xml", locked_node()).await;
    let quote = plan(&handle, vec![node_key("hero")])
        .await
        .expect("quote locked target");
    assert!(quote.layers().is_empty());
    assert_eq!(quote.entries().len(), 1);
    let entry = &quote.entries()[0];
    assert_eq!(entry.node(), &node_key("hero"));
    assert_eq!(
        entry.reason(),
        RunQuoteReason::Skipped {
            reason: SkipReason::Locked
        }
    );
    assert!(matches!(entry.quote(), RunQuoteState::Unknown));
    let summary = handle
        .run_semantic_plan(quote.clone(), app::CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    assert_eq!(summary.outcomes().len(), 1);
    assert_eq!(summary.outcomes()[0].node(), &node_key("hero"));
    assert_eq!(summary.outcomes()[0].disposition(), RunDisposition::Locked);
    let error = handle
        .run_semantic_plan(quote, app::CascadeMode::Automatic)
        .expect("second run handle")
        .result()
        .await
        .expect_err("a quote is admitted once");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn single_node_plan_skips_a_locked_producer() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "single").await;
    write_file(&handle, "canvases/main/nodes/hero.xml", locked_node()).await;
    let quote = handle
        .plan_semantic_node(node_key("hero"))
        .expect("plan handle")
        .result()
        .await
        .expect("quote locked node");
    assert!(quote.layers().is_empty());
    assert_eq!(quote.entries().len(), 1);
    assert_eq!(
        quote.entries()[0].reason(),
        RunQuoteReason::Skipped {
            reason: SkipReason::Locked
        }
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn existing_unlocked_output_is_scheduled_and_run() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("fresh");
    create_node_project(&handle, &directory, "fresh", "fresh NODE_FRESH").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_FRESH", b"fresh-bytes");
    provider.push_complete("NODE_FRESH", b"fresh-again");
    let quote = handle
        .plan_semantic_node(node_key("fresh"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let take = summary.outcomes()[0].candidates()[0].clone();
    adopt_candidate(&handle, node_key("fresh"), take)
        .await
        .expect("adopt candidate");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let snapshot = handle.semantic_snapshot().expect("snapshot");
    assert_eq!(
        snapshot.core().node_state_in(&node_key("fresh")),
        Some(app::NodeState::Ready)
    );
    let quote = handle
        .plan_semantic_node(node_key("fresh"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan fresh node");
    assert_eq!(quote.layers(), &[vec![node_key("fresh")]]);
    assert_eq!(
        quote.entries()[0].reason(),
        RunQuoteReason::Scheduled {
            prerequisite: false
        }
    );
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("second run summary");
    assert_eq!(summary.outcomes()[0].disposition(), RunDisposition::Ready);
    assert_eq!(provider.generate_calls(), 2);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_quote_from_another_project_is_stale() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "first").await;
    write_file(&handle, "canvases/main/nodes/hero.xml", locked_node()).await;
    let quote = plan(&handle, vec![node_key("hero")])
        .await
        .expect("quote locked target");
    create_semantic_project(&handle, &temp, "second").await;
    let error = handle
        .run_semantic_plan(quote, app::CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect_err("quote belongs to the previous project session");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn dependency_cycles_block_planning() {
    let temp = tempfile::tempdir().expect("temp");
    let (mut app, handle) = common::start_app(&temp).await;
    let (_, _directory) = create_semantic_project(&handle, &temp, "cycle").await;
    write_file(
        &handle,
        "canvases/main/nodes/a.xml",
        r#"<image-gen id="a" name="A">
  <params provider="studio" model="image-preview" />
  <prompt>@{b}</prompt>
</image-gen>
"#,
    )
    .await;
    write_file(
        &handle,
        "canvases/main/nodes/b.xml",
        r#"<image-gen id="b" name="B">
  <params provider="studio" model="image-preview" />
  <prompt>@{a}</prompt>
</image-gen>
"#,
    )
    .await;
    let error = plan(&handle, vec![node_key("a")])
        .await
        .expect_err("cycle is blocked");
    assert_eq!(error.code().as_str(), "project_model.dependency_cycle");
    app.shutdown().await.expect("shutdown");
}

struct TestProvider {
    descriptor: ProviderDescriptor,
    actions: Mutex<Vec<(String, GenerateAction)>>,
    failures: Mutex<Vec<String>>,
    requests: Mutex<Vec<MediaRequest>>,
    generate_calls: AtomicUsize,
    resume_calls: AtomicUsize,
    resume_blocks: AtomicBool,
    resume_entered: tokio::sync::Notify,
    cancel_calls: AtomicUsize,
    cancel_result: Mutex<Result<MediaCancel, ProviderError>>,
    price_calls: AtomicUsize,
    price_switch_after: AtomicUsize,
    price_gate: Mutex<Option<PriceGate>>,
    submits: Mutex<Vec<Vec<String>>>,
    project_directory: Mutex<Option<PathBuf>>,
}

#[derive(Clone)]
struct PriceGate {
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

enum GenerateAction {
    Complete(Vec<Vec<u8>>),
    Accepted(String),
    Block {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    },
}

impl TestProvider {
    fn new() -> Self {
        Self::with_id("studio")
    }

    fn with_id(provider_id: &str) -> Self {
        let mut descriptor = ProviderDescriptor::new(provider_id, "Studio", "1");
        descriptor.models.push(ProviderModel::new(
            "image-preview",
            "Image",
            ProviderModelType::Image,
        ));
        descriptor.models.push(ProviderModel::new(
            "video-preview",
            "Video",
            ProviderModelType::Video,
        ));
        descriptor.models.push(ProviderModel::new(
            "night-shift",
            "Night Shift",
            ProviderModelType::Video,
        ));
        descriptor.models.push(ProviderModel::new(
            "gemini-omni",
            "Omni",
            ProviderModelType::Video,
        ));
        Self {
            descriptor,
            actions: Mutex::new(Vec::new()),
            failures: Mutex::new(Vec::new()),
            requests: Mutex::new(Vec::new()),
            generate_calls: AtomicUsize::new(0),
            resume_calls: AtomicUsize::new(0),
            resume_blocks: AtomicBool::new(false),
            resume_entered: tokio::sync::Notify::new(),
            cancel_calls: AtomicUsize::new(0),
            cancel_result: Mutex::new(Ok(MediaCancel::NotCancellable)),
            price_calls: AtomicUsize::new(0),
            price_switch_after: AtomicUsize::new(usize::MAX),
            price_gate: Mutex::new(None),
            submits: Mutex::new(Vec::new()),
            project_directory: Mutex::new(None),
        }
    }

    fn set_project_directory(&self, directory: PathBuf) {
        *self
            .project_directory
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(directory);
    }

    fn push_complete(&self, marker: &str, bytes: &[u8]) {
        self.push_complete_many(marker, &[bytes]);
    }

    fn push_complete_many(&self, marker: &str, takes: &[&[u8]]) {
        self.actions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((
                marker.to_owned(),
                GenerateAction::Complete(takes.iter().map(|take| take.to_vec()).collect()),
            ));
    }

    fn switch_price_after(&self, calls: usize) {
        self.price_switch_after.store(calls, Ordering::SeqCst);
    }

    fn hold_price(&self) -> PriceGate {
        let gate = PriceGate {
            entered: Arc::new(tokio::sync::Notify::new()),
            release: Arc::new(tokio::sync::Notify::new()),
        };
        *self
            .price_gate
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(gate.clone());
        gate
    }

    fn push_accepted(&self, marker: &str, remote_id: &str) {
        self.actions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((
                marker.to_owned(),
                GenerateAction::Accepted(remote_id.to_owned()),
            ));
    }

    fn block_resume(&self) {
        self.resume_blocks.store(true, Ordering::SeqCst);
    }

    fn set_cancel_result(&self, result: Result<MediaCancel, ProviderError>) {
        *self
            .cancel_result
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = result;
    }

    fn push_failure(&self, marker: &str) {
        self.failures
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(marker.to_owned());
    }

    fn push_blocked(
        &self,
        marker: &str,
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    ) {
        self.actions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((
                marker.to_owned(),
                GenerateAction::Block { entered, release },
            ));
    }

    fn scripted(&self, prompt: &str) -> Option<GenerateAction> {
        let mut actions = self
            .actions
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let index = actions
            .iter()
            .position(|(marker, _)| prompt.contains(marker))?;
        Some(actions.remove(index).1)
    }

    fn is_failure(&self, prompt: &str) -> bool {
        self.failures
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .any(|marker| prompt.contains(marker))
    }

    fn prompts(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .map(|request| request.prompt().to_owned())
            .collect()
    }

    fn generate_calls(&self) -> usize {
        self.generate_calls.load(Ordering::SeqCst)
    }

    fn resume_calls(&self) -> usize {
        self.resume_calls.load(Ordering::SeqCst)
    }

    fn cancel_calls(&self) -> usize {
        self.cancel_calls.load(Ordering::SeqCst)
    }

    fn submits(&self) -> Vec<Vec<String>> {
        self.submits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

fn generated(media_type: MediaType, takes: Vec<Vec<u8>>) -> Vec<providers::GeneratedMedia> {
    let mime_type = match media_type {
        MediaType::Image => "image/png",
        MediaType::Video => "video/mp4",
        MediaType::Audio => "audio/wav",
        _ => "application/octet-stream",
    };
    takes
        .into_iter()
        .enumerate()
        .map(|(index, bytes)| {
            providers::GeneratedMedia::new(
                index,
                media_type,
                providers::MediaSource::Bytes(bytes),
                mime_type,
            )
        })
        .collect()
}

impl MediaProviderPlugin for TestProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        let provider_id = self.descriptor.id.as_str();
        match model_id {
            "image-preview" => Some(
                ModelParameterSchema::new(provider_id, "image-preview", "fake", MediaType::Image)
                    .with_parameter(
                        ParameterSpec::new(
                            "aspect-ratio",
                            ParameterValueType::Enumeration {
                                values: vec![
                                    Value::String("16:9".to_owned()),
                                    Value::String("1:1".to_owned()),
                                ],
                            },
                        )
                        .with_creative(CreativeField::AspectRatio),
                    )
                    .with_parameter(
                        ParameterSpec::new(
                            "resolution",
                            ParameterValueType::Enumeration {
                                values: vec![
                                    Value::String("1080p".to_owned()),
                                    Value::String("720p".to_owned()),
                                ],
                            },
                        )
                        .with_default(Value::String("1080p".to_owned()))
                        .with_creative(CreativeField::Resolution),
                    )
                    .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 4)),
            ),
            "video-preview" => Some(
                ModelParameterSchema::new(provider_id, "video-preview", "fake", MediaType::Video)
                    .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 4)),
            ),
            "night-shift" => Some(
                ModelParameterSchema::new(provider_id, "night-shift", "fake", MediaType::Video)
                    .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 4))
                    .with_prompt_policy(PromptPolicy::new(
                        VideoPromptFormat::MinimaxH3,
                        PromptLanguage::English,
                        ReferenceExpansion::EnglishAnchor,
                        ServerRewrite::None,
                    )),
            ),
            "gemini-omni" => Some(
                ModelParameterSchema::new(provider_id, "gemini-omni", "fake", MediaType::Video)
                    .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 4)),
            ),
            _ => None,
        }
    }

    fn adapter_identity(&self) -> &str {
        "studio-adapter-1"
    }

    fn generate(
        &self,
        request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.generate_calls.fetch_add(1, Ordering::SeqCst);
        self.requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(request.clone());
        self.submits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(self.existing_results_without_lock());
        let prompt = request.prompt().to_owned();
        if self.is_failure(&prompt) {
            return Box::pin(async { Err(ProviderError::bad_response("scripted failure")) });
        }
        let media_type = request.media_type();
        match self.scripted(&prompt) {
            Some(GenerateAction::Complete(takes)) => {
                Box::pin(async move { Ok(MediaSubmission::Complete(generated(media_type, takes))) })
            }
            Some(GenerateAction::Accepted(remote_id)) => Box::pin(async move {
                Ok(MediaSubmission::Accepted(ProviderTaskData::new(remote_id)))
            }),
            Some(GenerateAction::Block { entered, release }) => Box::pin(async move {
                entered.notify_waiters();
                release.notified().await;
                Ok(MediaSubmission::Complete(generated(
                    media_type,
                    vec![b"released-image".to_vec()],
                )))
            }),
            None => Box::pin(async { Err(ProviderError::unsupported("no scripted generation")) }),
        }
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        self.resume_calls.fetch_add(1, Ordering::SeqCst);
        self.resume_entered.notify_one();
        if self.resume_blocks.load(Ordering::SeqCst) {
            return Box::pin(async {
                std::future::pending::<Result<MediaPoll, ProviderError>>().await
            });
        }
        let media_type = self
            .requests
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .last()
            .map_or(MediaType::Image, |request| request.media_type());
        Box::pin(async move {
            Ok(MediaPoll::Complete(generated(
                media_type,
                vec![b"resumed-media".to_vec()],
            )))
        })
    }

    fn cancel(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaCancel, ProviderError>> {
        self.cancel_calls.fetch_add(1, Ordering::SeqCst);
        let result = self
            .cancel_result
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        Box::pin(async move { result })
    }

    fn price(
        &self,
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        let call = self.price_calls.fetch_add(1, Ordering::SeqCst) + 1;
        let total = if call > self.price_switch_after.load(Ordering::SeqCst) {
            2.0
        } else {
            1.0
        };
        let mut price = ProviderPrice::default();
        price.total_amount = Some(total);
        price.price = format!("{total} credits");
        let gate = self
            .price_gate
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.entered.notify_one();
                gate.release.notified().await;
            }
            Ok(Some(price))
        })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async { Ok(ProviderBalance::new(0.0, "credits", KeyBalance::Unlimited)) })
    }
}

impl TestProvider {
    fn existing_results_without_lock(&self) -> Vec<String> {
        let directory = self
            .project_directory
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let Some(directory) = directory else {
            return Vec::new();
        };
        let results = directory.join("canvases/main/results");
        let Ok(entries) = std::fs::read_dir(results) else {
            return Vec::new();
        };
        let mut names = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        names.sort();
        names
    }
}

struct TestFacts {
    image: MediaFacts,
    video: MediaFacts,
    frames: FakeMediaFactsBackend,
    probes: AtomicUsize,
}

impl TestFacts {
    fn new() -> Self {
        Self {
            image: MediaFacts::new()
                .with_media_type(media::contracts::MediaType::Image)
                .with_size_bytes(9)
                .with_dimensions(PixelSize(64, 64)),
            video: MediaFacts::new()
                .with_media_type(media::contracts::MediaType::Video)
                .with_size_bytes(18)
                .with_dimensions(PixelSize(64, 64))
                .with_frame_schedule(
                    media::contracts::FrameSchedule::from_presentation_times(
                        vec![
                            std::time::Duration::ZERO,
                            std::time::Duration::from_millis(500),
                            std::time::Duration::from_millis(1000),
                            std::time::Duration::from_millis(1500),
                            std::time::Duration::from_millis(2000),
                            std::time::Duration::from_millis(2500),
                        ],
                        Some(std::time::Duration::from_secs(3)),
                    )
                    .expect("frame schedule"),
                ),
            frames: FakeMediaFactsBackend::new(),
            probes: AtomicUsize::new(0),
        }
    }
}

impl MediaFactsBackend for TestFacts {
    fn probe_facts(
        &self,
        request: &MediaFactRequest,
        cancel: &CancellationToken,
    ) -> Result<MediaFacts, PlaybackError> {
        if cancel.is_cancelled() {
            return Err(PlaybackError::Cancelled);
        }
        self.probes.fetch_add(1, Ordering::SeqCst);
        let is_video = request
            .path()
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension, "mp4" | "webm" | "mov"));
        if is_video {
            Ok(self.video.clone())
        } else {
            Ok(self.image.clone())
        }
    }

    fn extract_frame(
        &self,
        request: &FrameExtractionRequest,
        cancel: &CancellationToken,
    ) -> Result<ExtractedFrame, PlaybackError> {
        self.frames.extract_frame(request, cancel)
    }
}

async fn start_with_ports(temp: &tempfile::TempDir, ports: PlatformPorts) -> (App, AppHandle) {
    let data = temp.path().join("data");
    let install = temp.path().join("install");
    std::fs::create_dir_all(&data).expect("data directory");
    std::fs::create_dir_all(&install).expect("install directory");
    let config = AppConfig::new(
        data,
        install,
        app::LogConfig::new(temp.path().join("logs"), "0.1.0").with_stderr(false),
    )
    .with_runtime(tokio::runtime::Handle::current())
    .with_credential_store(Arc::new(common::MemoryCredentials::default()));
    let app = App::start(config, ports).await.expect("start app");
    let handle = app.handle();
    (app, handle)
}

fn semantic_ports(facts: Arc<TestFacts>, provider: Arc<TestProvider>) -> PlatformPorts {
    PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider)
}

async fn write_text(handle: &AppHandle, text: &str, body: &str) {
    let path = app::WorkspacePath::parse(text).expect("workspace path");
    handle
        .write_project_file(&path, body, None)
        .await
        .expect("write project file");
}

async fn edit_file(handle: &AppHandle, text: &str, body: &str) {
    let path = app::WorkspacePath::parse(text).expect("workspace path");
    let revision = handle
        .semantic_source_revision(&path)
        .expect("source revision")
        .expect("tracked source");
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path,
                body.as_bytes().to_vec(),
                Some(revision),
            )),
            CancellationToken::new(),
        )
        .await
        .expect("edit project file");
}

async fn create_chain_project(handle: &AppHandle, directory: &Path) -> (ProjectSummary, PathBuf) {
    std::fs::create_dir_all(directory).expect("project directory");
    let summary = handle
        .create_semantic_project(
            NewSemanticProject::new(directory.to_path_buf(), "cascade")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let images = [
        (
            "canvases/main/nodes/a.xml",
            r#"<image-gen id="a" name="A">
  <params provider="studio" model="image-preview" />
  <prompt>paint a NODE_A</prompt>
</image-gen>
"#,
        ),
        (
            "canvases/main/nodes/b.xml",
            r#"<image-gen id="b" name="B">
  <params provider="studio" model="image-preview" />
  <prompt>extend @{a} NODE_B</prompt>
</image-gen>
"#,
        ),
        (
            "canvases/main/nodes/c.xml",
            r#"<image-gen id="c" name="C">
  <params provider="studio" model="image-preview" />
  <prompt>finish @{b#image} NODE_C</prompt>
</image-gen>
"#,
        ),
    ];
    for (path, body) in images {
        write_text(handle, path, body).await;
    }
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    (summary, directory.to_path_buf())
}

#[tokio::test]
async fn single_node_plan_includes_only_the_target_without_upstream() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("single-only");
    create_chain_project(&handle, &directory).await;
    provider.set_project_directory(directory.clone());
    let quote = handle
        .plan_semantic_node(node_key("c"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan single node");
    assert_eq!(quote.layers(), &[vec![node_key("c")]]);
    assert!(
        quote
            .entries()
            .iter()
            .all(|entry| entry.node_id() == &symbol("c"))
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn automatic_cascade_adopts_each_layer_before_compiling_next() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("cascade");
    create_chain_project(&handle, &directory).await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_A", b"image-a-bytes");
    provider.push_complete("NODE_B", b"image-b-bytes");
    provider.push_complete("NODE_C", b"image-c-bytes");
    let quote = plan(&handle, vec![node_key("c")])
        .await
        .expect("plan cascade");
    assert_eq!(quote.layers().len(), 3);
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    for node in ["a", "b", "c"] {
        let outcome = summary
            .outcomes()
            .iter()
            .find(|outcome| outcome.node() == &node_key(node))
            .expect("outcome");
        assert_eq!(outcome.disposition(), RunDisposition::Adopted);
        assert!(outcome.adopted().is_some());
    }
    assert_eq!(provider.generate_calls(), 3);
    let submits = provider.submits();
    assert_eq!(submits.len(), 3);
    assert!(submits[1].contains(&"a.json".to_owned()));
    assert!(submits[1].iter().all(|name| name != "b.json"));
    assert!(submits[2].contains(&"a.json".to_owned()));
    assert!(submits[2].contains(&"b.json".to_owned()));
    for node in ["a", "b", "c"] {
        assert!(
            directory.join(format!("canvases/main/results/{node}.json")).is_file(),
            "missing adopted result for {node}"
        );
    }
    let replanned = plan(&handle, vec![node_key("c")]).await.expect("replan");
    assert_eq!(replanned.layers().len(), 3);
    for node in ["a", "b"] {
        let entry = replanned
            .entries()
            .iter()
            .find(|entry| entry.node() == &node_key(node))
            .expect("scheduled prerequisite entry");
        assert_eq!(
            entry.reason(),
            RunQuoteReason::Scheduled {
                prerequisite: true
            }
        );
    }
    let entry = replanned
        .entries()
        .iter()
        .find(|entry| entry.node() == &node_key("c"))
        .expect("scheduled target entry");
    assert_eq!(
        entry.reason(),
        RunQuoteReason::Scheduled {
            prerequisite: false
        }
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn editing_a_planned_prompt_stops_the_run_before_submission() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("edited-plan");
    create_node_project(&handle, &directory, "solo", "solo NODE_SOLO").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_SOLO", b"solo-bytes");
    let quote = plan(&handle, vec![node_key("solo")]).await.expect("plan");
    edit_file(
        &handle,
        "canvases/main/nodes/solo.xml",
        r#"<image-gen id="solo" name="solo">
  <params provider="studio" model="image-preview" />
  <prompt>edited NODE_SOLO</prompt>
</image-gen>
"#,
    )
    .await;
    let error = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect_err("the planned recipe changed");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    assert_eq!(provider.generate_calls(), 0);

    let quote = plan(&handle, vec![node_key("solo")]).await.expect("replan");
    handle
        .run_semantic_plan(quote.clone(), CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("the replanned recipe runs");
    assert_eq!(provider.generate_calls(), 1);
    let error = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("replay handle")
        .result()
        .await
        .expect_err("a quote is admitted once");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    assert_eq!(provider.generate_calls(), 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn replacing_a_referenced_asset_file_stops_the_run_before_submission() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("edited-asset");
    create_node_project(&handle, &directory, "solo", "@{hero#image} NODE_SOLO").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_SOLO", b"solo-bytes");
    let asset = directory.join("media/imports/hero.png");
    std::fs::create_dir_all(directory.join("media/imports")).expect("imports directory");
    std::fs::write(&asset, b"hero-first").expect("first asset");
    write_text(
        &handle,
        "entities/hero.xml",
        r#"<entity id="hero" kind="character" name="Hero"><variant id="default" name="Base"><desc>brave hero</desc><media id="front" src="media/imports/hero.png" /></variant></entity>"#,
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh asset entity");
    let quote = plan(&handle, vec![node_key("solo")]).await.expect("plan");
    std::fs::write(&asset, b"hero-second").expect("second asset");
    let error = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect_err("the referenced asset changed");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    assert_eq!(provider.generate_calls(), 0);

    let quote = plan(&handle, vec![node_key("solo")]).await.expect("replan");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("an unchanged asset runs");
    assert_eq!(summary.outcomes()[0].disposition(), RunDisposition::Ready);
    assert_eq!(provider.generate_calls(), 1);
    app.shutdown().await.expect("shutdown");
}

async fn set_default_image_model(handle: &AppHandle, model: &str) {
    let path = app::WorkspacePath::parse("openflow.toml").expect("manifest path");
    let revision = handle
        .semantic_source_revision(&path)
        .expect("manifest revision")
        .expect("tracked manifest");
    let edits = vec![
        ManifestEdit::new(
            ManifestField::Provider(ModelTask::Image),
            ManifestValue::Text("studio".to_owned()),
        ),
        ManifestEdit::new(
            ManifestField::Model(ModelTask::Image),
            ManifestValue::Text(model.to_owned()),
        ),
    ];
    let epoch = handle.project_epoch().expect("epoch");
    handle
        .commit_project_edit(
            ProjectTransaction::new(epoch).with_patch(ProjectPatch::manifest(revision, edits)),
            CancellationToken::new(),
        )
        .await
        .expect("set default image model");
}

#[tokio::test]
async fn changing_an_inherited_default_model_stops_the_run_before_submission() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("edited-default");
    create_node_project(&handle, &directory, "solo", "solo NODE_SOLO").await;
    provider.set_project_directory(directory);
    edit_file(
        &handle,
        "canvases/main/nodes/solo.xml",
        r#"<image-gen id="solo" name="solo">
  <params />
  <prompt>solo NODE_SOLO</prompt>
</image-gen>
"#,
    )
    .await;
    set_default_image_model(&handle, "image-preview").await;
    let quote = plan(&handle, vec![node_key("solo")]).await.expect("plan");
    set_default_image_model(&handle, "image-final").await;
    let error = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect_err("the inherited model changed");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    assert_eq!(provider.generate_calls(), 0);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn editing_a_later_layer_during_a_gate_stops_before_that_layer() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("edited-layer");
    create_chain_project(&handle, &directory).await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_A", b"image-a-bytes");
    provider.push_complete("NODE_B", b"image-b-bytes");
    let quote = plan(&handle, vec![node_key("b")]).await.expect("plan");
    let (_snapshot, mut events) = handle.subscribe();
    let run = handle
        .run_semantic_plan(quote, CascadeMode::StepWithGate)
        .expect("run handle");
    let (gate_id, _gate) = wait_for_approval(&handle, &mut events, is_gate).await;
    let takes = handle
        .semantic_candidate_takes(node_key("a"))
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    adopt_candidate(&handle, node_key("a"), takes[0].id().clone())
        .await
        .expect("adopt upstream");
    edit_file(
        &handle,
        "canvases/main/nodes/b.xml",
        r#"<image-gen id="b" name="B">
  <params provider="studio" model="image-preview" />
  <prompt>edited @{a} NODE_B</prompt>
</image-gen>
"#,
    )
    .await;
    handle
        .answer_approval(gate_id, app::ApprovalDecision::Approve)
        .expect("approve gate");
    let error = run.result().await.expect_err("the second layer changed");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    assert_eq!(provider.generate_calls(), 1);
    assert!(directory.join("canvases/main/results/a.json").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adopting_an_upstream_layer_keeps_the_downstream_recipe_fingerprint() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("adopted-layer");
    create_chain_project(&handle, &directory).await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_A", b"image-a-bytes");
    provider.push_complete("NODE_B", b"image-b-bytes");
    let in_batch = [node_key("a"), node_key("b")].into_iter().collect();
    let fingerprint = || {
        let snapshot = handle.semantic_snapshot().expect("snapshot");
        project_model::compute_batch_recipe_fingerprint(
            snapshot.core(),
            &node_key("b"),
            &in_batch,
        )
        .expect("downstream fingerprint")
    };
    let quote = plan(&handle, vec![node_key("b")]).await.expect("plan");
    let entry = quote
        .entries()
        .iter()
        .find(|entry| entry.node() == &node_key("b"))
        .expect("downstream entry");
    assert!(matches!(entry.quote(), RunQuoteState::PendingUpstream));
    let planned = fingerprint();
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    assert!(
        summary
            .outcomes()
            .iter()
            .all(|outcome| outcome.disposition() == RunDisposition::Adopted)
    );
    assert_eq!(provider.generate_calls(), 2);
    assert_eq!(fingerprint(), planned);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn automatic_cascade_keeps_independent_branches_and_blocks_failed_descendants() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("branches");
    create_chain_project(&handle, &directory).await;
    write_text(
        &handle,
        "canvases/main/nodes/side.xml",
        r#"<image-gen id="side" name="Side">
  <params provider="studio" model="image-preview" />
  <prompt>side NODE_SIDE</prompt>
</image-gen>
"#,
    )
    .await;
    write_text(
        &handle,
        "canvases/main/nodes/bad.xml",
        r#"<image-gen id="bad" name="Bad">
  <params provider="studio" model="image-preview" />
  <prompt>bad NODE_BAD</prompt>
</image-gen>
"#,
    )
    .await;
    write_text(
        &handle,
        "canvases/main/nodes/child.xml",
        r#"<image-gen id="child" name="Child">
  <params provider="studio" model="image-preview" />
  <prompt>child @{bad} NODE_CHILD</prompt>
</image-gen>
"#,
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_SIDE", b"side-bytes");
    provider.push_failure("NODE_BAD");
    provider.push_complete("NODE_CHILD", b"child-bytes");
    let quote = plan(&handle, vec![node_key("side"), node_key("child")])
        .await
        .expect("plan branches");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let outcome = |node: &str| {
        summary
            .outcomes()
            .iter()
            .find(|outcome| outcome.node() == &node_key(node))
            .cloned()
            .expect("outcome")
    };
    assert_eq!(outcome("side").disposition(), RunDisposition::Adopted);
    let bad = outcome("bad");
    assert_eq!(bad.disposition(), RunDisposition::Failed);
    let bad_diagnostics = bad.diagnostics();
    assert_eq!(bad_diagnostics.len(), 1);
    assert_eq!(bad_diagnostics[0].code().as_str(), "run_failure");
    let failure = bad_diagnostics[0].error().expect("run failure");
    assert_eq!(failure.code(), "providers.bad_response");
    assert_eq!(failure.external_message(), Some("scripted failure"));
    assert_eq!(outcome("child").disposition(), RunDisposition::Blocked);
    assert_eq!(provider.generate_calls(), 2);
    assert!(directory.join("canvases/main/results/side.json").is_file());
    assert!(!directory.join("canvases/main/results/child.json").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn automatic_cascade_fails_a_schema_blocked_node_with_its_diagnostic() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("blocked-schema");
    create_chain_project(&handle, &directory).await;
    write_text(
        &handle,
        "canvases/main/nodes/side.xml",
        r#"<image-gen id="side" name="Side">
  <params provider="studio" model="image-preview" />
  <prompt>side NODE_SIDE</prompt>
</image-gen>
"#,
    )
    .await;
    write_text(
        &handle,
        "canvases/main/nodes/bad.xml",
        r#"<image-gen id="bad" name="Bad">
  <params provider="studio" model="image-preview" resolution="768p" />
  <prompt>bad NODE_BAD</prompt>
</image-gen>
"#,
    )
    .await;
    write_text(
        &handle,
        "canvases/main/nodes/child.xml",
        r#"<image-gen id="child" name="Child">
  <params provider="studio" model="image-preview" />
  <prompt>child @{bad} NODE_CHILD</prompt>
</image-gen>
"#,
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_SIDE", b"side-bytes");
    provider.push_complete("NODE_CHILD", b"child-bytes");
    let quote = plan(&handle, vec![node_key("side"), node_key("child")])
        .await
        .expect("plan blocked branch");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let outcome = |node: &str| {
        summary
            .outcomes()
            .iter()
            .find(|outcome| outcome.node() == &node_key(node))
            .cloned()
            .expect("outcome")
    };
    assert_eq!(outcome("side").disposition(), RunDisposition::Adopted);
    let bad = outcome("bad");
    assert_eq!(bad.disposition(), RunDisposition::Failed);
    assert_eq!(bad.diagnostics().len(), 1);
    assert_eq!(
        bad.diagnostics()[0].code().as_str(),
        "providers.parameter_invalid"
    );
    assert_eq!(bad.diagnostics()[0].field(), Some("resolution"));
    assert_eq!(bad.diagnostics()[0].value(), Some("768p"));
    assert_eq!(outcome("child").disposition(), RunDisposition::Blocked);
    assert_eq!(provider.generate_calls(), 1);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn batch_runs_check_saved_prompts_against_the_declared_policy() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "batch-policy").await;
    for (id, attributes, prompt) in [
        ("legacy", "", "NODE_LEGACY rain falls."),
        ("legacy-chinese", "", "NODE_OLD 雨夜。"),
        ("chinese", " checks=\"1\"", "NODE_CHINESE 雨夜。"),
        (
            "kept",
            " checks=\"1\" keep-language-for=\"studio/night-shift\"",
            "integrated_multimodal_description: [Shot 1] NODE_KEPT 雨夜。\n\noverall_soundscape: Rain.\n\nnon_diegetic_music: N/A",
        ),
        ("draft", " checks=\"1\"", "NODE_DRAFT rain falls."),
    ] {
        write_text(
            &handle,
            &format!("canvases/main/nodes/{id}.xml"),
            &format!(
                "<video-gen id=\"{id}\" name=\"{id}\">\n  <params provider=\"studio\" model=\"night-shift\" />\n  <prompt{attributes}>{prompt}</prompt>\n</video-gen>\n"
            ),
        )
        .await;
    }
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    provider.set_project_directory(directory);
    provider.push_complete("NODE_LEGACY", b"legacy-bytes");
    provider.push_complete("NODE_OLD", b"old-bytes");
    provider.push_complete("NODE_KEPT", b"kept-bytes");
    let quote = plan(
        &handle,
        ["legacy", "legacy-chinese", "chinese", "kept", "draft"]
            .map(node_key)
            .to_vec(),
    )
    .await
    .expect("plan batch");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    for (id, disposition, code) in [
        ("legacy", RunDisposition::Adopted, None),
        ("legacy-chinese", RunDisposition::Adopted, None),
        ("kept", RunDisposition::Adopted, None),
        (
            "chinese",
            RunDisposition::Failed,
            Some("project_model.prompt.language"),
        ),
        (
            "draft",
            RunDisposition::Failed,
            Some("project_model.prompt.key_order"),
        ),
    ] {
        let outcome = summary
            .outcomes()
            .iter()
            .find(|outcome| outcome.node() == &node_key(id))
            .expect("outcome");
        assert_eq!(outcome.disposition(), disposition, "{id}");
        if let Some(code) = code {
            assert!(
                outcome
                    .diagnostics()
                    .iter()
                    .any(|diagnostic| diagnostic.has_error() && diagnostic.code().as_str() == code),
                "{id}: {:?}",
                outcome.diagnostics()
            );
        }
    }
    assert_eq!(provider.generate_calls(), 3);
    app.shutdown().await.expect("shutdown");
}

const NIGHT_PROMPT: &str = "integrated_multimodal_description: [Shot 1] NODE_NIGHT 雨夜，@{linxiao#anchor} 走来，<d>[Chinese] 走吧。</d>\n\noverall_soundscape: 雨声。\n\nnon_diegetic_music: N/A";
const NIGHT_MASKED: &str = "⟦1⟧ 雨夜，⟦2⟧ 走来，⟦3⟧ 雨声。⟦4⟧";
const NIGHT_REPLY: &str =
    "⟦1⟧ On a rainy night, ⟦2⟧ walks over and says, ⟦3⟧ Rain.⟦4⟧";
const NIGHT_SENT: &str = "integrated_multimodal_description: [Shot 1] NODE_NIGHT On a rainy night, a man in a blue robe walks over and says, <d>[Chinese] 走吧。</d>\n\noverall_soundscape: Rain.\n\nnon_diegetic_music: N/A";

fn translation_reply(prompt: &str) -> ScriptedResponse {
    sse_text_response(&serde_json::json!({ "prompt": prompt }).to_string())
}

fn night_node(id: &str, attributes: &str, prompt: &str) -> String {
    let prompt = prompt.replace('<', "&lt;");
    format!(
        "<video-gen id=\"{id}\" name=\"{id}\">\n  <params provider=\"studio\" model=\"night-shift\" />\n  <prompt{attributes}>{prompt}</prompt>\n</video-gen>\n"
    )
}

struct TranslationProject {
    translator: Value,
    app: App,
    handle: AppHandle,
    provider: Arc<TestProvider>,
    directory: PathBuf,
}

async fn start_translation_project(
    temp: &tempfile::TempDir,
    server: &FakeProviderServer,
) -> TranslationProject {
    start_translation_project_on(temp, server, "studio").await
}

async fn start_translation_project_on(
    temp: &tempfile::TempDir,
    server: &FakeProviderServer,
    provider_id: &str,
) -> TranslationProject {
    let provider = Arc::new(TestProvider::with_id(provider_id));
    let ports = semantic_ports(Arc::new(TestFacts::new()), provider.clone());
    let (app, handle) = start_with_ports(temp, ports).await;
    let selection = configure_test_provider(&handle, &server.base_url).await;
    let translator = serde_json::to_value(app::PromptTranslator::from_selection(&selection))
        .expect("translator setting");
    set_prompt_translation(&handle, translator.clone()).await;
    let (_, directory) = create_semantic_project(&handle, temp, "translated").await;
    write_text(
        &handle,
        "entities/linxiao.xml",
        "<entity id=\"linxiao\" kind=\"character\" name=\"林霄\">\n  <variant id=\"default\" name=\"默认\">\n    <desc>黑发微乱。</desc>\n    <anchor lang=\"en\">a man in a blue robe</anchor>\n  </variant>\n</entity>\n",
    )
    .await;
    write_text(
        &handle,
        "canvases/main/nodes/night.xml",
        &night_node("night", " checks=\"1\"", NIGHT_PROMPT)
            .replace("provider=\"studio\"", &format!("provider=\"{provider_id}\"")),
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_NIGHT", b"night-bytes");
    TranslationProject {
        translator,
        app,
        handle,
        provider,
        directory,
    }
}

async fn run_nodes(handle: &AppHandle, nodes: &[&str]) -> app::RunSummary {
    let quote = plan(handle, nodes.iter().copied().map(node_key).collect())
        .await
        .expect("plan");
    handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary")
}

fn outcome_of<'a>(
    summary: &'a app::RunSummary,
    node: &str,
) -> &'a app::SemanticRunOutcome {
    summary
        .outcomes()
        .iter()
        .find(|outcome| outcome.node() == &node_key(node))
        .expect("outcome")
}

async fn wait_for_text_request(server: &FakeProviderServer) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while server.recorded_requests().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("translation request");
}

#[tokio::test]
async fn checked_prompts_are_translated_once_per_run_and_only_in_the_sent_request() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        translation_reply(NIGHT_REPLY),
        translation_reply(NIGHT_REPLY),
    ]);
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let source = project.directory.join("canvases/main/nodes/night.xml");
    let before = std::fs::read_to_string(&source).expect("source");
    let preview = handle
        .preview_compilation(node_key("night"))
        .expect("preview handle")
        .result()
        .await
        .expect("preview");
    let app::CompileResult::Ready(preview) = preview else {
        panic!("the preview should be ready");
    };
    assert!(
        preview
            .diagnostics()
            .iter()
            .all(|diagnostic| !diagnostic.has_error())
    );
    let quote = plan(&handle, vec![node_key("night")]).await.expect("plan");
    assert!(server.recorded_requests().is_empty());

    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    assert_eq!(
        outcome_of(&summary, "night").candidates().len(),
        1,
        "{summary:?}"
    );
    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 1);
    assert!(request_tool_names(&requests[0]).is_empty());
    let body: Value = serde_json::from_str(&requests[0]).expect("request json");
    assert_eq!(body["messages"].as_array().map(Vec::len), Some(2));
    let sent = request_text(&requests[0]);
    assert!(sent.contains(NIGHT_MASKED), "{sent}");
    for fixed in ["走吧", "blue robe", "NODE_NIGHT", "黑发微乱"] {
        assert!(!sent.contains(fixed), "sent {fixed}");
    }
    assert_eq!(project.provider.prompts(), [NIGHT_SENT]);
    let (_, record) = record_for_node(&project.directory, "night");
    assert_eq!(record["request"]["compiledText"], NIGHT_SENT);
    assert_eq!(
        std::fs::read_to_string(&source).expect("source"),
        before
    );

    project.provider.push_complete("NODE_NIGHT", b"second-bytes");
    run_nodes(&handle, &["night"]).await;
    assert_eq!(server.recorded_requests().len(), 2);
    assert_eq!(project.provider.prompts(), [NIGHT_SENT, NIGHT_SENT]);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_batch_translates_every_eligible_shot_and_leaves_the_others_alone() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        translation_reply(NIGHT_REPLY),
        translation_reply(NIGHT_REPLY),
    ]);
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let kept = NIGHT_PROMPT.replace("NODE_NIGHT", "NODE_KEPT");
    for (id, xml) in [
        (
            "dawn",
            night_node(
                "dawn",
                " checks=\"1\"",
                &NIGHT_PROMPT.replace("NODE_NIGHT", "NODE_DAWN"),
            ),
        ),
        ("legacy", night_node("legacy", "", "NODE_LEGACY 雨夜。")),
        (
            "kept",
            night_node(
                "kept",
                " checks=\"1\" keep-language-for=\"studio/night-shift\"",
                &kept,
            ),
        ),
        (
            "other",
            night_node("other", " checks=\"1\"", "NODE_OTHER 雨夜。")
                .replace("night-shift", "video-preview"),
        ),
        (
            "still",
            "<image-gen id=\"still\" name=\"still\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt checks=\"1\">NODE_STILL 雨夜。</prompt>\n</image-gen>\n".to_owned(),
        ),
    ] {
        write_text(&handle, &format!("canvases/main/nodes/{id}.xml"), &xml).await;
        project
            .provider
            .push_complete(&format!("NODE_{}", id.to_uppercase()), id.as_bytes());
    }
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let nodes = ["night", "dawn", "legacy", "kept", "other", "still"];
    let summary = run_nodes(&handle, &nodes).await;
    for node in nodes {
        assert_eq!(
            outcome_of(&summary, node).disposition(),
            RunDisposition::Adopted,
            "{node}: {summary:?}"
        );
    }
    assert_eq!(server.recorded_requests().len(), 2);
    let prompts = project.provider.prompts();
    assert_eq!(prompts.len(), nodes.len());
    for expected in [
        NIGHT_SENT.to_owned(),
        NIGHT_SENT.replace("NODE_NIGHT", "NODE_DAWN"),
        "NODE_LEGACY 雨夜。".to_owned(),
        kept.replace("@{linxiao#anchor}", "a man in a blue robe"),
        "NODE_OTHER 雨夜。".to_owned(),
        "NODE_STILL 雨夜。".to_owned(),
    ] {
        assert!(prompts.contains(&expected), "{expected}: {prompts:?}");
    }
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn failed_translations_never_submit_a_video() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        sse_text_response("On a rainy night, a man walks over."),
        translation_reply("⟦1⟧ On a rainy night, ⟦3⟧ walks over and says, ⟦2⟧ Rain.⟦4⟧"),
        translation_reply(NIGHT_MASKED),
        sse_finished_text_response("{\"prompt\": \"On a rainy", "length"),
    ]);
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let mut failures = Vec::new();
    for code in [
        "app.prompt_translation_invalid",
        "app.prompt_translation_invalid",
        "app.prompt_translation_invalid",
        "app.prompt_translation_too_long",
    ] {
        failures.push((run_nodes(&handle, &["night"]).await, code));
    }
    assert_eq!(server.recorded_requests().len(), 4);
    for setting in [
        serde_json::json!({
            "providerId": "local-test",
            "modelId": "test-model",
            "connectionRevision": "old-connection"
        }),
        serde_json::json!({
            "providerId": "deleted",
            "modelId": "test-model",
            "connectionRevision": "deleted"
        }),
        serde_json::json!("local-test"),
    ] {
        set_prompt_translation(&handle, setting).await;
        failures.push((
            run_nodes(&handle, &["night"]).await,
            "app.prompt_translator_unavailable",
        ));
    }
    for (summary, code) in &failures {
        let outcome = outcome_of(summary, "night");
        assert_eq!(outcome.disposition(), RunDisposition::Failed);
        assert_eq!(
            outcome.diagnostics()[0].error().map(|error| error.code()),
            Some(*code)
        );
    }
    assert_eq!(server.recorded_requests().len(), 4);
    assert_eq!(project.provider.generate_calls(), 0);

    set_prompt_translation(&handle, Value::Null).await;
    let summary = run_nodes(&handle, &["night"]).await;
    let outcome = outcome_of(&summary, "night");
    assert_eq!(outcome.disposition(), RunDisposition::Failed);
    assert!(
        outcome
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.code().as_str() == "project_model.prompt.language")
    );
    assert_eq!(project.provider.generate_calls(), 0);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn changing_the_translator_or_language_choice_after_the_quote_stops_the_run() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(Vec::new());
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let quote = plan(&handle, vec![node_key("night")]).await.expect("plan");
    edit_file(
        &handle,
        "canvases/main/nodes/night.xml",
        &night_node(
            "night",
            " checks=\"1\" keep-language-for=\"studio/night-shift\"",
            NIGHT_PROMPT,
        ),
    )
    .await;
    let kept = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect_err("the language choice changed");
    assert_eq!(kept.code().as_str(), "project_model.stale_plan");

    edit_file(
        &handle,
        "canvases/main/nodes/night.xml",
        &night_node("night", " checks=\"1\"", NIGHT_PROMPT),
    )
    .await;
    let quote = plan(&handle, vec![node_key("night")]).await.expect("replan");
    set_prompt_translation(
        &handle,
        serde_json::json!({
            "providerId": "local-test",
            "modelId": "other-model",
            "connectionRevision": "other"
        }),
    )
    .await;
    let rerouted = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect_err("the translator changed");
    assert_eq!(rerouted.code().as_str(), "project_model.stale_plan");
    assert!(server.recorded_requests().is_empty());
    assert_eq!(project.provider.generate_calls(), 0);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn withdrawing_consent_during_translation_submits_no_video() {
    let temp = tempfile::tempdir().expect("temp");
    let (release, held) = std::sync::mpsc::channel();
    let server =
        FakeProviderServer::start(vec![translation_reply(NIGHT_REPLY).held_until(held)]);
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let withdraw = async {
        wait_for_text_request(&server).await;
        set_prompt_translation(&handle, Value::Null).await;
        release.send(()).expect("release reply");
    };
    let (summary, ()) = tokio::join!(run_nodes(&handle, &["night"]), withdraw);
    let outcome = outcome_of(&summary, "night");
    assert_eq!(outcome.disposition(), RunDisposition::Failed);
    assert_eq!(outcome.diagnostics()[0].code().as_str(), "stale_plan");
    assert_eq!(project.provider.generate_calls(), 0);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cancelling_during_translation_submits_no_video() {
    let temp = tempfile::tempdir().expect("temp");
    let (release, held) = std::sync::mpsc::channel();
    let server =
        FakeProviderServer::start(vec![translation_reply(NIGHT_REPLY).held_until(held)]);
    let mut project = start_translation_project(&temp, &server).await;
    let quote = plan(&project.handle, vec![node_key("night")])
        .await
        .expect("plan");
    let task = project
        .handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle");
    wait_for_text_request(&server).await;
    project.handle.cancel(task.id()).expect("cancel run");
    let summary = tokio::time::timeout(std::time::Duration::from_secs(2), task.result())
        .await
        .expect("the cancelled run should finish promptly")
        .expect("run summary");
    assert_eq!(
        outcome_of(&summary, "night").disposition(),
        RunDisposition::Cancelled
    );
    drop(release);
    assert_eq!(project.provider.generate_calls(), 0);
    assert!(semantic_task_records(&project.directory).is_empty());
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn editing_the_node_during_translation_submits_no_video() {
    let temp = tempfile::tempdir().expect("temp");
    let (release, held) = std::sync::mpsc::channel();
    let server =
        FakeProviderServer::start(vec![translation_reply(NIGHT_REPLY).held_until(held)]);
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let edit = async {
        wait_for_text_request(&server).await;
        edit_file(
            &handle,
            "canvases/main/nodes/night.xml",
            &night_node("night", " checks=\"1\"", &NIGHT_PROMPT.replace("雨声", "风声")),
        )
        .await;
        release.send(()).expect("release reply");
    };
    let (summary, ()) = tokio::join!(run_nodes(&handle, &["night"]), edit);
    let outcome = outcome_of(&summary, "night");
    assert_eq!(outcome.disposition(), RunDisposition::Failed);
    assert_eq!(outcome.diagnostics()[0].code().as_str(), "stale_plan");
    assert_eq!(project.provider.generate_calls(), 0);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn turning_translation_on_after_the_quote_stops_the_run() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(Vec::new());
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    set_prompt_translation(&handle, Value::Null).await;
    let quote = plan(&handle, vec![node_key("night")]).await.expect("plan");
    set_prompt_translation(&handle, project.translator.clone()).await;
    let error = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect_err("translation was turned on");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    assert!(server.recorded_requests().is_empty());
    assert_eq!(project.provider.generate_calls(), 0);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn changing_the_translator_while_a_quote_is_built_returns_no_quote() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(Vec::new());
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let gate = project.provider.hold_price();
    let toggle = async {
        gate.entered.notified().await;
        set_prompt_translation(&handle, Value::Null).await;
        gate.release.notify_one();
    };
    let (quote, ()) = tokio::join!(plan(&handle, vec![node_key("night")]), toggle);
    let error = quote.expect_err("the translator changed");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_malformed_translator_setting_still_reports_the_language_in_preview() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(Vec::new());
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    for (setting, is_reported) in [
        (project.translator.clone(), false),
        (serde_json::json!("local-test"), true),
        (Value::Null, true),
    ] {
        set_prompt_translation(&handle, setting.clone()).await;
        let preview = handle
            .preview_compilation(node_key("night"))
            .expect("preview handle")
            .result()
            .await
            .expect("preview");
        let app::CompileResult::Ready(preview) = preview else {
            panic!("the preview should be ready");
        };
        assert_eq!(
            preview
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code().as_str() == "project_model.prompt.language"),
            is_reported,
            "{setting}"
        );
    }
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_pending_layer_translates_only_after_its_upstream_image_is_adopted() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![translation_reply("⟦1⟧ A rainy night.⟦2⟧")]);
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let prompt = "subject_definitions: NODE_CHASE @{still}\n\nsummary: 雨夜。\n\nretention_analysis: N/A\n\ndetailed_description: N/A\n\noverall_soundscape: N/A\n\nnon_diegetic_music: N/A";
    write_text(
        &handle,
        "canvases/main/nodes/still.xml",
        "<image-gen id=\"still\" name=\"still\">\n  <params provider=\"studio\" model=\"image-preview\" />\n  <prompt>NODE_STILL</prompt>\n</image-gen>\n",
    )
    .await;
    write_text(
        &handle,
        "canvases/main/nodes/chase.xml",
        &night_node("chase", " checks=\"1\"", prompt),
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    project.provider.push_complete("NODE_STILL", b"still-bytes");
    project.provider.push_complete("NODE_CHASE", b"chase-bytes");
    let quote = plan(&handle, vec![node_key("chase")]).await.expect("plan");
    assert_eq!(
        quote.layers(),
        &[vec![node_key("still")], vec![node_key("chase")]]
    );
    let entry = quote
        .entries()
        .iter()
        .find(|entry| entry.node() == &node_key("chase"))
        .expect("downstream entry");
    assert!(matches!(entry.quote(), RunQuoteState::PendingUpstream));
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    for node in ["still", "chase"] {
        assert_eq!(
            outcome_of(&summary, node).disposition(),
            RunDisposition::Adopted,
            "{node}: {summary:?}"
        );
    }
    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 1);
    assert!(request_text(&requests[0]).contains("⟦1⟧ 雨夜。⟦2⟧"));
    assert_eq!(
        project.provider.prompts(),
        [
            "NODE_STILL".to_owned(),
            prompt
                .replace("@{still}", "{{ref 1}}")
                .replace("雨夜。", "A rainy night."),
        ]
    );
    assert!(project.provider.submits()[1].contains(&"still.json".to_owned()));
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_translation_over_the_colab_limit_submits_no_video() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![translation_reply(
        &NIGHT_REPLY.replace("Rain.", &"Rain. ".repeat(700)),
    )]);
    let mut project = start_translation_project_on(&temp, &server, "colab").await;
    let summary = run_nodes(&project.handle, &["night"]).await;
    let outcome = outcome_of(&summary, "night");
    assert_eq!(outcome.disposition(), RunDisposition::Failed);
    assert_eq!(
        outcome.diagnostics()[0].error().map(|error| error.code()),
        Some("app.prompt_translation_too_long")
    );
    assert_eq!(server.recorded_requests().len(), 1);
    assert_eq!(project.provider.generate_calls(), 0);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn text_model_failures_keep_the_provider_message_and_submit_no_video() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![
        ScriptedResponse::failure(422, "the text model is overloaded"),
        ScriptedResponse::failure(500, "internal"),
    ]);
    let mut project = start_translation_project(&temp, &server).await;
    for message in [Some("the text model is overloaded"), None] {
        let summary = run_nodes(&project.handle, &["night"]).await;
        let outcome = outcome_of(&summary, "night");
        assert_eq!(outcome.disposition(), RunDisposition::Failed);
        let failure = outcome.diagnostics()[0].error().expect("run failure");
        assert_eq!(failure.code(), "app.prompt_translator_unavailable");
        assert_eq!(failure.external_message(), message);
    }
    assert_eq!(server.recorded_requests().len(), 2);
    assert_eq!(project.provider.generate_calls(), 0);
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn an_omni_anchor_with_loose_punctuation_is_sent_as_fixed_text() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![translation_reply(
        "⟦1⟧ On a rainy night, ⟦2⟧ walks over.",
    )]);
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    for (path, content) in [
        ("media/imports/lin.png", "lin-bytes".to_owned()),
        (
            "entities/lin.xml",
            "<entity id=\"lin\" kind=\"character\" name=\"Lin\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>黑发。</desc>\n    <anchor lang=\"en\">a woman ( tall ) , grey coat</anchor>\n    <media id=\"front\" src=\"media/imports/lin.png\" />\n  </variant>\n</entity>\n".to_owned(),
        ),
        (
            "canvases/main/nodes/omni.xml",
            night_node("omni", " checks=\"1\"", "NODE_OMNI 雨夜，@{lin} 走来。")
                .replace("night-shift", "gemini-omni"),
        ),
    ] {
        write_text(&handle, path, &content).await;
    }
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    project.provider.push_complete("NODE_OMNI", b"omni-bytes");
    let summary = run_nodes(&handle, &["omni"]).await;
    assert_eq!(
        outcome_of(&summary, "omni").disposition(),
        RunDisposition::Adopted,
        "{summary:?}"
    );
    let requests = server.recorded_requests();
    assert_eq!(requests.len(), 1);
    assert!(!request_text(&requests[0]).contains("tall"));
    assert_eq!(
        project.provider.prompts(),
        ["NODE_OMNI On a rainy night, a woman (tall), grey coat walks over."]
    );
    project.app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn resuming_a_translated_video_and_running_its_dependent_never_translate_again() {
    let temp = tempfile::tempdir().expect("temp");
    let server = FakeProviderServer::start(vec![translation_reply(NIGHT_REPLY)]);
    let mut project = start_translation_project(&temp, &server).await;
    let handle = project.handle.clone();
    let provider = Arc::clone(&project.provider);
    write_text(
        &handle,
        "canvases/main/nodes/dusk.xml",
        &night_node(
            "dusk",
            " checks=\"1\"",
            &NIGHT_PROMPT.replace("NODE_NIGHT", "NODE_DUSK"),
        )
        .replace(
            "</video-gen>",
            "  <markers>\n    <marker id=\"end\" name=\"End\" t=\"1s\" />\n  </markers>\n</video-gen>",
        ),
    )
    .await;
    write_text(
        &handle,
        "canvases/main/nodes/follow.xml",
        &night_node("follow", "", "NODE_FOLLOW @{dusk/end}")
            .replace("night-shift", "video-preview"),
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    provider.block_resume();
    provider.push_accepted("NODE_DUSK", "remote-dusk");
    provider.push_complete("NODE_FOLLOW", b"follow-bytes");
    let quote = handle
        .plan_semantic_node(node_key("dusk"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let task = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle");
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        provider.resume_entered.notified(),
    )
    .await
    .expect("accepted video task should start polling");
    handle.cancel(task.id()).expect("cancel run task");
    let summary = task.result().await.expect("run summary");
    assert_eq!(
        outcome_of(&summary, "dusk").disposition(),
        RunDisposition::ResultUnknown
    );
    assert_eq!(server.recorded_requests().len(), 1);

    provider.resume_blocks.store(false, Ordering::SeqCst);
    let (record_task, _) = record_for_node(&project.directory, "dusk");
    let takes = handle
        .resume_semantic_generation(record_task)
        .expect("resume handle")
        .result()
        .await
        .expect("resumed takes");
    assert_eq!(takes.len(), 1);
    assert_eq!(provider.generate_calls(), 1);
    assert_eq!(server.recorded_requests().len(), 1);

    adopt_candidate(&handle, node_key("dusk"), takes[0].id().clone())
        .await
        .expect("adopt resumed take");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    assert_eq!(
        handle
            .semantic_snapshot()
            .expect("snapshot")
            .core()
            .node_state_in(&node_key("dusk")),
        Some(app::NodeState::Ready)
    );
    let quote = handle
        .plan_semantic_node(node_key("follow"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan dependent");
    assert_eq!(quote.layers(), &[vec![node_key("follow")]]);
    assert!(quote.entries()[0].diagnostics().is_empty());
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle")
        .result()
        .await
        .expect("dependent run summary");
    assert_eq!(
        outcome_of(&summary, "follow").disposition(),
        RunDisposition::Adopted,
        "{summary:?}"
    );
    assert_eq!(server.recorded_requests().len(), 1);
    assert_eq!(provider.generate_calls(), 2);
    project.app.shutdown().await.expect("shutdown");
}

fn is_gate(request: &app::ApprovalRequest) -> bool {
    matches!(request, app::ApprovalRequest::SemanticGenerationGate { .. })
}

async fn wait_for_approval(
    handle: &AppHandle,
    events: &mut app::AppEvents,
    matches: fn(&app::ApprovalRequest) -> bool,
) -> (app::ApprovalId, app::ApprovalRequest) {
    loop {
        match events.next().await {
            Some(AppEventDelivery::Event {
                event: AppEvent::ApprovalChanged { .. },
                ..
            })
            | Some(AppEventDelivery::Event { .. }) => {
                let snapshot = handle.subscribe().0;
                let found = snapshot
                    .pending_approvals()
                    .iter()
                    .find(|approval| matches(approval.request()))
                    .map(|approval| (approval.id().clone(), approval.request().clone()));
                if let Some(found) = found {
                    return found;
                }
            }
            Some(AppEventDelivery::ResyncRequired) => {}
            Some(_) => {}
            None => {
                let snapshot = handle.subscribe().0;
                let mut pending = snapshot.pending_approvals().to_vec();
                if let Some(approval) = pending
                    .drain(..)
                    .find(|approval| matches(approval.request()))
                {
                    return (approval.id().clone(), approval.request().clone());
                }
            }
        }
    }
}

async fn create_video_gate_project(handle: &AppHandle, directory: &Path) -> PathBuf {
    std::fs::create_dir_all(directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.to_path_buf(), "gate")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    write_text(
        handle,
        "canvases/main/nodes/base.xml",
        r#"<video-gen id="base" name="Base">
  <params provider="studio" model="video-preview" />
  <prompt>base NODE_BASE</prompt>
  <markers>
    <marker id="end" name="End" t="1s" />
  </markers>
</video-gen>
"#,
    )
    .await;
    write_text(
        handle,
        "canvases/main/nodes/mid.xml",
        r#"<video-gen id="mid" name="Mid">
  <params provider="studio" model="video-preview" />
  <prompt>mid NODE_MID @{base/end}</prompt>
</video-gen>
"#,
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    directory.to_path_buf()
}

#[tokio::test]
async fn step_gate_waits_for_adoption_and_applies_actual_price_after_marker_changes() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) =
        start_with_ports(&temp, semantic_ports(Arc::clone(&facts), provider.clone())).await;
    let directory = temp.path().join("gate");
    create_video_gate_project(&handle, &directory).await;
    provider.set_project_directory(directory.clone());
    provider.push_complete_many("NODE_BASE", &[b"base-take-0", b"base-take-1"]);
    provider.push_complete("NODE_MID", b"mid-bytes");
    provider.switch_price_after(2);
    let quote = plan(&handle, vec![node_key("mid")]).await.expect("plan gate");
    assert_eq!(quote.layers().len(), 2);
    let (_snapshot, mut events) = handle.subscribe();
    let run = handle
        .run_semantic_plan(quote, CascadeMode::StepWithGate)
        .expect("run handle");
    let (gate_id, gate) = wait_for_approval(&handle, &mut events, is_gate).await;
    assert!(matches!(
        gate,
        app::ApprovalRequest::SemanticGenerationGate { .. }
    ));
    let app::ApprovalRequest::SemanticGenerationGate {
        layer, candidates, ..
    } = gate
    else {
        return;
    };
    assert_eq!(layer, 0);
    assert_eq!(candidates.len(), 2);
    assert_eq!(provider.generate_calls(), 1);
    let takes = handle
        .semantic_candidate_takes(node_key("base"))
        .expect("candidate handle")
        .result()
        .await
        .expect("base candidate takes");
    assert_eq!(takes.len(), 2);
    adopt_candidate(&handle, node_key("base"), takes[1].id().clone())
        .await
        .expect("adopt second take");
    edit_file(
        &handle,
        "canvases/main/nodes/base.xml",
        r#"<video-gen id="base" name="Base">
  <params provider="studio" model="video-preview" />
  <prompt>base NODE_BASE</prompt>
  <markers>
    <marker id="end" name="End" t="2s" />
  </markers>
</video-gen>
"#,
    )
    .await;
    handle
        .answer_approval(gate_id, app::ApprovalDecision::Approve)
        .expect("approve gate");
    let (mid_gate_id, mid_gate) = wait_for_approval(&handle, &mut events, is_gate).await;
    assert!(matches!(
        mid_gate,
        app::ApprovalRequest::SemanticGenerationGate { .. }
    ));
    let app::ApprovalRequest::SemanticGenerationGate {
        layer, candidates, ..
    } = mid_gate
    else {
        return;
    };
    assert_eq!(layer, 1);
    assert_eq!(candidates.len(), 1);
    handle
        .answer_approval(mid_gate_id, app::ApprovalDecision::Approve)
        .expect("approve mid gate");
    let summary = run.result().await.expect("run summary");
    assert_eq!(provider.generate_calls(), 2);
    let submits = provider.submits();
    assert!(submits[1].contains(&"base.json".to_owned()));
    let frames = facts.frames.frame_requests();
    assert!(
        frames
            .iter()
            .any(|request| request.presentation_time() >= std::time::Duration::from_millis(1500)),
        "downstream did not materialize the edited marker"
    );
    let mid = summary
        .outcomes()
        .iter()
        .find(|outcome| outcome.node() == &node_key("mid"))
        .expect("mid outcome");
    assert_eq!(mid.disposition(), RunDisposition::Ready);
    assert!(!directory.join("canvases/main/results/mid.json").exists());
    let mid_takes = handle
        .semantic_candidate_takes(node_key("mid"))
        .expect("candidate handle")
        .result()
        .await
        .expect("mid candidate takes");
    adopt_candidate(&handle, node_key("mid"), mid_takes[0].id().clone())
        .await
        .expect("adopt mid");
    assert!(directory.join("canvases/main/results/mid.json").is_file());
    app.shutdown().await.expect("shutdown");
}

async fn create_node_project(
    handle: &AppHandle,
    directory: &Path,
    id: &str,
    marker: &str,
) -> PathBuf {
    std::fs::create_dir_all(directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.to_path_buf(), id)
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    write_text(
        handle,
        &format!("canvases/main/nodes/{id}.xml"),
        &format!(
            r#"<image-gen id="{id}" name="{id}">
  <params provider="studio" model="image-preview" />
  <prompt>{marker}</prompt>
</image-gen>
"#
        ),
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    directory.to_path_buf()
}

async fn adopt_candidate(
    handle: &AppHandle,
    node: app::NodeKey,
    take: app::CandidateTakeId,
) -> Result<app::TransactionReceipt, app::AppError> {
    let request = app::AdoptSemanticTake::new(
        handle.project_epoch().expect("epoch"),
        node,
        take,
    );
    handle
        .adopt_semantic_take(request, CancellationToken::new())
        .await
}

async fn wait_for_candidate_event(events: &mut app::AppEvents) -> Vec<app::CandidateTake> {
    loop {
        match events.next().await {
            Some(AppEventDelivery::Event {
                event: AppEvent::SemanticCandidatesChanged { candidates, .. },
                ..
            }) => return candidates,
            Some(AppEventDelivery::Event { .. }) | Some(AppEventDelivery::ResyncRequired) => {}
            Some(_) => {}
            None => return Vec::new(),
        }
    }
}

#[tokio::test]
async fn candidate_arrival_is_durable_and_never_changes_results() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("candidates");
    create_node_project(&handle, &directory, "solo", "solo NODE_SOLO").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_SOLO", b"solo-bytes");
    let quote = handle
        .plan_semantic_node(node_key("solo"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let (_snapshot, mut events) = handle.subscribe();
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let outcome = &summary.outcomes()[0];
    assert_eq!(outcome.disposition(), RunDisposition::Ready);
    assert_eq!(outcome.candidates().len(), 1);
    assert!(!directory.join("canvases/main/results/solo.json").exists());
    assert!(!directory.join("canvases/main/results/solo.md").exists());
    let event_candidates = wait_for_candidate_event(&mut events).await;
    assert_eq!(event_candidates.len(), 1);
    assert_eq!(event_candidates[0].id(), &outcome.candidates()[0]);
    let takes = handle
        .semantic_candidate_takes(node_key("solo"))
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id(), &outcome.candidates()[0]);
    adopt_candidate(&handle, node_key("solo"), takes[0].id().clone())
        .await
        .expect("adopt candidate");
    assert!(directory.join("canvases/main/results/solo.json").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adopted_candidate_updates_path_emits_event_and_saves_to_entity() {
    const ADOPTED_PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
        0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
        0x00, 0x90, 0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08,
        0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D,
        0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("adopted");
    create_node_project(&handle, &directory, "adopted", "adopted NODE_ADOPTED").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_ADOPTED", ADOPTED_PNG);
    let quote = handle
        .plan_semantic_node(node_key("adopted"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let takes = handle
        .semantic_candidate_takes(node_key("adopted"))
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    assert_eq!(takes.len(), 1);
    let take = takes[0].clone();
    assert!(!take.is_adopted());
    assert!(take.trash_expires_at_milliseconds().is_some());
    assert!(
        take.media_path()
            .is_some_and(|path| path.starts_with(".openflow/trash/files/"))
    );
    let (_snapshot, mut events) = handle.subscribe();
    adopt_candidate(&handle, node_key("adopted"), take.id().clone())
        .await
        .expect("adopt candidate");
    let event_candidates = wait_for_candidate_event(&mut events).await;
    assert_eq!(event_candidates.len(), 1);
    let event_take = &event_candidates[0];
    assert!(event_take.is_adopted());
    assert_eq!(event_take.trash_expires_at_milliseconds(), None);
    let adopted_media_path = event_take
        .media_path()
        .expect("adopted media path")
        .to_owned();
    assert!(adopted_media_path.starts_with("media/outputs/adopted-"));
    assert!(adopted_media_path.ends_with(".png"));
    assert_eq!(
        std::fs::read(directory.join(&adopted_media_path)).expect("adopted media"),
        ADOPTED_PNG.to_vec()
    );
    let task_path = directory
        .join(".openflow/tasks")
        .join(format!("{}.json", take.id().task().as_str()));
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(task_path).expect("task record"))
            .expect("task record json");
    assert_eq!(
        record["candidates"][0]["adopted"].as_bool(),
        Some(true),
        "candidate is marked adopted"
    );
    assert_eq!(
        record["candidates"][0]["path"].as_str(),
        Some(adopted_media_path.as_str())
    );
    let reloaded = handle
        .semantic_candidate_takes(node_key("adopted"))
        .expect("candidate handle")
        .result()
        .await
        .expect("reloaded candidates");
    assert_eq!(reloaded.len(), 1);
    assert!(reloaded[0].is_adopted());
    assert_eq!(
        reloaded[0].media_path(),
        Some(adopted_media_path.as_str())
    );
    assert_eq!(reloaded[0].trash_expires_at_milliseconds(), None);
    write_text(
        &handle,
        "entities/hero.xml",
        "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>brave hero</desc></variant></entity>",
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh entity");
    let entity_path = app::WorkspacePath::parse("entities/hero.xml").expect("entity path");
    let entity_bytes = handle
        .read_project_file(&entity_path)
        .await
        .expect("entity bytes");
    let target = EntityMediaTarget::new(
        symbol("hero"),
        symbol("default"),
        FileRevision::from_bytes(&entity_bytes),
        EntityMediaPlacement::Append,
    );
    let save = SaveEntityImageRequest::new(
        handle.project_epoch().expect("epoch"),
        EntityImageSource::candidate(node_key("adopted"), take.id().clone()),
        target,
    );
    let receipt = handle
        .save_entity_image(save, CancellationToken::new())
        .await
        .expect("save adopted candidate to entity");
    assert!(
        directory
            .join(receipt.media_path().as_str())
            .is_file(),
        "saved entity media exists"
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn renaming_a_generation_node_rekeys_task_records_and_candidate_takes() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("rekey");
    create_node_project(&handle, &directory, "solo", "NODE_REKEY").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_REKEY", b"rekey-bytes");
    let quote = handle
        .plan_semantic_node(node_key("solo"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let take = summary.outcomes()[0].candidates()[0].clone();
    let task_path = directory
        .join(".openflow/tasks")
        .join(format!("{}.json", take.task().as_str()));
    let mut record: Value =
        serde_json::from_str(&std::fs::read_to_string(&task_path).expect("task record"))
            .expect("task record json");
    record["dependencyFingerprint"] = serde_json::json!("legacy-dependency");
    record["sources"] = serde_json::json!([{
        "path": "canvases/main/nodes/solo.xml",
        "revision": "legacy-source"
    }]);
    record["outputs"] = serde_json::json!([{
        "path": "canvases/main/results/solo.json",
        "revision": "legacy-output"
    }]);
    std::fs::write(&task_path, serde_json::to_vec_pretty(&record).expect("record json"))
        .expect("write legacy record");
    handle
        .rename_symbol(
            RenameSubject::Reference(Target::symbol(symbol("solo"), Vec::new())),
            symbol("solo2"),
            CancellationToken::new(),
        )
        .await
        .expect("rename generation node");
    assert!(!directory.join("canvases/main/nodes/solo.xml").exists());
    assert!(directory.join("canvases/main/nodes/solo2.xml").exists());
    let takes = handle
        .semantic_candidate_takes(node_key("solo2"))
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    assert_eq!(takes.len(), 1);
    assert_eq!(takes[0].id(), &take);
    assert_eq!(takes[0].node(), &node_key("solo2"));
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(&task_path).expect("task record"))
            .expect("task record json");
    assert_eq!(record["node"], "solo2");
    assert!(record.get("dependencyFingerprint").is_none());
    assert_eq!(
        record["sources"][0]["path"],
        serde_json::json!("canvases/main/nodes/solo2.xml")
    );
    assert_eq!(
        record["outputs"][0]["path"],
        serde_json::json!("canvases/main/results/solo2.json")
    );
    adopt_candidate(&handle, node_key("solo2"), take.clone())
        .await
        .expect("adopt renamed candidate");
    assert!(directory.join("canvases/main/results/solo2.json").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn obsolete_binding_fields_remain_readable_during_take_switch() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("legacy-binding");
    create_node_project(&handle, &directory, "legacy-binding", "NODE_BINDING").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_BINDING", b"legacy-binding-first");
    provider.push_complete("NODE_BINDING", b"legacy-binding-second");
    let quote = handle
        .plan_semantic_node(node_key("legacy-binding"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let first = summary.outcomes()[0].candidates()[0].clone();
    adopt_candidate(&handle, node_key("legacy-binding"), first)
        .await
        .expect("adopt first candidate");
    let binding_path = directory.join(".openflow/tasks/adoptions/canvas/main/legacy-binding.json");
    let mut binding: Value =
        serde_json::from_str(&std::fs::read_to_string(&binding_path).expect("binding"))
            .expect("binding json");
    binding["runFingerprint"] = serde_json::json!("legacy-run");
    binding["outputRevision"] = serde_json::json!("legacy-output-revision");
    binding["consumedSummary"] = serde_json::json!({ "prompt_digest": "legacy-prompt" });
    std::fs::write(
        &binding_path,
        serde_json::to_vec_pretty(&binding).expect("binding json"),
    )
    .expect("write legacy binding");
    let takes = handle
        .semantic_candidate_takes(node_key("legacy-binding"))
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    assert_eq!(takes.len(), 1);
    assert!(takes[0].is_adopted());
    let quote = handle
        .plan_semantic_node(node_key("legacy-binding"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan second node");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("second run summary");
    let second = summary.outcomes()[0].candidates()[0].clone();
    adopt_candidate(&handle, node_key("legacy-binding"), second.clone())
        .await
        .expect("switch to second candidate");
    let rewritten: Value =
        serde_json::from_str(&std::fs::read_to_string(&binding_path).expect("binding"))
            .expect("binding json");
    assert!(rewritten.get("runFingerprint").is_none());
    assert!(rewritten.get("outputRevision").is_none());
    assert!(rewritten.get("consumedSummary").is_none());
    let takes = handle
        .semantic_candidate_takes(node_key("legacy-binding"))
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    assert_eq!(takes.len(), 2);
    assert_eq!(
        takes.iter().filter(|take| take.is_adopted()).count(),
        1
    );
    assert!(takes.iter().any(|take| take.id() == &second && take.is_adopted()));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_succeeds_after_recipe_change() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("baseline");
    create_node_project(&handle, &directory, "stale", "stale NODE_STALE").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_STALE", b"stale-bytes");
    let quote = handle
        .plan_semantic_node(node_key("stale"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let takes = handle
        .semantic_candidate_takes(node_key("stale"))
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    edit_file(
        &handle,
        "canvases/main/nodes/stale.xml",
        r#"<image-gen id="stale" name="stale">
  <params provider="studio" model="image-preview" />
  <prompt>stale edited NODE_STALE</prompt>
</image-gen>
"#,
    )
    .await;
    handle
        .adopt_semantic_take(
            app::AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node_key("stale"),
                takes[0].id().clone(),
            ),
            CancellationToken::new(),
        )
        .await
        .expect("edited recipe does not reject adoption");
    assert!(directory.join("canvases/main/results/stale.json").is_file());
    let quote = handle
        .plan_semantic_node(node_key("stale"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan after adoption");
    let entry = quote
        .entries()
        .iter()
        .find(|entry| entry.node() == &node_key("stale"))
        .expect("entry");
    assert_eq!(
        entry.reason(),
        RunQuoteReason::Scheduled {
            prerequisite: false
        }
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn unrelated_snapshot_refresh_keeps_candidates_adoptable() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("unrelated-dependencies");
    create_node_project(&handle, &directory, "unrelated", "unrelated NODE_UNRELATED").await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_UNRELATED", b"unrelated take");
    let quote = handle
        .plan_semantic_node(node_key("unrelated"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let take = summary.outcomes()[0].candidates()[0].clone();
    let record_path = directory
        .join(".openflow/tasks")
        .join(format!("{}.json", take.task().as_str()));
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(record_path).expect("task record"))
            .expect("task record json");
    let outputs = record["outputs"].as_array().expect("output baselines");
    assert!(
        outputs
            .iter()
            .any(|baseline| baseline["path"].as_str() == Some("canvases/main/results/unrelated.json"))
    );
    write_text(
        &handle,
        "entities/unrelated-prop.xml",
        "<entity id=\"unrelated-prop\" kind=\"prop\" name=\"Unrelated\"><variant id=\"default\" name=\"Base\"><desc /></variant></entity>",
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh unrelated entity");
    handle
        .adopt_semantic_take(
            app::AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node_key("unrelated"),
                take
            ),
            CancellationToken::new(),
        )
        .await
        .expect("unrelated refresh does not stale the candidate");
    assert!(directory.join("canvases/main/results/unrelated.json").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn adoption_succeeds_after_upstream_changes() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("dependencies");
    create_node_project(&handle, &directory, "deps", "deps NODE_DEPS").await;
    write_text(
        &handle,
        "entities/hero.xml",
        "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>brave hero</desc></variant></entity>",
    )
    .await;
    write_text(
        &handle,
        "docs/guide.md",
        "---\nid: guide\nkind: lore\nname: Guide\n---\n# Guide\nancient lore\n",
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh dependencies");
    edit_file(
        &handle,
        "canvases/main/nodes/deps.xml",
        r#"<image-gen id="deps" name="deps">
  <params provider="studio" model="image-preview" />
  <prompt>Use @{hero} and @{guide} NODE_DEPS</prompt>
</image-gen>
"#,
    )
    .await;
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_DEPS", b"first dependency take");
    let quote = handle
        .plan_semantic_node(node_key("deps"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let take = summary.outcomes()[0].candidates()[0].clone();
    edit_file(
        &handle,
        "entities/hero.xml",
        "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Base\"><desc>cowardly hero</desc></variant></entity>",
    )
    .await;
    handle
        .adopt_semantic_take(
            app::AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node_key("deps"),
                take,
            ),
            CancellationToken::new(),
        )
        .await
        .expect("a changed role description does not reject the candidate");
    assert!(directory.join("canvases/main/results/deps.json").is_file());
    provider.push_complete("NODE_DEPS", b"second dependency take");
    let quote = handle
        .plan_semantic_node(node_key("deps"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan after adoption");
    let summary = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("second run summary");
    let take = summary.outcomes()[0].candidates()[0].clone();
    edit_file(
        &handle,
        "docs/guide.md",
        "---\nid: guide\nkind: lore\nname: Guide\n---\n# Guide\nchanged lore\n",
    )
    .await;
    handle
        .adopt_semantic_take(
            app::AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node_key("deps"),
                take,
            ),
            CancellationToken::new(),
        )
        .await
        .expect("a changed referenced document does not reject the candidate");
    assert!(directory.join("canvases/main/results/deps.json").is_file());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn take_ownership_is_bound_to_project_node_and_candidate_index() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("ownership");
    create_node_project(&handle, &directory, "owner", "owner NODE_OWNER").await;
    write_text(
        &handle,
        "canvases/main/nodes/other.xml",
        r#"<image-gen id="other" name="other">
  <params provider="studio" model="image-preview" />
  <prompt>other NODE_OTHER</prompt>
</image-gen>
"#,
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_OWNER", b"owner-bytes");
    let quote = handle
        .plan_semantic_node(node_key("owner"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle")
        .result()
        .await
        .expect("run summary");
    let takes = handle
        .semantic_candidate_takes(node_key("owner"))
        .expect("candidate handle")
        .result()
        .await
        .expect("candidate takes");
    let error = handle
        .adopt_semantic_take(
            app::AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node_key("other"),
                takes[0].id().clone(),
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("candidate belongs to another node");
    assert_eq!(error.code().as_str(), "app.task_not_resumable");
    let forged = app::CandidateTakeId::new(takes[0].id().task().clone(), 9);
    let error = handle
        .adopt_semantic_take(
            app::AdoptSemanticTake::new(
                handle.project_epoch().expect("epoch"),
                node_key("owner"),
                forged,
            ),
            CancellationToken::new(),
        )
        .await
        .expect_err("forged index is unavailable");
    assert_eq!(error.code().as_str(), "project_model.media_purged");
    assert_eq!(takes[0].id().output_index(), 0);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn concurrent_run_and_resume_never_submit_a_paid_attempt_twice() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("concurrent");
    create_node_project(&handle, &directory, "race", "race NODE_RACE").await;
    provider.set_project_directory(directory.clone());
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    provider.push_blocked("NODE_RACE", Arc::clone(&entered), Arc::clone(&release));
    let quote = handle
        .plan_semantic_node(node_key("race"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let first = handle
        .run_semantic_plan(quote.clone(), CascadeMode::Automatic)
        .expect("first run handle");
    entered.notified().await;
    let error = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("second run handle")
        .result()
        .await
        .expect_err("a quote is admitted once");
    assert_eq!(error.code().as_str(), "project_model.stale_plan");
    release.notify_waiters();
    first.result().await.expect("first run summary");
    assert_eq!(provider.generate_calls(), 1);
    let task = app::TaskId::new();
    let error = handle
        .resume_semantic_generation(task)
        .expect("resume handle")
        .result()
        .await
        .expect_err("no durable record to resume");
    assert_eq!(error.code().as_str(), "app.task_not_resumable");
    assert_eq!(provider.generate_calls(), 1);
    assert_eq!(provider.resume_calls(), 0);
    app.shutdown().await.expect("shutdown");
}

async fn create_video_node_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    name: &str,
    id: &str,
    marker: &str,
) -> PathBuf {
    let (_, directory) = create_semantic_project(handle, temp, name).await;
    write_text(
        handle,
        &format!("canvases/main/nodes/{id}.xml"),
        &format!(
            r#"<video-gen id="{id}" name="{id}">
  <params provider="studio" model="video-preview" />
  <prompt>{marker}</prompt>
</video-gen>
"#
        ),
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    directory
}

fn semantic_task_records(directory: &Path) -> Vec<(TaskId, Value)> {
    let Ok(entries) = std::fs::read_dir(directory.join(".openflow/tasks")) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Ok(task_id) = TaskId::parse(stem) else {
            continue;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        records.push((task_id, value));
    }
    records
}

fn record_for_node(directory: &Path, node: &str) -> (TaskId, Value) {
    semantic_task_records(directory)
        .into_iter()
        .find(|(_, record)| record["node"].as_str() == Some(node))
        .expect("semantic task record for node")
}

#[tokio::test]
async fn confirmed_cancel_of_accepted_video_task_records_cancelled_and_rejects_resume() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    provider.block_resume();
    provider.set_cancel_result(Ok(MediaCancel::Confirmed));
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = create_video_node_project(
        &handle,
        &temp,
        "confirmed-cancel",
        "video",
        "NODE_VIDEO",
    )
    .await;
    provider.set_project_directory(directory.clone());
    provider.push_accepted("NODE_VIDEO", "remote-video");
    let quote = handle
        .plan_semantic_node(node_key("video"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let task = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle");
    let task_id = task.id().clone();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        provider.resume_entered.notified(),
    )
    .await
    .expect("accepted video task should start polling");
    handle.cancel(&task_id).expect("cancel run task");
    let summary = tokio::time::timeout(std::time::Duration::from_secs(2), task.result())
        .await
        .expect("cancelled run should finish promptly")
        .expect("run summary");
    let outcome = summary
        .outcomes()
        .iter()
        .find(|outcome| outcome.node() == &node_key("video"))
        .expect("video outcome");
    assert_eq!(outcome.disposition(), RunDisposition::Cancelled);
    assert_eq!(provider.resume_calls(), 1);
    assert_eq!(provider.cancel_calls(), 1);
    let (record_task, record) = record_for_node(&directory, "video");
    assert_eq!(record["state"], "cancelled");
    assert_eq!(record["errorCode"], "app.cancelled");
    assert_eq!(record["checkpoint"]["stage"], "accepted");
    assert_eq!(record["checkpoint"]["providerData"]["remoteId"], "remote-video");
    let snapshot = handle.task(&task_id).expect("task snapshot");
    assert!(matches!(snapshot.state(), app::TaskState::Cancelled));
    let resume_calls = provider.resume_calls();
    let error = handle
        .resume_semantic_generation(record_task)
        .expect("resume handle")
        .result()
        .await
        .expect_err("cancelled record cannot be resumed");
    assert_eq!(error.code().as_str(), "app.task_not_resumable");
    assert_eq!(provider.resume_calls(), resume_calls);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn unconfirmed_cancel_of_accepted_video_task_records_result_unknown_without_auto_resume() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    provider.block_resume();
    provider.set_cancel_result(Ok(MediaCancel::NotCancellable));
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = create_video_node_project(
        &handle,
        &temp,
        "unconfirmed-cancel",
        "video",
        "NODE_VIDEO",
    )
    .await;
    provider.set_project_directory(directory.clone());
    provider.push_accepted("NODE_VIDEO", "remote-video");
    let quote = handle
        .plan_semantic_node(node_key("video"))
        .expect("plan handle")
        .result()
        .await
        .expect("plan node");
    let task = handle
        .run_semantic_plan(quote, CascadeMode::Single)
        .expect("run handle");
    let task_id = task.id().clone();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        provider.resume_entered.notified(),
    )
    .await
    .expect("accepted video task should start polling");
    handle.cancel(&task_id).expect("cancel run task");
    let summary = tokio::time::timeout(std::time::Duration::from_secs(2), task.result())
        .await
        .expect("unconfirmed cancellation should finish promptly")
        .expect("run summary");
    let outcome = summary
        .outcomes()
        .iter()
        .find(|outcome| outcome.node() == &node_key("video"))
        .expect("video outcome");
    assert_eq!(outcome.disposition(), RunDisposition::ResultUnknown);
    assert_eq!(outcome.diagnostics().len(), 1);
    assert_eq!(
        outcome.diagnostics()[0]
            .error()
            .expect("run failure")
            .code(),
        "providers.result_unknown"
    );
    assert_eq!(provider.resume_calls(), 1);
    assert_eq!(provider.cancel_calls(), 1);
    let (_, record) = record_for_node(&directory, "video");
    assert_eq!(record["state"], "resultUnknown");
    assert_eq!(record["errorCode"], "providers.result_unknown");
    assert_eq!(record["checkpoint"]["stage"], "accepted");
    assert_eq!(record["checkpoint"]["providerData"]["remoteId"], "remote-video");
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(provider.resume_calls(), 1);
    let snapshot = handle.task(&task_id).expect("task snapshot");
    assert!(matches!(
        snapshot.state(),
        app::TaskState::Failed(error) if error.code().as_str() == "providers.result_unknown"
    ));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cancelling_a_layered_run_marks_unsubmitted_nodes_cancelled() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    provider.block_resume();
    provider.set_cancel_result(Ok(MediaCancel::Confirmed));
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("layered-cancel");
    create_chain_project(&handle, &directory).await;
    provider.set_project_directory(directory.clone());
    provider.push_accepted("NODE_A", "remote-a");
    provider.push_complete("NODE_B", b"b-bytes");
    provider.push_complete("NODE_C", b"c-bytes");
    let quote = plan(&handle, vec![node_key("c")])
        .await
        .expect("plan cascade");
    assert_eq!(quote.layers().len(), 3);
    let task = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle");
    let task_id = task.id().clone();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        provider.resume_entered.notified(),
    )
    .await
    .expect("first layer should start polling");
    handle.cancel(&task_id).expect("cancel cascade");
    let summary = tokio::time::timeout(std::time::Duration::from_secs(2), task.result())
        .await
        .expect("cancelled cascade should finish promptly")
        .expect("run summary");
    for node in ["a", "b", "c"] {
        let outcome = summary
            .outcomes()
            .iter()
            .find(|outcome| outcome.node() == &node_key(node))
            .expect("outcome");
        assert_eq!(outcome.disposition(), RunDisposition::Cancelled);
    }
    assert_eq!(provider.generate_calls(), 1);
    assert_eq!(provider.resume_calls(), 1);
    assert_eq!(provider.cancel_calls(), 1);
    assert!(!directory.join("canvases/main/results/a.json").exists());
    assert!(!directory.join("canvases/main/results/b.json").exists());
    assert!(!directory.join("canvases/main/results/c.json").exists());
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cancelling_automatic_run_before_adoption_keeps_candidate_takes_unadopted() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    provider.block_resume();
    provider.set_cancel_result(Ok(MediaCancel::Confirmed));
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let (_, directory) = create_semantic_project(&handle, &temp, "automatic-cancel").await;
    write_text(
        &handle,
        "canvases/main/nodes/a.xml",
        r#"<image-gen id="a" name="A">
  <params provider="studio" model="image-preview" />
  <prompt>NODE_A</prompt>
</image-gen>
"#,
    )
    .await;
    write_text(
        &handle,
        "canvases/main/nodes/b.xml",
        r#"<image-gen id="b" name="B">
  <params provider="studio" model="image-preview" />
  <prompt>NODE_B</prompt>
</image-gen>
"#,
    )
    .await;
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    provider.set_project_directory(directory.clone());
    provider.push_complete("NODE_A", b"a-bytes");
    provider.push_accepted("NODE_B", "remote-b");
    let quote = plan(&handle, vec![node_key("a"), node_key("b")])
        .await
        .expect("plan two nodes");
    assert_eq!(quote.layers().len(), 1);
    let (_snapshot, mut events) = handle.subscribe();
    let task = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle");
    let task_id = task.id().clone();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        provider.resume_entered.notified(),
    )
    .await
    .expect("second node should start polling");
    let staged = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        wait_for_candidate_event(&mut events),
    )
    .await
    .expect("first node should stage a candidate take");
    assert_eq!(staged.len(), 1);
    tokio::task::yield_now().await;
    handle.cancel(&task_id).expect("cancel automatic run");
    let summary = tokio::time::timeout(std::time::Duration::from_secs(2), task.result())
        .await
        .expect("cancel should finish promptly")
        .expect("run summary");
    let outcome = |node: &str| {
        summary
            .outcomes()
            .iter()
            .find(|outcome| outcome.node() == &node_key(node))
            .cloned()
            .expect("outcome")
    };
    let first = outcome("a");
    assert_eq!(first.disposition(), RunDisposition::Ready);
    assert_eq!(first.candidates().len(), 1);
    assert!(first.adopted().is_none());
    assert_eq!(outcome("b").disposition(), RunDisposition::Cancelled);
    assert!(!directory.join("canvases/main/results/a.json").exists());
    assert_eq!(provider.generate_calls(), 2);
    assert_eq!(provider.resume_calls(), 1);
    assert_eq!(provider.cancel_calls(), 1);
    assert_eq!(
        handle
            .semantic_candidate_takes(node_key("a"))
            .expect("candidate handle")
            .result()
            .await
            .expect("candidate takes")
            .len(),
        1
    );
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn cancellation_while_result_arrives_keeps_candidate_take_unadopted() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(TestFacts::new());
    let provider = Arc::new(TestProvider::new());
    let (mut app, handle) = start_with_ports(&temp, semantic_ports(facts, provider.clone())).await;
    let directory = temp.path().join("late-result-cancel");
    create_node_project(&handle, &directory, "late", "late NODE_LATE").await;
    provider.set_project_directory(directory.clone());
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    provider.push_blocked("NODE_LATE", Arc::clone(&entered), Arc::clone(&release));
    let quote = plan(&handle, vec![node_key("late")]).await.expect("plan");
    let task = handle
        .run_semantic_plan(quote, CascadeMode::Automatic)
        .expect("run handle");
    let task_id = task.id().clone();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        entered.notified(),
    )
    .await
    .expect("generation should start");
    handle.cancel(&task_id).expect("cancel run");
    release.notify_waiters();
    let summary = tokio::time::timeout(std::time::Duration::from_secs(2), task.result())
        .await
        .expect("cancelled run should finish promptly")
        .expect("run summary");
    let outcome = summary
        .outcomes()
        .iter()
        .find(|outcome| outcome.node() == &node_key("late"))
        .expect("outcome");
    assert_eq!(outcome.disposition(), RunDisposition::Ready);
    assert_eq!(outcome.candidates().len(), 1);
    assert!(outcome.adopted().is_none());
    assert!(!directory.join("canvases/main/results/late.json").exists());
    assert_eq!(
        handle
            .semantic_candidate_takes(node_key("late"))
            .expect("candidate handle")
            .result()
            .await
            .expect("candidate takes")
            .len(),
        1
    );
    assert_eq!(provider.generate_calls(), 1);
    assert_eq!(provider.resume_calls(), 0);
    assert_eq!(provider.cancel_calls(), 0);
    app.shutdown().await.expect("shutdown");
}
