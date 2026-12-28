// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A text view's caret, selection and an input method's composition, and every edit made at them.
//! A shell holds an [`Editor`] and draws it; an edit the core refuses comes back as its sentence.
//!
//! Motions about lines are asked of [`Lines`] — the printed pages in a window
//! (`grind_print::place`); about characters and words, [`super::step`] and [`super::word`].

use std::ops::Range;

use super::{self as caret, START};
use crate::style::CharStyle;
use crate::table_look::Axis;
use crate::{App, Caret};

/// What a motion moves by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// One character, across a block boundary at either end.
    Char(i8),
    /// One word: to the end of one going right, the start of one going left.
    Word(i8),
    /// One word as Windows moves: to the start of the next going right, of this one or the one
    /// before going left ([`super::word_start`]).
    WordStart(i8),
    /// Lines down (positive) or up, by the laid-out line.
    Line(isize),
    /// Pages down or up — a screenful of lines, less one.
    Page(isize),
    /// The visual ends of the caret's own line.
    LineStart,
    LineEnd,
    /// The ends of the caret's block, staying put at the end already reached.
    ParagraphStart,
    ParagraphEnd,
    /// The start of this block, or of the one before when already there; and its twin.
    ParagraphBack,
    ParagraphOn,
    /// The document's first and last caret positions.
    DocStart,
    DocEnd,
}

/// What an erase takes: a character, a word, to the line's end or the paragraph's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Char,
    Word,
    Line,
    Paragraph,
}

/// Text an input method has not committed yet: what it is, and which part of it the input
/// method has selected — the clause being converted, or where its own caret is — in characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composing {
    pub text: String,
    pub selected: Range<usize>,
}

/// The page's state between keystrokes.
#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    pub caret: Caret,
    /// Where a selection began; equal to `caret` when there is none.
    pub anchor: Caret,
    /// The x a run of vertical motions aims for — kept across them, dropped by anything else.
    pub goal_x: Option<f32>,
    /// What `App::type_markdown` said the next character must be set in — the style a closed
    /// `**span**` leaves behind, carried across keystrokes.
    pub resume: Option<CharStyle>,
    pub composing: Option<Composing>,
}

impl Default for Editor {
    fn default() -> Self {
        Editor {
            caret: START,
            anchor: START,
            goal_x: None,
            resume: None,
            composing: None,
        }
    }
}

/// Where the lines are: the page's answers to a motion by lines. The pages' in the window
/// (`grind_print::place`); the core's over `Faces` in a test.
pub trait Lines {
    /// The caret's x on its line — what a run of vertical motions aims for.
    fn x(&self, at: Caret) -> Option<f32>;
    /// `delta` lines from `at`, as near `goal` as each line allows.
    fn step(&self, at: Caret, delta: isize, goal: f32) -> Caret;
    /// The two ends of the caret's own line.
    fn bounds(&self, at: Caret) -> Option<(Caret, Caret)>;
}

/// The core's lines, through a `Faces` — what the tests move over.
#[cfg(test)]
pub(super) struct Core<'a>(pub &'a App, pub &'a dyn crate::Faces);

#[cfg(test)]
impl Lines for Core<'_> {
    fn x(&self, at: Caret) -> Option<f32> {
        self.0.caret_x(at, self.1).ok()
    }

    fn step(&self, at: Caret, delta: isize, goal: f32) -> Caret {
        self.0.caret_line(at, delta, goal, self.1).unwrap_or(at)
    }

    fn bounds(&self, at: Caret) -> Option<(Caret, Caret)> {
        self.0.caret_line_bounds(at, self.1).ok()
    }
}

impl Editor {
    /// The selection's two ends in document order, or `None` when nothing is selected.
    #[must_use]
    pub fn selection(&self) -> Option<(Caret, Caret)> {
        caret::selection(Some(self.anchor), self.caret)
    }

    /// Put the caret at `at`, extending the selection or collapsing it, and forget the goal
    /// column and any style pending for the next character — which belongs to where it was
    /// pressed.
    pub fn place(&mut self, at: Caret, extend: bool) {
        self.caret = at;
        if !extend {
            self.anchor = at;
        }
        self.goal_x = None;
        self.resume = None;
    }

    /// The caret put back somewhere real after the document changed under it — an undo, or
    /// another window's edit — clamped to the blocks and characters there now.
    pub fn clamp(&mut self, app: &App) {
        let clamp = |at: Caret| {
            let block = at.block.min(app.block_count().saturating_sub(1));
            Caret {
                block,
                offset: at.offset.min(caret::block_len(app, block)),
            }
        };
        self.caret = clamp(self.caret);
        self.anchor = clamp(self.anchor);
    }

    /// Where `motion` from the caret lands, without moving anything. `page` is how many lines a
    /// page is, which the view knows and this does not.
    pub fn moved(&self, app: &App, lines: &dyn Lines, motion: Motion, page: isize) -> Caret {
        let at = self.caret;
        let len = |block| caret::block_len(app, block);
        let vertical = |count: isize| {
            let goal = self.goal_x.or_else(|| lines.x(at)).unwrap_or(0.0);
            lines.step(at, count, goal)
        };
        match motion {
            Motion::Char(step) => caret::step(app, at, i32::from(step)),
            Motion::Word(step) => caret::word(app, at, i32::from(step)),
            Motion::WordStart(step) => caret::word_start(app, at, i32::from(step)),
            Motion::Line(lines) => vertical(lines),
            Motion::Page(pages) => vertical(pages * page.max(1)),
            Motion::LineStart | Motion::LineEnd => match lines.bounds(at) {
                Some((start, _)) if motion == Motion::LineStart => start,
                Some((_, end)) => end,
                None => at,
            },
            Motion::ParagraphStart => Caret { offset: 0, ..at },
            Motion::ParagraphEnd => Caret {
                offset: len(at.block),
                ..at
            },
            Motion::ParagraphBack => match at.offset {
                0 if at.block > 0 => Caret {
                    block: at.block - 1,
                    offset: 0,
                },
                _ => Caret { offset: 0, ..at },
            },
            Motion::ParagraphOn => {
                if at.offset == len(at.block) && at.block + 1 < app.block_count() {
                    Caret {
                        block: at.block + 1,
                        offset: len(at.block + 1),
                    }
                } else {
                    Caret {
                        offset: len(at.block),
                        ..at
                    }
                }
            }
            Motion::DocStart => START,
            Motion::DocEnd => caret::end(app),
        }
    }

    /// Move the caret by `motion`, extending the selection or collapsing it.
    ///
    /// **With a selection up and no Shift, ← and → collapse it** to its start or its end rather
    /// than moving from the caret, as every platform's text views do. The goal column survives a
    /// run of vertical motions and nothing else.
    pub fn navigate(
        &mut self,
        app: &App,
        lines: &dyn Lines,
        motion: Motion,
        extend: bool,
        page: isize,
    ) {
        if let (Motion::Char(step), false, Some((from, to))) = (motion, extend, self.selection()) {
            self.place(if step.is_negative() { from } else { to }, false);
            return;
        }
        let vertical = matches!(motion, Motion::Line(_) | Motion::Page(_));
        let goal = if vertical {
            self.goal_x.or_else(|| lines.x(self.caret))
        } else {
            None
        };
        let to = self.moved(app, lines, motion, page);
        self.place(to, extend);
        self.goal_x = goal;
    }

    /// `from..to` selected, the caret at `to` — a found word, say.
    pub fn select(&mut self, from: Caret, to: Caret) {
        self.anchor = from;
        self.caret = to;
        self.goal_x = None;
        self.resume = None;
    }

    /// Everything selected, the caret at the end.
    pub fn select_all(&mut self, app: &App) {
        self.select(START, caret::end(app));
    }

    /// The word around `at` selected — a double-click. [`crate::word`] owns what a word is.
    pub fn select_word(&mut self, app: &App, at: Caret) {
        let text = app.input_text(at.block).unwrap_or_default();
        let (start, end) = crate::word::around(&text, at.offset);
        let here = |offset| Caret {
            block: at.block,
            offset,
        };
        self.select(here(start), here(end));
    }

    /// The whole block `at` is in — a triple-click.
    pub fn select_block(&mut self, app: &App, at: Caret) {
        let here = |offset| Caret {
            block: at.block,
            offset,
        };
        self.select(here(0), here(caret::block_len(app, at.block)));
    }

    /// What is selected, as plain text — a block break between two blocks is a newline, which
    /// is what [`Editor::paste`] reads back as one.
    pub fn selected_text(&self, app: &App) -> Option<String> {
        let (from, to) = self.selection()?;
        let viewport = app.get_viewport(from.block..to.block + 1);
        let pieces: Vec<String> = viewport
            .iter()
            .map(|view| {
                let start = if view.index == from.block {
                    from.offset
                } else {
                    0
                };
                let end = if view.index == to.block {
                    to.offset
                } else {
                    usize::MAX
                };
                view.text
                    .chars()
                    .skip(start)
                    .take(end.saturating_sub(start))
                    .collect()
            })
            .collect();
        Some(pieces.join("\n"))
    }

    /// The selection as an HTML table, for the clipboard beside [`Editor::selected_text`], when it
    /// spans cells of one table: those cells' rows and columns, each cell whole. A spreadsheet
    /// pastes it as cells.
    #[must_use]
    pub fn selected_html(&self, app: &App) -> Option<String> {
        let (from, to) = self.selection()?;
        let viewport = app.get_viewport(from.block..to.block + 1);
        let cells: Vec<_> = viewport
            .iter()
            .map(|view| view.cell.as_ref().map(|cell| (cell, view.text.as_str())))
            .collect::<Option<_>>()?;
        let (first, _) = cells.first()?;
        if cells.iter().any(|(cell, _)| cell.table != first.table)
            || cells
                .iter()
                .all(|(cell, _)| (cell.row, cell.column) == (first.row, first.column))
        {
            return None;
        }
        let rows = cells.iter().map(|(cell, _)| cell.row);
        let columns = cells.iter().map(|(cell, _)| cell.column);
        let (top, left) = (rows.clone().min()?, columns.clone().min()?);
        let (height, width) = (rows.max()? - top + 1, columns.max()? - left + 1);
        let mut grid = vec![vec![String::new(); width as usize]; height as usize];
        for (cell, text) in cells {
            let slot = &mut grid[(cell.row - top) as usize][(cell.column - left) as usize];
            if !slot.is_empty() {
                slot.push('\n');
            }
            slot.push_str(text);
        }
        Some(grind_core::table_to_html(&grid))
    }

    /// Erase what is selected, leaving the caret where it began. `Ok(true)` when there was a
    /// selection — every edit starts with this, since typing over a selection replaces it.
    pub fn drop_selection(&mut self, app: &App) -> Result<bool, String> {
        let Some((from, to)) = self.selection() else {
            return Ok(false);
        };
        app.erase(from, to).map_err(|error| error.to_string())?;
        self.place(from, false);
        Ok(true)
    }

    /// Type `text` at the caret through `App::type_markdown`, so `**bold**` is read as typed.
    /// Replaces a selection and a composition: this is an input method's commit.
    pub fn type_text(&mut self, app: &App, text: &str) -> Result<(), String> {
        self.composing = None;
        self.drop_selection(app)?;
        let resume = self.resume.take();
        let typed = app
            .type_markdown(self.caret, text, resume.as_ref())
            .map_err(|error| error.to_string())?;
        self.place(typed.caret, false);
        self.resume = typed.resume;
        Ok(())
    }

    /// Insert `text` as it is — no notation read — which is what a line break and a literal tab
    /// are, since `**` in a pasted sentence was typed by somebody else.
    pub fn insert_plain(&mut self, app: &App, text: &str) -> Result<(), String> {
        self.drop_selection(app)?;
        let at = self.caret;
        app.insert_text(at, text)
            .map_err(|error| error.to_string())?;
        self.place(
            Caret {
                block: at.block,
                offset: at.offset + text.chars().count(),
            },
            false,
        );
        Ok(())
    }

    /// Backspace, Delete and their relatives: what `unit` takes going `forward` or back. A selection is erased
    /// instead, whatever the unit. At a block's edge the character taken is the **break**
    /// between two blocks, which is `erase` across the boundary — one verb and one undo step.
    pub fn erase(
        &mut self,
        app: &App,
        lines: &dyn Lines,
        unit: Unit,
        forward: bool,
    ) -> Result<(), String> {
        if self.drop_selection(app)? {
            return Ok(());
        }
        let at = self.caret;
        let step = if forward { 1 } else { -1 };
        let other = match unit {
            Unit::Char => caret::step(app, at, step),
            Unit::Word => caret::word(app, at, step),
            Unit::Line => match lines.bounds(at) {
                Some((start, end)) => {
                    let edge = if forward { end } else { start };
                    // At the line's own edge already: the break before or after it, which is
                    // what a second erase-to-line-start at the front of a line does.
                    if edge == at {
                        caret::step(app, at, step)
                    } else {
                        edge
                    }
                }
                None => at,
            },
            Unit::Paragraph => {
                let edge = Caret {
                    offset: if forward {
                        caret::block_len(app, at.block)
                    } else {
                        0
                    },
                    ..at
                };
                // Killing to the end of a paragraph at its end joins the next one, as Emacs's kill does.
                if edge == at {
                    caret::step(app, at, step)
                } else {
                    edge
                }
            }
        };
        if other == at {
            // The very start or end of the document: nothing to erase.
            return Ok(());
        }
        let from = caret::erase_to(app, at, other).map_err(|error| error.to_string())?;
        self.place(from, false);
        Ok(())
    }

    /// A page break: the split Return makes, the second block starting a page — one undo step.
    pub fn break_page(&mut self, app: &App) -> Result<(), String> {
        self.composing = None;
        self.drop_selection(app)?;
        let at = self.caret;
        app.break_page(at).map_err(|error| error.to_string())?;
        self.place(
            Caret {
                block: at.block + 1,
                offset: 0,
            },
            false,
        );
        Ok(())
    }

    /// Return: one block becomes two, and the caret goes to the front of the second — or on an
    /// empty list item, the list is left (`App::enter`).
    pub fn split(&mut self, app: &App) -> Result<(), String> {
        self.drop_selection(app)?;
        let to = app.enter(self.caret).map_err(|error| error.to_string())?;
        self.place(to, false);
        Ok(())
    }

    /// Tab and Shift+Tab: structural where `crate::indent_kind` says there is structure to
    /// change — nesting a list item, un-nesting one, starting a list at the front of a block —
    /// and a literal `text:tab` otherwise.
    pub fn tab(&mut self, app: &App, back: bool) -> Result<(), String> {
        let index = self.caret.block;
        let kind = app
            .get_viewport(index..index + 1)
            .get(index)
            .map(|view| view.kind.clone());
        let by = if back { -1 } else { 1 };
        match kind.and_then(|kind| crate::indent_kind(&kind, self.caret.offset, by)) {
            Some(kind) => app.set_kind(index, kind).map_err(|error| error.to_string()),
            None if !back => self.insert_plain(app, "\t"),
            None => Ok(()),
        }
    }

    /// Paste `text` at the caret, replacing the selection; a newline (`\r\n` or `\n`) becomes a
    /// block break.
    ///
    /// ponytail: one `split_block` and one `insert_text` per line, so a pasted paragraph is as
    /// many undo steps as pieces; `App` has no multi-block insert.
    pub fn paste(&mut self, app: &App, text: &str) -> Result<(), String> {
        self.composing = None;
        self.drop_selection(app)?;
        for (index, line) in text
            .split('\n')
            .map(|line| line.trim_end_matches('\r'))
            .enumerate()
        {
            if index > 0 {
                self.split(app)?;
            }
            if !line.is_empty() {
                self.insert_plain(app, line)?;
            }
        }
        Ok(())
    }

    /// A clipboard at the caret: an HTML table — which a spreadsheet, a word processor or a web
    /// page puts beside its text — becomes a table, beside the caret's block
    /// ([`App::paste_table`]), with the caret in its first cell. Anything else, and anything
    /// inside a table, is [`Editor::paste`]d as `text`.
    pub fn paste_rich(&mut self, app: &App, text: &str, html: Option<&str>) -> Result<(), String> {
        let cells = html
            .and_then(grind_core::table_from_html)
            .filter(|_| app.table(self.caret.block).is_none());
        let Some(cells) = cells else {
            return self.paste(app, text);
        };
        self.composing = None;
        self.drop_selection(app)?;
        let first = app
            .paste_table(self.caret, &cells)
            .map_err(|error| error.to_string())?;
        self.place(
            Caret {
                block: first,
                offset: 0,
            },
            false,
        );
        Ok(())
    }

    /// An input method's marked text: `text`, with `selected` of it selected, in characters.
    /// Empty text ends the composition with nothing committed — what an input method does when
    /// its composition is backspaced away.
    ///
    /// A selection is erased when a composition *starts*, since what is composed replaces it —
    /// the same rule as typing, taken one keystroke early because the input method has already
    /// begun.
    pub fn mark(&mut self, app: &App, text: &str, selected: Range<usize>) -> Result<(), String> {
        if text.is_empty() {
            self.end_composing(app);
            return Ok(());
        }
        if self.composing.is_none() {
            self.drop_selection(app)?;
        }
        app.compose(self.caret, text, self.resume.as_ref())
            .map_err(|error| error.to_string())?;
        let len = text.chars().count();
        self.composing = Some(Composing {
            text: text.to_owned(),
            selected: selected.start.min(len)..selected.end.min(len),
        });
        Ok(())
    }

    /// The composition taken out of the document with nothing committed.
    pub fn end_composing(&mut self, app: &App) {
        if self.composing.take().is_some() {
            let _ = app.compose(self.caret, "", None);
        }
    }

    /// `unmarkText`: the input method is done and the marked text stands as it is.
    pub fn unmark(&mut self, app: &App) -> Result<(), String> {
        match self.composing.take() {
            Some(composing) => self.type_text(app, &composing.text),
            None => Ok(()),
        }
    }

    /// Where the caret is drawn: inside the composition at the input method's own caret when
    /// there is one, and at [`Editor::caret`] otherwise.
    #[must_use]
    pub fn shown_caret(&self) -> Caret {
        match &self.composing {
            Some(composing) => Caret {
                offset: self.caret.offset + composing.selected.end,
                ..self.caret
            },
            None => self.caret,
        }
    }

    /// Undo or redo, and the caret where the change was ([`App::landed`]), or failing that
    /// somewhere real.
    pub fn history(&mut self, app: &App, undo: bool) -> bool {
        self.end_composing(app);
        let done = if undo { app.undo() } else { app.redo() };
        if let Some(caret) = app.landed().filter(|_| done) {
            self.caret = caret;
        }
        self.clamp(app);
        self.anchor = self.caret;
        self.resume = None;
        done
    }
}

impl Editor {
    /// The blocks a paragraph verb acts on: every one the selection touches, or the caret's.
    #[must_use]
    pub fn blocks(&self) -> std::ops::RangeInclusive<usize> {
        match self.selection() {
            Some((from, to)) => from.block..=to.block,
            None => self.caret.block..=self.caret.block,
        }
    }

    /// Format ▸ Paragraph ▸ Move Up or Move Down: those blocks swapped past their neighbour,
    /// in one `App::move_blocks` — one undo step — with the caret and the selection going with
    /// them. Refused at the top or the bottom, where there is nowhere to go.
    pub fn move_paragraphs(&mut self, app: &App, up: bool) -> Result<(), String> {
        crate::blocks::shift(app, self.blocks(), up)?;
        let step = |caret: &mut Caret| {
            if up {
                caret.block -= 1;
            } else {
                caret.block += 1;
            }
        };
        step(&mut self.caret);
        step(&mut self.anchor);
        Ok(())
    }

    /// Move Section Up or Down: the section the caret is in past its neighbour
    /// (`App::move_section_by`), one undo step, the caret going with it to its heading.
    pub fn move_section(&mut self, app: &App, up: bool) -> Result<(), String> {
        let moved = app
            .move_section_by(self.caret.block, !up)
            .map_err(|error| error.to_string())?;
        self.place(
            Caret {
                block: moved.start,
                offset: 0,
            },
            false,
        );
        Ok(())
    }

    /// Format ▸ Paragraph ▸ Delete: those blocks gone, in one `App::delete`, and the caret at the
    /// start of what followed them. Refused when they are every block there is, since a page
    /// always has somewhere for a caret to be (`Document::default`).
    pub fn delete_paragraphs(&mut self, app: &App) -> Result<(), String> {
        let block = crate::blocks::remove(app, self.blocks())?;
        self.place(Caret { block, offset: 0 }, false);
        Ok(())
    }

    /// Merge Cells: the table cells between the selection's ends made one (`App::merge_cells`),
    /// the caret at its start.
    pub fn merge_cells(&mut self, app: &App) -> Result<(), String> {
        let blocks = self.blocks();
        let block = app
            .merge_cells(*blocks.start(), *blocks.end())
            .map_err(|error| error.to_string())?;
        self.place(Caret { block, offset: 0 }, false);
        Ok(())
    }

    /// Unmerge Cells: the merged cell the caret is in made several again
    /// (`App::unmerge_cells`), the caret where it was.
    pub fn unmerge_cells(&mut self, app: &App) -> Result<(), String> {
        app.unmerge_cells(self.caret.block)
            .map_err(|error| error.to_string())?;
        self.place(self.caret, false);
        Ok(())
    }

    /// As many rows or columns as the selected cells cover put before them, or `after` them
    /// (`App::insert_table_lines`), the caret in the first new cell.
    pub fn insert_table_lines(&mut self, app: &App, axis: Axis, after: bool) -> Result<(), String> {
        let blocks = self.blocks();
        let done = app.insert_table_lines(axis, *blocks.start(), *blocks.end(), after);
        self.in_cell(done)
    }

    /// The rows or columns of the selected cells taken out (`App::delete_table_lines`).
    pub fn delete_table_lines(&mut self, app: &App, axis: Axis) -> Result<(), String> {
        let blocks = self.blocks();
        self.in_cell(app.delete_table_lines(axis, *blocks.start(), *blocks.end()))
    }

    /// The caret at the start of the block an edit of a table left it in.
    fn in_cell(&mut self, done: crate::Result<usize>) -> Result<(), String> {
        let block = done.map_err(|error| error.to_string())?;
        self.place(Caret { block, offset: 0 }, false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockKind, Fixed, Uniform};

    fn app(blocks: &[&str]) -> App {
        let app = App::new();
        for (index, text) in blocks.iter().enumerate() {
            match index {
                0 => app.set_text(0, text).unwrap(),
                _ => app.insert(index, BlockKind::Paragraph, text).unwrap(),
            }
        }
        app
    }

    fn at(block: usize, offset: usize) -> Caret {
        Caret { block, offset }
    }

    fn texts(app: &App) -> Vec<String> {
        app.get_viewport(0..app.block_count())
            .iter()
            .map(|view| view.text.clone())
            .collect()
    }

    /// Ten characters a line, one unit a line.
    fn faces() -> Uniform<'static> {
        Uniform::new(10.0, &Fixed)
    }

    /// Rows and columns come and go beside the caret, which ends in a cell; outside a table it
    /// stays, and the reason is said.
    #[test]
    fn table_lines_come_and_go_at_the_caret() {
        let app = app(&["before"]);
        let cells = [["a", "b"], ["c", "d"]].map(|row| row.map(str::to_owned).to_vec());
        app.insert_table_with(1, &cells, None).unwrap();
        let mut page = Editor::default();
        page.place(at(0, 3), false);
        for refused in [
            page.insert_table_lines(&app, Axis::Rows, true),
            page.delete_table_lines(&app, Axis::Rows),
        ] {
            assert!(refused.unwrap_err().contains("not in a table"));
        }
        assert_eq!(page.caret, at(0, 3));
        page.place(at(2, 1), false);
        page.insert_table_lines(&app, Axis::Rows, true).unwrap();
        assert_eq!(texts(&app)[1..7], ["a", "b", "", "", "c", "d"]);
        assert_eq!((page.caret.offset, page.selection()), (0, None));
        assert!((3..=4).contains(&page.caret.block), "{:?}", page.caret);
        page.delete_table_lines(&app, Axis::Rows).unwrap();
        assert_eq!(texts(&app)[1..5], ["a", "b", "c", "d"]);
        assert!((3..=4).contains(&page.caret.block), "{:?}", page.caret);
    }

    #[test]
    fn a_selection_is_the_two_ends_in_order_or_nothing() {
        let mut page = Editor::default();
        assert_eq!(page.selection(), None);
        page.caret = at(0, 5);
        page.anchor = at(1, 2);
        assert_eq!(page.selection(), Some((at(0, 5), at(1, 2))));
    }

    /// ← and → with a selection collapse it rather than moving; with Shift they extend.
    #[test]
    fn an_arrow_collapses_a_selection_to_its_end_on_that_side() {
        let app = app(&["hello world"]);
        let mut page = Editor::default();
        page.place(at(0, 2), false);
        page.navigate(&app, &Core(&app, &faces()), Motion::Char(1), true, 5);
        page.navigate(&app, &Core(&app, &faces()), Motion::Char(1), true, 5);
        assert_eq!(page.selection(), Some((at(0, 2), at(0, 4))));
        let mut left = page.clone();
        left.navigate(&app, &Core(&app, &faces()), Motion::Char(-1), false, 5);
        assert_eq!((left.caret, left.selection()), (at(0, 2), None));
        page.navigate(&app, &Core(&app, &faces()), Motion::Char(1), false, 5);
        assert_eq!((page.caret, page.selection()), (at(0, 4), None));
    }

    /// Down by a laid-out line, keeping the column across a short line.
    #[test]
    fn a_vertical_run_keeps_its_column() {
        // Ten characters a line: "the cat " / "sat" / then a short block / then a long one.
        let app = app(&["the cat sat", "ab", "0123456789"]);
        let mut page = Editor::default();
        page.place(at(0, 6), false);
        page.navigate(&app, &Core(&app, &faces()), Motion::Line(1), false, 5);
        assert_eq!(page.caret, at(0, 11), "the short second line's end");
        page.navigate(&app, &Core(&app, &faces()), Motion::Line(1), false, 5);
        assert_eq!(page.caret, at(1, 2));
        page.navigate(&app, &Core(&app, &faces()), Motion::Line(1), false, 5);
        assert_eq!(page.caret, at(2, 6), "back in the column it started in");
    }

    #[test]
    fn the_paragraph_motions_stay_or_cross() {
        let app = app(&["one", "two"]);
        let mut page = Editor::default();
        page.place(at(1, 2), false);
        assert_eq!(
            page.moved(&app, &Core(&app, &faces()), Motion::ParagraphStart, 5),
            at(1, 0)
        );
        assert_eq!(
            page.moved(&app, &Core(&app, &faces()), Motion::ParagraphEnd, 5),
            at(1, 3)
        );
        assert_eq!(
            page.moved(&app, &Core(&app, &faces()), Motion::ParagraphBack, 5),
            at(1, 0)
        );
        page.place(at(1, 0), false);
        assert_eq!(
            page.moved(&app, &Core(&app, &faces()), Motion::ParagraphStart, 5),
            at(1, 0),
            "stays"
        );
        assert_eq!(
            page.moved(&app, &Core(&app, &faces()), Motion::ParagraphBack, 5),
            at(0, 0),
            "crosses"
        );
        page.place(at(0, 3), false);
        assert_eq!(
            page.moved(&app, &Core(&app, &faces()), Motion::ParagraphOn, 5),
            at(1, 3)
        );
        assert_eq!(
            page.moved(&app, &Core(&app, &faces()), Motion::DocEnd, 5),
            at(1, 3)
        );
        assert_eq!(
            page.moved(&app, &Core(&app, &faces()), Motion::DocStart, 5),
            START
        );
    }

    #[test]
    fn a_motion_at_an_edge_of_the_document_or_a_line_stays() {
        let app = app(&["one", "two!", "0123 5678 abcd"]);
        let faces = faces();
        let moved = |from: Caret, motion| {
            let mut page = Editor::default();
            page.place(from, false);
            page.moved(&app, &Core(&app, &faces), motion, 2)
        };
        assert_eq!(moved(START, Motion::ParagraphBack), START);
        assert_eq!(moved(at(0, 1), Motion::ParagraphOn), at(0, 3));
        assert_eq!(moved(at(0, 3), Motion::ParagraphOn), at(1, 4));
        assert_eq!(moved(at(2, 14), Motion::ParagraphOn), at(2, 14));
        assert_eq!(moved(at(2, 12), Motion::LineStart), at(2, 10));
        assert_eq!(moved(at(2, 12), Motion::LineEnd), at(2, 14));
        assert_eq!(moved(at(0, 1), Motion::Page(1)), at(2, 1), "two lines");
    }

    #[test]
    fn everything_is_selected_from_the_first_character_to_the_last() {
        let app = app(&["one", "two"]);
        let mut page = Editor::default();
        page.select_all(&app);
        assert_eq!(page.selection(), Some((START, at(1, 3))));
        assert_eq!(page.caret, at(1, 3));
    }

    /// The cells a selection spans, from the first row and column it touches.
    #[test]
    fn a_selection_across_cells_is_their_part_of_the_table() {
        let app = app(&["before"]);
        app.insert_table(1, 3, 3, None).unwrap();
        for index in 1..10 {
            app.set_text(index, &format!("c{index}")).unwrap();
        }
        app.split_block(at(9, 1)).unwrap();
        let mut page = Editor::default();
        page.select(at(5, 0), at(10, 1));
        let html = page.selected_html(&app).unwrap();
        let cells = grind_core::table_from_html(&html).unwrap();
        assert_eq!(cells, [["", "c5", "c6"], ["c7", "c8", "c\n9"],]);
        page.select(at(6, 0), at(6, 2));
        assert_eq!(page.selected_html(&app), None, "one cell is text");
        page.select(at(9, 0), at(10, 1));
        assert_eq!(page.selected_html(&app), None, "nor two of its paragraphs");
        page.select(at(0, 0), at(3, 1));
        assert_eq!(page.selected_html(&app), None, "nor text and cells");
    }

    #[test]
    fn erasing_a_line_takes_what_is_before_or_after_the_caret_then_the_break() {
        let app = app(&["one", "two three"]);
        let faces = faces();
        let mut page = Editor::default();
        page.place(at(1, 4), false);
        let mut erase = |forward| {
            page.erase(&app, &Core(&app, &faces), Unit::Line, forward)
                .unwrap();
            (texts(&app), page.caret)
        };
        assert_eq!(erase(false), (vec!["one".into(), "three".into()], at(1, 0)));
        assert_eq!(erase(false), (vec!["onethree".into()], at(0, 3)));
        assert_eq!(erase(true), (vec!["one".into()], at(0, 3)));
        assert_eq!(erase(true), (vec!["one".into()], at(0, 3)));
    }

    #[test]
    fn a_page_break_splits_the_block_and_goes_to_the_second() {
        let app = app(&["zero", "onetwo"]);
        let mut page = Editor::default();
        page.place(at(1, 3), false);
        page.break_page(&app).unwrap();
        assert_eq!(texts(&app), ["zero", "one", "two"]);
        assert_eq!(page.caret, at(2, 0));
        assert!(app.starts_page(2));
    }

    #[test]
    fn shift_tab_lifts_an_item_and_types_nothing_in_a_paragraph() {
        let app = app(&["text"]);
        let mut page = Editor::default();
        page.place(at(0, 2), false);
        page.tab(&app, true).unwrap();
        assert_eq!(texts(&app), ["text"]);
        page.tab(&app, false).unwrap();
        assert_eq!(texts(&app), ["te\txt"]);
        let depth = || app.get_viewport(0..1).get(0).unwrap().kind.clone();
        app.set_kind(0, BlockKind::bullet(2)).unwrap();
        page.tab(&app, true).unwrap();
        assert_eq!(depth(), BlockKind::bullet(1));
        page.tab(&app, false).unwrap();
        assert_eq!(depth(), BlockKind::bullet(2));
    }

    #[test]
    fn marked_text_let_go_of_stands_as_typed() {
        let app = app(&["ab"]);
        let mut page = Editor::default();
        page.place(at(0, 1), false);
        page.mark(&app, "xy", 0..2).unwrap();
        page.unmark(&app).unwrap();
        assert_eq!(texts(&app), ["axyb"]);
        assert_eq!((page.caret, page.composing.is_none()), (at(0, 3), true));
    }

    #[test]
    fn a_section_moves_past_its_neighbour_with_the_caret() {
        let app = app(&["A", "a", "B", "b"]);
        for index in [0, 2] {
            app.set_kind(index, BlockKind::Heading { level: 1 })
                .unwrap();
        }
        let mut page = Editor::default();
        page.place(at(3, 1), false);
        page.move_section(&app, true).unwrap();
        assert_eq!(texts(&app), ["B", "b", "A", "a"]);
        assert_eq!(page.caret, START);
        page.move_section(&app, false).unwrap();
        assert_eq!(texts(&app), ["A", "a", "B", "b"]);
        assert_eq!(page.caret, at(2, 0));
    }

    /// `**bold**` typed a character at a time is bold, its markers gone, and what follows is
    /// not — the notation read as it is typed, across keystrokes.
    #[test]
    fn markdown_typed_a_key_at_a_time_formats_and_then_stops() {
        let app = app(&[""]);
        let mut page = Editor::default();
        for c in "say **this** and".chars() {
            page.type_text(&app, &c.to_string()).unwrap();
        }
        assert_eq!(texts(&app), ["say this and"]);
        let bold = |from, to| app.char_style(at(0, from), at(0, to)).unwrap().is_bold();
        assert!(bold(4, 8), "this");
        assert!(!bold(8, 12), " and");
        assert_eq!(page.caret, at(0, 12));
    }

    #[test]
    fn typing_over_a_selection_replaces_it() {
        let app = app(&["hello world"]);
        let mut page = Editor::default();
        page.place(at(0, 6), false);
        page.place(at(0, 11), true);
        page.type_text(&app, "there").unwrap();
        assert_eq!(texts(&app), ["hello there"]);
    }

    #[test]
    fn an_erase_takes_its_unit_and_at_an_edge_the_break() {
        let app = app(&["one two", "three"]);
        let mut page = Editor::default();
        page.place(at(1, 0), false);
        page.erase(&app, &Core(&app, &faces()), Unit::Char, false)
            .unwrap();
        assert_eq!(texts(&app), ["one twothree"], "the break between them");
        assert_eq!(page.caret, at(0, 7));
        page.erase(&app, &Core(&app, &faces()), Unit::Word, false)
            .unwrap();
        assert_eq!(texts(&app), ["one three"]);
        page.erase(&app, &Core(&app, &faces()), Unit::Paragraph, true)
            .unwrap();
        assert_eq!(texts(&app), ["one "], "⌃K to the end");
        page.place(START, false);
        page.erase(&app, &Core(&app, &faces()), Unit::Char, false)
            .unwrap();
        assert_eq!(texts(&app), ["one "], "nothing before the start");
    }

    #[test]
    fn return_splits_and_tab_nests_a_list_or_types_a_tab() {
        let app = app(&["ab"]);
        let mut page = Editor::default();
        page.place(at(0, 1), false);
        page.split(&app).unwrap();
        assert_eq!(texts(&app), ["a", "b"]);
        assert_eq!(page.caret, at(1, 0));
        page.place(at(0, 1), false);
        page.tab(&app, false).unwrap();
        assert_eq!(texts(&app), ["a\t", "b"], "mid-paragraph, a tab");
        app.set_kind(1, BlockKind::bullet(1)).unwrap();
        page.place(at(1, 0), false);
        page.tab(&app, false).unwrap();
        assert_eq!(
            app.get_viewport(1..2).get(1).unwrap().kind,
            BlockKind::bullet(2)
        );
    }

    #[test]
    fn a_copy_and_a_paste_carry_block_breaks_as_newlines() {
        let app = app(&["first line", "second"]);
        let mut page = Editor::default();
        page.place(at(0, 6), false);
        page.place(at(1, 3), true);
        assert_eq!(page.selected_text(&app).as_deref(), Some("line\nsec"));
        page.paste(&app, "A\r\nB").unwrap();
        assert_eq!(texts(&app), ["first A", "Bond"]);
        assert_eq!(page.caret, at(1, 1));
    }

    #[test]
    fn a_pasted_html_table_becomes_a_table_except_inside_one() {
        let app = app(&["intro"]);
        let mut page = Editor::default();
        page.place(at(0, 5), false);
        let html = "<table><tr><td>a</td><td>b</td></tr></table>";
        page.paste_rich(&app, "a\tb", Some(html)).unwrap();
        assert_eq!(texts(&app), ["intro", "a", "b"]);
        assert_eq!(page.caret, at(1, 0), "in the first cell");
        page.paste_rich(&app, "x\ty", Some(html)).unwrap();
        assert_eq!(
            texts(&app),
            ["intro", "x\tya", "b"],
            "a cell holds no table"
        );
        page.paste_rich(&app, "plain", None).unwrap();
        assert_eq!(texts(&app), ["intro", "x\typlaina", "b"]);
    }

    #[test]
    fn a_selection_across_cells_copies_as_an_html_table() {
        let app = app(&["intro"]);
        app.insert_table_with(
            1,
            &[vec!["a".into(), "b".into()], vec!["c".into(), "d".into()]],
            None,
        )
        .unwrap();
        let mut page = Editor::default();
        page.place(at(1, 0), false);
        page.place(at(3, 1), true);
        let html = page.selected_html(&app).expect("three cells");
        let mut lower = Editor::default();
        lower.place(at(2, 0), false);
        lower.place(at(4, 1), true);
        assert_eq!(
            grind_core::table_from_html(&lower.selected_html(&app).unwrap()),
            Some(vec![
                vec![String::new(), "b".into()],
                vec!["c".into(), "d".into()]
            ]),
            "b, c and d: two rows and two columns"
        );
        let words = ["a", "b", "c"].map(str::to_owned).to_vec();
        app.insert_table_with(5, &[words], None).unwrap();
        lower.place(at(6, 0), false);
        lower.place(at(7, 1), true);
        assert_eq!(
            grind_core::table_from_html(&lower.selected_html(&app).unwrap()),
            Some(vec![vec!["b".into(), "c".into()]]),
            "the end of a row, without what is left of it"
        );
        assert_eq!(
            grind_core::table_from_html(&html),
            Some(vec![
                vec!["a".into(), "b".into()],
                vec!["c".into(), String::new()]
            ])
        );
        page.place(at(1, 0), false);
        page.place(at(1, 1), true);
        assert_eq!(page.selected_html(&app), None, "within one cell is text");
        page.place(at(0, 0), false);
        page.place(at(2, 1), true);
        assert_eq!(
            page.selected_html(&app),
            None,
            "nor is a paragraph and a cell"
        );
    }

    /// Marked text is set in the document but is no edit; committing it types it, once, and an
    /// empty one ends the composition with nothing written.
    #[test]
    fn a_composition_is_no_edit_until_it_is_committed() {
        let app = app(&["caf"]);
        let saved = app.save_bytes(crate::Form::Flat).unwrap();
        let mut page = Editor::default();
        page.place(at(0, 3), false);
        page.mark(&app, "\u{b4}", 1..1).unwrap();
        assert_eq!(
            texts(&app),
            ["caf\u{b4}"],
            "set in the line while composing"
        );
        assert_eq!(
            app.save_bytes(crate::Form::Flat).unwrap(),
            saved,
            "and not saved"
        );
        assert_eq!(
            page.shown_caret(),
            at(0, 4),
            "the caret after the marked text"
        );
        page.type_text(&app, "é").unwrap();
        assert_eq!(texts(&app), ["café"]);
        assert_eq!(page.composing, None);
        page.mark(&app, "x", 0..1).unwrap();
        page.mark(&app, "", 0..0).unwrap();
        assert_eq!(
            (texts(&app), page.composing.clone()),
            (vec!["café".to_owned()], None)
        );
        page.mark(&app, "ok", 2..2).unwrap();
        page.unmark(&app).unwrap();
        assert_eq!(texts(&app), ["caféok"], "unmarking commits what is there");
    }

    #[test]
    fn an_undo_puts_the_caret_somewhere_that_still_exists() {
        let app = app(&["x"]);
        let mut page = Editor::default();
        page.place(at(0, 1), false);
        page.split(&app).unwrap();
        page.type_text(&app, "long line").unwrap();
        assert!(page.history(&app, true));
        assert_eq!(
            page.caret,
            at(1, 0),
            "the typing gone, its block still there"
        );
        assert!(page.history(&app, true));
        assert_eq!(page.caret, at(0, 0), "clamped into the one block left");
    }

    #[test]
    fn an_undo_and_a_redo_put_the_caret_where_the_change_was() {
        let app = app(&["one two", "three"]);
        let mut page = Editor::default();
        page.place(at(0, 3), false);
        page.type_text(&app, "s").unwrap();
        page.place(at(1, 5), false);
        assert!(page.history(&app, true));
        assert_eq!(page.caret, at(0, 3), "the letter gone");
        assert!(page.history(&app, false));
        assert_eq!(page.caret, at(0, 4), "after the letter that came back");

        let mut bold = crate::CharStyle::default();
        bold.set_bold(true);
        app.set_char_style(at(0, 0), at(0, 3), &bold).unwrap();
        page.place(at(1, 2), false);
        assert!(page.history(&app, true));
        assert_eq!(page.caret, at(1, 2), "no text changed, so it stays");
    }

    #[test]
    fn a_double_click_takes_the_word_and_a_triple_the_block() {
        let app = app(&["don't stop"]);
        let mut page = Editor::default();
        page.select_word(&app, at(0, 2));
        assert_eq!(page.selection(), Some((at(0, 0), at(0, 5))));
        page.select_block(&app, at(0, 7));
        assert_eq!(page.selection(), Some((at(0, 0), at(0, 10))));
        page.select_all(&app);
        assert_eq!(page.selection(), Some((START, at(0, 10))));
    }

    #[test]
    fn a_paragraph_moves_past_its_neighbour_and_the_caret_goes_with_it() {
        let app = app(&["one", "two", "three"]);
        let mut page = Editor::default();
        page.place(
            Caret {
                block: 1,
                offset: 2,
            },
            false,
        );
        page.move_paragraphs(&app, true).unwrap();
        assert_eq!(texts(&app), ["two", "one", "three"]);
        assert_eq!(
            page.caret,
            Caret {
                block: 0,
                offset: 2
            }
        );
        assert!(
            page.move_paragraphs(&app, true).is_err(),
            "already at the top"
        );
        page.move_paragraphs(&app, false).unwrap();
        page.move_paragraphs(&app, false).unwrap();
        assert_eq!(texts(&app), ["one", "three", "two"]);
        assert!(
            page.move_paragraphs(&app, false).is_err(),
            "already at the bottom"
        );
        assert!(app.undo(), "one undo step a move");
        assert_eq!(texts(&app), ["one", "two", "three"]);
    }

    #[test]
    fn deleting_paragraphs_keeps_one_and_lands_on_what_followed() {
        let app = app(&["one", "two", "three"]);
        let mut page = Editor::default();
        page.place(
            Caret {
                block: 0,
                offset: 1,
            },
            false,
        );
        page.place(
            Caret {
                block: 1,
                offset: 1,
            },
            true,
        );
        page.delete_paragraphs(&app).unwrap();
        assert_eq!(texts(&app), ["three"]);
        assert_eq!(
            page.caret,
            Caret {
                block: 0,
                offset: 0
            }
        );
        assert!(page.delete_paragraphs(&app).is_err(), "the last one stays");
    }

    #[test]
    fn the_selected_cells_merge_and_the_caret_goes_to_the_one_made() {
        let app = App::new();
        let cells = [["a", "b"], ["c", "d"]].map(|row| row.map(str::to_owned).to_vec());
        app.insert_table_with(0, &cells, None).unwrap();
        let mut editor = Editor::default();
        assert!(editor.merge_cells(&app).is_err(), "one cell");
        let at = |block| Caret { block, offset: 1 };
        editor.select(at(3), at(1));
        editor.merge_cells(&app).unwrap();
        assert_eq!(
            editor.caret,
            Caret {
                block: 1,
                offset: 0
            }
        );
        assert_eq!(editor.selection(), None);
        editor.place(at(2), false);
        editor.unmerge_cells(&app).unwrap();
        assert_eq!(editor.caret, at(2));
        assert!(editor.unmerge_cells(&app).is_err(), "several again");
    }
}
