use serde_json::Value;

use crate::contracts::ModelSelection;

pub(crate) fn reasoning_replay(
    part: &Value,
    selection: &ModelSelection,
) -> Option<providers::ReasoningReplay> {
    let replay = part.get("openflowReasoningReplay")?;
    let provider_id = replay.get("providerId")?.as_str()?;
    let protocol = replay
        .get("protocol")
        .and_then(Value::as_str)
        .and_then(crate::contracts::protocol_from_str)?;
    let revision = replay.get("connectionRevision")?.as_str()?;
    if provider_id != selection.provider_id
        || revision != selection.connection_revision
        || protocol != selection.protocol
    {
        return None;
    }
    Some(providers::ReasoningReplay::new(
        provider_id,
        protocol,
        replay.get("data")?.clone(),
    ))
}
