// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Editing by block: inserting, deleting, moving and retyping blocks, and the tables, pictures
//! and Markdown that arrive as blocks.

use grind_core::tr;
use grind_core::tr_later;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::{
    Action, App, Block, BlockId, BlockKind, Caret, Cell, Error, Range, Result, Run, Table,
    block_at, commonmark, generated, loc, markdown, model, named_style_for, picture, sayable,
    table_names, unused_table_name,
};

/// The narrowest a column is made, in millimetres.
const LEAST_COLUMN: f64 = 5.0;

/// The column giving or taking what the one at `at` of `widths` is changed by, and the narrowest
/// and widest that one can be.
pub(crate) fn column_reach(
    widths: &[f64],
    at: usize,
) -> std::result::Result<(usize, f64, f64), String> {
    if at >= widths.len() {
        return Err(tr!(
            "the table has only {count} columns",
            count = widths.len()
        ));
    }
    let other = (at + 1 < widths.len()).then_some(at + 1);
    let Some(other) = other.or(at.checked_sub(1)) else {
        return Err(tr!("a table's only column is as wide as the table").to_owned());
    };
    let least = |at: usize| LEAST_COLUMN.min(widths[at]);
    let widest = widths[at] + widths[other] - least(other);
    Ok((other, least(at), widest))
}

/// The table the block at `index` is in, and its columns' widths in millimetres.
pub(super) fn column_widths(doc: &crate::Document, index: usize) -> Option<(String, Vec<f64>)> {
    let blocks = doc.table(index)?;
    let (_, columns) = doc.table_extent(blocks.clone());
    let table = doc.block(blocks.start)?.cell.as_ref()?.table.clone();
    let total = doc.table_width(&table);
    let shares = doc
        .table_looks
        .get(&table)
        .map_or(&[][..], |look| &look.columns);
    let widths = (0..columns.max(shares.len() as u32))
        .map(|column| {
            let cell = crate::model::Cell::new(&table, 0, column);
            let count = columns.max(shares.len() as u32);
            crate::flow::cell_x_with(&cell, count, total, shares).1
        })
        .collect();
    Some((table, widths))
}

/// How wide a picture in the block at `index` may be, in millimetres: the text, or its cell's
/// columns less a millimetre on either side, which keeps the pictures of one row apart.
fn room(doc: &crate::Document, index: usize) -> f64 {
    const GAP: f64 = 1.0;
    let cell = doc.block(index).and_then(|block| block.cell.as_ref());
    match cell.zip(column_widths(doc, index)) {
        Some((cell, (_, widths))) => {
            let first = (cell.column as usize).min(widths.len());
            let last = (first + cell.columns_spanned.max(1) as usize).min(widths.len());
            widths[first..last].iter().sum::<f64>() - 2.0 * GAP
        }
        None => doc.page.unwrap_or_default().text_width(),
    }
}

/// Give every picture that states no size its own, no wider than it has room for. Markdown states
/// none, and an ODF frame has to (`doc/odt-format.md` §5c fact 50).
pub(crate) fn size_pictures(doc: &mut crate::Document) {
    for index in 0..doc.blocks.len() {
        let sizeless = |run: &Run| {
            matches!(
                run,
                Run::Image {
                    width: None,
                    height: None,
                    ..
                }
            )
        };
        if !doc.blocks[index].runs.iter().any(sizeless) {
            continue;
        }
        let measure = room(doc, index);
        for run in &mut doc.blocks[index].runs {
            if let Run::Image {
                data,
                width: width @ None,
                height: height @ None,
                ..
            } = run
            {
                (*width, *height) = picture::own_size(data, measure).unzip();
            }
        }
    }
}

impl App {
    /// Insert an image at a caret (`doc/text-core.md`'s `draw:frame` row): one [`Run::Image`]
    /// occupying one caret position, like a tab, so erasing, splitting and Backspace treat it as a
    /// whole. `mime` is a MIME type; `width` and `height` are optional ODF lengths (`"5cm"`),
    /// verbatim. With neither, the picture gets its own size (`picture::own_size`), no wider than its cell.
    pub fn insert_image(
        &self,
        at: Caret,
        mime: String,
        data: Vec<u8>,
        width: Option<String>,
        height: Option<String>,
    ) -> Result<()> {
        self.mutate(|state| {
            let (width, height) = match (width, height) {
                (None, None) => picture::own_size(&data, room(&state.doc, at.block)).unzip(),
                stated => stated,
            };
            let mut block = block_at(state, at.block)?;
            let offset = at.offset.min(block.len());
            let (mut runs, tail) = model::split_runs(&block.runs, offset);
            runs.push(Run::Image {
                mime,
                data,
                width,
                height,
                // Written as a character of its line; a document's own anchor is kept verbatim.
                anchor: None,
                title: None,
                description: None,
            });
            runs.extend(tail);
            model::coalesce(&mut runs);
            block.runs = runs;
            Self::commit(
                state,
                Action::SetBlock {
                    index: at.block,
                    block: Box::new(block),
                },
            )
        })
    }

    /// Say that `data`, about to be inserted, is the file at `picture`: a Markdown document at
    /// `document` with that file beside or below it then links to it where it is, instead of
    /// writing a copy. Any other document, and a file anywhere else, is left as it was.
    pub fn link_picture(&self, document: Option<&Path>, picture: &Path, data: &[u8]) {
        let Some(link) = document.and_then(|document| commonmark::link_to(document, picture))
        else {
            return;
        };
        if let Some(source) = &mut self.state.write().unwrap().doc.markdown {
            source.spelling.linked.insert(commonmark::fnv(data), link);
        }
    }

    /// Give the picture just after `at` its alternative text: `title` the short one a screen
    /// reader says and Markdown writes as `![title]`, `description` the long one (`svg:title`,
    /// `svg:desc`). `None` removes either. An error when the next character is not a picture.
    pub fn set_image_alt(
        &self,
        at: Caret,
        title: Option<String>,
        description: Option<String>,
    ) -> Result<()> {
        self.mutate(|state| {
            let mut block = block_at(state, at.block)?;
            let index = image_run(&block, at)?;
            if let Run::Image {
                title: old_title,
                description: old_description,
                ..
            } = &mut block.runs[index]
            {
                let empty = |s: Option<String>| s.filter(|s| !s.is_empty());
                *old_title = empty(title);
                *old_description = empty(description);
            }
            Self::commit(
                state,
                Action::SetBlock {
                    index: at.block,
                    block: Box::new(block),
                },
            )
        })
    }

    /// Put `data` (of type `mime`) in place of the picture at `at`, as one undo step: as wide as
    /// the old one, its height from its own shape, its anchor and alternative text kept. Like any
    /// edit to a picture, a crop or a float position its frame had is not carried over.
    pub fn replace_image(&self, at: Caret, mime: String, data: Vec<u8>) -> Result<()> {
        self.mutate(|state| {
            let measure = room(&state.doc, at.block);
            let mut block = block_at(state, at.block)?;
            let index = image_run(&block, at)?;
            if let Some(source) = &mut state.doc.markdown
                && source.spelling.linked.contains_key(&commonmark::fnv(&data))
            {
                source.relinked.insert(block.id);
            }
            if let Run::Image {
                mime: old_mime,
                data: old_data,
                width,
                height,
                ..
            } = &mut block.runs[index]
            {
                let (new_width, new_height) =
                    picture::replaced_size(&data, width.as_deref(), height.as_deref(), measure);
                *old_mime = mime;
                *old_data = data;
                *width = new_width;
                *height = new_height;
            }
            Self::commit(
                state,
                Action::SetBlock {
                    index: at.block,
                    block: Box::new(block),
                },
            )
        })
    }

    /// Give the picture at `at` a new size, `width` and `height` ODF lengths (`"5cm"`), as one
    /// undo step. An error when the character at `at` is not a picture.
    pub fn resize_image(&self, at: Caret, width: String, height: String) -> Result<()> {
        for length in [&width, &height] {
            if grind_core::style::length_mm(length).is_none_or(|mm| mm <= 0.0) {
                return Err(Error::Refused(tr!(
                    "{length} is not a length, e.g. 5cm",
                    length = length
                )));
            }
        }
        self.mutate(|state| {
            sayable(state, Some(tr!("a picture's size")))?;
            let mut block = block_at(state, at.block)?;
            let index = image_run(&block, at)?;
            if let Run::Image {
                width: old_width,
                height: old_height,
                ..
            } = &mut block.runs[index]
            {
                *old_width = Some(width);
                *old_height = Some(height);
            }
            Self::commit(
                state,
                Action::SetBlock {
                    index: at.block,
                    block: Box::new(block),
                },
            )
        })
    }

    /// Move the picture at `from` to the caret `to`, as one undo step, and return where it is
    /// now. A paragraph the picture leaves empty goes with it, unless it is a table's cell.
    pub fn move_image(&self, from: Caret, to: Caret) -> Result<Caret> {
        self.mutate(|state| {
            let mut source = block_at(state, from.block)?;
            let index = image_run(&source, from)?;
            let picture = source.runs.remove(index);
            if from.block == to.block {
                let offset = if to.offset > from.offset {
                    to.offset - 1
                } else {
                    to.offset
                }
                .min(source.len());
                let (mut runs, tail) = model::split_runs(&source.runs, offset);
                runs.push(picture);
                runs.extend(tail);
                model::coalesce(&mut runs);
                source.runs = runs;
                Self::commit(
                    state,
                    Action::SetBlock {
                        index: from.block,
                        block: Box::new(source),
                    },
                )?;
                return Ok(Caret {
                    block: from.block,
                    offset,
                });
            }
            let mut target = block_at(state, to.block)?;
            let offset = to.offset.min(target.len());
            let (mut runs, tail) = model::split_runs(&target.runs, offset);
            runs.push(picture);
            runs.extend(tail);
            model::coalesce(&mut runs);
            target.runs = runs;
            model::coalesce(&mut source.runs);
            let emptied = source.runs.is_empty()
                && source.cell.is_none()
                && source.kind == BlockKind::Paragraph;
            let mut block = to.block;
            let mut batch = vec![Action::SetBlock {
                index: to.block,
                block: Box::new(target),
            }];
            if emptied {
                batch.push(Action::RemoveBlock { index: from.block });
                if from.block < to.block {
                    block -= 1;
                }
            } else {
                batch.push(Action::SetBlock {
                    index: from.block,
                    block: Box::new(source),
                });
            }
            Self::commit(state, Action::Batch(batch))?;
            Ok(Caret { block, offset })
        })
    }

    /// Insert a table before `index` — `rows` by `columns`, each cell holding one empty paragraph
    /// — as one undo step; `index == block_count()` appends. A cell always has a block once it has
    /// been through a file (`doc/odt-format.md` §5b), and a cell without one cannot hold a caret.
    /// `name` is the table's `table:name`, its identity ([`model::Cell`]), generated when `None`.
    pub fn insert_table(
        &self,
        index: usize,
        rows: u32,
        columns: u32,
        name: Option<String>,
    ) -> Result<()> {
        let empty = vec![vec![String::new(); columns as usize]; rows as usize];
        self.insert_table_with(index, &empty, name)
    }

    /// [`App::insert_table`] holding `cells`, row by row — a table pasted from another program. It
    /// is as wide as its widest row; a newline in a cell's text is a line break in its paragraph.
    pub fn insert_table_with(
        &self,
        index: usize,
        cells: &[Vec<String>],
        name: Option<String>,
    ) -> Result<()> {
        let columns = cells.iter().map(Vec::len).max().unwrap_or(0);
        self.mutate(|state| {
            if columns == 0 {
                return Err(Error::Refused(
                    tr!("a table needs at least one row and one column").to_owned(),
                ));
            }
            if index > state.doc.blocks.len() {
                return Err(Error::Refused(tr!(
                    "{address} is past the end",
                    address = loc::format(index)
                )));
            }
            if cell_at(&state.doc.blocks, index).is_some() {
                return Err(Error::Refused(
                    tr!("a table cannot hold a table").to_owned(),
                ));
            }
            let name = name.unwrap_or_else(|| unused_table_name(&table_names(&state.doc)));
            let mut batch = Vec::with_capacity(cells.len() * columns);
            let mut at = index;
            for (row, texts) in (0u32..).zip(cells) {
                for column in 0..columns {
                    let id = state.doc.next_id();
                    let mut block = Block::new(id, BlockKind::Paragraph);
                    block.cell = Some(model::Cell::new(name.clone(), row, column as u32));
                    if let Some(text) = texts.get(column).filter(|text| !text.is_empty()) {
                        for (i, line) in text.split('\n').enumerate() {
                            if i > 0 {
                                block.runs.push(Run::Break);
                            }
                            if !line.is_empty() {
                                block.runs.push(Run::plain(line));
                            }
                        }
                    }
                    batch.push(Action::InsertBlock {
                        index: at,
                        block: Box::new(block),
                    });
                    at += 1;
                }
            }
            Self::commit(state, Action::Batch(batch))
        })
    }

    /// A table pasted at `at`: before its block when the caret starts it, after it otherwise.
    /// Returns the first cell's block. Refused inside a table, which holds no tables.
    pub fn paste_table(&self, at: Caret, cells: &[Vec<String>]) -> Result<usize> {
        let index = {
            let state = self.state.read().unwrap();
            let block = state.doc.blocks.get(at.block).ok_or_else(|| {
                Error::Refused(tr!(
                    "{address} is past the end",
                    address = loc::format(at.block)
                ))
            })?;
            if block.cell.is_some() {
                return Err(Error::Refused(
                    tr!("a table cannot hold a table").to_owned(),
                ));
            }
            at.block + usize::from(at.offset > 0)
        };
        self.insert_table_with(index, cells, None)?;
        Ok(index)
    }

    /// Insert Markdown's blocks before block `index` ([`commonmark`]), its pictures found through
    /// `resolve` ([`commonmark::beside`], [`commonmark::nowhere`]). One undo step; returns how
    /// many blocks it added. Inside a table they join the cell of the block before them.
    pub fn import_markdown(
        &self,
        index: usize,
        markdown: &str,
        resolve: &commonmark::Resolve<'_>,
    ) -> Result<usize> {
        self.mutate(|state| {
            if index > state.doc.blocks.len() {
                return Err(Error::Refused(tr!(
                    "{address} is past the end",
                    address = loc::format(index)
                )));
            }
            let mut blocks = commonmark::parse(markdown, &mut state.doc, resolve);
            if let Some(cell) = cell_at(&state.doc.blocks, index) {
                into_cell(&mut blocks, &cell)?;
            }
            if state.doc.markdown.is_none() {
                let mut read = crate::Document::empty();
                read.page = state.doc.page;
                read.blocks = blocks;
                size_pictures(&mut read);
                blocks = read.blocks;
            }
            let count = blocks.len();
            if count == 0 {
                return Ok(0);
            }
            let batch = blocks
                .into_iter()
                .enumerate()
                .map(|(n, block)| Action::InsertBlock {
                    index: index + n,
                    block: Box::new(block),
                })
                .collect();
            Self::commit(state, Action::Batch(batch))?;
            Ok(count)
        })
    }

    /// The blocks in `range` as CommonMark ([`commonmark::export`]), and the pictures it names,
    /// for the caller to write where `pictures` said. An index is left out: Markdown has no
    /// pages to number, and a reader of it has its own outline.
    pub fn export_markdown(
        &self,
        range: Range<usize>,
        pictures: &commonmark::Pictures,
    ) -> Result<commonmark::Exported> {
        let state = self.state.read().unwrap();
        let doc = state.committed();
        if range.start > range.end || range.end > doc.blocks.len() {
            return Err(Error::Refused(
                tr!("that range runs past the end").to_owned(),
            ));
        }
        Ok(commonmark::export(&doc, range, pictures))
    }

    /// The table the block at `index` is in — where it starts and ends, its size, its name — or
    /// `None`, derived from the cells (`Document::table_extent`).
    pub fn table(&self, index: usize) -> Option<Table> {
        let state = self.state.read().unwrap();
        let blocks = state.doc.table(index)?;
        let (rows, columns) = state.doc.table_extent(blocks.clone());
        let name = state.doc.block(blocks.start)?.cell.as_ref()?.table.clone();
        let header = state.doc.table_looks.get(&name).map(|l| &l.header_rows);
        Some(Table {
            blocks,
            rows,
            columns,
            header_rows: (0..rows)
                .take_while(|row| header.is_some_and(|header| header.contains(row)))
                .count() as u32,
            name,
        })
    }

    /// Make the first `rows` rows of the table the block at `index` is in its heading rows, which
    /// repeat on every page it goes on over; none with 0. One undo step.
    pub fn set_header_rows(&self, index: usize, rows: u32) -> Result<()> {
        self.mutate(|state| {
            sayable(state, Some(tr!("a repeated heading row")))?;
            let Some(blocks) = state.doc.table(index) else {
                return Err(Error::Refused(tr!(
                    "{address} is not in a table",
                    address = loc::format(index)
                )));
            };
            let (count, _) = state.doc.table_extent(blocks.clone());
            if rows > count {
                return Err(Error::Refused(tr!(
                    "the table has only {count} rows",
                    count = count
                )));
            }
            let cell = state.doc.blocks[blocks.start].cell.as_ref();
            let table = cell.map_or_default(|cell| cell.table.clone());
            let rows: std::collections::BTreeSet<u32> = (0..rows).collect();
            let now = state.doc.table_looks.get(&table).map(|l| &l.header_rows);
            if now.map_or(rows.is_empty(), |now| *now == rows) {
                return Ok(());
            }
            Self::commit(state, Action::SetHeaderRows { table, rows })
        })
    }

    /// Make one cell of the ones between the blocks at `from` and `to` of one table: the smallest
    /// rectangle holding both, and every cell it would cut. Their blocks follow each other in
    /// reading order, those with nothing in them left out. Returns the cell's first block. One
    /// undo step.
    pub fn merge_cells(&self, from: usize, to: usize) -> Result<usize> {
        self.mutate(|state| {
            sayable(state, Some(tr!("merged cells")))?;
            let refused = |why: &str| Err(Error::Refused(why.to_owned()));
            let table = state.doc.table(from);
            let Some(table) = table.filter(|table| table.contains(&to)) else {
                return refused(tr!("only cells of one table can be merged"));
            };
            let was = &state.doc.blocks[table.clone()];
            let cells = || was.iter().filter_map(|block| block.cell.as_ref());
            let ends: Vec<&Cell> = [from, to]
                .iter()
                .filter_map(|at| state.doc.blocks[*at].cell.as_ref())
                .collect();
            let Some(area) = enclosing(cells(), &ends) else {
                return refused(tr!("only cells of one table can be merged"));
            };
            let inside = |cell: &Cell| area.covers(cell.row, cell.column);
            if cells()
                .filter(|cell| inside(cell))
                .all(|cell| cell.is_same(ends[0]))
            {
                return refused(tr!("select the cells to merge"));
            }
            let look = state.doc.table_looks.get(&area.table);
            let mut heading = (area.row..area.row + area.rows_spanned)
                .map(|row| look.is_some_and(|look| look.header_rows.contains(&row)));
            let first = heading.next();
            if !heading.all(|row| Some(row) == first) {
                return refused(tr!("a heading row cannot be merged with a row under it"));
            }

            let (merged, others): (Vec<Block>, Vec<Block>) = was
                .iter()
                .cloned()
                .partition(|block| block.cell.as_ref().is_some_and(inside));
            let mut kept: Vec<Block> = merged
                .iter()
                .filter(|b| !says_nothing(b))
                .cloned()
                .collect();
            if kept.is_empty() {
                kept.extend(merged.into_iter().take(1));
            }
            for block in &mut kept {
                block.cell = Some(area.clone());
            }
            let mut now = others;
            now.extend(kept);
            now.sort_by_key(place);
            let first = Some((area.row, area.column));
            let head = now.iter().take_while(|block| place(block) != first).count();
            let mut batch = vec![Action::SetTable {
                look: look.cloned().map(Box::new),
                table: area.table.clone(),
                name: tr_later!("Merge Cells"),
            }];
            batch.extend(changes(was, now, table.start));
            Self::commit(state, Action::Batch(batch))?;
            Ok(table.start + head)
        })
    }

    /// Split the merged cell the block at `index` is in back into the cells it covers: its content
    /// stays in the first, and the others are empty, in the style of its first block. One undo
    /// step.
    pub fn unmerge_cells(&self, index: usize) -> Result<()> {
        self.mutate(|state| {
            sayable(state, Some(tr!("unmerged cells")))?;
            let (Some(own), Some(table)) = (state.doc.cell_blocks(index), state.doc.table(index))
            else {
                return Err(Error::Refused(tr!(
                    "{address} is not in a table",
                    address = loc::format(index)
                )));
            };
            let style = state.doc.blocks[own.start].style.clone();
            let Some(cell) = state.doc.blocks[index]
                .cell
                .clone()
                .filter(|c| c.area() > 1)
            else {
                return Err(Error::Refused(tr!("that cell is not merged").to_owned()));
            };
            let mut now = state.doc.blocks[table.clone()].to_vec();
            for block in &mut now[own.start - table.start..own.end - table.start] {
                block.cell = Some(Cell::new(cell.table.clone(), cell.row, cell.column));
            }
            for row in cell.row..cell.row + cell.rows_spanned.max(1) {
                for column in cell.column..cell.column + cell.columns_spanned.max(1) {
                    let mut taken = now.iter().filter_map(|block| block.cell.as_ref());
                    if taken.any(|cell| cell.covers(row, column)) {
                        continue;
                    }
                    let mut block = Block::new(state.doc.next_id(), BlockKind::Paragraph);
                    block.style.clone_from(&style);
                    block.cell = Some(Cell::new(cell.table.clone(), row, column));
                    now.push(block);
                }
            }
            now.sort_by_key(place);
            let look = state.doc.table_looks.get(&cell.table);
            let mut batch = vec![Action::SetTable {
                look: look.cloned().map(Box::new),
                table: cell.table,
                name: tr_later!("Unmerge Cells"),
            }];
            let was = &state.doc.blocks[table.clone()];
            batch.extend(changes(was, now, table.start));
            Self::commit(state, Action::Batch(batch))
        })
    }

    /// How wide each column of the table the block at `index` is in is drawn, in millimetres;
    /// `None` outside a table.
    pub fn column_widths(&self, index: usize) -> Option<Vec<f64>> {
        let state = self.state.read().unwrap();
        Some(column_widths(&state.doc, index)?.1)
    }

    /// Make column `column` (from 0) of the table the block at `index` is in `width` millimetres
    /// wide. The table keeps its width: the next column, or the one before the last, gives or
    /// takes the difference, and neither may end narrower than 5 mm. One undo step.
    pub fn set_column_width(&self, index: usize, column: u32, width: f64) -> Result<()> {
        self.set_columns(index, |mut widths| {
            let at = column as usize;
            let (other, from, to) = column_reach(&widths, at)?;
            let both = widths[at] + widths[other];
            // A width as it is shown, in tenths of a millimetre, is never just out of reach.
            if !(from - 0.05..=to + 0.05).contains(&width) {
                return Err(tr!(
                    "a column beside another {both} cm wide in all can be {from} to {to} cm wide",
                    both = format!("{:.1}", both / 10.0),
                    from = format!("{:.1}", from / 10.0),
                    to = format!("{:.1}", to / 10.0)
                ));
            }
            widths[at] = width.clamp(from, to);
            widths[other] = both - widths[at];
            Ok(widths)
        })
    }

    /// Make the columns of the table the block at `index` is in equally wide. One undo step.
    pub fn equal_columns(&self, index: usize) -> Result<()> {
        self.set_columns(index, |widths| Ok(vec![1.0; widths.len()]))
    }

    fn set_columns(
        &self,
        index: usize,
        change: impl FnOnce(Vec<f64>) -> std::result::Result<Vec<f64>, String>,
    ) -> Result<()> {
        self.mutate(|state| {
            sayable(state, Some(tr!("column widths")))?;
            let Some((table, widths)) = column_widths(&state.doc, index) else {
                return Err(Error::Refused(tr!(
                    "{address} is not in a table",
                    address = loc::format(index)
                )));
            };
            let columns = change(widths.clone()).map_err(Error::Refused)?;
            if crate::table_look::same_shares(&columns, &widths) {
                return Ok(());
            }
            Self::commit(state, Action::SetTableColumns { table, columns })
        })
    }

    /// Insert a block before `index`. `index == block_count()` appends. Inside a table it joins
    /// the cell of the block before it.
    pub fn insert(&self, index: usize, kind: BlockKind, text: &str) -> Result<()> {
        self.mutate(|state| {
            let id = state.doc.next_id();
            let mut block = Block::new(id, kind);
            block.cell = cell_at(&state.doc.blocks, index);
            if !text.is_empty() {
                block.runs.push(Run::plain(text));
            }
            // Inside a section when both neighbours are, or a regenerate would split the section
            // around it.
            let section = |at: Option<usize>| at.and_then(|i| state.doc.blocks.get(i)?.section);
            let before = section(index.checked_sub(1));
            if before.is_some() && before == section(Some(index)) {
                block.section = before;
            }
            Self::commit(
                state,
                Action::InsertBlock {
                    index,
                    block: Box::new(block),
                },
            )
        })
    }

    /// Delete a run of blocks. One [`Action::Batch`], so it is one undo step. A table cell losing
    /// its last block keeps an empty one, unless the whole table goes.
    pub fn delete(&self, blocks: Range<usize>) -> Result<usize> {
        self.mutate(|state| {
            if blocks.end > state.doc.blocks.len() {
                return Err(Error::Refused(
                    tr!("that range runs past the end").to_owned(),
                ));
            }
            let mut batch = Vec::new();
            let mut index = blocks.start;
            for at in blocks.clone() {
                let block = &state.doc.blocks[at];
                let emptied = state.doc.cell_blocks(at).is_some_and(|cell| {
                    cell.start == at
                        && cell.end <= blocks.end
                        && !crate::whole_table(&state.doc, at, &blocks)
                });
                if emptied {
                    let block = Box::new(Block {
                        runs: Vec::new(),
                        ..block.clone()
                    });
                    batch.push(Action::SetBlock { index, block });
                    index += 1;
                } else {
                    // Each removal shifts the rest down, so the same index removes the next one.
                    batch.push(Action::RemoveBlock { index });
                }
            }
            Self::commit(state, Action::Batch(batch))?;
            Ok(blocks.len())
        })
    }

    /// [`App::set_kinds`] for one block, asking for no named style.
    pub fn set_kind(&self, index: usize, kind: BlockKind) -> Result<()> {
        self.set_kinds(index..index + 1, &kind, None).map(|_| ())
    }

    /// Make every block in `blocks` a paragraph, heading or list item, wearing `style` when one is
    /// asked for (`Title`). With none, [`named_style_for`] says what each keeps wearing. The outline
    /// is implied by nothing else (`doc/odt-format.md` §2). One undo step; returns how many changed.
    pub fn set_kinds(
        &self,
        blocks: Range<usize>,
        kind: &BlockKind,
        style: Option<&str>,
    ) -> Result<usize> {
        self.mutate(|state| {
            let literal = style.is_none_or(|style| markdown::is_literal(Some(style)));
            sayable(state, (!literal).then_some(tr!("a named style")))?;
            let mut batch = Vec::new();
            for index in blocks {
                let mut block = block_at(state, index)?;
                if generated(state, index) {
                    continue;
                }
                let wears = named_style_for(block.style.as_deref(), style);
                if block.kind != *kind || block.style != wears {
                    block.kind = kind.clone();
                    block.style = wears;
                    batch.push(Action::SetBlock {
                        index,
                        block: Box::new(block),
                    });
                }
            }
            let changed = batch.len();
            if changed > 0 {
                Self::commit(state, Action::Batch(batch))?;
            }
            Ok(changed)
        })
    }

    /// Make a list of the blocks in `range`, numbered or bulleted. One already in a list switches
    /// that list: every item beside it at its depth, not the lists nested in them. A `Title` or
    /// `Subtitle` goes, as in any other change of kind. One undo step.
    pub fn set_list(&self, range: Range<usize>, numbered: bool) -> Result<()> {
        self.mutate(|state| {
            let mut changed = BTreeMap::new();
            for index in range {
                let block = block_at(state, index)?;
                match block.kind {
                    BlockKind::ListItem { depth, .. } => {
                        for at in list_around(&state.doc.blocks, index) {
                            changed.insert(at, depth);
                        }
                    }
                    _ => {
                        changed.insert(index, 1);
                    }
                }
            }
            let mut batch = Vec::new();
            for (index, depth) in changed {
                let kind = BlockKind::ListItem { depth, numbered };
                let mut block = block_at(state, index)?;
                if block.kind != kind {
                    block.kind = kind;
                    block.style = named_style_for(block.style.as_deref(), None);
                    batch.push(Action::SetBlock {
                        index,
                        block: Box::new(block),
                    });
                }
            }
            if batch.is_empty() {
                return Ok(());
            }
            Self::commit(state, Action::Batch(batch))
        })
    }

    /// Move the section of the heading at `heading` to where the heading at `onto` is, as a heading
    /// dropped in an outline: before it when coming from below, after its section when coming from
    /// above. One undo step; returns where the section now is. Into itself is refused.
    pub fn move_section(&self, heading: usize, onto: usize) -> Result<Range<usize>> {
        let not_a_heading = || Error::Refused(tr!("that block is not a heading").to_owned());
        let from = self.section(heading).ok_or_else(not_a_heading)?;
        let target = self.section(onto).ok_or_else(not_a_heading)?;
        let up = match onto.cmp(&heading) {
            Ordering::Equal => return Ok(from),
            order => order.is_lt(),
        };
        if from.contains(&onto) {
            return Err(Error::Refused(
                tr!("a section cannot be moved into itself").to_owned(),
            ));
        }
        let to = if up { onto } else { target.end };
        let count = self.move_blocks(from, to)?;
        let start = if up { to } else { to - count };
        Ok(start..start + count)
    }

    /// Move the section `block` is in — under the last heading at or before it — past the heading
    /// before it, or with `down` past the section after it: [`App::move_section`] by keyboard.
    pub fn move_section_by(&self, block: usize, down: bool) -> Result<Range<usize>> {
        let headings: Vec<usize> = self.outline().into_iter().map(|h| h.index).collect();
        let at = headings
            .iter()
            .rposition(|&index| index <= block)
            .ok_or_else(|| Error::Refused(tr!("there is no heading above this").to_owned()))?;
        let heading = headings[at];
        let onto = if down {
            self.section(heading)
                .and_then(|section| headings.iter().find(|&&index| index >= section.end))
        } else {
            at.checked_sub(1).and_then(|before| headings.get(before))
        };
        let onto = *onto.ok_or_else(|| {
            Error::Refused(
                if down {
                    tr!("this is the last section")
                } else {
                    tr!("this is the first section")
                }
                .to_owned(),
            )
        })?;
        self.move_section(heading, onto)
    }

    /// Move a run of blocks so it starts at `to`, an index in the document before the move. Moving
    /// a range into itself is refused. A cell's blocks move within their cell and a table moves
    /// whole; text moved into a table joins the cell of the block before it.
    pub fn move_blocks(&self, blocks: Range<usize>, to: usize) -> Result<usize> {
        self.mutate(|state| {
            if blocks.end > state.doc.blocks.len() || to > state.doc.blocks.len() {
                return Err(Error::Refused(
                    tr!("that range runs past the end").to_owned(),
                ));
            }
            if to > blocks.start && to < blocks.end {
                return Err(Error::Refused(
                    tr!("a range cannot be moved into the middle of itself").to_owned(),
                ));
            }
            let mut moved: Vec<Block> = state.doc.blocks[blocks.clone()].to_vec();
            let count = moved.len();
            let within = state.doc.cell_blocks(blocks.start).is_some_and(|cell| {
                blocks.end <= cell.end && (cell.start..=cell.end).contains(&to)
            });
            if to != blocks.start && to != blocks.end && !within {
                let split = |at| {
                    state
                        .doc
                        .block(at)
                        .is_some_and(|block| block.cell.is_some())
                        && !crate::whole_table(&state.doc, at, &blocks)
                };
                if blocks.clone().any(split) {
                    return Err(Error::Refused(
                        tr!("a cell's text cannot leave its cell: move the whole table").to_owned(),
                    ));
                }
                if let Some(cell) = cell_at(&state.doc.blocks, to) {
                    into_cell(&mut moved, &cell)?;
                }
            }
            let mut batch: Vec<Action> = (0..count)
                .map(|_| Action::RemoveBlock {
                    index: blocks.start,
                })
                .collect();
            // After the removals, indices past the range have shifted down by its length.
            let landing = if to > blocks.start { to - count } else { to };
            for (offset, block) in moved.into_iter().enumerate() {
                batch.push(Action::InsertBlock {
                    index: landing + offset,
                    block: Box::new(block),
                });
            }
            Self::commit(state, Action::Batch(batch))?;
            Ok(count)
        })
    }
}

/// Where in its table a block is: the order a table's blocks are in.
pub(super) fn place(block: &Block) -> Option<(u32, u32)> {
    let cell = block.cell.as_ref()?;
    Some((cell.row, cell.column))
}

/// The rectangle holding `ends`, two cells of a table, grown until it cuts none of its `cells`.
fn enclosing<'a>(cells: impl Iterator<Item = &'a Cell> + Clone, ends: &[&Cell]) -> Option<Cell> {
    let end = |cell: &Cell| {
        (
            cell.row + cell.rows_spanned.max(1),
            cell.column + cell.columns_spanned.max(1),
        )
    };
    let around = |a: Cell, b: &Cell| {
        let (row, column) = (a.row.min(b.row), a.column.min(b.column));
        let (one, other) = (end(&a), end(b));
        Cell {
            row,
            column,
            rows_spanned: one.0.max(other.0) - row,
            columns_spanned: one.1.max(other.1) - column,
            ..a
        }
    };
    let (first, rest) = ends.split_first()?;
    let mut area = rest.iter().fold((*first).clone(), |a, b| around(a, b));
    loop {
        let cut = cells.clone().filter(|cell| {
            let (bottom, right) = end(cell);
            let (below, beyond) = end(&area);
            cell.row < below && cell.column < beyond && bottom > area.row && right > area.column
        });
        let grown = cut.fold(area.clone(), around);
        if grown == area {
            return Some(area);
        }
        area = grown;
    }
}

/// Whether a block is an empty paragraph, which a merged cell has no use for.
fn says_nothing(block: &Block) -> bool {
    let nothing = |run: &Run| matches!(run, Run::Text { text, .. } if text.is_empty());
    block.kind == BlockKind::Paragraph && !block.page_break && block.runs.iter().all(nothing)
}

/// The changes that make a table's blocks, `was`, those of `now`, the table starting at `start`: a
/// block goes on being the one with its id.
pub(super) fn changes(was: &[Block], now: Vec<Block>, start: usize) -> Vec<Action> {
    let had: HashMap<BlockId, &Block> = was.iter().map(|block| (block.id, block)).collect();
    let left: HashSet<BlockId> = now.iter().map(|block| block.id).collect();
    let mut batch: Vec<Action> = (was.iter().enumerate().rev())
        .filter(|(_, block)| !left.contains(&block.id))
        .map(|(at, _)| Action::RemoveBlock { index: start + at })
        .collect();
    let kept = was.iter().map(|block| block.id);
    let mut order: Vec<BlockId> = kept.filter(|id| left.contains(id)).collect();
    for (at, block) in now.into_iter().enumerate() {
        let (index, id) = (start + at, block.id);
        let same = had.get(&id).is_some_and(|had| **had == block);
        let block = Box::new(block);
        if order.get(at) == Some(&id) {
            if !same {
                batch.push(Action::SetBlock { index, block });
            }
            continue;
        }
        if had.contains_key(&id)
            && let Some(from) = order.iter().position(|other| *other == id)
        {
            order.remove(from);
            batch.push(Action::RemoveBlock {
                index: start + from,
            });
        }
        order.insert(at, id);
        batch.push(Action::InsertBlock { index, block });
    }
    batch
}

/// The cell a block put at `index` joins: that of the block before it, when both sides of `index`
/// are in one table.
fn cell_at(blocks: &[Block], index: usize) -> Option<Cell> {
    let before = blocks.get(index.checked_sub(1)?)?.cell.as_ref()?;
    let after = blocks.get(index)?.cell.as_ref()?;
    (before.table == after.table).then(|| before.clone())
}

/// Puts `blocks` in `cell`, refusing a table among them.
fn into_cell(blocks: &mut [Block], cell: &Cell) -> Result<()> {
    if blocks.iter().any(|block| block.cell.is_some()) {
        return Err(Error::Refused(
            tr!("a table cannot hold a table").to_owned(),
        ));
    }
    for block in blocks {
        block.cell = Some(cell.clone());
    }
    Ok(())
}

/// Which of `block`'s runs is the picture starting at `at`'s offset.
fn image_run(block: &Block, at: Caret) -> Result<usize> {
    let mut start = 0;
    block
        .runs
        .iter()
        .position(|run| {
            let here = start;
            start += run.len();
            here == at.offset && matches!(run, Run::Image { .. })
        })
        .ok_or_else(|| {
            Error::Refused(tr!(
                "{address}+{offset} is not in front of a picture",
                address = loc::format(at.block),
                offset = at.offset
            ))
        })
}

/// The items of the list the one at `index` is in, at its depth: the run around it until an item
/// less deep, one of the other kind beside it, another table cell, or anything that is no item.
fn list_around(blocks: &[Block], index: usize) -> Vec<usize> {
    let here = &blocks[index];
    let BlockKind::ListItem { depth, .. } = here.kind else {
        return Vec::new();
    };
    let within = |other: &Block| match other.kind {
        BlockKind::ListItem { depth: of, .. } => {
            Cell::same(other.cell.as_ref(), here.cell.as_ref())
                && (of > depth || other.kind == here.kind)
        }
        _ => false,
    };
    let before = blocks[..index].iter().rev().take_while(|b| within(b));
    let first = index - before.count();
    (first..blocks.len())
        .take_while(|&at| within(&blocks[at]))
        .filter(|&at| blocks[at].kind == here.kind)
        .collect()
}
