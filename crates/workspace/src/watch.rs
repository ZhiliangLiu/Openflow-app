use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

use notify::Event;
use notify::EventKind;
use notify::RecursiveMode;
use notify::Watcher;
use tokio::sync::mpsc;
use tokio::sync::mpsc::Receiver;

use crate::error::WorkspaceError;
use crate::files::Workspace;
use crate::journal::JOURNAL_DIRECTORY;
use crate::journal::is_in_flight;
use crate::path::WorkspacePath;
use crate::platform::EntryIdentity;

#[non_exhaustive]
#[derive(Debug)]
pub enum WorkspaceChange {
    PathChanged(WorkspacePath),
    RescanRequired,
}

pub struct WorkspaceWatcher {
    _watcher: notify::RecommendedWatcher,
    receiver: Receiver<Event>,
    pending: VecDeque<WorkspaceChange>,
    root: PathBuf,
    identity: EntryIdentity,
    rescan: Arc<AtomicBool>,
    degraded: bool,
    ended: bool,
}

impl WorkspaceWatcher {
    pub async fn next(&mut self) -> Option<WorkspaceChange> {
        loop {
            if self.ended {
                return None;
            }
            if !root_is_current(&self.root, self.identity) {
                self.ended = true;
                return None;
            }
            if self.rescan.swap(false, Ordering::AcqRel) {
                self.pending.clear();
                self.drain_receiver();
                self.report_degraded();
                return Some(WorkspaceChange::RescanRequired);
            }
            if let Some(change) = self.pending.pop_front() {
                return Some(change);
            }
            let event = tokio::select! {
                event = self.receiver.recv() => event,
                _ = tokio::time::sleep(Duration::from_millis(250)) => continue,
            };
            let Some(event) = event else {
                self.ended = true;
                return None;
            };
            if self.rescan.swap(false, Ordering::AcqRel) {
                self.pending.clear();
                self.drain_receiver();
                self.report_degraded();
                return Some(WorkspaceChange::RescanRequired);
            }
            match map_event(&self.root, self.identity, event) {
                Ok(changes) => self.pending.extend(changes),
                Err(()) => {
                    self.pending.clear();
                    self.drain_receiver();
                    self.report_degraded();
                    return Some(WorkspaceChange::RescanRequired);
                }
            }
        }
    }

    pub fn drain_pending(&mut self) -> Vec<WorkspaceChange> {
        if self.ended {
            return Vec::new();
        }
        if self.rescan.swap(false, Ordering::AcqRel) {
            self.pending.clear();
            self.drain_receiver();
            self.report_degraded();
            return vec![WorkspaceChange::RescanRequired];
        }
        loop {
            match self.receiver.try_recv() {
                Ok(event) => match map_event(&self.root, self.identity, event) {
                    Ok(changes) => self.pending.extend(changes),
                    Err(()) => {
                        self.pending.clear();
                        self.drain_receiver();
                        self.report_degraded();
                        return vec![WorkspaceChange::RescanRequired];
                    }
                },
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    self.ended = true;
                    break;
                }
            }
        }
        std::mem::take(&mut self.pending).into_iter().collect()
    }

    fn drain_receiver(&mut self) {
        while self.receiver.try_recv().is_ok() {}
    }

    fn report_degraded(&mut self) {
        if self.degraded {
            return;
        }
        self.degraded = true;
        logging::warn!(
            state = "degraded",
            "error.code" = "workspace.io",
            "workspace watcher needs rescan"
        );
    }
}

impl Workspace {
    pub async fn watch(&self) -> Result<WorkspaceWatcher, WorkspaceError> {
        let root_path = self.root().path().to_path_buf();
        let identity = self.root().identity();
        if !root_is_current(&root_path, identity) {
            return Err(WorkspaceError::NotFound);
        }
        let rescan = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = mpsc::channel(256);
        let callback_rescan = rescan.clone();
        let watcher = notify::recommended_watcher(move |result| {
            queue_event(result, &sender, &callback_rescan);
        })
        .map_err(|error| {
            WorkspaceError::io("watch project", Some(&root_path), io::Error::other(error))
        })?;
        let mut watcher = watcher;
        watcher
            .watch(&root_path, RecursiveMode::Recursive)
            .map_err(|error| {
                WorkspaceError::io("watch project", Some(&root_path), io::Error::other(error))
            })?;
        Ok(WorkspaceWatcher {
            _watcher: watcher,
            receiver,
            pending: VecDeque::new(),
            root: root_path,
            identity,
            rescan,
            degraded: false,
            ended: false,
        })
    }
}

fn queue_event(result: notify::Result<Event>, sender: &mpsc::Sender<Event>, rescan: &AtomicBool) {
    if rescan.load(Ordering::Acquire) {
        return;
    }
    if let Ok(event) = result
        && !event.need_rescan()
        && sender.try_send(event).is_ok()
    {
        return;
    }
    rescan.store(true, Ordering::Release);
}

fn root_is_current(path: &Path, identity: EntryIdentity) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            metadata.is_dir() && EntryIdentity::from_std_metadata(&metadata) == identity
        }
        Err(_) => false,
    }
}

fn map_event(
    root: &Path,
    identity: EntryIdentity,
    event: Event,
) -> Result<Vec<WorkspaceChange>, ()> {
    match event.kind {
        EventKind::Access(_) => return Ok(Vec::new()),
        EventKind::Any
        | EventKind::Other
        | EventKind::Create(_)
        | EventKind::Modify(_)
        | EventKind::Remove(_) => {}
    }
    let mut changes = Vec::new();
    for path in event.paths {
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let Some(text) = relative.to_str() else {
            return Err(());
        };
        if text.is_empty() {
            continue;
        }
        if text.split('/').any(crate::operations::is_temporary_name) {
            continue;
        }
        if text.split('/').any(|segment| segment == ".git") {
            continue;
        }
        if text == JOURNAL_DIRECTORY || text.starts_with(".openflow/journal/") {
            continue;
        }
        let path = WorkspacePath::parse(text).map_err(|_| ())?;
        if is_in_flight(identity, &path) {
            continue;
        }
        changes.push(WorkspaceChange::PathChanged(path));
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::WorkspaceRoot;
    use notify::event::Flag;
    use notify::event::ModifyKind;

    #[tokio::test]
    async fn native_rescan_flag_requires_rescan() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        let workspace = Workspace::new(root);
        let mut watcher = workspace.watch().await.expect("watcher");
        let (sender, receiver) = mpsc::channel(1);
        watcher.receiver = receiver;
        let event = Event::new(EventKind::Other)
            .add_path(watcher.root.clone())
            .set_flag(Flag::Rescan);
        queue_event(Ok(event), &sender, &watcher.rescan);
        let change = tokio::time::timeout(Duration::from_secs(1), watcher.next())
            .await
            .expect("rescan event");
        assert!(matches!(change, Some(WorkspaceChange::RescanRequired)));
    }

    #[tokio::test]
    async fn outside_write_and_rename_are_hints() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        let workspace = Workspace::new(root);
        let mut watcher = workspace.watch().await.expect("watcher");
        std::fs::write(directory.path().join("hint.txt"), b"value").expect("write");
        let change = tokio::time::timeout(Duration::from_secs(5), watcher.next())
            .await
            .expect("event")
            .expect("change");
        assert!(
            matches!(change, WorkspaceChange::PathChanged(_)),
            "{change:?}"
        );
        std::fs::rename(
            directory.path().join("hint.txt"),
            directory.path().join("moved.txt"),
        )
        .expect("rename");
        let change = tokio::time::timeout(Duration::from_secs(5), watcher.next())
            .await
            .expect("event")
            .expect("change");
        assert!(
            matches!(change, WorkspaceChange::PathChanged(_)),
            "{change:?}"
        );
    }

    #[tokio::test]
    async fn pending_events_drain_without_waiting() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        let workspace = Workspace::new(root);
        let mut watcher = workspace.watch().await.expect("watcher");
        let (sender, receiver) = mpsc::channel(4);
        watcher.receiver = receiver;
        let mut changes = Vec::new();
        for _ in 0..4 {
            sender
                .send(
                    Event::new(EventKind::Create(notify::event::CreateKind::File))
                        .add_path(directory.path().join("a.xml")),
                )
                .await
                .expect("queue event");
            changes = watcher.drain_pending();
            if matches!(
                changes.first(),
                Some(WorkspaceChange::PathChanged(path)) if path.as_str() == "a.xml"
            ) {
                break;
            }
        }
        assert_eq!(
            changes.len(),
            1,
            "change queued during the initial scan must drain"
        );
        assert!(matches!(
            changes.first(),
            Some(WorkspaceChange::PathChanged(path)) if path.as_str() == "a.xml"
        ));
        assert!(
            !watcher
                .drain_pending()
                .iter()
                .any(|change| matches!(change, WorkspaceChange::PathChanged(_)))
        );
    }

    #[test]
    fn journal_records_are_not_reported_as_project_changes() {
        let directory = tempfile::tempdir().expect("tempdir");
        let identity = EntryIdentity {
            device: 1,
            inode: 2,
        };
        let event = Event::new(EventKind::Modify(ModifyKind::Any)).add_path(
            directory
                .path()
                .join(".openflow/journal/record/intent.json"),
        );
        let changes = map_event(directory.path(), identity, event).expect("map journal event");
        assert!(changes.is_empty());
    }

    #[test]
    fn git_directory_events_are_not_reported_as_project_changes() {
        let directory = tempfile::tempdir().expect("tempdir");
        let identity = EntryIdentity {
            device: 1,
            inode: 2,
        };
        for name in [".git/HEAD", ".git/objects/ab/cdef", ".git/index.lock"] {
            let event = Event::new(EventKind::Modify(ModifyKind::Any))
                .add_path(directory.path().join(name));
            let changes = map_event(directory.path(), identity, event).expect("map git event");
            assert!(changes.is_empty(), "{name}");
        }
        let event = Event::new(EventKind::Modify(ModifyKind::Any))
            .add_path(directory.path().join(".gitignore"));
        let changes = map_event(directory.path(), identity, event).expect("map ignore file event");
        assert!(matches!(
            changes.as_slice(),
            [WorkspaceChange::PathChanged(path)] if path.as_str() == ".gitignore"
        ));
    }

    #[tokio::test]
    async fn replaced_root_closes_watcher() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open_blocking(directory.path()).expect("root");
        let workspace = Workspace::new(root);
        let mut watcher = workspace.watch().await.expect("watcher");
        let moved = directory.path().with_extension("moved");
        std::fs::rename(directory.path(), &moved).expect("move root");
        std::fs::create_dir(directory.path()).expect("replacement root");
        let change = tokio::time::timeout(Duration::from_secs(5), watcher.next())
            .await
            .expect("watcher ended");
        assert!(change.is_none());
        std::fs::remove_dir(directory.path()).expect("remove replacement");
        std::fs::rename(&moved, directory.path()).expect("restore");
    }
}
