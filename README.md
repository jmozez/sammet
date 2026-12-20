# sammet

sammet is a programming language for statistics, mathematics and engineering computation, built for both humans and AI. Its syntax is designed to feel familiar to R and Rust users: R's formulas, pipe (`|>`) and tidy data verbs, together with Rust's `let`, `fn`, type annotations and blocks.

sammet is a language in its own right, with its own syntax and its own command-line tool. It is **not an R package**, and it does not need R or Python installed.

> **Status:** sammet is in active early development. Nothing described below is implemented yet, and the syntax is not final.

## The name

sammet is named after [Jean Sammet](https://en.wikipedia.org/wiki/Jean_E._Sammet), who helped create COBOL and wrote an early history of programming languages.

## Speed goal

The goal, stated honestly:

- **Rust-level speed on heavy computation.** sammet's engine is written in Rust, built-in operations run as compiled Rust kernels, and hot numeric code is compiled to native code.
- **Much faster than R and Python** on heavy statistics, data and numeric work.
- **Easier than Rust.** No ownership, borrowing or lifetimes to manage, built-in data frames, formulas, units and statistics, and no compiler setup.

sammet does not aim to beat Rust itself. Benchmarks will compare against Rust, R and Python directly and report the results as they are.

## A taste of the syntax (illustrative, not implemented)

```sammet
let trees = read_parquet("trees.parquet")

let summary = trees
    |> filter(height != na)
    |> group_by(species)
    |> summarise(mean_height = mean(height), n = count())

let fit = lm(height ~ diameter + species, data = trees, seed = 42)
print(fit.coefficients)

# symbolic maths
let f = expr("x^3 - 2*x + 1")
print(simplify(diff(f, x)))          # 3*x^2 - 2

# units
let g = 9.81 [m/s^2]
```

## Planned features

- **Standalone CLI and REPL.** A single `sammet` command runs programs (`sammet program.smt`), starts an interactive REPL, checks programs without running them (`sammet check`) and formats code (`sammet fmt`).
- **Typed IR.** Names, types, shapes and units are checked before code runs. Programs compile to a typed intermediate representation, which can also be written as a typed plan (JSON) for tools and reproducibility records.
- **Bytecode VM plus Cranelift JIT.** A bytecode virtual machine gives fast startup and a responsive REPL; typed numeric functions and loops are compiled to native code with [Cranelift](https://cranelift.dev/), built into the binary.
- **Symbolic maths via Alkahest.** Simplification, differentiation, integration, equation solving and more through [Alkahest](https://github.com/alkahest-cas/alkahest), with important results checked by substituting them back.
- **MCP server for AI tools.** `sammet mcp` lets AI assistants such as Claude, ChatGPT and Gemini check and run sammet programs and read structured results and errors.
- **Prebuilt binaries.** One self-contained `sammet` binary for Windows, macOS and Linux, so users never need to compile anything.
- **Supercomputing support.** Many cores on one machine and Slurm batch and array jobs first; multiple nodes (MPI) and GPUs later.

## Documentation

- [Design plan](docs/design-plan.md): the full design, covering syntax, engine, AI access, installation, supercomputing, benchmarks and risks.
- [Architecture diagram](docs/sammet-architecture.png)

![sammet architecture](docs/sammet-architecture.png)

## Licence

The licence is to be decided.

## Author

sammet is developed by [jmozez](https://github.com/jmozez).
