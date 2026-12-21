use std::collections::HashSet;
use std::sync::Arc;

use futures::future::BoxFuture;
use types::{CancellationToken, RunId};

use crate::contracts::{AgentError, RunSource, ToolScope};

const MENTION_PREFIX: &str = "{{mention:";
const MENTION_SUFFIX: &str = "}}";

/// Identifies the plugin package that contributed something the model sees.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PluginRef {
    pub id: String,
    pub name: String,
    pub version: String,
    pub package_digest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SectionPlacement {
    Prefix,
    Suffix,
}

/// Host prompt helpers the app needs to measure plugin text exactly like the agent will.
pub trait PromptInterpolator: Send + Sync {
    /// Apply the same condition blocks and `{{tools}}` / `{{guidelines}}` / `{{environment}}` / variable substitution as the base prompt.
    fn interpolate(&self, text: &str) -> String;
    /// Design 3.2.2 `replace_len`: chars after condition blocks, before placeholder substitution, not counting the three placeholders.
    fn replace_len(&self, text: &str) -> usize;
}

pub struct PromptSectionRequest {
    pub session_id: String,
    pub run_id: RunId,
    /// Main / Child / Scheduled / PromptHelp (never Temporary).
    pub scope: ToolScope,
    pub source: RunSource,
    pub model_id: String,
    /// Chars of the parts design 3.3 marks "保留" (required + user), with tools / guidelines / environment counted once including their `## ...` append headings.
    pub fixed_required: usize,
    /// Chars of the replaceable parts: base prompt (interpolated) + Project Editing Cheat Sheet.
    pub replaceable: usize,
    pub interpolator: Arc<dyn PromptInterpolator>,
}

/// A prefix or suffix section, already interpolated if the plugin asked for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptPart {
    pub plugin: PluginRef,
    pub name: String,
    pub text: String,
}

/// The accepted replace-all text, raw; the agent applies conditions/placeholders and appends missing `## Tools` / `## Tool Guidelines` / `## Environment`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplacePart {
    pub plugin: PluginRef,
    pub name: String,
    pub text: String,
    pub interpolate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptDropReason {
    Budget,
    PluginLimit,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptDrop {
    pub plugin: PluginRef,
    pub reason: PromptDropReason,
}

/// Result of design 3.2.2 step 2: ordered, filtered by grants and switches, budget-checked by the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginPrompt {
    pub replace_all: Option<ReplacePart>,
    /// In final order (extension order, then `order`, then name), grouped per plugin.
    pub prefix: Vec<PromptPart>,
    pub suffix: Vec<PromptPart>,
    pub dropped: Vec<PromptDrop>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryKind {
    Immediate,
    Steer,
    FollowUp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnInput {
    pub session_id: String,
    pub scope: ToolScope,
    pub source: RunSource,
    pub delivery: DeliveryKind,
    /// Message text including `{{mention:<uuid>}}` markers.
    pub text: String,
    pub attachment_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginRewrite {
    pub plugin: PluginRef,
    pub original: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnOutcome {
    Continue,
    Rewritten {
        text: String,
        rewrites: Vec<PluginRewrite>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyOutcome {
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantReply {
    pub session_id: String,
    pub scope: ToolScope,
    pub source: RunSource,
    pub outcome: ReplyOutcome,
    /// Text of the run's last assistant message, without reasoning.
    pub text: String,
    /// Tool names called during the whole run.
    pub tool_names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContributedContext {
    pub plugin: PluginRef,
    pub text: String,
}

/// Port implemented by the app (`PluginAgentExtensions`). Defaults do nothing.
pub trait AgentExtensions: Send + Sync {
    /// C / D. `Err(AgentError::PluginBlocked { .. })` aborts the request (on_failure = block).
    fn prompt_sections<'a>(
        &'a self,
        request: PromptSectionRequest,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<PluginPrompt, AgentError>> {
        let _ = (request, cancel);
        Box::pin(async { Ok(PluginPrompt::default()) })
    }
    /// G, all plugins already run in order. `Err(AgentError::PluginRejected { .. })` rejects the send.
    fn before_turn<'a>(
        &'a self,
        input: TurnInput,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<TurnOutcome, AgentError>> {
        let _ = (input, cancel);
        Box::pin(async { Ok(TurnOutcome::Continue) })
    }
    /// H, all plugins already run in order; at most one entry per plugin.
    fn after_assistant<'a>(
        &'a self,
        reply: AssistantReply,
        cancel: CancellationToken,
    ) -> BoxFuture<'a, Vec<ContributedContext>> {
        let _ = (reply, cancel);
        Box::pin(async { Vec::new() })
    }
}

pub struct NoExtensions;
impl AgentExtensions for NoExtensions {}

fn mention_marker_ids(text: &str) -> Option<Vec<String>> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    let mut rest = text;
    while let Some(start) = rest.find(MENTION_PREFIX) {
        let after_prefix = &rest[start + MENTION_PREFIX.len()..];
        let end = after_prefix.find(MENTION_SUFFIX)?;
        let id = &after_prefix[..end];
        if id.is_empty() || uuid::Uuid::parse_str(id).is_err() {
            return None;
        }
        if !seen.insert(id.to_owned()) {
            return None;
        }
        ids.push(id.to_owned());
        rest = &after_prefix[end + MENTION_SUFFIX.len()..];
    }
    Some(ids)
}

/// Design 3.7: true when every `{{mention:<uuid>}}` marker of `original` appears exactly once in `rewritten` and `rewritten` has no other marker. Use the same marker parser as `mentions.rs`.
pub fn mention_markers_preserved(original: &str, rewritten: &str) -> bool {
    let (Some(original_ids), Some(rewritten_ids)) =
        (mention_marker_ids(original), mention_marker_ids(rewritten))
    else {
        return false;
    };
    if original_ids.len() != rewritten_ids.len() {
        return false;
    }
    let rewritten_ids: HashSet<&str> = rewritten_ids.iter().map(String::as_str).collect();
    original_ids
        .iter()
        .all(|id| rewritten_ids.contains(id.as_str()))
}

#[cfg(test)]
mod tests {
    use super::mention_markers_preserved;

    const MENTION_A: &str = "{{mention:11111111-1111-4111-8111-111111111111}}";
    const MENTION_B: &str = "{{mention:22222222-2222-4222-8222-222222222222}}";

    #[test]
    fn mention_markers_are_preserved_when_unchanged_or_reordered() {
        assert!(mention_markers_preserved(
            &format!("look at {MENTION_A} and {MENTION_B}"),
            &format!("please look at {MENTION_B}, then {MENTION_A}")
        ));
        assert!(mention_markers_preserved("plain text", "rewritten plain text"));
    }

    #[test]
    fn mention_markers_are_rejected_when_removed_duplicated_added_or_invalid() {
        let original = format!("look at {MENTION_A}");
        assert!(!mention_markers_preserved(&original, "look at"));
        assert!(!mention_markers_preserved(
            &original,
            &format!("{MENTION_A} and {MENTION_A}")
        ));
        assert!(!mention_markers_preserved(
            &original,
            &format!("{MENTION_A} and {MENTION_B}")
        ));
        assert!(!mention_markers_preserved(
            "no markers",
            &format!("added {MENTION_A}")
        ));
        assert!(!mention_markers_preserved(
            &original,
            &format!("{MENTION_A} {{mention:not-a-uuid}}")
        ));
        assert!(!mention_markers_preserved(
            &original,
            &format!("{MENTION_A} {{{{mention:")
        ));
    }
}
