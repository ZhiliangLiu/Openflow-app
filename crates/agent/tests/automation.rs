use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use agent::*;

type Stored = Arc<Mutex<(Option<Vec<u8>>, u64)>>;

struct MemoryAutomations {
    stored: Stored,
    workspace: WorkspaceId,
}

struct MemoryLease {
    stored: Stored,
}

impl AutomationStore for MemoryAutomations {
    fn claim_scheduler(
        &self,
    ) -> futures::future::BoxFuture<'_, Result<Box<dyn AutomationLease>, AgentError>> {
        let stored = self.stored.clone();
        Box::pin(async move { Ok(Box::new(MemoryLease { stored }) as Box<dyn AutomationLease>) })
    }

    fn load(&self) -> futures::future::BoxFuture<'_, Result<AutomationSnapshot, AgentError>> {
        let stored = self.stored.clone();
        Box::pin(async move {
            let (bytes, revision) = stored.lock().unwrap().clone();
            Ok(AutomationSnapshot {
                bytes,
                revision: AutomationRevision::from_host(revision.to_string()),
            })
        })
    }

    fn workspace_for_directory(
        &self,
        directory: &str,
    ) -> futures::future::BoxFuture<'_, Result<Option<WorkspaceId>, AgentError>> {
        let workspace = self.workspace.clone();
        let matches = directory == workspace.as_str();
        Box::pin(async move { Ok(matches.then_some(workspace)) })
    }
}

impl AutomationLease for MemoryLease {
    fn replace<'lease>(
        &'lease self,
        expected: &'lease AutomationRevision,
        bytes: &'lease [u8],
    ) -> futures::future::BoxFuture<'lease, Result<AutomationRevision, AgentError>> {
        Box::pin(async move {
            let mut stored = self.stored.lock().unwrap();
            if stored.1.to_string() != expected.as_str() {
                return Err(AgentError::AutomationConflict);
            }
            stored.0 = Some(bytes.to_vec());
            stored.1 += 1;
            Ok(AutomationRevision::from_host(stored.1.to_string()))
        })
    }
}

struct MemorySessions;

impl SessionStore for MemorySessions {
    fn list(
        &self,
        _workspace: WorkspaceId,
    ) -> futures::future::BoxFuture<'_, Result<Vec<SessionListing>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn load(
        &self,
        _workspace: WorkspaceId,
        _file: SessionFile,
    ) -> futures::future::BoxFuture<'_, Result<StoredSession, AgentError>> {
        Box::pin(async { Err(AgentError::SessionNotFound) })
    }

    fn create(
        &self,
        _workspace: WorkspaceId,
        _file: SessionFile,
        _bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async { Ok(SessionRevision::from_host("0")) })
    }

    fn replace(
        &self,
        _workspace: WorkspaceId,
        _file: SessionFile,
        _expected: SessionRevision,
        _bytes: Vec<u8>,
    ) -> futures::future::BoxFuture<'_, Result<SessionRevision, AgentError>> {
        Box::pin(async { Ok(SessionRevision::from_host("1")) })
    }
}

struct EmptyAttachments;

impl AttachmentStore for EmptyAttachments {
    fn snapshot_media(
        &self,
        _workspace: WorkspaceId,
        source: MentionMedia,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<MentionMedia, AgentError>> {
        Box::pin(async move { Ok(source) })
    }

    fn read(
        &self,
        _workspace: WorkspaceId,
        _reference: ImageReference,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<u8>, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentInvalid) })
    }

    fn publish(
        &self,
        _workspace: WorkspaceId,
        _image: ImageInput,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ImageReference, AgentError>> {
        Box::pin(async { Err(AgentError::AttachmentInvalid) })
    }
}

struct EmptyQuestions;

impl QuestionSink for EmptyQuestions {
    fn ask(
        &self,
        _request: QuestionRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async { Err(AgentError::QuestionInvalid) })
    }
}

struct EmptySkills;

impl SkillCatalog for EmptySkills {
    fn load(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<PromptResources, AgentError>> {
        Box::pin(async { Ok(PromptResources::default()) })
    }
}

struct EmptyTeams;

impl TeamCatalog for EmptyTeams {
    fn list(
        &self,
        _workspace: WorkspaceId,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<Vec<TeamSummary>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn load(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<TeamDefinition, AgentError>> {
        Box::pin(async { Ok(TeamDefinition::default()) })
    }

    fn write_resource(
        &self,
        _workspace: WorkspaceId,
        _team_id: String,
        _path: String,
        _content: String,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }
}

struct EmptyModelResolver;

impl ModelResolver for EmptyModelResolver {
    fn resolve<'a>(
        &'a self,
        _request: ModelResolveRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<ModelSelection, AgentError>> {
        Box::pin(async { Err(AgentError::ModelUnavailable) })
    }
}

struct EmptyRemoteTeams;

impl RemoteTeamPort for EmptyRemoteTeams {
    fn send<'a>(
        &'a self,
        _request: RemoteTeamRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<RemoteTeamReply, AgentError>> {
        Box::pin(async { Err(AgentError::InvalidCommand("remote_team".to_owned())) })
    }
}

struct EmptyTools;

impl ToolProvider for EmptyTools {
    fn tools<'a>(
        &'a self,
        _request: ToolRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'a, Result<Vec<Arc<dyn Tool>>, AgentError>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

struct EmptyAdmission;

impl RunAdmission for EmptyAdmission {
    fn bind(
        &self,
        _run: InternalRun,
        _completion: RunCompletion,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<(), AgentError>> {
        Box::pin(async { Ok(()) })
    }
}

struct EmptyModel;

impl ModelStream for EmptyModel {
    fn stream(
        &self,
        _selection: ModelSelection,
        _request: providers::TextRequest,
        _cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, Result<ModelEvents, providers::ProviderError>> {
        Box::pin(async {
            let event: Result<providers::TextEvent, providers::ProviderError> =
                Ok(providers::TextEvent::Finished {
                    reason: providers::FinishReason::Stop,
                });
            Ok(Box::pin(futures::stream::iter(vec![event])) as ModelEvents)
        })
    }
}

struct TestClock {
    now: AtomicU64,
}

impl Clock for TestClock {
    fn wall_time_ms(&self) -> i64 {
        self.now.load(Ordering::SeqCst) as i64
    }

    fn sleep(
        &self,
        duration: Duration,
        cancel: types::CancellationToken,
    ) -> futures::future::BoxFuture<'_, ()> {
        Box::pin(async move {
            tokio::select! {
                _ = tokio::time::sleep(duration) => {}
                _ = cancel.cancelled() => {}
            }
        })
    }
}

fn input() -> AutomationInput {
    AutomationInput {
        name: "Daily".to_owned(),
        prompt: "make".to_owned(),
        schedule: AutomationSchedule::Daily {
            time: "09:00".to_owned(),
            time_zone: "UTC".to_owned(),
        },
        session_file: None,
        provider_id: "provider".to_owned(),
        model_id: "model".to_owned(),
        thinking_level: Some(providers::ThinkingLevel::Low),
        protocol: Some(providers::Protocol::AnthropicMessages),
    }
}

#[tokio::test]
async fn automation_save_run_and_list_round_trip() {
    let workspace = WorkspaceId::parse("/tmp/agent-automation-test").unwrap();
    let stored = Arc::new(Mutex::new((None, 0)));
    let runtime = AgentRuntime::new(
        AgentDependencies::new(
            Arc::new(EmptyModel),
            Arc::new(EmptyModelResolver),
            Arc::new(MemorySessions),
            Arc::new(EmptyAttachments),
            Arc::new(EmptyQuestions),
            Arc::new(EmptySkills),
            Arc::new(EmptyTeams),
            Arc::new(EmptyRemoteTeams),
            Arc::new(EmptyAdmission),
            Arc::new(MemoryAutomations {
                stored: stored.clone(),
                workspace: workspace.clone(),
            }),
            Arc::new(TestClock {
                now: AtomicU64::new(1_767_225_600_000),
            }),
            Arc::new(EmptyTools),
        )
        .with_environment(HostEnvironment {
            platform: "test".to_owned(),
            time_zone: "UTC".to_owned(),
            system_prompt: None,
        }),
    )
    .unwrap();
    runtime.start_automations().await.unwrap();
    let automations = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Save {
                id: None,
                revision: None,
                input: input(),
            },
        )
        .await
        .unwrap();
    assert_eq!(automations.len(), 1);
    assert!(automations[0].next_run_at.is_some());
    assert!(!automations[0].queued);
    let id = automations[0].id.clone();
    let revision = automations[0].revision;
    let automations = runtime
        .update_automation(
            workspace.clone(),
            AutomationCommand::Run {
                id: id.clone(),
                revision,
                retry_run_id: None,
            },
        )
        .await
        .unwrap();
    assert!(automations[0].queued);
    let listed = runtime.automations(workspace.clone()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    runtime
        .stop_automations(Duration::from_secs(1))
        .await
        .unwrap();
    let (bytes, _) = stored.lock().unwrap().clone();
    let bytes = bytes.unwrap();
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value[0]["task"]["protocol"], "anthropic-messages");
}
