// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a function answers at its edges, as LibreOffice measured it: `tests/data/answers/*.txt`,
//! one file for each group of functions, a line for each formula, with a tab for the arrow here.
//!
//! ```text
//! C3 → 8                         a cell of the sheet the formulas read
//! =LEFT("abc";0) → ""            a formula, and the oracle's answer
//! =FACT(171) → #VALUE! ! #NUM!   what grind answers instead, on purpose
//! ```
//!
//! The function samples show a function as it is used; these are where it changes its mind.
//! Without LibreOffice on `PATH` the answers are held to; with it they are measured again first.
//! A formula added with `?` for its answer fails, and the file as LibreOffice fills it in is
//! written under `target/`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use grind_sheet::formula::eval::{Address, Engine};
use grind_sheet::formula::value::{FormulaError, Value};
use grind_sheet::{CellValue, Pos};

/// The first row of the formulas, below every cell they read.
const FIRST: u32 = 40;

struct Sheet {
    name: String,
    text: String,
}

/// One line of a file: a cell or a formula, and what stands after the tab.
enum Line<'a> {
    Cell(Pos, &'a str),
    Formula {
        formula: &'a str,
        oracle: &'a str,
        ours: Option<&'a str>,
    },
    Other,
}

/// A cell's name, of one letter and a row.
fn place(name: &str) -> Pos {
    let (col, row) = name.split_at(1);
    let row: u32 = row.parse().expect(name);
    Pos::new(row - 1, u32::from(col.as_bytes()[0] - b'A'))
}

fn line(text: &str) -> Line<'_> {
    let Some((left, right)) = text.split_once('\t') else {
        assert!(
            text.is_empty() || text.starts_with('#'),
            "neither a comment nor a line with a tab: {text}"
        );
        return Line::Other;
    };
    if !left.starts_with('=') {
        return Line::Cell(place(left), right);
    }
    let (oracle, ours) = match right.split_once(" ! ") {
        Some((oracle, ours)) => (oracle, Some(ours)),
        None => (right, None),
    };
    Line::Formula {
        formula: left,
        oracle,
        ours,
    }
}

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/answers")
}

fn sheets() -> Vec<Sheet> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    let read = |path: PathBuf| Sheet {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        text: std::fs::read_to_string(path).unwrap().replace("\r\n", "\n"),
    };
    paths.into_iter().map(read).collect()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// The value a file states for a cell, as an ODF cell.
fn cell(value: &str) -> String {
    let value_of = |kind: &str, name: &str, value: &str| {
        format!("<table:table-cell office:value-type=\"{kind}\" office:{name}=\"{value}\"/>")
    };
    if let Some(formula) = value.strip_prefix('=') {
        return format!(
            "<table:table-cell table:formula=\"of:={}\"/>",
            escape(formula)
        );
    }
    if let Some(text) = value.strip_prefix('"') {
        return format!(
            "<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>",
            escape(text.strip_suffix('"').expect("a closing quote"))
        );
    }
    match value {
        "TRUE" | "FALSE" => value_of("boolean", "boolean-value", &value.to_lowercase()),
        _ if value.parse::<f64>().is_ok() => value_of("float", "value", value),
        _ => value_of("date", "date-value", value),
    }
}

/// The file as a flat ODF spreadsheet: its cells, and its formulas in column A from [`FIRST`].
fn document(sheet: &Sheet) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <office:document \
         xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
         xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\" \
         office:version=\"1.3\" \
         office:mimetype=\"application/vnd.oasis.opendocument.spreadsheet\">\
         <office:body><office:spreadsheet><table:calculation-settings \
         table:use-wildcards=\"true\"/><table:table table:name=\"Answers\">",
    );
    let lines: Vec<Line> = sheet.text.lines().map(line).collect();
    for row in 0..FIRST {
        xml.push_str("<table:table-row>");
        for col in 0..26 {
            let at = Pos::new(row, col);
            let value = lines.iter().find_map(|line| match line {
                Line::Cell(pos, value) if *pos == at => Some(cell(value)),
                _ => None,
            });
            xml.push_str(value.as_deref().unwrap_or("<table:table-cell/>"));
        }
        xml.push_str("</table:table-row>");
    }
    for line in &lines {
        if let Line::Formula { formula, .. } = line {
            write!(
                xml,
                "<table:table-row><table:table-cell table:formula=\"of:{}\"/></table:table-row>",
                escape(formula)
            )
            .unwrap();
        }
    }
    xml.push_str("</table:table></office:spreadsheet></office:body></office:document>\n");
    xml
}

/// An answer as a file spells it. LibreOffice's own errors have no name in ODF and are `error`.
fn spelled(value: &Value) -> String {
    match value {
        Value::Number(n) => format!("{n}"),
        Value::Bool(b) => (if *b { "TRUE" } else { "FALSE" }).to_owned(),
        Value::Text(text) => format!("\"{text}\""),
        Value::Empty => "\"\"".to_owned(),
        Value::Error(error) => error.name().to_owned(),
    }
}

fn stored(value: &CellValue) -> String {
    match value {
        CellValue::Number(n) => format!("{n}"),
        CellValue::Bool(b) => (if *b { "TRUE" } else { "FALSE" }).to_owned(),
        CellValue::Empty => "\"\"".to_owned(),
        CellValue::Text(text) if text.starts_with("Err:") => "error".to_owned(),
        CellValue::Text(text) if FormulaError::from_name(text).is_some() => text.clone(),
        CellValue::Text(text) => format!("\"{text}\""),
    }
}

/// Whether two answers are the same: numbers to twelve digits or fifteen places, and `error` any error.
fn same(expected: &str, answer: &str) -> bool {
    match (expected.parse::<f64>(), answer.parse::<f64>()) {
        (Ok(x), Ok(y)) => (x - y).abs() <= (1e-12 * x.abs().max(y.abs())).max(1e-15),
        _ => expected == answer || expected == "error" && answer.starts_with('#'),
    }
}

#[test]
fn every_answer_is_the_one_measured() {
    let mut wrong = String::new();
    for sheet in sheets() {
        let xml = document(&sheet);
        let document = grind_sheet::read_bytes("answers.fods", xml.as_bytes()).unwrap();
        let mut engine = Engine::new(&document);
        let mut row = FIRST;
        for text in sheet.text.lines() {
            let Line::Formula {
                formula,
                oracle,
                ours,
            } = line(text)
            else {
                continue;
            };
            let answer = spelled(&engine.value(Address::new(0, Pos::new(row, 0))));
            row += 1;
            if !same(ours.unwrap_or(oracle), &answer) {
                writeln!(wrong, "{}: {formula}\t{oracle} ! {answer}", sheet.name).unwrap();
            } else if ours.is_some() && same(oracle, &answer) {
                writeln!(wrong, "{}: {formula} agrees with the oracle", sheet.name).unwrap();
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

#[test]
fn the_answers_are_libreoffices() {
    let there = Command::new("soffice")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !there {
        eprintln!("skipping: no soffice on PATH");
        return;
    }
    // The oracle's container sees the temp directory and nothing under `target/`.
    let work = std::env::temp_dir().join(format!("sheet-answers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("in")).unwrap();
    let sheets = sheets();
    let mut soffice = Command::new("soffice");
    soffice
        .arg("--headless")
        .arg(format!(
            "-env:UserInstallation=file://{}",
            work.join("profile").display()
        ))
        .args(["--convert-to", "fods", "--outdir"])
        .arg(work.join("out"));
    for sheet in &sheets {
        let input = work.join("in").join(&sheet.name).with_extension("fods");
        std::fs::write(&input, document(sheet)).unwrap();
        soffice.arg(input);
    }
    assert!(soffice.status().unwrap().success());
    let mut stale = Vec::new();
    for sheet in &sheets {
        let out = work.join("out").join(&sheet.name).with_extension("fods");
        let theirs = grind_sheet::read_file(&out).unwrap();
        let mut row = FIRST;
        let mut fresh = String::new();
        let mut changed = false;
        for text in sheet.text.lines() {
            if let Line::Formula {
                formula,
                oracle,
                ours,
            } = line(text)
            {
                let answer = stored(&theirs.sheets[0].get(Pos::new(row, 0)));
                row += 1;
                if !same(oracle, &answer) {
                    changed = true;
                    write!(fresh, "{formula}\t{answer}").unwrap();
                    if let Some(ours) = ours {
                        write!(fresh, " ! {ours}").unwrap();
                    }
                    fresh.push('\n');
                    continue;
                }
            }
            fresh.push_str(text);
            fresh.push('\n');
        }
        if changed {
            let new = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&sheet.name);
            std::fs::write(&new, fresh).unwrap();
            stale.push(new.display().to_string());
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    assert!(
        stale.is_empty(),
        "LibreOffice answers otherwise now, as in {stale:#?}"
    );
}
