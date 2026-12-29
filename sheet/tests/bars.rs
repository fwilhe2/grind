// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Data bars through `App` (`grind_sheet::DataBar`): what a window is handed for each cell, and what
//! editing the sheet does to them.

use grind_sheet::{App, BarAxis as Axis, BarEnd as End, BarSide as Which, CellValue, DataBar, Pos};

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
fn a_bar_alone_has_no_number_drawn() {
    let app = five();
    let alone = DataBar {
        show_value: false,
        ..column(5)
    };
    app.set_bars(0, vec![alone]).unwrap();
    let view = app.get_viewport(0, 0..1, 0..1).unwrap();
    assert_eq!(view.text(0, 0), Some(""));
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
