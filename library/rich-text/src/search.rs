use std::collections::HashSet;
use std::ops::Range;
use std::time::Instant;

use crate::contracts::{EditError, SearchMode};
use crate::document::{BlockId, Leaf, MarkSpan, OBJECT_REPLACEMENT, Selection, SourceDocument};
use crate::editing::{BlockSplice, Transaction};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchQuery {
    pub(crate) text: String,
    pub(crate) case_sensitive: bool,
    pub(crate) mode: SearchMode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchMatch {
    pub(crate) block: BlockId,
    pub(crate) leaf: u32,
    pub(crate) range: Range<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct PreparedSearchQuery {
    needle: Vec<char>,
    case_sensitive: bool,
}

impl PreparedSearchQuery {
    pub(crate) fn new(query: &SearchQuery) -> Self {
        let raw: Vec<char> = query
            .text
            .chars()
            .filter(|character| *character != OBJECT_REPLACEMENT)
            .collect();
        let needle = if query.case_sensitive {
            raw
        } else {
            raw.into_iter().flat_map(char::to_lowercase).collect()
        };
        Self {
            needle,
            case_sensitive: query.case_sensitive,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.needle.is_empty()
    }

    pub(crate) fn find_in_text(&self, text: &str) -> Vec<Range<usize>> {
        if self.needle.is_empty() {
            return Vec::new();
        }
        let mut matches = Vec::new();
        let mut segment = Vec::new();
        for (offset, character) in text.char_indices() {
            if character == OBJECT_REPLACEMENT {
                search_segment(&segment, &self.needle, &mut matches);
                segment.clear();
                continue;
            }
            if self.case_sensitive {
                segment.push((offset, offset + character.len_utf8(), character));
            } else {
                for lower in character.to_lowercase() {
                    segment.push((offset, offset + character.len_utf8(), lower));
                }
            }
        }
        search_segment(&segment, &self.needle, &mut matches);
        matches
    }
}

pub(crate) fn find(document: &SourceDocument, query: &SearchQuery) -> Vec<SearchMatch> {
    let started = Instant::now();
    let prepared = PreparedSearchQuery::new(query);
    if prepared.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    for block in &document.blocks {
        let mut leaf_index = 0u32;
        block.content.visit_leaves(&mut |leaf| {
            for range in prepared.find_in_text(&leaf.text) {
                matches.push(SearchMatch {
                    block: block.id,
                    leaf: leaf_index,
                    range,
                });
            }
            leaf_index += 1;
        });
    }
    tracing::trace!(
        matches = matches.len(),
        duration_ms = started.elapsed().as_millis() as u64,
        "rich text search"
    );
    matches
}

fn search_segment(
    segment: &[(usize, usize, char)],
    needle: &[char],
    matches: &mut Vec<Range<usize>>,
) {
    if segment.is_empty() || needle.len() > segment.len() {
        return;
    }
    let mut index = 0;
    while index + needle.len() <= segment.len() {
        let found = needle
            .iter()
            .enumerate()
            .all(|(offset, character)| segment[index + offset].2 == *character);
        if found {
            let span = segment[index].0..segment[index + needle.len() - 1].1;
            if matches
                .last()
                .is_none_or(|previous| previous.end <= span.start)
            {
                matches.push(span.clone());
            }
            index += needle.len();
            while index < segment.len() && segment[index].0 < span.end {
                index += 1;
            }
        } else {
            index += 1;
        }
    }
}

pub(crate) fn match_key(candidate: &SearchMatch) -> (BlockId, u32, usize, usize) {
    (
        candidate.block,
        candidate.leaf,
        candidate.range.start,
        candidate.range.end,
    )
}

pub(crate) fn plan_replace(
    document: &SourceDocument,
    selection: &Selection,
    query: &SearchQuery,
    matches: &[SearchMatch],
    replacement: &str,
) -> Result<Transaction, EditError> {
    if matches.is_empty() {
        return Err(EditError::InvalidEdit);
    }
    let fresh = find(document, query);
    let fresh_set: HashSet<(BlockId, u32, usize, usize)> = fresh.iter().map(match_key).collect();
    if matches
        .iter()
        .any(|candidate| !fresh_set.contains(&match_key(candidate)))
    {
        return Err(EditError::InvalidEdit);
    }
    plan_replace_at(document, selection, matches, replacement)
}

pub(crate) fn plan_replace_at(
    document: &SourceDocument,
    selection: &Selection,
    matches: &[SearchMatch],
    replacement: &str,
) -> Result<Transaction, EditError> {
    if matches.is_empty() {
        return Err(EditError::InvalidEdit);
    }
    let mut ordered = matches.to_vec();
    ordered.sort_by_key(|candidate| {
        (
            document.index_of(candidate.block).unwrap_or(usize::MAX),
            candidate.leaf,
            candidate.range.start,
        )
    });
    if ordered.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(EditError::InvalidEdit);
    }
    let replacement: String = replacement
        .chars()
        .filter(|character| *character != OBJECT_REPLACEMENT)
        .collect();
    let mut grouped_by_block: Vec<(usize, Vec<&SearchMatch>)> = Vec::new();
    for candidate in &ordered {
        let block_index = document
            .index_of(candidate.block)
            .ok_or(EditError::InvalidEdit)?;
        match grouped_by_block.last_mut() {
            Some((existing_index, entries)) if *existing_index == block_index => {
                entries.push(candidate);
            }
            _ => grouped_by_block.push((block_index, vec![candidate])),
        }
    }
    let mut splices: Vec<BlockSplice> = Vec::with_capacity(grouped_by_block.len());
    for (block_index, block_matches) in grouped_by_block {
        let block = document
            .blocks
            .get(block_index)
            .ok_or(EditError::InvalidEdit)?;
        let mut edited = block.clone();
        let content = edited.content_mut();
        let mut by_leaf: Vec<(u32, Vec<&SearchMatch>)> = Vec::new();
        for candidate in block_matches {
            match by_leaf.last_mut() {
                Some((leaf, entries)) if *leaf == candidate.leaf => entries.push(candidate),
                _ => by_leaf.push((candidate.leaf, vec![candidate])),
            }
        }
        for (leaf_index, mut entries) in by_leaf {
            entries.sort_by_key(|candidate| std::cmp::Reverse(candidate.range.start));
            let target = content.leaf_mut(leaf_index).ok_or(EditError::InvalidEdit)?;
            for candidate in entries {
                if candidate.range.end > target.len()
                    || !target.text.is_char_boundary(candidate.range.start)
                    || !target.text.is_char_boundary(candidate.range.end)
                {
                    return Err(EditError::InvalidEdit);
                }
                let marks: Vec<MarkSpan> = target
                    .marks_at(candidate.range.start)
                    .into_iter()
                    .filter(|_| !replacement.is_empty())
                    .map(|mark| MarkSpan {
                        range: 0..replacement.len(),
                        mark,
                    })
                    .collect();
                target.splice(
                    candidate.range.clone(),
                    Leaf {
                        text: replacement.clone(),
                        marks,
                        atoms: Vec::new(),
                        align: None,
                    },
                )?;
            }
        }
        match splices.last_mut() {
            Some(previous) if previous.at + previous.removed.len() == block_index => {
                previous.removed.push(block.clone());
                previous.inserted.push(edited);
            }
            _ => splices.push(BlockSplice {
                at: block_index,
                removed: vec![block.clone()],
                inserted: vec![edited],
            }),
        }
    }
    let last_match = ordered.last().ok_or(EditError::InvalidEdit)?;
    let last_leaf = splices
        .last()
        .and_then(|splice| splice.inserted.last())
        .and_then(|block| block.content.leaf(last_match.leaf));
    let last_leaf_len = last_leaf.map(|leaf| leaf.len()).unwrap_or(0);
    let earlier_shift: isize = ordered
        .iter()
        .filter(|candidate| {
            candidate.block == last_match.block
                && candidate.leaf == last_match.leaf
                && candidate.range.start < last_match.range.start
        })
        .map(|candidate| replacement.len() as isize - candidate.range.len() as isize)
        .sum();
    let offset = (last_match.range.start as isize + earlier_shift + replacement.len() as isize)
        .max(0) as usize;
    let selection_after = Selection::caret(crate::document::Position {
        block: last_match.block,
        leaf: last_match.leaf,
        offset: offset.min(last_leaf_len),
    });
    let mut splice_iter = splices.into_iter();
    let primary = splice_iter.next().ok_or(EditError::InvalidEdit)?;
    let extra_splices: Vec<BlockSplice> = splice_iter.collect();
    Ok(Transaction {
        at: primary.at,
        removed: primary.removed,
        inserted: primary.inserted,
        extra_splices,
        selection_before: *selection,
        selection_after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::BlockContent;
    use crate::parse::parse_document;
    use crate::session::{EditSession, SessionChange};

    fn document(source: &str) -> SourceDocument {
        parse_document(source).expect("document parses")
    }

    fn query(text: &str, case_sensitive: bool) -> SearchQuery {
        SearchQuery {
            text: text.to_string(),
            case_sensitive,
            mode: SearchMode::Source,
        }
    }

    #[test]
    fn find_is_case_insensitive_by_default() {
        let document = document("Hello hello HELLO\n");
        let matches = find(&document, &query("hello", false));
        assert_eq!(matches.len(), 3);
        assert_eq!(matches[0].range, 0..5);
        assert_eq!(matches[1].range, 6..11);
        assert_eq!(matches[2].range, 12..17);
    }

    #[test]
    fn find_respects_case_sensitive_flag() {
        let document = document("Hello hello HELLO\n");
        let matches = find(&document, &query("hello", true));
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].range, 6..11);
    }

    #[test]
    fn find_maps_offsets_through_case_folding() {
        let document = document("İstanbul\n");
        let matches = find(&document, &query("i\u{307}stanbul", false));
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].range, 0..9);
    }

    #[test]
    fn find_skips_opaque_blocks_and_image_atoms() {
        let document = document("---\ntitle: alpha\n---\n\nalpha\n\na![x](y)a\n");
        let matches = find(&document, &query("alpha", false));
        assert_eq!(matches.len(), 1);
        let paragraph = document
            .blocks
            .iter()
            .find(|block| {
                matches!(block.content(), BlockContent::Paragraph(_))
                    && block.content.leaves()[0].text == "alpha"
            })
            .expect("paragraph exists");
        assert_eq!(matches[0].block, paragraph.id);
        let image = find(&document, &query("aa", false));
        assert!(image.is_empty());
    }

    #[test]
    fn replace_all_is_one_transaction() {
        let document = document("foo foo\n\nfoo\n");
        let session_document = document;
        let mut session = EditSession::new(session_document.clone()).expect("session opens");
        let matches = find(&session_document, &query("foo", false));
        assert_eq!(matches.len(), 3);
        let transaction = plan_replace(
            &session_document,
            &session.selection(),
            &query("foo", false),
            &matches,
            "bar",
        )
        .expect("replace plans");
        assert!(matches!(
            session.apply_planned(transaction).expect("replace applies"),
            SessionChange::Content(_)
        ));
        assert!(
            session
                .edited_source()
                .is_some_and(|source| source.contains("bar bar"))
        );
        session.undo().expect("undo applies");
        assert_eq!(session.edited_source(), None);
        let restored: Vec<String> = session
            .document()
            .blocks
            .iter()
            .map(|block| block.content.leaves()[0].text.clone())
            .collect();
        assert_eq!(restored, vec!["foo foo", "foo"]);
    }

    #[test]
    fn replace_rejects_stale_matches() {
        let document = document("foo\n");
        let stale = SearchMatch {
            block: document.blocks[0].id,
            leaf: 0,
            range: 0..1,
        };
        let result = plan_replace(
            &document,
            &Selection::caret(crate::document::Position {
                block: document.blocks[0].id,
                leaf: 0,
                offset: 0,
            }),
            &query("foo", false),
            &[stale],
            "bar",
        );
        assert!(matches!(result, Err(EditError::InvalidEdit)));
    }

    #[test]
    fn replace_in_read_only_session_fails() {
        let source = "foo\n";
        let document = document(source);
        let mut session = EditSession::new(document.clone()).expect("session opens");
        session.set_read_only(true);
        let matches = find(&document, &query("foo", false));
        let transaction = plan_replace(
            &document,
            &session.selection(),
            &query("foo", false),
            &matches,
            "bar",
        )
        .expect("replace plans");
        assert_eq!(session.apply_planned(transaction), Err(EditError::ReadOnly));
    }
}
