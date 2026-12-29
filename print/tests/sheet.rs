// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A spreadsheet's pages against LibreOffice's (26.2.5.2 and 26.8.3.1) of the same documents:
//! which cells are on each, and where the first of them is (`doc/ods-format.md` §3.8). What is
//! expected was read out of the PDFs `soffice --convert-to pdf` wrote.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use grind_print::ops::{Document, Mark, Op};
use grind_print::{Fonts, Options, Typesetter, export_sheets, typeset_sheets};
use grind_sheet::App;

const NAMES: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0""#;

/// A sheet of rows 0.5 cm high and columns 2.5 cm wide, each cell saying its own name.
#[derive(Clone, Default)]
struct Table {
    name: &'static str,
    rows: u32,
    cols: u32,
    attributes: &'static str,
    /// The rows and the columns that repeat, 0-based, both ends in.
    repeat: [Option<(u32, u32)>; 2],
    /// The row and the column with a page break before it.
    breaks: [Option<u32>; 2],
    hidden_rows: u32,
    /// Only these cells hold anything.
    only: Option<&'static [(u32, u32)]>,
}

fn table(rows: u32, cols: u32) -> Table {
    Table {
        name: "S",
        rows,
        cols,
        ..Table::default()
    }
}

fn cell_name(row: u32, col: u32) -> String {
    format!("{}{}", char::from(b'A' + col as u8), row + 1)
}

impl Table {
    fn xml(&self) -> String {
        let Table {
            name, attributes, ..
        } = self;
        let mut out =
            format!(r#"<table:table table:name="{name}" table:style-name="ta" {attributes}>"#);
        let [repeat_rows, repeat_cols] = self.repeat;
        let [row_break, col_break] = self.breaks;
        let wrap = |out: &mut String, tag: &str, at: Option<u32>, line: u32, close: &str| {
            if at == Some(line) {
                let _ = write!(out, "<{close}table:table-header-{tag}>");
            }
        };
        for col in 0..self.cols {
            wrap(&mut out, "columns", repeat_cols.map(|r| r.0), col, "");
            let style = if col_break == Some(col) { "cb" } else { "co" };
            let _ = write!(out, r#"<table:table-column table:style-name="{style}"/>"#);
            wrap(&mut out, "columns", repeat_cols.map(|r| r.1), col, "/");
        }
        for row in 0..self.rows {
            wrap(&mut out, "rows", repeat_rows.map(|r| r.0), row, "");
            let style = if row_break == Some(row) { "rb" } else { "ro" };
            let hidden = if row < self.hidden_rows {
                r#" table:visibility="collapse""#
            } else {
                ""
            };
            let _ = write!(
                out,
                r#"<table:table-row table:style-name="{style}"{hidden}>"#
            );
            for col in 0..self.cols {
                if self.only.is_none_or(|only| only.contains(&(row, col))) {
                    let name = cell_name(row, col);
                    let _ = write!(
                        out,
                        r#"<table:table-cell office:value-type="string"><text:p>{name}</text:p></table:table-cell>"#
                    );
                } else {
                    out.push_str("<table:table-cell/>");
                }
            }
            out.push_str("</table:table-row>");
            wrap(&mut out, "rows", repeat_rows.map(|r| r.1), row, "/");
        }
        out.push_str("</table:table>");
        out
    }
}

/// A4 with 2 cm margins unless `layout` states its own, and `layout`'s attributes, with these headers in the master page.
fn document(tables: &[Table], layout: &str, marginals: &str, master: &str) -> App {
    let tables: String = tables.iter().map(Table::xml).collect();
    let row = |name: &str, before: &str| {
        format!(
            r#"<style:style style:name="{name}" style:family="table-row"><style:table-row-properties style:row-height="0.5cm" fo:break-before="{before}" style:use-optimal-row-height="false"/></style:style>"#
        )
    };
    let col = |name: &str, before: &str| {
        format!(
            r#"<style:style style:name="{name}" style:family="table-column"><style:table-column-properties fo:break-before="{before}" style:column-width="2.5cm"/></style:style>"#
        )
    };
    let size = if layout.contains("fo:margin") {
        ""
    } else {
        r#"fo:page-width="21cm" fo:page-height="29.7cm" fo:margin="2cm""#
    };
    let source = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document {NAMES} office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:automatic-styles>{}{}{}{}<style:style style:name="ta" style:family="table" style:master-page-name="Default"><style:table-properties table:display="true"/></style:style><style:page-layout style:name="pm1"><style:page-layout-properties {size} {layout}/>{marginals}</style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Default" style:page-layout-name="pm1">{master}</style:master-page></office:master-styles><office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document>"#,
        col("co", "auto"),
        col("cb", "page"),
        row("ro", "auto"),
        row("rb", "page"),
    );
    let app = App::new();
    app.open_bytes("test.fods", source.as_bytes()).unwrap();
    app
}

fn printed(app: &App) -> Document {
    let options = Options {
        title: Some("test".to_owned()),
        ..Options::default()
    };
    let setter = Typesetter::new(Fonts::bundled());
    typeset_sheets(app, &setter, &options, None).unwrap()
}

/// The runs of consecutive numbers in `lines`: `1-2,52-100`.
fn runs(lines: &BTreeSet<u32>, say: impl Fn(u32) -> String) -> String {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &line in lines {
        match out.last_mut() {
            Some((_, last)) if *last + 1 == line => *last = line,
            _ => out.push((line, line)),
        }
    }
    let run = |(first, last): &(u32, u32)| {
        if first == last {
            say(*first)
        } else {
            format!("{}-{}", say(*first), say(*last))
        }
    };
    out.iter().map(run).collect::<Vec<_>>().join(",")
}

/// What cells are on each page, by the names they hold: `A-F 1-51`.
fn contents(doc: &Document) -> String {
    let page = |page: &std::sync::Arc<grind_print::ops::Page>| {
        let (mut cols, mut rows) = (BTreeSet::new(), BTreeSet::new());
        for op in &page.ops {
            if let Op::Text { text, .. } = op
                && let Some(row) = text.get(1..).and_then(|row| row.parse().ok())
            {
                cols.insert(u32::from(text.as_bytes()[0]));
                rows.insert(row);
            }
        }
        let letter = |c: u32| char::from(c as u8).to_string();
        format!(
            "{} {}",
            runs(&cols, letter),
            runs(&rows, |row| row.to_string())
        )
    };
    doc.pages.iter().map(page).collect::<Vec<_>>().join("; ")
}

fn said(doc: &Document, page: usize) -> Vec<&str> {
    let texts = doc.pages[page].ops.iter().filter_map(|op| match op {
        Op::Text { text, .. } => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

#[test]
fn each_page_holds_the_cells_libreoffices_does() {
    let big = table(60, 10);
    let broken = Table {
        breaks: [Some(5), Some(2)],
        ..big.clone()
    };
    let ranged = |table: Table, attributes| Table {
        attributes,
        ..table
    };
    let heads = |table: Table, first, last| Table {
        repeat: [Some((first, last)), None],
        ..table
    };
    let fit = r#"style:scale-to-pages="1""#;
    let one_across = r#"style:scale-to-X="1" style:scale-to-Y="0""#;
    for (layout, tables, pages) in [
        (
            "",
            vec![big.clone()],
            "A-F 1-51; A-F 52-60; G-J 1-51; G-J 52-60",
        ),
        (
            r#"style:print-page-order="ltr""#,
            vec![big.clone()],
            "A-F 1-51; G-J 1-51; A-F 52-60; G-J 52-60",
        ),
        (one_across, vec![big.clone()], "A-J 1-60"),
        (
            r#"style:scale-to-X="2" style:scale-to-Y="1""#,
            vec![big.clone()],
            "A-H 1-60; I-J 1-60",
        ),
        (
            r#"style:scale-to-pages="2""#,
            vec![big.clone()],
            "A-H 1-60; I-J 1-60",
        ),
        // The number of pages outranks the percentage.
        (
            r#"style:scale-to="50%" style:scale-to-pages="1""#,
            vec![big.clone()],
            "A-J 1-60",
        ),
        (
            r#"style:scale-to="50%""#,
            vec![broken.clone()],
            "A-B 1-5; A-B 6-60; C-J 1-5; C-J 6-60",
        ),
        (one_across, vec![broken.clone()], "A-J 1-5; A-J 6-60"),
        (fit, vec![broken], "A-J 1-60"),
        (
            "",
            vec![heads(table(120, 3), 0, 1)],
            "A-C 1-51; A-C 1-2,52-100; A-C 1-2,101-120",
        ),
        (
            "",
            vec![Table {
                repeat: [None, Some((0, 0))],
                ..table(3, 20)
            }],
            "A-F 1-3; A,G-K 1-3; A,L-P 1-3; A,Q-T 1-3",
        ),
        (
            "",
            vec![ranged(
                big.clone(),
                r#"table:print-ranges="S.B2:S.C4 S.E5:S.E6""#,
            )],
            "B-C 2-4; E 5-6",
        ),
        (
            "",
            vec![ranged(
                heads(table(120, 3), 110, 111),
                r#"table:print-ranges="S.A10:S.C100""#,
            )],
            "A-C 10-60; A-C 61-100",
        ),
        (
            "",
            vec![ranged(
                heads(table(10, 2), 0, 0),
                r#"table:print-ranges="S.A1:S.B100""#,
            )],
            "A-B 1-10",
        ),
        (
            fit,
            vec![ranged(big, r#"table:print-ranges="S.A1:S.J5 S.A10:S.C60""#)],
            "A-J 1-5; A-C 10-60",
        ),
        (
            "",
            vec![Table {
                hidden_rows: 3,
                ..table(60, 2)
            }],
            "A-B 4-54; A-B 55-60",
        ),
        // The pages between with nothing on them are not there.
        (
            "",
            vec![Table {
                only: Some(&[(0, 0), (165, 2)]),
                ..table(170, 3)
            }],
            "A 1; C 166",
        ),
        (
            "",
            vec![
                ranged(table(3, 2), r#"table:print="false""#),
                Table {
                    name: "T",
                    ..table(2, 1)
                },
            ],
            "A 1-2",
        ),
    ] {
        let app = document(&tables, layout, "", "");
        assert_eq!(
            contents(&printed(&app)),
            pages,
            "{layout} {}",
            tables[0].attributes
        );
    }
}

#[test]
fn the_first_cell_is_where_libreoffice_puts_it() {
    let trimmed = Table {
        attributes: r#"table:print-ranges="S.A1:S.T200""#,
        ..table(3, 2)
    };
    for (layout, table, at) in [
        ("", table(60, 10), (57.69, 67.44, 10.0)),
        (
            r#"style:scale-to-pages="1""#,
            table(60, 10),
            (57.34, 64.01, 6.8),
        ),
        (
            r#"style:scale-to-X="2" style:scale-to-Y="1""#,
            table(60, 10),
            (57.54, 65.87, 8.5),
        ),
        (r#"style:scale-to="50%""#, table(3, 2), (57.19, 62.07, 5.0)),
        (
            r#"style:table-centering="both""#,
            table(3, 2),
            (227.79, 410.43, 10.0),
        ),
        (
            r#"style:table-centering="both" style:print="headers grid""#,
            table(3, 2),
            (241.94, 416.81, 10.0),
        ),
        (r#"style:scale-to-pages="1""#, trimmed, (57.05, 60.64, 3.7)),
    ] {
        let doc = printed(&document(&[table], layout, "", ""));
        let first = doc.pages[0].ops.iter().find_map(|op| match op {
            Op::Text {
                x, y, size, text, ..
            } if text == "A1" => Some((*x, *y, *size)),
            _ => None,
        });
        let (x, y, size) = first.expect("A1 is on the first page");
        assert!(
            (x - at.0).abs() < 0.6 && (y - at.1).abs() < 0.6 && (size - at.2).abs() < 0.02,
            "{layout}: {x} {y} {size}, not {at:?}"
        );
    }
}

const MARGINALS: &str = r#"<style:header-style><style:header-footer-properties fo:min-height="0.75cm" fo:margin-left="0cm" fo:margin-right="0cm" fo:margin-bottom="0.25cm"/></style:header-style><style:footer-style><style:header-footer-properties fo:min-height="0.75cm" fo:margin-top="0.25cm"/></style:footer-style>"#;

#[test]
fn a_header_is_filled_for_its_page_and_numbers_count_on() {
    let master = "<style:header><style:region-left><text:p><text:sheet-name>?</text:sheet-name>\
        </text:p></style:region-left><style:region-right><text:p><text:title>?</text:title>\
        </text:p></style:region-right></style:header><style:header-first><text:p>First</text:p>\
        </style:header-first><style:footer><text:p>Page <text:page-number>1</text:page-number> of \
        <text:page-count>9</text:page-count></text:p></style:footer><style:footer-left><text:p>Even\
        </text:p></style:footer-left>";
    let tables = [
        table(60, 1),
        Table {
            name: "T",
            ..table(60, 1)
        },
    ];
    let layout = r#"style:first-page-number="3" style:num-format="i""#;
    let doc = printed(&document(&tables, layout, MARGINALS, master));
    // 0.75 cm less at either end: 48 rows a page, where it was 51.
    assert_eq!(contents(&doc), "A 1-48; A 49-60; A 1-48; A 49-60");
    assert_eq!(said(&doc, 0)[..5], ["First", "Page ", "iii", " of ", "iv"]);
    assert_eq!(said(&doc, 1)[..3], ["S", "test", "Even"]);
    assert_eq!(said(&doc, 2)[..4], ["T", "test", "Page ", "v"]);
    let left_out = document(&tables[..1], "", MARGINALS, "");
    assert_eq!(
        said(&printed(&left_out), 0)[0],
        "A1",
        "nothing to say in it"
    );
}

#[test]
fn a_reader_hears_each_cell_once_and_nothing_of_the_page() {
    let heads = Table {
        repeat: [Some((0, 0)), None],
        ..table(60, 1)
    };
    let doc = printed(&document(&[heads], r#"style:print="headers""#, "", ""));
    let read = doc.pages.iter().flat_map(|page| &page.ops);
    let read: Vec<&str> = read
        .filter_map(|op| match op {
            Op::Text {
                text,
                mark: Mark::Content(_),
                ..
            } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(read.len(), 60);
    assert_eq!(doc.structure.len(), 60);
    assert!(
        said(&doc, 1).starts_with(&["A1"]),
        "drawn again all the same"
    );
}

#[test]
fn a_document_with_nothing_in_it_is_one_empty_page() {
    let app = App::new();
    let doc = printed(&app);
    assert_eq!((doc.pages.len(), contents(&doc)), (1, " ".to_owned()));
    let (pdf, report) = export_sheets(&app, Fonts::bundled(), &Options::default(), None).unwrap();
    assert_eq!(report.pages, 1);
    assert_eq!(report.page.iso_name().as_deref(), Some("A4"));
    assert!(pdf.starts_with(b"%PDF"));
}

#[test]
fn a_sheet_asked_for_prints_even_when_it_is_hidden() {
    let tables = [
        table(1, 1),
        Table {
            name: "T",
            attributes: r#"table:print="false""#,
            ..table(2, 2)
        },
    ];
    let app = document(&tables, "", "", "");
    app.set_sheet_hidden(1, true).unwrap();
    let setter = Typesetter::new(Fonts::bundled());
    let only = |sheet| typeset_sheets(&app, &setter, &Options::default(), sheet).unwrap();
    assert_eq!(contents(&only(None)), "A 1");
    assert_eq!(contents(&only(Some(1))), "A-B 1-2");
}

#[test]
fn the_paper_asked_for_keeps_the_files_margins_and_way_up() {
    let layout = r#"fo:page-width="29.7cm" fo:page-height="21cm" fo:margin="1cm""#;
    let app = document(&[table(60, 1)], layout, "", "");
    let options = Options {
        paper: grind_core::page::PageGeometry::paper("a5"),
        ..Options::default()
    };
    let (_, report) = export_sheets(&app, Fonts::bundled(), &options, None).unwrap();
    assert!((report.page.width - 210.0).abs() < 0.1 && (report.page.height - 148.0).abs() < 0.1);
    assert_eq!(report.pages, 3, "12.8 cm is 25 rows");
}

/// How many pages LibreOffice makes of each vendored document that is not one page, less the
/// blank ones it adds for text running over the edge or a chart it does not draw there.
const PAGES: [(&str, usize); 8] = [
    ("Quarterly Sales Report", 7),
    ("Sales Dashboard", 2),
    ("aggregate", 3),
    ("minimal", 2),
    ("minimal-with-styles", 2),
    ("rules-beside-bars", 3),
    ("rules-past-the-data", 4),
    ("spreadsheet", 2),
];

#[test]
fn a_vendored_document_has_as_many_pages_as_in_libreoffice() {
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sheet/tests/data");
    let mut seen = 0;
    for dir in ["kb", "samples"] {
        for entry in std::fs::read_dir(data.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            if path.extension().is_some_and(|ext| ext == "csv") {
                continue;
            }
            let expected = PAGES.iter().find(|(own, _)| *own == name);
            let expected = expected.map_or(1, |(_, pages)| *pages);
            let app = App::new();
            app.open_file(&path).unwrap();
            assert_eq!(printed(&app).pages.len(), expected, "{name}");
            seen += 1;
        }
    }
    assert!(seen >= 20, "{seen}");
}

#[test]
fn a_data_bar_is_printed_behind_its_number_or_without_it() {
    use grind_sheet::{CellValue, DataBar, Pos};
    let app = App::new();
    for row in 0..3 {
        app.set_cell(0, Pos::new(row, 0), CellValue::Number(f64::from(row) + 1.0))
            .unwrap();
    }
    let bar = DataBar::over(Pos::new(0, 0), Pos::new(2, 0), "#4a86c8");
    let alone = DataBar {
        show_value: false,
        ..bar.clone()
    };
    app.set_bars(0, vec![bar]).unwrap();
    let doc = printed(&app);
    let ops = &doc.pages[0].ops;
    let widths: Vec<f32> = (ops.iter())
        .filter_map(|op| match op {
            Op::Shade { width, .. } => Some(*width),
            _ => None,
        })
        .collect();
    let [one, two, three] = widths[..] else {
        panic!("{widths:?}");
    };
    assert!(
        (two - 2.0 * one).abs() < 0.3 && (three - 3.0 * one).abs() < 0.3,
        "{widths:?}"
    );
    let number = |op: &Op| matches!(op, Op::Text { text, .. } if text == "3");
    let last_text = ops.iter().position(number);
    let last_bar = ops.iter().rposition(|op| matches!(op, Op::Shade { .. }));
    assert!(last_bar < last_text, "the bars are behind the numbers");
    let furniture = ["Sheet1", "Page ", "1"];
    assert_eq!(said(&doc, 0), [&furniture[..], &["1", "2", "3"]].concat());

    app.set_bars(0, vec![alone]).unwrap();
    let doc = printed(&app);
    assert_eq!(said(&doc, 0), furniture);
    let shades = |op: &&Op| matches!(op, Op::Shade { .. });
    assert_eq!(doc.pages[0].ops.iter().filter(shades).count(), 3);
}
