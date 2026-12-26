// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The utility pane (`doc/native-chrome.md` §4.3): the GNOME HIG's pane subordinate to the main
//! view, trailing, overlaying the grid when the window is narrow. It says what is selected and
//! what `grind_sheet::inspect` found in it, as boxed lists. Off at first, toggled from the header
//! bar.

use grind_core::{tr, tr_n};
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
        Subject::Sheet => tr!("The Whole Sheet").to_owned(),
        Subject::Chart(_) => tr!("Chart").to_owned(),
    };
    let mut contents = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Size { cols, rows } => contents.push((
                tr!("Size"),
                tr!(
                    "{columns} by {rows}",
                    columns = tr_n!("{count} column", "{count} columns", *cols as usize),
                    rows = tr_n!("{count} row", "{count} rows", *rows as usize)
                ),
            )),
            Fact::Filled(n) => contents.push((tr!("Filled Cells"), app.display_number(*n))),
            Fact::Totals { sum, average } => {
                contents.push((tr!("Sum"), app.display_number(*sum)));
                contents.push((tr!("Average"), app.display_number(*average)));
            }
            Fact::Formulas(n) => contents.push((tr!("Formulas"), n.to_string())),
            Fact::Merged => contents.push((tr!("Merged"), tr!("Yes").to_owned())),
            Fact::ChartKind(kind) => contents.push((tr!("Kind"), kind_name(*kind).to_owned())),
        }
    }
    let formatting: Vec<(&'static str, String)> = seen
        .properties
        .iter()
        .map(|(toggle, state)| {
            let value = match state {
                State::On => tr!("On"),
                State::Off => tr!("Off"),
                State::Mixed => tr!("Some Cells"),
            };
            (toggle_name(*toggle), value.to_owned())
        })
        .collect();
    let mut groups = Vec::new();
    if !contents.is_empty() {
        groups.push((tr!("Contents"), contents));
    }
    if !formatting.is_empty() {
        groups.push((tr!("Formatting"), formatting));
    }
    Words { title, groups }
}

fn kind_name(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Bar => tr!("Bar"),
        ChartKind::Line => tr!("Line"),
        ChartKind::Pie => tr!("Pie"),
        ChartKind::Area => tr!("Area"),
    }
}

/// A toggle by the format bar's tooltip for it.
fn toggle_name(toggle: Toggle) -> &'static str {
    match toggle {
        Toggle::Bold => tr!("Bold"),
        Toggle::Italic => tr!("Italic"),
        Toggle::Underline => tr!("Underline"),
        Toggle::Strike => tr!("Strikethrough"),
        Toggle::Wrap => tr!("Wrap Text"),
        Toggle::AlignStart => tr!("Align Left"),
        Toggle::AlignCenter => tr!("Center"),
        Toggle::AlignEnd => tr!("Align Right"),
    }
}

/// One entry of a trace as the pane lists it: its place, what it shows or why it is there, the
/// cell choosing it goes to, and the next level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceRow {
    pub title: String,
    pub subtitle: String,
    pub go: Option<(usize, grind_sheet::Pos)>,
    pub next: Vec<TraceRow>,
}

/// The trace's groups: *Reads*, *Read By*, and why the answer may be incomplete, when it may,
/// each line under the one before it at a lesser depth.
pub fn trace_words(
    app: &App,
    found: &grind_sheet::graph::Dependencies,
) -> Vec<(&'static str, Vec<TraceRow>)> {
    use grind_sheet::graph::{Listed, Section};
    let lines = found.lines(app).unwrap_or_default();
    let mut groups = Vec::new();
    for (section, title) in [
        (Section::Reads, tr!("Reads")),
        (Section::ReadBy, tr!("Read By")),
        (Section::Incomplete, tr!("Possibly Incomplete")),
    ] {
        let mut rows: Vec<TraceRow> = Vec::new();
        for line in lines.iter().filter(|line| line.section == section) {
            let (title, subtitle) = match &line.listed {
                Listed::Cell(shown) if shown.is_empty() => {
                    (line.place.clone(), tr!("Empty").to_owned())
                }
                Listed::Cell(shown) => (line.place.clone(), shown.clone()),
                Listed::Range => (line.place.clone(), "A range".to_owned()),
                Listed::Cycle => (line.place.clone(), tr!("Closes a cycle").to_owned()),
                Listed::Broken => (line.place.clone(), tr!("Refers to nothing").to_owned()),
                Listed::Rule(rule) => (
                    tr!("Conditional Format {number}", number = rule.number + 1),
                    line.place.clone(),
                ),
                Listed::Validation(rule) => (
                    tr!("Validation {number}", number = rule.number + 1),
                    line.place.clone(),
                ),
                Listed::Chart(chart) => (
                    tr!("Chart {number}", number = chart.number + 1),
                    line.place.clone(),
                ),
                Listed::Reason => (line.place.clone(), String::new()),
            };
            let row = TraceRow {
                title,
                subtitle,
                go: line.go.map(|at| (at.sheet, at.pos)),
                next: Vec::new(),
            };
            under_last(&mut rows, line.depth, row);
        }
        if section != Section::Incomplete || !rows.is_empty() {
            groups.push((title, rows));
        }
    }
    groups
}

/// Put `row` `depth` levels down, under the last row of each level.
fn under_last(rows: &mut Vec<TraceRow>, depth: usize, row: TraceRow) {
    match rows.last_mut() {
        Some(last) if depth > 0 => under_last(&mut last.next, depth - 1, row),
        _ => rows.push(row),
    }
}

/// A trace row as a widget: an expander when it has a next level, with a button that goes to
/// its cell, else a row that goes there when activated.
fn trace_row(row: &TraceRow, go: &std::rc::Rc<dyn Fn(usize, grind_sheet::Pos)>) -> gtk::Widget {
    let jump = |button: &gtk::Button| {
        if let Some((sheet, pos)) = row.go {
            let go = go.clone();
            button.connect_clicked(move |_| go(sheet, pos));
        }
    };
    if row.next.is_empty() {
        let widget = adw::ActionRow::builder()
            .title(&row.title)
            .subtitle(&row.subtitle)
            .activatable(row.go.is_some())
            .build();
        if let Some((sheet, pos)) = row.go {
            let go = go.clone();
            widget.connect_activated(move |_| go(sheet, pos));
        }
        return widget.upcast();
    }
    let widget = adw::ExpanderRow::builder()
        .title(&row.title)
        .subtitle(&row.subtitle)
        .build();
    let button = gtk::Button::builder()
        .icon_name("go-jump-symbolic")
        .tooltip_text(tr!("Go to This Cell"))
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    jump(&button);
    widget.add_suffix(&button);
    for next in &row.next {
        widget.add_row(&trace_row(next, go));
    }
    widget.upcast()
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

    /// Say what the selection is: a chart's when one is selected, else the cells'. With a trace,
    /// its groups come first, each row going to its cell through `go`.
    pub fn show(
        &self,
        app: &App,
        sheet: usize,
        selection: Selection,
        chart: Option<usize>,
        trace: Option<(&grind_sheet::graph::Dependencies, String)>,
        go: &std::rc::Rc<dyn Fn(usize, grind_sheet::Pos)>,
    ) {
        let seen = chart
            .and_then(|index| grind_sheet::inspect::chart(app, sheet, index))
            .unwrap_or_else(|| grind_sheet::inspect::cells(app, sheet, selection));
        let said = words(app, selection, &seen);
        for group in self.groups.borrow_mut().drain(..) {
            self.page.remove(&group);
        }
        let mut made = Vec::new();
        if let Some((found, traced)) = trace {
            for (title, rows) in trace_words(app, found) {
                let description = if title == tr!("Reads") {
                    tr!("What {cell} takes its value from", cell = traced)
                } else if title == tr!("Read By") {
                    tr!("What changes when {cell} does", cell = traced)
                } else {
                    String::new()
                };
                let group = adw::PreferencesGroup::builder()
                    .title(title)
                    .description(description)
                    .build();
                if rows.is_empty() {
                    group.add(&adw::ActionRow::builder().title(tr!("Nothing")).build());
                }
                for row in &rows {
                    group.add(&trace_row(row, go));
                }
                self.page.add(&group);
                made.push(group);
            }
        }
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

    /// A trace lists what the cell reads and what reads it with what each shows, the next level
    /// under each entry, what refers to nothing, and the rules reading it.
    #[test]
    fn a_trace_lists_both_ways_with_values_and_the_next_level() {
        let app = book();
        for (row, col, text) in [(3, 0, "=SUM([.A2:.A3])"), (3, 1, "=[.A4]+[Nope.A1]")] {
            app.enter(0, Pos::new(row, col), text, RecalcMode::Document)
                .unwrap();
        }
        let found = app.dependencies(0, Pos::new(3, 0), 3).unwrap();
        let groups = trace_words(&app, &found);
        let (reads, range) = (&groups[0], &groups[0].1[0]);
        assert_eq!(reads.0, "Reads");
        assert_eq!(
            (range.title.as_str(), range.subtitle.as_str()),
            ("Sheet1.A2:A3", "A range")
        );
        assert_eq!(range.go, Some((0, Pos::new(1, 0))));
        assert_eq!(range.next, []);
        let (read_by, reader) = (&groups[1], &groups[1].1[0]);
        assert_eq!(read_by.0, "Read By");
        assert_eq!(
            (reader.title.as_str(), reader.subtitle.as_str()),
            ("Sheet1.B4", "#REF!")
        );
        let further: Vec<&str> = reader.next.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(
            further,
            Vec::<&str>::new(),
            "Read By names no broken references"
        );
        assert_eq!(groups.len(), 2);

        let reader = app.dependencies(0, Pos::new(3, 1), 1).unwrap();
        let reads = &trace_words(&app, &reader)[0].1;
        let titles: Vec<(&str, &str)> = reads
            .iter()
            .map(|row| (row.title.as_str(), row.subtitle.as_str()))
            .collect();
        assert_eq!(
            titles,
            [("Sheet1.A4", "7"), ("Nope.A1", "Refers to nothing")]
        );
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
