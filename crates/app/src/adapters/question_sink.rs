use std::sync::{Arc, Weak};

use agent::{
    AgentError, ApprovalDecision as AgentApprovalDecision, ApprovalRequest as AgentApprovalRequest,
    MessagePart, QuestionAnswer, QuestionField, QuestionRequest, QuestionSink, SessionSnapshot,
    ToolScope, ToolStatus,
};
use project_model::{
    SemanticSnapshot as CoreSemanticSnapshot, SymbolCategory, SymbolId, parse_reference,
    parse_target, resolve, resolve_in_scope,
};
use types::CancellationToken;

use crate::adapters::run_admission::{ActiveRunBinding, AgentManager, RunRegistry};
use crate::tasks::QuestionValidator;
use crate::{
    AppError, AppHandle, ApprovalDecision, ApprovalRequest, PortFuture, Shared, app_error,
};

pub(crate) struct AppQuestionSink {
    handle: Weak<Shared>,
    runs: Arc<RunRegistry>,
}

impl AppQuestionSink {
    pub(crate) fn new(handle: Weak<Shared>, runs: Arc<RunRegistry>) -> Self {
        Self { handle, runs }
    }
}

impl QuestionSink for AppQuestionSink {
    fn ask(
        &self,
        mut request: QuestionRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'_, Result<QuestionAnswer, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::QuestionInvalid);
            };
            let Some(active) = self.runs.get(&request.run_id) else {
                return Err(AgentError::QuestionInvalid);
            };
            if run_is_unattended(&handle, &active).await {
                return Err(AgentError::QuestionInvalid);
            }
            let timeout = request.timeout;
            {
                let snapshot = handle
                    .semantic_project()
                    .ok()
                    .map(|project| project.snapshot());
                resolve_question_media(
                    &mut request.fields,
                    snapshot.as_deref().map(|snapshot| snapshot.core()),
                );
            }
            let validator = build_question_validator(request.fields.clone());
            let (id, receiver) = handle.register_question(
                Some(active.project_id),
                Some(active.project_summary),
                Some(active.task_id),
                Some(active.execution_id),
                request,
                Some(validator),
            );
            let outcome = if let Some(limit) = timeout {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        handle.remove_pending_question(&id);
                        return Err(AgentError::Cancelled);
                    }
                    _ = tokio::time::sleep(limit) => {
                        handle.remove_pending_question(&id);
                        return Err(AgentError::QuestionInvalid);
                    }
                    response = receiver => response,
                }
            } else {
                tokio::select! {
                    _ = cancel.cancelled() => {
                        handle.remove_pending_question(&id);
                        return Err(AgentError::Cancelled);
                    }
                    response = receiver => response,
                }
            };
            match outcome {
                Ok(Ok(answer)) => Ok(answer),
                Ok(Err(_)) | Err(_) => Err(AgentError::QuestionInvalid),
            }
        })
    }

    fn approve<'a>(
        &'a self,
        request: AgentApprovalRequest,
        cancel: CancellationToken,
    ) -> PortFuture<'a, Result<AgentApprovalDecision, AgentError>> {
        Box::pin(async move {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let Some(handle) = self.handle.upgrade().map(AppHandle) else {
                return Err(AgentError::ApprovalInvalid);
            };
            let current_project_id = {
                let state = handle.state();
                state.project.as_ref().map(|project| project.id)
            };
            let matched = match request
                .run_id()
                .and_then(|run_id| self.runs.for_approval(None, Some(run_id)))
            {
                Some(binding) => Some(binding),
                None => resolve_approval_binding(&handle, &self.runs, request.call_id()).await,
            };
            let Some(active) =
                matched.or_else(|| self.runs.for_approval(current_project_id, None))
            else {
                return Err(AgentError::ApprovalInvalid);
            };
            if run_is_unattended(&handle, &active).await {
                return Ok(AgentApprovalDecision::Denied);
            }
            if current_project_id != Some(active.project_id) {
                return Err(AgentError::ApprovalInvalid);
            }
            let app_request = match request {
                AgentApprovalRequest::Command(approval) => {
                    ApprovalRequest::AgentCommand { approval }
                }
                AgentApprovalRequest::Patch(approval) => ApprovalRequest::AgentPatch { approval },
                AgentApprovalRequest::PluginTool(approval) => {
                    ApprovalRequest::AgentPluginTool { approval }
                }
                _ => return Err(AgentError::ApprovalInvalid),
            };
            let (id, receiver) = handle.register_agent_approval(
                Some(active.project_id),
                Some(active.project_summary),
                Some(active.task_id),
                Some(active.execution_id),
                Some(active.session),
                app_request,
            );
            let outcome = tokio::select! {
                _ = cancel.cancelled() => {
                    handle.remove_pending_agent_approval(&id);
                    return Err(AgentError::Cancelled);
                }
                response = receiver => response,
            };
            match outcome {
                Ok(Ok(ApprovalDecision::Approve)) => Ok(AgentApprovalDecision::Approved),
                Ok(Ok(ApprovalDecision::Deny)) => Ok(AgentApprovalDecision::Denied),
                Ok(Ok(ApprovalDecision::Abort)) => Ok(AgentApprovalDecision::Abort),
                Ok(Err(_)) | Err(_) => Err(AgentError::ApprovalInvalid),
            }
        })
    }
}

async fn run_is_unattended(handle: &AppHandle, binding: &ActiveRunBinding) -> bool {
    if binding.scope == ToolScope::Scheduled {
        return true;
    }
    let Ok(manager) = AgentManager::for_handle(handle) else {
        return false;
    };
    manager
        .runtime()
        .subscribe(&binding.session)
        .await
        .is_ok_and(|(snapshot, _)| {
            snapshot.run_id.as_ref() == Some(&binding.run_id) && snapshot.scheduled
        })
}

async fn resolve_approval_binding(
    handle: &AppHandle,
    runs: &RunRegistry,
    call_id: &str,
) -> Option<ActiveRunBinding> {
    let manager = AgentManager::for_handle(handle).ok()?;
    for binding in runs.active_bindings() {
        let Ok((snapshot, _)) = manager.runtime().subscribe(&binding.session).await else {
            continue;
        };
        if snapshot.run_id.as_ref() == Some(&binding.run_id)
            && snapshot_has_running_call(&snapshot, call_id)
        {
            return runs.for_approval(None, Some(&binding.run_id));
        }
    }
    None
}

fn snapshot_has_running_call(snapshot: &SessionSnapshot, call_id: &str) -> bool {
    snapshot.messages.iter().rev().any(|message| {
        message.parts.iter().rev().any(|part| {
            matches!(
                part,
                MessagePart::Tool { call, .. }
                    if call.id == call_id && call.status == ToolStatus::Running
            )
        })
    })
}

fn build_question_validator(fields: Vec<QuestionField>) -> QuestionValidator {
    Arc::new(move |answer: &QuestionAnswer| -> Result<(), AppError> {
        for field in &fields {
            let value = answer.values.get(&field.field);
            let custom_key = format!("{}.custom", field.field);
            let custom = answer.values.get(&custom_key);
            if !field.allow_custom && custom.is_some_and(|value| !value.is_null()) {
                return Err(app_error("agent.question_invalid"));
            }
            if custom.is_some_and(|value| !value.is_null() && value.as_str().is_none()) {
                return Err(app_error("agent.question_invalid"));
            }
            if field.required {
                let missing_value = match value {
                    None | Some(serde_json::Value::Null) => true,
                    Some(serde_json::Value::String(text)) => text.trim().is_empty(),
                    Some(serde_json::Value::Array(items)) => items.is_empty(),
                    Some(_) => false,
                };
                let custom_present = field.allow_custom
                    && custom.is_some_and(|value| {
                        value
                            .as_str()
                            .is_some_and(|text| !text.trim().is_empty())
                    });
                if missing_value && !custom_present {
                    return Err(app_error("agent.question_invalid"));
                }
            }
            if is_checkbox_field(field) {
                match value {
                    None | Some(serde_json::Value::Null) => {}
                    Some(serde_json::Value::Array(items)) => {
                        for item in items {
                            let Some(selected) = item.as_str() else {
                                return Err(app_error("agent.question_invalid"));
                            };
                            if !field.options.iter().any(|option| option.value == selected) {
                                return Err(app_error("agent.question_invalid"));
                            }
                        }
                    }
                    Some(_) => return Err(app_error("agent.question_invalid")),
                }
            } else {
                if !field.options.is_empty()
                    && let Some(serde_json::Value::String(selected)) = value
                    && !field.options.iter().any(|option| option.value == *selected)
                {
                    return Err(app_error("agent.question_invalid"));
                }
                if is_choice_or_confirm_field(field)
                    && value.is_some_and(|value| !value.is_null() && value.as_str().is_none())
                {
                    return Err(app_error("agent.question_invalid"));
                }
            }
            if is_note_field(field)
                && let Some(note) = answer.values.get(&format!("{}.note", field.field))
                && !note.is_null()
                && note.as_str().is_none()
            {
                return Err(app_error("agent.question_invalid"));
            }
        }
        Ok(())
    })
}

fn is_checkbox_field(field: &QuestionField) -> bool {
    matches!(
        field.field_type.as_str(),
        "checkbox" | "multiselect" | "multiSelect"
    )
}

fn is_choice_or_confirm_field(field: &QuestionField) -> bool {
    matches!(field.field_type.as_str(), "radio" | "confirm" | "select")
}

fn is_note_field(field: &QuestionField) -> bool {
    matches!(
        field.field_type.as_str(),
        "radio" | "checkbox" | "confirm" | "select" | "multiselect" | "multiSelect"
    )
}

fn resolve_question_media(
    fields: &mut [QuestionField],
    snapshot: Option<&CoreSemanticSnapshot>,
) {
    for field in fields {
        for option in &mut field.options {
            let Some(media) = option.media.as_deref() else {
                continue;
            };
            option.media_path = None;
            option.media_missing = true;
            let Some(core) = snapshot else {
                continue;
            };
            if let Some(path) = resolve_question_media_path(core, media) {
                option.media_path = Some(path);
                option.media_missing = false;
            }
        }
    }
}

fn resolve_question_media_path(core: &CoreSemanticSnapshot, media: &str) -> Option<String> {
    let media = media.trim();
    let reference = parse_reference(media)?;
    if reference.error().is_some() || !reference.is_braced() {
        return None;
    }
    let target = parse_target(reference.text()).ok()?;
    if let Ok(resolved) = resolve(core, &target) {
        return resolved_media_path(core, &resolved);
    }
    let root = target.root()?;
    let address = target.address_text();
    let mut matched_scope = None;
    for row in core.generation_nodes() {
        if row.root() == root && row.address() == address {
            if matched_scope.is_some() {
                return None;
            }
            matched_scope = Some(row.scope().clone());
        }
    }
    let scope = matched_scope?;
    let resolved = resolve_in_scope(core, &scope, &target).ok()?;
    resolved_media_path(core, &resolved)
}

fn resolved_media_path(
    core: &CoreSemanticSnapshot,
    resolved: &project_model::ResolvedTarget,
) -> Option<String> {
    match resolved.category() {
        SymbolCategory::Entity | SymbolCategory::Variant => {
            let row = core
                .row_in_scope(resolved.scope(), resolved.address())
                .or_else(|| core.row(resolved.address()))?;
            if let Some(media) = row.media_source().filter(|source| !source.is_empty()) {
                return Some(media.to_owned());
            }
            if row.category() != SymbolCategory::Entity {
                return None;
            }
            let default_address = format!("{}/{}", row.address(), SymbolId::DEFAULT_VARIANT);
            core.row_in_scope(row.scope(), &default_address)
                .and_then(|default_row| {
                    default_row
                        .media_source()
                        .filter(|source| !source.is_empty())
                        .map(str::to_owned)
                })
        }
        SymbolCategory::GenerationNode | SymbolCategory::Media => resolved
            .media()
            .map(|media| media.path().to_owned())
            .filter(|path| !path.is_empty()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use project_model::{SemanticUpdate, SourceFile, parse_source, update_snapshot};

    use super::*;
    use crate::QuestionOption;

    fn answer(entries: serde_json::Value) -> QuestionAnswer {
        let serde_json::Value::Object(values) = entries else {
            panic!("expected object");
        };
        QuestionAnswer { values }
    }

    fn radio_field(allow_custom: bool) -> QuestionField {
        let mut field = QuestionField::new("look", "Look", "radio");
        field.options = vec![
            QuestionOption::new("Rain coat", "Rain coat"),
            QuestionOption::new("Festival robe", "Festival robe"),
        ];
        field.required = true;
        field.allow_custom = allow_custom;
        field
    }

    #[test]
    fn validator_accepts_custom_answer_for_required_question() {
        let validator = build_question_validator(vec![radio_field(true)]);
        assert!(
            validator(&answer(serde_json::json!({"look.custom": "Silk cloak"}))).is_ok()
        );
        assert!(
            validator(&answer(serde_json::json!({"look": "Rain coat"}))).is_ok()
        );
    }

    #[test]
    fn validator_rejects_unknown_option_and_invalid_checkbox_element() {
        let mut checkbox = QuestionField::new("tags", "Tags", "checkbox");
        checkbox.options = vec![
            QuestionOption::new("night", "night"),
            QuestionOption::new("rain", "rain"),
        ];
        checkbox.required = true;
        let mut confirm = QuestionField::new("go", "Go", "confirm");
        confirm.options = vec![QuestionOption::new("yes", ""), QuestionOption::new("no", "")];
        confirm.required = true;
        let validator = build_question_validator(vec![radio_field(true), checkbox, confirm]);
        let error = validator(&answer(serde_json::json!({
            "look": "Unknown",
            "tags": ["night"],
            "go": "yes"
        })))
        .expect_err("invalid option rejected");
        assert_eq!(error.code().as_str(), "agent.question_invalid");
        let error = validator(&answer(serde_json::json!({
            "look": "Rain coat",
            "tags": ["night", "unknown"],
            "go": "yes"
        })))
        .expect_err("invalid checkbox element rejected");
        assert_eq!(error.code().as_str(), "agent.question_invalid");
        assert!(
            validator(&answer(serde_json::json!({
                "look": "Rain coat",
                "look.note": "Keep it dry",
                "tags": ["night", "rain"],
                "tags.note": "Rain at night",
                "go": "yes",
                "go.note": "Confirmed"
            })))
            .is_ok()
        );
    }

    #[test]
    fn validator_only_accepts_custom_when_allowed() {
        let validator = build_question_validator(vec![radio_field(false)]);
        let error = validator(&answer(serde_json::json!({
            "look": "Rain coat",
            "look.custom": "Silk cloak"
        })))
        .expect_err("custom rejected");
        assert_eq!(error.code().as_str(), "agent.question_invalid");
        assert!(
            validator(&answer(serde_json::json!({"look": "Rain coat"}))).is_ok()
        );
    }

    fn entity_snapshot() -> CoreSemanticSnapshot {
        let source = r#"<entity id="linxiao" kind="character" name="林霄">
  <variant id="default" name="少年">
    <desc>黑发微乱。</desc>
    <media id="front" src="media/imports/young.png" name="正面照" />
  </variant>
  <variant id="elder" name="长者">
    <desc>须发花白。</desc>
    <media id="front" src="media/imports/elder.png" name="老年照" />
  </variant>
</entity>
"#;
        let file = SourceFile::new(
            "entities/linxiao.xml".to_owned(),
            "rev-1".to_owned(),
            Arc::from(source.as_bytes()),
        );
        update_snapshot(
            None,
            SemanticUpdate::new().with_file(parse_source(file, None)),
        )
    }

    #[test]
    fn question_media_resolves_entity_media_and_marks_missing_reference() {
        let snapshot = entity_snapshot();
        let mut fields = vec![radio_field(true)];
        fields[0].options[0].media = Some("@{linxiao}".to_owned());
        fields[0].options[1].media = Some("@{missing_entity}".to_owned());
        resolve_question_media(&mut fields, Some(&snapshot));
        assert_eq!(
            fields[0].options[0].media_path.as_deref(),
            Some("media/imports/young.png")
        );
        assert!(!fields[0].options[0].media_missing);
        assert_eq!(fields[0].options[1].media_path, None);
        assert!(fields[0].options[1].media_missing);
    }

    #[test]
    fn question_media_resolves_default_variant_variant_and_generation_node() {
        let base = entity_snapshot();
        let node = r#"<image-gen id="shot01" name="Shot 01">
  <params provider="studio" model="image-preview" />
  <prompt>a shot</prompt>
</image-gen>
"#;
        let output = r#"{"version":2,"node":"shot01","src":"media/outputs/shot01.png"}"#;
        let snapshot = update_snapshot(
            Some(&base),
            SemanticUpdate::new()
                .with_file(parse_source(
                    SourceFile::new(
                        "canvases/main/nodes/shot01.xml".to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(node.as_bytes()),
                    ),
                    None,
                ))
                .with_file(parse_source(
                    SourceFile::new(
                        "canvases/main/results/shot01.json".to_owned(),
                        "rev-1".to_owned(),
                        Arc::from(output.as_bytes()),
                    ),
                    None,
                )),
        );
        let mut field = radio_field(true);
        field.options = vec![
            QuestionOption::new("Bare", "Bare"),
            QuestionOption::new("Default", "Default"),
            QuestionOption::new("Elder", "Elder"),
            QuestionOption::new("Shot", "Shot"),
        ];
        field.options[0].media = Some("@{linxiao}".to_owned());
        field.options[1].media = Some("@{linxiao/default}".to_owned());
        field.options[2].media = Some("@{linxiao/elder}".to_owned());
        field.options[3].media = Some("@{shot01}".to_owned());
        let mut fields = vec![field];
        resolve_question_media(&mut fields, Some(&snapshot));
        assert_eq!(
            fields[0].options[0].media_path.as_deref(),
            Some("media/imports/young.png")
        );
        assert_eq!(
            fields[0].options[1].media_path.as_deref(),
            Some("media/imports/young.png")
        );
        assert_eq!(
            fields[0].options[2].media_path.as_deref(),
            Some("media/imports/elder.png")
        );
        assert_eq!(
            fields[0].options[3].media_path.as_deref(),
            Some("media/outputs/shot01.png")
        );
        assert!(fields[0].options.iter().all(|option| !option.media_missing));
    }
}
