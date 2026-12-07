use std::path::PathBuf;

use crate::contracts::{AgentError, PatchFileView};
use crate::execution::SandboxedFiles;

#[derive(Clone, Debug, Default)]
pub(crate) struct Patch {
    pub files: Vec<FilePatch>,
}

#[derive(Clone, Debug)]
pub(crate) enum FilePatch {
    Add {
        path: PathBuf,
        lines: Vec<String>,
    },
    Update {
        path: PathBuf,
        hunks: Vec<Hunk>,
    },
    Delete {
        path: PathBuf,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
        hunks: Vec<Hunk>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Hunk {
    pub lines: Vec<HunkLine>,
}

#[derive(Clone, Debug)]
pub(crate) enum HunkLine {
    Context(String),
    Remove(String),
    Add(String),
}

impl Patch {
    pub(crate) fn views(&self) -> Vec<PatchFileView> {
        self.files
            .iter()
            .map(|file| {
                let (path, additions, deletions) = match file {
                    FilePatch::Add { path, lines } => (path.clone(), lines.len(), 0),
                    FilePatch::Update { path, hunks } => {
                        let mut additions = 0;
                        let mut deletions = 0;
                        for hunk in hunks {
                            for line in &hunk.lines {
                                match line {
                                    HunkLine::Add(_) => additions += 1,
                                    HunkLine::Remove(_) => deletions += 1,
                                    HunkLine::Context(_) => {}
                                }
                            }
                        }
                        (path.clone(), additions, deletions)
                    }
                    FilePatch::Delete { path } => (path.clone(), 0, 1),
                    FilePatch::Move { to, hunks, .. } => {
                        let mut additions = 0;
                        let mut deletions = 0;
                        for hunk in hunks {
                            for line in &hunk.lines {
                                match line {
                                    HunkLine::Add(_) => additions += 1,
                                    HunkLine::Remove(_) => deletions += 1,
                                    HunkLine::Context(_) => {}
                                }
                            }
                        }
                        (to.clone(), additions, deletions)
                    }
                };
                PatchFileView {
                    path: path.display().to_string(),
                    additions,
                    deletions,
                }
            })
            .collect()
    }

    pub(crate) async fn apply(&self, files: &SandboxedFiles) -> Result<(), AgentError> {
        for file in &self.files {
            match file {
                FilePatch::Add { path, lines } => {
                    let mut content = lines.join("\n");
                    if !content.is_empty() {
                        content.push('\n');
                    }
                    files.write(path.clone(), content.into_bytes()).await?;
                }
                FilePatch::Update { path, hunks } => {
                    let original = files.read(path.clone()).await?;
                    let text = String::from_utf8(original)
                        .map_err(|_| AgentError::InvalidCommand("patch".to_owned()))?;
                    let updated = apply_hunks(&text, hunks)?;
                    files.write(path.clone(), updated.into_bytes()).await?;
                }
                FilePatch::Delete { path } => {
                    files.remove_file(path.clone()).await?;
                }
                FilePatch::Move { from, to, hunks } => {
                    let original = files.read(from.clone()).await?;
                    let text = String::from_utf8(original)
                        .map_err(|_| AgentError::InvalidCommand("patch".to_owned()))?;
                    let updated = apply_hunks(&text, hunks)?;
                    files.write(to.clone(), updated.into_bytes()).await?;
                    files.remove_file(from.clone()).await?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn parse(input: &str) -> Result<Patch, AgentError> {
    let lines = input.lines();
    let mut patch = Patch::default();
    let mut started = false;
    let mut ended = false;
    let mut current: Option<FilePatch> = None;
    for line in lines {
        if line == "*** Begin Patch" {
            started = true;
            continue;
        }
        if line == "*** End Patch" {
            ended = true;
            break;
        }
        if let Some(rest) = line.strip_prefix("*** Add File: ") {
            finish(&mut patch, &mut current);
            current = Some(FilePatch::Add {
                path: PathBuf::from(rest.trim()),
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("*** Update File: ") {
            finish(&mut patch, &mut current);
            current = Some(FilePatch::Update {
                path: PathBuf::from(rest.trim()),
                hunks: Vec::new(),
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("*** Delete File: ") {
            finish(&mut patch, &mut current);
            current = Some(FilePatch::Delete {
                path: PathBuf::from(rest.trim()),
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("*** Move to: ") {
            let Some(FilePatch::Update { path, hunks }) = current.take() else {
                return Err(invalid());
            };
            current = Some(FilePatch::Move {
                from: path,
                to: PathBuf::from(rest.trim()),
                hunks,
            });
            continue;
        }
        if line.starts_with("@@") {
            let Some(current) = current.as_mut() else {
                return Err(invalid());
            };
            match current {
                FilePatch::Update { hunks, .. } | FilePatch::Move { hunks, .. } => {
                    hunks.push(Hunk { lines: Vec::new() });
                }
                FilePatch::Add { .. } | FilePatch::Delete { .. } => return Err(invalid()),
            }
            continue;
        }
        let Some(current) = current.as_mut() else {
            if line.trim().is_empty() {
                continue;
            }
            return Err(invalid());
        };
        match current {
            FilePatch::Add { lines, .. } => {
                let Some(value) = line.strip_prefix('+') else {
                    return Err(invalid());
                };
                lines.push(value.to_owned());
            }
            FilePatch::Update { hunks, .. } | FilePatch::Move { hunks, .. } => {
                let Some(hunk) = hunks.last_mut() else {
                    return Err(invalid());
                };
                if let Some(value) = line.strip_prefix('+') {
                    hunk.lines.push(HunkLine::Add(value.to_owned()));
                } else if let Some(value) = line.strip_prefix('-') {
                    hunk.lines.push(HunkLine::Remove(value.to_owned()));
                } else if let Some(value) = line.strip_prefix(' ') {
                    hunk.lines.push(HunkLine::Context(value.to_owned()));
                } else if line.is_empty() {
                    hunk.lines.push(HunkLine::Context(String::new()));
                } else {
                    return Err(invalid());
                }
            }
            FilePatch::Delete { .. } => return Err(invalid()),
        }
    }
    if !started || !ended {
        return Err(invalid());
    }
    finish(&mut patch, &mut current);
    if patch.files.is_empty() {
        return Err(invalid());
    }
    Ok(patch)
}

fn finish(patch: &mut Patch, current: &mut Option<FilePatch>) {
    if let Some(file) = current.take() {
        patch.files.push(file);
    }
}

fn apply_hunks(text: &str, hunks: &[Hunk]) -> Result<String, AgentError> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut cursor = 0usize;
    for hunk in hunks {
        let old: Vec<&str> = hunk
            .lines
            .iter()
            .filter_map(|line| match line {
                HunkLine::Context(value) | HunkLine::Remove(value) => Some(value.as_str()),
                HunkLine::Add(_) => None,
            })
            .collect();
        let position = find(&lines, &old, cursor).ok_or_else(invalid)?;
        let mut replacement = Vec::new();
        for line in &hunk.lines {
            match line {
                HunkLine::Context(value) => replacement.push(value.clone()),
                HunkLine::Add(value) => replacement.push(value.clone()),
                HunkLine::Remove(_) => {}
            }
        }
        let mut next = Vec::new();
        next.extend_from_slice(&lines[..position]);
        next.extend(replacement);
        next.extend_from_slice(&lines[position + old.len()..]);
        lines = next;
        cursor = position
            + hunk
                .lines
                .iter()
                .filter(|line| matches!(line, HunkLine::Context(_) | HunkLine::Add(_)))
                .count();
    }
    let mut output = lines.join("\n");
    if text.ends_with('\n') || !output.is_empty() {
        output.push('\n');
    }
    Ok(output)
}

fn find(lines: &[String], expected: &[&str], from: usize) -> Option<usize> {
    if expected.is_empty() {
        return Some(from.min(lines.len()));
    }
    (from..=lines.len().saturating_sub(expected.len())).find(|position| {
        expected.iter().enumerate().all(|(offset, value)| {
            lines
                .get(position + offset)
                .is_some_and(|line| line == value)
        })
    })
}

fn invalid() -> AgentError {
    AgentError::InvalidCommand("patch".to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use futures::future::BoxFuture;

    use super::*;
    use crate::contracts::{
        ExecutionEnvironment, WorkspaceDirectoryEntry, WorkspaceFileMetadata, WorkspaceFiles,
    };

    #[derive(Default)]
    struct MemoryFiles {
        files: Mutex<HashMap<PathBuf, Vec<u8>>>,
    }

    impl WorkspaceFiles for MemoryFiles {
        fn read(&self, path: PathBuf) -> BoxFuture<'_, Result<Vec<u8>, AgentError>> {
            Box::pin(async move {
                self.files
                    .lock()
                    .map_err(|_| AgentError::SessionStoreIo)?
                    .get(&path)
                    .cloned()
                    .ok_or(AgentError::SessionNotFound)
            })
        }

        fn write(&self, path: PathBuf, bytes: Vec<u8>) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async move {
                self.files
                    .lock()
                    .map_err(|_| AgentError::SessionStoreIo)?
                    .insert(path, bytes);
                Ok(())
            })
        }

        fn metadata(
            &self,
            path: PathBuf,
        ) -> BoxFuture<'_, Result<WorkspaceFileMetadata, AgentError>> {
            Box::pin(async move {
                let size = self
                    .files
                    .lock()
                    .map_err(|_| AgentError::SessionStoreIo)?
                    .get(&path)
                    .map(|bytes| bytes.len() as u64)
                    .ok_or(AgentError::SessionNotFound)?;
                Ok(WorkspaceFileMetadata {
                    is_directory: false,
                    is_file: true,
                    is_symlink: false,
                    size,
                    modified_at_ms: 0,
                })
            })
        }

        fn create_directory(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn remove_file(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async move {
                self.files
                    .lock()
                    .map_err(|_| AgentError::SessionStoreIo)?
                    .remove(&path);
                Ok(())
            })
        }

        fn remove_directory(&self, _path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async { Ok(()) })
        }

        fn copy(&self, from: PathBuf, to: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async move {
                let mut files = self.files.lock().map_err(|_| AgentError::SessionStoreIo)?;
                let bytes = files
                    .get(&from)
                    .cloned()
                    .ok_or(AgentError::SessionNotFound)?;
                files.insert(to, bytes);
                Ok(())
            })
        }

        fn list(
            &self,
            _path: PathBuf,
        ) -> BoxFuture<'_, Result<Vec<WorkspaceDirectoryEntry>, AgentError>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    fn files() -> (tempfile::TempDir, SandboxedFiles, Arc<MemoryFiles>) {
        let root = tempfile::tempdir().expect("tempdir");
        let memory = Arc::new(MemoryFiles::default());
        let environment = ExecutionEnvironment {
            root: root.path().to_path_buf(),
            protected_paths: vec![root.path().join(".agent")],
            temporary_directory: root.path().join("tmp"),
        };
        (
            root,
            SandboxedFiles::new(memory.clone(), environment),
            memory,
        )
    }

    #[tokio::test]
    async fn add_update_delete_and_move_are_applied_in_order() {
        let (root, files, _) = files();
        let add = parse(&format!(
            "*** Begin Patch\n*** Add File: {}\n+one\n+two\n*** End Patch",
            root.path().join("a.txt").display()
        ))
        .expect("parse add");
        add.apply(&files).await.expect("apply add");
        let update = parse(&format!(
            "*** Begin Patch\n*** Update File: {}\n@@\n one\n-two\n+three\n*** End Patch",
            root.path().join("a.txt").display()
        ))
        .expect("parse update");
        update.apply(&files).await.expect("apply update");
        let content = files.read(root.path().join("a.txt")).await.expect("read");
        assert_eq!(String::from_utf8(content).expect("utf8"), "one\nthree\n");
        let moved = parse(&format!(
            "*** Begin Patch\n*** Update File: {}\n*** Move to: {}\n@@\n one\n three\n*** End Patch",
            root.path().join("a.txt").display(),
            root.path().join("b.txt").display()
        ))
        .expect("parse move");
        moved.apply(&files).await.expect("apply move");
        assert!(files.read(root.path().join("a.txt")).await.is_err());
        assert!(files.read(root.path().join("b.txt")).await.is_ok());
        let delete = parse(&format!(
            "*** Begin Patch\n*** Delete File: {}\n*** End Patch",
            root.path().join("b.txt").display()
        ))
        .expect("parse delete");
        delete.apply(&files).await.expect("apply delete");
        assert!(files.read(root.path().join("b.txt")).await.is_err());
    }

    #[tokio::test]
    async fn outside_and_protected_paths_are_rejected() {
        let (root, files, _) = files();
        let outside =
            parse("*** Begin Patch\n*** Add File: /tmp/openflow-outside.txt\n+x\n*** End Patch")
                .expect("parse outside");
        assert!(outside.apply(&files).await.is_err());
        let protected = parse(&format!(
            "*** Begin Patch\n*** Add File: {}\n+x\n*** End Patch",
            root.path().join(".agent/session.jsonl").display()
        ))
        .expect("parse protected");
        assert!(protected.apply(&files).await.is_err());
    }

    #[test]
    fn incomplete_patch_is_rejected() {
        assert!(parse("not a patch").is_err());
        assert!(parse("*** Begin Patch\n*** End Patch").is_err());
        assert!(parse("*** Begin Patch\n*** Add File: a\n+x\n").is_err());
    }
}
