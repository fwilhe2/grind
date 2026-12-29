// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reading and writing ODF spreadsheets. **\[ODS\]** The ODS content model (§3), formulas (§4) and
//! the spreadsheet half of styles (§5), on `grind-core`'s generic modules, re-exported below.

mod charts;
pub(crate) mod conditional;
mod moved;
mod pages;
mod read;
pub(crate) use read::MAX_MATERIALISED_CELLS;
mod repeated;
pub(crate) mod settings;
pub(crate) mod source;
mod validations;
pub(crate) mod write;

/// `grind-core`'s generic modules, under the paths this crate's reader and writer use.
pub use grind_core::odf::{Form, context, names, package};

use crate::Result;
use crate::model::Document;

/// Read an ODF spreadsheet from bytes, in either the package (`.ods`) or flat (`.fods`)
/// form — sniffed from the content, not from a file name.
pub fn read(bytes: &[u8]) -> Result<Document> {
    let content = package::content_xml(bytes)?;
    match read_content(bytes, &content) {
        // Read again from XML that is whole, so that a save has something sound to splice into.
        Err(crate::Error::Odf(grind_core::Error::CutShort)) => {
            let mut doc = read_content(bytes, &context::mend(&content))?;
            doc.cut_short = true;
            Ok(doc)
        }
        read => read,
    }
}

/// [`read`] for a thread that has more to do (`context::parse_in_turns`).
pub async fn read_in_turns(bytes: &[u8], pause: &mut impl AsyncFnMut()) -> Result<Document> {
    let content = package::content_xml(bytes)?;
    let mut builder = before_body(bytes, &content);
    pause().await;
    match context::parse_in_turns(content, Box::new(read::Root), &mut builder, pause).await {
        Ok(()) => Ok(after_body(builder)),
        Err(grind_core::Error::CutShort) => read(bytes),
        Err(error) => Err(error.into()),
    }
}

/// [`read`], its body from `content`: the flat document or the package's `content.xml`.
fn read_content(bytes: &[u8], content: &[u8]) -> Result<Document> {
    let mut builder = before_body(bytes, content);
    context::parse(
        std::io::Cursor::new(content),
        Box::new(read::Root),
        &mut builder,
    )?;
    Ok(after_body(builder))
}

/// What the body is read into, knowing already what the other parts say.
fn before_body(bytes: &[u8], content: &[u8]) -> read::Builder {
    let mut builder = read::Builder::new();
    // Kept so a chart's `xlink:href` can be resolved against the archive it came from — a
    // package stores one as its own part rather than inline (`doc/chart-format.md`).
    if package::is_package(bytes) {
        builder.set_package(bytes.to_vec());
    }
    // Installed before parsing, because the cell contexts record their spans into it. For a
    // package its bytes are `content.xml`, and the whole archive rides along
    // (`envelope::repackage`).
    let mut source = source::Source::new(form_of(bytes), content.to_vec());
    if package::is_package(bytes) {
        source.package = Some(bytes.to_vec());
    }
    builder.doc.source = Some(Box::new(source));
    // `styles.xml` first, so a named style defined there is known when a cell references it
    // (`doc/ods-format.md` §5.1). A part that will not parse costs its styles, not the document.
    if let Some(styles) = package::styles_xml(bytes) {
        let _ = context::parse(
            std::io::Cursor::new(styles),
            Box::new(read::Root),
            &mut builder,
        );
    }
    // `settings.xml` before the body too, which is where each sheet's frozen panes are applied.
    // A flat document holds them in the same root, ahead of the body.
    if let Some(settings) = package::part(bytes, "settings.xml") {
        let _ = context::parse(
            std::io::Cursor::new(settings),
            Box::new(read::Root),
            &mut builder,
        );
    }
    builder
}

fn after_body(mut builder: read::Builder) -> Document {
    let locale = builder.doc.locale.clone();
    let chart_parts = std::mem::take(&mut builder.chart_parts);
    if let Some(source) = builder.doc.source.as_deref_mut() {
        source.locale = locale;
        source.chart_parts = chart_parts;
    }
    builder.doc
}

/// Serialise a document in the requested physical form.
fn form_of(bytes: &[u8]) -> Form {
    if package::is_package(bytes) {
        Form::Package
    } else {
        Form::Flat
    }
}

pub fn write(doc: &Document, form: Form) -> Result<Vec<u8>> {
    write::write(doc, form)
}
