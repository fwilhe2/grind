// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The properties the fuzz targets hold (`fuzz/`), shared with `fuzz_findings.rs`, which holds
//! them over every input a run has found, on stable. A target is named `sheet_` and its function, but `formula`.

use grind_sheet::formula::display::{from_display, pretty, to_display};
use grind_sheet::formula::lex::lex;
use grind_sheet::formula::parse::parse;
use grind_sheet::{App, Form, Pos, RecalcMode, Tape, projection, read_bytes, write_bytes};

/// Any text: no panic, and what parses reads back as the same tree, in the canonical form, in
/// the display form and laid out over lines.
pub fn formula(text: &str) {
    let _ = lex(text);
    if let Ok(expr) = parse(text) {
        let canonical = format!("={expr}");
        let again = parse(&canonical)
            .unwrap_or_else(|e| panic!("{text:?} wrote {canonical:?}, which does not parse: {e}"));
        assert_eq!(expr, again, "{text:?} wrote {canonical:?}");

        let display = to_display(text).expect("parsed above");
        let back = from_display(&display).unwrap_or_else(|e| {
            panic!("{text:?} displayed as {display:?}, which does not read: {e}")
        });
        assert_eq!(
            parse(&back).expect("from_display checks"),
            expr,
            "{text:?} displayed as {display:?}, read back as {back:?}",
        );
        for width in [0, 40] {
            let laid = pretty(&display, width).expect("reads, above");
            let back = from_display(&laid).unwrap_or_else(|e| {
                panic!("{text:?} laid out as {laid:?}, which does not read: {e}")
            });
            assert_eq!(
                parse(&back).expect("from_display checks"),
                expr,
                "{text:?} laid out as {laid:?}, read back as {back:?}",
            );
        }
    }
    if let Ok(canonical) = from_display(text) {
        let display = to_display(&canonical).unwrap_or_else(|e| {
            panic!("{text:?} read as {canonical:?}, which does not parse: {e}")
        });
        assert_eq!(
            from_display(&display).as_deref(),
            Ok(canonical.as_str()),
            "{text:?} read as {canonical:?}, displayed as {display:?}",
        );
    }
}

/// Any bytes: no panic, and a document that reads is written in every form and reads back.
pub fn document(bytes: &[u8]) {
    let Ok(doc) = read_bytes("fuzz", bytes) else {
        return;
    };
    for form in [Form::Flat, Form::Package, Form::Projection] {
        if let Ok(written) = write_bytes(&doc, form)
            && let Err(e) = read_bytes("fuzz", &written)
        {
            panic!("written as {form:?}, which does not read: {e}");
        }
    }
}

/// [`document`] for a `content.xml`, packaged: a fuzzer changing the package's bytes mostly breaks
/// its checksums.
pub fn content(xml: &str) {
    let package = grind_core::odf::package::write_package(
        "application/vnd.oasis.opendocument.spreadsheet",
        xml,
        None,
        &[],
    )
    .expect("packaging writes to memory");
    document(&package);
}

/// Any text as a projection's lines: no panic, and what reads is written in one spelling, which
/// reads as the same document.
pub fn projection(text: &str) {
    let Ok(doc) = projection::read(&format!("grind spreadsheet\n{text}")) else {
        return;
    };
    let written = projection::project(&doc).into_text();
    let again = projection::read(&written)
        .unwrap_or_else(|e| panic!("written as {written:?}, which does not read: {e}"));
    assert_eq!(projection::project(&again).into_text(), written);
}

/// Any formula, in a cell beside numbers, texts, dates and an error: it is computed, or refused,
/// without a panic. What it comes to is the loops' to say.
pub fn evaluate(formula: &str) {
    let app = App::new();
    let cells = [
        "1",
        "-2.5",
        "0",
        "1e300",
        "text",
        "TRUE",
        "2026-02-28",
        "a*",
        "",
        "=1/0",
        "12",
        "0.1",
    ];
    for (n, cell) in (0..).zip(cells) {
        app.enter(0, Pos::new(n % 4, n / 4), cell, RecalcMode::No)
            .expect("a cell of the sheet");
    }
    if app.set_formula(0, Pos::new(1, 4), formula).is_ok() {
        let _ = app.recalc();
    }
}

/// Any text as HTML from a clipboard: no panic, and the table in it is typed into the sheet or
/// refused.
pub fn html(text: &str) {
    if let Some(rows) = grind_core::table_from_html(text) {
        let _ = App::new().enter_range(0, Pos::new(0, 0), &rows, RecalcMode::Document);
    }
}

/// Any text typed into a tape, a line at a time: no panic, and a tape that saves opens again with
/// as many lines.
pub fn tape(text: &str) {
    let mut tape = Tape::new(None);
    for line in text.lines() {
        let _ = tape.spans(line, Some(line.len()));
        let _ = tape.push(line);
    }
    let _ = tape.lines();
    let Ok(doc) = tape.promote() else {
        return;
    };
    let saved = write_bytes(&doc, Form::Flat).expect("a tape's sheet writes");
    let opened =
        Tape::open_bytes(&saved).unwrap_or_else(|e| panic!("saved, which does not open: {e}"));
    assert_eq!(
        opened.len(),
        tape.len(),
        "lines lost on the way through a file"
    );
}
