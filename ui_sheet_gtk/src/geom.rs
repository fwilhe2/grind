// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where a cell is in pixels, and which cell a pixel is in — pure functions with **no GTK types**,
//! so the grid's layout tests without a display. Two coordinate spaces, and mixing them is the bug
//! this module prevents:
//!
//! * **content** — `(0, 0)` is cell A1's top-left corner, extending to the sheet's full 1048576 ×
//!   16384. Nothing scrolls here.
//! * **widget** — `(0, 0)` is the widget's top-left corner, so the header band is at `x <
//!   header_w` / `y < header_h` and the content is offset by the scroll position.
//!
//! [`GridGeom::cell_rect`] converts one way and [`GridGeom::hit`] the other, tested as a round
//! trip.

/// ODF's sheet bounds, which are also the scrollable extent (§3.2). The core's, not a
/// second opinion: a scrollbar that ended somewhere the reader does not is a bug waiting.
pub use grind_sheet::{MAX_COLS, MAX_ROWS};

/// A rectangle in widget space. Not `graphene::Rect`, so this module stays pure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// What sits under a point. The `*Edge` variants beat the header they are inside, since a resize
/// drag starts within a few pixels of a boundary that is also part of a header button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Cell {
        row: u32,
        col: u32,
    },
    RowHeader(u32),
    ColHeader(u32),
    /// The boundary at the *right* edge of this column, in the column header.
    ColEdge(u32),
    /// The boundary at the *bottom* edge of this row, in the row header.
    RowEdge(u32),
    /// The marker over a run of columns hidden by hand, `(from, to)` half-open — what a
    /// click unhides, standing where the run collapsed to nothing between the two headers
    /// that still show.
    HiddenCols(u32, u32),
    /// The row twin of [`Hit::HiddenCols`].
    HiddenRows(u32, u32),
    Corner,
}

/// How big each track on one axis is (`grind_sheet::tracks`).
pub use grind_sheet::tracks::Sizes;

/// Everything needed to place a cell: the header band, the two axes' sizes, and where the
/// view is scrolled to.
#[derive(Clone, Debug, PartialEq)]
pub struct GridGeom {
    pub header_w: f64,
    pub header_h: f64,
    pub rows: Sizes,
    pub cols: Sizes,
    pub scroll_x: f64,
    pub scroll_y: f64,
    /// How many rows and columns stay put at the top and left (`Sheet::frozen`). The rest
    /// scrolls past them: at a scroll of 0 every track is where it would be with nothing
    /// frozen, and scrolling slides the others under the frozen ones.
    pub frozen_rows: u32,
    pub frozen_cols: u32,
}

/// One of up to four rectangles the grid is drawn in with frozen panes, each with the geometry
/// that places its own cells: the frozen axes do not scroll, and nothing in it is frozen.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub geom: GridGeom,
    pub rows: std::ops::Range<u32>,
    pub cols: std::ops::Range<u32>,
    /// Widget space; nothing drawn for this pane falls outside it.
    pub clip: Rect,
}

/// How close to a boundary a pointer counts as being *on* it.
const EDGE_GRAB: f64 = 4.0;

/// The fill handle's side, in pixels — big enough to grab, small enough not to hide the
/// cell corner it sits on.
pub const HANDLE: f64 = 7.0;

/// What a filter button's side is clamped to. It tracks the cell's height, so it zooms with the
/// grid; the floor is the smallest thing a pointer reliably hits, the ceiling stops a tall row
/// getting a cell-sized button.
const FILTER_BUTTON: (f64, f64) = (9.0, 18.0);

/// A hidden run's marker's width (columns) or height (rows), in widget space, drawn and grabbed
/// straddling the point the run collapsed to, as [`EDGE_GRAB`] straddles a boundary.
pub const HIDDEN_MARKER: f64 = 6.0;

/// The clear space between a value and the name hint sharing its cell — enough that the two
/// read as two things rather than as one run of text.
const HINT_GAP: f64 = 8.0;

/// The narrowest hint worth drawing, in pixels and as a fraction of the name's width — where
/// `doc/view-modes.md` §3.2's "dropped" begins. The pixel floor keeps a hint from being an
/// ellipsis and a letter; the fraction keeps a long name from being elided to a stub that names
/// nothing.
const HINT_MIN: f64 = 16.0;
const HINT_KEEP: f64 = 0.5;

/// How much room a name hint gets in a cell, and where (`doc/view-modes.md` §3.2). `value_w` is
/// the width the cell already draws and `hint_w` the name's natural width; the hint goes at the
/// end opposite the value (`value_right`).
///
/// **The value never yields**: the width returned is what is left after the value and the gap, so
/// a hint is elided into it and then dropped (`None`) rather than pushing a digit off a number.
pub fn hint_rect(
    cell: Rect,
    value_w: f64,
    hint_w: f64,
    value_right: bool,
    pad: f64,
) -> Option<Rect> {
    let room = cell.w - 2.0 * pad - value_w - HINT_GAP;
    if room < HINT_MIN || room < hint_w * HINT_KEEP {
        return None;
    }
    let w = hint_w.min(room);
    Some(Rect {
        x: if value_right {
            cell.x + pad
        } else {
            cell.x + cell.w - pad - w
        },
        y: cell.y,
        w,
        h: cell.h,
    })
}

impl GridGeom {
    /// Which cell of a name's rectangle carries its hint: the **first one a reader can see**,
    /// row-major (§3.2's "drawn once"), so a hint follows the visible top-left of its anchor as it
    /// scrolls. `None` when none of it is on screen. Hidden tracks are skipped: a filter hides
    /// rows at zero height, and a hint on a hidden first row would be drawn nought pixels tall.
    pub fn hint_cell(
        &self,
        anchor: (std::ops::Range<u32>, std::ops::Range<u32>),
        visible: (std::ops::Range<u32>, std::ops::Range<u32>),
    ) -> Option<(u32, u32)> {
        let (rows, cols) = anchor;
        let (in_rows, in_cols) = visible;
        let shown = |from: u32, end: u32, limit: u32, sizes: &Sizes| {
            (from..end.min(limit)).find(|i| !sizes.is_hidden(*i))
        };
        let row = shown(
            rows.start.max(in_rows.start),
            rows.end,
            in_rows.end,
            &self.rows,
        )?;
        let col = shown(
            cols.start.max(in_cols.start),
            cols.end,
            in_cols.end,
            &self.cols,
        )?;
        Some((row, col))
    }

    /// How far a column has scrolled: not at all when it is frozen.
    fn col_scroll(&self, col: u32) -> f64 {
        if col < self.frozen_cols {
            0.0
        } else {
            self.scroll_x
        }
    }

    fn row_scroll(&self, row: u32) -> f64 {
        if row < self.frozen_rows {
            0.0
        } else {
            self.scroll_y
        }
    }

    /// How wide the frozen columns are, and how tall the frozen rows.
    pub fn frozen_size(&self) -> (f64, f64) {
        (
            self.cols.offset_of(self.frozen_cols),
            self.rows.offset_of(self.frozen_rows),
        )
    }

    /// The panes a widget `width` × `height` is drawn as: one with nothing frozen, else the frozen
    /// corner, band and column beside the pane that scrolls, each only when it has room.
    pub fn panes(&self, width: f64, height: f64) -> Vec<Pane> {
        let (frozen_w, frozen_h) = self.frozen_size();
        let room_w = (width - self.header_w).max(0.0);
        let room_h = (height - self.header_h).max(0.0);
        // Each axis's parts: the tracks, where they are drawn, and whether they scroll.
        let axis = |sizes: &Sizes, frozen: u32, size: f64, scroll: f64, room: f64, max: u32| {
            let mut parts = Vec::new();
            let size = size.min(room);
            if frozen > 0 && size > 0.0 {
                parts.push((0..frozen.min(max), 0.0, size, false));
            }
            if room > size {
                let first = sizes.at(scroll + size).max(frozen.min(max));
                let last = sizes.at(scroll + room);
                parts.push((first..(last + 1).min(max), size, room - size, true));
            }
            parts
        };
        let cols = axis(
            &self.cols,
            self.frozen_cols,
            frozen_w,
            self.scroll_x,
            room_w,
            MAX_COLS,
        );
        let rows = axis(
            &self.rows,
            self.frozen_rows,
            frozen_h,
            self.scroll_y,
            room_h,
            MAX_ROWS,
        );
        let mut panes = Vec::with_capacity(4);
        for (rows, y, h, rows_scroll) in &rows {
            for (cols, x, w, cols_scroll) in &cols {
                panes.push(Pane {
                    geom: GridGeom {
                        scroll_x: if *cols_scroll { self.scroll_x } else { 0.0 },
                        scroll_y: if *rows_scroll { self.scroll_y } else { 0.0 },
                        frozen_rows: 0,
                        frozen_cols: 0,
                        ..self.clone()
                    },
                    rows: rows.clone(),
                    cols: cols.clone(),
                    clip: Rect {
                        x: self.header_w + x,
                        y: self.header_h + y,
                        w: *w,
                        h: *h,
                    },
                });
            }
        }
        panes
    }

    /// The row containing a content-space y, clamped to the sheet.
    pub fn row_at(&self, y: f64) -> u32 {
        self.rows.at(y)
    }

    /// A cell's rectangle in widget space. May lie outside the widget — the caller clips, since a
    /// cell above the viewport is what an overflowing neighbour is drawn from.
    pub fn cell_rect(&self, row: u32, col: u32) -> Rect {
        Rect {
            x: self.header_w + self.cols.offset_of(col) - self.col_scroll(col),
            y: self.header_h + self.rows.offset_of(row) - self.row_scroll(row),
            w: self.cols.size_of(col),
            h: self.rows.size_of(row),
        }
    }

    /// The fill handle's square in widget space, centred on the bottom-right corner of the
    /// selection's last cell, so it is grabbable from inside and outside alike. Not [`Hit`]'s
    /// business: it depends on the selection, which this module knows nothing about.
    pub fn fill_handle(&self, row: u32, col: u32) -> Rect {
        let cell = self.cell_rect(row, col);
        Rect {
            x: cell.x + cell.w - HANDLE / 2.0,
            y: cell.y + cell.h - HANDLE / 2.0,
            w: HANDLE,
            h: HANDLE,
        }
    }

    /// A chart's position and size in widget space, given already in on-screen pixels — converting
    /// its ODF lengths and applying the zoom is `grid.rs`'s job. Not tied to a cell:
    /// `table:shapes` is positioned from the table's own top-left corner.
    pub fn chart_rect(&self, x_px: f64, y_px: f64, w_px: f64, h_px: f64) -> Rect {
        Rect {
            x: self.header_w + x_px - self.scroll_x,
            y: self.header_h + y_px - self.scroll_y,
            w: w_px,
            h: h_px,
        }
    }

    /// The autofilter button's square in widget space, inset at the right end of a heading cell.
    /// Not [`Hit`]'s business: which cells carry one depends on the document's filter. `None` when
    /// the cell cannot spare the room — a button wider than its cell would cover the heading.
    pub fn filter_button(&self, row: u32, col: u32) -> Option<Rect> {
        let cell = self.cell_rect(row, col);
        let (min, max) = FILTER_BUTTON;
        let size = (cell.h - 2.0).clamp(min, max);
        // Room for the button and at least a little of the text it belongs beside.
        if cell.h < min || cell.w < size * 2.0 {
            return None;
        }
        Some(Rect {
            x: cell.x + cell.w - size - 1.0,
            y: cell.y + (cell.h - size) / 2.0,
            w: size,
            h: size,
        })
    }

    /// The button that offers a cell's list, outside `cell` at its right end, so that what the cell
    /// shows does not move when it is selected.
    pub fn list_button(cell: &Rect) -> Rect {
        let size = cell.h.min(FILTER_BUTTON.1);
        Rect {
            x: cell.x + cell.w + 1.0,
            y: cell.y + cell.h - size,
            w: size,
            h: size,
        }
    }

    /// Where a hidden run of columns is drawn and grabbed in widget space: a narrow bar straddling
    /// the boundary it collapsed to, the full height of the header. `from` is the run's first
    /// index; [`Sizes::offset_of`] gives every index in it the same pixel.
    pub fn hidden_col_marker(&self, from: u32) -> Rect {
        let x = self.header_w + self.cols.offset_of(from) - self.col_scroll(from);
        Rect {
            x: x - HIDDEN_MARKER / 2.0,
            y: 0.0,
            w: HIDDEN_MARKER,
            h: self.header_h,
        }
    }

    /// The row twin of [`GridGeom::hidden_col_marker`].
    pub fn hidden_row_marker(&self, from: u32) -> Rect {
        let y = self.header_h + self.rows.offset_of(from) - self.row_scroll(from);
        Rect {
            x: 0.0,
            y: y - HIDDEN_MARKER / 2.0,
            w: self.header_w,
            h: HIDDEN_MARKER,
        }
    }

    /// The rectangle from one cell's top-left corner to another's bottom-right — a merge, a
    /// selection, a reference — in widget space.
    pub fn range_rect(&self, start: (u32, u32), end: (u32, u32)) -> Rect {
        let a = self.cell_rect(start.0, start.1);
        let b = self.cell_rect(end.0, end.1);
        Rect {
            x: a.x,
            y: a.y,
            w: b.x + b.w - a.x,
            h: b.y + b.h - a.y,
        }
    }

    /// The rows visible in a widget `height`, end-exclusive. A partially visible row at
    /// either edge is included: half a row still has to be drawn.
    /// With frozen rows, the ones that scroll: the frozen ones are always in view.
    pub fn visible_rows(&self, height: f64) -> std::ops::Range<u32> {
        let (_, frozen_h) = self.frozen_size();
        let first = self.row_at(self.scroll_y + frozen_h).max(self.frozen_rows);
        let last = self.row_at(self.scroll_y + (height - self.header_h).max(0.0));
        first.min(last)..(last + 1).min(MAX_ROWS)
    }

    /// The columns visible in a widget `width`, end-exclusive — the ones that scroll, as for rows.
    pub fn visible_cols(&self, width: f64) -> std::ops::Range<u32> {
        let (frozen_w, _) = self.frozen_size();
        let first = self.cols.at(self.scroll_x + frozen_w).max(self.frozen_cols);
        let last = self
            .cols
            .at(self.scroll_x + (width - self.header_w).max(0.0));
        first.min(last)..(last + 1).min(MAX_COLS)
    }

    /// The scroll position that brings a cell fully into view, unchanged on axes where it already
    /// is. `margin_x`/`margin_y` are how far past the cell the view goes when it moves, so a jump
    /// never lands flush with the edge; the margin never pushes the cell back out. Pure and
    /// tested: "the cell scrolled off" and "the view jumps every keypress" are one off-by-one seen
    /// from two sides.
    pub fn scroll_into_view(
        &self,
        row: u32,
        col: u32,
        page_w: f64,
        page_h: f64,
        margin_x: f64,
        margin_y: f64,
    ) -> (f64, f64) {
        // A frozen track is always in view; the others scroll in what the frozen ones leave.
        let (frozen_w, frozen_h) = self.frozen_size();
        (
            if col < self.frozen_cols {
                self.scroll_x
            } else {
                keep_in(
                    self.scroll_x,
                    self.cols.offset_of(col) - frozen_w,
                    self.cols.size_of(col),
                    (page_w - frozen_w).max(1.0),
                    margin_x,
                )
            },
            if row < self.frozen_rows {
                self.scroll_y
            } else {
                keep_in(
                    self.scroll_y,
                    self.rows.offset_of(row) - frozen_h,
                    self.rows.size_of(row),
                    (page_h - frozen_h).max(1.0),
                    margin_y,
                )
            },
        )
    }

    /// What is under a point in widget space — [`GridGeom::cell_rect`]'s inverse, tested against
    /// it.
    pub fn hit(&self, x: f64, y: f64) -> Hit {
        let in_row_header = x < self.header_w;
        let in_col_header = y < self.header_h;
        // Over the frozen tracks, a point is where it is; past them, scrolled.
        let (frozen_w, frozen_h) = self.frozen_size();
        let content_x = x - self.header_w
            + if x - self.header_w < frozen_w {
                0.0
            } else {
                self.scroll_x
            };
        let content_y = y - self.header_h
            + if y - self.header_h < frozen_h {
                0.0
            } else {
                self.scroll_y
            };

        match (in_row_header, in_col_header) {
            (true, true) => Hit::Corner,
            (false, true) => {
                let col = self.cols.at(content_x);
                // Within grabbing distance of this column's right edge or the previous one's — a
                // boundary belongs to the column left of it. A hidden run at that boundary beats a
                // plain resize, since the boundary is the only way back to it.
                let left = self.cols.offset_of(col);
                if left + self.cols.size_of(col) - content_x <= EDGE_GRAB {
                    match self.cols.hidden_run(col + 1) {
                        Some((from, to)) => Hit::HiddenCols(from, to),
                        None => Hit::ColEdge(col),
                    }
                } else if col > 0 && content_x - left <= EDGE_GRAB {
                    match self.cols.hidden_run(col - 1) {
                        Some((from, to)) => Hit::HiddenCols(from, to),
                        None => Hit::ColEdge(col - 1),
                    }
                } else {
                    Hit::ColHeader(col)
                }
            }
            (true, false) => {
                let row = self.rows.at(content_y);
                let top = self.rows.offset_of(row);
                if top + self.rows.size_of(row) - content_y <= EDGE_GRAB {
                    match self.rows.hidden_run(row + 1) {
                        Some((from, to)) => Hit::HiddenRows(from, to),
                        None => Hit::RowEdge(row),
                    }
                } else if row > 0 && content_y - top <= EDGE_GRAB {
                    match self.rows.hidden_run(row - 1) {
                        Some((from, to)) => Hit::HiddenRows(from, to),
                        None => Hit::RowEdge(row - 1),
                    }
                } else {
                    Hit::RowHeader(row)
                }
            }
            (false, false) => Hit::Cell {
                row: self.rows.at(content_y),
                col: self.cols.at(content_x),
            },
        }
    }
}

/// Move `scroll` the least it takes to show `start .. start + size` inside `page`, plus
/// `margin` of context past it when it moves at all.
fn keep_in(scroll: f64, start: f64, size: f64, page: f64, margin: f64) -> f64 {
    if start < scroll {
        return (start - margin).max(0.0);
    }
    // A cell taller or wider than the view is shown from its top-left corner rather than
    // its far edge, which is the reading order — the `.min(start)` is also what keeps the
    // margin from pushing the cell itself back out.
    if start + size > scroll + page {
        return (start + size - page + margin).min(start).max(0.0);
    }
    scroll
}

/// The box of a checkbox drawn in `cell`: a square at the cell's leading edge, `side` tall
/// where the cell has room for that and as tall as the cell allows where it has not, centred
/// down it. What a click has to land in to tick it, and what is drawn.
pub fn checkbox_rect(cell: Rect, side: f64, pad: f64) -> Rect {
    let side = side.min(cell.h - 2.0).min(cell.w - 2.0 * pad).max(0.0);
    Rect {
        x: cell.x + pad,
        y: cell.y + (cell.h - side) / 2.0,
        w: side,
        h: side,
    }
}

/// A line from `from` to `to`, with the `holes` taken out — what a grid line is where a merge
/// crosses it, since the inside of a merge is one cell and has no line through it. The holes
/// may overlap and come in any order; what is left is in order and never empty.
pub fn segments(from: f64, to: f64, holes: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut holes: Vec<(f64, f64)> = holes.iter().copied().filter(|(a, b)| b > a).collect();
    holes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = from;
    for (start, end) in holes {
        if start > at {
            out.push((at, start.min(to)));
        }
        at = at.max(end);
        if at >= to {
            break;
        }
    }
    if at < to {
        out.push((at, to));
    }
    out.retain(|(a, b)| b > a);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_checkbox_is_a_square_at_the_cells_leading_edge() {
        use super::{Rect, checkbox_rect};
        let cell = Rect {
            x: 100.0,
            y: 20.0,
            w: 80.0,
            h: 30.0,
        };
        let b = checkbox_rect(cell, 14.0, 4.0);
        assert_eq!((b.x, b.y, b.w, b.h), (104.0, 28.0, 14.0, 14.0));
        // A squat row shrinks the box rather than spilling it.
        let low = checkbox_rect(Rect { h: 10.0, ..cell }, 14.0, 4.0);
        assert_eq!((low.w, low.h), (8.0, 8.0));
    }

    #[test]
    fn a_grid_line_stops_at_a_merge_and_starts_again_after_it() {
        use super::segments;
        assert_eq!(segments(0.0, 100.0, &[]), [(0.0, 100.0)]);
        assert_eq!(
            segments(0.0, 100.0, &[(60.0, 70.0), (20.0, 30.0)]),
            [(0.0, 20.0), (30.0, 60.0), (70.0, 100.0)]
        );
        // Overlapping holes, and one running past the end.
        assert_eq!(
            segments(0.0, 100.0, &[(10.0, 40.0), (30.0, 50.0), (90.0, 120.0)]),
            [(0.0, 10.0), (50.0, 90.0)]
        );
        assert!(
            segments(0.0, 100.0, &[(-5.0, 200.0)]).is_empty(),
            "{:?}",
            segments(0.0, 100.0, &[(-5.0, 200.0)])
        );
    }

    use super::*;

    fn geom() -> GridGeom {
        GridGeom {
            header_w: 50.0,
            header_h: 24.0,
            rows: Sizes::new(20.0, MAX_ROWS, Vec::new()),
            cols: Sizes::new(80.0, MAX_COLS, Vec::new()),
            scroll_x: 0.0,
            scroll_y: 0.0,
            frozen_rows: 0,
            frozen_cols: 0,
        }
    }

    /// Column A and rows 1–2 frozen, scrolled two columns and three rows: A and rows 1–2 stay,
    /// B and C slide under A, and a point over A is A however far the sheet scrolled.
    #[test]
    fn frozen_tracks_stay_and_the_rest_slide_under_them() {
        let g = GridGeom {
            frozen_rows: 2,
            frozen_cols: 1,
            scroll_x: 160.0,
            scroll_y: 60.0,
            ..geom()
        };
        assert_eq!(g.cell_rect(0, 0).x, 50.0);
        assert_eq!(g.cell_rect(1, 0).y, 44.0);
        assert_eq!(
            g.cell_rect(5, 3).x,
            50.0 + 3.0 * 80.0 - 160.0,
            "D right after A"
        );
        assert_eq!(
            g.cell_rect(5, 3).y,
            24.0 + 5.0 * 20.0 - 60.0,
            "row 6 right after 2"
        );
        assert_eq!(g.hit(60.0, 30.0), Hit::Cell { row: 0, col: 0 });
        assert_eq!(g.hit(140.0, 70.0), Hit::Cell { row: 5, col: 3 });
        assert_eq!(g.visible_cols(50.0 + 400.0), 3..8);
        assert_eq!(g.visible_rows(24.0 + 100.0), 5..9);

        let panes = g.panes(450.0, 124.0);
        assert_eq!(panes.len(), 4);
        let corner = &panes[0];
        assert_eq!((corner.rows.clone(), corner.cols.clone()), (0..2, 0..1));
        assert_eq!((corner.geom.scroll_x, corner.geom.scroll_y), (0.0, 0.0));
        let body = &panes[3];
        assert_eq!((body.rows.clone(), body.cols.clone()), (5..9, 3..8));
        assert_eq!(body.clip.x, 130.0);
        assert_eq!(body.geom.cell_rect(5, 3), g.cell_rect(5, 3));

        // Scrolling a frozen column into view moves nothing; a scrolled one keeps clear of A.
        assert_eq!(
            g.scroll_into_view(0, 0, 400.0, 100.0, 0.0, 0.0),
            (160.0, 60.0)
        );
        assert_eq!(g.scroll_into_view(5, 1, 400.0, 100.0, 0.0, 0.0).0, 0.0);
    }

    #[test]
    fn nothing_frozen_is_one_pane() {
        let panes = geom().panes(450.0, 124.0);
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0].cols, geom().visible_cols(450.0));
    }

    #[test]
    fn a1_sits_just_past_the_headers() {
        let r = geom().cell_rect(0, 0);
        assert_eq!(
            r,
            Rect {
                x: 50.0,
                y: 24.0,
                w: 80.0,
                h: 20.0
            }
        );
    }

    #[test]
    fn scrolling_moves_cells_towards_the_origin() {
        let g = GridGeom {
            scroll_x: 160.0,
            scroll_y: 40.0,
            ..geom()
        };
        // Two columns and two rows scrolled away, so C3 is now the first cell drawn.
        assert_eq!(g.cell_rect(2, 2).x, 50.0);
        assert_eq!(g.cell_rect(2, 2).y, 24.0);
    }

    /// The pair that matters: whatever `hit` names, `cell_rect` must put back around the
    /// point. An off-by-one in either direction fails here rather than by looking wrong.
    #[test]
    fn hit_and_cell_rect_are_inverses() {
        let g = GridGeom {
            scroll_x: 37.0,
            scroll_y: 11.0,
            ..geom()
        };
        for x in [50.0, 51.0, 130.0, 199.0, 500.0] {
            for y in [24.0, 25.0, 44.0, 63.0, 300.0] {
                let Hit::Cell { row, col } = g.hit(x, y) else {
                    panic!("({x}, {y}) is inside the content area");
                };
                assert!(
                    g.cell_rect(row, col).contains(x, y),
                    "({x}, {y}) hit {row},{col} whose rect is {:?}",
                    g.cell_rect(row, col)
                );
            }
        }
    }

    #[test]
    fn the_header_band_is_not_the_content() {
        let g = geom();
        assert_eq!(g.hit(10.0, 10.0), Hit::Corner);
        assert_eq!(g.hit(200.0, 10.0), Hit::ColHeader(1));
        // Mid-row, deliberately clear of the boundary grab zone the next test covers.
        assert_eq!(g.hit(10.0, 94.0), Hit::RowHeader(3));
    }

    /// A boundary belongs to the column left of it, and beats the header underneath —
    /// otherwise the resize target is unreachable.
    #[test]
    fn a_column_boundary_is_grabbable_from_either_side() {
        let g = geom();
        assert_eq!(g.hit(50.0 + 79.0, 10.0), Hit::ColEdge(0));
        assert_eq!(g.hit(50.0 + 81.0, 10.0), Hit::ColEdge(0));
        // The sheet's left edge is not a boundary: there is no column to its left.
        assert_eq!(g.hit(50.0 + 1.0, 10.0), Hit::ColHeader(0));
    }

    /// The handle straddles the corner, and is nowhere near the middle of its cell.
    #[test]
    fn the_fill_handle_sits_on_the_selections_corner() {
        let g = geom();
        let h = g.fill_handle(0, 0);
        assert!(h.contains(50.0 + 80.0 - 1.0, 24.0 + 20.0 - 1.0), "inside");
        assert!(h.contains(50.0 + 80.0 + 1.0, 24.0 + 20.0 + 1.0), "outside");
        assert!(!h.contains(50.0 + 40.0, 24.0 + 10.0), "cell centre");
    }

    /// A chart sits from the table's own corner, so scrolling moves it exactly like a cell —
    /// and its own size is untouched by either the header band or the scroll position.
    #[test]
    fn a_chart_sits_from_the_tables_own_corner_and_scrolls_with_it() {
        let g = GridGeom {
            scroll_x: 20.0,
            scroll_y: 5.0,
            ..geom()
        };
        let r = g.chart_rect(100.0, 50.0, 200.0, 120.0);
        assert_eq!(r.x, g.header_w + 100.0 - 20.0);
        assert_eq!(r.y, g.header_h + 50.0 - 5.0);
        assert_eq!((r.w, r.h), (200.0, 120.0));
    }

    /// The dropdown sits at the cell's right-hand end, clear of the text, inside the cell —
    /// and gives up rather than covering a cell too narrow to spare the room.
    #[test]
    fn the_filter_button_sits_at_the_right_end_of_its_cell() {
        let g = geom();
        let cell = g.cell_rect(0, 0);
        let b = g.filter_button(0, 0).expect("an 80x20 cell has room");
        assert!(
            b.contains(cell.x + cell.w - 4.0, cell.y + cell.h / 2.0),
            "inside"
        );
        assert!(
            !b.contains(cell.x + 4.0, cell.y + cell.h / 2.0),
            "not over the text"
        );
        assert!(
            b.x >= cell.x && b.x + b.w <= cell.x + cell.w && b.y >= cell.y,
            "within the cell: {b:?} in {cell:?}"
        );

        let narrow = GridGeom {
            cols: Sizes::new(80.0, MAX_COLS, vec![(0, 12.0)]),
            ..geom()
        };
        assert_eq!(narrow.filter_button(0, 0), None, "no room beside the text");
    }

    /// A partially visible row is a visible row, and the range never runs past the sheet.
    #[test]
    fn visible_ranges_include_the_partial_edges_and_stop_at_the_sheet() {
        let g = GridGeom {
            scroll_y: 30.0,
            ..geom()
        };
        // 30px down is halfway into row 2, and 124px of widget leaves 100px of content.
        assert_eq!(g.visible_rows(124.0), 1..7);

        let bottom = GridGeom {
            scroll_y: f64::from(MAX_ROWS) * 20.0,
            ..geom()
        };
        assert_eq!(bottom.visible_rows(124.0).end, MAX_ROWS);
    }

    /// Only as far as it has to, and never past the cell's own corner.
    #[test]
    fn scrolling_a_cell_into_view_moves_the_least_it_can() {
        let g = GridGeom {
            scroll_x: 0.0,
            scroll_y: 100.0,
            ..geom()
        };
        // Already inside: nothing moves.
        assert_eq!(
            g.scroll_into_view(6, 1, 400.0, 100.0, 0.0, 0.0),
            (0.0, 100.0)
        );
        // Above the view: its top edge.
        assert_eq!(g.scroll_into_view(2, 1, 400.0, 100.0, 0.0, 0.0).1, 40.0);
        // Below it: just far enough that its bottom edge shows.
        assert_eq!(g.scroll_into_view(10, 1, 400.0, 100.0, 0.0, 0.0).1, 120.0);
        // Wider than the page: the left edge wins, or the cell is unreadable.
        assert_eq!(g.scroll_into_view(6, 3, 50.0, 100.0, 0.0, 0.0).0, 240.0);
    }

    /// The margin: a move overshoots by a row of context, an axis that did not need to
    /// move stays put, and the cell itself is never pushed back out by its own margin.
    #[test]
    fn scrolling_with_a_margin_leaves_context_past_the_cell() {
        let g = GridGeom {
            scroll_x: 0.0,
            scroll_y: 100.0,
            ..geom()
        };
        // Already inside: the margin does not shove a view that is not moving.
        assert_eq!(
            g.scroll_into_view(6, 1, 400.0, 100.0, 80.0, 20.0),
            (0.0, 100.0)
        );
        // Below: the bottom edge plus one row of context.
        assert_eq!(g.scroll_into_view(10, 1, 400.0, 100.0, 0.0, 20.0).1, 140.0);
        // Above: the top edge minus it, clamped at the sheet's own top.
        assert_eq!(g.scroll_into_view(2, 1, 400.0, 100.0, 0.0, 20.0).1, 20.0);
        assert_eq!(g.scroll_into_view(0, 1, 400.0, 100.0, 0.0, 20.0).1, 0.0);
        // Wider than the page: the left edge still wins over the margin.
        assert_eq!(g.scroll_into_view(6, 3, 50.0, 100.0, 80.0, 0.0).0, 240.0);
    }

    #[test]
    fn a_point_past_the_sheet_clamps_rather_than_overflowing() {
        let g = geom();
        assert_eq!(g.cols.at(f64::from(u32::MAX)), MAX_COLS - 1);
        assert_eq!(g.row_at(1e18), MAX_ROWS - 1);
        assert_eq!(g.cols.at(-5.0), 0);
    }

    /// A cell in a row of its own height still contains the point that named it — the same
    /// round trip as the uniform case, which is where an off-by-one would hide.
    #[test]
    fn hit_and_cell_rect_are_inverses_with_sized_tracks() {
        let g = GridGeom {
            rows: Sizes::new(20.0, MAX_ROWS, vec![(1, 60.0)]),
            cols: Sizes::new(80.0, MAX_COLS, vec![(0, 30.0), (2, 150.0)]),
            scroll_x: 13.0,
            scroll_y: 7.0,
            ..geom()
        };
        for x in [50.0, 60.0, 120.0, 300.0, 900.0] {
            for y in [24.0, 30.0, 70.0, 110.0, 400.0] {
                let Hit::Cell { row, col } = g.hit(x, y) else {
                    panic!("({x}, {y}) is inside the content area");
                };
                assert!(
                    g.cell_rect(row, col).contains(x, y),
                    "({x}, {y}) hit {row},{col} whose rect is {:?}",
                    g.cell_rect(row, col)
                );
            }
        }
    }

    /// A click on a hidden run's collapsed boundary hits the marker rather than a resize edge,
    /// from either side.
    #[test]
    fn a_hidden_column_run_is_hit_from_either_side_of_its_collapsed_boundary() {
        let g = GridGeom {
            cols: Sizes::new(80.0, MAX_COLS, vec![(2, 0.0)]),
            ..geom()
        };
        let boundary = g.header_w + 160.0; // B (0,1) ends, D (3) starts, both at 160.
        assert_eq!(
            g.hit(boundary - 1.0, 10.0),
            Hit::HiddenCols(2, 3),
            "from B's side"
        );
        assert_eq!(
            g.hit(boundary + 1.0, 10.0),
            Hit::HiddenCols(2, 3),
            "from D's side"
        );
        // Well inside a normal column, nothing has changed.
        assert_eq!(g.hit(g.header_w + 10.0, 10.0), Hit::ColHeader(0));
    }

    /// The row twin of the column test above.
    #[test]
    fn a_hidden_row_run_is_hit_from_either_side_of_its_collapsed_boundary() {
        let g = GridGeom {
            rows: Sizes::new(20.0, MAX_ROWS, vec![(1, 0.0), (2, 0.0)]),
            ..geom()
        };
        let boundary = g.header_h + 20.0; // Row 0 ends, row 3 starts, both at 20.
        assert_eq!(g.hit(10.0, boundary - 1.0), Hit::HiddenRows(1, 3));
        assert_eq!(g.hit(10.0, boundary + 1.0), Hit::HiddenRows(1, 3));
    }

    /// The marker sits exactly on the collapsed boundary, spanning the header band on the
    /// axis perpendicular to the run.
    #[test]
    fn hidden_run_markers_sit_on_the_collapsed_boundary() {
        let g = GridGeom {
            cols: Sizes::new(80.0, MAX_COLS, vec![(2, 0.0)]),
            rows: Sizes::new(20.0, MAX_ROWS, vec![(1, 0.0)]),
            ..geom()
        };
        let col_marker = g.hidden_col_marker(2);
        assert_eq!(col_marker.x + col_marker.w / 2.0, g.header_w + 160.0);
        assert_eq!((col_marker.y, col_marker.h), (0.0, g.header_h));

        let row_marker = g.hidden_row_marker(1);
        assert_eq!(row_marker.y + row_marker.h / 2.0, g.header_h + 20.0);
        assert_eq!((row_marker.x, row_marker.w), (0.0, g.header_w));
    }

    /// `doc/view-modes.md` §3.2, which is one rule with three consequences: the hint takes
    /// the end the value is not at, it is elided into whatever is left, and it is dropped
    /// before the value gives up a pixel.
    #[test]
    fn a_name_hint_takes_what_the_value_leaves_and_never_the_other_way_round() {
        let g = geom();
        let cell = g.cell_rect(0, 0); // 80 wide
        let pad = 3.0;

        // A number sits right, so its hint sits left, at its natural width.
        let left = hint_rect(cell, 20.0, 30.0, true, pad).expect("room for both");
        assert_eq!((left.x, left.w), (cell.x + pad, 30.0));

        // A label sits left, so its hint sits right, hard against the padding.
        let right = hint_rect(cell, 20.0, 30.0, false, pad).expect("room for both");
        assert_eq!(right.x + right.w, cell.x + cell.w - pad);

        // A wide value squeezes the hint rather than being squeezed by it…
        let squeezed = hint_rect(cell, 45.0, 30.0, true, pad).expect("room for some of it");
        assert!(squeezed.w < 30.0, "elided: {squeezed:?}");

        // …and past a point the hint goes rather than shrink to a stub. Both floors bite:
        // too few pixels, and too little of the name left to read.
        assert_eq!(hint_rect(cell, 55.0, 30.0, true, pad), None, "the pixels");
        assert_eq!(hint_rect(cell, 30.0, 90.0, true, pad), None, "the fraction");
        assert_eq!(hint_rect(cell, 100.0, 30.0, false, pad), None);

        // Whatever it gets, it stays inside the cell it belongs to.
        for value_w in [0.0, 10.0, 40.0] {
            for value_right in [true, false] {
                let Some(r) = hint_rect(cell, value_w, 30.0, value_right, pad) else {
                    continue;
                };
                assert!(
                    r.x >= cell.x + pad && r.x + r.w <= cell.x + cell.w - pad,
                    "{r:?} outside {cell:?}"
                );
            }
        }
    }

    /// A name over a range is one hint at the first visible cell of it — so scrolling moves
    /// the hint rather than losing it, and forty-nine copies never happen.
    #[test]
    fn a_range_hint_follows_the_first_visible_cell_of_the_anchor() {
        let anchor = (1..50, 0..1);
        let g = geom();
        assert_eq!(g.hint_cell(anchor.clone(), (0..10, 0..5)), Some((1, 0)));
        // Scrolled past the anchor's top: the hint moves down to the first row on screen.
        assert_eq!(g.hint_cell(anchor.clone(), (20..30, 0..5)), Some((20, 0)));
        // Scrolled past it entirely, or sideways off it: no hint at all.
        assert_eq!(g.hint_cell(anchor.clone(), (60..70, 0..5)), None);
        assert_eq!(g.hint_cell(anchor.clone(), (0..10, 3..5)), None);
        // A single-cell anchor is the same rule with a rectangle of one.
        assert_eq!(g.hint_cell((4..5, 2..3), (0..10, 0..5)), Some((4, 2)));

        // A filter gives the rows it hides a height of zero, and a hint drawn into one of
        // those is a hint nobody sees — so the first *shown* row carries it.
        let filtered = GridGeom {
            rows: Sizes::new(20.0, MAX_ROWS, vec![(1, 0.0), (2, 0.0)]),
            ..geom()
        };
        assert_eq!(filtered.hint_cell(anchor, (0..10, 0..5)), Some((3, 0)));
        // An anchor entirely inside hidden rows has nowhere to put its hint.
        assert_eq!(filtered.hint_cell((1..3, 0..1), (0..10, 0..5)), None);
    }
}
