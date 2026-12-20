//! Implementations of the Stage 1 built-in functions (section 8.1).

use std::io::Write;

use sammet_check::builtins::BuiltinSig;
use sammet_check::Ty;

use crate::ops::{type_err, RtErr};
use crate::value::{coerce, Value};

/// Largest vector a built-in such as `seq` will create.
pub const MAX_VECTOR_LEN: usize = 1 << 28;

/// Calls a built-in. `slots` holds the arguments in parameter order (see
/// [`BuiltinSig::all_params`]) and `extra` the variadic arguments.
pub fn call(
    out: &mut dyn Write,
    sig: &BuiltinSig,
    slots: Vec<Option<Value>>,
    extra: Vec<Value>,
) -> Result<Value, RtErr> {
    let name = sig.name;
    let mut slots = slots.into_iter();
    let mut next = || slots.next().flatten();
    match name {
        "print" => {
            let text: Vec<String> = extra.iter().map(Value::display).collect();
            // Output errors (such as a closed pipe) are not program errors.
            let _ = writeln!(out, "{}", text.join(" "));
            Ok(Value::Unit)
        }
        "typeof" => Ok(Value::str(&arg(next(), "x")?.ty().to_string())),
        "length" => match arg(next(), "x")? {
            Value::Vec(v) => Ok(Value::Int(v.items.len() as i64)),
            Value::Str(s) => Ok(Value::Int(s.chars().count() as i64)),
            Value::Na => Err(na_err("length", "`length(na)` has no value")),
            other => Err(type_err(format!(
                "`length` needs a vector or a string, found `{}`",
                other.ty()
            ))),
        },
        "abs" => map_numeric(name, &arg(next(), "x")?, &|v| match v {
            Value::Int(i) => i.checked_abs().map(Value::Int).ok_or_else(|| {
                RtErr::new(
                    "E0402",
                    format!("integer overflow: `abs({i})` does not fit in `Int`"),
                )
            }),
            Value::Float(f) => Ok(Value::Float(f.abs())),
            _ => unreachable!("map_numeric passes numbers only"),
        }),
        "sqrt" => map_float(name, &arg(next(), "x")?, f64::sqrt),
        "exp" => map_float(name, &arg(next(), "x")?, f64::exp),
        "ln" => map_float(name, &arg(next(), "x")?, f64::ln),
        "log10" => map_float(name, &arg(next(), "x")?, f64::log10),
        "sin" => map_float(name, &arg(next(), "x")?, f64::sin),
        "cos" => map_float(name, &arg(next(), "x")?, f64::cos),
        "tan" => map_float(name, &arg(next(), "x")?, f64::tan),
        "floor" => map_numeric(name, &arg(next(), "x")?, &|v| match v {
            Value::Float(f) => Ok(Value::Float(f.floor())),
            other => Ok(other.clone()),
        }),
        "ceil" => map_numeric(name, &arg(next(), "x")?, &|v| match v {
            Value::Float(f) => Ok(Value::Float(f.ceil())),
            other => Ok(other.clone()),
        }),
        "round" => {
            let x = arg(next(), "x")?;
            let digits = match next() {
                None => 0,
                Some(Value::Int(d)) => d,
                Some(Value::Na) => return Err(na_err("round", "`digits` is `na`")),
                Some(other) => {
                    return Err(type_err(format!(
                        "`digits` of `round` must be `Int`, found `{}`",
                        other.ty()
                    )))
                }
            };
            map_numeric(name, &x, &|v| match v {
                Value::Float(f) => Ok(Value::Float(round_float(*f, digits))),
                Value::Int(i) => Ok(Value::Int(round_int(*i, digits))),
                _ => unreachable!("map_numeric passes numbers only"),
            })
        }
        "sum" | "mean" | "var" | "sd" | "median" | "range" => {
            let x = arg(next(), "x")?;
            let na_rm = flag(next(), name)?;
            summary(name, &x, na_rm)
        }
        "min" | "max" => {
            let na_rm = flag(next(), name)?;
            extreme(name, &extra, na_rm)
        }
        "seq" => {
            let from = arg(next(), "from")?;
            let to = arg(next(), "to")?;
            let by = next().unwrap_or(Value::Int(1));
            seq(&from, &to, &by)
        }
        "push" => {
            let v = arg(next(), "v")?;
            let x = arg(next(), "x")?;
            match v {
                Value::Vec(mut rc) => {
                    push_into(std::rc::Rc::make_mut(&mut rc), x)?;
                    Ok(Value::Vec(rc))
                }
                Value::Na => Err(na_err("push", "cannot push onto `na`")),
                other => Err(type_err(format!(
                    "`push` needs a vector, found `{}`",
                    other.ty()
                ))),
            }
        }
        "read_csv" => {
            let path = str_arg(next(), "read_csv", "path")?;
            let df = crate::dataframe::DataFrame::read_csv(&path)?;
            Ok(Value::DataFrame(std::rc::Rc::new(df)))
        }
        "write_csv" => {
            let df = df_arg(next(), "write_csv", "df")?;
            let path = str_arg(next(), "write_csv", "path")?;
            df.write_csv(&path)?;
            Ok(Value::Unit)
        }
        "nrow" => {
            let v = arg(next(), "df")?;
            match v {
                Value::DataFrame(df) => Ok(Value::Int(df.nrows as i64)),
                Value::GroupedDataFrame(gdf) => Ok(Value::Int(gdf.df.nrows as i64)),
                Value::Na => Err(na_err("nrow", "`df` is `na`")),
                other => Err(type_err(format!(
                    "`nrow` needs a data frame, found `{}`",
                    other.ty()
                ))),
            }
        }
        "ncol" => {
            let v = arg(next(), "df")?;
            match v {
                Value::DataFrame(df) => Ok(Value::Int(df.ncols() as i64)),
                Value::GroupedDataFrame(gdf) => Ok(Value::Int(gdf.df.ncols() as i64)),
                Value::Na => Err(na_err("ncol", "`df` is `na`")),
                other => Err(type_err(format!(
                    "`ncol` needs a data frame, found `{}`",
                    other.ty()
                ))),
            }
        }
        "names" => {
            let v = arg(next(), "df")?;
            match v {
                Value::DataFrame(df) => Ok(Value::vector(
                    Ty::Str,
                    df.names().into_iter().map(|s| Value::str(&s)).collect(),
                )),
                Value::GroupedDataFrame(gdf) => Ok(Value::vector(
                    Ty::Str,
                    gdf.df.names().into_iter().map(|s| Value::str(&s)).collect(),
                )),
                Value::Record(rec) => Ok(Value::vector(
                    Ty::Str,
                    rec.field_names().into_iter().map(Value::str).collect(),
                )),
                Value::Na => Err(na_err("names", "`df` is `na`")),
                other => Err(type_err(format!(
                    "`names` needs a data frame or record, found `{}`",
                    other.ty()
                ))),
            }
        }
        "head" | "tail" => {
            let df = df_arg(next(), name, "df")?;
            let n = match next() {
                None => 6usize,
                Some(Value::Int(k)) if k >= 0 => k as usize,
                Some(Value::Int(k)) => {
                    return Err(RtErr::new(
                        "E0407",
                        format!("`n` of `{name}` must be non-negative, found {k}"),
                    )
                    .label("negative row count"));
                }
                Some(Value::Na) => return Err(na_err(name, "`n` is `na`")),
                Some(other) => {
                    return Err(type_err(format!(
                        "`n` of `{name}` must be `Int`, found `{}`",
                        other.ty()
                    )));
                }
            };
            let out = if name == "head" {
                df.head(n)
            } else {
                df.tail(n)
            };
            Ok(Value::DataFrame(std::rc::Rc::new(out)))
        }
        "inner_join" | "left_join" => {
            let left = df_arg(next(), name, "left")?;
            let right = df_arg(next(), name, "right")?;
            let by = str_arg(next(), name, "by")?;
            let joined = if name == "inner_join" {
                left.inner_join(&right, &by)?
            } else {
                left.left_join(&right, &by)?
            };
            Ok(Value::DataFrame(std::rc::Rc::new(joined)))
        }
        "quantile" => {
            let x = arg(next(), "x")?;
            let probs = arg(next(), "probs")?;
            let na_rm = flag(next(), name)?;
            crate::stats::quantile(&x, &probs, na_rm)
        }
        "cov" => {
            let x = arg(next(), "x")?;
            let y = arg(next(), "y")?;
            let na_rm = flag(next(), name)?;
            crate::stats::cov(&x, &y, na_rm)
        }
        "cor" => {
            let x = arg(next(), "x")?;
            let y = arg(next(), "y")?;
            let na_rm = flag(next(), name)?;
            crate::stats::cor(&x, &y, na_rm)
        }
        "runif" => {
            let n = arg(next(), "n")?;
            let min = next();
            let max = next();
            let seed = next();
            crate::rng::runif(&n, min, max, seed)
        }
        "rnorm" => {
            let n = arg(next(), "n")?;
            let mean = next();
            let sd = next();
            let seed = next();
            crate::rng::rnorm(&n, mean, sd, seed)
        }
        "sample" => {
            let x = arg(next(), "x")?;
            let n = arg(next(), "n")?;
            let replace = next();
            let seed = next();
            crate::rng::sample(&x, &n, replace, seed)
        }
        other => Err(type_err(format!("unknown built-in function `{other}`"))),
    }
}

fn str_arg(v: Option<Value>, function: &str, param: &str) -> Result<String, RtErr> {
    match arg(v, param)? {
        Value::Str(s) => Ok(s.to_string()),
        Value::Na => Err(na_err(function, &format!("`{param}` is `na`"))),
        other => Err(type_err(format!(
            "`{param}` of `{function}` must be `String`, found `{}`",
            other.ty()
        ))),
    }
}

fn df_arg(
    v: Option<Value>,
    function: &str,
    param: &str,
) -> Result<std::rc::Rc<crate::dataframe::DataFrame>, RtErr> {
    match arg(v, param)? {
        Value::DataFrame(df) => Ok(df),
        Value::GroupedDataFrame(gdf) => Ok(std::rc::Rc::new(gdf.df.clone())),
        Value::Na => Err(na_err(function, &format!("`{param}` is `na`"))),
        other => Err(type_err(format!(
            "`{param}` of `{function}` must be a `DataFrame`, found `{}`",
            other.ty()
        ))),
    }
}

fn arg(v: Option<Value>, name: &str) -> Result<Value, RtErr> {
    v.ok_or_else(|| type_err(format!("missing argument `{name}`")))
}

fn na_err(function: &str, what: &str) -> RtErr {
    RtErr::new(
        "E0406",
        format!("`{function}` needs a definite value: {what}"),
    )
    .label("value is `na`")
}

fn flag(v: Option<Value>, function: &str) -> Result<bool, RtErr> {
    match v {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(b),
        Some(Value::Na) => Err(na_err(function, "`na_rm` is `na`")),
        Some(other) => Err(type_err(format!(
            "`na_rm` of `{function}` must be `Bool`, found `{}`",
            other.ty()
        ))),
    }
}

/// Appends `x` to a vector, checking the element type (section 8.1, `push`).
pub fn push_into(vec: &mut crate::value::VecValue, x: Value) -> Result<(), RtErr> {
    if vec.elem == Ty::Na {
        if !x.is_na() {
            vec.elem = x.ty();
        }
        vec.items.push(x);
        return Ok(());
    }
    let ty = x.ty();
    match coerce(x, &vec.elem) {
        Some(v) => {
            vec.items.push(v);
            Ok(())
        }
        None => Err(type_err(format!(
            "cannot push a value of type `{ty}` onto a `Vec<{}>`",
            vec.elem
        ))
        .label(format!("expected `{}`", vec.elem))),
    }
}

/// Applies `f` to a number, or to each element of a numeric vector; `na`
/// stays `na`.
fn map_numeric(
    name: &str,
    v: &Value,
    f: &dyn Fn(&Value) -> Result<Value, RtErr>,
) -> Result<Value, RtErr> {
    match v {
        Value::Na => Ok(Value::Na),
        Value::Int(_) | Value::Float(_) => f(v),
        Value::Vec(vv) if matches!(vv.elem, Ty::Int | Ty::Float | Ty::Na) => {
            let items = vv
                .items
                .iter()
                .map(|x| if x.is_na() { Ok(Value::Na) } else { f(x) })
                .collect::<Result<Vec<_>, _>>()?;
            let elem = items
                .iter()
                .find(|x| !x.is_na())
                .map_or(vv.elem.clone(), Value::ty);
            Ok(Value::vector(elem, items))
        }
        other => Err(type_err(format!(
            "`{name}` needs a number or a numeric vector, found `{}`",
            other.ty()
        ))),
    }
}

/// Like [`map_numeric`] for functions that always return a Float.
fn map_float(name: &str, v: &Value, f: fn(f64) -> f64) -> Result<Value, RtErr> {
    let r = map_numeric(name, v, &|x| match x {
        Value::Int(i) => Ok(Value::Float(f(*i as f64))),
        Value::Float(x) => Ok(Value::Float(f(*x))),
        _ => unreachable!("map_numeric passes numbers only"),
    })?;
    Ok(match r {
        Value::Vec(mut rc) => {
            std::rc::Rc::make_mut(&mut rc).elem = Ty::Float;
            Value::Vec(rc)
        }
        other => other,
    })
}

/// Rounds half to even at `digits` decimal places (negative `digits` rounds
/// to tens, hundreds and so on).
pub fn round_float(x: f64, digits: i64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    if digits == 0 {
        return x.round_ties_even();
    }
    if digits > 0 {
        if digits > 308 {
            return x;
        }
        let p = 10f64.powi(digits as i32);
        let scaled = x * p;
        if !scaled.is_finite() {
            return x;
        }
        scaled.round_ties_even() / p
    } else {
        if digits < -308 {
            return 0.0 * x.signum();
        }
        let q = 10f64.powi((-digits) as i32);
        (x / q).round_ties_even() * q
    }
}

/// Rounds an Int; with `digits` of 0 or more it is returned unchanged.
pub fn round_int(x: i64, digits: i64) -> i64 {
    if digits >= 0 {
        return x;
    }
    let q: i128 = match u32::try_from(-digits)
        .ok()
        .and_then(|d| 10i128.checked_pow(d))
    {
        Some(q) if q <= i64::MAX as i128 * 2 => q,
        _ => return 0,
    };
    let x = x as i128;
    let floor = x.div_euclid(q) * q;
    let rem = x - floor;
    let rounded = match (2 * rem).cmp(&q) {
        std::cmp::Ordering::Less => floor,
        std::cmp::Ordering::Greater => floor + q,
        std::cmp::Ordering::Equal => {
            if (floor / q) % 2 == 0 {
                floor
            } else {
                floor + q
            }
        }
    };
    rounded.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// The numbers of a summary argument.
enum Nums {
    Ints(Vec<i64>),
    Floats(Vec<f64>),
}

impl Nums {
    fn to_f64(&self) -> Vec<f64> {
        match self {
            Nums::Ints(v) => v.iter().map(|&i| i as f64).collect(),
            Nums::Floats(v) => v.clone(),
        }
    }

    fn len(&self) -> usize {
        match self {
            Nums::Ints(v) => v.len(),
            Nums::Floats(v) => v.len(),
        }
    }
}

/// Collects the numbers of a scalar or vector argument. Returns `None` if a
/// value is `na` and `na_rm` is false.
fn collect(name: &str, v: &Value, na_rm: bool) -> Result<Option<Nums>, RtErr> {
    let bad = |t: Ty| {
        type_err(format!(
            "`{name}` needs a number or a numeric vector, found `{t}`"
        ))
    };
    match v {
        Value::Int(i) => Ok(Some(Nums::Ints(vec![*i]))),
        Value::Float(f) => Ok(Some(Nums::Floats(vec![*f]))),
        Value::Na => Ok(if na_rm {
            Some(Nums::Ints(Vec::new()))
        } else {
            None
        }),
        Value::Vec(vv) => {
            let floats = match vv.elem {
                Ty::Int | Ty::Na => false,
                Ty::Float => true,
                _ => return Err(bad(v.ty())),
            };
            let mut ints = Vec::new();
            let mut fl = Vec::new();
            for item in &vv.items {
                match item {
                    Value::Na if na_rm => {}
                    Value::Na => return Ok(None),
                    Value::Int(i) if floats => fl.push(*i as f64),
                    Value::Int(i) => ints.push(*i),
                    Value::Float(f) => fl.push(*f),
                    other => return Err(bad(other.ty())),
                }
            }
            Ok(Some(if floats {
                Nums::Floats(fl)
            } else {
                Nums::Ints(ints)
            }))
        }
        other => Err(bad(other.ty())),
    }
}

/// Compensated (Neumaier) summation.
pub fn neumaier_sum(xs: impl IntoIterator<Item = f64>) -> f64 {
    let mut sum = 0.0;
    let mut comp = 0.0;
    let mut plain = 0.0;
    for x in xs {
        plain += x;
        let t = sum + x;
        if f64::abs(sum) >= f64::abs(x) {
            comp += (sum - t) + x;
        } else {
            comp += (x - t) + sum;
        }
        sum = t;
    }
    if !plain.is_finite() {
        // Infinities and NaN make the compensation meaningless.
        return plain;
    }
    sum + comp
}

/// Mean by a corrected two-pass method.
fn mean_of(xs: &[f64]) -> f64 {
    let n = xs.len() as f64;
    let m = neumaier_sum(xs.iter().copied()) / n;
    if !m.is_finite() {
        return m;
    }
    m + neumaier_sum(xs.iter().map(|x| x - m)) / n
}

/// Sample variance (denominator n - 1) by the corrected two-pass method.
fn var_of(xs: &[f64]) -> f64 {
    let n = xs.len() as f64;
    let m = mean_of(xs);
    let ss = neumaier_sum(xs.iter().map(|x| (x - m) * (x - m)));
    let c = neumaier_sum(xs.iter().map(|x| x - m));
    ((ss - c * c / n) / (n - 1.0)).max(0.0)
}

fn empty_err(name: &str) -> RtErr {
    RtErr::new("E0407", format!("`{name}` of an empty vector is undefined"))
        .label("no values")
        .help("check `length(x)` first; with `na_rm = true` all values may have been removed")
}

fn summary(name: &str, x: &Value, na_rm: bool) -> Result<Value, RtErr> {
    let Some(nums) = collect(name, x, na_rm)? else {
        return Ok(if name == "range" {
            let elem = match x {
                Value::Vec(v) if v.elem != Ty::Na => v.elem.clone(),
                _ => Ty::Na,
            };
            Value::vector(elem, vec![Value::Na, Value::Na])
        } else {
            Value::Na
        });
    };
    match name {
        "sum" => match nums {
            Nums::Ints(v) => {
                let mut total: i64 = 0;
                for i in v {
                    total = total.checked_add(i).ok_or_else(|| {
                        RtErr::new("E0402", "integer overflow in `sum`")
                            .label("the total does not fit in `Int`")
                            .help("convert the values to Float first, for example `sum(x * 1.0)`")
                    })?;
                }
                Ok(Value::Int(total))
            }
            Nums::Floats(v) => Ok(Value::Float(neumaier_sum(v))),
        },
        "mean" => {
            if nums.len() == 0 {
                return Err(empty_err(name));
            }
            Ok(Value::Float(mean_of(&nums.to_f64())))
        }
        "var" | "sd" => {
            if nums.len() < 2 {
                return Ok(Value::Na);
            }
            let v = var_of(&nums.to_f64());
            Ok(Value::Float(if name == "sd" { v.sqrt() } else { v }))
        }
        "median" => {
            if nums.len() == 0 {
                return Err(empty_err(name));
            }
            let mut xs = nums.to_f64();
            xs.sort_by(f64::total_cmp);
            let n = xs.len();
            let m = if n % 2 == 1 {
                xs[n / 2]
            } else {
                (xs[n / 2 - 1] + xs[n / 2]) / 2.0
            };
            Ok(Value::Float(m))
        }
        "range" => {
            if nums.len() == 0 {
                return Err(empty_err(name));
            }
            let (lo, hi, elem) = min_max(&[nums]);
            Ok(Value::vector(elem, vec![lo, hi]))
        }
        _ => Err(type_err(format!("unknown summary `{name}`"))),
    }
}

/// Smallest and largest value across several groups of numbers, as `Int`
/// when every group is `Int`. NaN propagates.
fn min_max(groups: &[Nums]) -> (Value, Value, Ty) {
    if groups.iter().all(|g| matches!(g, Nums::Ints(_))) {
        let all = groups.iter().flat_map(|g| match g {
            Nums::Ints(v) => v.iter().copied(),
            Nums::Floats(_) => [].iter().copied(),
        });
        let (lo, hi) = all.fold((i64::MAX, i64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
        return (Value::Int(lo), Value::Int(hi), Ty::Int);
    }
    let all: Vec<f64> = groups.iter().flat_map(|g| g.to_f64()).collect();
    if all.iter().any(|x| x.is_nan()) {
        return (Value::Float(f64::NAN), Value::Float(f64::NAN), Ty::Float);
    }
    let lo = all.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = all.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (Value::Float(lo), Value::Float(hi), Ty::Float)
}

fn extreme(name: &str, values: &[Value], na_rm: bool) -> Result<Value, RtErr> {
    let mut groups = Vec::new();
    let mut missing = false;
    for v in values {
        match collect(name, v, na_rm)? {
            Some(g) => groups.push(g),
            None => missing = true,
        }
    }
    if missing {
        return Ok(Value::Na);
    }
    if groups.iter().all(|g| g.len() == 0) {
        return Err(
            RtErr::new("E0407", format!("`{name}` needs at least one value"))
                .label("no values")
                .help("with `na_rm = true` all values may have been removed"),
        );
    }
    let (lo, hi, _) = min_max(&groups);
    Ok(if name == "min" { lo } else { hi })
}

fn seq(from: &Value, to: &Value, by: &Value) -> Result<Value, RtErr> {
    for (v, n) in [(from, "from"), (to, "to"), (by, "by")] {
        match v {
            Value::Int(_) | Value::Float(_) => {}
            Value::Na => return Err(na_err("seq", &format!("`{n}` is `na`"))),
            other => {
                return Err(type_err(format!(
                    "`{n}` of `seq` must be a number, found `{}`",
                    other.ty()
                )))
            }
        }
    }
    let bad_by = || {
        RtErr::new(
            "E0407",
            "`by` of `seq` must be non-zero and point from `from` towards `to`",
        )
        .label("invalid step")
        .help("for a decreasing sequence use a negative `by`, for example `seq(5, 1, by = -1)`")
    };
    let too_long = |n: f64| {
        RtErr::new(
            "E0407",
            format!("`seq` would create {n} elements, which is too many"),
        )
        .label("sequence too long")
    };
    if let (Value::Int(f), Value::Int(t), Value::Int(b)) = (from, to, by) {
        let (f, t, b) = (*f as i128, *t as i128, *b as i128);
        if b == 0 || (t - f).signum() * b.signum() < 0 {
            return Err(bad_by());
        }
        let n = (t - f) / b + 1;
        if n as f64 > MAX_VECTOR_LEN as f64 {
            return Err(too_long(n as f64));
        }
        let items = (0..n).map(|i| Value::Int((f + i * b) as i64)).collect();
        return Ok(Value::vector(Ty::Int, items));
    }
    let as_f = |v: &Value| match v {
        Value::Int(i) => *i as f64,
        Value::Float(x) => *x,
        _ => f64::NAN,
    };
    let (f, t, b) = (as_f(from), as_f(to), as_f(by));
    if !(f.is_finite() && t.is_finite() && b.is_finite()) {
        return Err(RtErr::new("E0407", "`seq` needs finite numbers").label("not finite"));
    }
    if b == 0.0 || (t - f) / b < 0.0 {
        return Err(bad_by());
    }
    let n = ((t - f) / b + 1e-10).floor() + 1.0;
    if n > MAX_VECTOR_LEN as f64 {
        return Err(too_long(n));
    }
    let items = (0..n as usize)
        .map(|i| Value::Float(f + i as f64 * b))
        .collect();
    Ok(Value::vector(Ty::Float, items))
}
