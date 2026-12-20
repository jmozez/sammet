//! Deterministic pure-Rust seeded PRNG (SplitMix64 + Xoshiro256**) and
//! Box-Muller normal sampler for `runif`, `rnorm` and `sample`.

use std::f64::consts::TAU;

use sammet_check::Ty;

use crate::builtins::MAX_VECTOR_LEN;
use crate::ops::{type_err, RtErr};
use crate::value::Value;

/// SplitMix64 generator used to expand a single 64-bit seed into four state
/// words for Xoshiro256**.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// Xoshiro256** deterministic PRNG.
pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    pub fn from_seed(seed: u64) -> Self {
        let mut sm = SplitMix64(seed);
        Rng {
            s: [sm.next_u64(), sm.next_u64(), sm.next_u64(), sm.next_u64()],
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let result = self.s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        result
    }

    /// Uniform `f64` in `[0.0, 1.0)`.
    pub fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }

    /// Uniform `usize` in `0..bound` without modulo bias.
    pub fn next_usize(&mut self, bound: usize) -> usize {
        let b = bound as u64;
        let threshold = b.wrapping_neg() % b;
        loop {
            let r = self.next_u64();
            if r >= threshold {
                return (r % b) as usize;
            }
        }
    }
}

fn check_n(name: &str, v: &Value) -> Result<usize, RtErr> {
    match v {
        Value::Int(n) => {
            if *n < 0 {
                return Err(RtErr::new(
                    "E0407",
                    format!("`n` of `{name}` must be non-negative, found {n}"),
                )
                .label("negative count"));
            }
            if *n as usize > MAX_VECTOR_LEN {
                return Err(RtErr::new(
                    "E0407",
                    format!("`n` of `{name}` ({n}) exceeds maximum vector length"),
                )
                .label("too many samples"));
            }
            Ok(*n as usize)
        }
        Value::Na => {
            Err(RtErr::new("E0406", format!("`n` of `{name}` is `na`")).label("value is `na`"))
        }
        other => Err(type_err(format!(
            "`n` of `{name}` must be `Int`, found `{}`",
            other.ty()
        ))),
    }
}

fn check_seed(name: &str, v: Option<Value>) -> Result<u64, RtErr> {
    match v {
        None => Ok(42),
        Some(Value::Int(s)) => Ok(s as u64),
        Some(Value::Na) => {
            Err(RtErr::new("E0406", format!("`seed` of `{name}` is `na`")).label("value is `na`"))
        }
        Some(other) => Err(type_err(format!(
            "`seed` of `{name}` must be `Int`, found `{}`",
            other.ty()
        ))),
    }
}

fn as_float_opt(name: &str, param: &str, v: Option<Value>, default: f64) -> Result<f64, RtErr> {
    match v {
        None => Ok(default),
        Some(Value::Int(i)) => Ok(i as f64),
        Some(Value::Float(f)) => Ok(f),
        Some(Value::Na) => Err(
            RtErr::new("E0406", format!("`{param}` of `{name}` is `na`")).label("value is `na`"),
        ),
        Some(other) => Err(type_err(format!(
            "`{param}` of `{name}` must be a number, found `{}`",
            other.ty()
        ))),
    }
}

/// Generates `n` uniform random draws in `[min, max)`.
pub fn runif(
    n_val: &Value,
    min_val: Option<Value>,
    max_val: Option<Value>,
    seed_val: Option<Value>,
) -> Result<Value, RtErr> {
    let n = check_n("runif", n_val)?;
    let lo = as_float_opt("runif", "min", min_val, 0.0)?;
    let hi = as_float_opt("runif", "max", max_val, 1.0)?;
    let seed = check_seed("runif", seed_val)?;
    if !lo.is_finite() || !hi.is_finite() || lo > hi {
        return Err(RtErr::new(
            "E0407",
            format!("`runif` needs finite bounds with `min <= max`, found {lo} and {hi}"),
        )
        .label("invalid bounds"));
    }
    let span = hi - lo;
    let mut rng = Rng::from_seed(seed);
    let mut items = Vec::with_capacity(n);
    for _ in 0..n {
        items.push(Value::Float(lo + rng.next_f64() * span));
    }
    Ok(Value::vector(Ty::Float, items))
}

/// Generates `n` normal random draws using the Box-Muller transform.
pub fn rnorm(
    n_val: &Value,
    mean_val: Option<Value>,
    sd_val: Option<Value>,
    seed_val: Option<Value>,
) -> Result<Value, RtErr> {
    let n = check_n("rnorm", n_val)?;
    let mean = as_float_opt("rnorm", "mean", mean_val, 0.0)?;
    let sd = as_float_opt("rnorm", "sd", sd_val, 1.0)?;
    let seed = check_seed("rnorm", seed_val)?;
    if !mean.is_finite() || !sd.is_finite() || sd < 0.0 {
        return Err(RtErr::new(
            "E0407",
            format!("`rnorm` needs a finite `mean` and non-negative finite `sd`, found mean={mean}, sd={sd}"),
        )
        .label("invalid parameters"));
    }
    let mut rng = Rng::from_seed(seed);
    let mut items = Vec::with_capacity(n);
    while items.len() < n {
        let u1 = rng.next_f64().max(f64::MIN_POSITIVE);
        let u2 = rng.next_f64();
        let r = (-2.0 * u1.ln()).sqrt();
        let theta = TAU * u2;
        items.push(Value::Float(mean + sd * r * theta.cos()));
        if items.len() < n {
            items.push(Value::Float(mean + sd * r * theta.sin()));
        }
    }
    Ok(Value::vector(Ty::Float, items))
}

/// Samples `n` elements from vector `x`, with or without replacement.
pub fn sample(
    x_val: &Value,
    n_val: &Value,
    replace_val: Option<Value>,
    seed_val: Option<Value>,
) -> Result<Value, RtErr> {
    let vec = match x_val {
        Value::Vec(v) => v,
        Value::Na => {
            return Err(RtErr::new("E0406", "`x` of `sample` is `na`").label("value is `na`"));
        }
        other => {
            return Err(type_err(format!(
                "`sample` needs a vector, found `{}`",
                other.ty()
            )));
        }
    };
    let n = check_n("sample", n_val)?;
    let replace = match replace_val {
        None => false,
        Some(Value::Bool(b)) => b,
        Some(Value::Na) => {
            return Err(RtErr::new("E0406", "`replace` of `sample` is `na`").label("value is `na`"));
        }
        Some(other) => {
            return Err(type_err(format!(
                "`replace` of `sample` must be `Bool`, found `{}`",
                other.ty()
            )));
        }
    };
    let seed = check_seed("sample", seed_val)?;

    let len = vec.items.len();
    if !replace && n > len {
        return Err(RtErr::new(
            "E0407",
            format!("cannot sample {n} elements without replacement from a vector of length {len}"),
        )
        .label("sample larger than population")
        .help("pass `replace = true` to sample with replacement"));
    }

    let mut rng = Rng::from_seed(seed);
    let items = if n == 0 {
        Vec::new()
    } else if replace {
        if len == 0 {
            return Err(
                RtErr::new("E0407", "cannot sample from an empty vector").label("empty vector")
            );
        }
        (0..n)
            .map(|_| vec.items[rng.next_usize(len)].clone())
            .collect()
    } else {
        let mut pool: Vec<usize> = (0..len).collect();
        for i in 0..n {
            let j = i + rng.next_usize(len - i);
            pool.swap(i, j);
        }
        pool[..n]
            .iter()
            .map(|&idx| vec.items[idx].clone())
            .collect()
    };

    Ok(Value::vector(vec.elem.clone(), items))
}
