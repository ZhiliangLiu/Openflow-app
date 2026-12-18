use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, QualName, local_name, ns, parse_fragment};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

use crate::contracts::EditError;
use crate::document::{
    Align, Atom, BlockContent, Leaf, List, ListItem, Mark, MarkSpan, OBJECT_REPLACEMENT,
};
use crate::table;

pub(crate) fn parse_legacy_block(raw: &str) -> Option<BlockContent> {
    let nodes = parse_fragment_nodes(raw).ok()?;
    if nodes.len() != 1 {
        return None;
    }
    block_from_node(&nodes[0])
}

pub(crate) fn write_html_block(content: &BlockContent) -> Result<String, EditError> {
    let html = write_content(content)?;
    Ok(html.replace('\n', "&#10;"))
}

pub(crate) fn parse_fragment_nodes(raw: &str) -> Result<Vec<Handle>, EditError> {
    let dom = parse_fragment(
        RcDom::default(),
        ParseOpts::default(),
        QualName::new(None, ns!(html), local_name!("body")),
        Vec::new(),
        true,
    )
    .one(raw);
    let document = dom.document;
    let html = element_child(&document, "html").ok_or(EditError::UnsupportedStructure)?;
    let container = element_child(&html, "body").unwrap_or(html);
    let children: Vec<Handle> = std::mem::take(&mut *container.children.borrow_mut());
    Ok(children
        .into_iter()
        .filter(|child| !is_blank_text(child))
        .collect())
}

pub(crate) fn leaf_from_element(element: &Handle) -> Option<Leaf> {
    let children = element.children.borrow().clone();
    leaf_from_children(&children)
}

pub(crate) fn write_leaf_html(leaf: &Leaf) -> String {
    let mut output = String::new();
    write_leaf_inline(leaf, &mut output);
    output
}

pub(crate) fn escape_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(crate) fn escape_attribute(value: &str) -> String {
    escape_text(value).replace('"', "&quot;")
}

fn element_child(node: &Handle, tag: &str) -> Option<Handle> {
    node.children
        .borrow()
        .iter()
        .find_map(|child| match &child.data {
            NodeData::Element { name, .. } if name.local.as_str() == tag => Some(child.clone()),
            _ => None,
        })
}

fn is_blank_text(node: &Handle) -> bool {
    match &node.data {
        NodeData::Text { contents } => contents.borrow().trim().is_empty(),
        _ => false,
    }
}

fn block_from_node(node: &Handle) -> Option<BlockContent> {
    let NodeData::Element { name, attrs, .. } = &node.data else {
        return None;
    };
    let attrs = attrs.borrow();
    match name.local.as_str() {
        "p" => Some(BlockContent::Paragraph(paragraph_leaf(node, &attrs)?)),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level = name.local.as_str()[1..].parse::<u8>().ok()?;
            Some(BlockContent::Heading {
                level,
                text: paragraph_leaf(node, &attrs)?,
            })
        }
        "blockquote" => {
            if !attributes_allowed(&attrs, &[]) {
                return None;
            }
            block_children(node)
        }
        "ul" => list_from_element(node, &attrs, false),
        "ol" => list_from_element(node, &attrs, true),
        "pre" => code_block_from_element(node, &attrs),
        "hr" => {
            if !attributes_allowed(&attrs, &[]) || has_element_children(node) {
                return None;
            }
            Some(BlockContent::ThematicBreak)
        }
        _ => None,
    }
}

fn paragraph_leaf(node: &Handle, attrs: &[html5ever::interface::Attribute]) -> Option<Leaf> {
    let align = attributes_align(attrs)?;
    let children = node.children.borrow().clone();
    let mut leaf = leaf_from_children(&children)?;
    leaf.align = align;
    Some(leaf)
}

fn block_children(node: &Handle) -> Option<BlockContent> {
    let children = node.children.borrow().clone();
    let mut contents = Vec::new();
    for child in children {
        if let NodeData::Text { contents } = &child.data {
            if contents.borrow().trim().is_empty() {
                continue;
            }
            return None;
        }
        if matches!(child.data, NodeData::Comment { .. }) {
            continue;
        }
        contents.push(block_or_paragraph(&child)?);
    }
    Some(BlockContent::Quote(contents))
}

fn block_or_paragraph(node: &Handle) -> Option<BlockContent> {
    let NodeData::Element { name, .. } = &node.data else {
        return None;
    };
    if matches!(
        name.local.as_str(),
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "ul" | "ol" | "pre" | "hr"
    ) {
        block_from_node(node)
    } else {
        let children = node.children.borrow().clone();
        Some(BlockContent::Paragraph(leaf_from_children(&children)?))
    }
}

fn list_from_element(
    node: &Handle,
    attrs: &[html5ever::interface::Attribute],
    ordered: bool,
) -> Option<BlockContent> {
    let mut task_list = false;
    let mut start = 1;
    for attribute in attrs {
        match attribute.name.local.as_str() {
            "data-type" if !ordered && attribute.value.as_ref() == "taskList" => task_list = true,
            "start" if ordered => start = attribute.value.as_ref().parse::<u32>().ok()?,
            _ => return None,
        }
    }
    let children = node.children.borrow().clone();
    let mut items = Vec::new();
    for child in children {
        if is_blank_text(&child) || matches!(child.data, NodeData::Comment { .. }) {
            continue;
        }
        let NodeData::Element { name, attrs, .. } = &child.data else {
            return None;
        };
        if name.local.as_str() != "li" {
            return None;
        }
        let attrs = attrs.borrow();
        if task_list {
            items.push(task_item(&child, &attrs)?);
        } else {
            if !attributes_allowed(&attrs, &[]) {
                return None;
            }
            items.push(ListItem {
                checked: None,
                children: item_children(&child)?,
            });
        }
    }
    let marker = if ordered { '.' } else { '-' };
    Some(BlockContent::List(List {
        ordered,
        start,
        spread: false,
        marker,
        items,
    }))
}

fn task_item(node: &Handle, attrs: &[html5ever::interface::Attribute]) -> Option<ListItem> {
    let mut checked = None;
    let mut is_task = false;
    for attribute in attrs {
        match attribute.name.local.as_str() {
            "data-type" if attribute.value.as_ref() == "taskItem" => is_task = true,
            "data-checked" => {
                checked = Some(match attribute.value.as_ref() {
                    "true" => true,
                    "false" => false,
                    _ => return None,
                })
            }
            _ => return None,
        }
    }
    if !is_task {
        return None;
    }
    let children = node.children.borrow().clone();
    let mut content = None;
    for child in children {
        if is_blank_text(&child) || matches!(child.data, NodeData::Comment { .. }) {
            continue;
        }
        let NodeData::Element { name, attrs, .. } = &child.data else {
            return None;
        };
        match name.local.as_str() {
            "label" => {
                if checked.is_none() {
                    checked = label_checked(&child)?;
                }
            }
            "div" => {
                if content.is_some() || !attributes_allowed(&attrs.borrow(), &[]) {
                    return None;
                }
                content = Some(item_element_children(&child)?);
            }
            _ => return None,
        }
    }
    Some(ListItem {
        checked: Some(checked.unwrap_or(false)),
        children: content.unwrap_or_else(|| vec![BlockContent::Paragraph(Leaf::default())]),
    })
}

fn label_checked(label: &Handle) -> Option<Option<bool>> {
    let children = label.children.borrow().clone();
    for child in children {
        if is_blank_text(&child) || matches!(child.data, NodeData::Comment { .. }) {
            continue;
        }
        let NodeData::Element { name, attrs, .. } = &child.data else {
            return None;
        };
        match name.local.as_str() {
            "input" => {
                let attrs = attrs.borrow();
                let mut kind = None;
                let mut checked = false;
                for attribute in attrs.iter() {
                    match attribute.name.local.as_str() {
                        "type" if attribute.value.as_ref() == "checkbox" => kind = Some(()),
                        "checked" => checked = true,
                        _ => return None,
                    }
                }
                kind?;
                return Some(Some(checked));
            }
            "span" => {
                if !attributes_allowed(&attrs.borrow(), &[]) || has_element_children(&child) {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(None)
}

fn item_children(node: &Handle) -> Option<Vec<BlockContent>> {
    let children = node.children.borrow().clone();
    let mut contents = Vec::new();
    for child in children {
        if is_blank_text(&child) || matches!(child.data, NodeData::Comment { .. }) {
            continue;
        }
        contents.push(block_or_paragraph(&child)?);
    }
    if contents.is_empty() {
        contents.push(BlockContent::Paragraph(Leaf::default()));
    }
    Some(contents)
}

fn item_element_children(node: &Handle) -> Option<Vec<BlockContent>> {
    item_children(node)
}

fn code_block_from_element(
    node: &Handle,
    attrs: &[html5ever::interface::Attribute],
) -> Option<BlockContent> {
    if !attributes_allowed(attrs, &[]) {
        return None;
    }
    let children = node.children.borrow().clone();
    let mut code = None;
    for child in children {
        if is_blank_text(&child) || matches!(child.data, NodeData::Comment { .. }) {
            continue;
        }
        let NodeData::Element { name, attrs, .. } = &child.data else {
            return None;
        };
        if name.local.as_str() != "code" || code.is_some() {
            return None;
        }
        let mut info = String::new();
        for attribute in attrs.borrow().iter() {
            match attribute.name.local.as_str() {
                "class" => {
                    let class = attribute.value.as_ref();
                    info = class.strip_prefix("language-")?.to_string();
                }
                _ => return None,
            }
        }
        let mut text = String::new();
        for grandchild in child.children.borrow().iter() {
            match &grandchild.data {
                NodeData::Text { contents } => text.push_str(&contents.borrow()),
                NodeData::Comment { .. } => {}
                _ => return None,
            }
        }
        code = Some(BlockContent::CodeBlock {
            fence: None,
            info,
            text: Leaf::plain(&text),
        });
    }
    code
}

fn leaf_from_children(children: &[Handle]) -> Option<Leaf> {
    let mut leaf = Leaf::default();
    for child in children {
        append_inline(child, &mut leaf)?;
    }
    leaf.marks.retain(|span| span.range.start < span.range.end);
    Some(leaf)
}

fn append_inline(node: &Handle, leaf: &mut Leaf) -> Option<()> {
    match &node.data {
        NodeData::Text { contents } => {
            let text = contents.borrow();
            if !(text.trim().is_empty() && text.contains('\n')) {
                for character in text.chars() {
                    if character != OBJECT_REPLACEMENT {
                        leaf.text.push(character);
                    }
                }
            }
            Some(())
        }
        NodeData::Comment { .. } => Some(()),
        NodeData::Element { name, attrs, .. } => {
            let attrs = attrs.borrow();
            match name.local.as_str() {
                "strong" | "b" => append_mark(node, leaf, &attrs, Mark::Bold),
                "em" | "i" => append_mark(node, leaf, &attrs, Mark::Italic),
                "s" | "del" | "strike" => append_mark(node, leaf, &attrs, Mark::Strike),
                "code" => append_mark(node, leaf, &attrs, Mark::Code),
                "u" => append_mark(node, leaf, &attrs, Mark::Underline),
                "mark" => append_mark(node, leaf, &attrs, Mark::Highlight),
                "sup" => append_mark(node, leaf, &attrs, Mark::Superscript),
                "sub" => append_mark(node, leaf, &attrs, Mark::Subscript),
                "a" => {
                    let mut href = None;
                    let mut title = None;
                    for attribute in attrs.iter() {
                        match attribute.name.local.as_str() {
                            "href" => href = Some(attribute.value.to_string()),
                            "title" => title = Some(attribute.value.to_string()),
                            "target" | "rel" => {}
                            _ => return None,
                        }
                    }
                    append_mark(
                        node,
                        leaf,
                        &[],
                        Mark::Link {
                            href: href.unwrap_or_default(),
                            title,
                        },
                    )
                }
                "img" => {
                    let mut src = String::new();
                    let mut alt = String::new();
                    let mut title = None;
                    let mut width = None;
                    let mut height = None;
                    for attribute in attrs.iter() {
                        match attribute.name.local.as_str() {
                            "src" => src = attribute.value.to_string(),
                            "alt" => alt = attribute.value.to_string(),
                            "title" => title = Some(attribute.value.to_string()),
                            "width" => width = Some(attribute.value.to_string()),
                            "height" => height = Some(attribute.value.to_string()),
                            _ => return None,
                        }
                    }
                    if !has_element_children(node) {
                        leaf.text.push(OBJECT_REPLACEMENT);
                        leaf.atoms.push(Atom {
                            src,
                            alt,
                            title,
                            width,
                            height,
                        });
                    }
                    Some(())
                }
                "br" => {
                    if !attributes_allowed(&attrs, &[]) || has_element_children(node) {
                        return None;
                    }
                    leaf.text.push('\n');
                    Some(())
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn append_mark(
    node: &Handle,
    leaf: &mut Leaf,
    attrs: &[html5ever::interface::Attribute],
    mark: Mark,
) -> Option<()> {
    if !attributes_allowed(attrs, &[]) {
        return None;
    }
    let start = leaf.text.len();
    for child in node.children.borrow().iter() {
        append_inline(child, leaf)?;
    }
    if leaf.text.len() > start {
        leaf.marks.push(MarkSpan {
            range: start..leaf.text.len(),
            mark,
        });
    }
    Some(())
}

fn has_element_children(node: &Handle) -> bool {
    node.children
        .borrow()
        .iter()
        .any(|child| matches!(child.data, NodeData::Element { .. }))
}

fn attributes_allowed(attrs: &[html5ever::interface::Attribute], allowed: &[&str]) -> bool {
    attrs
        .iter()
        .all(|attribute| allowed.contains(&attribute.name.local.as_str()))
}

fn attributes_align(attrs: &[html5ever::interface::Attribute]) -> Option<Option<Align>> {
    let mut align = None;
    for attribute in attrs {
        if attribute.name.local.as_str() != "style" {
            return None;
        }
        for declaration in attribute.value.as_ref().split(';') {
            let declaration = declaration.trim();
            if declaration.is_empty() {
                continue;
            }
            let (property, value) = declaration.split_once(':')?;
            if property.trim() != "text-align" {
                return None;
            }
            align = Some(match value.trim() {
                "left" => Align::Left,
                "center" => Align::Center,
                "right" => Align::Right,
                "justify" => Align::Justify,
                _ => return None,
            });
        }
    }
    Some(align)
}

fn write_content(content: &BlockContent) -> Result<String, EditError> {
    Ok(match content {
        BlockContent::Paragraph(leaf) => match leaf.align {
            Some(align) => format!(
                "<p style=\"text-align: {}\">{}</p>",
                align_name(align),
                write_leaf_html(leaf)
            ),
            None => format!("<p>{}</p>", write_leaf_html(leaf)),
        },
        BlockContent::Heading { level, text } => match text.align {
            Some(align) => format!(
                "<h{level} style=\"text-align: {}\">{}</h{level}>",
                align_name(align),
                write_leaf_html(text)
            ),
            None => format!("<h{level}>{}</h{level}>", write_leaf_html(text)),
        },
        BlockContent::CodeBlock { info, text, .. } => {
            let language = info.split_whitespace().next().unwrap_or("");
            let escaped = escape_text(&text.text);
            if language.is_empty() {
                format!("<pre><code>{escaped}</code></pre>")
            } else {
                format!(
                    "<pre><code class=\"language-{}\">{escaped}</code></pre>",
                    escape_attribute(language)
                )
            }
        }
        BlockContent::Quote(children) => {
            let inner = write_children(children)?;
            format!("<blockquote>{inner}</blockquote>")
        }
        BlockContent::List(list) => write_list(list)?,
        BlockContent::Table(grid) => table::write_table_html(grid)?,
        BlockContent::ThematicBreak => "<hr>".to_string(),
        BlockContent::Opaque(opaque) => opaque.raw.clone(),
    })
}

fn write_children(children: &[BlockContent]) -> Result<String, EditError> {
    let mut output = String::new();
    for child in children {
        output.push_str(&write_content(child)?);
    }
    Ok(output)
}

fn write_list(list: &List) -> Result<String, EditError> {
    let task_list = list.items.iter().any(|item| item.checked.is_some());
    let mut output = if list.ordered {
        if list.start == 1 {
            "<ol>".to_string()
        } else {
            format!("<ol start=\"{}\">", list.start)
        }
    } else if task_list {
        "<ul data-type=\"taskList\">".to_string()
    } else {
        "<ul>".to_string()
    };
    for item in &list.items {
        match item.checked {
            Some(checked) => {
                output.push_str("<li data-checked=\"");
                output.push_str(if checked { "true" } else { "false" });
                output.push_str("\" data-type=\"taskItem\"><label><input type=\"checkbox\"");
                if checked {
                    output.push_str(" checked=\"checked\"");
                }
                output.push_str("><span></span></label><div>");
                output.push_str(&write_children(&item.children)?);
                output.push_str("</div></li>");
            }
            None => {
                output.push_str("<li>");
                output.push_str(&write_children(&item.children)?);
                output.push_str("</li>");
            }
        }
    }
    output.push_str(if list.ordered { "</ol>" } else { "</ul>" });
    Ok(output)
}

fn align_name(align: Align) -> &'static str {
    match align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "justify",
    }
}

fn write_leaf_inline(leaf: &Leaf, output: &mut String) {
    let mut boundaries = std::collections::BTreeSet::new();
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
    let mut active: Vec<Mark> = Vec::new();
    for (start, end, marks) in segments {
        let common = active
            .iter()
            .zip(&marks)
            .take_while(|(left, right)| left == right)
            .count();
        for mark in active[common..].iter().rev() {
            output.push_str(close_mark(mark));
        }
        for mark in &marks[common..] {
            output.push_str(&open_mark(mark));
        }
        write_text_segment(leaf, start, end, output);
        active = marks;
    }
    for mark in active.iter().rev() {
        output.push_str(close_mark(mark));
    }
}

fn mark_rank(mark: &Mark) -> usize {
    match mark {
        Mark::Link { .. } => 0,
        Mark::Bold => 1,
        Mark::Italic => 2,
        Mark::Strike => 3,
        Mark::Underline => 4,
        Mark::Highlight => 5,
        Mark::Superscript => 6,
        Mark::Subscript => 7,
        Mark::Code => 8,
    }
}

fn open_mark(mark: &Mark) -> String {
    match mark {
        Mark::Bold => "<strong>".to_string(),
        Mark::Italic => "<em>".to_string(),
        Mark::Strike => "<s>".to_string(),
        Mark::Code => "<code>".to_string(),
        Mark::Underline => "<u>".to_string(),
        Mark::Highlight => "<mark>".to_string(),
        Mark::Superscript => "<sup>".to_string(),
        Mark::Subscript => "<sub>".to_string(),
        Mark::Link { href, title } => match title {
            Some(title) if !title.is_empty() => format!(
                "<a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"{}\" title=\"{}\">",
                escape_attribute(href),
                escape_attribute(title)
            ),
            _ => format!(
                "<a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"{}\">",
                escape_attribute(href)
            ),
        },
    }
}

fn close_mark(mark: &Mark) -> &'static str {
    match mark {
        Mark::Bold => "</strong>",
        Mark::Italic => "</em>",
        Mark::Strike => "</s>",
        Mark::Code => "</code>",
        Mark::Underline => "</u>",
        Mark::Highlight => "</mark>",
        Mark::Superscript => "</sup>",
        Mark::Subscript => "</sub>",
        Mark::Link { .. } => "</a>",
    }
}

fn write_text_segment(leaf: &Leaf, start: usize, end: usize, output: &mut String) {
    let text = leaf.text.as_str();
    let mut atoms_before = text[..start].matches(OBJECT_REPLACEMENT).count();
    for character in text[start..end].chars() {
        if character == OBJECT_REPLACEMENT {
            if let Some(atom) = leaf.atoms.get(atoms_before) {
                output.push_str("<img src=\"");
                output.push_str(&escape_attribute(&atom.src));
                output.push_str("\" alt=\"");
                output.push_str(&escape_attribute(&atom.alt));
                output.push('"');
                if let Some(title) = &atom.title {
                    output.push_str(" title=\"");
                    output.push_str(&escape_attribute(title));
                    output.push('"');
                }
                if let Some(width) = &atom.width {
                    output.push_str(" width=\"");
                    output.push_str(&escape_attribute(width));
                    output.push('"');
                }
                if let Some(height) = &atom.height {
                    output.push_str(" height=\"");
                    output.push_str(&escape_attribute(height));
                    output.push('"');
                }
                output.push('>');
            }
            atoms_before += 1;
            continue;
        }
        match character {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            _ => output.push(character),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse_document;

    const LEGACY: &str = include_str!("../tests/fixtures/legacy-tiptap-marks.md");

    #[test]
    fn legacy_paragraph_html_is_editable() {
        let content = parse_document(LEGACY).expect("fixture parses").blocks[2]
            .content()
            .clone();
        let BlockContent::Paragraph(leaf) = content else {
            panic!("expected paragraph");
        };
        let marks: Vec<Mark> = leaf.marks.iter().map(|span| span.mark.clone()).collect();
        assert!(marks.contains(&Mark::Underline));
        assert!(marks.contains(&Mark::Highlight));
        assert!(marks.contains(&Mark::Superscript));
        assert!(marks.contains(&Mark::Subscript));
    }

    #[test]
    fn centered_paragraph_keeps_alignment() {
        let content = parse_document(LEGACY).expect("fixture parses").blocks[1]
            .content()
            .clone();
        let BlockContent::Paragraph(leaf) = content else {
            panic!("expected paragraph");
        };
        assert_eq!(leaf.align, Some(Align::Center));
    }

    #[test]
    fn legacy_task_list_html_is_editable() {
        let content = parse_document(LEGACY).expect("fixture parses").blocks[3]
            .content()
            .clone();
        let BlockContent::List(list) = content else {
            panic!("expected list");
        };
        assert_eq!(
            list.items
                .iter()
                .map(|item| item.checked)
                .collect::<Vec<_>>(),
            vec![Some(true), Some(false)]
        );
    }

    #[test]
    fn unknown_tags_or_attributes_stay_opaque() {
        assert!(parse_legacy_block("<div class=\"note\">x</div>").is_none());
        assert!(parse_legacy_block("<p style=\"color: red\">x</p>").is_none());
        assert!(parse_legacy_block("<p><script>x</script></p>").is_none());
    }

    #[test]
    fn html_block_writes_single_line_with_escaped_newlines() {
        let content = BlockContent::Paragraph(Leaf {
            text: "第一行\n第二行".to_string(),
            ..Leaf::default()
        });
        let html = write_html_block(&content).expect("block writes");
        assert!(!html.contains('\n'));
        assert!(html.contains("&#10;"));
    }

    #[test]
    fn written_html_reparses_to_same_content() {
        let document = parse_document(LEGACY).expect("fixture parses");
        for block in &document.blocks[1..=3] {
            let html = write_html_block(block.content()).expect("block writes");
            let reparsed = parse_legacy_block(&html).expect("html reparses");
            assert_eq!(&reparsed, block.content());
        }
        let paragraph = BlockContent::Paragraph(Leaf {
            text: "a\nb".to_string(),
            ..Leaf::default()
        });
        let html = write_html_block(&paragraph).expect("block writes");
        assert_eq!(parse_legacy_block(&html).expect("html reparses"), paragraph);
    }

    #[test]
    fn text_and_attributes_are_escaped() {
        assert_eq!(escape_text("a<b&c"), "a&lt;b&amp;c");
        assert_eq!(escape_attribute("x\"y"), "x&quot;y");
        assert_eq!(
            write_leaf_html(&Leaf {
                text: "a<b&c".to_string(),
                ..Leaf::default()
            }),
            "a&lt;b&amp;c"
        );
    }

    #[test]
    fn html_strips_literal_object_replacement_from_text_and_code() {
        let paragraph = parse_legacy_block("<p>a\u{FFFC}b<img src=\"x.png\" alt=\"x\"></p>")
            .expect("paragraph parses");
        let BlockContent::Paragraph(leaf) = paragraph else {
            panic!("expected paragraph");
        };
        assert_eq!(leaf.text, format!("ab{OBJECT_REPLACEMENT}"));
        assert_eq!(leaf.atoms.len(), 1);
        assert_eq!(leaf.atoms[0].src, "x.png");

        let code =
            parse_legacy_block("<pre><code>foo\u{FFFC}bar</code></pre>").expect("code parses");
        let BlockContent::CodeBlock { text, .. } = code else {
            panic!("expected code block");
        };
        assert_eq!(text.text, "foobar");
        assert!(text.atoms.is_empty());
    }
}
