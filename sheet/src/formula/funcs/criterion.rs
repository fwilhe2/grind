// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! §4.11.8 Criterion — the matching language `COUNTIF`, `SUMIF` and `AVERAGEIF` share with
//! `COUNTIFS`, `SUMIFS` and `AVERAGEIFS`.
//!
//! A criterion is a value, and text may begin with a comparator: `">=3"` compares, `"apple"`
//! matches. Empty cells are where §4.11.8 is precise and intuition is not:
//!
//! | Criterion | Matches an empty cell? |
//! |---|---|
//! | `"="` (empty value) | yes — this is how you count blanks |
//! | `"<>"` (empty value) | no — it matches everything non-empty |
//! | `"=0"` | **no**, stated outright, even though an empty cell converts to 0 elsewhere |
//! | `"<>7"` | yes — "any cell content except the value, including empty cells" |
//!
//! Text under `=` or `<>` is a wildcard pattern ([`wildcard`]); regular expressions are off, as
//! LibreOffice makes the two exclusive.

use std::cmp::Ordering;

use crate::model::Pos;

use super::super::eval::{Address, Operand, order};
use super::super::lex::Op;
use super::super::value::{FormulaError, Value, sum};
use super::super::wildcard;
use super::Args;

/// What a conditional function does with the cells that matched.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// `COUNTIF` (§6.13.9) — how many matched, whatever they hold.
    Count,
    /// `SUMIF` (§6.16.62).
    Sum,
    /// `AVERAGEIF` (§6.18.5).
    Average,
    /// Excel's `MAXIFS`, as `COM.MICROSOFT.MAXIFS`.
    Max,
    /// Excel's `MINIFS`, as `COM.MICROSOFT.MINIFS`.
    Min,
}

/// What the matched cells came to so far. A matched error is the answer (§6.3.7: a number
/// sequence includes the errors in its cells), as LibreOffice's are (`doc/ods-format.md` §4.1).
#[derive(Default)]
struct Tally {
    matched: usize,
    numbers: Vec<f64>,
}

impl Tally {
    fn take(&mut self, value: Value) -> Result<(), FormulaError> {
        self.matched += 1;
        match value {
            Value::Number(n) => self.numbers.push(n),
            Value::Error(e) => return Err(e),
            _ => {}
        }
        Ok(())
    }

    /// What a [`Mode`] makes of the cells that matched: how many, the sum, mean, largest or
    /// smallest of their numbers — of which there may be none.
    fn finish(self, mode: Mode) -> Result<Value, FormulaError> {
        let total = || sum(self.numbers.iter().copied());
        let extreme = |pick: fn(f64, f64) -> f64| self.numbers.iter().copied().reduce(pick);
        Ok(match mode {
            Mode::Count => Value::number(self.matched as f64),
            Mode::Sum => Value::number(total()),
            Mode::Average if self.numbers.is_empty() => return Err(FormulaError::DivZero),
            Mode::Average => Value::number(total() / self.numbers.len() as f64),
            // Nothing matched, or nothing that matched is a number: 0, as the oracle answers.
            Mode::Max => Value::number(extreme(f64::max).unwrap_or(0.0)),
            Mode::Min => Value::number(extreme(f64::min).unwrap_or(0.0)),
        })
    }
}

/// `COUNTIF`, `SUMIF` and `AVERAGEIF`, which differ only in [`Mode`]. The optional summed range is
/// taken by geometry from its top-left cell (§6.16.62): `SUMIF([.A1:.A9];">2";[.C1])` sums nine
/// cells of column C.
pub(super) fn conditional(args: &mut Args, mode: Mode) -> Result<Value, FormulaError> {
    args.arity(if mode == Mode::Count { 2..=2 } else { 2..=3 })?;
    // "Does not accept constant values as the reference parameter" (§6.13.9 Constraints). A
    // reference list is a range of each of its areas, with nothing summed in place of its cells:
    // the oracle refuses one with a summed range, or holding a reference across sheets.
    let ranges = match args.operand(0) {
        Operand::Area(area) => vec![area],
        Operand::List(list) if args.len() == 2 => list
            .into_iter()
            .map(|reference| match reference {
                Operand::Area(area) => Ok(area),
                _ => Err(FormulaError::Value),
            })
            .collect::<Result<_, _>>()?,
        _ => return Err(FormulaError::Value),
    };
    let criterion = criterion_at(args, 1);
    let values = if args.len() > 2 {
        Some(args.area(2).ok_or(FormulaError::Value)?)
    } else {
        None
    };

    let mut tally = Tally::default();
    for range in ranges {
        tally_range(args, &range, &criterion, values.as_ref(), &mut tally)?;
    }
    tally.finish(mode)
}

fn tally_range(
    args: &mut Args,
    range: &super::super::eval::Area,
    criterion: &Criterion,
    values: Option<&super::super::eval::Area>,
    tally: &mut Tally,
) -> Result<(), FormulaError> {
    for (r, row) in range.rows.clone().enumerate() {
        for (c, col) in range.cols.clone().enumerate() {
            let cell = args.value_at(Address::new(range.sheet, Pos::new(row, col)));
            if !criterion.matches(&cell) {
                continue;
            }
            let value = match values {
                None => cell,
                Some(area) => args.value_at(Address::new(
                    area.sheet,
                    Pos::new(area.rows.start + r as u32, area.cols.start + c as u32),
                )),
            };
            tally.take(value)?;
        }
    }
    Ok(())
}

/// The `i`th argument read as a criterion. A blank criterion cell means 0 (§4.11.8), while the
/// literal `""` counts blanks, so the operand is inspected before it is reduced.
fn criterion_at(args: &mut Args, i: usize) -> Criterion {
    match args.operand(i) {
        Operand::Area(_) => match args.value(i) {
            Value::Empty => Criterion::new(Value::Number(0.0)),
            value => Criterion::new(value),
        },
        Operand::Value(value) => Criterion::new(value),
        Operand::Array(matrix) => Criterion::new(matrix.get(0, 0)),
        Operand::Cuboid(_) | Operand::List(_) => Criterion::new(Value::Error(FormulaError::Value)),
    }
}

/// `COUNTIFS` (§6.13.10), `SUMIFS` (§6.16.63) and `AVERAGEIFS` (§6.18.6): a position counts only
/// when every range's cell at it matches its criterion. Unlike `SUMIF`'s, the summed range comes
/// first and must match the others in size; a constant where a range belongs, or a range without
/// its criterion, is `#VALUE!`.
pub(super) fn several(args: &mut Args, mode: Mode) -> Result<Value, FormulaError> {
    let first = usize::from(mode != Mode::Count);
    if args.len() < first + 2 || args.len() % 2 != first {
        return Err(FormulaError::Value);
    }
    let values = if first == 1 {
        Some(args.area(0).ok_or(FormulaError::Value)?)
    } else {
        None
    };
    let mut pairs = Vec::new();
    for i in (first..args.len()).step_by(2) {
        let range = args.area(i).ok_or(FormulaError::Value)?;
        pairs.push((range, criterion_at(args, i + 1)));
    }
    let (rows, cols) = (pairs[0].0.rows.len(), pairs[0].0.cols.len());
    let same = |a: &super::super::eval::Area| a.rows.len() == rows && a.cols.len() == cols;
    if !pairs.iter().all(|(range, _)| same(range)) || values.as_ref().is_some_and(|v| !same(v)) {
        return Err(FormulaError::Value);
    }

    let mut tally = Tally::default();
    for r in 0..rows as u32 {
        for c in 0..cols as u32 {
            let at = |area: &super::super::eval::Area| {
                Address::new(
                    area.sheet,
                    Pos::new(area.rows.start + r, area.cols.start + c),
                )
            };
            if !pairs
                .iter()
                .all(|(range, criterion)| criterion.matches(&args.value_at(at(range))))
            {
                continue;
            }
            tally.take(match &values {
                Some(area) => args.value_at(at(area)),
                None => Value::Empty,
            })?;
        }
    }
    tally.finish(mode)
}

pub(super) struct Criterion {
    op: Op,
    /// [`Value::Empty`] when the criterion was a bare `"="` or `"<>"`, which is a matcher
    /// for blankness rather than a comparison against nothing.
    operand: Value,
}

impl Criterion {
    pub(super) fn new(value: Value) -> Self {
        let Value::Text(text) = &value else {
            // A Number or Logical criterion is an equality test (§4.11.8).
            return Criterion {
                op: Op::Eq,
                operand: value,
            };
        };
        // Longest first: `<=` must win over `<`.
        for (prefix, op) in [
            ("<=", Op::Le),
            (">=", Op::Ge),
            ("<>", Op::Ne),
            ("<", Op::Lt),
            (">", Op::Gt),
            ("=", Op::Eq),
        ] {
            if let Some(rest) = text.strip_prefix(prefix) {
                return Criterion {
                    op,
                    operand: operand(rest),
                };
            }
        }
        Criterion {
            op: Op::Eq,
            operand: operand(text),
        }
    }

    pub(super) fn matches(&self, cell: &Value) -> bool {
        // An error in the data is not a match; it is also not a reason to stop counting.
        if cell.error().is_some() {
            return false;
        }
        if self.operand == Value::Empty {
            // Blankness: a formula that returned `""` is blank for this test, since no formula
            // result is ever an empty cell (`eval::eval`).
            let blank = matches!(cell, Value::Empty) || *cell == Value::Text(String::new());
            return match self.op {
                Op::Eq => blank,
                _ => !blank,
            };
        }
        if *cell == Value::Empty {
            // §4.11.8: "=0" does not match empty cells, and neither does any ordered
            // comparison — but "<>7" does.
            return self.op == Op::Ne;
        }
        // Only `=` and `<>` take a pattern (§3.4 item 6 says "comparisons and searching";
        // an ordered comparison against a pattern has no meaning to give).
        if let (Value::Text(pattern), Value::Text(text)) = (&self.operand, cell)
            && matches!(self.op, Op::Eq | Op::Ne)
            && wildcard::is_pattern(pattern)
        {
            let hit = wildcard::matches(pattern, text);
            return if self.op == Op::Eq { hit } else { !hit };
        }
        // A criterion compares within one type (§6.4.7): `">1"` counts numbers above 1, not text,
        // whatever §6.4.9's sort order says.
        let same_kind = matches!(
            (cell, &self.operand),
            (Value::Number(_), Value::Number(_))
                | (Value::Text(_), Value::Text(_))
                | (Value::Bool(_), Value::Bool(_))
        );
        if !same_kind {
            return self.op == Op::Ne;
        }
        holds(self.op, order(cell, &self.operand))
    }
}

/// Does this ordering satisfy the comparator?
fn holds(op: Op, ordering: Option<Ordering>) -> bool {
    match ordering {
        None => false,
        Some(ordering) => match op {
            Op::Eq => ordering == Ordering::Equal,
            Op::Ne => ordering != Ordering::Equal,
            Op::Lt => ordering == Ordering::Less,
            Op::Le => ordering != Ordering::Greater,
            Op::Gt => ordering == Ordering::Greater,
            _ => ordering != Ordering::Less,
        },
    }
}

/// The right-hand side of a criterion: a number when it reads as one, so that `">=3"`
/// compares numerically against numeric cells rather than as the text `"3"`.
fn operand(text: &str) -> Value {
    if text.is_empty() {
        return Value::Empty;
    }
    match Value::Text(text.to_owned()).to_number() {
        Ok(n) => Value::Number(n),
        Err(_) => Value::Text(text.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(criterion: &str, cell: Value) -> bool {
        Criterion::new(Value::Text(criterion.into())).matches(&cell)
    }

    #[test]
    fn a_comparator_prefix_compares_and_anything_else_equals() {
        assert!(matches(">=3", Value::Number(3.0)));
        assert!(!matches(">3", Value::Number(3.0)));
        assert!(matches("<>3", Value::Number(4.0)));
        assert!(matches("3", Value::Number(3.0))); // no prefix: equality
        assert!(matches("apple", Value::Text("APPLE".into()))); // case-insensitive (§6.4.7)
        assert!(!matches("apple", Value::Number(3.0)));
        // Text is not a large number: a numeric criterion ignores text cells entirely.
        assert!(!matches(">1", Value::Text("apple".into())));
        assert!(matches("<>1", Value::Text("apple".into())));
    }

    #[test]
    fn empty_cells_follow_the_table_in_the_module_docs() {
        assert!(matches("=", Value::Empty));
        assert!(!matches("=", Value::Number(0.0)));
        assert!(matches("<>", Value::Number(0.0)));
        assert!(!matches("<>", Value::Empty));
        assert!(!matches("=0", Value::Empty)); // §4.11.8 says so outright
        // And a bare 0 is no different, even though an empty cell converts to 0 everywhere
        // else (§6.3.5). LO agrees: `COUNTIF` over a column of blanks with criterion 0 is 0.
        assert!(!Criterion::new(Value::Number(0.0)).matches(&Value::Empty));
        assert!(!matches(">0", Value::Empty));
        assert!(matches("<>7", Value::Empty)); // ... but this one does
    }

    #[test]
    fn a_numeric_criterion_matches_numbers_not_their_spelling() {
        assert!(Criterion::new(Value::Number(3.0)).matches(&Value::Number(3.0)));
        assert!(matches("=3", Value::Number(3.0)));
        assert!(!matches("=3", Value::Text("3".into()))); // text is not the number
    }
}
