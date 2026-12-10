use std::error::Error;
use std::fs::read_to_string;
use std::path::Path;

#[path = "evaluation/score.rs"]
mod score;

#[test]
fn recorded_runs_reproduce_results() -> Result<(), Box<dyn Error>> {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/migration/evals/project-model");
    let results = read_to_string(root.join("results.md"))?;
    let (_, marked) = results
        .split_once("<!-- format-eval:begin -->\n")
        .ok_or("缺少评测结果开始标记")?;
    let (committed, _) = marked
        .split_once("<!-- format-eval:end -->")
        .ok_or("缺少评测结果结束标记")?;
    let generated = score::report(&root)?;
    println!("{generated}");
    assert_eq!(committed, generated);
    Ok(())
}

#[test]
fn unmatched_edit_gets_diagnostics() -> Result<(), Box<dyn Error>> {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/migration/evals/project-model");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/evaluation/unescaped-prompt.json");
    let diagnostic = score::diagnostic(&root, "xml", "prompt-ampersand", &fixture)?;
    assert!(diagnostic.starts_with("nodes/poster.xml:2:"));
    assert!(diagnostic.contains("[parse.xml]"));
    Ok(())
}
