// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Rows and columns put into a table and taken out of it, as Writer does but for what it loses
//! (`doc/odt-format.md` §5c fact 104).

use grind_core::tr;
use grind_core::tr_later;
use std::ops::Range;

use super::structure::{changes, column_widths};
use crate::table_look::{Axis, TableLook, same_shares};
use crate::{Action, App, Block, BlockKind, Cell, Error, Result, State, loc};

/// A table being given lines, or losing some.
struct Edit {
    axis: Axis,
    table: String,
    /// Where it starts in the document.
    start: usize,
    was: Vec<Block>,
    look: TableLook,
    /// How many lines it has along the axis, and across it.
    count: u32,
    across: u32,
    widths: Vec<f64>,
    /// The lines that the cells an edit is asked for cover, and where across them the first is.
    asked: Range<u32>,
    beside: u32,
}

impl App {
    /// Put rows or columns into the table the blocks at `from` and `to` are in, `after` their
    /// cells or before them, as many as those cover. A new one looks like the one it is beside,
    /// and a merged cell it goes through grows. Returns the first block of a new cell. One undo
    /// step.
    pub fn insert_table_lines(
        &self,
        axis: Axis,
        from: usize,
        to: usize,
        after: bool,
    ) -> Result<usize> {
        self.mutate(|state| {
            let edit = Edit::of(state, axis, from, to)?;
            let (at, like) = if after {
                (edit.asked.end, edit.asked.end - 1)
            } else {
                (edit.asked.start, edit.asked.start)
            };
            let heading = |row: u32| axis == Axis::Rows && edit.look.header_rows.contains(&row);
            // Under the heading comes a row like those below it.
            let body = heading(like) && !heading(at) && at < edit.count;
            let like = if body { at } else { like };
            let new = edit.asked.len() as u32;
            let mut now = edit.was.clone();
            for cell in now.iter_mut().filter_map(|block| block.cell.as_mut()) {
                let [mut along, across] = axis.of(cell);
                along.start += if along.start >= at { new } else { 0 };
                along.end += if along.end > at { new } else { 0 };
                *cell = axis.cell(&edit.table, [along, across]);
            }
            let through = |place: u32| {
                let before = at.checked_sub(1).and_then(|line| edit.cell_at(line, place));
                before.is_some_and(|cell| axis.of(cell)[0].contains(&at))
            };
            for line in at..at + new {
                let mut place = 0;
                while place < edit.across {
                    if through(place) {
                        place += 1;
                        continue;
                    }
                    let model = edit.cell_at(like, place);
                    let end = model.map_or(place + 1, |cell| axis.of(cell)[1].end);
                    let mut block = Block::new(state.doc.next_id(), BlockKind::Paragraph);
                    block.style = model.and_then(|cell| edit.paragraph_style(cell));
                    block.cell = Some(axis.cell(&edit.table, [line..line + 1, place..end]));
                    now.push(block);
                    place = end;
                }
            }
            let lines = (0..at)
                .map(|old| (old, false))
                .chain((0..new).map(|_| (like, true)))
                .chain((at..edit.count).map(|old| (old, false)))
                .collect();
            let headed = heading(at);
            let name = match axis {
                Axis::Rows => tr_later!("Insert Row"),
                Axis::Columns => tr_later!("Insert Column"),
            };
            edit.commit(state, now, lines, headed, at, name)
        })
    }

    /// Take out the rows or columns that the cells from the block at `from` to the one at `to`
    /// cover, and the table with the last of them. A merged cell that goes on past them shrinks
    /// and keeps what it says. Returns the block a caret belongs in after it. One undo step.
    pub fn delete_table_lines(&self, axis: Axis, from: usize, to: usize) -> Result<usize> {
        self.mutate(|state| {
            let mut edit = Edit::of(state, axis, from, to)?;
            let gone = edit.asked.clone();
            let name = match axis {
                Axis::Rows => tr_later!("Delete Row"),
                Axis::Columns => tr_later!("Delete Column"),
            };
            if gone == (0..edit.count) {
                return edit.delete_table(state, name);
            }
            let fewer = gone.len() as u32;
            let less = |line: u32| {
                if line < gone.start {
                    line
                } else {
                    line.max(gone.end) - fewer
                }
            };
            let mut now = Vec::new();
            for block in &edit.was {
                let mut block = block.clone();
                if let Some(cell) = &mut block.cell {
                    let [along, across] = axis.of(cell);
                    let left = less(along.start)..less(along.end);
                    if left.is_empty() {
                        continue;
                    }
                    // What it looks like goes on in the first line left of it.
                    if gone.contains(&along.start) {
                        let from = axis.turn((along.start, across.start));
                        (edit.look).stand_in(from, axis.turn((gone.end, across.start)));
                    }
                    *cell = axis.cell(&edit.table, [left, across]);
                }
                now.push(block);
            }
            let lines = (0..edit.count)
                .filter(|line| !gone.contains(line))
                .map(|line| (line, false))
                .collect();
            if axis == Axis::Columns && !same_shares(&edit.widths, &[]) {
                edit.widen_beside(&gone);
            }
            let caret = gone.start.min(edit.count - fewer - 1);
            edit.commit(state, now, lines, false, caret, name)
        })
    }
}

impl Edit {
    fn of(state: &State, axis: Axis, from: usize, to: usize) -> Result<Self> {
        let doc = &state.doc;
        let outside = || {
            Error::Refused(tr!(
                "{address} is not in a table",
                address = loc::format(from)
            ))
        };
        let blocks = doc.table(from).ok_or_else(outside)?;
        let (table, widths) = column_widths(doc, from).ok_or_else(outside)?;
        if !blocks.contains(&to) {
            return Err(Error::Refused(
                tr!("select rows or columns of one table").to_owned(),
            ));
        }
        let calculated = |table: &crate::odf::source::TableSource| {
            table.cells.values().any(|tag| tag.contains(":formula="))
        };
        if (doc.source.iter()).any(|source| source.tables.values().any(calculated)) {
            return Err(Error::Refused(tr!("rows and columns cannot be put in or taken out here: a table of this document calculates, and its formulas would mean other cells").to_owned()));
        }
        let covered = |at: usize| doc.blocks[at].cell.as_ref().map(|cell| axis.of(cell));
        let [one, beside] = covered(from).ok_or_else(outside)?;
        let [other, _] = covered(to).ok_or_else(outside)?;
        let (count, across) = axis.turn(doc.table_extent(blocks.clone()));
        Ok(Edit {
            axis,
            start: blocks.start,
            was: doc.blocks[blocks].to_vec(),
            look: doc.table_looks.get(&table).cloned().unwrap_or_default(),
            table,
            count,
            across,
            widths,
            asked: one.start.min(other.start)..one.end.max(other.end),
            beside: beside.start,
        })
    }

    /// The cell covering a position, along the axis and across it.
    fn cell_at(&self, along: u32, across: u32) -> Option<&Cell> {
        let (row, column) = self.axis.turn((along, across));
        let mut cells = self.was.iter().filter_map(|block| block.cell.as_ref());
        cells.find(|cell| cell.covers(row, column))
    }

    /// The style of the first paragraph in `cell`; a heading's is not for an empty cell.
    fn paragraph_style(&self, cell: &Cell) -> Option<String> {
        let own = |block: &&Block| block.cell.as_ref().is_some_and(|c| c.is_same(cell));
        let first = self.was.iter().find(own)?;
        let paragraph = first.kind == BlockKind::Paragraph;
        first.style.clone().filter(|_| paragraph)
    }

    /// The room of the columns `gone` goes to those on either side of them.
    fn widen_beside(&mut self, gone: &Range<u32>) {
        let (from, to) = (gone.start as usize, gone.end as usize);
        let room: f64 = self.widths[from..to].iter().sum();
        let beside: Vec<usize> = (from.checked_sub(1).into_iter())
            .chain((to < self.widths.len()).then_some(to))
            .collect();
        for at in &beside {
            self.widths[*at] += room / beside.len() as f64;
        }
    }

    /// Commit the table as `now`, its lines being `lines`: each one it had, or, `true`, one like
    /// it. `heading` says whether the new ones are heading rows, and `caret` which line to go to.
    fn commit(
        self,
        state: &mut State,
        mut now: Vec<Block>,
        mut lines: Vec<(u32, bool)>,
        heading: bool,
        caret: u32,
        name: &'static str,
    ) -> Result<usize> {
        let mut look = self.look;
        now.sort_by_key(|block| block.cell.as_ref().map(|cell| (cell.row, cell.column)));
        let (row, column) = self.axis.turn((caret, self.beside));
        let mut cells = now.iter().map(|block| block.cell.as_ref());
        let to = cells.position(|cell| cell.is_some_and(|cell| cell.covers(row, column)));
        if self.axis == Axis::Columns && !look.columns.is_empty() {
            // A table may declare more columns than its cells fill.
            lines.extend((self.count..self.widths.len() as u32).map(|unused| (unused, false)));
            let widths = lines.iter().map(|(old, _)| self.widths[*old as usize]);
            look.columns = widths.collect();
            if same_shares(&look.columns, &[]) {
                look.columns.fill(1.0);
            }
        }
        look.set_lines(self.axis, &lines, heading);
        let mut batch = vec![Action::SetTable {
            table: self.table,
            look: Some(Box::new(look)),
            name,
        }];
        batch.extend(changes(&self.was, now, self.start));
        App::commit(state, Action::Batch(batch))?;
        Ok(self.start + to.unwrap_or(0))
    }

    /// Take the whole table out; a document of nothing else is left with a paragraph.
    fn delete_table(self, state: &mut State, name: &'static str) -> Result<usize> {
        let look = state.doc.table_looks.get(&self.table);
        let mut batch = vec![Action::SetTable {
            look: look.cloned().map(Box::new),
            table: self.table,
            name,
        }];
        let blocks = (self.start..self.start + self.was.len()).rev();
        batch.extend(blocks.map(|index| Action::RemoveBlock { index }));
        if self.was.len() == state.doc.blocks.len() {
            let block = Block::new(state.doc.next_id(), BlockKind::Paragraph);
            batch.push(Action::InsertBlock {
                index: 0,
                block: Box::new(block),
            });
        }
        App::commit(state, Action::Batch(batch))?;
        Ok(self.start.min(state.doc.blocks.len() - 1))
    }
}
