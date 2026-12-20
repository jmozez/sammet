//! Run-time values and their printed form.

use std::fmt;
use std::rc::Rc;

use sammet_check::builtins::BuiltinSig;
use sammet_check::Ty;
use sammet_syntax::ast::FnDecl;

use crate::dataframe::{DataFrame, GroupedDataFrame, RecordValue};
use crate::env::Env;

/// A sammet value. Vectors, data frames and records are reference counted and
/// copied on write, which gives value semantics without copying on every
/// assignment (section 5.1).
#[derive(Clone)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(Rc<str>),
    Na,
    Unit,
    Vec(Rc<VecValue>),
    DataFrame(Rc<DataFrame>),
    GroupedDataFrame(Rc<GroupedDataFrame>),
    Record(Rc<RecordValue>),
    Func(Rc<Function>),
    Builtin(&'static BuiltinSig),
}

/// A homogeneous vector. Elements are either of type `elem` or `na`.
#[derive(Clone, Debug)]
pub struct VecValue {
    pub elem: Ty,
    pub items: Vec<Value>,
}

/// A user-defined function together with the scope it was declared in.
pub struct Function {
    pub decl: Rc<FnDecl>,
    pub env: Env,
    pub param_tys: Vec<Option<Ty>>,
    pub ret_ty: Option<Ty>,
}

impl fmt::Debug for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<fn {}>", self.decl.name.name)
    }
}

impl Value {
    pub fn vector(elem: Ty, items: Vec<Value>) -> Value {
        Value::Vec(Rc::new(VecValue { elem, items }))
    }

    pub fn str(s: &str) -> Value {
        Value::Str(Rc::from(s))
    }

    pub fn is_na(&self) -> bool {
        matches!(self, Value::Na)
    }

    /// The type of the value, as reported by `typeof`.
    pub fn ty(&self) -> Ty {
        match self {
            Value::Int(_) => Ty::Int,
            Value::Float(_) => Ty::Float,
            Value::Bool(_) => Ty::Bool,
            Value::Str(_) => Ty::Str,
            Value::Na => Ty::Na,
            Value::Unit => Ty::Unit,
            Value::Vec(v) => Ty::vec_of(v.elem.clone()),
            Value::DataFrame(_) => Ty::DataFrame,
            Value::GroupedDataFrame(_) => Ty::GroupedDataFrame,
            Value::Record(_) => Ty::Record,
            Value::Func(_) | Value::Builtin(_) => Ty::Fn,
        }
    }

    /// The form used by `print`: strings without quotes at the top level.
    pub fn display(&self) -> String {
        let mut s = String::new();
        self.write(&mut s, false);
        s
    }

    /// The form used by the REPL: strings in quotes, with escapes.
    pub fn repr(&self) -> String {
        let mut s = String::new();
        self.write(&mut s, true);
        s
    }

    fn write(&self, out: &mut String, quote: bool) {
        match self {
            Value::Int(n) => out.push_str(&n.to_string()),
            Value::Float(f) => out.push_str(&format_float(*f)),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Str(s) => {
                if quote {
                    out.push_str(&quote_str(s));
                } else {
                    out.push_str(s);
                }
            }
            Value::Na => out.push_str("na"),
            Value::Unit => out.push_str("()"),
            Value::Vec(v) => {
                out.push('[');
                for (i, item) in v.items.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    item.write(out, true);
                }
                out.push(']');
            }
            Value::DataFrame(df) => {
                out.push_str(&df.display());
            }
            Value::GroupedDataFrame(gdf) => {
                out.push_str(&gdf.display());
            }
            Value::Record(rec) => {
                if quote {
                    out.push_str(&rec.format_repr());
                } else {
                    out.push_str(&rec.format_display());
                }
            }
            Value::Func(f) => {
                out.push_str("<fn ");
                out.push_str(&f.decl.name.name);
                out.push('>');
            }
            Value::Builtin(b) => {
                out.push_str("<built-in fn ");
                out.push_str(b.name);
                out.push('>');
            }
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display())
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

/// Formats a Float with a decimal point or exponent, using the shortest form
/// that reads back exactly (section 8.1): `3.0`, `0.1`, `1e-7`, `inf`, `NaN`.
pub fn format_float(f: f64) -> String {
    format!("{f:?}")
}

fn quote_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Converts a value to type `t` if the value may be stored there: the same
/// type, `na`, or `Int` widened to `Float` (also element-wise for vectors).
/// A target type containing `Na` accepts any matching value.
pub fn coerce(v: Value, t: &Ty) -> Option<Value> {
    match (t, v) {
        (_, Value::Na) => Some(Value::Na),
        (Ty::Na | Ty::Unknown, v) => Some(v),
        (Ty::Float, Value::Int(i)) => Some(Value::Float(i as f64)),
        (Ty::Int, v @ Value::Int(_))
        | (Ty::Float, v @ Value::Float(_))
        | (Ty::Bool, v @ Value::Bool(_))
        | (Ty::Str, v @ Value::Str(_))
        | (Ty::Unit, v @ Value::Unit)
        | (Ty::DataFrame, v @ Value::DataFrame(_))
        | (Ty::GroupedDataFrame, v @ Value::GroupedDataFrame(_))
        | (Ty::Record, v @ Value::Record(_))
        | (Ty::Fn, v @ (Value::Func(_) | Value::Builtin(_))) => Some(v),
        (Ty::Vec(te), Value::Vec(vv)) => {
            if vv.elem == **te || **te == Ty::Na {
                return Some(Value::Vec(vv));
            }
            if !te.accepts(&vv.elem) {
                return None;
            }
            let items = vv
                .items
                .iter()
                .cloned()
                .map(|x| coerce(x, te))
                .collect::<Option<Vec<_>>>()?;
            let elem = if te.has_na() {
                vv.elem.clone()
            } else {
                (**te).clone()
            };
            Some(Value::vector(elem, items))
        }
        _ => None,
    }
}
