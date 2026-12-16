use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;
use std::time::Instant;

use types::CancellationToken;
use workspace::WriteMode;

use crate::perf::micros;
use crate::perf::millis;
use crate::*;

const MAX_DOCUMENT_BYTES: u64 = 20 * 1024 * 1024;

static SLOW_OPEN_WARN: AtomicU64 = AtomicU64::new(crate::perf::WARN_NEVER);

struct OpenTiming {
    requested_at: Instant,
    started_at: Instant,
    state_lock: Duration,
    read: Duration,
    decode: Duration,
    bytes: u64,
}

impl OpenTiming {
    fn new(requested_at: Instant, started_at: Instant) -> Self {
        Self {
            requested_at,
            started_at,
            state_lock: Duration::ZERO,
            read: Duration::ZERO,
            decode: Duration::ZERO,
            bytes: 0,
        }
    }

    fn finish(&self) {
        let total = self.requested_at.elapsed();
        let total_ms = millis(total);
        logging::debug!(
            target: "document::perf",
            queue_us = micros(self.started_at.saturating_duration_since(self.requested_at)),
            state_lock_us = micros(self.state_lock),
            read_us = micros(self.read),
            decode_us = micros(self.decode),
            total_ms,
            bytes = self.bytes,
            "document.perf_open"
        );
        if total_ms > crate::perf::SLOW_THRESHOLD_MS
            && crate::perf::allow_slow_operation(&SLOW_OPEN_WARN)
        {
            logging::warn!(
                target: "document::perf",
                operation = 0_u64,
                duration_ms = total_ms,
                threshold_ms = crate::perf::SLOW_THRESHOLD_MS,
                bytes = self.bytes,
                "document.perf_slow_operation"
            );
        }
    }
}

pub(crate) struct DocumentSlot {
    pub(crate) id: DocumentId,
    path: StateMutex<WorkspacePath>,
    entry: StateMutex<WorkspaceEntryKey>,
    pub(crate) lane: Arc<Mutex<()>>,
    pub(crate) state: StateMutex<DocumentState>,
}

pub(crate) struct DocumentState {
    pub(crate) revision: FileRevision,
    pub(crate) encoding: TextEncoding,
    pub(crate) text: Arc<str>,
    pub(crate) save_error: Option<AppError>,
    pub(crate) external_change: Option<ExternalFileChange>,
    pub(crate) saved_at: Option<std::time::Instant>,
}

impl DocumentSlot {
    pub(crate) fn path(&self) -> WorkspacePath {
        self.path
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub(crate) fn entry(&self) -> WorkspaceEntryKey {
        self.entry
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn set_identity(&self, path: WorkspacePath, entry: WorkspaceEntryKey) {
        *self.path.lock().unwrap_or_else(|error| error.into_inner()) = path;
        *self.entry.lock().unwrap_or_else(|error| error.into_inner()) = entry;
    }

    pub(crate) fn save_state(&self) -> DocumentSaveState {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        DocumentSaveState {
            document: self.id,
            path: self.path(),
            save_error: state.save_error.clone(),
            external_change: state.external_change.clone(),
            saved_at: state.saved_at,
        }
    }

    pub(crate) fn view(&self) -> DocumentView {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        DocumentView {
            id: self.id,
            path: self.path(),
            text: Arc::clone(&state.text),
            encoding: state.encoding,
            revision: state.revision.clone(),
        }
    }
}

impl AppHandle {
    pub async fn open_document(&self, path: &WorkspacePath) -> Result<DocumentView, AppError> {
        let requested_at = Instant::now();
        let handle = self.clone();
        let path = path.clone();
        self.on_runtime(async move {
            let mut timing = OpenTiming::new(requested_at, Instant::now());
            let result = handle.open_document_inner(path, &mut timing).await;
            timing.finish();
            result
        })
        .await
    }

    pub fn document_save_state(&self, id: &DocumentId) -> Result<DocumentSaveState, AppError> {
        let slot = {
            let state = self.state();
            Arc::clone(state.document(id)?)
        };
        Ok(slot.save_state())
    }

    pub fn open_document_paths(&self) -> Vec<WorkspacePath> {
        let state = self.state();
        state
            .project
            .iter()
            .flat_map(|project| project.documents.values())
            .map(|document| document.path())
            .collect()
    }

    async fn open_document_inner(
        &self,
        path: WorkspacePath,
        timing: &mut OpenTiming,
    ) -> Result<DocumentView, AppError> {
        let (project_id, workspace) = {
            let lock_started = Instant::now();
            let state = self.state();
            timing.state_lock += lock_started.elapsed();
            state.available()?;
            let project = state.project()?;
            (project.id, project.workspace.clone())
        };
        let read_started = Instant::now();
        let snapshot = workspace
            .read_limited(&path, MAX_DOCUMENT_BYTES, &CancellationToken::new())
            .await?;
        timing.read = read_started.elapsed();
        let path = snapshot.path().clone();
        let entry = snapshot.entry_key().clone();
        let (bytes, revision) = snapshot.into_parts();
        timing.bytes = bytes.len() as u64;
        let decode_started = Instant::now();
        let decoded = decode_text_bytes(&bytes);
        timing.decode = decode_started.elapsed();
        let (text, encoding) = decoded?;
        let lock_started = Instant::now();
        let mut state = self.state();
        timing.state_lock += lock_started.elapsed();
        state.available()?;
        let project = state.project()?;
        if project.id != project_id {
            return Err(app_error("app.not_found"));
        }
        if let Some((_, slot)) = project
            .documents
            .iter()
            .find(|(_, slot)| slot.entry() == entry || slot.path() == path)
        {
            return Ok(slot.view());
        }
        let id = DocumentId(state.id());
        let slot = Arc::new(DocumentSlot {
            id,
            path: StateMutex::new(path),
            entry: StateMutex::new(entry),
            lane: Arc::new(Mutex::new(())),
            state: StateMutex::new(DocumentState {
                revision,
                encoding,
                text: Arc::from(text),
                save_error: None,
                external_change: None,
                saved_at: None,
            }),
        });
        let view = slot.view();
        if let Some(project) = &mut state.project {
            project.documents.insert(id, slot);
        }
        Ok(view)
    }

    pub fn document_view(&self, document: &DocumentId) -> Result<DocumentView, AppError> {
        let state = self.state();
        let project = state.project()?;
        project
            .documents
            .get(document)
            .map(|slot| slot.view())
            .ok_or_else(|| app_error("app.not_found"))
    }

    pub async fn save_document(
        &self,
        document: &DocumentId,
        text: String,
        resolution: Option<SaveResolution>,
    ) -> Result<DocumentView, AppError> {
        let handle = self.clone();
        let document = *document;
        self.on_runtime(async move { handle.save_document_inner(document, text, resolution).await })
            .await
    }

    async fn save_document_inner(
        &self,
        document: DocumentId,
        text: String,
        resolution: Option<SaveResolution>,
    ) -> Result<DocumentView, AppError> {
        self.state().available()?;
        let (project_id, workspace, slot) = {
            let state = self.state();
            let project = state.project()?;
            let slot = Arc::clone(
                project
                    .documents
                    .get(&document)
                    .ok_or_else(|| app_error("app.not_found"))?,
            );
            (project.id, project.workspace.clone(), slot)
        };
        let lane = Arc::clone(&slot.lane);
        let _lane = lane.lock().await;
        match resolution {
            Some(SaveResolution::Reload { .. }) => {
                let snapshot = workspace
                    .read_limited(&slot.path(), MAX_DOCUMENT_BYTES, &CancellationToken::new())
                    .await?;
                let path = snapshot.path().clone();
                let entry = snapshot.entry_key().clone();
                let (bytes, revision) = snapshot.into_parts();
                let (text, encoding) = decode_text_bytes(&bytes)?;
                let mut state = self.state();
                state.available()?;
                let project = state.project()?;
                if project.id != project_id || !project.documents.contains_key(&slot.id) {
                    return Err(app_error("app.not_found"));
                }
                if project
                    .documents
                    .iter()
                    .any(|(other, candidate)| *other != slot.id && candidate.entry() == entry)
                {
                    return Err(app_error("app.conflict"));
                }
                let new_id = DocumentId(state.id());
                let new_slot = Arc::new(DocumentSlot {
                    id: new_id,
                    path: StateMutex::new(path),
                    entry: StateMutex::new(entry),
                    lane: Arc::new(Mutex::new(())),
                    state: StateMutex::new(DocumentState {
                        revision,
                        encoding,
                        text: Arc::from(text),
                        save_error: None,
                        external_change: None,
                        saved_at: None,
                    }),
                });
                let view = new_slot.view();
                if let Some(project) = &mut state.project {
                    project.documents.remove(&slot.id);
                    project.documents.insert(new_id, new_slot);
                }
                state.emit(AppEvent::DocumentReloaded {
                    previous: slot.id,
                    document: new_id,
                });
                drop(state);
                logging::info!(document_id = %new_id, encoding = "detected", "app.document_reloaded");
                Ok(view)
            }
            Some(SaveResolution::SaveCopy(target)) => {
                let encoding = slot
                    .state
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .encoding;
                let bytes = encode_text_bytes(&text, encoding);
                workspace
                    .write(&target, &bytes, WriteMode::CreateNew)
                    .await?;
                Ok(slot.view())
            }
            Some(SaveResolution::Overwrite { observed_revision }) => {
                let mode = match observed_revision {
                    Some(revision) => WriteMode::Overwrite {
                        expected: Some(revision),
                    },
                    None => WriteMode::CreateNew,
                };
                self.write_document_slot(&workspace, &slot, text, mode, true)
                    .await
            }
            None => {
                let revision = slot
                    .state
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .revision
                    .clone();
                self.write_document_slot(
                    &workspace,
                    &slot,
                    text,
                    WriteMode::Overwrite {
                        expected: Some(revision),
                    },
                    true,
                )
                .await
            }
        }
    }

    async fn write_document_slot(
        &self,
        workspace: &Workspace,
        slot: &Arc<DocumentSlot>,
        text: String,
        mode: WriteMode,
        record_conflict: bool,
    ) -> Result<DocumentView, AppError> {
        let encoding = slot
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .encoding;
        let bytes = encode_text_bytes(&text, encoding);
        match workspace
            .write_checked(&slot.path(), &bytes, mode, &slot.entry())
            .await
        {
            Ok(revision) => {
                {
                    let mut state = slot.state.lock().unwrap_or_else(|error| error.into_inner());
                    state.revision = revision.clone();
                    state.text = Arc::from(text);
                    state.save_error = None;
                    state.external_change = None;
                    state.saved_at = Some(std::time::Instant::now());
                }
                let mut state = self.state();
                if state
                    .project
                    .as_ref()
                    .and_then(|project| project.documents.get(&slot.id))
                    .is_some_and(|current| Arc::ptr_eq(current, slot))
                {
                    state.emit(AppEvent::DocumentSaved {
                        document: slot.id,
                        revision: revision.clone(),
                    });
                }
                Ok(slot.view())
            }
            Err(WorkspaceError::Conflict | WorkspaceError::AlreadyExists) if record_conflict => {
                let observed = workspace
                    .read(&slot.path(), &CancellationToken::new())
                    .await;
                let change = match observed {
                    Ok(snapshot) => {
                        let (_, revision) = snapshot.into_parts();
                        Some(ExternalFileChange::Modified { revision })
                    }
                    Err(WorkspaceError::NotFound) => Some(ExternalFileChange::Removed),
                    Err(_) => None,
                };
                {
                    let mut state = slot.state.lock().unwrap_or_else(|error| error.into_inner());
                    state.save_error = Some(app_error("app.conflict"));
                    state.external_change = change;
                }
                let mut state = self.state();
                if state
                    .project
                    .as_ref()
                    .and_then(|project| project.documents.get(&slot.id))
                    .is_some_and(|current| Arc::ptr_eq(current, slot))
                {
                    state.emit(AppEvent::DocumentSaveFailed {
                        document: slot.id,
                        error: app_error("app.conflict"),
                    });
                }
                logging::warn!(
                    document_id = %slot.id,
                    error.code = "app.conflict",
                    state = "conflict",
                    "app.document_save_failed"
                );
                Err(app_error("app.conflict"))
            }
            Err(error) => {
                let error: AppError = error.into();
                {
                    let mut state = slot.state.lock().unwrap_or_else(|error| error.into_inner());
                    state.save_error = Some(error.clone());
                }
                let mut state = self.state();
                if state
                    .project
                    .as_ref()
                    .and_then(|project| project.documents.get(&slot.id))
                    .is_some_and(|current| Arc::ptr_eq(current, slot))
                {
                    state.emit(AppEvent::DocumentSaveFailed {
                        document: slot.id,
                        error: error.clone(),
                    });
                }
                Err(error)
            }
        }
    }

    pub async fn close_document(&self, document: &DocumentId) -> Result<(), AppError> {
        let handle = self.clone();
        let document = *document;
        self.on_runtime(async move {
            let slot = {
                let state = handle.state();
                let project = state.project()?;
                Arc::clone(
                    project
                        .documents
                        .get(&document)
                        .ok_or_else(|| app_error("app.not_found"))?,
                )
            };
            let lane = Arc::clone(&slot.lane);
            let _lane = lane.lock().await;
            let mut state = handle.state();
            if let Some(project) = &mut state.project {
                project.documents.remove(&slot.id);
            }
            Ok(())
        })
        .await
    }

    pub(crate) async fn refresh_document_external_change(
        &self,
        project_id: u64,
        path: &WorkspacePath,
    ) {
        let (workspace, slots) = {
            let state = self.state();
            let Ok(project) = state.project() else {
                return;
            };
            if project.id != project_id {
                return;
            }
            let slots = project
                .documents
                .values()
                .filter(|slot| paths_match(&slot.path(), path))
                .cloned()
                .collect::<Vec<_>>();
            (project.workspace.clone(), slots)
        };
        for slot in slots {
            let lane = Arc::clone(&slot.lane);
            let _lane = lane.lock().await;
            let observed = workspace
                .read(&slot.path(), &CancellationToken::new())
                .await;
            let change = match observed {
                Ok(snapshot) => {
                    let same_entry = snapshot.entry_key() == &slot.entry();
                    let (_, revision) = snapshot.into_parts();
                    let baseline = slot
                        .state
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .revision
                        .clone();
                    if same_entry && revision == baseline {
                        None
                    } else {
                        Some(ExternalFileChange::Modified { revision })
                    }
                }
                Err(WorkspaceError::NotFound) => Some(ExternalFileChange::Removed),
                Err(_) => continue,
            };
            let mut state = slot.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.external_change != change {
                state.external_change = change.clone();
                drop(state);
                let mut app_state = self.state();
                let still_open = app_state.project.as_ref().is_some_and(|project| {
                    project.id == project_id
                        && project
                            .documents
                            .values()
                            .any(|active| Arc::ptr_eq(active, &slot))
                });
                if still_open {
                    app_state.emit(AppEvent::ExternalChange {
                        path: slot.path(),
                        change,
                    });
                }
            }
        }
    }

    pub(crate) async fn coordinate_entry_change(
        &self,
        from: &WorkspacePath,
        to: Option<&WorkspacePath>,
    ) {
        let (workspace, slots, semantic) = {
            let state = self.state();
            let Ok(project) = state.project() else {
                return;
            };
            let slots = project
                .documents
                .values()
                .filter(|slot| paths_match(&slot.path(), from))
                .cloned()
                .collect::<Vec<_>>();
            (
                project.workspace.clone(),
                slots,
                Arc::clone(&project.semantic),
            )
        };
        semantic.forget_file_revisions_below(from);
        if let Some(target) = to {
            semantic.forget_file_revisions_below(target);
        }
        for slot in slots {
            let lane = Arc::clone(&slot.lane);
            let _lane = lane.lock().await;
            match to {
                Some(target) => {
                    let suffix = slot
                        .path()
                        .as_str()
                        .strip_prefix(from.as_str())
                        .unwrap_or_default()
                        .trim_start_matches('/')
                        .to_owned();
                    let new_path = if suffix.is_empty() {
                        target.clone()
                    } else {
                        match target.join(&suffix) {
                            Ok(path) => path,
                            Err(_) => continue,
                        }
                    };
                    let observed = workspace.read(&new_path, &CancellationToken::new()).await;
                    let Ok(snapshot) = observed else {
                        continue;
                    };
                    let entry = snapshot.entry_key().clone();
                    let (_, revision) = snapshot.into_parts();
                    let mut state = slot.state.lock().unwrap_or_else(|error| error.into_inner());
                    state.revision = revision;
                    state.external_change = None;
                    drop(state);
                    slot.set_identity(new_path, entry);
                }
                None => {
                    let mut state = self.state();
                    if let Some(project) = &mut state.project {
                        project.documents.remove(&slot.id);
                    }
                }
            }
        }
    }

    pub(crate) async fn close_all_for_project(&self, project_id: u64) {
        let slots = {
            let state = self.state();
            let Some(project) = state
                .project
                .as_ref()
                .filter(|project| project.id == project_id)
            else {
                return;
            };
            project.documents.values().cloned().collect::<Vec<_>>()
        };
        for slot in slots {
            let lane = Arc::clone(&slot.lane);
            let _lane = lane.lock().await;
        }
        let mut state = self.state();
        if let Some(project) = &mut state.project
            && project.id == project_id
        {
            project.documents.clear();
        }
    }

    pub(crate) async fn lock_document_for_replace(
        &self,
        path: &WorkspacePath,
    ) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        let slot = {
            let state = self.state();
            state.project.as_ref().and_then(|project| {
                project
                    .documents
                    .values()
                    .find(|slot| paths_match(&slot.path(), path))
                    .cloned()
            })
        }?;
        Some(Arc::clone(&slot.lane).lock_owned().await)
    }

    pub(crate) fn notify_open_document_replaced(
        &self,
        project_id: u64,
        path: &WorkspacePath,
        revision: FileRevision,
    ) {
        let slot = {
            let state = self.state();
            state
                .project
                .as_ref()
                .filter(|project| project.id == project_id)
                .and_then(|project| {
                    project
                        .documents
                        .values()
                        .find(|slot| paths_match(&slot.path(), path))
                        .cloned()
                })
        };
        let Some(slot) = slot else {
            return;
        };
        let change = Some(ExternalFileChange::Modified { revision });
        let mut state = slot.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.external_change != change {
            state.external_change = change.clone();
            drop(state);
            let mut app_state = self.state();
            let still_open = app_state.project.as_ref().is_some_and(|project| {
                project.id == project_id
                    && project
                        .documents
                        .values()
                        .any(|active| Arc::ptr_eq(active, &slot))
            });
            if still_open {
                app_state.emit(AppEvent::ExternalChange {
                    path: slot.path(),
                    change,
                });
            }
        }
    }
}

fn paths_match(path: &WorkspacePath, changed: &WorkspacePath) -> bool {
    path == changed
        || path
            .as_str()
            .strip_prefix(changed.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) fn decode_text_bytes(bytes: &[u8]) -> Result<(String, TextEncoding), AppError> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, false);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return decode_utf8(rest, TextEncoding::Utf8Bom);
    }
    decode_utf8(bytes, TextEncoding::Utf8)
}

fn decode_utf8(bytes: &[u8], encoding: TextEncoding) -> Result<(String, TextEncoding), AppError> {
    if bytes.contains(&0) {
        return Err(app_error("app.unsupported_text_encoding"));
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| app_error("app.unsupported_text_encoding"))?;
    Ok((text.to_owned(), encoding))
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Result<(String, TextEncoding), AppError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(app_error("app.unsupported_text_encoding"));
    }
    let units = bytes.chunks(2).map(|chunk| {
        if little_endian {
            u16::from_le_bytes([chunk[0], chunk[1]])
        } else {
            u16::from_be_bytes([chunk[0], chunk[1]])
        }
    });
    let mut text = String::new();
    for decoded in char::decode_utf16(units) {
        let character = decoded.map_err(|_| app_error("app.unsupported_text_encoding"))?;
        if character == '\0' {
            return Err(app_error("app.unsupported_text_encoding"));
        }
        text.push(character);
    }
    Ok((
        text,
        if little_endian {
            TextEncoding::Utf16Le
        } else {
            TextEncoding::Utf16Be
        },
    ))
}

pub(crate) fn encode_text_bytes(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => {
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(text.as_bytes());
            bytes
        }
        TextEncoding::Utf16Le => {
            let mut bytes = vec![0xFF, 0xFE];
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes
        }
        TextEncoding::Utf16Be => {
            let mut bytes = vec![0xFE, 0xFF];
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }
            bytes
        }
    }
}
