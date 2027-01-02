// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The function library — ODF 1.4 Part 4 §6, one module per category, in the order
//! `doc/small-group.md` lists them.
//!
//! Functions receive their arguments unevaluated, because `IF` must leave the branch not taken
//! alone (§6.15.4): `IF([.A1]=0;0;1/[.A1])` cannot divide by zero. Conversions are [`Args`]'s:
//! [`Args::number`] is §6.3.5 and [`Args::numbers`] §6.3.7, and the asymmetry between them — a
//! referenced `"7"` is skipped, an argument `"7"` converts — is specified behaviour.
//!
//! All 110 of the Small Group are here, plus the functions moved in beyond it one decision at a
//! time ([`beyond_small_group`], measured in `beyond.rs`). Criteria match wildcards, never
//! regular expressions (`wildcard.rs`).

use super::eval::{Address, Area, Engine, Operand, Skip};
use super::parse::Expr;
use super::value::{FormulaError, Value};

mod catalog;
mod convert;
mod criterion;
mod datetime;
mod db;
mod dist;
mod fin;
mod info;
mod logical;
mod lookup;
mod math;
mod matrix;
mod stat;
mod text;

#[cfg(test)]
mod beyond;

/// Dispatch. §5.6: function names are case-insensitive.
pub fn call(engine: &mut Engine, name: &str, args: &[Expr], at: Address) -> Value {
    let name = name.to_uppercase();
    let mut args = Args {
        engine,
        exprs: args,
        at,
    };
    for category in [
        logical::call,
        math::call,
        info::call,
        stat::call,
        text::call,
        lookup::call,
        datetime::call,
        db::call,
        fin::call,
        convert::call,
        matrix::call,
    ] {
        if let Some(answer) = category(&name, &mut args) {
            return answer.unwrap_or_else(Value::Error);
        }
    }
    // §5.7: an evaluator that does not support a function computes "some Error value other
    // than #N/A", and an unrecognised name is exactly what #NAME? reports.
    Value::Error(FormulaError::Name)
}

/// The array a function that returns one answers (§6.5, `FREQUENCY`): an error is a one-element
/// array. `None` for every other function.
pub(super) fn call_array(
    engine: &mut Engine,
    name: &str,
    args: &[Expr],
    at: Address,
) -> Option<super::array::Matrix> {
    let name = matrix::ARRAYS
        .iter()
        .find(|known| name.eq_ignore_ascii_case(known))?;
    let mut args = Args {
        engine,
        exprs: args,
        at,
    };
    Some(
        matrix::array(name, &mut args)?
            .unwrap_or_else(|e| super::array::Matrix::single(Value::Error(e))),
    )
}

/// Every function name the evaluator answers to.
#[must_use]
pub fn implemented() -> Vec<&'static str> {
    NAMES.to_vec()
}

pub use catalog::{FuncInfo, catalog, category, parameters};
pub(crate) use catalog::{parameter_of, takes_one_value};

/// Every function a formula calls, outermost first, each named once and upper-cased — including
/// ones this build does not implement. `None` when the formula will not parse.
#[must_use]
pub fn used(formula: &str) -> Option<Vec<String>> {
    let mut names = Vec::new();
    collect(&super::parse::parse(formula).ok()?, &mut names);
    Some(names)
}

fn collect(expr: &Expr, names: &mut Vec<String>) {
    match expr {
        Expr::Call { name, args } => {
            let name = name.to_uppercase();
            if !names.contains(&name) {
                names.push(name);
            }
            for arg in args {
                collect(arg, names);
            }
        }
        Expr::Prefix(_, inner) | Expr::Postfix(_, inner) | Expr::Paren(inner) => {
            collect(inner, names);
        }
        Expr::Binary(_, left, right) => {
            collect(left, names);
            collect(right, names);
        }
        _ => {}
    }
}

/// How many functions §2.3.2 E) enumerates — the conformance claim's denominator, checked against
/// `doc/small-group.md`.
pub const SMALL_GROUP: usize = 110;

/// The functions implemented beyond the Small Group (`doc/small-group.md`'s second half), reported
/// apart from [`implemented`] so a coverage claim never reads as more than 110 of 110.
#[must_use]
pub fn beyond_small_group() -> &'static [&'static str] {
    BEYOND
}

/// Held to `doc/small-group.md`'s second half by the same test as the first.
const BEYOND: &[&str] = &[
    "ADDRESS",
    "ARABIC",
    "AREAS",
    "AVEDEV",
    "AVERAGEA",
    "AVERAGEIFS",
    "BASE",
    "BIN2DEC",
    "BIN2HEX",
    "BIN2OCT",
    "CEILING",
    "CHAR",
    "CLEAN",
    "CODE",
    "COLUMN",
    "COM.MICROSOFT.AGGREGATE",
    "COM.MICROSOFT.CEILING",
    "COM.MICROSOFT.CEILING.MATH",
    "COM.MICROSOFT.CEILING.PRECISE",
    "COM.MICROSOFT.CONCAT",
    "COM.MICROSOFT.FLOOR",
    "COM.MICROSOFT.FLOOR.MATH",
    "COM.MICROSOFT.FLOOR.PRECISE",
    "COM.MICROSOFT.FORECAST.LINEAR",
    "COM.MICROSOFT.GAMMA.DIST",
    "COM.MICROSOFT.IFS",
    "COM.MICROSOFT.ISO.CEILING",
    "COM.MICROSOFT.MAXIFS",
    "COM.MICROSOFT.MINIFS",
    "COM.MICROSOFT.MODE.SNGL",
    "COM.MICROSOFT.NETWORKDAYS.INTL",
    "COM.MICROSOFT.NORM.DIST",
    "COM.MICROSOFT.NORM.INV",
    "COM.MICROSOFT.NORM.S.DIST",
    "COM.MICROSOFT.NORM.S.INV",
    "COM.MICROSOFT.PERCENTILE.EXC",
    "COM.MICROSOFT.PERCENTILE.INC",
    "COM.MICROSOFT.PERCENTRANK.EXC",
    "COM.MICROSOFT.PERCENTRANK.INC",
    "COM.MICROSOFT.QUARTILE.EXC",
    "COM.MICROSOFT.QUARTILE.INC",
    "COM.MICROSOFT.RANK.AVG",
    "COM.MICROSOFT.RANK.EQ",
    "COM.MICROSOFT.STDEV.P",
    "COM.MICROSOFT.STDEV.S",
    "COM.MICROSOFT.SWITCH",
    "COM.MICROSOFT.TEXTJOIN",
    "COM.MICROSOFT.VAR.P",
    "COM.MICROSOFT.VAR.S",
    "COM.MICROSOFT.WORKDAY.INTL",
    "COM.MICROSOFT.XLOOKUP",
    "COM.MICROSOFT.XMATCH",
    "COMBIN",
    "CONCATENATE",
    "CORREL",
    "COUNTIFS",
    "DATEDIF",
    "DAYS",
    "DAYS360",
    "DB",
    "DEC2BIN",
    "DEC2HEX",
    "DEC2OCT",
    "DECIMAL",
    "DEVSQ",
    "EDATE",
    "EOMONTH",
    "ERROR.TYPE",
    "FIXED",
    "FLOOR",
    "FORECAST",
    "FORMULA",
    "FREQUENCY",
    "GEOMEAN",
    "HARMEAN",
    "HEX2BIN",
    "HEX2DEC",
    "HEX2OCT",
    "HYPERLINK",
    "IFERROR",
    "IFNA",
    "INDIRECT",
    "INTERCEPT",
    "IPMT",
    "ISEVEN",
    "ISFORMULA",
    "ISODD",
    "ISOWEEKNUM",
    "ISREF",
    "LARGE",
    "LEGACY.NORMSDIST",
    "LEGACY.NORMSINV",
    "LOOKUP",
    "MAXA",
    "MDETERM",
    "MEDIAN",
    "MINA",
    "MINVERSE",
    "MMULT",
    "MODE",
    "MROUND",
    "MUNIT",
    "NETWORKDAYS",
    "NORMDIST",
    "NORMINV",
    "NUMBERVALUE",
    "OCT2BIN",
    "OCT2DEC",
    "OCT2HEX",
    "OFFSET",
    "PEARSON",
    "PERCENTILE",
    "PERCENTRANK",
    "PERMUT",
    "PPMT",
    "QUARTILE",
    "QUOTIENT",
    "RAND",
    "RANDBETWEEN",
    "RANK",
    "ROMAN",
    "ROUNDDOWN",
    "ROUNDUP",
    "ROW",
    "RSQ",
    "SEARCH",
    "SHEET",
    "SHEETS",
    "SIGN",
    "SLOPE",
    "SMALL",
    "STANDARDIZE",
    "SUBTOTAL",
    "SUMIFS",
    "SUMPRODUCT",
    "SUMSQ",
    "TEXT",
    "TRANSPOSE",
    "UNICHAR",
    "UNICODE",
    "WEEKNUM",
    "WORKDAY",
    "XIRR",
    "XNPV",
    "YEARFRAC",
];

const NAMES: &[&str] = &[
    // logical (§6.15)
    "AND",
    "FALSE",
    "IF",
    "IFERROR",
    "IFNA",
    "COM.MICROSOFT.IFS",
    "COM.MICROSOFT.SWITCH",
    "NOT",
    "OR",
    "TRUE",
    // mathematical (§6.16) and rounding (§6.17)
    "ABS",
    "ACOS",
    "ASIN",
    "ATAN",
    "ATAN2",
    "COS",
    "DEGREES",
    "EVEN",
    "EXP",
    "FACT",
    "INT",
    "LN",
    "LOG",
    "LOG10",
    "MOD",
    "ODD",
    "PI",
    "POWER",
    "PRODUCT",
    "RADIANS",
    "ROUND",
    "SIN",
    "SQRT",
    "SUM",
    "SUMIF",
    "SUMIFS",
    "SUBTOTAL",
    "COM.MICROSOFT.AGGREGATE",
    "SUMPRODUCT",
    "SUMSQ",
    "COMBIN",
    "TAN",
    "TRUNC",
    "QUOTIENT",
    "SIGN",
    "ROUNDUP",
    "ROUNDDOWN",
    "MROUND",
    "CEILING",
    "FLOOR",
    "COM.MICROSOFT.CEILING",
    "COM.MICROSOFT.FLOOR",
    "COM.MICROSOFT.CEILING.PRECISE",
    "COM.MICROSOFT.ISO.CEILING",
    "COM.MICROSOFT.FLOOR.PRECISE",
    "COM.MICROSOFT.CEILING.MATH",
    "COM.MICROSOFT.FLOOR.MATH",
    "RAND",
    "RANDBETWEEN",
    // information (§6.13)
    "AREAS",
    "COLUMN",
    "COLUMNS",
    "COUNT",
    "COUNTA",
    "COUNTBLANK",
    "COUNTIF",
    "COUNTIFS",
    "ISBLANK",
    "ISERR",
    "ISERROR",
    "ISLOGICAL",
    "ISNA",
    "ISEVEN",
    "ISODD",
    "ISREF",
    "ISFORMULA",
    "FORMULA",
    "ERROR.TYPE",
    "ISNONTEXT",
    "ISNUMBER",
    "ISTEXT",
    "N",
    "NA",
    "ROW",
    "ROWS",
    "VALUE",
    "NUMBERVALUE",
    "SHEET",
    "SHEETS",
    // statistical (§6.18)
    "AVERAGE",
    "AVERAGEIF",
    "AVERAGEIFS",
    "MAX",
    "MIN",
    "STDEV",
    "STDEVP",
    "VAR",
    "VARP",
    "LARGE",
    "MEDIAN",
    "RANK",
    "SMALL",
    "COM.MICROSOFT.MAXIFS",
    "COM.MICROSOFT.MINIFS",
    "PERCENTILE",
    "QUARTILE",
    "MODE",
    "PERCENTRANK",
    "DEVSQ",
    "AVEDEV",
    "GEOMEAN",
    "HARMEAN",
    "CORREL",
    "PEARSON",
    "RSQ",
    "SLOPE",
    "INTERCEPT",
    "FORECAST",
    "PERMUT",
    "LEGACY.NORMSINV",
    "COM.MICROSOFT.NORM.S.DIST",
    "COM.MICROSOFT.GAMMA.DIST",
    "COM.MICROSOFT.STDEV.S",
    "COM.MICROSOFT.STDEV.P",
    "COM.MICROSOFT.VAR.S",
    "COM.MICROSOFT.VAR.P",
    "COM.MICROSOFT.RANK.EQ",
    "COM.MICROSOFT.RANK.AVG",
    "COM.MICROSOFT.PERCENTILE.INC",
    "COM.MICROSOFT.PERCENTILE.EXC",
    "COM.MICROSOFT.QUARTILE.INC",
    "COM.MICROSOFT.QUARTILE.EXC",
    "COM.MICROSOFT.MODE.SNGL",
    "COM.MICROSOFT.PERCENTRANK.INC",
    "COM.MICROSOFT.PERCENTRANK.EXC",
    "COM.MICROSOFT.FORECAST.LINEAR",
    "NORMDIST",
    "NORMINV",
    "LEGACY.NORMSDIST",
    "STANDARDIZE",
    "COM.MICROSOFT.NORM.DIST",
    "COM.MICROSOFT.NORM.INV",
    "COM.MICROSOFT.NORM.S.INV",
    "AVERAGEA",
    "MAXA",
    "MINA",
    // text (§6.20)
    "EXACT",
    "FIND",
    "LEFT",
    "LEN",
    "LOWER",
    "MID",
    "PROPER",
    "REPLACE",
    "REPT",
    "RIGHT",
    "SUBSTITUTE",
    "T",
    "TRIM",
    "UPPER",
    "CONCATENATE",
    "SEARCH",
    "FIXED",
    "CHAR",
    "CODE",
    "UNICHAR",
    "UNICODE",
    "TEXT",
    "COM.MICROSOFT.CONCAT",
    "COM.MICROSOFT.TEXTJOIN",
    "CLEAN",
    // external access (§6.11)
    "HYPERLINK",
    // date and time (§6.10)
    "DATE",
    "DAY",
    "HOUR",
    "MINUTE",
    "MONTH",
    "NOW",
    "SECOND",
    "TIME",
    "TODAY",
    "WEEKDAY",
    "EDATE",
    "EOMONTH",
    "ISOWEEKNUM",
    "NETWORKDAYS",
    "WEEKNUM",
    "WORKDAY",
    "COM.MICROSOFT.NETWORKDAYS.INTL",
    "COM.MICROSOFT.WORKDAY.INTL",
    "DAYS",
    "DAYS360",
    "DATEDIF",
    "YEARFRAC",
    "YEAR",
    // matrix (§6.5), and FREQUENCY (§6.18.29), which returns an array too
    "MDETERM",
    "MINVERSE",
    "MMULT",
    "MUNIT",
    "TRANSPOSE",
    "FREQUENCY",
    // lookup (§6.14)
    "CHOOSE",
    "HLOOKUP",
    "INDEX",
    "ADDRESS",
    "MATCH",
    "VLOOKUP",
    "OFFSET",
    "INDIRECT",
    "COM.MICROSOFT.XLOOKUP",
    "COM.MICROSOFT.XMATCH",
    "LOOKUP",
    // database (§6.9)
    "DAVERAGE",
    "DCOUNT",
    "DCOUNTA",
    "DGET",
    "DMAX",
    "DMIN",
    "DPRODUCT",
    "DSTDEV",
    "DSTDEVP",
    "DSUM",
    "DVAR",
    "DVARP",
    // financial (§6.12)
    "DDB",
    "FV",
    "IRR",
    "NPER",
    "NPV",
    "PMT",
    "PV",
    "RATE",
    "SLN",
    "SYD",
    "IPMT",
    "PPMT",
    "XNPV",
    "XIRR",
    "DB",
    // number representation (§6.19)
    "ROMAN",
    "ARABIC",
    "BASE",
    "DECIMAL",
    "BIN2DEC",
    "OCT2DEC",
    "HEX2DEC",
    "DEC2BIN",
    "DEC2OCT",
    "DEC2HEX",
    "BIN2OCT",
    "BIN2HEX",
    "OCT2BIN",
    "OCT2HEX",
    "HEX2BIN",
    "HEX2OCT",
];

/// A call's arguments, plus the engine needed to evaluate them.
pub struct Args<'a, 'd> {
    engine: &'a mut Engine<'d>,
    exprs: &'a [Expr],
    at: Address,
}

/// The longest text a function makes of a count it is given, which somebody can mistype into
/// gigabytes: refused rather than swapped out for.
pub(super) const LONGEST: usize = 1 << 20;

/// `n` without its fraction, and short of what an `i64` holds, so that a function may negate it or
/// add to it. No function tells numbers this large apart.
pub(super) fn whole(n: f64) -> i64 {
    const FAR: f64 = (1u64 << 60) as f64;
    n.clamp(-FAR, FAR) as i64
}

impl Args<'_, '_> {
    #[must_use]
    pub fn len(&self) -> usize {
        self.exprs.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.exprs.is_empty()
    }

    /// Reject a call whose argument count the function does not accept: `#VALUE!`, since the
    /// formula is well formed and its parameters are not (§5.12).
    pub fn arity(&self, accepted: impl std::ops::RangeBounds<usize>) -> Result<(), FormulaError> {
        if accepted.contains(&self.exprs.len()) {
            Ok(())
        } else {
            Err(FormulaError::Value)
        }
    }

    /// The `i`th argument, unreduced. A missing one is [`Value::Empty`], which is what an
    /// omitted optional parameter means.
    pub fn operand(&mut self, i: usize) -> Operand {
        match self.exprs.get(i) {
            Some(expr) if self.engine.array_mode && super::array::computes(expr) => {
                let matrix = super::array::evaluate(self.engine, expr, self.at);
                match matrix.values() {
                    [value] => Operand::Value(value.clone()),
                    _ => Operand::Array(std::rc::Rc::new(matrix)),
                }
            }
            Some(expr) => self.engine.operand(expr, self.at),
            None => Operand::Value(Value::Empty),
        }
    }

    /// §6.3.2 Conversion to Scalar.
    pub fn value(&mut self, i: usize) -> Value {
        let operand = self.operand(i);
        self.engine.scalar(operand, self.at)
    }

    /// §6.3.5 Conversion to Number.
    pub fn number(&mut self, i: usize) -> Result<f64, FormulaError> {
        self.value(i).to_number()
    }

    /// §6.3.6 Conversion to Integer, truncating toward zero: most integer parameters (`LEFT`'s
    /// length, `ROUND`'s digits, `CHOOSE`'s index) are counts, where truncation cannot overshoot.
    pub fn integer(&mut self, i: usize) -> Result<i64, FormulaError> {
        self.number(i).map(whole)
    }

    /// [`Args::integer`], and `default` for an argument that is not there. One written but left
    /// empty is a zero, as everywhere a number is wanted: `MATCH(x;range;)` searches unsorted.
    pub(crate) fn integer_or(&mut self, i: usize, default: i64) -> Result<i64, FormulaError> {
        if i < self.len() {
            self.integer(i)
        } else {
            Ok(default)
        }
    }

    /// [`Args::number`] as [`Args::integer_or`] is to [`Args::integer`].
    pub(crate) fn number_or(&mut self, i: usize, default: f64) -> Result<f64, FormulaError> {
        if i < self.len() {
            self.number(i)
        } else {
            Ok(default)
        }
    }

    /// The document's epoch (§3.4 `HOST-NULL-DATE`) — what makes a serial number a date.
    #[must_use]
    pub fn null_date(&self) -> i64 {
        self.engine.null_date()
    }

    /// The formula the cell at `at` holds, as stored.
    #[must_use]
    pub(crate) fn formula_at(&self, at: Address) -> Option<&str> {
        self.engine.formula_at(at)
    }

    /// How many sheets the document has.
    #[must_use]
    pub fn sheet_count(&self) -> usize {
        self.engine.sheet_count()
    }

    /// The index of the sheet named `name`.
    #[must_use]
    pub(crate) fn sheet_named(&self, name: &str) -> Option<usize> {
        self.engine.sheet_named(name)
    }

    /// The document's locale — how `FIXED` spells a number.
    #[must_use]
    pub fn locale(&self) -> Option<&grind_core::locale::Locale> {
        self.engine.locale()
    }

    /// `HOST-NULL-YEAR` (§3.4 item 7) — how `DATE` reads a two-digit year.
    #[must_use]
    pub fn null_year(&self) -> i64 {
        self.engine.null_year()
    }

    /// §6.3.15 `DateParam` and §6.3.16 `TimeParam`, both a serial number (a `DateTime` "is a Date plus
    /// Time", §4.3.4). Text goes to the ISO parsers, then to §6.3.5's number conversion, so
    /// `YEAR("2")` agrees with `YEAR(2)`.
    pub fn serial(&mut self, i: usize) -> Result<f64, FormulaError> {
        match self.value(i) {
            Value::Text(s) => super::date::parse_date(&s, self.null_date())
                .or_else(|| super::date::parse_time(&s))
                .map_or_else(|| Value::Text(s).to_number(), Ok),
            other => other.to_number(),
        }
    }

    /// The day [`Args::serial`] falls in, for a function that counts them: `#NUM!` outside the
    /// calendar.
    pub fn day(&mut self, i: usize) -> Result<i64, FormulaError> {
        let serial = self.serial(i)?;
        super::date::whole_day(serial, self.null_date()).ok_or(FormulaError::Num)
    }

    /// §6.3.14 Conversion to Text.
    pub fn text(&mut self, i: usize) -> Result<String, FormulaError> {
        self.value(i).to_text()
    }

    /// §6.3.12 Conversion to Logical.
    pub fn logical(&mut self, i: usize) -> Result<bool, FormulaError> {
        self.value(i).to_logical()
    }

    /// [`Args::logical`] as [`Args::integer_or`] is to [`Args::integer`].
    pub(crate) fn logical_or(&mut self, i: usize, default: bool) -> Result<bool, FormulaError> {
        if i < self.len() {
            self.logical(i)
        } else {
            Ok(default)
        }
    }

    /// §6.3.8 Conversion to `NumberSequenceList`: every argument flattened into one list of
    /// numbers, references filtered and scalars converted.
    pub fn numbers(&mut self) -> Result<Vec<f64>, FormulaError> {
        self.numbers_range(0..self.exprs.len())
    }

    /// [`Args::numbers`] over some of the arguments — for the functions whose first
    /// parameter is not part of the sequence (`NPV`'s rate) or whose sequence is one
    /// argument (`IRR`'s values).
    pub(crate) fn numbers_range(
        &mut self,
        range: std::ops::Range<usize>,
    ) -> Result<Vec<f64>, FormulaError> {
        let mut out = Vec::new();
        for i in range {
            match self.operand(i) {
                reference @ (Operand::Area(_) | Operand::Cuboid(_) | Operand::List(_)) => {
                    for area in reference.layers().unwrap_or_default() {
                        self.engine.numbers_in(&area, &mut out)?;
                    }
                }
                // A logical value in an array is a number there, as the oracle has it.
                Operand::Array(matrix) => {
                    let values = matrix.values().iter().map(|value| match value {
                        Value::Bool(b) => Value::Number(f64::from(u8::from(*b))),
                        other => other.clone(),
                    });
                    super::eval::numbers_of(values, &mut out)?;
                }
                // An omitted argument contributes nothing rather than a zero.
                Operand::Value(Value::Empty) => {}
                Operand::Value(v) => out.push(v.to_number()?),
            }
        }
        Ok(out)
    }

    /// Every argument flattened into values, referenced cells included — for the functions
    /// that count or inspect rather than compute (`COUNTA`, `MAX` on text, the lookups).
    pub fn values(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        for i in 0..self.exprs.len() {
            match self.operand(i) {
                reference @ (Operand::Area(_) | Operand::Cuboid(_) | Operand::List(_)) => {
                    for area in reference.layers().unwrap_or_default() {
                        out.extend(self.engine.values_in(&area));
                    }
                }
                Operand::Array(matrix) => out.extend(matrix.values().iter().cloned()),
                Operand::Value(v) => out.push(v),
            }
        }
        out
    }

    /// The `i`th argument as an area, for the functions that ask about a reference's shape
    /// rather than its contents (`ROWS`, `COLUMNS`). A cuboid or a list is none: those that
    /// read one ask for [`Args::layers`].
    pub fn area(&mut self, i: usize) -> Option<Area> {
        match self.operand(i) {
            Operand::Area(area) => Some(area),
            Operand::Value(_) | Operand::Cuboid(_) | Operand::List(_) | Operand::Array(_) => None,
        }
    }

    /// The `i`th argument as the areas it covers, one per sheet of a cuboid and one per
    /// reference of a list. `None` when it is not a reference.
    pub fn layers(&mut self, i: usize) -> Option<Vec<Area>> {
        self.operand(i).layers()
    }

    /// The `i`th argument evaluated in array mode — a `ForceArray` parameter (§6.3.4,
    /// `array.rs`).
    pub fn array(&mut self, i: usize) -> super::array::Matrix {
        match self.exprs.get(i) {
            Some(expr) => super::array::evaluate(self.engine, expr, self.at),
            None => super::array::evaluate(self.engine, &Expr::Empty, self.at),
        }
    }

    /// The values of the `i`th argument that `SUBTOTAL` counts (`Engine::counted`), in row-major
    /// order. `None` when the argument is not a reference: §6.16.60's sequence is a range of
    /// cells, and the oracle refuses anything else.
    pub(crate) fn counted(&mut self, i: usize, skip: Skip) -> Option<Vec<Value>> {
        let cells: Vec<Address> = self
            .layers(i)?
            .iter()
            .flat_map(Area::cells)
            .filter(|&cell| self.engine.counted(cell, skip))
            .collect();
        Some(
            cells
                .into_iter()
                .map(|cell| self.engine.value(cell))
                .collect(),
        )
    }

    /// The values `AGGREGATE` reads from its `i`th argument: a reference's cells less what
    /// `skip` leaves out, anything computed as the array it comes to in array mode, a logical
    /// in an array as the number it is. A text argument is `#VALUE!`, as the oracle has it.
    pub(crate) fn aggregated(&mut self, i: usize, skip: Skip) -> Result<Vec<Value>, FormulaError> {
        let as_number = |value: &Value| match value {
            Value::Bool(b) => Value::Number(f64::from(u8::from(*b))),
            other => other.clone(),
        };
        if self.exprs.get(i).is_some_and(super::array::computes) {
            return Ok(self.array(i).values().iter().map(as_number).collect());
        }
        match self.operand(i) {
            Operand::Area(_) | Operand::Cuboid(_) | Operand::List(_) => {
                Ok(self.counted(i, skip).unwrap_or_default())
            }
            Operand::Array(matrix) => Ok(matrix.values().iter().map(as_number).collect()),
            Operand::Value(Value::Empty) => Ok(Vec::new()),
            Operand::Value(Value::Text(_)) => Err(FormulaError::Value),
            Operand::Value(value) => Ok(vec![as_number(&value)]),
        }
    }

    /// Was this parameter written but left empty — the `;;` of §5.6?
    ///
    /// Several functions distinguish it from an absent trailing parameter: §6.15.4's seven
    /// shapes of `IF` turn on exactly this.
    #[must_use]
    pub fn omitted(&self, i: usize) -> bool {
        matches!(self.exprs.get(i), None | Some(Expr::Empty))
    }

    /// §6.3.13 Conversion to `LogicalSequence`, over every argument. Numbers are included, as in
    /// LibreOffice: `AND([.A1:.A3])` over 1s and 0s is TRUE there, and the oracle wins.
    pub fn logicals(&mut self) -> Result<Vec<bool>, FormulaError> {
        let mut out = Vec::new();
        for i in 0..self.exprs.len() {
            let values = match self.operand(i) {
                reference @ (Operand::Area(_) | Operand::Cuboid(_) | Operand::List(_)) => reference
                    .layers()
                    .unwrap_or_default()
                    .iter()
                    .flat_map(|area| self.engine.values_in(area))
                    .collect(),
                Operand::Array(matrix) => matrix.values().to_vec(),
                Operand::Value(Value::Empty) => continue,
                Operand::Value(v) => {
                    out.push(v.to_logical()?);
                    continue;
                }
            };
            for value in values {
                match value {
                    Value::Bool(b) => out.push(b),
                    Value::Number(n) => out.push(n != 0.0),
                    Value::Error(e) => return Err(e),
                    // Text and empty cells contribute nothing, as in a sequence.
                    Value::Empty | Value::Text(_) => {}
                }
            }
        }
        Ok(out)
    }

    /// Every value in an area — for the few functions that resolve a reference themselves.
    pub(crate) fn values_in(&mut self, area: &Area) -> Vec<Value> {
        self.engine.values_in(area)
    }

    /// §6.3.2 Conversion to Scalar, applied to an operand a function already holds.
    pub fn scalar(&mut self, operand: Operand) -> Value {
        self.engine.scalar(operand, self.at)
    }

    /// One cell, by address — for the functions that compute *which* cell they want
    /// (§6.14's lookups, §6.16.62's parallel sum range) rather than reading a whole area.
    pub fn value_at(&mut self, address: Address) -> Value {
        self.engine.value(address)
    }
}

#[cfg(test)]
mod tests {
    use super::super::eval::Engine;
    use super::super::value::{FormulaError, Value};
    use crate::model::{CellValue, Document, Pos, Sheet};

    /// A sheet with A1:A4 = 1, "7", <blank>, 3 and B1 = TRUE — mostly testing what a function does
    /// with the values it did not get a number for.
    fn document() -> Document {
        let mut sheet = Sheet::new("Sheet1");
        sheet.set(Pos::new(0, 0), CellValue::Number(1.0));
        sheet.set(Pos::new(1, 0), CellValue::Text("7".into()));
        sheet.set(Pos::new(3, 0), CellValue::Number(3.0));
        sheet.set(Pos::new(0, 1), CellValue::Bool(true));
        Document {
            sheets: vec![sheet],
            ..Default::default()
        }
    }

    fn eval(formula: &str) -> Value {
        let document = document();
        // Row 20 keeps the formula clear of the fixture's own rows, so an implied
        // intersection cannot accidentally succeed.
        Engine::new(&document).eval(formula, super::Address::new(0, Pos::new(20, 20)))
    }

    fn number(formula: &str) -> f64 {
        match eval(formula) {
            Value::Number(n) => n,
            other => panic!("{formula} evaluated to {other:?}"),
        }
    }

    #[test]
    fn a_sequence_skips_what_a_scalar_converts() {
        // §6.3.7 against §6.3.5, the asymmetry the whole argument layer exists to keep.
        assert_eq!(number("=SUM([.A1:.A4])"), 4.0); // the referenced "7" is skipped
        assert_eq!(number("=SUM([.A1];\"7\";[.A4])"), 11.0); // the argument "7" converts
        assert_eq!(number("=COUNT([.A1:.A4])"), 2.0);
        assert_eq!(number("=COUNTA([.A1:.A4])"), 3.0); // text counts, the blank does not
        assert_eq!(number("=COUNTBLANK([.A1:.A4])"), 1.0);
    }

    #[test]
    fn if_short_circuits_and_knows_its_seven_shapes() {
        // §6.15.4. The guard is the point: the branch not taken is never evaluated.
        assert_eq!(
            eval("=IF(FALSE();1/0;\"safe\")"),
            Value::Text("safe".into())
        );
        assert_eq!(eval("=IF(1)"), Value::Bool(true)); // one parameter converts
        assert_eq!(eval("=IF(FALSE();1)"), Value::Bool(false)); // two: IfFalse is FALSE
        assert_eq!(eval("=IF(TRUE();;2)"), Value::Number(0.0)); // an empty branch is 0
        assert_eq!(eval("=IF(FALSE();1;)"), Value::Number(0.0));
    }

    #[test]
    fn and_or_and_not_fold_over_references_too() {
        assert_eq!(eval("=AND(TRUE();1)"), Value::Bool(true));
        assert_eq!(eval("=OR(FALSE();0)"), Value::Bool(false));
        assert_eq!(eval("=NOT([.B1])"), Value::Bool(false));
        // §4.6: an error in any parameter wins over a FALSE that would end the fold.
        assert_eq!(
            eval("=AND(FALSE();1/0)"),
            Value::Error(FormulaError::DivZero)
        );
    }

    #[test]
    fn the_maths_matches_section_6_16() {
        assert_eq!(number("=MOD(-3;2)"), 1.0); // §6.16.42: sign of the divisor
        assert_eq!(number("=MOD(3;-2)"), -1.0);
        assert_eq!(number("=ATAN2(1;1)"), std::f64::consts::FRAC_PI_4); // ATAN2(x;y)
        assert_eq!(number("=FACT(5)"), 120.0);
        assert_eq!(number("=EVEN(1.5)"), 2.0);
        assert_eq!(number("=EVEN(-1.5)"), -2.0);
        assert_eq!(number("=ODD(0)"), 1.0);
        assert_eq!(number("=INT(-1.5)"), -2.0); // §6.17.2: towards negative infinity
        assert_eq!(number("=TRUNC(-1.5)"), -1.0); // §6.17.8: towards zero
        assert_eq!(number("=ROUND(2.5)"), 3.0); // §6.17.5: halfway rounds away from zero
        assert_eq!(number("=ROUND(1.2345;2)"), 1.23);
        assert_eq!(number("=ROUND(1234;-2)"), 1200.0);
        assert_eq!(number("=LOG(8;2)"), 3.0);
        assert_eq!(eval("=SQRT(-1)"), Value::Error(FormulaError::Num));
        assert_eq!(eval("=FACT(-1)"), Value::Error(FormulaError::Num));
        assert_eq!(eval("=MOD(1;0)"), Value::Error(FormulaError::DivZero));
    }

    #[test]
    fn a_remainder_of_whole_numbers_is_exact_and_has_the_sign_of_the_divisor() {
        for (formula, expected) in [
            ("=MOD(1E17;3)", 1.0),
            ("=MOD(1E300;7)", 1.0),
            ("=MOD(9007199254740991;10)", 1.0),
            ("=MOD(5;1E20)", 5.0),
            ("=MOD(7;3)", 1.0),
            ("=MOD(-7;3)", 2.0),
            ("=MOD(7;-3)", -2.0),
            ("=MOD(-7;-3)", -1.0),
        ] {
            assert_eq!(number(formula), expected, "{formula}");
        }
        for formula in ["=MOD(6;3)", "=MOD(-6;3)", "=MOD(6;-3)", "=MOD(0;-3)"] {
            assert_eq!(number(formula).to_bits(), 0, "{formula} is 0, not -0");
        }
    }

    #[test]
    fn a_remainder_that_is_only_a_rounding_error_is_zero() {
        for formula in [
            "=MOD(1;0.1)",
            "=MOD(0.3;0.1)",
            "=MOD(-0.3;0.1)",
            "=MOD(0.3;-0.1)",
            "=MOD(4.35;0.05)",
            "=MOD(1000000.1;0.1)",
            "=MOD(3.000000000000001;1)",
            "=MOD(2.9999999999999996;1)",
        ] {
            assert_eq!(number(formula).to_bits(), 0, "{formula}");
        }
        for (formula, expected) in [
            ("=MOD(0.35;0.1)", 0.05),
            ("=MOD(-0.35;0.1)", 0.05),
            ("=MOD(3.0000000000001;1)", 1e-13),
            ("=MOD(1E-20;1)", 1e-20),
        ] {
            let got = number(formula);
            assert!((got - expected).abs() <= 1e-15, "{formula} is {got}");
        }
        assert!(number("=MOD(1E-20;1)") > 0.0);
    }

    #[test]
    fn every_function_that_adds_up_keeps_small_amounts_beside_large_ones() {
        for (formula, expected) in [
            ("=SUM(1E16;1;-1E16)", 1.0),
            ("=SUM(0.1;0.1;0.1;0.1;0.1;0.1;0.1;0.1;0.1;0.1)", 1.0),
            ("=AVERAGE(1E16;3;-1E16)", 1.0),
            ("=SUMPRODUCT({1E16;1;-1E16})", 1.0),
            ("=MMULT({1E16;1;-1E16};{1|1|1})", 1.0),
            ("=NPV(0;1E16;1;-1E16)", 1.0),
            ("=SUM()", 0.0),
        ] {
            assert_eq!(number(formula), expected, "{formula}");
        }
        assert_eq!(
            eval("=SUM(1E308;1E308;-1E308)"),
            Value::Error(FormulaError::Num)
        );
    }

    #[test]
    fn numbers_a_rounding_error_apart_are_equal_in_every_comparison() {
        for (formula, expected) in [
            ("=0.1+0.2=0.3", true),
            ("=0.1+0.2<>0.3", false),
            ("=0.1+0.2>0.3", false),
            ("=0.1+0.2>=0.3", true),
            ("=0.1+0.2<=0.3", true),
            ("=0.3<0.1+0.2", false),
            ("=0.1+0.2-0.3=0", true),
            ("={0.3}={0.30000000000000004}", true),
            ("=8.06-8=0.06", false),
            ("=1E-20=0", false),
        ] {
            assert_eq!(eval(formula), Value::Bool(expected), "{formula}");
        }
        for formula in [
            "=0.1+0.2-0.3",
            "=0.3-0.2-0.1",
            "=1-0.9-0.1",
            "=-0.3+0.1+0.2",
            "=0.3+(-0.1)+(-0.2)",
        ] {
            assert_eq!(number(formula).to_bits(), 0, "{formula}");
        }
        assert_eq!(number("=9007199254740991-9007199254740990"), 1.0);
    }

    /// Measured, `doc/ods-format.md` §4.9.
    #[test]
    fn looking_up_and_counting_compare_as_the_operators_do() {
        let data = "{0.1|0.2|0.30000000000000004|0.4|0.4|0.3}";
        for (formula, expected) in [
            (format!("=MATCH(0.3;{data};0)"), 3.0),
            (
                "=MATCH(0.3;{0.1|0.2|0.30000000000000004|0.4};1)".to_owned(),
                3.0,
            ),
            (format!("=SUMPRODUCT({data}=0.3)"), 2.0),
            (format!("=COM.MICROSOFT.XMATCH(0.3;{data})"), 3.0),
        ] {
            assert_eq!(number(&formula), expected, "{formula}");
        }
        assert_eq!(
            eval("=COM.MICROSOFT.SWITCH(0.1+0.2;0.3;1;2)"),
            Value::Number(1.0)
        );
    }

    #[test]
    fn a_large_number_is_even_or_odd_by_its_own_last_digit() {
        assert_eq!(eval("=ISODD(1E20)"), Value::Bool(false));
        assert_eq!(eval("=ISEVEN(-1E20)"), Value::Bool(true));
        assert_eq!(eval("=ISODD(9007199254740991)"), Value::Bool(true));
        assert_eq!(eval("=ISODD(-3)"), Value::Bool(true));
    }

    #[test]
    fn rounding_steps_the_value_a_cell_shows_not_its_binary_neighbour() {
        // `doc/ods-format.md` §4.1, measured: 0.285 is 0.28499999999999998 in binary and
        // shows as 0.285, and the oracle rounds what it shows.
        assert_eq!(number("=ROUND(0.285;2)"), 0.29);
        assert_eq!(number("=ROUND(-0.285;2)"), -0.29);
        assert_eq!(number("=ROUND(2.675;2)"), 2.68);
        assert_eq!(number("=ROUND(1.005;2)"), 1.01);
        assert_eq!(number("=TRUNC(4.35*100)"), 435.0);
        assert_eq!(number("=TRUNC(0.29*100)"), 29.0);
        assert_eq!(number("=INT(4.35*100)"), 435.0);
        assert_eq!(number("=INT(-4.35*100)"), -435.0);
    }

    #[test]
    fn statistics_ignore_what_is_not_a_number() {
        assert_eq!(number("=AVERAGE([.A1:.A4])"), 2.0); // (1+3)/2, not /4
        assert_eq!(number("=MAX([.A1:.A4])"), 3.0);
        assert_eq!(number("=MIN([.B2:.B9])"), 0.0); // §6.18.48: no numbers is 0
        assert_eq!(number("=VARP(2;4)"), 1.0);
        assert_eq!(number("=VAR(2;4)"), 2.0);
        assert_eq!(number("=STDEVP(2;4)"), 1.0);
        assert_eq!(
            eval("=AVERAGE([.C1:.C9])"),
            Value::Error(FormulaError::DivZero)
        );
        assert_eq!(eval("=VAR(1)"), Value::Error(FormulaError::DivZero));
    }

    #[test]
    fn the_is_family_looks_at_errors_instead_of_propagating_them() {
        assert_eq!(eval("=ISERROR(1/0)"), Value::Bool(true));
        assert_eq!(eval("=ISERR(NA())"), Value::Bool(false)); // §6.13.15 excludes #N/A
        assert_eq!(eval("=ISNA(NA())"), Value::Bool(true));
        assert_eq!(eval("=ISBLANK([.A3])"), Value::Bool(true));
        assert_eq!(eval("=ISNUMBER([.A1])"), Value::Bool(true));
        assert_eq!(eval("=ISTEXT([.A2])"), Value::Bool(true));
        assert_eq!(eval("=ISLOGICAL([.B1])"), Value::Bool(true));
        assert_eq!(number("=N([.B1])"), 1.0);
        assert_eq!(number("=N(\"7\")"), 0.0); // §6.13.26: text is 0, however numeric
        assert_eq!(number("=VALUE(\"7\")"), 7.0); // ... which VALUE is the counterpart to
        assert_eq!(number("=ROWS([.A1:.B4])"), 4.0);
        assert_eq!(number("=COLUMNS([.A1:.B4])"), 2.0);
    }

    #[test]
    fn text_functions_count_characters_not_bytes() {
        assert_eq!(number("=LEN(\"héllo\")"), 5.0);
        assert_eq!(eval("=MID(\"héllo\";2;3)"), Value::Text("éll".into()));
        assert_eq!(eval("=LEFT(\"abc\")"), Value::Text("a".into()));
        assert_eq!(eval("=RIGHT(\"abc\";2)"), Value::Text("bc".into()));
        assert_eq!(eval("=LEFT(\"ab\";99)"), Value::Text("ab".into())); // clamps
        assert_eq!(
            eval("=PROPER(\"hello WORLD\")"),
            Value::Text("Hello World".into())
        );
        assert_eq!(eval("=TRIM(\"  a   b  \")"), Value::Text("a b".into()));
        assert_eq!(eval("=EXACT(\"a\";\"A\")"), Value::Bool(false)); // unlike `=`
        assert_eq!(number("=FIND(\"b\";\"abc\")"), 2.0);
        assert_eq!(
            eval("=FIND(\"z\";\"abc\")"),
            Value::Error(FormulaError::Value)
        );
        assert_eq!(
            eval("=SUBSTITUTE(\"aaa\";\"a\";\"b\";2)"),
            Value::Text("aba".into())
        );
        assert_eq!(
            eval("=REPLACE(\"abcd\";2;2;\"X\")"),
            Value::Text("aXd".into())
        );
        assert_eq!(eval("=T([.A1])"), Value::Text(String::new()));
    }

    #[test]
    fn an_unknown_function_is_name_and_a_misused_one_is_value() {
        assert_eq!(eval("=NOSUCHFUNCTION(1)"), Value::Error(FormulaError::Name));
        assert_eq!(
            eval("=COM.MICROSOFT.CUBEMEMBER(1)"),
            Value::Error(FormulaError::Name)
        );
        assert_eq!(eval("=PI(1)"), Value::Error(FormulaError::Value));
        assert_eq!(eval("=ABS()"), Value::Error(FormulaError::Value));
    }

    /// The catalog is what a shell offers, so it must name exactly what the evaluator answers to.
    #[test]
    fn the_catalog_names_exactly_what_is_implemented() {
        let mut catalogued: Vec<&str> = super::catalog().iter().map(|f| f.name).collect();
        let mut implemented = super::implemented();
        catalogued.sort_unstable();
        implemented.sort_unstable();
        assert_eq!(catalogued, implemented);

        for info in super::catalog() {
            assert!(
                info.signature.starts_with(info.name)
                    && info.signature[info.name.len()..].starts_with('('),
                "{}'s signature does not start with a call: {}",
                info.name,
                info.signature
            );
            assert!(!info.brief.is_empty(), "{} has no summary", info.name);
        }
    }

    /// Every section prefix in use maps to a category, so nothing is silently filed under "Other".
    #[test]
    fn every_catalogued_function_has_a_known_category() {
        for info in super::catalog() {
            assert_ne!(
                super::category(info),
                "Other",
                "{} (§{}) has no category match arm",
                info.name,
                info.section
            );
        }
    }

    /// The section numbers agree with `doc/small-group.md`'s, extracted the same way.
    #[test]
    fn every_catalogued_section_matches_the_small_group_document() {
        let doc = include_str!("../../../../doc/small-group.md");
        let documented: Vec<(&str, &str)> = doc
            .lines()
            .filter_map(|line| line.trim().strip_prefix("- `"))
            .filter_map(|line| line.split_once("` — §"))
            .collect();
        for info in super::catalog() {
            let (_, section) = documented
                .iter()
                .find(|(name, _)| *name == info.name)
                .unwrap_or_else(|| panic!("{} is not in doc/small-group.md", info.name));
            assert_eq!(
                *section, info.section,
                "{} cites §{} here and §{section} in doc/small-group.md",
                info.name, info.section
            );
        }
    }

    /// The feature line: the evaluator implements exactly `doc/small-group.md`. Its first half is
    /// §2.3.2 E)'s 110, kept verbatim; its second, after `# Beyond the Small Group`, is the
    /// functions moved in by decision. Adding a function means editing that list on purpose.
    #[test]
    fn nothing_outside_the_small_group_gets_implemented() {
        let doc = include_str!("../../../../doc/small-group.md");
        let (spec, beyond) = doc
            .split_once("\n# Beyond the Small Group")
            .expect("small-group.md's two halves");
        let names = |section: &'static str| -> Vec<&'static str> {
            section
                .lines()
                .filter_map(|line| line.strip_prefix("- `"))
                .filter_map(|line| line.split('`').next())
                .collect()
        };
        let (listed, extra) = (names(spec), names(beyond));
        assert_eq!(
            listed.len(),
            super::SMALL_GROUP,
            "the Small Group is {} functions (§2.3.2 E)",
            super::SMALL_GROUP
        );
        // The constant and the document are checked against each other.
        let mut declared = super::beyond_small_group().to_vec();
        let mut documented = extra.clone();
        declared.sort_unstable();
        documented.sort_unstable();
        assert_eq!(
            declared, documented,
            "funcs::beyond_small_group() and doc/small-group.md's second half disagree"
        );
        for name in super::implemented() {
            assert!(
                listed.contains(&name) || extra.contains(&name),
                "{name} is in neither half of doc/small-group.md"
            );
        }
        eprintln!(
            "small group: {} implemented, {} of them beyond §2.3.2 E)'s {}",
            super::implemented().len(),
            super::implemented()
                .iter()
                .filter(|n| !listed.contains(n))
                .count(),
            listed.len(),
        );
    }

    #[test]
    fn every_listed_name_actually_dispatches() {
        let document = document();
        for name in super::implemented() {
            let mut engine = Engine::new(&document);
            let value = engine.eval(
                &format!("={name}()"),
                super::Address::new(0, Pos::new(20, 20)),
            );
            assert_ne!(
                value,
                Value::Error(FormulaError::Name),
                "{name} is listed but not implemented"
            );
        }
    }

    #[test]
    fn used_finds_every_call_however_deep() {
        assert_eq!(
            super::used("=ROUND(SUM([.A1:.A9])/COUNT([.A1:.A9]);2)"),
            Some(vec![
                "ROUND".to_owned(),
                "SUM".to_owned(),
                "COUNT".to_owned()
            ])
        );
        // Arithmetic calls nothing, a name is not a call, and one function twice is one
        // answer.
        assert_eq!(super::used("=[.A1]/2"), Some(Vec::new()));
        assert_eq!(super::used("=expenses"), Some(Vec::new()));
        assert_eq!(
            super::used("=sum([.A1])+SUM([.B1])"),
            Some(vec!["SUM".to_owned()])
        );
        // A function this build does not have is still one the document calls.
        assert_eq!(
            super::used("=WEBSERVICE(\"x\")"),
            Some(vec!["WEBSERVICE".to_owned()])
        );
        assert_eq!(super::used("=SUM("), None);
    }
}
