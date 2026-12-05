// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Sorting a range's rows by its columns (`doc/sort.md`): LibreOffice's order of kinds, the
//! locale's collation, and every moved cell set where it lands, as one undo step.

use std::cmp::Ordering;

use icu_collator::options::{CollatorOptions, Strength};
use icu_collator::{Collator, CollatorBorrowed};

use crate::model::NumberKind;
use crate::*;

/// One column to sort by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The sheet's column, which must lie inside the range.
    pub col: u32,
    pub descending: bool,
}

/// How to sort: the keys in order, the second deciding where the first calls rows equal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub keys: Vec<Key>,
    /// The range's first row stays where it is.
    pub header: bool,
    /// `apple` before `Apple` rather than the two equal.
    pub case_sensitive: bool,
}

/// What one key cell sorts as, in its kind's rank (`doc/sort.md` §1.1).
enum Sorts<'a> {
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

fn sorts_as(value: &CellValue, formula: bool) -> Sorts<'_> {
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
fn compare(a: &Sorts, b: &Sorts, descending: bool, collator: &CollatorBorrowed) -> Ordering {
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
fn collator(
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

impl App {
    /// Sort the rows of `start..=end` on `sheet` by `order`'s keys (`doc/sort.md`). A moved formula
    /// moves as a copy does, and its format, style, date kind and hidden state move with it;
    /// nothing outside the range is rewritten. One undo step, recalculated; answers how many rows
    /// moved. Refused for a key outside the range, a merged cell or a checkbox in it, or more than
    /// [`MAX_FORMATTED_CELLS`] cells.
    pub fn sort(&self, sheet: usize, start: Pos, end: Pos, order: &Order) -> Result<usize> {
        let (start, end) = (
            Pos::new(start.row.min(end.row), start.col.min(end.col)),
            Pos::new(start.row.max(end.row), start.col.max(end.col)),
        );
        // Checks the size, which the cells below are not collected for.
        drop(self.rectangle(start, end)?);
        if let Some(key) = order
            .keys
            .iter()
            .find(|key| !(start.col..=end.col).contains(&key.col))
        {
            return Err(Error::BadSheet(format!(
                "column {} is outside the range sorted",
                formula::lex::column_name(key.col)
            )));
        }
        self.mutate(|state| {
            let doc = &state.doc;
            let s = doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let inside = |pos: Pos| {
                (start.row..=end.row).contains(&pos.row) && (start.col..=end.col).contains(&pos.col)
            };
            let overlaps = |anchor: Pos, span: Span| {
                let last = span.end(anchor);
                anchor.row <= end.row
                    && last.row >= start.row
                    && anchor.col <= end.col
                    && last.col >= start.col
            };
            if s.merges().any(|(anchor, span)| overlaps(anchor, span)) {
                return Err(Error::BadSheet(
                    "a range with merged cells in it cannot be sorted".into(),
                ));
            }
            if s.checkboxes().any(|(pos, _)| inside(pos)) {
                return Err(Error::BadSheet(
                    "a range with a checkbox in it cannot be sorted".into(),
                ));
            }
            let first = start.row + u32::from(order.header);
            if order.keys.is_empty() || first >= end.row {
                return Ok(0);
            }
            let collator = collator(doc.locale.as_ref(), order.case_sensitive);
            let values: Vec<Vec<(CellValue, bool)>> = (first..=end.row)
                .map(|row| {
                    order
                        .keys
                        .iter()
                        .map(|key| {
                            let pos = Pos::new(row, key.col);
                            (s.get(pos), s.formula(pos).is_some())
                        })
                        .collect()
                })
                .collect();
            let mut rows: Vec<usize> = (0..values.len()).collect();
            rows.sort_by(|&a, &b| {
                order
                    .keys
                    .iter()
                    .enumerate()
                    .map(|(k, key)| {
                        let (x, fx) = &values[a][k];
                        let (y, fy) = &values[b][k];
                        compare(
                            &sorts_as(x, *fx),
                            &sorts_as(y, *fy),
                            key.descending,
                            &collator,
                        )
                    })
                    .find(|o| o.is_ne())
                    .unwrap_or(Ordering::Equal)
            });
            let mut edits = Vec::new();
            let mut moved = 0;
            for (index, &from) in rows.iter().enumerate() {
                if index == from {
                    continue;
                }
                moved += 1;
                let to = first + u32::try_from(index).expect("rows of one sheet");
                let from = first + u32::try_from(from).expect("rows of one sheet");
                for col in start.col..=end.col {
                    edits.extend(moved_cell(
                        doc,
                        s,
                        sheet,
                        Pos::new(from, col),
                        Pos::new(to, col),
                    ));
                }
                if s.row_manually_hidden(from) != s.row_manually_hidden(to) {
                    edits.push(Action::SetRowHidden {
                        sheet,
                        row: to,
                        hidden: s.row_manually_hidden(from),
                    });
                }
            }
            commit(state, sheet, edits, RecalcMode::Document)?;
            Ok(moved)
        })
    }
}

/// The actions that make `to` hold what `from` holds, each only where the two differ.
fn moved_cell(doc: &Document, s: &Sheet, sheet: usize, from: Pos, to: Pos) -> Vec<Action> {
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
    out
}
