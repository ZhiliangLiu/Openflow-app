use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use project_model::{
    Diagnostic, DiagnosticCode, FileDelta, GenerationRecipeAttribute, GenerationRecipeSource,
    NodeKey, PromptMetadata, Severity, SourceFile, SymbolCategory, escape_xml_attribute,
    escape_xml_text, is_generation_parameter_name, parse_generation_recipe_source, parse_source,
};
use types::CancellationToken;
use workspace::{FileRevision, WorkspacePath};

use crate::project_transaction::{ProjectPatch, ProjectTransaction};
use crate::{AppError, AppHandle, ErrorCode, app_error};

const MODEL_ATTRIBUTES: [&str; 2] = ["provider", "model"];

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemanticGenerationModel {
    Inherit,
    Explicit { provider: String, model: String },
}

impl SemanticGenerationModel {
    pub fn explicit(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self::Explicit {
            provider: provider.into(),
            model: model.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ParameterChange {
    Set { name: String, value: String },
    Remove { name: String },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SemanticGenerationRecipeEdit {
    model: Option<SemanticGenerationModel>,
    parameters: Vec<ParameterChange>,
    prompt: Option<String>,
    checked_prompt: bool,
    language_choice: Option<LanguageChoice>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum LanguageChoice {
    Keep { provider: String, model: String },
    Follow,
}

impl SemanticGenerationRecipeEdit {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_model(mut self, model: SemanticGenerationModel) -> Self {
        self.model = Some(model);
        self
    }

    pub fn with_parameter(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.parameters.push(ParameterChange::Set {
            name: name.into(),
            value: value.into(),
        });
        self
    }

    pub fn without_parameter(mut self, name: impl Into<String>) -> Self {
        self.parameters
            .push(ParameterChange::Remove { name: name.into() });
        self
    }

    pub fn with_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.prompt = Some(prompt.into());
        self
    }

    pub fn with_checked_prompt(mut self) -> Self {
        self.checked_prompt = true;
        self
    }

    pub fn with_kept_language(
        mut self,
        provider: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        self.language_choice = Some(LanguageChoice::Keep {
            provider: provider.into(),
            model: model.into(),
        });
        self
    }

    pub fn without_kept_language(mut self) -> Self {
        self.language_choice = Some(LanguageChoice::Follow);
        self
    }

    fn prompt_metadata(&self, current: &PromptMetadata) -> PromptMetadata {
        let mut metadata = current.clone();
        if self.checked_prompt {
            metadata = metadata.with_checked();
        }
        match &self.language_choice {
            Some(LanguageChoice::Keep { provider, model }) => {
                metadata.with_kept_language(provider, model)
            }
            Some(LanguageChoice::Follow) => metadata.without_kept_language(),
            None => metadata,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticGenerationRecipeReceipt {
    revision: FileRevision,
    diagnostics: Vec<Diagnostic>,
}

impl SemanticGenerationRecipeReceipt {
    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

impl AppHandle {
    pub async fn update_semantic_generation_recipe(
        &self,
        node: NodeKey,
        edit: SemanticGenerationRecipeEdit,
        expected_revision: FileRevision,
    ) -> Result<SemanticGenerationRecipeReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            update_semantic_generation_recipe_in_runtime(&handle, node, edit, expected_revision)
                .await
        })
        .await
    }
}

pub(crate) async fn update_semantic_generation_recipe_in_runtime(
    handle: &AppHandle,
    node: NodeKey,
    edit: SemanticGenerationRecipeEdit,
    expected_revision: FileRevision,
) -> Result<SemanticGenerationRecipeReceipt, AppError> {
    handle.state().available()?;
    let epoch = handle.project_epoch()?;
    let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
    let lane = semantic.lane.lock().await;
    handle.validate_epoch(&semantic, Some(&epoch))?;
    let snapshot = semantic.snapshot();
    let row = snapshot
        .core()
        .row_in_scope(node.scope(), node.id().as_str())
        .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
    if row.category() != SymbolCategory::GenerationNode
        || row.root() != node.id()
        || !row.members().is_empty()
    {
        return Err(app_error("project_model.ref.selector_forbidden"));
    }
    let path = WorkspacePath::parse(row.file())?;
    let cancel = CancellationToken::new();
    let content = workspace.read(&path, &cancel).await?;
    let (bytes, revision) = content.into_parts();
    if revision != expected_revision {
        return Err(app_error("project_model.revision_conflict"));
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|_| app_error("project_model.invalid_schema"))?;
    let parsed = parse_generation_recipe_source(path.as_str(), source, revision.as_str());
    let recipe = parsed
        .value()
        .ok_or_else(|| diagnostics_error(parsed.diagnostics()))?;
    let mut edits = recipe_edits(source, recipe, &edit)?;
    edits.sort_by_key(|edit| Reverse(edit.range.start));
    if edits.is_empty() {
        return Ok(SemanticGenerationRecipeReceipt {
            revision,
            diagnostics: Vec::new(),
        });
    }
    let updated = apply_descending_edits(source, &edits)?;
    let diagnostics = checked_diagnostics(&path, &revision, source, &updated)?;
    let mut transaction = ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
        path.clone(),
        updated.into_bytes(),
        Some(revision.clone()),
    ));
    if matches!(node.scope(), project_model::SymbolScope::Scratch(_)) {
        transaction = transaction.without_undo();
    }
    handle.commit_locked(transaction, cancel).await?;
    let updated_revision = semantic.source_revision(&path).unwrap_or(revision);
    drop(lane);
    Ok(SemanticGenerationRecipeReceipt {
        revision: updated_revision,
        diagnostics,
    })
}

pub(crate) fn validate_generation_prompt_edit(
    snapshot: &project_model::SemanticSnapshot,
    node: &NodeKey,
    prompt: &str,
) -> Result<Vec<Diagnostic>, Vec<Diagnostic>> {
    let Some(row) = snapshot.row_in_scope(node.scope(), node.id().as_str()) else {
        return Err(vec![Diagnostic::new(
            DiagnosticCode::new("project_model.ref.root_missing"),
            Severity::Error,
            0..0,
            String::new(),
        )
        .with_field("node")
        .with_expected("a generation node")]);
    };
    if row.category() != SymbolCategory::GenerationNode {
        return Err(vec![
            Diagnostic::new(
                DiagnosticCode::INVALID_PARAMETER,
                Severity::Error,
                row.definition().clone(),
                row.revision().to_owned(),
            )
            .with_field("node")
            .with_expected("a generation node"),
        ]);
    }
    let Ok(path) = WorkspacePath::parse(row.file()) else {
        return Err(vec![prompt_edit_diagnostic(row)]);
    };
    let source = snapshot.text(row.file()).unwrap_or_default();
    let revision = FileRevision::from_bytes(source.as_bytes());
    let parsed = parse_generation_recipe_source(path.as_str(), source, revision.as_str());
    let Some(recipe) = parsed.value() else {
        return Err(parsed.diagnostics().to_vec());
    };
    let edit = prompt_edit(source, recipe, prompt).map_err(|_| vec![prompt_edit_diagnostic(row)])?;
    let updated = apply_descending_edits(source, std::slice::from_ref(&edit))
        .map_err(|_| vec![prompt_edit_diagnostic(row)])?;
    let before = generation_delta(&path, &revision, source);
    let after = generation_delta(&path, &revision, &updated);
    if !after.is_valid() {
        return Err(after.diagnostics().to_vec());
    }
    let new_diagnostics = after
        .diagnostics()
        .iter()
        .filter(|diagnostic| {
            !before.diagnostics().iter().any(|existing| {
                existing.code() == diagnostic.code() && existing.field() == diagnostic.field()
            })
        })
        .cloned()
        .collect::<Vec<_>>();
    if !new_diagnostics.is_empty() {
        return Err(new_diagnostics);
    }
    Ok(after.diagnostics().to_vec())
}

fn prompt_edit_diagnostic(row: &project_model::SymbolRow) -> Diagnostic {
    Diagnostic::new(
        DiagnosticCode::INVALID_SCHEMA,
        Severity::Error,
        row.definition().clone(),
        row.revision().to_owned(),
    )
}

pub(crate) struct RecipeTextEdit {
    pub(crate) range: Range<usize>,
    pub(crate) expected: String,
    pub(crate) replacement: String,
}

fn recipe_edits(
    source: &str,
    recipe: &GenerationRecipeSource,
    edit: &SemanticGenerationRecipeEdit,
) -> Result<Vec<RecipeTextEdit>, AppError> {
    validate_parameters(edit)?;
    let mut edits = Vec::new();
    let mut insertions = Vec::new();
    match edit.model.as_ref() {
        None => {}
        Some(SemanticGenerationModel::Inherit) => {
            for name in MODEL_ATTRIBUTES {
                if let Some(attribute) = find_attribute(recipe, name) {
                    edits.push(removal_edit(source, recipe, attribute)?);
                }
            }
        }
        Some(SemanticGenerationModel::Explicit { provider, model }) => {
            set_attribute(
                source,
                recipe,
                "provider",
                provider,
                &mut edits,
                &mut insertions,
            )?;
            set_attribute(source, recipe, "model", model, &mut edits, &mut insertions)?;
        }
    }
    for change in &edit.parameters {
        match change {
            ParameterChange::Set { name, value } => {
                set_attribute(source, recipe, name, value, &mut edits, &mut insertions)?;
            }
            ParameterChange::Remove { name } => {
                if let Some(attribute) = find_attribute(recipe, name) {
                    edits.push(removal_edit(source, recipe, attribute)?);
                }
            }
        }
    }
    if !insertions.is_empty() {
        let attributes = insertions
            .iter()
            .map(|(name, value)| format!("{name}=\"{}\"", escape_xml_attribute(value)))
            .collect::<Vec<_>>()
            .join(" ");
        let range = recipe.insertion().range().clone();
        let expected = source
            .get(range.clone())
            .ok_or_else(|| app_error("project_model.invalid_schema"))?
            .to_owned();
        let separated = range
            .start
            .checked_sub(1)
            .and_then(|index| source.as_bytes().get(index))
            .is_some_and(|byte| byte.is_ascii_whitespace());
        let replacement = match separated {
            true => format!("{attributes} "),
            false => format!(" {attributes}"),
        };
        edits.push(RecipeTextEdit {
            range,
            expected,
            replacement,
        });
    }
    edits.extend(prompt_edits(source, recipe, edit)?);
    edits.retain(|edit| edit.replacement != edit.expected);
    Ok(edits)
}

fn validate_parameters(edit: &SemanticGenerationRecipeEdit) -> Result<(), AppError> {
    let mut seen = BTreeSet::new();
    for change in &edit.parameters {
        let name = match change {
            ParameterChange::Set { name, .. } | ParameterChange::Remove { name } => name,
        };
        if MODEL_ATTRIBUTES.contains(&name.as_str())
            || !is_generation_parameter_name(name)
            || !seen.insert(name.as_str())
        {
            return Err(
                AppError::builder(ErrorCode::from_static("project_model.invalid_parameter"))
                    .param("field", name.as_str())
                    .build(),
            );
        }
    }
    Ok(())
}

fn find_attribute<'a>(
    recipe: &'a GenerationRecipeSource,
    name: &str,
) -> Option<&'a GenerationRecipeAttribute> {
    recipe
        .attributes()
        .iter()
        .find(|attribute| attribute.name() == name)
}

fn set_attribute(
    source: &str,
    recipe: &GenerationRecipeSource,
    name: &str,
    value: &str,
    edits: &mut Vec<RecipeTextEdit>,
    insertions: &mut Vec<(String, String)>,
) -> Result<(), AppError> {
    match find_attribute(recipe, name) {
        Some(attribute) => {
            let range = attribute.value_location().range().clone();
            let expected = source
                .get(range.clone())
                .ok_or_else(|| app_error("project_model.invalid_schema"))?
                .to_owned();
            edits.push(RecipeTextEdit {
                range,
                expected,
                replacement: escape_xml_attribute(value),
            });
        }
        None => insertions.push((name.to_owned(), value.to_owned())),
    }
    Ok(())
}

fn removal_edit(
    source: &str,
    recipe: &GenerationRecipeSource,
    attribute: &GenerationRecipeAttribute,
) -> Result<RecipeTextEdit, AppError> {
    let attribute_range = attribute.attribute_location().range().clone();
    let params_start = recipe.params().range().start;
    let mut start = attribute_range.start;
    while start > params_start {
        match source.as_bytes().get(start - 1) {
            Some(byte) if byte.is_ascii_whitespace() => start -= 1,
            _ => break,
        }
    }
    let range = start..attribute_range.end;
    let expected = source
        .get(range.clone())
        .ok_or_else(|| app_error("project_model.invalid_schema"))?
        .to_owned();
    Ok(RecipeTextEdit {
        range,
        expected,
        replacement: String::new(),
    })
}

pub(crate) fn prompt_edit(
    source: &str,
    recipe: &GenerationRecipeSource,
    prompt: &str,
) -> Result<RecipeTextEdit, AppError> {
    let escaped = escape_xml_text(prompt);
    let element = recipe.prompt().range().clone();
    match (recipe.prompt_self_closing(), escaped.is_empty()) {
        (true, false) => replacement_edit(
            source,
            element,
            format!("{}{escaped}</prompt>", recipe.prompt_metadata().start_tag()),
        ),
        (true, true) => {
            let unchanged = source.get(element.clone()).unwrap_or_default().to_owned();
            replacement_edit(source, element, unchanged)
        }
        (false, _) => {
            replacement_edit(source, recipe.prompt_content().range().clone(), escaped)
        }
    }
}

fn prompt_edits(
    source: &str,
    recipe: &GenerationRecipeSource,
    edit: &SemanticGenerationRecipeEdit,
) -> Result<Vec<RecipeTextEdit>, AppError> {
    let metadata = edit.prompt_metadata(recipe.prompt_metadata());
    let metadata_changed = &metadata != recipe.prompt_metadata();
    let element = recipe.prompt().range().clone();
    if metadata_changed && recipe.prompt_self_closing() {
        let content = escape_xml_text(edit.prompt.as_deref().unwrap_or_default());
        let replacement = format!("{}{content}</prompt>", metadata.start_tag());
        return Ok(vec![replacement_edit(source, element, replacement)?]);
    }
    let mut edits = Vec::new();
    if metadata_changed {
        edits.push(replacement_edit(
            source,
            element.start..recipe.prompt_content().range().start,
            metadata.start_tag(),
        )?);
    }
    if let Some(prompt) = &edit.prompt {
        edits.push(prompt_edit(source, recipe, prompt)?);
    }
    Ok(edits)
}

fn replacement_edit(
    source: &str,
    range: Range<usize>,
    replacement: String,
) -> Result<RecipeTextEdit, AppError> {
    let expected = source
        .get(range.clone())
        .ok_or_else(|| app_error("project_model.invalid_schema"))?
        .to_owned();
    Ok(RecipeTextEdit {
        range,
        expected,
        replacement,
    })
}

pub(crate) fn apply_descending_edits(
    source: &str,
    edits: &[RecipeTextEdit],
) -> Result<String, AppError> {
    if edits
        .windows(2)
        .any(|pair| pair[1].range.end > pair[0].range.start)
    {
        return Err(app_error("project_model.revision_conflict"));
    }
    let mut updated = source.to_owned();
    for edit in edits {
        if updated.get(edit.range.clone()) != Some(edit.expected.as_str()) {
            return Err(app_error("project_model.revision_conflict"));
        }
        updated.replace_range(edit.range.clone(), &edit.replacement);
    }
    Ok(updated)
}

pub(crate) fn checked_diagnostics(
    path: &WorkspacePath,
    revision: &FileRevision,
    source: &str,
    updated: &str,
) -> Result<Vec<Diagnostic>, AppError> {
    let before = generation_delta(path, revision, source);
    let after = generation_delta(path, revision, updated);
    if !after.is_valid() {
        return Err(diagnostics_error(after.diagnostics()));
    }
    let new_diagnostics = after
        .diagnostics()
        .iter()
        .filter(|diagnostic| {
            !before.diagnostics().iter().any(|existing| {
                existing.code() == diagnostic.code() && existing.field() == diagnostic.field()
            })
        })
        .cloned()
        .collect::<Vec<_>>();
    if !new_diagnostics.is_empty() {
        return Err(diagnostics_error(&new_diagnostics));
    }
    Ok(after.diagnostics().to_vec())
}

fn generation_delta(path: &WorkspacePath, revision: &FileRevision, text: &str) -> FileDelta {
    parse_source(
        SourceFile::new(
            path.as_str().to_owned(),
            revision.as_str().to_owned(),
            Arc::from(text.as_bytes()),
        ),
        None,
    )
}

fn diagnostics_error(diagnostics: &[Diagnostic]) -> AppError {
    let mut builder = AppError::builder(types::ErrorCode::from_static(
        "project_model.invalid_schema",
    ));
    for diagnostic in diagnostics {
        builder = builder.cause(types::ErrorCode::from_static(diagnostic.code().as_str()));
    }
    builder.build()
}
