use std::path::{Path, PathBuf};

use crate::*;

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
