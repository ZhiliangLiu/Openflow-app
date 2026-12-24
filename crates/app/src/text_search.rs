use std::collections::VecDeque;

use types::CancellationToken;
use workspace::WriteMode;

use crate::tasks::TaskDescriptor;
use crate::*;

const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 20 * 1024 * 1024;
const MAX_DIRECTORIES: usize = 1000;
const MAX_FILES: usize = 1000;
const MAX_MATCHES: usize = 500;
const MAX_READ_ERRORS: usize = 5;

const BINARY_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "avif", "ico", "tif", "tiff", "pdf", "mp3", "mp4",
    "wav", "flac", "ogg", "m4a", "m4v", "webm", "mov", "avi", "mkv", "zip", "rar", "7z", "gz",
    "tar", "exe", "dll", "bin", "wasm", "woff", "woff2", "ttf", "otf", "sqlite", "db", "doc",
    "docx", "xls", "xlsx", "ppt", "pptx", "psd", "apng", "svg",
];

impl AppHandle {
    pub fn search_project_text(
        &self,
        request: TextSearchRequest,
    ) -> Result<TaskHandle<TextSearchReport>, AppError> {
        self.state().available()?;
        if request.query.is_empty() {
            return Err(app_error("app.invalid_search_query"));
        }
        let (project_id, workspace) = {
            let state = self.state();
            let project = state.project()?;
            (project.id, project.workspace.clone())
        };
        let registration = self.register_task_with(
            TaskId::new(),
            Some(project_id),
            TaskState::Queued,
            TaskDescriptor::new(TaskType::TextSearch).named(request.query.clone()),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        self.0.runtime.spawn(async move {
            if cancel.is_cancelled()
                || !app.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                let report = empty_search_report(true, false);
                app.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
                drop(result_tx.send(Ok(report)));
                return;
            }
            let report = search_project(
                &app,
                &workspace,
                project_id,
                &task_id,
                execution_id,
                &request,
                &cancel,
            )
            .await;
            let terminal = if report.cancelled {
                TaskState::Cancelled
            } else {
                TaskState::Succeeded
            };
            app.finish_task_execution(&task_id, execution_id, terminal);
            logging::info!(
                task_id = %task_id,
                files = report.scanned_files,
                matches = report.total_matches,
                truncated = report.truncated,
                cancelled = report.cancelled,
                "app.project_text_search_finished"
            );
            drop(result_tx.send(Ok(report)));
        });
        Ok(handle)
    }

    pub fn replace_project_text(
        &self,
        request: TextReplaceRequest,
    ) -> Result<TaskHandle<TextReplaceReport>, AppError> {
        self.state().available()?;
        if request.query.is_empty() {
            return Err(app_error("app.invalid_search_query"));
        }
        let (project_id, workspace) = {
            let state = self.state();
            let project = state.project()?;
            (project.id, project.workspace.clone())
        };
        let registration = self.register_task_with(
            TaskId::new(),
            Some(project_id),
            TaskState::Queued,
            TaskDescriptor::new(TaskType::TextReplace).named(request.query.clone()),
            None,
        );
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let handle = self.make_task_handle(&registration, result_rx);
        let task_id = registration.task_id.clone();
        let execution_id = registration.execution_id;
        let cancel = registration.cancel.clone();
        let app = self.clone();
        self.0.runtime.spawn(async move {
            if cancel.is_cancelled()
                || !app.update_task_state(&task_id, execution_id, TaskState::Running, None)
            {
                let report = cancelled_replace_report(&request);
                app.finish_task_execution(&task_id, execution_id, TaskState::Cancelled);
                drop(result_tx.send(Ok(report)));
                return;
            }
            let report = replace_project(
                &app,
                &workspace,
                project_id,
                &task_id,
                execution_id,
                &request,
                &cancel,
            )
            .await;
            let terminal = if report.stopped {
                TaskState::Cancelled
            } else {
                TaskState::Succeeded
            };
            app.finish_task_execution(&task_id, execution_id, terminal);
            logging::info!(
                task_id = %task_id,
                files = report.replaced_files,
                matches = report.replaced_matches,
                stopped = report.stopped,
                "app.project_text_replace_finished"
            );
            drop(result_tx.send(Ok(report)));
        });
        Ok(handle)
    }
}

async fn search_project(
    app: &AppHandle,
    workspace: &Workspace,
    project_id: u64,
    task_id: &TaskId,
    execution_id: u64,
    request: &TextSearchRequest,
    cancel: &CancellationToken,
) -> TextSearchReport {
    let mut report = empty_search_report(false, false);
    let mut directories = VecDeque::new();
    match WorkspacePath::parse("") {
        Ok(root) => directories.push_back(root),
        Err(_) => return report,
    }
    let mut text_bytes = 0usize;
    while let Some(directory) = directories.pop_front() {
        if cancel.is_cancelled() || !project_is_current(app, project_id) {
            report.cancelled = true;
            break;
        }
        if report.listed_directories >= MAX_DIRECTORIES {
            report.truncated = true;
            report.limit_reached = Some(TextSearchLimit::DirectoryCap);
            break;
        }
        report.listed_directories += 1;
        let mut entries = match workspace.list(&directory).await {
            Ok(entries) => entries,
            Err(WorkspaceError::Cancelled) => {
                report.cancelled = true;
                break;
            }
            Err(error) => {
                record_read_error(&mut report, directory.clone(), error);
                continue;
            }
        };
        entries.sort_by(|left, right| left.path().as_str().cmp(right.path().as_str()));
        for entry in entries {
            if cancel.is_cancelled() || !project_is_current(app, project_id) {
                report.cancelled = true;
                break;
            }
            let path = entry.path().clone();
            if entry.entry_type() == EntryType::Directory {
                if path
                    .as_str()
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name.eq_ignore_ascii_case(".agent"))
                {
                    continue;
                }
                directories.push_back(path);
                continue;
            }
            if is_binary_extension(&path) {
                report.skipped_binary += 1;
                continue;
            }
            if report.inspected_files >= MAX_FILES {
                report.truncated = true;
                report.limit_reached = Some(TextSearchLimit::FileCap);
                break;
            }
            report.inspected_files += 1;
            let snapshot = match workspace.read_limited(&path, MAX_FILE_BYTES, cancel).await {
                Ok(snapshot) => snapshot,
                Err(WorkspaceError::FileTooLarge) => {
                    report.skipped_large += 1;
                    continue;
                }
                Err(WorkspaceError::Cancelled) => {
                    report.cancelled = true;
                    break;
                }
                Err(error) => {
                    record_read_error(&mut report, path, error);
                    continue;
                }
            };
            let (bytes, file_revision) = snapshot.into_parts();
            if is_canvas_bytes(&path, &bytes) {
                report.skipped_canvas += 1;
                continue;
            }
            let (text, encoding) = match crate::documents::decode_text_bytes(&bytes) {
                Ok(decoded) => decoded,
                Err(_) => {
                    report.skipped_binary += 1;
                    continue;
                }
            };
            if text_bytes.saturating_add(text.len()) > MAX_TEXT_BYTES {
                report.truncated = true;
                report.limit_reached = Some(TextSearchLimit::BytesCap);
                break;
            }
            text_bytes += text.len();
            report.scanned_files += 1;
            let remaining = MAX_MATCHES.saturating_sub(report.total_matches);
            if remaining == 0 {
                report.truncated = true;
                report.limit_reached = Some(TextSearchLimit::MatchCap);
                break;
            }
            let (matches, exceeded) =
                find_matches(&text, &request.query, request.case_sensitive, remaining);
            if matches.is_empty() {
                continue;
            }
            report.total_matches += matches.len();
            report.files.push(TextSearchFileResult {
                path,
                revision: file_revision,
                encoding,
                matches,
                exceeded_cap: exceeded,
            });
            if report.total_matches >= MAX_MATCHES {
                report.truncated = true;
                report.limit_reached = Some(TextSearchLimit::MatchCap);
                break;
            }
        }
        if report.cancelled || report.limit_reached.is_some() {
            break;
        }
        app.update_task_progress(
            task_id,
            execution_id,
            TaskProgress::new(task_id.clone())
                .with_stage(StageCode::from_static("app.text_search")),
        );
    }
    report
}

async fn replace_project(
    app: &AppHandle,
    workspace: &Workspace,
    project_id: u64,
    task_id: &TaskId,
    execution_id: u64,
    request: &TextReplaceRequest,
    cancel: &CancellationToken,
) -> TextReplaceReport {
    let mut report = TextReplaceReport {
        files: Vec::with_capacity(request.files.len()),
        replaced_files: 0,
        replaced_matches: 0,
        stopped: false,
    };
    for (index, file) in request.files.iter().enumerate() {
        if cancel.is_cancelled() || !project_is_current(app, project_id) {
            report.stopped = true;
            report.files.push(TextReplaceFileReport {
                path: file.path.clone(),
                outcome: ReplaceFileOutcome::NotProcessed,
            });
            for remaining in &request.files[index + 1..] {
                report.files.push(TextReplaceFileReport {
                    path: remaining.path.clone(),
                    outcome: ReplaceFileOutcome::NotProcessed,
                });
            }
            return report;
        }
        let outcome = replace_one(app, workspace, project_id, file, request).await;
        match &outcome {
            ReplaceFileOutcome::Replaced { count, .. } => {
                report.replaced_files += 1;
                report.replaced_matches += count;
            }
            ReplaceFileOutcome::SkippedMismatch
            | ReplaceFileOutcome::SkippedConflict { .. }
            | ReplaceFileOutcome::Failed(_)
            | ReplaceFileOutcome::NotProcessed => {}
        }
        report.files.push(TextReplaceFileReport {
            path: file.path.clone(),
            outcome,
        });
        let _ = app.update_task_progress(
            task_id,
            execution_id,
            TaskProgress::new(task_id.clone())
                .with_stage(StageCode::from_static("app.text_replace")),
        );
    }
    report
}

async fn replace_one(
    app: &AppHandle,
    workspace: &Workspace,
    project_id: u64,
    file: &TextReplaceFile,
    request: &TextReplaceRequest,
) -> ReplaceFileOutcome {
    if is_binary_extension(&file.path) || file.exceeded_cap || file.expected_matches.is_empty() {
        return ReplaceFileOutcome::Failed(app_error("app.replace_mismatch"));
    }
    let mut ordered = file.expected_matches.clone();
    ordered.sort_by_key(|item| item.match_range.start);
    if !valid_ranges(&ordered) {
        return ReplaceFileOutcome::Failed(app_error("app.replace_mismatch"));
    }
    let guard = app.lock_document_for_replace(&file.path).await;
    let snapshot = match workspace
        .read_limited(&file.path, 20 * 1024 * 1024, &CancellationToken::new())
        .await
    {
        Ok(snapshot) => snapshot,
        Err(WorkspaceError::NotFound) => {
            return ReplaceFileOutcome::SkippedConflict {
                current_revision: None,
            };
        }
        Err(WorkspaceError::Conflict) => {
            return ReplaceFileOutcome::SkippedConflict {
                current_revision: None,
            };
        }
        Err(error) => return ReplaceFileOutcome::Failed(error.into()),
    };
    let entry = snapshot.entry_key().clone();
    let (bytes, revision) = snapshot.into_parts();
    if revision != file.expected_revision {
        return ReplaceFileOutcome::SkippedConflict {
            current_revision: Some(revision),
        };
    }
    if is_canvas_bytes(&file.path, &bytes) {
        return ReplaceFileOutcome::Failed(app_error("app.replace_mismatch"));
    }
    let (text, encoding) = match crate::documents::decode_text_bytes(&bytes) {
        Ok(decoded) => decoded,
        Err(_) => return ReplaceFileOutcome::SkippedMismatch,
    };
    for expected in &ordered {
        let range = expected.match_range.clone();
        if range.end > text.len()
            || !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.end)
            || text[range.clone()] != expected.expected_text
        {
            return ReplaceFileOutcome::SkippedMismatch;
        }
    }
    let mut replaced = String::new();
    let mut cursor = 0usize;
    for expected in &ordered {
        replaced.push_str(&text[cursor..expected.match_range.start]);
        replaced.push_str(&request.replacement);
        cursor = expected.match_range.end;
    }
    replaced.push_str(&text[cursor..]);
    let bytes = crate::documents::encode_text_bytes(&replaced, encoding);
    match workspace
        .write_checked(
            &file.path,
            &bytes,
            WriteMode::Overwrite {
                expected: Some(file.expected_revision.clone()),
            },
            &entry,
        )
        .await
    {
        Ok(revision) => {
            app.notify_open_document_replaced(project_id, &file.path, revision.clone());
            drop(guard);
            ReplaceFileOutcome::Replaced {
                count: ordered.len(),
                revision,
            }
        }
        Err(WorkspaceError::Conflict) | Err(WorkspaceError::AlreadyExists) => {
            let current = workspace
                .read(&file.path, &CancellationToken::new())
                .await
                .ok()
                .map(|snapshot| snapshot.into_parts().1);
            drop(guard);
            ReplaceFileOutcome::SkippedConflict {
                current_revision: current,
            }
        }
        Err(error) => {
            drop(guard);
            ReplaceFileOutcome::Failed(error.into())
        }
    }
}

fn valid_ranges(matches: &[TextReplaceExpectedMatch]) -> bool {
    let mut previous_end = 0usize;
    for expected in matches {
        if expected.match_range.start >= expected.match_range.end
            || expected.match_range.start < previous_end
        {
            return false;
        }
        previous_end = expected.match_range.end;
    }
    true
}

fn find_matches(
    text: &str,
    query: &str,
    case_sensitive: bool,
    limit: usize,
) -> (Vec<TextSearchMatch>, bool) {
    let ranges = if case_sensitive {
        literal_ranges(text, query, limit + 1)
    } else {
        folded_ranges(text, query, limit + 1)
    };
    let exceeded = ranges.len() > limit;
    let mut matches = Vec::new();
    let mut line = 1usize;
    let mut line_start = 0usize;
    let mut scanned = 0usize;
    for (start, end) in ranges.into_iter().take(limit) {
        while let Some(newline) = text[scanned..start].find('\n') {
            line += 1;
            line_start = scanned + newline + 1;
            scanned = line_start;
        }
        scanned = start;
        let column = text[line_start..start].chars().count() + 1;
        matches.push(TextSearchMatch {
            line,
            column,
            match_range: start..end,
            snippet: snippet(text, start, end),
        });
    }
    (matches, exceeded)
}

fn literal_ranges(text: &str, query: &str, limit: usize) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut cursor = 0usize;
    while ranges.len() < limit {
        let Some(found) = text[cursor..].find(query) else {
            break;
        };
        let start = cursor + found;
        let end = start + query.len();
        ranges.push((start, end));
        cursor = end.max(start + 1);
    }
    ranges
}

fn folded_ranges(text: &str, query: &str, limit: usize) -> Vec<(usize, usize)> {
    let lowered_query = query.to_lowercase();
    if lowered_query.is_empty() {
        return Vec::new();
    }
    let mut lowered = String::new();
    let mut map: Vec<(usize, usize)> = Vec::new();
    for (start, character) in text.char_indices() {
        let end = start + character.len_utf8();
        for folded in character.to_lowercase() {
            lowered.push(folded);
            for _ in 0..folded.len_utf8() {
                map.push((start, end));
            }
        }
    }
    let mut ranges = Vec::new();
    let mut cursor = 0usize;
    while ranges.len() < limit && cursor < lowered.len() {
        let Some(found) = lowered[cursor..].find(&lowered_query) else {
            break;
        };
        let start = cursor + found;
        let end = start + lowered_query.len();
        let Some(first) = map.get(start) else {
            break;
        };
        let Some(last) = map.get(end.saturating_sub(1)) else {
            break;
        };
        let original_start = first.0;
        let original_end = last.1;
        ranges.push((original_start, original_end));
        cursor = end.max(start + 1);
        while let Some(entry) = map.get(cursor) {
            if entry.0 >= original_end {
                break;
            }
            cursor += 1;
        }
    }
    ranges
}

fn snippet(text: &str, start: usize, end: usize) -> TextMatchSnippet {
    let line_start = text[..start]
        .rfind('\n')
        .map(|index| index + 1)
        .unwrap_or(0);
    let line_end = text[end..]
        .find('\n')
        .map(|index| end + index)
        .unwrap_or(text.len());
    let before_start = text[line_start..start]
        .char_indices()
        .rev()
        .nth(59)
        .map(|(index, _)| line_start + index)
        .unwrap_or(line_start);
    let after_end = text[end..line_end]
        .char_indices()
        .nth(99)
        .map(|(index, _)| end + index)
        .unwrap_or(line_end);
    let mut before = text[before_start..start].to_owned();
    if before_start > line_start {
        before.insert(0, '…');
    }
    let mut after = text[end..after_end].trim_end_matches('\r').to_owned();
    if after_end < line_end {
        after.push('…');
    }
    TextMatchSnippet {
        before,
        matched: text[start..end].to_owned(),
        after,
    }
}

fn empty_search_report(cancelled: bool, truncated: bool) -> TextSearchReport {
    TextSearchReport {
        files: Vec::new(),
        scanned_files: 0,
        total_matches: 0,
        skipped_binary: 0,
        skipped_large: 0,
        skipped_canvas: 0,
        read_failures: 0,
        read_errors: Vec::new(),
        truncated,
        limit_reached: None,
        cancelled,
        listed_directories: 0,
        inspected_files: 0,
    }
}

fn cancelled_replace_report(request: &TextReplaceRequest) -> TextReplaceReport {
    TextReplaceReport {
        files: request
            .files
            .iter()
            .map(|file| TextReplaceFileReport {
                path: file.path.clone(),
                outcome: ReplaceFileOutcome::NotProcessed,
            })
            .collect(),
        replaced_files: 0,
        replaced_matches: 0,
        stopped: true,
    }
}

fn record_read_error(report: &mut TextSearchReport, path: WorkspacePath, error: WorkspaceError) {
    report.read_failures += 1;
    if report.read_errors.len() < MAX_READ_ERRORS {
        report.read_errors.push(TextSearchReadError {
            path,
            error: error.into(),
        });
    }
}

pub fn is_binary_extension(path: &WorkspacePath) -> bool {
    let Some((_, extension)) = path.as_str().rsplit_once('.') else {
        return false;
    };
    BINARY_EXTENSIONS
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

fn is_canvas_bytes(path: &WorkspacePath, bytes: &[u8]) -> bool {
    path.as_str().to_ascii_lowercase().ends_with(".json")
        && canvas::CanvasDocument::parse(bytes).is_ok()
}

fn project_is_current(app: &AppHandle, project_id: u64) -> bool {
    app.state()
        .project
        .as_ref()
        .is_some_and(|project| project.id == project_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_ranges_do_not_overlap_on_unicode_case_expansion() {
        let text = "\u{0130}\u{0130}\u{0130}";
        let query = "\u{0307}i";
        let ranges = folded_ranges(text, query, 10);
        assert_eq!(ranges, vec![(0, 4)]);
        let (matches, exceeded) = find_matches(text, query, false, 10);
        assert!(!exceeded);
        let expected: Vec<TextReplaceExpectedMatch> = matches
            .iter()
            .map(|item| {
                TextReplaceExpectedMatch::new(
                    item.match_range(),
                    text[item.match_range()].to_owned(),
                )
            })
            .collect();
        assert!(valid_ranges(&expected));
    }
}
