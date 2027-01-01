// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Sorting a range's rows (`doc/sort.md`): every moved cell set where it lands, one undo step.

use grind_core::tr;
use std::cmp::Ordering;

use crate::sort::{Places, Sorts, collator, compare, has_header, moved_cell, sorts_as};
use crate::{
    Action, App, CellValue, Error, Footprint, MAX_EDITED_CELLS, Pos, RecalcMode, Result, SortKey,
    SortOrder, Span, a1, at_most, chart, commit, formula,
};

/// What [`App::sort`] sorted, for a window to select and name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sorted {
    /// The range, header row included.
    pub start: Pos,
    pub end: Pos,
    /// Whether its first row stayed put as a header.
    pub header: bool,
    /// How many rows moved.
    pub moved: usize,
}

impl App {
    /// Sort the rows of `start..=end` on `sheet` by `order`'s keys (`doc/sort.md`); one cell sorts
    /// the block around it, no keys the column `start` is in, and `order.header` left `None` is
    /// guessed (§2.4). A moved formula moves as a copy does, and its format, style, date kind and
    /// hidden state move with it; nothing outside the range is rewritten. One undo step,
    /// recalculated. Refused for a key outside the range, a merged cell, an array formula or a
    /// checkbox in it, a key's list with no text in it, or more than [`MAX_EDITED_CELLS`] cells.
    pub fn sort(&self, sheet: usize, start: Pos, end: Pos, order: &SortOrder) -> Result<Sorted> {
        let sorted = self.sort_rows(sheet, start, end, order)?;
        if sorted.moved > 0 {
            let place = a1::place(&Footprint {
                sheet,
                start: sorted.start,
                end: sorted.end,
            });
            self.offer_undo(tr!("Sorted {place}", place = place));
        }
        Ok(sorted)
    }

    fn sort_rows(&self, sheet: usize, start: Pos, end: Pos, order: &SortOrder) -> Result<Sorted> {
        self.mutate(|state| {
            let doc = &state.doc;
            let s = doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let (start, end) = if start == end {
                chart::region(s, start)
            } else {
                (
                    Pos::new(start.row.min(end.row), start.col.min(end.col)),
                    Pos::new(start.row.max(end.row), start.col.max(end.col)),
                )
            };
            let cells = u64::from(end.row - start.row + 1) * u64::from(end.col - start.col + 1);
            at_most(cells, MAX_EDITED_CELLS)?;
            let default = [SortKey {
                col: start.col,
                descending: false,
                list: None,
            }];
            let keys = if order.keys.is_empty() {
                &default[..]
            } else {
                &order.keys[..]
            };
            if let Some(key) = keys
                .iter()
                .find(|key| !(start.col..=end.col).contains(&key.col))
            {
                return Err(Error::BadSheet(tr!(
                    "column {column} is outside the range sorted",
                    column = formula::lex::column_name(key.col)
                )));
            }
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
                    tr!("a range with merged cells in it cannot be sorted").into(),
                ));
            }
            if s.matrices().any(|(anchor, span)| overlaps(anchor, span)) {
                return Err(Error::BadSheet(
                    tr!("a range with an array formula in it cannot be sorted").into(),
                ));
            }
            if s.checkboxes().any(|(pos, _)| inside(pos)) {
                return Err(Error::BadSheet(
                    tr!("a range with a checkbox in it cannot be sorted").into(),
                ));
            }
            let lists = (keys.iter())
                .map(|key| {
                    let Some(list) = &key.list else {
                        return Ok(None);
                    };
                    let from = doc
                        .sheet(list.sheet)
                        .ok_or(Error::NoSuchSheet(list.sheet))?;
                    let cells = u64::from(list.end.row - list.start.row + 1)
                        * u64::from(list.end.col - list.start.col + 1);
                    at_most(cells, MAX_EDITED_CELLS)?;
                    let places = Places::of_cells(from, list, order.case_sensitive);
                    if places.is_empty() {
                        return Err(Error::BadSheet(tr!(
                            "{cells} holds no text to take an order from",
                            cells = a1::place(list)
                        )));
                    }
                    Ok(Some(places))
                })
                .collect::<Result<Vec<_>>>()?;
            let header = order.header.unwrap_or_else(|| has_header(s, start, end));
            let mut sorted = Sorted {
                start,
                end,
                header,
                moved: 0,
            };
            let first = start.row + u32::from(header);
            if first >= end.row {
                return Ok(sorted);
            }
            let collator = collator(doc.locale.as_ref(), order.case_sensitive);
            let values: Vec<Vec<(CellValue, bool)>> = (first..=end.row)
                .map(|row| {
                    keys.iter()
                        .map(|key| {
                            let pos = Pos::new(row, key.col);
                            (s.get(pos), s.formula(pos).is_some())
                        })
                        .collect()
                })
                .collect();
            let sorts: Vec<Vec<Sorts>> = (values.iter())
                .map(|row| {
                    (row.iter().zip(&lists))
                        .map(|((value, formula), places)| {
                            match (sorts_as(value, *formula), places) {
                                (Sorts::Text(text), Some(places)) => {
                                    places.of(text).map_or(Sorts::Text(text), Sorts::Listed)
                                }
                                (sorts, _) => sorts,
                            }
                        })
                        .collect()
                })
                .collect();
            let mut rows: Vec<usize> = (0..values.len()).collect();
            rows.sort_by(|&a, &b| {
                keys.iter()
                    .enumerate()
                    .map(|(k, key)| compare(&sorts[a][k], &sorts[b][k], key.descending, &collator))
                    .find(|o| o.is_ne())
                    .unwrap_or(Ordering::Equal)
            });
            let mut edits = Vec::new();
            for (index, &from) in rows.iter().enumerate() {
                if index == from {
                    continue;
                }
                sorted.moved += 1;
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
            Ok(sorted)
        })
    }
}
