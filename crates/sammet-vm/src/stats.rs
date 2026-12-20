//! Statistical functions introduced in Stage 2: `quantile`, `cov` and `cor`.

use sammet_check::Ty;

use crate::builtins::neumaier_sum;
use crate::ops::{type_err, RtErr};
use crate::value::Value;

fn as_num_slice(name: &str, v: &Value, na_rm: bool) -> Result<Option<Vec<f64>>, RtErr> {
    let bad = |t: Ty| {
        type_err(format!(
            "`{name}` needs a number or a numeric vector, found `{t}`"
        ))
    };
    match v {
        Value::Int(i) => Ok(Some(vec![*i as f64])),
        Value::Float(f) => Ok(Some(vec![*f])),
        Value::Na => Ok(if na_rm { Some(Vec::new()) } else { None }),
        Value::Vec(vv) => {
            if !matches!(vv.elem, Ty::Int | Ty::Float | Ty::Na) {
                return Err(bad(v.ty()));
            }
            let mut out = Vec::with_capacity(vv.items.len());
            for item in &vv.items {
                match item {
                    Value::Na if na_rm => {}
                    Value::Na => return Ok(None),
                    Value::Int(i) => out.push(*i as f64),
                    Value::Float(f) => out.push(*f),
                    other => return Err(bad(other.ty())),
                }
            }
            Ok(Some(out))
        }
        other => Err(bad(other.ty())),
    }
}

type NumPair = (Vec<f64>, Vec<f64>);

fn pairwise_numeric(
    name: &str,
    x: &Value,
    y: &Value,
    na_rm: bool,
) -> Result<Option<NumPair>, RtErr> {
    let (xs_items, ys_items) = match (x, y) {
        (Value::Vec(vx), Value::Vec(vy)) => {
            if !matches!(vx.elem, Ty::Int | Ty::Float | Ty::Na) {
                return Err(type_err(format!(
                    "`{name}` needs numeric vectors, found `{}`",
                    x.ty()
                )));
            }
            if !matches!(vy.elem, Ty::Int | Ty::Float | Ty::Na) {
                return Err(type_err(format!(
                    "`{name}` needs numeric vectors, found `{}`",
                    y.ty()
                )));
            }
            if vx.items.len() != vy.items.len() {
                return Err(RtErr::new(
                    "E0404",
                    format!(
                        "`{name}` needs equal vector lengths, found {} and {}",
                        vx.items.len(),
                        vy.items.len()
                    ),
                )
                .label(format!(
                    "lengths {} and {}",
                    vx.items.len(),
                    vy.items.len()
                )));
            }
            (&vx.items, &vy.items)
        }
        _ => {
            return Err(type_err(format!(
                "`{name}` needs two numeric vectors, found `{}` and `{}`",
                x.ty(),
                y.ty()
            )));
        }
    };

    let mut xs = Vec::with_capacity(xs_items.len());
    let mut ys = Vec::with_capacity(ys_items.len());
    for (a, b) in xs_items.iter().zip(ys_items.iter()) {
        match (a, b) {
            (Value::Na, _) | (_, Value::Na) => {
                if !na_rm {
                    return Ok(None);
                }
            }
            (va, vb) => {
                let fa = match va {
                    Value::Int(i) => *i as f64,
                    Value::Float(f) => *f,
                    other => {
                        return Err(type_err(format!(
                            "`{name}` needs numeric vectors, found element of type `{}`",
                            other.ty()
                        )));
                    }
                };
                let fb = match vb {
                    Value::Int(i) => *i as f64,
                    Value::Float(f) => *f,
                    other => {
                        return Err(type_err(format!(
                            "`{name}` needs numeric vectors, found element of type `{}`",
                            other.ty()
                        )));
                    }
                };
                xs.push(fa);
                ys.push(fb);
            }
        }
    }
    Ok(Some((xs, ys)))
}

fn mean_two_pass(xs: &[f64]) -> f64 {
    let n = xs.len() as f64;
    let m = neumaier_sum(xs.iter().copied()) / n;
    if !m.is_finite() {
        return m;
    }
    m + neumaier_sum(xs.iter().map(|x| x - m)) / n
}

fn parse_prob(v: &Value) -> Result<f64, RtErr> {
    let p = match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Na => {
            return Err(
                RtErr::new("E0406", "`probs` of `quantile` cannot be `na`").label("value is `na`")
            );
        }
        other => {
            return Err(type_err(format!(
                "`probs` of `quantile` must be a number or numeric vector, found `{}`",
                other.ty()
            )));
        }
    };
    if p.is_nan() || !(0.0..=1.0).contains(&p) {
        return Err(RtErr::new(
            "E0407",
            format!("probability {p} in `quantile` must be between 0 and 1"),
        )
        .label("probability out of range")
        .help("use probabilities in [0.0, 1.0], for example `[0.25, 0.5, 0.75]`"));
    }
    Ok(p)
}

/// R Type 7 quantile with linear interpolation (`h = (n - 1) * p`).
pub fn quantile(x: &Value, probs: &Value, na_rm: bool) -> Result<Value, RtErr> {
    let is_vec_probs = matches!(probs, Value::Vec(_));
    let ps: Vec<f64> = match probs {
        Value::Vec(vv) => vv.items.iter().map(parse_prob).collect::<Result<_, _>>()?,
        other => vec![parse_prob(other)?],
    };

    let Some(mut xs) = as_num_slice("quantile", x, na_rm)? else {
        return Ok(Value::Na);
    };
    if xs.is_empty() {
        return Err(
            RtErr::new("E0407", "`quantile` of an empty vector is undefined")
                .label("no values")
                .help(
                    "check `length(x)` first; with `na_rm = true` all values may have been removed",
                ),
        );
    }

    xs.sort_by(f64::total_cmp);
    let n = xs.len();
    let compute = |p: f64| -> f64 {
        if n == 1 {
            return xs[0];
        }
        let h = (n - 1) as f64 * p;
        let lo = h.floor() as usize;
        let hi = h.ceil() as usize;
        if lo == hi {
            xs[lo]
        } else {
            let frac = h - lo as f64;
            xs[lo] + frac * (xs[hi] - xs[lo])
        }
    };

    if is_vec_probs {
        let items = ps.into_iter().map(|p| Value::Float(compute(p))).collect();
        Ok(Value::vector(Ty::Float, items))
    } else {
        Ok(Value::Float(compute(ps[0])))
    }
}

/// Sample covariance (denominator `n - 1`) using pairwise complete
/// observations when `na_rm` is true.
pub fn cov(x: &Value, y: &Value, na_rm: bool) -> Result<Value, RtErr> {
    let Some((xs, ys)) = pairwise_numeric("cov", x, y, na_rm)? else {
        return Ok(Value::Na);
    };
    if xs.len() < 2 {
        return Err(RtErr::new(
            "E0407",
            format!(
                "`cov` needs at least 2 complete observations, found {}",
                xs.len()
            ),
        )
        .label("too few observations"));
    }
    let mx = mean_two_pass(&xs);
    let my = mean_two_pass(&ys);
    let sxy = neumaier_sum(xs.iter().zip(&ys).map(|(a, b)| (a - mx) * (b - my)));
    Ok(Value::Float(sxy / (xs.len() - 1) as f64))
}

/// Pearson correlation coefficient using pairwise complete observations when
/// `na_rm` is true.
pub fn cor(x: &Value, y: &Value, na_rm: bool) -> Result<Value, RtErr> {
    let Some((xs, ys)) = pairwise_numeric("cor", x, y, na_rm)? else {
        return Ok(Value::Na);
    };
    if xs.len() < 2 {
        return Err(RtErr::new(
            "E0407",
            format!(
                "`cor` needs at least 2 complete observations, found {}",
                xs.len()
            ),
        )
        .label("too few observations"));
    }
    let mx = mean_two_pass(&xs);
    let my = mean_two_pass(&ys);
    let sxx = neumaier_sum(xs.iter().map(|a| (a - mx) * (a - mx)));
    let syy = neumaier_sum(ys.iter().map(|b| (b - my) * (b - my)));
    if sxx == 0.0 || syy == 0.0 {
        return Err(RtErr::new("E0407", "cannot compute `cor`: zero variance")
            .label("constant vector")
            .help("Pearson correlation is undefined when either vector has zero variance"));
    }
    let sxy = neumaier_sum(xs.iter().zip(&ys).map(|(a, b)| (a - mx) * (b - my)));
    Ok(Value::Float((sxy / (sxx * syy).sqrt()).clamp(-1.0, 1.0)))
}
