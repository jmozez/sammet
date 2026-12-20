//! Types shared by the checker and the interpreter (section 5).

use std::fmt;

use sammet_syntax::ast::{BinaryOp, TypeExpr, TypeKind};
use sammet_syntax::Diagnostic;

/// A sammet type. `Unknown` is used only by the static checker, for values
/// whose type cannot be proved before running.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Str,
    Na,
    Unit,
    Fn,
    Vec(Box<Ty>),
    DataFrame,
    GroupedDataFrame,
    Record,
    Unknown,
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Int => f.write_str("Int"),
            Ty::Float => f.write_str("Float"),
            Ty::Bool => f.write_str("Bool"),
            Ty::Str => f.write_str("String"),
            Ty::Na => f.write_str("Na"),
            Ty::Unit => f.write_str("Unit"),
            Ty::Fn => f.write_str("Fn"),
            Ty::Vec(t) => write!(f, "Vec<{t}>"),
            Ty::DataFrame => f.write_str("DataFrame"),
            Ty::GroupedDataFrame => f.write_str("GroupedDataFrame"),
            Ty::Record => f.write_str("Record"),
            Ty::Unknown => f.write_str("?"),
        }
    }
}

impl Ty {
    pub fn vec_of(t: Ty) -> Ty {
        Ty::Vec(Box::new(t))
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float)
    }

    pub fn is_vec(&self) -> bool {
        matches!(self, Ty::Vec(_))
    }

    /// True if the type is `Na` or contains `Na` (an element type not yet
    /// known, as in `Vec<Na>` for `[]`).
    pub fn has_na(&self) -> bool {
        match self {
            Ty::Na => true,
            Ty::Vec(t) => t.has_na(),
            _ => false,
        }
    }

    /// True if the type is fully known (no `Unknown` parts).
    pub fn is_known(&self) -> bool {
        match self {
            Ty::Unknown => false,
            Ty::Vec(t) => t.is_known(),
            _ => true,
        }
    }

    /// True if a value of type `value` may be stored where `self` is
    /// expected: the same type, `na`, or `Int` widened to `Float`
    /// (section 5.2). `Unknown` on either side is accepted.
    pub fn accepts(&self, value: &Ty) -> bool {
        match (self, value) {
            (_, Ty::Na) | (_, Ty::Unknown) | (Ty::Unknown, _) | (Ty::Na, _) => true,
            (Ty::Float, Ty::Int) => true,
            (Ty::Vec(t), Ty::Vec(v)) => t.accepts(v),
            (a, b) => a == b,
        }
    }

    /// The common type of two vector elements, if there is one: `na` takes
    /// the other type and `Int` with `Float` gives `Float` (section 5.5).
    pub fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
        match (a, b) {
            (Ty::Unknown, _) | (_, Ty::Unknown) => Some(Ty::Unknown),
            (Ty::Na, x) | (x, Ty::Na) => Some(x.clone()),
            (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int) => Some(Ty::Float),
            (Ty::Vec(x), Ty::Vec(y)) => Ty::unify(x, y).map(Ty::vec_of),
            (x, y) if x == y => Some(x.clone()),
            _ => None,
        }
    }
}

fn is_num_or_na(t: &Ty) -> bool {
    matches!(t, Ty::Int | Ty::Float | Ty::Na)
}

/// The result type of a binary operator applied to two scalar types, or
/// `None` if the operator does not apply (sections 5.3, 5.4 and 5.7).
pub fn scalar_binary_ty(op: BinaryOp, l: &Ty, r: &Ty) -> Option<Ty> {
    use Ty::*;
    if matches!(l, Unknown) || matches!(r, Unknown) {
        return Some(Unknown);
    }
    if l.is_vec() || r.is_vec() {
        return None;
    }
    match op {
        BinaryOp::Eq | BinaryOp::Ne => {
            let ok = match (l, r) {
                (Na, _) | (_, Na) => true,
                (a, b) if a.is_numeric() && b.is_numeric() => true,
                (Str, Str) | (Bool, Bool) | (Unit, Unit) => true,
                _ => false,
            };
            ok.then_some(Bool)
        }
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            let ok = match (l, r) {
                (Na, x) | (x, Na) => matches!(x, Int | Float | Str | Na),
                (a, b) if a.is_numeric() && b.is_numeric() => true,
                (Str, Str) => true,
                _ => false,
            };
            ok.then_some(Bool)
        }
        BinaryOp::Add => match (l, r) {
            (Na, x) | (x, Na) if matches!(x, Int | Float | Str | Na) => Some(x.clone()),
            (Int, Int) => Some(Int),
            (a, b) if a.is_numeric() && b.is_numeric() => Some(Float),
            (Str, Str) => Some(Str),
            _ => None,
        },
        BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Rem | BinaryOp::Pow => match (l, r) {
            (Na, x) | (x, Na) if is_num_or_na(x) => Some(x.clone()),
            (Int, Int) => Some(Int),
            (a, b) if a.is_numeric() && b.is_numeric() => Some(Float),
            _ => None,
        },
        BinaryOp::Div => {
            if is_num_or_na(l) && is_num_or_na(r) {
                if *l == Na && *r == Na {
                    Some(Na)
                } else {
                    Some(Float)
                }
            } else {
                None
            }
        }
        BinaryOp::And | BinaryOp::Or => {
            (matches!(l, Bool | Na) && matches!(r, Bool | Na)).then_some(Bool)
        }
    }
}

/// The result type of a binary operator, including element-wise operations
/// on vectors and scalar broadcasting (section 5.5). Nested vectors do not
/// broadcast in Stage 1.
pub fn binary_ty(op: BinaryOp, l: &Ty, r: &Ty) -> Option<Ty> {
    if matches!(op, BinaryOp::And | BinaryOp::Or) {
        return scalar_binary_ty(op, l, r);
    }
    match (l, r) {
        (Ty::Unknown, _) | (_, Ty::Unknown) => Some(Ty::Unknown),
        (Ty::Vec(a), Ty::Vec(b)) => scalar_binary_ty(op, a, b).map(Ty::vec_of),
        (Ty::Vec(a), s) => scalar_binary_ty(op, a, s).map(Ty::vec_of),
        (s, Ty::Vec(b)) => scalar_binary_ty(op, s, b).map(Ty::vec_of),
        (a, b) => scalar_binary_ty(op, a, b),
    }
}

/// Resolves a type annotation. Problems are added to `errors`; the returned
/// type is `Unknown` where the annotation could not be understood.
pub fn resolve_type_expr(t: &TypeExpr, errors: &mut Vec<Diagnostic>) -> Ty {
    if let Some(unit) = &t.unit {
        errors.push(
            Diagnostic::check(
                "E0390",
                "unit-annotated types are parsed but not yet supported in this version",
                unit.span,
            )
            .with_label("unit annotation")
            .with_note("units and dimensional checking arrive with the units stage"),
        );
    }
    match &t.kind {
        TypeKind::Named(name) => match name.name.as_str() {
            "Int" | "i64" => Ty::Int,
            "Float" | "f64" => Ty::Float,
            "Bool" => Ty::Bool,
            "String" => Ty::Str,
            "Na" => Ty::Na,
            "Unit" => Ty::Unit,
            "Fn" => Ty::Fn,
            "DataFrame" => Ty::DataFrame,
            "GroupedDataFrame" => Ty::GroupedDataFrame,
            "Record" => Ty::Record,
            "Vec" => {
                errors.push(
                    Diagnostic::check("E0306", "type `Vec` needs an element type", name.span)
                        .with_label("missing element type")
                        .with_help("write the element type, for example `Vec<Float>`"),
                );
                Ty::Unknown
            }
            other => {
                errors.push(unknown_type(other, name.span));
                Ty::Unknown
            }
        },
        TypeKind::Generic { name, arg } => {
            let inner = resolve_type_expr(arg, errors);
            if name.name == "Vec" {
                Ty::vec_of(inner)
            } else {
                errors.push(unknown_type(&name.name, name.span));
                Ty::Unknown
            }
        }
        TypeKind::Fn { params, ret } => {
            for p in params {
                resolve_type_expr(p, errors);
            }
            resolve_type_expr(ret, errors);
            Ty::Fn
        }
    }
}

fn unknown_type(name: &str, span: sammet_syntax::Span) -> Diagnostic {
    Diagnostic::check("E0301", format!("unknown type `{name}`"), span)
        .with_label("not a known type")
        .with_help("types are Int, Float, Bool, String, Vec<T>, DataFrame, GroupedDataFrame, Record, Na, Unit and Fn (with the aliases i64 and f64)")
}

/// Resolves a type annotation, ignoring any problems (they are reported by
/// the checker).
pub fn resolve_type_quiet(t: &TypeExpr) -> Ty {
    resolve_type_expr(t, &mut Vec::new())
}
