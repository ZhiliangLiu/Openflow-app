use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use crate::contracts::{AgentError, SessionFile, SessionListing, SessionSummary, WorkspaceId};
use crate::runtime::{RuntimeInner, SessionKey, summary_name};
use crate::session::SessionDocument;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    workspace: String,
    file: String,
    revision: String,
}

#[derive(Clone)]
enum CachedSummary {
    Entry {
        summary: SessionSummary,
        child: bool,
    },
    Ignored,
}

static CACHE: LazyLock<Mutex<HashMap<CacheKey, CachedSummary>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn cache() -> std::sync::MutexGuard<'static, HashMap<CacheKey, CachedSummary>> {
    CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) async fn list(
    inner: &RuntimeInner,
    workspace: &WorkspaceId,
) -> Result<Vec<SessionSummary>, AgentError> {
    let listings = inner.dependencies.sessions.list(workspace.clone()).await?;
    let workspace_key = workspace.as_str().to_owned();
    let current: HashSet<(&str, &str)> = listings
        .iter()
        .map(|listing| (listing.file.as_str(), listing.revision.as_str()))
        .collect();
    {
        let mut cache = cache();
        cache.retain(|key, _| {
            key.workspace != workspace_key
                || current.contains(&(key.file.as_str(), key.revision.as_str()))
        });
    }
    let mut summaries = Vec::new();
    let mut cache_hits = 0usize;
    let mut reloads = 0usize;
    for listing in listings {
        let key = CacheKey {
            workspace: workspace_key.clone(),
            file: listing.file.as_str().to_owned(),
            revision: listing.revision.as_str().to_owned(),
        };
        let cached = cache().get(&key).cloned();
        let cached = match cached {
            Some(cached) => {
                cache_hits += 1;
                cached
            }
            None => {
                reloads += 1;
                match load_summary(inner, workspace, &listing).await {
                    SummaryLoad::Cacheable(cached) => {
                        cache().insert(key, cached.clone());
                        cached
                    }
                    SummaryLoad::Transient(summary) => CachedSummary::Entry {
                        summary,
                        child: false,
                    },
                }
            }
        };
        let CachedSummary::Entry { summary, child } = cached else {
            continue;
        };
        if child {
            continue;
        }
        let (running, run_id) = session_state(inner, workspace, &summary.file);
        summaries.push(SessionSummary {
            running,
            run_id,
            ..summary
        });
    }
    logging::debug!(cache_hits, reloads, "agent.session_summaries_listed");
    summaries.sort_by_key(|summary| std::cmp::Reverse(summary.modified_ms));
    Ok(summaries)
}

enum SummaryLoad {
    Cacheable(CachedSummary),
    Transient(SessionSummary),
}

async fn load_summary(
    inner: &RuntimeInner,
    workspace: &WorkspaceId,
    listing: &SessionListing,
) -> SummaryLoad {
    let file = listing.file.clone();
    let stem = file
        .as_str()
        .strip_suffix(".jsonl")
        .unwrap_or(file.as_str());
    let Some(fallback_id) = types::SessionId::parse(stem).ok() else {
        logging::warn!(
            error.code = AgentError::SessionInvalid.code(),
            "agent.session_file_ignored"
        );
        return SummaryLoad::Cacheable(CachedSummary::Ignored);
    };
    let stored = match inner
        .dependencies
        .sessions
        .load(workspace.clone(), file.clone())
        .await
    {
        Ok(stored) => stored,
        Err(error) => {
            logging::warn!(session_id = %fallback_id, error.code = error.code(), "agent.session_read_failed");
            return SummaryLoad::Transient(SessionSummary {
                file,
                session_id: fallback_id,
                name: None,
                modified_ms: listing.modified_ms,
                message_count: 0,
                readonly: true,
                parent_file: None,
                running: false,
                run_id: None,
            });
        }
    };
    let confirmed = SessionDocument::parse_confirmed_prefix(&stored.bytes);
    if confirmed.is_foreign() {
        logging::warn!(
            session_id = %fallback_id,
            error.code = AgentError::SessionInvalid.code(),
            "agent.foreign_agent_session_file_ignored"
        );
        return SummaryLoad::Cacheable(CachedSummary::Ignored);
    }
    let document = confirmed.document();
    let session_id = types::SessionId::parse(&document.header_id()).unwrap_or(fallback_id);
    if let Some(error) = confirmed.error() {
        logging::warn!(
            session_id = %session_id,
            error.code = AgentError::SessionInvalid.code(),
            line = error.line,
            bytes = confirmed.bytes().len(),
            "agent.session_file_is_damaged"
        );
    }
    let modified_ms = {
        let modified = document.modified_ms();
        if modified == 0 {
            listing.modified_ms
        } else {
            modified
        }
    };
    let is_subagent = document.subagent_info().is_some();
    let parent = document.parent_session();
    let parent_file = if is_subagent {
        parent
            .as_ref()
            .and_then(|parent| SessionFile::parse(parent).ok())
    } else {
        None
    };
    let child = is_subagent;
    if !session_has_listed_content(confirmed.readonly(), &document) {
        return SummaryLoad::Cacheable(CachedSummary::Ignored);
    }
    SummaryLoad::Cacheable(CachedSummary::Entry {
        summary: SessionSummary {
            file: file.clone(),
            session_id,
            name: summary_name(&document),
            modified_ms,
            message_count: document.message_count(),
            readonly: confirmed.readonly(),
            parent_file,
            running: false,
            run_id: None,
        },
        child,
    })
}

fn session_has_listed_content(readonly: bool, document: &SessionDocument) -> bool {
    readonly
        || document.message_count() > 0
        || document
            .branch()
            .iter()
            .any(|entry| entry.custom_type() == Some("forked_from"))
}

fn session_state(
    inner: &RuntimeInner,
    workspace: &WorkspaceId,
    file: &SessionFile,
) -> (bool, Option<types::RunId>) {
    let key = SessionKey::from_parts(workspace, file);
    inner
        .sessions
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&key)
        .map(|state| (state.is_running(), state.active_run_id()))
        .unwrap_or((false, None))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn zero_message_legacy_sessions_are_hidden_while_messages_stay_visible() {
        let empty = SessionDocument::new(
            "empty-id".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
            "workspace".to_owned(),
        );
        assert!(!session_has_listed_content(false, &empty));

        let mut with_user = empty.clone();
        with_user
            .append_message(
                "user",
                Value::String("hello".to_owned()),
                "2026-01-01T00:00:01.000Z",
            )
            .unwrap();
        assert!(session_has_listed_content(false, &with_user));

        let mut with_assistant = empty.clone();
        with_assistant
            .append_message(
                "assistant",
                Value::String("hi".to_owned()),
                "2026-01-01T00:00:01.000Z",
            )
            .unwrap();
        assert!(session_has_listed_content(false, &with_assistant));

        assert!(session_has_listed_content(true, &empty));

        let mut named = empty.clone();
        named
            .append_session_info("旧标题", "2026-01-01T00:00:01.000Z")
            .unwrap();
        assert!(!session_has_listed_content(false, &named));

        let mut fork = empty.clone();
        fork.append_custom(
            "forked_from",
            serde_json::json!({"session": "source", "entryId": "entry", "point": "before"}),
            "2026-01-01T00:00:01.000Z",
        )
        .unwrap();
        assert!(session_has_listed_content(false, &fork));
    }
}
