// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The accessibility floor's words (decision 10) — portable. The page speaks `NSAccessibility`'s
//! text-area protocol: its value is the document's text, a line a block; its selected range is the
//! selection or caret in that text, in the UTF-16 units an `NSRange` counts; its insertion line is
//! the caret's block. The grid is a table a screen reader explores (`explore.rs`), whose parts and
//! words are `grind_sheet::place`'s and whose places are here; a move on it is announced too.
//! Each answer is computed from the core, so what VoiceOver hears cannot drift from what is drawn,
//! and a drive's `a11y` step reads it back.
//!
//! ponytail: a line of the value is a block, not a laid-out line, so "the insertion point's line"
//! is a paragraph's number. The printed page has the laid-out lines, when a screen reader user asks
//! for line-by-line reading.

use std::ops::Range;

use grind_text::Caret;

use grind_text::caret::Editor;

use grind_sheet::place::{Part, Scene};

use crate::sheet::geom::{Grid, HEADER_H, HEADER_W, Rect};

/// The rows and the columns on screen, the frozen ones first, where `visible` is what shows of the
/// grid view, its header bands included.
pub fn in_view(grid: &Grid, visible: Rect) -> (Vec<u32>, Vec<u32>) {
    let (frozen_w, frozen_h) = grid.frozen_size();
    let (rows, cols) = grid.frozen;
    let down = grid.rows_in(visible.y + frozen_h, visible.h - HEADER_H - frozen_h);
    let across = grid.cols_in(visible.x + frozen_w, visible.w - HEADER_W - frozen_w);
    let frozen_rows = grid.rows_in(0.0, frozen_h.min(visible.h - HEADER_H));
    let frozen_cols = grid.cols_in(0.0, frozen_w.min(visible.w - HEADER_W));
    let rows = frozen_rows.chain(down.start.max(rows)..down.end);
    let cols = frozen_cols.chain(across.start.max(cols)..across.end);
    (
        rows.filter(|&row| !grid.rows.is_hidden(row)).collect(),
        cols.filter(|&col| !grid.cols.is_hidden(col)).collect(),
    )
}

/// Where a part of the grid is drawn, in the grid view; `None` when it is out of view. A row is
/// its heading and its cells.
pub fn part_rect(scene: &Scene, grid: &Grid, visible: Rect, part: Part) -> Option<Rect> {
    let whole = Rect::new(visible.x, visible.y, visible.w, visible.h);
    let cell = |row: u32, col: u32, rows: u32, cols: u32| {
        if !(scene.rows.contains(&row) && scene.cols.contains(&col)) {
            return None;
        }
        let first = grid.cell(row, col);
        let (x, y) = grid.frozen_at((first.x, first.y), (visible.x, visible.y));
        let w = (col..col + cols).map(|col| grid.cols.size_of(col)).sum();
        let h = (row..row + rows).map(|row| grid.rows.size_of(row)).sum();
        let shown = Rect::new(x + HEADER_W, y + HEADER_H, w, h).intersection(&whole);
        (!shown.is_empty()).then_some(shown)
    };
    match part {
        Part::Grid => Some(whole),
        Part::Cell(at) => {
            let (rows, cols) = scene.span(at);
            cell(at.row, at.col, rows, cols)
        }
        Part::Row(row) => {
            let first = cell(row, *scene.cols.first()?, 1, 1)?;
            Some(Rect::new(whole.x, first.y, whole.w, first.h))
        }
        Part::Column(col) => {
            let first = cell(*scene.rows.first()?, col, 1, 1)?;
            Some(Rect::new(first.x, whole.y, first.w, HEADER_H))
        }
    }
}

/// The page's `accessibilityValue`: every block's text, a newline between each.
pub fn page_value(app: &grind_text::App) -> String {
    (0..app.block_count())
        .map(|block| app.input_text(block).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Where `caret` is in [`page_value`], in UTF-16 units.
fn units_at(app: &grind_text::App, caret: Caret) -> usize {
    let mut units = 0;
    for block in 0..caret.block.min(app.block_count()) {
        units += app
            .input_text(block)
            .unwrap_or_default()
            .encode_utf16()
            .count()
            + 1;
    }
    let text = app.input_text(caret.block).unwrap_or_default();
    units
        + text
            .chars()
            .take(caret.offset)
            .map(char::len_utf16)
            .sum::<usize>()
}

/// The page's `accessibilitySelectedTextRange`: the selection, or the caret as an empty range.
pub fn page_range(app: &grind_text::App, page: &Editor) -> Range<usize> {
    let (from, to) = page.selection().unwrap_or((page.caret, page.caret));
    units_at(app, from)..units_at(app, to)
}

/// The page's `accessibilityInsertionPointLineNumber`.
pub fn page_line(page: &Editor) -> usize {
    page.caret.block
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_sheet::nav::Selection;
    use grind_text::BlockKind;

    #[test]
    fn what_is_on_screen_is_where_it_is_drawn_and_the_frozen_row_stays() {
        let app = grind_sheet::App::new();
        let at = grind_sheet::Pos::new;
        app.enter(0, at(80, 8), "x", grind_sheet::RecalcMode::Document)
            .unwrap();
        app.set_frozen(0, 1, 0).unwrap();
        app.merge(0, at(41, 1), at(42, 2)).unwrap();
        let grid = Grid::of(&app, 0);
        let scrolled = grid.rows.offset_of(40) - grid.rows.offset_of(1);
        let visible = Rect::new(0.0, scrolled, 400.0, 300.0);
        let view = in_view(&grid, visible);
        assert_eq!(view.0[..3], [0, 40, 41]);
        assert_eq!(view.1[0], 0);
        let overlays = grind_sheet::view::Overlays::NONE;
        let scene = Scene::new(&app, 0, view, Selection::default(), overlays);
        let rect = |part| part_rect(&scene, &grid, visible, part);
        let top = rect(Part::Cell(at(0, 0))).unwrap();
        assert_eq!((top.x, top.y), (HEADER_W, scrolled + HEADER_H));
        let next = rect(Part::Cell(at(40, 0))).unwrap();
        assert_eq!(next.y, top.y + top.h, "right under the frozen row");
        assert_eq!(rect(Part::Cell(at(5, 0))), None);
        let merged = rect(Part::Cell(at(41, 1))).unwrap();
        assert_eq!(merged.h, 2.0 * next.h);
        let row = rect(Part::Row(40)).unwrap();
        assert_eq!((row.x, row.y, row.w), (0.0, next.y, 400.0));
        let heading = rect(Part::Column(1)).unwrap();
        assert_eq!((heading.x, heading.y), (merged.x, scrolled));
    }

    #[test]
    fn the_page_is_its_blocks_a_line_each_and_the_range_counts_utf16() {
        let app = grind_text::App::new();
        app.set_text(0, "a😀b").unwrap();
        app.insert(1, BlockKind::Paragraph, "second").unwrap();
        assert_eq!(page_value(&app), "a😀b\nsecond");
        let mut page = Editor::default();
        page.place(
            Caret {
                block: 0,
                offset: 2,
            },
            false,
        );
        assert_eq!(page_range(&app, &page), 3..3, "past the emoji's two units");
        page.place(
            Caret {
                block: 1,
                offset: 3,
            },
            true,
        );
        assert_eq!(page_range(&app, &page), 3..8, "across the newline");
        assert_eq!(page_line(&page), 1);
    }
}
