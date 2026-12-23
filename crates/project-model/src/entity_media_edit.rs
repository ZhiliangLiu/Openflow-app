use std::collections::BTreeSet;
use std::ops::Range;

use crate::compiler::parse_source;
use crate::contracts::{Diagnostic, SourceFile};
use crate::schema::escape_xml_attribute;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EntityMediaPlacement {
    Append,
    SetPrimary,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityMediaInsertResult {
    updated_xml: String,
    became_primary: bool,
}

impl EntityMediaInsertResult {
    pub fn updated_xml(&self) -> &str {
        &self.updated_xml
    }

    pub fn became_primary(&self) -> bool {
        self.became_primary
    }
}

pub fn insert_entity_variant_media(
    source_xml: &str,
    file_path: &str,
    variant_id: &str,
    media_id: &str,
    media_src: &str,
    media_name: &str,
    placement: EntityMediaPlacement,
) -> Option<EntityMediaInsertResult> {
    let existing = media_elements(source_xml, variant_id);
    if existing.iter().any(|(id, _)| id == media_id) {
        return None;
    }
    let became_primary = existing.is_empty() || placement == EntityMediaPlacement::SetPrimary;
    let element = media_element(media_id, media_src, media_name);
    let (range, replacement) = match (placement, existing.first()) {
        (EntityMediaPlacement::SetPrimary, Some((_, first_range))) => {
            let indent = line_indent(source_xml, first_range.start).unwrap_or_default();
            let first_line_start = source_xml
                .get(..first_range.start)?
                .rfind('\n')
                .map(|offset| offset + 1)
                .unwrap_or(0);
            if source_xml
                .get(first_line_start..first_range.start)?
                .chars()
                .all(char::is_whitespace)
            {
                (
                    first_line_start..first_line_start,
                    format!("{indent}{element}\n"),
                )
            } else {
                (first_range.start..first_range.start, format!("{element} "))
            }
        }
        (EntityMediaPlacement::Append, _) | (EntityMediaPlacement::SetPrimary, None) => {
            append_media_insertion(source_xml, variant_id, &element)?
        }
    };

    let mut updated_xml = String::with_capacity(source_xml.len() + replacement.len());
    updated_xml.push_str(source_xml.get(..range.start)?);
    updated_xml.push_str(&replacement);
    updated_xml.push_str(source_xml.get(range.end..)?);

    if !parses_cleanly(file_path, &updated_xml) {
        return None;
    }
    Some(EntityMediaInsertResult {
        updated_xml,
        became_primary,
    })
}

pub fn rename_entity_variant_media(
    source_xml: &str,
    file_path: &str,
    variant_id: &str,
    media_id: &str,
    new_name: &str,
) -> Option<String> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let variant = variant_element(source_xml, variant_id)?;
    if variant.self_closing {
        return None;
    }
    let elements = media_elements(source_xml, variant_id);
    let (_, range) = elements.into_iter().find(|(id, _)| id == media_id)?;
    let open_end = find_tag_end(source_xml, range.start, range.end)?;
    let escaped = escape_xml_attribute(trimmed);
    let (replace_range, replacement) =
        match attribute_value_range(source_xml, range.start, open_end, "name") {
            Some(value_range) => (value_range, escaped),
            None => {
                let open_tag = source_xml.get(range.start..open_end)?;
                let prefix = open_tag.strip_suffix('>')?;
                let body = if let Some(body) = prefix.strip_suffix('/') {
                    body
                } else {
                    prefix
                };
                let insertion = range.start + body.trim_end().len();
                (insertion..insertion, format!(" name=\"{escaped}\""))
            }
        };
    let mut updated_xml = String::with_capacity(source_xml.len() + replacement.len());
    updated_xml.push_str(source_xml.get(..replace_range.start)?);
    updated_xml.push_str(&replacement);
    updated_xml.push_str(source_xml.get(replace_range.end..)?);
    if !parses_cleanly(file_path, &updated_xml) {
        return None;
    }
    Some(updated_xml)
}

pub fn remove_entity_variant_media(
    source_xml: &str,
    file_path: &str,
    variant_id: &str,
    media_ids: &[String],
) -> Option<String> {
    if media_ids.is_empty() {
        return None;
    }
    let mut unique = BTreeSet::new();
    for media_id in media_ids {
        if !unique.insert(media_id.as_str()) {
            return None;
        }
    }
    let variant = variant_element(source_xml, variant_id)?;
    if variant.self_closing {
        return None;
    }
    let elements = media_elements(source_xml, variant_id);
    let mut ranges = Vec::with_capacity(media_ids.len());
    for media_id in media_ids {
        let (_, range) = elements
            .iter()
            .find(|(existing_id, _)| existing_id == media_id)?;
        ranges.push(range.clone());
    }
    ranges.sort_by(|left, right| right.start.cmp(&left.start));
    let mut updated_xml = source_xml.to_owned();
    for range in ranges {
        remove_media_span(&mut updated_xml, range)?;
    }
    if !parses_cleanly(file_path, &updated_xml) {
        return None;
    }
    Some(updated_xml)
}

fn remove_media_span(xml: &mut String, range: Range<usize>) -> Option<()> {
    if range.start > range.end
        || range.end > xml.len()
        || !xml.is_char_boundary(range.start)
        || !xml.is_char_boundary(range.end)
    {
        return None;
    }
    let line_start = xml
        .get(..range.start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(0);
    let own_line_removal = {
        let prefix = xml.get(line_start..range.start)?;
        let after = xml.get(range.end..)?;
        if prefix
            .chars()
            .all(|character| character == ' ' || character == '\t')
            && let Some(newline_offset) = after.find('\n')
        {
            let tail = after.get(..newline_offset)?;
            let tail = tail.strip_suffix('\r').unwrap_or(tail);
            if tail
                .chars()
                .all(|character| character == ' ' || character == '\t')
            {
                Some(line_start..range.end + newline_offset + 1)
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some(remove_range) = own_line_removal {
        xml.replace_range(remove_range, "");
        return Some(());
    }
    let bytes = xml.as_bytes();
    let has_leading = range.start > 0 && matches!(bytes.get(range.start - 1), Some(b' ' | b'\t'));
    let next = bytes.get(range.end).copied();
    let next_is_newline =
        next == Some(b'\n') || (next == Some(b'\r') && bytes.get(range.end + 1) == Some(&b'\n'));
    let mut remove_start = range.start;
    let mut remove_end = range.end;
    if has_leading && matches!(next, Some(b' ' | b'\t')) {
        remove_end += 1;
    } else if has_leading && next_is_newline {
        remove_start -= 1;
    }
    xml.replace_range(remove_start..remove_end, "");
    Some(())
}

pub fn reorder_entity_variant_media_span(
    source_xml: &str,
    variant_id: &str,
    order: &[String],
) -> Option<(Range<usize>, String)> {
    let elements = media_elements(source_xml, variant_id);
    if elements.is_empty() || elements.len() != order.len() {
        return None;
    }
    let mut unique = BTreeSet::new();
    for id in order {
        if !unique.insert(id.clone()) {
            return None;
        }
    }
    if !elements.iter().all(|(id, _)| unique.contains(id)) {
        return None;
    }
    for pair in elements.windows(2) {
        let between = source_xml.get(pair[0].1.end..pair[1].1.start)?;
        if !between.chars().all(char::is_whitespace) {
            return None;
        }
    }
    let mut spans = Vec::with_capacity(elements.len());
    for id in order {
        let (_, range) = elements.iter().find(|(existing_id, _)| existing_id == id)?;
        spans.push(source_xml.get(range.clone())?.to_owned());
    }
    let full_start = elements.first()?.1.start;
    let full_end = elements.last()?.1.end;
    let mut replacement = String::new();
    for (index, item) in spans.iter().enumerate() {
        if index > 0 {
            let between = source_xml.get(elements[index - 1].1.end..elements[index].1.start)?;
            replacement.push_str(between);
        }
        replacement.push_str(item);
    }
    Some((full_start..full_end, replacement))
}

pub fn reorder_entity_variant_media(
    source_xml: &str,
    file_path: &str,
    variant_id: &str,
    order: &[String],
) -> Option<String> {
    let (range, replacement) = reorder_entity_variant_media_span(source_xml, variant_id, order)?;
    let mut updated_xml = String::with_capacity(source_xml.len());
    updated_xml.push_str(source_xml.get(..range.start)?);
    updated_xml.push_str(&replacement);
    updated_xml.push_str(source_xml.get(range.end..)?);

    if !parses_cleanly(file_path, &updated_xml) {
        return None;
    }
    Some(updated_xml)
}

fn parses_cleanly(file_path: &str, xml: &str) -> bool {
    let delta = parse_source(
        SourceFile::new(
            file_path.to_owned(),
            "edit-check".to_owned(),
            std::sync::Arc::from(xml.as_bytes()),
        ),
        None,
    );
    !delta.diagnostics().iter().any(Diagnostic::has_error)
}

fn media_element(id: &str, source: &str, name: &str) -> String {
    format!(
        "<media id=\"{}\" src=\"{}\" name=\"{}\" />",
        escape_xml_attribute(id),
        escape_xml_attribute(source),
        escape_xml_attribute(name),
    )
}

struct VariantElement {
    start: usize,
    open_end: usize,
    close_end: usize,
    self_closing: bool,
}

fn is_tag_name_boundary(source: &str, offset: usize) -> bool {
    matches!(
        source.as_bytes().get(offset),
        Some(byte) if byte.is_ascii_whitespace() || *byte == b'>' || *byte == b'/'
    )
}

fn append_media_insertion(
    source: &str,
    variant: &str,
    element: &str,
) -> Option<(Range<usize>, String)> {
    let found = variant_element(source, variant)?;
    if found.self_closing {
        let open_tag = source.get(found.start..found.open_end)?;
        let prefix = open_tag
            .strip_suffix('>')?
            .trim_end()
            .strip_suffix('/')?
            .trim_end();
        let replacement = if source.contains('\n') {
            let variant_indent = line_indent(source, found.start).unwrap_or_default();
            let media_indent = format!("{variant_indent}  ");
            format!("{prefix}>\n{media_indent}{element}\n{variant_indent}</variant>")
        } else {
            format!("{prefix}>{element}</variant>")
        };
        return Some((found.start..found.open_end, replacement));
    }
    let open_end = found.open_end;
    let close_start = found.close_end.saturating_sub("</variant>".len());
    let body = source.get(open_end..close_start)?;
    if !body.contains('\n') {
        let separator = if source
            .get(..close_start)?
            .chars()
            .last()
            .is_some_and(char::is_whitespace)
        {
            ""
        } else {
            " "
        };
        return Some((close_start..close_start, format!("{separator}{element}")));
    }
    let existing_indent = media_elements(source, variant)
        .last()
        .and_then(|(_, range)| line_indent(source, range.start))
        .or_else(|| element_line_indent(source, "<desc"))
        .unwrap_or_default();
    let close_indent = line_indent(source, close_start).unwrap_or_default();
    let media_indent = if existing_indent.is_empty() {
        format!("{close_indent}  ")
    } else {
        existing_indent
    };
    let close_line_start = source
        .get(..close_start)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(open_end);
    if source
        .get(close_line_start..close_start)?
        .chars()
        .all(char::is_whitespace)
    {
        Some((
            close_line_start..close_line_start,
            format!("{media_indent}{element}\n"),
        ))
    } else {
        let separator = if source
            .get(..close_start)?
            .chars()
            .last()
            .is_some_and(char::is_whitespace)
        {
            ""
        } else {
            " "
        };
        Some((close_start..close_start, format!("{separator}{element}")))
    }
}

fn media_elements(source: &str, variant: &str) -> Vec<(String, Range<usize>)> {
    let Some(found) = variant_element(source, variant) else {
        return Vec::new();
    };
    if found.self_closing {
        return Vec::new();
    }
    let close_start = found.close_end.saturating_sub("</variant>".len());
    let mut elements = Vec::new();
    let mut cursor = found.open_end;
    while cursor < close_start {
        let Some(offset) = source
            .get(cursor..close_start)
            .and_then(|rest| rest.find("<media"))
        else {
            break;
        };
        let start = cursor + offset;
        let name_end = start + "<media".len();
        if !is_tag_name_boundary(source, name_end) {
            cursor = name_end;
            continue;
        }
        let Some(tag_end) = find_tag_end(source, start, close_start) else {
            break;
        };
        let end = if source
            .get(start..tag_end)
            .is_some_and(|tag| tag.trim_end().ends_with("/>"))
        {
            tag_end
        } else {
            let Some(close_offset) = source
                .get(tag_end..close_start)
                .and_then(|rest| rest.find("</media>"))
            else {
                break;
            };
            tag_end + close_offset + "</media>".len()
        };
        let id = attribute_value_range(source, start, tag_end, "id")
            .and_then(|range| source.get(range))
            .map(str::to_owned)
            .unwrap_or_default();
        elements.push((id, start..end));
        cursor = end;
    }
    elements
}

fn variant_element(source: &str, variant: &str) -> Option<VariantElement> {
    let mut cursor = 0usize;
    while let Some(offset) = source.get(cursor..)?.find("<variant") {
        let start = cursor + offset;
        let name_end = start + "<variant".len();
        if !is_tag_name_boundary(source, name_end) {
            cursor = name_end;
            continue;
        }
        let tag_end = find_tag_end(source, start, source.len())?;
        let self_closing = source
            .get(start..tag_end)
            .is_some_and(|tag| tag.trim_end().ends_with("/>"));
        let close_end = if self_closing {
            tag_end
        } else {
            let close_offset = source.get(tag_end..)?.find("</variant>")?;
            tag_end + close_offset + "</variant>".len()
        };
        let id =
            attribute_value_range(source, start, tag_end, "id").and_then(|range| source.get(range));
        if id == Some(variant) {
            return Some(VariantElement {
                start,
                open_end: tag_end,
                close_end,
                self_closing,
            });
        }
        cursor = close_end;
    }
    None
}

fn find_tag_end(source: &str, start: usize, limit: usize) -> Option<usize> {
    let bytes = source.as_bytes().get(start..limit)?;
    let mut quote: Option<u8> = None;
    for (offset, byte) in bytes.iter().copied().enumerate() {
        match quote {
            Some(active) if byte == active => quote = None,
            Some(_) => {}
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(start + offset + 1),
            None => {}
        }
    }
    None
}

fn attribute_value_range(
    source: &str,
    tag_start: usize,
    tag_end: usize,
    name: &str,
) -> Option<Range<usize>> {
    let bytes = source.as_bytes().get(tag_start..tag_end)?;
    let mut cursor = 0usize;
    while cursor < bytes.len()
        && bytes[cursor] != b' '
        && bytes[cursor] != b'\t'
        && bytes[cursor] != b'\r'
        && bytes[cursor] != b'\n'
    {
        cursor += 1;
    }
    while cursor < bytes.len() {
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= bytes.len() || bytes[cursor] == b'>' || bytes[cursor] == b'/' {
            break;
        }
        let name_start = cursor;
        while cursor < bytes.len()
            && !bytes[cursor].is_ascii_whitespace()
            && bytes[cursor] != b'='
            && bytes[cursor] != b'>'
            && bytes[cursor] != b'/'
        {
            cursor += 1;
        }
        let attr_name = source.get(tag_start + name_start..tag_start + cursor)?;
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if bytes.get(cursor) != Some(&b'=') {
            continue;
        }
        cursor += 1;
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let quote = match bytes.get(cursor).copied() {
            Some(b'"') => b'"',
            Some(b'\'') => b'\'',
            _ => return None,
        };
        cursor += 1;
        let value_start = tag_start + cursor;
        while cursor < bytes.len() && bytes[cursor] != quote {
            cursor += 1;
        }
        if cursor >= bytes.len() {
            return None;
        }
        let value_end = tag_start + cursor;
        cursor += 1;
        if attr_name == name {
            return Some(value_start..value_end);
        }
    }
    None
}

fn line_indent(source: &str, position: usize) -> Option<String> {
    let line_start = source
        .get(..position)?
        .rfind('\n')
        .map(|offset| offset + 1)
        .unwrap_or(0);
    let prefix = source.get(line_start..position)?;
    let indent: String = prefix
        .chars()
        .take_while(|character| *character == ' ' || *character == '\t')
        .collect();
    Some(indent)
}

fn element_line_indent(source: &str, needle: &str) -> Option<String> {
    let position = source.find(needle)?;
    line_indent(source, position)
}

#[cfg(test)]
mod tests {
    use super::{
        EntityMediaPlacement, insert_entity_variant_media, remove_entity_variant_media,
        rename_entity_variant_media, reorder_entity_variant_media,
    };

    #[test]
    fn append_and_set_primary_preserve_indentation_and_siblings() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <alias>Xiao</alias>\n  <variant id=\"default\" name=\"Default\">\n    <desc>Short hair</desc>\n    <media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"First\" />\n  </variant>\n  <variant id=\"raincoat\" name=\"Raincoat\">\n    <desc>Yellow raincoat</desc>\n  </variant>\n</entity>\n";

        let appended = insert_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-2",
            "media/imports/linxiao-default-image-2.png",
            "Second",
            EntityMediaPlacement::Append,
        )
        .expect("append succeeds");
        assert!(!appended.became_primary());
        assert!(appended.updated_xml().contains("<alias>Xiao</alias>"));
        assert!(appended.updated_xml().contains("<variant id=\"raincoat\""));
        let first_pos = appended.updated_xml().find("image-1").expect("first");
        let second_pos = appended.updated_xml().find("image-2").expect("second");
        assert!(first_pos < second_pos);

        let primary = insert_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-3",
            "media/imports/linxiao-default-image-3.png",
            "Hero",
            EntityMediaPlacement::SetPrimary,
        )
        .expect("set primary succeeds");
        assert!(primary.became_primary());
        let hero_pos = primary.updated_xml().find("image-3").expect("hero");
        let old_pos = primary.updated_xml().find("image-1").expect("old");
        assert!(hero_pos < old_pos);

        let reordered = reorder_entity_variant_media(
            appended.updated_xml(),
            "entities/linxiao.xml",
            "default",
            &["image-2".to_owned(), "image-1".to_owned()],
        )
        .expect("reorder succeeds");
        assert!(reordered.find("image-2").expect("2") < reordered.find("image-1").expect("1"));
    }

    #[test]
    fn media_edits_keep_the_variant_anchor_before_the_media() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>短发</desc>\n    <anchor lang=\"en\">short dark hair</anchor>\n  </variant>\n</entity>\n";
        let inserted = insert_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "media/imports/a.png",
            "Portrait",
            EntityMediaPlacement::SetPrimary,
        )
        .expect("insert succeeds");
        assert!(inserted.updated_xml().contains(
            "    <anchor lang=\"en\">short dark hair</anchor>\n    <media id=\"image-1\""
        ));
        let removed = remove_entity_variant_media(
            inserted.updated_xml(),
            "entities/linxiao.xml",
            "default",
            &["image-1".to_owned()],
        )
        .expect("remove succeeds");
        assert_eq!(removed, source);
    }

    #[test]
    fn append_on_empty_variant_becomes_primary_and_rejects_duplicate_id() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>Short hair</desc>\n  </variant>\n</entity>\n";
        let first = insert_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "media/imports/linxiao-default-image-1.png",
            "Portrait",
            EntityMediaPlacement::Append,
        )
        .expect("first insert succeeds");
        assert!(first.became_primary());
        let duplicate = insert_entity_variant_media(
            first.updated_xml(),
            "entities/linxiao.xml",
            "default",
            "image-1",
            "media/imports/linxiao-default-image-1.png",
            "Portrait",
            EntityMediaPlacement::Append,
        );
        assert!(duplicate.is_none());
    }

    #[test]
    fn self_closing_variant_expands_without_borrowing_sibling_and_respects_boundaries() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\" />\n  <variant id=\"raincoat\" name=\"Raincoat\">\n    <desc>Yellow raincoat</desc>\n  </variant>\n</entity>\n";
        let (range, replacement) = super::append_media_insertion(
            source,
            "default",
            "<media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"Portrait\" />",
        )
        .expect("self-closing variant expands cleanly");
        let mut updated = String::new();
        updated.push_str(&source[..range.start]);
        updated.push_str(&replacement);
        updated.push_str(&source[range.end..]);
        assert!(
            updated
                .contains("<variant id=\"default\" name=\"Default\">\n    <media id=\"image-1\"")
        );
        assert!(updated.contains("</variant>\n  <variant id=\"raincoat\" name=\"Raincoat\">"));
        assert_eq!(updated.matches("</variant>").count(), 2);

        let raincoat = super::variant_element(source, "raincoat").expect("sibling variant found");
        assert!(!raincoat.self_closing);

        let tag = "<variant data-id=\"wrong\" id=\"default\" />";
        let range = super::attribute_value_range(tag, 0, tag.len(), "id").expect("id attr");
        assert_eq!(&tag[range], "default");
    }

    #[test]
    fn rename_updates_existing_name_and_preserves_other_attributes_and_formatting() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>Short hair</desc>\n    <media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"First\" />\n  </variant>\n</entity>\n";
        let renamed = rename_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "  Hero Shot  ",
        )
        .expect("rename succeeds");
        assert!(renamed.contains(
            "<media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"Hero Shot\" />"
        ));
        assert!(renamed.contains(
            "  <variant id=\"default\" name=\"Default\">\n    <desc>Short hair</desc>\n"
        ));
        assert_eq!(renamed.matches("id=\"image-1\"").count(), 1);
        assert_eq!(
            renamed
                .matches("media/imports/linxiao-default-image-1.png")
                .count(),
            1
        );
    }

    #[test]
    fn rename_inserts_name_when_missing_and_keeps_self_closing_formatting() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc />\n    <media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" />\n  </variant>\n</entity>\n";
        let renamed = rename_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "Portrait",
        )
        .expect("insert name succeeds");
        assert!(renamed.contains(
            "<media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"Portrait\" />"
        ));
        assert!(renamed.contains("\n    <media "));
    }

    #[test]
    fn rename_inserts_name_on_media_with_child_aliases_without_touching_aliases() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc />\n    <media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\">\n      <alias>Front</alias>\n    </media>\n  </variant>\n</entity>\n";
        let renamed = rename_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "Portrait",
        )
        .expect("rename with alias succeeds");
        assert!(renamed.contains(
            "<media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"Portrait\">\n      <alias>Front</alias>\n    </media>"
        ));
        let existing = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc />\n    <media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"Old\">\n      <alias>Front</alias>\n    </media>\n  </variant>\n</entity>\n";
        let renamed_existing = rename_entity_variant_media(
            existing,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "New",
        )
        .expect("update with alias succeeds");
        assert!(renamed_existing.contains(
            "<media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"New\">\n      <alias>Front</alias>\n    </media>"
        ));
    }

    #[test]
    fn rename_xml_escapes_special_characters() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc />\n    <media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" />\n  </variant>\n</entity>\n";
        let renamed = rename_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "A & B \"quoted\" <tag>",
        )
        .expect("escaped name succeeds");
        assert!(renamed.contains("name=\"A &amp; B &quot;quoted&quot; &lt;tag&gt;\""));
        assert!(renamed.contains("id=\"image-1\""));
        assert!(renamed.contains("src=\"media/imports/linxiao-default-image-1.png\""));
    }

    #[test]
    fn rename_rejects_empty_names_missing_targets_and_malformed_xml() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc />\n    <media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"Existing\" />\n  </variant>\n</entity>\n";
        assert!(
            rename_entity_variant_media(
                source,
                "entities/linxiao.xml",
                "default",
                "image-1",
                "   ",
            )
            .is_none()
        );
        assert!(
            rename_entity_variant_media(source, "entities/linxiao.xml", "default", "image-1", "",)
                .is_none()
        );
        assert!(
            rename_entity_variant_media(
                source,
                "entities/linxiao.xml",
                "default",
                "image-1",
                "Bad\nName",
            )
            .is_none()
        );
        assert!(
            rename_entity_variant_media(
                source,
                "entities/linxiao.xml",
                "missing",
                "image-1",
                "Name",
            )
            .is_none()
        );
        assert!(
            rename_entity_variant_media(
                source,
                "entities/linxiao.xml",
                "default",
                "missing",
                "Name",
            )
            .is_none()
        );
        let malformed = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\"><variant id=\"default\" name=\"Default\"><desc /><media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\"></variant></entity>";
        assert!(
            rename_entity_variant_media(
                malformed,
                "entities/linxiao.xml",
                "default",
                "image-1",
                "Name",
            )
            .is_none()
        );
    }

    #[test]
    fn rename_handles_angle_brackets_in_attributes_and_single_quotes() {
        let source = "<entity id='linxiao' kind='character' name='Lin Xiao'><variant id='default' name='A > B'><desc /><media id='image-1' name='Scene 1 -> 2' src='media/imports/a.png' /></variant></entity>";
        let updated = rename_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-1",
            "Scene 2",
        )
        .expect("rename with single quotes and > inside attributes should succeed");
        assert!(updated.contains("name='Scene 2'"));
        assert!(updated.contains("src='media/imports/a.png'"));
    }

    #[test]
    fn remove_deletes_a_single_self_closing_media_line_without_blank_lines() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>Short hair</desc>\n    <media id=\"image-1\" src=\"media/imports/linxiao-default-image-1.png\" name=\"First\" />\n    <media id=\"image-2\" src=\"media/imports/linxiao-default-image-2.png\" name=\"Second\" />\n  </variant>\n</entity>\n";
        let removed = remove_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            &["image-1".to_owned()],
        )
        .expect("single removal succeeds");
        assert!(!removed.contains("image-1"));
        assert!(removed.contains("<desc>Short hair</desc>\n    <media id=\"image-2\""));
        assert!(!removed.contains("\n\n"));

        let last_removed = remove_entity_variant_media(
            &removed,
            "entities/linxiao.xml",
            "default",
            &["image-2".to_owned()],
        )
        .expect("last media removal succeeds");
        assert!(!last_removed.contains("<media"));
        assert!(last_removed.contains(
            "  <variant id=\"default\" name=\"Default\">\n    <desc>Short hair</desc>\n  </variant>\n"
        ));
    }

    #[test]
    fn remove_deletes_batch_with_paired_media_elements_and_last_media() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc>Short hair</desc>\n    <media id=\"image-1\" src=\"media/imports/a.png\" name=\"First\" />\n    <media id=\"image-2\" src=\"media/imports/b.png\" name=\"Second\">\n      <alias>Front</alias>\n    </media>\n    <media id=\"image-3\" src=\"media/imports/c.png\" name=\"Third\" />\n  </variant>\n</entity>\n";
        let removed = remove_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            &[
                "image-1".to_owned(),
                "image-2".to_owned(),
                "image-3".to_owned(),
            ],
        )
        .expect("batch removal succeeds");
        assert!(!removed.contains("<media"));
        assert!(!removed.contains("<alias>Front</alias>"));
        assert!(removed.contains(
            "  <variant id=\"default\" name=\"Default\">\n    <desc>Short hair</desc>\n  </variant>\n"
        ));
    }

    #[test]
    fn remove_handles_inline_media_and_collapses_redundant_space() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\"><desc /><media id=\"image-1\" src=\"media/imports/a.png\" /><media id=\"image-2\" src=\"media/imports/b.png\" /></variant>\n</entity>\n";
        let removed = remove_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            &["image-1".to_owned()],
        )
        .expect("inline removal succeeds");
        assert!(removed.contains(
            "<variant id=\"default\" name=\"Default\"><desc /><media id=\"image-2\" src=\"media/imports/b.png\" /></variant>"
        ));

        let spaced = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\"><variant id=\"default\" name=\"Default\"><desc /> <media id=\"image-1\" src=\"media/imports/a.png\" /> <media id=\"image-2\" src=\"media/imports/b.png\" /></variant></entity>";
        let removed_spaced = remove_entity_variant_media(
            spaced,
            "entities/linxiao.xml",
            "default",
            &["image-1".to_owned()],
        )
        .expect("spaced inline removal succeeds");
        assert!(
            removed_spaced.contains(
                "<desc /> <media id=\"image-2\" src=\"media/imports/b.png\" /></variant>"
            )
        );
    }

    #[test]
    fn remove_rejects_invalid_requests() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\">\n  <variant id=\"default\" name=\"Default\">\n    <desc />\n    <media id=\"image-1\" src=\"media/imports/a.png\" />\n  </variant>\n  <variant id=\"empty\" name=\"Empty\" />\n</entity>\n";
        assert!(
            remove_entity_variant_media(source, "entities/linxiao.xml", "default", &[]).is_none()
        );
        assert!(
            remove_entity_variant_media(
                source,
                "entities/linxiao.xml",
                "default",
                &["image-1".to_owned(), "image-1".to_owned()],
            )
            .is_none()
        );
        assert!(
            remove_entity_variant_media(
                source,
                "entities/linxiao.xml",
                "default",
                &["missing".to_owned()],
            )
            .is_none()
        );
        assert!(
            remove_entity_variant_media(
                source,
                "entities/linxiao.xml",
                "empty",
                &["image-1".to_owned()],
            )
            .is_none()
        );
        assert!(
            remove_entity_variant_media(
                source,
                "entities/linxiao.xml",
                "missing",
                &["image-1".to_owned()],
            )
            .is_none()
        );
    }

    #[test]
    fn set_primary_on_single_line_entity_inserts_inline_without_newline() {
        let source = "<entity id=\"linxiao\" kind=\"character\" name=\"Lin Xiao\"><variant id=\"default\" name=\"Default\"><desc /><media id=\"image-1\" src=\"media/imports/a.png\" name=\"First\" /></variant></entity>";
        let result = insert_entity_variant_media(
            source,
            "entities/linxiao.xml",
            "default",
            "image-2",
            "media/imports/b.png",
            "Hero",
            EntityMediaPlacement::SetPrimary,
        )
        .expect("single-line set primary succeeds");
        assert!(result.became_primary());
        assert!(!result.updated_xml().contains('\n'));
        assert!(result.updated_xml().contains(
            "<desc /><media id=\"image-2\" src=\"media/imports/b.png\" name=\"Hero\" /> <media id=\"image-1\" src=\"media/imports/a.png\" name=\"First\" />"
        ));
    }
}
