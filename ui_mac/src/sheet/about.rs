// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The top of the inspector (`doc/native-chrome.md` §4.2): what is selected, in words, and what
//! `grind_sheet::inspect` found in it. The controls under it are `tools.rs`'s.

use grind_sheet::inspect::{Fact, Inspection, Subject};
use grind_sheet::nav::Selection;
use grind_sheet::{App, ChartKind, a1};

/// The inspector's heading.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heading {
    pub title: String,
    /// A label and its value, a line each.
    pub facts: Vec<(&'static str, String)>,
    /// Whether what is selected has formatting to set — cells do, a chart does not.
    pub formatted: bool,
}

/// The heading for `seen`, the inspection of `selection`.
pub fn heading(app: &App, selection: Selection, seen: &Inspection) -> Heading {
    let (start, end) = selection.rect();
    let letter = grind_sheet::formula::lex::column_name;
    let title = match seen.subject {
        Subject::Cell => format!("Cell {}", a1::format(None, start)),
        Subject::Range => format!(
            "Cells {}:{}",
            a1::format(None, start),
            a1::format(None, end)
        ),
        Subject::Columns if start.col == end.col => format!("Column {}", letter(start.col)),
        Subject::Columns => format!("Columns {}–{}", letter(start.col), letter(end.col)),
        Subject::Rows if start.row == end.row => format!("Row {}", start.row + 1),
        Subject::Rows => format!("Rows {}–{}", start.row + 1, end.row + 1),
        Subject::Sheet => "Whole Sheet".to_owned(),
        Subject::Chart(_) => "Chart".to_owned(),
    };
    let mut facts = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Size { cols, rows } => facts.push((
                "Size",
                format!("{} × {}", count(*cols, "column"), count(*rows, "row")),
            )),
            Fact::Filled(n) => facts.push(("Filled", app.display_number(*n))),
            Fact::Totals { sum, average } => {
                facts.push(("Sum", app.display_number(*sum)));
                facts.push(("Average", app.display_number(*average)));
            }
            Fact::Formulas(n) => facts.push(("Formulas", n.to_string())),
            Fact::Merged => facts.push(("Merged", "Yes".to_owned())),
            Fact::ChartKind(kind) => facts.push(("Kind", kind_name(*kind).to_owned())),
        }
    }
    Heading {
        title,
        facts,
        formatted: !matches!(seen.subject, Subject::Chart(_)),
    }
}

fn count(n: u32, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// A kind by Insert's name for it.
fn kind_name(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Bar => "Bar Chart",
        ChartKind::Line => "Line Chart",
        ChartKind::Pie => "Pie Chart",
        ChartKind::Area => "Area Chart",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_sheet::{MAX_ROWS, Pos, RecalcMode};

    fn book() -> App {
        let app = App::new();
        for (row, text) in [(0, "Cost"), (1, "3"), (2, "4")] {
            app.enter(0, Pos::new(row, 0), text, RecalcMode::Document)
                .unwrap();
        }
        app
    }

    fn about(app: &App, selection: Selection) -> Heading {
        heading(
            app,
            selection,
            &grind_sheet::inspect::cells(app, 0, selection),
        )
    }

    #[test]
    fn a_range_is_named_sized_and_summed() {
        let app = book();
        let seen = about(
            &app,
            Selection {
                anchor: Pos::new(0, 0),
                active: Pos::new(2, 0),
            },
        );
        assert_eq!(seen.title, "Cells A1:A3");
        assert!(seen.facts.contains(&("Size", "1 column × 3 rows".into())));
        assert!(seen.facts.contains(&("Sum", "7".into())));
        assert!(seen.formatted);
    }

    #[test]
    fn a_cell_has_no_facts_and_columns_are_named_by_their_letters() {
        let app = book();
        let seen = about(&app, Selection::at(Pos::new(1, 0)));
        assert_eq!(seen.title, "Cell A2");
        assert_eq!(seen.facts, []);
        let columns = Selection {
            anchor: Pos::new(0, 1),
            active: Pos::new(MAX_ROWS - 1, 2),
        };
        assert_eq!(about(&app, columns).title, "Columns B–C");
    }

    #[test]
    fn a_chart_has_its_kind_and_nothing_to_format() {
        let app = book();
        let seen = Inspection {
            subject: Subject::Chart(0),
            facts: vec![Fact::ChartKind(ChartKind::Pie)],
            properties: Vec::new(),
            verbs: Vec::new(),
        };
        let heading = heading(&app, Selection::at(Pos::new(0, 0)), &seen);
        assert_eq!(heading.title, "Chart");
        assert_eq!(heading.facts, [("Kind", "Pie Chart".to_owned())]);
        assert!(!heading.formatted);
    }
}
