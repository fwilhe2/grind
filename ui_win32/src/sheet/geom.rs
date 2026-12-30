// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where a cell is in pixels, and which cell a pixel is in — the grid's pixel arithmetic as pure
//! functions, **no Windows types and no `unsafe`**, so it tests on Linux. A prefix-sum axis per
//! direction, and two coordinate spaces, which mixing is the bug this module prevents:
//!
//! * **content** — `(0, 0)` is cell A1's top-left corner, extending to the sheet's full 1048576 ×
//!   16384. Nothing scrolls here.
//! * **client** — `(0, 0)` is the client area's top-left, so the header band is at `x < header_w`
//!   / `y < header_h` and the content is offset by the scroll position.
//!
//! [`GridGeom::cell_rect`] converts one way and [`GridGeom::hit`] the other, tested as a round
//! trip.

use std::ops::Range;

/// ODF's sheet bounds, which are also the scrollable extent (§3.2). The core's, not a second
/// opinion: a scrollbar that ended somewhere the reader does not is a bug waiting.
pub use grind_sheet::{MAX_COLS, MAX_ROWS};

/// Pixels to an ODF millimetre at the notional 96 dpi Windows calls 100%. The monitor's DPI
/// multiplies this ([`scale`]), so a 2.5cm column is 2.5cm on a correctly configured screen.
pub const PX_PER_MM: f64 = 96.0 / 25.4;

/// A filter button's (min, max) side, in design units; `GridGeom::filter_button` clamps a cell's
/// height into it.
const FILTER_BUTTON: (f64, f64) = (9.0, 18.0);
/// A checkbox's box, in device-independent pixels — a little under a line of cell text.
const CHECKBOX: f64 = 13.0;

/// A length at 100% scaling, in the pixels a display at `dpi` has — the one place a design
/// measurement becomes a device one. Per-monitor DPI v2 changes the answer when the window moves
/// between monitors, so nothing measured is ever stored scaled.
pub fn scale(value: f64, dpi: u32) -> f64 {
    value * f64::from(dpi) / 96.0
}

/// A rectangle in client space.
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

    /// The same rectangle as the integer edges GDI draws between — rounded, and as edges rather
    /// than origin and size, so adjacent cells share a boundary instead of leaving a seam at some
    /// scroll offsets.
    pub fn edges(&self) -> (i32, i32, i32, i32) {
        let left = self.x.round() as i32;
        let top = self.y.round() as i32;
        let right = (self.x + self.w).round() as i32;
        let bottom = (self.y + self.h).round() as i32;
        (left, top, right, bottom)
    }
}

/// What sits under a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Cell {
        row: u32,
        col: u32,
    },
    RowHeader(u32),
    ColHeader(u32),
    /// The button where the two header bands meet, which selects the whole sheet.
    Corner,
    /// Window furniture that is not the grid — the strip above it and the status bar below. Not
    /// [`Hit::Corner`]: the corner selects everything when clicked, and the status bar must not.
    Chrome,
}

/// A header boundary that can be grabbed to size a track: the column or row whose far edge it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Col(u32),
    Row(u32),
}

/// How big each track on one axis is (`grind_sheet::tracks`).
pub use grind_sheet::tracks::Sizes;

/// A millimetre in this shell's unit at `dpi` — what [`Sizes::from_lengths`] is handed. Converted
/// to 96-dpi pixels first and *then* scaled, so frames stay byte-identical.
pub fn mm_to_px(dpi: u32) -> impl Fn(f64) -> f64 {
    move |mm| scale(mm * PX_PER_MM, dpi)
}

/// How close to a header boundary a point counts as being on it, in pixels at 100%.
const EDGE_GRAB: f64 = 4.0;

/// The number picker's width at 100% — room for `Date Time` or `General` and the chevron.
pub const NUMBER_W: f64 = 104.0;

/// Everything needed to place a cell: the header band, the two axes' sizes, and which track is at
/// the view's top-left. The scroll position is a **track index, not a pixel offset**: a Win32
/// scrollbar's range is an `i32`, and 1048576 rows is twenty million pixels, where in rows it is
/// exact. Excel scrolls by whole rows too.
#[derive(Clone, Debug, PartialEq)]
pub struct GridGeom {
    /// The **format strip** at the very top (decision 4, `sheet/format.rs`) — above the name box
    /// and formula bar, where a spreadsheet keeps its formatting, which keeps the formula bar
    /// against the cells, and where the text pane's strip is.
    pub format_h: f64,
    /// The strip under it that holds the name box and, beside it, the
    /// formula bar. Everything below is offset by it, which is why it is part of the geometry
    /// rather than a constant the painter knows.
    pub strip_h: f64,
    /// The notice bar under the strip, **zero when there is no notice** — a height rather than a
    /// flag, so every rectangle below is one expression either way.
    pub banner_h: f64,
    /// The assist band under the notice bar, zero with nothing to assist with. A second band
    /// rather than a second use of the first: a formula that will not parse leaves a notice up
    /// while the edit is open, when the signature hint is most worth having.
    pub hint_h: f64,
    pub header_w: f64,
    pub header_h: f64,
    /// The height of the status bar at the foot of the window; the grid stops above it.
    pub status_h: f64,
    /// The Details pane's width on the right of the cells, zero when it is closed.
    pub pane_w: f64,
    pub rows: Sizes,
    pub cols: Sizes,
    pub first_row: u32,
    pub first_col: u32,
    /// The client area, in pixels.
    pub width: f64,
    pub height: f64,
    /// The DPI every measurement above was built at — carried here, since the painter needs it too
    /// and two copies is how a `WM_DPICHANGED` rebuilds the geometry but not the fonts.
    pub dpi: u32,
    /// The zoom, a factor on every cell (the tracks are built already scaled by it; this is what
    /// the painter needs to scale what it draws in them). 1.0 is 100%.
    pub zoom: f64,
    /// How many rows and columns stay put (`App::frozen`). `first_row` and `first_col` never go
    /// below them: the tracks that scroll start where the frozen ones end.
    pub frozen_rows: u32,
    pub frozen_cols: u32,
    /// Which tracks of each axis [`GridGeom::visible_rows`] and [`GridGeom::visible_cols`] answer
    /// with: the ones that scroll, unless this is the geometry of a frozen pane
    /// ([`GridGeom::panes`]).
    pub frozen_pane: (bool, bool),
}

/// One of up to four rectangles the cells are drawn in with frozen rows or columns: its own
/// geometry, whose visible tracks are the pane's, and its clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub geom: GridGeom,
    pub clip: Rect,
}

impl GridGeom {
    /// Where the column header band starts — under the strip, and under whichever of the two
    /// bands are showing. Named because five rectangles below depend on it and a banner that
    /// moved four of them would be a very confusing bug.
    pub fn header_top(&self) -> f64 {
        self.format_h + self.strip_h + self.banner_h + self.hint_h
    }

    /// The rectangle the cells occupy — the client area less the strip, the banner, the headers
    /// and the status bar.
    pub fn body(&self) -> Rect {
        Rect {
            x: self.header_w,
            y: self.header_top() + self.header_h,
            w: (self.width - self.header_w - self.pane_w).max(0.0),
            h: (self.height - self.header_top() - self.header_h - self.status_h).max(0.0),
        }
    }

    /// The Details pane: right of the cells, from the column headers' top to the status bar.
    pub fn pane_rect(&self) -> Rect {
        let top = self.header_top();
        Rect {
            x: (self.width - self.pane_w).max(0.0),
            y: top,
            w: self.pane_w.min(self.width),
            h: (self.height - top - self.status_h).max(0.0),
        }
    }

    /// The format strip, across the very top of the window.
    pub fn format_rect(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w: self.width,
            h: self.format_h.min(self.height),
        }
    }

    /// The command bar across the top, laid out over `slots` (`commandbar::slots`), with `…` at
    /// its end for the formatting it leaves out.
    pub fn bar(&self, slots: &[crate::commandbar::Slot]) -> crate::commandbar::Laid {
        let toggle = self.details_toggle_rect();
        let trailing = self.width - toggle.x + scale(crate::theme::space::GAP, self.dpi);
        crate::commandbar::lay_out(self.format_rect(), self.dpi, slots, trailing, true)
    }

    /// The Details pane's toggle, at the command bar's far end where File Explorer has it.
    pub fn details_toggle_rect(&self) -> Rect {
        let band = self.format_rect();
        let h = scale(crate::theme::space::CONTROL_H, self.dpi).min(band.h);
        Rect {
            x: (band.w - scale(crate::theme::space::GROUP, self.dpi) - h).max(0.0),
            y: band.y + ((band.h - h) / 2.0).max(0.0),
            w: h,
            h,
        }
    }

    /// The strip under the format strip, holding the name box and the formula bar.
    pub fn strip_rect(&self) -> Rect {
        Rect {
            x: 0.0,
            y: self.format_h,
            w: self.width,
            h: self.strip_h.min((self.height - self.format_h).max(0.0)),
        }
    }

    /// The notice bar, which is empty when [`GridGeom::banner_h`] is zero.
    pub fn banner_rect(&self) -> Rect {
        Rect {
            x: 0.0,
            y: self.format_h + self.strip_h,
            w: self.width,
            h: self.banner_h,
        }
    }

    /// The assist band, under the notice bar and over the headers, and empty when
    /// [`GridGeom::hint_h`] is zero.
    pub fn hint_rect(&self) -> Rect {
        Rect {
            x: 0.0,
            y: self.format_h + self.strip_h + self.banner_h,
            w: self.width,
            h: self.hint_h,
        }
    }

    /// The name box inside the strip: the row header's width plus a column, wide enough for
    /// `Sheet1.AA1234` without looking like a formula bar — **a 32-pixel control centred in a
    /// 44-pixel strip**, Fluent's control height and margin.
    pub fn name_box_rect(&self) -> Rect {
        let margin = scale(crate::theme::space::GROUP, self.dpi);
        let h = scale(crate::theme::space::CONTROL_H, self.dpi).min(self.strip_h);
        Rect {
            x: margin,
            y: self.format_h + ((self.strip_h - h) / 2.0).max(0.0),
            w: (self.header_w * 3.0).min((self.width - margin * 2.0).max(0.0)),
            h,
        }
    }

    /// The formula bar: the rest of the strip after the name box. Two read-outs on one strip —
    /// where the selection is and what is in it (decision 4) — and no verbs.
    pub fn formula_rect(&self) -> Rect {
        let margin = scale(crate::theme::space::GROUP, self.dpi);
        let name = self.name_box_rect();
        let x = name.x + name.w + scale(crate::theme::space::GAP * 2.0, self.dpi);
        Rect {
            x,
            y: name.y,
            w: (self.width - x - margin).max(0.0),
            h: name.h,
        }
    }

    /// [`card_in`] at this window's scaling — the notice bar and the assist band.
    pub fn card_in(&self, band: Rect) -> Rect {
        card_in(band, self.dpi)
    }

    /// Where the in-cell editor goes: the active cell, clipped to the body, since a child control
    /// over the header band or status bar would sit on chrome the painter owns. A cell scrolled
    /// out of sight gives an empty rectangle, and the editor then goes on the formula bar.
    pub fn editor_rect(&self, row: u32, col: u32) -> Rect {
        let body = self.body();
        let cell = self.cell_rect(row, col);
        let left = cell.x.max(body.x);
        let top = cell.y.max(body.y);
        let right = (cell.x + cell.w).min(body.x + body.w);
        let bottom = (cell.y + cell.h).min(body.y + body.h);
        Rect {
            x: left,
            y: top,
            w: (right - left).max(0.0),
            h: (bottom - top).max(0.0),
        }
    }

    /// The fill handle: a small square on the bottom-right corner of the cell `end`, the
    /// selection's last. `None` when that corner is outside the body.
    pub fn fill_handle(&self, end: grind_sheet::Pos) -> Option<Rect> {
        let cell = self.cell_rect(end.row, end.col);
        let side = scale(7.0, self.dpi);
        let (x, y) = (cell.x + cell.w, cell.y + cell.h);
        let body = self.body();
        (x > body.x && x <= body.x + body.w && y > body.y && y <= body.y + body.h).then_some(Rect {
            x: x - side / 2.0 - 1.0,
            y: y - side / 2.0 - 1.0,
            w: side,
            h: side,
        })
    }

    /// Where a press means the selection's arithmetic: the right half of the status bar, where
    /// it is drawn right-aligned. The tabs and the spelling chip are hit-tested first.
    pub fn on_summary(&self, x: f64, y: f64) -> bool {
        self.status_rect().contains(x, y) && x >= self.width / 2.0
    }

    pub fn status_rect(&self) -> Rect {
        Rect {
            x: 0.0,
            y: (self.height - self.status_h).max(0.0),
            w: self.width,
            h: self.status_h.min(self.height),
        }
    }

    /// How far the tracks that scroll have scrolled: past the frozen ones, the first of them sits
    /// where they end.
    fn scroll_x(&self) -> f64 {
        self.cols.offset_of(self.first_col) - self.frozen_size().0
    }

    fn scroll_y(&self) -> f64 {
        self.rows.offset_of(self.first_row) - self.frozen_size().1
    }

    /// How wide the frozen columns are, and how tall the frozen rows.
    pub fn frozen_size(&self) -> (f64, f64) {
        (
            self.cols.offset_of(self.frozen_cols),
            self.rows.offset_of(self.frozen_rows),
        )
    }

    /// A column's scroll: none when it is frozen.
    fn col_scroll(&self, col: u32) -> f64 {
        if col < self.frozen_cols {
            0.0
        } else {
            self.scroll_x()
        }
    }

    fn row_scroll(&self, row: u32) -> f64 {
        if row < self.frozen_rows {
            0.0
        } else {
            self.scroll_y()
        }
    }

    /// The panes the body is drawn as: none with nothing frozen, else the frozen corner, band and
    /// column beside the pane that scrolls, each where it has room.
    pub fn panes(&self) -> Vec<Pane> {
        if self.frozen_rows == 0 && self.frozen_cols == 0 {
            return Vec::new();
        }
        let body = self.body();
        let (frozen_w, frozen_h) = self.frozen_size();
        let (frozen_w, frozen_h) = (frozen_w.min(body.w), frozen_h.min(body.h));
        let axis = |frozen: u32, size: f64, room: f64| {
            let mut parts = Vec::new();
            if frozen > 0 && size > 0.0 {
                parts.push((true, 0.0, size));
            }
            if room > size {
                parts.push((false, size, room - size));
            }
            parts
        };
        let mut panes = Vec::new();
        for (rows_frozen, y, h) in axis(self.frozen_rows, frozen_h, body.h) {
            for (cols_frozen, x, w) in axis(self.frozen_cols, frozen_w, body.w) {
                panes.push(Pane {
                    geom: GridGeom {
                        frozen_pane: (rows_frozen, cols_frozen),
                        ..self.clone()
                    },
                    clip: Rect {
                        x: body.x + x,
                        y: body.y + y,
                        w,
                        h,
                    },
                });
            }
        }
        panes
    }

    /// Where a cell is drawn, in client space. Off-screen answers are returned rather than
    /// clipped — the caller is iterating a viewport it already asked for.
    pub fn cell_rect(&self, row: u32, col: u32) -> Rect {
        Rect {
            x: self.header_w + self.cols.offset_of(col) - self.col_scroll(col),
            y: self.header_top() + self.header_h + self.rows.offset_of(row) - self.row_scroll(row),
            w: self.cols.size_of(col),
            h: self.rows.size_of(row),
        }
    }

    /// The box of a checkbox drawn in a cell: a square at the cell's leading edge, `CHECKBOX`
    /// device-independent pixels where there is room and smaller where not, centred down it — what
    /// is drawn, and what a click must land in.
    pub fn checkbox(&self, row: u32, col: u32) -> Rect {
        let cell = self.cell_rect(row, col);
        let pad = scale(3.0, self.dpi);
        let side = scale(CHECKBOX, self.dpi)
            .min(cell.h - 2.0)
            .min(cell.w - 2.0 * pad)
            .max(0.0);
        Rect {
            x: cell.x + pad,
            y: cell.y + (cell.h - side) / 2.0,
            w: side,
            h: side,
        }
    }

    /// Where an autofilter's dropdown button sits in one heading cell: a square at its right
    /// edge, `None` when the cell cannot hold one and still show some of its text.
    pub fn filter_button(&self, row: u32, col: u32) -> Option<Rect> {
        let cell = self.cell_rect(row, col);
        let (min, max) = (
            scale(FILTER_BUTTON.0, self.dpi),
            scale(FILTER_BUTTON.1, self.dpi),
        );
        let size = (cell.h - 2.0).clamp(min, max);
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

    /// The button that offers the list of the cell at `at`, outside the cell at its right end, so
    /// that what the cell shows does not move when it is selected. `None` when that is off the body.
    pub fn list_button(&self, at: grind_sheet::Pos) -> Option<Rect> {
        let cell = self.cell_rect(at.row, at.col);
        let size = cell.h.min(scale(FILTER_BUTTON.1, self.dpi));
        let (x, y) = (cell.x + cell.w + 1.0, cell.y + cell.h - size);
        let body = self.body();
        let shown = x >= body.x && x < body.x + body.w && y >= body.y && y < body.y + body.h;
        (shown && size > 0.0).then_some(Rect {
            x,
            y,
            w: size,
            h: size,
        })
    }

    /// One column's header button.
    pub fn col_header_rect(&self, col: u32) -> Rect {
        let cell = self.cell_rect(0, col);
        Rect {
            x: cell.x,
            y: self.header_top(),
            w: cell.w,
            h: self.header_h,
        }
    }

    /// One row's header button.
    pub fn row_header_rect(&self, row: u32) -> Rect {
        let cell = self.cell_rect(row, 0);
        Rect {
            x: 0.0,
            y: cell.y,
            w: self.header_w,
            h: cell.h,
        }
    }

    /// The rows meeting the body, as a half-open range, one past the last partly visible row, so a
    /// half-drawn bottom row is drawn rather than left a gap.
    ///
    /// With frozen rows, the ones that scroll — or in a frozen pane's geometry, the frozen ones.
    pub fn visible_rows(&self) -> Range<u32> {
        if self.frozen_pane.0 {
            return 0..self.frozen_rows.min(self.rows.count());
        }
        let body = self.body();
        let end = self.rows.at(self.scroll_y() + body.h) + 1;
        self.first_row..end.min(self.rows.count()).max(self.first_row)
    }

    pub fn visible_cols(&self) -> Range<u32> {
        if self.frozen_pane.1 {
            return 0..self.frozen_cols.min(self.cols.count());
        }
        let body = self.body();
        let end = self.cols.at(self.scroll_x() + body.w) + 1;
        self.first_col..end.min(self.cols.count()).max(self.first_col)
    }

    /// Where a point `dx`, `dy` into the body is in content space: over the frozen tracks where it
    /// is, past them scrolled.
    fn content(&self, dx: f64, dy: f64) -> (f64, f64) {
        let (frozen_w, frozen_h) = self.frozen_size();
        (
            dx + if dx < frozen_w { 0.0 } else { self.scroll_x() },
            dy + if dy < frozen_h { 0.0 } else { self.scroll_y() },
        )
    }

    /// What sits under a client-space point. The strip and the status bar answer [`Hit::Chrome`] —
    /// the corner button selects the whole sheet, so folding the status bar into it would make a
    /// click there select a million rows.
    pub fn hit(&self, x: f64, y: f64) -> Hit {
        let body = self.body();
        if y < self.header_top() || y >= body.y + body.h || x >= body.x + body.w {
            return Hit::Chrome;
        }
        let (cx, cy) = self.content(x - body.x, y - body.y);
        let col = || self.cols.at(cx);
        let row = || self.rows.at(cy);
        match (x >= body.x, y >= body.y) {
            (true, true) => Hit::Cell {
                row: row(),
                col: col(),
            },
            (true, false) => Hit::ColHeader(col()),
            (false, true) => Hit::RowHeader(row()),
            (false, false) => Hit::Corner,
        }
    }

    /// The header boundary under a client-space point, if one is within a few pixels of it: the
    /// right edge of a column in the column band, the bottom edge of a row in the row band
    /// ([`Sizes::edge_near`]: the nearer boundary wins, and a hidden track has none).
    pub fn edge_at(&self, x: f64, y: f64) -> Option<Edge> {
        let body = self.body();
        let grab = scale(EDGE_GRAB, self.dpi);
        let top = self.header_top();
        if y >= top && y < body.y && x >= body.x && x < body.x + body.w {
            return self
                .cols
                .edge_near(self.content(x - body.x, 0.0).0, grab)
                .map(Edge::Col);
        }
        if x >= 0.0 && x < body.x && y >= body.y && y < body.y + body.h {
            return self
                .rows
                .edge_near(self.content(0.0, y - body.y).1, grab)
                .map(Edge::Row);
        }
        None
    }

    /// The scrollbar's maximum first row, so that the last row can reach the top of the body
    /// and no further.
    pub fn max_first_row(&self) -> u32 {
        let room = self.body().h - self.frozen_size().1;
        self.rows.last_start(room.max(0.0)).max(self.frozen_rows)
    }

    pub fn max_first_col(&self) -> u32 {
        let room = self.body().w - self.frozen_size().0;
        self.cols.last_start(room.max(0.0)).max(self.frozen_cols)
    }

    /// Move the view by whole tracks, skipping hidden ones and stopping at the ends — the
    /// scrollbars and the wheel both, so a wheel notch and three arrow clicks land alike. Never
    /// onto a frozen track: those do not scroll.
    pub fn scroll_rows(&mut self, delta: i64) {
        let at = step(&self.rows, self.first_row, delta, self.max_first_row());
        self.first_row = at.max(self.frozen_rows);
    }

    pub fn scroll_cols(&mut self, delta: i64) {
        let at = step(&self.cols, self.first_col, delta, self.max_first_col());
        self.first_col = at.max(self.frozen_cols);
    }

    /// How many rows a `PageDown` moves — the body's worth, and never fewer than one, so that a
    /// window shorter than a single row still goes somewhere.
    pub fn page_rows(&self) -> i64 {
        let body = self.body();
        let end = self.rows.at(self.scroll_y() + body.h);
        i64::from(end.saturating_sub(self.first_row)).max(1)
    }

    pub fn page_cols(&self) -> i64 {
        let body = self.body();
        let end = self.cols.at(self.scroll_x() + body.w);
        i64::from(end.saturating_sub(self.first_col)).max(1)
    }
}

/// A band drawn as an **inset card**: the notice bar in either pane, and the assist band — a
/// sentence about something, not a piece of the window's structure, as Fluent's `InfoBar` is a
/// rounded rectangle with a margin. The horizontal margin is [`crate::theme::space::GROUP`], the
/// strip's own, so the name box and every band below line up. A free function since both panes
/// need it.
pub fn card_in(band: Rect, dpi: u32) -> Rect {
    let margin = scale(crate::theme::space::GROUP, dpi);
    let gap = scale(crate::theme::space::GAP, dpi);
    Rect {
        x: margin,
        y: band.y + gap,
        w: (band.w - margin * 2.0).max(0.0),
        h: (band.h - gap * 2.0).max(0.0),
    }
}

/// The close button at the right end of a notice card: a square as tall as the card, so the
/// notice bar can always be dismissed.
pub fn dismiss_in(card: Rect) -> Rect {
    let side = card.h.min(card.w);
    Rect {
        x: card.x + card.w - side,
        y: card.y,
        w: side,
        h: side,
    }
}

/// The action button inside a notice card, immediately left of [`dismiss_in`].
pub fn banner_action_in(card: Rect, dpi: u32) -> Rect {
    let close = dismiss_in(card);
    let pad = scale(3.0, dpi);
    let w = scale(150.0, dpi).min((close.x - card.x - pad * 2.0).max(0.0));
    let h = (card.h - pad * 2.0).max(0.0);
    Rect {
        x: close.x - pad - w,
        y: card.y + pad,
        w,
        h,
    }
}

/// One axis' scroll step: `delta` visible tracks from `from`, clamped to `[0, max]`.
fn step(sizes: &Sizes, from: u32, delta: i64, max: u32) -> u32 {
    let mut at = from;
    for _ in 0..delta.unsigned_abs() {
        let next = if delta > 0 {
            at.checked_add(1).and_then(|i| sizes.next_visible(i))
        } else {
            at.checked_sub(1).and_then(|i| sizes.prev_visible(i))
        };
        match next {
            Some(next) => at = next,
            None => break,
        }
    }
    at.min(max)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn geom() -> GridGeom {
        GridGeom {
            format_h: 0.0,
            strip_h: 0.0,
            banner_h: 0.0,
            hint_h: 0.0,
            header_w: 40.0,
            header_h: 20.0,
            status_h: 22.0,
            pane_w: 0.0,
            rows: Sizes::new(20.0, MAX_ROWS, vec![(1, 60.0)]),
            cols: Sizes::new(80.0, MAX_COLS, vec![(0, 30.0), (2, 150.0)]),
            first_row: 0,
            first_col: 0,
            width: 800.0,
            height: 600.0,
            dpi: 96,
            zoom: 1.0,
            frozen_rows: 0,
            frozen_cols: 0,
            frozen_pane: (false, false),
        }
    }

    /// The handle sits on the last cell's corner, and off-screen it is not there.
    #[test]
    fn the_fill_handle_is_on_the_last_cells_corner() {
        let g = geom();
        let end = grind_sheet::Pos::new(1, 1);
        let cell = g.cell_rect(1, 1);
        let handle = g.fill_handle(end).unwrap();
        assert!(handle.contains(cell.x + cell.w - 1.0, cell.y + cell.h - 1.0));
        assert!(!handle.contains(cell.x + 2.0, cell.y + 2.0));
        assert_eq!(g.fill_handle(grind_sheet::Pos::new(10_000, 0)), None);
    }

    /// The arithmetic answers on the status bar's right half only.
    #[test]
    fn the_summary_is_the_status_bars_right_half() {
        let g = geom();
        assert!(g.on_summary(700.0, 590.0));
        assert!(!g.on_summary(100.0, 590.0), "the tabs' half");
        assert!(!g.on_summary(700.0, 300.0), "the grid");
    }

    /// Column A (30px) and row 1 frozen, scrolled to D and row 5: A and 1 stay, D and 5 start right
    /// after them, a click over A is A, and the four panes each answer with their own tracks.
    #[test]
    fn frozen_tracks_stay_and_the_rest_start_after_them() {
        let g = GridGeom {
            frozen_rows: 1,
            frozen_cols: 1,
            first_row: 4,
            first_col: 3,
            ..geom()
        };
        let body = g.body();
        assert_eq!(g.cell_rect(0, 0).x, body.x);
        assert_eq!(g.cell_rect(0, 0).y, body.y);
        assert_eq!(g.cell_rect(4, 3).x, body.x + 30.0, "D right after A");
        assert_eq!(g.cell_rect(4, 3).y, body.y + 20.0, "row 5 right after 1");
        assert_eq!(
            g.hit(body.x + 5.0, body.y + 5.0),
            Hit::Cell { row: 0, col: 0 }
        );
        assert_eq!(
            g.hit(body.x + 35.0, body.y + 25.0),
            Hit::Cell { row: 4, col: 3 }
        );
        assert_eq!(g.visible_cols().start, 3);
        let panes = g.panes();
        assert_eq!(panes.len(), 4);
        assert_eq!(panes[0].geom.visible_cols(), 0..1);
        assert_eq!(panes[0].geom.visible_rows(), 0..1);
        assert_eq!(panes[3].geom.visible_cols().start, 3);
        assert!(
            geom().panes().is_empty(),
            "nothing frozen is drawn as before"
        );

        let mut scrolled = g.clone();
        scrolled.scroll_cols(-10);
        assert_eq!(scrolled.first_col, 1, "never onto a frozen column");
    }

    /// A header boundary is grabbed within a few pixels either side of it, in its own band only,
    /// and not when the track it ends takes no room.
    #[test]
    fn a_header_boundary_can_be_grabbed() {
        let g = geom();
        // Column 0 is 30 wide, so its far edge is at x = 40 + 30 = 70, in the header band (y < 20).
        assert_eq!(g.edge_at(70.0, 10.0), Some(Edge::Col(0)));
        assert_eq!(
            g.edge_at(73.0, 10.0),
            Some(Edge::Col(0)),
            "a few pixels either side"
        );
        assert_eq!(g.edge_at(120.0, 10.0), None, "the middle of a column");
        assert_eq!(g.edge_at(70.0, 100.0), None, "not in the cells");
        // Row 0 is 20 tall under a 20 tall band: its far edge is at y = 40, in the row band.
        assert_eq!(g.edge_at(10.0, 40.0), Some(Edge::Row(0)));
        assert_eq!(g.edge_at(10.0, 25.0), None);
    }

    /// The round trip this module exists for: every rectangle contains the point that made it.
    #[test]
    fn a_cell_rect_contains_its_own_hit() {
        let mut g = geom();
        for (first_row, first_col) in [(0, 0), (3, 1), (17, 9)] {
            g.first_row = first_row;
            g.first_col = first_col;
            for row in g.visible_rows() {
                for col in g.visible_cols() {
                    let r = g.cell_rect(row, col);
                    if r.w == 0.0 || r.h == 0.0 {
                        continue;
                    }
                    let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    if !g.body().contains(x, y) {
                        continue; // partly scrolled off the bottom or right edge
                    }
                    assert_eq!(g.hit(x, y), Hit::Cell { row, col }, "{row},{col}");
                    assert!(r.contains(x, y));
                }
            }
        }
    }

    #[test]
    fn the_filter_button_sits_at_the_right_end_of_its_cell() {
        let g = geom();
        let cell = g.cell_rect(0, 1); // an 80x20 cell — column 1 carries no size of its own
        let b = g.filter_button(0, 1).expect("an 80x20 cell has room");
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
            cols: Sizes::new(80.0, MAX_COLS, vec![(1, 12.0)]),
            ..geom()
        };
        assert_eq!(narrow.filter_button(0, 1), None, "no room at all");
    }

    #[test]
    fn a_list_button_sits_beside_its_cell() {
        let g = geom();
        let cell = g.cell_rect(0, 1);
        let b = g.list_button(grind_sheet::Pos::new(0, 1)).expect("in view");
        assert!(b.x >= cell.x + cell.w && b.y >= cell.y, "{b:?} by {cell:?}");
        assert_eq!(b.y + b.h, cell.y + cell.h);
        let far = grind_sheet::Pos::new(9_000, 1);
        assert_eq!(g.list_button(far), None, "off the body");
    }

    #[test]
    fn the_headers_and_the_corner_are_where_they_look() {
        let g = geom();
        assert_eq!(g.hit(4.0, 4.0), Hit::Corner);
        assert_eq!(g.hit(45.0, 4.0), Hit::ColHeader(0));
        assert_eq!(g.hit(4.0, 25.0), Hit::RowHeader(0));
        assert_eq!(g.hit(4.0, 45.0), Hit::RowHeader(1));
        // The status bar is not the grid, and it is not the corner either — clicking the
        // corner selects the whole sheet, and clicking the status bar must not.
        assert_eq!(g.hit(4.0, 590.0), Hit::Chrome);
    }

    /// The strip pushes everything down by its own height, and is itself neither a header nor
    /// the corner — the name box lives in it and a click there belongs to the name box.
    #[test]
    fn the_strip_takes_its_height_off_the_top_and_owns_its_own_clicks() {
        let mut g = geom();
        g.strip_h = 30.0;
        assert_eq!(g.hit(4.0, 4.0), Hit::Chrome);
        assert_eq!(g.hit(200.0, 15.0), Hit::Chrome);
        // Everything below it has moved down by exactly the strip's height.
        assert_eq!(g.hit(45.0, 4.0 + 30.0), Hit::ColHeader(0));
        assert_eq!(g.hit(4.0, 25.0 + 30.0), Hit::RowHeader(0));
        assert_eq!(g.body().y, 50.0);
        assert_eq!(g.cell_rect(0, 0).y, 50.0);
        assert_eq!(g.col_header_rect(0).y, 30.0);
        // And it costs the body exactly that much height, so a page is shorter.
        assert_eq!(g.body().h, 600.0 - 30.0 - 20.0 - 22.0);
    }

    /// The two bands stack rather than share, and each one costs the grid exactly its own
    /// height — a notice and a signature hint are routinely up together.
    #[test]
    fn the_notice_bar_and_the_assist_band_stack_under_the_strip() {
        let mut g = geom();
        g.strip_h = 30.0;
        let plain = g.body();
        g.banner_h = 26.0;
        g.hint_h = 24.0;
        assert_eq!(g.banner_rect().y, 30.0);
        assert_eq!(g.hint_rect().y, 30.0 + 26.0, "the hint is under the notice");
        assert_eq!(g.header_top(), 30.0 + 26.0 + 24.0);
        assert_eq!(g.body().h, plain.h - 26.0 - 24.0);
        // Neither band is the grid: a click on one must not reach the corner button.
        assert_eq!(g.hit(4.0, 35.0), Hit::Chrome);
        assert_eq!(g.hit(4.0, 60.0), Hit::Chrome);
        assert_eq!(g.hit(4.0, g.header_top() + 2.0), Hit::Corner);
    }

    #[test]
    fn the_name_box_sits_inside_the_strip() {
        let mut g = geom();
        g.strip_h = crate::sheet::draw::STRIP_H;
        let box_ = g.name_box_rect();
        assert!(box_.y > 0.0 && box_.y + box_.h <= g.strip_h);
        assert!(box_.x > 0.0 && box_.w > 0.0);
        // A control of Fluent's height, centred.
        assert_eq!(box_.h, crate::theme::space::CONTROL_H);
        assert_eq!(box_.y, (g.strip_h - box_.h) / 2.0);
        assert_eq!(box_.x, crate::theme::space::GROUP);
    }

    /// A band that is a sentence is drawn as a card inside its own band, with the same margin the
    /// strip's fields keep — so the left edges of the name box, the notice bar and the assist
    /// band line up down the window.
    #[test]
    fn an_inset_band_keeps_the_strips_own_margin() {
        let mut g = geom();
        g.strip_h = crate::sheet::draw::STRIP_H;
        g.banner_h = crate::sheet::draw::BANNER_H;
        let card = g.card_in(g.banner_rect());
        assert_eq!(card.x, g.name_box_rect().x, "the left edges line up");
        assert_eq!(card.x + card.w, g.width - card.x, "and it is symmetrical");
        assert!(card.y > g.banner_rect().y);
        assert!(card.y + card.h < g.banner_rect().y + g.banner_h);
    }

    /// Two read-outs on one strip, side by side and not overlapping — the whole of decision 4's
    /// rule for it, as arithmetic.
    #[test]
    fn the_formula_bar_takes_the_rest_of_the_strip() {
        let mut g = geom();
        g.strip_h = crate::sheet::draw::STRIP_H;
        let name = g.name_box_rect();
        let formula = g.formula_rect();
        assert!(formula.x > name.x + name.w, "they overlap");
        assert!(formula.x + formula.w <= g.width);
        assert_eq!(formula.y, name.y, "one strip, one baseline");
        assert_eq!(formula.h, name.h);
        // A window narrower than the name box leaves no formula bar rather than a negative one.
        g.width = 10.0;
        assert_eq!(g.formula_rect().w, 0.0);
    }

    /// The banner takes its height out of the body and pushes the headers down with it, and a
    /// document with no notice pays nothing at all.
    #[test]
    fn a_banner_pushes_the_grid_down_and_costs_nothing_when_it_is_absent() {
        let mut g = geom();
        g.strip_h = 28.0;
        let without = g.body();
        assert_eq!(g.banner_rect().h, 0.0);
        g.banner_h = 24.0;
        assert_eq!(g.body().y, without.y + 24.0);
        assert_eq!(g.body().h, without.h - 24.0);
        assert_eq!(g.banner_rect().y, 28.0);
        assert_eq!(g.col_header_rect(0).y, 28.0 + 24.0);
        // And a click in it is chrome, not a cell — the same answer the strip gets.
        assert_eq!(g.hit(200.0, 40.0), Hit::Chrome);
        assert_eq!(g.hit(45.0, 28.0 + 24.0 + 4.0), Hit::ColHeader(0));
    }

    /// The editor sits on the cell, and never on the chrome around it: a control drawn over the
    /// header band would cover something the painter owns and cannot repaint under it.
    #[test]
    fn the_in_cell_editor_is_clipped_to_the_body() {
        let mut g = geom();
        g.strip_h = 28.0;
        let cell = g.editor_rect(2, 1);
        assert_eq!(
            cell,
            g.cell_rect(2, 1),
            "a cell in full view is its own rect"
        );

        // Scrolled so that the first visible row is half under the header band: the editor
        // stops at the band rather than starting above it.
        g.first_row = 4;
        let above = g.editor_rect(3, 1);
        assert_eq!(above.h, 0.0, "a cell scrolled out of sight has no editor");
        // The first visible row is whole, and the last one may be cut off by the body's foot.
        let last = g.visible_rows().last().expect("a row is visible");
        let clipped = g.editor_rect(last, 1);
        let body = g.body();
        assert!(clipped.y >= body.y);
        assert!(clipped.y + clipped.h <= body.y + body.h + 1e-9);
    }

    #[test]
    fn dpi_multiplies_every_width() {
        let lengths = vec![(0, "25.4mm".to_owned())];
        let at_96 = Sizes::from_lengths(80.0, MAX_COLS, &lengths, &[], mm_to_px(96));
        let at_192 = Sizes::from_lengths(80.0, MAX_COLS, &lengths, &[], mm_to_px(192));
        assert!((at_96.size_of(0) - 96.0).abs() < 1e-9);
        assert!((at_192.size_of(0) - 192.0).abs() < 1e-9);
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut g = geom();
        g.scroll_rows(-5);
        assert_eq!(g.first_row, 0, "there is nothing above row 1");
        g.scroll_rows(4);
        assert_eq!(g.first_row, 4);
        g.scroll_rows(i64::from(MAX_ROWS) * 2);
        assert_eq!(g.first_row, g.max_first_row());
        // The last row is reachable and the view does not scroll past it into blank space.
        assert!(g.visible_rows().contains(&(MAX_ROWS - 1)));
    }

    /// A hidden track occupies no pixels, so scrolling has to step over it — otherwise the
    /// scrollbar position changes and the screen does not.
    #[test]
    fn scrolling_steps_over_hidden_tracks() {
        let mut g = geom();
        g.cols = Sizes::new(80.0, MAX_COLS, vec![(1, 0.0), (2, 0.0)]);
        g.scroll_cols(1);
        assert_eq!(g.first_col, 3);
        g.scroll_cols(-1);
        assert_eq!(g.first_col, 0);
    }

    /// The whole of `reveal`, as arithmetic: the clamp only moves the view when the active
    /// cell is outside it, and moves it the least it can either way.
    #[test]
    fn revealing_a_cell_moves_the_view_only_when_it_has_to() {
        let g = geom();
        let show = |first: u32, row: u32| {
            let need = g.rows.start_showing(row, g.body().h);
            first.clamp(need, row.max(need))
        };
        assert_eq!(show(0, 3), 0, "already in view");
        assert_eq!(show(10, 3), 3, "above the view: scroll up to it");
        // 558px of body: row 1 is 60 tall and the rest 20, so from row 0 the last full row is
        // 25. Anything past it scrolls down by exactly what it takes.
        assert!(show(0, 40) > 0, "below the view: scroll down to it");
        assert!(show(0, 40) <= 40);
    }

    #[test]
    fn a_page_is_a_bodys_worth_of_rows() {
        let g = geom();
        // 600 tall, less a 20px header and a 22px status bar: 558px of body. Row 1 is 60 tall
        // and the rest are 20, so that is row 0, row 1, and 24 more.
        assert_eq!(g.page_rows(), 25);
        assert_eq!(g.visible_rows(), 0..26);
    }

    #[test]
    fn a_window_too_small_for_one_row_still_scrolls() {
        let mut g = geom();
        g.height = g.header_h + g.status_h;
        assert_eq!(g.page_rows(), 1);
        g.scroll_rows(g.page_rows());
        assert_eq!(g.first_row, 1);
    }

    #[test]
    fn edges_are_shared_so_adjacent_cells_leave_no_seam() {
        let g = geom();
        let a = g.cell_rect(0, 0).edges();
        let b = g.cell_rect(0, 1).edges();
        assert_eq!(a.2, b.0, "A's right edge is B's left edge");
    }

    /// The format strip is the top band, and every band under it moves down by exactly its
    /// height — the name box, the formula bar, the notice bar, the assist band and the headers.
    #[test]
    fn the_format_strip_is_the_top_band_and_pushes_the_rest_down() {
        let mut g = geom();
        g.strip_h = crate::sheet::draw::STRIP_H;
        g.banner_h = 30.0;
        let before = (
            g.name_box_rect(),
            g.formula_rect(),
            g.banner_rect(),
            g.hint_rect(),
            g.body(),
        );
        g.format_h = 44.0;
        assert_eq!(g.format_rect().y, 0.0);
        assert_eq!(g.strip_rect().y, 44.0);
        assert_eq!(g.name_box_rect().y, before.0.y + 44.0);
        assert_eq!(g.formula_rect().y, before.1.y + 44.0);
        assert_eq!(g.banner_rect().y, before.2.y + 44.0);
        assert_eq!(g.hint_rect().y, before.3.y + 44.0);
        assert_eq!(g.body().y, before.4.y + 44.0);
        assert_eq!(g.body().h, before.4.h - 44.0);
        // A click on the strip is chrome, never a cell or the select-all corner.
        assert_eq!(g.hit(4.0, 10.0), Hit::Chrome);
    }

    #[test]
    fn the_command_bar_fits_an_800_wide_window_and_its_buttons_are_found() {
        use grind_sheet::nav::Selection;
        let mut g = geom();
        g.format_h = 44.0;
        g.strip_h = 44.0;
        let app = grind_sheet::App::new();
        let seen = grind_sheet::inspect::cells(&app, 0, Selection::at(grind_sheet::Pos::new(0, 0)));
        let buttons = crate::sheet::bar::buttons(&seen);
        let laid = g.bar(&crate::commandbar::slots(&buttons, false));
        let strip = g.format_rect();
        for (index, place) in laid.placed.iter().enumerate() {
            let p = place.expect("all of the fixed part fits");
            assert!(p.rect.y >= strip.y && p.rect.y + p.rect.h <= strip.y + strip.h);
            assert!(p.rect.x + p.rect.w <= g.width);
            let (x, y) = (p.rect.x + p.rect.w / 2.0, p.rect.y + p.rect.h / 2.0);
            assert_eq!(laid.hit(x, y), Some(index));
        }
        let more = laid.more.expect("the formatting left out is behind …");
        assert!(more.x + more.w <= g.width);
        // Not the name box's strip: that band belongs to the two read-outs.
        let name = g.name_box_rect();
        assert_eq!(laid.hit(name.x + 1.0, name.y + 1.0), None);
        assert!(!laid.on_more(name.x + 1.0, name.y + 1.0));
    }

    #[test]
    fn the_details_pane_takes_its_width_from_the_cells_and_is_not_a_cell() {
        let mut g = geom();
        let wide = g.body().w;
        g.pane_w = 200.0;
        let pane = g.pane_rect();
        assert_eq!(g.body().w, wide - 200.0);
        assert_eq!(pane.x + pane.w, g.width);
        assert_eq!(pane.y, g.header_top());
        let inside = (pane.x + 10.0, pane.y + 5.0);
        assert_eq!(
            g.hit(inside.0, inside.1),
            Hit::Chrome,
            "not a column header"
        );
        assert_eq!(g.hit(inside.0, pane.y + 100.0), Hit::Chrome, "not a cell");
        assert_eq!(g.edge_at(inside.0, inside.1), None);
        // Its toggle sits at the command bar's far end, past `…`.
        let toggle = g.details_toggle_rect();
        let laid = g.bar(&[]);
        assert!(laid.more.unwrap().x + laid.more.unwrap().w <= toggle.x);
        assert!(toggle.x + toggle.w <= g.width);
    }

    /// The close button sits inside the card, flush with its right end, and is square.
    #[test]
    fn the_close_button_is_the_cards_right_end() {
        let card = Rect {
            x: 8.0,
            y: 4.0,
            w: 400.0,
            h: 24.0,
        };
        let close = dismiss_in(card);
        assert_eq!(close.x + close.w, card.x + card.w);
        assert_eq!((close.y, close.w, close.h), (card.y, 24.0, 24.0));
        let action = banner_action_in(card, 96);
        assert!(action.x + action.w < close.x);
        assert!(action.w > 0.0 && action.h > 0.0);
    }
}
