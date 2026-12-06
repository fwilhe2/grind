// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The utility pane (`doc/native-chrome.md` §4.3): the GNOME HIG's pane subordinate to the main
//! view, trailing, overlaying the grid when the window is narrow. It says what is selected and
//! what `grind_sheet::inspect` found in it, as boxed lists. Off at first, toggled from the header
//! bar.

use std::cell::RefCell;

use adw::prelude::*;
use grind_sheet::format::Toggle;
use grind_sheet::inspect::{Fact, Inspection, State, Subject};
use grind_sheet::nav::Selection;
use grind_sheet::{App, ChartKind, a1};
use libadwaita as adw;
use libadwaita::gtk;

/// The pane's words for one inspection: a title, then a group's title and its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub title: String,
    pub groups: Vec<(&'static str, Vec<(&'static str, String)>)>,
}

/// The words for `seen`, the inspection of `selection`.
pub fn words(app: &App, selection: Selection, seen: &Inspection) -> Words {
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
        Subject::Columns => format!("Columns {} to {}", letter(start.col), letter(end.col)),
        Subject::Rows if start.row == end.row => format!("Row {}", start.row + 1),
        Subject::Rows => format!("Rows {} to {}", start.row + 1, end.row + 1),
        Subject::Sheet => "The Whole Sheet".to_owned(),
        Subject::Chart(_) => "Chart".to_owned(),
    };
    let mut contents = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Size { cols, rows } => contents.push((
                "Size",
                format!("{} by {}", count(*cols, "column"), count(*rows, "row")),
            )),
            Fact::Filled(n) => contents.push(("Filled Cells", app.display_number(*n))),
            Fact::Totals { sum, average } => {
                contents.push(("Sum", app.display_number(*sum)));
                contents.push(("Average", app.display_number(*average)));
            }
            Fact::Formulas(n) => contents.push(("Formulas", n.to_string())),
            Fact::Merged => contents.push(("Merged", "Yes".to_owned())),
            Fact::ChartKind(kind) => contents.push(("Kind", kind_name(*kind).to_owned())),
        }
    }
    let formatting: Vec<(&'static str, String)> = seen
        .properties
        .iter()
        .map(|(toggle, state)| {
            let value = match state {
                State::On => "On",
                State::Off => "Off",
                State::Mixed => "Some Cells",
            };
            (toggle_name(*toggle), value.to_owned())
        })
        .collect();
    let mut groups = Vec::new();
    if !contents.is_empty() {
        groups.push(("Contents", contents));
    }
    if !formatting.is_empty() {
        groups.push(("Formatting", formatting));
    }
    Words { title, groups }
}

fn count(n: u32, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

fn kind_name(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Bar => "Bar",
        ChartKind::Line => "Line",
        ChartKind::Pie => "Pie",
        ChartKind::Area => "Area",
    }
}

/// A toggle by the format bar's tooltip for it.
fn toggle_name(toggle: Toggle) -> &'static str {
    match toggle {
        Toggle::Bold => "Bold",
        Toggle::Italic => "Italic",
        Toggle::Underline => "Underline",
        Toggle::Strike => "Strikethrough",
        Toggle::Wrap => "Wrap Text",
        Toggle::AlignStart => "Align Left",
        Toggle::AlignCenter => "Center",
        Toggle::AlignEnd => "Align Right",
    }
}

/// The pane's widgets.
pub struct Utility {
    pub widget: gtk::ScrolledWindow,
    page: adw::PreferencesPage,
    groups: RefCell<Vec<adw::PreferencesGroup>>,
}

impl Utility {
    pub fn new() -> Self {
        let page = adw::PreferencesPage::new();
        let widget = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(280)
            .child(&page)
            .build();
        Self {
            widget,
            page,
            groups: RefCell::new(Vec::new()),
        }
    }

    /// Say what the selection is: a chart's when one is selected, else the cells'.
    pub fn show(&self, app: &App, sheet: usize, selection: Selection, chart: Option<usize>) {
        let seen = chart
            .and_then(|index| grind_sheet::inspect::chart(app, sheet, index))
            .unwrap_or_else(|| grind_sheet::inspect::cells(app, sheet, selection));
        let said = words(app, selection, &seen);
        for group in self.groups.borrow_mut().drain(..) {
            self.page.remove(&group);
        }
        let mut made = Vec::new();
        let heading = adw::PreferencesGroup::builder().title(&said.title).build();
        self.page.add(&heading);
        made.push(heading);
        for (title, rows) in said.groups {
            let group = adw::PreferencesGroup::builder().title(title).build();
            for (label, value) in rows {
                let row = adw::ActionRow::builder()
                    .title(label)
                    .subtitle(&value)
                    .subtitle_selectable(true)
                    .build();
                row.add_css_class("property");
                group.add(&row);
            }
            self.page.add(&group);
            made.push(group);
        }
        *self.groups.borrow_mut() = made;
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

    fn said(app: &App, selection: Selection) -> Words {
        words(
            app,
            selection,
            &grind_sheet::inspect::cells(app, 0, selection),
        )
    }

    #[test]
    fn a_range_is_named_sized_summed_and_its_formatting_listed() {
        let app = book();
        let words = said(
            &app,
            Selection {
                anchor: Pos::new(0, 0),
                active: Pos::new(2, 0),
            },
        );
        assert_eq!(words.title, "Cells A1:A3");
        let (title, contents) = &words.groups[0];
        assert_eq!(*title, "Contents");
        assert!(contents.contains(&("Size", "1 column by 3 rows".into())));
        assert!(contents.contains(&("Sum", "7".into())));
        assert_eq!(words.groups[1].0, "Formatting");
        assert!(words.groups[1].1.contains(&("Bold", "Off".into())));
    }

    #[test]
    fn a_cell_has_only_its_formatting_and_columns_are_named_by_letter() {
        let app = book();
        let words = said(&app, Selection::at(Pos::new(1, 0)));
        assert_eq!(words.title, "Cell A2");
        assert_eq!(words.groups.len(), 1);
        let columns = Selection {
            anchor: Pos::new(0, 1),
            active: Pos::new(MAX_ROWS - 1, 2),
        };
        assert_eq!(said(&app, columns).title, "Columns B to C");
    }
}
