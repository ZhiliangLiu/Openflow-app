use std::io::Write;

use ui::cli::CliArgs;
use ui::run;

fn main() -> std::process::ExitCode {
    match CliArgs::parse_from(std::env::args().skip(1)) {
        Ok(args) => run(args),
        Err(message) => {
            let mut stderr = std::io::stderr();
            writeln!(stderr, "{message}").ok();
            std::process::ExitCode::from(2)
        }
    }
}
