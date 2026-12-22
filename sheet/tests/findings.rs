// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the lint rules say, held whole: `tests/data/findings/*.grind`, each sheet a case, with
//! every finding and the cells it marks in a `.txt` beside it.
//!
//! A report that is meant to change: read the one the failing test writes under `target/`, then
//! copy it over the old one.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use grind_core::lint::Options;
use grind_sheet::lint::{RULES, lint, marks};
use grind_sheet::{Document, a1};

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

fn read(path: &Path) -> Document {
    let bytes = std::fs::read(path).expect("readable");
    grind_sheet::read_bytes("", &bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn everything() -> Options {
    Options {
        hints: true,
        off: Vec::new(),
    }
}

/// Every rule but `wanted`.
fn only(wanted: &str) -> Options {
    Options {
        hints: true,
        off: RULES
            .iter()
            .filter(|rule| rule.id != wanted)
            .map(|rule| rule.id.to_owned())
            .collect(),
    }
}

/// The report, then every marked cell with the rules that mark it.
fn told(document: &Document) -> String {
    let mut out = String::new();
    for diagnostic in &lint(document, &everything()).diagnostics {
        let _ = writeln!(out, "{diagnostic}");
    }
    let marks = marks(document, &everything());
    for (index, sheet) in document.sheets.iter().enumerate() {
        for (pos, findings) in marks.within(index, 0..100, 0..50) {
            let rules: Vec<_> = findings.iter().map(|finding| finding.rule).collect();
            let at = a1::format(Some(&sheet.name), pos);
            let _ = writeln!(out, "marked {at}: {}", rules.join(", "));
        }
    }
    out
}

#[test]
fn every_report_is_what_it_was() {
    let mut wrong = Vec::new();
    let written = Path::new(env!("CARGO_TARGET_TMPDIR")).join("findings");
    std::fs::create_dir_all(&written).expect("target is writable");
    for entry in std::fs::read_dir(data("findings")).expect("the documents are there") {
        let path = entry.expect("readable").path();
        if path.extension().is_none_or(|e| e != "grind") {
            continue;
        }
        let ours = told(&read(&path));
        let held = path.with_extension("txt");
        if std::fs::read_to_string(&held).unwrap_or_default() != ours {
            let new = written.join(held.file_name().expect("a name"));
            std::fs::write(&new, &ours).expect("target is writable");
            wrong.push(format!("{} against {}", held.display(), new.display()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A rule asked for alone says what it says among the others.
#[test]
fn a_rule_alone_says_the_same() {
    for name in ["findings/arrived-as-text.grind", "findings/formulas.grind"] {
        let document = read(&data(name));
        let all = lint(&document, &everything()).diagnostics;
        for rule in RULES {
            let alone = lint(&document, &only(rule.id)).diagnostics;
            let among: Vec<_> = all.iter().filter(|d| d.rule == rule.id).collect();
            assert!(alone.iter().eq(among), "{} in {name}", rule.id);
        }
    }
}

/// Every chart is named, since a `.grind` carries none of them.
#[test]
fn every_chart_is_reported() {
    let document = read(&data("reading/charts.fods"));
    let charts: usize = document.sheets.iter().map(|s| s.charts().len()).sum();
    assert!(charts > 1);
    let report = lint(&document, &only("unspellable"));
    assert_eq!(report.diagnostics.len(), charts);
}
