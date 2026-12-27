// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The text pane painted onto a device context: the pages in view, blitted from
//! `grind_print::raster`, the marks over them that are not on paper (selection, underlines,
//! bookmarks, the caret), and the window's bands. Where any of it goes is `text::pages`'; `paint`
//! takes an `HDC` and a `Frame`, so `--render-to` is a second caller.

/// The caret's width in pixels at 100%, and how far a selection's wash moves the ground towards
/// the theme's selection colour. The wash matches the grid's, so the two panes look like one
/// application.
pub const CARET_W: f64 = 2.0;
pub const WASH: f64 = 0.30;

#[cfg(windows)]
pub use windows_impl::{Frame, Sheet, paint};

#[cfg(windows)]
mod windows_impl {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{HDC, SetBkMode, TRANSPARENT};

    use crate::gdi::{self, Font, Selected};
    use crate::sheet::draw::{Align, draw_text};
    use crate::sheet::geom::{Rect, scale};
    use crate::theme::Theme;

    use super::super::geom::Page;
    use crate::commandbar::{Button, Laid, Target};
    use crate::menu::Command;

    use super::WASH;

    /// One page in view: where it is drawn, in client pixels, and its raster — premultiplied
    /// BGRA, `size` pixels, the same scale as `rect`.
    pub struct Sheet<'a> {
        pub rect: Rect,
        pub size: (u32, u32),
        pub pixels: &'a [u8],
    }

    /// Everything one frame of the text pane needs.
    pub struct Frame<'a> {
        pub page: &'a Page,
        pub theme: Theme,
        /// The pages in view, in order.
        pub sheets: &'a [Sheet<'a>],
        /// Whether they are paper, with an edge and the backdrop round it, rather than one column
        /// on white.
        pub paper: bool,
        /// What is selected, one rectangle per line, in client pixels.
        pub selected: &'a [Rect],
        /// What the last undo or redo wrote, washed at `flash` (1 just after, fading to 0).
        pub touched: &'a [Rect],
        pub flash: f64,
        /// The caret's stroke, when it is drawn by the paint — only `render`'s windowless frame,
        /// which has no system caret.
        pub caret: Option<Rect>,
        /// The table column's edge being dragged, where letting go puts it.
        pub column: Option<Rect>,
        pub status: &'a str,
        /// The spelling language in letters at the bar's end, in `Page::status_picker` — GDI has
        /// no colour glyphs and Windows no flags (`grind_spell::Setting::chip`).
        pub status_picker: &'a str,
        pub banner: Option<&'a str>,
        /// The chrome's two sizes — never the document's. `font_px` is `theme::text::CAPTION`,
        /// for the status bar and the name overlay's marks; `body_px` is `theme::text::BODY`, for
        /// the strip's own labels and the notice bar's sentence.
        pub font_px: i32,
        pub body_px: i32,
        pub face: &'a str,
        /// What the pointer is over on the command bar, and what is held down on it.
        pub hover: Option<Target>,
        pub pressed: Option<Target>,
        /// The command bar's buttons for what is selected (`text/bar.rs`), and where each went.
        pub buttons: &'a [Button],
        pub laid: &'a Laid,
        /// Which emphases apply to the selection, or to what the next character typed would
        /// carry — Bold, Italic, Underline, Strike, Code. Presentation state.
        pub format: [bool; 5],
        /// What the font's two pickers show, already resolved to what the selection or the next
        /// keystroke agrees on — `None` draws *Font*/*Size*.
        pub family: Option<&'a str>,
        pub size: Option<&'a str>,
        /// The Details pane's rows (`text/details.rs`), empty when it is closed.
        pub details: &'a [crate::details::Row],
        pub details_open: bool,
        /// Each bookmark in view, with `View ▸ Names` on: a tick where it anchors, and its
        /// name drawn from `x` past the end of its line (`doc/view-modes.md` §3.6).
        pub names: &'a [(Rect, f64, String)],
        /// Each misspelt word's lines, less the word still being typed — a squiggle under each.
        pub misspelt: &'a [Rect],
        /// Each grammar finding's lines, and whether it is a quiet one (typography and style),
        /// dotted rather than wavy.
        pub flagged: &'a [(Rect, bool)],
        /// The lines of what an IME is composing, underlined until it is committed.
        pub composed: &'a [Rect],
    }

    /// Draw one frame of the document onto `dc`, writing every pixel of the client area, so
    /// `WM_ERASEBKGND` can answer "already done" (`gdi::BackBuffer`).
    pub fn paint(dc: HDC, frame: &Frame) {
        let page = frame.page;
        let theme = frame.theme;
        gdi::fill(
            dc,
            0,
            0,
            page.width.round() as i32,
            page.height.round() as i32,
            theme.backdrop,
        );
        // SAFETY: the DC is the caller's and live for this function. Every run is drawn with
        // `ExtTextOutW`, which paints its own ground only when the run asks for a highlight.
        unsafe {
            SetBkMode(dc, TRANSPARENT);
        }

        let chrome = Font::new(frame.face, frame.font_px, false);
        // White paper in either theme (`doc/page-model.md` decision 5), on the window's backdrop
        // with a hairline round it: the raster is the page, and the page is what prints.
        if !frame.paper {
            let (left, top, right, bottom) = page.body().edges();
            gdi::fill(
                dc,
                left,
                top,
                right,
                bottom,
                crate::theme::Rgb(255, 255, 255),
            );
        }
        for sheet in frame.sheets {
            let (left, top, right, bottom) = sheet.rect.edges();
            if frame.paper {
                gdi::fill(dc, left - 1, top - 1, right + 1, bottom + 1, theme.stroke);
            }
            gdi::fill(
                dc,
                left,
                top,
                right,
                bottom,
                crate::theme::Rgb(255, 255, 255),
            );
            gdi::blit_image(dc, sheet.rect, sheet.size, sheet.pixels);
        }
        for band in frame.selected {
            gdi::wash(dc, *band, theme.selection, WASH);
        }
        for band in frame.touched {
            gdi::wash(dc, *band, theme.selection, 2.0 * WASH * frame.flash);
        }
        let below = |band: &Rect| band.y + band.h - scale(3.0, page.dpi);
        for band in frame.misspelt {
            gdi::squiggle(
                dc,
                band.x,
                band.x + band.w,
                below(band),
                scale(2.0, page.dpi),
                theme.misspelt,
            );
        }
        for (band, quiet) in frame.flagged {
            let (left, right) = (band.x, band.x + band.w);
            if *quiet {
                gdi::dotted(
                    dc,
                    left,
                    right,
                    below(band),
                    scale(1.5, page.dpi),
                    theme.accent,
                );
            } else {
                gdi::squiggle(
                    dc,
                    left,
                    right,
                    below(band),
                    scale(2.0, page.dpi),
                    theme.accent,
                );
            }
        }
        for band in frame.composed {
            let (left, _, right, _) = band.edges();
            let y = below(band).round() as i32;
            gdi::fill(dc, left, y, right, y + 1, crate::theme::Rgb(0, 0, 0));
        }
        if !frame.names.is_empty() {
            let ink = crate::theme::Rgb(0x60, 0x60, 0x60);
            let _font = Selected::font(dc, &chrome);
            for (tick, end, name) in frame.names {
                let (left, top, _, bottom) = tick.edges();
                gdi::fill(dc, left - 1, top, left + 1, bottom, ink);
                draw_text(
                    dc,
                    &format!("  \u{2039}{name}\u{203a}"),
                    end.round() as i32,
                    top,
                    (end + scale(160.0, page.dpi)).round() as i32,
                    bottom,
                    Align::Left,
                    ink,
                    0.0,
                );
            }
        }
        if let Some(edge) = frame.column {
            let (left, top, right, bottom) = edge.edges();
            gdi::fill(dc, left, top, right.max(left + 1), bottom, theme.accent);
        }
        if let Some(caret) = frame.caret {
            let (left, top, right, bottom) = caret.edges();
            gdi::fill(
                dc,
                left,
                top,
                right.max(left + 1),
                bottom,
                crate::theme::Rgb(0, 0, 0),
            );
        }

        // The bands, over the pages: a page scrolled under the status bar must not show through
        // it, and drawing them second is cheaper than clipping. The chrome is set
        // in the shell font at the shell's size — it is the *window* talking, not the document.
        if let Some(notice) = frame.banner.filter(|_| page.banner_h > 0.0) {
            // An inset card with a stripe down its leading edge, as the grid's notice bar is: two
            // panes saying things in different-looking bands would be two programs in one binary.
            let body_font = Font::new(frame.face, frame.body_px, false);
            let _font = Selected::font(dc, &body_font);
            let card = crate::sheet::geom::card_in(page.banner(), page.dpi);
            let (left, top, right, bottom) = card.edges();
            let stripe = scale(3.0, page.dpi).round().max(1.0) as i32;
            let radius = scale(crate::theme::space::RADIUS, page.dpi).round() as i32;
            gdi::round_rect(
                dc,
                RECT {
                    left,
                    top,
                    right,
                    bottom,
                },
                radius,
                theme.banner,
                theme.banner_edge.blend(theme.banner, 0.55),
            );
            gdi::fill(
                dc,
                left + 1,
                top + radius,
                left + 1 + stripe,
                bottom - radius,
                theme.banner_edge,
            );
            let close = crate::sheet::geom::dismiss_in(card).edges();
            draw_text(
                dc,
                notice,
                left + stripe,
                top,
                close.0,
                bottom,
                Align::Left,
                theme.banner_text,
                scale(crate::theme::space::GROUP, page.dpi),
            );
            gdi::cross(
                dc,
                RECT {
                    left: close.0,
                    top: close.1,
                    right: close.2,
                    bottom: close.3,
                },
                scale(crate::sheet::draw::CLOSE_GLYPH, page.dpi).round() as i32,
                theme.banner_text,
                scale(1.0, page.dpi).round() as i32,
            );
        }
        let _chrome = Selected::font(dc, &chrome);
        // Focus mode: no status bar and no command bar.
        if page.status_h <= 0.0 {
            return;
        }
        let rect = page.status();
        let (left, top, right, bottom) = rect.edges();
        // No hairline over it: the page's own surface already ends above, and the change from
        // one ground to the other is the edge. See `sheet::draw::paint`'s status bar.
        gdi::fill(dc, left, top, right, bottom, theme.backdrop);
        let (picker, _, _, _) = page.status_picker().edges();
        draw_text(
            dc,
            frame.status,
            left,
            top,
            picker,
            bottom,
            Align::Left,
            theme.text_secondary,
            scale(crate::theme::space::GROUP, page.dpi),
        );
        // In a control's ink rather than the read-out's: it is the one thing on the bar to press.
        draw_text(
            dc,
            frame.status_picker,
            picker,
            top,
            right,
            bottom,
            Align::Right,
            theme.text,
            scale(crate::theme::space::GROUP, page.dpi),
        );

        draw_strip(dc, page, theme, frame);
    }

    /// The command bar, painted as every pane's is: the letters pressed by [`Frame::format`], the
    /// pickers showing the font. Then the Details pane, when it is open.
    fn draw_strip(dc: HDC, page: &Page, theme: Theme, frame: &Frame) {
        let on = |command: Command| match command {
            Command::Bold => frame.format[0],
            Command::Italic => frame.format[1],
            Command::Underline => frame.format[2],
            Command::Strike => frame.format[3],
            _ => false,
        };
        let picker = |command: Command| match command {
            Command::PickSize => frame
                .size
                .map_or(("Size".to_owned(), false), |size| (size.to_owned(), true)),
            _ => frame.family.map_or(("Font".to_owned(), false), |family| {
                (family.to_owned(), true)
            }),
        };
        crate::commandbar::draw(
            dc,
            &crate::commandbar::Paint {
                band: page.strip(),
                dpi: page.dpi,
                theme,
                face: frame.face,
                body_px: frame.body_px,
                buttons: frame.buttons,
                laid: frame.laid,
                hover: frame.hover,
                pressed: frame.pressed,
                toggle: page.details_toggle_rect(),
                details_open: frame.details_open,
                on: &on,
                picker: &picker,
            },
        );
        if frame.details_open {
            crate::details::draw(
                dc,
                page.pane_rect(),
                page.dpi,
                theme,
                frame.face,
                frame.body_px,
                frame.details,
            );
        }
    }
}
