// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Inserting and deleting rows and columns (`doc/insert-rows.md`): one structural action that only
//! moves, the clearing a deletion needs before it, and every reference rewritten after it.

use crate::filter::Filter;
use crate::formula::rows::{Edit, Line, moved_in_formula, range, single};
use crate::model::Span;
use crate::*;

impl App {
    /// `count` empty rows before row `at` of `sheet`, everything below moved down with its row
    /// and every reference to it, on any sheet or in a name, following. One undo step, recalculated.
    /// A sheet holding a checkbox or a chart is refused.
    pub fn insert_rows(&self, sheet: usize, at: u32, count: u32) -> Result<()> {
        self.insert_lines(sheet, Line::Row, at, count)
    }

    /// Rows `at..at + count` of `sheet` taken away, everything below moved up, and every reference
    /// to them `#REF!` or narrowed (`doc/insert-rows.md` §1). One undo step, which brings back the
    /// rows and everything in them. Refused where [`App::insert_rows`] is.
    pub fn delete_rows(&self, sheet: usize, at: u32, count: u32) -> Result<()> {
        self.delete_lines(sheet, Line::Row, at, count)
    }

    /// [`App::insert_rows`] for columns: `count` empty columns before column `at`.
    pub fn insert_cols(&self, sheet: usize, at: u32, count: u32) -> Result<()> {
        self.insert_lines(sheet, Line::Col, at, count)
    }

    /// [`App::delete_rows`] for columns: columns `at..at + count` taken away.
    pub fn delete_cols(&self, sheet: usize, at: u32, count: u32) -> Result<()> {
        self.delete_lines(sheet, Line::Col, at, count)
    }

    fn insert_lines(&self, sheet: usize, line: Line, at: u32, count: u32) -> Result<()> {
        self.mutate(|state| {
            let s = movable(&state.doc, sheet)?;
            if count == 0 {
                return Ok(());
            }
            let (used, limit) = match line {
                Line::Row => (s.used_rows(), MAX_ROWS),
                Line::Col => (s.used_cols(), MAX_COLS),
            };
            if used > at && u64::from(used) + u64::from(count) > u64::from(limit) {
                return Err(Error::TooLarge {
                    asked: u64::from(used) + u64::from(count),
                    limit: u64::from(limit),
                });
            }
            let kinds = Vec::new();
            let structural = vec![match line {
                Line::Row => Action::InsertRows {
                    sheet,
                    at,
                    count,
                    kinds,
                },
                Line::Col => Action::InsertCols {
                    sheet,
                    at,
                    count,
                    kinds,
                },
            }];
            moved(state, sheet, structural, Edit::Insert { line, at, count })
        })
    }

    fn delete_lines(&self, sheet: usize, line: Line, at: u32, count: u32) -> Result<()> {
        self.mutate(|state| {
            let s = movable(&state.doc, sheet)?;
            let (used, across) = match line {
                Line::Row => (s.used_rows(), s.used_cols()),
                Line::Col => (s.used_cols(), s.used_rows()),
            };
            let last = at.saturating_add(count).min(used);
            let cells = u64::from(last.saturating_sub(at)) * u64::from(across);
            if cells > MAX_FORMATTED_CELLS {
                return Err(Error::TooLarge {
                    asked: cells,
                    limit: MAX_FORMATTED_CELLS,
                });
            }
            if count == 0 {
                return Ok(());
            }
            let mut structural = Vec::new();
            for index in at..last {
                for other in 0..across {
                    let pos = match line {
                        Line::Row => Pos::new(index, other),
                        Line::Col => Pos::new(other, index),
                    };
                    structural.extend(cleared(s, sheet, pos));
                }
            }
            let gone = |index: &u32| (at..at.saturating_add(count)).contains(index);
            match line {
                Line::Row => {
                    for (row, _) in s.row_heights().filter(|(row, _)| gone(row)) {
                        structural.push(Action::SetRowHeight {
                            sheet,
                            row,
                            height: None,
                            measured: false,
                        });
                    }
                    for row in s.manually_hidden_rows().filter(gone) {
                        structural.push(Action::SetRowHidden {
                            sheet,
                            row,
                            hidden: false,
                        });
                    }
                    structural.push(Action::RemoveRows { sheet, at, count });
                }
                Line::Col => {
                    for (col, _) in s.col_widths().filter(|(col, _)| gone(col)) {
                        structural.push(Action::SetColWidth {
                            sheet,
                            col,
                            width: None,
                        });
                    }
                    for col in s.hidden_cols().filter(gone) {
                        structural.push(Action::SetColHidden {
                            sheet,
                            col,
                            hidden: false,
                        });
                    }
                    structural.push(Action::RemoveCols { sheet, at, count });
                }
            }
            moved(state, sheet, structural, Edit::Delete { line, at, count })
        })
    }
}

/// What empties `pos` of everything a deletion's inverse must bring back.
fn cleared(s: &Sheet, sheet: usize, pos: Pos) -> Vec<Action> {
    let mut out = Vec::new();
    if s.formula(pos).is_some() || !s.get(pos).is_empty() {
        out.push(Action::SetFormula {
            sheet,
            pos,
            formula: None,
            value: CellValue::Empty,
        });
    }
    if s.format(pos).is_some() {
        out.push(Action::SetFormat {
            sheet,
            pos,
            format: None,
        });
    }
    if s.style(pos).is_some() {
        out.push(Action::SetStyle {
            sheet,
            pos,
            style: None,
        });
    }
    out
}

/// `pos`'s index along the edited line.
fn along(pos: Pos, line: Line) -> u32 {
    match line {
        Line::Row => pos.row,
        Line::Col => pos.col,
    }
}

/// `pos` moved to `index` along the edited line.
fn moved_to(pos: Pos, line: Line, index: u32) -> Pos {
    match line {
        Line::Row => Pos::new(index, pos.col),
        Line::Col => Pos::new(pos.row, index),
    }
}

/// The sheet, when [`Sheet::insert_rows`] moves everything it holds and nothing on another sheet
/// that is not rewritten yet — a chart or a checkbox — reads it.
fn movable(doc: &Document, sheet: usize) -> Result<&Sheet> {
    let s = doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
    match s.moves_by_row().or_else(|| read_from_elsewhere(doc, sheet)) {
        Some(what) => Err(Error::BadSheet(format!(
            "rows and columns cannot be inserted or deleted yet on a sheet holding {what}"
        ))),
        None => Ok(s),
    }
}

/// What on another sheet reads `sheet` and is not rewritten when its rows move.
fn read_from_elsewhere(doc: &Document, sheet: usize) -> Option<&'static str> {
    let edited = &doc.sheets[sheet].name;
    let names = |own: &str, addr: &str| {
        a1::parse_bracketed(&format!("[{addr}]")).is_ok_and(|r| {
            r.start
                .sheet
                .as_deref()
                .unwrap_or(own)
                .eq_ignore_ascii_case(edited)
        })
    };
    for (_, s) in doc.sheets.iter().enumerate().filter(|(i, _)| *i != sheet) {
        let charted = s.charts().iter().any(|chart| {
            chart
                .categories
                .iter()
                .chain(chart.series.iter().flat_map(|series| {
                    std::iter::once(&series.values).chain(series.label.as_ref())
                }))
                .any(|addr| names(&s.name, addr))
        });
        if charted {
            return Some("a chart on another sheet reading it");
        }
        let linked = s.checkboxes().any(|(_, checkbox)| {
            checkbox.link.as_ref().is_some_and(|link| {
                link.sheet
                    .as_deref()
                    .unwrap_or(&s.name)
                    .eq_ignore_ascii_case(edited)
            })
        });
        if linked {
            return Some("a checkbox on another sheet linked to it");
        }
    }
    None
}

/// The edited sheet's rules after `edit`: each range moved like a range and dropped when its lines
/// are gone, a rule with none left dropped, and the condition moved as a formula written at the
/// base, which goes to the first range's corner when its own line is deleted. `None` when nothing
/// changes.
fn moved_rules(
    rules: &[rule::Rule],
    edit: Edit,
    rewrite: impl Fn(&str) -> Option<String>,
) -> Option<Vec<rule::Rule>> {
    let line = edit.line();
    let moved: Vec<rule::Rule> = rules
        .iter()
        .filter_map(|r| {
            let ranges: Vec<(Pos, Pos)> = r
                .ranges
                .iter()
                .filter_map(|(start, end)| {
                    let (first, last) = range(along(*start, line), along(*end, line), edit)?;
                    Some((moved_to(*start, line, first), moved_to(*end, line, last)))
                })
                .collect();
            let first = *ranges.first()?;
            let base = single(along(r.base, line), edit)
                .map_or(first.0, |index| moved_to(r.base, line, index));
            Some(rule::Rule {
                condition: rewrite(&r.condition).unwrap_or_else(|| r.condition.clone()),
                ranges,
                base,
                ..r.clone()
            })
        })
        .collect();
    (moved != rules).then_some(moved)
}

/// The sheet's filter after `edit`: its range moved like a range, and for columns each field kept
/// on the column it names — dropped with it when that column is deleted. `None` when every line it
/// covered is gone.
fn moved_filter(filter: &Filter, edit: Edit) -> Option<Filter> {
    let line = edit.line();
    let (first, last) = range(along(filter.start, line), along(filter.end, line), edit)?;
    let start = moved_to(filter.start, line, first);
    let keep = match line {
        Line::Row => filter.keep.clone(),
        Line::Col => filter
            .keep
            .iter()
            .filter_map(|(field, values)| {
                let col = single(filter.start.col + field, edit)?;
                Some((col.checked_sub(start.col)?, values.clone()))
            })
            .collect(),
    };
    Some(Filter {
        start,
        end: moved_to(filter.end, line, last),
        keep,
        ..filter.clone()
    })
}

/// Apply `structural`, then rewrite every reference to `sheet` for `edit`, then recalculate: one
/// undo entry.
fn moved(state: &mut State, sheet: usize, mut structural: Vec<Action>, edit: Edit) -> Result<()> {
    let line = edit.line();
    // Every merge the edit reaches is taken off before the lines move and put back after, moved by
    // the reference rule — except one whose first line is deleted, which ends there.
    let (at, first_gone) = match edit {
        Edit::Insert { at, .. } => (at, None),
        Edit::Delete { at, count, .. } => (at, Some(at..at.saturating_add(count))),
    };
    let merges: Vec<(Pos, Span)> = state
        .doc
        .sheet(sheet)
        .map_or_default(|s| s.merges().collect());
    let mut rewrites = Vec::new();
    for (anchor, span) in merges {
        let end = span.end(anchor);
        if along(end, line) < at {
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
            .is_some_and(|gone| gone.contains(&along(anchor, line)))
        {
            continue;
        }
        if let Some((first, last)) = range(along(anchor, line), along(end, line), edit) {
            let span = match line {
                Line::Row => Span {
                    rows: last - first + 1,
                    ..span
                },
                Line::Col => Span {
                    cols: last - first + 1,
                    ..span
                },
            };
            if span.cols > 1 || span.rows > 1 {
                rewrites.push(Action::SetMerge {
                    sheet,
                    anchor: moved_to(anchor, line, first),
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
        rewrites.push(Action::SetFilter {
            sheet,
            filter: moved_filter(filter, edit).map(Box::new),
        });
    }
    for (index, s) in doc.sheets.iter().enumerate() {
        let rewrite = |condition: &str| moved_in_formula(condition, Some(&s.name), &edited, edit);
        let rules = if index == sheet {
            moved_rules(s.rules(), edit, rewrite)
        } else {
            rules_rewritten(s, rewrite)
        };
        if let Some(rules) = rules {
            rewrites.push(Action::SetRules {
                sheet: index,
                rules,
            });
        }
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
