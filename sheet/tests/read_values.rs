// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reader semantics: are the values in the right cells, and does malformed input degrade
//! the way doc/ods-format.md §9 says it should?
//!
//! Loop A (`corpus_read.rs`) only proves documents load. This proves they load *correctly*,
//! which is the other half of the phase 2 exit criterion.

use std::assert_matches;
use std::path::PathBuf;

use grind_sheet::model::NumberKind;
use grind_sheet::{CellValue, Pos, read_bytes};

/// Wrap a `table:table` body in the smallest valid flat document.
fn doc(body: &str) -> grind_sheet::Document {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document
  xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0"
  office:mimetype="application/vnd.oasis.opendocument.spreadsheet"
  office:version="1.4">
 <office:body><office:spreadsheet>{body}</office:spreadsheet></office:body>
</office:document>"#
    );
    read_bytes("test.fods", xml.as_bytes()).expect("fixture must parse")
}

fn cell(d: &grind_sheet::Document, row: u32, col: u32) -> CellValue {
    d.sheet(0).expect("one sheet").get(Pos::new(row, col))
}

fn num(n: f64) -> CellValue {
    CellValue::Number(n)
}

fn text(s: &str) -> CellValue {
    CellValue::Text(s.to_owned())
}

#[test]
fn a_float_cell_reads_its_value_not_its_display_text() {
    // The display text is deliberately a lie: `office:value` is the value.
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="float" office:value="1.5">
                 <text:p>1,50 €</text:p>
               </table:table-cell>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(1.5));
}

#[test]
fn sheet_names_come_from_the_file() {
    let d = doc(
        r#"<table:table table:name="Budget"><table:table-row><table:table-cell/></table:table-row></table:table>
           <table:table table:name="Notes"><table:table-row><table:table-cell/></table:table-row></table:table>"#,
    );
    assert_eq!(d.sheets.len(), 2);
    assert_eq!(d.sheets[0].name, "Budget");
    assert_eq!(d.sheets[1].name, "Notes");
}

/// The trap the plan singles out: `number-columns-repeated` is positioning, not an
/// optimisation. Ignore it and every cell after it lands in the wrong column.
#[test]
fn repeated_columns_move_later_cells_along() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="string"><text:p>a</text:p></table:table-cell>
               <table:table-cell table:number-columns-repeated="8"/>
               <table:table-cell office:value-type="string"><text:p>j</text:p></table:table-cell>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("a"));
    for col in 1..9 {
        assert_eq!(cell(&d, 0, col), CellValue::Empty, "col {col}");
    }
    assert_eq!(cell(&d, 0, 9), text("j"), "the repeat must skip 8 columns");
}

#[test]
fn a_repeated_cell_with_content_is_written_to_every_column() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell table:number-columns-repeated="3" office:value-type="float" office:value="7"/>
               <table:table-cell office:value-type="float" office:value="9"/>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(7.0));
    assert_eq!(cell(&d, 0, 1), num(7.0));
    assert_eq!(cell(&d, 0, 2), num(7.0));
    assert_eq!(cell(&d, 0, 3), num(9.0));
}

#[test]
fn repeated_rows_move_later_rows_along_and_replay_content() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row table:number-rows-repeated="2">
               <table:table-cell office:value-type="float" office:value="1"/>
             </table:table-row>
             <table:table-row table:number-rows-repeated="5">
               <table:table-cell/>
             </table:table-row>
             <table:table-row>
               <table:table-cell office:value-type="float" office:value="2"/>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(1.0), "repeated row replays its content");
    assert_eq!(cell(&d, 1, 0), num(1.0));
    for row in 2..7 {
        assert_eq!(cell(&d, row, 0), CellValue::Empty, "row {row}");
    }
    assert_eq!(cell(&d, 7, 0), num(2.0), "empty repeat still advances");
}

/// A trailing empty row repeated a million times is how sheets bound their extent (§3.3).
/// It must be near-free and must not inflate the used extent.
#[test]
fn a_huge_trailing_empty_repeat_is_cheap_and_changes_nothing() {
    let started = std::time::Instant::now();
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="float" office:value="1"/>
             </table:table-row>
             <table:table-row table:number-rows-repeated="1048575">
               <table:table-cell table:number-columns-repeated="16384"/>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(1.0));
    let sheet = d.sheet(0).unwrap();
    assert_eq!(
        (sheet.used_rows(), sheet.used_cols()),
        (1, 1),
        "empty repeats must not inflate the used extent"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "a trailing empty repeat must not be materialised cell by cell"
    );
}

/// §9: never trust a count enough to act on it. An absurd repeat is clamped, not obeyed.
#[test]
fn an_absurd_repeat_count_is_clamped_rather_than_allocated() {
    let started = std::time::Instant::now();
    let d = doc(r#"<table:table table:name="S">
             <table:table-row table:number-rows-repeated="4000000000">
               <table:table-cell table:number-columns-repeated="4000000000" office:value-type="float" office:value="1"/>
             </table:table-row>
           </table:table>"#);
    let sheet = d.sheet(0).unwrap();
    assert!(sheet.used_rows() <= 1_048_576);
    assert!(sheet.used_cols() <= 16_384);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(30),
        "clamping must bound the work, not merely the numbers"
    );
}

#[test]
fn value_types_map_to_the_right_rust_values() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="float" office:value="-2.25"/>
               <table:table-cell office:value-type="percentage" office:value="0.5"/>
               <table:table-cell office:value-type="currency" office:value="9.99" office:currency="EUR"/>
               <table:table-cell office:value-type="boolean" office:boolean-value="true"/>
               <table:table-cell office:value-type="boolean" office:boolean-value="false"/>
               <table:table-cell office:value-type="string" office:string-value="explicit"><text:p>display</text:p></table:table-cell>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(-2.25));
    assert_eq!(cell(&d, 0, 1), num(0.5), "percentage stores the fraction");
    assert_eq!(cell(&d, 0, 2), num(9.99));
    assert_eq!(cell(&d, 0, 3), CellValue::Bool(true));
    assert_eq!(cell(&d, 0, 4), CellValue::Bool(false));
    assert_eq!(
        cell(&d, 0, 5),
        text("explicit"),
        "an explicit string-value beats the display text"
    );
}

#[test]
fn display_text_is_the_value_when_no_explicit_one_is_given() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="string"><text:p>from text</text:p></table:table-cell>
               <table:table-cell><text:p>untyped but present</text:p></table:table-cell>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("from text"));
    assert_eq!(cell(&d, 0, 1), text("untyped but present"));
}

#[test]
fn several_paragraphs_become_several_lines() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="string">
                 <text:p>one</text:p><text:p>two</text:p>
               </table:table-cell>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("one\ntwo"));
}

#[test]
fn an_empty_paragraph_is_still_a_line() {
    // Counting paragraphs, not testing whether the accumulated text is empty: a blank
    // first or middle line contributes no characters, and testing emptiness silently eats
    // it. This is what a cell holding "a\n\nb" round-trips as, which is how it surfaced.
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="string">
                 <text:p/><text:p>after</text:p>
               </table:table-cell>
               <table:table-cell office:value-type="string">
                 <text:p>a</text:p><text:p/><text:p>b</text:p>
               </table:table-cell>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("\nafter"));
    assert_eq!(cell(&d, 0, 1), text("a\n\nb"));
}

#[test]
fn text_s_carries_a_count_of_spaces() {
    // ODF collapses runs of whitespace inside `text:p`, so LibreOffice writes "a    b" as
    // one literal space plus `<text:s text:c="3"/>`. Ignoring the count turns every
    // multi-space string into a single-space one — silently, and in real documents.
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="string">
                 <text:p>a <text:s text:c="3"/>b</text:p>
               </table:table-cell>
               <table:table-cell office:value-type="string">
                 <text:p><text:s/>x</text:p>
               </table:table-cell>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("a    b"));
    // An absent count means one, per the schema default.
    assert_eq!(cell(&d, 0, 1), text(" x"));
}

#[test]
fn what_we_write_is_what_we_read() {
    // The half of loop C that needs no LibreOffice, and so runs everywhere: our own writer
    // and reader must agree on every value the model can hold. Catches a writer that
    // mangles whitespace, newlines or XML metacharacters on a machine with no `soffice`.
    let mut d = grind_sheet::Document::default();
    let sheet = d.sheet_mut(0).unwrap();
    for (row, value) in [
        text("plain"),
        text("  leading and trailing  "),
        text("inner    spaces"),
        text("tab\there"),
        text("line\n\nbreaks\n"),
        text("<xml> & \"quotes\""),
        text(""),
        num(-0.5),
        num(1e300),
        CellValue::Bool(true),
    ]
    .into_iter()
    .enumerate()
    {
        sheet.set(Pos::new(row as u32, 0), value);
    }
    sheet.set_formula(Pos::new(0, 0), "of:=1+1".into());

    for form in [grind_sheet::Form::Flat, grind_sheet::Form::Package] {
        let bytes = grind_sheet::write_bytes(&d, form).unwrap();
        let back = read_bytes("round-trip", &bytes).unwrap();
        let (a, b) = (d.sheet(0).unwrap(), back.sheet(0).unwrap());
        assert_eq!(a.used_rows(), b.used_rows(), "{form:?}");
        for row in 0..a.used_rows() {
            let pos = Pos::new(row, 0);
            assert_eq!(a.get(pos), b.get(pos), "{form:?} row {row}");
            assert_eq!(a.formula(pos), b.formula(pos), "{form:?} row {row}");
        }
    }
}

#[test]
fn styled_runs_and_entities_inside_a_paragraph_survive() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="string">
                 <text:p>a <text:span>bold</text:span> word &amp; more</text:p>
               </table:table-cell>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("a bold word & more"));
}

/// §9: indentation between structural elements must never become cell content. This falls
/// out of the default no-op `text` callback rather than a whitespace-skipping pass.
#[test]
fn pretty_printing_whitespace_is_not_cell_content() {
    let d = doc("<table:table table:name=\"S\">\n\n   \
           <table:table-row>\n      \
             <table:table-cell/>\n      \
             <table:table-cell office:value-type=\"float\" office:value=\"1\"/>\n   \
           </table:table-row>\n\n\
         </table:table>");
    assert_eq!(cell(&d, 0, 0), CellValue::Empty);
    assert_eq!(cell(&d, 0, 1), num(1.0));
    assert_eq!(d.sheet(0).unwrap().used_cols(), 2);
}

/// §8.1: dispatch keys on the namespace URI. The prefix a document happens to use carries
/// no meaning, so this file — identical but for hostile prefixes and a default namespace —
/// must read the same.
#[test]
fn prefixes_are_irrelevant_only_the_namespace_uri_matters() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<zz:document
  xmlns:zz="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:q="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  zz:version="1.4">
 <zz:body><zz:spreadsheet>
  <table table:name="S" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0">
   <table-row>
    <table-cell zz:value-type="string"><q:p>hello</q:p></table-cell>
    <table-cell zz:value-type="float" zz:value="3"/>
   </table-row>
  </table>
 </zz:spreadsheet></zz:body>
</zz:document>"#;
    let d = read_bytes("odd-prefixes.fods", xml.as_bytes()).expect("must parse");
    assert_eq!(d.sheets.len(), 1);
    assert_eq!(d.sheets[0].name, "S");
    assert_eq!(cell(&d, 0, 0), text("hello"));
    assert_eq!(cell(&d, 0, 1), num(3.0));
}

/// §9: `calcext:value-type` is an accepted alias for `office:value-type`.
#[test]
fn the_calcext_value_type_alias_is_honoured() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell calcext:value-type="float" office:value="42"/>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(42.0));
}

/// §9: unknown elements, attributes and whole foreign namespaces are inert. Nothing here
/// detects junk — it simply has no handler.
#[test]
fn foreign_content_is_ignored_without_disturbing_the_document() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document
  xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:vendor="http://example.invalid/private/v9"
  office:version="1.4">
 <vendor:preamble><vendor:junk vendor:x="1">ignore me</vendor:junk></vendor:preamble>
 <office:body>
  <office:spreadsheet>
   <table:table table:name="S" vendor:secret="hide">
    <vendor:sidecar><table:table-row><table:table-cell office:value-type="float" office:value="666"/></table:table-row></vendor:sidecar>
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="1" vendor:flag="yes">
       <vendor:annotation>not text</vendor:annotation>
     </table:table-cell>
     <table:table-cell office:value-type="string"><text:p>real</text:p></table:table-cell>
    </table:table-row>
   </table:table>
  </office:spreadsheet>
 </office:body>
</office:document>"#;
    let d = read_bytes("foreign.fods", xml.as_bytes()).expect("must parse");
    assert_eq!(cell(&d, 0, 0), num(1.0));
    assert_eq!(
        cell(&d, 0, 1),
        text("real"),
        "text from an ignored subtree must not leak into the cell"
    );
    assert_eq!(
        d.sheet(0).unwrap().used_rows(),
        1,
        "rows inside an unrecognised wrapper must not be imported"
    );
}

/// §9: a malformed value degrades to a safe default, scoped to its own cell.
#[test]
fn malformed_values_degrade_without_losing_the_document() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="float" office:value="not-a-number"/>
               <table:table-cell office:value-type="float"/>
               <table:table-cell office:value-type="float" office:value="NaN"/>
               <table:table-cell office:value-type="rumpelstiltskin"><text:p>kept</text:p></table:table-cell>
               <table:table-cell office:value-type="float" office:value="5"/>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(0.0));
    assert_eq!(cell(&d, 0, 1), num(0.0));
    assert_eq!(cell(&d, 0, 2), num(0.0), "NaN is not finite; degrade to 0");
    assert_eq!(
        cell(&d, 0, 3),
        text("kept"),
        "an unknown value-type keeps what is visible"
    );
    assert_eq!(cell(&d, 0, 4), num(5.0), "later cells are unaffected");
}

#[test]
fn formula_text_is_kept_verbatim_beside_the_cached_value() {
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell table:formula="of:=SUM([.A2:.A10])" office:value-type="float" office:value="55"/>
               <table:table-cell table:formula="of:=COM.MICROSOFT.UNIQUE([.B1])" office:value-type="float" office:value="0"/>
             </table:table-row>
           </table:table>"#);
    let sheet = d.sheet(0).unwrap();
    assert_eq!(cell(&d, 0, 0), num(55.0), "the cached value is used as-is");
    assert_eq!(sheet.formula(Pos::new(0, 0)), Some("of:=SUM([.A2:.A10])"));
    assert_eq!(
        sheet.formula(Pos::new(0, 1)),
        Some("of:=COM.MICROSOFT.UNIQUE([.B1])"),
        "a vendor function we cannot evaluate is still preserved"
    );
}

#[test]
fn covered_cells_hold_their_grid_position() {
    // A 2-wide merge: the covered cell is written out, not omitted (§3.4).
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell table:number-columns-spanned="2" table:number-rows-spanned="1"
                                 office:value-type="string"><text:p>merged</text:p></table:table-cell>
               <table:covered-table-cell/>
               <table:table-cell office:value-type="float" office:value="3"/>
             </table:table-row>
           </table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("merged"));
    assert_eq!(cell(&d, 0, 1), CellValue::Empty);
    assert_eq!(cell(&d, 0, 2), num(3.0), "the covered cell took column 1");
}

#[test]
fn a_document_with_no_sheets_is_empty_not_an_error() {
    let d = doc("");
    assert!(d.sheets.is_empty(), "{:?}", d.sheets);
}

// --- against a real LibreOffice-authored file ---

/// Calc's test data. `GRIND_LO_CORPUS` names the checkout **root** rather than this
/// directory, because the suite's two applications need two corpora out of one clone —
/// Writer's lives at `sw/qa`.
fn corpus() -> Option<PathBuf> {
    let root = PathBuf::from(
        std::env::var("GRIND_LO_CORPUS")
            .unwrap_or_else(|_| "/home/florian/code/github.com/LibreOffice/core".to_owned()),
    )
    .join("sc/qa/unit/data");
    root.is_dir().then_some(root)
}

/// Hand-checked against the file's own XML: sheet `Data`, A1 a string, eight repeated
/// empty cells, then J1 — which is exactly the repeat arithmetic that silently corrupts a
/// reader that treats `number-columns-repeated` as a hint.
#[test]
fn a_real_libreoffice_file_lands_its_cells_where_the_xml_says() {
    let Some(root) = corpus() else {
        eprintln!("skipping: set GRIND_LO_CORPUS to run against the LibreOffice corpus");
        return;
    };
    let path = root.join("fods/lookup_source.fods");
    let d = grind_sheet::read_file(&path).expect("must read");

    let data = d
        .sheets
        .iter()
        .find(|s| s.name == "Data")
        .expect("a sheet named Data");

    assert_eq!(data.get(Pos::new(0, 0)), text("Equal orientation vertical"));
    for col in 1..9 {
        assert_eq!(data.get(Pos::new(0, col)), CellValue::Empty, "col {col}");
    }
    assert_matches!(data.get(Pos::new(0, 9)), CellValue::Text(s) if s.starts_with("The sheet “Data” serves as source"),
        "J1 must hold the note, which means the 8-column repeat was honoured; got {:?}",
        data.get(Pos::new(0, 9))
    );

    assert_eq!(data.get(Pos::new(1, 0)), text("key"));
    assert_eq!(data.get(Pos::new(1, 1)), CellValue::Empty);
    assert_eq!(data.get(Pos::new(1, 2)), text("value"));
}

/// Formulas are not evaluated yet, but a file full of them must come back with its cached
/// values and its formula text intact.
#[test]
fn a_real_formula_file_keeps_both_halves() {
    let Some(root) = corpus() else {
        return;
    };
    let path = root.join("functions/mathematical/fods/sum.fods");
    let Ok(d) = grind_sheet::read_file(&path) else {
        eprintln!("skipping: {} not present", path.display());
        return;
    };
    let total: usize = d.sheets.iter().map(grind_sheet::Sheet::formula_count).sum();
    assert!(total > 10, "expected many formulas, found {total}");

    let has_cached_value = d
        .sheets
        .iter()
        .any(|s| (0..40).any(|r| (0..10).any(|c| !s.get(Pos::new(r, c)).is_empty())));
    assert!(has_cached_value, "cached values must be imported too");
}

#[test]
fn date_and_time_cells_become_serial_numbers() {
    // Part 4 §4.3.3: "Date is a subtype of Number", counted from the epoch — so a date
    // cell arrives as an `f64` and arithmetic on it works, rather than as ISO text that
    // every function would then have to re-parse.
    let d = doc(r#"<table:table table:name="S">
             <table:table-row>
               <table:table-cell office:value-type="date" office:date-value="1899-12-30">
                 <text:p>30.12.1899</text:p></table:table-cell>
               <table:table-cell office:value-type="date" office:date-value="1900-01-01">
                 <text:p>01.01.1900</text:p></table:table-cell>
               <table:table-cell office:value-type="date"
                                 office:date-value="1899-12-26T12:00:00">
                 <text:p>26.12.1899 12:00</text:p></table:table-cell>
               <table:table-cell office:value-type="time" office:time-value="PT12H00M00S">
                 <text:p>12:00:00</text:p></table:table-cell>
               <table:table-cell office:value-type="time" office:time-value="PT33H45M00S">
                 <text:p>33:45:00</text:p></table:table-cell>
             </table:table-row>
           </table:table>"#);
    // Serial 0 is the default epoch, 1899-12-30 (§4.3.3 Note 3).
    assert_eq!(cell(&d, 0, 0), num(0.0));
    assert_eq!(cell(&d, 0, 1), num(2.0));
    assert_eq!(cell(&d, 0, 2), num(-3.5));
    assert_eq!(cell(&d, 0, 3), num(0.5));
    // A duration is not a clock face and keeps its whole days.
    assert_eq!(cell(&d, 0, 4), num(1.40625));

    // The kind rides alongside so the writer can spell the cell back out as a date.
    let s = d.sheet(0).expect("one sheet");
    assert_eq!(s.kind(Pos::new(0, 0)), Some(NumberKind::Date));
    assert_eq!(s.kind(Pos::new(0, 3)), Some(NumberKind::Time));
}

#[test]
fn the_epoch_comes_from_the_document_when_it_declares_one() {
    // §3.4 item 8 `HOST-NULL-DATE`. The same cell means a different number under a
    // different epoch, which is exactly why guessing one was worth deferring.
    let d = doc(r#"<table:calculation-settings table:null-year="1919">
             <table:null-date table:value-type="date" table:date-value="1904-01-01"/>
           </table:calculation-settings>
           <table:table table:name="S"><table:table-row>
             <table:table-cell office:value-type="date" office:date-value="1904-01-02"/>
           </table:table-row></table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(1.0));
    assert_eq!(d.null_year, 1919);

    // With no declaration the ODF default stands, and the same cell is a much larger number.
    let d = doc(r#"<table:table table:name="S"><table:table-row>
             <table:table-cell office:value-type="date" office:date-value="1904-01-02"/>
           </table:table-row></table:table>"#);
    assert_eq!(cell(&d, 0, 0), num(1463.0));
    assert_eq!(d.null_year, 1930);
}

#[test]
fn a_date_we_cannot_parse_keeps_its_text_rather_than_losing_the_cell() {
    // §9 tolerance, unchanged by dates becoming numbers: the failure is scoped to the cell.
    let d = doc(r#"<table:table table:name="S"><table:table-row>
             <table:table-cell office:value-type="date" office:date-value="not-a-date"/>
             <table:table-cell office:value-type="float" office:value="7"/>
           </table:table-row></table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("not-a-date"));
    assert_eq!(cell(&d, 0, 1), num(7.0));
    assert_eq!(d.sheet(0).unwrap().kind(Pos::new(0, 0)), None);
}

/// A ruby's base is the cell's text and its reading is not, as the oracle shows `tdf129940.ods`;
/// a field's cached text is the cell's too.
#[test]
fn ruby_bases_and_fields_are_the_cells_text() {
    let d = doc(r#"<table:table table:name="S"><table:table-row>
           <table:table-cell office:value-type="string"><text:p><text:ruby><text:ruby-base>小笠原</text:ruby-base><text:ruby-text>オガサワラ</text:ruby-text></text:ruby></text:p></table:table-cell>
           <table:table-cell office:value-type="string"><text:p>Sheet <text:sheet-name>S</text:sheet-name></text:p></table:table-cell>
           </table:table-row></table:table>"#);
    assert_eq!(cell(&d, 0, 0), text("小笠原"));
    assert_eq!(cell(&d, 0, 1), text("Sheet S"));
}

/// `style:use-optimal-row-height` marks a height as a measurement of the row, which a save keeps.
#[test]
fn an_optimal_row_height_is_a_measured_one_and_saved_as_one() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4">
 <office:automatic-styles>
  <style:style style:name="ro1" style:family="table-row"><style:table-row-properties style:row-height="0.178in" style:use-optimal-row-height="true"/></style:style>
  <style:style style:name="ro2" style:family="table-row"><style:table-row-properties style:row-height="0.5in" style:use-optimal-row-height="false"/></style:style>
 </office:automatic-styles>
 <office:body><office:spreadsheet><table:table table:name="S">
  <table:table-row table:style-name="ro1"><table:table-cell office:value-type="string"><text:p>a</text:p></table:table-cell></table:table-row>
  <table:table-row table:style-name="ro2"><table:table-cell office:value-type="string"><text:p>b</text:p></table:table-cell></table:table-row>
 </table:table></office:spreadsheet></office:body></office:document>"#;
    let d = read_bytes("t.fods", xml.as_bytes()).unwrap();
    let s = d.sheet(0).unwrap();
    assert!(s.row_measured(0) && !s.row_measured(1));
    assert_eq!(s.row_height(0), Some("0.178in"));

    let mut fresh = grind_sheet::Document::default();
    fresh.sheets[0].set_row_measured(0, "0.178in".into());
    fresh.sheets[0].set(grind_sheet::Pos::new(0, 0), CellValue::Number(1.0));
    let bytes = grind_sheet::write_bytes(&fresh, grind_sheet::Form::Flat).unwrap();
    let back = read_bytes("t.fods", &bytes).unwrap();
    assert!(back.sheet(0).unwrap().row_measured(0));
}

/// A `number:number` with no decimal places of its own, alone in its style, is General — how Excel
/// writes its `.ods` (`doc/ods-format.md` §5.2).
#[test]
fn a_number_style_naming_no_decimals_is_general() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0"
  office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4">
 <office:automatic-styles>
  <number:number-style style:name="N0"><number:number number:min-integer-digits="1"/></number:number-style>
  <number:number-style style:name="N1"><number:number number:decimal-places="1" number:min-integer-digits="1"/></number:number-style>
  <style:style style:name="ce1" style:family="table-cell" style:data-style-name="N0"/>
  <style:style style:name="ce2" style:family="table-cell" style:data-style-name="N1"/>
 </office:automatic-styles>
 <office:body><office:spreadsheet><table:table table:name="S"><table:table-row>
  <table:table-cell table:style-name="ce1" office:value-type="float" office:value="2019"/>
  <table:table-cell table:style-name="ce2" office:value-type="float" office:value="2019"/>
 </table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let d = read_bytes("t.fods", xml.as_bytes()).unwrap();
    let s = d.sheet(0).unwrap();
    assert!(s.format(grind_sheet::Pos::new(0, 0)).is_none());
    assert_eq!(
        grind_sheet::render(s, grind_sheet::Pos::new(0, 0), d.null_date),
        "2019"
    );
    assert_eq!(
        grind_sheet::render(s, grind_sheet::Pos::new(0, 1), d.null_date),
        "2019.0"
    );
}

/// `number:scientific-number` as LibreOffice writes Excel's `##0.0E+0`, read, shown, and written
/// back so it reads the same; one with no exponent digits LibreOffice draws as a plain number, so
/// it stays unread (`doc/ods-format.md` §5.2).
#[test]
fn a_scientific_format_is_read_shown_and_written_back() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0"
  office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4">
 <office:automatic-styles>
  <number:number-style style:name="N1"><number:scientific-number number:decimal-places="1" number:min-decimal-places="1" number:min-integer-digits="1" number:min-exponent-digits="1" number:exponent-interval="3" number:forced-exponent-sign="true"/></number:number-style>
  <number:number-style style:name="N2"><number:scientific-number number:decimal-places="2" number:min-integer-digits="1"/></number:number-style>
  <style:style style:name="ce1" style:family="table-cell" style:data-style-name="N1"/>
  <style:style style:name="ce2" style:family="table-cell" style:data-style-name="N2"/>
 </office:automatic-styles>
 <office:body><office:spreadsheet><table:table table:name="S"><table:table-row>
  <table:table-cell table:style-name="ce1" office:value-type="float" office:value="0.0000123"/>
  <table:table-cell table:style-name="ce2" office:value-type="float" office:value="0.0000123"/>
 </table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let shown = |d: &grind_sheet::Document, col: u32| {
        grind_sheet::render(
            d.sheet(0).unwrap(),
            grind_sheet::Pos::new(0, col),
            d.null_date,
        )
    };
    let d = read_bytes("t.fods", xml.as_bytes()).unwrap();
    assert_eq!(shown(&d, 0), "12.3E-6");

    let mut fresh = d.clone();
    fresh.source = None;
    let bytes = grind_sheet::write_bytes(&fresh, grind_sheet::Form::Flat).unwrap();
    let written = String::from_utf8_lossy(&bytes);
    assert!(
        written.contains("number:exponent-interval=\"3\" number:forced-exponent-sign=\"true\""),
        "{written}"
    );
    let back = read_bytes("t.fods", &bytes).unwrap();
    assert_eq!(shown(&back, 0), "12.3E-6");
    assert_eq!(
        back.sheet(0).unwrap().format(grind_sheet::Pos::new(0, 0)),
        d.sheet(0).unwrap().format(grind_sheet::Pos::new(0, 0))
    );
}

/// Styled blanks cannot crowd values out of the reader's cell budget. A UK government workbook
/// filled its first sheets to 1000 × 1000 with bordered blanks, and every sheet after them came
/// back with its values gone.
#[test]
fn styling_never_spends_the_budget_values_need() {
    let blanks = r#"<table:table-row table:number-rows-repeated="1000">
             <table:table-cell table:style-name="ce1" table:number-columns-repeated="1000"/>
           </table:table-row>"#;
    let sheet = format!(r#"<table:table table:name="Blank">{blanks}</table:table>"#);
    let sheets = sheet.repeat(5);
    let xml = format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document
  xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  office:mimetype="application/vnd.oasis.opendocument.spreadsheet"
  office:version="1.4">
 <office:automatic-styles>
  <style:style style:name="ce1" style:family="table-cell">
   <style:table-cell-properties fo:background-color="#ffff00"/>
  </style:style>
 </office:automatic-styles>
 <office:body><office:spreadsheet>{sheets}
  <table:table table:name="Data">
   <table:table-row><table:table-cell office:value-type="string"><text:p>kept</text:p></table:table-cell></table:table-row>
  </table:table>
 </office:spreadsheet></office:body>
</office:document>"##
    );
    let d = grind_sheet::read_bytes("budget.fods", xml.as_bytes()).expect("a flat ODS document");
    assert_eq!(
        d.sheet(5).expect("the data sheet").get(Pos::new(0, 0)),
        text("kept")
    );
    let first = d.sheet(0).expect("the first sheet");
    assert!(
        first.style(Pos::new(999, 999)).is_some(),
        "the first million blanks keep their look"
    );
}

/// A fraction stands over the denominator its format fixes, up to the largest it allows, or, in
/// an older file, up to as many digits as it asks for. Nothing stands over zero.
#[test]
fn a_fraction_stands_over_what_its_format_says() {
    let shown = |says: &str| {
        let xml = format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:automatic-styles><number:number-style style:name="N1"><number:fraction number:min-integer-digits="0" number:min-numerator-digits="1" {says}/></number:number-style><style:style style:name="ce1" style:family="table-cell" style:data-style-name="N1"/></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell table:style-name="ce1" office:value-type="float" office:value="0.34"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#
        );
        let d = read_bytes("t.fods", xml.as_bytes()).unwrap();
        grind_sheet::render(d.sheet(0).unwrap(), Pos::new(0, 0), d.null_date)
    };
    let digits = |n: u32| format!(r#"number:min-denominator-digits="{n}""#);
    let most = |n: u32| format!(r#"number:max-denominator-value="{n}" {}"#, digits(1));
    let fixed = |n: u32| format!(r#"number:denominator-value="{n}" {}"#, most(99));
    for (says, text) in [
        (fixed(100), "34/100"),
        (fixed(0), "17/50"),
        (most(99), "17/50"),
        (most(0), "1/3"),
        (digits(2), "17/50"),
        (digits(1), "1/3"),
    ] {
        assert_eq!(shown(&says).trim(), text, "{says}");
    }
}
