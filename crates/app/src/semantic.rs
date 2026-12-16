use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;
use std::slice::from_ref;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::SystemTime;

use chrono::SecondsFormat;
use chrono::Utc;
use project_model::Diagnostic;
use project_model::DiagnosticCode;
use project_model::FileDelta;
use project_model::FileTextEdits;
use project_model::Freshness;
use project_model::FreshnessInput;
use project_model::ManifestDraft;
use project_model::MarkdownAnchor;
use project_model::MarkdownField;
use project_model::MarkdownFrontMatter;
use project_model::MarkdownHeading;
use project_model::MarkdownSourceView;
use project_model::NodeKey;
use project_model::ProjectManifest;
use project_model::RelatedLocation;
use project_model::RenameSubject;
use project_model::ResolvedTarget;
use project_model::SemanticSnapshot as CoreSemanticSnapshot;
use project_model::SemanticUpdate;
use project_model::Severity;
use project_model::SourceFile;
use project_model::SymbolId;
use project_model::SymbolScope;
use project_model::Target;
use project_model::Usage;
use project_model::parse_manifest;
use project_model::parse_source;
use project_model::update_snapshot;
use serde_json::Value;
use serde_json::json;
use types::CancellationToken;
use workspace::DirectoryEntry;
use workspace::EntryType;
use workspace::FileIdentity;
use workspace::FileInfo;
use workspace::FileRevision;
use workspace::LocalStateStatus;
use workspace::RepositoryInit;
use workspace::Workspace;
use workspace::WorkspaceChange;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;
use workspace::WriteMode;

use crate::project_transaction::AgentEditError;
use crate::project_transaction::AgentTurnKey;
use crate::project_trash::journal_pending;
use crate::project_trash::remove_trash_entry_directory;
use crate::project_trash::stage_entity_media_trash;
use crate::*;

pub(crate) const MANIFEST_PATH_TEXT: &str = "openflow.toml";
pub(crate) const INITIAL_CANVAS_PATH: &str = "canvases/main/canvas.json";
const INITIAL_CANVAS_ID: &str = "main";
const SOURCE_DIRECTORIES: [&str; 4] = [
    "entities",
    "docs",
    "canvases",
    ".openflow/scratch",
];
const PROJECT_DIRECTORIES: [&str; 15] = [
    "entities",
    "docs",
    "canvases",
    "canvases/main",
    "canvases/main/nodes",
    "canvases/main/results",
    "scenes",
    "media/imports",
    "media/outputs",
    ".agent",
    ".openflow/cache",
    ".openflow/tasks",
    ".openflow/sessions",
    ".openflow/scratch",
    ".openflow/attachments",
];
const PROJECT_FILE_DIRECTORIES: [&str; 1] = [".openflow/trash"];
const CREATED_PARENT_DIRECTORIES: [&str; 2] = ["media", ".openflow"];
const MAXIMUM_SOURCE_DEPTH: u32 = 32;

pub(crate) fn node_key_text(key: &NodeKey) -> String {
    key.to_string()
}

pub(crate) fn row_node_key(row: &project_model::SymbolRow) -> NodeKey {
    NodeKey::new(row.scope().clone(), row.root().clone())
}

pub(crate) fn parse_node_key_text(value: &str) -> Option<NodeKey> {
    let (scope, id) = value.split_once("::")?;
    let scope = SymbolScope::parse(scope).ok()?;
    let id = SymbolId::parse(id).ok()?;
    Some(NodeKey::new(scope, id))
}

fn is_os_metadata_name(name: &str) -> bool {
    matches!(
        name,
        ".DS_Store" | ".localized" | "Thumbs.db" | "desktop.ini" | "Icon\r"
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemanticRenameRequest {
    Rename {
        from: RenameSubject,
        to: SymbolId,
    },
    RepairLast {
        path: WorkspacePath,
        revision: FileRevision,
    },
}

impl SemanticRenameRequest {
    pub fn rename(from: RenameSubject, to: SymbolId) -> Self {
        Self::Rename { from, to }
    }

    pub fn repair_last(path: WorkspacePath, revision: FileRevision) -> Self {
        Self::RepairLast { path, revision }
    }
}

pub(crate) const ENTITY_IMAGE_BYTE_LIMIT: usize = 100 * 1024 * 1024;
const ENTITY_CATEGORIES: [&str; 6] = ["character", "location", "prop", "style", "voice", "other"];

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SemanticEntityRequest {
    name: String,
    category: String,
    image: Option<PathBuf>,
}

impl SemanticEntityRequest {
    pub fn new(name: impl Into<String>, category: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            category: category.into(),
            image: None,
        }
    }

    pub fn with_image(mut self, path: PathBuf) -> Self {
        self.image = Some(path);
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn category(&self) -> &str {
        &self.category
    }

    pub fn image(&self) -> Option<&Path> {
        self.image.as_deref()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SemanticEntityReceipt {
    id: SymbolId,
    path: WorkspacePath,
    revision: FileRevision,
}

impl SemanticEntityReceipt {
    pub fn id(&self) -> &SymbolId {
        &self.id
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct EntityMediaDeleteReceipt {
    receipt: TransactionReceipt,
    trashed_files: Vec<WorkspacePath>,
    retained_files: Vec<WorkspacePath>,
}

impl EntityMediaDeleteReceipt {
    pub fn receipt(&self) -> &TransactionReceipt {
        &self.receipt
    }

    pub fn trashed_files(&self) -> &[WorkspacePath] {
        &self.trashed_files
    }

    pub fn retained_files(&self) -> &[WorkspacePath] {
        &self.retained_files
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemanticRelinkScope {
    #[default]
    Card,
    AllReferences,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SemanticRelinkRequest {
    path: WorkspacePath,
    revision: FileRevision,
    range: Range<usize>,
    expected: String,
    to: SymbolId,
    scope: SemanticRelinkScope,
}

impl SemanticRelinkRequest {
    pub fn new(
        path: WorkspacePath,
        revision: FileRevision,
        range: Range<usize>,
        expected: impl Into<String>,
        to: SymbolId,
    ) -> Self {
        Self {
            path,
            revision,
            range,
            expected: expected.into(),
            to,
            scope: SemanticRelinkScope::Card,
        }
    }

    pub fn with_scope(mut self, scope: SemanticRelinkScope) -> Self {
        self.scope = scope;
        self
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn expected(&self) -> &str {
        &self.expected
    }

    pub fn to(&self) -> &SymbolId {
        &self.to
    }

    pub fn scope(&self) -> SemanticRelinkScope {
        self.scope
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BrokenSemanticReference {
    path: WorkspacePath,
    revision: FileRevision,
    address: String,
    braced: String,
    range: Range<usize>,
    expected: String,
    owner_category: SymbolCategory,
}

impl BrokenSemanticReference {
    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn braced(&self) -> &str {
        &self.braced
    }

    pub fn range(&self) -> &Range<usize> {
        &self.range
    }

    pub fn expected(&self) -> &str {
        &self.expected
    }

    pub fn owner_category(&self) -> SymbolCategory {
        self.owner_category
    }
}

#[derive(Clone)]
pub(crate) struct RepairEvidence {
    pub(crate) before: Arc<[u8]>,
    pub(crate) before_revision: FileRevision,
    pub(crate) after: Arc<[u8]>,
    pub(crate) after_revision: FileRevision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SemanticSourceKind {
    Manifest,
    Entity,
    Node,
    Document,
    Canvas,
    Output,
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticSourceRecord {
    revision: FileRevision,
}

#[derive(Clone, Debug)]
pub(crate) struct SemanticSourceInput {
    path: WorkspacePath,
    kind: SemanticSourceKind,
    revision: FileRevision,
    bytes: Arc<[u8]>,
}

impl SemanticSourceInput {
    fn new(
        path: WorkspacePath,
        kind: SemanticSourceKind,
        revision: FileRevision,
        bytes: Arc<[u8]>,
    ) -> Self {
        Self {
            path,
            kind,
            revision,
            bytes,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SemanticSnapshot {
    project: ProjectId,
    manifest: ProjectManifest,
    core: CoreSemanticSnapshot,
    scanner_diagnostics: BTreeMap<String, Arc<[Diagnostic]>>,
    content_version: u64,
}

impl SemanticSnapshot {
    fn new(project: ProjectId, manifest: ProjectManifest, core: CoreSemanticSnapshot) -> Self {
        let content_version = core.version();
        Self {
            project,
            manifest,
            core,
            scanner_diagnostics: BTreeMap::new(),
            content_version,
        }
    }

    fn with_content_version(mut self, content_version: u64) -> Self {
        self.content_version = content_version;
        self
    }

    pub fn content_matches_version(&self, expected: u64) -> bool {
        self.content_version <= expected && expected <= self.version()
    }

    fn with_scanner_diagnostics(
        mut self,
        scanner_diagnostics: BTreeMap<String, Arc<[Diagnostic]>>,
    ) -> Self {
        let mut merged = BTreeMap::new();
        for (path, entries) in scanner_diagnostics {
            let mut diagnostics = self.core.diagnostics(&path).to_vec();
            diagnostics.extend(entries.iter().cloned());
            diagnostics.sort_by(|left, right| {
                left.range()
                    .start
                    .cmp(&right.range().start)
                    .then_with(|| left.range().end.cmp(&right.range().end))
            });
            merged.insert(path, Arc::from(diagnostics));
        }
        self.scanner_diagnostics = merged;
        self
    }

    pub fn version(&self) -> u64 {
        self.core.version()
    }

    pub fn project_id(&self) -> &str {
        self.project.as_str()
    }

    pub fn core(&self) -> &CoreSemanticSnapshot {
        &self.core
    }

    pub fn language(&self) -> &CoreSemanticSnapshot {
        &self.core
    }

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub fn symbols(&self) -> impl Iterator<Item = &project_model::SymbolRow> {
        self.core.symbols()
    }

    pub fn row(&self, address: &str) -> Option<&project_model::SymbolRow> {
        self.core.row(address)
    }

    pub fn resolve_row(&self, address: &str) -> Option<&project_model::SymbolRow> {
        self.core.resolve_row(address)
    }

    pub fn resolve_row_in_scope(
        &self,
        scope: &project_model::SymbolScope,
        address: &str,
    ) -> Option<&project_model::SymbolRow> {
        self.core.resolve_row_in_scope(scope, address)
    }

    pub fn text(&self, path: &str) -> Option<&str> {
        self.core.text(path)
    }

    pub fn diagnostics(&self, path: &str) -> &[Diagnostic] {
        match self.scanner_diagnostics.get(path) {
            Some(diagnostics) => diagnostics,
            None => self.core.diagnostics(path),
        }
    }

    pub fn references(&self, target: &Target) -> &[Usage] {
        self.core.references(target)
    }

    pub fn resolve_reference(&self, source: &str) -> Result<ResolvedTarget, Diagnostic> {
        self.resolve_reference_in_scope(&project_model::SymbolScope::Global, source)
    }

    pub fn resolve_reference_in_scope(
        &self,
        scope: &project_model::SymbolScope,
        source: &str,
    ) -> Result<ResolvedTarget, Diagnostic> {
        let target = Target::parse(source)?;
        project_model::resolve_in_scope(&self.core, scope, &target)
    }

    pub fn freshness(&self, node: &SymbolId) -> Option<Freshness> {
        self.core.freshness(node)
    }

    pub fn manifest_overview(&self) -> ManifestOverview {
        ManifestOverview {
            id: self.manifest.id().clone(),
            name: self.manifest.name().to_owned(),
            description: self.manifest.description().map(bounded_description),
            creative_defaults: self.manifest.creative_defaults().clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ManifestOverview {
    id: ProjectId,
    name: String,
    description: Option<String>,
    creative_defaults: project_model::CreativeDefaults,
}

impl ManifestOverview {
    pub fn id(&self) -> &ProjectId {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn creative_defaults(&self) -> &project_model::CreativeDefaults {
        &self.creative_defaults
    }
}

pub(crate) struct SemanticSnapshotChange {
    pub(crate) snapshot: Arc<SemanticSnapshot>,
    pub(crate) symbols: Vec<SymbolId>,
    pub(crate) invalidated: BTreeSet<NodeKey>,
}

pub(crate) struct SnapshotOutcome {
    pub(crate) snapshot: Arc<SemanticSnapshot>,
    pub(crate) symbols: Vec<SymbolId>,
    pub(crate) history_version: u64,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
    pub(crate) recorded_in_history: bool,
    pub(crate) invalidated: BTreeSet<NodeKey>,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ProjectLocalState {
    value: Value,
}

impl ProjectLocalState {
    pub fn new(project_id: impl Into<String>) -> Self {
        Self {
            value: json!({ "project_id": project_id.into() }),
        }
    }

    pub(crate) fn from_value(value: Value) -> Self {
        Self { value }
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn project_id(&self) -> Option<&str> {
        self.value.get("project_id").and_then(Value::as_str)
    }

    pub fn last_canvas(&self) -> Option<&str> {
        self.value.get("last_canvas").and_then(Value::as_str)
    }

    pub fn migration_source(&self) -> Option<&str> {
        self.value.get("migration")?.get("source")?.as_str()
    }

    pub fn migration_session(&self) -> Option<&str> {
        self.value.get("migration")?.get("session")?.as_str()
    }

    pub fn set_migration(&mut self, source: Option<&str>, session: Option<&str>) {
        let Some(root) = self.root_mut() else {
            return;
        };
        match (source, session) {
            (Some(source), Some(session)) => {
                root.insert(
                    "migration".to_owned(),
                    json!({ "source": source, "session": session }),
                );
            }
            (Some(_), None) | (None, Some(_)) | (None, None) => {
                root.remove("migration");
            }
        }
    }

    pub fn creative_studio_value(&self, key: &str) -> Option<&Value> {
        self.value.get("creative_studio")?.get(key)
    }

    pub fn set_creative_studio_value(&mut self, key: &str, value: Option<Value>) {
        let Some(root) = self.root_mut() else {
            return;
        };
        let studio = root
            .entry("creative_studio".to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !studio.is_object() {
            *studio = Value::Object(Default::default());
        }
        let Some(studio) = studio.as_object_mut() else {
            return;
        };
        match value {
            Some(value) => {
                studio.insert(key.to_owned(), value);
            }
            None => {
                studio.remove(key);
            }
        }
    }

    pub fn budget_ledger(&self) -> project_model::ProjectBudgetLedger {
        self.value
            .get("creative_studio")
            .and_then(|s| s.get("budget_ledger"))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn set_budget_ledger(&mut self, ledger: &project_model::ProjectBudgetLedger) {
        let Some(root) = self.root_mut() else {
            return;
        };
        let studio = root
            .entry("creative_studio".to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !studio.is_object() {
            *studio = Value::Object(Default::default());
        }
        if let Some(obj) = studio.as_object_mut()
            && let Ok(val) = serde_json::to_value(ledger)
        {
            obj.insert("budget_ledger".to_owned(), val);
        }
    }

    pub fn adopted_digests(
        &self,
    ) -> std::collections::BTreeMap<NodeKey, project_model::AdoptedDigestRecord> {
        self.value
            .get("creative_studio")
            .and_then(|s| s.get("adopted_digests"))
            .and_then(serde_json::Value::as_object)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|(node, value)| {
                        let key = parse_node_key_text(node)?;
                        serde_json::from_value(value.clone())
                            .ok()
                            .map(|record| (key, record))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_adopted_digests(
        &mut self,
        digests: &std::collections::BTreeMap<NodeKey, project_model::AdoptedDigestRecord>,
    ) {
        let Some(root) = self.root_mut() else {
            return;
        };
        let studio = root
            .entry("creative_studio".to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !studio.is_object() {
            *studio = Value::Object(Default::default());
        }
        if let Some(obj) = studio.as_object_mut() {
            let mut entries = serde_json::Map::new();
            for (key, record) in digests {
                if let Ok(value) = serde_json::to_value(record) {
                    entries.insert(node_key_text(key), value);
                }
            }
            obj.insert("adopted_digests".to_owned(), Value::Object(entries));
        }
    }

    pub fn subgraph_recipes(&self) -> Vec<project_model::SubgraphRecipe> {
        self.value
            .get("creative_studio")
            .and_then(|s| s.get("recipes"))
            .and_then(serde_json::Value::as_array)
            .map(|recipes| {
                recipes
                    .iter()
                    .filter_map(|recipe| serde_json::from_value(recipe.clone()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_subgraph_recipes(&mut self, recipes: &[project_model::SubgraphRecipe]) {
        let Some(root) = self.root_mut() else {
            return;
        };
        let studio = root
            .entry("creative_studio".to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !studio.is_object() {
            *studio = Value::Object(Default::default());
        }
        if let Some(obj) = studio.as_object_mut()
            && let Ok(val) = serde_json::to_value(recipes)
        {
            obj.insert("recipes".to_owned(), val);
        }
    }

    pub fn set_last_canvas(&mut self, canvas: Option<&str>) {
        let Some(root) = self.root_mut() else {
            return;
        };
        match canvas {
            Some(canvas) => {
                root.insert("last_canvas".to_owned(), Value::String(canvas.to_owned()));
            }
            None => {
                root.remove("last_canvas");
            }
        }
    }

    pub fn viewport(&self, canvas: &str) -> Option<Viewport> {
        let viewport = self.value.get("canvases")?.get(canvas)?.get("viewport")?;
        Viewport::new(
            viewport.get("x")?.as_f64()?,
            viewport.get("y")?.as_f64()?,
            viewport.get("zoom")?.as_f64()?,
        )
        .ok()
    }

    pub fn set_viewport(&mut self, canvas: &str, viewport: Viewport) {
        let Some(root) = self.root_mut() else {
            return;
        };
        let entry = root
            .entry("canvases".to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !entry.is_object() {
            *entry = Value::Object(Default::default());
        }
        let Some(canvases) = entry.as_object_mut() else {
            return;
        };
        let canvas = canvases
            .entry(canvas.to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !canvas.is_object() {
            *canvas = Value::Object(Default::default());
        }
        let Some(canvas) = canvas.as_object_mut() else {
            return;
        };
        canvas.insert(
            "viewport".to_owned(),
            json!({
                "x": viewport.x(),
                "y": viewport.y(),
                "zoom": viewport.zoom(),
            }),
        );
    }

    pub fn panel_width(&self, panel: &str) -> Option<u32> {
        self.value
            .get("panels")?
            .get(panel)?
            .get("width")?
            .as_u64()
            .and_then(|width| u32::try_from(width).ok())
    }

    pub fn set_panel_width(&mut self, panel: &str, width: u32) {
        if let Some(panel) = self.panel_mut(panel) {
            panel.insert("width".to_owned(), Value::from(width));
        }
    }

    pub fn panel_tab(&self, panel: &str) -> Option<&str> {
        self.value.get("panels")?.get(panel)?.get("tab")?.as_str()
    }

    pub fn set_panel_tab(&mut self, panel: &str, tab: &str) {
        if let Some(panel) = self.panel_mut(panel) {
            panel.insert("tab".to_owned(), Value::String(tab.to_owned()));
        }
    }

    pub fn document_source_mode(&self, document: &str) -> bool {
        self.value
            .get("documents")
            .and_then(|documents| documents.get(document))
            .and_then(|document| document.get("source_mode"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn set_document_source_mode(&mut self, document: &str, source_mode: bool) {
        let Some(root) = self.root_mut() else {
            return;
        };
        let entry = root
            .entry("documents".to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !entry.is_object() {
            *entry = Value::Object(Default::default());
        }
        let Some(documents) = entry.as_object_mut() else {
            return;
        };
        let document = documents
            .entry(document.to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !document.is_object() {
            *document = Value::Object(Default::default());
        }
        if let Some(document) = document.as_object_mut() {
            document.insert("source_mode".to_owned(), Value::Bool(source_mode));
        }
    }

    pub fn rename_canvas(&mut self, from: &str, to: &str) {
        self.rename_canvas_key(from, to);
        if !from.contains('/') && !to.contains('/') {
            for (from_path, to_path) in [
                (
                    format!("canvases/{from}.json"),
                    format!("canvases/{to}.json"),
                ),
                (
                    format!("canvases/{from}/canvas.json"),
                    format!("canvases/{to}/canvas.json"),
                ),
            ] {
                self.rename_canvas_key(&from_path, &to_path);
            }
        }
    }

    fn rename_canvas_key(&mut self, from: &str, to: &str) {
        let Some(root) = self.root_mut() else {
            return;
        };
        if let Some(canvases) = root.get_mut("canvases").and_then(Value::as_object_mut)
            && let Some(value) = canvases.remove(from)
        {
            canvases.insert(to.to_owned(), value);
        }
        if self.value.get("last_canvas").and_then(Value::as_str) == Some(from)
            && let Some(root) = self.value.as_object_mut()
        {
            root.insert("last_canvas".to_owned(), Value::String(to.to_owned()));
        }
    }

    fn root_mut(&mut self) -> Option<&mut serde_json::Map<String, Value>> {
        if !self.value.is_object() {
            self.value = Value::Object(Default::default());
        }
        self.value.as_object_mut()
    }

    fn panel_mut(&mut self, panel: &str) -> Option<&mut serde_json::Map<String, Value>> {
        let root = self.root_mut()?;
        let entry = root
            .entry("panels".to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !entry.is_object() {
            *entry = Value::Object(Default::default());
        }
        let panels = entry.as_object_mut()?;
        let panel = panels
            .entry(panel.to_owned())
            .or_insert_with(|| Value::Object(Default::default()));
        if !panel.is_object() {
            *panel = Value::Object(Default::default());
        }
        panel.as_object_mut()
    }
}

fn markdown_view(
    path: &WorkspacePath,
    revision: &str,
    bytes: &[u8],
) -> (Option<MarkdownSourceView>, Vec<Diagnostic>) {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return (None, Vec::new());
    };
    let scan = text::scan_markdown(text);
    let headings = scan
        .headings()
        .iter()
        .map(|heading| {
            MarkdownHeading::new(
                heading.depth(),
                heading.range(),
                heading.text_range(),
                heading.section_range(),
                heading.anchor().map(|anchor| {
                    MarkdownAnchor::new(anchor.id(), anchor.range(), anchor.id_range())
                }),
            )
        })
        .collect();
    let mut view = MarkdownSourceView::new(revision)
        .with_headings(headings)
        .with_scannable_ranges(scan.scannable_ranges().to_vec());
    if let Some(front_matter) = scan.front_matter() {
        let field = |field: &text::FrontMatterText| MarkdownField::new(field.text(), field.range());
        let mut converted = MarkdownFrontMatter::new()
            .with_id(field(front_matter.id()))
            .with_kind(field(front_matter.kind()))
            .with_name(field(front_matter.name()))
            .with_aliases(front_matter.aliases().iter().map(field).collect())
            .with_section_aliases(
                front_matter
                    .section_aliases()
                    .iter()
                    .map(|section| {
                        (
                            field(section.section()),
                            section.aliases().iter().map(field).collect(),
                        )
                    })
                    .collect(),
            );
        if let Some(summary) = front_matter.summary() {
            converted = converted.with_summary(field(summary));
        }
        view = view.with_front_matter(converted);
    }
    let diagnostics = scan
        .errors()
        .iter()
        .map(|error| {
            let mut diagnostic = Diagnostic::new(
                DiagnosticCode::INVALID_MARKDOWN,
                Severity::Error,
                error.range(),
                revision,
            )
            .with_expected(error.code().as_str().to_owned());
            if let Some(related) = error.related_range() {
                diagnostic = diagnostic.with_related(RelatedLocation::in_file(
                    path.as_str().to_owned(),
                    related,
                    revision,
                ));
            }
            diagnostic
        })
        .collect();
    (Some(view), diagnostics)
}

fn canvas_view(revision: &str, bytes: &[u8]) -> Vec<Diagnostic> {
    match CanvasDocumentV2::parse(bytes) {
        Ok(_) => Vec::new(),
        Err(error) => vec![
            Diagnostic::new(
                DiagnosticCode::new("invalid_canvas"),
                Severity::Error,
                0..bytes.len(),
                revision,
            )
            .with_field("document")
            .with_expected(error.code().as_str().to_owned()),
        ],
    }
}

fn parse_delta(
    path: &WorkspacePath,
    revision: &FileRevision,
    bytes: &[u8],
) -> (FileDelta, Vec<Diagnostic>) {
    let kind = source_kind(path);
    let mut diagnostics = Vec::new();
    let markdown = match kind {
        Some(SemanticSourceKind::Document) => {
            let (view, errors) = markdown_view(path, revision.as_str(), bytes);
            diagnostics.extend(errors);
            view
        }
        Some(SemanticSourceKind::Canvas) => {
            diagnostics.extend(canvas_view(revision.as_str(), bytes));
            None
        }
        Some(
            SemanticSourceKind::Manifest
            | SemanticSourceKind::Entity
            | SemanticSourceKind::Node
            | SemanticSourceKind::Output,
        )
        | None => None,
    };
    (
        parse_source(
            SourceFile::new(
                path.as_str().to_owned(),
                revision.as_str().to_owned(),
                Arc::from(bytes),
            ),
            markdown,
        ),
        diagnostics,
    )
}

pub(crate) fn flattened_scope_snapshot(
    semantic: &SemanticProject,
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
) -> Result<CoreSemanticSnapshot, AppError> {
    if scope.is_global() {
        return Ok(snapshot.core().clone());
    }
    let sources = semantic.snapshot_state().sources;
    let mut update = SemanticUpdate::new();
    for (path, record) in &sources {
        let (source_scope, category) = project_model::classify_project_path(path);
        let Some(text) = snapshot.text(path) else {
            continue;
        };
        let delta = if source_scope.is_global() {
            match category {
                project_model::SourceCategory::Entity
                | project_model::SourceCategory::Document => {
                    let workspace_path = WorkspacePath::parse(path)?;
                    let (delta, _) = parse_delta(
                        &workspace_path,
                        &record.revision,
                        text.as_bytes(),
                    );
                    delta
                }
                project_model::SourceCategory::Manifest => continue,
                project_model::SourceCategory::GenerationNode
                | project_model::SourceCategory::MediaOutput
                | project_model::SourceCategory::TextOutput
                | project_model::SourceCategory::Opaque => continue,
                _ => continue,
            }
        } else if &source_scope == scope {
            match category {
                project_model::SourceCategory::GenerationNode
                | project_model::SourceCategory::MediaOutput
                | project_model::SourceCategory::TextOutput => {
                    project_model::parse_source_in_scope(
                        project_model::SourceFile::new(
                            path.clone(),
                            record.revision.as_str().to_owned(),
                            Arc::from(text.as_bytes()),
                        ),
                        None,
                        SymbolScope::Global,
                    )
                }
                project_model::SourceCategory::Entity
                | project_model::SourceCategory::Document
                | project_model::SourceCategory::Manifest
                | project_model::SourceCategory::Opaque => continue,
                _ => continue,
            }
        } else {
            continue;
        };
        update = update.with_file(delta);
    }
    Ok(update_snapshot(None, update))
}

fn bounded_description(description: &str) -> String {
    let mut bounded = String::new();
    for character in description.chars() {
        if bounded.len().saturating_add(character.len_utf8()) > 512 {
            break;
        }
        bounded.push(character);
    }
    bounded
}

fn upsert_scanner_diagnostics(
    diagnostics: &mut BTreeMap<String, Arc<[Diagnostic]>>,
    path: &str,
    entries: Vec<Diagnostic>,
) {
    if entries.is_empty() {
        diagnostics.remove(path);
    } else {
        diagnostics.insert(path.to_owned(), Arc::from(entries));
    }
}

fn initial_snapshot(
    manifest: &ProjectManifest,
    sources: &BTreeMap<String, SemanticSourceInput>,
) -> (SemanticSnapshot, BTreeMap<String, Arc<[Diagnostic]>>) {
    let mut update = SemanticUpdate::new();
    let mut scanner = BTreeMap::new();
    for source in sources.values() {
        let (delta, diagnostics) = parse_delta(&source.path, &source.revision, &source.bytes);
        upsert_scanner_diagnostics(&mut scanner, source.path.as_str(), diagnostics);
        update = update.with_file(delta);
    }
    (
        SemanticSnapshot::new(
            manifest.id().clone(),
            manifest.clone(),
            update_snapshot(None, update),
        )
        .with_scanner_diagnostics(scanner.clone()),
        scanner,
    )
}

fn changed_symbols(
    previous: &CoreSemanticSnapshot,
    current: &CoreSemanticSnapshot,
    paths: &[WorkspacePath],
) -> Vec<SymbolId> {
    let mut symbols = BTreeSet::new();
    for row in previous.symbols().chain(current.symbols()) {
        if paths.iter().any(|path| path.as_str() == row.file()) {
            symbols.insert(row.root().clone());
        }
    }
    symbols.into_iter().collect()
}

pub(crate) fn snapshot_symbols(snapshot: &SemanticSnapshot) -> Vec<SymbolId> {
    let mut symbols = BTreeSet::new();
    for row in snapshot.symbols() {
        symbols.insert(row.root().clone());
    }
    symbols.into_iter().collect()
}

pub(crate) struct SemanticOpen {
    pub(crate) project: Arc<SemanticProject>,
    pub(crate) warnings: Vec<AppError>,
    pub(crate) recovered_tasks: Vec<TaskSnapshot>,
}

pub(crate) struct SemanticRecovery {
    workspace: Workspace,
    epoch: ProjectEpoch,
}

impl SemanticRecovery {
    pub(crate) fn new(workspace: Workspace, epoch: ProjectEpoch) -> Self {
        Self { workspace, epoch }
    }

    pub(crate) async fn recover(self) -> Result<SemanticOpen, AppError> {
        read_manifest(&self.workspace).await?;
        let cancel = CancellationToken::new();
        let report = self.workspace.recover_project(&cancel).await?;
        if !report.is_clean() {
            return Err(app_error("project_model.recovery_required"));
        }
        let (manifest, _) = read_manifest(&self.workspace).await?;
        SemanticProject::open(&self.workspace, manifest, self.epoch).await
    }
}

pub(crate) struct SemanticProject {
    epoch: ProjectEpoch,
    data: StdMutex<SemanticData>,
    pub(crate) lane: Mutex<()>,
    local_lane: Mutex<()>,
    pub(crate) history: crate::project_history::ProjectHistory,
}

struct SemanticData {
    manifest: ProjectManifest,
    snapshot: Arc<SemanticSnapshot>,
    sources: BTreeMap<String, SemanticSourceRecord>,
    revisions: BTreeMap<String, CachedFileRevision>,
    scanner_diagnostics: BTreeMap<String, Arc<[Diagnostic]>>,
    local_state: ProjectLocalState,
    local_state_revision: Option<FileRevision>,
    local_state_blocked: bool,
    identity_changed: bool,
    undo: crate::project_transaction::UndoStack,
    history_version: u64,
    watch_generation: u64,
    checkpointed_turns: HashSet<AgentTurnKey>,
    repair_evidence: BTreeMap<String, RepairEvidence>,
}

#[derive(Clone)]
struct CachedFileRevision {
    size: u64,
    modified: SystemTime,
    identity: FileIdentity,
    revision: FileRevision,
}

impl CachedFileRevision {
    fn matches(&self, info: &FileInfo) -> bool {
        self.size == info.size()
            && self.modified == info.modified()
            && &self.identity == info.identity()
    }
}

impl SemanticProject {
    pub(crate) async fn open(
        workspace: &Workspace,
        manifest: ProjectManifest,
        epoch: ProjectEpoch,
    ) -> Result<SemanticOpen, AppError> {
        let inputs = discover_sources(workspace).await?;
        let (snapshot, scanner_diagnostics) = initial_snapshot(&manifest, &inputs);
        let snapshot = Arc::new(snapshot);
        let sources = inputs
            .into_iter()
            .map(|(path, source)| {
                (
                    path,
                    SemanticSourceRecord {
                        revision: source.revision,
                    },
                )
            })
            .collect();
        let mut warnings = Vec::new();
        let (local_state, local_state_revision, local_state_blocked) =
            load_local_state(workspace, manifest.id().as_str(), &mut warnings).await?;
        Ok(SemanticOpen {
            project: Arc::new(Self {
                epoch,
                data: StdMutex::new(SemanticData {
                    manifest,
                    snapshot,
                    sources,
                    revisions: BTreeMap::new(),
                    scanner_diagnostics,
                    local_state,
                    local_state_revision,
                    local_state_blocked,
                    identity_changed: false,
                    undo: crate::project_transaction::UndoStack::default(),
                    history_version: 0,
                    watch_generation: 0,
                    checkpointed_turns: HashSet::new(),
                    repair_evidence: BTreeMap::new(),
                }),
                lane: Mutex::new(()),
                local_lane: Mutex::new(()),
                history: crate::project_history::ProjectHistory::default(),
            }),
            warnings,
            recovered_tasks: Vec::new(),
        })
    }

    pub(crate) fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub(crate) fn project_id(&self) -> ProjectId {
        self.data
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .manifest
            .id()
            .clone()
    }

    pub(crate) fn snapshot(&self) -> Arc<SemanticSnapshot> {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        Arc::clone(&data.snapshot)
    }

    pub(crate) fn local_state(&self) -> ProjectLocalState {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.local_state.clone()
    }

    pub(crate) fn history_version(&self) -> u64 {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.history_version
    }

    pub(crate) fn can_undo(&self) -> bool {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.undo.can_undo()
    }

    pub(crate) fn can_redo(&self) -> bool {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.undo.can_redo()
    }

    pub(crate) async fn update_local_state<T: Send>(
        &self,
        workspace: &Workspace,
        update: impl FnOnce(&mut ProjectLocalState) -> Result<T, AppError> + Send,
    ) -> Result<T, AppError> {
        self.update_local_state_checked(workspace, update, || true)
            .await
    }

    pub(crate) async fn update_local_state_checked<T: Send>(
        &self,
        workspace: &Workspace,
        update: impl FnOnce(&mut ProjectLocalState) -> Result<T, AppError> + Send,
        check: impl Fn() -> bool + Send,
    ) -> Result<T, AppError> {
        let _lane = self.local_lane.lock().await;
        if !check() {
            return Err(app_error("project_model.stale_plan"));
        }
        let (mut state, expected, blocked) = {
            let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
            (
                data.local_state.clone(),
                data.local_state_revision.clone(),
                data.local_state_blocked,
            )
        };
        if blocked {
            return Err(app_error("app.local_state_corrupt"));
        }
        let result = update(&mut state)?;
        let revision = workspace
            .write_local_state(
                self.project_id().as_str(),
                state.value().clone(),
                expected.as_ref(),
                &CancellationToken::new(),
            )
            .await?;
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.local_state = state;
        data.local_state_revision = Some(revision);
        Ok(result)
    }

    pub(crate) fn manifest_summary(&self) -> (ProjectId, String) {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        (data.manifest.id().clone(), data.manifest.name().to_owned())
    }

    pub(crate) fn manifest(&self) -> ProjectManifest {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.manifest.clone()
    }

    pub(crate) fn identity_changed(&self) -> bool {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.identity_changed
    }

    pub(crate) fn snapshot_state(&self) -> SemanticStateSnapshot {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        SemanticStateSnapshot {
            sources: data.sources.clone(),
        }
    }

    pub(crate) fn source_revision(&self, path: &WorkspacePath) -> Option<FileRevision> {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.sources
            .get(path.as_str())
            .map(|source| source.revision.clone())
    }

    pub(crate) fn cached_file_revision(
        &self,
        path: &WorkspacePath,
        info: &FileInfo,
    ) -> Option<FileRevision> {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.revisions
            .get(path.as_str())
            .filter(|cached| cached.matches(info))
            .map(|cached| cached.revision.clone())
    }

    pub(crate) fn remember_file_revision(
        &self,
        path: &WorkspacePath,
        info: &FileInfo,
        revision: FileRevision,
    ) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.revisions.insert(
            path.as_str().to_owned(),
            CachedFileRevision {
                size: info.size(),
                modified: info.modified(),
                identity: info.identity().clone(),
                revision,
            },
        );
    }

    pub(crate) fn forget_file_revision(&self, path: &WorkspacePath) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.revisions.remove(path.as_str());
    }

    pub(crate) fn forget_stale_file_revision(&self, path: &WorkspacePath, info: Option<&FileInfo>) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        let stale = match (data.revisions.get(path.as_str()), info) {
            (Some(cached), Some(info)) => !cached.matches(info),
            (Some(_), None) => true,
            (None, _) => false,
        };
        if stale {
            data.revisions.remove(path.as_str());
        }
    }

    pub(crate) fn forget_all_file_revisions(&self) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.revisions.clear();
    }

    pub(crate) fn forget_file_revisions_below(&self, path: &WorkspacePath) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        let prefix = path.as_str();
        let mut nested = format!("{prefix}/");
        if prefix.is_empty() {
            nested = String::new();
        }
        data.revisions
            .retain(|candidate, _| candidate.as_str() != prefix && !candidate.starts_with(&nested));
    }

    pub(crate) fn apply_source_changes(
        &self,
        removed: &[WorkspacePath],
        updates: Vec<SemanticSourceInput>,
    ) -> Result<Option<SemanticSnapshotChange>, AppError> {
        self.history.note_activity();
        if removed.is_empty() && updates.is_empty() {
            return Ok(None);
        }
        let mut update = SemanticUpdate::new();
        let mut parsed_updates = Vec::with_capacity(updates.len());
        for source in &updates {
            let (delta, diagnostics) = parse_delta(&source.path, &source.revision, &source.bytes);
            update = update.with_file(delta);
            parsed_updates.push((source, diagnostics));
        }
        for path in removed {
            update = update.remove_file(path.as_str());
        }
        let mut changed_paths = removed.to_vec();
        changed_paths.extend(updates.iter().map(|source| source.path.clone()));
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        let previous = data.snapshot.core.clone();
        for path in removed {
            data.sources.remove(path.as_str());
            data.scanner_diagnostics.remove(path.as_str());
        }
        for (source, diagnostics) in parsed_updates {
            if source.kind == SemanticSourceKind::Manifest
                && let Ok(text) = std::str::from_utf8(&source.bytes)
                && let (Some(manifest), _) =
                    parse_manifest(text, source.revision.as_str()).into_parts()
            {
                if manifest.id() == data.manifest.id() {
                    data.manifest = manifest;
                    data.identity_changed = false;
                } else {
                    data.identity_changed = true;
                }
            }
            upsert_scanner_diagnostics(
                &mut data.scanner_diagnostics,
                source.path.as_str(),
                diagnostics,
            );
            data.sources.insert(
                source.path.as_str().to_owned(),
                SemanticSourceRecord {
                    revision: source.revision.clone(),
                },
            );
        }
        let defaults_changed = changed_paths
            .iter()
            .any(|path| path.as_str() == MANIFEST_PATH_TEXT);
        let cleared = collect_affected_nodes(
            Some(&previous),
            &previous,
            &changed_paths,
            &[],
            defaults_changed,
        );
        for node in &cleared {
            update = update.without_freshness_input_in(node.scope().clone(), node.id().clone());
        }
        let core = update_snapshot(Some(&previous), update);
        let invalidated = collect_affected_nodes(
            Some(&previous),
            &core,
            &changed_paths,
            &[],
            defaults_changed,
        );
        let symbols = changed_symbols(&previous, &core, &changed_paths);
        let current = Arc::new(
            SemanticSnapshot::new(data.manifest.id().clone(), data.manifest.clone(), core)
                .with_scanner_diagnostics(data.scanner_diagnostics.clone()),
        );
        data.snapshot = Arc::clone(&current);
        Ok(Some(SemanticSnapshotChange {
            snapshot: current,
            symbols,
            invalidated,
        }))
    }

    pub(crate) fn bump_watch_generation(&self) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.watch_generation = data.watch_generation.saturating_add(1);
    }

    pub(crate) fn watch_generation(&self) -> u64 {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.watch_generation
    }

    pub(crate) fn touch_snapshot(&self) -> SemanticSnapshotChange {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        let previous = data.snapshot.core.clone();
        let core = update_snapshot(Some(&previous), SemanticUpdate::new());
        let snapshot = Arc::new(
            SemanticSnapshot::new(data.manifest.id().clone(), data.manifest.clone(), core)
                .with_scanner_diagnostics(data.scanner_diagnostics.clone()),
        );
        data.snapshot = Arc::clone(&snapshot);
        SemanticSnapshotChange {
            snapshot,
            symbols: Vec::new(),
            invalidated: BTreeSet::new(),
        }
    }

    pub(crate) fn touch_snapshot_with_invalidated_media_paths(
        &self,
        paths: &[WorkspacePath],
    ) -> SemanticSnapshotChange {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        let previous = data.snapshot.core.clone();
        let invalidated = collect_affected_nodes(Some(&previous), &previous, paths, &[], false);
        let mut update = SemanticUpdate::new();
        for node in &invalidated {
            update = update.without_freshness_input_in(node.scope().clone(), node.id().clone());
        }
        let core = update_snapshot(Some(&previous), update);
        let snapshot = Arc::new(
            SemanticSnapshot::new(data.manifest.id().clone(), data.manifest.clone(), core)
                .with_scanner_diagnostics(data.scanner_diagnostics.clone()),
        );
        data.snapshot = Arc::clone(&snapshot);
        SemanticSnapshotChange {
            snapshot,
            symbols: Vec::new(),
            invalidated,
        }
    }

    pub(crate) fn apply_semantic_update(
        &self,
        expected_version: u64,
        update: SemanticUpdate,
    ) -> Result<SemanticSnapshotChange, AppError> {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        let derived_only = !update.changes_sources();
        let current = if derived_only && update.freshness_inputs().is_empty() {
            data.snapshot.content_matches_version(expected_version)
        } else {
            data.snapshot.version() == expected_version
        };
        if !current {
            return Err(app_error("project_model.stale_plan"));
        }
        let mut changed_paths = Vec::new();
        for delta in update.files() {
            match WorkspacePath::parse(delta.path()) {
                Ok(path) => changed_paths.push(path),
                Err(error) => {
                    logging::debug!(
                        error.code = %error.code(),
                        "app.semantic_update_path_ignored"
                    );
                }
            }
        }
        let previous = data.snapshot.core.clone();
        let previous_content_version = data.snapshot.content_version;
        let core = update_snapshot(Some(&previous), update);
        let mut symbols = changed_symbols(&previous, &core, &changed_paths);
        for row in core.symbols() {
            if row.category() == SymbolCategory::GenerationNode {
                let key = row_node_key(row);
                if previous.freshness_in(&key) != core.freshness_in(&key)
                    && !symbols.contains(row.root())
                {
                    symbols.push(row.root().clone());
                }
            }
        }
        let mut snapshot =
            SemanticSnapshot::new(data.manifest.id().clone(), data.manifest.clone(), core)
                .with_scanner_diagnostics(data.scanner_diagnostics.clone());
        if derived_only {
            snapshot = snapshot.with_content_version(previous_content_version);
        }
        let snapshot = Arc::new(snapshot);
        data.snapshot = Arc::clone(&snapshot);
        Ok(SemanticSnapshotChange {
            snapshot,
            symbols,
            invalidated: BTreeSet::new(),
        })
    }

    pub(crate) fn complete_snapshot_update(
        &self,
        transaction: String,
        files: &[crate::project_transaction::StepFile],
        history: crate::project_transaction::HistoryOutcome,
    ) -> Result<SnapshotOutcome, AppError> {
        use crate::project_transaction::HistoryOutcome;
        let mut update = SemanticUpdate::new();
        let mut changed_paths = Vec::new();
        let mut affected_paths = Vec::new();
        let mut scanner_updates: Vec<(String, Vec<Diagnostic>)> = Vec::new();
        for file in files {
            if let Some(from) = &file.moved_from {
                affected_paths.push(from.clone());
            }
            affected_paths.push(file.path.clone());
            if let Some(from) = &file.moved_from
                && source_kind(from).is_some()
            {
                changed_paths.push(from.clone());
                update = update.remove_file(from.as_str());
            }
            let Some(kind) = source_kind(&file.path) else {
                continue;
            };
            changed_paths.push(file.path.clone());
            match &file.after {
                Some(bytes) => {
                    let revision = file
                        .after_revision
                        .clone()
                        .unwrap_or_else(|| FileRevision::from_bytes(bytes));
                    if kind == SemanticSourceKind::Manifest
                        && let Ok(text) = std::str::from_utf8(bytes)
                        && let (Some(manifest), _) =
                            parse_manifest(text, revision.as_str()).into_parts()
                    {
                        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
                        if manifest.id() == data.manifest.id() {
                            data.manifest = manifest;
                            data.identity_changed = false;
                        } else {
                            data.identity_changed = true;
                        }
                    }
                    let (delta, diagnostics) = parse_delta(&file.path, &revision, bytes);
                    scanner_updates.push((file.path.as_str().to_owned(), diagnostics));
                    update = update.with_file(delta);
                }
                None => {
                    update = update.remove_file(file.path.as_str());
                }
            }
        }
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        let mut removed = Vec::new();
        for file in files {
            if let Some(from) = &file.moved_from
                && source_kind(from).is_some()
                && data.sources.remove(from.as_str()).is_some()
            {
                data.scanner_diagnostics.remove(from.as_str());
                removed.push(from.clone());
            }
            if source_kind(&file.path).is_none() {
                continue;
            }
            match (&file.after, &file.after_revision) {
                (Some(_), Some(revision)) => {
                    data.sources.insert(
                        file.path.as_str().to_owned(),
                        SemanticSourceRecord {
                            revision: revision.clone(),
                        },
                    );
                }
                (None, _) => {
                    if data.sources.remove(file.path.as_str()).is_some() {
                        removed.push(file.path.clone());
                    }
                }
                (Some(bytes), None) => {
                    let revision = FileRevision::from_bytes(bytes);
                    data.sources.insert(
                        file.path.as_str().to_owned(),
                        SemanticSourceRecord { revision },
                    );
                }
            }
        }
        for (path, diagnostics) in scanner_updates {
            if diagnostics.is_empty() {
                if files
                    .iter()
                    .any(|file| file.path.as_str() == path && file.after.is_some())
                {
                    data.scanner_diagnostics.remove(&path);
                }
            } else {
                upsert_scanner_diagnostics(&mut data.scanner_diagnostics, &path, diagnostics);
            }
        }
        for file in files {
            if file.after.is_none() {
                data.scanner_diagnostics.remove(file.path.as_str());
            }
        }
        let previous = data.snapshot.core.clone();
        let defaults_changed = affected_paths
            .iter()
            .any(|path| path.as_str() == MANIFEST_PATH_TEXT);
        let cleared = if affected_paths.is_empty() {
            BTreeSet::new()
        } else {
            collect_affected_nodes(
                Some(&previous),
                &previous,
                &affected_paths,
                &[],
                defaults_changed,
            )
        };
        let (current, symbols, invalidated) = if changed_paths.is_empty() && cleared.is_empty() {
            (Arc::clone(&data.snapshot), Vec::new(), BTreeSet::new())
        } else {
            for node in &cleared {
                update = update.without_freshness_input_in(node.scope().clone(), node.id().clone());
            }
            let core = update_snapshot(Some(&previous), update);
            let invalidated = collect_affected_nodes(
                Some(&previous),
                &core,
                &affected_paths,
                &[],
                defaults_changed,
            );
            let symbols = changed_symbols(&previous, &core, &changed_paths);
            let current = Arc::new(
                SemanticSnapshot::new(data.manifest.id().clone(), data.manifest.clone(), core)
                    .with_scanner_diagnostics(data.scanner_diagnostics.clone()),
            );
            (current, symbols, invalidated)
        };
        data.snapshot = Arc::clone(&current);
        let (history_version, recorded_in_history) = match history {
            HistoryOutcome::Record => {
                let version = data.history_version.saturating_add(1);
                data.history_version = version;
                let recorded = data.undo.record(&transaction, files.to_vec());
                (version, recorded)
            }
            HistoryOutcome::Publish | HistoryOutcome::Agent => (data.history_version, false),
            HistoryOutcome::Undo => {
                let version = data.history_version.saturating_add(1);
                data.history_version = version;
                data.undo.undo_succeeded();
                (version, false)
            }
            HistoryOutcome::Redo => {
                let version = data.history_version.saturating_add(1);
                data.history_version = version;
                data.undo.redo_succeeded();
                (version, false)
            }
        };
        let can_undo = data.undo.can_undo();
        let can_redo = data.undo.can_redo();
        drop(data);
        if !removed.is_empty() {
            logging::debug!(
                transaction = %transaction,
                count = removed.len() as u64,
                "app.semantic_sources_removed"
            );
        }
        Ok(SnapshotOutcome {
            snapshot: current,
            symbols,
            history_version,
            can_undo,
            can_redo,
            recorded_in_history,
            invalidated,
        })
    }

    pub(crate) fn agent_turn_checkpointed(&self, turn: &AgentTurnKey) -> bool {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.checkpointed_turns.contains(turn)
    }

    pub(crate) fn mark_agent_turn_checkpointed(&self, turn: &AgentTurnKey) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.checkpointed_turns.insert(turn.clone());
    }

    pub(crate) fn append_agent_step(
        &self,
        turn: &AgentTurnKey,
        files: &[crate::project_transaction::StepFile],
    ) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.undo.append_agent_step(turn, files.to_vec());
    }

    pub(crate) fn finish_agent_turn(&self, turn: &AgentTurnKey) -> bool {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        if !data.undo.finish_agent_turn(turn) {
            data.checkpointed_turns.remove(turn);
            return false;
        }
        data.history_version = data.history_version.saturating_add(1);
        data.checkpointed_turns.remove(turn);
        true
    }

    pub(crate) fn record_repair_evidence(&self, path: &WorkspacePath, evidence: RepairEvidence) {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.repair_evidence
            .insert(path.as_str().to_owned(), evidence);
    }

    pub(crate) fn repair_evidence(&self, path: &WorkspacePath) -> Option<RepairEvidence> {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.repair_evidence.get(path.as_str()).cloned()
    }

    pub(crate) fn undo_step(&self) -> Option<crate::project_transaction::UndoStep> {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.undo.peek_undo().cloned()
    }

    pub(crate) fn redo_step(&self) -> Option<crate::project_transaction::UndoStep> {
        let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        data.undo.peek_redo().cloned()
    }
}

impl Drop for SemanticProject {
    fn drop(&mut self) {
        self.history.stop_monitor();
    }
}

pub(crate) struct SemanticStateSnapshot {
    pub(crate) sources: BTreeMap<String, SemanticSourceRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProjectOpenMode {
    Semantic,
    SemanticCopy,
    SemanticRelocate,
}

pub(crate) struct SemanticOpenPlan {
    pub(crate) manifest: ProjectManifest,
    pub(crate) revision: FileRevision,
    pub(crate) copy: bool,
    pub(crate) skip_recovery: bool,
    pub(crate) relocate_from: Option<PathBuf>,
}

impl AppHandle {
    pub fn semantic_snapshot(&self) -> Result<Arc<SemanticSnapshot>, AppError> {
        let semantic = self.semantic_project()?;
        Ok(semantic.snapshot())
    }

    pub fn project_epoch(&self) -> Result<ProjectEpoch, AppError> {
        let state = self.state();
        let project = state.project()?;
        Ok(project.semantic.epoch().clone())
    }

    pub fn local_project_state(&self) -> Result<ProjectLocalState, AppError> {
        let semantic = self.semantic_project()?;
        Ok(semantic.local_state())
    }

    pub fn semantic_source_revision(
        &self,
        path: &WorkspacePath,
    ) -> Result<Option<FileRevision>, AppError> {
        let semantic = self.semantic_project()?;
        Ok(semantic.source_revision(path))
    }

    pub fn suggest_semantic_id(&self, name: &str, category: &str) -> Result<SymbolId, AppError> {
        let snapshot = self.semantic_snapshot()?;
        Ok(project_model::generate_id(
            name,
            category,
            &occupied_root_ids(&snapshot),
        ))
    }

    pub fn broken_semantic_references(
        &self,
        address: &str,
    ) -> Result<Vec<BrokenSemanticReference>, AppError> {
        let snapshot = self.semantic_snapshot()?;
        let row = snapshot
            .row(address)
            .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
        let path = WorkspacePath::parse(row.file())?;
        let source = snapshot
            .text(row.file())
            .ok_or_else(|| app_error("project_model.stale_plan"))?;
        let revision = FileRevision::from_bytes(source.as_bytes());
        let scan = 0..source.len();
        let mut broken = Vec::new();
        for reference in project_model::scan_references(source, from_ref(&scan)) {
            if reference.error().is_some() {
                continue;
            }
            let Ok(target) = Target::parse(reference.text()) else {
                continue;
            };
            if target.is_media() || project_model::resolve(snapshot.core(), &target).is_ok() {
                continue;
            }
            let span = reference.span();
            let Some(expected) = source.get(span.clone()).map(str::to_owned) else {
                continue;
            };
            broken.push(BrokenSemanticReference {
                path: path.clone(),
                revision: revision.clone(),
                address: target.as_str().to_owned(),
                braced: target.as_braced(),
                range: span,
                expected,
                owner_category: row.category(),
            });
        }
        Ok(broken)
    }

    pub async fn rename_entity_media(
        &self,
        epoch: ProjectEpoch,
        entity: SymbolId,
        variant: SymbolId,
        media_id: SymbolId,
        new_name: impl Into<String>,
        expected_revision: FileRevision,
    ) -> Result<TransactionReceipt, AppError> {
        let new_name: String = new_name.into();
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            if new_name.trim().is_empty() {
                return Err(app_error("project_model.invalid_schema"));
            }
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let entity_row = snapshot
                .row(entity.as_str())
                .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
            if entity_row.category() != SymbolCategory::Entity {
                return Err(app_error("project_model.ref.root_missing"));
            }
            let variant_address = format!("{}/{}", entity.as_str(), variant.as_str());
            if snapshot
                .row(&variant_address)
                .is_none_or(|row| row.category() != SymbolCategory::Variant)
            {
                return Err(app_error("project_model.ref.member_missing"));
            }
            let media_address = format!("{variant_address}/{}", media_id.as_str());
            if snapshot
                .row(&media_address)
                .is_none_or(|row| row.category() != SymbolCategory::Media)
            {
                return Err(app_error("project_model.ref.member_missing"));
            }
            let path = WorkspacePath::parse(entity_row.file())?;
            let content = workspace.read(&path, &CancellationToken::new()).await?;
            let (bytes, revision) = content.into_parts();
            if revision != expected_revision {
                return Err(app_error("project_model.revision_conflict"));
            }
            let source =
                String::from_utf8(bytes).map_err(|_| app_error("project_model.invalid_schema"))?;
            let updated = project_model::rename_entity_variant_media(
                &source,
                path.as_str(),
                variant.as_str(),
                media_id.as_str(),
                &new_name,
            )
            .ok_or_else(|| app_error("project_model.invalid_schema"))?;
            let transaction = ProjectTransaction::new(epoch).with_patch(ProjectPatch::write(
                path,
                updated.into_bytes(),
                Some(expected_revision),
            ));
            let receipt = handle
                .commit_locked(transaction, CancellationToken::new())
                .await?;
            drop(lane);
            Ok(receipt)
        })
        .await
    }

    pub async fn delete_entity_media(
        &self,
        epoch: ProjectEpoch,
        entity: SymbolId,
        variant: SymbolId,
        media_ids: Vec<SymbolId>,
        expected_revision: FileRevision,
    ) -> Result<EntityMediaDeleteReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            if media_ids.is_empty() {
                return Err(app_error("project_model.invalid_schema"));
            }
            let mut unique_ids = BTreeSet::new();
            for media_id in &media_ids {
                if !unique_ids.insert(media_id.as_str()) {
                    return Err(app_error("project_model.invalid_schema"));
                }
            }
            let snapshot = semantic.snapshot();
            let entity_row = snapshot
                .row(entity.as_str())
                .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
            if entity_row.category() != SymbolCategory::Entity {
                return Err(app_error("project_model.ref.root_missing"));
            }
            let variant_address = format!("{}/{}", entity.as_str(), variant.as_str());
            if snapshot
                .row(&variant_address)
                .is_none_or(|row| row.category() != SymbolCategory::Variant)
            {
                return Err(app_error("project_model.ref.member_missing"));
            }
            let mut id_strings = Vec::with_capacity(media_ids.len());
            let mut media_paths = Vec::new();
            let mut seen_paths = BTreeSet::new();
            for media_id in &media_ids {
                let media_address = format!("{variant_address}/{}", media_id.as_str());
                let Some(media_row) = snapshot.row(&media_address) else {
                    return Err(app_error("project_model.ref.member_missing"));
                };
                if media_row.category() != SymbolCategory::Media {
                    return Err(app_error("project_model.ref.member_missing"));
                }
                if let Some(source) = media_row.media_source()
                    && seen_paths.insert(source.to_owned())
                {
                    media_paths.push(WorkspacePath::parse(source)?);
                }
                id_strings.push(media_id.as_str().to_owned());
            }
            let path = WorkspacePath::parse(entity_row.file())?;
            let content = workspace.read(&path, &CancellationToken::new()).await?;
            let (bytes, revision) = content.into_parts();
            if revision != expected_revision {
                return Err(app_error("project_model.revision_conflict"));
            }
            if journal_pending(&workspace).await? {
                return Err(app_error("app.media_reference_pending"));
            }
            let source = String::from_utf8(bytes)
                .map_err(|_| app_error("project_model.invalid_schema"))?;
            let updated_xml = project_model::remove_entity_variant_media(
                &source,
                path.as_str(),
                variant.as_str(),
                &id_strings,
            )
            .ok_or_else(|| app_error("project_model.invalid_schema"))?;
            let cancel = CancellationToken::new();
            let staging = stage_entity_media_trash(
                &workspace,
                &semantic,
                &path,
                &updated_xml,
                &media_paths,
                &cancel,
            )
            .await?;
            let mut patches = staging.patches;
            patches.push(ProjectPatch::write(
                path,
                updated_xml.into_bytes(),
                Some(expected_revision),
            ));
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            let receipt = match handle.commit_locked(transaction, cancel).await {
                Ok(receipt) => receipt,
                Err(error) => {
                    for id in &staging.created_trash_entries {
                        remove_trash_entry_directory(&workspace, id).await;
                    }
                    return Err(error);
                }
            };
            drop(lane);
            if !staging.trashed_files.is_empty() {
                logging::info!(
                    count = staging.trashed_files.len() as u64,
                    "app.media_moved_to_project_trash"
                );
                handle.emit_trash_changed(&semantic);
            }
            Ok(EntityMediaDeleteReceipt {
                receipt,
                trashed_files: staging.trashed_files,
                retained_files: staging.retained_files,
            })
        })
        .await
    }

    pub async fn create_semantic_entity(
        &self,
        request: SemanticEntityRequest,
        cancel: CancellationToken,
    ) -> Result<SemanticEntityReceipt, AppError> {
        let (mut receipts, _) = self
            .create_semantic_entities_inner(vec![request], None, cancel)
            .await?;
        receipts
            .pop()
            .ok_or_else(|| app_error("app.semantic_transaction_invalid"))
    }

    pub async fn create_semantic_entity_on_canvas(
        &self,
        request: SemanticEntityRequest,
        mount: crate::semantic_canvas::SemanticCanvasMount,
        cancel: CancellationToken,
    ) -> Result<crate::semantic_canvas::SemanticEntityMountReceipt, AppError> {
        let (mut receipts, canvas) = self
            .create_semantic_entities_inner(vec![request], Some(mount), cancel)
            .await?;
        let receipt = receipts
            .pop()
            .ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
        let canvas = canvas.ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
        Ok(crate::semantic_canvas::SemanticEntityMountReceipt::new(
            receipt, canvas,
        ))
    }

    pub(crate) async fn create_semantic_entities_from_images_on_canvas(
        &self,
        images: Vec<PathBuf>,
        category: &str,
        mount: crate::semantic_canvas::SemanticCanvasMount,
        cancel: CancellationToken,
    ) -> Result<crate::semantic_canvas::SemanticImageDropReceipt, AppError> {
        if images.is_empty() {
            return Err(app_error("app.semantic_transaction_invalid"));
        }
        let requests = images
            .into_iter()
            .map(|image| {
                let name = entity_name_from_image(&image);
                SemanticEntityRequest::new(name, category).with_image(image)
            })
            .collect();
        let (entities, canvas) = self
            .create_semantic_entities_inner(requests, Some(mount), cancel)
            .await?;
        let canvas = canvas.ok_or_else(|| app_error("app.semantic_transaction_invalid"))?;
        Ok(crate::semantic_canvas::SemanticImageDropReceipt::new(
            canvas, entities,
        ))
    }

    async fn create_semantic_entities_inner(
        &self,
        requests: Vec<SemanticEntityRequest>,
        mount: Option<crate::semantic_canvas::SemanticCanvasMount>,
        cancel: CancellationToken,
    ) -> Result<
        (
            Vec<SemanticEntityReceipt>,
            Option<crate::semantic_canvas::SemanticCanvasReceipt>,
        ),
        AppError,
    > {
        let handle = self.clone();
        self.on_runtime(async move {
            if requests.is_empty() {
                return Err(app_error("app.semantic_transaction_invalid"));
            }
            let mut prepared = Vec::with_capacity(requests.len());
            for request in requests {
                if cancel.is_cancelled() {
                    return Err(app_error("app.cancelled"));
                }
                let name = request.name.trim().to_owned();
                if name.is_empty() || name.chars().any(char::is_control) {
                    return Err(app_error("project_model.invalid_schema"));
                }
                if !ENTITY_CATEGORIES.contains(&request.category.as_str()) {
                    return Err(app_error("project_model.invalid_schema"));
                }
                let image = match request.image.as_ref() {
                    Some(path) => {
                        let extension = entity_image_extension(path)?;
                        let bytes = read_entity_image_bytes(path, &cancel).await?;
                        Some((extension, bytes))
                    }
                    None => None,
                };
                prepared.push((name, request.category, image));
            }
            let epoch = handle.project_epoch()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            let mut occupied = occupied_root_ids(&snapshot);
            let mut patches = Vec::new();
            let mut receipts = Vec::with_capacity(prepared.len());
            let mut canvas_mount = None;
            if let Some(mount) = mount.as_ref() {
                let content = workspace.read(mount.path(), &cancel).await?;
                let (bytes, revision) = content.into_parts();
                let document = CanvasDocumentV2::parse(&bytes)?;
                let index = mount.index().unwrap_or(document.nodes().len());
                canvas_mount = Some((mount.path().clone(), revision, index));
            }
            let mut canvas_patches = Vec::new();
            let mut canvas_nodes = Vec::new();
            for (offset, (name, category, image)) in prepared.into_iter().enumerate() {
                let id = project_model::generate_id(&name, &category, &occupied);
                occupied.insert(id.clone());
                let path = WorkspacePath::parse(&format!("entities/{}.xml", id.as_str()))?;
                let media_source = match image {
                    Some((extension, bytes)) => {
                        let media_text =
                            format!("media/imports/{}-primary.{extension}", id.as_str());
                        let media_path = WorkspacePath::parse(&media_text)?;
                        patches.push(ProjectPatch::write(media_path, bytes, None));
                        Some(media_text)
                    }
                    None => None,
                };
                let source = entity_source(&id, &category, &name, media_source.as_deref());
                patches.push(ProjectPatch::write(
                    path.clone(),
                    source.as_bytes().to_vec(),
                    None,
                ));
                let revision = FileRevision::from_bytes(source.as_bytes());
                receipts.push(SemanticEntityReceipt {
                    id: id.clone(),
                    path,
                    revision,
                });
                if let (Some(mount), Some((_, _, index))) = (mount.as_ref(), canvas_mount.as_ref())
                {
                    let shift = crate::semantic_canvas::MOUNT_ROW_STEP * offset as f64;
                    let position = Point::new(mount.position().x() + shift, mount.position().y())?;
                    let node_id = NodeId::new();
                    let node = crate::semantic_canvas::mount_node(node_id.clone(), &id, position)?;
                    canvas_patches.push(canvas::ViewPatch::AddNode {
                        index: index + offset,
                        node,
                    });
                    canvas_nodes.push(node_id);
                }
            }
            let canvas = match canvas_mount {
                Some((path, revision, _)) => {
                    patches.push(ProjectPatch::canvas(
                        path.clone(),
                        revision.clone(),
                        canvas_patches,
                    ));
                    Some((path, canvas_nodes, revision))
                }
                None => None,
            };
            let transaction = ProjectTransaction::new(epoch).with_patches(patches);
            let receipt = handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            let canvas = canvas.map(|(path, nodes, expected)| {
                let revision = semantic.source_revision(&path).unwrap_or(expected);
                crate::semantic_canvas::SemanticCanvasReceipt::new(
                    path,
                    receipt.snapshot_version(),
                    nodes,
                    receipt.transaction().clone(),
                    revision,
                )
            });
            Ok((receipts, canvas))
        })
        .await
    }

    pub async fn create_generation_node(
        &self,
        request: SemanticGenerationNodeRequest,
        target: SemanticNodeTarget,
        mount: Option<crate::semantic_canvas::SemanticCanvasMount>,
        cancel: CancellationToken,
    ) -> Result<SemanticGenerationNodeReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            if cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let trimmed_name = validate_generation_node_request(&request)?;
            let epoch = request.epoch().clone();
            let target_scope = target.scope()?;
            let (_project_id, workspace, semantic) = handle.transaction_target(Some(&epoch))?;
            let lane = semantic.lane.lock().await;
            handle.validate_epoch(&semantic, Some(&epoch))?;
            let snapshot = semantic.snapshot();
            validate_generation_node_references(&snapshot, &target_scope, &request)?;
            if let Some(mount_target) = mount.as_ref() {
                if target.canvas_path() != Some(mount_target.path()) {
                    return Err(app_error("app.semantic_transaction_invalid"));
                }
            } else if let Some(canvas_path) = target.canvas_path()
                && workspace.stat(canvas_path).await?.is_none()
            {
                return Err(app_error("app.not_found"));
            }
            let id = project_model::generate_scoped_id(
                &trimmed_name,
                generation_kind_prefix(request.kind()),
                &target_scope,
                snapshot.core(),
            );
            let path = crate::semantic_canvas::node_path_in(&target_scope, &id)?;
            let xml = build_generation_node_xml(&id, &trimmed_name, &request, path.as_str())?;
            let revision = FileRevision::from_bytes(xml.as_bytes());
            let mut patches = vec![ProjectPatch::write(path.clone(), xml.into_bytes(), None)];
            let canvas_info = match mount.as_ref() {
                Some(mount_target) => {
                    let content = workspace.read(mount_target.path(), &cancel).await?;
                    let (bytes, canvas_revision) = content.into_parts();
                    let document = CanvasDocumentV2::parse(&bytes)?;
                    let index = mount_target.index().unwrap_or(document.nodes().len());
                    let node_id = NodeId::new();
                    let canvas_node = crate::semantic_canvas::mount_node(
                        node_id.clone(),
                        &id,
                        mount_target.position(),
                    )?;
                    patches.push(ProjectPatch::canvas(
                        mount_target.path().clone(),
                        canvas_revision.clone(),
                        vec![canvas::ViewPatch::AddNode {
                            index,
                            node: canvas_node,
                        }],
                    ));
                    Some((mount_target.path().clone(), vec![node_id], canvas_revision))
                }
                None => None,
            };
            let mut transaction = ProjectTransaction::new(epoch).with_patches(patches);
            if matches!(target_scope, SymbolScope::Scratch(_)) {
                transaction = transaction.without_undo();
            }
            let tx_receipt = handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            let canvas_receipt = canvas_info.map(|(canvas_path, nodes, expected)| {
                let revision = semantic.source_revision(&canvas_path).unwrap_or(expected);
                crate::semantic_canvas::SemanticCanvasReceipt::new(
                    canvas_path,
                    tx_receipt.snapshot_version(),
                    nodes,
                    tx_receipt.transaction().clone(),
                    revision,
                )
            });
            Ok(SemanticGenerationNodeReceipt {
                key: NodeKey::new(target_scope, id),
                path,
                revision,
                transaction: tx_receipt,
                canvas: canvas_receipt,
            })
        })
        .await
    }

    pub async fn relink_semantic_reference(
        &self,
        request: SemanticRelinkRequest,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (_project_id, workspace, semantic) = handle.transaction_target(None)?;
            let lane = semantic.lane.lock().await;
            let snapshot = semantic.snapshot();
            let target = Target::parse(&request.expected)
                .map_err(|_| app_error("project_model.ref.unexpected_token"))?;
            let from = target
                .root()
                .cloned()
                .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
            if from == request.to || snapshot.row(request.to.as_str()).is_none() {
                return Err(app_error("project_model.ref.root_missing"));
            }
            let patches = match request.scope {
                SemanticRelinkScope::Card => {
                    let source = snapshot
                        .text(request.path.as_str())
                        .ok_or_else(|| app_error("project_model.stale_plan"))?;
                    if FileRevision::from_bytes(source.as_bytes()) != request.revision {
                        return Err(app_error("project_model.stale_plan"));
                    }
                    let mut next = Target::symbol(request.to.clone(), target.members().to_vec());
                    if let Some(selector) = target.selector() {
                        next = next.with_selector(selector);
                    }
                    if project_model::resolve(snapshot.core(), &next).is_err() {
                        return Err(app_error("project_model.ref.root_missing"));
                    }
                    vec![ProjectPatch::text(
                        request.path.clone(),
                        request.revision.clone(),
                        request.range.clone(),
                        request.expected.clone(),
                        next.as_braced(),
                    )]
                }
                SemanticRelinkScope::AllReferences => {
                    let repairs =
                        project_model::plan_reference_repair(snapshot.core(), &from, &request.to)
                            .map_err(diagnostic_edit_error)
                            .map_err(AgentEditError::into_app_error)?;
                    let mut plan = RenamePlanFiles::default();
                    for file in &repairs {
                        add_file_text_edits(&mut plan, file, &snapshot)
                            .map_err(AgentEditError::into_app_error)?;
                    }
                    handle
                        .plan_canvas_reference_rename(
                            &workspace,
                            &semantic,
                            &SymbolScope::Global,
                            &from,
                            None,
                            &request.to,
                            &cancel,
                            &mut plan,
                        )
                        .await
                        .map_err(AgentEditError::into_app_error)?;
                    plan.files
                        .into_values()
                        .map(|planned| {
                            let bytes = apply_planned_edits(&planned.observed, &planned.edits)?;
                            Ok(ProjectPatch::write(
                                planned.path,
                                bytes,
                                Some(planned.revision),
                            ))
                        })
                        .collect::<Result<Vec<_>, AppError>>()?
                }
            };
            let transaction = ProjectTransaction::default().with_patches(patches);
            let receipt = handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            Ok(receipt)
        })
        .await
    }

    pub async fn apply_reverse_script_link(
        &self,
        doc_path: WorkspacePath,
        reference_range: Range<usize>,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (_project_id, _workspace, semantic) = handle.transaction_target(None)?;
            let lane = semantic.lane.lock().await;
            let snapshot = semantic.snapshot();
            let files = project_model::plan_reverse_script_link(
                snapshot.core(),
                doc_path.as_str(),
                reference_range,
            )
            .map_err(diagnostic_edit_error)
            .map_err(AgentEditError::into_app_error)?;
            let mut plan = RenamePlanFiles::default();
            for file in &files {
                add_file_text_edits(&mut plan, file, &snapshot)
                    .map_err(AgentEditError::into_app_error)?;
            }
            let patches = plan
                .files
                .into_values()
                .map(|planned| {
                    let bytes = apply_planned_edits(&planned.observed, &planned.edits)?;
                    Ok(ProjectPatch::write(
                        planned.path,
                        bytes,
                        Some(planned.revision),
                    ))
                })
                .collect::<Result<Vec<_>, AppError>>()?;
            let transaction = ProjectTransaction::default().with_patches(patches);
            let receipt = handle.commit_locked(transaction, cancel).await?;
            drop(lane);
            Ok(receipt)
        })
        .await
    }

    pub async fn select_semantic_image_files(&self) -> Result<Option<Vec<PathBuf>>, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle.state().available()?;
            let port = handle
                .0
                .ports
                .dialogs()
                .cloned()
                .ok_or_else(|| app_error("app.port_unavailable"))?;
            let paths = port.select_files().await;
            Ok(paths.map(|paths| {
                paths
                    .into_iter()
                    .filter(|path| is_semantic_image_path(path))
                    .collect()
            }))
        })
        .await
    }

    #[cfg(test)]
    pub(crate) fn semantic_watch_generation(&self) -> Result<u64, AppError> {
        Ok(self.semantic_project()?.watch_generation())
    }

    #[expect(dead_code, reason = "generation wiring consumes this seam")]
    pub(crate) fn semantic_recovery(&self) -> Result<SemanticRecovery, AppError> {
        let (workspace, semantic) = self.semantic_workspace()?;
        Ok(SemanticRecovery::new(workspace, semantic.epoch().clone()))
    }

    #[expect(dead_code, reason = "generation wiring consumes this seam")]
    pub(crate) fn apply_media_facts(
        &self,
        expected_version: u64,
        facts: Vec<project_model::MediaFactResult>,
    ) -> Result<SemanticSnapshotChange, AppError> {
        let semantic = self.semantic_project()?;
        let previous = semantic.snapshot();
        let changed_media: Vec<String> = facts.iter().map(|fact| fact.path().to_owned()).collect();
        let affected = collect_affected_nodes(
            Some(previous.core()),
            previous.core(),
            &[],
            &changed_media,
            false,
        );
        let mut update = SemanticUpdate::new();
        for fact in facts {
            update = update.with_media_facts(fact);
        }
        for node in &affected {
            update = update.without_freshness_input_in(node.scope().clone(), node.id().clone());
        }
        let change = semantic.apply_semantic_update(expected_version, update)?;
        self.publish_snapshot_change(&semantic, &change, Vec::new());
        if !affected.is_empty() {
            let handle = self.clone();
            let epoch = semantic.epoch().clone();
            tokio::spawn(async move {
                if let Err(error) = handle
                    .recompute_freshness_for_nodes(&epoch, affected, &CancellationToken::new())
                    .await
                {
                    logging::warn!(
                        error.code = error.code().as_str(),
                        "app.semantic_freshness_update_failed"
                    );
                }
            });
        }
        Ok(change)
    }

    pub(crate) fn apply_freshness_inputs(
        &self,
        expected_version: u64,
        inputs: Vec<FreshnessInput>,
        removed: Vec<NodeKey>,
    ) -> Result<SemanticSnapshotChange, AppError> {
        let semantic = self.semantic_project()?;
        let mut update = SemanticUpdate::new();
        for input in inputs {
            update = update.with_freshness_input(input);
        }
        for node in removed {
            update = update.without_freshness_input_in(node.scope().clone(), node.id().clone());
        }
        let change = semantic.apply_semantic_update(expected_version, update)?;
        self.publish_snapshot_change(&semantic, &change, Vec::new());
        Ok(change)
    }

    pub(crate) fn apply_freshness_inputs_for_epoch(
        &self,
        epoch: &ProjectEpoch,
        expected_version: u64,
        inputs: Vec<FreshnessInput>,
        removed: Vec<NodeKey>,
    ) -> Result<SemanticSnapshotChange, AppError> {
        let semantic = self.semantic_project()?;
        if semantic.epoch().project() != epoch.project()
            || semantic.epoch().session() != epoch.session()
        {
            return Err(app_error("project_model.stale_plan"));
        }
        self.apply_freshness_inputs(expected_version, inputs, removed)
    }

    pub(crate) async fn recompute_freshness_for_nodes(
        &self,
        epoch: &ProjectEpoch,
        nodes: BTreeSet<NodeKey>,
        cancel: &CancellationToken,
    ) -> Result<(), AppError> {
        const MAX_ATTEMPTS: usize = 8;
        if nodes.is_empty() {
            return Ok(());
        }
        'attempt: for _ in 0..MAX_ATTEMPTS {
            let (workspace, semantic) = self.semantic_workspace()?;
            if semantic.epoch().project() != epoch.project()
                || semantic.epoch().session() != epoch.session()
            {
                return Ok(());
            }
            let scope = self.capture_semantic_scope()?;
            let snapshot = scope.snapshot().clone();
            let project_id = semantic.manifest().id().clone();
            let mut computed = Vec::with_capacity(nodes.len());
            let mut removed = Vec::new();
            for node in &nodes {
                if cancel.is_cancelled() {
                    return Err(app_error("app.cancelled"));
                }
                if snapshot
                    .core()
                    .row_in_scope(node.scope(), node.id().as_str())
                    .is_none_or(|row| row.category() != SymbolCategory::GenerationNode)
                {
                    removed.push(node.clone());
                    continue;
                }
                let binding = crate::adoption_binding::read_adoption_binding(
                    &workspace,
                    &project_id,
                    node,
                    cancel,
                )
                .await?;
                let verification = verify_node_output_against_binding(
                    &workspace,
                    &semantic,
                    node,
                    binding.as_ref().map(|(binding, _)| binding),
                    cancel,
                )
                .await?;
                let compile_state =
                    match self.prepare_semantic_generation(&scope, node, cancel).await {
                        Ok(crate::semantic_run::PreparedSemanticGeneration::Ready(prepared)) => {
                            let fingerprint = prepared.fingerprint().to_owned();
                            if prepared.plan().content_bound() {
                                project_model::NodeCompileState::ready(fingerprint)
                            } else {
                                project_model::NodeCompileState::unbound(fingerprint)
                            }
                        }
                        Err(error) if error.code().as_str() == "project_model.stale_plan" => {
                            continue 'attempt;
                        }
                        Err(error) if error.code().as_str() == "app.cancelled" => {
                            return Err(error);
                        }
                        Ok(crate::semantic_run::PreparedSemanticGeneration::Invalid(_))
                        | Err(_) => {
                            removed.push(node.clone());
                            continue;
                        }
                    };
                let mut input = FreshnessInput::new_in(
                    node.scope().clone(),
                    node.id().clone(),
                    compile_state,
                    verification,
                );
                if let Some((binding, _)) = binding {
                    input = input.with_run_fingerprint(binding.run_fingerprint);
                }
                computed.push(input);
            }
            match self.apply_freshness_inputs_for_epoch(
                epoch,
                snapshot.version(),
                computed,
                removed,
            ) {
                Ok(_) => return Ok(()),
                Err(error) if error.code().as_str() == "project_model.stale_plan" => continue,
                Err(error) => return Err(error),
            }
        }
        logging::debug!("app.semantic_freshness_recompute_gave_up");
        Ok(())
    }

    fn publish_snapshot_change(
        &self,
        semantic: &Arc<SemanticProject>,
        change: &SemanticSnapshotChange,
        paths: Vec<WorkspacePath>,
    ) {
        let mut state = self.state();
        state.emit(AppEvent::SemanticSnapshotChanged {
            project: semantic.epoch().project().clone(),
            version: change.snapshot.version(),
            snapshot: Arc::clone(&change.snapshot),
            paths,
            symbols: change.symbols.clone(),
        });
    }

    pub async fn update_local_project_state<T>(
        &self,
        update: impl FnOnce(&mut ProjectLocalState) -> Result<T, AppError> + Send + 'static,
    ) -> Result<T, AppError>
    where
        T: Send + 'static,
    {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, semantic) = handle.semantic_workspace()?;
            semantic.update_local_state(&workspace, update).await
        })
        .await
    }

    pub async fn update_local_project_state_at<T>(
        &self,
        epoch: ProjectEpoch,
        update: impl FnOnce(&mut ProjectLocalState) -> Result<T, AppError> + Send + 'static,
    ) -> Result<T, AppError>
    where
        T: Send + 'static,
    {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, semantic) = handle.semantic_workspace()?;
            if semantic.epoch() != &epoch {
                return Err(app_error("project_model.stale_plan"));
            }
            let guard_handle = handle.clone();
            let expected = epoch.clone();
            semantic
                .update_local_state_checked(&workspace, update, move || {
                    guard_handle
                        .state()
                        .project()
                        .is_ok_and(|project| project.semantic.epoch() == &expected)
                })
                .await
        })
        .await
    }

    pub async fn refresh_semantic_snapshot(&self) -> Result<u64, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, semantic) = handle.semantic_workspace()?;
            let _lane = semantic.lane.lock().await;
            let change = handle
                .rescan_semantic(&workspace, &semantic, None, None)
                .await?;
            Ok(change
                .map(|change| change.snapshot.version())
                .unwrap_or_else(|| semantic.snapshot().version()))
        })
        .await
    }

    pub async fn open_project_by_id(&self, project_id: &str) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        let project_id = project_id.to_owned();
        self.on_runtime(async move {
            let registry = handle
                .0
                .registry
                .as_ref()
                .ok_or_else(|| app_error("app.settings_unavailable"))?;
            let entries = registry.projects_with_id(&project_id)?;
            let mut last_error = None;
            for entry in entries {
                match handle
                    .open_semantic_project(ProjectLocation::new(entry.directory().to_path_buf()))
                    .await
                {
                    Ok(summary) => return Ok(summary),
                    Err(error) => last_error = Some(error),
                }
            }
            Err(last_error.unwrap_or_else(|| app_error("app.not_found")))
        })
        .await
    }

    pub async fn project_identity_conflicts(
        &self,
        directory: &Path,
    ) -> Result<Vec<PathBuf>, AppError> {
        let handle = self.clone();
        let directory = directory.to_path_buf();
        self.on_runtime(async move {
            let root = WorkspaceRoot::open(&directory).await?;
            let workspace = Workspace::new(root.clone());
            let (manifest, _) = read_manifest(&workspace).await?;
            let Some(registry) = &handle.0.registry else {
                return Ok(Vec::new());
            };
            let mut conflicts = Vec::new();
            for entry in registry.projects_with_id(manifest.id().as_str())? {
                if entry.directory() == directory.as_path() {
                    continue;
                }
                match WorkspaceRoot::open(entry.directory()).await {
                    Ok(candidate) if root.same_directory(&candidate) => {}
                    Ok(_) | Err(_) => conflicts.push(entry.directory().to_path_buf()),
                }
            }
            Ok(conflicts)
        })
        .await
    }

    pub async fn semantic_project_overview(
        &self,
        directory: &Path,
    ) -> Result<SemanticProjectOverview, AppError> {
        let directory = directory.to_path_buf();
        self.on_runtime(async move {
            let root = WorkspaceRoot::open(&directory).await?;
            let workspace = Workspace::new(root);
            let (manifest, _) = read_manifest(&workspace).await?;
            let cover = match manifest.cover() {
                Some(cover) => {
                    let path = WorkspacePath::parse(cover)?;
                    match workspace.stat(&path).await {
                        Ok(Some(info)) if info.entry_type() == EntryType::File => Some(path),
                        Ok(_) | Err(_) => None,
                    }
                }
                None => None,
            };
            Ok(SemanticProjectOverview {
                project_id: manifest.id().as_str().to_owned(),
                name: manifest.name().to_owned(),
                description: manifest.description().map(str::to_owned),
                directory,
                cover,
            })
        })
        .await
    }

    pub async fn create_semantic_project(
        &self,
        request: NewSemanticProject,
    ) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.create_semantic_project_inner(request).await })
            .await
    }

    pub async fn open_semantic_project(
        &self,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .switch_project(location, ProjectOpenMode::Semantic, None)
                .await
        })
        .await
    }

    pub async fn open_semantic_project_as_copy(
        &self,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            handle
                .switch_project(location, ProjectOpenMode::SemanticCopy, None)
                .await
        })
        .await
    }

    pub async fn relocate_semantic_project(
        &self,
        previous: &Path,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        let previous = previous.to_path_buf();
        self.on_runtime(async move { handle.relocate_semantic_inner(&previous, location).await })
            .await
    }

    async fn create_semantic_project_inner(
        &self,
        request: NewSemanticProject,
    ) -> Result<ProjectSummary, AppError> {
        self.state().available()?;
        if request.name.trim().is_empty() {
            return Err(app_error("project_model.invalid_manifest"));
        }
        let root = WorkspaceRoot::open(request.directory()).await?;
        super::project_checks::check_project_location(&self.0, &root)?;
        let workspace = Workspace::new(root.clone());
        let root_path = WorkspacePath::parse("")?;
        if workspace
            .list(&root_path)
            .await?
            .iter()
            .any(|entry| !is_os_metadata_name(entry.path().as_str()))
        {
            return Err(app_error("app.project_not_empty"));
        }
        let id = ProjectId::new();
        let created_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
        let draft = ManifestDraft::new(request.name(), request.creative_defaults().clone())
            .with_description(request.description().map(str::to_owned));
        let manifest =
            ProjectManifest::create(draft, id.clone(), &created_at, env!("CARGO_PKG_VERSION"))
                .map_err(|_| app_error("project_model.invalid_manifest"))?;
        let manifest_bytes = manifest.to_toml().into_bytes();
        let canvas = CanvasDocumentV2::new(
            INITIAL_CANVAS_ID.to_owned(),
            initial_canvas_name(request.creative_defaults().language()),
        )
        .map_err(AppError::from)?;
        let canvas_bytes = canvas.to_bytes().map_err(AppError::from)?;
        let manifest_path = WorkspacePath::parse(MANIFEST_PATH_TEXT)?;
        let canvas_path = WorkspacePath::parse(INITIAL_CANVAS_PATH)?;
        let gitignore_path = WorkspacePath::parse(".gitignore")?;
        let mut created = Vec::new();
        let mut created_directories = Vec::new();
        let preparation: Result<(), AppError> = async {
            for directory in [".openflow", ".openflow/journal"] {
                let path = WorkspacePath::parse(directory)?;
                workspace.create_private_directory(&path).await?;
                created_directories.push(path);
            }
            for directory in PROJECT_DIRECTORIES
                .iter()
                .chain(PROJECT_FILE_DIRECTORIES.iter())
            {
                let path = WorkspacePath::parse(directory)?;
                workspace.create_directory(&path).await?;
                created_directories.push(path);
            }
            let manifest_revision = workspace
                .write(&manifest_path, &manifest_bytes, WriteMode::CreateNew)
                .await?;
            created.push((manifest_path.clone(), manifest_revision));
            let gitignore_revision = workspace
                .write(
                    &gitignore_path,
                    workspace::PROJECT_GITIGNORE.as_bytes(),
                    WriteMode::CreateNew,
                )
                .await?;
            created.push((gitignore_path.clone(), gitignore_revision));
            let canvas_revision = workspace
                .write(&canvas_path, &canvas_bytes, WriteMode::CreateNew)
                .await?;
            created.push((canvas_path.clone(), canvas_revision));
            Ok(())
        }
        .await;
        if let Err(error) = preparation {
            cleanup_created_project(&workspace, &created, &created_directories).await;
            return Err(error);
        }
        let cancel = CancellationToken::new();
        let repository = workspace
            .init_repository(
                RepositoryInit::new().with_entries([
                    manifest_path.clone(),
                    gitignore_path,
                    canvas_path,
                ]),
                &cancel,
            )
            .await;
        if let Err(error) = repository {
            cleanup_created_project(&workspace, &created, &created_directories).await;
            return Err(error.into());
        }
        let summary = self
            .switch_project(
                ProjectLocation::new(root.path().to_path_buf()),
                ProjectOpenMode::Semantic,
                None,
            )
            .await?;
        if let Some(message) = request.message
            && (!message.content().trim().is_empty() || !message.attachments().is_empty())
        {
            self.store_pending_agent_message(message)?;
        }
        logging::info!("app.semantic_project_created");
        Ok(summary)
    }

    async fn relocate_semantic_inner(
        &self,
        previous: &Path,
        location: ProjectLocation,
    ) -> Result<ProjectSummary, AppError> {
        let handle = self.clone();
        let previous = previous.to_path_buf();
        self.on_runtime(async move {
            let canonical_previous = std::fs::canonicalize(&previous).ok().or_else(|| {
                let parent = previous.parent()?;
                let name = previous.file_name()?;
                Some(parent.canonicalize().ok()?.join(name))
            });
            let original_id = {
                let registry = handle
                    .0
                    .registry
                    .as_ref()
                    .ok_or_else(|| app_error("app.settings_unavailable"))?;
                registry
                    .recent()?
                    .into_iter()
                    .find(|entry| {
                        entry.directory() == previous.as_path()
                            || canonical_previous.as_deref() == Some(entry.directory())
                    })
                    .and_then(|entry| entry.project_id().map(str::to_owned))
                    .ok_or_else(|| app_error("app.not_found"))?
            };
            let relocate_from = canonical_previous.unwrap_or_else(|| previous.clone());
            let root = WorkspaceRoot::open(&location.0).await?;
            let workspace = Workspace::new(root.clone());
            check_project_format(&workspace, &CancellationToken::new()).await?;
            let (manifest, _) = read_manifest(&workspace).await?;
            if manifest.id().as_str() != original_id {
                return Err(app_error("app.project_identity_mismatch"));
            }
            let summary = handle
                .switch_project(
                    ProjectLocation::new(root.path().to_path_buf()),
                    ProjectOpenMode::SemanticRelocate,
                    Some(relocate_from),
                )
                .await?;
            Ok(summary)
        })
        .await
    }

    pub(crate) fn semantic_project(&self) -> Result<Arc<SemanticProject>, AppError> {
        let state = self.state();
        let project = state.project()?;
        Ok(Arc::clone(&project.semantic))
    }

    pub(crate) fn semantic_workspace(&self) -> Result<(Workspace, Arc<SemanticProject>), AppError> {
        let state = self.state();
        let project = state.project()?;
        Ok((project.workspace.clone(), Arc::clone(&project.semantic)))
    }

    pub(crate) async fn resolve_semantic_open(
        &self,
        root: &WorkspaceRoot,
        workspace: &Workspace,
        mode: ProjectOpenMode,
    ) -> Result<SemanticOpenPlan, AppError> {
        check_project_format(workspace, &CancellationToken::new()).await?;
        let (manifest, revision) = read_manifest(workspace).await?;
        let registry = self.0.registry.as_ref();
        let mut conflict = None;
        if let Some(registry) = registry {
            for entry in registry.projects_with_id(manifest.id().as_str())? {
                if entry.directory() == root.path() {
                    continue;
                }
                match WorkspaceRoot::open(entry.directory()).await {
                    Ok(candidate) if root.same_directory(&candidate) => {}
                    Ok(_) => conflict = Some(entry.directory().to_path_buf()),
                    Err(WorkspaceError::NotFound) => {
                        conflict = Some(entry.directory().to_path_buf())
                    }
                    Err(_) => conflict = Some(entry.directory().to_path_buf()),
                }
                if conflict.is_some() {
                    break;
                }
            }
        }
        match mode {
            ProjectOpenMode::Semantic => {
                if conflict.is_some() {
                    return Err(app_error("app.project_identity_conflict"));
                }
                Ok(SemanticOpenPlan {
                    manifest,
                    revision,
                    copy: false,
                    skip_recovery: false,
                    relocate_from: None,
                })
            }
            ProjectOpenMode::SemanticCopy => Ok(SemanticOpenPlan {
                manifest,
                revision,
                copy: conflict.is_some(),
                skip_recovery: false,
                relocate_from: None,
            }),
            ProjectOpenMode::SemanticRelocate => Ok(SemanticOpenPlan {
                manifest,
                revision,
                copy: false,
                skip_recovery: false,
                relocate_from: None,
            }),
        }
    }

    pub(crate) async fn rewrite_copy_identity(
        &self,
        workspace: &Workspace,
        mut plan: SemanticOpenPlan,
    ) -> Result<SemanticOpenPlan, AppError> {
        if !plan.copy {
            return Ok(plan);
        }
        let journal = WorkspacePath::parse(".openflow/journal")?;
        match workspace.list(&journal).await {
            Ok(entries) if !entries.is_empty() => {
                return Err(app_error("project_model.recovery_required"));
            }
            Ok(_) | Err(WorkspaceError::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
        let manifest_path = WorkspacePath::parse(MANIFEST_PATH_TEXT)?;
        let bytes = manifest_with_id(&plan.manifest, ProjectId::new())?;
        let content = workspace
            .read(&manifest_path, &CancellationToken::new())
            .await?;
        let entry = content.entry_key().clone();
        let (_, current) = content.into_parts();
        if current != plan.revision {
            return Err(app_error("project_model.revision_conflict"));
        }
        workspace
            .write_checked(
                &manifest_path,
                &bytes,
                WriteMode::Overwrite {
                    expected: Some(plan.revision.clone()),
                },
                &entry,
            )
            .await?;
        let text =
            std::str::from_utf8(&bytes).map_err(|_| app_error("project_model.invalid_manifest"))?;
        let parsed = parse_manifest(text, FileRevision::from_bytes(&bytes).as_str());
        let (Some(manifest), _) = parsed.into_parts() else {
            return Err(app_error("project_model.invalid_manifest"));
        };
        plan.manifest = manifest;
        plan.revision = FileRevision::from_bytes(&bytes);
        plan.copy = false;
        plan.skip_recovery = true;
        Ok(plan)
    }

    pub(crate) async fn prepare_semantic_project(
        &self,
        root: &WorkspaceRoot,
        workspace: &Workspace,
        plan: SemanticOpenPlan,
        epoch: ProjectEpoch,
    ) -> Result<SemanticOpen, AppError> {
        require_repository(workspace).await?;
        let (_, current_revision) = read_manifest(workspace).await?;
        if current_revision != plan.revision {
            return Err(app_error("project_model.revision_conflict"));
        }
        crate::scratch::sweep_scratch_sessions(
            workspace,
            SystemTime::now(),
            crate::scratch::SCRATCH_SESSION_MAX_AGE,
            &CancellationToken::new(),
        )
        .await;
        let runtime_session = epoch.session();
        let mut opened = if plan.skip_recovery {
            let (manifest, _) = read_manifest(workspace).await?;
            SemanticProject::open(workspace, manifest, epoch).await?
        } else {
            SemanticRecovery::new(workspace.clone(), epoch)
                .recover()
                .await?
        };
        let (recovered_project_id, recovered_project_name) = opened.project.manifest_summary();
        opened.recovered_tasks = crate::media_generation::recover_semantic_generation_snapshots(
            workspace,
            recovered_project_id.as_str(),
            &recovered_project_name,
            runtime_session,
        )
        .await;
        if let Some(registry) = &self.0.registry {
            let result = registry
                .register_with_id(
                    root,
                    opened.project.project_id().as_str(),
                    Some(&opened.project.manifest_summary().1),
                    plan.relocate_from.as_deref(),
                )
                .await;
            if let Err(WorkspaceError::Conflict) = result
                && let Some(settings) = &self.0.settings
            {
                settings.reload().await?;
                registry
                    .register_with_id(
                        root,
                        opened.project.project_id().as_str(),
                        Some(&opened.project.manifest_summary().1),
                        plan.relocate_from.as_deref(),
                    )
                    .await?;
            } else {
                result?;
            }
        }
        if let Err(error) = self.purge_expired_trash(workspace, &opened.project).await {
            logging::warn!(
                error.code = %error.code(),
                "app.project_trash_expiry_failed_on_open"
            );
        }
        opened.project.history.start_monitor(
            Arc::downgrade(&self.0),
            opened.project.epoch().project().clone(),
        );
        Ok(opened)
    }

    pub(crate) async fn semantic_watch(&self, change: &WorkspaceChange) -> Result<(), AppError> {
        let batch = crate::watcher::CoalescedWatchBatch::from_single(change);
        self.semantic_watch_batch_inner(None, &batch).await
    }

    pub(crate) async fn semantic_watch_batch_for_project(
        &self,
        project_id: u64,
        batch: &crate::watcher::CoalescedWatchBatch,
    ) -> Result<(), AppError> {
        self.semantic_watch_batch_inner(Some(project_id), batch)
            .await
    }

    async fn semantic_watch_batch_inner(
        &self,
        expected_project_id: Option<u64>,
        batch: &crate::watcher::CoalescedWatchBatch,
    ) -> Result<(), AppError> {
        let (workspace, semantic, watch_metrics) = {
            let state = self.state();
            let Some(project) = state.project.as_ref() else {
                return Ok(());
            };
            if expected_project_id.is_some_and(|expected| project.id != expected) {
                return Ok(());
            }
            (
                project.workspace.clone(),
                Arc::clone(&project.semantic),
                Arc::clone(&project.watch_metrics),
            )
        };
        let _lane = semantic.lane.lock().await;
        {
            let state = self.state();
            let active = state.project.as_ref().is_some_and(|project| {
                expected_project_id.is_none_or(|expected| project.id == expected)
                    && Arc::ptr_eq(&project.semantic, &semantic)
            });
            if !active {
                return Ok(());
            }
        }
        semantic.history.note_activity();
        if batch.rescan_required {
            semantic.forget_all_file_revisions();
            semantic.bump_watch_generation();
            let updated = self
                .rescan_semantic(&workspace, &semantic, None, Some(watch_metrics.as_ref()))
                .await?;
            if updated.is_none() {
                let change = semantic.touch_snapshot();
                watch_metrics.record_semantic_publish();
                self.publish_snapshot_change(&semantic, &change, Vec::new());
            }
            return Ok(());
        }

        let mut known_sources: Option<Vec<String>> = None;
        let mut seen_source_paths = BTreeSet::new();
        let mut source_paths = Vec::new();
        let mut seen_media_paths = BTreeSet::new();
        let mut media_paths = Vec::new();

        for path in &batch.paths {
            let watch_state = match workspace.stat(path).await {
                Ok(Some(info)) if info.entry_type() == EntryType::Directory => {
                    semantic.forget_file_revisions_below(path);
                    PathWatchState::Directory
                }
                Ok(Some(info)) => {
                    semantic.forget_stale_file_revision(path, Some(&info));
                    PathWatchState::File
                }
                Ok(None) | Err(WorkspaceError::NotFound) => {
                    semantic.forget_file_revisions_below(path);
                    PathWatchState::Missing
                }
                Err(error) => {
                    watch_metrics.record_isolated_read_error();
                    logging::warn!(
                        error.code = %AppError::from(error).code(),
                        path = %path.as_str(),
                        "app.semantic_snapshot_watch_refresh_failed"
                    );
                    continue;
                }
            };
            match watch_state {
                PathWatchState::Directory => {
                    let known = known_sources.get_or_insert_with(|| {
                        semantic
                            .snapshot_state()
                            .sources
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>()
                    });
                    match source_paths_below(&workspace, known, path).await {
                        Ok(paths) => {
                            for candidate in paths {
                                if seen_source_paths.insert(candidate.as_str().to_owned()) {
                                    source_paths.push(candidate);
                                }
                            }
                        }
                        Err(error) => {
                            watch_metrics.record_isolated_read_error();
                            logging::warn!(
                                error.code = %error.code(),
                                path = %path.as_str(),
                                "app.semantic_snapshot_watch_refresh_failed"
                            );
                        }
                    }
                }
                PathWatchState::File => {
                    if source_kind(path).is_some() {
                        if seen_source_paths.insert(path.as_str().to_owned()) {
                            source_paths.push(path.clone());
                        }
                    } else if is_media_path(path)
                        && seen_media_paths.insert(path.as_str().to_owned())
                    {
                        media_paths.push(path.clone());
                    }
                }
                PathWatchState::Missing => {
                    if source_kind(path).is_some() {
                        if seen_source_paths.insert(path.as_str().to_owned()) {
                            source_paths.push(path.clone());
                        }
                    } else {
                        let known = known_sources.get_or_insert_with(|| {
                            semantic
                                .snapshot_state()
                                .sources
                                .keys()
                                .cloned()
                                .collect::<Vec<_>>()
                        });
                        match source_paths_below(&workspace, known, path).await {
                            Ok(paths) if !paths.is_empty() => {
                                for candidate in paths {
                                    if seen_source_paths.insert(candidate.as_str().to_owned()) {
                                        source_paths.push(candidate);
                                    }
                                }
                            }
                            Ok(_) => {
                                if is_media_path(path)
                                    && seen_media_paths.insert(path.as_str().to_owned())
                                {
                                    media_paths.push(path.clone());
                                }
                            }
                            Err(error) => {
                                watch_metrics.record_isolated_read_error();
                                logging::warn!(
                                    error.code = %error.code(),
                                    path = %path.as_str(),
                                    "app.semantic_snapshot_watch_refresh_failed"
                                );
                            }
                        }
                    }
                }
            }
        }

        if !source_paths.is_empty() {
            self.rescan_semantic(
                &workspace,
                &semantic,
                Some(source_paths),
                Some(watch_metrics.as_ref()),
            )
            .await?;
        }
        if !media_paths.is_empty() {
            self.handle_media_watch_changes(&semantic, &media_paths, Some(watch_metrics.as_ref()));
        }
        Ok(())
    }

    fn handle_media_watch_changes(
        &self,
        semantic: &Arc<SemanticProject>,
        paths: &[WorkspacePath],
        watch_metrics: Option<&crate::watcher::WatchBatchCounters>,
    ) {
        let change = semantic.touch_snapshot_with_invalidated_media_paths(paths);
        let recompute_nodes = change.invalidated.clone();
        if let Some(metrics) = watch_metrics {
            metrics.record_semantic_publish();
        }
        self.publish_snapshot_change(semantic, &change, paths.to_vec());
        if !recompute_nodes.is_empty() {
            let handle = self.clone();
            let epoch = semantic.epoch().clone();
            tokio::spawn(async move {
                if let Err(error) = handle
                    .recompute_freshness_for_nodes(
                        &epoch,
                        recompute_nodes,
                        &CancellationToken::new(),
                    )
                    .await
                {
                    logging::warn!(
                        error.code = error.code().as_str(),
                        "app.semantic_freshness_update_failed"
                    );
                }
            });
        }
    }

    async fn rescan_semantic(
        &self,
        workspace: &Workspace,
        semantic: &Arc<SemanticProject>,
        paths: Option<Vec<WorkspacePath>>,
        watch_metrics: Option<&crate::watcher::WatchBatchCounters>,
    ) -> Result<Option<SemanticSnapshotChange>, AppError> {
        let cancel = CancellationToken::new();
        let previous = semantic.snapshot_state();
        let full_scan = paths.is_none();
        let candidates = match paths {
            Some(paths) => paths,
            None => discover_paths(workspace).await?,
        };
        let mut removed = Vec::new();
        let mut updates = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for path in candidates {
            let Some(kind) = source_kind(&path) else {
                continue;
            };
            seen.insert(path.as_str().to_owned());
            let read_result = match workspace.read(&path, &cancel).await {
                Ok(content) => Ok(content),
                Err(WorkspaceError::NotFound) => Err(WorkspaceError::NotFound),
                Err(_) => workspace.read(&path, &cancel).await,
            };
            match read_result {
                Ok(content) => {
                    let (bytes, revision) = content.into_parts();
                    let same = previous
                        .sources
                        .get(path.as_str())
                        .is_some_and(|source| source.revision == revision);
                    if !same {
                        updates.push(SemanticSourceInput::new(
                            path,
                            kind,
                            revision,
                            Arc::from(bytes),
                        ));
                    }
                }
                Err(WorkspaceError::NotFound) => {
                    if previous.sources.contains_key(path.as_str()) {
                        removed.push(path);
                    }
                }
                Err(error) => {
                    if let Some(metrics) = watch_metrics {
                        metrics.record_isolated_read_error();
                    }
                    logging::warn!(
                        error.code = %AppError::from(error).code(),
                        path = %path.as_str(),
                        "app.semantic_snapshot_watch_refresh_failed"
                    );
                }
            }
        }
        if full_scan {
            for path in previous.sources.keys() {
                if !seen.contains(path)
                    && let Ok(parsed) = WorkspacePath::parse(path)
                {
                    removed.push(parsed);
                }
            }
        }
        let update_paths = updates
            .iter()
            .map(|source| source.path.clone())
            .collect::<Vec<_>>();
        let updated =
            crate::perf::block_cpu_work(|| semantic.apply_source_changes(&removed, updates))?;
        if let Some(change) = &updated {
            let mut changed_paths = removed;
            changed_paths.extend(update_paths);
            let recompute_nodes = change.invalidated.clone();
            if let Some(metrics) = watch_metrics {
                metrics.record_semantic_publish();
            }
            self.publish_snapshot_change(semantic, change, changed_paths);
            if !recompute_nodes.is_empty() {
                let handle = self.clone();
                let epoch = semantic.epoch().clone();
                tokio::spawn(async move {
                    if let Err(error) = handle
                        .recompute_freshness_for_nodes(
                            &epoch,
                            recompute_nodes,
                            &CancellationToken::new(),
                        )
                        .await
                    {
                        logging::warn!(
                            error.code = error.code().as_str(),
                            "app.semantic_freshness_update_failed"
                        );
                    }
                });
            }
        }
        Ok(updated)
    }
    pub async fn rename_symbol(
        &self,
        from: RenameSubject,
        to: SymbolId,
        cancel: CancellationToken,
    ) -> Result<TransactionReceipt, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let epoch = handle.project_epoch()?;
            let request = SemanticRenameRequest::rename(from, to);
            let (receipt, _) = handle
                .rename_inner(epoch, request, None, cancel)
                .await
                .map_err(AgentEditError::into_app_error)?;
            Ok(receipt)
        })
        .await
    }

    pub async fn rename_for_agent(
        &self,
        epoch: ProjectEpoch,
        turn: AgentTurnKey,
        request: SemanticRenameRequest,
        cancel: CancellationToken,
    ) -> Result<(TransactionReceipt, Arc<SemanticSnapshot>), AgentEditError> {
        let handle = self.clone();
        match self
            .on_runtime(async move {
                Ok(handle
                    .rename_inner(epoch, request, Some(turn), cancel)
                    .await)
            })
            .await
        {
            Ok(result) => result,
            Err(error) => Err(AgentEditError::Error(error)),
        }
    }

    async fn rename_inner(
        &self,
        epoch: ProjectEpoch,
        request: SemanticRenameRequest,
        turn: Option<AgentTurnKey>,
        cancel: CancellationToken,
    ) -> Result<(TransactionReceipt, Arc<SemanticSnapshot>), AgentEditError> {
        let (project_id, workspace, semantic) = self
            .transaction_target(Some(&epoch))
            .map_err(AgentEditError::from)?;
        let mut lane = Some(semantic.lane.lock().await);
        self.validate_epoch(&semantic, Some(&epoch))
            .map_err(AgentEditError::from)?;
        if semantic.identity_changed() {
            return Err(AgentEditError::Error(app_error(
                "project_model.manifest.identity_changed",
            )));
        }
        let snapshot = semantic.snapshot();
        let generation = semantic.watch_generation();
        let directory_before = workspace
            .directory_manifest(&cancel)
            .await
            .map_err(AgentEditError::from)?;
        let mut plan = RenamePlanFiles::default();
        let ctx = RenamePlanContext {
            workspace: &workspace,
            semantic: &semantic,
            snapshot: &snapshot,
            cancel: &cancel,
        };
        match &request {
            SemanticRenameRequest::Rename { from, to } => {
                self.plan_rename_subject(&ctx, from, to, &mut plan).await?;
            }
            SemanticRenameRequest::RepairLast { path, revision } => {
                self.plan_repair_last(&ctx, path, revision, &mut plan)
                    .await?;
            }
        }
        let patches = plan
            .into_patches(&workspace, &cancel)
            .await
            .map_err(AgentEditError::from)?;
        self.verify_planned_patches_current(&workspace, &patches, &cancel)
            .await?;
        self.verify_rename_coverage(&workspace, &semantic, &snapshot, &cancel)
            .await?;
        let directory_after = workspace
            .directory_manifest(&cancel)
            .await
            .map_err(AgentEditError::from)?;
        if directory_before.digest() != directory_after.digest()
            || generation != semantic.watch_generation()
        {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        }
        if let Some(turn) = &turn
            && !semantic.agent_turn_checkpointed(turn)
        {
            drop(lane.take());
            self.checkpoint_before_agent_edit(epoch.clone(), cancel.clone())
                .await
                .map_err(AgentEditError::Error)?;
            semantic.mark_agent_turn_checkpointed(turn);
            lane = Some(semantic.lane.lock().await);
            self.validate_epoch(&semantic, Some(&epoch))
                .map_err(AgentEditError::from)?;
            if semantic.identity_changed() {
                return Err(AgentEditError::Error(app_error(
                    "project_model.manifest.identity_changed",
                )));
            }
            self.verify_planned_patches_current(&workspace, &patches, &cancel)
                .await?;
            self.verify_rename_coverage(&workspace, &semantic, &snapshot, &cancel)
                .await?;
            let directory_rechecked = workspace
                .directory_manifest(&cancel)
                .await
                .map_err(AgentEditError::from)?;
            if directory_rechecked.digest() != directory_before.digest()
                || generation != semantic.watch_generation()
            {
                return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
            }
        }
        let history = if turn.is_some() {
            crate::project_transaction::HistoryOutcome::Agent
        } else {
            crate::project_transaction::HistoryOutcome::Record
        };
        let result = self
            .publish_planned_patches(
                project_id,
                &workspace,
                &semantic,
                patches,
                &cancel,
                history,
                turn.as_ref(),
            )
            .await?;
        let rename_scope = match &request {
            SemanticRenameRequest::Rename { from, .. } => rename_scope(snapshot.core(), from),
            SemanticRenameRequest::RepairLast { path, .. } => {
                project_model::classify_project_path(path.as_str()).0
            }
        };
        let rekey = match &request {
            SemanticRenameRequest::Rename {
                from,
                to,
            } => {
                let target = match from {
                    RenameSubject::Reference(target)
                    | RenameSubject::ScopedReference { target, .. } => Some(target),
                    RenameSubject::Canvas(_) => None,
                    _ => None,
                };
                let root = target.and_then(|target| {
                    target.root().filter(|root| {
                        target.members().is_empty()
                            && *root != to
                            && snapshot
                                .core()
                                .row_in_scope(&rename_scope, root.as_str())
                                .is_some_and(|row| {
                                    row.category() == project_model::SymbolCategory::GenerationNode
                                })
                    })
                });
                root.map(|root| (root.clone(), to.clone()))
            }
            SemanticRenameRequest::RepairLast { path, .. } => {
                let evidence = semantic.repair_evidence(path);
                let pair = evidence.and_then(|evidence| {
                    let old = root_identity(path, &evidence.before)?;
                    let new = root_identity(path, &evidence.after)?;
                    if old == new {
                        return None;
                    }
                    Some((old, new))
                });
                if source_kind(path) == Some(SemanticSourceKind::Node) {
                    pair
                } else {
                    None
                }
            }
        };
        let prompt_help_move = match &request {
            SemanticRenameRequest::Rename { from, to } => {
                let target = match from {
                    RenameSubject::Reference(target)
                    | RenameSubject::ScopedReference { target, .. } => Some(target),
                    RenameSubject::Canvas(_) => None,
                    _ => None,
                };
                target.filter(|target| target.members().is_empty()).and_then(|target| {
                    target.root().filter(|root| {
                        *root != to
                            && snapshot
                                .core()
                                .row_in_scope(&rename_scope, root.as_str())
                                .is_some_and(|row| {
                                    row.category() == project_model::SymbolCategory::GenerationNode
                                })
                    })
                }).map(|root| (root.clone(), to.clone()))
            }
            SemanticRenameRequest::RepairLast { .. } => None,
        };
        if let Some((from, to)) = rekey {
            let from_key = NodeKey::new(rename_scope.clone(), from);
            let to_key = NodeKey::new(rename_scope, to);
            crate::media_generation::rekey_generation_ownership(
                &workspace,
                &self.0.media,
                epoch.project(),
                &from_key,
                &to_key,
                &cancel,
            )
            .await
            .map_err(AgentEditError::from)?;
        }
        drop(lane);
        if let Some((from, to)) = prompt_help_move
            && let Err(error) = self
                .rename_prompt_help_session_in_runtime(&from, &to)
                .await
        {
            logging::warn!(
                error.code = %error.code(),
                "app.prompt_help_session_rename_failed"
            );
        }
        if let SemanticRenameRequest::Rename {
            from: RenameSubject::Canvas(canvas),
            to,
        } = &request
            && let Err(error) = semantic
                .update_local_state(&workspace, |state| {
                    state.rename_canvas(canvas.as_str(), to.as_str());
                    Ok(())
                })
                .await
        {
            logging::warn!(
                error.code = %error.code(),
                "app.canvas_local_state_rekey_failed"
            );
        }
        Ok(result)
    }

    async fn plan_rename_subject(
        &self,
        ctx: &RenamePlanContext<'_>,
        from: &RenameSubject,
        to: &SymbolId,
        plan: &mut RenamePlanFiles,
    ) -> Result<(), AgentEditError> {
        let RenamePlanContext {
            workspace,
            semantic,
            snapshot,
            cancel,
        } = *ctx;
        match from {
            RenameSubject::Canvas(canvas) => self.plan_canvas_rename(ctx, canvas, to, plan).await,
            RenameSubject::Reference(target)
            | RenameSubject::ScopedReference { target, .. } => {
                let scope = rename_scope(snapshot.core(), from);
                let root = target.root().cloned().ok_or_else(|| {
                    AgentEditError::Error(app_error("project_model.ref.root_missing"))
                })?;
                if target.members().is_empty() && &root == to {
                    return Err(AgentEditError::Error(app_error(
                        "project_model.invalid_schema",
                    )));
                }
                let rename_plan = project_model::plan_rename_in(snapshot.core(), &scope, from, to)
                    .map_err(diagnostic_edit_error)?;
                for file in rename_plan.files() {
                    add_file_text_edits(plan, file, snapshot)?;
                }
                if target.members().is_empty() {
                    let definition = snapshot
                        .core()
                        .row_in_scope(&scope, root.as_str())
                        .ok_or_else(|| {
                            AgentEditError::Error(app_error("project_model.ref.root_missing"))
                        })?;
                    let old_path =
                        WorkspacePath::parse(definition.file()).map_err(AgentEditError::from)?;
                    let new_path = renamed_path(&old_path, to).ok_or_else(|| {
                        AgentEditError::Error(app_error("project_model.invalid_schema"))
                    })?;
                    if semantic.source_revision(&new_path).is_some()
                        || workspace
                            .stat(&new_path)
                            .await
                            .map_err(AgentEditError::from)?
                            .is_some()
                    {
                        return Err(AgentEditError::Error(app_error(
                            "project_model.duplicate_id",
                        )));
                    }
                    plan.moves.insert(old_path.as_str().to_owned(), new_path);
                    self.plan_result_moves(workspace, semantic, &scope, &root, to, cancel, plan)
                        .await?;
                    self.plan_canvas_reference_rename(
                        workspace, semantic, &scope, &root, None, to, cancel, plan,
                    )
                    .await?;
                } else {
                    self.plan_canvas_reference_rename(
                        workspace,
                        semantic,
                        &scope,
                        &root,
                        Some(target.members()),
                        to,
                        cancel,
                        plan,
                    )
                    .await?;
                }
                Ok(())
            }
            _ => Err(AgentEditError::Error(app_error(
                "project_model.invalid_schema",
            ))),
        }
    }

    async fn plan_canvas_rename(
        &self,
        ctx: &RenamePlanContext<'_>,
        canvas: &SymbolId,
        to: &SymbolId,
        plan: &mut RenamePlanFiles,
    ) -> Result<(), AgentEditError> {
        let RenamePlanContext {
            workspace,
            semantic,
            cancel,
            ..
        } = *ctx;
        if to.is_base_variant() {
            return Err(AgentEditError::Error(app_error(
                "project_model.invalid_schema",
            )));
        }
        let mut found: Option<(WorkspacePath, FileRevision, Arc<[u8]>)> = None;
        for path in source_paths(semantic) {
            if source_kind(&path) != Some(SemanticSourceKind::Canvas) {
                continue;
            }
            let content = workspace
                .read(&path, cancel)
                .await
                .map_err(AgentEditError::from)?;
            let (bytes, revision) = content.into_parts();
            if semantic.source_revision(&path).as_ref() != Some(&revision) {
                return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
            }
            let document = match CanvasDocumentV2::parse(&bytes) {
                Ok(document) => document,
                Err(error) => {
                    return Err(AgentEditError::Error(error.into()));
                }
            };
            if document.id() == to.as_str() {
                return Err(AgentEditError::Error(app_error(
                    "project_model.duplicate_id",
                )));
            }
            if document.id() == canvas.as_str() {
                if found.is_some() {
                    return Err(AgentEditError::Error(app_error(
                        "project_model.duplicate_id",
                    )));
                }
                found = Some((path, revision, Arc::from(bytes)));
            }
        }
        let Some((path, revision, observed)) = found else {
            return Err(AgentEditError::Error(app_error(
                "project_model.ref.root_missing",
            )));
        };
        let new_path = crate::semantic_canvas::canvas_path_for_id(to)
            .map_err(AgentEditError::from)?;
        if semantic.source_revision(&new_path).is_some()
            || workspace
                .stat(&new_path)
                .await
                .map_err(AgentEditError::from)?
                .is_some()
        {
            return Err(AgentEditError::Error(app_error(
                "project_model.duplicate_id",
            )));
        }
        let tokens = json_value_tokens(&observed);
        let root_object = observed.iter().position(|byte| *byte == b'{');
        let mut edits = Vec::new();
        for token in &tokens {
            if token.key.as_deref() != Some("id")
                || token.value != canvas.as_str()
                || token.object != root_object
            {
                continue;
            }
            edits.push((token.range.clone(), to.as_str().to_owned()));
            break;
        }
        if edits.is_empty() {
            return Err(AgentEditError::Error(app_error(
                "project_model.invalid_schema",
            )));
        }
        let old_directory = path
            .as_str()
            .rsplit_once('/')
            .map(|(directory, _)| directory)
            .ok_or_else(|| AgentEditError::Error(app_error("project_model.invalid_schema")))?;
        let new_directory = format!("canvases/{to}");
        let directory_path = WorkspacePath::parse(old_directory).map_err(AgentEditError::from)?;
        let files = directory_files(workspace, &directory_path, cancel)
            .await
            .map_err(AgentEditError::from)?;
        for file in files {
            let relative = file
                .as_str()
                .strip_prefix(&format!("{old_directory}/"))
                .ok_or_else(|| AgentEditError::Error(app_error("project_model.invalid_schema")))?
                .to_owned();
            let target = WorkspacePath::parse(&format!("{new_directory}/{relative}"))
                .map_err(AgentEditError::from)?;
            if workspace
                .stat(&target)
                .await
                .map_err(AgentEditError::from)?
                .is_some()
            {
                return Err(AgentEditError::Error(app_error(
                    "project_model.duplicate_id",
                )));
            }
            if file == path {
                plan.files.insert(
                    path.as_str().to_owned(),
                    PlannedFile {
                        path: path.clone(),
                        revision: revision.clone(),
                        observed: Arc::clone(&observed),
                        edits: edits.clone(),
                    },
                );
            }
            plan.moves.insert(file.as_str().to_owned(), target);
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "rename planning threads the live project state"
    )]
    async fn plan_canvas_reference_rename(
        &self,
        workspace: &Workspace,
        semantic: &Arc<SemanticProject>,
        scope: &SymbolScope,
        root: &SymbolId,
        member_prefix: Option<&[SymbolId]>,
        to: &SymbolId,
        cancel: &CancellationToken,
        plan: &mut RenamePlanFiles,
    ) -> Result<(), AgentEditError> {
        for path in source_paths(semantic) {
            if source_kind(&path) != Some(SemanticSourceKind::Canvas) {
                continue;
            }
            if !scope.is_global()
                && crate::semantic_canvas::canvas_scope(&path).as_ref() != Some(scope)
            {
                continue;
            }
            let content = workspace
                .read(&path, cancel)
                .await
                .map_err(AgentEditError::from)?;
            let (bytes, revision) = content.into_parts();
            if semantic.source_revision(&path).as_ref() != Some(&revision) {
                return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
            }
            if let Err(error) = CanvasDocumentV2::parse(&bytes) {
                return Err(AgentEditError::Error(error.into()));
            }
            let tokens = json_value_tokens(&bytes);
            let mut targets: BTreeMap<usize, String> = BTreeMap::new();
            for token in &tokens {
                if token.key.as_deref() == Some("target")
                    && let Some(object) = token.object
                {
                    targets.insert(object, token.value.clone());
                }
            }
            let mut edits = Vec::new();
            for token in &tokens {
                match token.key.as_deref() {
                    Some("target") => {
                        if let Some(replacement) =
                            rename_reference_value(&token.value, root, member_prefix, to)
                        {
                            edits.push((token.range.clone(), replacement));
                        }
                    }
                    Some("activeVariant") => {
                        let Some(prefix) = member_prefix else {
                            continue;
                        };
                        let Some(member) = prefix.last() else {
                            continue;
                        };
                        if token.value != member.as_str() {
                            continue;
                        }
                        let data_object = token
                            .parent_object
                            .filter(|parent| targets.contains_key(parent))
                            .or_else(|| token.object.filter(|object| targets.contains_key(object)));
                        let Some(target) = data_object.and_then(|object| targets.get(&object))
                        else {
                            continue;
                        };
                        if reference_matches_member(target, root, prefix) {
                            edits.push((token.range.clone(), to.as_str().to_owned()));
                        }
                    }
                    Some(_) | None => {}
                }
            }
            if edits.is_empty() {
                continue;
            }
            let entry = plan.files.entry(path.as_str().to_owned());
            match entry {
                std::collections::btree_map::Entry::Occupied(mut occupied) => {
                    occupied.get_mut().edits.extend(edits);
                }
                std::collections::btree_map::Entry::Vacant(vacant) => {
                    vacant.insert(PlannedFile {
                        path,
                        revision,
                        observed: Arc::from(bytes),
                        edits,
                    });
                }
            }
        }
        Ok(())
    }

    async fn plan_result_moves(
        &self,
        workspace: &Workspace,
        semantic: &Arc<SemanticProject>,
        scope: &SymbolScope,
        root: &SymbolId,
        to: &SymbolId,
        cancel: &CancellationToken,
        plan: &mut RenamePlanFiles,
    ) -> Result<(), AgentEditError> {
        for path in source_paths(semantic) {
            if source_kind(&path) != Some(SemanticSourceKind::Output) {
                continue;
            }
            if crate::semantic_canvas::node_key_for_path(&path)
                .is_none_or(|key| key.scope() != scope)
            {
                continue;
            }
            let stem = path
                .as_str()
                .rsplit('/')
                .next()
                .and_then(|name| name.rsplit_once('.'))
                .map(|(stem, _)| stem);
            if stem != Some(root.as_str()) {
                continue;
            }
            let content = workspace
                .read(&path, cancel)
                .await
                .map_err(AgentEditError::from)?;
            let (bytes, revision) = content.into_parts();
            if semantic.source_revision(&path).as_ref() != Some(&revision) {
                return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
            }
            let new_path = renamed_path(&path, to)
                .ok_or_else(|| AgentEditError::Error(app_error("project_model.invalid_schema")))?;
            if snapshot_has_path(semantic, &new_path) {
                return Err(AgentEditError::Error(app_error(
                    "project_model.duplicate_id",
                )));
            }
            let mut edits = Vec::new();
            if path.as_str().ends_with(".json") {
                for token in json_value_tokens(&bytes) {
                    if token.key.as_deref() == Some("node") && token.value == root.as_str() {
                        edits.push((token.range.clone(), to.as_str().to_owned()));
                        break;
                    }
                }
            }
            plan.files.insert(
                path.as_str().to_owned(),
                PlannedFile {
                    path: path.clone(),
                    revision,
                    observed: Arc::from(bytes),
                    edits,
                },
            );
            plan.moves.insert(path.as_str().to_owned(), new_path);
            plan.trusted_moves.insert(path.as_str().to_owned());
        }
        Ok(())
    }

    async fn plan_repair_last(
        &self,
        ctx: &RenamePlanContext<'_>,
        path: &WorkspacePath,
        revision: &FileRevision,
        plan: &mut RenamePlanFiles,
    ) -> Result<(), AgentEditError> {
        let RenamePlanContext {
            workspace,
            semantic,
            snapshot,
            cancel,
        } = *ctx;
        let evidence = semantic
            .repair_evidence(path)
            .ok_or_else(|| AgentEditError::Error(app_error("project_model.stale_plan")))?;
        if &evidence.after_revision != revision
            || evidence.before_revision == evidence.after_revision
        {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        }
        let category = source_kind(path)
            .ok_or_else(|| AgentEditError::Error(app_error("project_model.invalid_schema")))?;
        let old_root = root_identity(path, &evidence.before)
            .ok_or_else(|| AgentEditError::Error(app_error("project_model.invalid_schema")))?;
        let new_root = root_identity(path, &evidence.after)
            .ok_or_else(|| AgentEditError::Error(app_error("project_model.invalid_schema")))?;
        if old_root == new_root {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        }
        let Some(before_text) = std::str::from_utf8(&evidence.before).ok() else {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        };
        let Some(after_text) = std::str::from_utf8(&evidence.after).ok() else {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        };
        let (prefix, suffix) = common_edges(before_text, after_text);
        let before_end = before_text.len().saturating_sub(suffix);
        let after_end = after_text.len().saturating_sub(suffix);
        let Some(old_range) =
            identifier_at_change(before_text, old_root.as_str(), prefix, before_end)
        else {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        };
        let Some(new_range) =
            identifier_at_change(after_text, new_root.as_str(), prefix, after_end)
        else {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        };
        if before_text.get(old_range.clone()) != Some(old_root.as_str())
            || after_text.get(new_range.clone()) != Some(new_root.as_str())
            || before_text.get(..old_range.start) != after_text.get(..new_range.start)
            || before_text.get(old_range.end..) != after_text.get(new_range.end..)
        {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        }
        let content = workspace
            .read(path, cancel)
            .await
            .map_err(AgentEditError::from)?;
        let (current, current_revision) = content.into_parts();
        if current_revision != evidence.after_revision || current != evidence.after.as_ref() {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        }
        let scope = project_model::classify_project_path(path.as_str()).0;
        let repairs = project_model::plan_reference_repair_in(
            snapshot.core(),
            &scope,
            &old_root,
            &new_root,
        )
        .map_err(diagnostic_edit_error)?;
        for file in &repairs {
            add_file_text_edits(plan, file, snapshot)?;
        }
        self.plan_canvas_reference_rename(
            workspace, semantic, &scope, &old_root, None, &new_root, cancel, plan,
        )
        .await?;
        if category == SemanticSourceKind::Node {
            self.plan_result_moves(workspace, semantic, &scope, &old_root, &new_root, cancel, plan)
                .await?;
        }
        let new_path = renamed_path(path, &new_root)
            .ok_or_else(|| AgentEditError::Error(app_error("project_model.invalid_schema")))?;
        if snapshot_has_path(semantic, &new_path)
            || workspace
                .stat(&new_path)
                .await
                .map_err(AgentEditError::from)?
                .is_some()
        {
            return Err(AgentEditError::Error(app_error(
                "project_model.duplicate_id",
            )));
        }
        plan.files
            .entry(path.as_str().to_owned())
            .or_insert(PlannedFile {
                path: path.clone(),
                revision: current_revision.clone(),
                observed: Arc::from(current),
                edits: Vec::new(),
            });
        plan.moves.insert(path.as_str().to_owned(), new_path);
        Ok(())
    }

    async fn verify_planned_patches_current(
        &self,
        workspace: &Workspace,
        patches: &[ProjectPatch],
        cancel: &CancellationToken,
    ) -> Result<(), AgentEditError> {
        for patch in patches {
            let (path, observed) = match patch {
                ProjectPatch::AgentReplace { path, observed, .. }
                | ProjectPatch::AgentDelete { path, observed, .. } => (path, observed),
                ProjectPatch::AgentMove { from, observed, .. }
                | ProjectPatch::TrustedResultMove { from, observed, .. } => (from, observed),
                ProjectPatch::AgentCreate { .. }
                | ProjectPatch::Write { .. }
                | ProjectPatch::Text { .. }
                | ProjectPatch::Manifest { .. }
                | ProjectPatch::Canvas { .. }
                | ProjectPatch::Delete { .. }
                | ProjectPatch::MoveFile { .. } => continue,
            };
            let content = workspace
                .read(path, cancel)
                .await
                .map_err(AgentEditError::from)?;
            let (bytes, _) = content.into_parts();
            if bytes != observed.as_ref() {
                return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
            }
        }
        Ok(())
    }

    async fn verify_rename_coverage(
        &self,
        workspace: &Workspace,
        semantic: &Arc<SemanticProject>,
        snapshot: &Arc<SemanticSnapshot>,
        cancel: &CancellationToken,
    ) -> Result<(), AgentEditError> {
        for path in source_paths(semantic) {
            let Some(kind) = source_kind(&path) else {
                continue;
            };
            let content = match workspace.read(&path, cancel).await {
                Ok(content) => content,
                Err(WorkspaceError::NotFound) => {
                    return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
                }
                Err(error) => return Err(AgentEditError::Error(error.into())),
            };
            let (bytes, revision) = content.into_parts();
            if semantic.source_revision(&path).as_ref() != Some(&revision) {
                return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
            }
            if kind == SemanticSourceKind::Canvas {
                if let Err(error) = CanvasDocumentV2::parse(&bytes) {
                    return Err(AgentEditError::Error(error.into()));
                }
                continue;
            }
            if snapshot
                .diagnostics(path.as_str())
                .iter()
                .any(Diagnostic::has_error)
            {
                let blocking = snapshot
                    .diagnostics(path.as_str())
                    .iter()
                    .find(|diagnostic| blocks_rename_coverage(diagnostic));
                if let Some(diagnostic) = blocking {
                    return Err(AgentEditError::Error(diagnostic_app_error(diagnostic)));
                }
            }
        }
        Ok(())
    }
}

fn occupied_root_ids(snapshot: &SemanticSnapshot) -> BTreeSet<SymbolId> {
    snapshot
        .core()
        .symbols()
        .filter(|row| {
            matches!(
                row.category(),
                SymbolCategory::Entity | SymbolCategory::GenerationNode | SymbolCategory::Document
            )
        })
        .map(|row| row.root().clone())
        .collect()
}

fn entity_name_from_image(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let cleaned = stem
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "image".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn entity_source(id: &SymbolId, category: &str, name: &str, media: Option<&str>) -> String {
    let escaped_name = escape_xml_attribute(name);
    let media_element = match media {
        Some(source) => format!(
            "\n    <media id=\"primary\" src=\"{}\" name=\"{}\" />",
            escape_xml_attribute(source),
            escaped_name
        ),
        None => String::new(),
    };
    format!(
        "<entity id=\"{}\" kind=\"{}\" name=\"{}\">\n  <variant id=\"default\" name=\"{}\">\n    <desc />{}\n  </variant>\n</entity>\n",
        id.as_str(),
        category,
        escaped_name,
        escaped_name,
        media_element
    )
}

fn escape_xml_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) async fn read_entity_image_bytes(
    source: &Path,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, AppError> {
    read_external_file_bytes(source, ENTITY_IMAGE_BYTE_LIMIT, cancel).await
}

pub(crate) async fn read_media_node_bytes(
    source: &Path,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, AppError> {
    read_external_file_bytes(source, limit, cancel).await
}

async fn read_external_file_bytes(
    source: &Path,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, AppError> {
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let metadata = tokio::fs::metadata(source).await.map_err(|error| {
        AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
            .source(error)
            .build()
    })?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > limit as u64 {
        return Err(app_error("agent.attachment_invalid"));
    }
    if cancel.is_cancelled() {
        return Err(app_error("app.cancelled"));
    }
    let path = source.to_path_buf();
    let read_cancel = cancel.clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<u8>, AppError> {
        use std::io::Read as _;
        if read_cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let file = std::fs::File::open(&path).map_err(|error| {
            AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
                .source(error)
                .build()
        })?;
        let file_meta = file.metadata().map_err(|error| {
            AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
                .source(error)
                .build()
        })?;
        if !file_meta.is_file() || file_meta.len() == 0 || file_meta.len() > limit as u64 {
            return Err(app_error("agent.attachment_invalid"));
        }
        let mut reader = file.take(limit as u64 + 1);
        let mut bytes = Vec::with_capacity(file_meta.len() as usize);
        let mut chunk = [0u8; 65536];
        loop {
            if read_cancel.is_cancelled() {
                return Err(app_error("app.cancelled"));
            }
            let read = reader.read(&mut chunk).map_err(|error| {
                AppError::builder(ErrorCode::from_static("agent.attachment_read_failed"))
                    .source(error)
                    .build()
            })?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..read]);
            if bytes.len() > limit {
                return Err(app_error("agent.attachment_invalid"));
            }
        }
        if bytes.is_empty() || bytes.len() > limit {
            return Err(app_error("agent.attachment_invalid"));
        }
        Ok(bytes)
    })
    .await
    .map_err(|_| app_error("agent.attachment_read_failed"))?
}

pub(crate) fn entity_image_extension(path: &Path) -> Result<String, AppError> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let extension = match extension.as_str() {
        "jpeg" => "jpg",
        "tif" => "tiff",
        other => other,
    };
    if matches!(
        extension,
        "png" | "jpg" | "gif" | "webp" | "bmp" | "svg" | "avif" | "tiff"
    ) {
        Ok(extension.to_owned())
    } else {
        Err(app_error("agent.attachment_invalid"))
    }
}

pub(crate) fn media_node_extension(
    path: &Path,
) -> Result<(String, canvas::MediaNodeKind), AppError> {
    if let Ok(extension) = entity_image_extension(path) {
        return Ok((extension, canvas::MediaNodeKind::Image));
    }
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let kind = match extension.as_str() {
        "mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v" | "mpeg" | "mpg" => {
            canvas::MediaNodeKind::Video
        }
        "wav" | "mp3" | "aac" | "flac" | "ogg" | "opus" | "weba" | "m4a" | "aif" | "aiff" => {
            canvas::MediaNodeKind::Audio
        }
        _ => return Err(app_error("agent.attachment_invalid")),
    };
    Ok((extension, kind))
}

fn is_semantic_image_path(path: &Path) -> bool {
    entity_image_extension(path).is_ok()
}

#[derive(Clone, Copy)]
struct RenamePlanContext<'a> {
    workspace: &'a Workspace,
    semantic: &'a Arc<SemanticProject>,
    snapshot: &'a Arc<SemanticSnapshot>,
    cancel: &'a CancellationToken,
}

#[derive(Default)]
struct RenamePlanFiles {
    files: BTreeMap<String, PlannedFile>,
    moves: BTreeMap<String, WorkspacePath>,
    trusted_moves: BTreeSet<String>,
}

struct PlannedFile {
    path: WorkspacePath,
    revision: FileRevision,
    observed: Arc<[u8]>,
    edits: Vec<(Range<usize>, String)>,
}

impl RenamePlanFiles {
    async fn into_patches(
        self,
        workspace: &Workspace,
        cancel: &CancellationToken,
    ) -> Result<Vec<ProjectPatch>, AppError> {
        let RenamePlanFiles {
            files,
            moves,
            trusted_moves,
        } = self;
        let planned_paths: BTreeSet<String> = files.keys().cloned().collect();
        let mut patches = Vec::new();
        for (path, planned) in files {
            let bytes = apply_planned_edits(&planned.observed, &planned.edits)?;
            match moves.get(&path) {
                Some(to) if trusted_moves.contains(&path) => {
                    patches.push(ProjectPatch::trusted_result_move(
                        planned.path,
                        to.clone(),
                        planned.observed,
                        planned.revision,
                        bytes,
                    ))
                }
                Some(to) => patches.push(ProjectPatch::agent_move(
                    planned.path,
                    to.clone(),
                    planned.observed,
                    planned.revision,
                    None,
                    bytes,
                )),
                None => patches.push(ProjectPatch::agent_replace(
                    planned.path,
                    planned.observed,
                    planned.revision,
                    None,
                    bytes,
                )),
            }
        }
        for (from, to) in moves {
            if planned_paths.contains(&from) {
                continue;
            }
            let path = WorkspacePath::parse(&from)?;
            let content = workspace.read(&path, cancel).await?;
            let (bytes, revision) = content.into_parts();
            let observed: Arc<[u8]> = Arc::from(bytes.clone());
            if trusted_moves.contains(&from) {
                patches.push(ProjectPatch::trusted_result_move(
                    path, to, observed, revision, bytes,
                ));
            } else {
                patches.push(ProjectPatch::agent_move(
                    path, to, observed, revision, None, bytes,
                ));
            }
        }
        Ok(patches)
    }
}

fn add_file_text_edits(
    plan: &mut RenamePlanFiles,
    file: &FileTextEdits,
    snapshot: &Arc<SemanticSnapshot>,
) -> Result<(), AgentEditError> {
    let path = WorkspacePath::parse(file.path()).map_err(AgentEditError::from)?;
    let observed: Arc<[u8]> = match snapshot.text(file.path()) {
        Some(text) => Arc::from(text.as_bytes()),
        None => {
            return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
        }
    };
    if FileRevision::from_bytes(&observed).as_str() != file.revision() {
        return Err(AgentEditError::Error(app_error("project_model.stale_plan")));
    }
    let revision = FileRevision::from_bytes(&observed);
    let edits = file
        .edits()
        .iter()
        .map(|edit| (edit.range().clone(), edit.replacement().to_owned()))
        .collect();
    match plan.files.entry(path.as_str().to_owned()) {
        std::collections::btree_map::Entry::Occupied(mut occupied) => {
            occupied.get_mut().edits.extend(edits);
        }
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(PlannedFile {
                path,
                revision,
                observed,
                edits,
            });
        }
    }
    Ok(())
}

fn apply_planned_edits(
    observed: &[u8],
    edits: &[(Range<usize>, String)],
) -> Result<Vec<u8>, AppError> {
    let text =
        std::str::from_utf8(observed).map_err(|_| app_error("project_model.invalid_markdown"))?;
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    let mut result = text.to_owned();
    let mut previous_start = text.len();
    for (range, replacement) in sorted {
        if range.start > range.end
            || range.end > previous_start
            || text.get(range.clone()).is_none()
        {
            return Err(app_error("project_model.stale_plan"));
        }
        previous_start = range.start;
        result.replace_range(range, &replacement);
    }
    Ok(result.into_bytes())
}

async fn directory_files(
    workspace: &Workspace,
    directory: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Vec<WorkspacePath>, AppError> {
    let mut files = Vec::new();
    let mut queue = vec![directory.clone()];
    while let Some(current) = queue.pop() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let entries = match workspace.list(&current).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            match entry.entry_type() {
                EntryType::Directory => queue.push(entry.path().clone()),
                EntryType::File => files.push(entry.path().clone()),
                _ => {}
            }
        }
    }
    files.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    Ok(files)
}

fn source_paths(semantic: &Arc<SemanticProject>) -> Vec<WorkspacePath> {
    semantic
        .snapshot_state()
        .sources
        .keys()
        .filter_map(|path| WorkspacePath::parse(path).ok())
        .collect()
}

fn snapshot_has_path(semantic: &Arc<SemanticProject>, path: &WorkspacePath) -> bool {
    semantic
        .snapshot_state()
        .sources
        .contains_key(path.as_str())
}

fn rename_scope(snapshot: &CoreSemanticSnapshot, from: &RenameSubject) -> SymbolScope {
    match from {
        RenameSubject::ScopedReference { scope, .. } => scope.clone(),
        RenameSubject::Canvas(_) => SymbolScope::Global,
        RenameSubject::Reference(target) => {
            let Some(root) = target.root() else {
                return SymbolScope::Global;
            };
            if snapshot.row(root.as_str()).is_some() {
                return SymbolScope::Global;
            }
            let mut scopes = snapshot
                .symbols()
                .filter(|row| row.members().is_empty() && row.root() == root)
                .map(|row| row.scope().clone())
                .collect::<Vec<_>>();
            scopes.sort();
            scopes.dedup();
            if scopes.len() == 1 {
                scopes
                    .into_iter()
                    .next()
                    .unwrap_or(SymbolScope::Global)
            } else {
                SymbolScope::Global
            }
        }
        _ => SymbolScope::Global,
    }
}

fn renamed_path(path: &WorkspacePath, id: &SymbolId) -> Option<WorkspacePath> {
    let text = path.as_str();
    let (parent, name) = match text.rsplit_once('/') {
        Some((parent, name)) => (parent, name),
        None => ("", text),
    };
    let (_, extension) = name.rsplit_once('.')?;
    let renamed = if parent.is_empty() {
        format!("{}.{}", id.as_str(), extension)
    } else {
        format!("{parent}/{}.{}", id.as_str(), extension)
    };
    WorkspacePath::parse(&renamed).ok()
}

#[derive(Clone)]
struct JsonValueToken {
    key: Option<String>,
    range: Range<usize>,
    value: String,
    object: Option<usize>,
    parent_object: Option<usize>,
}

fn json_value_tokens(bytes: &[u8]) -> Vec<JsonValueToken> {
    let mut tokens = Vec::new();
    let mut key: Option<String> = None;
    let mut objects: Vec<usize> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let Some(byte) = bytes.get(index).copied() else {
            break;
        };
        match byte {
            b'"' => {
                let Some(end) = json_string_end(bytes, index) else {
                    break;
                };
                let Some(value) = serde_json::from_slice::<String>(&bytes[index..end]).ok() else {
                    index = end;
                    continue;
                };
                let mut lookahead = end;
                while lookahead < bytes.len()
                    && bytes
                        .get(lookahead)
                        .is_some_and(|byte| byte.is_ascii_whitespace())
                {
                    lookahead += 1;
                }
                if bytes.get(lookahead).copied() == Some(b':') {
                    key = Some(value);
                } else {
                    tokens.push(JsonValueToken {
                        key: key.take(),
                        range: index.saturating_add(1)..end.saturating_sub(1),
                        value,
                        object: objects.last().copied(),
                        parent_object: objects.iter().rev().nth(1).copied(),
                    });
                }
                index = end;
            }
            b'{' => {
                key = None;
                objects.push(index);
                index += 1;
            }
            b'}' => {
                key = None;
                objects.pop();
                index += 1;
            }
            b'[' | b',' | b']' => {
                key = None;
                index += 1;
            }
            _ => index += 1,
        }
    }
    tokens
}

fn json_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut index = start.checked_add(1)?;
    while index < bytes.len() {
        match bytes.get(index).copied()? {
            b'\\' => index += 2,
            b'"' => return Some(index + 1),
            _ => index += 1,
        }
    }
    None
}

fn reference_matches_member(value: &str, root: &SymbolId, member_prefix: &[SymbolId]) -> bool {
    let Some(reference) = project_model::parse_reference(value) else {
        return false;
    };
    let Some(address) = reference.symbol() else {
        return false;
    };
    if address.root().text() != root.as_str() {
        return false;
    }
    let members = address.members();
    if members.len() < member_prefix.len() {
        return false;
    }
    members
        .iter()
        .zip(member_prefix.iter())
        .all(|(member, expected)| member.text() == expected.as_str())
}

fn rename_reference_value(
    value: &str,
    root: &SymbolId,
    member_prefix: Option<&[SymbolId]>,
    to: &SymbolId,
) -> Option<String> {
    let reference = project_model::parse_reference(value)?;
    let address = reference.symbol()?;
    if address.root().text() != root.as_str() {
        return None;
    }
    let (span, identifier) = match member_prefix {
        None => (address.root().span(), address.root().text()),
        Some(prefix) => {
            let members = address.members();
            if members.len() < prefix.len() {
                return None;
            }
            for (target, expected) in members.iter().zip(prefix.iter()) {
                if target.text() != expected.as_str() {
                    return None;
                }
            }
            let index = prefix.len().checked_sub(1)?;
            let target = members.get(index)?;
            (target.span(), target.text())
        }
    };
    if value.get(span.clone())? != identifier {
        return None;
    }
    let mut updated = String::with_capacity(value.len() + to.as_str().len());
    updated.push_str(value.get(..span.start)?);
    updated.push_str(to.as_str());
    updated.push_str(value.get(span.end..)?);
    Some(updated)
}

pub(crate) fn root_identity(path: &WorkspacePath, bytes: &[u8]) -> Option<SymbolId> {
    let text = std::str::from_utf8(bytes).ok()?;
    match source_kind(path)? {
        SemanticSourceKind::Entity => project_model::parse_entity(text, "")
            .value()
            .map(|entity| entity.id().clone()),
        SemanticSourceKind::Node => project_model::parse_generation_node(text, "")
            .value()
            .map(|node| node.id().clone()),
        SemanticSourceKind::Document => {
            let scan = text::scan_markdown(text);
            let id = scan.front_matter()?.id().text();
            SymbolId::parse(id).ok()
        }
        SemanticSourceKind::Manifest | SemanticSourceKind::Canvas | SemanticSourceKind::Output => {
            None
        }
    }
}

fn is_identifier_character(character: Option<char>) -> bool {
    character.is_some_and(|character| {
        character.is_ascii_lowercase()
            || character.is_ascii_digit()
            || character == '_'
            || character == '-'
    })
}

fn common_edges(left: &str, right: &str) -> (usize, usize) {
    let left_bytes = left.as_bytes();
    let right_bytes = right.as_bytes();
    let prefix = left_bytes
        .iter()
        .zip(right_bytes.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let limit = left_bytes
        .len()
        .min(right_bytes.len())
        .saturating_sub(prefix);
    let mut suffix = 0usize;
    while suffix < limit {
        let left_index = left_bytes.len().saturating_sub(1).saturating_sub(suffix);
        let right_index = right_bytes.len().saturating_sub(1).saturating_sub(suffix);
        if left_bytes.get(left_index) != right_bytes.get(right_index) {
            break;
        }
        suffix += 1;
    }
    (prefix, suffix)
}

fn identifier_at_change(
    text: &str,
    identifier: &str,
    start: usize,
    end: usize,
) -> Option<Range<usize>> {
    let mut found = None;
    for (index, _) in text.match_indices(identifier) {
        let occurrence_end = index.saturating_add(identifier.len());
        let before = text
            .get(..index)
            .and_then(|prefix| prefix.chars().next_back());
        let after = text
            .get(occurrence_end..)
            .and_then(|suffix| suffix.chars().next());
        if is_identifier_character(before) || is_identifier_character(after) {
            continue;
        }
        if index <= end && start <= occurrence_end {
            if found.is_some() {
                return None;
            }
            found = Some(index..occurrence_end);
        }
    }
    found
}

fn blocks_rename_coverage(diagnostic: &Diagnostic) -> bool {
    let code = diagnostic.code().as_str();
    code.starts_with("invalid_")
        || code == "upstream_source_invalid"
        || code.starts_with("xml.")
        || code.starts_with("entity.")
        || code.starts_with("manifest.")
}

fn diagnostic_edit_error(diagnostic: Diagnostic) -> AgentEditError {
    AgentEditError::Error(diagnostic_app_error(&diagnostic))
}

fn diagnostic_app_error(diagnostic: &Diagnostic) -> AppError {
    let raw = diagnostic.code().as_str();
    let mut segments = raw.split('.');
    let text = match (segments.next(), segments.next(), segments.next()) {
        (Some(module), Some(name), None) => format!("{module}.{name}"),
        (_, Some(_), Some(_)) => {
            let name = raw.rsplit('.').next().unwrap_or("invalid_schema");
            format!("project_model.{name}")
        }
        _ => format!("project_model.{raw}"),
    };
    let code = match ErrorCode::parse(&text) {
        Ok(code) => code,
        Err(_) => ErrorCode::from_static("project_model.invalid_schema"),
    };
    let mut builder = AppError::builder(code);
    if let Some(field) = diagnostic.field() {
        builder = builder.param("field", field.to_owned());
    }
    builder.build()
}

fn is_media_path(path: &WorkspacePath) -> bool {
    path.as_str().starts_with("media/")
}

fn initial_canvas_name(language: &str) -> String {
    match language.split(['-', '_']).next() {
        Some("zh") => "主画布".to_owned(),
        Some(_) | None => "Main".to_owned(),
    }
}

async fn require_repository(workspace: &Workspace) -> Result<(), AppError> {
    match workspace.repository_head(&CancellationToken::new()).await {
        Ok(_) => Ok(()),
        Err(error) => {
            logging::warn!(
                error.code = %error.code(),
                "app.project_repository_unavailable"
            );
            Err(app_error("project_model.git_unavailable"))
        }
    }
}

pub(crate) async fn check_project_format(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    let manifest_path = WorkspacePath::parse(MANIFEST_PATH_TEXT)?;
    match workspace.stat(&manifest_path).await {
        Ok(Some(_)) => {
            read_manifest(workspace).await?;
            require_repository(workspace).await
        }
        Ok(None) | Err(WorkspaceError::NotFound) => {
            if crate::project_checks::scan_legacy_project(workspace, cancel)
                .await?
                .is_some()
            {
                Err(app_error("project_model.legacy_project"))
            } else {
                Err(app_error("project_model.unsupported_project"))
            }
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn validate_semantic_package(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<(), AppError> {
    check_project_format(workspace, cancel).await?;
    let canvases = WorkspacePath::parse("canvases")?;
    let mut queue = vec![canvases];
    let mut inspected = 0usize;
    'scan: while let Some(directory) = queue.pop() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            inspected = inspected.saturating_add(1);
            if inspected > 500 {
                break 'scan;
            }
            if entry.entry_type() == EntryType::Directory {
                queue.push(entry.path().clone());
                continue;
            }
            if !entry
                .path()
                .as_str()
                .to_ascii_lowercase()
                .ends_with(".json")
            {
                continue;
            }
            let Ok(content) = workspace
                .read_limited(entry.path(), 2 * 1024 * 1024, cancel)
                .await
            else {
                continue;
            };
            let (bytes, _) = content.into_parts();
            if canvas::CanvasDocumentV2::parse(&bytes).is_ok() {
                return Ok(());
            }
        }
    }
    Err(app_error("project_model.unsupported_project"))
}

pub(crate) async fn read_manifest(
    workspace: &Workspace,
) -> Result<(ProjectManifest, FileRevision), AppError> {
    let path = WorkspacePath::parse(MANIFEST_PATH_TEXT)?;
    let content = match workspace.read(&path, &CancellationToken::new()).await {
        Ok(content) => content,
        Err(WorkspaceError::NotFound) => {
            return Err(app_error("project_model.unsupported_project"));
        }
        Err(error) => return Err(error.into()),
    };
    let (bytes, revision) = content.into_parts();
    let text =
        std::str::from_utf8(&bytes).map_err(|_| app_error("project_model.invalid_manifest"))?;
    let parsed = parse_manifest(text, revision.as_str());
    let (manifest, diagnostics) = parsed.into_parts();
    match manifest {
        Some(manifest) => Ok((manifest, revision)),
        None => {
            let mut builder =
                AppError::builder(ErrorCode::from_static("project_model.invalid_manifest"));
            for diagnostic in diagnostics {
                builder = builder.cause(ErrorCode::from_static(diagnostic.code().as_str()));
            }
            Err(builder.build())
        }
    }
}

fn manifest_with_id(manifest: &ProjectManifest, id: ProjectId) -> Result<Vec<u8>, AppError> {
    let draft = ManifestDraft::new(manifest.name(), manifest.creative_defaults().clone())
        .with_aliases(manifest.aliases().to_vec())
        .with_description(manifest.description().map(str::to_owned))
        .with_cover(manifest.cover().map(str::to_owned))
        .with_model_defaults(manifest.model_defaults().clone());
    let created =
        ProjectManifest::create(draft, id, manifest.created_at(), manifest.created_with())
            .map_err(|_| app_error("project_model.invalid_manifest"))?;
    Ok(created.to_toml().into_bytes())
}

async fn cleanup_created_project(
    workspace: &Workspace,
    created: &[(WorkspacePath, FileRevision)],
    directories: &[WorkspacePath],
) {
    for (path, revision) in created.iter().rev() {
        let content = match workspace.read(path, &CancellationToken::new()).await {
            Ok(content) => content,
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => {
                logging::debug!(
                    error.code = %error.code(),
                    "app.project_creation_cleanup_read_failed"
                );
                continue;
            }
        };
        let (_, current) = content.into_parts();
        if &current != revision {
            continue;
        }
        let target = match workspace.prepare_deletion(path, false).await {
            Ok(target) => target,
            Err(error) => {
                logging::debug!(
                    error.code = %error.code(),
                    "app.project_creation_cleanup_preparation_failed"
                );
                continue;
            }
        };
        if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
            logging::debug!(
                error.code = %error.code(),
                "app.project_creation_cleanup_removal_failed"
            );
        }
    }
    for directory in directories.iter().rev() {
        remove_empty_directory(workspace, directory).await;
    }
    for directory in CREATED_PARENT_DIRECTORIES {
        if let Ok(path) = WorkspacePath::parse(directory) {
            remove_empty_directory(workspace, &path).await;
        }
    }
}

async fn remove_empty_directory(workspace: &Workspace, path: &WorkspacePath) {
    let target = match workspace.prepare_deletion(path, false).await {
        Ok(target) => target,
        Err(WorkspaceError::NotFound) => return,
        Err(error) => {
            logging::debug!(
                error.code = %error.code(),
                "app.created_project_directory_inspection_failed"
            );
            return;
        }
    };
    if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
        logging::debug!(
            error.code = %error.code(),
            "app.created_project_directory_retained"
        );
    }
}

async fn load_local_state(
    workspace: &Workspace,
    project_id: &str,
    warnings: &mut Vec<AppError>,
) -> Result<(ProjectLocalState, Option<FileRevision>, bool), AppError> {
    let status = workspace
        .read_local_state(project_id, &CancellationToken::new())
        .await?;
    match status {
        LocalStateStatus::Missing => Ok((ProjectLocalState::new(project_id), None, false)),
        LocalStateStatus::Current(state) => {
            let revision = state.revision().clone();
            let value = state.into_value();
            Ok((ProjectLocalState::from_value(value), Some(revision), false))
        }
        LocalStateStatus::Corrupt { .. } => {
            warnings.push(app_error("app.local_state_corrupt"));
            Ok((ProjectLocalState::new(project_id), None, true))
        }
        LocalStateStatus::ProjectMismatch { revision, .. } => {
            Ok((ProjectLocalState::new(project_id), Some(revision), false))
        }
        _ => Ok((ProjectLocalState::new(project_id), None, true)),
    }
}

pub(crate) fn is_semantic_source_path(path: &WorkspacePath) -> bool {
    source_kind(path).is_some()
}

pub(crate) fn source_kind(path: &WorkspacePath) -> Option<SemanticSourceKind> {
    let text = path.as_str();
    if text == MANIFEST_PATH_TEXT {
        return Some(SemanticSourceKind::Manifest);
    }
    if crate::semantic_canvas::canvas_scope(path).is_some() {
        return Some(SemanticSourceKind::Canvas);
    }
    let (_, category) = project_model::classify_project_path(text);
    match category {
        project_model::SourceCategory::Entity => Some(SemanticSourceKind::Entity),
        project_model::SourceCategory::GenerationNode => Some(SemanticSourceKind::Node),
        project_model::SourceCategory::Document => Some(SemanticSourceKind::Document),
        project_model::SourceCategory::Manifest => Some(SemanticSourceKind::Manifest),
        project_model::SourceCategory::MediaOutput | project_model::SourceCategory::TextOutput => {
            Some(SemanticSourceKind::Output)
        }
        project_model::SourceCategory::Opaque => None,
        _ => None,
    }
}

enum PathWatchState {
    Directory,
    File,
    Missing,
}

fn is_source_directory(path: &WorkspacePath) -> bool {
    let text = path.as_str();
    SOURCE_DIRECTORIES.iter().any(|directory| {
        text.strip_prefix(*directory)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

async fn source_paths_below(
    workspace: &Workspace,
    known: &[String],
    directory: &WorkspacePath,
) -> Result<Vec<WorkspacePath>, AppError> {
    let prefix = format!("{}/", directory.as_str());
    let mut paths = known
        .iter()
        .filter(|path| path.starts_with(prefix.as_str()))
        .filter_map(|path| WorkspacePath::parse(path.as_str()).ok())
        .collect::<Vec<_>>();
    if !is_source_directory(directory) {
        return Ok(paths);
    }
    let mut queue = vec![(directory.clone(), 0_u32)];
    while let Some((current, depth)) = queue.pop() {
        if depth > MAXIMUM_SOURCE_DEPTH {
            continue;
        }
        let entries = match workspace.list(&current).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
            Err(error) => return Err(error.into()),
        };
        collect_entries(entries, depth, &mut paths, &mut queue);
    }
    paths.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    paths.dedup();
    Ok(paths)
}

async fn discover_paths(workspace: &Workspace) -> Result<Vec<WorkspacePath>, AppError> {
    let mut paths = Vec::new();
    let manifest = WorkspacePath::parse(MANIFEST_PATH_TEXT)?;
    match workspace.stat(&manifest).await {
        Ok(Some(_)) => paths.push(manifest),
        Ok(None) => {}
        Err(error) => return Err(error.into()),
    }
    let mut queue = SOURCE_DIRECTORIES
        .iter()
        .filter_map(|directory| WorkspacePath::parse(directory).ok())
        .map(|directory| (directory, 0_u32))
        .collect::<Vec<_>>();
    while let Some((directory, depth)) = queue.pop() {
        if depth > MAXIMUM_SOURCE_DEPTH {
            continue;
        }
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound) => continue,
            Err(error) => return Err(error.into()),
        };
        collect_entries(entries, depth, &mut paths, &mut queue);
    }
    paths.sort_by(|left, right| left.as_str().cmp(right.as_str()));
    Ok(paths)
}

fn collect_entries(
    entries: Vec<DirectoryEntry>,
    depth: u32,
    paths: &mut Vec<WorkspacePath>,
    queue: &mut Vec<(WorkspacePath, u32)>,
) {
    for entry in entries {
        let path = entry.path().clone();
        match entry.entry_type() {
            EntryType::Directory => queue.push((path, depth.saturating_add(1))),
            EntryType::File if source_kind(&path).is_some() => paths.push(path),
            EntryType::File => {}
            _ => {}
        }
    }
}

async fn discover_sources(
    workspace: &Workspace,
) -> Result<BTreeMap<String, SemanticSourceInput>, AppError> {
    let cancel = CancellationToken::new();
    let mut sources = BTreeMap::new();
    for path in discover_paths(workspace).await? {
        let Some(kind) = source_kind(&path) else {
            continue;
        };
        match workspace.read(&path, &cancel).await {
            Ok(content) => {
                let (bytes, revision) = content.into_parts();
                sources.insert(
                    path.as_str().to_owned(),
                    SemanticSourceInput::new(path, kind, revision, Arc::from(bytes)),
                );
            }
            Err(WorkspaceError::NotFound) => {}
            Err(error) => {
                logging::warn!(
                    error.code = %error.code(),
                    "app.semantic_source_discovery_skipped_an_unreadable_file"
                );
            }
        }
    }
    Ok(sources)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_state_round_trips_viewports_panels_and_tabs() {
        let mut state = ProjectLocalState::new("project-id");
        state.set_last_canvas(Some("main"));
        state.set_viewport("main", Viewport::new(12.0, 34.0, 1.5).expect("viewport"));
        state.set_panel_width("library", 280);
        state.set_panel_tab("inspector", "properties");
        state.set_document_source_mode("docs/script.md", true);
        let encoded = serde_json::to_string(state.value()).expect("encode");
        let decoded: Value = serde_json::from_str(&encoded).expect("decode");
        let state = ProjectLocalState::from_value(decoded);
        assert_eq!(state.project_id(), Some("project-id"));
        assert_eq!(state.last_canvas(), Some("main"));
        let viewport = state.viewport("main").expect("viewport");
        assert_eq!(viewport.x(), 12.0);
        assert_eq!(viewport.zoom(), 1.5);
        assert_eq!(state.panel_width("library"), Some(280));
        assert_eq!(state.panel_tab("inspector"), Some("properties"));
        assert!(state.document_source_mode("docs/script.md"));
    }

    #[test]
    fn local_state_round_trips_creative_studio_payloads() {
        use project_model::{
            AdoptedDigestRecord, BudgetPolicy, ProjectBudgetLedger, RecipeNodeTemplate,
            RecipeParamKind, RecipeParamSpec, SpendCategory, SpendEntry, SubgraphRecipe,
        };

        let mut state = ProjectLocalState::new("project-id");
        let ledger = ProjectBudgetLedger {
            policy: BudgetPolicy {
                per_run_soft_cap_cents: Some(500),
                project_soft_cap_cents: Some(9000),
                warn_threshold_percent: 75,
            },
            entries: vec![SpendEntry {
                node_id: "shot_01".into(),
                take_id: "take-1".into(),
                category: SpendCategory::Video,
                cost_cents: 120,
                adopted: true,
            }],
        };
        state.set_budget_ledger(&ledger);

        let digests = BTreeMap::from([(
            project_model::NodeKey::new(
                SymbolScope::Canvas(SymbolId::parse("main").expect("main")),
                SymbolId::parse("shot_01").expect("shot"),
            ),
            AdoptedDigestRecord {
                prompt_digest: Some("prompt-digest".into()),
                params_digest: Some("params-digest".into()),
                upstream_revisions: BTreeMap::from([("char_lin".into(), "rev-7".into())]),
                media_digests: BTreeMap::from([("media/imports/lin.png".into(), "media-7".into())]),
                consumed_references: Vec::new(),
            },
        )]);
        state.set_adopted_digests(&digests);

        let recipe = SubgraphRecipe {
            id: "cine_still".into(),
            name: "Cine Still".into(),
            description: String::new(),
            params: vec![RecipeParamSpec {
                key: "hero".into(),
                label: "Hero".into(),
                kind: RecipeParamKind::EntityRef,
                required: true,
                default_value: None,
                choices: Vec::new(),
            }],
            nodes: vec![RecipeNodeTemplate {
                slot_id: "key".into(),
                display_name: "Key".into(),
                kind: "image-gen".into(),
                provider: Some("studio".into()),
                model: Some("image-preview".into()),
                prompt_template: "@{{{hero}}}".into(),
                params: BTreeMap::new(),
                offset_x: 0.0,
                offset_y: 0.0,
            }],
            edges: Vec::new(),
        };
        state.set_subgraph_recipes(std::slice::from_ref(&recipe));

        let mut value = state.value().clone();
        value["creative_studio"]["future_field"] = serde_json::json!("kept");
        let decoded = ProjectLocalState::from_value(value);
        assert_eq!(decoded.budget_ledger(), ledger);
        assert_eq!(decoded.adopted_digests(), digests);
        assert_eq!(decoded.subgraph_recipes(), vec![recipe]);
        let mut decoded = decoded;
        decoded.set_budget_ledger(&ledger);
        assert_eq!(
            decoded.value()["creative_studio"]["future_field"],
            serde_json::json!("kept")
        );
    }

    #[test]
    fn initial_canvas_name_follows_the_content_language() {
        assert_eq!(initial_canvas_name("zh-CN"), "主画布");
        assert_eq!(initial_canvas_name("en"), "Main");
        assert_eq!(initial_canvas_name("fr-FR"), "Main");
    }

    #[test]
    fn invalid_canvas_reports_a_diagnostic() {
        let diagnostics = canvas_view("rev", b"{\"openflowCanvas\":true}");
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].code().as_str(), "invalid_canvas");
        assert_eq!(diagnostics[0].range(), &(0..23));
    }

    #[test]
    fn manifest_overview_bounds_the_description_by_utf8_bytes() {
        let description = "é".repeat(400);
        let bounded = bounded_description(&description);
        assert!(bounded.len() <= 512);
        assert!(bounded.is_char_boundary(bounded.len()));
    }

    #[tokio::test]
    async fn directory_changes_scan_the_whole_subtree() {
        let directory = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(directory.path().join("entities/moved")).expect("entities");
        std::fs::write(
            directory.path().join("entities/moved/a.xml"),
            b"<entity id=\"a\"/>",
        )
        .expect("entity");
        std::fs::write(
            directory.path().join("entities/moved/notes.txt"),
            b"ignored",
        )
        .expect("text");
        let root = WorkspaceRoot::open(directory.path()).await.expect("root");
        let workspace = Workspace::new(root);
        let known = vec!["entities/moved/gone.xml".to_owned()];
        let changed = WorkspacePath::parse("entities").expect("path");
        let paths = source_paths_below(&workspace, &known, &changed)
            .await
            .expect("subtree paths");
        assert_eq!(
            paths,
            vec![
                WorkspacePath::parse("entities/moved/a.xml").expect("path"),
                WorkspacePath::parse("entities/moved/gone.xml").expect("path"),
            ]
        );
    }

    #[test]
    fn source_kind_covers_managed_paths_only() {
        let kind = |text: &str| source_kind(&WorkspacePath::parse(text).expect("path"));
        assert_eq!(kind("openflow.toml"), Some(SemanticSourceKind::Manifest));
        assert_eq!(kind("entities/a.xml"), Some(SemanticSourceKind::Entity));
        assert_eq!(
            kind("entities/nested/a.xml"),
            Some(SemanticSourceKind::Entity)
        );
        assert_eq!(kind("docs/a.md"), Some(SemanticSourceKind::Document));
        assert_eq!(
            kind("canvases/main/canvas.json"),
            Some(SemanticSourceKind::Canvas)
        );
        assert_eq!(
            kind("canvases/main/nodes/a.xml"),
            Some(SemanticSourceKind::Node)
        );
        assert_eq!(
            kind("canvases/main/results/a.json"),
            Some(SemanticSourceKind::Output)
        );
        assert_eq!(
            kind("canvases/main/results/a.md"),
            Some(SemanticSourceKind::Output)
        );
        assert_eq!(
            kind(".openflow/scratch/s1/nodes/a.xml"),
            Some(SemanticSourceKind::Node)
        );
        assert_eq!(kind("nodes/a.xml"), None);
        assert_eq!(kind("results/a.json"), None);
        assert_eq!(kind(".openflow/state.json"), None);
        assert_eq!(kind("media/imports/a.png"), None);
        assert_eq!(kind("entities/a.md"), None);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemanticNodeTarget {
    Canvas(WorkspacePath),
    Scratch(String),
}

impl SemanticNodeTarget {
    pub fn canvas(path: WorkspacePath) -> Self {
        Self::Canvas(path)
    }

    pub fn scratch(session: impl Into<String>) -> Self {
        Self::Scratch(session.into())
    }

    pub fn canvas_path(&self) -> Option<&WorkspacePath> {
        match self {
            Self::Canvas(path) => Some(path),
            Self::Scratch(_) => None,
        }
    }

    pub fn session(&self) -> Option<&str> {
        match self {
            Self::Canvas(_) => None,
            Self::Scratch(session) => Some(session),
        }
    }

    pub(crate) fn scope(&self) -> Result<SymbolScope, AppError> {
        match self {
            Self::Canvas(path) => crate::semantic_canvas::canvas_scope(path)
                .ok_or_else(|| app_error("app.invalid_path")),
            Self::Scratch(session) => {
                SymbolScope::scratch(session.clone()).map_err(|_| app_error("app.invalid_path"))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SemanticGenerationNodeRequest {
    epoch: ProjectEpoch,
    name: String,
    kind: project_model::GenerationKind,
    audio_mode: Option<project_model::AudioMode>,
    model: crate::semantic_recipe::SemanticGenerationModel,
    prompt: String,
    inputs: Vec<project_model::InputBinding>,
    source_entity: Option<(SymbolId, SymbolId)>,
}

impl SemanticGenerationNodeRequest {
    pub fn new(
        epoch: ProjectEpoch,
        name: impl Into<String>,
        kind: project_model::GenerationKind,
    ) -> Self {
        Self {
            epoch,
            name: name.into(),
            kind,
            audio_mode: None,
            model: crate::semantic_recipe::SemanticGenerationModel::Inherit,
            prompt: String::new(),
            inputs: Vec::new(),
            source_entity: None,
        }
    }

    pub fn with_audio_mode(mut self, mode: project_model::AudioMode) -> Self {
        self.audio_mode = Some(mode);
        self
    }

    pub fn with_model(mut self, model: crate::semantic_recipe::SemanticGenerationModel) -> Self {
        self.model = model;
        self
    }

    pub fn with_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.prompt = prompt.into();
        self
    }

    pub fn with_input(mut self, input: project_model::InputBinding) -> Self {
        self.inputs.push(input);
        self
    }

    pub fn with_inputs(mut self, inputs: Vec<project_model::InputBinding>) -> Self {
        self.inputs = inputs;
        self
    }

    pub fn with_source_entity(mut self, entity: SymbolId, variant: SymbolId) -> Self {
        self.source_entity = Some((entity, variant));
        self
    }

    pub fn epoch(&self) -> &ProjectEpoch {
        &self.epoch
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn kind(&self) -> project_model::GenerationKind {
        self.kind
    }

    pub fn audio_mode(&self) -> Option<project_model::AudioMode> {
        self.audio_mode
    }

    pub fn model(&self) -> &crate::semantic_recipe::SemanticGenerationModel {
        &self.model
    }

    pub fn prompt(&self) -> &str {
        &self.prompt
    }

    pub fn inputs(&self) -> &[project_model::InputBinding] {
        &self.inputs
    }

    pub fn source_entity(&self) -> Option<(&SymbolId, &SymbolId)> {
        self.source_entity
            .as_ref()
            .map(|(entity, variant)| (entity, variant))
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SemanticGenerationNodeReceipt {
    key: NodeKey,
    path: WorkspacePath,
    revision: FileRevision,
    transaction: TransactionReceipt,
    canvas: Option<crate::semantic_canvas::SemanticCanvasReceipt>,
}

impl SemanticGenerationNodeReceipt {
    pub(crate) fn new(
        key: NodeKey,
        path: WorkspacePath,
        revision: FileRevision,
        transaction: TransactionReceipt,
        canvas: Option<crate::semantic_canvas::SemanticCanvasReceipt>,
    ) -> Self {
        Self {
            key,
            path,
            revision,
            transaction,
            canvas,
        }
    }

    pub fn id(&self) -> &SymbolId {
        self.key.id()
    }

    pub fn scope(&self) -> &SymbolScope {
        self.key.scope()
    }

    pub fn key(&self) -> &NodeKey {
        &self.key
    }

    pub fn path(&self) -> &WorkspacePath {
        &self.path
    }

    pub fn revision(&self) -> &FileRevision {
        &self.revision
    }

    pub fn transaction(&self) -> &TransactionReceipt {
        &self.transaction
    }

    pub fn canvas(&self) -> Option<&crate::semantic_canvas::SemanticCanvasReceipt> {
        self.canvas.as_ref()
    }
}

pub(crate) fn generation_kind_prefix(kind: project_model::GenerationKind) -> &'static str {
    match kind {
        project_model::GenerationKind::Image => "image",
        project_model::GenerationKind::Video => "video",
        project_model::GenerationKind::Text => "text",
        project_model::GenerationKind::Audio => "audio",
        _ => "node",
    }
}

fn validate_generation_node_request(
    request: &SemanticGenerationNodeRequest,
) -> Result<String, AppError> {
    let trimmed_name = request.name.trim().to_owned();
    if trimmed_name.is_empty() || trimmed_name.chars().any(char::is_control) {
        return Err(app_error("project_model.invalid_schema"));
    }
    match (request.kind, request.audio_mode) {
        (project_model::GenerationKind::Audio, Some(_)) => {}
        (project_model::GenerationKind::Audio, None) => {
            return Err(app_error("project_model.invalid_schema"));
        }
        (
            project_model::GenerationKind::Image
            | project_model::GenerationKind::Video
            | project_model::GenerationKind::Text,
            Some(_),
        ) => {
            return Err(app_error("project_model.invalid_schema"));
        }
        (
            project_model::GenerationKind::Image
            | project_model::GenerationKind::Video
            | project_model::GenerationKind::Text,
            None,
        ) => {}
        _ => return Err(app_error("project_model.invalid_schema")),
    }
    match &request.model {
        crate::semantic_recipe::SemanticGenerationModel::Inherit => {}
        crate::semantic_recipe::SemanticGenerationModel::Explicit { provider, model } => {
            if provider.trim().is_empty()
                || model.trim().is_empty()
                || provider.chars().any(char::is_control)
                || model.chars().any(char::is_control)
            {
                return Err(app_error("project_model.invalid_schema"));
            }
        }
    }
    Ok(trimmed_name)
}

fn validate_generation_node_references(
    snapshot: &SemanticSnapshot,
    scope: &SymbolScope,
    request: &SemanticGenerationNodeRequest,
) -> Result<(), AppError> {
    if let Some((entity_id, variant_id)) = request.source_entity() {
        let entity_row = snapshot
            .core()
            .row(entity_id.as_str())
            .ok_or_else(|| app_error("project_model.ref.root_missing"))?;
        if entity_row.category() != SymbolCategory::Entity {
            return Err(app_error("project_model.invalid_schema"));
        }
        let variant_address = format!("{}/{}", entity_id.as_str(), variant_id.as_str());
        let variant_row = snapshot
            .core()
            .row(&variant_address)
            .ok_or_else(|| app_error("project_model.ref.member_missing"))?;
        if variant_row.category() != SymbolCategory::Variant {
            return Err(app_error("project_model.invalid_schema"));
        }
    }
    for input in request.inputs() {
        if input.role().trim().is_empty() || input.target().trim().is_empty() {
            return Err(app_error("project_model.invalid_schema"));
        }
        let parsed_target = project_model::Target::parse(input.target())
            .map_err(|_| app_error("project_model.invalid_schema"))?;
        project_model::resolve_in_scope(snapshot.core(), scope, &parsed_target)
            .map_err(|_| app_error("project_model.ref.root_missing"))?;
    }
    Ok(())
}

fn build_generation_node_xml(
    id: &SymbolId,
    trimmed_name: &str,
    request: &SemanticGenerationNodeRequest,
    file_path: &str,
) -> Result<String, AppError> {
    let mut params = project_model::GenerationParams::new();
    if let Some(mode) = request.audio_mode() {
        params = params.with_attribute("mode", mode.as_str());
    }
    if let crate::semantic_recipe::SemanticGenerationModel::Explicit { provider, model } =
        request.model()
    {
        params = params
            .with_attribute("provider", provider.trim())
            .with_attribute("model", model.trim());
    }
    let mut node = project_model::GenerationNode::new(
        id.clone(),
        request.kind(),
        trimmed_name,
        params,
        request.prompt(),
    );
    for input in request.inputs() {
        node = node.with_input(input.clone());
    }
    let xml = node.to_xml();
    let revision = FileRevision::from_bytes(xml.as_bytes());
    let delta = project_model::parse_source(
        project_model::SourceFile::new(
            file_path.to_owned(),
            revision.as_str().to_owned(),
            Arc::from(xml.as_bytes()),
        ),
        None,
    );
    if delta
        .diagnostics()
        .iter()
        .any(project_model::Diagnostic::has_error)
    {
        return Err(app_error("project_model.invalid_schema"));
    }
    Ok(xml)
}

pub(crate) fn collect_affected_nodes(
    previous: Option<&CoreSemanticSnapshot>,
    current: &CoreSemanticSnapshot,
    changed_paths: &[WorkspacePath],
    changed_media_paths: &[String],
    defaults_changed: bool,
) -> BTreeSet<NodeKey> {
    let mut seeds = BTreeSet::new();
    if defaults_changed {
        for row in current.symbols() {
            if row.category() == SymbolCategory::GenerationNode {
                seeds.insert(row_node_key(row));
            }
        }
        return seeds;
    }

    let mut media_targets: BTreeSet<&str> =
        changed_media_paths.iter().map(String::as_str).collect();
    for path in changed_paths {
        let text = path.as_str();
        if text.starts_with("canvases/") && project_model::classify_project_path(text).1 == project_model::SourceCategory::Opaque {
            continue;
        }
        let (_, category) = project_model::classify_project_path(text);
        if matches!(
            category,
            project_model::SourceCategory::MediaOutput | project_model::SourceCategory::TextOutput
        ) && let Some(key) = crate::semantic_canvas::node_key_for_path(path)
        {
            seeds.insert(key);
            continue;
        }
        if let Some(key) = crate::adoption_binding::key_from_path(text) {
            seeds.insert(key);
            continue;
        }
        if text.starts_with("media/") {
            media_targets.insert(text);
        }
        collect_symbols_for_file(previous, text, &mut seeds);
        collect_symbols_for_file(Some(current), text, &mut seeds);
    }

    if !media_targets.is_empty() {
        collect_symbols_for_media(previous, &media_targets, &mut seeds);
        collect_symbols_for_media(Some(current), &media_targets, &mut seeds);
    }

    let mut affected = BTreeSet::new();
    let mut visited = seeds.clone();
    let mut queue: std::collections::VecDeque<NodeKey> = seeds.into_iter().collect();
    while let Some(key) = queue.pop_front() {
        if current
            .row_in_scope(key.scope(), key.id().as_str())
            .is_some_and(|row| row.category() == SymbolCategory::GenerationNode)
        {
            affected.insert(key.clone());
        }
        if let Some(prev) = previous {
            for dependent in prev.dependents_in(&key) {
                if visited.insert(dependent.clone()) {
                    queue.push_back(dependent.clone());
                }
            }
        }
        for dependent in current.dependents_in(&key) {
            if visited.insert(dependent.clone()) {
                queue.push_back(dependent.clone());
            }
        }
    }
    affected
}

fn collect_symbols_for_file(
    snapshot: Option<&CoreSemanticSnapshot>,
    file_path: &str,
    seeds: &mut BTreeSet<NodeKey>,
) {
    let Some(snapshot) = snapshot else {
        return;
    };
    for row in snapshot.symbols() {
        if row.file() == file_path {
            seeds.insert(row_node_key(row));
        }
    }
}

fn collect_symbols_for_media(
    snapshot: Option<&CoreSemanticSnapshot>,
    media_targets: &BTreeSet<&str>,
    seeds: &mut BTreeSet<NodeKey>,
) {
    let Some(snapshot) = snapshot else {
        return;
    };
    for row in snapshot.symbols() {
        if let Some(source) = row.media_source()
            && media_targets.contains(source)
        {
            seeds.insert(row_node_key(row));
        }
        if row.category() == SymbolCategory::GenerationNode
            && let Some((output_path, _)) = snapshot.output_media_in(&row_node_key(row))
            && media_targets.contains(output_path)
        {
            seeds.insert(row_node_key(row));
        }
    }
}

async fn verify_node_output_against_binding(
    workspace: &Workspace,
    semantic: &SemanticProject,
    node: &NodeKey,
    binding: Option<&crate::adoption_binding::AdoptedNodeBinding>,
    cancel: &CancellationToken,
) -> Result<project_model::OutputVerification, AppError> {
    let paths = crate::semantic_canvas::result_paths_in(node.scope(), node.id())?;
    let result_json = paths[0].clone();
    let result_markdown = paths[1].clone();
    let output_path = match workspace.read(&result_json, cancel).await {
        Ok(content) => {
            let (bytes, revision) = content.into_parts();
            let Ok(text) = String::from_utf8(bytes) else {
                return Ok(project_model::OutputVerification::Mismatched);
            };
            let (parsed, _) = project_model::parse_media_output(
                &text,
                node.id().as_str(),
                revision.as_str(),
            )
            .into_parts();
            let Some(media_output) = parsed else {
                return Ok(project_model::OutputVerification::Mismatched);
            };
            WorkspacePath::parse(media_output.source())?
        }
        Err(WorkspaceError::NotFound) => result_markdown,
        Err(error) => return Err(error.into()),
    };
    let Some(info) = workspace.stat(&output_path).await? else {
        return Ok(project_model::OutputVerification::Missing);
    };
    let Some(binding) = binding else {
        return Ok(project_model::OutputVerification::Unverified);
    };
    let revision = match semantic.cached_file_revision(&output_path, &info) {
        Some(revision) => revision,
        None => match workspace.read(&output_path, cancel).await {
            Ok(content) => {
                let revision = content.into_parts().1;
                semantic.remember_file_revision(&output_path, &info, revision.clone());
                revision
            }
            Err(WorkspaceError::NotFound) => {
                return Ok(project_model::OutputVerification::Missing);
            }
            Err(error) => return Err(error.into()),
        },
    };
    if revision.as_str() == binding.output_revision {
        Ok(project_model::OutputVerification::Verified)
    } else {
        Ok(project_model::OutputVerification::Mismatched)
    }
}
