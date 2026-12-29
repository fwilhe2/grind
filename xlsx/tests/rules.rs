// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Excel's conditional formats as the model's one rule type (`xlsx/src/rules.rs`), over the
//! workbook `doc/xlsx-format.md` §4.12 measured LibreOffice's conversion of — four `dxf`s and
//! six `cfRule`s, in XML a reviewer can read here.

use std::fmt::Write as _;
use std::io::{Cursor, Write};

use grind_sheet::rule::Rule;
use grind_sheet::style::CellStyle;
use grind_sheet::{BarAxis, BarEnd, DataBar, Pos};
use grind_xlsx::Dropped;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn package(parts: &[(&str, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut out));
        let options: zip::write::FileOptions<()> = zip::write::FileOptions::default();
        for (name, content) in parts {
            zip.start_file(*name, options).expect("a zip entry");
            zip.write_all(content.as_bytes()).expect("writing an entry");
        }
        zip.finish().expect("a finished zip");
    }
    out
}

fn workbook(rules: &str, dxfs: &str) -> Vec<u8> {
    let rows = (1..=5).fold(String::new(), |mut rows, r| {
        let cells: String =
            ["A", "B", "C", "D"]
                .iter()
                .enumerate()
                .fold(String::new(), |mut joined, (i, c)| {
                    let _ = write!(joined, r#"<c r="{c}{r}"><v>{}</v></c>"#, r * (i + 1));
                    joined
                });
        let _ = write!(rows, r#"<row r="{r}">{cells}</row>"#);
        rows
    });
    package(&[
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/styles.xml",
            format!(
                r#"<styleSheet xmlns="{MAIN}"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellXfs><dxfs>{dxfs}</dxfs></styleSheet>"#
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                r#"<worksheet xmlns="{MAIN}"><sheetData>{rows}</sheetData>{rules}</worksheet>"#
            ),
        ),
    ])
}

/// §4.12's four `dxf`s: a `patternFill` with no `patternType`, a solid fill whose `fgColor` and
/// `bgColor` differ, a bold coloured font, and `<b val="0"/>` with one border edge.
const DXFS: &str = r#"
    <dxf><fill><patternFill><bgColor rgb="FFFF0000"/></patternFill></fill></dxf>
    <dxf><fill><patternFill patternType="solid"><fgColor rgb="FF00FF00"/><bgColor rgb="FF0000FF"/></patternFill></fill></dxf>
    <dxf><font><b/><color rgb="FF00FF00"/></font></dxf>
    <dxf><font><b val="0"/><u/></font><border><left style="thin"><color rgb="FFFF0000"/></left></border><numFmt numFmtId="200" formatCode="0.0"/></dxf>"#;

const RULES: &str = r#"
    <conditionalFormatting sqref="C3:C4 A1:A2"><cfRule type="expression" dxfId="0" priority="1"><formula>B1&gt;2</formula></cfRule></conditionalFormatting>
    <conditionalFormatting sqref="B1:B5"><cfRule type="cellIs" dxfId="1" priority="2" operator="between"><formula>3</formula><formula>$D$2</formula></cfRule></conditionalFormatting>
    <conditionalFormatting sqref="D1:D5">
      <cfRule type="cellIs" dxfId="2" priority="4" operator="notEqual"><formula>"x"</formula></cfRule>
      <cfRule type="containsText" dxfId="3" priority="3" operator="containsText" text="a"><formula>NOT(ISERROR(SEARCH("a",D1)))</formula></cfRule>
      <cfRule type="top10" dxfId="3" priority="5" rank="2"/>
      <cfRule type="colorScale" priority="6"><colorScale><cfvo type="min"/><cfvo type="max"/><color rgb="FFFF0000"/><color rgb="FF00FF00"/></colorScale></cfRule>
    </conditionalFormatting>"#;

fn fill(colour: &str) -> CellStyle {
    CellStyle {
        background: Some(colour.into()),
        ..CellStyle::default()
    }
}

#[test]
fn every_rule_with_a_formula_is_carried_in_priority_order() {
    let (document, report) = grind_xlsx::import_bytes(&workbook(RULES, DXFS)).expect("imports");
    let p = Pos::new;
    let rules = document.sheets[0].rules();
    assert_eq!(
        rules,
        [
            // Written from the top-left of the whole `sqref`, A1, not from C3.
            Rule {
                ranges: vec![(p(2, 2), p(3, 2)), (p(0, 0), p(1, 0))],
                base: p(0, 0),
                condition: "[.B1]>2".into(),
                style: fill("#ff0000"),
            },
            // A dxf's solid fill is its bgColor.
            Rule::over(
                p(0, 1),
                p(4, 1),
                "AND([.B1]>=3;[.B1]<=[.$D$2])",
                fill("#0000ff")
            ),
            // Priority 3 before priority 4, whatever order the file listed them in.
            Rule::over(
                p(0, 3),
                p(4, 3),
                "NOT(ISERROR(SEARCH(\"a\";[.D1])))",
                CellStyle {
                    font_weight: Some("normal".into()),
                    underline: Some("solid".into()),
                    borders: [Some("0.74pt solid #ff0000".into()), None, None, None],
                    ..CellStyle::default()
                },
            ),
            Rule::over(
                p(0, 3),
                p(4, 3),
                "[.D1]<>\"x\"",
                CellStyle {
                    font_weight: Some("bold".into()),
                    color: Some("#00ff00".into()),
                    ..CellStyle::default()
                },
            ),
        ]
    );
    assert_eq!(report.rules, 4);
    // The top-ten rule and the colour scale are a second rule engine each.
    assert_eq!(report.dropped.get(&Dropped::ConditionalFormat), Some(&2));
    // What the fourth dxf could not say, once per rule.
    let lost: Vec<&str> = report.appearance_lost.keys().map(|a| a.label()).collect();
    assert!(
        lost.contains(&"number format applied by a conditional rule (per rule)"),
        "{lost:?}"
    );
    assert!(!report.lossless());
}

#[test]
fn an_imported_rule_draws_once_the_document_is_written() {
    let (document, _) = grind_xlsx::import_bytes(&workbook(RULES, DXFS)).expect("imports");
    let bytes = grind_sheet::write_bytes(&document, grind_sheet::Form::Flat).expect("writes");
    let app = grind_sheet::App::new();
    app.open_bytes("rules.fods", &bytes).unwrap();
    let background = |row: u32, col: u32| {
        let view = app.get_viewport(0, row..row + 1, col..col + 1).unwrap();
        view.style(row, col).and_then(|s| s.background.clone())
    };
    // B2 = 4 holds `B1>2` written from A1 — A2 and C3:C4 share the rule.
    assert_eq!(background(1, 0).as_deref(), Some("#ff0000"));
    assert_eq!(background(0, 0), None, "B1 = 2 is not > 2");
    assert_eq!(
        background(2, 2).as_deref(),
        Some("#ff0000"),
        "C3 reads D3 = 12"
    );
    // B1:B5 hold 2, 4, 6, 8, 10, and between 3 and D2 = 8.
    let between: Vec<bool> = (0..5).map(|r| background(r, 1).is_some()).collect();
    assert_eq!(between, [false, true, true, true, false]);
}

#[test]
fn a_rule_with_no_dxf_or_one_the_model_cannot_draw_is_counted() {
    let rules = r#"<conditionalFormatting sqref="A1"><cfRule type="expression" priority="1"><formula>TRUE</formula></cfRule><cfRule type="expression" dxfId="0" priority="2"><formula>TRUE</formula></cfRule></conditionalFormatting>"#;
    let dxfs = r#"<dxf><font><vertAlign val="superscript"/></font></dxf>"#;
    let (document, report) = grind_xlsx::import_bytes(&workbook(rules, dxfs)).expect("imports");
    assert!(
        document.sheets[0].rules().is_empty(),
        "{:?}",
        document.sheets[0].rules()
    );
    assert_eq!(report.dropped.get(&Dropped::ConditionalFormat), Some(&2));
}

#[test]
fn each_comparison_is_its_operator() {
    let rule = |operator: &str, priority: usize| {
        format!(
            r#"<conditionalFormatting sqref="A1"><cfRule type="cellIs" dxfId="0" priority="{priority}" operator="{operator}"><formula>3</formula></cfRule></conditionalFormatting>"#
        )
    };
    let operators = [
        "lessThan",
        "lessThanOrEqual",
        "equal",
        "notEqual",
        "greaterThanOrEqual",
        "greaterThan",
    ];
    let rules: String = operators
        .iter()
        .enumerate()
        .map(|(i, op)| rule(op, i + 1))
        .collect();
    let (document, _) = grind_xlsx::import_bytes(&workbook(&rules, DXFS)).expect("imports");
    let conditions: Vec<String> = document.sheets[0]
        .rules()
        .iter()
        .map(|r| r.condition.clone())
        .collect();
    assert_eq!(
        conditions,
        [
            "[.A1]<3", "[.A1]<=3", "[.A1]=3", "[.A1]<>3", "[.A1]>=3", "[.A1]>3"
        ]
    );
}

/// A rule calling a function grind does not calculate still comes across, and the function is
/// named; one it does calculate is not.
#[test]
fn a_rules_unknown_function_is_named() {
    let rules = r#"<conditionalFormatting sqref="A1"><cfRule type="expression" dxfId="0" priority="1"><formula>ISEVEN(A1)</formula></cfRule><cfRule type="expression" dxfId="0" priority="2"><formula>_xlfn.ISOMITTED(A1)</formula></cfRule></conditionalFormatting>"#;
    let (document, report) = grind_xlsx::import_bytes(&workbook(rules, DXFS)).expect("imports");
    assert_eq!(document.sheets[0].rules().len(), 2);
    assert_eq!(
        report.unknown_functions.iter().collect::<Vec<_>>(),
        ["COM.MICROSOFT.ISOMITTED"]
    );
}

const X14: &str = "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";

/// A 2007 data bar over `cells`, naming the 2010 one with `id` where there is one.
fn bar(cells: &str, id: Option<&str>, attrs: &str, inside: &str) -> String {
    let id = id.map_or_default(|id| {
        format!(
            r#"<extLst><ext xmlns:x14="{X14}" uri="{{B025F937}}"><x14:id>{id}</x14:id></ext></extLst>"#
        )
    });
    format!(
        r#"<conditionalFormatting sqref="{cells}"><cfRule type="dataBar" priority="1"><dataBar {attrs}>{inside}</dataBar>{id}</cfRule></conditionalFormatting>"#
    )
}

/// The worksheet's list of 2010 rules.
fn newer(rules: &str) -> String {
    format!(
        r#"<extLst><ext xmlns:x14="{X14}" uri="{{78C0D931}}"><x14:conditionalFormattings xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">{rules}</x14:conditionalFormattings></ext></extLst>"#
    )
}

fn over(row: u32, col: u32, to: u32) -> DataBar {
    DataBar {
        negative: None,
        axis: BarAxis::None,
        lengths: (10.0, 90.0),
        ends: (BarEnd::Extreme, BarEnd::Extreme),
        ..DataBar::over(Pos::new(row, col), Pos::new(to, col), "#638ec6")
    }
}

#[test]
fn a_data_bar_of_2007_has_no_axis_and_one_colour() {
    let blue = r#"<color rgb="FF638EC6"/>"#;
    let rules = [
        bar(
            "A1:A5",
            None,
            "",
            &format!(r#"<cfvo type="min"/><cfvo type="max"/>{blue}"#),
        ),
        bar(
            "B1:B5",
            None,
            r#"minLength="0" maxLength="100" showValue="0""#,
            &format!(r#"<cfvo type="num" val="-2"/><cfvo type="percent" val="90"/>{blue}"#),
        ),
        bar(
            "C1:C5 D1",
            None,
            "",
            &format!(
                r#"<cfvo type="percentile" val="10"/><cfvo type="formula" val="$A$1*2"/>{blue}"#
            ),
        ),
        bar(
            "D2:D5",
            None,
            "",
            &format!(r#"<cfvo type="num" val="$A$1"/><cfvo type="max"/>{blue}"#),
        ),
    ];
    let (document, report) = grind_xlsx::import_bytes(&workbook(&rules.concat(), "")).unwrap();
    assert_eq!(
        document.sheets[0].bars(),
        [
            over(0, 0, 4),
            DataBar {
                lengths: (0.0, 100.0),
                ends: (BarEnd::Number(-2.0), BarEnd::Percent(90.0)),
                show_value: false,
                ..over(0, 1, 4)
            },
            DataBar {
                ranges: vec![
                    (Pos::new(0, 2), Pos::new(4, 2)),
                    (Pos::new(0, 3), Pos::new(0, 3)),
                ],
                ends: (
                    BarEnd::Percentile(10.0),
                    BarEnd::Formula("[.$A$1]*2".into())
                ),
                ..over(0, 2, 4)
            },
            DataBar {
                ends: (BarEnd::Formula("[.$A$1]".into()), BarEnd::Extreme),
                ..over(1, 3, 4)
            },
        ]
    );
    assert_eq!(report.rules, 4);
    assert!(report.lossless(), "{report:?}");
}

#[test]
fn a_data_bar_of_2010_is_drawn_as_its_newer_half_says() {
    let old = r#"<cfvo type="min"/><cfvo type="max"/><color rgb="FF638EC6"/>"#;
    let rules = [
        bar("A1:A5", Some("{A}"), "", old),
        bar("B1:B5", Some("{B}"), r#"showValue="0""#, old),
        bar("C1:C5", Some("{C}"), "", old),
        bar(
            "E1:E5",
            Some("{E}"),
            "",
            r#"<cfvo type="num" val="-2"/><cfvo type="percent" val="90"/><color rgb="FF638EC6"/>"#,
        ),
        newer(
            r#"<x14:conditionalFormatting><x14:cfRule type="dataBar" id="{A}">
                 <x14:dataBar minLength="0" maxLength="100" border="1" negativeBarBorderColorSameAsPositive="0">
                   <x14:cfvo type="autoMin"/><x14:cfvo type="autoMax"/><x14:borderColor rgb="FF638EC6"/>
                   <x14:negativeFillColor rgb="FFFF0000"/><x14:axisColor rgb="FF000000"/>
                 </x14:dataBar></x14:cfRule><xm:sqref>A1:A5</xm:sqref></x14:conditionalFormatting>
               <x14:conditionalFormatting><x14:cfRule type="dataBar" id="{B}">
                 <x14:dataBar gradient="0" axisPosition="middle">
                   <x14:cfvo type="num"><xm:f>0</xm:f></x14:cfvo><x14:cfvo type="formula"><xm:f>$A$1</xm:f></x14:cfvo>
                   <x14:negativeFillColor rgb="FF00FF00"/><x14:axisColor rgb="FF123456"/>
                 </x14:dataBar></x14:cfRule><xm:sqref>B1:B5</xm:sqref></x14:conditionalFormatting>
               <x14:conditionalFormatting><x14:cfRule type="dataBar" id="{C}">
                 <x14:dataBar minLength="20" maxLength="80" axisPosition="none" negativeBarColorSameAsPositive="1">
                   <x14:cfvo type="min"/><x14:cfvo type="max"/><x14:negativeFillColor rgb="FFFF0000"/>
                 </x14:dataBar></x14:cfRule><xm:sqref>C1:C5</xm:sqref></x14:conditionalFormatting>
               <x14:conditionalFormatting><x14:cfRule type="dataBar" id="{E}">
                 <x14:dataBar><x14:cfvo type="num" value="-2"/><x14:cfvo type="percent" value="90"/>
                 </x14:dataBar></x14:cfRule><xm:sqref>E1:E5</xm:sqref></x14:conditionalFormatting>
               <x14:conditionalFormatting><x14:cfRule type="dataBar" id="{D}" priority="9">
                 <x14:dataBar><x14:cfvo type="min"/><x14:cfvo type="max"/><x14:fillColor rgb="FF638EC6"/>
                 </x14:dataBar></x14:cfRule><xm:sqref>D1:D5</xm:sqref></x14:conditionalFormatting>"#,
        ),
    ];
    let (document, report) = grind_xlsx::import_bytes(&workbook(&rules.concat(), "")).unwrap();
    assert_eq!(
        document.sheets[0].bars(),
        [
            DataBar {
                negative: Some("#ff0000".into()),
                axis: BarAxis::Automatic,
                lengths: (0.0, 100.0),
                ends: (BarEnd::Automatic, BarEnd::Automatic),
                ..over(0, 0, 4)
            },
            DataBar {
                negative: Some("#00ff00".into()),
                axis: BarAxis::Middle,
                axis_color: Some("#123456".into()),
                ends: (BarEnd::Number(0.0), BarEnd::Formula("[.$A$1]".into())),
                gradient: false,
                show_value: false,
                ..over(0, 1, 4)
            },
            DataBar {
                lengths: (20.0, 80.0),
                ..over(0, 2, 4)
            },
            // An end the newer half has no value for is the older half's.
            DataBar {
                axis: BarAxis::Automatic,
                ends: (BarEnd::Number(-2.0), BarEnd::Percent(90.0)),
                ..over(0, 4, 4)
            },
            // One that only the newer list has.
            DataBar {
                axis: BarAxis::Automatic,
                ..over(0, 3, 4)
            },
        ]
    );
    assert_eq!(report.rules, 5);
    assert!(report.lossless(), "{report:?}");
}

#[test]
fn what_no_data_bar_can_say_is_counted() {
    let rules = [
        bar(
            "A1:A5",
            None,
            "",
            r#"<cfvo type="min"/><color rgb="FF638EC6"/>"#,
        ),
        bar(
            "A1:A5",
            None,
            "",
            r#"<cfvo type="min"/><cfvo type="max"/><color theme="4"/>"#,
        ),
        bar(
            "A1:A5",
            None,
            "",
            r#"<cfvo type="min"/><cfvo type="formula" val="1+("/><color rgb="FF638EC6"/>"#,
        ),
        newer(
            r#"<x14:conditionalFormatting><x14:cfRule type="iconSet" id="{E}"><x14:iconSet/></x14:cfRule><xm:sqref>B1:B5</xm:sqref></x14:conditionalFormatting>"#,
        ),
    ];
    let (document, report) = grind_xlsx::import_bytes(&workbook(&rules.concat(), "")).unwrap();
    assert_eq!(document.sheets[0].bars(), []);
    assert_eq!(report.dropped.get(&Dropped::ConditionalFormat), Some(&4));
}
