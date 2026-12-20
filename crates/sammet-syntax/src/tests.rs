//! Unit tests for the lexer, parser and diagnostic renderer.

use crate::ast::{ExprKind, StmtKind};
use crate::token::TokenKind;
use crate::*;

fn kinds(src: &str) -> Vec<TokenKind> {
    lex(0, src)
        .unwrap_or_else(|d| panic!("lex failed: {d}"))
        .into_iter()
        .map(|t| t.kind)
        .collect()
}

fn lex_err(src: &str) -> Diagnostic {
    match lex(0, src) {
        Ok(t) => panic!("expected a lex error, got {t:?}"),
        Err(d) => d,
    }
}

fn parse(src: &str) -> ast::Program {
    parse_source(0, src).unwrap_or_else(|d| panic!("parse failed: {d}"))
}

fn parse_err(src: &str) -> Diagnostic {
    match parse_source(0, src) {
        Ok(p) => panic!("expected a parse error, got {p:?}"),
        Err(d) => d,
    }
}

/// The s-expression of the single expression statement in `src`.
fn sx(src: &str) -> String {
    let p = parse(src);
    assert_eq!(p.stmts.len(), 1, "expected one statement in {src:?}");
    p.stmts[0].to_sexpr()
}

use TokenKind as K;

// ----- lexer ------------------------------------------------------------------

#[test]
fn lexes_integers_floats_and_underscores() {
    assert_eq!(
        kinds("1 1_000_000 007 3.0 0.5 1.5e-3 6.022e23 1e10 2E+2"),
        vec![
            K::Int(1),
            K::Int(1_000_000),
            K::Int(7),
            K::Float(3.0),
            K::Float(0.5),
            K::Float(1.5e-3),
            K::Float(6.022e23),
            K::Float(1e10),
            K::Float(200.0),
            K::Eof
        ]
    );
}

#[test]
fn range_after_integer_is_not_a_float() {
    assert_eq!(
        kinds("1..10"),
        vec![K::Int(1), K::DotDot, K::Int(10), K::Eof]
    );
}

#[test]
fn malformed_numbers_are_errors() {
    for src in ["1e", "1.5e+", "5.", "1_", "0x1F", "2.5_"] {
        let d = lex_err(src);
        assert_eq!(d.code, "E0106", "{src}: {d}");
        assert_eq!(d.category, Category::LexError);
    }
}

#[test]
fn integer_out_of_range_is_e0105() {
    assert_eq!(kinds("9223372036854775807")[0], K::Int(i64::MAX));
    let d = lex_err("let x = 9223372036854775808");
    assert_eq!(d.code, "E0105");
    assert_eq!((d.span.line, d.span.col), (1, 9));
}

#[test]
fn lexes_strings_with_escapes() {
    assert_eq!(
        kinds(r#""a\nb\t\"q\" \\ \0 \u{1F600} # not a comment""#),
        vec![
            K::Str("a\nb\t\"q\" \\ \0 \u{1F600} # not a comment".to_string()),
            K::Eof
        ]
    );
    assert_eq!(
        kinds("\"kia ora, ā\""),
        vec![K::Str("kia ora, ā".into()), K::Eof]
    );
}

#[test]
fn string_errors() {
    let d = lex_err("let s = \"abc\nprint(s)");
    assert_eq!(d.code, "E0103");
    assert_eq!((d.span.line, d.span.col), (1, 9));
    let d = lex_err(r#""bad \q escape""#);
    assert_eq!(d.code, "E0104");
    assert_eq!(d.span.col, 6);
    assert_eq!(lex_err(r#""\u{110000}""#).code, "E0104");
    assert_eq!(lex_err(r#""\u{}""#).code, "E0104");
}

#[test]
fn keywords_identifiers_and_reserved_words() {
    assert_eq!(
        kinds("let mut fn if else for in while return break continue true false na x _y Int"),
        vec![
            K::Let,
            K::Mut,
            K::Fn,
            K::If,
            K::Else,
            K::For,
            K::In,
            K::While,
            K::Return,
            K::Break,
            K::Continue,
            K::True,
            K::False,
            K::Na,
            K::Ident("x".into()),
            K::Ident("_y".into()),
            K::Ident("Int".into()),
            K::Eof
        ]
    );
    assert_eq!(kinds("match")[0], K::Reserved("match".into()));
    assert_eq!(kinds("_")[0], K::Reserved("_".into()));
}

#[test]
fn lexes_all_operators_with_longest_match() {
    assert_eq!(
        kinds("+ - * / % ^ == != < <= > >= && || ! |> ~ .. = -> : , ; . ( ) [ ] { }"),
        vec![
            K::Plus,
            K::Minus,
            K::Star,
            K::Slash,
            K::Percent,
            K::Caret,
            K::EqEq,
            K::NotEq,
            K::Lt,
            K::Le,
            K::Gt,
            K::Ge,
            K::AndAnd,
            K::OrOr,
            K::Bang,
            K::Pipe,
            K::Tilde,
            K::DotDot,
            K::Assign,
            K::Arrow,
            K::Colon,
            K::Comma,
            K::Semi,
            K::Dot,
            K::LParen,
            K::RParen,
            K::LBracket,
            K::RBracket,
            K::LBrace,
            K::RBrace,
            K::Eof
        ]
    );
}

#[test]
fn reserved_symbols_are_e0102() {
    for src in [
        "a | b", "a => b", "a::b", "0..=5", "x?", "a & b", "@", "$", "'a'", "`",
    ] {
        let d = lex_err(src);
        assert_eq!(d.code, "E0102", "{src}");
        assert!(d.message.contains("reserved"), "{src}: {}", d.message);
    }
    let d = lex_err("let é = 1");
    assert_eq!(d.code, "E0102");
    assert!(!d.help().is_empty());
}

#[test]
fn comments_and_shebang_are_skipped() {
    assert_eq!(
        kinds("#!/usr/bin/env sammet\n# comment\nx # trailing\n"),
        vec![K::Ident("x".into()), K::Newline, K::Eof]
    );
}

#[test]
fn crlf_is_one_newline_and_lone_cr_is_an_error() {
    assert_eq!(
        kinds("a\r\nb\r\n"),
        vec![
            K::Ident("a".into()),
            K::Newline,
            K::Ident("b".into()),
            K::Newline,
            K::Eof
        ]
    );
    let toks = lex(0, "a\r\nb").unwrap();
    assert_eq!((toks[2].span.line, toks[2].span.col), (2, 1));
    let d = lex_err("a\rb");
    assert_eq!(d.code, "E0102");
}

#[test]
fn newline_rules_follow_section_3_2() {
    // Line ends with an operator: continues.
    assert_eq!(kinds("1 +\n2"), vec![K::Int(1), K::Plus, K::Int(2), K::Eof]);
    // Next line starts with |>: continues.
    assert_eq!(
        kinds("x\n  |> f()"),
        vec![
            K::Ident("x".into()),
            K::Pipe,
            K::Ident("f".into()),
            K::LParen,
            K::RParen,
            K::Eof
        ]
    );
    // Next line starts with else: continues.
    let k = kinds("if a {\n1\n}\nelse {\n2\n}");
    assert!(!k
        .windows(2)
        .any(|w| w[0] == K::RBrace && w[1] == K::Newline));
    // Inside brackets and parentheses newlines are ignored.
    assert!(!kinds("[1,\n2]").contains(&K::Newline));
    assert!(!kinds("f(1,\n2)").contains(&K::Newline));
    // Inside a brace inside parentheses, newlines count again.
    assert!(kinds("f({\na\nb\n})").contains(&K::Newline));
    // Blank lines and comments collapse into one newline.
    assert_eq!(
        kinds("a\n\n# c\n\nb"),
        vec![
            K::Ident("a".into()),
            K::Newline,
            K::Ident("b".into()),
            K::Eof
        ]
    );
}

#[test]
fn token_positions_are_one_based_and_count_characters() {
    let toks = lex(0, "let ā = \"ü\"\n\tx").unwrap_err();
    // `ā` is not ASCII, so this is a lex error at column 5.
    assert_eq!((toks.span.line, toks.span.col), (1, 5));
    let toks = lex(0, "\"ü\" + x\n\ty").unwrap();
    assert_eq!((toks[0].span.line, toks[0].span.col), (1, 1));
    assert_eq!((toks[0].span.end_col), 4);
    assert_eq!((toks[1].span.col), 5);
    assert_eq!((toks[2].span.col), 7);
    let y = toks
        .iter()
        .find(|t| t.kind == K::Ident("y".into()))
        .unwrap();
    assert_eq!((y.span.line, y.span.col), (2, 2));
}

#[test]
fn invalid_utf8_is_e0101() {
    let mut map = SourceMap::new();
    let d = load_source(&mut map, "bad.smt", b"let x = 1\nlet y = \xff\n").unwrap_err();
    assert_eq!(d.code, "E0101");
    assert_eq!((d.span.line, d.span.col), (2, 9));
    let id = load_source(&mut map, "bom.smt", b"\xEF\xBB\xBFx").unwrap();
    assert_eq!(map.get(id).unwrap().text(), "x");
}

// ----- parser: precedence -------------------------------------------------------

#[test]
fn power_binds_tighter_than_prefix_minus() {
    assert_eq!(sx("-2^2"), "(- (^ 2 2))");
    assert_eq!(sx("2^-1"), "(^ 2 (- 1))");
    assert_eq!(sx("2^3^2"), "(^ 2 (^ 3 2))");
    assert_eq!(sx("-x * y"), "(* (- x) y)");
    assert_eq!(sx("!a && b"), "(&& (! a) b)");
}

#[test]
fn arithmetic_precedence_and_associativity() {
    assert_eq!(sx("1 + 2 * 3"), "(+ 1 (* 2 3))");
    assert_eq!(sx("1 - 2 - 3"), "(- (- 1 2) 3)");
    assert_eq!(sx("8 / 4 / 2"), "(/ (/ 8 4) 2)");
    assert_eq!(sx("a % b * c"), "(* (% a b) c)");
    assert_eq!(sx("(1 + 2) * 3"), "(* (+ 1 2) 3)");
}

#[test]
fn range_comparison_and_logic_levels() {
    assert_eq!(sx("0..n + 1"), "(.. 0 (+ n 1))");
    assert_eq!(sx("a < b && c >= d || e"), "(|| (&& (< a b) (>= c d)) e)");
    assert_eq!(sx("a + 1 == b * 2"), "(== (+ a 1) (* b 2))");
    assert_eq!(sx("a < b == c"), "(== (< a b) c)");
    assert_eq!(sx("x != na"), "(!= x na)");
}

#[test]
fn chained_comparisons_are_e0204() {
    for src in [
        "a < b < c",
        "a == b == c",
        "a != b == c",
        "1..2..3",
        "a ~ b ~ c",
    ] {
        let d = parse_err(src);
        assert_eq!(d.code, "E0204", "{src}");
        assert_eq!(d.category, Category::ParseError);
    }
}

#[test]
fn pipe_is_desugared_into_calls() {
    assert_eq!(sx("a |> f()"), "(call f a)");
    assert_eq!(sx("a |> f"), "(call f a)");
    assert_eq!(sx("a |> f(b, c)"), "(call f a b c)");
    assert_eq!(sx("a |> f(b, n = 2)"), "(call f a b n=2)");
    assert_eq!(sx("a |> f(b) |> g()"), "(call g (call f a b))");
    assert_eq!(sx("a + b |> f()"), "(call f (+ a b))");
    assert_eq!(
        sx("heights |> max(na_rm = true) |> print()"),
        "(call print (call max heights na_rm=true))"
    );
}

#[test]
fn invalid_pipe_targets_are_e0206() {
    for src in ["a |> 3", "a |> v[0]", "a |> x.f()", "a |> (1 + 2)"] {
        assert_eq!(parse_err(src).code, "E0206", "{src}");
    }
}

#[test]
fn postfix_calls_indexing_and_members() {
    assert_eq!(sx("w[1][0]"), "(index (index w 1) 0)");
    assert_eq!(sx("f(x)[0]"), "(index (call f x) 0)");
    assert_eq!(sx("v.push(x)"), "(method v push x)");
    assert_eq!(sx("fit.coefficients"), "(. fit coefficients)");
    assert_eq!(sx("-v[0]^2"), "(- (^ (index v 0) 2))");
    assert_eq!(
        sx("round(3.14159, digits = 2)"),
        "(call round 3.14159 digits=2)"
    );
}

#[test]
fn vectors_blocks_and_if_expressions() {
    assert_eq!(sx("[1, 2, 3,]"), "[1 2 3]");
    assert_eq!(sx("[]"), "[]");
    assert_eq!(sx("[[1.0, 2.0], [3.0]]"), "[[1.0 2.0] [3.0]]");
    assert_eq!(sx("()"), "()");
    assert_eq!(
        sx("if x > 0 { 1 } else if x < 0 { -1 } else { 0 }"),
        "(if (> x 0) { 1 } (if (< x 0) { (- 1) } { 0 }))"
    );
    assert_eq!(sx("{ let a = 2; a * 3 }"), "{ (let a 2); (* a 3) }");
}

#[test]
fn statements_parse() {
    let p = parse(
        "let x = 3.5\nlet n: Int = 100\nlet mut total = 0\ntotal = total + 1\nv[0] = 10\nm[i][j] = 1",
    );
    let s: Vec<String> = p.stmts.iter().map(|s| s.to_sexpr()).collect();
    assert_eq!(
        s,
        vec![
            "(let x 3.5)",
            "(let n:T 100)",
            "(let mut total 0)",
            "(= total (+ total 1))",
            "(= (index v 0) 10)",
            "(= (index (index m i) j) 1)"
        ]
    );
}

#[test]
fn semicolons_and_newlines_are_equivalent() {
    let a = parse("let a = 1; let b = 2; a + b");
    let b = parse("let a = 1\nlet b = 2\na + b");
    let sa: Vec<String> = a.stmts.iter().map(|s| s.to_sexpr()).collect();
    let sb: Vec<String> = b.stmts.iter().map(|s| s.to_sexpr()).collect();
    assert_eq!(sa, sb);
}

#[test]
fn functions_loops_and_control_flow() {
    let p = parse(
        "fn sign(x: Float) -> Int {\n    if x < 0.0 { return -1 }\n    0\n}\nfn greet(name) { print(name) }\nwhile i < 10 { i = i + 1 }\nfor x in 0..5 { if x == 2 { continue }; break }\n",
    );
    let s: Vec<String> = p.stmts.iter().map(|s| s.to_sexpr()).collect();
    assert_eq!(
        s,
        vec![
            "(fn sign (x))",
            "(fn greet (name))",
            "(while (< i 10))",
            "(for x (.. 0 5))"
        ]
    );
    let StmtKind::Fn(f) = &p.stmts[0].kind else {
        panic!()
    };
    assert!(f.ret.is_some());
    assert_eq!(f.body.stmts.len(), 2);
}

#[test]
fn types_parse_including_generics_fn_and_units() {
    let p =
        parse("fn f(a: Vec<Vec<f64>>, g: Fn(Int, Float) -> Bool, t: f64[s]) -> Float[m/s^2] { a }");
    let StmtKind::Fn(f) = &p.stmts[0].kind else {
        panic!()
    };
    assert_eq!(f.params.len(), 3);
    assert!(f.params[2].ty.as_ref().unwrap().unit.is_some());
    assert_eq!(
        f.ret.as_ref().unwrap().unit.as_ref().unwrap().to_source(),
        "(m/s^2)"
    );
}

#[test]
fn formulas_and_unit_literals_are_parsed() {
    assert_eq!(sx("y ~ x1 + x2"), "(~ y (+ x1 x2))");
    assert_eq!(sx("~ x1 + x2"), "(~ (+ x1 x2))");
    assert_eq!(
        sx("deflection ~ a * load^b"),
        "(~ deflection (* a (^ load b)))"
    );
    assert_eq!(sx("9.81 [m/s^2]"), "(unit 9.81 (m/s^2))");
    assert_eq!(sx("0.1 [1/m]"), "(unit 0.1 (1/m))");
    assert_eq!(sx("3.2 [kg*m/s^2]"), "(unit 3.2 ((kg*m)/s^2))");
    assert_eq!(sx("1 [m^-1]"), "(unit 1 m^-1)");
    assert_eq!(sx("x * 1.0 [m]"), "(* x (unit 1.0 m))");
    // A `[` on a later line inside brackets is not a unit suffix.
    assert_eq!(sx("[1,\n[2]]"), "[1 [2]]");
}

#[test]
fn line_ending_rules_in_the_parser() {
    let p = parse("let total = 1 +\n    2\nlet s = v\n    |> f()\n    |> g(3)\n");
    assert_eq!(p.stmts[0].to_sexpr(), "(let total (+ 1 2))");
    assert_eq!(p.stmts[1].to_sexpr(), "(let s (call g (call f v) 3))");
    let p = parse("if x > 0 {\n    print(1)\n}\nelse {\n    print(2)\n}\n");
    assert_eq!(p.stmts.len(), 1);
}

// ----- parser: errors -------------------------------------------------------------

#[test]
fn brace_on_next_line_is_e0203() {
    let d = parse_err("fn f(x: Int) -> Int\n{\n    x + 1\n}");
    assert_eq!(d.code, "E0203");
    assert_eq!(d.span.line, 1);
    assert_eq!(parse_err("while x < 3\n{ }").code, "E0203");
    assert_eq!(parse_err("if x = 1 { }").code, "E0203");
}

#[test]
fn unclosed_delimiter_points_at_the_opener() {
    let d = parse_err("let x = 1\nlet y = (1 + 2\nprint(y)");
    assert_eq!(d.code, "E0202");
    assert_eq!((d.span.line, d.span.col), (2, 9));
    assert_eq!(d.secondary()[0].0.line, 3);
    let d = parse_err("fn f() {\n  1\n");
    assert_eq!(d.code, "E0202");
    assert!(d.incomplete);
}

#[test]
fn unexpected_tokens_are_e0201() {
    let d = parse_err("let x = 1 2");
    assert_eq!(d.code, "E0201");
    assert_eq!((d.span.line, d.span.col), (1, 11));
    let d = parse_err("let = 3");
    assert_eq!(d.code, "E0201");
    let d = parse_err("let x =");
    assert_eq!(d.code, "E0201");
    assert!(d.incomplete);
    let d = parse_err("let x");
    assert!(d.help()[0].contains("initialised"));
    assert_eq!(parse_err("}").code, "E0201");
    assert_eq!(parse_err("let a = (b = 1)").code, "E0201");
}

#[test]
fn invalid_assignment_targets_are_e0205() {
    for src in ["1 = 2", "f(x) = 3", "a + b = c", "x.y = 1"] {
        assert_eq!(parse_err(src).code, "E0205", "{src}");
    }
}

#[test]
fn positional_after_named_is_e0207() {
    let d = parse_err("f(a = 1, 2)");
    assert_eq!(d.code, "E0207");
    assert_eq!(d.span.col, 10);
}

#[test]
fn reserved_words_as_names_are_e0208() {
    for src in [
        "let match = 1",
        "fn loop() { }",
        "let _ = 3",
        "x + type",
        "fn f(as) {}",
    ] {
        let d = parse_err(src);
        assert_eq!(d.code, "E0208", "{src}");
    }
}

#[test]
fn block_cannot_start_a_condition() {
    let d = parse_err("if { true } { 1 }");
    assert_eq!(d.code, "E0201");
    // Parentheses make it explicit.
    parse("if ({ true }) { 1 }");
}

#[test]
fn deep_nesting_is_reported_not_crashed() {
    let src = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let src = format!("{}1{}", "(".repeat(500), ")".repeat(500));
            parse_source(0, &src).unwrap_err()
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(src.code, "E0201");
    assert!(src.message.contains("nested too deeply"));
}

#[test]
fn spans_of_expressions_cover_their_source() {
    let p = parse("let last = path[i]");
    let StmtKind::Let(l) = &p.stmts[0].kind else {
        panic!()
    };
    assert!(matches!(l.value.kind, ExprKind::Index { .. }));
    assert_eq!((l.value.span.col, l.value.span.end_col), (12, 19));
}

// ----- diagnostics -----------------------------------------------------------------

#[test]
fn renders_the_section_7_2_format() {
    let mut map = SourceMap::new();
    let id = map.add(
        "examples/sum.smt",
        "let xs = [1, 2]\nlet total = 0\nfor x in xs {\n    total = total + x\n}\n",
    );
    let span = Span {
        file: id,
        start: 0,
        end: 0,
        line: 4,
        col: 5,
        end_line: 4,
        end_col: 10,
    };
    let d = Diagnostic::check("E0302", "cannot assign to immutable binding `total`", span)
        .with_label("`total` was not declared with `mut`")
        .with_help("declare it as mutable: `let mut total = 0` (line 2)");
    let expected = "\
error[E0302] CheckError: cannot assign to immutable binding `total`
  --> examples/sum.smt:4:5
   |
 4 |     total = total + x
   |     ^^^^^ `total` was not declared with `mut`
   |
help: declare it as mutable: `let mut total = 0` (line 2)
";
    assert_eq!(d.render(&map), expected);
}

#[test]
fn renders_secondary_marks_traces_and_wide_gutters() {
    let mut map = SourceMap::new();
    let text: String = (1..=12).map(|i| format!("line{i}\n")).collect();
    let id = map.add("sim.smt", text);
    let at = |line, col, end_col| Span {
        file: id,
        start: 0,
        end: 0,
        line,
        col,
        end_line: line,
        end_col,
    };
    let mut d = Diagnostic::runtime("E0401", "index 5 is out of bounds", at(12, 1, 6))
        .with_label("valid indices are 0 to 4")
        .with_secondary(at(9, 2, 3), "related")
        .with_help("indexing starts at 0");
    d.push_trace(TraceEntry {
        function: "simulate".into(),
        span: at(10, 3, 4),
    });
    let r = d.render(&map);
    assert!(r.contains(" 9 | line9\n   |  - related\n"), "{r}");
    assert!(
        r.contains("12 | line12\n   | ^^^^^ valid indices are 0 to 4\n"),
        "{r}"
    );
    assert!(
        r.contains("note: called from `simulate` at sim.smt:10:3\n"),
        "{r}"
    );
    assert!(r.ends_with("help: indexing starts at 0\n"), "{r}");
}

#[test]
fn renders_tabs_and_unicode_in_the_caret_line() {
    let mut map = SourceMap::new();
    let id = map.add("t.smt", "\tlet ü = 1\n");
    let span = Span {
        file: id,
        start: 0,
        end: 0,
        line: 1,
        col: 6,
        end_line: 1,
        end_col: 7,
    };
    let d = Diagnostic::lex("E0102", "unexpected character `ü`", span);
    let r = d.render(&map);
    assert!(r.contains(" 1 | \tlet ü = 1\n   | \t    ^\n"), "{r}");
}

#[test]
fn lex_and_parse_errors_render_with_locations() {
    let mut map = SourceMap::new();
    let src = "let y = (1 + 2\nprint(y)\n";
    let id = map.add("fit.smt", src);
    let d = parse_source(id, src).unwrap_err();
    let r = d.render(&map);
    assert!(
        r.starts_with("error[E0202] ParseError: unclosed `(`\n  --> fit.smt:1:9\n"),
        "{r}"
    );
    assert!(
        r.contains(" 2 | print(y)\n   | ----- expected `)` before this"),
        "{r}"
    );
}
