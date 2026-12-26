//! Shows how ponsh reads a script.
//!
//! Without arguments, parses standard input and prints its tree and its canonical form:
//!
//! ```text
//! echo 'if true; then echo hi; fi' | cargo run -p ponsh-syntax --example syntax
//! ```
//!
//! With file arguments, checks that each file parses and survives a round trip through the
//! printer, and reports the files that do not.

use std::process::ExitCode;
use std::{env, fs, io};

use ponsh_syntax::{dump, parse, print};

fn main() -> io::Result<ExitCode> {
    let files: Vec<String> = env::args().skip(1).collect();
    if files.is_empty() {
        let source = io::read_to_string(io::stdin())?;
        return Ok(match parse(&source) {
            Ok(script) => {
                print!("{}---\n{}", dump(&script, &source), print(&script, &source));
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error} (incomplete: {})", error.is_incomplete());
                ExitCode::FAILURE
            }
        });
    }

    let mut failed = false;
    for file in &files {
        let Ok(source) = fs::read_to_string(file) else {
            continue;
        };
        if let Err(message) = check(&source) {
            println!("{file}: {message}");
            failed = true;
        }
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn check(source: &str) -> Result<(), String> {
    let script = parse(source).map_err(|error| {
        let line = source[..error.span().start as usize].lines().count().max(1);
        format!("line {line}: {error}")
    })?;
    let printed = print(&script, source);
    let reparsed = parse(&printed).map_err(|error| format!("printed form: {error}"))?;
    if dump(&script, source) != dump(&reparsed, &printed) {
        return Err("printed form has a different tree".to_owned());
    }
    if print(&reparsed, &printed) != printed {
        return Err("printing is not idempotent".to_owned());
    }
    Ok(())
}
