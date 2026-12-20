//! The interactive REPL (`sammet` with no arguments).

use std::io::{BufRead, Write};
use std::process::ExitCode;

use sammet_check::Checker;
use sammet_syntax::{parse_source, Diagnostic, SourceMap};
use sammet_vm::{Interpreter, Value};

const PROMPT: &str = "sammet> ";
const CONTINUE_PROMPT: &str = "    ... ";

const HELP: &str = "\
Type sammet code and press Enter to run it. Bindings and functions persist
between inputs, and the value of an expression is printed.

An unfinished input (an open bracket, or a line ending in an operator)
continues on the next line; an empty line runs what has been typed so far.

Commands:
  :help          show this help
  :quit, :exit   leave the REPL (end of input, Ctrl-D, also works)
";

/// Runs the REPL on standard input until `:quit` or end of input.
pub fn run() -> ExitCode {
    let interactive = crate::stdin_is_terminal();
    if interactive {
        println!(
            "sammet {} REPL. Type :help for help, :quit to leave.",
            crate::VERSION
        );
    }
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut session = Session::new();
    let mut buffer = String::new();
    loop {
        let prompt = if buffer.is_empty() {
            PROMPT
        } else {
            CONTINUE_PROMPT
        };
        print!("{prompt}");
        let _ = std::io::stdout().flush();

        let mut line = String::new();
        match input.read_line(&mut line) {
            Ok(0) => {
                // End of input: run anything left over, then leave cleanly.
                if !buffer.trim().is_empty() {
                    println!();
                    session.run_input(&buffer, true);
                }
                println!();
                return ExitCode::SUCCESS;
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("error: cannot read input: {e}");
                return ExitCode::from(1);
            }
        }
        if !interactive {
            // Echo piped input so transcripts read naturally.
            print!("{}", line.trim_end_matches(['\n', '\r']));
            println!();
        }

        let trimmed = line.trim();
        if buffer.is_empty() {
            match trimmed {
                "" => continue,
                ":quit" | ":exit" | ":q" => return ExitCode::SUCCESS,
                ":help" | ":h" => {
                    print!("{HELP}");
                    continue;
                }
                cmd if cmd.starts_with(':') => {
                    eprintln!(
                        "error: unknown command `{cmd}`; type :help for the list of commands"
                    );
                    continue;
                }
                _ => {}
            }
        }

        let force = trimmed.is_empty();
        buffer.push_str(line.trim_end_matches(['\n', '\r']));
        buffer.push('\n');
        if session.run_input(&buffer, force) {
            buffer.clear();
        }
    }
}

/// A REPL session: sources, checker and interpreter state that persist
/// between inputs.
pub struct Session {
    sources: SourceMap,
    checker: Checker,
    interp: Interpreter,
}

impl Session {
    pub fn new() -> Self {
        Session {
            sources: SourceMap::new(),
            checker: Checker::new(),
            interp: Interpreter::with_stdout(),
        }
    }

    /// Lexes, parses, checks and runs one input. Returns `false` if the input
    /// is unfinished and more lines should be read (unless `force` is set).
    pub fn run_input(&mut self, text: &str, force: bool) -> bool {
        let file = self.sources.add("<repl>", text);
        let program = match parse_source(file, text) {
            Ok(p) => p,
            Err(d) if d.incomplete && !force => return false,
            Err(d) => {
                self.report(&[d]);
                return true;
            }
        };
        if let Err(errors) = self.checker.check_program(&program) {
            self.report(&errors);
            return true;
        }
        match self.interp.run_program(&program) {
            Ok(Value::Unit) => {}
            Ok(v) => println!("{}", v.repr()),
            Err(d) => {
                self.interp.flush();
                self.report(&[d]);
            }
        }
        true
    }

    fn report(&self, diagnostics: &[Diagnostic]) {
        let _ = std::io::stdout().flush();
        for d in diagnostics {
            eprint!("{}", d.render(&self.sources));
        }
    }
}
