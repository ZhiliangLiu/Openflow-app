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
    assert_eq!(
        too_large.diagnostics,
        vec![SchemaDiagnostic::new(
            SchemaDiagnosticCode::InvalidValue,
            "resolution",
            "creative_defaults.resolution",
        )]
    );
}

#[test]
fn an_unrepresentable_creative_default_is_located_at_the_manifest_key() {
    let registry = builtin_registry();
    let schema = registry.model_schema(PROVIDER_ID, IMAGE_MODEL).unwrap();
    let creative = CreativeValues::new().with_resolution("4k");

    let resolved = schema.resolve(&creative, &Map::new());
    assert_eq!(
        resolved.diagnostics,
        vec![SchemaDiagnostic::new(
            SchemaDiagnosticCode::InvalidValue,
            "resolution",
            "creative_defaults.resolution",
        )]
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
    assert_eq!(
        unknown.diagnostics,
        vec![SchemaDiagnostic::new(
            SchemaDiagnosticCode::UnknownParameter,
            "steps",
            "params.steps",
        )]
    );

    let invalid = schema.resolve(
        &CreativeValues::new(),
        &overrides(json!({ "resolution": "8k" })),
    );
    assert_eq!(
        invalid.diagnostics,
        vec![SchemaDiagnostic::new(
            SchemaDiagnosticCode::InvalidValue,
            "resolution",
            "params.resolution",
        )]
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
    assert_eq!(
        missing.diagnostics,
        vec![SchemaDiagnostic::new(
            SchemaDiagnosticCode::MissingParameter,
            "steps",
            "params.steps",
        )]
    );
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
    assert_eq!(
        resolved.diagnostics,
        vec![SchemaDiagnostic::new(
            SchemaDiagnosticCode::InvalidDefault,
            "duration",
            "schema.default.duration",
        )]
    );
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
        vec!["providers.parameter_combination"]
    );
}

#[test]
fn declared_plugin_models_render_negative_prompts_and_extra_parameters() {
    let calls = Arc::new(AtomicUsize::new(0));
    let registry = plugin_registry(calls);
    let schema = registry.model_schema("declared", "declared-image").unwrap();
    assert_eq!(schema.family, "declared");

    let rendered = registry
        .render_generation(
            MediaSelection::new("declared", "declared-image"),
            NeutralRequest::new()
                .with_part(PromptPart::text("portrait"))
                .with_part(PromptPart::media(
                    ReferenceRole::ReferenceImage,
                    image("reference"),
                ))
                .with_negative_prompt("blurry")
                .with_override("guidance", json!(7)),
        )
        .unwrap();
    let MediaRequest::Image(request) = rendered.request else {
        panic!("expected an image request");
    };
    assert_eq!(request.negative_prompt.as_deref(), Some("blurry"));
    assert_eq!(request.selection.other.get("guidance"), Some(&json!(7)));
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
        assert_eq!(
            resolved.diagnostics,
            vec![SchemaDiagnostic::new(
                SchemaDiagnosticCode::InvalidValue,
                "duration",
                "params.duration",
            )]
        );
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
    assert_eq!(
        rejected.diagnostics,
        vec![SchemaDiagnostic::new(
            SchemaDiagnosticCode::InvalidValue,
            "fps",
            "creative_defaults.fps",
        )]
    );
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
