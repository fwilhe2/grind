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

/// One entry of a trace as the pane lists it: its place, what it shows or why it is there, the
/// cell choosing it goes to, and the next level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceRow {
    pub title: String,
    pub subtitle: String,
    pub go: Option<(usize, grind_sheet::Pos)>,
    pub next: Vec<TraceRow>,
}

/// The trace's groups: *Reads*, *Read By*, and why the answer may be incomplete, when it may.
pub fn trace_words(
    app: &App,
    found: &grind_sheet::graph::Dependencies,
) -> Vec<(&'static str, Vec<TraceRow>)> {
    fn rows(app: &App, entries: &[grind_sheet::graph::Entry], broken: &[String]) -> Vec<TraceRow> {
        let mut out: Vec<TraceRow> = entries
            .iter()
            .map(|entry| {
                let area = &entry.area;
                let single = area.single();
                let shown = single.and_then(|cell| {
                    let view = app
                        .get_viewport(cell.sheet, area.rows.clone(), area.cols.clone())
                        .ok()?;
                    view.text(cell.pos.row, cell.pos.col).map(str::to_owned)
                });
                let subtitle = match (entry.closes_cycle, shown) {
                    (true, _) => "Closes a cycle".to_owned(),
                    (false, Some(shown)) if !shown.is_empty() => shown,
                    (false, _) if single.is_none() => "A range".to_owned(),
                    (false, _) => "Empty".to_owned(),
                };
                TraceRow {
                    title: a1::area(app, area).unwrap_or_default(),
                    subtitle,
                    go: Some((
                        area.sheet,
                        grind_sheet::Pos::new(area.rows.start, area.cols.start),
                    )),
                    next: rows(app, &entry.next, &entry.broken),
                }
            })
            .collect();
        out.extend(broken.iter().map(|name| TraceRow {
            title: name.clone(),
            subtitle: "Refers to nothing".to_owned(),
            go: None,
            next: Vec::new(),
        }));
        out
    }
    let reader = |what: &str, reader: &grind_sheet::graph::Reader, first: usize| TraceRow {
        title: format!("{what} {}", reader.number + first),
        subtitle: app.sheet_name(reader.sheet).unwrap_or_default(),
        go: None,
        next: Vec::new(),
    };
    let mut read_by = rows(app, &found.read_by, &[]);
    read_by.extend(
        found
            .rules
            .iter()
            .map(|r| reader("Conditional Format", r, 1)),
    );
    read_by.extend(found.charts.iter().map(|r| reader("Chart", r, 1)));
    let mut groups = vec![
        ("Reads", rows(app, &found.reads, &found.broken)),
        ("Read By", read_by),
    ];
    let incomplete: Vec<TraceRow> = found
        .incomplete
        .iter()
        .filter_map(|reason| reason.says(app).ok())
        .map(|says| TraceRow {
            title: says,
            subtitle: String::new(),
            go: None,
            next: Vec::new(),
        })
        .collect();
    if !incomplete.is_empty() {
        groups.push(("Possibly Incomplete", incomplete));
    }
    groups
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
        .tooltip_text("Go to This Cell")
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
                let description = match title {
                    "Reads" => format!("What {traced} takes its value from"),
                    "Read By" => format!("What changes when {traced} does"),
                    _ => String::new(),
                };
                let group = adw::PreferencesGroup::builder()
                    .title(title)
                    .description(description)
                    .build();
                if rows.is_empty() {
                    group.add(&adw::ActionRow::builder().title("Nothing").build());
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
