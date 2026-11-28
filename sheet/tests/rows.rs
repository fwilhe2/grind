// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Inserting and deleting rows (`doc/insert-rows.md`): what moves, what every reference does, and
//! that undo brings back exactly what was there.

use grind_sheet::model::Pos;
use grind_sheet::{App, CellValue, Form, RecalcMode};

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

/// Numbers 1..=10 in A1:A10 of Sheet1, formulas in column D, a second sheet and a name reading it.
fn sample() -> App {
    let app = App::new();
    for row in 0..10 {
        app.set_cell(0, p(row, 0), f64::from(row + 1)).unwrap();
    }
    app.enter(0, p(0, 3), "=[.A5]", RecalcMode::No).unwrap();
    app.enter(0, p(1, 3), "=SUM([.A1:.A10])", RecalcMode::No)
        .unwrap();
    app.enter(0, p(10, 3), "=SUM([.A4:.A6])", RecalcMode::No)
        .unwrap();
    let percent = grind_sheet::numfmt::preset(grind_sheet::numfmt::Kind::Percentage, 0, false, "");
    app.set_format(0, p(5, 0), p(5, 0), Some(percent)).unwrap();
    app.add_sheet("Sheet2").unwrap();
    app.enter(1, p(0, 0), "=[Sheet1.A6]", RecalcMode::No)
        .unwrap();
    app.set_name("Block", "[$Sheet1.$A$4:.$A$6]").unwrap();
    app.recalc().unwrap();
    app
}

fn formula(app: &App, sheet: usize, pos: Pos) -> Option<String> {
    app.formula(sheet, pos).unwrap()
}

fn value(app: &App, sheet: usize, pos: Pos) -> CellValue {
    let v = app
        .get_viewport(sheet, pos.row..pos.row + 1, pos.col..pos.col + 1)
        .unwrap();
    v.get(pos.row, pos.col).cloned().unwrap_or_default()
}

#[test]
fn inserting_rows_moves_what_is_below_and_every_reference_to_it() {
    let app = sample();
    app.insert_rows(0, 4, 2).unwrap();
    // The cells from row 5 down are two rows lower, their look with them.
    assert_eq!(value(&app, 0, p(3, 0)), CellValue::Number(4.0));
    assert_eq!(value(&app, 0, p(4, 0)), CellValue::Empty);
    assert_eq!(value(&app, 0, p(6, 0)), CellValue::Number(5.0));
    assert_eq!(app.value_text(0, p(7, 0)).unwrap(), "600%");
    // References follow, on this sheet, on the other one, and in a name.
    assert_eq!(formula(&app, 0, p(0, 3)).as_deref(), Some("=[.A7]"));
    assert_eq!(
        formula(&app, 0, p(1, 3)).as_deref(),
        Some("=SUM([.A1:.A12])")
    );
    assert_eq!(
        formula(&app, 0, p(12, 3)).as_deref(),
        Some("=SUM([.A4:.A8])")
    );
    assert_eq!(formula(&app, 1, p(0, 0)).as_deref(), Some("=[Sheet1.A8]"));
    assert!(
        app.names()
            .contains(&("Block".to_owned(), "[$Sheet1.$A$4:.$A$8]".to_owned()))
    );
    // And compute what they did before.
    assert_eq!(value(&app, 0, p(1, 3)), CellValue::Number(55.0));
    assert_eq!(value(&app, 1, p(0, 0)), CellValue::Number(6.0));

    assert!(app.undo());
    assert_eq!(value(&app, 0, p(4, 0)), CellValue::Number(5.0));
    assert_eq!(
        formula(&app, 0, p(10, 3)).as_deref(),
        Some("=SUM([.A4:.A6])")
    );
    assert_eq!(formula(&app, 1, p(0, 0)).as_deref(), Some("=[Sheet1.A6]"));
    assert_eq!(app.value_text(0, p(5, 0)).unwrap(), "600%");
}

#[test]
fn deleting_rows_takes_them_away_and_undo_brings_them_back() {
    let app = sample();
    app.delete_rows(0, 4, 2).unwrap();
    assert_eq!(value(&app, 0, p(4, 0)), CellValue::Number(7.0));
    assert_eq!(
        app.value_text(0, p(5, 0)).unwrap(),
        "8",
        "row 6's look went with it"
    );
    assert_eq!(formula(&app, 0, p(0, 3)).as_deref(), Some("=#REF!"));
    assert_eq!(
        formula(&app, 0, p(1, 3)).as_deref(),
        Some("=SUM([.A1:.A8])")
    );
    assert_eq!(
        formula(&app, 0, p(8, 3)).as_deref(),
        Some("=SUM([.A4:.A4])")
    );
    assert_eq!(formula(&app, 1, p(0, 0)).as_deref(), Some("=#REF!"));
    assert_eq!(value(&app, 0, p(1, 3)), CellValue::Number(44.0));

    assert!(app.undo());
    assert_eq!(value(&app, 0, p(4, 0)), CellValue::Number(5.0));
    assert_eq!(app.value_text(0, p(5, 0)).unwrap(), "600%");
    assert_eq!(formula(&app, 0, p(0, 3)).as_deref(), Some("=[.A5]"));
    assert_eq!(
        formula(&app, 0, p(10, 3)).as_deref(),
        Some("=SUM([.A4:.A6])")
    );
    assert_eq!(formula(&app, 1, p(0, 0)).as_deref(), Some("=[Sheet1.A6]"));
    assert_eq!(value(&app, 0, p(1, 3)), CellValue::Number(55.0));
}

#[test]
fn a_saved_document_reads_back_with_the_rows_moved() {
    let app = sample();
    app.insert_rows(0, 0, 1).unwrap();
    let bytes = app.save_bytes(Form::Flat).unwrap();
    let again = App::new();
    again.open_bytes("moved.fods", &bytes).unwrap();
    assert_eq!(value(&again, 0, p(1, 0)), CellValue::Number(1.0));
    assert_eq!(formula(&again, 0, p(1, 3)).as_deref(), Some("=[.A6]"));
}

/// A filter's range is a range like any other (measured: `doc/insert-rows.md` §1): it grows over
/// rows inserted in it, shrinks with rows deleted from it, and goes with the last of them.
#[test]
fn a_filter_moves_like_a_range() {
    use grind_sheet::filter::Filter;
    let app = sample();
    app.set_filter(0, Some(Filter::new("db", p(0, 0), p(9, 1))))
        .unwrap();
    let span = |app: &App| app.filter(0).unwrap().map(|f| (f.start, f.end));
    app.insert_rows(0, 4, 2).unwrap();
    assert_eq!(span(&app), Some((p(0, 0), p(11, 1))));
    app.insert_rows(0, 0, 1).unwrap();
    assert_eq!(span(&app), Some((p(1, 0), p(12, 1))));
    app.delete_rows(0, 1, 12).unwrap();
    assert_eq!(span(&app), None, "every row it covered is gone");
    assert!(app.undo());
    assert_eq!(span(&app), Some((p(1, 0), p(12, 1))));
}

/// A merge moves like a range, except that deleting its first row ends it (measured,
/// `doc/insert-rows.md` §1).
#[test]
fn a_merge_moves_grows_and_shrinks_with_its_rows() {
    let app = App::new();
    app.merge(0, p(4, 4), p(5, 5)).unwrap();
    app.merge(0, p(0, 4), p(1, 4)).unwrap();
    let merges = |app: &App| app.merges(0).unwrap();
    app.insert_rows(0, 5, 1).unwrap();
    assert_eq!(
        merges(&app),
        [(p(0, 4), p(1, 4)), (p(4, 4), p(6, 5))],
        "inside: it grows"
    );
    app.insert_rows(0, 2, 2).unwrap();
    assert_eq!(
        merges(&app),
        [(p(0, 4), p(1, 4)), (p(6, 4), p(8, 5))],
        "below the other: it moves"
    );
    app.delete_rows(0, 8, 1).unwrap();
    assert_eq!(
        merges(&app),
        [(p(0, 4), p(1, 4)), (p(6, 4), p(7, 5))],
        "its last row: it shrinks"
    );
    app.delete_rows(0, 6, 1).unwrap();
    assert_eq!(merges(&app), [(p(0, 4), p(1, 4))], "its first row: it ends");
    assert!(app.undo());
    assert_eq!(merges(&app), [(p(0, 4), p(1, 4)), (p(6, 4), p(7, 5))]);
}

/// A conditional format's ranges move like any range, and its condition like a formula written
/// at its base cell (measured, `doc/insert-rows.md` §1); so does a rule on another sheet reading
/// the edited one.
#[test]
fn a_conditional_format_moves_with_its_rows() {
    use grind_sheet::rule::Rule;
    let app = sample();
    let style = grind_sheet::style::CellStyle::default();
    app.add_rule(
        0,
        Rule::over(p(2, 0), p(7, 0), "[.A3]>[.$A$2]", style.clone()),
    )
    .unwrap();
    app.add_rule(1, Rule::over(p(0, 1), p(0, 1), "[Sheet1.A6]>0", style))
        .unwrap();
    app.insert_rows(0, 4, 2).unwrap();
    let rules = app.rules(0).unwrap();
    assert_eq!(
        rules[0].ranges,
        [(p(2, 0), p(9, 0))],
        "it grows over rows inserted inside it"
    );
    assert_eq!(
        (rules[0].base, rules[0].condition.as_str()),
        (p(2, 0), "[.A3]>[.$A$2]")
    );
    assert_eq!(app.rules(1).unwrap()[0].condition, "[Sheet1.A8]>0");

    app.insert_rows(0, 0, 1).unwrap();
    let rules = app.rules(0).unwrap();
    assert_eq!(rules[0].ranges, [(p(3, 0), p(10, 0))]);
    assert_eq!(
        (rules[0].base, rules[0].condition.as_str()),
        (p(3, 0), "[.A4]>[.$A$3]")
    );

    // Row 3 holds the cell `$A$3` names, and the rule's base moves up with the rest.
    app.delete_rows(0, 2, 1).unwrap();
    let rules = app.rules(0).unwrap();
    assert_eq!(rules[0].ranges, [(p(2, 0), p(9, 0))]);
    assert_eq!(
        (rules[0].base, rules[0].condition.as_str()),
        (p(2, 0), "[.A3]>#REF!")
    );
    app.delete_rows(0, 2, 20).unwrap();
    assert!(
        app.rules(0).unwrap().is_empty(),
        "every row it covered is gone"
    );
    assert!(app.undo());
    assert_eq!(app.rules(0).unwrap()[0].ranges, [(p(2, 0), p(9, 0))]);
}

/// What a later layer carries is refused by name rather than left behind — a checkbox on another
/// sheet linked to the edited one included, since its link would go stale.
#[test]
fn a_sheet_with_a_checkbox_or_linked_to_one_is_refused_for_now() {
    use grind_sheet::model::{Checkbox, Link};
    let app = sample();
    let linked = Checkbox {
        link: Some(Link {
            sheet: Some("Sheet1".into()),
            pos: p(5, 0),
        }),
        ..Checkbox::default()
    };
    app.set_checkbox(1, p(3, 3), Some(linked)).unwrap();
    let refused = app.insert_rows(0, 4, 1).unwrap_err();
    assert!(refused.to_string().contains("another sheet"), "{refused}");
    app.set_checkbox(1, p(3, 3), None).unwrap();

    let app = sample();
    app.set_checkbox(0, p(20, 0), Some(grind_sheet::model::Checkbox::default()))
        .unwrap();
    let refused = app.insert_rows(0, 4, 1).unwrap_err();
    assert!(refused.to_string().contains("checkbox"), "{refused}");
    assert_eq!(
        value(&app, 0, p(4, 0)),
        CellValue::Number(5.0),
        "nothing moved"
    );
}

/// **Never worse.** A row moved down is written again from the model, which has no annotation,
/// so a save that would drop one is refused, naming it; rows above the edit keep theirs.
#[test]
fn a_save_that_would_drop_what_a_moved_row_held_is_refused() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/kb/minimal-libreoffice.fods");
    let original = std::fs::read_to_string(path).unwrap();
    let a1 = original
        .find("<table:table-cell office:value-type")
        .expect("a valued cell");
    let close = a1 + original[a1..].find("</table:table-cell>").expect("closed");
    let annotated = format!(
        "{}<office:annotation><text:p>checked</text:p></office:annotation>{}",
        &original[..close],
        &original[close..]
    );
    let open = || {
        let app = App::new();
        app.open_bytes("annotated.fods", annotated.as_bytes())
            .unwrap();
        app
    };
    let app = open();
    app.insert_rows(0, 0, 1).unwrap();
    match app.save_bytes(Form::Flat) {
        Err(error) => assert!(error.to_string().contains("office:annotation"), "{error}"),
        Ok(_) => panic!("a save that drops an annotation went ahead"),
    }
    let app = open();
    app.insert_rows(0, 5, 1).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(saved.contains("<office:annotation><text:p>checked</text:p></office:annotation>"));
}

/// Columns are the same edit sideways: cells and widths move, references on every sheet follow,
/// a filter's fields keep naming the same columns, and a merge grows across.
#[test]
fn inserting_and_deleting_columns_moves_everything_sideways() {
    use grind_sheet::filter::Filter;
    let app = App::new();
    for col in 0..6 {
        app.set_cell(0, p(1, col), f64::from(col + 1)).unwrap();
    }
    app.enter(0, p(3, 0), "=SUM([.A2:.F2])", RecalcMode::No)
        .unwrap();
    app.enter(0, p(4, 0), "=[.D2]", RecalcMode::No).unwrap();
    app.set_col_width(0, 3..4, Some("3cm".into())).unwrap();
    let mut filter = Filter::new("db", p(0, 0), p(1, 5));
    filter.keep.insert(4, ["5".to_owned()].into());
    app.set_filter(0, Some(filter)).unwrap();
    app.merge(0, p(6, 1), p(6, 3)).unwrap();
    app.add_sheet("Sheet2").unwrap();
    app.enter(1, p(0, 0), "=[Sheet1.E2]", RecalcMode::No)
        .unwrap();

    app.insert_cols(0, 2, 2).unwrap();
    assert_eq!(value(&app, 0, p(1, 5)), CellValue::Number(4.0));
    assert_eq!(
        formula(&app, 0, p(3, 0)).as_deref(),
        Some("=SUM([.A2:.H2])")
    );
    assert_eq!(formula(&app, 0, p(4, 0)).as_deref(), Some("=[.F2]"));
    assert_eq!(formula(&app, 1, p(0, 0)).as_deref(), Some("=[Sheet1.G2]"));
    let filter = app.filter(0).unwrap().unwrap();
    assert_eq!((filter.start, filter.end), (p(0, 0), p(1, 7)));
    assert_eq!(
        filter.keep.keys().copied().collect::<Vec<_>>(),
        [6],
        "field E is now G"
    );
    assert_eq!(
        app.merges(0).unwrap(),
        [(p(6, 1), p(6, 5))],
        "it grows across"
    );
    assert_eq!(value(&app, 0, p(3, 0)), CellValue::Number(21.0));

    app.delete_cols(0, 6, 1).unwrap();
    assert_eq!(formula(&app, 1, p(0, 0)).as_deref(), Some("=#REF!"));
    assert!(
        app.filter(0).unwrap().unwrap().keep.is_empty(),
        "its field went with it"
    );
    assert!(app.undo());
    assert!(app.undo());
    assert_eq!(formula(&app, 0, p(4, 0)).as_deref(), Some("=[.D2]"));
    assert_eq!(value(&app, 0, p(1, 3)), CellValue::Number(4.0));
}
