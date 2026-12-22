// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What an imported Word document looks like on the page: hand-written WordprocessingML in, the
//! printer's display list out. Each test states one fact of `doc/docx-format.md` — what Word
//! does, by the standard, Microsoft's notes on it, or measurement — as positions, sizes,
//! colours and fills on the printed page, which is where a wrong import shows.
//!
//! The text is set in Liberation Sans, a bundled face, so every length here is the same on
//! any machine.

use std::fmt::Write as _;
use std::io::{Cursor, Write};

use grind_print::ops::{Op, Rgb};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// US Letter with one-inch margins: the text starts 72 pt from the page's left edge.
const LEFT: f32 = 72.0;
/// Liberation Sans' line at 12 points: its ascent and descent, 0.905 and 0.212 em, and its
/// line gap of 0.033 em.
const LINE: f32 = 13.8;
/// The document defaults every test starts from: 12-point Liberation Sans, nothing between
/// paragraphs.
const DEFAULTS: &str = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans"/><w:sz w:val="24"/></w:rPr></w:rPrDefault></w:docDefaults>
    <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#;

/// The parts of a test document beside its body, each the inside of its root element.
#[derive(Default)]
struct Parts<'a> {
    styles: &'a str,
    settings: &'a str,
    numbering: &'a str,
}

fn docx(body: &str, parts: &Parts) -> Vec<u8> {
    let mut rels = String::new();
    let mut files: Vec<(String, String)> = Vec::new();
    for (i, (name, root, inner)) in [
        ("styles", "styles", parts.styles),
        ("settings", "settings", parts.settings),
        ("numbering", "numbering", parts.numbering),
    ]
    .into_iter()
    .enumerate()
    {
        let _ = write!(
            rels,
            r#"<Relationship Id="rId{}" Type="{R}/{name}" Target="{name}.xml"/>"#,
            i + 1
        );
        files.push((
            format!("word/{name}.xml"),
            format!(r#"<w:{root} xmlns:w="{W}">{inner}</w:{root}>"#),
        ));
    }
    files.push((
        "_rels/.rels".into(),
        format!(
            r#"<Relationships xmlns="{PKG}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#
        ),
    ));
    files.push((
        "word/_rels/document.xml.rels".into(),
        format!(r#"<Relationships xmlns="{PKG}">{rels}</Relationships>"#),
    ));
    files.push((
        "word/document.xml".into(),
        format!(
            r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720"/></w:sectPr></w:body></w:document>"#
        ),
    ));
    let mut out = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(Cursor::new(&mut out));
        let options: zip::write::FileOptions<()> = zip::write::FileOptions::default();
        for (name, content) in &files {
            zip.start_file(name.as_str(), options).expect("a zip entry");
            zip.write_all(content.as_bytes()).expect("writing an entry");
        }
        zip.finish().expect("a finished zip");
    }
    out
}

/// One piece of text as the printer drew it.
#[derive(Clone, Debug)]
struct Drawn {
    text: String,
    x: f32,
    /// Its baseline.
    y: f32,
    width: f32,
    size: f32,
    bold: bool,
    color: Rgb,
}

/// The first page, printed.
struct Page {
    text: Vec<Drawn>,
    ops: Vec<Op>,
}

impl Page {
    /// The first piece of text holding `needle`.
    fn find(&self, needle: &str) -> &Drawn {
        self.text
            .iter()
            .find(|t| t.text.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} is not on the page: {:#?}", self.text))
    }

    /// The fills drawn under the page's text, and where.
    fn fills(&self) -> Vec<(Rgb, f32, f32, f32, f32)> {
        self.ops
            .iter()
            .filter_map(|op| match op {
                Op::Rect {
                    x,
                    y,
                    width,
                    height,
                    color,
                } => Some((*color, *x, *y, *width, *height)),
                _ => None,
            })
            .collect()
    }

    /// The colour of the fill under the point `(x, y)`, the last drawn of those that cover it.
    fn fill_at(&self, x: f32, y: f32) -> Option<Rgb> {
        self.fills()
            .into_iter()
            .rev()
            .find(|(_, fx, fy, w, h)| *fx <= x && x <= fx + w && *fy <= y && y <= fy + h)
            .map(|(color, ..)| color)
    }

    /// The fill under a piece of text.
    fn fill_under(&self, needle: &str) -> Option<Rgb> {
        let t = self.find(needle);
        self.fill_at(t.x + 1.0, t.y - 2.0)
    }

    /// Whether a rule is drawn under the text: an underline.
    fn underlined(&self, needle: &str) -> bool {
        let t = self.find(needle);
        self.ops.iter().any(|op| match op {
            Op::Line { from, to, .. } => {
                (from.1 - to.1).abs() < 0.01
                    && from.1 > t.y
                    && from.1 < t.y + t.size * 0.3
                    && from.0 < t.x + t.width
                    && to.0 > t.x
            }
            _ => false,
        })
    }
}

fn print(body: &str, parts: &Parts) -> Page {
    let (fodt, _) = grind_docx::convert(&docx(body, parts)).expect("an importable document");
    let app = grind_text::App::new();
    app.open_bytes("printed.fodt", &fodt)
        .expect("the import reads back");
    let (doc, setter) = grind_print::typeset(
        &app,
        grind_print::Fonts::bundled(),
        &grind_print::Options::default(),
    );
    let page = doc.pages.first().expect("a page");
    let text = page
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Text {
                x,
                y,
                face,
                size,
                glyphs,
                text,
                color,
                ..
            } => Some(Drawn {
                text: text.clone(),
                x: *x,
                y: *y,
                width: glyphs.iter().map(|g| g.x_advance).sum(),
                size: *size,
                bold: setter.fonts().face(*face).bold,
                color: *color,
            }),
            _ => None,
        })
        .collect();
    Page {
        text,
        ops: page.ops.clone(),
    }
}

fn styles(more: &str) -> String {
    format!("{DEFAULTS}{more}")
}

fn p(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn styled(style: &str, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#
    )
}

fn close(a: f32, b: f32, within: f32) -> bool {
    (a - b).abs() <= within
}

// ---- the space between paragraphs (§3.5) ----

const SPACED: &str = r#"<w:style w:type="paragraph" w:styleId="Spaced"><w:name w:val="Spaced"/>
    <w:pPr><w:spacing w:before="240" w:after="120"/></w:pPr></w:style>"#;

/// Two paragraphs, 6 pt after the first and 12 pt before the second, stand 12 pt apart: Word
/// keeps the larger.
#[test]
fn the_space_between_paragraphs_is_the_larger_of_the_two() {
    let styles = styles(SPACED);
    let page = print(
        &format!("{}{}", styled("Spaced", "One"), styled("Spaced", "Two")),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let gap = page.find("Two").y - page.find("One").y;
    assert!(close(gap, LINE + 12.0, 0.2), "{gap}");
}

/// With `w:doNotUseHTMLParagraphAutoSpacing` they add: 18 pt.
#[test]
fn the_compatibility_setting_adds_the_two_spaces() {
    let styles = styles(SPACED);
    let page = print(
        &format!("{}{}", styled("Spaced", "One"), styled("Spaced", "Two")),
        &Parts {
            styles: &styles,
            settings: "<w:compat><w:doNotUseHTMLParagraphAutoSpacing/></w:compat>",
            ..Parts::default()
        },
    );
    let gap = page.find("Two").y - page.find("One").y;
    assert!(close(gap, LINE + 18.0, 0.2), "{gap}");
}

/// A larger space below wins as well: 20 pt after a paragraph, 12 before the next, 20 between.
#[test]
fn a_larger_space_below_wins_over_a_smaller_one_above() {
    let styles = styles(
        r#"<w:style w:type="paragraph" w:styleId="Big"><w:name w:val="Big"/>
            <w:pPr><w:spacing w:after="400"/></w:pPr></w:style>
           <w:style w:type="paragraph" w:styleId="Heading"><w:name w:val="Heading"/>
            <w:pPr><w:spacing w:before="240"/></w:pPr></w:style>"#,
    );
    let page = print(
        &format!("{}{}", styled("Big", "Above"), styled("Heading", "Below")),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let gap = page.find("Below").y - page.find("Above").y;
    assert!(close(gap, LINE + 20.0, 0.2), "{gap}");
}

/// A compatibility setting that is switched off is no setting at all.
#[test]
fn a_compatibility_setting_switched_off_keeps_the_larger() {
    let styles = styles(SPACED);
    let page = print(
        &format!("{}{}", styled("Spaced", "One"), styled("Spaced", "Two")),
        &Parts {
            styles: &styles,
            settings: r#"<w:compat><w:doNotUseHTMLParagraphAutoSpacing w:val="0"/></w:compat>"#,
            ..Parts::default()
        },
    );
    let gap = page.find("Two").y - page.find("One").y;
    assert!(close(gap, LINE + 12.0, 0.2), "{gap}");
}

/// `w:afterAutospacing` leaves 14 pt below whatever `w:after` says, and 5 pt under
/// `w:doNotUseHTMLParagraphAutoSpacing` (`doc/docx-format.md` §3.7).
#[test]
fn autospacing_leaves_fourteen_points_or_five() {
    let body = r#"<w:p><w:pPr><w:spacing w:after="100" w:afterAutospacing="1"/></w:pPr><w:r><w:t>One</w:t></w:r></w:p><w:p><w:r><w:t>Two</w:t></w:r></w:p><w:p><w:pPr><w:spacing w:after="100" w:afterAutospacing="0"/></w:pPr><w:r><w:t>Three</w:t></w:r></w:p><w:p><w:r><w:t>Four</w:t></w:r></w:p>"#;
    let styles = styles("");
    for (settings, auto) in [
        ("", 14.0),
        (
            "<w:compat><w:doNotUseHTMLParagraphAutoSpacing/></w:compat>",
            5.0,
        ),
    ] {
        let page = print(
            body,
            &Parts {
                styles: &styles,
                settings,
                ..Parts::default()
            },
        );
        let gap = |a: &str, b: &str| page.find(b).y - page.find(a).y;
        assert!(
            close(gap("One", "Two"), LINE + auto, 0.2),
            "{}",
            gap("One", "Two")
        );
        assert!(close(gap("Three", "Four"), LINE + 5.0, 0.2), "switched off");
    }
}

// ---- tab stops through the style chain (§3.4) ----

/// The entry styles of a table of contents: a base with a right-aligned, dot-led stop at 6 in,
/// and a level that hangs its number and adds a stop of its own for the title.
const CONTENTS: &str = r#"<w:style w:type="paragraph" w:styleId="Base"><w:name w:val="Base"/>
    <w:pPr><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="8640"/></w:tabs></w:pPr></w:style>
   <w:style w:type="paragraph" w:styleId="Level"><w:name w:val="Level"/><w:basedOn w:val="Base"/>
    <w:pPr><w:tabs><w:tab w:val="left" w:pos="1440"/></w:tabs><w:ind w:left="1440" w:hanging="1080"/></w:pPr></w:style>"#;

/// A style's own stop adds to the one it inherits: the title goes to the level's stop and the
/// page number still ends at the base's, 6 in from the margin.
#[test]
fn a_styles_tab_stop_adds_to_those_it_inherits() {
    let styles = styles(CONTENTS);
    let page = print(
        &styled("Level", "2.1\tTitle\t17"),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let number = page.find("2.1");
    assert!(
        close(number.x, LEFT + 18.0, 0.5),
        "hangs to 0.25 in: {number:?}"
    );
    let title = page.find("Title");
    assert!(close(title.x, LEFT + 72.0, 0.5), "{title:?}");
    let page_number = page.find("17");
    assert!(
        close(page_number.x + page_number.width, LEFT + 432.0, 0.5),
        "ends at 6 in: {page_number:?}"
    );
}

/// The inherited stop's leader is drawn too: dots between the title and its number.
#[test]
fn an_inherited_stops_leader_is_drawn() {
    let styles = styles(CONTENTS);
    let page = print(
        &styled("Level", "2.1\tTitle\t17"),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let dots = page
        .text
        .iter()
        .find(|t| t.text.starts_with("....."))
        .unwrap_or_else(|| panic!("{:#?}", page.text));
    let (title, number) = (page.find("Title"), page.find("17"));
    assert!(dots.x >= title.x + title.width && dots.x + dots.width <= number.x + 0.01);
}

/// A stop the style clears is gone: the second tab goes to the next default stop rather than
/// to the cleared one at 4 in.
#[test]
fn a_cleared_stop_is_not_inherited() {
    let styles = styles(
        r#"<w:style w:type="paragraph" w:styleId="Base"><w:name w:val="Base"/>
            <w:pPr><w:tabs><w:tab w:val="left" w:pos="5760"/></w:tabs></w:pPr></w:style>
           <w:style w:type="paragraph" w:styleId="Child"><w:name w:val="Child"/><w:basedOn w:val="Base"/>
            <w:pPr><w:tabs><w:tab w:val="clear" w:pos="5760"/><w:tab w:val="left" w:pos="2880"/></w:tabs></w:pPr></w:style>"#,
    );
    let page = print(
        &styled("Child", "a\tb\tc"),
        &Parts {
            styles: &styles,
            settings: r#"<w:defaultTabStop w:val="720"/>"#,
            ..Parts::default()
        },
    );
    assert!(close(page.find("b").x, LEFT + 144.0, 0.5));
    let c = page.find("c");
    assert!(
        close(c.x, LEFT + 180.0, 0.5),
        "the default stop after 2 in: {c:?}"
    );
}

/// A paragraph indented further than its style still finds the style's stops where Word puts
/// them, measured from the margin rather than from its own indent.
#[test]
fn a_paragraphs_own_indent_leaves_its_styles_stops_in_place() {
    let styles = styles(
        r#"<w:style w:type="paragraph" w:styleId="Stops"><w:name w:val="Stops"/>
            <w:pPr><w:tabs><w:tab w:val="left" w:pos="4320"/></w:tabs></w:pPr></w:style>"#,
    );
    let page = print(
        r#"<w:p><w:pPr><w:pStyle w:val="Stops"/><w:ind w:left="1440"/></w:pPr><w:r><w:t xml:space="preserve">a</w:t><w:tab/><w:t>b</w:t></w:r></w:p>"#,
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert!(close(page.find("a").x, LEFT + 72.0, 0.5));
    let b = page.find("b");
    assert!(close(b.x, LEFT + 216.0, 0.5), "3 in from the margin: {b:?}");
}

/// A style that only moves its indent keeps its parent's stops in place.
#[test]
fn a_style_that_moves_its_indent_keeps_its_parents_stops_in_place() {
    let styles = styles(
        r#"<w:style w:type="paragraph" w:styleId="Base"><w:name w:val="Base"/>
            <w:pPr><w:tabs><w:tab w:val="right" w:pos="7200"/></w:tabs></w:pPr></w:style>
           <w:style w:type="paragraph" w:styleId="Inner"><w:name w:val="Inner"/><w:basedOn w:val="Base"/>
            <w:pPr><w:ind w:left="2160"/></w:pPr></w:style>"#,
    );
    let page = print(
        &styled("Inner", "x\t9"),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let nine = page.find("9");
    assert!(
        close(nine.x + nine.width, LEFT + 360.0, 0.5),
        "ends 5 in from the margin: {nine:?}"
    );
}

// ---- a table style's conditions (§6.6) ----

/// A table style with a fill and run properties for every part, in the colours the tests look
/// for.
fn table_style(extra: &str) -> String {
    let condition = |kind: &str, fill: &str, run: &str| {
        format!(
            r#"<w:tblStylePr w:type="{kind}"><w:rPr>{run}</w:rPr><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="{fill}"/></w:tcPr></w:tblStylePr>"#
        )
    };
    let mut style =
        String::from(r#"<w:style w:type="table" w:styleId="Grid"><w:name w:val="Grid"/><w:tblPr>"#);
    style.push_str(extra);
    style.push_str("</w:tblPr>");
    for (kind, fill, run) in [
        ("wholeTable", "EEEEEE", ""),
        ("band1Horz", "00AA00", "<w:i/>"),
        ("band2Horz", "00BB00", ""),
        ("band1Vert", "110000", ""),
        ("band2Vert", "220000", ""),
        ("firstCol", "0000AA", r#"<w:color w:val="00FF00"/>"#),
        ("lastCol", "0000BB", ""),
        ("firstRow", "AA0000", "<w:b/>"),
        ("lastRow", "BB0000", ""),
        ("nwCell", "123456", ""),
        ("neCell", "654321", ""),
        ("swCell", "ABCDEF", ""),
        ("seCell", "FEDCBA", ""),
    ] {
        style.push_str(&condition(kind, fill, run));
    }
    style.push_str("</w:style>");
    styles(&style)
}

/// A table of `rows` × `columns` cells, each saying where it is (`r2c3`), with `look` in its
/// `w:tblPr`.
fn table(rows: usize, columns: usize, look: &str) -> String {
    let mut out =
        format!(r#"<w:tbl><w:tblPr><w:tblStyle w:val="Grid"/>{look}</w:tblPr><w:tblGrid>"#);
    for _ in 0..columns {
        out.push_str(r#"<w:gridCol w:w="1800"/>"#);
    }
    out.push_str("</w:tblGrid>");
    for r in 1..=rows {
        out.push_str("<w:tr>");
        for c in 1..=columns {
            let _ = write!(out, "<w:tc>{}</w:tc>", p(&format!("r{r}c{c}")));
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl><w:p/>");
    out
}

const ALL: &str = r#"<w:tblLook w:firstRow="1" w:lastRow="1" w:firstColumn="1" w:lastColumn="1" w:noHBand="0" w:noVBand="0"/>"#;

fn rgb(hex: &str) -> Option<Rgb> {
    Rgb::parse(&format!("#{hex}"))
}

/// Every part shown: the corners are their own, the first and last rows and columns theirs, and
/// inside them the column bands, which Word lays over the row bands.
#[test]
fn every_part_of_a_table_takes_its_conditions_fill() {
    let styles = table_style("");
    let page = print(
        &table(5, 4, ALL),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let expected = [
        ["123456", "AA0000", "AA0000", "654321"],
        ["0000AA", "110000", "220000", "0000BB"],
        ["0000AA", "110000", "220000", "0000BB"],
        ["0000AA", "110000", "220000", "0000BB"],
        ["ABCDEF", "BB0000", "BB0000", "FEDCBA"],
    ];
    for (r, row) in expected.iter().enumerate() {
        for (c, fill) in row.iter().enumerate() {
            let cell = format!("r{}c{}", r + 1, c + 1);
            assert_eq!(page.fill_under(&cell), rgb(fill), "{cell}");
        }
    }
}

/// Run properties of every part that picks a cell out add up: a first-column cell in an odd
/// row band is green from the column and italic from the band; the header row is bold.
#[test]
fn the_run_properties_of_every_part_add_up() {
    let styles = table_style("");
    let page = print(
        &table(4, 3, ALL),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert!(page.find("r1c2").bold, "the first row is bold");
    assert!(!page.find("r2c2").bold);
    assert_eq!(
        page.find("r2c1").color,
        Rgb(0, 0xff, 0),
        "the first column's colour"
    );
    assert_eq!(
        page.find("r1c1").color,
        Rgb(0, 0xff, 0),
        "and the corner takes it too"
    );
    assert!(page.find("r1c1").bold);
    assert_eq!(page.find("r2c2").color, Rgb::BLACK);
}

/// With the first row and column shown but not the last ones, the top right cell is the first
/// row's, not a corner — a corner needs both its row and its column.
#[test]
fn a_corner_shows_only_with_both_its_row_and_column() {
    let styles = table_style("");
    let page = print(
        &table(
            3,
            3,
            r#"<w:tblLook w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="1" w:noVBand="1"/>"#,
        ),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert_eq!(page.fill_under("r1c1"), rgb("123456"));
    assert_eq!(page.fill_under("r1c3"), rgb("AA0000"));
    assert_eq!(page.fill_under("r3c1"), rgb("0000AA"));
    assert_eq!(page.fill_under("r3c3"), None, "no band, no part");
}

/// The first row beats the first column, and the first column beats the row bands.
#[test]
fn rows_beat_columns_and_columns_beat_bands() {
    let mut styles = table_style("");
    // Without corners the overlap is decided by the order alone.
    for corner in ["123456", "654321", "ABCDEF", "FEDCBA"] {
        styles = styles.replace(corner, "");
    }
    let styles = styles.replace(r#"w:fill="""#, r#"w:fill="auto""#);
    let page = print(
        &table(
            3,
            3,
            r#"<w:tblLook w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/>"#,
        ),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert_eq!(page.fill_under("r1c1"), rgb("AA0000"), "the first row's");
    assert_eq!(page.fill_under("r2c1"), rgb("0000AA"), "the first column's");
    assert_eq!(page.fill_under("r2c2"), rgb("00AA00"), "the first band's");
    assert_eq!(page.fill_under("r3c2"), rgb("00BB00"), "the second band's");
}

/// A table that states no `w:tblLook` shows its first row, its first column and its row bands,
/// as `0x04A0` does — and `wholeTable` is never shown.
#[test]
fn a_table_without_a_look_shows_the_first_row_and_column_and_row_bands() {
    let styles = table_style("");
    let page = print(
        &table(4, 3, ""),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert_eq!(page.fill_under("r1c1"), rgb("123456"));
    assert_eq!(page.fill_under("r1c3"), rgb("AA0000"));
    assert_eq!(page.fill_under("r2c1"), rgb("0000AA"));
    assert_eq!(page.fill_under("r2c2"), rgb("00AA00"));
    assert_eq!(page.fill_under("r3c3"), rgb("00BB00"));
    assert_eq!(page.fill_under("r4c3"), rgb("00AA00"), "no last row");
}

/// The first edition's hexadecimal `w:val` says the same in bits: `0x0060` is the first and the
/// last row, nothing else (no bands either: `0x0600`).
#[test]
fn the_looks_bits_say_which_parts_show() {
    let styles = table_style("");
    let page = print(
        &table(3, 3, r#"<w:tblLook w:val="0660"/>"#),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert_eq!(page.fill_under("r1c1"), rgb("AA0000"));
    assert_eq!(page.fill_under("r2c1"), None);
    assert_eq!(page.fill_under("r3c2"), rgb("BB0000"));
}

/// The bits are read only when no attribute says otherwise: here the attributes switch the first
/// row off, whatever `w:val` claims.
#[test]
fn the_looks_attributes_outrank_its_bits() {
    let styles = table_style("");
    let page = print(
        &table(
            3,
            3,
            r#"<w:tblLook w:val="0060" w:firstRow="0" w:noHBand="1" w:noVBand="1"/>"#,
        ),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert_eq!(page.fill_under("r1c2"), None);
    assert_eq!(page.fill_under("r3c2"), None, "no last row either");
}

/// A band of two rows: the second and third rows are the first band, the fourth and fifth the
/// second.
#[test]
fn a_row_band_is_as_many_rows_as_the_style_says() {
    let styles = table_style(r#"<w:tblStyleRowBandSize w:val="2"/>"#);
    let page = print(
        &table(
            5,
            2,
            r#"<w:tblLook w:firstRow="1" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/>"#,
        ),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let bands: Vec<_> = (2..=5)
        .map(|r| page.fill_under(&format!("r{r}c2")))
        .collect();
    assert_eq!(
        bands,
        [rgb("00AA00"), rgb("00AA00"), rgb("00BB00"), rgb("00BB00")]
    );
}

/// A column band size of 0 shows no column bands.
#[test]
fn a_column_band_of_no_columns_shows_none() {
    let styles = table_style(r#"<w:tblStyleColBandSize w:val="0"/>"#);
    let page = print(
        &table(
            2,
            3,
            r#"<w:tblLook w:firstRow="0" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="1" w:noVBand="0"/>"#,
        ),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert_eq!(page.fill_under("r1c1"), None);
    assert_eq!(page.fill_under("r2c2"), None);
}

/// A cell's own fill is over every condition's.
#[test]
fn a_cells_own_fill_is_over_its_conditions() {
    let styles = table_style("");
    let body = table(2, 2, ALL).replace(
        "<w:tc><w:p><w:r><w:t xml:space=\"preserve\">r1c2",
        r#"<w:tc><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/></w:tcPr><w:p><w:r><w:t xml:space="preserve">r1c2"#,
    );
    let page = print(
        &body,
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert_eq!(page.fill_under("r1c2"), rgb("FFFF00"));
    assert_eq!(page.fill_under("r1c1"), rgb("123456"));
}

/// A first row's borders: its `insideV` stands between its own cells, its `bottom` under it,
/// and the rows below have none of their own.
#[test]
fn a_conditions_borders_are_its_parts() {
    let styles = styles(
        r#"<w:style w:type="table" w:styleId="Grid"><w:name w:val="Grid"/>
            <w:tblStylePr w:type="firstRow"><w:tcPr><w:tcBorders>
              <w:bottom w:val="single" w:sz="24" w:color="FF0000"/>
              <w:insideV w:val="single" w:sz="8" w:color="0000FF"/>
            </w:tcBorders></w:tcPr></w:tblStylePr></w:style>"#,
    );
    let page = print(
        &table(2, 3, ""),
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    type Rule = (Rgb, (f32, f32), (f32, f32));
    let rules: Vec<Rule> = page
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Line {
                from, to, color, ..
            } => Some((*color, *from, *to)),
            _ => None,
        })
        .collect();
    let red: Vec<_> = rules.iter().filter(|r| r.0 == Rgb(0xff, 0, 0)).collect();
    let blue: Vec<_> = rules.iter().filter(|r| r.0 == Rgb(0, 0, 0xff)).collect();
    assert!(!red.is_empty(), "a rule under the first row: {rules:?}");
    let under = page.find("r1c1").y;
    let next = page.find("r2c1").y;
    assert!(
        red.iter()
            .all(|(_, from, to)| close(from.1, to.1, 0.01) && from.1 > under && from.1 < next),
        "{red:?}"
    );
    // Two lines between three cells, each standing only as tall as the first row.
    let between: Vec<_> = blue
        .iter()
        .filter(|(_, from, to)| close(from.0, to.0, 0.01))
        .collect();
    assert!(!between.is_empty(), "{rules:?}");
    assert!(
        between
            .iter()
            .all(|(_, from, to)| from.1.max(to.1) < next - 5.0)
    );
    let xs: std::collections::BTreeSet<i32> =
        between.iter().map(|(_, from, _)| from.0 as i32).collect();
    assert_eq!(xs.len(), 2, "{between:?}");
}

// ---- a table style's text under the paragraph's style (§6.7) ----

/// A one-cell table on a style stating 8 points, bold and centred, the cell's paragraph in
/// `Normal`, which states `normal`.
fn sized(normal: &str, settings: &str) -> Page {
    let styles = format!(
        r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans"/><w:sz w:val="20"/></w:rPr></w:rPrDefault></w:docDefaults>
           <w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/>{normal}</w:style>
           <w:style w:type="paragraph" w:styleId="Body"><w:name w:val="Body"/><w:basedOn w:val="Normal"/></w:style>
           <w:style w:type="table" w:styleId="T"><w:name w:val="T"/><w:pPr><w:jc w:val="center"/></w:pPr><w:rPr><w:b/><w:sz w:val="16"/></w:rPr></w:style>"#
    );
    print(
        &format!(
            r#"<w:tbl><w:tblPr><w:tblStyle w:val="T"/></w:tblPr><w:tblGrid><w:gridCol w:w="4320"/></w:tblGrid><w:tr><w:tc>{}{}</w:tc></w:tr></w:tbl>{}"#,
            p("cell"),
            styled("Body", "based"),
            p("body")
        ),
        &Parts {
            styles: &styles,
            settings,
            ..Parts::default()
        },
    )
}

/// `Normal`'s 12 points do not override the table style's 8 ([MS-DOCX] §2.3.1); its bold
/// reaches the cell, and outside the table `Normal` is as it says.
#[test]
fn normals_twelve_points_give_way_to_the_table_styles_size() {
    let page = sized(r#"<w:rPr><w:sz w:val="24"/></w:rPr>"#, "");
    let cell = page.find("cell");
    assert!(close(cell.size, 8.0, 0.01), "{cell:?}");
    assert!(cell.bold);
    assert!(close(page.find("body").size, 12.0, 0.01));
    assert!(!page.find("body").bold);
}

/// So do 11 points.
#[test]
fn normals_eleven_points_give_way_too() {
    let page = sized(r#"<w:rPr><w:sz w:val="22"/></w:rPr>"#, "");
    assert!(close(page.find("cell").size, 8.0, 0.01));
}

/// Any other size of `Normal`'s overrides the table style's, as a style's would.
#[test]
fn normals_fourteen_points_override_the_table_style() {
    let page = sized(r#"<w:rPr><w:sz w:val="28"/></w:rPr>"#, "");
    assert!(close(page.find("cell").size, 14.0, 0.01));
}

/// With no size of its own, `Normal` leaves the table style's over the document defaults.
#[test]
fn the_table_styles_size_is_over_the_document_defaults() {
    let page = sized("", "");
    assert!(close(page.find("cell").size, 8.0, 0.01));
    assert!(close(page.find("body").size, 10.0, 0.01));
}

/// A style based on `Normal` overrides with `Normal`'s 12 points: the exception is the default
/// paragraph style's own.
#[test]
fn a_style_based_on_normal_overrides_with_its_size() {
    let page = sized(r#"<w:rPr><w:sz w:val="24"/></w:rPr>"#, "");
    assert!(close(page.find("based").size, 12.0, 0.01));
}

/// `overrideTableStyleFontSizeAndJustification` makes `Normal` a style like any other.
#[test]
fn the_compatibility_setting_lets_normal_override() {
    let page = sized(
        r#"<w:rPr><w:sz w:val="24"/></w:rPr>"#,
        r#"<w:compat><w:compatSetting w:name="overrideTableStyleFontSizeAndJustification" w:uri="http://schemas.microsoft.com/office/word" w:val="1"/></w:compat>"#,
    );
    assert!(close(page.find("cell").size, 12.0, 0.01));
    let other = sized(
        r#"<w:rPr><w:sz w:val="24"/></w:rPr>"#,
        r#"<w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat>"#,
    );
    assert!(
        close(other.find("cell").size, 8.0, 0.01),
        "another setting is not it"
    );
}

/// `Normal`'s left alignment gives way to the table style's centring; its justification does
/// not.
#[test]
fn normals_left_alignment_gives_way_and_justification_does_not() {
    let centred = sized(r#"<w:pPr><w:jc w:val="left"/></w:pPr>"#, "");
    let cell = centred.find("cell");
    let middle = LEFT + 108.0 / 20.0 + (4320.0 - 216.0) / 40.0;
    assert!(
        close(cell.x + cell.width / 2.0, middle, 1.0),
        "centred in its cell: {cell:?}"
    );
    let justified = sized(r#"<w:pPr><w:jc w:val="both"/></w:pPr>"#, "");
    let cell = justified.find("cell");
    assert!(close(cell.x, LEFT + 108.0 / 20.0, 0.5), "{cell:?}");
}

// ---- a table of contents (§2.10) ----

/// A table of contents' entries are links in the character style `Hyperlink`, blue and
/// underlined, and Word prints them as the rest of its text; the same style on a link in the
/// body is blue and underlined.
#[test]
fn a_table_of_contents_entries_are_not_drawn_as_links() {
    let styles = styles(
        r#"<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/>
            <w:rPr><w:color w:val="0066FF"/><w:u w:val="single"/></w:rPr></w:style>"#,
    );
    let link = |text: &str| {
        format!(
            r#"<w:hyperlink w:anchor="_Toc1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>{text}</w:t></w:r></w:hyperlink>"#
        )
    };
    let body = format!(
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}</w:p><w:p>{}<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:p><w:r><w:t xml:space="preserve">See </w:t></w:r>{}</w:p><w:p><w:bookmarkStart w:id="0" w:name="_Toc1"/><w:r><w:t>Heading</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#,
        link("Introduction"),
        link("Background"),
        link("elsewhere")
    );
    let page = print(
        &body,
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    for entry in ["Introduction", "Background"] {
        assert_eq!(page.find(entry).color, Rgb::BLACK, "{entry}");
        assert!(!page.underlined(entry), "{entry}");
    }
    assert_eq!(page.find("elsewhere").color, Rgb(0, 0x66, 0xff));
    assert!(page.underlined("elsewhere"));
}

/// An entry keeps its link: the reader still gets where it points.
#[test]
fn a_table_of_contents_entry_is_still_a_link() {
    let body = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>TOC \h</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:hyperlink w:anchor="_Toc9"><w:r><w:t>Entry</w:t></w:r></w:hyperlink><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p><w:p><w:bookmarkStart w:id="0" w:name="_Toc9"/><w:r><w:t>Target</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>"#;
    let styles = styles("");
    let page = print(
        body,
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert!(
        page.ops
            .iter()
            .any(|op| matches!(op, Op::Link { href, .. } if href == "#_Toc9")),
        "{:?}",
        page.ops
    );
    assert_eq!(page.find("Entry").color, Rgb::BLACK);
}

// ---- bullets in symbol fonts (§4.3) ----

/// Wingdings' `§` is its small square, and that is what prints.
#[test]
fn a_wingdings_section_sign_prints_as_its_square() {
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/><w:lvlText w:val="§"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr><w:rPr><w:rFonts w:ascii="Wingdings" w:hAnsi="Wingdings" w:hint="default"/></w:rPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#;
    let styles = styles("");
    let page = print(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Item</w:t></w:r></w:p>"#,
        &Parts {
            styles: &styles,
            numbering,
            ..Parts::default()
        },
    );
    assert!(
        page.text.iter().any(|t| t.text.contains('▪')),
        "{:#?}",
        page.text
    );
    assert!(!page.text.iter().any(|t| t.text.contains('§')));
    assert!(close(page.find("Item").x, LEFT + 36.0, 0.5));
}

// ---- tab stops past the margin (§3.6) ----

/// A right stop half an inch past the margin is where the page number ends, in the margin.
#[test]
fn a_right_stop_past_the_margin_is_kept() {
    let styles = styles("");
    let page = print(
        r#"<w:p><w:pPr><w:tabs><w:tab w:val="right" w:pos="10080"/></w:tabs></w:pPr><w:r><w:t>Entry</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>7</w:t></w:r></w:p>"#,
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let seven = page.find("7");
    assert_eq!(page.find("Entry").y, seven.y, "one line");
    assert!(seven.x > LEFT + 468.0, "past the 468 pt line: {}", seven.x);
    assert!(seven.x < LEFT + 504.0, "and before the stop: {}", seven.x);
}

// ---- custom number formats (§4.8) ----

/// Word's `001, 002, 003, ...`, written as a `w14` choice over a decimal fallback, prints its
/// numbers padded to three digits, and goes on past them unpadded.
#[test]
fn a_custom_zero_padded_list_prints_its_zeros() {
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="9"/><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><mc:Choice Requires="w14"><w:numFmt w:val="custom" w:format="001, 002, 003, ..."/></mc:Choice><mc:Fallback><w:numFmt w:val="decimal"/></mc:Fallback></mc:AlternateContent><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="720"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="999"/></w:lvlOverride></w:num>"#;
    let item = |list: u32, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="{list}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let styles = styles("");
    let page = print(
        &[
            item(1, "Nine"),
            item(1, "Ten"),
            item(2, "Last"),
            item(2, "Past"),
        ]
        .concat(),
        &Parts {
            styles: &styles,
            numbering,
            ..Parts::default()
        },
    );
    let labels: Vec<&str> = page
        .text
        .iter()
        .map(|t| t.text.trim())
        .filter(|t| t.ends_with('.'))
        .collect();
    assert_eq!(
        labels,
        ["009.", "010.", "999.", "1000."],
        "{:#?}",
        page.text
    );
}

/// `decimalZero` pads to two digits, and the tenth item needs none.
#[test]
fn a_decimal_zero_list_prints_its_zero() {
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="9"/><w:numFmt w:val="decimalZero"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="720"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#;
    let item = |text: &str| {
        format!(
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let styles = styles("");
    let page = print(
        &[item("Nine"), item("Ten")].concat(),
        &Parts {
            styles: &styles,
            numbering,
            ..Parts::default()
        },
    );
    let labels: Vec<&str> = page
        .text
        .iter()
        .map(|t| t.text.trim())
        .filter(|t| t.ends_with('.'))
        .collect();
    assert_eq!(labels, ["09.", "10."], "{:#?}", page.text);
}

/// A level's `w:rPr` sets its labels, not its items' text: a 48 pt grey bold number in front
/// of 12 pt text, on one baseline (`doc/docx-format.md` §4.9).
#[test]
fn a_levels_run_properties_set_its_label() {
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr><w:rPr><w:b/><w:color w:val="B2B2B2"/><w:sz w:val="96"/></w:rPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#;
    let styles = styles("");
    let page = print(
        r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Item</w:t></w:r></w:p>"#,
        &Parts {
            styles: &styles,
            numbering,
            ..Parts::default()
        },
    );
    let (label, item) = (page.find("1."), page.find("Item"));
    assert_eq!(
        (label.size, label.bold, label.color),
        (48.0, true, Rgb::parse("#b2b2b2").unwrap())
    );
    assert_eq!(
        (item.size, item.bold, item.color),
        (12.0, false, Rgb::BLACK)
    );
    assert_eq!(label.y, item.y);
}

/// A heading Word does not number, at an outline level its numbered headings use, starts at
/// the margin as in Word, not at the numbered level's indent.
#[test]
fn an_unnumbered_heading_keeps_to_the_margin() {
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#;
    let styles = styles(
        r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#,
    );
    let heading = |numbered: bool, text: &str| {
        let number = if numbered {
            r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>"#
        } else {
            ""
        };
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/>{number}</w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let page = print(
        &[
            heading(false, "Abstract"),
            heading(true, "Introduction"),
            heading(true, "Method"),
        ]
        .concat(),
        &Parts {
            styles: &styles,
            numbering,
            ..Parts::default()
        },
    );
    let margin = 72.0;
    assert!(
        (page.find("Abstract").x - margin).abs() < 0.1,
        "{:#?}",
        page.text
    );
    assert!((page.find("1.").x - (margin + 18.0)).abs() < 0.1);
}

/// A condition's vertical alignment is its rows', whatever part it picks out: the first
/// column's `bottom` sets every cell of a row with a taller cell at its foot.
#[test]
fn a_conditions_vertical_alignment_is_its_rows() {
    let styles = styles(
        r#"<w:style w:type="table" w:styleId="Grid"><w:name w:val="Grid"/>
            <w:tblStylePr w:type="firstCol"><w:tcPr><w:vAlign w:val="bottom"/></w:tcPr></w:tblStylePr></w:style>"#,
    );
    let tall = "<w:tc><w:p><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r></w:p><w:p><w:r><w:t>three</w:t></w:r></w:p></w:tc>";
    let body = format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="Grid"/><w:tblLook w:firstRow="0" w:firstColumn="1" w:noHBand="1" w:noVBand="1"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc>{}</w:tc><w:tc>{}</w:tc>{tall}</w:tr></w:tbl><w:p/>"#,
        p("first"),
        p("middle")
    );
    let page = print(
        &body,
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    let foot = page.find("three").y;
    assert!(close(page.find("first").y, foot, 0.5));
    assert!(
        close(page.find("middle").y, foot, 0.5),
        "the second column too"
    );
}

/// A header row drawn as the specification's own tables are: the style's first row grey and
/// set at its foot, the body rows white.
#[test]
fn a_shaded_header_row_is_grey_and_set_at_its_foot() {
    let styles = styles(
        r#"<w:style w:type="table" w:styleId="Shaded"><w:name w:val="Shaded"/>
            <w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4"/><w:left w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/><w:right w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/><w:insideV w:val="single" w:sz="4"/></w:tblBorders></w:tblPr>
            <w:tblStylePr w:type="firstRow"><w:rPr><w:b/></w:rPr><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="D9D9D9"/><w:vAlign w:val="bottom"/></w:tcPr></w:tblStylePr></w:style>"#,
    );
    let body = format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="Shaded"/><w:tblLook w:val="04A0" w:firstRow="1" w:lastRow="0" w:firstColumn="1" w:lastColumn="0" w:noHBand="0" w:noVBand="1"/></w:tblPr><w:tblGrid><w:gridCol w:w="1500"/><w:gridCol w:w="1500"/></w:tblGrid><w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc>{}</w:tc><w:tc><w:p><w:r><w:t>Long</w:t><w:br/><w:t>heading</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc>{}</w:tc><w:tc>{}</w:tc></w:tr></w:tbl><w:p/>"#,
        p("Date"),
        p("today"),
        p("text")
    );
    let page = print(
        &body,
        &Parts {
            styles: &styles,
            ..Parts::default()
        },
    );
    assert_eq!(page.fill_under("Date"), rgb("D9D9D9"));
    assert_eq!(page.fill_under("heading"), rgb("D9D9D9"));
    assert_eq!(page.fill_under("today"), None);
    assert!(page.find("Date").bold && !page.find("today").bold);
    assert!(close(page.find("Date").y, page.find("heading").y, 0.5));
}
