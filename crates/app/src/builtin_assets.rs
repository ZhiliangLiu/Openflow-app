use crate::template_catalog::TemplateKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuiltinSkillCategory {
    Protocol,
    Creative,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BuiltinSkill {
    pub(crate) name: &'static str,
    pub(crate) display_name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) category: BuiltinSkillCategory,
    pub(crate) location: &'static str,
    pub(crate) content: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BuiltinTemplate {
    pub(crate) id: &'static str,
    pub(crate) display_name: &'static str,
    pub(crate) kind: TemplateKind,
    pub(crate) description: &'static str,
    pub(crate) content: &'static str,
}

const BUILTIN_SKILLS: &[BuiltinSkill] = &[
    BuiltinSkill {
        name: "protocol/entity",
        display_name: "Entity XML protocol",
        description: "Openflow V3 entity XML schema in the global Library under entities/**/*.xml: kinds, variants, media bindings, aliases, and validation rules.",
        category: BuiltinSkillCategory::Protocol,
        location: "builtin://skills/protocol/entity/SKILL.md",
        content: include_str!("../../../resources/skills/protocol/entity/SKILL.md"),
    },
    BuiltinSkill {
        name: "protocol/gen-node",
        display_name: "Generation node XML protocol",
        description: "Openflow V3 generation node XML schema for canvases/<canvas>/nodes/<id>.xml and Inspector scratch nodes: text-gen, image-gen, video-gen, audio-gen, params, inputs, prompt, and markers.",
        category: BuiltinSkillCategory::Protocol,
        location: "builtin://skills/protocol/gen-node/SKILL.md",
        content: include_str!("../../../resources/skills/protocol/gen-node/SKILL.md"),
    },
    BuiltinSkill {
        name: "protocol/doc",
        display_name: "Document Markdown protocol",
        description: "Openflow V3 document format under docs/**/*.md: YAML front matter, symbol IDs, heading anchors, and scope-aware references.",
        category: BuiltinSkillCategory::Protocol,
        location: "builtin://skills/protocol/doc/SKILL.md",
        content: include_str!("../../../resources/skills/protocol/doc/SKILL.md"),
    },
    BuiltinSkill {
        name: "protocol/mentions",
        display_name: "Mentions and selectors protocol",
        description: "Openflow V3 semantic reference syntax @{...}, selectors, scope rules, and fixes for scope diagnostics.",
        category: BuiltinSkillCategory::Protocol,
        location: "builtin://skills/protocol/mentions/SKILL.md",
        content: include_str!("../../../resources/skills/protocol/mentions/SKILL.md"),
    },
    BuiltinSkill {
        name: "protocol/canvas",
        display_name: "Canvas V3 view protocol",
        description: "Openflow V3 pure-view canvas under canvases/<canvas>/canvas.json: layout entries, free-form nodes, canvas tools, and derived generation cards.",
        category: BuiltinSkillCategory::Protocol,
        location: "builtin://skills/protocol/canvas/SKILL.md",
        content: include_str!("../../../resources/skills/protocol/canvas/SKILL.md"),
    },
    BuiltinSkill {
        name: "protocol/manifest",
        display_name: "Project manifest protocol",
        description: "Openflow V3 project manifest schema in openflow.toml: schema_version, metadata, creative_defaults, and model_defaults.",
        category: BuiltinSkillCategory::Protocol,
        location: "builtin://skills/protocol/manifest/SKILL.md",
        content: include_str!("../../../resources/skills/protocol/manifest/SKILL.md"),
    },
    BuiltinSkill {
        name: "workflow",
        display_name: "Video production workflow",
        description: "Turn an idea, novel, script, or assignment into a video, from the brief to delivery. Use whenever the user asks to start or continue a video, short drama, comic drama, animation, or film, even from a rough idea: \"make a short film\", \"turn this novel into a series\", \"turn this novel into a comic drama\", \"pick up this storyboard\", \"continue this episode\". Pure conversation and skill maintenance do not start production.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/workflow/SKILL.md",
        content: include_str!("../../../resources/skills/workflow/SKILL.md"),
    },
    BuiltinSkill {
        name: "asset-design",
        display_name: "Asset design",
        description: "Extract, define, and maintain reusable Library entities (character, location, prop, style, voice) under entities/**/*.xml and their reference-sheet nodes, including recognizable character/location/prop/style design rules. Use for \"create a character sheet\", \"design this character/location/prop\", \"add a costume or injury variant\", \"lock the project visual style\", or \"extract assets from the script\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/asset-design/SKILL.md",
        content: include_str!("../../../resources/skills/asset-design/SKILL.md"),
    },
    BuiltinSkill {
        name: "storyboard-shot",
        display_name: "Storyboard and shot design",
        description: "Break scripts into shot tables in docs/ and materialize approved shots as generation nodes on a canvas. Use for \"create a storyboard\", \"break this script into shots\", \"write a shot list\", or \"turn approved shots into canvas nodes\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/storyboard-shot/SKILL.md",
        content: include_str!("../../../resources/skills/storyboard-shot/SKILL.md"),
    },
    BuiltinSkill {
        name: "video-prompting",
        display_name: "Video prompt syntax",
        description: "Write and edit video generation prompts across Seedance, MiniMax H3, and other video models, dependent-shot drafting, AI motion/performance rules, and free local title cards (openflow-local/title-card). Use for \"write a video prompt\", \"format for Seedance or MiniMax H3\", \"make a title card or intertitle\", or \"edit this clip prompt\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/video-prompting/SKILL.md",
        content: include_str!("../../../resources/skills/video-prompting/SKILL.md"),
    },
    BuiltinSkill {
        name: "image-prompting",
        display_name: "Image prompt writing",
        description: "Write and minimally edit image generation prompts with Openflow @{...} references, selector/role binding, literal visual phrasing, and multi-reference first-frame composition. Use in prompt-help or when asked to \"write an image prompt\", \"compose a first frame\", \"combine these references\", or \"refine this image prompt\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/image-prompting/SKILL.md",
        content: include_str!("../../../resources/skills/image-prompting/SKILL.md"),
    },
    BuiltinSkill {
        name: "long-video-chaining",
        display_name: "Long video chaining & continuity",
        description: "Chain multi-segment long takes exceeding a model's single-generation cap: per-clip first-frame vs reference-image decisions, clean handover frames, anti-drift keyframe re-anchoring, and sequence ordering. Use for \"long take\", \"stitch long video\", \"over 15 seconds\", \"one continuous take\", \"continue the previous video\", \"keep the character from drifting\", or \"chain video clips\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/long-video-chaining/SKILL.md",
        content: include_str!("../../../resources/skills/long-video-chaining/SKILL.md"),
    },
    BuiltinSkill {
        name: "project-migration",
        display_name: "Project migration guide",
        description: "Migrate a legacy project into a new semantic Openflow project during a supervised migration turn. Use when the app opens this session for a legacy project, or when a user hands this guide to an external agent that can read the legacy directory and write a new project. Covers the read-only legacy source, Library entities and docs, V3 canvases and nodes, media import, the migration report, and finish checks.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/project-migration/SKILL.md",
        content: include_str!("../../../resources/skills/project-migration/SKILL.md"),
    },
    BuiltinSkill {
        name: "template-authoring",
        display_name: "Create template",
        description: "Turn a repeated writing or prompting pattern into a reusable project template saved under .agents/templates. Use for \"save this as a template\", \"create a reusable template\", or \"make a lighting/framing preset\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/template-authoring/SKILL.md",
        content: include_str!("../../../resources/skills/template-authoring/SKILL.md"),
    },
    BuiltinSkill {
        name: "visual-review",
        display_name: "Visual review",
        description: "Inspect actual reference images, video clip frames, and generated outputs with view_reference to assign visual roles, resolve conflicts, sample handover frames, verify opening stills, and diagnose targeted repairs. Use for \"check this image or shot\", \"inspect the references\", \"check if the face drifted\", \"pick a clean handover frame\", or \"review before adopting\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/visual-review/SKILL.md",
        content: include_str!("../../../resources/skills/visual-review/SKILL.md"),
    },
    BuiltinSkill {
        name: "shot-craft",
        display_name: "Shot craft",
        description: "Apply AI-generation-specific visual craft for framing, scale, perspective, camera axes, three-layer lighting and color, blocking, natural motion, and observable performance. Use for \"fix scale or perspective\", \"match lighting across references\", \"plan camera angle or blocking\", or \"make the action and expression read clearly\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/shot-craft/SKILL.md",
        content: include_str!("../../../resources/skills/shot-craft/SKILL.md"),
    },
    BuiltinSkill {
        name: "continuity",
        display_name: "Shot & narrative continuity",
        description: "Track cross-scene story events, persistent and temporary character/prop states, adjacent-shot handover matching, reverse-angle reprojection, and actual-footage-versus-intent reconciliation. Use for \"check continuity\", \"match the previous shot\", \"track wardrobe or injury state across scenes\", or \"reconcile adopted footage with the script\".",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/continuity/SKILL.md",
        content: include_str!("../../../resources/skills/continuity/SKILL.md"),
    },
];

const BUILTIN_TEMPLATES: &[BuiltinTemplate] = &[
    BuiltinTemplate {
        id: "character/profile",
        display_name: "Character profile",
        kind: TemplateKind::Drafting,
        description: "Structured realistic character face, body, default outfit and personality skeleton for entity <desc>.",
        content: include_str!("../../../resources/templates/character/profile.md"),
    },
    BuiltinTemplate {
        id: "character/variant-state",
        display_name: "Character variant state",
        kind: TemplateKind::Drafting,
        description: "Delta skeleton for costume, age, or injury variants of an existing character.",
        content: include_str!("../../../resources/templates/character/variant-state.md"),
    },
    BuiltinTemplate {
        id: "location/scene-design",
        display_name: "Location scene design",
        kind: TemplateKind::Drafting,
        description: "Spatial layout, architecture, materials, and lighting skeleton for location entities.",
        content: include_str!("../../../resources/templates/location/scene-design.md"),
    },
    BuiltinTemplate {
        id: "prop/design",
        display_name: "Prop design",
        kind: TemplateKind::Drafting,
        description: "Shape, scale, material, and marking skeleton for story-critical prop entities.",
        content: include_str!("../../../resources/templates/prop/design.md"),
    },
    BuiltinTemplate {
        id: "style/art-direction",
        display_name: "Global art direction",
        kind: TemplateKind::Drafting,
        description: "Project-wide visual style skeleton for style entities.",
        content: include_str!("../../../resources/templates/style/art-direction.md"),
    },
    BuiltinTemplate {
        id: "voice/profile",
        display_name: "Voice profile",
        kind: TemplateKind::Drafting,
        description: "Speaker timbre, pacing, and delivery skeleton for voice entities.",
        content: include_str!("../../../resources/templates/voice/profile.md"),
    },
    BuiltinTemplate {
        id: "doc/script-scene",
        display_name: "Script scene",
        kind: TemplateKind::Drafting,
        description: "Standard screenplay scene format with visible actions and dialogue.",
        content: include_str!("../../../resources/templates/doc/script-scene.md"),
    },
    BuiltinTemplate {
        id: "doc/storyboard-table",
        display_name: "Storyboard table",
        kind: TemplateKind::Drafting,
        description: "Structured shot breakdown table for docs/*.md.",
        content: include_str!("../../../resources/templates/doc/storyboard-table.md"),
    },
    BuiltinTemplate {
        id: "doc/idea-bank",
        display_name: "Idea bank",
        kind: TemplateKind::Drafting,
        description: "Parking list for sharp or risky ideas cut in review, revisited once before locking.",
        content: include_str!("../../../resources/templates/doc/idea-bank.md"),
    },
    BuiltinTemplate {
        id: "portrait/front-closeup",
        display_name: "Front portrait close-up",
        kind: TemplateKind::Fragment,
        description: "Clean front-facing head portrait framing preset for character reference images.",
        content: include_str!("../../../resources/templates/portrait/front-closeup.md"),
    },
    BuiltinTemplate {
        id: "sheet/character-turnaround",
        display_name: "Character turnaround sheet",
        kind: TemplateKind::Fragment,
        description: "Horizontal four-view character reference sheet preset.",
        content: include_str!("../../../resources/templates/sheet/character-turnaround.md"),
    },
    BuiltinTemplate {
        id: "sheet/prop-2x2",
        display_name: "Prop 2x2 reference sheet",
        kind: TemplateKind::Fragment,
        description: "2x2 multi-angle prop reference sheet preset.",
        content: include_str!("../../../resources/templates/sheet/prop-2x2.md"),
    },
    BuiltinTemplate {
        id: "framing/location-establishing",
        display_name: "Location establishing shot",
        kind: TemplateKind::Fragment,
        description: "3/4 wide spatial establishing view preset for empty location reference images.",
        content: include_str!("../../../resources/templates/framing/location-establishing.md"),
    },
    BuiltinTemplate {
        id: "lighting/studio-neutral",
        display_name: "Studio neutral lighting",
        kind: TemplateKind::Fragment,
        description: "Even, color-accurate studio softbox lighting preset for asset references.",
        content: include_str!("../../../resources/templates/lighting/studio-neutral.md"),
    },
    BuiltinTemplate {
        id: "lighting/cinematic-mood",
        display_name: "Cinematic mood lighting",
        kind: TemplateKind::Fragment,
        description: "Directional key and rim lighting preset for narrative keyframes.",
        content: include_str!("../../../resources/templates/lighting/cinematic-mood.md"),
    },
];

#[derive(Clone, Copy, Debug)]
pub(crate) struct BuiltinReference {
    pub(crate) skill: &'static str,
    pub(crate) path: &'static str,
    pub(crate) content: &'static str,
}

macro_rules! builtin_reference {
    ($skill:literal, $path:literal) => {
        BuiltinReference {
            skill: $skill,
            path: $path,
            content: include_str!(concat!("../../../resources/skills/", $skill, "/", $path)),
        }
    };
}

const BUILTIN_SKILL_REFERENCES: &[BuiltinReference] = &[
    builtin_reference!("video-prompting", "references/title-card.md"),
    builtin_reference!("workflow", "references/globalStyle.md"),
    builtin_reference!("workflow", "references/methods/actingAndMovement.md"),
    builtin_reference!("workflow", "references/methods/assetDesign.md"),
    builtin_reference!("workflow", "references/methods/canvasAndDelivery.md"),
    builtin_reference!("workflow", "references/methods/formatRules/assets.md"),
    builtin_reference!("workflow", "references/methods/formatRules/geminiOmni.md"),
    builtin_reference!("workflow", "references/methods/formatRules/generic.md"),
    builtin_reference!("workflow", "references/methods/formatRules/minimaxH3.md"),
    builtin_reference!("workflow", "references/methods/formatRules/script.md"),
    builtin_reference!("workflow", "references/methods/formatRules/seedance.md"),
    builtin_reference!("workflow", "references/methods/generationAndRevision.md"),
    builtin_reference!("workflow", "references/methods/lightingAndColor.md"),
    builtin_reference!("workflow", "references/methods/novelAdaptation.md"),
    builtin_reference!("workflow", "references/methods/promptWriting.md"),
    builtin_reference!("workflow", "references/methods/scriptsAndNarration.md"),
    builtin_reference!("workflow", "references/methods/segmentationAndAssembly.md"),
    builtin_reference!("workflow", "references/methods/shotDesign.md"),
    builtin_reference!("workflow", "references/methods/sound.md"),
    builtin_reference!("workflow", "references/methods/storyDevelopment.md"),
    builtin_reference!("workflow", "references/preferences.md"),
    builtin_reference!("workflow", "references/responseStyle.md"),
    builtin_reference!(
        "workflow",
        "references/sop/documentariesAndEvents/annualEventRecap.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/documentariesAndEvents/eventOpening.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/documentariesAndEvents/personalDocumentary.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/documentariesAndEvents/processDocumentary.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/documentariesAndEvents/travelDocumentary.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/documentariesAndEvents/weddingDocumentary.md"
    ),
    builtin_reference!("workflow", "references/sop/ecommerceAds/brandAds.md"),
    builtin_reference!("workflow", "references/sop/ecommerceAds/feedAds.md"),
    builtin_reference!("workflow", "references/sop/ecommerceAds/livestreamClips.md"),
    builtin_reference!(
        "workflow",
        "references/sop/ecommerceAds/productRecommendation.md"
    ),
    builtin_reference!("workflow", "references/sop/ecommerceAds/productVideo.md"),
    builtin_reference!("workflow", "references/sop/ecommerceAds/salesPitch.md"),
    builtin_reference!(
        "workflow",
        "references/sop/educationalVideos/courseVideo.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/educationalVideos/filmCommentary.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/educationalVideos/interviewPodcast.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/educationalVideos/lectureClips.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/educationalVideos/scienceExplainer.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/educationalVideos/skillTutorial.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/foodAndLifestyle/cookingVideo.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/foodAndLifestyle/lifestyleVlog.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/foodAndLifestyle/productUnboxing.md"
    ),
    builtin_reference!("workflow", "references/sop/foodAndLifestyle/venueVisit.md"),
    builtin_reference!(
        "workflow",
        "references/sop/gamingAndAnime/characterShort.md"
    ),
    builtin_reference!("workflow", "references/sop/gamingAndAnime/fanEdit.md"),
    builtin_reference!("workflow", "references/sop/gamingAndAnime/gamePromo.md"),
    builtin_reference!("workflow", "references/sop/gamingAndAnime/gameplayEdit.md"),
    builtin_reference!(
        "workflow",
        "references/sop/musicAndMotion/animatedPoster.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/musicAndMotion/beatSyncedMontage.md"
    ),
    builtin_reference!("workflow", "references/sop/musicAndMotion/lyricVideo.md"),
    builtin_reference!("workflow", "references/sop/musicAndMotion/musicVideo.md"),
    builtin_reference!("workflow", "references/sop/musicAndMotion/titleSequence.md"),
    builtin_reference!("workflow", "references/sop/musicAndMotion/trailer.md"),
    builtin_reference!(
        "workflow",
        "references/sop/promotionalVideos/cityTourism.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/promotionalVideos/companyPromo.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/promotionalVideos/governmentPromo.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/promotionalVideos/productPromo.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/promotionalVideos/publicServicePromo.md"
    ),
    builtin_reference!(
        "workflow",
        "references/sop/promotionalVideos/recruitmentPromo.md"
    ),
    builtin_reference!("workflow", "references/sop/shortDrama/aiComicDrama.md"),
    builtin_reference!("workflow", "references/sop/shortDrama/episodicSitcom.md"),
    builtin_reference!("workflow", "references/sop/shortDrama/interactiveDrama.md"),
    builtin_reference!("workflow", "references/sop/shortDrama/landscapeDrama.md"),
    builtin_reference!("workflow", "references/sop/shortDrama/motionComic.md"),
    builtin_reference!("workflow", "references/sop/shortDrama/portraitDrama.md"),
    builtin_reference!(
        "workflow",
        "references/sop/sportsAndEvents/eventHighlights.md"
    ),
    builtin_reference!("workflow", "references/sop/sportsAndEvents/eventPreview.md"),
    builtin_reference!("workflow", "references/sop/sportsAndEvents/fanSupport.md"),
    builtin_reference!(
        "workflow",
        "references/sop/sportsAndEvents/sportsTutorial.md"
    ),
    builtin_reference!("workflow", "references/sopRouting.md"),
];

pub(crate) fn builtin_skills() -> &'static [BuiltinSkill] {
    BUILTIN_SKILLS
}

pub(crate) fn find_builtin_skill_reference(
    skill: &str,
    path: &str,
) -> Option<&'static BuiltinReference> {
    BUILTIN_SKILL_REFERENCES
        .iter()
        .find(|reference| reference.skill == skill && reference.path == path)
}

/// Ends the part of a format file that prompt help injects. Chat sessions read the whole file.
pub(crate) const PROMPT_HELP_FORMAT_CUTOFF: &str = "<!-- openflow:prompt-help-cutoff -->";

/// A format file up to this many bytes is injected whole and needs no cutoff marker.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "only tests compare format file sizes with it")
)]
pub(crate) const PROMPT_HELP_FORMAT_SPLIT_THRESHOLD: usize = 8_192;

pub(crate) fn format_rule_for_prompt_help(reference_path: &str) -> Option<&'static str> {
    let content = find_builtin_skill_reference("workflow", reference_path)?.content;
    Some(
        content
            .split_once(PROMPT_HELP_FORMAT_CUTOFF)
            .map_or(content, |(front, _)| front.trim()),
    )
}

pub(crate) fn video_format_reference_for_model(
    family: &str,
    model: &str,
    provider: &str,
) -> &'static str {
    // The model decides first, because a provider named after one model can also host others.
    for name in [format!("{family} {model}"), provider.to_owned()] {
        let name = name.to_lowercase();
        let matches = |needles: &[&str]| needles.iter().any(|needle| name.contains(needle));
        if matches(&["gemini-omni", "gemini_omni"]) {
            return "references/methods/formatRules/geminiOmni.md";
        }
        if matches(&["seedance"]) {
            return "references/methods/formatRules/seedance.md";
        }
        if matches(&["minimax", "hailuo", "h3"]) {
            return "references/methods/formatRules/minimaxH3.md";
        }
        // A known model without a format file must not take its format from the provider name.
        if matches(&["veo", "kling"]) {
            break;
        }
    }
    "references/methods/formatRules/generic.md"
}

pub(crate) fn find_builtin_skill(name: &str) -> Option<&'static BuiltinSkill> {
    BUILTIN_SKILLS.iter().find(|skill| skill.name == name)
}

pub(crate) fn is_protocol_skill(name: &str) -> bool {
    name.starts_with("protocol/")
}

pub(crate) fn builtin_templates() -> &'static [BuiltinTemplate] {
    BUILTIN_TEMPLATES
}

pub(crate) fn find_builtin_template(id: &str) -> Option<&'static BuiltinTemplate> {
    BUILTIN_TEMPLATES.iter().find(|template| template.id == id)
}

#[cfg(test)]
mod tests {
    use super::{
        BuiltinSkillCategory, PROMPT_HELP_FORMAT_CUTOFF, PROMPT_HELP_FORMAT_SPLIT_THRESHOLD,
        find_builtin_skill, find_builtin_skill_reference, format_rule_for_prompt_help,
        video_format_reference_for_model,
    };

    const GENERIC: &str = "references/methods/formatRules/generic.md";
    const GEMINI_OMNI: &str = "references/methods/formatRules/geminiOmni.md";
    const MINIMAX_H3: &str = "references/methods/formatRules/minimaxH3.md";
    const SEEDANCE: &str = "references/methods/formatRules/seedance.md";

    #[test]
    fn small_format_files_reach_prompt_help_whole() {
        for (path, limit) in [
            (GENERIC, 5_000),
            (GEMINI_OMNI, PROMPT_HELP_FORMAT_SPLIT_THRESHOLD),
        ] {
            let content = find_builtin_skill_reference("workflow", path)
                .expect("registered format file")
                .content;
            assert!(content.len() <= limit, "{path}: {} bytes", content.len());
            assert_eq!(format_rule_for_prompt_help(path), Some(content));
        }
        assert_eq!(format_rule_for_prompt_help("references/missing.md"), None);
    }

    #[test]
    fn minimax_h3_front_half_carries_the_prompt_essentials() {
        let content = find_builtin_skill_reference("workflow", MINIMAX_H3)
            .expect("registered format file")
            .content;
        assert!(content.len() > PROMPT_HELP_FORMAT_SPLIT_THRESHOLD);
        assert_eq!(content.matches(PROMPT_HELP_FORMAT_CUTOFF).count(), 1);
        let front = format_rule_for_prompt_help(MINIMAX_H3).expect("front half");
        assert!(front.len() <= 10_240, "{} bytes", front.len());
        assert!(!front.contains(PROMPT_HELP_FORMAT_CUTOFF));
        for anchor in [
            "subject_definitions",
            "integrated_multimodal_description",
            "<d>",
            "For the target video",
        ] {
            assert!(front.contains(anchor), "front half lacks {anchor}");
        }
    }

    #[test]
    fn video_models_map_to_their_format_file() {
        for (family, model, provider, expected) in [
            ("minimax-h3", "MiniMax-H3", "studio", MINIMAX_H3),
            ("", "hailuo-02", "studio", MINIMAX_H3),
            ("", "video-01", "minimax", MINIMAX_H3),
            ("", "gemini-omni-1.2-flash", "google", GEMINI_OMNI),
            ("gemini_omni", "omni", "minimax-gateway", GEMINI_OMNI),
            ("", "Seedance-2.0", "studio", SEEDANCE),
            ("veo", "veo-3.1", "google", GENERIC),
            ("veo", "veo-3.1", "minimax-gateway", GENERIC),
            ("", "kling-v3", "seedance-studio", GENERIC),
            ("", "", "", GENERIC),
        ] {
            assert_eq!(
                video_format_reference_for_model(family, model, provider),
                expected,
                "{family} {model} {provider}"
            );
        }
    }

    #[test]
    fn video_prompting_skill_names_the_compiled_slot_markers() {
        let skill = find_builtin_skill("video-prompting").expect("video prompting skill");
        let presets = [
            providers::PromptSlotSyntax::ref_brace(),
            providers::PromptSlotSyntax::picture_tag(),
            providers::PromptSlotSyntax::kling_tag(),
        ];
        let templates = presets
            .iter()
            .flat_map(|syntax| [&syntax.image, &syntax.video, &syntax.audio])
            .flatten()
            .map(|template| template.replace("{n}", "N"))
            .collect::<std::collections::BTreeSet<_>>();
        let mentioned = skill
            .content
            .split('`')
            .skip(1)
            .step_by(2)
            .filter(|code| code.contains("N}}") || code.contains("N>"))
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(mentioned, templates);
    }

    #[test]
    fn long_video_chaining_skill_carries_the_chaining_guide() {
        let skill = find_builtin_skill("long-video-chaining").expect("long video chaining skill");
        assert_eq!(skill.category, BuiltinSkillCategory::Creative);
        assert!(skill.content.contains("Topology A"));
        assert!(skill.content.contains("sequence"));
        assert!(skill.content.contains("protocol/gen-node"));
    }

    #[test]
    fn image_prompting_skill_carries_the_prompt_guide() {
        let skill = find_builtin_skill("image-prompting").expect("image prompting skill");
        assert_eq!(skill.category, BuiltinSkillCategory::Creative);
        assert!(
            skill
                .content
                .contains("Write or minimally edit the prompt of one generation node.")
        );
        assert!(skill.content.contains("propose_prompt"));
        assert!(skill.content.contains("@{entity#desc}"));
        assert!(skill.content.contains("## Pitfalls checklist"));
    }

    #[test]
    fn template_authoring_skill_carries_the_project_template_guide() {
        let skill = find_builtin_skill("template-authoring").expect("template authoring skill");
        assert_eq!(skill.category, BuiltinSkillCategory::Creative);
        assert!(
            skill
                .content
                .contains(".agents/templates/<category>/<slug>.md")
        );
        assert!(skill.content.contains("kind: fragment"));
        assert!(skill.content.contains("`drafting` or `fragment`"));
        assert!(
            skill
                .content
                .contains("Never overwrite an existing template without the user's confirmation.")
        );
        assert!(skill.content.contains("@template:<category>/<slug>"));
    }

    #[test]
    fn creative_skill_metadata_registers_all_standalone_guides() {
        let expected = [
            ("workflow", "Video production workflow", "Turn an idea, novel, script, or assignment into a video, from the brief to delivery. Use whenever the user asks to start or continue a video, short drama, comic drama, animation, or film, even from a rough idea: \"make a short film\", \"turn this novel into a series\", \"turn this novel into a comic drama\", \"pick up this storyboard\", \"continue this episode\". Pure conversation and skill maintenance do not start production."),
            ("asset-design", "Asset design", "Extract, define, and maintain reusable Library entities (character, location, prop, style, voice) under entities/**/*.xml and their reference-sheet nodes, including recognizable character/location/prop/style design rules. Use for \"create a character sheet\", \"design this character/location/prop\", \"add a costume or injury variant\", \"lock the project visual style\", or \"extract assets from the script\"."),
            ("storyboard-shot", "Storyboard and shot design", "Break scripts into shot tables in docs/ and materialize approved shots as generation nodes on a canvas. Use for \"create a storyboard\", \"break this script into shots\", \"write a shot list\", or \"turn approved shots into canvas nodes\"."),
            ("video-prompting", "Video prompt syntax", "Write and edit video generation prompts across Seedance, MiniMax H3, and other video models, dependent-shot drafting, AI motion/performance rules, and free local title cards (openflow-local/title-card). Use for \"write a video prompt\", \"format for Seedance or MiniMax H3\", \"make a title card or intertitle\", or \"edit this clip prompt\"."),
            ("image-prompting", "Image prompt writing", "Write and minimally edit image generation prompts with Openflow @{...} references, selector/role binding, literal visual phrasing, and multi-reference first-frame composition. Use in prompt-help or when asked to \"write an image prompt\", \"compose a first frame\", \"combine these references\", or \"refine this image prompt\"."),
            ("long-video-chaining", "Long video chaining & continuity", "Chain multi-segment long takes exceeding a model's single-generation cap: per-clip first-frame vs reference-image decisions, clean handover frames, anti-drift keyframe re-anchoring, and sequence ordering. Use for \"long take\", \"stitch long video\", \"over 15 seconds\", \"one continuous take\", \"continue the previous video\", \"keep the character from drifting\", or \"chain video clips\"."),
            ("project-migration", "Project migration guide", "Migrate a legacy project into a new semantic Openflow project during a supervised migration turn. Use when the app opens this session for a legacy project, or when a user hands this guide to an external agent that can read the legacy directory and write a new project. Covers the read-only legacy source, Library entities and docs, V3 canvases and nodes, media import, the migration report, and finish checks."),
            ("template-authoring", "Create template", "Turn a repeated writing or prompting pattern into a reusable project template saved under .agents/templates. Use for \"save this as a template\", \"create a reusable template\", or \"make a lighting/framing preset\"."),
            ("visual-review", "Visual review", "Inspect actual reference images, video clip frames, and generated outputs with view_reference to assign visual roles, resolve conflicts, sample handover frames, verify opening stills, and diagnose targeted repairs. Use for \"check this image or shot\", \"inspect the references\", \"check if the face drifted\", \"pick a clean handover frame\", or \"review before adopting\"."),
            ("shot-craft", "Shot craft", "Apply AI-generation-specific visual craft for framing, scale, perspective, camera axes, three-layer lighting and color, blocking, natural motion, and observable performance. Use for \"fix scale or perspective\", \"match lighting across references\", \"plan camera angle or blocking\", or \"make the action and expression read clearly\"."),
            ("continuity", "Shot & narrative continuity", "Track cross-scene story events, persistent and temporary character/prop states, adjacent-shot handover matching, reverse-angle reprojection, and actual-footage-versus-intent reconciliation. Use for \"check continuity\", \"match the previous shot\", \"track wardrobe or injury state across scenes\", or \"reconcile adopted footage with the script\"."),
        ];
        assert_eq!(super::builtin_skills().len(), 17);
        for (name, display_name, description) in expected {
            let skill = find_builtin_skill(name).expect("registered creative skill");
            assert_eq!(skill.category, BuiltinSkillCategory::Creative);
            assert_eq!(skill.display_name, display_name);
            assert_eq!(skill.description, description);
            assert_eq!(
                skill.location,
                format!("builtin://skills/{name}/SKILL.md")
            );
            assert!(!skill.content.trim().is_empty());
        }
        assert!(find_builtin_skill_reference("video-prompting", "references/title-card.md").is_some());
        assert!(find_builtin_skill_reference("workflow", "references/sop/sopTemplate.md").is_none());
    }

    #[test]
    fn novel_adaptation_reference_and_idea_bank_template_are_registered() {
        let workflow = find_builtin_skill("workflow").expect("workflow skill");
        let path = "references/methods/novelAdaptation.md";
        assert!(workflow.content.contains(path));
        assert!(find_builtin_skill_reference("workflow", path).is_some());

        assert_eq!(super::builtin_templates().len(), 15);
        assert!(workflow.content.contains("`doc/idea-bank`"));
        let template = super::find_builtin_template("doc/idea-bank").expect("idea bank template");
        assert_eq!(template.kind, crate::template_catalog::TemplateKind::Drafting);
        assert!(template.content.contains("复看结论"));
    }
}
