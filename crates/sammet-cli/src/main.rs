//! The `sammet` command-line tool.
//!
//! ```text
//! sammet                    start the interactive REPL
//! sammet <file.smt>         run a program
//! sammet run <file.smt>     run a program
//! sammet check <file.smt>   lex, parse and check without running
//! sammet --version | -V     print the version
//! sammet --help | -h        print usage
//! ```
//!
//! Exit status (section 7.2): 0 on success, 1 for a `RuntimeError`, 2 for a
//! `LexError`, `ParseError` or `CheckError`, and 64 for command-line usage
//! errors (including a file that cannot be read).

mod repl;

use std::io::{IsTerminal, Read};
use std::process::ExitCode;

use sammet_check::Checker;
use sammet_syntax::{load_source, parse_source, Diagnostic, SourceMap};
use sammet_vm::{with_large_stack, Interpreter};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const EXIT_RUNTIME: u8 = 1;
const EXIT_STATIC: u8 = 2;
const EXIT_USAGE: u8 = 64;

fn usage() -> String {
    format!(
        "\
sammet {VERSION}: a language for statistics, mathematics and engineering

Usage:
  sammet                     start the interactive REPL
  sammet <file.smt>          run a program
  sammet run <file.smt>      run a program
  sammet check <file.smt>    check a program without running it
  sammet --version, -V       print the version
  sammet --help, -h          print this help

Use `-` as the file name to read the program from standard input.

Exit status: 0 success, 1 runtime error, 2 lex, parse or check error,
64 command-line usage error.
"
    )
}

fn usage_error(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    eprintln!("Run `sammet --help` for usage.");
    ExitCode::from(EXIT_USAGE)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    with_large_stack(move || dispatch(&args))
}

fn dispatch(args: &[String]) -> ExitCode {
    let first = args.first().map(String::as_str);
    match first {
        None => repl::run(),
        Some("--version" | "-V") => {
            if args.len() > 1 {
                return usage_error("`--version` takes no arguments");
            }
            println!("sammet {VERSION}");
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            print!("{}", usage());
            ExitCode::SUCCESS
        }
        Some("run") => match &args[1..] {
            [file] => run_file(file, false),
            [] => usage_error("`sammet run` needs a file, for example `sammet run program.smt`"),
            _ => usage_error("`sammet run` takes exactly one file"),
        },
        Some("check") => match &args[1..] {
            [file] => run_file(file, true),
            [] => {
                usage_error("`sammet check` needs a file, for example `sammet check program.smt`")
            }
            _ => usage_error("`sammet check` takes exactly one file"),
        },
        Some(opt) if opt.starts_with('-') && opt != "-" => {
            usage_error(&format!("unknown option `{opt}`"))
        }
        Some(file) => {
            if args.len() > 1 {
                return usage_error("only one program file can be run at a time");
            }
            run_file(file, false)
        }
    }
}

fn read_input(path: &str) -> Result<(String, Vec<u8>), String> {
    if path == "-" {
        let mut bytes = Vec::new();
        std::io::stdin()
            .read_to_end(&mut bytes)
            .map_err(|e| format!("cannot read standard input: {e}"))?;
        Ok(("<stdin>".to_string(), bytes))
    } else {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read `{path}`: {e}"))?;
        Ok((path.to_string(), bytes))
    }
}

fn report(sources: &SourceMap, diagnostics: &[Diagnostic]) {
    let mut text = String::new();
    for (i, d) in diagnostics.iter().enumerate() {
        if i > 0 {
            text.push('\n');
        }
        text.push_str(&d.render(sources));
    }
    if diagnostics.len() > 1 {
        text.push_str(&format!("\n{} errors found\n", diagnostics.len()));
    }
    eprint!("{text}");
}

/// Runs or checks one file and returns the exit status.
fn run_file(path: &str, check_only: bool) -> ExitCode {
    let (name, bytes) = match read_input(path) {
        Ok(x) => x,
        Err(msg) => return usage_error(&msg),
    };
    let mut sources = SourceMap::new();
    let file = match load_source(&mut sources, &name, &bytes) {
        Ok(id) => id,
        Err(d) => {
            report(&sources, &[d]);
            return ExitCode::from(EXIT_STATIC);
        }
    };
    let text = sources
        .get(file)
        .map(|f| f.text().to_string())
        .unwrap_or_default();
    let program = match parse_source(file, &text) {
        Ok(p) => p,
        Err(d) => {
            report(&sources, &[d]);
            return ExitCode::from(EXIT_STATIC);
        }
    };
    if let Err(errors) = Checker::new().check_program(&program) {
        report(&sources, &errors);
        return ExitCode::from(EXIT_STATIC);
    }
    if check_only {
        println!("OK: {name}: no errors found");
        return ExitCode::SUCCESS;
    }
    let mut interp = Interpreter::with_stdout();
    match interp.run_program(&program) {
        Ok(_) => ExitCode::SUCCESS,
        Err(d) => {
            interp.flush();
            report(&sources, &[d]);
            ExitCode::from(EXIT_RUNTIME)
        }
    }
}

/// True if standard input is an interactive terminal.
pub fn stdin_is_terminal() -> bool {
    std::io::stdin().is_terminal()
}
