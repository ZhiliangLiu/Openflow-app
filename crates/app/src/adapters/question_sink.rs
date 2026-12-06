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
        _id: ApprovalId,
        _decision: ApprovalDecision,
    ) -> Result<(), AppError> {
        Err(unavailable())
    }
}
