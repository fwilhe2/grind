// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Renaming a sheet in the formulas that name it, and renaming or inlining a named expression on
//! the same walk (`doc/dsl.md` §6.5).
//!
//! [`shift`](super::shift) is the sibling, which moves a reference to another cell. Both are AST
//! rewrites re-serialised by the printer, because a textual substitution is wrong both ways:
//! `Sales` appears inside `SalesTax` and `"Sales"`, and a name that needs quoting is spelled
//! differently after (`[$'Old Sheet'.A1]` → `[$New.A1]`). Each returns an `Action`, so a rename is
//! one Ctrl+Z.

use super::lex::{CellRef, Reference};
use super::parse::{Expr, intro, parse};

/// Whether this reference's own sheet locator names `from` — §5.11's case-insensitive match,
/// which is how the evaluator resolves one ([`super::eval::Engine::area`]).
fn names(cell: &CellRef, from: &str) -> bool {
    cell.sheet
        .as_deref()
        .is_some_and(|sheet| sheet.eq_ignore_ascii_case(from))
}

fn rename_cellref(cell: &CellRef, from: &str, to: &str) -> CellRef {
    if names(cell, from) {
        CellRef {
            sheet: Some(to.to_owned()),
            ..cell.clone()
        }
    } else {
        cell.clone()
    }
}

/// One reference with `from` renamed to `to`. Public for a chart, which holds its ranges as
/// address strings (`chart::Series::values`).
#[must_use]
pub(crate) fn rename_in_reference(r: &Reference, from: &str, to: &str) -> Reference {
    Reference {
        // An external document's sheets are not this document's, so a reference into one is
        // left exactly as it is (§5.8 Source) — the same line `Engine::area` draws.
        source: r.source.clone(),
        start: if r.source.is_some() {
            r.start.clone()
        } else {
            rename_cellref(&r.start, from, to)
        },
        end: r.end.as_ref().map(|end| {
            if r.source.is_some() {
                end.clone()
            } else {
                rename_cellref(end, from, to)
            }
        }),
    }
}

/// Every reference in `expr` that names `from`, pointed at `to` instead.
#[must_use]
pub fn rename(expr: &Expr, from: &str, to: &str) -> Expr {
    map_references(expr, &|r| rename_in_reference(r, from, to))
}

/// `expr` with every reference passed through `f`. A named expression is a name, not a reference:
/// what it stands for is stored apart (`Document::names`) and rewritten there.
fn map_references(expr: &Expr, f: &impl Fn(&Reference) -> Reference) -> Expr {
    let again = |e: &Expr| map_references(e, f);
    match expr {
        Expr::Ref(r) => Expr::Ref(f(r)),
        Expr::Call { name, args } => Expr::Call {
            name: name.clone(),
            args: args.iter().map(again).collect(),
        },
        Expr::Array(rows) => Expr::Array(
            rows.iter()
                .map(|row| row.iter().map(again).collect())
                .collect(),
        ),
        Expr::Prefix(op, e) => Expr::Prefix(*op, Box::new(again(e))),
        Expr::Postfix(op, e) => Expr::Postfix(*op, Box::new(again(e))),
        Expr::Binary(op, l, r) => Expr::Binary(*op, Box::new(again(l)), Box::new(again(r))),
        Expr::Paren(e) => Expr::Paren(Box::new(again(e))),
        Expr::Number(_) | Expr::Text(_) | Expr::Error(_) | Expr::Name(_) | Expr::Empty => {
            expr.clone()
        }
    }
}

/// One stored formula on sheet `own` whose range across sheets ends on sheet `gone`, that end
/// moved one sheet towards the other, as the oracle narrows one when an end sheet is deleted
/// (`doc/ods-format.md` §4.3). `order` is the sheets' names before `gone` goes. `None` when
/// nothing changed; a reference to `gone` alone is left as it is.
#[must_use]
pub(crate) fn narrow_in_formula(
    formula: &str,
    own: usize,
    gone: usize,
    order: &[&str],
) -> Option<String> {
    let index = |cell: &CellRef| match &cell.sheet {
        None => Some(own),
        Some(name) => order.iter().position(|s| s.eq_ignore_ascii_case(name)),
    };
    let narrow = |r: &Reference| -> Reference {
        let Some(end) = r.end.as_ref().filter(|_| r.source.is_none()) else {
            return r.clone();
        };
        let (Some(first), Some(last)) = (index(&r.start), index(end)) else {
            return r.clone();
        };
        let other = match (first == gone, last == gone) {
            (true, false) => last,
            (false, true) => first,
            _ => return r.clone(),
        };
        let inward = if gone < other { gone + 1 } else { gone - 1 };
        let moved = |cell: &CellRef| CellRef {
            sheet: Some(order[inward].to_owned()),
            ..cell.clone()
        };
        let mut narrowed = r.clone();
        if first == gone {
            narrowed.start = moved(&r.start);
        } else {
            narrowed.end = Some(moved(end));
        }
        narrowed
    };
    let expr = parse(formula).ok()?;
    let narrowed = map_references(&expr, &narrow);
    (narrowed != expr).then(|| format!("{}{narrowed}", intro(formula)))
}

/// One stored formula with `from` renamed to `to`, or `None` when nothing changed — including when
/// the formula does not parse, since rewriting text nobody understood corrupts documents. The
/// intro (`of:=`) is kept (R6).
#[must_use]
pub(crate) fn rename_in_formula(formula: &str, from: &str, to: &str) -> Option<String> {
    let expr = parse(formula).ok()?;
    let renamed = rename(&expr, from, to);
    if renamed == expr {
        return None;
    }
    let rewritten = format!("{}{renamed}", intro(formula));
    (rewritten != formula).then_some(rewritten)
}

/// Every use of the named expression `from` in `expr`, spelled `to` instead (§5.11), as an AST
/// substitution: `rate` inside `rate_2`, inside `"rate"` or as `RATE(…)` is left alone. Names
/// match case-insensitively; the new spelling is `to` exactly.
#[must_use]
pub fn rename_name(expr: &Expr, from: &str, to: &str) -> Expr {
    substitute_name(expr, from, &Expr::Name(to.to_owned()))
}

/// Every use of the named expression `name` in `expr`, replaced by the tree `with` — the walk
/// under [`rename_name`] and [`inline_name`]. The printer adds brackets by precedence, so `rate*2`
/// with `rate` as `0.2+[.A1]` prints `(0.2+[.A1])*2`.
fn substitute_name(expr: &Expr, name: &str, with: &Expr) -> Expr {
    match expr {
        Expr::Name(n) if n.eq_ignore_ascii_case(name) => with.clone(),
        Expr::Call { name: f, args } => Expr::Call {
            name: f.clone(),
            args: args
                .iter()
                .map(|a| substitute_name(a, name, with))
                .collect(),
        },
        Expr::Array(rows) => Expr::Array(
            rows.iter()
                .map(|row| row.iter().map(|a| substitute_name(a, name, with)).collect())
                .collect(),
        ),
        Expr::Prefix(op, e) => Expr::Prefix(*op, Box::new(substitute_name(e, name, with))),
        Expr::Postfix(op, e) => Expr::Postfix(*op, Box::new(substitute_name(e, name, with))),
        Expr::Binary(op, l, r) => Expr::Binary(
            *op,
            Box::new(substitute_name(l, name, with)),
            Box::new(substitute_name(r, name, with)),
        ),
        Expr::Paren(e) => Expr::Paren(Box::new(substitute_name(e, name, with))),
        Expr::Name(_)
        | Expr::Ref(_)
        | Expr::Number(_)
        | Expr::Text(_)
        | Expr::Error(_)
        | Expr::Empty => expr.clone(),
    }
}

/// Whether `expr` uses the named expression `name` anywhere; a name that mentions itself cannot be
/// inlined.
#[must_use]
pub(crate) fn uses_name(expr: &Expr, name: &str) -> bool {
    substitute_name(expr, name, &Expr::Empty) != *expr
}

/// Every use of the named expression `name` in `expr`, written out as its `definition`. A name
/// evaluates its definition at the using cell (`Engine::named`), so a sheetless `[.A1]` in a
/// definition means the same inlined.
#[must_use]
pub fn inline_name(expr: &Expr, name: &str, definition: &Expr) -> Expr {
    substitute_name(expr, name, definition)
}

/// [`inline_name`] over one stored formula, keeping its intro, or `None` when it does not use the
/// name or does not parse — which a caller must tell apart before deleting the definition.
#[must_use]
pub(crate) fn inline_name_in_formula(
    formula: &str,
    name: &str,
    definition: &Expr,
) -> Option<String> {
    let expr = parse(formula).ok()?;
    let inlined = inline_name(&expr, name, definition);
    if inlined == expr {
        return None;
    }
    Some(format!("{}{inlined}", intro(formula)))
}

/// [`rename_in_formula`] for a named expression: one stored formula with the name `from`
/// spelled `to`, or `None` when nothing changed or the formula does not parse.
#[must_use]
pub(crate) fn rename_name_in_formula(formula: &str, from: &str, to: &str) -> Option<String> {
    let expr = parse(formula).ok()?;
    let renamed = rename_name(&expr, from, to);
    if renamed == expr {
        return None;
    }
    let rewritten = format!("{}{renamed}", intro(formula));
    (rewritten != formula).then_some(rewritten)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the name node moves: not a longer name that starts with it, not a string holding
    /// it, not a function spelled the same way — and the match ignores case, as §5.11 does.
    #[test]
    fn a_name_is_renamed_where_it_is_a_name_and_nowhere_else() {
        assert_eq!(
            rename_name_in_formula("=rate*[.B2]+rate_2", "rate", "tax_rate").as_deref(),
            Some("=tax_rate*[.B2]+rate_2")
        );
        assert_eq!(
            rename_name_in_formula("=SUM(Budgeted)/COUNT(budgeted)", "budgeted", "planned")
                .as_deref(),
            Some("=SUM(planned)/COUNT(planned)")
        );
        assert_eq!(
            rename_name_in_formula(r#"="rate"&RATE(1;2;3)"#, "rate", "x"),
            None
        );
        assert_eq!(
            rename_name_in_formula("of:=rate+1", "rate", "vat").as_deref(),
            Some("of:=vat+1"),
            "the intro is kept"
        );
        assert_eq!(
            rename_name_in_formula("=SUM(", "rate", "x"),
            None,
            "unparseable: left alone"
        );
    }

    fn renamed(formula: &str, from: &str, to: &str) -> Option<String> {
        rename_in_formula(formula, from, to)
    }

    #[test]
    fn a_reference_follows_the_sheet_it_names() {
        assert_eq!(
            renamed("of:=SUM([Data.A1:.A9])", "Data", "Figures").as_deref(),
            Some("of:=SUM([Figures.A1:.A9])")
        );
        // Both ends, when they really are two sheets.
        assert_eq!(
            renamed("=[Data.A1]+[Other.A1]", "Other", "Third").as_deref(),
            Some("=[Data.A1]+[Third.A1]")
        );
        // Every corner of the AST is walked, not just the top.
        assert_eq!(
            renamed("=IF([Data.A1]>0;-([Data.B1]%);\"Data\")", "Data", "D").as_deref(),
            Some("=IF([D.A1]>0;-([D.B1]%);\"Data\")"),
            "a string that happens to spell the name is text, not a reference"
        );
    }

    #[test]
    fn the_match_is_case_insensitive_and_the_new_spelling_is_the_one_given() {
        assert_eq!(
            renamed("=[dATA.A1]", "Data", "Figures").as_deref(),
            Some("=[Figures.A1]"),
            "§5.11 matches names case-insensitively, so the evaluator's answer is the rule"
        );
    }

    #[test]
    fn a_name_that_needs_quoting_is_quoted_and_one_that_does_not_is_not() {
        assert_eq!(
            renamed("=[$'Old Sheet'.$A$1]", "Old Sheet", "New").as_deref(),
            Some("=[$New.$A$1]"),
            "the absolute marker and the absolute axes survive; only the name changes"
        );
        let quoted = renamed("=[Data.A1]", "Data", "New Sheet").expect("it changed");
        assert_eq!(
            quoted, "=['New Sheet'.A1]",
            "a name with a space in it comes back quoted — which is why this is not a textual \
             substitution — and the `$` is the reference's own absoluteness, not the quoting"
        );
        // And what comes out reads back in, which is the property that makes a rewrite safe.
        assert_eq!(
            parse(&quoted).expect("the rewrite parses").to_string(),
            "['New Sheet'.A1]"
        );
    }

    #[test]
    fn nothing_is_rewritten_that_did_not_change() {
        assert_eq!(
            renamed("=[.A1]+1", "Data", "Figures"),
            None,
            "no sheet named"
        );
        assert_eq!(renamed("=[Other.A1]", "Data", "Figures"), None);
        // A formula this build cannot parse is left exactly as it is: rewriting text nobody
        // understood is how a refactoring corrupts a document.
        assert_eq!(renamed("=SUM(", "Data", "Figures"), None);
        assert_eq!(
            renamed("=BESSELJ([Data.A1];1)", "Data", "D").as_deref(),
            Some("=BESSELJ([D.A1];1)"),
            "an unimplemented *function* still parses, so its references are still rewritten"
        );
    }

    #[test]
    fn an_external_documents_sheet_is_not_this_documents_sheet() {
        assert_eq!(
            renamed("=['file:///other.ods'#Data.A1]", "Data", "Figures"),
            None,
            "§5.8: a reference into a document that is not open names somebody else's sheet"
        );
    }

    fn inlined(formula: &str, name: &str, definition: &str) -> Option<String> {
        inline_name_in_formula(formula, name, &parse(definition).unwrap())
    }

    /// The definition goes where the name was, bracketed by the printer only where precedence
    /// needs it — and, like a rename, only the name node: not `rate_2`, not `"rate"`, not
    /// `RATE(…)`.
    #[test]
    fn a_name_is_inlined_where_it_is_a_name_and_bracketed_only_where_it_must_be() {
        assert_eq!(
            inlined("=rate*2+RATE(1;2;3)+rate_2&\"rate\"", "Rate", "0.2+[.A1]").as_deref(),
            Some("=(0.2+[.A1])*2+RATE(1;2;3)+rate_2&\"rate\"")
        );
        assert_eq!(
            inlined("=SUM(budgeted)", "budgeted", "[$Budget.$B$2:.$B$7]").as_deref(),
            Some("=SUM([$Budget.$B$2:.$B$7])")
        );
        assert_eq!(
            inlined("of:=1+rate", "rate", "[.A1]*2").as_deref(),
            Some("of:=1+[.A1]*2"),
            "the intro is kept, and a tighter definition needs no brackets"
        );
        assert_eq!(inlined("=1+other", "rate", "2"), None);
        assert_eq!(
            inlined("=1+", "rate", "2"),
            None,
            "a formula that does not parse"
        );
    }

    #[test]
    fn a_definition_that_uses_its_own_name_is_found() {
        assert!(uses_name(&parse("1+RATE_x*2").unwrap(), "rate_x"));
        assert!(!uses_name(&parse("RATE(1;2;3)+\"rate\"").unwrap(), "rate"));
    }
}
