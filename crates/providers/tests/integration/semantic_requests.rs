use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures::StreamExt;
use futures::future::BoxFuture;
use logging::Secret;
use providers::*;
use serde_json::{Map, Value, json};
use types::{CancellationToken, TaskEvent, TaskId};
use url::Url;

const VIDEO_MODEL: &str = "doubao-seedance-2-5-260628";
const IMAGE_MODEL: &str = "doubao-seedream-5-5-261028";
const PROVIDER_ID: &str = "volcengine";

struct Sink;

impl TaskCheckpointSink for Sink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        _checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        Box::pin(async { Ok(()) })
    }
}

struct DeclaredPlugin {
    descriptor: ProviderDescriptor,
    calls: Arc<AtomicUsize>,
}

impl MediaProviderPlugin for DeclaredPlugin {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn adapter_identity(&self) -> &str {
        "declared-1"
    }

    fn generate(
        &self,
        _request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(MediaSubmission::Complete(Vec::new())) })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async { Ok(MediaPoll::Pending(None)) })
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
        Box::pin(async { Err(ProviderError::unsupported("no balance")) })
    }
}

fn builtin_registry() -> ProviderRegistry {
    let mut registry = ProviderRegistry::new();
    registry
        .register_builtin(
            MediaProviderConfig::new(PROVIDER_ID, "revision-1"),
            Secret::new("key".to_owned()),
        )
        .unwrap();
    registry
}

fn plugin_registry(calls: Arc<AtomicUsize>) -> ProviderRegistry {
    let mut descriptor = ProviderDescriptor::new("declared", "Declared", "1");
    descriptor.models = vec![ProviderModel::new(
        "declared-image",
        "Declared Image",
        ProviderModelType::Image,
    )];
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(
            MediaProviderConfig::new("declared", "revision-1"),
            Arc::new(DeclaredPlugin { descriptor, calls }),
        )
        .unwrap();
    registry
}

fn overrides(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn image(name: &str) -> MediaInput {
    MediaInput::url(
        "image/png",
        Url::parse(&format!("https://example.invalid/{name}.png")).unwrap(),
    )
}

fn video(name: &str) -> MediaInput {
    MediaInput::url(
        "video/mp4",
        Url::parse(&format!("https://example.invalid/{name}.mp4")).unwrap(),
    )
}

fn audio(name: &str) -> MediaInput {
    MediaInput::url(
        "audio/wav",
        Url::parse(&format!("https://example.invalid/{name}.wav")).unwrap(),
    )
}

fn diagnostic_codes(failure: &RenderFailure) -> Vec<&'static str> {
    failure
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect()
}

#[test]
fn model_defaults_yield_to_creative_values_then_to_override_values() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();
    let creative = CreativeValues::new()
        .with_aspect_ratio("16:9")
        .with_resolution("1080p")
        .with_frames_per_second(24);

    let inherited = schema.resolve(&creative, &Map::new());
    assert!(inherited.diagnostics.is_empty());
    assert_eq!(inherited.values.get("aspect-ratio"), Some(&json!("16:9")));
    assert_eq!(inherited.values.get("resolution"), Some(&json!("1080p")));
    assert_eq!(inherited.values.get("generate-audio"), Some(&json!(true)));
    assert_eq!(inherited.values.get("watermark"), Some(&json!(false)));
    assert_eq!(inherited.values.get("fps"), Some(&json!(24)));
    assert!(!inherited.values.contains_key("duration"));

    let overridden = schema.resolve(
        &creative,
        &overrides(json!({
            "resolution": "720p",
            "aspect-ratio": "9:16",
            "generate-audio": "false",
            "duration": "5",
        })),
    );
    assert!(overridden.diagnostics.is_empty());
    assert_eq!(overridden.values.get("resolution"), Some(&json!("720p")));
    assert_eq!(overridden.values.get("aspect-ratio"), Some(&json!("9:16")));
    assert_eq!(overridden.values.get("generate-audio"), Some(&json!(false)));
    assert_eq!(overridden.values.get("duration"), Some(&json!(5)));
}

#[test]
fn image_resolution_tier_maps_to_the_model_size_scale() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, IMAGE_MODEL).unwrap();

    for (creative, tier) in [
        ("480p", "1K"),
        ("720p", "1K"),
        ("900p", "1K"),
        ("1080p", "1.5K"),
        ("1200p", "1.5K"),
        ("1440p", "2K"),
        ("2048p", "2K"),
    ] {
        let resolved = schema.resolve(
            &CreativeValues::new().with_resolution(creative),
            &Map::new(),
        );
        assert!(
            resolved.diagnostics.is_empty(),
            "{creative} should map to a model size"
        );
        assert_eq!(resolved.values.get("resolution"), Some(&json!(tier)));
    }

    let creative = CreativeValues::new()
        .with_aspect_ratio("16:9")
        .with_resolution("1080p");
    let resolved = schema.resolve(&creative, &Map::new());
    assert!(resolved.diagnostics.is_empty());
    assert_eq!(resolved.values.get("resolution"), Some(&json!("1.5K")));
    assert_eq!(resolved.values.get("aspect-ratio"), Some(&json!("16:9")));
    assert_eq!(resolved.values.get("output-format"), Some(&json!("png")));
    assert_eq!(resolved.values.get("image-count"), Some(&json!(1)));

    let too_large = schema.resolve(&CreativeValues::new().with_resolution("2160p"), &Map::new());
    assert_eq!(too_large.diagnostics.len(), 1);
    let diagnostic = &too_large.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::InvalidValue);
    assert_eq!(diagnostic.parameter, "resolution");
    assert_eq!(diagnostic.location, "creative_defaults.resolution");
    assert_eq!(diagnostic.value.as_deref(), Some("2160p"));
    assert!(!diagnostic.allowed_values.is_empty());
}

#[test]
fn an_unrepresentable_creative_default_is_located_at_the_manifest_key() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, IMAGE_MODEL).unwrap();
    let creative = CreativeValues::new().with_resolution("4k");

    let resolved = schema.resolve(&creative, &Map::new());
    assert_eq!(resolved.diagnostics.len(), 1);
    let diagnostic = &resolved.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::InvalidValue);
    assert_eq!(diagnostic.parameter, "resolution");
    assert_eq!(diagnostic.location, "creative_defaults.resolution");
    assert_eq!(diagnostic.value.as_deref(), Some("4k"));
    assert_eq!(
        diagnostic.allowed_values,
        vec!["1K".to_owned(), "1.5K".to_owned(), "2K".to_owned()]
    );
    assert!(!resolved.values.contains_key("resolution"));

    let overridden = schema.resolve(&creative, &overrides(json!({ "resolution": "2K" })));
    assert!(overridden.diagnostics.is_empty());
    assert_eq!(overridden.values.get("resolution"), Some(&json!("2K")));
}

#[test]
fn unknown_and_invalid_overrides_are_located_at_the_node_parameter() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();

    let unknown = schema.resolve(&CreativeValues::new(), &overrides(json!({ "steps": 4 })));
    assert_eq!(unknown.diagnostics.len(), 1);
    let diagnostic = &unknown.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::UnknownParameter);
    assert_eq!(diagnostic.parameter, "steps");
    assert_eq!(diagnostic.location, "params.steps");
    assert_eq!(diagnostic.value.as_deref(), Some("4"));

    let invalid = schema.resolve(
        &CreativeValues::new(),
        &overrides(json!({ "resolution": "8k" })),
    );
    assert_eq!(invalid.diagnostics.len(), 1);
    let diagnostic = &invalid.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::InvalidValue);
    assert_eq!(diagnostic.parameter, "resolution");
    assert_eq!(diagnostic.location, "params.resolution");
    assert_eq!(diagnostic.value.as_deref(), Some("8k"));
    assert_eq!(
        diagnostic.allowed_values,
        vec![
            "480p".to_owned(),
            "720p".to_owned(),
            "1080p".to_owned(),
            "4k".to_owned()
        ]
    );
}

#[test]
fn schema_diagnostics_carry_labels_ranges_and_bounded_values() {
    let schema = ModelParameterSchema::new("test", "model", "family", MediaType::Image)
        .with_parameter(
            ParameterSpec::new(
                "steps",
                ParameterValueType::Integer {
                    minimum: Some(1),
                    maximum: Some(10),
                },
            )
            .with_label("Steps"),
        )
        .with_parameter(
            ParameterSpec::new(
                "note",
                ParameterValueType::Text {
                    maximum_characters: Some(3),
                },
            )
            .with_label("Note"),
        );
    let resolved = schema.resolve(
        &CreativeValues::new(),
        &overrides(json!({ "steps": 99, "note": "x".repeat(400) })),
    );
    let steps = resolved
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.parameter == "steps")
        .expect("steps diagnostic");
    assert_eq!(steps.label.as_deref(), Some("Steps"));
    assert_eq!(steps.value.as_deref(), Some("99"));
    assert_eq!(steps.minimum.as_deref(), Some("1"));
    assert_eq!(steps.maximum.as_deref(), Some("10"));
    assert_eq!(steps.expected_text().as_deref(), Some("1–10"));
    let note = resolved
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.parameter == "note")
        .expect("note diagnostic");
    assert_eq!(note.label.as_deref(), Some("Note"));
    assert_eq!(note.expected_text().as_deref(), Some("≤3"));
    assert!(
        note.value
            .as_deref()
            .is_some_and(|value| value.chars().count() <= 128)
    );
}

#[test]
fn a_required_parameter_must_be_supplied_by_some_layer() {
    let schema = ModelParameterSchema::new("test", "model", "family", MediaType::Image)
        .with_parameter(
            ParameterSpec::new(
                "steps",
                ParameterValueType::Integer {
                    minimum: Some(1),
                    maximum: Some(100),
                },
            )
            .with_required(),
        );
    let missing = schema.resolve(&CreativeValues::new(), &Map::new());
    assert_eq!(missing.diagnostics.len(), 1);
    let diagnostic = &missing.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::MissingParameter);
    assert_eq!(diagnostic.parameter, "steps");
    assert_eq!(diagnostic.location, "params.steps");
    assert_eq!(diagnostic.value, None);
    assert_eq!(diagnostic.minimum.as_deref(), Some("1"));
    assert_eq!(diagnostic.maximum.as_deref(), Some("100"));
    let supplied = schema.resolve(&CreativeValues::new(), &overrides(json!({ "steps": 20 })));
    assert!(supplied.diagnostics.is_empty());
    assert_eq!(supplied.values.get("steps"), Some(&json!(20)));
}

#[test]
fn an_invalid_declared_default_is_diagnosed_instead_of_used() {
    let schema = ModelParameterSchema::new("test", "model", "family", MediaType::Video)
        .with_parameter(
            ParameterSpec::new(
                "duration",
                ParameterValueType::Integer {
                    minimum: Some(1),
                    maximum: Some(10),
                },
            )
            .with_default(Value::from(99)),
        )
        .with_parameter(
            ParameterSpec::new(
                "seed",
                ParameterValueType::Integer {
                    minimum: Some(0),
                    maximum: Some(10),
                },
            )
            .with_default(Value::from(5)),
        );

    let resolved = schema.resolve(&CreativeValues::new(), &Map::new());
    assert_eq!(resolved.diagnostics.len(), 1);
    let diagnostic = &resolved.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::InvalidDefault);
    assert_eq!(diagnostic.parameter, "duration");
    assert_eq!(diagnostic.location, "schema.default.duration");
    assert_eq!(diagnostic.value.as_deref(), Some("99"));
    assert_eq!(diagnostic.minimum.as_deref(), Some("1"));
    assert_eq!(diagnostic.maximum.as_deref(), Some("10"));
    assert!(!resolved.values.contains_key("duration"));
    assert_eq!(resolved.values.get("seed"), Some(&json!(5)));
}

#[test]
fn a_required_slot_must_be_bound() {
    let schema = ModelParameterSchema::new("test", "model", "family", MediaType::Video)
        .with_input_role(InputRoleSpec::single(ReferenceRole::FirstFrame).with_minimum(1));
    let failure = render_generation(
        &schema,
        MediaSelection::new("test", "model"),
        NeutralRequest::new().with_part(PromptPart::text("move")),
    )
    .unwrap_err();
    assert_eq!(diagnostic_codes(&failure), vec!["providers.slot_count"]);
}

#[test]
fn image_fragments_render_prompt_media_and_parameters() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, IMAGE_MODEL).unwrap();
    let neutral = NeutralRequest::new()
        .with_part(PromptPart::text("ink painting, "))
        .with_part(PromptPart::media(
            ReferenceRole::ReferenceImage,
            image("reference"),
        ))
        .with_part(PromptPart::text(" at dusk"))
        .with_creative(
            CreativeValues::new()
                .with_aspect_ratio("16:9")
                .with_resolution("1080p"),
        )
        .with_override("output-format", json!("jpeg"));

    let rendered = render_generation(
        &schema,
        MediaSelection::new(PROVIDER_ID, IMAGE_MODEL),
        neutral,
    )
    .unwrap();
    assert_eq!(rendered.parameters.get("resolution"), Some(&json!("1.5K")));
    let MediaRequest::Image(request) = rendered.request else {
        panic!("expected an image request");
    };
    assert_eq!(request.prompt, "ink painting,  at dusk");
    assert_eq!(request.images.len(), 1);
    assert_eq!(request.ratio.as_deref(), Some("16:9"));
    assert_eq!(request.size.as_deref(), Some("1.5K"));
    assert_eq!(request.output_format.as_deref(), Some("jpeg"));
    assert_eq!(request.n, Some(1));
    assert_eq!(request.negative_prompt, None);
}

#[test]
fn video_fragments_render_reference_slots_in_encounter_order() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();
    let neutral = NeutralRequest::new()
        .with_part(PromptPart::text("turn toward the window "))
        .with_part(PromptPart::media(
            ReferenceRole::ReferenceVideo,
            video("motion"),
        ))
        .with_part(PromptPart::media(
            ReferenceRole::ReferenceImage,
            image("face"),
        ))
        .with_part(PromptPart::media(
            ReferenceRole::AudioReference,
            audio("voice"),
        ))
        .with_part(PromptPart::text(" then stop"))
        .with_creative(
            CreativeValues::new()
                .with_aspect_ratio("16:9")
                .with_resolution("1080p"),
        )
        .with_override("duration", json!(5));

    let rendered = render_generation(
        &schema,
        MediaSelection::new(PROVIDER_ID, VIDEO_MODEL),
        neutral,
    )
    .unwrap();
    let MediaRequest::Video(request) = rendered.request else {
        panic!("expected a video request");
    };
    assert_eq!(request.prompt, "turn toward the window  then stop");
    assert_eq!(request.images.len(), 1);
    assert_eq!(request.videos.len(), 1);
    assert_eq!(request.audios.len(), 1);
    assert_eq!(request.duration, Some(5.0));
    assert_eq!(request.ratio.as_deref(), Some("16:9"));
    assert_eq!(request.resolution.as_deref(), Some("1080p"));
    assert_eq!(
        request.reference_order,
        vec![
            ReferenceSlot::Media {
                media_type: MediaType::Video,
                index: 0,
            },
            ReferenceSlot::Media {
                media_type: MediaType::Image,
                index: 0,
            },
            ReferenceSlot::Media {
                media_type: MediaType::Audio,
                index: 0,
            },
        ]
    );
    assert_eq!(
        request.mode,
        Some(VideoMode::References(vec![
            ReferenceMode::new(MediaType::Image, 1),
            ReferenceMode::new(MediaType::Video, 1),
            ReferenceMode::new(MediaType::Audio, 1),
        ]))
    );
}

#[test]
fn video_fragments_render_first_and_last_frame_slots() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();
    let neutral = NeutralRequest::new()
        .with_part(PromptPart::text("morph between the frames"))
        .with_part(PromptPart::media(ReferenceRole::FirstFrame, image("first")))
        .with_part(PromptPart::media(ReferenceRole::LastFrame, image("last")))
        .with_creative(CreativeValues::new().with_aspect_ratio("16:9"));

    let rendered = render_generation(
        &schema,
        MediaSelection::new(PROVIDER_ID, VIDEO_MODEL),
        neutral,
    )
    .unwrap();
    let MediaRequest::Video(request) = rendered.request else {
        panic!("expected a video request");
    };
    assert!(request.first_frame.is_some());
    assert!(request.last_frame.is_some());
    assert!(request.images.is_empty());
    assert_eq!(request.ratio, None);
    assert_eq!(
        request.reference_order,
        vec![ReferenceSlot::FirstFrame, ReferenceSlot::LastFrame]
    );
    assert_eq!(request.mode, None);
}

#[test]
fn video_role_slots_carry_style_and_lip_sync_roles() {
    let schema = ModelParameterSchema::new("test", "model", "family", MediaType::Video)
        .with_input_role(InputRoleSpec::new(ReferenceRole::StyleReference, 2))
        .with_input_role(InputRoleSpec::new(ReferenceRole::LipSyncAudio, 1));
    let rendered = render_generation(
        &schema,
        MediaSelection::new("test", "model"),
        NeutralRequest::new()
            .with_part(PromptPart::text("speak in this style"))
            .with_part(PromptPart::media(
                ReferenceRole::StyleReference,
                image("style"),
            ))
            .with_part(PromptPart::media(
                ReferenceRole::LipSyncAudio,
                audio("voice"),
            )),
    )
    .unwrap();
    let MediaRequest::Video(request) = rendered.request else {
        panic!("expected a video request");
    };
    assert_eq!(
        request.reference_order,
        vec![
            ReferenceSlot::Role {
                role: ReferenceRole::StyleReference,
                media_type: MediaType::Image,
                index: 0,
            },
            ReferenceSlot::Role {
                role: ReferenceRole::LipSyncAudio,
                media_type: MediaType::Audio,
                index: 0,
            },
        ]
    );
}

#[test]
fn slot_roles_media_types_and_counts_are_validated_against_the_model() {
    let registry = builtin_registry();
    let image_schema = registry.model_schema(PROVIDER_ID, IMAGE_MODEL).unwrap();
    let video_schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();

    let unavailable = render_generation(
        &image_schema,
        MediaSelection::new(PROVIDER_ID, IMAGE_MODEL),
        NeutralRequest::new()
            .with_part(PromptPart::text("speak"))
            .with_part(PromptPart::media(
                ReferenceRole::VoiceReference,
                audio("voice"),
            )),
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&unavailable),
        vec!["providers.slot_unavailable"]
    );

    let wrong_kind = render_generation(
        &image_schema,
        MediaSelection::new(PROVIDER_ID, IMAGE_MODEL),
        NeutralRequest::new()
            .with_part(PromptPart::text("edit"))
            .with_part(PromptPart::media(
                ReferenceRole::ReferenceImage,
                audio("voice"),
            )),
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&wrong_kind),
        vec!["providers.slot_media_type"]
    );

    let too_many = render_generation(
        &video_schema,
        MediaSelection::new(PROVIDER_ID, VIDEO_MODEL),
        NeutralRequest::new()
            .with_part(PromptPart::text("morph"))
            .with_part(PromptPart::media(ReferenceRole::FirstFrame, image("first")))
            .with_part(PromptPart::media(
                ReferenceRole::FirstFrame,
                image("second"),
            )),
    )
    .unwrap_err();
    assert_eq!(diagnostic_codes(&too_many), vec!["providers.slot_count"]);

    let negative = render_generation(
        &image_schema,
        MediaSelection::new(PROVIDER_ID, IMAGE_MODEL),
        NeutralRequest::new()
            .with_part(PromptPart::text("portrait"))
            .with_negative_prompt("blurry"),
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&negative),
        vec!["providers.negative_prompt_unsupported"]
    );
}

#[test]
fn frames_and_reference_media_cannot_be_combined() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();
    let failure = render_generation(
        &schema,
        MediaSelection::new(PROVIDER_ID, VIDEO_MODEL),
        NeutralRequest::new()
            .with_part(PromptPart::text("morph"))
            .with_part(PromptPart::media(ReferenceRole::FirstFrame, image("first")))
            .with_part(PromptPart::media(
                ReferenceRole::ReferenceImage,
                image("style"),
            )),
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&failure),
        vec!["providers.mutually_exclusive_roles"]
    );
}

#[test]
fn video_durations_accept_every_whole_second_in_range() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();

    for duration in [-1, 4, 7, 15, 30] {
        let resolved = schema.resolve(
            &CreativeValues::new(),
            &overrides(json!({ "duration": duration })),
        );
        assert!(
            resolved.diagnostics.is_empty(),
            "duration {duration} should be accepted"
        );
        assert_eq!(
            resolved.values.get("duration").and_then(Value::as_i64),
            Some(duration)
        );
    }

    for duration in [0, 3, 31] {
        let resolved = schema.resolve(
            &CreativeValues::new(),
            &overrides(json!({ "duration": duration })),
        );
        assert_eq!(resolved.diagnostics.len(), 1);
        let diagnostic = &resolved.diagnostics[0];
        assert_eq!(diagnostic.code, SchemaDiagnosticCode::InvalidValue);
        assert_eq!(diagnostic.parameter, "duration");
        assert_eq!(diagnostic.location, "params.duration");
        assert_eq!(diagnostic.value, Some(duration.to_string()));
        assert!(!diagnostic.allowed_values.is_empty());
    }
}

#[test]
fn video_frame_rate_inherits_the_creative_default_and_rejects_other_rates() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();

    let inherited = schema.resolve(
        &CreativeValues::new().with_frames_per_second(24),
        &Map::new(),
    );
    assert!(inherited.diagnostics.is_empty());
    assert_eq!(inherited.values.get("fps"), Some(&json!(24)));

    let rejected = schema.resolve(
        &CreativeValues::new().with_frames_per_second(30),
        &Map::new(),
    );
    assert_eq!(rejected.diagnostics.len(), 1);
    let diagnostic = &rejected.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::InvalidValue);
    assert_eq!(diagnostic.parameter, "fps");
    assert_eq!(diagnostic.location, "creative_defaults.fps");
    assert_eq!(diagnostic.value.as_deref(), Some("30"));
    assert_eq!(diagnostic.allowed_values, vec!["24".to_owned()]);
}

#[test]
fn image_slots_keep_role_order_across_images_and_the_mask() {
    let schema = ModelParameterSchema::new("test", "model", "family", MediaType::Image)
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 4))
        .with_input_role(InputRoleSpec::new(ReferenceRole::StyleReference, 2))
        .with_input_role(InputRoleSpec::single(ReferenceRole::InpaintMask));
    let rendered = render_generation(
        &schema,
        MediaSelection::new("test", "model"),
        NeutralRequest::new()
            .with_part(PromptPart::text("edit"))
            .with_part(PromptPart::media(
                ReferenceRole::ReferenceImage,
                image("reference"),
            ))
            .with_part(PromptPart::media(
                ReferenceRole::StyleReference,
                image("style"),
            ))
            .with_part(PromptPart::media(ReferenceRole::InpaintMask, image("mask"))),
    )
    .unwrap();
    let MediaRequest::Image(request) = rendered.request else {
        panic!("expected an image request");
    };
    assert_eq!(
        request.slots,
        vec![
            InputSlot::Media {
                role: ReferenceRole::ReferenceImage,
                media_type: MediaType::Image,
                index: 0,
            },
            InputSlot::Media {
                role: ReferenceRole::StyleReference,
                media_type: MediaType::Image,
                index: 1,
            },
            InputSlot::Mask,
        ]
    );
    assert_eq!(request.images.len(), 2);
    assert!(request.mask.is_some());
}

#[test]
fn audio_fragments_render_prompt_voice_and_mode() {
    let schema = ModelParameterSchema::new("test", "voice", "family", MediaType::Audio)
        .with_parameter(ParameterSpec::new(
            "mode",
            ParameterValueType::Enumeration {
                values: ["tts", "music", "sfx"]
                    .into_iter()
                    .map(|value| json!(value))
                    .collect(),
            },
        ))
        .with_input_role(InputRoleSpec::single(ReferenceRole::VoiceReference))
        .with_input_role(InputRoleSpec::new(ReferenceRole::AudioReference, 4))
        .with_input_role(InputRoleSpec::new(ReferenceRole::Attachment, 4));
    let rendered = render_generation(
        &schema,
        MediaSelection::new("test", "voice"),
        NeutralRequest::new()
            .with_part(PromptPart::text("rain on a tin roof"))
            .with_part(PromptPart::media(
                ReferenceRole::VoiceReference,
                audio("voice"),
            ))
            .with_part(PromptPart::media(
                ReferenceRole::AudioReference,
                audio("texture"),
            ))
            .with_override("mode", json!("sfx")),
    )
    .unwrap();
    let MediaRequest::Audio(request) = rendered.request else {
        panic!("expected an audio request");
    };
    assert_eq!(request.text, None);
    assert_eq!(request.prompt.as_deref(), Some("rain on a tin roof"));
    assert_eq!(request.audios.len(), 2);
    assert_eq!(
        request.slots,
        vec![
            InputSlot::Media {
                role: ReferenceRole::VoiceReference,
                media_type: MediaType::Audio,
                index: 0,
            },
            InputSlot::Media {
                role: ReferenceRole::AudioReference,
                media_type: MediaType::Audio,
                index: 1,
            },
        ]
    );
    assert_eq!(request.selection.other.get("mode"), Some(&json!("sfx")));
}

#[test]
fn slot_references_must_point_to_existing_media() {
    let registry = builtin_registry();
    let image_schema = registry.model_schema(PROVIDER_ID, IMAGE_MODEL).unwrap();
    let mut image_request =
        ImageRequest::new(MediaSelection::new(PROVIDER_ID, IMAGE_MODEL), "portrait");
    image_request.images = vec![image("only")];
    image_request.slots = vec![InputSlot::Media {
        role: ReferenceRole::ReferenceImage,
        media_type: MediaType::Image,
        index: 1,
    }];
    let codes = image_schema
        .validate_generation_request(&MediaRequest::Image(image_request))
        .into_iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect::<Vec<_>>();
    assert_eq!(codes, vec!["providers.slot_unavailable"]);

    let video_schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();
    let mut video_request =
        VideoRequest::new(MediaSelection::new(PROVIDER_ID, VIDEO_MODEL), "move");
    video_request.reference_order = vec![ReferenceSlot::FirstFrame];
    let codes = video_schema
        .validate_generation_request(&MediaRequest::Video(video_request))
        .into_iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect::<Vec<_>>();
    assert_eq!(codes, vec!["providers.slot_unavailable"]);
}

#[test]
fn legacy_direct_video_fields_pass_validation() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();
    let mut video = VideoRequest::new(
        MediaSelection::new(PROVIDER_ID, VIDEO_MODEL),
        "waves at sunset",
    );
    video.duration = Some(5.0);
    video.ratio = Some("16:9".to_owned());
    video.resolution = Some("720p".to_owned());
    video.generate_audio = Some(true);
    video.watermark = Some(false);
    let diagnostics = schema.validate_generation_request(&MediaRequest::Video(video));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[tokio::test]
async fn direct_requests_are_checked_against_the_model_schema() {
    let client = MediaClient::new(builtin_registry(), Arc::new(Sink)).unwrap();
    let mut invalid_size =
        ImageRequest::new(MediaSelection::new(PROVIDER_ID, IMAGE_MODEL), "portrait");
    invalid_size.size = Some("8k".to_owned());
    let events = client
        .generate(
            TaskId::new(),
            MediaRequest::Image(invalid_size),
            CancellationToken::new(),
        )
        .collect::<Vec<TaskEvent<Vec<GeneratedMedia>>>>()
        .await;
    let Some(TaskEvent::Failed { error, .. }) = events.last() else {
        panic!("expected a failed terminal event");
    };
    assert_eq!(error.code().as_str(), "providers.invalid_config");

    let mut unknown_parameter =
        ImageRequest::new(MediaSelection::new(PROVIDER_ID, IMAGE_MODEL), "portrait");
    unknown_parameter
        .selection
        .other
        .insert("steps".to_owned(), json!(4));
    let events = client
        .generate(
            TaskId::new(),
            MediaRequest::Image(unknown_parameter),
            CancellationToken::new(),
        )
        .collect::<Vec<TaskEvent<Vec<GeneratedMedia>>>>()
        .await;
    let Some(TaskEvent::Failed { error, .. }) = events.last() else {
        panic!("expected a failed terminal event");
    };
    assert_eq!(error.code().as_str(), "providers.invalid_config");
}

#[tokio::test]
async fn an_undeclared_model_cannot_be_quoted() {
    let calls = Arc::new(AtomicUsize::new(0));
    let registry = plugin_registry(calls);
    let client = MediaClient::new(registry, Arc::new(Sink)).unwrap();
    let error = client
        .price(
            PriceRequest::new("declared", "missing-image"),
            CancellationToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code(), "providers.unsupported");
}

#[tokio::test]
async fn an_undeclared_plugin_model_cannot_generate() {
    let calls = Arc::new(AtomicUsize::new(0));
    let registry = plugin_registry(calls.clone());
    let client = MediaClient::new(registry, Arc::new(Sink)).unwrap();
    let events = client
        .generate(
            TaskId::new(),
            MediaRequest::Image(ImageRequest::new(
                MediaSelection::new("declared", "missing-image"),
                "portrait",
            )),
            CancellationToken::new(),
        )
        .collect::<Vec<TaskEvent<Vec<GeneratedMedia>>>>()
        .await;
    let Some(TaskEvent::Failed { error, .. }) = events.last() else {
        panic!("expected a failed terminal event");
    };
    assert_eq!(error.code().as_str(), "providers.unsupported");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn an_undeclared_model_has_no_parameter_schema() {
    let registry = builtin_registry();
    let error = registry
        .model_schema(PROVIDER_ID, "missing-model")
        .unwrap_err();
    assert_eq!(error.code, SchemaDiagnosticCode::SchemaUnavailable);
    assert_eq!(error.location, "model_defaults.model");
}
struct SchemaPlugin {
    descriptor: ProviderDescriptor,
    calls: Arc<AtomicUsize>,
    assets: Vec<GeneratedMedia>,
}

impl MediaProviderPlugin for SchemaPlugin {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        (model_id == "bytes-image")
            .then(|| ModelParameterSchema::new("bytes", "bytes-image", "bytes", MediaType::Image))
    }

    fn adapter_identity(&self) -> &str {
        "bytes-1"
    }

    fn generate(
        &self,
        _request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(MediaSubmission::Complete(self.assets.clone())) })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        Box::pin(async { Ok(MediaPoll::Pending(None)) })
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
        Box::pin(async { Err(ProviderError::unsupported("no balance")) })
    }
}

struct AsyncBytesPlugin {
    descriptor: ProviderDescriptor,
    calls: Arc<AtomicUsize>,
    assets: Vec<GeneratedMedia>,
}

impl MediaProviderPlugin for AsyncBytesPlugin {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    fn parameter_schema(&self, model_id: &str) -> Option<ModelParameterSchema> {
        (model_id == "async-bytes-image").then(|| {
            ModelParameterSchema::new(
                "async-bytes",
                "async-bytes-image",
                "async-bytes",
                MediaType::Image,
            )
        })
    }

    fn adapter_identity(&self) -> &str {
        "async-bytes-1"
    }

    fn generate(
        &self,
        _request: MediaRequest,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaSubmission, ProviderError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(MediaSubmission::Accepted(ProviderTaskData::new("job-1"))) })
    }

    fn resume(
        &self,
        _data: ProviderTaskData,
        _context: PluginContext,
    ) -> BoxFuture<'_, Result<MediaPoll, ProviderError>> {
        let assets = self.assets.clone();
        Box::pin(async move { Ok(MediaPoll::Complete(assets)) })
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
        Box::pin(async { Err(ProviderError::unsupported("no balance")) })
    }
}

struct RecordingSink {
    events: Arc<std::sync::Mutex<Vec<String>>>,
}

impl TaskCheckpointSink for RecordingSink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        _checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        self.events.lock().unwrap().push("checkpoint".to_owned());
        Box::pin(async { Ok(()) })
    }
}

struct RecordingDelivery {
    events: Arc<std::sync::Mutex<Vec<String>>>,
    calls: Arc<AtomicUsize>,
    fail: bool,
}

impl InlineAssetDelivery for RecordingDelivery {
    fn stage<'a>(
        &'a self,
        _task_id: &'a TaskId,
        assets: &'a [GeneratedMedia],
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.events
            .lock()
            .unwrap()
            .push(format!("delivered:{}", assets.len()));
        if self.fail {
            Box::pin(async { Err(ProviderError::task_failed("staging failed")) })
        } else {
            Box::pin(async { Ok(()) })
        }
    }
}

fn bytes_registry(calls: Arc<AtomicUsize>, assets: Vec<GeneratedMedia>) -> ProviderRegistry {
    let mut descriptor = ProviderDescriptor::new("bytes", "Bytes", "1");
    descriptor.models = vec![ProviderModel::new(
        "bytes-image",
        "Bytes Image",
        ProviderModelType::Image,
    )];
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(
            MediaProviderConfig::new("bytes", "revision-1"),
            Arc::new(SchemaPlugin {
                descriptor,
                calls,
                assets,
            }),
        )
        .unwrap();
    registry
}

fn async_bytes_registry(calls: Arc<AtomicUsize>, assets: Vec<GeneratedMedia>) -> ProviderRegistry {
    let mut descriptor = ProviderDescriptor::new("async-bytes", "Async Bytes", "1");
    descriptor.models = vec![ProviderModel::new(
        "async-bytes-image",
        "Async Bytes Image",
        ProviderModelType::Image,
    )];
    let mut registry = ProviderRegistry::new();
    registry
        .register_plugin(
            MediaProviderConfig::new("async-bytes", "revision-1"),
            Arc::new(AsyncBytesPlugin {
                descriptor,
                calls,
                assets,
            }),
        )
        .unwrap();
    registry
}

fn bytes_asset() -> GeneratedMedia {
    GeneratedMedia::new(
        0,
        MediaType::Image,
        MediaSource::Bytes(vec![0x89, b'P', b'N', b'G']),
        "image/png",
    )
}

#[test]
fn schema_lookup_requires_a_declared_schema() {
    let calls = Arc::new(AtomicUsize::new(0));
    let registry = plugin_registry(calls);
    let strict = registry
        .semantic_model_schema("declared", "declared-image")
        .unwrap_err();
    assert_eq!(strict.code, SchemaDiagnosticCode::SchemaUnavailable);
    assert_eq!(strict.location, "model_defaults.model");
    let direct = registry
        .model_schema("declared", "declared-image")
        .unwrap_err();
    assert_eq!(direct.code, SchemaDiagnosticCode::SchemaUnavailable);
    assert_eq!(direct.location, "model_defaults.model");
    let strict_render = registry
        .render_generation(
            MediaSelection::new("declared", "declared-image"),
            NeutralRequest::new().with_part(PromptPart::text("portrait")),
        )
        .unwrap_err();
    assert_eq!(
        diagnostic_codes(&strict_render),
        vec!["providers.schema_unavailable"]
    );

    let builtin = builtin_registry();
    let schema = builtin
        .semantic_model_schema(PROVIDER_ID, IMAGE_MODEL)
        .unwrap();
    assert_eq!(schema.media_type, Some(MediaType::Image));
    assert_eq!(schema.family, "seedream");
    assert_eq!(
        builtin
            .semantic_model_schema(PROVIDER_ID, "missing-model")
            .unwrap_err()
            .code,
        SchemaDiagnosticCode::SchemaUnavailable
    );
}

#[test]
fn media_client_semantic_rendering_rejects_models_without_a_declared_schema() {
    let client = MediaClient::new(
        plugin_registry(Arc::new(AtomicUsize::new(0))),
        Arc::new(Sink),
    )
    .unwrap();
    let failure = client
        .render_generation(
            MediaSelection::new("declared", "declared-image"),
            NeutralRequest::new().with_part(PromptPart::text("portrait")),
        )
        .unwrap_err();
    assert_eq!(
        diagnostic_codes(&failure),
        vec!["providers.schema_unavailable"]
    );
}

#[test]
fn slot_parts_render_each_reference_once_and_share_prompt_markers() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();
    let neutral = NeutralRequest::new()
        .with_attachment(PromptAttachment::new(
            ReferenceRole::ReferenceVideo,
            video("motion"),
        ))
        .with_attachment(PromptAttachment::new(
            ReferenceRole::ReferenceImage,
            image("face"),
        ))
        .with_part(PromptPart::text("animate "))
        .with_part(PromptPart::slot(0))
        .with_part(PromptPart::text(" with "))
        .with_part(PromptPart::slot(1))
        .with_part(PromptPart::text(" again "))
        .with_part(PromptPart::slot(0));

    let lowered = lower_generation(&schema, &neutral).unwrap();
    assert_eq!(
        lowered.prompt,
        "animate {{ref 1}} with {{ref 2}} again {{ref 1}}"
    );
    assert_eq!(lowered.slots.len(), 2);
    assert_eq!(lowered.slots[0].role, ReferenceRole::ReferenceVideo);
    assert_eq!(lowered.slots[0].index, 0);
    assert_eq!(lowered.slots[0].occurrences, 2);
    assert_eq!(lowered.slots[0].reference_position, Some(1));
    assert_eq!(lowered.slots[1].role, ReferenceRole::ReferenceImage);
    assert_eq!(lowered.slots[1].occurrences, 1);
    assert_eq!(lowered.slots[1].reference_position, Some(2));

    let rendered = render_generation(
        &schema,
        MediaSelection::new(PROVIDER_ID, VIDEO_MODEL),
        neutral,
    )
    .unwrap();
    let MediaRequest::Video(request) = rendered.request else {
        panic!("expected a video request");
    };
    assert_eq!(request.videos.len(), 1);
    assert_eq!(request.images.len(), 1);
    assert_eq!(
        request.reference_order,
        vec![
            ReferenceSlot::Media {
                media_type: MediaType::Video,
                index: 0,
            },
            ReferenceSlot::Media {
                media_type: MediaType::Image,
                index: 0,
            },
        ]
    );
}

#[test]
fn image_slot_parts_render_numbered_reference_markers_in_attachment_order() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, IMAGE_MODEL).unwrap();
    let neutral = NeutralRequest::new()
        .with_attachment(PromptAttachment::new(
            ReferenceRole::ReferenceImage,
            image("su-bai"),
        ))
        .with_attachment(PromptAttachment::new(
            ReferenceRole::ReferenceImage,
            image("outfit"),
        ))
        .with_part(PromptPart::text("与阳墓村时期"))
        .with_part(PromptPart::slot(0))
        .with_part(PromptPart::text("是同一个人，"))
        .with_part(PromptPart::slot(1))
        .with_part(PromptPart::text("的服装"));

    let lowered = lower_generation(&schema, &neutral).unwrap();
    assert_eq!(
        lowered.prompt,
        "与阳墓村时期 Image 1 是同一个人， Image 2 的服装"
    );
    assert_eq!(lowered.slots.len(), 2);
    assert_eq!(lowered.slots[0].occurrences, 1);
    assert_eq!(lowered.slots[1].occurrences, 1);

    let rendered = render_generation(
        &schema,
        MediaSelection::new(PROVIDER_ID, IMAGE_MODEL),
        neutral,
    )
    .unwrap();
    let MediaRequest::Image(request) = rendered.request else {
        panic!("expected an image request");
    };
    assert_eq!(
        request.prompt,
        "与阳墓村时期 Image 1 是同一个人， Image 2 的服装"
    );
    assert_eq!(request.images.len(), 2);
}

#[test]
fn video_slot_parts_separate_adjacent_text_without_double_spacing() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();
    let neutral = NeutralRequest::new()
        .with_attachment(PromptAttachment::new(
            ReferenceRole::ReferenceImage,
            image("su-bai"),
        ))
        .with_part(PromptPart::text("与阳墓村时期"))
        .with_part(PromptPart::slot(0))
        .with_part(PromptPart::text("是同一个人"))
        .with_part(PromptPart::text(" with "))
        .with_part(PromptPart::slot(0));

    let lowered = lower_generation(&schema, &neutral).unwrap();
    assert_eq!(
        lowered.prompt,
        "与阳墓村时期 {{ref 1}} 是同一个人 with {{ref 1}}"
    );
}

#[test]
fn lowering_reports_parameter_origins_and_slot_metadata_before_materializing() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, IMAGE_MODEL).unwrap();
    let neutral = NeutralRequest::new()
        .with_part(PromptPart::text("ink painting"))
        .with_attachment(PromptAttachment::new(
            ReferenceRole::ReferenceImage,
            image("reference"),
        ))
        .with_creative(
            CreativeValues::new()
                .with_aspect_ratio("16:9")
                .with_resolution("1080p"),
        )
        .with_override("output-format", json!("jpeg"));

    let lowered = lower_generation(&schema, &neutral).unwrap();
    assert_eq!(lowered.prompt, "ink painting");
    assert_eq!(lowered.parameters.get("resolution"), Some(&json!("1.5K")));
    assert_eq!(
        lowered.origins.get("resolution"),
        Some(&ParameterOrigin::CreativeDefault)
    );
    assert_eq!(
        lowered.origins.get("aspect-ratio"),
        Some(&ParameterOrigin::CreativeDefault)
    );
    assert_eq!(
        lowered.origins.get("output-format"),
        Some(&ParameterOrigin::ExplicitOverride)
    );
    assert_eq!(
        lowered.origins.get("watermark"),
        Some(&ParameterOrigin::SchemaDefault)
    );
    assert_eq!(lowered.slots.len(), 1);
    assert_eq!(lowered.slots[0].role, ReferenceRole::ReferenceImage);
    assert_eq!(lowered.slots[0].media_type, Some(MediaType::Image));
    assert_eq!(lowered.slots[0].attachment, 0);
}

#[test]
fn lowering_preserves_role_capacities_mime_and_combination_checks() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, VIDEO_MODEL).unwrap();

    let combination = lower_generation(
        &schema,
        &NeutralRequest::new()
            .with_part(PromptPart::text("morph"))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::FirstFrame,
                image("first"),
            ))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                image("style"),
            )),
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&combination),
        vec!["providers.mutually_exclusive_roles"]
    );

    let mime = lower_generation(
        &schema,
        &NeutralRequest::new()
            .with_part(PromptPart::text("morph"))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                audio("voice"),
            )),
    )
    .unwrap_err();
    assert_eq!(diagnostic_codes(&mime), vec!["providers.slot_media_type"]);

    let capacity = lower_generation(
        &schema,
        &NeutralRequest::new()
            .with_part(PromptPart::text("morph"))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::FirstFrame,
                image("first"),
            ))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::FirstFrame,
                image("second"),
            )),
    )
    .unwrap_err();
    assert_eq!(diagnostic_codes(&capacity), vec!["providers.slot_count"]);

    let orphan = lower_generation(
        &schema,
        &NeutralRequest::new()
            .with_part(PromptPart::text("morph"))
            .with_part(PromptPart::slot(3)),
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&orphan),
        vec!["providers.slot_unavailable"]
    );
}

#[test]
fn text_models_declare_parameters_and_vision_from_their_configuration() {
    let vision_model = ModelConfig::new("vision-model", "Vision Model")
        .with_extra(overrides(json!({ "vision": true })));
    let config = ProviderConfig::new(
        "text-provider",
        Url::parse("https://example.invalid/v1").unwrap(),
        Protocol::OpenAiCompletions,
    )
    .with_models(vec![
        vision_model,
        ModelConfig::new("plain-model", "Plain Model"),
    ]);
    let client = TextClient::new(config, Secret::new("key".to_owned())).unwrap();

    let schema = client.model_schema("vision-model").unwrap();
    assert!(schema.is_text());
    assert_eq!(schema.media_type, None);
    assert!(schema.supports_vision);
    assert!(schema.input_role(ReferenceRole::ReferenceImage).is_some());
    assert_eq!(
        schema
            .parameter("vision")
            .map(|specification| &specification.value_type),
        Some(&ParameterValueType::Boolean)
    );
    assert!(schema.parameter("doc-glossary").is_some());
    assert!(
        client.model_schema("missing-model").unwrap_err().code
            == SchemaDiagnosticCode::SchemaUnavailable
    );

    let plain = client.model_schema("plain-model").unwrap();
    assert!(!plain.supports_vision);
    assert!(plain.input_role(ReferenceRole::ReferenceImage).is_none());
    let unsupported_vision = plain.resolve(
        &CreativeValues::new(),
        &overrides(json!({ "vision": true })),
    );
    assert_eq!(unsupported_vision.diagnostics.len(), 1);
    let diagnostic = &unsupported_vision.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::InvalidValue);
    assert_eq!(diagnostic.parameter, "vision");
    assert_eq!(diagnostic.location, "params.vision");
    assert_eq!(diagnostic.value.as_deref(), Some("true"));
    assert_eq!(diagnostic.allowed_values, vec!["false".to_owned()]);
    let unknown = plain.resolve(
        &CreativeValues::new(),
        &overrides(json!({ "temperature": 0.5 })),
    );
    assert_eq!(unknown.diagnostics.len(), 1);
    let diagnostic = &unknown.diagnostics[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::UnknownParameter);
    assert_eq!(diagnostic.parameter, "temperature");
    assert_eq!(diagnostic.location, "params.temperature");
    assert_eq!(diagnostic.value.as_deref(), Some("0.5"));

    let rejected_image = lower_generation(
        &plain,
        &NeutralRequest::new()
            .with_part(PromptPart::text("describe "))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::Attachment,
                image("face"),
            )),
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&rejected_image),
        vec!["providers.slot_unavailable"]
    );

    let lowered = lower_generation(
        &schema,
        &NeutralRequest::new()
            .with_part(PromptPart::text("describe "))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                image("face"),
            ))
            .with_part(PromptPart::slot(0)),
    )
    .unwrap();
    assert_eq!(lowered.prompt, "describe");
    assert_eq!(lowered.slots.len(), 1);
    assert_eq!(lowered.slots[0].role, ReferenceRole::ReferenceImage);
    assert_eq!(lowered.slots[0].media_type, Some(MediaType::Image));
    assert_eq!(lowered.slots[0].occurrences, 1);

    let unsupported = render_generation(
        &schema,
        MediaSelection::new("text-provider", "vision-model"),
        NeutralRequest::new().with_part(PromptPart::text("describe")),
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&unsupported),
        vec!["providers.unsupported_request"]
    );
}

#[tokio::test]
async fn inline_assets_are_staged_before_the_task_reports_completion() {
    let calls = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let delivery_calls = Arc::new(AtomicUsize::new(0));
    let client = MediaClient::new(
        bytes_registry(calls.clone(), vec![bytes_asset()]),
        Arc::new(RecordingSink {
            events: events.clone(),
        }),
    )
    .unwrap()
    .with_inline_asset_delivery(Arc::new(RecordingDelivery {
        events: events.clone(),
        calls: delivery_calls.clone(),
        fail: false,
    }));
    let output = client
        .generate(
            TaskId::new(),
            MediaRequest::Image(ImageRequest::new(
                MediaSelection::new("bytes", "bytes-image"),
                "portrait",
            )),
            CancellationToken::new(),
        )
        .collect::<Vec<TaskEvent<Vec<GeneratedMedia>>>>()
        .await;
    let Some(TaskEvent::Succeeded { output, .. }) = output.last() else {
        panic!("expected a succeeded terminal event");
    };
    assert_eq!(output.len(), 1);
    assert!(matches!(output[0].source, MediaSource::Bytes(_)));
    assert_eq!(delivery_calls.load(Ordering::SeqCst), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        *events.lock().unwrap(),
        vec![
            "checkpoint".to_owned(),
            "checkpoint".to_owned(),
            "delivered:1".to_owned(),
        ]
    );
}

#[tokio::test]
async fn asynchronous_inline_assets_are_staged_before_completion() {
    let calls = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let delivery_calls = Arc::new(AtomicUsize::new(0));
    let client = MediaClient::new(
        async_bytes_registry(calls.clone(), vec![bytes_asset()]),
        Arc::new(RecordingSink {
            events: events.clone(),
        }),
    )
    .unwrap()
    .with_inline_asset_delivery(Arc::new(RecordingDelivery {
        events: events.clone(),
        calls: delivery_calls.clone(),
        fail: false,
    }));
    let output = client
        .generate(
            TaskId::new(),
            MediaRequest::Image(ImageRequest::new(
                MediaSelection::new("async-bytes", "async-bytes-image"),
                "portrait",
            )),
            CancellationToken::new(),
        )
        .collect::<Vec<TaskEvent<Vec<GeneratedMedia>>>>()
        .await;
    let Some(TaskEvent::Succeeded { output, .. }) = output.last() else {
        panic!("expected a succeeded terminal event");
    };
    assert_eq!(output.len(), 1);
    assert!(matches!(output[0].source, MediaSource::Bytes(_)));
    assert_eq!(delivery_calls.load(Ordering::SeqCst), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        *events.lock().unwrap(),
        vec![
            "checkpoint".to_owned(),
            "checkpoint".to_owned(),
            "checkpoint".to_owned(),
            "delivered:1".to_owned(),
        ]
    );
}

#[tokio::test]
async fn failed_inline_delivery_reports_an_unknown_result_without_resubmitting() {
    let calls = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let delivery_calls = Arc::new(AtomicUsize::new(0));
    let client = MediaClient::new(
        bytes_registry(calls.clone(), vec![bytes_asset()]),
        Arc::new(RecordingSink {
            events: events.clone(),
        }),
    )
    .unwrap()
    .with_inline_asset_delivery(Arc::new(RecordingDelivery {
        events: events.clone(),
        calls: delivery_calls.clone(),
        fail: true,
    }));
    let output = client
        .generate(
            TaskId::new(),
            MediaRequest::Image(ImageRequest::new(
                MediaSelection::new("bytes", "bytes-image"),
                "portrait",
            )),
            CancellationToken::new(),
        )
        .collect::<Vec<TaskEvent<Vec<GeneratedMedia>>>>()
        .await;
    let Some(TaskEvent::ResultUnknown { .. }) = output.last() else {
        panic!("expected an unknown terminal event");
    };
    assert_eq!(delivery_calls.load(Ordering::SeqCst), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
struct FailingResultSink {
    events: Arc<std::sync::Mutex<Vec<String>>>,
}

impl TaskCheckpointSink for FailingResultSink {
    fn save<'a>(
        &'a self,
        _task_id: &'a TaskId,
        checkpoint: &'a MediaCheckpoint,
    ) -> BoxFuture<'a, Result<(), ProviderError>> {
        if checkpoint.stage == Some(SubmissionStage::ResultsAvailable) {
            return Box::pin(async {
                Err(ProviderError::task_failed(
                    "checkpoint storage is unavailable",
                ))
            });
        }
        self.events.lock().unwrap().push("checkpoint".to_owned());
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn inline_assets_are_staged_before_an_unsaved_result_is_reported_unknown() {
    let calls = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(std::sync::Mutex::new(Vec::new()));
    let delivery_calls = Arc::new(AtomicUsize::new(0));
    let client = MediaClient::new(
        bytes_registry(calls.clone(), vec![bytes_asset()]),
        Arc::new(FailingResultSink {
            events: events.clone(),
        }),
    )
    .unwrap()
    .with_inline_asset_delivery(Arc::new(RecordingDelivery {
        events: events.clone(),
        calls: delivery_calls.clone(),
        fail: false,
    }));
    let output = client
        .generate(
            TaskId::new(),
            MediaRequest::Image(ImageRequest::new(
                MediaSelection::new("bytes", "bytes-image"),
                "portrait",
            )),
            CancellationToken::new(),
        )
        .collect::<Vec<TaskEvent<Vec<GeneratedMedia>>>>()
        .await;
    assert!(matches!(
        output.last(),
        Some(TaskEvent::ResultUnknown { .. })
    ));
    assert_eq!(delivery_calls.load(Ordering::SeqCst), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        *events.lock().unwrap(),
        vec!["checkpoint".to_owned(), "delivered:1".to_owned()]
    );
}

#[test]
fn per_modality_slot_syntax_renders_target_model_markers() {
    let qwen = ModelParameterSchema::new("test", "qwen-image-synthetic", "qwen", MediaType::Image)
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 2));
    let rendered = render_generation(
        &qwen,
        MediaSelection::new("test", "qwen-image-synthetic"),
        NeutralRequest::new()
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                image("one"),
            ))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                image("two"),
            ))
            .with_part(PromptPart::text("Edit "))
            .with_part(PromptPart::slot(0))
            .with_part(PromptPart::text(" with "))
            .with_part(PromptPart::slot(1))
            .with_part(PromptPart::text(" please")),
    )
    .unwrap();
    assert_eq!(
        rendered.request.prompt(),
        "Edit <image1> with <image2> please"
    );

    let h3 = ModelParameterSchema::new("test", "h3-synthetic", "test", MediaType::Video)
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 2))
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceVideo, 1))
        .with_input_role(InputRoleSpec::new(ReferenceRole::AudioReference, 2));
    let rendered = render_generation(
        &h3,
        MediaSelection::new("test", "h3-synthetic"),
        NeutralRequest::new()
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                image("first"),
            ))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceVideo,
                video("motion"),
            ))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::AudioReference,
                audio("voice"),
            ))
            .with_part(PromptPart::text("A "))
            .with_part(PromptPart::slot(0))
            .with_part(PromptPart::text(" meets "))
            .with_part(PromptPart::slot(1))
            .with_part(PromptPart::text(" with "))
            .with_part(PromptPart::slot(2)),
    )
    .unwrap();
    assert_eq!(
        rendered.request.prompt(),
        "A <Picture 1> meets <Video 1> with <Audio 2>"
    );

    let seedance =
        ModelParameterSchema::new("volcengine", "doubao-seedance-2-5", "seedance", MediaType::Video)
            .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 2));
    let rendered = render_generation(
        &seedance,
        MediaSelection::new("volcengine", "doubao-seedance-2-5"),
        NeutralRequest::new()
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                image("face"),
            ))
            .with_part(PromptPart::text("Use "))
            .with_part(PromptPart::slot(0)),
    )
    .unwrap();
    assert_eq!(rendered.request.prompt(), "Use {{ref 1}}");

    let kling = ModelParameterSchema::new("kling", "kling-v2-1", "kling", MediaType::Video)
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 2));
    let rendered = render_generation(
        &kling,
        MediaSelection::new("kling", "kling-v2-1"),
        NeutralRequest::new()
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                image("face"),
            ))
            .with_part(PromptPart::text("Use "))
            .with_part(PromptPart::slot(0)),
    )
    .unwrap();
    assert_eq!(rendered.request.prompt(), "Use <<<image_1>>>");

    let nano =
        ModelParameterSchema::new("google", "gemini-nano-banana-3", "gemini-image", MediaType::Image)
            .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 2));
    let rendered = render_generation(
        &nano,
        MediaSelection::new("google", "gemini-nano-banana-3"),
        NeutralRequest::new()
            .with_attachment(PromptAttachment::new(
                ReferenceRole::ReferenceImage,
                image("face"),
            ))
            .with_part(PromptPart::text("Use "))
            .with_part(PromptPart::slot(0)),
    )
    .unwrap();
    assert_eq!(rendered.request.prompt(), "Use Image 1");

    for model in ["veo-3.1", "gemini-omni-1"] {
        let omitted = ModelParameterSchema::new("google", model, "gemini-video", MediaType::Video)
            .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 2));
        let rendered = render_generation(
            &omitted,
            MediaSelection::new("google", model),
            NeutralRequest::new()
                .with_attachment(PromptAttachment::new(
                    ReferenceRole::ReferenceImage,
                    image("face"),
                ))
                .with_part(PromptPart::text("Describe "))
                .with_part(PromptPart::slot(0))
                .with_part(PromptPart::text(" in motion")),
        )
        .unwrap();
        assert_eq!(rendered.request.prompt(), "Describe in motion");
    }

    let frames =
        ModelParameterSchema::new("test", "h3-synthetic", "test", MediaType::Video)
            .with_input_role(InputRoleSpec::single(ReferenceRole::FirstFrame))
            .with_input_role(InputRoleSpec::single(ReferenceRole::LastFrame));
    let rendered = render_generation(
        &frames,
        MediaSelection::new("test", "h3-synthetic"),
        NeutralRequest::new()
            .with_attachment(PromptAttachment::new(
                ReferenceRole::FirstFrame,
                image("first"),
            ))
            .with_attachment(PromptAttachment::new(
                ReferenceRole::LastFrame,
                image("last"),
            ))
            .with_part(PromptPart::text("From "))
            .with_part(PromptPart::slot(0))
            .with_part(PromptPart::text(" to "))
            .with_part(PromptPart::slot(1)),
    )
    .unwrap();
    assert_eq!(
        rendered.request.prompt(),
        "From <Picture 1> to <Picture 2>"
    );
}

#[test]
fn exclusive_role_pairs_group_frames_and_reject_mixed_reference_media() {
    let schema = ModelParameterSchema::new("test", "model", "family", MediaType::Video)
        .with_input_role(InputRoleSpec::single(ReferenceRole::FirstFrame))
        .with_input_role(InputRoleSpec::single(ReferenceRole::LastFrame))
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 2));
    let frames = NeutralRequest::new()
        .with_part(PromptPart::text("morph"))
        .with_part(PromptPart::media(ReferenceRole::FirstFrame, image("first")))
        .with_part(PromptPart::media(ReferenceRole::LastFrame, image("last")));
    render_generation(
        &schema,
        MediaSelection::new("test", "model"),
        frames,
    )
    .unwrap();

    let mixed = NeutralRequest::new()
        .with_part(PromptPart::text("morph"))
        .with_part(PromptPart::media(ReferenceRole::FirstFrame, image("first")))
        .with_part(PromptPart::media(
            ReferenceRole::ReferenceImage,
            image("style"),
        ));
    let failure = render_generation(&schema, MediaSelection::new("test", "model"), mixed)
        .unwrap_err();
    let diagnostic = &failure.diagnostics()[0];
    assert_eq!(diagnostic.code, SchemaDiagnosticCode::MutuallyExclusiveRoles);
    assert_eq!(diagnostic.parameter, "first-frame");
    assert_eq!(diagnostic.location, "reference-image");

    let allowed = schema.allow_mixed_frame_and_reference();
    let mixed = NeutralRequest::new()
        .with_part(PromptPart::text("morph"))
        .with_part(PromptPart::media(ReferenceRole::FirstFrame, image("first")))
        .with_part(PromptPart::media(
            ReferenceRole::ReferenceImage,
            image("style"),
        ));
    render_generation(&allowed, MediaSelection::new("test", "model"), mixed).unwrap();

    let h3 = ModelParameterSchema::new("test", "h3-synthetic", "test", MediaType::Video)
        .with_input_role(InputRoleSpec::single(ReferenceRole::FirstFrame))
        .with_input_role(InputRoleSpec::single(ReferenceRole::LastFrame))
        .with_input_role(InputRoleSpec::new(ReferenceRole::ReferenceImage, 2))
        .with_input_role(InputRoleSpec::new(ReferenceRole::AudioReference, 2))
        .with_exclusive_role_groups(vec![ExclusiveRolePair::new(
            vec![ReferenceRole::FirstFrame, ReferenceRole::LastFrame],
            vec![
                ReferenceRole::ReferenceImage,
                ReferenceRole::AudioReference,
            ],
        )]);
    let audio_mixed = NeutralRequest::new()
        .with_part(PromptPart::text("morph"))
        .with_part(PromptPart::media(ReferenceRole::FirstFrame, image("first")))
        .with_part(PromptPart::media(ReferenceRole::AudioReference, audio("voice")));
    let failure = render_generation(
        &h3,
        MediaSelection::new("test", "h3-synthetic"),
        audio_mixed,
    )
    .unwrap_err();
    assert_eq!(
        diagnostic_codes(&failure),
        vec!["providers.mutually_exclusive_roles"]
    );
    assert_eq!(failure.diagnostics()[0].parameter, "first-frame");
    assert_eq!(failure.diagnostics()[0].location, "audio-reference");
}
