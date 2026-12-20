//! End-to-end tests of the `sammet` binary.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn sammet() -> Command {
    Command::new(env!("CARGO_BIN_EXE_sammet"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn example(name: &str) -> PathBuf {
    repo_root().join("examples").join(name)
}

/// Writes `src` to a fresh temporary file and returns its path.
fn temp_program(tag: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sammet-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{tag}.sam"));
    std::fs::write(&path, src).unwrap();
    path
}

fn with_stdin(mut cmd: Command, input: &str) -> Output {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn version_flags() {
    for flag in ["--version", "-V"] {
        let o = sammet().arg(flag).output().unwrap();
        assert!(o.status.success());
        assert_eq!(
            text(&o.stdout),
            format!("sammet {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn help_flags() {
    for flag in ["--help", "-h"] {
        let o = sammet().arg(flag).output().unwrap();
        assert!(o.status.success());
        let out = text(&o.stdout);
        assert!(out.contains("Usage:"));
        assert!(out.contains("sammet check <file.sam>"));
    }
}

#[test]
fn runs_the_worked_example_both_ways() {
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
    let path = example("random_walk.sam");
    let o = sammet().arg(&path).output().unwrap();
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(text(&o.stdout), expected);
    let o = sammet().arg("run").arg(&path).output().unwrap();
    assert!(o.status.success());
    assert_eq!(text(&o.stdout), expected);
}

#[test]
fn check_reports_ok_without_running() {
    let path = temp_program("check_ok", "print(\"should not print\")\n");
    let o = sammet().arg("check").arg(&path).output().unwrap();
    assert_eq!(o.status.code(), Some(0));
    let out = text(&o.stdout);
    assert!(out.starts_with("OK: "), "{out}");
    assert!(!out.contains("should not print"));
}

#[test]
fn check_errors_exit_2_with_all_diagnostics() {
    let path = temp_program(
        "check_bad",
        "let total = 0\ntotal = 1\nlet m = meen([1.0])\nbreak\n",
    );
    let o = sammet().arg("check").arg(&path).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    let err = text(&o.stderr);
    assert!(err.contains("error[E0302] CheckError: cannot assign to immutable binding `total`"));
    assert!(err.contains(":2:1\n"), "{err}");
    assert!(err.contains("error[E0301] CheckError: unknown name `meen`"));
    assert!(err.contains("help: a built-in function with a similar name exists: `mean`"));
    assert!(err.contains("error[E0303] CheckError: `break` outside a loop"));
    assert!(err.contains("3 errors found"));
    assert!(text(&o.stdout).is_empty());
}

#[test]
fn parse_and_lex_errors_exit_2() {
    let path = temp_program("parse_bad", "let y = (1 + 2\nprint(y)\n");
    let o = sammet().arg(&path).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    let err = text(&o.stderr);
    assert!(
        err.starts_with("error[E0202] ParseError: unclosed `(`\n"),
        "{err}"
    );
    assert!(err.contains(":1:9\n"), "{err}");

    let path = temp_program("lex_bad", "let s = \"open\n");
    let o = sammet().arg("check").arg(&path).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("error[E0103] LexError: unterminated string literal"));

    let dir = std::env::temp_dir().join(format!("sammet-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("utf8.sam");
    std::fs::write(&bin, b"let x = \xff\n").unwrap();
    let o = sammet().arg("check").arg(&bin).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("E0101"));
}

#[test]
fn runtime_errors_exit_1_after_earlier_output() {
    let path = temp_program(
        "runtime_bad",
        "print(\"before\")\nfn f(v) { v[5] }\nprint(f([1, 2]))\n",
    );
    let o = sammet().arg(&path).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(text(&o.stdout), "before\n");
    let err = text(&o.stderr);
    assert!(err.starts_with(
        "error[E0401] RuntimeError: index 5 is out of bounds for a vector of length 2\n"
    ));
    assert!(err.contains("note: called from `f` at "), "{err}");
}

#[test]
fn usage_errors_exit_64() {
    for args in [
        vec!["--bogus"],
        vec!["run"],
        vec!["check"],
        vec!["run", "a.sam", "b.sam"],
        vec!["definitely-missing-file.sam"],
    ] {
        let o = sammet().args(&args).output().unwrap();
        assert_eq!(o.status.code(), Some(64), "{args:?}");
        assert!(text(&o.stderr).starts_with("error: "), "{args:?}");
    }
}

#[test]
fn reads_a_program_from_stdin() {
    let o = with_stdin(
        {
            let mut c = sammet();
            c.arg("-");
            c
        },
        "print(1 + 2)\n",
    );
    assert!(o.status.success());
    assert_eq!(text(&o.stdout), "3\n");
}

#[test]
fn repl_keeps_state_and_prints_values() {
    let input = "let mut v = [1, 2]\nv.push(3)\nv\nfn sq(x) {\n  x * x\n}\nsq(4)\nprint(\"hi\")\nlet s = \"text\"\ns\n:quit\nprint(\"not reached\")\n";
    let o = with_stdin(sammet(), input);
    assert!(o.status.success());
    let out = text(&o.stdout);
    assert!(out.contains("sammet> "));
    assert!(out.contains("[1, 2, 3]\n"), "{out}");
    assert!(out.contains("16\n"), "{out}");
    assert!(out.contains("hi\n"), "{out}");
    assert!(out.contains("\"text\"\n"), "{out}");
    assert!(!out.contains("not reached\n"), "{out}");
}

#[test]
fn repl_reports_errors_and_continues() {
    let input = "nope\nlet v = [1]\nv[3]\n1 +\n2\n:help\n:exit\n";
    let o = with_stdin(sammet(), input);
    assert!(o.status.success());
    let err = text(&o.stderr);
    assert!(
        err.contains("error[E0301] CheckError: unknown name `nope`\n  --> <repl>:1:1"),
        "{err}"
    );
    assert!(err.contains("error[E0401] RuntimeError"), "{err}");
    let out = text(&o.stdout);
    assert!(out.contains("3\n"), "continued input should give 3: {out}");
    assert!(out.contains(":quit, :exit"), "{out}");
}

#[test]
fn repl_handles_end_of_input() {
    let o = with_stdin(sammet(), "let a = 2\na * 21");
    assert!(o.status.success());
    assert!(text(&o.stdout).contains("42\n"));
    let o = with_stdin(sammet(), "");
    assert!(o.status.success());
}

/// Key output lines expected from each example program. Every `.sam` file in
/// `examples/` must appear here, so a new example cannot be added untested.
const EXAMPLE_OUTPUT: &[(&str, &[&str])] = &[
    (
        "hello.sam",
        &[
            "Hello, sammet!",
            "year: 2026 count: 4",
            "a / b = 3.5",
            "a ^ b = 49",
            "circle area: 19.635",
            "characters in Wellington: 10",
            "type of area: Float",
        ],
    ),
    (
        "stats.sam",
        &[
            "mean (missing kept): na",
            "mean: 13.611",
            "median: 13.9",
            "sd: 2.848",
            "var: 8.111",
            "min: 9.8",
            "max: 18.2",
            "sum: 122.5",
            "range: [9.8, 18.2]",
            "observed n: 9",
            "z-scores: [-0.425, 0.523, -1.338, 1.611, 0.347, -0.811, 1.085, 0.101, -1.092]",
            "mean of z: 0.0",
            "sd of z: 1.0",
        ],
    ),
    (
        "fibonacci.sam",
        &[
            "fib_recursive(20): 6765",
            "fib_iterative(50): 12586269025",
            "first 15: [0, 1, 1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377]",
            "sum of first 15: 986",
            "even: 4 odd: 10",
            "golden ratio: 1.618034",
            "first term above one million: index 31 value 1346269",
        ],
    ),
    (
        "physics.sam",
        &[
            "time steps: 3000",
            "terminal velocity (analytic): 42.784 m/s",
            "velocity at 30 s (Euler): 42.784 m/s",
            "distance fallen in 30 s: 1154.3 m",
            "time to 95% of terminal velocity: 7.98 s",
            "sample times: [0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0]",
        ],
    ),
    ("random_walk.sam", &["steps: 1000", "mean position: 20.86"]),
    (
        "trees_analysis.sam",
        &[
            "rows: 18 cols: 5",
            "columns: [\"tree_id\", \"species\", \"site\", \"diameter\", \"height\"]",
            "observed rows: 16",
            "# DataFrame: 3 x 5",
            "pine     5        17.28          0.334        52.4",
            "spruce   6        15.77          0.338        46.8",
            "beech    5        13.26          0.344        39.0",
            "enriched cols: [\"tree_id\", \"species\", \"site\", \"diameter\", \"height\", \"elevation_m\", \"rainfall_mm\"]",
            "height quartiles: [12.7, 14.95, 18.08]",
            "cov(diameter, height): 0.24",
            "cor(diameter, height): 0.8434",
            "r_squared: 0.9777",
        ],
    ),
    (
        "regression.sam",
        &[
            "simulated rows: 100 cols: 3",
            "sample indices: [42, 19, 21, 15, 8]",
            "r_squared: 0.9744",
            "adj_r_squared: 0.9738",
            "sigma: 0.7659",
            "residual sd: 0.7581",
            "residual quartiles: [-0.5651, 0.0692, 0.3968]",
        ],
    ),
];

fn example_files() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "sam"))
        .collect();
    files.sort();
    files
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

#[test]
fn every_example_is_listed_with_expected_output() {
    let found: Vec<String> = example_files().iter().map(|p| file_name(p)).collect();
    for (name, _) in EXAMPLE_OUTPUT {
        assert!(found.iter().any(|f| f == name), "missing example {name}");
    }
    for name in &found {
        assert!(
            EXAMPLE_OUTPUT.iter().any(|(n, _)| n == name),
            "example {name} has no expected output in EXAMPLE_OUTPUT"
        );
    }
}

#[test]
fn every_example_passes_check() {
    let root = repo_root();
    for path in example_files() {
        let name = file_name(&path);
        let rel = PathBuf::from("examples").join(&name);
        let o = sammet()
            .current_dir(&root)
            .arg("check")
            .arg(&rel)
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(0), "{name}: {}", text(&o.stderr));
        assert!(text(&o.stdout).starts_with("OK: "), "{name}");
        assert!(text(&o.stderr).is_empty(), "{name}: {}", text(&o.stderr));
    }
}

#[test]
fn every_example_runs_with_expected_output() {
    let root = repo_root();
    for path in example_files() {
        let name = file_name(&path);
        let rel = PathBuf::from("examples").join(&name);
        let expected = EXAMPLE_OUTPUT
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, lines)| *lines)
            .unwrap_or(&[]);
        for args in [vec!["run"], vec![]] {
            let o = sammet()
                .current_dir(&root)
                .args(&args)
                .arg(&rel)
                .output()
                .unwrap();
            assert_eq!(o.status.code(), Some(0), "{name}: {}", text(&o.stderr));
            assert!(text(&o.stderr).is_empty(), "{name}: {}", text(&o.stderr));
            let out = text(&o.stdout);
            let lines: Vec<&str> = out.lines().collect();
            for want in expected {
                assert!(
                    lines.contains(want),
                    "{name} ({args:?}): missing line `{want}` in output:\n{out}"
                );
            }
        }
    }
}
