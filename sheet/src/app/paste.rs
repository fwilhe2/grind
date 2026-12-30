// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Paste Special's operations: pasted numbers combined with the cells under them.

use crate::clip::{Operation, literal};
use crate::{
    Action, App, CellValue, EnterOutcome, Entered, Error, MAX_EDITED_CELLS, Pos, RecalcMode,
    Result, at_most, commit, day, formula, typed_as,
};

impl App {
    /// Combine pasted numbers with the cells under them — Paste Special's *Add*, *Subtract*,
    /// *Multiply* and *Divide*. `rows` is repeated across `start..=end`, or covers its own size
    /// from `start` when that is one cell. A number becomes the result, a formula `=(…)×n`; text,
    /// truth values and empty cells stay as they are, and so does a cell under pasted text. Each
    /// pasted field is read by the typing rule. One undo step.
    pub fn paste_operation(
        &self,
        sheet: usize,
        start: Pos,
        end: Pos,
        rows: &[Vec<String>],
        operation: Operation,
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        let last = if start == end {
            let height = u32::try_from(rows.len()).unwrap_or(u32::MAX).max(1);
            start.row.saturating_add(height - 1)
        } else {
            end.row
        };
        // For the size check, before a row is listed.
        let _bounded = Self::rectangle(start, Pos::new(last, end.col))?;
        let lines: Vec<u32> = (start.row..=last).collect();
        self.combine_on(sheet, &lines, (start, end), rows, operation, recalc)
    }

    /// [`App::paste_operation`] on `lines`, the rows of `rows` repeated over them in turn.
    pub(super) fn combine_on(
        &self,
        sheet: usize,
        lines: &[u32],
        (start, end): (Pos, Pos),
        rows: &[Vec<String>],
        operation: Operation,
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        let width = u32::try_from(rows.iter().map(Vec::len).max().unwrap_or(0)).unwrap_or(u32::MAX);
        if width == 0 {
            return Ok(EnterOutcome {
                kind: Entered::Cleared,
                cells: 0,
                recalc: None,
                reading: None,
                readings: 0,
                objection: None,
            });
        }
        let last_col = if start == end {
            start.col.saturating_add(width - 1)
        } else {
            end.col
        };
        let cols = u64::from(last_col.saturating_sub(start.col)) + 1;
        at_most(cols * lines.len() as u64, MAX_EDITED_CELLS)?;
        let cells = lines.iter().zip(rows.iter().cycle());
        let targets = cells.flat_map(|(line, row)| {
            (start.col..=last_col).map(move |col| (Pos::new(*line, col), row))
        });
        let orders = day::Order::of_columns(rows);
        self.mutate(|state| {
            let doc = &state.doc;
            let s = doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let mut edits = Vec::new();
            for (pos, row) in targets {
                let Some(input) = row.get(((pos.col - start.col) % width) as usize) else {
                    continue;
                };
                let order = orders[((pos.col - start.col) % width) as usize];
                let (_, typed, _) = typed_as(doc, sheet, pos, input, order);
                let Action::SetFormula {
                    formula: None,
                    value: CellValue::Number(n),
                    ..
                } = typed
                else {
                    continue;
                };
                let formula = match (s.formula(pos), s.get(pos)) {
                    (Some(formula), _) => {
                        let inner = formula.strip_prefix('=').unwrap_or(formula);
                        format!("=({inner}){}", operation.applied(n))
                    }
                    (None, CellValue::Number(t)) => {
                        let value = operation.of(t, n);
                        if value.is_finite() {
                            edits.push(Action::SetFormula {
                                sheet,
                                pos,
                                formula: None,
                                value: CellValue::Number(value),
                            });
                            continue;
                        }
                        // Dividing by zero is #DIV/0!, which only a formula can hold.
                        format!("={}{}", literal(t), operation.applied(n))
                    }
                    _ => continue,
                };
                let value = formula::eval::to_cell(
                    formula::eval::Engine::new(doc)
                        .eval(&formula, formula::eval::Address::new(sheet, pos)),
                );
                edits.push(Action::SetFormula {
                    sheet,
                    pos,
                    formula: Some(formula),
                    value,
                });
            }
            let cells = edits.len();
            let recalc = commit(state, sheet, edits, recalc)?;
            Ok(EnterOutcome {
                kind: if cells > 0 {
                    Entered::Number
                } else {
                    Entered::Cleared
                },
                cells,
                recalc,
                reading: None,
                readings: 0,
                objection: None,
            })
        })
    }
}
