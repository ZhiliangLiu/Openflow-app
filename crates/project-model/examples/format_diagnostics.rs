use std::env;
use std::error::Error;
use std::io::{Write, stdout};
use std::path::Path;

#[path = "../tests/integration/evaluation/score.rs"]
mod score;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let mut output = stdout().lock();
    match arguments.as_slice() {
        [root, mode] if mode == "--report" => {
            write!(output, "{}", score::report(Path::new(root))?)?
        }
        [root, format, case, snapshot] => writeln!(
            output,
            "{}",
            score::diagnostic(Path::new(root), format, case, Path::new(snapshot))?
        )?,
        _ => {
            return Err(
                "用法：format_diagnostics <评测目录> --report | <格式> <题目> <快照>".into(),
            );
        }
    }
    Ok(())
}
