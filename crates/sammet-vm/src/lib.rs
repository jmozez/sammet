//! Interpreter for checked sammet programs (Stage 1).
//!
//! The interpreter walks the syntax tree produced by `sammet-syntax` after it
//! has passed `sammet-check`. Every run-time failure is reported as a
//! `RuntimeError` diagnostic with the location of the failing expression and
//! a trace of the calls that led to it.

pub mod builtins;
pub mod dataframe;
pub mod env;
pub mod lm;
pub mod ops;
pub mod rng;
pub mod stats;
pub mod value;

use std::io::Write;
use std::rc::Rc;

use sammet_check::builtins::{bind_args, describe_arg_error, lookup as lookup_builtin, CONSTANTS};
use sammet_check::types::resolve_type_quiet;
use sammet_check::Ty;
use sammet_syntax::ast::*;
use sammet_syntax::{Diagnostic, Span, TraceEntry};

pub use dataframe::{DataFrame, GroupedDataFrame, RecordValue};
use env::{define, lookup, new_env, with_binding_mut};
pub use env::{Binding, Env};
use ops::{type_err, RtErr};
pub use value::{coerce, Function, Value, VecValue};

/// Default limit on nested calls (section 4.4).
pub const DEFAULT_MAX_DEPTH: usize = 10_000;

/// Stack size for threads that run sammet code. Deep recursion in a
/// tree-walking interpreter needs much more than the default thread stack.
pub const STACK_SIZE: usize = 1 << 30;

/// Runs `f` on a new thread with a stack large enough for
/// [`DEFAULT_MAX_DEPTH`] nested sammet calls, and returns its result.
pub fn with_large_stack<F, T>(f: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let handle = std::thread::Builder::new()
        .name("sammet".into())
        .stack_size(STACK_SIZE)
        .spawn(f)
        .expect("failed to start the interpreter thread");
    match handle.join() {
        Ok(v) => v,
        Err(e) => std::panic::resume_unwind(e),
    }
}

/// An evaluated place such as `m[i][j]`: the root binding's name and span,
/// and each index value with the span of its whole index expression.
struct PlaceRef {
    name: String,
    name_span: Span,
    indices: Vec<(Value, Span)>,
}

/// Why evaluation stopped early.
enum Flow {
    Break,
    Continue,
    Return(Value),
    Error(Box<Diagnostic>),
}

impl From<Diagnostic> for Flow {
    fn from(d: Diagnostic) -> Self {
        Flow::Error(Box::new(d))
    }
}

type R<T> = Result<T, Flow>;

/// The interpreter. Its global scope persists across calls to
/// [`Interpreter::run_program`], which a REPL relies on.
pub struct Interpreter {
    globals: Env,
    out: Box<dyn Write>,
    depth: usize,
    /// Maximum call depth before `E0408`.
    pub max_depth: usize,
    /// Active group row counts while evaluating `summarise`/`summarize`.
    group_counts: Vec<usize>,
}

impl Interpreter {
    /// Creates an interpreter that prints to `out`.
    pub fn new(out: Box<dyn Write>) -> Self {
        let globals = new_env(None);
        for (name, value) in CONSTANTS {
            define(
                &globals,
                name,
                Binding {
                    value: Value::Float(*value),
                    mutable: false,
                    ty: Ty::Float,
                },
            );
        }
        Interpreter {
            globals,
            out,
            depth: 0,
            max_depth: DEFAULT_MAX_DEPTH,
            group_counts: Vec::new(),
        }
    }

    /// Creates an interpreter that prints to standard output.
    pub fn with_stdout() -> Self {
        Self::new(Box::new(std::io::stdout()))
    }

    /// Flushes printed output.
    pub fn flush(&mut self) {
        let _ = self.out.flush();
    }

    /// Runs a checked program in the global scope. Returns the value of the
    /// last statement if it is an expression, otherwise `()`.
    pub fn run_program(&mut self, program: &Program) -> Result<Value, Diagnostic> {
        let globals = self.globals.clone();
        self.depth = 0;
        let r = self.exec_stmts(&program.stmts, &globals);
        self.flush();
        match r {
            Ok(v) => Ok(v),
            Err(Flow::Error(d)) => Err(*d),
            Err(Flow::Return(v)) => Ok(v),
            Err(Flow::Break | Flow::Continue) => Ok(Value::Unit),
        }
    }

    // ----- statements -----------------------------------------------------------

    fn hoist(&mut self, stmts: &[Stmt], env: &Env) {
        for s in stmts {
            if let StmtKind::Fn(decl) = &s.kind {
                let f = Function {
                    decl: decl.clone(),
                    env: env.clone(),
                    param_tys: decl
                        .params
                        .iter()
                        .map(|p| p.ty.as_ref().map(resolve_type_quiet))
                        .collect(),
                    ret_ty: decl.ret.as_ref().map(resolve_type_quiet),
                };
                define(
                    env,
                    &decl.name.name,
                    Binding {
                        value: Value::Func(Rc::new(f)),
                        mutable: false,
                        ty: Ty::Fn,
                    },
                );
            }
        }
    }

    fn exec_stmts(&mut self, stmts: &[Stmt], env: &Env) -> R<Value> {
        self.hoist(stmts, env);
        let mut last = Value::Unit;
        for s in stmts {
            last = self.exec_stmt(s, env)?;
        }
        Ok(last)
    }

    fn exec_block(&mut self, block: &Block, env: &Env) -> R<Value> {
        let scope = new_env(Some(env.clone()));
        self.exec_stmts(&block.stmts, &scope)
    }

    /// Runs a loop body; returns `false` if the loop should stop.
    fn loop_body(&mut self, body: &Block, env: &Env) -> R<bool> {
        match self.exec_block(body, env) {
            Ok(_) | Err(Flow::Continue) => Ok(true),
            Err(Flow::Break) => Ok(false),
            Err(other) => Err(other),
        }
    }

    fn exec_stmt(&mut self, s: &Stmt, env: &Env) -> R<Value> {
        match &s.kind {
            StmtKind::Let(l) => {
                let v = self.eval(&l.value, env)?;
                let (value, ty) = match &l.ty {
                    Some(ann) => {
                        let t = resolve_type_quiet(ann);
                        let vt = v.ty();
                        let value = coerce(v, &t).ok_or_else(|| {
                            type_err(format!(
                                "mismatched types: `{}` is declared as `{t}` but the value has type `{vt}`",
                                l.name.name
                            ))
                            .label(format!("expected `{t}`"))
                            .at(l.value.span)
                        })?;
                        let ty = if t.has_na() { value.ty() } else { t };
                        (value, ty)
                    }
                    None => {
                        let ty = v.ty();
                        (v, ty)
                    }
                };
                define(
                    env,
                    &l.name.name,
                    Binding {
                        value,
                        mutable: l.mutable,
                        ty,
                    },
                );
                Ok(Value::Unit)
            }
            StmtKind::Fn(_) => Ok(Value::Unit),
            StmtKind::While { cond, body } => {
                loop {
                    let c = self.eval(cond, env)?;
                    if !condition(&c, cond.span, "`while`")? {
                        break;
                    }
                    if !self.loop_body(body, env)? {
                        break;
                    }
                }
                Ok(Value::Unit)
            }
            StmtKind::For { var, iter, body } => {
                self.exec_for(var, iter, body, env)?;
                Ok(Value::Unit)
            }
            StmtKind::Return(value) => {
                let v = match value {
                    Some(e) => self.eval(e, env)?,
                    None => Value::Unit,
                };
                Err(Flow::Return(v))
            }
            StmtKind::Break => Err(Flow::Break),
            StmtKind::Continue => Err(Flow::Continue),
            StmtKind::Assign { target, value } => {
                self.exec_assign(target, value, env)?;
                Ok(Value::Unit)
            }
            StmtKind::Expr(e) => self.eval(e, env),
        }
    }

    fn exec_for(&mut self, var: &Ident, iter: &Expr, body: &Block, env: &Env) -> R<()> {
        let run_one = |this: &mut Self, item: Value, ty: &Ty| -> R<bool> {
            let scope = new_env(Some(env.clone()));
            define(
                &scope,
                &var.name,
                Binding {
                    value: item,
                    mutable: false,
                    ty: ty.clone(),
                },
            );
            this.loop_body(body, &scope)
        };
        // A range is iterated without building the vector.
        if let ExprKind::Range { start, end } = &iter.kind {
            let (a, b) = self.range_bounds(start, end, env)?;
            let mut i = a;
            while i < b {
                if !run_one(self, Value::Int(i), &Ty::Int)? {
                    break;
                }
                i += 1;
            }
            return Ok(());
        }
        let it = self.eval(iter, env)?;
        let vec = match it {
            Value::Vec(v) => v,
            other => {
                return Err(type_err(format!(
                    "cannot iterate over a value of type `{}`",
                    other.ty()
                ))
                .label("not a vector")
                .help("`for` iterates over a vector or a range such as `0..n`")
                .at(iter.span)
                .into())
            }
        };
        for item in vec.items.iter() {
            if !run_one(self, item.clone(), &vec.elem)? {
                break;
            }
        }
        Ok(())
    }

    /// Evaluates a place such as `m[i][j]`: the root name, its span and the
    /// evaluated indices (each with the span of its whole index expression).
    fn eval_place(&mut self, target: &Expr, env: &Env) -> R<PlaceRef> {
        let mut chain: Vec<(&Expr, Span)> = Vec::new();
        let mut cur = target;
        let name = loop {
            match &cur.kind {
                ExprKind::Index { target: t, index } => {
                    chain.push((index, cur.span));
                    cur = t;
                }
                ExprKind::Ident(n) => break n.clone(),
                _ => {
                    return Err(Diagnostic::runtime(
                        "E0405",
                        "this expression cannot be assigned to",
                        target.span,
                    )
                    .into())
                }
            }
        };
        chain.reverse();
        let mut idxs = Vec::with_capacity(chain.len());
        for (e, span) in chain {
            idxs.push((self.eval(e, env)?, span));
        }
        Ok(PlaceRef {
            name,
            name_span: cur.span,
            indices: idxs,
        })
    }

    fn exec_assign(&mut self, target: &Expr, value: &Expr, env: &Env) -> R<()> {
        let PlaceRef {
            name,
            name_span,
            indices: idxs,
        } = self.eval_place(target, env)?;
        let v = self.eval(value, env)?;
        let value_span = value.span;
        let r = with_binding_mut(env, &name, |b| -> Result<(), Diagnostic> {
            if !b.mutable {
                return Err(Diagnostic::check(
                    "E0302",
                    format!("cannot assign to immutable binding `{name}`"),
                    name_span,
                ));
            }
            if idxs.is_empty() {
                let vt = v.ty();
                let nv = coerce(v, &b.ty).ok_or_else(|| {
                    type_err(format!(
                        "cannot assign a value of type `{vt}` to `{name}`, which has type `{}`",
                        b.ty
                    ))
                    .label(format!("expected `{}`", b.ty))
                    .at(value_span)
                })?;
                if b.ty.has_na() && !nv.is_na() {
                    b.ty = nv.ty();
                }
                b.value = nv;
                return Ok(());
            }
            let (last, path) = idxs.split_last().expect("at least one index");
            let parent = place_mut(&mut b.value, path, &name)?;
            match parent {
                Value::Vec(rc) => {
                    let i = index_of(&last.0, rc.items.len(), &name).map_err(|e| e.at(last.1))?;
                    let vec = Rc::make_mut(rc);
                    let vt = v.ty();
                    let nv = coerce(v, &vec.elem).ok_or_else(|| {
                        type_err(format!(
                            "cannot store a value of type `{vt}` in a `Vec<{}>`",
                            vec.elem
                        ))
                        .label(format!("expected `{}`", vec.elem))
                        .at(value_span)
                    })?;
                    if vec.elem == Ty::Na && !nv.is_na() {
                        vec.elem = nv.ty();
                    }
                    vec.items[i] = nv;
                }
                other => return Err(not_indexable(other).at(last.1)),
            }
            if b.ty.has_na() {
                b.ty = b.value.ty();
            }
            Ok(())
        });
        match r {
            Some(Ok(())) => Ok(()),
            Some(Err(d)) => Err(d.into()),
            None => Err(uninitialised(&name, name_span).into()),
        }
    }

    fn exec_push(&mut self, target: &Expr, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        if args.len() != 1 || args[0].name.is_some() {
            return Err(type_err("`push` takes exactly one value: `v.push(x)`")
                .at(span)
                .into());
        }
        let PlaceRef {
            name,
            name_span,
            indices: idxs,
        } = self.eval_place(target, env)?;
        let x = self.eval(&args[0].value, env)?;
        let arg_span = args[0].value.span;
        let r = with_binding_mut(env, &name, |b| -> Result<(), Diagnostic> {
            if !b.mutable {
                return Err(Diagnostic::check(
                    "E0302",
                    format!("cannot push onto immutable binding `{name}`"),
                    name_span,
                ));
            }
            let slot = place_mut(&mut b.value, &idxs, &name)?;
            match slot {
                Value::Vec(rc) => {
                    builtins::push_into(Rc::make_mut(rc), x).map_err(|e| e.at(arg_span))?
                }
                Value::Na => {
                    return Err(RtErr::new("E0406", "cannot push onto `na`")
                        .label("value is `na`")
                        .at(target.span))
                }
                other => {
                    return Err(
                        type_err(format!("`push` needs a vector, found `{}`", other.ty()))
                            .at(target.span),
                    )
                }
            }
            if b.ty.has_na() {
                b.ty = b.value.ty();
            }
            Ok(())
        });
        match r {
            Some(Ok(())) => Ok(Value::Unit),
            Some(Err(d)) => Err(d.into()),
            None => Err(uninitialised(&name, name_span).into()),
        }
    }

    // ----- expressions ------------------------------------------------------------

    fn range_bounds(&mut self, start: &Expr, end: &Expr, env: &Env) -> R<(i64, i64)> {
        let a = self.eval(start, env)?;
        let b = self.eval(end, env)?;
        let bound = |v: &Value, e: &Expr| -> Result<i64, Diagnostic> {
            match v {
                Value::Int(i) => Ok(*i),
                Value::Na => Err(RtErr::new("E0406", "a range bound is `na`")
                    .label("value is `na`")
                    .at(e.span)),
                other => Err(type_err(format!(
                    "range bounds must be `Int`, found `{}`",
                    other.ty()
                ))
                .label("expected `Int`")
                .help("for Float sequences use `seq(from, to, by = ...)`")
                .at(e.span)),
            }
        };
        Ok((bound(&a, start)?, bound(&b, end)?))
    }

    fn eval(&mut self, e: &Expr, env: &Env) -> R<Value> {
        match &e.kind {
            ExprKind::Int(n) => Ok(Value::Int(*n)),
            ExprKind::Float(f) => Ok(Value::Float(*f)),
            ExprKind::Str(s) => Ok(Value::str(s)),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Na => Ok(Value::Na),
            ExprKind::Unit => Ok(Value::Unit),
            ExprKind::Ident(name) => self.load(name, e.span, env),
            ExprKind::Vector(items) => {
                let mut values = Vec::with_capacity(items.len());
                let mut elem = Ty::Na;
                for item in items {
                    let v = self.eval(item, env)?;
                    let t = v.ty();
                    elem = Ty::unify(&elem, &t).ok_or_else(|| {
                        type_err(format!(
                            "vector elements must all have the same type: found `{elem}` and `{t}`"
                        ))
                        .label(format!("this element has type `{t}`"))
                        .at(item.span)
                    })?;
                    values.push(v);
                }
                let values = values
                    .into_iter()
                    .map(|v| coerce(v, &elem).unwrap_or(Value::Na))
                    .collect();
                Ok(Value::vector(elem, values))
            }
            ExprKind::Unary { op, operand } => {
                let v = self.eval(operand, env)?;
                Ok(ops::unary(*op, &v).map_err(|err| err.at(e.span))?)
            }
            ExprKind::Binary { op, lhs, rhs } => match op {
                BinaryOp::And | BinaryOp::Or => self.eval_logical(*op, lhs, rhs, env),
                _ => {
                    let l = self.eval(lhs, env)?;
                    let r = self.eval(rhs, env)?;
                    Ok(ops::binary(*op, &l, &r).map_err(|err| err.at(e.span))?)
                }
            },
            ExprKind::Range { start, end } => {
                let (a, b) = self.range_bounds(start, end, env)?;
                let n = (b as i128 - a as i128).max(0);
                if n > builtins::MAX_VECTOR_LEN as i128 {
                    return Err(RtErr::new(
                        "E0407",
                        format!(
                            "the range `{a}..{b}` has {n} elements, which is too many to create"
                        ),
                    )
                    .label("range too large")
                    .help("a `for` loop over a range does not create the vector")
                    .at(e.span)
                    .into());
                }
                let items = (a..b.max(a)).map(Value::Int).collect();
                Ok(Value::vector(Ty::Int, items))
            }
            ExprKind::Call { callee, args } => self.eval_call(callee, args, e.span, env),
            ExprKind::Index { target, index } => {
                let t = self.eval(target, env)?;
                let i = self.eval(index, env)?;
                let name = match &target.kind {
                    ExprKind::Ident(n) => n.as_str(),
                    _ => "v",
                };
                match &t {
                    Value::Vec(v) => {
                        let k = index_of(&i, v.items.len(), name).map_err(|err| err.at(e.span))?;
                        Ok(v.items[k].clone())
                    }
                    Value::DataFrame(df) => {
                        let key = index_key(&i, "data frame").map_err(|err| err.at(index.span))?;
                        df.col_as_vec_value(&key)
                            .ok_or_else(|| df.missing_col_err(&key).at(index.span).into())
                    }
                    Value::GroupedDataFrame(gdf) => {
                        let key = index_key(&i, "data frame").map_err(|err| err.at(index.span))?;
                        gdf.df
                            .col_as_vec_value(&key)
                            .ok_or_else(|| gdf.df.missing_col_err(&key).at(index.span).into())
                    }
                    Value::Record(rec) => {
                        let key = index_key(&i, "record").map_err(|err| err.at(index.span))?;
                        rec.get(&key)
                            .cloned()
                            .ok_or_else(|| missing_field_err(rec, &key).at(index.span).into())
                    }
                    other => Err(not_indexable(other).at(target.span).into()),
                }
            }
            ExprKind::Member { target, name } => {
                let t = self.eval(target, env)?;
                match &t {
                    Value::DataFrame(df) => df
                        .col_as_vec_value(&name.name)
                        .ok_or_else(|| df.missing_col_err(&name.name).at(name.span).into()),
                    Value::GroupedDataFrame(gdf) => gdf
                        .df
                        .col_as_vec_value(&name.name)
                        .ok_or_else(|| gdf.df.missing_col_err(&name.name).at(name.span).into()),
                    Value::Record(rec) => rec
                        .get(&name.name)
                        .cloned()
                        .ok_or_else(|| missing_field_err(rec, &name.name).at(name.span).into()),
                    _ => Err(Diagnostic::check(
                        "E0390",
                        format!(
                            "member access `.{}` is parsed but not yet supported in this version",
                            name.name
                        ),
                        name.span,
                    )
                    .into()),
                }
            }
            ExprKind::MethodCall {
                target,
                method,
                args,
            } => {
                if method.name == "push" {
                    self.exec_push(target, args, e.span, env)
                } else {
                    Err(Diagnostic::check(
                        "E0390",
                        format!(
                            "method calls such as `.{}()` are parsed but not yet supported in this version",
                            method.name
                        ),
                        method.span,
                    )
                    .into())
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c = self.eval(cond, env)?;
                if condition(&c, cond.span, "`if`")? {
                    let v = self.exec_block(then_block, env)?;
                    Ok(if else_branch.is_some() {
                        v
                    } else {
                        Value::Unit
                    })
                } else {
                    match else_branch {
                        Some(other) => self.eval(other, env),
                        None => Ok(Value::Unit),
                    }
                }
            }
            ExprKind::Block(b) => self.exec_block(b, env),
            ExprKind::Formula { .. } => Err(Diagnostic::check(
                "E0390",
                "formulas are parsed but not yet supported in this version",
                e.span,
            )
            .into()),
            ExprKind::UnitLiteral { .. } => Err(Diagnostic::check(
                "E0390",
                "unit literals are parsed but not yet supported in this version",
                e.span,
            )
            .into()),
        }
    }

    fn load(&mut self, name: &str, span: Span, env: &Env) -> R<Value> {
        if let Some(v) = lookup(env, name) {
            return Ok(v);
        }
        if let Some(sig) = lookup_builtin(name) {
            return Ok(Value::Builtin(sig));
        }
        Err(uninitialised(name, span).into())
    }

    /// `&&` and `||` with short-circuiting and three-valued logic (section 5.7).
    fn eval_logical(&mut self, op: BinaryOp, lhs: &Expr, rhs: &Expr, env: &Env) -> R<Value> {
        let is_and = op == BinaryOp::And;
        let operand = |v: Value, e: &Expr| -> Result<Option<bool>, Diagnostic> {
            match v {
                Value::Bool(b) => Ok(Some(b)),
                Value::Na => Ok(None),
                other => Err(type_err(format!(
                    "`{}` needs `Bool` operands, found `{}`",
                    op.symbol(),
                    other.ty()
                ))
                .label("expected `Bool`")
                .at(e.span)),
            }
        };
        let l = operand(self.eval(lhs, env)?, lhs)?;
        // `false && x` is false and `true || x` is true without evaluating x.
        if l == Some(!is_and) {
            return Ok(Value::Bool(!is_and));
        }
        let r = operand(self.eval(rhs, env)?, rhs)?;
        Ok(match (l, r) {
            (_, Some(b)) if b != is_and => Value::Bool(b),
            (Some(_), Some(b)) => Value::Bool(b),
            _ => Value::Na,
        })
    }

    fn eval_call(&mut self, callee: &Expr, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        // Intercept `count()` inside `summarise`/`summarize` and tidy verbs
        // that need unevaluated column expressions or formulas.
        if let ExprKind::Ident(name) = &callee.kind {
            if lookup(env, name).is_none() {
                if name == "count" {
                    if let Some(&cnt) = self.group_counts.last() {
                        if !args.is_empty() {
                            return Err(type_err(format!(
                                "`count` takes 0 arguments but {} were given",
                                args.len()
                            ))
                            .label("wrong arguments")
                            .at(span)
                            .into());
                        }
                        return Ok(Value::Int(cnt as i64));
                    }
                }
                match name.as_str() {
                    "data_frame" => return self.eval_data_frame(args, span, env),
                    "filter" => return self.eval_filter(args, span, env),
                    "mutate" => return self.eval_mutate(args, span, env),
                    "select" => return self.eval_select(args, span, env),
                    "arrange" => return self.eval_arrange(args, span, env),
                    "group_by" => return self.eval_group_by(args, span, env),
                    "summarise" | "summarize" => {
                        return self.eval_summarise(name, args, span, env);
                    }
                    "lm" => return self.eval_lm(args, span, env),
                    _ => {}
                }
            }
        }

        let f = self.eval(callee, env)?;
        let mut positional = Vec::new();
        let mut pos_spans = Vec::new();
        let mut named = Vec::new();
        let mut named_spans = Vec::new();
        let mut names: Vec<&str> = Vec::new();
        for a in args {
            let v = self.eval(&a.value, env)?;
            match &a.name {
                None => {
                    positional.push(Some(v));
                    pos_spans.push(a.value.span);
                }
                Some(n) => {
                    named.push(Some(v));
                    named_spans.push(a.value.span);
                    names.push(&n.name);
                }
            }
        }
        match f {
            Value::Func(func) => {
                let params: Vec<&str> = func
                    .decl
                    .params
                    .iter()
                    .map(|p| p.name.name.as_str())
                    .collect();
                let binding =
                    bind_args(&params, params.len(), false, &[], positional.len(), &names)
                        .map_err(|err| arg_error(&func.decl.name.name, &err, span))?;
                let mut values = Vec::with_capacity(params.len());
                let mut spans = Vec::with_capacity(params.len());
                for slot in binding.slots {
                    let (v, s) =
                        take_arg(slot, &mut positional, &pos_spans, &mut named, &named_spans);
                    values.push(v.unwrap_or(Value::Unit));
                    spans.push(s.unwrap_or(span));
                }
                self.call_function(&func, values, &spans, span)
            }
            Value::Builtin(sig) => {
                let binding = bind_args(
                    sig.params,
                    sig.required,
                    sig.variadic,
                    sig.options,
                    positional.len(),
                    &names,
                )
                .map_err(|err| arg_error(sig.name, &err, span))?;
                let extra: Vec<Value> = binding
                    .extra
                    .iter()
                    .map(|&k| positional[k].take().unwrap_or(Value::Unit))
                    .collect();
                let slots: Vec<Option<Value>> = binding
                    .slots
                    .into_iter()
                    .map(|slot| {
                        take_arg(slot, &mut positional, &pos_spans, &mut named, &named_spans).0
                    })
                    .collect();
                Ok(builtins::call(self.out.as_mut(), sig, slots, extra)
                    .map_err(|err| err.at(span))?)
            }
            Value::Na => Err(RtErr::new("E0406", "cannot call `na`")
                .label("value is `na`")
                .at(callee.span)
                .into()),
            other => Err(type_err(format!(
                "a value of type `{}` is not a function",
                other.ty()
            ))
            .label("not a function")
            .at(callee.span)
            .into()),
        }
    }

    fn eval_data_frame(&mut self, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        let mut columns: Vec<(String, Vec<Value>)> = Vec::with_capacity(args.len());
        for a in args {
            let Some(name) = &a.name else {
                return Err(
                    type_err("arguments to `data_frame` must be named (`col = [...]`)")
                        .at(a.value.span)
                        .into(),
                );
            };
            let v = self.eval(&a.value, env)?;
            let items = match v {
                Value::Vec(vv) => vv.items.clone(),
                other => {
                    return Err(type_err(format!(
                        "column `{}` in `data_frame` must be a vector, found `{}`",
                        name.name,
                        other.ty()
                    ))
                    .label("expected a vector")
                    .at(a.value.span)
                    .into());
                }
            };
            columns.push((name.name.clone(), items));
        }
        let df = DataFrame::new(columns).map_err(|e| e.at(span))?;
        Ok(Value::DataFrame(Rc::new(df)))
    }

    fn eval_df_arg(&mut self, e: &Expr, fn_name: &str, env: &Env) -> R<Rc<DataFrame>> {
        match self.eval(e, env)? {
            Value::DataFrame(df) => Ok(df),
            Value::GroupedDataFrame(gdf) => Ok(Rc::new(gdf.df.clone())),
            Value::Na => Err(
                RtErr::new("E0406", format!("`{fn_name}` received `na` for `df`"))
                    .label("value is `na`")
                    .at(e.span)
                    .into(),
            ),
            other => Err(type_err(format!(
                "`{fn_name}` needs a `DataFrame`, found `{}`",
                other.ty()
            ))
            .label("expected `DataFrame`")
            .at(e.span)
            .into()),
        }
    }

    fn eval_col_name(&mut self, e: &Expr, fn_name: &str, env: &Env) -> R<String> {
        match &e.kind {
            ExprKind::Ident(n) => Ok(n.clone()),
            _ => match self.eval(e, env)? {
                Value::Str(s) => Ok(s.to_string()),
                Value::Na => Err(RtErr::new(
                    "E0406",
                    format!("column name in `{fn_name}` cannot be `na`"),
                )
                .label("value is `na`")
                .at(e.span)
                .into()),
                other => Err(type_err(format!(
                    "column name in `{fn_name}` must be an identifier or `String`, found `{}`",
                    other.ty()
                ))
                .label("expected column name")
                .at(e.span)
                .into()),
            },
        }
    }

    fn eval_filter(&mut self, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        if args.len() != 2 {
            return Err(type_err(format!(
                "`filter` takes 2 arguments but {} were given",
                args.len()
            ))
            .at(span)
            .into());
        }
        let df = self.eval_df_arg(&args[0].value, "filter", env)?;
        let cond = &args[1].value;
        let mut keep = Vec::new();
        for row in 0..df.nrows {
            let row_env = new_env(Some(env.clone()));
            for (col_name, vals) in &df.columns {
                let v = vals[row].clone();
                let ty = v.ty();
                define(
                    &row_env,
                    col_name,
                    Binding {
                        value: v,
                        mutable: false,
                        ty,
                    },
                );
            }
            let res = self.eval(cond, &row_env)?;
            match res {
                Value::Bool(true) => keep.push(row),
                Value::Bool(false) | Value::Na => {}
                other => {
                    return Err(type_err(format!(
                        "the condition of `filter` must be `Bool`, found `{}`",
                        other.ty()
                    ))
                    .label("expected `Bool`")
                    .at(cond.span)
                    .into());
                }
            }
        }
        Ok(Value::DataFrame(Rc::new(df.take_rows(&keep))))
    }

    fn eval_mutate(&mut self, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        if args.is_empty() {
            return Err(type_err("missing argument `df` in call to `mutate`")
                .at(span)
                .into());
        }
        let df = self.eval_df_arg(&args[0].value, "mutate", env)?;
        let mut columns = df.columns.clone();
        let nrows = df.nrows;

        for a in &args[1..] {
            let Some(new_name) = &a.name else {
                return Err(
                    type_err("column arguments to `mutate` must be named (`col = expr`)")
                        .at(a.value.span)
                        .into(),
                );
            };
            let col_env = new_env(Some(env.clone()));
            for (col_name, vals) in &columns {
                let elem = dataframe::infer_col_type(vals);
                let ty = Ty::vec_of(elem.clone());
                define(
                    &col_env,
                    col_name,
                    Binding {
                        value: Value::vector(elem, vals.clone()),
                        mutable: false,
                        ty,
                    },
                );
            }
            let val = self.eval(&a.value, &col_env)?;
            let new_vals = match val {
                Value::Vec(vv) => {
                    if vv.items.len() != nrows {
                        return Err(RtErr::new(
                            "E0404",
                            format!(
                                "column `{}` in `mutate` has length {}, expected {nrows}",
                                new_name.name,
                                vv.items.len()
                            ),
                        )
                        .label("length does not match row count")
                        .at(a.value.span)
                        .into());
                    }
                    vv.items.clone()
                }
                scalar => vec![scalar; nrows],
            };
            if let Some(idx) = columns.iter().position(|(n, _)| n == &new_name.name) {
                columns[idx].1 = new_vals;
            } else {
                columns.push((new_name.name.clone(), new_vals));
            }
        }

        let out = DataFrame::new(columns).map_err(|e| e.at(span))?;
        Ok(Value::DataFrame(Rc::new(out)))
    }

    fn eval_select(&mut self, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        if args.is_empty() {
            return Err(type_err("missing argument `df` in call to `select`")
                .at(span)
                .into());
        }
        let df = self.eval_df_arg(&args[0].value, "select", env)?;
        let mut names = Vec::with_capacity(args.len() - 1);
        for a in &args[1..] {
            if let Some(n) = &a.name {
                return Err(type_err(format!(
                    "`select` takes column names without `=`, found `{}`",
                    n.name
                ))
                .at(n.span)
                .into());
            }
            names.push(self.eval_col_name(&a.value, "select", env)?);
        }
        let out = df.select(&names).map_err(|e| e.at(span))?;
        Ok(Value::DataFrame(Rc::new(out)))
    }

    fn eval_arrange(&mut self, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        if args.len() < 2 {
            return Err(type_err("`arrange` needs a data frame and a column name")
                .at(span)
                .into());
        }
        let df = self.eval_df_arg(&args[0].value, "arrange", env)?;
        let col = self.eval_col_name(&args[1].value, "arrange", env)?;
        let mut desc = false;
        for a in &args[2..] {
            if let Some(n) = &a.name {
                if n.name != "desc" {
                    return Err(
                        type_err(format!("`arrange` has no parameter named `{}`", n.name))
                            .at(n.span)
                            .into(),
                    );
                }
            }
            match self.eval(&a.value, env)? {
                Value::Bool(b) => desc = b,
                Value::Na => {
                    return Err(RtErr::new("E0406", "`desc` of `arrange` is `na`")
                        .label("value is `na`")
                        .at(a.value.span)
                        .into());
                }
                other => {
                    return Err(type_err(format!(
                        "`desc` of `arrange` must be `Bool`, found `{}`",
                        other.ty()
                    ))
                    .at(a.value.span)
                    .into());
                }
            }
        }
        let out = df.arrange(&col, desc).map_err(|e| e.at(span))?;
        Ok(Value::DataFrame(Rc::new(out)))
    }

    fn eval_group_by(&mut self, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        if args.is_empty() {
            return Err(type_err("missing argument `df` in call to `group_by`")
                .at(span)
                .into());
        }
        let df = self.eval_df_arg(&args[0].value, "group_by", env)?;
        let mut cols = Vec::with_capacity(args.len() - 1);
        for a in &args[1..] {
            if let Some(n) = &a.name {
                return Err(type_err(format!(
                    "`group_by` takes column names without `=`, found `{}`",
                    n.name
                ))
                .at(n.span)
                .into());
            }
            cols.push(self.eval_col_name(&a.value, "group_by", env)?);
        }
        let gdf = df.group_by(cols).map_err(|e| e.at(span))?;
        Ok(Value::GroupedDataFrame(Rc::new(gdf)))
    }

    fn eval_summarise(&mut self, fn_name: &str, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        if args.is_empty() {
            return Err(
                type_err(format!("missing argument `df` in call to `{fn_name}`"))
                    .at(span)
                    .into(),
            );
        }
        let input = self.eval(&args[0].value, env)?;
        let (df, group_cols): (Rc<DataFrame>, Vec<String>) = match input {
            Value::DataFrame(df) => (df, Vec::new()),
            Value::GroupedDataFrame(gdf) => (Rc::new(gdf.df.clone()), gdf.groups.clone()),
            Value::Na => {
                return Err(
                    RtErr::new("E0406", format!("`{fn_name}` received `na` for `df`"))
                        .label("value is `na`")
                        .at(args[0].value.span)
                        .into(),
                );
            }
            other => {
                return Err(type_err(format!(
                    "`{fn_name}` needs a `DataFrame` or `GroupedDataFrame`, found `{}`",
                    other.ty()
                ))
                .at(args[0].value.span)
                .into());
            }
        };

        let mut summary_specs: Vec<(&Ident, &Expr)> = Vec::with_capacity(args.len() - 1);
        for a in &args[1..] {
            let Some(name) = &a.name else {
                return Err(type_err(format!(
                    "column arguments to `{fn_name}` must be named (`col = expr`)"
                ))
                .at(a.value.span)
                .into());
            };
            summary_specs.push((name, &a.value));
        }

        let groups = if group_cols.is_empty() {
            vec![(Vec::new(), (0..df.nrows).collect())]
        } else {
            df.group_indices(&group_cols).map_err(|e| e.at(span))?
        };

        let mut out_cols: Vec<(String, Vec<Value>)> = Vec::new();
        for g in &group_cols {
            out_cols.push((g.clone(), Vec::with_capacity(groups.len())));
        }
        let group_ncols = group_cols.len();
        for (name, _) in &summary_specs {
            out_cols.push((name.name.clone(), Vec::with_capacity(groups.len())));
        }

        for (key_vals, row_indices) in groups {
            for (gi, kv) in key_vals.into_iter().enumerate() {
                out_cols[gi].1.push(kv);
            }
            let grp_env = new_env(Some(env.clone()));
            for (col_name, vals) in &df.columns {
                let subset: Vec<Value> = row_indices.iter().map(|&r| vals[r].clone()).collect();
                let elem = dataframe::infer_col_type(&subset);
                let ty = Ty::vec_of(elem.clone());
                define(
                    &grp_env,
                    col_name,
                    Binding {
                        value: Value::vector(elem, subset),
                        mutable: false,
                        ty,
                    },
                );
            }
            self.group_counts.push(row_indices.len());
            let mut eval_res: R<Vec<Value>> = Ok(Vec::with_capacity(summary_specs.len()));
            for (_, expr) in &summary_specs {
                match self.eval(expr, &grp_env) {
                    Ok(v) => {
                        if matches!(v, Value::Vec(_)) {
                            eval_res = Err(type_err(format!(
                                "each summary expression in `{fn_name}` must return a scalar value, found `{}`",
                                v.ty()
                            ))
                            .label("expected scalar summary")
                            .at(expr.span)
                            .into());
                            break;
                        }
                        if let Ok(ref mut vec) = eval_res {
                            vec.push(v);
                        }
                    }
                    Err(e) => {
                        eval_res = Err(e);
                        break;
                    }
                }
            }
            self.group_counts.pop();
            let results = eval_res?;
            for (si, val) in results.into_iter().enumerate() {
                out_cols[group_ncols + si].1.push(val);
            }
        }

        let out = DataFrame::new(out_cols).map_err(|e| e.at(span))?;
        Ok(Value::DataFrame(Rc::new(out)))
    }

    fn eval_lm(&mut self, args: &[Arg], span: Span, env: &Env) -> R<Value> {
        let n_pos = args.iter().filter(|a| a.name.is_none()).count();
        let named: Vec<&str> = args
            .iter()
            .filter_map(|a| a.name.as_ref().map(|n| n.name.as_str()))
            .collect();
        let pos_args: Vec<&Arg> = args.iter().filter(|a| a.name.is_none()).collect();
        let named_args: Vec<&Arg> = args.iter().filter(|a| a.name.is_some()).collect();
        let binding = bind_args(&["formula", "data"], 2, false, &[], n_pos, &named)
            .map_err(|err| arg_error("lm", &err, span))?;
        let formula_arg = binding.slots[0]
            .map(|src| match src {
                sammet_check::builtins::ArgSource::Positional(k) => pos_args[k],
                sammet_check::builtins::ArgSource::Named(k) => named_args[k],
            })
            .expect("required formula arg");
        let data_arg = binding.slots[1]
            .map(|src| match src {
                sammet_check::builtins::ArgSource::Positional(k) => pos_args[k],
                sammet_check::builtins::ArgSource::Named(k) => named_args[k],
            })
            .expect("required data arg");

        let (lhs, rhs) = match &formula_arg.value.kind {
            ExprKind::Formula { lhs, rhs } => (lhs.as_deref(), rhs.as_ref()),
            _ => {
                return Err(type_err(
                    "`lm` expects a formula such as `y ~ x1 + x2` as its first argument",
                )
                .label("expected formula")
                .at(formula_arg.value.span)
                .into());
            }
        };
        let df = self.eval_df_arg(&data_arg.value, "lm", env)?;
        Ok(lm::fit_lm(lhs, rhs, &df).map_err(|e| e.at(span))?)
    }

    fn call_function(
        &mut self,
        func: &Rc<Function>,
        args: Vec<Value>,
        arg_spans: &[Span],
        call_span: Span,
    ) -> R<Value> {
        let decl = &func.decl;
        let name = &decl.name.name;
        if self.depth >= self.max_depth {
            return Err(RtErr::new(
                "E0408",
                format!("call depth limit of {} exceeded", self.max_depth),
            )
            .label(format!("calling `{name}` here goes too deep"))
            .help(format!(
                "check that the recursion in `{name}` reaches a base case"
            ))
            .at(call_span)
            .into());
        }
        let scope = new_env(Some(func.env.clone()));
        for (i, (p, v)) in decl.params.iter().zip(args).enumerate() {
            let (value, ty) = match &func.param_tys[i] {
                Some(t) => {
                    let vt = v.ty();
                    let value = coerce(v, t).ok_or_else(|| {
                        type_err(format!(
                            "argument `{}` of `{name}` must be `{t}`, found `{vt}`",
                            p.name.name
                        ))
                        .label(format!("expected `{t}`"))
                        .at(arg_spans.get(i).copied().unwrap_or(call_span))
                    })?;
                    let ty = if t.has_na() { value.ty() } else { t.clone() };
                    (value, ty)
                }
                None => {
                    let ty = v.ty();
                    (v, ty)
                }
            };
            define(
                &scope,
                &p.name.name,
                Binding {
                    value,
                    mutable: false,
                    ty,
                },
            );
        }
        self.depth += 1;
        let r = self.exec_block(&decl.body, &scope);
        self.depth -= 1;
        let v = match r {
            Ok(v) | Err(Flow::Return(v)) => v,
            Err(Flow::Break | Flow::Continue) => Value::Unit,
            Err(Flow::Error(mut d)) => {
                d.push_trace(TraceEntry {
                    function: name.clone(),
                    span: call_span,
                });
                return Err(Flow::Error(d));
            }
        };
        match &func.ret_ty {
            None => Ok(v),
            Some(t) => {
                let vt = v.ty();
                coerce(v, t).ok_or_else(|| {
                    let at = decl.ret.as_ref().map_or(decl.name.span, |r| r.span);
                    let mut d = type_err(format!(
                        "`{name}` is declared to return `{t}` but returned a value of type `{vt}`"
                    ))
                    .label("declared return type")
                    .at(at);
                    d.push_trace(TraceEntry {
                        function: name.clone(),
                        span: call_span,
                    });
                    Flow::Error(Box::new(d))
                })
            }
        }
    }
}

fn take_arg(
    slot: Option<sammet_check::builtins::ArgSource>,
    positional: &mut [Option<Value>],
    pos_spans: &[Span],
    named: &mut [Option<Value>],
    named_spans: &[Span],
) -> (Option<Value>, Option<Span>) {
    use sammet_check::builtins::ArgSource;
    match slot {
        None => (None, None),
        Some(ArgSource::Positional(k)) => (positional[k].take(), pos_spans.get(k).copied()),
        Some(ArgSource::Named(k)) => (named[k].take(), named_spans.get(k).copied()),
    }
}

fn arg_error(function: &str, err: &sammet_check::builtins::ArgError, span: Span) -> Diagnostic {
    let (_, msg) = describe_arg_error(function, err);
    // Argument problems found while running are type errors (section 4.4).
    type_err(msg).label("wrong arguments").at(span)
}

/// Checks that a condition is a definite `Bool`.
fn condition(v: &Value, span: Span, what: &str) -> Result<bool, Diagnostic> {
    match v {
        Value::Bool(b) => Ok(*b),
        Value::Na => Err(
            RtErr::new("E0406", format!("the condition of {what} is `na`"))
                .label("value is `na`")
                .help("test for missing values explicitly, for example `x != na && x > 0`")
                .at(span),
        ),
        other => Err(type_err(format!(
            "the condition of {what} must be `Bool`, found `{}`",
            other.ty()
        ))
        .label("expected `Bool`")
        .at(span)),
    }
}

fn uninitialised(name: &str, span: Span) -> Diagnostic {
    RtErr::new(
        "E0410",
        format!("binding `{name}` was used before it was initialised"),
    )
    .label("not yet initialised when this ran")
    .help(format!(
        "move `let {name} = ...` above the first call of the function that uses it"
    ))
    .at(span)
}

fn not_indexable(v: &Value) -> RtErr {
    match v {
        Value::Na => RtErr::new("E0406", "cannot index `na`").label("value is `na`"),
        other => type_err(format!("cannot index a value of type `{}`", other.ty()))
            .label("not a vector, data frame or record"),
    }
}

fn index_key(i: &Value, what: &str) -> Result<String, RtErr> {
    match i {
        Value::Str(s) => Ok(s.to_string()),
        Value::Na => Err(
            RtErr::new("E0406", format!("cannot index a {what} with `na`")).label("index is `na`"),
        ),
        other => Err(type_err(format!(
            "a {what} index must be `String`, found `{}`",
            other.ty()
        ))
        .label("expected `String`")),
    }
}

fn missing_field_err(rec: &RecordValue, name: &str) -> RtErr {
    let available = rec.field_names().join(", ");
    let mut err =
        RtErr::new("E0407", format!("field `{name}` not found in record")).label("unknown field");
    if !available.is_empty() {
        err = err.help(format!("available fields are: {available}"));
    }
    err
}

/// Checks an index against a vector length (section 4.9).
fn index_of(i: &Value, len: usize, name: &str) -> Result<usize, RtErr> {
    match i {
        Value::Int(k) => {
            if *k >= 0 && (*k as u64) < len as u64 {
                Ok(*k as usize)
            } else {
                let label = if len == 0 {
                    "the vector is empty".to_string()
                } else {
                    format!("valid indices are 0 to {}", len - 1)
                };
                Err(RtErr::new(
                    "E0401",
                    format!("index {k} is out of bounds for a vector of length {len}"),
                )
                .label(label)
                .help(format!(
                    "indexing starts at 0; the last element is `{name}[length({name}) - 1]`"
                )))
            }
        }
        Value::Na => {
            Err(RtErr::new("E0406", "cannot index a vector with `na`").label("index is `na`"))
        }
        other => Err(type_err(format!(
            "a vector index must be `Int`, found `{}`",
            other.ty()
        ))
        .label("expected `Int`")),
    }
}

/// Follows `idxs` into nested vectors, copying shared vectors on the way
/// (copy-on-write), and returns the element reached.
fn place_mut<'a>(
    mut slot: &'a mut Value,
    idxs: &[(Value, Span)],
    name: &str,
) -> Result<&'a mut Value, Diagnostic> {
    for (iv, span) in idxs {
        slot = match slot {
            Value::Vec(rc) => {
                let k = index_of(iv, rc.items.len(), name).map_err(|e| e.at(*span))?;
                &mut Rc::make_mut(rc).items[k]
            }
            other => return Err(not_indexable(other).at(*span)),
        };
    }
    Ok(slot)
}

#[cfg(test)]
mod tests;
