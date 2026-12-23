// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What fitting a sheet makes room for (`doc/fit.md`), measured in a face whose every letter is
//! one unit wide and one tall, a unit being two millimetres.

use std::ops::Range;

use grind_core::layout::Fixed;
use grind_core::style::TextStyle;
use grind_sheet::fit::{Plan, Room, all_columns, need, plan_drawn, show_all};
use grind_sheet::look::text_style;
use grind_sheet::model::Pos;
use grind_sheet::style::CellStyle;
use grind_sheet::{App, RecalcMode};

/// Two millimetres a unit, half as wide again as measured, three units of padding, and half a
/// unit above and below a line.
fn room() -> Room {
    Room {
        stretch: 1.5,
        ..Room::new(2.0, 3.0, 0.5)
    }
}

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

fn sheet(cells: &[(u32, u32, &str)]) -> App {
    let app = App::new();
    for (row, col, text) in cells {
        app.enter(0, p(*row, *col), text, RecalcMode::Document)
            .unwrap();
    }
    app
}

fn styled(app: &App, start: Pos, end: Pos, set: impl FnOnce(&mut CellStyle)) {
    let mut style = CellStyle::default();
    set(&mut style);
    app.set_style(0, start, end, Some(style)).unwrap();
}

fn needs(app: &App, col: u32) -> Option<f64> {
    need(app, 0, col, &Fixed, &text_style, room())
}

fn planned(app: &App, cols: Range<u32>) -> Plan {
    plan_drawn(app, 0, (cols, 0..u32::MAX), &Fixed, room())
}

/// The planned widths in millimetres, 0 for the default.
fn widths(app: &App, cols: Range<u32>) -> Vec<(u32, f64)> {
    let mm = |w: Option<String>| w.map_or(0.0, |w| grind_sheet::style::length_mm(&w).unwrap());
    let widths = planned(app, cols).widths.into_iter();
    widths
        .map(|(col, w)| (col, (mm(w) * 100.0).round() / 100.0))
        .collect()
}

fn letters(count: usize) -> String {
    "m".repeat(count)
}

#[test]
fn a_number_always_fits_and_a_label_only_where_it_would_be_cut() {
    let app = sheet(&[
        (0, 0, "123456"),
        (1, 0, "free to run on, whatever its length"),
    ]);
    assert_eq!(needs(&app, 0), Some(9.0), "six digits, half as wide again");
    assert_eq!(widths(&app, 0..1), [(0, 24.0)], "and the padding, in mm");

    let cut = sheet(&[(0, 0, "a label"), (0, 1, "1")]);
    assert_eq!(needs(&cut, 0), Some(10.5));
    let free = sheet(&[(0, 0, "a label")]);
    assert_eq!(needs(&free, 0), Some(0.0));
    assert_eq!(needs(&free, 1), None, "a column that shows nothing");
    assert_eq!(planned(&free, 0..2).widths, [(0, None)]);
}

/// Text runs on to the side it is aligned away from: a label is cut by what stands there.
#[test]
fn which_neighbour_cuts_a_label_is_its_alignment() {
    for (align, left, right) in [("start", 0.0, 6.0), ("end", 6.0, 0.0), ("center", 6.0, 6.0)] {
        for (at, wanted) in [(0, left), (2, right)] {
            let app = sheet(&[(1, 1, "text"), (1, at, "1"), (0, 0, "1"), (2, 2, "1")]);
            styled(&app, p(1, 1), p(1, 1), |s| {
                s.align = Some(align.to_owned());
            });
            assert_eq!(needs(&app, 1), Some(wanted), "{align}, beside column {at}");
        }
        // On the first column nothing can run on to the left.
        let app = sheet(&[(0, 0, "text")]);
        styled(&app, p(0, 0), p(0, 0), |s| {
            s.align = Some(align.to_owned());
        });
        let wanted = if align == "start" { 0.0 } else { 6.0 };
        assert_eq!(needs(&app, 0), Some(wanted), "{align}, in column A");
    }
    // A merge beside it is in the way as a value is.
    let app = sheet(&[(1, 0, "text")]);
    app.merge(0, p(0, 1), p(1, 2)).unwrap();
    assert_eq!(needs(&app, 0), Some(6.0));
}

#[test]
fn a_merge_and_turned_text_ask_for_no_width() {
    let app = sheet(&[(0, 0, "123456"), (1, 0, "12345678")]);
    app.merge(0, p(0, 0), p(0, 1)).unwrap();
    assert_eq!(needs(&app, 0), Some(12.0));
    styled(&app, p(1, 0), p(1, 0), |s| {
        s.rotation = Some("90".to_owned());
    });
    assert_eq!(needs(&app, 0), Some(0.0));
}

/// A default column is 11.29 units: the header fits up to five of them, any other label up to
/// twice the median of those below the header, or the default.
#[test]
fn a_label_far_longer_than_its_neighbours_is_cut() {
    let of = |lengths: &[usize]| {
        let app = App::new();
        for (row, length) in (0..).zip(lengths) {
            app.set_cell(0, p(row, 0), letters(*length).as_str())
                .unwrap();
            app.set_cell(0, p(row, 1), 1.0).unwrap();
        }
        needs(&app, 0).unwrap()
    };
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} against {b}");
    near(of(&[20]), 30.0);
    near(of(&[100]), 5.0 * 22.58 / 2.0);
    // The median of 4, 6, 8, 10 and 40 letters is 8 letters, 12 units: allowed 24.
    near(of(&[1, 40, 4, 10, 6, 8]), 24.0);
    near(of(&[1, 2, 2, 40]), 22.58 / 2.0 - 3.0);
    // The last row counts as well as the first.
    near(of(&[2, 1, 1, 1, 5]), 7.5);
}

/// Text that may wrap is held to its longest word, and as a label to what its column is.
#[test]
fn a_wrapped_label_keeps_its_longest_word() {
    let app = sheet(&[
        (0, 0, "mmmmmmmmmm mm mm mm"),
        (1, 0, "mm"),
        (2, 0, "mm"),
        (3, 0, "mm"),
        (1, 1, "1"),
        (2, 1, "1"),
        (3, 1, "1"),
    ]);
    styled(&app, p(0, 0), p(0, 0), |s| s.wrap = Some("wrap".to_owned()));
    assert_eq!(needs(&app, 0), Some(15.0));
}

/// A title on a coloured band widens the band's columns evenly; one on no band runs on.
#[test]
fn a_band_holds_its_title() {
    let written = |text: &str, change: &dyn Fn(&App)| {
        let app = sheet(&[(0, 0, text), (1, 0, "1"), (1, 1, "1"), (1, 2, "1")]);
        styled(&app, p(0, 0), p(0, 2), |s| {
            s.background = Some("#336699".to_owned());
        });
        change(&app);
        widths(&app, 0..3)
    };
    // 40 letters: 60 units and 3 of padding over three columns.
    let title = |change: &dyn Fn(&App)| written(&letters(40), change);
    // Each column needs 1.5 + 3 units on its own, 13.5 together: 16.5 more each.
    assert_eq!(title(&|_| ()), [(0, 42.0), (1, 42.0), (2, 42.0)]);
    let narrow = [(0, 9.0), (1, 9.0), (2, 9.0)];
    let label = [(0, 118.9), (1, 9.0), (2, 9.0)];
    let fill = |app: &App, set: fn(&mut CellStyle)| {
        let mut style = app.style_at(0, p(0, 0)).unwrap().unwrap();
        set(&mut style);
        app.set_style(0, p(0, 0), p(0, 0), Some(style)).unwrap();
    };
    // Centred, it is cut by the edge of the sheet: a label, up to five default columns.
    assert_eq!(
        title(&|app| fill(app, |s| s.align = Some("center".to_owned()))),
        label
    );
    assert_eq!(
        title(&|app| app.merge(0, p(0, 0), p(0, 2)).map(|_| ()).unwrap()),
        narrow
    );
    // A cell in the way ends the band, and so does a merge or another fill.
    let two = [(0, 63.0), (1, 63.0), (2, 9.0)];
    assert_eq!(title(&|app| app.set_cell(0, p(0, 2), 7.0).unwrap()), two);
    assert_eq!(
        title(&|app| app.merge(0, p(0, 2), p(0, 3)).map(|_| ()).unwrap()),
        two
    );
    assert_eq!(
        title(&|app| styled(app, p(0, 2), p(0, 2), |s| {
            s.background = Some("#ffffff".to_owned());
        })),
        two
    );
    // Wrapped, it is a label too: held to its longest word.
    assert_eq!(
        title(&|app| fill(app, |s| s.wrap = Some("wrap".to_owned()))),
        label
    );
    let words = "mmmm ".repeat(12);
    assert_eq!(
        written(&words, &|app| fill(app, |s| s.wrap =
            Some("wrap".to_owned()))),
        [(0, 0.0), (1, 9.0), (2, 9.0)],
        "a default column"
    );
    // Centred it stays a label however long it is, and merged downwards it asks for nothing.
    assert_eq!(
        written(&letters(60), &|app| fill(app, |s| s.align =
            Some("center".to_owned()))),
        label
    );
    assert_eq!(
        title(&|app| app.merge(0, p(0, 0), p(1, 0)).map(|_| ()).unwrap()),
        [(0, 0.0), (1, 9.0), (2, 9.0)]
    );
}

/// Only the fitted columns of a band widen, by what the others' own widths leave.
#[test]
fn a_band_counts_the_columns_that_are_not_fitted() {
    let app = sheet(&[(0, 0, &letters(40)), (1, 0, "1"), (1, 1, "1")]);
    styled(&app, p(0, 0), p(0, 2), |s| {
        s.background = Some("#336699".to_owned());
    });
    // C is empty and 40 mm wide, 20 of the 63 units; A and B share the rest.
    app.set_col_width(0, 2..3, Some("40mm".into())).unwrap();
    app.set_col_width(0, 7..8, Some("90mm".into())).unwrap();
    assert_eq!(widths(&app, 0..3), [(0, 43.0), (1, 43.0)]);
    // One wide enough already is left alone.
    app.set_col_width(0, 2..3, Some("200mm".into())).unwrap();
    assert_eq!(widths(&app, 0..3), [(0, 9.0), (1, 9.0)]);
}

/// A row's own height goes when the text needs more lines than it holds, or two fewer.
#[test]
fn a_height_that_no_longer_suits_its_text_is_given_back() {
    let rows = |mm: f64, text: &str, change: &dyn Fn(&App)| {
        let app = sheet(&[(0, 0, "1"), (1, 0, text), (1, 1, "1")]);
        app.set_col_width(0, 0..1, Some("26mm".into())).unwrap();
        app.set_row_height(0, 1..2, Some(format!("{mm}mm")))
            .unwrap();
        change(&app);
        plan_drawn(&app, 0, (1..2, 0..9), &Fixed, room()).rows
    };
    // Three lines are three units and half a one of padding: 7 mm, a quarter line under allowed.
    let none: [u32; 0] = [];
    assert_eq!(rows(7.0, "a\nb\nc", &|_| ()), none);
    assert_eq!(rows(6.4, "a\nb\nc", &|_| ()), [1], "too tight for three");
    assert_eq!(rows(6.6, "a\nb\nc", &|_| ()), none);
    assert_eq!(rows(9.0, "a\nb\nc", &|_| ()), none, "one line spare");
    assert_eq!(rows(11.0, "a\nb\nc", &|_| ()), [1], "two lines spare");
    assert_eq!(
        rows(30.0, "one line", &|_| ()),
        none,
        "a tall row on purpose"
    );

    // 26 mm are 13 units, 10 without the padding: six letters and a bit of 1.5 units.
    let wrap: &dyn Fn(&App) =
        &|app| styled(app, p(1, 0), p(1, 0), |s| s.wrap = Some("wrap".to_owned()));
    assert_eq!(rows(5.0, "mmm mm mmm mm", wrap), none, "two lines of six");
    assert_eq!(rows(5.0, "mmmm mmmm mmmm", wrap), [1], "three lines");
    assert_eq!(
        rows(5.0, "mmmm mmmm mmmm", &|app| {
            wrap(app);
            app.merge(0, p(1, 0), p(2, 0)).unwrap();
        }),
        none,
        "a merge says nothing about a row"
    );
}

/// How many lines a height holds is by how tall a line is.
#[test]
fn a_height_holds_fewer_lines_the_taller_they_are() {
    struct Tall;
    impl grind_core::layout::Metrics for Tall {
        fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
            Fixed.advances(text, style, out);
        }
        fn line_height(&self, _: &TextStyle) -> f32 {
            2.0
        }
    }
    let app = sheet(&[(0, 0, "a\nb\nc")]);
    // Three lines are six units and half a one of padding.
    for (mm, given_back) in [(13, 0), (9, 1)] {
        app.set_row_height(0, 0..1, Some(format!("{mm}mm")))
            .unwrap();
        let plan = plan_drawn(&app, 0, (0..1, 0..9), &Tall, room());
        assert_eq!(plan.rows.len(), given_back, "{mm} mm");
    }
}

/// A fit on opening is shown on every sheet it changes, and on no other.
#[test]
fn only_a_sheet_the_fit_changes_shows_one() {
    let app = sheet(&[(0, 0, "1")]);
    app.add_sheet("Empty").unwrap();
    show_all(&app, |sheet, (cols, rows)| {
        assert_eq!(cols, all_columns(&app, sheet));
        assert_eq!(rows, 0..u32::MAX);
        plan_drawn(&app, sheet, (cols, rows), &Fixed, room())
    });
    assert!(app.shows_fit(0));
    assert!(!app.shows_fit(1));
}
