// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Inserting and deleting rows and columns (`doc/insert-rows.md`): one structural action that only
//! moves, the clearing a deletion needs before it, and every reference rewritten after it.

use std::collections::BTreeMap;

use crate::bar::DataBar;
use crate::filter::Filter;
use crate::formula::rows::{Edit, Line, moved_in_formula, range, single};
use crate::model::Span;
use crate::validation::Validation;
use crate::{
    Action, App, CellValue, Document, Error, MAX_COLS, MAX_EDITED_CELLS, MAX_ROWS, Pos, RecalcMode,
    Result, Sheet, State, at_most, commit_after, conditions_rewritten, formula, rule,
};
use grind_core::tr;

impl App {
    /// `count` empty rows before row `at` of `sheet`, everything below moved down with its row
    /// and every reference to it, on any sheet or in a name, following. One undo step, recalculated.
    /// Refused through an array formula.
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
            let s = movable(&state.doc, sheet, Edit::Insert { line, at, count })?;
            if count == 0 {
                return Ok(());
            }
            let (used, limit) = match line {
                Line::Row => (s.used_rows(), MAX_ROWS),
                Line::Col => (s.used_cols(), MAX_COLS),
            };
            if used > at {
                at_most(u64::from(used) + u64::from(count), limit.into())?;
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
        self.remove_lines(sheet, line, at, count)?;
        if count > 0 {
            let gone = match line {
                Line::Row => crate::Footprint::rows(sheet, at, count),
                Line::Col => crate::Footprint::cols(sheet, at, count),
            };
            self.offer_undo(tr!("Deleted {place}", place = crate::a1::place(&gone)));
        }
        Ok(())
    }

    fn remove_lines(&self, sheet: usize, line: Line, at: u32, count: u32) -> Result<()> {
        self.mutate(|state| {
            let s = movable(&state.doc, sheet, Edit::Delete { line, at, count })?;
            let (used, across) = match line {
                Line::Row => (s.used_rows(), s.used_cols()),
                Line::Col => (s.used_cols(), s.used_rows()),
            };
            let last = at.saturating_add(count).min(used);
            let cells = u64::from(last.saturating_sub(at)) * u64::from(across);
            at_most(cells, MAX_EDITED_CELLS)?;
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
    if s.comment(pos).is_some() {
        out.push(Action::SetComment {
            sheet,
            pos,
            comment: None,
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

/// The sheet, unless `edit` goes through an array formula: lines inserted after its first line,
/// or deleted from it without all of it (`doc/insert-rows.md` §1).
fn movable(doc: &Document, sheet: usize, edit: Edit) -> Result<&Sheet> {
    let s = doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
    let line = edit.line();
    let split = s.matrices().any(|(anchor, span)| {
        let (first, last) = (along(anchor, line), along(span.end(anchor), line));
        match edit {
            Edit::Insert { at, .. } => first < at && at <= last,
            Edit::Delete { at, count, .. } => {
                let end = at.saturating_add(count);
                at <= last && first < end && !(at <= first && last < end)
            }
        }
    });
    if split {
        return Err(Error::BadSheet(
            tr!("rows and columns cannot be inserted or deleted through an array formula: clear it first")
                .into(),
        ));
    }
    Ok(s)
}

/// Where a rule applies after `edit`, and the base its condition is written from: each range moved
/// like a range and dropped when its lines are gone, and the base gone to the first one's corner
/// when its own line is deleted. `None` when no range is left.
fn moved_place(ranges: &[(Pos, Pos)], base: Pos, edit: Edit) -> Option<(Vec<(Pos, Pos)>, Pos)> {
    let line = edit.line();
    let ranges: Vec<(Pos, Pos)> = (ranges.iter())
        .filter_map(|(start, end)| {
            let (first, last) = range(along(*start, line), along(*end, line), edit)?;
            Some((moved_to(*start, line, first), moved_to(*end, line, last)))
        })
        .collect();
    let first = ranges.first()?.0;
    let base = single(along(base, line), edit).map_or(first, |i| moved_to(base, line, i));
    Some((ranges, base))
}

/// The edited sheet's rules after `edit` ([`moved_place`]), a rule with no cells left dropped.
/// `None` when nothing changes.
fn moved_rules(
    rules: &[rule::Rule],
    edit: Edit,
    rewrite: impl Fn(&str) -> Option<String>,
) -> Option<Vec<rule::Rule>> {
    let moved: Vec<rule::Rule> = rules
        .iter()
        .filter_map(|r| {
            let (ranges, base) = moved_place(&r.ranges, r.base, edit)?;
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

/// [`moved_rules`] of the edited sheet's data bars.
fn moved_bars(
    bars: &[DataBar],
    edit: Edit,
    rewrite: impl Fn(&str) -> Option<String>,
) -> Option<Vec<DataBar>> {
    let moved: Vec<DataBar> = (bars.iter())
        .filter_map(|bar| {
            let base = bar.ranges.first()?.0;
            let (ranges, _) = moved_place(&bar.ranges, base, edit)?;
            let bar = bar.rewritten(&rewrite).unwrap_or_else(|| bar.clone());
            Some(DataBar { ranges, ..bar })
        })
        .collect();
    (moved != bars).then_some(moved)
}

/// [`moved_rules`] of what the edited sheet's cells accept.
fn moved_validations(
    held: &[Validation],
    edit: Edit,
    rewrite: impl Fn(&str) -> Option<String>,
) -> Option<Vec<Validation>> {
    let moved: Vec<Validation> = held
        .iter()
        .filter_map(|v| {
            let (ranges, base) = moved_place(&v.ranges, v.base, edit)?;
            Some(Validation {
                accepts: (v.accepts.rewritten(&rewrite)).unwrap_or_else(|| v.accepts.clone()),
                ranges,
                base,
                ..v.clone()
            })
        })
        .collect();
    (moved != held).then_some(moved)
}

/// The sheet's filter after `edit`: its range moved like a range, and for columns each field kept
/// on the column it names — dropped with it when that column is deleted. `None` when every line it
/// covered is gone.
fn moved_filter(filter: &Filter, edit: Edit) -> Option<Filter> {
    let line = edit.line();
    let (first, last) = range(along(filter.start, line), along(filter.end, line), edit)?;
    let start = moved_to(filter.start, line, first);
    let to = |field: u32| match line {
        Line::Row => Some(field),
        Line::Col => single(filter.start.col + field, edit)?.checked_sub(start.col),
    };
    let unread = filter.unread.iter();
    Some(Filter {
        start,
        end: moved_to(filter.end, line, last),
        keep: moved_fields(&filter.keep, to),
        when: moved_fields(&filter.when, to),
        unread: unread.filter_map(|field| to(*field)).collect(),
        ..filter.clone()
    })
}

fn moved_fields<T: Clone>(
    held: &BTreeMap<u32, T>,
    to: impl Fn(u32) -> Option<u32>,
) -> BTreeMap<u32, T> {
    let moved = held
        .iter()
        .filter_map(|(field, by)| Some((to(*field)?, by.clone())));
    moved.collect()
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
            rewrites.push(Action::SetMerge {
                sheet,
                anchor: moved_to(anchor, line, first),
                span: Some(span),
            });
        }
    }
    let before = &state.doc;
    let edited = before.sheets[sheet].name.clone();
    // An array formula is taken off and put back whole where its lines went; `movable` refused an
    // edit through one, so it either moves or is deleted with all its lines.
    let matrices: Vec<(Pos, Span)> = before.sheets[sheet].matrices().collect();
    for (anchor, span) in matrices {
        if along(span.end(anchor), line) < at {
            continue;
        }
        structural.insert(
            0,
            Action::SetMatrix {
                sheet,
                anchor,
                span: None,
            },
        );
        if let Some(index) = single(along(anchor, line), edit) {
            rewrites.push(Action::SetMatrix {
                sheet,
                anchor: moved_to(anchor, line, index),
                span: Some(span),
            });
        }
    }
    checkboxes_moved(before, sheet, &edited, edit, &mut structural, &mut rewrites);
    let inverse = state
        .doc
        .apply(Action::Batch(structural))
        .ok_or(Error::NoSuchSheet(sheet))?;
    let doc = &state.doc;
    for (index, s) in doc.sheets.iter().enumerate() {
        for (pos, text) in s.formulas() {
            if let Some(formula) = moved_in_formula(text, Some(&s.name), &edited, edit) {
                // A reference that moved reads what it read. One that was deleted is the cell's new
                // value now, since the recalculation below may be held back.
                let value = if formula.contains("#REF!") && !text.contains("#REF!") {
                    formula::eval::to_cell(
                        formula::eval::Engine::new(doc)
                            .eval(&formula, formula::eval::Address::new(index, pos)),
                    )
                } else {
                    s.get(pos)
                };
                rewrites.push(Action::SetFormula {
                    sheet: index,
                    pos,
                    formula: Some(formula),
                    value,
                });
            }
        }
    }
    let print = doc.sheets[sheet].print();
    let printed = print.moved(edit);
    if printed != *print {
        rewrites.push(Action::SetPrint {
            sheet,
            print: Box::new(printed),
        });
    }
    if let Some(filter) = doc.sheets[sheet].filter() {
        let moved = moved_filter(filter, edit);
        if moved.as_ref() != Some(filter) {
            rewrites.push(Action::SetFilter {
                sheet,
                filter: moved.map(Box::new),
            });
        }
    }
    for (index, s) in doc.sheets.iter().enumerate() {
        let rewrite = |condition: &str| moved_in_formula(condition, Some(&s.name), &edited, edit);
        if index != sheet {
            rewrites.extend(conditions_rewritten(s, index, rewrite));
            continue;
        }
        if let Some(rules) = moved_rules(s.rules(), edit, rewrite) {
            rewrites.push(Action::SetRules { sheet, rules });
        }
        if let Some(bars) = moved_bars(s.bars(), edit, rewrite) {
            rewrites.push(Action::SetBars { sheet, bars });
        }
        if let Some(validations) = moved_validations(s.validations(), edit, rewrite) {
            rewrites.push(Action::SetValidations { sheet, validations });
        }
    }
    for (index, s) in doc.sheets.iter().enumerate() {
        for (position, chart) in s.charts().iter().enumerate() {
            let mut moved = chart.clone();
            let retarget = |addr: &mut String| {
                if let Some(new) = crate::chart::moved_range(addr, &s.name, &edited, edit) {
                    *addr = new;
                }
            };
            if let Some(categories) = moved.categories.as_mut() {
                retarget(categories);
            }
            for series in &mut moved.series {
                retarget(&mut series.values);
                if let Some(label) = series.label.as_mut() {
                    retarget(label);
                }
            }
            if moved != *chart {
                rewrites.push(Action::ReplaceChart {
                    sheet: index,
                    index: position,
                    chart: Box::new(moved),
                });
            }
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

/// Every checkbox `edit` reaches, before the lines move: one drawn on the edited sheet at or after
/// the edit is taken off in `structural` and put back in `rewrites` where its cell went — not at
/// all when its cell is deleted — and a link into the edited sheet, on any sheet, follows its cell,
/// staying as written when that cell is deleted.
fn checkboxes_moved(
    doc: &Document,
    sheet: usize,
    edited: &str,
    edit: Edit,
    structural: &mut Vec<Action>,
    rewrites: &mut Vec<Action>,
) {
    let line = edit.line();
    for (index, s) in doc.sheets.iter().enumerate() {
        for (pos, checkbox) in s.checkboxes() {
            let mut moved = checkbox.clone();
            if let Some(link) = moved.link.as_mut()
                && link
                    .sheet
                    .as_deref()
                    .unwrap_or(&s.name)
                    .eq_ignore_ascii_case(edited)
                && let Some(to) = single(along(link.pos, line), edit)
            {
                link.pos = moved_to(link.pos, line, to);
            }
            let to = if index == sheet {
                single(along(pos, line), edit).map(|to| moved_to(pos, line, to))
            } else {
                Some(pos)
            };
            if to == Some(pos) && moved == *checkbox {
                continue;
            }
            if to != Some(pos) {
                structural.insert(
                    0,
                    Action::SetCheckbox {
                        sheet: index,
                        pos,
                        checkbox: None,
                    },
                );
            }
            if let Some(to) = to {
                rewrites.push(Action::SetCheckbox {
                    sheet: index,
                    pos: to,
                    checkbox: Some(Box::new(moved)),
                });
            }
        }
    }
}
