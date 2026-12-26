use std::collections::BTreeSet;
use std::error::Error;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use project_model::{
    CompileResult, CreativeDefaults, Diagnostic, DiagnosticCode, Entity, EntityKind,
    GenerationKind, GenerationNode, GenerationParams, IdLocation, InputBinding, MarkerTime,
    MediaBinding, MediaFacts, MediaOutput, ModelSchema, NameEntry, OutputRecordRef, ParameterRule,
    ParameterValueType, Parsed, PromptMetadata, PromptPart, SemanticUpdate, SourceFile, SymbolId, SymbolScope,
    TimeMarker, TimeMilliseconds, Variant, ascii_short_name, check_duplicate_ids, compile,
    duplicate_search_names, escape_xml_attribute, escape_xml_text, generate_id,
    is_generation_parameter_name, is_object_file_name, normalize_search_text,
    output_ownership_conflicts, parse_entity, parse_generation_node,
    parse_generation_recipe_source, parse_id, parse_media_output, parse_source_in_scope,
    transliterate, update_snapshot, validate_alias_list, validate_alias_value,
    validate_media_output_source, validate_media_source,
};

type TestResult = Result<(), Box<dyn Error>>;

fn fixture(name: &str) -> Result<String, std::io::Error> {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/formats")
            .join(name),
    )
}

fn id(value: &str) -> Result<SymbolId, String> {
    parse_id(value).map_err(|diagnostic| format!("invalid id {value}: {diagnostic:?}"))
}

fn first_diagnostic<T>(parsed: &Parsed<T>, code: DiagnosticCode) -> Result<Diagnostic, String> {
    parsed
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == code)
        .cloned()
        .ok_or_else(|| format!("missing diagnostic {code}"))
}

fn source_slice<'a>(source: &'a str, range: &Range<usize>) -> Result<&'a str, String> {
    source
        .get(range.clone())
        .ok_or_else(|| String::from("diagnostic range is not a valid source slice"))
}

fn apply_fix(source: &str, fix: &project_model::TextEdit) -> Result<String, String> {
    let before = source
        .get(..fix.range().start)
        .ok_or_else(|| String::from("fix range start out of bounds"))?;
    let after = source
        .get(fix.range().end..)
        .ok_or_else(|| String::from("fix range end out of bounds"))?;
    Ok(format!("{before}{}{after}", fix.replacement()))
}

fn field_of(diagnostic: &Diagnostic) -> Result<&str, String> {
    diagnostic
        .field()
        .ok_or_else(|| String::from("diagnostic has no field"))
}

#[test]
fn entity_parses_all_fields() -> TestResult {
    let source = fixture("entity-valid.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let entity = parsed.value().ok_or("entity missing")?;
    assert_eq!(entity.id().as_str(), "linxiao");
    assert_eq!(entity.kind(), EntityKind::Character);
    assert_eq!(entity.name(), "林霄");
    assert_eq!(entity.aliases(), ["Lin Xiao", "小霄"]);
    assert_eq!(entity.summary(), Some("主角，左眉尾有一道浅疤"));
    assert_eq!(entity.variants().len(), 2);
    let base = entity.base_variant().ok_or("base variant missing")?;
    assert_eq!(base.id().as_str(), "default");
    assert_eq!(base.name(), "少年");
    assert_eq!(base.description(), "黑发微乱，穿青色布衣。");
    assert_eq!(base.media().len(), 3);
    assert_eq!(base.media()[0].name(), Some("正面照"));
    assert_eq!(base.media()[2].name(), None);
    assert_eq!(base.media()[2].display_name(), "voice");
    assert_eq!(base.media()[1].aliases(), ["Rain clip"]);
    assert_eq!(entity.variants()[1].id().as_str(), "elder");
    Ok(())
}

#[test]
fn entity_writes_canonical_xml() -> TestResult {
    let source = fixture("entity-valid.xml")?;
    let canonical = fixture("entity-canonical.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let entity = parsed.value().ok_or("entity missing")?;
    assert_eq!(entity.to_xml(), canonical);
    let reparsed = parse_entity(&entity.to_xml(), "revision-2");
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    Ok(())
}

#[test]
fn constructed_entities_and_nodes_write_canonical_xml() -> TestResult {
    let entity = Entity::new(id("linxiao")?, EntityKind::Character, "林霄", "少年")
        .with_aliases(vec![String::from("Lin Xiao"), String::from("小霄")])
        .with_summary("主角，左眉尾有一道浅疤")
        .with_variant(Variant::new(id("elder")?, "老年").with_description("须发花白。"))
        .with_variant(
            Variant::base("少年")
                .with_description("黑发微乱，穿青色布衣。")
                .with_media(
                    MediaBinding::new(id("front")?, "media/imports/young.png").with_name("正面照"),
                )
                .with_media(
                    MediaBinding::new(id("clip")?, "media/imports/young.mp4")
                        .with_name("雨夜片段")
                        .with_aliases(vec![String::from("Rain clip")]),
                )
                .with_media(MediaBinding::new(id("voice")?, "media/imports/young.wav")),
        );
    assert_eq!(entity.to_xml(), fixture("entity-canonical.xml")?);

    let node = GenerationNode::new(
        id("shot02")?,
        GenerationKind::Video,
        "转身",
        GenerationParams::new()
            .with_attribute("duration", "5")
            .with_attribute("model", "video-preview")
            .with_attribute("provider", "studio")
            .with_attribute("aspect-ratio", "16:9")
            .with_attribute("fps", "24"),
        "延续 @{script/s02}，@{linxiao/elder} 缓缓转身 & 回头。",
    )
    .with_aliases(vec![String::from("Turn")])
    .with_input(InputBinding::new("first-frame", "shot01#first"))
    .with_input(InputBinding::new("last-frame", "media:imports/a.mp4#first"))
    .with_marker(TimeMarker::new(
        id("turn-end")?,
        "转身定格",
        MarkerTime::Point(TimeMilliseconds::new(3_800)),
    ))
    .with_marker(
        TimeMarker::new(
            id("turn-clip")?,
            "转身片段",
            MarkerTime::Interval {
                start: TimeMilliseconds::new(500),
                end: TimeMilliseconds::new(2_000),
            },
        )
        .with_aliases(vec![String::from("Turn clip")]),
    );
    assert_eq!(node.to_xml(), fixture("node-video-canonical.xml")?);

    let fresh = Entity::new(id("hero")?, EntityKind::Character, "Hero", "Daily");
    assert_eq!(fresh.variants().len(), 1);
    assert_eq!(
        fresh.base_variant().ok_or("base variant missing")?.name(),
        "Daily"
    );
    assert!(
        fresh
            .to_xml()
            .contains("<variant id=\"default\" name=\"Daily\">")
    );
    Ok(())
}

#[test]
fn entity_missing_default_variant_is_located_at_the_insertion_point() -> TestResult {
    let source = fixture("entity-default-missing.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    assert!(!parsed.is_valid());
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::DEFAULT_VARIANT_MISSING)?;
    assert_eq!(field_of(&diagnostic)?, "variant");
    assert_eq!(diagnostic.range().start, diagnostic.range().end);
    assert_eq!(diagnostic.revision(), "revision-1");
    Ok(())
}

#[test]
fn entity_duplicate_default_variant_names_the_first_definition() -> TestResult {
    let source = fixture("entity-default-duplicate.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    assert_eq!(parsed.diagnostics().len(), 1);
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::DEFAULT_VARIANT_DUPLICATE)?;
    assert_eq!(field_of(&diagnostic)?, "variant[3].id");
    assert_eq!(source_slice(&source, diagnostic.range())?, "default");
    let related = diagnostic
        .related()
        .first()
        .ok_or("related location missing")?;
    assert_eq!(source_slice(&source, related.range())?, "default");
    assert!(related.range().start < diagnostic.range().start);
    Ok(())
}

#[test]
fn entity_rejects_the_legacy_default_variant_attribute() -> TestResult {
    let source = fixture("entity-unknown-attribute.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::UNKNOWN_ATTRIBUTE)?;
    assert_eq!(field_of(&diagnostic)?, "entity.default-variant");
    assert!(source_slice(&source, diagnostic.range())?.starts_with("default-variant"));
    Ok(())
}

#[test]
fn entity_rejects_unknown_elements() -> TestResult {
    let source = fixture("entity-unknown-element.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "entity");
    assert!(source_slice(&source, diagnostic.range())?.contains("nickname"));
    Ok(())
}

#[test]
fn entity_rejects_nested_markup_in_text() -> TestResult {
    let source = fixture("entity-nested-markup.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "variant.desc");
    assert_eq!(source_slice(&source, diagnostic.range())?, "<b>微乱</b>");
    Ok(())
}

#[test]
fn entity_requires_exactly_one_desc() -> TestResult {
    let source = fixture("entity-missing-desc.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "variant.desc");
    assert_eq!(diagnostic.range().start, diagnostic.range().end);
    Ok(())
}

#[test]
fn entity_variant_anchors_round_trip_and_stay_optional() -> TestResult {
    let source = r#"<entity id="hero" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发。</desc>
    <anchor lang="en">a woman with a low ponytail
      &amp; a grey wool coat</anchor>
    <anchor lang="ja">黒髪の女性</anchor>
    <media id="front" src="media/imports/hero.png" />
  </variant>
  <variant id="elder" name="老年">
    <desc>白发。</desc>
    <anchor lang="en">  </anchor>
  </variant>
</entity>
"#;
    let parsed = parse_entity(source, "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let entity = parsed.value().ok_or("entity missing")?;
    let base = entity.base_variant().ok_or("base variant missing")?;
    let english = "a woman with a low ponytail\n      & a grey wool coat";
    assert_eq!(base.english_anchor(), Some(english));
    assert_eq!(base.anchor("ja"), Some("黒髪の女性"));
    assert_eq!(base.anchor("fr"), None);
    assert_eq!(entity.variants()[1].english_anchor(), None);
    assert_eq!(
        entity.to_xml(),
        source.replace("    <anchor lang=\"en\">  </anchor>\n", "")
    );
    let built = Variant::base("少年").with_anchor("en", english);
    assert_eq!(built.english_anchor(), Some(english));

    let plain = fixture("entity-valid.xml")?;
    let parsed = parse_entity(&plain, "revision-1");
    let entity = parsed.value().ok_or("entity missing")?;
    assert!(
        entity
            .variants()
            .iter()
            .all(|variant| variant.english_anchor().is_none())
    );
    assert!(!entity.to_xml().contains("<anchor"));
    Ok(())
}

#[test]
fn entity_rejects_invalid_variant_anchors() -> TestResult {
    for (anchors, field, reported) in [
        (
            r#"<anchor lang="en">a</anchor><anchor lang=" en ">b</anchor>"#,
            "variant.anchor.lang",
            " en ",
        ),
        (r#"<anchor lang=" ">a</anchor>"#, "variant.anchor.lang", " "),
        ("<anchor>a</anchor>", "variant.anchor.lang", ""),
        (
            r#"<anchor lang="en">a <b>c</b></anchor>"#,
            "variant.anchor",
            "<b>c</b>",
        ),
    ] {
        let source = format!(
            r#"<entity id="hero" kind="character" name="Hero"><variant id="default" name="Base"><desc>d</desc>{anchors}</variant></entity>"#
        );
        let parsed = parse_entity(&source, "revision-1");
        assert!(!parsed.is_valid(), "{anchors}");
        let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
        assert_eq!(field_of(&diagnostic)?, field);
        assert_eq!(source_slice(&source, diagnostic.range())?, reported);
    }
    Ok(())
}

#[test]
fn entity_rejects_duplicate_aliases_after_normalization() -> TestResult {
    let source = fixture("entity-duplicate-alias.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_ALIAS)?;
    assert_eq!(field_of(&diagnostic)?, "alias[2]");
    assert!(source_slice(&source, diagnostic.range())?.contains("lin xiao"));
    Ok(())
}

#[test]
fn entity_rejects_more_than_eight_aliases() -> TestResult {
    let source = fixture("entity-alias-count.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_ALIAS)?;
    assert_eq!(field_of(&diagnostic)?, "alias");
    assert!(source_slice(&source, diagnostic.range())?.contains("a9"));
    Ok(())
}

#[test]
fn entity_rejects_media_outside_managed_directories() -> TestResult {
    let source = fixture("entity-bad-media-src.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "media.src");
    assert_eq!(
        source_slice(&source, diagnostic.range())?,
        "assets/young.png"
    );
    Ok(())
}

#[test]
fn entity_rejects_unknown_kinds() -> TestResult {
    let source = fixture("entity-invalid-kind.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "entity.kind");
    assert_eq!(source_slice(&source, diagnostic.range())?, "hero");
    Ok(())
}

#[test]
fn entity_rejects_repeated_summary() -> TestResult {
    let source = fixture("entity-two-summary.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "entity.summary");
    Ok(())
}

#[test]
fn entity_rejects_duplicate_variant_ids() -> TestResult {
    let source = fixture("entity-duplicate-id.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::DUPLICATE_ID)?;
    assert_eq!(field_of(&diagnostic)?, "variant[3].id");
    assert_eq!(source_slice(&source, diagnostic.range())?, "elder");
    let related = diagnostic
        .related()
        .first()
        .ok_or("related location missing")?;
    assert_eq!(source_slice(&source, related.range())?, "elder");
    Ok(())
}

#[test]
fn entity_unescaped_ampersand_carries_an_exact_fix() -> TestResult {
    let source = fixture("entity-unescaped-ampersand.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    let fix = diagnostic.fix().ok_or("fix missing")?;
    assert_eq!(source_slice(&source, fix.range())?, "&");
    assert_eq!(fix.replacement(), "&amp;");
    let repaired = apply_fix(&source, fix)?;
    let reparsed = parse_entity(&repaired, "revision-2");
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    Ok(())
}

#[test]
fn generation_node_parses_all_fields() -> TestResult {
    let source = fixture("node-video-valid.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let node = parsed.value().ok_or("node missing")?;
    assert_eq!(node.id().as_str(), "shot02");
    assert_eq!(node.kind(), GenerationKind::Video);
    assert_eq!(node.name(), "转身");
    assert_eq!(node.aliases(), ["Turn"]);
    assert!(!node.locked());
    assert_eq!(node.params().provider(), Some("studio"));
    assert_eq!(node.params().model(), Some("video-preview"));
    assert_eq!(node.params().get("duration"), Some("5"));
    assert_eq!(node.params().get("aspect-ratio"), Some("16:9"));
    assert_eq!(node.inputs().len(), 2);
    assert_eq!(node.inputs()[0].role(), "first-frame");
    assert_eq!(node.inputs()[0].target(), "shot01#first");
    assert_eq!(node.inputs()[1].target(), "media:imports/a.mp4#first");
    assert_eq!(
        node.prompt(),
        "延续 @{script/s02}，@{linxiao/elder} 缓缓转身 & 回头。"
    );
    assert_eq!(node.markers().len(), 2);
    assert_eq!(
        node.markers()[0].time(),
        &MarkerTime::Point(TimeMilliseconds::new(3800))
    );
    assert_eq!(
        node.markers()[1].time(),
        &MarkerTime::Interval {
            start: TimeMilliseconds::new(500),
            end: TimeMilliseconds::new(2000),
        }
    );
    assert_eq!(node.markers()[1].aliases(), ["Turn clip"]);
    Ok(())
}

#[test]
fn generation_node_writes_canonical_xml() -> TestResult {
    let source = fixture("node-video-valid.xml")?;
    let canonical = fixture("node-video-canonical.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let node = parsed.value().ok_or("node missing")?;
    assert_eq!(node.to_xml(), canonical);
    let reparsed = parse_generation_node(&node.to_xml(), "revision-2");
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    Ok(())
}

#[test]
fn audio_nodes_parse_their_specific_parameters() -> TestResult {
    let audio_source = fixture("node-audio-valid.xml")?;
    let audio = parse_generation_node(&audio_source, "revision-1");
    let audio_node = audio.value().ok_or("audio node missing")?;
    assert_eq!(audio_node.kind(), GenerationKind::Audio);
    assert!(audio_node.locked());
    assert_eq!(audio_node.params().audio_mode(), Some("tts"));
    Ok(())
}

#[test]
fn generation_node_requires_params_and_prompt() -> TestResult {
    let params_source = fixture("node-missing-params.xml")?;
    let params_parsed = parse_generation_node(&params_source, "revision-1");
    let params_diagnostic = first_diagnostic(&params_parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&params_diagnostic)?, "params");
    assert_eq!(
        params_diagnostic.range().start,
        params_diagnostic.range().end
    );

    let prompt_source = fixture("node-missing-prompt.xml")?;
    let prompt_parsed = parse_generation_node(&prompt_source, "revision-1");
    let prompt_diagnostic = first_diagnostic(&prompt_parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&prompt_diagnostic)?, "prompt");
    Ok(())
}

#[test]
fn generation_node_rejects_unknown_root_attributes() -> TestResult {
    let source = fixture("node-unknown-attribute.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::UNKNOWN_ATTRIBUTE)?;
    assert_eq!(field_of(&diagnostic)?, "generation.default-variant");
    Ok(())
}

#[test]
fn generation_node_rejects_invalid_booleans() -> TestResult {
    let source = fixture("node-bad-locked.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "locked");
    assert_eq!(source_slice(&source, diagnostic.range())?, "yes");
    Ok(())
}

#[test]
fn generation_node_requires_paired_provider_and_model() -> TestResult {
    let source = fixture("node-unpaired-model.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "params.provider");
    Ok(())
}

#[test]
fn generation_recipe_source_reports_attribute_and_prompt_ranges() -> TestResult {
    let source = "<image-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"studio\" model=\"m\" note=\"a > b\" />\n  <prompt>a &amp; b</prompt>\n</image-gen>\n";
    let parsed = parse_generation_recipe_source("canvases/main/nodes/shot.xml", source, "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let recipe = parsed.value().ok_or("recipe missing")?;
    assert_eq!(
        source_slice(source, recipe.params().range())?,
        "<params provider=\"studio\" model=\"m\" note=\"a > b\" />"
    );
    assert_eq!(
        source_slice(source, recipe.prompt().range())?,
        "<prompt>a &amp; b</prompt>"
    );
    assert_eq!(
        source_slice(source, recipe.prompt_content().range())?,
        "a &amp; b"
    );
    assert!(!recipe.prompt_self_closing());
    assert_eq!(source_slice(source, recipe.insertion().range())?, "");
    let note = recipe
        .attributes()
        .iter()
        .find(|attribute| attribute.name() == "note")
        .ok_or("note attribute missing")?;
    assert_eq!(note.value(), "a > b");
    assert_eq!(
        source_slice(source, note.value_location().range())?,
        "a > b"
    );
    assert_eq!(
        source_slice(source, note.attribute_location().range())?,
        "note=\"a > b\""
    );
    assert_eq!(note.value_location().path(), "canvases/main/nodes/shot.xml");
    assert_eq!(note.value_location().revision(), "revision-1");
    Ok(())
}

#[test]
fn generation_recipe_source_reports_a_self_closing_prompt() -> TestResult {
    let source = "<image-gen id=\"a\" name=\"A\">\n  <params />\n  <prompt />\n</image-gen>\n";
    let parsed = parse_generation_recipe_source("canvases/main/nodes/a.xml", source, "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let recipe = parsed.value().ok_or("recipe missing")?;
    assert!(recipe.prompt_self_closing());
    assert_eq!(source_slice(source, recipe.prompt().range())?, "<prompt />");
    assert!(recipe.attributes().is_empty());
    Ok(())
}

#[test]
fn video_prompts_carry_their_metadata_and_reject_unknown_values() -> TestResult {
    let video = |attributes: &str| {
        format!(
            "<video-gen id=\"a\" name=\"A\">\n  <params />\n  <prompt{attributes}>Rain.</prompt>\n</video-gen>\n"
        )
    };
    let legacy = parse_generation_node(&video(""), "revision-1");
    let legacy = legacy.value().ok_or("legacy node missing")?;
    assert_eq!(legacy.prompt_metadata(), &PromptMetadata::default());
    assert_eq!(legacy.to_xml(), video(""));

    let source = video(" checks=\"1\" keep-language-for=\"studio/night-shift\"");
    let parsed = parse_generation_node(&source, "revision-1");
    let node = parsed.value().ok_or("node missing")?;
    assert!(node.prompt_metadata().is_checked());
    assert!(node.prompt_metadata().keeps_language_for("studio", "night-shift"));
    assert!(!node.prompt_metadata().keeps_language_for("studio", "day-shift"));
    assert_eq!(node.to_xml(), source);
    let recipe = parse_generation_recipe_source("canvases/main/nodes/a.xml", &source, "revision-1");
    let recipe = recipe.value().ok_or("recipe missing")?;
    assert_eq!(recipe.prompt_metadata(), node.prompt_metadata());

    for (attributes, field) in [
        (" checks=\"2\"", "prompt.checks"),
        (" keep-language-for=\"night-shift\"", "prompt.keep-language-for"),
        (" language=\"en\"", "prompt"),
    ] {
        let parsed = parse_generation_node(&video(attributes), "revision-1");
        let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
        assert_eq!(field_of(&diagnostic)?, field, "{attributes}");
    }
    let image = video(" checks=\"1\"").replace("video-gen", "image-gen");
    let parsed = parse_generation_node(&image, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "prompt");
    Ok(())
}

#[test]
fn generation_recipe_source_refuses_an_invalid_node() -> TestResult {
    let source =
        "<image-gen id=\"a\" name=\"A\">\n  <params provider=\"p\" />\n  <prompt />\n</image-gen>\n";
    let parsed = parse_generation_recipe_source("canvases/main/nodes/a.xml", source, "revision-1");
    assert!(!parsed.is_valid());
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "params.provider");
    Ok(())
}

#[test]
fn generation_parameter_names_and_xml_escaping_follow_the_writer_rules() {
    assert!(is_generation_parameter_name("aspect-ratio"));
    assert!(is_generation_parameter_name("duration2"));
    assert!(is_generation_parameter_name("aspect_ratio"));
    assert!(is_generation_parameter_name("imageSize"));
    assert!(!is_generation_parameter_name("Bad Name"));
    assert!(!is_generation_parameter_name("note x"));
    assert!(!is_generation_parameter_name("_bad"));
    assert!(!is_generation_parameter_name("bad:name"));
    assert_eq!(escape_xml_text("a & <b>"), "a &amp; &lt;b&gt;");
    assert_eq!(
        escape_xml_attribute("say \"hi\" & <bye>"),
        "say &quot;hi&quot; &amp; &lt;bye&gt;"
    );
}

#[test]
fn audio_node_requires_a_known_mode() -> TestResult {
    let source = fixture("node-bad-audio-mode.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "params.mode");
    assert_eq!(source_slice(&source, diagnostic.range())?, "voice");
    Ok(())
}

#[test]
fn image_node_rejects_time_markers() -> TestResult {
    let source = fixture("node-markers-on-image.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "markers");
    Ok(())
}

#[test]
fn marker_time_literals_are_validated() -> TestResult {
    let source = fixture("node-bad-marker-time.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "marker.t");
    assert_eq!(source_slice(&source, diagnostic.range())?, "1.2345s");
    Ok(())
}

#[test]
fn marker_time_literals_accept_colon_and_decimal_forms() -> TestResult {
    let source = fixture("node-marker-time-forms.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let node = parsed.value().ok_or("node missing")?;
    assert_eq!(
        node.markers()[0].time(),
        &MarkerTime::Point(TimeMilliseconds::new(62_500))
    );
    assert_eq!(
        node.markers()[1].time(),
        &MarkerTime::Interval {
            start: TimeMilliseconds::new(2_400),
            end: TimeMilliseconds::new(3_800),
        }
    );
    Ok(())
}

#[test]
fn marker_ids_are_unique_within_the_node() -> TestResult {
    let source = fixture("node-duplicate-marker-id.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::DUPLICATE_ID)?;
    assert_eq!(field_of(&diagnostic)?, "marker[2].id");
    assert_eq!(source_slice(&source, diagnostic.range())?, "turn");
    let related = diagnostic
        .related()
        .first()
        .ok_or("related location missing")?;
    assert_eq!(source_slice(&source, related.range())?, "turn");
    assert!(related.range().start < diagnostic.range().start);
    Ok(())
}

#[test]
fn marker_interval_requires_both_ends() -> TestResult {
    let source = fixture("node-marker-unpaired.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "marker.start");
    assert_eq!(source_slice(&source, diagnostic.range())?, "1s");
    Ok(())
}

#[test]
fn input_ref_requires_role_and_target() -> TestResult {
    let source = fixture("node-bad-ref.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "ref.target");
    assert_eq!(diagnostic.range().start, diagnostic.range().end);
    Ok(())
}

#[test]
fn parameter_names_require_an_ascii_letter_start() -> TestResult {
    let source = fixture("node-bad-param-name.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&diagnostic)?, "params._aspect_ratio");
    assert_eq!(source_slice(&source, diagnostic.range())?, "_aspect_ratio");
    Ok(())
}

#[test]
fn generation_unescaped_less_than_carries_an_exact_fix() -> TestResult {
    let source = fixture("node-unescaped-lt.xml")?;
    let parsed = parse_generation_node(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_XML)?;
    let fix = diagnostic.fix().ok_or("fix missing")?;
    assert_eq!(source_slice(&source, fix.range())?, "<");
    assert_eq!(fix.replacement(), "&lt;");
    let repaired = apply_fix(&source, fix)?;
    let reparsed = parse_generation_node(&repaired, "revision-2");
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    Ok(())
}

#[test]
fn media_output_record_parses() -> TestResult {
    let source = fixture("output-valid.json")?;
    let parsed = parse_media_output(&source, "shot02", "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let record = parsed.value().ok_or("record missing")?;
    assert_eq!(record.version(), 2);
    assert_eq!(record.node().as_str(), "shot02");
    assert_eq!(record.source(), "media/outputs/shot02-7f3a.mp4");
    Ok(())
}

#[test]
fn media_output_node_must_match_the_file_name() -> TestResult {
    let source = fixture("output-node-mismatch.json")?;
    let parsed = parse_media_output(&source, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    assert_eq!(field_of(&diagnostic)?, "node");
    assert_eq!(source_slice(&source, diagnostic.range())?, "shot01");
    Ok(())
}

#[test]
fn media_output_with_an_invalid_file_name_reports_only_the_file_name() -> TestResult {
    let source = fixture("output-valid.json")?;
    let parsed = parse_media_output(&source, "Not-An-Id", "revision-1");
    assert_eq!(parsed.diagnostics().len(), 1);
    let diagnostic = parsed.diagnostics().first().ok_or("diagnostic missing")?;
    assert_eq!(field_of(diagnostic)?, "file-name");
    Ok(())
}

#[test]
fn media_output_rejects_unknown_fields() -> TestResult {
    let source = fixture("output-unknown-field.json")?;
    let parsed = parse_media_output(&source, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    assert_eq!(field_of(&diagnostic)?, "json");
    Ok(())
}

#[test]
fn media_output_source_stays_under_media_outputs() -> TestResult {
    let source = fixture("output-bad-src.json")?;
    let parsed = parse_media_output(&source, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    assert_eq!(field_of(&diagnostic)?, "src");
    assert_eq!(
        source_slice(&source, diagnostic.range())?,
        "media/imports/shot02-7f3a.mp4"
    );
    Ok(())
}

#[test]
fn media_output_version_is_current() -> TestResult {
    let source = fixture("output-bad-version.json")?;
    let parsed = parse_media_output(&source, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    assert_eq!(field_of(&diagnostic)?, "version");
    assert_eq!(source_slice(&source, diagnostic.range())?, "1");
    Ok(())
}

#[test]
fn json_error_offsets_count_bytes_not_characters() -> TestResult {
    let source = "{\"version\": 2, \"node\": \"林\" \"src\": \"x\"}";
    let parsed = parse_media_output(source, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    let expected = source.find("\"src\"").ok_or("missing token")?;
    assert_eq!(diagnostic.range().start, expected);
    Ok(())
}

#[test]
fn media_output_rejects_invalid_json() -> TestResult {
    let source = fixture("output-invalid-json.json")?;
    let parsed = parse_media_output(&source, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    assert_eq!(field_of(&diagnostic)?, "json");
    Ok(())
}

#[test]
fn constructed_media_output_writes_the_canonical_json() -> TestResult {
    let output = MediaOutput::new(id("shot02")?, "media/outputs/shot02-7f3a.mp4");
    assert_eq!(output.to_json(), fixture("output-valid.json")?);
    let reparsed = parse_media_output(&output.to_json(), "shot02", "revision-1");
    assert!(reparsed.is_valid(), "{:?}", reparsed.diagnostics());
    let unicode = MediaOutput::new(id("shot02")?, "media/outputs/雨夜.mp4");
    let reparsed = parse_media_output(&unicode.to_json(), "shot02", "revision-1");
    let reparsed = reparsed.value().ok_or("output missing")?;
    assert_eq!(reparsed.source(), "media/outputs/雨夜.mp4");
    Ok(())
}

#[test]
fn output_diagnostics_point_at_the_right_field_when_earlier_text_looks_like_a_key() -> TestResult {
    let source = fixture("output-key-like-src.json")?;
    let parsed = parse_media_output(&source, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    assert_eq!(field_of(&diagnostic)?, "node");
    assert_eq!(source_slice(&source, diagnostic.range())?, "shot01");
    Ok(())
}

#[test]
fn output_diagnostics_skip_string_values_that_match_a_field_name() -> TestResult {
    let source = fixture("output-string-value-like-key.json")?;
    let parsed = parse_media_output(&source, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    assert_eq!(field_of(&diagnostic)?, "node");
    assert_eq!(source_slice(&source, diagnostic.range())?, "shot01");
    Ok(())
}

#[test]
fn output_records_accept_a_bom_with_accurate_ranges() -> TestResult {
    let valid = format!("\u{feff}{}", fixture("output-valid.json")?);
    let parsed = parse_media_output(&valid, "shot02", "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let invalid = format!("\u{feff}{}", fixture("output-node-mismatch.json")?);
    let parsed = parse_media_output(&invalid, "shot02", "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::INVALID_SCHEMA)?;
    assert_eq!(source_slice(&invalid, diagnostic.range())?, "shot01");
    Ok(())
}

#[test]
fn transliteration_covers_chinese_mixed_scripts_and_empty_input() -> TestResult {
    let cases = [
        ("林霄", Some("linxiao")),
        ("Élodie", Some("elodie")),
        ("林霄 Élodie", Some("linxiao-elodie")),
        ("3D 人物", Some("3d-renwu")),
        ("雨夜-客栈", Some("yuye-kezhan")),
        ("🎬", None),
        ("--", None),
        ("", None),
    ];
    for (name, expected) in cases {
        assert_eq!(transliterate(name).as_deref(), expected, "name {name}");
    }
    Ok(())
}

#[test]
fn generated_ids_allocate_collisions_and_prefix_reserved_names() -> TestResult {
    let empty = BTreeSet::new();
    assert_eq!(generate_id("林霄", "character", &empty).as_str(), "linxiao");
    assert_eq!(
        generate_id("3D 人物", "character", &empty).as_str(),
        "character-3d-renwu"
    );
    assert_eq!(
        generate_id("CON", "character", &empty).as_str(),
        "character-con"
    );
    assert_eq!(
        generate_id("default", "character", &empty).as_str(),
        "character-default"
    );
    let mut occupied = BTreeSet::new();
    occupied.insert(id("linxiao")?);
    occupied.insert(id("linxiao-2")?);
    assert_eq!(
        generate_id("林霄", "character", &occupied).as_str(),
        "linxiao-3"
    );
    let emoji = generate_id("🎬", "canvas", &empty);
    let emoji_text = emoji.as_str();
    assert_eq!(emoji_text.len(), "canvas-".len() + 8);
    assert!(emoji_text.starts_with("canvas-"));
    assert!(emoji_text.get("canvas-".len()..).is_some_and(|token| {
        token
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || (b'2'..=b'7').contains(&byte))
    }));
    let long_name = "a".repeat(100);
    assert_eq!(generate_id(&long_name, "doc", &empty).as_str().len(), 64);
    Ok(())
}

#[test]
fn ascii_short_name_avoids_occupied_names() -> TestResult {
    let empty = BTreeSet::new();
    assert_eq!(ascii_short_name("客栈", &empty), "kezhan");
    let mut occupied = BTreeSet::new();
    occupied.insert(String::from("kezhan"));
    occupied.insert(String::from("kezhan-2"));
    assert_eq!(ascii_short_name("客栈", &occupied), "kezhan-3");
    assert!(ascii_short_name("🎬", &empty).starts_with("project-"));
    Ok(())
}

#[test]
fn aliases_are_limited_and_compared_after_normalization() -> TestResult {
    assert!(validate_alias_value("Lin Xiao").is_ok());
    assert!(validate_alias_value(&"a".repeat(64)).is_ok());
    assert!(validate_alias_value(&"a".repeat(65)).is_err());
    assert!(validate_alias_value("   ").is_err());
    assert!(validate_alias_value("line\nbreak").is_err());
    let duplicates = vec![String::from("Élodie"), String::from("e\u{301}lodie")];
    assert!(validate_alias_list(&duplicates).is_err());
    let too_many: Vec<String> = (0..9).map(|index| format!("alias-{index}")).collect();
    assert!(validate_alias_list(&too_many).is_err());
    assert_eq!(normalize_search_text("  ÉLODIE "), "élodie");
    Ok(())
}

#[test]
fn duplicate_search_names_reports_each_pair() -> TestResult {
    let entries = vec![
        NameEntry::new(id("linxiao")?, "林霄").with_aliases(vec![String::from("Lin Xiao")]),
        NameEntry::new(id("double")?, "Lin Xiao"),
        NameEntry::new(id("distinct")?, "Unrelated"),
    ];
    let duplicates = duplicate_search_names(&entries);
    assert_eq!(duplicates.len(), 1);
    let duplicate = duplicates.first().ok_or("duplicate missing")?;
    assert_eq!(duplicate.first().as_str(), "linxiao");
    assert_eq!(duplicate.second().as_str(), "double");
    assert_eq!(duplicate.text(), "Lin Xiao");
    Ok(())
}

#[test]
fn duplicate_ids_report_the_first_definition() -> TestResult {
    let locations = vec![
        IdLocation::new(id("linxiao")?, "entities/a.xml", "r1", 10..18),
        IdLocation::new(id("linxiao")?, "entities/b.xml", "r1", 10..18),
    ];
    let diagnostics = check_duplicate_ids(&locations);
    assert_eq!(diagnostics.len(), 1);
    let diagnostic = diagnostics.first().ok_or("diagnostic missing")?;
    assert_eq!(diagnostic.code(), DiagnosticCode::DUPLICATE_ID);
    assert_eq!(field_of(diagnostic)?, "id");
    let related = diagnostic.related().first().ok_or("related missing")?;
    assert_eq!(related.path(), Some("entities/a.xml"));
    Ok(())
}

#[test]
fn output_ownership_conflicts_cover_nodes_and_sources() -> TestResult {
    let records = vec![
        OutputRecordRef::media(
            id("shot02")?,
            "canvases/main/results/shot02.json",
            "r1",
            "media/outputs/a.mp4",
        ),
        OutputRecordRef::media(
            id("shot03")?,
            "canvases/main/results/shot03.json",
            "r1",
            "media/outputs/a.mp4",
        ),
        OutputRecordRef::media(
            id("shot03")?,
            "canvases/side/results/shot03.json",
            "r1",
            "media/outputs/b.mp4",
        ),
    ];
    let diagnostics = output_ownership_conflicts(&records);
    assert_eq!(diagnostics.len(), 2);
    assert_eq!(diagnostics[0].code(), DiagnosticCode::OUTPUT_OWNER_CONFLICT);
    assert_eq!(field_of(&diagnostics[0])?, "src");
    assert_eq!(field_of(&diagnostics[1])?, "node");
    Ok(())
}

#[test]
fn media_sources_are_relative_and_portable() -> TestResult {
    assert!(validate_media_source("media/imports/a.png").is_ok());
    assert!(validate_media_source("media/outputs/shot02.mp4").is_ok());
    assert!(validate_media_output_source("media/outputs/shot02.mp4").is_ok());
    assert!(validate_media_output_source("media/imports/a.png").is_err());
    for invalid in [
        "../media/imports/a.png",
        "/media/imports/a.png",
        "media/imports/../a.png",
        "media\\imports\\a.png",
        "media/imports/",
        "media/imports/.hidden",
        "assets/a.png",
    ] {
        assert!(validate_media_source(invalid).is_err(), "path {invalid}");
    }
    Ok(())
}

#[test]
fn symbol_ids_and_file_names_follow_the_schema() -> TestResult {
    let id = id("linxiao")?;
    assert_eq!(id.as_str(), "linxiao");
    assert_eq!(id.file_name("xml").as_deref(), Some("linxiao.xml"));
    assert!(id.file_name("XML").is_none());
    assert!(parse_id("Linxiao").is_err());
    assert!(parse_id("1linxiao").is_err());
    assert!(parse_id(&"a".repeat(65)).is_err());
    assert!(parse_id("default").is_ok());
    assert!(is_object_file_name("linxiao.xml"));
    assert!(!is_object_file_name("con.xml"));
    assert!(!is_object_file_name("default.xml"));
    assert!(!is_object_file_name("Linxiao.xml"));
    Ok(())
}

#[test]
fn reserved_default_is_only_valid_for_the_base_variant() -> TestResult {
    let entity = parse_entity(
        "<entity id=\"default\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Daily\"><desc /></variant></entity>",
        "revision-1",
    );
    let entity_diagnostic = first_diagnostic(&entity, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&entity_diagnostic)?, "entity.id");
    let media = parse_entity(
        "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Daily\"><desc /><media id=\"default\" src=\"media/imports/a.png\" /></variant></entity>",
        "revision-1",
    );
    let media_diagnostic = first_diagnostic(&media, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&media_diagnostic)?, "media.id");
    let node = parse_generation_node(
        "<image-gen id=\"default\" name=\"Draft\"><params provider=\"p\" model=\"m\" /><prompt /></image-gen>",
        "revision-1",
    );
    let node_diagnostic = first_diagnostic(&node, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&node_diagnostic)?, "id");
    assert!(id("default")?.file_name("xml").is_none());
    Ok(())
}

#[test]
fn symbol_id_from_contract_is_usable() -> TestResult {
    let symbol = id("shot02")?;
    assert_eq!(symbol.as_str(), "shot02");
    assert!(!symbol.is_base_variant());
    assert!(id("default")?.is_base_variant());
    Ok(())
}

#[test]
fn canonical_output_self_closes_empty_text_fields() -> TestResult {
    let source = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Daily\"><desc /></variant></entity>";
    let parsed = parse_entity(source, "revision-1");
    let entity = parsed.value().ok_or("entity missing")?;
    assert!(entity.to_xml().contains("<desc />"));
    let generation = parse_generation_node(
        "<image-gen id=\"draft\" name=\"Draft\"><params provider=\"p\" model=\"m\" /><prompt /></image-gen>",
        "revision-1",
    );
    let node = generation.value().ok_or("node missing")?;
    assert!(node.to_xml().contains("<prompt />"));
    Ok(())
}

#[test]
fn byte_ranges_survive_a_bom_and_non_ascii_prefixes() -> TestResult {
    let source = format!("\u{feff}{}", fixture("entity-unknown-attribute.xml")?);
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::UNKNOWN_ATTRIBUTE)?;
    assert!(source_slice(&source, diagnostic.range())?.starts_with("default-variant"));
    let unicode_source = "<entity id=\"hero\" kind=\"character\" name=\"Hero\"><variant id=\"default\" name=\"Daily\"><desc>林 & B</desc></variant></entity>";
    let unicode_parsed = parse_entity(unicode_source, "revision-1");
    let unicode_diagnostic = first_diagnostic(&unicode_parsed, DiagnosticCode::INVALID_XML)?;
    let fix = unicode_diagnostic.fix().ok_or("fix missing")?;
    assert_eq!(source_slice(unicode_source, fix.range())?, "&");
    let missing_name_source = format!("\u{feff}{}", fixture("entity-missing-name.xml")?);
    let missing_name = parse_entity(&missing_name_source, "revision-1");
    let missing_name_diagnostic = first_diagnostic(&missing_name, DiagnosticCode::INVALID_XML)?;
    assert_eq!(
        missing_name_source
            .as_bytes()
            .get(missing_name_diagnostic.range().start),
        Some(&b'>')
    );
    Ok(())
}

#[test]
fn related_diagnostic_ranges_include_the_bom_offset() -> TestResult {
    let source = format!("\u{feff}{}", fixture("entity-duplicate-id.xml")?);
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::DUPLICATE_ID)?;
    assert_eq!(source_slice(&source, diagnostic.range())?, "elder");
    let related = diagnostic
        .related()
        .first()
        .ok_or("related location missing")?;
    assert_eq!(source_slice(&source, related.range())?, "elder");
    Ok(())
}

#[test]
fn entity_rejects_dtds_namespaces_and_processing_instructions() -> TestResult {
    for name in [
        "entity-dtd.xml",
        "entity-namespace.xml",
        "entity-unused-namespace.xml",
        "entity-processing-instruction.xml",
    ] {
        let source = fixture(name)?;
        let parsed = parse_entity(&source, "revision-1");
        assert!(!parsed.is_valid(), "fixture {name}");
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code() == DiagnosticCode::INVALID_XML),
            "fixture {name}"
        );
    }
    Ok(())
}

#[test]
fn entity_allows_comments_and_character_references() -> TestResult {
    let source = fixture("entity-comments-valid.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    assert!(parsed.is_valid(), "{:?}", parsed.diagnostics());
    let entity = parsed.value().ok_or("entity missing")?;
    let desc = entity.base_variant().map(|variant| variant.description());
    assert_eq!(desc, Some("黑发微乱 & 平静。"));
    Ok(())
}

#[test]
fn entity_rejects_repeated_desc_and_missing_required_attributes() -> TestResult {
    let desc_source = fixture("entity-duplicate-desc.xml")?;
    let desc_parsed = parse_entity(&desc_source, "revision-1");
    let desc_diagnostic = first_diagnostic(&desc_parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&desc_diagnostic)?, "variant.desc");

    let name_source = fixture("entity-missing-name.xml")?;
    let name_parsed = parse_entity(&name_source, "revision-1");
    let name_diagnostic = first_diagnostic(&name_parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&name_diagnostic)?, "entity.name");
    assert_eq!(name_diagnostic.range().start, name_diagnostic.range().end);
    Ok(())
}

#[test]
fn entity_rejects_duplicate_media_ids() -> TestResult {
    let source = fixture("entity-duplicate-media-id.xml")?;
    let parsed = parse_entity(&source, "revision-1");
    let diagnostic = first_diagnostic(&parsed, DiagnosticCode::DUPLICATE_ID)?;
    assert_eq!(field_of(&diagnostic)?, "media[2].id");
    assert_eq!(source_slice(&source, diagnostic.range())?, "front");
    Ok(())
}

#[test]
fn generation_node_rejects_unknown_and_repeated_elements() -> TestResult {
    let unknown_source = fixture("node-unknown-element.xml")?;
    let unknown_parsed = parse_generation_node(&unknown_source, "revision-1");
    let unknown_diagnostic = first_diagnostic(&unknown_parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&unknown_diagnostic)?, "generation");

    let prompt_source = fixture("node-duplicate-prompt.xml")?;
    let prompt_parsed = parse_generation_node(&prompt_source, "revision-1");
    let prompt_diagnostic = first_diagnostic(&prompt_parsed, DiagnosticCode::INVALID_XML)?;
    assert_eq!(field_of(&prompt_diagnostic)?, "prompt");
    Ok(())
}

#[test]
fn escaped_recipe_values_round_trip_through_the_compiler() -> TestResult {
    let prompt = "say \"hi\" & <bye> 'quoted' 中文";
    let note = "a > b & \"c\" 'd'";
    let source = format!(
        "<image-gen id=\"shot\" name=\"Shot\">\n  <params provider=\"studio\" model=\"image-preview\" note=\"{}\" />\n  <prompt>{}</prompt>\n</image-gen>\n",
        escape_xml_attribute(note),
        escape_xml_text(prompt)
    );
    let recipe = parse_generation_recipe_source("canvases/main/nodes/shot.xml", &source, "rev-1");
    assert!(recipe.is_valid(), "{:?}", recipe.diagnostics());
    let mut update = SemanticUpdate::new().with_defaults(CreativeDefaults::default());
    update = update.with_file(parse_source_in_scope(
        SourceFile::new(
            "canvases/main/nodes/shot.xml".to_owned(),
            "rev-1".to_owned(),
            Arc::from(source.as_bytes()),
        ),
        None,
        SymbolScope::Global,
    ));
    let snapshot = update_snapshot(None, update);
    let schema = ModelSchema::new("studio", "image-preview")
        .with_parameter("note", ParameterRule::new(ParameterValueType::Text));
    let CompileResult::Ready(plan) = compile(&snapshot, &id("shot")?, &schema, &MediaFacts::new())
    else {
        return Err("the generation plan compiles".into());
    };
    let compiled_prompt = plan
        .prompt()
        .iter()
        .find_map(|part| match part {
            PromptPart::Text(text) => Some(text.as_str()),
            PromptPart::Slot(_) => None,
            _ => None,
        })
        .ok_or("the compiled prompt has text")?;
    assert_eq!(compiled_prompt, prompt);
    assert_eq!(plan.params().get("note"), Some(note));
    Ok(())
}
