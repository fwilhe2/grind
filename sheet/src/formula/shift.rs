// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Moving a formula to a different cell, as a fill or a drag does. A relative axis moves by the
//! offset and an absolute one does not (§5.8); a reference that would move off the sheet becomes
//! `#REF!`.

use super::lex::{Axis, CellRef, Reference};
use super::parse::Expr;
use super::value::FormulaError;

fn shift_axis(axis: Axis, delta: i64, max: u32) -> Option<Axis> {
    if axis.absolute {
        return Some(axis);
    }
    let shifted = i64::from(axis.index) + delta;
    (0..i64::from(max)).contains(&shifted).then_some(Axis {
        index: shifted as u32,
        absolute: false,
    })
}

/// `None` means the reference no longer fits on the sheet.
fn shift_cellref(cell: &CellRef, rows: i64, cols: i64) -> Option<CellRef> {
    let row = match cell.row {
        Some(axis) => Some(shift_axis(axis, rows, crate::MAX_ROWS)?),
        None => None,
    };
    let col = match cell.col {
        Some(axis) => Some(shift_axis(axis, cols, crate::MAX_COLS)?),
        None => None,
    };
    Some(CellRef {
        col,
        row,
        ..cell.clone()
    })
}

fn shift_reference(r: &Reference, rows: i64, cols: i64) -> Option<Reference> {
    let end = match &r.end {
        Some(e) => Some(shift_cellref(e, rows, cols)?),
        None => None,
    };
    Some(Reference {
        source: r.source.clone(),
        start: shift_cellref(&r.start, rows, cols)?,
        end,
    })
}

/// Every reference in `expr`, moved by `rows` rows and `cols` columns.
#[must_use]
pub fn shift(expr: &Expr, rows: i64, cols: i64) -> Expr {
    expr.replaced(&|e| match e {
        Expr::Ref(r) => {
            Some(shift_reference(r, rows, cols).map_or(Expr::Error(FormulaError::Ref), Expr::Ref))
        }
        _ => None,
    })
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// A row of any sheet, moved by any distance a sheet has.
    fn moved() -> (Axis, i64) {
        let (index, absolute, delta) = (kani::any(), kani::any(), kani::any());
        kani::assume(index < crate::MAX_ROWS);
        kani::assume((-i64::from(crate::MAX_ROWS)..=i64::from(crate::MAX_ROWS)).contains(&delta));
        (Axis { index, absolute }, delta)
    }

    #[kani::proof]
    fn an_absolute_axis_never_moves_and_a_relative_one_stays_on_the_sheet() {
        let (axis, delta) = moved();
        match shift_axis(axis, delta, crate::MAX_ROWS) {
            Some(to) if axis.absolute => assert_eq!(to, axis),
            Some(to) => {
                assert!(to.index < crate::MAX_ROWS && !to.absolute);
                assert_eq!(i64::from(to.index), i64::from(axis.index) + delta);
            }
            None => {
                let to = i64::from(axis.index) + delta;
                assert!(!axis.absolute && !(0..i64::from(crate::MAX_ROWS)).contains(&to));
            }
        }
    }

    #[kani::proof]
    fn moving_back_undoes_a_move() {
        let (axis, delta) = moved();
        if let Some(to) = shift_axis(axis, delta, crate::MAX_ROWS) {
            assert_eq!(shift_axis(to, -delta, crate::MAX_ROWS), Some(axis));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::formula::parse::parse;

    fn shifted(formula: &str, rows: i64, cols: i64) -> String {
        shift(&parse(formula).unwrap(), rows, cols).to_string()
    }

    #[test]
    fn a_relative_reference_moves_with_the_fill() {
        assert_eq!(shifted("=[.A1]", 1, 0), "[.A2]");
        assert_eq!(shifted("=[.A1]", 0, 1), "[.B1]");
        assert_eq!(shifted("=SUM([.A1:.A2])", 2, 0), "SUM([.A3:.A4])");
    }

    #[test]
    fn an_absolute_axis_does_not_move_but_its_relative_twin_does() {
        assert_eq!(shifted("=[.$A1]", 1, 1), "[.$A2]");
        assert_eq!(shifted("=[.A$1]", 1, 1), "[.B$1]");
        assert_eq!(shifted("=[.$A$1]", 5, 5), "[.$A$1]");
    }

    #[test]
    fn moving_off_the_sheet_becomes_ref_error() {
        assert_eq!(shifted("=[.A1]", -1, 0), "#REF!");
        assert_eq!(shifted("=[.A1]+1", 0, -1), "#REF!+1");
    }
}
