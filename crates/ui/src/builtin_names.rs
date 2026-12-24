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
        "doc/idea-bank" => Some((
            "file_tree.template.builtin.doc_idea_bank",
            "file_tree.template.builtin.doc_idea_bank.description",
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
        "long-video-chaining" => Some((
            "file_tree.skill.long_video_chaining",
            "file_tree.skill.long_video_chaining.description",
        )),
        "project-migration" => Some((
            "file_tree.skill.project_migration",
            "file_tree.skill.project_migration.description",
        )),
        "template-authoring" => Some((
            "file_tree.skill.template_authoring",
            "file_tree.skill.template_authoring.description",
        )),
        "visual-review" => Some((
            "file_tree.skill.visual_review",
            "file_tree.skill.visual_review.description",
        )),
        "shot-craft" => Some((
            "file_tree.skill.shot_craft",
            "file_tree.skill.shot_craft.description",
        )),
        "continuity" => Some((
            "file_tree.skill.continuity",
            "file_tree.skill.continuity.description",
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
            "Describe a character’s face, body, default outfit and personality for an entity description.",
        ),
        (
            "character/variant-state",
            "Character variant state",
            "Delta skeleton for costume, age, or injury variants of an existing character.",
        ),
        (
            "doc/idea-bank",
            "Idea bank",
            "Parking list for sharp or risky ideas cut in review, revisited once before locking.",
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
            "Turn an idea, novel, script, or assignment into a video, from the brief to delivery. Use whenever the user asks to start or continue a video, short drama, comic drama, animation, or film, even from a rough idea: \"make a short film\", \"turn this novel into a series\", \"turn this novel into a comic drama\", \"pick up this storyboard\", \"continue this episode\". Pure conversation and skill maintenance do not start production.",
        ),
        (
            "asset-design",
            "Asset design",
            "Extract, define, and maintain reusable Library entities (character, location, prop, style, voice) under entities/**/*.xml and their reference-sheet nodes, including recognizable character/location/prop/style design rules. Use for \"create a character sheet\", \"design this character/location/prop\", \"add a costume or injury variant\", \"lock the project visual style\", or \"extract assets from the script\".",
        ),
        (
            "storyboard-shot",
            "Storyboard and shot design",
            "Break scripts into shot tables in docs/ and materialize approved shots as generation nodes on a canvas. Use for \"create a storyboard\", \"break this script into shots\", \"write a shot list\", or \"turn approved shots into canvas nodes\".",
        ),
        (
            "video-prompting",
            "Video prompt syntax",
            "Write and edit video generation prompts across Seedance, MiniMax H3, and other video models, dependent-shot drafting, AI motion/performance rules, and free local title cards (openflow-local/title-card). Use for \"write a video prompt\", \"format for Seedance or MiniMax H3\", \"make a title card or intertitle\", or \"edit this clip prompt\".",
        ),
        (
            "image-prompting",
            "Image prompt writing",
            "Write and minimally edit image generation prompts with Openflow @{...} references, selector/role binding, literal visual phrasing, and multi-reference first-frame composition. Use in prompt-help or when asked to \"write an image prompt\", \"compose a first frame\", \"combine these references\", or \"refine this image prompt\".",
        ),
        (
            "long-video-chaining",
            "Long video chaining & continuity",
            "Chain multi-segment long takes exceeding a model's single-generation cap: per-clip first-frame vs reference-image decisions, clean handover frames, anti-drift keyframe re-anchoring, and sequence ordering. Use for \"long take\", \"stitch long video\", \"over 15 seconds\", \"one continuous take\", \"continue the previous video\", \"keep the character from drifting\", or \"chain video clips\".",
        ),
        (
            "project-migration",
            "Project migration guide",
            "Migrate a legacy project into a new semantic Openflow project during a supervised migration turn. Use when the app opens this session for a legacy project, or when a user hands this guide to an external agent that can read the legacy directory and write a new project. Covers the read-only legacy source, Library entities and docs, V3 canvases and nodes, media import, the migration report, and finish checks.",
        ),
        (
            "template-authoring",
            "Create template",
            "Turn a repeated writing or prompting pattern into a reusable project template saved under .agents/templates. Use for \"save this as a template\", \"create a reusable template\", or \"make a lighting/framing preset\".",
        ),
        (
            "visual-review",
            "Visual review",
            "Inspect actual reference images, video clip frames, and generated outputs with view_reference to assign visual roles, resolve conflicts, sample handover frames, verify opening stills, and diagnose targeted repairs. Use for \"check this image or shot\", \"inspect the references\", \"check if the face drifted\", \"pick a clean handover frame\", or \"review before adopting\".",
        ),
        (
            "shot-craft",
            "Shot craft",
            "Apply AI-generation-specific visual craft for framing, scale, perspective, camera axes, three-layer lighting and color, blocking, natural motion, and observable performance. Use for \"fix scale or perspective\", \"match lighting across references\", \"plan camera angle or blocking\", or \"make the action and expression read clearly\".",
        ),
        (
            "continuity",
            "Shot & narrative continuity",
            "Track cross-scene story events, persistent and temporary character/prop states, adjacent-shot handover matching, reverse-angle reprojection, and actual-footage-versus-intent reconciliation. Use for \"check continuity\", \"match the previous shot\", \"track wardrobe or injury state across scenes\", or \"reconcile adopted footage with the script\".",
        ),
    ];

    #[test]
    fn every_built_in_template_has_a_localized_name_and_description() {
        assert_eq!(BUILTIN_TEMPLATES.len(), 15);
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
        assert_eq!(builtin_template_name("doc/idea-bank", ""), "点子库");
        assert_eq!(builtin_template_name("doc/script-scene", ""), "剧本场次");
    }

    #[test]
    fn every_built_in_skill_has_a_localized_name_and_description() {
        assert_eq!(BUILTIN_SKILLS.len(), 17);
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
        assert_eq!(builtin_skill_name("visual-review", ""), "视觉审查");
        assert_eq!(
            builtin_skill_description("shot-craft", ""),
            "应用面向 AI 生成的镜头视觉工艺，涵盖取景、尺度与透视、运镜轴线、三层布光与色彩、调度走位、自然动作与可见表演。用于修正尺度透视、统一参考图光影、规划机位与调度，或让动作和情绪表达清晰可读。"
        );
        assert_eq!(
            builtin_skill_description("continuity", ""),
            "追踪跨场剧情事件、持久与临时角色/道具状态、相邻镜头交接匹配、反打重投影以及实拍成片与剧本意图的对齐。用于检查连贯性、匹配上一镜、跨场追踪服装或伤势状态，或核对已采纳片段与剧本差异。"
        );
    }
}
