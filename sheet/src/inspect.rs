// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a selection is, what is true of it, what can be set on it and what can be done with it
//! (`doc/native-chrome.md` §2). Data, not chrome: each shell picks what to show, where and in what
//! words.

use grind_core::tr;

use crate::format::Toggle;
use crate::nav::Selection;
use crate::summary::clamp;
pub use crate::summary::{Summary, Total, copied, insert_below, summarise};
use crate::{App, ChartKind, MAX_COLS, MAX_ROWS, Pos, a1};

/// What is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Cell,
    Range,
    /// Whole columns, picked by their headers.
    Columns,
    /// Whole rows, picked by their headers.
    Rows,
    /// Every cell of the sheet.
    Sheet,
    /// The chart at this index of the sheet's charts.
    Chart(usize),
}

/// Something true of the selection that a person may want to read without asking.
#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    /// Its size, in columns and rows.
    Size { cols: u32, rows: u32 },
    /// How many of its cells hold anything.
    Filled(f64),
    /// What its numbers add up to, and their average.
    Totals { sum: f64, average: f64 },
    /// How many of its cells hold a formula.
    Formulas(usize),
    /// It is, or lies inside, merged cells.
    Merged,
    /// The chart's kind.
    ChartKind(ChartKind),
}

/// A setting read off the selection: on in every cell, off in every one, or mixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    Off,
    Mixed,
}

/// Something that can be done with the selection. Shells name and place each their own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Cut,
    Copy,
    Paste,
    PasteSpecial,
    ClearContents,
    ClearFormatting,
    FillDown,
    FillRight,
    FormulasToValues,
    SortAscending,
    SortDescending,
    Filter,
    InsertChart,
    FormatAsTable,
    ConditionalFormats,
    Merge,
    Unmerge,
    NameRange,
    InsertRows,
    DeleteRows,
    HideRows,
    ShowRows,
    RowHeight,
    InsertColumns,
    DeleteColumns,
    HideColumns,
    ShowColumns,
    ColumnWidth,
    FitColumns,
    ChartKind(ChartKind),
    EditChart,
    MoveChart,
    DeleteChart,
}

/// Everything [`cells`] or [`chart`] says about a selection.
#[derive(Clone, Debug, PartialEq)]
pub struct Inspection {
    pub subject: Subject,
    pub facts: Vec<Fact>,
    /// Each formatting toggle, read off the selection's own styles.
    pub properties: Vec<(Toggle, State)>,
    /// The verbs that apply, most likely first.
    pub verbs: Vec<Verb>,
}

impl Inspection {
    /// What is selected, by name; `selection` is the one inspected.
    #[must_use]
    pub fn title(&self, selection: Selection) -> String {
        let (start, end) = selection.rect();
        let letter = crate::formula::lex::column_name;
        match self.subject {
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
        }
    }
}

/// How many cells are read one by one for formulas and styles; past it, the active cell speaks
/// for the range, as a header click selects a million rows.
const READ: u64 = 10_000;

/// The inspection of a selection of cells on `sheet`.
#[must_use]
pub fn cells(app: &App, sheet: usize, selection: Selection) -> Inspection {
    let (start, end) = selection.rect();
    let whole_cols = start.row == 0 && end.row == MAX_ROWS - 1;
    let whole_rows = start.col == 0 && end.col == MAX_COLS - 1;
    let subject = match (whole_cols, whole_rows) {
        (true, true) => Subject::Sheet,
        (true, false) => Subject::Columns,
        (false, true) => Subject::Rows,
        _ if start == end => Subject::Cell,
        _ => Subject::Range,
    };
    let merge = app.merge_at(sheet, selection.active).ok().flatten();
    let one = merge.map_or(start == end, |(top, bottom)| (top, bottom) == (start, end));

    let mut facts = Vec::new();
    if !one {
        facts.push(Fact::Size {
            cols: end.col - start.col + 1,
            rows: end.row - start.row + 1,
        });
    }
    let summary = summarise(app, sheet, start, end);
    if let Some(summary) = summary.filter(|_| !one) {
        facts.push(Fact::Filled(summary.count));
        if let Some((sum, average)) = summary.totals {
            facts.push(Fact::Totals { sum, average });
        }
    }
    let read = read_cells(app, sheet, selection);
    let formulas = read
        .iter()
        .filter(|&&pos| app.formula(sheet, pos).is_ok_and(|f| f.is_some()))
        .count();
    if formulas > 0 {
        facts.push(Fact::Formulas(formulas));
    }
    if merge.is_some() {
        facts.push(Fact::Merged);
    }

    let styles: Vec<_> = read
        .iter()
        .map(|&pos| app.style_at(sheet, pos).ok().flatten().unwrap_or_default())
        .collect();
    let properties = Toggle::ALL
        .iter()
        .map(|&toggle| {
            let on = styles.iter().filter(|style| toggle.is_on(style)).count();
            let state = match on {
                0 => State::Off,
                n if n == styles.len() => State::On,
                _ => State::Mixed,
            };
            (toggle, state)
        })
        .collect();

    let numbers = summary.is_some_and(|s| s.totals.is_some());
    let mut verbs = vec![Verb::Cut, Verb::Copy, Verb::Paste, Verb::PasteSpecial];
    match subject {
        Subject::Columns => verbs.extend([
            Verb::InsertColumns,
            Verb::DeleteColumns,
            Verb::HideColumns,
            Verb::ShowColumns,
            Verb::ColumnWidth,
            Verb::FitColumns,
            Verb::SortAscending,
            Verb::SortDescending,
            Verb::Filter,
        ]),
        Subject::Rows => verbs.extend([
            Verb::InsertRows,
            Verb::DeleteRows,
            Verb::HideRows,
            Verb::ShowRows,
            Verb::RowHeight,
        ]),
        Subject::Sheet => verbs.extend([Verb::FitColumns]),
        Subject::Cell | Subject::Range => {
            if !one {
                verbs.extend([Verb::SortAscending, Verb::SortDescending, Verb::Filter]);
                if numbers {
                    verbs.push(Verb::InsertChart);
                }
                verbs.extend([Verb::FillDown, Verb::FillRight]);
            }
            verbs.extend([
                Verb::InsertRows,
                Verb::DeleteRows,
                Verb::InsertColumns,
                Verb::DeleteColumns,
            ]);
        }
        Subject::Chart(_) => {}
    }
    if formulas > 0 {
        verbs.push(Verb::FormulasToValues);
    }
    verbs.extend([Verb::ClearContents, Verb::ClearFormatting]);
    if merge.is_some() {
        verbs.push(Verb::Unmerge);
    } else if matches!(subject, Subject::Range) {
        verbs.push(Verb::Merge);
    }
    if matches!(subject, Subject::Cell | Subject::Range) {
        verbs.extend([
            Verb::FormatAsTable,
            Verb::ConditionalFormats,
            Verb::NameRange,
        ]);
    }
    Inspection {
        subject,
        facts,
        properties,
        verbs,
    }
}

/// The inspection of the chart at `index` on `sheet`, or `None` when there is none.
#[must_use]
pub fn chart(app: &App, sheet: usize, index: usize) -> Option<Inspection> {
    let chart = app.charts(sheet).ok()?.into_iter().nth(index)?;
    let kind = crate::ChartSpec::of(&chart).kind;
    let mut verbs: Vec<Verb> = [
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Pie,
        ChartKind::Area,
    ]
    .into_iter()
    .filter(|&other| other != kind)
    .map(Verb::ChartKind)
    .collect();
    verbs.extend([Verb::EditChart, Verb::MoveChart, Verb::DeleteChart]);
    Some(Inspection {
        subject: Subject::Chart(index),
        facts: vec![Fact::ChartKind(kind)],
        properties: Vec::new(),
        verbs,
    })
}

/// The cells read one by one: the selection cut to what the sheet uses, or the active cell alone
/// when that is more than [`READ`].
fn read_cells(app: &App, sheet: usize, selection: Selection) -> Vec<Pos> {
    let (start, end) = selection.rect();
    let Some((rows, cols)) = app.used_extent(sheet).ok() else {
        return vec![selection.active];
    };
    let Some((start, end)) = clamp(start, end, rows, cols) else {
        return vec![selection.active];
    };
    let count = u64::from(end.row - start.row + 1) * u64::from(end.col - start.col + 1);
    if count > READ {
        return vec![selection.active];
    }
    (start.row..=end.row)
        .flat_map(|row| (start.col..=end.col).map(move |col| Pos::new(row, col)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> App {
        let app = App::new();
        let recalc = crate::RecalcMode::Document;
        for (row, col, text) in [(0, 0, "Item"), (0, 1, "Cost"), (1, 0, "Tea"), (1, 1, "3")] {
            app.enter(0, Pos::new(row, col), text, recalc).unwrap();
        }
        app.enter(0, Pos::new(2, 1), "=[.B2]*2", recalc).unwrap();
        app
    }

    fn range(a: Pos, b: Pos) -> Selection {
        Selection {
            anchor: a,
            active: b,
        }
    }

    #[test]
    fn a_range_of_numbers_offers_a_chart_and_says_what_it_adds_up_to() {
        let app = book();
        let seen = cells(&app, 0, range(Pos::new(0, 0), Pos::new(2, 1)));
        assert_eq!(seen.subject, Subject::Range);
        assert!(seen.facts.contains(&Fact::Size { cols: 2, rows: 3 }));
        assert!(seen.facts.contains(&Fact::Totals {
            sum: 9.0,
            average: 4.5
        }));
        assert!(seen.facts.contains(&Fact::Formulas(1)));
        assert!(seen.verbs.contains(&Verb::InsertChart));
        assert!(seen.verbs.contains(&Verb::FormulasToValues));
        assert!(seen.verbs.contains(&Verb::Merge));
        assert!(
            seen.verbs.iter().position(|v| *v == Verb::SortAscending)
                < seen.verbs.iter().position(|v| *v == Verb::ClearContents)
        );
    }

    #[test]
    fn a_header_click_and_a_corner_click_say_what_they_select() {
        let app = book();
        let (last_row, last_col) = (MAX_ROWS - 1, MAX_COLS - 1);
        for (a, b, subject) in [
            ((0, 1), (last_row, 2), Subject::Columns),
            ((1, 0), (2, last_col), Subject::Rows),
            ((0, 0), (last_row, last_col), Subject::Sheet),
        ] {
            let seen = cells(&app, 0, range(Pos::new(a.0, a.1), Pos::new(b.0, b.1)));
            assert_eq!(seen.subject, subject);
            let (cols, rows) = (b.1 - a.1 + 1, b.0 - a.0 + 1);
            assert_eq!(seen.facts[0], Fact::Size { cols, rows });
        }
    }

    /// As many cells as are read one by one, away from A1; then a row more, and a column more.
    #[test]
    fn formulas_are_counted_up_to_a_number_of_cells() {
        let app = App::new();
        let recalc = crate::RecalcMode::No;
        app.enter(0, Pos::new(5, 5), "=1", recalc).unwrap();
        app.enter(0, Pos::new(300, 300), "end", recalc).unwrap();
        let counted = |rows: u32, cols: u32| {
            let last = Pos::new(1 + rows, 1 + cols);
            cells(&app, 0, range(last, Pos::new(2, 2)))
                .facts
                .contains(&Fact::Formulas(1))
        };
        assert!(counted(100, 100));
        assert!(!counted(101, 100));
        assert!(!counted(100, 101));
    }

    #[test]
    fn one_cell_is_not_sorted_merged_or_charted() {
        let app = book();
        let seen = cells(&app, 0, Selection::at(Pos::new(0, 0)));
        assert_eq!(seen.subject, Subject::Cell);
        assert_eq!(seen.facts, []);
        for verb in [
            Verb::SortAscending,
            Verb::Merge,
            Verb::InsertChart,
            Verb::FormulasToValues,
        ] {
            assert!(!seen.verbs.contains(&verb), "{verb:?}");
        }
    }

    #[test]
    fn a_column_header_offers_the_columns_verbs() {
        let app = book();
        let seen = cells(&app, 0, range(Pos::new(0, 1), Pos::new(MAX_ROWS - 1, 1)));
        assert_eq!(seen.subject, Subject::Columns);
        assert!(seen.verbs.contains(&Verb::HideColumns));
        assert!(!seen.verbs.contains(&Verb::HideRows));
        let seen = cells(&app, 0, range(Pos::new(4, 0), Pos::new(4, MAX_COLS - 1)));
        assert_eq!(seen.subject, Subject::Rows);
        assert!(seen.verbs.contains(&Verb::RowHeight));
    }

    #[test]
    fn a_toggle_on_some_cells_is_mixed() {
        let app = book();
        let bold = Toggle::Bold.set(&crate::style::CellStyle::default(), true);
        app.set_style(0, Pos::new(0, 0), Pos::new(0, 0), bold)
            .unwrap();
        let state = |selection| {
            cells(&app, 0, selection)
                .properties
                .into_iter()
                .find(|(toggle, _)| *toggle == Toggle::Bold)
                .unwrap()
                .1
        };
        assert_eq!(state(Selection::at(Pos::new(0, 0))), State::On);
        assert_eq!(state(range(Pos::new(0, 0), Pos::new(0, 1))), State::Mixed);
        assert_eq!(state(Selection::at(Pos::new(1, 0))), State::Off);
    }

    #[test]
    fn merged_cells_are_one_cell_and_offer_unmerge() {
        let app = book();
        app.merge(0, Pos::new(5, 0), Pos::new(5, 2)).unwrap();
        let seen = cells(&app, 0, range(Pos::new(5, 0), Pos::new(5, 2)));
        assert!(seen.facts.contains(&Fact::Merged));
        assert!(!seen.facts.iter().any(|f| matches!(f, Fact::Size { .. })));
        assert!(seen.verbs.contains(&Verb::Unmerge));
        assert!(!seen.verbs.contains(&Verb::Merge));
    }

    #[test]
    fn a_chart_offers_the_other_kinds_and_its_own_verbs() {
        let app = book();
        let index =
            crate::verbs::insert_chart(&app, 0, Pos::new(0, 0), Pos::new(2, 1), None, |_, _| {
                (0.0, 0.0)
            })
            .unwrap();
        let seen = chart(&app, 0, index).unwrap();
        let Some(Fact::ChartKind(kind)) = seen.facts.first() else {
            panic!("{seen:?}")
        };
        assert!(!seen.verbs.contains(&Verb::ChartKind(*kind)));
        assert_eq!(
            seen.verbs
                .iter()
                .filter(|v| matches!(v, Verb::ChartKind(_)))
                .count(),
            3
        );
        assert!(seen.verbs.contains(&Verb::DeleteChart));
        assert!(chart(&app, 0, index + 1).is_none());
    }
}
