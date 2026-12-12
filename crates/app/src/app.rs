mod adapters;
mod agent_queries;
mod asset_library;
mod builtin_assets;
pub mod contracts;
pub mod creative_workflow;
mod credentials;
mod directories;
mod documents;
mod media_generation;
mod operations;
mod personalization;
pub mod playback;
mod pose_studio;

mod platform_entry;
mod plugins_runtime;
mod project;
mod project_checks;
mod project_history;
mod project_library;
mod project_overview;
mod project_transaction;
mod project_trash;
mod provider_settings;
mod runtime;
mod semantic;
mod semantic_canvas;
mod semantic_recipe;
mod semantic_run;
mod startup;
mod tasks;
mod template_catalog;
mod text_search;
mod updates;
mod watcher;

#[cfg(feature = "test-support")]
pub mod test_support;

pub use crate::adapters::plugin_http::PluginHttpCall;
pub use contracts::*;
pub use creative_workflow::{
    AudioFirstPlan, BudgetedMatrixPlan, CascadeRerunDispatch, CreativeWorkflowService,
    MatrixShootDispatchResult, NleExportFormat, ScratchAudioTrack,
};
#[cfg(feature = "test-support")]
pub use pose_studio::PoseExportGate;
pub use pose_studio::{
    LoadedPoseDocument, PoseAdoptionReceipt, PoseAdoptionRequest, PoseDragOutcome,
    PosePreviewOutput,
};
pub use project_history::{
    CheckpointOrigin, HistoryEntry, HistoryPage, HistoryQuery, IDLE_CHECKPOINT_DELAY,
    RepositoryStatus, RestoreAction, RestoreChange, RestoreMedia, RestoreMediaStatus, RestorePlan,
    RestoreScope, RestoreTarget,
};
pub use project_transaction::{
    AgentEditConflict, AgentEditError, AgentTurnKey, ProjectEpoch, ProjectPatch,
    ProjectTransaction, TransactionId, TransactionReceipt,
};
pub use project_trash::{
    MediaTrashCandidate, MediaTrashRequest, TrashEntry, TrashId, TrashMoveReport, TrashPage,
    TrashPurgeApproval, TrashQuery, TrashReason, TrashReport,
};
pub use runtime::AppHandle;
pub use semantic::{ManifestOverview, ProjectLocalState, SemanticRenameRequest, SemanticSnapshot};
pub use semantic_run::{
    PreparedSemanticGeneration, PreparedSemanticRequest, SemanticProviderIdentity,
    SemanticProviderRequest, SemanticRunScope,
};
pub use startup::App;
pub use template_catalog::{TemplateDocument, TemplateEntry, TemplateKind, TemplateScope};

pub(crate) use documents::DocumentSlot;
pub(crate) use logging::LogGuard;
pub(crate) use runtime::{Project, Shared, State, app_error, join_error};
pub(crate) use std::collections::HashMap;
pub(crate) use std::sync::{Arc, Mutex as StateMutex, Weak};
pub(crate) use std::time::Duration;
pub(crate) use tokio::sync::{Mutex, broadcast};
pub(crate) use workspace::{
    ProjectEditLease, ProjectRegistry, Workspace, WorkspaceEntryKey, WorkspaceError, WorkspaceRoot,
};
