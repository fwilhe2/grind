// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What is read out of a file, held whole: `tests/data/reading/*.fods`, each with everything the
//! model holds of it in a `.txt` beside it, one line for each cell's formula, format or look.
//!
//! A reading that is meant to change: read the one the failing test writes under `target/`, then
//! copy it over the old one.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use grind_sheet::Document;
use serde_json::Value;

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/reading")
}

/// `value` less every field that says nothing.
fn said(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(_, value)| !value.is_null())
            .map(|(field, value)| (field.clone(), said(value)))
            .collect(),
        Value::Array(entries) => entries.iter().map(said).collect(),
        value => value.clone(),
    }
}

/// The entries of a field that holds several: what each is kept by, and what it is.
fn entries(value: &Value) -> Vec<(String, &Value)> {
    match value {
        // A cell's: its position, then what it has.
        Value::Array(entries) => entries
            .iter()
            .enumerate()
            .map(|(i, entry)| match entry.as_array().map(Vec::as_slice) {
                Some([at, held]) if at.get("row").is_some() => {
                    (format!("r{} c{}", at["row"], at["col"]), held)
                }
                _ => (i.to_string(), entry),
            })
            .collect(),
        Value::Object(fields) => {
            let mut entries: Vec<_> = fields.iter().map(|(k, v)| (k.clone(), v)).collect();
            entries.sort_by_key(|(key, _)| key.parse::<u32>().unwrap_or_default());
            entries
        }
        value => vec![(String::new(), value)],
    }
}

/// Each field of a sheet that says something, an entry to a line, and entries in a row that are
/// alike on one.
fn describe(out: &mut String, sheet: &Value) {
    for (field, value) in sheet.as_object().expect("a sheet has fields") {
        if field == "origin" {
            continue;
        }
        let entries = entries(value);
        for alike in entries.chunk_by(|(_, a), (_, b)| a == b) {
            let held = alike[0].1;
            let places: Vec<&str> = alike.iter().map(|(place, _)| place.as_str()).collect();
            let _ = match places.as_slice() {
                [first, .., last] if places.len() > 12 => {
                    writeln!(out, "  {field} {first} to {last}, {} {held}", places.len())
                }
                places => writeln!(out, "  {field} {} {held}", places.join(", ")),
            };
        }
    }
}

fn reading(document: &Document) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "epoch {} century {} locale {:?} size {:?}",
        document.null_date, document.null_year, document.locale, document.default_font_size
    );
    for (name, expression) in &document.names {
        let spelled = document.name_spellings.get(name);
        let _ = writeln!(out, "name {name} {spelled:?} {expression}");
    }
    for sheet in &document.sheets {
        let _ = writeln!(out, "sheet");
        let value = serde_json::to_value(sheet).expect("a sheet serializes");
        describe(&mut out, &said(&value));
    }
    out
}

#[test]
fn everything_read_is_what_it_was() {
    let mut wrong = Vec::new();
    let written = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reading");
    std::fs::create_dir_all(&written).expect("target is writable");
    for entry in std::fs::read_dir(data()).expect("the documents are there") {
        let path = entry.expect("readable").path();
        if path.extension().is_none_or(|e| e != "fods") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("readable");
        let document = grind_sheet::read_bytes("", &bytes).expect("reads");
        let ours = reading(&document);
        let held = path.with_extension("txt");
        if std::fs::read_to_string(&held).unwrap_or_default() != ours {
            let name = held.file_name().expect("has a name");
            std::fs::write(written.join(name), ours).expect("target is writable");
            wrong.push(name.to_owned());
        }
    }
    assert!(wrong.is_empty(), "read differently: {wrong:?}");
}
