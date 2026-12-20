//! Ordinary least squares linear regression (`lm`) solved with Householder QR
//! decomposition in pure Rust.

use std::collections::BTreeSet;
use std::rc::Rc;

use sammet_check::Ty;
use sammet_syntax::ast::{BinaryOp, Expr, ExprKind};

use crate::builtins::neumaier_sum;
use crate::dataframe::{infer_col_type, DataFrame, RecordValue};
use crate::ops::{type_err, RtErr};
use crate::value::Value;

/// Extracts the response column name and additive predictor terms from a
/// formula AST (`y ~ x1 + x2 + ...`).
fn parse_formula(lhs: Option<&Expr>, rhs: &Expr) -> Result<(String, Vec<String>), RtErr> {
    let Some(lhs_expr) = lhs else {
        return Err(RtErr::new(
            "E0407",
            "`lm` needs a two-sided formula such as `y ~ x1 + x2`",
        )
        .label("missing response variable on left of `~`"));
    };
    let response = match &lhs_expr.kind {
        ExprKind::Ident(name) => name.clone(),
        _ => {
            return Err(RtErr::new(
                "E0407",
                "the left side of an `lm` formula must be a single column name",
            )
            .label("expected column name"));
        }
    };

    let mut terms = Vec::new();
    collect_rhs_terms(rhs, &mut terms)?;
    Ok((response, terms))
}

fn collect_rhs_terms(expr: &Expr, out: &mut Vec<String>) -> Result<(), RtErr> {
    match &expr.kind {
        ExprKind::Binary {
            op: BinaryOp::Add,
            lhs,
            rhs,
        } => {
            collect_rhs_terms(lhs, out)?;
            collect_rhs_terms(rhs, out)?;
            Ok(())
        }
        ExprKind::Ident(name) => {
            if !out.contains(name) {
                out.push(name.clone());
            }
            Ok(())
        }
        ExprKind::Int(1) => Ok(()),
        _ => Err(RtErr::new(
            "E0407",
            "unsupported term in `lm` formula; use additive column names such as `y ~ x1 + x2`",
        )
        .label("unsupported formula term")),
    }
}

/// Fits an ordinary least squares model using Householder QR decomposition and
/// returns a `Record` with coefficients, standard errors, t-values, R^2,
/// adjusted R^2, residual standard error, degrees of freedom, `n`, fitted
/// values and residuals.
pub fn fit_lm(lhs: Option<&Expr>, rhs: &Expr, df: &DataFrame) -> Result<Value, RtErr> {
    let (response_name, pred_names) = parse_formula(lhs, rhs)?;

    let response_col = df
        .col_values(&response_name)
        .ok_or_else(|| df.missing_col_err(&response_name))?;
    let resp_ty = infer_col_type(response_col);
    if !matches!(resp_ty, Ty::Int | Ty::Float) {
        return Err(type_err(format!(
            "response variable `{response_name}` in `lm` must be numeric, found `{resp_ty}`"
        )));
    }

    let pred_cols: Vec<(&str, &Vec<Value>, Ty)> = pred_names
        .iter()
        .map(|name| {
            let col = df
                .col_values(name)
                .ok_or_else(|| df.missing_col_err(name))?;
            let ty = infer_col_type(col);
            if !matches!(ty, Ty::Int | Ty::Float | Ty::Str | Ty::Bool) {
                return Err(type_err(format!(
                    "predictor `{name}` in `lm` has unsupported type `{ty}`"
                )));
            }
            Ok((name.as_str(), col, ty))
        })
        .collect::<Result<_, RtErr>>()?;

    // Keep complete rows (no `na` in response or any used predictor).
    let mut keep_rows = Vec::with_capacity(df.nrows);
    for r in 0..df.nrows {
        if response_col[r].is_na() {
            continue;
        }
        if pred_cols.iter().any(|(_, col, _)| col[r].is_na()) {
            continue;
        }
        keep_rows.push(r);
    }

    let n = keep_rows.len();
    let y: Vec<f64> = keep_rows
        .iter()
        .map(|&r| match &response_col[r] {
            Value::Int(i) => *i as f64,
            Value::Float(f) => *f,
            _ => unreachable!("validated numeric response"),
        })
        .collect();

    // Build column-major design matrix `X` (`n` rows by `p` columns).
    let mut term_names: Vec<String> = vec!["(Intercept)".to_string()];
    let mut x_cols: Vec<Vec<f64>> = vec![vec![1.0; n]];

    for (name, col, ty) in &pred_cols {
        match ty {
            Ty::Int | Ty::Float => {
                let vals: Vec<f64> = keep_rows
                    .iter()
                    .map(|&r| match &col[r] {
                        Value::Int(i) => *i as f64,
                        Value::Float(f) => *f,
                        _ => unreachable!("validated numeric predictor"),
                    })
                    .collect();
                term_names.push((*name).to_string());
                x_cols.push(vals);
            }
            Ty::Bool => {
                let vals: Vec<f64> = keep_rows
                    .iter()
                    .map(|&r| match &col[r] {
                        Value::Bool(true) => 1.0,
                        Value::Bool(false) => 0.0,
                        _ => unreachable!("validated bool predictor"),
                    })
                    .collect();
                term_names.push((*name).to_string());
                x_cols.push(vals);
            }
            Ty::Str => {
                let mut levels: BTreeSet<String> = BTreeSet::new();
                for &r in &keep_rows {
                    if let Value::Str(s) = &col[r] {
                        levels.insert(s.to_string());
                    }
                }
                let sorted: Vec<String> = levels.into_iter().collect();
                // Alphabetically first level is the reference level.
                for level in sorted.iter().skip(1) {
                    let vals: Vec<f64> = keep_rows
                        .iter()
                        .map(|&r| match &col[r] {
                            Value::Str(s) if s.as_ref() == level.as_str() => 1.0,
                            _ => 0.0,
                        })
                        .collect();
                    term_names.push(format!("{name}_{level}"));
                    x_cols.push(vals);
                }
            }
            _ => unreachable!("validated predictor type"),
        }
    }

    let p = x_cols.len();
    if n <= p {
        return Err(RtErr::new(
            "E0407",
            format!("`lm` needs more observations ({n}) than parameters ({p})"),
        )
        .label("insufficient observations")
        .help("remove missing values or predictors, or provide more rows"));
    }

    // Householder QR decomposition on a working copy of `X` and `y`.
    let mut r_cols = x_cols.clone();
    let mut qtb = y.clone();

    for k in 0..p {
        let len = n - k;
        let mut norm_sq = 0.0;
        for i in 0..len {
            let v = r_cols[k][k + i];
            norm_sq += v * v;
        }
        let norm = norm_sq.sqrt();
        if norm == 0.0 {
            return Err(rank_deficient_err());
        }
        let x0 = r_cols[k][k];
        let sign = if x0 >= 0.0 { 1.0 } else { -1.0 };
        let alpha = -sign * norm;
        let mut v = vec![0.0; len];
        v[0] = x0 - alpha;
        v[1..len].copy_from_slice(&r_cols[k][(k + 1)..(k + len)]);
        let v_norm_sq: f64 = v.iter().map(|t| t * t).sum();
        if v_norm_sq == 0.0 {
            continue;
        }
        let beta_h = 2.0 / v_norm_sq;

        // Apply reflector to column k (known exact result).
        r_cols[k][k] = alpha;
        for i in 1..len {
            r_cols[k][k + i] = 0.0;
        }

        // Apply reflector to trailing columns k+1..p.
        for col in r_cols.iter_mut().take(p).skip(k + 1) {
            let mut dot = 0.0;
            for i in 0..len {
                dot += v[i] * col[k + i];
            }
            let scale = beta_h * dot;
            for i in 0..len {
                col[k + i] -= scale * v[i];
            }
        }

        // Apply reflector to right-hand side `qtb`.
        let mut dot_y = 0.0;
        for i in 0..len {
            dot_y += v[i] * qtb[k + i];
        }
        let scale_y = beta_h * dot_y;
        for i in 0..len {
            qtb[k + i] -= scale_y * v[i];
        }
    }

    // Check numerical rank of upper-triangular R.
    let max_diag = (0..p).map(|j| r_cols[j][j].abs()).fold(0.0_f64, f64::max);
    let tol = max_diag * (n.max(p) as f64) * 1e-12;
    if max_diag == 0.0 || (0..p).any(|j| !r_cols[j][j].is_finite() || r_cols[j][j].abs() <= tol) {
        return Err(rank_deficient_err());
    }

    // Back-substitute `R * beta = qtb[0..p]`.
    let mut beta = vec![0.0; p];
    for i in (0..p).rev() {
        let mut s = qtb[i];
        for j in (i + 1)..p {
            s -= r_cols[j][i] * beta[j];
        }
        beta[i] = s / r_cols[i][i];
    }

    // Compute fitted values, residuals, RSS, TSS, R^2 and residual SE.
    let mut fitted = Vec::with_capacity(n);
    let mut residuals = Vec::with_capacity(n);
    for r in 0..n {
        let f = neumaier_sum((0..p).map(|j| x_cols[j][r] * beta[j]));
        fitted.push(f);
        residuals.push(y[r] - f);
    }

    let df_residual = n - p;
    let rss = neumaier_sum(residuals.iter().map(|e| e * e));
    let sigma = (rss / df_residual as f64).sqrt();
    let y_mean = neumaier_sum(y.iter().copied()) / n as f64;
    let tss = neumaier_sum(y.iter().map(|yi| (yi - y_mean) * (yi - y_mean)));
    let r_squared = if tss == 0.0 {
        if rss == 0.0 {
            1.0
        } else {
            0.0
        }
    } else {
        1.0 - rss / tss
    };
    let adj_r_squared = 1.0 - (1.0 - r_squared) * ((n - 1) as f64 / df_residual as f64);

    // Compute `R^{-1}` to get diagonal entries of `(X^T X)^{-1} = R^{-1} R^{-T}`.
    let mut r_inv_rows = vec![vec![0.0; p]; p];
    for col in 0..p {
        let mut x = vec![0.0; p];
        for i in (0..=col).rev() {
            let mut s = if i == col { 1.0 } else { 0.0 };
            for (j, r_col) in r_cols.iter().enumerate().take(col + 1).skip(i + 1) {
                s -= r_col[i] * x[j];
            }
            x[i] = s / r_cols[i][i];
        }
        for (row, &xi) in r_inv_rows.iter_mut().zip(x.iter()) {
            row[col] = xi;
        }
    }

    let mut std_errors = Vec::with_capacity(p);
    let mut t_values = Vec::with_capacity(p);
    for i in 0..p {
        let diag_xx_inv = neumaier_sum(r_inv_rows[i].iter().map(|v| v * v));
        let se = sigma * diag_xx_inv.sqrt();
        std_errors.push(se);
        t_values.push(if se == 0.0 { f64::NAN } else { beta[i] / se });
    }

    let coef_rec = RecordValue::new(
        term_names
            .iter()
            .zip(&beta)
            .map(|(k, &v)| (k.clone(), Value::Float(v)))
            .collect(),
    );
    let se_rec = RecordValue::new(
        term_names
            .iter()
            .zip(&std_errors)
            .map(|(k, &v)| (k.clone(), Value::Float(v)))
            .collect(),
    );
    let t_rec = RecordValue::new(
        term_names
            .iter()
            .zip(&t_values)
            .map(|(k, &v)| (k.clone(), Value::Float(v)))
            .collect(),
    );

    let fit_rec = RecordValue::new(vec![
        ("coefficients".to_string(), Value::Record(Rc::new(coef_rec))),
        ("std_errors".to_string(), Value::Record(Rc::new(se_rec))),
        ("t_values".to_string(), Value::Record(Rc::new(t_rec))),
        ("r_squared".to_string(), Value::Float(r_squared)),
        ("adj_r_squared".to_string(), Value::Float(adj_r_squared)),
        ("sigma".to_string(), Value::Float(sigma)),
        ("df_residual".to_string(), Value::Int(df_residual as i64)),
        ("n".to_string(), Value::Int(n as i64)),
        (
            "fitted".to_string(),
            Value::vector(Ty::Float, fitted.into_iter().map(Value::Float).collect()),
        ),
        (
            "residuals".to_string(),
            Value::vector(Ty::Float, residuals.into_iter().map(Value::Float).collect()),
        ),
    ]);
    Ok(Value::Record(Rc::new(fit_rec)))
}

fn rank_deficient_err() -> RtErr {
    RtErr::new(
        "E0407",
        "`lm` design matrix is rank-deficient (collinear or constant predictor)",
    )
    .label("singular design matrix")
    .help("remove redundant or constant predictor columns")
}
