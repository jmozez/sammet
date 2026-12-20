//! Structured diagnostics and their human-readable rendering (section 7).

use std::fmt;
use std::fmt::Write as _;

use crate::source::{SourceFile, SourceMap, Span};

/// The phase that found a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    LexError,
    ParseError,
    CheckError,
    RuntimeError,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::LexError => "LexError",
            Category::ParseError => "ParseError",
            Category::CheckError => "CheckError",
            Category::RuntimeError => "RuntimeError",
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One entry of a runtime call trace: the function that was running and the
/// place it was called from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceEntry {
    pub function: String,
    pub span: Span,
}

/// A problem found while lexing, parsing, checking or running a program.
///
/// The fields every diagnostic has are public; optional details (label,
/// related places, notes, help and the call trace) are kept in one boxed
/// struct so that `Result<T, Diagnostic>` stays small.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    /// Stable code such as `E0302`.
    pub code: &'static str,
    pub category: Category,
    /// One sentence, lower-case start, no full stop.
    pub message: String,
    /// The primary location.
    pub span: Span,
    /// True when the error was caused by reaching the end of the input, so an
    /// interactive session can ask for more lines.
    pub incomplete: bool,
    details: Box<Details>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Details {
    label: Option<String>,
    secondary: Vec<(Span, String)>,
    notes: Vec<String>,
    help: Vec<String>,
    trace: Vec<TraceEntry>,
}

/// Longest call trace shown in full; longer traces are shortened.
const MAX_TRACE_SHOWN: usize = 20;

impl Diagnostic {
    pub fn new(
        category: Category,
        code: &'static str,
        message: impl Into<String>,
        span: Span,
    ) -> Self {
        Diagnostic {
            code,
            category,
            message: message.into(),
            span,
            incomplete: false,
            details: Box::default(),
        }
    }

    /// Short text shown after the carets.
    pub fn label(&self) -> Option<&str> {
        self.details.label.as_deref()
    }

    /// Related places, shown with `-` instead of `^`.
    pub fn secondary(&self) -> &[(Span, String)] {
        &self.details.secondary
    }

    /// `note:` lines.
    pub fn notes(&self) -> &[String] {
        &self.details.notes
    }

    /// `help:` lines.
    pub fn help(&self) -> &[String] {
        &self.details.help
    }

    /// Runtime call trace, innermost call first.
    pub fn trace(&self) -> &[TraceEntry] {
        &self.details.trace
    }

    /// Adds a caller to the runtime call trace.
    pub fn push_trace(&mut self, entry: TraceEntry) {
        self.details.trace.push(entry);
    }

    pub fn lex(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self::new(Category::LexError, code, message, span)
    }

    pub fn parse(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self::new(Category::ParseError, code, message, span)
    }

    pub fn check(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self::new(Category::CheckError, code, message, span)
    }

    pub fn runtime(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self::new(Category::RuntimeError, code, message, span)
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.details.label = Some(label.into());
        self
    }

    pub fn with_secondary(mut self, span: Span, label: impl Into<String>) -> Self {
        self.details.secondary.push((span, label.into()));
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.details.notes.push(note.into());
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.details.help.push(help.into());
        self
    }

    pub fn with_incomplete(mut self, incomplete: bool) -> Self {
        self.incomplete = incomplete;
        self
    }

    /// Renders the diagnostic in the human-readable format of section 7.2.
    pub fn render(&self, sources: &SourceMap) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "error[{}] {}: {}",
            self.code, self.category, self.message
        );
        let file = sources.get(self.span.file);

        let mut marks: Vec<Mark> = Vec::new();
        if let Some(f) = file {
            marks.push(Mark::new(f, &self.span, '^', self.details.label.clone(), 0));
            for (i, (span, label)) in self.details.secondary.iter().enumerate() {
                if span.file == self.span.file {
                    marks.push(Mark::new(f, span, '-', Some(label.clone()), i + 1));
                }
            }
        }
        let max_line = marks.iter().map(|m| m.line).max().unwrap_or(self.span.line);
        let width = max_line.to_string().len().max(2);

        let _ = writeln!(
            out,
            "{:width$}--> {}:{}:{}",
            "",
            sources.name(self.span.file),
            self.span.line,
            self.span.col
        );

        if let Some(f) = file {
            let _ = writeln!(out, "{:width$} |", "");
            marks.sort_by_key(|m| (m.line, m.order));
            let mut last_line = None;
            for m in &marks {
                let text = f.line(m.line).unwrap_or("");
                if last_line != Some(m.line) {
                    let _ = writeln!(out, "{:>width$} | {}", m.line, text);
                }
                last_line = Some(m.line);
                let pad: String = text
                    .chars()
                    .take(m.col.saturating_sub(1) as usize)
                    .map(|c| if c == '\t' { '\t' } else { ' ' })
                    .collect();
                let mut line = format!("{:width$} | {}{}", "", pad, m.ch.to_string().repeat(m.len));
                if let Some(label) = &m.label {
                    line.push(' ');
                    line.push_str(label);
                }
                let _ = writeln!(out, "{}", line.trim_end());
            }
        }

        let mut notes = Vec::new();
        if self.span.is_multiline() {
            notes.push(format!(
                "the highlighted code ends at line {}, column {}",
                self.span.end_line, self.span.end_col
            ));
        }
        notes.extend(self.details.notes.iter().cloned());

        let has_tail =
            !self.details.trace.is_empty() || !notes.is_empty() || !self.details.help.is_empty();
        if has_tail && file.is_some() {
            let _ = writeln!(out, "{:width$} |", "");
        }
        let trace_line = |out: &mut String, t: &TraceEntry| {
            let _ = writeln!(
                out,
                "note: called from `{}` at {}:{}:{}",
                t.function,
                sources.name(t.span.file),
                t.span.line,
                t.span.col
            );
        };
        if self.details.trace.len() > MAX_TRACE_SHOWN {
            let head = MAX_TRACE_SHOWN / 2;
            let tail = MAX_TRACE_SHOWN - head;
            for t in &self.details.trace[..head] {
                trace_line(&mut out, t);
            }
            let _ = writeln!(
                out,
                "note: ... {} more calls not shown ...",
                self.details.trace.len() - head - tail
            );
            for t in &self.details.trace[self.details.trace.len() - tail..] {
                trace_line(&mut out, t);
            }
        } else {
            for t in &self.details.trace {
                trace_line(&mut out, t);
            }
        }
        for note in &notes {
            let _ = writeln!(out, "note: {}", note);
        }
        for help in &self.details.help {
            let _ = writeln!(out, "help: {}", help);
        }
        out
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "error[{}] {}: {} at {}:{}",
            self.code, self.category, self.message, self.span.line, self.span.col
        )
    }
}

impl std::error::Error for Diagnostic {}

/// One underlined region in a rendered snippet.
struct Mark {
    line: u32,
    col: u32,
    len: usize,
    ch: char,
    label: Option<String>,
    order: usize,
}

impl Mark {
    fn new(file: &SourceFile, span: &Span, ch: char, label: Option<String>, order: usize) -> Self {
        let line_len = file.line(span.line).map_or(0, |l| l.chars().count());
        let len = if span.is_multiline() {
            (line_len + 1).saturating_sub(span.col as usize)
        } else {
            span.end_col.saturating_sub(span.col) as usize
        };
        Mark {
            line: span.line,
            col: span.col,
            len: len.max(1),
            ch,
            label,
            order,
        }
    }
}
