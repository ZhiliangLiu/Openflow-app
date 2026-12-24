use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::codex::SEATBELT_BASE_POLICY as BASE_POLICY;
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
    let writable = policy == SandboxPolicy::WorkspaceWrite;
    let root = canonical(&environment.root);
    let temporary = canonical(&environment.temporary_directory);
    let unreadable = environment
        .unreadable_paths
        .iter()
        .map(|path| canonical(path))
        .collect::<Vec<_>>();
    let mut profile = String::new();
    profile.push_str(BASE_POLICY);
    profile.push('\n');
    profile.push_str("(allow file-read*)\n");
    profile.push_str("(deny network*)\n");
    profile.push_str(HERE_DOCUMENT_POLICY);
    for path in &unreadable {
        push_unreadable_rules(&mut profile, path);
    }
    profile.push_str(&format!("(allow file-read* (subpath {}))\n", quote(&root)));
    if writable {
        profile.push_str(&format!("(allow file-write* (subpath {}))\n", quote(&root)));
    }
    for path in &unreadable {
        if is_strictly_inside(path, &root) {
            push_unreadable_rules(&mut profile, path);
        }
    }
    profile.push_str(&format!(
        "(allow file-read* file-write* (subpath {}))\n",
        quote(&temporary)
    ));
    let traversed = root
        .ancestors()
        .skip(1)
        .chain(temporary.ancestors().skip(1))
        .collect::<BTreeSet<_>>();
    for ancestor in traversed {
        profile.push_str(&format!(
            "(allow file-read-metadata (literal {}))\n",
            quote(ancestor)
        ));
    }
    if writable {
        push_protected_rules(&mut profile, environment, &root, &unreadable);
    }
    profile
}

fn push_unreadable_rules(profile: &mut String, path: &Path) {
    profile.push_str(&format!(
        "(deny file-read* file-write* (subpath {}))\n",
        quote(path)
    ));
    if path.file_name().is_some_and(|name| name == "credentials.json")
        && let Some(parent) = path.parent()
    {
        profile.push_str(&format!(
            "(deny file-read* file-write* (regex #\"^{}/\\.credentials\\.[^/]+\\.tmp$\"))\n",
            escape_regex(parent)
        ));
    }
    let readable: &[&str] = match path.file_name().and_then(|name| name.to_str()) {
        Some(".config") => &["git/config", "git/ignore", "git/attributes"],
        Some("Library") => &["Python", "pnpm"],
        _ => &[],
    };
    for name in readable {
        profile.push_str(&format!(
            "(allow file-read* (subpath {}))\n",
            quote(&path.join(name))
        ));
    }
}

fn push_protected_rules(
    profile: &mut String,
    environment: &ExecutionEnvironment,
    root: &Path,
    unreadable: &[PathBuf],
) {
    let protected = environment
        .protected_paths
        .iter()
        .map(|path| canonical(&environment.root.join(path)))
        .collect::<Vec<_>>();
    for path in &protected {
        profile.push_str(&format!("(deny file-write* (subpath {}))\n", quote(path)));
    }
    let mut pinned = BTreeSet::from([root]);
    for path in protected.iter().chain(unreadable) {
        if is_strictly_inside(path, root) {
            pinned.extend(
                path.ancestors()
                    .skip(1)
                    .take_while(|ancestor| *ancestor != root),
            );
        }
    }
    for directory in pinned {
        profile.push_str(&format!(
            "(deny file-write-unlink (literal {}))\n",
            quote(directory)
        ));
    }
}

fn is_strictly_inside(path: &Path, root: &Path) -> bool {
    path != root && path.starts_with(root)
}

fn escape_regex(path: &Path) -> String {
    let mut pattern = String::new();
    for character in path.to_string_lossy().chars() {
        if character == '"' {
            pattern.push('.');
            continue;
        }
        if r"\.^$|?*+()[]{}".contains(character) {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    pattern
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
        || upper.contains("DATABASE_URL")
        || upper.contains("PGPASSFILE")
        || upper.contains("KUBECONFIG")
        || upper.contains("DOCKER_HOST")
        || upper.contains("SLACK_WEBHOOK")
        || upper.contains("COOKIE")
        || upper.contains("BEARER")
        || upper.contains("JWT")
        || upper.starts_with("STRIPE_")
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
    fn secret_variables_are_sensitive_and_connection_variables_are_not() {
        for key in [
            "DATABASE_URL",
            "PGPASSFILE",
            "KUBECONFIG",
            "DOCKER_HOST",
            "SLACK_WEBHOOK_URL",
            "SESSION_COOKIE",
            "API_BEARER",
            "jwt_value",
            "STRIPE_ACCOUNT",
        ] {
            assert!(is_sensitive(key), "{key}");
        }
        for key in ["PATH", "SSH_AUTH_SOCK", "HTTP_PROXY", "HTTPS_PROXY"] {
            assert!(!is_sensitive(key), "{key}");
        }
    }

    fn rule_position(profile: &str, rule: &str) -> usize {
        profile
            .rfind(rule)
            .unwrap_or_else(|| panic!("missing rule: {rule}"))
    }

    #[test]
    fn root_and_temporary_directory_are_allowed_after_unreadable_ancestors() {
        let environment = ExecutionEnvironment::new(
            PathBuf::from("/openflow-home/Support/project"),
            Vec::new(),
            PathBuf::from("/openflow-home/Support/app.data/tmp"),
        )
        .with_unreadable_paths(vec![
            PathBuf::from("/openflow-home/Support"),
            PathBuf::from("/openflow-home/Support/app.data/credentials.json"),
        ]);
        for policy in [SandboxPolicy::ReadOnly, SandboxPolicy::WorkspaceWrite] {
            let profile = build_profile(policy, &environment);
            let root = rule_position(
                &profile,
                "(allow file-read* (subpath \"/openflow-home/Support/project\"))",
            );
            let temporary = rule_position(
                &profile,
                "(allow file-read* file-write* (subpath \"/openflow-home/Support/app.data/tmp\"))",
            );
            let metadata = rule_position(
                &profile,
                "(allow file-read-metadata (literal \"/openflow-home/Support\"))",
            );
            for denied in [
                "(deny file-read* file-write* (subpath \"/openflow-home/Support\"))",
                "(deny file-read* file-write* (subpath \"/openflow-home/Support/app.data/credentials.json\"))",
                r##"(deny file-read* file-write* (regex #"^/openflow-home/Support/app\.data/\.credentials\.[^/]+\.tmp$"))"##,
            ] {
                let denied = rule_position(&profile, denied);
                assert!(denied < root && denied < temporary && denied < metadata);
            }
            assert!(!profile.contains("cfprefs"));
        }
    }

    #[test]
    fn unreadable_paths_inside_the_root_stay_denied() {
        let environment = ExecutionEnvironment::new(
            PathBuf::from("/openflow-home"),
            Vec::new(),
            PathBuf::from("/openflow-home/Support/tmp"),
        )
        .with_unreadable_paths(vec![
            PathBuf::from("/openflow-home/.ssh"),
            PathBuf::from("/openflow-home/Support"),
        ]);
        let profile = build_profile(SandboxPolicy::WorkspaceWrite, &environment);
        let root = rule_position(&profile, "(allow file-write* (subpath \"/openflow-home\"))");
        let temporary = rule_position(
            &profile,
            "(allow file-read* file-write* (subpath \"/openflow-home/Support/tmp\"))",
        );
        for denied in ["/openflow-home/.ssh", "/openflow-home/Support"] {
            let denied = rule_position(
                &profile,
                &format!("(deny file-read* file-write* (subpath \"{denied}\"))"),
            );
            assert!(root < denied && denied < temporary);
        }
    }

    #[test]
    fn root_and_ancestors_of_denied_paths_cannot_be_unlinked() {
        let environment = ExecutionEnvironment::new(
            PathBuf::from("/openflow-root"),
            vec![
                PathBuf::from(".agent"),
                PathBuf::from("canvases/main/canvas.json"),
                PathBuf::from("/openflow-root/canvases/other.json"),
                PathBuf::from("/openflow-root"),
                PathBuf::from("/openflow-elsewhere/file.json"),
            ],
            PathBuf::from("/openflow-tmp"),
        )
        .with_unreadable_paths(vec![
            PathBuf::from("/openflow-root/.config/gh"),
            PathBuf::from("/openflow-elsewhere/.config/gh"),
        ]);
        let profile = build_profile(SandboxPolicy::WorkspaceWrite, &environment);
        let allowed = rule_position(&profile, "(allow file-write* (subpath \"/openflow-root\"))");
        let rules = profile
            .lines()
            .filter(|line| line.starts_with("(deny file-write-unlink"))
            .collect::<Vec<_>>();
        assert_eq!(
            rules,
            [
                "(deny file-write-unlink (literal \"/openflow-root\"))",
                "(deny file-write-unlink (literal \"/openflow-root/.config\"))",
                "(deny file-write-unlink (literal \"/openflow-root/canvases\"))",
                "(deny file-write-unlink (literal \"/openflow-root/canvases/main\"))",
            ]
        );
        for rule in rules {
            assert!(allowed < rule_position(&profile, rule));
        }
        assert!(
            !build_profile(SandboxPolicy::ReadOnly, &environment).contains("file-write-unlink (literal")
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
