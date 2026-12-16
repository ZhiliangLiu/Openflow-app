use serde::{Deserialize, Serialize};

use crate::contracts::{
    AgentError, DEFAULT_MAX_GOAL_ROUNDS, GoalCommand, GoalState, GoalStatus, PlanState,
};
use crate::session::SessionDocument;

pub(crate) const PLAN_INSTRUCTIONS: &str = "Plan mode is on. First understand the user's goal; you may read materials, inspect the canvas, and ask questions. At this stage, do only exploration and plan design: do not modify the workspace, canvas, materials, or settings, do not start generation, and do not delegate these operations. When the plan is complete, call exit_plan_mode separately to submit a Markdown plan for user review. Execute only after the user approves; if the user asks to continue planning, revise according to their feedback.";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoalRecord {
    id: String,
    revision: u64,
    objective: String,
    status: GoalStatus,
    rounds: u32,
    max_rounds: u32,
    reason: Option<String>,
}

impl GoalRecord {
    fn from_state(goal: &GoalState) -> Self {
        Self {
            id: goal.id.clone(),
            revision: goal.revision,
            objective: goal.objective.clone(),
            status: goal.status,
            rounds: goal.rounds,
            max_rounds: goal.max_rounds,
            reason: goal.reason.clone(),
        }
    }

    fn into_state(self, running: bool) -> GoalState {
        GoalState {
            id: self.id,
            revision: self.revision,
            objective: self.objective,
            status: self.status,
            rounds: self.rounds,
            max_rounds: self.max_rounds,
            reason: self.reason,
            running,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct GoalRoundStart {
    pub id: String,
    pub first_round: u32,
    pub instructions: String,
}

pub(crate) fn read_plan(document: &SessionDocument) -> PlanState {
    PlanState {
        active: document.plan_active(),
    }
}

pub(crate) fn has_messages(document: &SessionDocument) -> bool {
    document
        .branch()
        .iter()
        .any(|entry| entry.entry_type == "message")
}

pub(crate) fn save_plan(
    document: &mut SessionDocument,
    active: bool,
    timestamp: &str,
) -> Result<PlanState, AgentError> {
    document.set_plan(active, timestamp)?;
    Ok(PlanState { active })
}

pub(crate) fn read_goal(document: &SessionDocument, running: bool) -> Option<GoalState> {
    let value = document.goal_value()?;
    let record: GoalRecord = serde_json::from_value(value).ok()?;
    let running = running && record.status == GoalStatus::Active;
    Some(record.into_state(running))
}

fn save_goal(
    document: &mut SessionDocument,
    goal: Option<&GoalState>,
    timestamp: &str,
) -> Result<(), AgentError> {
    let value = match goal {
        Some(goal) => Some(
            serde_json::to_value(GoalRecord::from_state(goal))
                .map_err(|_| AgentError::GoalConflict)?,
        ),
        None => None,
    };
    document.set_goal(value.as_ref(), timestamp)
}

fn goal_objective(objective: &str) -> Result<String, AgentError> {
    let objective = objective.trim();
    if objective.is_empty() || objective.chars().count() > 8000 {
        return Err(AgentError::GoalConflict);
    }
    Ok(objective.to_owned())
}

fn goal_reason(reason: Option<&str>) -> Result<Option<String>, AgentError> {
    let Some(reason) = reason else {
        return Ok(None);
    };
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 4000 {
        return Err(AgentError::GoalConflict);
    }
    Ok(Some(reason.to_owned()))
}

pub(crate) fn apply_goal_command(
    document: &mut SessionDocument,
    command: &GoalCommand,
    running: bool,
    timestamp: &str,
) -> Result<Option<GoalState>, AgentError> {
    let current_record = document
        .goal_value()
        .and_then(|value| serde_json::from_value::<GoalRecord>(value).ok());
    let current = current_record
        .clone()
        .map(|record| record.into_state(running));
    match command {
        GoalCommand::Create { objective } => {
            if running {
                return Err(AgentError::GoalConflict);
            }
            if current
                .as_ref()
                .is_some_and(|goal| goal.status != GoalStatus::Completed)
            {
                return Err(AgentError::GoalConflict);
            }
            let goal = GoalState {
                id: uuid::Uuid::new_v4().to_string(),
                revision: 1,
                objective: goal_objective(objective)?,
                status: GoalStatus::Active,
                rounds: 0,
                max_rounds: DEFAULT_MAX_GOAL_ROUNDS,
                reason: None,
                running,
            };
            save_goal(document, Some(&goal), timestamp)?;
            Ok(Some(goal))
        }
        GoalCommand::Edit {
            id,
            revision,
            objective,
        } => {
            let mut goal = require_goal(current, id, *revision)?;
            if goal.status == GoalStatus::Completed {
                return Err(AgentError::GoalConflict);
            }
            goal.objective = goal_objective(objective)?;
            goal.revision += 1;
            save_goal(document, Some(&goal), timestamp)?;
            Ok(Some(goal))
        }
        GoalCommand::Pause { id, revision } => {
            let mut goal = require_goal(current, id, *revision)?;
            if goal.status != GoalStatus::Active {
                return Err(AgentError::GoalConflict);
            }
            goal.status = GoalStatus::Paused;
            goal.revision += 1;
            save_goal(document, Some(&goal), timestamp)?;
            Ok(Some(goal))
        }
        GoalCommand::Resume { id, revision } => {
            if running {
                return Err(AgentError::GoalConflict);
            }
            let mut goal = require_goal(current, id, *revision)?;
            if goal.status == GoalStatus::Completed || goal.rounds >= goal.max_rounds {
                return Err(AgentError::GoalConflict);
            }
            goal.status = GoalStatus::Active;
            goal.reason = None;
            goal.revision += 1;
            save_goal(document, Some(&goal), timestamp)?;
            Ok(Some(goal))
        }
        GoalCommand::Clear { id, revision } => {
            require_goal(current, id, *revision)?;
            save_goal(document, None, timestamp)?;
            Ok(None)
        }
    }
}

fn require_goal(
    current: Option<GoalState>,
    id: &str,
    revision: u64,
) -> Result<GoalState, AgentError> {
    match current {
        Some(goal) if goal.id == id && goal.revision == revision => Ok(goal),
        _ => Err(AgentError::GoalConflict),
    }
}

pub(crate) fn begin_goal_round(
    document: &mut SessionDocument,
    start: Option<(&str, u64)>,
    first_round: Option<u32>,
    running: bool,
    timestamp: &str,
) -> Result<Option<GoalRoundStart>, AgentError> {
    let Some(goal) = read_goal(document, running) else {
        return Ok(None);
    };
    if let Some((id, revision)) = start
        && (goal.id != id || goal.revision != revision || goal.status != GoalStatus::Active)
    {
        return Err(AgentError::GoalConflict);
    }
    if goal.status != GoalStatus::Active {
        return Ok(None);
    }
    if goal.rounds >= goal.max_rounds {
        let blocked = GoalState {
            status: GoalStatus::Blocked,
            revision: goal.revision + 1,
            reason: Some("目标已达自动执行轮数上限".to_owned()),
            running: false,
            ..goal
        };
        save_goal(document, Some(&blocked), timestamp)?;
        return Ok(None);
    }
    let next = GoalState {
        rounds: goal.rounds + 1,
        revision: goal.revision + 1,
        running,
        ..goal
    };
    let first_round = first_round.unwrap_or(next.rounds);
    save_goal(document, Some(&next), timestamp)?;
    let instructions = format!(
        "Current goal (round {}/{}): {}\nContinue based on the current conversation, workspace state, and completed work. The goal does not expand existing permissions or scope of operations.\nAfter completing and verifying delivery, call updateGoal to mark it completed; if the same blocker prevents progress for three consecutive rounds, mark it blocked and write the reason. Continue while there is work that can be done.\nGoal reference for this round: {{\"id\":\"{}\",\"revision\":{}}}",
        next.rounds, next.max_rounds, next.objective, next.id, next.revision
    );
    Ok(Some(GoalRoundStart {
        id: next.id,
        first_round,
        instructions,
    }))
}

pub(crate) fn finish_goal_run(
    document: &mut SessionDocument,
    goal_id: &str,
    reason: Option<String>,
    timestamp: &str,
) -> Result<(), AgentError> {
    let Some(goal) = read_goal(document, false) else {
        return Ok(());
    };
    if goal.id != goal_id || goal.status != GoalStatus::Active {
        return Ok(());
    }
    let goal = GoalState {
        status: GoalStatus::Paused,
        revision: goal.revision + 1,
        reason,
        running: false,
        ..goal
    };
    save_goal(document, Some(&goal), timestamp)
}

pub(crate) fn update_goal(
    document: &mut SessionDocument,
    id: &str,
    revision: u64,
    status: GoalStatus,
    reason: Option<&str>,
    timestamp: &str,
) -> Result<GoalState, AgentError> {
    let goal = read_goal(document, false).ok_or(AgentError::GoalConflict)?;
    if goal.id != id || goal.revision != revision || goal.status != GoalStatus::Active {
        return Err(AgentError::GoalConflict);
    }
    if status == GoalStatus::Blocked {
        let reason = goal_reason(reason)?.ok_or(AgentError::GoalConflict)?;
        if goal.rounds < 3 {
            return Err(AgentError::GoalConflict);
        }
        let goal = GoalState {
            status,
            revision: goal.revision + 1,
            reason: Some(reason),
            running: false,
            ..goal
        };
        save_goal(document, Some(&goal), timestamp)?;
        return Ok(goal);
    }
    if status == GoalStatus::Completed {
        let goal = GoalState {
            status,
            revision: goal.revision + 1,
            reason: None,
            running: false,
            ..goal
        };
        save_goal(document, Some(&goal), timestamp)?;
        return Ok(goal);
    }
    Err(AgentError::GoalConflict)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> SessionDocument {
        SessionDocument::new(
            "mode-session".to_owned(),
            "2026-01-01T00:00:00.000Z".to_owned(),
            "/tmp/project".to_owned(),
        )
    }

    #[test]
    fn goal_commands_use_revision_and_create_has_no_reference() {
        let mut document = document();
        let created = apply_goal_command(
            &mut document,
            &GoalCommand::Create {
                objective: "ship".to_owned(),
            },
            false,
            "2026-01-01T00:00:01.000Z",
        )
        .unwrap()
        .unwrap();
        assert_eq!(created.revision, 1);
        assert!(
            apply_goal_command(
                &mut document,
                &GoalCommand::Pause {
                    id: created.id.clone(),
                    revision: 99,
                },
                false,
                "2026-01-01T00:00:02.000Z",
            )
            .is_err()
        );
        let paused = apply_goal_command(
            &mut document,
            &GoalCommand::Pause {
                id: created.id.clone(),
                revision: 1,
            },
            false,
            "2026-01-01T00:00:02.000Z",
        )
        .unwrap()
        .unwrap();
        assert_eq!(paused.status, GoalStatus::Paused);
        let resumed = apply_goal_command(
            &mut document,
            &GoalCommand::Resume {
                id: paused.id.clone(),
                revision: paused.revision,
            },
            false,
            "2026-01-01T00:00:03.000Z",
        )
        .unwrap()
        .unwrap();
        assert!(
            apply_goal_command(
                &mut document,
                &GoalCommand::Clear {
                    id: resumed.id,
                    revision: resumed.revision,
                },
                false,
                "2026-01-01T00:00:04.000Z",
            )
            .unwrap()
            .is_none()
        );
        assert_eq!(read_goal(&document, false), None);
    }

    #[test]
    fn goal_round_increments_and_update_goal_completes() {
        let mut document = document();
        let goal = apply_goal_command(
            &mut document,
            &GoalCommand::Create {
                objective: "ship".to_owned(),
            },
            false,
            "2026-01-01T00:00:01.000Z",
        )
        .unwrap()
        .unwrap();
        let round = begin_goal_round(
            &mut document,
            Some((&goal.id, goal.revision)),
            None,
            true,
            "2026-01-01T00:00:02.000Z",
        )
        .unwrap()
        .unwrap();
        assert_eq!(round.first_round, 1);
        let revision = read_goal(&document, true).unwrap().revision;
        let updated = update_goal(
            &mut document,
            &goal.id,
            revision,
            GoalStatus::Completed,
            None,
            "2026-01-01T00:00:03.000Z",
        )
        .unwrap();
        assert_eq!(updated.status, GoalStatus::Completed);
        assert_eq!(updated.rounds, 1);
    }

    #[test]
    fn plan_is_a_branch_boolean() {
        let mut document = document();
        assert!(!read_plan(&document).active);
        save_plan(&mut document, true, "2026-01-01T00:00:01.000Z").unwrap();
        assert!(read_plan(&document).active);
        save_plan(&mut document, false, "2026-01-01T00:00:02.000Z").unwrap();
        assert!(!read_plan(&document).active);
    }
}
