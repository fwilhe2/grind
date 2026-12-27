// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The document as its printed pages in this window (`doc/page-model.md`): which pages are in
//! view and where, in client pixels, and every point and rectangle between those pixels and the
//! pages' points. **No Windows types**; `grind_print::place` answers where text is on a page.

use std::ops::Range;
use std::rc::Rc;

use grind_print::ops::Document;
use grind_print::strip::{ColumnGrip, Strip};
use grind_text::{App, Caret};

use crate::sheet::geom::Rect;

/// Pixels per point at `zoom` on a monitor of `dpi`: 100 % is the page at its printed size.
pub fn pixels_per_point(zoom: f64, dpi: u32) -> f64 {
    zoom * f64::from(dpi.max(1)) / 72.0
}

/// The pages as they are now and where each sits, scrolled into a body of the window.
pub struct Shown {
    pub view: grind_print::view::Shown,
    /// The window's body, where the strip is seen through.
    pub body: Rect,
    /// How far the strip is scrolled across and down, in pixels.
    pub scroll: (f64, f64),
}

impl Shown {
    /// Pages of `set` at `scale` pixels per point, in `body` scrolled by `scroll`.
    pub fn new(set: Rc<Document>, scale: f64, body: Rect, scroll: (f64, f64)) -> Self {
        Shown {
            view: grind_print::view::Shown::new(set, scale, body.w),
            body,
            scroll,
        }
    }

    pub fn set(&self) -> &Document {
        &self.view.set
    }

    pub fn strip(&self) -> &Strip {
        &self.view.strip
    }

    /// A rectangle of the strip in client pixels.
    fn client(&self, [x, y, w, h]: grind_print::view::Rect) -> Rect {
        Rect {
            x: self.body.x + x - self.scroll.0,
            y: self.body.y + y - self.scroll.1,
            w,
            h,
        }
    }

    /// The pages any part of which is in the body.
    pub fn visible(&self) -> Range<usize> {
        self.view
            .visible(self.scroll.1, self.scroll.1 + self.body.h)
    }

    /// Where page `page` is drawn, in client pixels.
    pub fn sheet(&self, page: usize) -> Option<Rect> {
        self.view.sheet(page).map(|sheet| self.client(sheet))
    }

    /// The caret a point in the window means: on the page under it, or the nearer of two.
    pub fn caret_at(&self, x: f64, y: f64) -> Option<Caret> {
        self.view.hit(
            x - self.body.x + self.scroll.0,
            y - self.body.y + self.scroll.1,
        )
    }

    /// The table column's edge at a point in the window.
    pub fn column_at(&self, app: &App, x: f64, y: f64) -> Option<ColumnGrip> {
        ColumnGrip::at(
            app,
            self.set(),
            self.strip(),
            x - self.body.x + self.scroll.0,
            y - self.body.y + self.scroll.1,
        )
    }

    /// Where a held edge is drawn, in client pixels, `width` wide.
    pub fn column_edge(&self, grip: &ColumnGrip, width: f64) -> Option<Rect> {
        let (x, top, bottom) = grip.line(self.strip())?;
        Some(self.client([x - width / 2.0, top, width, bottom - top]))
    }

    /// The line at the top of the body in a document without paper, for [`Shown::top_with`].
    pub fn top_line(&self) -> Option<(Caret, f64)> {
        if !self.set().continuous {
            return None;
        }
        grind_print::view::line_at(self.set(), self.strip(), self.scroll.1)
    }

    /// The scroll that has a line where it was when it was the [`Shown::top_line`].
    pub fn top_with(&self, held: (Caret, f64)) -> Option<f64> {
        grind_print::view::top_with(self.set(), self.strip(), held)
    }

    /// The caret's stroke in the strip's pixels: x, top and height.
    pub fn spot_in_strip(&self, at: Caret) -> Option<(f64, f64, f64)> {
        let stroke = self.view.stroke(at)?;
        Some((stroke.x, stroke.y, stroke.height))
    }

    /// The caret's stroke in client pixels, `width` wide.
    pub fn spot(&self, at: Caret, width: f64) -> Option<Rect> {
        let (x, y, h) = self.spot_in_strip(at)?;
        Some(self.client([x, y, width, h]))
    }

    /// The text between two carets as client rectangles, one per line, on the pages in view.
    pub fn bands(&self, from: Caret, to: Caret) -> Vec<Rect> {
        self.view
            .bands(from, to, self.visible())
            .into_iter()
            .map(|band| self.client(band))
            .collect()
    }

    /// The blocks with a line on the pages in view.
    pub fn blocks(&self) -> Option<Range<usize>> {
        self.view.blocks(self.visible())
    }

    /// How far across and down the strip can scroll in this body.
    pub fn limits(&self) -> (f64, f64) {
        let (width, height) = self.view.strip.size();
        (
            (width - self.body.w).max(0.0),
            (height - self.body.h).max(0.0),
        )
    }
}

/// How many characters the first `units` UTF-16 units of `text` are — an IME counts its caret in
/// units, the document in characters.
pub fn chars_in(text: &str, units: usize) -> usize {
    let mut seen = 0;
    text.chars()
        .take_while(|c| {
            seen += c.len_utf16();
            seen <= units
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_text::BlockKind;

    fn shown(scroll: (f64, f64)) -> Shown {
        let app = App::new();
        let paragraph = "All work and no play makes a dull document. ".repeat(40);
        for at in 0..8 {
            app.insert(at, BlockKind::Paragraph, &paragraph).unwrap();
        }
        let session = grind_print::session::Session::new(true);
        let body = Rect {
            x: 0.0,
            y: 50.0,
            w: 900.0,
            h: 600.0,
        };
        Shown::new(session.document(&app), 96.0 / 72.0, body, scroll)
    }

    #[test]
    fn a_click_lands_on_the_caret_drawn_there() {
        let shown = shown((0.0, 0.0));
        assert!(shown.set().pages.len() >= 2);
        let at = Caret {
            block: 0,
            offset: 40,
        };
        let spot = shown.spot(at, 2.0).unwrap();
        assert!(spot.y >= shown.body.y, "below the bands: {spot:?}");
        assert_eq!(shown.caret_at(spot.x, spot.y + spot.h / 2.0), Some(at));
    }

    /// A Markdown document wrapped at another width still has the line it had at the top.
    #[test]
    fn a_column_keeps_its_top_line_when_the_window_narrows() {
        let app = App::new();
        let text = "All work and no play makes a dull document. ".repeat(9);
        app.open_bytes("a.md", format!("{text}\n\n").repeat(20).as_bytes())
            .unwrap();
        let session = grind_print::session::Session::new(true);
        let at = |w: f64, down: f64| {
            session.set_room(Strip::room(1.0, w));
            let (x, y, h) = (0.0, 0.0, 400.0);
            Shown::new(
                session.document(&app),
                1.0,
                Rect { x, y, w, h },
                (0.0, down),
            )
        };
        let wide = at(900.0, 700.0);
        assert!(wide.set().continuous);
        let held = wide.top_line().unwrap();
        let narrow = at(300.0, 0.0).top_with(held).unwrap();
        assert!(narrow > 700.0, "the lines above wrapped too: {narrow}");
        assert_eq!(at(300.0, narrow).top_line().unwrap().0.block, held.0.block);
        assert_eq!(at(300.0, narrow).limits().0, 0.0);
    }

    /// Held where it is drawn, scrolled or not, and drawn where the pointer took it.
    #[test]
    fn a_columns_edge_is_found_and_drawn_in_the_window() {
        let app = App::new();
        app.insert_table(0, 1, 2, None).unwrap();
        let session = grind_print::session::Session::new(true);
        let body = Rect {
            x: 0.0,
            y: 50.0,
            w: 900.0,
            h: 600.0,
        };
        let shown = Shown::new(session.document(&app), 96.0 / 72.0, body, (0.0, 30.0));
        let edge = shown.set().pages[0].columns[0];
        let (x, y) = shown.strip().in_strip(0, edge.x, edge.top + 2.0).unwrap();
        let (x, y) = (x, y + 50.0 - 30.0);
        assert!(shown.column_at(&app, x, y - 20.0).is_none());
        let mut grip = shown.column_at(&app, x, y).unwrap();
        grip.follow(shown.strip(), 40.0);
        let drawn = shown.column_edge(&grip, 2.0).unwrap();
        assert!((drawn.x - (x + 39.0)).abs() < 0.01, "{drawn:?}");
        assert_eq!(drawn.y, shown.sheet(0).unwrap().y);
    }

    #[test]
    fn scrolling_moves_everything_by_as_much() {
        let still = shown((0.0, 0.0));
        let moved = shown((0.0, 300.0));
        let at = Caret {
            block: 0,
            offset: 10,
        };
        let (a, b) = (still.spot(at, 2.0).unwrap(), moved.spot(at, 2.0).unwrap());
        assert!((a.y - b.y - 300.0).abs() < 1e-9);
        assert_eq!(a.x, b.x);
        assert_eq!(moved.caret_at(b.x, b.y + b.h / 2.0), Some(at));
        assert_eq!(still.sheet(0).unwrap().y - moved.sheet(0).unwrap().y, 300.0);
    }

    #[test]
    fn the_pages_in_view_and_their_blocks_follow_the_scroll() {
        let top = shown((0.0, 0.0));
        assert_eq!(top.visible().start, 0);
        let (_, down) = top.limits();
        let bottom = shown((0.0, down));
        assert_eq!(bottom.visible().end, bottom.set().pages.len());
        assert!(bottom.visible().start > 0);
        assert!(bottom.blocks().unwrap().end >= 8);
    }

    #[test]
    fn a_selection_is_a_band_per_line_in_view() {
        let shown = shown((0.0, 0.0));
        let at = |offset| Caret { block: 0, offset };
        let bands = shown.bands(at(0), at(300));
        assert!(bands.len() >= 2, "{bands:?}");
        assert!(bands.iter().all(|band| band.w > 0.0 && band.h > 0.0));
        assert!(bands[1].y > bands[0].y);
    }

    /// The IME counts its caret in UTF-16 units, a character outside the BMP as two.
    #[test]
    fn a_composition_counts_its_caret_in_characters() {
        assert_eq!(chars_in("a\u{1f600}b", 3), 2);
        assert_eq!(chars_in("ab", 9), 2, "never past the end");
    }
}
