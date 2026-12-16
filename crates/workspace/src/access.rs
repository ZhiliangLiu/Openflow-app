use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::Weak;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use tokio::sync::Notify;
use types::CancellationToken;

use crate::error::WorkspaceError;
use crate::path::WorkspacePath;
use crate::platform::EntryIdentity;
use crate::platform::WorkspaceEntryKey;

const MAX_READERS: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum StructuralKey {
    Existing(String),
    Missing { ancestor: WorkspaceEntryKey },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StructuralEntry {
    pub(crate) key: StructuralKey,
    pub(crate) path: WorkspacePath,
}

#[derive(Default)]
struct EntryState {
    readers: usize,
    writer: bool,
    waiters: VecDeque<Arc<Waiter>>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum WaitMode {
    Read,
    Write,
}

struct Waiter {
    mode: WaitMode,
    key: WorkspaceEntryKey,
    path: WorkspacePath,
    notify: Notify,
    granted: AtomicBool,
}

struct PendingWaiter<'a> {
    coordinator: &'a Coordinator,
    waiter: Option<Arc<Waiter>>,
}

impl Drop for PendingWaiter<'_> {
    fn drop(&mut self) {
        if let Some(waiter) = &self.waiter {
            self.coordinator.cancel_waiter(waiter);
        }
    }
}

struct State {
    entries: HashMap<WorkspaceEntryKey, EntryState>,
    active_paths: HashMap<WorkspaceEntryKey, WorkspacePath>,
    structural: Vec<StructuralEntry>,
}

pub(crate) struct Coordinator {
    state: Mutex<State>,
}

fn coordinators() -> &'static Mutex<HashMap<EntryIdentity, Weak<Coordinator>>> {
    static COORDINATORS: OnceLock<Mutex<HashMap<EntryIdentity, Weak<Coordinator>>>> =
        OnceLock::new();
    COORDINATORS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn coordinator_for(identity: EntryIdentity) -> Arc<Coordinator> {
    let mut registry = coordinators()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(existing) = registry.get(&identity).and_then(Weak::upgrade) {
        return existing;
    }
    registry.retain(|_, entry| entry.strong_count() > 0);
    let coordinator = Arc::new(Coordinator {
        state: Mutex::new(State {
            entries: HashMap::new(),
            active_paths: HashMap::new(),
            structural: Vec::new(),
        }),
    });
    registry.insert(identity, Arc::downgrade(&coordinator));
    coordinator
}

impl Coordinator {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) async fn acquire_read(
        self: &Arc<Self>,
        key: WorkspaceEntryKey,
        path: WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<ReadPermit, WorkspaceError> {
        self.acquire(key.clone(), path, WaitMode::Read, cancel)
            .await?;
        Ok(ReadPermit {
            coordinator: self.clone(),
            key,
        })
    }

    pub(crate) async fn acquire_write(
        self: &Arc<Self>,
        key: WorkspaceEntryKey,
        path: WorkspacePath,
        cancel: &CancellationToken,
    ) -> Result<WritePermit, WorkspaceError> {
        self.acquire(key.clone(), path, WaitMode::Write, cancel)
            .await?;
        Ok(WritePermit {
            coordinator: self.clone(),
            key,
        })
    }

    async fn acquire(
        self: &Arc<Self>,
        key: WorkspaceEntryKey,
        path: WorkspacePath,
        mode: WaitMode,
        cancel: &CancellationToken,
    ) -> Result<(), WorkspaceError> {
        let waiter = {
            let mut state = self.lock();
            if state
                .structural
                .iter()
                .any(|active| active.path.overlaps(&path))
            {
                return Err(WorkspaceError::Busy);
            }
            let entry = state.entries.entry(key.clone()).or_default();
            let available = match mode {
                WaitMode::Read => {
                    !entry.writer && entry.waiters.is_empty() && entry.readers < MAX_READERS
                }
                WaitMode::Write => !entry.writer && entry.readers == 0 && entry.waiters.is_empty(),
            };
            if available {
                match mode {
                    WaitMode::Read => entry.readers += 1,
                    WaitMode::Write => entry.writer = true,
                }
                state.active_paths.insert(key, path);
                return Ok(());
            }
            let waiter = Arc::new(Waiter {
                mode,
                key: key.clone(),
                path,
                notify: Notify::new(),
                granted: AtomicBool::new(false),
            });
            entry.waiters.push_back(waiter.clone());
            waiter
        };

        let mut pending = PendingWaiter {
            coordinator: self,
            waiter: Some(waiter.clone()),
        };
        let notified = waiter.notify.notified();
        tokio::select! {
            _ = notified => {}
            _ = cancel.cancelled() => return Err(WorkspaceError::Cancelled),
        }
        if waiter.granted.load(Ordering::Acquire) {
            pending.waiter = None;
            return Ok(());
        }
        Err(WorkspaceError::Cancelled)
    }

    fn cancel_waiter(&self, waiter: &Waiter) {
        let mut state = self.lock();
        if waiter.granted.load(Ordering::Acquire) {
            release(&mut state, &waiter.key, waiter.mode);
            dispatch(&mut state, &waiter.key);
            return;
        }
        if let Some(entry) = state.entries.get_mut(&waiter.key)
            && let Some(position) = entry
                .waiters
                .iter()
                .position(|candidate| std::ptr::eq(candidate.as_ref(), waiter))
        {
            entry.waiters.remove(position);
            if entry.waiters.is_empty() && entry.readers == 0 && !entry.writer {
                state.entries.remove(&waiter.key);
            }
        }
        dispatch(&mut state, &waiter.key);
    }

    pub(crate) fn try_acquire_structural(
        self: &Arc<Self>,
        mut requests: Vec<StructuralEntry>,
    ) -> Result<StructuralPermit, WorkspaceError> {
        requests.sort_by(|left, right| left.path.as_str().cmp(right.path.as_str()));
        requests.dedup_by(|left, right| left.key == right.key && left.path == right.path);
        let mut state = self.lock();
        if state
            .active_paths
            .values()
            .chain(state.structural.iter().map(|entry| &entry.path))
            .any(|active| {
                requests
                    .iter()
                    .any(|request| active.overlaps(&request.path))
            })
        {
            return Err(WorkspaceError::Busy);
        }
        state.structural.extend(requests.iter().cloned());
        Ok(StructuralPermit {
            coordinator: self.clone(),
            requests,
        })
    }
}

fn release(state: &mut State, key: &WorkspaceEntryKey, mode: WaitMode) {
    let (readers, writer, waiters_empty) = {
        let Some(entry) = state.entries.get_mut(key) else {
            return;
        };
        match mode {
            WaitMode::Read => entry.readers = entry.readers.saturating_sub(1),
            WaitMode::Write => entry.writer = false,
        }
        (entry.readers, entry.writer, entry.waiters.is_empty())
    };
    if readers == 0 && !writer {
        state.active_paths.remove(key);
    }
    if readers == 0 && !writer && waiters_empty {
        state.entries.remove(key);
    }
}

enum DispatchAction {
    Stop,
    GrantRead(Arc<Waiter>),
    GrantWrite(Arc<Waiter>),
}

fn dispatch(state: &mut State, key: &WorkspaceEntryKey) {
    loop {
        if let Some(front) = state
            .entries
            .get(key)
            .and_then(|entry| entry.waiters.front())
            && state
                .structural
                .iter()
                .any(|active| active.path.overlaps(&front.path))
        {
            return;
        }
        let action = {
            let Some(entry) = state.entries.get_mut(key) else {
                return;
            };
            let Some(front) = entry.waiters.front().cloned() else {
                return;
            };
            match front.mode {
                WaitMode::Read => {
                    if entry.writer || entry.readers >= MAX_READERS {
                        DispatchAction::Stop
                    } else {
                        entry.waiters.pop_front();
                        entry.readers += 1;
                        DispatchAction::GrantRead(front)
                    }
                }
                WaitMode::Write => {
                    if entry.writer || entry.readers > 0 {
                        DispatchAction::Stop
                    } else {
                        entry.waiters.pop_front();
                        entry.writer = true;
                        DispatchAction::GrantWrite(front)
                    }
                }
            }
        };
        match action {
            DispatchAction::Stop => return,
            DispatchAction::GrantRead(waiter) => {
                state.active_paths.insert(key.clone(), waiter.path.clone());
                waiter.granted.store(true, Ordering::Release);
                waiter.notify.notify_one();
            }
            DispatchAction::GrantWrite(waiter) => {
                state.active_paths.insert(key.clone(), waiter.path.clone());
                waiter.granted.store(true, Ordering::Release);
                waiter.notify.notify_one();
                return;
            }
        }
    }
}

pub(crate) struct ReadPermit {
    coordinator: Arc<Coordinator>,
    key: WorkspaceEntryKey,
}

impl Drop for ReadPermit {
    fn drop(&mut self) {
        let mut state = self.coordinator.lock();
        release(&mut state, &self.key, WaitMode::Read);
        dispatch(&mut state, &self.key);
    }
}

pub(crate) struct WritePermit {
    coordinator: Arc<Coordinator>,
    key: WorkspaceEntryKey,
}

impl Drop for WritePermit {
    fn drop(&mut self) {
        let mut state = self.coordinator.lock();
        release(&mut state, &self.key, WaitMode::Write);
        dispatch(&mut state, &self.key);
    }
}

pub(crate) struct StructuralPermit {
    coordinator: Arc<Coordinator>,
    requests: Vec<StructuralEntry>,
}

impl Drop for StructuralPermit {
    fn drop(&mut self) {
        let mut state = self.coordinator.lock();
        state.structural.retain(|active| {
            !self
                .requests
                .iter()
                .any(|request| request.key == active.key && request.path == active.path)
        });
        let keys = state.entries.keys().cloned().collect::<Vec<_>>();
        for key in keys {
            dispatch(&mut state, &key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::task::Context;
    use std::task::Poll;
    use std::task::Waker;
    use std::time::Duration;

    fn key(name: &str) -> WorkspaceEntryKey {
        WorkspaceEntryKey::new(
            EntryIdentity {
                device: 1,
                inode: 2,
            },
            name.to_owned(),
        )
    }

    fn path(text: &str) -> WorkspacePath {
        WorkspacePath::parse(text).expect("path")
    }

    fn structural(text: &str) -> StructuralEntry {
        StructuralEntry {
            key: StructuralKey::Existing(text.to_owned()),
            path: path(text),
        }
    }

    #[tokio::test]
    async fn queued_writer_precedes_later_reader() {
        let coordinator = coordinator_for(EntryIdentity {
            device: 10,
            inode: 20,
        });
        let reader = coordinator
            .acquire_read(key("a"), path("a"), &CancellationToken::new())
            .await
            .expect("reader");
        let writer = tokio::spawn({
            let coordinator = coordinator.clone();
            async move {
                coordinator
                    .acquire_write(key("a"), path("a"), &CancellationToken::new())
                    .await
                    .expect("writer")
            }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        let later_reader = tokio::spawn({
            let coordinator = coordinator.clone();
            async move {
                coordinator
                    .acquire_read(key("a"), path("a"), &CancellationToken::new())
                    .await
                    .expect("later reader")
            }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        drop(reader);
        let permit = tokio::time::timeout(Duration::from_secs(1), writer)
            .await
            .expect("writer granted")
            .expect("writer task");
        assert!(!later_reader.is_finished());
        drop(permit);
        later_reader.abort();
    }

    #[tokio::test]
    async fn cancelled_wait_does_not_hold_permits() {
        let coordinator = coordinator_for(EntryIdentity {
            device: 11,
            inode: 21,
        });
        let writer = coordinator
            .acquire_write(key("a"), path("a"), &CancellationToken::new())
            .await
            .expect("writer");
        let cancel = CancellationToken::new();
        let waiting = tokio::spawn({
            let coordinator = coordinator.clone();
            let cancel = cancel.clone();
            async move { coordinator.acquire_read(key("a"), path("a"), &cancel).await }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel.cancel();
        let result = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .expect("cancel")
            .expect("task");
        assert!(matches!(result, Err(WorkspaceError::Cancelled)));
        drop(writer);
        coordinator
            .acquire_read(key("a"), path("a"), &CancellationToken::new())
            .await
            .expect("reader after cancel");
    }

    #[tokio::test]
    async fn dropping_queued_or_granted_waiters_releases_access() {
        let coordinator = coordinator_for(EntryIdentity {
            device: 13,
            inode: 23,
        });
        let cancel = CancellationToken::new();
        let mut context = Context::from_waker(Waker::noop());
        for grant_before_drop in [false, true] {
            let reader = coordinator
                .acquire_read(key("a"), path("a"), &cancel)
                .await
                .expect("reader");
            let mut waiting = Box::pin(coordinator.acquire_write(key("a"), path("a"), &cancel));
            assert!(matches!(waiting.as_mut().poll(&mut context), Poll::Pending));
            if grant_before_drop {
                drop(reader);
                drop(waiting);
            } else {
                drop(waiting);
                drop(reader);
            }
            tokio::time::timeout(
                Duration::from_secs(1),
                coordinator.acquire_write(key("a"), path("a"), &cancel),
            )
            .await
            .expect("waiter released")
            .expect("writer");
        }
    }

    #[tokio::test]
    async fn overlap_is_busy() {
        let coordinator = coordinator_for(EntryIdentity {
            device: 12,
            inode: 22,
        });
        let reader = coordinator
            .acquire_read(key("a/b"), path("a/b"), &CancellationToken::new())
            .await
            .expect("reader");
        assert!(matches!(
            coordinator.try_acquire_structural(vec![structural("a")]),
            Err(WorkspaceError::Busy)
        ));
        drop(reader);
        coordinator
            .try_acquire_structural(vec![structural("a")])
            .expect("structural");
    }
}
