use std::ops::Range;

use chrono::{DateTime, SecondsFormat, Utc};
use toml_edit::{Array, Document, DocumentMut, Item, Key, Table, TableLike, TomlError, Value};
use unicode_normalization::UnicodeNormalization;
use uuid::{Uuid, Variant};

use crate::contracts::{
    CreativeDefaults, MANIFEST_SCHEMA_VERSION, ManifestDiagnostic, ManifestDiagnosticCode,
    ManifestDraft, ManifestEdit, ManifestField, ManifestParse, ManifestUpdate, ManifestUpdateError,
    ManifestValue, ManifestValueError, ModelDefaults, ModelSelection, ModelTask, ProjectId,
    ProjectManifest,
};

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

const MAX_ALIASES: usize = 8;
const MAX_ALIAS_LENGTH: usize = 64;

pub fn parse_manifest(source: &str) -> ManifestParse {
    let (body, offset) = split_bom(source);
    match Document::parse(body) {
        Ok(document) => analyze_manifest(&document, body, offset),
        Err(error) => ManifestParse {
            manifest: None,
            diagnostics: vec![syntax_diagnostic(&error, body, offset)],
        },
    }
}

pub fn update_manifest(
    source: &str,
    edits: &[ManifestEdit],
) -> Result<ManifestUpdate, ManifestUpdateError> {
    let (body, offset) = split_bom(source);
    let span_document = match Document::parse(body) {
        Ok(document) => document,
        Err(error) => {
            return Err(ManifestUpdateError::SourceInvalid(vec![syntax_diagnostic(
                &error, body, offset,
            )]));
        }
    };
    let mut document = match body.parse::<DocumentMut>() {
        Ok(document) => document,
        Err(error) => {
            return Err(ManifestUpdateError::SourceInvalid(vec![syntax_diagnostic(
                &error, body, offset,
            )]));
        }
    };

    let mut edit_diagnostics = Vec::new();
    let mut edited_fields = Vec::new();
    for edit in edits {
        let range = field_value_range(span_document.as_table(), body, offset, edit.field());
        if edited_fields.contains(&edit.field()) {
            edit_diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidValue,
                edit.field().path(),
                range,
                format!(
                    "`{}` is edited more than once in one update",
                    edit.field().path()
                ),
            ));
            continue;
        }
        edited_fields.push(edit.field());
        if let Err(message) = validate_edit(edit) {
            edit_diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidValue,
                edit.field().path(),
                range,
                message,
            ));
        }
    }
    if !edit_diagnostics.is_empty() {
        return Err(ManifestUpdateError::EditInvalid(edit_diagnostics));
    }

    {
        let root = document.as_table_mut();
        for edit in edits {
            apply_edit(root, edit)?;
        }
    }

    let mut updated = String::new();
    if offset > 0 {
        updated.push('\u{feff}');
    }
    updated.push_str(&document.to_string());

    let parsed_update = parse_manifest(&updated);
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

impl ProjectId {
    pub fn new() -> Self {
        Self {
            text: Uuid::now_v7().hyphenated().to_string(),
        }
    }

    pub fn parse(text: &str) -> Result<Self, ManifestValueError> {
        let parsed = Uuid::parse_str(text)
            .map_err(|_| value_error("id", "id must be a lowercase hyphenated UUID v7"))?;
        let canonical = parsed.hyphenated().to_string();
        if parsed.get_version_num() != 7
            || parsed.get_variant() != Variant::RFC4122
            || canonical != text
        {
            return Err(value_error(
                "id",
                "id must be a lowercase hyphenated UUID v7",
            ));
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
        if let Some(message) = aspect_ratio_issue(aspect_ratio) {
            return Err(value_error("creative_defaults.aspect_ratio", message));
        }
        if let Some(message) = resolution_issue(resolution) {
            return Err(value_error("creative_defaults.resolution", message));
        }
        if fps == 0 {
            return Err(value_error(
                "creative_defaults.fps",
                "fps must be a positive integer",
            ));
        }
        if let Some(message) = language_issue(language) {
            return Err(value_error("creative_defaults.language", message));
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
        if let Some(message) = model_identifier_issue(provider) {
            return Err(value_error(
                format!("model_defaults.{}_provider", task.as_str()),
                message,
            ));
        }
        if let Some(message) = model_identifier_issue(model) {
            return Err(value_error(
                format!("model_defaults.{}_model", task.as_str()),
                message,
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
        if let Some(message) = name_issue(&draft.name) {
            return Err(value_error("name", message));
        }
        if let Some(message) = alias_list_issue(&draft.aliases) {
            return Err(value_error("aliases", message));
        }
        if let Some(cover) = draft.cover.as_deref()
            && let Some(message) = cover_issue(cover)
        {
            return Err(value_error("cover", message));
        }
        if let Some(message) = created_at_issue(created_at) {
            return Err(value_error("created_at", message));
        }
        let Some(created_at) = normalized_created_at(created_at) else {
            return Err(value_error(
                "created_at",
                "created_at must be an RFC 3339 timestamp such as 2026-12-10T09:30:00Z",
            ));
        };
        if let Some(message) = created_with_issue(created_with) {
            return Err(value_error("created_with", message));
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

fn analyze_manifest(document: &Document<&str>, body: &str, offset: usize) -> ManifestParse {
    let root = document.as_table();
    let mut diagnostics = Vec::new();

    match root.get("schema_version") {
        None => {
            let point = root_insertion_offset(root, body, offset);
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::RequiredField,
                "schema_version",
                point..point,
                "missing required key `schema_version`; add `schema_version = 2`",
            ));
        }
        Some(item) => match item.as_integer() {
            Some(version) if version == i64::from(MANIFEST_SCHEMA_VERSION) => {}
            Some(version) => {
                diagnostics.push(diagnostic(
                    ManifestDiagnosticCode::UnsupportedVersion,
                    "schema_version",
                    item_value_range(item, offset),
                    format!(
                        "schema_version {version} is not supported; this version of Openflow reads schema_version {MANIFEST_SCHEMA_VERSION}"
                    ),
                ));
                return ManifestParse {
                    manifest: None,
                    diagnostics,
                };
            }
            None => {
                diagnostics.push(diagnostic(
                    ManifestDiagnosticCode::InvalidValue,
                    "schema_version",
                    item_value_range(item, offset),
                    format!("schema_version must be the integer {MANIFEST_SCHEMA_VERSION}"),
                ));
                return ManifestParse {
                    manifest: None,
                    diagnostics,
                };
            }
        },
    }

    for (key, _) in root.iter() {
        if !ROOT_KEYS.contains(&key) {
            let path = key.to_owned();
            let range = key_range(root, key, offset);
            diagnostics.push(unknown_key(path, range));
        }
    }

    let id = parse_project_id(root, body, offset, &mut diagnostics);
    let name = required_string(
        root,
        "name",
        "name",
        DiagnosticPosition {
            offset,
            insertion: root_insertion_offset(root, body, offset),
        },
        &mut diagnostics,
        name_issue,
        "add a non-empty project name",
    );
    let aliases = parse_aliases(root, offset, &mut diagnostics);
    let description = optional_string(
        root,
        "description",
        "description",
        offset,
        &mut diagnostics,
        accept_text,
    );
    let cover = optional_string(
        root,
        "cover",
        "cover",
        offset,
        &mut diagnostics,
        cover_issue,
    );
    let created_at = required_string(
        root,
        "created_at",
        "created_at",
        DiagnosticPosition {
            offset,
            insertion: root_insertion_offset(root, body, offset),
        },
        &mut diagnostics,
        created_at_issue,
        "add an RFC 3339 timestamp such as `2026-12-10T09:30:00Z`",
    );
    let created_with = required_string(
        root,
        "created_with",
        "created_with",
        DiagnosticPosition {
            offset,
            insertion: root_insertion_offset(root, body, offset),
        },
        &mut diagnostics,
        created_with_issue,
        "add the application version used to create the project",
    );
    let creative_defaults = parse_creative_defaults(root, body, offset, &mut diagnostics);
    let model_defaults = parse_model_defaults(root, offset, &mut diagnostics);

    diagnostics.sort_by(|left, right| {
        left.range
            .start
            .cmp(&right.range.start)
            .then_with(|| left.path.cmp(&right.path))
            .then_with(|| left.code.as_str().cmp(right.code.as_str()))
    });

    let manifest = if diagnostics.is_empty() {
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

    ManifestParse {
        manifest,
        diagnostics,
    }
}

fn parse_project_id(
    root: &Table,
    body: &str,
    offset: usize,
    diagnostics: &mut Vec<ManifestDiagnostic>,
) -> Option<ProjectId> {
    let Some(item) = root.get("id") else {
        let point = root_insertion_offset(root, body, offset);
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::RequiredField,
            "id",
            point..point,
            "missing required key `id`; add the project UUID v7",
        ));
        return None;
    };
    match item.as_str() {
        Some(text) => match ProjectId::parse(text) {
            Ok(id) => Some(id),
            Err(error) => {
                diagnostics.push(diagnostic(
                    ManifestDiagnosticCode::InvalidValue,
                    "id",
                    item_value_range(item, offset),
                    error.message,
                ));
                None
            }
        },
        None => {
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidValue,
                "id",
                item_value_range(item, offset),
                "id must be a lowercase hyphenated UUID v7",
            ));
            None
        }
    }
}

fn parse_aliases(
    root: &Table,
    offset: usize,
    diagnostics: &mut Vec<ManifestDiagnostic>,
) -> Option<Vec<String>> {
    let Some(item) = root.get("aliases") else {
        return Some(Vec::new());
    };
    let Some(array) = item.as_array() else {
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::InvalidValue,
            "aliases",
            item_value_range(item, offset),
            "aliases must be an array of strings",
        ));
        return None;
    };
    if array.len() > MAX_ALIASES {
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::InvalidAlias,
            "aliases",
            item_value_range(item, offset),
            format!("aliases accepts at most {MAX_ALIASES} entries; remove the extra entries"),
        ));
    }

    let mut aliases = Vec::new();
    let mut normalized: Vec<(String, usize)> = Vec::new();
    for (index, value) in array.iter().enumerate() {
        let Some(alias) = value.as_str() else {
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidValue,
                "aliases",
                value_range(value, offset),
                "each alias must be a string",
            ));
            continue;
        };
        if let Some(message) = alias_issue(alias) {
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidAlias,
                "aliases",
                value_range(value, offset),
                message,
            ));
        }
        let folded = normalized_alias(alias);
        if let Some((_, first_index)) = normalized.iter().find(|(text, _)| *text == folded) {
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidAlias,
                "aliases",
                value_range(value, offset),
                format!(
                    "alias at index {index} repeats the alias at index {first_index} after Unicode normalization and case folding"
                ),
            ));
        } else {
            normalized.push((folded, index));
        }
        aliases.push(alias.to_owned());
    }
    Some(aliases)
}

fn parse_creative_defaults(
    root: &Table,
    body: &str,
    offset: usize,
    diagnostics: &mut Vec<ManifestDiagnostic>,
) -> Option<CreativeDefaults> {
    let Some(item) = root.get("creative_defaults") else {
        let point = root_insertion_offset(root, body, offset);
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::RequiredField,
            "creative_defaults",
            point..point,
            "missing required table `creative_defaults`; add `[creative_defaults]` with aspect_ratio, resolution, fps and language",
        ));
        return None;
    };
    let Some(table) = item.as_table_like() else {
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults",
            item_value_range(item, offset),
            "creative_defaults must be a table",
        ));
        return None;
    };
    reject_unknown_keys(
        table,
        "creative_defaults",
        &CREATIVE_KEYS,
        offset,
        diagnostics,
    );
    let insertion = nested_table_insertion_offset(root, "creative_defaults", body, offset);
    let position = DiagnosticPosition { offset, insertion };
    let aspect_ratio = required_string(
        table,
        "aspect_ratio",
        "creative_defaults.aspect_ratio",
        position,
        diagnostics,
        aspect_ratio_issue,
        "add two positive integers separated by `:`, such as `16:9`",
    );
    let resolution = required_string(
        table,
        "resolution",
        "creative_defaults.resolution",
        position,
        diagnostics,
        resolution_issue,
        "add a positive integer tier such as `1080p`",
    );
    let fps = parse_fps(table, insertion, offset, diagnostics);
    let language = required_string(
        table,
        "language",
        "creative_defaults.language",
        position,
        diagnostics,
        language_issue,
        "add a BCP 47 tag such as `zh-CN`",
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
    offset: usize,
    diagnostics: &mut Vec<ManifestDiagnostic>,
) -> Option<u32> {
    let Some(item) = table.get("fps") else {
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::RequiredField,
            "creative_defaults.fps",
            insertion..insertion,
            "missing required key `creative_defaults.fps`; add a positive integer such as `fps = 24`",
        ));
        return None;
    };
    let Some(value) = item.as_integer() else {
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::InvalidValue,
            "creative_defaults.fps",
            item_value_range(item, offset),
            "creative_defaults.fps must be a positive integer",
        ));
        return None;
    };
    match u32::try_from(value) {
        Ok(fps) if fps > 0 => Some(fps),
        _ => {
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidValue,
                "creative_defaults.fps",
                item_value_range(item, offset),
                "creative_defaults.fps must be a positive integer",
            ));
            None
        }
    }
}

fn parse_model_defaults(
    root: &Table,
    offset: usize,
    diagnostics: &mut Vec<ManifestDiagnostic>,
) -> ModelDefaults {
    let Some(item) = root.get("model_defaults") else {
        return ModelDefaults::new();
    };
    let Some(table) = item.as_table_like() else {
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::InvalidValue,
            "model_defaults",
            item_value_range(item, offset),
            "model_defaults must be a table",
        ));
        return ModelDefaults::new();
    };
    reject_unknown_keys(table, "model_defaults", &MODEL_KEYS, offset, diagnostics);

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
            offset,
            diagnostics,
            model_identifier_issue,
        );
        let model = optional_string(
            table,
            &model_key,
            &model_path,
            offset,
            diagnostics,
            model_identifier_issue,
        );

        if provider_present && !model_present {
            if provider.is_some() {
                diagnostics.push(diagnostic(
                    ManifestDiagnosticCode::ModelPair,
                    provider_path.clone(),
                    key_range(table, &provider_key, offset),
                    format!(
                        "`{provider_path}` requires `{model_path}` in the same table; add the missing key or remove the pair"
                    ),
                ));
            }
        } else if model_present && !provider_present && model.is_some() {
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::ModelPair,
                model_path.clone(),
                key_range(table, &model_key, offset),
                format!(
                    "`{model_path}` requires `{provider_path}` in the same table; add the missing key or remove the pair"
                ),
            ));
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

#[derive(Clone, Copy)]
struct DiagnosticPosition {
    offset: usize,
    insertion: usize,
}

fn required_string(
    table: &dyn TableLike,
    key: &str,
    path: &str,
    position: DiagnosticPosition,
    diagnostics: &mut Vec<ManifestDiagnostic>,
    validate: fn(&str) -> Option<String>,
    missing: &str,
) -> Option<String> {
    let Some(item) = table.get(key) else {
        diagnostics.push(diagnostic(
            ManifestDiagnosticCode::RequiredField,
            path,
            position.insertion..position.insertion,
            format!("missing required key `{path}`; {missing}"),
        ));
        return None;
    };
    match item.as_str() {
        Some(text) => match validate(text) {
            Some(message) => {
                diagnostics.push(diagnostic(
                    ManifestDiagnosticCode::InvalidValue,
                    path,
                    item_value_range(item, position.offset),
                    message,
                ));
                None
            }
            None => Some(text.to_owned()),
        },
        None => {
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidValue,
                path,
                item_value_range(item, position.offset),
                format!("`{path}` must be a string"),
            ));
            None
        }
    }
}

fn optional_string(
    table: &dyn TableLike,
    key: &str,
    path: &str,
    offset: usize,
    diagnostics: &mut Vec<ManifestDiagnostic>,
    validate: fn(&str) -> Option<String>,
) -> Option<String> {
    let item = table.get(key)?;
    match item.as_str() {
        Some(text) => match validate(text) {
            Some(message) => {
                diagnostics.push(diagnostic(
                    ManifestDiagnosticCode::InvalidValue,
                    path,
                    item_value_range(item, offset),
                    message,
                ));
                None
            }
            None => Some(text.to_owned()),
        },
        None => {
            diagnostics.push(diagnostic(
                ManifestDiagnosticCode::InvalidValue,
                path,
                item_value_range(item, offset),
                format!("`{path}` must be a string"),
            ));
            None
        }
    }
}

fn reject_unknown_keys(
    table: &dyn TableLike,
    path: &str,
    allowed: &[&str],
    offset: usize,
    diagnostics: &mut Vec<ManifestDiagnostic>,
) {
    for (key, _) in table.iter() {
        if !allowed.contains(&key) {
            let path = format!("{path}.{key}");
            let range = key_range(table, key, offset);
            diagnostics.push(unknown_key(path, range));
        }
    }
}

fn unknown_key(path: String, range: Range<usize>) -> ManifestDiagnostic {
    diagnostic(
        ManifestDiagnosticCode::UnknownKey,
        path.clone(),
        range,
        format!("unknown key `{path}`; remove it or move the setting out of the manifest"),
    )
}

fn validate_edit(edit: &ManifestEdit) -> Result<(), String> {
    let field = edit.field();
    match &edit.value {
        ManifestValue::Unset => {
            if field.is_required() {
                Err(format!(
                    "`{}` is required; provide a value instead of removing it",
                    field.path()
                ))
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
            ManifestField::Aliases => Err("aliases must be a string list".to_owned()),
            ManifestField::Fps => {
                Err("creative_defaults.fps must be a positive integer".to_owned())
            }
        },
        ManifestValue::List(values) => match field {
            ManifestField::Aliases => alias_list_issue(values).map_or(Ok(()), Err),
            ManifestField::Name
            | ManifestField::Description
            | ManifestField::Cover
            | ManifestField::AspectRatio
            | ManifestField::Resolution
            | ManifestField::Fps
            | ManifestField::Language
            | ManifestField::Provider(_)
            | ManifestField::Model(_) => {
                Err(format!("`{}` does not accept a string list", field.path()))
            }
        },
        ManifestValue::Integer(value) => match field {
            ManifestField::Fps => {
                if *value > 0 {
                    Ok(())
                } else {
                    Err("creative_defaults.fps must be a positive integer".to_owned())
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
            | ManifestField::Model(_) => {
                Err(format!("`{}` does not accept an integer", field.path()))
            }
        },
    }
}

fn apply_edit(root: &mut Table, edit: &ManifestEdit) -> Result<(), ManifestUpdateError> {
    let key = edit.field().key();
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
                return Err(ManifestUpdateError::EditInvalid(vec![diagnostic(
                    ManifestDiagnosticCode::InvalidValue,
                    edit.field().path(),
                    0..0,
                    format!("`{name}` is not an editable table"),
                )]));
            };
            let Some(table) = item.as_table_like_mut() else {
                return Err(ManifestUpdateError::EditInvalid(vec![diagnostic(
                    ManifestDiagnosticCode::InvalidValue,
                    edit.field().path(),
                    0..0,
                    format!("`{name}` is not an editable table"),
                )]));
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
        Some(table_name) => match root.get(table_name).and_then(Item::as_table_like) {
            Some(table) => match table.get(&key).and_then(Item::span) {
                Some(range) => shift(range, offset),
                None => {
                    let point = nested_table_insertion_offset(root, table_name, body, offset);
                    point..point
                }
            },
            None => {
                let point = root_insertion_offset(root, body, offset);
                point..point
            }
        },
    }
}

fn remap_diagnostics(
    diagnostics: Vec<ManifestDiagnostic>,
    root: &Table,
    body: &str,
    offset: usize,
    edits: &[ManifestEdit],
) -> Vec<ManifestDiagnostic> {
    diagnostics
        .into_iter()
        .map(|diagnostic| {
            let range = input_range_for_path(root, offset, diagnostic.path(), diagnostic.code())
                .or_else(|| fallback_edit_range(root, body, offset, &diagnostic, edits))
                .unwrap_or(0..0);
            ManifestDiagnostic {
                range,
                ..diagnostic
            }
        })
        .collect()
}

fn input_range_for_path(
    root: &Table,
    offset: usize,
    path: &str,
    code: ManifestDiagnosticCode,
) -> Option<Range<usize>> {
    let segments: Vec<&str> = path
        .split('.')
        .filter(|segment| !segment.is_empty())
        .collect();
    let (table, item) = find_path(root, &segments)?;
    let key = segments.last()?;
    let span = match code {
        ManifestDiagnosticCode::UnknownKey
        | ManifestDiagnosticCode::ModelPair
        | ManifestDiagnosticCode::RequiredField => {
            table.key(key).and_then(Key::span).or_else(|| item.span())
        }
        ManifestDiagnosticCode::InvalidValue
        | ManifestDiagnosticCode::UnsupportedVersion
        | ManifestDiagnosticCode::InvalidAlias => item
            .as_value()
            .and_then(Value::span)
            .or_else(|| item.span()),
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
    diagnostic: &ManifestDiagnostic,
    edits: &[ManifestEdit],
) -> Option<Range<usize>> {
    let mut best: Option<(usize, Range<usize>)> = None;
    for edit in edits {
        let path = edit.field().path();
        if !paths_related(&path, diagnostic.path()) {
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

fn syntax_diagnostic(error: &TomlError, body: &str, offset: usize) -> ManifestDiagnostic {
    let error_span = error.span();
    let range = error_span
        .clone()
        .map(|range| shift(range, offset))
        .unwrap_or(offset..offset);
    let path = error_span
        .map(|range| syntax_path(body, range.start))
        .unwrap_or_default();
    let message = if error.message().contains("duplicate key") {
        format!(
            "the manifest defines `{path}` more than once; keep exactly one definition of each key"
        )
    } else {
        format!("the manifest is not valid TOML: {}", error.message())
    };
    diagnostic(ManifestDiagnosticCode::InvalidValue, path, range, message)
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
    let Some((key, _)) = line.split_once('=') else {
        return String::new();
    };
    let key = key.trim();
    if key.is_empty()
        || key.contains(' ')
        || key.contains('[')
        || key.contains(']')
        || key.contains('"')
    {
        String::new()
    } else {
        key.to_owned()
    }
}

fn diagnostic(
    code: ManifestDiagnosticCode,
    path: impl Into<String>,
    range: Range<usize>,
    message: impl Into<String>,
) -> ManifestDiagnostic {
    ManifestDiagnostic {
        code,
        path: path.into(),
        range,
        message: message.into(),
    }
}

fn value_error(field: impl Into<String>, message: impl Into<String>) -> ManifestValueError {
    ManifestValueError {
        field: field.into(),
        message: message.into(),
    }
}

fn accept_text(_: &str) -> Option<String> {
    None
}

fn name_issue(name: &str) -> Option<String> {
    if name.trim().is_empty() {
        return Some("project name must not be empty".to_owned());
    }
    if name.chars().any(char::is_control) {
        return Some("project name must not contain control characters".to_owned());
    }
    None
}

fn alias_issue(alias: &str) -> Option<String> {
    if alias.trim().is_empty() {
        return Some("alias must not be empty".to_owned());
    }
    if alias.chars().any(char::is_control) {
        return Some("alias must not contain control characters".to_owned());
    }
    let length = alias.trim().chars().count();
    if length > MAX_ALIAS_LENGTH {
        return Some(format!(
            "alias must be at most {MAX_ALIAS_LENGTH} characters after trimming; it has {length}"
        ));
    }
    None
}

fn alias_list_issue(aliases: &[String]) -> Option<String> {
    if aliases.len() > MAX_ALIASES {
        return Some(format!(
            "aliases accepts at most {MAX_ALIASES} entries; it has {}",
            aliases.len()
        ));
    }
    let mut normalized: Vec<String> = Vec::new();
    for (index, alias) in aliases.iter().enumerate() {
        if let Some(message) = alias_issue(alias) {
            return Some(format!("alias at index {index}: {message}"));
        }
        let folded = normalized_alias(alias);
        if normalized.contains(&folded) {
            return Some(format!(
                "alias at index {index} repeats an earlier alias after Unicode normalization and case folding"
            ));
        }
        normalized.push(folded);
    }
    None
}

fn normalized_alias(alias: &str) -> String {
    alias.trim().nfc().collect::<String>().to_lowercase()
}

fn cover_issue(cover: &str) -> Option<String> {
    if cover.is_empty() {
        return Some("cover must name an image under media/imports/ or media/outputs/".to_owned());
    }
    if cover.chars().any(char::is_control) {
        return Some("cover must not contain control characters".to_owned());
    }
    if cover.contains('\\') {
        return Some("cover must use forward slashes".to_owned());
    }
    if cover.starts_with('/') {
        return Some(
            "cover must be a project-relative path under media/imports/ or media/outputs/"
                .to_owned(),
        );
    }
    if cover
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Some(
            "cover must not contain empty, current or parent directory segments".to_owned(),
        );
    }
    let remainder = cover
        .strip_prefix("media/imports/")
        .or_else(|| cover.strip_prefix("media/outputs/"));
    let Some(file_name) = remainder else {
        return Some("cover must be under media/imports/ or media/outputs/".to_owned());
    };
    if file_name.is_empty() {
        return Some("cover must name a file under media/imports/ or media/outputs/".to_owned());
    }
    let Some((stem, extension)) = file_name.rsplit_once('.') else {
        return Some("cover must name an image file with an extension such as .png".to_owned());
    };
    if stem.is_empty() {
        return Some("cover must name an image file with an extension such as .png".to_owned());
    }
    if !IMAGE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()) {
        return Some(format!(
            "cover must use an image extension such as .png; `.{extension}` is not supported"
        ));
    }
    None
}

fn created_at_issue(value: &str) -> Option<String> {
    if value.chars().any(char::is_control) {
        return Some("created_at must not contain control characters".to_owned());
    }
    match DateTime::parse_from_rfc3339(value) {
        Ok(_) => None,
        Err(_) => {
            Some("created_at must be an RFC 3339 timestamp such as 2026-12-10T09:30:00Z".to_owned())
        }
    }
}

fn normalized_created_at(value: &str) -> Option<String> {
    DateTime::parse_from_rfc3339(value).ok().map(|timestamp| {
        timestamp
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::AutoSi, true)
    })
}

fn created_with_issue(value: &str) -> Option<String> {
    if value.trim().is_empty() {
        return Some("created_with must not be empty".to_owned());
    }
    if value.chars().any(char::is_control) {
        return Some("created_with must not contain control characters".to_owned());
    }
    if value.trim() != value {
        return Some("created_with must not have surrounding whitespace".to_owned());
    }
    None
}

fn model_identifier_issue(value: &str) -> Option<String> {
    if value.trim().is_empty() {
        return Some("model identifiers must not be empty".to_owned());
    }
    if value.chars().any(char::is_control) {
        return Some("model identifiers must not contain control characters".to_owned());
    }
    if value.trim() != value {
        return Some("model identifiers must not have surrounding whitespace".to_owned());
    }
    None
}

fn aspect_ratio_issue(value: &str) -> Option<String> {
    let mut pieces = value.split(':');
    let Some(width) = pieces.next() else {
        return Some(
            "aspect_ratio must be two positive integers separated by `:`, such as 16:9".to_owned(),
        );
    };
    let Some(height) = pieces.next() else {
        return Some(
            "aspect_ratio must be two positive integers separated by `:`, such as 16:9".to_owned(),
        );
    };
    if pieces.next().is_some() {
        return Some(
            "aspect_ratio must be two positive integers separated by `:`, such as 16:9".to_owned(),
        );
    }
    match (positive_integer(width), positive_integer(height)) {
        (Some(_), Some(_)) => None,
        _ => Some(
            "aspect_ratio must be two positive integers separated by `:`, such as 16:9".to_owned(),
        ),
    }
}

fn resolution_issue(value: &str) -> Option<String> {
    let Some(digits) = value.strip_suffix('p') else {
        return Some(
            "resolution must be a positive integer short-side tier such as 1080p".to_owned(),
        );
    };
    match positive_integer(digits) {
        Some(_) => None,
        None => {
            Some("resolution must be a positive integer short-side tier such as 1080p".to_owned())
        }
    }
}

fn positive_integer(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse::<u32>().ok().filter(|value| *value > 0)
}

fn language_issue(value: &str) -> Option<String> {
    if value.is_empty() || value.chars().any(char::is_control) || !valid_language_tag(value) {
        return Some("language must be a BCP 47 content language tag such as zh-CN".to_owned());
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
        if singleton == b'x' {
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
