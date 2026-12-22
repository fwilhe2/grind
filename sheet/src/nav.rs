// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where a motion moves the selection — the spreadsheet's navigation rules, as pure functions. A
//! shell decides only which key means which [`Motion`]. The selection is presentation state, an
//! anchor and an active cell; the document only sees two positions when something is done to a
//! range.

use crate::tracks::Sizes;
use crate::{App, MAX_COLS, MAX_ROWS, Pos};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Where a key wants the active cell to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// One cell.
    By(Dir),
    /// One screenful.
    Page(Dir),
    /// The next edge of the data — Ctrl+arrow (⌘-arrow on a Mac), and `data_edge` has the rule.
    Edge(Dir),
    /// Column A of this row.
    RowStart,
    /// The last used column, in this row.
    RowEnd,
    /// A1.
    SheetStart,
    /// The last used cell of the sheet.
    SheetEnd,
}

/// A key that moves the active cell, whichever toolkit reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Tab,
    Return,
}

/// What a key does to the active cell in every grid, and whether it extends the selection: an
/// arrow one cell and Ctrl+arrow to the edge of the data, Home and End the row's ends and with
/// Ctrl the sheet's, Page Up and Down a screenful — Shift extending each. Tab and Return walk the
/// sheet the way they do while typing, Shift reversing rather than extending; with Ctrl they are
/// not a motion.
#[must_use]
pub fn motion_for(key: Key, ctrl: bool, shift: bool) -> Option<(Motion, bool)> {
    let arrow = |dir| {
        Some((
            if ctrl {
                Motion::Edge(dir)
            } else {
                Motion::By(dir)
            },
            shift,
        ))
    };
    let walk =
        |back, forward| (!ctrl).then_some((Motion::By(if shift { back } else { forward }), false));
    match key {
        Key::Left => arrow(Dir::Left),
        Key::Right => arrow(Dir::Right),
        Key::Up => arrow(Dir::Up),
        Key::Down => arrow(Dir::Down),
        Key::Home if ctrl => Some((Motion::SheetStart, shift)),
        Key::Home => Some((Motion::RowStart, shift)),
        Key::End if ctrl => Some((Motion::SheetEnd, shift)),
        Key::End => Some((Motion::RowEnd, shift)),
        Key::PageUp => Some((Motion::Page(Dir::Up), shift)),
        Key::PageDown => Some((Motion::Page(Dir::Down), shift)),
        Key::Tab => walk(Dir::Left, Dir::Right),
        Key::Return => walk(Dir::Up, Dir::Down),
    }
}

/// An anchor and an active cell — the whole of what a selection is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// Where the selection started; a plain click puts both here.
    pub anchor: Pos,
    /// The cell that has the cursor, and the one an edit will land in.
    pub active: Pos,
}

impl Default for Selection {
    fn default() -> Self {
        Self::at(Pos::new(0, 0))
    }
}

impl Selection {
    #[must_use]
    pub fn at(pos: Pos) -> Self {
        Self {
            anchor: pos,
            active: pos,
        }
    }

    /// The selection as an inclusive rectangle, top-left first, as `App` methods take two
    /// positions.
    #[must_use]
    pub fn rect(&self) -> (Pos, Pos) {
        (
            Pos::new(
                self.anchor.row.min(self.active.row),
                self.anchor.col.min(self.active.col),
            ),
            Pos::new(
                self.anchor.row.max(self.active.row),
                self.anchor.col.max(self.active.col),
            ),
        )
    }

    #[must_use]
    pub fn contains(&self, row: u32, col: u32) -> bool {
        let (start, end) = self.rect();
        (start.row..=end.row).contains(&row) && (start.col..=end.col).contains(&col)
    }

    /// What a context menu opened over `clicked` — a cell, or a header's whole row or column — acts
    /// on: this selection when the click is inside it, else what was clicked.
    #[must_use]
    pub fn or_clicked(self, clicked: Self) -> Self {
        let (start, end) = clicked.rect();
        if self.contains(start.row, start.col) && self.contains(end.row, end.col) {
            self
        } else {
            clicked
        }
    }

    #[must_use]
    pub fn is_single(&self) -> bool {
        self.anchor == self.active
    }

    /// How many cells are inside — a `u64`, because a whole-sheet selection is not a `u32`.
    #[must_use]
    pub fn cells(&self) -> u64 {
        let (start, end) = self.rect();
        u64::from(end.row - start.row + 1) * u64::from(end.col - start.col + 1)
    }

    /// Every row of one column, with the active cell at the top so revealing it scrolls to the
    /// head of the column.
    #[must_use]
    pub fn whole_col(col: u32) -> Self {
        Self {
            anchor: Pos::new(MAX_ROWS - 1, col),
            active: Pos::new(0, col),
        }
    }

    #[must_use]
    pub fn whole_row(row: u32) -> Self {
        Self {
            anchor: Pos::new(row, MAX_COLS - 1),
            active: Pos::new(row, 0),
        }
    }

    /// Whether it is whole columns, from the first row to the last.
    #[must_use]
    pub fn is_cols(&self) -> bool {
        let (start, end) = self.rect();
        (start.row, end.row) == (0, MAX_ROWS - 1)
    }

    /// Whether it is whole rows, from the first column to the last.
    #[must_use]
    pub fn is_rows(&self) -> bool {
        let (start, end) = self.rect();
        (start.col, end.col) == (0, MAX_COLS - 1)
    }
}

/// What the sheet's occupied region is, as far as navigation cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    /// One past the last used row and column — `App::used_extent`, verbatim.
    pub rows: u32,
    pub cols: u32,
    /// How many rows a PageUp/PageDown moves — however many fit on screen.
    pub page: u32,
}

impl Extent {
    fn last_row(&self) -> u32 {
        self.rows.saturating_sub(1)
    }

    fn last_col(&self) -> u32 {
        self.cols.saturating_sub(1)
    }
}

/// Apply a motion, returning the selection it produces. `occupied` answers whether a cell holds
/// anything — from the document in a shell, from a set in a test.
pub fn moved(
    selection: Selection,
    motion: Motion,
    extend: bool,
    extent: Extent,
    occupied: &dyn Fn(Pos) -> bool,
) -> Selection {
    let from = selection.active;
    let page = extent.page.max(1);
    let active = match motion {
        Motion::By(dir) => step(from, dir, 1),
        Motion::Page(dir) => step(from, dir, page),
        Motion::Edge(dir) => data_edge(from, dir, extent, occupied),
        Motion::RowStart => Pos::new(from.row, 0),
        Motion::RowEnd => Pos::new(from.row, extent.last_col()),
        Motion::SheetStart => Pos::new(0, 0),
        Motion::SheetEnd => Pos::new(extent.last_row(), extent.last_col()),
    };
    if extend {
        Selection {
            anchor: selection.anchor,
            active,
        }
    } else {
        Selection::at(active)
    }
}

/// The rectangle an operation over `selection` acts on — a format, a style, a copy — when the
/// sheet uses rows `0..used.0` and columns `0..used.1`. Only a whole row or column is cut to the
/// part in use, so a header click followed by `€` or a copy does not mean a million rows. A
/// dragged rectangle past the last value is left as it is; an empty sheet still acts on the first
/// cell of the row or column.
#[must_use]
pub fn target(selection: Selection, used: (u32, u32)) -> (Pos, Pos) {
    let (start, end) = selection.rect();
    let (rows, cols) = used;
    let row = if start.row == 0 && end.row >= MAX_ROWS - 1 {
        end.row.min(rows.saturating_sub(1)).max(start.row)
    } else {
        end.row
    };
    let col = if start.col == 0 && end.col >= MAX_COLS - 1 {
        end.col.min(cols.saturating_sub(1)).max(start.col)
    } else {
        end.col
    };
    (start, Pos::new(row, col))
}

/// The fills Fill Down (`down`) or Fill Right makes over `selection`: each column's top cell
/// copied down the rest, or each row's leftmost across, as `(source, start, end)` for
/// [`App::fill`]. Nothing outside the selection is read.
///
/// ponytail: one `App::fill`, so one undo step, per line; a multi-source fill in the core is the
/// upgrade.
#[must_use]
pub fn fills(selection: Selection, down: bool) -> Vec<(Pos, Pos, Pos)> {
    let (start, end) = selection.rect();
    fill_lines(start, end, down)
}

/// [`fills`] over a rectangle, for a shell whose selection is not this type.
#[must_use]
pub fn fill_lines(start: Pos, end: Pos, down: bool) -> Vec<(Pos, Pos, Pos)> {
    match down {
        true if end.row > start.row => (start.col..=end.col)
            .map(|col| {
                (
                    Pos::new(start.row, col),
                    Pos::new(start.row + 1, col),
                    Pos::new(end.row, col),
                )
            })
            .collect(),
        false if end.col > start.col => (start.row..=end.row)
            .map(|row| {
                (
                    Pos::new(row, start.col),
                    Pos::new(row, start.col + 1),
                    Pos::new(row, end.col),
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Where a fill-handle drag points, given the selection and the cell under the pointer: which way
/// to fill and the last line. **One axis at a time**, the one the pointer left the selection
/// furthest on, a tie going vertical. `None` while the pointer is inside the selection.
#[must_use]
pub fn fill_target(start: Pos, end: Pos, at: Pos) -> Option<(Dir, u32)> {
    // Horizontals first, because `max_by_key` keeps the *last* of equal keys — which is how
    // the tie goes to the vertical.
    let (distance, dir, line) = [
        (at.col.saturating_sub(end.col), Dir::Right, at.col),
        (start.col.saturating_sub(at.col), Dir::Left, at.col),
        (at.row.saturating_sub(end.row), Dir::Down, at.row),
        (start.row.saturating_sub(at.row), Dir::Up, at.row),
    ]
    .into_iter()
    .max_by_key(|(distance, ..)| *distance)?;
    (distance > 0).then_some((dir, line))
}

/// What a fill from `start`..`end` to `line` covers, source included — the outline a
/// handle drag paints, and the selection it leaves behind.
#[must_use]
pub fn fill_rect(start: Pos, end: Pos, dir: Dir, line: u32) -> (Pos, Pos) {
    match dir {
        Dir::Down => (start, Pos::new(line, end.col)),
        Dir::Up => (Pos::new(line, start.col), end),
        Dir::Right => (start, Pos::new(end.row, line)),
        Dir::Left => (Pos::new(start.row, line), end),
    }
}

/// Where a double-click on the fill handle fills to: down the selection's columns as far as the
/// filled cells beside it go, the column on its left first, else the one on its right. `None`
/// when neither has anything in the row below the selection.
#[must_use]
pub fn fill_down_to(
    start: Pos,
    end: Pos,
    rows: u32,
    occupied: impl Fn(Pos) -> bool,
) -> Option<Pos> {
    let below = end.row.checked_add(1)?;
    let beside = [start.col.checked_sub(1), end.col.checked_add(1)];
    let col = beside
        .into_iter()
        .flatten()
        .find(|col| occupied(Pos::new(below, *col)))?;
    let last = (below..rows.max(below + 1))
        .take_while(|row| occupied(Pos::new(*row, col)))
        .last()?;
    Some(Pos::new(last, end.col))
}

/// Whether a cell of `sheet` holds anything, for [`moved`]'s `occupied`.
///
/// ponytail: a data edge across a sparse million-row sheet is a million point reads; the fix is a
/// used-extent walk in the core.
pub fn occupied(app: &App, sheet: usize) -> impl Fn(Pos) -> bool + '_ {
    move |pos| {
        let state = app.state.read().unwrap();
        state
            .doc
            .sheet(sheet)
            .is_some_and(|s| !s.get(pos).is_empty())
    }
}

/// Select All, one step a press: the island of filled cells around the selection, then that grown
/// to take in the nearest filled cell outside it and its island, until everything `sheet` uses is
/// selected, the active cell at A1, and last the whole sheet.
///
/// ponytail: the nearest cell is a scan of the used rectangle; fine at the sizes people press
/// Ctrl+A on, a walk of the column store if not.
pub fn all(app: &App, sheet: usize, current: Selection) -> Selection {
    let grown = {
        let state = app.state.read().unwrap();
        state.doc.sheet(sheet).and_then(|s| {
            let (start, end) = current.rect();
            let island = crate::chart::region_around(s, start, end);
            if island != (start, end) {
                return Some(island);
            }
            let (rows, cols) = (s.used_rows(), s.used_cols());
            let distance = |p: Pos| {
                let d = |v: u32, lo: u32, hi: u32| lo.saturating_sub(v).max(v.saturating_sub(hi));
                d(p.row, start.row, end.row).max(d(p.col, start.col, end.col))
            };
            let nearest = (0..rows)
                .flat_map(|row| (0..cols).map(move |col| Pos::new(row, col)))
                .filter(|&p| distance(p) > 0 && !s.get(p).is_empty())
                .min_by_key(|&p| distance(p))?;
            let start = Pos::new(start.row.min(nearest.row), start.col.min(nearest.col));
            let end = Pos::new(end.row.max(nearest.row), end.col.max(nearest.col));
            Some(crate::chart::region_around(s, start, end))
        })
    };
    let (rows, cols) = app.used_extent(sheet).unwrap_or((0, 0));
    let everything = (
        Pos::new(0, 0),
        Pos::new(rows.saturating_sub(1), cols.saturating_sub(1)),
    );
    if let Some((start, end)) = grown
        && (start, end) != everything
    {
        return Selection {
            anchor: end,
            active: start,
        };
    }
    if current.rect() == everything || rows == 0 {
        return Selection {
            anchor: Pos::new(MAX_ROWS - 1, MAX_COLS - 1),
            active: Pos::new(0, 0),
        };
    }
    Selection {
        anchor: everything.1,
        active: everything.0,
    }
}

/// Sort Ascending and Sort Descending (`doc/sort.md` §2.6): the selection, or the block around a
/// lone cell, by the active cell's column, a heading guessed. Answers the sorted range selected,
/// the active cell at its top-left.
pub fn sort(
    app: &App,
    sheet: usize,
    selection: Selection,
    descending: bool,
) -> crate::Result<Selection> {
    let (start, end) = selection.rect();
    let order = crate::SortOrder {
        keys: vec![crate::SortKey {
            col: selection.active.col,
            descending,
        }],
        header: None,
        case_sensitive: false,
    };
    let sorted = app.sort(sheet, start, end, &order)?;
    Ok(Selection {
        anchor: sorted.end,
        active: sorted.start,
    })
}

/// Insert empty rows or columns on `side` of the selection, as many as it spans — one when it is a
/// lone merged cell — and answer the selection moved onto them. Whole columns have no row to
/// insert beside, nor whole rows a column, and are refused.
pub fn insert(
    app: &App,
    sheet: usize,
    selection: Selection,
    side: Dir,
) -> crate::Result<Selection> {
    let (start, end) = selection.rect();
    // Past the whole of a merge, or the new lines would land inside it and stretch it.
    let last = match app.merge_at(sheet, selection.active)? {
        Some((_, merged)) if selection.is_single() => merged,
        _ => end,
    };
    let rows = end.row - start.row + 1;
    let cols = end.col - start.col + 1;
    let moved =
        |pos: Pos, at: Pos| Pos::new(pos.row - start.row + at.row, pos.col - start.col + at.col);
    let at = match side {
        Dir::Up | Dir::Down if selection.is_cols() => {
            return Err(crate::Error::BadSheet(
                "Select cells or rows to say where the rows go".to_owned(),
            ));
        }
        Dir::Left | Dir::Right if selection.is_rows() => {
            return Err(crate::Error::BadSheet(
                "Select cells or columns to say where the columns go".to_owned(),
            ));
        }
        Dir::Up | Dir::Left => start,
        Dir::Down => Pos::new(last.row + 1, start.col),
        Dir::Right => Pos::new(start.row, last.col + 1),
    };
    if at.row + rows > MAX_ROWS || at.col + cols > MAX_COLS {
        return Err(crate::Error::BadSheet(
            "The sheet ends here: there is no room after it".to_owned(),
        ));
    }
    match side {
        Dir::Up | Dir::Down => app.insert_rows(sheet, at.row, rows)?,
        Dir::Left | Dir::Right => app.insert_cols(sheet, at.col, cols)?,
    }
    Ok(Selection {
        anchor: moved(selection.anchor, at),
        active: moved(selection.active, at),
    })
}

/// Move the active cell off any hidden track it landed on, in the direction it was travelling: a
/// hidden track has no width, so a cursor on it is invisible. The anchor stays where it is, since
/// moving it would change what the selection covers.
#[must_use]
pub fn onto_visible(selection: Selection, motion: Motion, rows: &Sizes, cols: &Sizes) -> Selection {
    let (row_forward, col_forward) = match motion {
        Motion::By(dir) | Motion::Page(dir) | Motion::Edge(dir) => match dir {
            // Keep going the way the key pointed on the axis travelled; on the other, forwards.
            Dir::Up => (false, true),
            Dir::Left => (true, false),
            Dir::Down | Dir::Right => (true, true),
        },
        // Home and Ctrl+Home carry on leftwards past a hidden column A; End and Ctrl+End
        // rightwards.
        Motion::RowStart | Motion::SheetStart => (true, true),
        Motion::RowEnd | Motion::SheetEnd => (false, false),
    };
    let active = selection.active;
    let active = Pos::new(
        rows.nearest_visible(active.row, row_forward),
        cols.nearest_visible(active.col, col_forward),
    );
    if selection.is_single() {
        Selection::at(active)
    } else {
        Selection {
            anchor: selection.anchor,
            active,
        }
    }
}

/// The merge holding a cell, as its top-left and bottom-right cells, from the document.
pub fn merges(app: &App, sheet: usize) -> impl Fn(Pos) -> Option<(Pos, Pos)> + '_ {
    move |pos| app.merge_at(sheet, pos).ok().flatten()
}

/// Land a plain selection on a merge's top-left cell when it is inside one — what a click on a
/// covered cell means. An extended selection is left alone.
pub fn onto_merge(selection: Selection, merge_at: &dyn Fn(Pos) -> Option<(Pos, Pos)>) -> Selection {
    match merge_at(selection.active) {
        Some((anchor, _)) if selection.is_single() => Selection::at(anchor),
        _ => selection,
    }
}

/// One motion as every grid applies it: over the data ([`moved`], `page` rows to a page), then off
/// any hidden or filtered track, which is drawn as gone ([`onto_visible`]), then out of a merge
/// from its far edge ([`through_merges`]).
#[must_use]
pub fn apply(
    app: &App,
    sheet: usize,
    from: Selection,
    (motion, extend): (Motion, bool),
    page: u32,
    (rows, cols): (&Sizes, &Sizes),
) -> Selection {
    let (used_rows, used_cols) = app.used_extent(sheet).unwrap_or((0, 0));
    let extent = Extent {
        rows: used_rows,
        cols: used_cols,
        page,
    };
    let moved = moved(from, motion, extend, extent, &occupied(app, sheet));
    let moved = onto_visible(moved, motion, rows, cols);
    through_merges(from, moved, motion, &merges(app, sheet))
}

/// Tab and Enter: one cell `dir`wards as [`apply`] moves, and the column to remember for the next.
/// **Enter after a run of Tabs returns to the column the run started in**, which is how a table is
/// filled row by row; `origin` is that column, for the shell to drop when the cell changes any
/// other way.
#[must_use]
pub fn walk(
    app: &App,
    sheet: usize,
    from: Pos,
    dir: Dir,
    origin: Option<u32>,
    tracks: (&Sizes, &Sizes),
) -> (Selection, Option<u32>) {
    let (from, origin) = match dir {
        Dir::Left | Dir::Right => (from, Some(origin.unwrap_or(from.col))),
        Dir::Up | Dir::Down => (Pos::new(from.row, origin.unwrap_or(from.col)), None),
    };
    let motion = (Motion::By(dir), false);
    (
        apply(app, sheet, Selection::at(from), motion, 1, tracks),
        origin,
    )
}

/// [`moved`]'s result with merges taken into account: one step out of a merge leaves from its far
/// edge (Right from `B2:D2` lands on `E2`), and a landing inside a merge goes to its top-left
/// cell. An extended selection is left alone; growing it to whole merges is a gap
/// (`doc/not-doing.md` §3).
pub fn through_merges(
    before: Selection,
    after: Selection,
    motion: Motion,
    merge_at: &dyn Fn(Pos) -> Option<(Pos, Pos)>,
) -> Selection {
    if !after.is_single() {
        return after;
    }
    let mut active = after.active;
    if let (Motion::By(dir), Some((anchor, end))) = (motion, merge_at(before.active)) {
        let from = before.active;
        let inside = (anchor.row..=end.row).contains(&active.row)
            && (anchor.col..=end.col).contains(&active.col);
        if inside {
            let edge = match dir {
                Dir::Right => Pos::new(from.row, end.col),
                Dir::Down => Pos::new(end.row, from.col),
                Dir::Left => Pos::new(from.row, anchor.col),
                Dir::Up => Pos::new(anchor.row, from.col),
            };
            active = step(edge, dir, 1);
            // At the sheet's edge there is nowhere to go: stay on the merge.
            if merge_at(active).is_some_and(|(a, _)| a == anchor) {
                active = anchor;
            }
        }
    }
    onto_merge(Selection::at(active), merge_at)
}

/// `by` cells in a direction, stopping at the sheet's edges.
fn step(from: Pos, dir: Dir, by: u32) -> Pos {
    let (rows, cols) = (MAX_ROWS - 1, MAX_COLS - 1);
    match dir {
        Dir::Left => Pos::new(from.row, from.col.saturating_sub(by)),
        Dir::Right => Pos::new(from.row, from.col.saturating_add(by).min(cols)),
        Dir::Up => Pos::new(from.row.saturating_sub(by), from.col),
        Dir::Down => Pos::new(from.row.saturating_add(by).min(rows), from.col),
    }
}

/// Ctrl+arrow: from a cell whose neighbour is occupied, the last cell of that run; otherwise the
/// next occupied cell. The stop is the used extent, not row 1048576.
fn data_edge(from: Pos, dir: Dir, extent: Extent, occupied: &dyn Fn(Pos) -> bool) -> Pos {
    let (limit, index, at): (u32, u32, &dyn Fn(u32) -> Pos) = match dir {
        Dir::Left | Dir::Right => (extent.cols, from.col, &|c| Pos::new(from.row, c)),
        Dir::Up | Dir::Down => (extent.rows, from.row, &|r| Pos::new(r, from.col)),
    };
    let forward = matches!(dir, Dir::Right | Dir::Down);
    let next = |i: u32| {
        if forward {
            (i + 1 < limit.max(1)).then(|| i + 1)
        } else {
            i.checked_sub(1)
        }
    };

    let Some(mut i) = next(index) else {
        return from;
    };
    if occupied(at(i)) {
        // Inside a run: stop on its last cell.
        while let Some(n) = next(i).filter(|n| occupied(at(*n))) {
            i = n;
        }
    } else {
        // Across a gap: stop on the first thing found, or at the boundary.
        while let Some(n) = next(i) {
            i = n;
            if occupied(at(i)) {
                break;
            }
        }
    }
    at(i)
}

#[cfg(test)]
mod tests {
    #[test]
    fn enter_after_a_run_of_tabs_goes_back_to_the_first_column() {
        let app = App::new();
        let steps = |count, hidden: &[u32]| Sizes::from_lengths(1.0, count, &[], hidden, |mm| mm);
        let (rows, cols) = (steps(MAX_ROWS, &[1]), steps(MAX_COLS, &[2]));
        let walk = |from: Pos, dir, origin| {
            let (to, origin) = super::walk(&app, 0, from, dir, origin, (&rows, &cols));
            assert!(to.is_single());
            (to.active, origin)
        };
        let (at, origin) = walk(Pos::new(0, 1), Dir::Right, None);
        assert_eq!(at, Pos::new(0, 3), "over the hidden column");
        let (at, origin) = walk(at, Dir::Right, origin);
        let (at, origin) = walk(at, Dir::Down, origin);
        assert_eq!(at, Pos::new(2, 1), "back to the start, over the hidden row");
        assert_eq!(origin, None, "and the run is over");
        assert_eq!(walk(Pos::new(4, 5), Dir::Down, None).0, Pos::new(5, 5));
        assert_eq!(walk(Pos::new(0, 0), Dir::Up, None).0, Pos::new(0, 0));
    }

    /// New lines go on the side asked for, as many as are selected, and are selected after.
    #[test]
    fn inserting_goes_to_the_side_asked_for_and_selects_the_new_lines() {
        let app = App::new();
        let recalc = crate::RecalcMode::Document;
        for row in 0..3 {
            let text = format!("row {row}");
            app.enter(0, Pos::new(row, 1), &text, recalc).unwrap();
        }
        let text = |row, col| app.input_text(0, Pos::new(row, col)).unwrap();
        let two = Selection {
            anchor: Pos::new(0, 1),
            active: Pos::new(1, 1),
        };
        let below = insert(&app, 0, two, Dir::Down).unwrap();
        assert_eq!(below.rect(), (Pos::new(2, 1), Pos::new(3, 1)));
        assert_eq!((text(1, 1), text(4, 1)), ("row 1".into(), "row 2".into()));
        let above = insert(&app, 0, Selection::at(Pos::new(0, 1)), Dir::Up).unwrap();
        assert_eq!(above, Selection::at(Pos::new(0, 1)));
        assert_eq!((text(0, 1), text(1, 1)), (String::new(), "row 0".into()));
        let right = insert(&app, 0, above, Dir::Right).unwrap();
        assert_eq!(right, Selection::at(Pos::new(0, 2)));
        insert(&app, 0, above, Dir::Left).unwrap();
        assert_eq!(text(1, 2), "row 0");
    }

    #[test]
    fn a_context_menu_keeps_the_selection_it_is_opened_inside() {
        let cols = Selection {
            anchor: Selection::whole_col(1).anchor,
            active: Selection::whole_col(3).active,
        };
        assert_eq!(cols.or_clicked(Selection::whole_col(2)), cols);
        assert_eq!(cols.or_clicked(Selection::at(Pos::new(5, 2))), cols);
        let row = Selection::whole_row(2);
        assert_eq!(cols.or_clicked(row), row);
        let cell = Selection::at(Pos::new(0, 1));
        assert_eq!(
            cell.or_clicked(Selection::whole_col(1)),
            Selection::whole_col(1)
        );
    }

    #[test]
    fn inserting_keeps_out_of_a_merge_and_refuses_the_impossible() {
        let app = App::new();
        app.merge(0, Pos::new(1, 0), Pos::new(3, 0)).unwrap();
        let merged = Selection::at(Pos::new(1, 0));
        let below = insert(&app, 0, merged, Dir::Down).unwrap();
        assert_eq!(below, Selection::at(Pos::new(4, 0)));
        assert!(insert(&app, 0, Selection::whole_col(2), Dir::Down).is_err());
        assert!(insert(&app, 0, Selection::whole_row(2), Dir::Right).is_err());
        assert!(insert(&app, 0, Selection::whole_row(2), Dir::Down).is_ok());
        let last = Selection::at(Pos::new(MAX_ROWS - 1, 0));
        assert!(insert(&app, 0, last, Dir::Down).is_err());
        assert!(
            insert(&app, 0, last, Dir::Up).is_ok(),
            "the last row has room above"
        );
        let last = Selection::at(Pos::new(0, MAX_COLS - 1));
        assert!(insert(&app, 0, last, Dir::Right).is_err());
        let refused = |selection, side| insert(&app, 0, selection, side).unwrap_err().to_string();
        assert!(refused(Selection::whole_col(2), Dir::Up).contains("where the rows go"));
        assert!(refused(Selection::whole_row(2), Dir::Left).contains("where the columns go"));
    }

    /// Only a lone merged cell inserts past its merge; a wider selection inserts past itself, as
    /// many lines as it spans.
    #[test]
    fn inserting_counts_the_selection_wherever_it_starts() {
        let app = App::new();
        let recalc = crate::RecalcMode::Document;
        app.merge(0, Pos::new(2, 1), Pos::new(5, 1)).unwrap();
        app.enter(0, Pos::new(6, 0), "x", recalc).unwrap();
        let two = Selection {
            anchor: Pos::new(3, 0),
            active: Pos::new(2, 1),
        };
        let below = insert(&app, 0, two, Dir::Down).unwrap();
        assert_eq!(below.rect(), (Pos::new(4, 0), Pos::new(5, 1)));
        assert_eq!(app.input_text(0, Pos::new(8, 0)).unwrap(), "x");
    }

    /// A double-click on the handle fills as far as the column beside the selection goes.
    #[test]
    fn a_double_click_fills_down_beside_the_filled_column() {
        // A1:A5 filled, B1 selected.
        let filled = |pos: Pos| pos.col == 0 && pos.row < 5;
        let (b1, rows) = (Pos::new(0, 1), 10);
        assert_eq!(fill_down_to(b1, b1, rows, filled), Some(Pos::new(4, 1)));
        // Nothing beside it, or the filled column already ends at the selection.
        assert_eq!(fill_down_to(b1, b1, rows, |_| false), None);
        let b5 = Pos::new(4, 1);
        assert_eq!(fill_down_to(b5, b5, rows, filled), None);
        // The column on the right when the left one is empty.
        let a1 = Pos::new(0, 0);
        let right = |pos: Pos| pos.col == 1 && pos.row < 3;
        assert_eq!(fill_down_to(a1, a1, rows, right), Some(Pos::new(2, 0)));
        // One cell below, on the sheet's last used row.
        assert_eq!(fill_down_to(a1, a1, 2, right), Some(Pos::new(1, 0)));
    }

    /// The handle drag: one axis, the furthest one, and nothing while still inside.
    #[test]
    fn a_handle_drag_fills_the_axis_it_travelled_furthest_on() {
        // B2:C3 selected.
        let (start, end) = (Pos::new(1, 1), Pos::new(2, 2));
        assert_eq!(
            fill_target(start, end, Pos::new(6, 2)),
            Some((Dir::Down, 6))
        );
        assert_eq!(
            fill_target(start, end, Pos::new(1, 9)),
            Some((Dir::Right, 9))
        );
        assert_eq!(fill_target(start, end, Pos::new(0, 1)), Some((Dir::Up, 0)));
        assert_eq!(
            fill_target(start, end, Pos::new(2, 0)),
            Some((Dir::Left, 0))
        );
        // Diagonal: three rows down beats one column right.
        assert_eq!(
            fill_target(start, end, Pos::new(5, 3)),
            Some((Dir::Down, 5))
        );
        assert_eq!(
            fill_target(start, end, Pos::new(3, 6)),
            Some((Dir::Right, 6))
        );
        // A tie goes to the vertical, and inside the selection nothing happens.
        assert_eq!(
            fill_target(start, end, Pos::new(4, 4)),
            Some((Dir::Down, 4))
        );
        assert_eq!(fill_target(start, end, Pos::new(2, 1)), None);
    }

    #[test]
    fn a_merge_is_one_cell_to_the_arrow_keys() {
        // B2:D2 and a block B4:C5.
        let merge_at = |pos: Pos| {
            [
                (Pos::new(1, 1), Pos::new(1, 3)),
                (Pos::new(3, 1), Pos::new(4, 2)),
            ]
            .into_iter()
            .find(|(a, e)| (a.row..=e.row).contains(&pos.row) && (a.col..=e.col).contains(&pos.col))
        };
        let go = |from: Pos, dir: Dir| {
            let before = Selection::at(from);
            let after = Selection::at(step(from, dir, 1));
            through_merges(before, after, Motion::By(dir), &merge_at).active
        };
        // Into a merge from any side lands on its top-left cell…
        assert_eq!(go(Pos::new(1, 0), Dir::Right), Pos::new(1, 1));
        assert_eq!(go(Pos::new(0, 3), Dir::Down), Pos::new(1, 1));
        assert_eq!(go(Pos::new(4, 3), Dir::Left), Pos::new(3, 1));
        // …and out of one leaves from its far edge.
        assert_eq!(go(Pos::new(1, 1), Dir::Right), Pos::new(1, 4));
        assert_eq!(go(Pos::new(3, 1), Dir::Down), Pos::new(5, 1));
        assert_eq!(go(Pos::new(1, 1), Dir::Left), Pos::new(1, 0));
        assert_eq!(go(Pos::new(3, 1), Dir::Up), Pos::new(2, 1));
        // A merge that reaches the sheet's edge keeps the cursor.
        let last = MAX_COLS - 1;
        let at_edge = |pos: Pos| {
            (pos.row == 0 && pos.col + 1 >= last)
                .then_some((Pos::new(0, last - 1), Pos::new(0, last)))
        };
        let on = Selection::at(Pos::new(0, last - 1));
        let pressed = Selection::at(Pos::new(0, last));
        assert_eq!(
            through_merges(on, pressed, Motion::By(Dir::Right), &at_edge),
            on
        );
        // A step that already left the merge goes where it went.
        let far = Selection::at(Pos::new(1, 7));
        assert_eq!(
            through_merges(
                Selection::at(Pos::new(1, 1)),
                far,
                Motion::By(Dir::Right),
                &merge_at
            ),
            far
        );
        // A plain step between plain cells is untouched.
        assert_eq!(go(Pos::new(7, 7), Dir::Right), Pos::new(7, 8));

        // A click on a covered cell is a click on the merge.
        let clicked = onto_merge(Selection::at(Pos::new(4, 2)), &merge_at);
        assert_eq!(clicked, Selection::at(Pos::new(3, 1)));
        // A drag's corners are where they were put.
        let dragged = Selection {
            anchor: Pos::new(0, 0),
            active: Pos::new(4, 2),
        };
        assert_eq!(onto_merge(dragged, &merge_at), dragged);
    }

    #[test]
    fn fill_down_copies_each_columns_top_cell_and_right_each_rows_first() {
        let sel = |a: (u32, u32), b: (u32, u32)| Selection {
            anchor: Pos::new(a.0, a.1),
            active: Pos::new(b.0, b.1),
        };
        let b2_c4 = sel((1, 1), (3, 2));
        assert_eq!(
            fills(b2_c4, true),
            [
                (Pos::new(1, 1), Pos::new(2, 1), Pos::new(3, 1)),
                (Pos::new(1, 2), Pos::new(2, 2), Pos::new(3, 2)),
            ]
        );
        assert_eq!(fills(b2_c4, false).len(), 3, "a fill per row");
        assert_eq!(
            fills(b2_c4, false)[0],
            (Pos::new(1, 1), Pos::new(1, 2), Pos::new(1, 2))
        );
        assert!(
            fills(sel((0, 0), (0, 4)), true).is_empty(),
            "nothing below to fill"
        );
        assert!(
            fills(sel((0, 0), (4, 0)), false).is_empty(),
            "nothing beside to fill"
        );
    }

    use super::*;
    use std::collections::HashSet;

    fn extent() -> Extent {
        Extent {
            rows: 20,
            cols: 8,
            page: 10,
        }
    }

    fn sheet(cells: &[(u32, u32)]) -> impl Fn(Pos) -> bool + use<> {
        let set: HashSet<(u32, u32)> = cells.iter().copied().collect();
        move |pos: Pos| set.contains(&(pos.row, pos.col))
    }

    fn go(from: Pos, motion: Motion, occupied: &dyn Fn(Pos) -> bool) -> Pos {
        moved(Selection::at(from), motion, false, extent(), occupied).active
    }

    #[test]
    fn shift_extends_from_the_anchor_and_a_plain_move_collapses() {
        let start = Selection::at(Pos::new(4, 4));
        let occupied = sheet(&[]);
        let wider = moved(start, Motion::By(Dir::Right), true, extent(), &occupied);
        assert_eq!(wider.anchor, Pos::new(4, 4));
        assert_eq!(wider.active, Pos::new(4, 5));
        let collapsed = moved(wider, Motion::By(Dir::Down), false, extent(), &occupied);
        assert!(collapsed.is_single());
        assert_eq!(collapsed.active, Pos::new(5, 5));
    }

    #[test]
    fn a_rectangle_reads_top_left_first_whichever_way_it_was_dragged() {
        let up_and_left = Selection {
            anchor: Pos::new(7, 5),
            active: Pos::new(2, 1),
        };
        assert_eq!(
            up_and_left.rect(),
            (Pos::new(2, 1), Pos::new(7, 5)),
            "the rectangle is normalised, not the anchor"
        );
        assert!(up_and_left.contains(4, 3));
        assert!(!up_and_left.contains(4, 6));
        assert_eq!(up_and_left.cells(), 6 * 5);
    }

    #[test]
    fn ctrl_arrow_stops_at_the_end_of_a_run_and_at_the_start_of_the_next() {
        // Column 0: rows 1,2,3 filled, a gap, then row 8.
        let occupied = sheet(&[(1, 0), (2, 0), (3, 0), (8, 0)]);
        // Next to the run: inside it, so its last cell.
        assert_eq!(
            go(Pos::new(0, 0), Motion::Edge(Dir::Down), &occupied).row,
            3
        );
        assert_eq!(
            go(Pos::new(1, 0), Motion::Edge(Dir::Down), &occupied).row,
            3
        );
        // In the gap: the next occupied cell, however far away.
        assert_eq!(
            go(Pos::new(5, 0), Motion::Edge(Dir::Down), &occupied).row,
            8
        );
        // At its end: across the gap to the next thing.
        assert_eq!(
            go(Pos::new(3, 0), Motion::Edge(Dir::Down), &occupied).row,
            8
        );
        // Past everything: the used extent, not row 1048576.
        assert_eq!(
            go(Pos::new(8, 0), Motion::Edge(Dir::Down), &occupied).row,
            extent().rows - 1
        );
        // And upwards, which is the same rule read backwards.
        assert_eq!(go(Pos::new(8, 0), Motion::Edge(Dir::Up), &occupied).row, 3);
        assert_eq!(go(Pos::new(1, 0), Motion::Edge(Dir::Up), &occupied).row, 0);
    }

    #[test]
    fn the_ends_of_the_sheet_are_the_used_extent() {
        let occupied = sheet(&[]);
        assert_eq!(
            go(Pos::new(5, 5), Motion::SheetEnd, &occupied),
            Pos::new(19, 7)
        );
        assert_eq!(
            go(Pos::new(5, 5), Motion::SheetStart, &occupied),
            Pos::new(0, 0)
        );
        assert_eq!(
            go(Pos::new(5, 5), Motion::RowStart, &occupied),
            Pos::new(5, 0)
        );
        assert_eq!(
            go(Pos::new(5, 5), Motion::RowEnd, &occupied),
            Pos::new(5, 7)
        );
    }

    #[test]
    fn paging_moves_a_screenful_and_stops_at_the_top() {
        let occupied = sheet(&[]);
        assert_eq!(
            go(Pos::new(3, 0), Motion::Page(Dir::Down), &occupied).row,
            13
        );
        assert_eq!(go(Pos::new(3, 0), Motion::Page(Dir::Up), &occupied).row, 0);
    }

    /// Stepping past the far corner clamps rather than wraps.
    #[test]
    fn the_far_corner_clamps_rather_than_wrapping() {
        let occupied = sheet(&[]);
        let big = Extent {
            rows: MAX_ROWS,
            cols: MAX_COLS,
            page: 1000,
        };
        let at = Selection::at(Pos::new(MAX_ROWS - 1, MAX_COLS - 1));
        let down = moved(at, Motion::Page(Dir::Down), false, big, &occupied);
        assert_eq!(down.active, Pos::new(MAX_ROWS - 1, MAX_COLS - 1));
        let right = moved(at, Motion::By(Dir::Right), false, big, &occupied);
        assert_eq!(right.active, Pos::new(MAX_ROWS - 1, MAX_COLS - 1));
    }

    /// An empty sheet's extent is `(0, 0)`, and every motion must survive it.
    #[test]
    fn an_empty_sheet_navigates_without_underflowing() {
        let occupied = sheet(&[]);
        let nothing = Extent {
            rows: 0,
            cols: 0,
            page: 10,
        };
        for motion in [
            Motion::SheetEnd,
            Motion::RowEnd,
            Motion::Edge(Dir::Down),
            Motion::Edge(Dir::Right),
        ] {
            let to = moved(
                Selection::at(Pos::new(0, 0)),
                motion,
                false,
                nothing,
                &occupied,
            );
            assert_eq!(to.active, Pos::new(0, 0), "{motion:?}");
        }
    }

    /// Two presses of Down through the sample document's hidden rows must not leave the cursor on
    /// hidden row 5.
    #[test]
    fn a_cursor_never_stops_on_a_track_that_is_not_drawn() {
        let rows = Sizes::new(20.0, 20, vec![(1, 0.0), (4, 0.0), (5, 0.0), (6, 0.0)]);
        let cols = Sizes::new(80.0, 10, vec![(3, 0.0)]);
        let at = |row, col| Selection::at(Pos::new(row, col));

        // Down into a hidden row carries on down.
        let to = onto_visible(at(1, 0), Motion::By(Dir::Down), &rows, &cols);
        assert_eq!(to.active, Pos::new(2, 0));
        // Up into the same run carries on up.
        let to = onto_visible(at(6, 0), Motion::By(Dir::Up), &rows, &cols);
        assert_eq!(to.active, Pos::new(3, 0));
        // Right into a hidden column carries on right.
        let to = onto_visible(at(0, 3), Motion::By(Dir::Right), &rows, &cols);
        assert_eq!(to.active, Pos::new(0, 4));
        // A visible cell is left exactly where it is.
        let to = onto_visible(at(0, 0), Motion::By(Dir::Down), &rows, &cols);
        assert_eq!(to.active, Pos::new(0, 0));
    }

    /// The anchor stays where the user put it, hidden or not.
    #[test]
    fn stepping_over_a_hidden_track_never_moves_the_anchor() {
        let rows = Sizes::new(20.0, 20, vec![(4, 0.0)]);
        let cols = Sizes::new(80.0, 10, vec![]);
        let selection = Selection {
            anchor: Pos::new(4, 0),
            active: Pos::new(4, 2),
        };
        let to = onto_visible(selection, Motion::By(Dir::Right), &rows, &cols);
        assert_eq!(to.anchor, Pos::new(4, 0), "the anchor is where it was put");
        assert_eq!(to.active, Pos::new(5, 2), "the cursor is somewhere visible");
    }

    #[test]
    fn a_whole_track_selection_puts_the_active_cell_at_its_head() {
        let col = Selection::whole_col(2);
        assert_eq!(col.active, Pos::new(0, 2));
        assert_eq!(col.rect(), (Pos::new(0, 2), Pos::new(MAX_ROWS - 1, 2)));
        let row = Selection::whole_row(7);
        assert_eq!(row.active, Pos::new(7, 0));
        assert_eq!(row.rect(), (Pos::new(7, 0), Pos::new(7, MAX_COLS - 1)));
    }

    #[test]
    fn a_cell_is_occupied_when_the_document_holds_something_in_it() {
        let app = App::new();
        app.enter(0, Pos::new(2, 1), "x", crate::RecalcMode::Document)
            .unwrap();
        let occupied = occupied(&app, 0);
        assert!(occupied(Pos::new(2, 1)));
        assert!(!occupied(Pos::new(0, 0)));
        assert!(!super::occupied(&app, 7)(Pos::new(2, 1)), "no such sheet");
    }

    #[test]
    fn select_all_takes_what_is_used_and_goes_home() {
        let app = App::new();
        assert_eq!(
            all(&app, 0, Selection::default()).rect(),
            (Pos::new(0, 0), Pos::new(MAX_ROWS - 1, MAX_COLS - 1)),
            "an empty sheet selects all of it"
        );
        app.enter(0, Pos::new(4, 2), "x", crate::RecalcMode::Document)
            .unwrap();
        let every = all(&app, 0, Selection::default());
        assert_eq!(every.active, Pos::new(0, 0), "the view goes home");
        assert_eq!(every.rect(), (Pos::new(0, 0), Pos::new(4, 2)));
        for pos in [Pos::new(4, 3), Pos::new(1, 1)] {
            app.enter(0, pos, "y", crate::RecalcMode::Document).unwrap();
        }
        let island = all(&app, 0, Selection::at(Pos::new(4, 2)));
        assert_eq!(
            island.rect(),
            (Pos::new(4, 2), Pos::new(4, 3)),
            "the island first"
        );
        let wider = all(&app, 0, island);
        assert_eq!(
            wider.rect(),
            (Pos::new(1, 1), Pos::new(4, 3)),
            "then the nearest island too"
        );
        let used = all(&app, 0, wider);
        assert_eq!(
            used.rect(),
            (Pos::new(0, 0), Pos::new(4, 3)),
            "then all in use"
        );
        assert_eq!(
            all(&app, 0, used).rect(),
            (Pos::new(0, 0), Pos::new(MAX_ROWS - 1, MAX_COLS - 1)),
            "then the whole sheet"
        );
    }

    #[test]
    fn only_a_whole_row_or_column_is_cut_to_the_sheet_in_use() {
        let used = (10, 4);
        assert_eq!(
            target(Selection::whole_col(2), used),
            (Pos::new(0, 2), Pos::new(9, 2))
        );
        assert_eq!(
            target(Selection::whole_row(3), used),
            (Pos::new(3, 0), Pos::new(3, 3))
        );
        let dragged = Selection {
            anchor: Pos::new(40, 7),
            active: Pos::new(0, 0),
        };
        assert_eq!(target(dragged, used), (Pos::new(0, 0), Pos::new(40, 7)));
        // An empty sheet still acts on the cell the column starts at, rather than nothing.
        assert_eq!(
            target(Selection::whole_col(2), (0, 0)),
            (Pos::new(0, 2), Pos::new(0, 2))
        );
    }

    #[test]
    fn a_key_means_one_motion_in_every_grid() {
        assert_eq!(
            motion_for(Key::Down, false, false),
            Some((Motion::By(Dir::Down), false))
        );
        assert_eq!(
            motion_for(Key::Down, true, true),
            Some((Motion::Edge(Dir::Down), true))
        );
        assert_eq!(
            motion_for(Key::Home, true, false),
            Some((Motion::SheetStart, false))
        );
        assert_eq!(
            motion_for(Key::Home, false, false),
            Some((Motion::RowStart, false))
        );
        assert_eq!(
            motion_for(Key::End, true, false),
            Some((Motion::SheetEnd, false))
        );
        assert_eq!(
            motion_for(Key::End, false, true),
            Some((Motion::RowEnd, true))
        );
        assert_eq!(
            motion_for(Key::Tab, false, true),
            Some((Motion::By(Dir::Left), false))
        );
        assert_eq!(
            motion_for(Key::Return, false, false),
            Some((Motion::By(Dir::Down), false))
        );
        assert_eq!(motion_for(Key::Return, true, false), None);
    }
}
