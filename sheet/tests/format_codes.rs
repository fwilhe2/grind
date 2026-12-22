// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What Excel's format codes come to, held whole: each line of `tests/data/codes/codes.txt`, with
//! the format it is read as, what is lost of it and what it shows, in `told.txt` beside it.
//!
//! An answer that is meant to change: read the file the failing test writes under `target/`, then
//! copy it over the old one.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use grind_core::Form;
use grind_sheet::formula::date::DEFAULT_NULL_DATE as EPOCH;
use grind_sheet::numfmt::{Format, classify, narrower, of_code};
use grind_sheet::{App, CellValue, Pos, a1};
use serde_json::Value;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/codes")
        .join(name)
}

/// 2026-03-07 09:05:07.25 last but two, a Saturday.
const NUMBERS: [f64; 12] = [
    1_234_567.891,
    1234.5,
    250.0,
    5.0,
    1.0,
    0.004,
    0.0,
    -0.004,
    -5.0,
    -1234.5,
    46_088.378_556_134_26,
    0.75,
];

/// What `format` shows, and in which colour, for the numbers and then for everything else.
fn shown(out: &mut String, format: &Format) {
    let shown = |value: CellValue| {
        let color = format.color_of(&value).map(|c| format!(" in {c}"));
        format!(
            "{:?}{}",
            format.render(&value, EPOCH),
            color.unwrap_or_default()
        )
    };
    let numbers = NUMBERS.map(|n| shown(CellValue::Number(n)));
    let _ = writeln!(out, "  {}", numbers.join("  "));
    let others = [
        CellValue::Bool(true),
        CellValue::Bool(false),
        CellValue::Text("abc".into()),
        CellValue::Empty,
    ];
    let _ = writeln!(out, "  {}", others.map(shown).join("  "));
}

fn told(code: &str) -> String {
    let mut out = format!("{code}\n");
    let got = of_code(code);
    assert_eq!(got.kind, classify(code), "{code}");
    for lost in &got.lost {
        let _ = writeln!(out, "  loses {}", lost.label());
    }
    let Some(format) = got.format else {
        let _ = writeln!(out, "  no format, {:?}", got.kind);
        return out;
    };
    let mut value = serde_json::to_value(&format).expect("a format serializes");
    strip(&mut value);
    let _ = writeln!(out, "  {value}");
    if let Some(kind) = got.kind {
        let _ = writeln!(out, "  a {kind:?}");
    }
    if format.is_preset() {
        let _ = writeln!(out, "  a preset, {:?}", format.preset_params());
    }
    shown(&mut out, &format);
    out
}

/// `value` less what says nothing.
fn strip(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|_, v| !v.is_null() && *v != Value::Array(Vec::new()));
            fields.values_mut().for_each(strip);
        }
        Value::Array(entries) => entries.iter_mut().for_each(strip),
        _ => {}
    }
}

/// Fails unless `ours` is what `name` holds, writing it under `target/` when it is not.
fn held(name: &str, ours: &str) {
    let held = data(name);
    if std::fs::read_to_string(&held).unwrap_or_default() != ours {
        let new = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::write(&new, ours).expect("target is writable");
        panic!("{} against {}", held.display(), new.display());
    }
}

/// The formats a file spells, some of which no code can: a logical value's, text behind the
/// last digit.
#[test]
fn every_format_of_a_file_shows_what_it_did() {
    let bytes = std::fs::read(data("../reading/formats.fods")).expect("readable");
    let document = grind_sheet::read_bytes("", &bytes).expect("reads");
    let mut ours = String::new();
    for (pos, format) in document.sheets[0].formats() {
        let _ = writeln!(ours, "{}", a1::format(None, pos));
        shown(&mut ours, format);
    }
    held("formats.txt", &ours);
}

#[test]
fn every_code_comes_to_what_it_did() {
    let codes = std::fs::read_to_string(data("codes.txt")).expect("readable");
    let mut ours: String = codes.lines().map(told).collect();
    ours.push_str("too narrow for a number\n");
    for n in [
        1234.5678,
        -99.995,
        9.999_996,
        99_999_960.0,
        0.000_999_999_6,
        1.5e300,
        -2.5e-9,
    ] {
        let _ = writeln!(ours, "  {n}: {}", narrower(n, None).join("  "));
    }
    held("told.txt", &ours);
}

/// ODF spells "is not" `!=` where a code spells it `<>`.
#[test]
fn a_condition_is_written_as_odf_spells_it() {
    let app = App::new();
    let at = Pos::new(0, 0);
    app.set_cell(0, at, 5.0).expect("sets");
    let format = of_code("[<>5]\"other\";0").format;
    app.set_format(0, at, at, format.clone()).expect("sets");
    let bytes = app.save_bytes(Form::Flat).expect("saves");
    let text = String::from_utf8(bytes.clone()).expect("UTF-8");
    assert!(text.contains(r#"style:condition="value()!=5""#));
    let again = grind_sheet::read_bytes("", &bytes).expect("reads");
    assert_eq!(
        again.sheets[0].format(at).map(|f| &f.maps),
        format.as_ref().map(|f| &f.maps)
    );
}
