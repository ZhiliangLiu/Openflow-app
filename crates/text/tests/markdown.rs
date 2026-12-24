use std::ops::Range;

use text::MarkdownError;
use text::MarkdownScan;
use text::scan_markdown;

fn source_slice(source: &str, range: Range<usize>) -> &str {
    source.get(range).expect("the range is a source slice")
}

fn scanned_slices<'source>(source: &'source str, scan: &MarkdownScan) -> Vec<&'source str> {
    scan.scannable_ranges()
        .iter()
        .map(|range| source_slice(source, range.clone()))
        .collect()
}

fn range_contains(scan: &MarkdownScan, position: usize) -> bool {
    scan.scannable_ranges()
        .iter()
        .any(|range| range.contains(&position))
}

#[test]
fn front_matter_fields_carry_source_ranges() {
    let source = "---\nid: script\nkind: script\nname: 客栈\nsummary: 第一集\naliases: [\"The Inn\", \"Inn\"]\nsection_aliases:\n  s02: [\"Turn\", \"转身\"]\n---\n\n## 转身 {#s02}\n\n@{linxiao} 循声回头。\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    let front_matter = scan.front_matter().expect("front matter is present");

    assert_eq!(front_matter.id().text(), "script");
    assert_eq!(source_slice(source, front_matter.id().range()), "script");
    assert_eq!(front_matter.kind().text(), "script");
    assert_eq!(source_slice(source, front_matter.kind().range()), "script");
    assert_eq!(front_matter.name().text(), "客栈");
    assert_eq!(source_slice(source, front_matter.name().range()), "客栈");
    assert_eq!(
        front_matter.summary().map(|summary| summary.text()),
        Some("第一集")
    );
    assert_eq!(
        front_matter.aliases().len(),
        2,
        "both aliases are kept in order"
    );
    assert_eq!(front_matter.aliases()[0].text(), "The Inn");
    assert_eq!(
        source_slice(source, front_matter.aliases()[0].range()),
        "\"The Inn\""
    );
    assert_eq!(front_matter.aliases()[1].text(), "Inn");
    let section_aliases = front_matter.section_aliases();
    assert_eq!(section_aliases.len(), 1);
    assert_eq!(section_aliases[0].section().text(), "s02");
    assert_eq!(
        source_slice(source, section_aliases[0].section().range()),
        "s02"
    );
    assert_eq!(section_aliases[0].aliases()[1].text(), "转身");

    let block = source_slice(source, front_matter.block_range());
    assert!(block.starts_with("---\nid: script"));
    assert!(block.ends_with("---\n"));
    let content = source_slice(source, front_matter.content_range());
    assert!(content.starts_with("id: script\n"));
    assert!(content.ends_with("\n"));

    assert_eq!(scan.headings().len(), 1);
    assert_eq!(scan.headings()[0].depth(), 2);
    assert_eq!(
        source_slice(source, scan.headings()[0].text_range()),
        "转身"
    );
    let anchor = scan.headings()[0].anchor().expect("heading has an anchor");
    assert_eq!(anchor.id(), "s02");
    assert_eq!(source_slice(source, anchor.range()), "{#s02}");
    assert_eq!(source_slice(source, anchor.id_range()), "s02");
    assert_eq!(
        source_slice(source, scan.headings()[0].section_range()),
        "## 转身 {#s02}\n\n@{linxiao} 循声回头。\n"
    );
    assert_eq!(
        scanned_slices(source, &scan),
        vec!["转身", "@{linxiao} 循声回头。"]
    );
}

#[test]
fn markdown_without_front_matter_is_scanned() {
    let source = "# 标题\n\n正文\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert!(scan.front_matter().is_none());
    assert_eq!(scan.headings().len(), 1);
    assert_eq!(scan.headings()[0].depth(), 1);
    assert_eq!(
        source_slice(source, scan.headings()[0].text_range()),
        "标题"
    );
    assert!(scan.headings()[0].anchor().is_none());
    assert_eq!(scanned_slices(source, &scan), vec!["标题", "正文"]);
}

#[test]
fn unclosed_front_matter_is_reported_at_the_opening_fence() {
    let source = "---\nid: script\n\n## 标题\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    let error = scan
        .errors()
        .iter()
        .find(|error| matches!(error, MarkdownError::UnclosedFrontMatter { .. }))
        .expect("unclosed front matter is reported");
    assert_eq!(error.range(), 0..3);
    assert_eq!(error.code().as_str(), "text.markdown_front_matter_unclosed");
}

#[test]
fn invalid_front_matter_yaml_is_reported_inside_the_block() {
    let source = "---\nid: [unclosed\n---\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    let error = scan
        .errors()
        .iter()
        .find(|error| matches!(error, MarkdownError::InvalidFrontMatterYaml { .. }))
        .expect("invalid YAML is reported");
    assert!(error.range().start >= 4);
    assert!(error.range().end <= source.len() - 4);
}

#[test]
fn unknown_front_matter_key_is_reported_at_the_key() {
    let source = "---\nid: script\nkind: script\nname: 客栈\nowner: nobody\n---\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    let error = scan
        .errors()
        .iter()
        .find(|error| matches!(error, MarkdownError::UnknownFrontMatterKey { .. }))
        .expect("unknown key is reported");
    assert_eq!(source_slice(source, error.range()), "owner");
}

#[test]
fn duplicate_front_matter_key_is_reported_at_the_second_key() {
    let source = "---\nid: script\nkind: script\nname: 客栈\nid: other\n---\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    let error = scan
        .errors()
        .iter()
        .find(|error| matches!(error, MarkdownError::DuplicateFrontMatterKey { .. }))
        .expect("duplicate key is reported");
    assert_eq!(source_slice(source, error.range()), "id");
    assert_eq!(error.range().start, source.rfind("id:").expect("second id"));
}

#[test]
fn missing_front_matter_fields_are_reported() {
    let source = "---\nid: script\n---\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    let fields: Vec<&str> = scan
        .errors()
        .iter()
        .filter_map(|error| match error {
            MarkdownError::MissingFrontMatterField { field, .. } => Some(*field),
            _ => None,
        })
        .collect();
    assert_eq!(fields, vec!["kind", "name"]);
    assert_eq!(
        scan.errors()
            .iter()
            .find(|error| matches!(error, MarkdownError::MissingFrontMatterField { .. }))
            .expect("missing field is reported")
            .code()
            .as_str(),
        "text.markdown_front_matter_missing_field"
    );
}

#[test]
fn front_matter_rejects_scalar_list_values() {
    let source =
        "---\nid: script\nkind: script\nname: 客栈\naliases: one\nsection_aliases: one\n---\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    let invalid_ranges: Vec<Range<usize>> = scan
        .errors()
        .iter()
        .filter_map(|error| match error {
            MarkdownError::InvalidFrontMatterValue { range } => Some(range.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(invalid_ranges.len(), 2);
    assert_eq!(source_slice(source, invalid_ranges[0].clone()), "one");
    assert_eq!(source_slice(source, invalid_ranges[1].clone()), "one");
}

#[test]
fn front_matter_rejects_multiple_yaml_documents() {
    let source = "---\nid: script\nkind: script\nname: 客栈\n...\nid: other\n---\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    let error = scan
        .errors()
        .iter()
        .find(|error| matches!(error, MarkdownError::MultipleFrontMatterDocuments { .. }))
        .expect("multiple documents are reported");
    assert_eq!(
        error.code().as_str(),
        "text.markdown_front_matter_multiple_documents"
    );
}

#[test]
fn front_matter_rejects_non_mapping_roots_and_wrong_value_shapes() {
    let sequence_root = scan_markdown("---\n- a\n- b\n---\n");
    assert!(sequence_root.front_matter().is_none());
    assert!(
        sequence_root
            .errors()
            .iter()
            .any(|error| matches!(error, MarkdownError::FrontMatterNotMapping { .. }))
    );

    let wrong_value = scan_markdown("---\nid: [script]\nkind: script\nname: 客栈\n---\n");
    assert!(wrong_value.front_matter().is_none());
    assert!(
        wrong_value
            .errors()
            .iter()
            .any(|error| matches!(error, MarkdownError::InvalidFrontMatterValue { .. }))
    );
}

#[test]
fn front_matter_rejects_tags_anchors_and_aliases() {
    let source = "---\nid: &base script\nkind: script\nname: *base\nsummary: !note 第一集\n---\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    assert!(
        scan.errors()
            .iter()
            .any(|error| matches!(error, MarkdownError::FrontMatterAnchor { .. }))
    );
    assert!(
        scan.errors()
            .iter()
            .any(|error| matches!(error, MarkdownError::FrontMatterAlias { .. }))
    );
    assert!(
        scan.errors()
            .iter()
            .any(|error| matches!(error, MarkdownError::FrontMatterTag { .. }))
    );
}

#[test]
fn front_matter_size_limit_is_enforced() {
    let mut source = String::from("---\nid: ");
    source.push_str(&"a".repeat(17 * 1024));
    source.push_str("\n---\n");
    let scan = scan_markdown(&source);
    assert!(scan.front_matter().is_none());
    let error = scan
        .errors()
        .iter()
        .find(|error| matches!(error, MarkdownError::FrontMatterTooLarge { .. }))
        .expect("oversized front matter is reported");
    assert!(error.range().start >= 4);
}

#[test]
fn undefined_anchor_shape_keeps_the_heading_text() {
    let source = "## 无锚点\n\n## 坏锚点 {#Bad}\n\n## 空 {#}\n\n## 数字 {#1a}\n";
    let scan = scan_markdown(source);
    assert!(scan.front_matter().is_none());
    assert_eq!(scan.headings().len(), 4);
    assert!(scan.headings()[0].anchor().is_none());
    assert!(scan.headings()[1].anchor().is_none());
    assert_eq!(
        source_slice(source, scan.headings()[1].text_range()),
        "坏锚点 {#Bad}"
    );
    let invalid_ranges: Vec<Range<usize>> = scan
        .errors()
        .iter()
        .filter_map(|error| match error {
            MarkdownError::InvalidAnchor { range } => Some(range.clone()),
            _ => None,
        })
        .collect();
    let invalid_texts: Vec<&str> = invalid_ranges
        .iter()
        .map(|range| source_slice(source, range.clone()))
        .collect();
    assert_eq!(invalid_texts, vec!["{#Bad}", "{#}", "{#1a}"]);
}

#[test]
fn anchor_ids_longer_than_sixty_four_bytes_are_invalid() {
    let accepted = format!("## 标题 {{#{}}}\n", "a".repeat(64));
    let accepted_scan = scan_markdown(&accepted);
    assert!(accepted_scan.is_valid(), "{:?}", accepted_scan.errors());
    assert_eq!(
        accepted_scan.headings()[0]
            .anchor()
            .expect("64-byte anchor")
            .id()
            .len(),
        64
    );

    let refused = format!("## 标题 {{#{}}}\n", "a".repeat(65));
    let refused_scan = scan_markdown(&refused);
    assert!(refused_scan.headings()[0].anchor().is_none());
    assert!(
        refused_scan
            .errors()
            .iter()
            .any(|error| matches!(error, MarkdownError::InvalidAnchor { .. }))
    );
}

#[test]
fn escaped_and_code_span_anchor_suffixes_are_plain_text() {
    let source = "## a \\{#escaped}\n\n## b `{#code}`\n\n## c{#joined}\n\n## d {#valid} ##\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(scan.headings().len(), 4);
    assert!(scan.headings()[0].anchor().is_none());
    assert!(scan.headings()[1].anchor().is_none());
    assert!(scan.headings()[2].anchor().is_none());
    assert_eq!(
        scan.headings()[3]
            .anchor()
            .expect("closing hashes follow the anchor")
            .id(),
        "valid"
    );
    assert_eq!(source_slice(source, scan.headings()[3].text_range()), "d");
}

#[test]
fn anchor_only_heading_has_an_empty_text_range() {
    let source = "## {#only}\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    let heading = &scan.headings()[0];
    assert_eq!(heading.anchor().expect("anchor").id(), "only");
    assert_eq!(heading.text_range(), 3..3);
    assert_eq!(source_slice(source, heading.text_range()), "");
    assert!(scan.scannable_ranges().is_empty());
}

#[test]
fn duplicate_anchors_report_both_ranges() {
    let source = "## 第一 {#same}\n\n## 第二 {#same}\n";
    let scan = scan_markdown(source);
    let first = scan.headings()[0]
        .anchor()
        .expect("first heading anchor")
        .range();
    let second = scan.headings()[1]
        .anchor()
        .expect("second heading anchor")
        .range();
    assert_eq!(source_slice(source, first.clone()), "{#same}");
    assert_eq!(source_slice(source, second.clone()), "{#same}");
    let error = scan
        .errors()
        .iter()
        .find(|error| matches!(error, MarkdownError::DuplicateAnchor { .. }))
        .expect("duplicate anchor is reported");
    assert_eq!(error.range(), second);
    assert_eq!(error.related_range(), Some(first));
    assert_eq!(error.code().as_str(), "text.markdown_anchor_duplicate");
}

#[test]
fn nested_sections_end_at_the_next_heading_of_the_same_or_higher_depth() {
    let source = "## 一 {#s01}\n\ntext\n\n### 二 {#s02}\n\nmore\n\n## 三 {#s03}\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    let headings = scan.headings();
    assert_eq!(headings.len(), 3);
    assert_eq!(
        source_slice(source, headings[0].section_range()),
        "## 一 {#s01}\n\ntext\n\n### 二 {#s02}\n\nmore\n\n"
    );
    assert_eq!(
        source_slice(source, headings[1].section_range()),
        "### 二 {#s02}\n\nmore\n\n"
    );
    assert_eq!(
        source_slice(source, headings[2].section_range()),
        "## 三 {#s03}\n"
    );
}

#[test]
fn code_html_and_link_destinations_are_not_scannable() {
    let source = "prose @{keep}\n\n```text\n@{fenced}\n```\n\n    @{indented}\n\ninline `@{inline}` end\n\n<div>\n@{html}\n</div>\n\n[label](@{destination}) and @{after}\n\n<https://example.com/@{autolink}>\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(
        scanned_slices(source, &scan),
        vec!["prose @{keep}", "inline ", " end", "label", " and @{after}"]
    );
    for reference in ["@{keep}", "@{after}"] {
        let position = source.find(reference).expect("the reference exists");
        assert!(range_contains(&scan, position), "{reference}");
    }
    for excluded in [
        "@{fenced}",
        "@{indented}",
        "@{inline}",
        "@{html}",
        "@{destination}",
        "@{autolink}",
    ] {
        let position = source.find(excluded).expect("the excluded text exists");
        assert!(!range_contains(&scan, position), "{excluded}");
    }
}

#[test]
fn references_in_link_labels_are_scannable() {
    let source = "[@{label}](https://example.com)\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(scanned_slices(source, &scan), vec!["@{label}"]);
}

#[test]
fn flow_plain_values_report_only_the_value_range() {
    let source = "---\nid: script\nkind: script\nname: 客栈\naliases: [The Inn, Inn]\nsection_aliases: {s02: [Turn, 转身]}\n---\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    let front_matter = scan.front_matter().expect("front matter is present");
    let alias_slices: Vec<&str> = front_matter
        .aliases()
        .iter()
        .map(|alias| source_slice(source, alias.range()))
        .collect();
    assert_eq!(alias_slices, vec!["The Inn", "Inn"]);
    let section = &front_matter.section_aliases()[0];
    assert_eq!(source_slice(source, section.section().range()), "s02");
    let section_alias_slices: Vec<&str> = section
        .aliases()
        .iter()
        .map(|alias| source_slice(source, alias.range()))
        .collect();
    assert_eq!(section_alias_slices, vec!["Turn", "转身"]);
}

#[test]
fn images_and_link_definitions_are_not_scannable() {
    let source = "![@{alt}](@{image-destination})\n\n[label][ref] @{after}\n\n[ref]: https://example.com/@{definition}\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(scanned_slices(source, &scan), vec!["label", " @{after}"]);
    for excluded in ["@{alt}", "@{image-destination}", "@{definition}"] {
        let position = source.find(excluded).expect("the excluded text exists");
        assert!(!range_contains(&scan, position), "{excluded}");
    }
}

#[test]
fn front_matter_is_not_scannable() {
    let source =
        "---\nid: script\nkind: script\nname: 客栈\nsummary: \"@{literal}\"\n---\n\n@{real}\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(scanned_slices(source, &scan), vec!["@{real}"]);
    let position = source.find("@{literal}").expect("the literal exists");
    assert!(!range_contains(&scan, position));
}

#[test]
fn crlf_document_keeps_byte_ranges() {
    let source = "---\r\nid: script\r\nkind: script\r\nname: 客栈\r\n---\r\n\r\n## 转身 {#s02}\r\n\r\n@{linxiao} 回头。\r\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    let front_matter = scan.front_matter().expect("front matter is present");
    assert_eq!(front_matter.name().text(), "客栈");
    assert_eq!(source_slice(source, front_matter.name().range()), "客栈");
    assert_eq!(
        source_slice(source, front_matter.content_range()),
        "id: script\r\nkind: script\r\nname: 客栈\r\n"
    );
    assert_eq!(
        source_slice(source, scan.headings()[0].text_range()),
        "转身"
    );
    assert_eq!(
        source_slice(source, scan.headings()[0].anchor().expect("anchor").range()),
        "{#s02}"
    );
    assert_eq!(
        scanned_slices(source, &scan),
        vec!["转身", "@{linxiao} 回头。"]
    );
    for range in scan.scannable_ranges() {
        assert!(source.is_char_boundary(range.start));
        assert!(source.is_char_boundary(range.end));
    }
}

#[test]
fn multibyte_text_keeps_byte_ranges() {
    let source = "## 中文标题 {#s01}\n\n（前）@{linxiao}（后）\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(
        source_slice(source, scan.headings()[0].text_range()),
        "中文标题"
    );
    assert_eq!(
        source_slice(source, scan.headings()[0].anchor().expect("anchor").range()),
        "{#s01}"
    );
    assert_eq!(
        scanned_slices(source, &scan),
        vec!["中文标题", "（前）@{linxiao}（后）"]
    );
    let position = source.find("@{linxiao}").expect("the reference exists");
    assert!(range_contains(&scan, position));
    for range in scan.scannable_ranges() {
        assert!(source.is_char_boundary(range.start));
        assert!(source.is_char_boundary(range.end));
    }
}

#[test]
fn byte_order_mark_before_front_matter_is_preserved_in_offsets() {
    let source = "\u{feff}---\nid: script\nkind: script\nname: 客栈\n---\n\n# 标题 {#top}\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    let front_matter = scan.front_matter().expect("front matter follows the mark");
    assert_eq!(front_matter.block_range().start, 3);
    assert_eq!(source_slice(source, front_matter.id().range()), "script");
    assert_eq!(
        source_slice(source, scan.headings()[0].text_range()),
        "标题"
    );
}

#[test]
fn empty_and_front_matter_only_documents_scan_cleanly() {
    let empty = scan_markdown("");
    assert!(empty.is_valid());
    assert!(empty.front_matter().is_none());
    assert!(empty.headings().is_empty());
    assert!(empty.scannable_ranges().is_empty());

    let front_matter_only = scan_markdown("---\nid: script\nkind: script\nname: 客栈\n---\n");
    assert!(front_matter_only.is_valid());
    assert!(front_matter_only.front_matter().is_some());
    assert!(front_matter_only.headings().is_empty());
    assert!(front_matter_only.scannable_ranges().is_empty());
}

#[test]
fn error_codes_are_stable() {
    let scan = scan_markdown("---\nid: script\nowner: x\n---\n");
    let codes: Vec<String> = scan
        .errors()
        .iter()
        .map(|error| error.code().as_str().to_owned())
        .collect();
    assert!(
        codes
            .iter()
            .any(|code| code == "text.markdown_front_matter_unknown_key")
    );
    assert!(
        codes
            .iter()
            .any(|code| code == "text.markdown_front_matter_missing_field")
    );
}

#[test]
fn headings_inside_containers_and_setext_headings_keep_their_ranges() {
    let source = "Title\n===\n\n  ## Indented ##\n\n> ## Quoted {#quoted}\n> @{a}\n\n- item @{b}\n  ### Nested {#nested}\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    let headings: Vec<(u8, &str, &str)> = scan
        .headings()
        .iter()
        .map(|heading| {
            (
                heading.depth(),
                source_slice(source, heading.range()),
                source_slice(source, heading.text_range()),
            )
        })
        .collect();
    assert_eq!(
        headings,
        vec![
            (1, "Title\n===", "Title"),
            (2, "  ## Indented ##", "Indented"),
            (2, "## Quoted {#quoted}", "Quoted"),
            (3, "### Nested {#nested}", "Nested"),
        ]
    );
    assert_eq!(
        scanned_slices(source, &scan),
        vec!["Title", "Indented", "Quoted", "@{a}", "item @{b}", "Nested"]
    );
}

#[test]
fn soft_breaks_and_escapes_stay_inside_one_scannable_range() {
    let source = "first @{a}\nsecond \\*literal\\* &amp; @{b}\n\nhard  \nbreak\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(
        scanned_slices(source, &scan),
        vec![
            "first @{a}\nsecond \\*literal\\* &amp; @{b}",
            "hard",
            "break"
        ]
    );
}

#[test]
fn table_cells_are_scannable_without_their_code_spans() {
    let source = "| name | note |\n| --- | --- |\n| @{a} | x `@{code}` y |\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(
        scanned_slices(source, &scan),
        vec!["name", "note", "@{a}", "x ", " y"]
    );
}

#[test]
fn literal_autolinks_are_not_scannable() {
    for (source, expected) in [
        (
            "see https://example.com/@{ref}, then @{keep}\n",
            vec!["see ", ", then @{keep}"],
        ),
        ("go www.example.com/a_(b)/@{ref}.\n", vec!["go ", "."]),
        (
            "mail first.last@example.com now @{keep}\n",
            vec!["mail ", " now @{keep}"],
        ),
        (
            "[see https://example.com/@{ref}](target) @{keep}\n",
            vec!["see ", " @{keep}"],
        ),
        (
            "| https://example.com/@{ref}|@{keep} |\n| --- | --- |\n",
            vec!["@{keep}"],
        ),
        (
            "https://@{keep} and x@{keep}\n",
            vec!["https://@{keep} and x@{keep}"],
        ),
        (
            "a www._www.com/@{ref} @{keep}\n",
            vec!["a www._", " @{keep}"],
        ),
        (
            "a <http://b.example>www.c.example/@{keep}\n",
            vec!["a ", "www.c.example/@{keep}"],
        ),
        (
            "a ![b](c)www.d.example/@{keep}\n",
            vec!["a ", "www.d.example/@{keep}"],
        ),
    ] {
        let scan = scan_markdown(source);
        assert!(scan.is_valid(), "{:?}", scan.errors());
        assert_eq!(scanned_slices(source, &scan), expected, "{source}");
    }
}

#[test]
fn toml_front_matter_is_not_scannable() {
    let source = "+++\nname = \"@{literal}\"\n+++\n\n@{real}\n";
    let scan = scan_markdown(source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert_eq!(scanned_slices(source, &scan), vec!["@{real}"]);
}

#[test]
fn repeated_rejected_web_autolinks_stay_scannable() {
    let line = format!("@{{a}} {}x @{{b}}", "www._".repeat(40_000));
    let source = format!("{line}\n");
    let scan = scan_markdown(&source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    assert!(scanned_slices(&source, &scan) == [line.as_str()]);
}

#[test]
fn many_chapters_keep_every_section_and_scannable_range() {
    let source = (0..8_000)
        .map(|index| {
            format!("## Chapter {index} {{#ch{index}}}\n\nMeet @{{hero}} *now*.\n\n- a `b`\n\n")
        })
        .collect::<String>();
    let scan = scan_markdown(&source);
    assert!(scan.is_valid(), "{:?}", scan.errors());
    let headings = scan.headings();
    assert_eq!(headings.len(), 8_000);
    assert_eq!(scan.scannable_ranges().len(), 8_000 * 5);
    assert!(
        headings
            .windows(2)
            .all(|pair| pair[0].section_range().end == pair[1].range().start)
    );
    let last = &headings[7_999];
    assert_eq!(last.anchor().expect("anchor").id(), "ch7999");
    assert_eq!(last.section_range().end, source.len());
}
