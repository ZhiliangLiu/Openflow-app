use crate::code::StageCode;
use crate::error::AppError;
use crate::id::TaskId;

#[derive(Clone, Debug, PartialEq)]
pub struct TaskProgress {
    task_id: TaskId,
    stage: Option<StageCode>,
    completed: Option<u64>,
    total: Option<u64>,
    fraction: Option<f64>,
}

impl TaskProgress {
    pub fn new(task_id: TaskId) -> Self {
        Self {
            task_id,
            stage: None,
            completed: None,
            total: None,
            fraction: None,
        }
    }

    pub fn with_stage(mut self, stage: StageCode) -> Self {
        self.stage = Some(stage);
        self
    }

    pub fn with_completed(mut self, completed: u64) -> Self {
        self.completed = Some(completed);
        self
    }

    pub fn with_total(mut self, total: u64) -> Self {
        self.total = if total == 0 { None } else { Some(total) };
        self
    }

    pub fn with_fraction(mut self, fraction: f64) -> Self {
        self.fraction = if fraction.is_finite() && (0.0..=1.0).contains(&fraction) {
            Some(fraction + 0.0)
        } else {
            None
        };
        self
    }

    pub fn task_id(&self) -> &TaskId {
        &self.task_id
    }

    pub fn stage(&self) -> Option<&StageCode> {
        self.stage.as_ref()
    }

    pub fn completed(&self) -> Option<u64> {
        self.completed
    }

    pub fn total(&self) -> Option<u64> {
        self.total
    }

    pub fn fraction(&self) -> Option<f64> {
        if let Some(fraction) = self.fraction {
            return Some(fraction);
        }
        match (self.completed, self.total) {
            (Some(completed), Some(total)) => Some((completed as f64 / total as f64).min(1.0)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TaskEvent<Output> {
    Started {
        task_id: TaskId,
    },
    Progress(TaskProgress),
    Succeeded {
        task_id: TaskId,
        output: Output,
    },
    Failed {
        task_id: TaskId,
        error: AppError,
    },
    ResultUnknown {
        task_id: TaskId,
        error: AppError,
    },
    Cancelled {
        task_id: TaskId,
    },
    Interrupted {
        task_id: TaskId,
        resumable: bool,
        error: Option<AppError>,
    },
}

impl<Output> TaskEvent<Output> {
    pub fn task_id(&self) -> &TaskId {
        match self {
            Self::Started { task_id } => task_id,
            Self::Progress(progress) => progress.task_id(),
            Self::Succeeded { task_id, .. } => task_id,
            Self::Failed { task_id, .. } => task_id,
            Self::ResultUnknown { task_id, .. } => task_id,
            Self::Cancelled { task_id } => task_id,
            Self::Interrupted { task_id, .. } => task_id,
        }
    }

    pub fn is_terminal(&self) -> bool {
        match self {
            Self::Started { .. } | Self::Progress(_) => false,
            Self::Succeeded { .. }
            | Self::Failed { .. }
            | Self::ResultUnknown { .. }
            | Self::Cancelled { .. }
            | Self::Interrupted { .. } => true,
        }
    }

    pub fn map_output<Mapped>(self, map: impl FnOnce(Output) -> Mapped) -> TaskEvent<Mapped> {
        match self {
            Self::Started { task_id } => TaskEvent::Started { task_id },
            Self::Progress(progress) => TaskEvent::Progress(progress),
            Self::Succeeded { task_id, output } => TaskEvent::Succeeded {
                task_id,
                output: map(output),
            },
            Self::Failed { task_id, error } => TaskEvent::Failed { task_id, error },
            Self::ResultUnknown { task_id, error } => TaskEvent::ResultUnknown { task_id, error },
            Self::Cancelled { task_id } => TaskEvent::Cancelled { task_id },
            Self::Interrupted {
                task_id,
                resumable,
                error,
            } => TaskEvent::Interrupted {
                task_id,
                resumable,
                error,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code::ErrorCode;

    #[test]
    fn progress_starts_unknown() {
        let task_id = TaskId::new();
        let progress = TaskProgress::new(task_id.clone());
        assert_eq!(progress.task_id(), &task_id);
        assert!(progress.stage().is_none());
        assert_eq!(progress.completed(), None);
        assert_eq!(progress.total(), None);
        assert_eq!(progress.fraction(), None);
    }

    #[test]
    fn progress_keeps_stage() {
        let progress =
            TaskProgress::new(TaskId::new()).with_stage(StageCode::from_static("types.progress"));
        assert_eq!(
            progress.stage().map(StageCode::as_str),
            Some("types.progress")
        );
    }

    #[test]
    fn progress_accepts_bounds_and_normalizes_negative_zero() {
        let task_id = TaskId::new();
        let zero = TaskProgress::new(task_id.clone()).with_fraction(0.0);
        assert_eq!(zero.fraction(), Some(0.0));
        let one = TaskProgress::new(task_id.clone()).with_fraction(1.0);
        assert_eq!(one.fraction(), Some(1.0));
        let negative_zero = TaskProgress::new(task_id).with_fraction(-0.0);
        assert_eq!(negative_zero.fraction(), Some(0.0));
        assert!(negative_zero.fraction().unwrap().is_sign_positive());
    }

    #[test]
    fn progress_drops_invalid_fractions() {
        let task_id = TaskId::new();
        for fraction in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 1.1] {
            let progress = TaskProgress::new(task_id.clone()).with_fraction(fraction);
            assert_eq!(progress.fraction(), None);
        }
        let progress = TaskProgress::new(task_id)
            .with_fraction(0.5)
            .with_fraction(f64::NAN);
        assert_eq!(progress.fraction(), None);
    }

    #[test]
    fn progress_derives_fraction_from_counts() {
        let task_id = TaskId::new();
        let quarter = TaskProgress::new(task_id.clone())
            .with_completed(25)
            .with_total(100);
        assert_eq!(quarter.fraction(), Some(0.25));

        let zero_total = TaskProgress::new(task_id.clone())
            .with_completed(25)
            .with_total(0);
        assert_eq!(zero_total.total(), None);
        assert_eq!(zero_total.fraction(), None);

        let over_total = TaskProgress::new(task_id.clone())
            .with_completed(150)
            .with_total(100);
        assert_eq!(over_total.fraction(), Some(1.0));
        assert_eq!(over_total.completed(), Some(150));

        let explicit = TaskProgress::new(task_id)
            .with_completed(25)
            .with_total(100)
            .with_fraction(0.9);
        assert_eq!(explicit.fraction(), Some(0.9));
    }

    #[test]
    fn task_event_reports_identity_and_terminal_state() {
        let task_id = TaskId::new();
        let progress = TaskProgress::new(task_id.clone());
        let error = || AppError::new(ErrorCode::from_static("types.test"));
        let events = vec![
            (
                TaskEvent::Started {
                    task_id: task_id.clone(),
                },
                false,
            ),
            (TaskEvent::Progress(progress), false),
            (
                TaskEvent::Succeeded {
                    task_id: task_id.clone(),
                    output: 1_u8,
                },
                true,
            ),
            (
                TaskEvent::Failed {
                    task_id: task_id.clone(),
                    error: error(),
                },
                true,
            ),
            (
                TaskEvent::ResultUnknown {
                    task_id: task_id.clone(),
                    error: error(),
                },
                true,
            ),
            (
                TaskEvent::Cancelled {
                    task_id: task_id.clone(),
                },
                true,
            ),
            (
                TaskEvent::Interrupted {
                    task_id: task_id.clone(),
                    resumable: true,
                    error: None,
                },
                true,
            ),
        ];
        for (event, terminal) in events {
            assert_eq!(event.task_id(), &task_id);
            assert_eq!(event.is_terminal(), terminal);
        }
    }

    #[test]
    fn map_output_changes_only_success() {
        let task_id = TaskId::new();

        let succeeded = TaskEvent::Succeeded {
            task_id: task_id.clone(),
            output: 2_u8,
        };
        match succeeded.map_output(|output| format!("{output}0")) {
            TaskEvent::Succeeded {
                task_id: mapped_id,
                output,
            } => {
                assert_eq!(mapped_id, task_id);
                assert_eq!(output, "20");
            }
            _ => panic!("success changed variant"),
        }

        let progress = TaskProgress::new(task_id.clone())
            .with_completed(1)
            .with_total(2);
        let progress_event: TaskEvent<u8> = TaskEvent::Progress(progress.clone());
        match progress_event.map_output(|_| unreachable!()) {
            TaskEvent::Progress(mapped) => assert_eq!(mapped, progress),
            _ => panic!("progress changed variant"),
        }

        let started: TaskEvent<u8> = TaskEvent::Started {
            task_id: task_id.clone(),
        };
        match started.map_output(|_| unreachable!()) {
            TaskEvent::Started { task_id: mapped_id } => assert_eq!(mapped_id, task_id),
            _ => panic!("started changed variant"),
        }

        let error = AppError::new(ErrorCode::from_static("types.test"));
        let error_id = error.id().clone();
        let failed: TaskEvent<u8> = TaskEvent::Failed {
            task_id: task_id.clone(),
            error,
        };
        match failed.map_output(|_| unreachable!()) {
            TaskEvent::Failed {
                task_id: mapped_id,
                error,
            } => {
                assert_eq!(mapped_id, task_id);
                assert_eq!(error.id(), &error_id);
            }
            _ => panic!("failed changed variant"),
        }

        let error = AppError::new(ErrorCode::from_static("types.test"));
        let error_id = error.id().clone();
        let result_unknown: TaskEvent<u8> = TaskEvent::ResultUnknown {
            task_id: task_id.clone(),
            error,
        };
        match result_unknown.map_output(|_| unreachable!()) {
            TaskEvent::ResultUnknown {
                task_id: mapped_id,
                error,
            } => {
                assert_eq!(mapped_id, task_id);
                assert_eq!(error.id(), &error_id);
            }
            _ => panic!("result unknown changed variant"),
        }

        let cancelled: TaskEvent<u8> = TaskEvent::Cancelled {
            task_id: task_id.clone(),
        };
        match cancelled.map_output(|_| unreachable!()) {
            TaskEvent::Cancelled { task_id: mapped_id } => assert_eq!(mapped_id, task_id),
            _ => panic!("cancelled changed variant"),
        }

        let interrupted: TaskEvent<u8> = TaskEvent::Interrupted {
            task_id: task_id.clone(),
            resumable: true,
            error: None,
        };
        match interrupted.map_output(|_| unreachable!()) {
            TaskEvent::Interrupted {
                task_id: mapped_id,
                resumable,
                error,
            } => {
                assert_eq!(mapped_id, task_id);
                assert!(resumable);
                assert!(error.is_none());
            }
            _ => panic!("interrupted changed variant"),
        }
    }

    #[test]
    fn interrupted_carries_resumability_and_reason() {
        let task_id = TaskId::new();
        let resumable = TaskEvent::<u8>::Interrupted {
            task_id: task_id.clone(),
            resumable: true,
            error: None,
        };
        assert_eq!(resumable.task_id(), &task_id);
        assert!(resumable.is_terminal());
        match resumable.map_output(|_| unreachable!()) {
            TaskEvent::Interrupted {
                task_id: mapped_id,
                resumable,
                error,
            } => {
                assert_eq!(mapped_id, task_id);
                assert!(resumable);
                assert!(error.is_none());
            }
            _ => panic!("interrupted changed variant"),
        }

        let error = AppError::new(ErrorCode::from_static("types.test"));
        let error_id = error.id().clone();
        let blocked = TaskEvent::<u8>::Interrupted {
            task_id: task_id.clone(),
            resumable: false,
            error: Some(error),
        };
        assert_eq!(blocked.task_id(), &task_id);
        assert!(blocked.is_terminal());
        match blocked.map_output(|_| unreachable!()) {
            TaskEvent::Interrupted {
                task_id: mapped_id,
                resumable,
                error,
            } => {
                assert_eq!(mapped_id, task_id);
                assert!(!resumable);
                assert_eq!(error.map(|error| error.id().clone()), Some(error_id));
            }
            _ => panic!("interrupted changed variant"),
        }
    }
}
