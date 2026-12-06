use std::fmt;

use crate::error::WorkspaceError;

const MAX_PATH_BYTES: usize = 4096;
const MAX_SEGMENT_BYTES: usize = 255;

const RESERVED_DEVICE_NAMES: [&str; 25] = [
    "con", "prn", "aux", "nul", "clock$", "conin$", "conout$", "com1", "com2", "com3", "com4",
    "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7",
    "lpt8", "lpt9",
];

const RESERVED_DEVICE_NAMES_WITH_SUPERSCRIPT: [&str; 6] =
    ["com¹", "com²", "com³", "lpt¹", "lpt²", "lpt³"];

pub(crate) fn is_valid_segment(segment: &str) -> bool {
    if segment.is_empty() || segment.len() > MAX_SEGMENT_BYTES {
        return false;
    }
    if segment == "." || segment == ".." {
        return false;
    }
    if let Some(last) = segment.chars().next_back()
        && (last == '.' || last == ' ')
    {
        return false;
    }
    for character in segment.chars() {
        if character.is_control() {
            return false;
        }
        match character {
            '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' => return false,
            _ => {}
        }
    }
    !is_reserved_device_name(segment)
}

fn is_reserved_device_name(segment: &str) -> bool {
    let base = segment.split('.').next().unwrap_or(segment);
    let ascii_lower = base.to_ascii_lowercase();
    if RESERVED_DEVICE_NAMES.contains(&ascii_lower.as_str()) {
        return true;
    }
    RESERVED_DEVICE_NAMES_WITH_SUPERSCRIPT.contains(&ascii_lower.as_str())
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, PartialOrd, Ord)]
pub struct WorkspacePath(String);

impl WorkspacePath {
    pub fn parse(text: &str) -> Result<Self, WorkspaceError> {
        if text.is_empty() {
            return Ok(Self(String::new()));
        }
        if text.len() > MAX_PATH_BYTES {
            return Err(WorkspaceError::InvalidPath);
        }
        for segment in text.split('/') {
            if !is_valid_segment(segment) {
                return Err(WorkspaceError::InvalidPath);
            }
        }
        Ok(Self(text.to_owned()))
    }

    pub(crate) fn root() -> Self {
        Self(String::new())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn join(&self, segment: &str) -> Result<Self, WorkspaceError> {
        if !is_valid_segment(segment) {
            return Err(WorkspaceError::InvalidPath);
        }
        let text = if self.0.is_empty() {
            segment.to_owned()
        } else {
            format!("{}/{}", self.0, segment)
        };
        if text.len() > MAX_PATH_BYTES {
            return Err(WorkspaceError::InvalidPath);
        }
        Ok(Self(text))
    }

    pub fn parent(&self) -> Option<Self> {
        if self.0.is_empty() {
            return None;
        }
        match self.0.rsplit_once('/') {
            Some((parent, _)) => Some(Self(parent.to_owned())),
            None => Some(Self(String::new())),
        }
    }

    pub(crate) fn segments(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.0.split('/').filter(|segment| !segment.is_empty())
    }

    pub(crate) fn leaf(&self) -> Option<&str> {
        if self.0.is_empty() {
            return None;
        }
        self.0.rsplit('/').next()
    }

    pub(crate) fn is_ancestor_or_equal(&self, other: &Self) -> bool {
        if self.0.is_empty() || self.0 == other.0 {
            return true;
        }
        other.0.starts_with(&self.0) && other.0.as_bytes().get(self.0.len()) == Some(&b'/')
    }

    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        self.is_ancestor_or_equal(other) || other.is_ancestor_or_equal(self)
    }
}

impl fmt::Display for WorkspacePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_paths_and_root_semantics() {
        assert_eq!(
            WorkspacePath::parse("画布/文件.json")
                .expect("valid")
                .as_str(),
            "画布/文件.json"
        );
        assert_eq!(WorkspacePath::parse("").expect("root").as_str(), "");
        assert_eq!(
            WorkspacePath::parse("a/b")
                .expect("path")
                .parent()
                .expect("parent")
                .as_str(),
            "a"
        );
        assert_eq!(
            WorkspacePath::parse("a")
                .expect("path")
                .parent()
                .expect("parent")
                .as_str(),
            ""
        );
        assert!(WorkspacePath::parse("").expect("root").parent().is_none());
        assert_eq!(
            WorkspacePath::parse("a")
                .expect("path")
                .join("b")
                .expect("join")
                .as_str(),
            "a/b"
        );
        assert_eq!(
            WorkspacePath::parse("")
                .expect("root")
                .join("b")
                .expect("join")
                .as_str(),
            "b"
        );

        for invalid in [
            "/a",
            "a/",
            "a//b",
            ".",
            "..",
            "a/../b",
            "a\\b",
            "C:/a",
            "a:b",
            "a<b",
            "a>b",
            "a\"b",
            "a|b",
            "a?b",
            "a*b",
            "a\u{0}b",
            "a.",
            "a ",
            "CON",
            "con.txt",
            "PRN",
            "AUX",
            "NUL",
            "COM1",
            "LPT9.txt",
            "CONIN$",
            "CONOUT$",
            "COM¹",
            "LPT².txt",
        ] {
            assert!(
                WorkspacePath::parse(invalid).is_err(),
                "accepted invalid path {invalid:?}"
            );
        }
        assert!(WorkspacePath::parse(&"a".repeat(256)).is_err());
        assert!(WorkspacePath::parse(&"a".repeat(255)).is_ok());
        assert!(WorkspacePath::parse(&format!("{}/a", "b".repeat(255))).is_ok());
        assert!(WorkspacePath::parse(&format!("{}/a", "b".repeat(4096))).is_err());
    }

    #[test]
    fn overlap_uses_segment_boundaries() {
        let a = WorkspacePath::parse("a").expect("a");
        let ab = WorkspacePath::parse("ab").expect("ab");
        let child = WorkspacePath::parse("a/b").expect("child");
        assert!(!a.overlaps(&ab));
        assert!(a.overlaps(&child));
        assert!(child.overlaps(&a));
        assert!(WorkspacePath::parse("").expect("root").overlaps(&a));
    }
}
