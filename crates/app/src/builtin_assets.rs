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
        description: "Turn an idea, novel, script, or assignment into a video, from the brief to delivery.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/workflow/SKILL.md",
        content: include_str!("../../../resources/skills/workflow/SKILL.md"),
    },
    BuiltinSkill {
        name: "asset-design",
        display_name: "Asset design",
        description: "Extract, define, and maintain reusable Library entities (character, location, prop, style, voice) under entities/**/*.xml and their canvas reference-sheet generation nodes in Openflow V3.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/asset-design/SKILL.md",
        content: include_str!("../../../resources/skills/asset-design/SKILL.md"),
    },
    BuiltinSkill {
        name: "storyboard-shot",
        display_name: "Storyboard and shot design",
        description: "Break scripts into shot tables in docs/ and materialize approved shots as generation nodes on a canvas.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/storyboard-shot/SKILL.md",
        content: include_str!("../../../resources/skills/storyboard-shot/SKILL.md"),
    },
    BuiltinSkill {
        name: "video-prompting",
        display_name: "Video prompt syntax",
        description: "Model-specific video prompt syntax and structural constraints for Seedance and MiniMax H3 generation nodes.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/video-prompting/SKILL.md",
        content: include_str!("../../../resources/skills/video-prompting/SKILL.md"),
    },
    BuiltinSkill {
        name: "image-prompting",
        display_name: "Image prompt writing",
        description: "Write and minimally edit image generation prompts with Openflow @{...} references, model-specific phrasing, and composition vocabulary.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/image-prompting/SKILL.md",
        content: include_str!("../../../resources/skills/image-prompting/SKILL.md"),
    },
    BuiltinSkill {
        name: "project-migration",
        display_name: "Project migration guide",
        description: "Migrate a legacy project into a new semantic Openflow project during a supervised migration turn. Use when the app opens this session for a legacy project, or when a user hands this guide to an external agent that can read the legacy directory and write a new project. Covers the read-only legacy source, Library entities and docs, v3 canvases and nodes, media import, the migration report, and finish checks.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/project-migration/SKILL.md",
        content: include_str!("../../../resources/skills/project-migration/SKILL.md"),
    },
    BuiltinSkill {
        name: "template-authoring",
        display_name: "Create template",
        description: "Turn a repeated writing or prompting pattern into a reusable project template saved under .agents/templates.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/template-authoring/SKILL.md",
        content: include_str!("../../../resources/skills/template-authoring/SKILL.md"),
    },
    BuiltinSkill {
        name: "long-video-chaining",
        display_name: "Long video chaining & continuity",
        description: "Chain multi-segment long takes with clean handover frames, anti-drift re-anchoring, sequence ordering, and continuity checks.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/long-video-chaining/SKILL.md",
        content: include_str!("../../../resources/skills/long-video-chaining/SKILL.md"),
    },
    BuiltinSkill {
        name: "reference-analysis",
        display_name: "Reference analysis",
        description: "Inspect actual reference images, assign visual roles and resolve conflicts.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/reference-analysis/SKILL.md",
        content: include_str!("../../../resources/skills/reference-analysis/SKILL.md"),
    },
    BuiltinSkill {
        name: "reference-binding",
        display_name: "Reference binding",
        description: "Choose Openflow references, selectors and input roles for a generation prompt.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/reference-binding/SKILL.md",
        content: include_str!("../../../resources/skills/reference-binding/SKILL.md"),
    },
    BuiltinSkill {
        name: "character-design",
        display_name: "Character design",
        description: "Describe recognizable faces, body proportions, wardrobe and changing character states.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/character-design/SKILL.md",
        content: include_str!("../../../resources/skills/character-design/SKILL.md"),
    },
    BuiltinSkill {
        name: "environment-design",
        display_name: "Environment design",
        description: "Establish locations, landmarks and reusable scene geometry.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/environment-design/SKILL.md",
        content: include_str!("../../../resources/skills/environment-design/SKILL.md"),
    },
    BuiltinSkill {
        name: "prop-design",
        display_name: "Prop design",
        description: "Define prop scale, construction, handling and persistent details.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/prop-design/SKILL.md",
        content: include_str!("../../../resources/skills/prop-design/SKILL.md"),
    },
    BuiltinSkill {
        name: "visual-style",
        display_name: "Visual style",
        description: "Define and preserve art direction across shots and assets.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/visual-style/SKILL.md",
        content: include_str!("../../../resources/skills/visual-style/SKILL.md"),
    },
    BuiltinSkill {
        name: "spatial-composition",
        display_name: "Spatial composition",
        description: "Control relative scale, perspective, depth, occlusion and contact in a frame.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/spatial-composition/SKILL.md",
        content: include_str!("../../../resources/skills/spatial-composition/SKILL.md"),
    },
    BuiltinSkill {
        name: "cinematography",
        display_name: "Cinematography",
        description: "Choose camera position, lens, framing, axis and movement.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/cinematography/SKILL.md",
        content: include_str!("../../../resources/skills/cinematography/SKILL.md"),
    },
    BuiltinSkill {
        name: "lighting-and-color",
        display_name: "Lighting and color",
        description: "Unify light sources, shadows, exposure and color across references.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/lighting-and-color/SKILL.md",
        content: include_str!("../../../resources/skills/lighting-and-color/SKILL.md"),
    },
    BuiltinSkill {
        name: "character-blocking",
        display_name: "Character blocking",
        description: "Plan staging, eyelines, reachable paths and interactions between actors.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/character-blocking/SKILL.md",
        content: include_str!("../../../resources/skills/character-blocking/SKILL.md"),
    },
    BuiltinSkill {
        name: "first-frame-composition",
        display_name: "First-frame composition",
        description: "Combine multiple references into a consistent opening frame ready for action.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/first-frame-composition/SKILL.md",
        content: include_str!("../../../resources/skills/first-frame-composition/SKILL.md"),
    },
    BuiltinSkill {
        name: "motion-design",
        display_name: "Motion design",
        description: "Plan natural action, weight shifts, hand contact and object motion.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/motion-design/SKILL.md",
        content: include_str!("../../../resources/skills/motion-design/SKILL.md"),
    },
    BuiltinSkill {
        name: "performance-direction",
        display_name: "Performance direction",
        description: "Direct expressions, gaze, dialogue reactions and emotional timing.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/performance-direction/SKILL.md",
        content: include_str!("../../../resources/skills/performance-direction/SKILL.md"),
    },
    BuiltinSkill {
        name: "shot-continuity",
        display_name: "Shot continuity",
        description: "Match adjacent shots, camera motion, pose and handover state.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/shot-continuity/SKILL.md",
        content: include_str!("../../../resources/skills/shot-continuity/SKILL.md"),
    },
    BuiltinSkill {
        name: "visual-review",
        display_name: "Visual review",
        description: "Inspect generated images and video frames against intended visual facts and diagnose repairs.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/visual-review/SKILL.md",
        content: include_str!("../../../resources/skills/visual-review/SKILL.md"),
    },
    BuiltinSkill {
        name: "narrative-continuity",
        display_name: "Narrative continuity",
        description: "Recover relevant story events, character and prop states across scenes before drafting shots.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/narrative-continuity/SKILL.md",
        content: include_str!("../../../resources/skills/narrative-continuity/SKILL.md"),
    },
    BuiltinSkill {
        name: "video-analysis",
        display_name: "Video analysis",
        description: "Inspect selected frames from previous clips to infer movement and handover state.",
        category: BuiltinSkillCategory::Creative,
        location: "builtin://skills/video-analysis/SKILL.md",
        content: include_str!("../../../resources/skills/video-analysis/SKILL.md"),
    },
];

const BUILTIN_TEMPLATES: &[BuiltinTemplate] = &[
    BuiltinTemplate {
        id: "character/profile",
        display_name: "Character profile",
        kind: TemplateKind::Drafting,
        description: "Structured realistic character appearance and personality skeleton for entity <desc>.",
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
    builtin_reference!("workflow", "references/globalStyle.md"),
    builtin_reference!("workflow", "references/methods/actingAndMovement.md"),
    builtin_reference!("workflow", "references/methods/assetDesign.md"),
    builtin_reference!("workflow", "references/methods/canvasAndDelivery.md"),
    builtin_reference!("workflow", "references/methods/formatRules/assets.md"),
    builtin_reference!("workflow", "references/methods/formatRules/minimaxH3.md"),
    builtin_reference!("workflow", "references/methods/formatRules/script.md"),
    builtin_reference!("workflow", "references/methods/formatRules/seedance.md"),
    builtin_reference!("workflow", "references/methods/generationAndRevision.md"),
    builtin_reference!("workflow", "references/methods/lightingAndColor.md"),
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
    builtin_reference!("workflow", "references/sop/sopTemplate.md"),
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
    use super::{BuiltinSkillCategory, find_builtin_skill};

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
            ("reference-analysis", "Reference analysis", "Inspect actual reference images, assign visual roles and resolve conflicts."),
            ("reference-binding", "Reference binding", "Choose Openflow references, selectors and input roles for a generation prompt."),
            ("character-design", "Character design", "Describe recognizable faces, body proportions, wardrobe and changing character states."),
            ("environment-design", "Environment design", "Establish locations, landmarks and reusable scene geometry."),
            ("prop-design", "Prop design", "Define prop scale, construction, handling and persistent details."),
            ("visual-style", "Visual style", "Define and preserve art direction across shots and assets."),
            ("spatial-composition", "Spatial composition", "Control relative scale, perspective, depth, occlusion and contact in a frame."),
            ("cinematography", "Cinematography", "Choose camera position, lens, framing, axis and movement."),
            ("lighting-and-color", "Lighting and color", "Unify light sources, shadows, exposure and color across references."),
            ("character-blocking", "Character blocking", "Plan staging, eyelines, reachable paths and interactions between actors."),
            ("first-frame-composition", "First-frame composition", "Combine multiple references into a consistent opening frame ready for action."),
            ("motion-design", "Motion design", "Plan natural action, weight shifts, hand contact and object motion."),
            ("performance-direction", "Performance direction", "Direct expressions, gaze, dialogue reactions and emotional timing."),
            ("shot-continuity", "Shot continuity", "Match adjacent shots, camera motion, pose and handover state."),
            ("visual-review", "Visual review", "Inspect generated images and video frames against intended visual facts and diagnose repairs."),
            ("narrative-continuity", "Narrative continuity", "Recover relevant story events, character and prop states across scenes before drafting shots."),
            ("video-analysis", "Video analysis", "Inspect selected frames from previous clips to infer movement and handover state."),
        ];
        assert_eq!(super::builtin_skills().len(), 31);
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
    }
}
