# sammet design plan: a programming language for statistics, mathematics and engineering, built for humans and AI, ready for supercomputing

Written on 20 Dec 2026 by jmozez. This replaces the earlier R++ plan, which described an R package built on a Rust engine. **Plan only:** when this plan was written, no language code had been written. Nothing was benchmarked. Every speed statement below is a design goal or an **estimate**, and must be measured before it is relied on.

## Design decisions and requests from jmozez

From the earlier design notes:

- It should be built from R plus Rust ideas, and be faster and better than R.
- It must be usable by AI (Claude, ChatGPT, Gemini and others) for statistics, mathematics and engineering, and usable in supercomputing.
- R and Rust users must find the syntax familiar and easy.
- It must avoid the compilation problems R users face with packages, and be versatile and efficient. jmozez called it a "new programming language".

From the naming and design discussion on 20 Dec 2026:

- **Name:** sammet, chosen by jmozez (briefly shenkuo before that).
- "A standalone command line too."
- "No sammet must be a programming language."
- "Its a stats, math and engineering with AI tool with its own syntax language that humans and Ai will understand and use and it must be easy and faster than rust!!!"
- Symbolic maths library: Alkahest was chosen (section 6). **Yes** to updating the plan to describe sammet this way.

## Decisions already made

| Topic | Decision |
|---|---|
| **Name** | **sammet**, after Jean Sammet, who helped create COBOL and wrote an early history of programming languages. Checked on 20 Dec 2026: free on CRAN, Bioconductor, r-universe, PyPI and crates.io, and no GitHub repository uses that exact name. |
| **What it is** | **A programming language in its own right**, with its own syntax that people and AI both read, write and use. It is **not an R package**. Connecting to R or Python is an optional extra, not the core (section 9). |
| **How it runs** | A standalone command-line tool, `sammet`, that runs sammet programs and offers an interactive REPL. |
| **Scope** | Statistics, any mathematics, and engineering computation. |
| **Symbolic maths** | **Alkahest** (`alkahest-cas` 3.15.1, Apache-2.0, written in Rust), with checks on important results and a licence review before binaries are shipped (section 6). |
| **Implementation** | Engine written in Rust (section 7). |
| **Installation** | Prebuilt binaries for Windows, macOS and Linux, so users never compile anything (section 10). |

## Summary

- **sammet is a language.** Users write sammet source files (`.sam`) and run them with `sammet program.sam`, or type into the `sammet` REPL. The syntax borrows R's formulas, pipe and tidy data verbs, and Rust's `let`, `fn`, type annotations and blocks, with as few rules as possible so it stays easy.
- **Built for humans and AI.** The language is small and regular, types and units are checked before code runs, and errors are structured. The same program can be represented as a typed plan (JSON), which AI tools can produce and check. A built-in MCP server (`sammet mcp`) lets Claude, ChatGPT, Gemini and others run sammet programs, check them and read results.
- **Speed, honestly.** A language cannot realistically run faster than Rust, which already compiles to native machine code. sammet's engine is written in Rust, and hot numeric code is compiled to native code by a built-in compiler, so heavy computation can reach **Rust-level speed**. That makes it much faster than R and Python on heavy statistics, maths and engineering work, while being far easier to write than Rust. This plan does not claim sammet beats Rust.
- **Symbolic maths** through Alkahest: simplification, differentiation, integration, equation solving, Gröbner bases, units, ODE and PDE solvers, and native and GPU code generation. Because Alkahest is in beta and can occasionally return a wrong answer without warning, sammet checks important symbolic results by substituting them back and keeping derivation logs.
- **No compilation for users.** One prebuilt `sammet` binary per platform for Windows, macOS (Intel and Apple Silicon) and Linux. Users never need Rust, cargo, Rtools, Xcode tools or system libraries.
- **Supercomputing.** Many cores on one machine and Slurm batch and array jobs early; multiple nodes with MPI or distributed engines, and GPUs, later.
- **Versatile and efficient.** One language, one engine and one typed intermediate form for data, statistics, symbolic and numeric maths, and engineering models, with compiled kernels, lazy data execution, parallelism and low-copy data.

## 1. What sammet is

sammet is a general programming language designed around statistics, mathematics and engineering. A sammet program is a text file in sammet's own syntax. It has:

1. **its own syntax**, readable by people who know R or Rust and easy for AI tools to generate correctly (section 4);
2. **a standalone command-line tool**, `sammet`, that runs programs, starts a REPL, checks programs without running them, formats code, and hosts the AI server (section 5);
3. **a Rust engine** that parses, checks, compiles and runs sammet code, with compiled libraries for data, statistics, linear algebra, symbolic maths, optimisation, differential equations and units (section 7);
4. **a typed plan representation** of a program, used by AI tools, validators and the reproducibility record (section 8);
5. **an MCP server** so AI assistants can use sammet directly (section 8).

It is a full language, not a list of analysis steps: it has variables, functions, conditions, loops, modules, data types, units and error handling. Statistics, maths and engineering are first-class parts of the language and its standard library, not add-ons.

sammet does not need R or Python installed. Optional bridges for reading R and Python data, or for calling sammet from R or Python, can come later (section 9).

## 2. Speed: where sammet stands

### The goal, stated honestly

The original request was for sammet to be "faster than rust". A language cannot realistically be faster than Rust itself. Rust compiles ahead of time to native machine code, which is about as fast as software gets, and sammet's own engine is written in Rust. The realistic and still strong goal is:

- **Heavy computation reaches Rust-level speed**, because it runs in compiled Rust kernels or in native code produced by sammet's built-in compiler.
- **Much faster than R and Python** on heavy statistics, data and numeric work, because those languages interpret user loops and pay overhead on many small operations.
- **Far easier to write than Rust**, because sammet has no ownership, borrowing or lifetimes for users to manage, has built-in data frames, formulas, units and statistics, and needs no compiler setup.

Where sammet could beat carefully written Rust, it would only be because a library or optimiser did better work, not because sammet is a faster language. Benchmarks should compare against Rust directly and report the result as it is.

### How sammet gets its speed

| Technique | Why it helps | Where the gain comes from (estimate) |
|---|---|---|
| **Compiled Rust kernels** | Built-in operations (data verbs, linear algebra, statistics, solvers) run as compiled native code, with no interpreter overhead per element. | Large for work that is slow in interpreted R or Python loops. |
| **Built-in native compiler for hot code** | User functions and loops with known types are compiled to native code inside the `sammet` binary (Cranelift), so users never install a compiler. | Large for numeric loops, simulations and model fitting written by the user. |
| **Fast interpreter for the rest** | Setup, control flow, file handling and interactive work run in a bytecode virtual machine with quick startup. | Keeps scripts and REPL sessions responsive; speed matters less here. |
| **Polars lazy execution and query optimisation** | Data pipelines are planned first: filters are pushed down, unused columns are dropped, steps are fused. Polars is written in Rust and uses Apache Arrow memory ([polars crate](https://crates.io/crates/polars)). | Large on multi-step pipelines over big tables. |
| **Multithreading (rayon) and SIMD** | rayon spreads work over CPU cores ([rayon](https://crates.io/crates/rayon)); SIMD processes several numbers at once, helped by crates such as [wide](https://crates.io/crates/wide) and [pulp](https://crates.io/crates/pulp). Polars and faer already use both. | Up to roughly the number of cores for work that splits well, less in practice because of memory limits. |
| **Parallel resampling and simulation** | Bootstrap samples, permutations, cross-validation folds and simulation runs are independent, so they run on different cores with separate seeded random streams. | Up to roughly the number of cores (estimate). |
| **Fast linear algebra** | [faer](https://crates.io/crates/faer) is a pure Rust linear algebra library (MIT). | Strong on many small and medium matrix operations; very large dense matrix work depends on the BLAS used. |
| **Native code from symbolic expressions** | Alkahest can compile symbolic expressions to native or GPU code, so a formula derived symbolically can be evaluated fast. | Useful for repeated evaluation of derived formulas, for example in optimisation or ODE solving. |
| **Avoiding copies** | Rust works on borrowed data and updates in place when it owns the data; copy-on-write keeps simple value semantics for users. | Matters most for large objects and repeated operations. |
| **Parquet and larger-than-memory data** | Parquet stores columns compressed; only needed columns and row groups are read, and Polars can stream data larger than memory. [memmap2](https://crates.io/crates/memmap2) maps files into memory. | Large when data does not fit in memory or only a few columns are needed. |
| **Caching** | Compiled functions, parsed files and intermediate results can be reused within a session. | Helps repeated analyses, REPL work and AI agents that retry. |
| **GPU (optional, later)** | The [Polars GPU engine](https://docs.nvidia.com/cudf/latest/cudf_polars/), [cudarc](https://crates.io/crates/cudarc), [wgpu](https://crates.io/crates/wgpu), [cubecl](https://crates.io/crates/cubecl), and Alkahest's GPU code generation. | Large only for big, parallel numeric work. |

### What will not be faster

- **Tiny programs and short REPL lines** are dominated by startup and parsing, not computation.
- **Work that calls optimised BLAS or LAPACK** will match, not beat, any language that uses the same libraries.
- **Input, output, printing and plotting** are limited by disks, networks or displays.

## 3. Better and easier than R

- **Its own, smaller language.** No need to learn R's special evaluation rules, hidden conversions or package system. One consistent syntax for data, statistics, maths and engineering.
- **Clearer errors with suggestions.** Errors name the line and column, the function or argument, what was expected, what was found, and a suggested fix, for example a close name. The same error is available as structured data for AI tools.
- **Safer defaults for missing values, types and categories.**
  - Missing values (`na`) are explicit, and functions state how they treat them.
  - No silent conversion of text to categories.
  - Stable column types, with clear errors when types conflict instead of silent coercion.
- **Types and units checked before running.** Optional type annotations and built-in units catch mistakes such as adding metres to seconds.
- **Reproducibility with fixed seeds.** Every random operation accepts a seed, records it in the result, and uses independent streams per thread or task.
- **Built-in profiling and benchmarking.** Timing per function or step, memory use, thread count and which parts ran as native code.
- **Readable data pipelines.** The pipe `|>` and tidy-style verbs (filter, mutate, group_by, summarise, join) that R users know.
- **Good docs.** Task-based guides and worked examples for statistics, maths and engineering, plus a machine-readable version for AI tools.
- **Nothing to compile.** One downloaded binary, unlike R packages that may need compilers and system libraries.

## 4. Syntax: familiar to R and Rust users, and easy

All examples in this section are **illustrative**. They show the intended feel of sammet; the syntax is not final and nothing is implemented.

### Design principles

- **From R:** formulas (`y ~ x1 + x2`), the pipe `|>`, `name = value` arguments, `#` comments, 1-based thinking in data tables where natural, tidy-style data verbs, and vectorised operations on columns.
- **From Rust:** `let` bindings, `fn` functions, type annotations written `name: Type`, blocks in braces `{ }`, `match`, `Result`-style error values, and modules.
- **Easy for everyone:** one way to do each common thing where possible, few keywords, no semicolons required, no manual memory management, and optional types (types are inferred, and annotations add checks and speed).
- **Easy for AI:** regular grammar, explicit blocks, no hidden state, types and units that can be checked, and a formatter (`sammet fmt`) so generated code has one standard layout.

### Core elements (illustrative)

| Element | Illustrative sammet | Familiar from |
|---|---|---|
| Binding | `let x = 3.5` | Rust `let`, R assignment |
| Typed binding | `let n: Int = 100` | Rust annotations |
| Function | `fn mean_sq(x: Vec<f64>) -> f64 { ... }` | Rust `fn` |
| Pipe | `data \|> filter(height > 10)` | R `|>` |
| Formula | `height ~ diameter + species` | R formulas |
| Named argument | `lm(height ~ diameter, data = trees, seed = 42)` | R arguments |
| Missing value | `na` | R `NA` |
| Unit value | `9.81 [m/s^2]` | engineering notation |
| Comment | `# note` | R and many languages |

### Statistics example (illustrative, not implemented)

```sammet
let trees = read_parquet("trees.parquet")

let summary = trees
    |> filter(height != na)
    |> group_by(species)
    |> summarise(mean_height = mean(height), n = count())

print(summary)

let fit = lm(height ~ diameter + species, data = trees, seed = 42)
print(fit.coefficients)
print(fit.r_squared)

# bootstrap the slope with a fixed seed, run in parallel
let slopes = bootstrap(trees, reps = 2000, seed = 42) { sample ->
    lm(height ~ diameter, data = sample).coefficients["diameter"]
}
print(quantile(slopes, [0.025, 0.975]))
```

### Mathematics example (illustrative, not implemented)

```sammet
# symbolic maths through Alkahest, with a check
let f = expr("x^3 - 2*x + 1")
let df = diff(f, x)
print(simplify(df))                  # 3*x^2 - 2

let roots = solve(f == 0, x)
check_solution(f == 0, roots)        # substitutes roots back and reports

let area = integrate(sin(x)^2, x, from = 0, to = pi)
print(area)                          # pi/2

# linear algebra
let a = matrix([[3.0, 1.0], [1.0, 2.0]])
let b = vector([9.0, 8.0])
print(solve_linear(a, b))
print(eigenvalues(a))
```

### Engineering example (illustrative, not implemented)

```sammet
# falling object with air drag, using units
let g = 9.81 [m/s^2]
let k = 0.1 [1/m]

fn drag(t: f64[s], v: f64[m/s]) -> f64[m/s^2] {
    g - k * v^2
}

let motion = solve_ode(drag, v0 = 0 [m/s], t = 0 [s] .. 10 [s], method = "rk45")
print(motion.at(10 [s]))             # speed after 10 seconds, in m/s

# curve fitting with units kept through the calculation
let measured = read_csv("beam_deflection.csv")
let model = fit_curve(deflection ~ a * load^b, data = measured)
print(model.params)
```

### General programming example (illustrative, not implemented)

```sammet
fn simulate(steps: Int, seed: Int) -> Vec<f64> {
    let rng = random(seed)
    let mut path = [0.0]
    for i in 1..steps {
        path.push(path[i - 1] + rng.normal(0.0, 1.0))
    }
    path
}

let results = parallel_map(1..100, |run| simulate(1000, seed = run))
```

The final grammar and keywords are settled in the language specification, and the file extension is settled as `.sam`.

## 5. The standalone command-line tool `sammet`

| Command (illustrative) | What it does |
|---|---|
| `sammet program.sam` | Runs a sammet program. |
| `sammet` | Starts the interactive REPL, with history, completion and clear errors. |
| `sammet check program.sam` | Parses and type- and unit-checks a program without running it; reports structured errors. Useful for people, editors and AI tools. |
| `sammet fmt program.sam` | Formats code to the standard layout. |
| `sammet plan program.sam` | Shows the typed plan (JSON) of a program. |
| `sammet run plan.json` | Runs a typed plan directly. |
| `sammet mcp` | Starts the MCP server for AI assistants. |
| `sammet bench program.sam` | Profiles and times a program. |
| `sammet --version` | Shows the sammet version and library versions. |

- One self-contained executable per platform; no runtime to install.
- Batch mode for HPC jobs: reads a program or plan, writes results and a run record as files.
- Scripts can start with a shebang line so they run directly on Linux and macOS.
- Structured output (`--json`) for scripts and AI tools.

## 6. Symbolic maths: Alkahest

**Chosen:** [Alkahest](https://github.com/alkahest-cas/alkahest) (`alkahest-cas` 3.15.1), Apache-2.0, written in Rust, and described as built for humans and AI agents.

| Capability | Use in sammet |
|---|---|
| Simplification | `simplify`, rewriting expressions |
| Differentiation | `diff`, gradients, symbolic derivatives for optimisation |
| Integration | `integrate`, definite and indefinite integrals |
| Equation solving | `solve` for algebraic equations and systems |
| Gröbner bases | Polynomial systems |
| Units | Checking and converting units in engineering calculations |
| ODE and PDE solvers | Symbolic solutions where they exist, alongside numeric solvers |
| Native and GPU code generation | Compiling derived expressions to fast native or GPU code for repeated evaluation |

Alkahest's own benchmarks, on 28 cases, report that it beat SymPy on all 27 cases where the two were compared. This is Alkahest's claim and has not been checked independently.

### Caveats and how sammet handles them

- **Beta, with occasional silent wrong answers.** Alkahest is in beta and can occasionally return a wrong answer without warning. sammet therefore verifies important symbolic results:
  - **Substitute back:** solutions of equations, integrals (by differentiating the result) and ODE or PDE solutions are substituted back and compared, numerically at sample points or symbolically.
  - **Derivation logs:** Alkahest produces a derivation log for each computation, and a subset of results can export Lean 4 certificates. sammet keeps the log and any certificate in the result record.
  - **Status flags:** where Alkahest marks a result as probabilistic or unverified, sammet passes that status on in results and warnings.
  - The check result is reported to the user or AI tool, and an unverified result is labelled as such.
- **Licence of dependencies.** Alkahest uses GMP through rug and gmp-mpfr-sys (LGPL-3.0 or later), and its build also relies on FLINT (which uses GMP and MPFR). LGPL libraries can be used, but distributing them inside prebuilt binaries carries conditions, such as allowing users to relink with a modified library. **Before shipping binaries, do a licence check**: whether the LGPL parts can be linked dynamically, bundled separately, or replaced, and what notices must be included. Build-time source builds of FLINT on some platforms also matter for CI, not for users.
- **Pin the version.** Because the API is still moving, sammet pins an Alkahest version and wraps it behind sammet's own symbolic functions, so changes in Alkahest do not change sammet programs.

### Alternatives considered

- **Runner-up: [symcas](https://crates.io/crates/symcas) 0.1.1** (MIT OR Apache-2.0). No GMP dependency, but narrower scope, mainly expressions, polynomials, differentiation and simplification. A possible fallback if Alkahest's licence or stability becomes a problem.
- **Rejected: Symbolica.** Source-available, not free for general use.

## 7. Implementation: the Rust engine

### Pipeline

```text
sammet source (.sam)  or  typed plan (JSON)  or  REPL input
        |
     Lexer and parser  ->  syntax tree
        |
     Name resolution, type and unit checker  ->  typed IR
        |
     Optimiser (constant folding, inlining, data query planning, parallel plans)
        |
     +---------------------------+----------------------------+
     | Bytecode for the VM       | Native code for hot code   |
     | (startup, control flow,   | (typed numeric functions   |
     |  REPL, glue)              |  and loops, via Cranelift) |
     +---------------------------+----------------------------+
        |
     Runtime and standard library in Rust
     (data, statistics, linear algebra, Alkahest, solvers, units, parallelism)
```

### Chosen design: bytecode VM plus built-in native compiler

1. **Parser.** A hand-written or generated parser produces a syntax tree with source locations, so every error can point to a line and column.
2. **Typed IR.** The checker resolves names, infers and checks types, shapes and units, and produces a typed intermediate representation. The same IR is produced from sammet source and from a typed plan, so both run through one engine.
3. **Bytecode virtual machine.** The IR is compiled to bytecode and run by a VM written in Rust. This gives fast startup, simple portability to every platform, and a natural REPL.
4. **Built-in native compiler (JIT) for hot code.** Typed numeric functions and loops that run often are compiled to native machine code at run time with [Cranelift](https://cranelift.dev/), a code generator written in Rust. Cranelift is built into the `sammet` binary, so users never install a compiler. This is how user-written loops reach close to native speed.
5. **Compiled standard library.** Heavy operations call compiled Rust libraries directly from both the VM and native code.

Why not compile whole programs ahead of time to executables? It is possible later (for example producing a standalone binary for a program), but it is not needed for speed on heavy work, and the VM plus JIT keeps startup fast and distribution simple. Why not interpret only? A pure interpreter would leave user-written numeric loops slow.

### Main libraries (from the earlier plan, checked on crates.io on 20 Dec 2026)

| Area | Possible Rust crates |
|---|---|
| Data | polars 0.55.2 (MIT), arrow and parquet 60.2.0, datafusion 56.0.0 (Apache-2.0), duckdb (MIT) |
| Statistics | statrs 0.19.1 (MIT), rand 0.10.5, rand_chacha 0.10.0, linfa 0.9.0 (MIT OR Apache-2.0) |
| Linear algebra | faer 0.24.4 (MIT), nalgebra 0.35.0, ndarray 0.17.2, sprs 0.11.6 |
| Symbolic maths | alkahest-cas 3.15.1 (Apache-2.0), runner-up symcas 0.1.1 |
| Derivatives (numeric or automatic) | num-dual 0.16.0, hyperdual 1.5.0, autodiff 0.7.0 |
| Optimisation | argmin 0.11.0, levenberg-marquardt 0.15.0, good_lp 1.16.0, highs 2.4.0, clarabel 0.11.1 |
| Differential equations (numeric) | diffsol 0.20.3 (MIT), ode_solvers 0.6.2 (Apache-2.0) |
| Numerical methods | gauss-quad 0.3.2, peroxide 0.43.1; roots 0.0.8 and quadrature 0.1.2 are old and need checking |
| Units | uom 0.38.0 (Apache-2.0 OR MIT), or Alkahest's units |
| Arbitrary precision | dashu 0.6.4 (MIT OR Apache-2.0); rug and malachite are LGPL |
| Code generation | Cranelift (Apache-2.0 WITH LLVM-exception) |
| AI server | rmcp (Apache-2.0), the official Rust MCP SDK |

Older or small crates should be checked for maintenance before use.

### Suggested internal parts

- `sammet` command-line tool and REPL.
- `sammet-syntax`: lexer, parser, formatter.
- `sammet-check`: type, shape and unit checker, typed IR, plan schema.
- `sammet-vm` and `sammet-jit`: bytecode VM and native compiler.
- `sammet-std`: standard library for data, statistics, maths and engineering.
- `sammet-mcp`: MCP server, built into the CLI as `sammet mcp`.

These are internal parts of one program; users download only `sammet`.

## 8. Built for AI: Claude, ChatGPT, Gemini and others

### Two ways for an AI to use sammet

1. **Write sammet code.** Because the syntax is small, regular and explicit, AI tools can write sammet programs directly. `sammet check` validates them before they run.
2. **Write a typed plan.** For tools that prefer structured data, the same program can be written as a typed plan (JSON) following a published schema.

Both go through the same checker and engine, so results are the same.

### How an AI works with sammet

1. **Request.** A person asks in natural language, for example "fit tree height against diameter by species, and bootstrap the slope".
2. **Write.** The AI writes a sammet program or a typed plan.
3. **Check.** sammet checks syntax, names, types, shapes and units. Errors come back as structured data the AI can fix.
4. **Run.** The engine runs the checked program.
5. **Explain.** sammet returns structured results: values, tables, units, diagnostics, warnings, symbolic check status, seeds, versions and timing. The AI explains them to the person.

Compiler and tool feedback helps agents: a study found compiler access improved compilation success by 5.3 to 79.4 percentage points ([arXiv:2601.12146](https://arxiv.org/abs/2601.12146)).

### One MCP server for all assistants

- Build the sammet MCP server with [rmcp](https://crates.io/crates/rmcp), included in the `sammet` binary as `sammet mcp`.
- MCP is supported by several clients, for example [Gemini CLI](https://geminicli.com/docs/tools/mcp-server/), and ChatGPT can add MCP servers through its developer mode ([guide](https://hatchable.com/articles/how-to-add-an-mcp-server-to-chatgpt)). Claude supports MCP as well. Each client's setup should be tested before claiming support.
- Suggested tools: `check_program`, `run_program`, `run_repl_cell`, `validate_plan`, `run_plan`, `describe_functions`, `explain_error`, `profile_program`, `list_files`, `get_result`.
- Publish the same tools as OpenAI-style function or tool schemas (JSON Schema). OpenAI supports structured outputs constrained by JSON Schema ([OpenAI](https://openai.com/index/introducing-structured-outputs-in-the-api/)).
- Run locally over standard input and output for desktop apps, or as a local server. Remote hosting is later and needs security review.
- Because sammet is standalone, AI tools can use it on machines where R or Python are not installed.

### Typed plan for statistics, maths and engineering (illustrative, not implemented)

```json
{
  "sammet_version": "0.1",
  "seed": 42,
  "steps": [
    {"op": "read_parquet", "path": "trees.parquet",
     "columns": {"height": "f64", "diameter": "f64", "species": "cat"}},
    {"op": "filter", "where": "height != na"},
    {"op": "lm", "formula": "height ~ diameter + species"}
  ]
}
```

```json
{"op": "solve_ode", "system": "dv/dt = g - k * v^2",
 "initial": {"v": {"value": 0, "unit": "m/s"}},
 "params": {"g": {"value": 9.81, "unit": "m/s^2"}, "k": {"value": 0.1, "unit": "1/m"}},
 "t": {"from": 0, "to": 10, "unit": "s"}, "method": "rk45"}
```

### Structured results, errors and docs

- **Results:** JSON with values, units, shapes, diagnostics (for example convergence and residuals), warnings, symbolic verification status, the seed, versions and timing.
- **Errors:** code, file, line and column, message, expected and found values, and suggestions.
- **Run record:** the program or plan, inputs, seed, versions and thread count, so results can be reproduced.
- **Machine-readable docs:** every built-in function has a JSON description: name, purpose, inputs, outputs, types, units, defaults and examples.
- **Validation levels:** syntax, types, shapes and units before running, and runtime checks (division by zero, non-convergence).

## 9. Optional links to R and Python

These are optional extras, not the core, and sammet does not depend on R or Python.

- Read and write data formats R and Python users have, such as CSV, Parquet, Arrow files and possibly RDS or Feather, so existing data can be used.
- Later, small optional bridges so R or Python programs can call `sammet` (for example through Arrow data and the command-line tool or a library binding).
- sammet's statistics are checked against trusted references, which may include R or SciPy results in the test suite, without depending on them at run time.

## 10. Installation without compilation

### Problems to avoid

R users installing packages from source can need:

- [Rtools](https://cran.r-project.org/bin/windows/Rtools/) on Windows, or the Xcode command line tools on macOS;
- system libraries such as GDAL, PROJ, GEOS, libxml2, Fortran and BLAS;
- cargo and rustc for Rust-based packages ([Using Rust in CRAN packages](https://cran.r-project.org/web/packages/using_rust.html));
- matching compiler or library versions, and long build times.

sammet users must never face these.

### How sammet avoids them

- **Prebuilt binaries** of the `sammet` command-line tool for Windows (x86-64 and ARM64), macOS (Intel and Apple Silicon) and Linux (x86-64 and ARM64, including a portable musl build for HPC clusters). Users download, unpack or run an installer, and type `sammet`.
- **One self-contained executable.** The engine, VM, native compiler, standard library and MCP server are in one binary.
- **Bundled dependencies.** Data, maths and statistics libraries are compiled in. Symbolic maths dependencies (Alkahest with FLINT, GMP and MPFR) are bundled in a licence-compliant way after the licence check in section 6, so users do not install them.
- **Installers and package managers (optional):** a Windows installer, a macOS package or Homebrew formula, Linux packages, and later conda-forge.
- **Native compiler inside the binary.** sammet's JIT is part of the downloaded binary; it does not need a system compiler.
- **Published checksums and signatures** for each download.
- **GitHub releases** as the main download location, with clear install instructions for each platform.

### Versatile and efficient

- **Versatile:** one language and engine for statistics, any mathematics (numeric and symbolic) and engineering computation, with data, models, linear algebra, optimisation, differential equations, units and numerical methods.
- **Efficient:** compiled kernels, native code for hot loops, lazy execution, parallelism, low-copy data, and fast startup. Startup time, memory use and binary size should be measured.

## 11. Supercomputing

| Capability | How | Feasible for a small team? |
|---|---|---|
| Many cores on one machine | rayon, Polars and faer parallelism; sammet sets or reads thread counts explicitly | Yes, early |
| Slurm job scheduling | `sammet` batch mode with programs or plans, example Slurm job scripts, array jobs for independent runs such as simulations or resamples | Yes, fairly early |
| Portable HPC binaries | Static musl Linux builds that run on clusters without installing libraries | Yes |
| Arrow and Parquet data | Partitioned Parquet datasets read in parallel | Yes |
| Reproducibility across nodes | Fixed seeds, independent random streams per task, recorded versions and thread counts, deterministic reductions where possible | Yes, with care; floating-point sums can differ with thread count |
| Multiple nodes with MPI | [mpi](https://crates.io/crates/mpi) crate (rsmpi, 0.8.2), exposed through sammet functions for message passing | Later; needs MPI on the cluster, shipped as a separate HPC build |
| Distributed data engines | [ballista](https://crates.io/crates/ballista), [datafusion-distributed](https://crates.io/crates/datafusion-distributed), [arrow-flight](https://crates.io/crates/arrow-flight) | Later; younger projects |
| GPUs (CUDA and others) | Polars GPU engine, cudarc, wgpu or cubecl, and Alkahest GPU code generation | Later, optional |
| Multiple nodes without code changes | Run independent jobs as Slurm arrays first, which covers many statistical workloads such as bootstrap, simulation and cross-validation | Yes |

## 12. Benchmarks

No benchmarks have been run. Proposed suite:

1. **Language basics:** startup time, loops, function calls, recursion, interpreted compared with JIT-compiled code.
2. **Data:** read CSV and Parquet; filter, group and summarise; joins; sorting; at small, medium and larger-than-memory sizes.
3. **Statistics:** linear models and GLMs; bootstrap and permutation tests; distribution functions.
4. **Maths:** matrix multiply, solve, QR, SVD, eigenvalues; symbolic simplification, differentiation, integration and solving.
5. **Engineering:** optimisation and curve fitting; ODE solving; unit conversions.
6. **AI path:** time to check and run programs and plans, including MCP server overhead.
7. **Install:** time and steps to install from binaries on Windows, macOS and Linux.

Baselines: **Rust** (the speed reference, to show how close sammet gets), current GNU R (4.6.x), data.table, dplyr, Python with NumPy, pandas and Polars, and optionally Julia. For symbolic maths, SymPy.

Rules: same machine and BLAS, fixed thread counts, cold and warm runs, median of repeats, equal results checked within tolerance, versions recorded. Report speed relative to Rust, R and Python, and show where sammet is not faster.

## 13. Risks

- **Speed expectations:** sammet can reach Rust-level speed on heavy work, but cannot be faster than Rust as a language. Benchmarks must be reported honestly.
- **Language design effort:** designing a full language (grammar, types, standard library) is larger than wrapping libraries; a written specification keeps it consistent.
- **Symbolic maths reliability:** Alkahest is beta and can give silent wrong answers; verification reduces but may not remove this.
- **Symbolic maths licensing:** LGPL GMP, MPFR and FLINT dependencies need a licence check before binaries are shipped, and may need dynamic linking or separate bundles.
- **BLAS-heavy work** matches, rather than beats, other languages using the same libraries.
- **JIT portability:** native code generation must work on every target, including Apple Silicon and Windows ARM64; platforms without JIT support fall back to the VM.
- **Installation on unusual platforms** without prebuilt binaries; building from source would need Rust.
- **Scope:** language, statistics, maths, engineering, AI and HPC together are a large scope; stages keep it manageable.
- **Young distributed crates** for multi-node work.
- **AI reliability:** agents can write wrong programs; checking and clear errors reduce but do not remove this.
- **Security:** an MCP server or CLI that reads files or runs programs must limit what it can access, with a sandbox option for AI-submitted code.

## 14. Architecture

See `sammet-architecture.png`.

1. **Users:** people writing sammet (R and Rust users), AI assistants (Claude, ChatGPT, Gemini and others) through MCP or tool schemas, and HPC batch jobs.
2. **Inputs:** sammet source files and REPL input, and typed plans (JSON).
3. **Front end:** lexer and parser, then type, shape and unit checker, producing the typed IR.
4. **Execution:** bytecode VM, built-in native compiler for hot code, and compiled Rust standard library, including Alkahest with verification.
5. **Outputs:** printed results, files and plots, structured JSON results and run records.
6. **Parallel and HPC:** many cores, Slurm; later MPI, multi-node and GPU.
7. **Distribution:** prebuilt binaries for Windows, macOS and Linux.

## 15. Build stages (by what gets made)

1. **Language specification:** grammar, types, units, standard library outline, error format and file extension, written down before coding.
2. **Benchmarks and baselines:** benchmark suite set up and baselines for Rust, R and Python recorded.
3. **Front end:** lexer, parser, formatter and syntax error messages.
4. **Checker and typed IR:** name resolution, type inference and checking, units, typed IR, plan schema.
5. **Bytecode VM and `sammet` CLI:** running programs, REPL, `check`.
6. **Core library:** data frames with Polars, linear algebra with faer, basic statistics.
7. **Native compiler:** Cranelift JIT for typed numeric functions and loops.
8. **Statistics:** distributions, tests, linear models, GLMs, seeded parallel resampling, checked against trusted references.
9. **Maths and engineering:** symbolic maths with Alkahest and verification, optimisation, numeric ODE solvers, numerical methods, units.
10. **AI access:** MCP server, tool schemas, structured results and errors, machine-readable docs; tested with Claude, ChatGPT and Gemini clients.
11. **Binaries:** CI builds prebuilt binaries for Windows, macOS and Linux and publishes them on GitHub releases, after the symbolic maths licence check.
12. **HPC basics:** batch mode, portable Linux builds, Slurm examples, array jobs, reproducibility records.
13. **Later:** multi-node MPI or distributed engines, GPUs, ahead-of-time standalone executables, optional R and Python bridges, conda-forge.

## Open decisions

1. **When to start building.**
2. **Scope order:** for example statistics first, then maths and engineering, or core language and maths together.
3. **HPC target:** single machine and Slurm arrays first, multi-node and GPUs later (suggested).
4. **Licence for sammet itself:** settled as dual `MIT OR Apache-2.0` (`LICENSE-MIT` and `LICENSE-APACHE`). The LGPL symbolic maths dependencies still need a licence check before shipping prebuilt binaries (section 6).
5. **Final grammar details**, to settle in the language specification. The file extension is settled as `.sam`, because GitHub Linguist treats `.smt` as SMT-LIB and `.st` as Smalltalk, while `.sam` is unassigned.
