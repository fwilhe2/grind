// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a shell's table verbs do beside `App`. Insert Table's half that is not a dialog: below the caret's
//! block (below the whole table when the caret is in one, or it would be cut in two), and never
//! last — a document ending with a table has nowhere to type after it, and LibreOffice appends a
//! paragraph to one (`doc/odt-format.md` §5b).

use crate::{App, BlockKind, Result};
use grind_core::tr;

/// `3x4`, `3 4`, `3×4` or `3, 4` — rows, then columns, each at least one and not absurd.
#[must_use]
pub fn parse_size(answer: &str) -> Option<(u32, u32)> {
    let mut numbers = answer
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<u32>().ok());
    let (rows, columns) = (numbers.next()??, numbers.next()??);
    (numbers.next().is_none() && (1..=64).contains(&rows) && (1..=16).contains(&columns))
        .then_some((rows, columns))
}

/// Insert a `rows` × `columns` table below the block at `block`, returning its first cell's index.
/// When it would end the document an empty paragraph follows, as a second undo step.
pub fn insert_below(app: &App, block: usize, rows: u32, columns: u32) -> Result<usize> {
    let count = app.block_count();
    let at = match app.table(block) {
        Some(table) => table.blocks.end,
        None => block + 1,
    }
    .min(count);
    app.insert_table(at, rows, columns, None)?;
    if at + (rows * columns) as usize == app.block_count() {
        app.insert(app.block_count(), BlockKind::Paragraph, "")?;
    }
    Ok(at)
}

/// *Repeat Header Row*: the first row of the table at `block` repeats on every page the table
/// goes on over, or no row when some did. The sentence is what the shell says of it.
pub fn toggle_header_row(app: &App, block: usize) -> Result<&'static str> {
    let headed = app.table(block).is_some_and(|table| table.header_rows > 0);
    app.set_header_rows(block, u32::from(!headed))?;
    Ok(if headed {
        tr!("No row of this table repeats now")
    } else {
        tr!("The table's first row repeats on every page it goes on over")
    })
}

/// A table column's edge being dragged, or about to be: how far it can go, and what letting go
/// does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnDrag {
    block: usize,
    column: u32,
    width: f64,
    from: f64,
    to: f64,
}

impl ColumnDrag {
    /// Take hold of the right edge of column `column` of the table the block at `block` is in.
    /// `None` when that edge cannot move, or the document cannot be edited.
    #[must_use]
    pub fn start(app: &App, block: usize, column: u32) -> Option<Self> {
        let widths = app.column_widths(block)?;
        let (_, from, to) = crate::app::structure::column_reach(&widths, column as usize).ok()?;
        (!app.is_read_only()).then(|| ColumnDrag {
            block,
            column,
            width: widths[column as usize],
            from,
            to,
        })
    }

    /// How far the edge goes, in millimetres, when the pointer has gone `by` to the right.
    #[must_use]
    pub fn moved(&self, by: f64) -> f64 {
        (self.width + by).clamp(self.from, self.to) - self.width
    }

    /// What letting go with the pointer `by` millimetres to the right of where it took hold asks
    /// of [`App::set_column_width`]; `None` when the edge is where it was.
    #[must_use]
    pub fn width(&self, by: f64) -> Option<(usize, u32, f64)> {
        let moved = self.moved(by);
        (moved != 0.0).then_some((self.block, self.column, self.width + moved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_edge_stops_where_a_column_would_be_too_narrow() {
        let app = App::new();
        app.insert_table(0, 1, 2, None).unwrap();
        let drag = ColumnDrag::start(&app, 1, 0).unwrap();
        assert_eq!((drag.moved(10.0), drag.moved(-10.0)), (10.0, -10.0));
        assert_eq!((drag.moved(1e3), drag.moved(-1e3)), (80.0, -80.0));
        assert_eq!(drag.width(0.0), None);
        let (block, column, width) = drag.width(1e3).unwrap();
        app.set_column_width(block, column, width).unwrap();
        let widths = app.column_widths(0).unwrap();
        assert!((widths[0] - 165.0).abs() < 1e-6 && (widths[1] - 5.0).abs() < 1e-6);
        assert_eq!(ColumnDrag::start(&app, 0, 2), None);
        assert_eq!(ColumnDrag::start(&app, 2, 0), None);
    }

    fn text(app: &App) -> Vec<String> {
        app.get_viewport(0..app.block_count())
            .iter()
            .map(|b| b.text.clone())
            .collect()
    }

    #[test]
    fn a_table_goes_below_the_block_and_the_document_still_ends_in_a_paragraph() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "one").unwrap();
        let at = insert_below(&app, 0, 1, 2).unwrap();
        assert_eq!(at, 1);
        assert_eq!(app.table(1).unwrap().blocks, 1..3);
        assert_eq!(app.block_count(), 4, "a paragraph to type in after it");
        assert_eq!(text(&app)[3], "");
    }

    #[test]
    fn a_table_at_the_end_is_followed_by_a_paragraph_and_one_in_the_middle_is_not() {
        let app = App::new();
        assert_eq!(app.block_count(), 1);
        assert_eq!(insert_below(&app, 0, 2, 3).unwrap(), 1);
        assert_eq!(
            app.block_count(),
            8,
            "one paragraph, six cells, one paragraph"
        );
        assert_eq!(insert_below(&app, 7, 1, 1).unwrap(), 8);
        assert_eq!(app.block_count(), 10);
        assert_eq!(insert_below(&app, 0, 1, 1).unwrap(), 1);
        assert_eq!(
            app.block_count(),
            11,
            "nothing more after a table in the middle"
        );
    }

    #[test]
    fn from_inside_a_table_the_new_one_goes_after_it_rather_than_through_it() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "one").unwrap();
        insert_below(&app, 0, 2, 2).unwrap();
        app.insert(app.block_count(), BlockKind::Paragraph, "end")
            .unwrap();
        let first = app.table(1).unwrap();
        let at = insert_below(&app, 2, 1, 1).unwrap();
        assert_eq!(at, first.blocks.end);
        assert_eq!(app.table(1).unwrap().blocks, first.blocks, "intact");
    }

    #[test]
    fn the_first_row_is_made_a_header_and_taken_back() {
        let app = App::new();
        insert_below(&app, 0, 3, 2).unwrap();
        let rows = |app: &App| app.table(4).unwrap().header_rows;
        assert_eq!(rows(&app), 0);
        assert!(toggle_header_row(&app, 4).unwrap().contains("first row"));
        assert_eq!(rows(&app), 1);
        app.set_header_rows(4, 2).unwrap();
        assert!(toggle_header_row(&app, 4).unwrap().contains("No row"));
        assert_eq!(rows(&app), 0);
        assert!(toggle_header_row(&app, 0).is_err(), "not in a table");
    }

    #[test]
    fn a_table_size_is_two_numbers_however_they_are_separated() {
        for answer in ["3x4", "3 4", "3×4", " 3, 4 "] {
            assert_eq!(parse_size(answer), Some((3, 4)), "{answer:?}");
        }
        for answer in ["", "3", "0x2", "2x0", "3x4x5", "x", "99x2", "2x99"] {
            assert_eq!(parse_size(answer), None, "{answer:?}");
        }
    }
}
