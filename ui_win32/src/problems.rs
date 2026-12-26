// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Check Document dialog (`doc/dsl.md` §4.3) — portable: a [`Report`] turned into the strings
//! a listbox shows. `win.rs`'s `check_document` hands the list to `dialog::choose`, the chooser
//! the outline uses, rather than a second list widget. Every row is a jump: picking one hands back
//! the [`Diagnostic`](grind_core::lint::Diagnostic) it came from, whose `at` either pane's go-to
//! reads.

use grind_core::lint::{Report, Severity};

/// One line per finding: a severity mark, then the [`Diagnostic`](grind_core::lint::Diagnostic)'s
/// `Display` — `{at}: {severity}: {message} [{rule}]`, a compiler's shape. In `Report`'s own
/// order, worst first, so a row's position is the index `dialog::choose` returns.
pub fn rows(report: &Report) -> Vec<String> {
    report
        .diagnostics
        .iter()
        .map(|diagnostic| format!("{} {diagnostic}", mark(diagnostic.severity)))
        .collect()
}

/// A trace's lines as a listbox's rows, each with the address choosing it goes to: a heading per
/// part, then each line indented by its level.
pub fn trace_rows(lines: &[grind_sheet::graph::Line]) -> Vec<(String, Option<String>)> {
    use grind_sheet::graph::{Listed, Section};
    let mut rows = Vec::new();
    for (section, heading) in [
        (Section::Reads, "Reads"),
        (Section::ReadBy, "Read by"),
        (Section::Incomplete, "Possibly incomplete"),
    ] {
        let listed: Vec<_> = lines
            .iter()
            .filter(|line| line.section == section)
            .collect();
        if listed.is_empty() && section == Section::Incomplete {
            continue;
        }
        rows.push((heading.to_owned(), None));
        if listed.is_empty() {
            rows.push(("    Nothing".to_owned(), None));
        }
        for line in listed {
            let indent = "    ".repeat(line.depth + 1);
            let place = &line.place;
            let label = match &line.listed {
                Listed::Cell(shown) => format!("{indent}{place}   {shown}"),
                Listed::Cycle => format!("{indent}{place}   closes a cycle"),
                Listed::Broken => format!("{indent}{place}   refers to nothing"),
                Listed::Rule(rule) => {
                    format!("{indent}Conditional format {} on {place}", rule.number + 1)
                }
                Listed::Validation(rule) => {
                    format!("{indent}Validation {} on {place}", rule.number + 1)
                }
                Listed::Chart(chart) => format!("{indent}Chart {} on {place}", chart.number + 1),
                Listed::Range | Listed::Reason => format!("{indent}{place}"),
            };
            let go = match &line.listed {
                Listed::Cell(_) | Listed::Range | Listed::Cycle => line.go.map(|_| place.clone()),
                _ => None,
            };
            rows.push((label, go));
        }
    }
    rows
}

/// One glyph per severity, the terminal's three, since a `LISTBOX` cannot draw colour.
pub fn mark(severity: Severity) -> char {
    match severity {
        Severity::Error => '!',
        Severity::Warning => '▲',
        Severity::Hint => '·',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trace is headed by its two parts, each line indented by its level and a jump when it
    /// names a cell.
    #[test]
    fn a_trace_lists_both_parts_with_its_cells_as_jumps() {
        use grind_sheet::{App, Pos, RecalcMode};
        let app = App::new();
        for (row, text) in [(0, "2"), (1, "=[.A1]*2"), (2, "=[.A2]+[Nope.A1]")] {
            app.enter(0, Pos::new(row, 0), text, RecalcMode::Document)
                .unwrap();
        }
        let found = app.dependencies(0, Pos::new(1, 0), 2).unwrap();
        let rows = trace_rows(&found.lines(&app).unwrap());
        assert_eq!(
            rows,
            [
                ("Reads".to_owned(), None),
                ("    Sheet1.A1   2".to_owned(), Some("Sheet1.A1".to_owned())),
                ("Read by".to_owned(), None),
                (
                    "    Sheet1.A3   #REF!".to_owned(),
                    Some("Sheet1.A3".to_owned())
                ),
            ]
        );
    }
    use grind_core::lint::{Diagnostic, Rule};

    const RULE: Rule = Rule {
        id: "test-rule",
        severity: Severity::Warning,
        what: "a rule made up for this test",
    };

    #[test]
    fn a_row_carries_its_marker_and_the_diagnostics_own_sentence() {
        let mut report = Report::default();
        report.push(Diagnostic::new(&RULE, "Sheet1.B12", "reads an empty cell"));
        let rows = rows(&report);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].starts_with('▲'), "{}", rows[0]);
        assert!(rows[0].contains("Sheet1.B12"), "{}", rows[0]);
        assert!(rows[0].contains("reads an empty cell"), "{}", rows[0]);
        assert!(rows[0].contains("test-rule"), "{}", rows[0]);
    }

    #[test]
    fn an_empty_report_is_an_empty_list() {
        assert!(
            rows(&Report::default()).is_empty(),
            "{:?}",
            rows(&Report::default())
        );
    }

    #[test]
    fn every_severity_has_a_mark_of_its_own() {
        let marks = [Severity::Error, Severity::Warning, Severity::Hint].map(mark);
        assert_eq!(marks.len(), 3);
        assert!(marks[0] != marks[1] && marks[1] != marks[2] && marks[0] != marks[2]);
    }
}
