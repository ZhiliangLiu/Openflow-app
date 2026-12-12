use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use plugins::{
    CallContext, CallPurpose, ConfigSnapshot, HostFuture, HostServices, NodeBinding, NodeInput,
    PluginError, PluginErrorCode, PluginHttpRequest, PluginHttpResponse,
};

pub struct FakeHost {
    pub config: Mutex<ConfigSnapshot>,
    pub statuses: Mutex<Vec<(NodeBinding, String, bool)>>,
    pub inputs: Mutex<HashMap<String, NodeInput>>,
    pub http: Mutex<VecDeque<HttpOutcome>>,
    pub calls: Mutex<Vec<CallPurpose>>,
}

#[allow(dead_code)]
pub enum HttpOutcome {
    Response(PluginHttpResponse),
    Slow(Duration),
    Pending,
    Fail(PluginError),
}

impl FakeHost {
    pub fn new() -> Self {
        Self {
            config: Mutex::new(ConfigSnapshot::new("config-1", "{}")),
            statuses: Mutex::new(Vec::new()),
            inputs: Mutex::new(HashMap::new()),
            http: Mutex::new(VecDeque::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    pub fn set_mode(&self, mode: &str) {
        self.set_config_json(&format!("{{\"mode\":\"{mode}\"}}"));
    }

    pub fn set_config_json(&self, json: &str) {
        *lock(&self.config) = ConfigSnapshot::new("config-1", json);
    }

    pub fn push_http(&self, outcome: HttpOutcome) {
        lock(&self.http).push_back(outcome);
    }

    pub fn call_count(&self, purpose: CallPurpose) -> usize {
        lock(&self.calls)
            .iter()
            .filter(|recorded| **recorded == purpose)
            .count()
    }

    fn record(&self, call: &CallContext) {
        lock(&self.calls).push(call.purpose());
    }
}

impl Default for FakeHost {
    fn default() -> Self {
        Self::new()
    }
}

impl HostServices for FakeHost {
    fn get_config(&self, call: &CallContext) -> HostFuture<'_, ConfigSnapshot> {
        self.record(call);
        let snapshot = lock(&self.config).clone();
        Box::pin(async move { Ok(snapshot) })
    }

    fn set_config(
        &self,
        call: &CallContext,
        _expected_revision: String,
        json: String,
    ) -> HostFuture<'_, ConfigSnapshot> {
        self.record(call);
        let snapshot = ConfigSnapshot::new("config-2", json);
        *lock(&self.config) = snapshot.clone();
        Box::pin(async move { Ok(snapshot) })
    }

    fn read_node_input(&self, call: &CallContext, node: &NodeBinding) -> HostFuture<'_, NodeInput> {
        self.record(call);
        let input = lock(&self.inputs)
            .get(node.symbol())
            .cloned()
            .unwrap_or_else(|| NodeInput::new(String::new(), Vec::new()));
        Box::pin(async move { Ok(input) })
    }

    fn set_node_status(
        &self,
        call: &CallContext,
        node: &NodeBinding,
        label_key: String,
        cancellable: bool,
    ) -> HostFuture<'_, ()> {
        self.record(call);
        lock(&self.statuses).push((node.clone(), label_key, cancellable));
        Box::pin(async move { Ok(()) })
    }

    fn clear_node_status(&self, call: &CallContext, _node: &NodeBinding) -> HostFuture<'_, ()> {
        self.record(call);
        Box::pin(async move { Ok(()) })
    }

    fn http_send(
        &self,
        call: &CallContext,
        _request: PluginHttpRequest,
    ) -> HostFuture<'_, PluginHttpResponse> {
        self.record(call);
        let outcome = lock(&self.http).pop_front();
        match outcome {
            Some(HttpOutcome::Response(response)) => Box::pin(async move { Ok(response) }),
            Some(HttpOutcome::Slow(delay)) => {
                let cancel = call.cancellation().clone();
                let deadline = call.deadline();
                Box::pin(async move {
                    tokio::select! {
                        () = cancel.cancelled() => {
                            Err(PluginError::new(PluginErrorCode::Cancelled))
                        }
                        () = tokio::time::sleep_until(deadline.into()) => {
                            Err(PluginError::new(PluginErrorCode::Timeout))
                        }
                        () = tokio::time::sleep(delay) => {
                            Ok(PluginHttpResponse::new(200, Vec::new(), Vec::new()))
                        }
                    }
                })
            }
            Some(HttpOutcome::Fail(error)) => Box::pin(async move { Err(error) }),
            Some(HttpOutcome::Pending) | None => {
                let cancel = call.cancellation().clone();
                let deadline = call.deadline();
                Box::pin(async move {
                    tokio::select! {
                        () = cancel.cancelled() => {
                            Err(PluginError::new(PluginErrorCode::Cancelled))
                        }
                        () = tokio::time::sleep_until(deadline.into()) => {
                            Err(PluginError::new(PluginErrorCode::Timeout))
                        }
                    }
                })
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}
