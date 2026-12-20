//! Source handling, diagnostics, lexer, syntax tree and parser for the
//! sammet language (Stage 1, see `docs/language-spec.md`).
//!
//! The usual entry point is [`parse_source`], which lexes and parses one file
//! into a [`ast::Program`] or returns the first [`Diagnostic`] found.

pub mod ast;
pub mod diagnostic;
pub mod lexer;
pub mod parser;
pub mod source;
pub mod token;

pub use diagnostic::{Category, Diagnostic, TraceEntry};
pub use lexer::lex;
pub use parser::{parse_source, parse_tokens};
pub use source::{load_source, FileId, SourceFile, SourceMap, Span};

#[cfg(test)]
mod tests;
