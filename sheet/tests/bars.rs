// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Data bars through `App` (`grind_sheet::DataBar`): what a window is handed for each cell, and what
//! editing the sheet does to them.

use grind_sheet::nav::Selection;
use grind_sheet::rule::Rule;
use grind_sheet::style::CellStyle;
use grind_sheet::{
    App, BarAxis as Axis, BarChoice, BarEnd as End, BarSide as Which, CellValue, DataBar, Form,
    Pos, set_bar_line,
};

const BLUE: &str = "#3366cc";

/// A bar with nothing left as a new one has it.
fn full() -> DataBar {
    DataBar {
        ranges: vec![
            (Pos::new(0, 0), Pos::new(4, 0)),
            (Pos::new(0, 2), Pos::new(4, 2)),
        ],
        color: "#118844".into(),
        negative: Some("#aa5500".into()),
        axis_color: Some("#777777".into()),
        axis: Axis::None,
        lengths: (10.0, 87.5),
        ends: (End::Percentile(5.0), End::Formula("[.$E$1]*2".into())),
        gradient: false,
        show_value: false,
    }
}

/// 1 to 5 in A1:A5.
fn five() -> App {
    let app = App::new();
    for row in 0..5 {
        app.set_cell(0, Pos::new(row, 0), CellValue::Number(f64::from(row + 1)))
            .unwrap();
    }
    app
}

fn column(rows: u32) -> DataBar {
    DataBar::over(Pos::new(0, 0), Pos::new(rows - 1, 0), BLUE)
}

/// Where each bar of A1:A8 ends in percent, `None` where a cell has none.
fn tips(app: &App) -> Vec<Option<u32>> {
    let view = app.get_viewport(0, 0..8, 0..1).unwrap();
    (0..8)
        .map(|row| view.bar(row, 0).map(|bar| (bar.to * 100.0).round() as u32))
        .collect()
}

fn percent(tips: &[u32]) -> Vec<Option<u32>> {
    (0..8).map(|i| tips.get(i).copied()).collect()
}

#[test]
fn a_viewport_hands_over_each_cells_bar_as_the_numbers_are_now() {
    let app = five();
    app.set_bars(0, vec![column(5)]).unwrap();
    assert_eq!(tips(&app), percent(&[20, 40, 60, 80, 100]));
    // The whole range counts, in view or not.
    let view = app.get_viewport(0, 1..2, 0..1).unwrap();
    assert_eq!(view.bar(1, 0).unwrap().to, 0.4);
    assert_eq!(view.bar(0, 0), None, "out of the rectangle");
    app.set_cell(0, Pos::new(4, 0), CellValue::Number(10.0))
        .unwrap();
    assert_eq!(tips(&app), percent(&[10, 20, 30, 40, 100]));
}

#[test]
fn bars_are_one_undo_step_and_the_first_on_a_cell_is_drawn() {
    let app = five();
    let red = DataBar::over(Pos::new(0, 0), Pos::new(7, 7), "#cc0000");
    app.set_bars(0, vec![column(5), red.clone()]).unwrap();
    let color = |app: &App| {
        let view = app.get_viewport(0, 0..1, 0..1).unwrap();
        view.bar(0, 0).map(|bar| bar.color.clone())
    };
    assert_eq!(color(&app).as_deref(), Some(BLUE));
    assert_eq!(app.remove_bar(0, 0).unwrap(), column(5));
    assert_eq!(color(&app).as_deref(), Some("#cc0000"));
    assert!(app.undo());
    assert_eq!(app.bars(0).unwrap(), [column(5), red]);
    assert!(app.undo());
    assert_eq!(app.bars(0).unwrap(), []);
    assert!(app.redo());
    assert_eq!(color(&app).as_deref(), Some(BLUE));
}

#[test]
fn a_bar_alone_says_so_and_the_number_is_still_read() {
    let app = five();
    let alone = DataBar {
        show_value: false,
        ..column(5)
    };
    app.set_bars(0, vec![alone]).unwrap();
    let view = app.get_viewport(0, 0..1, 0..1).unwrap();
    assert!(!view.bar(0, 0).unwrap().show_value);
    assert_eq!(view.text(0, 0), Some("1"));
    assert_eq!(view.get(0, 0), Some(&CellValue::Number(1.0)));
}

#[test]
fn what_cannot_be_drawn_is_refused() {
    let app = five();
    let nowhere = DataBar {
        ranges: Vec::new(),
        ..column(5)
    };
    let colour = DataBar {
        color: "blueish".into(),
        ..column(5)
    };
    let formula = DataBar {
        ends: (End::Formula("1+(".into()), End::Automatic),
        ..column(5)
    };
    let endless = DataBar {
        ends: (End::Automatic, End::Number(f64::NAN)),
        ..column(5)
    };
    let backwards = DataBar {
        lengths: (90.0, 10.0),
        ..column(5)
    };
    for bad in [nowhere, colour, formula, endless, backwards] {
        assert!(app.set_bars(0, vec![bad.clone()]).is_err(), "{bad:?}");
    }
    assert_eq!(app.bars(0).unwrap(), []);
}

#[test]
fn bars_move_with_their_cells_and_their_formulas_with_theirs() {
    let app = five();
    app.set_cell(0, Pos::new(0, 2), CellValue::Number(10.0))
        .unwrap();
    app.add_sheet("Limits").unwrap();
    let bar = |high: &str| DataBar {
        ends: (End::Automatic, End::Formula(high.into())),
        ..column(5)
    };
    app.set_bars(0, vec![bar("[.$C$1]+[$Limits.A1]")]).unwrap();
    assert_eq!(tips(&app), percent(&[10, 20, 30, 40, 50]));
    app.rename_sheet(1, "Most").unwrap();
    app.insert_rows(0, 0, 2).unwrap();
    let moved = DataBar {
        ranges: vec![(Pos::new(2, 0), Pos::new(6, 0))],
        ..bar("[.$C$3]+[$Most.A1]")
    };
    assert_eq!(app.bars(0).unwrap(), [moved]);
    assert_eq!(tips(&app)[2..7], percent(&[10, 20, 30, 40, 50])[..5]);
    app.delete_rows(0, 2, 5).unwrap();
    assert_eq!(app.bars(0).unwrap(), [], "none of its cells is left");
    assert!(app.undo());
    assert_eq!(app.bars(0).unwrap().len(), 1);
}

#[test]
fn a_colour_of_the_set_brings_its_negative_one_until_another_is_chosen() {
    let [(_, blue, orange), (_, teal, pink), ..] = DataBar::COLORS;
    let mut bar = DataBar::over(Pos::new(0, 0), Pos::new(4, 0), blue);
    assert_eq!(bar.negative.as_deref(), Some(orange));
    bar.set_color(teal);
    assert_eq!(bar.negative.as_deref(), Some(pink));
    bar.set_color(BLUE);
    assert_eq!(bar.negative, None);
    bar.negative = Some("#aa5500".into());
    bar.set_color(teal);
    assert_eq!(
        (bar.color.as_str(), bar.negative.as_deref()),
        (teal, Some("#aa5500"))
    );
}

#[test]
fn an_end_is_written_in_a_few_words() {
    for (text, end) in [
        ("auto", End::Automatic),
        ("-2.5", End::Number(-2.5)),
        ("10%", End::Percent(10.0)),
        ("percentile 90", End::Percentile(90.0)),
        ("=[.C1]*2", End::Formula("[.C1]*2".into())),
    ] {
        for which in [Which::Shortest, Which::Longest] {
            assert_eq!(End::read(text, which).unwrap(), end);
            assert_eq!(end.words(which), text);
        }
    }
    assert_eq!(End::Extreme.words(Which::Shortest), "smallest");
    assert_eq!(End::Extreme.words(Which::Longest), "largest");
    assert_eq!(End::read("Largest", Which::Longest).unwrap(), End::Extreme);
    for bad in ["", "wide", "largest", "%", "percentile", "=1+("] {
        assert!(End::read(bad, Which::Shortest).is_err(), "{bad:?}");
    }
}

#[test]
fn a_bar_says_what_is_not_as_a_new_one_has_it() {
    assert_eq!(column(5).words(), "A1:A5 #3366cc");
    assert_eq!(
        full().words(),
        "A1:A5 C1:C5 #118844, negative #aa5500, from percentile 5, to =[.$E$1]*2, axis none, \
         axis colour #777777, 10 to 87.5% long, solid, no number"
    );
}

#[test]
fn a_projection_says_everything_about_a_bar() {
    let app = five();
    app.set_bars(0, vec![column(5), full()]).unwrap();
    let text = app.project().text().to_owned();
    assert!(
        text.contains("data-bar A1:A5 color=\"#3366cc\"\n"),
        "{text}"
    );
    let back = App::new();
    back.open_bytes("a.grind", text.as_bytes()).unwrap();
    assert_eq!(back.bars(0).unwrap(), [column(5), full()]);
    let bad = text.replace("#118844", "greenish");
    assert!(App::new().open_bytes("a.grind", bad.as_bytes()).is_err());
}

// --- .ods and .fods ---

const BESIDE: &[u8] = include_bytes!("data/samples/rules-beside-bars.fods");

fn open(bytes: &[u8]) -> App {
    let app = App::new();
    app.open_bytes("bars.fods", bytes).unwrap();
    app
}

fn flat(app: &App) -> String {
    String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
}

/// The lines of `text` that say something of a data bar.
fn said(text: &str) -> Vec<&str> {
    (text.lines())
        .filter(|line| line.contains("data-bar") || line.contains("formatting-entry"))
        .collect()
}

fn yellow(end: Pos, condition: &str) -> Rule {
    let style = CellStyle {
        background: Some("#ffff00".into()),
        ..CellStyle::default()
    };
    Rule::over(Pos::new(0, 0), end, condition, style)
}

#[test]
fn bars_are_saved_and_opened_again() {
    let app = five();
    app.add_sheet("It's 2").unwrap();
    app.set_bars(0, vec![column(5), full()]).unwrap();
    app.set_bars(1, vec![full()]).unwrap();
    for form in [Form::Flat, Form::Package] {
        let back = open(&app.save_bytes(form).unwrap());
        for sheet in 0..2 {
            assert_eq!(back.bars(sheet).unwrap(), app.bars(sheet).unwrap());
        }
    }
}

#[test]
fn a_bar_nobody_changed_is_left_as_the_file_has_it() {
    let app = open(BESIDE);
    assert_eq!(app.bars(0).unwrap(), [column(5)]);
    app.set_cell(0, Pos::new(0, 0), CellValue::Number(9.0))
        .unwrap();
    let was = std::str::from_utf8(BESIDE).unwrap();
    assert_eq!(said(&flat(&app)), said(was));
}

#[test]
fn a_changed_bar_replaces_only_itself() {
    let app = open(BESIDE);
    let rules = app.rules(0).unwrap();
    let wide = DataBar {
        gradient: false,
        ..column(5)
    };
    app.set_bars(0, vec![wide.clone(), full()]).unwrap();
    let text = flat(&app);
    assert_eq!(text.matches("<calcext:data-bar").count(), 2, "{text}");
    assert_eq!(
        text.matches("<calcext:condition ").count(),
        std::str::from_utf8(BESIDE)
            .unwrap()
            .matches("<calcext:condition ")
            .count()
    );
    let back = open(text.as_bytes());
    assert_eq!(back.bars(0).unwrap(), [wide, full()]);
    assert_eq!(back.rules(0).unwrap(), rules);
}

/// LibreOffice reads no `style:map` beside a block, so the first bar takes every sheet's rules there.
#[test]
fn the_first_bar_takes_the_rules_with_it_and_the_last_leaves_no_block() {
    let app = five();
    app.add_sheet("Two").unwrap();
    app.add_rule(1, yellow(Pos::new(2, 0), "[.A1]>1")).unwrap();
    let app = open(flat(&app).as_bytes());
    assert!(!flat(&app).contains("calcext:condition"));
    app.set_bars(0, vec![column(5)]).unwrap();
    let text = flat(&app);
    assert_eq!(text.matches("<calcext:condition ").count(), 1, "{text}");
    let back = open(text.as_bytes());
    assert_eq!(back.rules(1).unwrap(), app.rules(1).unwrap());
    back.remove_bar(0, 0).unwrap();
    back.set_rules(1, Vec::new()).unwrap();
    assert!(!flat(&back).contains("conditional-formats"));
}

#[test]
fn a_bar_that_cannot_be_read_stays_in_the_file() {
    let was = std::str::from_utf8(BESIDE).unwrap();
    let odd = was.replacen(
        "calcext:type=\"auto-minimum\"",
        "calcext:type=\"median\"",
        1,
    );
    assert_ne!(odd, was);
    let app = open(odd.as_bytes());
    assert_eq!(app.bars(0).unwrap(), []);
    app.set_bars(0, vec![full()]).unwrap();
    let text = flat(&app);
    assert!(text.contains("calcext:type=\"median\""), "{text}");
    assert_eq!(open(text.as_bytes()).bars(0).unwrap(), [full()]);
}

/// LibreOffice drops a format on a sheet it does not find.
#[test]
fn a_renamed_sheets_bar_names_it_as_it_is_called_now() {
    let app = open(BESIDE);
    app.rename_sheet(0, "All bars").unwrap();
    let text = flat(&app);
    assert!(
        text.contains("\"'All bars'.A1:'All bars'.A5\"")
            || text.contains("&apos;All bars&apos;.A1"),
        "{text}"
    );
    assert_eq!(open(text.as_bytes()).bars(0).unwrap(), [column(5)]);
}

fn cells(from: (u32, u32), to: (u32, u32)) -> Selection {
    Selection {
        anchor: Pos::new(from.0, from.1),
        active: Pos::new(to.0, to.1),
    }
}

/// The selection's bars as a line, their cells first.
fn bar_line(app: &App, sheet: usize, at: Selection) -> String {
    let choice = BarChoice::at(app, sheet, at).unwrap();
    [choice.cells.clone(), choice.line()].join(" ")
}

#[test]
fn one_line_adds_changes_and_takes_away_a_bar() {
    let app = five();
    let all = cells((4, 0), (0, 0));
    assert_eq!(bar_line(&app, 0, all), "A1:A5 blue");
    assert_eq!(app.bars(0).unwrap(), []);
    set_bar_line(&app, 0, all, "A1:A5 blue").unwrap();
    let blue = DataBar::over(Pos::new(0, 0), Pos::new(4, 0), DataBar::COLORS[0].1);
    assert_eq!(app.bars(0).unwrap(), std::slice::from_ref(&blue));

    // Any cell of it is enough to change it, and its cells need not be said again.
    let inside = cells((2, 0), (2, 0));
    assert_eq!(bar_line(&app, 0, inside), "A1:A5 blue");
    set_bar_line(&app, 0, inside, "Teal, to 90%, solid").unwrap();
    let mut teal = blue;
    teal.set_color(DataBar::COLORS[1].1);
    teal.ends.1 = End::Percent(90.0);
    teal.gradient = false;
    assert_eq!(app.bars(0).unwrap(), std::slice::from_ref(&teal));
    assert_eq!(bar_line(&app, 0, inside), "A1:A5 teal, to 90%, solid");

    // The same line is no change, and nothing to undo.
    set_bar_line(&app, 0, inside, "A1:A5 teal, to 90%, solid").unwrap();
    assert!(app.undo());
    assert_eq!(bar_line(&app, 0, inside), "A1:A5 blue");
    assert!(app.redo());

    // Elsewhere is a second one, in the cells selected when none are said.
    let elsewhere = cells((0, 2), (4, 2));
    set_bar_line(&app, 0, elsewhere, "green").unwrap();
    assert_eq!(bar_line(&app, 0, elsewhere), "C1:C5 green");
    set_bar_line(&app, 0, elsewhere, " ").unwrap();
    assert_eq!(app.bars(0).unwrap(), [teal]);
    set_bar_line(&app, 0, elsewhere, "").unwrap();
    assert_eq!(app.bars(0).unwrap().len(), 1);
}

#[test]
fn a_line_says_everything_about_a_bar() {
    let app = five();
    let at = cells((0, 0), (0, 0));
    let plain = column(5);
    let blue = DataBar::over(Pos::new(0, 0), Pos::new(4, 0), DataBar::COLORS[0].1);
    for bar in [
        full(),
        plain.clone(),
        DataBar {
            negative: None,
            ..blue.clone()
        },
        DataBar {
            negative: Some(DataBar::COLORS[2].1.into()),
            ..blue.clone()
        },
        DataBar {
            lengths: (10.0, 90.0),
            axis: Axis::Middle,
            ..blue.clone()
        },
        DataBar {
            lengths: (10.0, 90.0),
            ..blue.clone()
        },
        DataBar {
            axis: Axis::None,
            ..blue.clone()
        },
        DataBar {
            ends: (
                End::Number(-2.5),
                End::Formula("MAX([.A1];\"a, b\";{1;2})".into()),
            ),
            ..blue.clone()
        },
        DataBar {
            ends: (End::Extreme, End::Extreme),
            ..blue.clone()
        },
    ] {
        app.set_bars(0, vec![bar.clone()]).unwrap();
        let line = bar_line(&app, 0, at);
        app.set_bars(0, vec![plain.clone()]).unwrap();
        set_bar_line(&app, 0, at, &line).unwrap_or_else(|why| panic!("{line}: {why}"));
        assert_eq!(app.bars(0).unwrap(), [bar], "{line}");
    }
    app.set_bars(0, vec![full()]).unwrap();
    assert_eq!(
        bar_line(&app, 0, at),
        "A1:A5 C1:C5 #118844, negative #aa5500, from percentile 5, to =$E$1*2, axis none, \
         axis colour #777777, 10 to 87.5% long, solid, no number"
    );
}

#[test]
fn a_line_with_lengths_alone_is_of_bars_without_an_axis() {
    let app = five();
    let at = cells((0, 0), (4, 0));
    set_bar_line(&app, 0, at, "blue, 20 to 80% long").unwrap();
    let bar = &app.bars(0).unwrap()[0];
    assert_eq!((bar.axis, bar.lengths), (Axis::None, (20.0, 80.0)));
}

#[test]
fn a_line_that_says_no_bar_changes_nothing() {
    let app = five();
    app.add_sheet("Other").unwrap();
    app.set_bars(0, vec![column(5)]).unwrap();
    let at = cells((0, 0), (0, 0));
    for (line, about) in [
        ("A1:A5 bluish", "bluish"),
        ("A1:A5 red", "red"),
        ("Other.A1:A5 blue", "one sheet"),
        ("blue, to largish", "largish"),
        ("blue, to =1+(", "1+("),
        ("blue, axis left", "axis left"),
        ("blue, striped", "striped"),
        ("blue, 90 to 10% long", "shortest"),
        ("blue, negative greenish", "greenish"),
    ] {
        let why = set_bar_line(&app, 0, at, line).unwrap_err().to_string();
        assert!(why.contains(about), "{line}: {why}");
        assert_eq!(app.bars(0).unwrap(), [column(5)], "{line}");
    }
}
