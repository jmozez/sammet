//! Pure-Rust columnar data frames, grouped data frames, records and CSV I/O.
//!
//! Each column stores a `Vec<Value>` of equal length, with missing values
//! represented natively as `Value::Na`. Keeping this module separate and
//! self-contained allows a Polars/Parquet backend to be added later without
//! changing the rest of the VM.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::{Hash, Hasher};

use sammet_check::Ty;

use crate::ops::{type_err, RtErr};
use crate::value::{coerce, format_float, Value};

const MAX_DISPLAY_ROWS: usize = 20;

/// An ordered collection of named fields (used for `lm` results and similar
/// structured values).
#[derive(Clone, Debug)]
pub struct RecordValue {
    pub fields: Vec<(String, Value)>,
}

impl RecordValue {
    pub fn new(fields: Vec<(String, Value)>) -> Self {
        RecordValue { fields }
    }

    pub fn get(&self, name: &str) -> Option<&Value> {
        self.fields.iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }

    pub fn field_names(&self) -> Vec<&str> {
        self.fields.iter().map(|(k, _)| k.as_str()).collect()
    }

    pub fn format_display(&self) -> String {
        if self.fields.is_empty() {
            return "Record {}".to_string();
        }
        let max_key = self
            .fields
            .iter()
            .map(|(k, _)| k.chars().count())
            .max()
            .unwrap_or(0);
        let mut out = String::from("Record {\n");
        for (k, v) in &self.fields {
            let pad = " ".repeat(max_key.saturating_sub(k.chars().count()));
            let rendered = match v {
                Value::Record(inner) => {
                    let s = inner.format_display();
                    s.replace('\n', "\n  ")
                }
                Value::DataFrame(df) => {
                    format!("<DataFrame: {} x {}>", df.nrows, df.columns.len())
                }
                Value::GroupedDataFrame(gdf) => {
                    format!(
                        "<GroupedDataFrame: {} x {} [groups: {}]>",
                        gdf.df.nrows,
                        gdf.df.columns.len(),
                        gdf.groups.join(", ")
                    )
                }
                other => other.repr(),
            };
            out.push_str(&format!("  {k}{pad}: {rendered}\n"));
        }
        out.push('}');
        out
    }

    pub fn format_repr(&self) -> String {
        let parts: Vec<String> = self
            .fields
            .iter()
            .map(|(k, v)| format!("{k}: {}", v.repr()))
            .collect();
        format!("Record {{ {} }}", parts.join(", "))
    }
}

/// A columnar table where every column has the same length (`nrows`).
#[derive(Clone, Debug)]
pub struct DataFrame {
    pub columns: Vec<(String, Vec<Value>)>,
    pub nrows: usize,
}

/// A data frame paired with the names of its grouping columns.
#[derive(Clone, Debug)]
pub struct GroupedDataFrame {
    pub df: DataFrame,
    pub groups: Vec<String>,
}

/// Canonical hashable representation of a scalar `Value` for grouping and
/// joins. `-0.0` is normalised to `0.0` so equal floats hash identically.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum KeyVal {
    Int(i64),
    /// Bits of a normalised `f64` (NaN values canonicalised).
    Float(u64),
    Bool(bool),
    Str(String),
    Na,
    Unit,
}

impl KeyVal {
    fn from_value(v: &Value) -> Result<Self, RtErr> {
        match v {
            Value::Int(i) => Ok(KeyVal::Int(*i)),
            Value::Float(f) => {
                let norm = if f.is_nan() {
                    f64::NAN.to_bits()
                } else if *f == 0.0 {
                    0.0_f64.to_bits()
                } else {
                    f.to_bits()
                };
                Ok(KeyVal::Float(norm))
            }
            Value::Bool(b) => Ok(KeyVal::Bool(*b)),
            Value::Str(s) => Ok(KeyVal::Str(s.to_string())),
            Value::Na => Ok(KeyVal::Na),
            Value::Unit => Ok(KeyVal::Unit),
            other => Err(type_err(format!(
                "cannot group or join on a column containing `{}`",
                other.ty()
            ))),
        }
    }
}

/// Determines the unified element type of a column from its non-`na` values.
pub fn infer_col_type(values: &[Value]) -> Ty {
    let mut ty = Ty::Na;
    for v in values {
        let vt = v.ty();
        if vt == Ty::Na {
            continue;
        }
        if let Some(u) = Ty::unify(&ty, &vt) {
            ty = u;
        } else {
            return Ty::Unknown;
        }
    }
    ty
}

/// Coerces every element of a column to its unified element type when
/// possible (for instance promoting `Int` to `Float` if mixed).
fn normalise_column(values: Vec<Value>) -> Vec<Value> {
    let elem = infer_col_type(&values);
    if matches!(elem, Ty::Na | Ty::Unknown) {
        return values;
    }
    values
        .into_iter()
        .map(|v| coerce(v, &elem).unwrap_or(Value::Na))
        .collect()
}

/// Compares two scalar values for `arrange`, placing `na` last regardless of
/// sort direction.
fn cmp_values(a: &Value, b: &Value, desc: bool) -> Ordering {
    let ord = match (a, b) {
        (Value::Na, Value::Na) => return Ordering::Equal,
        (Value::Na, _) => return Ordering::Greater,
        (_, Value::Na) => return Ordering::Less,
        (Value::Int(x), Value::Int(y)) => x.cmp(y),
        (Value::Float(x), Value::Float(y)) => x.total_cmp(y),
        (Value::Int(x), Value::Float(y)) => (*x as f64).total_cmp(y),
        (Value::Float(x), Value::Int(y)) => x.total_cmp(&(*y as f64)),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Str(x), Value::Str(y)) => x.as_ref().cmp(y.as_ref()),
        _ => a.display().cmp(&b.display()),
    };
    if desc {
        ord.reverse()
    } else {
        ord
    }
}

/// Wrapper for comparing join/group keys with `Hash` preserving `Int`/`Float`
/// numeric equality when both are exact.
#[derive(Clone, Debug)]
struct RowKey(Vec<KeyVal>);

impl PartialEq for RowKey {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for RowKey {}

impl Hash for RowKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

/// A single group entry: its key values and its row indices in order.
pub type GroupEntry = (Vec<Value>, Vec<usize>);

impl DataFrame {
    /// Builds a data frame from named columns, checking for duplicate names
    /// and equal column lengths.
    pub fn new(columns: Vec<(String, Vec<Value>)>) -> Result<Self, RtErr> {
        let mut seen = HashSet::new();
        let mut expected: Option<(String, usize)> = None;
        let mut normalised = Vec::with_capacity(columns.len());
        for (name, vals) in columns {
            if !seen.insert(name.clone()) {
                return Err(RtErr::new(
                    "E0407",
                    format!("duplicate column name `{name}` in data frame"),
                )
                .label("duplicate column"));
            }
            match &expected {
                None => expected = Some((name.clone(), vals.len())),
                Some((first, len)) if vals.len() != *len => {
                    return Err(RtErr::new(
                        "E0404",
                        format!(
                            "data frame column length mismatch: `{first}` has {len} rows, `{name}` has {}",
                            vals.len()
                        ),
                    )
                    .label("column lengths must be equal")
                    .help("ensure every column vector has the same length"));
                }
                _ => {}
            }
            normalised.push((name, normalise_column(vals)));
        }
        let nrows = expected.map_or(0, |(_, len)| len);
        Ok(DataFrame {
            columns: normalised,
            nrows,
        })
    }

    pub fn ncols(&self) -> usize {
        self.columns.len()
    }

    pub fn col_index(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|(n, _)| n == name)
    }

    pub fn col_values(&self, name: &str) -> Option<&Vec<Value>> {
        self.columns.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    pub fn col_as_vec_value(&self, name: &str) -> Option<Value> {
        let vals = self.col_values(name)?;
        let elem = infer_col_type(vals);
        Some(Value::vector(elem, vals.clone()))
    }

    pub fn names(&self) -> Vec<String> {
        self.columns.iter().map(|(n, _)| n.clone()).collect()
    }

    pub fn missing_col_err(&self, name: &str) -> RtErr {
        let available = self.names().join(", ");
        let mut err = RtErr::new("E0407", format!("column `{name}` not found in data frame"))
            .label("unknown column");
        if !available.is_empty() {
            err = err.help(format!("available columns are: {available}"));
        }
        err
    }

    /// Returns a new data frame containing the first `n` rows.
    pub fn head(&self, n: usize) -> DataFrame {
        let take = n.min(self.nrows);
        let columns = self
            .columns
            .iter()
            .map(|(name, vals)| (name.clone(), vals[..take].to_vec()))
            .collect();
        DataFrame {
            columns,
            nrows: take,
        }
    }

    /// Returns a new data frame containing the last `n` rows.
    pub fn tail(&self, n: usize) -> DataFrame {
        let take = n.min(self.nrows);
        let start = self.nrows - take;
        let columns = self
            .columns
            .iter()
            .map(|(name, vals)| (name.clone(), vals[start..].to_vec()))
            .collect();
        DataFrame {
            columns,
            nrows: take,
        }
    }

    /// Keeps rows at the given indices, in order.
    pub fn take_rows(&self, indices: &[usize]) -> DataFrame {
        let columns = self
            .columns
            .iter()
            .map(|(name, vals)| {
                let kept: Vec<Value> = indices.iter().map(|&i| vals[i].clone()).collect();
                (name.clone(), kept)
            })
            .collect();
        DataFrame {
            columns,
            nrows: indices.len(),
        }
    }

    /// Selects the named columns in the requested order.
    pub fn select(&self, names: &[String]) -> Result<DataFrame, RtErr> {
        let mut columns = Vec::with_capacity(names.len());
        let mut seen = HashSet::new();
        for name in names {
            let Some(vals) = self.col_values(name) else {
                return Err(self.missing_col_err(name));
            };
            if !seen.insert(name.clone()) {
                return Err(RtErr::new(
                    "E0407",
                    format!("column `{name}` is selected more than once"),
                )
                .label("duplicate column"));
            }
            columns.push((name.clone(), vals.clone()));
        }
        Ok(DataFrame {
            columns,
            nrows: self.nrows,
        })
    }

    /// Sorts rows by `col`, ascending or descending, with `na` always last.
    pub fn arrange(&self, col: &str, desc: bool) -> Result<DataFrame, RtErr> {
        let Some(vals) = self.col_values(col) else {
            return Err(self.missing_col_err(col));
        };
        let mut order: Vec<usize> = (0..self.nrows).collect();
        order.sort_by(|&i, &j| cmp_values(&vals[i], &vals[j], desc));
        Ok(self.take_rows(&order))
    }

    /// Returns a `GroupedDataFrame` after validating all grouping columns exist.
    pub fn group_by(&self, groups: Vec<String>) -> Result<GroupedDataFrame, RtErr> {
        let mut unique = Vec::new();
        let mut seen = HashSet::new();
        for g in groups {
            if self.col_index(&g).is_none() {
                return Err(self.missing_col_err(&g));
            }
            if seen.insert(g.clone()) {
                unique.push(g);
            }
        }
        Ok(GroupedDataFrame {
            df: self.clone(),
            groups: unique,
        })
    }

    /// Partitions row indices by `group_cols`, preserving order of first
    /// appearance.
    pub fn group_indices(&self, group_cols: &[String]) -> Result<Vec<GroupEntry>, RtErr> {
        let col_refs: Vec<&Vec<Value>> = group_cols
            .iter()
            .map(|c| self.col_values(c).ok_or_else(|| self.missing_col_err(c)))
            .collect::<Result<_, _>>()?;
        let mut map: HashMap<RowKey, usize> = HashMap::new();
        let mut groups: Vec<(Vec<Value>, Vec<usize>)> = Vec::new();
        for row in 0..self.nrows {
            let vals: Vec<Value> = col_refs.iter().map(|c| c[row].clone()).collect();
            let kvals: Vec<KeyVal> = vals
                .iter()
                .map(KeyVal::from_value)
                .collect::<Result<_, _>>()?;
            let key = RowKey(kvals);
            if let Some(&idx) = map.get(&key) {
                groups[idx].1.push(row);
            } else {
                let idx = groups.len();
                map.insert(key, idx);
                groups.push((vals, vec![row]));
            }
        }
        Ok(groups)
    }

    /// Inner join on column `by`. Duplicate non-key column names receive
    /// `_x` and `_y` suffixes.
    pub fn inner_join(&self, right: &DataFrame, by: &str) -> Result<DataFrame, RtErr> {
        self.join(right, by, false)
    }

    /// Left join on column `by`. Unmatched right-hand cells become `na`.
    /// Duplicate non-key column names receive `_x` and `_y` suffixes.
    pub fn left_join(&self, right: &DataFrame, by: &str) -> Result<DataFrame, RtErr> {
        self.join(right, by, true)
    }

    fn join(&self, right: &DataFrame, by: &str, keep_left: bool) -> Result<DataFrame, RtErr> {
        let Some(left_key_col) = self.col_values(by) else {
            return Err(self.missing_col_err(by));
        };
        let Some(right_key_col) = right.col_values(by) else {
            return Err(right.missing_col_err(by));
        };

        let mut right_index: HashMap<KeyVal, Vec<usize>> = HashMap::new();
        for (r_idx, val) in right_key_col.iter().enumerate() {
            let kv = KeyVal::from_value(val)?;
            right_index.entry(kv).or_default().push(r_idx);
        }

        let left_names: HashSet<&str> = self.columns.iter().map(|(n, _)| n.as_str()).collect();
        let right_names: HashSet<&str> = right.columns.iter().map(|(n, _)| n.as_str()).collect();

        let mut out_cols: Vec<(String, Vec<Value>)> = Vec::new();
        for (name, _) in &self.columns {
            let out_name = if name != by && right_names.contains(name.as_str()) {
                format!("{name}_x")
            } else {
                name.clone()
            };
            out_cols.push((out_name, Vec::new()));
        }
        let mut right_col_indices: Vec<usize> = Vec::new();
        for (r_ci, (name, _)) in right.columns.iter().enumerate() {
            if name == by {
                continue;
            }
            let out_name = if left_names.contains(name.as_str()) {
                format!("{name}_y")
            } else {
                name.clone()
            };
            out_cols.push((out_name, Vec::new()));
            right_col_indices.push(r_ci);
        }

        let left_ncols = self.columns.len();
        let mut out_nrows = 0usize;
        for l_idx in 0..self.nrows {
            let kv = KeyVal::from_value(&left_key_col[l_idx])?;
            let matches = right_index.get(&kv);
            match matches {
                Some(r_rows) => {
                    for &r_idx in r_rows {
                        for (c, (_, src)) in self.columns.iter().enumerate() {
                            out_cols[c].1.push(src[l_idx].clone());
                        }
                        for (offset, &r_ci) in right_col_indices.iter().enumerate() {
                            out_cols[left_ncols + offset]
                                .1
                                .push(right.columns[r_ci].1[r_idx].clone());
                        }
                        out_nrows += 1;
                    }
                }
                None if keep_left => {
                    for (c, (_, src)) in self.columns.iter().enumerate() {
                        out_cols[c].1.push(src[l_idx].clone());
                    }
                    for offset in 0..right_col_indices.len() {
                        out_cols[left_ncols + offset].1.push(Value::Na);
                    }
                    out_nrows += 1;
                }
                None => {}
            }
        }

        for (_, vals) in &mut out_cols {
            let moved = std::mem::take(vals);
            *vals = normalise_column(moved);
        }

        Ok(DataFrame {
            columns: out_cols,
            nrows: out_nrows,
        })
    }

    /// Reads an RFC 4180 CSV file with a header row. Empty cells, `na` and
    /// `NA` are parsed as `Value::Na`. Column types are inferred as `Int`,
    /// `Float`, `Bool` or `String`.
    pub fn read_csv(path: &str) -> Result<DataFrame, RtErr> {
        let file = File::open(path).map_err(|e| {
            RtErr::new("E0407", format!("cannot open CSV file `{path}`: {e}"))
                .label("failed to read file")
        })?;
        let mut rdr = csv::ReaderBuilder::new()
            .has_headers(true)
            .from_reader(file);
        let headers: Vec<String> = rdr
            .headers()
            .map_err(|e| {
                RtErr::new("E0407", format!("malformed CSV header in `{path}`: {e}"))
                    .label("invalid CSV")
            })?
            .iter()
            .map(|s| s.to_string())
            .collect();

        let ncols = headers.len();
        let mut raw_cols: Vec<Vec<String>> = vec![Vec::new(); ncols];
        for (row_idx, rec) in rdr.records().enumerate() {
            let record = rec.map_err(|e| {
                RtErr::new(
                    "E0407",
                    format!("malformed CSV row {} in `{path}`: {e}", row_idx + 2),
                )
                .label("invalid CSV")
            })?;
            if record.len() != ncols {
                return Err(RtErr::new(
                    "E0407",
                    format!(
                        "malformed CSV row {} in `{path}`: expected {ncols} columns, found {}",
                        row_idx + 2,
                        record.len()
                    ),
                )
                .label("wrong number of columns"));
            }
            for (c, field) in record.iter().enumerate() {
                raw_cols[c].push(field.to_string());
            }
        }

        let columns: Vec<(String, Vec<Value>)> = headers
            .into_iter()
            .zip(raw_cols)
            .map(|(name, cells)| (name, parse_csv_column(&cells)))
            .collect();
        DataFrame::new(columns)
    }

    /// Writes this data frame to an RFC 4180 CSV file with a header row.
    /// `Value::Na` is written as an empty cell so `read_csv` round-trips cleanly.
    pub fn write_csv(&self, path: &str) -> Result<(), RtErr> {
        let file = File::create(path).map_err(|e| {
            RtErr::new("E0407", format!("cannot create CSV file `{path}`: {e}"))
                .label("failed to write file")
        })?;
        let mut wtr = csv::WriterBuilder::new().from_writer(file);
        let headers: Vec<&str> = self.columns.iter().map(|(n, _)| n.as_str()).collect();
        wtr.write_record(&headers).map_err(|e| {
            RtErr::new("E0407", format!("cannot write CSV header to `{path}`: {e}"))
        })?;
        let mut row: Vec<String> = Vec::with_capacity(self.columns.len());
        for r in 0..self.nrows {
            row.clear();
            for (_, vals) in &self.columns {
                row.push(format_csv_cell(&vals[r]));
            }
            wtr.write_record(&row).map_err(|e| {
                RtErr::new("E0407", format!("cannot write CSV row to `{path}`: {e}"))
            })?;
        }
        wtr.flush()
            .map_err(|e| RtErr::new("E0407", format!("cannot flush CSV file `{path}`: {e}")))?;
        Ok(())
    }

    /// Formats the data frame as an aligned table, truncating neatly past 20 rows.
    pub fn format_table(&self, title: &str) -> String {
        let mut out = String::new();
        out.push_str(title);
        out.push('\n');
        if self.columns.is_empty() {
            return out.trim_end().to_string();
        }
        let show_rows = self.nrows.min(MAX_DISPLAY_ROWS);
        let ncols = self.columns.len();
        let headers: Vec<&str> = self.columns.iter().map(|(n, _)| n.as_str()).collect();
        let mut cells: Vec<Vec<String>> = Vec::with_capacity(show_rows);
        let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
        let mut is_num: Vec<bool> = vec![true; ncols];

        for (c, (_, col)) in self.columns.iter().enumerate() {
            let ty = infer_col_type(col);
            is_num[c] = matches!(ty, Ty::Int | Ty::Float);
        }

        for r in 0..show_rows {
            let mut row = Vec::with_capacity(ncols);
            for (c, (_, col)) in self.columns.iter().enumerate() {
                let s = format_table_cell(&col[r]);
                widths[c] = widths[c].max(s.chars().count());
                row.push(s);
            }
            cells.push(row);
        }

        // Header line.
        for (c, h) in headers.iter().enumerate() {
            if c > 0 {
                out.push_str("  ");
            }
            let pad = widths[c].saturating_sub(h.chars().count());
            if is_num[c] {
                out.push_str(&" ".repeat(pad));
                out.push_str(h);
            } else {
                out.push_str(h);
                out.push_str(&" ".repeat(pad));
            }
        }
        out.push('\n');

        // Separator line.
        for (c, &w) in widths.iter().enumerate() {
            if c > 0 {
                out.push_str("  ");
            }
            out.push_str(&"-".repeat(w));
        }

        // Data rows.
        for row in &cells {
            out.push('\n');
            for (c, s) in row.iter().enumerate() {
                if c > 0 {
                    out.push_str("  ");
                }
                let pad = widths[c].saturating_sub(s.chars().count());
                if is_num[c] {
                    out.push_str(&" ".repeat(pad));
                    out.push_str(s);
                } else {
                    out.push_str(s);
                    out.push_str(&" ".repeat(pad));
                }
            }
        }

        if self.nrows > MAX_DISPLAY_ROWS {
            out.push_str(&format!(
                "\n... ({} more rows)",
                self.nrows - MAX_DISPLAY_ROWS
            ));
        }
        out
    }

    pub fn display(&self) -> String {
        self.format_table(&format!(
            "# DataFrame: {} x {}",
            self.nrows,
            self.columns.len()
        ))
    }
}

impl GroupedDataFrame {
    pub fn display(&self) -> String {
        self.df.format_table(&format!(
            "# GroupedDataFrame: {} x {} [groups: {}]",
            self.df.nrows,
            self.df.columns.len(),
            self.groups.join(", ")
        ))
    }
}

fn is_csv_na(s: &str) -> bool {
    let t = s.trim();
    t.is_empty() || t == "na" || t == "NA"
}

fn parse_csv_column(cells: &[String]) -> Vec<Value> {
    let non_na: Vec<&str> = cells
        .iter()
        .map(|s| s.trim())
        .filter(|s| !is_csv_na(s))
        .collect();
    if non_na.is_empty() {
        return vec![Value::Na; cells.len()];
    }
    if non_na.iter().all(|s| s.parse::<i64>().is_ok()) {
        return cells
            .iter()
            .map(|s| {
                let t = s.trim();
                if is_csv_na(t) {
                    Value::Na
                } else {
                    Value::Int(t.parse::<i64>().expect("checked i64"))
                }
            })
            .collect();
    }
    if non_na.iter().all(|s| s.parse::<f64>().is_ok()) {
        return cells
            .iter()
            .map(|s| {
                let t = s.trim();
                if is_csv_na(t) {
                    Value::Na
                } else {
                    Value::Float(t.parse::<f64>().expect("checked f64"))
                }
            })
            .collect();
    }
    if non_na
        .iter()
        .all(|s| matches!(*s, "true" | "false" | "TRUE" | "FALSE"))
    {
        return cells
            .iter()
            .map(|s| {
                let t = s.trim();
                if is_csv_na(t) {
                    Value::Na
                } else {
                    Value::Bool(matches!(t, "true" | "TRUE"))
                }
            })
            .collect();
    }
    cells
        .iter()
        .map(|s| {
            if is_csv_na(s) {
                Value::Na
            } else {
                Value::str(s)
            }
        })
        .collect()
}

fn format_csv_cell(v: &Value) -> String {
    match v {
        Value::Na => String::new(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format_float(*f),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Str(s) => s.to_string(),
        Value::Unit => String::new(),
        other => other.display(),
    }
}

fn format_table_cell(v: &Value) -> String {
    match v {
        Value::Float(f) => format_float(*f),
        other => other.display(),
    }
}
