// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind sheet fit`'s measuring: the one thing about fitting a column the core leaves to its
//! caller, since the core has no font (`grind_sheet::fit`).
//!
//! Text is shaped in the bundled Liberation faces (`grind_print::Typesetter`), the metric twins
//! of Arial and Times, so a width the CLI fits is the width LibreOffice would draw that text at.

use std::ops::Range;

use grind_core::layout::Metrics;
use grind_core::style::TextStyle;
use grind_sheet::{App, look};

/// The room a fitted column keeps beyond its widest text, in points: the macOS grid's padding
/// either side of a cell's text and its slack, so the last glyph never touches the next line.
const PAD_PT: f64 = 2.0 * 4.0 + 4.0;

/// The room a row keeps above and below its text, in points.
const ROW_PAD_PT: f64 = 4.0;

/// How much wider than measured a fitted column is made. The measuring face is LibreOffice's;
/// a window drawing the same number in its own, wider one still has room for it.
const ROOM: f64 = 1.25;

/// The width of a column that has none: LibreOffice's 2.258cm, in points.
const DEFAULT_COL_PT: f64 = 64.0;

/// What a cell's text is measured in: its own size, weight and slant, and Calc's default face
/// and size where the style names none.
fn style_of(style: Option<&grind_sheet::style::CellStyle>) -> TextStyle {
    let mut text = look::text_style(style);
    text.font_family
        .get_or_insert_with(|| "Liberation Sans".into());
    text.font_size
        .get_or_insert_with(|| format!("{}pt", look::DEFAULT_FONT_PT));
    text
}

/// The CLI's `Metrics`, in points.
pub fn measure() -> impl Metrics {
    grind_print::Typesetter::new(grind_print::Fonts::bundled())
}

/// How the CLI measures: in points, with the macOS grid's padding, every width stretched by
/// [`ROOM`] and by the document's default size against 10pt, which the viewport's sizes are
/// relative to.
fn room(app: &App) -> grind_sheet::fit::Room {
    grind_sheet::fit::Room {
        stretch: ROOM * app.default_font_pt() / look::DEFAULT_FONT_PT,
        ..grind_sheet::fit::Room::new(25.4 / 72.0, PAD_PT, ROW_PAD_PT)
    }
}

/// What fitting `cols` and `rows` writes (`grind_sheet::fit::plan`).
pub fn plan(
    app: &App,
    sheet: usize,
    tracks: (Range<u32>, Range<u32>),
    metrics: &dyn Metrics,
) -> grind_sheet::fit::Plan {
    grind_sheet::fit::plan(app, sheet, tracks, metrics, &style_of, room(app))
}

/// Widen every column of a built document that was given no width and holds more than the
/// default shows — a number that would be hashes, text cut by the cell beside it
/// (`grind_sheet::fit::need`). A width the script set is the script's.
pub fn widen_unsized(app: &App) -> grind_sheet::Result<()> {
    let metrics = measure();
    let room = room(app);
    for sheet in 0..app.sheet_count() {
        let sized = app.col_widths(sheet)?;
        let widths = grind_sheet::fit::all_columns(app, sheet)
            .filter(|col| sized.iter().all(|(sized, _)| sized != col))
            .filter_map(|col| {
                let need = grind_sheet::fit::need(app, sheet, col, &metrics, &style_of, room)?;
                let wanted = need + PAD_PT;
                (wanted > DEFAULT_COL_PT).then(|| {
                    (
                        col,
                        Some(grind_sheet::style::mm_length(wanted * room.mm_per_unit)),
                    )
                })
            })
            .collect();
        app.fit(
            sheet,
            grind_sheet::fit::Plan {
                widths,
                rows: Vec::new(),
            },
        )?;
    }
    Ok(())
}
