use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use types::CancellationToken;

use crate::*;

const LEGACY_CANVAS_HEADER_BYTES: u64 = 4096;
const MAX_LEGACY_CANVAS_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LEGACY_SCAN_ENTRIES: usize = 4096;
const LEGACY_SCAN_SKIPPED_DIRECTORIES: [&str; 5] =
    ["assets", ".agent", ".git", ".openflow", "node_modules"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LegacyProjectScan {
    pub(crate) canvas_count: usize,
}

pub(crate) async fn scan_legacy_project(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<Option<LegacyProjectScan>, AppError> {
    let mut queue = VecDeque::from([WorkspacePath::parse("")?]);
    let mut scanned = 0usize;
    let mut canvas_count = 0usize;
    while let Some(directory) = queue.pop_front() {
        if cancel.is_cancelled() {
            return Err(app_error("app.cancelled"));
        }
        let entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::NotFound | WorkspaceError::UnsupportedEntry) => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            scanned = scanned.saturating_add(1);
            if scanned > MAX_LEGACY_SCAN_ENTRIES {
                return Ok((canvas_count > 0).then_some(LegacyProjectScan { canvas_count }));
            }
            let path = entry.path();
            match entry.entry_type() {
                EntryType::Directory => {
                    let leaf = path.as_str().rsplit('/').next().unwrap_or_default();
                    if LEGACY_SCAN_SKIPPED_DIRECTORIES
                        .iter()
                        .any(|skipped| leaf.eq_ignore_ascii_case(skipped))
                    {
                        continue;
                    }
                    queue.push_back(path.clone());
                }
                EntryType::File if is_legacy_canvas(workspace, path, cancel).await? => {
                    canvas_count = canvas_count.saturating_add(1);
                }
                EntryType::File => {}
                _ => {}
            }
        }
    }
    if canvas_count == 0 {
        Ok(None)
    } else {
        Ok(Some(LegacyProjectScan { canvas_count }))
    }
}

async fn is_legacy_canvas(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<bool, AppError> {
    if !path.as_str().to_ascii_lowercase().ends_with(".json") {
        return Ok(false);
    }
    let header = workspace
        .read_limited(path, LEGACY_CANVAS_HEADER_BYTES, cancel)
        .await;
    let header = match header {
        Ok(content) => content.into_parts().0,
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(_) => return Ok(false),
    };
    let compact: String = header
        .iter()
        .filter(|byte| !byte.is_ascii_whitespace())
        .map(|byte| char::from(*byte))
        .collect();
    if !compact.contains("\"toonflowCanvas\":true") {
        return Ok(false);
    }
    let content = workspace
        .read_limited(path, MAX_LEGACY_CANVAS_BYTES, cancel)
        .await;
    let content = match content {
        Ok(content) => content.into_parts().0,
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(_) => return Ok(false),
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&content) else {
        return Ok(false);
    };
    Ok(value
        .get("toonflowCanvas")
        .and_then(serde_json::Value::as_bool)
        == Some(true))
}

pub(crate) fn check_project_location(
    shared: &Shared,
    root: &WorkspaceRoot,
) -> Result<(), AppError> {
    let installation = shared.installation.path();
    if root.same_directory(&shared.installation) || is_ancestor_or_equal(root.path(), installation)
    {
        return Err(app_error("app.project_contains_application_directory"));
    }
    if root.path().starts_with(installation) {
        return Err(app_error("app.project_in_installation"));
    }
    let mut protected = vec![
        shared.data_directory.as_path(),
        shared.lock_directory.as_path(),
    ];
    if let Some(startup) = &shared.startup_directory {
        protected.push(startup.as_path());
    }
    if protected
        .into_iter()
        .any(|path| is_ancestor_or_equal(root.path(), path))
    {
        return Err(app_error("app.project_contains_application_directory"));
    }
    Ok(())
}

fn is_ancestor_or_equal(ancestor: &Path, descendant: &Path) -> bool {
    let descendant = canonicalize_deepest(descendant);
    descendant == ancestor || descendant.starts_with(ancestor)
}

fn canonicalize_deepest(path: &Path) -> PathBuf {
    for existing in path.ancestors() {
        if let Ok(canonical) = std::fs::canonicalize(existing) {
            return match path.strip_prefix(existing) {
                Ok(suffix) if !suffix.as_os_str().is_empty() => canonical.join(suffix),
                _ => canonical,
            };
        }
    }
    path.to_path_buf()
}

pub(crate) fn case_insensitive_root(root: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let Some(name) = root.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        let toggled = toggle_case(name);
        if toggled == name {
            return false;
        }
        let variant = root.with_file_name(toggled);
        let (Ok(original), Ok(other)) = (std::fs::metadata(root), std::fs::metadata(variant))
        else {
            return false;
        };
        original.dev() == other.dev() && original.ino() == other.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        true
    }
}

fn toggle_case(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_ascii_lowercase() {
                character.to_ascii_uppercase()
            } else {
                character.to_ascii_lowercase()
            }
        })
        .collect()
}
