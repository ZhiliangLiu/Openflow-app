use rust_i18n::t;

pub fn builtin_template_name(id: &str, fallback: &str) -> String {
    builtin_template_keys(id).map_or_else(
        || fallback.to_owned(),
        |(name_key, _)| t!(name_key).into_owned(),
    )
}

pub fn builtin_template_description(id: &str, fallback: &str) -> String {
    builtin_template_keys(id).map_or_else(
        || fallback.to_owned(),
        |(_, description_key)| t!(description_key).into_owned(),
    )
}

pub fn builtin_skill_name(name: &str, fallback: &str) -> String {
    builtin_skill_keys(name).map_or_else(
        || fallback.to_owned(),
        |(name_key, _)| t!(name_key).into_owned(),
    )
}

pub fn builtin_skill_description(name: &str, fallback: &str) -> String {
    builtin_skill_keys(name).map_or_else(
        || fallback.to_owned(),
        |(_, description_key)| t!(description_key).into_owned(),
    )
}

fn builtin_template_keys(id: &str) -> Option<(&'static str, &'static str)> {
    match id {
        "character/profile" => Some((
            "file_tree.template.builtin.character_profile",
            "file_tree.template.builtin.character_profile.description",
        )),
        "character/variant-state" => Some((
            "file_tree.template.builtin.character_variant_state",
            "file_tree.template.builtin.character_variant_state.description",
        )),
        "doc/script-scene" => Some((
            "file_tree.template.builtin.doc_script_scene",
            "file_tree.template.builtin.doc_script_scene.description",
        )),
        "doc/storyboard-table" => Some((
            "file_tree.template.builtin.doc_storyboard_table",
            "file_tree.template.builtin.doc_storyboard_table.description",
        )),
        "framing/location-establishing" => Some((
            "file_tree.template.builtin.framing_location_establishing",
            "file_tree.template.builtin.framing_location_establishing.description",
        )),
        "lighting/cinematic-mood" => Some((
            "file_tree.template.builtin.lighting_cinematic_mood",
            "file_tree.template.builtin.lighting_cinematic_mood.description",
        )),
        "lighting/studio-neutral" => Some((
            "file_tree.template.builtin.lighting_studio_neutral",
            "file_tree.template.builtin.lighting_studio_neutral.description",
        )),
        "location/scene-design" => Some((
            "file_tree.template.builtin.location_scene_design",
            "file_tree.template.builtin.location_scene_design.description",
        )),
        "portrait/front-closeup" => Some((
            "file_tree.template.builtin.portrait_front_closeup",
            "file_tree.template.builtin.portrait_front_closeup.description",
        )),
        "prop/design" => Some((
            "file_tree.template.builtin.prop_design",
            "file_tree.template.builtin.prop_design.description",
        )),
        "sheet/character-turnaround" => Some((
            "file_tree.template.builtin.sheet_character_turnaround",
            "file_tree.template.builtin.sheet_character_turnaround.description",
        )),
        "sheet/prop-2x2" => Some((
            "file_tree.template.builtin.sheet_prop_2x2",
            "file_tree.template.builtin.sheet_prop_2x2.description",
        )),
        "style/art-direction" => Some((
            "file_tree.template.builtin.style_art_direction",
            "file_tree.template.builtin.style_art_direction.description",
        )),
        "voice/profile" => Some((
            "file_tree.template.builtin.voice_profile",
            "file_tree.template.builtin.voice_profile.description",
        )),
        _ => None,
    }
}

fn builtin_skill_keys(name: &str) -> Option<(&'static str, &'static str)> {
    match name {
        "protocol/entity" => Some((
            "file_tree.skill.protocol_entity",
            "file_tree.skill.protocol_entity.description",
        )),
        "protocol/gen-node" => Some((
            "file_tree.skill.protocol_gen_node",
            "file_tree.skill.protocol_gen_node.description",
        )),
        "protocol/doc" => Some((
            "file_tree.skill.protocol_doc",
            "file_tree.skill.protocol_doc.description",
        )),
        "protocol/mentions" => Some((
            "file_tree.skill.protocol_mentions",
            "file_tree.skill.protocol_mentions.description",
        )),
        "protocol/canvas" => Some((
            "file_tree.skill.protocol_canvas",
            "file_tree.skill.protocol_canvas.description",
        )),
        "protocol/manifest" => Some((
            "file_tree.skill.protocol_manifest",
            "file_tree.skill.protocol_manifest.description",
        )),
        "workflow" => Some((
            "file_tree.skill.workflow",
            "file_tree.skill.workflow.description",
        )),
        "asset-design" => Some((
            "file_tree.skill.asset_design",
            "file_tree.skill.asset_design.description",
        )),
        "storyboard-shot" => Some((
            "file_tree.skill.storyboard_shot",
            "file_tree.skill.storyboard_shot.description",
        )),
        "video-prompting" => Some((
            "file_tree.skill.video_prompting",
            "file_tree.skill.video_prompting.description",
        )),
        "image-prompting" => Some((
            "file_tree.skill.image_prompting",
            "file_tree.skill.image_prompting.description",
        )),
        "project-migration" => Some((
            "file_tree.skill.project_migration",
            "file_tree.skill.project_migration.description",
        )),
        "template-authoring" => Some((
            "file_tree.skill.template_authoring",
            "file_tree.skill.template_authoring.description",
        )),
        "long-video-chaining" => Some((
            "file_tree.skill.long_video_chaining",
            "file_tree.skill.long_video_chaining.description",
        )),
        "reference-analysis" => Some((
            "file_tree.skill.reference_analysis",
            "file_tree.skill.reference_analysis.description",
        )),
        "reference-binding" => Some((
            "file_tree.skill.reference_binding",
            "file_tree.skill.reference_binding.description",
        )),
        "character-design" => Some((
            "file_tree.skill.character_design",
            "file_tree.skill.character_design.description",
        )),
        "environment-design" => Some((
            "file_tree.skill.environment_design",
            "file_tree.skill.environment_design.description",
        )),
        "prop-design" => Some((
            "file_tree.skill.prop_design",
            "file_tree.skill.prop_design.description",
        )),
        "visual-style" => Some((
            "file_tree.skill.visual_style",
            "file_tree.skill.visual_style.description",
        )),
        "spatial-composition" => Some((
            "file_tree.skill.spatial_composition",
            "file_tree.skill.spatial_composition.description",
        )),
        "cinematography" => Some((
            "file_tree.skill.cinematography",
            "file_tree.skill.cinematography.description",
        )),
        "lighting-and-color" => Some((
            "file_tree.skill.lighting_and_color",
            "file_tree.skill.lighting_and_color.description",
        )),
        "character-blocking" => Some((
            "file_tree.skill.character_blocking",
            "file_tree.skill.character_blocking.description",
        )),
        "first-frame-composition" => Some((
            "file_tree.skill.first_frame_composition",
            "file_tree.skill.first_frame_composition.description",
        )),
        "motion-design" => Some((
            "file_tree.skill.motion_design",
            "file_tree.skill.motion_design.description",
        )),
        "performance-direction" => Some((
            "file_tree.skill.performance_direction",
            "file_tree.skill.performance_direction.description",
        )),
        "shot-continuity" => Some((
            "file_tree.skill.shot_continuity",
            "file_tree.skill.shot_continuity.description",
        )),
        "visual-review" => Some((
            "file_tree.skill.visual_review",
            "file_tree.skill.visual_review.description",
        )),
        "narrative-continuity" => Some((
            "file_tree.skill.narrative_continuity",
            "file_tree.skill.narrative_continuity.description",
        )),
        "video-analysis" => Some((
            "file_tree.skill.video_analysis",
            "file_tree.skill.video_analysis.description",
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        builtin_skill_description, builtin_skill_name, builtin_template_description,
        builtin_template_name,
    };
    use crate::i18n::{LocalePreference, scope_locale};

    const BUILTIN_TEMPLATES: &[(&str, &str, &str)] = &[
        (
            "character/profile",
            "Character profile",
            "Structured realistic character appearance and personality skeleton for entity <desc>.",
        ),
        (
            "character/variant-state",
            "Character variant state",
            "Delta skeleton for costume, age, or injury variants of an existing character.",
        ),
        (
            "doc/script-scene",
            "Script scene",
            "Standard screenplay scene format with visible actions and dialogue.",
        ),
        (
            "doc/storyboard-table",
            "Storyboard table",
            "Structured shot breakdown table for docs/*.md.",
        ),
        (
            "framing/location-establishing",
            "Location establishing shot",
            "3/4 wide spatial establishing view preset for empty location reference images.",
        ),
        (
            "lighting/cinematic-mood",
            "Cinematic mood lighting",
            "Directional key and rim lighting preset for narrative keyframes.",
        ),
        (
            "lighting/studio-neutral",
            "Studio neutral lighting",
            "Even, color-accurate studio softbox lighting preset for asset references.",
        ),
        (
            "location/scene-design",
            "Location scene design",
            "Spatial layout, architecture, materials, and lighting skeleton for location entities.",
        ),
        (
            "portrait/front-closeup",
            "Front portrait close-up",
            "Clean front-facing head portrait framing preset for character reference images.",
        ),
        (
            "prop/design",
            "Prop design",
            "Shape, scale, material, and marking skeleton for story-critical prop entities.",
        ),
        (
            "sheet/character-turnaround",
            "Character turnaround sheet",
            "Horizontal four-view character reference sheet preset.",
        ),
        (
            "sheet/prop-2x2",
            "Prop 2x2 reference sheet",
            "2x2 multi-angle prop reference sheet preset.",
        ),
        (
            "style/art-direction",
            "Global art direction",
            "Project-wide visual style skeleton for style entities.",
        ),
        (
            "voice/profile",
            "Voice profile",
            "Speaker timbre, pacing, and delivery skeleton for voice entities.",
        ),
    ];

    const BUILTIN_SKILLS: &[(&str, &str, &str)] = &[
        (
            "protocol/entity",
            "Entity XML protocol",
            "Openflow V3 entity XML schema in the global Library under entities/**/*.xml: kinds, variants, media bindings, aliases, and validation rules.",
        ),
        (
            "protocol/gen-node",
            "Generation node XML protocol",
            "Openflow V3 generation node XML schema for canvases/<canvas>/nodes/<id>.xml and Inspector scratch nodes: text-gen, image-gen, video-gen, audio-gen, params, inputs, prompt, and markers.",
        ),
        (
            "protocol/doc",
            "Document Markdown protocol",
            "Openflow V3 document format under docs/**/*.md: YAML front matter, symbol IDs, heading anchors, and scope-aware references.",
        ),
        (
            "protocol/mentions",
            "Mentions and selectors protocol",
            "Openflow V3 semantic reference syntax @{...}, selectors, scope rules, and fixes for scope diagnostics.",
        ),
        (
            "protocol/canvas",
            "Canvas V3 view protocol",
            "Openflow V3 pure-view canvas under canvases/<canvas>/canvas.json: layout entries, free-form nodes, canvas tools, and derived generation cards.",
        ),
        (
            "protocol/manifest",
            "Project manifest protocol",
            "Openflow V3 project manifest schema in openflow.toml: schema_version, metadata, creative_defaults, and model_defaults.",
        ),
        (
            "workflow",
            "Video production workflow",
            "Turn an idea, novel, script, or assignment into a video, from the brief to delivery.",
        ),
        (
            "asset-design",
            "Asset design",
            "Extract, define, and maintain reusable Library entities (character, location, prop, style, voice) under entities/**/*.xml and their canvas reference-sheet generation nodes in Openflow V3.",
        ),
        (
            "storyboard-shot",
            "Storyboard and shot design",
            "Break scripts into shot tables in docs/ and materialize approved shots as generation nodes on a canvas.",
        ),
        (
            "video-prompting",
            "Video prompt syntax",
            "Model-specific video prompt syntax and structural constraints for Seedance and MiniMax H3 generation nodes.",
        ),
        (
            "image-prompting",
            "Image prompt writing",
            "Write and minimally edit image generation prompts with Openflow @{...} references, model-specific phrasing, and composition vocabulary.",
        ),
        (
            "project-migration",
            "Project migration guide",
            "Migrate a legacy project into a new semantic Openflow project during a supervised migration turn. Use when the app opens this session for a legacy project, or when a user hands this guide to an external agent that can read the legacy directory and write a new project. Covers the read-only legacy source, Library entities and docs, v3 canvases and nodes, media import, the migration report, and finish checks.",
        ),
        (
            "template-authoring",
            "Create template",
            "Turn a repeated writing or prompting pattern into a reusable project template saved under .agents/templates.",
        ),
        (
            "long-video-chaining",
            "Long video chaining & continuity",
            "Chain multi-segment long takes with clean handover frames, anti-drift re-anchoring, sequence ordering, and continuity checks.",
        ),
        (
            "reference-analysis",
            "Reference analysis",
            "Inspect actual reference images, assign visual roles and resolve conflicts.",
        ),
        (
            "reference-binding",
            "Reference binding",
            "Choose Openflow references, selectors and input roles for a generation prompt.",
        ),
        (
            "character-design",
            "Character design",
            "Describe recognizable faces, body proportions, wardrobe and changing character states.",
        ),
        (
            "environment-design",
            "Environment design",
            "Establish locations, landmarks and reusable scene geometry.",
        ),
        (
            "prop-design",
            "Prop design",
            "Define prop scale, construction, handling and persistent details.",
        ),
        (
            "visual-style",
            "Visual style",
            "Define and preserve art direction across shots and assets.",
        ),
        (
            "spatial-composition",
            "Spatial composition",
            "Control relative scale, perspective, depth, occlusion and contact in a frame.",
        ),
        (
            "cinematography",
            "Cinematography",
            "Choose camera position, lens, framing, axis and movement.",
        ),
        (
            "lighting-and-color",
            "Lighting and color",
            "Unify light sources, shadows, exposure and color across references.",
        ),
        (
            "character-blocking",
            "Character blocking",
            "Plan staging, eyelines, reachable paths and interactions between actors.",
        ),
        (
            "first-frame-composition",
            "First-frame composition",
            "Combine multiple references into a consistent opening frame ready for action.",
        ),
        (
            "motion-design",
            "Motion design",
            "Plan natural action, weight shifts, hand contact and object motion.",
        ),
        (
            "performance-direction",
            "Performance direction",
            "Direct expressions, gaze, dialogue reactions and emotional timing.",
        ),
        (
            "shot-continuity",
            "Shot continuity",
            "Match adjacent shots, camera motion, pose and handover state.",
        ),
        (
            "visual-review",
            "Visual review",
            "Inspect generated images and video frames against intended visual facts and diagnose repairs.",
        ),
        (
            "narrative-continuity",
            "Narrative continuity",
            "Recover relevant story events, character and prop states across scenes before drafting shots.",
        ),
        (
            "video-analysis",
            "Video analysis",
            "Inspect selected frames from previous clips to infer movement and handover state.",
        ),
    ];

    #[test]
    fn every_built_in_template_has_a_localized_name_and_description() {
        assert_eq!(BUILTIN_TEMPLATES.len(), 14);
        let _locale_guard = scope_locale(LocalePreference::En, None);
        for &(id, name, description) in BUILTIN_TEMPLATES {
            assert_eq!(builtin_template_name(id, ""), name);
            assert_eq!(builtin_template_description(id, ""), description);
        }
        assert_eq!(
            builtin_template_name("unknown/template", "Unknown template"),
            "Unknown template"
        );
        assert_eq!(
            builtin_template_description("unknown/template", "Unknown description"),
            "Unknown description"
        );
        drop(_locale_guard);
        let _locale_guard = scope_locale(LocalePreference::ZhCn, None);
        for &(id, name, description) in BUILTIN_TEMPLATES {
            let localized_name = builtin_template_name(id, "");
            let localized_description = builtin_template_description(id, "");
            assert_ne!(localized_name, name, "missing zh-CN name for {id}");
            assert_ne!(
                localized_description, description,
                "missing zh-CN description for {id}"
            );
        }
        assert_eq!(builtin_template_name("character/profile", ""), "人物设定");
        assert_eq!(builtin_template_name("doc/script-scene", ""), "剧本场次");
    }

    #[test]
    fn every_built_in_skill_has_a_localized_name_and_description() {
        assert_eq!(BUILTIN_SKILLS.len(), 31);
        let _locale_guard = scope_locale(LocalePreference::En, None);
        for &(name, display_name, description) in BUILTIN_SKILLS {
            assert_eq!(builtin_skill_name(name, ""), display_name);
            assert_eq!(builtin_skill_description(name, ""), description);
        }
        assert_eq!(
            builtin_skill_name("custom-skill", "Custom skill"),
            "Custom skill"
        );
        assert_eq!(
            builtin_skill_description("custom-skill", "Custom description"),
            "Custom description"
        );
        drop(_locale_guard);
        let _locale_guard = scope_locale(LocalePreference::ZhCn, None);
        for &(name, display_name, description) in BUILTIN_SKILLS {
            let localized_name = builtin_skill_name(name, "");
            let localized_description = builtin_skill_description(name, "");
            assert_ne!(
                localized_name, display_name,
                "missing zh-CN name for {name}"
            );
            assert_ne!(
                localized_description, description,
                "missing zh-CN description for {name}"
            );
        }
        assert_eq!(builtin_skill_name("workflow", ""), "视频制作工作流");
        assert_eq!(builtin_skill_name("project-migration", ""), "项目迁移指南");
        assert_eq!(builtin_skill_name("template-authoring", ""), "创建模板");
        assert_eq!(builtin_skill_name("long-video-chaining", ""), "长视频续接与连贯性");
        assert_eq!(builtin_skill_name("image-prompting", ""), "图像提示词写作");
        assert_eq!(
            builtin_skill_name("reference-analysis", ""),
            "参考图分析"
        );
        assert_eq!(
            builtin_skill_description("video-analysis", ""),
            "检查既有片段的选定帧，推断动作变化与交接状态。"
        );
        assert_eq!(
            builtin_skill_description("environment-design", ""),
            "建立地点、地标与可复用的场景布局。"
        );
        assert_eq!(
            builtin_skill_description("narrative-continuity", ""),
            "梳理前情，确认角色和道具在各场景中的状态。"
        );
    }
}
