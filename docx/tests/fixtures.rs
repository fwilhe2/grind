// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Hand-built Word documents for what the corpus does not reliably show — `grind_xlsx`'s
//! `fixtures.rs` for the other application, and for the same reason: every package here is
//! assembled from XML written out in full, so a reviewer can read the bytes under test.
//!
//! Each test states one claim about what a Word construct *becomes*, and checks it on the
//! document `grind_text` reads back — not on the ODF this filter wrote, because what matters is
//! what a shell shows and a save keeps.

use std::assert_matches;
use std::fmt::Write as _;
use std::io::{Cursor, Write};

use grind_docx::{Dropped, Flavour};
use grind_text::{BlockKind, Document, Run};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const W_STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const R_STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const MCE: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

/// Assemble a zip from `(part name, content)` pairs.
fn package(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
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

/// A document whose body is `body`, with `parts` beside it — each `(name, rel type, xml)`
/// related from the main part as `rIdN` in order.
fn docx(body: &str, parts: &[(&str, &str, Vec<u8>)]) -> Vec<u8> {
    let rels: String = parts
        .iter()
        .enumerate()
        .filter(|(_, (_, kind, _))| !kind.is_empty())
        .fold(String::new(), |mut joined, (i, (name, kind, _))| {
            let target = name.trim_prefix("word/");
            let _ = write!(
                joined,
                r#"<Relationship Id="rId{}" Type="{R}/{kind}" Target="{target}"/>"#,
                i + 1
            );
            joined
        });
    let mut all = vec![
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#
            )
            .into_bytes(),
        ),
        (
            "word/document.xml",
            format!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="{W}" xmlns:r="{R}" xmlns:mc="{MCE}" xmlns:wp="{WP}" xmlns:a="{A}" xmlns:pic="{PIC}"><w:body>{body}</w:body></w:document>"#
            )
            .into_bytes(),
        ),
        (
            "word/_rels/document.xml.rels",
            format!(r#"<Relationships xmlns="{PKG}">{rels}</Relationships>"#).into_bytes(),
        ),
    ];
    for (name, _, content) in parts {
        all.push((name, content.clone()));
    }
    package(&all)
}

fn styles(inner: &str) -> (&'static str, &'static str, Vec<u8>) {
    (
        "word/styles.xml",
        "styles",
        format!(r#"<w:styles xmlns:w="{W}">{inner}</w:styles>"#).into_bytes(),
    )
}

fn import(bytes: &[u8]) -> (Document, grind_docx::Report) {
    grind_docx::import_bytes(bytes).expect("an importable document")
}

fn texts(doc: &Document) -> Vec<String> {
    doc.blocks.iter().map(grind_text::Block::text).collect()
}

fn kinds(doc: &Document) -> Vec<BlockKind> {
    doc.blocks.iter().map(|b| b.kind.clone()).collect()
}

/// Every text run of the document, with the formatting it carries.
fn runs(
    doc: &Document,
) -> Vec<(
    String,
    grind_text::CharStyle,
    Option<String>,
    Option<String>,
)> {
    doc.blocks
        .iter()
        .flat_map(|b| b.runs.iter())
        .filter_map(|r| match r {
            Run::Text {
                text,
                style,
                props,
                href,
            } => Some((text.clone(), props.clone(), style.clone(), href.clone())),
            _ => None,
        })
        .collect()
}

fn p(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

// ---- the package ----

#[test]
fn the_document_is_found_by_relationship_and_is_transitional() {
    let (doc, report) = import(&docx(&p("Hello"), &[]));
    assert_eq!(texts(&doc), ["Hello"]);
    assert_eq!(report.flavour, Flavour::Transitional);
    assert!(report.lossless(), "{:?}", report.dropped);
    assert!(grind_docx::sniff(&docx(&p("x"), &[])));
}

#[test]
fn a_strict_document_reads_by_the_same_table() {
    let bytes = package(&[
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R_STRICT}/officeDocument" Target="word/document.xml"/></Relationships>"#
            )
            .into_bytes(),
        ),
        (
            "word/document.xml",
            format!(
                r#"<w:document xmlns:w="{W_STRICT}" w:conformance="strict"><w:body><w:p><w:r><w:t>Strict</w:t></w:r></w:p></w:body></w:document>"#
            )
            .into_bytes(),
        ),
    ]);
    let (doc, report) = import(&bytes);
    assert_eq!(texts(&doc), ["Strict"]);
    assert_eq!(report.flavour, Flavour::Strict);
}

/// A package related in one vocabulary whose document is written in the other is both.
#[test]
fn a_document_in_the_other_vocabulary_is_mixed() {
    let document = |w: &str| {
        format!(r#"<w:document xmlns:w="{w}"><w:body><w:p><w:r><w:t>Both</w:t></w:r></w:p></w:body></w:document>"#)
            .into_bytes()
    };
    let related = |r: &str| {
        format!(
            r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{r}/officeDocument" Target="word/document.xml"/></Relationships>"#
        )
        .into_bytes()
    };
    for (r, w) in [(R_STRICT, W), (R, W_STRICT)] {
        let bytes = package(&[
            ("_rels/.rels", related(r)),
            ("word/document.xml", document(w)),
        ]);
        let (doc, report) = import(&bytes);
        assert_eq!(texts(&doc), ["Both"]);
        assert_eq!(report.flavour, Flavour::Mixed, "{r} {w}");
    }
}

/// Macros are counted whether the document relates them or they only sit in the package.
#[test]
fn a_macro_project_is_counted_as_dropped() {
    let project = ("word/vbaProject.bin", "", b"not really".to_vec());
    let (_, report) = import(&docx(&p("x"), &[project]));
    assert_eq!(report.dropped.get(&Dropped::Macro), Some(&1));
    let related = (
        "word/vbaProject.bin",
        "../2006/relationships/vbaProject",
        b"not really".to_vec(),
    );
    let (_, report) = import(&docx(&p("x"), &[related]));
    assert_eq!(report.dropped.get(&Dropped::Macro), Some(&1));
    let (_, report) = import(&docx(&p("x"), &[]));
    assert_eq!(report.dropped.get(&Dropped::Macro), None);
}

/// The file on disk reads as its bytes do.
#[test]
fn a_document_on_disk_is_imported_from_its_bytes() {
    let path = std::env::temp_dir().join(format!("grind-docx-{}.docx", std::process::id()));
    std::fs::write(&path, docx(&p("On disk"), &[])).unwrap();
    let read = grind_docx::import_file(&path);
    std::fs::remove_file(&path).unwrap();
    let (doc, _) = read.expect("it imports");
    assert_eq!(texts(&doc), ["On disk"]);
}

#[test]
fn a_workbook_is_not_a_word_document_and_says_so() {
    let bytes = package(&[
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            )
            .into_bytes(),
        ),
        (
            "xl/workbook.xml",
            br#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#
                .to_vec(),
        ),
    ]);
    assert!(!grind_docx::sniff(&bytes));
    let err = grind_docx::import_bytes(&bytes).expect_err("a workbook is not a document");
    assert_matches!(err, grind_docx::Error::NotWordDocument, "{err}");
    assert!(grind_xlsx_free_sniff_is_not_needed());
}

/// The two filters' sniffs must not both claim one file; the spreadsheet half of that is
/// `grind_xlsx`'s own test, and this one is the word processor's.
fn grind_xlsx_free_sniff_is_not_needed() -> bool {
    !grind_docx::sniff(b"PK\x03\x04 not really")
}

/// Markup compatibility, once, in the walker: the fallback is read and the choice is not.
#[test]
fn the_fallback_of_an_alternation_is_read() {
    let body = r#"<w:p><mc:AlternateContent><mc:Choice Requires="w14"><w:r><w:t>choice</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>fallback</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>"#;
    let (doc, _) = import(&docx(body, &[]));
    assert_eq!(texts(&doc), ["fallback"]);
}

// ---- paragraphs and text ----

#[test]
fn whitespace_tabs_and_breaks_arrive_as_odf_spells_them() {
    let body = r#"<w:p><w:r><w:t xml:space="preserve">  two  spaces</w:t><w:tab/><w:t>tabbed</w:t><w:br/><w:t>broken</w:t></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[]));
    assert_eq!(texts(&doc), ["  two  spaces\ttabbed\nbroken"]);
}

#[test]
fn a_heading_is_a_stated_outline_level_and_its_style_is_named() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
           <w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/>
             <w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>
           <w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/></w:style>"#,
    );
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Title"/></w:pPr><w:r><w:t>Report</w:t></w:r></w:p>
           <w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Methods</w:t></w:r></w:p>{}"#,
        p("Body")
    );
    let (doc, report) = import(&docx(&body, &[s]));
    assert_eq!(
        kinds(&doc),
        [
            BlockKind::Paragraph,
            BlockKind::Heading { level: 2 },
            BlockKind::Paragraph
        ]
    );
    assert_eq!(
        doc.blocks[0].style.as_deref(),
        Some("Title"),
        "a shell draws Title by name"
    );
    assert_eq!(doc.blocks[1].style.as_deref(), Some("Heading_20_2"));
    assert_eq!(
        doc.blocks[2].style.as_deref(),
        Some("Normal"),
        "the default style"
    );
    // The named style is declared, with its parent and what it says.
    let heading = &doc.paragraph_styles["Heading_20_2"];
    assert_eq!(heading.parent.as_deref(), Some("Normal"));
    assert_eq!(heading.props.font_weight.as_deref(), Some("bold"));
    assert_eq!(heading.props.font_size.as_deref(), Some("16pt"));
    assert_eq!(report.headings, 1);
}

#[test]
fn direct_paragraph_formatting_is_an_automatic_style_under_the_named_one() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
    );
    let body = r#"<w:p><w:pPr><w:jc w:val="center"/><w:spacing w:before="240" w:after="120"/><w:ind w:left="720"/></w:pPr><w:r><w:t>Centred</w:t></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[s]));
    let style = doc.blocks[0].style.clone().expect("a style");
    let resolved =
        grind_text::paragraph::resolve(&doc.paragraph_styles, &doc.default_paragraph, Some(&style));
    assert_eq!(resolved.text_align.as_deref(), Some("center"));
    assert_eq!(resolved.margin_top.as_deref(), Some("12pt"));
    assert_eq!(resolved.margin_bottom.as_deref(), Some("6pt"));
    assert_eq!(resolved.margin_left.as_deref(), Some("36pt"));
    assert_eq!(
        doc.paragraph_styles[&style].parent.as_deref(),
        Some("Normal")
    );
}

/// Word inherits the space above and below one by one; ODF's readers take them, with contextual
/// spacing, as one (`doc/odt-format.md` §5c fact 31) — so a style or a paragraph stating part of
/// it carries the rest of what Word would inherit.
#[test]
fn space_stated_on_one_side_keeps_the_other_inherited() {
    let s = styles(
        r#"<w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after="160"/></w:pPr></w:pPrDefault></w:docDefaults>
           <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:spacing w:before="120"/></w:pPr></w:style>
           <w:style w:type="paragraph" w:styleId="List"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:pPr><w:contextualSpacing/></w:pPr></w:style>"#,
    );
    let body = r#"<w:p><w:pPr><w:pStyle w:val="List"/></w:pPr><w:r><w:t>item</w:t></w:r></w:p>
        <w:p><w:pPr><w:spacing w:after="0"/></w:pPr><w:r><w:t>tight</w:t></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[s]));
    let spacing = |text: &str| {
        let block = doc.blocks.iter().find(|b| b.text() == text).unwrap();
        let resolved = grind_text::paragraph::resolve(
            &doc.paragraph_styles,
            &doc.default_paragraph,
            block.style.as_deref(),
        );
        let contextual = resolved.contextual();
        (resolved.margin_top, resolved.margin_bottom, contextual)
    };
    assert_eq!(
        spacing("item"),
        (Some("6pt".into()), Some("8pt".into()), true)
    );
    assert_eq!(
        spacing("tight"),
        (Some("6pt".into()), Some("0pt".into()), false)
    );
}

#[test]
fn run_formatting_is_carried_character_by_character() {
    let body = r#"<w:p>
        <w:r><w:t xml:space="preserve">plain </w:t></w:r>
        <w:r><w:rPr><w:b/><w:i/></w:rPr><w:t xml:space="preserve">bold italic </w:t></w:r>
        <w:r><w:rPr><w:u w:val="single"/><w:strike/><w:color w:val="C00000"/><w:sz w:val="28"/><w:rFonts w:ascii="Arial"/><w:highlight w:val="yellow"/></w:rPr><w:t>dressed</w:t></w:r>
      </w:p>"#;
    let (doc, _) = import(&docx(body, &[]));
    let got = runs(&doc);
    assert_eq!(got[0].0, "plain ");
    assert!(got[0].1.is_plain());
    assert_eq!(got[1].1.font_weight.as_deref(), Some("bold"));
    assert_eq!(got[1].1.font_style.as_deref(), Some("italic"));
    let dressed = &got[2].1;
    assert_eq!(dressed.underline.as_deref(), Some("solid"));
    assert_eq!(dressed.line_through.as_deref(), Some("solid"));
    assert_eq!(dressed.color.as_deref(), Some("#c00000"));
    assert_eq!(dressed.font_size.as_deref(), Some("14pt"));
    assert_eq!(dressed.font_family.as_deref(), Some("Arial"));
    assert_eq!(dressed.background.as_deref(), Some("#ffff00"));
}

#[test]
fn a_character_style_stays_a_name() {
    let s = styles(
        r#"<w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/><w:rPr><w:b/></w:rPr></w:style>"#,
    );
    let body = r#"<w:p><w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>named</w:t></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[s]));
    let got = runs(&doc);
    assert_eq!(got[0].2.as_deref(), Some("Strong"));
    assert!(
        got[0].1.is_plain(),
        "a named style's look stays behind its name"
    );
}

#[test]
fn a_superscript_survives_into_the_file_a_save_writes() {
    let body = r#"<w:p><w:r><w:t>E=mc</w:t></w:r><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>2</w:t></w:r></w:p>"#;
    let (odf, _) = grind_docx::convert(&docx(body, &[])).unwrap();
    let odf = String::from_utf8(odf).unwrap();
    assert!(odf.contains(r#"style:text-position="super 58%""#), "{odf}");
    // …and an untouched save of what was read is those bytes.
    let doc = grind_text::read_bytes("x.fodt", odf.as_bytes()).unwrap();
    assert_eq!(
        grind_text::write_bytes(&doc, grind_text::Form::Flat).unwrap(),
        odf.into_bytes()
    );
}

// ---- links, bookmarks, fields ----

#[test]
fn hyperlinks_external_and_internal() {
    let body = r#"<w:p><w:bookmarkStart w:id="0" w:name="intro"/><w:r><w:t>Intro</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>
        <w:p><w:hyperlink r:id="rId1"><w:r><w:t>site</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> and </w:t></w:r><w:hyperlink w:anchor="intro"><w:r><w:t>back</w:t></w:r></w:hyperlink></w:p>"#;
    let bytes = package(&[
        (
            "_rels/.rels",
            format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#).into_bytes(),
        ),
        (
            "word/document.xml",
            format!(r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}</w:body></w:document>"#).into_bytes(),
        ),
        (
            "word/_rels/document.xml.rels",
            format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/hyperlink" Target="https://example.invalid/" TargetMode="External"/></Relationships>"#).into_bytes(),
        ),
    ]);
    let (doc, _) = import(&bytes);
    let got = runs(&doc);
    let href = |t: &str| got.iter().find(|r| r.0 == t).and_then(|r| r.3.clone());
    assert_eq!(href("site").as_deref(), Some("https://example.invalid/"));
    assert_eq!(href("back").as_deref(), Some("#intro"));
    assert_eq!(href(" and "), None);
    assert!(doc.bookmarks.contains_key("intro"));
}

#[test]
fn a_hidden_bookmark_is_kept_only_where_something_points_at_it() {
    let body = r#"<w:p><w:bookmarkStart w:id="0" w:name="_GoBack"/><w:bookmarkStart w:id="1" w:name="_Toc1"/><w:r><w:t>Head</w:t></w:r></w:p>
        <w:p><w:hyperlink w:anchor="_Toc1"><w:r><w:t>see</w:t></w:r></w:hyperlink></w:p>"#;
    let (doc, _) = import(&docx(body, &[]));
    assert!(doc.bookmarks.contains_key("_Toc1"));
    assert!(!doc.bookmarks.contains_key("_GoBack"));
}

#[test]
fn a_field_shows_its_result_and_a_page_number_is_a_field() {
    let body = r#"<w:p>
        <w:r><w:t xml:space="preserve">Dated </w:t></w:r>
        <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> DATE \@ "d MMMM yyyy" </w:instrText></w:r>
        <w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>5 October 2026</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
      </w:p>
      <w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>7</w:t></w:r></w:fldSimple></w:p>"#;
    let bytes = docx(body, &[]);
    let (doc, report) = import(&bytes);
    assert_eq!(texts(&doc)[0], "Dated 5 October 2026");
    assert_eq!(
        report.dropped.get(&Dropped::Field),
        Some(&1),
        "DATE no longer updates"
    );
    let (odf, _) = grind_docx::convert(&bytes).unwrap();
    let odf = String::from_utf8(odf).unwrap();
    assert!(odf.contains("<text:page-number"), "PAGE is a page number");
    assert!(!odf.contains(">7<"), "and its cached text is not");
}

#[test]
fn a_field_instruction_spanning_paragraphs_does_not_leave_them_behind() {
    let body = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> IF "a" = "" "" "shown</w:instrText></w:r></w:p>
        <w:p><w:r><w:instrText>" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>shown</w:t></w:r></w:p>
        <w:p><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[]));
    assert_eq!(texts(&doc), ["shown", ""]);
}

#[test]
fn a_tracked_change_stays_a_tracked_change() {
    let body = r#"<w:p><w:r><w:t xml:space="preserve">keep </w:t></w:r>
        <w:ins w:id="1" w:author="a"><w:r><w:t xml:space="preserve">added </w:t></w:r></w:ins>
        <w:del w:id="2" w:author="a"><w:r><w:delText>gone </w:delText></w:r></w:del>
        <w:r><w:t>end</w:t></w:r></w:p>"#;
    let bytes = docx(body, &[]);
    let (doc, report) = import(&bytes);
    assert_eq!(texts(&doc), ["keep added end"]);
    assert!(report.lossless(), "{:?}", report.dropped);
    assert_eq!(report.changes, 2);
    // And they are still tracked changes, ODF's own: the insertion between two marks, the
    // deletion's text in its change.
    let odf = String::from_utf8(grind_docx::convert(&bytes).unwrap().0).unwrap();
    assert!(odf.contains(r#"<text:change-start text:change-id="ct0"/>added <text:change-end text:change-id="ct0"/>"#), "{odf}");
    assert!(
        odf.contains("<text:deletion><office:change-info><dc:creator>a</dc:creator>"),
        "{odf}"
    );
    assert!(
        odf.contains("<text:p>gone <text:s/></text:p>") || odf.contains("<text:p>gone </text:p>"),
        "{odf}"
    );
}

#[test]
fn a_content_control_is_read_through() {
    let body = r#"<w:sdt><w:sdtPr><w:alias w:val="Block"/></w:sdtPr><w:sdtContent>
        <w:p><w:sdt><w:sdtPr><w:dropDownList/></w:sdtPr><w:sdtContent><w:r><w:t>Choice</w:t></w:r></w:sdtContent></w:sdt></w:p>
      </w:sdtContent></w:sdt>"#;
    let (doc, report) = import(&docx(body, &[]));
    assert_eq!(texts(&doc), ["Choice"]);
    assert_eq!(
        report.dropped.get(&Dropped::ContentControl),
        Some(&1),
        "only the drop-down"
    );
}

/// A repeating section wraps its items' rows in content controls inside content controls.
#[test]
fn rows_and_cells_inside_nested_content_controls_are_read() {
    let body = r"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>head</w:t></w:r></w:p></w:tc></w:tr>
        <w:sdt><w:sdtPr><w15:repeatingSection/></w:sdtPr><w:sdtContent>
          <w:sdt><w:sdtPr><w15:repeatingSectionItem/></w:sdtPr><w:sdtContent>
            <w:tr><w:sdt><w:sdtContent><w:sdt><w:sdtContent>
              <w:tc><w:p><w:r><w:t>item</w:t></w:r></w:p></w:tc>
            </w:sdtContent></w:sdt></w:sdtContent></w:sdt></w:tr>
          </w:sdtContent></w:sdt>
        </w:sdtContent></w:sdt></w:tbl>";
    let body = body.replace(
        "<w:tbl>",
        r#"<w:tbl xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml">"#,
    );
    let (doc, _) = import(&docx(&body, &[]));
    let cells: Vec<_> = doc
        .blocks
        .iter()
        .filter_map(|b| Some(((b.cell.as_ref()?.row, b.cell.as_ref()?.column), b.text())))
        .collect();
    assert_eq!(cells, [((0, 0), "head".into()), ((1, 0), "item".into())]);
}

// ---- lists ----

fn numbering() -> (&'static str, &'static str, Vec<u8>) {
    (
        "word/numbering.xml",
        "numbering",
        format!(
            r#"<w:numbering xmlns:w="{W}">
                 <w:abstractNum w:abstractNumId="0">
                   <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
                   <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl>
                 </w:abstractNum>
                 <w:abstractNum w:abstractNumId="1">
                   <w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="&#xF0B7;"/><w:rPr><w:rFonts w:ascii="Symbol"/></w:rPr></w:lvl>
                 </w:abstractNum>
                 <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
                 <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
               </w:numbering>"#
        )
        .into_bytes(),
    )
}

fn item(num: u32, level: u32, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
    )
}

/// A level stating no tab of its own sends the text after its label to the paragraph's own
/// indent, Word's hanging indent: a paragraph moving its level's indent from 720 to 426 twips
/// starts its text at 426, as the oracle's import does by writing no tab stop for the level
/// (`doc/docx-format.md` §4).
#[test]
fn a_level_with_no_tab_leaves_the_text_at_the_paragraphs_indent() {
    let body = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr><w:ind w:left="426" w:hanging="360"/></w:pPr><w:r><w:t>moved</w:t></w:r></w:p>"#;
    let (odf, _) = grind_docx::convert(&docx(body, &[numbering()])).unwrap();
    let odf = String::from_utf8(odf).unwrap();
    assert!(!odf.contains("text:list-tab-stop-position"), "{odf}");
    assert!(odf.contains(r#"fo:margin-left="21.3pt""#), "{odf}");
}

#[test]
fn numbered_items_are_list_items_at_their_depth() {
    let body = [
        item(1, 0, "one"),
        item(1, 1, "one a"),
        item(1, 0, "two"),
        p("between"),
        item(1, 0, "three"),
        item(2, 0, "bullet"),
    ]
    .concat();
    let bytes = docx(&body, &[numbering()]);
    let (doc, report) = import(&bytes);
    assert_eq!(
        kinds(&doc),
        [
            BlockKind::number(1),
            BlockKind::number(2),
            BlockKind::number(1),
            BlockKind::Paragraph,
            BlockKind::number(1),
            BlockKind::bullet(1),
        ]
    );
    assert_eq!(report.list_items, 5);
    // The file says *how* each is numbered, and that "three" continues from "two".
    let (odf, _) = grind_docx::convert(&bytes).unwrap();
    let odf = String::from_utf8(odf).unwrap();
    assert!(
        odf.contains(r#"style:num-format="1" style:num-suffix=".""#),
        "{odf}"
    );
    assert!(odf.contains(r#"style:num-format="a" style:num-suffix=")""#));
    assert!(
        odf.contains(r#"text:bullet-char="•""#),
        "Symbol's bullet, as a bullet"
    );
    assert!(odf.contains(r#"text:continue-list="list1""#));
}

#[test]
fn numbering_from_a_style_makes_a_list_item_too() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:styleId="ListBullet"><w:name w:val="List Bullet"/>
             <w:pPr><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr></w:style>"#,
    );
    let body =
        r#"<w:p><w:pPr><w:pStyle w:val="ListBullet"/></w:pPr><w:r><w:t>styled</w:t></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[s, numbering()]));
    assert_eq!(kinds(&doc), [BlockKind::bullet(1)]);
}

/// `doc/docx-format.md` §3.7: autospacing is not given between two items of the same list, and
/// is above the first, below the last, and round a paragraph that is no item.
#[test]
fn autospacing_stops_between_items_of_one_list() {
    let auto = |num: Option<u32>, text: &str| {
        let numbered = num.map_or_default(|num| {
            format!(r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{num}"/></w:numPr>"#)
        });
        format!(
            r#"<w:p><w:pPr>{numbered}<w:spacing w:beforeAutospacing="1" w:afterAutospacing="1"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let body = [
        auto(Some(2), "one"),
        auto(Some(2), "two"),
        auto(Some(2), "three"),
        auto(None, "plain"),
        auto(Some(1), "other"),
    ]
    .concat();
    let (fodt, _) = grind_docx::convert(&docx(&body, &[numbering()])).expect("a document");
    let fodt = String::from_utf8(fodt).unwrap();
    let spacing = |text: &str| {
        let at = fodt.find(&format!(">{text}</text:p>")).expect(text);
        let open = fodt[..at].rfind("text:style-name=\"").expect("a style") + 17;
        let name = &fodt[open..open + fodt[open..].find('"').unwrap()];
        let declared = fodt
            .find(&format!(r#"<style:style style:name="{name}""#))
            .expect(name);
        let props = &fodt[declared..declared + fodt[declared..].find("/>").unwrap()];
        let margin = |key: &str| {
            let from = props.find(&format!("{key}=\"")).expect(key) + key.len() + 2;
            props[from..from + props[from..].find('"').unwrap()].to_owned()
        };
        (margin("fo:margin-top"), margin("fo:margin-bottom"))
    };
    let pair = |top: &str, bottom: &str| (top.to_owned(), bottom.to_owned());
    assert_eq!(spacing("one"), pair("14pt", "0pt"));
    assert_eq!(spacing("two"), pair("0pt", "0pt"));
    assert_eq!(spacing("three"), pair("0pt", "14pt"));
    assert_eq!(spacing("plain"), pair("14pt", "14pt"));
    assert_eq!(spacing("other"), pair("14pt", "14pt"));
}

// ---- tables ----

#[test]
fn a_table_with_a_horizontal_and_a_vertical_merge() {
    let body = r#"<w:tbl><w:tblPr><w:tblBorders><w:insideH w:val="single" w:sz="4"/></w:tblBorders></w:tblPr>
        <w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>
        <w:tr><w:trPr><w:tblHeader/></w:trPr>
          <w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>wide</w:t></w:r></w:p></w:tc>
          <w:tc><w:tcPr><w:vMerge w:val="restart"/><w:shd w:val="clear" w:fill="FFFF00"/></w:tcPr><w:p><w:r><w:t>tall</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:trPr><w:cantSplit/></w:trPr>
          <w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc>
          <w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p><w:p><w:r><w:t>b2</w:t></w:r></w:p></w:tc>
          <w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr>
      </w:tbl>"#;
    let (doc, report) = import(&docx(body, &[]));
    assert_eq!(report.tables, 1);
    // The table, and the paragraph every document ends in after one.
    assert!(
        doc.blocks
            .last()
            .is_some_and(|b| b.cell.is_none() && b.is_empty())
    );
    let cells: Vec<_> = doc
        .blocks
        .iter()
        .filter_map(|b| {
            let c = b.cell.as_ref()?;
            Some((b.text(), c.row, c.column, c.columns_spanned, c.rows_spanned))
        })
        .collect();
    assert_eq!(
        cells,
        [
            ("wide".into(), 0, 0, 2, 1),
            ("tall".into(), 0, 2, 1, 2),
            ("a".into(), 1, 0, 1, 1),
            ("b".into(), 1, 1, 1, 1),
            ("b2".into(), 1, 1, 1, 1),
        ]
    );
    let look = &doc.table_looks["Table1"];
    assert_eq!(look.columns.len(), 3);
    assert!(look.header_rows.contains(&0), "a repeated header row");
    assert_eq!(look.kept_rows, [1].into(), "a row Word may not split");
    assert_eq!(
        look.cell(0, 2).and_then(|c| c.background.as_deref()),
        Some("#ffff00")
    );
}

/// `doc/docx-format.md` §6.4: a table style's spacing reaches its cells' paragraphs, under their
/// own style chain — a style restating the defaults' value included — and over the defaults.
#[test]
fn a_table_styles_spacing_is_under_the_paragraph_styles() {
    let s = styles(
        r#"<w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:after="200" w:line="276" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>
           <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
           <w:style w:type="paragraph" w:styleId="Same"><w:name w:val="Same"/><w:pPr><w:spacing w:after="200"/></w:pPr></w:style>
           <w:style w:type="table" w:styleId="Grid"><w:name w:val="Grid"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:style>"#,
    );
    let body = r#"<w:tbl><w:tblPr><w:tblStyle w:val="Grid"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/></w:tblGrid>
        <w:tr><w:tc><w:p><w:r><w:t>plain</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:pPr><w:pStyle w:val="Same"/></w:pPr><w:r><w:t>same</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        <w:p><w:r><w:t>after</w:t></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[s]));
    let spacing = |text: &str| {
        let block = doc.blocks.iter().find(|b| b.text() == text).unwrap();
        let resolved = grind_text::paragraph::resolve(
            &doc.paragraph_styles,
            &doc.default_paragraph,
            block.style.as_deref(),
        );
        (resolved.margin_bottom, resolved.line_height)
    };
    assert_eq!(spacing("plain"), (Some("0pt".into()), Some("100%".into())));
    assert_eq!(spacing("same"), (Some("10pt".into()), Some("100%".into())));
    assert_eq!(spacing("after"), (Some("10pt".into()), Some("115%".into())));
}

// ---- pages, marginals, notes, pictures ----

#[test]
fn the_first_sections_page_and_its_header_and_footer() {
    let header = (
        "word/header1.xml",
        "header",
        format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Letterhead</w:t></w:r></w:p></w:hdr>"#)
            .into_bytes(),
    );
    let footer = (
        "word/footer1.xml",
        "footer",
        format!(
            r#"<w:ftr xmlns:w="{W}"><w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:ftr>"#
        )
        .into_bytes(),
    );
    let body = format!(
        r#"{}<w:sectPr><w:headerReference w:type="default" r:id="rId1"/><w:footerReference w:type="default" r:id="rId2"/>
             <w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417" w:right="1134" w:bottom="1134" w:left="1417" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>"#,
        p("Body")
    );
    let (doc, _) = import(&docx(&body, &[header, footer]));
    let page = doc.page.expect("a page");
    assert!((page.width - 210.0).abs() < 0.1, "A4 wide: {}", page.width);
    assert!(
        (page.height - 297.0).abs() < 0.1,
        "A4 high: {}",
        page.height
    );
    let header = doc.header.expect("a header");
    assert_eq!(header.paragraphs[0].text(1, 1), "Letterhead");
    let footer = doc.footer.expect("a footer");
    assert_eq!(
        footer.paragraphs[0].text(3, 9),
        "Page 3",
        "the page's own number"
    );
}

/// `doc/docx-format.md` §5.5: a page border keeps the text where its margins put it. From the
/// page, the margin is the border's space and the padding the rest; from the text, the padding
/// is the space and the margin the rest — measured to the header where there is one.
#[test]
fn a_page_border_sits_in_the_margin() {
    let header = || {
        (
            "word/header1.xml",
            "header",
            format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Head</w:t></w:r></w:p></w:hdr>"#)
                .into_bytes(),
        )
    };
    let mm = |points: f64| points * 25.4 / 72.0;
    // Each case: offsetFrom, a header, and top's and left's (margin, padding) in points.
    for (from, with_header, top, left) in [
        ("page", false, (24.0, 47.0), (24.0, 47.0)),
        ("page", true, (24.0, 10.4), (24.0, 47.0)),
        ("text", false, (67.0, 4.0), (63.0, 8.0)),
        ("text", true, (30.4, 4.0), (63.0, 8.0)),
    ] {
        let reference = if with_header {
            r#"<w:headerReference w:type="default" r:id="rId1"/>"#
        } else {
            ""
        };
        let border = |side: &str, space: u32| {
            format!(r#"<w:{side} w:val="single" w:sz="8" w:space="{space}" w:color="000000"/>"#)
        };
        let body = format!(
            r#"{}<w:sectPr>{reference}<w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/><w:pgBorders w:offsetFrom="{from}">{}{}{}{}</w:pgBorders></w:sectPr>"#,
            p("Body"),
            border("top", if from == "page" { 24 } else { 4 }),
            border("left", if from == "page" { 24 } else { 8 }),
            border("bottom", if from == "page" { 24 } else { 12 }),
            border("right", if from == "page" { 24 } else { 16 }),
        );
        let parts = if with_header { vec![header()] } else { vec![] };
        let (doc, _) = import(&docx(&body, &parts));
        let page = doc.page.expect("a page");
        let master = doc.masters.values().next().expect("a master page");
        let frame = master.frame.as_ref().expect("a frame");
        let case = format!("{from}, header {with_header}");
        let near = |got: f64, want: f64, what: &str| {
            assert!(
                (got - mm(want)).abs() < 0.01,
                "{case}, {what}: {got} mm against {want} pt"
            );
        };
        near(page.top, top.0, "top margin");
        near(frame.padding[0], top.1, "top padding");
        near(page.left, left.0, "left margin");
        near(frame.padding[3], left.1, "left padding");
        assert_eq!(
            frame.border[0].as_deref(),
            Some("1pt solid #000000"),
            "{case}"
        );
    }
}

/// ECMA-376 §17.10.5: a first section with a title page and no first-page header or footer of
/// its own starts with blank ones, not its running ones — so does an even page under
/// `w:evenAndOddHeaders`.
#[test]
fn a_title_page_without_its_own_header_is_blank() {
    let header = (
        "word/header1.xml",
        "header",
        format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Running</w:t></w:r></w:p></w:hdr>"#)
            .into_bytes(),
    );
    let footer = (
        "word/footer1.xml",
        "footer",
        format!(r#"<w:ftr xmlns:w="{W}"><w:p><w:r><w:t>Foot</w:t></w:r></w:p></w:ftr>"#)
            .into_bytes(),
    );
    let settings = (
        "word/settings.xml",
        "settings",
        format!(r#"<w:settings xmlns:w="{W}"><w:evenAndOddHeaders/></w:settings>"#).into_bytes(),
    );
    let body = format!(
        r#"{}<w:sectPr><w:headerReference w:type="default" r:id="rId1"/><w:footerReference w:type="default" r:id="rId2"/><w:titlePg/></w:sectPr>"#,
        p("Title")
    );
    let (doc, _) = import(&docx(&body, &[header, footer, settings]));
    let master = &doc.masters[doc.rest_master.as_deref().expect("a master")];
    let text = |m: &Option<grind_text::marginal::Marginal>| {
        m.as_ref().map(|m| {
            m.paragraphs
                .iter()
                .map(|p| p.text(1, 1))
                .collect::<String>()
        })
    };
    assert_eq!(text(&master.header).as_deref(), Some("Running"));
    let (first_header, first_footer) = master.first.as_ref().expect("a first page");
    assert_eq!(text(first_header).as_deref(), Some(""), "a blank header");
    // One empty line tall, as the oracle sets it: a one-line header's room.
    assert_eq!(first_header.as_ref().map(|h| h.paragraphs.len()), Some(1));
    assert_eq!(text(first_footer).as_deref(), Some(""), "a blank footer");
    let (left_header, left_footer) = master.left.as_ref().expect("an even page");
    assert_eq!(text(left_header).as_deref(), Some(""));
    assert_eq!(text(left_footer).as_deref(), Some(""));
}

/// ECMA-376 §17.6.12: `w:pgNumType w:start` numbers a section's pages from that number — on
/// the section's first block, where its page starts.
#[test]
fn a_section_numbers_its_pages_from_its_start() {
    let body = format!(
        r#"{}<w:p><w:pPr><w:sectPr><w:pgNumType w:start="0"/></w:sectPr></w:pPr><w:r><w:t>Cover</w:t></w:r></w:p>{}{}<w:sectPr><w:pgNumType w:start="7"/></w:sectPr>"#,
        p("Title"),
        p("Text"),
        p("More")
    );
    let bytes = docx(&body, &[]);
    let (doc, _) = import(&bytes);
    let numbered: Vec<(String, String)> = doc
        .blocks
        .iter()
        .filter_map(|b| {
            let props = &doc.paragraph_styles.get(b.style.as_deref()?)?.props;
            Some((b.text(), props.page_number.clone()?))
        })
        .collect();
    let (odf, _) = grind_docx::convert(&bytes).unwrap();
    let odf = String::from_utf8(odf).unwrap();
    assert_eq!(
        numbered,
        [
            ("Title".to_owned(), "0".to_owned()),
            ("Text".to_owned(), "7".to_owned())
        ],
        "{odf}"
    );
}

/// ECMA-376 §17.6.12: `w:pgNumType w:fmt` writes a section's page numbers so — upper-case
/// Roman for the front matter, then Arabic — each on its own master page, as the oracle does.
#[test]
fn a_section_writes_its_page_numbers_in_its_format() {
    let body = format!(
        r#"{}<w:p><w:pPr><w:sectPr><w:pgNumType w:fmt="upperRoman" w:start="1"/></w:sectPr></w:pPr></w:p>{}<w:sectPr><w:pgNumType w:start="1"/></w:sectPr>"#,
        p("Abstract"),
        p("Chapter")
    );
    let (doc, _) = import(&docx(&body, &[]));
    let mut formats: Vec<Option<&str>> = doc
        .masters
        .values()
        .map(|master| master.number_format.as_deref())
        .collect();
    formats.sort_unstable();
    assert_eq!(formats, [None, Some("I")]);
}

/// Decimal stated and decimal by default are one page: a continuous section between them
/// starts no new one.
#[test]
fn a_stated_decimal_is_the_default_page_numbering() {
    let body = format!(
        r#"{}<w:p><w:pPr><w:sectPr><w:pgNumType w:fmt="decimal"/></w:sectPr></w:pPr></w:p>{}<w:sectPr><w:type w:val="continuous"/></w:sectPr>"#,
        p("One"),
        p("Two")
    );
    let (doc, _) = import(&docx(&body, &[]));
    assert_eq!(doc.masters.len(), 1, "{:?}", doc.masters.keys());
}

#[test]
fn a_footnote_is_set_where_it_is_cited() {
    let notes = (
        "word/footnotes.xml",
        "footnotes",
        format!(
            r#"<w:footnotes xmlns:w="{W}">
                 <w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
                 <w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> The source.</w:t></w:r></w:p></w:footnote>
                 <w:footnote w:type="normal" w:id="2"><w:p><w:r><w:t>Another.</w:t></w:r></w:p></w:footnote>
               </w:footnotes>"#
        )
        .into_bytes(),
    );
    let body = r#"<w:p><w:r><w:t>Claim</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:t>.</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p>"#;
    let (doc, report) = import(&docx(body, &[notes]));
    assert_eq!(report.notes, 2);
    let notes: Vec<_> = doc.notes().collect();
    assert_eq!(notes.len(), 2, "a note stated normal is one");
    let (at, note) = notes[0];
    assert_eq!(note.citation, "1");
    assert_eq!(at.offset, 5);
    assert_eq!(
        note.paragraphs[0].text(1, 1),
        "The source.",
        "no separator, no leading space"
    );
}

/// Endnotes count in lower-case Roman unless the settings say otherwise.
#[test]
fn notes_count_in_the_format_the_settings_state() {
    let notes = || {
        (
            "word/endnotes.xml",
            "endnotes",
            format!(
                r#"<w:endnotes xmlns:w="{W}">
                     <w:endnote w:id="1"><w:p><w:r><w:t>one</w:t></w:r></w:p></w:endnote>
                     <w:endnote w:id="2"><w:p><w:r><w:t>two</w:t></w:r></w:p></w:endnote>
                   </w:endnotes>"#
            )
            .into_bytes(),
        )
    };
    let settings = (
        "word/settings.xml",
        "settings",
        format!(
            r#"<w:settings xmlns:w="{W}"><w:endnotePr><w:numFmt w:val="decimal"/></w:endnotePr></w:settings>"#
        )
        .into_bytes(),
    );
    let body = r#"<w:p><w:r><w:endnoteReference w:id="1"/></w:r><w:r><w:endnoteReference w:id="2"/></w:r></w:p>"#;
    let citations =
        |doc: &Document| -> Vec<String> { doc.notes().map(|(_, n)| n.citation.clone()).collect() };
    let (plain, _) = import(&docx(body, &[notes()]));
    assert_eq!(citations(&plain), ["i", "ii"]);
    let (stated, _) = import(&docx(body, &[notes(), settings]));
    assert_eq!(citations(&stated), ["1", "2"]);

    let footnotes = (
        "word/footnotes.xml",
        "footnotes",
        format!(
            r#"<w:footnotes xmlns:w="{W}"><w:footnote w:id="1"><w:p><w:r><w:t>one</w:t></w:r></w:p></w:footnote></w:footnotes>"#
        )
        .into_bytes(),
    );
    let settings = (
        "word/settings.xml",
        "settings",
        format!(
            r#"<w:settings xmlns:w="{W}"><w:footnotePr><w:numFmt w:val="lowerRoman"/></w:footnotePr></w:settings>"#
        )
        .into_bytes(),
    );
    let body = r#"<w:p><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#;
    let (plain, _) = import(&docx(body, std::slice::from_ref(&footnotes)));
    assert_eq!(citations(&plain), ["1"]);
    let (stated, _) = import(&docx(body, &[footnotes, settings]));
    assert_eq!(citations(&stated), ["i"]);
}

/// `doc/docx-format.md` §2.9: a document with an endnote sets them after its text, as Word does;
/// one with none says nothing about it.
#[test]
fn endnotes_follow_the_text_as_word_sets_them() {
    let notes = (
        "word/endnotes.xml",
        "endnotes",
        format!(
            r#"<w:endnotes xmlns:w="{W}"><w:endnote w:id="1"><w:p><w:r><w:t>one</w:t></w:r></w:p></w:endnote></w:endnotes>"#
        )
        .into_bytes(),
    );
    let cited = r#"<w:p><w:r><w:t>text</w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r></w:p>"#;
    let (fodt, _) = grind_docx::convert(&docx(cited, &[notes])).expect("a document");
    let app = grind_text::App::new();
    app.open_bytes("end.fodt", &fodt).unwrap();
    assert!(app.note_look().continuous);
    let (plain, _) = grind_docx::convert(&docx("<w:p/>", &[])).expect("a document");
    assert!(!String::from_utf8_lossy(&plain).contains("ContinuousEndnotes"));
}

#[test]
fn a_page_break_starts_a_paragraph_on_a_new_page() {
    let body = r#"<w:p><w:r><w:t>before</w:t><w:br w:type="page"/><w:t>after</w:t></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[]));
    assert_eq!(texts(&doc), ["before", "after"]);
    let style = doc.blocks[1].style.clone();
    let resolved = grind_text::paragraph::resolve(
        &doc.paragraph_styles,
        &doc.default_paragraph,
        style.as_deref(),
    );
    assert_eq!(resolved.break_before.as_deref(), Some("page"));
}

/// A one-pixel PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

#[test]
fn an_inline_picture_is_a_picture_at_its_size() {
    let body = r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/>
        <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rId1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>
      </wp:inline></w:drawing></w:r></w:p>"#;
    let media = ("word/media/image1.png", "image", PNG.to_vec());
    let (doc, report) = import(&docx(body, &[media]));
    assert_eq!(report.images, 1);
    let image = doc.blocks[0]
        .runs
        .iter()
        .find_map(|r| match r {
            Run::Image {
                mime,
                data,
                width,
                height,
                anchor,
                ..
            } => Some((
                mime.clone(),
                data.clone(),
                width.clone(),
                height.clone(),
                anchor.clone(),
            )),
            _ => None,
        })
        .expect("a picture");
    assert_eq!(image.0, "image/png");
    assert_eq!(image.1, PNG);
    assert_eq!(image.2.as_deref(), Some("72pt"));
    assert_eq!(image.3.as_deref(), Some("36pt"));
    assert_eq!(image.4.as_deref(), Some("as-char"));
}

/// `doc/docx-format.md` §7: a `wrapNone` picture floats where Word puts it, and a cropped one
/// is cut, as grind-text reads the result; a picture the text wraps round stays in the line.
#[test]
fn a_floating_picture_keeps_its_place_and_a_cropped_one_its_cut() {
    let graphic = |src: &str| {
        format!(
            r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rId1"/>{src}</pic:blipFill></pic:pic></a:graphicData></a:graphic>"#
        )
    };
    let paragraph = |drawing: String| {
        format!(
            r"<w:p><w:r><w:drawing>{drawing}</w:drawing></w:r><w:r><w:t>words</w:t></w:r></w:p>"
        )
    };
    let anchored = |wrap: &str| {
        paragraph(format!(
            r#"<wp:anchor><wp:positionH relativeFrom="margin"><wp:posOffset>360000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:align>bottom</wp:align></wp:positionV><wp:extent cx="720000" cy="360000"/>{wrap}{}</wp:anchor>"#,
            graphic("")
        ))
    };
    let cropped = paragraph(format!(
        r#"<wp:inline><wp:extent cx="720000" cy="360000"/>{}</wp:inline>"#,
        graphic(r#"<a:srcRect l="25000" t="10%"/>"#)
    ));
    let body = [
        anchored("<wp:wrapNone/>"),
        anchored("<wp:wrapSquare/>"),
        cropped,
    ]
    .concat();
    let media = ("word/media/image1.png", "image", PNG.to_vec());
    let (fodt, report) = grind_docx::convert(&docx(&body, &[media])).expect("a document");
    assert_eq!(
        report.dropped.get(&Dropped::FloatingPosition),
        Some(&1),
        "the wrapped one"
    );
    let app = grind_text::App::new();
    app.open_bytes("floats.fodt", &fodt).unwrap();
    let viewport = app.get_viewport(0..app.block_count());
    let image = |index: usize| {
        viewport.get(index).expect("a block").runs[0]
            .image
            .clone()
            .expect("a picture")
    };
    let floating = image(0).floating.expect("it floats");
    assert_eq!(floating.across.0, "from-left");
    assert_eq!(floating.across.1, "paragraph");
    let offset = floating
        .across
        .2
        .as_deref()
        .and_then(grind_core::style::length_mm);
    assert!(
        offset.is_some_and(|mm| (mm - 10.0).abs() < 0.01),
        "{offset:?}"
    );
    assert_eq!(floating.down, ("bottom".into(), "page".into(), None));
    assert_eq!(
        image(1).floating,
        None,
        "the text wraps round it: in the line"
    );
    let crop = image(2).crop.expect("it is cut");
    let [top, right, bottom, left] = crop.fractions(PNG).expect("its own size");
    assert!(
        (top - 0.1).abs() < 1e-4 && (left - 0.25).abs() < 1e-4,
        "{crop:?}"
    );
    assert!(right.abs() < 1e-9 && bottom.abs() < 1e-9);
}

/// A text box's story follows the paragraph that anchors it — from the VML fallback Word
/// writes beside the DrawingML choice, read once.
#[test]
fn a_text_boxs_text_follows_its_anchor() {
    let body = r#"<w:p><w:r><w:t>Anchor</w:t></w:r><w:r><mc:AlternateContent>
        <mc:Choice Requires="wps"><w:drawing><wp:anchor/></w:drawing></mc:Choice>
        <mc:Fallback><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" style="position:absolute;width:100pt;height:50pt"><v:textbox><w:txbxContent>
          <w:p><w:r><w:t>Boxed</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback>
      </mc:AlternateContent></w:r></w:p><w:p><w:r><w:t>After</w:t></w:r></w:p>"#;
    let (doc, report) = import(&docx(body, &[]));
    assert_eq!(texts(&doc), ["Anchor", "Boxed", "After"]);
    assert_eq!(report.dropped.get(&Dropped::TextBox), Some(&1));
    assert!(!report.dropped.contains_key(&Dropped::Drawing));
}

#[test]
fn a_shape_with_no_picture_is_counted_not_invented() {
    let body = r#"<w:p><w:r><w:drawing><wp:anchor><wp:extent cx="1" cy="1"/><a:graphic><a:graphicData uri="x"/></a:graphic></wp:anchor></w:drawing></w:r></w:p>"#;
    let (doc, report) = import(&docx(body, &[]));
    assert_eq!(texts(&doc), [""]);
    assert_eq!(report.dropped.get(&Dropped::Drawing), Some(&1));
}

// ---- tolerance ----

#[test]
fn damage_part_way_through_keeps_what_came_before() {
    let bytes = package(&[
        (
            "_rels/.rels",
            format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#).into_bytes(),
        ),
        (
            "word/document.xml",
            format!(r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>kept</w:t></w:r></w:p><w:p><w:r><w:t>broken</w:x></w:r></w:p></w:body></w:document>"#).into_bytes(),
        ),
    ]);
    let (doc, report) = import(&bytes);
    assert_eq!(texts(&doc), ["kept"]);
    assert_eq!(report.dropped.get(&Dropped::Damaged), Some(&1));
}

/// A note, a comment and a header are read as far as they go too, and each damage counts.
#[test]
fn damage_in_a_note_a_comment_or_a_header_is_counted() {
    let part = |root: &str, inner: &str| {
        format!(
            r#"<w:{root} xmlns:w="{W}">{inner}<w:p><w:r><w:t>kept</w:t></w:r></w:p><w:p></w:x></w:{root}>"#
        )
        .into_bytes()
    };
    let body = r#"<w:p><w:r><w:t>Body</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>
        <w:sectPr><w:headerReference w:type="default" r:id="rId3"/></w:sectPr>"#;
    let bytes = docx(
        body,
        &[
            (
                "word/footnotes.xml",
                "footnotes",
                part("footnotes", r#"<w:footnote w:id="1">"#),
            ),
            (
                "word/comments.xml",
                "comments",
                part("comments", r#"<w:comment w:id="1">"#),
            ),
            ("word/header1.xml", "header", part("hdr", "")),
        ],
    );
    let (odf, report) = grind_docx::convert(&bytes).unwrap();
    assert_eq!(report.dropped.get(&Dropped::Damaged), Some(&3));
    let odf = String::from_utf8(odf).unwrap();
    assert_eq!(
        odf.matches("kept").count(),
        2,
        "the footnote and the header: {odf}"
    );
}

#[test]
fn a_relationship_out_of_the_package_reaches_nothing() {
    let body = r#"<w:p><w:r><w:drawing><wp:inline><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="rId1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
    let media = ("../../etc/passwd", "image", b"root".to_vec());
    let (doc, report) = import(&docx(body, &[media]));
    assert_eq!(texts(&doc), [""]);
    assert_eq!(report.images, 0);
}

/// Numbered headings — `1 Introduction`, `1.1 Scope` — are Word's list numbering on a heading
/// style; they become ODF's outline numbering, which numbers headings by level, and a heading
/// Word left unnumbered at a numbered level stays so.
#[test]
fn numbered_headings_become_the_outline_numbering() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/>
             <w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
           <w:style w:type="paragraph" w:styleId="H2"><w:name w:val="heading 2"/>
             <w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="1"/></w:pPr></w:style>"#,
    );
    let body = r#"<w:p><w:pPr><w:pStyle w:val="H1"/></w:pPr><w:r><w:t>Introduction</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="H2"/></w:pPr><w:r><w:t>Scope</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="H1"/><w:numPr><w:numId w:val="0"/></w:numPr></w:pPr><w:r><w:t>Appendix</w:t></w:r></w:p>"#;
    let bytes = docx(body, &[s, numbering()]);
    let (doc, report) = import(&bytes);
    assert_eq!(
        kinds(&doc),
        [
            BlockKind::Heading { level: 1 },
            BlockKind::Heading { level: 2 },
            BlockKind::Heading { level: 1 }
        ]
    );
    assert!(report.dropped.is_empty(), "{:?}", report.dropped);
    let (odf, _) = grind_docx::convert(&bytes).unwrap();
    let odf = String::from_utf8(odf).unwrap();
    assert!(odf.contains(r#"<text:outline-level-style text:level="1" style:num-format="1" style:num-suffix="."><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-18pt" fo:margin-left="36pt"/>"#), "{odf}");
    assert!(
        odf.contains(r#"text:outline-level="1" text:is-list-header="true">Appendix"#),
        "{odf}"
    );
}

/// A heading numbered by a list that is not the outline's — Word's numbered paragraphs, on a
/// style based on a heading style — is written inside that list, which numbers it, as
/// LibreOffice writes it; it stays a heading.
#[test]
fn a_heading_another_list_numbers_is_numbered_by_that_list() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:styleId="Numbered"><w:name w:val="Numbered"/>
             <w:pPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="1"/></w:numPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#,
    );
    let body = r#"<w:p><w:pPr><w:pStyle w:val="Numbered"/></w:pPr><w:r><w:t>first</w:t></w:r></w:p>
        <w:p><w:pPr><w:pStyle w:val="Numbered"/></w:pPr><w:r><w:t>second</w:t></w:r></w:p>"#;
    let (doc, report) = import(&docx(body, &[s, numbering()]));
    assert!(report.lossless(), "{:?}", report.dropped);
    assert_eq!(
        kinds(&doc),
        [
            BlockKind::Heading { level: 1 },
            BlockKind::Heading { level: 1 }
        ]
    );
    let app = grind_text::App::new();
    let bytes = grind_text::write_bytes(&doc, grind_text::Form::Flat).expect("writes");
    app.open_bytes("a.fodt", &bytes).expect("opens");
    let labels: Vec<_> = app
        .get_viewport(0..2)
        .iter()
        .map(|b| b.label.clone())
        .collect();
    assert_eq!(labels, [Some("a)".to_owned()), Some("b)".to_owned())]);
}

/// A later section on a page of its own — a landscape table in a portrait report — is a master
/// page of its own, which its first paragraph starts; the document's page stays the first one.
#[test]
fn a_landscape_section_is_a_master_page_of_its_own() {
    let body = r#"<w:p><w:r><w:t>Portrait</w:t></w:r></w:p>
        <w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr></w:pPr><w:r><w:t>end of one</w:t></w:r></w:p>
        <w:p><w:r><w:t>Landscape</w:t></w:r></w:p>
        <w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>"#;
    let bytes = docx(body, &[]);
    let (doc, report) = import(&bytes);
    assert!(report.lossless(), "{:?}", report.dropped);
    assert_eq!(texts(&doc), ["Portrait", "end of one", "Landscape"]);
    let page = doc.page.expect("a page");
    assert!(
        page.width < page.height,
        "the document's page is the first section's"
    );
    let (odf, _) = grind_docx::convert(&bytes).unwrap();
    let odf = String::from_utf8(odf).unwrap();
    assert!(
        odf.contains(r#"<style:master-page style:name="Section2" style:page-layout-name="pm2">"#),
        "{odf}"
    );
    assert!(odf.contains(r#"style:print-orientation="landscape""#));
    assert!(odf.contains(r#"style:master-page-name="Section2""#));
}

/// The empty paragraph that only closes a section is not a paragraph, whether the next section
/// continues on the page or starts a new one, and whatever its page looks like
/// (`doc/docx-format.md` §5.3): the next section's first paragraph starts its page.
#[test]
fn the_empty_paragraph_closing_a_section_is_dropped_before_a_new_page() {
    for second in [
        r#"<w:pgSz w:w="11906" w:h="16838"/>"#,
        r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>"#,
    ] {
        let body = format!(
            r#"<w:p><w:r><w:t>One</w:t></w:r></w:p>
            <w:p><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr></w:p>
            <w:p><w:r><w:t>Two</w:t></w:r></w:p>
            <w:sectPr>{second}</w:sectPr>"#
        );
        let bytes = docx(&body, &[]);
        let (doc, _) = import(&bytes);
        assert_eq!(texts(&doc), ["One", "Two"], "{second}");
        let (odf, _) = grind_docx::convert(&bytes).unwrap();
        let odf = String::from_utf8(odf).unwrap();
        assert!(
            odf.contains(r#"fo:break-before="page""#) || odf.contains("style:master-page-name"),
            "Two starts a page: {odf}"
        );
    }
}

/// Even pages' own footer, under `w:evenAndOddHeaders`, is ODF's left-page footer — and without
/// the setting Word shows no even variant, so none is written and nothing is lost.
#[test]
fn an_even_page_footer_is_a_left_page_footer() {
    let footer = |name: &'static str, text: &str| {
        (
            name,
            "footer",
            format!(r#"<w:ftr xmlns:w="{W}"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:ftr>"#)
                .into_bytes(),
        )
    };
    let body = r#"<w:p><w:r><w:t>one</w:t></w:r></w:p><w:sectPr><w:footerReference w:type="default" r:id="rId1"/><w:footerReference w:type="even" r:id="rId2"/></w:sectPr>"#;
    let settings = |even: bool| {
        (
            "word/settings.xml",
            "settings",
            format!(
                r#"<w:settings xmlns:w="{W}">{}</w:settings>"#,
                if even { "<w:evenAndOddHeaders/>" } else { "" }
            )
            .into_bytes(),
        )
    };
    for even in [true, false] {
        let bytes = docx(
            body,
            &[
                footer("word/footer1.xml", "ODD"),
                footer("word/footer2.xml", "EVEN"),
                settings(even),
            ],
        );
        let (_, report) = import(&bytes);
        assert!(report.lossless(), "{:?}", report.dropped);
        let odf = String::from_utf8(grind_docx::convert(&bytes).unwrap().0).unwrap();
        assert_eq!(odf.contains("<style:footer-left>"), even, "{odf}");
        assert!(odf.contains("<style:footer>"));
    }
}

/// A comment is an `office:annotation` — its author, its date, its paragraphs — over the range
/// it covers, and the commented text is text like any other.
#[test]
fn a_comment_is_an_annotation_over_its_range() {
    let comments = (
        "word/comments.xml",
        "comments",
        format!(
            r#"<w:comments xmlns:w="{W}"><w:comment w:id="7" w:author="Ada" w:date="2026-10-06T09:30:00Z">
                 <w:p><w:r><w:t>Check this figure.</w:t></w:r></w:p></w:comment></w:comments>"#
        )
        .into_bytes(),
    );
    let body = r#"<w:p><w:r><w:t xml:space="preserve">Revenue was </w:t></w:r><w:commentRangeStart w:id="7"/>
        <w:r><w:t>40%</w:t></w:r><w:commentRangeEnd w:id="7"/><w:r><w:commentReference w:id="7"/></w:r>
        <w:r><w:t xml:space="preserve"> higher.</w:t></w:r></w:p>"#;
    let bytes = docx(body, &[comments]);
    let (doc, report) = import(&bytes);
    assert!(report.lossless(), "{:?}", report.dropped);
    assert_eq!(report.comments, 1);
    assert_eq!(texts(&doc), ["Revenue was 40% higher."]);
    let odf = String::from_utf8(grind_docx::convert(&bytes).unwrap().0).unwrap();
    assert!(
        odf.contains(r#"<office:annotation office:name="comment7"><dc:creator>Ada</dc:creator><dc:date>2026-10-06T09:30:00Z</dc:date><text:p>Check this figure.</text:p></office:annotation>40%<office:annotation-end office:name="comment7"/>"#),
        "{odf}"
    );
}

/// A comment the body never anchors — a reply written with no range of its own — is counted,
/// as are a tracked change of formatting and numbered lines: none is carried, and none may go
/// without a word.
#[test]
fn an_unanchored_reply_a_format_change_and_line_numbers_are_counted() {
    let comments = (
        "word/comments.xml",
        "comments",
        format!(
            r#"<w:comments xmlns:w="{W}">
                 <w:comment w:id="0" w:author="Ada"><w:p><w:r><w:t>Why?</w:t></w:r></w:p></w:comment>
                 <w:comment w:id="1" w:author="Bo"><w:p><w:r><w:t>Because.</w:t></w:r></w:p></w:comment>
               </w:comments>"#
        )
        .into_bytes(),
    );
    let body = r#"<w:p><w:commentRangeStart w:id="0"/><w:r><w:rPr><w:b/><w:rPrChange w:id="5" w:author="Ada"><w:rPr/></w:rPrChange></w:rPr><w:t>Bold now</w:t></w:r>
        <w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r></w:p>
        <w:sectPr><w:lnNumType w:countBy="1"/></w:sectPr>"#;
    let (doc, report) = import(&docx(body, &[comments]));
    assert_eq!(texts(&doc), ["Bold now"]);
    assert_eq!(report.comments, 1);
    assert_eq!(
        report.dropped[&grind_docx::Dropped::Comment],
        1,
        "the reply"
    );
    assert_eq!(report.dropped[&grind_docx::Dropped::FormatChange], 1);
    assert_eq!(report.dropped[&grind_docx::Dropped::LineNumbering], 1);
}

/// Word keeps the larger of two paragraphs' spaces unless its compatibility setting says to add
/// them, or the document has no settings at all (`doc/docx-format.md` §3.5): the import says
/// which in its settings.
#[test]
fn the_import_says_whether_paragraph_spaces_add() {
    let (doc, _) = import(&docx(&p("x"), &[]));
    assert!(doc.paragraph_spaces_add, "no settings");
    assert!(doc.tab_over_margin, "Word keeps a stop past the margin");
    let settings = |inner: &str| {
        (
            "word/settings.xml",
            "settings",
            format!(r#"<w:settings xmlns:w="{W}"><w:compat>{inner}</w:compat></w:settings>"#)
                .into_bytes(),
        )
    };
    let (doc, _) = import(&docx(
        &p("x"),
        &[settings("<w:doNotUseHTMLParagraphAutoSpacing/>")],
    ));
    assert!(doc.paragraph_spaces_add);
    let (doc, _) = import(&docx(
        &p("x"),
        &[settings(
            r#"<w:doNotUseHTMLParagraphAutoSpacing w:val="false"/>"#,
        )],
    ));
    assert!(!doc.paragraph_spaces_add);
    let (doc, _) = import(&docx(&p("x"), &[settings("")]));
    assert!(!doc.paragraph_spaces_add, "settings without the setting");
}

/// Endnotes and the larger space share the one settings element the schema allows.
#[test]
fn endnotes_and_spacing_share_one_settings_element() {
    let notes = (
        "word/endnotes.xml",
        "endnotes",
        format!(
            r#"<w:endnotes xmlns:w="{W}"><w:endnote w:id="1"><w:p><w:r><w:t>one</w:t></w:r></w:p></w:endnote></w:endnotes>"#
        )
        .into_bytes(),
    );
    let cited = r#"<w:p><w:r><w:t>text</w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r></w:p>"#;
    let settings = (
        "word/settings.xml",
        "settings",
        format!(r#"<w:settings xmlns:w="{W}"/>"#).into_bytes(),
    );
    let (fodt, _) = grind_docx::convert(&docx(cited, &[notes, settings])).expect("a document");
    let fodt = String::from_utf8(fodt).unwrap();
    assert_eq!(fodt.matches("<office:settings>").count(), 1, "{fodt}");
    assert!(fodt.contains(r#"config:name="AddParaTableSpacing" config:type="boolean">false<"#));
    assert!(fodt.contains(r#"config:name="ContinuousEndnotes" config:type="boolean">true<"#));
}

/// A table of contents' links' text names a character style that states nothing, declared once, under
/// a name no style of the document's has taken (`doc/docx-format.md` §2.10).
#[test]
fn a_table_of_contents_links_name_a_style_of_their_own() {
    let styles = styles(
        r#"<w:style w:type="character" w:styleId="IndexLink"><w:name w:val="Index Link"/><w:rPr><w:b/></w:rPr></w:style>
           <w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:u w:val="single"/></w:rPr></w:style>"#,
    );
    let entry = |anchor: &str, text: &str| {
        format!(
            r#"<w:hyperlink w:anchor="{anchor}"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>{text}</w:t></w:r></w:hyperlink>"#
        )
    };
    let body = format!(
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>TOC \h</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}</w:p><w:p>{}<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:p>{}</w:p>"#,
        entry("a", "One"),
        entry("b", "Two"),
        entry("c", "After")
    );
    let (fodt, report) = grind_docx::convert(&docx(&body, &[styles])).expect("a document");
    let fodt = String::from_utf8(fodt).unwrap();
    assert!(fodt.contains(r##"<text:a xlink:type="simple" xlink:href="#a"><text:span text:style-name="Index_20_Link_2">One</text:span></text:a>"##), "{fodt}");
    assert!(fodt.contains(r##"xlink:href="#b"><text:span text:style-name="Index_20_Link_2">Two"##));
    assert_eq!(
        fodt.matches(r#"style:name="Index_20_Link_2""#).count(),
        1,
        "declared once"
    );
    // After the field the style is the document's own again.
    assert!(fodt.contains(r##"<text:a xlink:type="simple" xlink:href="#c"><text:span text:style-name="Hyperlink">After</text:span></text:a>"##), "{fodt}");
    assert_eq!(report.dropped[&Dropped::Field], 1, "the TOC field itself");
}

// ---- what a story carries besides paragraphs ----

#[test]
fn what_stands_between_paragraphs_is_read_through_or_counted() {
    let comments = (
        "word/comments.xml",
        "comments",
        format!(
            r#"<w:comments xmlns:w="{W}"><w:comment w:id="3" w:author="Ada"><w:p><w:r><w:t>Note</w:t></w:r></w:p></w:comment></w:comments>"#
        )
        .into_bytes(),
    );
    let body = r#"<w:customXml><w:p><w:r><w:t>custom</w:t></w:r></w:p></w:customXml>
        <w:ins w:id="1" w:author="a"><w:p><w:r><w:t>inserted</w:t></w:r></w:p></w:ins>
        <w:moveTo w:id="2" w:author="a"><w:p><w:r><w:t>moved</w:t></w:r></w:p></w:moveTo>
        <w:del w:id="3" w:author="a"><w:p><w:r><w:delText>deleted</w:delText></w:r></w:p></w:del>
        <w:moveFrom w:id="4" w:author="a"><w:p><w:r><w:t>away</w:t></w:r></w:p></w:moveFrom>
        <w:bookmarkStart w:id="5" w:name="here"/><w:commentRangeStart w:id="3"/>
        <w:p><w:r><w:t>next</w:t></w:r></w:p>
        <w:commentRangeEnd w:id="3"/><w:altChunk r:id="rId9"/>
        <w:p><w:r><w:commentReference w:id="3"/></w:r><w:r><w:t>last</w:t></w:r></w:p>
        <w:bookmarkStart w:id="6" w:name="end"/>"#;
    let bytes = docx(body, &[comments]);
    let (doc, report) = import(&bytes);
    assert_eq!(texts(&doc), ["custom", "inserted", "moved", "next", "last"]);
    assert_eq!(report.dropped.get(&Dropped::TrackedChange), Some(&4));
    assert_eq!(report.dropped.get(&Dropped::EmbeddedObject), Some(&1));
    assert_eq!(doc.bookmarks.get("here"), Some(&doc.blocks[3].id));
    assert_eq!(doc.bookmarks.get("end"), Some(&doc.blocks[4].id));
    let odf = String::from_utf8(grind_docx::convert(&bytes).unwrap().0).unwrap();
    assert!(odf.contains("</office:annotation>next"), "{odf}");
    assert!(
        odf.contains(r#"<office:annotation-end office:name="comment3"/>last"#),
        "{odf}"
    );
}

#[test]
fn wrappers_inside_a_paragraph_are_read_through() {
    let body = r#"<w:p><w:smartTag w:element="x"><w:r><w:t>a</w:t></w:r></w:smartTag><w:customXml><w:r><w:t>b</w:t></w:r></w:customXml><w:dir w:val="ltr"><w:r><w:t>c</w:t></w:r></w:dir><w:bdo w:val="ltr"><w:r><w:t>d</w:t></w:r></w:bdo></w:p>"#;
    let (doc, report) = import(&docx(body, &[]));
    assert_eq!(texts(&doc), ["abcd"]);
    assert!(report.lossless(), "{:?}", report.dropped);
}

/// A hyperlink's relationship is its target when it is a hyperlink's or external, and only
/// then: a picture's relationship is no link.
#[test]
fn a_hyperlink_follows_only_a_relationship_that_can_be_a_link() {
    let body = r#"<w:p><w:hyperlink r:id="rId1"><w:r><w:t>picture</w:t></w:r></w:hyperlink><w:hyperlink r:id="rId2"><w:r><w:t>page</w:t></w:r></w:hyperlink><w:hyperlink r:id="rId3"><w:r><w:t>other</w:t></w:r></w:hyperlink></w:p>"#;
    let bytes = package(&[
        (
            "_rels/.rels",
            format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#).into_bytes(),
        ),
        (
            "word/document.xml",
            format!(r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}</w:body></w:document>"#).into_bytes(),
        ),
        (
            "word/_rels/document.xml.rels",
            format!(r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/image" Target="media/image1.png"/><Relationship Id="rId2" Type="{R}/hyperlink" Target="page.html"/><Relationship Id="rId3" Type="{R}/attachedTemplate" Target="file:///t.dotx" TargetMode="External"/></Relationships>"#).into_bytes(),
        ),
    ]);
    let (doc, _) = import(&bytes);
    let got = runs(&doc);
    let href = |t: &str| got.iter().find(|r| r.0 == t).and_then(|r| r.3.clone());
    assert_eq!(href("picture"), None);
    assert!(href("page").is_some());
    assert!(href("other").is_some());
}

fn field(instruction: &str, result: &str) -> String {
    format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve">{instruction}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{result}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
    )
}

fn t(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

#[test]
fn each_kind_of_field_shows_what_it_means() {
    let page_alone = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let body = [
        format!(
            r#"<w:p><w:bookmarkStart w:id="0" w:name="intro"/>{}<w:bookmarkEnd w:id="0"/></w:p>"#,
            t("Intro")
        ),
        format!(
            "<w:p>{}</w:p>",
            field(r#" HYPERLINK "https://example.invalid/" "#, &t("link"))
        ),
        format!(
            "<w:p>{}</w:p>",
            field(r#" HYPERLINK \l "intro" "#, &t("back"))
        ),
        format!(
            "<w:p>{}</w:p>",
            field(
                r#" HYPERLINK "https://first.invalid/" "second" "#,
                &t("first")
            )
        ),
        format!("<w:p>{}</w:p>", field(" FORMTEXT ", &t("typed"))),
        format!(
            "<w:p>{}{}</w:p>",
            field(" SET x 1 ", &t("hidden")),
            t("shown")
        ),
        format!("<w:p>{}</w:p>", field(" ", &t("plain"))),
        format!("<w:p>{}{page_alone}</w:p>", t("Page ")),
        format!("<w:p>{}</w:p>", field(" REF x ", page_alone)),
        format!("<w:p>{}{}</w:p>", field(" SET y 2 ", page_alone), t("none")),
    ]
    .concat();
    let bytes = docx(&body, &[]);
    let (doc, report) = import(&bytes);
    let got = runs(&doc);
    let href = |t: &str| got.iter().find(|r| r.0 == t).and_then(|r| r.3.clone());
    assert_eq!(href("link").as_deref(), Some("https://example.invalid/"));
    assert_eq!(href("back").as_deref(), Some("#intro"));
    assert_eq!(href("first").as_deref(), Some("https://first.invalid/"));
    assert_eq!(report.dropped.get(&Dropped::FormField), Some(&1));
    assert_eq!(
        report.dropped.get(&Dropped::Field),
        Some(&3),
        "the two SETs and the REF"
    );
    assert_eq!(texts(&doc)[4..7], ["typed", "shown", "plain"]);
    assert_eq!(texts(&doc)[9], "none");
    let odf = String::from_utf8(grind_docx::convert(&bytes).unwrap().0).unwrap();
    assert!(
        !odf.contains("Index_20_Link"),
        "only a contents field's links: {odf}"
    );
    assert_eq!(odf.matches("<text:page-number").count(), 2, "{odf}");
}

/// What a picture's run carries: its type, width, height and anchor.
fn pictures(doc: &Document) -> Vec<(Option<String>, Option<String>, Option<String>)> {
    doc.blocks
        .iter()
        .flat_map(|b| b.runs.iter())
        .filter_map(|r| match r {
            Run::Image {
                width,
                height,
                anchor,
                ..
            } => Some((width.clone(), height.clone(), anchor.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_vml_picture_is_a_picture_and_a_vml_box_a_text_box() {
    let pict = |inner: &str| {
        format!(
            r#"<w:p><w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml">{inner}</w:pict></w:r></w:p>"#
        )
    };
    let body = [
        pict(
            r#"<v:shape style="width:72pt;height:36pt"><v:imagedata r:id="rId1"/></v:shape><w:control r:id="rId9"/>"#,
        ),
        pict(r#"<v:image style="width:18pt;height:9pt"><v:imagedata r:id="rId1"/></v:image>"#),
        pict(
            r#"<v:rect style="position:absolute;width:36pt;height:36pt"><v:imagedata r:id="rId1"/></v:rect>"#,
        ),
        pict(r#"<v:shape style="width:10pt;height:10pt"/>"#),
        pict(r"<v:shape><v:textbox/></v:shape>"),
    ]
    .concat();
    let media = ("word/media/image1.png", "image", PNG.to_vec());
    let (doc, report) = import(&docx(&body, &[media]));
    assert_eq!(report.images, 3);
    let got = pictures(&doc);
    assert_eq!(
        got[..2],
        [
            (
                Some("72pt".into()),
                Some("36pt".into()),
                Some("as-char".into())
            ),
            (
                Some("18pt".into()),
                Some("9pt".into()),
                Some("as-char".into())
            ),
        ]
    );
    assert_ne!(got[2].2.as_deref(), Some("as-char"), "the absolute one");
    assert_eq!(report.dropped.get(&Dropped::FloatingPosition), Some(&1));
    assert_eq!(
        report.dropped.get(&Dropped::Drawing),
        Some(&1),
        "the empty shape"
    );
    assert_eq!(report.dropped.get(&Dropped::TextBox), Some(&1));
}

#[test]
fn a_drawing_text_box_is_counted_and_a_picture_placed_where_odf_cannot_say_floats_free() {
    let wps = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
    let boxed = format!(
        r#"<w:p><w:r><w:t>Anchor</w:t></w:r><w:r><w:drawing><wp:anchor><wp:extent cx="1" cy="1"/><a:graphic><a:graphicData uri="{wps}"><wps:wsp xmlns:wps="{wps}"><wps:txbx><w:txbxContent><w:p><w:r><w:t>Boxed</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>"#
    );
    let picture = r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rId1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>"#;
    let by_character = format!(
        r#"<w:p><w:r><w:drawing><wp:anchor><wp:positionH relativeFrom="character"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="720000" cy="360000"/><wp:wrapNone/>{picture}</wp:anchor></w:drawing></w:r></w:p>"#
    );
    let inline = format!(
        r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="720000" cy="360000"/>{picture}</wp:inline></w:drawing></w:r></w:p>"#
    );
    let media = ("word/media/image1.png", "image", PNG.to_vec());
    let (doc, report) = import(&docx(
        &[boxed, by_character, inline.clone(), inline].concat(),
        &[media],
    ));
    assert_eq!(texts(&doc)[..2], ["Anchor", "Boxed"]);
    assert_eq!(report.dropped.get(&Dropped::TextBox), Some(&1));
    assert_eq!(report.dropped.get(&Dropped::Drawing), None);
    assert_eq!(
        report.dropped.get(&Dropped::FloatingPosition),
        Some(&1),
        "the one by a character, and not the inline ones"
    );
}

#[test]
fn a_cells_margins_merges_and_stories_are_read() {
    let body = r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>
        <w:tr><w:trPr><w:trHeight w:val="400" w:hRule="exact"/></w:trPr>
          <w:tc><w:tcPr><w:hMerge w:val="restart"/><w:tcMar><w:top w:w="100" w:type="dxa"/><w:bottom w:w="200"/><w:start w:w="300"/><w:end w:w="400"/></w:tcMar></w:tcPr>
            <w:bookmarkStart w:id="1" w:name="cell"/><w:p><w:r><w:t>one</w:t></w:r></w:p></w:tc>
          <w:tc><w:tcPr><w:tcMar><w:left w:w="500"/><w:right w:w="600"/></w:tcMar></w:tcPr>
            <w:customXml><w:p><w:r><w:t>two</w:t></w:r></w:p></w:customXml>
            <w:sdt><w:sdtPr><w:dropDownList/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>three</w:t></w:r></w:p></w:sdtContent></w:sdt>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:tc></w:tr>
        <w:tr><w:trPr><w:trHeight w:val="0"/></w:trPr><w:tc><w:p/></w:tc><w:tc><w:tcPr><x:vMerge xmlns:x="urn:x"/></w:tcPr><w:p/></w:tc></w:tr>
        <w:tr><w:trPr><w:trHeight w:val="300"/></w:trPr><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>
      </w:tbl>"#;
    let bytes = docx(body, &[]);
    let (doc, report) = import(&bytes);
    let all = texts(&doc);
    for text in ["one", "two", "three", "inner"] {
        assert!(all.iter().any(|t| t == text), "{text}: {all:?}");
    }
    assert_eq!(report.dropped.get(&Dropped::ContentControl), Some(&1));
    assert!(doc.bookmarks.contains_key("cell"));
    let odf = String::from_utf8(grind_docx::convert(&bytes).unwrap().0).unwrap();
    assert!(odf.contains(r#"fo:padding-bottom="10pt" fo:padding-left="15pt" fo:padding-right="20pt" fo:padding-top="5pt""#), "{odf}");
    assert!(
        odf.contains(r#"fo:padding-left="25pt" fo:padding-right="30pt""#),
        "{odf}"
    );
    assert!(
        odf.contains(r#"<style:table-row-properties style:row-height="20pt"/>"#),
        "{odf}"
    );
    assert!(
        odf.contains(r#"<style:table-row-properties style:min-row-height="15pt"/>"#),
        "{odf}"
    );
    assert_eq!(
        odf.matches("style:family=\"table-row\"").count(),
        2,
        "none for a height of 0"
    );
    assert!(
        odf.contains(r#"<table:table-row table:style-name="Row1">"#),
        "{odf}"
    );
    assert!(
        odf.contains(r#"<table:table-row table:style-name="Row2">"#),
        "{odf}"
    );
    assert!(
        !odf.contains("number-rows-spanned") && !odf.contains("covered-table-cell"),
        "another vocabulary's merge is not Word's"
    );
}

#[test]
fn page_breaks_split_paragraphs_and_reach_what_follows() {
    let br = r#"<w:br w:type="page"/>"#;
    let body = format!(
        r#"<w:p><w:r><w:t>a</w:t>{br}</w:r></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>x</w:t>{br}<w:t>y</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        <w:p><w:r>{br}<w:t>b</w:t></w:r></w:p>
        <w:p><w:r><w:t>c</w:t>{br}{br}<w:t>d</w:t></w:r><w:pPr><w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr></w:p>
        <w:p><w:r><w:t>e</w:t>{br}<w:t>f</w:t></w:r></w:p>
        <w:sectPr><w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/><w:pgNumType w:start="5"/></w:sectPr>"#
    );
    let bytes = docx(&body, &[]);
    let (fodt, _) = grind_docx::convert(&bytes).unwrap();
    let fodt = String::from_utf8(fodt).unwrap();
    let flat: String = fodt.lines().map(str::trim).collect();
    // A break at a paragraph's end starts the table's page; one in a cell starts nothing.
    assert!(
        flat.contains(
            r#"<text:p>a</text:p><table:table table:name="Table1" table:style-name="Table1">"#
        ),
        "{fodt}"
    );
    assert!(fodt.contains(r#"<style:style style:name="Table1" style:family="table"><style:table-properties fo:break-before="page""#), "{fodt}");
    assert!(
        flat.contains("<text:p>x</text:p><text:p>y</text:p>"),
        "{fodt}"
    );
    // Two breaks leave an empty page between; the section ends with its paragraph's last
    // piece, and the next one's page and number go to the first piece of its first paragraph.
    assert!(flat.contains(r#"<text:p text:style-name="P1">b</text:p><text:p>c</text:p><text:p text:style-name="P1"/><text:p text:style-name="P1">d</text:p><text:p text:style-name="P2">e</text:p><text:p text:style-name="P1">f</text:p>"#), "{fodt}");
    assert!(flat.contains(r#"<style:style style:name="P2" style:family="paragraph" style:master-page-name="Section2"><style:paragraph-properties fo:break-before="page" style:page-number="5"/>"#), "{fodt}");
}

/// The table as written: the grid widened for a row that needs more, the header rows as one
/// group, spans and merges covered, missing cells filled, and each level indented by one.
#[test]
fn a_table_is_written_cell_for_cell() {
    let body = r#"<w:tbl><w:tblPr><w:jc w:val="center"/></w:tblPr><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid>
        <w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>h</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>v</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc/><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p/></w:tc></w:tr>
        <w:tr><w:trPr><w:gridBefore w:val="1"/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="3"/></w:tcPr><w:p><w:r><w:t>w</w:t></w:r></w:p></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>s</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>in</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:tc></w:tr>
      </w:tbl><w:tbl><w:tblPr><w:jc w:val="end"/></w:tblPr><w:tr><w:tc><w:tcPr><w:vMerge/></w:tcPr><w:p><w:r><w:t>o</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let (fodt, _) = grind_docx::convert(&docx(body, &[])).unwrap();
    let fodt = String::from_utf8(fodt).unwrap();
    let expected = r#"
  <office:text>
   <table:table table:name="Table1" table:style-name="Table1">
    <table:table-column table:style-name="Table1.C1"/>
    <table:table-column table:style-name="Table1.C2"/>
    <table:table-column table:style-name="Table1.C3"/>
    <table:table-column table:number-columns-repeated="1"/>
    <table:table-header-rows>
     <table:table-row>
      <table:table-cell table:style-name="Cell1" office:value-type="string" table:number-columns-spanned="2">
       <text:p>h</text:p>
      </table:table-cell>
      <table:covered-table-cell/>
      <table:table-cell table:style-name="Cell1" office:value-type="string" table:number-rows-spanned="2">
       <text:p>v</text:p>
      </table:table-cell>
      <table:table-cell office:value-type="string"><text:p/></table:table-cell>
     </table:table-row>
     <table:table-row>
      <table:table-cell table:style-name="Cell1" office:value-type="string">
       <text:p>a</text:p>
      </table:table-cell>
      <table:table-cell table:style-name="Cell1" office:value-type="string">
       <text:p/>
      </table:table-cell>
      <table:covered-table-cell/>
      <table:table-cell office:value-type="string"><text:p/></table:table-cell>
     </table:table-row>
    </table:table-header-rows>
    <table:table-row>
     <table:table-cell office:value-type="string"><text:p/></table:table-cell>
     <table:table-cell table:style-name="Cell1" office:value-type="string" table:number-columns-spanned="3">
      <text:p>w</text:p>
     </table:table-cell>
     <table:covered-table-cell/>
     <table:covered-table-cell/>
    </table:table-row>
    <table:table-row>
     <table:table-cell table:style-name="Cell1" office:value-type="string">
      <text:p>s</text:p>
      <table:table table:name="Table2" table:style-name="Table2">
       <table:table-column table:number-columns-repeated="1"/>
       <table:table-row>
        <table:table-cell table:style-name="Cell1" office:value-type="string">
         <text:p>in</text:p>
        </table:table-cell>
       </table:table-row>
      </table:table>
     </table:table-cell>
     <table:table-cell office:value-type="string"><text:p/></table:table-cell>
     <table:table-cell office:value-type="string"><text:p/></table:table-cell>
     <table:table-cell office:value-type="string"><text:p/></table:table-cell>
    </table:table-row>
   </table:table>
   <table:table table:name="Table3" table:style-name="Table3">
    <table:table-column table:number-columns-repeated="1"/>
    <table:table-row>
     <table:table-cell table:style-name="Cell1" office:value-type="string">
      <text:p>o</text:p>
     </table:table-cell>
    </table:table-row>
   </table:table>
   <text:p/>
  </office:text>
"#;
    assert!(fodt.contains(expected.trim_start_matches('\n')), "{fodt}");
    for (table, align) in [("Table1", "center"), ("Table3", "right")] {
        assert!(
            fodt.contains(&format!(
                r#"<style:style style:name="{table}" style:family="table"><style:table-properties"#
            )) && fodt.contains(&format!(r#"table:align="{align}""#)),
            "{fodt}"
        );
    }
    assert!(
        fodt.contains(r#"<style:table-properties style:width="150pt" table:align="center""#),
        "{fodt}"
    );
}

/// Sections on the same paper share a master page only when their headers and footers are
/// the same parts too.
#[test]
fn sections_share_a_master_page_only_with_the_same_marginals() {
    let header = |n: u32, text: &str| {
        (
            format!("word/header{n}.xml"),
            format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:hdr>"#)
                .into_bytes(),
        )
    };
    let section = |id: u32| {
        format!(
            r#"<w:sectPr><w:headerReference w:type="default" r:id="rId{id}"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#
        )
    };
    let body = format!(
        r"<w:p><w:pPr>{}</w:pPr><w:r><w:t>one</w:t></w:r></w:p><w:p><w:pPr>{}</w:pPr><w:r><w:t>two</w:t></w:r></w:p><w:p><w:r><w:t>three</w:t></w:r></w:p>{}",
        section(1),
        section(1),
        section(2)
    );
    let (one, two) = (header(1, "First"), header(2, "Second"));
    let parts = [
        (one.0.as_str(), "header", one.1),
        (two.0.as_str(), "header", two.1),
    ];
    let fodt = String::from_utf8(grind_docx::convert(&docx(&body, &parts)).unwrap().0).unwrap();
    assert_eq!(
        fodt.matches("<style:master-page ").count(),
        2,
        "the first two share one: {fodt}"
    );
}

/// The outline numbering is the list most headings are numbered by, of those that number each
/// heading at its own outline level.
#[test]
fn the_outline_numbering_is_the_list_most_headings_follow_at_their_level() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#,
    );
    let level = |format: &str| {
        format!(
            r#"<w:lvl w:ilvl="0"><w:numFmt w:val="{format}"/><w:lvlText w:val="%1"/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="{format}"/><w:lvlText w:val="%2"/></w:lvl>"#
        )
    };
    let numbering = (
        "word/numbering.xml",
        "numbering",
        format!(
            r#"<w:numbering xmlns:w="{W}">
                 <w:abstractNum w:abstractNumId="0">{}</w:abstractNum>
                 <w:abstractNum w:abstractNumId="1">{}</w:abstractNum>
                 <w:abstractNum w:abstractNumId="2">{}</w:abstractNum>
                 <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
                 <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
                 <w:num w:numId="3"><w:abstractNumId w:val="2"/></w:num>
               </w:numbering>"#,
            level("decimal"),
            level("upperRoman"),
            level("lowerLetter")
        )
        .into_bytes(),
    );
    let heading = |num: u32, ilvl: u32, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="H1"/><w:numPr><w:ilvl w:val="{ilvl}"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let body = [
        heading(1, 0, "decimal"),
        heading(2, 0, "roman"),
        heading(2, 0, "roman again"),
        heading(3, 1, "letter"),
        heading(3, 1, "letter again"),
        heading(3, 1, "letter thrice"),
    ]
    .concat();
    let fodt = String::from_utf8(
        grind_docx::convert(&docx(&body, &[s, numbering]))
            .unwrap()
            .0,
    )
    .unwrap();
    assert!(
        fodt.contains(r#"<text:outline-level-style text:level="1" style:num-format="I""#),
        "{fodt}"
    );
}

/// Lists as written: each level a list inside the item before it, a level returned to closing
/// what was deeper, another list closing this one, and a list inside a cell indented with it.
#[test]
fn nested_lists_are_written_level_in_level() {
    let body = [
        item(1, 0, "one"),
        item(1, 1, "one a"),
        item(1, 2, "one a i"),
        item(1, 1, "one b"),
        item(1, 0, "two"),
        item(2, 0, "bullet"),
        p("plain"),
        format!(
            "<w:tbl><w:tr><w:tc>{}{}</w:tc></w:tr></w:tbl>",
            item(1, 0, "cell"),
            item(1, 1, "cell a")
        ),
    ]
    .concat();
    let fodt =
        String::from_utf8(grind_docx::convert(&docx(&body, &[numbering()])).unwrap().0).unwrap();
    let expected = r#"
  <office:text>
   <text:list xml:id="list1" text:style-name="L1">
    <text:list-item>
     <text:p>one</text:p>
     <text:list>
      <text:list-item>
       <text:p>one a</text:p>
       <text:list>
        <text:list-item>
         <text:p>one a i</text:p>
        </text:list-item>
       </text:list>
      </text:list-item>
      <text:list-item>
       <text:p>one b</text:p>
      </text:list-item>
     </text:list>
    </text:list-item>
    <text:list-item>
     <text:p>two</text:p>
    </text:list-item>
   </text:list>
   <text:list xml:id="list2" text:style-name="L2">
    <text:list-item>
     <text:p>bullet</text:p>
    </text:list-item>
   </text:list>
   <text:p>plain</text:p>
   <table:table table:name="Table1" table:style-name="Table1">
    <table:table-column table:number-columns-repeated="1"/>
    <table:table-row>
     <table:table-cell table:style-name="Cell1" office:value-type="string">
      <text:list text:style-name="L1" text:continue-list="list1">
       <text:list-item>
        <text:p>cell</text:p>
        <text:list>
         <text:list-item>
          <text:p>cell a</text:p>
         </text:list-item>
        </text:list>
       </text:list-item>
      </text:list>
     </table:table-cell>
    </table:table-row>
   </table:table>
   <text:p/>
  </office:text>
"#;
    assert!(fodt.contains(expected.trim_start_matches('\n')), "{fodt}");
}

/// Each written cell's automatic style, in document order: its vertical alignment and its top
/// border.
fn cell_looks(fodt: &str) -> Vec<(Option<String>, Option<String>)> {
    let attribute = |definition: &str, name: &str| {
        let start = definition.find(&format!("{name}=\""))? + name.len() + 2;
        let end = definition[start..].find('"')?;
        Some(definition[start..start + end].to_owned())
    };
    fodt.split("<table:table-cell table:style-name=\"")
        .skip(1)
        .map(|rest| {
            let name = &rest[..rest.find('"').expect("a name")];
            let definition = fodt
                .split(&format!(
                    "<style:style style:name=\"{name}\" style:family=\"table-cell\">"
                ))
                .nth(1)
                .map_or("", |d| &d[..d.find("</style:style>").expect("its end")]);
            (
                attribute(definition, "style:vertical-align"),
                attribute(definition, "fo:border-top"),
            )
        })
        .collect()
}

/// A table style's conditions reach the cells they pick out: a band with no size stated is a
/// band of one row, a band's top border is its own on every banded row, and a corner applies
/// only where both its row and its column are switched on.
#[test]
fn a_table_styles_conditions_pick_out_their_cells() {
    let condition = |kind: &str, inner: &str| {
        format!(r#"<w:tblStylePr w:type="{kind}"><w:tcPr>{inner}</w:tcPr></w:tblStylePr>"#)
    };
    let middle = r#"<w:vAlign w:val="center"/>"#;
    let s = styles(&format!(
        r#"<w:style w:type="table" w:styleId="T"><w:name w:val="T"/><w:tblPr><w:tblStyleRowBandSize w:val="0"/></w:tblPr>{}{}{}{}{}{}{}</w:style>"#,
        condition("firstRow", r#"<w:vAlign w:val="bottom"/>"#),
        condition("lastRow", r#"<w:vAlign w:val="bottom"/>"#),
        condition(
            "band1Horz",
            r#"<w:vAlign w:val="center"/><w:tcBorders><w:top w:val="single" w:sz="4" w:color="FF0000"/><w:insideH w:val="single" w:sz="4" w:color="00FF00"/></w:tcBorders>"#
        ),
        condition("nwCell", middle),
        condition("neCell", middle),
        condition("swCell", middle),
        condition("seCell", middle),
    ));
    let table = |look: &str| {
        let row = format!(
            "<w:tr>{}{}</w:tr>",
            "<w:tc><w:p/></w:tc>", "<w:tc><w:p/></w:tc>"
        );
        format!(
            r#"<w:tbl><w:tblPr><w:tblStyle w:val="T"/><w:tblLook {look} w:firstColumn="0" w:lastColumn="0" w:noVBand="1"/></w:tblPr><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid>{}</w:tbl><w:p/>"#,
            row.repeat(4)
        )
    };
    let body = [
        table(r#"w:firstRow="1" w:lastRow="1" w:noHBand="0""#),
        table(r#"w:firstRow="0" w:lastRow="0" w:noHBand="1""#),
    ]
    .concat();
    let fodt = String::from_utf8(grind_docx::convert(&docx(&body, &[s])).unwrap().0).unwrap();
    let look = |align: Option<&str>, top: &str| (align.map(str::to_owned), Some(top.to_owned()));
    let bottom = look(Some("bottom"), "none");
    let band = look(Some("middle"), "0.5pt solid #ff0000");
    let plain = look(None, "none");
    let first = [
        &bottom, &bottom, &band, &band, &plain, &plain, &bottom, &bottom,
    ];
    let looks = cell_looks(&fodt);
    assert_eq!(looks.len(), 16, "{fodt}");
    for (i, (got, want)) in looks
        .iter()
        .zip(first.into_iter().chain([&plain; 8]))
        .enumerate()
    {
        assert_eq!(got, want, "cell {i}: {fodt}");
    }
}

#[test]
fn a_custom_mark_takes_no_number_and_each_note_its_own_id() {
    let notes = (
        "word/footnotes.xml",
        "footnotes",
        format!(
            r#"<w:footnotes xmlns:w="{W}">
                 <w:footnote w:id="1"><w:p><w:r><w:t>starred</w:t></w:r></w:p></w:footnote>
                 <w:footnote w:id="2"><w:p><w:r><w:t>first</w:t></w:r></w:p></w:footnote>
                 <w:footnote w:id="3"><w:p><w:r><w:t>second</w:t></w:r></w:p></w:footnote>
               </w:footnotes>"#
        )
        .into_bytes(),
    );
    let body = r#"<w:p><w:r><w:footnoteReference w:customMarkFollows="1" w:id="1"/><w:t>*</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r><w:r><w:footnoteReference w:id="3"/></w:r></w:p>"#;
    let fodt = String::from_utf8(grind_docx::convert(&docx(body, &[notes])).unwrap().0).unwrap();
    for id in ["ftn1", "ftn2", "ftn3"] {
        assert!(fodt.contains(&format!(r#"text:id="{id}""#)), "{id}: {fodt}");
    }
    assert!(
        fodt.contains(r#"<text:note-citation text:label="*">*</text:note-citation>"#),
        "{fodt}"
    );
    assert!(
        fodt.contains("<text:note-citation>1</text:note-citation>"),
        "{fodt}"
    );
    assert!(
        fodt.contains("<text:note-citation>2</text:note-citation>"),
        "{fodt}"
    );
}

#[test]
fn an_even_header_with_no_default_hides_the_default() {
    let header = (
        "word/header1.xml",
        "header",
        format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Even</w:t></w:r></w:p></w:hdr>"#)
            .into_bytes(),
    );
    let settings = (
        "word/settings.xml",
        "settings",
        format!(r#"<w:settings xmlns:w="{W}"><w:evenAndOddHeaders/></w:settings>"#).into_bytes(),
    );
    let body = format!(
        r#"{}<w:sectPr><w:headerReference w:type="even" r:id="rId1"/></w:sectPr>"#,
        p("Body")
    );
    let with = String::from_utf8(
        grind_docx::convert(&docx(&body, &[header, settings]))
            .unwrap()
            .0,
    )
    .unwrap();
    assert!(
        with.contains(r#"<style:header style:display="false"/>"#),
        "{with}"
    );
    assert!(
        !with.contains(r#"<style:footer style:display="false"/>"#),
        "{with}"
    );
}

#[test]
fn the_font_table_declares_its_faces_and_no_table_declares_none() {
    let fonts = (
        "word/fontTable.xml",
        "fontTable",
        format!(
            r#"<w:fonts xmlns:w="{W}"><w:font w:name="Liberation Serif"><w:family w:val="roman"/></w:font></w:fonts>"#
        )
        .into_bytes(),
    );
    let with = String::from_utf8(grind_docx::convert(&docx(&p("x"), &[fonts])).unwrap().0).unwrap();
    assert!(with.contains("<office:font-face-decls>"), "{with}");
    assert!(with.contains(r#"style:name="Liberation Serif""#), "{with}");
    let without = String::from_utf8(grind_docx::convert(&docx(&p("x"), &[])).unwrap().0).unwrap();
    assert!(!without.contains("<office:font-face-decls>"), "{without}");
}

#[test]
fn a_body_ending_in_a_table_is_given_a_paragraph_to_end_in() {
    let table = "<w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>";
    let (_, report) = grind_docx::convert(&docx(&format!("{}{table}", p("x")), &[])).unwrap();
    let (_, plain) = grind_docx::convert(&docx(&p("x"), &[])).unwrap();
    assert_eq!(
        report.paragraphs,
        plain.paragraphs + 2,
        "the cell's and the closing one"
    );
}

#[test]
fn placed_pictures_share_a_style_only_with_the_same_place() {
    let picture = r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rId1"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>"#;
    let anchored = |from: &str, x: u32, extent: &str| {
        format!(
            r#"<w:p><w:r><w:drawing><wp:anchor><wp:positionH relativeFrom="{from}"><wp:posOffset>{x}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>0</wp:posOffset></wp:positionV>{extent}<wp:wrapNone/>{picture}</wp:anchor></w:drawing></w:r></w:p>"#
        )
    };
    let sized = r#"<wp:extent cx="720000" cy="360000"/>"#;
    let body = [
        anchored("page", 0, sized),
        anchored("margin", 0, sized),
        anchored("page", 360_000, sized),
        anchored("character", 0, r#"<wp:extent cx="0" cy="0"/>"#),
    ]
    .concat();
    let media = ("word/media/image1.png", "image", PNG.to_vec());
    let fodt = String::from_utf8(grind_docx::convert(&docx(&body, &[media])).unwrap().0).unwrap();
    let frames: Vec<&str> = fodt
        .split("<draw:frame ")
        .skip(1)
        .map(|f| &f[..f.find('>').expect("its end")])
        .collect();
    assert_eq!(frames.len(), 4, "{fodt}");
    assert!(
        frames[0].starts_with(r#"text:anchor-type="paragraph" draw:style-name="fr1""#),
        "{frames:?}"
    );
    assert!(frames[1].contains(r#"draw:style-name="fr2""#), "{frames:?}");
    assert!(
        frames[2].contains(r#"draw:style-name="fr1" svg:x="#),
        "{frames:?}"
    );
    assert_eq!(frames[3], r#"text:anchor-type="char""#, "unplaced, unsized");
}

/// The space after a note's number goes even when a bookmark stands before it.
#[test]
fn a_notes_leading_space_goes_past_a_bookmark() {
    let notes = (
        "word/footnotes.xml",
        "footnotes",
        format!(
            r#"<w:footnotes xmlns:w="{W}"><w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:bookmarkStart w:id="9" w:name="src"/><w:r><w:t xml:space="preserve"> The source.</w:t></w:r><w:bookmarkEnd w:id="9"/></w:p></w:footnote></w:footnotes>"#
        )
        .into_bytes(),
    );
    let body =
        r#"<w:p><w:r><w:t>Claim</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>"#;
    let (doc, _) = import(&docx(body, &[notes]));
    let (_, note) = doc.notes().next().expect("a note");
    assert_eq!(note.paragraphs[0].text(1, 1), "The source.");
}

/// A heading numbered by the headings' own list at its level is the outline numbering's; by
/// another list, it is that list's item; at a level that shows nothing, neither.
#[test]
fn a_numbered_heading_is_the_outline_s_or_a_list_s() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#,
    );
    let numbering = (
        "word/numbering.xml",
        "numbering",
        format!(
            r#"<w:numbering xmlns:w="{W}">
                 <w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1"/></w:lvl></w:abstractNum>
                 <w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="upperLetter"/><w:lvlText w:val="%1)"/></w:lvl></w:abstractNum>
                 <w:abstractNum w:abstractNumId="2"><w:lvl w:ilvl="0"><w:numFmt w:val="none"/><w:lvlText w:val="%1"/></w:lvl></w:abstractNum>
                 <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
                 <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
                 <w:num w:numId="3"><w:abstractNumId w:val="2"/></w:num>
               </w:numbering>"#
        )
        .into_bytes(),
    );
    let heading = |num: u32, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="H1"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let body = [
        heading(1, "outline"),
        heading(1, "outline again"),
        heading(2, "listed"),
        heading(3, "bare"),
    ]
    .concat();
    let fodt = String::from_utf8(
        grind_docx::convert(&docx(&body, &[s, numbering]))
            .unwrap()
            .0,
    )
    .unwrap();
    let flat: String = fodt.lines().map(str::trim).collect();
    assert!(flat.contains(r#"<office:text><text:h text:style-name="Heading_20_1" text:outline-level="1">outline</text:h><text:h text:style-name="Heading_20_1" text:outline-level="1">outline again</text:h><text:list xml:id="list2" text:style-name="L1"><text:list-item><text:h text:style-name="Heading_20_1" text:outline-level="1">listed</text:h></text:list-item></text:list><text:h text:style-name="P1" text:outline-level="1" text:is-list-header="true">bare</text:h></office:text>"#), "{fodt}");
}

/// What the writer says of styles, the outline, lists, the page and a page count, each only
/// where it applies: a display name that differs from the name, a following style and outline
/// level for paragraph styles alone, a decimal tab's character, levels that show no number,
/// labels showing their parents' numbers, the gutter on the left, a first-page header's room,
/// and no default tab distance of nothing.
#[test]
fn the_writer_states_what_applies_and_only_that() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body"/></w:style>
           <w:style w:type="paragraph" w:styleId="MyStyle"><w:name w:val="My Style"/><w:next w:val="Body"/><w:pPr><w:tabs><w:tab w:val="decimal" w:pos="2000"/></w:tabs></w:pPr></w:style>
           <w:style w:type="character" w:styleId="Emph"><w:name w:val="Emph"/><w:next w:val="Body"/><w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style>
           <w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>
           <w:style w:type="paragraph" w:styleId="H2"><w:name w:val="heading 2"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style>"#,
    );
    let numbering = (
        "word/numbering.xml",
        "numbering",
        format!(
            r#"<w:numbering xmlns:w="{W}">
                 <w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2."/></w:lvl><w:lvl w:ilvl="2"><w:numFmt w:val="bullet"/><w:lvlText w:val="-"/></w:lvl><w:lvl w:ilvl="3"><w:numFmt w:val="decimal"/><w:lvlText w:val=""/></w:lvl></w:abstractNum>
                 <w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:rPr><w:b/></w:rPr></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1.%2"/></w:lvl></w:abstractNum>
                 <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
                 <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
               </w:numbering>"#
        )
        .into_bytes(),
    );
    let settings = (
        "word/settings.xml",
        "settings",
        format!(r#"<w:settings xmlns:w="{W}"><w:defaultTabStop w:val="0"/></w:settings>"#)
            .into_bytes(),
    );
    let header = (
        "word/header1.xml",
        "header",
        format!(r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>First</w:t></w:r></w:p></w:hdr>"#)
            .into_bytes(),
    );
    let heading = |style: &str, ilvl: u32, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="{style}"/><w:numPr><w:ilvl w:val="{ilvl}"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let body = [
        heading("H1", 0, "One"),
        heading("H2", 1, "One one"),
        item(2, 0, "a"),
        item(2, 1, "b"),
        r#"<w:p><w:pPr><w:pStyle w:val="MyStyle"/><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r></w:p>"#.to_owned(),
        r#"<w:p><w:pPr><w:pStyle w:val="MyStyle"/></w:pPr><w:r><w:rPr><w:rStyle w:val="Emph"/></w:rPr><w:t>x</w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> NUMPAGES </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#.to_owned(),
        r#"<w:sectPr><w:headerReference w:type="first" r:id="rId4"/><w:titlePg/><w:pgMar w:top="1440" w:bottom="1440" w:left="1440" w:right="1440" w:header="720" w:footer="720" w:gutter="720"/></w:sectPr>"#.to_owned(),
    ]
    .concat();
    let fodt = String::from_utf8(
        grind_docx::convert(&docx(&body, &[s, numbering, settings, header]))
            .unwrap()
            .0,
    )
    .unwrap();
    for line in [
        r#"<style:style style:name="Body" style:family="paragraph"/>"#,
        r#"<style:style style:name="My_20_Style" style:family="paragraph" style:display-name="My Style" style:next-style-name="Body">"#,
        r#"<style:tab-stop style:position="100pt" style:type="char" style:char="."/>"#,
        r#"<style:style style:name="Emph" style:family="text"/>"#,
        r#"<text:outline-level-style text:level="2" style:num-format="1" style:num-suffix="." text:display-levels="2"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:text-indent="-18pt" fo:margin-left="72pt"/>"#,
        r#"<text:outline-level-style text:level="3" style:num-format=""/>"#,
        r#"<text:outline-level-style text:level="4" style:num-format=""/>"#,
        r#"<text:list-level-style-number text:level="2" style:num-format="a" text:display-levels="2">"#,
        r#"<text:list-level-style-number text:level="1" style:num-format="1" text:style-name="ListLabel_20_1" style:num-suffix="."><style:list-level-properties"#,
        r#"fo:margin-left="108pt" fo:margin-right="72pt" fo:margin-top="36pt""#,
        r#"<style:header-style><style:header-footer-properties fo:min-height="36pt" fo:margin-bottom="0pt"/></style:header-style>"#,
        r#"<style:header style:display="false"/>"#,
        r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="My_20_Style">"#,
        r#"<text:p text:style-name="P1"><text:span text:style-name="T1">bold</text:span></text:p>"#,
        r#"text:style-name="ListLabel_20_1""#,
        r#"<text:span text:style-name="Emph">x</text:span><text:page-count>1</text:page-count>"#,
    ] {
        assert!(fodt.contains(line), "{line}\n{fodt}");
    }
    let flat: String = fodt.lines().map(str::trim).collect();
    assert!(
        flat.contains(r#"style:parent-style-name="My_20_Style"><style:paragraph-properties fo:text-align="center"/></style:style>"#),
        "its style's stops are not restated: {fodt}"
    );
    assert!(!fodt.contains("tab-stop-distance"), "{fodt}");
    assert!(!fodt.contains("footer-style"), "{fodt}");
}

#[test]
fn a_first_page_footer_alone_makes_room_for_a_footer() {
    let footer = (
        "word/footer1.xml",
        "footer",
        format!(r#"<w:ftr xmlns:w="{W}"><w:p><w:r><w:t>First</w:t></w:r></w:p></w:ftr>"#)
            .into_bytes(),
    );
    let body = format!(
        r#"{}<w:sectPr><w:footerReference w:type="first" r:id="rId1"/><w:titlePg/></w:sectPr>"#,
        p("Body")
    );
    let fodt = String::from_utf8(grind_docx::convert(&docx(&body, &[footer])).unwrap().0).unwrap();
    assert!(fodt.contains("<style:footer-style>"), "{fodt}");
    assert!(!fodt.contains("<style:header-style>"), "{fodt}");
}

/// An empty paragraph that only closes a section is no paragraph: a page it was to start goes
/// to what follows. The last one stays, so the document still ends in a paragraph.
#[test]
fn a_paragraph_that_only_closes_a_section_passes_its_page_on() {
    let closing = |extra: &str| {
        format!(
            r#"<w:p><w:pPr>{extra}<w:sectPr><w:type w:val="continuous"/></w:sectPr></w:pPr></w:p>"#
        )
    };
    let body = [
        r#"<w:p><w:r><w:t>a</w:t><w:br w:type="page"/></w:r></w:p>"#.to_owned(),
        closing(""),
        p("b"),
        closing(""),
        "<w:sectPr><w:type w:val=\"continuous\"/></w:sectPr>".to_owned(),
    ]
    .concat();
    let (fodt, _) = grind_docx::convert(&docx(&body, &[])).unwrap();
    let fodt = String::from_utf8(fodt).unwrap();
    let flat: String = fodt.lines().map(str::trim).collect();
    assert!(
        flat.contains(r#"<office:text><text:p>a</text:p><text:p text:style-name="P1">b</text:p><text:p/></office:text>"#),
        "{fodt}"
    );
    assert!(flat.contains(r#"<style:style style:name="P1" style:family="paragraph"><style:paragraph-properties fo:break-before="page"/>"#), "{fodt}");
}

#[test]
fn the_runs_of_one_link_are_one_link() {
    let body = r#"<w:p><w:hyperlink w:anchor="x"><w:r><w:t xml:space="preserve">plain </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r></w:hyperlink><w:bookmarkStart w:id="0" w:name="x"/><w:r><w:t xml:space="preserve"> after</w:t></w:r></w:p>"#;
    let fodt = String::from_utf8(grind_docx::convert(&docx(body, &[])).unwrap().0).unwrap();
    assert!(
        fodt.contains(r##"<text:a xlink:type="simple" xlink:href="#x">plain <text:span text:style-name="T1">bold</text:span></text:a>"##),
        "{fodt}"
    );
}

/// An embedded object is counted, and a comment cited with no range of its own is still set
/// where it is cited.
#[test]
fn an_object_is_counted_and_a_comment_without_a_range_kept_at_its_mark() {
    let comments = (
        "word/comments.xml",
        "comments",
        format!(
            r#"<w:comments xmlns:w="{W}"><w:comment w:id="5" w:author="Ada"><w:p><w:r><w:t>Here.</w:t></w:r></w:p></w:comment></w:comments>"#
        )
        .into_bytes(),
    );
    let body = r#"<w:p><w:r><w:t>See</w:t></w:r><w:r><w:object/></w:r><w:r><w:commentReference w:id="5"/></w:r></w:p>"#;
    let bytes = docx(body, &[comments]);
    let (_, report) = import(&bytes);
    assert_eq!(report.dropped.get(&Dropped::EmbeddedObject), Some(&1));
    assert_eq!(report.comments, 1);
    assert!(
        !report.dropped.contains_key(&Dropped::Comment),
        "{:?}",
        report.dropped
    );
    let fodt = String::from_utf8(grind_docx::convert(&bytes).unwrap().0).unwrap();
    assert!(
        fodt.contains("See<office:annotation><dc:creator>Ada</dc:creator><text:p>Here.</text:p></office:annotation>"),
        "{fodt}"
    );
}

/// A style that names a list but no level is at the level that names the style back.
#[test]
fn a_styles_level_is_the_one_that_names_the_style() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:styleId="Sub"><w:name w:val="Sub"/><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr></w:style>"#,
    );
    let numbering = (
        "word/numbering.xml",
        "numbering",
        format!(
            r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:numFmt w:val="decimal"/><w:lvlText w:val="%2."/><w:pStyle w:val="Sub"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>"#
        )
        .into_bytes(),
    );
    let body = [
        item(1, 0, "top"),
        r#"<w:p><w:pPr><w:pStyle w:val="Sub"/></w:pPr><w:r><w:t>under</w:t></w:r></w:p>"#
            .to_owned(),
    ]
    .concat();
    let fodt = String::from_utf8(
        grind_docx::convert(&docx(&body, &[s, numbering]))
            .unwrap()
            .0,
    )
    .unwrap();
    let flat: String = fodt.lines().map(str::trim).collect();
    assert!(
        flat.contains(r#"<text:p>top</text:p><text:list><text:list-item><text:p text:style-name="Sub">under</text:p>"#),
        "{fodt}"
    );
}

/// The grid widens for the cells a row leaves empty after its own, and a table with no grid
/// states no width.
#[test]
fn a_rows_grid_after_widens_the_table_and_a_gridless_one_has_no_width() {
    let s = styles(r#"<w:style w:type="table" w:styleId="T"><w:name w:val="T"/></w:style>"#);
    let body = r#"<w:tbl><w:tblPr><w:tblStyle w:val="T"/></w:tblPr><w:tr><w:trPr><w:gridAfter w:val="2"/></w:trPr><w:tc><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let fodt = String::from_utf8(grind_docx::convert(&docx(body, &[s])).unwrap().0).unwrap();
    assert!(
        fodt.contains(r#"<table:table-column table:number-columns-repeated="3"/>"#),
        "{fodt}"
    );
    assert!(
        fodt.contains(r#"<style:style style:name="Table1" style:family="table"><style:table-properties table:align="left""#),
        "{fodt}"
    );
}

/// A merge runs down only over the cells that continue it, and a row of nothing but grid before
/// is filled out to the grid.
#[test]
fn a_merge_stops_at_a_cell_that_does_not_continue_it() {
    let body = r#"<w:tbl><w:tblGrid><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/><w:gridCol w:w="1000"/></w:tblGrid>
        <w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>
        <w:tr><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc><w:tc><w:p/></w:tc></w:tr>
        <w:tr><w:trPr><w:gridBefore w:val="1"/></w:trPr></w:tr>
      </w:tbl>"#;
    let fodt = String::from_utf8(grind_docx::convert(&docx(body, &[])).unwrap().0).unwrap();
    assert!(!fodt.contains("number-rows-spanned"), "{fodt}");
    let rows: Vec<&str> = fodt.split("<table:table-row>").skip(1).collect();
    assert_eq!(rows.len(), 3, "{fodt}");
    assert_eq!(rows[2].matches("<table:table-cell").count(), 3, "{fodt}");
}

/// A style that changes neither its parent's stops nor its indent restates no stops.
#[test]
fn a_style_inheriting_its_parents_stops_unchanged_restates_none() {
    let s = styles(
        r#"<w:style w:type="paragraph" w:styleId="Parent"><w:name w:val="Parent"/><w:pPr><w:tabs><w:tab w:val="left" w:pos="2000"/></w:tabs><w:ind w:left="720"/></w:pPr></w:style>
           <w:style w:type="paragraph" w:styleId="Child"><w:name w:val="Child"/><w:basedOn w:val="Parent"/><w:rPr><w:b/></w:rPr></w:style>"#,
    );
    let body = r#"<w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#;
    let fodt = String::from_utf8(grind_docx::convert(&docx(body, &[s])).unwrap().0).unwrap();
    let child = fodt
        .split(r#"<style:style style:name="Child""#)
        .nth(1)
        .map(|rest| &rest[..rest.find("</style:style>").unwrap_or(rest.len())])
        .expect("the child style");
    assert!(child.contains("fo:font-weight=\"bold\""), "{fodt}");
    assert!(!child.contains("tab-stop"), "{fodt}");
    assert!(
        fodt.contains("<style:tab-stop "),
        "the parent's own: {fodt}"
    );
}
