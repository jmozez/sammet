//! Arithmetic, comparison and logical operators (sections 5.3 to 5.7).

use std::cmp::Ordering;

use sammet_check::types::scalar_binary_ty;
use sammet_check::Ty;
use sammet_syntax::ast::{BinaryOp, UnaryOp};
use sammet_syntax::{Diagnostic, Span};

use crate::value::Value;

/// A run-time error not yet tied to a source location.
#[derive(Clone, Debug, PartialEq)]
pub struct RtErr {
    pub code: &'static str,
    pub message: String,
    pub label: Option<String>,
    pub help: Option<String>,
}

impl RtErr {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        RtErr {
            code,
            message: message.into(),
            label: None,
            help: None,
        }
    }

    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.label = Some(l.into());
        self
    }

    pub fn help(mut self, h: impl Into<String>) -> Self {
        self.help = Some(h.into());
        self
    }

    /// Attaches the error to a source location.
    pub fn at(self, span: Span) -> Diagnostic {
        let mut d = Diagnostic::runtime(self.code, self.message, span);
        if let Some(l) = self.label {
            d = d.with_label(l);
        }
        if let Some(h) = self.help {
            d = d.with_help(h);
        }
        d
    }
}

/// A type error found while running (`E0405`).
pub fn type_err(message: impl Into<String>) -> RtErr {
    RtErr::new("E0405", message)
}

fn overflow(l: &Value, op: BinaryOp, r: &Value) -> RtErr {
    RtErr::new(
        "E0402",
        format!(
            "integer overflow: `{} {} {}` does not fit in `Int`",
            l.repr(),
            op.symbol(),
            r.repr()
        ),
    )
    .label("result is too large for a 64-bit integer")
    .help("use Float values for very large numbers, for example `1.0 * x`")
}

fn op_type_err(op: BinaryOp, l: &Value, r: &Value) -> RtErr {
    type_err(format!(
        "cannot apply `{}` to `{}` and `{}`",
        op.symbol(),
        l.ty(),
        r.ty()
    ))
    .label("mismatched types")
}

fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// Integer power with overflow checking; a negative exponent is `E0409`.
pub fn int_pow(base: i64, exp: i64) -> Result<i64, RtErr> {
    if exp < 0 {
        return Err(RtErr::new(
            "E0409",
            format!("negative exponent `{exp}` in integer power"),
        )
        .label("an `Int` raised to a negative power is not an `Int`")
        .help(format!(
            "write the base as a Float, for example `{}.0^{}`",
            base, exp
        )));
    }
    let too_big = || {
        RtErr::new(
            "E0402",
            format!("integer overflow: `{base}^{exp}` does not fit in `Int`"),
        )
        .label("result is too large for a 64-bit integer")
        .help("use a Float base for very large powers, for example `2.0^100`")
    };
    match u32::try_from(exp) {
        Ok(e) => base.checked_pow(e).ok_or_else(too_big),
        Err(_) => match base {
            0 => Ok(0),
            1 => Ok(1),
            -1 => Ok(if exp % 2 == 0 { 1 } else { -1 }),
            _ => Err(too_big()),
        },
    }
}

/// Applies a binary operator (not `&&` or `||`) to two scalar values.
pub fn scalar_binary(op: BinaryOp, l: &Value, r: &Value) -> Result<Value, RtErr> {
    use Value::*;
    if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
        let eq = match (l, r) {
            (Na, Na) => true,
            (Na, _) | (_, Na) => false,
            (Int(a), Int(b)) => a == b,
            (Str(a), Str(b)) => a == b,
            (Bool(a), Bool(b)) => a == b,
            (Unit, Unit) => true,
            (a, b) => match (as_f64(a), as_f64(b)) {
                (Some(x), Some(y)) => x == y,
                _ => return Err(op_type_err(op, l, r)),
            },
        };
        return Ok(Bool(if op == BinaryOp::Eq { eq } else { !eq }));
    }
    if l.is_na() || r.is_na() {
        // `na` propagates, but only through operations that apply to the
        // other operand's type.
        return match scalar_binary_ty(op, &l.ty(), &r.ty()) {
            Some(_) => Ok(Na),
            None => Err(op_type_err(op, l, r)),
        };
    }
    match op {
        BinaryOp::Add => match (l, r) {
            (Int(a), Int(b)) => a.checked_add(*b).map(Int).ok_or_else(|| overflow(l, op, r)),
            (Str(a), Str(b)) => {
                let mut s = String::with_capacity(a.len() + b.len());
                s.push_str(a);
                s.push_str(b);
                Ok(Value::str(&s))
            }
            _ => float_op(op, l, r, |x, y| x + y),
        },
        BinaryOp::Sub => match (l, r) {
            (Int(a), Int(b)) => a.checked_sub(*b).map(Int).ok_or_else(|| overflow(l, op, r)),
            _ => float_op(op, l, r, |x, y| x - y),
        },
        BinaryOp::Mul => match (l, r) {
            (Int(a), Int(b)) => a.checked_mul(*b).map(Int).ok_or_else(|| overflow(l, op, r)),
            _ => float_op(op, l, r, |x, y| x * y),
        },
        BinaryOp::Div => float_op(op, l, r, |x, y| x / y),
        BinaryOp::Rem => match (l, r) {
            (Int(_), Int(0)) => Err(RtErr::new(
                "E0403",
                format!("integer remainder by zero: `{} % 0`", l.repr()),
            )
            .label("the right side is zero")
            .help("check the divisor first, or use Floats (`x % 0.0` is `NaN`)")),
            // `checked_rem` only fails for `i64::MIN % -1`, whose result is 0.
            (Int(a), Int(b)) => Ok(Int(a.checked_rem(*b).unwrap_or(0))),
            _ => float_op(op, l, r, |x, y| x % y),
        },
        BinaryOp::Pow => match (l, r) {
            (Int(a), Int(b)) => int_pow(*a, *b).map(Int),
            _ => float_op(op, l, r, f64::powf),
        },
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let ord = match (l, r) {
                (Int(a), Int(b)) => Some(a.cmp(b)),
                (Str(a), Str(b)) => Some(a.as_ref().cmp(b.as_ref())),
                (a, b) => match (as_f64(a), as_f64(b)) {
                    (Some(x), Some(y)) => x.partial_cmp(&y),
                    _ => return Err(op_type_err(op, l, r)),
                },
            };
            // Comparisons involving NaN are false, as in IEEE 754.
            let result = match ord {
                None => false,
                Some(o) => match op {
                    BinaryOp::Lt => o == Ordering::Less,
                    BinaryOp::Le => o != Ordering::Greater,
                    BinaryOp::Gt => o == Ordering::Greater,
                    _ => o != Ordering::Less,
                },
            };
            Ok(Bool(result))
        }
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::And | BinaryOp::Or => Err(op_type_err(op, l, r)),
    }
}

fn float_op(
    op: BinaryOp,
    l: &Value,
    r: &Value,
    f: impl Fn(f64, f64) -> f64,
) -> Result<Value, RtErr> {
    match (as_f64(l), as_f64(r)) {
        (Some(x), Some(y)) => Ok(Value::Float(f(x, y))),
        _ => Err(op_type_err(op, l, r)),
    }
}

fn nested_err() -> RtErr {
    type_err("element-wise arithmetic on nested vectors is not supported yet")
        .label("nested vector")
        .help("matrices arrive with the linear algebra module")
}

/// Applies a binary operator (not `&&` or `||`), element by element for
/// vectors and with scalar broadcasting (section 5.5).
pub fn binary(op: BinaryOp, l: &Value, r: &Value) -> Result<Value, RtErr> {
    match (l, r) {
        (Value::Vec(a), Value::Vec(b)) => {
            if a.elem.is_vec() || b.elem.is_vec() {
                return Err(nested_err());
            }
            if a.items.len() != b.items.len() {
                return Err(RtErr::new(
                    "E0404",
                    format!(
                        "vector length mismatch: `{}` needs equal lengths, found {} and {}",
                        op.symbol(),
                        a.items.len(),
                        b.items.len()
                    ),
                )
                .label(format!("lengths {} and {}", a.items.len(), b.items.len()))
                .help("sammet does not recycle the shorter vector; make the lengths equal"));
            }
            let elem = scalar_binary_ty(op, &a.elem, &b.elem).ok_or_else(|| {
                type_err(format!(
                    "cannot apply `{}` to `{}` and `{}`",
                    op.symbol(),
                    l.ty(),
                    r.ty()
                ))
            })?;
            let items = a
                .items
                .iter()
                .zip(&b.items)
                .map(|(x, y)| scalar_binary(op, x, y))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::vector(elem, items))
        }
        (Value::Vec(a), s) => {
            if a.elem.is_vec() {
                return Err(nested_err());
            }
            let elem = broadcast_ty(op, &a.elem, &s.ty(), l, r)?;
            let items = a
                .items
                .iter()
                .map(|x| scalar_binary(op, x, s))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::vector(elem, items))
        }
        (s, Value::Vec(b)) => {
            if b.elem.is_vec() {
                return Err(nested_err());
            }
            let elem = broadcast_ty(op, &s.ty(), &b.elem, l, r)?;
            let items = b
                .items
                .iter()
                .map(|y| scalar_binary(op, s, y))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::vector(elem, items))
        }
        _ => scalar_binary(op, l, r),
    }
}

fn broadcast_ty(op: BinaryOp, a: &Ty, b: &Ty, l: &Value, r: &Value) -> Result<Ty, RtErr> {
    scalar_binary_ty(op, a, b).ok_or_else(|| {
        type_err(format!(
            "cannot apply `{}` to `{}` and `{}`",
            op.symbol(),
            l.ty(),
            r.ty()
        ))
    })
}

/// Applies `-` or `!` (element-wise for vectors).
pub fn unary(op: UnaryOp, v: &Value) -> Result<Value, RtErr> {
    match (op, v) {
        (_, Value::Na) => Ok(Value::Na),
        (UnaryOp::Neg, Value::Int(i)) => i.checked_neg().map(Value::Int).ok_or_else(|| {
            RtErr::new(
                "E0402",
                format!("integer overflow: `-({i})` does not fit in `Int`"),
            )
            .label("the smallest `Int` has no positive counterpart")
        }),
        (UnaryOp::Neg, Value::Float(f)) => Ok(Value::Float(-f)),
        (UnaryOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
        (_, Value::Vec(vv)) => {
            let ok = match op {
                UnaryOp::Neg => matches!(vv.elem, Ty::Int | Ty::Float | Ty::Na),
                UnaryOp::Not => matches!(vv.elem, Ty::Bool | Ty::Na),
            };
            if !ok {
                return Err(unary_err(op, v));
            }
            let items = vv
                .items
                .iter()
                .map(|x| unary(op, x))
                .collect::<Result<Vec<_>, _>>()?;
            let elem = match op {
                UnaryOp::Not => Ty::Bool,
                UnaryOp::Neg => vv.elem.clone(),
            };
            Ok(Value::vector(elem, items))
        }
        _ => Err(unary_err(op, v)),
    }
}

fn unary_err(op: UnaryOp, v: &Value) -> RtErr {
    match op {
        UnaryOp::Neg => type_err(format!("cannot negate a value of type `{}`", v.ty())),
        UnaryOp::Not => type_err(format!("`!` needs a `Bool`, found `{}`", v.ty())),
    }
}
