use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::contracts::{
    AgentError, ExecutionHost, ExecutionRequest, PatchFileView, WorkspaceFileEdit,
};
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
    pub at_end_of_file: bool,
    pub start_line_hint: Option<usize>,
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

    pub(crate) async fn prepare(
        &self,
        host: &dyn ExecutionHost,
        request: ExecutionRequest,
        cancel: types::CancellationToken,
    ) -> Result<Option<PreparedPatch>, AgentError> {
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
        let Some(snapshots) = host.read_managed(request, paths, cancel).await? else {
            return Ok(None);
        };
        let mut snapshots = snapshots
            .into_iter()
            .map(|snapshot| (snapshot.path().to_owned(), snapshot))
            .collect::<HashMap<_, _>>();
        let mut edits = Vec::new();
        for file in &self.files {
            match file {
                FilePatch::Add { path, lines } => {
                    edits.push(WorkspaceFileEdit::Create {
                        path: path.display().to_string(),
                        bytes: added_bytes(lines),
                    });
                }
                FilePatch::Update { path, hunks } => {
                    let snapshot = take_snapshot(&mut snapshots, path)?;
                    let text = decoded(snapshot.bytes())?;
                    let updated = apply_hunks_preserving(&text, hunks)?;
                    edits.push(WorkspaceFileEdit::Replace {
                        path: path.display().to_string(),
                        base: snapshot.bytes().to_vec(),
                        observed_revision: snapshot.revision().to_owned(),
                        bytes: updated.into_bytes(),
                    });
                }
                FilePatch::Delete { path } => {
                    let snapshot = take_snapshot(&mut snapshots, path)?;
                    edits.push(WorkspaceFileEdit::Delete {
                        path: path.display().to_string(),
                        base: snapshot.bytes().to_vec(),
                        observed_revision: snapshot.revision().to_owned(),
                    });
                }
                FilePatch::Move { from, to, hunks } => {
                    let snapshot = take_snapshot(&mut snapshots, from)?;
                    let text = decoded(snapshot.bytes())?;
                    let updated = apply_hunks_preserving(&text, hunks)?;
                    if same_patch_path(from, to) {
                        edits.push(WorkspaceFileEdit::Replace {
                            path: from.display().to_string(),
                            base: snapshot.bytes().to_vec(),
                            observed_revision: snapshot.revision().to_owned(),
                            bytes: updated.into_bytes(),
                        });
                    } else {
                        edits.push(WorkspaceFileEdit::Move {
                            from: from.display().to_string(),
                            to: to.display().to_string(),
                            base: snapshot.bytes().to_vec(),
                            observed_revision: snapshot.revision().to_owned(),
                            bytes: updated.into_bytes(),
                        });
                    }
                }
            }
        }
        Ok(Some(PreparedPatch {
            edits,
            views: self.views(),
        }))
    }

    pub(crate) async fn apply(&self, files: &SandboxedFiles) -> Result<(), AgentError> {
        enum PlannedOperation {
            Write { path: PathBuf, bytes: Vec<u8> },
            Delete { path: PathBuf },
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
                    let original = files.read(path.clone()).await?;
                    let text = String::from_utf8(original)
                        .map_err(|_| AgentError::InvalidCommand("patch".to_owned()))?;
                    let updated = apply_hunks_preserving(&text, hunks)?;
                    operations.push(PlannedOperation::Write {
                        path: path.clone(),
                        bytes: updated.into_bytes(),
                    });
                }
                FilePatch::Delete { path } => {
                    operations.push(PlannedOperation::Delete { path: path.clone() });
                }
                FilePatch::Move { from, to, hunks } => {
                    let original = files.read(from.clone()).await?;
                    let text = String::from_utf8(original)
                        .map_err(|_| AgentError::InvalidCommand("patch".to_owned()))?;
                    let updated = apply_hunks_preserving(&text, hunks)?;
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
                        files.create_directory(parent.to_path_buf()).await?;
                    }
                    files.write(path, bytes).await?;
                }
                PlannedOperation::Delete { path } => {
                    files.remove_file(path).await?;
                }
            }
        }
        Ok(())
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
    let (range, _) = header.trim_start().split_once("@@")?;
    let after_minus = range.trim().strip_prefix('-')?;
    let digits = after_minus
        .split(|character: char| !character.is_ascii_digit())
        .next()?;
    if digits.is_empty() {
        return None;
    }
    let line_number = digits.parse::<usize>().ok()?;
    Some(line_number.saturating_sub(1))
}

pub(crate) fn parse(input: &str) -> Result<Patch, AgentError> {
    let lines = input.lines();
    let mut patch = Patch::default();
    let mut started = false;
    let mut ended = false;
    let mut current: Option<FilePatch> = None;
    for line in lines {
        if line.trim() == "*** Begin Patch" {
            started = true;
            continue;
        }
        if line.trim() == "*** End Patch" {
            ended = true;
            break;
        }
        if line.trim_start().starts_with("*** Environment ID:") {
            continue;
        }
        if line == "*** End of File" {
            let Some(current) = current.as_mut() else {
                return Err(invalid());
            };
            match current {
                FilePatch::Update { hunks, .. } | FilePatch::Move { hunks, .. } => {
                    let Some(hunk) = hunks.last_mut() else {
                        return Err(invalid());
                    };
                    hunk.at_end_of_file = true;
                }
                FilePatch::Add { .. } | FilePatch::Delete { .. } => return Err(invalid()),
            }
            continue;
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
        if let Some(rest) = line.strip_prefix("@@") {
            let Some(current) = current.as_mut() else {
                return Err(invalid());
            };
            let start_line_hint = parse_hunk_start_line(rest);
            match current {
                FilePatch::Update { hunks, .. } | FilePatch::Move { hunks, .. } => {
                    hunks.push(Hunk {
                        lines: Vec::new(),
                        at_end_of_file: false,
                        start_line_hint,
                    });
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

fn take_snapshot(
    snapshots: &mut HashMap<String, crate::contracts::ManagedFileSnapshot>,
    path: &Path,
) -> Result<crate::contracts::ManagedFileSnapshot, AgentError> {
    snapshots
        .remove(&path.display().to_string())
        .ok_or_else(invalid)
}

fn added_bytes(lines: &[String]) -> Vec<u8> {
    let mut content = lines.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    content.into_bytes()
}

fn decoded(bytes: &[u8]) -> Result<String, AgentError> {
    String::from_utf8(bytes.to_vec()).map_err(|_| invalid())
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

fn apply_hunks_preserving(text: &str, hunks: &[Hunk]) -> Result<String, AgentError> {
    let has_byte_order_mark = text.starts_with('\u{feff}');
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let ends_with_newline = body.ends_with('\n');
    let mut lines = split_text_lines(body);
    let mut cursor = 0usize;
    for hunk in hunks {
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
        )?;
        let replacement = replacement_lines(&lines, position, old.len(), hunk);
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

fn find_unique_with_mode<L: PatchLine>(
    lines: &[L],
    expected: &[&str],
    from: usize,
    mode: LineMatchMode,
) -> Result<Option<usize>, AgentError> {
    let max_position = lines.len().saturating_sub(expected.len());
    if from > max_position {
        return Ok(None);
    }
    let mut found = None;
    for position in from..=max_position {
        if matches_at(lines, expected, position, mode) {
            if found.is_some() {
                return Err(invalid());
            }
            found = Some(position);
        }
    }
    Ok(found)
}

fn find_unique<L: PatchLine>(
    lines: &[L],
    expected: &[&str],
    from: usize,
    at_end_of_file: bool,
    start_line_hint: Option<usize>,
) -> Result<usize, AgentError> {
    if expected.is_empty() {
        return Ok(if at_end_of_file {
            lines.len()
        } else {
            start_line_hint.unwrap_or(from).max(from).min(lines.len())
        });
    }
    if lines.len() < expected.len() {
        return Err(invalid());
    }
    if at_end_of_file {
        let eof_position = lines.len() - expected.len();
        if eof_position < from {
            return Err(invalid());
        }
        for mode in LINE_MATCH_MODES {
            if matches_at(lines, expected, eof_position, mode) {
                return Ok(eof_position);
            }
        }
        return Err(invalid());
    }
    if let Some(hint) = start_line_hint {
        let hinted_start = hint.max(from);
        if hinted_start.saturating_add(expected.len()) <= lines.len() {
            for mode in LINE_MATCH_MODES {
                if matches_at(lines, expected, hinted_start, mode) {
                    return Ok(hinted_start);
                }
            }
            for mode in LINE_MATCH_MODES {
                if let Some(position) = find_unique_with_mode(lines, expected, hinted_start, mode)?
                {
                    return Ok(position);
                }
            }
        }
    }
    for mode in LINE_MATCH_MODES {
        if let Some(position) = find_unique_with_mode(lines, expected, from, mode)? {
            return Ok(position);
        }
    }
    Err(invalid())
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
        let position = find_unique(
            &lines,
            &old,
            cursor,
            hunk.at_end_of_file,
            hunk.start_line_hint,
        )?;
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

fn invalid() -> AgentError {
    AgentError::InvalidCommand("patch".to_owned())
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
        assert_eq!(error, invalid());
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
        assert_eq!(error, invalid());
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
        let updated = apply_hunks_preserving("hello\nworld\n", hunks).expect("apply");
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

        fn read_managed<'a>(
            &'a self,
            _request: ExecutionRequest,
            paths: Vec<String>,
            _cancel: types::CancellationToken,
        ) -> BoxFuture<'a, Result<Option<Vec<crate::contracts::ManagedFileSnapshot>>, AgentError>>
        {
            let snapshots = self.snapshots.clone();
            Box::pin(async move {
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
        ManagedHost { snapshots }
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
}
