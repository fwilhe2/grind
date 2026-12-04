// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A track's edge dragged in a header band, and one double-clicked — portable. Within [`GRAB`] of
//! a column's right edge or a row's bottom one the pointer picks the track up, and a drag sizes it
//! — and every other selected whole track with it, one undo step; a double-click fits a column to
//! its content or gives a row back to its content. Nothing is written until release: the drag is
//! drawn from [`Sizes::with`]. What is written is an ODF length (`style::mm_length`), so a width
//! round-trips as the document's own.

use std::ops::Range;

use grind_core::layout::Metrics;
use grind_sheet::nav::Selection;
use grind_sheet::tracks::Sizes;
use grind_sheet::{App, MAX_COLS, MAX_ROWS};

use super::geom::PT_PER_MM;
use super::paint::PAD_X;

/// How near an edge, in points, the pointer picks it up — either side of it.
pub const GRAB: f64 = 3.0;

/// The narrowest a drag makes a track: thinner than this is hiding, which is its own verb.
pub const MIN_TRACK: f64 = 6.0;

/// What a fitted column is given beyond its widest text, so the last glyph does not touch the
/// next column's line — the GNOME window's slack.
const FIT_SLACK: f64 = 4.0;

/// Which edge a header band runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Columns,
    Rows,
}

/// The track whose far edge is within [`GRAB`] of `at` along a band, of the first `shown`
/// ([`Sizes::edge_near`]).
pub fn edge(sizes: &Sizes, shown: u32, at: f64) -> Option<u32> {
    sizes.edge_near(at, GRAB).filter(|&track| track < shown)
}

/// A track picked up by its edge: where the pointer was and how big the track was then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub axis: Axis,
    pub track: u32,
    pub from: f64,
    pub size: f64,
}

impl Drag {
    /// How big the track is with the pointer at `at`.
    pub fn size_at(&self, at: f64) -> f64 {
        (self.size + at - self.from).max(MIN_TRACK)
    }
}

/// The tracks a drag of `track` sizes: every selected one when the selection is whole tracks
/// along this axis and `track` is among them, and otherwise `track` alone.
pub fn tracks(selection: Selection, axis: Axis, track: u32) -> Range<u32> {
    let (start, end) = selection.rect();
    let (whole, range) = match axis {
        Axis::Columns => (
            start.row == 0 && end.row == MAX_ROWS - 1,
            start.col..end.col + 1,
        ),
        Axis::Rows => (
            start.col == 0 && end.col == MAX_COLS - 1,
            start.row..end.row + 1,
        ),
    };
    if whole && range.contains(&track) {
        range
    } else {
        track..track + 1
    }
}

/// A size in points as the length a document stores.
pub fn length(points: f64) -> String {
    grind_sheet::style::mm_length(points / PT_PER_MM)
}

/// What fitting `cols` and `rows` writes (`grind_sheet::fit::plan`): a column as wide as what
/// it holds with the cell's padding either side and a little slack, a row given back its height
/// when that no longer suits its text.
pub fn fit_plan(
    app: &App,
    sheet: usize,
    tracks: (Range<u32>, Range<u32>),
    metrics: &dyn Metrics,
) -> grind_sheet::fit::Plan {
    let room = grind_sheet::fit::Room::new(
        1.0 / PT_PER_MM,
        2.0 * PAD_X + FIT_SLACK,
        2.0 * super::paint::PAD_Y,
    );
    grind_sheet::fit::plan_drawn(app, sheet, tracks, metrics, room)
}

#[cfg(test)]
mod tests {
    use super::super::paint::width;
    use super::*;
    use grind_core::layout::Fixed;
    use grind_sheet::{Pos, RecalcMode};

    fn columns() -> Sizes {
        // A 72, B 100, C hidden, D 72, …
        Sizes::new(72.0, 10, vec![(1, 100.0), (2, 0.0)])
    }

    #[test]
    fn an_edge_past_what_is_shown_is_not_picked_up() {
        assert_eq!(edge(&columns(), 10, 172.0), Some(1));
        assert_eq!(edge(&columns(), 1, 172.0), None);
    }

    #[test]
    fn a_drag_sizes_by_how_far_the_pointer_went_and_no_thinner_than_the_floor() {
        let drag = Drag {
            axis: Axis::Columns,
            track: 1,
            from: 172.0,
            size: 100.0,
        };
        assert_eq!(drag.size_at(200.0), 128.0);
        assert_eq!(drag.size_at(0.0), MIN_TRACK);
    }

    #[test]
    fn a_drag_sizes_every_selected_whole_track_it_is_among() {
        let columns = Selection {
            anchor: Pos::new(MAX_ROWS - 1, 1),
            active: Pos::new(0, 3),
        };
        assert_eq!(tracks(columns, Axis::Columns, 2), 1..4);
        assert_eq!(tracks(columns, Axis::Columns, 5), 5..6, "not among them");
        assert_eq!(tracks(columns, Axis::Rows, 2), 2..3, "not whole rows");
        let cells = Selection::default();
        assert_eq!(tracks(cells, Axis::Columns, 0), 0..1);
    }

    #[test]
    fn a_column_fits_the_labels_a_number_beside_them_would_cut() {
        let app = App::new();
        for (row, text) in ["a", "a much longer label", "mid"].iter().enumerate() {
            app.enter(0, Pos::new(row as u32, 0), text, RecalcMode::Document)
                .unwrap();
            app.enter(0, Pos::new(row as u32, 1), "1", RecalcMode::Document)
                .unwrap();
        }
        let widths = fit_plan(&app, 0, (0..6, 0..0), &Fixed).widths;
        let fitted = widths[0].1.clone().unwrap();
        let widest = width(
            &Fixed,
            "a much longer label",
            &grind_core::style::TextStyle::default(),
        );
        let mm = grind_sheet::style::length_mm(&fitted).unwrap();
        assert!((mm * PT_PER_MM - (widest + 2.0 * PAD_X + FIT_SLACK)).abs() < 0.01);
        assert_eq!(
            widths.len(),
            2,
            "the empty columns are left alone: {widths:?}"
        );
    }

    #[test]
    fn a_length_is_what_the_document_stores() {
        let length = length(25.4 * PT_PER_MM);
        let mm = grind_sheet::style::length_mm(&length).unwrap();
        assert!((mm - 25.4).abs() < 0.01, "{length}");
    }
}
