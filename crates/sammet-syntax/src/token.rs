//! Tokens produced by the lexer.

use crate::source::Span;

/// The kind of a token, with its value for literals and names.
#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    // Literals and names
    Int(i64),
    Float(f64),
    Str(String),
    Ident(String),
    /// A word reserved for a later stage, such as `match`, or a lone `_`.
    Reserved(String),

    // Keywords
    Let,
    Mut,
    Fn,
    If,
    Else,
    For,
    In,
    While,
    Return,
    Break,
    Continue,
    True,
    False,
    Na,

    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Pipe,
    Tilde,
    DotDot,
    Assign,
    Arrow,

    // Delimiters and punctuation
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Semi,
    Colon,
    Dot,

    /// A statement-ending line break (section 3.2).
    Newline,
    Eof,
}

/// Stage 1 keywords.
pub const KEYWORDS: &[&str] = &[
    "let", "mut", "fn", "if", "else", "for", "in", "while", "return", "break", "continue", "true",
    "false", "na",
];

/// Words reserved for later stages.
pub const RESERVED_WORDS: &[&str] = &[
    "match", "use", "mod", "struct", "enum", "type", "as", "const", "pub", "impl", "trait",
    "where", "loop",
];

impl TokenKind {
    /// The keyword or reserved word for an identifier-like word, if any.
    pub fn from_word(word: &str) -> TokenKind {
        match word {
            "let" => TokenKind::Let,
            "mut" => TokenKind::Mut,
            "fn" => TokenKind::Fn,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "while" => TokenKind::While,
            "return" => TokenKind::Return,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "na" => TokenKind::Na,
            "_" => TokenKind::Reserved(word.to_string()),
            w if RESERVED_WORDS.contains(&w) => TokenKind::Reserved(word.to_string()),
            _ => TokenKind::Ident(word.to_string()),
        }
    }

    /// True if a line break after this token may end a statement
    /// (condition 2 of section 3.2).
    pub fn can_end_expr(&self) -> bool {
        matches!(
            self,
            TokenKind::Int(_)
                | TokenKind::Float(_)
                | TokenKind::Str(_)
                | TokenKind::Ident(_)
                | TokenKind::True
                | TokenKind::False
                | TokenKind::Na
                | TokenKind::RParen
                | TokenKind::RBracket
                | TokenKind::RBrace
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::Return
        )
    }

    /// The source text of a fixed token, such as `|>` or `while`.
    pub fn symbol(&self) -> Option<&'static str> {
        use TokenKind::*;
        Some(match self {
            Let => "let",
            Mut => "mut",
            Fn => "fn",
            If => "if",
            Else => "else",
            For => "for",
            In => "in",
            While => "while",
            Return => "return",
            Break => "break",
            Continue => "continue",
            True => "true",
            False => "false",
            Na => "na",
            Plus => "+",
            Minus => "-",
            Star => "*",
            Slash => "/",
            Percent => "%",
            Caret => "^",
            EqEq => "==",
            NotEq => "!=",
            Lt => "<",
            Le => "<=",
            Gt => ">",
            Ge => ">=",
            AndAnd => "&&",
            OrOr => "||",
            Bang => "!",
            Pipe => "|>",
            Tilde => "~",
            DotDot => "..",
            Assign => "=",
            Arrow => "->",
            LParen => "(",
            RParen => ")",
            LBracket => "[",
            RBracket => "]",
            LBrace => "{",
            RBrace => "}",
            Comma => ",",
            Semi => ";",
            Colon => ":",
            Dot => ".",
            _ => return None,
        })
    }

    /// A short description for error messages, such as ``identifier `x` ``.
    pub fn describe(&self) -> String {
        match self {
            TokenKind::Int(n) => format!("integer `{n}`"),
            TokenKind::Float(f) => format!("number `{f:?}`"),
            TokenKind::Str(_) => "a string".to_string(),
            TokenKind::Ident(name) => format!("identifier `{name}`"),
            TokenKind::Reserved(word) => format!("reserved word `{word}`"),
            TokenKind::Newline => "end of line".to_string(),
            TokenKind::Eof => "end of file".to_string(),
            k if crate::token::is_keyword(k) => {
                format!("keyword `{}`", k.symbol().unwrap_or("?"))
            }
            k => format!("`{}`", k.symbol().unwrap_or("?")),
        }
    }
}

fn is_keyword(kind: &TokenKind) -> bool {
    kind.symbol().is_some_and(|s| KEYWORDS.contains(&s))
}

/// A token and where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}
