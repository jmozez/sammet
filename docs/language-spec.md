# sammet language specification, Stage 1

Written on 20 Dec 2026 by jmozez. Version 0.1 (draft).

This document is the Stage 1 language specification named in section 15 of the [design plan](design-plan.md). It fixes the grammar, types, error format and core standard library that the first sammet interpreter must implement, and it records which parts of the language are parsed now but given meaning in later stages. Where this document and the illustrative examples in the design plan differ, this document wins.

**Status:** Stage 1 core and Stage 2 data frames, tidy pipe verbs, CSV I/O, descriptive statistics (`quantile`, `cov`, `cor`), ordinary least squares regression (`lm` with formulas), and deterministic seeded sampling (`runif`, `rnorm`, `sample`) are implemented. Data frames currently use a pure-Rust columnar backend with CSV I/O; Polars and Parquet are planned for a later stage. Speed statements remain design goals.

## Contents

1. [Overview and design goals](#1-overview-and-design-goals)
2. [Source files](#2-source-files)
3. [Lexical rules](#3-lexical-rules)
4. [Grammar](#4-grammar)
5. [Types and values](#5-types-and-values)
6. [Units](#6-units)
7. [Errors](#7-errors)
8. [Standard library](#8-standard-library)
9. [Appendix A: Stage 1 core and later stages](#appendix-a-stage-1-core-and-later-stages)
10. [Appendix B: worked example](#appendix-b-worked-example)
11. [Appendix C: open questions](#appendix-c-open-questions)

### Conventions

- **Stage 1 core** marks features the first interpreter must implement in full.
- **Parsed, later stage** marks syntax the Stage 1 parser must accept and place in the syntax tree, but which the Stage 1 checker rejects with a clear `CheckError` (code `E0390`) because its meaning arrives in a later stage. This lets editors, formatters and AI tools work with the full syntax from the start, without the interpreter silently ignoring something it does not yet understand.
- **Reserved** marks words or symbols that have no meaning yet and must not be used as names or operators.
- Grammar is written in EBNF: `{ x }` means zero or more `x`, `[ x ]` means optional `x`, `|` separates alternatives, `( )` groups, terminals are in double quotes, and UPPER_CASE names are tokens produced by the lexer.
- Code examples use the `sammet` fence. Comments in examples show printed output after `# ->`.

## 1. Overview and design goals

sammet is a programming language for statistics, mathematics and engineering, designed to be read, written and checked by both people and AI tools (Claude, ChatGPT, Gemini and others). It is a language in its own right, with its own syntax, its own command-line tool (`sammet`) and its own engine written in Rust. **It is not an R package**, and it needs neither R nor Python installed.

### Design goals

1. **Familiar to R and Rust users.** From R: formulas (`y ~ x`), the pipe `|>`, `name = value` arguments, `#` comments, `na` for missing values and vectorised arithmetic. From Rust: `let` and `let mut`, `fn`, `name: Type` annotations, `->` return types, braces for blocks, and the last expression of a block as its value.
2. **Small and regular.** Few keywords, one way to do common things, no hidden conversions, and no rules that change meaning based on invisible state. Semicolons are optional and never change what a program means.
3. **Easy for AI to generate and repair.** A regular grammar, explicit blocks, checkable types and units, and structured errors with exact locations, so a tool can write a program, run `sammet check`, read the errors and fix them.
4. **Safe defaults.** Missing values are explicit and propagate predictably. Integer overflow, out-of-range indexing and mismatched vector lengths are errors, not silent wrap-around, recycling or truncation.
5. **Speed, stated honestly.** The goal is **Rust-level speed on heavy computation**, through compiled Rust kernels in the standard library and, in a later stage, native code generated for hot typed loops. sammet aims to be much faster than R and Python on heavy numeric work and far easier to write than Rust. sammet does not claim to be faster than Rust, and benchmarks will compare against Rust directly and report results as they are.

### What Stage 1 and Stage 2 cover

Stage 1 defines the core language: bindings, functions, control flow, scalars, vectors, missing values, the pipe, the error format and a core set of built-in functions. Stage 2 adds `DataFrame`, `GroupedDataFrame` and `Record` values, member access and string indexing, CSV I/O (using a pure-Rust columnar backend; Polars and Parquet remain planned), tidy pipe verbs, `quantile`, `cov`, `cor`, `lm` with two-sided additive formulas, and deterministic seeded sampling (`runif`, `rnorm`, `sample`). Unit values and dimensional checking, symbolic maths, non-linear curve fitting, the Cranelift JIT and the MCP server remain planned for later stages.

## 2. Source files

| Property | Rule |
|---|---|
| File extension | `.sam`. Chosen because GitHub Linguist treats `.smt` as SMT-LIB and `.st` as Smalltalk, while `.sam` is unassigned. |
| Encoding | UTF-8. Invalid UTF-8 is a `LexError` (`E0101`). A leading UTF-8 byte order mark is permitted and ignored. |
| Line endings | LF (`\n`) or CRLF (`\r\n`). A CRLF pair counts as one newline. A lone CR is a `LexError` (`E0102`). |
| Shebang | If line 1 begins with `#!`, the whole line is ignored, so `#!/usr/bin/env sammet` lets a script run directly on Linux and macOS. Because `#` starts a comment, this needs no special handling beyond line 1. |
| Running | `sammet program.sam` runs a file; `sammet check program.sam` lexes, parses and checks it without running it. |
| Program structure | A file is a sequence of statements run from top to bottom. There is no required `main` function. Top-level `fn` declarations are visible throughout the file (section 4.4). |

Example of a complete file:

```sammet
#!/usr/bin/env sammet
# mean of squares
fn mean_sq(x: Vec<Float>) -> Float {
    mean(x * x)
}

print(mean_sq([1.0, 2.0, 3.0]))     # -> 4.666666666666667
```

## 3. Lexical rules

The lexer turns source text into tokens. Each token records its start and end position (1-based line and column) for error messages.

### 3.1 Comments and whitespace

- A **line comment** starts with `#` and runs to the end of the line. There are no block comments.
- `#` inside a string literal is part of the string, not a comment.
- **Whitespace** (space, tab) separates tokens and is otherwise ignored. Indentation has no meaning; `sammet fmt` (later stage) produces four-space indentation.

### 3.2 Newlines and statement terminators

Statements are separated by newlines or semicolons (`;`). Semicolons are optional, and `a; b` means exactly the same as `a` and `b` on separate lines.

A newline ends a statement only when the statement could end there. Precisely, the lexer emits a `NEWLINE` token for a line break only if all three conditions hold:

1. The innermost open delimiter is a brace `{`, or there is no open delimiter. Inside `( )` and `[ ]`, newlines are ignored.
2. The previous token can end an expression: an identifier, a literal, `true`, `false`, `na`, `)`, `]`, `}`, `break`, `continue` or `return`.
3. The next token (after skipping blank lines and comments) is not `|>` and not `else`.

Consequences:

```sammet
let total = 1 +
    2                       # continues: the line ends with `+`

let summary = values
    |> sort()               # continues: the next line starts with `|>`
    |> head(3)

if x > 0 {
    print("positive")
}
else {                      # continues: the next line starts with `else`
    print("not positive")
}

let v = [1, 2,
         3, 4]              # continues: inside `[ ]`
```

Because a line ending in `)` can end a statement, the opening `{` of a function, `if`, `while` or `for` body must be on the same line as the header:

```sammet
fn f(x: Int) -> Int {       # correct
    x + 1
}
```

### 3.3 Identifiers

```text
IDENT = ( LETTER | "_" ) { LETTER | DIGIT | "_" }
LETTER = "a".."z" | "A".."Z"
DIGIT  = "0".."9"
```

- Identifiers are ASCII and case-sensitive. Unicode is allowed in strings and comments only, which avoids look-alike characters in names (Unicode identifiers may be considered later).
- A lone `_` is **reserved** (planned as a placeholder and wildcard).
- Type names (`Int`, `Float`, `Vec` and so on) and the constants `pi` and `e` are ordinary predeclared names, not keywords. Constants may be shadowed by a `let` binding.

### 3.4 Keywords

Stage 1 keywords:

```text
let  mut  fn  if  else  for  in  while  return  break  continue  true  false  na
```

**Reserved** for later stages, and not usable as identifiers:

```text
match  use  mod  struct  enum  type  as  const  pub  impl  trait  where  loop
```

Using a reserved word as a name is a `ParseError` (`E0208`) that names the word and says it is reserved.

### 3.5 Literals

#### Integer literals (`Int`, 64-bit signed)

```text
INT_LIT = DIGIT { DIGIT | "_" }
```

- Decimal only in Stage 1. `_` may separate digits for readability: `1_000_000`. A literal may not end with `_`.
- The value must fit in a signed 64-bit integer (at most 9223372036854775807), otherwise `LexError` `E0105`. Negative numbers are written with unary minus, so `-5` is the expression `-(5)`.
- Leading zeros are allowed and have no special meaning (`007` is 7). Hexadecimal (`0x`), octal (`0o`) and binary (`0b`) prefixes are **reserved**.

#### Floating-point literals (`Float`, IEEE 754 binary64)

```text
FLOAT_LIT = DIGITS "." DIGITS [ EXPONENT ]
          | DIGITS EXPONENT
DIGITS    = DIGIT { DIGIT | "_" }
EXPONENT  = ( "e" | "E" ) [ "+" | "-" ] DIGITS
```

- Examples: `3.0`, `0.5`, `9.81`, `1.5e-3`, `6.022e23`, `1e10` (an exponent without a decimal point still makes a Float).
- A decimal point must have a digit on both sides. `.5` and `5.` are not valid; write `0.5` and `5.0`. This keeps `1..10` unambiguous as a range.
- A malformed number such as `1e` or `1.5e+` is `LexError` `E0106`.
- There are no literals for infinity or NaN. These values can arise from arithmetic (for example `1.0 / 0.0`) and print as `inf`, `-inf` and `NaN`.

#### String literals (`String`)

Strings are enclosed in double quotes and may contain any UTF-8 text except an unescaped `"`, `\` or a raw newline.

| Escape | Meaning |
|---|---|
| `\n` | line feed |
| `\t` | tab |
| `\r` | carriage return |
| `\\` | backslash |
| `\"` | double quote |
| `\0` | null character |
| `\u{1F600}` | Unicode scalar value, 1 to 6 hexadecimal digits |

An unknown escape is `LexError` `E0104`; a string with no closing quote before the end of the line is `LexError` `E0103`. Single-quoted strings, raw strings and multi-line strings are **reserved** for later stages.

#### Boolean and missing-value literals

- `true` and `false` have type `Bool`.
- `na` is the missing value (section 5.7).

#### Unit literals (parsed, later stage)

A numeric literal followed, on the same line, by a bracketed unit expression is a unit literal: `9.81 [m/s^2]`, `0.1 [1/m]`, `25 [degC]`. See section 6.

### 3.6 Operators and precedence

From highest to lowest precedence:

| Level | Operators | Associativity | Meaning |
|---|---|---|---|
| 1 | `f(...)` `v[i]` `x.name` | left | call, index, member access |
| 2 | `^` | right | power |
| 3 | `!` `-` (prefix) | prefix | logical not, negation |
| 4 | `*` `/` `%` | left | multiply, divide, remainder |
| 5 | `+` `-` | left | add, subtract |
| 6 | `..` | none | half-open integer range |
| 7 | `<` `<=` `>` `>=` | none | comparison |
| 8 | `==` `!=` | none | equality |
| 9 | `&&` | left | logical and (short-circuit) |
| 10 | `\|\|` | left | logical or (short-circuit) |
| 11 | `~` | none | formula (parsed, later stage) |
| 12 | `\|>` | left | pipe |
| 13 | `=` | statement only | assignment |

Notes:

- **Power binds tighter than prefix minus on its left**, as in R and in mathematical notation: `-2^2` is `-(2^2)`, which is `-4`. The right operand of `^` may itself carry a prefix operator: `2^-1` is `2^(-1)`. Power is right-associative: `2^3^2` is `2^(3^2)`, which is `512`.
- **Non-associative operators cannot be chained.** `a < b < c` and `a == b == c` are `ParseError` `E0204`; write `a < b && b < c`.
- **Ranges bind looser than arithmetic:** `0..n + 1` is `0..(n + 1)`.
- **The pipe has the lowest expression precedence**, so a whole expression flows into the next step: `a + b |> f()` is `f(a + b)`.
- **Assignment `=` is a statement, not an expression** (section 4.3). Inside a call's argument list, `name = expr` is a named argument (section 4.8). `==` is always equality.

### 3.7 Delimiters and punctuation

| Token | Use |
|---|---|
| `(` `)` | grouping, calls, parameter lists, the unit value `()` |
| `[` `]` | vector literals, indexing, unit expressions |
| `{` `}` | blocks |
| `,` | separates arguments, parameters and elements; a trailing comma is allowed |
| `;` | optional statement separator |
| `:` | type annotation |
| `->` | function return type |
| `.` | member access and method-call syntax |
| `..` | range |

**Reserved** symbols: `|` (planned closures `|x| x + 1`), `=>` (planned `match` arms), `::` (planned module paths), `..=` (planned inclusive range), `?` (planned error propagation), `&`, `@`, `$`, `'` and the backtick. A reserved symbol in source is `LexError` `E0102` with a note that it is reserved.

The lexer uses the longest match: `|>` is one token, `..` is one token, `<=` is one token.

## 4. Grammar

### 4.1 Complete grammar (EBNF)

```ebnf
(* Programs and statements *)
program       = stmt_list EOF ;
stmt_list     = { SEP } [ stmt { SEP { SEP } stmt } { SEP } ] ;
SEP           = NEWLINE | ";" ;

stmt          = let_stmt
              | fn_decl
              | while_stmt
              | for_stmt
              | return_stmt
              | "break"
              | "continue"
              | assign_or_expr ;

let_stmt      = "let" [ "mut" ] IDENT [ ":" type ] "=" expr ;
fn_decl       = "fn" IDENT "(" [ params ] ")" [ "->" type ] block ;
params        = param { "," param } [ "," ] ;
param         = IDENT [ ":" type ] ;
while_stmt    = "while" expr block ;
for_stmt      = "for" IDENT "in" expr block ;
return_stmt   = "return" [ expr ] ;
assign_or_expr = expr [ "=" expr ] ;      (* left side must be a place, see 4.3 *)

block         = "{" stmt_list "}" ;

(* Expressions, lowest precedence first *)
expr          = pipe_expr ;
pipe_expr     = formula_expr { "|>" formula_expr } ;
formula_expr  = "~" or_expr
              | or_expr [ "~" or_expr ] ;
or_expr       = and_expr { "||" and_expr } ;
and_expr      = eq_expr { "&&" eq_expr } ;
eq_expr       = cmp_expr [ ( "==" | "!=" ) cmp_expr ] ;
cmp_expr      = range_expr [ ( "<" | "<=" | ">" | ">=" ) range_expr ] ;
range_expr    = add_expr [ ".." add_expr ] ;
add_expr      = mul_expr { ( "+" | "-" ) mul_expr } ;
mul_expr      = unary_expr { ( "*" | "/" | "%" ) unary_expr } ;
unary_expr    = ( "!" | "-" ) unary_expr
              | power_expr ;
power_expr    = postfix_expr [ "^" unary_expr ] ;
postfix_expr  = primary { call_suffix | index_suffix | member_suffix } ;
call_suffix   = "(" [ args ] ")" ;
args          = arg { "," arg } [ "," ] ;
arg           = [ IDENT "=" ] expr ;
index_suffix  = "[" expr "]" ;
member_suffix = "." IDENT [ call_suffix ] ;

primary       = number [ unit_suffix ]
              | STRING_LIT
              | "true" | "false" | "na"
              | IDENT
              | "(" ")"
              | "(" expr ")"
              | vector_lit
              | if_expr
              | block ;
number        = INT_LIT | FLOAT_LIT ;
vector_lit    = "[" [ expr { "," expr } [ "," ] ] "]" ;
if_expr       = "if" expr block [ "else" ( if_expr | block ) ] ;

(* Units: parsed, later stage *)
unit_suffix   = "[" unit_expr "]" ;     (* must start on the same line as the number *)
unit_expr     = unit_term { ( "*" | "/" ) unit_term } ;
unit_term     = unit_atom [ "^" [ "-" ] INT_LIT ] ;
unit_atom     = IDENT | "1" | "(" unit_expr ")" ;

(* Types *)
type          = base_type [ "[" unit_expr "]" ] ;
base_type     = IDENT                                   (* Int, Float, Bool, String, DataFrame, GroupedDataFrame, Record, Na, Unit, i64, f64 *)
              | IDENT "<" type ">"                      (* Vec<T> *)
              | "Fn" "(" [ type { "," type } ] ")" "->" type ;
```

Notes on the grammar:

- `assign_or_expr` is parsed as an expression first; if `=` follows, the expression must be a place (section 4.3), otherwise `ParseError` `E0205`.
- In the condition of `if` and `while`, and the iterable of `for`, a `{` always starts the body. A bare block cannot appear there without parentheses: write `if ({ ... }) { ... }` if ever needed.
- A `[` directly after a numeric literal on the same line always starts a unit suffix, never an index. Indexing a numeric literal has no use, so no meaning is lost.

### 4.2 Bindings

```sammet
let x = 3.5                 # immutable, type inferred as Float
let n: Int = 100            # immutable, annotated
let mut total = 0           # mutable
let ratio: Float = 3        # Int literal widened to Float by the annotation
```

- `let` introduces a new binding in the current block. A later `let` with the same name **shadows** the earlier one (Rust style); the earlier value is unchanged.
- Bindings are immutable unless declared with `mut`. Assigning to an immutable binding is `CheckError` `E0302`, with a suggestion to add `mut`.
- Every binding must be initialised. Using a name before its `let` in the same block is `CheckError` `E0301`.
- The scope of a binding runs from the statement after its `let` to the end of the enclosing block.

### 4.3 Assignment

```sammet
let mut v = [1, 2, 3]
v = [4, 5, 6]               # rebinds the whole value
v[0] = 10                   # updates one element
```

A **place** is an identifier bound with `let mut`, optionally followed by index suffixes: `x`, `v[i]`, `m[i][j]`. The assigned value must be compatible with the place's type (section 5.2). Assignment is a statement and produces no value, so `let a = (b = 1)` is a `ParseError`.

### 4.4 Functions

```sammet
fn square(x: Float) -> Float {
    x * x                   # last expression is the return value
}

fn sign(x: Float) -> Int {
    if x < 0.0 { return -1 }
    if x > 0.0 { return 1 }
    0
}

fn greet(name) {            # parameter and return types inferred
    print("Hello,", name)
}
```

- `fn name(params) [-> Type] { body }`. Parameter annotations and the return type are optional. Without a return type, the type is inferred from the body (Stage 1 checks it at run time when inference is not possible, section 5.2).
- **Implicit return:** the value of the body block (its last expression statement, section 4.5) is the return value. **Explicit return:** `return expr` returns immediately; `return` alone returns `()`.
- `return` outside a function is `CheckError` `E0304`.
- **Hoisting:** top-level `fn` declarations are visible throughout the file, so functions may call each other in any order and may be recursive. A `fn` declared inside a block is visible from the start of that block.
- **No hidden state:** a function body may refer to its parameters, its own local bindings, other functions, built-ins, and **immutable** bindings of enclosing scopes. Referring to a `let mut` binding of an enclosing scope is `CheckError` `E0309`, so a function's result depends only on its inputs and on constants. An enclosing immutable binding must be initialised before the function is first called, otherwise `RuntimeError` `E0410`.
- Functions are values of type `Fn` and may be stored in bindings and passed as arguments: `let f = sqrt` then `f(2.0)`.
- Duplicate parameter names are `CheckError` `E0308`. Calling with the wrong number of arguments is `CheckError` `E0305` when the callee is known, otherwise `RuntimeError`.
- Recursion depth is limited (implementation-defined, default 10000 calls); exceeding it is `RuntimeError` `E0408`.
- Anonymous functions (`|x| x + 1`) and trailing block arguments (`bootstrap(data, reps = 2000) { sample -> ... }`, used in the design plan) are **later stage**; their symbols are reserved now.

### 4.5 Blocks and the value of a block

A block `{ ... }` is an expression and opens a new scope. Its value is the value of its **last statement if that statement is an expression**; otherwise its value is `()` (type `Unit`). Semicolons do not change this: `{ 1; }` and `{ 1 }` both have the value `1`. Statements such as `let`, `while`, `for` and assignment have no value, so a block ending with one of them has the value `()`.

```sammet
let y = {
    let a = 2
    let b = 3
    a * b
}
print(y)                    # -> 6
```

### 4.6 Control flow

#### `if` and `else`

`if` is an expression. The condition must have type `Bool`; numbers, strings and vectors are not treated as true or false. A condition that is `na` at run time is `RuntimeError` `E0406`.

```sammet
let label = if x > 0 { "positive" } else if x < 0 { "negative" } else { "zero" }
```

When `if` is used for its value, both branches must have compatible types (with Int and Float combining to Float). An `if` without `else` has type `Unit`.

#### `while`

```sammet
let mut i = 0
while i < 10 {
    i = i + 1
}
```

#### `for`

```sammet
for i in 0..5 { print(i) }              # 0 1 2 3 4, one per line
for x in [2.5, 3.5] { print(x * 2) }    # 5.0 then 7.0
```

- `for name in expr { body }` iterates over a `Vec<T>`, including a range (section 5.5). `name` is a fresh immutable binding in each iteration.
- The iterable is evaluated once, before the first iteration. Changing the original binding inside the loop does not change the iteration.
- Iterating over anything other than a vector is `CheckError` `E0306` when known, otherwise `RuntimeError` `E0405`.

#### `break` and `continue`

`break` leaves the innermost `while` or `for`; `continue` skips to its next iteration. Outside a loop they are `CheckError` `E0303`. Loops have the value `()`; `break` with a value is **reserved**.

### 4.7 Pipe operator

The pipe passes the value on its left as the **first argument** of the call on its right:

| Written | Means |
|---|---|
| `a \|> f()` | `f(a)` |
| `a \|> f` | `f(a)` |
| `a \|> f(b, c)` | `f(a, b, c)` |
| `a \|> f(b, n = 2)` | `f(a, b, n = 2)` |
| `a \|> f(b) \|> g()` | `g(f(a, b))` |

- The pipe is left-associative and evaluates its left side first.
- The right side must be an identifier or a call whose callee is an identifier. Anything else (for example `a |> 3` or `a |> v[0]`) is `ParseError` `E0206`.
- The rewriting happens in the parser, so a piped call is checked and run exactly like the written-out call. Error messages point at the original source.
- A placeholder for piping into a position other than the first (for example `_`) is **reserved**.

### 4.8 Calls and arguments

```sammet
round(3.14159, 2)                   # positional
round(3.14159, digits = 2)          # named
sum([1, na, 3], na_rm = true)       # named, for a built-in option
```

- Positional arguments come first, then named arguments. A positional argument after a named one is `ParseError` `E0207`.
- A named argument `name = expr` binds to the parameter called `name`. This applies to built-in functions (their parameter names are listed in section 8) and to user functions (their declared parameter names).
- An unknown name, or a parameter given twice (positionally and by name, or by name twice), is `CheckError` `E0307`.
- Arguments are evaluated left to right, before the call.
- Default parameter values for user functions (`fn f(x, n: Int = 10)`) are **later stage**; built-ins may have defaults now.

### 4.9 Vectors and indexing

```sammet
let v = [10, 20, 30]
print(v[0])                 # -> 10   (indexing starts at 0)
print(v[2])                 # -> 30
let w = [[1.0, 2.0], [3.0, 4.0]]
print(w[1][0])              # -> 3.0
```

- A vector literal `[e1, e2, ...]` creates a `Vec<T>` (section 5.5). A trailing comma is allowed.
- **Indexing is 0-based**, as in Rust. This matches the design plan's `path[i - 1]` example, where `path` starts as `[0.0]` and grows by one element per step.
- The index must be an `Int`. An index below 0 or at or beyond `length(v)` is `RuntimeError` `E0401`, which reports the index and the length. There is no negative indexing from the end and no R-style exclusion with negative indices. Indexing with `na` is `RuntimeError` `E0406`.
- Indexing with a `String` selects a column from a `DataFrame` or `GroupedDataFrame` (returning a `Vec<T>`) or a field from a `Record`: `trees["height"]`, `fit["r_squared"]`.
- Indexing a vector with a range or a `Vec<Int>` (slicing) is **later stage**.
- How row numbers are shown in data frames (where the design plan mentions 1-based thinking) is decided with the data frame specification; it does not change vector indexing.

### 4.10 Member access and method calls

- `v.push(x)`, where `v` is a mutable place holding a vector, is **Stage 1 core** and is shorthand for `v = push(v, x)`. This supports the design plan's `path.push(...)` style.
- Member access `.name` on a `DataFrame` or `GroupedDataFrame` returns that column as a vector (`trees.height`), and member access on a `Record` returns the named field (`fit.coefficients`, `fit.r_squared`). Nested member access such as `fit.coefficients.diameter` works directly.
- Member access on other types and method calls other than `.push(x)` (such as `rng.normal(0.0, 1.0)`) are **parsed, later stage**, and give `CheckError` `E0390`.

### 4.11 Formulas

```sammet
y ~ x1 + x2                 # two-sided formula
~ x1 + x2                   # one-sided formula
height ~ diameter + species
deflection ~ a * load^b     # non-linear model formula (design plan example)
```

- The formula operator `~` keeps its operands **unevaluated** as a formula AST node.
- Two-sided additive formulas of column names (`y ~ x1 + x2`, optionally with intercept term `1`) are supported inside `lm(formula, data)` (section 8.2).
- Formulas used outside `lm`, one-sided formulas, or non-additive formula terms (such as interactions or non-linear expressions) are **later stage**; standalone formulas report `CheckError` `E0390` and unsupported `lm` formula forms report `RuntimeError` `E0407`.

### 4.12 Units (parsed, later stage)

Unit literals (`9.81 [m/s^2]`) and unit-annotated types (`Float[m/s]`, `f64[m/s]`) are parsed in Stage 1 and rejected by the checker with `CheckError` `E0390`. Section 6 describes them in full.

## 5. Types and values

### 5.1 Core types

| Type | Values | Notes |
|---|---|---|
| `Int` | 64-bit signed integers | Alias: `i64`. Arithmetic is checked; overflow is `RuntimeError` `E0402`. |
| `Float` | IEEE 754 binary64 | Alias: `f64`. Includes `inf`, `-inf` and `NaN`. |
| `Bool` | `true`, `false` | Not a number: `true + 1` is an error. |
| `String` | UTF-8 text | Immutable. |
| `Vec<T>` | ordered, homogeneous sequence of `T` | `T` may be any type, including `Vec`. |
| `DataFrame` | columnar table of equal-length named columns | Pure-Rust columnar backend with CSV I/O in Stage 2; Polars and Parquet are planned for a later stage. Missing values are stored natively as `na`. |
| `GroupedDataFrame` | `DataFrame` paired with grouping column names | Created by `group_by` and consumed by `summarise`/`summarize`. |
| `Record` | ordered collection of named fields | Returned by `lm` and similar structured functions. Fields are accessed with `r.field` or `r["field"]`. |
| `Na` | `na` | Type of the bare literal `na` when no other type is known (section 5.7). |
| `Unit` | `()` | Value of statements, loops, `print` and `if` without `else`. |
| `Fn` | functions | Written `Fn(T1, T2) -> R` in annotations. |

The aliases `i64` and `f64` let Rust users write familiar types (the design plan writes `Vec<f64>`); `sammet fmt` (later stage) will print the canonical names `Int` and `Float`.

All values have **value semantics**: `let b = a` and passing `a` to a function behave as copies, so changing `b` never changes `a`. The engine avoids real copying through copy-on-write.

### 5.2 Type annotations and inference

- Annotations are optional everywhere: on `let`, on parameters and on return types.
- Without an annotation, the type of a binding is the type of its initial value. A mutable binding keeps that type; `let mut x = 1` then `x = "a"` is a type error.
- An annotation is a check: `let n: Int = 3.0` is `CheckError` `E0306`. The only implicit conversion an annotation allows is widening `Int` to `Float` (and `Vec<Int>` to `Vec<Float>`), because it never loses information for values up to 2^53 in magnitude.
- **Stage 1 checking.** The Stage 1 checker resolves names, checks mutability, the placement of `break`, `continue` and `return`, argument counts and names for known functions, and types wherever annotations, literals or built-in signatures make them known. Type errors it cannot prove before running are detected when the program runs and reported as `RuntimeError` `E0405` with the same message format. Full static inference and shape checking come with the checker stage of the design plan.

### 5.3 Numeric promotion and arithmetic rules

`Int` and `Float` mix freely; `Bool` and `String` do not mix with numbers.

| Operation | `Int`, `Int` | `Int`, `Float` or `Float`, `Float` |
|---|---|---|
| `+` `-` `*` | `Int` (overflow is `E0402`) | `Float` |
| `/` | **`Float`**, always: `7 / 2` is `3.5` | `Float` |
| `%` | `Int`; sign follows the left operand (`-7 % 3` is `-1`); `x % 0` is `RuntimeError` `E0403` | `Float`; sign follows the left operand; `x % 0.0` is `NaN` |
| `^` | `Int` if the exponent is 0 or more (overflow is `E0402`); a negative exponent is `RuntimeError` `E0409`, with a hint to write `2.0^-1` | `Float` |
| unary `-` | `Int` (negating the minimum `Int` is `E0402`) | `Float` |
| `<` `<=` `>` `>=` `==` `!=` | `Bool` | `Bool`, comparing numerically after promotion (`1 == 1.0` is `true`) |

- `/` always produces a `Float`, so the type of a division never depends on its operand values. Integer division is available as `floor(a / b)` in Stage 1; a dedicated integer division function is planned.
- Float arithmetic follows IEEE 754: `1.0 / 0.0` is `inf`, `0.0 / 0.0` is `NaN`, and `NaN == NaN` is `false`. These are not errors.
- `String + String` concatenates. Strings compare with `==`, `!=`, `<`, `<=`, `>`, `>=` by Unicode code point order. Any other operator with a `String` operand is a type error.
- `Bool` supports `!`, `&&`, `||`, `==` and `!=` only.

### 5.4 Logical operators

`&&` and `||` take `Bool` (or `na`) operands and **short-circuit**: the right side is evaluated only when needed. They work on scalars only; applying them to vectors is a type error (an element-wise logical function is planned). `!` works on `Bool` and element-wise on `Vec<Bool>`.

### 5.5 Vectors, ranges and element-wise arithmetic

- **Element type.** All elements of a vector have one type. `[1, 2, 3]` is `Vec<Int>`; `[1, 2.5]` promotes to `Vec<Float>`; `[1, "a"]` and `[true, 1]` are type errors (`E0306` or `E0405`). `na` may appear in any vector and takes the vector's element type: `[1, na, 3]` is `Vec<Int>`.
- **Empty vectors.** `[]` takes its element type from an annotation (`let v: Vec<Float> = []`) or from its first use. Without either, `typeof([])` is `"Vec<Na>"`, and pushing a value fixes the element type.
- **Ranges.** `a..b` with `Int` operands is the half-open range from `a` up to but not including `b`, as a `Vec<Int>`: `0..4` is `[0, 1, 2, 3]`, and `5..5` is empty. If `b` is less than `a`, the range is empty. Non-`Int` operands are a type error in Stage 1 (Float and unit ranges such as `0 [s] .. 10 [s]` are later stage). The engine may store ranges without building every element.
- **Element-wise arithmetic.** Arithmetic and comparison operators apply element by element to two vectors of **equal length**:

  ```sammet
  print([1, 2, 3] + [4, 5, 6])      # -> [5, 7, 9]
  print([1.0, 4.0] / [2, 8])        # -> [0.5, 0.5]
  print([1, 2, 3] < [3, 2, 1])      # -> [true, false, false]
  ```

  Vectors of different lengths are `RuntimeError` `E0404`, which reports both lengths. **There is no recycling** of the shorter vector, unlike R.
- **Scalar broadcasting.** A scalar combined with a vector applies to every element, on either side:

  ```sammet
  print([1, 2, 3] * 2)              # -> [2, 4, 6]
  print(10 - [1, 2, 3])             # -> [9, 8, 7]
  print([1, 2, 3] / 2)              # -> [0.5, 1.0, 1.5]
  print([1, 2, 3] ^ 2)              # -> [1, 4, 9]
  ```

- Promotion rules from section 5.3 apply to each element: `Vec<Int> + Float` gives `Vec<Float>`.
- Nested vectors (`Vec<Vec<T>>`) do not broadcast element-wise in Stage 1; arithmetic on them is a type error. Matrices arrive with the linear algebra module.

### 5.6 Equality of vectors

`==` and `!=` on vectors are element-wise and return `Vec<Bool>`, consistent with the other comparisons. To test whether two whole vectors are equal, a function `identical(a, b)` is planned.

### 5.7 Missing values (`na`)

`na` marks a value that is missing. It is different from `NaN`, which is a Float result of an undefined calculation.

- **Typing.** `na` can stand in for a value of any type: `let h: Float = na` is valid. Its type is `Na` only when nothing else is known, for example in `typeof(na)`, which returns `"Na"`.
- **Arithmetic propagates `na`.** Any arithmetic or ordering operation with an `na` operand gives `na`: `na + 1`, `-na`, `na < 3` and `"a" + na` are all `na`. Element-wise operations propagate per element: `[1, na, 3] * 2` is `[2, na, 6]`.
- **Equality tests for missingness.** `==` and `!=` never return `na`. If either operand is `na`, `x == na` is `true` exactly when `x` is missing, and `x != na` is its opposite. This makes the design plan's `filter(height != na)` mean what it says. Element-wise: `[1, na] == na` is `[false, true]`. **This deliberately differs from R**, where `x == NA` is always `NA`.
- **Logical operators use three-valued logic**, as in R: `na && false` is `false`, `na && true` is `na`, `na || true` is `true`, `na || false` is `na`, and `!na` is `na`. Short-circuiting is unchanged: `false && na` does not evaluate the right side.
- **Conditions must not be `na`.** `if na { ... }` and `while` with an `na` condition are `RuntimeError` `E0406`.
- **Built-in functions** state their `na` behaviour in section 8. Mathematical functions (`sqrt`, `exp` and so on) return `na` for `na` input. Summary functions (`sum`, `mean`, `sd` and so on) return `na` if any input is `na`, unless called with `na_rm = true`, which removes missing values first.
- `print` shows missing values as `na`.

### 5.8 Function types

A function's type is written `Fn(T1, ..., Tn) -> R`. A function value with declared parameter and return types can be passed where a matching `Fn` type is expected. Built-in functions with variable arguments (such as `print`, `min` and `max`) may be called through a binding but cannot be given an exact `Fn` annotation in Stage 1.

## 6. Units

Units are central to engineering work in sammet: values carry units, and mistakes such as adding metres to seconds are caught before the program runs. **In Stage 1, unit syntax is parsed and placed in the syntax tree, and the checker rejects it with `CheckError` `E0390`.** Dimensional checking and conversion are a planned stage after the core interpreter (the units part of the maths and engineering stage in the design plan). The rules below are the intended design and may be refined when that stage is specified in detail.

### 6.1 Syntax

| Form | Example | Meaning |
|---|---|---|
| Unit literal | `9.81 [m/s^2]` | a Float carrying the unit metres per second squared |
| Unit literal, Int | `25 [kg]` | promoted to Float with the unit kg |
| Inverse unit | `0.1 [1/m]` | per metre |
| Compound unit | `3.2 [kg*m/s^2]`, `12 [N*m]` | products and quotients |
| Typed annotation | `let v: Float[m/s] = 3.0 [m/s]` | binding whose values must have the dimension of velocity |
| Rust-style alias | `fn drag(t: f64[s], v: f64[m/s]) -> f64[m/s^2]` | same as `Float[...]` |

Unit grammar (from section 4.1): a unit expression is a product or quotient of unit atoms, each optionally raised to an integer power (`s^2`, `m^-1`), with `1` for a dimensionless numerator and parentheses for grouping (`kg/(m*s^2)`). The `[` must be on the same line as the number. Units attach only to numeric literals; to give a computed value a unit, multiply by a unit literal: `x * 1.0 [m]`.

### 6.2 Planned semantics

- **Dimensions.** Each unit has a dimension built from the seven SI base dimensions (length, mass, time, electric current, temperature, amount of substance, luminous intensity), plus a scale factor. Named units include SI base and derived units (`m`, `kg`, `s`, `A`, `K`, `mol`, `cd`, `N`, `J`, `W`, `Pa`, `Hz`, `V` and others), SI prefixes (`km`, `mm`, `ms`, `kPa` and so on), and common non-SI units (`min`, `h`, `L`, `degC`), from a catalogue published with the units stage.
- **Addition, subtraction and comparison** require the same dimension. `1 [m] + 20 [cm]` is valid and converts the right operand to the left operand's unit (`1.2 [m]`). `1 [m] + 1 [s]` is a `CheckError` naming both dimensions.
- **Multiplication and division** combine units: `2 [m] / 4 [s]` is `0.5 [m/s]`.
- **Powers** require a dimensionless `Int` exponent known before running: `(3 [m])^2` is `9 [m^2]`.
- **Functions** such as `exp`, `ln`, `sin` and `cos` require dimensionless arguments (or angles, once angle units are specified); `sqrt` halves the unit's powers when they are even.
- **Annotations** such as `Float[m/s]` check dimension; a value in `km/h` is accepted and converted to `m/s`.
- **Conversion** to a chosen unit, and printing values with their units, use a function in the units module (name to be settled with that module).
- **Affine units** such as `degC` follow special rules for differences and conversion, to be settled with the units stage.
- Unit checking is done by the checker before running, so it adds no cost to compiled numeric loops.

## 7. Errors

Every problem sammet reports has a **category**, a stable **code**, a **location**, and a **message**, optionally with help text and suggestions. Errors are written to standard error.

### 7.1 Categories and codes

| Category | Codes | When |
|---|---|---|
| `LexError` | `E01xx` | turning text into tokens |
| `ParseError` | `E02xx` | building the syntax tree |
| `CheckError` | `E03xx` | names, mutability, placement, known types, unsupported later-stage features, before running |
| `RuntimeError` | `E04xx` | while the program runs |

Stage 1 codes:

| Code | Category | Meaning |
|---|---|---|
| `E0101` | LexError | invalid UTF-8 |
| `E0102` | LexError | unexpected or reserved character |
| `E0103` | LexError | unterminated string literal |
| `E0104` | LexError | unknown escape sequence |
| `E0105` | LexError | integer literal out of range |
| `E0106` | LexError | malformed number |
| `E0201` | ParseError | unexpected token (reports what was expected and what was found) |
| `E0202` | ParseError | unclosed delimiter (points at the opening delimiter) |
| `E0203` | ParseError | missing block, for example `{` not on the header line |
| `E0204` | ParseError | chained comparison or equality |
| `E0205` | ParseError | invalid assignment target |
| `E0206` | ParseError | invalid pipe target |
| `E0207` | ParseError | positional argument after named argument |
| `E0208` | ParseError | reserved word used as a name |
| `E0301` | CheckError | unknown name (with a close-name suggestion when one exists) |
| `E0302` | CheckError | assignment to an immutable binding |
| `E0303` | CheckError | `break` or `continue` outside a loop |
| `E0304` | CheckError | `return` outside a function |
| `E0305` | CheckError | wrong number of arguments |
| `E0306` | CheckError | type mismatch |
| `E0307` | CheckError | unknown or duplicate named argument |
| `E0308` | CheckError | duplicate parameter name |
| `E0309` | CheckError | function refers to a mutable binding of an enclosing scope |
| `E0390` | CheckError | feature is parsed but not yet supported (formulas, units, member access) |
| `E0401` | RuntimeError | index out of bounds |
| `E0402` | RuntimeError | integer overflow |
| `E0403` | RuntimeError | integer remainder by zero |
| `E0404` | RuntimeError | vector length mismatch |
| `E0405` | RuntimeError | type error found while running |
| `E0406` | RuntimeError | `na` where a definite value is required (condition, index) |
| `E0407` | RuntimeError | invalid argument value (for example `seq` with `by = 0`, `mean` of an empty vector) |
| `E0408` | RuntimeError | call depth limit exceeded |
| `E0409` | RuntimeError | negative exponent in integer power |
| `E0410` | RuntimeError | binding used before it was initialised |

Codes are stable once published: a code is never reused for a different meaning. New codes are added as stages add features.

### 7.2 Human-readable format

```text
error[E0302] CheckError: cannot assign to immutable binding `total`
  --> examples/sum.sam:4:5
   |
 4 |     total = total + x
   |     ^^^^^ `total` was not declared with `mut`
   |
help: declare it as mutable: `let mut total = 0` (line 2)
```

Rules:

1. **Header line:** `error[CODE] Category: message`. The message is one sentence, starts with a lower-case letter, names the thing involved in backticks, and does not end with a full stop.
2. **Location line:** `--> file:line:column`, where `file` is the path as given on the command line (or `<repl>` or `<stdin>`), and `line` and `column` are **1-based**. Columns count Unicode scalar values (characters), not bytes; a tab counts as one column.
3. **Source line:** the full source line, prefixed by its line number and ` | `.
4. **Caret underline:** `^` characters under the exact span of the problem (one `^` per character; at least one). An optional short label follows the carets. If the span covers several lines, the first line is shown with carets to its end and a note gives the end position.
5. **Secondary notes** (optional): further source snippets marked with `-` instead of `^`, for related places such as the opening delimiter of an unclosed bracket or the declaration of a binding.
6. **`help:` lines** (optional): suggested fixes in plain words, with code in backticks.
7. **Runtime trace:** a `RuntimeError` inside a function adds `note: called from` lines, innermost first, each with `function_name at file:line:column`.

More examples:

```text
error[E0301] CheckError: unknown name `meen`
  --> analysis.sam:7:9
   |
 7 | let m = meen(heights)
   |         ^^^^ not found in this scope
   |
help: a built-in function with a similar name exists: `mean`
```

```text
error[E0401] RuntimeError: index 5 is out of bounds for a vector of length 5
  --> sim.sam:12:20
   |
12 |         let last = path[i]
   |                    ^^^^^^^ valid indices are 0 to 4
   |
note: called from `simulate` at sim.sam:20:15
help: indexing starts at 0; the last element is `path[length(path) - 1]`
```

```text
error[E0202] ParseError: unclosed `(`
  --> fit.sam:3:9
   |
 3 | let y = (1 + 2
   |         - `(` opened here
 4 | print(y)
   | ^^^^^ expected `)` before this line
```

- Warnings use the same layout with `warning[Wxxxx]` (no Stage 1 warnings are defined yet).
- The lexer and parser stop at the first error in Stage 1. The checker reports all the errors it finds, in source order.
- **Exit status** (proposed): `0` on success, `1` for a `RuntimeError`, `2` for a `LexError`, `ParseError` or `CheckError`, and `64` for command-line usage errors.

### 7.3 Planned JSON format (`--json`)

For editors and AI tools, `sammet check --json` and `sammet --json program.sam` (later stage, together with the MCP server) will write a JSON document to standard output instead of the human-readable format. Planned shape:

```json
{
  "sammet_version": "0.1.0",
  "status": "error",
  "diagnostics": [
    {
      "severity": "error",
      "category": "CheckError",
      "code": "E0301",
      "message": "unknown name `meen`",
      "file": "analysis.sam",
      "span": {
        "start": {"line": 7, "column": 9},
        "end": {"line": 7, "column": 13}
      },
      "source_line": "let m = meen(heights)",
      "label": "not found in this scope",
      "expected": null,
      "found": "meen",
      "notes": [],
      "help": ["a built-in function with a similar name exists: `mean`"],
      "suggestions": [
        {
          "message": "replace with `mean`",
          "span": {"start": {"line": 7, "column": 9}, "end": {"line": 7, "column": 13}},
          "replacement": "mean"
        }
      ],
      "trace": []
    }
  ]
}
```

| Field | Type | Meaning |
|---|---|---|
| `sammet_version` | string | version of the tool that produced the report |
| `status` | `"ok"` or `"error"` | overall result |
| `diagnostics` | array | one object per error or warning, in source order |
| `severity` | `"error"` or `"warning"` | |
| `category` | string | `LexError`, `ParseError`, `CheckError` or `RuntimeError` |
| `code` | string | stable code from section 7.1 |
| `message` | string | the same text as the human-readable header |
| `file` | string | path as given |
| `span` | object | 1-based `line` and `column`; `end` is exclusive (one past the last character) |
| `source_line` | string | the source line containing `span.start` |
| `label` | string or null | text shown after the carets |
| `expected`, `found` | string or null | for mismatch errors, such as types or tokens |
| `notes` | array | secondary locations: `{message, span}` |
| `help` | array of strings | plain-language hints |
| `suggestions` | array | machine-applicable edits: `{message, span, replacement}` |
| `trace` | array | for runtime errors: `{function, file, span}`, innermost first |

The full JSON Schema for this format is published with the MCP server stage, and the same objects are used by the MCP tools `check_program` and `explain_error` listed in the design plan.

## 8. Standard library

### 8.1 Stage 1 core built-ins

All of these are available without any import. "Vectorised" means that given a `Vec`, the function applies to each element and returns a `Vec` of the same length.

#### Output and inspection

| Function | Signature | Behaviour |
|---|---|---|
| `print` | `print(x, ...) -> Unit` | Prints its arguments separated by one space, then a newline. Strings print without quotes at the top level and with quotes inside vectors. Floats always show a decimal point or exponent (`3.0`, `1e-7`) using the shortest form that reads back exactly. Vectors print as `[1, 2, 3]`; missing values as `na`. |
| `typeof` | `typeof(x) -> String` | Type name: `"Int"`, `"Float"`, `"Bool"`, `"String"`, `"Na"`, `"Unit"`, `"Fn"`, `"DataFrame"`, `"GroupedDataFrame"`, `"Record"`, or `"Vec<T>"` with `T` filled in, for example `"Vec<Float>"`. |
| `length` | `length(x) -> Int` | Number of elements of a vector, or number of characters (Unicode scalar values) of a string. `length(na)` is `RuntimeError` `E0406`. |

#### Mathematics (vectorised; `na` in gives `na` out)

| Function | Signature | Behaviour |
|---|---|---|
| `abs` | `abs(x)` | Absolute value; `Int` stays `Int` (overflow at the minimum `Int` is `E0402`), `Float` stays `Float`. |
| `sqrt` | `sqrt(x) -> Float` | Square root; negative input gives `NaN`. |
| `exp` | `exp(x) -> Float` | e raised to `x`. |
| `ln` | `ln(x) -> Float` | Natural logarithm; `ln(0)` is `-inf`, negative input gives `NaN`. |
| `log10` | `log10(x) -> Float` | Base-10 logarithm, same edge cases as `ln`. |
| `sin`, `cos`, `tan` | `sin(x) -> Float` | Trigonometric functions of an angle in radians. |
| `floor`, `ceil` | `floor(x)` | Round down or up to a whole number. `Int` input is returned unchanged; `Float` input returns a `Float` (`floor(2.7)` is `2.0`). |
| `round` | `round(x, digits = 0)` | Round to `digits` decimal places (`digits` is an `Int`, may be negative). Ties round to even, as in R and the IEEE 754 default: `round(2.5)` is `2.0`, `round(3.5)` is `4.0`. `Int` input with `digits` of 0 or more is returned unchanged. |

#### Summaries (take a vector; `na_rm = false` by default)

For all summary functions, if any element is `na` the result is `na`, unless `na_rm = true` is given, in which case missing elements are removed first.

| Function | Signature | Behaviour |
|---|---|---|
| `sum` | `sum(x, na_rm = false)` | Sum. `Vec<Int>` gives `Int` (overflow is `E0402`); `Vec<Float>` gives `Float`. The sum of an empty vector is `0`. |
| `mean` | `mean(x, na_rm = false) -> Float` | Arithmetic mean. Empty input (including after removing `na`) is `RuntimeError` `E0407`. |
| `var` | `var(x, na_rm = false) -> Float` | Sample variance with denominator n - 1, as in R. Fewer than two values gives `na`. |
| `sd` | `sd(x, na_rm = false) -> Float` | Sample standard deviation, the square root of `var`. Fewer than two values gives `na`. |
| `median` | `median(x, na_rm = false) -> Float` | Middle value; for an even count, the mean of the two middle values. Empty input is `E0407`. |
| `min`, `max` | `min(x, ..., na_rm = false)` | Smallest or largest value across all arguments, which may be scalars or vectors (as in R). The result is `Int` if every value is `Int`, otherwise `Float`. No values is `E0407`. |
| `range` | `range(x, na_rm = false)` | Two-element vector `[min(x), max(x)]`, as in R. (This is unrelated to the range operator `..`.) |

Numerical accuracy: `sum`, `mean`, `var` and `sd` on Floats use a compensated or two-pass method, so results do not depend on simple accumulation error; exact algorithms are documented with the implementation and checked against reference values.

#### Vectors

| Function | Signature | Behaviour |
|---|---|---|
| `seq` | `seq(from, to, by = 1)` | Sequence from `from` to `to` **inclusive**, as in R: `seq(1, 5)` is `[1, 2, 3, 4, 5]`; `seq(0, 1, by = 0.25)` is `[0.0, 0.25, 0.5, 0.75, 1.0]`. The result is `Vec<Int>` if all arguments are `Int`, otherwise `Vec<Float>`. Elements are computed as `from + i * by` to avoid accumulating error, and `to` is included if it is reached within a tolerance of 1e-10 times `by`. `by = 0`, or `by` pointing away from `to`, is `E0407`. |
| `push` | `push(v, x) -> Vec<T>` | Returns a new vector with `x` appended. `x` must match the element type (an `Int` is promoted when `v` is `Vec<Float>`). `v.push(x)` on a mutable place is shorthand for `v = push(v, x)` (section 4.10). |

#### Constants

| Name | Value |
|---|---|
| `pi` | 3.141592653589793 (the closest Float to pi) |
| `e` | 2.718281828459045 (the closest Float to e) |

Constants are predeclared immutable bindings and may be shadowed. They do not affect number literals: `1e5` is still a Float literal.

### 8.2 Stage 2 data frames, statistics and seeded sampling

All of these are available without any import.

> **Backend note:** Data frames currently use a pure-Rust columnar backend (each column stored as a `Vec<Value>` with native `na`) and RFC 4180 CSV I/O. Polars, Arrow and Parquet support are planned for a later stage.

#### Data frame construction, CSV I/O and inspection

| Function | Signature | Behaviour |
|---|---|---|
| `data_frame` | `data_frame(col = vec, ...) -> DataFrame` | Constructs a data frame from named column vectors of equal length (mismatched lengths are `E0404`; duplicate names are `E0407`). Mixed `Int`/`Float` columns promote to `Float`. |
| `read_csv` | `read_csv(path) -> DataFrame` | Reads an RFC 4180 CSV file with a header row. Empty cells, `na` and `NA` parse as `na`. Each column's type is inferred as `Int`, `Float`, `Bool` or `String`. |
| `write_csv` | `write_csv(df, path) -> Unit` | Writes a data frame as an RFC 4180 CSV file with a header row. `na` is written as an empty cell so `read_csv` round-trips cleanly. |
| `nrow` | `nrow(df) -> Int` | Number of rows in a `DataFrame` or `GroupedDataFrame`. |
| `ncol` | `ncol(df) -> Int` | Number of columns in a `DataFrame` or `GroupedDataFrame`. |
| `names` | `names(df) -> Vec<String>` | Column names of a `DataFrame` or `GroupedDataFrame`, or field names of a `Record`. |
| `head` | `head(df, n = 6) -> DataFrame` | First `n` rows (`n` must be non-negative). |
| `tail` | `tail(df, n = 6) -> DataFrame` | Last `n` rows (`n` must be non-negative). |

Printing a `DataFrame` or `GroupedDataFrame` renders an aligned table with numeric columns right-aligned, truncated neatly past 20 rows. Columns can be accessed with member syntax (`df.col`) or string indexing (`df["col"]`), returning a `Vec<T>`.

#### Tidy pipe verbs

All tidy verbs take a `DataFrame` (or `GroupedDataFrame` where applicable) as their first argument so they compose naturally with `|>`.

| Function | Signature | Behaviour |
|---|---|---|
| `filter` | `filter(df, cond) -> DataFrame` | Evaluates `cond` row by row with columns in scope. Keeps rows where `cond` is `true`; `false` and `na` rows are dropped. |
| `mutate` | `mutate(df, col = expr, ...) -> DataFrame` | Evaluates each expression in column scope (vectors of length `nrow(df)` or scalars broadcast to all rows), adding or replacing columns in order so later arguments can refer to earlier ones. |
| `select` | `select(df, col1, ...) -> DataFrame` | Keeps the named columns (bare identifiers or strings) in the given order. Duplicate selection is `E0407`. |
| `arrange` | `arrange(df, col, desc = false) -> DataFrame` | Sorts rows by `col` (bare identifier or string), ascending by default or descending when `desc = true`. `na` values are always placed last. |
| `group_by` | `group_by(df, col1, ...) -> GroupedDataFrame` | Marks grouping columns (bare identifiers or strings), validating that each exists. Groups preserve order of first appearance. |
| `summarise` | `summarise(df, name = expr, ...) -> DataFrame` | Evaluates each named summary expression per group (or over the whole frame if ungrouped) in column scope. Inside `summarise`, `count()` returns the group's row count (`Int`). Each summary expression must evaluate to a scalar. `summarize` is accepted as an alias. |
| `inner_join` | `inner_join(left, right, by) -> DataFrame` | Hash inner join on column name `by` (`String`). Duplicate non-key column names receive `_x` and `_y` suffixes. |
| `left_join` | `left_join(left, right, by) -> DataFrame` | Hash left join on column name `by` (`String`). Unmatched rows fill right-hand columns with `na`. Duplicate non-key column names receive `_x` and `_y` suffixes. |

#### Statistics and linear regression

| Function | Signature | Behaviour |
|---|---|---|
| `quantile` | `quantile(x, probs, na_rm = false)` | R Type 7 sample quantile with linear interpolation (`h = (n - 1) * p`). `probs` may be a scalar probability or a vector of probabilities in `[0.0, 1.0]`; returns `Float` or `Vec<Float>`. Empty input or out-of-range probabilities are `E0407`. |
| `cov` | `cov(x, y, na_rm = false) -> Float` | Sample covariance (denominator `n - 1`) of two equal-length numeric vectors. With `na_rm = true`, pairs containing `na` are dropped together. Fewer than 2 complete observations is `E0407`. |
| `cor` | `cor(x, y, na_rm = false) -> Float` | Pearson correlation coefficient of two equal-length numeric vectors. Pairwise complete observations are used when `na_rm = true`. Zero variance or fewer than 2 complete observations is `E0407`. |
| `lm` | `lm(formula, data) -> Record` | Ordinary least squares linear regression solved with pure-Rust Householder QR decomposition. `formula` must be a two-sided additive formula of column names (`y ~ x1 + x2`, constant `1` allowed). Rows with `na` in the response or any used predictor are dropped. Numeric (`Int`, `Float`), `Bool` (`true` = 1, `false` = 0) and categorical (`String`, dummy-coded with the alphabetically first level as reference, named `<col>_<level>`) predictors are supported. Rank-deficient designs or `n <= p` are `E0407`. |

The `Record` returned by `lm` contains these fields:

| Field | Type | Meaning |
|---|---|---|
| `coefficients` | `Record` | Estimated coefficients keyed by term name (`(Intercept)`, predictor names, and dummy term names). |
| `std_errors` | `Record` | Standard errors of the coefficient estimates, keyed by term name. |
| `t_values` | `Record` | t-statistics (`estimate / std_error`), keyed by term name. |
| `r_squared` | `Float` | Coefficient of determination (R^2). |
| `adj_r_squared` | `Float` | Adjusted R^2. |
| `sigma` | `Float` | Residual standard error (`sqrt(RSS / df_residual)`). |
| `df_residual` | `Int` | Residual degrees of freedom (`n - p`). |
| `n` | `Int` | Number of complete observations used in the fit. |
| `fitted` | `Vec<Float>` | Fitted response values for the used observations. |
| `residuals` | `Vec<Float>` | Residuals (`y - fitted`) for the used observations. |

#### Seeded sampling

Sampling functions use a deterministic pure-Rust PRNG (SplitMix64 seeding Xoshiro256**) so calls with the same `seed` always produce identical output across platforms.

| Function | Signature | Behaviour |
|---|---|---|
| `runif` | `runif(n, min = 0.0, max = 1.0, seed = 42) -> Vec<Float>` | Generates `n` uniform random draws in `[min, max)`. Requires finite bounds with `min <= max`. |
| `rnorm` | `rnorm(n, mean = 0.0, sd = 1.0, seed = 42) -> Vec<Float>` | Generates `n` normal random draws using the Box-Muller transform. Requires finite `mean` and non-negative finite `sd`. |
| `sample` | `sample(x, n, replace = false, seed = 42) -> Vec<T>` | Samples `n` elements from vector `x`, without replacement by default (`n <= length(x)`) or with replacement when `replace = true`. |

### 8.3 Planned modules for later stages

These modules are specified in later stages. Names here are indicative; the module system (`use`) is itself a later-stage feature, and some functions may remain available without an import.

| Area | Planned contents | Engine (from the design plan) |
|---|---|---|
| Data frames (columnar/lazy) and Parquet | `read_parquet`, `write_parquet`; lazy execution and larger-than-memory data (replacing or complementing the current pure-Rust CSV backend) | Polars, Arrow and Parquet |
| Linear algebra | `matrix`, `vector`, matrix arithmetic, `solve_linear`, `qr`, `svd`, `eigenvalues`, sparse matrices | faer, with nalgebra, ndarray and sprs where needed |
| Random number streams | `random(seed)` generators with independent seeded streams per thread or task, recorded in results (building on the current seeded `runif`, `rnorm` and `sample`) | rand, rand_chacha |
| Distributions and statistical models | density, distribution, quantile and random functions for common distributions; hypothesis tests; `glm` and richer formula syntax; `bootstrap` and permutation methods run in parallel with fixed seeds | statrs, linfa, sammet's own code checked against reference results |
| Symbolic maths | `expr`, `simplify`, `diff`, `integrate`, `solve`, Gröbner bases, `check_solution`, with results checked by substituting back and derivation logs kept | Alkahest (`alkahest-cas`, pinned version) |
| Differential equations and optimisation | `solve_ode` (for example `method = "rk45"`), `fit_curve` with non-linear formulas, `optimise` and root finding, linear and quadratic programming | diffsol, ode_solvers, argmin, levenberg-marquardt, good_lp, highs, clarabel |
| Units | unit catalogue, conversion and dimensional checking (section 6) | uom or Alkahest units |
| Parallelism and supercomputing | `parallel_map`, thread control, batch mode records, later MPI | rayon, later rsmpi |
| AI access | not a module: `sammet mcp` starts the MCP server, with tools such as `check_program`, `run_program`, `explain_error` and `describe_functions`, using the JSON error format of section 7.3 | rmcp |

Every built-in function, now and later, will also have a machine-readable description (name, purpose, parameters, types, units, defaults, `na` behaviour and examples) for AI tools, as described in section 8 of the design plan.

## Appendix A: Implementation status

| Feature | Implemented | Parsed, later stage | Reserved |
|---|---|---|---|
| `let`, `let mut`, shadowing, assignment, index assignment | yes (Stage 1) | | |
| `fn` with optional types, implicit and explicit return, recursion | yes (Stage 1) | | |
| Default parameter values | | | yes |
| Anonymous functions `\|x\| ...`, trailing block arguments | | | yes |
| `if`/`else` expressions, `while`, `for ... in`, `break`, `continue` | yes (Stage 1) | | |
| `break` with a value, `loop`, `match` | | | yes |
| `Int`, `Float`, `Bool`, `String`, `Vec<T>`, `Na`, `Unit`, `Fn` | yes (Stage 1) | | |
| `DataFrame`, `GroupedDataFrame`, `Record` | yes (Stage 2) | | |
| Numeric promotion, element-wise arithmetic, scalar broadcasting | yes (Stage 1) | | |
| `na` propagation and three-valued logic | yes (Stage 1) | | |
| Half-open `Int` ranges `a..b` | yes (Stage 1) | | |
| Float or unit ranges, inclusive range `..=` | | | yes |
| Pipe `\|>` into the first argument | yes (Stage 1) | | |
| Pipe placeholder | | | yes |
| Positional and named arguments | yes (Stage 1) | | |
| 0-based indexing with `Int` on vectors | yes (Stage 1) | | |
| String indexing on `DataFrame`, `GroupedDataFrame` and `Record` | yes (Stage 2) | | |
| Vector slicing | | | yes |
| `v.push(x)` | yes (Stage 1) | | |
| Member access `.name` on `DataFrame`, `GroupedDataFrame` and `Record` | yes (Stage 2) | | |
| Other member access and method calls | | yes | |
| Two-sided additive formulas in `lm(formula, data)` | yes (Stage 2) | | |
| Standalone formulas, one-sided formulas, non-linear formulas | | yes | |
| Unit literals and unit-annotated types | | yes | |
| Dimensional checking | | later stage (not parsed separately) | |
| Human-readable errors with codes, location, source line and carets | yes (Stage 1) | | |
| JSON errors (`--json`) | | later stage | |
| Core built-ins and constants (section 8.1) | yes (Stage 1) | | |
| Pure-Rust columnar `DataFrame`, CSV I/O, tidy pipe verbs (section 8.2) | yes (Stage 2) | | |
| `quantile`, `cov`, `cor`, `lm` (section 8.2) | yes (Stage 2) | | |
| Seeded sampling `runif`, `rnorm`, `sample` (section 8.2) | yes (Stage 2) | | |
| Polars backend, Parquet I/O, Cranelift JIT, Alkahest, MCP server | | later stage | |
| Modules and `use` | | | yes |
| Hexadecimal, octal and binary literals, raw and multi-line strings | | | yes |

## Appendix B: worked example

This program uses only Stage 1 core features. It is the design plan's simulation example rewritten without the later-stage random number generator, using a simple linear congruential generator instead.

```sammet
#!/usr/bin/env sammet
# Random walk with a simple, fully reproducible generator (illustration only).

fn next_state(state: Int) -> Int {
    (state * 1103515245 + 12345) % 2147483648
}

fn to_unit(state: Int) -> Float {
    state / 2147483648           # `/` always gives a Float
}

fn simulate(steps: Int, seed: Int) -> Vec<Float> {
    let mut state = seed
    let mut path = [0.0]
    for i in 1..steps {
        state = next_state(state)
        let step = if to_unit(state) < 0.5 { -1.0 } else { 1.0 }
        path.push(path[i - 1] + step)
    }
    path
}

let path = simulate(1000, seed = 42)

print("steps:", length(path))                  # -> steps: 1000
print("mean position:", round(mean(path), 2))
print("spread:", round(sd(path), 2))
print("range:", range(path))

# element-wise arithmetic, broadcasting and missing values
let heights = [12.1, na, 15.4, 9.8]
print(heights * 2)                             # -> [24.2, na, 30.8, 19.6]
print(mean(heights))                           # -> na
print(round(mean(heights, na_rm = true), 2))   # -> 12.43
print(heights != na)                           # -> [true, false, true, true]

# pipe
heights |> max(na_rm = true) |> print()        # -> 15.4
```

## Appendix C: open questions

1. **File extension.** Settled: the extension is `.sam` (section 2). The earlier proposal, `.smt`, was dropped because GitHub Linguist treats `.smt` as SMT-LIB (and `.st` as Smalltalk), while `.sam` is unassigned.
2. **Integer division.** Whether to add a function (for example `div(a, b)`) or an operator for integer division.
3. **Conversions.** Names for explicit conversions between `Int`, `Float` and `String` (for example `to_float`, `to_int`, `to_string`), which are needed early.
4. **Element-wise logical operations** on `Vec<Bool>` (for example `all`, `any`, and element-wise and/or).
5. **Unicode identifiers**, after considering look-alike characters.
6. **Unit catalogue and affine units**, settled with the units stage.
7. **Data frame row numbering** and how it relates to 0-based vector indexing, settled with the data frame specification.
