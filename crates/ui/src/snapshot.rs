use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::SystemTime;

use chrono::{DateTime, Local, TimeZone};

use crate::shell::root::{Route, SettingsSection};

static SNAPSHOT_NOW: AtomicI64 = AtomicI64::new(i64::MIN);
static SNAPSHOT_STORAGE_PATH: OnceLock<String> = OnceLock::new();

pub fn snapshot_pin_clock() {
    if let Some(datetime) = Local.with_ymd_and_hms(2026, 1, 15, 10, 0, 0).single() {
        SNAPSHOT_NOW.store(datetime.timestamp(), Ordering::Relaxed);
    }
}

pub fn snapshot_pin_storage_path(path: impl Into<String>) {
    if SNAPSHOT_STORAGE_PATH.set(path.into()).is_err() {
        logging::warn!("snapshot storage path already pinned");
    }
}

pub fn snapshot_now_millis() -> u64 {
    u64::try_from(snapshot_local_now().timestamp_millis()).unwrap_or_default()
}

pub(crate) fn snapshot_local_now() -> DateTime<Local> {
    let pinned = SNAPSHOT_NOW.load(Ordering::Relaxed);
    if pinned != i64::MIN
        && let Some(datetime) = DateTime::from_timestamp(pinned, 0)
    {
        return datetime.with_timezone(&Local);
    }
    Local::now()
}

pub(crate) fn snapshot_storage_display(path: &Path) -> String {
    SNAPSHOT_STORAGE_PATH
        .get()
        .cloned()
        .unwrap_or_else(|| path.display().to_string())
}

pub(crate) fn snapshot_log_time(time: SystemTime) -> String {
    if SNAPSHOT_NOW.load(Ordering::Relaxed) != i64::MIN {
        return snapshot_local_now().format("%Y-%m-%d %H:%M:%S").to_string();
    }
    DateTime::<Local>::from(time)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotFixture {
    AssistantPanel,
    AssistantHistory,
    AssistantReferences,
    AssistantThinkingTools,
    AssistantApprovalQuestion,
    AssistantPatchApproval,
    AssistantStructuredQuestion,
    AssistantPluginCommands,
    AssistantPluginProcessing,
    AssistantPluginTranscript,
    TemplatesPreview,
    WorkspaceSplitView,
    WorkspaceSearch,
    WorkspaceLeftAssets,
    DocumentSourceMode,
    DocumentPreviewMode,
    SkillsTab,
    AssembleFilm,
}

impl SnapshotFixture {
    pub fn slug(self) -> &'static str {
        match self {
            SnapshotFixture::AssistantPanel => "assistant-panel",
            SnapshotFixture::AssistantHistory => "assistant-history",
            SnapshotFixture::AssistantReferences => "assistant-references",
            SnapshotFixture::AssistantThinkingTools => "assistant-thinking-tools",
            SnapshotFixture::AssistantApprovalQuestion => "assistant-approval-question",
            SnapshotFixture::AssistantPatchApproval => "assistant-patch-approval",
            SnapshotFixture::AssistantStructuredQuestion => "assistant-structured-question",
            SnapshotFixture::AssistantPluginCommands => "assistant-plugin-commands",
            SnapshotFixture::AssistantPluginProcessing => "assistant-plugin-processing",
            SnapshotFixture::AssistantPluginTranscript => "assistant-plugin-transcript",
            SnapshotFixture::TemplatesPreview => "templates-tab-preview",
            SnapshotFixture::WorkspaceSplitView => "workspace-split-view",
            SnapshotFixture::WorkspaceSearch => "workspace-search",
            SnapshotFixture::WorkspaceLeftAssets => "workspace-left-assets",
            SnapshotFixture::DocumentSourceMode => "document-source-mode",
            SnapshotFixture::DocumentPreviewMode => "document-preview-mode",
            SnapshotFixture::SkillsTab => "skills-tab",
            SnapshotFixture::AssembleFilm => "assemble-film",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotOverlay {
    NewProject,
    NewProjectModels,
    CommandPalette,
    QuickOpen,
    CanvasContextMenu,
    CanvasNodeContextMenu,
    CanvasAddNodeMenu,
    HoverPrimaryButton,
    SettingsAddConnector,
    SettingsTextProviderEditor,
    SettingsTextModelEditor,
    SettingsMediaConfigure,
    SettingsMediaCostReminder,
    SettingsLogsExport,
    WorkspaceFileRename,
    WorkspaceFileDeleteConfirm,
    WorkspaceFilesDeleteConfirm,
    WorkspaceFileTreeContextMenu,
    WorkspaceTabContextMenu,
    ProjectsRename,
    ProjectsDelete,
    LegacyMigration,
    LegacyMigrationResult,
    MediaPreview,
    MediaViewer,
    MediaViewerCompare,
    TaskCenter,
    WorkspaceVersionHistory,
    WorkspaceTrash,
    PluginPermission,
    PluginUninstall,
    PluginDeleteData,
    PluginActionPermission,
    CanvasPluginNodeMenu,
    AssistantPluginToolApproval,
}

impl SnapshotOverlay {
    pub const ALL: [SnapshotOverlay; 35] = [
        SnapshotOverlay::CanvasContextMenu,
        SnapshotOverlay::CanvasNodeContextMenu,
        SnapshotOverlay::CanvasAddNodeMenu,
        SnapshotOverlay::WorkspaceFileTreeContextMenu,
        SnapshotOverlay::WorkspaceTabContextMenu,
        SnapshotOverlay::WorkspaceFileRename,
        SnapshotOverlay::WorkspaceFileDeleteConfirm,
        SnapshotOverlay::WorkspaceFilesDeleteConfirm,
        SnapshotOverlay::HoverPrimaryButton,
        SnapshotOverlay::NewProject,
        SnapshotOverlay::NewProjectModels,
        SnapshotOverlay::CommandPalette,
        SnapshotOverlay::QuickOpen,
        SnapshotOverlay::SettingsAddConnector,
        SnapshotOverlay::SettingsTextProviderEditor,
        SnapshotOverlay::SettingsTextModelEditor,
        SnapshotOverlay::SettingsMediaConfigure,
        SnapshotOverlay::SettingsMediaCostReminder,
        SnapshotOverlay::SettingsLogsExport,
        SnapshotOverlay::ProjectsRename,
        SnapshotOverlay::ProjectsDelete,
        SnapshotOverlay::LegacyMigration,
        SnapshotOverlay::LegacyMigrationResult,
        SnapshotOverlay::MediaPreview,
        SnapshotOverlay::MediaViewer,
        SnapshotOverlay::MediaViewerCompare,
        SnapshotOverlay::TaskCenter,
        SnapshotOverlay::WorkspaceVersionHistory,
        SnapshotOverlay::WorkspaceTrash,
        SnapshotOverlay::PluginPermission,
        SnapshotOverlay::PluginUninstall,
        SnapshotOverlay::PluginDeleteData,
        SnapshotOverlay::PluginActionPermission,
        SnapshotOverlay::CanvasPluginNodeMenu,
        SnapshotOverlay::AssistantPluginToolApproval,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            SnapshotOverlay::NewProject => "new-project",
            SnapshotOverlay::NewProjectModels => "new-project-models",
            SnapshotOverlay::CommandPalette => "command-palette",
            SnapshotOverlay::QuickOpen => "quick-open",
            SnapshotOverlay::CanvasContextMenu => "canvas-context-menu",
            SnapshotOverlay::CanvasNodeContextMenu => "canvas-node-context-menu",
            SnapshotOverlay::CanvasAddNodeMenu => "canvas-add-node-menu",
            SnapshotOverlay::HoverPrimaryButton => "hover-primary-button",
            SnapshotOverlay::SettingsAddConnector => "settings-add-connector",
            SnapshotOverlay::SettingsTextProviderEditor => "settings-text-provider-editor",
            SnapshotOverlay::SettingsTextModelEditor => "settings-text-model-editor",
            SnapshotOverlay::SettingsMediaConfigure => "settings-media-configure",
            SnapshotOverlay::SettingsMediaCostReminder => "settings-media-cost-reminder",
            SnapshotOverlay::SettingsLogsExport => "settings-logs-export",
            SnapshotOverlay::WorkspaceFileRename => "workspace-file-rename",
            SnapshotOverlay::WorkspaceFileDeleteConfirm => "workspace-file-delete-confirm",
            SnapshotOverlay::WorkspaceFilesDeleteConfirm => "workspace-files-delete-confirm",
            SnapshotOverlay::WorkspaceFileTreeContextMenu => "workspace-file-tree-context-menu",
            SnapshotOverlay::WorkspaceTabContextMenu => "workspace-tab-context-menu",
            SnapshotOverlay::ProjectsRename => "projects-rename",
            SnapshotOverlay::ProjectsDelete => "projects-delete",
            SnapshotOverlay::LegacyMigration => "legacy-migration",
            SnapshotOverlay::LegacyMigrationResult => "legacy-migration-result",
            SnapshotOverlay::MediaPreview => "media-preview",
            SnapshotOverlay::MediaViewer => "media-viewer",
            SnapshotOverlay::MediaViewerCompare => "media-viewer-compare",
            SnapshotOverlay::TaskCenter => "task-center",
            SnapshotOverlay::WorkspaceVersionHistory => "workspace-version-history",
            SnapshotOverlay::WorkspaceTrash => "workspace-trash",
            SnapshotOverlay::PluginPermission => "plugin-permission",
            SnapshotOverlay::PluginUninstall => "plugin-uninstall",
            SnapshotOverlay::PluginDeleteData => "plugin-delete-data",
            SnapshotOverlay::PluginActionPermission => "plugin-action-permission",
            SnapshotOverlay::CanvasPluginNodeMenu => "canvas-plugin-node-menu",
            SnapshotOverlay::AssistantPluginToolApproval => "assistant-plugin-tool-approval",
        }
    }

    pub fn from_slug(slug: &str) -> Result<SnapshotOverlay, String> {
        let normalized = slug.trim().to_ascii_lowercase().replace(['_', ' '], "-");
        SnapshotOverlay::ALL
            .into_iter()
            .find(|overlay| overlay.slug() == normalized)
            .ok_or_else(|| format!("unknown overlay: {slug}"))
    }

    pub fn route(self) -> Route {
        match self {
            SnapshotOverlay::NewProject
            | SnapshotOverlay::NewProjectModels
            | SnapshotOverlay::CommandPalette => Route::Home,
            SnapshotOverlay::HoverPrimaryButton => Route::Welcome,
            SnapshotOverlay::ProjectsRename | SnapshotOverlay::ProjectsDelete => Route::Projects,
            SnapshotOverlay::LegacyMigration | SnapshotOverlay::LegacyMigrationResult => {
                Route::Home
            }
            SnapshotOverlay::SettingsAddConnector => Route::Settings(SettingsSection::Connectors),
            SnapshotOverlay::SettingsTextProviderEditor
            | SnapshotOverlay::SettingsTextModelEditor => {
                Route::Settings(SettingsSection::TextModels)
            }
            SnapshotOverlay::SettingsMediaConfigure
            | SnapshotOverlay::SettingsMediaCostReminder => {
                Route::Settings(SettingsSection::MediaModels)
            }
            SnapshotOverlay::SettingsLogsExport => Route::Settings(SettingsSection::Logs),
            SnapshotOverlay::PluginPermission
            | SnapshotOverlay::PluginUninstall
            | SnapshotOverlay::PluginDeleteData => Route::Plugins,
            SnapshotOverlay::QuickOpen
            | SnapshotOverlay::CanvasContextMenu
            | SnapshotOverlay::CanvasNodeContextMenu
            | SnapshotOverlay::CanvasAddNodeMenu
            | SnapshotOverlay::WorkspaceFileRename
            | SnapshotOverlay::WorkspaceFileDeleteConfirm
            | SnapshotOverlay::WorkspaceFilesDeleteConfirm
            | SnapshotOverlay::WorkspaceFileTreeContextMenu
            | SnapshotOverlay::WorkspaceTabContextMenu
            | SnapshotOverlay::MediaPreview
            | SnapshotOverlay::MediaViewer
            | SnapshotOverlay::MediaViewerCompare
            | SnapshotOverlay::TaskCenter
            | SnapshotOverlay::WorkspaceVersionHistory
            | SnapshotOverlay::WorkspaceTrash
            | SnapshotOverlay::PluginActionPermission
            | SnapshotOverlay::CanvasPluginNodeMenu
            | SnapshotOverlay::AssistantPluginToolApproval => Route::Workspace,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SnapshotOverlay;

    #[test]
    fn overlay_slugs_are_unique_kebab_case_and_round_trip() {
        let mut slugs = Vec::with_capacity(SnapshotOverlay::ALL.len());
        for overlay in SnapshotOverlay::ALL {
            let slug = overlay.slug();
            assert!(
                slug.chars()
                    .all(|character| character.is_ascii_lowercase() || character == '-')
            );
            assert_eq!(SnapshotOverlay::from_slug(slug), Ok(overlay));
            slugs.push(slug);
        }
        let count = slugs.len();
        slugs.sort_unstable();
        slugs.dedup();
        assert_eq!(slugs.len(), count);
    }
}
