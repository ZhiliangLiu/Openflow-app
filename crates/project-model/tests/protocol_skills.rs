use std::error::Error;
use std::fs::read_to_string;
use std::path::Path;

use project_model::{
    parse_entity, parse_generation_node, parse_manifest, parse_reference, scan_references,
};

type TestResult = Result<(), Box<dyn Error>>;

fn read_protocol_skill(name: &str) -> Result<String, std::io::Error> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../resources/skills/protocol")
        .join(name)
        .join("SKILL.md");
    read_to_string(path)
}

fn extract_fenced_blocks(markdown: &str, language: &str) -> Vec<String> {
    let fence = format!("```{language}");
    let mut blocks = Vec::new();
    let mut active = false;
    let mut current = String::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if !active {
            if trimmed == fence {
                active = true;
                current.clear();
            }
        } else if trimmed == "```" {
            blocks.push(current.clone());
            active = false;
        } else {
            current.push_str(line);
            current.push('\n');
        }
    }
    blocks
}

#[test]
fn protocol_entity_examples_parse_without_diagnostics() -> TestResult {
    let content = read_protocol_skill("entity")?;
    let blocks = extract_fenced_blocks(&content, "xml");
    assert!(!blocks.is_empty());
    for block in blocks {
        let parsed = parse_entity(&block, "doc-check");
        assert!(
            parsed.is_valid(),
            "protocol/entity XML example failed: {:?}",
            parsed.diagnostics()
        );
    }
    Ok(())
}

#[test]
fn protocol_gen_node_examples_parse_without_diagnostics() -> TestResult {
    let content = read_protocol_skill("gen-node")?;
    let blocks = extract_fenced_blocks(&content, "xml");
    assert!(!blocks.is_empty());
    for block in blocks {
        let parsed = parse_generation_node(&block, "doc-check");
        assert!(
            parsed.is_valid(),
            "protocol/gen-node XML example failed: {:?}",
            parsed.diagnostics()
        );
    }
    Ok(())
}

#[test]
fn protocol_manifest_examples_parse_without_diagnostics() -> TestResult {
    let content = read_protocol_skill("manifest")?;
    let blocks = extract_fenced_blocks(&content, "toml");
    assert!(!blocks.is_empty());
    for block in blocks {
        let parsed = parse_manifest(&block, "doc-check");
        assert!(
            parsed.is_valid(),
            "protocol/manifest TOML example failed: {:?}",
            parsed.diagnostics()
        );
    }
    Ok(())
}

#[test]
fn protocol_mentions_examples_parse_without_errors() -> TestResult {
    let content = read_protocol_skill("mentions")?;
    let mut checked = 0usize;
    for segment in content.split('`').skip(1).step_by(2) {
        if !segment.starts_with("@{") || segment.contains('<') || segment.contains("...") {
            continue;
        }
        let parsed = parse_reference(segment)
            .ok_or_else(|| format!("protocol/mentions reference failed to parse: {segment}"))?;
        assert!(
            parsed.is_valid(),
            "protocol/mentions reference invalid ({segment}): {:?}",
            parsed.error()
        );
        checked += 1;
    }
    assert!(checked >= 5);
    Ok(())
}

#[test]
fn protocol_doc_examples_have_valid_frontmatter_and_references() -> TestResult {
    let content = read_protocol_skill("doc")?;
    let blocks = extract_fenced_blocks(&content, "markdown");
    assert!(!blocks.is_empty());
    for block in blocks {
        assert!(block.starts_with("---\n"));
        assert!(block.contains("\nid:"));
        assert!(
            block.contains("\nkind: script")
                || block.contains("\nkind: storyboard")
                || block.contains("\nkind: lore")
                || block.contains("\nkind: notes")
        );
        assert!(block.contains("\nname:"));
        assert!(block.contains("{#"));
        let range = 0..block.len();
        let references: Vec<_> = scan_references(&block, std::slice::from_ref(&range)).collect();
        assert!(!references.is_empty());
        for reference in references {
            assert!(
                reference.is_valid(),
                "protocol/doc reference invalid ({}): {:?}",
                reference.text(),
                reference.error()
            );
        }
    }
    Ok(())
}
