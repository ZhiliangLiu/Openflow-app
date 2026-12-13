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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LegacyProjectScan {
    pub(crate) canvas_count: usize,
    pub(crate) canvas_paths: Vec<String>,
    pub(crate) scan_incomplete: bool,
}

impl LegacyProjectScan {
    pub(crate) fn canvas_paths(&self) -> &[String] {
        &self.canvas_paths
    }

    pub(crate) fn scan_incomplete(&self) -> bool {
        self.scan_incomplete
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LegacyCanvasMarker {
    Toonflow,
    UnversionedOpenflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LegacyCanvasProbe {
    NotCanvas,
    Marker(LegacyCanvasMarker),
    Indeterminate,
}

pub(crate) async fn scan_legacy_project(
    workspace: &Workspace,
    cancel: &CancellationToken,
) -> Result<Option<LegacyProjectScan>, AppError> {
    scan_legacy_project_with_limit(workspace, cancel, MAX_LEGACY_SCAN_ENTRIES).await
}

async fn scan_legacy_project_with_limit(
    workspace: &Workspace,
    cancel: &CancellationToken,
    max_entries: usize,
) -> Result<Option<LegacyProjectScan>, AppError> {
    let mut queue = VecDeque::from([WorkspacePath::parse("")?]);
    let mut scanned = 0usize;
    let mut canvas_paths = Vec::new();
    let mut scan_incomplete = false;
    'scan: while let Some(directory) = queue.pop_front() {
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
            if scanned > max_entries {
                scan_incomplete = true;
                break 'scan;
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
                EntryType::File => match probe_legacy_canvas(workspace, path, cancel).await? {
                    LegacyCanvasProbe::Marker(_) => {
                        canvas_paths.push(path.as_str().to_owned());
                    }
                    LegacyCanvasProbe::Indeterminate => scan_incomplete = true,
                    LegacyCanvasProbe::NotCanvas => {}
                },
                _ => {}
            }
        }
    }
    if canvas_paths.is_empty() && !scan_incomplete {
        return Ok(None);
    }
    Ok(Some(LegacyProjectScan {
        canvas_count: canvas_paths.len(),
        canvas_paths,
        scan_incomplete,
    }))
}

async fn probe_legacy_canvas(
    workspace: &Workspace,
    path: &WorkspacePath,
    cancel: &CancellationToken,
) -> Result<LegacyCanvasProbe, AppError> {
    if !path.as_str().to_ascii_lowercase().ends_with(".json") {
        return Ok(LegacyCanvasProbe::NotCanvas);
    }
    let header = match workspace
        .read_range(path, 0..LEGACY_CANVAS_HEADER_BYTES, cancel)
        .await
    {
        Ok(bytes) => bytes,
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(WorkspaceError::NotFound) => return Ok(LegacyCanvasProbe::NotCanvas),
        Err(_) => return Ok(LegacyCanvasProbe::Indeterminate),
    };
    match serde_json::from_slice::<serde_json::Value>(&header) {
        Ok(serde_json::Value::Object(root)) => {
            return Ok(root_marker(&root)
                .map(LegacyCanvasProbe::Marker)
                .unwrap_or(LegacyCanvasProbe::NotCanvas));
        }
        Ok(_) => return Ok(LegacyCanvasProbe::NotCanvas),
        Err(_) => {}
    }
    if header.len() < LEGACY_CANVAS_HEADER_BYTES as usize {
        return Ok(header_marker(&header)
            .map(LegacyCanvasProbe::Marker)
            .unwrap_or(LegacyCanvasProbe::NotCanvas));
    }
    let content = match workspace
        .read_limited(path, MAX_LEGACY_CANVAS_BYTES, cancel)
        .await
    {
        Ok(content) => content.into_parts().0,
        Err(WorkspaceError::Cancelled) => return Err(app_error("app.cancelled")),
        Err(WorkspaceError::NotFound) => return Ok(LegacyCanvasProbe::NotCanvas),
        Err(_) => return Ok(LegacyCanvasProbe::Indeterminate),
    };
    match serde_json::from_slice::<serde_json::Value>(&content) {
        Ok(serde_json::Value::Object(root)) => Ok(root_marker(&root)
            .map(LegacyCanvasProbe::Marker)
            .unwrap_or(LegacyCanvasProbe::NotCanvas)),
        Ok(_) => Ok(LegacyCanvasProbe::NotCanvas),
        Err(_) => Ok(header_marker(&content)
            .map(LegacyCanvasProbe::Marker)
            .unwrap_or(LegacyCanvasProbe::NotCanvas)),
    }
}

pub(crate) fn is_legacy_canvas_bytes(bytes: &[u8]) -> bool {
    marker_in_bytes(bytes).is_some()
}

fn marker_in_bytes(bytes: &[u8]) -> Option<LegacyCanvasMarker> {
    if let Ok(serde_json::Value::Object(root)) = serde_json::from_slice::<serde_json::Value>(bytes)
    {
        return root_marker(&root);
    }
    header_marker(bytes)
}

fn root_marker(root: &serde_json::Map<String, serde_json::Value>) -> Option<LegacyCanvasMarker> {
    if root.get("toonflowCanvas") == Some(&serde_json::Value::Bool(true)) {
        return Some(LegacyCanvasMarker::Toonflow);
    }
    if root.get("openflowCanvas") == Some(&serde_json::Value::Bool(true)) {
        return match root.get("version") {
            Some(_) => None,
            None => Some(LegacyCanvasMarker::UnversionedOpenflow),
        };
    }
    None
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

pub(crate) fn check_project_deletion_location(root: &WorkspaceRoot) -> Result<(), AppError> {
    let home = crate::directories::DirectoryEnvironment::current().home;
    if home
        .as_deref()
        .is_some_and(|home| home_is_inside_or_equal(root.path(), home))
    {
        return Err(app_error("app.project_is_home_directory"));
    }
    Ok(())
}

fn home_is_inside_or_equal(path: &Path, home: &Path) -> bool {
    let path = canonicalize_deepest(path);
    let home = canonicalize_deepest(home);
    home.starts_with(path)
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

    #[test]
    fn home_directory_and_its_ancestors_are_detected() {
        let root = tempfile::tempdir().expect("root");
        let home = root.path().join("home");
        fs::create_dir_all(home.join("projects/example")).expect("home");
        assert!(home_is_inside_or_equal(root.path(), &home));
        assert!(home_is_inside_or_equal(&home, &home));
        assert!(!home_is_inside_or_equal(
            &home.join("projects/example"),
            &home
        ));
    }

    async fn scan(files: &[(&str, &[u8])]) -> Option<LegacyProjectScan> {
        scan_with_limit(files, MAX_LEGACY_SCAN_ENTRIES).await
    }

    async fn scan_with_limit(
        files: &[(&str, &[u8])],
        max_entries: usize,
    ) -> Option<LegacyProjectScan> {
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
        scan_legacy_project_with_limit(&workspace, &CancellationToken::new(), max_entries)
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

    #[tokio::test]
    async fn detects_an_unversioned_openflow_canvas_with_a_marker_after_long_nodes() {
        let padding = "x".repeat(5000);
        let canvas =
            format!(r#"{{"nodes":[{{"id":"n1","data":"{padding}"}}],"openflowCanvas":true}}"#);
        let marker = canvas.find("\"openflowCanvas\"").expect("marker position");
        assert!(marker >= LEGACY_CANVAS_HEADER_BYTES as usize);
        let files: [(&str, &[u8]); 1] = [("canvases/old.json", canvas.as_bytes())];
        let scan = scan(&files).await.expect("a legacy canvas is detected");
        assert_eq!(scan.canvas_count, 1);
        assert_eq!(scan.canvas_paths, vec!["canvases/old.json".to_owned()]);
    }

    #[tokio::test]
    async fn an_entry_limit_hit_is_incomplete_instead_of_unsupported() {
        let files: [(&str, &[u8]); 3] = [
            ("a.json", br#"{"value":true}"#),
            ("b.json", br#"{"value":true}"#),
            ("z/Canvas.json", br#"{"toonflowCanvas":true,"nodes":[]}"#),
        ];
        let scan = scan_with_limit(&files, 2)
            .await
            .expect("an incomplete scan is still a possible legacy project");
        assert_eq!(scan.canvas_count, 0);
        assert!(scan.scan_incomplete);
        assert!(scan.canvas_paths.is_empty());
    }
}
