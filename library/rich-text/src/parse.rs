use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use markdown::mdast::{self, AlignKind, Node};
use markdown::unist::Position as MarkdownPosition;
use markdown::{Constructs, ParseOptions};

use crate::contracts::EditError;
use crate::document::{
    Align, Atom, Block, BlockContent, LEAF_INDEX_LIMIT, Leaf, LineEnding, List, ListItem,
    Mark, MarkSpan, OBJECT_REPLACEMENT, Opaque, OpaqueReason, SourceDocument, TableCell, TableGrid,
    TableRow,
};
use crate::html;
use crate::table;

type Definitions = HashMap<String, (String, Option<String>)>;

pub(crate) fn parse_document(source: &str) -> Result<SourceDocument, EditError> {
    parse_document_with(
        source,
        Constructs {
            frontmatter: true,
            ..Constructs::gfm()
        },
    )
}

pub(crate) fn parse_plain_document(source: &str) -> Result<SourceDocument, EditError> {
    let started = Instant::now();
    let line_ending = if source.contains("\r\n") {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    };
    let mut blocks = Vec::new();
    let mut previous_end = 0usize;
    let mut paragraph_start = None;
    let mut paragraph_end = 0usize;
    let mut line_start = 0usize;
    while line_start < source.len() {
        let line_end = source[line_start..]
            .find('\n')
            .map_or(source.len(), |index| line_start + index + 1);
        let content = source
            .get(line_start..line_end)
            .ok_or_else(|| refuse("parse_failed"))?
            .trim_end_matches(['\n', '\r']);
        let content_end = line_start + content.len();
        if content.trim_matches([' ', '\t']).is_empty() {
            if let Some(start) = paragraph_start.take() {
                push_plain_paragraph(
                    source,
                    start,
                    paragraph_end,
                    &mut previous_end,
                    &mut blocks,
                )?;
            }
        } else {
            paragraph_start.get_or_insert(line_start);
            paragraph_end = content_end;
        }
        line_start = line_end;
    }
    if let Some(start) = paragraph_start {
        push_plain_paragraph(source, start, paragraph_end, &mut previous_end, &mut blocks)?;
    }
    let trailing = source
        .get(previous_end..)
        .ok_or_else(|| refuse("parse_failed"))?
        .to_string();
    let mut document = SourceDocument::new(source.to_string(), blocks, trailing, line_ending);
    document.plain = true;
    tracing::debug!(
        blocks = document.blocks.len(),
        bytes = source.len(),
        duration_ms = started.elapsed().as_millis() as u64,
        "plain text parsed"
    );
    Ok(document)
}

fn push_plain_paragraph(
    source: &str,
    start: usize,
    end: usize,
    previous_end: &mut usize,
    blocks: &mut Vec<Block>,
) -> Result<(), EditError> {
    let gap = source
        .get(*previous_end..start)
        .ok_or_else(|| refuse("overlapping_blocks"))?;
    let raw = source
        .get(start..end)
        .ok_or_else(|| refuse("overlapping_blocks"))?;
    let text = raw.replace("\r\n", "\n");
    let content = BlockContent::Paragraph(Leaf::plain(&text));
    blocks.push(Block::from_parsed(
        Arc::new(content),
        Arc::from(gap),
        Some(start..end),
    ));
    *previous_end = end;
    Ok(())
}

fn parse_document_with(source: &str, constructs: Constructs) -> Result<SourceDocument, EditError> {
    let started = Instant::now();
    let options = ParseOptions {
        constructs,
        ..ParseOptions::gfm()
    };
    let root = match markdown::to_mdast(source, &options) {
        Ok(Node::Root(root)) => root,
        Ok(_) => return Err(refuse("parse_failed")),
        Err(_) => return Err(refuse("parse_failed")),
    };
    let root = Node::Root(root);
    let mut definitions = Definitions::new();
    collect_definitions(&root, &mut definitions);
    let children = match &root {
        Node::Root(root) => &root.children,
        _ => return Err(refuse("parse_failed")),
    };
    let mut blocks = Vec::new();
    let mut previous_end = 0;
    let mut opaque_blocks = 0;
    for child in children {
        let (start, end) = child
            .position()
            .and_then(position_range)
            .ok_or_else(|| refuse("parse_failed"))?;
        if start < previous_end || start > end || end > source.len() {
            return Err(refuse("overlapping_blocks"));
        }
        let gap = source
            .get(previous_end..start)
            .ok_or_else(|| refuse("overlapping_blocks"))?;
        let raw = source
            .get(start..end)
            .ok_or_else(|| refuse("overlapping_blocks"))?;
        let content = match block_content(child, source, &definitions) {
            Ok(content) => content,
            Err(reason) => BlockContent::Opaque(Opaque {
                reason,
                raw: raw.to_string(),
            }),
        };
        if matches!(content, BlockContent::Opaque(_)) {
            opaque_blocks += 1;
        }
        if content.leaf_count() > LEAF_INDEX_LIMIT as usize {
            return Err(refuse("leaf_limit"));
        }
        let content = Arc::new(content);
        blocks.push(Block::from_parsed(
            content,
            Arc::from(gap),
            Some(start..end),
        ));
        previous_end = end;
    }
    let trailing = source[previous_end..].to_string();
    let line_ending = if source.contains("\r\n") {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    };
    let document = SourceDocument::new(source.to_string(), blocks, trailing, line_ending);
    tracing::debug!(
        blocks = document.blocks.len(),
        opaque_blocks,
        bytes = source.len(),
        duration_ms = started.elapsed().as_millis() as u64,
        "rich text parsed"
    );
    Ok(document)
}

pub(crate) fn parse_fragment(text: &str) -> Result<Vec<BlockContent>, EditError> {
    fragment_blocks(parse_document(text)?)
}

pub(crate) fn parse_plain_fragment(text: &str) -> Result<Vec<BlockContent>, EditError> {
    fragment_blocks(parse_plain_document(text)?)
}

fn fragment_blocks(document: SourceDocument) -> Result<Vec<BlockContent>, EditError> {
    Ok(document
        .blocks
        .into_iter()
        .map(|block| std::sync::Arc::unwrap_or_clone(block.content))
        .collect())
}

fn refuse(reason: &str) -> EditError {
    tracing::debug!(reason, "rich text parse refused");
    EditError::UnsupportedStructure
}

fn position_range(position: &MarkdownPosition) -> Option<(usize, usize)> {
    (position.start.offset <= position.end.offset)
        .then_some((position.start.offset, position.end.offset))
}

fn collect_definitions(node: &Node, definitions: &mut Definitions) {
    if let Node::Definition(definition) = node {
        definitions
            .entry(definition.identifier.to_lowercase())
            .or_insert_with(|| (definition.url.clone(), definition.title.clone()));
    }
    for child in children(node) {
        collect_definitions(child, definitions);
    }
}

fn children(node: &Node) -> &[Node] {
    match node {
        Node::Root(node) => &node.children,
        Node::Blockquote(node) => &node.children,
        Node::FootnoteDefinition(node) => &node.children,
        Node::List(node) => &node.children,
        Node::ListItem(node) => &node.children,
        Node::Paragraph(node) => &node.children,
        Node::Heading(node) => &node.children,
        Node::Emphasis(node) => &node.children,
        Node::Strong(node) => &node.children,
        Node::Delete(node) => &node.children,
        Node::Link(node) => &node.children,
        Node::LinkReference(node) => &node.children,
        Node::Table(node) => &node.children,
        Node::TableRow(node) => &node.children,
        Node::TableCell(node) => &node.children,
        _ => &[],
    }
}

fn block_content(
    node: &Node,
    source: &str,
    definitions: &Definitions,
) -> Result<BlockContent, OpaqueReason> {
    match node {
        Node::Paragraph(paragraph) => Ok(BlockContent::Paragraph(inline_leaf(
            &paragraph.children,
            definitions,
        )?)),
        Node::Heading(heading) => Ok(BlockContent::Heading {
            level: heading.depth,
            text: inline_leaf(&heading.children, definitions)?,
        }),
        Node::Code(code) => {
            let info = match (&code.lang, &code.meta) {
                (Some(lang), Some(meta)) => format!("{lang} {meta}"),
                (Some(lang), None) => lang.clone(),
                (None, Some(meta)) => meta.clone(),
                (None, None) => String::new(),
            };
            Ok(BlockContent::CodeBlock {
                fence: code_fence(node, source),
                info,
                text: Leaf::plain(&code.value.replace("\r\n", "\n")),
            })
        }
        Node::Blockquote(quote) => {
            let mut contents = Vec::new();
            for child in &quote.children {
                contents.push(block_content(child, source, definitions)?);
            }
            Ok(BlockContent::Quote(contents))
        }
        Node::List(list) => {
            let mut items = Vec::new();
            for child in &list.children {
                let Node::ListItem(item) = child else {
                    return Err(OpaqueReason::Unsupported);
                };
                let mut contents = Vec::new();
                for grandchild in &item.children {
                    contents.push(block_content(grandchild, source, definitions)?);
                }
                if contents.is_empty() {
                    contents.push(BlockContent::Paragraph(Leaf::default()));
                }
                items.push(ListItem {
                    checked: item.checked,
                    children: contents,
                });
            }
            Ok(BlockContent::List(List {
                ordered: list.ordered,
                start: list.start.unwrap_or(1),
                spread: list.spread,
                marker: list_marker(node, source, list.ordered),
                items,
            }))
        }
        Node::Table(table) => Ok(BlockContent::Table(table_grid(table, definitions)?)),
        Node::ThematicBreak(_) => Ok(BlockContent::ThematicBreak),
        Node::Html(html_node) => {
            if html_node
                .value
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("<table")
            {
                match table::parse_table_html(&html_node.value) {
                    Ok(grid) => Ok(BlockContent::Table(grid)),
                    Err(_) => Err(OpaqueReason::LegacyTable),
                }
            } else {
                html::parse_legacy_block(&html_node.value).ok_or(OpaqueReason::RawHtml)
            }
        }
        Node::Yaml(_) | Node::Toml(_) => Err(OpaqueReason::FrontMatter),
        Node::Definition(_) => Err(OpaqueReason::Definition),
        Node::FootnoteDefinition(_) => Err(OpaqueReason::Footnote),
        _ => Err(OpaqueReason::Unsupported),
    }
}

fn code_fence(node: &Node, source: &str) -> Option<String> {
    let raw = raw_of(node, source)?;
    let first = raw.lines().next()?.trim_start();
    let character = first.chars().next()?;
    if character != '`' && character != '~' {
        return None;
    }
    let length = first
        .chars()
        .take_while(|value| *value == character)
        .count();
    (length >= 3).then(|| std::iter::repeat_n(character, length).collect())
}

fn list_marker(node: &Node, source: &str, ordered: bool) -> char {
    let raw = raw_of(node, source).unwrap_or("");
    let trimmed = raw.trim_start();
    if ordered {
        let marker = trimmed
            .trim_start_matches(|character: char| character.is_ascii_digit())
            .chars()
            .next();
        match marker {
            Some('.') => '.',
            Some(')') => ')',
            _ => '.',
        }
    } else {
        match trimmed.chars().next() {
            Some('-') => '-',
            Some('*') => '*',
            Some('+') => '+',
            _ => '-',
        }
    }
}

fn raw_of<'source>(node: &Node, source: &'source str) -> Option<&'source str> {
    let (start, end) = node.position().and_then(position_range)?;
    source.get(start..end)
}

fn table_grid(table: &mdast::Table, definitions: &Definitions) -> Result<TableGrid, OpaqueReason> {
    let column_aligns: Vec<Option<Align>> =
        table.align.iter().map(|align| align_of(*align)).collect();
    let mut rows = Vec::new();
    for (row_index, child) in table.children.iter().enumerate() {
        let Node::TableRow(row) = child else {
            return Err(OpaqueReason::Unsupported);
        };
        let mut cells = Vec::new();
        for (cell_index, cell) in row.children.iter().enumerate() {
            let Node::TableCell(cell) = cell else {
                return Err(OpaqueReason::Unsupported);
            };
            cells.push(TableCell {
                header: row_index == 0,
                row_span: 1,
                col_span: 1,
                col_widths: None,
                align: column_aligns.get(cell_index).copied().flatten(),
                paragraphs: vec![inline_leaf(&cell.children, definitions)?],
            });
        }
        rows.push(TableRow::new(cells));
    }
    Ok(TableGrid::from_rows(rows, column_aligns))
}

fn align_of(align: AlignKind) -> Option<Align> {
    match align {
        AlignKind::Left => Some(Align::Left),
        AlignKind::Center => Some(Align::Center),
        AlignKind::Right => Some(Align::Right),
        AlignKind::None => None,
    }
}

fn inline_leaf(children: &[Node], definitions: &Definitions) -> Result<Leaf, OpaqueReason> {
    let mut leaf = Leaf::default();
    for child in children {
        append_inline(child, &mut leaf, definitions)?;
    }
    leaf.marks.retain(|span| span.range.start < span.range.end);
    leaf.marks.dedup();
    Ok(leaf)
}

fn append_inline(
    node: &Node,
    leaf: &mut Leaf,
    definitions: &Definitions,
) -> Result<(), OpaqueReason> {
    match node {
        Node::Text(text) => {
            push_text(leaf, &text.value);
            Ok(())
        }
        Node::Emphasis(emphasis) => {
            append_marked(&emphasis.children, leaf, definitions, Mark::Italic)
        }
        Node::Strong(strong) => append_marked(&strong.children, leaf, definitions, Mark::Bold),
        Node::Delete(delete) => append_marked(&delete.children, leaf, definitions, Mark::Strike),
        Node::InlineCode(code) => {
            let start = leaf.text.len();
            push_text(leaf, &code.value);
            if leaf.text.len() > start {
                leaf.marks.push(MarkSpan {
                    range: start..leaf.text.len(),
                    mark: Mark::Code,
                });
            }
            Ok(())
        }
        Node::Link(link) => append_marked(
            &link.children,
            leaf,
            definitions,
            Mark::Link {
                href: link.url.clone(),
                title: link.title.clone(),
            },
        ),
        Node::LinkReference(reference) => {
            let (href, title) = definitions
                .get(&reference.identifier.to_lowercase())
                .cloned()
                .ok_or(OpaqueReason::Unsupported)?;
            append_marked(
                &reference.children,
                leaf,
                definitions,
                Mark::Link { href, title },
            )
        }
        Node::Image(image) => {
            push_atom(
                leaf,
                Atom {
                    src: image.url.clone(),
                    alt: image.alt.clone(),
                    title: image.title.clone(),
                    width: None,
                    height: None,
                },
            );
            Ok(())
        }
        Node::ImageReference(reference) => {
            let (src, title) = definitions
                .get(&reference.identifier.to_lowercase())
                .cloned()
                .ok_or(OpaqueReason::Unsupported)?;
            push_atom(
                leaf,
                Atom {
                    src,
                    alt: reference.alt.clone(),
                    title,
                    width: None,
                    height: None,
                },
            );
            Ok(())
        }
        Node::Break(_) => {
            leaf.text.push('\n');
            Ok(())
        }
        Node::Html(_) => Err(OpaqueReason::InlineHtml),
        _ => Err(OpaqueReason::Unsupported),
    }
}

fn append_marked(
    children: &[Node],
    leaf: &mut Leaf,
    definitions: &Definitions,
    mark: Mark,
) -> Result<(), OpaqueReason> {
    let start = leaf.text.len();
    for child in children {
        append_inline(child, leaf, definitions)?;
    }
    if leaf.text.len() > start {
        leaf.marks.push(MarkSpan {
            range: start..leaf.text.len(),
            mark,
        });
    }
    Ok(())
}

fn push_text(leaf: &mut Leaf, text: &str) {
    for character in text.replace("\r\n", "\n").chars() {
        if character != OBJECT_REPLACEMENT {
            leaf.text.push(character);
        }
    }
}

fn push_atom(leaf: &mut Leaf, atom: Atom) {
    leaf.text.push(OBJECT_REPLACEMENT);
    leaf.atoms.push(atom);
}

#[cfg(test)]
mod tests {
    use super::*;

    const README: &str = include_str!("../tests/fixtures/readme-mixed-html.md");
    const DOCS_README: &str = include_str!("../tests/fixtures/docs-readme.md");
    const TASK_LIST: &str = include_str!("../tests/fixtures/task-list-and-table.md");
    const COMPLEX_TABLE: &str = include_str!("../tests/fixtures/complex-html-table.md");

    fn reassemble(document: &SourceDocument) -> String {
        document
            .reassemble(|_| Err(EditError::InvalidEdit))
            .expect("pristine documents reassemble")
    }

    #[test]
    fn unedited_fixtures_reassemble_to_identical_bytes() {
        let crlf = DOCS_README.replace('\n', "\r\n");
        let samples = [
            README,
            DOCS_README,
            TASK_LIST,
            COMPLEX_TABLE,
            crlf.as_str(),
            "",
            "   \n\t\n",
            "\u{FEFF}# title\n",
        ];
        for sample in samples {
            let document = parse_document(sample).expect("fixture parses");
            assert_eq!(reassemble(&document), sample);
        }
    }

    #[test]
    fn block_ranges_cover_source_in_order() {
        for sample in [README, DOCS_README, TASK_LIST, COMPLEX_TABLE] {
            let document = parse_document(sample).expect("fixture parses");
            let mut previous_end = 0;
            for block in &document.blocks {
                let range = block.source.clone().expect("blocks keep source ranges");
                assert!(range.start >= previous_end);
                assert!(sample.is_char_boundary(range.start));
                assert!(sample.is_char_boundary(range.end));
                previous_end = range.end;
            }
            assert_eq!(&sample[previous_end..], document.trailing);
        }
    }

    #[test]
    fn raw_html_blocks_are_opaque() {
        let document = parse_document(README).expect("fixture parses");
        let opaque = document.blocks.iter().any(|block| {
            matches!(
                block.content(),
                BlockContent::Opaque(Opaque {
                    reason: OpaqueReason::RawHtml,
                    ..
                })
            )
        });
        assert!(opaque);
        let centered = document.blocks.iter().any(|block| {
            matches!(
                block.content(),
                BlockContent::Opaque(Opaque {
                    reason: OpaqueReason::RawHtml,
                    raw,
                }) if raw.contains("<p align=\"center\">")
            )
        });
        assert!(centered);
    }

    #[test]
    fn legacy_table_block_is_opaque_until_table_parser_accepts_it() {
        let document = parse_document(COMPLEX_TABLE).expect("fixture parses");
        let table = &document.blocks[2];
        assert!(
            matches!(
                table.content(),
                BlockContent::Opaque(Opaque {
                    reason: OpaqueReason::LegacyTable,
                    ..
                }) | BlockContent::Table(_)
            ),
            "unexpected content {:?}",
            table.content().clone()
        );
        let image = &document.blocks[3];
        let BlockContent::Paragraph(leaf) = image.content() else {
            panic!("image block is a paragraph");
        };
        assert_eq!(
            leaf.atoms[0].src,
            "../assets/documentAttachments/3f2a9c1e-5b7d-4e8a-9c0f-1a2b3c4d5e6f.png"
        );
    }

    #[test]
    fn gfm_table_becomes_grid() {
        let document = parse_document(TASK_LIST).expect("fixture parses");
        let table = document
            .blocks
            .iter()
            .find_map(|block| match block.content() {
                BlockContent::Table(grid) => Some(grid),
                _ => None,
            })
            .expect("fixture contains a table");
        assert!(table.rows[0].cells.iter().all(|cell| cell.header));
        assert!(
            table
                .rows
                .iter()
                .all(|row| row.cells.len() == table.rows[0].cells.len())
        );
    }

    #[test]
    fn task_items_keep_checked_state() {
        let document = parse_document(TASK_LIST).expect("fixture parses");
        let checked = document
            .blocks
            .iter()
            .find_map(|block| match block.content() {
                BlockContent::List(list) => list
                    .items
                    .iter()
                    .find(|item| item.checked.is_some())
                    .map(|item| item.checked),
                _ => None,
            });
        assert_eq!(checked, Some(Some(false)));
    }

    #[test]
    fn front_matter_definitions_and_inline_html_are_opaque() {
        let document =
            parse_document("---\ntitle: a\n---\n\n[x]: https://example.com\n\n文字 <u>下</u>\n")
                .expect("document parses");
        let reasons: Vec<OpaqueReason> = document
            .blocks
            .iter()
            .filter_map(|block| match block.content() {
                BlockContent::Opaque(opaque) => Some(opaque.reason),
                _ => None,
            })
            .collect();
        assert_eq!(
            reasons,
            vec![
                OpaqueReason::FrontMatter,
                OpaqueReason::Definition,
                OpaqueReason::InlineHtml
            ]
        );
    }

    #[test]
    fn line_ending_is_detected() {
        assert_eq!(
            parse_document("# a\r\n\r\nb\r\n")
                .expect("document parses")
                .line_ending,
            LineEnding::CrLf
        );
        assert_eq!(
            parse_document("# a\n\nb\n")
                .expect("document parses")
                .line_ending,
            LineEnding::Lf
        );
    }

    #[test]
    fn parse_strips_literal_object_replacement_from_text_and_code() {
        let source = "a\u{FFFC}b ![alt](img.png)\n\n```\ncode\u{FFFC}line\n```\n";
        let document = parse_document(source).expect("document parses");
        let BlockContent::Paragraph(paragraph) = document.blocks[0].content() else {
            panic!("expected paragraph");
        };
        assert_eq!(paragraph.text, format!("ab {OBJECT_REPLACEMENT}"));
        assert_eq!(paragraph.atoms.len(), 1);
        assert_eq!(paragraph.atoms[0].src, "img.png");
        let BlockContent::CodeBlock { text, .. } = document.blocks[1].content() else {
            panic!("expected code block");
        };
        assert_eq!(text.text, "codeline");
        assert!(text.atoms.is_empty());
    }
}
