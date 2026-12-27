// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tables — the second axis of the flat block sequence. **\[ODT\]**
//!
//! `doc/text-core.md`'s Tables section, made behavioural. Everything here is about the one
//! decision the model makes: a cell is a **coordinate carried beside the block's kind**, not a
//! kind of its own, because `table-table-cell-content` is `zeroOrMore text-content`
//! (rng:16126) — the body's own production — so a cell holds paragraphs, headings and lists
//! exactly as the body does.
//!
//! What that buys is checked here too, and it is the interesting half: **nothing else had to
//! change.** `p12` is the twelfth block whether it is in a table or not, so the caret
//! operations, `App::set_char_style`, bookmarks and the outline all reach inside a cell without
//! knowing tables exist. A test that a *table* survives is a test that the reader and writer
//! agree; the tests at the end are the ones that say the model was shaped right.

use grind_text::model::{BlockKind, Document, Run};
use grind_text::table_look::Axis;
use grind_text::{App, Caret, Form, odf};
use std::assert_matches;

/// A flat ODT with `body` between the usual wrappers, declaring the namespaces a table needs.
fn fodt(body: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
 office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:body><office:text>{body}</office:text></office:body>
</office:document>"#
    )
    .into_bytes()
}

/// Every block as `(text, table!rowxcolumn)`, which is the whole of what these tests assert.
fn cells(doc: &Document) -> Vec<(String, String)> {
    doc.blocks
        .iter()
        .map(|block| {
            let cell = match &block.cell {
                Some(cell) => format!("{}!r{}c{}", cell.table, cell.row, cell.column),
                None => String::new(),
            };
            (block.text(), cell)
        })
        .collect()
}

#[test]
fn a_cell_holds_blocks_and_a_block_knows_which_cell_it_is_in() {
    let doc = odf::read(&fodt(
        r#"<text:p>before</text:p>
        <table:table table:name="Prices">
         <table:table-column table:number-columns-repeated="2"/>
         <table:table-row>
          <table:table-cell><text:p>Item</text:p></table:table-cell>
          <table:table-cell><text:h text:outline-level="3">Price</text:h></table:table-cell>
         </table:table-row>
         <table:table-row>
          <table:table-cell><text:p>Oak</text:p><text:p>second paragraph</text:p></table:table-cell>
          <table:table-cell><text:list><text:list-item><text:p>a list</text:p></text:list-item></text:list></table:table-cell>
         </table:table-row>
        </table:table>
        <text:p>after</text:p>"#,
    ))
    .expect("parses");

    assert_eq!(
        cells(&doc),
        vec![
            ("before".to_owned(), String::new()),
            ("Item".to_owned(), "Prices!r0c0".to_owned()),
            ("Price".to_owned(), "Prices!r0c1".to_owned()),
            ("Oak".to_owned(), "Prices!r1c0".to_owned()),
            // Two blocks in one cell — the cell is the coordinate, not the container.
            ("second paragraph".to_owned(), "Prices!r1c0".to_owned()),
            ("a list".to_owned(), "Prices!r1c1".to_owned()),
            ("after".to_owned(), String::new()),
        ]
    );
    // A cell holds whatever the body holds, which is the schema's own claim (rng:16126) and
    // the reason `BlockKind` gained nothing.
    assert_eq!(doc.blocks[2].kind, BlockKind::Heading { level: 3 });
    assert_eq!(doc.blocks[5].kind, BlockKind::bullet(1));
}

/// **The normalisation that keeps reading idempotent**, and it is measured rather than chosen:
/// LibreOffice materialises a paragraph in an empty cell on every save (`doc/odt-format.md`
/// §5b), so a model that left the cell blockless would gain a block on the first round trip.
#[test]
fn an_empty_cell_is_one_empty_paragraph() {
    let doc = odf::read(&fodt(
        r#"<table:table table:name="T">
         <table:table-column/>
         <table:table-row><table:table-cell/></table:table-row>
        </table:table>"#,
    ))
    .expect("parses");
    assert_eq!(doc.blocks.len(), 1);
    assert!(doc.blocks[0].is_empty());
    assert_eq!(
        doc.blocks[0].cell.as_ref().map(|c| c.column),
        Some(0),
        "and it is in the cell, not beside it"
    );
}

/// `text:s`'s doctrine on two more axes: a repeat is run-length encoding, expanded on the way
/// in so that nothing downstream has to know it was ever written that way.
#[test]
fn repeated_rows_and_columns_are_expanded() {
    let doc = odf::read(&fodt(
        r#"<table:table table:name="T">
         <table:table-column table:number-columns-repeated="3"/>
         <table:table-row table:number-rows-repeated="2">
          <table:table-cell table:number-columns-repeated="3"><text:p>x</text:p></table:table-cell>
         </table:table-row>
        </table:table>"#,
    ))
    .expect("parses");
    let placed: Vec<String> = cells(&doc).into_iter().map(|(_, cell)| cell).collect();
    assert_eq!(
        placed,
        vec!["T!r0c0", "T!r0c1", "T!r0c2", "T!r1c0", "T!r1c1", "T!r1c2"],
        "two rows of three, from one row element and one cell element"
    );
    assert!(doc.blocks.iter().all(|b| b.text() == "x"));
}

/// A span is carried, and so are the positions it covers — the second half being what keeps a
/// merged table the same *shape* through a regenerate.
#[test]
fn a_span_survives_and_its_covered_positions_are_written_back() {
    let doc = odf::read(&fodt(
        r#"<table:table table:name="T">
         <table:table-column table:number-columns-repeated="2"/>
         <table:table-row>
          <table:table-cell table:number-columns-spanned="2"><text:p>wide</text:p></table:table-cell>
          <table:covered-table-cell/>
         </table:table-row>
         <table:table-row>
          <table:table-cell><text:p>a</text:p></table:table-cell>
          <table:table-cell><text:p>b</text:p></table:table-cell>
         </table:table-row>
        </table:table>"#,
    ))
    .expect("parses");
    let span = doc.blocks[0].cell.as_ref().expect("in a cell");
    assert_eq!((span.columns_spanned, span.rows_spanned), (2, 1));
    // The covered position contributes no block, and the row below is not shifted by it.
    assert_eq!(
        cells(&doc).into_iter().map(|(_, c)| c).collect::<Vec<_>>(),
        vec!["T!r0c0", "T!r1c0", "T!r1c1"]
    );

    let mut regenerated = doc.clone();
    regenerated.source = None;
    let out = String::from_utf8(odf::write(&regenerated, Form::Flat).expect("writes")).unwrap();
    assert!(out.contains(r#"table:number-columns-spanned="2""#));
    assert!(
        out.contains("<table:covered-table-cell/>"),
        "the covered position is written back, or the table changes shape:\n{out}"
    );
    let back = odf::read(out.as_bytes()).expect("reads back");
    assert_eq!(cells(&back), cells(&doc));
}

/// **A nested table is flattened into the cell that holds it.** The text is kept and the inner
/// structure is not, which is a decision rather than an omission: a nested table splits the
/// outer table's run of blocks in two, and a flat model cannot then say which half is which
/// (`text/src/model.rs`). Loop C found it, in a corpus document whose outer table came back
/// with 198 more blocks than it went in with, because its second half was written as a table of
/// its own starting at row 0.
#[test]
fn a_nested_table_reads_as_paragraphs_of_the_cell_holding_it() {
    let doc = odf::read(&fodt(
        r#"<table:table table:name="Outer">
         <table:table-column table:number-columns-repeated="2"/>
         <table:table-row>
          <table:table-cell>
           <text:p>holds a table</text:p>
           <table:table table:name="Inner">
            <table:table-column/>
            <table:table-row><table:table-cell><text:p>inner</text:p></table:table-cell></table:table-row>
           </table:table>
          </table:table-cell>
          <table:table-cell><text:p>beside it</text:p></table:table-cell>
         </table:table-row>
        </table:table>"#,
    ))
    .expect("parses");
    assert_eq!(
        cells(&doc),
        vec![
            ("holds a table".to_owned(), "Outer!r0c0".to_owned()),
            ("inner".to_owned(), "Outer!r0c0".to_owned()),
            ("beside it".to_owned(), "Outer!r0c1".to_owned()),
        ],
        "the inner table's text is kept, in the cell that held it"
    );
    // And the outer table is therefore still one run of consecutive blocks, which is what the
    // writer folds on.
    assert_eq!(doc.table(0), Some(0..3));
}

/// A table is the **maximal run of consecutive blocks naming it**, so a paragraph between two
/// tables of the same name makes them two tables. The only reading a flat sequence can offer,
/// and the one the writer, the projection and every shell share.
#[test]
fn a_table_is_the_run_of_blocks_that_name_it() {
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "before")
        .expect("inserts");
    app.insert_table(1, 2, 2, None).expect("inserts a table");
    app.insert(5, BlockKind::Paragraph, "after")
        .expect("inserts");

    let table = app.table(1).expect("p2 is in a table");
    assert_eq!(table.name, "Table1");
    assert_eq!(table.blocks, 1..5);
    assert_eq!((table.rows, table.columns), (2, 2));
    assert_eq!(app.table(0), None, "a paragraph is not in a table");
    assert_eq!(app.table(5), None);

    // A second table gets a name of its own, or the two would fold into one.
    app.insert_table(6, 1, 1, None).expect("inserts");
    assert_eq!(app.table(6).expect("the second").name, "Table2");
}

/// A table pasted from another program arrives filled, as wide as its widest row, in one undo step.
#[test]
fn a_table_arrives_filled_from_its_cells() {
    let app = App::new();
    let cells = vec![
        vec!["Region".to_owned(), "Revenue".to_owned()],
        vec!["North\nand east".to_owned()],
    ];
    app.insert_table_with(1, &cells, None)
        .expect("inserts a filled table");

    let table = app.table(1).expect("p2 is in a table");
    assert_eq!((table.rows, table.columns), (2, 2));
    assert_eq!(app.input_text(1).unwrap(), "Region");
    assert_eq!(app.input_text(2).unwrap(), "Revenue");
    assert_eq!(app.input_text(3).unwrap(), "North\nand east");
    assert_eq!(app.input_text(4).unwrap(), "", "the short row is padded");

    assert!(app.undo(), "undoes");
    assert_eq!(app.block_count(), 1, "the whole table was one step");
    assert!(app.insert_table_with(0, &[], None).is_err());
}

/// A pasted table goes before the caret's block when the caret starts it, after it otherwise, and
/// never into a cell.
#[test]
fn a_pasted_table_goes_beside_the_caret_block() {
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "words")
        .expect("inserts");
    let cells = vec![vec!["a".to_owned()]];
    let caret = |block, offset| Caret { block, offset };

    assert_eq!(app.paste_table(caret(0, 0), &cells).unwrap(), 0);
    assert_eq!(app.input_text(1).unwrap(), "words");
    assert_eq!(app.paste_table(caret(1, 2), &cells).unwrap(), 2);
    assert!(app.table(2).is_some());
    assert!(
        app.paste_table(caret(0, 0), &cells).is_err(),
        "not inside a cell"
    );
}

/// The claim the whole design rests on: **every other verb already worked inside a cell.**
/// Nothing in this test is table-aware — it types, formats, splits and bookmarks at addresses
/// that happen to be cells.
#[test]
fn every_other_edit_reaches_into_a_cell_unchanged() {
    let app = App::new();
    app.insert_table(0, 2, 2, None).expect("inserts a table");
    let caret = |block, offset| Caret { block, offset };

    // Typing.
    app.insert_text(caret(0, 0), "Region").expect("types");
    app.insert_text(caret(1, 0), "Revenue").expect("types");
    assert_eq!(app.input_text(0).unwrap(), "Region");

    // Formatting, over a span inside one cell.
    let mut bold = grind_text::CharStyle::default();
    bold.set_bold(true);
    app.set_char_style(caret(0, 0), caret(0, 6), &bold)
        .expect("formats");
    assert!(app.char_style(caret(0, 0), caret(0, 6)).unwrap().is_bold());

    // Splitting, which makes a *second block in the same cell* rather than a new cell.
    app.split_block(caret(0, 6)).expect("splits");
    let view = app.get_viewport(0..app.block_count());
    let first = view.get(0).expect("the first block");
    let second = view.get(1).expect("the block the split made");
    assert_eq!(first.cell, second.cell, "both in the same cell");
    assert_eq!(app.table(0).expect("still one table").blocks.len(), 5);

    // A bookmark, which is `loc.rs`'s stable address — inside a cell like anywhere else.
    app.set_bookmark("here", Some(2)).expect("names it");
    assert_eq!(app.bookmarks(), vec![("here".to_owned(), 2)]);
}

/// A written table is one LibreOffice's schema allows: at least one `table:table-column`, since
/// `table-columns-and-groups` is a `oneOrMore` (rng:14200), and everything written validates (R2).
#[test]
fn a_written_table_declares_its_columns() {
    let app = App::new();
    app.insert_table(0, 1, 3, Some("Prices".to_owned()))
        .expect("inserts");
    app.insert(3, BlockKind::Paragraph, "after")
        .expect("inserts");
    let bytes = app.save_bytes(Form::Flat).expect("writes");
    let out = String::from_utf8(bytes).expect("utf-8");

    assert!(
        out.contains(r#"<table:table table:name="Prices">"#),
        "{out}"
    );
    assert!(
        out.contains(r#"<table:table-column table:number-columns-repeated="3"/>"#),
        "one column element covering all three:\n{out}"
    );
    assert_eq!(out.matches("<table:table-row>").count(), 1);
    assert!(
        out.contains(r#"xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0""#),
        "and the namespace it needs, declared because it is used (R3)"
    );
}

/// A run inside a cell is a run: the writer's whitespace and formatting machinery is the same
/// one, reached through the same code path, which is what "a cell holds blocks" means in
/// practice.
#[test]
fn a_cells_content_is_written_like_any_other_block() {
    let doc = odf::read(&fodt(
        r#"<table:table table:name="T"><table:table-column/>
         <table:table-row><table:table-cell><text:p>a<text:tab/>b <text:s/>c</text:p></table:table-cell></table:table-row>
        </table:table>"#,
    ))
    .expect("parses");
    assert_eq!(doc.blocks[0].text(), "a\tb  c");
    assert_matches!(doc.blocks[0].runs[1], Run::Tab);

    let mut regenerated = doc.clone();
    regenerated.source = None;
    let bytes = odf::write(&regenerated, Form::Flat).expect("writes");
    let back = odf::read(&bytes).expect("reads back");
    assert_eq!(back.blocks[0].text(), "a\tb  c", "tab and spaces survived");
    assert_eq!(back.blocks[0].cell, doc.blocks[0].cell);
}

/// What a table *looks* like — its column widths, its cells' styles and which rows are its
/// heading — read for showing and printing and never written (`grind_text::table_look`).
#[test]
fn a_tables_widths_cell_styles_and_header_rows_are_read() {
    let bytes = br##"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  office:mimetype="application/vnd.oasis.opendocument.text">
<office:styles>
  <style:style style:name="Head" style:family="table-cell"><style:table-cell-properties fo:border="0.5pt solid #174a5b" fo:padding="0.07in" fo:background-color="#287271" style:vertical-align="middle"/><style:paragraph-properties fo:text-align="center"/></style:style>
  <style:style style:name="Body" style:family="table-cell"><style:table-cell-properties fo:border-bottom="1pt solid #000000" fo:padding-left="0.1in"/></style:style>
  <style:style style:name="Double" style:family="table-cell"><style:table-cell-properties fo:border="6pt double #000000" style:border-line-width="0.05cm 0.05cm 0.1cm" style:border-line-width-top="0.1cm 0.05cm 0.05cm"/></style:style>
</office:styles>
<office:automatic-styles>
  <style:style style:name="W1" style:family="table-column"><style:table-column-properties style:column-width="1.5in"/></style:style>
  <style:style style:name="W2" style:family="table-column"><style:table-column-properties style:column-width="2in"/></style:style>
</office:automatic-styles>
<office:body><office:text><table:table table:name="T">
  <table:table-column table:style-name="W1"/><table:table-column table:style-name="W2" table:number-columns-repeated="2"/>
  <table:table-header-rows><table:table-row>
    <table:table-cell table:style-name="Head"><text:p>a</text:p></table:table-cell><table:table-cell table:style-name="Head"><text:p>b</text:p></table:table-cell><table:table-cell><text:p>c</text:p></table:table-cell>
  </table:table-row></table:table-header-rows>
  <table:table-row>
    <table:table-cell table:style-name="Body"><text:p>1</text:p></table:table-cell><table:table-cell table:style-name="Double"><text:p>2</text:p></table:table-cell><table:table-cell><text:p>3</text:p></table:table-cell>
  </table:table-row>
</table:table></office:text></office:body></office:document>"##;
    let doc = grind_text::read_bytes("t.fodt", bytes).unwrap();
    let look = doc.table_looks.get("T").expect("the table's look");
    let widths = &look.columns;
    assert_eq!(widths.len(), 3);
    assert!((widths[0] - 38.1).abs() < 1e-9 && (widths[2] - 50.8).abs() < 1e-9);
    assert!(look.header_rows.contains(&0) && !look.header_rows.contains(&1));
    let head = look.cell(0, 0).expect("a styled cell");
    assert_eq!(head.background.as_deref(), Some("#287271"));
    assert_eq!(
        head.border[0].as_deref(),
        Some("0.5pt solid #174a5b"),
        "fo:border is every side"
    );
    assert!((head.padding[0] - 1.778).abs() < 1e-9);
    assert_eq!(head.vertical_align.as_deref(), Some("middle"));
    let body = look.cell(1, 0).unwrap();
    assert_eq!(
        (body.border[0].as_deref(), body.border[2].as_deref()),
        (None, Some("1pt solid #000000"))
    );
    assert!((body.padding[3] - 2.54).abs() < 1e-9 && body.padding[0] == 0.0);
    assert!(look.cell(1, 2).is_none(), "an unstyled cell has no look");
    assert_eq!(look.rows, 2, "the header row counts");
    // `style:border-line-width` is every side, and a side's own spelling outranks it.
    let double = look.cell(1, 1).unwrap();
    assert_eq!(double.line_widths[2], Some([0.5, 0.5, 1.0]));
    assert_eq!(double.line_widths[0], Some([1.0, 0.5, 0.5]));
    assert_eq!(body.line_widths, [None; 4]);
    // As thick as its three widths, not its stated six points; the band between two rows is
    // as thick as the thickest border there, for every cell of the row.
    let edge = double.edge(grind_text::table_look::BOTTOM).unwrap();
    assert!((edge.thickness - 2.0 * 72.0 / 25.4).abs() < 1e-9);
    let mut look = look.clone();
    look.settle_bands(doc.blocks.iter().filter_map(|block| block.cell.as_ref()));
    assert_eq!(
        look.bands,
        [0.5, 2.0 * 72.0 / 25.4, 2.0 * 72.0 / 25.4],
        "the thickest of each"
    );
    let cell = |at: usize| doc.blocks[at].cell.as_ref().unwrap();
    assert_eq!(look.room(cell(0)), (0.5, None), "not the last row");
    assert_eq!(look.room(cell(3)), (look.bands[1], Some(look.bands[2])));
    assert_eq!(
        grind_text::odf::write(&doc, grind_text::Form::Flat).unwrap(),
        bytes.to_vec(),
        "reading the look changes nothing on save"
    );
}

/// A table's look lives in style names on the table, its columns, rows and cells, which the model
/// does not carry. An untouched table goes back as its own bytes when something beside it is
/// edited, and an edited one keeps every one of those names.
#[test]
fn a_tables_styles_survive_an_edit_beside_it_and_inside_it() {
    let table = r#"<table:table table:name="T" table:style-name="T"><table:table-column table:style-name="T.A" table:number-columns-repeated="2"/><table:table-header-rows><table:table-row table:style-name="R1"><table:table-cell table:style-name="T.A1" office:value-type="string"><text:p>head</text:p></table:table-cell><table:covered-table-cell table:style-name="T.B1"/></table:table-row></table:table-header-rows><table:table-row><table:table-cell table:style-name="T.A2" office:value-type="string"><text:p>a</text:p></table:table-cell><table:table-cell table:style-name="T.B2" office:value-type="string"><text:p>b</text:p></table:table-cell></table:table-row></table:table>"#;
    let bytes = fodt(&format!(
        "<text:p>before</text:p>{table}<text:p>after</text:p>"
    ));

    // Beside it: Enter in the paragraph before the table.
    let app = App::new();
    app.open_bytes("t.fodt", &bytes).unwrap();
    app.split_block(Caret {
        block: 0,
        offset: 3,
    })
    .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        saved.contains(table),
        "the untouched table is its own bytes:\n{saved}"
    );

    // Inside it: Enter in a cell, which adds a block to the table.
    let app = App::new();
    app.open_bytes("t.fodt", &bytes).unwrap();
    let a = 2; // before, head, a
    app.split_block(Caret {
        block: a,
        offset: 1,
    })
    .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    for name in [
        r#"table:style-name="T""#,
        r#"table:style-name="T.A""#,
        r#"table:style-name="R1""#,
        r#"table:style-name="T.A1""#,
        r#"table:style-name="T.B1""#,
        r#"table:style-name="T.A2""#,
        r#"table:style-name="T.B2""#,
        "<table:table-header-rows>",
    ] {
        assert!(saved.contains(name), "{name} kept:\n{saved}");
    }
    let back = odf::read(saved.as_bytes()).unwrap();
    assert_eq!(back.blocks.len(), app.block_count());
}

/// Backspace at the front of a cell is a no-op in every word processor: joining across a cell's
/// edge would leave a position in the table naming no block.
#[test]
fn a_block_is_never_joined_across_a_cells_edge() {
    let bytes = fodt(
        r#"<text:p>before</text:p><table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row></table:table>"#,
    );
    let app = App::new();
    app.open_bytes("t.fodt", &bytes).unwrap();
    assert!(app.join_block(0).is_err(), "out of the body into a cell");
    assert!(app.join_block(1).is_err(), "from one cell into the next");
    assert_eq!(app.block_count(), 3);

    // Two paragraphs of one cell join as any two do.
    let bytes = fodt(
        r#"<table:table table:name="T"><table:table-column/><table:table-row><table:table-cell><text:p>a</text:p><text:p>b</text:p></table:table-cell></table:table-row></table:table>"#,
    );
    app.open_bytes("t.fodt", &bytes).unwrap();
    app.join_block(0).unwrap();
    assert_eq!(app.input_text(0).unwrap(), "ab");
}

/// An empty cell is written in the schema's shortest form only when it holds a plain empty
/// paragraph: a paragraph style (which sets the row's height), or a bookmark, survives a table
/// written again.
#[test]
fn an_empty_cells_paragraph_keeps_its_style_and_bookmarks() {
    let bytes = fodt(
        r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="3"/>
          <table:table-row>
            <table:table-cell><text:p>Split me.</text:p></table:table-cell>
            <table:table-cell/>
            <table:table-cell/>
          </table:table-row>
          <table:table-row>
            <table:table-cell><text:p text:style-name="Small"/></table:table-cell>
            <table:table-cell><text:p><text:bookmark text:name="here"/></text:p></table:table-cell>
            <table:table-cell><text:p/></table:table-cell>
          </table:table-row>
        </table:table>"#,
    );
    let app = App::new();
    app.open_bytes("cells.fodt", &bytes).unwrap();
    app.split_block(Caret {
        block: 0,
        offset: 2,
    })
    .unwrap();
    let out = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let doc = odf::read(out.as_bytes()).unwrap();
    let in_cells: Vec<_> = doc
        .blocks
        .iter()
        .filter(|block| block.cell.as_ref().is_some_and(|cell| cell.row == 1))
        .map(|block| (block.style.clone(), block.runs.clone()))
        .collect();
    assert_eq!(
        in_cells,
        [
            (Some("Small".to_owned()), vec![]),
            (
                None,
                vec![Run::Bookmark {
                    name: "here".to_owned()
                }]
            ),
            (None, vec![]),
        ],
        "{out}"
    );
}

/// An empty cell is written in the schema's shortest form, which reads back as one empty
/// paragraph (`doc/odt-format.md` §5b); a cell with something in it holds its paragraph.
#[test]
fn an_empty_cell_is_written_short() {
    let app = App::new();
    app.insert_table(1, 1, 2, Some("T".into())).unwrap();
    app.insert_text(
        Caret {
            block: 2,
            offset: 0,
        },
        "x",
    )
    .unwrap();
    let xml = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        xml.contains("<table:table-cell/>\n      <table:table-cell>\n       <text:p>x</text:p>"),
        "{xml}"
    );
}

/// A table style's placement, and a row style's height and keep-together (`doc/odt-format.md` §5c
/// fact 26). A style of another family holding table properties places nothing.
#[test]
fn a_tables_placement_and_its_rows_height_and_keeping_are_read() {
    let bytes = br#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
  <style:style style:name="Tab" style:family="table"><style:table-properties style:width="10cm" table:align="center" fo:margin-left="1cm"/></style:style>
  <style:style style:name="Tall" style:family="table-row"><style:table-row-properties style:min-row-height="2cm" fo:keep-together="always"/></style:style>
  <style:style style:name="Loose" style:family="table-row"><style:table-row-properties fo:keep-together="auto"/><style:table-properties table:align="right"/></style:style>
</office:automatic-styles>
<office:body><office:text><table:table table:name="T" table:style-name="Tab">
  <table:table-column/>
  <table:table-row table:style-name="Tall"><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row>
  <table:table-row table:style-name="Loose"><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row>
</table:table><table:table table:name="U" table:style-name="Loose">
  <table:table-column/><table:table-row><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row>
</table:table></office:text></office:body></office:document>"#;
    let doc = grind_text::read_bytes("t.fodt", bytes).unwrap();
    let look = &doc.table_looks["T"];
    let placement = look.placement.as_ref().expect("placed");
    assert_eq!(placement.align.as_deref(), Some("center"));
    assert!((placement.width.unwrap() - 100.0).abs() < 1e-9);
    assert!((placement.margin_left - 10.0).abs() < 1e-9);
    assert!((look.row_heights[&0] - 20.0).abs() < 1e-9);
    assert!(!look.row_heights.contains_key(&1));
    assert!(look.kept_rows.contains(&0) && !look.kept_rows.contains(&1));
    assert_eq!(
        doc.table_looks.get("U").and_then(|u| u.placement.as_ref()),
        None
    );
}

/// Written again, a table's merges, its holes and its band of header rows are as they were.
#[test]
fn a_table_written_again_keeps_its_spans_holes_and_header_rows() {
    let cell = |attributes: &str, text: &str| {
        format!("<table:table-cell{attributes}><text:p>{text}</text:p></table:table-cell>")
    };
    let covered = "<table:covered-table-cell/>";
    let wide = r#" table:style-name="W" table:number-columns-spanned="2""#;
    let tall = r#" table:style-name="W" table:number-rows-spanned="2""#;
    let table = [
        "<table:table table:name=\"T\"><table:table-column table:number-columns-repeated=\"3\"/>",
        "<table:table-header-rows>",
        &format!(
            "<table:table-row>{}{covered}{}</table:table-row>",
            cell(wide, "wide"),
            cell("", "c")
        ),
        &format!(
            "<table:table-row>{}{}{}</table:table-row>",
            cell("", "d"),
            cell("", "e"),
            cell(tall, "tall")
        ),
        "</table:table-header-rows>",
        &format!(
            "<table:table-row>{}{}{covered}</table:table-row>",
            cell("", "g"),
            cell("", "h")
        ),
        "</table:table>",
    ]
    .concat();
    let app = App::new();
    app.open_bytes("t.fodt", &fodt(&format!("{table}<text:p>after</text:p>")))
        .unwrap();
    app.split_block(Caret {
        block: 5,
        offset: 1,
    })
    .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let flat: String = saved.lines().map(str::trim).collect();
    let again = table.replace("<text:p>g</text:p>", "<text:p>g</text:p><text:p></text:p>");
    assert!(
        flat.replace("<text:p/>", "<text:p></text:p>")
            .contains(&again),
        "{flat}"
    );
}

/// A table with no file behind it writes the element each position is.
#[test]
fn a_new_table_writes_covered_positions_and_empty_ones() {
    let mut doc = grind_text::projection::read(
        r#"grind text
table "T" {
    row { cell { p "a" }; cell span=2 rows=2 { p "b" }; cell { p "c" } }
    row { cell { p "d" }; cell { p "e" } }
}
"#,
    )
    .unwrap();
    doc.blocks.retain(|block| block.text() != "d");
    let xml = String::from_utf8(odf::write(&doc, Form::Flat).unwrap()).unwrap();
    let flat: String = xml.lines().map(str::trim).collect();
    let rows: Vec<Vec<&str>> = flat
        .split("<table:table-row>")
        .skip(1)
        .map(|row| {
            row.split("<table:")
                .skip(1)
                .map(|cell| &cell[..cell.find(['/', '>']).unwrap()])
                .collect()
        })
        .collect();
    assert_eq!(
        rows,
        [
            vec![
                "table-cell",
                "table-cell table:number-columns-spanned=\"2\" table:number-rows-spanned=\"2\"",
                "covered-table-cell",
                "table-cell",
            ],
            vec![
                "table-cell",
                "covered-table-cell",
                "covered-table-cell",
                "table-cell",
            ],
        ]
    );
}

/// The file's own table with its first rows' mark moved, its styles and other bytes kept.
#[test]
fn heading_rows_are_marked_and_unmarked_in_a_files_own_table() {
    let rows = |marked: &[&str], rest: &[&str]| {
        let row = |text: &&str| {
            format!(
                "<table:table-row table:style-name=\"R\">\
                 <table:table-cell table:style-name=\"C\" office:value-type=\"string\">\
                 <text:p>{text}</text:p></table:table-cell></table:table-row>"
            )
        };
        let marked: String = marked.iter().map(row).collect();
        let marked = match marked.as_str() {
            "" => marked,
            rows => format!("<table:table-header-rows>{rows}</table:table-header-rows>"),
        };
        format!(
            "<table:table table:name=\"T\" table:style-name=\"T\">\
             <table:table-column table:style-name=\"W\"/>{marked}{}</table:table>",
            rest.iter().map(row).collect::<String>()
        )
    };
    let app = App::new();
    let body = format!("{}<text:p>after</text:p>", rows(&["a"], &["b", "c"]));
    app.open_bytes("t.fodt", &fodt(&body)).unwrap();
    let saved = || -> String {
        let bytes = app.save_bytes(Form::Flat).unwrap();
        let xml = String::from_utf8(bytes).unwrap();
        xml.lines().map(str::trim).collect()
    };
    assert_eq!(app.table(0).unwrap().header_rows, 1);

    app.set_header_rows(1, 1).unwrap();
    assert!(!app.can_undo(), "it was so already");
    app.set_header_rows(1, 2).unwrap();
    assert_eq!(app.undo_name(), Some("Header Row"));
    assert!(saved().contains(&rows(&["a", "b"], &["c"])), "{}", saved());
    app.set_header_rows(2, 0).unwrap();
    assert!(
        saved().contains(&rows(&[], &["a", "b", "c"])),
        "{}",
        saved()
    );
    app.set_header_rows(2, 3).unwrap();
    assert!(
        saved().contains(&rows(&["a", "b", "c"], &[])),
        "{}",
        saved()
    );
    assert!(app.undo() && app.undo() && app.undo());
    assert_eq!(app.table(0).unwrap().header_rows, 1);
    assert!(saved().contains(&rows(&["a"], &["b", "c"])), "{}", saved());

    let refused = app.set_header_rows(0, 4).unwrap_err().to_string();
    assert!(refused.contains("only 3 rows"), "{refused}");
    let refused = app.set_header_rows(3, 1).unwrap_err().to_string();
    assert!(refused.contains("not in a table"), "{refused}");
}

/// A deleted table takes its heading rows with it: a new one does not find them under its name.
#[test]
fn a_new_table_has_no_heading_rows() {
    let app = App::new();
    app.insert_table(0, 2, 1, None).unwrap();
    app.set_header_rows(0, 1).unwrap();
    app.delete(0..2).unwrap();
    app.insert_table(0, 2, 1, None).unwrap();
    assert_eq!(app.table(0).unwrap().header_rows, 0);
}

#[test]
fn a_heading_row_is_projected_and_read_back() {
    let source = "grind text\ntable \"T\" {\n    row header=#true { cell { p \"a\" } }\n    row { cell { p \"b\" } }\n}\n";
    let doc = grind_text::projection::read(source).unwrap();
    assert_eq!(
        doc.table_looks["T"].header_rows,
        std::collections::BTreeSet::from([0])
    );
    let written = String::from_utf8(grind_text::projection::save(&doc)).unwrap();
    assert_eq!(written.matches("row header=#true").count(), 1, "{written}");
    let again = grind_text::projection::read(&written).unwrap();
    assert_eq!(again.table_looks, doc.table_looks);
    let error = grind_text::projection::read(&source.replace("#true", "1")).unwrap_err();
    assert!(error.to_string().contains("#true or #false"), "{error}");
}

/// Three columns of a file: the second's style says more than a width, the third has none.
const COLUMNS: &str = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text"><office:automatic-styles><style:style style:name="T" style:family="table"><style:table-properties table:align="left" style:width="12cm"/></style:style><style:style style:name="A" style:family="table-column"><style:table-column-properties style:column-width="4cm"/></style:style><style:style style:name="B" style:family="table-column"><style:table-column-properties fo:break-before="auto" style:column-width="4cm" style:use-optimal-column-width="true"/></style:style></office:automatic-styles><office:body><office:text><table:table table:name="T" table:style-name="T"><table:table-columns><table:table-column table:style-name="A" xml:id="first"/><table:table-column table:style-name="B" table:number-columns-repeated="2"/></table:table-columns><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row></table:table><text:p>after</text:p></office:text></office:body></office:document>"#;

fn widths(app: &App) -> Vec<f64> {
    let widths = app.column_widths(0).expect("a table");
    widths.iter().map(|w| (w * 10.0).round() / 10.0).collect()
}

#[test]
fn a_column_given_a_width_takes_it_from_its_neighbour() {
    let app = App::new();
    app.open_bytes("t.fodt", COLUMNS.as_bytes()).unwrap();
    assert_eq!(widths(&app), [40.0, 40.0, 40.0]);
    app.set_column_width(1, 0, 25.0).unwrap();
    assert_eq!(widths(&app), [25.0, 55.0, 40.0]);
    app.set_column_width(2, 2, 60.0).unwrap();
    assert_eq!(widths(&app), [25.0, 35.0, 60.0]);

    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    for spelled in [
        r#"<table:table-columns><table:table-column table:style-name="TC1" xml:id="first"/><table:table-column table:style-name="TC2"/><table:table-column table:style-name="TC3"/></table:table-columns>"#,
        r#"style:column-width="2.500cm" style:rel-column-width="13653*""#,
        r#"<style:table-column-properties fo:break-before="auto" style:column-width="3.500cm" style:rel-column-width="19115*"/>"#,
        r#"<style:style style:name="A" style:family="table-column">"#,
    ] {
        assert!(saved.contains(spelled), "{spelled} in {saved}");
    }
    let back = App::new();
    back.open_bytes("t.fodt", saved.as_bytes()).unwrap();
    assert_eq!(widths(&back), [25.0, 35.0, 60.0]);

    assert!(app.undo() && app.undo());
    assert_eq!(widths(&app), [40.0, 40.0, 40.0]);
    assert!(app.redo());
    assert_eq!(widths(&app), [25.0, 55.0, 40.0]);
    app.equal_columns(0).unwrap();
    assert_eq!(widths(&app), [40.0, 40.0, 40.0]);
}

#[test]
fn a_width_no_column_can_have_is_refused() {
    let app = App::new();
    app.open_bytes("t.fodt", COLUMNS.as_bytes()).unwrap();
    let refused = |column, width| {
        let error = app.set_column_width(0, column, width).unwrap_err();
        error.to_string()
    };
    assert!(
        refused(0, 76.0).contains("0.5 to 7.5 cm"),
        "{}",
        refused(0, 76.0)
    );
    assert!(refused(0, 4.0).contains("0.5 to 7.5 cm"));
    assert!(refused(0, f64::NAN).contains("0.5 to 7.5 cm"));
    assert!(refused(3, 40.0).contains("only 3 columns"));
    let outside = app.set_column_width(3, 0, 40.0).unwrap_err().to_string();
    assert!(outside.contains("not in a table"), "{outside}");
    app.set_column_width(0, 0, 75.0).unwrap();
    assert_eq!(widths(&app), [75.0, 5.0, 40.0]);
    // As good as the narrowest, once rounded as it is shown.
    app.set_column_width(0, 0, 4.96).unwrap();
    assert_eq!(widths(&app), [5.0, 75.0, 40.0]);

    let app = App::new();
    app.insert_table(0, 1, 1, None).unwrap();
    let only = app.set_column_width(0, 0, 40.0).unwrap_err().to_string();
    assert!(only.contains("only column"), "{only}");
}

/// A table made here states no widths until it is given some.
#[test]
fn a_new_tables_columns_are_equal_until_one_is_set() {
    let app = App::new();
    app.insert_table(0, 1, 2, Some("Prices".to_owned()))
        .unwrap();
    app.equal_columns(0).unwrap();
    let plain = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(!plain.contains("table-column-properties"), "{plain}");
    assert_eq!(widths(&app), [85.0, 85.0]);
    app.set_column_width(0, 0, 34.0).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        saved.contains(r#"style:rel-column-width="13107*""#),
        "{saved}"
    );
    let back = App::new();
    back.open_bytes("t.fodt", saved.as_bytes()).unwrap();
    assert_eq!(widths(&back), [34.0, 136.0]);
}

#[test]
fn column_widths_are_projected_in_percent_and_read_back() {
    let source = "grind text\ntable \"T\" columns=\"30 70\" {\n    row { cell { p \"a\" }; cell { p \"b\" } }\n}\n";
    let doc = grind_text::projection::read(source).unwrap();
    assert_eq!(doc.table_looks["T"].columns, [30.0, 70.0]);
    let written = String::from_utf8(grind_text::projection::save(&doc)).unwrap();
    assert!(
        written.contains("table \"T\" columns=\"30 70\""),
        "{written}"
    );
    for wrong in ["\"30 x\"", "\"30 -70\"", "\"0 70\"", "\"\"", "30"] {
        let error = grind_text::projection::read(&source.replace("\"30 70\"", wrong)).unwrap_err();
        assert!(error.to_string().contains("share of the width"), "{error}");
    }
}

/// A table of one-letter cells, `|` between rows, and what a cell holds and spans written
/// `text@row,column` with `+columnsxrows` where it is merged.
fn lettered(rows: &str) -> App {
    let app = App::new();
    let cells: Vec<Vec<String>> = rows
        .split('|')
        .map(|row| {
            row.chars()
                .map(|c| c.to_string().trim().to_owned())
                .collect()
        })
        .collect();
    app.insert_table_with(0, &cells, Some("T".to_owned()))
        .unwrap();
    app
}

fn spans(app: &App) -> Vec<String> {
    let viewport = app.get_viewport(0..app.block_count());
    let cells = viewport.iter().filter_map(|block| {
        let cell = block.cell.as_ref()?;
        let span = match (cell.columns_spanned, cell.rows_spanned) {
            (1, 1) => String::new(),
            (columns, rows) => format!("+{columns}x{rows}"),
        };
        Some(format!("{}@{},{}{span}", block.text, cell.row, cell.column))
    });
    cells.collect()
}

#[test]
fn cells_merge_into_the_first_and_split_back() {
    let app = lettered("abc|def|ghi");
    // b to f: the rectangle between them, read row by row.
    assert_eq!(app.merge_cells(1, 5).unwrap(), 1);
    let merged = [
        "a@0,0",
        "b@0,1+2x2",
        "c@0,1+2x2",
        "e@0,1+2x2",
        "f@0,1+2x2",
        "d@1,0",
        "g@2,0",
        "h@2,1",
        "i@2,2",
    ];
    assert_eq!(spans(&app), merged);
    assert_eq!(app.undo_name(), Some("Merge Cells"));
    assert!(app.undo());
    assert_eq!(spans(&app)[3], "d@1,0");
    assert_eq!(app.redo_name(), Some("Merge Cells"));
    assert!(app.redo());

    // d to e cuts the merged cell, which is taken whole: rows 0 and 1.
    app.merge_cells(5, 2).unwrap();
    let all: Vec<String> = "abcefd".chars().map(|c| format!("{c}@0,0+3x2")).collect();
    assert_eq!(spans(&app)[..6], all);
    app.unmerge_cells(3).unwrap();
    assert_eq!(app.undo_name(), Some("Unmerge Cells"));
    let split = spans(&app);
    assert_eq!(
        split[..6],
        "abcefd"
            .chars()
            .map(|c| format!("{c}@0,0"))
            .collect::<Vec<_>>()
    );
    assert_eq!(split[6..11], ["@0,1", "@0,2", "@1,0", "@1,1", "@1,2"]);
    assert!(app.undo());
    assert_eq!(spans(&app)[..6], all);
}

/// A merged cell between the two that are merged is taken whole; those that only touch the
/// rectangle stay as they are, on every side of it.
#[test]
fn a_merge_takes_what_it_would_cut_and_nothing_beside_it() {
    let app = lettered("abc|def|ghi");
    app.merge_cells(1, 4).unwrap();
    // a to c, with b reaching down between them.
    app.merge_cells(0, 3).unwrap();
    assert!(
        spans(&app)[..6]
            .iter()
            .all(|cell| cell.ends_with("@0,0+3x2"))
    );
    assert_eq!(spans(&app)[6..], ["g@2,0", "h@2,1", "i@2,2"]);

    // The first cell need not be the leftmost.
    let app = lettered("abc|def");
    app.merge_cells(2, 3).unwrap();
    assert!(spans(&app).iter().all(|cell| cell.ends_with("@0,0+3x2")));

    let app = lettered("aaab|cddb|ceee");
    for letter in ['a', 'b', 'c', 'e', 'd'] {
        let texts = spans(&app);
        let of = |cell: &String| cell.starts_with(letter);
        let from = texts.iter().position(of).unwrap();
        let to = texts.iter().rposition(of).unwrap();
        app.merge_cells(from, to).unwrap();
    }
    let mut cells = spans(&app);
    cells.dedup();
    assert_eq!(
        cells,
        [
            "a@0,0+3x1",
            "b@0,3+1x2",
            "c@1,0+1x2",
            "d@1,1+2x1",
            "e@2,1+3x1"
        ]
    );
}

/// A table with something before it: the blocks an edit names are the document's.
#[test]
fn a_table_further_down_merges_and_splits_where_it_is() {
    let app = lettered("ab|cd");
    for text in ["two", "one"] {
        app.insert(0, BlockKind::Paragraph, text).unwrap();
    }
    let whole = spans(&app);
    assert_eq!(app.merge_cells(3, 5).unwrap(), 3);
    assert_eq!(spans(&app), ["a@0,0", "b@0,1+1x2", "d@0,1+1x2", "c@1,0"]);
    app.unmerge_cells(4).unwrap();
    assert_eq!(spans(&app), ["a@0,0", "b@0,1", "d@0,1", "c@1,0", "@1,1"]);
    assert!(app.undo() && app.undo());
    assert_eq!(spans(&app), whole);
}

/// Empty cells leave nothing behind, and a cell of nothing but those is one empty paragraph.
#[test]
fn a_merged_cell_leaves_out_the_empty_ones() {
    let app = lettered(" b|  ");
    app.merge_cells(0, 1).unwrap();
    assert_eq!(spans(&app), ["b@0,0+2x1", "@1,0", "@1,1"]);
    app.merge_cells(1, 2).unwrap();
    assert_eq!(spans(&app), ["b@0,0+2x1", "@1,0+2x1"]);
    app.merge_cells(1, 0).unwrap();
    assert_eq!(spans(&app), ["b@0,0+2x2"]);
    for _ in 0..3 {
        assert!(app.undo());
    }
    assert_eq!(spans(&app), ["@0,0", "b@0,1", "@1,0", "@1,1"]);
}

#[test]
fn cells_that_cannot_be_merged_or_split_say_why() {
    let app = lettered("ab|cd");
    app.insert(4, BlockKind::Paragraph, "after").unwrap();
    app.set_header_rows(0, 1).unwrap();
    let refused = |result: grind_text::Result<()>, why: &str| {
        let error = result.unwrap_err().to_string();
        assert!(error.contains(why), "{error}");
    };
    let merge = |from, to| app.merge_cells(from, to).map(|_| ());
    refused(merge(0, 4), "one table");
    refused(merge(4, 4), "one table");
    refused(merge(0, 90), "one table");
    refused(merge(2, 2), "select the cells");
    refused(merge(0, 2), "heading row");
    refused(app.unmerge_cells(0), "not merged");
    refused(app.unmerge_cells(4), "not in a table");
    merge(0, 1).unwrap();
    refused(merge(0, 0), "select the cells");
}

/// A file's own cells keep their styles whichever way they go, and the covered ones are written
/// as covered.
#[test]
fn a_merged_cell_keeps_every_cells_attributes_in_the_file() {
    let cell = |name: &str| {
        format!(
            r#"<table:table-cell table:style-name="{name}"><text:p>{name}</text:p></table:table-cell>"#
        )
    };
    let file = fodt(&format!(
        r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row>{}{}</table:table-row></table:table><text:p>after</text:p>"#,
        cell("A"),
        cell("B")
    ));
    let app = App::new();
    app.open_bytes("t.fodt", &file).unwrap();
    app.merge_cells(0, 1).unwrap();
    let merged = app.save_bytes(Form::Flat).unwrap();
    let saved = String::from_utf8(merged.clone()).unwrap();
    for spelled in [
        r#"<table:table-cell table:style-name="A" table:number-columns-spanned="2">"#,
        r#"<table:covered-table-cell table:style-name="B"/>"#,
    ] {
        assert!(saved.contains(spelled), "{spelled} in {saved}");
    }
    let app = App::new();
    app.open_bytes("t.fodt", &merged).unwrap();
    assert_eq!(spans(&app), ["A@0,0+2x1", "B@0,0+2x1"]);
    app.unmerge_cells(1).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        saved.contains(r#"<table:table-cell table:style-name="B"/>"#),
        "{saved}"
    );
    assert!(
        !saved.contains("spanned") && !saved.contains("covered"),
        "{saved}"
    );
}

/// A merged cell alone in its rows: the split writes the span away though no block came or went.
#[test]
fn a_split_reaches_the_file_when_the_spliced_blocks_do_not_say_it() {
    let file = fodt(
        r#"<table:table table:name="T"><table:table-column/><table:table-row><table:table-cell table:number-rows-spanned="2"><text:p>a</text:p></table:table-cell></table:table-row><table:table-row><table:covered-table-cell/></table:table-row></table:table><text:p>after</text:p>"#,
    );
    let app = App::new();
    app.open_bytes("t.fodt", &file).unwrap();
    app.unmerge_cells(0).unwrap();
    let back = App::new();
    back.open_bytes("t.fodt", &app.save_bytes(Form::Flat).unwrap())
        .unwrap();
    assert_eq!(spans(&back), ["a@0,0", "@1,0"]);
}

#[test]
fn rows_go_in_beside_the_selected_cells() {
    let app = lettered("ab|cd");
    assert_eq!(app.insert_table_lines(Axis::Rows, 2, 2, true).unwrap(), 4);
    let below = ["a@0,0", "b@0,1", "c@1,0", "d@1,1", "@2,0", "@2,1"];
    assert_eq!(spans(&app), below);
    assert_eq!(app.undo_name(), Some("Insert Row"));
    // As many as the selection covers, the caret under the column it was in.
    assert_eq!(app.insert_table_lines(Axis::Rows, 1, 3, false).unwrap(), 1);
    assert_eq!(spans(&app)[..5], ["@0,0", "@0,1", "@1,0", "@1,1", "a@2,0"]);
    assert!(app.undo() && app.undo());
    assert_eq!(spans(&app), below[..4]);
    assert_eq!(app.redo_name(), Some("Insert Row"));
    assert!(app.redo());
    assert_eq!(spans(&app), below);
}

#[test]
fn columns_go_in_beside_the_selected_cells() {
    let app = lettered("ab|cd");
    let first = app.insert_table_lines(Axis::Columns, 2, 2, true).unwrap();
    let after = ["a@0,0", "@0,1", "b@0,2", "c@1,0", "@1,1", "d@1,2"];
    assert_eq!((spans(&app), first), (after.map(str::to_owned).to_vec(), 4));
    assert_eq!(app.undo_name(), Some("Insert Column"));
    app.insert_table_lines(Axis::Columns, 3, 3, false).unwrap();
    assert_eq!(spans(&app)[4..6], ["@1,0", "c@1,1"]);
}

/// What an empty cell is given: the style of the paragraph it is modelled on, never a heading's.
#[test]
fn a_new_cell_has_the_paragraph_style_of_the_one_it_is_like() {
    let styles = |app: &App| -> Vec<Option<String>> {
        let blocks = app.get_viewport(0..app.block_count());
        let cells = blocks.iter().filter(|block| block.cell.is_some());
        cells.map(|block| block.style.clone()).collect()
    };
    let named = |name: &str| Some(name.to_owned());
    let app = lettered("a|b");
    app.set_style(0..1, named("Head")).unwrap();
    app.set_style(1..2, named("Body")).unwrap();
    app.set_header_rows(0, 1).unwrap();
    // Under the only heading row comes a row like the body's; under a body row, one like it.
    app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
    assert_eq!(styles(&app), [named("Head"), named("Body"), named("Body")]);
    // Between two heading rows, one like the heading it is under.
    app.set_header_rows(0, 2).unwrap();
    app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
    assert_eq!(styles(&app)[1], named("Head"));

    // Nothing is below the last row to be like.
    let app = lettered("a");
    app.set_style(0..1, named("Head")).unwrap();
    app.set_header_rows(0, 1).unwrap();
    app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
    assert_eq!(styles(&app), [named("Head"), named("Head")]);

    let app = lettered("a");
    app.set_kind(0, BlockKind::Heading { level: 1 }).unwrap();
    app.set_style(0..1, named("Title")).unwrap();
    app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
    assert_eq!(styles(&app), [named("Title"), None]);
}

/// A row that says fewer cells than the table is wide: a new one like it has them all.
#[test]
fn a_row_of_missing_cells_is_a_model_too() {
    let file = fodt(
        r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="3"/><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>b</text:p></table:table-cell><table:table-cell><text:p>c</text:p></table:table-cell><table:table-cell><text:p>d</text:p></table:table-cell></table:table-row></table:table><text:p>after</text:p>"#,
    );
    let app = App::new();
    app.open_bytes("t.fodt", &file).unwrap();
    app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
    assert_eq!(spans(&app)[1..4], ["@1,0", "@1,1", "@1,2"]);
}

/// A merged cell a new row or column goes through grows; one beside it does not.
#[test]
fn a_merged_cell_grows_with_what_goes_through_it() {
    let app = lettered("abc|def|ghi");
    app.merge_cells(0, 4).unwrap();
    assert_eq!(
        spans(&app)[..5],
        ["a@0,0+2x2", "b@0,0+2x2", "d@0,0+2x2", "e@0,0+2x2", "c@0,2"]
    );
    let first = app.insert_table_lines(Axis::Rows, 4, 4, true).unwrap();
    assert_eq!(
        spans(&app)[..7],
        [
            "a@0,0+2x3",
            "b@0,0+2x3",
            "d@0,0+2x3",
            "e@0,0+2x3",
            "c@0,2",
            "@1,2",
            "f@2,2"
        ]
    );
    assert_eq!(first, 5);
    // Below the merged cell is below its last row, and as many as it has.
    app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
    assert_eq!(spans(&app)[7..10], ["@3,0+2x1", "@3,2", "@4,0+2x1"]);
}

#[test]
fn rows_and_columns_go_out_with_what_they_hold() {
    let app = lettered("abc|def|ghi");
    assert_eq!(app.delete_table_lines(Axis::Rows, 4, 4).unwrap(), 4);
    let without = ["a@0,0", "b@0,1", "c@0,2", "g@1,0", "h@1,1", "i@1,2"];
    assert_eq!(spans(&app), without);
    assert_eq!(app.undo_name(), Some("Delete Row"));
    assert_eq!(app.delete_table_lines(Axis::Columns, 1, 2).unwrap(), 0);
    assert_eq!(spans(&app), ["a@0,0", "g@1,0"]);
    assert_eq!(app.undo_name(), Some("Delete Column"));
    assert!(app.undo());
    assert_eq!(spans(&app), without);
    assert!(app.undo());
    assert_eq!(spans(&app).len(), 9);
}

/// A merged cell that goes on past the deleted row keeps what it says, wherever it began.
#[test]
fn a_merged_cell_shrinks_and_keeps_its_text() {
    let app = lettered("abc|def|ghi");
    app.merge_cells(1, 5).unwrap();
    app.delete_table_lines(Axis::Rows, 0, 0).unwrap();
    assert_eq!(
        spans(&app)[..5],
        ["d@0,0", "b@0,1+2x1", "c@0,1+2x1", "e@0,1+2x1", "f@0,1+2x1"]
    );
    // g's column.
    app.delete_table_lines(Axis::Columns, 5, 5).unwrap();
    assert_eq!(spans(&app)[3..], ["f@0,0+2x1", "h@1,0", "i@1,1"]);
    app.delete_table_lines(Axis::Columns, 4, 4).unwrap();
    assert_eq!(spans(&app), ["b@0,0", "c@0,0", "e@0,0", "f@0,0", "i@1,0"]);
}

#[test]
fn the_last_row_takes_the_table_with_it() {
    let app = lettered("ab");
    app.insert(2, BlockKind::Paragraph, "after").unwrap();
    assert_eq!(app.delete_table_lines(Axis::Rows, 0, 0).unwrap(), 0);
    assert_eq!(
        (app.block_count(), app.undo_name()),
        (2, Some("Delete Row"))
    );
    let app = lettered("ab");
    app.delete(2..app.block_count()).unwrap();
    app.delete_table_lines(Axis::Columns, 0, 1).unwrap();
    assert_eq!(
        app.block_count(),
        1,
        "a document is never without a paragraph"
    );
    assert!(app.table(0).is_none());
    assert!(app.undo());
    assert_eq!(spans(&app), ["a@0,0", "b@0,1"]);
}

/// The caret goes to what took the place of the deleted lines, or to the last ones left, in the
/// row or column it was in, and to the paragraph before a table that went at the end.
#[test]
fn a_deletion_says_where_the_caret_goes() {
    let table = || {
        let app = lettered("abc|def|ghi");
        app.delete(9..app.block_count()).unwrap();
        app.insert(0, BlockKind::Paragraph, "before").unwrap();
        app
    };
    let app = table();
    // e: the last row left, in h's column.
    assert_eq!(app.delete_table_lines(Axis::Rows, 8, 8).unwrap(), 5);
    let app = table();
    assert_eq!(app.delete_table_lines(Axis::Columns, 6, 6).unwrap(), 4);
    let app = table();
    assert_eq!(app.delete_table_lines(Axis::Rows, 5, 5).unwrap(), 5);
    assert_eq!(app.delete_table_lines(Axis::Rows, 1, 4).unwrap(), 0);
    assert_eq!(app.block_count(), 1);
}

/// A row above a heading row is one, and one below the last is not; a deleted one is none.
#[test]
fn heading_rows_go_on_heading() {
    let app = lettered("ab|cd|ef");
    let heads = |app: &App| app.table(0).unwrap().header_rows;
    app.set_header_rows(0, 1).unwrap();
    app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
    assert_eq!(heads(&app), 1);
    app.insert_table_lines(Axis::Rows, 0, 0, false).unwrap();
    assert_eq!(heads(&app), 2);
    app.delete_table_lines(Axis::Rows, 0, 2).unwrap();
    assert_eq!(heads(&app), 0);
}

#[test]
fn a_table_keeps_its_width_as_columns_come_and_go() {
    let app = lettered("abc");
    let total: f64 = widths(&app).iter().sum();
    app.insert_table_lines(Axis::Columns, 0, 0, true).unwrap();
    assert!(
        widths(&app)
            .iter()
            .all(|width| (width - total / 4.0).abs() < 0.1)
    );
    app.delete_table_lines(Axis::Columns, 1, 1).unwrap();
    app.set_column_width(0, 0, 20.0).unwrap();
    let was = widths(&app);
    // The room of a deleted column goes to those beside it.
    app.delete_table_lines(Axis::Columns, 1, 1).unwrap();
    let now = widths(&app);
    assert!(
        (now[0] - was[0] - was[1] / 2.0).abs() < 0.1,
        "{was:?} {now:?}"
    );
    assert!((now.iter().sum::<f64>() - total).abs() < 0.2);
    // A new one is as wide as its neighbour, and all give way alike.
    app.insert_table_lines(Axis::Columns, 0, 0, true).unwrap();
    let wider = widths(&app);
    assert!(
        (wider[0] - wider[1]).abs() < 0.1 && (wider[0] / wider[2] - now[0] / now[1]).abs() < 0.01
    );
    // The last column has one beside it, which takes all its room.
    app.delete_table_lines(Axis::Columns, 2, 2).unwrap();
    let last = widths(&app);
    assert!(
        (last[1] - wider[1] - wider[2]).abs() < 0.1,
        "{wider:?} {last:?}"
    );
}

#[test]
fn rows_that_cannot_go_in_or_out_say_why() {
    let app = lettered("ab|cd");
    app.insert(4, BlockKind::Paragraph, "after").unwrap();
    let error = |result: grind_text::Result<usize>| result.unwrap_err().to_string();
    let insert = |from, to| app.insert_table_lines(Axis::Rows, from, to, true);
    assert!(error(insert(4, 4)).contains("p5 is not in a table"));
    assert!(error(insert(0, 4)).contains("one table"));
    let sums = fodt(
        r#"<table:table table:name="T"><table:table-column/><table:table-row><table:table-cell table:formula="ooow:1+1"><text:p>2</text:p></table:table-cell></table:table-row></table:table>"#,
    );
    app.open_bytes("t.fodt", &sums).unwrap();
    assert!(error(insert(0, 0)).contains("calculates"));
}

/// The file's own rows, columns and cells stay as they were, a new one takes over how its
/// neighbour looks and nothing else, and a deleted one goes with all it was.
#[test]
fn a_files_own_table_keeps_its_attributes_around_new_and_deleted_lines() {
    let row = |name: &str, cells: &[&str]| {
        let cell = |c: &&str| {
            format!(
                r#"<table:table-cell table:style-name="{c}" office:value-type="float" office:value="7" table:protected="true"><text:p>{c} <text:reference-mark text:name="{c}"/></text:p></table:table-cell>"#
            )
        };
        let cells = cells.iter().map(cell).collect::<Vec<_>>().concat();
        format!(r#"<table:table-row table:style-name="{name}">{cells}</table:table-row>"#)
    };
    let file = fodt(&format!(
        r#"<table:table table:name="T"><table:table-column table:style-name="left" table:default-cell-style-name="d"/><table:table-column table:style-name="right"/>{}{}</table:table><text:p>after</text:p>"#,
        row("R1", &["a", "b"]),
        row("R2", &["c", "d"])
    ));
    let saved = |edit: &dyn Fn(&App)| {
        let app = App::new();
        app.open_bytes("t.fodt", &file).unwrap();
        edit(&app);
        String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
    };
    let count = |text: &str, what: &str| text.matches(what).count();

    let more = saved(&|app| {
        app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
        app.insert_table_lines(Axis::Columns, 0, 0, true).unwrap();
    });
    assert_eq!(
        count(&more, r#"<table:table-row table:style-name="R1">"#),
        2,
        "{more}"
    );
    assert_eq!(count(&more, "table:protected"), 4);
    assert_eq!(count(&more, "reference-mark"), 4);
    assert_eq!(
        count(&more, r#"<table:table-cell table:style-name="a"/>"#),
        3
    );
    assert_eq!(
        count(&more, r#"<table:table-cell table:style-name="c"/>"#),
        1
    );
    assert_eq!(
        count(
            &more,
            r#"<table:table-column table:style-name="left" table:default-cell-style-name="d"/>"#
        ),
        2
    );
    let fewer = saved(&|app| {
        app.delete_table_lines(Axis::Rows, 0, 0).unwrap();
        app.delete_table_lines(Axis::Columns, 1, 1).unwrap();
    });
    assert_eq!(count(&fewer, "<table:table-cell"), 1, "{fewer}");
    assert_eq!(count(&fewer, "<table:table-column "), 1);
    assert!(fewer.contains(r#"<text:reference-mark text:name="c"/>"#));
    let bare = |text: &str| text.split_whitespace().collect::<String>();
    let undone = saved(&|app| {
        app.insert_table_lines(Axis::Rows, 0, 0, true).unwrap();
        app.undo();
    });
    assert_eq!(
        bare(&undone),
        bare(&String::from_utf8(file.clone()).unwrap())
    );
}

/// Whichever row of a table with a heading row goes, or its last column beside a declared one no
/// cell is in, it takes along what only it said, and the table saves.
#[test]
fn a_line_goes_from_a_table_with_headings_and_an_unused_column() {
    let row = |name: &str| {
        let cell = |at: &str| {
            format!(
                r#"<table:table-cell xmlns:v="urn:v" v:{name}{at}="1"><text:p>x</text:p></table:table-cell>"#
            )
        };
        format!(
            "<table:table-row>{}{}</table:table-row>",
            cell("a"),
            cell("b")
        )
    };
    let file = fodt(&format!(
        r#"<table:table table:name="T"><table:table-column table:style-name="A"/><table:table-column table:style-name="B"/><table:table-column table:style-name="C"/><table:table-header-rows>{}</table:table-header-rows>{}{}</table:table>"#,
        row("h"),
        row("i"),
        row("j")
    ));
    let left = |axis, at| {
        let app = App::new();
        app.open_bytes("t.fodt", &file).unwrap();
        app.delete_table_lines(axis, at, at).unwrap();
        let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
        let said = |what: &&&str| saved.contains(**what);
        let columns = ["\"A\"", "\"B\"", "\"C\""];
        let cells = ["v:ha", "v:hb", "v:ia", "v:ib", "v:ja", "v:jb"];
        columns
            .iter()
            .chain(&cells)
            .filter(said)
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let all = "\"A\" \"B\" \"C\"";
    assert_eq!(left(Axis::Rows, 0), format!("{all} v:ia v:ib v:ja v:jb"));
    assert_eq!(left(Axis::Rows, 2), format!("{all} v:ha v:hb v:ja v:jb"));
    assert_eq!(left(Axis::Rows, 4), format!("{all} v:ha v:hb v:ia v:ib"));
    assert_eq!(left(Axis::Columns, 1), "\"A\" \"C\" v:ha v:ia v:ja");
}

/// A column a file closes with a tag of its own is one element, its end gone with it.
#[test]
fn columns_with_an_end_tag_come_and_go_whole() {
    let column = |name: &str| {
        format!(r#"<table:table-column table:style-name="{name}"></table:table-column>"#)
    };
    let cell = "<table:table-cell><text:p>x</text:p></table:table-cell>";
    let file = fodt(&format!(
        r#"<table:table table:name="T">{} <table:table-header-columns>{}</table:table-header-columns>{}<table:table-row>{cell}{cell}{cell}</table:table-row></table:table>"#,
        column("A"),
        column("B"),
        column("C")
    ));
    let app = App::new();
    app.open_bytes("t.fodt", &file).unwrap();
    app.delete_table_lines(Axis::Columns, 0, 0).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let from = saved.find("<table:table-header-columns>").unwrap();
    let columns = &saved[from..saved.find("<table:table-row").unwrap()];
    assert_eq!(
        columns.trim_end(),
        r#"<table:table-header-columns><table:table-column table:style-name="B"/></table:table-header-columns><table:table-column table:style-name="C"/>"#
    );
    assert_eq!(saved.matches("table-column>").count(), 0, "{saved}");
}

/// Rows a file writes once and repeats are rows of their own once one of them goes.
#[test]
fn repeated_rows_and_columns_are_told_apart() {
    let file = fodt(
        r#"<table:table table:name="T"><table:table-column table:style-name="w" table:number-columns-repeated="3"/><table:table-row table:style-name="r" table:number-rows-repeated="3"><table:table-cell table:style-name="x" table:number-columns-repeated="3"><text:p>x</text:p></table:table-cell></table:table-row></table:table><text:p>after</text:p>"#,
    );
    let app = App::new();
    app.open_bytes("t.fodt", &file).unwrap();
    app.delete_table_lines(Axis::Rows, 3, 3).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    // The columns did not change, and stay as they were written.
    let columns = r#"<table:table-column table:style-name="w" table:number-columns-repeated="3"/>"#;
    assert!(saved.contains(columns), "{saved}");
    app.delete_table_lines(Axis::Columns, 0, 0).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let count = |what: &str| saved.matches(what).count();
    assert_eq!(
        count(r#"<table:table-row table:style-name="r">"#),
        2,
        "{saved}"
    );
    assert_eq!(count(r#"<table:table-cell table:style-name="x">"#), 4);
    assert_eq!(count(r#"<table:table-column table:style-name="w"/>"#), 2);
}

/// A table that comes as Markdown is a new one, whatever a deleted one was called.
#[test]
fn a_markdown_table_does_not_take_over_a_deleted_ones_name() {
    let app = App::new();
    app.open_bytes("t.fodt", COLUMNS.replace("\"T\"", "\"Table1\"").as_bytes())
        .unwrap();
    app.delete(0..3).unwrap();
    let markdown = "| a | b |\n|---|---|\n| 1 | 2 |\n";
    app.import_markdown(0, markdown, &grind_text::commonmark::nowhere)
        .unwrap();
    assert_eq!(spans(&app)[0], "a@0,0");
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(saved.contains(r#"table:name="Table2""#), "{saved}");
}

/// Every copy of a row and a cell the file states once can be written in alone.
#[test]
fn one_of_repeated_cells_is_edited_alone() {
    let file = fodt(
        r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row table:number-rows-repeated="2"><table:table-cell table:number-columns-repeated="2"><text:p>x</text:p></table:table-cell></table:table-row></table:table><text:p>after</text:p>"#,
    );
    for at in 0..4 {
        let app = App::new();
        app.open_bytes("t.fodt", &file).unwrap();
        app.set_text(at, "new").unwrap();
        let saved = app.save_bytes(Form::Flat).unwrap();
        let back = App::new();
        back.open_bytes("t.fodt", &saved).unwrap();
        assert_eq!(spans(&back), spans(&app), "p{}", at + 1);
        assert!(spans(&back)[at].starts_with("new@"));
    }
}
