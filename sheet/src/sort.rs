// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Sorting a range's rows by its columns (`doc/sort.md`): LibreOffice's order of kinds and the
//! locale's collation. [`App::sort`](crate::App::sort) applies it.

use std::cmp::Ordering;

use icu_collator::options::{CollatorOptions, Strength};
use icu_collator::{Collator, CollatorBorrowed};

use crate::model::NumberKind;
use crate::{Action, CellValue, Document, Pos, Sheet, formula, is_error};

/// One column to sort by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortKey {
    /// The sheet's column, which must lie inside the range.
    pub col: u32,
    pub descending: bool,
}

/// How to sort: the keys in order, the second deciding where the first calls rows equal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SortOrder {
    pub keys: Vec<SortKey>,
    /// Whether the range's first row stays where it is; `None` to guess (`doc/sort.md` §2.4).
    pub header: Option<bool>,
    /// `apple` before `Apple` rather than the two equal.
    pub case_sensitive: bool,
}

/// Whether `start..=end`'s first row reads as a header: a filter's range, whose first row holds
/// its buttons, or a row of text over rows where something is not text.
pub(crate) fn has_header(s: &Sheet, start: Pos, end: Pos) -> bool {
    if s.filter()
        .is_some_and(|f| f.start == start && f.contains_header)
    {
        return true;
    }
    let text = |pos: Pos| matches!(s.get(pos), CellValue::Text(_)) && s.formula(pos).is_none();
    let cols = start.col..=end.col;
    cols.clone().any(|col| text(Pos::new(start.row, col)))
        && cols
            .clone()
            .all(|col| s.get(Pos::new(start.row, col)).is_empty() || text(Pos::new(start.row, col)))
        && (start.row..=end.row).any(|row| {
            cols.clone().any(|col| {
                let pos = Pos::new(row, col);
                !s.get(pos).is_empty() && !text(pos)
            })
        })
}

/// What one key cell sorts as, in its kind's rank (`doc/sort.md` §1.1).
pub(crate) enum Sorts<'a> {
    Number(f64),
    Text(&'a str),
    Error,
    Empty,
}

impl Sorts<'_> {
    fn rank(&self) -> u8 {
        match self {
            Sorts::Number(_) => 0,
            Sorts::Text(_) => 1,
            Sorts::Error => 2,
            Sorts::Empty => 3,
        }
    }
}

pub(crate) fn sorts_as(value: &CellValue, formula: bool) -> Sorts<'_> {
    match value {
        CellValue::Empty => Sorts::Empty,
        CellValue::Number(n) => Sorts::Number(*n),
        CellValue::Bool(b) => Sorts::Number(f64::from(u8::from(*b))),
        CellValue::Text(_) if formula && is_error(value) => Sorts::Error,
        CellValue::Text(t) => Sorts::Text(t),
    }
}

/// `a` against `b` for one key: empty cells last either way, everything else reversed when
/// descending.
pub(crate) fn compare(
    a: &Sorts,
    b: &Sorts,
    descending: bool,
    collator: &CollatorBorrowed,
) -> Ordering {
    let order = match (a, b) {
        (Sorts::Empty, Sorts::Empty) => return Ordering::Equal,
        (Sorts::Empty, _) => return Ordering::Greater,
        (_, Sorts::Empty) => return Ordering::Less,
        (Sorts::Number(x), Sorts::Number(y)) => x.total_cmp(y),
        (Sorts::Text(x), Sorts::Text(y)) => collator.compare(x, y),
        _ => a.rank().cmp(&b.rank()),
    };
    if descending { order.reverse() } else { order }
}

/// The locale's collator; root collation for a locale ICU does not read, or none.
pub(crate) fn collator(
    locale: Option<&grind_core::locale::Locale>,
    case_sensitive: bool,
) -> CollatorBorrowed<'static> {
    let mut options = CollatorOptions::default();
    options.strength = Some(if case_sensitive {
        Strength::Tertiary
    } else {
        Strength::Secondary
    });
    let tag = locale.map(grind_core::locale::Locale::tag);
    let parsed = tag
        .as_deref()
        .and_then(|tag| icu_locale_core::Locale::try_from_str(tag).ok());
    parsed
        .and_then(|locale| Collator::try_new((&locale).into(), options).ok())
        .unwrap_or_else(|| {
            Collator::try_new(icu_collator::CollatorPreferences::default(), options)
                .expect("the root collation is compiled in")
        })
}

/// The actions that make `to` hold what `from` holds, each only where the two differ.
pub(crate) fn moved_cell(
    doc: &Document,
    s: &Sheet,
    sheet: usize,
    from: Pos,
    to: Pos,
) -> Vec<Action> {
    let mut out = Vec::new();
    let formula = s.formula(from).map(|text| {
        formula::parse::parse(text).map_or_else(
            |_| text.to_owned(),
            |expr| {
                let rows = i64::from(to.row) - i64::from(from.row);
                format!("={}", formula::shift::shift(&expr, rows, 0))
            },
        )
    });
    let value = match &formula {
        Some(text) => formula::eval::to_cell(
            formula::eval::Engine::new(doc).eval(text, formula::eval::Address::new(sheet, to)),
        ),
        None => s.get(from),
    };
    if formula.as_deref() != s.formula(to) || value != s.get(to) {
        out.push(Action::SetFormula {
            sheet,
            pos: to,
            formula,
            value,
        });
    }
    if s.format(from) != s.format(to) {
        out.push(Action::SetFormat {
            sheet,
            pos: to,
            format: s.format(from).cloned().map(Box::new),
        });
    }
    if s.style(from) != s.style(to) {
        out.push(Action::SetStyle {
            sheet,
            pos: to,
            style: s.style(from).cloned().map(Box::new),
        });
    }
    let kind: Option<NumberKind> = s.kind(from);
    if kind != s.kind(to) {
        out.push(Action::SetKind {
            sheet,
            pos: to,
            kind,
        });
    }
    if s.links_at(from) != s.links_at(to) || !s.links_at(from).is_empty() {
        out.push(Action::SetLinks {
            sheet,
            pos: to,
            links: s.links_at(from).to_vec(),
        });
    }
    if s.comment(from) != s.comment(to) {
        out.push(Action::SetComment {
            sheet,
            pos: to,
            comment: s.comment(from).cloned().map(std::sync::Arc::new),
        });
    }
    out
}
