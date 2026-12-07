use crate::*;

impl AppHandle {
    pub fn answer_question(
        &self,
        _id: QuestionId,
        _answer: QuestionAnswer,
    ) -> Result<(), AppError> {
        Err(unavailable())
    }

    pub fn answer_approval(
        &self,
        id: ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<(), AppError> {
        self.answer_connector_approval_sync(id, decision)
    }
}
