use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::Instant;

use crate::*;

pub(crate) struct CanvasSlot {
    pub(crate) id: CanvasId,
    pub(crate) path: WorkspacePath,
    pub(crate) entry: WorkspaceEntryKey,
    pub(crate) session: Mutex<CanvasSession>,
    pub(crate) lane: Arc<Mutex<()>>,
    published: StdMutex<Published>,
    save: StdMutex<SlotSaveState>,
}

struct Published {
    view: Arc<CanvasView>,
    modified: bool,
}

pub(crate) struct SlotSaveState {
    pub(crate) disk_revision: FileRevision,
    pub(crate) timer: Option<tokio::task::AbortHandle>,
    pub(crate) deadline: Option<tokio::time::Instant>,
    pub(crate) save_error: Option<AppError>,
    pub(crate) external_change: Option<ExternalFileChange>,
    pub(crate) conflict: bool,
    pub(crate) saved_at: Option<Instant>,
}

impl CanvasSlot {
    pub(crate) fn new(
        id: CanvasId,
        path: WorkspacePath,
        entry: WorkspaceEntryKey,
        disk_revision: FileRevision,
        document: CanvasDocument,
    ) -> Arc<Self> {
        let session = CanvasSession::open(document);
        let view = CanvasView {
            id,
            path: path.clone(),
            document: session.shared_document(),
            edit_revision: session.edit_revision(),
            content_revision: session.content_revision(),
            can_undo: session.can_undo(),
            can_redo: session.can_redo(),
        };
        Arc::new(Self {
            id,
            path,
            entry,
            session: Mutex::new(session),
            lane: Arc::new(Mutex::new(())),
            published: StdMutex::new(Published {
                view: Arc::new(view),
                modified: false,
            }),
            save: StdMutex::new(SlotSaveState {
                disk_revision,
                timer: None,
                deadline: None,
                save_error: None,
                external_change: None,
                conflict: false,
                saved_at: None,
            }),
        })
    }

    pub(crate) fn publish(&self, session: &CanvasSession) {
        let view = CanvasView {
            id: self.id,
            path: self.path.clone(),
            document: session.shared_document(),
            edit_revision: session.edit_revision(),
            content_revision: session.content_revision(),
            can_undo: session.can_undo(),
            can_redo: session.can_redo(),
        };
        let mut published = self
            .published
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        published.view = Arc::new(view);
        published.modified = session.is_modified();
    }

    pub(crate) fn view(&self) -> CanvasView {
        let published = self
            .published
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        (*published.view).clone()
    }

    pub(crate) fn shared_view(&self) -> Arc<CanvasView> {
        let published = self
            .published
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        Arc::clone(&published.view)
    }

    pub(crate) fn is_modified(&self) -> bool {
        self.published
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .modified
    }

    pub(crate) fn save_state(&self) -> CanvasSaveState {
        let modified = self.is_modified();
        let save = self.save.lock().unwrap_or_else(|error| error.into_inner());
        CanvasSaveState {
            canvas: self.id,
            modified,
            save_error: save.save_error.clone(),
            external_change: save.external_change.clone(),
            saved_at: save.saved_at,
        }
    }

    pub(crate) fn save(&self) -> std::sync::MutexGuard<'_, SlotSaveState> {
        self.save.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn cancel_timer(&self) {
        let mut save = self.save.lock().unwrap_or_else(|error| error.into_inner());
        save.deadline = None;
        if let Some(timer) = save.timer.take() {
            timer.abort();
        }
    }
}

impl Drop for CanvasSlot {
    fn drop(&mut self) {
        let save = self
            .save
            .get_mut()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(timer) = save.timer.take() {
            timer.abort();
        }
    }
}
