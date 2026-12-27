// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Hand-built packages for the boundaries a corpus does not reliably contain.
//!
//! `doc/xlsx-import.md`'s verification section asks for these, and the reason is in its risk
//! 3: **LibreOffice's xlsx files are minimal reproductions of bugs, so they over-represent
//! the strange and under-represent the ordinary.** Loop A′ proves 360 files import; it does
//! not prove that the workbook is found by *relationship*, because every one of those files
//! also happens to put it where convention says.
//!
//! Every package here is assembled from XML written out in full, rather than vendored as a
//! binary. That is the point: a fixture you can read in the source is one a reviewer can
//! check, and a `.xlsx` in git is eight files nobody will ever open.
//!
//! `ooxmlgen.rs` is the third corpus and does **not** replace this one: it has the breadth
//! hand-assembly cannot reach — 76 workbooks from the Open XML SDK, with a manifest of what
//! each should convert to — and this file has the property it cannot have, which is that
//! every byte under test is visible in the source. Where both cover a boundary, both assert
//! it: `NotSpreadsheet` for a package with no workbook, and a relationship climbing out of
//! the package reaching nothing, are each pinned here *and* in the corpus's
//! `DECIDED_OTHERWISE` table.

use std::assert_matches;
use std::fmt::Write as _;
use std::io::{Cursor, Write};

use grind_xlsx::{Dropped, Flavour};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const MAIN_STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const MCE: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// Assemble a zip from `(part name, content)` pairs.
fn package(parts: &[(&str, String)]) -> Vec<u8> {
    let parts: Vec<(&str, &[u8])> = parts.iter().map(|(n, c)| (*n, c.as_bytes())).collect();
    package_bytes(&parts)
}

fn package_bytes(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut out));
        let options: zip::write::FileOptions<()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, content) in parts {
            zip.start_file(*name, options).expect("a zip entry");
            zip.write_all(content).expect("writing an entry");
        }
        zip.finish().expect("a finished zip");
    }
    out
}

/// The package relationship part, pointing at the workbook wherever it is.
fn root_rels(workbook_at: &str) -> String {
    format!(
        r#"<Relationships xmlns="{PKG}">
             <Relationship Id="rId1" Type="{REL}/officeDocument" Target="{workbook_at}"/>
           </Relationships>"#
    )
}

fn workbook(sheets: &str) -> String {
    format!(r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets>{sheets}</sheets></workbook>"#)
}

fn sheet_names(bytes: &[u8]) -> Vec<String> {
    let (document, _) = grind_xlsx::import_bytes(bytes).expect("an importable workbook");
    document.sheets.iter().map(|s| s.name.clone()).collect()
}

/// The claim the whole `package.rs` design rests on, and the one loop A′ cannot make: a
/// workbook is found by **relationship**, not by its conventional path.
#[test]
fn the_workbook_is_found_where_the_relationship_says() {
    let bytes = package(&[
        ("_rels/.rels", root_rels("parts/book.xml")),
        (
            "parts/book.xml",
            workbook(r#"<sheet name="Elsewhere" sheetId="1"/>"#),
        ),
    ]);
    assert_eq!(sheet_names(&bytes), ["Elsewhere"]);
}

/// …and when a package declares nothing at all, the conventional path is the *last* resort
/// rather than the first. Half a broken file being readable beats none of it.
#[test]
fn a_package_with_no_relationships_falls_back_to_convention() {
    let bytes = package(&[(
        "xl/workbook.xml",
        workbook(r#"<sheet name="Salvaged" sheetId="1"/>"#),
    )]);
    assert_eq!(sheet_names(&bytes), ["Salvaged"]);
}

#[test]
fn a_zip_that_is_not_a_spreadsheet_says_so() {
    let bytes = package(&[("hello.txt", "not a workbook".to_owned())]);
    let err = grind_xlsx::import_bytes(&bytes).expect_err("no workbook part");
    assert_matches!(err, grind_xlsx::Error::NotSpreadsheet, "{err}");
}

#[test]
fn a_workbook_is_sniffed_from_its_bytes_and_nothing_else_is() {
    let book = package(&[
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        (
            "xl/workbook.xml",
            workbook(r#"<sheet name="S" sheetId="1"/>"#),
        ),
    ]);
    assert!(grind_xlsx::sniff(&book));
    let not_a_book = package(&[
        ("_rels/.rels", root_rels("word/document.xml")),
        ("word/document.xml", "<document/>".to_owned()),
    ]);
    assert!(!grind_xlsx::sniff(&not_a_book));
    assert!(!grind_xlsx::sniff(b"not a zip"));
}

/// The workbook's default font size is the document's only where it differs from the sheet's
/// own default.
#[test]
fn the_default_font_size_is_stated_only_when_it_differs() {
    let size = |pt: &str| {
        let bytes = package(&[
            ("_rels/.rels", root_rels("xl/workbook.xml")),
            (
                "xl/workbook.xml",
                workbook(r#"<sheet name="S" sheetId="1"/>"#),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    r#"<Relationships xmlns="{PKG}"><Relationship Id="rId9" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#
                ),
            ),
            (
                "xl/styles.xml",
                format!(
                    r#"<styleSheet xmlns="{MAIN}"><fonts count="1"><font><sz val="{pt}"/><name val="Arial"/></font></fonts><cellXfs count="1"><xf numFmtId="0" fontId="0"/></cellXfs></styleSheet>"#
                ),
            ),
        ]);
        grind_xlsx::import_bytes(&bytes)
            .expect("a workbook")
            .0
            .default_font_size
    };
    assert_eq!(size("10"), None);
    assert_eq!(size("12").as_deref(), Some("12pt"));
}

// ---- markup compatibility, end to end through a real package ----

/// The fixture the plan asks for by name: the choice and the fallback hold **different**
/// sheet lists, so a reader that takes the wrong one — or both — fails visibly.
#[test]
fn an_alternation_contributes_its_fallback_and_nothing_else() {
    let book = format!(
        r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}" xmlns:mc="{MCE}"
                     xmlns:x14="http://example.invalid/x14" mc:Ignorable="x14">
             <mc:AlternateContent>
               <mc:Choice Requires="x14"><sheets><sheet name="FromChoice"/></sheets></mc:Choice>
               <mc:Fallback><sheets><sheet name="FromFallback"/></sheets></mc:Fallback>
             </mc:AlternateContent>
           </workbook>"#
    );
    let bytes = package(&[
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        ("xl/workbook.xml", book),
    ]);
    assert_eq!(sheet_names(&bytes), ["FromFallback"]);
}

#[test]
fn must_understand_is_reported_and_the_workbook_still_imports() {
    let book = format!(
        r#"<workbook xmlns="{MAIN}" xmlns:mc="{MCE}" xmlns:x14="http://example.invalid/x14"
                     mc:MustUnderstand="x14">
             <sheets><sheet name="Sparklines"/></sheets>
           </workbook>"#
    );
    let bytes = package(&[
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        ("xl/workbook.xml", book),
    ]);
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("still importable");
    assert_eq!(document.sheets[0].name, "Sparklines");
    assert_eq!(
        report.must_understand.iter().cloned().collect::<Vec<_>>(),
        ["http://example.invalid/x14"],
        "reported — by what the prefix means rather than by the prefix — because refusing a workbook over one slicer is the same mistake as \
         refusing it over one chart"
    );
}

// ---- flavours ----

#[test]
fn a_strict_package_imports_and_says_it_was_strict() {
    let bytes = package(&[
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PKG}">
                     <Relationship Id="rId1" Type="{REL_STRICT}/officeDocument" Target="xl/workbook.xml"/>
                   </Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{MAIN_STRICT}" conformance="strict">
                     <sheets><sheet name="Conforming"/></sheets>
                   </workbook>"#
            ),
        ),
    ]);
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("Strict is read too");
    assert_eq!(document.sheets[0].name, "Conforming");
    assert_eq!(report.flavour, Flavour::Strict);
}

/// Measured in the wild: `universal-content-strict.xlsx` carries both families in one
/// `_rels/.rels` (`doc/xlsx-format.md` §1.2), so `Mixed` is a real answer and not a
/// hypothetical one.
#[test]
fn a_package_carrying_both_families_is_mixed() {
    let bytes = package(&[
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PKG}">
                     <Relationship Id="rId1" Type="{REL_STRICT}/officeDocument" Target="xl/workbook.xml"/>
                   </Relationships>"#
            ),
        ),
        ("xl/workbook.xml", workbook(r#"<sheet name="Both"/>"#)),
    ]);
    let (_, report) = grind_xlsx::import_bytes(&bytes).expect("mixed is still a workbook");
    assert_eq!(report.flavour, Flavour::Mixed);
}

// ---- what real producers write ----

#[test]
fn a_target_with_a_leading_slash_names_the_same_part() {
    let bytes = package(&[
        ("_rels/.rels", root_rels("/xl/workbook.xml")),
        ("xl/workbook.xml", workbook(r#"<sheet name="Absolute"/>"#)),
    ]);
    assert_eq!(sheet_names(&bytes), ["Absolute"]);
}

#[test]
fn part_names_compare_without_regard_to_case() {
    let bytes = package(&[
        ("_rels/.rels", root_rels("XL/Workbook.XML")),
        ("xl/workbook.xml", workbook(r#"<sheet name="Shouty"/>"#)),
    ]);
    assert_eq!(sheet_names(&bytes), ["Shouty"]);
}

/// Zip-slip. A relationship target that climbs out of the package names a file on the
/// machine running the converter, and there is no reading of it that is a part.
#[test]
fn a_relationship_pointing_out_of_the_package_reaches_nothing() {
    let bytes = package(&[
        ("_rels/.rels", root_rels("../../../../etc/passwd")),
        ("xl/workbook.xml", workbook(r#"<sheet name="Unreached"/>"#)),
    ]);
    // It falls back to the conventional path rather than reading anything outside — the
    // escape simply resolves to no part at all.
    assert_eq!(sheet_names(&bytes), ["Unreached"]);
}

/// `.xlsm` is the same XML with a macro beside it. The data imports; the macro is counted
/// and **never executed**.
#[test]
fn a_macro_is_data_to_be_counted() {
    let bytes = package(&[
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        ("xl/workbook.xml", workbook(r#"<sheet name="Automated"/>"#)),
        ("xl/vbaProject.bin", "\u{0}not executed, ever".to_owned()),
    ]);
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("a macro workbook imports");
    assert_eq!(document.sheets[0].name, "Automated");
    assert_eq!(report.dropped[&Dropped::Macro], 1);
    assert!(!report.lossless());
}

/// An external workbook link is recorded and **never fetched**. A converter that makes
/// network requests is a different threat model.
#[test]
fn an_external_link_is_not_followed() {
    let bytes = package(&[
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PKG}">
                     <Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/>
                     <Relationship Id="rId2" Type="{REL}/externalLink" Target="https://example.invalid/other.xlsx" TargetMode="External"/>
                   </Relationships>"#
            ),
        ),
        ("xl/workbook.xml", workbook(r#"<sheet name="Linked"/>"#)),
    ]);
    // The assertion that matters is that this returns at all, promptly, having made no
    // request. `example.invalid` is unresolvable by RFC 6761, so a reader that *did* fetch
    // would hang or fail rather than pass quietly.
    assert_eq!(sheet_names(&bytes), ["Linked"]);
}

#[test]
fn a_sheet_whose_part_is_missing_keeps_its_tab() {
    let bytes = package(&[
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        (
            "xl/workbook.xml",
            workbook(r#"<sheet name="Orphan" sheetId="1" r:id="rId404"/>"#),
        ),
    ]);
    assert_eq!(sheet_names(&bytes), ["Orphan"]);
}

/// A sheet that cannot be read, or not to its end, is a loss the report names first: an empty tab
/// or a short table looks like what the workbook held.
#[test]
fn a_damaged_sheet_is_never_passed_over_in_silence() {
    let row = |n: u32| format!(r#"<row r="{n}"><c r="A{n}"><v>{n}</v></c></row>"#);
    let whole = format!(
        r#"<worksheet xmlns="{MAIN}"><sheetData>{}</sheetData></worksheet>"#,
        (1..=50).map(row).collect::<String>()
    );
    let with = |sheet: &str| {
        package(&[
            ("_rels/.rels", root_rels("xl/workbook.xml")),
            (
                "xl/workbook.xml",
                workbook(r#"<sheet name="Numbers" sheetId="1" r:id="rId1"/>"#),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1"
                         Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#
                ),
            ),
            ("xl/worksheets/sheet1.xml", sheet.to_owned()),
        ])
    };
    let read = |bytes: &[u8]| {
        let (document, report) = grind_xlsx::import_bytes(bytes).expect("it still imports");
        (document.sheets[0].used_rows(), report)
    };

    let (rows, report) = read(&with(&whole));
    assert_eq!((rows, report.lossless()), (50, true));

    // The XML breaks off: what came before is kept.
    let broken = whole.replace(r#"<row r="31">"#, r#"<row r="31"></oops>"#);
    let (rows, report) = read(&with(&broken));
    assert_eq!(rows, 30);
    assert_eq!(report.dropped.get(&Dropped::Damaged), Some(&1));

    // The compressed bytes are damaged, as by a bad disk: a byte in the middle of the entry.
    let mut bytes = with(&whole);
    let middle = {
        let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let entry = archive.by_name("xl/worksheets/sheet1.xml").unwrap();
        (entry.data_start().unwrap() + entry.compressed_size() / 2) as usize
    };
    bytes[middle] ^= 0xFF;
    let (rows, report) = read(&bytes);
    assert_eq!(rows, 0);
    assert_eq!(report.dropped.get(&Dropped::Damaged), Some(&1));
    let warning = report.warning("book.xlsx").unwrap();
    assert!(
        warning.contains("came across: damaged part of the file ×1"),
        "{warning}"
    );
}

/// A workbook part that is not XML at all. The *file* is readable and the workbook is not,
/// which is the structural failure case rather than the tolerance one.
#[test]
fn a_workbook_part_that_will_not_parse_is_an_error() {
    let bytes = package(&[
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        ("xl/workbook.xml", "<workbook><sheets>".to_owned()),
    ]);
    let err = grind_xlsx::import_bytes(&bytes).expect_err("truncated XML");
    assert_matches!(err, grind_xlsx::Error::Xml(_), "{err}");
}

/// OPC allows a part in UTF-16 (`doc/xlsx-format.md` §1.5); `PhpSpreadsheet`'s test suite carries
/// one, and LibreOffice opens it.
#[test]
fn a_workbook_part_in_utf16_imports() {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>{}"#,
        workbook(r#"<sheet name="Übersicht" sheetId="1"/>"#)
    );
    for (mark, big) in [(&[0xFE, 0xFF][..], true), (&[][..], false)] {
        let mut part = mark.to_vec();
        part.extend(xml.encode_utf16().flat_map(|u| {
            if big {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            }
        }));
        let rels = root_rels("xl/workbook.xml");
        let bytes = package_bytes(&[("_rels/.rels", rels.as_bytes()), ("xl/workbook.xml", &part)]);
        assert_eq!(sheet_names(&bytes), ["Übersicht"]);
    }
}

/// A text cell's link is its text's, to an address or a place in the workbook as ODF names one; on
/// a number or an empty cell, or going nowhere, it is counted (`doc/xlsx-format.md` §4.18).
#[test]
fn a_link_is_kept_on_text_and_counted_elsewhere() {
    let text = |at: &str| format!(r#"<c r="{at}" t="inlineStr"><is><t>says</t></is></c>"#);
    let sheet = format!(
        r#"<worksheet xmlns="{MAIN}" xmlns:r="{REL}"><sheetData>
             <row r="1">{}{}{}</row><row r="2">{}<c r="B2"><v>4</v></c>{}</row>
           </sheetData><hyperlinks>
             <hyperlink ref="A1" r:id="rId1"/>
             <hyperlink ref="B1:C1" r:id="rId1" location="part"/>
             <hyperlink ref="A2" location="'My Data'!B2" display="other"/>
             <hyperlink ref="B2" r:id="rId1"/>
             <hyperlink ref="C2" r:id="rId7"/>
             <hyperlink ref="A9:XFD1048576" r:id="rId1"/>
           </hyperlinks></worksheet>"#,
        text("A1"),
        text("B1"),
        text("C1"),
        text("A2"),
        text("C2"),
    );
    let rel = |id: &str, kind: &str, target: &str, more: &str| {
        format!(
            r#"<Relationships xmlns="{PKG}"><Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"{more}/></Relationships>"#
        )
    };
    let bytes = package(&[
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="My Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            rel("rId1", "worksheet", "worksheets/sheet1.xml", ""),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            rel(
                "rId1",
                "hyperlink",
                "https://example.invalid/?a=1&amp;b=2",
                r#" TargetMode="External""#,
            ),
        ),
    ]);
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("a workbook");
    let links: Vec<_> = (document.sheets[0].links())
        .map(|(at, on)| {
            assert_eq!((on.len(), on[0].chars.clone()), (1, 0..4));
            (at.row, at.col, on[0].href.as_str())
        })
        .collect();
    assert_eq!(
        links,
        [
            (0, 0, "https://example.invalid/?a=1&b=2"),
            (0, 1, "https://example.invalid/?a=1&b=2#part"),
            (0, 2, "https://example.invalid/?a=1&b=2#part"),
            (1, 0, "#'My Data'.B2"),
        ]
    );
    assert_eq!(report.dropped[&Dropped::Hyperlink], 3);
}

/// Both lists of validations (`doc/xlsx-format.md` §4.19): the worksheet's own, and the one newer
/// Excels write for formulas that name another sheet.
#[test]
fn what_a_cell_accepts_is_carried() {
    use grind_sheet::validation::{Accepts, Listing, Severity};
    let sheet = format!(
        r#"<worksheet xmlns="{MAIN}"><sheetData/>
             <dataValidations count="8">
               <dataValidation type="list" allowBlank="1" showErrorMessage="1" sqref="A1:A9 C1"><formula1>"red, green ,1"</formula1></dataValidation>
               <dataValidation type="list" showDropDown="1" sqref="B1"><formula1>$F$1:$F$3</formula1></dataValidation>
               <dataValidation type="whole" showErrorMessage="1" errorStyle="warning" errorTitle="Rating" error="One to five" showInputMessage="1" prompt="How was it?" sqref="D3:D5"><formula1>1</formula1><formula2>MAX(E3,5)</formula2></dataValidation>
               <dataValidation type="date" operator="greaterThanOrEqual" sqref="D6"><formula1>46023</formula1></dataValidation>
               <dataValidation type="textLength" operator="notEqual" sqref="D7"><formula1>3</formula1></dataValidation>
               <dataValidation type="custom" sqref="E2:E20"><formula1>LEN(E2)&lt;10</formula1></dataValidation>
               <dataValidation showInputMessage="1" prompt="Free text" sqref="D8"/>
               <dataValidation type="list" sqref="D9"><formula1>[1]Other!$A$1:$A$3</formula1></dataValidation>
             </dataValidations>
             <extLst><ext uri="x" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">
               <x14:dataValidations count="1" xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main">
                 <x14:dataValidation type="list" allowBlank="1" showErrorMessage="1">
                   <x14:formula1>
                     <xm:f>Data!$A$1:$A$3</xm:f>
                   </x14:formula1>
                   <xm:sqref>G2:G9 H4</xm:sqref>
                 </x14:dataValidation>
               </x14:dataValidations></ext></extLst></worksheet>"#
    );
    let bytes = package(&[
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        (
            "xl/workbook.xml",
            workbook(
                r#"<sheet name="One" sheetId="1" r:id="rId1"/><sheet name="Data" sheetId="2" r:id="rId2"/>"#,
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="{PKG}">
                     <Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/>
                     <Relationship Id="rId2" Type="{REL}/worksheet" Target="worksheets/sheet2.xml"/>
                   </Relationships>"#
            ),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
        (
            "xl/worksheets/sheet2.xml",
            format!(r#"<worksheet xmlns="{MAIN}"><sheetData/></worksheet>"#),
        ),
    ]);
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("an import");
    assert_eq!(report.validations, 8);
    assert_eq!(report.dropped.get(&Dropped::DataValidation), Some(&1));
    let at = |address: &str| {
        let cell = grind_sheet::a1::parse(address).unwrap().start;
        let pos = grind_sheet::Pos::new(cell.row.unwrap().index, cell.col.unwrap().index);
        document.sheets[0].validation_at(pos).cloned()
    };
    let odf = |address: &str| at(address).map(|rule| rule.accepts.to_odf());
    let list = r#"cell-content-is-in-list("red";"green ";"1")"#;
    assert_eq!(odf("A9").as_deref(), Some(list));
    assert_eq!(at("C1"), at("A1"));
    assert!(at("A1").unwrap().allow_empty);
    let hidden = at("B1").unwrap();
    assert_eq!(hidden.listing, Listing::Hidden);
    assert_eq!(hidden.accepts, Accepts::From("[.$F$1:.$F$3]".to_owned()));
    // Neither message is shown, which is nothing refused.
    assert_eq!((hidden.help, hidden.error), (None, None));
    let rated = at("D4").unwrap();
    assert_eq!(
        rated.accepts.to_odf(),
        "cell-content-is-whole-number() and cell-content-is-between(1,MAX([.E3];5))"
    );
    assert_eq!(rated.severity, Severity::Warning);
    assert_eq!(rated.error.unwrap().title, "Rating");
    assert_eq!(rated.help.unwrap().text, "How was it?");
    for (address, condition) in [
        ("D6", "cell-content-is-date() and cell-content()>=46023"),
        ("D7", "cell-content-text-length()!=3"),
        ("E2", "is-true-formula(LEN([.E2])<10)"),
        ("D8", ""),
        ("H4", "cell-content-is-in-list([Data.$A$1:.$A$3])"),
    ] {
        assert_eq!(odf(address).as_deref(), Some(condition), "{address}");
    }
    assert_eq!(at("D9"), None);
}

/// A workbook of one sheet, `One`, with these relationships of the workbook's and the sheet's own
/// (id, type, target, further attributes), and these further parts.
fn one_sheet(
    sheet: &str,
    [book, own]: [&[(&str, &str, &str, &str)]; 2],
    parts: &[(&str, &str)],
) -> Vec<u8> {
    let rels = |all: &[(&str, &str, &str, &str)]| {
        let mut out = format!(r#"<Relationships xmlns="{PKG}">"#);
        for (id, kind, target, more) in all {
            let _ = write!(
                out,
                r#"<Relationship Id="{id}" Type="{kind}" Target="{target}" {more}/>"#
            );
        }
        out + "</Relationships>"
    };
    let kind = format!("{REL}/worksheet");
    let mut book = book.to_vec();
    book.push(("sheet", &kind, "worksheets/sheet1.xml", ""));
    let mut all = vec![
        ("_rels/.rels", root_rels("xl/workbook.xml")),
        (
            "xl/workbook.xml",
            workbook(r#"<sheet name="One" sheetId="1" r:id="sheet"/>"#),
        ),
        ("xl/_rels/workbook.xml.rels", rels(&book)),
        (
            "xl/worksheets/sheet1.xml",
            format!(r#"<worksheet xmlns="{MAIN}" xmlns:r="{REL}">{sheet}</worksheet>"#),
        ),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels(own)),
    ];
    all.extend(parts.iter().map(|(name, says)| (*name, (*says).to_owned())));
    package(&all)
}

/// A thread's first text takes the place of the stand-in Excel leaves for older versions, with who
/// wrote it and when; its replies, and a second comment on a cell, are counted.
#[test]
fn comments_and_threads_come_from_all_their_parts() {
    const THREADS: &str = "http://schemas.microsoft.com/office/2017/10/relationships";
    let [comments, vml] = ["comments", "vmlDrawing"].map(|kind| format!("{REL}/{kind}"));
    let [person, thread] = ["person", "threadedComment"].map(|kind| format!("{THREADS}/{kind}"));
    let note = |at: &str, text: &str| {
        format!(r#"<comment ref="{at}" authorId="0"><text><t>{text}</t></text></comment>"#)
    };
    let list = |notes: &str| {
        format!(
            r#"<comments xmlns="{MAIN}"><authors><author>Bo</author></authors><commentList>{notes}</commentList></comments>"#
        )
    };
    let notes = [
        note("A1", "[Threaded comment] of A1"),
        note("B1", "a note"),
        note("C1", "one"),
        note("C1", "two"),
        note("D1", ""),
    ];
    let bytes = one_sheet(
        "<sheetData/>",
        [
            &[("rId9", &person, "persons/person.xml", "")],
            &[
                ("rId1", &comments, "../comments1.xml", ""),
                ("rId2", &vml, "../drawings/notes.vml", ""),
                ("rId3", &thread, "../threadedComments/one.xml", ""),
                (
                    "rId4",
                    &comments,
                    "xl/elsewhere.xml",
                    r#"TargetMode="External""#,
                ),
            ],
        ],
        &[
            ("xl/comments1.xml", &list(&notes.concat())),
            ("xl/elsewhere.xml", &list(&note("E1", "another file's"))),
            (
                "xl/persons/person.xml",
                r#"<personList xmlns="urn:x"><person displayName="Ana" id="{A}"/><other displayName="Nobody" id="{B}"/></personList>"#,
            ),
            (
                "xl/threadedComments/one.xml",
                r#"<ThreadedComments xmlns="urn:x">
                  <threadedComment ref="A1" dT="2026-03-04T05:06:07" personId="{A}" id="{1}"><text>first</text></threadedComment>
                  <threadedComment ref="A1" dT="2026-03-05T05:06:07" personId="{A}" id="{2}" parentId="{1}"><text>reply</text></threadedComment>
                  <threadedComment ref="F1" personId="{B}" id="{3}"><text>whose?</text></threadedComment>
                </ThreadedComments>"#,
            ),
            (
                "xl/drawings/notes.vml",
                r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:x="urn:schemas-microsoft-com:office:excel">
                  <v:shape style="visibility:hidden"><x:ClientData ObjectType="Note"><x:Row>0</x:Row><x:Column>0</x:Column></x:ClientData></v:shape>
                </xml>"#,
            ),
        ],
    );
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("a workbook");
    let sheet = &document.sheets[0];
    let on = |col: u32| {
        let comment = sheet.comment(grind_sheet::Pos::new(0, col))?;
        let (author, date) = (comment.author.as_deref(), comment.date.as_deref());
        Some((comment.text.as_str(), author, date, comment.shown))
    };
    let when = Some("2026-03-04T05:06:07");
    assert_eq!(on(0), Some(("first", Some("Ana"), when, false)));
    assert_eq!(on(1), Some(("a note", Some("Bo"), None, true)));
    assert_eq!(on(2), Some(("two", Some("Bo"), None, true)));
    assert_eq!(on(3), None, "it says nothing");
    assert_eq!(on(4), None, "a part of another file");
    assert_eq!(on(5), Some(("whose?", None, None, true)));
    assert_eq!(report.dropped.get(&Dropped::Comment), Some(&2));
}

/// Only a link's own relationship is its address, and only a text somebody typed is linked.
#[test]
fn a_link_needs_an_address_and_a_text() {
    let [link, image] = ["hyperlink", "image"].map(|kind| format!("{REL}/{kind}"));
    let external = r#"TargetMode="External""#;
    let text = |at: &str| format!(r#"<c r="{at}" t="inlineStr"><is><t>says</t></is></c>"#);
    let sheet = format!(
        r#"<sheetData><row r="1">{}{}{}<c r="D1" t="str"><f>"a"&amp;"b"</f><v>ab</v></c></row></sheetData><hyperlinks>
             <hyperlink ref="A1" r:id="web"/><hyperlink ref="B1" r:id="inside"/>
             <hyperlink ref="C1" r:id="picture"/><hyperlink ref="D1" r:id="web"/></hyperlinks>"#,
        text("A1"),
        text("B1"),
        text("C1"),
    );
    let own: [(&str, &str, &str, &str); 3] = [
        ("web", &link, "https://example.invalid/", external),
        ("inside", &link, "sheet2.xml", ""),
        ("picture", &image, "https://example.invalid/p.png", external),
    ];
    let bytes = one_sheet(&sheet, [&[], &own], &[]);
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("a workbook");
    let linked: Vec<_> = document.sheets[0].links().map(|(at, _)| at.col).collect();
    assert_eq!(linked, [0]);
    assert_eq!(report.dropped.get(&Dropped::Hyperlink), Some(&3));
}

/// The links of a sheet are looked for on four million cells, all of them together.
#[test]
fn links_over_too_many_cells_are_counted_and_not_followed() {
    let text = |at: &str| format!(r#"<c r="{at}" t="inlineStr"><is><t>says</t></is></c>"#);
    // 2000 rows of 2000 columns.
    let sheet = format!(
        r#"<sheetData><row r="1">{}</row><row r="2000">{}</row></sheetData><hyperlinks>
             <hyperlink ref="A1:BXX2000" location="A9"/><hyperlink ref="A1" location="A5"/></hyperlinks>"#,
        text("A1"),
        text("BXX2000"),
    );
    let bytes = one_sheet(&sheet, [&[], &[]], &[]);
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("a workbook");
    let linked: Vec<_> = (document.sheets[0].links())
        .map(|(at, links)| (at.row, at.col, links[0].href.as_str()))
        .collect();
    assert_eq!(linked, [(0, 0, "#A9"), (1999, 1999, "#A9")]);
    assert_eq!(report.dropped.get(&Dropped::Hyperlink), Some(&1));
}

/// Every comparison and every kind of value, and what happens to an entry that is refused.
#[test]
fn each_validation_is_its_operator_its_type_and_its_severity() {
    use grind_sheet::validation::Severity;
    let rules = [
        (
            "whole",
            "",
            "",
            "cell-content-is-whole-number() and cell-content-is-between(1,2)",
            Severity::Stop,
        ),
        (
            "decimal",
            "notBetween",
            "stop",
            "cell-content-is-decimal-number() and cell-content-is-not-between(1,2)",
            Severity::Stop,
        ),
        (
            "time",
            "equal",
            "information",
            "cell-content-is-time() and cell-content()=1",
            Severity::Information,
        ),
        (
            "time",
            "notEqual",
            "warning",
            "cell-content-is-time() and cell-content()!=1",
            Severity::Warning,
        ),
        (
            "date",
            "lessThan",
            "",
            "cell-content-is-date() and cell-content()<1",
            Severity::Stop,
        ),
        (
            "date",
            "lessThanOrEqual",
            "",
            "cell-content-is-date() and cell-content()<=1",
            Severity::Stop,
        ),
        (
            "textLength",
            "greaterThan",
            "",
            "cell-content-text-length()>1",
            Severity::Stop,
        ),
        (
            "textLength",
            "greaterThanOrEqual",
            "",
            "cell-content-text-length()>=1",
            Severity::Stop,
        ),
        (
            "textLength",
            "between",
            "",
            "cell-content-text-length-is-between(1,2)",
            Severity::Stop,
        ),
    ];
    let mut said = String::new();
    for (row, (kind, operator, style, ..)) in (1..).zip(&rules) {
        let given = |name: &str, value: &str| {
            if value.is_empty() {
                String::new()
            } else {
                format!(r#" {name}="{value}""#)
            }
        };
        let _ = write!(
            said,
            r#"<dataValidation type="{kind}"{}{} showErrorMessage="1" sqref="A{row}"><formula1>1</formula1><formula2>2</formula2></dataValidation>"#,
            given("operator", operator),
            given("errorStyle", style),
        );
    }
    for broken in [r#"type="colour""#, r#"type="whole" operator="almost""#] {
        let _ = write!(
            said,
            r#"<dataValidation {broken} sqref="B1"><formula1>1</formula1><formula2>2</formula2></dataValidation>"#
        );
    }
    let sheet = format!("<sheetData/><dataValidations>{said}</dataValidations>");
    let bytes = one_sheet(&sheet, [&[], &[]], &[]);
    let (document, report) = grind_xlsx::import_bytes(&bytes).expect("a workbook");
    for (row, (kind, operator, _, condition, severity)) in (0..).zip(rules) {
        let at = grind_sheet::Pos::new(row, 0);
        let rule = document.sheets[0].validation_at(at).expect("a rule");
        assert_eq!(rule.accepts.to_odf(), condition, "{kind} {operator}");
        assert_eq!(rule.severity, severity, "{kind} {operator}");
    }
    assert_eq!(report.dropped.get(&Dropped::DataValidation), Some(&2));
}
