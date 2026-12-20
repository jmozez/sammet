//! Signatures of the Stage 1 built-in functions (section 8.1) and the rules
//! for matching call arguments to parameters (section 4.8).

/// The signature of a built-in function.
#[derive(Debug, PartialEq, Eq)]
pub struct BuiltinSig {
    pub name: &'static str,
    /// Parameters that may be given by position or by name, in order.
    pub params: &'static [&'static str],
    /// How many of `params` must be given.
    pub required: usize,
    /// True if any number of extra positional values may follow (`print`,
    /// `min`, `max`).
    pub variadic: bool,
    /// Options that may only be given by name, such as `na_rm`.
    pub options: &'static [&'static str],
}

impl BuiltinSig {
    /// All parameter names: positional ones first, then named-only options.
    pub fn all_params(&self) -> Vec<&'static str> {
        self.params.iter().chain(self.options).copied().collect()
    }

    /// A readable signature such as `round(x, digits = 0)`.
    pub fn signature(&self) -> String {
        let defaults = |p: &str| match p {
            "digits" => Some("0"),
            "na_rm" => Some("false"),
            "by" => Some("1"),
            "n" => Some("6"),
            "desc" => Some("false"),
            "min" => Some("0.0"),
            "max" => Some("1.0"),
            "mean" => Some("0.0"),
            "sd" => Some("1.0"),
            "replace" => Some("false"),
            "seed" => Some("42"),
            _ => None,
        };
        let mut parts: Vec<String> = Vec::new();
        for (i, p) in self.params.iter().enumerate() {
            match defaults(p) {
                Some(d) if i >= self.required => parts.push(format!("{p} = {d}")),
                _ => parts.push(p.to_string()),
            }
        }
        if self.variadic {
            parts.push("...".to_string());
        }
        for o in self.options {
            parts.push(format!("{o} = {}", defaults(o).unwrap_or("?")));
        }
        format!("{}({})", self.name, parts.join(", "))
    }
}

const fn one(name: &'static str) -> BuiltinSig {
    BuiltinSig {
        name,
        params: &["x"],
        required: 1,
        variadic: false,
        options: &[],
    }
}

const fn summary(name: &'static str) -> BuiltinSig {
    BuiltinSig {
        name,
        params: &["x", "na_rm"],
        required: 1,
        variadic: false,
        options: &[],
    }
}

/// Every Stage 1 built-in function.
pub static BUILTINS: &[BuiltinSig] = &[
    BuiltinSig {
        name: "print",
        params: &[],
        required: 0,
        variadic: true,
        options: &[],
    },
    one("typeof"),
    one("length"),
    one("abs"),
    one("sqrt"),
    one("exp"),
    one("ln"),
    one("log10"),
    one("sin"),
    one("cos"),
    one("tan"),
    one("floor"),
    one("ceil"),
    BuiltinSig {
        name: "round",
        params: &["x", "digits"],
        required: 1,
        variadic: false,
        options: &[],
    },
    summary("sum"),
    summary("mean"),
    summary("var"),
    summary("sd"),
    summary("median"),
    summary("range"),
    BuiltinSig {
        name: "min",
        params: &[],
        required: 0,
        variadic: true,
        options: &["na_rm"],
    },
    BuiltinSig {
        name: "max",
        params: &[],
        required: 0,
        variadic: true,
        options: &["na_rm"],
    },
    BuiltinSig {
        name: "seq",
        params: &["from", "to", "by"],
        required: 2,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "push",
        params: &["v", "x"],
        required: 2,
        variadic: false,
        options: &[],
    },
    // Stage 2: Data frames, I/O and inspection.
    BuiltinSig {
        name: "data_frame",
        params: &[],
        required: 0,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "read_csv",
        params: &["path"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "write_csv",
        params: &["df", "path"],
        required: 2,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "nrow",
        params: &["df"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "ncol",
        params: &["df"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "names",
        params: &["df"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "head",
        params: &["df", "n"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "tail",
        params: &["df", "n"],
        required: 1,
        variadic: false,
        options: &[],
    },
    // Tidy verbs (checked and evaluated with column-scope rules).
    BuiltinSig {
        name: "filter",
        params: &["df", "cond"],
        required: 2,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "mutate",
        params: &["df"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "select",
        params: &["df"],
        required: 1,
        variadic: true,
        options: &[],
    },
    BuiltinSig {
        name: "arrange",
        params: &["df", "col", "desc"],
        required: 2,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "group_by",
        params: &["df"],
        required: 1,
        variadic: true,
        options: &[],
    },
    BuiltinSig {
        name: "summarise",
        params: &["df"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "summarize",
        params: &["df"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "inner_join",
        params: &["left", "right", "by"],
        required: 3,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "left_join",
        params: &["left", "right", "by"],
        required: 3,
        variadic: false,
        options: &[],
    },
    // Stage 2: Statistics and linear regression.
    BuiltinSig {
        name: "quantile",
        params: &["x", "probs", "na_rm"],
        required: 2,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "cov",
        params: &["x", "y", "na_rm"],
        required: 2,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "cor",
        params: &["x", "y", "na_rm"],
        required: 2,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "lm",
        params: &["formula", "data"],
        required: 2,
        variadic: false,
        options: &[],
    },
    // Stage 2: Seeded random sampling.
    BuiltinSig {
        name: "runif",
        params: &["n", "min", "max", "seed"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "rnorm",
        params: &["n", "mean", "sd", "seed"],
        required: 1,
        variadic: false,
        options: &[],
    },
    BuiltinSig {
        name: "sample",
        params: &["x", "n", "replace", "seed"],
        required: 2,
        variadic: false,
        options: &[],
    },
];

/// Predeclared constants (section 8.1).
pub const CONSTANTS: &[(&str, f64)] = &[("pi", std::f64::consts::PI), ("e", std::f64::consts::E)];

/// Looks up a built-in function by name.
pub fn lookup(name: &str) -> Option<&'static BuiltinSig> {
    BUILTINS.iter().find(|b| b.name == name)
}

/// Where the value for a parameter comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgSource {
    /// The n-th positional argument.
    Positional(usize),
    /// The n-th named argument.
    Named(usize),
}

/// The result of matching arguments to parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgBinding {
    /// One entry per parameter (positional parameters, then options).
    pub slots: Vec<Option<ArgSource>>,
    /// Indices of extra positional arguments for variadic functions.
    pub extra: Vec<usize>,
}

/// Why arguments could not be matched to parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgError {
    TooMany { max: usize, given: usize },
    Missing { name: String },
    Unknown { name: String, index: usize },
    Duplicate { name: String, index: usize },
}

/// Matches call arguments to parameters.
///
/// `n_positional` positional arguments fill `params` in order (extra ones go
/// to `extra` for variadic functions); each named argument fills the
/// parameter or option of that name.
pub fn bind_args(
    params: &[&str],
    required: usize,
    variadic: bool,
    options: &[&str],
    n_positional: usize,
    named: &[&str],
) -> Result<ArgBinding, ArgError> {
    let mut slots = vec![None; params.len() + options.len()];
    let mut extra = Vec::new();
    if n_positional > params.len() {
        if variadic {
            extra.extend(params.len()..n_positional);
        } else {
            return Err(ArgError::TooMany {
                max: params.len(),
                given: n_positional,
            });
        }
    }
    for (i, slot) in slots
        .iter_mut()
        .enumerate()
        .take(n_positional.min(params.len()))
    {
        *slot = Some(ArgSource::Positional(i));
    }
    for (j, name) in named.iter().enumerate() {
        let Some(idx) = params.iter().chain(options).position(|p| p == name) else {
            return Err(ArgError::Unknown {
                name: name.to_string(),
                index: j,
            });
        };
        if slots[idx].is_some() {
            return Err(ArgError::Duplicate {
                name: name.to_string(),
                index: j,
            });
        }
        slots[idx] = Some(ArgSource::Named(j));
    }
    for (i, p) in params.iter().enumerate().take(required) {
        if slots[i].is_none() {
            return Err(ArgError::Missing {
                name: p.to_string(),
            });
        }
    }
    Ok(ArgBinding { slots, extra })
}

/// A plain-language description of an argument error, for use in
/// diagnostics. Returns the message and the error code.
pub fn describe_arg_error(function: &str, err: &ArgError) -> (&'static str, String) {
    match err {
        ArgError::TooMany { max, given } => (
            "E0305",
            format!(
                "`{function}` takes {max} argument{} but {given} were given",
                if *max == 1 { "" } else { "s" }
            ),
        ),
        ArgError::Missing { name } => (
            "E0305",
            format!("missing argument `{name}` in call to `{function}`"),
        ),
        ArgError::Unknown { name, .. } => (
            "E0307",
            format!("`{function}` has no parameter named `{name}`"),
        ),
        ArgError::Duplicate { name, .. } => (
            "E0307",
            format!("parameter `{name}` of `{function}` is given more than once"),
        ),
    }
}
