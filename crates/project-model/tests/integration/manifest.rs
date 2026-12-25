use std::error::Error;
use std::fs::read_to_string;
use std::path::Path;

use insta::assert_snapshot;
use project_model::{
    CreativeDefaults, Diagnostic, DiagnosticCode, MANIFEST_SCHEMA_VERSION, ManifestDraft,
    ManifestEdit, ManifestField, ManifestUpdateError, ManifestValue, ModelDefaults, ModelTask,
    Parsed, ProjectId, ProjectManifest, check_manifest_agent_write, parse_manifest,
    update_manifest,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct CaseFile {
    case: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    before: String,
    after: String,
    diagnostic: String,
    field: String,
}

fn fixture(name: &str) -> Result<String, Box<dyn Error>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/migration/fixtures/project-manifest")
        .join(name);
    Ok(read_to_string(path)?)
}

fn line_and_column(source: &str, position: usize) -> (usize, usize) {
    let (text, position) = match source.strip_prefix('\u{feff}') {
        Some(text) => (text, position.saturating_sub('\u{feff}'.len_utf8())),
        None => (source, position),
    };
    let position = position.min(text.len());
    let prefix = text.get(..position).unwrap_or("");
    let line = prefix.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let line_start = prefix.rfind('\n').map(|index| index + 1).unwrap_or(0);
    let column = text
        .get(line_start..position)
        .map(|text| text.chars().count() + 1)
        .unwrap_or(1);
    (line, column)
}

fn render_diagnostics(source: &str, diagnostics: &[Diagnostic]) -> String {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let (line, column) = line_and_column(source, diagnostic.range().start);
            let field = diagnostic.field().unwrap_or("");
            let expected = diagnostic.expected().unwrap_or("");
            let text = source.get(diagnostic.range().clone()).unwrap_or("");
            format!(
                "{line}:{column} [{}] field={field} expected={expected} text={text:?}\n",
                diagnostic.code().as_str()
            )
        })
        .collect()
}

fn apply_change(source: &str, before: &str, after: &str) -> String {
    if after.is_empty() {
        let line = format!("{before}\n");
        if source.contains(&line) {
            source.replacen(&line, "", 1)
        } else {
            source.replacen(before, "", 1)
        }
    } else {
        source.replacen(before, after, 1)
    }
}

fn parse_change(
    before: &str,
    after: &str,
) -> Result<(String, Parsed<ProjectManifest>), Box<dyn Error>> {
    let source = apply_change(&fixture("valid.toml")?, before, after);
    let parsed = parse_manifest(&source, "revision-1");
    Ok((source, parsed))
}

#[test]
fn valid_manifest_parses_without_diagnostics() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let parsed = parse_manifest(&source, "revision-1");
    assert!(parsed.diagnostics().is_empty());
    let manifest = parsed.value().ok_or("manifest was rejected")?;

    assert_eq!(manifest.schema_version(), MANIFEST_SCHEMA_VERSION);
    assert_eq!(
        manifest.id().as_str(),
        "01a25f49-c5c0-7012-8b56-4f90d9b941a2"
    );
    assert_eq!(manifest.name(), "客栈");
    assert_eq!(manifest.aliases(), ["The Inn"]);
    assert_eq!(manifest.description(), Some("一段发生在雨夜客栈的故事。"));
    assert_eq!(manifest.cover(), Some("media/imports/cover.png"));
    assert_eq!(manifest.created_at(), "2026-12-10T09:30:00Z");
    assert_eq!(manifest.created_with(), "0.1.0");
    assert_eq!(manifest.creative_defaults().aspect_ratio(), "16:9");
    assert_eq!(manifest.creative_defaults().resolution(), "1080p");
    assert_eq!(manifest.creative_defaults().fps(), 24);
    assert_eq!(manifest.creative_defaults().language(), "zh-CN");
    assert_eq!(
        manifest
            .model_defaults()
            .get(ModelTask::Video)
            .map(|selection| (selection.provider(), selection.model())),
        Some(("studio", "video-preview"))
    );
    Ok(())
}

#[test]
fn canonical_serialization_matches_the_reference_fixture() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let parsed = parse_manifest(&source, "revision-1");
    let manifest = parsed.value().ok_or("manifest was rejected")?;
    assert_eq!(manifest.to_toml(), source);
    Ok(())
}

#[test]
fn conformance_cases_report_the_expected_diagnostic() -> Result<(), Box<dyn Error>> {
    let cases_source = fixture("cases.toml")?;
    let cases: CaseFile = toml::from_str(&cases_source)?;
    let mut report = String::new();

    for case in cases.case {
        let (source, parsed) = parse_change(&case.before, &case.after)?;
        assert!(
            parsed.diagnostics().iter().any(|diagnostic| {
                diagnostic.code().as_str() == case.diagnostic
                    && diagnostic.field() == Some(case.field.as_str())
            }),
            "case {} did not report {} at {}",
            case.id,
            case.diagnostic,
            case.field
        );
        report.push_str(&format!("## {}\n", case.id));
        report.push_str(&render_diagnostics(&source, parsed.diagnostics()));
    }

    assert_snapshot!(report, @r#"
    ## unknown_key
    6:1 [manifest.unknown_key] field=endpoint expected=known-manifest-key text="endpoint"
    ## unsupported_version
    1:18 [manifest.unsupported_version] field=schema_version expected=schema_version = 3 text="999"
    ## missing_identity
    9:1 [manifest.required_field] field=id expected=lowercase-uuid-v7 text=""
    ## invalid_identity
    2:6 [manifest.invalid_value] field=id expected=lowercase-uuid-v7 text="\"01a25f49-c5c0-4012-8b56-4f90d9b941a2\""
    ## invalid_created_at
    7:14 [manifest.invalid_value] field=created_at expected=rfc3339-timestamp text="\"2026-12-10 09:30\""
    ## cover_out_of_bounds
    6:9 [manifest.invalid_value] field=cover expected=media-path-without-parent-segments text="\"media/imports/../../cover.png\""
    ## invalid_fps
    13:7 [manifest.invalid_value] field=creative_defaults.fps expected=positive-integer text="0"
    ## orphan_model
    19:1 [manifest.model_pair] field=model_defaults.video_model expected=provider-and-model-pair text="video_model"
    ## local_state_in_manifest
    5:1 [manifest.unknown_key] field=last_open_canvas expected=known-manifest-key text="last_open_canvas"
    ## duplicate_alias
    4:23 [identity.invalid_alias] field=aliases expected=unique-alias text="\"the inn\""
    "#);
    Ok(())
}

#[test]
fn schema_rules_report_expected_diagnostics() -> Result<(), Box<dyn Error>> {
    let cases: [(&str, &str, &str, DiagnosticCode, &str); 44] = [
        (
            "duplicate_key",
            "name = \"客栈\"",
            "name = \"客栈\"\nname = \"客栈\"",
            DiagnosticCode::INVALID_MANIFEST,
            "name",
        ),
        (
            "missing_version",
            "schema_version = 3",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "schema_version",
        ),
        (
            "wrong_version_type",
            "schema_version = 3",
            "schema_version = \"2\"",
            DiagnosticCode::INVALID_VALUE,
            "schema_version",
        ),
        (
            "missing_name",
            "name = \"客栈\"",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "name",
        ),
        (
            "empty_name",
            "name = \"客栈\"",
            "name = \"  \"",
            DiagnosticCode::INVALID_VALUE,
            "name",
        ),
        (
            "name_control_character",
            "name = \"客栈\"",
            "name = \"客\\n栈\"",
            DiagnosticCode::INVALID_VALUE,
            "name",
        ),
        (
            "missing_created_at",
            "created_at = \"2026-12-10T09:30:00Z\"",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "created_at",
        ),
        (
            "missing_created_with",
            "created_with = \"0.1.0\"",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "created_with",
        ),
        (
            "empty_created_with",
            "created_with = \"0.1.0\"",
            "created_with = \"\"",
            DiagnosticCode::INVALID_VALUE,
            "created_with",
        ),
        (
            "aliases_wrong_type",
            "aliases = [\"The Inn\"]",
            "aliases = \"The Inn\"",
            DiagnosticCode::INVALID_VALUE,
            "aliases",
        ),
        (
            "alias_value_wrong_type",
            "aliases = [\"The Inn\"]",
            "aliases = [7]",
            DiagnosticCode::INVALID_VALUE,
            "aliases",
        ),
        (
            "alias_empty",
            "aliases = [\"The Inn\"]",
            "aliases = [\"\"]",
            DiagnosticCode::INVALID_ALIAS,
            "aliases",
        ),
        (
            "alias_too_long",
            "aliases = [\"The Inn\"]",
            "aliases = [\"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcd\"]",
            DiagnosticCode::INVALID_ALIAS,
            "aliases",
        ),
        (
            "too_many_aliases",
            "aliases = [\"The Inn\"]",
            "aliases = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\", \"h\", \"i\"]",
            DiagnosticCode::INVALID_ALIAS,
            "aliases",
        ),
        (
            "duplicate_alias_nfc",
            "aliases = [\"The Inn\"]",
            "aliases = [\"Café\", \"Cafe\u{301}\"]",
            DiagnosticCode::INVALID_ALIAS,
            "aliases",
        ),
        (
            "description_wrong_type",
            "description = \"一段发生在雨夜客栈的故事。\"",
            "description = 7",
            DiagnosticCode::INVALID_VALUE,
            "description",
        ),
        (
            "cover_wrong_type",
            "cover = \"media/imports/cover.png\"",
            "cover = 7",
            DiagnosticCode::INVALID_VALUE,
            "cover",
        ),
        (
            "cover_absolute",
            "cover = \"media/imports/cover.png\"",
            "cover = \"/media/imports/cover.png\"",
            DiagnosticCode::INVALID_VALUE,
            "cover",
        ),
        (
            "cover_missing_prefix",
            "cover = \"media/imports/cover.png\"",
            "cover = \"cover.png\"",
            DiagnosticCode::INVALID_VALUE,
            "cover",
        ),
        (
            "cover_not_an_image",
            "cover = \"media/imports/cover.png\"",
            "cover = \"media/imports/cover.txt\"",
            DiagnosticCode::INVALID_VALUE,
            "cover",
        ),
        (
            "cover_backslash",
            "cover = \"media/imports/cover.png\"",
            "cover = \"media\\\\imports\\\\cover.png\"",
            DiagnosticCode::INVALID_VALUE,
            "cover",
        ),
        (
            "created_at_wrong_type",
            "created_at = \"2026-12-10T09:30:00Z\"",
            "created_at = 7",
            DiagnosticCode::INVALID_VALUE,
            "created_at",
        ),
        (
            "created_at_out_of_range",
            "created_at = \"2026-12-10T09:30:00Z\"",
            "created_at = \"2026-13-10T09:30:00Z\"",
            DiagnosticCode::INVALID_VALUE,
            "created_at",
        ),
        (
            "creative_defaults_wrong_type",
            "[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"",
            "creative_defaults = 7",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults",
        ),
        (
            "missing_creative_defaults",
            "[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"\n\n",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "creative_defaults",
        ),
        (
            "missing_aspect_ratio",
            "aspect_ratio = \"16:9\"",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "creative_defaults.aspect_ratio",
        ),
        (
            "missing_resolution",
            "resolution = \"1080p\"",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "creative_defaults.resolution",
        ),
        (
            "missing_fps",
            "fps = 24",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "creative_defaults.fps",
        ),
        (
            "missing_language",
            "language = \"zh-CN\"",
            "",
            DiagnosticCode::REQUIRED_FIELD,
            "creative_defaults.language",
        ),
        (
            "fps_wrong_type",
            "fps = 24",
            "fps = \"24\"",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults.fps",
        ),
        (
            "aspect_ratio_single_number",
            "aspect_ratio = \"16:9\"",
            "aspect_ratio = \"16\"",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults.aspect_ratio",
        ),
        (
            "aspect_ratio_zero",
            "aspect_ratio = \"16:9\"",
            "aspect_ratio = \"0:9\"",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults.aspect_ratio",
        ),
        (
            "aspect_ratio_extra_part",
            "aspect_ratio = \"16:9\"",
            "aspect_ratio = \"16:9:2\"",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults.aspect_ratio",
        ),
        (
            "resolution_without_suffix",
            "resolution = \"1080p\"",
            "resolution = \"1080\"",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults.resolution",
        ),
        (
            "resolution_zero",
            "resolution = \"1080p\"",
            "resolution = \"0p\"",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults.resolution",
        ),
        (
            "resolution_uppercase_suffix",
            "resolution = \"1080p\"",
            "resolution = \"1080P\"",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults.resolution",
        ),
        (
            "language_underscore",
            "language = \"zh-CN\"",
            "language = \"zh_CN\"",
            DiagnosticCode::INVALID_VALUE,
            "creative_defaults.language",
        ),
        (
            "unknown_creative_key",
            "fps = 24",
            "fps = 24\nsize = \"large\"",
            DiagnosticCode::UNKNOWN_KEY,
            "creative_defaults.size",
        ),
        (
            "model_defaults_wrong_type",
            "video_provider = \"studio\"",
            "video_provider = 7",
            DiagnosticCode::INVALID_VALUE,
            "model_defaults.video_provider",
        ),
        (
            "unknown_model_key",
            "video_provider = \"studio\"",
            "video_provider = \"studio\"\nvideo_endpoint = \"local\"",
            DiagnosticCode::UNKNOWN_KEY,
            "model_defaults.video_endpoint",
        ),
        (
            "missing_model_provider",
            "image_provider = \"studio\"",
            "",
            DiagnosticCode::MODEL_PAIR,
            "model_defaults.image_model",
        ),
        (
            "empty_model_provider",
            "image_provider = \"studio\"",
            "image_provider = \"  \"",
            DiagnosticCode::INVALID_VALUE,
            "model_defaults.image_provider",
        ),
        (
            "unsupported_version_one",
            "schema_version = 3",
            "schema_version = 1",
            DiagnosticCode::UNSUPPORTED_VERSION,
            "schema_version",
        ),
        (
            "unknown_table",
            "audio_model = \"voice-preview\"",
            "audio_model = \"voice-preview\"\n\n[settings]\ntheme = \"dark\"",
            DiagnosticCode::UNKNOWN_KEY,
            "settings",
        ),
    ];

    let valid = fixture("valid.toml")?;
    let mut report = String::new();
    for (id, before, after, code, path) in cases {
        let source = apply_change(&valid, before, after);
        let parsed = parse_manifest(&source, "revision-1");
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code() == code && diagnostic.field() == Some(path)),
            "case {id} did not report {} at {path}",
            code.as_str()
        );
        report.push_str(&format!("## {id}\n"));
        report.push_str(&render_diagnostics(&source, parsed.diagnostics()));
    }

    assert_snapshot!(report, @r#"
    ## duplicate_key
    4:1 [invalid_manifest] field=name expected=unique-key text="name"
    ## missing_version
    9:1 [manifest.required_field] field=schema_version expected=schema_version = 3 text=""
    ## wrong_version_type
    1:18 [manifest.invalid_value] field=schema_version expected=integer text="\"2\""
    ## missing_name
    9:1 [manifest.required_field] field=name expected=non-empty-project-name text=""
    ## empty_name
    3:8 [manifest.invalid_value] field=name expected=non-empty-project-name text="\"  \""
    ## name_control_character
    3:8 [manifest.invalid_value] field=name expected=single-line-project-name text="\"客\\n栈\""
    ## missing_created_at
    9:1 [manifest.required_field] field=created_at expected=rfc3339-timestamp text=""
    ## missing_created_with
    9:1 [manifest.required_field] field=created_with expected=application-version text=""
    ## empty_created_with
    8:16 [manifest.invalid_value] field=created_with expected=non-empty-application-version text="\"\""
    ## aliases_wrong_type
    4:11 [manifest.invalid_value] field=aliases expected=string-list text="\"The Inn\""
    ## alias_value_wrong_type
    4:12 [manifest.invalid_value] field=aliases expected=string text="7"
    ## alias_empty
    4:12 [identity.invalid_alias] field=aliases expected=non-empty-alias text="\"\""
    ## alias_too_long
    4:12 [identity.invalid_alias] field=aliases expected=at-most-64-scalars text="\"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcd\""
    ## too_many_aliases
    4:11 [identity.invalid_alias] field=aliases expected=at-most-8-aliases text="[\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\", \"h\", \"i\"]"
    ## duplicate_alias_nfc
    4:20 [identity.invalid_alias] field=aliases expected=unique-alias text="\"Cafe\u{301}\""
    ## description_wrong_type
    5:15 [manifest.invalid_value] field=description expected=string text="7"
    ## cover_wrong_type
    6:9 [manifest.invalid_value] field=cover expected=string text="7"
    ## cover_absolute
    6:9 [manifest.invalid_value] field=cover expected=project-relative-media-path text="\"/media/imports/cover.png\""
    ## cover_missing_prefix
    6:9 [manifest.invalid_value] field=cover expected=media-imports-or-outputs-path text="\"cover.png\""
    ## cover_not_an_image
    6:9 [manifest.invalid_value] field=cover expected=image-file-extension text="\"media/imports/cover.txt\""
    ## cover_backslash
    6:9 [manifest.invalid_value] field=cover expected=forward-slash-media-path text="\"media\\\\imports\\\\cover.png\""
    ## created_at_wrong_type
    7:14 [manifest.invalid_value] field=created_at expected=string text="7"
    ## created_at_out_of_range
    7:14 [manifest.invalid_value] field=created_at expected=rfc3339-timestamp text="\"2026-13-10T09:30:00Z\""
    ## creative_defaults_wrong_type
    10:21 [manifest.invalid_value] field=creative_defaults expected=creative-defaults-table text="7"
    ## missing_creative_defaults
    10:1 [manifest.required_field] field=creative_defaults expected=creative-defaults-table text=""
    ## missing_aspect_ratio
    13:19 [manifest.required_field] field=creative_defaults.aspect_ratio expected=two-positive-integers-separated-by-colon text=""
    ## missing_resolution
    13:19 [manifest.required_field] field=creative_defaults.resolution expected=positive-integer-short-side-tier text=""
    ## missing_fps
    13:19 [manifest.required_field] field=creative_defaults.fps expected=positive-integer text=""
    ## missing_language
    13:9 [manifest.required_field] field=creative_defaults.language expected=bcp-47-language-tag text=""
    ## fps_wrong_type
    13:7 [manifest.invalid_value] field=creative_defaults.fps expected=positive-integer text="\"24\""
    ## aspect_ratio_single_number
    11:16 [manifest.invalid_value] field=creative_defaults.aspect_ratio expected=two-positive-integers-separated-by-colon text="\"16\""
    ## aspect_ratio_zero
    11:16 [manifest.invalid_value] field=creative_defaults.aspect_ratio expected=two-positive-integers-separated-by-colon text="\"0:9\""
    ## aspect_ratio_extra_part
    11:16 [manifest.invalid_value] field=creative_defaults.aspect_ratio expected=two-positive-integers-separated-by-colon text="\"16:9:2\""
    ## resolution_without_suffix
    12:14 [manifest.invalid_value] field=creative_defaults.resolution expected=positive-integer-short-side-tier text="\"1080\""
    ## resolution_zero
    12:14 [manifest.invalid_value] field=creative_defaults.resolution expected=positive-integer-short-side-tier text="\"0p\""
    ## resolution_uppercase_suffix
    12:14 [manifest.invalid_value] field=creative_defaults.resolution expected=positive-integer-short-side-tier text="\"1080P\""
    ## language_underscore
    14:12 [manifest.invalid_value] field=creative_defaults.language expected=bcp-47-language-tag text="\"zh_CN\""
    ## unknown_creative_key
    14:1 [manifest.unknown_key] field=creative_defaults.size expected=known-manifest-key text="size"
    ## model_defaults_wrong_type
    19:18 [manifest.invalid_value] field=model_defaults.video_provider expected=string text="7"
    ## unknown_model_key
    20:1 [manifest.unknown_key] field=model_defaults.video_endpoint expected=known-manifest-key text="video_endpoint"
    ## missing_model_provider
    17:1 [manifest.model_pair] field=model_defaults.image_model expected=provider-and-model-pair text="image_model"
    ## empty_model_provider
    17:18 [manifest.invalid_value] field=model_defaults.image_provider expected=non-empty-model-identifier text="\"  \""
    ## unsupported_version_one
    1:18 [manifest.unsupported_version] field=schema_version expected=schema_version = 3 text="1"
    ## unknown_table
    24:2 [manifest.unknown_key] field=settings expected=known-manifest-key text="settings"
    "#);
    Ok(())
}

#[test]
fn duplicate_alias_points_at_the_first_definition() -> Result<(), Box<dyn Error>> {
    let source = apply_change(
        &fixture("valid.toml")?,
        "aliases = [\"The Inn\"]",
        "aliases = [\"The Inn\", \"the inn\"]",
    );
    let parsed = parse_manifest(&source, "revision-1");
    let diagnostic = parsed
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::INVALID_ALIAS)
        .ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.revision(), "revision-1");
    assert_eq!(diagnostic.field(), Some("aliases"));
    assert_eq!(diagnostic.expected(), Some("unique-alias"));
    let related = diagnostic
        .related()
        .first()
        .ok_or("missing related location")?;
    assert_eq!(related.revision(), "revision-1");
    assert_eq!(source.get(related.range().clone()), Some("\"The Inn\""));
    Ok(())
}

#[test]
fn diagnostic_range_covers_the_original_utf8_bytes() -> Result<(), Box<dyn Error>> {
    let source = apply_change(&fixture("valid.toml")?, "fps = 24", "fps = 0");
    let parsed = parse_manifest(&source, "revision-1");
    let diagnostic = parsed
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::INVALID_VALUE)
        .ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.range(), &(320..321));
    assert_eq!(source.get(diagnostic.range().clone()).ok_or("range")?, "0");
    assert_eq!(line_and_column(&source, diagnostic.range().start), (13, 7));
    Ok(())
}

#[test]
fn bom_is_accepted_and_diagnostics_use_original_offsets() -> Result<(), Box<dyn Error>> {
    let source = format!("\u{feff}{}", fixture("valid.toml")?);
    let parsed = parse_manifest(&source, "revision-1");
    assert!(parsed.is_valid());

    let invalid = apply_change(&source, "fps = 24", "fps = 0");
    let parsed = parse_manifest(&invalid, "revision-1");
    let diagnostic = parsed
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == DiagnosticCode::INVALID_VALUE)
        .ok_or("missing diagnostic")?;
    assert_eq!(invalid.get(diagnostic.range().clone()).ok_or("range")?, "0");
    assert_eq!(line_and_column(&invalid, diagnostic.range().start), (13, 7));
    Ok(())
}

#[test]
fn inline_and_dotted_tables_are_valid() -> Result<(), Box<dyn Error>> {
    let source = r#"schema_version = 3
id = "01a25f49-c5c0-7012-8b56-4f90d9b941a2"
name = "客栈"
created_at = "2026-12-10T09:30:00Z"
created_with = "0.1.0"
creative_defaults = { aspect_ratio = "16:9", resolution = "1080p", fps = 24, language = "zh-CN" }
model_defaults.image_provider = "studio"
model_defaults.image_model = "poster-preview"
"#;
    let parsed = parse_manifest(source, "revision-1");
    assert!(parsed.diagnostics().is_empty());
    let manifest = parsed.value().ok_or("manifest was rejected")?;
    assert_eq!(manifest.creative_defaults().aspect_ratio(), "16:9");
    assert_eq!(
        manifest
            .model_defaults()
            .get(ModelTask::Image)
            .map(|selection| selection.model()),
        Some("poster-preview")
    );
    Ok(())
}

#[test]
fn minimal_manifest_serializes_in_canonical_order() -> Result<(), Box<dyn Error>> {
    let id = ProjectId::parse("01a25f49-c5c0-7012-8b56-4f90d9b941a2")?;
    let mut models = ModelDefaults::new();
    models.insert(ModelTask::Image, "studio", "poster-preview")?;
    let draft = ManifestDraft::new("客栈", CreativeDefaults::default()).with_model_defaults(models);
    let manifest = ProjectManifest::create(draft, id, "2026-12-10T17:30:00+08:00", "0.1.0")?;
    assert_eq!(manifest.created_at(), "2026-12-10T09:30:00Z");
    assert_snapshot!(manifest.to_toml(), @r#"
    schema_version = 3
    id = "01a25f49-c5c0-7012-8b56-4f90d9b941a2"
    name = "客栈"
    created_at = "2026-12-10T09:30:00Z"
    created_with = "0.1.0"

    [creative_defaults]
    aspect_ratio = "16:9"
    resolution = "1080p"
    fps = 24
    language = "en"

    [model_defaults]
    image_provider = "studio"
    image_model = "poster-preview"
    "#);
    assert!(parse_manifest(&manifest.to_toml(), "revision-1").is_valid());
    Ok(())
}

#[test]
fn description_escapes_round_trip() -> Result<(), Box<dyn Error>> {
    let id = ProjectId::parse("01a25f49-c5c0-7012-8b56-4f90d9b941a2")?;
    let draft = ManifestDraft::new("客栈", CreativeDefaults::default())
        .with_description(Some("quote \" backslash \\ newline\nend".to_owned()));
    let manifest = ProjectManifest::create(draft, id, "2026-12-10T09:30:00Z", "0.1.0")?;
    let serialized = manifest.to_toml();
    let parsed = parse_manifest(&serialized, "revision-1");
    assert!(parsed.diagnostics().is_empty());
    assert_eq!(
        parsed.value().and_then(|manifest| manifest.description()),
        Some("quote \" backslash \\ newline\nend")
    );
    Ok(())
}

#[test]
fn project_id_generation_uses_uuid_v7() -> Result<(), Box<dyn Error>> {
    let id = ProjectId::new();
    assert_eq!(id.as_str().len(), 36);
    assert_eq!(id.as_str().chars().nth(14), Some('7'));
    assert!(ProjectId::parse(id.as_str()).is_ok());
    assert!(ProjectId::parse("01a25f49-c5c0-4012-8b56-4f90d9b941a2").is_err());
    assert!(ProjectId::parse("01A25F49-C5C0-7012-8B56-4F90D9B941A2").is_err());
    assert!(ProjectId::parse("01a25f49c5c070128b564f90d9b941a2").is_err());
    Ok(())
}

#[test]
fn creative_language_accepts_bcp47_syntax() {
    for language in ["en", "zh-CN", "zh-Hant-TW", "de-CH-1901", "en-x-private"] {
        assert!(
            CreativeDefaults::new("16:9", "1080p", 24, language).is_ok(),
            "rejected {language}"
        );
    }
    for language in ["zh_CN", "en-", "-en", "en--US", "en-US-x"] {
        assert!(
            CreativeDefaults::new("16:9", "1080p", 24, language).is_err(),
            "accepted {language}"
        );
    }
}

#[test]
fn update_replaces_only_the_edited_value() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?.replacen(
        "name = \"客栈\"",
        "name   =   '客栈'   # keep this note",
        1,
    );
    let updated = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Name,
            ManifestValue::Text("新客栈".to_owned()),
        )],
    )?;
    assert_eq!(
        updated.source(),
        source.replacen(
            "name   =   '客栈'   # keep this note",
            "name   =   \"新客栈\"   # keep this note",
            1
        )
    );
    assert_eq!(updated.manifest().name(), "新客栈");
    Ok(())
}

#[test]
fn update_inserts_and_removes_optional_fields() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let updated = update_manifest(
        &source,
        "revision-1",
        &[
            ManifestEdit::new(
                ManifestField::Description,
                ManifestValue::Text("新描述".to_owned()),
            ),
            ManifestEdit::new(
                ManifestField::Aliases,
                ManifestValue::List(vec!["New Inn".to_owned(), "旅店".to_owned()]),
            ),
        ],
    )?;
    assert_eq!(updated.manifest().description(), Some("新描述"));
    assert_eq!(updated.manifest().aliases(), ["New Inn", "旅店"]);
    assert!(
        updated
            .source()
            .contains("aliases = [\"New Inn\", \"旅店\"]")
    );
    assert!(updated.source().contains("description = \"新描述\""));

    let removed = update_manifest(
        updated.source(),
        "revision-1",
        &[
            ManifestEdit::new(ManifestField::Description, ManifestValue::Unset),
            ManifestEdit::new(ManifestField::Aliases, ManifestValue::List(Vec::new())),
            ManifestEdit::new(ManifestField::Cover, ManifestValue::Unset),
        ],
    )?;
    assert_eq!(removed.manifest().description(), None);
    assert!(removed.manifest().aliases().is_empty());
    assert_eq!(removed.manifest().cover(), None);
    assert!(!removed.source().contains("description ="));
    assert!(!removed.source().contains("aliases ="));
    assert!(!removed.source().contains("cover ="));
    Ok(())
}

#[test]
fn update_sets_and_removes_model_pairs() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let without_audio = update_manifest(
        &source,
        "revision-1",
        &[
            ManifestEdit::new(
                ManifestField::Provider(ModelTask::Audio),
                ManifestValue::Unset,
            ),
            ManifestEdit::new(ManifestField::Model(ModelTask::Audio), ManifestValue::Unset),
        ],
    )?;
    assert!(
        without_audio
            .manifest()
            .model_defaults()
            .get(ModelTask::Audio)
            .is_none()
    );

    let image_only = update_manifest(
        "schema_version = 3\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\n\n[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"\n",
        "revision-1",
        &[
            ManifestEdit::new(
                ManifestField::Provider(ModelTask::Image),
                ManifestValue::Text("studio".to_owned()),
            ),
            ManifestEdit::new(
                ManifestField::Model(ModelTask::Image),
                ManifestValue::Text("poster-preview".to_owned()),
            ),
        ],
    )?;
    assert_eq!(
        image_only
            .manifest()
            .model_defaults()
            .get(ModelTask::Image)
            .map(|selection| (selection.provider(), selection.model())),
        Some(("studio", "poster-preview"))
    );
    assert_eq!(
        image_only.source(),
        "schema_version = 3\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\n\n[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"\n\n[model_defaults]\nimage_provider = \"studio\"\nimage_model = \"poster-preview\"\n"
    );
    assert!(parse_manifest(image_only.source(), "revision-1").is_valid());
    Ok(())
}

#[test]
fn update_can_fix_an_invalid_field() -> Result<(), Box<dyn Error>> {
    let source = apply_change(&fixture("valid.toml")?, "fps = 24", "fps = 0");
    let updated = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Fps,
            ManifestValue::Integer(30),
        )],
    )?;
    assert_eq!(updated.manifest().creative_defaults().fps(), 30);
    assert!(updated.source().contains("fps = 30"));
    Ok(())
}

#[test]
fn update_can_insert_a_missing_required_field() -> Result<(), Box<dyn Error>> {
    let source = apply_change(&fixture("valid.toml")?, "name = \"客栈\"", "");
    let updated = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Name,
            ManifestValue::Text("客栈".to_owned()),
        )],
    )?;
    assert_eq!(updated.manifest().name(), "客栈");
    assert!(parse_manifest(updated.source(), "revision-1").is_valid());
    Ok(())
}

#[test]
fn empty_alias_list_is_valid() -> Result<(), Box<dyn Error>> {
    let source = apply_change(
        &fixture("valid.toml")?,
        "aliases = [\"The Inn\"]",
        "aliases = []",
    );
    let parsed = parse_manifest(&source, "revision-1");
    assert!(parsed.diagnostics().is_empty());
    assert!(
        parsed
            .value()
            .is_some_and(|manifest| manifest.aliases().is_empty())
    );
    Ok(())
}

#[test]
fn update_of_a_missing_optional_table_preserves_the_source() -> Result<(), Box<dyn Error>> {
    let source = "schema_version = 3\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\n\n[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"\n";
    let updated = update_manifest(
        source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Provider(ModelTask::Video),
            ManifestValue::Unset,
        )],
    )?;
    assert_eq!(updated.source(), source);
    Ok(())
}

#[test]
fn update_rejects_an_incomplete_model_pair() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let error = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Model(ModelTask::Video),
            ManifestValue::Unset,
        )],
    )
    .err()
    .ok_or("update was accepted")?;
    let ManifestUpdateError::ResultInvalid(diagnostics) = &error else {
        return Err(format!("unexpected update error: {error}").into());
    };
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::MODEL_PAIR
            && diagnostic.field() == Some("model_defaults.video_provider")
    }));
    Ok(())
}

#[test]
fn update_rejects_invalid_edits_and_invalid_sources() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let error = update_manifest(
        &source,
        "revision-1",
        &[
            ManifestEdit::new(ManifestField::Fps, ManifestValue::Integer(0)),
            ManifestEdit::new(
                ManifestField::Cover,
                ManifestValue::Text("cover.png".to_owned()),
            ),
        ],
    )
    .err()
    .ok_or("update was accepted")?;
    let ManifestUpdateError::EditInvalid(diagnostics) = &error else {
        return Err(format!("unexpected update error: {error}").into());
    };
    assert_eq!(diagnostics.len(), 2);

    let error = update_manifest(
        &source,
        "revision-1",
        &[
            ManifestEdit::new(ManifestField::Name, ManifestValue::Text("一".to_owned())),
            ManifestEdit::new(ManifestField::Name, ManifestValue::Text("二".to_owned())),
        ],
    )
    .err()
    .ok_or("update was accepted")?;
    let ManifestUpdateError::EditInvalid(diagnostics) = &error else {
        return Err(format!("unexpected update error: {error}").into());
    };
    assert_eq!(diagnostics.len(), 1);

    let invalid_source = apply_change(&source, "fps = 24", "fps = 0");
    let error = update_manifest(
        &invalid_source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Name,
            ManifestValue::Text("新客栈".to_owned()),
        )],
    )
    .err()
    .ok_or("update was accepted")?;
    let ManifestUpdateError::ResultInvalid(diagnostics) = error else {
        return Err(format!("unexpected update error: {error}").into());
    };
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::INVALID_VALUE
            && diagnostic.field() == Some("creative_defaults.fps")
    }));

    let syntax_invalid = apply_change(&source, "name = \"客栈\"", "name =");
    let error = update_manifest(
        &syntax_invalid,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Name,
            ManifestValue::Text("新客栈".to_owned()),
        )],
    )
    .err()
    .ok_or("update was accepted")?;
    let ManifestUpdateError::SourceInvalid(_) = error else {
        return Err(format!("unexpected update error: {error}").into());
    };
    Ok(())
}

#[test]
fn update_preserves_the_bom() -> Result<(), Box<dyn Error>> {
    let source = format!("\u{feff}{}", fixture("valid.toml")?);
    let updated = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Fps,
            ManifestValue::Integer(30),
        )],
    )?;
    assert!(updated.source().starts_with('\u{feff}'));
    assert_eq!(updated.manifest().creative_defaults().fps(), 30);
    Ok(())
}

#[test]
fn empty_manifest_reports_every_required_field() {
    let source = "";
    let parsed = parse_manifest(source, "revision-1");
    assert_eq!(parsed.diagnostics().len(), 6);
    assert_snapshot!(render_diagnostics(source, parsed.diagnostics()), @r#"
    1:1 [manifest.required_field] field=created_at expected=rfc3339-timestamp text=""
    1:1 [manifest.required_field] field=created_with expected=application-version text=""
    1:1 [manifest.required_field] field=creative_defaults expected=creative-defaults-table text=""
    1:1 [manifest.required_field] field=id expected=lowercase-uuid-v7 text=""
    1:1 [manifest.required_field] field=name expected=non-empty-project-name text=""
    1:1 [manifest.required_field] field=schema_version expected=schema_version = 3 text=""
    "#);
}

#[test]
fn leftover_text_model_keys_are_ignored_and_kept_in_the_source() -> Result<(), Box<dyn Error>> {
    let valid = fixture("valid.toml")?;
    let expected = parse_manifest(&valid, "revision-1")
        .value()
        .ok_or("manifest was rejected")?
        .model_defaults()
        .clone();
    for leftover in [
        "text_provider = \"studio\"\ntext_model = \"script-preview\"\n",
        "text_model = \"script-preview\"\n",
        "text_provider = 7\ntext_model = \"  \"\n",
    ] {
        let source = apply_change(
            &valid,
            "[model_defaults]\n",
            &format!("[model_defaults]\n{leftover}"),
        );
        let parsed = parse_manifest(&source, "revision-1");
        assert!(parsed.diagnostics().is_empty(), "{leftover}");
        let manifest = parsed.value().ok_or("manifest was rejected")?;
        assert_eq!(manifest.model_defaults(), &expected);

        let updated = update_manifest(
            &source,
            "revision-1",
            &[ManifestEdit::new(
                ManifestField::Fps,
                ManifestValue::Integer(30),
            )],
        )?;
        assert_eq!(updated.source(), source.replacen("fps = 24", "fps = 30", 1));
    }
    Ok(())
}

#[test]
fn inline_table_updates_preserve_the_rest_of_the_document() -> Result<(), Box<dyn Error>> {
    let source = "schema_version = 3\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\ncreative_defaults = { aspect_ratio = \"16:9\", resolution = \"1080p\", fps = 24, language = \"zh-CN\" } # inline note\nmodel_defaults = { image_provider = \"studio\", image_model = \"poster-preview\" }\n";
    let updated = update_manifest(
        source,
        "revision-1",
        &[
            ManifestEdit::new(ManifestField::Fps, ManifestValue::Integer(30)),
            ManifestEdit::new(
                ManifestField::Model(ModelTask::Image),
                ManifestValue::Text("poster-final".to_owned()),
            ),
        ],
    )?;
    assert_eq!(
        updated.source(),
        "schema_version = 3\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\ncreative_defaults = { aspect_ratio = \"16:9\", resolution = \"1080p\", fps = 30, language = \"zh-CN\" } # inline note\nmodel_defaults = { image_provider = \"studio\", image_model = \"poster-final\" }\n"
    );
    assert_eq!(updated.manifest().creative_defaults().fps(), 30);
    Ok(())
}

#[test]
fn diagnostics_are_collected_together() -> Result<(), Box<dyn Error>> {
    let source = apply_change(
        &apply_change(
            &fixture("valid.toml")?,
            "aspect_ratio = \"16:9\"",
            "aspect_ratio = \"16\"",
        ),
        "fps = 24",
        "endpoint = \"local\"",
    );
    let parsed = parse_manifest(&source, "revision-1");
    assert_eq!(parsed.diagnostics().len(), 3);
    assert_snapshot!(render_diagnostics(&source, parsed.diagnostics()), @r#"
    11:16 [manifest.invalid_value] field=creative_defaults.aspect_ratio expected=two-positive-integers-separated-by-colon text="\"16\""
    13:1 [manifest.unknown_key] field=creative_defaults.endpoint expected=known-manifest-key text="endpoint"
    14:19 [manifest.required_field] field=creative_defaults.fps expected=positive-integer text=""
    "#);
    Ok(())
}

#[test]
fn duplicate_nested_keys_report_the_table_path() -> Result<(), Box<dyn Error>> {
    let source = apply_change(&fixture("valid.toml")?, "fps = 24", "fps = 24\nfps = 30");
    let parsed = parse_manifest(&source, "revision-1");
    let diagnostic = parsed
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.expected() == Some("unique-key"))
        .ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.field(), Some("creative_defaults.fps"));
    Ok(())
}

#[test]
fn alias_control_characters_are_rejected() -> Result<(), Box<dyn Error>> {
    let source = apply_change(
        &fixture("valid.toml")?,
        "aliases = [\"The Inn\"]",
        "aliases = [\"a\\tb\"]",
    );
    let parsed = parse_manifest(&source, "revision-1");
    assert!(parsed.diagnostics().iter().any(|diagnostic| {
        diagnostic.code() == DiagnosticCode::INVALID_ALIAS
            && diagnostic.field() == Some("aliases")
            && diagnostic.expected() == Some("single-line-text-without-control-characters")
    }));
    Ok(())
}

#[test]
fn update_without_edits_preserves_the_source() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let updated = update_manifest(&source, "revision-1", &[])?;
    assert_eq!(updated.source(), source);

    let without_final_newline = source.trim_end_matches('\n');
    let updated = update_manifest(without_final_newline, "revision-1", &[])?;
    assert_eq!(updated.source(), without_final_newline);
    Ok(())
}

#[test]
fn update_preserves_crlf_line_endings() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?.replace('\n', "\r\n");
    let updated = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Fps,
            ManifestValue::Integer(30),
        )],
    )?;
    assert_eq!(updated.source(), source.replace("fps = 24", "fps = 30"));
    assert_eq!(updated.manifest().creative_defaults().fps(), 30);
    assert!(parse_manifest(updated.source(), "revision-1").is_valid());
    Ok(())
}

#[test]
fn update_preserves_mixed_line_endings() -> Result<(), Box<dyn Error>> {
    let source =
        fixture("valid.toml")?
            .replace('\n', "\r\n")
            .replacen("fps = 24\r\n", "fps = 24\n", 1);
    let updated = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Fps,
            ManifestValue::Integer(30),
        )],
    )?;
    assert_eq!(updated.source(), source.replace("fps = 24\n", "fps = 30\n"));

    let source = fixture("valid.toml")?.replacen("fps = 24\n", "fps = 24\r\n", 1);
    let updated = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Fps,
            ManifestValue::Integer(30),
        )],
    )?;
    assert_eq!(
        updated.source(),
        source.replace("fps = 24\r\n", "fps = 30\r\n")
    );
    Ok(())
}

#[test]
fn update_inserts_a_table_after_a_source_without_a_final_newline() -> Result<(), Box<dyn Error>> {
    let source = "schema_version = 3\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\n\n[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"";
    let updated = update_manifest(
        source,
        "revision-1",
        &[
            ManifestEdit::new(
                ManifestField::Provider(ModelTask::Image),
                ManifestValue::Text("studio".to_owned()),
            ),
            ManifestEdit::new(
                ManifestField::Model(ModelTask::Image),
                ManifestValue::Text("poster-preview".to_owned()),
            ),
        ],
    )?;
    assert_eq!(
        updated.source(),
        format!(
            "{source}\n\n[model_defaults]\nimage_provider = \"studio\"\nimage_model = \"poster-preview\""
        )
    );
    assert!(parse_manifest(updated.source(), "revision-1").is_valid());
    Ok(())
}

#[test]
fn update_preserves_a_source_without_a_final_newline() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let source = source.trim_end_matches('\n');
    let updated = update_manifest(
        source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Fps,
            ManifestValue::Integer(30),
        )],
    )?;
    assert_eq!(updated.source(), source.replace("fps = 24", "fps = 30"));
    Ok(())
}

#[test]
fn update_removing_the_final_lines_keeps_the_previous_line_ending() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let source = source.trim_end_matches('\n');
    let expected = source.replace(
        "audio_provider = \"studio\"\naudio_model = \"voice-preview\"",
        "",
    );
    let updated = update_manifest(
        source,
        "revision-1",
        &[
            ManifestEdit::new(
                ManifestField::Provider(ModelTask::Audio),
                ManifestValue::Unset,
            ),
            ManifestEdit::new(ManifestField::Model(ModelTask::Audio), ManifestValue::Unset),
        ],
    )?;
    assert_eq!(updated.source(), expected);
    Ok(())
}

#[test]
fn update_reports_a_located_error_for_a_malformed_table() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?.replace(
        "[creative_defaults]\naspect_ratio",
        "creative_defaults = 7\naspect_ratio",
    );
    let error = update_manifest(
        &source,
        "revision-1",
        &[ManifestEdit::new(
            ManifestField::Fps,
            ManifestValue::Integer(30),
        )],
    )
    .err()
    .ok_or("update was accepted")?;
    let ManifestUpdateError::EditInvalid(diagnostics) = &error else {
        return Err(format!("unexpected update error: {error}").into());
    };
    let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.code(), DiagnosticCode::INVALID_VALUE);
    assert_eq!(diagnostic.field(), Some("creative_defaults.fps"));
    assert_eq!(diagnostic.expected(), Some("editable-table"));
    assert_eq!(source.get(diagnostic.range().clone()), Some("7"));
    Ok(())
}

#[test]
fn stable_manifest_error_codes_are_exposed() {
    assert_eq!(
        DiagnosticCode::INVALID_MANIFEST.as_str(),
        "invalid_manifest"
    );
    assert_eq!(
        DiagnosticCode::READ_ONLY_FIELD.as_str(),
        "manifest.read_only_field"
    );
    assert_eq!(
        DiagnosticCode::IDENTITY_CHANGED.as_str(),
        "manifest.identity_changed"
    );
}

#[test]
fn agent_writes_reject_changed_app_owned_fields() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let cases = [
        (
            "schema_version = 3",
            "schema_version = 4",
            "schema_version",
            "4",
        ),
        (
            "id = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"",
            "id = \"01a25f49-c5c0-7012-8b56-4f90d9b941a3\"",
            "id",
            "01a25f49-c5c0-7012-8b56-4f90d9b941a3",
        ),
        (
            "created_at = \"2026-12-10T09:30:00Z\"",
            "created_at = \"2026-12-11T09:30:00Z\"",
            "created_at",
            "2026-12-11T09:30:00Z",
        ),
        (
            "created_with = \"0.1.0\"",
            "created_with = \"0.2.0\"",
            "created_with",
            "0.2.0",
        ),
    ];
    for (before_text, after_text, field, value) in cases {
        let after = source.replacen(before_text, after_text, 1);
        let diagnostics = check_manifest_agent_write(&source, &after, "revision-1")
            .err()
            .ok_or_else(|| format!("the write to {field} was accepted"))?;
        let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
        assert_eq!(diagnostic.code(), DiagnosticCode::READ_ONLY_FIELD);
        assert_eq!(diagnostic.field(), Some(field));
        assert!(diagnostic.range().end > diagnostic.range().start);
        let text = after.get(diagnostic.range().clone()).unwrap_or_default();
        assert!(
            text.contains(value),
            "span {text:?} does not contain {value:?}"
        );
    }
    Ok(())
}

#[test]
fn agent_writes_reject_removed_app_owned_fields() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let cases = [
        ("schema_version = 3\n", "schema_version"),
        ("id = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\n", "id"),
        ("created_at = \"2026-12-10T09:30:00Z\"\n", "created_at"),
        ("created_with = \"0.1.0\"\n", "created_with"),
    ];
    for (line, field) in cases {
        let after = source.replacen(line, "", 1);
        let diagnostics = check_manifest_agent_write(&source, &after, "revision-1")
            .err()
            .ok_or_else(|| format!("removing {field} was accepted"))?;
        let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
        assert_eq!(diagnostic.code(), DiagnosticCode::READ_ONLY_FIELD);
        assert_eq!(diagnostic.field(), Some(field));
        assert!(diagnostic.range().is_empty());
    }
    Ok(())
}

#[test]
fn agent_writes_reject_duplicated_app_owned_fields() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let cases = [
        ("schema_version = 3", "schema_version"),
        ("id = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"", "id"),
        ("created_at = \"2026-12-10T09:30:00Z\"", "created_at"),
        ("created_with = \"0.1.0\"", "created_with"),
    ];
    for (line, field) in cases {
        let after = source.replacen(
            "[creative_defaults]\n",
            &format!("{line}\n[creative_defaults]\n"),
            1,
        );
        let diagnostics = check_manifest_agent_write(&source, &after, "revision-1")
            .err()
            .ok_or_else(|| format!("duplicating {field} was accepted"))?;
        let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
        assert_eq!(diagnostic.code(), DiagnosticCode::READ_ONLY_FIELD);
        assert_eq!(diagnostic.field(), Some(field));
        assert!(diagnostic.range().end > diagnostic.range().start);
    }
    Ok(())
}

#[test]
fn agent_writes_reject_nested_shadowed_app_owned_fields() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    for (field, line) in [
        ("schema_version", "schema_version = 3\n"),
        ("id", "id = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\n"),
        ("created_at", "created_at = \"2026-12-10T09:30:00Z\"\n"),
        ("created_with", "created_with = \"0.1.0\"\n"),
    ] {
        let after = source.replacen(
            "[creative_defaults]\n",
            &format!("[creative_defaults]\n{line}"),
            1,
        );
        let diagnostics = check_manifest_agent_write(&source, &after, "revision-1")
            .err()
            .ok_or_else(|| format!("nested {field} was accepted"))?;
        let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
        assert_eq!(diagnostic.code(), DiagnosticCode::READ_ONLY_FIELD);
        assert_eq!(
            diagnostic.field(),
            Some(format!("creative_defaults.{field}").as_str())
        );
        let text = after.get(diagnostic.range().clone()).unwrap_or_default();
        assert_eq!(text, field);
    }
    Ok(())
}

#[test]
fn agent_writes_accept_invalid_editable_changes_with_manifest_diagnostics()
-> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let after = source
        .replacen(
            "created_with = \"0.1.0\"\n",
            "created_with = \"0.1.0\"\nmood = \"rain\"\n",
            1,
        )
        .replacen("fps = 24", "fps = 0", 1)
        .replacen("image_model = \"poster-preview\"\n", "", 1);
    check_manifest_agent_write(&source, &after, "revision-1")
        .map_err(|diagnostics| format!("unexpected diagnostics: {diagnostics:?}"))?;
    let parsed = parse_manifest(&after, "revision-1");
    let codes = parsed
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.code())
        .collect::<Vec<_>>();
    assert!(codes.contains(&DiagnosticCode::UNKNOWN_KEY));
    assert!(codes.contains(&DiagnosticCode::INVALID_VALUE));
    assert!(codes.contains(&DiagnosticCode::MODEL_PAIR));
    Ok(())
}

#[test]
fn agent_writes_compare_created_at_by_instant() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let after = source.replacen("2026-12-10T09:30:00Z", "2026-12-10T10:30:00+01:00", 1);
    check_manifest_agent_write(&source, &after, "revision-1")
        .map_err(|diagnostics| format!("unexpected diagnostics: {diagnostics:?}"))?;
    Ok(())
}

#[test]
fn agent_writes_fail_closed_when_protected_values_cannot_be_established()
-> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let after = source.replacen("name = \"客栈\"", "name = \"客栈", 1);
    let diagnostics = check_manifest_agent_write(&source, &after, "revision-1")
        .err()
        .ok_or("the unparseable write was accepted")?;
    let first = diagnostics.first().ok_or("missing syntax diagnostic")?;
    assert_eq!(first.code(), DiagnosticCode::INVALID_MANIFEST);
    let second = diagnostics
        .get(1)
        .ok_or("missing verification diagnostic")?;
    assert_eq!(second.code(), DiagnosticCode::READ_ONLY_FIELD);
    assert_eq!(
        second.expected(),
        Some("protected-values-cannot-be-established")
    );
    Ok(())
}

#[test]
fn agent_writes_keep_original_offsets_in_bom_and_crlf_manifests() -> Result<(), Box<dyn Error>> {
    let source = format!("\u{feff}{}", fixture("valid.toml")?.replace('\n', "\r\n"));
    check_manifest_agent_write(&source, &source, "revision-1")
        .map_err(|diagnostics| format!("unchanged manifest rejected: {diagnostics:?}"))?;
    let editable = source
        .replacen("name = \"客栈\"", "name = \"客栈二\"", 1)
        .replacen("fps = 24", "fps = 0", 1);
    check_manifest_agent_write(&source, &editable, "revision-1")
        .map_err(|diagnostics| format!("editable changes rejected: {diagnostics:?}"))?;

    let changed = source.replacen(
        "created_at = \"2026-12-10T09:30:00Z\"",
        "created_at = \"2026-12-11T09:30:00Z\"",
        1,
    );
    let diagnostics = check_manifest_agent_write(&source, &changed, "revision-1")
        .err()
        .ok_or("the changed timestamp was accepted")?;
    let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.code(), DiagnosticCode::READ_ONLY_FIELD);
    assert_eq!(diagnostic.field(), Some("created_at"));
    assert_eq!(
        changed.get(diagnostic.range().clone()),
        Some("\"2026-12-11T09:30:00Z\"")
    );

    let removed = source.replacen("created_with = \"0.1.0\"\r\n", "", 1);
    let diagnostics = check_manifest_agent_write(&source, &removed, "revision-1")
        .err()
        .ok_or("the removed field was accepted")?;
    let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.field(), Some("created_with"));
    assert!(diagnostic.range().is_empty());

    let nested = source.replacen(
        "[creative_defaults]\r\n",
        "[creative_defaults]\r\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\r\n",
        1,
    );
    let diagnostics = check_manifest_agent_write(&source, &nested, "revision-1")
        .err()
        .ok_or("the nested field was accepted")?;
    let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.code(), DiagnosticCode::READ_ONLY_FIELD);
    assert_eq!(diagnostic.field(), Some("creative_defaults.id"));
    assert_eq!(nested.get(diagnostic.range().clone()), Some("id"));

    let duplicate = source.replacen(
        "[creative_defaults]\r\n",
        "[creative_defaults]\r\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\r\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a3\"\r\n",
        1,
    );
    let diagnostics = check_manifest_agent_write(&source, &duplicate, "revision-1")
        .err()
        .ok_or("the duplicated nested field was accepted")?;
    let diagnostic = diagnostics.first().ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.code(), DiagnosticCode::READ_ONLY_FIELD);
    assert_eq!(diagnostic.field(), Some("creative_defaults.id"));
    Ok(())
}
