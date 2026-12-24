use std::collections::HashSet;
use std::fs::{File, Metadata, OpenOptions};
use std::io::Read;
use std::path::Path;
use std::sync::Weak;

use plugins::{
    CallContext, HostFuture, PluginError, PluginErrorCode, WorkspaceReadPort, WorkspaceTextChunk,
};

use crate::{AppHandle, Shared};

pub(crate) const MAX_WORKSPACE_FILE_BYTES: u64 = 1024 * 1024;
pub(crate) const MAX_WORKSPACE_CHUNK_BYTES: u32 = 65_536;

const DEFAULT_SENSITIVE_WORKSPACE_PATTERNS: &[&str] = &[
    ".env",
    ".env.*",
    "*.pem",
    "*.key",
    "*.p12",
    "*.pfx",
    "id_rsa*",
    "id_ed25519*",
    ".npmrc",
    ".pypirc",
    ".netrc",
    "credentials*",
    "secrets*",
    ".aws/**",
    ".ssh/**",
];

pub(crate) fn default_sensitive_workspace_patterns() -> &'static [&'static str] {
    DEFAULT_SENSITIVE_WORKSPACE_PATTERNS
}

pub(crate) fn read_workspace_text_checked(
    root: &Path,
    protected_canvases: &HashSet<String>,
    extra_sensitive_patterns: &[String],
    path: &str,
    offset: u64,
    max_bytes: u32,
) -> Result<WorkspaceTextChunk, PluginError> {
    if max_bytes == 0 || max_bytes > MAX_WORKSPACE_CHUNK_BYTES {
        return Err(invalid_input());
    }
    let normalized = normalize_relative_path(path)?;
    if has_protected_segment(&normalized)
        || crate::adapters::execution_host::is_protected_agent_path(&normalized, protected_canvases)
    {
        return Err(permission_denied());
    }
    if is_sensitive_path(&normalized, extra_sensitive_patterns) {
        return Err(permission_denied());
    }
    let (file, metadata) = open_checked(root, &normalized)?;
    if metadata.len() > MAX_WORKSPACE_FILE_BYTES {
        return Err(resource_limit());
    }
    let mut bytes = Vec::new();
    let mut limited = file.take(MAX_WORKSPACE_FILE_BYTES + 1);
    limited.read_to_end(&mut bytes).map_err(map_io_error)?;
    if bytes.len() as u64 > MAX_WORKSPACE_FILE_BYTES {
        return Err(resource_limit());
    }
    if bytes.contains(&0) {
        return Err(invalid_input());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid_input())?;
    let total = bytes.len();
    if offset > total as u64 {
        return Err(invalid_input());
    }
    if offset == total as u64 {
        return Ok(WorkspaceTextChunk {
            text: String::new(),
            next_offset: None,
            truncated: false,
        });
    }
    let start = offset as usize;
    if !text.is_char_boundary(start) {
        return Err(invalid_input());
    }
    let mut end = (start + max_bytes as usize).min(total);
    if end < total {
        while end > start && !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == start {
            end = start + 1;
            while end < total && !text.is_char_boundary(end) {
                end += 1;
            }
        }
    }
    let truncated = end < total;
    Ok(WorkspaceTextChunk {
        text: text[start..end].to_owned(),
        next_offset: truncated.then_some(end as u64),
        truncated,
    })
}

fn normalize_relative_path(path: &str) -> Result<String, PluginError> {
    if path.is_empty()
        || path.contains('\\')
        || path.contains('\0')
        || path.starts_with('/')
        || has_windows_drive_prefix(path)
    {
        return Err(invalid_input());
    }
    let mut segments = Vec::new();
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(invalid_input());
        }
        segments.push(segment);
    }
    Ok(segments.join("/"))
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn has_protected_segment(normalized: &str) -> bool {
    normalized.split('/').any(|segment| {
        segment.eq_ignore_ascii_case(".openflow")
            || segment.eq_ignore_ascii_case(".agent")
            || segment.eq_ignore_ascii_case(".git")
    })
}

fn is_sensitive_path(normalized: &str, extra_sensitive_patterns: &[String]) -> bool {
    let segments: Vec<&str> = normalized.split('/').collect();
    default_sensitive_workspace_patterns()
        .iter()
        .map(|pattern| *pattern)
        .chain(extra_sensitive_patterns.iter().map(String::as_str))
        .any(|pattern| pattern_matches_path(pattern, &segments))
}

fn pattern_matches_path(pattern: &str, path_segments: &[&str]) -> bool {
    let normalized = pattern.trim().replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    if trimmed.is_empty() {
        return false;
    }
    let pattern_segments: Vec<&str> = trimmed.split('/').collect();
    if pattern_segments.len() == 1 {
        return path_segments
            .iter()
            .any(|segment| glob_match(pattern_segments[0], segment));
    }
    (0..path_segments.len()).any(|start| match_segments(&pattern_segments, &path_segments[start..]))
}

fn match_segments(pattern: &[&str], path: &[&str]) -> bool {
    let mut visited = vec![vec![false; path.len() + 1]; pattern.len() + 1];
    let mut stack = vec![(0usize, 0usize)];
    visited[0][0] = true;
    while let Some((pattern_index, path_index)) = stack.pop() {
        if pattern_index == pattern.len() {
            if path_index == path.len() {
                return true;
            }
            continue;
        }
        if pattern[pattern_index] == "**" {
            for skip in path_index..=path.len() {
                if !visited[pattern_index + 1][skip] {
                    visited[pattern_index + 1][skip] = true;
                    stack.push((pattern_index + 1, skip));
                }
            }
        } else if path_index < path.len()
            && glob_match(pattern[pattern_index], path[path_index])
            && !visited[pattern_index + 1][path_index + 1]
        {
            visited[pattern_index + 1][path_index + 1] = true;
            stack.push((pattern_index + 1, path_index + 1));
        }
    }
    false
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let mut pattern_index = 0;
    let mut text_index = 0;
    let mut star_pattern = None;
    let mut star_text = 0;
    while text_index < text.len() {
        if pattern_index < pattern.len()
            && (pattern[pattern_index] == '?'
                || pattern[pattern_index].eq_ignore_ascii_case(&text[text_index]))
        {
            pattern_index += 1;
            text_index += 1;
        } else if pattern_index < pattern.len() && pattern[pattern_index] == '*' {
            star_pattern = Some(pattern_index);
            pattern_index += 1;
            star_text = text_index;
        } else if let Some(star) = star_pattern {
            pattern_index = star + 1;
            star_text += 1;
            text_index = star_text;
        } else {
            return false;
        }
    }
    while pattern_index < pattern.len() && pattern[pattern_index] == '*' {
        pattern_index += 1;
    }
    pattern_index == pattern.len()
}

fn open_checked(root: &Path, normalized: &str) -> Result<(File, Metadata), PluginError> {
    let mut current = root.to_path_buf();
    let segments: Vec<&str> = normalized.split('/').collect();
    let mut target_metadata = None;
    for (index, segment) in segments.iter().enumerate() {
        current.push(segment);
        let metadata = std::fs::symlink_metadata(&current).map_err(map_io_error)?;
        if metadata.file_type().is_symlink() {
            return Err(permission_denied());
        }
        if index + 1 == segments.len() {
            if !metadata.is_file() {
                return Err(invalid_input());
            }
            if metadata.len() > MAX_WORKSPACE_FILE_BYTES {
                return Err(resource_limit());
            }
            target_metadata = Some(metadata);
        } else if !metadata.is_dir() {
            return Err(invalid_input());
        }
    }
    let target_metadata = target_metadata.ok_or_else(invalid_input)?;
    let canonical_root = std::fs::canonicalize(root).map_err(map_io_error)?;
    let parent = current.parent().ok_or_else(invalid_input)?;
    let canonical_parent = std::fs::canonicalize(parent).map_err(map_io_error)?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(permission_denied());
    }
    // No direct libc/rustix dependency: verify identity after open instead of O_NOFOLLOW.
    let file = OpenOptions::new()
        .read(true)
        .open(&current)
        .map_err(map_io_error)?;
    let opened_metadata = file.metadata().map_err(map_io_error)?;
    if !opened_metadata.is_file() {
        return Err(invalid_input());
    }
    if opened_metadata.len() > MAX_WORKSPACE_FILE_BYTES {
        return Err(resource_limit());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened_metadata.dev() != target_metadata.dev()
            || opened_metadata.ino() != target_metadata.ino()
        {
            return Err(permission_denied());
        }
    }
    #[cfg(not(unix))]
    let _ = &target_metadata;
    Ok((file, opened_metadata))
}

fn map_io_error(error: std::io::Error) -> PluginError {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => permission_denied(),
        _ => invalid_input(),
    }
}

fn invalid_input() -> PluginError {
    PluginError::new(PluginErrorCode::InvalidInput)
}

fn permission_denied() -> PluginError {
    PluginError::new(PluginErrorCode::PermissionDenied)
}

fn resource_limit() -> PluginError {
    PluginError::new(PluginErrorCode::ResourceLimit)
}

pub(crate) struct AppWorkspaceReadPort {
    handle: Weak<Shared>,
}

impl AppWorkspaceReadPort {
    pub(crate) fn new(handle: Weak<Shared>) -> Self {
        Self { handle }
    }
}

impl WorkspaceReadPort for AppWorkspaceReadPort {
    fn read_text(
        &self,
        call: &CallContext,
        path: &str,
        offset: u64,
        max_bytes: u32,
    ) -> HostFuture<'_, WorkspaceTextChunk> {
        let handle = self.handle.upgrade();
        let call = call.clone();
        let path = path.to_owned();
        Box::pin(async move {
            call.check()?;
            let handle = handle
                .map(AppHandle)
                .ok_or_else(|| PluginError::new(PluginErrorCode::StaleHandle))?;
            let (root, workspace) = {
                let state = handle.state();
                state
                    .available()
                    .map_err(|_| PluginError::new(PluginErrorCode::Cancelled))?;
                let project = state
                    .project()
                    .map_err(|_| PluginError::new(PluginErrorCode::CapabilityUnavailable))?;
                (project.root.path().to_path_buf(), project.workspace.clone())
            };
            let protected_canvases = crate::adapters::execution_host::collect_canvas_paths(
                &workspace,
                call.cancellation(),
            )
            .await
            .map_err(|error| match error {
                agent::AgentError::Cancelled => PluginError::new(PluginErrorCode::Cancelled),
                _ => PluginError::new(PluginErrorCode::CapabilityUnavailable),
            })?;
            let chunk = read_workspace_text_checked(
                &root,
                &protected_canvases,
                &[],
                &path,
                offset,
                max_bytes,
            )?;
            call.check()?;
            Ok(chunk)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::{TempDir, tempdir};

    fn temp_root() -> TempDir {
        tempdir().expect("tempdir")
    }

    fn write_file(root: &Path, relative: &str, bytes: &[u8]) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(path, bytes).expect("write");
    }

    fn read(
        root: &Path,
        protected: &HashSet<String>,
        extra: &[String],
        path: &str,
        offset: u64,
        max_bytes: u32,
    ) -> Result<WorkspaceTextChunk, PluginError> {
        read_workspace_text_checked(root, protected, extra, path, offset, max_bytes)
    }

    #[test]
    fn rejects_protected_internal_segments_case_insensitively() {
        let temp = temp_root();
        let root = temp.path();
        let empty = HashSet::new();
        for path in [
            ".openflow/sessions/session-1.jsonl",
            ".openflow/plugin-audit/sessions/session-1/events.jsonl",
            ".agent/skills/example.md",
            ".git/config",
            ".OpenFlow/settings.json",
            "nested/.AGENT/data",
            "nested/.Git/HEAD",
        ] {
            let error = read(root, &empty, &[], path, 0, 1024).expect_err(path);
            assert_eq!(error.code(), PluginErrorCode::PermissionDenied, "{path}");
        }
    }

    #[test]
    fn rejects_default_and_extra_sensitive_files() {
        let temp = temp_root();
        let root = temp.path();
        let empty = HashSet::new();
        for path in [
            ".env",
            ".env.local",
            "foo.pem",
            "cert.KEY",
            "id_rsa",
            "nested/.ssh/config",
            ".AWS/credentials",
            "credentials.json",
            "secrets/notes.txt",
            ".npmrc",
            ".pypirc",
            ".netrc",
            "bundle.p12",
            "bundle.pfx",
            "id_ed25519.pub",
        ] {
            let error = read(root, &empty, &[], path, 0, 1024).expect_err(path);
            assert_eq!(error.code(), PluginErrorCode::PermissionDenied, "{path}");
        }
        let extra = vec!["*.secret".to_owned(), "private/**".to_owned()];
        for path in ["notes/data.secret", "private/readme.txt"] {
            let error = read(root, &empty, &extra, path, 0, 1024).expect_err(path);
            assert_eq!(error.code(), PluginErrorCode::PermissionDenied, "{path}");
        }
    }

    #[test]
    fn rejects_traversal_and_malformed_paths() {
        let temp = temp_root();
        let root = temp.path();
        let empty = HashSet::new();
        for path in [
            "",
            "/etc/passwd",
            "a\\b",
            "a/../b",
            "a/./b",
            "./a",
            "../a",
            "a//b",
            "a/",
            "C:/secret",
            "C:secret",
            "bad\0name",
        ] {
            let error = read(root, &empty, &[], path, 0, 1024).expect_err(path);
            assert_eq!(error.code(), PluginErrorCode::InvalidInput, "{path:?}");
        }
    }

    #[test]
    fn rejects_protected_canvas_paths() {
        let temp = temp_root();
        let root = temp.path();
        write_file(root, "canvases/main/canvas.json", b"{}");
        let protected = HashSet::from(["canvases/main/canvas.json".to_owned()]);
        let error = read(root, &protected, &[], "canvases/main/canvas.json", 0, 1024)
            .expect_err("protected canvas");
        assert_eq!(error.code(), PluginErrorCode::PermissionDenied);
    }

    #[test]
    fn rejects_invalid_chunk_limits_and_oversized_files() {
        let temp = temp_root();
        let root = temp.path();
        let empty = HashSet::new();
        write_file(root, "notes.txt", b"ok");
        for max_bytes in [0, MAX_WORKSPACE_CHUNK_BYTES + 1] {
            let error =
                read(root, &empty, &[], "notes.txt", 0, max_bytes).expect_err("chunk limit");
            assert_eq!(error.code(), PluginErrorCode::InvalidInput);
        }
        write_file(
            root,
            "large.txt",
            &vec![b'a'; MAX_WORKSPACE_FILE_BYTES as usize + 1],
        );
        let error = read(root, &empty, &[], "large.txt", 0, 1024).expect_err("oversized");
        assert_eq!(error.code(), PluginErrorCode::ResourceLimit);
    }

    #[test]
    fn rejects_non_regular_and_invalid_utf8_files() {
        let temp = temp_root();
        let root = temp.path();
        let empty = HashSet::new();
        fs::create_dir_all(root.join("folder")).expect("folder");
        let directory = read(root, &empty, &[], "folder", 0, 1024).expect_err("directory");
        assert_eq!(directory.code(), PluginErrorCode::InvalidInput);
        write_file(root, "binary.bin", &[0xff, 0xfe, 0xfd]);
        let binary = read(root, &empty, &[], "binary.bin", 0, 1024).expect_err("binary");
        assert_eq!(binary.code(), PluginErrorCode::InvalidInput);
        write_file(root, "nul.txt", b"a\0b");
        let nul = read(root, &empty, &[], "nul.txt", 0, 1024).expect_err("nul");
        assert_eq!(nul.code(), PluginErrorCode::InvalidInput);
    }

    #[test]
    fn reads_multibyte_text_in_utf8_boundary_chunks() {
        let temp = temp_root();
        let root = temp.path();
        let empty = HashSet::new();
        write_file(root, "notes.txt", "aébc".as_bytes());
        let first = read(root, &empty, &[], "notes.txt", 0, 2).expect("first");
        assert_eq!(first.text, "a");
        assert_eq!(first.next_offset, Some(1));
        assert!(first.truncated);
        let second = read(root, &empty, &[], "notes.txt", 1, 2).expect("second");
        assert_eq!(second.text, "é");
        assert_eq!(second.next_offset, Some(3));
        assert!(second.truncated);
        let third = read(root, &empty, &[], "notes.txt", 3, 2).expect("third");
        assert_eq!(third.text, "bc");
        assert_eq!(third.next_offset, None);
        assert!(!third.truncated);
        let at_end = read(root, &empty, &[], "notes.txt", 5, 2).expect("at end");
        assert_eq!(at_end.text, "");
        assert_eq!(at_end.next_offset, None);
        assert!(!at_end.truncated);
        let past_end = read(root, &empty, &[], "notes.txt", 6, 2).expect_err("past end");
        assert_eq!(past_end.code(), PluginErrorCode::InvalidInput);
        let mid_char = read(root, &empty, &[], "notes.txt", 2, 2).expect_err("mid char");
        assert_eq!(mid_char.code(), PluginErrorCode::InvalidInput);

        let content = "aé😀bc".repeat(64);
        write_file(root, "long.txt", content.as_bytes());
        let mut collected = String::new();
        let mut offset = 0;
        loop {
            let chunk = read(root, &empty, &[], "long.txt", offset, 7).expect("chunk");
            collected.push_str(&chunk.text);
            match chunk.next_offset {
                Some(next) => {
                    assert!(next > offset);
                    assert!(chunk.truncated);
                    offset = next;
                }
                None => {
                    assert!(!chunk.truncated);
                    break;
                }
            }
        }
        assert_eq!(collected, content);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_files_and_directories() {
        use std::os::unix::fs::symlink;
        let temp = temp_root();
        let root = temp.path();
        let empty = HashSet::new();
        write_file(root, "real.txt", b"safe");
        write_file(root, "real/nested.txt", b"safe");
        symlink("real.txt", root.join("link.txt")).expect("file symlink");
        symlink("real", root.join("linkdir")).expect("dir symlink");
        let file = read(root, &empty, &[], "link.txt", 0, 1024).expect_err("file symlink");
        assert_eq!(file.code(), PluginErrorCode::PermissionDenied);
        let directory =
            read(root, &empty, &[], "linkdir/nested.txt", 0, 1024).expect_err("dir symlink");
        assert_eq!(directory.code(), PluginErrorCode::PermissionDenied);
    }

    #[test]
    fn glob_match_treats_question_mark_as_single_unicode_scalar() {
        assert!(glob_match("a?c", "a中c"));
        assert!(glob_match("文档?.md", "文档甲.md"));
        assert!(!glob_match("a?c", "a中文c"));
        assert!(!glob_match("a???c", "a中c"));
    }

    #[test]
    fn match_segments_handles_multiple_double_stars_without_exponential_backtracking() {
        let pattern = vec![
            "**",
            "**",
            "**",
            "**",
            "**",
            "**",
            "**",
            "**",
            "**",
            "**",
            "missing.rs",
        ];
        let path = vec![
            "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p",
        ];
        assert!(!match_segments(&pattern, &path));
        let matching_pattern = vec!["**", "c", "**", "h", "**", "p"];
        assert!(match_segments(&matching_pattern, &path));
    }
}
