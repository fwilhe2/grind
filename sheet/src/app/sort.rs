// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Sorting a range's rows (`doc/sort.md`): every moved cell set where it lands, one undo step.

use std::cmp::Ordering;

use crate::sort::{collator, compare, moved_cell, sorts_as};
use crate::*;

impl App {
    /// Sort the rows of `start..=end` on `sheet` by `order`'s keys (`doc/sort.md`). A moved formula
    /// moves as a copy does, and its format, style, date kind and hidden state move with it;
    /// nothing outside the range is rewritten. One undo step, recalculated; answers how many rows
    /// moved. Refused for a key outside the range, a merged cell or a checkbox in it, or more than
    /// [`MAX_FORMATTED_CELLS`] cells.
    pub fn sort(&self, sheet: usize, start: Pos, end: Pos, order: &SortOrder) -> Result<usize> {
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
