//! Interpreter for checked sammet programs (Stage 1).
//!
//! The interpreter walks the syntax tree produced by `sammet-syntax` after it
//! has passed `sammet-check`. Every run-time failure is reported as a
//! `RuntimeError` diagnostic with the location of the failing expression and
//! a trace of the calls that led to it.

pub mod builtins;
pub mod env;
pub mod ops;
pub mod value;

use std::io::Write;
use std::rc::Rc;

use sammet_check::builtins::{bind_args, describe_arg_error, lookup as lookup_builtin, CONSTANTS};
use sammet_check::types::resolve_type_quiet;
use sammet_check::Ty;
use sammet_syntax::ast::*;
use sammet_syntax::{Diagnostic, Span, TraceEntry};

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
                    other => Err(not_indexable(other).at(target.span).into()),
                }
            }
            ExprKind::Member { name, .. } => Err(Diagnostic::check(
                "E0390",
                format!(
                    "member access `.{}` is parsed but not yet supported in this version",
                    name.name
                ),
                name.span,
            )
            .into()),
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
        other => {
            type_err(format!("cannot index a value of type `{}`", other.ty())).label("not a vector")
        }
    }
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
