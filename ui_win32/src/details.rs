// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Details pane (`doc/native-chrome.md` §4.1), as either pane fills it: a heading naming what
//! is selected, then a label and a value a row, in sections, as a file's Properties sheet sets
//! them out. What the rows say is each pane's (`sheet/details.rs`, `text/details.rs`).

/// One line of the pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// What is selected, at the top.
    Title(String),
    /// A section's name.
    Section(&'static str),
    /// A property and its value.
    Field(&'static str, String),
}

#[cfg(windows)]
pub use paint::draw;

#[cfg(windows)]
mod paint {
    use windows::Win32::Graphics::Gdi::HDC;

    use super::Row;
    use crate::gdi::{self, Font, Selected};
    use crate::sheet::draw::{Align, draw_text};
    use crate::sheet::geom::{Rect, scale};
    use crate::theme::Theme;

    /// The pane at `pane`: on the backdrop the bars sit on, a divider at its leading edge, the
    /// selection's name, then each section's rows as a property sheet sets them out — the label
    /// in the secondary ink, the value beside it.
    pub fn draw(
        dc: HDC,
        pane: Rect,
        dpi: u32,
        theme: Theme,
        face: &str,
        body_px: i32,
        rows: &[Row],
    ) {
        if pane.w <= 0.0 || pane.h <= 0.0 {
            return;
        }
        let (left, top, right, bottom) = pane.edges();
        gdi::fill(dc, left, top, right, bottom, theme.backdrop);
        gdi::fill(dc, left, top, left + 1, bottom, theme.divider);
        let pad = scale(crate::theme::space::GROUP, dpi);
        let line = scale(24.0, dpi);
        let title_font = Font::weighted(face, scale(18.0, dpi).round() as i32, 600);
        let section_font = Font::weighted(face, body_px, 600);
        let body_font = Font::new(face, body_px, false);
        let x = pane.x + pad;
        let label_w = ((pane.w - pad * 2.0) * 0.45).round();
        let mut y = pane.y + pad;
        let edge = |v: f64| v.round() as i32;
        for row in rows {
            if y + line > pane.y + pane.h {
                break;
            }
            match row {
                Row::Title(text) => {
                    let _font = Selected::font(dc, &title_font);
                    let h = scale(32.0, dpi);
                    draw_text(
                        dc,
                        text,
                        edge(x),
                        edge(y),
                        right - edge(pad),
                        edge(y + h),
                        Align::Left,
                        theme.text,
                        0.0,
                    );
                    y += h + scale(8.0, dpi);
                }
                Row::Section(name) => {
                    y += scale(8.0, dpi);
                    let _font = Selected::font(dc, &section_font);
                    draw_text(
                        dc,
                        name,
                        edge(x),
                        edge(y),
                        right - edge(pad),
                        edge(y + line),
                        Align::Left,
                        theme.text,
                        0.0,
                    );
                    y += line;
                }
                Row::Field(label, value) => {
                    let _font = Selected::font(dc, &body_font);
                    draw_text(
                        dc,
                        label,
                        edge(x),
                        edge(y),
                        edge(x + label_w),
                        edge(y + line),
                        Align::Left,
                        theme.text_secondary,
                        0.0,
                    );
                    draw_text(
                        dc,
                        value,
                        edge(x + label_w),
                        edge(y),
                        right - edge(pad),
                        edge(y + line),
                        Align::Left,
                        theme.text,
                        0.0,
                    );
                    y += line;
                }
            }
        }
    }
}
