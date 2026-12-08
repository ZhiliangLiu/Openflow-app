use ui::agent::split_markdown_chunks;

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
