use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use types::CancellationToken;

use crate::*;

const LEGACY_CANVAS_HEADER_BYTES: u64 = 4096;
const MAX_LEGACY_CANVAS_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LEGACY_SCAN_ENTRIES: usize = 4096;
const LEGACY_SCAN_SKIPPED_DIRECTORIES: [&str; 5] =
    ["assets", ".agent", ".git", ".openflow", "node_modules"];
const TOONFLOW_CANVAS_MARKER: &str = "\"toonflowCanvas\"";
const OPENFLOW_CANVAS_MARKER: &str = "\"openflowCanvas\"";
const CANVAS_VERSION_KEY: &str = "\"version\"";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LegacyProjectScan {
    pub(crate) canvas_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LegacyCanvasMarker {
    Toonflow,
    UnversionedOpenflow,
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
    Ok(legacy_canvas_marker(workspace, path, cancel)
        .await?
        .is_some())
}

pub(crate) async fn legacy_canvas_marker(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<Option<LegacyCanvasMarker>, AppError> {
    if !path.as_str().to_ascii_lowercase().ends_with(".json") {
        return Ok(None);
    }
    let header = workspace
        .read_limited(path, LEGACY_CANVAS_HEADER_BYTES, cancel)
        .await;
    let header = match header {
        Ok(content) => content.into_parts().0,
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(_) => return Ok(None),
    };
    let Some(header_marker) = marker_in_bytes(&header) else {
        return Ok(None);
    };
    let content = workspace
        .read_limited(path, MAX_LEGACY_CANVAS_BYTES, cancel)
        .await;
    let marker = match content {
        Ok(content) => marker_in_bytes(&content.into_parts().0),
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(WorkspaceError::FileTooLarge) => Some(header_marker),
        Err(_) => Some(header_marker),
    };
    Ok(marker)
}

pub(crate) fn is_legacy_canvas_bytes(bytes: &[u8]) -> bool {
    marker_in_bytes(bytes).is_some()
}

fn marker_in_bytes(bytes: &[u8]) -> Option<LegacyCanvasMarker> {
    if let Ok(serde_json::Value::Object(root)) = serde_json::from_slice::<serde_json::Value>(bytes)
    {
        if root.get("toonflowCanvas") == Some(&serde_json::Value::Bool(true)) {
            return Some(LegacyCanvasMarker::Toonflow);
        }
        if root.get("openflowCanvas") == Some(&serde_json::Value::Bool(true)) {
            return match root.get("version") {
                Some(_) => None,
                None => Some(LegacyCanvasMarker::UnversionedOpenflow),
            };
        }
        return None;
    }
    header_marker(bytes)
}

fn header_marker(bytes: &[u8]) -> Option<LegacyCanvasMarker> {
    let compact: String = bytes
        .iter()
        .filter(|byte| !byte.is_ascii_whitespace())
        .map(|byte| char::from(*byte))
        .collect();
    if marker_is_true(&compact, TOONFLOW_CANVAS_MARKER) {
        return Some(LegacyCanvasMarker::Toonflow);
    }
    let start = compact.find(OPENFLOW_CANVAS_MARKER)?;
    if !marker_is_true(&compact, OPENFLOW_CANVAS_MARKER) {
        return None;
    }
    let root_prefix = compact.get(start..).unwrap_or_default();
    let root_prefix = root_prefix
        .get(..root_prefix.len().min(200))
        .unwrap_or_default();
    if root_prefix.contains(CANVAS_VERSION_KEY) {
        return None;
    }
    Some(LegacyCanvasMarker::UnversionedOpenflow)
}

fn marker_is_true(compact: &str, marker: &str) -> bool {
    let Some(start) = compact.find(marker) else {
        return false;
    };
    let Some(colon) = compact.get(start + marker.len()..) else {
        return false;
    };
    let value = colon.strip_prefix(':').unwrap_or_default();
    value.starts_with("true")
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

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    async fn scan(files: &[(&str, &[u8])]) -> Option<LegacyProjectScan> {
        let directory = tempfile::tempdir().expect("directory");
        for (name, bytes) in files {
            let path = directory.path().join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("fixture directory");
            }
            fs::write(path, bytes).expect("fixture");
        }
        let root = WorkspaceRoot::open(directory.path())
            .await
            .expect("workspace root");
        let workspace = Workspace::new(root);
        scan_legacy_project(&workspace, &CancellationToken::new())
            .await
            .expect("scan")
    }

    #[tokio::test]
    async fn detects_both_legacy_canvas_markers() {
        let toonflow = scan(&[(
            "canvases/a.json",
            br#"{"toonflowCanvas":true,"nodes":[],"edges":[]}"#,
        )])
        .await;
        assert_eq!(toonflow.map(|scan| scan.canvas_count), Some(1));
        let openflow = scan(&[(
            "Canvas.json",
            br#"{"openflowCanvas":true,"nodes":[],"edges":[],"viewport":{"x":0,"y":0,"zoom":1}}"#,
        )])
        .await;
        assert_eq!(openflow.map(|scan| scan.canvas_count), Some(1));
    }

    #[tokio::test]
    async fn ignores_version_two_canvases_and_arbitrary_json() {
        let files: [(&str, &[u8]); 3] = [
            (
                "canvases/main.json",
                br#"{"openflowCanvas":true,"version":2,"id":"main","name":"Main","nodes":[]}"#,
            ),
            ("data.json", br#"{"version":2,"value":true}"#),
            ("broken.json", b"not json"),
        ];
        assert!(scan(&files).await.is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn symlinked_canvas_directories_outside_the_root_are_not_scanned() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().expect("directory");
        let outside = tempfile::tempdir().expect("outside");
        fs::write(
            outside.path().join("old.json"),
            br#"{"toonflowCanvas":true,"nodes":[],"edges":[]}"#,
        )
        .expect("outside canvas");
        symlink(outside.path(), directory.path().join("canvases")).expect("symlink");
        let root = WorkspaceRoot::open(directory.path())
            .await
            .expect("workspace root");
        let workspace = Workspace::new(root);
        let scan = scan_legacy_project(&workspace, &CancellationToken::new())
            .await
            .expect("scan");
        assert!(scan.is_none());
    }

    #[tokio::test]
    async fn detects_a_malformed_legacy_canvas_by_its_header() {
        let files: [(&str, &[u8]); 1] =
            [("canvases/old.json", br#"{"toonflowCanvas":true,"nodes":["#)];
        assert_eq!(scan(&files).await.map(|scan| scan.canvas_count), Some(1));
    }
}
