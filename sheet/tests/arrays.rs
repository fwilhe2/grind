// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Array formulas — `table:number-matrix-columns-spanned`/`-rows-spanned` on the cell holding the
//! formula (rng:16102) — as LibreOffice writes them, against the values it computes
//! (`doc/ods-format.md` §4.4).

use grind_sheet::{App, CellValue, Form, Pos, SortOrder, Span};

/// Cells as LibreOffice 26.8 wrote them, cached numbers blanked so only a recalculation fills
/// them: A1:A4 is 1–4, B1:B4 10–40, and seven array formulas beside them.
const ARRAYS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:body>
  <office:spreadsheet>
   <table:table table:name="Sheet1">
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell>
     <table:table-cell office:value-type="float" office:value="10"><text:p>10</text:p></table:table-cell>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="4" table:formula="of:=[.A1:.A4]*[.B1:.B4]" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=SUM([.A1:.A4]*[.B1:.B4])" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="3" table:formula="of:=[.A1:.A2]*2" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=SUM(IF([.A1:.A4]&gt;2;[.B1:.B4];0))" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
     <table:table-cell table:number-matrix-columns-spanned="2" table:number-matrix-rows-spanned="2" table:formula="of:=5" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
     <table:table-cell/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=COUNTA(IF([.A1:.A4]&gt;2;&quot;a&quot;;1))" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=COUNTA([.A1:.A4])" office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
    </table:table-row>
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="2"><text:p>2</text:p></table:table-cell>
     <table:table-cell office:value-type="float" office:value="20"><text:p>20</text:p></table:table-cell>
     <table:table-cell office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
     <table:table-cell/>
     <table:table-cell office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
    </table:table-row>
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="3"><text:p>3</text:p></table:table-cell>
     <table:table-cell office:value-type="float" office:value="30"><text:p>30</text:p></table:table-cell>
     <table:table-cell office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
     <table:table-cell/>
     <table:table-cell office:value-type="string" office:string-value="" calcext:value-type="error"><text:p>#N/A</text:p></table:table-cell>
    </table:table-row>
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="4"><text:p>4</text:p></table:table-cell>
     <table:table-cell office:value-type="float" office:value="40"><text:p>40</text:p></table:table-cell>
     <table:table-cell office:value-type="float" office:value="0"><text:p>0</text:p></table:table-cell>
    </table:table-row>
   </table:table>
  </office:spreadsheet>
 </office:body>
</office:document>
"#;

fn p(address: &str) -> Pos {
    let reference = grind_sheet::a1::parse(address).unwrap();
    grind_sheet::a1::resolve(&App::new(), &reference).unwrap().1
}

fn opened() -> App {
    let app = App::new();
    app.open_bytes("arrays.fods", ARRAYS.as_bytes()).unwrap();
    app
}

fn value(app: &App, address: &str) -> CellValue {
    let pos = p(address);
    let v = app
        .get_viewport(0, pos.row..pos.row + 1, pos.col..pos.col + 1)
        .unwrap();
    v.get(pos.row, pos.col).cloned().unwrap_or_default()
}

fn column(app: &App, col: &str, rows: u32) -> Vec<CellValue> {
    (1..=rows)
        .map(|row| value(app, &format!("{col}{row}")))
        .collect()
}

/// The document as saved now, for what no viewport shows.
fn saved(app: &App) -> grind_sheet::Document {
    grind_sheet::read_bytes("saved.fods", &app.save_bytes(Form::Flat).unwrap()).unwrap()
}

fn numbers(values: &[f64]) -> Vec<CellValue> {
    values.iter().map(|n| CellValue::Number(*n)).collect()
}

#[test]
fn every_cell_of_an_array_holds_its_element_of_the_result() {
    let app = opened();
    app.recalc().unwrap();
    // The oracle's answers for the same document.
    assert_eq!(column(&app, "C", 4), numbers(&[10.0, 40.0, 90.0, 160.0]));
    assert_eq!(value(&app, "D1"), CellValue::Number(300.0));
    assert_eq!(value(&app, "F1"), CellValue::Number(70.0));
    // A result shorter than its span: the place beyond it is #N/A.
    assert_eq!(
        column(&app, "E", 3),
        vec![
            CellValue::Number(2.0),
            CellValue::Number(4.0),
            CellValue::Text("#N/A".into())
        ]
    );
    // COUNTA takes a range or an array whole, rather than once per element.
    assert_eq!(value(&app, "I1"), CellValue::Number(4.0));
    assert_eq!(value(&app, "J1"), CellValue::Number(4.0));
    // One value fills the whole span.
    for cell in ["G1", "H1", "G2", "H2"] {
        assert_eq!(value(&app, cell), CellValue::Number(5.0), "{cell}");
    }
}

#[test]
fn an_input_changing_changes_every_cell_of_the_array() {
    let app = opened();
    app.enter(0, p("A2"), "5", grind_sheet::RecalcMode::Document)
        .unwrap();
    assert_eq!(column(&app, "C", 4), numbers(&[10.0, 100.0, 90.0, 160.0]));
    assert_eq!(value(&app, "D1"), CellValue::Number(360.0));
    assert_eq!(value(&app, "F1"), CellValue::Number(90.0));
}

#[test]
fn part_of_an_array_cannot_be_changed_but_all_of_it_can_be_cleared() {
    let app = opened();
    app.recalc().unwrap();
    for cell in ["C2", "C1"] {
        let refused = app.enter(0, p(cell), "7", grind_sheet::RecalcMode::Document);
        assert!(refused.is_err(), "{cell}");
    }
    assert!(app.set_cell(0, p("C3"), 7.0).is_err());
    assert!(app.clear_range(0, p("C1"), p("C2")).is_err());
    assert!(
        app.sort(0, p("A1"), p("C4"), &SortOrder::default())
            .is_err()
    );
    assert!(app.insert_rows(0, 1, 1).is_err());
    assert_eq!(column(&app, "C", 4), numbers(&[10.0, 40.0, 90.0, 160.0]));

    // Cleared whole, it is gone, and its cells are ordinary again; undo brings it back.
    app.clear_range(0, p("C1"), p("C4")).unwrap();
    assert_eq!(saved(&app).sheet(0).unwrap().matrix_at(p("C2")), None);
    app.set_cell(0, p("C2"), 7.0).unwrap();
    assert!(app.undo());
    assert!(app.undo());
    assert_eq!(
        saved(&app).sheet(0).unwrap().matrix_at(p("C2")),
        Some((p("C1"), Span { cols: 1, rows: 4 }))
    );
    assert_eq!(value(&app, "C2"), CellValue::Number(40.0));
}

#[test]
fn arrays_survive_a_save_in_both_forms_and_a_projection() {
    let app = opened();
    app.recalc().unwrap();
    let arrays = |doc: &grind_sheet::Document| doc.sheet(0).unwrap().matrices().collect::<Vec<_>>();
    let doc = saved(&app);
    let before = arrays(&doc);
    assert_eq!(before.len(), 7);
    assert!(before.contains(&(p("D1"), Span { cols: 1, rows: 1 })));
    // Spliced into the file it was read from: each attribute written once.
    let flat = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(
        flat.matches("number-matrix-rows-spanned=\"4\"").count(),
        1,
        "{flat}"
    );
    // Regenerated, with no file to splice into.
    let fresh = grind_sheet::Document {
        source: None,
        ..doc.clone()
    };
    for form in [Form::Flat, Form::Package] {
        let bytes = grind_sheet::write_bytes(&fresh, form).unwrap();
        let back = grind_sheet::read_bytes("out", &bytes).unwrap();
        assert_eq!(arrays(&back), before, "{form:?}");
    }
    let projected = app.project().into_text();
    assert!(projected.contains("array C1:C4"), "{projected}");
    assert!(projected.contains("array D1\n"), "{projected}");
    let back = grind_sheet::projection::read(&projected).unwrap();
    assert_eq!(arrays(&back), before);
}

/// Inline arrays (§5.13) in plain formulas, against LibreOffice 26.8's answers in the same
/// cells: A1:A4 is 1–4, B1:B2 `a` and `bb`. Each formula sits in column C at its row, as there,
/// since a range beside an array is still read at the formula's row.
#[test]
fn inline_arrays_compute_as_the_oracle_does() {
    let app = App::new();
    for (row, n) in [1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32, 0), n).unwrap();
    }
    app.set_cell(0, p("B1"), "a").unwrap();
    app.set_cell(0, p("B2"), "bb").unwrap();
    let cases = [
        ("=SUM({1;2|3;4})", "10"),
        ("={1;2|3;4}", "1"),
        ("=SUM({1;2;3})", "6"),
        ("=SUM({1|2|3})", "6"),
        ("=SUM({-1;2|-3;4})", "2"),
        ("=ROWS({1;2|3;4|5;6})", "3"),
        ("=COLUMNS({1;2;3})", "3"),
        ("=INDEX({1;2|3;4};2;1)", "3"),
        ("=INDEX({1;2|3;4};2)", "3"),
        // One index into a one-row array counts along the row, as the oracle reads it
        // (`doc/ods-format.md` §4.5).
        ("=INDEX({1;2;3};2)", "2"),
        ("=SUM(INDEX({1;2|3;4};0;2))", "6"),
        // One to four arguments, inside an array expression as outside one.
        ("=SUMPRODUCT(INDEX({1;2|3;4};2;1;1)*1)", "3"),
        ("=SUMPRODUCT(INDEX({1;2|3;4};2;1;1;1)*1)", "#VALUE!"),
        ("=SUMPRODUCT(INDEX()*{1;2})", "#VALUE!"),
        ("=SUMPRODUCT([.A1:.A4]*{1|2|3|4})", "30"),
        // A column times a row is every product of the two.
        ("=SUMPRODUCT([.A1:.A4]*{1;2;3;4})", "100"),
        ("=COUNTIF([.A1:.A4];{\">1\";\">3\"})", "3"),
        ("=SUM(COUNTIF([.A1:.A4];{\">1\";\">3\"}))", "4"),
        ("=SUM(COUNTIF([.A1:.A4];{1;2}))", "2"),
        ("=SUM(SUMIF([.A1:.A4];{1;2}))", "3"),
        ("=VLOOKUP(3;{1;\"a\"|3;\"c\"};2;0)", "c"),
        ("=HLOOKUP(2;{1;2|3;4};2;0)", "4"),
        ("=MATCH(3;{1;2;3};0)", "3"),
        ("=LOOKUP(2;{1;2;3};{\"a\";\"b\";\"c\"})", "b"),
        ("=SUM(VLOOKUP({1;2};[.A1:.A4];1;0))", "3"),
        ("=MAX({1;5;2})", "5"),
        ("={1;2}+1", "2"),
        ("=SUM({1;2}*{3;4})", "11"),
        ("=SUM({1;2}*2)", "6"),
        ("=SUM({1;2}*[.A1])", "3"),
        ("=AVERAGE({1;2|3;4})", "2.5"),
        ("=CHOOSE(2;{1;2};{3;4})", "3"),
        ("=SUM(LEN({\"a\";\"bb\"}))", "3"),
        ("=MAX(LEN({\"a\";\"bbb\"}))", "3"),
        ("=SUM(MID(\"12345\";{1;2};1)*1)", "3"),
        ("=SUM(ABS({-1;-2}))", "3"),
        ("=SUM(-{1;2})", "-3"),
        ("=SUM({1;2}%)", "0.03"),
        ("=SUM(IF({1;0};5;7))", "12"),
        ("=SUM(IF({TRUE;FALSE};{1;2};{3;4}))", "5"),
        ("=SUM({1;2}&\"\")", "0"),
        ("=CONCATENATE({\"a\";\"b\"})", "a"),
        ("=ISNUMBER({1;\"a\"})", "TRUE"),
        ("=SUM(ISNUMBER({1;\"a\"})*1)", "1"),
        ("=AND({1;0})", "FALSE"),
        // The range a criterion is tested on is a Reference (§6.16.62, §6.13.9), and an array is
        // none. The oracle says 5 and 2.
        ("=SUMIF({1;2;3};\">1\")", "#VALUE!"),
        ("=COUNTIF({1;2;3};\">1\")", "#VALUE!"),
        // A logical value in an array counts as a number.
        ("=SUM({1;2}>1)", "1"),
        ("=SUMPRODUCT({1;2}>1)", "1"),
        ("=SUM({TRUE;TRUE})", "2"),
        ("=COUNT({TRUE;1})", "2"),
        ("=AVERAGE({TRUE;1})", "1"),
        ("=MAX({TRUE;0})", "1"),
        ("=ISLOGICAL({TRUE})", "TRUE"),
        ("=COUNTA({\"a\";1})", "2"),
        // An element that is no constant: the oracle's Err:539, an error here too.
        ("=SUM({1;\"a\";TRUE()})", "#VALUE!"),
        ("=SUM({3%})", "#VALUE!"),
        ("=SUM({[.A1]})", "#VALUE!"),
        ("=SUM({1+1})", "#VALUE!"),
        // Read at row 57, past A1:A4: no value to read beside the array.
        ("=SUM([.A1:.A4]*{1;2})", "#VALUE!"),
    ];
    for (row, (formula, _)) in cases.iter().enumerate() {
        app.enter(
            0,
            Pos::new(row as u32, 2),
            formula,
            grind_sheet::RecalcMode::No,
        )
        .unwrap();
    }
    app.recalc().unwrap();
    for (row, (formula, expected)) in cases.iter().enumerate() {
        let got = value(&app, &format!("C{}", row + 1));
        let same = match (&got, expected.parse::<f64>()) {
            (CellValue::Number(n), Ok(e)) => (n - e).abs() < 1e-12,
            (CellValue::Bool(b), _) => expected == &if *b { "TRUE" } else { "FALSE" },
            (CellValue::Text(t), _) => t == expected,
            _ => false,
        };
        assert!(
            same,
            "{formula} at C{}: {got:?}, the oracle {expected}",
            row + 1
        );
    }
}

/// Inline arrays inside array formulas, and logical values counted as numbers, as LibreOffice
/// 26.8 computes them: A1:A4 is 1–4.
const INLINE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:body>
  <office:spreadsheet>
   <table:table table:name="Sheet1">
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="1"/>
     <table:table-cell table:number-columns-repeated="3"/>
     <table:table-cell table:number-matrix-columns-spanned="3" table:number-matrix-rows-spanned="4" table:formula="of:=[.A1:.A4]*{1|2|3|4}"/>
     <table:table-cell table:number-columns-repeated="2"/>
     <table:table-cell table:number-matrix-columns-spanned="3" table:number-matrix-rows-spanned="3" table:formula="of:={1;2|3;4}"/>
     <table:table-cell table:number-columns-repeated="2"/>
     <table:table-cell table:number-matrix-columns-spanned="3" table:number-matrix-rows-spanned="2" table:formula="of:=COUNTIF([.A1:.A4];{&quot;&gt;1&quot;;&quot;&gt;3&quot;})"/>
     <table:table-cell table:number-columns-repeated="2"/>
     <table:table-cell table:number-matrix-columns-spanned="3" table:number-matrix-rows-spanned="3" table:formula="of:={1;2}*{1|2}"/>
     <table:table-cell table:number-columns-repeated="2"/>
     <table:table-cell table:number-matrix-columns-spanned="3" table:number-matrix-rows-spanned="2" table:formula="of:={1;2;3}*{1;2}"/>
    </table:table-row>
    <table:table-row><table:table-cell office:value-type="float" office:value="2"/></table:table-row>
    <table:table-row><table:table-cell office:value-type="float" office:value="3"/></table:table-row>
    <table:table-row><table:table-cell office:value-type="float" office:value="4"/></table:table-row>
    <table:table-row><table:table-cell/></table:table-row>
    <table:table-row>
     <table:table-cell/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=SUM([.A1:.A4]&gt;2)"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=COUNT([.A1:.A4]&gt;2)"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=AVERAGE([.A1:.A4]&gt;2)"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=MAX([.A1:.A4]&gt;5)"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=SUMPRODUCT([.A1:.A4]&gt;2)"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=SUM(IF([.A1:.A4]&gt;2;TRUE();1))"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=PRODUCT([.A1:.A4]&gt;0)"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=COUNTA(IF([.A1:.A4]&gt;2;[.A1:.A4]))"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=MIN(IF([.A1:.A4]&gt;2;[.A1:.A4]))"/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=SUM(IF([.A1:.A4]&gt;2;[.A1:.A4])*1)"/>
    </table:table-row>
   </table:table>
  </office:spreadsheet>
 </office:body>
</office:document>
"#;

#[test]
fn inline_arrays_in_array_formulas_compute_as_the_oracle_does() {
    let app = App::new();
    app.open_bytes("inline.fods", INLINE.as_bytes()).unwrap();
    app.recalc().unwrap();
    let na = || CellValue::Text("#N/A".into());
    let row = |cols: &str, row: u32| -> Vec<CellValue> {
        cols.chars()
            .map(|c| value(&app, &format!("{c}{row}")))
            .collect()
    };
    // A column times a column: each product repeated across the three columns.
    for (r, n) in [(1, 1.0), (2, 4.0), (3, 9.0), (4, 16.0)] {
        assert_eq!(row("EFG", r), numbers(&[n, n, n]), "row {r}");
    }
    // An array smaller than its span: #N/A beyond it.
    assert_eq!(row("HIJ", 1)[..2], numbers(&[1.0, 2.0]));
    assert_eq!(
        row("HIJ", 2),
        vec![CellValue::Number(3.0), CellValue::Number(4.0), na()]
    );
    assert_eq!(row("HIJ", 3), vec![na(), na(), na()]);
    // A criterion per element; one row of results repeated down the span.
    for r in [1, 2] {
        assert_eq!(
            row("KLM", r),
            vec![CellValue::Number(3.0), CellValue::Number(1.0), na()]
        );
    }
    // A row times a column: every product.
    assert_eq!(row("NOP", 1)[..2], numbers(&[1.0, 2.0]));
    assert_eq!(row("NOP", 2)[..2], numbers(&[2.0, 4.0]));
    // Rows of unequal length: #N/A where the shorter ends.
    for r in [1, 2] {
        assert_eq!(
            row("QRS", r),
            vec![CellValue::Number(1.0), CellValue::Number(4.0), na()]
        );
    }
    assert_eq!(
        row("BCDEFGH", 6),
        numbers(&[2.0, 4.0, 0.5, 0.0, 2.0, 4.0, 1.0])
    );
    // An `IF` with no else leaves an element every sequence skips, logical though it shows.
    assert_eq!(row("IJK", 6), numbers(&[2.0, 3.0, 7.0]));
}

/// The functions that return an array (§6.5, §6.18.29), in plain formulas, against LibreOffice
/// 26.8's answers in the same cells (`doc/ods-format.md` §4.6): A1:B2 is 1 2 / 3 4, C1:C2 5 and
/// 6, D1:D2 1 and `x`, E1:E6 1 2 2 3 5 8, F1:F2 the bins 2 and 5, G1:G2 the bins 5 and 2, and
/// H1:I2 the singular 1 2 / 2 4. Where the oracle's answer is its own `Err:502`, the error
/// here is the one `doc/ods-format.md` §4.6 gives.
#[test]
fn matrix_functions_compute_as_the_oracle_does() {
    let app = App::new();
    for (cell, value) in [
        ("A1", 1.0),
        ("B1", 2.0),
        ("A2", 3.0),
        ("B2", 4.0),
        ("C1", 5.0),
        ("C2", 6.0),
        ("D1", 1.0),
        ("F1", 2.0),
        ("F2", 5.0),
        ("G1", 5.0),
        ("G2", 2.0),
        ("H1", 1.0),
        ("H2", 2.0),
        ("I1", 2.0),
        ("I2", 4.0),
    ] {
        app.set_cell(0, p(cell), value).unwrap();
    }
    app.set_cell(0, p("D2"), "x").unwrap();
    for (row, n) in [1.0, 2.0, 2.0, 3.0, 5.0, 8.0].into_iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32, 4), n).unwrap();
    }
    let cases = [
        ("=MDETERM([.A1:.B2])", "-2"),
        ("=MDETERM({1;2|3;4})", "-2"),
        ("=MDETERM([.A1:.A2])", "#VALUE!"),
        ("=MDETERM([.H1:.I2])", "0"),
        ("=MDETERM(5)", "5"),
        ("=MDETERM([.D1:.D1])", "1"),
        ("=MDETERM([.A1:.D1])", "#VALUE!"),
        ("=SUM(MMULT([.A1:.B2];[.C1:.C2]))", "56"),
        ("=MMULT([.A1:.B2];[.C1:.C2])", "17"),
        ("=INDEX(MMULT([.A1:.B2];[.C1:.C2]);2;1)", "39"),
        ("=MMULT([.A1:.B2];[.C1:.C1])", "#VALUE!"),
        ("=MMULT([.A1:.B2];[.A1:.A2])", "7"),
        ("=SUM(MMULT(2;3))", "6"),
        ("=MMULT([.D1:.D2];1)", "#VALUE!"),
        ("=MMULT([.D1:.D3];1)", "#VALUE!"),
        ("=SUM(MINVERSE([.A1:.B2]))", "0"),
        ("=INDEX(MINVERSE([.A1:.B2]);1;1)", "-2"),
        ("=INDEX(MINVERSE([.A1:.B2]);2;1)", "1.5"),
        // Singular: the oracle's Err:502, the spec's "an Error value".
        ("=MINVERSE([.H1:.I2])", "#NUM!"),
        ("=MINVERSE([.A1:.A2])", "#VALUE!"),
        ("=MINVERSE(4)", "0.25"),
        ("=SUM(MUNIT(3))", "3"),
        ("=MUNIT(0)", "#VALUE!"),
        ("=MUNIT(2.7)", "1"),
        ("=ROWS(MUNIT(2.7))", "2"),
        ("=MUNIT(-1)", "#VALUE!"),
        ("=INDEX(MUNIT(3);2;2)", "1"),
        ("=INDEX(TRANSPOSE([.A1:.B2]);1;2)", "3"),
        ("=TRANSPOSE([.A1:.B2])", "1"),
        ("=ROWS(TRANSPOSE([.C1:.C2]))", "1"),
        ("=COLUMNS(TRANSPOSE([.C1:.C2]))", "2"),
        ("=TRANSPOSE([.D1:.D3])", "1"),
        // An empty element is an empty value: 0 shown, as for any formula that comes to an empty
        // cell, and blank. The oracle shows nothing and says FALSE.
        ("=INDEX(TRANSPOSE([.D1:.D3]);1;3)", "0"),
        ("=ISBLANK(INDEX(TRANSPOSE([.D1:.D3]);1;3))", "TRUE"),
        // §6.13.8 counts a Reference's cells, which an array is not. The oracle says 1.
        ("=COUNTBLANK(TRANSPOSE([.D1:.D3]))", "#VALUE!"),
        // Row 36, past A1:B2: no value to read beside the array.
        ("=SUM(TRANSPOSE([.A1:.B2])*[.A1:.B2])", "#VALUE!"),
        ("=TRANSPOSE(7)", "7"),
        ("=SUM(FREQUENCY([.E1:.E6];[.F1:.F2]))", "6"),
        ("=INDEX(FREQUENCY([.E1:.E6];[.F1:.F2]);1)", "3"),
        ("=INDEX(FREQUENCY([.E1:.E6];[.F1:.F2]);2)", "2"),
        ("=INDEX(FREQUENCY([.E1:.E6];[.F1:.F2]);3)", "1"),
        ("=ROWS(FREQUENCY([.E1:.E6];[.F1:.F2]))", "3"),
        // Bins out of order: counted in order, answered in the bins' own.
        ("=INDEX(FREQUENCY([.E1:.E6];[.G1:.G2]);1)", "2"),
        ("=INDEX(FREQUENCY([.E1:.E6];[.G1:.G2]);2)", "3"),
        ("=INDEX(FREQUENCY([.E1:.E6];[.G1:.G2]);3)", "1"),
        // No bins, and no data: the spec's answers, where the oracle says #VALUE!.
        ("=ROWS(FREQUENCY([.E1:.E6];[.J1:.J2]))", "1"),
        ("=INDEX(FREQUENCY([.E1:.E6];[.J1:.J2]);1)", "6"),
        ("=FREQUENCY([.J1:.J2];[.F1:.F2])", "0"),
        ("=ROWS(FREQUENCY([.E1:.E6];{2;5}))", "3"),
        ("=INDEX(FREQUENCY([.E1:.E6];{2;5});3)", "1"),
        ("=FREQUENCY([.D1:.D3];1)", "1"),
        ("=ROWS(FREQUENCY([.E1:.E6];[.F1:.G2]))", "5"),
        ("=INDEX(FREQUENCY([.E1:.E6];[.F1:.G2]);5)", "1"),
        ("=FREQUENCY([.E1:.E6];3)", "4"),
        ("=INDEX(FREQUENCY({1;\"a\";2};1);2)", "1"),
        ("=MMULT({1;2};{3|4})", "11"),
        ("=MMULT({1|2};{3;4})", "3"),
        ("=SUM(MMULT({1|2};{3;4}))", "21"),
    ];
    for (row, (formula, _)) in cases.iter().enumerate() {
        app.enter(
            0,
            Pos::new(row as u32, 11),
            formula,
            grind_sheet::RecalcMode::No,
        )
        .unwrap();
    }
    app.recalc().unwrap();
    let mut wrong = Vec::new();
    for (row, (formula, expected)) in cases.iter().enumerate() {
        let got = value(&app, &format!("L{}", row + 1));
        let same = match (&got, expected.parse::<f64>()) {
            (CellValue::Number(n), Ok(e)) => (n - e).abs() < 1e-12,
            (CellValue::Bool(b), _) => expected == &if *b { "TRUE" } else { "FALSE" },
            (CellValue::Text(t), _) => t == expected,
            (CellValue::Empty, _) => expected.is_empty(),
            _ => false,
        };
        if !same {
            wrong.push(format!(
                "{formula} at L{}: {got:?}, the oracle {expected}",
                row + 1
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Array formulas over the matrix functions, as LibreOffice 26.8 fills their spans: A1:B2 is
/// 1 2 / 3 4, C1:C3 is 1, `x` and empty, E1:E6 1 2 2 3 5 8 and F1:F2 the bins 2 and 5.
const MATRICES: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:body>
  <office:spreadsheet>
   <table:table table:name="Sheet1">
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="1"/>
     <table:table-cell office:value-type="float" office:value="2"/>
     <table:table-cell office:value-type="float" office:value="1"/>
     <table:table-cell/>
     <table:table-cell office:value-type="float" office:value="1"/>
     <table:table-cell office:value-type="float" office:value="2"/>
     <table:table-cell/>
     <table:table-cell table:number-matrix-columns-spanned="2" table:number-matrix-rows-spanned="2" table:formula="of:=MMULT([.A1:.B2];[.A1:.B2])"/>
     <table:table-cell/>
     <table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="4" table:formula="of:=FREQUENCY([.E1:.E6];[.F1:.F2])"/>
     <table:table-cell table:number-matrix-columns-spanned="3" table:number-matrix-rows-spanned="3" table:formula="of:=MUNIT(2)"/>
     <table:table-cell table:number-columns-repeated="2"/>
     <table:table-cell table:number-matrix-columns-spanned="2" table:number-matrix-rows-spanned="2" table:formula="of:=MINVERSE([.A1:.B2])"/>
     <table:table-cell/>
     <table:table-cell table:number-matrix-columns-spanned="3" table:number-matrix-rows-spanned="2" table:formula="of:=TRANSPOSE([.C1:.C3])"/>
    </table:table-row>
    <table:table-row>
     <table:table-cell office:value-type="float" office:value="3"/>
     <table:table-cell office:value-type="float" office:value="4"/>
     <table:table-cell office:value-type="string"><text:p>x</text:p></table:table-cell>
     <table:table-cell/>
     <table:table-cell office:value-type="float" office:value="2"/>
     <table:table-cell office:value-type="float" office:value="5"/>
    </table:table-row>
    <table:table-row><table:table-cell table:number-columns-repeated="4"/><table:table-cell office:value-type="float" office:value="2"/></table:table-row>
    <table:table-row><table:table-cell table:number-columns-repeated="4"/><table:table-cell office:value-type="float" office:value="3"/></table:table-row>
    <table:table-row><table:table-cell table:number-columns-repeated="4"/><table:table-cell office:value-type="float" office:value="5"/></table:table-row>
    <table:table-row><table:table-cell table:number-columns-repeated="4"/><table:table-cell office:value-type="float" office:value="8"/></table:table-row>
   </table:table>
  </office:spreadsheet>
 </office:body>
</office:document>
"#;

#[test]
fn matrix_functions_fill_their_spans_as_the_oracle_does() {
    let app = App::new();
    app.open_bytes("matrices.fods", MATRICES.as_bytes())
        .unwrap();
    app.recalc().unwrap();
    let na = || CellValue::Text("#N/A".into());
    let n = CellValue::Number;
    let row = |cols: &str, row: u32| -> Vec<CellValue> {
        cols.chars()
            .map(|c| value(&app, &format!("{c}{row}")))
            .collect()
    };
    assert_eq!(row("HI", 1), numbers(&[7.0, 10.0]));
    assert_eq!(row("HI", 2), numbers(&[15.0, 22.0]));
    assert_eq!(column(&app, "J", 4), vec![n(3.0), n(2.0), n(1.0), na()]);
    assert_eq!(row("KLM", 1), vec![n(1.0), n(0.0), na()]);
    assert_eq!(row("KLM", 2), vec![n(0.0), n(1.0), na()]);
    assert_eq!(row("KLM", 3), vec![na(), na(), na()]);
    // Elimination rounds in the last place, as the oracle's does; shown, the same.
    let close = |got: Vec<CellValue>, want: [f64; 2]| {
        for (got, want) in got.into_iter().zip(want) {
            assert!(
                matches!(got, CellValue::Number(g) if (g - want).abs() < 1e-12),
                "{got:?}"
            );
        }
    };
    close(row("NO", 1), [-2.0, 1.0]);
    close(row("NO", 2), [1.5, -0.5]);
    // A row repeated down the span; the empty cell an empty element, stored as 0.
    for r in [1, 2] {
        assert_eq!(
            row("PQR", r),
            vec![n(1.0), CellValue::Text("x".into()), n(0.0)]
        );
    }
}

/// Which arguments are the arrays they come to: brackets and signs compute as any operator does.
#[test]
fn a_bracketed_or_signed_range_is_computed_cell_by_cell() {
    let array = |formula: &str| {
        let bytes = format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet><table:table table:name="Sheet1"><table:table-row><table:table-cell office:value-type="float" office:value="1"/><table:table-cell table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:{formula}" office:value-type="float" office:value="0"/></table:table-row><table:table-row><table:table-cell office:value-type="float" office:value="2"/></table:table-row><table:table-row><table:table-cell office:value-type="float" office:value="3"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#
        );
        let app = App::new();
        app.open_bytes("a.fods", bytes.as_bytes()).unwrap();
        app.recalc().unwrap();
        value(&app, "B1")
    };
    let app = App::new();
    assert_eq!(array("=SUM(([.A1:.A3]*2))"), CellValue::Number(12.0));
    assert_eq!(array("=SUM(-[.A1:.A3])"), CellValue::Number(-6.0));
    assert_eq!(array("=SUM([.A1:.A3]%)"), CellValue::Number(0.06));
    let plain = |formula: &str| {
        app.enter(0, p("H1"), formula, grind_sheet::RecalcMode::Document)
            .unwrap();
        value(&app, "H1")
    };
    assert_eq!(plain("=SUM(ABS(ABS({-1;-2})))"), CellValue::Number(3.0));
    assert_eq!(plain("=ABS({-5})"), CellValue::Number(5.0));
    // A word in an array is no constant, unless it is a truth value.
    assert_eq!(plain("=SUM({1;foo})"), CellValue::Text("#VALUE!".into()));
    // Counting back from the first row or column is no place in either kind of source.
    let value_error = CellValue::Text("#VALUE!".into());
    for index in ["-1;1", "1;-1"] {
        assert_eq!(plain(&format!("=INDEX([.A1:.B3];{index})")), value_error);
        assert_eq!(plain(&format!("=INDEX({{1.2;3.4}};{index})")), value_error);
    }
}

/// A file may span one formula over a whole sheet, which is more than anybody has memory for.
#[test]
fn an_array_over_a_whole_sheet_is_opened_calculated_and_kept() {
    let last = r#"table:number-matrix-columns-spanned="1" table:number-matrix-rows-spanned="1" table:formula="of:=COUNTA([.A1:.A4])""#;
    let whole = last
        .replacen("\"1\"", "\"16384\"", 1)
        .replacen("\"1\"", "\"1048576\"", 1);
    let whole = ARRAYS.replace(last, &whole);
    assert_ne!(whole, ARRAYS);
    let app = App::new();
    app.open_bytes("whole.fods", whole.as_bytes()).unwrap();
    app.recalc().unwrap();
    assert_eq!(value(&app, "J1"), CellValue::Number(4.0));
    // Those the document has room for are filled as ever.
    assert_eq!(column(&app, "C", 4), numbers(&[10.0, 40.0, 90.0, 160.0]));
    let span = saved(&app).sheet(0).unwrap().matrix_at(p("J1")).unwrap().1;
    assert_eq!(span.rows, 1_048_576);
}

/// Only a cell that shows can hold an array formula in a file (rng:16102).
#[test]
fn a_merge_that_would_cover_an_array_formula_is_refused() {
    let app = opened();
    let refused = app.merge(0, p("B1"), p("C1")).unwrap_err().to_string();
    assert!(refused.contains("C1:C4"), "{refused}");
    assert!(!app.can_undo());
    // The merged cell is the array's first, or the array begins above it.
    assert!(app.merge(0, p("C1"), p("C4")).unwrap());
    assert!(app.merge(0, p("G2"), p("H3")).unwrap());
    let arrays = |doc: &grind_sheet::Document| doc.sheet(0).unwrap().matrices().count();
    assert_eq!(arrays(&saved(&app)), 7);
}

/// A CSV formats its date cells before it writes them; one that lands on part of an array is
/// refused before either.
#[test]
fn a_csv_refused_over_part_of_an_array_changes_nothing() {
    #[derive(Default)]
    struct Told(std::sync::atomic::AtomicUsize);
    impl grind_sheet::Observer for Told {
        fn changed(&self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let app = opened();
    let told = std::sync::Arc::new(Told::default());
    app.set_observer(told.clone());
    let before = app.save_bytes(Form::Flat).unwrap();
    let csv = "2026-12-24\n2026-12-25\n";
    let options = grind_sheet::csv::Import::sniffed(csv);
    assert!(options.dates);
    let refused = app.import_csv(0, p("C1"), csv, &options, grind_sheet::RecalcMode::Document);
    assert!(refused.unwrap_err().to_string().contains("array formula"));
    assert!(app.save_bytes(Form::Flat).unwrap() == before);
    assert!(!app.can_undo());
    assert_eq!(told.0.load(std::sync::atomic::Ordering::Relaxed), 0);
}
