use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use connectors::{
    BrowserClient, BrowserEvent, BrowserInput, BrowserInputTarget, BrowserOptions,
    BrowserSessionId, BrowserState, RequestContext,
};
use types::{CancellationToken, TaskId};
use workspace::{PrivateTemporaryDirectory, PrivateTemporaryRoot};

use crate::*;

const BROWSER_INPUT_TIMEOUT: Duration = Duration::from_secs(10);

struct BrowserEntry {
    owner: Weak<Shared>,
    project: std::path::PathBuf,
    revision: ConnectorSettingsRevision,
    client: BrowserClient,
    owner_id: TaskId,
    temporary: PrivateTemporaryDirectory,
}

static BROWSERS: OnceLock<Mutex<Vec<BrowserEntry>>> = OnceLock::new();
static BROWSER_INIT: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
static VIEWS: OnceLock<Mutex<Vec<ViewRegistration>>> = OnceLock::new();

fn browsers() -> &'static Mutex<Vec<BrowserEntry>> {
    BROWSERS.get_or_init(|| Mutex::new(Vec::new()))
}

fn browser_init() -> &'static tokio::sync::Mutex<()> {
    BROWSER_INIT.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn views() -> &'static Mutex<Vec<ViewRegistration>> {
    VIEWS.get_or_init(|| Mutex::new(Vec::new()))
}

#[derive(Default)]
struct ViewGate {
    revoked: AtomicBool,
    target: Mutex<Option<BrowserInputTarget>>,
}

struct ViewRegistration {
    owner: Weak<Shared>,
    session: BrowserSessionId,
    gate: Arc<ViewGate>,
    client: BrowserClient,
    owner_id: TaskId,
}

struct ClientBrowserSession {
    client: BrowserClient,
    owner: TaskId,
    events: connectors::BrowserEvents,
}

impl ConnectorBrowserSession for ClientBrowserSession {
    fn next<'a>(&'a mut self) -> PortFuture<'a, Option<ConnectorBrowserViewEvent>> {
        Box::pin(async move { self.events.next().await })
    }

    fn input<'a>(
        &'a self,
        target: BrowserInputTarget,
        input: BrowserInput,
    ) -> PortFuture<'a, Result<BrowserState, AppError>> {
        Box::pin(async move {
            let context = input_context();
            self.client
                .input(&self.owner, target, input, context)
                .await
                .map_err(AppError::from)
        })
    }
}

struct AppBrowserSession {
    handle: AppHandle,
    client: BrowserClient,
    owner: TaskId,
    session: BrowserSessionId,
    inner: Box<dyn ConnectorBrowserSession>,
    gate: Arc<ViewGate>,
}

impl ConnectorBrowserSession for AppBrowserSession {
    fn next<'a>(&'a mut self) -> PortFuture<'a, Option<ConnectorBrowserViewEvent>> {
        Box::pin(async move {
            if !delivery_allowed(&self.gate) {
                return None;
            }
            let event = admit(&self.gate, self.inner.next().await);
            if let Some(target) = target_for_event(&event) {
                *self
                    .gate
                    .target
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(target);
            }
            event
        })
    }

    fn input<'a>(
        &'a self,
        target: BrowserInputTarget,
        input: BrowserInput,
    ) -> PortFuture<'a, Result<BrowserState, AppError>> {
        Box::pin(async move {
            if self.gate.revoked.load(Ordering::Acquire) {
                return Err(app_error("connectors.browser_session_unavailable"));
            }
            if target.session_id() != &self.session {
                return Err(app_error("connectors.browser_session_unavailable"));
            }
            let current = self
                .gate
                .target
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            if let Some(current) = current
                && current.input_revision() != target.input_revision()
            {
                return Err(app_error("connectors.browser_input_stale"));
            }
            self.inner.input(target, input).await
        })
    }
}

impl Drop for AppBrowserSession {
    fn drop(&mut self) {
        self.gate.revoked.store(true, Ordering::Release);
        let target = self
            .gate
            .target
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        views()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .retain(|entry| !Arc::ptr_eq(&entry.gate, &self.gate));
        if let Some(target) = target {
            let client = self.client.clone();
            let owner_id = self.owner.clone();
            self.handle.0.runtime.spawn(async move {
                if let Err(error) = client
                    .input(&owner_id, target, BrowserInput::Release, input_context())
                    .await
                {
                    logging::debug!(
                        error.code = %error.code(),
                        "app.connector_browser_input_release_failed"
                    );
                }
            });
        }
    }
}

fn delivery_allowed(gate: &ViewGate) -> bool {
    !gate.revoked.load(Ordering::Acquire)
}

fn admit(
    gate: &ViewGate,
    event: Option<ConnectorBrowserViewEvent>,
) -> Option<ConnectorBrowserViewEvent> {
    if delivery_allowed(gate) { event } else { None }
}

fn input_context() -> RequestContext {
    RequestContext::new(
        Instant::now() + BROWSER_INPUT_TIMEOUT,
        CancellationToken::new(),
    )
}

fn target_for_event(event: &Option<BrowserEvent>) -> Option<BrowserInputTarget> {
    match event {
        Some(BrowserEvent::State(state)) => state.tab_id().map(|tab| {
            BrowserInputTarget::new(
                state.session_id().clone(),
                tab.clone(),
                state.input_generation(),
            )
        }),
        Some(BrowserEvent::Frame(frame)) => Some(BrowserInputTarget::new(
            frame.session_id().clone(),
            frame.tab_id().clone(),
            frame.input_generation(),
        )),
        Some(BrowserEvent::Closed(_)) | Some(BrowserEvent::Error(_)) | None => None,
        Some(_) => None,
    }
}

impl AppHandle {
    pub async fn watch_connector_browser(
        &self,
        session: BrowserSessionId,
    ) -> Result<ConnectorBrowserView, AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.watch_connector_browser_inner(session).await })
            .await
    }

    async fn watch_connector_browser_inner(
        &self,
        session: BrowserSessionId,
    ) -> Result<ConnectorBrowserView, AppError> {
        let init_guard = browser_init().lock().await;
        let (client, owner_id) = self.ensure_connector_browser_locked(&init_guard).await?;
        self.revoke_browser_views(&client, &owner_id, &session)
            .await;
        let events = client
            .subscribe(&owner_id, &session)
            .map_err(AppError::from)?;
        let gate = Arc::new(ViewGate::default());
        views()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(ViewRegistration {
                owner: Arc::downgrade(&self.0),
                session: session.clone(),
                gate: Arc::clone(&gate),
                client: client.clone(),
                owner_id: owner_id.clone(),
            });
        drop(init_guard);
        let inner = ClientBrowserSession {
            client: client.clone(),
            owner: owner_id.clone(),
            events,
        };
        let view = AppBrowserSession {
            handle: self.clone(),
            client,
            owner: owner_id,
            session,
            inner: Box::new(inner),
            gate,
        };
        Ok(ConnectorBrowserView {
            session: Some(Box::new(view)),
            runtime: self.0.runtime.clone(),
        })
    }

    pub async fn close_connector_browser(&self) -> Result<(), AppError> {
        let handle = self.clone();
        self.on_runtime(async move { handle.close_connector_browser_inner().await })
            .await
    }

    pub(crate) async fn close_connector_browser_inner(&self) -> Result<(), AppError> {
        let _init_guard = browser_init().lock().await;
        let owner = Arc::downgrade(&self.0);
        let entries: Vec<BrowserEntry> = {
            let mut registry = browsers().lock().unwrap_or_else(|error| error.into_inner());
            let mut kept = Vec::new();
            let mut removed = Vec::new();
            for entry in registry.drain(..) {
                if Weak::ptr_eq(&entry.owner, &owner) {
                    removed.push(entry);
                } else {
                    kept.push(entry);
                }
            }
            *registry = kept;
            removed
        };
        let released: Vec<(BrowserClient, TaskId, Option<BrowserInputTarget>)> = {
            let mut registry = views().lock().unwrap_or_else(|error| error.into_inner());
            let mut kept = Vec::new();
            let mut released = Vec::new();
            for entry in registry.drain(..) {
                if Weak::ptr_eq(&entry.owner, &owner) {
                    entry.gate.revoked.store(true, Ordering::Release);
                    let target = entry
                        .gate
                        .target
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .take();
                    released.push((entry.client, entry.owner_id, target));
                } else {
                    kept.push(entry);
                }
            }
            *registry = kept;
            released
        };
        for (client, owner_id, target) in released {
            if let Some(target) = target
                && let Err(error) = client
                    .input(&owner_id, target, BrowserInput::Release, input_context())
                    .await
            {
                logging::debug!(
                    error.code = %error.code(),
                    "app.connector_browser_input_release_failed"
                );
            }
        }
        for entry in entries {
            if let Err(error) = entry.client.close_owner(&entry.owner_id).await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.connector_browser_owner_close_failed"
                );
            }
            if let Err(error) = entry.client.shutdown().await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.connector_browser_shutdown_failed"
                );
            }
            if let Err(error) = entry.temporary.remove().await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.connector_browser_profile_cleanup_failed"
                );
            }
        }
        Ok(())
    }

    pub(crate) async fn browser_tool_client(&self) -> Result<(BrowserClient, TaskId), AppError> {
        let (client, owner) = self.ensure_connector_browser().await?;
        Ok((client, owner))
    }

    async fn ensure_connector_browser(&self) -> Result<(BrowserClient, TaskId), AppError> {
        let init_guard = browser_init().lock().await;
        self.ensure_connector_browser_locked(&init_guard).await
    }

    async fn ensure_connector_browser_locked(
        &self,
        _init_guard: &tokio::sync::MutexGuard<'_, ()>,
    ) -> Result<(BrowserClient, TaskId), AppError> {
        let (project, revision, executable) = {
            let state = self.state();
            let project = state.project()?.root.path().to_path_buf();
            drop(state);
            let (value, revision) = self.connector_settings_value()?;
            let executable = value
                .pointer("/browser/executable_path")
                .and_then(serde_json::Value::as_str)
                .map(std::path::PathBuf::from);
            (project, revision, executable)
        };
        let owner = Arc::downgrade(&self.0);
        let mut stale = Vec::new();
        let mut reused = None;
        {
            let mut registry = browsers().lock().unwrap_or_else(|error| error.into_inner());
            let mut kept = Vec::new();
            for entry in registry.drain(..) {
                if entry.owner.strong_count() == 0 {
                    stale.push(entry);
                    continue;
                }
                if Weak::ptr_eq(&entry.owner, &owner) {
                    if entry.project == project && entry.revision == revision {
                        reused = Some((entry.client.clone(), entry.owner_id.clone()));
                        kept.push(entry);
                    } else {
                        stale.push(entry);
                    }
                    continue;
                }
                kept.push(entry);
            }
            *registry = kept;
        }
        if !stale.is_empty() {
            let stale_owner_ids: std::collections::HashSet<TaskId> =
                stale.iter().map(|entry| entry.owner_id.clone()).collect();
            let released: Vec<(BrowserClient, TaskId, Option<BrowserInputTarget>)> = {
                let mut registry = views().lock().unwrap_or_else(|error| error.into_inner());
                let mut kept = Vec::new();
                let mut released = Vec::new();
                for entry in registry.drain(..) {
                    if entry.owner.strong_count() == 0 || stale_owner_ids.contains(&entry.owner_id)
                    {
                        entry.gate.revoked.store(true, Ordering::Release);
                        let target = entry
                            .gate
                            .target
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .take();
                        released.push((entry.client, entry.owner_id, target));
                    } else {
                        kept.push(entry);
                    }
                }
                *registry = kept;
                released
            };
            for (client, owner_id, target) in released {
                if let Some(target) = target
                    && let Err(error) = client
                        .input(&owner_id, target, BrowserInput::Release, input_context())
                        .await
                {
                    logging::debug!(
                        error.code = %error.code(),
                        "app.connector_browser_input_release_failed"
                    );
                }
            }
        }
        for entry in stale {
            if let Err(error) = entry.client.close_owner(&entry.owner_id).await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.connector_browser_owner_close_failed"
                );
            }
            if let Err(error) = entry.client.shutdown().await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.connector_browser_shutdown_failed"
                );
            }
            if let Err(error) = entry.temporary.remove().await {
                logging::warn!(
                    error.code = %error.code(),
                    "app.connector_browser_profile_cleanup_failed"
                );
            }
            logging::info!("app.connector_browser_recycled");
        }
        if let Some(reused) = reused {
            return Ok(reused);
        }
        let mut options = BrowserOptions::default();
        if let Some(executable) = executable {
            options = options
                .with_executable_path(executable)
                .map_err(AppError::from)?;
        }
        let root = self.0.data_root().await?;
        let temporary_root = PrivateTemporaryRoot::open(&root).await?;
        let temporary = temporary_root.create_directory("connector-browser").await?;
        let options = match options.with_profile_root(temporary.path().to_path_buf()) {
            Ok(options) => options,
            Err(error) => {
                if let Err(cleanup) = temporary.remove().await {
                    logging::warn!(
                        error.code = %cleanup.code(),
                        "app.connector_browser_profile_cleanup_failed"
                    );
                }
                return Err(AppError::from(error));
            }
        };
        let client = match BrowserClient::new(options) {
            Ok(client) => client,
            Err(error) => {
                if let Err(cleanup) = temporary.remove().await {
                    logging::warn!(
                        error.code = %cleanup.code(),
                        "app.connector_browser_profile_cleanup_failed"
                    );
                }
                return Err(AppError::from(error));
            }
        };
        let owner_id = TaskId::new();
        browsers()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(BrowserEntry {
                owner,
                project,
                revision,
                client: client.clone(),
                owner_id: owner_id.clone(),
                temporary,
            });
        logging::info!("app.connector_browser_state_changed");
        Ok((client, owner_id))
    }

    async fn revoke_browser_views(
        &self,
        client: &BrowserClient,
        owner: &TaskId,
        session: &BrowserSessionId,
    ) {
        let owner_ref = Arc::downgrade(&self.0);
        let revoked: Vec<(Arc<ViewGate>, Option<BrowserInputTarget>)> = {
            let mut registry = views().lock().unwrap_or_else(|error| error.into_inner());
            let mut kept = Vec::new();
            let mut revoked = Vec::new();
            for entry in registry.drain(..) {
                if Weak::ptr_eq(&entry.owner, &owner_ref) && &entry.session == session {
                    entry.gate.revoked.store(true, Ordering::Release);
                    let target = entry
                        .gate
                        .target
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .take();
                    revoked.push((entry.gate, target));
                } else {
                    kept.push(entry);
                }
            }
            *registry = kept;
            revoked
        };
        for (_, target) in revoked {
            if let Some(target) = target
                && let Err(error) = client
                    .input(owner, target, BrowserInput::Release, input_context())
                    .await
            {
                logging::debug!(
                    error.code = %error.code(),
                    "app.connector_browser_input_release_failed"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revokes_browser_view_before_delivering_queued_frames() {
        let gate = ViewGate::default();
        let queued = Some(BrowserEvent::Closed(BrowserSessionId::new()));
        assert!(admit(&gate, queued.clone()).is_some());
        gate.revoked.store(true, Ordering::Release);
        assert!(admit(&gate, queued).is_none());
    }
}
