// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a reference does when rows are inserted or deleted (`doc/insert-rows.md` §1): each end on
//! or after the edit moves, absolute or not, and an end inside deleted rows is clamped to the rows
//! left, or the reference is `#REF!`.

use super::lex::{Axis, CellRef, Reference};
use super::parse::{Expr, intro, parse};
use super::value::FormulaError;
use crate::MAX_ROWS;

/// Rows made or taken away on one sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    /// `count` empty rows before row `at`.
    Insert { at: u32, count: u32 },
    /// Rows `at..at + count`.
    Delete { at: u32, count: u32 },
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
    let again = |e: &Expr| moved(e, own, edited, edit);
    match expr {
        Expr::Ref(r) => match moved_reference(r, own, edited, edit) {
            Some(r) => Expr::Ref(r),
            None => Expr::Error(FormulaError::Ref),
        },
        Expr::Call { name, args } => Expr::Call {
            name: name.clone(),
            args: args.iter().map(again).collect(),
        },
        Expr::Prefix(op, e) => Expr::Prefix(*op, Box::new(again(e))),
        Expr::Postfix(op, e) => Expr::Postfix(*op, Box::new(again(e))),
        Expr::Binary(op, l, r) => Expr::Binary(*op, Box::new(again(l)), Box::new(again(r))),
        Expr::Paren(e) => Expr::Paren(Box::new(again(e))),
        Expr::Number(_) | Expr::Text(_) | Expr::Error(_) | Expr::Name(_) | Expr::Empty => {
            expr.clone()
        }
    }
}

/// One reference after `edit`; `None` when what it named is gone.
fn moved_reference(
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
    let row = |cell: &CellRef, index: u32| CellRef {
        row: cell.row.map(|axis| Axis { index, ..axis }),
        ..cell.clone()
    };
    match (&r.end, r.start.row, r.end.as_ref().and_then(|e| e.row)) {
        // A whole column has no row to move.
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

/// Where row `index` goes; `None` when it is deleted or pushed off the sheet.
pub(crate) fn single(index: u32, edit: Edit) -> Option<u32> {
    match edit {
        Edit::Insert { at, count } if index >= at => {
            index.checked_add(count).filter(|row| *row < MAX_ROWS)
        }
        Edit::Delete { at, count } if index >= at => index
            .checked_sub(count)
            .filter(|_| index >= at.saturating_add(count)),
        _ => Some(index),
    }
}

/// Where a range's first and last rows go: an end inside deleted rows is clamped to the rows left,
/// and `None` when none are. The rule for anything else that spans rows — a filter, a merge.
pub(crate) fn range(first: u32, last: u32, edit: Edit) -> Option<(u32, u32)> {
    match edit {
        Edit::Insert { .. } => Some((
            single(first, edit)?,
            single(last, edit).unwrap_or(MAX_ROWS - 1),
        )),
        Edit::Delete { at, count } => {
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

#[cfg(test)]
mod tests {
    use super::*;

    const INSERT: Edit = Edit::Insert { at: 4, count: 2 };
    const DELETE: Edit = Edit::Delete { at: 4, count: 2 };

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
}
