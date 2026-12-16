use std::ops::Range;

use chrono::{DateTime, SecondsFormat, Utc};
use toml_edit::{Array, Document, DocumentMut, Item, Key, Table, TableLike, TomlError, Value};
use uuid::{Uuid, Variant};

use crate::contracts::{
    CreativeDefaults, Diagnostic, DiagnosticCode, MANIFEST_SCHEMA_VERSION, ManifestDraft,
    ManifestEdit, ManifestField, ManifestUpdate, ManifestUpdateError, ManifestValue,
    ManifestValueError, ModelDefaults, ModelSelection, ModelTask, Parsed, ProjectId,
    ProjectManifest, RelatedLocation, Severity,
};
use crate::schema::{
    ALIAS_LIMIT, AliasViolation, MediaSourceViolation, normalize_search_text, validate_alias_list,
    validate_alias_value, validate_media_source,
};

const MAXIMUM_DIFF_CELLS: usize = 1_000_000;

const ROOT_KEYS: [&str; 10] = [
    "schema_version",
    "id",
    "name",
    "aliases",
    "description",
    "cover",
    "created_at",
    "created_with",
    "creative_defaults",
    "model_defaults",
];

const APP_OWNED_FIELDS: [&str; 4] = ["schema_version", "id", "created_at", "created_with"];

const CREATIVE_KEYS: [&str; 4] = ["aspect_ratio", "resolution", "fps", "language"];

const MODEL_KEYS: [&str; 8] = [
    "text_provider",
    "text_model",
    "image_provider",
    "image_model",
    "video_provider",
    "video_model",
    "audio_provider",
    "audio_model",
];

const IMAGE_EXTENSIONS: [&str; 14] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "avif", "heic", "heif", "ico",
    "svg", "exr",
];

pub fn parse_manifest(source: &str, revision: &str) -> Parsed<ProjectManifest> {
    let (body, offset) = split_bom(source);
    match Document::parse(body) {
        Ok(document) => analyze_manifest(&document, body, offset, revision),
        Err(error) => Parsed::invalid(vec![syntax_diagnostic(&error, body, offset, revision)]),
    }
}

pub fn update_manifest(
    source: &str,
    revision: &str,
    edits: &[ManifestEdit],
) -> Result<ManifestUpdate, ManifestUpdateError> {
    let (body, offset) = split_bom(source);
    let span_document = match Document::parse(body) {
        Ok(document) => document,
        Err(error) => {
            return Err(ManifestUpdateError::SourceInvalid(vec![syntax_diagnostic(
                &error, body, offset, revision,
            )]));
        }
    };
    let mut document = match body.parse::<DocumentMut>() {
        Ok(document) => document,
        Err(error) => {
            return Err(ManifestUpdateError::SourceInvalid(vec![syntax_diagnostic(
                &error, body, offset, revision,
            )]));
        }
    };

    let mut edit_diagnostics = Vec::new();
    let mut edited_fields = Vec::new();
    for edit in edits {
        let range = field_value_range(span_document.as_table(), body, offset, edit.field());
        if edited_fields.contains(&edit.field()) {
            edit_diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_VALUE,
                    Severity::Error,
                    range,
                    revision,
                )
                .with_field(edit.field().path())
                .with_expected("edit-each-field-once"),
            );
            continue;
        }
        edited_fields.push(edit.field());
        if let Err(expected) = validate_edit(edit) {
            edit_diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::INVALID_VALUE,
                    Severity::Error,
                    range,
                    revision,
                )
                .with_field(edit.field().path())
                .with_expected(expected),
            );
        }
    }
    if !edit_diagnostics.is_empty() {
        return Err(ManifestUpdateError::EditInvalid(edit_diagnostics));
    }

    {
        let root = document.as_table_mut();
        for edit in edits {
            apply_edit(root, span_document.as_table(), body, offset, edit, revision)?;
        }
    }

    let mut updated = String::new();
    if offset > 0 {
        updated.push('\u{feff}');
    }
    let serialized = document.to_string();
    updated.push_str(&merge_serialized_source(body, &serialized));

    let parsed_update = parse_manifest(&updated, revision);
    if !parsed_update.diagnostics().is_empty() {
        let remapped = remap_diagnostics(
            parsed_update.diagnostics().to_vec(),
            span_document.as_table(),
            body,
            offset,
            edits,
        );
        return Err(ManifestUpdateError::ResultInvalid(remapped));
    }
    match parsed_update.into_parts() {
        (Some(manifest), _) => Ok(ManifestUpdate {
            source: updated,
            manifest,
        }),
        (None, diagnostics) => Err(ManifestUpdateError::ResultInvalid(diagnostics)),
    }
}

pub fn check_manifest_agent_write(
    before: &str,
    after: &str,
    revision: &str,
) -> Result<(), Vec<Diagnostic>> {
    let (before_body, before_offset) = split_bom(before);
    let (after_body, after_offset) = split_bom(after);
    let before_document = match Document::parse(before_body) {
        Ok(document) => document,
        Err(error) => {
            return Err(verification_failure_diagnostics(
                &error,
                before_body,
                before_offset,
                revision,
                "app-owned-fields-verifiable",
            ));
        }
    };
    let before_root = before_document.as_table();
    let before_values = match AppOwnedValues::read(before_root) {
        Ok(values) => values,
        Err(issue) => {
            return Err(vec![app_owned_diagnostic(
                issue.field,
                app_owned_range(before_root, issue.field, before_body, before_offset),
                revision,
                issue.expected,
            )]);
        }
    };
    if before_values.schema_version != MANIFEST_SCHEMA_VERSION.to_string() {
        return Err(vec![app_owned_diagnostic(
            "schema_version",
            app_owned_range(before_root, "schema_version", before_body, before_offset),
            revision,
            "current-schema-version",
        )]);
    }
    let after_document = match Document::parse(after_body) {
        Ok(document) => document,
        Err(error) => {
            if let Some(diagnostic) =
                app_owned_duplicate_diagnostic(&error, after_body, after_offset, revision)
            {
                return Err(vec![diagnostic]);
            }
            return Err(verification_failure_diagnostics(
                &error,
                after_body,
                after_offset,
                revision,
                "protected-values-cannot-be-established",
            ));
        }
    };
    let after_root = after_document.as_table();
    let mut diagnostics = Vec::new();
    collect_nested_app_owned_diagnostics(after_root, after_offset, revision, &mut diagnostics);
    for field in APP_OWNED_FIELDS {
        let Some(before_value) = before_values.get(field) else {
            continue;
        };
        match app_owned_value(after_root, field) {
            Err(issue) => diagnostics.push(app_owned_diagnostic(
                issue.field,
                app_owned_range(after_root, issue.field, after_body, after_offset),
                revision,
                issue.expected,
            )),
            Ok(value) if value != before_value => diagnostics.push(app_owned_diagnostic(
                field,
                app_owned_range(after_root, field, after_body, after_offset),
                revision,
                "app-owned-field-unchanged",
            )),
            Ok(_) => {}
        }
    }
    if diagnostics.is_empty() {
        Ok(())
    } else {
        Err(diagnostics)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AppOwnedValues {
    schema_version: String,
    id: String,
    created_at: String,
    created_with: String,
}

impl AppOwnedValues {
    fn read(table: &dyn TableLike) -> Result<Self, AppOwnedIssue> {
        Ok(Self {
            schema_version: app_owned_value(table, "schema_version")?,
            id: app_owned_value(table, "id")?,
            created_at: app_owned_value(table, "created_at")?,
            created_with: app_owned_value(table, "created_with")?,
        })
    }

    fn get(&self, field: &str) -> Option<&str> {
        match field {
            "schema_version" => Some(&self.schema_version),
            "id" => Some(&self.id),
            "created_at" => Some(&self.created_at),
            "created_with" => Some(&self.created_with),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AppOwnedIssue {
    field: &'static str,
    expected: &'static str,
}

fn app_owned_value(table: &dyn TableLike, field: &'static str) -> Result<String, AppOwnedIssue> {
    let issue = |expected| AppOwnedIssue { field, expected };
    let Some(item) = table.get(field) else {
        return Err(issue("app-owned-field-present"));
    };
    match field {
        "schema_version" => item
            .as_integer()
            .map(|value| value.to_string())
            .ok_or_else(|| issue("integer")),
        "id" => item
            .as_str()
            .and_then(|text| ProjectId::parse(text).ok())
            .map(|id| id.as_str().to_owned())
            .ok_or_else(|| issue("lowercase-uuid-v7")),
        "created_at" => item
            .as_str()
            .and_then(normalized_created_at)
            .ok_or_else(|| issue("rfc3339-timestamp")),
        "created_with" => item
            .as_str()
            .filter(|text| created_with_issue(text).is_none())
            .map(str::to_owned)
            .ok_or_else(|| issue("application-version")),
        _ => Err(issue("known-app-owned-field")),
    }
}

fn app_owned_range(root: &Table, field: &str, body: &str, offset: usize) -> Range<usize> {
    match root.get(field) {
        Some(item) => item_value_range(item, offset),
        None => {
            let point = root_insertion_offset(root, body, offset);
            point..point
        }
    }
}

fn app_owned_diagnostic(
    field: &str,
    range: Range<usize>,
    revision: &str,
    expected: &str,
) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::READ_ONLY_FIELD,
        Severity::Error,
        range,
        revision,
    )
    .with_field(field)
    .with_expected(expected)
}

fn app_owned_duplicate_diagnostic(
    error: &TomlError,
    body: &str,
    offset: usize,
    revision: &str,
) -> Option<Diagnostic> {
    if !error.message().contains("duplicate key") {
        return None;
    }
    let span = error.span()?;
    let text = body.get(span.clone())?;
    let key = text.trim().trim_matches(['"', '\'']);
    if !APP_OWNED_FIELDS.contains(&key) {
        return None;
    }
    let path = syntax_path(body, span.start);
    let field = if path.rsplit('.').next() == Some(key) {
        path
    } else {
        key.to_owned()
    };
    Some(app_owned_diagnostic(
        &field,
        shift(span, offset),
        revision,
        "app-owned-field-defined-once",
    ))
}

fn verification_failure_diagnostics(
    error: &TomlError,
    body: &str,
    offset: usize,
    revision: &str,
    expected: &str,
) -> Vec<Diagnostic> {
    let toml_diagnostic = syntax_diagnostic(error, body, offset, revision);
    let mut verification = Diagnostic::new(
        DiagnosticCode::READ_ONLY_FIELD,
        Severity::Error,
        toml_diagnostic.range().clone(),
        revision,
    )
    .with_expected(expected);
    if let Some(span) = error.span() {
        let path = syntax_path(body, span.start);
        if !path.is_empty() {
            verification = verification.with_field(path);
        }
    }
    vec![toml_diagnostic, verification]
}

fn collect_nested_app_owned_diagnostics(
    root: &Table,
    offset: usize,
    revision: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for (key, item) in root.iter() {
        if let Some(table) = item.as_table_like() {
            collect_nested_app_owned_table(table, key, offset, revision, diagnostics);
        }
    }
}

fn collect_nested_app_owned_table(
    table: &dyn TableLike,
    prefix: &str,
    offset: usize,
    revision: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for (key, item) in table.iter() {
        let path = format!("{prefix}.{key}");
        if APP_OWNED_FIELDS.contains(&key) {
            diagnostics.push(app_owned_diagnostic(
                &path,
                key_range(table, key, offset),
                revision,
                "root-level-app-owned-field",
            ));
            continue;
        }
        if let Some(inner) = item.as_table_like() {
            collect_nested_app_owned_table(inner, &path, offset, revision, diagnostics);
        }
    }
}

impl ProjectId {
    pub fn new() -> Self {
        Self {
            text: Uuid::now_v7().hyphenated().to_string(),
        }
    }

    pub fn parse(text: &str) -> Result<Self, ManifestValueError> {
        let parsed = Uuid::parse_str(text).map_err(|_| value_error("id", "lowercase-uuid-v7"))?;
        let canonical = parsed.hyphenated().to_string();
        if parsed.get_version_num() != 7
            || parsed.get_variant() != Variant::RFC4122
            || canonical != text
        {
            return Err(value_error("id", "lowercase-uuid-v7"));
        }
        Ok(Self {
            text: text.to_owned(),
        })
    }
}

impl Default for ProjectId {
    fn default() -> Self {
        Self::new()
    }
}

impl CreativeDefaults {
    pub fn new(
        aspect_ratio: &str,
        resolution: &str,
        fps: u32,
        language: &str,
    ) -> Result<Self, ManifestValueError> {
        if let Some(expected) = aspect_ratio_issue(aspect_ratio) {
            return Err(value_error("creative_defaults.aspect_ratio", expected));
        }
        if let Some(expected) = resolution_issue(resolution) {
            return Err(value_error("creative_defaults.resolution", expected));
        }
        if fps == 0 {
            return Err(value_error("creative_defaults.fps", "positive-integer"));
        }
        if let Some(expected) = language_issue(language) {
            return Err(value_error("creative_defaults.language", expected));
        }
        Ok(Self {
            aspect_ratio: aspect_ratio.to_owned(),
            resolution: resolution.to_owned(),
            fps,
            language: language.to_owned(),
        })
    }
}

impl ModelDefaults {
    pub fn insert(
        &mut self,
        task: ModelTask,
        provider: &str,
        model: &str,
    ) -> Result<(), ManifestValueError> {
        if let Some(expected) = model_identifier_issue(provider) {
            return Err(value_error(
                format!("model_defaults.{}_provider", task.as_str()),
                expected,
            ));
        }
        if let Some(expected) = model_identifier_issue(model) {
            return Err(value_error(
                format!("model_defaults.{}_model", task.as_str()),
                expected,
            ));
        }
        let selection = ModelSelection {
            provider: provider.to_owned(),
            model: model.to_owned(),
        };
        match task {
            ModelTask::Text => self.text = Some(selection),
            ModelTask::Image => self.image = Some(selection),
            ModelTask::Video => self.video = Some(selection),
            ModelTask::Audio => self.audio = Some(selection),
        }
        Ok(())
    }
}

impl ProjectManifest {
    pub fn create(
        draft: ManifestDraft,
        id: ProjectId,
        created_at: &str,
        created_with: &str,
    ) -> Result<Self, ManifestValueError> {
        if let Some(expected) = name_issue(&draft.name) {
            return Err(value_error("name", expected));
        }
        if let Some(expected) = alias_list_issue(&draft.aliases) {
            return Err(value_error("aliases", expected));
        }
        if let Some(cover) = draft.cover.as_deref()
            && let Some(expected) = cover_issue(cover)
        {
            return Err(value_error("cover", expected));
        }
        if let Some(expected) = created_at_issue(created_at) {
            return Err(value_error("created_at", expected));
        }
        let Some(created_at) = normalized_created_at(created_at) else {
            return Err(value_error("created_at", "rfc3339-timestamp"));
        };
        if let Some(expected) = created_with_issue(created_with) {
            return Err(value_error("created_with", expected));
        }
        Ok(Self {
            schema_version: MANIFEST_SCHEMA_VERSION,
            id,
            name: draft.name,
            aliases: draft.aliases,
            description: draft.description,
            cover: draft.cover,
            created_at,
            created_with: created_with.to_owned(),
            creative_defaults: draft.creative_defaults,
            model_defaults: draft.model_defaults,
        })
    }

    pub fn to_toml(&self) -> String {
        let mut document = DocumentMut::new();
        document["schema_version"] = Item::Value(Value::from(i64::from(self.schema_version)));
        document["id"] = Item::Value(Value::from(self.id.as_str()));
        document["name"] = Item::Value(Value::from(self.name.as_str()));
        if !self.aliases.is_empty() {
            let mut aliases = Array::new();
            for alias in &self.aliases {
                aliases.push(alias.as_str());
            }
            document["aliases"] = Item::Value(Value::from(aliases));
        }
        if let Some(description) = self.description.as_deref() {
            document["description"] = Item::Value(Value::from(description));
        }
        if let Some(cover) = self.cover.as_deref() {
            document["cover"] = Item::Value(Value::from(cover));
        }
        document["created_at"] = Item::Value(Value::from(self.created_at.as_str()));
        document["created_with"] = Item::Value(Value::from(self.created_with.as_str()));

        let mut creative = Table::new();
        creative.decor_mut().set_prefix("\n");
        creative["aspect_ratio"] =
            Item::Value(Value::from(self.creative_defaults.aspect_ratio.as_str()));
        creative["resolution"] =
            Item::Value(Value::from(self.creative_defaults.resolution.as_str()));
        creative["fps"] = Item::Value(Value::from(i64::from(self.creative_defaults.fps)));
        creative["language"] = Item::Value(Value::from(self.creative_defaults.language.as_str()));
        document["creative_defaults"] = Item::Table(creative);

        if !self.model_defaults.is_empty() {
            let mut model = Table::new();
            model.decor_mut().set_prefix("\n");
            if let Some(selection) = self.model_defaults.text.as_ref() {
                model["text_provider"] = Item::Value(Value::from(selection.provider.as_str()));
                model["text_model"] = Item::Value(Value::from(selection.model.as_str()));
            }
            if let Some(selection) = self.model_defaults.image.as_ref() {
                model["image_provider"] = Item::Value(Value::from(selection.provider.as_str()));
                model["image_model"] = Item::Value(Value::from(selection.model.as_str()));
            }
            if let Some(selection) = self.model_defaults.video.as_ref() {
                model["video_provider"] = Item::Value(Value::from(selection.provider.as_str()));
                model["video_model"] = Item::Value(Value::from(selection.model.as_str()));
            }
            if let Some(selection) = self.model_defaults.audio.as_ref() {
                model["audio_provider"] = Item::Value(Value::from(selection.provider.as_str()));
                model["audio_model"] = Item::Value(Value::from(selection.model.as_str()));
            }
            document["model_defaults"] = Item::Table(model);
        }

        document.to_string()
    }
}

struct ManifestAnalysis<'a> {
    revision: &'a str,
    offset: usize,
    diagnostics: Vec<Diagnostic>,
}

impl ManifestAnalysis<'_> {
    fn push(
        &mut self,
        code: DiagnosticCode,
        range: Range<usize>,
        field: Option<&str>,
        expected: Option<&str>,
    ) {
        self.push_with_related(code, range, field, expected, None);
    }

    fn push_with_related(
        &mut self,
        code: DiagnosticCode,
        range: Range<usize>,
        field: Option<&str>,
        expected: Option<&str>,
        related: Option<RelatedLocation>,
    ) {
        let mut diagnostic = Diagnostic::new(code, Severity::Error, range, self.revision);
        if let Some(field) = field {
            diagnostic = diagnostic.with_field(field);
        }
        if let Some(expected) = expected {
            diagnostic = diagnostic.with_expected(expected);
        }
        if let Some(related) = related {
            diagnostic = diagnostic.with_related(related);
        }
        self.diagnostics.push(diagnostic);
    }
}

fn analyze_manifest(
    document: &Document<&str>,
    body: &str,
    offset: usize,
    revision: &str,
) -> Parsed<ProjectManifest> {
    let root = document.as_table();
    let mut analysis = ManifestAnalysis {
        revision,
        offset,
        diagnostics: Vec::new(),
    };

    let expected_version = format!("schema_version = {MANIFEST_SCHEMA_VERSION}");
    match root.get("schema_version") {
        None => {
            let point = root_insertion_offset(root, body, offset);
            analysis.push(
                DiagnosticCode::REQUIRED_FIELD,
                point..point,
                Some("schema_version"),
                Some(&expected_version),
            );
        }
        Some(item) => match item.as_integer() {
            Some(version) if version == i64::from(MANIFEST_SCHEMA_VERSION) => {}
            Some(_) => {
                analysis.push(
                    DiagnosticCode::UNSUPPORTED_VERSION,
                    item_value_range(item, offset),
                    Some("schema_version"),
                    Some(&expected_version),
                );
                return Parsed::invalid(analysis.diagnostics);
            }
            None => {
                analysis.push(
                    DiagnosticCode::INVALID_VALUE,
                    item_value_range(item, offset),
                    Some("schema_version"),
                    Some("integer"),
                );
                return Parsed::invalid(analysis.diagnostics);
            }
        },
    }

    for (key, _) in root.iter() {
        if !ROOT_KEYS.contains(&key) {
            let path = key.to_owned();
            let range = key_range(root, key, offset);
            analysis.push(
                DiagnosticCode::UNKNOWN_KEY,
                range,
                Some(&path),
                Some("known-manifest-key"),
            );
        }
    }

    let id = parse_project_id(root, body, &mut analysis);
    let name = required_string(
        root,
        "name",
        "name",
        root_insertion_offset(root, body, offset),
        &mut analysis,
        name_issue,
        "non-empty-project-name",
    );
    let aliases = parse_aliases(root, &mut analysis);
    let description = optional_string(
        root,
        "description",
        "description",
        &mut analysis,
        accept_text,
    );
    let cover = optional_string(root, "cover", "cover", &mut analysis, cover_issue);
    let created_at = required_string(
        root,
        "created_at",
        "created_at",
        root_insertion_offset(root, body, offset),
        &mut analysis,
        created_at_issue,
        "rfc3339-timestamp",
    );
    let created_with = required_string(
        root,
        "created_with",
        "created_with",
        root_insertion_offset(root, body, offset),
        &mut analysis,
        created_with_issue,
        "application-version",
    );
    let creative_defaults = parse_creative_defaults(root, body, &mut analysis);
    let model_defaults = parse_model_defaults(root, &mut analysis);

    analysis.diagnostics.sort_by(|left, right| {
        left.range()
            .start
            .cmp(&right.range().start)
            .then_with(|| left.field().unwrap_or("").cmp(right.field().unwrap_or("")))
            .then_with(|| left.code().as_str().cmp(right.code().as_str()))
    });

    let manifest = if analysis.diagnostics.is_empty() {
        match (
            id,
            name,
            aliases,
            created_at,
            created_with,
            creative_defaults,
        ) {
            (
                Some(id),
                Some(name),
                Some(aliases),
                Some(created_at),
                Some(created_with),
                Some(creative_defaults),
            ) => Some(ProjectManifest {
                schema_version: MANIFEST_SCHEMA_VERSION,
                id,
                name,
                aliases,
                description,
                cover,
                created_at,
                created_with,
                creative_defaults,
                model_defaults,
            }),
            _ => None,
        }
    } else {
        None
    };

    Parsed::new(manifest, analysis.diagnostics)
}

fn parse_project_id(
    root: &Table,
    body: &str,
    analysis: &mut ManifestAnalysis<'_>,
) -> Option<ProjectId> {
    let Some(item) = root.get("id") else {
        let point = root_insertion_offset(root, body, analysis.offset);
        analysis.push(
            DiagnosticCode::REQUIRED_FIELD,
            point..point,
            Some("id"),
            Some("lowercase-uuid-v7"),
        );
        return None;
    };
    match item.as_str() {
        Some(text) => match ProjectId::parse(text) {
            Ok(id) => Some(id),
            Err(_) => {
                analysis.push(
                    DiagnosticCode::INVALID_VALUE,
                    item_value_range(item, analysis.offset),
                    Some("id"),
                    Some("lowercase-uuid-v7"),
                );
                None
            }
        },
        None => {
            analysis.push(
                DiagnosticCode::INVALID_VALUE,
                item_value_range(item, analysis.offset),
                Some("id"),
                Some("lowercase-uuid-v7"),
            );
            None
        }
    }
}

fn parse_aliases(root: &Table, analysis: &mut ManifestAnalysis<'_>) -> Option<Vec<String>> {
    let Some(item) = root.get("aliases") else {
        return Some(Vec::new());
    };
    let Some(array) = item.as_array() else {
        analysis.push(
            DiagnosticCode::INVALID_VALUE,
            item_value_range(item, analysis.offset),
            Some("aliases"),
            Some("string-list"),
        );
        return None;
    };
    if array.len() > ALIAS_LIMIT {
        analysis.push(
            DiagnosticCode::INVALID_ALIAS,
            item_value_range(item, analysis.offset),
            Some("aliases"),
            Some(AliasViolation::TooMany.expected()),
        );
    }

    let mut aliases = Vec::new();
    let mut seen: Vec<(String, Range<usize>)> = Vec::new();
    for value in array.iter() {
        let range = value_range(value, analysis.offset);
        let Some(alias) = value.as_str() else {
            analysis.push(
                DiagnosticCode::INVALID_VALUE,
                range,
                Some("aliases"),
                Some("string"),
            );
            continue;
        };
        if let Err(violation) = validate_alias_value(alias) {
            analysis.push(
                DiagnosticCode::INVALID_ALIAS,
                range.clone(),
                Some("aliases"),
                Some(violation.expected()),
            );
        }
        let normalized = normalize_search_text(alias);
        if let Some((_, first)) = seen.iter().find(|(text, _)| *text == normalized) {
            analysis.push_with_related(
                DiagnosticCode::INVALID_ALIAS,
                range,
                Some("aliases"),
                Some(AliasViolation::Duplicate.expected()),
                Some(RelatedLocation::new(first.clone(), analysis.revision)),
            );
        } else {
            seen.push((normalized, range));
        }
        aliases.push(alias.to_owned());
    }
    Some(aliases)
}

fn parse_creative_defaults(
    root: &Table,
    body: &str,
    analysis: &mut ManifestAnalysis<'_>,
) -> Option<CreativeDefaults> {
    let Some(item) = root.get("creative_defaults") else {
        let point = root_insertion_offset(root, body, analysis.offset);
        analysis.push(
            DiagnosticCode::REQUIRED_FIELD,
            point..point,
            Some("creative_defaults"),
            Some("creative-defaults-table"),
        );
        return None;
    };
    let Some(table) = item.as_table_like() else {
        analysis.push(
            DiagnosticCode::INVALID_VALUE,
            item_value_range(item, analysis.offset),
            Some("creative_defaults"),
            Some("creative-defaults-table"),
        );
        return None;
    };
    reject_unknown_keys(table, "creative_defaults", &CREATIVE_KEYS, analysis);
    let insertion = nested_table_insertion_offset(root, "creative_defaults", body, analysis.offset);
    let aspect_ratio = required_string(
        table,
        "aspect_ratio",
        "creative_defaults.aspect_ratio",
        insertion,
        analysis,
        aspect_ratio_issue,
        "two-positive-integers-separated-by-colon",
    );
    let resolution = required_string(
        table,
        "resolution",
        "creative_defaults.resolution",
        insertion,
        analysis,
        resolution_issue,
        "positive-integer-short-side-tier",
    );
    let fps = parse_fps(table, insertion, analysis);
    let language = required_string(
        table,
        "language",
        "creative_defaults.language",
        insertion,
        analysis,
        language_issue,
        "bcp-47-language-tag",
    );

    Some(CreativeDefaults {
        aspect_ratio: aspect_ratio?,
        resolution: resolution?,
        fps: fps?,
        language: language?,
    })
}

fn parse_fps(
    table: &dyn TableLike,
    insertion: usize,
    analysis: &mut ManifestAnalysis<'_>,
) -> Option<u32> {
    let Some(item) = table.get("fps") else {
        analysis.push(
            DiagnosticCode::REQUIRED_FIELD,
            insertion..insertion,
            Some("creative_defaults.fps"),
            Some("positive-integer"),
        );
        return None;
    };
    let Some(value) = item.as_integer() else {
        analysis.push(
            DiagnosticCode::INVALID_VALUE,
            item_value_range(item, analysis.offset),
            Some("creative_defaults.fps"),
            Some("positive-integer"),
        );
        return None;
    };
    match u32::try_from(value) {
        Ok(fps) if fps > 0 => Some(fps),
        _ => {
            analysis.push(
                DiagnosticCode::INVALID_VALUE,
                item_value_range(item, analysis.offset),
                Some("creative_defaults.fps"),
                Some("positive-integer"),
            );
            None
        }
    }
}

fn parse_model_defaults(root: &Table, analysis: &mut ManifestAnalysis<'_>) -> ModelDefaults {
    let Some(item) = root.get("model_defaults") else {
        return ModelDefaults::new();
    };
    let Some(table) = item.as_table_like() else {
        analysis.push(
            DiagnosticCode::INVALID_VALUE,
            item_value_range(item, analysis.offset),
            Some("model_defaults"),
            Some("model-defaults-table"),
        );
        return ModelDefaults::new();
    };
    reject_unknown_keys(table, "model_defaults", &MODEL_KEYS, analysis);

    let mut defaults = ModelDefaults::new();
    for task in ModelTask::ALL {
        let provider_key = format!("{}_provider", task.as_str());
        let model_key = format!("{}_model", task.as_str());
        let provider_path = format!("model_defaults.{provider_key}");
        let model_path = format!("model_defaults.{model_key}");
        let provider_present = table.contains_key(&provider_key);
        let model_present = table.contains_key(&model_key);
        let provider = optional_string(
            table,
            &provider_key,
            &provider_path,
            analysis,
            model_identifier_issue,
        );
        let model = optional_string(
            table,
            &model_key,
            &model_path,
            analysis,
            model_identifier_issue,
        );

        if provider_present && !model_present {
            if provider.is_some() {
                analysis.push(
                    DiagnosticCode::MODEL_PAIR,
                    key_range(table, &provider_key, analysis.offset),
                    Some(&provider_path),
                    Some("provider-and-model-pair"),
                );
            }
        } else if model_present && !provider_present && model.is_some() {
            analysis.push(
                DiagnosticCode::MODEL_PAIR,
                key_range(table, &model_key, analysis.offset),
                Some(&model_path),
                Some("provider-and-model-pair"),
            );
        }

        if let (Some(provider), Some(model)) = (provider, model) {
            let selection = ModelSelection { provider, model };
            match task {
                ModelTask::Text => defaults.text = Some(selection),
                ModelTask::Image => defaults.image = Some(selection),
                ModelTask::Video => defaults.video = Some(selection),
                ModelTask::Audio => defaults.audio = Some(selection),
            }
        }
    }
    defaults
}

fn required_string(
    table: &dyn TableLike,
    key: &str,
    path: &str,
    insertion: usize,
    analysis: &mut ManifestAnalysis<'_>,
    validate: fn(&str) -> Option<&'static str>,
    missing: &'static str,
) -> Option<String> {
    let Some(item) = table.get(key) else {
        analysis.push(
            DiagnosticCode::REQUIRED_FIELD,
            insertion..insertion,
            Some(path),
            Some(missing),
        );
        return None;
    };
    match item.as_str() {
        Some(text) => match validate(text) {
            Some(expected) => {
                analysis.push(
                    DiagnosticCode::INVALID_VALUE,
                    item_value_range(item, analysis.offset),
                    Some(path),
                    Some(expected),
                );
                None
            }
            None => Some(text.to_owned()),
        },
        None => {
            analysis.push(
                DiagnosticCode::INVALID_VALUE,
                item_value_range(item, analysis.offset),
                Some(path),
                Some("string"),
            );
            None
        }
    }
}

fn optional_string(
    table: &dyn TableLike,
    key: &str,
    path: &str,
    analysis: &mut ManifestAnalysis<'_>,
    validate: fn(&str) -> Option<&'static str>,
) -> Option<String> {
    let item = table.get(key)?;
    match item.as_str() {
        Some(text) => match validate(text) {
            Some(expected) => {
                analysis.push(
                    DiagnosticCode::INVALID_VALUE,
                    item_value_range(item, analysis.offset),
                    Some(path),
                    Some(expected),
                );
                None
            }
            None => Some(text.to_owned()),
        },
        None => {
            analysis.push(
                DiagnosticCode::INVALID_VALUE,
                item_value_range(item, analysis.offset),
                Some(path),
                Some("string"),
            );
            None
        }
    }
}

fn reject_unknown_keys(
    table: &dyn TableLike,
    path: &str,
    allowed: &[&str],
    analysis: &mut ManifestAnalysis<'_>,
) {
    for (key, _) in table.iter() {
        if !allowed.contains(&key) {
            let path = format!("{path}.{key}");
            let range = key_range(table, key, analysis.offset);
            analysis.push(
                DiagnosticCode::UNKNOWN_KEY,
                range,
                Some(&path),
                Some("known-manifest-key"),
            );
        }
    }
}

fn validate_edit(edit: &ManifestEdit) -> Result<(), &'static str> {
    let field = edit.field();
    match &edit.value {
        ManifestValue::Unset => {
            if field.is_required() {
                Err("required-field")
            } else {
                Ok(())
            }
        }
        ManifestValue::Text(text) => match field {
            ManifestField::Name => name_issue(text).map_or(Ok(()), Err),
            ManifestField::Description => Ok(()),
            ManifestField::Cover => cover_issue(text).map_or(Ok(()), Err),
            ManifestField::AspectRatio => aspect_ratio_issue(text).map_or(Ok(()), Err),
            ManifestField::Resolution => resolution_issue(text).map_or(Ok(()), Err),
            ManifestField::Language => language_issue(text).map_or(Ok(()), Err),
            ManifestField::Provider(_) | ManifestField::Model(_) => {
                model_identifier_issue(text).map_or(Ok(()), Err)
            }
            ManifestField::Aliases => Err("string-list"),
            ManifestField::Fps => Err("positive-integer"),
        },
        ManifestValue::List(values) => match field {
            ManifestField::Aliases => alias_list_issue(values).map_or(Ok(()), Err),
            ManifestField::Fps => Err("positive-integer"),
            ManifestField::Name
            | ManifestField::Description
            | ManifestField::Cover
            | ManifestField::AspectRatio
            | ManifestField::Resolution
            | ManifestField::Language
            | ManifestField::Provider(_)
            | ManifestField::Model(_) => Err("string-value"),
        },
        ManifestValue::Integer(value) => match field {
            ManifestField::Fps => {
                if *value > 0 {
                    Ok(())
                } else {
                    Err("positive-integer")
                }
            }
            ManifestField::Name
            | ManifestField::Aliases
            | ManifestField::Description
            | ManifestField::Cover
            | ManifestField::AspectRatio
            | ManifestField::Resolution
            | ManifestField::Language
            | ManifestField::Provider(_)
            | ManifestField::Model(_) => Err("string-value"),
        },
    }
}

fn apply_edit(
    root: &mut Table,
    input: &Table,
    body: &str,
    offset: usize,
    edit: &ManifestEdit,
    revision: &str,
) -> Result<(), ManifestUpdateError> {
    let key = edit.field().key();
    let diagnostic_range = field_value_range(input, body, offset, edit.field());
    let table: &mut dyn TableLike = match edit.field().table_path() {
        None => root,
        Some(name) => {
            if root.get(name).is_none() {
                if clears_field(&edit.value) {
                    return Ok(());
                }
                let mut table = Table::new();
                table.decor_mut().set_prefix("\n");
                root.insert(name, Item::Table(table));
            }
            let Some(item) = root.get_mut(name) else {
                return Err(ManifestUpdateError::EditInvalid(vec![
                    Diagnostic::new(
                        DiagnosticCode::INVALID_VALUE,
                        Severity::Error,
                        diagnostic_range,
                        revision,
                    )
                    .with_field(edit.field().path())
                    .with_expected("editable-table"),
                ]));
            };
            let Some(table) = item.as_table_like_mut() else {
                return Err(ManifestUpdateError::EditInvalid(vec![
                    Diagnostic::new(
                        DiagnosticCode::INVALID_VALUE,
                        Severity::Error,
                        diagnostic_range,
                        revision,
                    )
                    .with_field(edit.field().path())
                    .with_expected("editable-table"),
                ]));
            };
            table
        }
    };
    apply_value(table, &key, &edit.value);
    Ok(())
}

fn clears_field(value: &ManifestValue) -> bool {
    match value {
        ManifestValue::Unset => true,
        ManifestValue::List(values) => values.is_empty(),
        ManifestValue::Text(_) | ManifestValue::Integer(_) => false,
    }
}

fn apply_value(table: &mut dyn TableLike, key: &str, value: &ManifestValue) {
    match value {
        ManifestValue::Unset => {
            table.remove(key);
        }
        ManifestValue::List(values) if values.is_empty() => {
            table.remove(key);
        }
        ManifestValue::Text(_) | ManifestValue::List(_) | ManifestValue::Integer(_) => {
            let Some(new_value) = value_to_toml(value) else {
                return;
            };
            if let Some(existing) = table.get_mut(key) {
                let decor = existing.as_value().map(|value| value.decor().clone());
                *existing = Item::Value(new_value);
                if let (Some(decor), Some(value)) = (decor, existing.as_value_mut()) {
                    *value.decor_mut() = decor;
                }
            } else {
                table.insert(key, Item::Value(new_value));
            }
        }
    }
}

fn value_to_toml(value: &ManifestValue) -> Option<Value> {
    match value {
        ManifestValue::Text(text) => Some(Value::from(text.as_str())),
        ManifestValue::List(values) => {
            let mut array = Array::new();
            for value in values {
                array.push(value.as_str());
            }
            Some(Value::from(array))
        }
        ManifestValue::Integer(value) => Some(Value::from(i64::from(*value))),
        ManifestValue::Unset => None,
    }
}

fn field_value_range(
    root: &Table,
    body: &str,
    offset: usize,
    field: ManifestField,
) -> Range<usize> {
    let key = field.key();
    match field.table_path() {
        None => match root.get(&key).and_then(Item::span) {
            Some(range) => shift(range, offset),
            None => {
                let point = root_insertion_offset(root, body, offset);
                point..point
            }
        },
        Some(table_name) => match root.get(table_name) {
            Some(item) => match item.as_table_like() {
                Some(table) => match table.get(&key).and_then(Item::span) {
                    Some(range) => shift(range, offset),
                    None => {
                        let point = nested_table_insertion_offset(root, table_name, body, offset);
                        point..point
                    }
                },
                None => item_value_range(item, offset),
            },
            None => {
                let point = root_insertion_offset(root, body, offset);
                point..point
            }
        },
    }
}

fn remap_diagnostics(
    diagnostics: Vec<Diagnostic>,
    root: &Table,
    body: &str,
    offset: usize,
    edits: &[ManifestEdit],
) -> Vec<Diagnostic> {
    diagnostics
        .into_iter()
        .map(|diagnostic| {
            let range = input_range_for_path(
                root,
                offset,
                diagnostic.field().unwrap_or(""),
                diagnostic.code(),
            )
            .or_else(|| fallback_edit_range(root, body, offset, &diagnostic, edits))
            .unwrap_or(0..0);
            diagnostic.with_range(range)
        })
        .collect()
}

fn input_range_for_path(
    root: &Table,
    offset: usize,
    path: &str,
    code: DiagnosticCode,
) -> Option<Range<usize>> {
    let segments: Vec<&str> = path
        .split('.')
        .filter(|segment| !segment.is_empty())
        .collect();
    let (table, item) = find_path(root, &segments)?;
    let key = segments.last()?;
    let key_span = code == DiagnosticCode::UNKNOWN_KEY
        || code == DiagnosticCode::MODEL_PAIR
        || code == DiagnosticCode::REQUIRED_FIELD;
    let span = if key_span {
        table.key(key).and_then(Key::span).or_else(|| item.span())
    } else {
        item.as_value()
            .and_then(Value::span)
            .or_else(|| item.span())
    };
    span.map(|range| shift(range, offset))
}

fn find_path<'a>(
    table: &'a dyn TableLike,
    segments: &[&str],
) -> Option<(&'a dyn TableLike, &'a Item)> {
    let (key, rest) = segments.split_first()?;
    let item = table.get(key)?;
    if rest.is_empty() {
        Some((table, item))
    } else {
        find_path(item.as_table_like()?, rest)
    }
}

fn fallback_edit_range(
    root: &Table,
    body: &str,
    offset: usize,
    diagnostic: &Diagnostic,
    edits: &[ManifestEdit],
) -> Option<Range<usize>> {
    let diagnostic_path = diagnostic.field().unwrap_or("");
    let mut best: Option<(usize, Range<usize>)> = None;
    for edit in edits {
        let path = edit.field().path();
        if !paths_related(&path, diagnostic_path) {
            continue;
        }
        let length = path.len();
        let range = field_value_range(root, body, offset, edit.field());
        if best
            .as_ref()
            .map(|(best_length, _)| length > *best_length)
            .unwrap_or(true)
        {
            best = Some((length, range));
        }
    }
    best.map(|(_, range)| range)
}

fn paths_related(left: &str, right: &str) -> bool {
    left == right
        || left.starts_with(&format!("{right}."))
        || right.starts_with(&format!("{left}."))
}

fn merge_serialized_source(original: &str, serialized: &str) -> String {
    let original_lines: Vec<&str> = original.split_inclusive('\n').collect();
    let serialized_lines: Vec<&str> = serialized.split_inclusive('\n').collect();
    if original_lines.len().saturating_mul(serialized_lines.len()) > MAXIMUM_DIFF_CELLS {
        return restore_line_endings(original, serialized);
    }
    let default_terminator = source_terminator(original);
    let mut last_terminator = default_terminator;
    let common = common_line_suffixes(&original_lines, &serialized_lines);
    let mut merged = String::with_capacity(serialized.len());
    let mut deleted = Vec::new();
    let mut inserted = Vec::new();
    let mut original_index = 0;
    let mut serialized_index = 0;
    while original_index < original_lines.len() && serialized_index < serialized_lines.len() {
        if line_body(original_lines[original_index])
            == line_body(serialized_lines[serialized_index])
        {
            flush_line_block(
                &mut merged,
                &mut deleted,
                &mut inserted,
                last_terminator,
                default_terminator,
            );
            merged.push_str(original_lines[original_index]);
            let terminator = line_terminator(original_lines[original_index]);
            if !terminator.is_empty() {
                last_terminator = terminator;
            }
            original_index += 1;
            serialized_index += 1;
        } else if common[original_index + 1][serialized_index]
            > common[original_index][serialized_index + 1]
        {
            deleted.push(original_lines[original_index]);
            original_index += 1;
        } else {
            inserted.push(serialized_lines[serialized_index]);
            serialized_index += 1;
        }
    }
    while serialized_index < serialized_lines.len() {
        inserted.push(serialized_lines[serialized_index]);
        serialized_index += 1;
    }
    let ends_with_serialized_line = !inserted.is_empty();
    flush_line_block(
        &mut merged,
        &mut deleted,
        &mut inserted,
        last_terminator,
        default_terminator,
    );
    if !original.ends_with('\n') && ends_with_serialized_line {
        trim_added_final_newline(&mut merged);
    }
    merged
}

fn flush_line_block(
    merged: &mut String,
    deleted: &mut Vec<&str>,
    inserted: &mut Vec<&str>,
    last_terminator: &'static str,
    default_terminator: &'static str,
) {
    if inserted.is_empty() {
        deleted.clear();
        return;
    }
    if !merged.is_empty() && !merged.ends_with('\n') {
        merged.push_str(if last_terminator.is_empty() {
            default_terminator
        } else {
            last_terminator
        });
    }
    for (index, line) in inserted.iter().enumerate() {
        let terminator = match deleted
            .get(index)
            .map(|deleted_line| line_terminator(deleted_line))
        {
            Some(terminator) if !terminator.is_empty() => terminator,
            _ if !last_terminator.is_empty() => last_terminator,
            _ => default_terminator,
        };
        push_serialized_line(merged, line, terminator);
    }
    deleted.clear();
    inserted.clear();
}

fn common_line_suffixes(original: &[&str], serialized: &[&str]) -> Vec<Vec<usize>> {
    let mut common = vec![vec![0; serialized.len() + 1]; original.len() + 1];
    for original_index in (0..original.len()).rev() {
        for serialized_index in (0..serialized.len()).rev() {
            common[original_index][serialized_index] =
                if line_body(original[original_index]) == line_body(serialized[serialized_index]) {
                    common[original_index + 1][serialized_index + 1] + 1
                } else {
                    common[original_index + 1][serialized_index]
                        .max(common[original_index][serialized_index + 1])
                };
        }
    }
    common
}

fn line_body(line: &str) -> &str {
    match line.strip_suffix("\r\n") {
        Some(body) => body,
        None => line.strip_suffix('\n').unwrap_or(line),
    }
}

fn source_terminator(source: &str) -> &'static str {
    let bytes = source.as_bytes();
    let mut crlf = 0;
    let mut lf = 0;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte != b'\n' {
            continue;
        }
        if index > 0 && bytes[index - 1] == b'\r' {
            crlf += 1;
        } else {
            lf += 1;
        }
    }
    if crlf > 0 && lf == 0 { "\r\n" } else { "\n" }
}

fn push_serialized_line(merged: &mut String, line: &str, terminator: &str) {
    merged.push_str(line_body(line));
    if line.ends_with('\n') {
        merged.push_str(terminator);
    }
}

fn line_terminator(line: &str) -> &'static str {
    if line.ends_with("\r\n") {
        "\r\n"
    } else if line.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

fn trim_added_final_newline(merged: &mut String) {
    if merged.ends_with("\r\n") {
        merged.truncate(merged.len() - 2);
    } else if merged.ends_with('\n') {
        merged.truncate(merged.len() - 1);
    }
}

fn restore_line_endings(original: &str, serialized: &str) -> String {
    let mut restored = if source_terminator(original) == "\r\n" {
        serialized.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        serialized.to_owned()
    };
    if !original.ends_with('\n') {
        trim_added_final_newline(&mut restored);
    }
    restored
}

fn split_bom(source: &str) -> (&str, usize) {
    match source.strip_prefix('\u{feff}') {
        Some(body) => (body, '\u{feff}'.len_utf8()),
        None => (source, 0),
    }
}

fn shift(range: Range<usize>, offset: usize) -> Range<usize> {
    range.start.saturating_add(offset)..range.end.saturating_add(offset)
}

fn value_range(value: &Value, offset: usize) -> Range<usize> {
    value
        .span()
        .map(|range| shift(range, offset))
        .unwrap_or(offset..offset)
}

fn item_value_range(item: &Item, offset: usize) -> Range<usize> {
    item.as_value()
        .and_then(Value::span)
        .or_else(|| item.span())
        .map(|range| shift(range, offset))
        .unwrap_or(offset..offset)
}

fn key_range(table: &dyn TableLike, key: &str, offset: usize) -> Range<usize> {
    table
        .key(key)
        .and_then(Key::span)
        .or_else(|| table.get(key).and_then(Item::span))
        .map(|range| shift(range, offset))
        .unwrap_or(offset..offset)
}

fn root_insertion_offset(root: &Table, body: &str, offset: usize) -> usize {
    for (key, item) in root.iter() {
        if item.is_table() || item.is_array_of_tables() {
            let start = root
                .key(key)
                .and_then(Key::span)
                .map(|range| range.start)
                .or_else(|| item.span().map(|range| range.start))
                .unwrap_or(body.len());
            return line_start(body, start).saturating_add(offset);
        }
    }
    body.len().saturating_add(offset)
}

fn nested_table_insertion_offset(
    root: &Table,
    table_name: &str,
    body: &str,
    offset: usize,
) -> usize {
    let Some(item) = root.get(table_name) else {
        return root_insertion_offset(root, body, offset);
    };
    let Some(table) = item.as_table_like() else {
        return item
            .span()
            .map(|range| range.end.saturating_add(offset))
            .unwrap_or_else(|| body.len().saturating_add(offset));
    };
    match table.iter().last().and_then(|(_, item)| item.span()) {
        Some(range) => range.end.saturating_add(offset),
        None => item
            .span()
            .map(|range| range.end.saturating_add(offset))
            .unwrap_or_else(|| body.len().saturating_add(offset)),
    }
}

fn line_start(text: &str, offset: usize) -> usize {
    text.get(..offset)
        .and_then(|prefix| prefix.rfind('\n'))
        .map(|index| index + 1)
        .unwrap_or(0)
}

fn syntax_diagnostic(error: &TomlError, body: &str, offset: usize, revision: &str) -> Diagnostic {
    let error_span = error.span();
    let range = error_span
        .clone()
        .map(|range| shift(range, offset))
        .unwrap_or(offset..offset);
    let field = error_span
        .map(|range| syntax_path(body, range.start))
        .unwrap_or_default();
    let expected = if error.message().contains("duplicate key") {
        "unique-key"
    } else {
        "valid-toml"
    };
    let mut diagnostic = Diagnostic::new(
        DiagnosticCode::INVALID_MANIFEST,
        Severity::Error,
        range,
        revision,
    )
    .with_expected(expected);
    if !field.is_empty() {
        diagnostic = diagnostic.with_field(field);
    }
    diagnostic
}

fn syntax_path(body: &str, position: usize) -> String {
    let position = position.min(body.len());
    let line_start = body
        .get(..position)
        .and_then(|prefix| prefix.rfind('\n'))
        .map(|index| index + 1)
        .unwrap_or(0);
    let line_end = body
        .get(position..)
        .and_then(|suffix| suffix.find('\n'))
        .map(|index| position + index)
        .unwrap_or(body.len());
    let Some(line) = body.get(line_start..line_end) else {
        return String::new();
    };
    if let Some(header) = table_header(line) {
        return header.to_owned();
    }
    let enclosing = enclosing_table_path(body, line_start);
    let Some((key, _)) = line.split_once('=') else {
        return enclosing;
    };
    let key = key.trim();
    if key.is_empty()
        || key.contains(' ')
        || key.contains('[')
        || key.contains(']')
        || key.contains('"')
    {
        enclosing
    } else if enclosing.is_empty() {
        key.to_owned()
    } else {
        format!("{enclosing}.{key}")
    }
}

fn enclosing_table_path(body: &str, before: usize) -> String {
    let mut path = String::new();
    let Some(prefix) = body.get(..before) else {
        return path;
    };
    for line in prefix.lines() {
        if let Some(header) = table_header(line) {
            path = header.to_owned();
        }
    }
    path
}

fn table_header(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if let Some(inner) = trimmed.strip_prefix("[[") {
        let end = inner.find("]]")?;
        return inner.get(..end).map(str::trim);
    }
    let inner = trimmed.strip_prefix('[')?;
    let end = inner.find(']')?;
    inner.get(..end).map(str::trim)
}

fn value_error(field: impl Into<String>, expected: impl Into<String>) -> ManifestValueError {
    ManifestValueError {
        field: field.into(),
        expected: expected.into(),
    }
}

fn accept_text(_: &str) -> Option<&'static str> {
    None
}

fn name_issue(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        return Some("non-empty-project-name");
    }
    if name.chars().any(char::is_control) {
        return Some("single-line-project-name");
    }
    None
}

fn alias_list_issue(aliases: &[String]) -> Option<&'static str> {
    validate_alias_list(aliases)
        .err()
        .map(AliasViolation::expected)
}

fn cover_issue(cover: &str) -> Option<&'static str> {
    match validate_media_source(cover) {
        Ok(()) => {}
        Err(violation) => return Some(media_source_expected(violation)),
    }
    let file_name = cover.rsplit('/').next().unwrap_or(cover);
    let Some((stem, extension)) = file_name.rsplit_once('.') else {
        return Some("image-file-extension");
    };
    if stem.is_empty() || !IMAGE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()) {
        return Some("image-file-extension");
    }
    None
}

fn media_source_expected(violation: MediaSourceViolation) -> &'static str {
    match violation {
        MediaSourceViolation::OutsideMediaDirectory => "media-imports-or-outputs-path",
        MediaSourceViolation::NotRelative => "project-relative-media-path",
        MediaSourceViolation::Backslash => "forward-slash-media-path",
        MediaSourceViolation::EmptySegment => "media-path-without-empty-segments",
        MediaSourceViolation::ParentSegment => "media-path-without-parent-segments",
        MediaSourceViolation::ControlCharacter => "media-path-without-control-characters",
        MediaSourceViolation::UnsupportedCharacter => "supported-media-path-characters",
    }
}

fn created_at_issue(value: &str) -> Option<&'static str> {
    match DateTime::parse_from_rfc3339(value) {
        Ok(_) => None,
        Err(_) => Some("rfc3339-timestamp"),
    }
}

fn normalized_created_at(value: &str) -> Option<String> {
    DateTime::parse_from_rfc3339(value).ok().map(|timestamp| {
        timestamp
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::AutoSi, true)
    })
}

fn created_with_issue(value: &str) -> Option<&'static str> {
    if value.trim().is_empty() {
        return Some("non-empty-application-version");
    }
    if value.chars().any(char::is_control) {
        return Some("single-line-application-version");
    }
    if value.trim() != value {
        return Some("application-version-without-surrounding-whitespace");
    }
    None
}

fn model_identifier_issue(value: &str) -> Option<&'static str> {
    if value.trim().is_empty() {
        return Some("non-empty-model-identifier");
    }
    if value.chars().any(char::is_control) {
        return Some("single-line-model-identifier");
    }
    if value.trim() != value {
        return Some("model-identifier-without-surrounding-whitespace");
    }
    None
}

fn aspect_ratio_issue(value: &str) -> Option<&'static str> {
    let expected = "two-positive-integers-separated-by-colon";
    let mut pieces = value.split(':');
    let Some(width) = pieces.next() else {
        return Some(expected);
    };
    let Some(height) = pieces.next() else {
        return Some(expected);
    };
    if pieces.next().is_some() {
        return Some(expected);
    }
    match (positive_integer(width), positive_integer(height)) {
        (Some(_), Some(_)) => None,
        _ => Some(expected),
    }
}

fn resolution_issue(value: &str) -> Option<&'static str> {
    let expected = "positive-integer-short-side-tier";
    let Some(digits) = value.strip_suffix('p') else {
        return Some(expected);
    };
    match positive_integer(digits) {
        Some(_) => None,
        None => Some(expected),
    }
}

fn positive_integer(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u32>().ok().filter(|value| *value > 0)
}

fn language_issue(value: &str) -> Option<&'static str> {
    if value.is_empty() || value.chars().any(char::is_control) || !valid_language_tag(value) {
        return Some("bcp-47-language-tag");
    }
    None
}

fn valid_language_tag(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    let Some(primary) = parts.first() else {
        return false;
    };
    if primary.eq_ignore_ascii_case("x") {
        return parts
            .get(1..)
            .map(|private| {
                !private.is_empty() && private.iter().all(|part| alphanumeric_between(part, 1, 8))
            })
            .unwrap_or(false);
    }
    if !(2..=8).contains(&primary.len()) || !primary.bytes().all(|byte| byte.is_ascii_alphabetic())
    {
        return false;
    }

    let mut index = 1;
    if primary.len() <= 3 {
        let mut extlang = 0;
        while extlang < 3 {
            let Some(part) = parts.get(index) else {
                break;
            };
            if !ascii_alpha(part, 3) {
                break;
            }
            index += 1;
            extlang += 1;
        }
    }
    if let Some(part) = parts.get(index)
        && ascii_alpha(part, 4)
    {
        index += 1;
    }
    if let Some(part) = parts.get(index)
        && (ascii_alpha(part, 2) || ascii_digits(part, 3))
    {
        index += 1;
    }
    while let Some(part) = parts.get(index) {
        if !is_variant(part) {
            break;
        }
        index += 1;
    }
    while let Some(part) = parts.get(index) {
        if part.len() != 1 {
            break;
        }
        let singleton = part.as_bytes().first().copied().unwrap_or_default();
        if singleton.eq_ignore_ascii_case(&b'x') {
            break;
        }
        if !singleton.is_ascii_alphanumeric() {
            return false;
        }
        index += 1;
        let start = index;
        while let Some(part) = parts.get(index) {
            if !alphanumeric_between(part, 2, 8) {
                break;
            }
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    if let Some(part) = parts.get(index) {
        if part.eq_ignore_ascii_case("x") {
            index += 1;
            let start = index;
            while let Some(part) = parts.get(index) {
                if !alphanumeric_between(part, 1, 8) {
                    break;
                }
                index += 1;
            }
            if index == start {
                return false;
            }
        } else {
            return false;
        }
    }
    index == parts.len()
}

fn ascii_alpha(value: &str, length: usize) -> bool {
    value.len() == length && value.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn ascii_digits(value: &str, length: usize) -> bool {
    value.len() == length && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn alphanumeric_between(value: &str, minimum: usize, maximum: usize) -> bool {
    (minimum..=maximum).contains(&value.len())
        && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn is_variant(value: &str) -> bool {
    if (5..=8).contains(&value.len()) {
        return value.bytes().all(|byte| byte.is_ascii_alphanumeric());
    }
    if value.len() == 4 {
        let mut bytes = value.bytes();
        let Some(first) = bytes.next() else {
            return false;
        };
        return first.is_ascii_digit() && bytes.all(|byte| byte.is_ascii_alphanumeric());
    }
    false
}

#[cfg(test)]
mod tests {
    use super::valid_language_tag;
    use crate::contracts::CreativeDefaults;

    #[test]
    fn valid_language_tag_accepts_uppercase_private_use_singleton() {
        assert!(valid_language_tag("en-X-a"));
        assert!(valid_language_tag("en-X-a-bcdefgh1"));
        assert!(valid_language_tag("en-u-ca-buddhist-X-a"));
        assert!(valid_language_tag("en-x-a"));
        assert!(valid_language_tag("X-a"));
        assert!(!valid_language_tag("en-X"));
        assert!(!valid_language_tag("en-X-toolongsubtag"));
        assert!(CreativeDefaults::new("16:9", "1080p", 24, "en-X-a").is_ok());
    }
}
