// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Sorting a range (`doc/sort.md`): every expectation here is §1's measurement of LibreOffice.

use grind_core::locale::Locale;
use grind_sheet::model::Pos;
use grind_sheet::{App, CellValue, RecalcMode};
use grind_sheet::{Footprint, SortKey, SortOrder};

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

fn text(s: &str) -> CellValue {
    CellValue::Text(s.to_owned())
}

fn by(col: u32, descending: bool) -> SortOrder {
    SortOrder {
        keys: vec![SortKey {
            col,
            descending,
            list: None,
        }],
        header: Some(false),
        ..SortOrder::default()
    }
}

fn value(app: &App, pos: Pos) -> CellValue {
    let v = app
        .get_viewport(0, pos.row..pos.row + 1, pos.col..pos.col + 1)
        .unwrap();
    v.get(pos.row, pos.col).cloned().unwrap_or_default()
}

/// Column `col`'s values from row 0, `·` for an empty cell.
fn column(app: &App, col: u32, rows: u32) -> Vec<String> {
    (0..rows)
        .map(|row| match value(app, p(row, col)) {
            CellValue::Empty => "·".to_owned(),
            CellValue::Number(n) => n.to_string(),
            CellValue::Text(t) => t,
            CellValue::Bool(b) => b.to_string().to_uppercase(),
        })
        .collect()
}

/// `values` down column A and their row numbers, 1-based, down column B.
fn numbered(values: &[CellValue]) -> App {
    let app = App::new();
    for (row, v) in (0..).zip(values) {
        app.set_cell(0, p(row, 0), v.clone()).unwrap();
        app.set_cell(0, p(row, 1), f64::from(row + 1)).unwrap();
    }
    app
}

fn mixed() -> (App, u32) {
    let values = [
        CellValue::Number(3.0),
        text("banana"),
        CellValue::Empty,
        text("Apple"),
        CellValue::Bool(true),
        text("apple"),
        CellValue::Number(10.0),
        text("B"),
        text("é"),
        text("e"),
        text("f"),
        text("a10"),
        text("a2"),
        text("Ä"),
        CellValue::Number(-1.0),
        CellValue::Bool(false),
        text("ä"),
    ];
    let app = numbered(&values);
    app.enter(0, p(17, 0), "=1/0", RecalcMode::No).unwrap();
    app.set_cell(0, p(17, 1), 18.0).unwrap();
    app.enter(0, p(18, 0), "=\"\"", RecalcMode::No).unwrap();
    app.set_cell(0, p(18, 1), 19.0).unwrap();
    app.recalc().unwrap();
    (app, 19)
}

#[test]
fn ascending_is_numbers_then_text_then_errors_with_empty_cells_last() {
    let (app, rows) = mixed();
    assert_eq!(
        app.sort(0, p(0, 0), p(rows - 1, 1), &by(0, false))
            .unwrap()
            .moved,
        18
    );
    assert_eq!(
        column(&app, 0, rows),
        [
            "-1", "FALSE", "TRUE", "3", "10", "", "Ä", "ä", "a10", "a2", "Apple", "apple", "B",
            "banana", "e", "é", "f", "#DIV/0!", "·"
        ]
    );
    // Equal keys keep their order: Ä (row 14) before ä (row 17), Apple (4) before apple (6).
    assert_eq!(
        column(&app, 1, rows)[6..12],
        ["14", "17", "12", "13", "4", "6"]
    );
}

#[test]
fn descending_reverses_everything_but_where_empty_cells_go() {
    let (app, rows) = mixed();
    app.sort(0, p(0, 0), p(rows - 1, 1), &by(0, true)).unwrap();
    assert_eq!(
        column(&app, 0, rows),
        [
            "#DIV/0!", "f", "é", "e", "banana", "B", "Apple", "apple", "a2", "a10", "Ä", "ä", "",
            "10", "3", "TRUE", "FALSE", "-1", "·"
        ]
    );
}

#[test]
fn with_case_on_lower_case_sorts_first() {
    let (app, rows) = mixed();
    let order = SortOrder {
        case_sensitive: true,
        ..by(0, false)
    };
    app.sort(0, p(0, 0), p(rows - 1, 1), &order).unwrap();
    assert_eq!(
        column(&app, 0, rows)[6..12],
        ["ä", "Ä", "a10", "a2", "apple", "Apple"]
    );
}

#[test]
fn text_is_collated_by_the_documents_locale() {
    let words = [
        "z", "ä", "a", "o", "ö", "å", "ch", "h", "c", "ß", "ss", "st",
    ];
    let sorted = |locale: Option<Locale>| {
        let app = numbered(&words.map(text));
        app.set_locale(locale).unwrap();
        app.sort(0, p(0, 0), p(11, 1), &by(0, false)).unwrap();
        column(&app, 0, 12)
    };
    let english = [
        "a", "å", "ä", "c", "ch", "h", "o", "ö", "ss", "ß", "st", "z",
    ];
    assert_eq!(sorted(None), english);
    assert_eq!(sorted(Some(Locale::new("en", "US"))), english);
    assert_eq!(sorted(Some(Locale::new("de", "DE"))), english);
    assert_eq!(
        sorted(Some(Locale::new("sv", "SE"))),
        [
            "a", "c", "ch", "h", "o", "ss", "ß", "st", "z", "å", "ä", "ö"
        ]
    );
    assert_eq!(
        sorted(Some(Locale::new("cs", "CZ"))),
        [
            "a", "å", "ä", "c", "h", "ch", "o", "ö", "ss", "ß", "st", "z"
        ]
    );
}

#[test]
fn a_moved_formula_moves_as_a_copy_and_nothing_outside_is_rewritten() {
    let app = App::new();
    let rows = [
        (3.0, "=[.A1]*2", "=[.$E$1]+[.A1]", "=[.A2]"),
        (1.0, "=[.A2]*2", "=[.$E$1]+[.A2]", "=[.A3]"),
        (2.0, "=[.A3]*2", "=[.$E$1]+[.A3]", "=[.A1]"),
    ];
    for (row, (n, b, c, d)) in (0..).zip(rows) {
        app.set_cell(0, p(row, 0), n).unwrap();
        app.enter(0, p(row, 1), b, RecalcMode::No).unwrap();
        app.enter(0, p(row, 2), c, RecalcMode::No).unwrap();
        app.enter(0, p(row, 3), d, RecalcMode::No).unwrap();
    }
    app.set_cell(0, p(0, 4), 100.0).unwrap();
    app.enter(0, p(0, 6), "=[.A1]", RecalcMode::No).unwrap();
    app.recalc().unwrap();

    app.sort(0, p(0, 0), p(2, 3), &by(0, false)).unwrap();
    let formula = |pos| app.formula(0, pos).unwrap();
    assert_eq!(column(&app, 0, 3), ["1", "2", "3"]);
    assert_eq!(formula(p(0, 1)).as_deref(), Some("=[.A1]*2"));
    assert_eq!(formula(p(0, 2)).as_deref(), Some("=[.$E$1]+[.A1]"));
    assert_eq!(column(&app, 1, 3), ["2", "4", "6"]);
    assert_eq!(column(&app, 2, 3), ["101", "102", "103"]);
    // Row 2's `=A3` moved up a row, row 3's `=A1` up a row and off the sheet, row 1's `=A2` down
    // two.
    assert_eq!(formula(p(0, 3)).as_deref(), Some("=[.A2]"));
    assert_eq!(value(&app, p(1, 3)), text("#REF!"));
    assert_eq!(formula(p(2, 3)).as_deref(), Some("=[.A4]"));
    // Outside the range, the same cell is read: it holds another row's value now.
    assert_eq!(formula(p(0, 6)).as_deref(), Some("=[.A1]"));
    assert_eq!(value(&app, p(0, 6)), CellValue::Number(1.0));

    assert!(app.undo());
    assert_eq!(column(&app, 0, 3), ["3", "1", "2"]);
    assert_eq!(formula(p(2, 3)).as_deref(), Some("=[.A1]"));
    assert_eq!(value(&app, p(0, 6)), CellValue::Number(3.0));
}

#[test]
fn formats_and_hidden_rows_move_with_their_cells_and_heights_stay() {
    let app = numbered(&[3.0, 1.0, 2.0].map(CellValue::Number));
    let percent = grind_sheet::numfmt::preset(grind_sheet::numfmt::Kind::Percentage, 0, false, "");
    app.set_format(0, p(0, 0), p(0, 0), Some(percent)).unwrap();
    app.set_row_hidden(0, 1..2, true).unwrap();
    app.set_row_height(0, 0..1, Some("1cm".into())).unwrap();
    app.sort(0, p(0, 0), p(2, 1), &by(0, false)).unwrap();
    assert_eq!(app.value_text(0, p(2, 0)).unwrap(), "300%");
    assert_eq!(app.value_text(0, p(0, 0)).unwrap(), "1");
    assert_eq!(app.manually_hidden_rows(0).unwrap(), [0]);
    assert_eq!(app.row_heights(0).unwrap(), [(0, "1cm".to_owned())]);
}

#[test]
fn a_second_key_decides_between_rows_the_first_calls_equal_under_a_header() {
    let app = App::new();
    for (row, (a, b)) in (0..).zip([
        (text("h1"), text("h2")),
        (text("b"), CellValue::Number(2.0)),
        (text("a"), CellValue::Number(2.0)),
        (text("b"), CellValue::Number(1.0)),
        (text("a"), CellValue::Number(1.0)),
    ]) {
        app.set_cell(0, p(row, 0), a).unwrap();
        app.set_cell(0, p(row, 1), b).unwrap();
    }
    let order = SortOrder {
        keys: vec![
            SortKey {
                col: 1,
                descending: false,
                list: None,
            },
            SortKey {
                col: 0,
                descending: true,
                list: None,
            },
        ],
        header: Some(true),
        case_sensitive: false,
    };
    app.sort(0, p(0, 0), p(4, 1), &order).unwrap();
    assert_eq!(column(&app, 0, 5), ["h1", "b", "a", "b", "a"]);
    assert_eq!(column(&app, 1, 5), ["h2", "1", "1", "2", "2"]);
}

#[test]
fn a_merge_a_checkbox_or_a_key_outside_the_range_is_refused_and_nothing_moves() {
    let app = numbered(&[3.0, 1.0, 2.0].map(CellValue::Number));
    assert!(app.sort(0, p(0, 0), p(2, 1), &by(2, false)).is_err());
    app.merge(0, p(1, 1), p(2, 1)).unwrap();
    assert!(app.sort(0, p(0, 0), p(2, 1), &by(0, false)).is_err());
    assert_eq!(column(&app, 0, 3), ["3", "1", "2"]);
    // A range beside the merge is free to sort.
    assert_eq!(
        app.sort(0, p(0, 0), p(2, 0), &by(0, false)).unwrap().moved,
        3
    );
}

#[test]
fn an_already_sorted_range_changes_nothing_and_leaves_no_undo_step() {
    let app = numbered(&[1.0, 2.0, 3.0].map(CellValue::Number));
    assert_eq!(
        app.sort(0, p(0, 0), p(2, 1), &by(0, false)).unwrap().moved,
        0
    );
    assert_eq!(app.undo_offer(), None);
    // Undo takes back the last cell set, not a sort.
    assert!(app.undo());
    assert_eq!(value(&app, p(2, 1)), CellValue::Empty);
}

/// A table with a heading row, a gap below it and a note beside it.
fn table() -> App {
    let app = App::new();
    let rows: [(CellValue, CellValue); 4] = [
        (text("Name"), text("Score")),
        (text("zebra"), CellValue::Number(2.0)),
        (text("apple"), CellValue::Number(3.0)),
        (text("mango"), CellValue::Number(1.0)),
    ];
    for (row, (a, b)) in (2..).zip(rows) {
        app.set_cell(0, p(row, 1), a).unwrap();
        app.set_cell(0, p(row, 2), b).unwrap();
    }
    app.set_cell(0, p(0, 5), text("a note far off")).unwrap();
    app
}

#[test]
fn one_cell_sorts_the_block_around_it_by_its_column_under_a_guessed_header() {
    let app = table();
    let order = SortOrder {
        keys: vec![SortKey {
            col: 2,
            descending: true,
            list: None,
        }],
        ..SortOrder::default()
    };
    let sorted = app.sort(0, p(4, 2), p(4, 2), &order).unwrap();
    assert_eq!(
        (sorted.start, sorted.end, sorted.header, sorted.moved),
        (p(2, 1), p(5, 2), true, 2)
    );
    assert_eq!(column(&app, 1, 6)[2..], ["Name", "apple", "zebra", "mango"]);
    assert_eq!(value(&app, p(0, 5)), text("a note far off"));
}

#[test]
fn with_no_keys_the_first_cells_column_is_the_key() {
    let app = table();
    let sorted = app
        .sort(0, p(2, 1), p(5, 2), &SortOrder::default())
        .unwrap();
    assert!(sorted.header);
    assert_eq!(column(&app, 1, 6)[2..], ["Name", "apple", "mango", "zebra"]);
}

#[test]
fn a_header_is_guessed_only_over_rows_that_are_not_all_text() {
    // Text over text could be a list of names: nothing is held back.
    let names = numbered(&["Pear", "apple", "fig"].map(text));
    let only_names = SortOrder::default();
    let sorted = names.sort(0, p(0, 0), p(2, 0), &only_names).unwrap();
    assert!(!sorted.header);
    assert_eq!(column(&names, 0, 3), ["apple", "fig", "Pear"]);
    // A number in the first row is never a heading.
    let numbers = numbered(&[3.0, 1.0, 2.0].map(CellValue::Number));
    assert!(
        !numbers
            .sort(0, p(0, 0), p(2, 1), &only_names)
            .unwrap()
            .header
    );
}

#[test]
fn a_windows_sort_keys_on_the_cursors_column_and_selects_what_it_sorted() {
    let app = table();
    let cursor = grind_sheet::nav::Selection::at(p(3, 2));
    let selection = grind_sheet::nav::sort(&app, 0, cursor, true).unwrap();
    assert_eq!(selection.rect(), (p(2, 1), p(5, 2)));
    assert_eq!(selection.active, p(2, 1));
    assert_eq!(column(&app, 2, 6)[3..], ["3", "2", "1"]);
}

/// As many cells as one edit may touch, away from A1; then a row more, and a column more.
#[test]
fn a_sort_stops_at_the_limit() {
    let app = App::new();
    let sorted = |rows: u32, cols: u32| app.sort(0, p(3, 3), p(2 + rows, 2 + cols), &by(3, false));
    assert!(sorted(4096, 256).is_ok());
    assert!(sorted(4097, 256).is_err());
    assert!(sorted(4096, 257).is_err());
}

/// A checkbox beside or below the range is not in it.
#[test]
fn a_checkbox_outside_the_range_does_not_stop_a_sort() {
    for at in [p(1, 5), p(9, 0)] {
        let app = numbered(&[3.0, 1.0, 2.0].map(CellValue::Number));
        app.set_checkbox(0, at, Some(grind_sheet::Checkbox::default()))
            .unwrap();
        assert_eq!(
            app.sort(0, p(0, 0), p(2, 1), &by(0, false)).unwrap().moved,
            3
        );
    }
}

/// Rows empty in the first key are in the order of the second.
#[test]
fn rows_with_an_empty_key_are_sorted_by_the_next() {
    let app = App::new();
    for (row, second) in [(0, 3.0), (1, 1.0), (2, 2.0)] {
        app.set_cell(0, p(row, 1), second).unwrap();
    }
    let mut order = by(0, false);
    order.keys.push(SortKey {
        col: 1,
        descending: false,
        list: None,
    });
    app.sort(0, p(0, 0), p(2, 1), &order).unwrap();
    assert_eq!(column(&app, 1, 3), ["1", "2", "3"]);
}

/// A row takes its formulas, looks and kinds of number along, not only what its cells show.
#[test]
fn a_row_moves_with_what_its_cells_do_not_show() {
    let app = App::new();
    let bold = grind_sheet::style::CellStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    for (row, key, formula) in [(0, 2.0, "=1+4"), (1, 1.0, "=2+3")] {
        app.set_cell(0, p(row, 0), key).unwrap();
        app.enter(0, p(row, 1), formula, RecalcMode::Document)
            .unwrap();
    }
    app.set_style(0, p(0, 1), p(0, 1), Some(bold)).unwrap();
    app.sort(0, p(0, 0), p(1, 1), &by(0, false)).unwrap();
    let formula = |row: u32| app.formula(0, p(row, 1)).unwrap().unwrap();
    assert_eq!([formula(0), formula(1)], ["=2+3", "=1+4"]);
    let styled = |row: u32| app.style_at(0, p(row, 1)).unwrap().is_some();
    assert!(!styled(0) && styled(1));

    let bytes = br#"<?xml version="1.0"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="46000"/></table:table-row><table:table-row><table:table-cell office:value-type="date" office:date-value="2020-01-01"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("k.fods", bytes).unwrap();
    app.sort(0, p(0, 0), p(1, 0), &by(0, false)).unwrap();
    let saved = String::from_utf8(app.save_bytes(grind_sheet::Form::Flat).unwrap()).unwrap();
    let date = saved.find("office:value-type=\"date\"").unwrap();
    assert!(date < saved.find("office:value-type=\"float\"").unwrap());
    assert!(saved.contains("office:date-value=\"2020-01-01"));
}

/// `values` as [`numbered`] has them, and `list` down column C with the cells it fills.
fn rated(values: &[CellValue], list: &[CellValue]) -> (App, Footprint) {
    let app = numbered(values);
    for (row, text) in (0..).zip(list) {
        app.set_cell(0, p(row, 2), text.clone()).unwrap();
    }
    let list = Footprint {
        sheet: 0,
        start: p(0, 2),
        end: p(list.len() as u32 - 1, 2),
    };
    (app, list)
}

fn listed(list: Footprint, descending: bool) -> SortOrder {
    SortOrder {
        keys: vec![SortKey {
            col: 0,
            descending,
            list: Some(list),
        }],
        header: Some(false),
        ..SortOrder::default()
    }
}

/// `doc/sort.md` §3: text that is not in the list comes after what is in both directions, and
/// numbers, errors and empty cells keep their place among the kinds.
#[test]
fn a_list_orders_text_and_what_is_not_in_it_comes_after() {
    let values = [
        text("zebra"),
        text("excellent"),
        CellValue::Empty,
        text("Slow"),
        CellValue::Number(7.0),
        text("good"),
        text("not rated"),
        text("usable"),
    ];
    let list = ["slow", "usable", "good", "excellent"].map(text);
    let (app, cells) = rated(&values, &list);
    let before = column(&app, 0, 8);
    app.sort(0, p(0, 0), p(7, 1), &listed(cells, false))
        .unwrap();
    assert_eq!(
        column(&app, 0, 8),
        [
            "7",
            "Slow",
            "usable",
            "good",
            "excellent",
            "not rated",
            "zebra",
            "·"
        ]
    );
    assert!(app.undo());
    assert_eq!(column(&app, 0, 8), before);
    app.enter(0, p(2, 0), "=1/0", RecalcMode::Document).unwrap();
    app.sort(0, p(0, 0), p(7, 1), &listed(cells, true)).unwrap();
    assert_eq!(
        column(&app, 0, 8),
        [
            "#DIV/0!",
            "excellent",
            "good",
            "usable",
            "Slow",
            "zebra",
            "not rated",
            "7"
        ]
    );
}

/// The exact spelling wins over one that differs in case, which counts for nothing when case does.
#[test]
fn a_list_is_read_by_the_exact_spelling_first() {
    let values = ["b", "B", "a", "A"].map(text);
    let list = ["A", "b", "a", "B"].map(text);
    let (app, cells) = rated(&values, &list);
    app.sort(0, p(0, 0), p(3, 1), &listed(cells, false))
        .unwrap();
    assert_eq!(column(&app, 0, 4), ["A", "b", "a", "B"]);

    let values = ["B", "a", "b"].map(text);
    let (app, cells) = rated(&values, &["b", "a"].map(text));
    app.sort(0, p(0, 0), p(2, 1), &listed(cells, false))
        .unwrap();
    assert_eq!(column(&app, 0, 3), ["B", "b", "a"]);
    let order = SortOrder {
        case_sensitive: true,
        ..listed(cells, false)
    };
    app.sort(0, p(0, 0), p(2, 1), &order).unwrap();
    assert_eq!(column(&app, 0, 3), ["b", "a", "B"]);
}

/// Each key has a list of its own, and a list may lie among the rows it puts in order.
#[test]
fn two_keys_have_an_order_each() {
    let app = App::new();
    for (row, (size, rating, order)) in (0..).zip([
        ("large", "good", "small"),
        ("small", "good", "large"),
        ("large", "bad", "good"),
        ("small", "bad", "bad"),
    ]) {
        for (col, word) in (0..).zip([size, rating, order]) {
            app.set_cell(0, p(row, col), text(word)).unwrap();
        }
    }
    let key = |col, first, last| SortKey {
        col,
        descending: false,
        list: Some(Footprint {
            sheet: 0,
            start: p(first, 2),
            end: p(last, 2),
        }),
    };
    let order = SortOrder {
        keys: vec![key(0, 0, 1), key(1, 2, 3)],
        header: Some(false),
        case_sensitive: false,
    };
    app.sort(0, p(0, 0), p(3, 2), &order).unwrap();
    assert_eq!(column(&app, 0, 4), ["small", "small", "large", "large"]);
    assert_eq!(column(&app, 1, 4), ["good", "bad", "good", "bad"]);
}

#[test]
fn a_list_without_text_is_refused_and_nothing_moves() {
    let (app, cells) = rated(&["b", "a"].map(text), &[CellValue::Number(1.0)]);
    assert!(
        app.sort(0, p(0, 0), p(1, 1), &listed(cells, false))
            .is_err()
    );
    assert_eq!(column(&app, 0, 2), ["b", "a"]);
}
