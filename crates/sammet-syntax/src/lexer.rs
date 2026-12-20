//! The lexer: turns source text into tokens (section 3).

use crate::diagnostic::Diagnostic;
use crate::source::{FileId, Span};
use crate::token::{Token, TokenKind};

/// Lexes a whole source file.
///
/// The result always ends with an [`TokenKind::Eof`] token. Line breaks are
/// turned into [`TokenKind::Newline`] tokens only where section 3.2 says a
/// statement may end. The lexer stops at the first error.
pub fn lex(file: FileId, src: &str) -> Result<Vec<Token>, Diagnostic> {
    let raw = Lexer::new(file, src).run()?;
    Ok(filter_newlines(raw))
}

#[derive(Clone, Copy)]
struct Pos {
    offset: usize,
    line: u32,
    col: u32,
}

struct Lexer<'a> {
    src: &'a str,
    chars: Vec<(usize, char)>,
    i: usize,
    line: u32,
    col: u32,
    file: FileId,
    out: Vec<Token>,
}

impl<'a> Lexer<'a> {
    fn new(file: FileId, src: &'a str) -> Self {
        Lexer {
            src,
            chars: src.char_indices().collect(),
            i: 0,
            line: 1,
            col: 1,
            file,
            out: Vec::new(),
        }
    }

    fn offset(&self) -> usize {
        self.chars.get(self.i).map_or(self.src.len(), |c| c.0)
    }

    fn pos(&self) -> Pos {
        Pos {
            offset: self.offset(),
            line: self.line,
            col: self.col,
        }
    }

    fn peek(&self) -> Option<char> {
        self.peek_at(0)
    }

    fn peek_at(&self, k: usize) -> Option<char> {
        self.chars.get(self.i + k).map(|c| c.1)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn span_from(&self, start: Pos) -> Span {
        Span {
            file: self.file,
            start: start.offset,
            end: self.offset(),
            line: start.line,
            col: start.col,
            end_line: self.line,
            end_col: self.col,
        }
    }

    fn push(&mut self, kind: TokenKind, start: Pos) {
        let span = self.span_from(start);
        self.out.push(Token { kind, span });
    }

    fn run(mut self) -> Result<Vec<Token>, Diagnostic> {
        while let Some(c) = self.peek() {
            let start = self.pos();
            match c {
                ' ' | '\t' => {
                    self.bump();
                }
                '\n' => {
                    self.bump();
                    self.push_newline(start, 1);
                }
                '\r' => {
                    if self.peek_at(1) == Some('\n') {
                        self.bump();
                        self.bump();
                        self.push_newline(start, 2);
                    } else {
                        self.bump();
                        return Err(Diagnostic::lex(
                            "E0102",
                            "a lone carriage return is not a valid line ending",
                            self.span_from(start),
                        )
                        .with_label("carriage return (CR) without a line feed")
                        .with_help("use LF or CRLF line endings"));
                    }
                }
                '#' => {
                    while let Some(c) = self.peek() {
                        if c == '\n' || c == '\r' {
                            break;
                        }
                        self.bump();
                    }
                }
                '0'..='9' => self.number(start)?,
                'a'..='z' | 'A'..='Z' | '_' => self.word(start),
                '"' => self.string(start)?,
                _ => self.operator(start, c)?,
            }
        }
        let end = self.pos();
        self.push(TokenKind::Eof, end);
        Ok(self.out)
    }

    fn push_newline(&mut self, start: Pos, bytes: usize) {
        let span = Span {
            file: self.file,
            start: start.offset,
            end: start.offset + bytes,
            line: start.line,
            col: start.col,
            end_line: start.line,
            end_col: start.col + 1,
        };
        self.out.push(Token {
            kind: TokenKind::Newline,
            span,
        });
    }

    fn eat_digits(&mut self) {
        while matches!(self.peek(), Some('0'..='9' | '_')) {
            self.bump();
        }
    }

    fn malformed(&self, start: Pos, message: impl Into<String>) -> Diagnostic {
        Diagnostic::lex("E0106", message, self.span_from(start)).with_label("malformed number")
    }

    fn number(&mut self, start: Pos) -> Result<(), Diagnostic> {
        self.eat_digits();
        let int_text = &self.src[start.offset..self.offset()];
        if int_text == "0" && matches!(self.peek(), Some('x' | 'o' | 'b' | 'X' | 'O' | 'B')) {
            while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == '_') {
                self.bump();
            }
            return Err(self
                .malformed(
                    start,
                    "hexadecimal, octal and binary literals are reserved for a later stage",
                )
                .with_help("write the number in decimal"));
        }
        if int_text.ends_with('_') {
            return Err(self
                .malformed(start, "a number cannot end with `_`")
                .with_help("use `_` only between digits, as in `1_000_000`"));
        }
        let mut is_float = false;
        if self.peek() == Some('.') {
            match self.peek_at(1) {
                Some(d) if d.is_ascii_digit() => {
                    self.bump();
                    self.eat_digits();
                    is_float = true;
                    if self.src[start.offset..self.offset()].ends_with('_') {
                        return Err(self.malformed(start, "a number cannot end with `_`"));
                    }
                }
                // `1..5` is a range; `x.name` style member access is left to the parser.
                Some('.') => {}
                Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
                _ => {
                    self.bump();
                    let text = self.src[start.offset..self.offset()].to_string();
                    return Err(self
                        .malformed(
                            start,
                            format!(
                                "a decimal point must have a digit on both sides, found `{text}`"
                            ),
                        )
                        .with_help(format!("write `{text}0` instead")));
                }
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.bump();
            if matches!(self.peek(), Some('+' | '-')) {
                self.bump();
            }
            if matches!(self.peek(), Some('0'..='9')) {
                self.eat_digits();
                is_float = true;
                if self.src[start.offset..self.offset()].ends_with('_') {
                    return Err(self.malformed(start, "a number cannot end with `_`"));
                }
            } else {
                let text = self.src[start.offset..self.offset()].to_string();
                return Err(self
                    .malformed(
                        start,
                        format!("malformed number `{text}`: the exponent needs digits"),
                    )
                    .with_help("write an exponent such as `1e5` or `1.5e-3`"));
            }
        }
        let text: String = self.src[start.offset..self.offset()]
            .chars()
            .filter(|&c| c != '_')
            .collect();
        if is_float {
            match text.parse::<f64>() {
                Ok(f) => self.push(TokenKind::Float(f), start),
                Err(_) => {
                    return Err(self.malformed(start, format!("malformed number `{text}`")));
                }
            }
        } else {
            match text.parse::<i64>() {
                Ok(n) => self.push(TokenKind::Int(n), start),
                Err(_) => {
                    return Err(Diagnostic::lex(
                        "E0105",
                        format!("integer literal `{text}` is too large for `Int`"),
                        self.span_from(start),
                    )
                    .with_label("does not fit in a 64-bit signed integer")
                    .with_note("the largest `Int` is 9223372036854775807")
                    .with_help(format!(
                        "write it as a Float instead, for example `{text}.0`"
                    )));
                }
            }
        }
        Ok(())
    }

    fn word(&mut self, start: Pos) {
        while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == '_') {
            self.bump();
        }
        let text = &self.src[start.offset..self.offset()];
        let kind = TokenKind::from_word(text);
        self.push(kind, start);
    }

    fn string(&mut self, start: Pos) -> Result<(), Diagnostic> {
        self.bump(); // opening quote
        let mut value = String::new();
        loop {
            match self.peek() {
                None | Some('\n') | Some('\r') => {
                    return Err(Diagnostic::lex(
                        "E0103",
                        "unterminated string literal",
                        self.span_from(start),
                    )
                    .with_label("this string has no closing `\"`")
                    .with_help("strings cannot span lines; write `\\n` for a line break"));
                }
                Some('"') => {
                    self.bump();
                    break;
                }
                Some('\\') => {
                    let esc_start = self.pos();
                    self.bump();
                    let c = match self.peek() {
                        None | Some('\n') | Some('\r') => continue,
                        Some(c) => c,
                    };
                    self.bump();
                    match c {
                        'n' => value.push('\n'),
                        't' => value.push('\t'),
                        'r' => value.push('\r'),
                        '\\' => value.push('\\'),
                        '"' => value.push('"'),
                        '0' => value.push('\0'),
                        'u' => value.push(self.unicode_escape(esc_start)?),
                        other => {
                            return Err(Diagnostic::lex(
                                "E0104",
                                format!("unknown escape sequence `\\{other}`"),
                                self.span_from(esc_start),
                            )
                            .with_label("unknown escape")
                            .with_help(
                                "valid escapes are `\\n`, `\\t`, `\\r`, `\\\\`, `\\\"`, `\\0` and `\\u{...}`",
                            ));
                        }
                    }
                }
                Some(c) => {
                    self.bump();
                    value.push(c);
                }
            }
        }
        self.push(TokenKind::Str(value), start);
        Ok(())
    }

    fn unicode_escape(&mut self, esc_start: Pos) -> Result<char, Diagnostic> {
        let bad = |lexer: &Self| {
            Diagnostic::lex(
                "E0104",
                "invalid Unicode escape",
                lexer.span_from(esc_start),
            )
            .with_label("expected 1 to 6 hexadecimal digits in braces")
            .with_help("write a Unicode escape as `\\u{1F600}`")
        };
        if self.peek() != Some('{') {
            return Err(bad(self));
        }
        self.bump();
        let mut digits = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_hexdigit() {
                digits.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if self.peek() != Some('}') || digits.is_empty() || digits.len() > 6 {
            return Err(bad(self));
        }
        self.bump();
        u32::from_str_radix(&digits, 16)
            .ok()
            .and_then(char::from_u32)
            .ok_or_else(|| {
                Diagnostic::lex(
                    "E0104",
                    format!("`\\u{{{digits}}}` is not a valid Unicode scalar value"),
                    self.span_from(esc_start),
                )
                .with_label("not a Unicode scalar value")
            })
    }

    fn reserved_symbol(
        &mut self,
        start: Pos,
        symbol: &str,
        planned: &str,
        help: Option<&str>,
    ) -> Diagnostic {
        for _ in 0..symbol.chars().count() {
            self.bump();
        }
        let mut d = Diagnostic::lex(
            "E0102",
            format!("`{symbol}` is a reserved symbol"),
            self.span_from(start),
        )
        .with_label("reserved for a later stage")
        .with_note(format!("`{symbol}` is {planned}"));
        if let Some(h) = help {
            d = d.with_help(h);
        }
        d
    }

    fn operator(&mut self, start: Pos, c: char) -> Result<(), Diagnostic> {
        use TokenKind::*;
        let next = self.peek_at(1);
        let (kind, len) = match c {
            '+' => (Plus, 1),
            '*' => (Star, 1),
            '/' => (Slash, 1),
            '%' => (Percent, 1),
            '^' => (Caret, 1),
            '~' => (Tilde, 1),
            ',' => (Comma, 1),
            ';' => (Semi, 1),
            '(' => (LParen, 1),
            ')' => (RParen, 1),
            '[' => (LBracket, 1),
            ']' => (RBracket, 1),
            '{' => (LBrace, 1),
            '}' => (RBrace, 1),
            '-' if next == Some('>') => (Arrow, 2),
            '-' => (Minus, 1),
            '=' if next == Some('=') => (EqEq, 2),
            '=' if next == Some('>') => {
                return Err(self.reserved_symbol(
                    start,
                    "=>",
                    "planned for `match` arms",
                    Some("did you mean `>=`?"),
                ))
            }
            '=' => (Assign, 1),
            '!' if next == Some('=') => (NotEq, 2),
            '!' => (Bang, 1),
            '<' if next == Some('=') => (Le, 2),
            '<' => (Lt, 1),
            '>' if next == Some('=') => (Ge, 2),
            '>' => (Gt, 1),
            '&' if next == Some('&') => (AndAnd, 2),
            '&' => {
                return Err(self.reserved_symbol(
                    start,
                    "&",
                    "reserved for a later stage",
                    Some("did you mean `&&` (logical and)?"),
                ))
            }
            '|' if next == Some('|') => (OrOr, 2),
            '|' if next == Some('>') => (Pipe, 2),
            '|' => {
                return Err(self.reserved_symbol(
                    start,
                    "|",
                    "planned for anonymous functions such as `|x| x + 1`",
                    Some("did you mean `||` (logical or) or `|>` (pipe)?"),
                ))
            }
            ':' if next == Some(':') => {
                return Err(self.reserved_symbol(start, "::", "planned for module paths", None))
            }
            ':' => (Colon, 1),
            '.' if next == Some('.') && self.peek_at(2) == Some('=') => {
                return Err(self.reserved_symbol(
                    start,
                    "..=",
                    "planned for inclusive ranges",
                    Some("for now write `a..(b + 1)` or `seq(a, b)`"),
                ))
            }
            '.' if next == Some('.') => (DotDot, 2),
            '.' => (Dot, 1),
            '?' => {
                return Err(self.reserved_symbol(start, "?", "planned for error propagation", None))
            }
            '@' | '$' | '`' => {
                let s = c.to_string();
                return Err(self.reserved_symbol(start, &s, "reserved for a later stage", None));
            }
            '\'' => {
                return Err(self.reserved_symbol(
                    start,
                    "'",
                    "reserved for a later stage",
                    Some("strings use double quotes: \"text\""),
                ))
            }
            other => {
                self.bump();
                let mut d = Diagnostic::lex(
                    "E0102",
                    format!("unexpected character `{}`", other.escape_debug()),
                    self.span_from(start),
                )
                .with_label("not valid here");
                if !other.is_ascii() {
                    d = d.with_help(
                        "names use ASCII letters, digits and `_`; other characters may appear in strings and comments",
                    );
                }
                return Err(d);
            }
        };
        for _ in 0..len {
            self.bump();
        }
        self.push(kind, start);
        Ok(())
    }
}

/// Applies the newline rules of section 3.2 to the raw token stream.
fn filter_newlines(raw: Vec<Token>) -> Vec<Token> {
    // For each position, the kind of the next token that is not a newline.
    let mut next_is_continuation = vec![false; raw.len()];
    let mut following = false;
    for i in (0..raw.len()).rev() {
        next_is_continuation[i] = following;
        if raw[i].kind != TokenKind::Newline {
            following = matches!(raw[i].kind, TokenKind::Pipe | TokenKind::Else);
        }
    }

    let mut out: Vec<Token> = Vec::with_capacity(raw.len());
    let mut stack: Vec<TokenKind> = Vec::new();
    for (i, tok) in raw.into_iter().enumerate() {
        match tok.kind {
            TokenKind::Newline => {
                let in_brace_or_top = stack.last().is_none_or(|k| *k == TokenKind::LBrace);
                let prev_ends = out.last().is_some_and(|p| p.kind.can_end_expr());
                if in_brace_or_top && prev_ends && !next_is_continuation[i] {
                    out.push(tok);
                }
                continue;
            }
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                stack.push(tok.kind.clone());
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                stack.pop();
            }
            _ => {}
        }
        out.push(tok);
    }
    out
}
