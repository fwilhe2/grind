// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Editing by block: inserting, deleting, moving and retyping blocks, and the tables, pictures
//! and Markdown that arrive as blocks.

use crate::*;

impl App {
    /// Insert an image at a caret (`doc/text-core.md`'s `draw:frame` row): one [`Run::Image`]
    /// occupying one caret position, like a tab, so erasing, splitting and Backspace treat it as a
    /// whole. `mime` is a MIME type; `width` and `height` are optional ODF lengths (`"5cm"`),
    /// verbatim. With neither, the picture gets its own size (`picture::own_size`).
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
                (None, None) => {
                    let page = state.doc.page.unwrap_or_default();
                    picture::own_size(&data, page.width - page.left - page.right).unzip()
                }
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
                // An inserted image is anchored to its paragraph; a document's own anchor is kept
                // verbatim (`Run::Image::anchor`).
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
            let mut start = 0;
            let run = block.runs.iter_mut().find(|run| {
                let here = start;
                start += run.len();
                here == at.offset && matches!(run, Run::Image { .. })
            });
            let Some(Run::Image {
                title: old_title,
                description: old_description,
                ..
            }) = run
            else {
                return Err(Error::Xml(format!(
                    "{}+{} is not in front of a picture",
                    loc::format(at.block),
                    at.offset
                )));
            };
            let empty = |s: Option<String>| s.filter(|s| !s.is_empty());
            *old_title = empty(title);
            *old_description = empty(description);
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
            let page = state.doc.page.unwrap_or_default();
            let measure = page.width - page.left - page.right;
            let mut block = block_at(state, at.block)?;
            let mut start = 0;
            let run = block.runs.iter_mut().find(|run| {
                let here = start;
                start += run.len();
                here == at.offset && matches!(run, Run::Image { .. })
            });
            let Some(Run::Image {
                mime: old_mime,
                data: old_data,
                width,
                height,
                ..
            }) = run
            else {
                return Err(Error::Xml(format!(
                    "{}+{} is not in front of a picture",
                    loc::format(at.block),
                    at.offset
                )));
            };
            let (new_width, new_height) =
                picture::replaced_size(&data, width.as_deref(), height.as_deref(), measure);
            *old_mime = mime;
            *old_data = data;
            *width = new_width;
            *height = new_height;
            Self::commit(
                state,
                Action::SetBlock {
                    index: at.block,
                    block: Box::new(block),
                },
            )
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
                return Err(Error::Xml(
                    "a table needs at least one row and one column".to_owned(),
                ));
            }
            if index > state.doc.blocks.len() {
                return Err(Error::Xml(format!(
                    "{} is past the end",
                    loc::format(index)
                )));
            }
            let name = name.unwrap_or_else(|| unused_table_name(&state.doc));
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
            let block =
                state.doc.blocks.get(at.block).ok_or_else(|| {
                    Error::Xml(format!("{} is past the end", loc::format(at.block)))
                })?;
            if block.cell.is_some() {
                return Err(Error::Xml("a table cannot hold a table".to_owned()));
            }
            at.block + usize::from(at.offset > 0)
        };
        self.insert_table_with(index, cells, None)?;
        Ok(index)
    }

    /// Insert Markdown's blocks before block `index` ([`commonmark`]), its pictures found through
    /// `resolve` ([`commonmark::beside`], [`commonmark::nowhere`]). One undo step; returns how
    /// many blocks it added.
    pub fn import_markdown(
        &self,
        index: usize,
        markdown: &str,
        resolve: &commonmark::Resolve<'_>,
    ) -> Result<usize> {
        self.mutate(|state| {
            if index > state.doc.blocks.len() {
                return Err(Error::Xml(format!(
                    "{} is past the end",
                    loc::format(index)
                )));
            }
            let blocks = commonmark::parse(markdown, &mut state.doc, resolve);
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
        let blocks: Vec<Block> = doc
            .blocks
            .get(range)
            .ok_or_else(|| Error::Xml("that range runs past the end".to_owned()))?
            .iter()
            .filter(|block| block.generated.is_none())
            .cloned()
            .collect();
        Ok(commonmark::export(&blocks, pictures))
    }

    /// The table the block at `index` is in — where it starts and ends, its size, its name — or
    /// `None`, derived from the cells (`Document::table_extent`).
    pub fn table(&self, index: usize) -> Option<Table> {
        let state = self.state.read().unwrap();
        let blocks = state.doc.table(index)?;
        let (rows, columns) = state.doc.table_extent(blocks.clone());
        Some(Table {
            name: state.doc.block(blocks.start)?.cell.as_ref()?.table.clone(),
            blocks,
            rows,
            columns,
        })
    }

    /// Insert a block before `index`. `index == block_count()` appends.
    pub fn insert(&self, index: usize, kind: BlockKind, text: &str) -> Result<()> {
        self.mutate(|state| {
            let id = state.doc.next_id();
            let mut block = Block::new(id, kind);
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

    /// Delete a run of blocks. One [`Action::Batch`], so it is one undo step.
    pub fn delete(&self, blocks: Range<usize>) -> Result<usize> {
        self.mutate(|state| {
            if blocks.end > state.doc.blocks.len() {
                return Err(Error::Xml("that range runs past the end".to_owned()));
            }
            // Removing at the same index repeatedly: each removal shifts the rest down.
            let removed = blocks.len();
            let batch = (0..removed)
                .map(|_| Action::RemoveBlock {
                    index: blocks.start,
                })
                .collect();
            Self::commit(state, Action::Batch(batch))?;
            Ok(removed)
        })
    }

    /// Change what kind of block this is — paragraph, heading or list item. The outline is implied
    /// by nothing else (`doc/odt-format.md` §2).
    pub fn set_kind(&self, index: usize, kind: BlockKind) -> Result<()> {
        self.mutate(|state| {
            let mut block = block_at(state, index)?;
            block.kind = kind;
            Self::commit(
                state,
                Action::SetBlock {
                    index,
                    block: Box::new(block),
                },
            )
        })
    }

    /// Move the section of the heading at `heading` to where the heading at `onto` is, as a heading
    /// dropped in an outline: before it when coming from below, after its section when coming from
    /// above. One undo step; returns where the section now is. Into itself is refused.
    pub fn move_section(&self, heading: usize, onto: usize) -> Result<Range<usize>> {
        let not_a_heading = || Error::Xml("that block is not a heading".to_owned());
        let from = self.section(heading).ok_or_else(not_a_heading)?;
        let target = self.section(onto).ok_or_else(not_a_heading)?;
        if heading == onto {
            return Ok(from);
        }
        if from.contains(&onto) {
            return Err(Error::Xml(
                "a section cannot be moved into itself".to_owned(),
            ));
        }
        let to = if onto < heading { onto } else { target.end };
        let count = self.move_blocks(from.clone(), to)?;
        let start = if to > from.start { to - count } else { to };
        Ok(start..start + count)
    }

    /// Move the section `block` is in — under the last heading at or before it — past the heading
    /// before it, or with `down` past the section after it: [`App::move_section`] by keyboard.
    pub fn move_section_by(&self, block: usize, down: bool) -> Result<Range<usize>> {
        let headings: Vec<usize> = self.outline().into_iter().map(|h| h.index).collect();
        let at = headings
            .iter()
            .rposition(|&index| index <= block)
            .ok_or_else(|| Error::Xml("there is no heading above this".to_owned()))?;
        let heading = headings[at];
        let onto = if down {
            let end = self.section(heading).map_or(heading + 1, |s| s.end);
            headings.iter().find(|&&index| index >= end)
        } else {
            at.checked_sub(1).and_then(|before| headings.get(before))
        };
        let onto = *onto.ok_or_else(|| {
            Error::Xml(
                if down {
                    "this is the last section"
                } else {
                    "this is the first section"
                }
                .to_owned(),
            )
        })?;
        self.move_section(heading, onto)
    }

    /// Move a run of blocks so it starts at `to`, an index in the document before the move. Moving
    /// a range into itself is refused.
    pub fn move_blocks(&self, blocks: Range<usize>, to: usize) -> Result<usize> {
        self.mutate(|state| {
            if blocks.end > state.doc.blocks.len() || to > state.doc.blocks.len() {
                return Err(Error::Xml("that range runs past the end".to_owned()));
            }
            if to > blocks.start && to < blocks.end {
                return Err(Error::Xml(
                    "a range cannot be moved into the middle of itself".to_owned(),
                ));
            }
            let moved: Vec<Block> = state.doc.blocks[blocks.clone()].to_vec();
            let count = moved.len();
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
