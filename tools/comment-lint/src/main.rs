#![expect(clippy::print_stdout, reason = "a command-line tool reports its findings on stdout")]

use std::path::PathBuf;
use std::process::ExitCode;

use settei_comment_lint::{scan_paths, workspace_root};

fn main() -> ExitCode {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let paths = if arguments.is_empty() { vec![workspace_root()] } else { arguments };
    match scan_paths(&paths) {
        Ok(findings) if findings.is_empty() => {
            println!("No Rust comments found.");
            ExitCode::SUCCESS
        }
        Ok(findings) => {
            for finding in &findings {
                println!(
                    "{}:{}:{}: remove this {} comment",
                    finding.path.display(),
                    finding.comment.line,
                    finding.comment.column,
                    finding.comment.kind.label()
                );
            }
            println!("{} Rust comment(s) found.", findings.len());
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("comment lint failed: {error}");
            ExitCode::FAILURE
        }
    }
}
