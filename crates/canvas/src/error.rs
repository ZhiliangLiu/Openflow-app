use types::{AppError, ErrorCode};

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CanvasError {
    #[error("file is not a canvas")]
    NotCanvas,
    #[error("invalid canvas document")]
    InvalidDocument(&'static str),
    #[error("invalid node id")]
    InvalidNodeId,
    #[error("dangling edge")]
    DanglingEdge,
    #[error("node not found")]
    NodeNotFound,
    #[error("edge not found")]
    EdgeNotFound,
    #[error("ambiguous edge id")]
    AmbiguousEdgeId,
    #[error("node is not movable")]
    NotMovable,
    #[error("missing node dimensions")]
    MissingDimensions,
    #[error("invalid canvas command")]
    InvalidCommand,
    #[error("stale arrangement")]
    StaleArrangement,
    #[error("canvas history conflict")]
    HistoryConflict,
    #[error("canvas source changed")]
    SourceChanged,
    #[error("invalid canvas query")]
    InvalidQuery,
    #[error("invalid query cursor")]
    InvalidQueryCursor,
    #[error("stale query cursor")]
    StaleQueryCursor,
    #[error("query budget exceeded")]
    QueryBudget,
    #[error("canvas JSON error")]
    Json(#[source] serde_json::Error),
    #[error("invalid clipboard data")]
    ClipboardInvalid,
}

impl CanvasError {
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::NotCanvas => ErrorCode::from_static("canvas.not_canvas"),
            Self::InvalidDocument(_) => ErrorCode::from_static("canvas.invalid_document"),
            Self::InvalidNodeId => ErrorCode::from_static("canvas.invalid_node_id"),
            Self::DanglingEdge => ErrorCode::from_static("canvas.dangling_edge"),
            Self::NodeNotFound => ErrorCode::from_static("canvas.node_not_found"),
            Self::EdgeNotFound => ErrorCode::from_static("canvas.edge_not_found"),
            Self::AmbiguousEdgeId => ErrorCode::from_static("canvas.ambiguous_edge_id"),
            Self::NotMovable => ErrorCode::from_static("canvas.not_movable"),
            Self::MissingDimensions => ErrorCode::from_static("canvas.missing_dimensions"),
            Self::InvalidCommand => ErrorCode::from_static("canvas.invalid_command"),
            Self::StaleArrangement => ErrorCode::from_static("canvas.stale_arrangement"),
            Self::HistoryConflict => ErrorCode::from_static("canvas.history_conflict"),
            Self::SourceChanged => ErrorCode::from_static("canvas.source_changed"),
            Self::InvalidQuery => ErrorCode::from_static("canvas.invalid_query"),
            Self::InvalidQueryCursor => ErrorCode::from_static("canvas.invalid_query_cursor"),
            Self::StaleQueryCursor => ErrorCode::from_static("canvas.stale_query_cursor"),
            Self::QueryBudget => ErrorCode::from_static("canvas.query_budget"),
            Self::Json(_) => ErrorCode::from_static("canvas.json"),
            Self::ClipboardInvalid => ErrorCode::from_static("canvas.clipboard_invalid"),
        }
    }
}

impl From<CanvasError> for AppError {
    fn from(error: CanvasError) -> Self {
        let code = error.code();
        AppError::builder(code).source(error).build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn canvas_error_codes_are_stable() {
        let errors = vec![
            CanvasError::NotCanvas,
            CanvasError::InvalidDocument("nodes"),
            CanvasError::InvalidNodeId,
            CanvasError::DanglingEdge,
            CanvasError::NodeNotFound,
            CanvasError::EdgeNotFound,
            CanvasError::AmbiguousEdgeId,
            CanvasError::NotMovable,
            CanvasError::MissingDimensions,
            CanvasError::InvalidCommand,
            CanvasError::StaleArrangement,
            CanvasError::HistoryConflict,
            CanvasError::SourceChanged,
            CanvasError::InvalidQuery,
            CanvasError::InvalidQueryCursor,
            CanvasError::StaleQueryCursor,
            CanvasError::QueryBudget,
            CanvasError::Json(serde_json::from_str::<serde_json::Value>("{").unwrap_err()),
            CanvasError::ClipboardInvalid,
        ];

        for error in errors {
            let code = error.code();
            assert_eq!(
                ErrorCode::parse(code.as_str()).unwrap(),
                code,
                "unstable code {code}"
            );
            let app_error: AppError = error.into();
            assert_eq!(app_error.code(), &code);
            assert!(app_error.source().is_some());
        }
    }
}
