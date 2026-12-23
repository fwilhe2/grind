// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A reference across sheets (`doc/ods-format.md` §4.3), against LibreOffice's measured values.

use grind_sheet::model::Pos;
use grind_sheet::{App, CellValue, RecalcMode};

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

/// `Jan`, `Feb` and `Mar` with numbers, text and three empty cells in `A1:B2`, and `Out`.
fn sample() -> App {
    let app = App::new();
    app.rename_sheet(0, "Jan").unwrap();
    for name in ["Feb", "Mar", "Out"] {
        app.add_sheet(name).unwrap();
    }
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_cell(0, p(0, 1), "a").unwrap();
    app.set_cell(0, p(1, 0), 2.0).unwrap();
    app.set_cell(1, p(0, 0), 10.0).unwrap();
    app.set_cell(1, p(0, 1), "b").unwrap();
    app.set_cell(1, p(1, 0), "x").unwrap();
    app.set_cell(1, p(1, 1), 3.0).unwrap();
    app.set_cell(2, p(0, 0), 100.0).unwrap();
    app.set_cell(2, p(1, 1), 7.0).unwrap();
    app
}

fn eval(app: &App, formula: &str) -> CellValue {
    app.enter(3, p(0, 0), formula, RecalcMode::Document)
        .unwrap();
    app.get_viewport(3, 0..1, 0..1)
        .unwrap()
        .get(0, 0)
        .cloned()
        .unwrap_or_default()
}

fn number(app: &App, formula: &str) -> f64 {
    match eval(app, formula) {
        CellValue::Number(n) => n,
        other => panic!("{formula}: {other:?}"),
    }
}

#[test]
fn aggregates_read_every_sheet_between_the_ends() {
    let app = sample();
    for (formula, expected) in [
        ("=SUM([$Jan.A1:$Mar.A1])", 111.0),
        ("=SUM([$Jan.A1:$Mar.B2])", 123.0),
        ("=SUM([Jan.A1:Mar.A1])", 111.0),
        ("=SUM([$Mar.A1:$Jan.A1])", 111.0),
        ("=SUM([$Jan.A1:$Feb.A1])", 11.0),
        ("=COUNT([$Jan.A1:$Mar.B2])", 6.0),
        ("=COUNTA([$Jan.A1:$Mar.B2])", 9.0),
        ("=COUNTBLANK([$Jan.A1:$Mar.B2])", 3.0),
        ("=AVERAGE([$Jan.A1:$Mar.A1])", 37.0),
        ("=MAX([$Jan.A1:$Mar.B2])", 100.0),
        ("=MIN([$Jan.A1:$Mar.A1])", 1.0),
        ("=PRODUCT([$Jan.A1:$Mar.A1])", 1000.0),
        ("=SUBTOTAL(9;[$Jan.A1:$Mar.A1])", 111.0),
        ("=VAR([$Jan.A1:$Mar.A1])", 2997.0),
        ("=SHEETS([$Jan.A1:$Mar.B2])", 3.0),
    ] {
        assert_eq!(number(&app, formula), expected, "{formula}");
    }
    let stdev = number(&app, "=STDEV([$Jan.A1:$Mar.A1])");
    assert!((stdev - 54.744_862_772_684).abs() < 1e-9, "{stdev}");
}

#[test]
fn rows_and_columns_count_one_sheet_as_the_spec_says() {
    let app = sample();
    assert_eq!(number(&app, "=ROWS([$Jan.A1:$Mar.B2])"), 2.0);
    assert_eq!(number(&app, "=COLUMNS([$Jan.A1:$Mar.B2])"), 2.0);
}

#[test]
fn what_takes_one_area_refuses_a_cuboid() {
    let app = sample();
    for (formula, expected) in [
        ("=COUNTIF([$Jan.A1:$Mar.A1];\">5\")", "#VALUE!"),
        ("=SUMIF([$Jan.A1:$Mar.A1];\">5\")", "#VALUE!"),
        ("=SUMPRODUCT([$Jan.A1:$Mar.A1])", "#VALUE!"),
        ("=VLOOKUP(10;[$Jan.A1:$Mar.B2];2;0)", "#VALUE!"),
        ("=MATCH(10;[$Jan.A1:$Mar.A1];0)", "#VALUE!"),
        ("=INDEX([$Jan.A1:$Mar.B2];1;1)", "#REF!"),
        ("=[$Jan.A1:$Mar.A1]+1", "#VALUE!"),
    ] {
        assert_eq!(
            eval(&app, formula),
            CellValue::Text(expected.into()),
            "{formula}"
        );
    }
}

#[test]
fn renaming_an_end_sheet_renames_it_in_the_reference() {
    let app = sample();
    app.enter(3, p(1, 0), "=SUM([$Jan.A1:$Mar.A1])", RecalcMode::Document)
        .unwrap();
    app.rename_sheet(0, "January").unwrap();
    assert_eq!(
        app.formula(3, p(1, 0)).unwrap().as_deref(),
        Some("=SUM([$January.A1:$Mar.A1])")
    );
}

#[test]
fn inserting_rows_on_one_sheet_leaves_the_reference_alone() {
    let app = sample();
    app.enter(3, p(1, 0), "=SUM([$Jan.A1:$Mar.A1])", RecalcMode::Document)
        .unwrap();
    app.insert_rows(1, 0, 1).unwrap();
    assert_eq!(
        app.formula(3, p(1, 0)).unwrap().as_deref(),
        Some("=SUM([$Jan.A1:$Mar.A1])")
    );
    let v = app.get_viewport(3, 1..2, 0..1).unwrap();
    assert_eq!(v.get(1, 0), Some(&CellValue::Number(101.0)));
}

/// LibreOffice 26.8's answers: `Jan`, `Feb`, `Mar` and `Out` hold 1, 10, 100 and 1000 in A1, and
/// the formula sits on a fifth sheet.
#[test]
fn deleting_an_end_sheet_narrows_the_range_to_the_next_sheet_inward() {
    for (formula, gone, narrowed, sum) in [
        (
            "=SUM([$Jan.A1:$Mar.A1])",
            "Jan",
            "=SUM([$Feb.A1:$Mar.A1])",
            Some(110.0),
        ),
        (
            "=SUM([$Jan.A1:$Mar.A1])",
            "Mar",
            "=SUM([$Jan.A1:$Feb.A1])",
            Some(11.0),
        ),
        (
            "=SUM([$Jan.A1:$Mar.A1])",
            "Feb",
            "=SUM([$Jan.A1:$Mar.A1])",
            Some(101.0),
        ),
        // One sheet left: the oracle writes `[$Feb.A1:$Feb.A1]`.
        (
            "=SUM([$Jan.A1:$Feb.A1])",
            "Jan",
            "=SUM([$Feb.A1:.A1])",
            Some(10.0),
        ),
        (
            "=SUM([Jan.A1:Mar.A1])",
            "Jan",
            "=SUM([Feb.A1:Mar.A1])",
            Some(110.0),
        ),
        // The oracle also puts the ends in order, `[$Feb.A1:$Mar.A1]`: the same cells.
        (
            "=SUM([$Mar.A1:$Jan.A1])",
            "Jan",
            "=SUM([$Mar.A1:$Feb.A1])",
            Some(110.0),
        ),
        (
            "=SUM([$Jan.A1:$Mar.B2])",
            "Mar",
            "=SUM([$Jan.A1:$Feb.B2])",
            Some(11.0),
        ),
        (
            "=SUM([$Feb.A1:$Out.A1])",
            "Out",
            "=SUM([$Feb.A1:$Mar.A1])",
            Some(110.0),
        ),
        // Naming the deleted sheet alone, the formula is left to say #REF!; undo mends it.
        (
            "=SUM([$Jan.A1:$Jan.A2])",
            "Jan",
            "=SUM([$Jan.A1:$Jan.A2])",
            None,
        ),
    ] {
        let app = App::new();
        app.rename_sheet(0, "Jan").unwrap();
        for name in ["Feb", "Mar", "Out", "X"] {
            app.add_sheet(name).unwrap();
        }
        for (sheet, n) in [1.0, 10.0, 100.0, 1000.0].into_iter().enumerate() {
            app.set_cell(sheet, p(0, 0), n).unwrap();
        }
        app.enter(4, p(0, 0), formula, RecalcMode::Document)
            .unwrap();
        let index = ["Jan", "Feb", "Mar", "Out"]
            .iter()
            .position(|s| *s == gone)
            .unwrap();
        app.remove_sheet(index).unwrap();
        app.recalc().unwrap();
        assert_eq!(
            app.formula(3, p(0, 0)).unwrap().as_deref(),
            Some(narrowed),
            "{formula} without {gone}"
        );
        let got = app.get_viewport(3, 0..1, 0..1).unwrap().get(0, 0).cloned();
        match sum {
            Some(sum) => assert_eq!(
                got,
                Some(CellValue::Number(sum)),
                "{formula} without {gone}"
            ),
            None => assert_eq!(got, Some(CellValue::Text("#REF!".into()))),
        }
        // Past the recalculation, one undo brings back the sheet and the formula as it was.
        assert!(app.undo());
        assert!(app.undo());
        assert_eq!(app.formula(4, p(0, 0)).unwrap().as_deref(), Some(formula));
    }
}

/// §6.4.11: a range from a block of sheets to a cell takes in both.
#[test]
fn a_range_may_start_from_a_block_of_sheets() {
    let app = App::new();
    for name in ["B", "C", "Out"] {
        app.add_sheet(name).unwrap();
    }
    for sheet in 0..3 {
        app.set_cell(sheet, p(0, 0), 1.0).unwrap();
        app.set_cell(sheet, p(1, 1), 10.0).unwrap();
    }
    assert_eq!(
        number(&app, "=SUM(([$Sheet1.$A$1:$C.$A$1]):[$B.$B$2])"),
        33.0
    );
}
