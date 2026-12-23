use std::path::{Path, PathBuf};

use crate::codex::{
    SEATBELT_BASE_POLICY as BASE_POLICY, SEATBELT_PREFERENCES_POLICY as PREFERENCES_POLICY,
};
use crate::contracts::ExecutionEnvironment;

pub(crate) const MACOS_PATH_TO_SEATBELT_EXECUTABLE: &str = "/usr/bin/sandbox-exec";

const HERE_DOCUMENT_POLICY: &str =
    "(allow file-write* (regex #\"^/private/tmp(/(sh-thd|zsh)[^/]*)?$\"))\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SandboxPolicy {
    ReadOnly,
    WorkspaceWrite,
}

pub(crate) fn available() -> bool {
    cfg!(target_os = "macos") && Path::new(MACOS_PATH_TO_SEATBELT_EXECUTABLE).is_file()
}

pub(crate) fn build_profile(policy: SandboxPolicy, environment: &ExecutionEnvironment) -> String {
    let mut profile = String::new();
    profile.push_str(BASE_POLICY);
    profile.push('\n');
    profile.push_str(PREFERENCES_POLICY);
    profile.push('\n');
    profile.push_str("(allow file-read*)\n");
    profile.push_str("(deny network*)\n");
    let temporary = canonical(&environment.temporary_directory);
    profile.push_str(&format!("(allow file-write* (subpath {}))\n", quote(&temporary)));
    profile.push_str(HERE_DOCUMENT_POLICY);
    match policy {
        SandboxPolicy::ReadOnly => {}
        SandboxPolicy::WorkspaceWrite => {
            let root = canonical(&environment.root);
            profile.push_str(&format!("(allow file-write* (subpath {}))\n", quote(&root)));
            for protected in &environment.protected_paths {
                let path = if protected.is_absolute() {
                    protected.clone()
                } else {
                    environment.root.join(protected)
                };
                profile.push_str(&format!(
                    "(deny file-write* (subpath {}))\n",
                    quote(&canonical(&path))
                ));
            }
        }
    }
    for unreadable in &environment.unreadable_paths {
        profile.push_str(&format!(
            "(deny file-read* file-write* (subpath {}))\n",
            quote(&canonical(unreadable))
        ));
    }
    profile
}

fn canonical(path: &Path) -> PathBuf {
    if let Ok(resolved) = path.canonicalize() {
        return resolved;
    }
    let normalized = crate::execution::normalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut current = normalized.as_path();
    let mut tail = Vec::new();
    while let Some(parent) = current.parent() {
        if let Some(name) = current.file_name() {
            tail.push(name.to_os_string());
        }
        if let Ok(resolved) = parent.canonicalize() {
            let mut result = resolved;
            for component in tail.into_iter().rev() {
                result.push(component);
            }
            return result;
        }
        current = parent;
    }
    normalized
}

fn quote(path: &Path) -> String {
    let text = path
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{text}\"")
}

pub(crate) fn environment_from(environment: &ExecutionEnvironment) -> Vec<(String, String)> {
    environment_from_vars(environment, std::env::vars())
}

fn environment_from_vars(
    environment: &ExecutionEnvironment,
    inherited: impl IntoIterator<Item = (String, String)>,
) -> Vec<(String, String)> {
    let mut values = Vec::new();
    for (key, value) in inherited {
        let upper = key.to_ascii_uppercase();
        if is_sensitive(&key) || matches!(upper.as_str(), "PWD" | "TMPDIR" | "TEMP" | "TMP") {
            continue;
        }
        values.push((key, value));
    }
    values.push((
        "PWD".to_owned(),
        environment.root.to_string_lossy().into_owned(),
    ));
    let temporary = canonical(&environment.temporary_directory)
        .to_string_lossy()
        .into_owned();
    for key in ["TMPDIR", "TEMP", "TMP"] {
        values.push((key.to_owned(), temporary.clone()));
    }
    values
}

fn is_sensitive(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    upper.contains("KEY")
        || upper.contains("TOKEN")
        || upper.contains("SECRET")
        || upper.contains("PASSWORD")
        || upper.contains("CREDENTIAL")
        || upper.starts_with("AWS_")
        || upper.starts_with("OPENAI_")
        || upper.starts_with("ANTHROPIC_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment() -> ExecutionEnvironment {
        ExecutionEnvironment {
            root: PathBuf::from("/tmp/openflow-root"),
            protected_paths: vec![PathBuf::from(".agent"), PathBuf::from("canvas.json")],
            unreadable_paths: Vec::new(),
            temporary_directory: PathBuf::from("/tmp/openflow-tmp"),
        }
    }

    #[test]
    fn environment_from_sets_private_temporary_directory_without_duplicates() {
        let environment = environment();
        let values = environment_from(&environment);
        let expected = canonical(&environment.temporary_directory)
            .to_string_lossy()
            .into_owned();
        for key in ["TMPDIR", "TEMP", "TMP"] {
            let matches = values
                .iter()
                .filter(|(name, _)| name == key)
                .map(|(_, value)| value.as_str())
                .collect::<Vec<_>>();
            assert_eq!(matches, vec![expected.as_str()]);
        }
        let pwd = values
            .iter()
            .filter(|(name, _)| name == "PWD")
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>();
        let root = environment.root.to_string_lossy().into_owned();
        assert_eq!(pwd, vec![root.as_str()]);
    }

    #[test]
    fn environment_from_vars_filters_overrides_and_sensitive_keys() {
        let environment = environment();
        let values = environment_from_vars(
            &environment,
            vec![
                ("PATH".to_owned(), "/usr/bin".to_owned()),
                ("PWD".to_owned(), "/host/pwd".to_owned()),
                ("pwd".to_owned(), "/host/lower".to_owned()),
                ("TMPDIR".to_owned(), "/host/tmp".to_owned()),
                ("temp".to_owned(), "/host/temp".to_owned()),
                ("TMP".to_owned(), "/host/tmp2".to_owned()),
                ("OPENAI_API_KEY".to_owned(), "secret".to_owned()),
                ("MY_TOKEN".to_owned(), "secret".to_owned()),
                ("PASSWORD".to_owned(), "secret".to_owned()),
            ],
        );
        assert!(values.contains(&("PATH".to_owned(), "/usr/bin".to_owned())));
        for filtered in [
            "/host/pwd",
            "/host/lower",
            "/host/tmp",
            "/host/temp",
            "/host/tmp2",
            "secret",
        ] {
            assert!(values.iter().all(|(_, value)| value != filtered));
        }
        assert_eq!(
            values
                .iter()
                .filter(|(name, _)| matches!(name.as_str(), "PWD" | "TMPDIR" | "TEMP" | "TMP"))
                .count(),
            4
        );
    }

    #[test]
    fn workspace_profile_allows_root_and_protects_metadata() {
        let profile = build_profile(SandboxPolicy::WorkspaceWrite, &environment());
        let root = canonical(Path::new("/tmp/openflow-root"));
        let temporary = canonical(Path::new("/tmp/openflow-tmp"));
        assert!(profile.contains(&format!("(subpath \"{}\")", root.display())));
        assert!(profile.contains(&format!("(subpath \"{}\")", temporary.display())));
        let agent = root.join(".agent");
        let canvas = root.join("canvas.json");
        assert!(profile.contains(&format!(
            "(deny file-write* (subpath \"{}\"))",
            agent.display()
        )));
        assert!(profile.contains(&format!(
            "(deny file-write* (subpath \"{}\"))",
            canvas.display()
        )));
    }
}
