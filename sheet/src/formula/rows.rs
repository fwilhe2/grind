// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a reference does when rows or columns are inserted or deleted (`doc/insert-rows.md` §1):
//! each end on or after the edit moves, absolute or not, and an end inside deleted lines is clamped
//! to the lines left, or the reference is `#REF!`.

use super::lex::{Axis, CellRef, Reference};
use super::parse::{Expr, intro, parse};
use super::value::FormulaError;
use crate::{MAX_COLS, MAX_ROWS};

/// Rows or columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Row,
    Col,
}

/// Lines made or taken away on one sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    /// `count` empty lines before line `at`.
    Insert { line: Line, at: u32, count: u32 },
    /// Lines `at..at + count`.
    Delete { line: Line, at: u32, count: u32 },
}

impl Edit {
    pub(crate) fn line(self) -> Line {
        match self {
            Edit::Insert { line, .. } | Edit::Delete { line, .. } => line,
        }
    }

    /// One past the last line the sheet has.
    fn limit(self) -> u32 {
        match self.line() {
            Line::Row => MAX_ROWS,
            Line::Col => MAX_COLS,
        }
    }
}

/// `formula`, written on sheet `own` (`None` for a named expression, whose unqualified
/// references name no sheet), with its references to `edited` moved by `edit`. `None` when nothing
/// changes or the formula does not parse, since rewriting text nobody understood corrupts it.
pub(crate) fn moved_in_formula(
    formula: &str,
    own: Option<&str>,
    edited: &str,
    edit: Edit,
) -> Option<String> {
    let expr = parse(formula).ok()?;
    let moved = moved(&expr, own, edited, edit);
    if moved == expr {
        return None;
    }
    let rewritten = format!("{}{moved}", intro(formula));
    (rewritten != formula).then_some(rewritten)
}

/// [`moved_in_formula`] over a parsed formula.
pub(crate) fn moved(expr: &Expr, own: Option<&str>, edited: &str, edit: Edit) -> Expr {
    expr.replaced(&|e| match e {
        Expr::Ref(r) => Some(
            moved_reference(r, own, edited, edit).map_or(Expr::Error(FormulaError::Ref), Expr::Ref),
        ),
        _ => None,
    })
}

/// One reference after `edit`; `None` when what it named is gone.
pub(crate) fn moved_reference(
    r: &Reference,
    own: Option<&str>,
    edited: &str,
    edit: Edit,
) -> Option<Reference> {
    // An external document's sheets are not this document's (§5.8 Source).
    if r.source.is_some() {
        return Some(r.clone());
    }
    fn sheet<'a>(cell: &'a CellRef, own: Option<&'a str>) -> Option<&'a str> {
        cell.sheet.as_deref().or(own)
    }
    let start = sheet(&r.start, own);
    let on_edited = start.is_some_and(|s| s.eq_ignore_ascii_case(edited));
    // A cuboid across sheets is left as it is.
    let flat = r.end.as_ref().is_none_or(|end| {
        end.sheet.is_none()
            || sheet(end, own)
                .zip(start)
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    });
    if !on_edited || !flat {
        return Some(r.clone());
    }
    let axis = |cell: &CellRef| match edit.line() {
        Line::Row => cell.row,
        Line::Col => cell.col,
    };
    let row = |cell: &CellRef, index: u32| {
        let mut cell = cell.clone();
        let moved = |axis: Option<Axis>| axis.map(|axis| Axis { index, ..axis });
        match edit.line() {
            Line::Row => cell.row = moved(cell.row),
            Line::Col => cell.col = moved(cell.col),
        }
        cell
    };
    match (&r.end, axis(&r.start), r.end.as_ref().and_then(axis)) {
        // A whole column has no row to move, and a whole row no column.
        (_, None, _) | (Some(_), _, None) => Some(r.clone()),
        (None, Some(axis), _) => {
            let index = single(axis.index, edit)?;
            Some(Reference {
                start: row(&r.start, index),
                ..r.clone()
            })
        }
        (Some(end), Some(first), Some(last)) => {
            let (first, last) = range(first.index, last.index, edit)?;
            Some(Reference {
                start: row(&r.start, first),
                end: Some(row(end, last)),
                ..r.clone()
            })
        }
    }
}

/// Where line `index` goes; `None` when it is deleted or pushed off the sheet.
pub(crate) fn single(index: u32, edit: Edit) -> Option<u32> {
    match edit {
        Edit::Insert { at, count, .. } if index >= at => {
            index.checked_add(count).filter(|line| *line < edit.limit())
        }
        Edit::Delete { at, count, .. } if index >= at => index
            .checked_sub(count)
            .filter(|_| index >= at.saturating_add(count)),
        _ => Some(index),
    }
}

/// Where a range's first and last lines go: an end inside deleted lines is clamped to the lines
/// left, and `None` when none are. The rule for anything else that spans lines — a filter, a merge.
pub(crate) fn range(first: u32, last: u32, edit: Edit) -> Option<(u32, u32)> {
    match edit {
        Edit::Insert { .. } => Some((
            single(first, edit)?,
            single(last, edit).unwrap_or(edit.limit() - 1),
        )),
        Edit::Delete { at, count, .. } => {
            let after = at.saturating_add(count);
            let first = match first {
                row if row < at => row,
                row if row < after => at,
                row => row - count,
            };
            let last = match last {
                row if row < at => row,
                row if row < after => at.checked_sub(1)?,
                row => row - count,
            };
            (first <= last).then_some((first, last))
        }
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// `count` lines made anywhere on a sheet, and the same lines taken away.
    fn made_and_gone() -> (Edit, Edit) {
        let line = if kani::any() { Line::Row } else { Line::Col };
        let (at, count) = (kani::any(), kani::any());
        let edit = Edit::Insert { line, at, count };
        kani::assume(at < edit.limit() && count <= edit.limit());
        (edit, Edit::Delete { line, at, count })
    }

    fn on_sheet(edit: Edit) -> u32 {
        let index = kani::any();
        kani::assume(index < edit.limit());
        index
    }

    #[kani::proof]
    fn a_cell_is_where_it_was_once_the_lines_made_are_gone() {
        let (made, gone) = made_and_gone();
        let index = on_sheet(made);
        if let Some(moved) = single(index, made) {
            assert!(moved < made.limit());
            assert_eq!(single(moved, gone), Some(index));
        }
    }

    #[kani::proof]
    fn a_range_is_where_it_was_once_the_lines_made_are_gone() {
        let (made, gone) = made_and_gone();
        let (first, last) = (on_sheet(made), on_sheet(made));
        kani::assume(first <= last);
        // A range pushed over the sheet's end is cut off there.
        if single(last, made).is_some() {
            let (a, b) = range(first, last, made).expect("its end is still on the sheet");
            assert!(a <= b);
            assert_eq!(range(a, b, gone), Some((first, last)));
        }
    }

    #[kani::proof]
    fn a_range_after_an_edit_is_in_order_and_on_the_sheet() {
        let (made, gone) = made_and_gone();
        let edit = if kani::any() { made } else { gone };
        let (first, last) = (on_sheet(edit), on_sheet(edit));
        kani::assume(first <= last);
        if let Some((a, b)) = range(first, last, edit) {
            assert!(a <= b && b < edit.limit());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSERT: Edit = Edit::Insert {
        line: Line::Row,
        at: 4,
        count: 2,
    };
    const DELETE: Edit = Edit::Delete {
        line: Line::Row,
        at: 4,
        count: 2,
    };

    /// The formula on Sheet1, after `edit` to Sheet1; the formula itself when nothing changes.
    fn on_sheet1(formula: &str, edit: Edit) -> String {
        moved_in_formula(formula, Some("Sheet1"), "Sheet1", edit)
            .unwrap_or_else(|| formula.to_owned())
    }

    /// `doc/insert-rows.md` §1's table, row for row.
    #[test]
    fn the_measured_table() {
        for (before, inserted, deleted) in [
            ("=[.A5]", "=[.A7]", "=#REF!"),
            ("=SUM([.A1:.A10])", "=SUM([.A1:.A12])", "=SUM([.A1:.A8])"),
            ("=[.$A$7]", "=[.$A$9]", "=[.$A$5]"),
            ("=SUM([.A3:.A4])", "=SUM([.A3:.A4])", "=SUM([.A3:.A4])"),
            ("=SUM([.A5:.A6])", "=SUM([.A7:.A8])", "=SUM(#REF!)"),
            ("=SUM([.A4:.A6])", "=SUM([.A4:.A8])", "=SUM([.A4:.A4])"),
            ("=SUM([.A5:.A7])", "=SUM([.A7:.A9])", "=SUM([.A5:.A5])"),
            ("=SUM([.A6:.A8])", "=SUM([.A8:.A10])", "=SUM([.A5:.A6])"),
            ("=SUM([.A:.A])", "=SUM([.A:.A])", "=SUM([.A:.A])"),
            ("=SUM([.5:.6])", "=SUM([.7:.8])", "=SUM(#REF!)"),
            ("=SUM([.A11:.A12])", "=SUM([.A13:.A14])", "=SUM([.A9:.A10])"),
            (
                "=SUM([.$A$5:.$A$9])",
                "=SUM([.$A$7:.$A$11])",
                "=SUM([.$A$5:.$A$7])",
            ),
            ("=[.A$5]+[.$A6]", "=[.A$7]+[.$A8]", "=#REF!+#REF!"),
        ] {
            assert_eq!(on_sheet1(before, INSERT), inserted, "insert: {before}");
            assert_eq!(on_sheet1(before, DELETE), deleted, "delete: {before}");
        }
    }

    /// Another sheet's reference to the edited one moves; its references to itself do not.
    #[test]
    fn only_references_to_the_edited_sheet_move() {
        let on_sheet2 = |formula: &str| moved_in_formula(formula, Some("Sheet2"), "Sheet1", INSERT);
        assert_eq!(on_sheet2("=[Sheet1.A6]").as_deref(), Some("=[Sheet1.A8]"));
        assert_eq!(
            on_sheet2("=SUM([Sheet1.A4:.A6])").as_deref(),
            Some("=SUM([Sheet1.A4:.A8])")
        );
        assert_eq!(on_sheet2("=[.A6]"), None);
        // A named expression's unqualified reference names no sheet, so it stays.
        let name = |text: &str| moved_in_formula(text, None, "Sheet1", INSERT);
        assert_eq!(
            name("[$Sheet1.$A$4:.$A$6]").as_deref(),
            Some("[$Sheet1.$A$4:.$A$8]")
        );
        assert_eq!(name("[.A6]"), None);
    }

    /// Columns follow the same rule sideways (`doc/insert-rows.md` §1, measured).
    #[test]
    fn columns_are_the_same_rule_sideways() {
        let insert = Edit::Insert {
            line: Line::Col,
            at: 4,
            count: 2,
        };
        let delete = Edit::Delete {
            line: Line::Col,
            at: 4,
            count: 2,
        };
        for (before, inserted, deleted) in [
            ("=[.E1]", "=[.G1]", "=#REF!"),
            ("=SUM([.A1:.J1])", "=SUM([.A1:.L1])", "=SUM([.A1:.H1])"),
            ("=[.$G$1]", "=[.$I$1]", "=[.$E$1]"),
            ("=SUM([.C1:.D1])", "=SUM([.C1:.D1])", "=SUM([.C1:.D1])"),
            ("=SUM([.E1:.F1])", "=SUM([.G1:.H1])", "=SUM(#REF!)"),
            ("=SUM([.D1:.F1])", "=SUM([.D1:.H1])", "=SUM([.D1:.D1])"),
            ("=SUM([.1:.1])", "=SUM([.1:.1])", "=SUM([.1:.1])"),
            ("=SUM([.E:.F])", "=SUM([.G:.H])", "=SUM(#REF!)"),
            (
                "=SUM([.$E$1:.$I$1])",
                "=SUM([.$G$1:.$K$1])",
                "=SUM([.$E$1:.$G$1])",
            ),
        ] {
            assert_eq!(on_sheet1(before, insert), inserted, "insert: {before}");
            assert_eq!(on_sheet1(before, delete), deleted, "delete: {before}");
        }
    }
}
