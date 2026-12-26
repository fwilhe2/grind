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

/// Checkboxes in E2, E3, E4, E5, E9 and E10 linked to F3, F3, F5, nothing, F9 and F10, and one
/// on a second sheet linked to `Sheet1.F4` — the measured layout of `doc/insert-rows.md` §1.
fn checklist() -> App {
    use grind_sheet::model::{Checkbox, Link};
    let app = App::new();
    app.add_sheet("Other").unwrap();
    let linked = |sheet: Option<&str>, row: u32| Checkbox {
        link: Some(Link {
            sheet: sheet.map(str::to_owned),
            pos: p(row, 5),
        }),
        ..Checkbox::default()
    };
    for (row, link) in [
        (1, Some(2)),
        (2, Some(2)),
        (3, Some(4)),
        (4, None),
        (8, Some(8)),
        (9, Some(9)),
    ] {
        let checkbox = link.map_or_else(Checkbox::default, |link| linked(None, link));
        app.set_checkbox(0, p(row, 4), Some(checkbox)).unwrap();
    }
    app.set_checkbox(1, p(1, 1), Some(linked(Some("Sheet1"), 3)))
        .unwrap();
    app
}

/// Each checkbox as `cell → link`, every sheet.
fn checkboxes(app: &App) -> Vec<String> {
    let cell = |pos: Pos| grind_sheet::a1::format(None, pos);
    (0..2)
        .flat_map(|sheet| {
            app.checkboxes(sheet)
                .unwrap()
                .into_iter()
                .map(move |(pos, c)| {
                    let link = c.link.map_or("-".to_owned(), |l| {
                        format!(
                            "{}{}",
                            l.sheet.map_or(String::new(), |s| s + "."),
                            cell(l.pos)
                        )
                    });
                    format!("{sheet}:{} → {link}", cell(pos))
                })
        })
        .collect()
}

#[test]
fn checkboxes_move_with_their_cells_and_their_links_follow() {
    let app = checklist();
    let before = checkboxes(&app);
    app.insert_rows(0, 2, 2).unwrap();
    assert_eq!(
        checkboxes(&app),
        [
            "0:E2 → F5",
            "0:E5 → F5",
            "0:E6 → F7",
            "0:E7 → -",
            "0:E11 → F11",
            "0:E12 → F12",
            "1:B2 → Sheet1.F6",
        ]
    );
    assert!(app.undo());
    assert_eq!(checkboxes(&app), before);

    // The checkboxes drawn in rows 3 and 4 go with them; a link into them stays as written.
    app.delete_rows(0, 2, 2).unwrap();
    assert_eq!(
        checkboxes(&app),
        [
            "0:E2 → F3",
            "0:E3 → -",
            "0:E7 → F7",
            "0:E8 → F8",
            "1:B2 → Sheet1.F4",
        ]
    );
    assert!(app.undo());
    assert_eq!(checkboxes(&app), before);

    app.delete_cols(0, 1, 1).unwrap();
    assert_eq!(checkboxes(&app)[0], "0:D2 → E3");
    assert_eq!(checkboxes(&app)[6], "1:B2 → Sheet1.E4");
}

/// Categories in A2:A7, series B2:B7 and C2:C7 named by B1 and C1; a second chart over A3:A4 and
/// B3:B4; a third on another sheet over A2:A7 and B2:B7.
fn charted() -> App {
    use grind_sheet::chart::{ChartKind, Spec};
    let app = App::new();
    app.add_sheet("Other").unwrap();
    for row in 0..7 {
        for col in 0..3 {
            app.set_cell(0, p(row, col), f64::from(row * 10 + col))
                .unwrap();
        }
    }
    let spec = |categories: &str, series: &[(&str, Option<&str>)]| Spec {
        categories: Some(categories.to_owned()),
        series: series
            .iter()
            .map(|(values, label)| ((*values).to_owned(), label.map(str::to_owned)))
            .collect(),
        ..Spec::new(ChartKind::Bar)
    };
    let place = |sheet: usize, spec: &Spec| {
        app.add_chart(sheet, spec, "1cm", "1cm", "8cm", "6cm")
            .unwrap();
    };
    place(
        0,
        &spec("A2:A7", &[("B2:B7", Some("B1")), ("C2:C7", Some("C1"))]),
    );
    place(0, &spec("A3:A4", &[("B3:B4", None)]));
    place(1, &spec("Sheet1.A2:A7", &[("Sheet1.B2:B7", None)]));
    app
}

/// Each chart's ranges, every sheet, without the sheet name they all carry.
fn ranges(app: &App) -> Vec<String> {
    (0..2)
        .flat_map(|sheet| app.charts(sheet).unwrap())
        .map(|chart| {
            let mut all: Vec<String> = chart.categories.into_iter().collect();
            for series in chart.series {
                all.extend(series.label);
                all.push(series.values);
            }
            all.join(" ").replace("Sheet1.", "")
        })
        .collect()
}

#[test]
fn a_charts_ranges_follow_and_one_wholly_deleted_stays_as_written() {
    let app = charted();
    let before = ranges(&app);
    assert_eq!(before[0], "A2:A7 B1:B1 B2:B7 C1:C1 C2:C7");
    app.insert_rows(0, 2, 2).unwrap();
    assert_eq!(
        ranges(&app),
        [
            "A2:A9 B1:B1 B2:B9 C1:C1 C2:C9",
            "A5:A6 B5:B6",
            "A2:A9 B2:B9"
        ]
    );
    assert_eq!(
        app.charts(0).unwrap()[0].y,
        "1cm",
        "placed on the page, not moved"
    );
    assert!(app.undo());
    assert_eq!(ranges(&app), before);

    app.delete_rows(0, 2, 2).unwrap();
    assert_eq!(
        ranges(&app),
        [
            "A2:A5 B1:B1 B2:B5 C1:C1 C2:C5",
            "A3:A4 B3:B4",
            "A2:A5 B2:B5"
        ]
    );
    assert!(app.undo());

    app.delete_cols(0, 1, 1).unwrap();
    assert_eq!(
        ranges(&app),
        [
            "A2:A7 B1:B1 B2:B7 B1:B1 B2:B7",
            "A3:A4 B3:B4",
            "A2:A7 B2:B7"
        ]
    );
    assert!(app.undo());
    assert_eq!(ranges(&app), before);
}

/// Array formulas over C3:C6 and D3:E3, reading A1:A4 and A1:B1, recalculated.
fn arrayed() -> App {
    const ARRAYS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet><table:table table:name="Sheet1"><table:table-row><table:table-cell office:value-type="float" office:value="1"/><table:table-cell office:value-type="float" office:value="10"/></table:table-row><table:table-row><table:table-cell office:value-type="float" office:value="2"/><table:table-cell office:value-type="float" office:value="20"/></table:table-row><table:table-row><table:table-cell office:value-type="float" office:value="3"/><table:table-cell office:value-type="float" office:value="30"/><table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="4" table:formula="of:=[.A1:.A4]*2" office:value-type="float" office:value="0"/><table:table-cell table:number-matrix-columns-spanned="2" table:number-matrix-rows-spanned="1" table:formula="of:=[.A1:.B1]+1" office:value-type="float" office:value="0"/><table:table-cell office:value-type="float" office:value="0"/></table:table-row><table:table-row><table:table-cell office:value-type="float" office:value="4"/><table:table-cell office:value-type="float" office:value="40"/><table:table-cell office:value-type="float" office:value="0"/></table:table-row><table:table-row><table:table-cell table:number-columns-repeated="2"/><table:table-cell office:value-type="float" office:value="0"/></table:table-row><table:table-row><table:table-cell table:number-columns-repeated="2"/><table:table-cell office:value-type="float" office:value="0"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("arrays.fods", ARRAYS.as_bytes()).unwrap();
    app.recalc().unwrap();
    app
}

#[test]
fn an_array_formula_moves_whole_and_an_edit_through_one_is_refused() {
    let app = arrayed();
    app.insert_rows(0, 0, 2).unwrap();
    assert_eq!(
        formula(&app, 0, p(4, 2)).as_deref(),
        Some("of:=[.A3:.A6]*2")
    );
    assert_eq!(value(&app, 0, p(7, 2)), CellValue::Number(8.0));
    assert!(app.undo());

    // At an array's first row it moves whole, whatever its height; its reference grows around the
    // empty row, so its last element reads what was A3.
    app.insert_rows(0, 2, 1).unwrap();
    assert_eq!(
        formula(&app, 0, p(3, 2)).as_deref(),
        Some("of:=[.A1:.A5]*2")
    );
    assert_eq!(value(&app, 0, p(6, 2)), CellValue::Number(6.0));
    assert!(app.undo());

    for refused in [
        app.insert_rows(0, 3, 1),
        app.delete_rows(0, 3, 1),
        app.delete_rows(0, 0, 3),
        app.insert_cols(0, 4, 1),
    ] {
        let error = refused.unwrap_err();
        assert!(error.to_string().contains("array formula"), "{error}");
    }
    assert_eq!(
        value(&app, 0, p(5, 2)),
        CellValue::Number(8.0),
        "nothing moved"
    );

    app.delete_rows(0, 2, 4).unwrap();
    assert_eq!(value(&app, 0, p(2, 2)), CellValue::Empty);
    assert!(app.undo());
    assert_eq!(value(&app, 0, p(5, 2)), CellValue::Number(8.0));
    assert_eq!(
        formula(&app, 0, p(2, 2)).as_deref(),
        Some("of:=[.A1:.A4]*2")
    );
}

/// **Never worse.** A cell with an annotation that moved keeps it, as the file spells it.
#[test]
fn a_moved_row_keeps_its_annotation() {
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
    for (at, form) in [(0, Form::Flat), (5, Form::Flat), (0, Form::Package)] {
        let app = App::new();
        app.open_bytes("annotated.fods", annotated.as_bytes())
            .unwrap();
        app.insert_rows(0, at, 1).unwrap();
        let saved = app.save_bytes(form).unwrap();
        let saved = match form {
            Form::Flat => String::from_utf8(saved).unwrap(),
            _ => String::from_utf8(grind_core::odf::package::content_xml(&saved).unwrap()).unwrap(),
        };
        let note = "<office:annotation><text:p>checked</text:p></office:annotation>";
        assert_eq!(saved.matches(note).count(), 1, "{at}");
    }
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

/// What moved is saved where it went, and reads back the same.
#[test]
fn moved_checkboxes_charts_and_arrays_save_where_they_went() {
    let reopened = |app: &App| {
        let back = App::new();
        back.open_bytes("book.fods", &app.save_bytes(Form::Flat).unwrap())
            .unwrap();
        back
    };
    let app = checklist();
    app.insert_rows(0, 2, 2).unwrap();
    assert_eq!(checkboxes(&reopened(&app)), checkboxes(&app));
    let app = charted();
    app.delete_rows(0, 2, 2).unwrap();
    assert_eq!(ranges(&reopened(&app)), ranges(&app));
    let app = arrayed();
    app.insert_rows(0, 0, 2).unwrap();
    let back = reopened(&app);
    back.recalc().unwrap();
    assert_eq!(value(&back, 0, p(7, 2)), CellValue::Number(8.0));
    assert!(
        back.enter(0, p(5, 2), "1", RecalcMode::No).is_err(),
        "still an array"
    );
}

/// A chart LibreOffice wrote keeps everything it had when rows move under it or its sheet is
/// renamed: only the addresses in its own XML change, in either form.
#[test]
fn a_files_own_chart_keeps_its_xml_and_changes_only_its_addresses() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/samples/spreadsheet.fods"
    );
    let flat = std::fs::read(path).unwrap();
    let package = std::fs::read(path.replace(".fods", ".ods")).unwrap();
    for (name, bytes, form) in [
        ("spreadsheet.fods", &flat, Form::Flat),
        ("spreadsheet.ods", &package, Form::Package),
    ] {
        let app = App::new();
        app.open_bytes(name, bytes).unwrap();
        app.insert_rows(0, 2, 1).unwrap();
        app.rename_sheet(0, "Data").unwrap();
        let saved = app.save_bytes(form).unwrap();
        let chart = match form {
            Form::Package => {
                grind_core::odf::package::part(&saved, "Object 1/content.xml").expect(name)
            }
            _ => saved.clone(),
        };
        let chart = String::from_utf8(chart).unwrap();
        assert!(
            chart.contains("values-cell-range-address=\"Data.B2:Data.B5\""),
            "{name}"
        );
        assert!(
            chart.contains("cell-range-address=\"Data.A2:Data.A5\""),
            "{name}"
        );
        assert!(!chart.contains("Sheet1."), "{name}");
        assert!(
            chart.contains("<number:number-style style:name=\"N0\">"),
            "{name}"
        );
        let back = App::new();
        back.open_bytes(name, &saved).unwrap();
        assert_eq!(back.charts(0).unwrap(), app.charts(0).unwrap(), "{name}");
    }
}

/// Nothing may be pushed off the sheet, and what moves nothing is not held to that.
#[test]
fn an_insertion_stops_at_the_end_of_the_sheet() {
    let app = App::new();
    let (rows, cols) = (grind_sheet::MAX_ROWS, grind_sheet::MAX_COLS);
    app.set_cell(0, p(rows - 3, 0), 1.0).unwrap();
    let error = app.insert_rows(0, 5, 3).unwrap_err().to_string();
    assert!(error.starts_with("1048577 is more"), "{error}");
    app.insert_rows(0, 5, 2).unwrap();
    assert_eq!(value(&app, 0, p(rows - 1, 0)), CellValue::Number(1.0));
    assert!(app.insert_rows(0, rows - 1, 1).is_err());
    app.insert_rows(0, rows, 1).unwrap();

    let app = App::new();
    app.set_cell(0, p(0, cols - 1), 1.0).unwrap();
    assert!(app.insert_cols(0, 0, 1).is_err());
    app.delete_cols(0, 0, 1).unwrap();
    app.insert_cols(0, 0, 1).unwrap();
    assert_eq!(value(&app, 0, p(0, cols - 1)), CellValue::Number(1.0));
}

/// As many cells may go at once as may be formatted, and deleting no rows offers no undo.
#[test]
fn a_deletion_is_bounded_and_none_is_nothing() {
    let app = App::new();
    app.set_cell(0, p(4139, 255), 1.0).unwrap();
    let error = app.delete_rows(0, 0, 4097).unwrap_err().to_string();
    assert!(error.starts_with("1048832 is more"), "{error}");
    app.delete_rows(0, 0, 4096).unwrap();
    assert_eq!(value(&app, 0, p(43, 255)), CellValue::Number(1.0));
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.delete_rows(0, 0, 0).unwrap();
    assert_eq!(app.undo_offer(), None);
}

/// A merge left with one cell is no merge; one still wide or still tall is.
#[test]
fn a_merge_of_one_cell_left_is_gone() {
    for (end, rows, left) in [
        (p(2, 0), 2, None),
        (p(2, 0), 1, Some((p(0, 0), p(1, 0)))),
        (p(2, 1), 2, Some((p(0, 0), p(0, 1)))),
    ] {
        let app = App::new();
        app.merge(0, p(0, 0), end).unwrap();
        app.delete_rows(0, 1, rows).unwrap();
        assert_eq!(app.merges(0).unwrap(), left.into_iter().collect::<Vec<_>>());
    }
}

/// A sheet with one array formula in A3, `rows` by `cols` cells.
fn array_at_a3(rows: u32, cols: u32) -> App {
    let bytes = format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet><table:table table:name="Sheet1"><table:table-row table:number-rows-repeated="2"><table:table-cell/></table:table-row><table:table-row><table:table-cell table:number-matrix-columns-spanned="{cols}" table:number-matrix-rows-spanned="{rows}" table:formula="of:=1" office:value-type="float" office:value="1"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#
    );
    let app = App::new();
    app.open_bytes("a.fods", bytes.as_bytes()).unwrap();
    app
}

fn arrays(app: &App) -> Vec<(Pos, u32)> {
    let bytes = app.save_bytes(Form::Flat).unwrap();
    let doc = grind_sheet::read_bytes("a.fods", &bytes).unwrap();
    let found = doc.sheets[0].matrices().map(|(at, span)| (at, span.rows));
    found.collect()
}

/// An array formula over rows 3 and 4 refuses an edit through it and moves with any other.
#[test]
fn an_edit_beside_an_array_formula_is_not_one_through_it() {
    let edited = |edit: &dyn Fn(&App) -> grind_sheet::Result<()>| {
        let app = array_at_a3(2, 1);
        edit(&app).map(|()| arrays(&app))
    };
    edited(&|app| app.insert_rows(0, 3, 1)).unwrap_err();
    edited(&|app| app.delete_rows(0, 2, 1)).unwrap_err();
    edited(&|app| app.delete_rows(0, 3, 1)).unwrap_err();
    edited(&|app| app.delete_rows(0, 0, 3)).unwrap_err();
    // At its first row and right above it; past its end.
    assert_eq!(
        edited(&|app| app.insert_rows(0, 2, 1)).unwrap(),
        [(p(3, 0), 2)]
    );
    assert_eq!(
        edited(&|app| app.delete_rows(0, 1, 1)).unwrap(),
        [(p(1, 0), 2)]
    );
    assert_eq!(
        edited(&|app| app.insert_rows(0, 4, 1)).unwrap(),
        [(p(2, 0), 2)]
    );
    assert_eq!(edited(&|app| app.delete_rows(0, 1, 4)).unwrap(), []);

    // One row high, a row put in at it moves it.
    let app = array_at_a3(1, 2);
    app.insert_rows(0, 2, 1).unwrap();
    assert_eq!(arrays(&app), [(p(3, 0), 1)]);
    // The open document knows it there too: half of it cannot be typed over.
    app.set_cell(0, p(2, 1), 9.0).unwrap();
    app.set_cell(0, p(3, 1), 9.0).unwrap_err();
}

/// A rule to the sheet's last row and column, with lines put in above and before it.
#[test]
fn a_rule_to_the_edge_of_the_sheet_is_saved_after_a_move() {
    use grind_sheet::rule::Rule;
    use grind_sheet::{MAX_COLS, MAX_ROWS};
    let start = App::new();
    start.set_cell(0, p(0, 0), 5.0).unwrap();
    let app = App::new();
    let bytes = start.save_bytes(Form::Flat).unwrap();
    app.open_bytes("edge.fods", &bytes).unwrap();
    let look = grind_sheet::style::CellStyle {
        background: Some("#ff0000".into()),
        ..Default::default()
    };
    let down = Rule::over(p(0, 0), p(MAX_ROWS - 1, 0), "[.A1]>4", look.clone());
    let across = Rule::over(p(3, 0), p(3, MAX_COLS - 1), "[.A4]>4", look);
    app.set_rules(0, vec![down, across]).unwrap();
    app.insert_rows(0, 0, 2).unwrap();
    app.insert_cols(0, 0, 2).unwrap();
    let saved = app.save_bytes(Form::Flat).unwrap();
    let again = App::new();
    again.open_bytes("again.fods", &saved).unwrap();
    assert_eq!(again.rules(0).unwrap(), app.rules(0).unwrap());
}

/// A merge left with one cell is none.
#[test]
fn a_merge_of_two_rows_ends_with_one_of_them() {
    let app = App::new();
    app.merge(0, p(2, 0), p(3, 0)).unwrap();
    app.merge(0, p(5, 0), p(6, 1)).unwrap();
    app.delete_rows(0, 3, 1).unwrap();
    let view = app.get_viewport(0, 0..9, 0..3).unwrap();
    let merges: Vec<Pos> = view.merges().iter().map(|m| m.anchor).collect();
    assert_eq!(merges, [p(4, 0)]);
}

/// A cell whose reference is deleted says so at once, though a recalculation is held back.
#[test]
fn a_deleted_reference_shows_before_the_recalculation() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 7.0).unwrap();
    app.set_formula(0, p(3, 1), "=[.A1]").unwrap();
    assert_eq!(value(&app, 0, p(3, 1)), CellValue::Number(7.0));
    app.defer_recalc(true);
    app.delete_rows(0, 0, 1).unwrap();
    assert_eq!(value(&app, 0, p(2, 1)), CellValue::Text("#REF!".into()));
}
