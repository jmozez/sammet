//! Source files, positions and spans.

use std::fmt;

use crate::diagnostic::{Category, Diagnostic};

/// Identifies a source file inside a [`SourceMap`].
pub type FileId = u32;

/// A region of source text.
///
/// `start` and `end` are byte offsets into the file text (`end` is exclusive).
/// `line` and `col` give the 1-based position of the first character, and
/// `end_line` and `end_col` give the 1-based position one past the last
/// character. Columns count Unicode scalar values, so a tab or a multi-byte
/// character each count as one column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub file: FileId,
    pub start: usize,
    pub end: usize,
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
}

impl Span {
    /// A span from the start of `self` to the end of `other`.
    pub fn to(self, other: Span) -> Span {
        Span {
            file: self.file,
            start: self.start,
            line: self.line,
            col: self.col,
            end: other.end,
            end_line: other.end_line,
            end_col: other.end_col,
        }
    }

    /// True when the span covers more than one line.
    pub fn is_multiline(&self) -> bool {
        self.end_line > self.line
    }
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

/// One source file: its display name and its text.
#[derive(Clone, Debug)]
pub struct SourceFile {
    name: String,
    text: String,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        SourceFile {
            name: name.into(),
            text,
            line_starts,
        }
    }

    /// The name shown in diagnostics: the path as given, `<repl>` or `<stdin>`.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Number of lines in the file (an empty file has one empty line).
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// The text of a 1-based line, without its line ending.
    pub fn line(&self, line: u32) -> Option<&str> {
        let idx = (line as usize).checked_sub(1)?;
        let start = *self.line_starts.get(idx)?;
        let end = self
            .line_starts
            .get(idx + 1)
            .copied()
            .unwrap_or(self.text.len());
        let s = self.text.get(start..end)?;
        let s = s.strip_suffix('\n').unwrap_or(s);
        Some(s.strip_suffix('\r').unwrap_or(s))
    }

    /// The 1-based line and column of a byte offset.
    pub fn position(&self, offset: usize) -> (u32, u32) {
        let offset = offset.min(self.text.len());
        let idx = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.line_starts[idx];
        let col = self
            .text
            .get(start..offset)
            .map_or(offset - start, |s| s.chars().count());
        (idx as u32 + 1, col as u32 + 1)
    }
}

/// All source files known to a session, indexed by [`FileId`].
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        SourceMap::default()
    }

    /// Adds a file and returns its identifier.
    pub fn add(&mut self, name: impl Into<String>, text: impl Into<String>) -> FileId {
        self.files.push(SourceFile::new(name, text));
        (self.files.len() - 1) as FileId
    }

    pub fn get(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(id as usize)
    }

    /// The display name of a file, or `<unknown>`.
    pub fn name(&self, id: FileId) -> &str {
        self.get(id).map_or("<unknown>", |f| f.name())
    }
}

/// Decodes raw file bytes and adds them to `map`.
///
/// A leading UTF-8 byte order mark is removed. Invalid UTF-8 gives a
/// `LexError` `E0101` pointing at the first invalid byte; the file is still
/// added (with replacement characters) so the error can be rendered.
pub fn load_source(map: &mut SourceMap, name: &str, bytes: &[u8]) -> Result<FileId, Diagnostic> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(map.add(name, text)),
        Err(err) => {
            let valid = err.valid_up_to();
            let text = String::from_utf8_lossy(bytes).into_owned();
            let id = map.add(name, text);
            let file = map.get(id).expect("file was just added");
            let (line, col) = file.position(valid);
            let span = Span {
                file: id,
                start: valid,
                end: valid + 1,
                line,
                col,
                end_line: line,
                end_col: col + 1,
            };
            Err(Diagnostic::new(
                Category::LexError,
                "E0101",
                "source file is not valid UTF-8",
                span,
            )
            .with_label("this byte is not valid UTF-8")
            .with_help("save the file with UTF-8 encoding"))
        }
    }
}
