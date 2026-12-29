// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a selection means when bars are made from it (`grind_sheet::BarChoice`): which columns, and
//! one change to all of their bars.

use grind_sheet::nav::Selection;
use grind_sheet::{
    App, BarChoice, BarEnd as End, BarSide as Which, DataBar, MAX_COLS, MAX_ROWS, Pos, RecalcMode,
    TableOptions, validation,
};

/// A sheet typed in, `|` between cells, from A1.
fn sheet(rows: &[&str]) -> App {
    let app = App::new();
    for (row, line) in rows.iter().enumerate() {
        for (col, text) in line.split('|').enumerate() {
            let text = text.trim();
            if !text.is_empty() {
                let pos = Pos::new(row as u32, col as u32);
                app.enter(0, pos, text, RecalcMode::Document).unwrap();
            }
        }
    }
    app
}

fn table() -> App {
    sheet(&[
        "Item  | Price | Sold | Date",
        "Tea   | 4     | 30   | 2026-01-05",
        "Milk  | 2     | 80   | 2026-01-06",
        "Bread | 3     | 55   | 2026-01-07",
        "Total | =SUM([.B2:.B4]) | =SUM([.C2:.C4]) |",
    ])
}

fn at(range: &str) -> Selection {
    let (_, (anchor, active)) = validation::cells_of(&App::new(), 0, range).unwrap();
    Selection { anchor, active }
}

fn cells(app: &App, range: &str) -> String {
    BarChoice::at(app, 0, at(range)).unwrap().cells
}

/// The cells of each bar, in the sheet's order.
fn bars(app: &App) -> Vec<String> {
    let words = |bar: &DataBar| bar.words().split(" #").next().unwrap().to_owned();
    app.bars(0).unwrap().iter().map(words).collect()
}

#[test]
fn one_cell_of_a_table_is_its_whole_column_without_heading_and_totals() {
    let app = table();
    for cell in ["B1", "B2", "B3", "B5"] {
        assert_eq!(cells(&app, cell), "B2:B4", "{cell}");
    }
    let options = TableOptions {
        header: true,
        ..Default::default()
    };
    app.format_table(0, Pos::new(0, 0), Pos::new(3, 3), options)
        .unwrap();
    assert_eq!(cells(&app, "C3"), "C2:C4");
    assert_eq!(cells(&app, "C5"), "C2:C4");
}

#[test]
fn each_selected_column_with_numbers_gets_its_own() {
    let app = table();
    for range in ["A1:D5", "B2:C4", "B1:C5", "A3:D3", "B1:C1"] {
        assert_eq!(cells(&app, range), "B2:B4 C2:C4", "{range}");
    }
    assert_eq!(
        cells(&app, "B2:B3"),
        "B2:B3",
        "a part that was selected stays a part"
    );
    assert_eq!(
        cells(&app, "D2:D4"),
        "D2:D4",
        "dates when only they are asked for"
    );
}

#[test]
fn a_whole_column_or_row_is_what_the_table_has_there() {
    let app = sheet(&[
        "Takings of the shop",
        "",
        "Year | 2024 | 2025",
        "Tea  | 5    | 7",
        "Milk | 8    | 2",
    ]);
    let column = |from, to| Selection {
        anchor: Pos::new(MAX_ROWS - 1, from),
        active: Pos::new(0, to),
    };
    let choice = |selection| BarChoice::at(&app, 0, selection).unwrap().cells;
    assert_eq!(choice(column(1, 1)), "B4:B5");
    assert_eq!(choice(column(0, 2)), "B4:B5 C4:C5");
    let row = Selection {
        anchor: Pos::new(3, MAX_COLS - 1),
        active: Pos::new(3, 0),
    };
    assert_eq!(choice(row), "B4:B5 C4:C5");
}

#[test]
fn numbers_that_count_the_rows_are_not_measured() {
    let app = sheet(&["No | Sold", "1 | 30", "2 | 80", "3 | 55"]);
    assert_eq!(cells(&app, "A1:B4"), "B2:B4");
    assert_eq!(cells(&app, "A2"), "A2:A4");
}

#[test]
fn a_running_total_is_no_totals_row_and_two_rows_of_totals_are() {
    let app = sheet(&["1", "2", "=SUM([.A1:.A2])", "=SUM([.A2:.A3])"]);
    assert_eq!(cells(&app, "A1"), "A1:A4");
    let app = sheet(&["5", "2", "4", "=SUM([.A1:.A3])", "=AVERAGE([.A1:.A3])"]);
    assert_eq!(cells(&app, "A1"), "A1:A3");
}

#[test]
fn cells_without_numbers_are_taken_as_selected() {
    let app = table();
    for range in ["F9", "F2:G4", "A2"] {
        let choice = BarChoice::at(&app, 0, at(range)).unwrap();
        assert_eq!((choice.cells.as_str(), choice.numbers), (range, false));
    }
    assert!(BarChoice::at(&app, 0, at("B2")).unwrap().numbers);
}

#[test]
fn one_change_makes_every_columns_bars_and_changes_them_all() {
    let app = table();
    let choice = BarChoice::at(&app, 0, at("A1:D5")).unwrap();
    assert!(!choice.there);
    assert_eq!((choice.columns, choice.together), (2, false));
    assert_eq!(app.bars(0).unwrap(), []);
    choice.change(&app, |bar| bar.set_color("#2f9e8f")).unwrap();
    assert_eq!(bars(&app), ["B2:B4", "C2:C4"]);
    assert!(
        app.bars(0)
            .unwrap()
            .iter()
            .all(|bar| bar.color == "#2f9e8f")
    );

    // What they do not have in common stays.
    let one = BarChoice::at(&app, 0, at("C3")).unwrap();
    assert!(one.there);
    one.change(&app, |bar| bar.gradient = false).unwrap();
    choice.change(&app, |bar| bar.show_value = false).unwrap();
    let now = app.bars(0).unwrap();
    assert_eq!([now[0].gradient, now[1].gradient], [true, false]);
    assert!(now.iter().all(|bar| !bar.show_value));

    choice.remove(&app).unwrap();
    assert_eq!(app.bars(0).unwrap(), []);
    app.undo();
    assert_eq!(app.bars(0).unwrap(), now, "one step");
}

#[test]
fn a_column_without_bars_gets_what_the_others_have() {
    let app = table();
    let one = BarChoice::at(&app, 0, at("B2")).unwrap();
    one.change(&app, |bar| bar.gradient = false).unwrap();
    let both = BarChoice::at(&app, 0, at("B2:C4")).unwrap();
    assert_eq!(both.cells, "B2:B4 C2:C4");
    both.change(&app, |bar| bar.set_color("#6aa84f")).unwrap();
    assert_eq!(bars(&app), ["B2:B4", "C2:C4"]);
    assert!(
        app.bars(0)
            .unwrap()
            .iter()
            .all(|bar| !bar.gradient && bar.color == "#6aa84f")
    );
}

#[test]
fn columns_are_measured_together_and_apart_again() {
    let app = table();
    let choice = BarChoice::at(&app, 0, at("B2:C4")).unwrap();
    choice.together(&app, true).unwrap();
    assert_eq!(bars(&app), ["B2:C4"]);
    let now = BarChoice::at(&app, 0, at("B3")).unwrap();
    assert_eq!((now.columns, now.together), (2, true));
    now.together(&app, false).unwrap();
    assert_eq!(bars(&app), ["B2:B4", "C2:C4"]);
    app.undo();
    assert_eq!(bars(&app), ["B2:C4"]);
}

#[test]
fn other_cells_are_given_by_name() {
    let app = table();
    let choice = BarChoice::at(&app, 0, at("B2")).unwrap();
    choice.change(&app, |_| {}).unwrap();
    choice.over(&app, "B2:B3 C2:C3").unwrap();
    assert_eq!(bars(&app), ["B2:B3 C2:C3"]);
    let why = choice.over(&app, "nowhere at all").unwrap_err().to_string();
    assert!(why.contains("nowhere"), "{why}");
    assert_eq!(bars(&app), ["B2:B3 C2:C3"]);
}

#[test]
fn what_cannot_be_drawn_changes_nothing() {
    let app = table();
    let choice = BarChoice::at(&app, 0, at("B2:C4")).unwrap();
    assert!(
        choice
            .change(&app, |bar| bar.color = "blueish".into())
            .is_err()
    );
    assert_eq!(app.bars(0).unwrap(), []);
}

#[test]
fn an_end_is_chosen_from_a_list_and_a_field() {
    let app = table();
    for which in [Which::Shortest, Which::Longest] {
        for kind in 0..End::kinds(which).len() {
            let Some(end) = End::first(kind, which) else {
                assert_eq!(
                    End::Formula(String::new()).kind(),
                    kind,
                    "only a formula is typed first"
                );
                continue;
            };
            assert_eq!(end.kind(), kind);
            let again = End::typed(kind, &end.value(), which);
            assert_eq!(again.unwrap(), end);
        }
    }
    let end = |text: &str| End::typed(5, text, Which::Longest);
    let formula = end("=$D$1*2").unwrap();
    assert_eq!(
        (&formula, formula.value().as_str()),
        (&End::Formula("[.$D$1]*2".into()), "=$D$1*2")
    );
    assert_eq!(end("$D$1*2").unwrap(), formula, "the sign may be left out");
    assert!(end("").is_err());
    assert!(End::typed(3, "120", Which::Longest).is_err());
    assert_eq!(
        End::typed(2, " 7.5 ", Which::Longest).unwrap(),
        End::Number(7.5)
    );
    let choice = BarChoice::at(&app, 0, at("B2")).unwrap();
    choice
        .change(&app, |bar| bar.ends.1 = formula.clone())
        .unwrap();
    assert_eq!(choice.again(&app).unwrap().look.ends.1.kind(), 5);
}

#[test]
fn a_sample_shows_the_colour_and_its_negative_one() {
    let bar = DataBar::over(Pos::new(0, 0), Pos::new(1, 0), "#4a86c8");
    let [long, short, negative] = bar.sample("#2f9e8f");
    assert_eq!(
        (long.color.as_str(), short.color.as_str()),
        ("#2f9e8f", "#2f9e8f")
    );
    assert_eq!(negative.color, "#c8649b");
    assert!(long.to > short.to && short.to > short.from && negative.to < negative.from);
    let [.., same] = bar.sample("#123456");
    assert_eq!(same.color, "#123456");
}

#[test]
fn a_long_table_is_found_at_once() {
    let app = App::new();
    let rows: Vec<Vec<String>> = (0..50_000)
        .map(|n| vec![format!("n{n}"), (n % 7).to_string()])
        .collect();
    app.enter_range(0, Pos::new(0, 0), &rows, RecalcMode::No)
        .unwrap();
    let started = std::time::Instant::now();
    assert_eq!(cells(&app, "B20000"), "B1:B50000");
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
}
