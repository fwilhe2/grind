// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! One sheet on its own: what it spans, and what goes where when its rows and columns move.

use grind_sheet::model::NumberKind;
use grind_sheet::rule::Rule;
use grind_sheet::style::CellStyle;
use grind_sheet::{Document, Pos, Sheet, Span};

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

/// A sheet with a number, a date's kind, a style and a width in each of columns A to E.
fn five_columns() -> Sheet {
    let mut sheet = Sheet::new("S");
    for col in 0..5 {
        let at = p(0, col);
        sheet.set(at, f64::from(col).into());
        sheet.set_kind(at, NumberKind::Date);
        sheet.set_style(at, bold());
        sheet.set_col_width(col, Some(format!("{}cm", col + 1)));
    }
    sheet
}

fn bold() -> CellStyle {
    CellStyle {
        font_weight: Some("bold".to_owned()),
        ..CellStyle::default()
    }
}

/// Each column's number and width, `-` for a column with neither.
fn columns(sheet: &Sheet) -> String {
    let one = |col| {
        let dated = sheet.kind(p(0, col)).is_some();
        assert_eq!(dated, sheet.style(p(0, col)).is_some(), "column {col}");
        match (sheet.get(p(0, col)), sheet.col_width(col)) {
            (grind_sheet::CellValue::Number(n), Some(width)) if dated => format!("{n}:{width}"),
            (value, None) if value.is_empty() && !dated => "-".to_owned(),
            other => panic!("column {col} is half of one: {other:?}"),
        }
    };
    (0..sheet.used_cols())
        .map(one)
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn inserted_columns_push_the_rest_right() {
    let mut sheet = five_columns();
    sheet.insert_cols(2, 3);
    assert_eq!(columns(&sheet), "0:1cm 1:2cm - - - 2:3cm 3:4cm 4:5cm");
}

#[test]
fn columns_inserted_past_the_last_add_nothing() {
    let mut sheet = five_columns();
    sheet.insert_cols(5, 3);
    assert_eq!(columns(&sheet), columns(&five_columns()));
}

#[test]
fn removed_columns_take_what_they_held() {
    let mut sheet = five_columns();
    let gone = sheet.remove_cols(1, 2);
    assert_eq!(columns(&sheet), "0:1cm 3:4cm 4:5cm");
    assert_eq!(
        gone,
        [(p(0, 1), NumberKind::Date), (p(0, 2), NumberKind::Date)]
    );
}

#[test]
fn removed_rows_take_what_they_held() {
    let mut sheet = Sheet::new("S");
    for row in 0..5 {
        sheet.set(p(row, 0), f64::from(row).into());
        sheet.set_kind(p(row, 0), NumberKind::Time);
        sheet.set_row_height(row, Some(format!("{}cm", row + 1)));
    }
    let gone = sheet.remove_rows(1, 2);
    let heights: Vec<(u32, &str)> = sheet.row_heights().collect();
    assert_eq!(heights, [(0, "1cm"), (1, "4cm"), (2, "5cm")]);
    let left: Vec<Pos> = sheet.kinds().map(|(pos, _)| pos).collect();
    assert_eq!(left, [p(0, 0), p(1, 0), p(2, 0)]);
    assert_eq!(
        gone,
        [(p(1, 0), NumberKind::Time), (p(2, 0), NumberKind::Time)]
    );
}

#[test]
fn a_kind_is_put_and_taken_away() {
    let mut sheet = Sheet::new("S");
    sheet.put_kind(p(1, 1), Some(NumberKind::Date));
    assert_eq!(sheet.kind(p(1, 1)), Some(NumberKind::Date));
    sheet.put_kind(p(1, 1), None);
    assert_eq!(sheet.kind(p(1, 1)), None);
}

/// A row of no height, or of none stated, is as tall as an ordinary one: 4.52mm.
#[test]
fn a_point_below_a_rows_top_is_in_the_row_it_reaches() {
    let mut sheet = Sheet::new("S");
    sheet.set_row_height(1, Some("20mm".to_owned()));
    sheet.set_row_height(2, Some("0mm".to_owned()));
    let from_the_top = |mm| sheet.row_holding(0, mm);
    assert_eq!(from_the_top(0.0), 0);
    assert_eq!(from_the_top(4.5), 0);
    assert_eq!(from_the_top(4.52), 1);
    assert_eq!(from_the_top(24.5), 1);
    assert_eq!(from_the_top(24.6), 2);
    assert_eq!(from_the_top(29.0), 2);
    assert_eq!(from_the_top(29.1), 3);
    assert_eq!(sheet.row_holding(1, 21.0), 2);
    let last = grind_sheet::MAX_ROWS - 1;
    assert_eq!(sheet.row_holding(last - 1, 100.0), last);
}

/// What a save walks: every row that holds something, a merge's covered rows and a rule's blanks
/// among them, and a rule only as far as the rest of the sheet reaches.
#[test]
fn the_rows_that_carry_something() {
    let mut sheet = Sheet::new("S");
    sheet.set(p(1, 0), 1.0.into());
    sheet.set(p(20, 2), 1.0.into());
    sheet.set_merge(p(5, 1), Some(Span { cols: 1, rows: 3 }));
    assert_eq!(sheet.rows_carrying(), [1..2, 5..8, 20..21]);

    let rule = |start, end| Rule::over(start, end, "TRUE()", bold());
    sheet.set_rules(vec![rule(p(10, 1), p(12, 1))]);
    assert_eq!(sheet.rows_carrying(), [1..2, 5..8, 10..13, 20..21]);
    // Past the last column in use, and past the last row.
    sheet.set_rules(vec![rule(p(10, 3), p(12, 3)), rule(p(30, 0), p(40, 0))]);
    assert_eq!(sheet.rows_carrying(), [1..2, 5..8, 20..21]);
    sheet.set_rules(vec![rule(p(15, 0), p(1_000_000, 0))]);
    assert_eq!(sheet.rows_carrying(), [1..2, 5..8, 15..21]);
}

#[test]
fn sheets_that_merge_other_cells_are_not_equal() {
    let merged = |rows| {
        let mut sheet = Sheet::new("S");
        sheet.set_merge(p(0, 0), Some(Span { cols: 1, rows }));
        sheet
    };
    assert_eq!(merged(2), merged(2));
    assert_ne!(merged(2), merged(3));
}

/// What another program searches a document by.
#[test]
fn a_documents_text_is_its_cells_row_by_row() {
    let mut document = Document::default();
    let first = &mut document.sheets[0];
    first.set(p(0, 0), "name".into());
    first.set(p(0, 2), "age".into());
    first.set(p(3, 1), 42.0.into());
    let mut second = Sheet::new("Notes");
    second.set(p(0, 0), "done".into());
    document.sheets.push(second);
    assert_eq!(document.text(), "Sheet1\nname\tage\n42\nNotes\ndone");
}
