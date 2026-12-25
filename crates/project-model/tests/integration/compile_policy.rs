use project_model::{
    CompilePlan, CompileResult, CompletionQuery, Consumer, CreativeDefaults, DiagnosticCode,
    FileDelta, InputRole, MarkdownAnchor, MarkdownField,
    MarkdownFrontMatter, MarkdownHeading, MarkdownSourceView, MediaFactEntry, MediaFacts,
    ModelSchema, NodeState, ParameterRule, ParameterValueType,
    PromptPart, ResolvedTarget, SemanticSnapshot, SemanticUpdate, Severity, SlotSource,
    STYLE_DEFAULT_MAX_CHARS, SourceFile, SymbolId, SymbolScope, Target, TextPromptPolicy, compile,
    compile_for_preview, compile_prompt_for_preview, complete,
    definition, hover, parse_source, parse_source_in_scope, plan_reference_repair, plan_rename, plan_run,
    reference_effect, resolve, update_snapshot,
};
use std::sync::Arc;

fn source(path: &str, text: &str) -> SourceFile {
    SourceFile::new(
        path.to_owned(),
        "rev-1".to_owned(),
        Arc::from(text.as_bytes()),
    )
}

fn file_delta(path: &str, text: &str) -> FileDelta {
    parse_source_in_scope(source(path, text), None, SymbolScope::Global)
}

fn target(value: &str) -> Target {
    Target::parse(value).expect("the reference address is valid")
}

fn describe(resolved: &ResolvedTarget) -> String {
    format!(
        "address={} category={} name={} path={} summary={:?} description={:?} output={:?} media={:?} marker={:?}",
        resolved.address(),
        resolved.category().as_str(),
        resolved.display_name(),
        resolved.display_path(),
        resolved.summary(),
        resolved.description(),
        resolved.output_text(),
        resolved
            .media()
            .map(|media| (media.path().to_owned(), media.media_type())),
        resolved.marker_time().cloned(),
    )
}

fn reference_lines(snapshot: &SemanticSnapshot, path: &str) -> Vec<String> {
    snapshot
        .diagnostics(path)
        .iter()
        .map(|diagnostic| {
            format!(
                "{} {:?} {:?}",
                diagnostic.code().as_str(),
                diagnostic.severity().as_str(),
                diagnostic.range()
            )
        })
        .collect()
}

fn entity_xml() -> &'static str {
    r#"<entity id="linxiao" kind="character" name="林霄">
  <alias>Lin Xiao</alias>
  <summary>主角，左眉尾有一道浅疤</summary>
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
    <media id="front" src="media/imports/young.png" name="正面照" />
    <media id="clip" src="media/imports/young.mp4" name="雨夜片段" />
    <media id="voice" src="media/imports/young.wav" />
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
  </variant>
</entity>
"#
}

fn entity_with_alternate_media() -> &'static str {
    r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱，穿青色布衣。</desc>
    <media id="front" src="media/imports/young.png" name="正面照" />
    <media id="full-body" src="media/imports/full-body.png" name="全身像" />
    <media id="voice" src="media/imports/young.wav" />
  </variant>
</entity>
"#
}

fn location_xml() -> &'static str {
    r#"<entity id="inn" kind="location" name="客栈">
  <summary>雨夜客栈</summary>
  <variant id="default" name="夜景">
    <desc>雨夜里透出暖黄灯光的木质客栈。</desc>
    <media id="still" src="media/imports/inn.png" />
  </variant>
</entity>
"#
}

fn style_xml() -> &'static str {
    r#"<entity id="ink" kind="style" name="水墨">
  <variant id="default" name="默认">
    <desc>淡墨渲染，留白</desc>
    <media id="sample" src="media/imports/ink.png" />
  </variant>
</entity>
"#
}

fn voice_xml() -> &'static str {
    r#"<entity id="narrator" kind="voice" name="旁白">
  <variant id="default" name="默认">
    <desc>低沉的男声</desc>
    <media id="sample" src="media/imports/voice.wav" />
  </variant>
</entity>
"#
}

fn script_markdown() -> &'static str {
    "---\nid: script\nkind: script\nname: 客栈\nsummary: 第一集\naliases: [\"The Inn\"]\nsection_aliases:\n  s02: [\"Turn\"]\n---\n\n## 客栈初遇 {#s01}\n\n@{linxiao} 推开木门。\n\n## 转身 {#s02}\n\n@{linxiao/elder} 循声回头。\n"
}

fn script_view() -> MarkdownSourceView {
    let text = script_markdown();
    let id_range = range_of(text, "script");
    let kind_start = text.find("kind: script").expect("the fixture has the kind");
    let kind_range = kind_start + "kind: ".len()..kind_start + "kind: script".len();
    let name_range = range_of(text, "客栈");
    let summary_range = range_of(text, "第一集");
    let alias_range = range_of(text, "The Inn");
    let s01 = heading_pair(text, "客栈初遇", "s01");
    let s02 = heading_pair(text, "转身", "s02");
    let s01_start = line_start(text, s01.0.start);
    let s02_start = line_start(text, s02.0.start);
    let front_matter = MarkdownFrontMatter::new()
        .with_id(MarkdownField::new("script", id_range))
        .with_kind(MarkdownField::new("script", kind_range))
        .with_name(MarkdownField::new("客栈", name_range))
        .with_summary(MarkdownField::new("第一集", summary_range))
        .with_aliases(vec![MarkdownField::new("The Inn", alias_range)])
        .with_section_aliases(vec![(
            MarkdownField::new("s02", 0..3),
            vec![MarkdownField::new("Turn", range_of(text, "Turn"))],
        )]);
    let headings = vec![
        MarkdownHeading::new(
            2,
            line_range(text, s01_start),
            s01.0,
            s01_start..s02_start,
            Some(MarkdownAnchor::new("s01", s01.1.clone(), s01.2)),
        ),
        MarkdownHeading::new(
            2,
            line_range(text, s02_start),
            s02.0,
            s02_start..text.len(),
            Some(MarkdownAnchor::new("s02", s02.1.clone(), s02.2)),
        ),
    ];
    let body = text.find("\n## ").map(|index| index + 1).unwrap_or(0);
    MarkdownSourceView::new("rev-1")
        .with_front_matter(front_matter)
        .with_headings(headings)
        .with_scannable_ranges(std::iter::once(body..text.len()).collect())
}

fn range_of(text: &str, needle: &str) -> std::ops::Range<usize> {
    let start = text.find(needle).expect("the fixture contains the needle");
    start..start + needle.len()
}

fn line_start(text: &str, position: usize) -> usize {
    text[..position].rfind('\n').map_or(0, |index| index + 1)
}

fn line_range(text: &str, start: usize) -> std::ops::Range<usize> {
    match text[start..].find('\n') {
        Some(offset) => start..start + offset,
        None => start..text.len(),
    }
}

fn heading_pair(
    text: &str,
    heading: &str,
    anchor: &str,
) -> (
    std::ops::Range<usize>,
    std::ops::Range<usize>,
    std::ops::Range<usize>,
) {
    let heading_range = range_of(text, heading);
    let anchor_pattern = format!("{{#{anchor}}}");
    let anchor_range = range_of(text, &anchor_pattern);
    let id_start = anchor_range.start + 2;
    (
        heading_range,
        anchor_range,
        id_start..id_start + anchor.len(),
    )
}

fn document_delta(path: &str, text: &str, view: MarkdownSourceView) -> FileDelta {
    parse_source(source(path, text), Some(view))
}

fn node_xml() -> &'static str {
    r#"<video-gen id="shot01" name="转身">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="first-frame" target="shot02" />
  </inputs>
  <prompt>延续 @{script/s02}，@{linxiao/elder} 缓缓转身，@{linxiao/default/clip#last} 收尾。</prompt>
  <markers>
    <marker id="turn-end" name="转身定格" t="3.8s" />
  </markers>
</video-gen>
"#
}

fn image_node_xml() -> &'static str {
    r#"<image-gen id="shot02" name="定场">
  <params provider="studio" model="image-preview" />
  <prompt>@{inn} 的雨夜定场。</prompt>
</image-gen>
"#
}

fn script_node_xml() -> &'static str {
    r#"<text-gen id="script01" name="分镜文案">
  <params provider="studio" model="script-preview" doc-glossary="true" vision="true" />
  <prompt>按 @{script} 写出镜头说明。</prompt>
</text-gen>
"#
}

fn audio_node_xml() -> &'static str {
    r#"<audio-gen id="voice01" name="旁白">
  <params provider="studio" model="voice-preview" mode="tts" />
  <prompt>@{narrator}</prompt>
</audio-gen>
"#
}

fn standard_project() -> SemanticSnapshot {
    let mut update = SemanticUpdate::new().with_defaults(CreativeDefaults::default());
    update = update.with_file(file_delta("entities/linxiao.xml", entity_xml()));
    update = update.with_file(file_delta("entities/inn.xml", location_xml()));
    update = update.with_file(file_delta("entities/ink.xml", style_xml()));
    update = update.with_file(file_delta("entities/narrator.xml", voice_xml()));
    update = update.with_file(document_delta(
        "docs/script.md",
        script_markdown(),
        script_view(),
    ));
    update = update.with_file(file_delta("canvases/main/nodes/shot01.xml", node_xml()));
    update = update.with_file(file_delta("canvases/main/nodes/shot02.xml", image_node_xml()));
    update = update.with_file(file_delta("canvases/main/nodes/voice01.xml", audio_node_xml()));
    update = update.with_file(file_delta("canvases/main/nodes/script01.xml", script_node_xml()));
    update = update.with_file(file_delta(
        "canvases/main/results/shot02.json",
        r#"{"version":2,"node":"shot02","src":"media/outputs/shot02-1.png"}"#,
    ));
    update_snapshot(None, update)
}

fn symbol(value: &str) -> SymbolId {
    SymbolId::parse(value).expect("the symbol id is valid")
}

#[test]
fn snapshot_resolves_members_and_collapses_the_base_variant() {
    let snapshot = standard_project();
    assert!(snapshot.diagnostics("docs/script.md").is_empty());
    assert!(snapshot.diagnostics("canvases/main/nodes/shot01.xml").is_empty());
    let resolved = [
        "@{linxiao}",
        "@{linxiao/default}",
        "@{linxiao/elder}",
        "@{linxiao/default/clip}",
        "@{linxiao/default/front#image}",
        "@{script}",
        "@{script/s01}",
        "@{script/s02#name}",
        "@{shot01/turn-end}",
        "@{media:imports/young.mp4#first}",
    ]
    .iter()
    .map(|value| describe(&resolve(&snapshot, &target(value)).expect("the reference resolves")))
    .collect::<Vec<_>>()
    .join("\n");
    insta::with_settings!({snapshot_path => "../fixtures/compile_policy"}, {
        insta::assert_snapshot!("resolved_members", resolved);
    });
    let base = resolve(&snapshot, &target("@{linxiao}")).expect("the base entity resolves");
    let explicit =
        resolve(&snapshot, &target("@{linxiao/default}")).expect("the base variant resolves");
    assert_eq!(base.address(), explicit.address());
    assert_eq!(base.display_path(), explicit.display_path());
    let media = resolve(&snapshot, &target("@{linxiao/default/clip}")).expect("the media resolves");
    assert_eq!(
        media.media().map(|media| media.path()),
        Some("media/imports/young.mp4")
    );
}

#[test]
fn semantic_diagnostics_follow_the_dsl_rules() {
    let prompt = "@{missing} @{linxiao/nope} @{script/s01#image} @{linxiao/default/front#last} @{shot01#name}";
    let node = format!(
        r#"<image-gen id="probe" name="诊断">
  <params provider="studio" model="image-preview" />
  <prompt>{prompt}</prompt>
</image-gen>
"#
    );
    let mut update = SemanticUpdate::new();
    update = update.with_file(file_delta("entities/linxiao.xml", entity_xml()));
    update = update.with_file(document_delta(
        "docs/script.md",
        script_markdown(),
        script_view(),
    ));
    update = update.with_file(file_delta("canvases/main/nodes/probe.xml", &node));
    update = update.with_file(file_delta("canvases/main/nodes/shot01.xml", node_xml()));
    let snapshot = update_snapshot(None, update);
    let lines = reference_lines(&snapshot, "canvases/main/nodes/probe.xml").join("\n");
    insta::with_settings!({snapshot_path => "../fixtures/compile_policy"}, {
        insta::assert_snapshot!("semantic_diagnostics", lines);
    });
    let codes = snapshot
        .diagnostics("canvases/main/nodes/probe.xml")
        .iter()
        .map(|diagnostic| diagnostic.code().as_str().to_owned())
        .collect::<Vec<_>>();
    assert!(codes.contains(&"project_model.ref.root_missing".to_owned()));
    assert!(codes.contains(&"project_model.ref.member_missing".to_owned()));
    assert!(codes.contains(&"project_model.ref.selector_forbidden".to_owned()));
}

#[test]
fn references_are_indexed_for_language_services() {
    let snapshot = standard_project();
    let usages = snapshot.references(&target("linxiao"));
    assert!(!usages.is_empty());
    assert!(usages.iter().any(|usage| usage.path() == "docs/script.md"));
    let definition =
        definition(&snapshot, &target("@{linxiao/elder}")).expect("the variant resolves");
    assert_eq!(definition.path(), "entities/linxiao.xml");
    let hovered = hover(&snapshot, &target("@{script/s02#name}")).expect("the section resolves");
    assert_eq!(hovered.display_path(), "客栈 · 转身");
    assert_eq!(hovered.address(), "script/s02#name");
}

#[test]
fn completion_is_name_first_and_fuzzy() {
    let snapshot = standard_project();
    let source = "@{林";
    let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 10));
    assert_eq!(items.first().map(|item| item.label()), Some("林霄"));
    assert_eq!(
        items.first().map(|item| item.insert_text()),
        Some("@{linxiao}")
    );
    let source = "@{linx";
    let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 10));
    assert_eq!(
        items.first().map(|item| item.canonical_address()),
        Some("linxiao")
    );
    let source = "@{linxiao/el";
    let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 10));
    assert_eq!(
        items.first().map(|item| item.canonical_address()),
        Some("linxiao/elder")
    );
    let source = "@{linxiao/default/clip#";
    let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 10));
    assert!(
        items
            .iter()
            .any(|item| item.insert_text() == "@{linxiao/default/clip#first}")
    );
    assert!(
        items
            .iter()
            .any(|item| item.insert_text() == "@{linxiao/default/clip#last}")
    );
    let source = "@{script/s01#";
    let items = complete(&snapshot, CompletionQuery::new(source, source.len(), 10));
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].insert_text(), "@{script/s01#name}");
}

#[test]
fn rename_plans_edits_across_files() {
    let snapshot = standard_project();
    let plan = plan_rename(
        &snapshot,
        &project_model::RenameSubject::Reference(target("linxiao/elder")),
        &symbol("senior"),
    )
    .expect("the rename is valid");
    let summary = plan
        .files()
        .iter()
        .map(|file| {
            let edits = file
                .edits()
                .iter()
                .map(|edit| format!("{:?}->{}", edit.range(), edit.replacement()))
                .collect::<Vec<_>>()
                .join(",");
            format!("{} {} {}", file.path(), file.revision(), edits)
        })
        .collect::<Vec<_>>()
        .join("\n");
    insta::with_settings!({snapshot_path => "../fixtures/compile_policy"}, {
        insta::assert_snapshot!("rename_edits", summary);
    });
    assert!(
        plan.files()
            .iter()
            .any(|file| file.path() == "docs/script.md")
    );
    assert!(
        plan.files()
            .iter()
            .any(|file| file.path() == "entities/linxiao.xml")
    );
}

fn image_schema() -> ModelSchema {
    ModelSchema::new("studio", "image-preview")
        .with_catalog_version("2026-12-11")
        .with_capacity(2, 0, 0)
        .with_style_slots(1)
        .with_vision(true)
        .with_role(InputRole::ReferenceImage)
        .with_role(InputRole::StyleReference)
        .with_role(InputRole::FirstFrame)
        .with_parameter(
            "aspect-ratio",
            ParameterRule::new(ParameterValueType::Text).with_default("1:1"),
        )
        .with_parameter(
            "resolution",
            ParameterRule::new(ParameterValueType::Enum)
                .with_allowed_values(["1080p", "1024", "2048"]),
        )
        .with_parameter(
            "fps",
            ParameterRule::new(ParameterValueType::Integer).with_numeric_range(1, 60),
        )
}

fn video_schema() -> ModelSchema {
    ModelSchema::new("studio", "video-preview")
        .with_catalog_version("2026-12-11")
        .with_capacity(2, 1, 1)
        .with_vision(true)
        .with_role(InputRole::ReferenceImage)
        .with_role(InputRole::FirstFrame)
        .with_role(InputRole::LastFrame)
        .with_role(InputRole::ReferenceVideo)
        .with_parameter(
            "duration",
            ParameterRule::new(ParameterValueType::Integer).with_required(true),
        )
}

fn audio_schema(mode: project_model::AudioMode) -> ModelSchema {
    ModelSchema::new("studio", "voice-preview")
        .with_mode(mode)
        .with_capacity(0, 0, 2)
        .with_role(InputRole::VoiceReference)
        .with_role(InputRole::AudioReference)
        .with_voice_parameter("voice")
        .with_parameter(
            "mode",
            ParameterRule::new(ParameterValueType::Enum)
                .with_allowed_values(["tts", "music", "sfx"]),
        )
}

fn text_schema(vision: bool) -> ModelSchema {
    ModelSchema::new("studio", "script-preview")
        .with_capacity(2, 0, 0)
        .with_vision(vision)
        .with_role(InputRole::ReferenceImage)
        .with_parameter("language", ParameterRule::new(ParameterValueType::Text))
}

fn compiled_prompt_text(plan: &CompilePlan) -> String {
    plan.prompt()
        .iter()
        .map(|part| match part {
            PromptPart::Text(text) => text.clone(),
            PromptPart::Language(language) => language.clone(),
            PromptPart::Slot(index) => format!("{{slot:{index}}}"),
            _ => String::new(),
        })
        .collect::<String>()
}

fn plan_text(result: &CompileResult) -> String {
    match result {
        CompileResult::Pending(requests) => format!(
            "pending {}",
            requests
                .iter()
                .map(|request| format!("{}:{}", request.path(), request.category().as_str()))
                .collect::<Vec<_>>()
                .join(",")
        ),
        CompileResult::Invalid(diagnostics) => format!(
            "invalid {}",
            diagnostics
                .iter()
                .map(|diagnostic| format!(
                    "{} {:?} {}",
                    diagnostic.code().as_str(),
                    diagnostic.range(),
                    diagnostic.field().unwrap_or("")
                ))
                .collect::<Vec<_>>()
                .join(",")
        ),
        CompileResult::Ready(plan) => {
            let prompt = plan
                .prompt()
                .iter()
                .map(|part| match part {
                    PromptPart::Text(text) => text.clone(),
                    PromptPart::Slot(index) => format!("[slot {index}]"),
                    PromptPart::Language(language) => format!("[language {language}]"),
                    _ => String::new(),
                })
                .collect::<Vec<_>>()
                .join("");
            let slots = plan
                .slots()
                .iter()
                .map(|slot| {
                    format!(
                        "{}:{}:{}",
                        slot.index(),
                        slot.role().as_str(),
                        slot.source().identity()
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            let params = plan
                .params()
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect::<Vec<_>>()
                .join(",");
            let diagnostics = plan
                .diagnostics()
                .iter()
                .map(|diagnostic| {
                    format!(
                        "{} {}",
                        diagnostic.code().as_str(),
                        diagnostic.severity().as_str()
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("ready prompt={prompt} slots={slots} params={params} diagnostics={diagnostics}")
        }
        _ => String::new(),
    }
}

fn ready_plan(
    snapshot: &SemanticSnapshot,
    node: &str,
    schema: &ModelSchema,
    facts: &MediaFacts,
) -> CompilePlan {
    match compile(snapshot, &symbol(node), schema, facts) {
        CompileResult::Ready(plan) => plan,
        other => panic!("the plan is ready: {}", plan_text(&other)),
    }
}

#[test]
fn compile_policy_covers_entities_consumers_and_fallbacks() {
    let snapshot = standard_project();
    let cases = [
        (
            "character image",
            "@{linxiao}",
            Consumer::ImagePrompt,
            image_schema(),
        ),
        (
            "character video",
            "@{linxiao}",
            Consumer::VideoPrompt,
            video_schema(),
        ),
        (
            "character audio",
            "@{linxiao}",
            Consumer::AudioPrompt(project_model::AudioMode::Tts),
            audio_schema(project_model::AudioMode::Tts),
        ),
        (
            "character text",
            "@{linxiao}",
            Consumer::TextPrompt(TextPromptPolicy::new().with_vision(true)),
            text_schema(true),
        ),
        (
            "location image",
            "@{inn}",
            Consumer::ImagePrompt,
            image_schema(),
        ),
        (
            "style image",
            "@{ink}",
            Consumer::ImagePrompt,
            image_schema(),
        ),
        (
            "voice audio",
            "@{narrator}",
            Consumer::AudioPrompt(project_model::AudioMode::Tts),
            audio_schema(project_model::AudioMode::Tts),
        ),
        (
            "section text",
            "@{script/s02}",
            Consumer::TextPrompt(TextPromptPolicy::new()),
            text_schema(false),
        ),
        (
            "marker video",
            "@{shot01/turn-end}",
            Consumer::VideoPrompt,
            video_schema(),
        ),
    ];
    let mut output = String::new();
    for (label, address, consumer, schema) in cases {
        let resolved = resolve(&snapshot, &target(address)).expect("the target resolves");
        let effect = reference_effect(&resolved, &target(address), consumer.clone(), &schema);
        output.push_str(label);
        output.push_str("\n  fragments=");
        output.push_str(
            &effect
                .fragments()
                .iter()
                .map(|fragment| match fragment {
                    project_model::EffectFragment::Text(text) => text.clone(),
                    project_model::EffectFragment::DocumentBody { address } => {
                        format!("body:{address}")
                    }
                    project_model::EffectFragment::Slot(index) => format!("slot:{index}"),
                    _ => String::new(),
                })
                .collect::<Vec<_>>()
                .join("|"),
        );
        output.push_str("\n  slots=");
        output.push_str(
            &effect
                .slots()
                .iter()
                .map(|slot| {
                    format!(
                        "{}:{}:{}",
                        slot.role().as_str(),
                        slot.transform().as_str(),
                        slot.source().identity()
                    )
                })
                .collect::<Vec<_>>()
                .join(","),
        );
        output.push_str("\n  parameters=");
        output.push_str(
            &effect
                .parameters()
                .iter()
                .map(|parameter| format!("{}={}", parameter.name(), parameter.value()))
                .collect::<Vec<_>>()
                .join(","),
        );
        output.push_str("\n  diagnostics=");
        output.push_str(
            &effect
                .diagnostics()
                .iter()
                .map(|diagnostic| {
                    format!(
                        "{} {}",
                        diagnostic.code().as_str(),
                        diagnostic.severity().as_str()
                    )
                })
                .collect::<Vec<_>>()
                .join(","),
        );
        output.push('\n');
    }
    insta::with_settings!({snapshot_path => "../fixtures/compile_policy"}, {
        insta::assert_snapshot!("consumer_policy", output);
    });
}

#[test]
fn compile_plans_inherit_defaults_and_validate_the_schema() {
    let snapshot = standard_project();
    let image = compile(
        &snapshot,
        &symbol("shot02"),
        &image_schema(),
        &MediaFacts::new(),
    );
    let video = compile(
        &snapshot,
        &symbol("shot01"),
        &video_schema(),
        &MediaFacts::new(),
    );
    let audio = compile(
        &snapshot,
        &symbol("voice01"),
        &audio_schema(project_model::AudioMode::Tts),
        &MediaFacts::new(),
    );
    let text = compile(
        &snapshot,
        &symbol("script01"),
        &text_schema(true),
        &MediaFacts::new(),
    );
    for (label, result) in [
        ("image", image),
        ("video", video),
        ("audio", audio),
        ("text", text),
    ] {
        println!("{label}: {}", plan_text(&result));
    }
    let image = compile(
        &snapshot,
        &symbol("shot02"),
        &image_schema(),
        &MediaFacts::new(),
    );
    assert!(matches!(image, CompileResult::Ready(_)));
    let video = compile(
        &snapshot,
        &symbol("shot01"),
        &video_schema(),
        &MediaFacts::new(),
    );
    assert!(matches!(video, CompileResult::Pending(_)));
    let audio = compile(
        &snapshot,
        &symbol("voice01"),
        &audio_schema(project_model::AudioMode::Tts),
        &MediaFacts::new(),
    );
    assert!(matches!(audio, CompileResult::Ready(_)));
    let text = compile(
        &snapshot,
        &symbol("script01"),
        &text_schema(true),
        &MediaFacts::new(),
    );
    assert!(matches!(text, CompileResult::Ready(_)));
}

#[test]
fn compile_reports_invalid_creative_defaults() {
    let defaults = CreativeDefaults::default();
    let mut update = SemanticUpdate::new().with_defaults(defaults);
    update = update.with_file(file_delta("entities/inn.xml", location_xml()));
    update = update.with_file(file_delta("canvases/main/nodes/shot02.xml", image_node_xml()));
    let snapshot = update_snapshot(None, update);
    let strict = ModelSchema::new("studio", "image-preview")
        .with_capacity(1, 0, 0)
        .with_role(InputRole::ReferenceImage)
        .with_parameter(
            "resolution",
            ParameterRule::new(ParameterValueType::Enum).with_allowed_values(["2048"]),
        );
    let result = compile(&snapshot, &symbol("shot02"), &strict, &MediaFacts::new());
    let codes = match result {
        CompileResult::Invalid(diagnostics) => diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code().as_str().to_owned())
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    assert!(codes.contains(&"generation.invalid_creative_default".to_owned()));
}

#[test]
fn compile_pends_on_missing_media_facts_and_binds_frames_once_known() {
    let node = r#"<video-gen id="cut" name="剪辑">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{linxiao/default/clip#last} 的尾帧</prompt>
</video-gen>
"#;
    let mut update = SemanticUpdate::new();
    update = update.with_file(file_delta("entities/linxiao.xml", entity_xml()));
    update = update.with_file(file_delta("canvases/main/nodes/cut.xml", node));
    let snapshot = update_snapshot(None, update);
    let pending = compile(
        &snapshot,
        &symbol("cut"),
        &video_schema(),
        &MediaFacts::new(),
    );
    assert!(matches!(pending, CompileResult::Pending(_)));
    let mut facts = MediaFacts::new();
    facts.insert(
        "media/imports/young.mp4",
        MediaFactEntry::new()
            .with_duration(project_model::TimeMilliseconds::from_milliseconds(4000))
            .with_frame_times(vec![
                project_model::TimeMilliseconds::from_milliseconds(0),
                project_model::TimeMilliseconds::from_milliseconds(1000),
                project_model::TimeMilliseconds::from_milliseconds(2000),
                project_model::TimeMilliseconds::from_milliseconds(3000),
            ]),
    );
    let ready = compile(&snapshot, &symbol("cut"), &video_schema(), &facts);
    assert!(matches!(ready, CompileResult::Ready(_)));
}

#[test]
fn text_prompts_bind_images_only_when_vision_is_enabled() {
    let plain = r#"<text-gen id="plain" name="无图">
  <params provider="studio" model="script-preview" />
  <prompt>@{linxiao} 站在门口。</prompt>
</text-gen>
"#;
    let explicit = r#"<text-gen id="explicit" name="显式图">
  <params provider="studio" model="script-preview" />
  <prompt>@{linxiao/default/front#image} 作为参考。</prompt>
</text-gen>
"#;
    let vision = r#"<text-gen id="vision" name="有图">
  <params provider="studio" model="script-preview" vision="true" />
  <prompt>@{linxiao} 站在门口。</prompt>
</text-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/linxiao.xml", entity_xml()))
        .with_file(file_delta("canvases/main/nodes/plain.xml", plain))
        .with_file(file_delta("canvases/main/nodes/vision.xml", vision))
        .with_file(file_delta("canvases/main/nodes/explicit.xml", explicit));
    let snapshot = update_snapshot(None, update);
    let without_vision = compile(
        &snapshot,
        &symbol("plain"),
        &text_schema(false),
        &MediaFacts::new(),
    );
    assert!(plan_text(&without_vision).contains("slots= params="));
    let with_vision = compile(
        &snapshot,
        &symbol("vision"),
        &text_schema(true),
        &MediaFacts::new(),
    );
    assert!(plan_text(&with_vision).contains("reference-image"));
    let explicit_image = compile(
        &snapshot,
        &symbol("explicit"),
        &text_schema(false),
        &MediaFacts::new(),
    );
    assert!(!plan_text(&explicit_image).contains("reference-image"));
}

#[test]
fn explicit_entity_media_suppresses_the_implicit_entity_image_slot() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao} 与 @{linxiao/default/full-body}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "entities/linxiao.xml",
                entity_with_alternate_media(),
            ))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let plan = ready_plan(&snapshot, "frame", &image_schema(), &MediaFacts::new());
    let prompt = compiled_prompt_text(&plan);
    assert!(prompt.contains("黑发微乱，穿青色布衣。"), "{prompt}");
    assert!(!prompt.contains("林霄"), "{prompt}");
    assert_eq!(plan.slots().len(), 1);
    assert_eq!(
        plan.slots()[0].source().identity(),
        "media:imports/full-body.png"
    );
}

#[test]
fn explicit_base_variant_media_suppresses_the_implicit_entity_image_slot() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao/default} 与 @{linxiao/default/full-body}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "entities/linxiao.xml",
                entity_with_alternate_media(),
            ))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let plan = ready_plan(&snapshot, "frame", &image_schema(), &MediaFacts::new());
    let prompt = compiled_prompt_text(&plan);
    assert!(prompt.contains("黑发微乱，穿青色布衣。"), "{prompt}");
    assert!(!prompt.contains("林霄"), "{prompt}");
    assert_eq!(plan.slots().len(), 1);
    assert_eq!(
        plan.slots()[0].source().identity(),
        "media:imports/full-body.png"
    );
}

#[test]
fn explicit_image_selector_on_an_entity_is_not_suppressed() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao#image} 与 @{linxiao/default/full-body}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "entities/linxiao.xml",
                entity_with_alternate_media(),
            ))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let plan = ready_plan(&snapshot, "frame", &image_schema(), &MediaFacts::new());
    let identities = plan
        .slots()
        .iter()
        .map(|slot| slot.source().identity())
        .collect::<Vec<_>>();
    assert_eq!(
        identities,
        vec![
            "media:imports/young.png#image".to_owned(),
            "media:imports/full-body.png".to_owned(),
        ]
    );
}

#[test]
fn explicit_audio_media_does_not_suppress_the_implicit_entity_image_slot() {
    let node = r#"<video-gen id="clip" name="片段">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{linxiao} @{linxiao/default/voice}</prompt>
</video-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta(
                "entities/linxiao.xml",
                entity_with_alternate_media(),
            ))
            .with_file(file_delta("canvases/main/nodes/clip.xml", node)),
    );
    let schema = video_schema().with_role(InputRole::LipSyncAudio);
    let plan = ready_plan(&snapshot, "clip", &schema, &MediaFacts::new());
    let roles = plan
        .slots()
        .iter()
        .map(|slot| (slot.role(), slot.source().identity()))
        .collect::<Vec<_>>();
    assert_eq!(
        roles,
        vec![
            (InputRole::ReferenceImage, "media:imports/young.png".to_owned()),
            (InputRole::LipSyncAudio, "media:imports/young.wav".to_owned()),
        ]
    );
}

#[test]
fn graph_detects_cycles_and_plans_layers() {
    let first = r#"<video-gen id="a" name="甲">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{b}</prompt>
</video-gen>
"#;
    let second = r#"<video-gen id="b" name="乙">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{a}</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/a.xml", first))
        .with_file(file_delta("canvases/main/nodes/b.xml", second));
    let snapshot = update_snapshot(None, update);
    let cycle_codes = snapshot
        .diagnostics("canvases/main/nodes/a.xml")
        .iter()
        .chain(snapshot.diagnostics("canvases/main/nodes/b.xml"))
        .filter(|diagnostic| diagnostic.code().as_str() == "dependency_cycle")
        .count();
    assert!(cycle_codes >= 2);
    assert!(plan_run(&snapshot, &[symbol("a")]).is_err());
    let third = r#"<video-gen id="c" name="丙">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{a}</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/a.xml", &first.replace("@{b}", "empty")))
        .with_file(file_delta("canvases/main/nodes/c.xml", third));
    let snapshot = update_snapshot(Some(&snapshot), update);
    let layers = plan_run(&snapshot, &[symbol("c")]).expect("the graph is acyclic");
    let planned = layers
        .layers()
        .iter()
        .map(|layer| {
            layer
                .iter()
                .map(SymbolId::as_str)
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join("|");
    assert!(planned.starts_with('a') || planned.contains("a,b"));
}
fn compiled_snapshot() -> SemanticSnapshot {
    standard_project()
}

#[test]
fn compiled_plans_snapshot_the_policy() {
    let snapshot = compiled_snapshot();
    let mut facts = MediaFacts::new();
    facts.insert(
        "media/imports/young.mp4",
        MediaFactEntry::new()
            .with_duration(project_model::TimeMilliseconds::from_milliseconds(4000))
            .with_frame_times(vec![
                project_model::TimeMilliseconds::from_milliseconds(0),
                project_model::TimeMilliseconds::from_milliseconds(1000),
                project_model::TimeMilliseconds::from_milliseconds(2000),
                project_model::TimeMilliseconds::from_milliseconds(3000),
            ]),
    );
    let mut output = String::new();
    for (label, node, schema) in [
        ("image", "shot02", image_schema()),
        ("video", "shot01", video_schema()),
        (
            "audio",
            "voice01",
            audio_schema(project_model::AudioMode::Tts),
        ),
        ("text", "script01", text_schema(true)),
    ] {
        output.push_str(label);
        output.push_str(": ");
        output.push_str(&plan_text(&compile(
            &snapshot,
            &symbol(node),
            &schema,
            &facts,
        )));
        output.push('\n');
    }
    insta::with_settings!({snapshot_path => "../fixtures/compile_policy"}, {
        insta::assert_snapshot!("compiled_plans", output);
    });
    let text = plan_text(&compile(
        &snapshot,
        &symbol("script01"),
        &text_schema(true),
        &facts,
    ));
    assert!(text.contains("老年: 须发花白"));
}

#[test]
fn compile_deduplicates_references_and_falls_back_on_capacity() {
    let node = r#"<image-gen id="repeat" name="重复">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao} 与 @{linxiao/default}，还有 @{linxiao}。</prompt>
</image-gen>
"#;
    let mut update = SemanticUpdate::new();
    update = update.with_file(file_delta("entities/linxiao.xml", entity_xml()));
    update = update.with_file(file_delta("canvases/main/nodes/repeat.xml", node));
    let snapshot = update_snapshot(None, update);
    let plan = compile(
        &snapshot,
        &symbol("repeat"),
        &image_schema(),
        &MediaFacts::new(),
    );
    let text = plan_text(&plan);
    assert!(text.contains(
        "[slot 0]黑发微乱，穿青色布衣。 与 [slot 0]，还有 [slot 0]。"
    ));
    let narrow = ModelSchema::new("studio", "image-preview")
        .with_capacity(0, 0, 0)
        .with_role(InputRole::ReferenceImage)
        .with_parameter(
            "resolution",
            ParameterRule::new(ParameterValueType::Enum).with_allowed_values(["1080p"]),
        );
    let plan = compile(&snapshot, &symbol("repeat"), &narrow, &MediaFacts::new());
    let text = plan_text(&plan);
    assert!(text.contains("implicit_slot_dropped warning"));
    let missing = r#"<image-gen id="needs" name="缺图">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="first-frame" target="linxiao/elder" />
  </inputs>
  <prompt>没有媒体</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/needs.xml", missing));
    let snapshot = update_snapshot(Some(&snapshot), update);
    let plan = compile(
        &snapshot,
        &symbol("needs"),
        &image_schema(),
        &MediaFacts::new(),
    );
    let text = plan_text(&plan);
    assert!(text.contains("no_variant_media"));
}

#[test]
fn bare_character_image_and_video_prompts_compile_marker_and_description_without_name() {
    let image_node = r#"<image-gen id="still" name="Still">
  <params provider="studio" model="image-preview" />
  <prompt>Rainy night: @{linxiao} opens the door.</prompt>
</image-gen>
"#;
    let video_node = r#"<video-gen id="clip" name="Clip">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>Rainy night: @{linxiao} opens the door.</prompt>
</video-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/still.xml", image_node))
            .with_file(file_delta("canvases/main/nodes/clip.xml", video_node)),
    );
    for (node, schema) in [("still", image_schema()), ("clip", video_schema())] {
        let plan = ready_plan(&snapshot, node, &schema, &MediaFacts::new());
        assert_eq!(plan.slots().len(), 1);
        assert_eq!(plan.slots()[0].role(), InputRole::ReferenceImage);
        let parts = plan.prompt();
        let marker = parts
            .iter()
            .position(|part| matches!(part, PromptPart::Slot(0)))
            .expect("the slot marker is present");
        let description = parts
            .iter()
            .position(|part| {
                matches!(part, PromptPart::Text(text) if text == "黑发微乱，穿青色布衣。")
            })
            .expect("the visual description is present");
        assert!(marker < description);
        assert!(parts.iter().all(|part| !matches!(
            part,
            PromptPart::Text(text) if text.contains("林霄")
        )));
        assert!(plan.diagnostics().iter().all(|diagnostic| {
            diagnostic.code() != DiagnosticCode::PROMPT_CHARACTER_NAME
        }));
    }
}

#[test]
fn bare_character_without_description_contributes_only_the_marker() {
    let entity = r#"<entity id="silent" kind="character" name="无名">
  <variant id="default" name="默认">
    <desc />
    <media id="front" src="media/imports/silent.png" />
  </variant>
</entity>
"#;
    let node = r#"<image-gen id="still" name="Still">
  <params provider="studio" model="image-preview" />
  <prompt>@{silent}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/silent.xml", entity))
            .with_file(file_delta("canvases/main/nodes/still.xml", node)),
    );
    let plan = ready_plan(&snapshot, "still", &image_schema(), &MediaFacts::new());
    assert_eq!(plan.slots().len(), 1);
    assert_eq!(compiled_prompt_text(&plan), "{slot:0}");
    assert!(plan.diagnostics().iter().all(|diagnostic| {
        diagnostic.code() != DiagnosticCode::PROMPT_CHARACTER_NAME
    }));
}

#[test]
fn bare_character_without_description_or_marker_falls_back_to_name_with_warning() {
    let entity = r#"<entity id="silent" kind="character" name="无名">
  <variant id="default" name="默认">
    <desc />
  </variant>
</entity>
"#;
    let node = r#"<image-gen id="still" name="Still">
  <params provider="studio" model="image-preview" />
  <prompt>@{silent}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/silent.xml", entity))
            .with_file(file_delta("canvases/main/nodes/still.xml", node)),
    );
    let plan = ready_plan(&snapshot, "still", &image_schema(), &MediaFacts::new());
    assert!(plan.slots().is_empty());
    assert_eq!(compiled_prompt_text(&plan), "无名");
    let warning = plan
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
        .expect("the fallback name emits a warning");
    assert_eq!(warning.severity(), Severity::Warning);
    assert_eq!(warning.value(), Some("无名"));
}

#[test]
fn bare_character_without_description_on_semantic_omit_model_falls_back_to_name_with_warning() {
    let entity = r#"<entity id="silent" kind="character" name="无名">
  <variant id="default" name="默认">
    <desc />
    <media id="front" src="media/imports/silent.png" />
  </variant>
</entity>
"#;
    let node = r#"<image-gen id="still" name="Still">
  <params provider="studio" model="image-preview" />
  <prompt>@{silent}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/silent.xml", entity))
            .with_file(file_delta("canvases/main/nodes/still.xml", node)),
    );
    let schema = image_schema().with_prompt_markers(false, false, false);
    let compile_prompt = |prompt: &str| match compile_prompt_for_preview(
        &snapshot,
        &symbol("still"),
        &schema,
        &MediaFacts::new(),
        prompt,
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("expected a ready plan: {}", plan_text(&other)),
    };
    let warning_count = |plan: &CompilePlan| {
        plan.diagnostics()
            .iter()
            .filter(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
            .count()
    };
    let plan = compile_prompt("@{silent}");
    assert_eq!(plan.slots().len(), 1);
    assert!(plan.prompt().iter().any(|part| {
        matches!(part, PromptPart::Text(text) if text == "无名")
    }));
    assert_eq!(warning_count(&plan), 1);
    let warning = plan
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
        .expect("the fallback name emits a warning");
    assert_eq!(warning.severity(), Severity::Warning);
    assert_eq!(warning.value(), Some("无名"));
    let repeated = compile_prompt("@{silent} 与 @{silent}");
    assert_eq!(repeated.slots().len(), 1);
    assert_eq!(compiled_prompt_text(&repeated).matches("无名").count(), 2);
    assert_eq!(warning_count(&repeated), 1);
    let quoted = compile_prompt("她说：「@{silent}」");
    assert!(quoted.prompt().iter().any(|part| {
        matches!(part, PromptPart::Text(text) if text == "无名")
    }));
    assert_eq!(warning_count(&quoted), 0);
}

#[test]
fn character_reference_on_model_without_inline_markers_keeps_description_only() {
    let node = r#"<image-gen id="still" name="Still">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/still.xml", node)),
    );
    let schema = ModelSchema::new("studio", "image-preview");
    let plan = ready_plan(&snapshot, "still", &schema, &MediaFacts::new());
    assert!(plan.slots().is_empty());
    assert_eq!(compiled_prompt_text(&plan), "黑发微乱，穿青色布衣。");
    assert!(plan.diagnostics().iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::IMPLICIT_SLOT_DROPPED
    }));
    assert!(plan.diagnostics().iter().all(|diagnostic| {
        diagnostic.code() != DiagnosticCode::PROMPT_CHARACTER_NAME
    }));
}

#[test]
fn bare_location_drops_its_name_and_a_neutral_prop_keeps_it() {
    let prop = r#"<entity id="lantern" kind="prop" name="纸灯">
  <variant id="default" name="默认">
    <desc>暖红光。</desc>
    <media id="front" src="media/imports/lantern.png" />
  </variant>
</entity>
"#;
    let node = r#"<image-gen id="still" name="Still">
  <params provider="studio" model="image-preview" />
  <prompt>@{inn} 与 @{lantern}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/inn.xml", location_xml()))
            .with_file(file_delta("entities/lantern.xml", prop))
            .with_file(file_delta("canvases/main/nodes/still.xml", node)),
    );
    let plan = ready_plan(&snapshot, "still", &image_schema(), &MediaFacts::new());
    assert_eq!(plan.slots().len(), 2);
    assert_eq!(
        compiled_prompt_text(&plan),
        "雨夜里透出暖黄灯光的木质客栈。{slot:0} 与 纸灯: 暖红光。{slot:1}"
    );
    assert!(character_name_warnings(&plan).is_empty());
}

fn entity_source(id: &str, kind: &str, name: &str, description: &str, image: bool) -> String {
    let media = if image {
        format!("\n    <media id=\"still\" src=\"media/imports/{id}.png\" />")
    } else {
        String::new()
    };
    format!(
        "<entity id=\"{id}\" kind=\"{kind}\" name=\"{name}\">\n  <variant id=\"default\" name=\"默认\">\n    <desc>{description}</desc>{media}\n  </variant>\n</entity>\n"
    )
}

fn still_snapshot(entities: &[(&str, String)]) -> SemanticSnapshot {
    let node = r#"<image-gen id="still" name="Still">
  <params provider="studio" model="image-preview" />
  <prompt>Rain.</prompt>
</image-gen>
"#;
    let update = entities.iter().fold(
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/still.xml", node)),
        |update, (path, text)| update.with_file(file_delta(path, text)),
    );
    update_snapshot(None, update)
}

fn still_plan(snapshot: &SemanticSnapshot, schema: &ModelSchema, prompt: &str) -> CompilePlan {
    match compile_prompt_for_preview(
        snapshot,
        &symbol("still"),
        schema,
        &MediaFacts::new(),
        prompt,
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("expected a ready plan: {}", plan_text(&other)),
    }
}

fn character_name_warnings(plan: &CompilePlan) -> Vec<(Option<&str>, Option<&str>, Option<&str>)> {
    plan.diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
        .map(|diagnostic| {
            (
                diagnostic.value(),
                diagnostic.field(),
                diagnostic.related().first().and_then(|related| related.path()),
            )
        })
        .collect()
}

#[test]
fn character_owned_location_and_prop_names_stay_out_of_visual_prompts() {
    let snapshot = still_snapshot(&[
        (
            "entities/bedroom.xml",
            entity_source("bedroom", "location", "林霄的卧室", "木床靠窗。", false),
        ),
        (
            "entities/pendant.xml",
            entity_source("pendant", "prop", "林霄的玉佩", "青白色圆形玉佩。", false),
        ),
        (
            "entities/sword.xml",
            entity_source("sword", "prop", "林霄的剑", "", false),
        ),
        (
            "entities/attic.xml",
            entity_source("attic", "location", "林霄的阁楼", "", false),
        ),
    ]);
    let compile_prompt = |prompt: &str| still_plan(&snapshot, &image_schema(), prompt);
    let bedroom = compile_prompt("@{bedroom}");
    assert_eq!(compiled_prompt_text(&bedroom), "木床靠窗。");
    assert!(character_name_warnings(&bedroom).is_empty());
    for (prompt, text, address, path) in [
        (
            "看@{pendant}",
            "看青白色圆形玉佩。",
            "pendant",
            "entities/pendant.xml",
        ),
        ("看@{sword}", "看林霄的剑", "sword", "entities/sword.xml"),
        ("看@{attic}", "看林霄的阁楼", "attic", "entities/attic.xml"),
    ] {
        let plan = compile_prompt(prompt);
        assert_eq!(compiled_prompt_text(&plan), text);
        assert_eq!(
            character_name_warnings(&plan),
            [(Some("林霄"), Some(address), Some(path))],
            "{prompt}"
        );
        let warning = plan
            .diagnostics()
            .iter()
            .find(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
            .expect("the owner name emits a warning");
        assert_eq!(warning.severity(), Severity::Warning);
        assert_eq!(warning.range(), &("看".len()..prompt.len()));
    }
    let location = resolve(&snapshot, &target("@{bedroom}")).expect("the location resolves");
    let effect = reference_effect(
        &location,
        &target("@{bedroom}"),
        Consumer::TextPrompt(TextPromptPolicy::new()),
        &text_schema(false),
    );
    assert!(effect.fragments().iter().any(|fragment| matches!(
        fragment,
        project_model::EffectFragment::Text(text) if text == "林霄的卧室: 木床靠窗。"
    )));
}

#[test]
fn character_names_and_aliases_in_expanded_text_point_to_the_source_entity() {
    let snapshot = still_snapshot(&[(
        "entities/hall.xml",
        entity_source(
            "hall",
            "location",
            "大厅",
            "林霄的画像挂在墙上，Lin Xiao 站在门边，牌匾写着「林霄」。",
            false,
        ),
    )]);
    let compile_prompt = |prompt: &str| still_plan(&snapshot, &image_schema(), prompt);
    let source = Some("entities/hall.xml");
    for prompt in ["@{hall}", "@{hall#desc}", "@{hall} 与 @{hall#desc}"] {
        assert_eq!(
            character_name_warnings(&compile_prompt(prompt)),
            [
                (Some("Lin Xiao"), Some("hall"), source),
                (Some("林霄"), Some("hall"), source),
            ],
            "{prompt}"
        );
    }
    assert!(character_name_warnings(&compile_prompt("她说：「@{hall#desc}」")).is_empty());
    for (prompt, name) in [
        ("Lin Xiao 推门。", "Lin Xiao"),
        ("@{linxiao#name} 推门。", "林霄"),
    ] {
        assert_eq!(
            character_name_warnings(&compile_prompt(prompt)),
            [(Some(name), None, None)],
            "{prompt}"
        );
    }
}

#[test]
fn long_default_style_descriptions_are_reported_once() {
    let long = "墨".repeat(STYLE_DEFAULT_MAX_CHARS + 1);
    let limit = "墨".repeat(STYLE_DEFAULT_MAX_CHARS);
    let snapshot = still_snapshot(&[
        (
            "entities/long.xml",
            entity_source("long", "style", "长风格", &long, false),
        ),
        (
            "entities/limit.xml",
            entity_source("limit", "style", "短风格", &limit, false),
        ),
    ]);
    let findings = |prompt: &str| {
        still_plan(&snapshot, &image_schema(), prompt)
            .diagnostics()
            .iter()
            .filter(|diagnostic| diagnostic.code() == DiagnosticCode::STYLE_DEFAULT_LONG)
            .cloned()
            .collect::<Vec<_>>()
    };
    for prompt in [
        "@{long}",
        "@{long/default} 与 @{long}",
        "@{long#desc}",
        "@{long/default#desc}",
        "@{long#desc} 与 @{long}",
    ] {
        let found = findings(prompt);
        assert_eq!(found.len(), 1, "{prompt}");
        assert_eq!(found[0].severity(), Severity::Info);
        assert_eq!(found[0].field(), Some("long"));
        assert_eq!(found[0].value(), Some("81"));
        assert_eq!(found[0].range().start, 0);
        assert_eq!(found[0].revision(), "rev-1");
        assert_eq!(found[0].related()[0].path(), Some("entities/long.xml"));
        assert_eq!(found[0].related()[0].revision(), "rev-1");
    }
    for prompt in ["@{limit}", "@{limit#desc}", "@{long#name}"] {
        assert!(findings(prompt).is_empty(), "{prompt}");
    }
}

#[test]
fn style_images_fall_back_behind_subjects_and_prefer_the_style_slot() {
    let snapshot = still_snapshot(&[
        ("entities/ink.xml", style_xml().to_owned()),
        ("entities/inn.xml", location_xml().to_owned()),
        (
            "entities/film.xml",
            entity_source("film", "style", "Film", "Muted grain", true),
        ),
    ]);
    let slots = |plan: &CompilePlan| {
        plan.slots()
            .iter()
            .map(|slot| (slot.role(), slot.source().identity()))
            .collect::<Vec<_>>()
    };
    let without_style_slots = |images: usize| {
        ModelSchema::new("studio", "image-preview")
            .with_capacity(images, 0, 0)
            .with_role(InputRole::ReferenceImage)
    };
    let prompt = "@{ink}，@{linxiao} 在 @{inn}";
    let roomy = still_plan(&snapshot, &without_style_slots(3), prompt);
    assert_eq!(
        compiled_prompt_text(&roomy),
        "style: 淡墨渲染，留白（参考图仅提供色调与材质笔触）{slot:2}，{slot:0}黑发微乱，穿青色布衣。 在 雨夜里透出暖黄灯光的木质客栈。{slot:1}"
    );
    assert_eq!(
        slots(&roomy),
        [
            (InputRole::ReferenceImage, "media:imports/young.png".to_owned()),
            (InputRole::ReferenceImage, "media:imports/inn.png".to_owned()),
            (InputRole::ReferenceImage, "media:imports/ink.png".to_owned()),
        ]
    );
    let tight = still_plan(&snapshot, &without_style_slots(2), prompt);
    assert_eq!(
        compiled_prompt_text(&tight),
        "style: 淡墨渲染，留白，{slot:0}黑发微乱，穿青色布衣。 在 雨夜里透出暖黄灯光的木质客栈。{slot:1}"
    );
    assert!(tight.diagnostics().iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::IMPLICIT_SLOT_DROPPED
    }));
    let english = still_plan(&snapshot, &without_style_slots(1), "@{film}");
    assert_eq!(
        compiled_prompt_text(&english),
        "style: Muted grain (reference image supplies only palette, texture and finish){slot:0}"
    );
    let selected = still_plan(&snapshot, &image_schema(), "@{ink#image} @{linxiao}");
    assert_eq!(
        slots(&selected),
        [
            (InputRole::StyleReference, "media:imports/ink.png#image".to_owned()),
            (InputRole::ReferenceImage, "media:imports/young.png".to_owned()),
        ]
    );
    let bare = still_plan(&snapshot, &image_schema(), "@{ink}");
    assert_eq!(compiled_prompt_text(&bare), "style: 淡墨渲染，留白{slot:0}");
}

#[test]
fn repeated_bare_references_reuse_the_marker_without_repeating_text() {
    let snapshot = still_snapshot(&[
        ("entities/inn.xml", location_xml().to_owned()),
        (
            "entities/bedroom.xml",
            entity_source("bedroom", "location", "林霄的卧室", "木床靠窗。", true),
        ),
        (
            "entities/pendant.xml",
            entity_source("pendant", "prop", "林霄的玉佩", "青白色圆形玉佩。", true),
        ),
        (
            "entities/lantern.xml",
            entity_source("lantern", "prop", "纸灯", "暖红光。", true),
        ),
    ]);
    let marked = image_schema();
    let unmarked = image_schema().with_prompt_markers(false, false, false);
    let full = image_schema().with_capacity(0, 0, 0);
    for (prompt, schema, expected) in [
        (
            "@{linxiao}|@{linxiao}",
            &marked,
            "{slot:0}黑发微乱，穿青色布衣。|{slot:0}",
        ),
        (
            "@{linxiao}|@{linxiao}",
            &unmarked,
            "{slot:0}黑发微乱，穿青色布衣。|",
        ),
        (
            "@{inn}|@{inn}",
            &marked,
            "雨夜里透出暖黄灯光的木质客栈。{slot:0}|{slot:0}",
        ),
        (
            "@{inn}|@{inn}",
            &unmarked,
            "雨夜里透出暖黄灯光的木质客栈。{slot:0}|客栈",
        ),
        (
            "@{inn}|@{inn}",
            &full,
            "雨夜里透出暖黄灯光的木质客栈。|客栈",
        ),
        (
            "@{bedroom}|@{bedroom}",
            &marked,
            "木床靠窗。{slot:0}|{slot:0}",
        ),
        (
            "@{bedroom}|@{bedroom}",
            &unmarked,
            "木床靠窗。{slot:0}|",
        ),
        (
            "@{pendant}|@{pendant}",
            &marked,
            "青白色圆形玉佩。{slot:0}|{slot:0}",
        ),
        (
            "@{pendant}|@{pendant}",
            &unmarked,
            "青白色圆形玉佩。{slot:0}|",
        ),
        (
            "@{lantern}|@{lantern}",
            &marked,
            "纸灯: 暖红光。{slot:0}|纸灯",
        ),
    ] {
        let plan = still_plan(&snapshot, schema, prompt);
        assert_eq!(compiled_prompt_text(&plan), expected, "{prompt}");
        assert_eq!(
            character_name_warnings(&plan).len(),
            usize::from(prompt.contains("pendant")),
            "{prompt}"
        );
    }
}

fn anchored(entity: &str, anchor: &str) -> String {
    entity.replacen(
        "</desc>\n",
        &format!("</desc>\n    <anchor lang=\"en\">{anchor}</anchor>\n"),
        1,
    )
}

fn anchored_video_plan(entity: &str, prompt: &str, schema: &ModelSchema) -> CompilePlan {
    let node = format!(
        r#"<video-gen id="clip" name="Clip">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>{prompt}</prompt>
</video-gen>
"#
    );
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/subject.xml", entity))
            .with_file(file_delta("canvases/main/nodes/clip.xml", &node)),
    );
    ready_plan(&snapshot, "clip", schema, &MediaFacts::new())
}

#[test]
fn english_body_video_models_expand_the_english_anchor_without_chinese_text() {
    let english = video_schema().with_prefer_english_anchor(true);
    for (entity, id) in [
        (entity_xml(), "linxiao"),
        (location_xml(), "inn"),
        (style_xml(), "ink"),
    ] {
        let entity = anchored(entity, "an english look");
        let prompt = format!("Rain. @{{{id}}} waits, then @{{{id}}} leaves.");
        let plan = anchored_video_plan(&entity, &prompt, &english);
        assert_eq!(
            compiled_prompt_text(&plan),
            "Rain. {slot:0}an english look waits, then an english look leaves.",
            "{id}"
        );
        assert_eq!(plan.slots().len(), 1);
        let unpreferred = anchored_video_plan(&entity, &prompt, &video_schema());
        assert!(!compiled_prompt_text(&unpreferred).contains("an english look"));
    }
}

#[test]
fn english_body_video_models_keep_the_fallback_and_fingerprint_without_an_anchor() {
    let english = video_schema().with_prefer_english_anchor(true);
    for (entity, id) in [(entity_xml(), "linxiao"), (location_xml(), "inn")] {
        let prompt = format!("@{{{id}}} waits.");
        let plain = anchored_video_plan(entity, &prompt, &video_schema());
        let preferred = anchored_video_plan(entity, &prompt, &english);
        assert_eq!(plain.prompt(), preferred.prompt());
        assert_eq!(plain.fingerprint(), preferred.fingerprint());
    }
}

#[test]
fn editing_the_english_anchor_changes_the_fingerprint() {
    let english = video_schema().with_prefer_english_anchor(true);
    let first = anchored(entity_xml(), "a man in a blue robe");
    let second = anchored(entity_xml(), "a man in a red robe");
    for prompt in ["@{linxiao} waits.", "@{linxiao#anchor} waits."] {
        assert_ne!(
            anchored_video_plan(&first, prompt, &english).fingerprint(),
            anchored_video_plan(&second, prompt, &english).fingerprint(),
            "{prompt}"
        );
    }
}

#[test]
fn anchor_selector_expands_text_only_and_warns_when_the_anchor_is_missing() {
    let entity = anchored(entity_xml(), "a man in a blue robe");
    for prompt in ["@{linxiao#anchor}", "@{linxiao/default#anchor}"] {
        let plan = anchored_video_plan(&entity, prompt, &video_schema());
        assert_eq!(compiled_prompt_text(&plan), "a man in a blue robe");
        assert!(plan.slots().is_empty());
        assert!(
            plan.diagnostics()
                .iter()
                .all(|diagnostic| diagnostic.code() != DiagnosticCode::ANCHOR_MISSING)
        );
    }
    let fallback = anchored_video_plan(&entity, "@{linxiao/elder#anchor}", &video_schema());
    assert_eq!(compiled_prompt_text(&fallback), "须发花白。");
    assert!(fallback.slots().is_empty());
    let warning = fallback
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::ANCHOR_MISSING)
        .expect("the missing anchor emits a warning");
    assert_eq!(warning.severity(), Severity::Warning);
}

#[test]
fn ordered_image_slots_put_frames_before_references() {
    let node = r#"<video-gen id="clip" name="Clip">
  <params provider="studio" model="video-preview" duration="4" />
  <inputs>
    <ref role="reference-image" target="media:imports/one.png" />
    <ref role="last-frame" target="media:imports/last.png" />
    <ref role="reference-video" target="media:imports/motion.mp4" />
    <ref role="reference-image" target="media:imports/two.png" />
    <ref role="first-frame" target="media:imports/first.png" />
  </inputs>
  <prompt>Rain.</prompt>
</video-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/clip.xml", node)),
    );
    let schema = video_schema().with_capacity(4, 1, 0);
    let plan = ready_plan(&snapshot, "clip", &schema, &MediaFacts::new());
    assert_eq!(plan.slots().len(), 5);
    let paths = plan
        .ordered_image_slots()
        .into_iter()
        .filter_map(|slot| match slot.source() {
            SlotSource::Media { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        paths,
        [
            "media/imports/first.png",
            "media/imports/last.png",
            "media/imports/one.png",
            "media/imports/two.png",
        ]
    );
}

#[test]
fn text_prompt_bare_character_keeps_name() {
    let node = r#"<text-gen id="writer" name="Writer">
  <params provider="studio" model="script-preview" />
  <prompt>@{linxiao}</prompt>
</text-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/writer.xml", node)),
    );
    let plan = ready_plan(&snapshot, "writer", &text_schema(false), &MediaFacts::new());
    assert!(plan.slots().is_empty());
    assert_eq!(compiled_prompt_text(&plan), "林霄: 黑发微乱，穿青色布衣。");
    assert!(plan.diagnostics().iter().all(|diagnostic| {
        diagnostic.code() != DiagnosticCode::PROMPT_CHARACTER_NAME
    }));
}

#[test]
fn character_name_selector_warns_outside_dialogue_in_video_prompts() {
    let node = r#"<video-gen id="clip" name="Clip">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>@{linxiao}</prompt>
</video-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/clip.xml", node)),
    );
    let compile_prompt = |prompt: &str| match compile_prompt_for_preview(
        &snapshot,
        &symbol("clip"),
        &video_schema(),
        &MediaFacts::new(),
        prompt,
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("expected a ready plan: {}", plan_text(&other)),
    };
    let plan = compile_prompt("@{linxiao#name} opens the door.");
    let warnings = plan
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
        .collect::<Vec<_>>();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].severity(), Severity::Warning);
    assert_eq!(warnings[0].value(), Some("林霄"));
    assert_eq!(warnings[0].range(), &(0..15));
    let quoted = compile_prompt("她说：「@{linxiao#name}，走吧。」");
    assert!(quoted.diagnostics().iter().all(|diagnostic| {
        diagnostic.code() != DiagnosticCode::PROMPT_CHARACTER_NAME
    }));
}

#[test]
fn plain_text_character_name_warns_outside_dialogue_and_ignores_quotes_and_short_names() {
    let short_entity = r#"<entity id="short_name" kind="character" name="甲">
  <variant id="default" name="默认">
    <desc>短名。</desc>
  </variant>
</entity>
"#;
    let english_entity = r#"<entity id="alice" kind="character" name="Alice">
  <variant id="default" name="默认">
    <desc>Blonde hair.</desc>
  </variant>
</entity>
"#;
    let node = r#"<video-gen id="clip" name="Clip">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>@{linxiao}</prompt>
</video-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("entities/short_name.xml", short_entity))
            .with_file(file_delta("entities/alice.xml", english_entity))
            .with_file(file_delta("canvases/main/nodes/clip.xml", node)),
    );
    let compile_prompt = |prompt: &str| match compile_prompt_for_preview(
        &snapshot,
        &symbol("clip"),
        &video_schema(),
        &MediaFacts::new(),
        prompt,
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("expected a ready plan: {}", plan_text(&other)),
    };
    let warning_count = |plan: &CompilePlan| {
        plan.diagnostics()
            .iter()
            .filter(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
            .count()
    };
    let plain = compile_prompt("林霄推门。");
    assert_eq!(warning_count(&plain), 1);
    let plain_warning = plain
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
        .expect("the plain name emits a warning");
    assert_eq!(plain_warning.severity(), Severity::Warning);
    assert_eq!(plain_warning.value(), Some("林霄"));
    assert_eq!(plain_warning.range(), &(0..6));
    for prompt in [
        "「林霄」推门。",
        "“林霄”推门。",
        "『林霄』推门。",
        "\"林霄\"推门。",
        "'林霄'推门。",
    ] {
        let plan = compile_prompt(prompt);
        assert_eq!(warning_count(&plan), 0, "{prompt}");
    }
    let short = compile_prompt("甲推门。");
    assert_eq!(warning_count(&short), 0);
    let inside_word = compile_prompt("Malice walks in.");
    assert_eq!(warning_count(&inside_word), 0);
    let whole_word = compile_prompt("Alice walks in.");
    assert_eq!(warning_count(&whole_word), 1);
    let whole_word_warning = whole_word
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
        .expect("the whole name emits a warning");
    assert_eq!(whole_word_warning.value(), Some("Alice"));
    let repeated = compile_prompt("林霄推门。林霄回头。");
    assert_eq!(warning_count(&repeated), 1);
    let cjk_substring = compile_prompt("林霄儿推门。");
    assert_eq!(warning_count(&cjk_substring), 1);
    let cjk_substring_warning = cjk_substring
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
        .expect("the CJK name is matched inside a longer word");
    assert_eq!(cjk_substring_warning.value(), Some("林霄"));
}

#[test]
fn plain_name_warning_prefers_longer_character_names() {
    let longer_cjk = r#"<entity id="linxiaoer" kind="character" name="林霄儿">
  <variant id="default" name="默认">
    <desc>少年。</desc>
  </variant>
</entity>
"#;
    let alice_smith = r#"<entity id="alice_smith" kind="character" name="Alice Smith">
  <variant id="default" name="默认">
    <desc>Blonde hair.</desc>
  </variant>
</entity>
"#;
    let alice = r#"<entity id="alice" kind="character" name="Alice">
  <variant id="default" name="默认">
    <desc>Blonde hair.</desc>
  </variant>
</entity>
"#;
    let node = r#"<video-gen id="clip" name="Clip">
  <params provider="studio" model="video-preview" duration="4" />
  <prompt>@{linxiao}</prompt>
</video-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("entities/linxiaoer.xml", longer_cjk))
            .with_file(file_delta("entities/alice.xml", alice))
            .with_file(file_delta("entities/alice_smith.xml", alice_smith))
            .with_file(file_delta("canvases/main/nodes/clip.xml", node)),
    );
    let compile_prompt = |prompt: &str| match compile_prompt_for_preview(
        &snapshot,
        &symbol("clip"),
        &video_schema(),
        &MediaFacts::new(),
        prompt,
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("expected a ready plan: {}", plan_text(&other)),
    };
    let warnings = |plan: &CompilePlan| -> Vec<String> {
        plan.diagnostics()
            .iter()
            .filter(|diagnostic| diagnostic.code() == DiagnosticCode::PROMPT_CHARACTER_NAME)
            .filter_map(|diagnostic| diagnostic.value().map(str::to_owned))
            .collect()
    };
    let cjk = compile_prompt("林霄儿推门。");
    assert_eq!(warnings(&cjk), vec!["林霄儿".to_owned()]);
    let latin = compile_prompt("Alice Smith walks in.");
    assert_eq!(warnings(&latin), vec!["Alice Smith".to_owned()]);
}

#[test]
fn preview_binds_pending_upstream_slots_while_execution_reports_them() {
    let upstream = r#"<image-gen id="su-bai-village" name="苏白 阳墓村时期 面部主视图">
  <params provider="studio" model="image-preview" />
  <prompt>studio portrait</prompt>
</image-gen>
"#;
    let image_downstream = r#"<image-gen id="same-face" name="同一个人">
  <params provider="studio" model="image-preview" />
  <prompt>与阳墓村时期@{su-bai-village}是同一个人。</prompt>
</image-gen>
"#;
    let video_downstream = r#"<video-gen id="turn" name="转身">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>与阳墓村时期@{su-bai-village}是同一个人。</prompt>
</video-gen>
"#;
    let explicit_downstream = r#"<image-gen id="explicit" name="显式输入">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="su-bai-village" />
  </inputs>
  <prompt>继续</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/su-bai-village.xml", upstream))
        .with_file(file_delta("canvases/main/nodes/same-face.xml", image_downstream))
        .with_file(file_delta("canvases/main/nodes/turn.xml", video_downstream))
        .with_file(file_delta("canvases/main/nodes/explicit.xml", explicit_downstream));
    let snapshot = update_snapshot(None, update);
    let image = match compile_for_preview(
        &snapshot,
        &symbol("same-face"),
        &image_schema(),
        &MediaFacts::new(),
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("image preview should be ready: {}", plan_text(&other)),
    };
    assert!(
        image
            .prompt()
            .iter()
            .all(|part| match part {
                PromptPart::Text(text) => !text.contains("苏白 阳墓村时期 面部主视图"),
                PromptPart::Slot(_) | PromptPart::Language(_) => true,
                _ => true,
            })
    );
    assert!(image.prompt().iter().any(|part| matches!(part, PromptPart::Slot(0))));
    assert_eq!(image.slots().len(), 1);
    assert_eq!(image.slots()[0].role(), InputRole::ReferenceImage);
    assert!(matches!(
        image.slots()[0].source(),
        SlotSource::PendingUpstream { node, display_name }
            if node.as_str() == "su-bai-village"
                && display_name.as_str() == "苏白 阳墓村时期 面部主视图"
    ));
    assert!(image.diagnostics().iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::UPSTREAM_OUTPUT_PENDING
            && diagnostic.severity() == Severity::Warning
            && diagnostic.field() == Some("苏白 阳墓村时期 面部主视图")
            && diagnostic.expected() == Some("reference-image")
    }));
    let invalid = compile(
        &snapshot,
        &symbol("same-face"),
        &image_schema(),
        &MediaFacts::new(),
    );
    assert!(matches!(invalid, CompileResult::Invalid(diagnostics) if diagnostics.iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::UPSTREAM_OUTPUT_PENDING
            && diagnostic.severity() == Severity::Error
    })));
    let video = match compile_for_preview(
        &snapshot,
        &symbol("turn"),
        &video_schema(),
        &MediaFacts::new(),
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("video preview should be ready: {}", plan_text(&other)),
    };
    assert_eq!(video.slots().len(), 1);
    assert_eq!(video.slots()[0].role(), InputRole::ReferenceImage);
    assert!(matches!(
        video.slots()[0].source(),
        SlotSource::PendingUpstream { node, .. } if node.as_str() == "su-bai-village"
    ));
    assert!(
        video
            .prompt()
            .iter()
            .all(|part| match part {
                PromptPart::Text(text) => !text.contains("苏白 阳墓村时期 面部主视图"),
                PromptPart::Slot(_) | PromptPart::Language(_) => true,
                _ => true,
            })
    );
    let explicit = match compile_for_preview(
        &snapshot,
        &symbol("explicit"),
        &image_schema(),
        &MediaFacts::new(),
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("explicit preview should be ready: {}", plan_text(&other)),
    };
    assert_eq!(explicit.slots().len(), 1);
    assert!(explicit.slots()[0].required());
    assert!(matches!(
        explicit.slots()[0].source(),
        SlotSource::PendingUpstream { node, .. } if node.as_str() == "su-bai-village"
    ));
}

#[test]
fn explicit_inputs_report_distinct_role_media_and_output_diagnostics() {
    let unsupported = r#"<video-gen id="unsupported" name="不支持角色">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="style-reference" target="linxiao/default/front" />
  </inputs>
  <prompt>镜头</prompt>
</video-gen>
"#;
    let mismatch = r#"<video-gen id="mismatch" name="媒体不符">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="reference-video" target="linxiao/default/front" />
  </inputs>
  <prompt>镜头</prompt>
</video-gen>
"#;
    let frame_mismatch = r#"<video-gen id="frame-mismatch" name="选择器不符">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="reference-video" target="media:imports/young.mp4#first" />
  </inputs>
  <prompt>镜头</prompt>
</video-gen>
"#;
    let source = r#"<video-gen id="source" name="来源">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>片段</prompt>
  <markers>
    <marker id="end" name="结尾" t="1s" />
  </markers>
</video-gen>
"#;
    let missing = r#"<video-gen id="missing" name="缺少输出">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="reference-image" target="source/end" />
  </inputs>
  <prompt>镜头</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/linxiao.xml", entity_xml()))
        .with_file(file_delta("canvases/main/nodes/source.xml", source))
        .with_file(file_delta("canvases/main/nodes/unsupported.xml", unsupported))
        .with_file(file_delta("canvases/main/nodes/mismatch.xml", mismatch))
        .with_file(file_delta("canvases/main/nodes/frame-mismatch.xml", frame_mismatch))
        .with_file(file_delta("canvases/main/nodes/missing.xml", missing));
    let snapshot = update_snapshot(None, update);
    let diagnostic = |node: &str| match compile(
        &snapshot,
        &symbol(node),
        &video_schema(),
        &MediaFacts::new(),
    ) {
        CompileResult::Invalid(diagnostics) => diagnostics
            .into_iter()
            .find(|diagnostic| diagnostic.has_error())
            .expect("an error diagnostic"),
        other => panic!("expected invalid diagnostics: {}", plan_text(&other)),
    };
    let role = diagnostic("unsupported");
    assert_eq!(role.code(), DiagnosticCode::UNSUPPORTED_INPUT_ROLE);
    assert_eq!(role.field(), Some("style-reference"));
    let media = diagnostic("mismatch");
    assert_eq!(media.code(), DiagnosticCode::INCOMPATIBLE_INPUT_MEDIA);
    assert_eq!(media.field(), Some("reference-video"));
    assert_eq!(media.expected(), Some("video"));
    let selector = diagnostic("frame-mismatch");
    assert_eq!(selector.code(), DiagnosticCode::INCOMPATIBLE_INPUT_MEDIA);
    assert_eq!(selector.field(), Some("reference-video"));
    assert_eq!(selector.expected(), Some("video"));
    let output = diagnostic("missing");
    assert_eq!(output.code(), DiagnosticCode::MISSING_OUTPUT);
    assert_eq!(output.field(), Some("结尾"));
    assert_eq!(output.expected(), Some("reference-image"));
}

#[test]
fn pending_upstream_with_incompatible_generation_kind_reports_incompatible_media() {
    let image_source = r#"<image-gen id="still" name="静帧">
  <params provider="studio" model="image-preview" />
  <prompt>still</prompt>
</image-gen>
"#;
    let consumer = r#"<video-gen id="clip" name="视频">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="reference-video" target="still" />
  </inputs>
  <prompt>镜头</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/still.xml", image_source))
        .with_file(file_delta("canvases/main/nodes/clip.xml", consumer));
    let snapshot = update_snapshot(None, update);
    let schema = video_schema();
    let facts = MediaFacts::new();
    for result in [
        compile(&snapshot, &symbol("clip"), &schema, &facts),
        compile_for_preview(&snapshot, &symbol("clip"), &schema, &facts),
    ] {
        let diagnostics = match result {
            CompileResult::Invalid(diagnostics) => diagnostics,
            other => panic!("expected invalid diagnostics: {}", plan_text(&other)),
        };
        let diagnostic = diagnostics
            .into_iter()
            .find(|diagnostic| diagnostic.has_error())
            .expect("an error diagnostic");
        assert_eq!(diagnostic.code(), DiagnosticCode::INCOMPATIBLE_INPUT_MEDIA);
        assert_eq!(diagnostic.field(), Some("reference-video"));
        assert_eq!(diagnostic.expected(), Some("video"));
    }
}

#[test]
fn node_state_reports_missing_output_then_ready_and_plans_existing_outputs() {
    let first = r#"<video-gen id="a" name="甲">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>甲</prompt>
</video-gen>
"#;
    let second = r#"<video-gen id="c" name="丙">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{a}</prompt>
</video-gen>
"#;
    let output_a = r#"{"version":2,"node":"a","src":"media/outputs/a-1.mp4"}"#;
    let output_c = r#"{"version":2,"node":"c","src":"media/outputs/c-1.mp4"}"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("canvases/main/nodes/a.xml", first))
            .with_file(file_delta("canvases/main/nodes/c.xml", second)),
    );
    assert_eq!(
        snapshot.node_state(&symbol("a")),
        Some(NodeState::MissingOutput)
    );
    assert_eq!(
        snapshot.node_state(&symbol("c")),
        Some(NodeState::MissingOutput)
    );
    assert_eq!(snapshot.node_state(&symbol("missing")), None);
    let snapshot = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new()
            .with_file(file_delta("canvases/main/results/a.json", output_a))
            .with_file(file_delta("canvases/main/results/c.json", output_c)),
    );
    assert_eq!(snapshot.node_state(&symbol("a")), Some(NodeState::Ready));
    assert_eq!(snapshot.node_state(&symbol("c")), Some(NodeState::Ready));
    let layers = plan_run(&snapshot, &[symbol("c")]).expect("the graph is acyclic");
    assert_eq!(layers.node_count(), 2);
    let flattened = layers
        .layers()
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    assert!(flattened.contains(&symbol("a")));
    assert!(flattened.contains(&symbol("c")));
}

#[test]
fn self_references_report_a_dependency_cycle() {
    let node = r#"<video-gen id="loop" name="自引用">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{loop}</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/loop.xml", node));
    let snapshot = update_snapshot(None, update);
    assert!(
        snapshot
            .diagnostics("canvases/main/nodes/loop.xml")
            .iter()
            .any(|diagnostic| { diagnostic.code().as_str() == "dependency_cycle" })
    );
    assert_eq!(
        snapshot.node_state(&symbol("loop")),
        Some(NodeState::Invalid)
    );
    assert!(plan_run(&snapshot, &[symbol("loop")]).is_err());
}

#[test]
fn incremental_updates_only_re_resolve_affected_files() {
    let snapshot = standard_project();
    let before = reference_lines(&snapshot, "canvases/main/nodes/shot02.xml");
    let update = SemanticUpdate::new().with_file(file_delta(
        "entities/linxiao.xml",
        &entity_xml()
            .replace("elder", "senior")
            .replace("老年", "暮年"),
    ));
    let updated = update_snapshot(Some(&snapshot), update);
    assert_eq!(reference_lines(&updated, "canvases/main/nodes/shot02.xml"), before);
    let diagnostics = updated.diagnostics("docs/script.md");
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| { diagnostic.code().as_str() == "project_model.ref.member_missing" })
    );
    let removed = SemanticUpdate::new().remove_file("entities/linxiao.xml");
    let removed = update_snapshot(Some(&updated), removed);
    assert!(
        removed
            .diagnostics("canvases/main/nodes/shot01.xml")
            .iter()
            .any(|diagnostic| { diagnostic.code().as_str() == "project_model.ref.root_missing" })
    );
}

#[test]
fn code_actions_retarget_a_misspelled_member() {
    let node = r#"<image-gen id="typo" name="错字">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao/eldr}</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/linxiao.xml", entity_xml()))
        .with_file(file_delta("canvases/main/nodes/typo.xml", node));
    let snapshot = update_snapshot(None, update);
    let diagnostic = snapshot
        .diagnostics("canvases/main/nodes/typo.xml")
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "project_model.ref.member_missing")
        .expect("the misspelled member is reported");
    let repairs = project_model::code_actions(&snapshot, diagnostic);
    assert_eq!(repairs.len(), 1);
    let edits = repairs[0].edits();
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].path(), "canvases/main/nodes/typo.xml");
    assert_eq!(edits[0].edits()[0].replacement(), "elder");
}

fn entity_with_video_primary_media() -> &'static str {
    r#"<entity id="clipentity" kind="character" name="片段角色">
  <variant id="default" name="默认">
    <desc>第一个媒体是视频。</desc>
    <media id="clip" src="media/imports/clip.mp4" />
    <media id="still" src="media/imports/clip.png" />
  </variant>
</entity>
"#
}

#[test]
fn duplicate_root_ids_report_ambiguity_until_one_file_is_removed() {
    let first = r#"<entity id="twin" kind="character" name="甲">
  <variant id="default" name="默认"><desc>甲</desc></variant>
</entity>
"#;
    let second = r#"<entity id="twin" kind="character" name="乙">
  <variant id="default" name="默认"><desc>乙</desc></variant>
</entity>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/first.xml", first))
        .with_file(file_delta("entities/second.xml", second));
    let snapshot = update_snapshot(None, update);
    assert!(resolve(&snapshot, &target("@{twin}")).is_err());
    let codes = |path: &str| {
        snapshot
            .diagnostics(path)
            .iter()
            .map(|diagnostic| diagnostic.code().as_str().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(codes("entities/first.xml").contains(&"duplicate_id".to_owned()));
    assert!(codes("entities/second.xml").contains(&"duplicate_id".to_owned()));
    assert!(
        snapshot
            .root_symbols()
            .all(|row| row.root().as_str() != "twin")
    );
    let removed = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().remove_file("entities/first.xml"),
    );
    let resolved = resolve(&removed, &target("@{twin}")).expect("the remaining root resolves");
    assert_eq!(resolved.display_name(), "乙");
    assert!(
        removed
            .diagnostics("entities/second.xml")
            .iter()
            .all(|diagnostic| diagnostic.code().as_str() != "duplicate_id")
    );
}

#[test]
fn structured_input_references_keep_source_ranges_and_rename() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="linxiao/elder" />
  </inputs>
  <prompt>参考</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/linxiao.xml", entity_xml()))
        .with_file(file_delta("canvases/main/nodes/frame.xml", node));
    let snapshot = update_snapshot(None, update);
    let plan = plan_rename(
        &snapshot,
        &project_model::RenameSubject::Reference(target("linxiao/elder")),
        &symbol("senior"),
    )
    .expect("the rename is valid");
    let edits = plan
        .files()
        .iter()
        .filter(|file| file.path() == "canvases/main/nodes/frame.xml")
        .flat_map(|file| file.edits().iter())
        .map(|edit| (edit.range().clone(), edit.replacement().to_owned()))
        .collect::<Vec<_>>();
    let attribute_start = node
        .find("linxiao/elder")
        .expect("the fixture contains the target");
    assert_eq!(
        edits,
        vec![(
            attribute_start + "linxiao/".len()..attribute_start + "linxiao/elder".len(),
            "senior".to_owned()
        )]
    );
    let missing = r#"<image-gen id="broken" name="断">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="ghost" />
  </inputs>
  <prompt>参考</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/broken.xml", missing));
    let snapshot = update_snapshot(None, update);
    let diagnostic = snapshot
        .diagnostics("canvases/main/nodes/broken.xml")
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "project_model.ref.root_missing")
        .expect("the missing input root is reported");
    let attribute_start = missing
        .find("target=\"ghost\"")
        .expect("the fixture has the target")
        + "target=\"".len();
    assert_eq!(
        diagnostic.range(),
        &(attribute_start..attribute_start + "ghost".len())
    );
}

#[test]
fn entity_names_and_aliases_are_not_scanned_but_descriptions_are() {
    let entity = r#"<entity id="linxiao" kind="character" name="林霄 @{ghost}">
  <alias>@{ghost2}</alias>
  <summary>参见 @{inn}</summary>
  <variant id="default" name="少年">
    <desc>与 @{inn} 同行。</desc>
  </variant>
</entity>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/linxiao.xml", entity))
        .with_file(file_delta("entities/inn.xml", location_xml()));
    let snapshot = update_snapshot(None, update);
    assert!(
        snapshot
            .diagnostics("entities/linxiao.xml")
            .iter()
            .all(|diagnostic| !diagnostic.code().as_str().contains("root_missing"))
    );
    let references = snapshot.references(&target("inn"));
    assert_eq!(references.len(), 2);
}

#[test]
fn bare_text_nodes_expand_the_adopted_output() {
    let writer = r#"<text-gen id="writer" name="写手">
  <params provider="studio" model="script-preview" />
  <prompt>写一段</prompt>
</text-gen>
"#;
    let image = r#"<image-gen id="cover" name="封面">
  <params provider="studio" model="image-preview" />
  <prompt>@{writer} 的画面</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/writer.xml", writer))
        .with_file(file_delta("canvases/main/nodes/cover.xml", image))
        .with_file(file_delta("canvases/main/results/writer.md", "已经采纳的正文"));
    let snapshot = update_snapshot(None, update);
    let plan = compile(
        &snapshot,
        &symbol("cover"),
        &image_schema(),
        &MediaFacts::new(),
    );
    let text = plan_text(&plan);
    assert!(text.contains("已经采纳的正文"), "{text}");
    assert!(!text.contains("写手 的画面"), "{text}");
}

#[test]
fn completion_lists_only_selectors_valid_for_the_referenced_kind() {
    let video_node = r#"<video-gen id="shot" name="镜头">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>镜头</prompt>
</video-gen>
"#;
    let audio_node = r#"<audio-gen id="line" name="台词">
  <params provider="studio" model="voice-preview" mode="tts" />
  <prompt>台词</prompt>
</audio-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta(
            "entities/clipentity.xml",
            entity_with_video_primary_media(),
        ))
        .with_file(file_delta("canvases/main/nodes/shot.xml", video_node))
        .with_file(file_delta("canvases/main/nodes/line.xml", audio_node));
    let snapshot = update_snapshot(None, update);
    let selectors = |source: &str| {
        complete(&snapshot, CompletionQuery::new(source, source.len(), 50))
            .into_iter()
            .map(|item| item.insert_text().to_owned())
            .collect::<Vec<_>>()
    };
    let entity = selectors("@{clipentity#");
    assert!(!entity.iter().any(|selector| selector.ends_with("#first}")));
    assert!(!entity.iter().any(|selector| selector.ends_with("#last}")));
    assert!(entity.iter().any(|selector| selector.ends_with("#image}")));
    let media = selectors("@{clipentity/default/clip#");
    assert_eq!(
        media.first().map(String::as_str),
        Some("@{clipentity/default/clip#first}")
    );
    assert_eq!(
        media.get(1).map(String::as_str),
        Some("@{clipentity/default/clip#last}")
    );
    assert!(media.iter().any(|selector| selector == "@{clipentity/default/clip#t="));
    assert!(media.iter().any(|selector| selector == "@{clipentity/default/clip#f="));
    assert!(media.iter().any(|selector| selector == "@{clipentity/default/clip#at="));
    assert_eq!(
        selectors("@{clipentity/default/clip#t=2.5s"),
        vec!["@{clipentity/default/clip#t=2.5s}".to_owned()]
    );
    assert_eq!(
        selectors("@{clipentity/default/clip#f=24"),
        vec!["@{clipentity/default/clip#f=24}".to_owned()]
    );
    assert_eq!(
        selectors("@{clipentity/default/clip#at=50%"),
        vec!["@{clipentity/default/clip#at=50%}".to_owned()]
    );
    let video = selectors("@{shot#");
    assert_eq!(video.first().map(String::as_str), Some("@{shot#first}"));
    assert_eq!(video.get(1).map(String::as_str), Some("@{shot#last}"));
    let audio = selectors("@{line#");
    assert!(!audio.iter().any(|selector| selector.ends_with("#image}")));
    assert!(audio.iter().any(|selector| selector.ends_with("#output}")));
}

#[test]
fn sequence_input_role_is_ordering_only_and_does_not_gate_execution() {
    let first = r#"<video-gen id="shot_a" name="First">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>First shot.</prompt>
</video-gen>
"#;
    let second = r#"<video-gen id="shot_b" name="Second">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="sequence" target="shot_a" />
  </inputs>
  <prompt>Second shot.</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/shot_a.xml", first))
        .with_file(file_delta("canvases/main/nodes/shot_b.xml", second));
    let snapshot = update_snapshot(None, update);
    assert!(snapshot.diagnostics("canvases/main/nodes/shot_b.xml").is_empty());
    assert!(snapshot.dependencies(&symbol("shot_b")).is_empty());
    let result = compile(&snapshot, &symbol("shot_b"), &video_schema(), &MediaFacts::new());
    match result {
        CompileResult::Ready(plan) => {
            assert!(plan.slots().is_empty());
            assert!(compiled_prompt_text(&plan).starts_with("Second shot."));
            assert!(
                !plan
                    .prompt()
                    .iter()
                    .any(|part| matches!(part, PromptPart::Slot(_)))
            );
            assert!(plan.diagnostics().is_empty());
        }
        other => panic!("expected ready plan, got {}", plan_text(&other)),
    }
    let layers = plan_run(&snapshot, &[symbol("shot_b")]).expect("sequence does not gate runs");
    let flattened = layers
        .layers()
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    assert!(flattened.contains(&symbol("shot_b")));
    assert!(!flattened.contains(&symbol("shot_a")));
}

#[test]
fn pending_video_frame_inputs_bind_in_preview_and_require_upstream_in_execution() {
    let first = r#"<video-gen id="shot_a" name="First">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>First shot.</prompt>
</video-gen>
"#;
    let second = r#"<video-gen id="shot_b" name="Second">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="first-frame" target="shot_a#last" />
  </inputs>
  <prompt>Second shot.</prompt>
</video-gen>
"#;
    let ordered = r#"<video-gen id="shot_c" name="Third">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="sequence" target="shot_a" />
  </inputs>
  <prompt>Third shot.</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/shot_a.xml", first))
        .with_file(file_delta("canvases/main/nodes/shot_b.xml", second))
        .with_file(file_delta("canvases/main/nodes/shot_c.xml", ordered));
    let snapshot = update_snapshot(None, update);
    let preview = compile_for_preview(&snapshot, &symbol("shot_b"), &video_schema(), &MediaFacts::new());
    let plan = match preview {
        CompileResult::Ready(plan) => plan,
        other => panic!("preview should bind pending frame: {}", plan_text(&other)),
    };
    assert_eq!(plan.slots().len(), 1);
    assert_eq!(plan.slots()[0].role(), InputRole::FirstFrame);
    assert_eq!(plan.slots()[0].transform().as_str(), "last_frame");
    assert!(matches!(
        plan.slots()[0].source(),
        SlotSource::PendingUpstream { node, .. } if node.as_str() == "shot_a"
    ));
    assert!(plan.diagnostics().iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::UPSTREAM_OUTPUT_PENDING
            && diagnostic.severity() == Severity::Warning
    }));
    let execution = compile(&snapshot, &symbol("shot_b"), &video_schema(), &MediaFacts::new());
    assert!(matches!(execution, CompileResult::Invalid(diagnostics) if diagnostics.iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::UPSTREAM_OUTPUT_PENDING
            && diagnostic.severity() == Severity::Error
    })));
    let sequence = compile(&snapshot, &symbol("shot_c"), &video_schema(), &MediaFacts::new());
    match sequence {
        CompileResult::Ready(plan) => {
            assert!(plan.slots().is_empty());
            assert!(plan.diagnostics().is_empty());
        }
        other => panic!("sequence input should not add a slot: {}", plan_text(&other)),
    }
}

#[test]
fn frame_references_to_ungenerated_nodes_wait_for_execution_to_fail() {
    let still = r#"<image-gen id="still" name="Still">
  <params provider="studio" model="image-preview" />
  <prompt>A still.</prompt>
</image-gen>
"#;
    let first = r#"<video-gen id="shot_a" name="First">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>First shot.</prompt>
</video-gen>
"#;
    let second = r#"<video-gen id="shot_b" name="Second">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="reference-image" target="still#image" />
  </inputs>
  <prompt>Continue from @{shot_a#last}.</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/still.xml", still))
        .with_file(file_delta("canvases/main/nodes/shot_a.xml", first))
        .with_file(file_delta("canvases/main/nodes/shot_b.xml", second));
    let snapshot = update_snapshot(None, update);
    let diagnostics = snapshot.diagnostics("canvases/main/nodes/shot_b.xml");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(
        snapshot.dependencies(&symbol("shot_b")),
        [&symbol("shot_a"), &symbol("still")]
    );
    let plan = match compile_for_preview(
        &snapshot,
        &symbol("shot_b"),
        &video_schema(),
        &MediaFacts::new(),
    ) {
        CompileResult::Ready(plan) => plan,
        other => panic!("preview should bind pending frames: {}", plan_text(&other)),
    };
    let slots = plan
        .slots()
        .iter()
        .map(|slot| {
            (
                slot.role(),
                slot.transform().as_str(),
                slot.source().pending_upstream().map(|(node, _)| node.as_str()),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        slots,
        [
            (InputRole::ReferenceImage, "whole", Some("still")),
            (InputRole::ReferenceImage, "last_frame", Some("shot_a")),
        ]
    );
    let execution = compile(
        &snapshot,
        &symbol("shot_b"),
        &video_schema(),
        &MediaFacts::new(),
    );
    let CompileResult::Invalid(diagnostics) = execution else {
        panic!("execution must wait for both nodes: {}", plan_text(&execution));
    };
    let errors = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.has_error())
        .map(|diagnostic| (diagnostic.code(), diagnostic.field(), diagnostic.expected()))
        .collect::<Vec<_>>();
    let pending = DiagnosticCode::UPSTREAM_OUTPUT_PENDING;
    assert_eq!(
        errors,
        [
            (pending, Some("Still"), Some("reference-image")),
            (pending, Some("First"), Some("reference-image")),
        ]
    );
}

#[test]
fn reference_image_input_binds_the_previous_tail_frame_and_reports_missing_capacity() {
    let first = r#"<video-gen id="shot_a" name="First">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>First shot.</prompt>
</video-gen>
"#;
    let second = r#"<video-gen id="shot_b" name="Second">
  <params provider="studio" model="video-preview" duration="5" />
  <inputs>
    <ref role="reference-image" target="shot_a#last" />
  </inputs>
  <prompt>Second shot.</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/shot_a.xml", first))
        .with_file(file_delta("canvases/main/nodes/shot_b.xml", second))
        .with_file(file_delta(
            "canvases/main/results/shot_a.json",
            r#"{"version":2,"node":"shot_a","src":"media/outputs/shot_a-1.mp4"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    let mut facts = MediaFacts::new();
    facts.insert(
        "media/outputs/shot_a-1.mp4",
        MediaFactEntry::new()
            .with_duration(project_model::TimeMilliseconds::from_milliseconds(4000))
            .with_frame_times(vec![
                project_model::TimeMilliseconds::from_milliseconds(0),
                project_model::TimeMilliseconds::from_milliseconds(1000),
                project_model::TimeMilliseconds::from_milliseconds(2000),
                project_model::TimeMilliseconds::from_milliseconds(3000),
            ]),
    );
    let plan = ready_plan(&snapshot, "shot_b", &video_schema(), &facts);
    assert_eq!(plan.slots().len(), 1);
    assert_eq!(plan.slots()[0].role(), InputRole::ReferenceImage);
    assert_eq!(plan.slots()[0].transform().as_str(), "last_frame");
    assert_eq!(
        plan.slots()[0].source().identity(),
        "media:outputs/shot_a-1.mp4#last"
    );
    let no_image_slots = video_schema().with_capacity(0, 1, 0);
    let result = compile(&snapshot, &symbol("shot_b"), &no_image_slots, &facts);
    let text = plan_text(&result);
    assert!(
        matches!(result, CompileResult::Invalid(diagnostics) if diagnostics.iter().any(|diagnostic| {
            diagnostic.code() == DiagnosticCode::REQUIRED_SLOT_UNAVAILABLE
                && diagnostic.field() == Some("slot")
        })),
        "missing reference-image capacity must report diagnostics: {text}"
    );
}

#[test]
fn audio_media_on_a_voice_entity_binds_an_audio_reference_not_an_image() {
    let voice = r#"<entity id="narrator" kind="voice" name="旁白">
  <variant id="default" name="默认">
    <desc>低沉的男声</desc>
    <media id="sample" src="media/imports/voice.wav" />
  </variant>
</entity>
"#;
    let node = r#"<video-gen id="movie" name="影片">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{narrator}</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/narrator.xml", voice))
        .with_file(file_delta("canvases/main/nodes/movie.xml", node));
    let snapshot = update_snapshot(None, update);
    let resolved = resolve(&snapshot, &target("@{narrator}")).expect("the voice entity resolves");
    let schema = video_schema().with_role(InputRole::AudioReference);
    let effect = reference_effect(
        &resolved,
        &target("@{narrator}"),
        Consumer::VideoPrompt,
        &schema,
    );
    let roles = effect
        .slots()
        .iter()
        .map(|slot| slot.role())
        .collect::<Vec<_>>();
    assert_eq!(roles, vec![InputRole::AudioReference]);
}

#[test]
fn two_node_cycles_are_invalid_instead_of_recursing() {
    let first = r#"<video-gen id="a" name="甲">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{b}</prompt>
</video-gen>
"#;
    let second = r#"<video-gen id="b" name="乙">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{a}</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/a.xml", first))
        .with_file(file_delta("canvases/main/nodes/b.xml", second))
        .with_file(file_delta(
            "canvases/main/results/a.json",
            r#"{"version":2,"node":"a","src":"media/outputs/a-1.mp4"}"#,
        ))
        .with_file(file_delta(
            "canvases/main/results/b.json",
            r#"{"version":2,"node":"b","src":"media/outputs/b-1.mp4"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    assert_eq!(snapshot.node_state(&symbol("a")), Some(NodeState::Invalid));
    assert_eq!(snapshot.node_state(&symbol("b")), Some(NodeState::Invalid));
}

#[test]
fn prompt_text_decodes_numeric_character_references() {
    let node = r#"<image-gen id="literal" name="字面">
  <params provider="studio" model="image-preview" />
  <prompt>写 &#64;{不是引用} 和 &amp; 符号</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/literal.xml", node));
    let snapshot = update_snapshot(None, update);
    let plan = compile(
        &snapshot,
        &symbol("literal"),
        &image_schema(),
        &MediaFacts::new(),
    );
    let text = plan_text(&plan);
    assert!(text.contains("写 @{不是引用} 和 & 符号"), "{text}");
}

#[test]
fn time_markers_bind_their_point_or_interval_distinctly() {
    let source = r#"<video-gen id="source" name="源">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>源</prompt>
  <markers>
    <marker id="start" name="起" t="0.5s" />
    <marker id="end" name="止" start="1s" end="2s" />
  </markers>
</video-gen>
"#;
    let node = r#"<video-gen id="timed" name="时间">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{source/start} 与 @{source/end}</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/source.xml", source))
        .with_file(file_delta("canvases/main/nodes/timed.xml", node))
        .with_file(file_delta(
            "canvases/main/results/source.json",
            r#"{"version":2,"node":"source","src":"media/outputs/source-1.mp4"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    let plan = compile(
        &snapshot,
        &symbol("timed"),
        &video_schema(),
        &MediaFacts::new(),
    );
    let plan = match plan {
        CompileResult::Ready(plan) => plan,
        other => panic!("the plan is ready: {}", plan_text(&other)),
    };
    let sources = plan
        .slots()
        .iter()
        .map(|slot| (slot.source().identity(), slot.transform(), slot.role()))
        .collect::<Vec<_>>();
    assert_eq!(
        sources,
        vec![
            (
                "marker:source/start".to_owned(),
                project_model::SlotTransform::Time,
                InputRole::ReferenceImage
            ),
            (
                "marker:source/end".to_owned(),
                project_model::SlotTransform::Range,
                InputRole::ReferenceVideo
            ),
        ]
    );
}

#[test]
fn code_actions_make_an_anchorless_heading_referenceable() {
    let text = "---\nid: doc\nkind: script\nname: 文档\n---\n\n## 转身\n\n@{linxiao} 回头。\n";
    let id_range = range_of(text, "doc");
    let kind_start = text.find("kind: script").expect("the fixture has the kind");
    let kind_range = kind_start + "kind: ".len()..kind_start + "kind: script".len();
    let name_range = range_of(text, "文档");
    let heading_text = range_of(text, "转身");
    let heading_line = line_start(text, heading_text.start);
    let view = MarkdownSourceView::new("rev-1")
        .with_front_matter(
            MarkdownFrontMatter::new()
                .with_id(MarkdownField::new("doc", id_range))
                .with_kind(MarkdownField::new("script", kind_range))
                .with_name(MarkdownField::new("文档", name_range)),
        )
        .with_headings(vec![MarkdownHeading::new(
            2,
            line_range(text, heading_line),
            heading_text.clone(),
            heading_line..text.len(),
            None,
        )])
        .with_scannable_ranges(std::iter::once(heading_line..text.len()).collect());
    let node = r#"<image-gen id="uses" name="引用">
  <params provider="studio" model="image-preview" />
  <prompt>@{doc/zhuanshen}</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/linxiao.xml", entity_xml()))
        .with_file(document_delta("docs/doc.md", text, view))
        .with_file(file_delta("canvases/main/nodes/uses.xml", node));
    let snapshot = update_snapshot(None, update);
    let diagnostic = snapshot
        .diagnostics("canvases/main/nodes/uses.xml")
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "project_model.ref.member_missing")
        .expect("the missing section is reported");
    let repairs = project_model::code_actions(&snapshot, diagnostic);
    let section = repairs
        .iter()
        .find(|repair| {
            matches!(
                repair.action(),
                project_model::RepairAction::AddressSection { .. }
            )
        })
        .expect("the section repair is offered");
    assert_eq!(section.edits().len(), 1);
    assert_eq!(section.edits()[0].path(), "docs/doc.md");
    let edit = &section.edits()[0].edits()[0];
    assert_eq!(edit.range(), &(heading_text.end..heading_text.end));
    assert_eq!(edit.replacement(), " {#zhuanshen}");
}

#[test]
fn document_aliases_and_section_alias_targets_are_validated() {
    let text = "---\nid: doc\nkind: script\nname: 文档\naliases: [\"Same\", \"same\"]\nsection_aliases:\n  missing: [\"gone\"]\n---\n\n## 开场 {#start}\n\n正文\n";
    let id_range = range_of(text, "doc");
    let kind_start = text.find("kind: script").expect("the fixture has the kind");
    let kind_range = kind_start + "kind: ".len()..kind_start + "kind: script".len();
    let name_range = range_of(text, "文档");
    let same_range = range_of(text, "\"Same\"");
    let same_lower_range = range_of(text, "\"same\"");
    let missing_range = range_of(text, "missing");
    let gone_range = range_of(text, "\"gone\"");
    let heading_range = range_of(text, "开场");
    let anchor_pattern = range_of(text, "{#start}");
    let anchor_id = anchor_pattern.start + 2..anchor_pattern.start + 2 + "start".len();
    let heading_line = line_start(text, heading_range.start);
    let view = MarkdownSourceView::new("rev-1")
        .with_front_matter(
            MarkdownFrontMatter::new()
                .with_id(MarkdownField::new("doc", id_range))
                .with_kind(MarkdownField::new("script", kind_range))
                .with_name(MarkdownField::new("文档", name_range))
                .with_aliases(vec![
                    MarkdownField::new("Same", same_range),
                    MarkdownField::new("same", same_lower_range),
                ])
                .with_section_aliases(vec![(
                    MarkdownField::new("missing", missing_range),
                    vec![MarkdownField::new("gone", gone_range)],
                )]),
        )
        .with_headings(vec![MarkdownHeading::new(
            2,
            line_range(text, heading_line),
            heading_range,
            heading_line..text.len(),
            Some(MarkdownAnchor::new("start", anchor_pattern, anchor_id)),
        )])
        .with_scannable_ranges(std::iter::once(heading_line..text.len()).collect());
    let update = SemanticUpdate::new().with_file(document_delta("docs/doc.md", text, view));
    let snapshot = update_snapshot(None, update);
    let codes = snapshot
        .diagnostics("docs/doc.md")
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.code().as_str().to_owned(),
                diagnostic.field().map(str::to_owned),
            )
        })
        .collect::<Vec<_>>();
    assert!(codes.contains(&(
        "identity.invalid_alias".to_owned(),
        Some("aliases".to_owned())
    )));
    assert!(codes.contains(&(
        "invalid_markdown".to_owned(),
        Some("section_aliases".to_owned())
    )));
}

#[test]
fn system_context_inputs_inject_text_before_the_prompt() {
    let node = r#"<text-gen id="context" name="上下文">
  <params provider="studio" model="script-preview" />
  <inputs>
    <ref role="system-context" target="script/s02" />
  </inputs>
  <prompt>继续写</prompt>
</text-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/linxiao.xml", entity_xml()))
        .with_file(document_delta(
            "docs/script.md",
            script_markdown(),
            script_view(),
        ))
        .with_file(file_delta("canvases/main/nodes/context.xml", node));
    let snapshot = update_snapshot(None, update);
    let plan = compile(
        &snapshot,
        &symbol("context"),
        &text_schema(false),
        &MediaFacts::new(),
    );
    let text = plan_text(&plan);
    let context = text
        .find("老年 循声回头。")
        .expect("the context is injected");
    let prompt = text.find("继续写").expect("the prompt is kept");
    assert!(context < prompt, "{text}");
}

#[test]
fn removing_an_output_re_resolves_its_references() {
    let source = r#"<image-gen id="a" name="甲">
  <params provider="studio" model="image-preview" />
  <prompt>甲</prompt>
</image-gen>
"#;
    let consumer = r#"<image-gen id="c" name="丙">
  <params provider="studio" model="image-preview" />
  <prompt>@{a#image}</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/a.xml", source))
        .with_file(file_delta("canvases/main/nodes/c.xml", consumer))
        .with_file(file_delta(
            "canvases/main/results/a.json",
            r#"{"version":2,"node":"a","src":"media/outputs/a-1.png"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    assert!(snapshot.diagnostics("canvases/main/nodes/c.xml").is_empty());
    let snapshot = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().remove_file("canvases/main/results/a.json"),
    );
    assert!(snapshot.diagnostics("canvases/main/nodes/c.xml").is_empty());
    let result = compile(&snapshot, &symbol("c"), &image_schema(), &MediaFacts::new());
    assert!(matches!(result, CompileResult::Invalid(diagnostics) if diagnostics.iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::UPSTREAM_OUTPUT_PENDING
            && diagnostic.severity() == Severity::Error
    })));
}

#[test]
fn media_fact_results_re_resolve_raw_media_references() {
    let node = r#"<image-gen id="uses-media" name="媒体">
  <params provider="studio" model="image-preview" />
  <prompt>@{media:imports/missing.png}</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/uses_media.xml", node));
    let snapshot = update_snapshot(None, update);
    let lines = snapshot
        .diagnostics("canvases/main/nodes/uses_media.xml")
        .iter()
        .map(|diagnostic| format!("{} {:?}", diagnostic.code().as_str(), diagnostic.range()))
        .collect::<Vec<_>>();
    assert!(lines.is_empty(), "{lines:?}");
    let facts = project_model::MediaFactResult::new(
        "media/imports/missing.png",
        "rev-1",
        MediaFactEntry::new().with_error(project_model::MediaFactError::Missing),
    );
    let snapshot = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().with_media_facts(facts),
    );
    assert!(
        snapshot
            .diagnostics("canvases/main/nodes/uses_media.xml")
            .iter()
            .any(|diagnostic| diagnostic.code().as_str() == "project_model.ref.media_missing")
    );
}

#[test]
fn reference_repair_rewrites_broken_roots_and_preserves_selectors() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="reference-image" target="linxiao/elder" />
  </inputs>
  <prompt>@{linxiao} 与 @{linxiao/default/clip#last}</prompt>
</image-gen>
"#;
    let initial = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let renamed = entity_xml().replacen("<entity id=\"linxiao\"", "<entity id=\"hero\"", 1);
    let snapshot = update_snapshot(
        Some(&initial),
        SemanticUpdate::new().with_file(file_delta("entities/linxiao.xml", &renamed)),
    );
    assert!(
        snapshot
            .diagnostics("canvases/main/nodes/frame.xml")
            .iter()
            .any(|diagnostic| diagnostic.code().as_str() == "project_model.ref.root_missing")
    );
    let files = plan_reference_repair(&snapshot, &symbol("linxiao"), &symbol("hero"))
        .expect("the repaired references resolve");
    assert_eq!(files.len(), 1);
    let file = files.first().expect("the reference file is present");
    assert_eq!(file.path(), "canvases/main/nodes/frame.xml");
    let mut updated = node.to_owned();
    for edit in file.edits() {
        updated.replace_range(edit.range().clone(), edit.replacement());
    }
    assert!(!updated.contains("linxiao"));
    assert!(updated.contains("@{hero}"));
    assert!(updated.contains("@{hero/default/clip#last}"));
    assert!(updated.contains("target=\"hero/elder\""));
}

#[test]
fn reference_repair_refuses_an_ambiguous_target_root() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao}</prompt>
</image-gen>
"#;
    let initial = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let renamed = entity_xml().replacen("<entity id=\"linxiao\"", "<entity id=\"hero\"", 1);
    let snapshot = update_snapshot(
        Some(&initial),
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", &renamed))
            .with_file(file_delta("entities/hero-copy.xml", &renamed)),
    );
    let error = plan_reference_repair(&snapshot, &symbol("linxiao"), &symbol("hero"))
        .expect_err("the ambiguous root is refused");
    assert_eq!(error.code().as_str(), "project_model.ref.root_ambiguous");
}

#[test]
fn member_rename_leaves_sibling_branches_with_the_same_member_untouched() {
    let entity = r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
    <media id="clip" src="media/imports/young.mp4" name="雨夜片段" />
  </variant>
  <variant id="elder" name="老年">
    <desc>须发花白。</desc>
    <media id="clip" src="media/imports/elder.mp4" name="晚年片段" />
  </variant>
</entity>
"#;
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao/default/clip#image} 与 @{linxiao/elder/clip#image}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let plan = plan_rename(
        &snapshot,
        &project_model::RenameSubject::Reference(target("linxiao/default/clip")),
        &symbol("trailer"),
    )
    .expect("the member rename is valid");
    let file = plan
        .files()
        .iter()
        .find(|file| file.path() == "canvases/main/nodes/frame.xml")
        .expect("the reference file is rewritten");
    assert_eq!(file.edits().len(), 1);
    let mut updated = node.to_owned();
    for edit in file.edits() {
        updated.replace_range(edit.range().clone(), edit.replacement());
    }
    assert!(updated.contains("@{linxiao/default/trailer#image}"));
    assert!(updated.contains("@{linxiao/elder/clip#image}"));
}

#[test]
fn rename_refuses_the_reserved_default_id_for_references_and_canvases() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao/default/clip#image}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    for (subject, to) in [
        (
            project_model::RenameSubject::Reference(target("linxiao/default")),
            "hero",
        ),
        (
            project_model::RenameSubject::Reference(target("linxiao/elder")),
            "default",
        ),
        (
            project_model::RenameSubject::Reference(target("linxiao")),
            "default",
        ),
        (
            project_model::RenameSubject::Canvas(symbol("canvas-one")),
            "default",
        ),
    ] {
        let error = plan_rename(&snapshot, &subject, &symbol(to))
            .expect_err("the reserved default id is refused");
        assert_eq!(error.code(), DiagnosticCode::INVALID_SCHEMA);
        assert_eq!(error.field(), Some("id"));
    }
}

#[test]
fn root_rename_rewrites_members_and_keeps_selectors_in_crlf_sources() {
    let node = "<image-gen id=\"frame\" name=\"帧\">\r\n  <params provider=\"studio\" model=\"image-preview\" />\r\n  <inputs>\r\n    <ref role=\"reference-image\" target=\"linxiao/elder\" />\r\n  </inputs>\r\n  <prompt>@{linxiao} 与 @{linxiao/default/clip#last}</prompt>\r\n</image-gen>\r\n";
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let plan = plan_rename(
        &snapshot,
        &project_model::RenameSubject::Reference(target("linxiao")),
        &symbol("hero"),
    )
    .expect("the root rename is valid");
    let file = plan
        .files()
        .iter()
        .find(|file| file.path() == "canvases/main/nodes/frame.xml")
        .expect("the reference file is rewritten");
    let mut updated = node.to_owned();
    for edit in file.edits() {
        updated.replace_range(edit.range().clone(), edit.replacement());
    }
    assert_eq!(updated, node.replace("linxiao", "hero"));
    assert!(updated.contains("\r\n"));
    assert!(updated.contains("@{hero/default/clip#last}"));
}

#[test]
fn reference_repair_requires_an_absent_old_root_and_a_unique_new_root() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao}</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let error = plan_reference_repair(&snapshot, &symbol("linxiao"), &symbol("hero"))
        .expect_err("the old root is still defined");
    assert_eq!(error.code(), DiagnosticCode::DUPLICATE_ID);
    assert_eq!(error.expected(), Some("an absent old root"));
    let error = plan_reference_repair(&snapshot, &symbol("ghost"), &symbol("hero"))
        .expect_err("the new root does not exist");
    assert_eq!(error.code().as_str(), "project_model.ref.root_missing");
    let error = plan_reference_repair(&snapshot, &symbol("linxiao"), &symbol("linxiao"))
        .expect_err("the ids are identical");
    assert_eq!(error.code(), DiagnosticCode::INVALID_SCHEMA);
    let ambiguous = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().with_file(file_delta("entities/linxiao-copy.xml", entity_xml())),
    );
    let error = plan_reference_repair(&ambiguous, &symbol("ghost"), &symbol("linxiao"))
        .expect_err("the new root is ambiguous");
    assert_eq!(error.code().as_str(), "project_model.ref.root_ambiguous");
}

#[test]
fn reference_repair_preserves_crlf_and_leaves_other_roots_alone() {
    let other = r#"<entity id="other" kind="location" name="客栈外">
  <variant id="default" name="雨夜">
    <desc>雨。</desc>
  </variant>
</entity>
"#;
    let node = "<image-gen id=\"frame\" name=\"帧\">\r\n  <params provider=\"studio\" model=\"image-preview\" />\r\n  <prompt>@{linxiao} 与 @{linxiao/default/clip#last} 和 @{other}，@{media:imports/young.mp4}。</prompt>\r\n</image-gen>\r\n";
    let initial = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("entities/other.xml", other))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let renamed = entity_xml().replacen("<entity id=\"linxiao\"", "<entity id=\"hero\"", 1);
    let snapshot = update_snapshot(
        Some(&initial),
        SemanticUpdate::new().with_file(file_delta("entities/linxiao.xml", &renamed)),
    );
    let files = plan_reference_repair(&snapshot, &symbol("linxiao"), &symbol("hero"))
        .expect("the repaired references resolve");
    assert_eq!(files.len(), 1);
    let file = files.first().expect("the reference file is present");
    let mut updated = node.to_owned();
    for edit in file.edits() {
        updated.replace_range(edit.range().clone(), edit.replacement());
    }
    assert_eq!(
        updated,
        node.replace("@{linxiao}", "@{hero}")
            .replace("@{linxiao/default/clip#last}", "@{hero/default/clip#last}")
    );
    assert!(updated.contains("\r\n"));
    assert!(updated.contains("@{other}"));
    assert!(updated.contains("@{media:imports/young.mp4}"));
}

#[test]
fn reference_repair_reports_a_relocated_target_that_does_not_resolve() {
    let node = r#"<image-gen id="frame" name="帧">
  <params provider="studio" model="image-preview" />
  <prompt>@{linxiao/default/missing#last}</prompt>
</image-gen>
"#;
    let initial = update_snapshot(
        None,
        SemanticUpdate::new()
            .with_file(file_delta("entities/linxiao.xml", entity_xml()))
            .with_file(file_delta("canvases/main/nodes/frame.xml", node)),
    );
    let renamed = entity_xml().replacen("<entity id=\"linxiao\"", "<entity id=\"hero\"", 1);
    let snapshot = update_snapshot(
        Some(&initial),
        SemanticUpdate::new().with_file(file_delta("entities/linxiao.xml", &renamed)),
    );
    let error = plan_reference_repair(&snapshot, &symbol("linxiao"), &symbol("hero"))
        .expect_err("the relocated member is missing");
    assert_eq!(error.code().as_str(), "project_model.ref.member_missing");
    let usage_start = node
        .find("linxiao/default/missing")
        .expect("the usage is present");
    assert_eq!(error.range(), &(usage_start..usage_start + "linxiao".len()));
}

#[test]
fn schema_fingerprint_uses_content_and_ignores_catalog_version() {
    let node = r#"<image-gen id="a" name="甲">
  <params provider="studio" model="image-preview" />
  <prompt>绘画</prompt>
</image-gen>
"#;
    let snapshot = update_snapshot(
        None,
        SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/a.xml", node)),
    );
    let base = image_schema();
    let base_plan = ready_plan(&snapshot, "a", &base, &MediaFacts::new());
    assert_ne!(base_plan.fingerprint(), base_plan.legacy_fingerprint());
    let relabeled = base.clone().with_catalog_version("2026-12-12");
    let relabeled_plan = ready_plan(&snapshot, "a", &relabeled, &MediaFacts::new());
    assert_eq!(base_plan.fingerprint(), relabeled_plan.fingerprint());
    assert_ne!(
        base_plan.legacy_fingerprint(),
        relabeled_plan.legacy_fingerprint()
    );
    let reordered = ModelSchema::new("studio", "image-preview")
        .with_catalog_version("2026-12-11")
        .with_capacity(2, 0, 0)
        .with_style_slots(1)
        .with_vision(true)
        .with_role(InputRole::FirstFrame)
        .with_role(InputRole::StyleReference)
        .with_role(InputRole::ReferenceImage)
        .with_parameter(
            "fps",
            ParameterRule::new(ParameterValueType::Integer).with_numeric_range(1, 60),
        )
        .with_parameter(
            "resolution",
            ParameterRule::new(ParameterValueType::Enum)
                .with_allowed_values(["2048", "1080p", "1024"]),
        )
        .with_parameter(
            "aspect-ratio",
            ParameterRule::new(ParameterValueType::Text).with_default("1:1"),
        );
    let reordered_plan = ready_plan(&snapshot, "a", &reordered, &MediaFacts::new());
    assert_eq!(base_plan.fingerprint(), reordered_plan.fingerprint());
    assert_eq!(
        base_plan.legacy_fingerprint(),
        reordered_plan.legacy_fingerprint()
    );
    let changed_enumeration = base.clone().with_parameter(
        "resolution",
        ParameterRule::new(ParameterValueType::Enum).with_allowed_values(["1080p", "1024"]),
    );
    assert_ne!(
        base_plan.fingerprint(),
        ready_plan(&snapshot, "a", &changed_enumeration, &MediaFacts::new()).fingerprint()
    );
    let changed_default = base.clone().with_parameter(
        "aspect-ratio",
        ParameterRule::new(ParameterValueType::Text).with_default("16:9"),
    );
    assert_ne!(
        base_plan.fingerprint(),
        ready_plan(&snapshot, "a", &changed_default, &MediaFacts::new()).fingerprint()
    );
    let changed_limit = base.clone().with_capacity(3, 0, 0);
    assert_ne!(
        base_plan.fingerprint(),
        ready_plan(&snapshot, "a", &changed_limit, &MediaFacts::new()).fingerprint()
    );
}

#[test]
fn fingerprints_bind_media_bytes_not_output_paths() {
    let source_node = r#"<image-gen id="source" name="源">
  <params provider="studio" model="image-preview" />
  <prompt>源</prompt>
</image-gen>
"#;
    let consumer = r#"<image-gen id="consumer" name="用户">
  <params provider="studio" model="image-preview" />
  <prompt>@{source#image}</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/source.xml", source_node))
        .with_file(file_delta("canvases/main/nodes/consumer.xml", consumer))
        .with_file(file_delta(
            "canvases/main/results/source.json",
            r#"{"version":2,"node":"source","src":"media/outputs/source-1.png"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    let mut facts = MediaFacts::new();
    facts.insert(
        "media/outputs/source-1.png",
        MediaFactEntry::new().with_source_digest("digest-one"),
    );
    let first = ready_plan(&snapshot, "consumer", &image_schema(), &facts);
    assert!(first.content_bound());
    let moved = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().with_file(file_delta(
            "canvases/main/results/source.json",
            r#"{"version":2,"node":"source","src":"media/outputs/source-2.png"}"#,
        )),
    );
    let mut moved_facts = MediaFacts::new();
    moved_facts.insert(
        "media/outputs/source-2.png",
        MediaFactEntry::new().with_source_digest("digest-one"),
    );
    let second = ready_plan(&moved, "consumer", &image_schema(), &moved_facts);
    assert_eq!(first.fingerprint(), second.fingerprint());
    let mut changed_facts = MediaFacts::new();
    changed_facts.insert(
        "media/outputs/source-2.png",
        MediaFactEntry::new().with_source_digest("digest-two"),
    );
    let third = ready_plan(&moved, "consumer", &image_schema(), &changed_facts);
    assert_ne!(first.fingerprint(), third.fingerprint());
    let incomplete = ready_plan(&snapshot, "consumer", &image_schema(), &MediaFacts::new());
    let incomplete_moved = ready_plan(&moved, "consumer", &image_schema(), &MediaFacts::new());
    assert!(!incomplete.content_bound());
    assert_ne!(incomplete.fingerprint(), incomplete_moved.fingerprint());
}

#[test]
fn fingerprints_follow_marker_points_and_ranges_but_not_names() {
    let source_node = r#"<video-gen id="source" name="源">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>源</prompt>
  <markers>
    <marker id="point" name="点" t="1s" />
    <marker id="range" name="段" start="2s" end="3s" />
  </markers>
</video-gen>
"#;
    let consumer = r#"<video-gen id="consumer" name="用户">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{source/point} 与 @{source/range}</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/source.xml", source_node))
        .with_file(file_delta("canvases/main/nodes/consumer.xml", consumer))
        .with_file(file_delta(
            "canvases/main/results/source.json",
            r#"{"version":2,"node":"source","src":"media/outputs/source-1.mp4"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    let mut facts = MediaFacts::new();
    facts.insert(
        "media/outputs/source-1.mp4",
        MediaFactEntry::new().with_source_digest("digest-source"),
    );
    let first = ready_plan(&snapshot, "consumer", &video_schema(), &facts);
    let renamed = source_node
        .replace("name=\"点\"", "name=\"时间点\"")
        .replace("name=\"段\"", "name=\"片段\"");
    let renamed = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/source.xml", &renamed)),
    );
    let renamed_plan = ready_plan(&renamed, "consumer", &video_schema(), &facts);
    assert_eq!(first.fingerprint(), renamed_plan.fingerprint());
    let moved_point = source_node.replace("t=\"1s\"", "t=\"1.5s\"");
    let moved_point = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/source.xml", &moved_point)),
    );
    let moved_point_plan = ready_plan(&moved_point, "consumer", &video_schema(), &facts);
    assert_ne!(first.fingerprint(), moved_point_plan.fingerprint());
    let moved_range = source_node.replace("start=\"2s\"", "start=\"2.25s\"");
    let moved_range = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().with_file(file_delta("canvases/main/nodes/source.xml", &moved_range)),
    );
    let moved_range_plan = ready_plan(&moved_range, "consumer", &video_schema(), &facts);
    assert_ne!(first.fingerprint(), moved_range_plan.fingerprint());
}

#[test]
fn run_plans_reject_owner_conflicts_and_duplicate_ids() {
    let twin = r#"<video-gen id="twin" name="双">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>双</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/twin-one.xml", twin))
        .with_file(file_delta("canvases/main/nodes/twin-two.xml", twin))
        .with_file(file_delta(
            "canvases/main/results/twin.json",
            r#"{"version":2,"node":"twin","src":"media/outputs/twin-1.mp4"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    assert_eq!(
        snapshot.node_state(&symbol("twin")),
        Some(NodeState::Invalid)
    );
    assert!(plan_run(&snapshot, &[symbol("twin")]).is_err());
    let first = r#"<video-gen id="a" name="甲">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>甲</prompt>
</video-gen>
"#;
    let second = r#"<video-gen id="b" name="乙">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>乙</prompt>
</video-gen>
"#;
    let shared = r#"{"version":2,"node":"a","src":"media/outputs/shared.mp4"}"#;
    let other = r#"{"version":2,"node":"b","src":"media/outputs/shared.mp4"}"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/a.xml", first))
        .with_file(file_delta("canvases/main/nodes/b.xml", second))
        .with_file(file_delta("canvases/main/results/a.json", shared))
        .with_file(file_delta("canvases/main/results/b.json", other));
    let snapshot = update_snapshot(None, update);
    assert_eq!(snapshot.node_state(&symbol("a")), Some(NodeState::Invalid));
    assert_eq!(snapshot.node_state(&symbol("b")), Some(NodeState::Invalid));
    assert!(plan_run(&snapshot, &[symbol("a")]).is_err());
    let both_kinds = r#"<video-gen id="both" name="双份">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>双份</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("canvases/main/nodes/both.xml", both_kinds))
        .with_file(file_delta(
            "canvases/main/results/both.json",
            r#"{"version":2,"node":"both","src":"media/outputs/both.mp4"}"#,
        ))
        .with_file(file_delta("canvases/main/results/both.md", "text output"));
    let snapshot = update_snapshot(None, update);
    assert_eq!(
        snapshot.node_state(&symbol("both")),
        Some(NodeState::Invalid)
    );
    assert!(plan_run(&snapshot, &[symbol("both")]).is_err());
}

#[test]
fn invalid_sources_keep_last_valid_rows_and_block_dependent_nodes() {
    let node = r#"<video-gen id="consumer" name="用户">
  <params provider="studio" model="video-preview" duration="5" />
  <prompt>@{linxiao}</prompt>
</video-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/linxiao.xml", entity_xml()))
        .with_file(file_delta("canvases/main/nodes/consumer.xml", node))
        .with_file(file_delta(
            "canvases/main/results/consumer.json",
            r#"{"version":2,"node":"consumer","src":"media/outputs/consumer.mp4"}"#,
        ));
    let snapshot = update_snapshot(None, update);
    assert_eq!(
        snapshot.node_state(&symbol("consumer")),
        Some(NodeState::Ready)
    );
    let broken = r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>坏
"#;
    let broken = update_snapshot(
        Some(&snapshot),
        SemanticUpdate::new().with_file(file_delta("entities/linxiao.xml", broken)),
    );
    let resolved =
        resolve(&broken, &target("@{linxiao}")).expect("the last valid source still resolves");
    assert_eq!(resolved.display_name(), "林霄");
    assert!(broken.text("entities/linxiao.xml").is_some());
    assert!(
        broken
            .diagnostics("canvases/main/nodes/consumer.xml")
            .iter()
            .any(|diagnostic| { diagnostic.code().as_str() == "upstream_source_invalid" })
    );
    assert_eq!(
        broken.node_state(&symbol("consumer")),
        Some(NodeState::Invalid)
    );
}

#[test]
fn control_pose_compiles_the_pose_description_into_the_prompt() {
    let pose = r#"<entity id="pose_duo" kind="prop" name="Duo Pose">
  <variant id="default" name="Mannequin Pose">
    <desc>Multi-character pose transfer. Mannequin #1 (blue) is Lin Xiao, #2 (orange) is Su Qing.</desc>
    <media id="primary" src="media/imports/pose_duo-render.png" name="Mannequin Pose" />
  </variant>
  <variant id="render" name="Mannequin Pose">
    <desc>Multi-character pose transfer. Mannequin #1 (blue) is Lin Xiao, #2 (orange) is Su Qing.</desc>
    <media id="primary" src="media/imports/pose_duo-render.png" name="Mannequin Pose" />
  </variant>
</entity>
"#;
    let node = r#"<image-gen id="shot" name="Shot">
  <params provider="studio" model="image-preview" />
  <inputs>
    <ref role="control-pose" target="pose_duo/render" />
  </inputs>
  <prompt>Paint the scene.</prompt>
</image-gen>
"#;
    let update = SemanticUpdate::new()
        .with_file(file_delta("entities/poses/pose_duo.xml", pose))
        .with_file(file_delta("canvases/main/nodes/shot.xml", node));
    let snapshot = update_snapshot(None, update);
    let schema = image_schema()
        .with_role(InputRole::ControlPose)
        .with_capacity(4, 0, 0);
    let plan = compile(&snapshot, &symbol("shot"), &schema, &MediaFacts::new());
    let text = plan_text(&plan);
    assert!(text.contains("Mannequin #1 (blue) is Lin Xiao"), "{text}");
    assert!(
        text.contains("control-pose:media:imports/pose_duo-render.png"),
        "{text}"
    );
}


#[test]
fn preview_compile_with_prompt_matches_saved_prompt_effects_and_selectors() {
    let snapshot = standard_project();
    let saved = compile_for_preview(
        &snapshot,
        &symbol("shot02"),
        &image_schema(),
        &MediaFacts::new(),
    );
    let overridden = compile_prompt_for_preview(
        &snapshot,
        &symbol("shot02"),
        &image_schema(),
        &MediaFacts::new(),
        "@{inn} 的雨夜定场。",
    );
    assert_eq!(plan_text(&saved), plan_text(&overridden));

    let bare = compile_prompt_for_preview(
        &snapshot,
        &symbol("shot02"),
        &image_schema(),
        &MediaFacts::new(),
        "雨夜中的 @{linxiao}",
    );
    let bare_plan = match bare {
        CompileResult::Ready(plan) => plan,
        other => panic!("bare entity preview should be ready: {}", plan_text(&other)),
    };
    assert_eq!(bare_plan.slots().len(), 1);
    assert_eq!(bare_plan.slots()[0].role(), InputRole::ReferenceImage);
    assert!(bare_plan.prompt().iter().any(|part| match part {
        PromptPart::Text(text) => text.contains("林霄") || text.contains("黑发微乱"),
        _ => false,
    }));

    let description_only = compile_prompt_for_preview(
        &snapshot,
        &symbol("shot02"),
        &image_schema(),
        &MediaFacts::new(),
        "雨夜中的 @{linxiao#desc}",
    );
    let description_plan = match description_only {
        CompileResult::Ready(plan) => plan,
        other => panic!(
            "description selector preview should be ready: {}",
            plan_text(&other)
        ),
    };
    assert!(description_plan.slots().is_empty());
    assert!(description_plan.prompt().iter().any(|part| match part {
        PromptPart::Text(text) => text.contains("黑发微乱，穿青色布衣。"),
        _ => false,
    }));
    assert!(!description_plan.prompt().iter().any(|part| matches!(
        part,
        PromptPart::Text(text) if text.contains("@{linxiao}")
    )));

    let unresolved = compile_prompt_for_preview(
        &snapshot,
        &symbol("shot02"),
        &image_schema(),
        &MediaFacts::new(),
        "missing @{does-not-exist}",
    );
    assert!(matches!(
        unresolved,
        CompileResult::Invalid(diagnostics)
            if diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code().as_str() == "project_model.ref.root_missing")
    ));

    let malformed = compile_prompt_for_preview(
        &snapshot,
        &symbol("shot02"),
        &image_schema(),
        &MediaFacts::new(),
        "broken @{linxiao",
    );
    assert!(matches!(malformed, CompileResult::Invalid(_)));
}
