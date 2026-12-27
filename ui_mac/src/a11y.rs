// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The accessibility floor's words (decision 10) — portable. The page speaks `NSAccessibility`'s
//! text-area protocol: its value is the document's text, a line a block; its selected range is the
//! selection or caret in that text, in the UTF-16 units an `NSRange` counts; its insertion line is
//! the caret's block. A move on the grid announces where the cursor is and what the cell shows.
//! Each answer is computed from the core, so what VoiceOver hears cannot drift from what is drawn,
//! and a drive's `a11y` step reads it back.
//!
//! ponytail: a line of the value is a block, not a laid-out line, so "the insertion point's line"
//! is a paragraph's number. `accesskit_macos` is the upgrade, when a screen reader user asks for
//! line-by-line reading.

use grind_core::tr;
use std::ops::Range;

use grind_sheet::nav::Selection;
use grind_text::Caret;

use grind_text::caret::Editor;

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

/// What a move on the grid announces: where the cursor is, as the name box says it, and what
/// the active cell shows — "empty" rather than silence, since silence sounds like nothing
/// happened.
pub fn grid_announcement(
    app: &grind_sheet::App,
    sheet: usize,
    selection: Selection,
    overlays: grind_sheet::view::Overlays,
) -> String {
    let place = grind_sheet::place::name_box(app, sheet, selection);
    let at = selection.active;
    let Ok(view) = app.get_viewport_with(sheet, at.row..at.row + 1, at.col..at.col + 1, overlays)
    else {
        return tr!("{place}, empty", place = place);
    };
    let mut said = if let Some(text) = view.text(at.row, at.col).filter(|text| !text.is_empty()) {
        format!("{place}, {text}")
    } else {
        tr!("{place}, empty", place = place)
    };
    if let Some(comment) = view.comment(at.row, at.col) {
        said.push_str(tr!(". Comment: "));
        said.push_str(&comment.text);
    }
    for link in view.links(at.row, at.col) {
        said.push_str(tr!(". Link to "));
        said.push_str(&link.href);
    }
    if let Some(help) = grind_sheet::place::help(app, sheet, at) {
        said.push_str(". ");
        said.push_str(&help);
    }
    // With findings marked, what is wrong with the cell, since its triangle says only that.
    for finding in view.findings(at.row, at.col) {
        said.push_str(". ");
        said.push_str(&finding.message);
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_sheet::{Pos, RecalcMode};
    use grind_text::BlockKind;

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

    #[test]
    fn a_move_on_the_grid_says_where_and_what() {
        let app = grind_sheet::App::new();
        app.enter(0, Pos::new(1, 1), "42", RecalcMode::Document)
            .unwrap();
        let at = |row, col| Selection {
            anchor: Pos::new(row, col),
            active: Pos::new(row, col),
        };
        let none = grind_sheet::view::Overlays::NONE;
        assert_eq!(grid_announcement(&app, 0, at(1, 1), none), "B2, 42");
        assert_eq!(grid_announcement(&app, 0, at(0, 0), none), "A1, empty");
    }
}
