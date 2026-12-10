use std::env;
use std::error::Error;
use std::path::Path;

#[path = "../tests/evaluation/score.rs"]
mod score;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    match arguments.as_slice() {
        [root, mode] if mode == "--report" => print!("{}", score::report(Path::new(root))?),
        [root, format, case, snapshot] => println!(
            "{}",
            score::diagnostic(Path::new(root), format, case, Path::new(snapshot))?
        ),
        _ => {
            return Err(
                "用法：format_diagnostics <评测目录> --report | <格式> <题目> <快照>".into(),
            );
        }
    }
    Ok(())
}
