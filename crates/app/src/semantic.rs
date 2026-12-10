use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;

use chrono::SecondsFormat;
use chrono::Utc;
use project_model::FileDelta;
use project_model::Freshness;
use project_model::FreshnessInput;
use project_model::ManifestDraft;
use project_model::MarkdownAnchor;
use project_model::MarkdownField;
use project_model::MarkdownFrontMatter;
use project_model::MarkdownHeading;
use project_model::MarkdownSourceView;
use project_model::ProjectManifest;
use project_model::SemanticSnapshot as CoreSemanticSnapshot;
use project_model::SemanticUpdate;
use project_model::SourceFile;
use project_model::SymbolId;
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
use workspace::FileRevision;
use workspace::LocalStateStatus;
use workspace::RepositoryInit;
use workspace::Workspace;
use workspace::WorkspaceChange;
use workspace::WorkspaceError;
use workspace::WorkspacePath;
use workspace::WorkspaceRoot;
use workspace::WriteMode;

use crate::*;

pub(crate) const MANIFEST_PATH_TEXT: &str = "openflow.toml";
const INITIAL_CANVAS_PATH: &str = "canvases/main.json";
const INITIAL_CANVAS_ID: &str = "main";
const SOURCE_DIRECTORIES: [&str; 5] = ["entities", "nodes", "docs", "canvases", "results"];
const PROJECT_DIRECTORIES: [&str; 13] = [
    "entities",
    "nodes",
    "docs",
    "results",
    "canvases",
    "scenes",
    "media/imports",
    "media/outputs",
    ".agent",
    ".openflow/cache",
    ".openflow/tasks",
    ".openflow/sessions",
    ".openflow/attachments",
];
const PROJECT_FILE_DIRECTORIES: [&str; 2] = [".openflow/journal", ".openflow/trash"];
const CREATED_PARENT_DIRECTORIES: [&str; 2] = ["media", ".openflow"];
const MAXIMUM_SOURCE_DEPTH: u32 = 32;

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
}

impl SemanticSnapshot {
    fn new(project: ProjectId, manifest: ProjectManifest, core: CoreSemanticSnapshot) -> Self {
        Self {
            project,
            manifest,
            core,
        }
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

    pub fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    pub fn symbols(&self) -> impl Iterator<Item = &project_model::SymbolRow> {
        self.core.symbols()
    }

    pub fn row(&self, address: &str) -> Option<&project_model::SymbolRow> {
        self.core.row(address)
    }

    pub fn text(&self, path: &str) -> Option<&str> {
        self.core.text(path)
    }

    pub fn diagnostics(&self, path: &str) -> &[Diagnostic] {
        self.core.diagnostics(path)
    }

    pub fn references(&self, target: &Target) -> &[Usage] {
        self.core.references(target)
    }

    pub fn freshness(&self, node: &SymbolId) -> Option<Freshness> {
        self.core.freshness(node)
    }
}

pub(crate) struct SemanticSnapshotChange {
    pub(crate) snapshot: Arc<SemanticSnapshot>,
    pub(crate) symbols: Vec<SymbolId>,
}

pub(crate) struct SnapshotOutcome {
    pub(crate) snapshot: Arc<SemanticSnapshot>,
    pub(crate) symbols: Vec<SymbolId>,
    pub(crate) history_version: u64,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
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

fn markdown_view(revision: &str, bytes: &[u8]) -> Option<MarkdownSourceView> {
    let text = std::str::from_utf8(bytes).ok()?;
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
    Some(view)
}

fn parse_delta(path: &WorkspacePath, revision: &FileRevision, bytes: &[u8]) -> FileDelta {
    let markdown = if source_kind(path) == Some(SemanticSourceKind::Document) {
        markdown_view(revision.as_str(), bytes)
    } else {
        None
    };
    parse_source(
        SourceFile::new(
            path.as_str().to_owned(),
            revision.as_str().to_owned(),
            Arc::from(bytes),
        ),
        markdown,
    )
}

fn initial_snapshot(
    manifest: &ProjectManifest,
    sources: &BTreeMap<String, SemanticSourceInput>,
) -> SemanticSnapshot {
    let mut update = SemanticUpdate::new();
    for source in sources.values() {
        update = update.with_file(parse_delta(&source.path, &source.revision, &source.bytes));
    }
    SemanticSnapshot::new(
        manifest.id().clone(),
        manifest.clone(),
        update_snapshot(None, update),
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
    local_state: ProjectLocalState,
    local_state_revision: Option<FileRevision>,
    local_state_blocked: bool,
    identity_changed: bool,
    undo: crate::project_transaction::UndoStack,
    history_version: u64,
    watch_generation: u64,
}

impl SemanticProject {
    pub(crate) async fn open(
        workspace: &Workspace,
        manifest: ProjectManifest,
        epoch: ProjectEpoch,
    ) -> Result<SemanticOpen, AppError> {
        let inputs = discover_sources(workspace).await?;
        let snapshot = Arc::new(initial_snapshot(&manifest, &inputs));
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
                    local_state,
                    local_state_revision,
                    local_state_blocked,
                    identity_changed: false,
                    undo: crate::project_transaction::UndoStack::default(),
                    history_version: 0,
                    watch_generation: 0,
                }),
                lane: Mutex::new(()),
                local_lane: Mutex::new(()),
                history: crate::project_history::ProjectHistory::default(),
            }),
            warnings,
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

    pub(crate) async fn save_local_state(
        &self,
        workspace: &Workspace,
        state: ProjectLocalState,
    ) -> Result<(), AppError> {
        let _lane = self.local_lane.lock().await;
        let (expected, blocked) = {
            let data = self.data.lock().unwrap_or_else(|error| error.into_inner());
            (data.local_state_revision.clone(), data.local_state_blocked)
        };
        if blocked {
            return Err(app_error("app.local_state_corrupt"));
        }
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
        Ok(())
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
        for path in removed {
            update = update.remove_file(path.as_str());
        }
        for source in &updates {
            update = update.with_file(parse_delta(&source.path, &source.revision, &source.bytes));
        }
        let mut changed_paths = removed.to_vec();
        changed_paths.extend(updates.iter().map(|source| source.path.clone()));
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        let previous = data.snapshot.core.clone();
        for path in removed {
            data.sources.remove(path.as_str());
        }
        for source in &updates {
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
            data.sources.insert(
                source.path.as_str().to_owned(),
                SemanticSourceRecord {
                    revision: source.revision.clone(),
                },
            );
        }
        let core = update_snapshot(Some(&previous), update);
        let symbols = changed_symbols(&previous, &core, &changed_paths);
        let current = Arc::new(SemanticSnapshot::new(
            data.manifest.id().clone(),
            data.manifest.clone(),
            core,
        ));
        data.snapshot = Arc::clone(&current);
        Ok(Some(SemanticSnapshotChange {
            snapshot: current,
            symbols,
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
        let snapshot = Arc::new(SemanticSnapshot::new(
            data.manifest.id().clone(),
            data.manifest.clone(),
            core,
        ));
        data.snapshot = Arc::clone(&snapshot);
        SemanticSnapshotChange {
            snapshot,
            symbols: Vec::new(),
        }
    }

    pub(crate) fn apply_semantic_update(
        &self,
        expected_version: u64,
        update: SemanticUpdate,
    ) -> Result<SemanticSnapshotChange, AppError> {
        let mut data = self.data.lock().unwrap_or_else(|error| error.into_inner());
        if data.snapshot.version() != expected_version {
            return Err(app_error("project_model.stale_plan"));
        }
        let mut changed_paths = Vec::new();
        for delta in update.files() {
            match WorkspacePath::parse(delta.path()) {
                Ok(path) => changed_paths.push(path),
                Err(error) => {
                    logging::debug!(
                        error.code = %error.code(),
                        "semantic update path ignored"
                    );
                }
            }
        }
        let previous = data.snapshot.core.clone();
        let core = update_snapshot(Some(&previous), update);
        let symbols = changed_symbols(&previous, &core, &changed_paths);
        let snapshot = Arc::new(SemanticSnapshot::new(
            data.manifest.id().clone(),
            data.manifest.clone(),
            core,
        ));
        data.snapshot = Arc::clone(&snapshot);
        Ok(SemanticSnapshotChange { snapshot, symbols })
    }

    pub(crate) fn complete_snapshot_update(
        &self,
        transaction: String,
        files: &[crate::project_transaction::StepFile],
        history: crate::project_transaction::HistoryOutcome,
    ) -> Result<SnapshotOutcome, AppError> {
        let mut update = SemanticUpdate::new();
        let mut changed_paths = Vec::new();
        for file in files {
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
                    update = update.with_file(parse_delta(&file.path, &revision, bytes));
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
        let (current, symbols) = if changed_paths.is_empty() {
            (Arc::clone(&data.snapshot), Vec::new())
        } else {
            let previous = data.snapshot.core.clone();
            let core = update_snapshot(Some(&previous), update);
            let symbols = changed_symbols(&previous, &core, &changed_paths);
            let current = Arc::new(SemanticSnapshot::new(
                data.manifest.id().clone(),
                data.manifest.clone(),
                core,
            ));
            (current, symbols)
        };
        data.snapshot = Arc::clone(&current);
        let history_version = match history {
            crate::project_transaction::HistoryOutcome::Record => {
                let version = data.history_version.saturating_add(1);
                data.history_version = version;
                data.undo.record(files.to_vec());
                version
            }
            crate::project_transaction::HistoryOutcome::Publish => data.history_version,
            crate::project_transaction::HistoryOutcome::Undo => {
                let version = data.history_version.saturating_add(1);
                data.history_version = version;
                data.undo.undo_succeeded();
                version
            }
            crate::project_transaction::HistoryOutcome::Redo => {
                let version = data.history_version.saturating_add(1);
                data.history_version = version;
                data.undo.redo_succeeded();
                version
            }
        };
        let can_undo = data.undo.can_undo();
        let can_redo = data.undo.can_redo();
        drop(data);
        if !removed.is_empty() {
            logging::debug!(
                transaction = %transaction,
                count = removed.len() as u64,
                "semantic sources removed"
            );
        }
        Ok(SnapshotOutcome {
            snapshot: current,
            symbols,
            history_version,
            can_undo,
            can_redo,
        })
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
    Auto,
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
        let semantic = project
            .semantic
            .as_ref()
            .ok_or_else(|| app_error("app.semantic_project_unavailable"))?;
        Ok(semantic.epoch().clone())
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

    #[expect(dead_code, reason = "generation wiring consumes this seam")]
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
        let mut update = SemanticUpdate::new();
        for fact in facts {
            update = update.with_media_facts(fact);
        }
        let change = semantic.apply_semantic_update(expected_version, update)?;
        self.publish_snapshot_change(&semantic, &change, Vec::new());
        Ok(change)
    }

    #[expect(dead_code, reason = "generation wiring consumes this seam")]
    pub(crate) fn apply_freshness_inputs(
        &self,
        expected_version: u64,
        inputs: Vec<FreshnessInput>,
        removed: Vec<SymbolId>,
    ) -> Result<SemanticSnapshotChange, AppError> {
        let semantic = self.semantic_project()?;
        let mut update = SemanticUpdate::new();
        for input in inputs {
            update = update.with_freshness_input(input);
        }
        for node in removed {
            update = update.without_freshness_input(node);
        }
        let change = semantic.apply_semantic_update(expected_version, update)?;
        self.publish_snapshot_change(&semantic, &change, Vec::new());
        Ok(change)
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

    pub async fn save_local_project_state(&self, state: ProjectLocalState) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, semantic) = handle.semantic_workspace()?;
            semantic.save_local_state(&workspace, state).await
        })
        .await
    }

    pub async fn refresh_semantic_snapshot(&self) -> Result<u64, AppError> {
        let handle = self.clone();
        self.on_runtime(async move {
            let (workspace, semantic) = handle.semantic_workspace()?;
            let _lane = semantic.lane.lock().await;
            let change = handle.rescan_semantic(&workspace, &semantic, None).await?;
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
                    .open_project(ProjectLocation::new(entry.directory().to_path_buf()))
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
                .switch_project_with_mode(location, ProjectOpenMode::Semantic)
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
                .switch_project_with_mode(location, ProjectOpenMode::SemanticCopy)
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
        if !workspace.list(&root_path).await?.is_empty() {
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
            .switch_project_with_mode(
                ProjectLocation::new(root.path().to_path_buf()),
                ProjectOpenMode::Semantic,
            )
            .await?;
        if let Some(message) = request.message
            && (!message.content().trim().is_empty() || !message.attachments().is_empty())
        {
            self.store_pending_agent_message(message)?;
        }
        logging::info!("semantic project created");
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
            let canonical_previous = match std::fs::canonicalize(&previous) {
                Ok(path) => Some(path),
                Err(error) => {
                    logging::debug!(%error, "relocate source is not canonicalizable");
                    None
                }
            };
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
            let root = WorkspaceRoot::open(&location.0).await?;
            let workspace = Workspace::new(root.clone());
            let (manifest, _) = read_manifest(&workspace).await?;
            if manifest.id().as_str() != original_id {
                return Err(app_error("app.project_identity_mismatch"));
            }
            let summary = handle
                .switch_project(
                    ProjectLocation::new(root.path().to_path_buf()),
                    ProjectOpenMode::SemanticRelocate,
                    Some(previous),
                )
                .await?;
            Ok(summary)
        })
        .await
    }

    pub(crate) fn semantic_project(&self) -> Result<Arc<SemanticProject>, AppError> {
        let state = self.state();
        let project = state.project()?;
        project
            .semantic
            .as_ref()
            .cloned()
            .ok_or_else(|| app_error("app.semantic_project_unavailable"))
    }

    pub(crate) fn semantic_workspace(&self) -> Result<(Workspace, Arc<SemanticProject>), AppError> {
        let state = self.state();
        let project = state.project()?;
        let semantic = project
            .semantic
            .as_ref()
            .cloned()
            .ok_or_else(|| app_error("app.semantic_project_unavailable"))?;
        Ok((project.workspace.clone(), semantic))
    }

    pub(crate) async fn resolve_semantic_open(
        &self,
        root: &WorkspaceRoot,
        workspace: &Workspace,
        mode: ProjectOpenMode,
    ) -> Result<Option<SemanticOpenPlan>, AppError> {
        let manifest_path = WorkspacePath::parse(MANIFEST_PATH_TEXT)?;
        match workspace.stat(&manifest_path).await {
            Ok(Some(_)) => {}
            Ok(None) => {
                return match mode {
                    ProjectOpenMode::Auto => Ok(None),
                    ProjectOpenMode::Semantic
                    | ProjectOpenMode::SemanticCopy
                    | ProjectOpenMode::SemanticRelocate => {
                        Err(app_error("project_model.unsupported_project"))
                    }
                };
            }
            Err(error) => return Err(error.into()),
        }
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
            ProjectOpenMode::Auto | ProjectOpenMode::Semantic => {
                if conflict.is_some() {
                    return Err(app_error("app.project_identity_conflict"));
                }
                Ok(Some(SemanticOpenPlan {
                    manifest,
                    revision,
                    copy: false,
                    skip_recovery: false,
                    relocate_from: None,
                }))
            }
            ProjectOpenMode::SemanticCopy => Ok(Some(SemanticOpenPlan {
                manifest,
                revision,
                copy: conflict.is_some(),
                skip_recovery: false,
                relocate_from: None,
            })),
            ProjectOpenMode::SemanticRelocate => Ok(Some(SemanticOpenPlan {
                manifest,
                revision,
                copy: false,
                skip_recovery: false,
                relocate_from: None,
            })),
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
        let opened = if plan.skip_recovery {
            let (manifest, _) = read_manifest(workspace).await?;
            SemanticProject::open(workspace, manifest, epoch).await?
        } else {
            SemanticRecovery::new(workspace.clone(), epoch)
                .recover()
                .await?
        };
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
                "project trash expiry failed on open"
            );
        }
        opened.project.history.start_monitor(
            Arc::downgrade(&self.0),
            opened.project.epoch().project().clone(),
        );
        Ok(opened)
    }

    pub(crate) async fn semantic_watch(&self, change: &WorkspaceChange) -> Result<(), AppError> {
        let (workspace, semantic) = match self.semantic_workspace() {
            Ok(value) => value,
            Err(error) if error.code().as_str() == "app.semantic_project_unavailable" => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        let _lane = semantic.lane.lock().await;
        semantic.history.note_activity();
        match change {
            WorkspaceChange::PathChanged(path) => {
                if source_kind(path).is_some() {
                    self.rescan_semantic(&workspace, &semantic, Some(vec![path.clone()]))
                        .await?;
                } else if is_media_path(path) {
                    let change = semantic.touch_snapshot();
                    self.publish_snapshot_change(&semantic, &change, vec![path.clone()]);
                }
            }
            WorkspaceChange::RescanRequired => {
                semantic.bump_watch_generation();
                let updated = self.rescan_semantic(&workspace, &semantic, None).await?;
                if updated.is_none() {
                    let change = semantic.touch_snapshot();
                    self.publish_snapshot_change(&semantic, &change, Vec::new());
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn rescan_semantic(
        &self,
        workspace: &Workspace,
        semantic: &Arc<SemanticProject>,
        paths: Option<Vec<WorkspacePath>>,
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
            match workspace.read(&path, &cancel).await {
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
                Err(error) => return Err(error.into()),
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
        let updated = semantic.apply_source_changes(&removed, updates)?;
        if let Some(change) = &updated {
            let mut changed_paths = removed;
            changed_paths.extend(update_paths);
            self.publish_snapshot_change(semantic, change, changed_paths);
        }
        Ok(updated)
    }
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
                "project repository unavailable"
            );
            Err(app_error("project_model.git_unavailable"))
        }
    }
}

async fn read_manifest(workspace: &Workspace) -> Result<(ProjectManifest, FileRevision), AppError> {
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
                    "project creation cleanup read failed"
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
                    "project creation cleanup preparation failed"
                );
                continue;
            }
        };
        if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
            logging::debug!(
                error.code = %error.code(),
                "project creation cleanup removal failed"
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
                "created project directory inspection failed"
            );
            return;
        }
    };
    if let Err(error) = workspace.remove(target.confirmed_by_user()).await {
        logging::debug!(
            error.code = %error.code(),
            "created project directory retained"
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
    let (prefix, _) = text.split_once('/')?;
    let extension = text.rsplit_once('.').map(|(_, extension)| extension)?;
    match prefix {
        "entities" if extension == "xml" => Some(SemanticSourceKind::Entity),
        "nodes" if extension == "xml" => Some(SemanticSourceKind::Node),
        "docs" if extension == "md" => Some(SemanticSourceKind::Document),
        "canvases" if extension == "json" => Some(SemanticSourceKind::Canvas),
        "results" if extension == "json" || extension == "md" => Some(SemanticSourceKind::Output),
        _ => None,
    }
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
                    "semantic source discovery skipped an unreadable file"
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
    fn initial_canvas_name_follows_the_content_language() {
        assert_eq!(initial_canvas_name("zh-CN"), "主画布");
        assert_eq!(initial_canvas_name("en"), "Main");
        assert_eq!(initial_canvas_name("fr-FR"), "Main");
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
        assert_eq!(kind("nodes/a.xml"), Some(SemanticSourceKind::Node));
        assert_eq!(kind("docs/a.md"), Some(SemanticSourceKind::Document));
        assert_eq!(kind("canvases/a.json"), Some(SemanticSourceKind::Canvas));
        assert_eq!(kind("results/a.json"), Some(SemanticSourceKind::Output));
        assert_eq!(kind("results/a.md"), Some(SemanticSourceKind::Output));
        assert_eq!(kind(".openflow/state.json"), None);
        assert_eq!(kind("media/imports/a.png"), None);
        assert_eq!(kind("entities/a.md"), None);
    }
}
