// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The page a document says it is set on (`doc/pdf-export.md`): read from the master page,
//! never written, and absent when the document states none.

use std::path::Path;

use grind_core::page::PageGeometry;
use grind_text::{Form, odf, read_bytes, read_file};

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  office:mimetype="application/vnd.oasis.opendocument.text""#;

fn flat(styles: &str) -> Vec<u8> {
    format!(
        "<office:document {NS}>{styles}<office:body><office:text><text:p>Hi</text:p>\
         </office:text></office:body></office:document>"
    )
    .into_bytes()
}

fn data(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

#[test]
fn the_standard_master_page_gives_the_document_its_page() {
    let doc = read_file(&data("numbered-list.fodt")).unwrap();
    let page = doc.page.expect("Writer always writes a page layout");
    assert_eq!(page.iso_name().as_deref(), Some("A4"));
    assert!((page.left - 20.0).abs() < 1e-9);
}

#[test]
fn a_documents_own_us_letter_is_kept() {
    let doc = read_file(&data("picture.fodt")).unwrap();
    let page = doc.page.unwrap();
    assert!((page.width - 215.9).abs() < 1e-6);
    assert!((page.height - 279.4).abs() < 1e-6);
    assert!((page.top - 19.99996).abs() < 1e-3);
}

#[test]
fn a_document_that_states_no_page_has_none_and_prints_on_a4() {
    let doc = read_bytes("x.fodt", &flat("")).unwrap();
    assert_eq!(doc.page, None);
    assert_eq!(doc.page.unwrap_or_default(), PageGeometry::a4());
}

#[test]
fn the_master_page_named_standard_wins_over_the_first_one() {
    let doc = read_bytes(
        "x.fodt",
        &flat(
            r#"<office:automatic-styles>
              <style:page-layout style:name="small"><style:page-layout-properties fo:page-width="10cm" fo:page-height="10cm"/></style:page-layout>
              <style:page-layout style:name="big"><style:page-layout-properties fo:page-width="42cm" fo:page-height="59.4cm"/></style:page-layout>
            </office:automatic-styles>
            <office:master-styles>
              <style:master-page style:name="Other" style:page-layout-name="small"/>
              <style:master-page style:name="Standard" style:page-layout-name="big"/>
            </office:master-styles>"#,
        ),
    )
    .unwrap();
    assert_eq!(doc.page.unwrap().iso_name().as_deref(), Some("A2"));
}

#[test]
fn with_no_standard_the_first_master_page_is_the_page() {
    let doc = read_bytes(
        "x.fodt",
        &flat(
            r#"<office:master-styles>
              <style:master-page style:name="Only" style:page-layout-name="pl"/>
            </office:master-styles>
            <office:automatic-styles>
              <style:page-layout style:name="pl"><style:page-layout-properties fo:page-width="14.8cm" fo:page-height="21cm" fo:margin="1cm"/></style:page-layout>
            </office:automatic-styles>"#,
        ),
    )
    .unwrap();
    let page = doc.page.unwrap();
    assert_eq!(page.iso_name().as_deref(), Some("A5"));
    assert_eq!(page.text_width(), 128.0);
}

#[test]
fn a_master_page_naming_no_layout_that_exists_is_no_page() {
    let doc = read_bytes(
        "x.fodt",
        &flat(
            r#"<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="missing"/></office:master-styles>"#,
        ),
    )
    .unwrap();
    assert_eq!(doc.page, None);
}

#[test]
fn the_package_form_reads_its_page_from_styles_xml() {
    let doc = read_file(&data("picture.odt")).unwrap();
    assert!((doc.page.unwrap().width - 215.9).abs() < 1e-6);
}

#[test]
fn reading_the_page_changes_nothing_on_save() {
    for name in ["numbered-list.fodt", "picture.fodt"] {
        let bytes = std::fs::read(data(name)).unwrap();
        let doc = read_bytes(name, &bytes).unwrap();
        assert_eq!(odf::write(&doc, Form::Flat).unwrap(), bytes, "{name}");
    }
}

/// `doc/odt-format.md` §5c fact 3: widows and orphans are applied only where a document states
/// them, and Writer states them on its default paragraph style.
#[test]
fn the_default_paragraph_styles_widows_and_orphans_are_read() {
    let opened = |bytes: &[u8]| {
        let app = grind_text::App::new();
        app.open_bytes("x.fodt", bytes).unwrap();
        let stated = app.paragraph_defaults();
        (stated.widows, stated.orphans)
    };
    let file = |name: &str| std::fs::read(data(name)).unwrap();
    assert_eq!(
        opened(&file("edited-default-paragraph-style.fodt")),
        (Some(2), Some(2))
    );
    assert_eq!(opened(&file("numbered-list.fodt")), (None, None));
    let made = flat(
        r#"<office:styles><style:default-style style:family="paragraph"><style:paragraph-properties fo:widows="3" fo:orphans="nonsense"/></style:default-style>
           <style:default-style style:family="table"><style:paragraph-properties fo:widows="9"/></style:default-style></office:styles>"#,
    );
    assert_eq!(opened(&made), (Some(3), None));
}

const MARGINALS: &str = r#"<office:automatic-styles>
  <style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/>
    <style:header-style><style:header-footer-properties fo:min-height="0.1cm" fo:margin-bottom="0.5cm"/></style:header-style>
    <style:footer-style><style:header-footer-properties fo:margin-top="0.4cm"/></style:footer-style>
  </style:page-layout>
</office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1">
  <style:header><text:p text:style-name="Header">The <text:span>head</text:span><text:tab/>line</text:p></style:header>
  <style:footer><text:p text:style-name="Footer">pg <text:page-number text:select-page="current">7</text:page-number> of <text:page-count>9</text:page-count></text:p></style:footer>
</style:master-page></office:master-styles>"#;

/// `doc/odt-format.md` §5c fact 9: the master page's header and footer, their paragraphs as text
/// and fields, and the room the page layout gives them — read, and never written.
#[test]
fn the_master_pages_header_and_footer_are_read() {
    use grind_text::marginal::Part;
    let doc = read_bytes("x.fodt", &flat(MARGINALS)).unwrap();
    let header = doc.header.expect("a header");
    assert_eq!(header.paragraphs.len(), 1);
    assert_eq!(header.paragraphs[0].style.as_deref(), Some("Header"));
    assert_eq!(
        header.paragraphs[0].parts,
        vec![Part::Text("The head\tline".into())]
    );
    assert!((header.min_height - 1.0).abs() < 1e-9 && (header.spacing - 5.0).abs() < 1e-9);
    let footer = doc.footer.expect("a footer");
    assert_eq!(
        footer.paragraphs[0].parts,
        vec![
            Part::Text("pg ".into()),
            Part::PageNumber(None),
            Part::Text(" of ".into()),
            Part::PageCount(None),
        ]
    );
    assert!((footer.spacing - 4.0).abs() < 1e-9 && footer.min_height == 0.0);
}

/// A header's spans look as a body run's do: an automatic style's formatting resolved onto the
/// piece, a named one kept by name, and a field inside a span formatted as the span is.
#[test]
fn a_headers_spans_keep_their_formatting() {
    let styles = r#"<office:styles>
  <style:style style:name="Emphasis" style:family="text"><style:text-properties fo:font-style="italic"/></style:style>
</office:styles><office:automatic-styles>
  <style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
  <style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout>
</office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1">
  <style:header><text:p>Plain <text:span text:style-name="Emphasis">said <text:span text:style-name="T1">loud <text:page-number>1</text:page-number></text:span></text:span></text:p></style:header>
</style:master-page></office:master-styles>"#;
    let app = grind_text::App::new();
    app.open_bytes("x.fodt", &flat(styles)).expect("opens");
    let header = app.marginals().0.expect("a header");
    let shown: Vec<(String, Option<String>, Option<String>)> = header.paragraphs[0]
        .pieces(4, 9)
        .map(|(text, look)| {
            let look = app.shown(look.expect("every piece has its look"));
            (text, look.font_style, look.font_weight)
        })
        .collect();
    let it = |text: &str, style: Option<&str>, weight: Option<&str>| {
        (
            text.to_owned(),
            style.map(str::to_owned),
            weight.map(str::to_owned),
        )
    };
    assert_eq!(
        shown,
        vec![
            it("Plain ", None, None),
            it("said ", Some("italic"), None),
            it("loud ", Some("italic"), Some("bold")),
            it("4", Some("italic"), Some("bold")),
        ]
    );
}

/// §5c facts 27 and 29: a picture anchored to a header paragraph is kept with where its graphic
/// style, down its parents, places it, and one set as a character as such; one pushing text aside
/// is not.
#[test]
fn a_headers_anchored_picture_is_read_with_its_placement() {
    use grind_text::marginal::Placed;
    let styles = r#"<office:styles>
  <style:style style:name="Graphics" style:family="graphic"><style:graphic-properties style:vertical-pos="top" style:vertical-rel="paragraph"/></style:style>
</office:styles><office:automatic-styles>
  <style:style style:name="fr1" style:family="graphic" style:parent-style-name="Graphics"><style:graphic-properties style:wrap="run-through" style:horizontal-pos="right" style:horizontal-rel="page-content"/></style:style>
  <style:style style:name="fr2" style:family="graphic"><style:graphic-properties style:wrap="none"/></style:style>
  <style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout>
</office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1">
  <style:header><text:p>Logo<draw:frame draw:style-name="fr1" text:anchor-type="paragraph" svg:x="1cm" svg:y="0.5cm" svg:width="4cm" svg:height="2cm"><draw:image><office:binary-data>iVBORw0KGgo=</office:binary-data></draw:image></draw:frame><draw:frame draw:style-name="fr1" text:anchor-type="as-char" svg:width="4cm" svg:height="2cm"><draw:image><office:binary-data>iVBORw0KGgo=</office:binary-data></draw:image></draw:frame><draw:frame draw:style-name="fr2" text:anchor-type="paragraph" svg:width="4cm" svg:height="2cm"><draw:image><office:binary-data>iVBORw0KGgo=</office:binary-data></draw:image></draw:frame></text:p></style:header>
</style:master-page></office:master-styles>"#;
    let made = String::from_utf8(flat(styles)).unwrap().replace(
        "<office:document ",
        "<office:document xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
         xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" ",
    );
    let doc = read_bytes("x.fodt", made.as_bytes()).unwrap();
    let header = doc.header.expect("a header");
    let pictures = &header.paragraphs[0].pictures;
    assert_eq!(pictures.len(), 2, "not the one with no wrap");
    assert!(!pictures[0].inline && pictures[1].inline);
    let picture = &pictures[0];
    assert_eq!(picture.mime, "image/png");
    assert_eq!((picture.width, picture.height), (40.0, 20.0));
    let placed = |pos: &str, rel: &str, offset| Placed {
        pos: pos.into(),
        rel: rel.into(),
        offset,
    };
    assert_eq!(picture.across, placed("right", "page-content", 10.0));
    assert_eq!(
        picture.down,
        placed("top", "paragraph", 5.0),
        "from its parent"
    );
}

/// LibreOffice wraps a header's paragraphs in a `text:section` when someone put one there
/// (`sw/qa/extras/layout/data/tdf116848.odt`), and a field other than the page's number and count
/// shows its cached text on paper as it does in the body: both are the header's own text.
#[test]
fn a_headers_section_and_its_other_fields_are_read() {
    use grind_text::marginal::Part;
    let bytes = flat(
        r#"<office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout></office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1">
  <style:header><text:section text:name="Head"><text:p>Cairn-Terrier</text:p><text:p>A street, 9404 Rorschacherberg</text:p></text:section></style:header>
  <style:footer><text:section text:name="Foot"><text:p><text:file-name text:display="full">/x/test.fodt</text:file-name><text:tab/>Seite <text:page-number>2</text:page-number><text:note text:id="n1"><text:note-citation>1</text:note-citation><text:note-body><text:p>never</text:p></text:note-body></text:note></text:p></text:section></style:footer>
</style:master-page></office:master-styles>"#,
    );
    let doc = read_bytes("x.fodt", &bytes).unwrap();
    let header = doc.header.expect("a header");
    let texts: Vec<_> = header.paragraphs.iter().map(|p| p.parts.clone()).collect();
    assert_eq!(
        texts,
        [
            vec![Part::Text("Cairn-Terrier".into())],
            vec![Part::Text("A street, 9404 Rorschacherberg".into())],
        ]
    );
    let footer = doc.footer.expect("a footer");
    assert_eq!(
        footer.paragraphs[0].parts,
        vec![
            Part::Text("/x/test.fodt\tSeite ".into()),
            Part::PageNumber(None)
        ]
    );
}

/// A Word header is often a one-row table — a reference in one cell, a logo in the next — and a
/// list's items are paragraphs too: their text is the header's, in order, the labels dropped.
/// A table's paragraphs know their cell and the table its columns, as a body table's do.
#[test]
fn a_headers_table_and_list_are_read_as_its_paragraphs() {
    use grind_text::marginal::Part;
    let bytes = flat(
        r#"<office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout></office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1">
  <style:header><table:table xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" table:name="H"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell><text:p>Ref: 42</text:p></table:table-cell><table:table-cell><text:p>Page <text:page-number>1</text:page-number></text:p></table:table-cell></table:table-row></table:table><text:list><text:list-item><text:p>item</text:p></text:list-item></text:list></style:header>
</style:master-page></office:master-styles>"#,
    );
    let doc = read_bytes("x.fodt", &bytes).unwrap();
    let header = doc.header.expect("a header");
    let texts: Vec<_> = header.paragraphs.iter().map(|p| p.parts.clone()).collect();
    assert_eq!(
        texts,
        [
            vec![Part::Text("Ref: 42".into())],
            vec![Part::Text("Page ".into()), Part::PageNumber(None)],
            vec![Part::Text("item".into())],
        ]
    );
    let cells: Vec<_> = header
        .paragraphs
        .iter()
        .map(|p| p.cell.as_ref().map(|c| (c.table.as_str(), c.row, c.column)))
        .collect();
    assert_eq!(cells, [Some(("H", 0, 0)), Some(("H", 0, 1)), None]);
}

/// A footer table's merged cells say how far they reach, and its columns are as wide as their
/// styles say.
#[test]
fn a_footers_merged_cells_and_column_widths_are_read() {
    let bytes = flat(
        r#"<office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout>
<style:style style:name="W" style:family="table-column" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"><style:table-column-properties style:column-width="3cm"/></style:style></office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1">
  <style:footer><table:table xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" table:name="F"><table:table-column table:style-name="W" table:number-columns-repeated="3"/><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>wide</text:p></table:table-cell><table:covered-table-cell/><table:table-cell><text:p>right</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row></table:table></style:footer>
</style:master-page></office:master-styles>"#,
    );
    let doc = read_bytes("x.fodt", &bytes).unwrap();
    let footer = doc.footer.as_ref().expect("a footer");
    let cells: Vec<_> = footer
        .paragraphs
        .iter()
        .map(|p| {
            let c = p.cell.as_ref().expect("in a cell");
            (c.row, c.column, c.columns_spanned)
        })
        .collect();
    assert_eq!(
        cells,
        [(0, 0, 2), (0, 2, 1), (1, 0, 1), (1, 1, 1), (1, 2, 1)]
    );
    let look = doc.table_looks.get("F").expect("the table's look");
    assert_eq!(look.columns, [Some(30.0), Some(30.0), Some(30.0)]);
    assert_eq!(look.rows, 2);
}

#[test]
fn a_document_with_no_header_or_footer_has_none_and_saves_unchanged() {
    let doc = read_bytes("x.fodt", &flat("")).unwrap();
    assert!(doc.header.is_none() && doc.footer.is_none());
    let bytes = flat(MARGINALS);
    let doc = read_bytes("x.fodt", &bytes).unwrap();
    assert_eq!(odf::write(&doc, Form::Flat).unwrap(), bytes);
}

/// A field's own text is its cached value, and it is what a reader of the page sees: Writer's
/// `Figure <text:sequence>1</text:sequence>.` reads "Figure 1.". Shown and never flattened: a
/// save that would turn the field into plain text is refused, never written.
#[test]
fn a_fields_cached_text_is_shown_and_never_flattened_on_save() {
    let bytes = flat(
        r#"<office:body><office:text><text:p>Figure <text:sequence text:name="Illustration" text:formula="ooow:Figure">1</text:sequence>. Caption.</text:p><text:p>Dated <text:date>4 October 2026</text:date> and <text:author-name>Max</text:author-name>.</text:p></office:text></office:body>"#,
    );
    // `flat` puts the body in itself; this document is its own body.
    let bytes = String::from_utf8(bytes).unwrap().replace("<office:body><office:text><text:p>Hi</text:p></office:text></office:body></office:document>", "</office:document>").into_bytes();
    let app = grind_text::App::new();
    app.open_bytes("f.fodt", &bytes).unwrap();
    let view = app.get_viewport(0..app.block_count());
    let texts: Vec<String> = view.iter().map(|b| b.text.clone()).collect();
    assert_eq!(
        texts,
        vec!["Figure 1. Caption.", "Dated 4 October 2026 and Max."]
    );
    assert_eq!(
        app.save_bytes(Form::Flat).unwrap(),
        bytes,
        "untouched, it saves as it was"
    );
    app.insert_text(
        grind_text::Caret {
            block: 0,
            offset: 0,
        },
        "A ",
    )
    .unwrap();
    let saved = app.save_bytes(Form::Flat);
    match saved {
        Err(grind_text::Error::WouldLose(_)) => {}
        Ok(bytes) => assert!(
            String::from_utf8_lossy(&bytes).contains("<text:sequence"),
            "the field survives"
        ),
        Err(other) => panic!("{other}"),
    }
}

/// A table of contents' entries are what Writer last generated (`text:index-body`): shown as
/// blocks marked generated, and never written as such — a save puts the index element back as
/// the file had it, so a structural edit elsewhere still saves and keeps the index whole.
#[test]
fn an_indexs_entries_are_shown_and_its_element_kept_on_save() {
    let bytes = String::from_utf8(flat("")).unwrap().replace(
        "<text:p>Hi</text:p>",
        r#"<text:p>Before</text:p><text:table-of-content text:name="Contents"><text:table-of-content-source text:outline-level="3"/><text:index-body><text:index-title text:name="Contents"><text:p text:style-name="IndexTitle">Contents</text:p></text:index-title><text:p text:style-name="IndexLevel1">Abstract<text:tab/>1</text:p></text:index-body></text:table-of-content><text:p>After</text:p>"#,
    ).into_bytes();
    let app = grind_text::App::new();
    app.open_bytes("i.fodt", &bytes).unwrap();
    let view = app.get_viewport(0..app.block_count());
    let shown: Vec<(String, bool)> = view.iter().map(|b| (b.text.clone(), b.generated)).collect();
    assert_eq!(
        shown,
        vec![
            ("Before".into(), false),
            ("Contents".into(), true),
            ("Abstract\t1".into(), true),
            ("After".into(), false),
        ]
    );
    assert_eq!(app.save_bytes(Form::Flat).unwrap(), bytes);
    // A structural edit regenerates the body; the index comes back as it was, once.
    app.insert(4, grind_text::BlockKind::Paragraph, "New")
        .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(
        saved.matches("<text:table-of-content ").count(),
        1,
        "{saved}"
    );
    assert_eq!(saved.matches("Abstract").count(), 1, "{saved}");
    assert!(saved.contains("New"));
}

/// A section's paragraphs are the document's own text: read as blocks, where they had been
/// kept as one opaque element and shown as nothing.
#[test]
fn a_sections_paragraphs_are_read() {
    let bytes = String::from_utf8(flat("")).unwrap().replace(
        "<text:p>Hi</text:p>",
        r#"<text:p>Before</text:p><text:section text:name="S1"><text:p>Inside</text:p><text:h text:outline-level="2">Deeper</text:h></text:section><text:p>After</text:p>"#,
    ).into_bytes();
    let app = grind_text::App::new();
    app.open_bytes("s.fodt", &bytes).unwrap();
    let view = app.get_viewport(0..app.block_count());
    let texts: Vec<String> = view.iter().map(|b| b.text.clone()).collect();
    assert_eq!(texts, vec!["Before", "Inside", "Deeper", "After"]);
    assert_eq!(
        app.save_bytes(Form::Flat).unwrap(),
        bytes,
        "untouched, as it was"
    );
    app.set_text(1, "Changed").unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        saved.contains("<text:section text:name=\"S1\"><text:p>Changed</text:p>"),
        "{saved}"
    );
}

/// A block put between two of a section's joins it; one put at either edge stays outside.
#[test]
fn a_block_inserted_inside_a_section_joins_it() {
    use grind_text::BlockKind;
    let bytes = String::from_utf8(flat("")).unwrap().replace(
        "<text:p>Hi</text:p>",
        r#"<text:p>Before</text:p><text:section text:name="S1"><text:p>One</text:p><text:p>Two</text:p></text:section><text:p>After</text:p>"#,
    ).into_bytes();
    let inserted = |index: usize| {
        let app = grind_text::App::new();
        app.open_bytes("s.fodt", &bytes).unwrap();
        app.insert(index, BlockKind::Paragraph, "New").unwrap();
        let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
        assert_eq!(saved.matches("<text:section").count(), 1, "{saved}");
        let start = saved.find("<text:section").unwrap();
        let end = saved.find("</text:section>").unwrap();
        (start..end).contains(&saved.find("New").unwrap())
    };
    assert_eq!([1, 2, 3].map(inserted), [false, true, false]);
}

/// A footnote: its citation shows in the paragraph where it stands, the run holding the note's
/// own paragraphs for a printed page to put at its foot, and it is written back as it was.
#[test]
fn a_footnote_is_read_with_where_it_is_cited() {
    let bytes = String::from_utf8(flat("")).unwrap().replace(
        "<text:p>Hi</text:p>",
        r#"<text:p>A statement<text:note text:note-class="footnote" text:id="n1"><text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name="Footnote">The note's own text.</text:p></text:note-body></text:note> continues.</text:p>"#,
    ).into_bytes();
    let doc = grind_text::read_bytes("n.fodt", &bytes).unwrap();
    assert_eq!(doc.blocks[0].text(), "A statement1 continues.");
    let notes: Vec<_> = doc.notes().collect();
    assert_eq!(notes.len(), 1);
    let (at, note) = notes[0];
    assert_eq!((at.block, at.offset, note.citation.as_str()), (0, 11, "1"));
    assert!(!note.endnote);
    assert_eq!(note.paragraphs[0].text(1, 1), "The note's own text.");
    assert_eq!(note.paragraphs[0].style.as_deref(), Some("Footnote"));
    assert_eq!(grind_text::odf::write(&doc, Form::Flat).unwrap(), bytes);
}

/// In a package a header's paragraphs name `styles.xml`'s *own* automatic styles (`MP1`), which
/// `content.xml` may declare again under the same name for something else — so the header keeps
/// the one from its own part, centred, and the body's `MP1` stays the body's.
#[test]
fn a_headers_automatic_style_is_the_one_from_its_own_part() {
    let styles = format!(
        r#"<office:document-styles {NS}><office:styles>
  <style:style style:name="Header" style:family="paragraph"><style:text-properties fo:font-size="9pt"/></style:style>
</office:styles><office:automatic-styles>
  <style:style style:name="MP1" style:family="paragraph" style:parent-style-name="Header"><style:paragraph-properties fo:text-align="center"/></style:style>
  <style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout>
</office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1">
  <style:header><text:p text:style-name="MP1">Letterhead</text:p></style:header>
  <style:header-first><text:p text:style-name="MP1">First letterhead</text:p></style:header-first>
</style:master-page></office:master-styles></office:document-styles>"#
    );
    let content = format!(
        r#"<office:document-content {NS}><office:automatic-styles>
  <style:style style:name="MP1" style:family="paragraph"><style:paragraph-properties fo:text-align="end"/></style:style>
</office:automatic-styles><office:body><office:text><text:p text:style-name="MP1">Body</text:p></office:text></office:body></office:document-content>"#
    );
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("mimetype", stored).unwrap();
    std::io::Write::write_all(&mut zip, b"application/vnd.oasis.opendocument.text").unwrap();
    for (name, bytes) in [("styles.xml", &styles), ("content.xml", &content)] {
        zip.start_file(name, stored).unwrap();
        std::io::Write::write_all(&mut zip, bytes.as_bytes()).unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();

    let app = grind_text::App::new();
    app.open_bytes("x.odt", &bytes).expect("opens");
    let (header, _) = app.marginals();
    let header = header.expect("a header");
    let props = app
        .resolve_style(header.paragraphs[0].style.as_deref())
        .props;
    assert_eq!(props.text_align.as_deref(), Some("center"));
    assert_eq!(
        props.font_size.as_deref(),
        Some("9pt"),
        "and its parent's size"
    );
    let body = app.paragraph(0).expect("a block").props;
    assert_eq!(body.text_align.as_deref(), Some("end"));
    let first = app
        .master("Standard")
        .and_then(|m| m.first)
        .expect("a first page");
    let first = first.0.expect("its own header").paragraphs[0].style.clone();
    let props = app.resolve_style(first.as_deref()).props;
    assert_eq!(
        props.text_align.as_deref(),
        Some("center"),
        "a first page's too"
    );
}

/// A page's frame is its lines and padding, drawn around the text area; its fill is the
/// paper's, not the frame's, and a page with neither line nor padding has none.
#[test]
fn a_pages_frame_is_its_lines_and_padding() {
    let frame = |properties: &str| {
        let styles = format!(
            r#"<office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties {properties}/></style:page-layout></office:automatic-styles>
<office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles>"#
        );
        let app = grind_text::App::new();
        app.open_bytes("x.fodt", &flat(&styles)).expect("opens");
        app.master("Standard").expect("the master").frame
    };
    let lined = frame(r##"fo:border="0.5pt solid #000000" fo:background-color="#ffff00""##)
        .expect("a frame");
    assert!(lined.edge(0).is_some());
    assert_eq!(lined.background, None, "the fill is the paper's");
    let padded = frame(r#"fo:padding="0.2cm""#).expect("a frame");
    assert!(padded.padding.iter().all(|&pad| pad > 0.0));
    assert_eq!(frame(r#"fo:padding="0cm""#), None);
    assert_eq!(frame(r##"fo:background-color="#ffff00""##), None);
}

/// A named paragraph style's master page and list style, and a page layout's picture set at
/// its own size in a corner (`doc/odt-format.md` §5c fact 44).
#[test]
fn a_named_styles_master_and_list_and_a_placed_background_are_read() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let doc = read_bytes(
        "x.fodt",
        &flat(&format!(
            r#"<office:styles>
              <style:style style:name="Chapter" style:family="paragraph" style:master-page-name="Wide" style:list-style-name="L1"/>
              <style:style style:name="Plain" style:family="paragraph" style:master-page-name=""/>
            </office:styles>
            <office:automatic-styles xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0">
              <style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" draw:fill="bitmap" style:repeat="no-repeat" draw:fill-image-width="3cm" draw:fill-image-height="2cm" draw:fill-image-ref-point="top-right"><style:background-image><office:binary-data>{png}</office:binary-data></style:background-image></style:page-layout-properties></style:page-layout>
            </office:automatic-styles>
            <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles>"#
        )),
    )
    .unwrap();
    let chapter = &doc.paragraph_styles["Chapter"].props;
    assert_eq!(chapter.master_page.as_deref(), Some("Wide"));
    assert_eq!(chapter.list_style.as_deref(), Some("L1"));
    assert_eq!(doc.paragraph_styles["Plain"].props.master_page, None);
    let background = doc.masters["Standard"]
        .background
        .as_ref()
        .expect("a picture");
    assert_eq!(background.mime, "image/png");
    let (width, height, at) = background.placed.as_ref().expect("placed");
    assert!((width - 30.0).abs() < 1e-9 && (height - 20.0).abs() < 1e-9);
    assert_eq!(at, "top-right");
}

/// A page layout's `style:page-usage`, and the endnotes' own configuration beside the
/// footnotes'.
#[test]
fn a_layouts_page_usage_and_the_endnotes_configuration_are_read() {
    let usage = |stated: &str| {
        let doc = read_bytes(
            "x.fodt",
            &flat(&format!(
                r#"<office:automatic-styles><style:page-layout style:name="pm1" style:page-usage="{stated}"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/></style:page-layout></office:automatic-styles>
                <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles>"#
            )),
        )
        .unwrap();
        doc.masters["Standard"].usage
    };
    use grind_text::model::PageUsage;
    assert_eq!(usage("left"), PageUsage::Left);
    assert_eq!(usage("right"), PageUsage::Right);
    assert_eq!(usage("mirrored"), PageUsage::Mirrored);
    assert_eq!(usage("all"), PageUsage::default());

    let doc = read_bytes(
        "x.fodt",
        &flat(
            r#"<office:styles>
              <text:notes-configuration text:note-class="footnote" text:citation-style-name="Foot"/>
              <text:notes-configuration text:note-class="endnote" text:citation-style-name="End"/>
            </office:styles>"#,
        ),
    )
    .unwrap();
    assert_eq!(doc.note_look.footnote.note.as_deref(), Some("Foot"));
    assert_eq!(doc.note_look.endnote.note.as_deref(), Some("End"));
}

/// Two indexes come back once each after a structural edit, and an element no index is made of
/// is not read as one. A layout's empty `style:num-format` is no format, and an element in a
/// page layout other than its properties states no page.
#[test]
fn two_indexes_stay_two_and_an_unknown_element_is_none() {
    let index = |name: &str, entry: &str| {
        format!(
            r#"<text:alphabetical-index text:name="{name}"><text:alphabetical-index-source/><text:index-body><text:p>{entry}</text:p></text:index-body></text:alphabetical-index>"#
        )
    };
    let bytes = String::from_utf8(flat(
        r#"<office:automatic-styles><style:page-layout style:name="pm1"><style:unknown fo:page-width="5cm" fo:page-height="5cm"/><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" style:num-format=""/></style:page-layout></office:automatic-styles>
        <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles>"#,
    ))
    .unwrap()
    .replace(
        "<text:p>Hi</text:p>",
        &format!(
            "<text:p>Before</text:p>{}{}<text:unknown><text:p>Inside</text:p></text:unknown>",
            index("One", "apple"),
            index("Two", "pear")
        ),
    )
    .into_bytes();
    let doc = read_bytes("i.fodt", &bytes).unwrap();
    let mut ids: Vec<u64> = doc
        .blocks
        .iter()
        .filter_map(|block| Some(block.generated.as_ref()?.index))
        .collect();
    ids.dedup();
    assert_eq!(ids.len(), 2, "each index has an identity of its own");
    assert_eq!(doc.page.unwrap().iso_name().as_deref(), Some("A4"));
    assert_eq!(doc.masters["Standard"].number_format, None);
    let app = grind_text::App::new();
    app.open_bytes("i.fodt", &bytes).unwrap();
    let view = app.get_viewport(0..app.block_count());
    let generated: Vec<String> = view
        .iter()
        .filter(|b| b.generated)
        .map(|b| b.text.clone())
        .collect();
    assert_eq!(generated, ["apple", "pear"]);
    app.insert(0, grind_text::BlockKind::Paragraph, "New")
        .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    for entry in ["apple", "pear"] {
        assert_eq!(saved.matches(entry).count(), 1, "{saved}");
    }
}

/// A section opens with its own start tag as the file spelled it; an empty one, written
/// `<text:section/>`, with one made from its name.
#[test]
fn a_section_opens_with_its_own_tag() {
    let bytes = String::from_utf8(flat(""))
        .unwrap()
        .replace(
            "<text:p>Hi</text:p>",
            r#"<text:section text:style-name="Sect1" text:name="S"><text:p>x</text:p></text:section><text:section text:name="E"/>"#,
        )
        .into_bytes();
    let doc = read_bytes("s.fodt", &bytes).unwrap();
    let starts: Vec<&str> = doc.sections.iter().map(|s| s.start.as_str()).collect();
    assert_eq!(
        starts,
        [
            r#"<text:section text:style-name="Sect1" text:name="S">"#,
            r#"<text:section text:name="E">"#
        ]
    );
}

/// What a list item holds and no block is made of stays out of the body's own elements: an edit
/// elsewhere writes the list back as one list.
#[test]
fn an_unknown_element_in_a_list_item_is_not_carried_beside_the_list() {
    let bytes = String::from_utf8(flat(""))
        .unwrap()
        .replace(
            "<text:p>Hi</text:p>",
            "<text:list><text:list-item><text:p>One</text:p><text:soft-page-break/></text:list-item><text:list-item><text:p>Two</text:p></text:list-item></text:list>",
        )
        .into_bytes();
    let app = grind_text::App::new();
    app.open_bytes("l.fodt", &bytes).unwrap();
    app.insert(0, grind_text::BlockKind::Paragraph, "New")
        .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(!saved.contains("continue-numbering"), "{saved}");
}
