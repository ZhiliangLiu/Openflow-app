use std::error::Error;
use std::fs::read_to_string;
use std::path::Path;

use insta::assert_snapshot;
use project_model::{
    CreativeDefaults, MANIFEST_SCHEMA_VERSION, ManifestDiagnostic, ManifestDiagnosticCode,
    ManifestDraft, ManifestEdit, ManifestField, ManifestParse, ManifestUpdateError, ManifestValue,
    ModelDefaults, ModelTask, ProjectId, ProjectManifest, parse_manifest, update_manifest,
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

fn render_diagnostics(source: &str, diagnostics: &[ManifestDiagnostic]) -> String {
    diagnostics
        .iter()
        .map(|diagnostic| {
            let (line, column) = diagnostic.line_and_column(source);
            format!(
                "{line}:{column} [{}] {}: {}\n",
                diagnostic.code().as_str(),
                diagnostic.path(),
                diagnostic.message()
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

fn parse_change(before: &str, after: &str) -> Result<(String, ManifestParse), Box<dyn Error>> {
    let source = apply_change(&fixture("valid.toml")?, before, after);
    let parsed = parse_manifest(&source);
    Ok((source, parsed))
}

#[test]
fn valid_manifest_parses_without_diagnostics() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let parsed = parse_manifest(&source);
    assert!(parsed.diagnostics().is_empty());
    let manifest = parsed.manifest().ok_or("manifest was rejected")?;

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
    let parsed = parse_manifest(&source);
    let manifest = parsed.manifest().ok_or("manifest was rejected")?;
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
                diagnostic.code().as_str() == case.diagnostic && diagnostic.path() == case.field
            }),
            "case {} did not report {} at {}",
            case.id,
            case.diagnostic,
            case.field
        );
        report.push_str(&format!("## {}\n", case.id));
        report.push_str(&render_diagnostics(&source, parsed.diagnostics()));
    }

    assert_snapshot!(report, @"
    ## unknown_key
    6:1 [manifest.unknown_key] endpoint: unknown key `endpoint`; remove it or move the setting out of the manifest
    ## unsupported_version
    1:18 [manifest.unsupported_version] schema_version: schema_version 999 is not supported; this version of Openflow reads schema_version 2
    ## missing_identity
    9:1 [manifest.required_field] id: missing required key `id`; add the project UUID v7
    ## invalid_identity
    2:6 [manifest.invalid_value] id: id must be a lowercase hyphenated UUID v7
    ## invalid_created_at
    7:14 [manifest.invalid_value] created_at: created_at must be an RFC 3339 timestamp such as 2026-12-10T09:30:00Z
    ## cover_out_of_bounds
    6:9 [manifest.invalid_value] cover: cover must not contain empty, current or parent directory segments
    ## invalid_fps
    13:7 [manifest.invalid_value] creative_defaults.fps: creative_defaults.fps must be a positive integer
    ## orphan_model
    21:1 [manifest.model_pair] model_defaults.video_model: `model_defaults.video_model` requires `model_defaults.video_provider` in the same table; add the missing key or remove the pair
    ## local_state_in_manifest
    5:1 [manifest.unknown_key] last_open_canvas: unknown key `last_open_canvas`; remove it or move the setting out of the manifest
    ## duplicate_alias
    4:23 [identity.invalid_alias] aliases: alias at index 1 repeats the alias at index 0 after Unicode normalization and case folding
    ");
    Ok(())
}

#[test]
fn schema_rules_report_expected_diagnostics() -> Result<(), Box<dyn Error>> {
    let cases: [(&str, &str, &str, ManifestDiagnosticCode, &str); 44] = [
        (
            "duplicate_key",
            "name = \"客栈\"",
            "name = \"客栈\"\nname = \"客栈\"",
            ManifestDiagnosticCode::InvalidValue,
            "name",
        ),
        (
            "missing_version",
            "schema_version = 2",
            "",
            ManifestDiagnosticCode::RequiredField,
            "schema_version",
        ),
        (
            "wrong_version_type",
            "schema_version = 2",
            "schema_version = \"2\"",
            ManifestDiagnosticCode::InvalidValue,
            "schema_version",
        ),
        (
            "missing_name",
            "name = \"客栈\"",
            "",
            ManifestDiagnosticCode::RequiredField,
            "name",
        ),
        (
            "empty_name",
            "name = \"客栈\"",
            "name = \"  \"",
            ManifestDiagnosticCode::InvalidValue,
            "name",
        ),
        (
            "name_control_character",
            "name = \"客栈\"",
            "name = \"客\\n栈\"",
            ManifestDiagnosticCode::InvalidValue,
            "name",
        ),
        (
            "missing_created_at",
            "created_at = \"2026-12-10T09:30:00Z\"",
            "",
            ManifestDiagnosticCode::RequiredField,
            "created_at",
        ),
        (
            "missing_created_with",
            "created_with = \"0.1.0\"",
            "",
            ManifestDiagnosticCode::RequiredField,
            "created_with",
        ),
        (
            "empty_created_with",
            "created_with = \"0.1.0\"",
            "created_with = \"\"",
            ManifestDiagnosticCode::InvalidValue,
            "created_with",
        ),
        (
            "aliases_wrong_type",
            "aliases = [\"The Inn\"]",
            "aliases = \"The Inn\"",
            ManifestDiagnosticCode::InvalidValue,
            "aliases",
        ),
        (
            "alias_value_wrong_type",
            "aliases = [\"The Inn\"]",
            "aliases = [7]",
            ManifestDiagnosticCode::InvalidValue,
            "aliases",
        ),
        (
            "alias_empty",
            "aliases = [\"The Inn\"]",
            "aliases = [\"\"]",
            ManifestDiagnosticCode::InvalidAlias,
            "aliases",
        ),
        (
            "alias_too_long",
            "aliases = [\"The Inn\"]",
            "aliases = [\"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcd\"]",
            ManifestDiagnosticCode::InvalidAlias,
            "aliases",
        ),
        (
            "too_many_aliases",
            "aliases = [\"The Inn\"]",
            "aliases = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\", \"g\", \"h\", \"i\"]",
            ManifestDiagnosticCode::InvalidAlias,
            "aliases",
        ),
        (
            "duplicate_alias_nfc",
            "aliases = [\"The Inn\"]",
            "aliases = [\"Café\", \"Cafe\u{301}\"]",
            ManifestDiagnosticCode::InvalidAlias,
            "aliases",
        ),
        (
            "description_wrong_type",
            "description = \"一段发生在雨夜客栈的故事。\"",
            "description = 7",
            ManifestDiagnosticCode::InvalidValue,
            "description",
        ),
        (
            "cover_wrong_type",
            "cover = \"media/imports/cover.png\"",
            "cover = 7",
            ManifestDiagnosticCode::InvalidValue,
            "cover",
        ),
        (
            "cover_absolute",
            "cover = \"media/imports/cover.png\"",
            "cover = \"/media/imports/cover.png\"",
            ManifestDiagnosticCode::InvalidValue,
            "cover",
        ),
        (
            "cover_missing_prefix",
            "cover = \"media/imports/cover.png\"",
            "cover = \"cover.png\"",
            ManifestDiagnosticCode::InvalidValue,
            "cover",
        ),
        (
            "cover_not_an_image",
            "cover = \"media/imports/cover.png\"",
            "cover = \"media/imports/cover.txt\"",
            ManifestDiagnosticCode::InvalidValue,
            "cover",
        ),
        (
            "cover_backslash",
            "cover = \"media/imports/cover.png\"",
            "cover = \"media\\\\imports\\\\cover.png\"",
            ManifestDiagnosticCode::InvalidValue,
            "cover",
        ),
        (
            "created_at_wrong_type",
            "created_at = \"2026-12-10T09:30:00Z\"",
            "created_at = 7",
            ManifestDiagnosticCode::InvalidValue,
            "created_at",
        ),
        (
            "created_at_out_of_range",
            "created_at = \"2026-12-10T09:30:00Z\"",
            "created_at = \"2026-13-10T09:30:00Z\"",
            ManifestDiagnosticCode::InvalidValue,
            "created_at",
        ),
        (
            "creative_defaults_wrong_type",
            "[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"",
            "creative_defaults = 7",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults",
        ),
        (
            "missing_creative_defaults",
            "[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"\n\n",
            "",
            ManifestDiagnosticCode::RequiredField,
            "creative_defaults",
        ),
        (
            "missing_aspect_ratio",
            "aspect_ratio = \"16:9\"",
            "",
            ManifestDiagnosticCode::RequiredField,
            "creative_defaults.aspect_ratio",
        ),
        (
            "missing_resolution",
            "resolution = \"1080p\"",
            "",
            ManifestDiagnosticCode::RequiredField,
            "creative_defaults.resolution",
        ),
        (
            "missing_fps",
            "fps = 24",
            "",
            ManifestDiagnosticCode::RequiredField,
            "creative_defaults.fps",
        ),
        (
            "missing_language",
            "language = \"zh-CN\"",
            "",
            ManifestDiagnosticCode::RequiredField,
            "creative_defaults.language",
        ),
        (
            "fps_wrong_type",
            "fps = 24",
            "fps = \"24\"",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.fps",
        ),
        (
            "aspect_ratio_single_number",
            "aspect_ratio = \"16:9\"",
            "aspect_ratio = \"16\"",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.aspect_ratio",
        ),
        (
            "aspect_ratio_zero",
            "aspect_ratio = \"16:9\"",
            "aspect_ratio = \"0:9\"",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.aspect_ratio",
        ),
        (
            "aspect_ratio_extra_part",
            "aspect_ratio = \"16:9\"",
            "aspect_ratio = \"16:9:2\"",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.aspect_ratio",
        ),
        (
            "resolution_without_suffix",
            "resolution = \"1080p\"",
            "resolution = \"1080\"",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.resolution",
        ),
        (
            "resolution_zero",
            "resolution = \"1080p\"",
            "resolution = \"0p\"",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.resolution",
        ),
        (
            "resolution_uppercase_suffix",
            "resolution = \"1080p\"",
            "resolution = \"1080P\"",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.resolution",
        ),
        (
            "language_underscore",
            "language = \"zh-CN\"",
            "language = \"zh_CN\"",
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.language",
        ),
        (
            "unknown_creative_key",
            "fps = 24",
            "fps = 24\nsize = \"large\"",
            ManifestDiagnosticCode::UnknownKey,
            "creative_defaults.size",
        ),
        (
            "model_defaults_wrong_type",
            "video_provider = \"studio\"",
            "video_provider = 7",
            ManifestDiagnosticCode::InvalidValue,
            "model_defaults.video_provider",
        ),
        (
            "unknown_model_key",
            "video_provider = \"studio\"",
            "video_provider = \"studio\"\nvideo_endpoint = \"local\"",
            ManifestDiagnosticCode::UnknownKey,
            "model_defaults.video_endpoint",
        ),
        (
            "missing_model_provider",
            "text_provider = \"studio\"",
            "",
            ManifestDiagnosticCode::ModelPair,
            "model_defaults.text_model",
        ),
        (
            "empty_model_provider",
            "text_provider = \"studio\"",
            "text_provider = \"  \"",
            ManifestDiagnosticCode::InvalidValue,
            "model_defaults.text_provider",
        ),
        (
            "unsupported_version_one",
            "schema_version = 2",
            "schema_version = 1",
            ManifestDiagnosticCode::UnsupportedVersion,
            "schema_version",
        ),
        (
            "unknown_table",
            "audio_model = \"voice-preview\"",
            "audio_model = \"voice-preview\"\n\n[settings]\ntheme = \"dark\"",
            ManifestDiagnosticCode::UnknownKey,
            "settings",
        ),
    ];

    let valid = fixture("valid.toml")?;
    let mut report = String::new();
    for (id, before, after, code, path) in cases {
        let source = apply_change(&valid, before, after);
        let parsed = parse_manifest(&source);
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.code() == code && diagnostic.path() == path),
            "case {id} did not report {} at {path}",
            code.as_str()
        );
        report.push_str(&format!("## {id}\n"));
        report.push_str(&render_diagnostics(&source, parsed.diagnostics()));
    }

    assert_snapshot!(report, @"
    ## duplicate_key
    4:1 [manifest.invalid_value] name: the manifest defines `name` more than once; keep exactly one definition of each key
    ## missing_version
    9:1 [manifest.required_field] schema_version: missing required key `schema_version`; add `schema_version = 2`
    ## wrong_version_type
    1:18 [manifest.invalid_value] schema_version: schema_version must be the integer 2
    ## missing_name
    9:1 [manifest.required_field] name: missing required key `name`; add a non-empty project name
    ## empty_name
    3:8 [manifest.invalid_value] name: project name must not be empty
    ## name_control_character
    3:8 [manifest.invalid_value] name: project name must not contain control characters
    ## missing_created_at
    9:1 [manifest.required_field] created_at: missing required key `created_at`; add an RFC 3339 timestamp such as `2026-12-10T09:30:00Z`
    ## missing_created_with
    9:1 [manifest.required_field] created_with: missing required key `created_with`; add the application version used to create the project
    ## empty_created_with
    8:16 [manifest.invalid_value] created_with: created_with must not be empty
    ## aliases_wrong_type
    4:11 [manifest.invalid_value] aliases: aliases must be an array of strings
    ## alias_value_wrong_type
    4:12 [manifest.invalid_value] aliases: each alias must be a string
    ## alias_empty
    4:12 [identity.invalid_alias] aliases: alias must not be empty
    ## alias_too_long
    4:12 [identity.invalid_alias] aliases: alias must be at most 64 characters after trimming; it has 66
    ## too_many_aliases
    4:11 [identity.invalid_alias] aliases: aliases accepts at most 8 entries; remove the extra entries
    ## duplicate_alias_nfc
    4:20 [identity.invalid_alias] aliases: alias at index 1 repeats the alias at index 0 after Unicode normalization and case folding
    ## description_wrong_type
    5:15 [manifest.invalid_value] description: `description` must be a string
    ## cover_wrong_type
    6:9 [manifest.invalid_value] cover: `cover` must be a string
    ## cover_absolute
    6:9 [manifest.invalid_value] cover: cover must be a project-relative path under media/imports/ or media/outputs/
    ## cover_missing_prefix
    6:9 [manifest.invalid_value] cover: cover must be under media/imports/ or media/outputs/
    ## cover_not_an_image
    6:9 [manifest.invalid_value] cover: cover must use an image extension such as .png; `.txt` is not supported
    ## cover_backslash
    6:9 [manifest.invalid_value] cover: cover must use forward slashes
    ## created_at_wrong_type
    7:14 [manifest.invalid_value] created_at: `created_at` must be a string
    ## created_at_out_of_range
    7:14 [manifest.invalid_value] created_at: created_at must be an RFC 3339 timestamp such as 2026-12-10T09:30:00Z
    ## creative_defaults_wrong_type
    10:21 [manifest.invalid_value] creative_defaults: creative_defaults must be a table
    ## missing_creative_defaults
    10:1 [manifest.required_field] creative_defaults: missing required table `creative_defaults`; add `[creative_defaults]` with aspect_ratio, resolution, fps and language
    ## missing_aspect_ratio
    13:19 [manifest.required_field] creative_defaults.aspect_ratio: missing required key `creative_defaults.aspect_ratio`; add two positive integers separated by `:`, such as `16:9`
    ## missing_resolution
    13:19 [manifest.required_field] creative_defaults.resolution: missing required key `creative_defaults.resolution`; add a positive integer tier such as `1080p`
    ## missing_fps
    13:19 [manifest.required_field] creative_defaults.fps: missing required key `creative_defaults.fps`; add a positive integer such as `fps = 24`
    ## missing_language
    13:9 [manifest.required_field] creative_defaults.language: missing required key `creative_defaults.language`; add a BCP 47 tag such as `zh-CN`
    ## fps_wrong_type
    13:7 [manifest.invalid_value] creative_defaults.fps: creative_defaults.fps must be a positive integer
    ## aspect_ratio_single_number
    11:16 [manifest.invalid_value] creative_defaults.aspect_ratio: aspect_ratio must be two positive integers separated by `:`, such as 16:9
    ## aspect_ratio_zero
    11:16 [manifest.invalid_value] creative_defaults.aspect_ratio: aspect_ratio must be two positive integers separated by `:`, such as 16:9
    ## aspect_ratio_extra_part
    11:16 [manifest.invalid_value] creative_defaults.aspect_ratio: aspect_ratio must be two positive integers separated by `:`, such as 16:9
    ## resolution_without_suffix
    12:14 [manifest.invalid_value] creative_defaults.resolution: resolution must be a positive integer short-side tier such as 1080p
    ## resolution_zero
    12:14 [manifest.invalid_value] creative_defaults.resolution: resolution must be a positive integer short-side tier such as 1080p
    ## resolution_uppercase_suffix
    12:14 [manifest.invalid_value] creative_defaults.resolution: resolution must be a positive integer short-side tier such as 1080p
    ## language_underscore
    14:12 [manifest.invalid_value] creative_defaults.language: language must be a BCP 47 content language tag such as zh-CN
    ## unknown_creative_key
    14:1 [manifest.unknown_key] creative_defaults.size: unknown key `creative_defaults.size`; remove it or move the setting out of the manifest
    ## model_defaults_wrong_type
    21:18 [manifest.invalid_value] model_defaults.video_provider: `model_defaults.video_provider` must be a string
    ## unknown_model_key
    22:1 [manifest.unknown_key] model_defaults.video_endpoint: unknown key `model_defaults.video_endpoint`; remove it or move the setting out of the manifest
    ## missing_model_provider
    17:1 [manifest.model_pair] model_defaults.text_model: `model_defaults.text_model` requires `model_defaults.text_provider` in the same table; add the missing key or remove the pair
    ## empty_model_provider
    17:17 [manifest.invalid_value] model_defaults.text_provider: model identifiers must not be empty
    ## unsupported_version_one
    1:18 [manifest.unsupported_version] schema_version: schema_version 1 is not supported; this version of Openflow reads schema_version 2
    ## unknown_table
    26:2 [manifest.unknown_key] settings: unknown key `settings`; remove it or move the setting out of the manifest
    ");
    Ok(())
}

#[test]
fn diagnostic_range_covers_the_original_utf8_bytes() -> Result<(), Box<dyn Error>> {
    let source = apply_change(&fixture("valid.toml")?, "fps = 24", "fps = 0");
    let parsed = parse_manifest(&source);
    let diagnostic = parsed
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == ManifestDiagnosticCode::InvalidValue)
        .ok_or("missing diagnostic")?;
    assert_eq!(diagnostic.range(), 320..321);
    assert_eq!(source.get(diagnostic.range()).ok_or("range")?, "0");
    assert_eq!(diagnostic.line_and_column(&source), (13, 7));
    Ok(())
}

#[test]
fn bom_is_accepted_and_diagnostics_use_original_offsets() -> Result<(), Box<dyn Error>> {
    let source = format!("\u{feff}{}", fixture("valid.toml")?);
    let parsed = parse_manifest(&source);
    assert!(parsed.is_valid());

    let invalid = apply_change(&source, "fps = 24", "fps = 0");
    let parsed = parse_manifest(&invalid);
    let diagnostic = parsed
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code() == ManifestDiagnosticCode::InvalidValue)
        .ok_or("missing diagnostic")?;
    assert_eq!(invalid.get(diagnostic.range()).ok_or("range")?, "0");
    assert_eq!(diagnostic.line_and_column(&invalid), (13, 7));
    Ok(())
}

#[test]
fn inline_and_dotted_tables_are_valid() -> Result<(), Box<dyn Error>> {
    let source = r#"schema_version = 2
id = "01a25f49-c5c0-7012-8b56-4f90d9b941a2"
name = "客栈"
created_at = "2026-12-10T09:30:00Z"
created_with = "0.1.0"
creative_defaults = { aspect_ratio = "16:9", resolution = "1080p", fps = 24, language = "zh-CN" }
model_defaults.text_provider = "studio"
model_defaults.text_model = "script-preview"
"#;
    let parsed = parse_manifest(source);
    assert!(parsed.diagnostics().is_empty());
    let manifest = parsed.manifest().ok_or("manifest was rejected")?;
    assert_eq!(manifest.creative_defaults().aspect_ratio(), "16:9");
    assert_eq!(
        manifest
            .model_defaults()
            .get(ModelTask::Text)
            .map(|selection| selection.model()),
        Some("script-preview")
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
    schema_version = 2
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
    assert!(parse_manifest(&manifest.to_toml()).is_valid());
    Ok(())
}

#[test]
fn description_escapes_round_trip() -> Result<(), Box<dyn Error>> {
    let id = ProjectId::parse("01a25f49-c5c0-7012-8b56-4f90d9b941a2")?;
    let draft = ManifestDraft::new("客栈", CreativeDefaults::default())
        .with_description(Some("quote \" backslash \\ newline\nend".to_owned()));
    let manifest = ProjectManifest::create(draft, id, "2026-12-10T09:30:00Z", "0.1.0")?;
    let serialized = manifest.to_toml();
    let parsed = parse_manifest(&serialized);
    assert!(parsed.diagnostics().is_empty());
    assert_eq!(
        parsed
            .manifest()
            .and_then(|manifest| manifest.description()),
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
        "schema_version = 2\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\n\n[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"\n",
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
        "schema_version = 2\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\n\n[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"\n\n[model_defaults]\nimage_provider = \"studio\"\nimage_model = \"poster-preview\"\n"
    );
    assert!(parse_manifest(image_only.source()).is_valid());
    Ok(())
}

#[test]
fn update_can_fix_an_invalid_field() -> Result<(), Box<dyn Error>> {
    let source = apply_change(&fixture("valid.toml")?, "fps = 24", "fps = 0");
    let updated = update_manifest(
        &source,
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
fn update_of_a_missing_optional_table_preserves_the_source() -> Result<(), Box<dyn Error>> {
    let source = "schema_version = 2\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\n\n[creative_defaults]\naspect_ratio = \"16:9\"\nresolution = \"1080p\"\nfps = 24\nlanguage = \"zh-CN\"\n";
    let updated = update_manifest(
        source,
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
        diagnostic.code() == ManifestDiagnosticCode::ModelPair
            && diagnostic.path() == "model_defaults.video_provider"
    }));
    Ok(())
}

#[test]
fn update_rejects_invalid_edits_and_invalid_sources() -> Result<(), Box<dyn Error>> {
    let source = fixture("valid.toml")?;
    let error = update_manifest(
        &source,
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
        diagnostic.code() == ManifestDiagnosticCode::InvalidValue
            && diagnostic.path() == "creative_defaults.fps"
    }));

    let syntax_invalid = apply_change(&source, "name = \"客栈\"", "name =");
    let error = update_manifest(
        &syntax_invalid,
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
    let parsed = parse_manifest(source);
    assert_eq!(parsed.diagnostics().len(), 6);
    assert_snapshot!(render_diagnostics(source, parsed.diagnostics()), @"
    1:1 [manifest.required_field] created_at: missing required key `created_at`; add an RFC 3339 timestamp such as `2026-12-10T09:30:00Z`
    1:1 [manifest.required_field] created_with: missing required key `created_with`; add the application version used to create the project
    1:1 [manifest.required_field] creative_defaults: missing required table `creative_defaults`; add `[creative_defaults]` with aspect_ratio, resolution, fps and language
    1:1 [manifest.required_field] id: missing required key `id`; add the project UUID v7
    1:1 [manifest.required_field] name: missing required key `name`; add a non-empty project name
    1:1 [manifest.required_field] schema_version: missing required key `schema_version`; add `schema_version = 2`
    ");
}

#[test]
fn inline_table_updates_preserve_the_rest_of_the_document() -> Result<(), Box<dyn Error>> {
    let source = "schema_version = 2\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\ncreative_defaults = { aspect_ratio = \"16:9\", resolution = \"1080p\", fps = 24, language = \"zh-CN\" } # inline note\nmodel_defaults = { text_provider = \"studio\", text_model = \"script-preview\" }\n";
    let updated = update_manifest(
        source,
        &[
            ManifestEdit::new(ManifestField::Fps, ManifestValue::Integer(30)),
            ManifestEdit::new(
                ManifestField::Model(ModelTask::Text),
                ManifestValue::Text("script-final".to_owned()),
            ),
        ],
    )?;
    assert_eq!(
        updated.source(),
        "schema_version = 2\nid = \"01a25f49-c5c0-7012-8b56-4f90d9b941a2\"\nname = \"客栈\"\ncreated_at = \"2026-12-10T09:30:00Z\"\ncreated_with = \"0.1.0\"\ncreative_defaults = { aspect_ratio = \"16:9\", resolution = \"1080p\", fps = 30, language = \"zh-CN\" } # inline note\nmodel_defaults = { text_provider = \"studio\", text_model = \"script-final\" }\n"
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
    let parsed = parse_manifest(&source);
    assert_eq!(parsed.diagnostics().len(), 3);
    assert_snapshot!(render_diagnostics(&source, parsed.diagnostics()), @"
    11:16 [manifest.invalid_value] creative_defaults.aspect_ratio: aspect_ratio must be two positive integers separated by `:`, such as 16:9
    13:1 [manifest.unknown_key] creative_defaults.endpoint: unknown key `creative_defaults.endpoint`; remove it or move the setting out of the manifest
    14:19 [manifest.required_field] creative_defaults.fps: missing required key `creative_defaults.fps`; add a positive integer such as `fps = 24`
    ");
    Ok(())
}
