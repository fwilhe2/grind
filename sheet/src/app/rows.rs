// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Inserting and deleting rows (`doc/insert-rows.md`): one structural action that only moves,
//! the clearing a deletion needs before it, and every reference rewritten after it.

use crate::filter::Filter;
use crate::formula::rows::{Edit, moved_in_formula, range};
use crate::model::Span;
use crate::*;

impl App {
    /// `count` empty rows before row `at` of `sheet`, everything below moved down with its row
    /// and every reference to it, on any sheet or in a name, following. One undo step, recalculated.
    /// A sheet holding a checkbox, a conditional format or a chart is refused.
    pub fn insert_rows(&self, sheet: usize, at: u32, count: u32) -> Result<()> {
        self.mutate(|state| {
            let s = movable(&state.doc, sheet)?;
            if count == 0 {
                return Ok(());
            }
            if s.used_rows() > at
                && u64::from(s.used_rows()) + u64::from(count) > u64::from(MAX_ROWS)
            {
                return Err(Error::TooLarge {
                    asked: u64::from(s.used_rows()) + u64::from(count),
                    limit: u64::from(MAX_ROWS),
                });
            }
            let structural = vec![Action::InsertRows {
                sheet,
                at,
                count,
                kinds: Vec::new(),
            }];
            moved(state, sheet, structural, Edit::Insert { at, count })
        })
    }

    /// Rows `at..at + count` of `sheet` taken away, everything below moved up, and every reference
    /// to them `#REF!` or narrowed (`doc/insert-rows.md` §1). One undo step, which brings back the
    /// rows and everything in them. Refused where [`App::insert_rows`] is.
    pub fn delete_rows(&self, sheet: usize, at: u32, count: u32) -> Result<()> {
        self.mutate(|state| {
            let s = movable(&state.doc, sheet)?;
            let last = at.saturating_add(count).min(s.used_rows());
            let (rows, cols) = (u64::from(last.saturating_sub(at)), u64::from(s.used_cols()));
            if rows * cols > MAX_FORMATTED_CELLS {
                return Err(Error::TooLarge {
                    asked: rows * cols,
                    limit: MAX_FORMATTED_CELLS,
                });
            }
            if count == 0 {
                return Ok(());
            }
            let mut structural = Vec::new();
            for row in at..last {
                for col in 0..s.used_cols() {
                    let pos = Pos::new(row, col);
                    if s.formula(pos).is_some() || !s.get(pos).is_empty() {
                        structural.push(Action::SetFormula {
                            sheet,
                            pos,
                            formula: None,
                            value: CellValue::Empty,
                        });
                    }
                    if s.format(pos).is_some() {
                        structural.push(Action::SetFormat {
                            sheet,
                            pos,
                            format: None,
                        });
                    }
                    if s.style(pos).is_some() {
                        structural.push(Action::SetStyle {
                            sheet,
                            pos,
                            style: None,
                        });
                    }
                }
            }
            for (row, _) in s
                .row_heights()
                .filter(|(row, _)| (at..at + count).contains(row))
            {
                structural.push(Action::SetRowHeight {
                    sheet,
                    row,
                    height: None,
                    measured: false,
                });
            }
            for row in s
                .manually_hidden_rows()
                .filter(|row| (at..at + count).contains(row))
            {
                structural.push(Action::SetRowHidden {
                    sheet,
                    row,
                    hidden: false,
                });
            }
            structural.push(Action::RemoveRows { sheet, at, count });
            moved(state, sheet, structural, Edit::Delete { at, count })
        })
    }
}

/// The sheet, when [`Sheet::insert_rows`] moves everything it holds.
fn movable(doc: &Document, sheet: usize) -> Result<&Sheet> {
    let s = doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
    match s.moves_by_row() {
        Some(what) => Err(Error::BadSheet(format!(
            "rows cannot be inserted or deleted yet on a sheet holding {what}"
        ))),
        None => Ok(s),
    }
}

fn doc_merges(doc: &Document, sheet: usize) -> Vec<(Pos, Span)> {
    doc.sheet(sheet).map_or_default(|s| s.merges().collect())
}

/// Apply `structural`, then rewrite every reference to `sheet` for `edit`, then recalculate: one
/// undo entry.
fn moved(state: &mut State, sheet: usize, mut structural: Vec<Action>, edit: Edit) -> Result<()> {
    // Every merge the edit reaches is taken off before the rows move and put back after, moved by
    // the reference rule — except one whose first row is deleted, which ends there.
    let (at, first_gone) = match edit {
        Edit::Insert { at, .. } => (at, None),
        Edit::Delete { at, count } => (at, Some(at..at.saturating_add(count))),
    };
    let mut merged = Vec::new();
    for (anchor, span) in doc_merges(&state.doc, sheet) {
        let end = span.end(anchor);
        if end.row < at {
            continue;
        }
        structural.insert(
            0,
            Action::SetMerge {
                sheet,
                anchor,
                span: None,
            },
        );
        if first_gone
            .as_ref()
            .is_some_and(|gone| gone.contains(&anchor.row))
        {
            continue;
        }
        if let Some((first, last)) = range(anchor.row, end.row, edit) {
            let span = Span {
                cols: span.cols,
                rows: last - first + 1,
            };
            if span.cols > 1 || span.rows > 1 {
                merged.push(Action::SetMerge {
                    sheet,
                    anchor: Pos::new(first, anchor.col),
                    span: Some(span),
                });
            }
        }
    }
    let inverse = state
        .doc
        .apply(Action::Batch(structural))
        .ok_or(Error::NoSuchSheet(sheet))?;
    let doc = &state.doc;
    let edited = doc.sheets[sheet].name.clone();
    let mut rewrites = merged;
    for (index, s) in doc.sheets.iter().enumerate() {
        for (pos, text) in s.formulas() {
            if let Some(formula) = moved_in_formula(text, Some(&s.name), &edited, edit) {
                // Evaluated now, so a reference deleted to `#REF!` is the cell's value rather than
                // an error the recalculation below would refuse to write.
                let value = formula::eval::to_cell(
                    formula::eval::Engine::new(doc)
                        .eval(&formula, formula::eval::Address::new(index, pos)),
                );
                rewrites.push(Action::SetFormula {
                    sheet: index,
                    pos,
                    formula: Some(formula),
                    value,
                });
            }
        }
    }
    if let Some(filter) = doc.sheets[sheet].filter() {
        let filter = range(filter.start.row, filter.end.row, edit).map(|(first, last)| {
            Box::new(Filter {
                start: Pos::new(first, filter.start.col),
                end: Pos::new(last, filter.end.col),
                ..filter.clone()
            })
        });
        rewrites.push(Action::SetFilter { sheet, filter });
    }
    for (name, expression) in &doc.names {
        if let Some(expression) = moved_in_formula(expression, None, &edited, edit) {
            rewrites.push(Action::SetName {
                name: doc.name_spelling(name).to_owned(),
                expression: Some(expression),
            });
        }
    }
    commit_after(state, sheet, vec![inverse], rewrites, RecalcMode::Document)?;
    Ok(())
}
