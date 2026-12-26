use std::collections::{BTreeMap, BTreeSet};

use project_model::{
    GenerationKind, InputBinding, MediaType, ResolvedTarget, SelectorValue, SymbolCategory,
    SymbolScope, parse_target, scan_references, selector_text,
};

pub use providers::VideoPromptFormat;

use crate::SemanticSnapshot;
use crate::platform_entry::{SemanticModelParameter, SemanticModelSchema};

const FIRST_FRAME: &str = "first-frame";
const LAST_FRAME: &str = "last-frame";
const REFERENCE_IMAGE: &str = "reference-image";
const STYLE_REFERENCE: &str = "style-reference";
const REFERENCE_VIDEO: &str = "reference-video";
const AUDIO_REFERENCE: &str = "audio-reference";
const LIP_SYNC_AUDIO: &str = "lip-sync-audio";
pub(crate) const SPEECH_CUES: [&str; 13] = [
    "says", "said", "speaks", "asks", "whispers", "shouts", "replies", "voiceover", "说", "问",
    "喊", "台词", "旁白",
];

pub type ShotInputCounts = BTreeMap<String, usize>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ShotCapabilityRequirements {
    pub has_first_frame: bool,
    pub has_last_frame: bool,
    pub reference_image_count: usize,
    pub style_reference_count: usize,
    pub reference_video_count: usize,
    pub audio_reference_count: usize,
    pub lip_sync_audio_count: usize,
    pub has_dialogue: bool,
    pub is_chinese_dialogue: bool,
    pub duration_seconds: Option<f64>,
}

impl ShotCapabilityRequirements {
    pub fn from_shot(
        inputs: &ShotInputCounts,
        parameters: &[(String, String)],
        prompt: &str,
    ) -> Self {
        let count = |role: &str| inputs.get(role).copied().unwrap_or_default();
        let lines = spoken_lines(prompt);
        Self {
            has_first_frame: count(FIRST_FRAME) > 0,
            has_last_frame: count(LAST_FRAME) > 0,
            reference_image_count: count(REFERENCE_IMAGE),
            style_reference_count: count(STYLE_REFERENCE),
            reference_video_count: count(REFERENCE_VIDEO),
            audio_reference_count: count(AUDIO_REFERENCE),
            lip_sync_audio_count: count(LIP_SYNC_AUDIO),
            has_dialogue: !lines.is_empty(),
            is_chinese_dialogue: lines.iter().any(|line| line.chars().any(is_han)),
            duration_seconds: shot_duration(parameters),
        }
    }

    fn input_counts(&self) -> [(&'static str, usize); 7] {
        [
            (FIRST_FRAME, usize::from(self.has_first_frame)),
            (LAST_FRAME, usize::from(self.has_last_frame)),
            (REFERENCE_IMAGE, self.reference_image_count),
            (STYLE_REFERENCE, self.style_reference_count),
            (REFERENCE_VIDEO, self.reference_video_count),
            (AUDIO_REFERENCE, self.audio_reference_count),
            (LIP_SYNC_AUDIO, self.lip_sync_audio_count),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModelFit {
    Compatible,
    PartiallyCompatible,
    Incompatible,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ModelFitReason {
    NotAVideoModel,
    InputUnsupported {
        role: String,
    },
    InputLimitExceeded {
        role: String,
        count: usize,
        limit: usize,
    },
    ExclusiveInputs {
        left: String,
        right: String,
    },
    DurationUnsupported {
        seconds: f64,
        supported: String,
    },
    ChineseDialogueNative,
    ChineseDialogueUnverified,
    KeepSceneOnOneModel,
}

impl ModelFitReason {
    pub fn fit(&self) -> ModelFit {
        match self {
            Self::NotAVideoModel | Self::ExclusiveInputs { .. } => ModelFit::Incompatible,
            Self::InputUnsupported { role } if role == FIRST_FRAME || role == LAST_FRAME => {
                ModelFit::Incompatible
            }
            Self::InputUnsupported { .. }
            | Self::InputLimitExceeded { .. }
            | Self::DurationUnsupported { .. }
            | Self::ChineseDialogueUnverified => ModelFit::PartiallyCompatible,
            Self::ChineseDialogueNative | Self::KeepSceneOnOneModel => ModelFit::Compatible,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelFitReport {
    fit: ModelFit,
    reasons: Vec<ModelFitReason>,
}

impl ModelFitReport {
    pub fn fit(&self) -> ModelFit {
        self.fit
    }

    pub fn reasons(&self) -> &[ModelFitReason] {
        &self.reasons
    }
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ModelSwitchLoss {
    InputDropped {
        role: String,
        count: usize,
    },
    InputLimitExceeded {
        role: String,
        previous: Option<usize>,
        limit: usize,
        exceeded_by: usize,
    },
    ExclusiveInputs {
        left: String,
        right: String,
    },
    DurationUnsupported {
        seconds: f64,
        supported: String,
    },
    PromptFormatChanged {
        from: Option<VideoPromptFormat>,
        to: VideoPromptFormat,
    },
}

pub fn explain_model_fit(
    schema: &SemanticModelSchema,
    requirements: &ShotCapabilityRequirements,
) -> ModelFitReport {
    let mut reasons = Vec::new();
    if schema.media_type() != "video" {
        reasons.push(ModelFitReason::NotAVideoModel);
    } else {
        let counts = requirements.input_counts();
        for (role, count) in counts.into_iter().filter(|(_, count)| *count > 0) {
            match input_limit(schema, role) {
                None => reasons.push(ModelFitReason::InputUnsupported {
                    role: role.to_owned(),
                }),
                Some(limit) if count > limit => {
                    reasons.push(ModelFitReason::InputLimitExceeded {
                        role: role.to_owned(),
                        count,
                        limit,
                    });
                }
                Some(_) => {}
            }
        }
        let used = |role: &str| {
            counts
                .iter()
                .any(|(counted, count)| *counted == role && *count > 0)
        };
        reasons.extend(
            exclusive_conflicts(schema, used)
                .into_iter()
                .map(|(left, right)| ModelFitReason::ExclusiveInputs { left, right }),
        );
        if let Some((seconds, supported)) =
            unsupported_duration(schema, requirements.duration_seconds)
        {
            reasons.push(ModelFitReason::DurationUnsupported { seconds, supported });
        }
        if requirements.has_dialogue && requirements.is_chinese_dialogue {
            match prompt_format(schema) {
                VideoPromptFormat::MinimaxH3 => {
                    reasons.push(ModelFitReason::ChineseDialogueNative);
                }
                VideoPromptFormat::GeminiOmni => {
                    reasons.push(ModelFitReason::ChineseDialogueUnverified);
                }
                VideoPromptFormat::Seedance | VideoPromptFormat::Generic => {}
            }
        }
        reasons.push(ModelFitReason::KeepSceneOnOneModel);
    }
    ModelFitReport {
        fit: reasons
            .iter()
            .map(ModelFitReason::fit)
            .max()
            .unwrap_or(ModelFit::Compatible),
        reasons,
    }
}

pub fn diff_model_switch(
    current_schema: Option<&SemanticModelSchema>,
    target_schema: &SemanticModelSchema,
    node_inputs: &ShotInputCounts,
    current_params: &[(String, String)],
) -> Vec<ModelSwitchLoss> {
    let mut losses = Vec::new();
    for (role, count) in node_inputs.iter().filter(|(_, count)| **count > 0) {
        let previous = current_schema.map(|schema| input_limit(schema, role));
        match input_limit(target_schema, role) {
            None if previous != Some(None) => losses.push(ModelSwitchLoss::InputDropped {
                role: role.clone(),
                count: *count,
            }),
            Some(limit)
                if *count > limit && previous.flatten().is_none_or(|previous| previous > limit) =>
            {
                losses.push(ModelSwitchLoss::InputLimitExceeded {
                    role: role.clone(),
                    previous: previous.flatten(),
                    limit,
                    exceeded_by: *count - limit,
                });
            }
            None | Some(_) => {}
        }
    }
    let used = |role: &str| node_inputs.get(role).is_some_and(|count| *count > 0);
    if current_schema.is_none_or(|schema| exclusive_conflicts(schema, used).is_empty()) {
        losses.extend(
            exclusive_conflicts(target_schema, used)
                .into_iter()
                .map(|(left, right)| ModelSwitchLoss::ExclusiveInputs { left, right }),
        );
    }
    let duration = shot_duration(current_params);
    if current_schema.is_none_or(|schema| unsupported_duration(schema, duration).is_none())
        && let Some((seconds, supported)) = unsupported_duration(target_schema, duration)
    {
        losses.push(ModelSwitchLoss::DurationUnsupported { seconds, supported });
    }
    let from = current_schema.map(prompt_format);
    let to = prompt_format(target_schema);
    if from.unwrap_or(VideoPromptFormat::Generic) != to {
        losses.push(ModelSwitchLoss::PromptFormatChanged { from, to });
    }
    losses
}

pub fn shot_input_counts(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    inputs: &[InputBinding],
    prompt: &str,
) -> ShotInputCounts {
    let resolve = |text: &str| {
        let target = parse_target(text).ok()?;
        project_model::resolve_in_scope(snapshot.core(), scope, &target).ok()
    };
    let mut slots = BTreeSet::new();
    let mut explicit_visual_owners = BTreeSet::new();
    for binding in inputs.iter().filter(|input| input.role() != "sequence") {
        let resolved = resolve(binding.target());
        explicit_visual_owners.extend(resolved.iter().flat_map(entity_media_owners));
        let key = resolved.map_or_else(
            || binding.target().to_owned(),
            |resolved| slot_key(&resolved),
        );
        slots.insert((binding.role().to_owned(), key));
    }
    let range = 0..prompt.len();
    let references = scan_references(prompt, std::slice::from_ref(&range))
        .filter_map(|reference| resolve(reference.text()))
        .collect::<Vec<_>>();
    explicit_visual_owners.extend(references.iter().flat_map(entity_media_owners));
    for resolved in &references {
        let shown_explicitly = resolved.target().selector().is_none()
            && resolved
                .media()
                .is_some_and(|media| !media.media_type().is_audio())
            && explicit_visual_owners.contains(resolved.address());
        if !shown_explicitly && let Some(role) = prompt_reference_role(resolved) {
            slots.insert((role.to_owned(), slot_key(resolved)));
        }
    }
    let mut counts = ShotInputCounts::new();
    for (role, _) in slots {
        *counts.entry(role).or_default() += 1;
    }
    counts
}

fn entity_media_owners(resolved: &ResolvedTarget) -> Vec<String> {
    let is_visual_media = resolved.category() == SymbolCategory::Media
        && resolved
            .media()
            .is_some_and(|media| !media.media_type().is_audio());
    let Some(root) = resolved.source_symbol().filter(|_| is_visual_media) else {
        return Vec::new();
    };
    let variant = resolved.target().members().first();
    std::iter::once(root.as_str().to_owned())
        .chain(variant.map(|variant| format!("{}/{}", root.as_str(), variant.as_str())))
        .collect()
}

fn prompt_reference_role(resolved: &ResolvedTarget) -> Option<&'static str> {
    let is_entity = match resolved.category() {
        SymbolCategory::Entity | SymbolCategory::Variant => true,
        SymbolCategory::Media | SymbolCategory::GenerationNode => false,
        _ => return None,
    };
    match resolved.target().selector() {
        Some(
            SelectorValue::Image
            | SelectorValue::First
            | SelectorValue::Last
            | SelectorValue::Time(_)
            | SelectorValue::Frame(_)
            | SelectorValue::Ratio(_),
        ) => return Some(REFERENCE_IMAGE),
        Some(SelectorValue::Output) | None => {}
        Some(_) => return None,
    }
    let media_type = resolved.media().map(|media| media.media_type()).or_else(|| {
        match resolved.generation_kind() {
            Some(GenerationKind::Image) => Some(MediaType::Image),
            Some(GenerationKind::Video) => Some(MediaType::Video),
            Some(GenerationKind::Audio) => Some(MediaType::Audio),
            Some(_) | None => None,
        }
    })?;
    match media_type {
        MediaType::Audio if is_entity => Some(AUDIO_REFERENCE),
        MediaType::Audio => Some(LIP_SYNC_AUDIO),
        MediaType::Video if !is_entity => Some(REFERENCE_VIDEO),
        MediaType::Image | MediaType::Video => Some(REFERENCE_IMAGE),
        _ => None,
    }
}

fn slot_key(resolved: &ResolvedTarget) -> String {
    match resolved.media() {
        Some(media) => match media.selector() {
            Some(selector) if media.media_type().is_video() => {
                format!("{}#{}", media.path(), selector_text(selector))
            }
            Some(_) | None => media.path().to_owned(),
        },
        None => resolved.address().to_owned(),
    }
}

fn prompt_format(schema: &SemanticModelSchema) -> VideoPromptFormat {
    schema
        .prompt_policy()
        .map(|effective| effective.policy.format)
        .unwrap_or_default()
}

fn input_limit(schema: &SemanticModelSchema, role: &str) -> Option<usize> {
    schema
        .input_roles()
        .iter()
        .find(|input| input.role.as_str() == role)
        .map(|input| usize::from(input.maximum))
}

fn exclusive_conflicts(
    schema: &SemanticModelSchema,
    used: impl Fn(&str) -> bool,
) -> Vec<(String, String)> {
    schema
        .exclusive_role_groups()
        .iter()
        .filter_map(|pair| {
            let left = pair.left.iter().find(|role| used(role.as_str()))?;
            let right = pair.right.iter().find(|role| used(role.as_str()))?;
            Some((left.as_str().to_owned(), right.as_str().to_owned()))
        })
        .collect()
}

pub(crate) fn parse_seconds(value: &str) -> Option<f64> {
    value
        .trim()
        .trim_end_matches('s')
        .parse::<f64>()
        .ok()
        .filter(|seconds| seconds.is_finite())
}

fn shot_duration(parameters: &[(String, String)]) -> Option<f64> {
    parameters
        .iter()
        .find(|(name, _)| name == "duration")
        .and_then(|(_, value)| parse_seconds(value))
}

fn unsupported_duration(
    schema: &SemanticModelSchema,
    seconds: Option<f64>,
) -> Option<(f64, String)> {
    let seconds = seconds?;
    let parameter = schema
        .parameters()
        .iter()
        .find(|parameter| parameter.key() == "duration")?;
    let choices = parameter
        .allowed_values()
        .iter()
        .filter_map(|value| parse_seconds(value))
        .collect::<Vec<_>>();
    let supported = if choices.is_empty() {
        parameter.minimum().is_none_or(|minimum| seconds >= minimum)
            && parameter.maximum().is_none_or(|maximum| seconds <= maximum)
    } else {
        choices.contains(&seconds)
    };
    (!supported).then(|| (seconds, duration_label(parameter, &choices)))
}

fn duration_label(parameter: &SemanticModelParameter, choices: &[f64]) -> String {
    if !choices.is_empty() {
        return choices
            .iter()
            .map(f64::to_string)
            .collect::<Vec<_>>()
            .join(" / ");
    }
    match (parameter.minimum(), parameter.maximum()) {
        (Some(minimum), Some(maximum)) => format!("{minimum}–{maximum}"),
        (Some(minimum), None) => format!("≥ {minimum}"),
        (None, Some(maximum)) => format!("≤ {maximum}"),
        (None, None) => String::new(),
    }
}

fn spoken_lines(prompt: &str) -> Vec<&str> {
    let tagged = prompt
        .split("<d>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</d>"))
        .map(|(line, _)| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    if !tagged.is_empty() {
        return tagged;
    }
    prompt
        .lines()
        .filter(|line| SPEECH_CUES.iter().any(|cue| line.contains(cue)))
        .flat_map(quoted_spans)
        .collect()
}

pub(crate) fn quoted_spans(line: &str) -> Vec<&str> {
    let mut spans = line.split('"').skip(1).step_by(2).collect::<Vec<_>>();
    for (open, close) in [('“', '”'), ('「', '」')] {
        spans.extend(
            line.split(open)
                .skip(1)
                .filter_map(|rest| rest.split_once(close))
                .map(|(span, _)| span),
        );
    }
    spans.retain(|span| !span.trim().is_empty());
    spans
}

fn is_han(character: char) -> bool {
    matches!(character, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    use std::sync::Arc;

    use project_model::{NodeKey, SymbolId};
    use providers::{
        InputRoleSpec, MediaType as ProviderMediaType, ModelParameterSchema, ParameterSpec,
        ParameterValueType, ProviderDescriptor, ProviderModel, ProviderModelType, ReferenceRole,
    };
    use workspace::WorkspacePath;

    use super::*;
    use crate::NewSemanticProject;
    use crate::test_support::{ScriptedMediaProvider, TestAppHarness};

    fn video_schema(
        provider: &str,
        model: &str,
        roles: &[(ReferenceRole, u16)],
        maximum_seconds: i64,
    ) -> ModelParameterSchema {
        roles.iter().fold(
            ModelParameterSchema::new(provider, model, model, ProviderMediaType::Video)
                .with_parameter(ParameterSpec::new(
                    "duration",
                    ParameterValueType::Integer {
                        minimum: Some(3),
                        maximum: Some(maximum_seconds),
                    },
                )),
            |schema, (role, maximum)| schema.with_input_role(InputRoleSpec::new(*role, *maximum)),
        )
    }

    async fn start() -> (TestAppHarness, SemanticModelSchema, SemanticModelSchema) {
        let harness = TestAppHarness::start().await.expect("harness");
        let handle = harness.handle();
        let directory = harness.data_directory().join("project");
        std::fs::create_dir_all(&directory).expect("project directory");
        handle
            .create_semantic_project(NewSemanticProject::new(directory, "Models"))
            .await
            .expect("create project");
        let media = |id: &str| format!("media/imports/{id}.png");
        let entity = |id: &str| {
            format!(
                "<entity id=\"{id}\" kind=\"character\" name=\"{id}\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>Rain</desc>\n    <media id=\"front\" src=\"{}\" name=\"Front\" />\n  </variant>\n</entity>\n",
                media(id)
            )
        };
        for (path, text) in [
            (
                "canvases/main/nodes/shot.xml",
                "<video-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"minimax\" model=\"minimax-h3\" duration=\"12\" />\n  <prompt>Rain.</prompt>\n</video-gen>\n".to_owned(),
            ),
            ("entities/lin.xml", entity("lin")),
            ("entities/zhou.xml", entity("zhou")),
        ] {
            let path = WorkspacePath::parse(path).expect("path");
            handle
                .write_project_file(&path, &text, None)
                .await
                .expect("write source");
        }
        handle
            .refresh_semantic_snapshot()
            .await
            .expect("refresh snapshot");
        for schema in [
            video_schema(
                "minimax",
                "minimax-h3",
                &[
                    (ReferenceRole::FirstFrame, 1),
                    (ReferenceRole::LastFrame, 1),
                    (ReferenceRole::ReferenceImage, 9),
                    (ReferenceRole::AudioReference, 3),
                ],
                15,
            ),
            video_schema(
                "google",
                "gemini-omni",
                &[
                    (ReferenceRole::FirstFrame, 1),
                    (ReferenceRole::LastFrame, 1),
                    (ReferenceRole::ReferenceImage, 6),
                ],
                10,
            ),
        ] {
            let mut descriptor =
                ProviderDescriptor::new(&schema.provider_id, &schema.provider_id, "1.0.0");
            descriptor.requires_secret = false;
            descriptor.models = vec![ProviderModel::new(
                &schema.model,
                &schema.model,
                ProviderModelType::Video,
            )];
            harness.install_media_provider(Arc::new(
                ScriptedMediaProvider::new(descriptor).with_schema(schema),
            ));
        }
        let node = NodeKey::new(scope(), SymbolId::parse("shot").expect("shot"));
        let minimax = handle
            .semantic_model_schema_for(node.clone(), "minimax".to_owned(), "minimax-h3".to_owned())
            .await
            .expect("minimax schema");
        let omni = handle
            .semantic_model_schema_for(node, "google".to_owned(), "gemini-omni".to_owned())
            .await
            .expect("omni schema");
        (harness, minimax, omni)
    }

    fn scope() -> SymbolScope {
        SymbolScope::Canvas(SymbolId::parse("main").expect("main"))
    }

    fn counts(entries: &[(&str, usize)]) -> ShotInputCounts {
        entries
            .iter()
            .map(|(role, count)| ((*role).to_owned(), *count))
            .collect()
    }

    fn duration(seconds: &str) -> Vec<(String, String)> {
        vec![("duration".to_owned(), seconds.to_owned())]
    }

    #[tokio::test]
    async fn fit_reports_and_switch_losses_follow_the_model_schemas() {
        let (harness, minimax, omni) = start().await;
        let shot = counts(&[(REFERENCE_IMAGE, 8), (AUDIO_REFERENCE, 1)]);
        let requirements = ShotCapabilityRequirements::from_shot(
            &shot,
            &duration("12"),
            "The woman says, <d>[Chinese] 末班车走了。</d>",
        );
        let report = explain_model_fit(&minimax, &requirements);
        assert_eq!(report.fit(), ModelFit::Compatible);
        assert_eq!(
            report.reasons(),
            [
                ModelFitReason::ChineseDialogueNative,
                ModelFitReason::KeepSceneOnOneModel,
            ]
        );
        let report = explain_model_fit(&omni, &requirements);
        assert_eq!(report.fit(), ModelFit::PartiallyCompatible);
        assert_eq!(
            report.reasons(),
            [
                ModelFitReason::InputLimitExceeded {
                    role: REFERENCE_IMAGE.to_owned(),
                    count: 8,
                    limit: 6,
                },
                ModelFitReason::InputUnsupported {
                    role: AUDIO_REFERENCE.to_owned(),
                },
                ModelFitReason::DurationUnsupported {
                    seconds: 12.0,
                    supported: "3–10".to_owned(),
                },
                ModelFitReason::ChineseDialogueUnverified,
                ModelFitReason::KeepSceneOnOneModel,
            ]
        );
        assert_eq!(
            diff_model_switch(Some(&minimax), &omni, &shot, &duration("12")),
            [
                ModelSwitchLoss::InputDropped {
                    role: AUDIO_REFERENCE.to_owned(),
                    count: 1,
                },
                ModelSwitchLoss::InputLimitExceeded {
                    role: REFERENCE_IMAGE.to_owned(),
                    previous: Some(9),
                    limit: 6,
                    exceeded_by: 2,
                },
                ModelSwitchLoss::DurationUnsupported {
                    seconds: 12.0,
                    supported: "3–10".to_owned(),
                },
                ModelSwitchLoss::PromptFormatChanged {
                    from: Some(VideoPromptFormat::MinimaxH3),
                    to: VideoPromptFormat::GeminiOmni,
                },
            ]
        );
        assert!(diff_model_switch(Some(&minimax), &minimax, &shot, &duration("12")).is_empty());
        harness.install_media_provider(Arc::new(
            ScriptedMediaProvider::new({
                let mut descriptor = ProviderDescriptor::new("studio", "studio", "1.0.0");
                descriptor.requires_secret = false;
                descriptor.models = vec![ProviderModel::new(
                    "night-shift",
                    "night-shift",
                    ProviderModelType::Video,
                )];
                descriptor
            })
            .with_schema(
                video_schema("studio", "night-shift", &[], 15).with_prompt_policy(
                    providers::PromptPolicy::new(
                        VideoPromptFormat::GeminiOmni,
                        providers::PromptLanguage::English,
                        providers::ReferenceExpansion::EnglishAnchor,
                        providers::ServerRewrite::Unknown,
                    ),
                ),
            ),
        ));
        let alias = harness
            .handle()
            .semantic_model_schema_for(
                NodeKey::new(scope(), SymbolId::parse("shot").expect("shot")),
                "studio".to_owned(),
                "night-shift".to_owned(),
            )
            .await
            .expect("alias schema");
        assert_eq!(
            diff_model_switch(Some(&minimax), &alias, &counts(&[]), &duration("12")),
            [ModelSwitchLoss::PromptFormatChanged {
                from: Some(VideoPromptFormat::MinimaxH3),
                to: VideoPromptFormat::GeminiOmni,
            }]
        );
        assert_eq!(
            diff_model_switch(
                Some(&omni),
                &minimax,
                &counts(&[(REFERENCE_IMAGE, 6)]),
                &duration("8"),
            ),
            [ModelSwitchLoss::PromptFormatChanged {
                from: Some(VideoPromptFormat::GeminiOmni),
                to: VideoPromptFormat::MinimaxH3,
            }]
        );
        let unsupported = counts(&[(STYLE_REFERENCE, 1), (LIP_SYNC_AUDIO, 1)]);
        let report = explain_model_fit(
            &minimax,
            &ShotCapabilityRequirements::from_shot(&unsupported, &[], ""),
        );
        assert_eq!(report.fit(), ModelFit::PartiallyCompatible);
        assert_eq!(
            report.reasons(),
            [
                ModelFitReason::InputUnsupported {
                    role: STYLE_REFERENCE.to_owned(),
                },
                ModelFitReason::InputUnsupported {
                    role: LIP_SYNC_AUDIO.to_owned(),
                },
                ModelFitReason::KeepSceneOnOneModel,
            ]
        );
        let mixed = counts(&[(FIRST_FRAME, 1), (REFERENCE_IMAGE, 1)]);
        assert_eq!(
            explain_model_fit(
                &omni,
                &ShotCapabilityRequirements::from_shot(&mixed, &[], "")
            )
            .fit(),
            ModelFit::Incompatible
        );
        assert_eq!(
            explain_model_fit(
                &minimax,
                &ShotCapabilityRequirements::from_shot(
                    &counts(&[(FIRST_FRAME, 1), (AUDIO_REFERENCE, 1)]),
                    &[],
                    ""
                )
            )
            .fit(),
            ModelFit::Incompatible
        );
        assert!(
            diff_model_switch(None, &omni, &mixed, &[]).contains(
                &ModelSwitchLoss::ExclusiveInputs {
                    left: FIRST_FRAME.to_owned(),
                    right: REFERENCE_IMAGE.to_owned(),
                }
            )
        );
        assert!(
            !diff_model_switch(Some(&minimax), &omni, &mixed, &[])
                .iter()
                .any(|loss| matches!(loss, ModelSwitchLoss::ExclusiveInputs { .. }))
        );
        harness.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn prompt_references_count_once_with_the_bound_inputs() {
        let (harness, _, _) = start().await;
        let snapshot = harness.handle().semantic_snapshot().expect("snapshot");
        let bound = |role: &str, target: &str| InputBinding::new(role, target);
        let count = |inputs: &[InputBinding], prompt: &str| {
            shot_input_counts(&snapshot, &scope(), inputs, prompt)
        };
        assert_eq!(
            count(
                &[bound(REFERENCE_IMAGE, "lin")],
                "@{lin#image} meets @{zhou}; @{zhou#desc} waits.",
            ),
            counts(&[(REFERENCE_IMAGE, 2)])
        );
        assert_eq!(
            count(&[bound(FIRST_FRAME, "lin")], "@{zhou} walks."),
            counts(&[(FIRST_FRAME, 1), (REFERENCE_IMAGE, 1)])
        );
        assert_eq!(
            count(
                &[bound(FIRST_FRAME, "lin/default/front")],
                "@{lin} speaks over @{media:imports/line.mp3}.",
            ),
            counts(&[(FIRST_FRAME, 1), (LIP_SYNC_AUDIO, 1)])
        );
        harness.shutdown().await.expect("shutdown");
    }

    #[test]
    fn spoken_lines_ignore_quoted_signs() {
        assert_eq!(spoken_lines("A red neon sign reading \"营业中\"."), [""; 0]);
        assert_eq!(
            spoken_lines("The woman says, \"走吧。\""),
            ["走吧。"]
        );
        assert_eq!(spoken_lines("林晓说：“走吧。”"), ["走吧。"]);
    }
}
