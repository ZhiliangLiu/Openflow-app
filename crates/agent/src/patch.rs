use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str;

use similar::{ChangeTag, TextDiff};

use crate::contracts::{
    AgentError, ExecutionHost, ExecutionRequest, PatchDiffLine, PatchDiffLineKind, PatchFileChange,
    PatchFileView, WorkspaceFileEdit,
};
use crate::execution::SandboxedFiles;

const MAX_DIFF_LINES_PER_FILE: usize = 400;
const MAX_DIFF_LINES_PER_APPROVAL: usize = 2000;
const MAX_DIFF_LINE_CHARS: usize = 400;
const DIFF_CONTEXT_LINES: usize = 3;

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
    pub at_end_of_file: bool,
    pub start_line_hint: Option<usize>,
    pub header_line: usize,
}

#[derive(Clone, Debug)]
pub(crate) enum HunkLine {
    Context(String),
    Remove(String),
    Add(String),
}

#[derive(Clone, Debug)]
pub(crate) struct PreparedPatch {
    pub(crate) edits: Vec<WorkspaceFileEdit>,
    pub(crate) views: Vec<PatchFileView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PatchError {
    Syntax {
        line: Option<usize>,
        detail: &'static str,
    },
    MissingFile {
        path: String,
    },
    Decode {
        path: String,
    },
    Mismatch {
        path: String,
        hunk: usize,
        patch_line: Option<usize>,
    },
    Ambiguous {
        path: String,
        hunk: usize,
        patch_line: Option<usize>,
        matches: usize,
        first_match_line: usize,
    },
    Path {
        path: String,
        detail: &'static str,
    },
    DuplicateFile {
        path: String,
        line: Option<usize>,
    },
    Host(AgentError),
}

impl PatchError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Syntax { .. } => "patch.syntax",
            Self::MissingFile { .. } => "patch.missing_file",
            Self::Decode { .. } => "patch.decode",
            Self::Mismatch { .. } => "patch.mismatch",
            Self::Ambiguous { .. } => "patch.ambiguous",
            Self::Path { .. } => "patch.path",
            Self::DuplicateFile { .. } => "patch.duplicate_file",
            Self::Host(error) => error.code(),
        }
    }
}

impl From<PatchError> for AgentError {
    fn from(error: PatchError) -> Self {
        match error {
            PatchError::Host(error) => error,
            other => AgentError::InvalidCommand(other.code().to_owned()),
        }
    }
}

fn line_number(index: usize) -> Option<u32> {
    u32::try_from(index.saturating_add(1)).ok()
}

fn gap_line(skipped: usize) -> PatchDiffLine {
    PatchDiffLine {
        kind: PatchDiffLineKind::Gap,
        line: None,
        text: String::new(),
        skipped: u32::try_from(skipped).unwrap_or(u32::MAX),
    }
}

fn strip_line_ending(line: &str) -> String {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    line.to_owned()
}

fn hunk_counts(hunks: &[Hunk]) -> (usize, usize) {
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
    (additions, deletions)
}

fn fallback_hunk_diff(hunks: &[Hunk]) -> Vec<PatchDiffLine> {
    let mut diff = Vec::new();
    for (index, hunk) in hunks.iter().enumerate() {
        if index > 0 {
            diff.push(gap_line(0));
        }
        for line in &hunk.lines {
            let (kind, text) = match line {
                HunkLine::Context(text) => (PatchDiffLineKind::Context, text),
                HunkLine::Add(text) => (PatchDiffLineKind::Added, text),
                HunkLine::Remove(text) => (PatchDiffLineKind::Removed, text),
            };
            diff.push(PatchDiffLine {
                kind,
                line: None,
                text: text.clone(),
                skipped: 0,
            });
        }
    }
    diff
}

fn text_diff_lines(old: &str, new: &str) -> (Vec<PatchDiffLine>, usize, usize) {
    let diff = TextDiff::from_lines(old, new);
    let groups = diff.grouped_ops(DIFF_CONTEXT_LINES);
    let mut lines = Vec::new();
    let mut additions = 0;
    let mut deletions = 0;
    let mut previous_old_end = 0;
    for group in &groups {
        let group_old_start = group.first().map(|op| op.old_range().start).unwrap_or(0);
        let group_old_end = group
            .last()
            .map(|op| op.old_range().end)
            .unwrap_or(group_old_start);
        let hidden = group_old_start.saturating_sub(previous_old_end);
        if hidden > 0 {
            lines.push(gap_line(hidden));
        }
        for op in group {
            for change in diff.iter_changes(op) {
                let text = strip_line_ending(change.value());
                match change.tag() {
                    ChangeTag::Equal => {
                        lines.push(PatchDiffLine {
                            kind: PatchDiffLineKind::Context,
                            line: change.new_index().and_then(line_number),
                            text,
                            skipped: 0,
                        });
                    }
                    ChangeTag::Delete => {
                        deletions += 1;
                        lines.push(PatchDiffLine {
                            kind: PatchDiffLineKind::Removed,
                            line: change.old_index().and_then(line_number),
                            text,
                            skipped: 0,
                        });
                    }
                    ChangeTag::Insert => {
                        additions += 1;
                        lines.push(PatchDiffLine {
                            kind: PatchDiffLineKind::Added,
                            line: change.new_index().and_then(line_number),
                            text,
                            skipped: 0,
                        });
                    }
                }
            }
        }
        previous_old_end = group_old_end;
    }
    if !groups.is_empty() {
        let hidden = diff.old_len().saturating_sub(previous_old_end);
        if hidden > 0 {
            lines.push(gap_line(hidden));
        }
    }
    (lines, additions, deletions)
}

fn added_view(path: &Path, lines: &[String]) -> PatchFileView {
    let mut view = PatchFileView::new(path.display().to_string(), lines.len(), 0);
    view.change = PatchFileChange::Added;
    view.diff = lines
        .iter()
        .enumerate()
        .map(|(index, text)| PatchDiffLine {
            kind: PatchDiffLineKind::Added,
            line: line_number(index),
            text: text.clone(),
            skipped: 0,
        })
        .collect();
    view
}

fn text_view(
    path: &Path,
    old: &str,
    new: &str,
    change: PatchFileChange,
    moved_from: Option<String>,
) -> PatchFileView {
    let (diff, additions, deletions) = text_diff_lines(old, new);
    let mut view = PatchFileView::new(path.display().to_string(), additions, deletions);
    view.change = change;
    view.moved_from = moved_from;
    view.diff = diff;
    view
}

fn deleted_view(path: &Path, bytes: &[u8]) -> PatchFileView {
    match str::from_utf8(bytes) {
        Ok(text) => {
            let lines = split_text_lines(text);
            let deletions = lines.len().max(1);
            let mut view = PatchFileView::new(path.display().to_string(), 0, deletions);
            view.change = PatchFileChange::Deleted;
            view.diff = lines
                .into_iter()
                .enumerate()
                .map(|(index, line)| PatchDiffLine {
                    kind: PatchDiffLineKind::Removed,
                    line: line_number(index),
                    text: line.content,
                    skipped: 0,
                })
                .collect();
            view
        }
        Err(_) => {
            let mut view = PatchFileView::new(path.display().to_string(), 0, 1);
            view.change = PatchFileChange::Deleted;
            view.binary = true;
            view
        }
    }
}

fn clipped_diff_text(text: &str) -> String {
    if text.chars().count() <= MAX_DIFF_LINE_CHARS {
        return text.to_owned();
    }
    let mut clipped = text
        .chars()
        .take(MAX_DIFF_LINE_CHARS.saturating_sub(1))
        .collect::<String>();
    clipped.push('…');
    clipped
}

pub(crate) fn cap_patch_views(views: &mut [PatchFileView]) {
    let mut approval_remaining = MAX_DIFF_LINES_PER_APPROVAL;
    for view in views {
        let lines = std::mem::take(&mut view.diff);
        let total = lines
            .iter()
            .filter(|line| line.kind != PatchDiffLineKind::Gap)
            .count();
        let keep_limit = MAX_DIFF_LINES_PER_FILE.min(approval_remaining);
        let mut kept = Vec::new();
        let mut kept_count = 0;
        let mut omitted = 0;
        if total <= keep_limit {
            for mut line in lines {
                if line.kind != PatchDiffLineKind::Gap {
                    kept_count += 1;
                    line.text = clipped_diff_text(&line.text);
                }
                kept.push(line);
            }
        } else {
            let mut pending_gaps = Vec::new();
            for mut line in lines {
                if line.kind == PatchDiffLineKind::Gap {
                    pending_gaps.push(line);
                    continue;
                }
                if kept_count < keep_limit {
                    kept.append(&mut pending_gaps);
                    line.text = clipped_diff_text(&line.text);
                    kept.push(line);
                    kept_count += 1;
                } else {
                    omitted += 1;
                }
            }
        }
        approval_remaining = approval_remaining.saturating_sub(kept_count);
        view.diff = kept;
        view.omitted_lines = omitted;
    }
}

impl Patch {
    pub(crate) fn views(&self) -> Vec<PatchFileView> {
        let mut views = self
            .files
            .iter()
            .map(|file| match file {
                FilePatch::Add { path, lines } => added_view(path, lines),
                FilePatch::Update { path, hunks } => {
                    let (additions, deletions) = hunk_counts(hunks);
                    let mut view =
                        PatchFileView::new(path.display().to_string(), additions, deletions);
                    view.change = PatchFileChange::Updated;
                    view.diff = fallback_hunk_diff(hunks);
                    view
                }
                FilePatch::Delete { path } => {
                    let mut view = PatchFileView::new(path.display().to_string(), 0, 1);
                    view.change = PatchFileChange::Deleted;
                    view
                }
                FilePatch::Move { from, to, hunks } => {
                    let (additions, deletions) = hunk_counts(hunks);
                    let moved = !same_patch_path(from, to);
                    let mut view =
                        PatchFileView::new(to.display().to_string(), additions, deletions);
                    view.change = if moved {
                        PatchFileChange::Moved
                    } else {
                        PatchFileChange::Updated
                    };
                    view.moved_from = moved.then(|| from.display().to_string());
                    view.diff = fallback_hunk_diff(hunks);
                    view
                }
            })
            .collect::<Vec<_>>();
        cap_patch_views(&mut views);
        views
    }

    fn read_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        for file in &self.files {
            match file {
                FilePatch::Add { .. } => {}
                FilePatch::Update { path, .. } | FilePatch::Delete { path } => {
                    paths.push(path.display().to_string());
                }
                FilePatch::Move { from, .. } => paths.push(from.display().to_string()),
            }
        }
        paths.sort();
        paths.dedup();
        paths
    }

    pub(crate) fn all_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        for file in &self.files {
            match file {
                FilePatch::Add { path, .. }
                | FilePatch::Update { path, .. }
                | FilePatch::Delete { path } => paths.push(path.display().to_string()),
                FilePatch::Move { from, to, .. } => {
                    paths.push(from.display().to_string());
                    paths.push(to.display().to_string());
                }
            }
        }
        paths.sort();
        paths.dedup();
        paths
    }

    pub(crate) async fn prepare(
        &self,
        host: &dyn ExecutionHost,
        request: ExecutionRequest,
        cancel: types::CancellationToken,
    ) -> Result<Option<PreparedPatch>, PatchError> {
        let Some(snapshots) = host
            .read_managed_checked(request, self.all_paths(), self.read_paths(), cancel)
            .await
            .map_err(PatchError::Host)?
        else {
            return Ok(None);
        };
        let mut snapshots = snapshots
            .into_iter()
            .map(|snapshot| (snapshot.path().to_owned(), snapshot))
            .collect::<HashMap<_, _>>();
        let mut edits = Vec::new();
        let mut views = Vec::new();
        for file in &self.files {
            match file {
                FilePatch::Add { path, lines } => {
                    views.push(added_view(path, lines));
                    edits.push(WorkspaceFileEdit::Create {
                        path: path.display().to_string(),
                        bytes: added_bytes(lines),
                    });
                }
                FilePatch::Update { path, hunks } => {
                    let snapshot = take_snapshot(&mut snapshots, path)?;
                    let error_path = patch_error_path(path);
                    let edit_path = snapshot.path().to_owned();
                    let text = decoded(snapshot.bytes(), &error_path)?;
                    let updated = apply_hunks_preserving(&text, &error_path, hunks)?;
                    views.push(text_view(
                        path,
                        &text,
                        &updated,
                        PatchFileChange::Updated,
                        None,
                    ));
                    edits.push(WorkspaceFileEdit::Replace {
                        path: edit_path,
                        base: snapshot.bytes().to_vec(),
                        observed_revision: snapshot.revision().to_owned(),
                        bytes: updated.into_bytes(),
                    });
                }
                FilePatch::Delete { path } => {
                    let snapshot = take_snapshot(&mut snapshots, path)?;
                    views.push(deleted_view(path, snapshot.bytes()));
                    edits.push(WorkspaceFileEdit::Delete {
                        path: snapshot.path().to_owned(),
                        base: snapshot.bytes().to_vec(),
                        observed_revision: snapshot.revision().to_owned(),
                    });
                }
                FilePatch::Move { from, to, hunks } => {
                    let snapshot = take_snapshot(&mut snapshots, from)?;
                    let error_path = patch_error_path(from);
                    let edit_from = snapshot.path().to_owned();
                    let text = decoded(snapshot.bytes(), &error_path)?;
                    let updated = apply_hunks_preserving(&text, &error_path, hunks)?;
                    let moved = !same_patch_path(from, to);
                    views.push(text_view(
                        to,
                        &text,
                        &updated,
                        if moved {
                            PatchFileChange::Moved
                        } else {
                            PatchFileChange::Updated
                        },
                        moved.then(|| from.display().to_string()),
                    ));
                    if same_patch_path(from, to) {
                        edits.push(WorkspaceFileEdit::Replace {
                            path: edit_from,
                            base: snapshot.bytes().to_vec(),
                            observed_revision: snapshot.revision().to_owned(),
                            bytes: updated.into_bytes(),
                        });
                    } else {
                        edits.push(WorkspaceFileEdit::Move {
                            from: edit_from,
                            to: to.display().to_string(),
                            base: snapshot.bytes().to_vec(),
                            observed_revision: snapshot.revision().to_owned(),
                            bytes: updated.into_bytes(),
                        });
                    }
                }
            }
        }
        cap_patch_views(&mut views);
        Ok(Some(PreparedPatch { edits, views }))
    }

    pub(crate) async fn apply(&self, files: &SandboxedFiles) -> Result<(), PatchError> {
        enum PlannedOperation {
            Write { path: PathBuf, bytes: Vec<u8> },
            Delete { path: PathBuf },
        }
        let root = files.root().to_path_buf();
        let mut deleted = Vec::new();
        for file in &self.files {
            match file {
                FilePatch::Add { path, .. } => {
                    files
                        .resolve_writable(path)
                        .map_err(|error| sandbox_path_error(&root, path, error))?;
                    if !deleted
                        .iter()
                        .any(|existing: &PathBuf| same_patch_path(existing, path))
                    {
                        ensure_patch_destination_absent(
                            files,
                            &root,
                            path,
                            "已存在；请先用 *** Delete File: 删除并保留基线后再用 *** Add File: 替换",
                        )
                        .await?;
                    }
                }
                FilePatch::Update { path, .. } => {
                    files
                        .resolve_writable(path)
                        .map_err(|error| sandbox_path_error(&root, path, error))?;
                    ensure_patch_source(files, &root, path).await?;
                }
                FilePatch::Delete { path } => {
                    files
                        .resolve_writable(path)
                        .map_err(|error| sandbox_path_error(&root, path, error))?;
                    ensure_patch_source(files, &root, path).await?;
                    deleted.push(path.clone());
                }
                FilePatch::Move { from, to, .. } => {
                    files
                        .resolve_writable(from)
                        .map_err(|error| sandbox_path_error(&root, from, error))?;
                    ensure_patch_source(files, &root, from).await?;
                    files
                        .resolve_writable(to)
                        .map_err(|error| sandbox_path_error(&root, to, error))?;
                    if !same_patch_path(from, to) {
                        ensure_patch_destination_absent(
                            files,
                            &root,
                            to,
                            "重命名目标已存在，不能覆盖其他文件",
                        )
                        .await?;
                    }
                }
            }
        }
        let mut operations = Vec::new();
        for file in &self.files {
            match file {
                FilePatch::Add { path, lines } => {
                    let mut content = lines.join("\n");
                    if !content.is_empty() {
                        content.push('\n');
                    }
                    operations.push(PlannedOperation::Write {
                        path: path.clone(),
                        bytes: content.into_bytes(),
                    });
                }
                FilePatch::Update { path, hunks } => {
                    let path_text = safe_error_path(&root, path);
                    let original = files
                        .read(path.clone())
                        .await
                        .map_err(|error| read_error(&path_text, error))?;
                    let text = String::from_utf8(original).map_err(|_| PatchError::Decode {
                        path: path_text.clone(),
                    })?;
                    let updated = apply_hunks_preserving(&text, &path_text, hunks)?;
                    operations.push(PlannedOperation::Write {
                        path: path.clone(),
                        bytes: updated.into_bytes(),
                    });
                }
                FilePatch::Delete { path } => {
                    operations.push(PlannedOperation::Delete { path: path.clone() });
                }
                FilePatch::Move { from, to, hunks } => {
                    let path_text = safe_error_path(&root, from);
                    let original = files
                        .read(from.clone())
                        .await
                        .map_err(|error| read_error(&path_text, error))?;
                    let text = String::from_utf8(original).map_err(|_| PatchError::Decode {
                        path: path_text.clone(),
                    })?;
                    let updated = apply_hunks_preserving(&text, &path_text, hunks)?;
                    operations.push(PlannedOperation::Write {
                        path: to.clone(),
                        bytes: updated.into_bytes(),
                    });
                    if !same_patch_path(from, to) {
                        operations.push(PlannedOperation::Delete { path: from.clone() });
                    }
                }
            }
        }
        for operation in operations {
            match operation {
                PlannedOperation::Write { path, bytes } => {
                    if let Some(parent) = path.parent()
                        && !parent.as_os_str().is_empty()
                    {
                        files
                            .create_directory(parent.to_path_buf())
                            .await
                            .map_err(|error| sandbox_path_error(&root, &path, error))?;
                    }
                    files
                        .write(path.clone(), bytes)
                        .await
                        .map_err(|error| sandbox_path_error(&root, &path, error))?;
                }
                PlannedOperation::Delete { path } => {
                    files
                        .remove_file(path.clone())
                        .await
                        .map_err(|error| sandbox_path_error(&root, &path, error))?;
                }
            }
        }
        Ok(())
    }
}

fn patch_error_path(path: &Path) -> String {
    if path.is_absolute() {
        return "<absolute path>".to_owned();
    }
    match crate::execution::normalize(path) {
        Ok(normalized) if !normalized.as_os_str().is_empty() => normalized.display().to_string(),
        _ => "<invalid path>".to_owned(),
    }
}

fn safe_error_path(root: &Path, path: &Path) -> String {
    let relative = if path.is_absolute() {
        match path.strip_prefix(root) {
            Ok(relative) => relative,
            Err(_) => return "工作区外路径".to_owned(),
        }
    } else {
        path
    };
    match crate::execution::normalize(relative) {
        Ok(normalized) if !normalized.is_absolute() => normalized.display().to_string(),
        _ => "无效路径".to_owned(),
    }
}

fn sandbox_path_error(root: &Path, path: &Path, error: AgentError) -> PatchError {
    let path = safe_error_path(root, path);
    match error {
        AgentError::InvalidCommand(detail) if detail == "protected_path" => PatchError::Path {
            path,
            detail: "是受保护路径，不能通过补丁修改",
        },
        AgentError::InvalidCommand(_) => PatchError::Path {
            path,
            detail: "必须在工作区内且不能越过工作区根目录",
        },
        other => PatchError::Host(other),
    }
}

fn read_error(path: &str, error: AgentError) -> PatchError {
    match error {
        AgentError::SessionNotFound => PatchError::MissingFile {
            path: path.to_owned(),
        },
        AgentError::InvalidCommand(detail) if detail == "not_found" => PatchError::MissingFile {
            path: path.to_owned(),
        },
        other => PatchError::Host(other),
    }
}

async fn ensure_patch_source(
    files: &SandboxedFiles,
    root: &Path,
    path: &Path,
) -> Result<(), PatchError> {
    let path_text = safe_error_path(root, path);
    match files.metadata(path.to_path_buf()).await {
        Ok(metadata) if metadata.is_file => Ok(()),
        Ok(_) => Err(PatchError::Path {
            path: path_text,
            detail: "不是普通文件，不能通过补丁修改",
        }),
        Err(AgentError::SessionNotFound) => Err(PatchError::MissingFile { path: path_text }),
        Err(AgentError::InvalidCommand(detail)) if detail == "not_found" => {
            Err(PatchError::MissingFile { path: path_text })
        }
        Err(error) => Err(PatchError::Host(error)),
    }
}

async fn ensure_patch_destination_absent(
    files: &SandboxedFiles,
    root: &Path,
    path: &Path,
    detail: &'static str,
) -> Result<(), PatchError> {
    let path_text = safe_error_path(root, path);
    match files.metadata(path.to_path_buf()).await {
        Ok(_) => Err(PatchError::Path {
            path: path_text,
            detail,
        }),
        Err(AgentError::SessionNotFound) => Ok(()),
        Err(AgentError::InvalidCommand(detail)) if detail == "not_found" => Ok(()),
        Err(error) => Err(PatchError::Host(error)),
    }
}

fn same_patch_path(left: &Path, right: &Path) -> bool {
    match (
        crate::execution::normalize(left),
        crate::execution::normalize(right),
    ) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn parse_hunk_start_line(header: &str) -> Option<usize> {
    let range = header.split("@@").next()?.trim();
    let after_minus = range.strip_prefix('-')?;
    let digits = after_minus
        .split(|character: char| !character.is_ascii_digit())
        .next()?;
    if digits.is_empty() {
        return None;
    }
    let line_number = digits.parse::<usize>().ok()?;
    Some(line_number.saturating_sub(1))
}

fn syntax(line: Option<usize>, detail: &'static str) -> PatchError {
    PatchError::Syntax { line, detail }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PatchPathAction {
    Update,
    Delete,
    Add,
    MoveTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PatchPathState {
    Deleted,
    Added,
    Replaced,
    Updated,
    MoveTarget,
}

fn record_patch_path(
    seen: &mut Vec<(PathBuf, PatchPathState)>,
    path: &Path,
    action: PatchPathAction,
    line: usize,
) -> Result<(), PatchError> {
    let existing = seen
        .iter()
        .position(|(candidate, _)| same_patch_path(candidate, path));
    if matches!(action, PatchPathAction::Add)
        && let Some(index) = existing
        && seen
            .get(index)
            .is_some_and(|(_, state)| *state == PatchPathState::Deleted)
    {
        if let Some((_, state)) = seen.get_mut(index) {
            *state = PatchPathState::Replaced;
        }
        return Ok(());
    }
    if existing.is_some() {
        return Err(PatchError::DuplicateFile {
            path: patch_error_path(path),
            line: Some(line),
        });
    }
    let state = match action {
        PatchPathAction::Update => PatchPathState::Updated,
        PatchPathAction::Delete => PatchPathState::Deleted,
        PatchPathAction::Add => PatchPathState::Added,
        PatchPathAction::MoveTarget => PatchPathState::MoveTarget,
    };
    seen.push((path.to_path_buf(), state));
    Ok(())
}

pub(crate) fn parse(input: &str) -> Result<Patch, PatchError> {
    let mut patch = Patch::default();
    let mut started = false;
    let mut ended = false;
    let mut current: Option<FilePatch> = None;
    let mut seen_paths = Vec::new();
    let mut last_line = 0usize;
    for (index, line) in input.lines().enumerate() {
        let line_number = index + 1;
        last_line = line_number;
        let trimmed = line.trim();
        if trimmed == "*** Begin Patch" {
            if started {
                return Err(syntax(Some(line_number), "重复出现 *** Begin Patch"));
            }
            started = true;
            continue;
        }
        if trimmed == "*** End Patch" {
            if !started {
                return Err(syntax(
                    Some(line_number),
                    "*** End Patch 之前缺少 *** Begin Patch",
                ));
            }
            ended = true;
            break;
        }
        if line.trim_start().starts_with("*** Environment ID:") {
            continue;
        }
        if line == "*** End of File" {
            let Some(current) = current.as_mut() else {
                return Err(syntax(
                    Some(line_number),
                    "*** End of File 必须位于 hunk 之后",
                ));
            };
            match current {
                FilePatch::Update { hunks, .. } | FilePatch::Move { hunks, .. } => {
                    let Some(hunk) = hunks.last_mut() else {
                        return Err(syntax(Some(line_number), "*** End of File 之前缺少 hunk"));
                    };
                    hunk.at_end_of_file = true;
                }
                FilePatch::Add { .. } | FilePatch::Delete { .. } => {
                    return Err(syntax(
                        Some(line_number),
                        "*** End of File 只能用于更新或移动的文件",
                    ));
                }
            }
            continue;
        }
        if !started {
            if line.trim().is_empty() {
                continue;
            }
            return Err(syntax(Some(line_number), "补丁必须以 *** Begin Patch 开头"));
        }
        if let Some(rest) = line.strip_prefix("*** Add File: ") {
            let path = rest.trim();
            if path.is_empty() {
                return Err(syntax(Some(line_number), "*** Add File: 需要非空路径"));
            }
            let path = PathBuf::from(path);
            record_patch_path(&mut seen_paths, &path, PatchPathAction::Add, line_number)?;
            finish(&mut patch, &mut current);
            current = Some(FilePatch::Add {
                path,
                lines: Vec::new(),
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("*** Update File: ") {
            let path = rest.trim();
            if path.is_empty() {
                return Err(syntax(Some(line_number), "*** Update File: 需要非空路径"));
            }
            let path = PathBuf::from(path);
            record_patch_path(&mut seen_paths, &path, PatchPathAction::Update, line_number)?;
            finish(&mut patch, &mut current);
            current = Some(FilePatch::Update {
                path,
                hunks: Vec::new(),
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("*** Delete File: ") {
            let path = rest.trim();
            if path.is_empty() {
                return Err(syntax(Some(line_number), "*** Delete File: 需要非空路径"));
            }
            let path = PathBuf::from(path);
            record_patch_path(&mut seen_paths, &path, PatchPathAction::Delete, line_number)?;
            finish(&mut patch, &mut current);
            current = Some(FilePatch::Delete { path });
            continue;
        }
        if let Some(rest) = line.strip_prefix("*** Move to: ") {
            let target = rest.trim();
            if target.is_empty() {
                return Err(syntax(Some(line_number), "*** Move to: 需要非空路径"));
            }
            let Some(FilePatch::Update { path, hunks }) = current.take() else {
                return Err(syntax(
                    Some(line_number),
                    "*** Move to: 必须紧跟在 *** Update File: 之后",
                ));
            };
            let target = PathBuf::from(target);
            if !same_patch_path(&path, &target) {
                record_patch_path(
                    &mut seen_paths,
                    &target,
                    PatchPathAction::MoveTarget,
                    line_number,
                )?;
            }
            current = Some(FilePatch::Move {
                from: path,
                to: target,
                hunks,
            });
            continue;
        }
        if let Some(rest) = line.strip_prefix("@@") {
            let Some(current) = current.as_mut() else {
                return Err(syntax(Some(line_number), "@@ hunk 之前缺少文件头"));
            };
            let start_line_hint = parse_hunk_start_line(rest);
            match current {
                FilePatch::Update { hunks, .. } | FilePatch::Move { hunks, .. } => {
                    hunks.push(Hunk {
                        lines: Vec::new(),
                        at_end_of_file: false,
                        start_line_hint,
                        header_line: line_number,
                    });
                }
                FilePatch::Add { .. } | FilePatch::Delete { .. } => {
                    return Err(syntax(
                        Some(line_number),
                        "只有 *** Update File: 或 *** Move to: 支持 @@ hunk",
                    ));
                }
            }
            continue;
        }
        let Some(current) = current.as_mut() else {
            if line.trim().is_empty() {
                continue;
            }
            if line.trim_start().starts_with("***") {
                return Err(syntax(Some(line_number), "无法识别的补丁指令"));
            }
            return Err(syntax(
                Some(line_number),
                "此处需要文件头（*** Add File: / *** Update File: / *** Delete File:）",
            ));
        };
        match current {
            FilePatch::Add { lines, .. } => {
                let Some(value) = line.strip_prefix('+') else {
                    return Err(syntax(Some(line_number), "Add File 的内容行必须以 + 开头"));
                };
                lines.push(value.to_owned());
            }
            FilePatch::Update { hunks, .. } | FilePatch::Move { hunks, .. } => {
                let Some(hunk) = hunks.last_mut() else {
                    return Err(syntax(Some(line_number), "hunk 内容行之前缺少 @@ 行"));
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
                    return Err(syntax(
                        Some(line_number),
                        "hunk 内容行必须以空格、+ 或 - 开头",
                    ));
                }
            }
            FilePatch::Delete { .. } => {
                return Err(syntax(Some(line_number), "Delete File 不能包含内容行"));
            }
        }
    }
    if !started {
        return Err(syntax(
            (last_line > 0).then_some(last_line),
            "补丁必须以 *** Begin Patch 开头",
        ));
    }
    if !ended {
        return Err(syntax(
            (last_line > 0).then_some(last_line),
            "缺少 *** End Patch",
        ));
    }
    finish(&mut patch, &mut current);
    if patch.files.is_empty() {
        return Err(syntax(None, "补丁中没有文件操作"));
    }
    Ok(patch)
}

fn finish(patch: &mut Patch, current: &mut Option<FilePatch>) {
    if let Some(file) = current.take() {
        patch.files.push(file);
    }
}

fn take_snapshot(
    snapshots: &mut HashMap<String, crate::contracts::ManagedFileSnapshot>,
    path: &Path,
) -> Result<crate::contracts::ManagedFileSnapshot, PatchError> {
    snapshots
        .remove(&path.display().to_string())
        .ok_or_else(|| PatchError::MissingFile {
            path: patch_error_path(path),
        })
}

fn added_bytes(lines: &[String]) -> Vec<u8> {
    let mut content = lines.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    content.into_bytes()
}

fn decoded(bytes: &[u8], path: &str) -> Result<String, PatchError> {
    String::from_utf8(bytes.to_vec()).map_err(|_| PatchError::Decode {
        path: path.to_owned(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TextLine {
    content: String,
    ending: String,
}

trait PatchLine {
    fn content(&self) -> &str;
}

impl PatchLine for TextLine {
    fn content(&self) -> &str {
        &self.content
    }
}

impl PatchLine for String {
    fn content(&self) -> &str {
        self.as_str()
    }
}

fn split_text_lines(text: &str) -> Vec<TextLine> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'\n' {
            let content_end = if index > start && bytes[index - 1] == b'\r' {
                index - 1
            } else {
                index
            };
            lines.push(TextLine {
                content: text[start..content_end].to_owned(),
                ending: text[content_end..=index].to_owned(),
            });
            start = index + 1;
        }
        index += 1;
    }
    if start < bytes.len() {
        lines.push(TextLine {
            content: text[start..].to_owned(),
            ending: String::new(),
        });
    }
    lines
}

fn apply_hunks_preserving(text: &str, path: &str, hunks: &[Hunk]) -> Result<String, PatchError> {
    let has_byte_order_mark = text.starts_with('\u{feff}');
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let ends_with_newline = body.ends_with('\n');
    let mut lines = split_text_lines(body);
    let mut cursor = 0usize;
    for (index, hunk) in hunks.iter().enumerate() {
        let old = hunk
            .lines
            .iter()
            .filter_map(|line| match line {
                HunkLine::Context(value) | HunkLine::Remove(value) => Some(value.as_str()),
                HunkLine::Add(_) => None,
            })
            .collect::<Vec<_>>();
        let position = find_unique(
            &lines,
            &old,
            cursor,
            hunk.at_end_of_file,
            hunk.start_line_hint,
        )
        .map_err(|failure| match failure {
            MatchFailure::NotFound => PatchError::Mismatch {
                path: path.to_owned(),
                hunk: index + 1,
                patch_line: Some(hunk.header_line),
            },
            MatchFailure::Ambiguous {
                matches,
                first_match_line,
            } => PatchError::Ambiguous {
                path: path.to_owned(),
                hunk: index + 1,
                patch_line: Some(hunk.header_line),
                matches,
                first_match_line,
            },
        })?;
        let replacement = replacement_lines(&lines, position, old.len(), hunk);
        if !replacement.is_empty()
            && position > 0
            && lines
                .get(position - 1)
                .is_some_and(|previous| previous.ending.is_empty())
        {
            let ending = default_ending(&lines);
            if let Some(previous) = lines.get_mut(position - 1) {
                previous.ending = ending;
            }
        }
        lines.splice(position..position + old.len(), replacement);
        cursor = position
            + hunk
                .lines
                .iter()
                .filter(|line| match line {
                    HunkLine::Context(_) | HunkLine::Add(_) => true,
                    HunkLine::Remove(_) => false,
                })
                .count();
    }
    let default = default_ending(&lines);
    if let Some(last) = lines.last_mut() {
        if ends_with_newline {
            if last.ending.is_empty() {
                last.ending = default;
            }
        } else {
            last.ending.clear();
        }
    }
    let mut output = String::new();
    if has_byte_order_mark {
        output.push('\u{feff}');
    }
    for line in &lines {
        output.push_str(&line.content);
        output.push_str(&line.ending);
    }
    Ok(output)
}

#[derive(Clone, Copy)]
enum LineMatchMode {
    Exact,
    TrimEnd,
    TrimBoth,
    UnicodePunctuation,
}

const LINE_MATCH_MODES: [LineMatchMode; 4] = [
    LineMatchMode::Exact,
    LineMatchMode::TrimEnd,
    LineMatchMode::TrimBoth,
    LineMatchMode::UnicodePunctuation,
];

fn normalize_punctuation(text: &str) -> String {
    text.trim()
        .chars()
        .map(|character| match character {
            '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
            | '\u{2212}' => '-',
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
            '\u{00A0}' | '\u{2002}' | '\u{2003}' | '\u{2004}' | '\u{2005}' | '\u{2006}'
            | '\u{2007}' | '\u{2008}' | '\u{2009}' | '\u{200A}' | '\u{202F}' | '\u{205F}'
            | '\u{3000}' => ' ',
            other => other,
        })
        .collect()
}

fn lines_match(actual: &str, expected: &str, mode: LineMatchMode) -> bool {
    match mode {
        LineMatchMode::Exact => actual == expected,
        LineMatchMode::TrimEnd => actual.trim_end() == expected.trim_end(),
        LineMatchMode::TrimBoth => actual.trim() == expected.trim(),
        LineMatchMode::UnicodePunctuation => {
            normalize_punctuation(actual) == normalize_punctuation(expected)
        }
    }
}

fn matches_at<L: PatchLine>(
    lines: &[L],
    expected: &[&str],
    position: usize,
    mode: LineMatchMode,
) -> bool {
    expected.iter().enumerate().all(|(offset, value)| {
        lines
            .get(position + offset)
            .is_some_and(|line| lines_match(line.content(), value, mode))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MatchFailure {
    NotFound,
    Ambiguous {
        matches: usize,
        first_match_line: usize,
    },
}

fn find_unique_with_mode<L: PatchLine>(
    lines: &[L],
    expected: &[&str],
    from: usize,
    mode: LineMatchMode,
) -> Result<Option<usize>, MatchFailure> {
    let max_position = lines.len().saturating_sub(expected.len());
    if from > max_position {
        return Ok(None);
    }
    let mut found = None;
    let mut matches = 0usize;
    for position in from..=max_position {
        if matches_at(lines, expected, position, mode) {
            matches += 1;
            if found.is_none() {
                found = Some(position);
            }
        }
    }
    if matches > 1 {
        return Err(MatchFailure::Ambiguous {
            matches,
            first_match_line: found.map(|position| position + 1).unwrap_or(from + 1),
        });
    }
    Ok(found)
}

fn find_unique<L: PatchLine>(
    lines: &[L],
    expected: &[&str],
    from: usize,
    at_end_of_file: bool,
    start_line_hint: Option<usize>,
) -> Result<usize, MatchFailure> {
    if expected.is_empty() {
        return Ok(if at_end_of_file {
            lines.len()
        } else {
            start_line_hint.unwrap_or(from).max(from).min(lines.len())
        });
    }
    if lines.len() < expected.len() {
        return Err(MatchFailure::NotFound);
    }
    if at_end_of_file {
        let eof_position = lines.len() - expected.len();
        if eof_position < from {
            return Err(MatchFailure::NotFound);
        }
        for mode in LINE_MATCH_MODES {
            if matches_at(lines, expected, eof_position, mode) {
                return Ok(eof_position);
            }
        }
        return Err(MatchFailure::NotFound);
    }
    let hinted_start = start_line_hint
        .map(|hint| hint.max(from))
        .filter(|start| start.saturating_add(expected.len()) <= lines.len());
    for mode in LINE_MATCH_MODES {
        if let Some(start) = hinted_start {
            if matches_at(lines, expected, start, mode) {
                return Ok(start);
            }
            if let Some(position) = find_unique_with_mode(lines, expected, start, mode)? {
                return Ok(position);
            }
        }
        if let Some(position) = find_unique_with_mode(lines, expected, from, mode)? {
            return Ok(position);
        }
    }
    Err(MatchFailure::NotFound)
}

fn replacement_lines(
    lines: &[TextLine],
    position: usize,
    old_length: usize,
    hunk: &Hunk,
) -> Vec<TextLine> {
    let suffix_ending = lines
        .iter()
        .skip(position + old_length)
        .find(|line| !line.ending.is_empty())
        .map(|line| line.ending.clone());
    let prefix_ending = lines
        .iter()
        .take(position)
        .rev()
        .find(|line| !line.ending.is_empty())
        .map(|line| line.ending.clone());
    let fallback = prefix_ending
        .clone()
        .or_else(|| suffix_ending.clone())
        .unwrap_or_else(|| default_ending(lines));
    let mut output = Vec::new();
    let mut original = position;
    for line in &hunk.lines {
        match line {
            HunkLine::Context(_) => {
                if let Some(original_line) = lines.get(original) {
                    output.push(original_line.clone());
                }
                original += 1;
            }
            HunkLine::Remove(_) => original += 1,
            HunkLine::Add(content) => {
                if let Some(previous) = output.last_mut()
                    && previous.ending.is_empty()
                {
                    previous.ending = fallback.clone();
                }
                let ending = output
                    .iter()
                    .rev()
                    .find(|line| !line.ending.is_empty())
                    .map(|line| line.ending.clone())
                    .or_else(|| suffix_ending.clone())
                    .unwrap_or_else(|| fallback.clone());
                output.push(TextLine {
                    content: content.clone(),
                    ending,
                });
            }
        }
    }
    output
}

fn default_ending(lines: &[TextLine]) -> String {
    lines
        .iter()
        .find(|line| !line.ending.is_empty())
        .map(|line| line.ending.clone())
        .unwrap_or_else(|| "\n".to_owned())
}

#[cfg(test)]
fn apply_hunks(text: &str, hunks: &[Hunk]) -> Result<String, PatchError> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut cursor = 0usize;
    for (index, hunk) in hunks.iter().enumerate() {
        let old: Vec<&str> = hunk
            .lines
            .iter()
            .filter_map(|line| match line {
                HunkLine::Context(value) | HunkLine::Remove(value) => Some(value.as_str()),
                HunkLine::Add(_) => None,
            })
            .collect();
        let position = find_unique(
            &lines,
            &old,
            cursor,
            hunk.at_end_of_file,
            hunk.start_line_hint,
        )
        .map_err(|failure| match failure {
            MatchFailure::NotFound => PatchError::Mismatch {
                path: "note.txt".to_owned(),
                hunk: index + 1,
                patch_line: Some(hunk.header_line),
            },
            MatchFailure::Ambiguous {
                matches,
                first_match_line,
            } => PatchError::Ambiguous {
                path: "note.txt".to_owned(),
                hunk: index + 1,
                patch_line: Some(hunk.header_line),
                matches,
                first_match_line,
            },
        })?;
        let mut replacement = Vec::new();
        let mut original = position;
        for line in &hunk.lines {
            match line {
                HunkLine::Context(_) => {
                    if let Some(line) = lines.get(original) {
                        replacement.push(line.clone());
                    }
                    original += 1;
                }
                HunkLine::Remove(_) => original += 1,
                HunkLine::Add(value) => replacement.push(value.clone()),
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
                .filter(|line| match line {
                    HunkLine::Context(_) | HunkLine::Add(_) => true,
                    HunkLine::Remove(_) => false,
                })
                .count();
    }
    let mut output = lines.join("\n");
    if text.ends_with('\n') || !output.is_empty() {
        output.push('\n');
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex};

    use futures::future::BoxFuture;

    use super::*;
    use crate::contracts::{
        ExecutionEnvironment, WorkspaceDirectoryEntry, WorkspaceFileMetadata, WorkspaceFiles,
    };

    #[derive(Default)]
    struct MemoryFiles {
        files: Mutex<HashMap<PathBuf, Vec<u8>>>,
        directories: Mutex<HashSet<PathBuf>>,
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

        fn create_directory(&self, path: PathBuf) -> BoxFuture<'_, Result<(), AgentError>> {
            Box::pin(async move {
                self.directories
                    .lock()
                    .map_err(|_| AgentError::SessionStoreIo)?
                    .insert(path);
                Ok(())
            })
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
            unreadable_paths: Vec::new(),
            temporary_directory: root.path().join("tmp"),
        };
        (
            root,
            SandboxedFiles::new(memory.clone(), environment),
            memory,
        )
    }

    #[test]
    fn fuzzy_context_requires_a_unique_match() {
        let lines = split_text_lines("  hello  \n hello \n");
        let error = find_unique(&lines, &["hello"], 0, false, None).expect_err("ambiguous");
        assert_eq!(
            error,
            MatchFailure::Ambiguous {
                matches: 2,
                first_match_line: 1,
            }
        );
    }

    #[test]
    fn exact_match_wins_over_a_fuzzy_match_at_a_drifted_hint() {
        let lines = split_text_lines("hello\nother\n  hello  \n");
        assert_eq!(find_unique(&lines, &["hello"], 0, false, Some(2)), Ok(0));
        let lines = split_text_lines("first\nother\n  hello  \n");
        assert_eq!(find_unique(&lines, &["hello"], 0, false, Some(2)), Ok(2));
    }

    #[test]
    fn legacy_apply_preserves_fuzzy_context_whitespace() {
        let patch =
            parse("*** Begin Patch\n*** Update File: note.txt\n@@\n hello\n+world\n*** End Patch")
                .expect("parse");
        let FilePatch::Update { hunks, .. } = &patch.files[0] else {
            panic!("expected update");
        };
        let updated = apply_hunks("  hello  \n", hunks).expect("apply");
        assert_eq!(updated, "  hello  \nworld\n");
    }

    #[test]
    fn legacy_apply_rejects_ambiguous_fuzzy_context() {
        let patch =
            parse("*** Begin Patch\n*** Update File: note.txt\n@@\n hello\n+world\n*** End Patch")
                .expect("parse");
        let FilePatch::Update { hunks, .. } = &patch.files[0] else {
            panic!("expected update");
        };
        let error = apply_hunks("  hello  \n hello \n", hunks).expect_err("ambiguous");
        assert_eq!(error.code(), "patch.ambiguous");
    }

    #[tokio::test]
    async fn add_and_move_create_missing_parent_directories() {
        let (root, files, memory) = files();
        let nested = root.path().join("notes/scene/a.txt");
        let add = parse(&format!(
            "*** Begin Patch\n*** Add File: {}\n+one\n*** End Patch",
            nested.display()
        ))
        .expect("parse add");
        add.apply(&files).await.expect("apply add");
        assert!(files.read(nested.clone()).await.is_ok());
        {
            let directories = memory.directories.lock().expect("directories");
            assert!(directories.contains(&root.path().join("notes/scene")));
        }
        let moved = root.path().join("archive/2026/b.txt");
        let move_patch = parse(&format!(
            "*** Begin Patch\n*** Update File: {}\n*** Move to: {}\n@@\n one\n*** End Patch",
            nested.display(),
            moved.display()
        ))
        .expect("parse move");
        move_patch.apply(&files).await.expect("apply move");
        assert!(files.read(moved.clone()).await.is_ok());
        assert!(files.read(nested).await.is_err());
        assert!(
            memory
                .directories
                .lock()
                .expect("directories")
                .contains(&root.path().join("archive/2026"))
        );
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
    async fn legacy_apply_reports_missing_source_before_writing() {
        let (root, files, _) = files();
        let patch = parse(&format!(
            "*** Begin Patch\n*** Delete File: {}\n*** End Patch",
            root.path().join("missing.txt").display()
        ))
        .expect("parse");
        let error = patch.apply(&files).await.expect_err("missing source");
        assert!(matches!(
            error,
            PatchError::MissingFile { path } if path.ends_with("missing.txt")
        ));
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
    fn end_of_file_marker_and_fuzzy_whitespace_context_apply() {
        let patch = parse(
            "*** Begin Patch\n*** Update File: note.txt\n@@\n  hello  \n-world\n+openflow\n*** End of File\n*** End Patch",
        )
        .expect("parse");
        let FilePatch::Update { hunks, .. } = &patch.files[0] else {
            panic!("expected update");
        };
        let updated = apply_hunks_preserving("hello\nworld\n", "note.txt", hunks).expect("apply");
        assert_eq!(updated, "hello\nopenflow\n");
    }

    #[test]
    fn incomplete_patch_is_rejected() {
        assert!(parse("not a patch").is_err());
        assert!(parse("*** Begin Patch\n*** End Patch").is_err());
        assert!(parse("*** Begin Patch\n*** Add File: a\n+x\n").is_err());
    }

    struct ManagedHost {
        snapshots: HashMap<String, (Vec<u8>, String)>,
        checked_paths: Arc<Mutex<Vec<String>>>,
        read_paths: Arc<Mutex<Vec<String>>>,
        rejected_path: Option<String>,
    }

    impl ExecutionHost for ManagedHost {
        fn environment<'a>(
            &'a self,
            _request: ExecutionRequest,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<ExecutionEnvironment, AgentError>> {
            Box::pin(async { Err(AgentError::SandboxUnavailable) })
        }

        fn files<'a>(
            &'a self,
            _workspace: crate::contracts::WorkspaceId,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Arc<dyn WorkspaceFiles>, AgentError>> {
            Box::pin(async { Err(AgentError::SessionNotFound) })
        }

        fn check_managed_paths<'a>(
            &'a self,
            _request: ExecutionRequest,
            paths: Vec<String>,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<(), AgentError>> {
            let checked_paths = self.checked_paths.clone();
            let rejected_path = self.rejected_path.clone();
            Box::pin(async move {
                checked_paths
                    .lock()
                    .map_err(|_| AgentError::SessionStoreIo)?
                    .extend(paths.iter().cloned());
                if let Some(path) = rejected_path
                    && paths.iter().any(|candidate| candidate == &path)
                {
                    return Err(AgentError::InvalidCommand(format!(
                        "protected_path: {path}"
                    )));
                }
                Ok(())
            })
        }

        fn read_managed<'a>(
            &'a self,
            _request: ExecutionRequest,
            paths: Vec<String>,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Option<Vec<crate::contracts::ManagedFileSnapshot>>, AgentError>>
        {
            let snapshots = self.snapshots.clone();
            let read_paths = self.read_paths.clone();
            Box::pin(async move {
                read_paths
                    .lock()
                    .map_err(|_| AgentError::SessionStoreIo)?
                    .extend(paths.iter().cloned());
                Ok(Some(
                    paths
                        .into_iter()
                        .filter_map(|path| {
                            let (bytes, revision) = snapshots.get(&path)?;
                            Some(crate::contracts::ManagedFileSnapshot::new(
                                path,
                                bytes.clone(),
                                revision.clone(),
                            ))
                        })
                        .collect(),
                ))
            })
        }
    }

    fn managed_host(path: &str, bytes: &[u8]) -> ManagedHost {
        let mut snapshots = HashMap::new();
        snapshots.insert(path.to_owned(), (bytes.to_vec(), "rev-1".to_owned()));
        ManagedHost {
            snapshots,
            checked_paths: Arc::new(Mutex::new(Vec::new())),
            read_paths: Arc::new(Mutex::new(Vec::new())),
            rejected_path: None,
        }
    }

    fn execution_request() -> ExecutionRequest {
        ExecutionRequest::new(
            crate::contracts::WorkspaceId::new(),
            types::RunId::new(),
            crate::contracts::ToolScope::Main,
        )
    }

    async fn prepared_bytes(host: &ManagedHost, patch: &Patch) -> Vec<u8> {
        let prepared = patch
            .prepare(
                host,
                ExecutionRequest::new(
                    crate::contracts::WorkspaceId::new(),
                    types::RunId::new(),
                    crate::contracts::ToolScope::Main,
                ),
                types::CancellationToken::new(),
            )
            .await
            .expect("prepare")
            .expect("managed");
        match prepared.edits.first() {
            Some(crate::contracts::WorkspaceFileEdit::Replace { bytes, .. })
            | Some(crate::contracts::WorkspaceFileEdit::Move { bytes, .. }) => bytes.clone(),
            Some(crate::contracts::WorkspaceFileEdit::Create { bytes, .. }) => bytes.clone(),
            _ => Vec::new(),
        }
    }

    #[tokio::test]
    async fn preparation_preserves_crlf_and_local_line_endings() {
        let host = managed_host("a.txt", b"one\r\ntwo\r\n");
        let patch =
            parse("*** Begin Patch\n*** Update File: a.txt\n@@\n one\n-two\n+three\n*** End Patch")
                .expect("parse");
        assert_eq!(
            prepared_bytes(&host, &patch).await,
            b"one\r\nthree\r\n".to_vec()
        );
        let host = managed_host("a.txt", b"a\r\nb\n");
        let patch = parse("*** Begin Patch\n*** Update File: a.txt\n@@\n a\n+b\n*** End Patch")
            .expect("parse");
        assert_eq!(
            prepared_bytes(&host, &patch).await,
            b"a\r\nb\r\nb\n".to_vec()
        );
    }

    #[tokio::test]
    async fn preparation_preserves_bom_and_unterminated_eof() {
        let host = managed_host("a.txt", "\u{feff}one\ntwo\n".as_bytes());
        let patch =
            parse("*** Begin Patch\n*** Update File: a.txt\n@@\n one\n-two\n+three\n*** End Patch")
                .expect("parse");
        assert_eq!(
            prepared_bytes(&host, &patch).await,
            "\u{feff}one\nthree\n".as_bytes().to_vec()
        );
        let host = managed_host("a.txt", b"one\ntwo");
        let patch =
            parse("*** Begin Patch\n*** Update File: a.txt\n@@\n one\n-two\n+three\n*** End Patch")
                .expect("parse");
        assert_eq!(prepared_bytes(&host, &patch).await, b"one\nthree".to_vec());
    }

    #[tokio::test]
    async fn preparation_rejects_ambiguous_context() {
        let host = managed_host("a.txt", b"x\ny\nx\ny\n");
        let patch = parse("*** Begin Patch\n*** Update File: a.txt\n@@\n x\n-y\n+z\n*** End Patch")
            .expect("parse");
        assert!(
            patch
                .prepare(
                    &host,
                    ExecutionRequest::new(
                        crate::contracts::WorkspaceId::new(),
                        types::RunId::new(),
                        crate::contracts::ToolScope::Main,
                    ),
                    types::CancellationToken::new(),
                )
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn preparation_reads_before_edits_and_carries_revisions() {
        let host = managed_host("a.txt", b"old\n");
        let patch = parse(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** Delete File: b.txt\n*** End Patch",
        )
        .expect("parse");
        assert!(
            patch
                .prepare(
                    &host,
                    ExecutionRequest::new(
                        crate::contracts::WorkspaceId::new(),
                        types::RunId::new(),
                        crate::contracts::ToolScope::Main,
                    ),
                    types::CancellationToken::new(),
                )
                .await
                .is_err()
        );
        let host = managed_host("a.txt", b"old\n");
        let patch = parse("*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** End Patch")
            .expect("parse");
        let prepared = patch
            .prepare(
                &host,
                ExecutionRequest::new(
                    crate::contracts::WorkspaceId::new(),
                    types::RunId::new(),
                    crate::contracts::ToolScope::Main,
                ),
                types::CancellationToken::new(),
            )
            .await
            .expect("prepare")
            .expect("managed");
        assert_eq!(prepared.edits.len(), 1);
        assert_eq!(prepared.views.len(), 1);
    }

    #[tokio::test]
    async fn end_of_file_marker_anchors_duplicate_hunk_to_eof() {
        let host = managed_host("a.txt", b"x\ny\nmid\nx\ny\n");
        let patch = parse(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n x\n-y\n+z\n*** End of File\n*** End Patch",
        )
        .expect("parse");
        assert_eq!(
            prepared_bytes(&host, &patch).await,
            b"x\ny\nmid\nx\nz\n".to_vec()
        );
        let non_eof = managed_host("a.txt", b"x\ny\ntail\n");
        assert!(
            patch
                .prepare(
                    &non_eof,
                    ExecutionRequest::new(
                        crate::contracts::WorkspaceId::new(),
                        types::RunId::new(),
                        crate::contracts::ToolScope::Main,
                    ),
                    types::CancellationToken::new(),
                )
                .await
                .is_err()
        );
        assert!(parse("*** Begin Patch\n*** End of File\n*** End Patch").is_err());
    }

    #[test]
    fn same_patch_path_detects_in_place_move() {
        assert!(same_patch_path(Path::new("a.txt"), Path::new("a.txt")));
        assert!(same_patch_path(Path::new("./a.txt"), Path::new("a.txt")));
        assert!(same_patch_path(
            Path::new("sub/../a.txt"),
            Path::new("a.txt")
        ));
        assert!(!same_patch_path(Path::new("a.txt"), Path::new("b.txt")));
    }

    #[test]
    fn syntax_errors_report_actual_patch_line() {
        let error =
            parse("*** Begin Patch\n*** Update File: a.txt\n@@\n bad\n?oops\n*** End Patch")
                .expect_err("syntax");
        assert_eq!(
            error,
            PatchError::Syntax {
                line: Some(5),
                detail: "hunk 内容行必须以空格、+ 或 - 开头",
            }
        );
        let error = parse("*** Begin Patch\n*** Add File: a.txt\nno plus\n*** End Patch")
            .expect_err("syntax");
        assert_eq!(
            error,
            PatchError::Syntax {
                line: Some(3),
                detail: "Add File 的内容行必须以 + 开头",
            }
        );
        let error = parse("*** Begin Patch\n*** Add File: a.txt\n+x\n").expect_err("unterminated");
        assert_eq!(
            error,
            PatchError::Syntax {
                line: Some(3),
                detail: "缺少 *** End Patch",
            }
        );
        let error = parse("  \nnot a patch").expect_err("no begin");
        assert_eq!(error.code(), "patch.syntax");
        let error = parse(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n-a\n+b\n*** Update File: a.txt\n@@\n-c\n+d\n*** End Patch",
        )
        .expect_err("duplicate");
        assert_eq!(
            error,
            PatchError::DuplicateFile {
                path: "a.txt".to_owned(),
                line: Some(6),
            }
        );
    }

    #[test]
    fn multiple_hunks_under_one_file_header_apply_in_order() {
        let patch = parse(
            "*** Begin Patch\n*** Update File: note.txt\n@@\n one\n-two\n+three\n@@\n four\n-five\n+six\n*** End Patch",
        )
        .expect("parse");
        assert_eq!(patch.files.len(), 1);
        let FilePatch::Update { hunks, .. } = &patch.files[0] else {
            panic!("expected update");
        };
        let updated = apply_hunks_preserving("one\ntwo\nthree\nfour\nfive\n", "note.txt", hunks)
            .expect("apply");
        assert_eq!(updated, "one\nthree\nthree\nfour\nsix\n");
    }

    #[tokio::test]
    async fn preparation_reports_missing_decode_mismatch_and_ambiguous_details() {
        let request = || {
            ExecutionRequest::new(
                crate::contracts::WorkspaceId::new(),
                types::RunId::new(),
                crate::contracts::ToolScope::Main,
            )
        };
        let host = managed_host("other.txt", b"x\n");
        let patch =
            parse("*** Begin Patch\n*** Update File: missing.txt\n@@\n-x\n+y\n*** End Patch")
                .expect("parse");
        let error = patch
            .prepare(&host, request(), types::CancellationToken::new())
            .await
            .expect_err("missing");
        assert_eq!(
            error,
            PatchError::MissingFile {
                path: "missing.txt".to_owned(),
            }
        );
        let host = managed_host("bin.txt", &[0xff, 0xfe]);
        let patch = parse("*** Begin Patch\n*** Update File: bin.txt\n@@\n-x\n+y\n*** End Patch")
            .expect("parse");
        let error = patch
            .prepare(&host, request(), types::CancellationToken::new())
            .await
            .expect_err("decode");
        assert_eq!(
            error,
            PatchError::Decode {
                path: "bin.txt".to_owned(),
            }
        );
        let host = managed_host("a.txt", b"one\ntwo\n");
        let patch = parse(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n one\n-two\n+changed\n@@\n nonexistent\n-x\n+y\n*** End Patch",
        )
        .expect("parse");
        let error = patch
            .prepare(&host, request(), types::CancellationToken::new())
            .await
            .expect_err("mismatch");
        assert_eq!(
            error,
            PatchError::Mismatch {
                path: "a.txt".to_owned(),
                hunk: 2,
                patch_line: Some(7),
            }
        );
        let host = managed_host("a.txt", b"x\ny\nx\ny\n");
        let patch = parse("*** Begin Patch\n*** Update File: a.txt\n@@\n x\n-y\n+z\n*** End Patch")
            .expect("parse");
        let error = patch
            .prepare(&host, request(), types::CancellationToken::new())
            .await
            .expect_err("ambiguous");
        assert_eq!(
            error,
            PatchError::Ambiguous {
                path: "a.txt".to_owned(),
                hunk: 1,
                patch_line: Some(3),
                matches: 2,
                first_match_line: 1,
            }
        );
    }

    #[tokio::test]
    async fn preparation_checks_sources_and_destinations_before_reading() {
        let mut host = managed_host("a.txt", b"old\n");
        host.snapshots
            .insert("b.txt".to_owned(), (b"old\n".to_vec(), "rev-2".to_owned()));
        let patch = parse(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+new\n*** Add File: protected/new.txt\n+x\n*** Update File: b.txt\n*** Move to: moved/b.txt\n@@\n-old\n+new\n*** End Patch",
        )
        .expect("parse");
        let prepared = patch
            .prepare(
                &host,
                ExecutionRequest::new(
                    crate::contracts::WorkspaceId::new(),
                    types::RunId::new(),
                    crate::contracts::ToolScope::Main,
                ),
                types::CancellationToken::new(),
            )
            .await
            .expect("prepare")
            .expect("managed");
        assert_eq!(prepared.edits.len(), 3);
        assert_eq!(
            *host.checked_paths.lock().expect("checked"),
            vec![
                "a.txt".to_owned(),
                "b.txt".to_owned(),
                "moved/b.txt".to_owned(),
                "protected/new.txt".to_owned(),
            ]
        );
        assert_eq!(
            *host.read_paths.lock().expect("read"),
            vec!["a.txt".to_owned(), "b.txt".to_owned()]
        );
    }

    #[tokio::test]
    async fn ordered_delete_then_add_replaces_thirteen_files() {
        let mut host = managed_host("src/file-01.txt", b"old\n");
        for index in 2..=13 {
            host.snapshots.insert(
                format!("src/file-{index:02}.txt"),
                (b"old\n".to_vec(), "rev-1".to_owned()),
            );
        }
        let mut input = String::from("*** Begin Patch\n");
        for index in 1..=13 {
            input.push_str(&format!(
                "*** Delete File: src/file-{index:02}.txt\n*** Add File: src/file-{index:02}.txt\n+new {index:02}\n"
            ));
        }
        input.push_str("*** End Patch");
        let patch = parse(&input).expect("parse ordered replace");
        assert_eq!(patch.files.len(), 26);
        let prepared = patch
            .prepare(
                &host,
                ExecutionRequest::new(
                    crate::contracts::WorkspaceId::new(),
                    types::RunId::new(),
                    crate::contracts::ToolScope::Main,
                ),
                types::CancellationToken::new(),
            )
            .await
            .expect("prepare")
            .expect("managed");
        assert_eq!(prepared.edits.len(), 26);
        for index in 0..13 {
            let path = format!("src/file-{:02}.txt", index + 1);
            match prepared.edits.get(index * 2) {
                Some(WorkspaceFileEdit::Delete {
                    path: deleted,
                    base,
                    observed_revision,
                }) => {
                    assert_eq!(deleted, &path);
                    assert_eq!(base, &b"old\n".to_vec());
                    assert_eq!(observed_revision.as_str(), "rev-1");
                }
                other => panic!("expected delete at {}: {other:?}", index * 2),
            }
            let expected = format!("new {:02}\n", index + 1).into_bytes();
            match prepared.edits.get(index * 2 + 1) {
                Some(WorkspaceFileEdit::Create {
                    path: created,
                    bytes,
                }) => {
                    assert_eq!(created, &path);
                    assert_eq!(bytes, &expected);
                }
                other => panic!("expected create at {}: {other:?}", index * 2 + 1),
            }
        }
        assert!(
            parse(
                "*** Begin Patch\n*** Update File: a.txt\n*** Move to: ./a.txt\n@@\n-a\n+b\n*** End Patch"
            )
            .is_ok()
        );
    }

    #[tokio::test]
    async fn ordered_replace_requires_delete_baseline_in_legacy_apply() {
        let (root, files, _) = files();
        let target = root.path().join("a.txt");
        files
            .write(target.clone(), b"old\n".to_vec())
            .await
            .expect("seed");
        let replace = parse(
            "*** Begin Patch\n*** Delete File: a.txt\n*** Add File: a.txt\n+new\n*** End Patch",
        )
        .expect("parse replace");
        replace.apply(&files).await.expect("ordered replace");
        assert_eq!(
            files.read(target.clone()).await.expect("read"),
            b"new\n".to_vec()
        );
        let overwrite = parse("*** Begin Patch\n*** Add File: a.txt\n+unbaselined\n*** End Patch")
            .expect("parse add");
        assert!(matches!(
            overwrite.apply(&files).await,
            Err(PatchError::Path { .. })
        ));
        assert_eq!(
            files.read(target.clone()).await.expect("read"),
            b"new\n".to_vec()
        );
        let existing = root.path().join("b.txt");
        files
            .write(existing.clone(), b"keep\n".to_vec())
            .await
            .expect("seed target");
        let rename = parse(
            "*** Begin Patch\n*** Update File: a.txt\n*** Move to: b.txt\n@@\n-new\n+changed\n*** End Patch",
        )
        .expect("parse rename");
        assert!(matches!(
            rename.apply(&files).await,
            Err(PatchError::Path { .. })
        ));
        assert_eq!(files.read(target).await.expect("read"), b"new\n".to_vec());
        assert_eq!(
            files.read(existing).await.expect("read"),
            b"keep\n".to_vec()
        );
    }

    #[test]
    fn patch_rejects_duplicate_update_delete_collisions_and_rename_ambiguity() {
        let cases = [
            (
                "update then add",
                "*** Begin Patch\n*** Update File: a.txt\n@@\n-a\n+b\n*** Add File: a.txt\n+c\n*** End Patch",
                "a.txt",
                6,
            ),
            (
                "add then delete",
                "*** Begin Patch\n*** Add File: a.txt\n+a\n*** Delete File: a.txt\n*** End Patch",
                "a.txt",
                4,
            ),
            (
                "delete then update",
                "*** Begin Patch\n*** Delete File: a.txt\n*** Update File: a.txt\n@@\n-a\n+b\n*** End Patch",
                "a.txt",
                3,
            ),
            (
                "duplicate delete",
                "*** Begin Patch\n*** Delete File: a.txt\n*** Delete File: a.txt\n*** End Patch",
                "a.txt",
                3,
            ),
            (
                "duplicate update",
                "*** Begin Patch\n*** Update File: a.txt\n@@\n-a\n+b\n*** Update File: a.txt\n@@\n-b\n+c\n*** End Patch",
                "a.txt",
                6,
            ),
            (
                "second add after ordered replace",
                "*** Begin Patch\n*** Delete File: a.txt\n*** Add File: a.txt\n+one\n*** Add File: a.txt\n+two\n*** End Patch",
                "a.txt",
                5,
            ),
            (
                "delete after ordered replace",
                "*** Begin Patch\n*** Delete File: a.txt\n*** Add File: a.txt\n+one\n*** Delete File: a.txt\n*** End Patch",
                "a.txt",
                5,
            ),
            (
                "move target collides with update",
                "*** Begin Patch\n*** Update File: a.txt\n*** Move to: b.txt\n@@\n-a\n+b\n*** Update File: b.txt\n@@\n-b\n+c\n*** End Patch",
                "b.txt",
                7,
            ),
            (
                "move target collides with add",
                "*** Begin Patch\n*** Add File: b.txt\n+b\n*** Update File: a.txt\n*** Move to: b.txt\n@@\n-a\n+c\n*** End Patch",
                "b.txt",
                5,
            ),
            (
                "swap move ambiguity",
                "*** Begin Patch\n*** Update File: a.txt\n*** Move to: b.txt\n@@\n-a\n+b\n*** Update File: b.txt\n*** Move to: a.txt\n@@\n-b\n+a\n*** End Patch",
                "b.txt",
                7,
            ),
        ];
        for (name, input, path, line) in cases {
            let error = parse(input).expect_err(name);
            assert_eq!(
                error,
                PatchError::DuplicateFile {
                    path: path.to_owned(),
                    line: Some(line),
                },
                "{name}"
            );
        }
    }

    #[tokio::test]
    async fn absolute_in_project_update_and_move_keep_verified_paths_and_sanitize_errors() {
        let source = "/tmp/openflow-project/entities/hero.xml";
        let target = "/tmp/openflow-project/entities/hero-copy.xml";
        let request = || {
            ExecutionRequest::new(
                crate::contracts::WorkspaceId::new(),
                types::RunId::new(),
                crate::contracts::ToolScope::Main,
            )
        };
        let host = managed_host(source, b"old\n");
        let update = parse(&format!(
            "*** Begin Patch\n*** Update File: {source}\n@@\n-old\n+new\n*** End Patch"
        ))
        .expect("parse update");
        let prepared = update
            .prepare(&host, request(), types::CancellationToken::new())
            .await
            .expect("prepare update")
            .expect("managed update");
        match prepared.edits.first() {
            Some(WorkspaceFileEdit::Replace {
                path,
                base,
                observed_revision,
                bytes,
            }) => {
                assert_eq!(path.as_str(), source);
                assert_eq!(base, &b"old\n".to_vec());
                assert_eq!(observed_revision.as_str(), "rev-1");
                assert_eq!(bytes, &b"new\n".to_vec());
            }
            other => panic!("expected replace: {other:?}"),
        }
        let host = managed_host(source, b"old\n");
        let moved = parse(&format!(
            "*** Begin Patch\n*** Update File: {source}\n*** Move to: {target}\n@@\n-old\n+new\n*** End Patch"
        ))
        .expect("parse move");
        let prepared = moved
            .prepare(&host, request(), types::CancellationToken::new())
            .await
            .expect("prepare move")
            .expect("managed move");
        match prepared.edits.first() {
            Some(WorkspaceFileEdit::Move {
                from,
                to,
                base,
                observed_revision,
                bytes,
            }) => {
                assert_eq!(from.as_str(), source);
                assert_eq!(to.as_str(), target);
                assert_eq!(base, &b"old\n".to_vec());
                assert_eq!(observed_revision.as_str(), "rev-1");
                assert_eq!(bytes, &b"new\n".to_vec());
            }
            other => panic!("expected move: {other:?}"),
        }
        let host = managed_host(source, b"old\n");
        let mismatch = parse(&format!(
            "*** Begin Patch\n*** Update File: {source}\n@@\n-missing\n+new\n*** End Patch"
        ))
        .expect("parse mismatch");
        let error = mismatch
            .prepare(&host, request(), types::CancellationToken::new())
            .await
            .expect_err("mismatch");
        match &error {
            PatchError::Mismatch { path, .. } => assert_eq!(path.as_str(), "<absolute path>"),
            other => panic!("expected mismatch: {other:?}"),
        }
        assert!(!format!("{error:?}").contains("/tmp/openflow-project"));

        let host = managed_host(source, b"old\n");
        let move_mismatch = parse(&format!(
            "*** Begin Patch\n*** Update File: {source}\n*** Move to: {target}\n@@\n-missing\n+new\n*** End Patch"
        ))
        .expect("parse move mismatch");
        let error = move_mismatch
            .prepare(&host, request(), types::CancellationToken::new())
            .await
            .expect_err("move mismatch");
        match &error {
            PatchError::Mismatch { path, .. } => assert_eq!(path.as_str(), "<absolute path>"),
            other => panic!("expected move mismatch: {other:?}"),
        }
        assert!(!format!("{error:?}").contains("/tmp/openflow-project"));
    }

    #[tokio::test]
    async fn preparation_rejects_protected_path_before_any_read() {
        let mut host = managed_host("a.txt", b"old\n");
        host.rejected_path = Some(".agent/session.jsonl".to_owned());
        let patch = parse(
            "*** Begin Patch\n*** Add File: .agent/session.jsonl\n+secret\n*** Update File: a.txt\n@@\n-old\n+new\n*** End Patch",
        )
        .expect("parse");
        let error = patch
            .prepare(
                &host,
                ExecutionRequest::new(
                    crate::contracts::WorkspaceId::new(),
                    types::RunId::new(),
                    crate::contracts::ToolScope::Main,
                ),
                types::CancellationToken::new(),
            )
            .await
            .expect_err("protected");
        assert_eq!(
            error,
            PatchError::Host(AgentError::InvalidCommand(
                "protected_path: .agent/session.jsonl".to_owned()
            ))
        );
        assert!(host.read_paths.lock().expect("read").is_empty());
    }

    #[test]
    fn apply_hunks_pure_add_at_eof_without_trailing_newline_inserts_separator() {
        let patch = parse(
            "*** Begin Patch\n*** Update File: note.txt\n@@\n+second\n*** End of File\n*** End Patch",
        )
        .expect("parse");
        let FilePatch::Update { hunks, .. } = &patch.files[0] else {
            panic!("expected update");
        };
        let updated = apply_hunks_preserving("first", "note.txt", hunks).expect("apply");
        assert_eq!(updated, "first\nsecond");
    }

    #[tokio::test]
    async fn preparation_builds_update_diff_with_gap_and_line_numbers() {
        let old = (1..=18)
            .map(|index| format!("line{index}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let host = managed_host("a.txt", old.as_bytes());
        let patch = parse(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n-line2\n+changed2\n@@\n-line15\n+changed15\n*** End Patch",
        )
        .expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert_eq!(view.path, "a.txt");
        assert_eq!(view.change, PatchFileChange::Updated);
        assert_eq!(view.moved_from, None);
        assert_eq!(view.additions, 2);
        assert_eq!(view.deletions, 2);
        assert_eq!(view.omitted_lines, 0);
        assert!(!view.binary);
        let actual = view
            .diff
            .iter()
            .map(|line| (line.kind, line.line, line.text.as_str(), line.skipped))
            .collect::<Vec<_>>();
        let expected = vec![
            (PatchDiffLineKind::Context, Some(1), "line1", 0),
            (PatchDiffLineKind::Removed, Some(2), "line2", 0),
            (PatchDiffLineKind::Added, Some(2), "changed2", 0),
            (PatchDiffLineKind::Context, Some(3), "line3", 0),
            (PatchDiffLineKind::Context, Some(4), "line4", 0),
            (PatchDiffLineKind::Context, Some(5), "line5", 0),
            (PatchDiffLineKind::Gap, None, "", 6),
            (PatchDiffLineKind::Context, Some(12), "line12", 0),
            (PatchDiffLineKind::Context, Some(13), "line13", 0),
            (PatchDiffLineKind::Context, Some(14), "line14", 0),
            (PatchDiffLineKind::Removed, Some(15), "line15", 0),
            (PatchDiffLineKind::Added, Some(15), "changed15", 0),
            (PatchDiffLineKind::Context, Some(16), "line16", 0),
            (PatchDiffLineKind::Context, Some(17), "line17", 0),
            (PatchDiffLineKind::Context, Some(18), "line18", 0),
        ];
        assert_eq!(actual, expected);
    }

    #[tokio::test]
    async fn preparation_diff_gaps_span_file_without_trailing_newline() {
        let old = (1..=12)
            .map(|index| format!("line{index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let host = managed_host("a.txt", old.as_bytes());
        let patch = parse(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n line4\n-line5\n+changed5\n line6\n*** End Patch",
        )
        .expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert_eq!(view.additions, 1);
        assert_eq!(view.deletions, 1);
        assert_eq!(
            view.diff
                .iter()
                .map(|line| (line.kind, line.line, line.text.as_str(), line.skipped))
                .collect::<Vec<_>>(),
            vec![
                (PatchDiffLineKind::Gap, None, "", 1),
                (PatchDiffLineKind::Context, Some(2), "line2", 0),
                (PatchDiffLineKind::Context, Some(3), "line3", 0),
                (PatchDiffLineKind::Context, Some(4), "line4", 0),
                (PatchDiffLineKind::Removed, Some(5), "line5", 0),
                (PatchDiffLineKind::Added, Some(5), "changed5", 0),
                (PatchDiffLineKind::Context, Some(6), "line6", 0),
                (PatchDiffLineKind::Context, Some(7), "line7", 0),
                (PatchDiffLineKind::Context, Some(8), "line8", 0),
                (PatchDiffLineKind::Gap, None, "", 4),
            ]
        );
    }

    #[tokio::test]
    async fn preparation_builds_added_diff_with_numbered_lines() {
        let host = managed_host("unused.txt", b"");
        let patch =
            parse("*** Begin Patch\n*** Add File: notes/new.txt\n+one\n+  two\n*** End Patch")
                .expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert_eq!(view.path, "notes/new.txt");
        assert_eq!(view.change, PatchFileChange::Added);
        assert_eq!(view.additions, 2);
        assert_eq!(view.deletions, 0);
        assert!(view.moved_from.is_none());
        assert_eq!(
            view.diff
                .iter()
                .map(|line| (line.kind, line.line, line.text.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (PatchDiffLineKind::Added, Some(1), "one"),
                (PatchDiffLineKind::Added, Some(2), "  two"),
            ]
        );
    }

    #[tokio::test]
    async fn preparation_builds_deleted_diff_from_base_text() {
        let host = managed_host("notes.txt", b"one\n\ttwo\n");
        let patch =
            parse("*** Begin Patch\n*** Delete File: notes.txt\n*** End Patch").expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert_eq!(view.change, PatchFileChange::Deleted);
        assert_eq!(view.additions, 0);
        assert_eq!(view.deletions, 2);
        assert!(!view.binary);
        assert_eq!(
            view.diff
                .iter()
                .map(|line| (line.kind, line.line, line.text.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (PatchDiffLineKind::Removed, Some(1), "one"),
                (PatchDiffLineKind::Removed, Some(2), "\ttwo"),
            ]
        );
        let host = managed_host("empty.txt", b"");
        let patch =
            parse("*** Begin Patch\n*** Delete File: empty.txt\n*** End Patch").expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert_eq!(view.additions, 0);
        assert_eq!(view.deletions, 1);
        assert!(view.diff.is_empty());
    }

    #[tokio::test]
    async fn preparation_marks_moved_file_and_uses_real_diff() {
        let host = managed_host("a.txt", b"one\ntwo\n");
        let patch = parse(
            "*** Begin Patch\n*** Update File: a.txt\n*** Move to: b.txt\n@@\n-one\n+changed\n*** End Patch",
        )
        .expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert_eq!(view.path, "b.txt");
        assert_eq!(view.change, PatchFileChange::Moved);
        assert_eq!(view.moved_from.as_deref(), Some("a.txt"));
        assert_eq!(view.additions, 1);
        assert_eq!(view.deletions, 1);
        assert_eq!(
            view.diff
                .iter()
                .map(|line| (line.kind, line.line, line.text.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (PatchDiffLineKind::Removed, Some(1), "one"),
                (PatchDiffLineKind::Added, Some(1), "changed"),
                (PatchDiffLineKind::Context, Some(2), "two"),
            ]
        );
        let host = managed_host("a.txt", b"one\ntwo\n");
        let patch = parse(
            "*** Begin Patch\n*** Update File: a.txt\n*** Move to: ./a.txt\n@@\n-one\n+changed\n*** End Patch",
        )
        .expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert_eq!(view.change, PatchFileChange::Updated);
        assert_eq!(view.moved_from, None);
    }

    #[tokio::test]
    async fn preparation_caps_diff_lines_and_clips_long_lines() {
        let long = "界".repeat(MAX_DIFF_LINE_CHARS + 25);
        let host = managed_host("a.txt", b"old\n");
        let patch = parse(&format!(
            "*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+{long}\n*** End Patch"
        ))
        .expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        let added = view
            .diff
            .iter()
            .find(|line| line.kind == PatchDiffLineKind::Added)
            .expect("added line");
        assert_eq!(added.text.chars().count(), MAX_DIFF_LINE_CHARS);
        assert!(added.text.ends_with('…'));
        assert_eq!(view.omitted_lines, 0);

        let mut input = String::from("*** Begin Patch\n*** Add File: big.txt\n");
        for index in 0..450 {
            input.push_str(&format!("+line {index}\n"));
        }
        input.push_str("*** End Patch");
        let patch = parse(&input).expect("parse");
        let host = managed_host("unused.txt", b"");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert_eq!(view.additions, 450);
        assert_eq!(view.diff.len(), MAX_DIFF_LINES_PER_FILE);
        assert_eq!(view.omitted_lines, 50);
    }

    #[tokio::test]
    async fn preparation_shares_line_cap_across_approval_files() {
        let mut input = String::from("*** Begin Patch\n");
        for file in 0..6 {
            input.push_str(&format!("*** Add File: file{file}.txt\n"));
            for line in 0..500 {
                input.push_str(&format!("+file {file} line {line}\n"));
            }
        }
        input.push_str("*** End Patch");
        let patch = parse(&input).expect("parse");
        let host = managed_host("unused.txt", b"");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        assert_eq!(prepared.views.len(), 6);
        for view in &prepared.views[..5] {
            assert_eq!(view.diff.len(), MAX_DIFF_LINES_PER_FILE);
            assert_eq!(view.omitted_lines, 100);
        }
        assert!(prepared.views[5].diff.is_empty());
        assert_eq!(prepared.views[5].omitted_lines, 500);
    }

    #[tokio::test]
    async fn preparation_marks_binary_delete_without_text_diff() {
        let host = managed_host("bin.dat", &[0xff, 0xfe, 0x00]);
        let patch =
            parse("*** Begin Patch\n*** Delete File: bin.dat\n*** End Patch").expect("parse");
        let prepared = patch
            .prepare(&host, execution_request(), types::CancellationToken::new())
            .await
            .expect("prepare")
            .expect("managed");
        let view = &prepared.views[0];
        assert!(view.binary);
        assert!(view.diff.is_empty());
        assert_eq!(view.change, PatchFileChange::Deleted);
        assert_eq!(view.additions, 0);
        assert_eq!(view.deletions, 1);
        assert_eq!(view.omitted_lines, 0);
    }

    #[test]
    fn hunk_views_use_unnumbered_lines_and_gaps_between_hunks() {
        let patch = parse(
            "*** Begin Patch\n*** Update File: note.txt\n@@\n one\n-two\n+three\n@@\n four\n+five\n*** End Patch",
        )
        .expect("parse");
        let views = patch.views();
        assert_eq!(views.len(), 1);
        let view = &views[0];
        assert_eq!(view.change, PatchFileChange::Updated);
        assert_eq!(view.additions, 2);
        assert_eq!(view.deletions, 1);
        assert_eq!(
            view.diff
                .iter()
                .map(|line| (line.kind, line.line, line.text.as_str(), line.skipped))
                .collect::<Vec<_>>(),
            vec![
                (PatchDiffLineKind::Context, None, "one", 0),
                (PatchDiffLineKind::Removed, None, "two", 0),
                (PatchDiffLineKind::Added, None, "three", 0),
                (PatchDiffLineKind::Gap, None, "", 0),
                (PatchDiffLineKind::Context, None, "four", 0),
                (PatchDiffLineKind::Added, None, "five", 0),
            ]
        );
    }
}
