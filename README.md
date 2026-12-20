# sammet

sammet is a programming language for statistics, mathematics and engineering computation, built for both humans and AI. Its syntax is designed to feel familiar to R and Rust users: R's formulas, pipe (`|>`) and tidy data verbs, together with Rust's `let`, `fn`, type annotations and blocks.

sammet is a language in its own right, with its own syntax and its own command-line tool. It is **not an R package**, and it does not need R or Python installed.

> **Status:** Stages 1 and 2 are implemented. The lexer, parser, static checker, interpreter (VM), command-line tool, REPL, data frames (pure-Rust columnar backend with CSV I/O), tidy pipe verbs, descriptive statistics (`quantile`, `cov`, `cor`), linear regression (`lm` with formulas) and deterministic seeded sampling (`runif`, `rnorm`, `sample`) work today, as described in the [language specification](docs/language-spec.md). Still planned: Polars and Parquet, the Cranelift JIT, Alkahest symbolic maths, dimensional unit checking, the MCP server, prebuilt binaries and supercomputing support. The syntax is not final.

## The name

sammet is named after [Jean Sammet](https://en.wikipedia.org/wiki/Jean_E._Sammet), who helped create COBOL and wrote an early history of programming languages.

## Speed goal

The goal, stated honestly:

- **Rust-level speed on heavy computation.** sammet's engine is written in Rust, built-in operations run as compiled Rust kernels, and hot numeric code is compiled to native code.
- **Much faster than R and Python** on heavy statistics, data and numeric work.
- **Easier than Rust.** No ownership, borrowing or lifetimes to manage, built-in data frames, formulas, units and statistics, and no compiler setup.

sammet does not aim to beat Rust itself. Benchmarks will compare against Rust, R and Python directly and report the results as they are.

## Building and running

sammet is built with a stable Rust toolchain (install it from [rustup.rs](https://rustup.rs/)). From the repository root:

```sh
# build the sammet binary (written to target/debug/sammet)
cargo build

# run a program (both forms do the same thing)
cargo run -- run examples/stats.sam
cargo run -- examples/stats.sam

# check a program for errors without running it
cargo run -- check examples/stats.sam

# start the interactive REPL (type :help for commands, :quit to leave)
cargo run

# run the full test suite
cargo test --workspace
```

Once built, the binary can be called directly, for example `target/debug/sammet run examples/stats.sam`, `target/debug/sammet examples/stats.sam`, `target/debug/sammet check examples/stats.sam`, or `target/debug/sammet` for the REPL (`target\debug\sammet.exe` on Windows). Use `cargo build --release` for an optimised build in `target/release/`.

Exit status is `0` on success, `1` for a runtime error, `2` for a lex, parse or check error, and `64` for a command-line usage error.

## Current working examples

This program runs today with `sammet run`:

```sammet
let heights = [12.4, 15.1, 9.8, 18.2, 14.6, na, 11.3, 16.7, 13.9, 10.5]

print("mean:", round(mean(heights, na_rm = true), 3))   # -> mean: 13.611
print("sd:", round(sd(heights, na_rm = true), 3))       # -> sd: 2.848

fn zscore(x: Vec<Float>) -> Vec<Float> {
    (x - mean(x)) / sd(x)
}

let observed = [12.4, 15.1, 9.8, 18.2]
observed |> zscore() |> round(2) |> print()           # -> [-0.41, 0.34, -1.13, 1.2]
```

Data frames, tidy pipe verbs and linear regression also run today:

```sammet
let trees = read_csv("examples/data/trees.csv")

let summary = trees
    |> filter(height != na)
    |> group_by(species)
    |> summarise(n = count(), mean_height = round(mean(height), 2))
    |> arrange(mean_height, desc = true)

print(summary)
# -> # DataFrame: 3 x 3
# -> species  n  mean_height
# -> -------  -  -----------
# -> pine     5        17.28
# -> spruce   6        15.77
# -> beech    5        13.26

let fit = lm(height ~ diameter + species, data = trees)
print("r_squared:", round(fit.r_squared, 4))             # -> r_squared: 0.9777
print("diameter slope:", round(fit.coefficients.diameter, 2)) # -> diameter slope: 37.64
```

More complete programs are in [examples/](examples/):

- [hello.sam](examples/hello.sam): bindings, strings, arithmetic and `print`
- [stats.sam](examples/stats.sam): descriptive statistics, element-wise arithmetic, missing values, the pipe operator and z-score normalisation
- [fibonacci.sam](examples/fibonacci.sam): functions, recursion, `for` and `while` loops, `if`/`else` and building vectors with `push`
- [physics.sam](examples/physics.sam): a falling object with air drag, integrated step by step with the Euler method and summarised
- [random_walk.sam](examples/random_walk.sam): the worked example from the language specification
- [trees_analysis.sam](examples/trees_analysis.sam): CSV I/O on [examples/data/trees.csv](examples/data/trees.csv), piped tidy verbs (`filter`, `mutate`, `group_by`, `summarise`, `arrange`, `select`, `left_join`), `quantile`, `cov`, `cor` and `lm`
- [regression.sam](examples/regression.sam): deterministic seeded sampling (`runif`, `rnorm`, `sample`), multivariate `lm` and residual diagnostics

See the [language specification](docs/language-spec.md) for the implemented language and the [design plan](docs/design-plan.md) for where sammet is heading.

## A taste of the planned syntax (illustrative, not yet implemented)

```sammet
# Polars and Parquet
let trees = read_parquet("trees.parquet")

# symbolic maths
let f = expr("x^3 - 2*x + 1")
print(simplify(diff(f, x)))          # 3*x^2 - 2

# units
let g = 9.81 [m/s^2]
```

## Planned features

- **Standalone CLI and REPL.** A single `sammet` command runs programs (`sammet program.sam`), starts an interactive REPL, checks programs without running them (`sammet check`) and formats code (`sammet fmt`). Running, checking and the REPL work today; `sammet fmt` is planned.
- **Typed IR.** Names, types, shapes and units are checked before code runs. Programs compile to a typed intermediate representation, which can also be written as a typed plan (JSON) for tools and reproducibility records.
- **Bytecode VM plus Cranelift JIT.** A bytecode virtual machine gives fast startup and a responsive REPL; typed numeric functions and loops are compiled to native code with [Cranelift](https://cranelift.dev/), built into the binary.
- **Symbolic maths via Alkahest.** Simplification, differentiation, integration, equation solving and more through [Alkahest](https://github.com/alkahest-cas/alkahest), with important results checked by substituting them back.
- **MCP server for AI tools.** `sammet mcp` lets AI assistants such as Claude, ChatGPT and Gemini check and run sammet programs and read structured results and errors.
- **Prebuilt binaries.** One self-contained `sammet` binary for Windows, macOS and Linux, so users never need to compile anything.
- **Supercomputing support.** Many cores on one machine and Slurm batch and array jobs first; multiple nodes (MPI) and GPUs later.

## Documentation

- [Language specification](docs/language-spec.md): the grammar, types, error format and standard library for Stages 1 and 2.
- [Design plan](docs/design-plan.md): the full design, covering syntax, engine, AI access, installation, supercomputing, benchmarks and risks.
- [Architecture diagram](docs/sammet-architecture.png)

![sammet architecture](docs/sammet-architecture.png)

## Licence

sammet is dual-licenced under either the [MIT licence](LICENSE-MIT) or the [Apache Licence, Version 2.0](LICENSE-APACHE), at your option.

## Author

sammet is developed by [jmozez](https://github.com/jmozez).
