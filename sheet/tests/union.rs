// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The reference list `~` (`doc/ods-format.md` §4.7), against LibreOffice's measured values.

use grind_sheet::model::Pos;
use grind_sheet::{App, CellValue, RecalcMode};

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

/// `S` with 1, 2, 3, "x" in `A1:A4`, 10 to 60 in `B1:B6` and 5, 6, 7 in `C1:C3`; `T` with 100
/// and 200 in `A1:A2`; `Jan`, `Feb` and `Mar` with 1, 10 and 100 in `A1`.
fn sample() -> App {
    let app = App::new();
    app.rename_sheet(0, "S").unwrap();
    for name in ["T", "Jan", "Feb", "Mar"] {
        app.add_sheet(name).unwrap();
    }
    for (row, n) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        app.set_cell(0, p(row as u32, 0), n).unwrap();
        app.set_cell(0, p(row as u32, 2), n + 4.0).unwrap();
    }
    app.set_cell(0, p(3, 0), "x").unwrap();
    for row in 0..6 {
        app.set_cell(0, p(row, 1), f64::from(row + 1) * 10.0)
            .unwrap();
    }
    app.set_cell(1, p(0, 0), 100.0).unwrap();
    app.set_cell(1, p(1, 0), 200.0).unwrap();
    for (sheet, n) in [(2, 1.0), (3, 10.0), (4, 100.0)] {
        app.set_cell(sheet, p(0, 0), n).unwrap();
    }
    app
}

fn eval(app: &App, formula: &str) -> CellValue {
    app.enter(0, p(0, 7), formula, RecalcMode::Document)
        .unwrap();
    app.get_viewport(0, 0..1, 7..8)
        .unwrap()
        .get(0, 7)
        .cloned()
        .unwrap_or_default()
}

#[test]
fn a_sequence_reads_every_reference_in_order_shared_cells_twice() {
    let app = sample();
    for (formula, expected) in [
        ("=SUM([.A1:.A3]~[.B1:.B2])", 36.0),
        ("=SUM([.A1:.A3]~[.A2:.A3])", 11.0),
        ("=SUM([.A1:.B2]~[.A1:.B2])", 66.0),
        ("=SUM(([.A1]~[.B1])~[.B2])", 31.0),
        ("=COUNT([.A1:.A6]~[.B1:.B6])", 9.0),
        ("=COUNTA([.A1:.A6]~[.B1])", 5.0),
        ("=COUNTBLANK([.A1:.A6]~[.B1])", 2.0),
        ("=AVERAGE([.A1:.A3]~[.B1])", 4.0),
        ("=MAX([.A1]~[.B6])", 60.0),
        ("=MIN([.A1]~[.B6])", 1.0),
        ("=PRODUCT([.A2]~[.A3]~[.B1])", 60.0),
        ("=SUMSQ([.A1]~[.B1])", 101.0),
        ("=MEDIAN([.A1:.A3]~[.B1:.B2])", 3.0),
        ("=LARGE([.A1:.A3]~[.B1:.B2];1)", 20.0),
        ("=SUBTOTAL(9;[.A1:.A3]~[.B1])", 16.0),
        ("=SUM([.A1]~[$T.A1:.A2])", 301.0),
        ("=SUM([.A1]~[$Jan.A1:$Mar.A1])", 112.0),
        ("=SUM(OFFSET([.A1];0;0)~[.B1])", 11.0),
        ("=COUNTIF([.A1:.A3]~[.B1:.B2];\">1\")", 4.0),
        ("=COUNTIF([.A1:.A3]~[.A1:.A3];1)", 2.0),
        ("=SUMIF([.A1:.A3]~[.B1:.B2];\">1\")", 35.0),
        ("=AVERAGEIF([.A1:.A3]~[.B1:.B2];\">1\")", 8.75),
    ] {
        assert_eq!(
            eval(&app, formula),
            CellValue::Number(expected),
            "{formula}"
        );
    }
    match eval(&app, "=STDEV([.A1:.A3]~[.B1:.B3])") {
        CellValue::Number(n) => assert!((n - 11.730_302_638_892_1).abs() < 1e-9),
        other => panic!("{other:?}"),
    }
}

#[test]
fn areas_and_index_pick_from_the_list() {
    let app = sample();
    for (formula, expected) in [
        ("=AREAS([.A1]~[.B1:.B2])", 2.0),
        ("=AREAS([.A1]~[.B1]~[.A1])", 3.0),
        ("=AREAS([.A1])", 1.0),
        ("=AREAS([$Jan.A1:$Mar.A1])", 1.0),
        ("=AREAS([.A1]~[$Jan.A1:$Mar.A1])", 2.0),
        ("=INDEX([.A1:.A3]~[.B1:.B2];2;1;2)", 20.0),
        ("=INDEX([.A1:.A3]~[.B1:.B2];2;1)", 2.0),
        ("=SUM(INDEX([.A1:.A3]~[.B1:.B2];0;1;2))", 30.0),
        ("=INDEX([.A1]~[$Jan.A1:$Mar.A1];1;1;1)", 1.0),
    ] {
        assert_eq!(
            eval(&app, formula),
            CellValue::Number(expected),
            "{formula}"
        );
    }
    assert_eq!(eval(&app, "=ISREF([.A1]~[.B1])"), CellValue::Bool(true));
    // A list is no scalar (§6.3.2), so ISERROR sees #VALUE!; the oracle answers FALSE.
    assert_eq!(eval(&app, "=ISERROR([.A1]~[.B1])"), CellValue::Bool(true));
    for (formula, error) in [
        ("=INDEX([.A1:.A3]~[.B1:.B2];1;1;3)", "#REF!"),
        ("=INDEX([.A1]~[$Jan.A1:$Mar.A1];1;1;2)", "#REF!"),
        ("=INDEX([.A1:.A3]~[.B1:.B2];1;1;0)", "#VALUE!"),
        ("=AREAS(1)", "#VALUE!"),
    ] {
        assert_eq!(
            eval(&app, formula),
            CellValue::Text(error.into()),
            "{formula}"
        );
    }
}

#[test]
fn the_range_and_intersection_operators_take_a_list() {
    let app = sample();
    for (formula, expected) in [
        ("=SUM(([.A1]~[.B1]):[.C3])", 84.0),
        ("=SUM([.A1]:([.B1]~[.C1]))", 16.0),
        ("=AREAS(([.A1]~[.B1]):[.C3])", 1.0),
        ("=SUM(([.A1:.A3]~[.B1:.B3])![.A2:.C2])", 22.0),
        ("=AREAS(([.A1:.A3]~[.B1:.B3])![.A2:.C2])", 2.0),
        ("=SUM(([.A1:.A3]~[.C1:.C3])![.A1:.B3])", 6.0),
        ("=AREAS(([.A1:.A3]~[.C1:.C3])![.A1:.B3])", 1.0),
        ("=SUM(([.A1:.A3]~[.B1:.B3])!([.A2:.C2]~[.A3:.C3]))", 55.0),
        ("=AREAS(([.A1:.A3]~[.B1:.B3])!([.A2:.C2]~[.A3:.C3]))", 4.0),
    ] {
        assert_eq!(
            eval(&app, formula),
            CellValue::Number(expected),
            "{formula}"
        );
    }
    assert_eq!(
        eval(&app, "=SUM(([.A1:.A3]~[.C1:.C3])![.B1:.B3])"),
        CellValue::Text("#NULL!".into())
    );
}

/// What takes one reference, or a value, refuses a list; so does `COUNTIF` given a summed range
/// or a reference across sheets in the list. `SUMPRODUCT` reads arrays, which a list is not: the
/// oracle answers 140 there.
#[test]
fn everything_else_refuses_a_list() {
    let app = sample();
    for formula in [
        "=[.A1]~[.B1]",
        "=([.A1]~[.B1])+1",
        "=SUM([.A1:.A3]~1)",
        "=ROWS([.A1:.A3]~[.B1:.B2])",
        "=COLUMNS([.A1:.A3]~[.B1:.B2])",
        "=ROW([.A2]~[.B1])",
        "=SHEET([.A2]~[.B1])",
        "=SHEETS([.A1]~[.B1])",
        "=N([.A1]~[.B1])",
        "=VLOOKUP(1;[.A1:.B3]~[.A1];2;0)",
        "=MATCH(2;[.A1:.A3]~[.B1];0)",
        "=COUNTIFS([.A1:.A3]~[.B1];\">1\")",
        "=SUMIF([.A1:.A3]~[.B1:.B2];\">1\";[.C1:.C3])",
        "=COUNTIF([.A1]~[$Jan.A1:$Mar.A1];\">1\")",
        "=SUMPRODUCT([.A1:.A3]~[.B1:.B3])",
    ] {
        assert_eq!(
            eval(&app, formula),
            CellValue::Text("#VALUE!".into()),
            "{formula}"
        );
    }
}

#[test]
fn a_list_is_written_and_read_back_and_recalculates_when_its_cells_change() {
    let app = sample();
    assert_eq!(
        eval(&app, "=SUM(([.A1]~[.B1]):[.C3])"),
        CellValue::Number(84.0)
    );
    app.set_cell(0, p(1, 1), 21.0).unwrap();
    app.recalc().unwrap();
    let got = app.get_viewport(0, 0..1, 7..8).unwrap().get(0, 7).cloned();
    assert_eq!(got, Some(CellValue::Number(85.0)));

    let bytes = app.save_bytes(grind_sheet::Form::Flat).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("=SUM(([.A1]~[.B1]):[.C3])"),
        "written as typed"
    );
}

/// A list doubled by every name would never end; one within bounds may still be in a range or meet
/// another.
#[test]
fn a_list_is_only_as_long_as_the_operator_makes_it() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 3.0).unwrap();
    app.set_name("n1", "[$Sheet1.$A$1]~[$Sheet1.$A$1]").unwrap();
    for n in 2..=10 {
        let twice = format!("n{m}~n{m}", m = n - 1);
        app.set_name(&format!("n{n}"), &twice).unwrap();
    }
    assert_eq!(eval(&app, "=SUM(n10)"), CellValue::Number(3072.0));
    assert_eq!(eval(&app, "=SUM(n10~n1)"), CellValue::Text("#NUM!".into()));
    assert_eq!(eval(&app, "=SUM(n10:n10)"), CellValue::Number(3.0));
    assert_eq!(eval(&app, "=SUM(n6!n6)"), CellValue::Text("#NUM!".into()));
}

#[test]
fn a_reference_spelled_in_text_names_its_sheet() {
    let app = App::new();
    app.add_sheet("a!b").unwrap();
    app.set_cell(1, p(2, 1), 5.0).unwrap();
    for formula in [
        r#"=INDIRECT("'a!b'!B3")"#,
        r#"=INDIRECT("'a!b'.B3")"#,
        r#"=INDIRECT("'a!b'!R3C2";FALSE())"#,
    ] {
        assert_eq!(eval(&app, formula), CellValue::Number(5.0), "{formula}");
    }
}
