use crate::common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use app::{
    App, AppConfig, AppError, AppHandle, CreativeDefaults, NewSemanticProject, PlatformPorts,
    PreparedSemanticGeneration, SymbolId,
};
use futures::future::BoxFuture;
use media::contracts::{
    ClipMaterializer, ExtractedFrame, FakeClipMaterializer, FakeMediaFactsBackend,
    FrameExtractionRequest, FrameSchedule, MaterializedClip, MediaFactRequest, MediaFacts,
    MediaFactsBackend,
};
use media::playback::{PixelSize, PlaybackError};
use providers::{
    InputRoleSpec, KeyBalance, MediaCancel, MediaInputSource, MediaPoll, MediaProviderPlugin,
    MediaRequest, MediaSubmission, ModelParameterSchema, ParameterSpec,
    ParameterValueType, PluginContext, PriceRequest, PromptLanguage, PromptPolicy, ProviderBalance,
    ProviderDescriptor, ProviderError, ProviderModel, ProviderModelType, ProviderPrice,
    ProviderTaskData, ReferenceExpansion, ReferenceRole, ServerRewrite, VideoPromptFormat,
};
use serde_json::Value;
use types::CancellationToken;
use workspace::WorkspacePath as ParsedPath;

struct BlockingState {
    started: Arc<tokio::sync::Notify>,
    released: Mutex<bool>,
    finished: Condvar,
}

struct FakeFacts {
    facts: Mutex<BTreeMap<String, MediaFacts>>,
    probes: Mutex<BTreeMap<String, usize>>,
    frames: FakeMediaFactsBackend,
    blocking: Option<BlockingState>,
}

impl FakeFacts {
    fn new() -> Self {
        Self {
            facts: Mutex::new(BTreeMap::new()),
            probes: Mutex::new(BTreeMap::new()),
            frames: FakeMediaFactsBackend::new(),
            blocking: None,
        }
    }

    fn blocking() -> (Self, Arc<tokio::sync::Notify>) {
        let started = Arc::new(tokio::sync::Notify::new());
        let mut facts = Self::new();
        facts.blocking = Some(BlockingState {
            started: Arc::clone(&started),
            released: Mutex::new(false),
            finished: Condvar::new(),
        });
        (facts, started)
    }

    fn insert(&self, name: &str, facts: MediaFacts) {
        self.facts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(name.to_owned(), facts);
    }

    fn release(&self) {
        if let Some(blocking) = &self.blocking {
            *blocking
                .released
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = true;
            blocking.finished.notify_all();
        }
    }

    fn probe_count(&self, name: &str) -> usize {
        self.probes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(name)
            .copied()
            .unwrap_or_default()
    }

    fn frame_count(&self) -> usize {
        self.frames.frame_requests().len()
    }
}

impl MediaFactsBackend for FakeFacts {
    fn probe_facts(
        &self,
        request: &MediaFactRequest,
        cancel: &CancellationToken,
    ) -> Result<MediaFacts, PlaybackError> {
        if cancel.is_cancelled() {
            return Err(PlaybackError::Cancelled);
        }
        if let Some(blocking) = &self.blocking {
            blocking.started.notify_one();
            let mut released = blocking
                .released
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            while !*released {
                released = blocking
                    .finished
                    .wait(released)
                    .unwrap_or_else(|error| error.into_inner());
            }
        }
        let name = request
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let mut probes = self
            .probes
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let count = probes.entry(name.clone()).or_insert(0);
        *count = count.saturating_add(1);
        drop(probes);
        self.facts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&name)
            .cloned()
            .ok_or(PlaybackError::FileMissing)
    }

    fn extract_frame(
        &self,
        request: &FrameExtractionRequest,
        cancel: &CancellationToken,
    ) -> Result<ExtractedFrame, PlaybackError> {
        self.frames.extract_frame(request, cancel)
    }
}

struct FakeProvider {
    descriptor: ProviderDescriptor,
    schema: Option<ModelParameterSchema>,
    adapter: String,
}

impl FakeProvider {
    fn image(id: &str, model: &str, schema: ModelParameterSchema) -> Self {
        Self::provider(id, model, ProviderModelType::Image, schema)
    }

    fn video(id: &str, model: &str, schema: ModelParameterSchema) -> Self {
        Self::provider(id, model, ProviderModelType::Video, schema)
    }

    fn audio(id: &str, model: &str, schema: ModelParameterSchema) -> Self {
        Self::provider(id, model, ProviderModelType::Audio, schema)
    }

    fn provider(
        id: &str,
        model: &str,
        model_type: ProviderModelType,
        schema: ModelParameterSchema,
    ) -> Self {
        let mut descriptor = ProviderDescriptor::new(id, id, "1");
        descriptor.models = vec![ProviderModel::new(model, model, model_type)];
        Self {
            descriptor,
            schema: Some(schema),
            adapter: format!("{id}-adapter-1"),
        }
    }

    fn undeclared(id: &str, model: &str) -> Self {
        let mut descriptor = ProviderDescriptor::new(id, id, "1");
        descriptor.models = vec![ProviderModel::new(model, model, ProviderModelType::Image)];
        Self {
            descriptor,
            schema: None,
            adapter: format!("{id}-adapter-1"),
        }
    }
}

impl MediaProviderPlugin for FakeProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        if self
            .descriptor
            .models
            .iter()
            .any(|model| model.id == model_id)
        {
            self.schema.clone()
        } else {
            None
        }
    }

    fn adapter_identity(&self) -> &str {
        &self.adapter
    }

    fn generate(
        &self,
        _request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        Box::pin(async { Err(ProviderError::unsupported("not used by this test")) })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async { Err(ProviderError::unsupported("not used by this test")) })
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
        _request: PriceRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<Option<ProviderPrice>, ProviderError>> {
        Box::pin(async { Ok(None) })
    }

    fn balance(
        &self,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<ProviderBalance, ProviderError>> {
        Box::pin(async { Ok(ProviderBalance::new(0.0, "credits", KeyBalance::Unlimited)) })
    }
}

fn node_key(value: &str) -> app::NodeKey {
    app::NodeKey::new(
        app::SymbolScope::Canvas(SymbolId::parse("main").expect("canvas")),
        SymbolId::parse(value).expect("node"),
    )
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

fn image_schema(provider: &str, model: &str) -> ModelParameterSchema {
    ModelParameterSchema::new(provider, model, "fake", providers::MediaType::Image)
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
            .with_creative(providers::CreativeField::AspectRatio),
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
            .with_creative(providers::CreativeField::Resolution)
            .with_default(Value::String("1080p".to_owned())),
        )
        .with_parameter(
            ParameterSpec::new(
                "quality",
                ParameterValueType::Enumeration {
                    values: vec![
                        Value::String("high".to_owned()),
                        Value::String("low".to_owned()),
                    ],
                },
            )
            .with_default(Value::String("high".to_owned())),
        )
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 4))
}

async fn create_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    provider: &str,
    model: &str,
) -> (app::NodeKey, PathBuf) {
    let directory = temp.path().join("project");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "compile")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let media = ParsedPath::parse("media/imports/pic.png").expect("media path");
    handle
        .write_project_file(&media, "0123456789abcdef", None)
        .await
        .expect("write media");
    let entity = r#"<entity id="pic" kind="character" name="Pic">
  <variant id="default" name="Pic">
    <desc>A picture.</desc>
    <media id="front" src="media/imports/pic.png" />
  </variant>
</entity>
"#;
    handle
        .write_project_file(
            &ParsedPath::parse("entities/pic.xml").expect("entity path"),
            entity,
            None,
        )
        .await
        .expect("write entity");
    let node = format!(
        r#"<image-gen id="hero" name="Hero">
  <params provider="{provider}" model="{model}" quality="high" />
  <prompt>Draw @{{pic#image}} and @{{pic#image}}</prompt>
</image-gen>
"#
    );
    handle
        .write_project_file(
            &ParsedPath::parse("canvases/main/nodes/hero.xml").expect("node path"),
            &node,
            None,
        )
        .await
        .expect("write node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    (
        node_key("hero"),
        directory.join("media/imports/pic.png"),
    )
}

fn image_facts(size: u64) -> MediaFacts {
    MediaFacts::new()
        .with_media_type(media::contracts::MediaType::Image)
        .with_size_bytes(size)
        .with_dimensions(PixelSize(64, 64))
}

fn video_facts() -> MediaFacts {
    MediaFacts::new()
        .with_media_type(media::contracts::MediaType::Video)
        .with_size_bytes(18)
        .with_dimensions(PixelSize(64, 64))
        .with_frame_schedule(
            FrameSchedule::from_presentation_times(
                vec![
                    Duration::ZERO,
                    Duration::from_millis(500),
                    Duration::from_millis(1000),
                    Duration::from_millis(1500),
                ],
                Some(Duration::from_secs(2)),
            )
            .expect("frame schedule"),
        )
}

fn video_schema(provider: &str, model: &str) -> ModelParameterSchema {
    ModelParameterSchema::new(provider, model, "fake", providers::MediaType::Video)
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceVideo, 1))
}

fn audio_schema(provider: &str, model: &str) -> ModelParameterSchema {
    ModelParameterSchema::new(provider, model, "fake", providers::MediaType::Audio).with_parameter(
        ParameterSpec::new(
            "mode",
            ParameterValueType::Enumeration {
                values: vec![
                    Value::String("tts".to_owned()),
                    Value::String("music".to_owned()),
                    Value::String("sfx".to_owned()),
                ],
            },
        )
        .with_default(Value::String("music".to_owned())),
    )
}

async fn create_video_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    provider: &str,
    model: &str,
) -> (app::NodeKey, PathBuf) {
    let directory = temp.path().join("project");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory.clone(), "compile")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let media = ParsedPath::parse("media/outputs/source-1.mp4").expect("media path");
    handle
        .write_project_file(&media, "video-source-bytes", None)
        .await
        .expect("write media");
    let source = format!(
        r#"<video-gen id="source" name="Source">
  <params provider="{provider}" model="{model}" />
  <prompt>Source</prompt>
  <markers>
    <marker id="end" name="End" start="1s" end="2s" />
  </markers>
</video-gen>
"#
    );
    handle
        .write_project_file(
            &ParsedPath::parse("canvases/main/nodes/source.xml").expect("source path"),
            &source,
            None,
        )
        .await
        .expect("write source");
    let node = format!(
        r#"<video-gen id="timed" name="Timed">
  <params provider="{provider}" model="{model}" />
  <prompt>Use @{{source/end}}</prompt>
</video-gen>
"#
    );
    handle
        .write_project_file(
            &ParsedPath::parse("canvases/main/nodes/timed.xml").expect("node path"),
            &node,
            None,
        )
        .await
        .expect("write node");
    handle
        .write_project_file(
            &ParsedPath::parse("canvases/main/results/source.json").expect("result path"),
            r#"{"version":2,"node":"source","src":"media/outputs/source-1.mp4"}"#,
            None,
        )
        .await
        .expect("write result");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    (
        node_key("timed"),
        directory.join("media/outputs/source-1.mp4"),
    )
}

async fn create_audio_project(
    handle: &AppHandle,
    temp: &tempfile::TempDir,
    provider: &str,
    model: &str,
) -> app::NodeKey {
    let directory = temp.path().join("project");
    std::fs::create_dir_all(&directory).expect("project directory");
    handle
        .create_semantic_project(
            NewSemanticProject::new(directory, "compile")
                .with_creative_defaults(CreativeDefaults::default()),
        )
        .await
        .expect("create semantic project");
    let node = format!(
        r#"<audio-gen id="voice" name="Voice">
  <params provider="{provider}" model="{model}" mode="tts" />
  <prompt>Speak this.</prompt>
</audio-gen>
"#
    );
    handle
        .write_project_file(
            &ParsedPath::parse("canvases/main/nodes/voice.xml").expect("node path"),
            &node,
            None,
        )
        .await
        .expect("write node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    node_key("voice")
}

fn ready(prepared: PreparedSemanticGeneration) -> app::PreparedSemanticRequest {
    match prepared {
        PreparedSemanticGeneration::Ready(ready) => ready,
        PreparedSemanticGeneration::Invalid(diagnostics) => {
            panic!("unexpected diagnostics: {diagnostics:?}")
        }
        _ => panic!("unexpected prepared generation"),
    }
}

#[tokio::test]
async fn fake_provider_uses_preview_slots_and_quote_parameters() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    facts.insert("pic.png", image_facts(16));
    let provider = Arc::new(FakeProvider::image(
        "fake",
        "image-model",
        image_schema("fake", "image-model"),
    ));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, _) = create_project(&handle, &temp, "fake", "image-model").await;
    let scope = handle.capture_semantic_run_scope().expect("scope");
    let cancel = CancellationToken::new();
    let prepared = handle
        .prepare_semantic_generation(&scope, &node, &cancel)
        .await
        .expect("prepare");
    let ready = ready(prepared);
    let price = ready.price_request().expect("price request");
    let request = handle
        .materialize_semantic_request(&scope, &ready, &cancel)
        .await
        .expect("materialize");
    let media = &request.request;
    assert_eq!(price.provider_id, media.selection().provider_id);
    assert_eq!(price.model, media.selection().model);
    assert_eq!(
        price.parameters.get("quality").and_then(Value::as_str),
        Some("high")
    );
    assert_eq!(
        price.parameters.get("aspect-ratio").and_then(Value::as_str),
        Some("16:9")
    );
    assert_eq!(
        price.parameters.get("resolution").and_then(Value::as_str),
        Some("1080p")
    );
    match media {
        MediaRequest::Image(image) => {
            assert_eq!(
                image.ratio.as_deref(),
                price.parameters.get("aspect-ratio").and_then(Value::as_str)
            );
            assert_eq!(
                image.size.as_deref(),
                price.parameters.get("resolution").and_then(Value::as_str)
            );
            assert_eq!(
                image.quality.as_deref(),
                price.parameters.get("quality").and_then(Value::as_str)
            );
            assert_eq!(image.images.len(), 1);
        }
        MediaRequest::Video(_) | MediaRequest::Audio(_) => panic!("expected an image request"),
        _ => panic!("expected an image request"),
    }
    assert_eq!(facts.probe_count("pic.png"), 1);
    assert_eq!(facts.frame_count(), 0);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_model_schema_exposes_parameters_defaults_ranges_and_enums() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    let provider = Arc::new(FakeProvider::image(
        "fake",
        "image-model",
        image_schema("fake", "image-model"),
    ));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, _) = create_project(&handle, &temp, "fake", "image-model").await;
    let schema = handle
        .semantic_model_schema(node.clone())
        .await
        .expect("model schema");
    assert_eq!(schema.provider(), "fake");
    assert_eq!(schema.model(), "image-model");
    assert_eq!(schema.media_type(), "image");
    assert!(schema.requires_prompt());
    let keys = schema
        .parameters()
        .iter()
        .map(app::SemanticModelParameter::key)
        .collect::<Vec<_>>();
    assert_eq!(keys, vec!["aspect-ratio", "resolution", "quality"]);
    let resolution = schema
        .parameters()
        .iter()
        .find(|parameter| parameter.key() == "resolution")
        .expect("resolution");
    assert_eq!(
        resolution.value_type(),
        app::SemanticModelParameterType::Enumeration
    );
    assert_eq!(resolution.default_value(), Some("1080p"));
    assert_eq!(resolution.allowed_values(), &["1080p", "720p"]);
    assert!(resolution.minimum().is_none());
    let quality = schema
        .parameters()
        .iter()
        .find(|parameter| parameter.key() == "quality")
        .expect("quality");
    assert_eq!(quality.default_value(), Some("high"));
    assert_eq!(schema.input_roles().len(), 1);
    assert_eq!(schema.input_roles()[0].role, ReferenceRole::ReferenceImage);
    assert_eq!(schema.input_roles()[0].maximum, 4);
    assert!(schema.exclusive_role_groups().is_empty());
    assert_eq!(
        schema.prompt_slot_syntax(),
        &providers::PromptSlotSyntax::image_index()
    );
    let missing = node_key("missing");
    let error = handle
        .semantic_model_schema(missing)
        .await
        .expect_err("unknown nodes have no schema");
    assert_eq!(error.code().as_str(), "project_model.ref.root_missing");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn semantic_model_schema_exposes_numeric_ranges_text_limits_and_required_fields() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    let schema =
        ModelParameterSchema::new("range", "range-model", "fake", providers::MediaType::Image)
            .with_parameter(
                ParameterSpec::new(
                    "steps",
                    ParameterValueType::Integer {
                        minimum: Some(1),
                        maximum: Some(8),
                    },
                )
                .with_required(),
            )
            .with_parameter(
                ParameterSpec::new(
                    "cfg",
                    ParameterValueType::Number {
                        minimum: Some(0.1),
                        maximum: Some(2.0),
                    },
                )
                .with_default(Value::from(0.5)),
            )
            .with_parameter(ParameterSpec::new(
                "note",
                ParameterValueType::Text {
                    maximum_characters: Some(20),
                },
            ));
    let provider = Arc::new(FakeProvider::image("range", "range-model", schema));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, _) = create_project(&handle, &temp, "range", "range-model").await;
    let schema = handle
        .semantic_model_schema(node)
        .await
        .expect("model schema");
    let steps = schema
        .parameters()
        .iter()
        .find(|parameter| parameter.key() == "steps")
        .expect("steps");
    assert_eq!(steps.value_type(), app::SemanticModelParameterType::Integer);
    assert!(steps.required());
    assert_eq!(steps.minimum(), Some(1.0));
    assert_eq!(steps.maximum(), Some(8.0));
    let cfg = schema
        .parameters()
        .iter()
        .find(|parameter| parameter.key() == "cfg")
        .expect("cfg");
    assert_eq!(cfg.default_value(), Some("0.5"));
    assert_eq!(cfg.minimum(), Some(0.1));
    assert_eq!(cfg.maximum(), Some(2.0));
    let note = schema
        .parameters()
        .iter()
        .find(|parameter| parameter.key() == "note")
        .expect("note");
    assert_eq!(note.value_type(), app::SemanticModelParameterType::Text);
    assert_eq!(note.maximum_characters(), Some(20));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn compiled_preview_exposes_text_slot_markers_and_resolved_sources() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    facts.insert("pic.png", image_facts(16));
    let provider = Arc::new(FakeProvider::image(
        "fake",
        "image-model",
        image_schema("fake", "image-model"),
    ));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, _) = create_project(&handle, &temp, "fake", "image-model").await;
    let preview = handle
        .preview_compilation(node)
        .expect("preview handle")
        .result()
        .await
        .expect("preview");
    let plan = match preview {
        app::CompileResult::Ready(plan) => plan,
        app::CompileResult::Pending(_) | app::CompileResult::Invalid(_) => {
            panic!("preview should be ready")
        }
        _ => panic!("preview should be ready"),
    };
    let compiled = app::compiled_prompt(&plan);
    assert_eq!(compiled.text(), "Draw Image 1 and Image 1");
    let slots = compiled
        .parts()
        .iter()
        .filter_map(|part| match part {
            app::CompiledPromptPart::Slot { source, .. } => Some(source.clone()),
            app::CompiledPromptPart::Text(_) | _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!slots.is_empty());
    assert!(slots.iter().all(|source| source.contains("pic")));
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn compiled_preview_renders_the_target_model_prompt_slot_syntax() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    facts.insert("pic.png", image_facts(16));
    let provider = Arc::new(FakeProvider::image(
        "fake",
        "qwen-image-edit",
        image_schema("fake", "qwen-image-edit"),
    ));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, _) = create_project(&handle, &temp, "fake", "qwen-image-edit").await;
    let preview = handle
        .preview_compilation(node.clone())
        .expect("preview handle")
        .result()
        .await
        .expect("preview");
    let plan = match preview {
        app::CompileResult::Ready(plan) => plan,
        app::CompileResult::Pending(_) | app::CompileResult::Invalid(_) => {
            panic!("preview should be ready")
        }
        _ => panic!("preview should be ready"),
    };
    assert_eq!(app::compiled_prompt(&plan).text(), "Draw <image1> and <image1>");
    let schema = handle
        .semantic_model_schema(node)
        .await
        .expect("model schema");
    assert_eq!(
        schema.prompt_slot_syntax(),
        &providers::PromptSlotSyntax::qwen_image_tag()
    );
    app.shutdown().await.expect("shutdown");
}

fn format_example(format_file: &str) -> String {
    format_file
        .split("```")
        .find(|block| block.contains("@{linxiao#image}"))
        .and_then(|block| block.split_once('\n'))
        .map(|(_, example)| example.trim().to_owned())
        .expect("format example")
}

#[tokio::test]
async fn prompt_format_examples_compile_for_their_models() {
    let minimax = include_str!(
        "../../../../resources/skills/workflow/references/methods/formatRules/minimaxH3.md"
    );
    let omni = include_str!(
        "../../../../resources/skills/workflow/references/methods/formatRules/geminiOmni.md"
    );
    let first_frame_line = minimax
        .lines()
        .find_map(|line| line.strip_prefix("- First frame: `")?.strip_suffix('`'))
        .expect("first-frame line");
    for (model, inputs, prompt, slots, expected) in [
        (
            "minimax-h3",
            "",
            format_example(minimax),
            3,
            "<Subject 2> is the man in <Picture 2>, with short black hair",
        ),
        (
            "minimax-h3",
            r#"<inputs><ref role="first-frame" target="platform/default" /></inputs>"#,
            format!("{first_frame_line}\n\nintegrated_multimodal_description: [Shot 1] Rain."),
            1,
            "<Picture 1> (from [Shot 1]) is fully referenced.\n\nintegrated_multimodal",
        ),
        (
            "gemini-omni",
            "",
            format_example(omni),
            3,
            "The second shows the man with short black hair",
        ),
    ] {
        let temp = tempfile::tempdir().expect("temp");
        let facts = Arc::new(FakeFacts::new());
        let provider = Arc::new(FakeProvider::video(
            "fake",
            model,
            ModelParameterSchema::new("fake", model, "fake", providers::MediaType::Video)
                .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 9))
                .with_input_role(InputRoleSpec::new(ReferenceRole::FirstFrame, 1)),
        ));
        let ports = PlatformPorts::default()
            .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
            .with_semantic_media_provider(provider);
        let (mut app, handle) = start_with_ports(&temp, ports).await;
        create_project(&handle, &temp, "fake", model).await;
        let escaped = prompt.replace('&', "&amp;").replace('<', "&lt;");
        let mut files = vec![(
            "canvases/main/nodes/example.xml".to_owned(),
            format!(
                r#"<video-gen id="example" name="Example">
  <params provider="fake" model="{model}" />
  {inputs}
  <prompt>{escaped}</prompt>
</video-gen>
"#
            ),
        )];
        for (id, kind) in [
            ("linxiao", "character"),
            ("zhou", "character"),
            ("platform", "location"),
        ] {
            facts.insert(&format!("{id}.png"), image_facts(16));
            files.push((
                format!("media/imports/{id}.png"),
                "0123456789abcdef".to_owned(),
            ));
            files.push((
                format!("entities/{id}.xml"),
                format!(
                    r#"<entity id="{id}" kind="{kind}" name="{id}">
  <variant id="default" name="Default">
    <desc>Library description.</desc>
    <media id="front" src="media/imports/{id}.png" />
  </variant>
</entity>
"#
                ),
            ));
        }
        for (path, content) in files {
            handle
                .write_project_file(&ParsedPath::parse(&path).expect("path"), &content, None)
                .await
                .expect("write project file");
        }
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let preview = handle
            .preview_compilation(node_key("example"))
            .expect("preview handle")
            .result()
            .await
            .expect("preview");
        let app::CompileResult::Ready(plan) = preview else {
            panic!("the {model} example should compile");
        };
        let compiled = app::compiled_prompt(&plan);
        assert_eq!(plan.slots().len(), slots);
        assert!(compiled.text().contains(expected), "{}", compiled.text());
        assert_eq!(compiled.text().lines().last(), prompt.lines().last());
        assert!(!compiled.text().contains("Library description"));
        app.shutdown().await.expect("shutdown");
    }
}

const PLAIN_H3_PROMPT: &str = "integrated_multimodal_description: [Shot 1] Rain.\n\noverall_soundscape: Rain.\n\nnon_diegetic_music: N/A";

fn self_hosted_h3_policy() -> PromptPolicy {
    PromptPolicy::new(
        VideoPromptFormat::MinimaxH3,
        PromptLanguage::English,
        ReferenceExpansion::EnglishAnchor,
        ServerRewrite::None,
    )
}

fn policy_findings(diagnostics: &[app::Diagnostic]) -> Vec<(&'static str, bool)> {
    diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code().as_str().starts_with("project_model.prompt."))
        .map(|diagnostic| (diagnostic.code().as_str(), diagnostic.has_error()))
        .collect()
}

#[tokio::test]
async fn saved_video_prompts_are_checked_against_the_declared_policy_before_generation() {
    let checked = " checks=\"1\"";
    let kept = " checks=\"1\" keep-language-for=\"fake/night-shift\"";
    let kept_elsewhere = " checks=\"1\" keep-language-for=\"fake/day-shift\"";
    let chinese = PLAIN_H3_PROMPT.replace("[Shot 1] Rain.", "[Shot 1] 雨夜。");
    let dialogue = PLAIN_H3_PROMPT.replace(
        "[Shot 1] Rain.",
        "[Shot 1] She says, &lt;d>[Chinese] 走吧。&lt;/d> under a sign reading “出口”.",
    );
    let quoted_dialogue = PLAIN_H3_PROMPT.replace(
        "[Shot 1] Rain.",
        "[Shot 1] The woman (S1) says in a low voice, “走吧。”",
    );
    let long = PLAIN_H3_PROMPT.replace("[Shot 1] Rain.", &format!("[Shot 1] {}", "a".repeat(4_000)));
    let bare = PLAIN_H3_PROMPT.replace("[Shot 1] Rain.", "[Shot 1] @{linxiao} waits.");
    type Case = (&'static str, bool, &'static str, String, bool, Vec<(&'static str, bool)>);
    let cases: Vec<Case> = vec![
        ("plain", true, checked, PLAIN_H3_PROMPT.to_owned(), true, vec![]),
        ("dialogue", true, checked, dialogue, true, vec![]),
        (
            "draft",
            true,
            checked,
            "Rain falls.".to_owned(),
            false,
            vec![("project_model.prompt.key_order", true)],
        ),
        (
            "legacy",
            true,
            "",
            "Rain falls.".to_owned(),
            true,
            vec![("project_model.prompt.key_order", false)],
        ),
        (
            "legacy-chinese",
            true,
            "",
            chinese.clone(),
            true,
            vec![("project_model.prompt.language", false)],
        ),
        (
            "chinese",
            true,
            checked,
            chinese.clone(),
            false,
            vec![("project_model.prompt.language", true)],
        ),
        (
            "quoted-dialogue",
            true,
            checked,
            quoted_dialogue,
            false,
            vec![("project_model.prompt.markup", true)],
        ),
        (
            "kept",
            true,
            kept,
            chinese.clone(),
            true,
            vec![("project_model.prompt.language", false)],
        ),
        (
            "other-model",
            true,
            kept_elsewhere,
            chinese.clone(),
            false,
            vec![("project_model.prompt.language", true)],
        ),
        ("long", true, checked, long.clone(), true, vec![]),
        (
            "long-on-colab",
            true,
            "",
            long,
            false,
            vec![("project_model.prompt.too_long", true)],
        ),
        (
            "asset-fallback",
            true,
            kept,
            bare,
            false,
            vec![("project_model.prompt.asset_language", true)],
        ),
        ("undeclared", false, checked, chinese, true, vec![]),
    ];
    for (name, declared, attributes, prompt, is_ready, expected) in cases {
        let temp = tempfile::tempdir().expect("temp");
        let provider = if name == "long-on-colab" {
            "colab"
        } else {
            "fake"
        };
        let mut schema =
            ModelParameterSchema::new(provider, "night-shift", "fake", providers::MediaType::Video);
        if declared {
            schema = schema.with_prompt_policy(self_hosted_h3_policy());
        }
        let ports = PlatformPorts::default()
            .with_semantic_media_facts(Arc::new(FakeFacts::new()) as Arc<dyn MediaFactsBackend>)
            .with_semantic_media_provider(Arc::new(FakeProvider::video(
                provider,
                "night-shift",
                schema,
            )));
        let (mut app, handle) = start_with_ports(&temp, ports).await;
        create_project(&handle, &temp, provider, "night-shift").await;
        for (path, content) in [
            (
                "entities/linxiao.xml",
                "<entity id=\"linxiao\" kind=\"character\" name=\"Lin\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>黑发微乱。</desc>\n  </variant>\n</entity>\n".to_owned(),
            ),
            (
                "canvases/main/nodes/clip.xml",
                format!(
                    "<video-gen id=\"clip\" name=\"Clip\">\n  <params provider=\"{provider}\" model=\"night-shift\" />\n  <prompt{attributes}>{prompt}</prompt>\n</video-gen>\n"
                ),
            ),
        ] {
            handle
                .write_project_file(&ParsedPath::parse(path).expect("path"), &content, None)
                .await
                .expect("write project file");
        }
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        let scope = handle.capture_semantic_run_scope().expect("scope");
        let prepared = handle
            .prepare_semantic_generation(&scope, &node_key("clip"), &CancellationToken::new())
            .await
            .expect("prepare");
        let found = match prepared {
            PreparedSemanticGeneration::Ready(request) => {
                assert!(is_ready, "{name} should be blocked");
                let price = request.price_request().expect("price request");
                assert!(
                    ["checks", "keep-language-for"]
                        .iter()
                        .all(|name| !price.parameters.contains_key(*name)),
                    "{name}: {:?}",
                    price.parameters
                );
                let preview = handle
                    .preview_compilation(node_key("clip"))
                    .expect("preview handle")
                    .result()
                    .await
                    .expect("preview");
                let app::CompileResult::Ready(plan) = preview else {
                    panic!("{name} preview should be ready");
                };
                policy_findings(plan.diagnostics())
            }
            PreparedSemanticGeneration::Invalid(diagnostics) => {
                assert!(!is_ready, "{name} should run: {diagnostics:?}");
                policy_findings(&diagnostics)
            }
            _ => panic!("unexpected prepared generation"),
        };
        assert_eq!(found, expected, "{name}");
        app.shutdown().await.expect("shutdown");
    }
}

#[tokio::test]
async fn preview_compilation_binds_pending_upstream_and_execution_rejects_it() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    facts.insert("pic.png", image_facts(16));
    let provider = Arc::new(FakeProvider::image(
        "fake",
        "image-model",
        image_schema("fake", "image-model"),
    ));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (_, _) = create_project(&handle, &temp, "fake", "image-model").await;
    let follow = r#"<image-gen id="follow" name="Follow">
  <params provider="fake" model="image-model" quality="high" />
  <prompt>与阳墓村时期@{hero}是同一个人。</prompt>
</image-gen>
"#;
    handle
        .write_project_file(
            &ParsedPath::parse("canvases/main/nodes/follow.xml").expect("node path"),
            follow,
            None,
        )
        .await
        .expect("write node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let node = node_key("follow");
    let preview = handle
        .preview_compilation(node.clone())
        .expect("preview handle")
        .result()
        .await
        .expect("preview");
    let plan = match preview {
        app::CompileResult::Ready(plan) => plan,
        app::CompileResult::Invalid(diagnostics) => {
            panic!("preview should be ready: {diagnostics:?}")
        }
        app::CompileResult::Pending(_) => panic!("preview should be ready"),
        _ => panic!("preview should be ready"),
    };
    assert!(plan.diagnostics().iter().any(|diagnostic| {
        diagnostic.code().as_str() == "upstream_output_pending"
            && diagnostic.severity().as_str() == "warning"
    }));
    assert!(plan.slots().iter().any(|slot| {
        slot.source().pending_upstream().is_some_and(|(node, name)| {
            node.as_str() == "hero" && name == "Hero"
        })
    }));
    let scope = handle.capture_semantic_run_scope().expect("scope");
    let cancel = CancellationToken::new();
    let prepared = handle
        .prepare_semantic_generation(&scope, &node, &cancel)
        .await
        .expect("prepare");
    match prepared {
        PreparedSemanticGeneration::Invalid(diagnostics) => assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.code().as_str() == "upstream_output_pending"
                    && diagnostic.severity().as_str() == "error"
            })
        ),
        PreparedSemanticGeneration::Ready(_) => {
            panic!("execution must not ignore a pending upstream output")
        }
        _ => panic!("unexpected prepared generation"),
    }
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn bad_defaults_and_undeclared_schemas_are_rejected() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    facts.insert("pic.png", image_facts(16));
    let mut schema = image_schema("bad", "image-model");
    schema = schema.with_parameter(
        ParameterSpec::new(
            "quality",
            ParameterValueType::Enumeration {
                values: vec![Value::String("high".to_owned())],
            },
        )
        .with_default(Value::String("missing".to_owned())),
    );
    let provider = Arc::new(FakeProvider::image("bad", "image-model", schema));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, _) = create_project(&handle, &temp, "bad", "image-model").await;
    let scope = handle.capture_semantic_run_scope().expect("scope");
    let cancel = CancellationToken::new();
    match handle
        .prepare_semantic_generation(&scope, &node, &cancel)
        .await
        .expect("prepare")
    {
        PreparedSemanticGeneration::Invalid(diagnostics) => assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code().as_str() == "invalid_schema")
        ),
        PreparedSemanticGeneration::Ready(_) => panic!("invalid schema reached a request"),
        _ => panic!("invalid schema reached a request"),
    }
    app.shutdown().await.expect("shutdown");

    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    facts.insert("pic.png", image_facts(16));
    let provider = Arc::new(FakeProvider::undeclared("unknown", "image-model"));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, _) = create_project(&handle, &temp, "unknown", "image-model").await;
    let scope = handle.capture_semantic_run_scope().expect("scope");
    match handle
        .prepare_semantic_generation(&scope, &node, &cancel)
        .await
        .expect("prepare")
    {
        PreparedSemanticGeneration::Invalid(diagnostics) => assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code().as_str() == "model_unavailable")
        ),
        PreparedSemanticGeneration::Ready(_) => panic!("undeclared schema reached a request"),
        _ => panic!("undeclared schema reached a request"),
    }
    app.shutdown().await.expect("shutdown");
}

fn stale(error: AppError) -> bool {
    error.code().as_str() == "project_model.stale_plan"
}

#[tokio::test]
async fn fact_results_are_fenced_by_revision_and_watcher_generation() {
    let temp = tempfile::tempdir().expect("temp");
    let (facts, started) = FakeFacts::blocking();
    let facts = Arc::new(facts);
    facts.insert("pic.png", image_facts(16));
    let provider = Arc::new(FakeProvider::image(
        "fake",
        "image-model",
        image_schema("fake", "image-model"),
    ));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, media_path) = create_project(&handle, &temp, "fake", "image-model").await;
    let scope = handle.capture_semantic_run_scope().expect("scope");
    let cancel = CancellationToken::new();
    let prepare_handle = handle.clone();
    let prepare_scope = scope.clone();
    let prepare_node = node.clone();
    let prepare_cancel = cancel.clone();
    let preparing = tokio::spawn(async move {
        prepare_handle
            .prepare_semantic_generation(&prepare_scope, &prepare_node, &prepare_cancel)
            .await
    });
    started.notified().await;
    std::fs::write(&media_path, "fedcba9876543210").expect("replace media");
    facts.release();
    let stale_result = preparing.await.expect("prepare task");
    match stale_result {
        Ok(PreparedSemanticGeneration::Ready(_)) => panic!("stale facts reached a ready plan"),
        Ok(PreparedSemanticGeneration::Invalid(diagnostics)) => {
            panic!("stale facts reached diagnostics: {diagnostics:?}")
        }
        Ok(_) => panic!("stale facts reached an unexpected result"),
        Err(error) => assert!(stale(error)),
    }
    let prepared = handle
        .prepare_semantic_generation(&scope, &node, &cancel)
        .await
        .expect("prepare");
    let ready = ready(prepared);
    std::fs::write(&media_path, "abcdef0123456789").expect("replace media again");
    let result = handle
        .materialize_semantic_request(&scope, &ready, &cancel)
        .await;
    match result {
        Ok(_) => panic!("changed digest reached submission"),
        Err(error) => assert!(stale(error)),
    }
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn interval_markers_materialize_video_clips_through_the_clip_port() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    facts.insert("source-1.mp4", video_facts());
    let provider = Arc::new(FakeProvider::video(
        "fake",
        "video-model",
        video_schema("fake", "video-model"),
    ));
    let clips = Arc::new(FakeClipMaterializer::new());
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider)
        .with_semantic_clip_materializer(Arc::clone(&clips) as Arc<dyn ClipMaterializer>);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let (node, media_path) = create_video_project(&handle, &temp, "fake", "video-model").await;
    let media_path = std::fs::canonicalize(&media_path).expect("canonical media path");
    let clip_bytes = b"materialized-clip".to_vec();
    clips.set_result(
        media_path,
        MaterializedClip::new(
            clip_bytes.clone(),
            "video/mp4",
            Duration::from_secs(1),
            Duration::from_secs(2),
            2,
        )
        .expect("materialized clip"),
    );
    let scope = handle.capture_semantic_run_scope().expect("scope");
    let cancel = CancellationToken::new();
    let prepared = handle
        .prepare_semantic_generation(&scope, &node, &cancel)
        .await
        .expect("prepare");
    let ready = ready(prepared);
    let price = ready.price_request().expect("price request");
    let request = handle
        .materialize_semantic_request(&scope, &ready, &cancel)
        .await
        .expect("materialize");
    let MediaRequest::Video(video) = &request.request else {
        panic!("expected a video request");
    };
    assert_eq!(video.videos.len(), 1);
    match &video.videos[0].source {
        MediaInputSource::Bytes(bytes) => assert_eq!(bytes, &clip_bytes),
        _ => panic!("expected materialized clip bytes"),
    }
    let requests = clips.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].range().start(), Duration::from_secs(1));
    assert_eq!(requests[0].range().end(), Duration::from_secs(2));
    assert_eq!(requests[0].clip_start(), Duration::from_secs(1));
    assert_eq!(requests[0].clip_end(), Duration::from_secs(2));
    assert_eq!(price.kind, Some(providers::MediaType::Video));
    let references = price
        .references
        .get("reference-video")
        .expect("video price reference");
    assert_eq!(references.len(), 1);
    assert_eq!(references[0].duration, Some(2.0));
    assert_eq!(references[0].frame_rate, Some(2.0));
    assert_eq!(facts.probe_count("source-1.mp4"), 2);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn media_requests_without_a_prompt_are_refused() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(FakeProvider::image(
        "fake",
        "image-model",
        image_schema("fake", "image-model"),
    ));
    let ports = PlatformPorts::default().with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    create_project(&handle, &temp, "fake", "image-model").await;
    handle
        .write_project_file(
            &ParsedPath::parse("canvases/main/nodes/blank.xml").expect("node path"),
            r#"<image-gen id="blank" name="Blank">
  <params provider="fake" model="image-model" quality="high" />
  <prompt />
</image-gen>
"#,
            None,
        )
        .await
        .expect("write node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let scope = handle.capture_semantic_run_scope().expect("scope");
    let cancel = CancellationToken::new();
    let prepared = handle
        .prepare_semantic_generation(&scope, &node_key("blank"), &cancel)
        .await
        .expect("prepare");
    let error = handle
        .materialize_semantic_request(&scope, &ready(prepared), &cancel)
        .await
        .expect_err("an empty prompt must not be sent");
    assert_eq!(error.code().as_str(), "providers.parameter_missing");
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn video_frames_stay_full_size() {
    let temp = tempfile::tempdir().expect("temp");
    let facts = Arc::new(FakeFacts::new());
    facts.insert("source-1.mp4", video_facts());
    let provider = Arc::new(FakeProvider::video(
        "fake",
        "video-model",
        video_schema("fake", "video-model")
            .with_input_role(InputRoleSpec::new(ReferenceRole::FirstFrame, 1)),
    ));
    let ports = PlatformPorts::default()
        .with_semantic_media_facts(Arc::clone(&facts) as Arc<dyn MediaFactsBackend>)
        .with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    create_video_project(&handle, &temp, "fake", "video-model").await;
    handle
        .write_project_file(
            &ParsedPath::parse("canvases/main/nodes/next.xml").expect("node path"),
            r#"<video-gen id="next" name="Next">
  <params provider="fake" model="video-model" />
  <inputs>
    <ref role="first-frame" target="source#last" />
  </inputs>
  <prompt>Continue the shot.</prompt>
</video-gen>
"#,
            None,
        )
        .await
        .expect("write node");
    handle
        .refresh_semantic_snapshot()
        .await
        .expect("refresh snapshot");
    let scope = handle.capture_semantic_run_scope().expect("scope");
    let cancel = CancellationToken::new();
    let prepared = handle
        .prepare_semantic_generation(&scope, &node_key("next"), &cancel)
        .await
        .expect("prepare");
    handle
        .materialize_semantic_request(&scope, &ready(prepared), &cancel)
        .await
        .expect("materialize");
    let sizes = facts
        .frames
        .frame_requests()
        .iter()
        .map(|request| request.max_size())
        .collect::<Vec<_>>();
    assert_eq!(sizes, [PixelSize(4096, 4096)]);
    app.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn audio_requests_carry_the_node_mode() {
    let temp = tempfile::tempdir().expect("temp");
    let provider = Arc::new(FakeProvider::audio(
        "fake",
        "audio-model",
        audio_schema("fake", "audio-model"),
    ));
    let ports = PlatformPorts::default().with_semantic_media_provider(provider);
    let (mut app, handle) = start_with_ports(&temp, ports).await;
    let node = create_audio_project(&handle, &temp, "fake", "audio-model").await;
    let scope = handle.capture_semantic_run_scope().expect("scope");
    let cancel = CancellationToken::new();
    let prepared = handle
        .prepare_semantic_generation(&scope, &node, &cancel)
        .await
        .expect("prepare");
    let ready = ready(prepared);
    let price = ready.price_request().expect("price request");
    assert_eq!(
        price.parameters.get("mode").and_then(Value::as_str),
        Some("tts")
    );
    let request = handle
        .materialize_semantic_request(&scope, &ready, &cancel)
        .await
        .expect("materialize");
    let MediaRequest::Audio(audio) = &request.request else {
        panic!("expected an audio request");
    };
    assert_eq!(audio.text.as_deref(), Some("Speak this."));
    assert_eq!(audio.prompt, None);
    assert_eq!(
        audio.selection.other.get("mode").and_then(Value::as_str),
        Some("tts")
    );
    app.shutdown().await.expect("shutdown");
}
