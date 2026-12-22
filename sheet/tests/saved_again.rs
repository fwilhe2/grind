// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A document saved, opened, changed and saved again holds what it held: one test for each fault
//! `sheet/src/properties.rs` found by trying thousands of such documents.

use grind_sheet::chart::{ChartKind, Spec};
use grind_sheet::rule::Rule;
use grind_sheet::style::CellStyle;
use grind_sheet::{App, CellValue, Checkbox, Filter, Form, Link, Pos};

const FORMS: [(Form, &str); 2] = [(Form::Flat, "book.fods"), (Form::Package, "book.ods")];

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

/// What [`again`] is given: a change to a document.
type Edit<'e> = &'e dyn Fn(&App);

/// A new document made by `make`, saved and opened, changed by `edit`, and saved and opened once
/// more — in each form.
fn again(make: Edit<'_>, edit: Edit<'_>, hold: Edit<'_>) {
    for (form, name) in FORMS {
        let reopened = |app: &App| {
            let bytes = app
                .save_bytes(form)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let back = App::new();
            back.open_bytes(name, &bytes).unwrap();
            back
        };
        let app = App::new();
        make(&app);
        let app = reopened(&app);
        edit(&app);
        hold(&app);
        hold(&reopened(&app));
    }
}

fn filling(app: &App) {
    for (row, text) in ["Fruit", "Apple", "Pear"].iter().enumerate() {
        app.set_cell(0, p(row as u32, 0), *text).unwrap();
        app.set_cell(0, p(row as u32, 1), row as f64).unwrap();
    }
}

fn red() -> CellStyle {
    CellStyle {
        background: Some("#ff0000".to_owned()),
        ..CellStyle::default()
    }
}

fn bold() -> CellStyle {
    CellStyle {
        font_weight: Some("bold".to_owned()),
        ..CellStyle::default()
    }
}

#[test]
fn a_filter_follows_its_sheets_name() {
    let kept = |app: &App, sheet| app.filter(sheet).unwrap().map(|f| (f.start, f.end, f.keep));
    let mut filter = Filter::new("Fruit", p(0, 0), p(2, 1));
    filter.keep.insert(0, ["Pear".to_owned()].into());
    let wanted = Some((filter.start, filter.end, filter.keep.clone()));
    again(
        &|app| {
            filling(app);
            app.set_filter(0, Some(filter.clone())).unwrap();
            app.add_sheet("Other").unwrap();
        },
        &|app| {
            app.rename_sheet(0, "It's fruit").unwrap();
        },
        &|app| {
            assert_eq!(kept(app, 0), wanted);
            assert_eq!(kept(app, 1), None);
        },
    );
}

/// A sheet added under a removed one's name is a new sheet.
#[test]
fn a_filter_goes_with_its_sheet() {
    again(
        &|app| {
            filling(app);
            let filter = Filter::new("Fruit", p(0, 0), p(2, 1));
            app.set_filter(0, Some(filter)).unwrap();
            app.add_sheet("Other").unwrap();
        },
        &|app| {
            let name = app.sheet_name(0).unwrap();
            app.remove_sheet(0).unwrap();
            app.add_sheet(&name).unwrap();
        },
        &|app| {
            for sheet in 0..2 {
                assert_eq!(app.filter(sheet).unwrap(), None);
            }
        },
    );
}

#[test]
fn a_filter_that_keeps_nothing_is_refused() {
    let app = App::new();
    filling(&app);
    let undo = app.undo_name();
    let mut filter = Filter::new("Fruit", p(0, 0), p(2, 1));
    filter.keep.insert(0, [].into());
    let error = app.set_filter(0, Some(filter)).unwrap_err().to_string();
    assert!(error.contains("at least one value"), "{error}");
    assert_eq!(app.filter(0).unwrap(), None);
    assert_eq!(app.undo_name(), undo);
}

/// A print range is an attribute the model does not read, and names its sheet all the same.
#[test]
fn print_ranges_follow_their_sheets_name() {
    let app = App::new();
    filling(&app);
    let text = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let was = app.sheet_name(0).unwrap();
    let text = text.replacen(
        &format!("table:name=\"{was}\""),
        &format!("table:name=\"{was}\" table:print-ranges=\"{was}.A1:{was}.B2 {was}.D4:{was}.D5\""),
        1,
    );
    let app = App::new();
    app.open_bytes("book.fods", text.as_bytes()).unwrap();
    app.rename_sheet(0, "My fruit").unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let wanted = "table:print-ranges=\"&apos;My fruit&apos;.A1:&apos;My fruit&apos;.B2 \
                  &apos;My fruit&apos;.D4:&apos;My fruit&apos;.D5\"";
    assert!(saved.contains(wanted), "{saved}");
}

#[test]
fn a_frozen_row_follows_its_sheets_name_and_can_be_let_go() {
    let make = |app: &App| {
        filling(app);
        app.set_frozen(0, 1, 0).unwrap();
        app.add_sheet("Other").unwrap();
    };
    again(
        &make,
        &|app| {
            app.rename_sheet(0, "Fruit").unwrap();
        },
        &|app| {
            assert_eq!(app.frozen(0).unwrap(), (1, 0));
            assert_eq!(app.frozen(1).unwrap(), (0, 0));
        },
    );
    again(&make, &|app| app.set_frozen(0, 0, 0).unwrap(), &|app| {
        assert_eq!(app.frozen(0).unwrap(), (0, 0));
    });
    // Frozen and let go again, in a file whose settings never said either.
    again(
        &filling,
        &|app| {
            app.set_frozen(0, 2, 1).unwrap();
            app.set_frozen(0, 0, 0).unwrap();
        },
        &|app| assert_eq!(app.frozen(0).unwrap(), (0, 0)),
    );
}

#[test]
fn a_conditional_format_follows_its_sheets_name() {
    let rule = Rule::over(p(1, 1), p(2, 1), "[.B2]>1", red());
    again(
        &|app| {
            filling(app);
            app.set_rules(0, vec![rule.clone()]).unwrap();
        },
        &|app| {
            app.rename_sheet(0, "Fruit").unwrap();
        },
        &|app| {
            let rules = app.rules(0).unwrap();
            assert_eq!(rules.len(), 1);
            assert_eq!(rules[0].condition, rule.condition);
            assert_eq!(rules[0].ranges, rule.ranges);
        },
    );
}

#[test]
fn a_checkbox_under_a_merge_is_kept_and_can_be_taken_off() {
    let make = |app: &App| {
        filling(app);
        app.set_checkbox(0, p(1, 2), Some(Checkbox::default()))
            .unwrap();
        app.merge(0, p(0, 2), p(2, 3)).unwrap();
    };
    let boxes = |app: &App| {
        let all = app.checkboxes(0).unwrap();
        all.into_iter().map(|(pos, _)| pos).collect::<Vec<_>>()
    };
    again(
        &make,
        &|app| {
            app.set_cell(0, p(4, 0), "below").unwrap();
        },
        &|app| assert_eq!(boxes(app), [p(1, 2)]),
    );
    again(
        &make,
        &|app| app.set_checkbox(0, p(1, 2), None).unwrap(),
        &|app| assert_eq!(boxes(app), []),
    );
}

#[test]
fn a_checkbox_can_be_unlinked_from_its_cell() {
    let link = Some(Link {
        sheet: None,
        pos: p(0, 4),
    });
    let linked = Checkbox {
        link,
        ..Checkbox::default()
    };
    again(
        &|app| {
            filling(app);
            app.set_checkbox(0, p(1, 2), Some(linked.clone())).unwrap();
        },
        &|app| {
            app.set_checkbox(0, p(1, 2), Some(Checkbox::default()))
                .unwrap();
        },
        &|app| {
            let all = app.checkboxes(0).unwrap();
            assert_eq!((all.len(), all[0].0), (1, p(1, 2)));
            assert_eq!(all[0].1.link, None);
        },
    );
}

/// The file's own checkbox moves away and a new one takes its cell: two, each its own.
#[test]
fn a_checkbox_where_another_was_is_a_new_one() {
    again(
        &|app| {
            filling(app);
            app.set_checkbox(0, p(2, 2), Some(Checkbox::default()))
                .unwrap();
        },
        &|app| {
            app.insert_rows(0, 0, 1).unwrap();
            let ticked = Checkbox {
                checked: true,
                ..Checkbox::default()
            };
            app.set_checkbox(0, p(2, 2), Some(ticked)).unwrap();
        },
        &|app| {
            let all = app.checkboxes(0).unwrap();
            let all: Vec<_> = all.iter().map(|(pos, c)| (*pos, c.checked)).collect();
            assert_eq!(all, [(p(2, 2), true), (p(3, 2), false)]);
        },
    );
}

/// The cells beside a merge keep their look when a value under it changes.
#[test]
fn an_edit_under_a_merge_leaves_the_row_as_it_was() {
    again(
        &|app| {
            filling(app);
            app.set_style(0, p(1, 4), p(1, 5), Some(bold())).unwrap();
            app.merge(0, p(0, 0), p(2, 1)).unwrap();
        },
        &|app| {
            app.set_cell(0, p(1, 1), "hidden").unwrap();
        },
        &|app| {
            let view = app.get_viewport(0, 1..2, 0..6).unwrap();
            assert_eq!(view.get(1, 1), Some(&CellValue::from("hidden")));
            for col in [4, 5] {
                assert_eq!(app.style_at(0, p(1, col)).unwrap(), Some(bold()));
            }
            assert_eq!(app.merges(0).unwrap(), [(p(0, 0), p(2, 1))]);
        },
    );
}

/// The only sheet of a file, replaced by a new one.
#[test]
fn a_files_only_sheet_can_be_replaced() {
    again(
        &filling,
        &|app| {
            app.add_sheet("New").unwrap();
            app.remove_sheet(0).unwrap();
            app.set_cell(0, p(0, 0), 7.0).unwrap();
        },
        &|app| {
            assert_eq!(app.sheet_count(), 1);
            assert_eq!(app.sheet_name(0).unwrap(), "New");
            let view = app.get_viewport(0, 0..1, 0..1).unwrap();
            assert_eq!(view.get(0, 0), Some(&CellValue::Number(7.0)));
        },
    );
}

/// A rule over blank cells of a row whose merges change in the same save.
#[test]
fn a_rule_past_a_row_with_a_new_merge_is_saved() {
    again(
        &filling,
        &|app| {
            app.merge(0, p(0, 0), p(1, 1)).unwrap();
            let rule = Rule::over(p(0, 0), p(3, 6), "[.A1]=0", red());
            app.set_rules(0, vec![rule]).unwrap();
        },
        &|app| {
            assert_eq!(app.rules(0).unwrap()[0].ranges, [(p(0, 0), p(3, 6))]);
            assert_eq!(app.merges(0).unwrap(), [(p(0, 0), p(1, 1))]);
        },
    );
}

/// A sheet name with an apostrophe is quoted in an address, or nothing can read it again.
#[test]
fn a_chart_follows_its_sheet_whatever_the_sheet_is_called() {
    let ranges = |app: &App| {
        let chart = app.charts(0).unwrap().remove(0);
        chart.series[0].values.clone()
    };
    let spec = Spec {
        series: vec![("B2:B3".to_owned(), None)],
        ..Spec::new(ChartKind::Bar)
    };
    again(
        &|app| {
            filling(app);
            app.rename_sheet(0, "It's fruit").unwrap();
            app.add_chart(0, &spec, "1cm", "1cm", "8cm", "6cm").unwrap();
            assert_eq!(ranges(app), "'It''s fruit'.B2:'It''s fruit'.B3");
        },
        &|app| {
            app.insert_rows(0, 0, 1).unwrap();
            app.rename_sheet(0, "Fruit").unwrap();
        },
        &|app| assert_eq!(ranges(app), "Fruit.B3:Fruit.B4"),
    );
}

/// A rule over rows a filter hides, and the filter taken off with it.
#[test]
fn a_rule_over_rows_a_filter_let_go_is_saved() {
    again(
        &|app| {
            filling(app);
            let mut filter = Filter::new("Fruit", p(0, 0), p(4, 0));
            filter.keep.insert(0, ["Pear".to_owned()].into());
            app.set_filter(0, Some(filter)).unwrap();
        },
        &|app| {
            let rule = Rule::over(p(0, 0), p(5, 0), "[.A1]=0", red());
            app.set_rules(0, vec![rule]).unwrap();
            app.set_filter(0, None).unwrap();
        },
        &|app| assert_eq!(app.rules(0).unwrap()[0].ranges, [(p(0, 0), p(5, 0))]),
    );
}

/// Which rule wins where two hold is their order, and one put in twice does not change it.
#[test]
fn a_rule_put_in_twice_keeps_its_place() {
    again(
        &|app| {
            filling(app);
            let first = Rule::over(p(4, 1), p(4, 1), "[.$A1]>1", red());
            let second = Rule::over(p(0, 0), p(4, 1), "[.$A1]>1", bold());
            app.set_rules(0, vec![first.clone(), first, second])
                .unwrap();
        },
        &|app| {
            app.set_cell(0, p(0, 0), "Berry").unwrap();
        },
        &|app| {
            let rules = app.rules(0).unwrap();
            let on_b5 = rules.iter().filter(|r| r.covers(p(4, 1)));
            let looks: Vec<_> = on_b5.map(|r| r.style.clone()).collect();
            assert_eq!(looks.first(), Some(&red()));
            assert_eq!(looks.last(), Some(&bold()));
        },
    );
}

/// Two merges put side by side on rows one merge covered.
#[test]
fn merges_in_place_of_a_wider_one_are_saved() {
    again(
        &|app| {
            filling(app);
            app.merge(0, p(0, 0), p(3, 2)).unwrap();
        },
        &|app| {
            app.merge(0, p(3, 1), p(5, 1)).unwrap();
            app.merge(0, p(3, 2), p(5, 2)).unwrap();
        },
        &|app| {
            let wanted = [(p(3, 1), p(5, 1)), (p(3, 2), p(5, 2))];
            assert_eq!(app.merges(0).unwrap(), wanted);
        },
    );
}
