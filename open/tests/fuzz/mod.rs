// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The properties the import fuzz targets hold (`fuzz/`), shared with `fuzz_findings.rs`, which
//! holds them over every input a run has found, on stable. A target is named for its function.

use std::io::Write as _;

/// The parts an `.xlsx` target's input is split into, in order.
const WORKBOOK: [&str; 6] = [
    "[Content_Types].xml",
    "_rels/.rels",
    "xl/workbook.xml",
    "xl/_rels/workbook.xml.rels",
    "xl/worksheets/sheet1.xml",
    "xl/sharedStrings.xml",
];

/// The parts a `.docx` target's input is split into, in order.
const WORD: [&str; 6] = [
    "[Content_Types].xml",
    "_rels/.rels",
    "word/document.xml",
    "word/_rels/document.xml.rels",
    "word/styles.xml",
    "word/numbering.xml",
];

/// Any parts of a workbook, NUL between them: no panic, and an import is flat ODF that reads.
pub fn xlsx(parts: &[u8]) {
    let package = zipped(&WORKBOOK, parts);
    if let Some(Ok(imported)) = grind_open::import("fuzz.xlsx", &package)
        && let Err(e) = grind_sheet::read_bytes("fuzz", &imported.odf)
    {
        panic!("the import does not read: {e}");
    }
}

/// [`xlsx`] for a Word document.
pub fn docx(parts: &[u8]) {
    let package = zipped(&WORD, parts);
    if let Some(Ok(imported)) = grind_open::import("fuzz.docx", &package)
        && let Err(e) = grind_text::read_bytes("fuzz", &imported.odf)
    {
        panic!("the import does not read: {e}");
    }
}

/// Any bytes as a CSV: no panic, and an import is flat ODF that reads.
pub fn csv(bytes: &[u8]) {
    if let Some(Ok(imported)) = grind_open::import("fuzz.csv", bytes)
        && let Err(e) = grind_sheet::read_bytes("fuzz", &imported.odf)
    {
        panic!("the import does not read: {e}");
    }
}

/// Any bytes as Markdown: no panic, and what opens is written flat and reads back.
pub fn markdown(bytes: &[u8]) {
    let Ok(doc) = grind_text::open_bytes("fuzz.md", bytes) else {
        return;
    };
    let flat = grind_text::write_bytes(&doc, grind_text::Form::Flat).expect("a document writes");
    if let Err(e) = grind_text::read_bytes("fuzz", &flat) {
        panic!("written flat, which does not read: {e}");
    }
}

/// A zip of `names`, each holding the next NUL-separated piece of `parts`; a fuzzer changing a
/// package's own bytes mostly breaks its checksums.
fn zipped(names: &[&str], parts: &[u8]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, part) in names.iter().zip(parts.split(|&b| b == 0)) {
        zip.start_file(*name, options).expect("in memory");
        zip.write_all(part).expect("in memory");
    }
    zip.finish().expect("in memory").into_inner()
}
