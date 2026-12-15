use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use super::*;

pub(crate) const WATCH_BATCH_MAX_EVENTS: usize = 256;
pub(crate) const WATCH_BATCH_BUDGET: Duration = Duration::from_millis(12);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct WatchBatchMetrics {
    pub raw_events: u64,
    pub batches: u64,
    pub deduplicated_paths: u64,
    pub rescan_batches: u64,
    pub document_refreshes: u64,
    pub semantic_publishes: u64,
    pub isolated_read_errors: u64,
}

#[derive(Default)]
pub(crate) struct WatchBatchCounters {
    raw_events: AtomicU64,
    batches: AtomicU64,
    deduplicated_paths: AtomicU64,
    rescan_batches: AtomicU64,
    document_refreshes: AtomicU64,
    semantic_publishes: AtomicU64,
    isolated_read_errors: AtomicU64,
}

impl WatchBatchCounters {
    pub(crate) fn record_batch(
        &self,
        raw_event_count: usize,
        deduplicated_path_count: usize,
        rescan_required: bool,
    ) {
        self.raw_events
            .fetch_add(raw_event_count as u64, Ordering::Relaxed);
        self.batches.fetch_add(1, Ordering::Relaxed);
        self.deduplicated_paths
            .fetch_add(deduplicated_path_count as u64, Ordering::Relaxed);
        if rescan_required {
            self.rescan_batches.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn record_document_refreshes(&self, count: usize) {
        self.document_refreshes
            .fetch_add(count as u64, Ordering::Relaxed);
    }

    pub(crate) fn record_semantic_publish(&self) {
        self.semantic_publishes.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn record_isolated_read_error(&self) {
        self.isolated_read_errors.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn snapshot(&self) -> WatchBatchMetrics {
        WatchBatchMetrics {
            raw_events: self.raw_events.load(Ordering::Relaxed),
            batches: self.batches.load(Ordering::Relaxed),
            deduplicated_paths: self.deduplicated_paths.load(Ordering::Relaxed),
            rescan_batches: self.rescan_batches.load(Ordering::Relaxed),
            document_refreshes: self.document_refreshes.load(Ordering::Relaxed),
            semantic_publishes: self.semantic_publishes.load(Ordering::Relaxed),
            isolated_read_errors: self.isolated_read_errors.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CoalescedWatchBatch {
    pub(crate) raw_event_count: usize,
    pub(crate) rescan_required: bool,
    pub(crate) paths: Vec<WorkspacePath>,
}

impl CoalescedWatchBatch {
    pub(crate) fn from_single(change: &workspace::WorkspaceChange) -> Self {
        match change {
            workspace::WorkspaceChange::PathChanged(path) => Self {
                raw_event_count: 1,
                rescan_required: false,
                paths: vec![path.clone()],
            },
            workspace::WorkspaceChange::RescanRequired | _ => Self {
                raw_event_count: 1,
                rescan_required: true,
                paths: Vec::new(),
            },
        }
    }
}

pub(crate) fn coalesce_watch_changes(
    changes: Vec<workspace::WorkspaceChange>,
) -> CoalescedWatchBatch {
    let raw_event_count = changes.len();
    let mut rescan_required = false;
    let mut seen_paths = BTreeSet::new();
    let mut paths = Vec::new();
    for change in changes {
        match change {
            workspace::WorkspaceChange::PathChanged(path) => {
                if !rescan_required && seen_paths.insert(path.as_str().to_owned()) {
                    paths.push(path);
                }
            }
            workspace::WorkspaceChange::RescanRequired | _ => {
                rescan_required = true;
                paths.clear();
                seen_paths.clear();
            }
        }
    }
    CoalescedWatchBatch {
        raw_event_count,
        rescan_required,
        paths,
    }
}

pub(super) async fn watch_project(
    shared: Weak<Shared>,
    project_id: u64,
    mut watcher: workspace::WorkspaceWatcher,
) {
    let mut overflow = VecDeque::new();
    loop {
        let first_change = match overflow.pop_front() {
            Some(change) => change,
            None => match watcher.next().await {
                Some(change) => change,
                None => break,
            },
        };
        let mut batch_events = Vec::with_capacity(WATCH_BATCH_MAX_EVENTS.min(16));
        batch_events.push(first_change);
        let started = Instant::now();
        while batch_events.len() < WATCH_BATCH_MAX_EVENTS && started.elapsed() < WATCH_BATCH_BUDGET
        {
            if let Some(change) = overflow.pop_front() {
                batch_events.push(change);
                continue;
            }
            let pending = watcher.drain_pending();
            if pending.is_empty() {
                break;
            }
            for change in pending {
                if batch_events.len() < WATCH_BATCH_MAX_EVENTS {
                    batch_events.push(change);
                } else {
                    overflow.push_back(change);
                }
            }
        }
        let Some(shared_handle) = shared.upgrade() else {
            return;
        };
        let handle = AppHandle(shared_handle);
        if !process_watch_batch(&handle, project_id, batch_events, false).await {
            return;
        }
    }
    if let Some(shared_handle) = shared.upgrade() {
        let handle = AppHandle(shared_handle);
        let mut state = handle.state();
        if state
            .project
            .as_ref()
            .is_some_and(|project| project.id == project_id)
        {
            state.capability_unavailable(watcher_error(None));
        }
    }
}

pub(super) async fn process_watch_changes(
    handle: &AppHandle,
    project_id: u64,
    changes: Vec<workspace::WorkspaceChange>,
    is_startup: bool,
) -> bool {
    let mut queue = VecDeque::from(changes);
    while !queue.is_empty() {
        let count = queue.len().min(WATCH_BATCH_MAX_EVENTS);
        let batch_events = queue.drain(..count).collect::<Vec<_>>();
        if !process_watch_batch(handle, project_id, batch_events, is_startup).await {
            return false;
        }
    }
    true
}

pub(super) async fn process_watch_batch(
    handle: &AppHandle,
    project_id: u64,
    changes: Vec<workspace::WorkspaceChange>,
    is_startup: bool,
) -> bool {
    if changes.is_empty() {
        return true;
    }
    let batch = coalesce_watch_changes(changes);
    let (documents, metrics) = {
        let mut state = handle.state();
        let Some(project) = state
            .project
            .as_mut()
            .filter(|project| project.id == project_id)
        else {
            return false;
        };
        project.watch_revision = project.watch_revision.saturating_add(1);
        let metrics = Arc::clone(&project.watch_metrics);
        metrics.record_batch(
            batch.raw_event_count,
            batch.paths.len(),
            batch.rescan_required,
        );
        let insensitive = project.case_insensitive_root;
        let document_paths = project
            .documents
            .values()
            .map(|document| document.path())
            .collect::<Vec<_>>();
        let documents = refresh_document_targets_for_batch(&batch, &document_paths, insensitive);
        (documents, metrics)
    };
    if !documents.is_empty() {
        metrics.record_document_refreshes(documents.len());
    }
    for path in documents {
        handle
            .refresh_document_external_change(project_id, &path)
            .await;
    }
    if let Err(error) = handle
        .semantic_watch_batch_for_project(project_id, &batch)
        .await
    {
        if is_startup {
            logging::warn!(
                error.code = %error.code(),
                "app.initial_semantic_snapshot_watch_refresh_failed"
            );
        } else {
            logging::warn!(
                error.code = %error.code(),
                "app.semantic_snapshot_watch_refresh_failed"
            );
        }
    }
    true
}

pub(super) fn watcher_error(cause: Option<ErrorCode>) -> AppError {
    let mut error = AppError::builder(ErrorCode::from_static("app.workspace_watcher_unavailable"));
    if let Some(cause) = cause {
        error = error.cause(cause);
    }
    error.build()
}

fn refresh_document_targets_for_batch(
    batch: &CoalescedWatchBatch,
    paths: &[WorkspacePath],
    insensitive: bool,
) -> Vec<WorkspacePath> {
    if batch.rescan_required {
        return paths.to_vec();
    }
    paths
        .iter()
        .filter(|path| {
            batch
                .paths
                .iter()
                .any(|changed| path_matches(path.as_str(), changed.as_str(), insensitive))
        })
        .cloned()
        .collect()
}

fn path_matches(path: &str, changed: &str, insensitive: bool) -> bool {
    if insensitive {
        let path = path.to_lowercase();
        let changed = changed.to_lowercase();
        path == changed
            || path
                .strip_prefix(&changed)
                .is_some_and(|rest| rest.starts_with('/'))
    } else {
        path == changed
            || path
                .strip_prefix(changed)
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> WorkspacePath {
        WorkspacePath::parse(text).expect("path")
    }

    async fn test_app_with_project(name: &str) -> (tempfile::TempDir, App, AppHandle, ProjectSummary, u64) {
        let temp = tempfile::tempdir().expect("tempdir");
        let data = temp.path().join("data");
        let install = temp.path().join("install");
        let project_directory = temp.path().join(name);
        std::fs::create_dir_all(&project_directory).expect("project directory");
        std::fs::create_dir_all(&data).expect("data");
        std::fs::create_dir_all(&install).expect("install");
        let config = AppConfig::new(
            data,
            install,
            LogConfig::new(temp.path().join("logs"), "0.1.0").with_stderr(false),
        )
        .with_lock_directory(temp.path().join("locks"))
        .with_runtime(tokio::runtime::Handle::current());
        let app = App::start(config, PlatformPorts::default())
            .await
            .expect("start");
        let handle = app.handle();
        let summary = handle
            .create_semantic_project(NewSemanticProject::new(project_directory, name))
            .await
            .expect("create project");
        let project_id = {
            let mut state = handle.state();
            let project = state.project.as_mut().expect("project");
            if let Some(watcher) = project.watcher.take() {
                watcher.abort();
            }
            project.id
        };
        (temp, app, handle, summary, project_id)
    }

    #[test]
    fn changed_documents_refresh_only_affected_files() {
        let first = path("docs/one.md");
        let second = path("docs/two.md");
        let paths = [first, second];
        let batch = coalesce_watch_changes(vec![workspace::WorkspaceChange::PathChanged(path(
            "docs/one.md",
        ))]);
        assert_eq!(
            refresh_document_targets_for_batch(&batch, &paths, false),
            vec![path("docs/one.md")]
        );
    }

    #[test]
    fn rescan_refreshes_every_document() {
        let first = path("docs/one.md");
        let second = path("docs/two.md");
        let paths = [first, second];
        let batch = coalesce_watch_changes(vec![workspace::WorkspaceChange::RescanRequired]);
        assert_eq!(
            refresh_document_targets_for_batch(&batch, &paths, false),
            paths
        );
    }

    #[test]
    fn case_insensitive_paths_match() {
        let document = path("Canvas.md");
        let paths = [document.clone()];
        let batch = coalesce_watch_changes(vec![workspace::WorkspaceChange::PathChanged(path(
            "canvas.md",
        ))]);
        assert_eq!(
            refresh_document_targets_for_batch(&batch, &paths, true),
            vec![document]
        );
        assert!(refresh_document_targets_for_batch(&batch, &paths, false).is_empty());
    }

    #[test]
    fn unmatched_changes_refresh_nothing() {
        let paths = [path("docs/one.md")];
        let batch = coalesce_watch_changes(vec![workspace::WorkspaceChange::PathChanged(path(
            "other/file.txt",
        ))]);
        assert!(refresh_document_targets_for_batch(&batch, &paths, false).is_empty());
    }

    #[test]
    fn duplicate_writes_deduplicate_paths_and_refresh_each_document_once() {
        let changes = (0..10)
            .map(|_| workspace::WorkspaceChange::PathChanged(path("docs/one.md")))
            .chain(std::iter::once(workspace::WorkspaceChange::PathChanged(
                path("docs"),
            )))
            .collect::<Vec<_>>();
        let batch = coalesce_watch_changes(changes);
        assert_eq!(batch.raw_event_count, 11);
        assert!(!batch.rescan_required);
        assert_eq!(batch.paths, vec![path("docs/one.md"), path("docs")]);

        let open_documents = [path("docs/one.md"), path("docs/two.md")];
        assert_eq!(
            refresh_document_targets_for_batch(&batch, &open_documents, false),
            vec![path("docs/one.md"), path("docs/two.md")]
        );
    }

    #[tokio::test]
    async fn burst_of_two_hundred_files_coalesces_into_single_semantic_publish() {
        let (_temp, mut app, handle, summary, project_id) =
            test_app_with_project("burst-project").await;
        let docs_directory = summary.directory().join("docs");
        std::fs::create_dir_all(&docs_directory).expect("docs dir");

        let mut changes = Vec::with_capacity(200);
        for index in 0..200 {
            let relative = format!("docs/burst_{index:03}.md");
            let file_path = summary.directory().join(&relative);
            std::fs::write(&file_path, format!("# Burst {index}\n")).expect("write burst file");
            changes.push(workspace::WorkspaceChange::PathChanged(path(&relative)));
        }

        let before = handle.watch_batch_metrics();
        assert!(process_watch_changes(&handle, project_id, changes, false).await);
        let after = handle.watch_batch_metrics();

        assert_eq!(after.raw_events - before.raw_events, 200);
        assert_eq!(after.batches - before.batches, 1);
        assert_eq!(after.deduplicated_paths - before.deduplicated_paths, 200);
        assert_eq!(after.semantic_publishes - before.semantic_publishes, 1);

        let snapshot = handle.semantic_snapshot().expect("snapshot");
        assert!(snapshot.core().text("docs/burst_000.md").is_some());
        assert!(snapshot.core().text("docs/burst_199.md").is_some());

        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn duplicate_writes_to_same_path_coalesce_to_single_refresh_and_publish() {
        let (_temp, mut app, handle, summary, project_id) =
            test_app_with_project("dedup-project").await;
        let doc_path = path("docs/repeated.md");
        let absolute_path = summary.directory().join("docs/repeated.md");
        std::fs::create_dir_all(summary.directory().join("docs")).expect("docs dir");
        std::fs::write(&absolute_path, "# Initial\n").expect("write initial");

        let opened = handle.open_document(&doc_path).await.expect("open");
        assert_eq!(opened.text().as_ref(), "# Initial\n");

        std::fs::write(&absolute_path, "# Updated content with longer length\n").expect("write updated");
        let duplicate_changes = (0..16)
            .map(|_| workspace::WorkspaceChange::PathChanged(doc_path.clone()))
            .collect::<Vec<_>>();

        let before = handle.watch_batch_metrics();
        assert!(process_watch_changes(&handle, project_id, duplicate_changes, false).await);
        let after = handle.watch_batch_metrics();

        assert_eq!(after.raw_events - before.raw_events, 16);
        assert_eq!(after.batches - before.batches, 1);
        assert_eq!(after.deduplicated_paths - before.deduplicated_paths, 1);
        assert_eq!(after.document_refreshes - before.document_refreshes, 1);
        assert_eq!(after.semantic_publishes - before.semantic_publishes, 1);

        let snapshot = handle.semantic_snapshot().expect("snapshot");
        assert!(snapshot.core().text("docs/repeated.md").is_some());

        app.shutdown().await.expect("shutdown");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn single_item_read_error_is_isolated_without_aborting_valid_paths() {
        use std::os::unix::fs::PermissionsExt;

        let (_temp, mut app, handle, summary, project_id) =
            test_app_with_project("error-isolation-project").await;
        let docs_directory = summary.directory().join("docs");
        std::fs::create_dir_all(&docs_directory).expect("docs dir");

        let valid_first = docs_directory.join("valid_first.md");
        let unreadable = docs_directory.join("unreadable.md");
        let valid_second = docs_directory.join("valid_second.md");
        std::fs::write(&valid_first, "# Valid First\n").expect("write first");
        std::fs::write(&unreadable, "# Secret\n").expect("write unreadable");
        std::fs::write(&valid_second, "# Valid Second\n").expect("write second");

        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000");

        let changes = vec![
            workspace::WorkspaceChange::PathChanged(path("docs/valid_first.md")),
            workspace::WorkspaceChange::PathChanged(path("docs/unreadable.md")),
            workspace::WorkspaceChange::PathChanged(path("docs/valid_second.md")),
        ];

        let before = handle.watch_batch_metrics();
        assert!(process_watch_changes(&handle, project_id, changes, false).await);
        let after = handle.watch_batch_metrics();

        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644))
            .expect("restore permissions");

        assert!(after.isolated_read_errors > before.isolated_read_errors);
        let snapshot = handle.semantic_snapshot().expect("snapshot");
        assert!(snapshot.core().text("docs/valid_first.md").is_some());
        assert!(snapshot.core().text("docs/valid_second.md").is_some());
        let first_doc = handle.open_document(&path("docs/valid_first.md")).await.expect("open first");
        let second_doc = handle.open_document(&path("docs/valid_second.md")).await.expect("open second");
        assert_eq!(first_doc.text().as_ref(), "# Valid First\n");
        assert_eq!(second_doc.text().as_ref(), "# Valid Second\n");

        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn rescan_required_overflow_recovers_full_project_state() {
        let (_temp, mut app, handle, summary, project_id) =
            test_app_with_project("rescan-project").await;
        let docs_directory = summary.directory().join("docs");
        std::fs::create_dir_all(&docs_directory).expect("docs dir");
        std::fs::write(docs_directory.join("overflow.md"), "# Recovered\n").expect("write");

        let generation_before = handle.semantic_watch_generation().expect("generation");
        let before = handle.watch_batch_metrics();
        let changes = vec![
            workspace::WorkspaceChange::PathChanged(path("docs/ignored_by_rescan.md")),
            workspace::WorkspaceChange::RescanRequired,
        ];
        assert!(process_watch_changes(&handle, project_id, changes, false).await);
        let after = handle.watch_batch_metrics();
        let generation_after = handle.semantic_watch_generation().expect("generation");

        assert_eq!(after.rescan_batches - before.rescan_batches, 1);
        assert!(generation_after > generation_before);
        let snapshot = handle.semantic_snapshot().expect("snapshot");
        assert!(snapshot.core().text("docs/overflow.md").is_some());
        let recovered_doc = handle.open_document(&path("docs/overflow.md")).await.expect("open recovered");
        assert_eq!(recovered_doc.text().as_ref(), "# Recovered\n");

        app.shutdown().await.expect("shutdown");
    }

    #[tokio::test]
    async fn stale_project_batch_is_ignored_after_project_switch() {
        let (temp, mut app, handle, _first_summary, first_project_id) =
            test_app_with_project("first-project").await;
        let second_directory = temp.path().join("second-project");
        std::fs::create_dir_all(&second_directory).expect("second directory");
        let second_summary = handle
            .create_semantic_project(NewSemanticProject::new(second_directory, "second-project"))
            .await
            .expect("second project");

        std::fs::create_dir_all(second_summary.directory().join("docs")).expect("docs");
        std::fs::write(
            second_summary.directory().join("docs/only_second.md"),
            "# Second\n",
        )
        .expect("write second");

        let before = handle.watch_batch_metrics();
        let processed = process_watch_changes(
            &handle,
            first_project_id,
            vec![workspace::WorkspaceChange::PathChanged(path(
                "docs/only_second.md",
            ))],
            false,
        )
        .await;
        let after = handle.watch_batch_metrics();

        assert!(!processed);
        assert_eq!(after, before);

        app.shutdown().await.expect("shutdown");
    }
}
