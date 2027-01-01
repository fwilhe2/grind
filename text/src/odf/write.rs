// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Serialising a text document back to ODF. **\[ODT\]** Packaging, the manifest and escaping are
//! `grind-core`'s; this is the `office:text` content model. Both forms share one content writer,
//! differing only in the root element and whether `office:mimetype` is on it. Minimal (§1.4, R3):
//! a namespace is declared only if the document uses it, so a new document is a handful of lines.
//!
//! * Whitespace is re-encoded as elements: a consumer collapses whitespace in character data, so
//!   the writer turns spaces, tabs and newlines into `text:s`, `text:tab` and `text:line-break`
//!   (`doc/odt-format.md` §3.3).
//! * Lists are rebuilt from block depths, opening an element where the depth rises and closing
//!   where it falls.

use std::fmt::Write as _;

use grind_core::Result;
use grind_core::odf::envelope;
use grind_core::odf::names::{DRAW, FO, OFFICE, STYLE, SVG, TABLE, TEXT, XLINK};
use grind_core::odf::package::{VERSION, write_package};
use grind_core::odf::xml::{self, esc};
use grind_core::tr;

use crate::model::{Block, BlockKind, Document, Run};
use crate::numbering;
use crate::style::CharStyle;
use crate::table_look::{Axis, Line, Lines};

pub use grind_core::Form;

/// The media type, byte for byte; readers sniff it at a fixed offset in a package (§1.1).
pub const MIMETYPE: &str = "application/vnd.oasis.opendocument.text";

pub fn write(doc: &Document, form: Form) -> Result<Vec<u8>> {
    // The projection is not XML; it leaves here, at the crate's one door out (`doc/dsl.md` §9).
    if form == Form::Projection {
        return Ok(crate::projection::save(doc));
    }
    // A save into the other form of the file this document came from is a save into its own form,
    // with every guard, moved across by `forms::convert`, which carries every part.
    if let Some(source) = doc.source.as_deref()
        && source.form != form
        && source.form != Form::Projection
    {
        let own = write(doc, source.form)?;
        let converted = grind_core::odf::forms::convert(&own, form)?;
        verify(doc, &converted)?;
        return Ok(converted);
    }
    // The file this document came from, when it is being saved in the same form.
    let source = doc.source.as_deref().filter(|source| source.form == form);

    // R6 first: a document whose blocks were only edited in place goes back as its file with those
    // elements replaced. Otherwise the body regenerates and is merged into the original
    // (`envelope::merge`), keeping what the model does not own.
    let content = if let Some(spliced) = splice(doc, form) {
        spliced
    } else {
        let reserved =
            source.map_or_default(|source| envelope::automatic_style_names(&source.bytes));
        let generated = content(doc, form, source, &reserved);
        match source.and_then(|source| envelope::merge(&source.bytes, generated.as_bytes())) {
            Some(merged) => merged,
            // An original too broken to merge into: write a whole document of our own, every
            // style declared.
            None => content(doc, form, None, &reserved).into_bytes(),
        }
    };
    // A page set here is written into the part its layout lives in: the document itself when it
    // is flat, `styles.xml` in a package.
    // So is `Preformatted Text`, which LibreOffice does not supply (fact 95).
    let preformatted = wears_preformatted(doc);
    let mut content = content;
    if form == Form::Flat {
        if doc.edits.page {
            content = with_page(&content, doc)?;
        }
        if preformatted {
            content = with_preformatted(&content)?;
        }
    }
    let styles = if (doc.edits.page || preformatted) && form == Form::Package {
        let original = source
            .and_then(|source| source.package.as_deref())
            .and_then(|package| grind_core::odf::package::part(package, "styles.xml"));
        let added = original.is_none();
        let mut part = original.unwrap_or_else(|| page_styles_part().into_bytes());
        if doc.edits.page {
            part = with_page(&part, doc)?;
        }
        if preformatted {
            part = with_preformatted(&part)?;
        }
        Some((part, added))
    } else {
        None
    };
    // Check whatever touched somebody's file before it replaces it: unreadable output, or output
    // that drops what the model never read, is refused.
    if let Some(source) = source {
        envelope::check_against(&source.bytes, &content)?;
        // A table of contents made again was generated; what it was made of is not the file's.
        let mut gone: Vec<std::ops::Range<usize>> = doc
            .blocks
            .iter()
            .filter(|block| made_again(block))
            .filter_map(|block| block.generated.as_ref()?.contents.as_ref()?.origin)
            .filter_map(|at| Some(source.siblings.get(at)?.range.clone()))
            .collect();
        // A table none of whose blocks are left was deleted, its styles' names with it.
        let left: std::collections::HashSet<_> = doc.blocks.iter().map(|block| block.id).collect();
        let deleted = source
            .tables
            .values()
            .filter(|table| !table.blocks.iter().any(|id| left.contains(id)));
        gone.extend(deleted.filter_map(|table| table.range.clone()));
        for (name, look) in &doc.table_looks {
            if let (Some(lines), Some(table)) = (&look.lines, source.tables.get(name)) {
                gone.extend(lines_gone(doc, source, name, table, lines));
            }
        }
        let (before, after) = (cells_alike(&source.bytes), cells_alike(&content));
        let lost = envelope::losses_allowing(&before, &after, &owned, &gone)?;
        if !lost.is_empty() {
            let lost = grind_core::odf::losses_in_words(&lost, &lost_thing);
            return Err(grind_core::Error::WouldLose(lost));
        }
    }
    let bytes = match (form, source.and_then(|source| source.package.as_deref())) {
        (Form::Package, Some(original)) => match styles {
            Some((styles, added)) => {
                let entry = "<manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>".to_owned();
                let entries = if added { vec![entry] } else { Vec::new() };
                envelope::repackage(
                    original,
                    &content,
                    &[("styles.xml".to_owned(), styles)],
                    &[],
                    &entries,
                )?
            }
            None => envelope::repackage(original, &content, &[], &[], &[])?,
        },
        (Form::Package, None) => write_package(
            MIMETYPE,
            &String::from_utf8_lossy(&content),
            styles
                .as_ref()
                .map(|(styles, _)| String::from_utf8_lossy(styles))
                .as_deref(),
            &[],
        )?,
        _ => content,
    };
    // Check the bytes that will be written, package and all: a picture's `xlink:href` names a
    // package part.
    if source.is_some() {
        verify(doc, &bytes)?;
    }
    Ok(bytes)
}

/// What a save would lose of a text document, for a person. An attribute alone is the look or place
/// of something that stays.
fn lost_thing(element: &str, attribute: Option<&str>) -> Option<&'static str> {
    if element.starts_with("field:") {
        return Some(tr!("form fields"));
    }
    if element.starts_with("table:") || element.starts_with("loext:table") {
        return Some(tr!("tables"));
    }
    Some(match (element, attribute) {
        ("draw:frame" | "draw:image", Some(_)) => tr!("the place, size or name of a frame"),
        ("text:a", Some(_)) => tr!("the style or name of a link"),
        ("text:a", None) => tr!("links"),
        ("text:bookmark" | "text:bookmark-start" | "text:bookmark-end", _) => tr!("bookmarks"),
        ("text:reference-mark" | "text:reference-mark-start" | "text:reference-mark-end", _) => {
            tr!("places that cross-references point to")
        }
        ("text:hidden-paragraph" | "text:hidden-text" | "text:conditional-text", _) => {
            tr!("text hidden by a condition")
        }
        ("text:section", _) => tr!("sections"),
        ("text:drop-down" | "text:text-input", _) => tr!("form fields"),
        (mark, _) if mark.contains("-index-mark") || mark.starts_with("text:toc-mark") => {
            tr!("index entries")
        }
        _ => return None,
    })
}

/// `xml` with covered cells named as the others are, every byte where it was: merging and
/// splitting move a cell's attributes from one element to the other, which loses none.
fn cells_alike(xml: &[u8]) -> Vec<u8> {
    let named = ("table:covered-table-cell", "table:table-cell        ");
    match std::str::from_utf8(xml) {
        Ok(text) => text.replace(named.0, named.1).into_bytes(),
        Err(_) => xml.to_vec(),
    }
}

/// What is about to replace somebody's file, read back, with every block's kind, table cell and
/// text compared with the document — so a splice that kept the file's bytes where it should have
/// written the model's cannot quietly undo an edit.
fn verify(doc: &Document, content: &[u8]) -> Result<()> {
    let refuse = |why: String| -> Result<()> {
        Err(grind_core::Error::Refused(format!(
            "not saved: the file would not read back as the document ({why}) — this is a bug"
        )))
    };
    let back = match super::read(content) {
        Ok(back) => back,
        Err(error) => return refuse(error.to_string()),
    };
    if back.blocks.len() != doc.blocks.len() {
        return refuse(format!(
            "{} blocks, not {}",
            back.blocks.len(),
            doc.blocks.len()
        ));
    }
    for (i, (mine, theirs)) in doc.blocks.iter().zip(&back.blocks).enumerate() {
        if mine.kind != theirs.kind || mine.text() != theirs.text() {
            return refuse(format!("block p{}", i + 1));
        }
        let cell = |b: &Block| {
            let mut cell = b.cell.clone()?;
            cell.columns_spanned = cell.columns_spanned.max(1);
            cell.rows_spanned = cell.rows_spanned.max(1);
            Some(cell)
        };
        if cell(mine) != cell(theirs) {
            return refuse(format!("block p{}'s table cell", i + 1));
        }
        let heading = |doc: &Document, block: &Block| {
            let cell = block.cell.as_ref()?;
            let look = doc.table_looks.get(&cell.table)?;
            look.header_rows.contains(&cell.row).then_some(())
        };
        if heading(doc, mine) != heading(&back, theirs) {
            return refuse(format!("whether block p{} is in a heading row", i + 1));
        }
    }
    for table in doc.blocks.iter().filter_map(|block| block.cell.as_ref()) {
        let columns = |doc: &Document| {
            let look = doc.table_looks.get(&table.table);
            look.map_or_default(|look| look.columns.clone())
        };
        if !crate::table_look::same_shares(&columns(doc), &columns(&back)) {
            return refuse(format!("the column widths of {}", table.table));
        }
    }
    Ok(())
}

/// The page's attributes on `style:page-layout-properties`, as Writer writes them
/// (`doc/odt-format.md` §5c fact 59): the page as it lies, its orientation, the four margins.
fn page_attributes(page: &grind_core::page::PageGeometry) -> Vec<(String, Option<String>)> {
    let cm = |mm: f64| format!("{}cm", (mm / 10.0 * 1000.0).round() / 1000.0);
    let orientation = if page.width > page.height {
        "landscape"
    } else {
        "portrait"
    };
    [
        ("fo:page-width", cm(page.width)),
        ("fo:page-height", cm(page.height)),
        ("style:print-orientation", orientation.to_owned()),
        ("fo:margin-top", cm(page.top)),
        ("fo:margin-bottom", cm(page.bottom)),
        ("fo:margin-left", cm(page.left)),
        ("fo:margin-right", cm(page.right)),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), Some(value)))
    .collect()
}

/// `bytes` — a flat document, or a package's `styles.xml` — with `doc`'s page in it: written over
/// its layout's attributes where it has one, and changing nothing else (R6); else, in a file that
/// states no page at all, a layout and a `Standard` master page wearing it added.
fn with_page(bytes: &[u8], doc: &Document) -> Result<Vec<u8>> {
    let refuse = |why: &str| {
        Err(grind_core::Error::Refused(format!(
            "the page was not set: {why}"
        )))
    };
    let Some(page) = doc.page else {
        return Ok(bytes.to_vec());
    };
    let attributes = page_attributes(&page);
    let order = [
        "style:page-layout-properties",
        "style:header-style",
        "style:footer-style",
    ];
    if let Some(range) = doc
        .page_layout
        .as_deref()
        .and_then(|name| envelope::page_layout_range(bytes, name))
    {
        let Some(element) = std::str::from_utf8(&bytes[range.clone()])
            .ok()
            .and_then(|element| {
                envelope::patch_style(
                    element,
                    &[],
                    &[("style:page-layout-properties", attributes.clone())],
                    &order,
                )
            })
        else {
            return refuse("its page layout could not be read");
        };
        let mut out = bytes.to_vec();
        out.splice(range, element.into_bytes());
        return Ok(out);
    }
    if envelope::top_element(bytes, "master-styles").is_some() {
        return refuse("its master pages name a page layout that is not there");
    }
    let taken = envelope::automatic_style_names(bytes);
    let name = (1..=u32::MAX)
        .map(|n| format!("pm{n}"))
        .find(|name| !taken.contains(name))
        .unwrap_or_default();
    let properties: String = attributes
        .iter()
        .filter_map(|(key, value)| Some(format!(" {key}=\"{}\"", esc(value.as_deref()?))))
        .collect();
    let layout = format!(
        "<style:page-layout style:name=\"{name}\"><style:page-layout-properties{properties}/></style:page-layout>"
    );
    let master = format!(
        "<office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"{name}\"/></office:master-styles>"
    );
    let text = String::from_utf8_lossy(bytes);
    let master_at = match envelope::top_element(bytes, "body") {
        Some((body, _)) => body.start,
        None => match text.rfind("</office:document-styles>") {
            Some(at) => at,
            None => return refuse("there is nowhere to put a master page"),
        },
    };
    // Each insertion at a position after the next one's, so none moves another.
    let mut inserts: Vec<(std::ops::Range<usize>, String)> = vec![(master_at..master_at, master)];
    match (
        envelope::automatic_styles_end(bytes),
        envelope::top_element(bytes, "automatic-styles"),
    ) {
        (Some(end), _) => inserts.push((end..end, layout)),
        (None, Some((empty, _))) => inserts.push((
            empty,
            format!("<office:automatic-styles>{layout}</office:automatic-styles>"),
        )),
        (None, None) => inserts.push((
            master_at..master_at,
            format!("<office:automatic-styles>{layout}</office:automatic-styles>"),
        )),
    }
    match style_namespaces(bytes) {
        Ok(Some(root)) => inserts.push(root),
        Ok(None) => {}
        Err(()) => return refuse("it spells the style namespaces with other prefixes"),
    }
    Ok(spliced(bytes, inserts))
}

/// The root's start tag declaring `style:` and `fo:` where `bytes` does not; `Err` when it binds
/// either prefix to another namespace.
fn style_namespaces(
    bytes: &[u8],
) -> std::result::Result<Option<(std::ops::Range<usize>, String)>, ()> {
    let mut declare = Vec::new();
    for (uri, prefix) in [(STYLE, "style"), (FO, "fo")] {
        match envelope::prefix_for(bytes, uri).as_deref() {
            Some(found) if found == prefix => {}
            Some(_) => return Err(()),
            None => declare.push((format!("xmlns:{prefix}"), uri)),
        }
    }
    if declare.is_empty() {
        return Ok(None);
    }
    let Some((_, root)) = ["body", "master-styles", "automatic-styles", "styles"]
        .into_iter()
        .find_map(|local| envelope::top_element(bytes, local))
    else {
        return Ok(None);
    };
    let tag = String::from_utf8_lossy(&bytes[root.clone()]).into_owned();
    let changes: Vec<(&str, Option<&str>)> = declare
        .iter()
        .map(|(name, uri)| (name.as_str(), Some(*uri)))
        .collect();
    Ok(Some((root, envelope::set_attributes(&tag, &changes))))
}

/// `bytes` with each insertion made, the later ones first so none moves another.
fn spliced(bytes: &[u8], mut inserts: Vec<(std::ops::Range<usize>, String)>) -> Vec<u8> {
    inserts.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    let mut out = bytes.to_vec();
    for (range, xml) in inserts {
        out.splice(range, xml.into_bytes());
    }
    out
}

/// Writer's `Preformatted Text`, which it does not supply for a file that wears the style without
/// declaring it (`doc/odt-format.md` §5c fact 95).
const PREFORMATTED: &str = "<style:style style:name=\"Preformatted_20_Text\" \
     style:display-name=\"Preformatted Text\" style:family=\"paragraph\">\
     <style:paragraph-properties fo:margin-top=\"0cm\" fo:margin-bottom=\"0cm\"/>\
     <style:text-properties fo:font-family=\"monospace\"/></style:style>";

/// Whether a paragraph of `doc` wears `Preformatted Text`, as a fenced block does.
fn wears_preformatted(doc: &Document) -> bool {
    doc.blocks
        .iter()
        .any(|block| crate::markdown::is_preformatted(block.style.as_deref()))
}

/// `bytes` — a flat document, or a package's `styles.xml` — declaring `Preformatted Text` in
/// `office:styles` when it does not already; nothing else changes (R6).
fn with_preformatted(bytes: &[u8]) -> Result<Vec<u8>> {
    let refuse = |why: &str| {
        Err(grind_core::Error::Refused(format!(
            "the code block's style was not declared: {why}"
        )))
    };
    let styles = envelope::top_element(bytes, "styles");
    if let Some((range, _)) = &styles
        && String::from_utf8_lossy(&bytes[range.clone()])
            .contains("style:name=\"Preformatted_20_Text\"")
    {
        return Ok(bytes.to_vec());
    }
    let mut inserts = Vec::new();
    if let Some((range, _)) = styles {
        let element = &bytes[range.clone()];
        if element.ends_with(b"/>") {
            inserts.push((
                range,
                format!("<office:styles>{PREFORMATTED}</office:styles>"),
            ));
        } else {
            let at = range.start + element.iter().rposition(|c| *c == b'<').unwrap_or(0);
            inserts.push((at..at, PREFORMATTED.to_owned()));
        }
    } else {
        let text = String::from_utf8_lossy(bytes);
        let Some(at) = ["automatic-styles", "master-styles", "body"]
            .into_iter()
            .find_map(|local| envelope::top_element(bytes, local).map(|(r, _)| r.start))
            .or_else(|| text.rfind("</office:document-styles>"))
        else {
            return refuse("there is nowhere to put it");
        };
        inserts.push((
            at..at,
            format!("<office:styles>{PREFORMATTED}</office:styles>"),
        ));
    }
    match style_namespaces(bytes) {
        Ok(Some(root)) => inserts.push(root),
        Ok(None) => {}
        Err(()) => return refuse("it spells the style namespaces with other prefixes"),
    }
    Ok(spliced(bytes, inserts))
}

/// A `styles.xml` stating only the page, for a package that has none.
fn page_styles_part() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document-styles xmlns:office=\"{OFFICE}\" xmlns:style=\"{STYLE}\" xmlns:fo=\"{FO}\" office:version=\"{VERSION}\"></office:document-styles>\n"
    )
}

/// Whether a body key ([`envelope::body_vocabulary`]) is this writer's to change: an element of
/// `doc/text-core.md`'s scope line, or an attribute the model carries or puts back (`Origin`, a
/// spliced block's kept attributes). Anything else going down refuses the save.
fn owned(key: &str) -> bool {
    let (element, attribute) = match key.split_once('@') {
        Some((element, attribute)) => (element, Some(attribute)),
        None => (key, None),
    };
    let name = |uri: &str, local: &str| format!("{{{uri}}}{local}");
    let is = |uri: &str, locals: &[&str]| locals.iter().any(|local| element == name(uri, local));
    let modelled = is(
        TEXT,
        &["p", "h", "list", "list-item", "list-header", "span", "s"],
    ) || is(
        TEXT,
        &["tab", "line-break", "a", "bookmark", "soft-page-break"],
    ) || is(DRAW, &["frame", "image"])
        || is(OFFICE, &["binary-data", "text"])
        || is(TABLE, &["table", "table-column", "table-row", "table-cell"])
        || is(TABLE, &["covered-table-cell", "table-header-rows"]);
    // A footnote or field is kept whole (`Run::Note`, `Run::Kept`) and written back as the
    // file's bytes, so one that is gone was erased.
    let kept = is(TEXT, &["note", "note-citation", "note-body"])
        || is(TEXT, super::read::FIELDS)
        || is(OFFICE, &["annotation", "annotation-end"])
        || is(TEXT, &["change", "change-start", "change-end"])
        || is(DUBLIN_CORE, &["creator", "date"]);
    if kept {
        return true;
    }
    let Some(attribute) = attribute else {
        return modelled;
    };
    // LibreOffice's revision-save ids: editing-session bookkeeping, recomputed on its next save.
    if attribute.starts_with(&format!("{{{OFFICEOOO}}}")) {
        return true;
    }
    let attr = |uri: &str, local: &str| attribute == name(uri, local);
    match () {
        // A block's own element: the model writes it, and its other attributes are put back
        // verbatim.
        () if is(TEXT, &["p", "h"]) => true,
        // A list opens with the attributes its `text:list` had in the file (`Origin::list`).
        () if is(TEXT, &["list", "list-item", "list-header"]) => true,
        () if is(TEXT, &["span"]) => attr(TEXT, "style-name"),
        () if is(TEXT, &["s"]) => attr(TEXT, "c"),
        () if is(TEXT, &["bookmark"]) => attr(TEXT, "name"),
        // A hyperlink's target is the model's; how a viewer opens it is a hint.
        () if is(TEXT, &["a"]) => {
            attr(XLINK, "href")
                || attr(XLINK, "type")
                || attr(XLINK, "show")
                || attr(OFFICE, "target-frame-name")
        }
        () if is(DRAW, &["frame"]) => {
            attr(SVG, "width") || attr(SVG, "height") || attr(TEXT, "anchor-type")
        }
        // A package's picture is written back inline, so where it was stored goes.
        () if is(DRAW, &["image"]) => {
            attr(DRAW, "mime-type") || attribute.starts_with(&format!("{{{XLINK}}}"))
        }
        () if is(TABLE, &["table"]) => attr(TABLE, "name"),
        () if is(TABLE, &["table-column"]) => attr(TABLE, "number-columns-repeated"),
        () if is(TABLE, &["table-cell"]) => {
            attr(TABLE, "number-columns-spanned")
                || attr(TABLE, "number-rows-spanned")
                || attr(TABLE, "number-columns-repeated")
        }
        // The model holds each of the repeated rows and cells.
        () if is(TABLE, &["covered-table-cell"]) => attr(TABLE, "number-columns-repeated"),
        () if is(TABLE, &["table-row"]) => attr(TABLE, "number-rows-repeated"),
        () => false,
    }
}

/// Dublin Core — a comment's author and date (`dc:creator`, `dc:date` inside an
/// `office:annotation`).
const DUBLIN_CORE: &str = "http://purl.org/dc/elements/1.1/";

/// LibreOffice's own namespace for editing-session bookkeeping (`officeooo:rsid`).
const OFFICEOOO: &str = "http://openoffice.org/2009/office";

/// The file this document was read from, with the edited blocks put back in place. `None` means
/// regenerate, never failure; `odf::source` explains each boundary.
fn splice(doc: &Document, form: Form) -> Option<Vec<u8>> {
    let source = doc.source.as_deref()?;
    // Saving as the other form is a conversion, not an edit.
    if source.form != form {
        return None;
    }
    // The block sequence moved, so the file's structure and the model's no longer correspond.
    // A table of contents made again is a new element, which only a regenerated body writes.
    if doc.edits.structural || doc.blocks.iter().any(made_again) {
        return None;
    }
    // A document that never had an image never declared `draw:`, and a splice never touches the
    // root tag, so a first image regenerates — as does a first size or alternative text in a file
    // declaring `draw:` but not `svg:`.
    let declares = |uri: &str| source.bytes.windows(uri.len()).any(|w| w == uri.as_bytes());
    let images = || doc.blocks.iter().flat_map(|b| b.runs.iter());
    if images().any(|r| matches!(r, Run::Image { .. })) && !declares(DRAW) {
        return None;
    }
    if images().any(|r| {
        matches!(r, Run::Image { width, height, title, description, .. }
            if width.is_some() || height.is_some() || title.is_some() || description.is_some())
    }) && !declares(SVG)
    {
        return None;
    }
    // Likewise `xlink:` for a document's first link, or the spliced `text:a` would name an unbound
    // prefix.
    if doc
        .blocks
        .iter()
        .flat_map(|b| b.runs.iter())
        .any(|r| matches!(r, Run::Text { href: Some(_), .. }))
        && !declares(XLINK)
    {
        return None;
    }

    // Every character style the edited blocks need, under the name this file gives it; a
    // formatting the file has no name for cannot be spliced. Only the edited blocks: an untouched
    // block goes back as its own bytes, so a run without an exact twin among the file's automatic
    // styles must not turn an untouched save into a regenerate (`tdf97879.odt`).
    let mut pool = Pool::spliced(
        styled(
            doc.blocks
                .iter()
                .filter(|block| doc.edits.blocks.contains(&block.id))
                .flat_map(|block| block.runs.iter()),
        ),
        source,
    )?;
    // A page break made here is a style declared beside the file's own, in its prefixes.
    let broken = || {
        doc.blocks
            .iter()
            .filter(|block| block.page_break && doc.edits.blocks.contains(&block.id))
    };
    if broken().next().is_some() {
        if !spells_styles(&source.bytes) {
            return None;
        }
        let taken = envelope::automatic_style_names(&source.bytes);
        pool.add_breaks(broken(), doc, Some(source), &taken);
    }
    // A formatting the file has no style for is declared at the end of its own automatic styles —
    // the one splice site outside the body — so a click on Bold stays a splice.
    let mut patches: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let declarations = pool.declarations();
    if !declarations.is_empty() {
        let at = envelope::automatic_styles_end(&source.bytes)?;
        patches.push((at..at, declarations));
    }

    // The elements to rewrite. An edited block in no element the file spelled means regenerating
    // rather than a document half in its original bytes.
    for block in &doc.blocks {
        if !doc.edits.blocks.contains(&block.id) {
            continue;
        }
        let at = source.blocks.get(&block.id)?;
        // A block that moved into or out of a list, to another depth, from bullets to numbers or
        // into another cell needs surrounding elements the splice does not touch.
        let depth = match block.kind {
            BlockKind::ListItem { .. } if !numbering::as_read(doc, block) => return None,
            BlockKind::ListItem { depth, .. } => depth,
            _ => 0,
        };
        if depth != at.depth || block.cell != at.cell {
            return None;
        }
        // The element of a repeated row or cell is that of every copy.
        let repeated = |cell: &crate::model::Cell| {
            let table = source.tables.get(&cell.table)?;
            let tags = [
                table.rows.get(&cell.row),
                table.cells.get(&(cell.row, cell.column)),
            ];
            let mut tags = tags.into_iter().flatten();
            tags.any(|tag| xml::attribute_ending(tag, "-repeated").is_some())
                .then_some(())
        };
        if at.cell.as_ref().and_then(repeated).is_some() {
            return None;
        }
        let mut out = String::new();
        // No indentation: the bytes before the element are the file's own.
        paragraph(&mut out, block, String::new(), &at.keep, &pool);
        patches.push((at.range.clone(), out.trim_end().to_owned()));
    }
    // An edited block whose id no longer appears (a `SetBlock` that replaced the id) would leave a
    // stale element; `structural` catches sequence changes and this catches identity changes.
    if doc
        .edits
        .blocks
        .iter()
        .any(|id| source.blocks.contains_key(id) && !doc.blocks.iter().any(|b| b.id == *id))
    {
        return None;
    }

    // In file order. Siblings never overlap, but a corrupt span would tangle bytes, so it is
    // refused.
    patches.sort_by_key(|(range, _)| range.start);
    if patches
        .array_windows()
        .any(|[prev, next]| prev.0.end > next.0.start)
    {
        return None;
    }

    let mut out = Vec::with_capacity(source.bytes.len());
    let mut at = 0usize;
    for (range, text) in patches {
        out.extend_from_slice(source.bytes.get(at..range.start)?);
        out.extend_from_slice(text.as_bytes());
        at = range.end;
    }
    out.extend_from_slice(source.bytes.get(at..)?);
    Some(out)
}

/// Which namespaces a document's content actually needs (§1.4).
struct Used {
    xlink: bool,
    /// `style:` and `fo:`, which arrive together: everything written in either is a `style:style`
    /// of `fo:` properties.
    styles: bool,
    /// `draw:` and `svg:`, which arrive together: an image's frame and its size.
    image: bool,
    /// `table:`, in a document with a table — the spreadsheet's vocabulary (`doc/text-core.md`).
    table: bool,
}

impl Used {
    fn of(doc: &Document, pool: &Pool) -> Self {
        let runs = || doc.blocks.iter().flat_map(|b| b.runs.iter());
        Used {
            xlink: runs().any(|r| matches!(r, Run::Text { href: Some(_), .. })),
            styles: !pool.is_empty(),
            image: runs().any(|r| matches!(r, Run::Image { .. })),
            table: doc.blocks.iter().any(|b| b.cell.is_some()),
        }
    }
}

/// The character styles a document's runs need, each under the name it is written with. ODF puts
/// formatting on a `style:style` named from a `text:span`, so direct formatting means inventing
/// names, pooled so a thousand bold words share one declaration. A style here never inherits: a
/// run with a named style gets a span for the name around the span for the formatting
/// ([`crate::odf::source::Source::style_named`]).
#[derive(Default)]
struct Pool {
    /// Formatting to the name it is written under, in the order names were handed out.
    entries: Vec<(CharStyle, String)>,
    /// Names the file already declares, whose declarations are left as the file spells them.
    declared: std::collections::HashSet<String>,
    /// The file's own picture frames by what each read as ([`super::source::Source::frames`]),
    /// each handed out once so two identical pictures do not share one `draw:name`.
    frames: Vec<(u64, String, String)>,
    used: std::cell::RefCell<Vec<bool>>,
    /// New styles built from the one their run was read from, by name: that element renamed with
    /// only the changed properties rewritten, so unread superscript, language or letter spacing
    /// survive Bold.
    patched: std::collections::HashMap<String, String>,
    /// The style each column of a table given widths here is written under, by table; declared
    /// among `paragraphs`.
    columns: std::collections::HashMap<String, Vec<String>>,
    /// The automatic paragraph styles page breaks made here are written under: the style a broken
    /// block wears, the name its break is written as, and that style's declaration.
    breaks: Vec<(Option<String>, String, String)>,
    /// The paragraph styles a table of contents made here wears, declared as the file has none.
    paragraphs: Vec<String>,
    /// How each list item is written.
    items: std::collections::HashMap<crate::model::BlockId, Item>,
}

/// How a list item, or a heading read inside a list, is written, from its place in the document
/// (`crate::numbering::places`).
#[derive(Default)]
struct Item {
    /// A heading's depth in the lists around it (`doc/odt-format.md` §5c fact 23); a list item
    /// has its own.
    heading_depth: usize,
    /// The list style its list wears.
    style: Option<String>,
    /// Whether that is still the list the file had it in.
    as_read: bool,
    /// Which numbering it counts in (`crate::numbering::Place`).
    chain: usize,
    header: bool,
    /// A later paragraph of the item before it.
    later: bool,
    start: Option<u32>,
    /// The number it is shown with, where that is not the one its style starts a list at.
    number: Option<u32>,
}

/// [`Pool::items`] of a document.
fn items_of(doc: &Document) -> std::collections::HashMap<crate::model::BlockId, Item> {
    doc.blocks
        .iter()
        .zip(numbering::places(doc, usize::MAX))
        .filter_map(|(block, place)| {
            let mark = doc.list_marks.get(&block.id);
            let heading_depth = match block.kind {
                BlockKind::ListItem { .. } => 0,
                BlockKind::Heading { .. } => mark?.in_list? as usize,
                BlockKind::Paragraph => return None,
            };
            let header = mark.is_some_and(|mark| mark.header);
            let first = place.style.as_ref().map_or(1, |(style, level)| {
                numbering::named(doc, style).map_or(1, |style| style.start(*level))
            });
            let item = Item {
                heading_depth,
                style: place.style.map(|(style, _)| style),
                as_read: numbering::as_read(doc, block),
                chain: place.chain,
                header,
                later: !header
                    && match heading_depth {
                        0 => place.label.as_deref() == Some("") && mark.is_some(),
                        _ => mark.is_some_and(|mark| !mark.first),
                    },
                start: mark.and_then(|mark| mark.start),
                number: place.number.filter(|&number| number != first),
            };
            Some((block.id, item))
        })
        .collect()
}

impl Pool {
    /// Every distinct formatting in the document, named `T1`, `T2`, … in order of first
    /// appearance, so one document saves to the same bytes twice. Written for a file it came from,
    /// a formatting the file declares keeps its name, and a new one never takes a name in
    /// `reserved` — the file's automatic styles, which survive beside these (`envelope::merge`).
    fn of(
        doc: &Document,
        source: Option<&super::source::Source>,
        reserved: &std::collections::HashSet<String>,
    ) -> Self {
        let mut pool = Pool::default();
        let mut names = (1..=u32::MAX).map(|n| format!("T{n}"));
        let mut fresh = |entries: &[(CharStyle, String)]| {
            names
                .find(|name| {
                    !reserved.contains(name) && !entries.iter().any(|(_, taken)| taken == name)
                })
                .unwrap_or_default()
        };
        for props in props_of(doc) {
            if pool.name(props).is_some() {
                continue;
            }
            // Formatting read from a style that says more than the model: its own name while the
            // model's part is unchanged, else a style built from it.
            if let Some(base) = source.and_then(|source| source.base_of(props)) {
                if base.props == *props {
                    pool.declared.insert(base.name.clone());
                    pool.entries.push((props.clone(), base.name.clone()));
                    continue;
                }
                let name = fresh(&pool.entries);
                if let Some(element) = source.and_then(|source| based(source, base, props, &name)) {
                    pool.patched.insert(name.clone(), element);
                }
                pool.entries.push((props.clone(), name));
                continue;
            }
            let reused = source
                .and_then(|source| source.style_named(props))
                .filter(|name| !pool.entries.iter().any(|(_, taken)| taken == name));
            let name = match reused {
                Some(name) => {
                    pool.declared.insert(name.to_owned());
                    name.to_owned()
                }
                None => fresh(&pool.entries),
            };
            pool.entries.push((props.clone(), name));
        }
        if let Some(source) = source {
            pool.take_frames(source);
        }
        pool
    }

    /// Remember the file's own frames, so [`Pool::frame`] can write one back.
    fn take_frames(&mut self, source: &super::source::Source) {
        self.frames = source
            .frames
            .iter()
            .filter_map(|(key, range, caption)| {
                let bytes = source.bytes.get(range.clone())?;
                Some((
                    *key,
                    std::str::from_utf8(bytes).ok()?.to_owned(),
                    caption.clone(),
                ))
            })
            .collect();
        self.used = std::cell::RefCell::new(vec![false; self.frames.len()]);
    }

    /// The file's own `draw:frame` for this image run, if the file spelled one that read as
    /// exactly this picture, it has not been written yet, and its caption still begins `after`,
    /// the text following the run; with the caption's length in characters, which the frame
    /// writes and the text after it then must not.
    fn frame(&self, run: &Run, after: &str) -> Option<(&str, usize)> {
        let key = super::source::image_key(run)?;
        let mut used = self.used.borrow_mut();
        let at = self
            .frames
            .iter()
            .enumerate()
            .position(|(i, (k, _, caption))| {
                *k == key && !used[i] && after.starts_with(caption.as_str())
            })?;
        used[at] = true;
        let (_, xml, caption) = &self.frames[at];
        Some((xml, caption.chars().count()))
    }

    /// The pool built only from names `source` declares, or `None` when the document needs a
    /// formatting the file has no name for. A splice replaces block elements only, so the names it
    /// uses must already be in the file.
    fn spliced<'a>(
        needed: impl Iterator<Item = &'a CharStyle>,
        source: &super::source::Source,
    ) -> Option<Self> {
        let mut pool = Pool::default();
        let reserved = envelope::automatic_style_names(&source.bytes);
        let standard = spells_styles(&source.bytes);
        let mut next = 1;
        let mut fresh = |pool: &Pool| loop {
            let name = format!("T{next}");
            next += 1;
            if !reserved.contains(&name) && !pool.entries.iter().any(|(_, n)| *n == name) {
                break name;
            }
        };
        for props in needed {
            if pool.name(props).is_some() {
                continue;
            }
            match source.base_of(props) {
                // Unchanged formatting from a style the model does not wholly read: its name.
                Some(base) if base.props == *props => {
                    pool.declared.insert(base.name.clone());
                    pool.entries.push((props.clone(), base.name.clone()));
                }
                // Changed: a style built from that one, declared beside the file's own.
                Some(base) => {
                    let name = fresh(&pool);
                    pool.patched
                        .insert(name.clone(), based(source, base, props, &name)?);
                    pool.entries.push((props.clone(), name));
                }
                None => match source.style_named(props) {
                    Some(name) => {
                        pool.declared.insert(name.to_owned());
                        pool.entries.push((props.clone(), name.to_owned()));
                    }
                    // A formatting the file has no style for: one of this writer's own.
                    None if standard => {
                        let name = fresh(&pool);
                        pool.entries.push((props.clone(), name));
                    }
                    None => return None,
                },
            }
        }
        pool.take_frames(source);
        Some(pool)
    }

    /// Every style this pool declares that the file does not, as `style:style` elements for a
    /// splice to insert into the file's `office:automatic-styles`.
    fn declarations(&self) -> String {
        let mut out: String = self
            .breaks
            .iter()
            .map(|(_, _, element)| element.as_str())
            .collect();
        for (props, name) in &self.entries {
            if self.declared.contains(name) {
                continue;
            }
            match self.patched.get(name) {
                Some(element) => out.push_str(element),
                None => {
                    let _ = write!(
                        out,
                        "<style:style style:name=\"{}\" style:family=\"text\">\
                         <style:text-properties{}/></style:style>",
                        esc(name),
                        props.attributes()
                    );
                }
            }
        }
        out
    }

    fn name(&self, props: &CharStyle) -> Option<&str> {
        self.entries
            .iter()
            .find(|(style, _)| style.same(props))
            .map(|(_, name)| name.as_str())
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.breaks.is_empty() && self.paragraphs.is_empty()
    }

    /// The name a block wearing `style` is written under when a page break was made before it.
    fn break_name(&self, style: Option<&str>) -> Option<&str> {
        self.breaks
            .iter()
            .find(|(worn, ..)| worn.as_deref() == style)
            .map(|(_, name, _)| name.as_str())
    }

    /// A style for each column of the tables whose columns were given widths here, copied from the
    /// one the file gave the column where it has one.
    fn add_columns(
        &mut self,
        doc: &Document,
        source: Option<&super::source::Source>,
        taken: &std::collections::HashSet<String>,
    ) {
        let mut names = (1..=u32::MAX)
            .map(|n| format!("TC{n}"))
            .filter(|name| !taken.contains(name));
        let tables: std::collections::BTreeSet<&str> = doc
            .blocks
            .iter()
            .filter_map(|block| Some(block.cell.as_ref()?.table.as_str()))
            .collect();
        for table in tables {
            let recorded = source.and_then(|source| source.tables.get(table));
            let Some(shares) = widened(doc, table, recorded) else {
                continue;
            };
            let worn: Vec<Option<&str>> = recorded
                .map_or_default(|recorded| column_tags(&recorded.columns))
                .into_iter()
                .flat_map(|(_, repeated, style)| std::iter::repeat_n(style, repeated))
                .collect();
            let (width, total) = (doc.table_width(table), shares.iter().sum::<f64>());
            let styles = shares
                .iter()
                .zip(relative_widths(shares))
                .enumerate()
                .map(|(at, (share, relative))| {
                    let name = names.next().unwrap_or_default();
                    let worn = worn.get(line_of(doc, table, Axis::Columns, at).like as usize);
                    let worn = worn.copied().flatten();
                    let width = share / total * width;
                    self.paragraphs
                        .push(column_style(source, worn, &name, width, relative));
                    name
                })
                .collect();
            self.columns.insert(table.to_owned(), styles);
        }
    }

    /// A style for each distinct style the `broken` blocks wear (`doc/odt-format.md` §5c fact 58):
    /// the file's own automatic style copied with `fo:break-before`, so what it says beside the
    /// break stays said, or one parented on the named style. Each new name is `P` and a number
    /// nothing in `taken` has. A file's style that cannot be copied gives way to its parent.
    fn add_breaks<'a>(
        &mut self,
        broken: impl Iterator<Item = &'a Block>,
        doc: &Document,
        source: Option<&super::source::Source>,
        taken: &std::collections::HashSet<String>,
    ) {
        let mut next = 1;
        for block in broken {
            if self.break_name(block.style.as_deref()).is_some() {
                continue;
            }
            if let Some(name) = worn_break(doc, block.style.as_deref()) {
                self.breaks
                    .push((block.style.clone(), name.to_owned(), String::new()));
                continue;
            }
            let name = loop {
                let name = format!("P{next}");
                next += 1;
                if !taken.contains(&name)
                    && !doc.paragraph_styles.contains_key(&name)
                    && !self.breaks.iter().any(|(_, used, _)| *used == name)
                {
                    break name;
                }
            };
            let own = block
                .style
                .as_deref()
                .and_then(|worn| Some((worn, doc.paragraph_styles.get(worn)?)))
                .filter(|(_, style)| style.automatic);
            let copied = own.and_then(|(worn, _)| broken_copy(source?, worn, &name));
            let element = copied.unwrap_or_else(|| {
                let parent = match own {
                    Some((_, style)) => style.parent.as_deref(),
                    None => block.style.as_deref(),
                };
                let parent = parent.map_or(String::new(), |parent| {
                    format!(
                        " style:parent-style-name=\"{}\"",
                        esc(&crate::style::xml_name(parent))
                    )
                });
                format!(
                    "<style:style style:name=\"{}\" style:family=\"paragraph\"{parent}>\
                     <style:paragraph-properties fo:break-before=\"page\"/></style:style>",
                    esc(&name)
                )
            });
            self.breaks.push((block.style.clone(), name, element));
        }
    }
}

/// What a column style says of a column `width` millimetres wide, whose relative width is `share`
/// (`doc/odt-format.md` §5c fact 100).
fn column_style(
    source: Option<&super::source::Source>,
    worn: Option<&str>,
    name: &str,
    width: f64,
    share: u32,
) -> String {
    let says = [
        ("style:column-width", Some(format!("{:.3}cm", width / 10.0))),
        ("style:rel-column-width", Some(format!("{share}*"))),
        ("style:use-optimal-column-width", None),
    ];
    let copied = || {
        let source = source?;
        if envelope::prefix_for(&source.bytes, STYLE).as_deref() != Some("style") {
            return None;
        }
        let range = envelope::automatic_style_range(&source.bytes, "table-column", worn?)?;
        envelope::patch_style(
            std::str::from_utf8(source.bytes.get(range)?).ok()?,
            &[("style:name", Some(name))],
            &[(
                "style:table-column-properties",
                says.iter()
                    .map(|(name, value)| ((*name).to_owned(), value.clone()))
                    .collect(),
            )],
            &["style:table-column-properties"],
        )
    };
    copied().unwrap_or_else(|| {
        let says: String = says
            .iter()
            .filter_map(|(name, value)| Some(format!(" {name}=\"{}\"", value.as_ref()?)))
            .collect();
        format!(
            "<style:style style:name=\"{name}\" style:family=\"table-column\">\
             <style:table-column-properties{says}/></style:style>"
        )
    })
}

/// `shares` as whole numbers adding up to 65535, as Writer writes them, none of them 0.
fn relative_widths(shares: &[f64]) -> Vec<u32> {
    const WHOLE: f64 = 65535.0;
    let total: f64 = shares.iter().sum();
    let mut before = 0.0;
    shares
        .iter()
        .map(|share| {
            let edge = |at: f64| (at / total * WHOLE).round() as u32;
            let from = edge(before);
            before += share;
            (edge(before) - from).max(1)
        })
        .collect()
}

/// An automatic style another block already wears that says nothing but a page break over
/// `parent`: what a break over `parent` is written under rather than another copy of it.
fn worn_break<'a>(doc: &'a Document, parent: Option<&str>) -> Option<&'a str> {
    let only_break = crate::paragraph::ParagraphProps {
        break_before: Some("page".to_owned()),
        ..Default::default()
    };
    doc.paragraph_styles
        .iter()
        .filter(|(name, style)| {
            style.automatic
                && style.parent.as_deref() == parent
                && style.props == only_break
                && doc
                    .blocks
                    .iter()
                    .any(|block| block.style.as_deref() == Some(name.as_str()))
        })
        .map(|(name, _)| name.as_str())
        .min()
}

/// Whether a file calls the namespaces of a style `style:` and `fo:`, as this writer does.
fn spells_styles(file: &[u8]) -> bool {
    let calls = |uri, prefix| envelope::prefix_for(file, uri).as_deref() == Some(prefix);
    calls(STYLE, "style") && calls(FO, "fo")
}

/// The file's automatic paragraph style `worn`, renamed `name`, with a page break before
/// (`envelope::patch_style`). `None` when the file spells `style:` or `fo:` otherwise or the
/// element is not there.
fn broken_copy(source: &super::source::Source, worn: &str, name: &str) -> Option<String> {
    if !spells_styles(&source.bytes) {
        return None;
    }
    let range = envelope::automatic_style_range(&source.bytes, "paragraph", worn)?;
    let element = std::str::from_utf8(source.bytes.get(range)?).ok()?;
    envelope::patch_style(
        element,
        &[("style:name", Some(name))],
        &[(
            "style:paragraph-properties",
            vec![("fo:break-before".to_owned(), Some("page".to_owned()))],
        )],
        &["style:paragraph-properties", "style:text-properties"],
    )
}

/// `base`'s element in the file, renamed `name`, with what differs from `props` rewritten
/// (`envelope::patch_style`). `None` when the file spells `style:` or `fo:` with other prefixes or
/// the element is missing, and the run gets a style of its own.
fn based(
    source: &super::source::Source,
    base: &super::source::TextStyle,
    props: &CharStyle,
    name: &str,
) -> Option<String> {
    if !spells_styles(&source.bytes) {
        return None;
    }
    let range = envelope::automatic_style_range(&source.bytes, "text", &base.name)?;
    let element = std::str::from_utf8(source.bytes.get(range)?).ok()?;
    envelope::patch_style(
        element,
        &[("style:name", Some(name))],
        &[("style:text-properties", props.patch_against(&base.props))],
        &["style:text-properties"],
    )
}

/// Every non-plain run formatting in the document, in document order.
fn props_of(doc: &Document) -> impl Iterator<Item = &CharStyle> {
    styled(doc.blocks.iter().flat_map(|block| block.runs.iter()))
}

/// The formatting of `runs` that takes a style to write: their own, and that of the text of a
/// note edited since it was read, which is written from the model as well.
fn styled<'a>(runs: impl Iterator<Item = &'a Run>) -> impl Iterator<Item = &'a CharStyle> {
    runs.flat_map(|run| {
        let notes = match run {
            Run::Note(note) if note.xml.is_none() => note.paragraphs.as_slice(),
            _ => &[],
        };
        let looks = notes
            .iter()
            .flat_map(|paragraph| paragraph.looks.iter().map(|look| &look.props));
        run.props().into_iter().chain(looks)
    })
    .filter(|props| props.needs_style())
}

/// The `content.xml` payload, which in the flat form is the whole document.
fn content(
    doc: &Document,
    form: Form,
    source: Option<&super::source::Source>,
    reserved: &std::collections::HashSet<String>,
) -> String {
    let root = match form {
        Form::Package => "office:document-content",
        // The projection never reaches here — `write` refuses it before there is any XML.
        Form::Flat | Form::Projection => "office:document",
    };
    // An index's generated entries are not written as blocks while the file's element can go
    // back whole; a table of contents made again is written from its blocks.
    let carried = |block: &Block| block.generated.as_ref().is_some_and(|g| g.carried);
    let without;
    let doc = if doc.blocks.iter().any(carried) {
        let mut copy = doc.clone();
        copy.blocks.retain(|block| !carried(block));
        without = copy;
        &without
    } else {
        doc
    };
    let mut pool = Pool::of(doc, source, reserved);
    pool.paragraphs = contents_styles(doc, reserved);
    pool.add_columns(doc, source, reserved);
    pool.add_breaks(
        doc.blocks.iter().filter(|block| block.page_break),
        doc,
        source,
        reserved,
    );
    let mut used = Used::of(doc, &pool);
    pool.items = items_of(doc);
    let lists = list_styles(&pool, reserved);
    used.styles |= !lists.is_empty();

    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = write!(
        out,
        "<{root} xmlns:office=\"{OFFICE}\" xmlns:text=\"{TEXT}\""
    );
    // `xlink:` appears only in a document that links to something.
    if used.xlink {
        let _ = write!(out, " xmlns:xlink=\"{XLINK}\"");
    }
    // `style:` and `fo:` only in one that formats something.
    if used.styles {
        let _ = write!(out, " xmlns:style=\"{STYLE}\" xmlns:fo=\"{FO}\"");
    }
    // `draw:` and `svg:` only in one that has a picture in it.
    if used.image {
        let _ = write!(out, " xmlns:draw=\"{DRAW}\" xmlns:svg=\"{SVG}\"");
    }
    // `table:` only in one that has a table in it.
    if used.table {
        let _ = write!(out, " xmlns:table=\"{TABLE}\"");
    }
    let _ = write!(out, " office:version=\"{VERSION}\"");
    if form == Form::Flat {
        let _ = write!(out, " office:mimetype=\"{MIMETYPE}\"");
    }
    out.push_str(">\n");
    automatic_styles(&mut out, &pool, &lists);
    out.push_str(" <office:body>\n  <office:text>\n");
    let origin = source.map(|source| {
        let mut origin = Origin::new(source, &doc.edits.blocks);
        // The elements tables of contents made again replace.
        origin.replaced = doc
            .blocks
            .iter()
            .filter_map(|block| block.generated.as_ref()?.contents.as_ref()?.origin)
            .collect();
        origin
    });
    body(&mut out, doc, &pool, origin.as_ref());
    out.push_str("  </office:text>\n </office:body>\n");
    let _ = writeln!(out, "</{root}>");
    out
}

/// The declarations of the list styles the lists made here wear ([`numbering::ours`]), for those
/// the file has none of. A list from the file keeps its own (`Origin::list`); without one
/// LibreOffice draws no mark at all (`doc/odt-format.md` §5c fact 15).
fn list_styles(pool: &Pool, reserved: &std::collections::HashSet<String>) -> Vec<String> {
    [false, true]
        .into_iter()
        .map(numbering::ours)
        .filter(|(name, _)| {
            !reserved.contains(*name)
                && pool
                    .items
                    .values()
                    .any(|i| i.style.as_deref() == Some(name))
        })
        .map(|(name, style)| list_style(name, style))
        .collect()
}

/// One `text:list-style` of this suite's own, in LibreOffice's label-alignment form.
fn list_style(name: &str, style: &numbering::ListStyle) -> String {
    let mut out = format!("<text:list-style style:name=\"{name}\">");
    for (level, label) in &style.levels {
        let margin = style
            .indents
            .get(level)
            .and_then(|indent| indent.margin_left.as_deref())
            .unwrap_or_default();
        let (tag, says) = match label {
            numbering::Level::Bullet(bullet) => {
                ("bullet", format!("text:bullet-char=\"{}\"", esc(bullet)))
            }
            numbering::Level::Number { format, suffix, .. } => (
                "number",
                format!(
                    "style:num-suffix=\"{}\" style:num-format=\"{}\"",
                    esc(suffix),
                    esc(format)
                ),
            ),
        };
        let _ = write!(
            out,
            "<text:list-level-style-{tag} text:level=\"{level}\" {says}>\
             <style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\">\
             <style:list-level-label-alignment text:label-followed-by=\"listtab\" \
             text:list-tab-stop-position=\"{margin}\" fo:text-indent=\"-0.635cm\" \
             fo:margin-left=\"{margin}\"/></style:list-level-properties>\
             </text:list-level-style-{tag}>"
        );
    }
    out.push_str("</text:list-style>");
    out
}

/// Whether `block` is an entry of a table of contents made again here.
fn made_again(block: &Block) -> bool {
    block.generated.as_ref().is_some_and(|g| !g.carried)
}

/// The declarations of the styles tables of contents made here wear, for those the file has none
/// of (`crate::app::contents`).
fn contents_styles(doc: &Document, reserved: &std::collections::HashSet<String>) -> Vec<String> {
    let mut names: Vec<&str> = doc
        .blocks
        .iter()
        .filter(|block| made_again(block))
        .filter_map(|block| block.style.as_deref())
        .chain(
            doc.blocks
                .iter()
                .filter_map(|block| block.generated.as_ref()?.contents.as_ref())
                .flat_map(|c| c.styles.iter().chain([&c.title_style]))
                .filter_map(Option::as_deref),
        )
        .filter(|name| crate::app::contents::is_ours(name) && !reserved.contains(*name))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .filter_map(|name| {
            let style = doc.paragraph_styles.get(name)?;
            Some(crate::app::contents::declaration(name, style))
        })
        .collect()
}

/// The `office:automatic-styles` block — one `style:style` per distinct run formatting — ahead of
/// `office:body`, so a name is declared before a span uses it.
fn automatic_styles(out: &mut String, pool: &Pool, lists: &[String]) {
    if lists.is_empty()
        && pool.paragraphs.is_empty()
        && pool.breaks.iter().all(|(_, _, element)| element.is_empty())
        && pool
            .entries
            .iter()
            .all(|(_, name)| pool.declared.contains(name))
    {
        return;
    }
    out.push_str(" <office:automatic-styles>\n");
    for element in lists.iter().chain(&pool.paragraphs) {
        let _ = writeln!(out, "  {element}");
    }
    for (_, _, element) in pool
        .breaks
        .iter()
        .filter(|(_, _, element)| !element.is_empty())
    {
        let _ = writeln!(out, "  {element}");
    }
    for (props, name) in &pool.entries {
        if pool.declared.contains(name) {
            continue;
        }
        if let Some(element) = pool.patched.get(name) {
            let _ = writeln!(out, "  {element}");
            continue;
        }
        let _ = writeln!(
            out,
            "  <style:style style:name=\"{}\" style:family=\"text\">",
            esc(name)
        );
        let _ = writeln!(out, "   <style:text-properties{}/>", props.attributes());
        out.push_str("  </style:style>\n");
    }
    out.push_str(" </office:automatic-styles>\n");
}

/// The body: runs of ordinary blocks and the tables between them. Two folds over one flat
/// sequence: `text:list` from block depths and `table:table` from cell coordinates
/// (`crate::model::Cell`). Tables are the outer fold, since a cell holds blocks and a list item
/// holds no table.
fn body(out: &mut String, doc: &Document, pool: &Pool, origin: Option<&Origin>) {
    // What the file had in its body without a block, by the index of the block it now follows
    // (`None` for before every block).
    let placed = origin.map_or_default(|origin| origin.placements(doc));
    let carry = |out: &mut String, after: Option<usize>| {
        for bytes in placed.get(&after).into_iter().flatten() {
            let _ = writeln!(out, "{}{bytes}", pad(3, origin));
        }
    };
    carry(out, None);

    // The sections open in the output, outermost first; each unit is wrapped in its first block's
    // sections, closing and opening only the difference.
    let mut open: Vec<usize> = Vec::new();
    let mut index = 0;
    while index < doc.blocks.len() {
        let wanted = section_path(doc, doc.blocks[index].section);
        let keep = open.iter().zip(&wanted).take_while(|(a, b)| a == b).count();
        while open.len() > keep {
            open.pop();
            let _ = writeln!(out, "{}</text:section>", pad(3, origin));
        }
        // An untouched section goes back as the file's own bytes.
        if let (Some(&outer), Some(origin)) = (wanted.get(keep), origin)
            && let Some(bytes) = untouched_section(doc, outer, index, origin)
        {
            let _ = writeln!(out, "{}{bytes}", pad(3, Some(origin)));
            let held = doc.sections[outer].blocks.len();
            for i in index..index + held {
                carry(out, Some(i));
            }
            index += held;
            continue;
        }
        for &section in &wanted[keep..] {
            let _ = writeln!(out, "{}{}", pad(3, origin), doc.sections[section].start);
            open.push(section);
        }
        let here = doc.blocks[index].section;
        if let Some(generated) = doc.blocks[index].generated.as_deref() {
            let end = doc.blocks[index..]
                .iter()
                .position(|block| {
                    block
                        .generated
                        .as_ref()
                        .is_none_or(|g| g.index != generated.index)
                        || block.section != here
                })
                .map_or(doc.blocks.len(), |offset| index + offset);
            table_of_contents(out, &doc.blocks[index..end], pool, origin);
            carry(out, Some(end - 1));
            index = end;
        } else if let Some(range) = doc.table(index) {
            // An untouched table goes back as the file's own bytes.
            match origin.and_then(|origin| untouched_table(doc, range.clone(), origin)) {
                Some(bytes) => {
                    let _ = writeln!(out, "{}{bytes}", pad(3, origin));
                }
                None => table(out, doc, range.clone(), pool, origin),
            }
            for i in range.clone() {
                carry(out, Some(i));
            }
            index = range.end;
        } else {
            let mut end = doc.blocks[index..]
                .iter()
                .position(|block| {
                    block.cell.is_some() || block.section != here || block.generated.is_some()
                })
                .map_or(doc.blocks.len(), |offset| index + offset);
            // A kept element after one of these blocks ends the run, so a list it followed
            // closes before it as in the file.
            if let Some(at) = (index..end).find(|i| placed.contains_key(&Some(*i))) {
                end = at + 1;
            }
            blocks(out, &doc.blocks[index..end], 0, pool, origin);
            carry(out, Some(end - 1));
            index = end;
        }
    }
    for _ in open {
        let _ = writeln!(out, "{}</text:section>", pad(3, origin));
    }
}

/// A table of contents made again: the file's element's start tag and source when it was read
/// from one, written in this writer's prefixes, else its own; its title in a `text:index-title`;
/// its entries as paragraphs.
fn table_of_contents(out: &mut String, list: &[Block], pool: &Pool, origin: Option<&Origin>) {
    let Some(contents) = list[0].generated.as_ref().and_then(|g| g.contents.as_ref()) else {
        blocks(out, list, 0, pool, origin);
        return;
    };
    let kept = contents
        .origin
        .zip(origin)
        .and_then(|(at, origin)| kept_contents(origin.source, at));
    let (start, source) = kept.unwrap_or_else(|| {
        (
            "<text:table-of-content text:name=\"Contents\">".to_owned(),
            crate::app::contents::source_element(contents),
        )
    });
    let name = xml::attribute(&start, "text:name")
        .unwrap_or("Contents")
        .to_owned();
    let _ = writeln!(out, "{}{start}", pad(3, origin));
    let _ = writeln!(out, "{}{source}", pad(4, origin));
    let _ = writeln!(out, "{}<text:index-body>", pad(4, origin));
    let (title, entries) = if contents.title.is_empty() {
        (&list[..0], list)
    } else {
        list.split_at(1)
    };
    if !title.is_empty() {
        let _ = writeln!(
            out,
            "{}<text:index-title text:name=\"{name}_Head\">",
            pad(5, origin),
        );
        blocks(out, title, 3, pool, origin);
        let _ = writeln!(out, "{}</text:index-title>", pad(5, origin));
    }
    blocks(out, entries, 2, pool, origin);
    let _ = writeln!(out, "{}</text:index-body>", pad(4, origin));
    let _ = writeln!(out, "{}</text:table-of-content>", pad(3, origin));
}

/// The start tag and `text:table-of-content-source` of the file's table of contents at sibling
/// `at`, when it spells them with this writer's prefixes.
fn kept_contents(source: &super::source::Source, at: usize) -> Option<(String, String)> {
    let bytes =
        std::str::from_utf8(source.bytes.get(source.siblings.get(at)?.range.clone())?).ok()?;
    let start = bytes.get(..grind_core::odf::xml::tag_end(bytes.as_bytes(), 0)?)?;
    let from = bytes.find("<text:table-of-content-source")?;
    let close = "</text:table-of-content-source>";
    let (source, _) = bytes.get(from..)?.split_once(close)?;
    Some((start.to_owned(), format!("{source}{close}")))
}

/// The file's own bytes for the section at `section`, when the blocks from `index` on are
/// exactly the blocks it held, in order, and none of them has been edited.
fn untouched_section<'a>(
    doc: &Document,
    section: usize,
    index: usize,
    origin: &Origin<'a>,
) -> Option<&'a str> {
    let info = doc.sections.get(section)?;
    let held = doc.blocks.get(index..index + info.blocks.len())?;
    let same = held.len() == info.blocks.len()
        && held
            .iter()
            .zip(&info.blocks)
            .all(|(block, id)| block.id == *id && origin.untouched(block));
    if !same || held.is_empty() {
        return None;
    }
    std::str::from_utf8(origin.source.bytes.get(info.range.clone()?)?).ok()
}

/// The file's own bytes for the table occupying `range`, when it holds exactly the blocks it
/// was read with, in order, none of them edited.
fn untouched_table<'a>(
    doc: &Document,
    range: std::ops::Range<usize>,
    origin: &Origin<'a>,
) -> Option<&'a str> {
    let name = &doc.blocks[range.start].cell.as_ref()?.table;
    let recorded = origin.source.tables.get(name)?;
    let held = &doc.blocks[range];
    let same = !held.is_empty()
        && held.len() == recorded.blocks.len()
        && held
            .iter()
            .zip(&recorded.blocks)
            .all(|(block, id)| block.id == *id && origin.untouched(block));
    let headed = doc
        .table_looks
        .get(name)
        .is_none_or(|look| look.header_rows == recorded.header_rows && look.lines.is_none());
    if !same || !headed || widened(doc, name, Some(recorded)).is_some() {
        return None;
    }
    std::str::from_utf8(origin.source.bytes.get(recorded.range.clone()?)?).ok()
}

/// The shares the columns of table `name` have, when they are not what the file's own column
/// styles say, or for a table no file spelled, equal.
fn widened<'a>(
    doc: &'a Document,
    name: &str,
    recorded: Option<&super::source::TableSource>,
) -> Option<&'a [f64]> {
    let columns = &doc.table_looks.get(name)?.columns;
    // A new column has the style, and so the share, of the one it is like.
    let says = recorded.map_or_default(|recorded| {
        (0..columns.len())
            .map(|at| line_of(doc, name, Axis::Columns, at).like as usize)
            .filter_map(|like| recorded.shares.get(like).copied())
            .collect::<Vec<f64>>()
    });
    let same = crate::table_look::same_shares(columns, &says);
    (!same && !columns.is_empty()).then_some(columns)
}

/// Where the row or column at `at` of table `name` is in the file.
fn line_of(doc: &Document, name: &str, axis: Axis, at: usize) -> Line {
    let lines = doc
        .table_looks
        .get(name)
        .and_then(|look| look.lines.as_ref());
    let own = Line {
        like: at as u32,
        new: false,
    };
    lines.map_or(own, |lines| match axis {
        Axis::Rows => lines.row(at as u32),
        Axis::Columns => lines.column(at as u32),
    })
}

/// The rows, columns and cells of the file's `table` that table `name` has no more, now that its
/// rows and columns are `lines` of it.
fn lines_gone(
    doc: &Document,
    source: &super::source::Source,
    name: &str,
    table: &super::source::TableSource,
    lines: &Lines,
) -> Vec<std::ops::Range<usize>> {
    use std::collections::HashSet;
    let Some(range) = table.range.clone() else {
        return Vec::new();
    };
    let named = |block: &Block| block.cell.as_ref().is_some_and(|cell| cell.table == name);
    let blocks = doc
        .blocks
        .iter()
        .position(named)
        .and_then(|at| doc.table(at));
    let (rows, columns) = blocks.map_or((0, 0), |blocks| doc.table_extent(blocks));
    // A table may declare more columns than its cells fill.
    let columns = columns.max(doc.table_looks[name].columns.len() as u32);
    let of = |lines: &mut dyn Iterator<Item = Line>| -> HashSet<u32> {
        lines
            .filter(|line| !line.new)
            .map(|line| line.like)
            .collect()
    };
    let has_rows = of(&mut (0..rows).map(|row| lines.row(row)));
    let has_columns = of(&mut (0..columns).map(|column| lines.column(column)));
    let has_cells: HashSet<(u32, u32)> = (0..rows)
        .flat_map(|row| (0..columns).map(move |column| (row, column)))
        .map(|(row, column)| lines.cell(row, column))
        .filter_map(|(at, new)| (!new).then_some(at))
        .collect();
    let bytes = &source.bytes;
    let repeated = |tag: &std::ops::Range<usize>, name: &str| -> u32 {
        let tag = std::str::from_utf8(&bytes[tag.clone()]).unwrap_or_default();
        let repeated = xml::attribute(tag, name).and_then(|n| n.parse().ok());
        repeated.unwrap_or(1).max(1)
    };
    let mut gone = Vec::new();
    let (mut row, mut column) = (0, 0);
    // In document order, a group's rows or columns where the group stands: that is how they count.
    let inside = |element| {
        grind_core::odf::xml::children(bytes, element)
            .into_iter()
            .rev()
    };
    let mut ahead: Vec<_> = inside(range).collect();
    while let Some((tag, extent)) = ahead.pop() {
        match envelope::qname(&bytes[tag.clone()]) {
            b"table:table-column" => {
                let last = column + repeated(&tag, "table:number-columns-repeated");
                if !(column..last).any(|at| has_columns.contains(&at)) {
                    gone.push(extent);
                }
                column = last;
            }
            b"table:table-row" => {
                let last = row + repeated(&tag, "table:number-rows-repeated");
                if (row..last).any(|at| has_rows.contains(&at)) {
                    let mut across = 0;
                    for (tag, extent) in grind_core::odf::xml::children(bytes, extent) {
                        let end = across + repeated(&tag, "table:number-columns-repeated");
                        let mut at =
                            (row..last).flat_map(|row| (across..end).map(move |c| (row, c)));
                        if !at.any(|at| has_cells.contains(&at)) {
                            gone.push(extent);
                        }
                        across = end;
                    }
                } else {
                    gone.push(extent);
                }
                row = last;
            }
            b"table:table-header-rows"
            | b"table:table-rows"
            | b"table:table-row-group"
            | b"table:table-columns"
            | b"table:table-header-columns"
            | b"table:table-column-group" => ahead.extend(inside(extent)),
            _ => {}
        }
    }
    gone
}

/// A start tag `<element` with those attributes of `tag` that say what it looks like.
fn looking_like(element: &str, tag: &str) -> String {
    ["table:style-name", "table:default-cell-style-name"]
        .iter()
        .filter_map(|name| Some((name, xml::attribute(tag, name)?)))
        .fold(format!("<{element}"), |out, (name, value)| {
            let quote = if value.contains('"') { '\'' } else { '"' };
            format!("{out} {name}={quote}{value}{quote}")
        })
}

/// The `table:table-column` tags in `columns`: where each is, how many columns it stands for, and
/// its style.
fn column_tags(columns: &str) -> Vec<(std::ops::Range<usize>, usize, Option<&str>)> {
    const TAG: &str = "<table:table-column";
    let mut tags = Vec::new();
    let mut from = 0;
    while let Some(at) = columns[from..].find(TAG).map(|at| from + at) {
        from = at + TAG.len();
        // `table:table-columns` and `table:table-column-group` hold columns, and are none.
        if !columns[from..].starts_with(|c: char| c.is_whitespace() || "/>".contains(c)) {
            continue;
        }
        let end = grind_core::odf::xml::tag_end(columns.as_bytes(), at).unwrap_or(columns.len());
        let tag = &columns[at..end];
        let repeated = xml::attribute(tag, "table:number-columns-repeated");
        tags.push((
            at..end,
            repeated.and_then(|n| n.parse().ok()).unwrap_or(1),
            xml::attribute(tag, "table:style-name"),
        ));
        from = end;
    }
    tags
}

/// `columns`, a table's column declarations as the file spells them, with one tag for each of
/// `lines`, its columns now, wearing its style of `styles` where there are any. A column the file
/// has keeps every other attribute.
fn columns_wearing(columns: &str, lines: &[Line], styles: Option<&[String]>) -> String {
    let mut out = String::new();
    let mut now = lines.iter().enumerate().peekable();
    let style = |at: usize| styles.and_then(|styles| styles.get(at));
    let (mut from, mut read) = (0, 0);
    for (range, repeated, _) in column_tags(columns) {
        out.push_str(&columns[from..range.start]);
        read += repeated;
        while let Some((at, line)) = now.next_if(|(_, line)| (line.like as usize) < read) {
            let tag = &columns[range.clone()];
            let own = if line.new {
                looking_like("table:table-column", tag)
            } else {
                envelope::set_attributes(tag, &[("table:number-columns-repeated", None)])
            };
            let tag = match style(at) {
                Some(style) => envelope::set_attributes(&own, &[("table:style-name", Some(style))]),
                None => own,
            };
            out.push_str(tag.trim_end_matches(['/', '>']).trim_end());
            out.push_str("/>");
        }
        from = range.end;
        let after = columns[from..].trim_start();
        if let Some(rest) = after.strip_prefix("</table:table-column>") {
            from = columns.len() - rest.len();
        }
    }
    out.push_str(&columns[from..]);
    for (at, _) in now {
        let style = style(at).map_or_default(|style| format!(" table:style-name=\"{style}\""));
        let _ = write!(out, "<table:table-column{style}/>");
    }
    out
}

/// The sections a block in `section` is inside, outermost first.
fn section_path(doc: &Document, section: Option<usize>) -> Vec<usize> {
    let known = |at: Option<usize>| at.filter(|at| doc.sections.get(*at).is_some());
    let mut path: Vec<usize> =
        std::iter::successors(known(section), |at| known(doc.sections[*at].parent)).collect();
    path.reverse();
    path
}

/// The file a regenerated body is written for, and what changed since. An unedited block is
/// written as the file's own bytes, keeping what the model never read in it; an edited one keeps
/// its unmodelled attributes; a list opens with its `text:list`'s attributes; and every body
/// element without a block goes back after the block it followed.
struct Origin<'a> {
    source: &'a super::source::Source,
    edited: &'a std::collections::BTreeSet<crate::model::BlockId>,
    /// Original lists already opened, by where they start: a second opening (the same list split
    /// by an edit) must not repeat its `xml:id`.
    opened: std::cell::RefCell<std::collections::HashSet<usize>>,
    /// The numbering the last outermost list written counts in and the style it names, the only
    /// one the next can continue (`doc/odt-format.md` §5c fact 87).
    last: std::cell::RefCell<Option<(usize, Option<String>)>>,
    /// How much deeper or shallower than this writer the file indents its body, measured off the
    /// first kept element.
    shift: isize,
    /// The kept elements a table of contents made again stands in for, by index.
    replaced: std::collections::HashSet<usize>,
}

impl<'a> Origin<'a> {
    fn new(
        source: &'a super::source::Source,
        edited: &'a std::collections::BTreeSet<crate::model::BlockId>,
    ) -> Self {
        // The whitespace in front of the first element of the body, back to its line's start.
        let first = source
            .blocks
            .values()
            .map(|at| at.range.start)
            .chain(source.siblings.iter().map(|s| s.range.start))
            .min();
        let shift = first
            .and_then(|start| {
                let line = source.bytes[..start]
                    .iter()
                    .rposition(|c| *c == b'\n')
                    .map_or(0, |p| p + 1);
                let lead = &source.bytes[line..start];
                lead.iter()
                    .all(|c| *c == b' ')
                    .then(|| lead.len() as isize - 4)
            })
            .unwrap_or(0);
        Origin {
            source,
            edited,
            opened: std::cell::RefCell::default(),
            last: std::cell::RefCell::default(),
            shift,
            replaced: std::collections::HashSet::new(),
        }
    }

    /// Whether a block says what it did in the file, in the table cell it was in.
    fn untouched(&self, block: &Block) -> bool {
        let read = self.source.blocks.get(&block.id);
        read.is_none_or(|read| read.cell == block.cell) && !self.edited.contains(&block.id)
    }

    /// The file's own bytes for a block nobody edited.
    fn verbatim(&self, block: &Block) -> Option<&'a str> {
        if self.edited.contains(&block.id) {
            return None;
        }
        let at = self.source.blocks.get(&block.id)?;
        std::str::from_utf8(self.source.bytes.get(at.range.clone())?).ok()
    }

    /// The unmodelled attributes of an edited block's original element.
    fn keep(&self, block: &Block) -> &'a str {
        self.source
            .blocks
            .get(&block.id)
            .map_or("", |at| at.keep.as_str())
    }

    /// How many levels of list `a` and `b` share in the file; `u32::MAX` when either was not in
    /// it, since a new block continues the list it was made in, or when one's lists hold the
    /// other's, since an item moved deeper has a list the file did not.
    fn shared_lists(&self, a: &Block, b: &Block) -> u32 {
        match (self.source.lists.get(&a.id), self.source.lists.get(&b.id)) {
            (Some(a), Some(b)) => {
                let shared = a.iter().zip(b).take_while(|(x, y)| x.0 == y.0).count();
                if shared == a.len().min(b.len()) {
                    u32::MAX
                } else {
                    shared as u32
                }
            }
            _ => u32::MAX,
        }
    }

    /// The attributes of the `text:list` the file had at `level` (0 outermost) around `block`, and
    /// whether it starts numbering anew rather than continuing another list, which it cannot where
    /// it was opened already or that list no longer comes before it. A list opened again right
    /// after the part written already continues it, every level counting on (`doc/odt-format.md`
    /// §5c fact 90).
    fn list(&self, block: &Block, level: usize, chain: usize) -> Option<(String, bool)> {
        let (start, attributes) = self.source.lists.get(&block.id)?.get(level)?;
        let again = !self.opened.borrow_mut().insert(*start);
        let follows = self.last.borrow().as_ref().is_some_and(|(last, style)| {
            *last == chain && style.as_deref() == xml::attribute_ending(attributes, ":style-name")
        });
        if again && follows && level == 0 {
            let mut kept = envelope::attributes_except(
                format!("<x{attributes}>").as_bytes(),
                &["xml:id", "text:continue-numbering", "text:continue-list"],
            );
            kept.push_str(" text:continue-numbering=\"true\"");
            return Some((kept, false));
        }
        let cut = !follows && xml::attribute_ending(attributes, ":continue-numbering").is_some();
        if !again && !cut {
            let continues = xml::attributes(attributes).any(|a| a.name.contains(":continue-"));
            return Some((attributes.clone(), !continues));
        }
        let mut drop = Vec::new();
        if again {
            drop.push("xml:id");
        }
        if cut {
            drop.push("text:continue-numbering");
        }
        let kept = envelope::attributes_except(format!("<x{attributes}>").as_bytes(), &drop);
        Some((kept, true))
    }

    /// Every kept body element, by the index of the block it now follows: the one it followed in
    /// the file, or the nearest earlier surviving one.
    fn placements(&self, doc: &Document) -> std::collections::HashMap<Option<usize>, Vec<&'a str>> {
        let index: std::collections::HashMap<crate::model::BlockId, usize> = doc
            .blocks
            .iter()
            .enumerate()
            .map(|(i, block)| (block.id, i))
            .collect();
        // Where in the file the blocks stood that are left of it, those of a table of contents
        // made again where its element did.
        let mut stood: Vec<(usize, usize)> = doc
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, block)| {
                let contents = block.generated.as_ref().and_then(|g| g.contents.as_ref());
                let made = contents.and_then(|contents| self.source.siblings.get(contents.origin?));
                let range = match made {
                    Some(element) => &element.range,
                    None => &self.source.blocks.get(&block.id)?.range,
                };
                Some((range.start, i))
            })
            .collect();
        stood.sort_unstable();
        let mut placed: std::collections::HashMap<Option<usize>, Vec<&'a str>> =
            std::collections::HashMap::new();
        for (at, sibling) in self.source.siblings.iter().enumerate() {
            if self.replaced.contains(&at) {
                continue;
            }
            let Some(bytes) = self
                .source
                .bytes
                .get(sibling.range.clone())
                .and_then(|b| std::str::from_utf8(b).ok())
            else {
                continue;
            };
            // Its own block may be gone, or not be the last thing before it any more.
            let before = stood.partition_point(|(start, _)| *start < sibling.range.start);
            let own = sibling.after.and_then(|id| index.get(&id).copied());
            let after = own.max(stood[..before].last().map(|(_, i)| *i));
            placed.entry(after).or_default().push(bytes);
        }
        placed
    }
}

/// One `table:table` (rng:15939) from its cells' blocks. A position no block names is an empty
/// cell, and one covered by a span is `table:covered-table-cell` (rng:14298), so a merged table
/// keeps its shape.
fn table(
    out: &mut String,
    doc: &Document,
    range: std::ops::Range<usize>,
    pool: &Pool,
    origin: Option<&Origin>,
) {
    let name = match doc.blocks[range.start].cell.as_ref() {
        Some(cell) => cell.table.clone(),
        None => return,
    };
    let (rows, columns) = doc.table_extent(range.clone());
    let blocks_in = &doc.blocks[range];
    // How the file spelled this table: its start tag, columns, rows and cells keep their own
    // attributes and styles.
    let recorded = origin.and_then(|origin| origin.source.tables.get(&name));

    match recorded {
        Some(recorded) => {
            let _ = writeln!(out, "{}{}", pad(3, origin), recorded.start);
        }
        None => {
            let _ = writeln!(
                out,
                "{}<table:table table:name=\"{}\">",
                pad(3, origin),
                esc(&name)
            );
        }
    }
    let spelled = recorded
        .map(|r| r.columns.as_str())
        .filter(|columns| columns.contains("table-column"));
    let look = doc.table_looks.get(&name);
    let lines = look.and_then(|look| look.lines.as_ref());
    let styles = pool.columns.get(&name).map(Vec::as_slice);
    if styles.is_some() || lines.is_some_and(Lines::has_columns) && spelled.is_some() {
        let count = look
            .map_or(0, |look| look.columns.len())
            .max(columns as usize);
        let all: Vec<Line> = (0..count)
            .map(|at| line_of(doc, &name, Axis::Columns, at))
            .collect();
        let columns = columns_wearing(spelled.unwrap_or_default(), &all, styles);
        let _ = writeln!(out, "{}{columns}", pad(4, origin));
    } else if let Some(columns) = spelled {
        let _ = writeln!(out, "{}{columns}", pad(4, origin));
    } else {
        // At least one `table:table-column` is required (`oneOrMore`, rng:14200).
        let repeat = match columns.max(1) {
            1 => String::new(),
            n => format!(" table:number-columns-repeated=\"{n}\""),
        };
        let _ = writeln!(out, "{}<table:table-column{repeat}/>", pad(4, origin));
    }
    let header = |row: u32| look.is_some_and(|look| look.header_rows.contains(&row));
    // What the file says of a cell, and whether this is another that looks like it.
    let read_cell = |row: u32, column: u32| {
        let own = ((row, column), false);
        let (at, new) = lines.map_or(own, |lines| lines.cell(row, column));
        Some((recorded?.cells.get(&at)?.as_str(), new))
    };
    // A recorded cell's start tag with the model's spans and no repeat, since the model expanded
    // every repeat.
    let cell_tag = |row: u32, column: u32, element: &str, spans: Option<&crate::model::Cell>| {
        // A cell merged into another, or split off one, keeps its attributes under its new name.
        let own = read_cell(row, column).and_then(|(tag, new)| {
            let covered = tag.strip_prefix("<table:covered-table-cell");
            let attributes = covered.or_else(|| tag.strip_prefix("<table:table-cell"))?;
            Some(if new {
                looking_like(element, tag)
            } else {
                format!("<{element}{attributes}")
            })
        });
        match own {
            Some(own) => {
                let columns = spans
                    .filter(|c| c.columns_spanned > 1)
                    .map(|c| c.columns_spanned.to_string());
                let rows = spans
                    .filter(|c| c.rows_spanned > 1)
                    .map(|c| c.rows_spanned.to_string());
                let tag = envelope::set_attributes(
                    &own,
                    &[
                        ("table:number-columns-repeated", None),
                        ("table:number-columns-spanned", columns.as_deref()),
                        ("table:number-rows-spanned", rows.as_deref()),
                    ],
                );
                tag.trim_end_matches('>').to_owned()
            }
            None => format!("<{element}{}", spans.map_or_default(span_attributes)),
        }
    };

    for row in 0..rows.max(1) {
        if header(row) && !row.checked_sub(1).is_some_and(header) {
            let _ = writeln!(out, "{}<table:table-header-rows>", pad(4, origin));
        }
        let line = line_of(doc, &name, Axis::Rows, row as usize);
        let row_tag = recorded
            .and_then(|r| r.rows.get(&line.like))
            .filter(|tag| tag.starts_with("<table:table-row"))
            .map_or_else(
                || "<table:table-row>".to_owned(),
                |tag| {
                    if line.new {
                        return format!("{}>", looking_like("table:table-row", tag));
                    }
                    envelope::set_attributes(tag, &[("table:number-rows-repeated", None)])
                },
            );
        let _ = writeln!(out, "{}{row_tag}", pad(4, origin));
        let mut column = 0;
        while column < columns.max(1) {
            let cell = blocks_in.iter().find_map(|b| {
                b.cell
                    .as_ref()
                    .filter(|c| c.row == row && c.column == column)
            });
            if let Some(cell) = cell {
                let open = cell_tag(row, column, "table:table-cell", Some(cell));
                let content: Vec<Block> = blocks_in
                    .iter()
                    .filter(|b| b.cell.as_ref().is_some_and(|c| c.is_same(cell)))
                    .cloned()
                    .collect();
                if content.iter().all(plain_and_empty) && content.len() <= 1 {
                    // An empty cell in the schema's shortest form; read back it is one empty
                    // paragraph, as LibreOffice reads it (`doc/odt-format.md` §5b).
                    let _ = writeln!(out, "{}{open}/>", pad(5, origin));
                } else {
                    let _ = writeln!(out, "{}{open}>", pad(5, origin));
                    blocks(out, &content, 3, pool, origin);
                    let _ = writeln!(out, "{}</table:table-cell>", pad(5, origin));
                }
                column += 1;
            } else {
                // Nothing names this position: covered by a span above or to the left, or by the
                // file's own word (the covered element, counted as a column), or a gap (an empty
                // cell).
                let said = read_cell(row, column).filter(|(_, new)| !new);
                let covered = blocks_in
                    .iter()
                    .filter_map(|block| block.cell.as_ref())
                    .any(|cell| cell.covers(row, column))
                    || said.is_some_and(|(tag, _)| tag.starts_with("<table:covered-table-cell"));
                let element = if covered {
                    "table:covered-table-cell"
                } else {
                    "table:table-cell"
                };
                let open = cell_tag(row, column, element, None);
                let _ = writeln!(out, "{}{open}/>", pad(5, origin));
                column += 1;
            }
        }
        let _ = writeln!(out, "{}</table:table-row>", pad(4, origin));
        if header(row) && !header(row + 1) {
            let _ = writeln!(out, "{}</table:table-header-rows>", pad(4, origin));
        }
    }
    let _ = writeln!(out, "{}</table:table>", pad(3, origin));
}

/// What an empty cell reads back as: a paragraph with no style and nothing in it, not even a
/// bookmark or a kept element that shows nothing.
fn plain_and_empty(block: &Block) -> bool {
    block.kind == BlockKind::Paragraph
        && block.style.is_none()
        && !block.page_break
        && block
            .runs
            .iter()
            .all(|run| matches!(run, Run::Text { text, .. } if text.is_empty()))
}

/// `table:number-columns-spanned` / `table:number-rows-spanned` (rng:16102), only when not one.
fn span_attributes(cell: &crate::model::Cell) -> String {
    let mut out = String::new();
    if cell.columns_spanned > 1 {
        let _ = write!(
            out,
            " table:number-columns-spanned=\"{}\"",
            cell.columns_spanned
        );
    }
    if cell.rows_spanned > 1 {
        let _ = write!(out, " table:number-rows-spanned=\"{}\"", cell.rows_spanned);
    }
    out
}

/// A sequence of blocks with `text:list` nesting folded back in from their depths. `extra` is how
/// much deeper than the body it sits — three levels in a table cell — so a list in a cell nests as
/// one in the body.
fn blocks(out: &mut String, list: &[Block], extra: u32, pool: &Pool, origin: Option<&Origin>) {
    // The `text:list` elements open: a depth rise opens, a fall closes, and the end closes the
    // rest.
    let mut open: Vec<Level> = Vec::new();
    // Where a block outside any list sits: three levels into the body, `extra` more in a cell.
    let base = 3 + extra;
    let close = |out: &mut String, open: &mut Vec<Level>| {
        let name = open.pop().map_or("text:list-item", |level| level.item);
        let at = base + 2 * open.len() as u32;
        let _ = writeln!(out, "{}</{name}>", pad(at + 1, origin));
        let _ = writeln!(out, "{}</text:list>", pad(at, origin));
    };

    let mut previous: Option<&Block> = None;
    // Whether the last thing written opened an item.
    let mut fresh = false;
    let unlisted = Item::default();
    for block in list {
        let item = pool.items.get(&block.id).unwrap_or(&unlisted);
        let depth = match block.kind {
            BlockKind::ListItem { depth, .. } => depth as usize,
            _ => item.heading_depth,
        };
        // Items the file held in different lists stay in different lists, even when nothing
        // separates them.
        let read = |block: &Block| pool.items.get(&block.id).is_some_and(|item| item.as_read);
        let shared = match (origin, previous) {
            (Some(origin), Some(previous)) if read(previous) && read(block) => {
                origin.shared_lists(previous, block) as usize
            }
            _ => usize::MAX,
        };
        previous = Some(block);
        // Nor does an item in another numbering continue what is open.
        let shared = match open.last() {
            Some(level) if item.as_read && level.chain != item.chain => 0,
            _ => shared,
        };
        while open.len() > depth.min(shared) {
            close(out, &mut open);
            fresh = false;
        }
        // Bullets after numbers, or numbers after bullets, are another list.
        if depth > 0 && open.len() == depth && open[depth - 1].style != item.style {
            close(out, &mut open);
            fresh = false;
        }

        // The item's element: a header as a header, and a start value where the file has one or
        // where the list it opens would count from another number.
        let element = |opens: bool| -> (&'static str, String) {
            if item.header {
                return ("text:list-header", String::new());
            }
            let start = item.start.or_else(|| item.number.filter(|_| opens));
            (
                "text:list-item",
                start.map_or_default(|n| format!(" text:start-value=\"{n}\"")),
            )
        };
        // ponytail: a level opened for an item deeper still starts from 1, so a `2.a)` cut off from
        // its `2.` reads back `1.a)` unless its list continues the one before it. The item holding
        // nothing but the nested list cannot state the number: Writer ignores its start value
        // (`doc/odt-format.md` §5c fact 90).
        //
        // One element per level, indented as LibreOffice indents a list. A list the file had opens
        // with its own attributes; a new one with its style, unless it is the one around it.
        while open.len() < depth {
            let level = open.len();
            let innermost = level + 1 == depth;
            let around = open.last().and_then(|level| level.style.clone());
            let kept = origin
                .filter(|_| item.as_read)
                .and_then(|origin| origin.list(block, level, item.chain))
                // An item moved out of a nested list opens with its own style, not that of the
                // list that was around it.
                .filter(|(attributes, _)| {
                    !innermost
                        || xml::attribute_ending(attributes, ":style-name").is_none_or(|name| {
                            item.style.as_deref().map(esc).as_deref() == Some(name)
                        })
                });
            let (mut attributes, opens) = kept.unwrap_or((String::new(), true));
            let mut style = match (
                xml::attribute_ending(&attributes, ":style-name"),
                &item.style,
            ) {
                (Some(name), Some(wears)) if name == esc(wears) => item.style.clone(),
                (Some(name), _) => Some(name.to_owned()),
                (None, _) => around.clone(),
            };
            if (innermost || attributes.is_empty() && level == 0)
                && style != item.style
                && let Some(name) = &item.style
                && xml::attribute_ending(&attributes, ":style-name").is_none()
            {
                let _ = write!(attributes, " text:style-name=\"{}\"", esc(name));
                style.clone_from(&item.style);
            }
            if let Some(origin) = origin.filter(|_| level == 0) {
                let named = xml::attribute_ending(&attributes, ":style-name").map(str::to_owned);
                origin.last.replace(Some((item.chain, named)));
            }
            let at = base + 2 * level as u32;
            let _ = writeln!(out, "{}<text:list{attributes}>", pad(at, origin));
            let (name, attributes) = if innermost {
                element(opens)
            } else {
                ("text:list-item", String::new())
            };
            let _ = writeln!(out, "{}<{name}{attributes}>", pad(at + 1, origin));
            open.push(Level {
                style,
                chain: item.chain,
                item: name,
                opens: opens && (!innermost || item.header),
            });
            fresh = true;
        }
        // A sibling at the same depth closes the previous item and opens another, unless it is
        // that item's later paragraph.
        if let Some(level) = open.last_mut()
            && !fresh
            && !item.later
        {
            let at = pad(base + 2 * (depth as u32 - 1) + 1, origin);
            let (name, attributes) = element(level.opens);
            let _ = writeln!(out, "{at}</{}>", level.item);
            let _ = writeln!(out, "{at}<{name}{attributes}>");
            level.item = name;
            level.opens &= item.header;
        }
        fresh = false;

        let at = pad(base + 2 * open.len() as u32, origin);
        match origin.and_then(|origin| origin.verbatim(block)) {
            Some(bytes) => {
                let _ = writeln!(out, "{at}{bytes}");
            }
            None => paragraph(
                out,
                block,
                at,
                origin.map_or("", |origin| origin.keep(block)),
                pool,
            ),
        }
    }

    while !open.is_empty() {
        close(out, &mut open);
    }
}

/// A `text:list` the fold has open.
struct Level {
    /// The list style in effect in it.
    style: Option<String>,
    /// Which numbering its items count in.
    chain: usize,
    /// The element of the item open in it.
    item: &'static str,
    /// Whether it starts numbering anew and has no item of its own yet to state a number.
    opens: bool,
}

/// `depth + 1` spaces, shifted to the file's own body indentation, so an Enter in a LibreOffice
/// document is two lines of diff.
fn pad(depth: u32, origin: Option<&Origin>) -> String {
    let shift = origin.map_or(0, |origin| origin.shift);
    " ".repeat((depth as isize + 1 + shift).max(0) as usize)
}

/// One `text:p` or `text:h`. `keep` is the original element's unmanaged attributes when splicing
/// (`text:class-names`, `xml:id`, a vendor's own), put back verbatim; empty when regenerating.
fn paragraph(out: &mut String, block: &Block, indent: String, keep: &str, pool: &Pool) {
    let (tag, extra) = match block.kind {
        BlockKind::Heading { level } => ("text:h", format!(" text:outline-level=\"{level}\"")),
        _ => ("text:p", String::new()),
    };
    let worn = match pool
        .break_name(block.style.as_deref())
        .filter(|_| block.page_break)
    {
        Some(broken) => Some(broken),
        None => block.style.as_deref(),
    };
    let style = match worn {
        Some(name) => format!(
            " text:style-name=\"{}\"",
            esc(&crate::style::xml_name(name))
        ),
        None => String::new(),
    };
    // An empty paragraph spaces a document, and is written self-closed.
    if block.runs.is_empty() {
        let _ = writeln!(out, "{indent}<{tag}{style}{extra}{keep}/>");
        return;
    }
    let _ = write!(out, "{indent}<{tag}{style}{extra}{keep}>");
    runs(out, &block.runs, pool);
    let _ = writeln!(out, "</{tag}>");
}

/// A note edited since it was read: its element again, its paragraphs written as blocks are.
fn written_note(out: &mut String, note: &crate::marginal::Note, pool: &Pool) {
    let id = note
        .id
        .as_deref()
        .map_or_default(|id| format!(" text:id=\"{}\"", esc(id)));
    let class = if note.endnote { "endnote" } else { "footnote" };
    let label = note
        .label
        .as_deref()
        .map_or_default(|label| format!(" text:label=\"{}\"", esc(label)));
    let _ = write!(
        out,
        "<text:note{id} text:note-class=\"{class}\"><text:note-citation{label}>{}</text:note-citation><text:note-body>",
        esc(&note.citation)
    );
    let mut ids = 0..;
    for block in note.edited_blocks(&mut || crate::model::BlockId(ids.next().unwrap_or(0))) {
        let mut written = String::new();
        paragraph(&mut written, &block, String::new(), "", pool);
        out.push_str(written.trim_end());
    }
    out.push_str("</text:note-body></text:note>");
}

/// A paragraph's runs. A picture written as the file's own frame writes its caption too, so the
/// caption's text, which follows it in the model, is not written again.
fn runs(out: &mut String, runs: &[Run], pool: &Pool) {
    let mut skip = 0;
    for (at, run) in runs.iter().enumerate() {
        if skip > 0
            && let Run::Text { text, .. } = run
        {
            let len = text.chars().count();
            if len <= skip {
                skip -= len;
                continue;
            }
            let mut rest = run.clone();
            if let Run::Text { text: rest, .. } = &mut rest {
                *rest = text.chars().skip(skip).collect();
            }
            skip = 0;
            self::run(out, &rest, pool);
            continue;
        }
        skip = 0;
        if matches!(run, Run::Image { .. }) {
            let after: String = runs[at + 1..]
                .iter()
                .map_while(|run| match run {
                    Run::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            if let Some((frame, caption)) = pool.frame(run, &after) {
                out.push_str(frame);
                skip = caption;
                continue;
            }
        }
        self::run(out, run, pool);
    }
}

fn run(out: &mut String, run: &Run, pool: &Pool) {
    match run {
        Run::Text {
            text,
            style,
            props,
            href,
        } => {
            // Three wrappers, outermost first: the link, the document's style name, and the
            // generated style for the direct formatting — inside the named one rather than
            // inheriting from it, so a round trip never composes a name into itself
            // (`crate::odf::source::Source::style_named`).
            if let Some(href) = href {
                let _ = write!(
                    out,
                    "<text:a xlink:type=\"simple\" xlink:href=\"{}\">",
                    esc(href)
                );
            }
            if let Some(style) = style {
                let _ = write!(
                    out,
                    "<text:span text:style-name=\"{}\">",
                    esc(&crate::style::xml_name(style))
                );
            }
            let direct = pool.name(props);
            if let Some(name) = direct {
                let _ = write!(out, "<text:span text:style-name=\"{}\">", esc(name));
            }
            characters(out, text);
            if direct.is_some() {
                out.push_str("</text:span>");
            }
            if style.is_some() {
                out.push_str("</text:span>");
            }
            if href.is_some() {
                out.push_str("</text:a>");
            }
        }
        Run::Tab => out.push_str("<text:tab/>"),
        Run::Break => out.push_str("<text:line-break/>"),
        Run::Bookmark { name } => {
            let _ = write!(out, "<text:bookmark text:name=\"{}\"/>", esc(name));
        }
        // An element the model keeps rather than reads goes back as the file spelled it.
        Run::Kept { xml, .. } => out.push_str(xml),
        Run::Note(note) => match &note.xml {
            Some(xml) => out.push_str(xml),
            None => written_note(out, note, pool),
        },
        Run::Image {
            mime,
            data,
            width,
            height,
            anchor,
            title,
            description,
        } => image(
            out,
            mime,
            data,
            [width.as_deref(), height.as_deref()],
            anchor.as_deref(),
            [title.as_deref(), description.as_deref()],
        ),
    }
}

/// One `draw:frame` holding a `draw:image`, always the flat shape (R3): an unedited paragraph
/// splices its own frame back, wrapper and all. The anchor is the document's own, since without
/// `text:anchor-type` an `as-char` picture would move to the top of its paragraph (loop C found
/// it); one of ours is `as-char`, the character of its line the model has it as, since a frame on
/// its paragraph takes no room in LibreOffice (`doc/odt-format.md` §5c fact 50).
fn image(
    out: &mut String,
    mime: &str,
    data: &[u8],
    [width, height]: [Option<&str>; 2],
    anchor: Option<&str>,
    [title, description]: [Option<&str>; 2],
) {
    use base64::Engine as _;
    let _ = write!(
        out,
        "<draw:frame text:anchor-type=\"{}\"",
        esc(anchor.unwrap_or("as-char"))
    );
    if let Some(width) = width {
        let _ = write!(out, " svg:width=\"{}\"", esc(width));
    }
    if let Some(height) = height {
        let _ = write!(out, " svg:height=\"{}\"", esc(height));
    }
    let _ = write!(out, "><draw:image draw:mime-type=\"{}\">", esc(mime));
    out.push_str("<office:binary-data>");
    out.push_str(&base64::engine::general_purpose::STANDARD.encode(data));
    out.push_str("</office:binary-data></draw:image>");
    // After the image and in this order — `common-draw-shape-accessibility`, rng:1756.
    if let Some(title) = title {
        let _ = write!(out, "<svg:title>{}</svg:title>", esc(title));
    }
    if let Some(description) = description {
        let _ = write!(out, "<svg:desc>{}</svg:desc>", esc(description));
    }
    out.push_str("</draw:frame>");
}

/// Character data with every significant whitespace written as ODF's element for it: a consumer
/// collapses character-data whitespace, so runs of spaces become `text:s` with a count (rng:8408),
/// tabs `text:tab`, newlines `text:line-break`.
///
/// The first space of a run stays literal, so ordinary prose has no markup. A space with nothing
/// written before it in this run — at the start, or after a `text:tab` — would be trimmed, so its
/// whole run is encoded. `\r` and `\r\n` become one `text:line-break`, which reads back as `\n`
/// (XML 1.0 §2.11).
fn characters(out: &mut String, text: &str) {
    // Whether character data has been written since the last element; a space needs something in
    // front of it.
    let mut anchored = false;
    let mut rest = text;

    while let Some(i) = rest.find([' ', '\t', '\n', '\r']) {
        let (before, tail) = rest.split_at(i);
        if !before.is_empty() {
            out.push_str(&esc(before));
            anchored = true;
        }
        let eaten = match tail.as_bytes()[0] {
            b' ' => {
                let spaces = tail.bytes().take_while(|c| *c == b' ').count();
                let literal = usize::from(anchored);
                for _ in 0..literal {
                    out.push(' ');
                }
                match spaces - literal {
                    0 => {}
                    1 => out.push_str("<text:s/>"),
                    n => {
                        let _ = write!(out, "<text:s text:c=\"{n}\"/>");
                    }
                }
                spaces
            }
            b'\t' => {
                out.push_str("<text:tab/>");
                1
            }
            // `\r\n` is one line ending, not two.
            b'\r' => {
                out.push_str("<text:line-break/>");
                1 + usize::from(tail.as_bytes().get(1) == Some(&b'\n'))
            }
            _ => {
                out.push_str("<text:line-break/>");
                1
            }
        };
        rest = &tail[eaten..];
        anchored = false;
    }

    out.push_str(&esc(rest));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_save_would_lose_is_said_in_words() {
        let words = |losses: &[&str]| {
            let losses: Vec<String> = losses.iter().map(|&loss| loss.to_owned()).collect();
            grind_core::odf::losses_in_words(&losses, &lost_thing).join(", ")
        };
        let moved = "draw:frame@svg:x";
        for (losses, said) in [
            (&["draw:text-box", moved][..], "text boxes"),
            (&[moved], "the place, size or name of a frame"),
            (&["text:a@text:style-name"], "the style or name of a link"),
            (&["2 × text:a", "text:a@xlink:href"], "links"),
            (
                &["text:bookmark-start", "text:bookmark-end@text:name"],
                "bookmarks",
            ),
            (&["field:fieldmark", "text:drop-down"], "form fields"),
            (
                &["text:reference-mark"],
                "places that cross-references point to",
            ),
            (&["text:hidden-paragraph"], "text hidden by a condition"),
            (&["text:section"], "sections"),
            (&["text:alphabetical-index-mark-end"], "index entries"),
            (&["text:toc-mark"], "index entries"),
            (&["draw:text-box", "table:table"], "text boxes, tables"),
            (&["text:meta"], "what the file calls text:meta"),
        ] {
            assert_eq!(words(losses), said, "{losses:?}");
        }
    }

    #[test]
    fn a_file_that_reads_back_as_another_document_is_refused() {
        let one = Document::default();
        let written = write(&one, Form::Flat).unwrap();
        verify(&one, &written).unwrap();
        let mut two = Document::default();
        two.blocks.push(two.blocks[0].clone());
        let refused = verify(&two, &written).unwrap_err().to_string();
        assert!(refused.contains("1 blocks, not 2"), "{refused}");
        assert!(verify(&one, b"not a document").is_err());

        let mut heading = Document::default();
        heading.blocks[0].kind = BlockKind::Heading { level: 1 };
        let mut text = Document::default();
        text.blocks[0].runs.push(Run::plain("a"));
        let mut cell = Document::default();
        cell.blocks[0].cell = Some(crate::model::Cell::new("T", 0, 0));
        for (other, why) in [
            (heading, "block p1)"),
            (text, "block p1)"),
            (cell, "table cell"),
        ] {
            let refused = verify(&other, &written).unwrap_err().to_string();
            assert!(refused.contains(why), "{refused}");
        }
    }

    #[test]
    fn a_page_as_wide_as_it_is_high_is_portrait() {
        let orientation = |width: f64| {
            let page = grind_core::page::PageGeometry {
                width,
                height: 200.0,
                ..grind_core::page::PageGeometry::a4()
            };
            page_attributes(&page)
                .into_iter()
                .find(|(name, _)| name == "style:print-orientation")
                .and_then(|(_, value)| value)
        };
        assert_eq!(orientation(200.0).as_deref(), Some("portrait"));
        assert_eq!(orientation(201.0).as_deref(), Some("landscape"));
    }

    /// What going down on a save is this writer's business, rather than a loss to refuse.
    #[test]
    fn what_the_writer_owns_may_go_and_nothing_else() {
        let key = |uri: &str, local: &str| format!("{{{uri}}}{local}");
        let at = |element: &str, uri: &str, local: &str| format!("{element}@{}", key(uri, local));
        let elements = [
            (TEXT, "p"),
            (TEXT, "soft-page-break"),
            (DRAW, "image"),
            (OFFICE, "binary-data"),
            (TABLE, "table-cell"),
            (TABLE, "covered-table-cell"),
            (TEXT, "note-body"),
            (TEXT, super::super::read::FIELDS[0]),
            (OFFICE, "annotation"),
            (TEXT, "change-start"),
            (DUBLIN_CORE, "date"),
        ];
        for (uri, local) in elements {
            assert!(owned(&key(uri, local)), "{local}");
        }
        let (a, frame, image, table, cell) = (
            key(TEXT, "a"),
            key(DRAW, "frame"),
            key(DRAW, "image"),
            key(TABLE, "table"),
            key(TABLE, "table-cell"),
        );
        let attributes = [
            at(&key(TEXT, "h"), STYLE, "anything"),
            at(&key(TEXT, "list-item"), TEXT, "continue-numbering"),
            at(&key(TEXT, "span"), TEXT, "style-name"),
            at(&key(TEXT, "s"), TEXT, "c"),
            at(&key(TEXT, "bookmark"), TEXT, "name"),
            at(&a, XLINK, "href"),
            at(&a, XLINK, "type"),
            at(&a, XLINK, "show"),
            at(&a, OFFICE, "target-frame-name"),
            at(&frame, SVG, "width"),
            at(&frame, SVG, "height"),
            at(&frame, TEXT, "anchor-type"),
            at(&image, DRAW, "mime-type"),
            at(&image, XLINK, "actuate"),
            at(&table, TABLE, "name"),
            at(
                &key(TABLE, "table-column"),
                TABLE,
                "number-columns-repeated",
            ),
            at(&cell, TABLE, "number-columns-spanned"),
            at(&cell, TABLE, "number-rows-spanned"),
            at(
                &key(TABLE, "covered-table-cell"),
                TABLE,
                "number-columns-repeated",
            ),
            at(&key(TABLE, "table-row"), TABLE, "number-rows-repeated"),
            at(&key(TEXT, "span"), OFFICEOOO, "rsid"),
        ];
        for attribute in &attributes {
            assert!(owned(attribute), "{attribute}");
        }
        for foreign in [
            key(TEXT, "section"),
            at(&key(TEXT, "span"), TEXT, "class-names"),
            at(&frame, DRAW, "z-index"),
            at(&cell, TABLE, "style-name"),
            at(&key(TEXT, "section"), TABLE, "number-columns-spanned"),
            at(&key(TEXT, "section"), TABLE, "number-rows-repeated"),
        ] {
            assert!(!owned(&foreign), "{foreign}");
        }
    }

    /// What of a file's table went with the rows and columns taken out, counting them where they
    /// stand, in a group or not, and one element for as many as it repeats.
    #[test]
    fn the_lines_gone_are_the_files_own_elements() {
        use crate::table_look::Axis::{Columns, Rows};
        let named = |element: &str, name: &str, repeated: &str, inner: &str| {
            format!(
                r#"<table:table-{element} table:style-name="{name}"{repeated}>{inner}</table:table-{element}>"#
            )
        };
        let row = |name: &str, repeated: &str| {
            let cell = |at: &str, repeated: &str| {
                named(
                    "cell",
                    &format!("{name}{at}"),
                    repeated,
                    "<text:p>x</text:p>",
                )
            };
            let twice = r#" table:number-columns-repeated="2""#;
            let cells = [
                cell("a", ""),
                cell("b", twice),
                cell("c", ""),
                cell("d", ""),
            ];
            named("row", name, repeated, &cells.concat())
        };
        let group = |name: &str, inner: &str| format!("<table:{name}>{inner}</table:{name}>");
        let columns = [
            group("table-header-columns", &named("column", "A", "", "")),
            group(
                "table-column-group",
                &named("column", "B", r#" table:number-columns-repeated="2""#, ""),
            ),
            group("table-columns", &named("column", "C", "", "")),
            // The second has no cells.
            named("column", "D", r#" table:number-columns-repeated="2""#, ""),
        ];
        let rows = [
            group("table-header-rows", &row("1", "")),
            group(
                "table-row-group",
                &row("2", r#" table:number-rows-repeated="2""#),
            ),
            group("table-rows", &row("3", "")),
            row("4", ""),
        ];
        let file = format!(
            r#"<office:document xmlns:office="{OFFICE}" xmlns:table="{TABLE}" xmlns:text="{TEXT}" office:version="1.4" office:mimetype="{MIMETYPE}"><office:body><office:text><table:table table:name="U"><table:table-column/><table:table-row><table:table-cell><text:p>u</text:p></table:table-cell></table:table-row></table:table><text:p/><table:table table:name="T">{}{}</table:table></office:text></office:body></office:document>"#,
            columns.concat(),
            rows.concat()
        );
        // The block of the cell at a row and column of the second table.
        let at = |row: usize, column: usize| 2 + row * 5 + column;
        let delete = |axis, from: usize, to: usize| {
            move |app: &crate::App| {
                app.delete_table_lines(axis, from, to).unwrap();
            }
        };
        let gone = |edit: &dyn Fn(&crate::App)| -> Vec<String> {
            let app = crate::App::new();
            app.open_bytes("t.fodt", file.as_bytes()).unwrap();
            edit(&app);
            let state = app.state.read().unwrap();
            let source = state.doc.source.as_deref().unwrap();
            let lines = state.doc.table_looks["T"].lines.as_ref().unwrap();
            lines_gone(&state.doc, source, "T", &source.tables["T"], lines)
                .into_iter()
                .map(|range| {
                    let element = std::str::from_utf8(&source.bytes[range]).unwrap();
                    xml::attribute(element, "table:style-name")
                        .unwrap()
                        .to_owned()
                })
                .collect()
        };
        for (row, name) in [(0, "1"), (3, "3"), (4, "4")] {
            assert_eq!(gone(&delete(Rows, at(row, 0), at(row, 0))), [name]);
        }
        // One of two that are one element, and both.
        assert_eq!(
            gone(&delete(Rows, at(1, 0), at(1, 0))),
            Vec::<String>::new()
        );
        assert_eq!(gone(&delete(Rows, at(1, 0), at(2, 0))), ["2"]);
        for (from, to, names) in [
            (0, 0, ["A", "1a", "2a", "3a", "4a"]),
            (1, 2, ["B", "1b", "2b", "3b", "4b"]),
            (3, 3, ["C", "1c", "2c", "3c", "4c"]),
        ] {
            assert_eq!(gone(&delete(Columns, at(0, from), at(0, to))), names);
        }
        // The last column's element says the unused one beside it as well.
        assert_eq!(
            gone(&delete(Columns, at(0, 4), at(0, 4))),
            ["1d", "2d", "3d", "4d"]
        );
        // One put in where another went is like it, and is not it.
        let replaced = |app: &crate::App| {
            app.insert_table_lines(Rows, at(4, 0), at(4, 0), true)
                .unwrap();
            app.delete_table_lines(Rows, at(4, 0), at(4, 0)).unwrap();
        };
        assert_eq!(gone(&replaced), ["4"]);
    }
}
