// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The top of the inspector (`doc/native-chrome.md` §4.2): what is selected, in words, and what
//! `grind_sheet::inspect` found in it. The controls under it are `tools.rs`'s.

use grind_core::{tr, tr_n};
use grind_sheet::inspect::{Fact, Inspection, Subject};
use grind_sheet::nav::Selection;
use grind_sheet::{App, ChartKind, a1};

use crate::tools::Heading;

/// The heading for `seen`, the inspection of `selection`.
pub fn heading(app: &App, selection: Selection, seen: &Inspection) -> Heading {
    let (start, end) = selection.rect();
    let letter = grind_sheet::formula::lex::column_name;
    let title = match seen.subject {
        Subject::Cell => tr!("Cell {cell}", cell = a1::format(None, start)),
        Subject::Range => tr!(
            "Cells {start}:{end}",
            start = a1::format(None, start),
            end = a1::format(None, end)
        ),
        Subject::Columns if start.col == end.col => {
            tr!("Column {column}", column = letter(start.col))
        }
        Subject::Columns => tr!(
            "Columns {first} to {last}",
            first = letter(start.col),
            last = letter(end.col)
        ),
        Subject::Rows if start.row == end.row => tr!("Row {row}", row = start.row + 1),
        Subject::Rows => tr!(
            "Rows {first} to {last}",
            first = start.row + 1,
            last = end.row + 1
        ),
        Subject::Sheet => tr!("Whole Sheet").to_owned(),
        Subject::Chart(_) => tr!("Chart").to_owned(),
    };
    let mut facts = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Size { cols, rows } => facts.push((
                tr!("Size"),
                format!(
                    "{} × {}",
                    tr_n!("{count} column", "{count} columns", *cols as usize),
                    tr_n!("{count} row", "{count} rows", *rows as usize)
                ),
            )),
            Fact::Filled(n) => facts.push((tr!("Filled"), app.display_number(*n))),
            Fact::Totals { sum, average } => {
                facts.push((tr!("Sum"), app.display_number(*sum)));
                facts.push((tr!("Average"), app.display_number(*average)));
            }
            Fact::Formulas(n) => facts.push((tr!("Formulas"), n.to_string())),
            Fact::Merged => facts.push((tr!("Merged"), tr!("Yes").to_owned())),
            Fact::ChartKind(kind) => facts.push((tr!("Kind"), kind_name(*kind).to_owned())),
        }
    }
    Heading {
        title,
        facts,
        formatted: !matches!(seen.subject, Subject::Chart(_)),
    }
}

/// A kind by Insert's name for it.
fn kind_name(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Bar => tr!("Bar Chart"),
        ChartKind::Line => tr!("Line Chart"),
        ChartKind::Pie => tr!("Pie Chart"),
        ChartKind::Area => tr!("Area Chart"),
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
        assert_eq!(about(&app, columns).title, "Columns B to C");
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
