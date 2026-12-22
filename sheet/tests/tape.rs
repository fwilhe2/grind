// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the tape says to each line typed: `tests/data/tape/typed.txt`, sessions under a `#` heading
//! that may name a locale, and `told.txt`, each line with how it is coloured, shown and answered,
//! or why it is refused, then what the tape is saved as. A line that starts with `:` edits.
//!
//! An answer that is meant to change: read the file the failing test writes under `target/`, then
//! copy it over the old one.

use std::fmt::Write as _;
use std::path::Path;

use grind_sheet::locale::Locale;
use grind_sheet::numfmt::{Kind, preset};
use grind_sheet::{App, CellValue, Form, Pos, Tape, write_bytes};

/// The place of the first two words' line, and what stands after it.
fn place(rest: &str) -> (usize, &str) {
    let (line, rest) = rest.split_once(' ').unwrap_or((rest, ""));
    (line.parse::<usize>().expect("a line's number") - 1, rest)
}

/// Do what `line` says, or say why not.
fn step(tape: &mut Tape, line: &str) -> Result<(), String> {
    let Some(command) = line.strip_prefix(':') else {
        return tape.push(line).map(drop).map_err(|e| e.to_string());
    };
    let (verb, rest) = command.split_once(' ').unwrap_or((command, ""));
    let done = match verb {
        "undo" => return tape.undo().then_some(()).ok_or("nothing to undo".into()),
        "redo" => return tape.redo().then_some(()).ok_or("nothing to redo".into()),
        "promote" => tape.promote().map(drop),
        "delete" => tape.delete(place(rest).0),
        "insert" => tape.insert(place(rest).0, place(rest).1),
        "edit" => tape.edit(place(rest).0, place(rest).1),
        "extract" => {
            let (at, rest) = place(rest);
            let (rest, name) = rest.rsplit_once(' ').expect("a name");
            let (literal, nth) = match rest.rsplit_once(' ') {
                Some((literal, nth)) if literal.contains('.') => (literal, nth.parse().ok()),
                _ => (rest, None),
            };
            tape.extract(at, literal, nth, name)
        }
        verb => panic!("{verb} is no edit"),
    };
    done.map_err(|e| e.to_string())
}

fn say(out: &mut String, tape: &Tape) {
    for line in tape.lines() {
        let error = if line.error { " (error)" } else { "" };
        let _ = writeln!(
            out,
            "    #{} {} → {}{error}",
            line.handle, line.text, line.value
        );
    }
}

/// Each cell a tape is saved as, and whether it reads back as the same tape.
fn saved(out: &mut String, tape: &Tape) {
    let document = match tape.promote() {
        Ok(document) => document,
        Err(e) => {
            let _ = writeln!(out, "  not saved: {e}");
            return;
        }
    };
    let _ = writeln!(out, "  saved as");
    let sheet = &document.sheets[0];
    for row in 0..sheet.used_rows() {
        let at = Pos::new(row, 1);
        let held = match (sheet.formula(at), sheet.get(at)) {
            (Some(formula), _) => formula.to_owned(),
            (None, CellValue::Number(n)) => n.to_string(),
            (None, value) => format!("{value:?}"),
        };
        let format = sheet
            .format(at)
            .map_or_else(String::new, |f| format!(" as {:?} {:?}", f.kind, f.parts));
        let CellValue::Text(label) = sheet.get(Pos::new(row, 0)) else {
            panic!("a line has a label");
        };
        let _ = writeln!(out, "    {label}: {held}{format}");
    }
    let bytes = write_bytes(&document, Form::Flat).expect("writes");
    match Tape::open_bytes(&bytes) {
        Err(e) => {
            let _ = writeln!(out, "  not read back: {e}");
        }
        Ok(again) if again.lines() == tape.lines() => {
            let _ = writeln!(out, "  read back the same");
        }
        Ok(again) => {
            let _ = writeln!(out, "  read back as");
            say(out, &again);
        }
    }
}

#[test]
fn every_line_typed_is_told_what_it_was() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/tape");
    let typed = std::fs::read_to_string(data.join("typed.txt")).expect("the sessions are there");
    let mut out = String::new();
    let mut tape = Tape::default();
    for line in typed.lines() {
        if let Some(title) = line.strip_prefix("# ") {
            if !tape.is_empty() {
                saved(&mut out, &tape);
            }
            let locale = title.split(&[':', ' '][..]).next().and_then(Locale::parse);
            tape = Tape::new(locale.filter(|_| title.as_bytes().get(2) == Some(&b'-')));
            let _ = writeln!(out, "# {title}");
            continue;
        }
        let _ = writeln!(out, "{line}");
        let command = line.starts_with(':');
        if !command {
            let inks: Vec<String> = tape
                .spans(line, None)
                .into_iter()
                .map(|s| format!("{:?} {}", s.ink, &line[s.range]))
                .collect();
            let _ = writeln!(out, "    {}", inks.join(" | "));
        }
        match step(&mut tape, line) {
            Err(why) => {
                let _ = writeln!(out, "    refused: {why}");
            }
            Ok(()) if command => say(&mut out, &tape),
            Ok(()) => {
                let line = tape.lines().pop().expect("a line was added");
                let error = if line.error { " (error)" } else { "" };
                let _ = writeln!(
                    out,
                    "    #{} {} → {}{error}",
                    line.handle, line.text, line.value
                );
            }
        }
    }
    saved(&mut out, &tape);
    if std::fs::read_to_string(data.join("told.txt")).unwrap_or_default() != out {
        let written = Path::new(env!("CARGO_TARGET_TMPDIR")).join("told.txt");
        std::fs::write(&written, out).expect("target is writable");
        panic!("the tape says something else: {}", written.display());
    }
}

/// A sheet of the tape's shape: a label and a formula or number to a row.
fn sheet(rows: &[(&str, &str)]) -> App {
    let app = App::new();
    for (row, (label, held)) in (0..).zip(rows) {
        app.set_cell(0, Pos::new(row, 0), *label).expect("a label");
        match held.parse::<f64>() {
            Ok(n) => app.set_cell(0, Pos::new(row, 1), n).expect("a number"),
            Err(_) => app
                .set_formula(0, Pos::new(row, 1), &format!("of:={held}"))
                .expect("a formula"),
        }
    }
    app
}

fn opened(app: &App) -> Result<String, String> {
    let bytes = app.save_bytes(Form::Flat).expect("writes");
    let tape = Tape::open_bytes(&bytes).map_err(|e| e.to_string())?;
    let mut out = String::new();
    say(&mut out, &tape);
    Ok(out)
}

#[test]
fn a_sheet_that_is_no_tape_is_refused_with_the_cell() {
    let held = |rows: &[(&str, &str)]| opened(&sheet(rows));
    let two = [("#1", "1"), ("#2", "2")];
    assert_eq!(held(&two).unwrap(), "    #1 1 → 1\n    #2 2 → 2\n");
    for (formula, why) in [
        ("[.C1]", "C1"),
        ("-[.C1]", "C1"),
        ("[.C1]%", "C1"),
        ("([.C1])", "C1"),
        ("1+[.C1]", "C1"),
        ("[.C1]+1", "C1"),
        ("SUM(1;[.C1])", "C1"),
        ("SUM([.A1:.B2])", "A1:B2"),
        ("SUM([.B1:.C2])", "B1:C2"),
        ("SUM([.A1]:[.B2])", "A1"),
        ("SUM([.B:.B])", "B1:B1"),
    ] {
        let refused = held(&[two[0], two[1], ("#3", formula)]).unwrap_err();
        assert!(
            refused.ends_with(&format!(
                "not a tape: B3 reads {why}, and a tape reads only its own lines"
            )),
            "{formula}: {refused}"
        );
    }
    // A label that is not its line's, and one that is no name.
    for label in ["#3", "two words"] {
        let refused = held(&[two[0], (label, "2")]).unwrap_err();
        assert_eq!(refused, format!("not a tape: A2, {label}, is not a name"));
    }
    // A name with no named range, a stray one, and a number shown as something else.
    assert_eq!(
        held(&[two[0], ("vat", "2")]).unwrap_err(),
        "not a tape: its named ranges are not the names its lines have"
    );
    let named = |name: &str, target: &str| {
        let app = sheet(&[two[0], ("vat", "2"), ("#3", "vat*2")]);
        app.set_name(name, target).expect("a name");
        app
    };
    assert_eq!(
        opened(&named("vat", "[$Sheet1.$B$2]")).unwrap(),
        "    #1 1 → 1\n    #2 vat = 2 → 2\n    #3 vat*2 → 4\n"
    );
    assert_eq!(
        opened(&named("vat", "[$Sheet1.$B$1]")).unwrap_err(),
        "not a tape: its named ranges are not the names its lines have: vat"
    );
    let app = named("vat", "[$Sheet1.$B$2]");
    app.set_name("other", "1").expect("a name");
    assert_eq!(
        opened(&app).unwrap_err(),
        "not a tape: its named ranges are not the names its lines have: other"
    );
    for (row, why) in [
        (0, "B1's number format is not one a tape writes"),
        (2, "B3's number format is not the one its line has"),
    ] {
        let app = named("vat", "[$Sheet1.$B$2]");
        let date = preset(Kind::Date, 0, false, "");
        app.set_format(0, Pos::new(row, 1), Pos::new(row, 1), Some(date))
            .expect("a format");
        assert_eq!(opened(&app).unwrap_err(), format!("not a tape: {why}"));
    }
}

#[test]
fn a_tape_is_saved_and_opened_again() {
    let mut tape = Tape::default();
    assert!(tape.is_empty() && !tape.can_undo() && !tape.can_redo());
    tape.push("vat = 19%").expect("a line");
    assert!(!tape.is_empty() && tape.can_undo() && !tape.can_redo());
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("a tape.fods");
    tape.save(&path, Form::Flat).expect("saves");
    assert_eq!(
        Tape::open_file(&path).expect("a tape").lines(),
        tape.lines()
    );
    assert!(tape.undo());
    assert!(tape.is_empty() && !tape.can_undo() && tape.can_redo());
}
