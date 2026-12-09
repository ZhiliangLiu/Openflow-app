use crate::shell::root::{Route, SettingsSection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotOverlay {
    NewProject,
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
    WorkspaceFileTreeContextMenu,
    WorkspaceTabContextMenu,
    ProjectsRename,
}

impl SnapshotOverlay {
    pub const ALL: [SnapshotOverlay; 18] = [
        SnapshotOverlay::CanvasContextMenu,
        SnapshotOverlay::CanvasNodeContextMenu,
        SnapshotOverlay::CanvasAddNodeMenu,
        SnapshotOverlay::WorkspaceFileTreeContextMenu,
        SnapshotOverlay::WorkspaceTabContextMenu,
        SnapshotOverlay::WorkspaceFileRename,
        SnapshotOverlay::WorkspaceFileDeleteConfirm,
        SnapshotOverlay::HoverPrimaryButton,
        SnapshotOverlay::NewProject,
        SnapshotOverlay::CommandPalette,
        SnapshotOverlay::QuickOpen,
        SnapshotOverlay::SettingsAddConnector,
        SnapshotOverlay::SettingsTextProviderEditor,
        SnapshotOverlay::SettingsTextModelEditor,
        SnapshotOverlay::SettingsMediaConfigure,
        SnapshotOverlay::SettingsMediaCostReminder,
        SnapshotOverlay::SettingsLogsExport,
        SnapshotOverlay::ProjectsRename,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            SnapshotOverlay::NewProject => "new-project",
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
            SnapshotOverlay::WorkspaceFileTreeContextMenu => "workspace-file-tree-context-menu",
            SnapshotOverlay::WorkspaceTabContextMenu => "workspace-tab-context-menu",
            SnapshotOverlay::ProjectsRename => "projects-rename",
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
            SnapshotOverlay::NewProject | SnapshotOverlay::CommandPalette => Route::Home,
            SnapshotOverlay::HoverPrimaryButton => Route::Welcome,
            SnapshotOverlay::ProjectsRename => Route::Projects,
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
            SnapshotOverlay::QuickOpen
            | SnapshotOverlay::CanvasContextMenu
            | SnapshotOverlay::CanvasNodeContextMenu
            | SnapshotOverlay::CanvasAddNodeMenu
            | SnapshotOverlay::WorkspaceFileRename
            | SnapshotOverlay::WorkspaceFileDeleteConfirm
            | SnapshotOverlay::WorkspaceFileTreeContextMenu
            | SnapshotOverlay::WorkspaceTabContextMenu => Route::Workspace,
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
