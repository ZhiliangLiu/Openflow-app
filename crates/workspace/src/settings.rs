use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::RwLock;
use std::sync::Weak;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use serde_json::Map;
use serde_json::Value;
use tokio::sync::Mutex as AsyncMutex;
use types::CancellationToken;

use crate::error::WorkspaceError;
use crate::files::FileRevision;
use crate::files::Workspace;
use crate::files::WriteMode;
use crate::path::WorkspacePath;
use crate::platform::EntryIdentity;
use crate::platform::WorkspaceRoot;
use crate::settings_watch::SettingsWatcher;

const SETTINGS_FILE: &str = "settings.json";
const PROJECT_REGISTRY: [&str; 3] = ["settings", "stores", "openflow.projectList"];

struct SettingsState {
    workspace: Workspace,
    settings: RwLock<Map<String, Value>>,
    revision: RwLock<Option<FileRevision>>,
    write_lock: AsyncMutex<()>,
}

fn stores() -> &'static Mutex<HashMap<EntryIdentity, Weak<SettingsState>>> {
    static STORES: OnceLock<Mutex<HashMap<EntryIdentity, Weak<SettingsState>>>> = OnceLock::new();
    STORES.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Clone)]
pub struct SettingsStore {
    state: Arc<SettingsState>,
}

impl SettingsStore {
    pub async fn open(data_directory: &Path) -> Result<Self, WorkspaceError> {
        let root = WorkspaceRoot::open_or_create(data_directory).await?;
        let identity = root.identity();
        if let Some(existing) = stores()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&identity)
            .and_then(Weak::upgrade)
        {
            return Ok(Self { state: existing });
        }
        let workspace = Workspace::new(root);
        let (settings, revision) = read_settings(&workspace).await?;
        let state = Arc::new(SettingsState {
            workspace,
            settings: RwLock::new(settings),
            revision: RwLock::new(revision),
            write_lock: AsyncMutex::new(()),
        });
        let mut registry = stores().lock().unwrap_or_else(|error| error.into_inner());
        if let Some(existing) = registry.get(&identity).and_then(Weak::upgrade) {
            return Ok(Self { state: existing });
        }
        registry.retain(|_, entry| entry.strong_count() > 0);
        registry.insert(identity, Arc::downgrade(&state));
        Ok(Self { state })
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        self.state
            .settings
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .get(key)
            .cloned()
    }

    pub fn snapshot(&self) -> Map<String, Value> {
        self.state
            .settings
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub async fn reload(&self) -> Result<(), WorkspaceError> {
        let _guard = self.state.write_lock.lock().await;
        let (settings, revision) = read_settings(&self.state.workspace).await?;
        *self
            .state
            .settings
            .write()
            .unwrap_or_else(|error| error.into_inner()) = settings;
        *self
            .state
            .revision
            .write()
            .unwrap_or_else(|error| error.into_inner()) = revision;
        Ok(())
    }

    pub(crate) async fn reload_if_changed(
        &self,
    ) -> Result<Option<SettingsRevision>, WorkspaceError> {
        let _guard = self.state.write_lock.lock().await;
        let cached_revision = self
            .state
            .revision
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let (settings, revision) = read_settings(&self.state.workspace).await?;
        if revision == cached_revision {
            return Ok(None);
        }
        *self
            .state
            .settings
            .write()
            .unwrap_or_else(|error| error.into_inner()) = settings;
        *self
            .state
            .revision
            .write()
            .unwrap_or_else(|error| error.into_inner()) = revision.clone();
        Ok(Some(SettingsRevision(revision)))
    }

    pub async fn set(&self, path: &[&str], value: Value) -> Result<(), WorkspaceError> {
        let _guard = self.state.write_lock.lock().await;
        self.set_locked(path, value).await
    }

    pub(crate) fn root_path(&self) -> &Path {
        self.state.workspace.root().path()
    }

    pub fn revision(&self) -> SettingsRevision {
        SettingsRevision(
            self.state
                .revision
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .clone(),
        )
    }

    pub async fn set_if(
        &self,
        expected: &SettingsRevision,
        path: &[&str],
        value: Value,
    ) -> Result<(), WorkspaceError> {
        let _guard = self.state.write_lock.lock().await;
        if &self.revision() != expected {
            return Err(WorkspaceError::Conflict);
        }
        self.set_locked(path, value).await
    }

    pub async fn set_many_if(
        &self,
        expected: &SettingsRevision,
        changes: Vec<(Vec<String>, Value)>,
    ) -> Result<(), WorkspaceError> {
        let _guard = self.state.write_lock.lock().await;
        if &self.revision() != expected {
            return Err(WorkspaceError::Conflict);
        }
        let (mut updated, current_revision) = read_settings(&self.state.workspace).await?;
        let cached_revision = self
            .state
            .revision
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if cached_revision != current_revision {
            return Err(WorkspaceError::Conflict);
        }
        if changes.is_empty() {
            return Ok(());
        }
        for (path, value) in changes {
            if path.is_empty() || path.iter().any(String::is_empty) {
                return Err(WorkspaceError::InvalidSettingsValue);
            }
            let segments: Vec<&str> = path.iter().map(String::as_str).collect();
            apply_set(&mut updated, &segments, value)?;
        }
        self.write_settings_locked(updated, current_revision).await
    }

    pub async fn watch(&self) -> Result<SettingsWatcher, WorkspaceError> {
        crate::settings_watch::watch(self).await
    }

    async fn set_locked(&self, path: &[&str], value: Value) -> Result<(), WorkspaceError> {
        if path.is_empty() || path.iter().any(|segment| segment.is_empty()) {
            return Err(WorkspaceError::InvalidSettingsValue);
        }
        let (mut updated, current_revision) = read_settings(&self.state.workspace).await?;
        let cached_revision = self
            .state
            .revision
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if cached_revision != current_revision {
            return Err(WorkspaceError::Conflict);
        }
        apply_set(&mut updated, path, value)?;
        self.write_settings_locked(updated, current_revision).await
    }

    async fn write_settings_locked(
        &self,
        updated: Map<String, Value>,
        current_revision: Option<FileRevision>,
    ) -> Result<(), WorkspaceError> {
        let mut bytes = serde_json::to_vec_pretty(&Value::Object(updated.clone()))
            .map_err(|_| WorkspaceError::InvalidSettingsValue)?;
        bytes.push(b'\n');
        let mode = match &current_revision {
            Some(revision) => WriteMode::Overwrite {
                expected: Some(revision.clone()),
            },
            None => WriteMode::CreateNew,
        };
        let started = Instant::now();
        let is_create = matches!(mode, WriteMode::CreateNew);
        let result = self
            .state
            .workspace
            .write_internal(
                &WorkspacePath::parse(SETTINGS_FILE)?,
                &bytes,
                mode,
                Some(0o600),
                None,
                None,
            )
            .await;
        let revision = match result {
            Ok(revision) => revision,
            Err(WorkspaceError::AlreadyExists) if is_create => {
                return Err(WorkspaceError::Conflict);
            }
            Err(error) => return Err(error),
        };
        *self
            .state
            .settings
            .write()
            .unwrap_or_else(|error| error.into_inner()) = updated;
        *self
            .state
            .revision
            .write()
            .unwrap_or_else(|error| error.into_inner()) = Some(revision);
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        logging::debug!(state = "success", duration_ms, "workspace.settings_saved");
        Ok(())
    }

    fn get_path(&self, path: &[&str]) -> Result<Option<Value>, WorkspaceError> {
        let mut value = Value::Object(self.snapshot());
        for key in path {
            let Value::Object(object) = value else {
                return Err(WorkspaceError::InvalidSettingsValue);
            };
            let Some(next) = object.get(*key) else {
                return Ok(None);
            };
            value = next.clone();
        }
        Ok(Some(value))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsRevision(Option<FileRevision>);

impl SettingsRevision {
    pub fn file(&self) -> Option<&FileRevision> {
        self.0.as_ref()
    }
}

#[derive(Clone, Debug)]
pub struct ProjectEntry {
    directory: PathBuf,
    name: String,
    last_opened_at: u64,
    project_id: Option<String>,
    raw: Map<String, Value>,
}

impl ProjectEntry {
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn last_opened_at(&self) -> u64 {
        self.last_opened_at
    }

    pub fn project_id(&self) -> Option<&str> {
        self.project_id.as_deref()
    }

    fn from_raw(raw: Map<String, Value>) -> Result<Self, WorkspaceError> {
        let directory = raw
            .get("directory")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .filter(|directory| directory.is_absolute())
            .ok_or(WorkspaceError::InvalidSettingsValue)?;
        let name = raw
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or(WorkspaceError::InvalidSettingsValue)?;
        let last_opened_at = raw
            .get("lastOpenedAt")
            .and_then(Value::as_u64)
            .ok_or(WorkspaceError::InvalidSettingsValue)?;
        let project_id = match raw.get("projectId") {
            None | Some(Value::Null) => None,
            Some(Value::String(project_id)) if !project_id.trim().is_empty() => {
                Some(project_id.clone())
            }
            Some(_) => return Err(WorkspaceError::InvalidSettingsValue),
        };
        Ok(Self {
            directory,
            name,
            last_opened_at,
            project_id,
            raw,
        })
    }

    fn to_raw(&self) -> Map<String, Value> {
        self.raw.clone()
    }
}

struct RegistryData {
    raw: Map<String, Value>,
    project: Option<ProjectEntry>,
    project_list: Vec<ProjectEntry>,
    scene_list: Option<Value>,
}

impl RegistryData {
    fn parse(value: Option<Value>) -> Result<Self, WorkspaceError> {
        let raw = match value {
            None => Map::new(),
            Some(Value::Object(object)) => object,
            Some(_) => return Err(WorkspaceError::InvalidSettingsValue),
        };
        let project = match raw.get("project") {
            None | Some(Value::Null) => None,
            Some(Value::Object(object)) => Some(ProjectEntry::from_raw(object.clone())?),
            Some(_) => return Err(WorkspaceError::InvalidSettingsValue),
        };
        let project_list = match raw.get("projectList") {
            None => Vec::new(),
            Some(Value::Array(entries)) => entries
                .iter()
                .map(|entry| match entry {
                    Value::Object(object) => ProjectEntry::from_raw(object.clone()),
                    _ => Err(WorkspaceError::InvalidSettingsValue),
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => return Err(WorkspaceError::InvalidSettingsValue),
        };
        let scene_list = raw.get("sceneList").cloned();
        Ok(Self {
            raw,
            project,
            project_list,
            scene_list,
        })
    }

    fn to_value(
        &self,
        project: Option<Map<String, Value>>,
        list: Vec<Map<String, Value>>,
    ) -> Value {
        let mut raw = self.raw.clone();
        raw.insert(
            "project".to_owned(),
            project.map(Value::Object).unwrap_or(Value::Null),
        );
        raw.insert(
            "projectList".to_owned(),
            Value::Array(list.into_iter().map(Value::Object).collect()),
        );
        if let Some(scene_list) = &self.scene_list {
            raw.insert("sceneList".to_owned(), scene_list.clone());
        }
        Value::Object(raw)
    }
}

#[derive(Clone)]
pub struct ProjectRegistry {
    settings: SettingsStore,
}

impl ProjectRegistry {
    pub fn new(settings: SettingsStore) -> Self {
        Self { settings }
    }

    pub fn current(&self) -> Result<Option<ProjectEntry>, WorkspaceError> {
        let registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        Ok(registry.project)
    }

    pub fn recent(&self) -> Result<Vec<ProjectEntry>, WorkspaceError> {
        let registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        Ok(registry.project_list)
    }

    pub async fn register(
        &self,
        root: &WorkspaceRoot,
        name: Option<&str>,
        previous_directory: Option<&Path>,
    ) -> Result<ProjectEntry, WorkspaceError> {
        self.register_entry(root, None, name, previous_directory)
            .await
    }

    pub async fn register_with_id(
        &self,
        root: &WorkspaceRoot,
        project_id: &str,
        name: Option<&str>,
        previous_directory: Option<&Path>,
    ) -> Result<ProjectEntry, WorkspaceError> {
        if project_id.trim().is_empty() {
            return Err(WorkspaceError::InvalidSettingsValue);
        }
        self.register_entry(root, Some(project_id), name, previous_directory)
            .await
    }

    pub fn projects_with_id(&self, project_id: &str) -> Result<Vec<ProjectEntry>, WorkspaceError> {
        let registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        let mut matches = Vec::new();
        if let Some(current) = registry
            .project
            .as_ref()
            .filter(|entry| entry.project_id() == Some(project_id))
        {
            matches.push(current.clone());
        }
        for entry in &registry.project_list {
            if entry.project_id() != Some(project_id) {
                continue;
            }
            if matches
                .iter()
                .any(|existing| existing.directory == entry.directory)
            {
                continue;
            }
            matches.push(entry.clone());
        }
        Ok(matches)
    }

    async fn register_entry(
        &self,
        root: &WorkspaceRoot,
        project_id: Option<&str>,
        name: Option<&str>,
        previous_directory: Option<&Path>,
    ) -> Result<ProjectEntry, WorkspaceError> {
        let _guard = self.settings.state.write_lock.lock().await;
        let registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        let directory = root
            .path()
            .to_str()
            .ok_or(WorkspaceError::InvalidPath)?
            .to_owned();
        let previous = previous_directory.map(canonical_path);
        let is_previous = |entry: &ProjectEntry| {
            previous_directory.is_some_and(|path| entry.directory == path)
                || previous
                    .as_deref()
                    .is_some_and(|path| entry.directory == path)
        };
        let mut matched = registry
            .project_list
            .iter()
            .find(|entry| is_previous(entry));
        let mut matched_directories = std::collections::HashSet::new();
        for entry in &registry.project_list {
            let exact = entry.directory == Path::new(&directory) || is_previous(entry);
            let same = if exact {
                true
            } else {
                match WorkspaceRoot::open(&entry.directory).await {
                    Ok(candidate) => candidate.same_directory(root),
                    Err(_) => false,
                }
            };
            if same {
                matched_directories.insert(entry.directory.clone());
                if matched.is_none() {
                    matched = Some(entry);
                }
            }
        }
        let existing_name = matched
            .map(|entry| entry.name.clone())
            .filter(|name| !name.trim().is_empty());
        let given_name = name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let fallback_name = root
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| directory.clone());
        let display_name = given_name.or(existing_name).unwrap_or(fallback_name);
        let mut raw = matched.map(ProjectEntry::to_raw).unwrap_or_default();
        raw.insert("directory".to_owned(), Value::String(directory.clone()));
        raw.insert("name".to_owned(), Value::String(display_name));
        raw.insert(
            "lastOpenedAt".to_owned(),
            Value::Number(serde_json::Number::from(now_millis())),
        );
        if let Some(project_id) = project_id {
            raw.insert("projectId".to_owned(), Value::String(project_id.to_owned()));
        }
        let entry = ProjectEntry::from_raw(raw.clone())?;
        let project_list = std::iter::once(raw)
            .chain(
                registry
                    .project_list
                    .iter()
                    .filter(|entry| !matched_directories.contains(&entry.directory))
                    .map(ProjectEntry::to_raw),
            )
            .collect();
        let value = registry.to_value(Some(entry.to_raw()), project_list);
        self.settings.set_locked(&PROJECT_REGISTRY, value).await?;
        Ok(entry)
    }

    pub async fn clear_current(&self, root: &Path) -> Result<(), WorkspaceError> {
        let _guard = self.settings.state.write_lock.lock().await;
        let registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        let canonical = canonical_path(root);
        if !registry
            .project
            .as_ref()
            .is_some_and(|entry| entry.directory == canonical || entry.directory == root)
        {
            return Ok(());
        }
        let list = registry
            .project_list
            .iter()
            .map(ProjectEntry::to_raw)
            .collect();
        let value = registry.to_value(None, list);
        self.settings.set_locked(&PROJECT_REGISTRY, value).await
    }

    pub async fn forget(&self, root: &Path) -> Result<(), WorkspaceError> {
        let _guard = self.settings.state.write_lock.lock().await;
        let registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        let canonical = canonical_path(root);
        let matches =
            |entry: &ProjectEntry| entry.directory == canonical || entry.directory == root;
        let changed = registry.project.as_ref().is_some_and(&matches)
            || registry.project_list.iter().any(&matches);
        if !changed {
            return Ok(());
        }
        let project = registry
            .project
            .as_ref()
            .filter(|entry| !matches(entry))
            .map(ProjectEntry::to_raw);
        let list = registry
            .project_list
            .iter()
            .filter(|entry| !matches(entry))
            .map(ProjectEntry::to_raw)
            .collect();
        let value = registry.to_value(project, list);
        self.settings.set_locked(&PROJECT_REGISTRY, value).await
    }

    pub async fn rename(
        &self,
        directory: &Path,
        name: &str,
    ) -> Result<ProjectEntry, WorkspaceError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(WorkspaceError::InvalidName);
        }
        let _guard = self.settings.state.write_lock.lock().await;
        let registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        let canonical = canonical_path(directory);
        let matches =
            |entry: &ProjectEntry| entry.directory == canonical || entry.directory == directory;
        let Some(mut raw) = registry
            .project_list
            .iter()
            .find(|entry| matches(entry))
            .map(ProjectEntry::to_raw)
        else {
            return Err(WorkspaceError::NotFound);
        };
        raw.insert("name".to_owned(), Value::String(name.to_owned()));
        let renamed = ProjectEntry::from_raw(raw.clone())?;
        let list = registry
            .project_list
            .iter()
            .map(|entry| {
                if matches(entry) {
                    raw.clone()
                } else {
                    entry.to_raw()
                }
            })
            .collect();
        let project = registry.project.as_ref().map(|entry| {
            if matches(entry) {
                raw.clone()
            } else {
                entry.to_raw()
            }
        });
        let value = registry.to_value(project, list);
        self.settings.set_locked(&PROJECT_REGISTRY, value).await?;
        Ok(renamed)
    }

    pub fn scenes(&self) -> Result<Vec<ProjectEntry>, WorkspaceError> {
        let registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        scene_raw(&registry)?
            .into_iter()
            .map(ProjectEntry::from_raw)
            .collect()
    }

    pub async fn register_scene(
        &self,
        root: &WorkspaceRoot,
    ) -> Result<ProjectEntry, WorkspaceError> {
        let _guard = self.settings.state.write_lock.lock().await;
        let mut registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        let canonical = canonical_path(root.path());
        let scenes = scene_raw(&registry)?;
        let mut matched = None;
        let mut remaining = Vec::with_capacity(scenes.len());
        for raw in scenes {
            let same = match raw.get("directory").and_then(Value::as_str) {
                Some(entry_directory) => {
                    let entry_path = Path::new(entry_directory);
                    if entry_path == canonical || entry_path == root.path() {
                        true
                    } else {
                        match WorkspaceRoot::open(entry_path).await {
                            Ok(candidate) => candidate.same_directory(root),
                            Err(_) => false,
                        }
                    }
                }
                None => false,
            };
            if same {
                if matched.is_none() {
                    matched = Some(raw);
                }
            } else {
                remaining.push(raw);
            }
        }
        let mut raw = matched.unwrap_or_default();
        let directory = canonical
            .to_str()
            .ok_or(WorkspaceError::InvalidPath)?
            .to_owned();
        raw.insert("directory".to_owned(), Value::String(directory.clone()));
        let existing_name = raw
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let fallback_name = root
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| directory.clone());
        raw.insert(
            "name".to_owned(),
            Value::String(existing_name.unwrap_or(fallback_name)),
        );
        raw.insert(
            "lastOpenedAt".to_owned(),
            Value::Number(serde_json::Number::from(now_millis())),
        );
        let entry = ProjectEntry::from_raw(raw.clone())?;
        let updated = std::iter::once(raw)
            .chain(remaining)
            .map(Value::Object)
            .collect();
        registry.scene_list = Some(Value::Array(updated));
        let project = registry.project.as_ref().map(ProjectEntry::to_raw);
        let list = registry
            .project_list
            .iter()
            .map(ProjectEntry::to_raw)
            .collect();
        let value = registry.to_value(project, list);
        self.settings.set_locked(&PROJECT_REGISTRY, value).await?;
        Ok(entry)
    }

    pub async fn rename_scene(
        &self,
        directory: &Path,
        name: &str,
    ) -> Result<ProjectEntry, WorkspaceError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(WorkspaceError::InvalidName);
        }
        let _guard = self.settings.state.write_lock.lock().await;
        let mut registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        let canonical = canonical_path(directory);
        let mut scenes = scene_raw(&registry)?;
        let matches = |raw: &Map<String, Value>| {
            raw.get("directory")
                .and_then(Value::as_str)
                .is_some_and(|entry| Path::new(entry) == canonical || Path::new(entry) == directory)
        };
        let Some(raw) = scenes.iter_mut().find(|raw| matches(raw)) else {
            return Err(WorkspaceError::NotFound);
        };
        raw.insert("name".to_owned(), Value::String(name.to_owned()));
        let entry = ProjectEntry::from_raw(raw.clone())?;
        registry.scene_list = Some(Value::Array(
            scenes.into_iter().map(Value::Object).collect(),
        ));
        let project = registry.project.as_ref().map(ProjectEntry::to_raw);
        let list = registry
            .project_list
            .iter()
            .map(ProjectEntry::to_raw)
            .collect();
        let value = registry.to_value(project, list);
        self.settings.set_locked(&PROJECT_REGISTRY, value).await?;
        Ok(entry)
    }

    pub async fn forget_scene(&self, directory: &Path) -> Result<(), WorkspaceError> {
        let _guard = self.settings.state.write_lock.lock().await;
        let mut registry = RegistryData::parse(self.settings.get_path(&PROJECT_REGISTRY)?)?;
        let canonical = canonical_path(directory);
        let scenes = scene_raw(&registry)?;
        let original_len = scenes.len();
        let retained = scenes
            .into_iter()
            .filter(|raw| {
                !raw.get("directory")
                    .and_then(Value::as_str)
                    .is_some_and(|entry| {
                        Path::new(entry) == canonical || Path::new(entry) == directory
                    })
            })
            .map(Value::Object)
            .collect::<Vec<_>>();
        if retained.len() == original_len {
            return Ok(());
        }
        registry.scene_list = Some(Value::Array(retained));
        let project = registry.project.as_ref().map(ProjectEntry::to_raw);
        let list = registry
            .project_list
            .iter()
            .map(ProjectEntry::to_raw)
            .collect();
        let value = registry.to_value(project, list);
        self.settings.set_locked(&PROJECT_REGISTRY, value).await
    }
}

fn scene_raw(registry: &RegistryData) -> Result<Vec<Map<String, Value>>, WorkspaceError> {
    match &registry.scene_list {
        None => Ok(Vec::new()),
        Some(Value::Array(entries)) => entries
            .iter()
            .map(|entry| match entry {
                Value::Object(object) => Ok(object.clone()),
                _ => Err(WorkspaceError::InvalidSettingsValue),
            })
            .collect(),
        Some(_) => Err(WorkspaceError::InvalidSettingsValue),
    }
}

fn canonical_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => match std::fs::canonicalize(parent) {
            Ok(canonical) => canonical.join(name),
            Err(_) => path.to_path_buf(),
        },
        _ => path.to_path_buf(),
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

async fn read_settings(
    workspace: &Workspace,
) -> Result<(Map<String, Value>, Option<FileRevision>), WorkspaceError> {
    let path = WorkspacePath::parse(SETTINGS_FILE)?;
    match workspace.read(&path, &CancellationToken::new()).await {
        Ok(content) => {
            let (bytes, revision) = content.into_parts();
            let value: Value =
                serde_json::from_slice(&bytes).map_err(|_| WorkspaceError::SettingsCorrupt)?;
            match value {
                Value::Object(object) => Ok((object, Some(revision))),
                _ => Err(WorkspaceError::SettingsCorrupt),
            }
        }
        Err(WorkspaceError::NotFound) => Ok((Map::new(), None)),
        Err(error) => Err(error),
    }
}

fn apply_set(
    settings: &mut Map<String, Value>,
    path: &[&str],
    value: Value,
) -> Result<(), WorkspaceError> {
    let (leaf, parents) = path
        .split_last()
        .ok_or(WorkspaceError::InvalidSettingsValue)?;
    let mut current = settings;
    for segment in parents {
        let entry = current
            .entry((*segment).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        current = entry
            .as_object_mut()
            .ok_or(WorkspaceError::InvalidSettingsValue)?;
    }
    current.insert((*leaf).to_owned(), value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::poll_fn;
    use std::os::unix::fs::PermissionsExt;
    use std::pin::pin;
    use std::task::Poll;

    async fn temporary_store() -> (tempfile::TempDir, SettingsStore) {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = SettingsStore::open(directory.path()).await.expect("store");
        (directory, store)
    }

    #[test]
    fn settings_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SettingsStore>();
        assert_send_sync::<ProjectRegistry>();
    }

    #[tokio::test]
    async fn registering_merges_scene_list_from_preceding_settings_write() {
        let (_directory, store) = temporary_store().await;
        let project = tempfile::tempdir().expect("project");
        let root = WorkspaceRoot::open(project.path()).await.expect("root");
        let registry = ProjectRegistry::new(store.clone());
        let guard = store.state.write_lock.lock().await;
        let mut registration = pin!(registry.register(&root, None, None));
        poll_fn(|context| {
            assert!(registration.as_mut().poll(context).is_pending());
            Poll::Ready(())
        })
        .await;

        let scene_list = serde_json::json!([{"name": "Recent scene"}]);
        store
            .set_locked(
                &["settings", "stores", "openflow.projectList", "sceneList"],
                scene_list.clone(),
            )
            .await
            .expect("update scene list");
        drop(guard);
        registration.await.expect("register project");

        assert_eq!(
            store.snapshot()["settings"]["stores"]["openflow.projectList"]["sceneList"],
            scene_list
        );
    }

    #[tokio::test]
    async fn missing_settings_use_exclusive_create() {
        let (directory, store) = temporary_store().await;
        store
            .set(&["ui"], serde_json::json!({"theme": "dark"}))
            .await
            .expect("set");
        let path = directory.path().join("settings.json");
        let metadata = std::fs::metadata(&path).expect("metadata");
        assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        let value: Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
        assert_eq!(value["ui"]["theme"], "dark");
    }

    #[tokio::test]
    async fn corrupt_settings_remain_untouched() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("settings.json");
        std::fs::write(&path, b"not json").expect("write");
        let result = SettingsStore::open(directory.path()).await;
        assert!(matches!(result, Err(WorkspaceError::SettingsCorrupt)));
        assert_eq!(std::fs::read(&path).expect("read"), b"not json");
    }

    #[tokio::test]
    async fn settings_round_trip_preserves_unknown_fields() {
        let directory = tempfile::tempdir().expect("tempdir");
        let original = serde_json::json!({
            "settings": {"stores": {"openflow.projectList": {"project": null, "projectList": [], "sceneList": []}}},
            "unknown": {"value": 1}
        });
        std::fs::write(
            directory.path().join("settings.json"),
            serde_json::to_vec(&original).expect("json"),
        )
        .expect("write");
        let store = SettingsStore::open(directory.path()).await.expect("store");
        store
            .set(&["ui"], serde_json::json!({"theme": "light"}))
            .await
            .expect("set");
        let value: Value = serde_json::from_slice(
            &std::fs::read(directory.path().join("settings.json")).expect("read"),
        )
        .expect("json");
        assert_eq!(value["unknown"]["value"], 1);
        assert_eq!(
            value["settings"]["stores"]["openflow.projectList"]["sceneList"],
            serde_json::json!([])
        );
    }

    #[tokio::test]
    async fn batch_settings_apply_in_order_and_preserve_siblings() {
        let (directory, store) = temporary_store().await;
        store
            .set(
                &["settings", "ui"],
                serde_json::json!({"theme": "light", "language": "system"}),
            )
            .await
            .expect("initial ui");
        store
            .set_many_if(
                &store.revision(),
                vec![
                    (
                        vec!["settings".into(), "ui".into(), "theme".into()],
                        serde_json::json!("dark"),
                    ),
                    (vec!["unknownRoot".into()], serde_json::json!(true)),
                    (
                        vec!["settings".into(), "general".into(), "canvas".into()],
                        serde_json::json!({"grid": 8}),
                    ),
                ],
            )
            .await
            .expect("batch");
        let value: Value = serde_json::from_slice(
            &std::fs::read(directory.path().join("settings.json")).expect("read"),
        )
        .expect("json");
        assert_eq!(value["settings"]["ui"]["theme"], "dark");
        assert_eq!(value["settings"]["ui"]["language"], "system");
        assert_eq!(value["unknownRoot"], true);
        assert_eq!(value["settings"]["general"]["canvas"]["grid"], 8);
    }

    #[tokio::test]
    async fn invalid_batch_does_not_write_earlier_changes() {
        let (directory, store) = temporary_store().await;
        let before = store.snapshot();
        let result = store
            .set_many_if(
                &store.revision(),
                vec![
                    (vec!["settings".into(), "a".into()], serde_json::json!(1)),
                    (
                        vec!["settings".into(), "a".into(), "b".into()],
                        serde_json::json!(2),
                    ),
                ],
            )
            .await;
        assert!(matches!(result, Err(WorkspaceError::InvalidSettingsValue)));
        assert_eq!(store.snapshot(), before);
        assert!(!directory.path().join("settings.json").exists());
    }

    #[tokio::test]
    async fn batch_settings_compare_disk_revision() {
        let (directory, store) = temporary_store().await;
        store
            .set(&["ui"], serde_json::json!({"theme": "light"}))
            .await
            .expect("set");
        let expected = store.revision();
        std::fs::write(
            directory.path().join("settings.json"),
            br#"{"ui":{"theme":"external"}}"#,
        )
        .expect("external write");
        let result = store
            .set_many_if(
                &expected,
                vec![(vec!["ui".into(), "theme".into()], serde_json::json!("dark"))],
            )
            .await;
        assert!(matches!(result, Err(WorkspaceError::Conflict)));
        let value: Value = serde_json::from_slice(
            &std::fs::read(directory.path().join("settings.json")).expect("read"),
        )
        .expect("json");
        assert_eq!(value["ui"]["theme"], "external");
    }

    #[tokio::test]
    async fn empty_batch_checks_revision_without_writing() {
        let (directory, store) = temporary_store().await;
        store
            .set_many_if(&store.revision(), Vec::new())
            .await
            .expect("empty batch");
        assert!(!directory.path().join("settings.json").exists());
        store
            .set(&["ui"], serde_json::json!({"theme": "light"}))
            .await
            .expect("set");
        let expected = store.revision();
        std::fs::write(
            directory.path().join("settings.json"),
            br#"{"ui":{"theme":"external"}}"#,
        )
        .expect("external write");
        let result = store.set_many_if(&expected, Vec::new()).await;
        assert!(matches!(result, Err(WorkspaceError::Conflict)));
    }
}
