use std::collections::BTreeSet;

use crate::contracts::EditError;
use crate::document::{
    Align, Atom, BlockContent, Leaf, LineEnding, List, Mark, OBJECT_REPLACEMENT, SourceDocument,
    TableCell, TableGrid,
};
use crate::html;

pub(crate) fn needs_html(content: &BlockContent) -> bool {
    if content.leaves().iter().any(|leaf| leaf_needs_html(leaf)) {
        return true;
    }
    match content {
        BlockContent::Table(grid) => table_needs_html(grid),
        BlockContent::Quote(children) => children.iter().any(needs_html),
        BlockContent::List(list) => list
            .items
            .iter()
            .any(|item| item.children.iter().any(needs_html)),
        BlockContent::Paragraph(_)
        | BlockContent::Heading { .. }
        | BlockContent::CodeBlock { .. }
        | BlockContent::ThematicBreak
        | BlockContent::Opaque(_) => false,
    }
}

fn leaf_needs_html(leaf: &Leaf) -> bool {
    matches!(
        leaf.align,
        Some(Align::Center | Align::Right | Align::Justify)
    ) || leaf.marks.iter().any(|span| {
        matches!(
            span.mark,
            Mark::Underline | Mark::Highlight | Mark::Superscript | Mark::Subscript
        )
    })
}

fn table_needs_html(grid: &TableGrid) -> bool {
    let Some(first) = grid.rows.first() else {
        return false;
    };
    if grid.column_aligns.contains(&Some(Align::Justify)) {
        return true;
    }
    let width = first.cells.len();
    let first_aligns: Vec<Option<Align>> = first.cells.iter().map(|cell| cell.align).collect();
    for (row_index, row) in grid.rows.iter().enumerate() {
        if row.cells.len() != width {
            return true;
        }
        for (cell_index, cell) in row.cells.iter().enumerate() {
            if cell.header != (row_index == 0) {
                return true;
            }
            if cell.align == Some(Align::Justify) {
                return true;
            }
            if cell.row_span > 1
                || cell.col_span > 1
                || cell.col_widths.is_some()
                || cell.paragraphs.len() != 1
                || cell.align != first_aligns.get(cell_index).copied().flatten()
            {
                return true;
            }
            if cell
                .paragraphs
                .iter()
                .any(|paragraph| paragraph.text.contains('\n') || leaf_needs_html(paragraph))
            {
                return true;
            }
        }
    }
    false
}

pub(crate) fn write_block(
    content: &BlockContent,
    line_ending: LineEnding,
) -> Result<String, EditError> {
    if needs_html(content) {
        return html::write_html_block(content);
    }
    if let BlockContent::Opaque(opaque) = content {
        return Ok(opaque.raw.clone());
    }
    let text = write_content(content);
    Ok(match line_ending {
        LineEnding::Lf => text,
        LineEnding::CrLf => text.replace('\n', "\r\n"),
    })
}

pub(crate) fn write_plain_block(
    content: &BlockContent,
    line_ending: LineEnding,
) -> Result<String, EditError> {
    let BlockContent::Paragraph(leaf) = content else {
        return Err(EditError::UnsupportedStructure);
    };
    if !leaf.marks.is_empty() || !leaf.atoms.is_empty() || leaf.align.is_some() {
        return Err(EditError::UnsupportedStructure);
    }
    let text = leaf.text.clone();
    Ok(match line_ending {
        LineEnding::Lf => text,
        LineEnding::CrLf => text.replace('\n', "\r\n"),
    })
}

pub(crate) fn serialize(document: &SourceDocument) -> Result<String, EditError> {
    document.reassemble(|content| {
        if document.plain {
            write_plain_block(content, document.line_ending)
        } else {
            write_block(content, document.line_ending)
        }
    })
}

fn write_content(content: &BlockContent) -> String {
    match content {
        BlockContent::Paragraph(leaf) => write_leaf_inline(leaf),
        BlockContent::Heading { level, text } => {
            format!(
                "{} {}",
                "#".repeat(*level as usize),
                write_leaf_inline(text)
            )
        }
        BlockContent::CodeBlock { fence, info, text } => {
            write_code_block(fence.as_deref(), info, &text.text)
        }
        BlockContent::Quote(children) => write_quote(children),
        BlockContent::List(list) => write_list(list),
        BlockContent::Table(grid) => write_table(grid),
        BlockContent::ThematicBreak => "---".to_string(),
        BlockContent::Opaque(opaque) => opaque.raw.clone(),
    }
}

fn write_code_block(fence: Option<&str>, info: &str, text: &str) -> String {
    let fence = match fence {
        Some(fence) if fence.len() >= 3 && fence_reusable(fence, text) => fence.to_string(),
        _ => {
            let longest = longest_run(text, '`');
            "`".repeat((longest + 1).max(3))
        }
    };
    format!("{fence}{info}\n{text}\n{fence}")
}

fn fence_reusable(fence: &str, text: &str) -> bool {
    let mut characters = fence.chars();
    let Some(character) = characters.next() else {
        return false;
    };
    if character != '`' && character != '~' {
        return false;
    }
    let length = fence.chars().count();
    if !characters.all(|value| value == character) {
        return false;
    }
    !text.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed
            .chars()
            .take_while(|value| *value == character)
            .count()
            >= length
    })
}

fn longest_run(text: &str, character: char) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for value in text.chars() {
        if value == character {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

fn write_quote(children: &[BlockContent]) -> String {
    let inner = children
        .iter()
        .map(write_content)
        .collect::<Vec<String>>()
        .join("\n\n");
    inner
        .split('\n')
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<String>>()
        .join("\n")
}

fn write_list(list: &List) -> String {
    let separator = if list.spread { "\n\n" } else { "\n" };
    let mut items = Vec::new();
    for (index, item) in list.items.iter().enumerate() {
        let marker = if list.ordered {
            let offset = u32::try_from(index).unwrap_or(u32::MAX);
            format!(
                "{}{}",
                list.start.saturating_add(offset),
                match list.marker {
                    ')' => ')',
                    _ => '.',
                }
            )
        } else {
            match list.marker {
                '*' => "*".to_string(),
                '+' => "+".to_string(),
                _ => "-".to_string(),
            }
        };
        let checkbox = match item.checked {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "",
        };
        let indent = " ".repeat(marker.chars().count() + 1);
        let mut blocks = item
            .children
            .iter()
            .map(write_content)
            .collect::<Vec<String>>();
        if blocks.is_empty() {
            blocks.push(String::new());
        }
        let body = blocks.join(separator);
        let mut lines = body.split('\n');
        let first = lines.next().unwrap_or("");
        let mut rendered = format!("{marker} {checkbox}{first}");
        for line in lines {
            rendered.push('\n');
            if !line.is_empty() {
                rendered.push_str(&indent);
                rendered.push_str(line);
            }
        }
        items.push(rendered);
    }
    items.join(separator)
}

fn write_table(grid: &TableGrid) -> String {
    let Some(header) = grid.rows.first() else {
        return String::new();
    };
    let width = header.cells.len();
    let mut lines = vec![write_table_row(header)];
    let separators: Vec<String> = (0..width)
        .map(
            |index| match grid.column_aligns.get(index).copied().flatten() {
                Some(Align::Left) => ":---".to_string(),
                Some(Align::Center) => ":---:".to_string(),
                Some(Align::Right | Align::Justify) => "---:".to_string(),
                None => "---".to_string(),
            },
        )
        .collect();
    lines.push(table_line(&separators));
    for row in &grid.rows[1..] {
        lines.push(write_table_row(row));
    }
    lines.join("\n")
}

fn write_table_row(row: &crate::document::TableRow) -> String {
    let cells: Vec<String> = row
        .cells
        .iter()
        .map(cell_text)
        .map(|text| text.replace('|', "\\|"))
        .collect();
    table_line(&cells)
}

fn table_line(cells: &[String]) -> String {
    let mut line = String::from("|");
    for cell in cells {
        line.push(' ');
        line.push_str(cell);
        line.push(' ');
        line.push('|');
    }
    line
}

fn cell_text(cell: &TableCell) -> String {
    cell.paragraphs
        .first()
        .map(write_leaf_inline)
        .unwrap_or_default()
}

fn write_leaf_inline(leaf: &Leaf) -> String {
    let mut boundaries = BTreeSet::new();
    boundaries.insert(0);
    boundaries.insert(leaf.text.len());
    for span in &leaf.marks {
        boundaries.insert(span.range.start.min(leaf.text.len()));
        boundaries.insert(span.range.end.min(leaf.text.len()));
    }
    let points: Vec<usize> = boundaries.into_iter().collect();
    let mut segments: Vec<(usize, usize, Vec<Mark>)> = Vec::new();
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if start >= end {
            continue;
        }
        let mut marks: Vec<Mark> = leaf
            .marks
            .iter()
            .filter(|span| span.range.start <= start && span.range.end >= end)
            .map(|span| span.mark.clone())
            .collect();
        marks.sort_by_key(mark_rank);
        marks.dedup();
        match segments.last_mut() {
            Some((_, previous_end, previous_marks))
                if *previous_end == start && *previous_marks == marks =>
            {
                *previous_end = end;
            }
            _ => segments.push((start, end, marks)),
        }
    }
    let mut output = String::new();
    let mut active: Vec<Mark> = Vec::new();
    let mut active_fence = String::new();
    let mut active_pad = false;
    for (start, end, marks) in segments {
        let common = active
            .iter()
            .zip(&marks)
            .take_while(|(left, right)| left == right)
            .count();
        for mark in active[common..].iter().rev() {
            match mark {
                Mark::Code => {
                    if active_pad {
                        output.push(' ');
                    }
                    output.push_str(&active_fence);
                }
                Mark::Link { href, title } => {
                    output.push(']');
                    output.push('(');
                    output.push_str(&write_destination(href, title));
                    output.push(')');
                }
                Mark::Bold => output.push_str("**"),
                Mark::Italic => output.push('*'),
                Mark::Strike => output.push_str("~~"),
                Mark::Underline | Mark::Highlight | Mark::Superscript | Mark::Subscript => {}
            }
        }
        for mark in &marks[common..] {
            match mark {
                Mark::Code => {
                    let (fence, pad) = code_fence_for(leaf, start, &marks);
                    active_fence = fence;
                    active_pad = pad;
                    output.push_str(&active_fence);
                    if active_pad {
                        output.push(' ');
                    }
                }
                Mark::Link { .. } => output.push('['),
                Mark::Bold => output.push_str("**"),
                Mark::Italic => output.push('*'),
                Mark::Strike => output.push_str("~~"),
                Mark::Underline | Mark::Highlight | Mark::Superscript | Mark::Subscript => {}
            }
        }
        let code = marks.iter().any(|mark| matches!(mark, Mark::Code));
        write_segment(leaf, start, end, code, &mut output);
        active = marks;
    }
    for mark in active.iter().rev() {
        match mark {
            Mark::Code => {
                if active_pad {
                    output.push(' ');
                }
                output.push_str(&active_fence);
            }
            Mark::Link { href, title } => {
                output.push(']');
                output.push('(');
                output.push_str(&write_destination(href, title));
                output.push(')');
            }
            Mark::Bold => output.push_str("**"),
            Mark::Italic => output.push('*'),
            Mark::Strike => output.push_str("~~"),
            Mark::Underline | Mark::Highlight | Mark::Superscript | Mark::Subscript => {}
        }
    }
    output
}

fn mark_rank(mark: &Mark) -> usize {
    match mark {
        Mark::Link { .. } => 0,
        Mark::Bold => 1,
        Mark::Italic => 2,
        Mark::Strike => 3,
        Mark::Code => 4,
        Mark::Underline | Mark::Highlight | Mark::Superscript | Mark::Subscript => 5,
    }
}

fn code_fence_for(leaf: &Leaf, start: usize, marks: &[Mark]) -> (String, bool) {
    let span = leaf.marks.iter().find(|span| {
        span.range.start <= start
            && span.range.end > start
            && marks.iter().any(|mark| mark == &span.mark)
            && matches!(span.mark, Mark::Code)
    });
    let range = span
        .map(|span| span.range.clone())
        .unwrap_or(start..leaf.text.len());
    let sampled = leaf.text.get(range).unwrap_or("");
    let fence = "`".repeat(longest_run(sampled, '`') + 1);
    let pad = sampled.starts_with('`') || sampled.ends_with('`');
    (fence, pad)
}

fn write_segment(leaf: &Leaf, start: usize, end: usize, code: bool, output: &mut String) {
    let text = leaf.text.as_str();
    let mut atoms_before = text[..start].matches(OBJECT_REPLACEMENT).count();
    let numeric_marker = if start == 0 {
        let digits = text
            .chars()
            .take_while(|value| value.is_ascii_digit())
            .map(char::len_utf8)
            .sum::<usize>();
        match text.get(digits..).and_then(|rest| rest.chars().next()) {
            Some('.') | Some(')') => Some(digits),
            _ => None,
        }
    } else {
        None
    };
    for (offset, character) in text[start..end].char_indices() {
        let position = start + offset;
        if character == OBJECT_REPLACEMENT {
            if let Some(atom) = leaf.atoms.get(atoms_before) {
                write_atom(atom, output);
            }
            atoms_before += 1;
            continue;
        }
        if code {
            output.push(character);
            continue;
        }
        if character == '\n' {
            output.push('\\');
            output.push('\n');
            continue;
        }
        if position == 0 && matches!(character, '#' | '>' | '-' | '+' | '=') {
            output.push('\\');
        }
        if numeric_marker == Some(position) {
            output.push('\\');
        }
        if matches!(character, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '~') {
            output.push('\\');
        }
        output.push(character);
    }
}

fn write_atom(atom: &Atom, output: &mut String) {
    output.push_str("![");
    for character in atom.alt.chars() {
        if matches!(character, '\\' | '`' | '*' | '_' | '[' | ']' | '<') {
            output.push('\\');
        }
        output.push(character);
    }
    output.push_str("](");
    output.push_str(&write_destination(&atom.src, &atom.title));
    output.push(')');
}

fn write_destination(url: &str, title: &Option<String>) -> String {
    let url = url.replace('\n', "%0A").replace('\r', "%0D");
    let mut destination = if url.contains([' ', '(', ')', '<', '>']) {
        format!("<{}>", url.replace('<', "\\<").replace('>', "\\>"))
    } else {
        url
    };
    if let Some(title) = title {
        destination.push_str(" \"");
        destination.push_str(
            &title
                .replace('\n', "%0A")
                .replace('\r', "%0D")
                .replace('"', "\\\""),
        );
        destination.push('"');
    }
    destination
}

/// Removes the backslash escapes that the writer adds, so that text goes to a reader who sees the
/// characters and not rendered Markdown. Code spans and fenced code keep their backslashes.
pub fn unescape_markdown(source: &str) -> String {
    rewrite_backslashes(source, true)
}

/// Doubles the backslashes in text that [`unescape_markdown`] returned, so that they survive when an
/// editor loads the text as Markdown again.
pub fn escape_backslashes(text: &str) -> String {
    rewrite_backslashes(text, false)
}

fn rewrite_backslashes(source: &str, unescape: bool) -> String {
    let mut output = String::with_capacity(source.len());
    let mut fence: Option<&str> = None;
    let mut rest = source;
    let mut line_start = true;
    while let Some(character) = rest.chars().next() {
        if line_start {
            let end = rest.find('\n').map_or(rest.len(), |index| index + 1);
            let line = &rest[..end];
            let marker = fence_marker(line);
            let is_fence_line = match (fence, marker) {
                (Some(open), Some(run)) => run.starts_with(open),
                (None, Some(_)) => true,
                (_, None) => false,
            };
            if is_fence_line {
                fence = if fence.is_some() { None } else { marker };
            }
            if is_fence_line || fence.is_some() {
                output.push_str(line);
                rest = &rest[end..];
                continue;
            }
        }
        line_start = character == '\n';
        if character == '`' {
            let run = &rest[..rest.len() - rest.trim_start_matches('`').len()];
            let end = code_span_end(rest, run.len()).unwrap_or(run.len());
            output.push_str(&rest[..end]);
            rest = &rest[end..];
            continue;
        }
        rest = &rest[character.len_utf8()..];
        if character == '\\' && !unescape {
            output.push_str("\\\\");
            continue;
        }
        if character == '\\'
            && let Some(escaped) = rest.chars().next()
            && "\\`*_[]<~#>-+=.)\n".contains(escaped)
        {
            output.push(escaped);
            rest = &rest[escaped.len_utf8()..];
            line_start = escaped == '\n';
            continue;
        }
        output.push(character);
    }
    output
}

fn fence_marker(line: &str) -> Option<&str> {
    let content = line.trim_start_matches([' ', '\t', '>']);
    let character = content.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = content.len() - content.trim_start_matches(character).len();
    let info = &content[length..];
    (length >= 3 && !(character == '`' && info.contains('`'))).then(|| &content[..length])
}

fn code_span_end(text: &str, length: usize) -> Option<usize> {
    let mut offset = length;
    while let Some(start) = text[offset..].find('`').map(|index| offset + index) {
        let run = text[start..].len() - text[start..].trim_start_matches('`').len();
        offset = start + run;
        if run == length {
            return Some(offset);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Block, ListItem, MarkSpan, TableRow};
    use crate::parse::{parse_document, parse_fragment};

    const README: &str = include_str!("../tests/fixtures/readme-mixed-html.md");
    const COMPLEX: &str = include_str!("../tests/fixtures/complex-html-table.md");
    const DOCS_README: &str = include_str!("../tests/fixtures/docs-readme.md");
    const TASK_LIST: &str = include_str!("../tests/fixtures/task-list-and-table.md");

    fn paragraph(text: &str) -> Leaf {
        Leaf {
            text: text.to_string(),
            ..Leaf::default()
        }
    }

    fn cell(text: &str, header: bool, align: Option<Align>) -> TableCell {
        TableCell {
            header,
            row_span: 1,
            col_span: 1,
            col_widths: None,
            align,
            paragraphs: vec![paragraph(text)],
        }
    }

    #[test]
    fn editing_one_paragraph_keeps_other_blocks_byte_identical() {
        for fixture in [COMPLEX, README] {
            let mut document = parse_document(fixture).expect("fixture parses");
            let index = document
                .blocks
                .iter()
                .position(|block| matches!(block.content(), BlockContent::Paragraph(_)))
                .expect("fixture has a paragraph");
            document.blocks[index] =
                document.blocks[index].with_content(BlockContent::Paragraph(paragraph("新的段落")));
            let output = serialize(&document).expect("document serializes");
            for (block_index, block) in document.blocks.iter().enumerate() {
                if block_index == index || block.is_empty_paragraph() {
                    continue;
                }
                let range = block
                    .source
                    .clone()
                    .expect("fixture block keeps its source");
                assert!(
                    output.contains(&fixture[range]),
                    "block {block_index} changed"
                );
            }
            assert!(output.contains("新的段落"));
        }
        let complex = parse_document(COMPLEX).expect("fixture parses");
        let output = serialize(&complex).expect("document serializes");
        assert!(output.contains("<table style=\"min-width: 75px\">"));
        assert!(
            output
                .contains("../assets/documentAttachments/3f2a9c1e-5b7d-4e8a-9c0f-1a2b3c4d5e6f.png")
        );
    }

    #[test]
    fn gfm_table_writes_compact_rows() {
        let grid = TableGrid::from_rows(
            vec![
                TableRow::new(vec![
                    cell("a", true, None),
                    cell("b", true, Some(Align::Center)),
                    cell("", true, None),
                ]),
                TableRow::new(vec![
                    cell("d", false, None),
                    cell("", false, Some(Align::Center)),
                    cell("f", false, None),
                ]),
            ],
            vec![None, Some(Align::Center), None],
        );
        assert_eq!(
            write_block(&BlockContent::Table(grid), LineEnding::Lf).expect("table writes"),
            "| a | b |  |\n| --- | :---: | --- |\n| d |  | f |"
        );
    }

    #[test]
    fn inline_marks_write_markdown() {
        let mut leaf = paragraph("粗斜删除代码链接");
        let bold_end = "粗".len();
        leaf.marks.push(MarkSpan {
            range: 0..bold_end,
            mark: Mark::Bold,
        });
        let italic_start = "粗".len();
        let italic_end = italic_start + "斜".len();
        leaf.marks.push(MarkSpan {
            range: italic_start..italic_end,
            mark: Mark::Italic,
        });
        let strike_start = italic_end;
        let strike_end = strike_start + "删除".len();
        leaf.marks.push(MarkSpan {
            range: strike_start..strike_end,
            mark: Mark::Strike,
        });
        let code_start = strike_end;
        let code_end = code_start + "代码".len();
        leaf.marks.push(MarkSpan {
            range: code_start..code_end,
            mark: Mark::Code,
        });
        let link_start = code_end;
        let link_end = link_start + "链接".len();
        leaf.marks.push(MarkSpan {
            range: link_start..link_end,
            mark: Mark::Link {
                href: "notes/a b.md".to_string(),
                title: Some("说明".to_string()),
            },
        });
        leaf.text.push(OBJECT_REPLACEMENT);
        leaf.atoms.push(Atom {
            src: "images/a b.png".to_string(),
            alt: "图".to_string(),
            title: None,
            width: None,
            height: None,
        });
        assert_eq!(
            write_leaf_inline(&leaf),
            "**粗***斜*~~删除~~`代码`[链接](<notes/a b.md> \"说明\")![图](<images/a b.png>)"
        );
        let mut ticks = paragraph("a`b");
        ticks.marks.push(MarkSpan {
            range: 0..ticks.text.len(),
            mark: Mark::Code,
        });
        assert_eq!(write_leaf_inline(&ticks), "``a`b``");
    }

    #[test]
    fn unescaping_restores_typed_text_and_leaves_code_alone() {
        for typed in [
            "#shot",
            "# not a heading",
            "- not a list",
            "1. not a list",
            "snake_case *stars* [x] <tag> ~a~ `b` C:\\new \\_",
            "first\nsecond_line",
        ] {
            assert_eq!(
                unescape_markdown(&write_leaf_inline(&paragraph(typed))),
                typed
            );
            assert_eq!(unescape_markdown(&escape_backslashes(typed)), typed);
        }
        for source in [
            "`a\\_b` ``c`\\_``",
            "```sh\necho \\_\n```",
            "> ~~~\n> \\#\n> ~~~",
            "**bold** and @{node}",
        ] {
            assert_eq!(unescape_markdown(source), source);
            assert_eq!(escape_backslashes(source), source);
        }
        assert_eq!(
            unescape_markdown("```\n\\_\n```\na\\_b"),
            "```\n\\_\n```\na_b"
        );
        assert_eq!(unescape_markdown("`open a\\_b"), "`open a_b");
        assert_eq!(unescape_markdown("end\\"), "end\\");
    }

    #[test]
    fn markdown_special_characters_are_escaped() {
        assert_eq!(write_leaf_inline(&paragraph("# 标题")), "\\# 标题");
        assert_eq!(write_leaf_inline(&paragraph("1. 项目")), "1\\. 项目");
        assert_eq!(write_leaf_inline(&paragraph("- 项目")), "\\- 项目");
        assert_eq!(
            write_leaf_inline(&paragraph("a*_[]\\`<")),
            "a\\*\\_\\[\\]\\\\\\`\\<"
        );
        assert_eq!(write_leaf_inline(&paragraph("a~b")), "a\\~b");
    }

    #[test]
    fn destinations_do_not_emit_raw_newlines() {
        let mut leaf = paragraph("x");
        leaf.text.push(OBJECT_REPLACEMENT);
        leaf.atoms.push(Atom {
            src: "a\nb\r.png".to_string(),
            alt: String::new(),
            title: Some("t\ntitle\r".to_string()),
            width: None,
            height: None,
        });
        let written = write_leaf_inline(&leaf);
        assert!(!written.contains('\n'));
        assert!(!written.contains('\r'));
        assert!(written.contains("a%0Ab%0D.png"), "{written}");
        assert!(written.contains("t%0Atitle%0D"), "{written}");
    }

    #[test]
    fn justified_tables_write_html_alignment() {
        let grid = TableGrid::from_rows(
            vec![
                TableRow::new(vec![
                    cell("a", true, Some(Align::Justify)),
                    cell("b", true, Some(Align::Justify)),
                ]),
                TableRow::new(vec![
                    cell("c", false, Some(Align::Justify)),
                    cell("d", false, Some(Align::Justify)),
                ]),
            ],
            vec![Some(Align::Justify), Some(Align::Justify)],
        );
        let content = BlockContent::Table(grid);
        assert!(needs_html(&content));
        let document = SourceDocument::new(
            String::new(),
            vec![Block::new(content, String::new())],
            String::new(),
            LineEnding::Lf,
        );
        let written = serialize(&document).expect("table serializes");
        assert!(written.contains("text-align: justify"), "{written}");
        assert!(!written.contains("---:"), "{written}");
    }

    #[test]
    fn code_block_fence_grows_past_content() {
        let content = BlockContent::CodeBlock {
            fence: Some("```".to_string()),
            info: String::new(),
            text: paragraph("a\n```\nb"),
        };
        let output = write_block(&content, LineEnding::Lf).expect("code block writes");
        assert_eq!(output, "````\na\n```\nb\n````");
        let indented = BlockContent::CodeBlock {
            fence: None,
            info: "rust".to_string(),
            text: paragraph("fn main() {}"),
        };
        assert_eq!(
            write_block(&indented, LineEnding::Lf).expect("code block writes"),
            "```rust\nfn main() {}\n```"
        );
    }

    #[test]
    fn lists_keep_marker_start_and_task_state() {
        let list = BlockContent::List(List {
            ordered: true,
            start: 3,
            spread: false,
            marker: ')',
            items: vec![
                ListItem {
                    checked: None,
                    children: vec![BlockContent::Paragraph(paragraph("一"))],
                },
                ListItem {
                    checked: Some(true),
                    children: vec![BlockContent::Paragraph(paragraph("二"))],
                },
            ],
        });
        assert_eq!(
            write_block(&list, LineEnding::Lf).expect("list writes"),
            "3) 一\n4) [x] 二"
        );
        let bullet = BlockContent::List(List {
            ordered: false,
            start: 1,
            spread: false,
            marker: '*',
            items: vec![ListItem {
                checked: Some(false),
                children: vec![BlockContent::Paragraph(paragraph("任务"))],
            }],
        });
        assert_eq!(
            write_block(&bullet, LineEnding::Lf).expect("list writes"),
            "* [ ] 任务"
        );
    }

    #[test]
    fn crlf_documents_write_crlf_in_edited_blocks() {
        let source = DOCS_README.replace('\n', "\r\n");
        let mut document = parse_document(&source).expect("fixture parses");
        let index = document
            .blocks
            .iter()
            .position(|block| matches!(block.content(), BlockContent::Paragraph(_)))
            .expect("fixture has a paragraph");
        document.blocks[index] = document.blocks[index]
            .with_content(BlockContent::Paragraph(paragraph("第一行\n第二行")));
        let output = serialize(&document).expect("document serializes");
        assert!(output.contains("第一行\\\r\n第二行"));
        assert!(!output.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn needs_html_matches_legacy_rules() {
        let plain = TableGrid::from_rows(
            vec![TableRow::new(vec![
                cell("a", true, None),
                cell("b", true, None),
            ])],
            vec![None, None],
        );
        assert!(!needs_html(&BlockContent::Table(plain.clone())));

        let mut ragged = plain.clone();
        ragged
            .rows
            .push(std::sync::Arc::new(TableRow::new(vec![cell("a", false, None)])));
        assert!(needs_html(&BlockContent::Table(ragged)));

        let mut header = plain.clone();
        header.row_mut(0).expect("row").cells[0].header = false;
        assert!(needs_html(&BlockContent::Table(header)));

        let mut second_header = plain.clone();
        second_header.rows.push(std::sync::Arc::new(TableRow::new(vec![
            cell("a", true, None),
            cell("b", false, None),
        ])));
        assert!(needs_html(&BlockContent::Table(second_header)));

        let mut spans = plain.clone();
        spans.row_mut(0).expect("row").cells[0].row_span = 2;
        assert!(needs_html(&BlockContent::Table(spans)));

        let mut widths = plain.clone();
        widths.row_mut(0).expect("row").cells[0].col_widths = Some(vec![25]);
        assert!(needs_html(&BlockContent::Table(widths)));

        let mut paragraphs = plain.clone();
        paragraphs.row_mut(0).expect("row").cells[0]
            .paragraphs
            .push(paragraph("另一个"));
        assert!(needs_html(&BlockContent::Table(paragraphs)));

        let mut alignment = plain.clone();
        alignment.rows.push(std::sync::Arc::new(TableRow::new(vec![
            cell("a", false, Some(Align::Center)),
            cell("b", false, None),
        ])));
        assert!(needs_html(&BlockContent::Table(alignment)));

        let mut newline = plain.clone();
        newline.row_mut(0).expect("row").cells[0].paragraphs[0] = paragraph("a\nb");
        assert!(needs_html(&BlockContent::Table(newline)));

        for mark in [
            Mark::Underline,
            Mark::Highlight,
            Mark::Superscript,
            Mark::Subscript,
        ] {
            let mut leaf = paragraph("a");
            leaf.marks.push(MarkSpan { range: 0..1, mark });
            assert!(needs_html(&BlockContent::Paragraph(leaf)));
        }
        for align in [Align::Center, Align::Right, Align::Justify] {
            let mut leaf = paragraph("a");
            leaf.align = Some(align);
            assert!(needs_html(&BlockContent::Paragraph(leaf)));
        }
        let mut left = paragraph("a");
        left.align = Some(Align::Left);
        assert!(!needs_html(&BlockContent::Paragraph(left)));

        let nested = BlockContent::List(List {
            ordered: false,
            start: 1,
            spread: false,
            marker: '-',
            items: vec![ListItem {
                checked: None,
                children: vec![BlockContent::Paragraph({
                    let mut leaf = paragraph("a");
                    leaf.align = Some(Align::Right);
                    leaf
                })],
            }],
        });
        assert!(needs_html(&nested));
    }

    #[test]
    fn written_blocks_reparse_to_same_content() {
        for fixture in [README, DOCS_README, TASK_LIST, COMPLEX] {
            let document = parse_document(fixture).expect("fixture parses");
            for block in &document.blocks {
                if needs_html(block.content()) {
                    continue;
                }
                let written = write_block(block.content(), LineEnding::Lf).expect("block writes");
                let reparsed = parse_fragment(&written).expect("written block parses");
                assert_eq!(
                    reparsed,
                    vec![block.content().clone()],
                    "block does not round trip: {written}"
                );
            }
        }
    }

    #[test]
    fn write_list_saturates_near_u32_max() {
        let content = BlockContent::List(List {
            ordered: true,
            start: u32::MAX,
            spread: false,
            marker: '.',
            items: vec![
                ListItem {
                    checked: None,
                    children: vec![BlockContent::Paragraph(paragraph("first"))],
                },
                ListItem {
                    checked: None,
                    children: vec![BlockContent::Paragraph(paragraph("second"))],
                },
            ],
        });
        let written = write_block(&content, LineEnding::Lf).expect("block writes");
        assert_eq!(
            written,
            format!("{}. first\n{}. second", u32::MAX, u32::MAX)
        );
    }
}
