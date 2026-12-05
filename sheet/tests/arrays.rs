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
