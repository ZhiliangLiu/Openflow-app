use std::sync::Arc;

use agent::{
    ExecutionMode, Tool, ToolAccess, ToolContext, ToolDefinition, ToolError, ToolInvocation,
    ToolOutput,
};
use project_model::{
    CONTINUITY_LEDGER_PATH, ContinuityLedger, ContinuityLedgerError, ContinuityStateEvent,
    EntityKind, InformationGap, MaterializedContinuityView, SemanticSnapshot,
    append_continuity_events, compute_impact_of, derive_info_gap_matrix, derive_state_at,
    parse_continuity_ledger, parse_target, run_continuity_check, script_scene_ids,
};
use serde::Deserialize;
use serde_json::{Value, json};
use types::CancellationToken;
use workspace::{FileRevision, Workspace, WorkspaceError, WorkspacePath, WriteMode};

use crate::PortFuture;
use crate::adapters::semantic_tools::{SemanticToolRun, workspace_tool_error};

const INCLUDE_PROPOSALS_DESCRIPTION: &str =
    "Also replay events whose status is proposal. Default false: only confirmed and realized events count.";

#[derive(Default)]
struct StoredLedger {
    text: String,
    revision: Option<FileRevision>,
}

fn ledger_path() -> Result<WorkspacePath, ToolError> {
    WorkspacePath::parse(CONTINUITY_LEDGER_PATH).map_err(workspace_tool_error)
}

fn ledger_error(error: ContinuityLedgerError) -> ToolError {
    ToolError::Failed(format!("continuity.ledger_invalid: {error}"))
}

async fn read_stored_ledger(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<StoredLedger, ToolError> {
    match workspace.read(&ledger_path()?, cancel).await {
        Ok(content) => {
            let (bytes, revision) = content.into_parts();
            let text = String::from_utf8(bytes)
                .map_err(|_| ToolError::Failed("app.invalid_utf8".to_owned()))?;
            Ok(StoredLedger {
                text,
                revision: Some(revision),
            })
        }
        Err(WorkspaceError::NotFound) => Ok(StoredLedger::default()),
        Err(error) => Err(workspace_tool_error(error)),
    }
}

async fn read_ledger(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<ContinuityLedger, ToolError> {
    let stored = read_stored_ledger(workspace, cancel).await?;
    parse_continuity_ledger(&stored.text).map_err(ledger_error)
}

async fn append_to_ledger(
    workspace: &Workspace,
    events: &[ContinuityStateEvent],
    cancel: &CancellationToken,
) -> Result<ContinuityLedger, ToolError> {
    let path = ledger_path()?;
    let stored = read_stored_ledger(workspace, cancel).await?;
    let updated = append_continuity_events(&stored.text, events).map_err(ledger_error)?;
    let ledger = parse_continuity_ledger(&updated).map_err(ledger_error)?;
    let mode = match stored.revision {
        Some(revision) => WriteMode::Overwrite {
            expected: Some(revision),
        },
        None => {
            if let Some(parent) = path.parent() {
                workspace
                    .create_directory(&parent)
                    .await
                    .map_err(workspace_tool_error)?;
            }
            WriteMode::CreateNew
        }
    };
    if cancel.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    workspace
        .write(&path, updated.as_bytes(), mode)
        .await
        .map_err(workspace_tool_error)?;
    Ok(ledger)
}

fn include_proposals(arguments: &Value) -> Result<bool, ToolError> {
    match arguments.get("includeProposals") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(include)) => Ok(*include),
        Some(_) => Err(ToolError::InvalidArguments("includeProposals".to_owned())),
    }
}

fn required_text<'a>(arguments: &'a Value, field: &str) -> Result<&'a str, ToolError> {
    arguments
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| ToolError::InvalidArguments(field.to_owned()))
}

fn parse_events(arguments: &Value) -> Result<Vec<ContinuityStateEvent>, ToolError> {
    let events = arguments
        .get("events")
        .ok_or_else(|| ToolError::InvalidArguments("events".to_owned()))
        .and_then(|events| {
            Vec::<ContinuityStateEvent>::deserialize(events)
                .map_err(|error| ToolError::InvalidArguments(format!("events: {error}")))
        })?;
    if events.is_empty() {
        return Err(ToolError::InvalidArguments(
            "events: at least one event is required".to_owned(),
        ));
    }
    Ok(events)
}

fn can_hold_knowledge(snapshot: &SemanticSnapshot, entity_id: &str) -> bool {
    let entity_kind = snapshot.row(entity_id).and_then(|row| row.entity_kind());
    !matches!(
        entity_kind,
        Some(EntityKind::Location | EntityKind::Prop | EntityKind::Style)
    )
}

fn information_gaps(
    view: &MaterializedContinuityView,
    snapshot: &SemanticSnapshot,
) -> Vec<InformationGap> {
    let mut gaps = derive_info_gap_matrix(view);
    for gap in &mut gaps {
        gap.unknown_by
            .retain(|entity_id| can_hold_knowledge(snapshot, entity_id));
    }
    gaps
}

fn structured_output(value: Value) -> ToolOutput {
    ToolOutput::text(value.to_string()).with_details(value)
}

pub(crate) struct ContinuityStateAtTool {
    run: Arc<SemanticToolRun>,
}

impl ContinuityStateAtTool {
    pub(crate) fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for ContinuityStateAtTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "continuity_state_at",
            "Replay the continuity ledger up to one story time and return each entity's appearance variant, active injuries, held items, known facts and location state, plus a derived matrix of which recorded entities know each fact; places, props and styles are not listed as unaware. The result is a read-only view: derivedFromDigest names the ledger content it came from, and uncoveredScenes lists script scenes without a counted event up to that time, whose states are unknown.",
            json!({
                "type": "object",
                "properties": {
                    "storyTime": { "type": "string", "description": "Story time to replay to, inclusive, in the same sortable notation as the ledger, for example day03-20:00. This is time inside the story, not broadcast order." },
                    "includeProposals": { "type": "boolean", "description": INCLUDE_PROPOSALS_DESCRIPTION }
                },
                "required": ["storyTime"]
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let story_time = required_text(&call.arguments, "storyTime")?;
            let include_proposals = include_proposals(&call.arguments)?;
            let snapshot = self.run.snapshot()?;
            let scenes = script_scene_ids(snapshot.core());
            let ledger = read_ledger(&self.run.workspace()?, &context.cancel).await?;
            let view = derive_state_at(&ledger, story_time, include_proposals, &scenes);
            let uncovered_scenes = scenes
                .iter()
                .filter(|scene| !view.covered_scenes.contains(*scene))
                .collect::<Vec<_>>();
            Ok(structured_output(json!({
                "state": view,
                "informationGaps": information_gaps(&view, snapshot.core()),
                "uncoveredScenes": uncovered_scenes,
            })))
        })
    }
}

pub(crate) struct ContinuityImpactOfTool {
    run: Arc<SemanticToolRun>,
}

impl ContinuityImpactOfTool {
    pub(crate) fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for ContinuityImpactOfTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "continuity_impact_of",
            "List what a change to one entity, generation node or document reaches, directly and through other nodes, scripts and storyboard rows. Items are tiered by what the consumer reads: desc_or_anchor (text such as #desc or #anchor), media_image (images or generated output) and name_only (only the name, including plain mentions in prose). hopDistance counts the steps from the change. Nothing is changed or regenerated.",
            json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "Address of the changed object, for example hero, or with the changed selector, for example hero#desc, hero#image or hero#name. Without a selector every kind of change is assumed. A variant address reports the impact of its whole entity." }
                },
                "required": ["target"]
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let invalid_target = || ToolError::InvalidArguments("target".to_owned());
            let target = parse_target(required_text(&call.arguments, "target")?)
                .map_err(|_| invalid_target())?;
            let root = target.root().ok_or_else(invalid_target)?;
            let snapshot = self.run.snapshot()?;
            let snapshot = snapshot.core();
            if !snapshot.symbols().any(|row| row.root() == root) {
                return Err(ToolError::InvalidArguments(format!(
                    "target: no symbol has the id {root}"
                )));
            }
            let report = compute_impact_of(snapshot, root, target.selector());
            Ok(structured_output(json!(report)))
        })
    }
}

pub(crate) struct ContinuityCheckTool {
    run: Arc<SemanticToolRun>,
}

impl ContinuityCheckTool {
    pub(crate) fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for ContinuityCheckTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "continuity_check",
            "Check the continuity ledger against every script scene. verdict is confirmed_conflict, indeterminate or no_confirmed_conflict. While a scene has no counted event the check stays indeterminate unless one story point contradicts itself, because the missing scene may hold the explanation. Findings cite event ids and sources. The check never changes scripts, storyboards or the ledger.",
            json!({
                "type": "object",
                "properties": {
                    "includeProposals": { "type": "boolean", "description": INCLUDE_PROPOSALS_DESCRIPTION }
                }
            }),
        )
        .with_access(ToolAccess::ReadOnly)
        .with_execution_mode(ExecutionMode::Parallel)
        .with_guideline("Report an indeterminate continuity_check as unknown, never as consistent, and name the uncovered scenes.")
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, false)?;
            let include_proposals = include_proposals(&call.arguments)?;
            let scenes = script_scene_ids(self.run.snapshot()?.core());
            let ledger = read_ledger(&self.run.workspace()?, &context.cancel).await?;
            let report = run_continuity_check(&ledger, &scenes, include_proposals);
            Ok(structured_output(json!(report)))
        })
    }
}

pub(crate) struct ContinuityLedgerAppendTool {
    run: Arc<SemanticToolRun>,
}

impl ContinuityLedgerAppendTool {
    pub(crate) fn new(run: Arc<SemanticToolRun>) -> Self {
        Self { run }
    }
}

impl Tool for ContinuityLedgerAppendTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new(
            "continuity_ledger_append",
            "Append state events to the continuity ledger at continuity/events.jsonl. Recorded lines are never changed or removed: advance a status by appending the same event with a new event_id, and correct a wrong value by appending a clear for the same scene_id, story_time, broadcast_order, attribute and key, followed by the right event. Either all events of a call are recorded or none.",
            json!({
                "type": "object",
                "properties": {
                    "events": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "event_id": { "type": "string", "description": "New id, unique in the ledger." },
                                "episode": { "type": "string", "description": "Episode, for example ep01." },
                                "scene_id": { "type": "string", "description": "Script scene, for example 1-3, or its heading anchor; use the ids listed as uncovered by continuity_check. Not a shot number." },
                                "story_time": { "type": "string", "description": "When it happens inside the story, zero-padded so that text order is time order, for example day03-20:00. A flashback uses its own earlier time." },
                                "broadcast_order": { "type": "integer", "minimum": 0, "description": "Position of the scene in the order the audience sees it." },
                                "entity_id": { "type": "string", "description": "Entity id whose state changes; may be empty only for confirm_coverage." },
                                "attribute": { "type": "string", "enum": ["appearance_variant", "injury", "held_item", "knowledge", "location_state"] },
                                "operation": { "type": "string", "enum": ["set", "acquire", "lose", "clear", "confirm_coverage"], "description": "For appearance_variant and location_state, set records the new value. For injury, held_item and knowledge, acquire and lose are changes, while set only restates what already holds and never explains a reversal. clear removes one key, or every key when key is empty; confirm_coverage records that the scene was inspected and changes nothing." },
                                "key": { "type": "string", "description": "Item, injury part or knowledge topic. Empty for appearance_variant and location_state." },
                                "value": { "type": "string", "description": "New variant, location state, or detail of the item, injury or fact." },
                                "source_ref": { "type": "string", "description": "Where the fact comes from, for example @{ep01-script/s03}." },
                                "status": { "type": "string", "enum": ["proposal", "confirmed", "realized"], "description": "proposal until the user approves it, confirmed once approved, realized once adopted footage shows it. Default proposal." }
                            },
                            "required": ["event_id", "episode", "scene_id", "story_time", "broadcast_order", "attribute", "operation", "source_ref"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["events"]
            }),
        )
        .with_access(ToolAccess::Mutating)
        .with_execution_mode(ExecutionMode::Sequential)
    }

    fn execute(
        &self,
        call: ToolInvocation,
        context: ToolContext,
    ) -> PortFuture<'_, Result<ToolOutput, ToolError>> {
        Box::pin(async move {
            self.run.verify_active(&context, true)?;
            let events = parse_events(&call.arguments)?;
            let ledger =
                append_to_ledger(&self.run.workspace()?, &events, &context.cancel).await?;
            Ok(structured_output(json!({
                "path": CONTINUITY_LEDGER_PATH,
                "appended": events.len(),
                "eventCount": ledger.events.len(),
                "ledgerDigest": ledger.digest,
            })))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use project_model::{SemanticUpdate, SourceFile, parse_source, update_snapshot};
    use workspace::WorkspaceRoot;

    fn events(event_id: &str) -> Vec<ContinuityStateEvent> {
        parse_events(&json!({
            "events": [{
                "event_id": event_id,
                "episode": "ep01",
                "scene_id": "1-1",
                "story_time": "day01-08:00",
                "broadcast_order": 1,
                "entity_id": "hero",
                "attribute": "held_item",
                "operation": "acquire",
                "key": "sword",
                "source_ref": "@{ep01-script/s01}"
            }]
        }))
        .expect("events")
    }

    #[tokio::test]
    async fn appends_keep_recorded_bytes_and_rejected_events_write_nothing() {
        let directory = tempfile::tempdir().expect("tempdir");
        let root = WorkspaceRoot::open(directory.path())
            .await
            .expect("open root");
        let workspace = Workspace::new(root);
        let cancel = CancellationToken::new();
        let file = directory.path().join(CONTINUITY_LEDGER_PATH);

        let empty = read_ledger(&workspace, &cancel).await.expect("no ledger");
        assert_eq!(empty.events, Vec::new());
        assert!(!file.exists());

        append_to_ledger(&workspace, &events("e1"), &cancel)
            .await
            .expect("first append");
        let first = std::fs::read(&file).expect("first bytes");
        let ledger = append_to_ledger(&workspace, &events("e2"), &cancel)
            .await
            .expect("second append");
        let second = std::fs::read(&file).expect("second bytes");
        assert_eq!(ledger.events.len(), 2);
        assert!(second.starts_with(&first));

        let repeated = append_to_ledger(&workspace, &events("e1"), &cancel).await;
        assert!(matches!(
            repeated,
            Err(ToolError::Failed(message)) if message.starts_with("continuity.ledger_invalid")
        ));
        assert_eq!(std::fs::read(&file).expect("unchanged bytes"), second);
    }

    #[test]
    fn places_are_not_listed_as_unaware_of_a_fact() {
        let mut update = SemanticUpdate::new();
        for (id, entity_kind) in [
            ("hero", "character"),
            ("rival", "character"),
            ("inn", "location"),
        ] {
            let text = format!(
                "<entity id=\"{id}\" kind=\"{entity_kind}\" name=\"{id}\"><variant id=\"default\" name=\"Default\"><desc>plain</desc></variant></entity>"
            );
            let file = SourceFile::new(
                format!("entities/{id}.xml"),
                "rev-1".to_owned(),
                Arc::from(text.as_bytes()),
            );
            update = update.with_file(parse_source(file, None));
        }
        let snapshot = update_snapshot(None, update);
        let recorded = [
            ("hero", "knowledge", "letter", "forged"),
            ("rival", "appearance_variant", "", "robe"),
            ("inn", "location_state", "", "burnt"),
        ]
        .map(|(entity_id, attribute, key, value)| {
            json!({
                "event_id": entity_id,
                "episode": "ep01",
                "scene_id": "1-1",
                "story_time": "day01",
                "broadcast_order": 1,
                "entity_id": entity_id,
                "attribute": attribute,
                "operation": "set",
                "key": key,
                "value": value,
                "source_ref": "@{ep01-script/s01}",
                "status": "confirmed"
            })
        });
        let events = parse_events(&json!({ "events": recorded })).expect("events");
        let text = append_continuity_events("", &events).expect("ledger text");
        let ledger = parse_continuity_ledger(&text).expect("ledger");
        let view = derive_state_at(&ledger, "day01", false, &[]);
        let gaps = information_gaps(&view, &snapshot);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].known_by, ["hero"]);
        assert_eq!(gaps[0].unknown_by, ["rival"]);
    }

    #[test]
    fn append_arguments_need_at_least_one_complete_event() {
        for arguments in [
            json!({}),
            json!({ "events": [] }),
            json!({ "events": [{ "event_id": "e1" }] }),
        ] {
            assert!(matches!(
                parse_events(&arguments),
                Err(ToolError::InvalidArguments(message)) if message.starts_with("events")
            ));
        }
    }
}
