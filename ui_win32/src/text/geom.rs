// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The text pane's bands — notice, command bar, body, Details pane, status bar — in window pixels:
//! pure arithmetic, **no Windows types**. Where the pages sit in the body is `text::pages`'.

use crate::sheet::geom::{Rect, scale};

/// The status bar, the same height the grid's is so that the two panes' windows agree.
pub const STATUS_H: f64 = crate::sheet::draw::STATUS_H;

/// The notice bar, when there is a notice, and zero when not (`win.rs`'s `banner_h`) — the grid's
/// height, an inset card.
pub const BANNER_H: f64 = crate::sheet::draw::BANNER_H;

/// The command bar, the grid's height, so both panes' chrome measures the same.
pub const STRIP_H: f64 = crate::sheet::draw::STRIP_H;

/// The Family picker's width — wide enough for a short font name and the chevron that says it
/// opens something; [`crate::sheet::draw::Align::Left`] elides anything longer.
pub const PICKER_W: f64 = 108.0;

/// The Size picker's, which needs room for `999pt` and a chevron and nothing else.
pub const SIZE_W: f64 = 72.0;

/// The window's furniture round the page: what is left for the document, and where. The banner's
/// height is the window's to set and zero with no notice, so every rectangle below is one
/// expression either way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    pub banner_h: f64,
    pub strip_h: f64,
    pub status_h: f64,
    /// The Details pane's width at the right, zero while it is closed.
    pub pane_w: f64,
    pub dpi: u32,
    /// How far down the document the top of the body is, in pixels.
    pub scroll: f64,
}

impl Page {
    pub fn banner(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w: self.width,
            h: self.banner_h,
        }
    }

    /// The command bar, under the banner and above the body.
    pub fn strip(&self) -> Rect {
        Rect {
            x: 0.0,
            y: self.banner_h,
            w: self.width,
            h: self.strip_h,
        }
    }

    /// The part of the window the document is drawn in: left of the Details pane.
    pub fn body(&self) -> Rect {
        Rect {
            x: 0.0,
            y: self.banner_h + self.strip_h,
            w: (self.width - self.pane_w).max(0.0),
            h: (self.height - self.banner_h - self.strip_h - self.status_h).max(0.0),
        }
    }

    pub fn status(&self) -> Rect {
        Rect {
            x: 0.0,
            y: (self.height - self.status_h).max(0.0),
            w: self.width,
            h: self.status_h,
        }
    }

    /// The status bar's far end, where the spelling language is drawn in letters (`ALL`, `DE`,
    /// `Off`) and a click chooses another — wide enough for three capitals at any DPI.
    pub fn status_picker(&self) -> Rect {
        let status = self.status();
        let w = scale(56.0, self.dpi).min(status.w);
        Rect {
            x: status.x + status.w - w,
            w,
            ..status
        }
    }

    /// The Details pane, between the bar and the status bar at the window's right.
    pub fn pane_rect(&self) -> Rect {
        let top = self.banner_h + self.strip_h;
        Rect {
            x: (self.width - self.pane_w).max(0.0),
            y: top,
            w: self.pane_w.min(self.width),
            h: (self.height - top - self.status_h).max(0.0),
        }
    }

    /// The command bar laid out over `slots`, room kept at its end for the Details toggle.
    pub fn bar(&self, slots: &[crate::commandbar::Slot]) -> crate::commandbar::Laid {
        let toggle = self.details_toggle_rect();
        let trailing = self.width - toggle.x + scale(crate::theme::space::GAP, self.dpi);
        crate::commandbar::lay_out(self.strip(), self.dpi, slots, trailing, true)
    }

    /// The Details pane's toggle, at the bar's far end.
    pub fn details_toggle_rect(&self) -> Rect {
        let band = self.strip();
        let h = scale(crate::theme::space::CONTROL_H, self.dpi).min(band.h);
        Rect {
            x: (band.w - scale(crate::theme::space::GROUP, self.dpi) - h).max(0.0),
            y: band.y + ((band.h - h) / 2.0).max(0.0),
            w: h,
            h,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ordinary window on an ordinary document: 800 by 600 at 100%, no notice up.
    fn page() -> Page {
        Page {
            width: 800.0,
            height: 600.0,
            banner_h: 0.0,
            strip_h: STRIP_H,
            status_h: STATUS_H,
            pane_w: 0.0,
            dpi: 96,
            scroll: 0.0,
        }
    }

    /// The four bands are contiguous and add up to the window, banner or no banner.
    #[test]
    fn the_page_bands_tile_the_window() {
        let page = page();
        assert_eq!(page.body().y, STRIP_H);
        assert_eq!(page.strip().h + page.body().h + page.status().h, 600.0);
        let with_notice = Page {
            banner_h: BANNER_H,
            ..page
        };
        assert_eq!(with_notice.body().y, BANNER_H + STRIP_H);
        assert_eq!(
            with_notice.banner().h
                + with_notice.strip().h
                + with_notice.body().h
                + with_notice.status().h,
            600.0
        );
    }

    /// The Details pane takes its width from the body, under the bar and over the status bar.
    #[test]
    fn the_details_pane_narrows_the_body() {
        let open = Page {
            pane_w: 280.0,
            ..page()
        };
        assert_eq!(open.body().w, 520.0);
        let pane = open.pane_rect();
        assert_eq!((pane.x, pane.y, pane.w), (520.0, STRIP_H, 280.0));
        assert_eq!(pane.y + pane.h, open.status().y);
        assert_eq!(page().body().w, 800.0);
    }

    /// The bar's buttons stop short of the Details toggle, which is inside the window.
    #[test]
    fn the_bar_keeps_clear_of_the_details_toggle() {
        let page = page();
        let toggle = page.details_toggle_rect();
        let laid = page.bar(&[]);
        let more = laid.more.unwrap();
        assert!(more.x + more.w <= toggle.x);
        assert!(toggle.x + toggle.w <= page.width);
        assert!(toggle.y >= page.strip().y);
    }
}
