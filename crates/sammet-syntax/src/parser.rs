//! Recursive-descent parser for the grammar of section 4.1.
//!
//! Each precedence level of section 3.6 has its own function, from
//! [`Parser::parse_pipe`] (lowest) down to [`Parser::parse_primary`]. The
//! parser stops at the first error.

use std::rc::Rc;

use crate::ast::*;
use crate::diagnostic::Diagnostic;
use crate::lexer::lex;
use crate::source::{FileId, Span};
use crate::token::{Token, TokenKind};

type PResult<T> = Result<T, Diagnostic>;

/// Deepest expression nesting accepted, to keep the parser's own stack use
/// bounded.
const MAX_DEPTH: usize = 200;

/// Lexes and parses one source text.
pub fn parse_source(file: FileId, src: &str) -> PResult<Program> {
    let tokens = lex(file, src)?;
    parse_tokens(tokens)
}

/// Parses a token stream produced by [`lex`].
pub fn parse_tokens(tokens: Vec<Token>) -> PResult<Program> {
    let mut p = Parser {
        tokens,
        pos: 0,
        no_block: false,
        depth: 0,
    };
    let stmts = p.parse_stmts(false)?;
    Ok(Program { stmts })
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    /// True while parsing the condition of `if` or `while` or the iterable of
    /// `for`, where a `{` always starts the body (section 4.1 notes).
    no_block: bool,
    depth: usize,
}

fn same_kind(a: &TokenKind, b: &TokenKind) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) => true,
        ExprKind::Index { target, .. } => is_place(target),
        _ => false,
    }
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn nth_kind(&self, n: usize) -> &TokenKind {
        &self.tokens[(self.pos + n).min(self.tokens.len() - 1)].kind
    }

    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn at(&self, k: &TokenKind) -> bool {
        same_kind(self.kind(), k)
    }

    fn eat(&mut self, k: &TokenKind) -> Option<Token> {
        if self.at(k) {
            Some(self.bump())
        } else {
            None
        }
    }

    fn prev_span(&self) -> Span {
        self.tokens[self.pos.saturating_sub(1)].span
    }

    fn unexpected(&self, expected: &str) -> Diagnostic {
        let t = self.peek();
        Diagnostic::parse(
            "E0201",
            format!("expected {expected}, found {}", t.kind.describe()),
            t.span,
        )
        .with_label(format!("expected {expected}"))
        .with_incomplete(t.kind == TokenKind::Eof)
    }

    fn expect(&mut self, k: &TokenKind, expected: &str) -> PResult<Token> {
        if self.at(k) {
            Ok(self.bump())
        } else {
            Err(self.unexpected(expected))
        }
    }

    fn reserved_error(word: &str, span: Span) -> Diagnostic {
        let d = Diagnostic::parse(
            "E0208",
            format!("`{word}` is a reserved word and cannot be used as a name"),
            span,
        )
        .with_label("reserved for a later stage");
        if word == "_" {
            d.with_note("a lone `_` is planned as a placeholder and wildcard")
        } else {
            d.with_help("choose a different name")
        }
    }

    fn expect_ident(&mut self, what: &str) -> PResult<Ident> {
        let t = self.peek().clone();
        match t.kind {
            TokenKind::Ident(name) => {
                self.bump();
                Ok(Ident { name, span: t.span })
            }
            TokenKind::Reserved(word) => Err(Self::reserved_error(&word, t.span)),
            _ => Err(self.unexpected(what)),
        }
    }

    /// Expects the closing delimiter that matches `open`. A missing closer
    /// found at the end of the file or on a later line is reported as an
    /// unclosed delimiter (`E0202`), pointing at the opening one.
    fn expect_close(&mut self, close: &TokenKind, open: &Token, expected: &str) -> PResult<Token> {
        if self.at(close) {
            return Ok(self.bump());
        }
        let found = self.peek().clone();
        if found.kind == TokenKind::Eof || found.span.line > open.span.line {
            let sym = open.kind.symbol().unwrap_or("(");
            let close_sym = close.symbol().unwrap_or(")");
            let mut d = Diagnostic::parse("E0202", format!("unclosed `{sym}`"), open.span)
                .with_label(format!("`{sym}` opened here"));
            if found.kind == TokenKind::Eof {
                d = d
                    .with_note(format!("the file ended before the matching `{close_sym}`"))
                    .with_incomplete(true);
            } else {
                d = d.with_secondary(found.span, format!("expected `{close_sym}` before this"));
            }
            Err(d)
        } else {
            Err(self.unexpected(expected))
        }
    }

    fn enter(&mut self) -> PResult<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Diagnostic::parse(
                "E0201",
                "expression is nested too deeply",
                self.peek().span,
            )
            .with_label(format!("more than {MAX_DEPTH} levels of nesting"))
            .with_help("split the expression into several `let` bindings"));
        }
        Ok(())
    }

    // ----- statements -------------------------------------------------------

    fn parse_stmts(&mut self, in_block: bool) -> PResult<Vec<Stmt>> {
        let mut stmts = Vec::new();
        loop {
            while matches!(self.kind(), TokenKind::Newline | TokenKind::Semi) {
                self.bump();
            }
            match self.kind() {
                TokenKind::Eof => break,
                TokenKind::RBrace if in_block => break,
                TokenKind::RBrace => {
                    return Err(Diagnostic::parse(
                        "E0201",
                        "unexpected `}` with no matching `{`",
                        self.peek().span,
                    )
                    .with_label("unmatched `}`"));
                }
                _ => {}
            }
            stmts.push(self.parse_stmt()?);
            match self.kind() {
                TokenKind::Newline | TokenKind::Semi => continue,
                TokenKind::Eof => break,
                TokenKind::RBrace if in_block => break,
                _ => return Err(self.unexpected("a newline or `;` after the statement")),
            }
        }
        Ok(stmts)
    }

    fn at_stmt_end(&self) -> bool {
        matches!(
            self.kind(),
            TokenKind::Newline | TokenKind::Semi | TokenKind::RBrace | TokenKind::Eof
        )
    }

    fn parse_stmt(&mut self) -> PResult<Stmt> {
        let start = self.peek().span;
        let kind = match self.kind() {
            TokenKind::Let => StmtKind::Let(self.parse_let()?),
            TokenKind::Fn => StmtKind::Fn(Rc::new(self.parse_fn()?)),
            TokenKind::While => {
                self.bump();
                let cond = self.parse_cond()?;
                let body = self.parse_block("`while` loop body")?;
                StmtKind::While { cond, body }
            }
            TokenKind::For => {
                self.bump();
                let var = self.expect_ident("a loop variable name")?;
                self.expect(&TokenKind::In, "`in`")?;
                let iter = self.parse_cond()?;
                let body = self.parse_block("`for` loop body")?;
                StmtKind::For { var, iter, body }
            }
            TokenKind::Return => {
                self.bump();
                if self.at_stmt_end() {
                    StmtKind::Return(None)
                } else {
                    StmtKind::Return(Some(self.parse_expr()?))
                }
            }
            TokenKind::Break => {
                self.bump();
                StmtKind::Break
            }
            TokenKind::Continue => {
                self.bump();
                StmtKind::Continue
            }
            _ => {
                let e = self.parse_expr()?;
                if self.at(&TokenKind::Assign) {
                    if !is_place(&e) {
                        return Err(Diagnostic::parse(
                            "E0205",
                            "invalid assignment target",
                            e.span,
                        )
                        .with_label("cannot assign to this expression")
                        .with_help(
                            "only a `let mut` binding or an element such as `v[i]` can be assigned; use `==` to compare",
                        ));
                    }
                    self.bump();
                    let value = self.parse_expr()?;
                    StmtKind::Assign { target: e, value }
                } else {
                    StmtKind::Expr(e)
                }
            }
        };
        Ok(Stmt {
            kind,
            span: start.to(self.prev_span()),
        })
    }

    fn parse_let(&mut self) -> PResult<LetStmt> {
        self.bump(); // let
        let mutable = self.eat(&TokenKind::Mut).is_some();
        let name = self.expect_ident("a binding name")?;
        let ty = if self.eat(&TokenKind::Colon).is_some() {
            Some(self.parse_type()?)
        } else {
            None
        };
        if !self.at(&TokenKind::Assign) {
            let mut d = self.unexpected("`=`");
            if matches!(
                self.kind(),
                TokenKind::Newline | TokenKind::Semi | TokenKind::Eof
            ) {
                d = d.with_help(format!(
                    "every binding must be initialised, for example `let {} = 0`",
                    name.name
                ));
            }
            return Err(d);
        }
        self.bump();
        let value = self.parse_expr()?;
        Ok(LetStmt {
            mutable,
            name,
            ty,
            value,
        })
    }

    fn parse_fn(&mut self) -> PResult<FnDecl> {
        let start = self.bump().span; // fn
        let name = self.expect_ident("a function name")?;
        let open = self.expect(&TokenKind::LParen, "`(` and the parameter list")?;
        let mut params = Vec::new();
        loop {
            if self.at(&TokenKind::RParen) {
                break;
            }
            let pname = self.expect_ident("a parameter name")?;
            let ty = if self.eat(&TokenKind::Colon).is_some() {
                Some(self.parse_type()?)
            } else {
                None
            };
            params.push(Param { name: pname, ty });
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        self.expect_close(&TokenKind::RParen, &open, "`,` or `)`")?;
        let ret = if self.eat(&TokenKind::Arrow).is_some() {
            Some(self.parse_type()?)
        } else {
            None
        };
        let body = self.parse_block("function body")?;
        Ok(FnDecl {
            name,
            params,
            ret,
            span: start.to(body.span),
            body,
        })
    }

    fn parse_block(&mut self, what: &str) -> PResult<Block> {
        if !self.at(&TokenKind::LBrace) {
            let t = self.peek();
            let mut d = if t.kind == TokenKind::Newline {
                Diagnostic::parse(
                    "E0203",
                    format!("expected `{{` to start the {what} on the same line"),
                    t.span,
                )
                .with_label("the line ends here without `{`")
                .with_help("put the opening `{` at the end of the header line")
            } else {
                Diagnostic::parse(
                    "E0203",
                    format!(
                        "expected `{{` to start the {what}, found {}",
                        t.kind.describe()
                    ),
                    t.span,
                )
                .with_label("expected `{`")
            };
            if t.kind == TokenKind::Assign {
                d = d.with_help("use `==` to compare values");
            }
            return Err(d.with_incomplete(t.kind == TokenKind::Eof));
        }
        let open = self.bump();
        let saved = std::mem::replace(&mut self.no_block, false);
        let stmts = self.parse_stmts(true)?;
        let close = self.expect_close(&TokenKind::RBrace, &open, "`}`")?;
        self.no_block = saved;
        Ok(Block {
            stmts,
            span: open.span.to(close.span),
        })
    }

    // ----- expressions ------------------------------------------------------

    fn parse_cond(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.no_block, true);
        let r = self.parse_expr();
        self.no_block = saved;
        r
    }

    /// Parses an expression with block expressions allowed again (inside
    /// parentheses, brackets and argument lists).
    fn parse_free_expr(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.no_block, false);
        let r = self.parse_expr();
        self.no_block = saved;
        r
    }

    pub(crate) fn parse_expr(&mut self) -> PResult<Expr> {
        self.enter()?;
        let r = self.parse_pipe();
        self.depth -= 1;
        r
    }

    fn parse_pipe(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_formula()?;
        while self.at(&TokenKind::Pipe) {
            self.bump();
            let rhs = self.parse_formula()?;
            lhs = desugar_pipe(lhs, rhs)?;
        }
        Ok(lhs)
    }

    fn chained(&self, what: &str, help: &str) -> Diagnostic {
        let t = self.peek();
        Diagnostic::parse("E0204", format!("{what} cannot be chained"), t.span)
            .with_label("second operator in a chain")
            .with_help(help.to_string())
    }

    fn parse_formula(&mut self) -> PResult<Expr> {
        let e = if self.at(&TokenKind::Tilde) {
            let t = self.bump();
            let rhs = self.parse_or()?;
            Expr {
                span: t.span.to(rhs.span),
                kind: ExprKind::Formula {
                    lhs: None,
                    rhs: Box::new(rhs),
                },
            }
        } else {
            let lhs = self.parse_or()?;
            if !self.at(&TokenKind::Tilde) {
                return Ok(lhs);
            }
            self.bump();
            let rhs = self.parse_or()?;
            Expr {
                span: lhs.span.to(rhs.span),
                kind: ExprKind::Formula {
                    lhs: Some(Box::new(lhs)),
                    rhs: Box::new(rhs),
                },
            }
        };
        if self.at(&TokenKind::Tilde) {
            return Err(self.chained(
                "the formula operator `~`",
                "a formula has one `~`, as in `y ~ x1 + x2`",
            ));
        }
        Ok(e)
    }

    fn binary(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
        Expr {
            span: lhs.span.to(rhs.span),
            kind: ExprKind::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
        }
    }

    fn parse_or(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_and()?;
        while self.eat(&TokenKind::OrOr).is_some() {
            let rhs = self.parse_and()?;
            lhs = Self::binary(BinaryOp::Or, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_eq()?;
        while self.eat(&TokenKind::AndAnd).is_some() {
            let rhs = self.parse_eq()?;
            lhs = Self::binary(BinaryOp::And, lhs, rhs);
        }
        Ok(lhs)
    }

    fn eq_op(&self) -> Option<BinaryOp> {
        match self.kind() {
            TokenKind::EqEq => Some(BinaryOp::Eq),
            TokenKind::NotEq => Some(BinaryOp::Ne),
            _ => None,
        }
    }

    fn cmp_op(&self) -> Option<BinaryOp> {
        match self.kind() {
            TokenKind::Lt => Some(BinaryOp::Lt),
            TokenKind::Le => Some(BinaryOp::Le),
            TokenKind::Gt => Some(BinaryOp::Gt),
            TokenKind::Ge => Some(BinaryOp::Ge),
            _ => None,
        }
    }

    fn parse_eq(&mut self) -> PResult<Expr> {
        let lhs = self.parse_cmp()?;
        let Some(op) = self.eq_op() else {
            return Ok(lhs);
        };
        self.bump();
        let rhs = self.parse_cmp()?;
        if self.eq_op().is_some() {
            return Err(self.chained(
                "equality operators",
                "write `a == b && b == c` instead of `a == b == c`",
            ));
        }
        Ok(Self::binary(op, lhs, rhs))
    }

    fn parse_cmp(&mut self) -> PResult<Expr> {
        let lhs = self.parse_range()?;
        let Some(op) = self.cmp_op() else {
            return Ok(lhs);
        };
        self.bump();
        let rhs = self.parse_range()?;
        if self.cmp_op().is_some() {
            return Err(self.chained(
                "comparison operators",
                "write `a < b && b < c` instead of `a < b < c`",
            ));
        }
        Ok(Self::binary(op, lhs, rhs))
    }

    fn parse_range(&mut self) -> PResult<Expr> {
        let start = self.parse_add()?;
        if self.eat(&TokenKind::DotDot).is_none() {
            return Ok(start);
        }
        let end = self.parse_add()?;
        if self.at(&TokenKind::DotDot) {
            return Err(self.chained(
                "the range operator `..`",
                "a range has one `..`, as in `0..n`",
            ));
        }
        Ok(Expr {
            span: start.span.to(end.span),
            kind: ExprKind::Range {
                start: Box::new(start),
                end: Box::new(end),
            },
        })
    }

    fn parse_add(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.kind() {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_mul()?;
            lhs = Self::binary(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.kind() {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Rem,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_unary()?;
            lhs = Self::binary(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> PResult<Expr> {
        self.enter()?;
        let r = self.parse_unary_inner();
        self.depth -= 1;
        r
    }

    fn parse_unary_inner(&mut self) -> PResult<Expr> {
        let op = match self.kind() {
            TokenKind::Bang => UnaryOp::Not,
            TokenKind::Minus => UnaryOp::Neg,
            _ => return self.parse_power(),
        };
        let t = self.bump();
        let operand = self.parse_unary()?;
        Ok(Expr {
            span: t.span.to(operand.span),
            kind: ExprKind::Unary {
                op,
                operand: Box::new(operand),
            },
        })
    }

    /// `power_expr = postfix_expr [ "^" unary_expr ]`: power binds tighter
    /// than a prefix minus on its left and is right-associative.
    fn parse_power(&mut self) -> PResult<Expr> {
        let base = self.parse_postfix()?;
        if self.eat(&TokenKind::Caret).is_none() {
            return Ok(base);
        }
        let exp = self.parse_unary()?;
        Ok(Self::binary(BinaryOp::Pow, base, exp))
    }

    fn parse_postfix(&mut self) -> PResult<Expr> {
        let mut e = self.parse_primary()?;
        loop {
            match self.kind() {
                TokenKind::LParen => {
                    let open = self.bump();
                    let (args, close) = self.parse_args(&open)?;
                    e = Expr {
                        span: e.span.to(close),
                        kind: ExprKind::Call {
                            callee: Box::new(e),
                            args,
                        },
                    };
                }
                TokenKind::LBracket => {
                    let open = self.bump();
                    let index = self.parse_free_expr()?;
                    let close = self.expect_close(&TokenKind::RBracket, &open, "`]`")?;
                    e = Expr {
                        span: e.span.to(close.span),
                        kind: ExprKind::Index {
                            target: Box::new(e),
                            index: Box::new(index),
                        },
                    };
                }
                TokenKind::Dot => {
                    self.bump();
                    let name = self.expect_ident("a member name after `.`")?;
                    if self.at(&TokenKind::LParen) {
                        let open = self.bump();
                        let (args, close) = self.parse_args(&open)?;
                        e = Expr {
                            span: e.span.to(close),
                            kind: ExprKind::MethodCall {
                                target: Box::new(e),
                                method: name,
                                args,
                            },
                        };
                    } else {
                        e = Expr {
                            span: e.span.to(name.span),
                            kind: ExprKind::Member {
                                target: Box::new(e),
                                name,
                            },
                        };
                    }
                }
                _ => break,
            }
        }
        Ok(e)
    }

    /// Parses call arguments after the opening `(`; returns them and the span
    /// of the closing `)`.
    fn parse_args(&mut self, open: &Token) -> PResult<(Vec<Arg>, Span)> {
        let mut args = Vec::new();
        let mut first_named: Option<Span> = None;
        loop {
            if self.at(&TokenKind::RParen) {
                break;
            }
            let named = matches!(self.kind(), TokenKind::Ident(_))
                && *self.nth_kind(1) == TokenKind::Assign;
            if named {
                let name = self.expect_ident("an argument name")?;
                self.bump(); // =
                let value = self.parse_free_expr()?;
                first_named.get_or_insert(name.span);
                args.push(Arg {
                    name: Some(name),
                    value,
                });
            } else {
                let value = self.parse_free_expr()?;
                if let Some(named_span) = first_named {
                    return Err(Diagnostic::parse(
                        "E0207",
                        "positional argument after a named argument",
                        value.span,
                    )
                    .with_label("positional argument")
                    .with_secondary(named_span, "named argument given earlier")
                    .with_help("put all positional arguments before the named ones"));
                }
                args.push(Arg { name: None, value });
            }
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        let close = self.expect_close(&TokenKind::RParen, open, "`,` or `)`")?;
        Ok((args, close.span))
    }

    fn parse_primary(&mut self) -> PResult<Expr> {
        let t = self.peek().clone();
        let simple = |kind| Expr { kind, span: t.span };
        match t.kind {
            TokenKind::Int(n) => {
                self.bump();
                self.maybe_unit(simple(ExprKind::Int(n)))
            }
            TokenKind::Float(f) => {
                self.bump();
                self.maybe_unit(simple(ExprKind::Float(f)))
            }
            TokenKind::Str(s) => {
                self.bump();
                Ok(simple(ExprKind::Str(s)))
            }
            TokenKind::True => {
                self.bump();
                Ok(simple(ExprKind::Bool(true)))
            }
            TokenKind::False => {
                self.bump();
                Ok(simple(ExprKind::Bool(false)))
            }
            TokenKind::Na => {
                self.bump();
                Ok(simple(ExprKind::Na))
            }
            TokenKind::Ident(name) => {
                self.bump();
                Ok(simple(ExprKind::Ident(name)))
            }
            TokenKind::Reserved(word) => Err(Self::reserved_error(&word, t.span)),
            TokenKind::LParen => {
                let open = self.bump();
                if let Some(close) = self.eat(&TokenKind::RParen) {
                    return Ok(Expr {
                        kind: ExprKind::Unit,
                        span: open.span.to(close.span),
                    });
                }
                let inner = self.parse_free_expr()?;
                let close = self.expect_close(&TokenKind::RParen, &open, "`)`")?;
                Ok(Expr {
                    kind: inner.kind,
                    span: open.span.to(close.span),
                })
            }
            TokenKind::LBracket => {
                let open = self.bump();
                let mut items = Vec::new();
                loop {
                    if self.at(&TokenKind::RBracket) {
                        break;
                    }
                    items.push(self.parse_free_expr()?);
                    if self.eat(&TokenKind::Comma).is_none() {
                        break;
                    }
                }
                let close = self.expect_close(&TokenKind::RBracket, &open, "`,` or `]`")?;
                Ok(Expr {
                    kind: ExprKind::Vector(items),
                    span: open.span.to(close.span),
                })
            }
            TokenKind::If => self.parse_if(),
            TokenKind::LBrace if !self.no_block => {
                let block = self.parse_block("block")?;
                Ok(Expr {
                    span: block.span,
                    kind: ExprKind::Block(block),
                })
            }
            TokenKind::LBrace => Err(self.unexpected("an expression").with_help(
                "a `{` here starts the body; wrap a block in parentheses to use it as a value",
            )),
            _ => Err(self.unexpected("an expression")),
        }
    }

    fn parse_if(&mut self) -> PResult<Expr> {
        let t = self.bump(); // if
        let cond = self.parse_cond()?;
        let then_block = self.parse_block("`if` body")?;
        let else_branch = if self.eat(&TokenKind::Else).is_some() {
            if self.at(&TokenKind::If) {
                Some(Box::new(self.parse_if()?))
            } else {
                let b = self.parse_block("`else` body")?;
                Some(Box::new(Expr {
                    span: b.span,
                    kind: ExprKind::Block(b),
                }))
            }
        } else {
            None
        };
        Ok(Expr {
            span: t.span.to(self.prev_span()),
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_block,
                else_branch,
            },
        })
    }

    /// A `[` on the same line directly after a number starts a unit suffix.
    fn maybe_unit(&mut self, value: Expr) -> PResult<Expr> {
        if !(self.at(&TokenKind::LBracket) && self.peek().span.line == value.span.end_line) {
            return Ok(value);
        }
        let open = self.bump();
        let unit = self.parse_unit_expr()?;
        let close = self.expect_close(&TokenKind::RBracket, &open, "`]` after the unit")?;
        Ok(Expr {
            span: value.span.to(close.span),
            kind: ExprKind::UnitLiteral {
                value: Box::new(value),
                unit,
            },
        })
    }

    // ----- units ------------------------------------------------------------

    fn parse_unit_expr(&mut self) -> PResult<UnitExpr> {
        let mut lhs = self.parse_unit_term()?;
        loop {
            let is_mul = match self.kind() {
                TokenKind::Star => true,
                TokenKind::Slash => false,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_unit_term()?;
            let span = lhs.span.to(rhs.span);
            let kind = if is_mul {
                UnitKind::Mul(Box::new(lhs), Box::new(rhs))
            } else {
                UnitKind::Div(Box::new(lhs), Box::new(rhs))
            };
            lhs = UnitExpr { kind, span };
        }
        Ok(lhs)
    }

    fn parse_unit_term(&mut self) -> PResult<UnitExpr> {
        let atom = self.parse_unit_atom()?;
        if self.eat(&TokenKind::Caret).is_none() {
            return Ok(atom);
        }
        let negative = self.eat(&TokenKind::Minus).is_some();
        let t = self.peek().clone();
        match t.kind {
            TokenKind::Int(n) => {
                self.bump();
                Ok(UnitExpr {
                    span: atom.span.to(t.span),
                    kind: UnitKind::Pow(Box::new(atom), if negative { -n } else { n }),
                })
            }
            _ => Err(self.unexpected("an integer power")),
        }
    }

    fn parse_unit_atom(&mut self) -> PResult<UnitExpr> {
        let t = self.peek().clone();
        match t.kind {
            TokenKind::Ident(name) => {
                self.bump();
                Ok(UnitExpr {
                    kind: UnitKind::Name(name),
                    span: t.span,
                })
            }
            TokenKind::Int(1) => {
                self.bump();
                Ok(UnitExpr {
                    kind: UnitKind::One,
                    span: t.span,
                })
            }
            TokenKind::LParen => {
                let open = self.bump();
                let inner = self.parse_unit_expr()?;
                let close = self.expect_close(&TokenKind::RParen, &open, "`)`")?;
                Ok(UnitExpr {
                    kind: inner.kind,
                    span: open.span.to(close.span),
                })
            }
            _ => Err(self.unexpected("a unit name, `1` or `(`")),
        }
    }

    // ----- types ------------------------------------------------------------

    fn parse_type(&mut self) -> PResult<TypeExpr> {
        let name = self.expect_ident("a type name")?;
        let mut span = name.span;
        let kind = if name.name == "Fn" && self.at(&TokenKind::LParen) {
            let open = self.bump();
            let mut params = Vec::new();
            loop {
                if self.at(&TokenKind::RParen) {
                    break;
                }
                params.push(self.parse_type()?);
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
            }
            self.expect_close(&TokenKind::RParen, &open, "`,` or `)`")?;
            self.expect(&TokenKind::Arrow, "`->` and a return type")?;
            let ret = self.parse_type()?;
            span = span.to(ret.span);
            TypeKind::Fn {
                params,
                ret: Box::new(ret),
            }
        } else if self.eat(&TokenKind::Lt).is_some() {
            let arg = self.parse_type()?;
            let gt = self.expect(&TokenKind::Gt, "`>`")?;
            span = span.to(gt.span);
            TypeKind::Generic {
                name,
                arg: Box::new(arg),
            }
        } else {
            TypeKind::Named(name)
        };
        let unit = if self.at(&TokenKind::LBracket) && self.peek().span.line == span.end_line {
            let open = self.bump();
            let u = self.parse_unit_expr()?;
            let close = self.expect_close(&TokenKind::RBracket, &open, "`]` after the unit")?;
            span = span.to(close.span);
            Some(u)
        } else {
            None
        };
        Ok(TypeExpr { kind, unit, span })
    }
}

/// Rewrites `lhs |> rhs` into a call with `lhs` as the first argument
/// (section 4.7).
fn desugar_pipe(lhs: Expr, rhs: Expr) -> PResult<Expr> {
    let span = lhs.span.to(rhs.span);
    let rhs_span = rhs.span;
    let first = Arg {
        name: None,
        value: lhs,
    };
    match rhs.kind {
        ExprKind::Ident(_) => Ok(Expr {
            span,
            kind: ExprKind::Call {
                callee: Box::new(rhs),
                args: vec![first],
            },
        }),
        ExprKind::Call { callee, mut args } if matches!(callee.kind, ExprKind::Ident(_)) => {
            args.insert(0, first);
            Ok(Expr {
                span,
                kind: ExprKind::Call { callee, args },
            })
        }
        _ => Err(Diagnostic::parse("E0206", "invalid pipe target", rhs_span)
            .with_label("expected a function name or a call such as `f(x)`")
            .with_help(
                "the right side of `|>` must be a function name or a call whose callee is a name",
            )),
    }
}
