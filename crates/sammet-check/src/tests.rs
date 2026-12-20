//! Unit tests for the static checker.

use sammet_syntax::{parse_source, Category, Diagnostic};

use crate::builtins::{bind_args, ArgError, ArgSource};
use crate::types::{binary_ty, Ty};
use crate::Checker;

fn errors(src: &str) -> Vec<Diagnostic> {
    let program = parse_source(0, src).unwrap_or_else(|d| panic!("parse failed: {d}"));
    match crate::check(&program) {
        Ok(()) => Vec::new(),
        Err(e) => e,
    }
}

fn ok(src: &str) {
    let e = errors(src);
    assert!(e.is_empty(), "expected no errors for {src:?}, got:\n{e:#?}");
}

/// Asserts exactly one error with `code` and returns it.
fn one(src: &str, code: &str) -> Diagnostic {
    let e = errors(src);
    assert_eq!(e.len(), 1, "expected one error for {src:?}, got:\n{e:#?}");
    assert_eq!(e[0].code, code, "{src:?}: {}", e[0]);
    assert_eq!(e[0].category, Category::CheckError);
    e.into_iter().next().unwrap()
}

fn codes(src: &str) -> Vec<&'static str> {
    errors(src).iter().map(|d| d.code).collect()
}

// ----- names ------------------------------------------------------------------

#[test]
fn unknown_names_are_e0301_with_location() {
    let d = one("let x = 1\nprint(y)", "E0301");
    assert_eq!((d.span.line, d.span.col), (2, 7));
    assert_eq!(d.message, "unknown name `y`");
}

#[test]
fn unknown_name_suggests_a_close_match() {
    let d = one("let heights = [1.0]\nlet m = meen(heights)", "E0301");
    assert_eq!((d.span.line, d.span.col), (2, 9));
    assert_eq!(
        d.help(),
        vec!["a built-in function with a similar name exists: `mean`"]
    );
    let d = one("let total = 1\nprint(totl)", "E0301");
    assert_eq!(
        d.help(),
        vec!["a binding with a similar name exists: `total`"]
    );
}

#[test]
fn use_before_let_in_the_same_block_is_e0301() {
    one("print(x)\nlet x = 1", "E0301");
    one("{ let a = 1 }\nprint(a)", "E0301");
}

#[test]
fn shadowing_and_scopes_are_allowed() {
    ok("let x = 1\nlet x = x + 1\nprint(x)");
    ok("let pi = 3\nprint(pi)");
    ok("let y = { let a = 2; let b = 3; a * b }\nprint(y)");
    ok("for i in 0..3 { let sq = i * i; print(sq) }");
}

#[test]
fn functions_are_hoisted_and_may_recurse() {
    ok("print(f(3))\nfn f(n: Int) -> Int { if n == 0 { 1 } else { n * f(n - 1) } }");
    ok("fn even(n) { if n == 0 { true } else { odd(n - 1) } }\nfn odd(n) { if n == 0 { false } else { even(n - 1) } }\nprint(even(4))");
    ok("{ print(g()); fn g() { 1 } }");
}

#[test]
fn functions_may_use_later_immutable_bindings() {
    // Initialisation is a run-time matter (E0410).
    ok("fn f() { k * 2 }\nlet k = 3\nprint(f())");
}

// ----- mutability --------------------------------------------------------------

#[test]
fn assigning_to_immutable_binding_is_e0302_with_help() {
    let d = one(
        "let xs = [1, 2]\nlet total = 0\nfor x in xs {\n    total = total + x\n}",
        "E0302",
    );
    assert_eq!(d.message, "cannot assign to immutable binding `total`");
    assert_eq!((d.span.line, d.span.col, d.span.end_col), (4, 5, 10));
    assert_eq!(d.label(), Some("`total` was not declared with `mut`"));
    assert_eq!(
        d.help(),
        vec!["declare it as mutable: `let mut total = 0` (line 2)"]
    );
}

#[test]
fn other_immutable_targets_are_e0302() {
    one("fn f() { 1 }\nf = 2", "E0302");
    one("pi = 3.0", "E0302");
    one("sqrt = 1", "E0302");
    one("for i in 0..3 { i = 1 }", "E0302");
    one("fn f(x) { x = 1 }", "E0302");
    one("let v = [1]\nv[0] = 2", "E0302");
    one("let v = [1]\nv.push(2)", "E0302");
    one("[1].push(2)", "E0302");
    ok("let mut v = [1]\nv[0] = 2\nv.push(3)");
    ok("let mut m = [[1, 2], [3, 4]]\nm[1][0] = 9");
}

#[test]
fn functions_cannot_capture_mutable_bindings() {
    let d = one("let mut total = 0\nfn f() { total + 1 }", "E0309");
    assert_eq!((d.span.line, d.span.col), (2, 10));
    assert!(d.message.contains("`f`"));
    one("let mut n = 0\nfn bump() { n = n + 1 }", "E0309");
    one("let mut v = []\nfn add() { v.push(1) }", "E0309");
    one(
        "fn outer() {\n  let mut a = 1\n  fn inner() { a }\n  inner()\n}",
        "E0309",
    );
    ok("let limit = 10\nfn f(x) { x < limit }\nprint(f(3))");
    ok("fn f() { let mut a = 0; a = a + 1; a }");
}

// ----- placement -----------------------------------------------------------------

#[test]
fn break_and_continue_outside_loops_are_e0303() {
    one("break", "E0303");
    one("if true { continue }", "E0303");
    one("while true { fn f() { break } }", "E0303");
    ok("while true { break }");
    ok("for i in 0..3 { if i == 1 { continue } }");
}

#[test]
fn return_outside_function_is_e0304() {
    let d = one("let x = 1\nreturn x", "E0304");
    assert_eq!(d.span.line, 2);
    ok("fn f() { return }\nfn g(x) { if x { return 1 }; 2 }");
}

// ----- calls --------------------------------------------------------------------

#[test]
fn wrong_argument_counts_are_e0305() {
    let d = one("fn f(a, b) { a + b }\nf(1)", "E0305");
    assert_eq!(d.message, "missing argument `b` in call to `f`");
    let d = one("fn f(a) { a }\nf(1, 2)", "E0305");
    assert_eq!(d.message, "`f` takes 1 argument but 2 were given");
    one("sqrt(1, 2)", "E0305");
    one("seq(1)", "E0305");
    one("min()", "E0305");
    one("let v = [1]\nv.push(1, 2)", "E0305");
    ok("print()\nprint(1, 2, 3)\nround(2.5)\nround(2.5, 1)\nseq(1, 5)\nseq(0, 1, by = 0.25)");
}

#[test]
fn unknown_or_duplicate_named_arguments_are_e0307() {
    let d = one("round(2.5, digts = 1)", "E0307");
    assert_eq!(d.message, "`round` has no parameter named `digts`");
    assert_eq!(d.span.col, 12);
    one("fn f(a) { a }\nf(1, a = 2)", "E0307");
    one("sum([1], na_rm = true, na_rm = false)", "E0307");
    ok("fn simulate(steps, seed) { steps + seed }\nsimulate(1000, seed = 42)");
    ok("sum([1, na], na_rm = true)\nmax(1, 2, na_rm = true)");
}

#[test]
fn duplicate_parameters_are_e0308() {
    let d = one("fn f(x, y, x) { x }", "E0308");
    assert_eq!(d.span.col, 12);
    assert_eq!(d.secondary()[0].0.col, 6);
}

// ----- types --------------------------------------------------------------------

#[test]
fn annotation_mismatches_are_e0306() {
    one("let n: Int = 3.0", "E0306");
    one("let s: String = 1", "E0306");
    one("let v: Vec<Int> = [1.5]", "E0306");
    ok("let ratio: Float = 3\nlet h: Float = na\nlet v: Vec<Float> = []\nlet w: Vec<f64> = [1, 2]");
}

#[test]
fn mutable_bindings_keep_their_type() {
    one("let mut x = 1\nx = \"a\"", "E0306");
    one("let mut v = [1]\nv.push(\"a\")", "E0306");
    one("let mut v = []\nv.push(1)\nv.push(true)", "E0306");
    ok("let mut x = 1.0\nx = 2\nlet mut y = na\ny = 3\nlet mut v = []\nv = [1, 2]");
}

#[test]
fn operator_type_errors_are_e0306() {
    one("true + 1", "E0306");
    one("\"a\" * 2", "E0306");
    one("-\"a\"", "E0306");
    one("!1", "E0306");
    one("1 && true", "E0306");
    one("1.5..3", "E0306");
    one("[[1]] + 1", "E0306");
    ok("\"a\" + \"b\"\n\"a\" < \"b\"\n1 == 1.0\nna + 1\n\"a\" + na\n[1, 2] * 2\n!(1 < 2)");
}

#[test]
fn vector_element_types_must_agree() {
    one("[1, \"a\"]", "E0306");
    one("[true, 1]", "E0306");
    ok("[1, 2.5]\n[1, na, 3]\n[na]\n[]");
}

#[test]
fn conditions_and_iterables_are_checked() {
    let d = one("if 1 { }", "E0306");
    assert!(d.message.contains("must be `Bool`"));
    one("while \"yes\" { }", "E0306");
    one("for x in 5 { }", "E0306");
    one("let v = [1]\nprint(v[1.5])", "E0306");
    one("let x = 3\nprint(x[0])", "E0306");
    one("let x = 3\nx(1)", "E0306");
}

#[test]
fn known_parameter_types_are_checked_at_calls() {
    let d = one("fn sq(x: Float) -> Float { x * x }\nsq(\"a\")", "E0306");
    assert!(d.message.contains("argument `x` of `sq` must be `Float`"));
    ok("fn sq(x: Float) -> Float { x * x }\nsq(2)");
}

#[test]
fn unknown_types_are_reported() {
    one("let x: Integer = 1", "E0301");
    one("let x: Vec = [1]", "E0306");
    one("fn f(x: Map<Int>) { x }", "E0301");
    ok("fn f(g: Fn(Int) -> Int, v: Vec<Vec<i64>>) -> Unit { }");
}

// ----- later-stage features ----------------------------------------------------------

#[test]
fn formulas_are_e0390() {
    let d = one("let f = y ~ x1 + x2", "E0390");
    assert!(d.message.contains("not yet supported in this version"));
    assert!(d.message.starts_with("formulas"));
    assert_eq!((d.span.line, d.span.col), (1, 9));
    one("~ x", "E0390");
}

#[test]
fn unit_literals_and_unit_types_are_e0390() {
    let d = one("let g = 9.81 [m/s^2]", "E0390");
    assert!(d.message.starts_with("unit literals"));
    assert_eq!(d.span.col, 9);
    let d = one("let v: Float[m/s] = 3.0", "E0390");
    assert!(d.message.contains("unit-annotated types"));
}

#[test]
fn member_access_and_other_methods_are_e0390() {
    let d = one("let fit = 1\nprint(fit.coefficients)", "E0390");
    assert!(d.message.contains("`.coefficients`"));
    assert_eq!((d.span.line, d.span.col), (2, 11));
    let d = one("let rng = 1\nrng.normal(0.0, 1.0)", "E0390");
    assert!(d.message.contains("`.normal()`"));
}

// ----- reporting ------------------------------------------------------------------

#[test]
fn all_errors_are_reported_in_source_order() {
    let src = "let a = 1\nb = 2\nbreak\nlet c = y ~ x\nreturn 1\nprint(zz)";
    assert_eq!(
        codes(src),
        vec!["E0301", "E0303", "E0390", "E0304", "E0301"]
    );
    let lines: Vec<u32> = errors(src).iter().map(|d| d.span.line).collect();
    let mut sorted = lines.clone();
    sorted.sort();
    assert_eq!(lines, sorted);
}

#[test]
fn checker_remembers_globals_between_programs() {
    let mut c = Checker::new();
    let p1 = parse_source(0, "let mut total = 0\nfn sq(x) { x * x }").unwrap();
    c.check_program(&p1).unwrap();
    let p2 = parse_source(1, "total = total + sq(3)").unwrap();
    c.check_program(&p2).unwrap();
    let p3 = parse_source(2, "let bad = nope").unwrap();
    assert!(c.check_program(&p3).is_err());
    // A failed program leaves no bindings behind.
    let p4 = parse_source(3, "print(bad)").unwrap();
    assert_eq!(c.check_program(&p4).unwrap_err()[0].code, "E0301");
}

#[test]
fn worked_example_checks_cleanly() {
    ok(include_str!("../../../examples/random_walk.sam"));
}

// ----- helpers -------------------------------------------------------------------------

#[test]
fn bind_args_matches_positional_and_named() {
    let b = bind_args(&["x", "digits"], 1, false, &[], 1, &["digits"]).unwrap();
    assert_eq!(
        b.slots,
        vec![Some(ArgSource::Positional(0)), Some(ArgSource::Named(0))]
    );
    let b = bind_args(&[], 0, true, &["na_rm"], 3, &["na_rm"]).unwrap();
    assert_eq!(b.extra, vec![0, 1, 2]);
    assert_eq!(b.slots, vec![Some(ArgSource::Named(0))]);
    assert_eq!(
        bind_args(&["a"], 1, false, &[], 2, &[]),
        Err(ArgError::TooMany { max: 1, given: 2 })
    );
    assert!(matches!(
        bind_args(&["a", "b"], 2, false, &[], 1, &["a"]),
        Err(ArgError::Duplicate { .. })
    ));
}

#[test]
fn type_rules() {
    use sammet_syntax::ast::BinaryOp as B;
    assert_eq!(binary_ty(B::Add, &Ty::Int, &Ty::Int), Some(Ty::Int));
    assert_eq!(binary_ty(B::Div, &Ty::Int, &Ty::Int), Some(Ty::Float));
    assert_eq!(binary_ty(B::Add, &Ty::Int, &Ty::Float), Some(Ty::Float));
    assert_eq!(
        binary_ty(B::Mul, &Ty::vec_of(Ty::Int), &Ty::Float),
        Some(Ty::vec_of(Ty::Float))
    );
    assert_eq!(
        binary_ty(B::Lt, &Ty::vec_of(Ty::Int), &Ty::vec_of(Ty::Int)),
        Some(Ty::vec_of(Ty::Bool))
    );
    assert_eq!(binary_ty(B::Add, &Ty::Bool, &Ty::Int), None);
    assert_eq!(binary_ty(B::Eq, &Ty::Str, &Ty::Na), Some(Ty::Bool));
    assert!(Ty::Float.accepts(&Ty::Int));
    assert!(!Ty::Int.accepts(&Ty::Float));
    assert!(Ty::vec_of(Ty::Float).accepts(&Ty::vec_of(Ty::Int)));
    assert_eq!(
        Ty::vec_of(Ty::vec_of(Ty::Str)).to_string(),
        "Vec<Vec<String>>"
    );
}

// ----- stage 2: data frames, tidy verbs, lm, stats and rng -------------------

#[test]
fn tidy_verbs_and_data_frame_access_check_cleanly() {
    ok("
        let trees = data_frame(
            species = [\"oak\", \"pine\", \"oak\"],
            height = [12.0, 15.5, na],
            diameter = [0.4, 0.5, 0.3],
        )
        let h1 = trees.height
        let h2 = trees[\"height\"]
        let thr = 10.0
        let summary = trees
            |> filter(height != na && height > thr)
            |> mutate(ratio = height / diameter, centered = height - mean(height, na_rm = true))
            |> select(species, height, ratio)
            |> arrange(height, desc = true)
            |> group_by(species)
            |> summarise(mean_h = mean(height), n = count())
        let summary2 = trees |> summarize(n = count())
        let s2 = trees |> select(\"species\", \"height\") |> arrange(\"height\")
        let n = nrow(summary)
        let c = ncol(summary)
        let cols = names(summary)
        let top = head(summary, 3)
        let bot = tail(summary)
        let j1 = inner_join(trees, summary, by = \"species\")
        let j2 = left_join(trees, summary, by = \"species\")
    ");
}

#[test]
fn lm_formula_and_record_access_check_cleanly() {
    ok("
        let trees = data_frame(
            height = [10.0, 12.0, 14.0, 16.0],
            diameter = [1.0, 2.0, 3.0, 4.0],
            species = [\"oak\", \"oak\", \"pine\", \"pine\"],
        )
        let fit = lm(height ~ diameter + species, data = trees)
        let coef = fit.coefficients
        let slope = fit.coefficients[\"diameter\"]
        let se = fit.std_errors
        let r2 = fit.r_squared
        let fitted = fit.fitted
        let resid = fit.residuals
    ");
}

#[test]
fn stage2_checker_errors_keep_locations() {
    let d = one("data_frame([1, 2])", "E0307");
    assert_eq!((d.span.line, d.span.col), (1, 12));

    let d = one("let df = data_frame(x = [1])\nfilter(df, 42)", "E0306");
    assert_eq!((d.span.line, d.span.col), (2, 12));

    let d = one("let df = data_frame(x = [1])\nprint(df[0])", "E0306");
    assert_eq!((d.span.line, d.span.col), (2, 10));

    let d = one("let df = data_frame(x = [1])\nlm(~ x, data = df)", "E0306");
    assert_eq!((d.span.line, d.span.col), (2, 4));

    let d = one(
        "let df = data_frame(x = [1])\narrange(df, x, desc = 1)",
        "E0306",
    );
    assert_eq!((d.span.line, d.span.col), (2, 23));

    // Formulas outside `lm` remain E0390.
    one("let f = height ~ diameter", "E0390");
    // Member access on non-DataFrame/Record scalars remains E0390.
    one("let x = 1\nx.field", "E0390");
}

#[test]
fn stats_and_rng_builtins_check_cleanly() {
    ok("
        let x = [1.0, 2.0, 3.0, 4.0, 5.0]
        let y = [2.0, 4.0, 5.0, 4.0, 5.0]
        let q1: Float = quantile(x, 0.5)
        let qs: Vec<Float> = quantile(x, [0.25, 0.5, 0.75], na_rm = true)
        let cv: Float = cov(x, y)
        let cr: Float = cor(x, y, na_rm = true)
        let u: Vec<Float> = runif(10, min = 0.0, max = 1.0, seed = 42)
        let z: Vec<Float> = rnorm(10, mean = 0.0, sd = 1.0, seed = 42)
        let s: Vec<Float> = sample(x, 3, replace = false, seed = 42)
    ");
}
