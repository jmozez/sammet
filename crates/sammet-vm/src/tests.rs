//! Unit tests for the interpreter.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use sammet_check::Checker;
use sammet_syntax::{parse_source, Category, Diagnostic, SourceMap};

use crate::builtins::{round_float, round_int};
use crate::{with_large_stack, Interpreter, Value};

/// A `Write` target that can be read back after running.
#[derive(Clone, Default)]
struct Buf(Rc<RefCell<Vec<u8>>>);

impl Write for Buf {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Parses, checks and runs `src`; returns printed output and the final value.
fn run(src: &str) -> (String, Result<Value, Diagnostic>) {
    let program = parse_source(0, src).unwrap_or_else(|d| panic!("parse failed: {d}"));
    if let Err(errors) = Checker::new().check_program(&program) {
        panic!("check failed for {src:?}: {errors:#?}");
    }
    let buf = Buf::default();
    let mut interp = Interpreter::new(Box::new(buf.clone()));
    let r = interp.run_program(&program);
    let text = String::from_utf8(buf.0.borrow().clone()).unwrap();
    (text, r)
}

/// Printed output of a program that must succeed.
fn out(src: &str) -> String {
    let (text, r) = run(src);
    if let Err(d) = r {
        panic!("run failed for {src:?}: {d}");
    }
    text
}

/// The REPL form of a program's final value.
fn val(src: &str) -> String {
    match run(src).1 {
        Ok(v) => v.repr(),
        Err(d) => panic!("run failed for {src:?}: {d}"),
    }
}

/// The runtime error of a program that must fail; checks the code.
fn rt_err(src: &str, code: &str) -> Diagnostic {
    match run(src).1 {
        Ok(v) => panic!("expected {code} for {src:?}, got {v:?}"),
        Err(d) => {
            assert_eq!(d.code, code, "{src:?}: {d}");
            assert_eq!(d.category, Category::RuntimeError, "{d}");
            d
        }
    }
}

// ----- bindings and arithmetic ------------------------------------------------

#[test]
fn let_and_let_mut_and_reassignment() {
    assert_eq!(val("let x = 3.5\nx"), "3.5");
    assert_eq!(
        val("let mut total = 0\ntotal = total + 5\ntotal = total * 2\ntotal"),
        "10"
    );
    assert_eq!(val("let x = 1\nlet x = x + 1\nx"), "2");
    assert_eq!(val("let ratio: Float = 3\nratio"), "3.0");
    assert_eq!(val("let h: Float = na\nh"), "na");
    assert_eq!(val("let mut x = na\nx = 4\nx"), "4");
    assert_eq!(val("let mut y = 1.5\ny = 2\ny"), "2.0");
}

#[test]
fn integer_and_float_arithmetic() {
    assert_eq!(val("1 + 2 * 3"), "7");
    assert_eq!(val("7 / 2"), "3.5");
    assert_eq!(val("6 / 3"), "2.0");
    assert_eq!(val("-7 % 3"), "-1");
    assert_eq!(val("7 % -3"), "1");
    assert_eq!(val("-7.5 % 2.0"), "-1.5");
    assert_eq!(val("2 ^ 10"), "1024");
    assert_eq!(val("2.0 ^ -1"), "0.5");
    assert_eq!(val("2 ^ 0.5"), "1.4142135623730951");
    assert_eq!(val("1 + 2.5"), "3.5");
    assert_eq!(val("0.1 + 0.2"), "0.30000000000000004");
    assert_eq!(val("-2^2"), "-4");
    assert_eq!(val("2^3^2"), "512");
    assert_eq!(val("2.0^-1 == 0.5"), "true");
    rt_err("print(2^-1)", "E0409");
    assert_eq!(val("(-2)^2"), "4");
    assert_eq!(val("1 == 1.0"), "true");
    assert_eq!(val("1e10"), "10000000000.0");
    assert_eq!(val("1e-7"), "1e-7");
    assert_eq!(val("1.0 / 0.0"), "inf");
    assert_eq!(val("-1.0 / 0.0"), "-inf");
    assert_eq!(val("0.0 / 0.0"), "NaN");
    assert_eq!(val("let n = 0.0 / 0.0\nn == n"), "false");
    assert_eq!(val("5.0 % 0.0"), "NaN");
}

#[test]
fn integer_overflow_is_e0402() {
    let d = rt_err("let x = 9223372036854775807\nprint(x + 1)", "E0402");
    assert_eq!((d.span.line, d.span.col), (2, 7));
    rt_err("let m = -9223372036854775807 - 1\nprint(-m)", "E0402");
    rt_err("print(3037000500 * 3037000500)", "E0402");
    rt_err("print(2 ^ 63)", "E0402");
    rt_err("print(abs(-9223372036854775807 - 1))", "E0402");
    rt_err("print(sum([9223372036854775807, 1]))", "E0402");
    assert_eq!(val("(-9223372036854775807 - 1) % -1"), "0");
    assert_eq!(val("1 ^ 9999999999"), "1");
    assert_eq!(val("(-1) ^ 9999999999"), "-1");
}

#[test]
fn integer_remainder_by_zero_is_e0403() {
    let d = rt_err("let a = 5\nlet b = 0\nprint(a % b)", "E0403");
    assert_eq!((d.span.line, d.span.col, d.span.end_col), (3, 7, 12));
    // Division always gives a Float, so dividing by zero is not an error.
    assert_eq!(val("5 / 0"), "inf");
}

#[test]
fn negative_integer_exponent_is_e0409() {
    let d = rt_err("let n = -1\nprint(2 ^ n)", "E0409");
    assert!(d.help()[0].contains("2.0^-1"));
}

#[test]
fn comparisons_and_strings() {
    assert_eq!(val("3 < 4"), "true");
    assert_eq!(val("3.5 >= 4"), "false");
    assert_eq!(val("\"apple\" < \"banana\""), "true");
    assert_eq!(val("\"a\" == \"a\""), "true");
    assert_eq!(val("\"kia \" + \"ora\""), "\"kia ora\"");
    assert_eq!(val("true != false"), "true");
    assert_eq!(
        out("print(\"x =\", 3, 2.0, true, na)"),
        "x = 3 2.0 true na\n"
    );
    assert_eq!(out("print([\"a\", \"b\\n\"])"), "[\"a\", \"b\\n\"]\n");
    assert_eq!(out("print()"), "\n");
    assert_eq!(val("()"), "()");
}

#[test]
fn logical_operators_short_circuit() {
    // `1 % 0` would fail if evaluated.
    let z = "let z = 0\n";
    assert_eq!(val(&format!("{z}false && (1 % z == 0)")), "false");
    assert_eq!(val(&format!("{z}true || (1 % z == 0)")), "true");
    rt_err(&format!("{z}true && (1 % z == 0)"), "E0403");
    assert_eq!(val("!true"), "false");
    assert_eq!(val("true && false || true"), "true");
}

#[test]
fn three_valued_logic_with_na() {
    assert_eq!(val("na && false"), "false");
    assert_eq!(val("na && true"), "na");
    assert_eq!(val("na || true"), "true");
    assert_eq!(val("na || false"), "na");
    assert_eq!(val("false && na"), "false");
    assert_eq!(val("true || na"), "true");
    assert_eq!(val("!na"), "na");
}

#[test]
fn na_propagates_and_equality_tests_missingness() {
    assert_eq!(val("na + 1"), "na");
    assert_eq!(val("-na"), "na");
    assert_eq!(val("na < 3"), "na");
    assert_eq!(val("\"a\" + na"), "na");
    assert_eq!(val("na == na"), "true");
    assert_eq!(val("let x = 3\nx == na"), "false");
    assert_eq!(val("let x = 3\nx != na"), "true");
    assert_eq!(val("[1, na] == na"), "[false, true]");
    assert_eq!(val("[1, na, 3] * 2"), "[2, na, 6]");
    assert_eq!(val("typeof(na)"), "\"Na\"");
    assert_eq!(val("typeof([1, na, 3])"), "\"Vec<Int>\"");
}

#[test]
fn na_conditions_are_e0406() {
    let d = rt_err("let c = na\nif c { print(1) }", "E0406");
    assert_eq!((d.span.line, d.span.col), (2, 4));
    rt_err("let c = na\nwhile c { }", "E0406");
    rt_err("let v = [1]\nlet i = na\nprint(v[i])", "E0406");
    rt_err("let x = na\nprint(length(x))", "E0406");
}

#[test]
fn runtime_type_errors_are_e0405() {
    rt_err("fn f(x) { x + 1 }\nprint(f(true))", "E0405");
    rt_err("fn f(x) { if x { 1 } }\nf(3)", "E0405");
    rt_err("fn f(v) { for x in v { } }\nf(3)", "E0405");
    rt_err("fn f(x) { [1, x] }\nf(\"a\")", "E0405");
    rt_err(
        "fn sq(x: Float) -> Float { x * x }\nfn g(a) { sq(a) }\ng(\"s\")",
        "E0405",
    );
    rt_err("fn bad() -> Int { 1.5 }\nbad()", "E0405");
    rt_err("fn f(a) { a }\nlet g = f\ng(1, 2)", "E0405");
    rt_err("let f = 3\nfn call(g) { g(1) }\ncall(f)", "E0405");
}

// ----- vectors ------------------------------------------------------------------

#[test]
fn vector_literals_and_indexing() {
    assert_eq!(val("let v = [10, 20, 30]\nv[0]"), "10");
    assert_eq!(val("let v = [10, 20, 30]\nv[2]"), "30");
    assert_eq!(val("let w = [[1.0, 2.0], [3.0, 4.0]]\nw[1][0]"), "3.0");
    assert_eq!(val("[1, 2.5]"), "[1.0, 2.5]");
    assert_eq!(val("typeof([1, 2.5])"), "\"Vec<Float>\"");
    assert_eq!(val("typeof([])"), "\"Vec<Na>\"");
    assert_eq!(val("typeof([[1], [2.5]])"), "\"Vec<Vec<Float>>\"");
    assert_eq!(val("let v: Vec<Float> = []\ntypeof(v)"), "\"Vec<Float>\"");
    assert_eq!(val("let v: Vec<Float> = [1, 2]\nv"), "[1.0, 2.0]");
}

#[test]
fn index_out_of_bounds_is_e0401_with_details() {
    let d = rt_err(
        "fn last(path) {\n    path[length(path)]\n}\nlet p = [1, 2, 3, 4, 5]\nprint(last(p))",
        "E0401",
    );
    assert_eq!(
        d.message,
        "index 5 is out of bounds for a vector of length 5"
    );
    assert_eq!((d.span.line, d.span.col, d.span.end_col), (2, 5, 23));
    assert_eq!(d.label(), Some("valid indices are 0 to 4"));
    assert_eq!(
        d.help(),
        vec!["indexing starts at 0; the last element is `path[length(path) - 1]`"]
    );
    assert_eq!(d.trace().len(), 1);
    assert_eq!(d.trace()[0].function, "last");
    assert_eq!((d.trace()[0].span.line, d.trace()[0].span.col), (5, 7));
    rt_err("let v = [1]\nlet i = -1\nprint(v[i])", "E0401");
    rt_err("let v = []\nprint(v[0])", "E0401");
}

#[test]
fn index_assignment_and_value_semantics() {
    assert_eq!(val("let mut v = [1, 2, 3]\nv[0] = 10\nv"), "[10, 2, 3]");
    assert_eq!(
        val("let mut m = [[1, 2], [3, 4]]\nm[1][0] = 9\nm"),
        "[[1, 2], [9, 4]]"
    );
    assert_eq!(val("let mut v = [1.0, 2.0]\nv[1] = 5\nv"), "[1.0, 5.0]");
    // Copies are independent.
    assert_eq!(val("let mut a = [1, 2]\nlet b = a\na[0] = 99\nb"), "[1, 2]");
    assert_eq!(
        val("fn change(v) { let mut w = v; w[0] = 0; w }\nlet a = [5, 6]\nlet b = change(a)\n[a[0], b[0]]"),
        "[5, 0]"
    );
    rt_err("let mut v = [1, 2]\nlet i = 2\nv[i] = 3", "E0401");
    rt_err("fn f(x) { let mut v = [1]; v[0] = x }\nf(\"a\")", "E0405");
}

#[test]
fn push_method_and_function() {
    assert_eq!(val("let mut v = [1, 2]\nv.push(3)\nv"), "[1, 2, 3]");
    assert_eq!(
        val("let mut v = []\nv.push(1.5)\nv.push(2)\nv"),
        "[1.5, 2.0]"
    );
    assert_eq!(val("let mut v: Vec<Float> = []\nv.push(2)\nv"), "[2.0]");
    assert_eq!(
        val("let v = [1]\nlet w = push(v, 2)\n[length(v), length(w)]"),
        "[1, 2]"
    );
    assert_eq!(
        val("let mut m = [[1], [2]]\nm[0].push(5)\nm"),
        "[[1, 5], [2]]"
    );
    assert_eq!(
        val("let mut v = []\nv.push(na)\nv.push(3)\ntypeof(v)"),
        "\"Vec<Int>\""
    );
    rt_err(
        "fn f(x) { let mut v = [1]; v.push(x); v }\nf(\"a\")",
        "E0405",
    );
}

#[test]
fn ranges() {
    assert_eq!(val("0..4"), "[0, 1, 2, 3]");
    assert_eq!(val("5..5"), "[]");
    assert_eq!(val("5..2"), "[]");
    assert_eq!(val("let n = 3\n0..n + 1"), "[0, 1, 2, 3]");
    assert_eq!(val("typeof(0..3)"), "\"Vec<Int>\"");
    assert_eq!(val("length(0..1000000)"), "1000000");
}

#[test]
fn element_wise_arithmetic_and_broadcasting() {
    assert_eq!(val("[1, 2, 3] + [4, 5, 6]"), "[5, 7, 9]");
    assert_eq!(val("[1.0, 4.0] / [2, 8]"), "[0.5, 0.5]");
    assert_eq!(val("[1, 2, 3] < [3, 2, 1]"), "[true, false, false]");
    assert_eq!(val("[1, 2, 3] * 2"), "[2, 4, 6]");
    assert_eq!(val("10 - [1, 2, 3]"), "[9, 8, 7]");
    assert_eq!(val("[1, 2, 3] / 2"), "[0.5, 1.0, 1.5]");
    assert_eq!(val("[1, 2, 3] ^ 2"), "[1, 4, 9]");
    assert_eq!(val("[1, 2] + 0.5"), "[1.5, 2.5]");
    assert_eq!(val("typeof([1, 2] + 0.5)"), "\"Vec<Float>\"");
    assert_eq!(val("[1, 2] == [1, 3]"), "[true, false]");
    assert_eq!(val("-[1, -2]"), "[-1, 2]");
    assert_eq!(val("![true, false, na]"), "[false, true, na]");
    assert_eq!(val("[\"a\", \"b\"] + \"!\""), "[\"a!\", \"b!\"]");
    assert_eq!(val("[] + 1"), "[]");
}

#[test]
fn length_mismatch_is_e0404() {
    let d = rt_err("let a = [1, 2, 3]\nlet b = [1, 2]\nprint(a + b)", "E0404");
    assert!(d.message.contains("3 and 2"), "{}", d.message);
    assert_eq!((d.span.line, d.span.col), (3, 7));
}

#[test]
fn nested_vector_arithmetic_is_a_type_error() {
    rt_err("fn f(m) { m + 1 }\nf([[1]])", "E0405");
}

// ----- pipe, functions and control flow --------------------------------------------

#[test]
fn pipe_passes_the_first_argument() {
    assert_eq!(out("[1, 2, 3] |> sum() |> print()"), "6\n");
    assert_eq!(out("16.0 |> sqrt |> print"), "4.0\n");
    assert_eq!(out("3.14159 |> round(2) |> print()"), "3.14\n");
    assert_eq!(
        out("fn add(a, b) { a + b }\n1 |> add(2) |> add(b = 10) |> print()"),
        "13\n"
    );
    assert_eq!(out("let a = 1\nlet b = 2\na + b |> print()"), "3\n");
}

#[test]
fn functions_return_values_and_recurse() {
    assert_eq!(
        val("fn square(x: Float) -> Float { x * x }\nsquare(3)"),
        "9.0"
    );
    assert_eq!(
        val("fn sign(x: Float) -> Int {\n if x < 0.0 { return -1 }\n if x > 0.0 { return 1 }\n 0\n}\n[sign(-2.0), sign(0.0), sign(5.0)]"),
        "[-1, 0, 1]"
    );
    assert_eq!(
        val("fn fact(n: Int) -> Int { if n <= 1 { 1 } else { n * fact(n - 1) } }\nfact(20)"),
        "2432902008176640000"
    );
    assert_eq!(
        val("fn fib(n) { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }\nfib(20)"),
        "6765"
    );
    assert_eq!(
        out("fn greet(name) { print(\"Hello,\", name) }\ngreet(\"Aroha\")"),
        "Hello, Aroha\n"
    );
    assert_eq!(val("fn nothing() { return }\nnothing()"), "()");
    assert_eq!(val("fn f() { let a = 1 }\nf()"), "()");
}

#[test]
fn functions_are_values_and_named_arguments_bind() {
    assert_eq!(val("let f = sqrt\nf(16.0)"), "4.0");
    assert_eq!(
        val("fn twice(g, x) { g(g(x)) }\nfn inc(n) { n + 1 }\ntwice(inc, 5)"),
        "7"
    );
    assert_eq!(val("fn sub(a, b) { a - b }\nsub(b = 1, a = 10)"), "9");
    assert_eq!(val("typeof(sqrt)"), "\"Fn\"");
    assert_eq!(out("print(sqrt)"), "<built-in fn sqrt>\n");
}

#[test]
fn lexical_scoping_and_hoisting() {
    assert_eq!(val("let k = 10\nfn f(x) { x + k }\nf(1)"), "11");
    assert_eq!(val("print(later(2))\nfn later(x) { x * 3 }\nlater(1)"), "3");
    assert_eq!(
        val("let x = 1\nlet y = { let x = 2; x * 10 }\n[x, y]"),
        "[1, 20]"
    );
    assert_eq!(
        val("fn outer(a) {\n  fn inner(b) { a + b }\n  inner(5)\n}\nouter(1)"),
        "6"
    );
}

#[test]
fn uninitialised_outer_binding_is_e0410() {
    let d = rt_err("fn f() { k * 2 }\nprint(f())\nlet k = 3", "E0410");
    assert_eq!((d.span.line, d.span.col), (1, 10));
    assert_eq!(d.trace()[0].function, "f");
    assert_eq!(out("fn f() { k * 2 }\nlet k = 3\nprint(f())"), "6\n");
}

#[test]
fn call_depth_limit_is_e0408() {
    let d = with_large_stack(|| {
        let (_, r) = run("fn down(n) { down(n + 1) }\ndown(0)");
        r.unwrap_err()
    });
    assert_eq!(d.code, "E0408");
    assert_eq!(d.trace().len(), crate::DEFAULT_MAX_DEPTH);
    let mut map = SourceMap::new();
    map.add("<test>", "fn down(n) { down(n + 1) }\ndown(0)");
    let text = d.render(&map);
    assert!(text.contains("more calls not shown"), "{text}");
    // Deep but finite recursion within the limit works.
    let v = with_large_stack(|| {
        let (_, r) = run("fn count(n) { if n == 0 { 0 } else { 1 + count(n - 1) } }\ncount(9000)");
        r.map(|v| v.repr()).unwrap()
    });
    assert_eq!(v, "9000");
}

#[test]
fn if_else_expressions() {
    assert_eq!(
        val("let x = -3\nif x > 0 { \"positive\" } else if x < 0 { \"negative\" } else { \"zero\" }"),
        "\"negative\""
    );
    assert_eq!(val("if 1 < 2 { 5 }"), "()");
    assert_eq!(val("let y = { let a = 2\n let b = 3\n a * b }\ny"), "6");
    assert_eq!(val("{ 1; }"), "1");
}

#[test]
fn while_and_for_loops_with_break_and_continue() {
    assert_eq!(val("let mut i = 0\nwhile i < 10 { i = i + 1 }\ni"), "10");
    assert_eq!(out("for i in 0..5 { print(i) }"), "0\n1\n2\n3\n4\n");
    assert_eq!(out("for x in [2.5, 3.5] { print(x * 2) }"), "5.0\n7.0\n");
    assert_eq!(
        val("let mut s = 0\nfor i in 0..10 {\n if i % 2 == 0 { continue }\n if i > 7 { break }\n s = s + i\n}\ns"),
        "16"
    );
    assert_eq!(
        val("let mut n = 0\nwhile true {\n n = n + 1\n if n == 3 { break }\n}\nn"),
        "3"
    );
    // The iterable is evaluated once.
    assert_eq!(
        val("let mut v = [1, 2]\nlet mut count = 0\nfor x in v { v.push(x); count = count + 1 }\n[count, length(v)]"),
        "[2, 4]"
    );
    // Nested loops: break leaves the inner one only.
    assert_eq!(
        val("let mut c = 0\nfor i in 0..3 { for j in 0..3 { if j == 1 { break }; c = c + 1 } }\nc"),
        "3"
    );
    // return from inside a loop inside a function.
    assert_eq!(
        val("fn first_big(v) { for x in v { if x > 2 { return x } }; -1 }\nfirst_big([1, 5, 9])"),
        "5"
    );
}

// ----- built-ins ---------------------------------------------------------------------

#[test]
fn print_and_typeof_and_length() {
    assert_eq!(out("print(1, \"two\", [3.0, na])"), "1 two [3.0, na]\n");
    assert_eq!(val("typeof(1)"), "\"Int\"");
    assert_eq!(val("typeof(1.0)"), "\"Float\"");
    assert_eq!(val("typeof(true)"), "\"Bool\"");
    assert_eq!(val("typeof(\"s\")"), "\"String\"");
    assert_eq!(val("typeof(())"), "\"Unit\"");
    assert_eq!(val("typeof(print(\"\"))"), "\"Unit\"");
    assert_eq!(val("length([1, 2, 3])"), "3");
    assert_eq!(val("length(\"kia ora ā\")"), "9");
}

#[test]
fn maths_functions() {
    assert_eq!(val("abs(-3)"), "3");
    assert_eq!(val("abs(-2.5)"), "2.5");
    assert_eq!(val("abs([-1, 2, na])"), "[1, 2, na]");
    assert_eq!(val("sqrt(16)"), "4.0");
    assert_eq!(val("sqrt(-1.0)"), "NaN");
    assert_eq!(val("sqrt([4, 9])"), "[2.0, 3.0]");
    assert_eq!(val("exp(0)"), "1.0");
    assert_eq!(val("ln(e)"), "1.0");
    assert_eq!(val("ln(0)"), "-inf");
    assert_eq!(val("ln(-1)"), "NaN");
    assert_eq!(val("log10(1000)"), "3.0");
    assert_eq!(val("sin(0)"), "0.0");
    assert_eq!(val("cos(0)"), "1.0");
    assert_eq!(val("round(tan(pi / 4), 10)"), "1.0");
    assert_eq!(val("round(sin(pi / 2), 12)"), "1.0");
    assert_eq!(val("floor(2.7)"), "2.0");
    assert_eq!(val("floor(-2.5)"), "-3.0");
    assert_eq!(val("ceil(2.1)"), "3.0");
    assert_eq!(val("floor(7)"), "7");
    assert_eq!(val("floor(7 / 2)"), "3.0");
    assert_eq!(val("sqrt(na)"), "na");
    assert_eq!(val("exp([0, na])"), "[1.0, na]");
    assert_eq!(val("pi"), "3.141592653589793");
    assert_eq!(val("e"), "2.718281828459045");
    assert_eq!(val("1e5"), "100000.0");
    assert_eq!(val("let e = 2\ne"), "2");
    rt_err("fn f(x) { sqrt(x) }\nf(\"a\")", "E0405");
}

#[test]
fn round_is_half_to_even() {
    assert_eq!(val("round(2.5)"), "2.0");
    assert_eq!(val("round(3.5)"), "4.0");
    assert_eq!(val("round(-2.5)"), "-2.0");
    assert_eq!(val("round(0.125, 2)"), "0.12");
    assert_eq!(val("round(3.14159, 2)"), "3.14");
    assert_eq!(val("round(3.14159, digits = 3)"), "3.142");
    assert_eq!(val("round(1234.5, -2)"), "1200.0");
    assert_eq!(val("round(7)"), "7");
    assert_eq!(val("round(25, -1)"), "20");
    assert_eq!(val("round(35, -1)"), "40");
    assert_eq!(val("round([0.5, 1.5, na])"), "[0.0, 2.0, na]");
    assert_eq!(round_float(f64::INFINITY, 2), f64::INFINITY);
    assert_eq!(round_int(-15, -1), -20);
    assert_eq!(round_int(-25, -1), -20);
    assert_eq!(round_int(i64::MAX, -30), 0);
}

#[test]
fn summary_functions() {
    assert_eq!(val("sum([1, 2, 3])"), "6");
    assert_eq!(val("sum([0.1, 0.2, 0.3])"), "0.6");
    assert_eq!(val("sum([])"), "0");
    assert_eq!(val("sum([1, na, 3])"), "na");
    assert_eq!(val("sum([1, na, 3], na_rm = true)"), "4");
    assert_eq!(val("mean([1, 2, 3, 4])"), "2.5");
    assert_eq!(val("mean([1.0, na])"), "na");
    assert_eq!(val("mean([1.0, na], na_rm = true)"), "1.0");
    assert_eq!(val("var([1, 2, 3, 4])"), "1.6666666666666667");
    assert_eq!(val("sd([2, 4, 4, 4, 5, 5, 7, 9])"), "2.138089935299395");
    assert_eq!(val("var([5])"), "na");
    assert_eq!(val("sd([na, 1.0], na_rm = true)"), "na");
    assert_eq!(val("median([3, 1, 2])"), "2.0");
    assert_eq!(val("median([4, 1, 3, 2])"), "2.5");
    assert_eq!(val("median([1, na], na_rm = true)"), "1.0");
    assert_eq!(val("min([3, 1, 2])"), "1");
    assert_eq!(val("max([3, 1, 2], 10)"), "10");
    assert_eq!(val("min(4, [2.5, 3])"), "2.5");
    assert_eq!(val("max([1, na])"), "na");
    assert_eq!(val("max([1, na], na_rm = true)"), "1");
    assert_eq!(val("max([1.0, 0.0 / 0.0])"), "NaN");
    assert_eq!(val("range([3, 1, 2])"), "[1, 3]");
    assert_eq!(val("range([2.5, -1.0])"), "[-1.0, 2.5]");
    assert_eq!(val("range([1, na])"), "[na, na]");
    // Large values that a naive one-pass variance gets wrong; the expected
    // value is the exact variance of these doubles (computed with rationals).
    assert_eq!(
        val("var([1000000000.1, 1000000000.2, 1000000000.3])"),
        "0.00999999284744509"
    );
}

#[test]
fn summary_errors_are_e0407() {
    rt_err("let v: Vec<Float> = []\nprint(mean(v))", "E0407");
    rt_err("print(mean([na], na_rm = true))", "E0407");
    rt_err("let v: Vec<Int> = []\nprint(median(v))", "E0407");
    rt_err("let v: Vec<Int> = []\nprint(min(v))", "E0407");
    rt_err("let v: Vec<Int> = []\nprint(range(v))", "E0407");
    rt_err("fn f(x) { sum(x) }\nf([\"a\"])", "E0405");
}

#[test]
fn seq_and_push_functions() {
    assert_eq!(val("seq(1, 5)"), "[1, 2, 3, 4, 5]");
    assert_eq!(val("seq(0, 1, by = 0.25)"), "[0.0, 0.25, 0.5, 0.75, 1.0]");
    assert_eq!(val("seq(10, 1, by = -3)"), "[10, 7, 4, 1]");
    assert_eq!(val("seq(0, 1, by = 0.1)"), "[0.0, 0.1, 0.2, 0.30000000000000004, 0.4, 0.5, 0.6000000000000001, 0.7000000000000001, 0.8, 0.9, 1.0]");
    assert_eq!(val("seq(3, 3)"), "[3]");
    assert_eq!(val("typeof(seq(1, 2.0))"), "\"Vec<Float>\"");
    rt_err("print(seq(1, 5, by = 0))", "E0407");
    rt_err("print(seq(1, 5, by = -1))", "E0407");
    rt_err("print(seq(0.0, 1.0, by = -0.5))", "E0407");
    assert_eq!(val("push([1.0], 2)"), "[1.0, 2.0]");
    assert_eq!(val("push([], \"a\")"), "[\"a\"]");
    rt_err("fn f(x) { push([1], x) }\nf(\"s\")", "E0405");
}

// ----- whole programs -------------------------------------------------------------------

#[test]
fn spec_examples_from_sections_2_and_4() {
    let src = "#!/usr/bin/env sammet\n# mean of squares\nfn mean_sq(x: Vec<Float>) -> Float {\n    mean(x * x)\n}\n\nprint(mean_sq([1.0, 2.0, 3.0]))     # -> 4.666666666666667\n";
    assert_eq!(out(src), "4.666666666666667\n");
    assert_eq!(
        out("print(mean_sq([1, 2, 3]))\nfn mean_sq(x: Vec<Float>) -> Float { mean(x * x) }"),
        "4.666666666666667\n"
    );
    assert_eq!(
        out("let y = {\n    let a = 2\n    let b = 3\n    a * b\n}\nprint(y)"),
        "6\n"
    );
    assert_eq!(
        out("let v = [10, 20, 30]\nprint(v[0])\nprint(v[2])"),
        "10\n30\n"
    );
    assert_eq!(out("print(sum([1, na, 3], na_rm = true))"), "4\n");
}

#[test]
fn worked_example_from_appendix_b() {
    let src = include_str!("../../../examples/random_walk.sam");
    let expected = "\
steps: 1000
mean position: 20.86
spread: 11.24
range: [-12.0, 45.0]
[24.2, na, 30.8, 19.6]
na
12.43
[true, false, true, true]
15.4
";
    assert_eq!(out(src), expected);
}

#[test]
fn runtime_errors_in_nested_calls_carry_a_trace() {
    let src = "fn inner(v) { v[3] }\nfn outer(v) { inner(v) }\nlet x = [1]\nouter(x)";
    let d = rt_err(src, "E0401");
    let names: Vec<&str> = d.trace().iter().map(|t| t.function.as_str()).collect();
    assert_eq!(names, vec!["inner", "outer"]);
    let mut map = SourceMap::new();
    map.add("sim.sam", src);
    let text = d.render(&map);
    assert!(text.starts_with(
        "error[E0401] RuntimeError: index 3 is out of bounds for a vector of length 1\n  --> sim.sam:1:15\n"
    ), "{text}");
    assert!(
        text.contains(
            "note: called from `inner` at sim.sam:2:15\nnote: called from `outer` at sim.sam:4:1\n"
        ),
        "{text}"
    );
}

#[test]
fn globals_persist_between_programs() {
    let buf = Buf::default();
    let mut interp = Interpreter::new(Box::new(buf.clone()));
    let mut checker = Checker::new();
    for (i, src) in [
        "let mut total = 1",
        "fn double(x) { x * 2 }",
        "total = double(total) + 1",
        "total",
    ]
    .iter()
    .enumerate()
    {
        let p = parse_source(i as u32, src).unwrap();
        checker.check_program(&p).unwrap();
        let v = interp.run_program(&p).unwrap();
        if i == 3 {
            assert_eq!(v.repr(), "3");
        }
    }
}

// ----- stage 2: data frames, tidy verbs, stats, lm and rng ------------------

fn assert_close(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{label}: expected {expected}, got {actual} (diff = {})",
        (actual - expected).abs()
    );
}

fn eval_val(src: &str) -> Value {
    match run(src).1 {
        Ok(v) => v,
        Err(d) => panic!("run failed for {src:?}: {d}"),
    }
}

fn as_float(v: &Value) -> f64 {
    match v {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        other => panic!("expected Float, got {other:?}"),
    }
}

#[test]
fn data_frame_construction_inspection_and_access() {
    let src = "
        let df = data_frame(
            species = [\"oak\", \"pine\", \"birch\"],
            height = [12.5, 18.0, na],
            age = [20, 35, 15],
        )
        [nrow(df), ncol(df)]
    ";
    assert_eq!(val(src), "[3, 3]");
    assert_eq!(
        val("
            let df = data_frame(a = [1, 2], b = [3.0, 4.0])
            names(df)
        "),
        "[\"a\", \"b\"]"
    );
    assert_eq!(
        val("
            let df = data_frame(a = [1, 2, 3], b = [\"x\", \"y\", \"z\"])
            df.a
        "),
        "[1, 2, 3]"
    );
    assert_eq!(
        val("
            let df = data_frame(a = [1, 2, 3], b = [\"x\", \"y\", \"z\"])
            df[\"b\"]
        "),
        "[\"x\", \"y\", \"z\"]"
    );
    assert_eq!(
        val("
            let df = data_frame(x = 1..10)
            head(df).x
        "),
        "[1, 2, 3, 4, 5, 6]"
    );
    assert_eq!(
        val("
            let df = data_frame(x = 1..10)
            tail(df, 3).x
        "),
        "[7, 8, 9]"
    );
    assert_eq!(
        val("
            let df = data_frame(x = 1..10)
            head(df, 2).x
        "),
        "[1, 2]"
    );

    let d = rt_err(
        "let df = data_frame(\n    a = [1, 2],\n    b = [1, 2, 3]\n)",
        "E0404",
    );
    assert_eq!((d.span.line, d.span.col), (1, 10));

    let d = rt_err("let df = data_frame(a = [1])\ndf.missing", "E0407");
    assert_eq!((d.span.line, d.span.col), (2, 4));
}

#[test]
fn data_frame_display_aligns_and_truncates() {
    let small = out("
        let df = data_frame(species = [\"oak\", \"pine\"], height = [12.5, 18.0])
        print(df)
    ");
    assert!(small.contains("# DataFrame: 2 x 2"), "{small}");
    assert!(small.contains("species"), "{small}");
    assert!(small.contains("height"), "{small}");
    assert!(small.contains("oak"), "{small}");
    assert!(small.contains("12.5"), "{small}");

    let big = out("
        let df = data_frame(id = 1..26)
        print(df)
    ");
    assert!(big.contains("# DataFrame: 25 x 1"), "{big}");
    assert!(big.contains("... (5 more rows)"), "{big}");
}

#[test]
fn csv_round_trip_and_errors() {
    let dir = std::env::temp_dir().join(format!("sammet-vm-csv-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("trees.csv");
    let path_str = path.to_string_lossy().replace('\\', "/");

    let script = format!(
        "
        let df = data_frame(
            id = [1, 2, 3],
            height = [12.5, na, 18.25],
            tall = [false, true, na],
            label = [\"oak\", \"pine, tall\", na],
        )
        write_csv(df, \"{path_str}\")
        let back = read_csv(\"{path_str}\")
        back
        "
    );
    let back = eval_val(&script);
    let Value::DataFrame(df) = back else {
        panic!("expected DataFrame");
    };
    assert_eq!(df.nrows, 3);
    assert_eq!(df.names(), vec!["id", "height", "tall", "label"]);
    assert_eq!(df.col_as_vec_value("id").unwrap().repr(), "[1, 2, 3]");
    assert_eq!(
        df.col_as_vec_value("height").unwrap().repr(),
        "[12.5, na, 18.25]"
    );
    assert_eq!(
        df.col_as_vec_value("tall").unwrap().repr(),
        "[false, true, na]"
    );
    assert_eq!(
        df.col_as_vec_value("label").unwrap().repr(),
        "[\"oak\", \"pine, tall\", na]"
    );

    // Also parse explicit `na` and `NA` cells.
    let na_path = dir.join("explicit_na.csv");
    std::fs::write(&na_path, "a,b\n1,na\nNA,2.5\n3,\n").unwrap();
    let na_path_str = na_path.to_string_lossy().replace('\\', "/");
    assert_eq!(val(&format!("read_csv(\"{na_path_str}\").a")), "[1, na, 3]");
    assert_eq!(
        val(&format!("read_csv(\"{na_path_str}\").b")),
        "[na, 2.5, na]"
    );

    // Missing file error carries line and column.
    let missing = dir.join("does_not_exist.csv");
    let missing_str = missing.to_string_lossy().replace('\\', "/");
    let d = rt_err(&format!("let x = 1\nread_csv(\"{missing_str}\")"), "E0407");
    assert_eq!((d.span.line, d.span.col), (2, 1));

    // Malformed ragged CSV error.
    let bad_path = dir.join("ragged.csv");
    std::fs::write(&bad_path, "a,b\n1,2\n3\n").unwrap();
    let bad_str = bad_path.to_string_lossy().replace('\\', "/");
    let d = rt_err(&format!("read_csv(\"{bad_str}\")"), "E0407");
    assert!(d.message.contains("malformed CSV row 3"), "{}", d.message);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tidy_pipeline_verbs() {
    // filter drops false and na, sees outer scope, rejects non-Bool with line/col.
    assert_eq!(
        val("
            let thr = 10.0
            let df = data_frame(name = [\"a\", \"b\", \"c\", \"d\"], h = [5.0, 12.0, na, 20.0])
            df |> filter(h > thr) |> select(name) |> names()
        "),
        "[\"name\"]"
    );
    assert_eq!(
        val("
            let thr = 10.0
            let df = data_frame(name = [\"a\", \"b\", \"c\", \"d\"], h = [5.0, 12.0, na, 20.0])
            (df |> filter(h > thr)).name
        "),
        "[\"b\", \"d\"]"
    );
    let d = rt_err(
        "let df = data_frame(x = [1, 2])\nlet bad = 1\nfilter(df, bad)",
        "E0405",
    );
    assert_eq!((d.span.line, d.span.col), (3, 12));

    // mutate: column-wise, scalar broadcast, chaining earlier args, overwrite existing.
    let m = eval_val(
        "
        let df = data_frame(height = [10.0, 20.0, 30.0], diam = [2.0, 4.0, 5.0])
        df |> mutate(
            centered = height - mean(height, na_rm = true),
            ratio = height / diam,
            double_ratio = ratio * 2,
            tag = \"tree\",
            diam = diam * 10,
        )
    ",
    );
    let Value::DataFrame(mdf) = m else {
        panic!("expected DataFrame");
    };
    assert_eq!(
        mdf.col_as_vec_value("centered").unwrap().repr(),
        "[-10.0, 0.0, 10.0]"
    );
    assert_eq!(
        mdf.col_as_vec_value("ratio").unwrap().repr(),
        "[5.0, 5.0, 6.0]"
    );
    assert_eq!(
        mdf.col_as_vec_value("double_ratio").unwrap().repr(),
        "[10.0, 10.0, 12.0]"
    );
    assert_eq!(
        mdf.col_as_vec_value("tag").unwrap().repr(),
        "[\"tree\", \"tree\", \"tree\"]"
    );
    assert_eq!(
        mdf.col_as_vec_value("diam").unwrap().repr(),
        "[20.0, 40.0, 50.0]"
    );

    // select with bare identifiers and strings preserves order.
    assert_eq!(
        val("
            let df = data_frame(a = [1], b = [2], c = [3])
            names(df |> select(c, \"a\"))
        "),
        "[\"c\", \"a\"]"
    );

    // arrange ascending and descending, with `na` always placed last.
    assert_eq!(
        val("
            let df = data_frame(x = [3.0, na, 1.0, 2.0])
            (df |> arrange(x)).x
        "),
        "[1.0, 2.0, 3.0, na]"
    );
    assert_eq!(
        val("
            let df = data_frame(x = [3.0, na, 1.0, 2.0])
            (df |> arrange(x, desc = true)).x
        "),
        "[3.0, 2.0, 1.0, na]"
    );

    // group_by + summarise + count() preserves order of first appearance.
    let g = eval_val(
        "
        let trees = data_frame(
            species = [\"pine\", \"oak\", \"pine\", \"oak\", \"pine\"],
            height = [20.0, 10.0, 24.0, 14.0, 16.0],
        )
        trees
            |> group_by(species)
            |> summarise(mean_h = mean(height), n = count())
    ",
    );
    let Value::DataFrame(gdf) = g else {
        panic!("expected DataFrame");
    };
    assert_eq!(
        gdf.col_as_vec_value("species").unwrap().repr(),
        "[\"pine\", \"oak\"]"
    );
    assert_eq!(
        gdf.col_as_vec_value("mean_h").unwrap().repr(),
        "[20.0, 12.0]"
    );
    assert_eq!(gdf.col_as_vec_value("n").unwrap().repr(), "[3, 2]");

    // summarize alias works ungrouped too.
    assert_eq!(
        val("
            let df = data_frame(x = [1, 2, 3, 4])
            (df |> summarize(total = sum(x), n = count())).total
        "),
        "[10]"
    );

    // inner_join and left_join with duplicate column suffixing (_x / _y).
    let ij = eval_val("
        let a = data_frame(id = [1, 2, 3], val = [10, 20, 30])
        let b = data_frame(id = [2, 3, 4], val = [200, 300, 400], label = [\"two\", \"three\", \"four\"])
        inner_join(a, b, by = \"id\")
    ");
    let Value::DataFrame(ijdf) = ij else {
        panic!("expected DataFrame");
    };
    assert_eq!(ijdf.names(), vec!["id", "val_x", "val_y", "label"]);
    assert_eq!(ijdf.col_as_vec_value("id").unwrap().repr(), "[2, 3]");
    assert_eq!(ijdf.col_as_vec_value("val_x").unwrap().repr(), "[20, 30]");
    assert_eq!(ijdf.col_as_vec_value("val_y").unwrap().repr(), "[200, 300]");

    let lj = eval_val("
        let a = data_frame(id = [1, 2, 3], val = [10, 20, 30])
        let b = data_frame(id = [2, 3, 4], val = [200, 300, 400], label = [\"two\", \"three\", \"four\"])
        left_join(a, b, by = \"id\")
    ");
    let Value::DataFrame(ljdf) = lj else {
        panic!("expected DataFrame");
    };
    assert_eq!(ljdf.col_as_vec_value("id").unwrap().repr(), "[1, 2, 3]");
    assert_eq!(
        ljdf.col_as_vec_value("val_y").unwrap().repr(),
        "[na, 200, 300]"
    );
    assert_eq!(
        ljdf.col_as_vec_value("label").unwrap().repr(),
        "[na, \"two\", \"three\"]"
    );
}

#[test]
fn quantile_cov_and_cor_match_reference_values() {
    // R Type 7 on [1, 2, 4, 8]:
    // p = 0.0 -> 1.0, p = 0.25 -> 1.75, p = 0.5 -> 3.0, p = 0.75 -> 5.0, p = 1.0 -> 8.0
    assert_close(
        as_float(&eval_val("quantile([8, 1, 4, 2], 0.25)")),
        1.75,
        1e-12,
        "q25",
    );
    let qs = eval_val("quantile([8, 1, 4, 2], [0.0, 0.25, 0.5, 0.75, 1.0])");
    assert_eq!(qs.repr(), "[1.0, 1.75, 3.0, 5.0, 8.0]");

    // R Type 7 on 1..=10 at p = 0.1, 0.3, 0.9:
    // h = 9 * p -> 0.9 => 1.9, 2.7 => 3.7, 8.1 => 9.1
    let qs2 = eval_val("quantile(seq(1, 10), [0.1, 0.3, 0.9])");
    let Value::Vec(qv) = qs2 else {
        panic!("expected Vec");
    };
    assert_close(as_float(&qv.items[0]), 1.9, 1e-12, "q10");
    assert_close(as_float(&qv.items[1]), 3.7, 1e-12, "q30");
    assert_close(as_float(&qv.items[2]), 9.1, 1e-12, "q90");

    // NA handling for quantile.
    assert_eq!(val("quantile([1.0, na, 3.0], 0.5)"), "na");
    assert_close(
        as_float(&eval_val("quantile([1.0, na, 3.0], 0.5, na_rm = true)")),
        2.0,
        1e-12,
        "quantile na_rm",
    );
    rt_err("quantile([1.0, 2.0], 1.5)", "E0407");
    rt_err("quantile([1.0, 2.0], -0.1)", "E0407");
    rt_err("quantile([na], 0.5, na_rm = true)", "E0407");

    // cov and cor against exact values:
    // x = [1, 2, 3, 4, 5], y = [2, 4, 5, 4, 5]
    // mean(x)=3, mean(y)=4, sxy=6, sxx=10, syy=6
    // cov = 6/4 = 1.5, cor = 6/sqrt(60) = 0.7745966692414834
    assert_close(
        as_float(&eval_val("cov([1, 2, 3, 4, 5], [2, 4, 5, 4, 5])")),
        1.5,
        1e-12,
        "cov",
    );
    assert_close(
        as_float(&eval_val("cor([1, 2, 3, 4, 5], [2, 4, 5, 4, 5])")),
        0.774_596_669_241_483_4,
        1e-12,
        "cor",
    );
    // Pairwise complete with na_rm = true drops rows with na in either vector.
    assert_eq!(val("cov([1, na, 3], [1, 2, 3])"), "na");
    assert_eq!(val("cor([1, 2, na], [1, 2, 3])"), "na");
    assert_close(
        as_float(&eval_val(
            "cov([1, na, 2, 3, 4, 5], [2, 99, 4, 5, 4, 5], na_rm = true)",
        )),
        1.5,
        1e-12,
        "cov na_rm",
    );
    assert_close(
        as_float(&eval_val(
            "cor([1, na, 2, 3, 4, 5], [2, 99, 4, 5, 4, 5], na_rm = true)",
        )),
        0.774_596_669_241_483_4,
        1e-12,
        "cor na_rm",
    );
    rt_err("cov([1, 2], [1, 2, 3])", "E0404");
    rt_err("cor([1, 1, 1], [1, 2, 3])", "E0407");
    rt_err("cov([1], [2])", "E0407");
}

#[test]
fn lm_matches_anscombe_quartet_i_and_multivariate_cases() {
    // Anscombe's Quartet I published reference values:
    // intercept = 3.0000909, slope = 0.5000909, R^2 = 0.6665425,
    // SE(slope) = 0.1179055, sigma = 1.2366033, df_residual = 9, n = 11.
    let fit = eval_val(
        "
        let anscombe = data_frame(
            x = [10.0, 8.0, 13.0, 9.0, 11.0, 14.0, 6.0, 4.0, 12.0, 7.0, 5.0],
            y = [8.04, 6.95, 7.58, 8.81, 8.33, 9.96, 7.24, 4.26, 10.84, 4.82, 5.68],
        )
        lm(y ~ x, data = anscombe)
    ",
    );
    let Value::Record(rec) = fit else {
        panic!("expected Record");
    };
    let Value::Record(coefs) = rec.get("coefficients").unwrap() else {
        panic!("expected coefficients Record");
    };
    let Value::Record(ses) = rec.get("std_errors").unwrap() else {
        panic!("expected std_errors Record");
    };
    let Value::Record(tvals) = rec.get("t_values").unwrap() else {
        panic!("expected t_values Record");
    };
    assert_close(
        as_float(coefs.get("(Intercept)").unwrap()),
        3.000_090_9,
        1e-6,
        "intercept",
    );
    assert_close(
        as_float(coefs.get("x").unwrap()),
        0.500_090_9,
        1e-6,
        "slope",
    );
    assert_close(
        as_float(ses.get("x").unwrap()),
        0.117_905_5,
        1e-6,
        "se(slope)",
    );
    assert_close(
        as_float(ses.get("(Intercept)").unwrap()),
        1.124_746_8,
        1e-6,
        "se(intercept)",
    );
    assert_close(
        as_float(tvals.get("x").unwrap()),
        0.500_090_9 / 0.117_905_5,
        1e-4,
        "t(slope)",
    );
    assert_close(
        as_float(rec.get("r_squared").unwrap()),
        0.666_542_5,
        1e-6,
        "r_squared",
    );
    assert_close(
        as_float(rec.get("adj_r_squared").unwrap()),
        0.629_491_6,
        1e-6,
        "adj_r_squared",
    );
    assert_close(
        as_float(rec.get("sigma").unwrap()),
        1.236_603_3,
        1e-6,
        "sigma",
    );
    assert_eq!(rec.get("df_residual").unwrap().repr(), "9");
    assert_eq!(rec.get("n").unwrap().repr(), "11");

    // Verify chained member and string index access syntax works directly.
    assert_close(
        as_float(&eval_val(
            "
            let anscombe = data_frame(
                x = [10.0, 8.0, 13.0, 9.0, 11.0, 14.0, 6.0, 4.0, 12.0, 7.0, 5.0],
                y = [8.04, 6.95, 7.58, 8.81, 8.33, 9.96, 7.24, 4.26, 10.84, 4.82, 5.68],
            )
            let fit = lm(y ~ x, data = anscombe)
            fit.coefficients[\"x\"]
        ",
        )),
        0.500_090_9,
        1e-6,
        "fit.coefficients[\"x\"]",
    );

    // Multi-predictor OLS with an `na` row dropped: y = 2 + 3*x1 - 1.5*x2 (exact fit).
    let mfit = eval_val(
        "
        let df = data_frame(
            x1 = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            x2 = [2.0, 1.0, 4.0, 2.0, 5.0, na],
            y  = [2.0, 6.5, 5.0, 11.0, 9.5, 100.0],
        )
        let fit = lm(y ~ x1 + x2, data = df)
        fit
    ",
    );
    let Value::Record(mrec) = mfit else {
        panic!("expected Record");
    };
    let Value::Record(mcoefs) = mrec.get("coefficients").unwrap() else {
        panic!("expected coefficients Record");
    };
    assert_eq!(mrec.get("n").unwrap().repr(), "5");
    assert_eq!(mrec.get("df_residual").unwrap().repr(), "2");
    assert_close(
        as_float(mcoefs.get("(Intercept)").unwrap()),
        2.0,
        1e-10,
        "multi intercept",
    );
    assert_close(as_float(mcoefs.get("x1").unwrap()), 3.0, 1e-10, "multi x1");
    assert_close(as_float(mcoefs.get("x2").unwrap()), -1.5, 1e-10, "multi x2");
    assert_close(
        as_float(mrec.get("r_squared").unwrap()),
        1.0,
        1e-10,
        "multi r2",
    );

    // Categorical predictor dummy coding (alphabetically first level "birch" is reference).
    let cfit = eval_val(
        "
        let df = data_frame(
            species = [\"pine\", \"birch\", \"oak\", \"birch\", \"oak\", \"pine\"],
            x = [1.0, 1.0, 2.0, 3.0, 1.0, 2.0],
            y = [10.0, 4.0, 8.0, 8.0, 6.0, 12.0],
        )
        lm(y ~ x + species, data = df)
    ",
    );
    // True model: y = 2 + 2*x + 2*(oak) + 6*(pine)
    let Value::Record(crec) = cfit else {
        panic!("expected Record");
    };
    let Value::Record(ccoefs) = crec.get("coefficients").unwrap() else {
        panic!("expected coefficients Record");
    };
    assert_close(
        as_float(ccoefs.get("(Intercept)").unwrap()),
        2.0,
        1e-10,
        "cat intercept",
    );
    assert_close(as_float(ccoefs.get("x").unwrap()), 2.0, 1e-10, "cat x");
    assert_close(
        as_float(ccoefs.get("species_oak").unwrap()),
        2.0,
        1e-10,
        "cat oak",
    );
    assert_close(
        as_float(ccoefs.get("species_pine").unwrap()),
        6.0,
        1e-10,
        "cat pine",
    );
    assert_close(
        as_float(crec.get("r_squared").unwrap()),
        1.0,
        1e-10,
        "cat r2",
    );

    // Rank-deficient and insufficient-observation errors.
    rt_err(
        "let df = data_frame(x1 = [1.0, 2.0, 3.0, 4.0], x2 = [2.0, 4.0, 6.0, 8.0], y = [1.0, 2.0, 3.0, 4.0])\nlm(y ~ x1 + x2, data = df)",
        "E0407",
    );
    rt_err(
        "let df = data_frame(x = [1.0, 2.0], y = [3.0, 5.0])\nlm(y ~ x, data = df)",
        "E0407",
    );
}

#[test]
fn seeded_rng_is_deterministic() {
    assert_eq!(val("runif(5, seed = 42)"), val("runif(5, seed = 42)"));
    assert_ne!(val("runif(5, seed = 42)"), val("runif(5, seed = 99)"));

    assert_eq!(val("rnorm(5, seed = 42)"), val("rnorm(5, seed = 42)"));
    assert_ne!(val("rnorm(5, seed = 42)"), val("rnorm(5, seed = 99)"));

    assert_eq!(
        val("sample(1..10, 5, seed = 7)"),
        val("sample(1..10, 5, seed = 7)")
    );
    assert_ne!(
        val("sample(1..10, 5, seed = 7)"),
        val("sample(1..10, 5, seed = 8)")
    );

    // Check runif bounds and sample with replacement.
    let u = eval_val("runif(200, min = -2.0, max = 5.0, seed = 123)");
    let Value::Vec(uv) = u else {
        panic!("expected Vec");
    };
    assert_eq!(uv.items.len(), 200);
    for item in &uv.items {
        let x = as_float(item);
        assert!((-2.0..5.0).contains(&x), "out of bounds: {x}");
    }

    // Check rnorm mean/sd reasonably close for n = 2000.
    assert_close(
        as_float(&eval_val(
            "mean(rnorm(2000, mean = 10.0, sd = 2.0, seed = 42))",
        )),
        10.0,
        0.2,
        "rnorm mean",
    );
    assert_close(
        as_float(&eval_val(
            "sd(rnorm(2000, mean = 10.0, sd = 2.0, seed = 42))",
        )),
        2.0,
        0.2,
        "rnorm sd",
    );

    // Sampling with replacement allows n > length(x); without replacement errors.
    let s = eval_val("sample([\"a\", \"b\", \"c\"], 10, replace = true, seed = 1)");
    let Value::Vec(sv) = s else {
        panic!("expected Vec");
    };
    assert_eq!(sv.items.len(), 10);
    rt_err("sample([1, 2, 3], 4, replace = false, seed = 1)", "E0407");
}
