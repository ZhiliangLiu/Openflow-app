wit_bindgen::generate!({
    path: "wit",
    world: "media-provider-plugin",
});

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

use exports::openflow::plugin::guest_lifecycle::Guest as LifecycleGuest;
use exports::openflow::plugin::guest_media_provider::{
    Artifact, Binding, CancelOutcome, Catalog, GenerateRequest, Guest as MediaProviderGuest,
    InlineArtifact, Poll, PriceRequest, Submission, TaskData,
};
use openflow::plugin::types::{Failure, HostEvent, MediaType};

const PROVIDER_ID: &str = "fake-media";
const IMAGE_MODEL: &str = "fake-image";
const VIDEO_MODEL: &str = "fake-video";
const POLLS_BEFORE_COMPLETION: u32 = 2;

struct Task {
    media_type: MediaType,
    prompt: String,
    polls: u32,
}

#[derive(Default)]
struct State {
    next_id: u64,
    tasks: BTreeMap<String, Task>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn lock_state() -> MutexGuard<'static, State> {
    match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn failure(code: &str) -> Failure {
    Failure {
        code: code.to_owned(),
        detail_key: None,
    }
}

fn expected_model(media_type: &MediaType) -> Option<&'static str> {
    match media_type {
        MediaType::Image => Some(IMAGE_MODEL),
        MediaType::Video => Some(VIDEO_MODEL),
        MediaType::Audio => None,
    }
}

fn inline_bytes(prompt: &str) -> Vec<u8> {
    format!("fake media for: {prompt}").into_bytes()
}

struct Plugin;

impl LifecycleGuest for Plugin {
    fn activate() -> Result<(), Failure> {
        Ok(())
    }

    fn deactivate() {
        lock_state().tasks.clear();
    }

    fn on_host_event(_event: HostEvent) -> Result<(), Failure> {
        Ok(())
    }
}

impl MediaProviderGuest for Plugin {
    fn bind(binding: Binding) -> Result<Catalog, Failure> {
        if binding.provider_id != PROVIDER_ID {
            return Err(failure("plugins.permission_denied"));
        }
        Ok(Catalog {
            descriptor_json: r#"{"provider":"fake-media","models":[{"id":"fake-image","mediaType":"image"},{"id":"fake-video","mediaType":"video"}]}"#.to_owned(),
            model_schemas_json: r#"{"fake-image":{"prompt":{"type":"string"}},"fake-video":{"prompt":{"type":"string"}}}"#.to_owned(),
            legacy_mappings: Vec::new(),
        })
    }

    fn generate(request: GenerateRequest) -> Result<Submission, Failure> {
        let Some(expected) = expected_model(&request.media_type) else {
            return Err(failure("plugins.capability_unavailable"));
        };
        if request.model_id != expected {
            return Err(failure("plugins.permission_denied"));
        }
        let mut state = lock_state();
        state.next_id += 1;
        let remote_id = format!("{PROVIDER_ID}-{}", state.next_id);
        state.tasks.insert(
            remote_id.clone(),
            Task {
                media_type: request.media_type,
                prompt: request.prompt,
                polls: 0,
            },
        );
        Ok(Submission::Pending(TaskData {
            remote_id: Some(remote_id),
            extra_json: "{}".to_owned(),
        }))
    }

    fn resume(task: TaskData) -> Result<Poll, Failure> {
        let Some(remote_id) = task.remote_id else {
            return Err(failure("plugins.stale_handle"));
        };
        let mut state = lock_state();
        let (media_type, prompt) = {
            let Some(entry) = state.tasks.get_mut(&remote_id) else {
                return Err(failure("plugins.stale_handle"));
            };
            entry.polls += 1;
            if entry.polls < POLLS_BEFORE_COMPLETION {
                return Ok(Poll::Waiting(Some(0.5)));
            }
            (entry.media_type.clone(), entry.prompt.clone())
        };
        state.tasks.remove(&remote_id);
        let bytes = inline_bytes(&prompt);
        Ok(Poll::Completed(vec![Artifact::Inline(InlineArtifact {
            media_type,
            bytes,
        })]))
    }

    fn cancel(task: TaskData) -> Result<CancelOutcome, Failure> {
        let Some(remote_id) = task.remote_id else {
            return Ok(CancelOutcome::AlreadyFinished);
        };
        let mut state = lock_state();
        let finished = match state.tasks.get(&remote_id) {
            Some(entry) => entry.polls >= POLLS_BEFORE_COMPLETION,
            None => true,
        };
        if finished {
            return Ok(CancelOutcome::AlreadyFinished);
        }
        state.tasks.remove(&remote_id);
        Ok(CancelOutcome::Cancelled)
    }

    fn price(_request: PriceRequest) -> Result<Option<String>, Failure> {
        Ok(Some(r#"{"amount":"1.00","currency":"USD"}"#.to_owned()))
    }

    fn balance() -> Result<Option<String>, Failure> {
        Ok(Some(r#"{"amount":"10.00","currency":"USD"}"#.to_owned()))
    }
}

export!(Plugin);
