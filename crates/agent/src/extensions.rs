use std::collections::HashSet;
use std::sync::Arc;

use futures::future::BoxFuture;
use types::{CancellationToken, RunId};

use crate::contracts::{AgentError, RunSource, ToolScope};
use crate::mentions::extract_marker_ids;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FailurePolicyV15 {
    Skip,
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PromptBudgetV15 {
    pub total_chars: u32,
    pub fixed_chars: u32,
    pub available_chars: u32,
    pub plugin_cap_chars: u32,
    pub replace_cap_chars: u32,
    pub model_context_tokens: u64,
    pub output_reserve_tokens: u64,
    pub conversation_tokens: u64,
    pub system_token_budget: u64,
}

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
pub enum HostPromptBlockV15 {
    Base,
    ReplyLanguage,
    PromptHelp,
    GlobalInstructions,
    ProjectInstructions,
    Skills,
    MemoryIndex,
    GlobalMemory,
    CheatSheet,
    Plan,
    Scheduled,
    SubAgent,
}

impl HostPromptBlockV15 {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::ReplyLanguage => "reply-language",
            Self::PromptHelp => "prompt-help",
            Self::GlobalInstructions => "global-instructions",
            Self::ProjectInstructions => "project-instructions",
            Self::Skills => "skills",
            Self::MemoryIndex => "memory-index",
            Self::GlobalMemory => "global-memory",
            Self::CheatSheet => "cheat-sheet",
            Self::Plan => "plan",
            Self::Scheduled => "scheduled",
            Self::SubAgent => "sub-agent",
        }
    }

    pub fn is_optional(self) -> bool {
        match self {
            Self::ReplyLanguage | Self::PromptHelp | Self::CheatSheet => true,
            Self::Base
            | Self::GlobalInstructions
            | Self::ProjectInstructions
            | Self::Skills
            | Self::MemoryIndex
            | Self::GlobalMemory
            | Self::Plan
            | Self::Scheduled
            | Self::SubAgent => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PromptBlockInfoV15 {
    pub block: HostPromptBlockV15,
    pub chars: u32,
    pub optional: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AnchorPositionV15 {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BlockAnchorV15 {
    pub block: HostPromptBlockV15,
    pub position: AnchorPositionV15,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SectionPlacementV15 {
    ReplaceAll,
    At(BlockAnchorV15),
    End,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PromptSectionV15 {
    pub name: String,
    pub placement: SectionPlacementV15,
    pub order: i32,
    pub text: String,
    pub interpolate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptLayoutRequestV15 {
    pub session_id: String,
    pub run_id: RunId,
    pub scope: ToolScope,
    pub source: RunSource,
    pub model_id: String,
    pub budget: PromptBudgetV15,
    pub blocks: Vec<PromptBlockInfoV15>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginPromptLayoutContribution {
    pub plugin: PluginRef,
    pub replace_all_authorized: bool,
    pub on_failure: FailurePolicyV15,
    pub sections: Vec<PromptSectionV15>,
    pub suppress_blocks: Vec<HostPromptBlockV15>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginPromptLayoutBatch {
    pub contributions: Vec<PluginPromptLayoutContribution>,
    pub dropped: Vec<PromptDropV15>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PromptDropReasonV15 {
    Budget,
    PluginLimit,
    MissingBlock,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PromptDropV15 {
    pub plugin: PluginRef,
    pub reason: PromptDropReasonV15,
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RequestTriggerV15 {
    Initial,
    AfterTool,
    Retry,
    Rebuilt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RebuildReasonV15 {
    Prune,
    Compaction,
    ImageOffload,
    ContextOverflow,
    ProviderRetry,
    Steer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RequestRoleV15 {
    User,
    Assistant,
    Tool,
    Context,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MessageOriginV15 {
    Conversation,
    HostGenerated,
    PluginContext,
    PluginInserted,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RequestMessageInfoV15 {
    pub id: String,
    pub role: RequestRoleV15,
    pub origin: MessageOriginV15,
    pub source_plugin: Option<String>,
    pub text_chars: u32,
    pub tool_names: Vec<String>,
    pub plugin_context: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RequestToolInfoV15 {
    pub name: String,
    pub description_chars: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelRequestV15 {
    pub session_id: String,
    pub run_id: String,
    pub request_id: String,
    pub turn: u32,
    pub build: u32,
    pub attempt: u32,
    pub provider_attempt: u32,
    pub trigger: RequestTriggerV15,
    pub rebuild_reason: Option<RebuildReasonV15>,
    pub scope: ToolScope,
    pub source: RunSource,
    pub model_id: String,
    pub budget: PromptBudgetV15,
    pub messages: Vec<RequestMessageInfoV15>,
    pub tools: Vec<RequestToolInfoV15>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ContextPositionV15 {
    SystemSuffix,
    PreMessages,
    PostMessages,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContextBlockV15 {
    pub id: String,
    pub position: ContextPositionV15,
    pub label: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InsertRoleV15 {
    User,
    Assistant,
    Context,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RequestMessageV15 {
    pub role: InsertRoleV15,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InsertPositionV15 {
    Before(String),
    After(String),
    End,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RequestInsertV15 {
    pub position: InsertPositionV15,
    pub messages: Vec<RequestMessageV15>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MessageTextEditV15 {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MessageAppendV15 {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RequestEditV15 {
    RemoveMessage(String),
    ReplaceText(MessageTextEditV15),
    AppendText(MessageAppendV15),
    AppendLastUser(String),
    InsertMessages(RequestInsertV15),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RequestToolSetV15 {
    Keep,
    None,
    Only(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RequestOverlayV15 {
    pub edits: Vec<RequestEditV15>,
    pub tools: Option<RequestToolSetV15>,
    pub drop_tool_messages: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ModelParameterKindV15 {
    Boolean,
    Choice,
    Integer,
    Number,
    Text,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ParameterValueV15 {
    Boolean(bool),
    Choice(String),
    Integer(i64),
    Number(f64),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelParameterDescriptorV15 {
    pub id: String,
    pub kind: ModelParameterKindV15,
    pub choices: Vec<String>,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    pub default: Option<ParameterValueV15>,
    pub description_key: String,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ModelParameterValueV15 {
    pub id: String,
    pub value: ParameterValueV15,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RequestExtensionV15 {
    pub contexts: Vec<ContextBlockV15>,
    pub parameters: Vec<ModelParameterValueV15>,
    pub overlay: Option<RequestOverlayV15>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginRequestHookMeta {
    pub plugin: PluginRef,
    pub overlay_enabled: bool,
    pub overlay_authorized: bool,
    pub params_authorized: bool,
    pub on_failure: FailurePolicyV15,
    pub max_context_chars: u32,
    pub timeout_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StreamChannelV15 {
    Thinking,
    Answer,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StreamPartV15 {
    pub block_id: String,
    pub channel: StreamChannelV15,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StreamEventV15 {
    pub session_id: String,
    pub run_id: String,
    pub request_id: String,
    pub turn: u32,
    pub build: u32,
    pub attempt: u32,
    pub provider_attempt: u32,
    pub held_parts: Vec<StreamPartV15>,
    pub new_parts: Vec<StreamPartV15>,
    pub hold_limit: u32,
    pub contains_tool_call: bool,
    pub is_final: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RetryErrorFallbackV15 {
    ReplayBuffered,
    Abort,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RetryDirectiveV15 {
    pub reason: String,
    pub contexts: Vec<ContextBlockV15>,
    pub parameters: Vec<ModelParameterValueV15>,
    pub overlay: Option<RequestOverlayV15>,
    pub fallback_on_error: RetryErrorFallbackV15,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum StreamDecisionV15 {
    Allow,
    Hold,
    Abort(String),
    Retry(RetryDirectiveV15),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginStreamHookMeta {
    pub plugin: PluginRef,
    pub hold_chars: u32,
    pub batch_chars: u32,
    pub call_timeout_ms: u32,
    pub max_hold_ms: u32,
    pub on_failure: FailurePolicyV15,
    pub max_retries: u32,
    pub max_retries_per_turn: u32,
    pub retry_authorized: bool,
    pub retry_enabled: bool,
    pub overlay_authorized: bool,
    pub overlay_enabled: bool,
    pub params_authorized: bool,
    pub request_scope_matches: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ToolResultInputV15 {
    pub session_id: String,
    pub run_id: String,
    pub turn: u32,
    pub call_id: String,
    pub tool_name: String,
    pub arguments_json: String,
    pub arguments_truncated: bool,
    pub output_text: String,
    pub output_truncated: bool,
    pub is_error: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ToolResultDecisionV15 {
    Keep,
    Replace(String),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PluginToolResultHookMeta {
    pub plugin: PluginRef,
    pub timeout_ms: u32,
    pub on_failure: FailurePolicyV15,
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
    fn has_v1_5_assistant_contributions(&self, _scope: ToolScope) -> bool {
        false
    }
    fn prompt_layout_v1_5<'a>(
        &'a self,
        _request: PromptLayoutRequestV15,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<PluginPromptLayoutBatch, AgentError>> {
        Box::pin(async {
            Ok(PluginPromptLayoutBatch {
                contributions: Vec::new(),
                dropped: Vec::new(),
            })
        })
    }
    fn v1_5_request_plugins(&self, _scope: ToolScope) -> Vec<PluginRequestHookMeta> {
        Vec::new()
    }
    fn invoke_before_model_request<'a>(
        &'a self,
        _plugin_id: &'a str,
        _request: ModelRequestV15,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<RequestExtensionV15, AgentError>> {
        Box::pin(async {
            Ok(RequestExtensionV15 {
                contexts: Vec::new(),
                parameters: Vec::new(),
                overlay: None,
            })
        })
    }
    fn v1_5_stream_plugins(&self, _scope: ToolScope) -> Vec<PluginStreamHookMeta> {
        Vec::new()
    }
    fn invoke_stream_gate<'a>(
        &'a self,
        _plugin_id: &'a str,
        _event: StreamEventV15,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<StreamDecisionV15, AgentError>> {
        Box::pin(async { Ok(StreamDecisionV15::Allow) })
    }
    fn v1_5_tool_result_plugins(&self, _scope: ToolScope) -> Vec<PluginToolResultHookMeta> {
        Vec::new()
    }
    fn invoke_after_tool_result<'a>(
        &'a self,
        _plugin_id: &'a str,
        _input: ToolResultInputV15,
        _cancel: CancellationToken,
    ) -> BoxFuture<'a, Result<ToolResultDecisionV15, AgentError>> {
        Box::pin(async { Ok(ToolResultDecisionV15::Keep) })
    }
    fn model_parameter_descriptors(
        &self,
        _model_id: &str,
    ) -> Vec<ModelParameterDescriptorV15> {
        Vec::new()
    }
}

pub struct NoExtensions;
impl AgentExtensions for NoExtensions {}

/// Design 3.7: true when every `{{mention:<uuid>}}` marker of `original` appears exactly once in `rewritten` and `rewritten` has no other marker. Use the same marker parser as `mentions.rs`.
pub fn mention_markers_preserved(original: &str, rewritten: &str) -> bool {
    let (Ok(original_ids), Ok(rewritten_ids)) = (
        extract_marker_ids(original),
        extract_marker_ids(rewritten),
    ) else {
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
    use super::{HostPromptBlockV15, mention_markers_preserved};

    const MENTION_A: &str = "{{mention:11111111-1111-4111-8111-111111111111}}";
    const MENTION_B: &str = "{{mention:22222222-2222-4222-8222-222222222222}}";

    #[test]
    fn host_prompt_block_v15_uses_wit_names_and_optionality() {
        let cases = [
            (HostPromptBlockV15::Base, "base", false),
            (HostPromptBlockV15::ReplyLanguage, "reply-language", true),
            (HostPromptBlockV15::PromptHelp, "prompt-help", true),
            (
                HostPromptBlockV15::GlobalInstructions,
                "global-instructions",
                false,
            ),
            (
                HostPromptBlockV15::ProjectInstructions,
                "project-instructions",
                false,
            ),
            (HostPromptBlockV15::Skills, "skills", false),
            (HostPromptBlockV15::MemoryIndex, "memory-index", false),
            (HostPromptBlockV15::GlobalMemory, "global-memory", false),
            (HostPromptBlockV15::CheatSheet, "cheat-sheet", true),
            (HostPromptBlockV15::Plan, "plan", false),
            (HostPromptBlockV15::Scheduled, "scheduled", false),
            (HostPromptBlockV15::SubAgent, "sub-agent", false),
        ];
        for (block, name, optional) in cases {
            assert_eq!(block.as_str(), name);
            assert_eq!(block.is_optional(), optional);
        }
    }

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
            &format!("{MENTION_A} {{{{mention:not-a-uuid}}}}")
        ));
        assert!(!mention_markers_preserved(
            &original,
            &format!("{MENTION_A} {{{{mention:")
        ));
    }
}
