// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The sidebar's rows — *where you can go* (decision 3) — for either document, portable. A
//! spreadsheet's are its sheets, defined names and **Problems**; a page's its outline, bookmarks
//! and Problems. Every row but a heading is a jump to an address the pane's own go-to reads — `a1`
//! for the grid, `loc` for the page — so a Problems row goes where `grind lint` says. `sidebar.rs`
//! is the AppKit list over them.

use grind_core::lint::{Diagnostic, Report, Severity};
use grind_core::tr;
use grind_sheet::nav::Selection;

/// Where choosing a row goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    /// Show this sheet.
    Sheet(usize),
    /// An address, in the document's own spelling: `Data.B2:C9` on a grid, `§2.1` or `#intro`
    /// or `p12+4` on a page.
    Address(String),
}

/// One row: a section's heading, or a place — which goes somewhere unless it is a finding about
/// the whole document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub title: String,
    pub heading: bool,
    pub go: Option<Go>,
    /// A tooltip — a problem's rule, so a reader can look it up.
    pub tip: Option<String>,
    /// The defined name the row stands for, which is what its context menu acts on.
    pub name: Option<String>,
}

/// What a defined name's context menu does — each one core call, one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameVerb {
    /// `App::rename_name`: the name, and every formula and name that uses it.
    Rename,
    /// `App::set_name` over what it stands for.
    Redefine,
    /// `App::inline_name`: every use replaced by the definition, and the name gone.
    Inline,
    /// `App::clear_name`: the name gone, and what used it `#NAME?` at the next recalculation.
    Delete,
}

impl NameVerb {
    /// The menu's order, which is also each verb's tag.
    pub const ALL: [NameVerb; 4] = [
        NameVerb::Rename,
        NameVerb::Redefine,
        NameVerb::Inline,
        NameVerb::Delete,
    ];

    /// The item's title — an ellipsis where the verb asks first.
    pub fn title(self) -> &'static str {
        match self {
            NameVerb::Rename => tr!("Rename…"),
            NameVerb::Redefine => tr!("Redefine…"),
            NameVerb::Inline => tr!("Inline Everywhere"),
            NameVerb::Delete => tr!("Delete"),
        }
    }
}

impl Row {
    fn heading(title: &str) -> Row {
        Row {
            title: title.to_uppercase(),
            heading: true,
            go: None,
            tip: None,
            name: None,
        }
    }

    fn place(title: impl Into<String>, go: Go) -> Row {
        Row {
            title: title.into(),
            heading: false,
            go: Some(go),
            tip: None,
            name: None,
        }
    }

    pub fn is_heading(&self) -> bool {
        self.heading
    }
}

/// The mark a problem's row starts with, by severity — drawn in the row's own text, since a
/// source list's row is a line of text.
pub fn mark(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "\u{2715}",
        Severity::Warning => "\u{25b2}",
        Severity::Hint => "\u{00b7}",
    }
}

/// The Problems section: a heading, then a row a finding, worst first as the report sorts them;
/// nothing at all for a clean document, since an empty section is a heading saying nothing.
fn problems(report: &Report) -> Vec<Row> {
    if report.is_empty() {
        return Vec::new();
    }
    let mut rows = vec![Row::heading(tr!("Problems"))];
    rows.extend(report.diagnostics.iter().map(problem));
    rows
}

fn problem(diagnostic: &Diagnostic) -> Row {
    let title = if diagnostic.at.is_empty() {
        format!("{} {}", mark(diagnostic.severity), diagnostic.message)
    } else {
        format!(
            "{} {}: {}",
            mark(diagnostic.severity),
            diagnostic.at,
            diagnostic.message
        )
    };
    Row {
        title,
        heading: false,
        // A finding about the whole document goes nowhere; the row still says it.
        go: (!diagnostic.at.is_empty()).then(|| Go::Address(diagnostic.at.clone())),
        tip: Some(diagnostic.rule.to_owned()),
        name: None,
    }
}

/// How many calculations the sidebar lists before it says how many more there are.
pub const CALCULATIONS: usize = 300;

/// The Calculations section — every formula in the document whose formula, address or functions
/// hold `needle` (`App::calculations` and `Calculation::matches`, the GNOME window's dialog), each
/// row its address, its formula and what it came to, and a jump to it.
fn calculations(app: &grind_sheet::App, needle: &str) -> Vec<Row> {
    let found: Vec<_> = app
        .calculations()
        .into_iter()
        .filter(|calc| calc.matches(needle))
        .collect();
    let heading = if needle.is_empty() {
        tr!("Calculations").to_owned()
    } else {
        tr!("Calculations: {needle}", needle = needle)
    };
    let mut rows = vec![Row::heading(&heading)];
    if found.is_empty() {
        rows.push(Row {
            go: None,
            ..Row::place(tr!("Nothing calculated matches."), Go::Sheet(0))
        });
        return rows;
    }
    rows.extend(found.iter().take(CALCULATIONS).map(|calc| Row {
        tip: Some(calc.functions.join(", ")).filter(|tip| !tip.is_empty()),
        ..Row::place(
            format!("{}  {} = {}", calc.address(), calc.formula, calc.value),
            Go::Address(calc.address()),
        )
    }));
    if found.len() > CALCULATIONS {
        rows.push(Row {
            go: None,
            ..Row::place(
                tr!(
                    "{count} more — search to narrow them",
                    count = found.len() - CALCULATIONS
                ),
                Go::Sheet(0),
            )
        });
    }
    rows
}

/// What a trace of the cell at `traced` lists (`Dependencies::lines`): a heading for what it
/// reads and one for what reads it, each line indented by its level, and a cell's line a jump to
/// it. A conditional format, a chart or a reason goes nowhere.
fn trace(
    app: &grind_sheet::App,
    traced: (usize, grind_sheet::Pos),
    found: &grind_sheet::graph::Dependencies,
) -> Vec<Row> {
    use grind_sheet::graph::{Listed, Section};
    let Ok(lines) = found.lines(app) else {
        return Vec::new();
    };
    let name = app.sheet_name(traced.0).unwrap_or_default();
    let cell = grind_sheet::a1::format(Some(&name), traced.1);
    let mut rows = Vec::new();
    for (section, heading) in [
        (Section::Reads, tr!("{cell} reads", cell = cell)),
        (Section::ReadBy, tr!("{cell} is read by", cell = cell)),
        (Section::Incomplete, tr!("Possibly incomplete").to_owned()),
    ] {
        let listed: Vec<_> = lines
            .iter()
            .filter(|line| line.section == section)
            .collect();
        if listed.is_empty() && section == Section::Incomplete {
            continue;
        }
        rows.push(Row::heading(&heading));
        if listed.is_empty() {
            rows.push(Row {
                go: None,
                ..Row::place(tr!("Nothing"), Go::Sheet(0))
            });
        }
        for line in listed {
            let indent = "   ".repeat(line.depth);
            let place = &line.place;
            let title = match &line.listed {
                Listed::Cell(shown) => format!("{indent}{place}  {shown}"),
                Listed::Cycle => format!("{indent}{place}  {}", tr!("closes a cycle")),
                Listed::Broken => format!("{indent}{place}  {}", tr!("refers to nothing")),
                Listed::Rule(rule) => {
                    indent
                        + &tr!(
                            "Conditional format {n} on {place}",
                            n = rule.number + 1,
                            place = place
                        )
                }
                Listed::Validation(rule) => {
                    indent
                        + &tr!(
                            "Validation {n} on {place}",
                            n = rule.number + 1,
                            place = place
                        )
                }
                Listed::Chart(chart) => {
                    indent + &tr!("Chart {n} on {place}", n = chart.number + 1, place = place)
                }
                Listed::Range | Listed::Reason => format!("{indent}{place}"),
            };
            let go = match &line.listed {
                Listed::Cell(_) | Listed::Range | Listed::Cycle if line.go.is_some() => {
                    Some(Go::Address(place.clone()))
                }
                _ => None,
            };
            rows.push(Row {
                go,
                ..Row::place(title, Go::Sheet(0))
            });
        }
    }
    rows
}

/// A spreadsheet's rows: its sheets but the hidden ones, its defined names, what `grind lint`
/// finds, the formulas View ▸ Calculations… asked for while it is on, and the trace View ▸ Trace
/// Dependencies made while it is on.
pub fn sheet(
    app: &grind_sheet::App,
    report: &Report,
    calcs: Option<&str>,
    traced: Option<((usize, grind_sheet::Pos), &grind_sheet::graph::Dependencies)>,
) -> Vec<Row> {
    let mut rows = vec![Row::heading(tr!("Sheets"))];
    rows.extend(
        (0..app.sheet_count())
            .filter(|&sheet| !app.sheet_hidden(sheet).unwrap_or(false))
            .map(|sheet| Row::place(app.sheet_name(sheet).unwrap_or_default(), Go::Sheet(sheet))),
    );
    let names = app.names();
    if !names.is_empty() {
        rows.push(Row::heading(tr!("Names")));
        rows.extend(names.into_iter().map(|(name, _)| Row {
            name: Some(name.clone()),
            ..Row::place(name.clone(), Go::Address(name))
        }));
    }
    rows.extend(problems(report));
    if let Some(needle) = calcs {
        rows.extend(calculations(app, needle));
    }
    if let Some((at, found)) = traced {
        rows.extend(trace(app, at, found));
    }
    rows
}

/// A page's rows: its outline, indented by level, its bookmarks, and what `grind lint` finds.
pub fn text(app: &grind_text::App, report: &Report) -> Vec<Row> {
    let mut rows = Vec::new();
    let outline = app.outline();
    if !outline.is_empty() {
        rows.push(Row::heading(tr!("Outline")));
        rows.extend(outline.iter().map(|heading| {
            let indent = "   ".repeat(heading.level.saturating_sub(1) as usize);
            Row::place(
                format!("{indent}{}", heading.text),
                Go::Address(heading.address()),
            )
        }));
    }
    let bookmarks = app.bookmarks();
    if !bookmarks.is_empty() {
        rows.push(Row::heading(tr!("Bookmarks")));
        rows.extend(
            bookmarks
                .into_iter()
                .map(|(name, _)| Row::place(name.clone(), Go::Address(format!("#{name}")))),
        );
    }
    rows.extend(problems(report));
    rows
}

/// Where a grid's address is: its sheet, and the selection it makes — a defined name through
/// the name box's own reading, any other address through `a1`, **allowed to land on another
/// sheet** than the one showing, since a Problems row is about the whole document.
pub fn cells(app: &grind_sheet::App, showing: usize, address: &str) -> Option<(usize, Selection)> {
    if let Some(selection) = grind_sheet::place::locate(app, showing, address) {
        return Some((showing, selection));
    }
    // A name the name box refused for living on another sheet: its own definition is the
    // address, less the brackets a stored reference carries.
    let defined = app
        .names()
        .into_iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(address))
        .map(|(_, expression)| expression);
    let address = defined.as_deref().map_or(address, |expression| {
        expression.trim_start_matches('[').trim_end_matches(']')
    });
    let reference = grind_sheet::a1::parse(address).ok()?;
    let (sheet, start, end) = grind_sheet::a1::resolve(app, &reference).ok()?;
    Some((
        sheet,
        Selection {
            anchor: end,
            active: start,
        },
    ))
}

/// Where a page's address is.
pub fn caret(app: &grind_text::App, address: &str) -> Option<grind_text::Caret> {
    app.caret_of(address).ok()
}

/// Where a sheet dragged from index `from` goes when the list drops it above row `row`:
/// before the sheet that row shows, or after the last sheet when `row` is just past it.
pub fn drop_place(rows: &[Row], from: usize, row: usize) -> Option<usize> {
    let sheet_of = |at: usize| match rows.get(at)?.go {
        Some(Go::Sheet(sheet)) => Some(sheet),
        _ => None,
    };
    let before = match sheet_of(row) {
        Some(sheet) => sheet,
        None => sheet_of(row.checked_sub(1)?)? + 1,
    };
    let to = if from < before { before - 1 } else { before };
    (to != from).then_some(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_sheet_lands_before_the_row_it_is_dropped_above() {
        let place = |title: &str, sheet| Row {
            title: title.to_owned(),
            heading: false,
            go: Some(Go::Sheet(sheet)),
            tip: None,
            name: None,
        };
        let heading = Row {
            title: "Sheets".to_owned(),
            heading: true,
            go: None,
            tip: None,
            name: None,
        };
        let rows = [
            heading.clone(),
            place("A", 0),
            place("B", 1),
            place("C", 2),
            heading,
        ];
        assert_eq!(drop_place(&rows, 2, 1), Some(0), "C above A goes first");
        assert_eq!(drop_place(&rows, 0, 3), Some(1), "A above C goes between");
        assert_eq!(drop_place(&rows, 0, 4), Some(2), "A past C goes last");
        assert_eq!(drop_place(&rows, 1, 2), None, "B above itself stays");
        assert_eq!(drop_place(&rows, 1, 3), None, "B above C stays too");
        assert_eq!(drop_place(&rows, 1, 0), None, "not above the heading");
    }
    use grind_core::lint::Options;
    use grind_sheet::{Pos, RecalcMode};
    use grind_text::BlockKind;

    #[test]
    fn a_spreadsheet_lists_its_sheets_names_and_problems() {
        let app = grind_sheet::App::new();
        app.add_sheet("Data").unwrap();
        app.enter(1, Pos::new(1, 1), "5", RecalcMode::Document)
            .unwrap();
        app.set_name("rate", "[$Data.$B$2]").unwrap();
        app.enter(0, Pos::new(0, 0), "=[.Z99]*rate", RecalcMode::Document)
            .unwrap();
        let report = app.lint(&Options::default());
        let rows = sheet(&app, &report, None, None);
        let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(&titles[..5], ["SHEETS", "Sheet1", "Data", "NAMES", "rate"]);
        assert!(rows[0].is_heading());
        assert_eq!(rows[2].go, Some(Go::Sheet(1)));
        assert_eq!(rows[4].go, Some(Go::Address("rate".into())));
        // The name goes to its own sheet, and a Problems row to where lint says.
        let b2 = Pos::new(1, 1);
        assert_eq!(
            cells(&app, 0, "rate"),
            Some((
                1,
                Selection {
                    anchor: b2,
                    active: b2
                }
            ))
        );
        assert!(!report.is_empty(), "A1 reads the empty Z99");
        {
            let problem = rows
                .iter()
                .skip_while(|row| row.title != "PROBLEMS")
                .nth(1)
                .expect("a row per finding");
            let Some(Go::Address(at)) = &problem.go else {
                panic!("{problem:?} goes nowhere")
            };
            assert!(cells(&app, 0, at).is_some(), "{at} is a place");
            assert!(problem.tip.is_some());
        }
    }

    #[test]
    fn a_clean_document_has_no_problems_heading() {
        let app = grind_sheet::App::new();
        let rows = sheet(&app, &Report::default(), None, None);
        assert!(rows.iter().all(|row| row.title != "PROBLEMS"));
        assert!(
            rows.iter().all(|row| row.title != "NAMES"),
            "no names, no heading"
        );
    }

    #[test]
    fn a_page_lists_its_outline_and_bookmarks_and_each_is_a_caret() {
        let app = grind_text::App::new();
        app.set_text(0, "Intro").unwrap();
        app.set_kind(0, BlockKind::Heading { level: 1 }).unwrap();
        app.insert(1, BlockKind::Paragraph, "some prose").unwrap();
        app.insert(2, BlockKind::Heading { level: 2 }, "Detail")
            .unwrap();
        app.set_bookmark("here", Some(1)).unwrap();
        let rows = text(&app, &Report::default());
        let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(
            titles,
            ["OUTLINE", "Intro", "   Detail", "BOOKMARKS", "here"]
        );
        for row in &rows {
            if let Some(Go::Address(at)) = &row.go {
                assert!(caret(&app, at).is_some(), "{at}");
            }
        }
        assert_eq!(caret(&app, "#here").map(|c| c.block), Some(1));
    }

    #[test]
    fn a_finding_about_the_whole_document_goes_nowhere_and_still_says_so() {
        use grind_core::lint::Rule;
        const RULE: Rule = Rule {
            id: "whole",
            severity: Severity::Warning,
            what: "made up",
        };
        let mut report = Report::default();
        report.push(Diagnostic::new(&RULE, "", "is odd"));
        let rows = problems(&report);
        assert_eq!(rows[1].go, None);
        assert!(!rows[1].is_heading());
        assert!(rows[1].title.contains("is odd"));
    }

    #[test]
    fn calculations_are_listed_while_asked_for_and_narrowed_by_the_search() {
        let app = grind_sheet::App::new();
        app.enter(0, Pos::new(0, 0), "2", RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(0, 1), "=SUM([.A1])", RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(0, 2), "=[.A1]*3", RecalcMode::Document)
            .unwrap();
        let none = sheet(&app, &Report::default(), None, None);
        assert!(!none.iter().any(|row| row.title.starts_with("CALCULATIONS")));
        let all = sheet(&app, &Report::default(), Some(""), None);
        let at = all
            .iter()
            .position(|row| row.title == "CALCULATIONS")
            .expect("a section");
        assert_eq!(all.len() - at - 1, 2, "both formulas");
        assert_eq!(all[at + 1].go, Some(Go::Address("Sheet1.B1".into())));
        assert!(all[at + 1].title.contains("=SUM(A1)") && all[at + 1].title.ends_with("= 2"));
        let sums = sheet(&app, &Report::default(), Some("SUM"), None);
        assert_eq!(
            sums.iter().filter(|row| row.go.is_some()).count(),
            2,
            "Sheet1, and the SUM"
        );
        let nothing = sheet(&app, &Report::default(), Some("VLOOKUP"), None);
        assert_eq!(nothing.last().unwrap().go, None, "says nothing matches");
    }

    #[test]
    fn a_trace_lists_what_the_cell_reads_and_what_reads_it_with_its_cells_as_jumps() {
        let app = grind_sheet::App::new();
        for (col, input) in ["5", "=[.A1]*2", "=[.B1]+1"].into_iter().enumerate() {
            app.enter(0, Pos::new(0, col as u32), input, RecalcMode::Document)
                .unwrap();
        }
        let at = (0, Pos::new(0, 1));
        let found = app.dependencies(0, at.1, 3).unwrap();
        let rows = sheet(&app, &Report::default(), None, Some((at, &found)));
        let titles: Vec<_> = rows.iter().map(|row| row.title.as_str()).collect();
        let reads = titles
            .iter()
            .position(|t| *t == "SHEET1.B1 READS")
            .expect("reads");
        let read_by = titles
            .iter()
            .position(|t| *t == "SHEET1.B1 IS READ BY")
            .expect("read by");
        assert_eq!(titles[reads + 1], "Sheet1.A1  5");
        assert_eq!(titles[read_by + 1], "Sheet1.C1  11");
        assert_eq!(rows[read_by + 1].go, Some(Go::Address("Sheet1.C1".into())));
        assert!(!titles.contains(&"POSSIBLY INCOMPLETE"));
        let untraced = sheet(&app, &Report::default(), None, None);
        assert!(!untraced.iter().any(|row| row.title.ends_with("READS")));
    }
}
