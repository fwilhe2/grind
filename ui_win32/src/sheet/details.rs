// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the Details pane says over cells or a chart (`doc/native-chrome.md` §4.1): the
//! selection's inspection as `crate::details`'s rows.

use grind_core::{tr, tr_n};
use grind_sheet::a1;
use grind_sheet::format::Toggle;
use grind_sheet::inspect::{Fact, Inspection, State, Subject};
use grind_sheet::nav::Selection;
use grind_sheet::{App, ChartKind};

use crate::details::Row;

/// The pane for `seen`, the inspection of `selection` on the sheet named `sheet`.
pub fn rows(app: &App, sheet: &str, selection: Selection, seen: &Inspection) -> Vec<Row> {
    let (start, end) = selection.rect();
    let cols = || {
        let letter = grind_sheet::formula::lex::column_name;
        if start.col == end.col {
            tr!("Column {column}", column = letter(start.col))
        } else {
            tr!(
                "Columns {first} to {last}",
                first = letter(start.col),
                last = letter(end.col)
            )
        }
    };
    let rows_title = || {
        if start.row == end.row {
            tr!("Row {row}", row = start.row + 1)
        } else {
            tr!(
                "Rows {first} to {last}",
                first = start.row + 1,
                last = end.row + 1
            )
        }
    };
    let title = match seen.subject {
        Subject::Cell => tr!("Cell {cell}", cell = a1::format(None, start)),
        Subject::Range => tr!(
            "Cells {start}:{end}",
            start = a1::format(None, start),
            end = a1::format(None, end)
        ),
        Subject::Columns => cols(),
        Subject::Rows => rows_title(),
        Subject::Sheet => tr!("All of {sheet}", sheet = sheet),
        Subject::Chart(_) => tr!("Chart").to_owned(),
    };
    let mut out = vec![Row::Title(title)];
    let mut facts = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Size { cols, rows } => facts.push(Row::Field(
                tr!("Size"),
                tr!(
                    "{columns} by {rows}",
                    columns = tr_n!("{count} column", "{count} columns", *cols as usize),
                    rows = tr_n!("{count} row", "{count} rows", *rows as usize)
                ),
            )),
            Fact::Filled(n) => facts.push(Row::Field(tr!("Filled cells"), app.display_number(*n))),
            Fact::Totals { sum, average } => {
                facts.push(Row::Field(tr!("Sum"), app.display_number(*sum)));
                facts.push(Row::Field(tr!("Average"), app.display_number(*average)));
            }
            Fact::Formulas(n) => facts.push(Row::Field(tr!("Formulas"), n.to_string())),
            Fact::Merged => facts.push(Row::Field(tr!("Merged"), tr!("Yes").to_owned())),
            Fact::ChartKind(kind) => {
                facts.push(Row::Field(tr!("Kind"), kind_name(*kind).to_owned()));
            }
        }
    }
    if !facts.is_empty() {
        out.push(Row::Section(tr!("Contents")));
        out.extend(facts);
    }
    if !seen.properties.is_empty() {
        out.push(Row::Section(tr!("Formatting")));
        for (toggle, state) in &seen.properties {
            let value = match state {
                State::On => tr!("Yes"),
                State::Off => tr!("No"),
                State::Mixed => tr!("Some cells"),
            };
            out.push(Row::Field(toggle_name(*toggle), value.to_owned()));
        }
    }
    out
}

fn kind_name(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Bar => tr!("Bar chart"),
        ChartKind::Line => tr!("Line chart"),
        ChartKind::Pie => tr!("Pie chart"),
        ChartKind::Area => tr!("Area chart"),
    }
}

/// A toggle by the Format menu's name for it.
fn toggle_name(toggle: Toggle) -> &'static str {
    match toggle {
        Toggle::Bold => tr!("Bold"),
        Toggle::Italic => tr!("Italic"),
        Toggle::Underline => tr!("Underline"),
        Toggle::Strike => tr!("Strikethrough"),
        Toggle::Wrap => tr!("Wrap text"),
        Toggle::AlignStart => tr!("Align left"),
        Toggle::AlignCenter => tr!("Centre"),
        Toggle::AlignEnd => tr!("Align right"),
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

    fn pane(app: &App, selection: Selection) -> Vec<Row> {
        let seen = grind_sheet::inspect::cells(app, 0, selection);
        rows(app, "Sheet1", selection, &seen)
    }

    #[test]
    fn a_range_is_named_sized_and_summed() {
        let app = book();
        let selection = Selection {
            anchor: Pos::new(0, 0),
            active: Pos::new(2, 0),
        };
        let rows = pane(&app, selection);
        assert_eq!(rows[0], Row::Title("Cells A1:A3".into()));
        assert_eq!(rows[1], Row::Section("Contents"));
        assert!(rows.contains(&Row::Field("Size", "1 column by 3 rows".into())));
        assert!(rows.contains(&Row::Field("Sum", "7".into())));
        assert!(rows.contains(&Row::Field("Bold", "No".into())));
    }

    #[test]
    fn one_cell_has_no_contents_section_and_a_column_is_named_by_its_letter() {
        let app = book();
        let rows = pane(&app, Selection::at(Pos::new(1, 0)));
        assert_eq!(rows[0], Row::Title("Cell A2".into()));
        assert_eq!(rows[1], Row::Section("Formatting"));
        let column = Selection {
            anchor: Pos::new(0, 1),
            active: Pos::new(MAX_ROWS - 1, 2),
        };
        assert_eq!(pane(&app, column)[0], Row::Title("Columns B to C".into()));
    }

    #[test]
    fn a_toggle_on_some_cells_says_so() {
        let app = book();
        let bold = Toggle::Bold.set(&grind_sheet::style::CellStyle::default(), true);
        app.set_style(0, Pos::new(0, 0), Pos::new(0, 0), bold)
            .unwrap();
        let selection = Selection {
            anchor: Pos::new(0, 0),
            active: Pos::new(1, 0),
        };
        assert!(pane(&app, selection).contains(&Row::Field("Bold", "Some cells".into())));
    }
}
