//! Static checker for sammet programs (`sammet check`, section 5.2).
//!
//! The checker resolves names, checks mutability, the placement of `break`,
//! `continue` and `return`, argument counts and names for known functions,
//! and types wherever annotations, literals or built-in signatures make them
//! known. It rejects later-stage features (formulas, units and member access)
//! with `E0390`. Unlike the lexer and parser, it reports every error it
//! finds, in source order.

pub mod builtins;
pub mod types;

use std::collections::HashMap;
use std::rc::Rc;

use sammet_syntax::ast::*;
use sammet_syntax::{Diagnostic, Span};

use builtins::{bind_args, describe_arg_error, ArgError, ArgSource, BuiltinSig, CONSTANTS};
pub use types::Ty;
use types::{binary_ty, resolve_type_expr, resolve_type_quiet};

/// A checker that keeps the top-level bindings of every program it accepts,
/// so a REPL can check one input at a time.
#[derive(Clone, Debug, Default)]
pub struct Checker {
    globals: HashMap<String, BindInfo>,
}

impl Checker {
    pub fn new() -> Self {
        Checker::default()
    }

    /// Checks a program. On success the program's top-level bindings are
    /// remembered for later programs; on failure all errors are returned in
    /// source order and nothing is remembered.
    pub fn check_program(&mut self, program: &Program) -> Result<(), Vec<Diagnostic>> {
        let mut cx = Ctx::default();
        cx.scopes.push(prelude());
        cx.scopes.push(Scope {
            names: self.globals.clone(),
            deferred: Vec::new(),
        });
        cx.check_stmts(&program.stmts);
        if cx.errors.is_empty() {
            self.globals = cx.scopes.pop().map(|s| s.names).unwrap_or_default();
            Ok(())
        } else {
            let mut errors = cx.errors;
            errors.sort_by_key(|d| (d.span.file, d.span.start, d.span.line, d.span.col));
            errors.dedup();
            Err(errors)
        }
    }
}

/// Checks one program with a fresh checker.
pub fn check(program: &Program) -> Result<(), Vec<Diagnostic>> {
    Checker::new().check_program(program)
}

#[derive(Clone, Debug)]
enum BindKind {
    Var { mutable: bool },
    Func(Rc<FnDecl>),
    Builtin(&'static BuiltinSig),
    Const,
}

#[derive(Clone, Debug)]
struct BindInfo {
    kind: BindKind,
    ty: Ty,
    span: Option<Span>,
    /// How many function bodies enclose the declaration.
    fn_level: usize,
    /// Short source preview of the initial value, for help messages.
    init: Option<String>,
}

#[derive(Default)]
struct Scope {
    names: HashMap<String, BindInfo>,
    /// Functions declared in this block, checked when the block ends so they
    /// can refer to any immutable binding of the block (section 4.4).
    deferred: Vec<Rc<FnDecl>>,
}

fn prelude() -> Scope {
    let mut names = HashMap::new();
    for b in builtins::BUILTINS {
        names.insert(
            b.name.to_string(),
            BindInfo {
                kind: BindKind::Builtin(b),
                ty: Ty::Fn,
                span: None,
                fn_level: 0,
                init: None,
            },
        );
    }
    for (name, _) in CONSTANTS {
        names.insert(
            name.to_string(),
            BindInfo {
                kind: BindKind::Const,
                ty: Ty::Float,
                span: None,
                fn_level: 0,
                init: None,
            },
        );
    }
    Scope {
        names,
        deferred: Vec::new(),
    }
}

#[derive(Default)]
struct Ctx {
    scopes: Vec<Scope>,
    fn_level: usize,
    loop_depth: usize,
    fn_names: Vec<String>,
    errors: Vec<Diagnostic>,
    /// (function, name) pairs already reported as `E0309`, so each capture is
    /// reported once.
    captures: std::collections::HashSet<(String, String)>,
    /// Greater than zero while checking an expression inside a tidy verb
    /// (`filter`, `mutate`, `summarise`, `lm` formula) where bare identifiers
    /// may refer to data frame columns.
    tidy_depth: usize,
    /// Greater than zero while checking a summary expression inside
    /// `summarise`/`summarize`, where `count()` is available.
    summarise_depth: usize,
}

/// A place (`x`, `v[i]`, `m[i][j]`) that passed the mutability checks.
struct Place {
    name: String,
    scope: usize,
    depth: usize,
    ty: Ty,
}

/// Levenshtein distance, for "did you mean" suggestions.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// A short preview of a simple expression for help text.
fn preview(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Float(f) => format!("{f:?}"),
        ExprKind::Str(s) => format!("{s:?}"),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Na => "na".to_string(),
        ExprKind::Ident(n) => n.clone(),
        ExprKind::Vector(v) if v.is_empty() => "[]".to_string(),
        _ => "...".to_string(),
    }
}

fn root_name(e: &Expr) -> Option<(&str, Span)> {
    match &e.kind {
        ExprKind::Ident(n) => Some((n, e.span)),
        ExprKind::Index { target, .. } => root_name(target),
        _ => None,
    }
}

impl Ctx {
    fn error(&mut self, d: Diagnostic) {
        self.errors.push(d);
    }

    fn declare(&mut self, name: &str, info: BindInfo) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.names.insert(name.to_string(), info);
        }
    }

    fn var(&self, mutable: bool, ty: Ty, span: Span, init: Option<String>) -> BindInfo {
        BindInfo {
            kind: BindKind::Var { mutable },
            ty,
            span: Some(span),
            fn_level: self.fn_level,
            init,
        }
    }

    fn lookup(&self, name: &str) -> Option<(usize, &BindInfo)> {
        self.scopes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, s)| s.names.get(name).map(|b| (i, b)))
    }

    fn resolve_type(&mut self, t: &TypeExpr) -> Ty {
        let mut errs = Vec::new();
        let ty = resolve_type_expr(t, &mut errs);
        self.errors.extend(errs);
        ty
    }

    // ----- blocks and statements --------------------------------------------

    /// Checks statements in the current (already pushed) scope and returns
    /// the type of the block's value.
    fn check_stmts(&mut self, stmts: &[Stmt]) -> Ty {
        // Hoisting: functions are visible from the start of their block.
        for s in stmts {
            if let StmtKind::Fn(d) = &s.kind {
                let info = BindInfo {
                    kind: BindKind::Func(d.clone()),
                    ty: Ty::Fn,
                    span: Some(d.name.span),
                    fn_level: self.fn_level,
                    init: None,
                };
                self.declare(&d.name.name, info);
                if let Some(scope) = self.scopes.last_mut() {
                    scope.deferred.push(d.clone());
                }
            }
        }
        let mut last = Ty::Unit;
        for (i, s) in stmts.iter().enumerate() {
            let t = self.check_stmt(s);
            if i + 1 == stmts.len() {
                last = match s.kind {
                    StmtKind::Expr(_) => t,
                    _ => Ty::Unit,
                };
            }
        }
        let deferred = self
            .scopes
            .last_mut()
            .map(|s| std::mem::take(&mut s.deferred))
            .unwrap_or_default();
        for d in deferred {
            self.check_fn_body(&d);
        }
        last
    }

    fn check_block(&mut self, b: &Block) -> Ty {
        self.scopes.push(Scope::default());
        let t = self.check_stmts(&b.stmts);
        self.scopes.pop();
        t
    }

    fn check_fn_body(&mut self, d: &FnDecl) {
        self.scopes.push(Scope::default());
        let saved_loop = std::mem::replace(&mut self.loop_depth, 0);
        self.fn_level += 1;
        self.fn_names.push(d.name.name.clone());

        let mut seen: HashMap<&str, Span> = HashMap::new();
        for p in &d.params {
            if let Some(first) = seen.get(p.name.name.as_str()) {
                self.error(
                    Diagnostic::check(
                        "E0308",
                        format!(
                            "duplicate parameter name `{}` in function `{}`",
                            p.name.name, d.name.name
                        ),
                        p.name.span,
                    )
                    .with_label("used again here")
                    .with_secondary(*first, "first used here")
                    .with_help("give each parameter a different name"),
                );
            } else {
                seen.insert(&p.name.name, p.name.span);
            }
            let ty = match &p.ty {
                Some(t) => self.resolve_type(t),
                None => Ty::Unknown,
            };
            let info = self.var(false, ty, p.name.span, None);
            self.declare(&p.name.name, info);
        }
        if let Some(r) = &d.ret {
            self.resolve_type(r);
        }
        self.check_block(&d.body);

        self.fn_names.pop();
        self.fn_level -= 1;
        self.loop_depth = saved_loop;
        self.scopes.pop();
    }

    fn check_stmt(&mut self, s: &Stmt) -> Ty {
        match &s.kind {
            StmtKind::Let(l) => {
                let vt = self.check_expr(&l.value);
                let ty = match &l.ty {
                    Some(ann) => {
                        let at = self.resolve_type(ann);
                        if !at.accepts(&vt) {
                            self.error(
                                Diagnostic::check(
                                    "E0306",
                                    format!(
                                        "mismatched types: `{}` is declared as `{at}` but the value has type `{vt}`",
                                        l.name.name
                                    ),
                                    l.value.span,
                                )
                                .with_label(format!("expected `{at}`, found `{vt}`"))
                                .with_secondary(ann.span, "type declared here"),
                            );
                        }
                        if at.is_known() && !at.has_na() {
                            at
                        } else {
                            vt
                        }
                    }
                    None => vt,
                };
                let info = self.var(l.mutable, ty, l.name.span, Some(preview(&l.value)));
                self.declare(&l.name.name, info);
                Ty::Unit
            }
            StmtKind::Fn(_) => Ty::Unit,
            StmtKind::While { cond, body } => {
                self.check_condition(cond, "`while`");
                self.loop_depth += 1;
                self.check_block(body);
                self.loop_depth -= 1;
                Ty::Unit
            }
            StmtKind::For { var, iter, body } => {
                let it = self.check_expr(iter);
                let elem = match it {
                    Ty::Vec(inner) => *inner,
                    Ty::Unknown | Ty::Na => Ty::Unknown,
                    other => {
                        self.error(
                            Diagnostic::check(
                                "E0306",
                                format!("cannot iterate over a value of type `{other}`"),
                                iter.span,
                            )
                            .with_label("not a vector")
                            .with_help("`for` iterates over a vector or a range such as `0..n`"),
                        );
                        Ty::Unknown
                    }
                };
                self.scopes.push(Scope::default());
                let info = self.var(false, elem, var.span, None);
                self.declare(&var.name, info);
                self.loop_depth += 1;
                self.check_block(body);
                self.loop_depth -= 1;
                self.scopes.pop();
                Ty::Unit
            }
            StmtKind::Return(value) => {
                if let Some(v) = value {
                    self.check_expr(v);
                }
                if self.fn_level == 0 {
                    self.error(
                        Diagnostic::check("E0304", "`return` outside a function", s.span)
                            .with_label("not inside a function")
                            .with_help("`return` can only be used inside a `fn` body"),
                    );
                }
                Ty::Unit
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.loop_depth == 0 {
                    let word = if matches!(s.kind, StmtKind::Break) {
                        "break"
                    } else {
                        "continue"
                    };
                    self.error(
                        Diagnostic::check("E0303", format!("`{word}` outside a loop"), s.span)
                            .with_label("not inside a `while` or `for` loop"),
                    );
                }
                Ty::Unit
            }
            StmtKind::Assign { target, value } => {
                let vt = self.check_expr(value);
                if let Some(place) = self.check_place(target, "assign to") {
                    if !place.ty.accepts(&vt) {
                        let what = if place.depth == 0 {
                            format!("`{}`, which has type `{}`", place.name, place.ty)
                        } else {
                            format!(
                                "an element of `{}`, which has type `{}`",
                                place.name, place.ty
                            )
                        };
                        self.error(
                            Diagnostic::check(
                                "E0306",
                                format!("cannot assign a value of type `{vt}` to {what}"),
                                value.span,
                            )
                            .with_label(format!("expected `{}`", place.ty))
                            .with_note("a mutable binding keeps the type of its first value"),
                        );
                    } else if place.depth == 0 && place.ty.has_na() && vt.is_known() && vt != Ty::Na
                    {
                        self.refine(&place, vt);
                    }
                }
                Ty::Unit
            }
            StmtKind::Expr(e) => self.check_expr(e),
        }
    }

    /// Narrows a binding whose type was not yet known, such as `let mut v = []`.
    fn refine(&mut self, place: &Place, ty: Ty) {
        if let Some(info) = self.scopes[place.scope].names.get_mut(&place.name) {
            info.ty = ty;
        }
    }

    fn check_condition(&mut self, cond: &Expr, what: &str) {
        let t = self.check_expr(cond);
        if !matches!(t, Ty::Bool | Ty::Na | Ty::Unknown) {
            self.error(
                Diagnostic::check(
                    "E0306",
                    format!("the condition of {what} must be `Bool`, found `{t}`"),
                    cond.span,
                )
                .with_label("expected `Bool`")
                .with_help("numbers, strings and vectors are not treated as true or false; compare explicitly, for example `x != 0`"),
            );
        }
    }

    /// Checks the target of an assignment or `push`: the root must be a
    /// `let mut` binding of the current function.
    fn check_place(&mut self, target: &Expr, action: &str) -> Option<Place> {
        let mut depth = 0;
        let mut cur = target;
        while let ExprKind::Index { target: t, index } = &cur.kind {
            let it = self.check_expr(index);
            self.check_index_ty(&it, index.span);
            depth += 1;
            cur = t;
        }
        let ExprKind::Ident(name) = &cur.kind else {
            self.error(
                Diagnostic::check(
                    "E0302",
                    format!("cannot {action} this expression"),
                    target.span,
                )
                .with_label("not a mutable binding")
                .with_help("`v.push(x)` needs a `let mut` binding such as `v`; use `push(v, x)` to build a new vector"),
            );
            self.check_expr(target);
            return None;
        };
        let span = cur.span;
        let Some((scope, info)) = self.lookup(name) else {
            self.unknown_name(name, span);
            return None;
        };
        let info = info.clone();
        match info.kind {
            BindKind::Var { mutable: true } => {
                if info.fn_level < self.fn_level {
                    self.mutable_capture(name, span, info.span);
                    return None;
                }
            }
            BindKind::Var { mutable: false } => {
                let mut d = Diagnostic::check(
                    "E0302",
                    format!("cannot {action} immutable binding `{name}`"),
                    span,
                )
                .with_label(format!("`{name}` was not declared with `mut`"));
                if let Some(decl) = info.span {
                    match &info.init {
                        Some(init) => {
                            d = d.with_help(format!(
                                "declare it as mutable: `let mut {name} = {init}` (line {})",
                                decl.line
                            ))
                        }
                        None => {
                            d = d.with_help(format!(
                                "`{name}` is a parameter or loop variable; copy it first with `let mut {name} = {name}`"
                            ))
                        }
                    }
                }
                self.error(d);
                return None;
            }
            BindKind::Func(_) => {
                self.error(
                    Diagnostic::check("E0302", format!("cannot {action} function `{name}`"), span)
                        .with_label("functions cannot be reassigned"),
                );
                return None;
            }
            BindKind::Builtin(_) => {
                self.error(
                    Diagnostic::check(
                        "E0302",
                        format!("cannot {action} built-in function `{name}`"),
                        span,
                    )
                    .with_label("built-in functions cannot be reassigned")
                    .with_help(format!(
                        "use a different name, or shadow it with `let {name} = ...`"
                    )),
                );
                return None;
            }
            BindKind::Const => {
                self.error(
                    Diagnostic::check("E0302", format!("cannot {action} constant `{name}`"), span)
                        .with_label("constants cannot be reassigned")
                        .with_help(format!(
                            "shadow it with `let {name} = ...` if you need a different value"
                        )),
                );
                return None;
            }
        }
        let mut ty = info.ty.clone();
        for _ in 0..depth {
            ty = match ty {
                Ty::Vec(inner) => *inner,
                Ty::Unknown | Ty::Na => Ty::Unknown,
                other => {
                    self.error(
                        Diagnostic::check(
                            "E0306",
                            format!("cannot index a value of type `{other}`"),
                            target.span,
                        )
                        .with_label("not a vector"),
                    );
                    return None;
                }
            };
        }
        Some(Place {
            name: name.clone(),
            scope,
            depth,
            ty,
        })
    }

    fn check_index_ty(&mut self, t: &Ty, span: Span) {
        if !matches!(t, Ty::Int | Ty::Na | Ty::Unknown) {
            self.error(
                Diagnostic::check(
                    "E0306",
                    format!("a vector index must be `Int`, found `{t}`"),
                    span,
                )
                .with_label("expected `Int`")
                .with_help("slicing with ranges or vectors arrives in a later stage"),
            );
        }
    }

    fn check_str_index_ty(&mut self, t: &Ty, span: Span, what: &str) {
        if !matches!(t, Ty::Str | Ty::Na | Ty::Unknown) {
            self.error(
                Diagnostic::check(
                    "E0306",
                    format!("a {what} index must be `String`, found `{t}`"),
                    span,
                )
                .with_label("expected `String`"),
            );
        }
    }

    fn mutable_capture(&mut self, name: &str, span: Span, decl: Option<Span>) {
        let fname = self.fn_names.last().cloned().unwrap_or_default();
        if !self.captures.insert((fname.clone(), name.to_string())) {
            return;
        }
        let mut d = Diagnostic::check(
            "E0309",
            format!(
                "function `{fname}` cannot refer to `{name}`, a mutable binding of an enclosing scope"
            ),
            span,
        )
        .with_label("mutable binding from outside the function")
        .with_help(format!("pass `{name}` in as a parameter, or make it immutable"))
        .with_note("functions may only use their parameters, their own bindings and immutable bindings from outside");
        if let Some(decl) = decl {
            d = d.with_secondary(decl, "declared with `let mut` here");
        }
        self.error(d);
    }

    fn unknown_name(&mut self, name: &str, span: Span) {
        let mut d = Diagnostic::check("E0301", format!("unknown name `{name}`"), span)
            .with_label("not found in this scope");
        let limit = if name.chars().count() <= 3 { 1 } else { 2 };
        let mut best: Option<(usize, String, BindKind)> = None;
        for scope in &self.scopes {
            for (cand, info) in &scope.names {
                let dist = edit_distance(name, cand);
                if dist == 0 || dist > limit || dist >= cand.chars().count() {
                    continue;
                }
                let better = match &best {
                    None => true,
                    Some((bd, bn, _)) => dist < *bd || (dist == *bd && cand < bn),
                };
                if better {
                    best = Some((dist, cand.clone(), info.kind.clone()));
                }
            }
        }
        if let Some((_, cand, kind)) = best {
            let what = match kind {
                BindKind::Builtin(_) => "a built-in function",
                BindKind::Func(_) => "a function",
                BindKind::Const => "a constant",
                BindKind::Var { .. } => "a binding",
            };
            d = d.with_help(format!("{what} with a similar name exists: `{cand}`"));
        }
        self.error(d);
    }

    fn not_supported(&mut self, what: String, span: Span, note: &str) {
        self.error(
            Diagnostic::check(
                "E0390",
                format!("{what} parsed but not yet supported in this version"),
                span,
            )
            .with_label("not yet supported")
            .with_note(note.to_string()),
        );
    }

    // ----- expressions --------------------------------------------------------

    fn check_name(&mut self, name: &str, span: Span) -> Ty {
        let Some((_, info)) = self.lookup(name) else {
            if self.tidy_depth > 0 {
                return Ty::Unknown;
            }
            self.unknown_name(name, span);
            return Ty::Unknown;
        };
        let info = info.clone();
        match info.kind {
            BindKind::Var { mutable } => {
                if self.tidy_depth > 0 {
                    // A data frame column may shadow an outer binding of a
                    // different type, so tidy expressions defer the column's
                    // type check to run time.
                    return Ty::Unknown;
                }
                if mutable && info.fn_level < self.fn_level {
                    self.mutable_capture(name, span, info.span);
                }
                info.ty
            }
            BindKind::Func(_) | BindKind::Builtin(_) => Ty::Fn,
            BindKind::Const => Ty::Float,
        }
    }

    fn check_expr(&mut self, e: &Expr) -> Ty {
        match &e.kind {
            ExprKind::Int(_) => Ty::Int,
            ExprKind::Float(_) => Ty::Float,
            ExprKind::Str(_) => Ty::Str,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Na => Ty::Na,
            ExprKind::Unit => Ty::Unit,
            ExprKind::Ident(name) => self.check_name(name, e.span),
            ExprKind::Vector(items) => {
                let mut elem = Ty::Na;
                let mut ok = true;
                for item in items {
                    let t = self.check_expr(item);
                    if !ok {
                        continue;
                    }
                    match Ty::unify(&elem, &t) {
                        Some(u) => elem = u,
                        None => {
                            ok = false;
                            self.error(
                                Diagnostic::check(
                                    "E0306",
                                    format!(
                                        "vector elements must all have the same type: found `{elem}` and `{t}`"
                                    ),
                                    item.span,
                                )
                                .with_label(format!("this element has type `{t}`"))
                                .with_help("a vector holds values of one type; `Int` and `Float` mix to give `Float`"),
                            );
                        }
                    }
                }
                if ok {
                    Ty::vec_of(elem)
                } else {
                    Ty::Unknown
                }
            }
            ExprKind::Unary { op, operand } => {
                let t = self.check_expr(operand);
                self.check_unary(*op, t, e.span)
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let l = self.check_expr(lhs);
                let r = self.check_expr(rhs);
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    for (t, side) in [(&l, lhs), (&r, rhs)] {
                        if !matches!(t, Ty::Bool | Ty::Na | Ty::Unknown) {
                            self.error(
                                Diagnostic::check(
                                    "E0306",
                                    format!("`{}` needs `Bool` operands, found `{t}`", op.symbol()),
                                    side.span,
                                )
                                .with_label("expected `Bool`")
                                .with_note(
                                    "`&&` and `||` work on single `Bool` values, not vectors",
                                ),
                            );
                        }
                    }
                    return Ty::Bool;
                }
                match binary_ty(*op, &l, &r) {
                    Some(t) => t,
                    None => {
                        self.error(
                            Diagnostic::check(
                                "E0306",
                                format!("cannot apply `{}` to `{l}` and `{r}`", op.symbol()),
                                e.span,
                            )
                            .with_label("mismatched types")
                            .with_note(binary_note(*op, &l, &r)),
                        );
                        Ty::Unknown
                    }
                }
            }
            ExprKind::Range { start, end } => {
                for b in [start, end] {
                    let t = self.check_expr(b);
                    if !matches!(t, Ty::Int | Ty::Na | Ty::Unknown) {
                        self.error(
                            Diagnostic::check(
                                "E0306",
                                format!("range bounds must be `Int`, found `{t}`"),
                                b.span,
                            )
                            .with_label("expected `Int`")
                            .with_help("for Float sequences use `seq(from, to, by = ...)`"),
                        );
                    }
                }
                Ty::vec_of(Ty::Int)
            }
            ExprKind::Call { callee, args } => self.check_call(callee, args, e.span),
            ExprKind::Index { target, index } => {
                let t = self.check_expr(target);
                let it = self.check_expr(index);
                match t {
                    Ty::Vec(inner) => {
                        self.check_index_ty(&it, index.span);
                        *inner
                    }
                    Ty::DataFrame | Ty::GroupedDataFrame => {
                        self.check_str_index_ty(&it, index.span, "data frame");
                        Ty::vec_of(Ty::Unknown)
                    }
                    Ty::Record => {
                        self.check_str_index_ty(&it, index.span, "record");
                        Ty::Unknown
                    }
                    Ty::Unknown | Ty::Na => {
                        if !matches!(it, Ty::Int | Ty::Str | Ty::Na | Ty::Unknown) {
                            self.error(
                                Diagnostic::check(
                                    "E0306",
                                    format!("an index must be `Int` or `String`, found `{it}`"),
                                    index.span,
                                )
                                .with_label("expected `Int` or `String`"),
                            );
                        }
                        Ty::Unknown
                    }
                    other => {
                        self.check_index_ty(&it, index.span);
                        self.error(
                            Diagnostic::check(
                                "E0306",
                                format!("cannot index a value of type `{other}`"),
                                target.span,
                            )
                            .with_label("not a vector, data frame or record"),
                        );
                        Ty::Unknown
                    }
                }
            }
            ExprKind::Member { target, name } => {
                let t = self.check_expr(target);
                match t {
                    Ty::DataFrame | Ty::GroupedDataFrame => Ty::vec_of(Ty::Unknown),
                    Ty::Record | Ty::Unknown | Ty::Na => Ty::Unknown,
                    _ => {
                        self.not_supported(
                            format!("member access `.{}` is", name.name),
                            name.span,
                            "member access is supported on data frames and records; `v.push(x)` is the only vector method",
                        );
                        Ty::Unknown
                    }
                }
            }
            ExprKind::MethodCall {
                target,
                method,
                args,
            } => {
                if method.name == "push" {
                    self.check_push_method(target, args, e.span);
                    Ty::Unit
                } else {
                    self.check_expr(target);
                    for a in args {
                        self.check_expr(&a.value);
                    }
                    self.not_supported(
                        format!("method calls such as `.{}()` are", method.name),
                        method.span,
                        "objects and their methods arrive in a later stage; `v.push(x)` is the only method in Stage 1",
                    );
                    Ty::Unknown
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.check_condition(cond, "`if`");
                let t = self.check_block(then_block);
                match else_branch {
                    None => Ty::Unit,
                    Some(e) => {
                        let et = self.check_expr(e);
                        Ty::unify(&t, &et).unwrap_or(Ty::Unknown)
                    }
                }
            }
            ExprKind::Block(b) => self.check_block(b),
            ExprKind::Formula { .. } => {
                self.not_supported(
                    "formulas are".to_string(),
                    e.span,
                    "formulas arrive with the statistics stage",
                );
                Ty::Unknown
            }
            ExprKind::UnitLiteral { value, .. } => {
                self.check_expr(value);
                self.not_supported(
                    "unit literals are".to_string(),
                    e.span,
                    "units and dimensional checking arrive with the units stage",
                );
                Ty::Unknown
            }
        }
    }

    fn check_unary(&mut self, op: UnaryOp, t: Ty, span: Span) -> Ty {
        let ok = match op {
            UnaryOp::Neg => match &t {
                Ty::Int | Ty::Float | Ty::Na | Ty::Unknown => true,
                Ty::Vec(inner) => matches!(**inner, Ty::Int | Ty::Float | Ty::Na | Ty::Unknown),
                _ => false,
            },
            UnaryOp::Not => match &t {
                Ty::Bool | Ty::Na | Ty::Unknown => true,
                Ty::Vec(inner) => matches!(**inner, Ty::Bool | Ty::Na | Ty::Unknown),
                _ => false,
            },
        };
        if ok {
            match (op, t) {
                (UnaryOp::Not, Ty::Na) => Ty::Bool,
                (UnaryOp::Not, Ty::Vec(_)) => Ty::vec_of(Ty::Bool),
                (_, t) => t,
            }
        } else {
            let msg = match op {
                UnaryOp::Neg => format!("cannot negate a value of type `{t}`"),
                UnaryOp::Not => format!("`!` needs a `Bool`, found `{t}`"),
            };
            self.error(Diagnostic::check("E0306", msg, span).with_label("mismatched types"));
            Ty::Unknown
        }
    }

    fn check_push_method(&mut self, target: &Expr, args: &[Arg], span: Span) {
        let arg_tys: Vec<Ty> = args.iter().map(|a| self.check_expr(&a.value)).collect();
        if let Some(a) = args.iter().find(|a| a.name.is_some()) {
            let n = a.name.as_ref().map(|n| n.name.clone()).unwrap_or_default();
            self.error(
                Diagnostic::check(
                    "E0307",
                    format!("`push` has no parameter named `{n}`"),
                    a.value.span,
                )
                .with_label("unexpected named argument")
                .with_help("write `v.push(x)`"),
            );
            return;
        }
        if args.len() != 1 {
            self.error(
                Diagnostic::check(
                    "E0305",
                    format!("`.push` takes 1 argument but {} were given", args.len()),
                    span,
                )
                .with_label("wrong number of arguments")
                .with_help("write `v.push(x)`"),
            );
            return;
        }
        if root_name(target).is_none() {
            self.check_place(target, "push onto");
            return;
        }
        let Some(place) = self.check_place(target, "push onto") else {
            return;
        };
        let x = &arg_tys[0];
        match &place.ty {
            Ty::Vec(elem) => {
                if !elem.accepts(x) {
                    self.error(
                        Diagnostic::check(
                            "E0306",
                            format!("cannot push a value of type `{x}` onto a `{}`", place.ty),
                            args[0].value.span,
                        )
                        .with_label(format!("expected `{elem}`")),
                    );
                } else if place.depth == 0 && **elem == Ty::Na && x.is_known() && *x != Ty::Na {
                    self.refine(&place, Ty::vec_of(x.clone()));
                }
            }
            Ty::Unknown | Ty::Na => {}
            other => {
                self.error(
                    Diagnostic::check(
                        "E0306",
                        format!("`push` needs a vector, found `{other}`"),
                        target.span,
                    )
                    .with_label("not a vector"),
                );
            }
        }
    }

    fn arg_error(&mut self, fname: &str, err: ArgError, args: &[Arg], span: Span, sig: String) {
        let (code, msg) = describe_arg_error(fname, &err);
        let named: Vec<&Arg> = args.iter().filter(|a| a.name.is_some()).collect();
        let at = match &err {
            ArgError::Unknown { index, .. } | ArgError::Duplicate { index, .. } => named
                .get(*index)
                .and_then(|a| a.name.as_ref())
                .map_or(span, |n| n.span),
            _ => span,
        };
        let label = match &err {
            ArgError::Unknown { .. } => "unknown parameter name",
            ArgError::Duplicate { .. } => "given more than once",
            _ => "wrong number of arguments",
        };
        self.error(
            Diagnostic::check(code, msg, at)
                .with_label(label)
                .with_help(format!("the signature is `{sig}`")),
        );
    }

    fn check_tidy_expr(&mut self, e: &Expr, allow_count: bool) -> Ty {
        self.tidy_depth += 1;
        if allow_count {
            self.summarise_depth += 1;
        }
        let t = self.check_expr(e);
        if allow_count {
            self.summarise_depth -= 1;
        }
        self.tidy_depth -= 1;
        t
    }

    fn check_col_arg(&mut self, a: &Arg) {
        match &a.value.kind {
            ExprKind::Ident(_) | ExprKind::Str(_) => {}
            _ => {
                self.check_expr(&a.value);
            }
        }
    }

    fn check_data_frame_call(&mut self, args: &[Arg], span: Span) -> Ty {
        for a in args {
            if a.name.is_none() {
                self.error(
                    Diagnostic::check(
                        "E0307",
                        "arguments to `data_frame` must be named (`col = [...]`)",
                        a.value.span,
                    )
                    .with_label("missing column name")
                    .with_help("write `data_frame(x = [1, 2], y = [3, 4])`"),
                );
            }
            self.check_expr(&a.value);
        }
        let _ = span;
        Ty::DataFrame
    }

    fn check_filter_call(&mut self, args: &[Arg], span: Span) -> Ty {
        if args.len() != 2 {
            self.error(
                Diagnostic::check(
                    "E0305",
                    format!("`filter` takes 2 arguments but {} were given", args.len()),
                    span,
                )
                .with_label("wrong number of arguments")
                .with_help("the signature is `filter(df, cond)`"),
            );
            for a in args {
                self.check_tidy_expr(&a.value, false);
            }
            return Ty::DataFrame;
        }
        self.check_expr(&args[0].value);
        let cond_ty = self.check_tidy_expr(&args[1].value, false);
        if !matches!(cond_ty, Ty::Bool | Ty::Na | Ty::Unknown) {
            self.error(
                Diagnostic::check(
                    "E0306",
                    format!("the condition of `filter` must be `Bool`, found `{cond_ty}`"),
                    args[1].value.span,
                )
                .with_label("expected `Bool`"),
            );
        }
        Ty::DataFrame
    }

    fn check_mutate_or_summarise(&mut self, name: &str, args: &[Arg], span: Span) -> Ty {
        let is_summarise = matches!(name, "summarise" | "summarize");
        if args.is_empty() {
            self.error(
                Diagnostic::check(
                    "E0305",
                    format!("missing argument `df` in call to `{name}`"),
                    span,
                )
                .with_label("wrong number of arguments")
                .with_help(format!("the signature is `{name}(df, name = expr, ...)`")),
            );
            return Ty::DataFrame;
        }
        self.check_expr(&args[0].value);
        for a in &args[1..] {
            if a.name.is_none() {
                self.error(
                    Diagnostic::check(
                        "E0307",
                        format!("column arguments to `{name}` must be named (`col = expr`)"),
                        a.value.span,
                    )
                    .with_label("missing column name")
                    .with_help(format!("write `{name}(df, col = expr)`")),
                );
            }
            self.check_tidy_expr(&a.value, is_summarise);
        }
        Ty::DataFrame
    }

    fn check_select_or_group_by(&mut self, name: &str, args: &[Arg], span: Span) -> Ty {
        let ret = if name == "group_by" {
            Ty::GroupedDataFrame
        } else {
            Ty::DataFrame
        };
        if args.is_empty() {
            self.error(
                Diagnostic::check(
                    "E0305",
                    format!("missing argument `df` in call to `{name}`"),
                    span,
                )
                .with_label("wrong number of arguments")
                .with_help(format!("the signature is `{name}(df, col1, ...)`")),
            );
            return ret;
        }
        self.check_expr(&args[0].value);
        for a in &args[1..] {
            if let Some(n) = &a.name {
                self.error(
                    Diagnostic::check(
                        "E0307",
                        format!(
                            "`{name}` takes column names without `=`, found `{}`",
                            n.name
                        ),
                        n.span,
                    )
                    .with_label("unexpected named argument"),
                );
            }
            self.check_col_arg(a);
        }
        ret
    }

    fn check_arrange_call(&mut self, args: &[Arg], span: Span) -> Ty {
        if args.len() < 2 {
            self.error(
                Diagnostic::check(
                    "E0305",
                    "`arrange` needs a data frame and a column name",
                    span,
                )
                .with_label("missing argument")
                .with_help("the signature is `arrange(df, col, desc = false)`"),
            );
            if let Some(first) = args.first() {
                self.check_expr(&first.value);
            }
            return Ty::DataFrame;
        }
        self.check_expr(&args[0].value);
        self.check_col_arg(&args[1]);
        for a in &args[2..] {
            if let Some(n) = &a.name {
                if n.name != "desc" {
                    self.error(
                        Diagnostic::check(
                            "E0307",
                            format!("`arrange` has no parameter named `{}`", n.name),
                            n.span,
                        )
                        .with_label("unknown parameter name")
                        .with_help("the signature is `arrange(df, col, desc = false)`"),
                    );
                }
            } else if args.len() > 3 {
                self.error(
                    Diagnostic::check(
                        "E0305",
                        format!(
                            "`arrange` takes at most 3 arguments but {} were given",
                            args.len()
                        ),
                        span,
                    )
                    .with_label("wrong number of arguments"),
                );
                break;
            }
            let t = self.check_expr(&a.value);
            if !matches!(t, Ty::Bool | Ty::Na | Ty::Unknown) {
                self.error(
                    Diagnostic::check(
                        "E0306",
                        format!("`desc` of `arrange` must be `Bool`, found `{t}`"),
                        a.value.span,
                    )
                    .with_label("expected `Bool`"),
                );
            }
        }
        Ty::DataFrame
    }

    fn check_lm_call(&mut self, args: &[Arg], span: Span) -> Ty {
        let n_pos = args.iter().filter(|a| a.name.is_none()).count();
        let named: Vec<&str> = args
            .iter()
            .filter_map(|a| a.name.as_ref().map(|n| n.name.as_str()))
            .collect();
        let pos_args: Vec<&Arg> = args.iter().filter(|a| a.name.is_none()).collect();
        let named_args: Vec<&Arg> = args.iter().filter(|a| a.name.is_some()).collect();
        let sig = "lm(formula, data)";
        let binding = match bind_args(&["formula", "data"], 2, false, &[], n_pos, &named) {
            Ok(b) => b,
            Err(err) => {
                self.arg_error("lm", err, args, span, sig.to_string());
                for a in args {
                    if let ExprKind::Formula { lhs, rhs } = &a.value.kind {
                        if let Some(l) = lhs {
                            self.check_tidy_expr(l, false);
                        }
                        self.check_tidy_expr(rhs, false);
                    } else {
                        self.check_expr(&a.value);
                    }
                }
                return Ty::Record;
            }
        };
        let formula_arg = binding.slots[0].map(|src| match src {
            ArgSource::Positional(k) => pos_args[k],
            ArgSource::Named(k) => named_args[k],
        });
        let data_arg = binding.slots[1].map(|src| match src {
            ArgSource::Positional(k) => pos_args[k],
            ArgSource::Named(k) => named_args[k],
        });
        if let Some(fa) = formula_arg {
            match &fa.value.kind {
                ExprKind::Formula { lhs, rhs } => {
                    if let Some(l) = lhs {
                        self.check_tidy_expr(l, false);
                    } else {
                        self.error(
                            Diagnostic::check(
                                "E0306",
                                "`lm` needs a two-sided formula such as `y ~ x1 + x2`",
                                fa.value.span,
                            )
                            .with_label("missing response variable on left of `~`"),
                        );
                    }
                    self.check_tidy_expr(rhs, false);
                }
                _ => {
                    self.check_expr(&fa.value);
                }
            }
        }
        if let Some(da) = data_arg {
            let dt = self.check_expr(&da.value);
            if !matches!(
                dt,
                Ty::DataFrame | Ty::GroupedDataFrame | Ty::Na | Ty::Unknown
            ) {
                self.error(
                    Diagnostic::check(
                        "E0306",
                        format!("`data` argument to `lm` must be a `DataFrame`, found `{dt}`"),
                        da.value.span,
                    )
                    .with_label("expected `DataFrame`"),
                );
            }
        }
        Ty::Record
    }

    fn check_call(&mut self, callee: &Expr, args: &[Arg], span: Span) -> Ty {
        // Handle tidy verbs and `lm` before eagerly checking arguments, so
        // bare column names and formulas do not raise false errors.
        if let ExprKind::Ident(name) = &callee.kind {
            if self.summarise_depth > 0 && name == "count" && self.lookup("count").is_none() {
                if !args.is_empty() {
                    self.error(
                        Diagnostic::check(
                            "E0305",
                            format!("`count` takes 0 arguments but {} were given", args.len()),
                            span,
                        )
                        .with_label("wrong number of arguments")
                        .with_help("the signature is `count()`"),
                    );
                    for a in args {
                        self.check_expr(&a.value);
                    }
                }
                return Ty::Int;
            }
            if let Some((_, info)) = self.lookup(name) {
                if let BindKind::Builtin(sig) = info.kind {
                    match sig.name {
                        "data_frame" => return self.check_data_frame_call(args, span),
                        "filter" => return self.check_filter_call(args, span),
                        "mutate" | "summarise" | "summarize" => {
                            return self.check_mutate_or_summarise(sig.name, args, span);
                        }
                        "select" | "group_by" => {
                            return self.check_select_or_group_by(sig.name, args, span);
                        }
                        "arrange" => return self.check_arrange_call(args, span),
                        "lm" => return self.check_lm_call(args, span),
                        _ => {}
                    }
                }
            }
        }

        let arg_tys: Vec<Ty> = args.iter().map(|a| self.check_expr(&a.value)).collect();
        let n_pos = args.iter().filter(|a| a.name.is_none()).count();
        let named: Vec<&str> = args
            .iter()
            .filter_map(|a| a.name.as_ref().map(|n| n.name.as_str()))
            .collect();
        let pos_tys: Vec<&Ty> = args
            .iter()
            .zip(&arg_tys)
            .filter(|(a, _)| a.name.is_none())
            .map(|(_, t)| t)
            .collect();
        let named_tys: Vec<&Ty> = args
            .iter()
            .zip(&arg_tys)
            .filter(|(a, _)| a.name.is_some())
            .map(|(_, t)| t)
            .collect();
        let pos_args: Vec<&Arg> = args.iter().filter(|a| a.name.is_none()).collect();
        let named_args: Vec<&Arg> = args.iter().filter(|a| a.name.is_some()).collect();

        let ExprKind::Ident(name) = &callee.kind else {
            let t = self.check_expr(callee);
            if !matches!(t, Ty::Fn | Ty::Unknown) {
                self.error(
                    Diagnostic::check(
                        "E0306",
                        format!("a value of type `{t}` is not a function"),
                        callee.span,
                    )
                    .with_label("not a function"),
                );
            }
            return Ty::Unknown;
        };
        let Some((_, info)) = self.lookup(name) else {
            self.unknown_name(name, callee.span);
            return Ty::Unknown;
        };
        let info = info.clone();
        match &info.kind {
            BindKind::Func(d) => {
                let params: Vec<&str> = d.params.iter().map(|p| p.name.name.as_str()).collect();
                let sig = format!("{}({})", d.name.name, params.join(", "));
                match bind_args(&params, params.len(), false, &[], n_pos, &named) {
                    Err(err) => self.arg_error(name, err, args, span, sig),
                    Ok(binding) => {
                        for (i, slot) in binding.slots.iter().enumerate() {
                            let Some(src) = slot else { continue };
                            let Some(pty) = &d.params[i].ty else { continue };
                            let pt = resolve_type_quiet(pty);
                            let (at, aspan) = match src {
                                ArgSource::Positional(k) => (pos_tys[*k], pos_args[*k].value.span),
                                ArgSource::Named(k) => (named_tys[*k], named_args[*k].value.span),
                            };
                            if !pt.accepts(at) {
                                self.error(
                                    Diagnostic::check(
                                        "E0306",
                                        format!(
                                            "argument `{}` of `{}` must be `{pt}`, found `{at}`",
                                            params[i], d.name.name
                                        ),
                                        aspan,
                                    )
                                    .with_label(format!("expected `{pt}`"))
                                    .with_secondary(pty.span, "parameter type declared here"),
                                );
                            }
                        }
                    }
                }
                d.ret.as_ref().map_or(Ty::Unknown, resolve_type_quiet)
            }
            BindKind::Builtin(sig) => {
                let all = sig.all_params();
                match bind_args(
                    sig.params,
                    sig.required,
                    sig.variadic,
                    sig.options,
                    n_pos,
                    &named,
                ) {
                    Err(err) => {
                        self.arg_error(name, err, args, span, sig.signature());
                        Ty::Unknown
                    }
                    Ok(binding) => {
                        if matches!(sig.name, "min" | "max") && binding.extra.is_empty() {
                            self.error(
                                Diagnostic::check(
                                    "E0305",
                                    format!("`{}` needs at least one value", sig.name),
                                    span,
                                )
                                .with_label("no values given")
                                .with_help(format!("the signature is `{}`", sig.signature())),
                            );
                            return Ty::Unknown;
                        }
                        let slot_tys: Vec<Option<Ty>> = binding
                            .slots
                            .iter()
                            .map(|s| {
                                s.map(|src| match src {
                                    ArgSource::Positional(k) => pos_tys[k].clone(),
                                    ArgSource::Named(k) => named_tys[k].clone(),
                                })
                            })
                            .collect();
                        let extra: Vec<Ty> =
                            binding.extra.iter().map(|&k| pos_tys[k].clone()).collect();
                        debug_assert_eq!(slot_tys.len(), all.len());
                        builtin_ret(sig.name, &slot_tys, &extra)
                    }
                }
            }
            BindKind::Var { mutable } => {
                if *mutable && info.fn_level < self.fn_level {
                    self.mutable_capture(name, callee.span, info.span);
                }
                if !matches!(info.ty, Ty::Fn | Ty::Unknown | Ty::Na) {
                    self.error(
                        Diagnostic::check(
                            "E0306",
                            format!("`{name}` is not a function; it has type `{}`", info.ty),
                            callee.span,
                        )
                        .with_label("not a function"),
                    );
                }
                Ty::Unknown
            }
            BindKind::Const => {
                self.error(
                    Diagnostic::check(
                        "E0306",
                        format!("`{name}` is not a function; it has type `Float`"),
                        callee.span,
                    )
                    .with_label("not a function"),
                );
                Ty::Unknown
            }
        }
    }
}

fn binary_note(op: BinaryOp, l: &Ty, r: &Ty) -> String {
    if matches!(l, Ty::Bool) || matches!(r, Ty::Bool) {
        return "`Bool` is not a number; it supports only `!`, `&&`, `||`, `==` and `!=`"
            .to_string();
    }
    if matches!(l, Ty::Str) || matches!(r, Ty::Str) {
        return "strings support `+` (concatenation) and comparisons only".to_string();
    }
    let nested = |t: &Ty| matches!(t, Ty::Vec(inner) if inner.is_vec());
    if nested(l) || nested(r) {
        return "nested vectors do not support element-wise arithmetic in Stage 1".to_string();
    }
    format!("`{}` is not defined for these types", op.symbol())
}

/// The static return type of a built-in, given the argument types by
/// parameter slot and any extra (variadic) argument types.
fn builtin_ret(name: &str, slots: &[Option<Ty>], extra: &[Ty]) -> Ty {
    let x = slots.first().cloned().flatten().unwrap_or(Ty::Unknown);
    let float_like = |t: &Ty| match t {
        Ty::Int | Ty::Float => Ty::Float,
        Ty::Vec(inner) if inner.is_numeric() => Ty::vec_of(Ty::Float),
        _ => Ty::Unknown,
    };
    let numeric_like = |t: &Ty| match t {
        Ty::Int | Ty::Float => t.clone(),
        Ty::Vec(inner) if inner.is_numeric() => t.clone(),
        _ => Ty::Unknown,
    };
    let elem_num = |t: &Ty| -> Option<bool> {
        // Some(true) for Int, Some(false) for Float, None if not known.
        match t {
            Ty::Int => Some(true),
            Ty::Float => Some(false),
            Ty::Vec(inner) => match **inner {
                Ty::Int => Some(true),
                Ty::Float => Some(false),
                _ => None,
            },
            _ => None,
        }
    };
    match name {
        "print" => Ty::Unit,
        "typeof" => Ty::Str,
        "length" => Ty::Int,
        "sqrt" | "exp" | "ln" | "log10" | "sin" | "cos" | "tan" => float_like(&x),
        "abs" | "floor" | "ceil" | "round" => numeric_like(&x),
        "sum" => match elem_num(&x) {
            Some(true) => Ty::Int,
            Some(false) => Ty::Float,
            None => Ty::Unknown,
        },
        "mean" | "var" | "sd" | "median" => Ty::Float,
        "range" => match elem_num(&x) {
            Some(true) => Ty::vec_of(Ty::Int),
            Some(false) => Ty::vec_of(Ty::Float),
            None => Ty::Unknown,
        },
        "min" | "max" => {
            let kinds: Option<Vec<bool>> = extra.iter().map(elem_num).collect();
            match kinds {
                Some(k) if k.iter().all(|&i| i) => Ty::Int,
                Some(_) => Ty::Float,
                None => Ty::Unknown,
            }
        }
        "seq" => {
            let kinds: Option<Vec<bool>> = slots
                .iter()
                .map(|s| match s {
                    None => Some(true),
                    Some(t) => match t {
                        Ty::Int => Some(true),
                        Ty::Float => Some(false),
                        _ => None,
                    },
                })
                .collect();
            match kinds {
                Some(k) if k.iter().all(|&i| i) => Ty::vec_of(Ty::Int),
                Some(_) => Ty::vec_of(Ty::Float),
                None => Ty::Unknown,
            }
        }
        "push" => {
            let v = x;
            let item = slots.get(1).cloned().flatten().unwrap_or(Ty::Unknown);
            match v {
                Ty::Vec(elem) if *elem == Ty::Na && item.is_known() && item != Ty::Na => {
                    Ty::vec_of(item)
                }
                Ty::Vec(_) => v,
                _ => Ty::Unknown,
            }
        }
        "data_frame" | "read_csv" | "head" | "tail" | "filter" | "mutate" | "select"
        | "arrange" | "summarise" | "summarize" | "inner_join" | "left_join" => Ty::DataFrame,
        "group_by" => Ty::GroupedDataFrame,
        "write_csv" => Ty::Unit,
        "nrow" | "ncol" => Ty::Int,
        "names" => Ty::vec_of(Ty::Str),
        "cov" | "cor" => Ty::Float,
        "quantile" => match slots.get(1).cloned().flatten() {
            Some(Ty::Vec(_)) => Ty::vec_of(Ty::Float),
            Some(Ty::Int | Ty::Float) => Ty::Float,
            _ => Ty::Unknown,
        },
        "lm" => Ty::Record,
        "runif" | "rnorm" => Ty::vec_of(Ty::Float),
        "sample" => match &x {
            Ty::Vec(_) => x,
            _ => Ty::Unknown,
        },
        _ => Ty::Unknown,
    }
}

#[cfg(test)]
mod tests;
