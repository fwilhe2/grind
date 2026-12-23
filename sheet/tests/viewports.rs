// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Several rectangles read together, as a sheet with frozen panes is drawn: every cell answers as
//! it does in one rectangle over all of them.

use std::sync::Arc;

use grind_sheet::spell::Lexicon;
use grind_sheet::style::CellStyle;
use grind_sheet::view::Overlays;
use grind_sheet::{App, Checkbox, Link, Pos, RecalcMode};

struct Words;

impl Lexicon for Words {
    fn knows(&self, word: &str) -> bool {
        word != "recieved"
    }
    fn suggest(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn language(&self) -> &'static str {
        "en-US"
    }
}

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

/// Something of everything a viewport tells, in the frozen corner, beside it and scrolled to.
fn sample() -> App {
    let app = App::new();
    app.set_lexicon(Some(Arc::new(Words)));
    let typed = [
        (0, 0, "recieved"),
        (0, 5, "1234.5678901234"),
        (5, 0, "7"),
        (6, 6, "=[.A6]*2"),
        (6, 7, "=[.A6]*3"),
        (7, 6, "=[.Z9]"),
        (8, 6, "recieved"),
    ];
    for (row, col, text) in typed {
        app.enter(0, p(row, col), text, RecalcMode::Document)
            .unwrap();
    }
    app.set_name("Rate", "[$Sheet1.$A$6]").unwrap();
    app.set_name("Table", "[$Sheet1.$A$1:.$H$9]").unwrap();
    let bold = CellStyle {
        font_weight: Some("bold".into()),
        ..CellStyle::default()
    };
    app.set_style(0, p(6, 6), p(6, 6), Some(bold)).unwrap();
    app.merge(0, p(0, 1), p(1, 6)).unwrap();
    for (row, linked) in [(5, p(5, 6)), (9, p(9, 9))] {
        let checkbox = Checkbox {
            link: Some(Link {
                sheet: None,
                pos: linked,
            }),
            ..Default::default()
        };
        app.set_checkbox(0, p(row, 7), Some(checkbox)).unwrap();
    }
    app.enter(0, p(5, 6), "TRUE", RecalcMode::Document).unwrap();
    app
}

#[test]
fn a_cell_answers_the_same_in_panes_and_in_one_rectangle() {
    let app = sample();
    let whole = app
        .get_viewport_with(0, 0..12, 0..12, Overlays::ALL)
        .unwrap();
    let panes = app
        .get_viewports(0, &[0..2, 5..12], &[0..1, 5..12], Overlays::ALL)
        .unwrap();
    for (row, col) in (0..2).chain(5..12).flat_map(|row| {
        std::iter::once(0)
            .chain(5..12)
            .map(move |col: u32| (row, col))
    }) {
        let at = format!("row {row}, column {col}");
        assert_eq!(panes.get(row, col), whole.get(row, col), "{at}");
        assert_eq!(panes.text(row, col), whole.text(row, col), "{at}");
        assert_eq!(panes.narrower(row, col), whole.narrower(row, col), "{at}");
        assert_eq!(panes.style(row, col), whole.style(row, col), "{at}");
        assert_eq!(panes.role(row, col), whole.role(row, col), "{at}");
        assert_eq!(panes.name_at(row, col), whole.name_at(row, col), "{at}");
        assert_eq!(panes.merge_at(row, col), whole.merge_at(row, col), "{at}");
        assert_eq!(panes.checkbox(row, col), whole.checkbox(row, col), "{at}");
        assert_eq!(panes.misspelt(row, col), whole.misspelt(row, col), "{at}");
        assert_eq!(panes.findings(row, col), whole.findings(row, col), "{at}");
        assert_eq!(panes.covered(row, col), whole.covered(row, col), "{at}");
    }
    // The document says something in each of these, or the comparison above says nothing.
    assert_eq!(whole.text(6, 6), Some("14"));
    assert_ne!(whole.narrower(0, 5), [] as [std::string::String; 0]);
    assert!(whole.style(6, 6).is_some());
    assert_ne!(whole.role(5, 0), whole.role(6, 6));
    assert_eq!(whole.name_at(5, 0), Some("Rate"));
    assert!(whole.covered(1, 5) && !whole.covered(0, 1) && !whole.covered(6, 6));
    assert_eq!(whole.checkbox(5, 7), Some(true));
    assert_eq!(whole.checkboxes(), [(p(5, 7), true), (p(9, 7), false)]);
    assert_eq!(whole.misspelt(8, 6), std::slice::from_ref(&(0..8)));
    assert_ne!(whole.findings(7, 6), []);

    // Outside every pane there is nothing to say.
    assert_eq!(panes.get(3, 3), None);
    assert_eq!(panes.text(3, 3), None);
    assert_eq!(panes.role(3, 3), None);

    // A name over all four panes is one name.
    let names: Vec<&str> = panes.names().iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names.iter().filter(|name| **name == "Table").count(), 1);
    assert_eq!(names.iter().filter(|name| **name == "Rate").count(), 1);
}

/// A name's anchor is found by its row and its column, not by either.
#[test]
fn a_name_is_at_its_cell_alone() {
    let app = sample();
    let view = app.get_viewport_with(0, 0..12, 0..12, Overlays::NAMES);
    let view = view.unwrap();
    assert_eq!(view.name_at(5, 0), Some("Rate"));
    assert_eq!(view.name_at(5, 9), None);
    assert_eq!(view.name_at(10, 0), None);
}
