use ui::agent::markdown_block::parse_inline_spans;
use ui::agent::split_markdown_chunks;

#[test]
fn long_literals_are_distinguished_without_splitting_cjk_or_english_prose() {
    let spans = parse_inline_spans(
        "查看 https://example.com/assets/rainy-night-inn-door?token=abc123 里的中文说明和 English words 保持一致。",
    );
    let literal = spans
        .iter()
        .find(|span| span.code)
        .expect("long literal span");
    assert_eq!(
        literal.text.as_ref(),
        "https://example.com/assets/rainy-night-inn-door?token=abc123"
    );
    assert!(
        spans
            .iter()
            .any(|span| !span.code && span.text.contains("查看 "))
    );
    assert!(spans.iter().any(|span| {
        !span.code && span.text.contains("里的中文说明和 English words 保持一致。")
    }));
    let cjk = "这是一段没有空格的很长很长的中文段落用来确认不会被误判为代码。";
    assert!(parse_inline_spans(cjk).iter().all(|span| !span.code));
    assert!(
        parse_inline_spans("edit nodes/shot.xml")
            .iter()
            .all(|span| !span.code)
    );
}

#[test]
fn long_literals_keep_markdown_links_code_spans_and_copy_text_intact() {
    let source = "看 [文档](https://example.com/a/very-long-link?token=secret) 和 `https://example.com/a/very/long/path?x=1` 以及 https://example.com/a/very/long/path?token=abc123 与 English prose。";
    let spans = parse_inline_spans(source);
    let link = spans
        .iter()
        .find(|span| span.link_url.is_some())
        .expect("markdown link");
    assert_eq!(link.text.as_ref(), "文档");
    assert_eq!(
        link.link_url.as_deref(),
        Some("https://example.com/a/very-long-link?token=secret")
    );
    let explicit_code = spans
        .iter()
        .find(|span| {
            span.code && span.text.as_ref() == "https://example.com/a/very/long/path?x=1"
        })
        .expect("explicit code span");
    assert_eq!(
        explicit_code.text.as_ref(),
        "https://example.com/a/very/long/path?x=1"
    );
    let bare_literal = spans
        .iter()
        .find(|span| span.code && span.text.ends_with("abc123"))
        .expect("long literal span");
    assert_eq!(
        bare_literal.text.as_ref(),
        "https://example.com/a/very/long/path?token=abc123"
    );
    let visible = spans
        .iter()
        .map(|span| span.text.as_ref())
        .collect::<String>();
    assert_eq!(
        visible,
        "看 文档 和 https://example.com/a/very/long/path?x=1 以及 https://example.com/a/very/long/path?token=abc123 与 English prose。"
    );
}

#[test]
fn splits_without_breaking_code_fences() {
    let source = format!(
        "intro\n\n```rust\n{}\n```\n\ntail",
        "let value = 1;\n".repeat(2000)
    );
    let chunks = split_markdown_chunks(&source, 1024);
    assert!(chunks.len() > 1);
    assert_eq!(
        chunks.join("").matches("```").count(),
        source.matches("```").count()
    );
}

#[test]
fn repeats_reference_definitions() {
    let source = format!("[id]: https://example.com\n\n{}", "text\n".repeat(2000));
    let chunks = split_markdown_chunks(&source, 1024);
    assert!(chunks.len() > 1);
    assert!(chunks[1..].iter().all(|chunk| chunk.contains("[id]:")));
}
