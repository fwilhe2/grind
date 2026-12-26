// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The properties the fuzz targets hold (`fuzz/`), shared with `fuzz_findings.rs`, which holds
//! them over every input a run has found, on stable. A target is named `text_` and its function.

use grind_text::{Form, projection, read_bytes, write_bytes};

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
        "application/vnd.oasis.opendocument.text",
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
    let Ok(doc) = projection::read(&format!("grind text\n{text}")) else {
        return;
    };
    let written = projection::project(&doc).into_text();
    let again = projection::read(&written)
        .unwrap_or_else(|e| panic!("written as {written:?}, which does not read: {e}"));
    assert_eq!(projection::project(&again).into_text(), written);
}
