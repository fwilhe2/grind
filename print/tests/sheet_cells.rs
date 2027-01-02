// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where the text, borders, fills, checkboxes and charts of a sheet's cells are on its pages,
//! against numbers worked out from the sheet's own sizes: every column an inch wide, every row
//! half an inch high, the margins an inch.

use std::fmt::Write as _;

use grind_core::layout::Metrics;
use grind_core::style::TextStyle;
use grind_print::ops::{Element, Mark, Op, Rgb};
use grind_print::{Fonts, Options, Typesetter, typeset_sheets};
use grind_sheet::chart::{ChartKind, Spec};
use grind_sheet::{App, CellValue, Checkbox, DataBar, Pos};

const NAMES: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0""#;

/// Points: a column, a row, a margin, and the room between a cell's edge and its text.
const WIDE: f32 = 72.0;
const HIGH: f32 = 36.0;
const MARGIN: f32 = 72.0;
const PAD: f32 = 0.35 * 72.0 / 25.4;

/// The cells of one sheet, `|` between them and a line a row, each as `style:text`, `style:=1.5`
/// for a number, or nothing. A style is the cell, paragraph and text properties its name has in
/// `styles`. The page prints `shows` and has `layout`'s attributes.
fn sheet(styles: &[(&str, &str)], cells: &str, shows: &str, layout: &str) -> App {
    open(&source(styles, cells, shows, layout))
}

fn open(source: &str) -> App {
    let app = App::new();
    app.open_bytes("test.fods", source.as_bytes()).unwrap();
    app
}

fn source(styles: &[(&str, &str)], cells: &str, shows: &str, layout: &str) -> String {
    let mut named = String::new();
    for (name, says) in styles {
        let _ = write!(
            named,
            r#"<style:style style:name="{name}" style:family="table-cell">{says}</style:style>"#
        );
    }
    let cell = |cell: &str| {
        let (style, says) = cell.trim().split_once(':').unwrap_or(("", cell.trim()));
        let style = if style.is_empty() {
            String::new()
        } else {
            format!(r#" table:style-name="{style}""#)
        };
        if says.is_empty() {
            return format!("<table:table-cell{style}/>");
        }
        if let Some(number) = says.strip_prefix('=') {
            return format!(
                r#"<table:table-cell{style} office:value-type="float" office:value="{number}"/>"#
            );
        }
        let lines = says.replace('/', "</text:p><text:p>");
        format!(
            r#"<table:table-cell{style} office:value-type="string"><text:p>{lines}</text:p></table:table-cell>"#
        )
    };
    let mut rows = String::new();
    for row in cells.lines() {
        let cells: String = row.split('|').map(cell).collect();
        let _ = write!(
            rows,
            r#"<table:table-row table:style-name="ro">{cells}</table:table-row>"#
        );
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document {NAMES} office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:automatic-styles><style:style style:name="co" style:family="table-column"><style:table-column-properties style:column-width="1in"/></style:style><style:style style:name="ro" style:family="table-row"><style:table-row-properties style:row-height="0.5in" style:use-optimal-row-height="false"/></style:style><style:style style:name="ta" style:family="table" style:master-page-name="Default"><style:table-properties table:display="true"/></style:style>{named}<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin="1in" style:print="{shows}" {layout}/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Default" style:page-layout-name="pm1"/></office:master-styles><office:body><office:spreadsheet><table:table table:name="S" table:style-name="ta"><table:table-column table:style-name="co" table:number-columns-repeated="26"/>{rows}</table:table></office:spreadsheet></office:body></office:document>"#
    )
}

fn setter() -> Typesetter {
    Typesetter::new(Fonts::bundled())
}

/// What is on each page.
fn pages(app: &App) -> Vec<Vec<Op>> {
    let doc = typeset_sheets(app, &setter(), &Options::default(), None).unwrap();
    doc.pages.iter().map(|page| page.ops.clone()).collect()
}

fn page(app: &App) -> Vec<Op> {
    let mut pages = pages(app);
    assert_eq!(pages.len(), 1);
    pages.remove(0)
}

/// The left, top, right and bottom of a cell on the first page.
fn cell(row: u8, col: u8) -> [f32; 4] {
    let (x, y) = (
        MARGIN + f32::from(col) * WIDE,
        MARGIN + f32::from(row) * HIGH,
    );
    [x, y, x + WIDE, y + HIGH]
}

#[track_caller]
fn near(is: f32, should: f32, what: &str) {
    assert!((is - should).abs() < 0.03, "{what}: {is}, not {should}");
}

/// Where a text starts, where its baseline is, how wide it is, its size and colour.
#[derive(Clone, Copy, Debug)]
struct Said {
    x: f32,
    y: f32,
    wide: f32,
    size: f32,
    color: Rgb,
}

#[track_caller]
fn said(ops: &[Op], what: &str) -> Said {
    let found = ops.iter().find_map(|op| match op {
        Op::Text {
            x,
            y,
            size,
            glyphs,
            text,
            color,
            ..
        } if text == what => Some(Said {
            x: *x,
            y: *y,
            wide: glyphs.iter().map(|glyph| glyph.x_advance).sum(),
            size: *size,
            color: *color,
        }),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("{what:?} is not in {ops:?}"))
}

/// How far a line of `size` points is from its top to its baseline, and to the next.
fn line(size: f32) -> (f32, f32) {
    let style = TextStyle {
        font_family: Some("Liberation Sans".to_owned()),
        font_size: Some(format!("{size}pt")),
        ..TextStyle::default()
    };
    (setter().ascent(&style), setter().line_height(&style))
}

/// The box each text is clipped to, or `None` for one that shows whole.
fn clip_of(ops: &[Op], what: &str) -> Option<[f32; 4]> {
    let mut open = Vec::new();
    for op in ops {
        match op {
            Op::Clip {
                x,
                y,
                width,
                height,
            } => open.push(Some([*x, *y, x + width, y + height])),
            Op::Turn { .. } => open.push(None),
            Op::Restore => {
                open.pop().expect("something to restore");
            }
            Op::Text { text, .. } if text == what => return open.into_iter().flatten().next_back(),
            _ => {}
        }
    }
    panic!("{what:?} is not in {ops:?}");
}

#[track_caller]
fn same_box(is: Option<[f32; 4]>, should: [f32; 4], what: &str) {
    let is = is.unwrap_or_else(|| panic!("{what} is not cut"));
    for (is, should) in is.into_iter().zip(should) {
        near(is, should, what);
    }
}

/// Every line drawn: from, to, its width and its colour.
fn lines(ops: &[Op]) -> Vec<([f32; 4], f32, Rgb)> {
    ops.iter()
        .filter_map(|op| match op {
            Op::Line {
                from,
                to,
                width,
                color,
            } => Some(([from.0, from.1, to.0, to.1], *width, *color)),
            _ => None,
        })
        .collect()
}

#[track_caller]
fn same_lines(is: &[([f32; 4], f32, Rgb)], should: &[[f32; 4]]) {
    assert_eq!(is.len(), should.len(), "{is:?}");
    for (is, should) in is.iter().zip(should) {
        for (a, b) in is.0.iter().zip(should) {
            near(*a, *b, &format!("{:?}, not {should:?}", is.0));
        }
    }
}

const LEFT: &str = r#"<style:paragraph-properties fo:text-align="start"/>"#;
const CENTER: &str = r#"<style:table-cell-properties style:vertical-align="middle"/><style:paragraph-properties fo:text-align="center"/>"#;
const RIGHT: &str = r#"<style:table-cell-properties style:vertical-align="top"/><style:paragraph-properties fo:text-align="end"/>"#;

#[test]
fn text_is_where_its_cell_aligns_it() {
    let indented = |align: &str| {
        format!(r#"<style:paragraph-properties fo:text-align="{align}" fo:margin-left="0.1in"/>"#)
    };
    let styles = [
        ("l", LEFT),
        ("c", CENTER),
        ("r", RIGHT),
        ("il", &indented("start")),
        ("ir", &indented("end")),
    ];
    let ops = page(&sheet(
        &styles,
        "l:one|c:two|r:three\nil:four|ir:five|:=6",
        "",
        "",
    ));
    let (ascent, tall) = line(10.0);
    let [top, middle, bottom] = [
        PAD + ascent,
        (HIGH - tall) / 2.0 + ascent,
        HIGH - PAD - tall + ascent,
    ];
    for (what, (row, col), start, down) in [
        ("one", (0, 0), 0.0, bottom),
        ("two", (0, 1), 0.5, middle),
        ("three", (0, 2), 1.0, top),
        ("four", (1, 0), 0.0, bottom),
        ("five", (1, 1), 1.0, bottom),
        ("6", (1, 2), 1.0, bottom),
    ] {
        let [left, above, ..] = cell(row, col);
        let text = said(&ops, what);
        let indent = match what {
            "four" => 7.2,
            "five" => -7.2,
            _ => 0.0,
        };
        let room = WIDE - 2.0 * PAD - text.wide;
        near(text.x, left + PAD + start * room + indent, what);
        near(text.y, above + down, what);
        near(text.size, 10.0, what);
        assert_eq!(clip_of(&ops, what), None, "{what}");
    }
}

#[test]
fn lines_under_and_through_text_are_as_long_as_it_is() {
    let both = r##"<style:text-properties fo:font-size="20pt" fo:color="#336699" style:text-underline-style="solid" style:text-line-through-style="solid"/>"##;
    let ops = page(&sheet(&[("u", both)], "u:word", "", ""));
    let text = said(&ops, "word");
    let blue = Rgb(0x33, 0x66, 0x99);
    assert_eq!((text.size, text.color), (20.0, blue));
    let drawn = lines(&ops);
    let at = |down: f32| [text.x, text.y + down, text.x + text.wide, text.y + down];
    same_lines(&drawn, &[at(2.4), at(-6.0)]);
    for (_, width, color) in drawn {
        near(width, 1.2, "a line's width");
        assert_eq!(color, blue);
    }
}

/// Text runs on over the empty cells beside it, on the side its alignment leaves, and is cut at
/// the first that is not empty.
#[test]
fn long_text_runs_on_over_empty_cells() {
    let long = "a text much too long for the cell it is in, or the two beside it, or four of them";
    let [first, .., bottom] = cell(0, 0);
    let top = MARGIN;
    for (style, row, from, to) in [
        ("l", format!("|l:{long}||:x"), 1.0, 3.0),
        ("r", format!(":x||r:{long}|"), 1.0, 3.0),
        ("c", format!(":x||c:{long}||:y"), 1.0, 4.0),
        ("c", format!(":x|c:{long}||:y"), 1.0, 3.0),
        ("l", format!("|l:{long}|:=1"), 1.0, 2.0),
        ("l", format!("|l:{long}||||:x"), 1.0, 5.0),
        ("r", format!(":x||||r:{long}|"), 1.0, 5.0),
        // Nothing is left of the first column.
        ("r", format!("|r:{long}|"), 0.0, 2.0),
    ] {
        let app = sheet(&[("l", LEFT), ("c", CENTER), ("r", RIGHT)], &row, "", "");
        let ops = page(&app);
        let bounds = [first + from * WIDE, top, first + to * WIDE, bottom];
        same_box(clip_of(&ops, long), bounds, &format!("{style} in {row}"));
    }
    // Room enough beside it, and it is whole.
    let ops = page(&sheet(
        &[("l", LEFT)],
        "l:rather more than fits||:x",
        "",
        "",
    ));
    assert!(said(&ops, "rather more than fits").wide > WIDE);
    assert_eq!(clip_of(&ops, "rather more than fits"), None);
    // A merged neighbour is in the way though it is empty, and merged text has its own cell.
    let app = sheet(&[("l", LEFT)], &format!("l:{long}||\n||"), "", "");
    app.merge(0, Pos::new(0, 1), Pos::new(1, 1)).unwrap();
    same_box(clip_of(&page(&app), long), cell(0, 0), "beside a merge");
    let app = sheet(&[("l", LEFT)], &format!("l:{long}||:x\n||"), "", "");
    app.merge(0, Pos::new(0, 0), Pos::new(1, 0)).unwrap();
    let [x0, y0, x1, y1] = cell(0, 0);
    same_box(
        clip_of(&page(&app), long),
        [x0, y0, x1, y1 + HIGH],
        "merged",
    );
}

/// A number never runs on: it says less, then `###`; a column a little too narrow takes its padding.
#[test]
fn a_number_stays_in_its_cell() {
    // Six digits are 70.7 of the 72 points.
    let big = r#"<style:text-properties fo:font-size="21.2pt"/>"#;
    let app = sheet(
        &[("b", big)],
        "|b:=3.14159265|\n|b:=123456789012|\n|b:=123456|",
        "",
        "",
    );
    let ops = page(&app);
    let texts: Vec<&str> = (ops.iter())
        .filter_map(|op| match op {
            Op::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let [short, big, tight] = texts[..] else {
        panic!("{texts:?}")
    };
    assert!(short.starts_with("3.14") && short.len() < 10, "{short}");
    assert!(big == "###" || big.contains('E'), "{big}");
    assert_eq!(tight, "123456");
    for (row, what) in [(0, short), (1, big), (2, tight)] {
        let text = said(&ops, what);
        let [left, _, right, _] = cell(row, 1);
        let pad = PAD.min((WIDE - text.wide) / 2.0);
        near(text.x, right - pad - text.wide, what);
        assert!(text.x >= left - 0.02, "{what} at {}", text.x);
        assert_eq!(clip_of(&ops, what), None, "{what}");
    }
    let tight = said(&ops, tight);
    assert!(
        tight.wide > WIDE - 2.0 * PAD && tight.wide < WIDE,
        "{tight:?}"
    );
}

#[test]
fn wrapped_lines_are_aligned_each_on_its_own() {
    let wrapping = |align: &str, at: &str| {
        format!(
            r#"<style:table-cell-properties fo:wrap-option="wrap" style:vertical-align="{at}"/><style:paragraph-properties fo:text-align="{align}"/>"#
        )
    };
    let styles = [
        ("r", &*wrapping("end", "top")),
        ("c", &*wrapping("center", "middle")),
        ("l", &*wrapping("start", "bottom")),
    ];
    let cells = "r:wrapped behaviour|c:centred understanding|l:leftmost arrangements|";
    let ops = page(&sheet(&styles, cells, "", ""));
    let (ascent, tall) = line(10.0);
    for (col, words, share, top) in [
        (0, ["wrapped", "behaviour"], 1.0, PAD),
        (
            1,
            ["centred", "understanding"],
            0.5,
            (HIGH - 2.0 * tall) / 2.0,
        ),
        (
            2,
            ["leftmost", "arrangements"],
            0.0,
            HIGH - PAD - 2.0 * tall,
        ),
    ] {
        let [left, above, ..] = cell(0, col);
        for (i, word) in (0u8..).zip(words) {
            let text = said(&ops, word);
            let room = WIDE - 2.0 * PAD - text.wide;
            near(text.x, left + PAD + share * room, word);
            near(text.y, above + top + ascent + f32::from(i) * tall, word);
            assert_eq!(clip_of(&ops, word), None, "{word}");
        }
    }
    // More lines than the row holds are cut to the cell, though the one beside it is empty.
    let ops = page(&sheet(&styles, "l:one/two/three/four||:x", "", ""));
    same_box(clip_of(&ops, "four"), cell(0, 0), "four lines");
}

/// Turned text is a box turned about its middle, and the box round that is aligned in the cell.
#[test]
fn turned_text_is_aligned_by_the_box_round_it() {
    let turned = |degrees: u32, align: &str, at: &str| {
        format!(
            r#"<style:table-cell-properties style:rotation-angle="{degrees}" style:vertical-align="{at}"/><style:paragraph-properties fo:text-align="{align}"/>"#
        )
    };
    let (ascent, tall) = line(10.0);
    for (degrees, sin, cos) in [
        (90, 1.0, 0.0),
        (30, 0.5, 0.866_025_4),
        (150, 0.5, 0.866_025_4),
        (300, 0.866_025_4, 0.5),
    ] {
        let styles = [
            ("l", &*turned(degrees, "start", "top")),
            ("c", &*turned(degrees, "center", "middle")),
            ("r", &*turned(degrees, "end", "bottom")),
        ];
        let ops = page(&sheet(&styles, "l:abc|c:defg/hi|r:jk", "", ""));
        let turns: Vec<_> = (ops.iter())
            .filter_map(|op| match op {
                Op::Turn { degrees, about } => Some((*degrees, *about)),
                _ => None,
            })
            .collect();
        for (col, (word, lines)) in (0u8..).zip([("abc", 1.0), ("defg", 2.0), ("jk", 1.0)]) {
            let text = said(&ops, word);
            let high = tall * lines;
            let across = text.wide * cos + high * sin;
            let down = text.wide * sin + high * cos;
            let bounds = cell(0, col);
            let [left, top, right, bottom] = bounds;
            let (x, y) = match col {
                0 => (left + PAD + across / 2.0, top + PAD + down / 2.0),
                1 => (left + WIDE / 2.0, top + HIGH / 2.0),
                _ => (right - PAD - across / 2.0, bottom - PAD - down / 2.0),
            };
            let (by, about) = turns[usize::from(col)];
            near(by, degrees as f32, word);
            near(about.0, x, word);
            near(about.1, y, word);
            // Not turned yet: its lines are round the same middle.
            near(text.x, x - text.wide / 2.0, word);
            near(text.y, y - high / 2.0 + ascent, word);
            same_box(clip_of(&ops, word), bounds, word);
        }
        let (one, two) = (said(&ops, "defg"), said(&ops, "hi"));
        near(two.y - one.y, tall, "the second line");
        near(two.x + two.wide / 2.0, one.x + one.wide / 2.0, "its middle");
    }
}

#[test]
fn borders_are_on_the_edges_and_fills_between_them() {
    let bordered = r#"<style:table-cell-properties fo:border-left="1pt solid #ff0000" fo:border-right="2pt solid #00ff00" fo:border-top="3pt solid #0000ff" fo:border-bottom="4pt solid #000000"/>"#;
    let ops = page(&sheet(&[("b", bordered)], "|\n|b:", "", ""));
    let [x0, y0, x1, y1] = cell(1, 1);
    let mut drawn = lines(&ops);
    drawn.sort_by(|a, b| a.1.total_cmp(&b.1));
    same_lines(
        &drawn,
        &[
            [x0, y0, x0, y1],
            [x1, y0, x1, y1],
            [x0, y0, x1, y0],
            [x0, y1, x1, y1],
        ],
    );
    let looks: Vec<_> = drawn
        .iter()
        .map(|(_, wide, color)| (*wide, *color))
        .collect();
    let should = [(255, 0, 0), (0, 255, 0), (0, 0, 255), (0, 0, 0)];
    for ((i, (r, g, b)), (wide, color)) in (1u8..).zip(should).zip(looks) {
        near(wide, f32::from(i), "a border's width");
        assert_eq!(color, Rgb(r, g, b));
    }

    let filled =
        |color: &str| format!(r#"<style:table-cell-properties fo:background-color="{color}"/>"#);
    let styles = [("a", &*filled("#ffcc00")), ("b", &*filled("#0066cc"))];
    // Alike and side by side is one; another colour, a gap and the next row are not.
    let ops = page(&sheet(&styles, "|a:|a:x|a:|b:\n|a:||a:|", "", ""));
    let rects: Vec<_> = (ops.iter())
        .filter_map(|op| match op {
            Op::Rect {
                x,
                y,
                width,
                height,
                color,
            } => Some(([*x, *y, x + width, y + height], *color)),
            _ => None,
        })
        .collect();
    let (yellow, blue) = (Rgb(0xff, 0xcc, 0), Rgb(0, 0x66, 0xcc));
    let three = [cell(0, 1)[0], cell(0, 1)[1], cell(0, 3)[2], cell(0, 3)[3]];
    let should = [
        (three, yellow),
        (cell(0, 4), blue),
        (cell(1, 1), yellow),
        (cell(1, 3), yellow),
    ];
    assert_eq!(rects.len(), should.len(), "{rects:?}");
    for ((is, own), (at, color)) in rects.into_iter().zip(should) {
        same_box(Some(is), at, "a fill");
        assert_eq!(own, color);
    }
}

#[test]
fn a_checkbox_is_in_the_middle_of_its_cells_leading_edge() {
    let app = sheet(&[], "||\n||\n:x||", "", "");
    for (at, checked) in [(Pos::new(0, 1), false), (Pos::new(1, 2), true)] {
        let checkbox = Checkbox {
            checked,
            ..Checkbox::default()
        };
        app.set_checkbox(0, at, Some(checkbox)).unwrap();
    }
    let side = 8.5;
    let square = |row, col| {
        let [left, top, ..] = cell(row, col);
        let (x0, y0) = (left + PAD, top + (HIGH - side) / 2.0);
        let (x1, y1) = (x0 + side, y0 + side);
        [
            [x0, y0, x1, y0],
            [x1, y0, x1, y1],
            [x1, y1, x0, y1],
            [x0, y1, x0, y0],
        ]
    };
    let drawn = lines(&page(&app));
    let ticked = square(1, 2);
    let [x, y, ..] = ticked[0];
    let at = |across: f32, down: f32| (x + across * side, y + down * side);
    let (from, corner, to) = (at(0.2, 0.5), at(0.42, 0.75), at(0.8, 0.25));
    let mut should = Vec::from(square(0, 1));
    should.extend(ticked);
    should.push([from.0, from.1, corner.0, corner.1]);
    should.push([corner.0, corner.1, to.0, to.1]);
    same_lines(&drawn, &should);
}

/// A gridline goes round every cell and through no merged one; the letters and numbers are in the
/// middle of their columns and rows, and hold everything else off by their own room.
#[test]
fn gridlines_and_headings_are_where_the_cells_are() {
    let app = sheet(&[], ":a|:b|:c\n:d|:e|:f\n:g|:h|:i", "grid", "");
    app.merge(0, Pos::new(0, 0), Pos::new(1, 1)).unwrap();
    let col = |line: u8| MARGIN + f32::from(line) * WIDE;
    let row = |line: u8| MARGIN + f32::from(line) * HIGH;
    let drawn = lines(&page(&app));
    same_lines(
        &drawn,
        &[
            [col(0), row(0), col(3), row(0)],
            [col(2), row(1), col(3), row(1)],
            [col(0), row(2), col(3), row(2)],
            [col(0), row(0), col(0), row(3)],
            [col(1), row(2), col(1), row(3)],
            [col(2), row(0), col(2), row(3)],
            [col(0), row(3), col(3), row(3)],
            [col(3), row(0), col(3), row(3)],
        ],
    );
    assert!(
        drawn
            .iter()
            .all(|(_, width, _)| (width - 0.1).abs() < 0.001)
    );

    let ops = page(&sheet(&[], ":a|:b\n:c|:d", "headers", ""));
    let (numbers, letters) = (567.0 / 20.0, 256.0 / 20.0);
    let (ascent, tall) = line(10.0);
    let middle = |what: &str, x: f32, y: f32| {
        let text = said(&ops, what);
        near(text.x + text.wide / 2.0, x, what);
        near(text.y, y - tall / 2.0 + ascent, what);
    };
    middle("A", col(0) + numbers + WIDE / 2.0, MARGIN + letters / 2.0);
    middle("B", col(1) + numbers + WIDE / 2.0, MARGIN + letters / 2.0);
    middle("1", MARGIN + numbers / 2.0, row(0) + letters + HIGH / 2.0);
    middle("2", MARGIN + numbers / 2.0, row(1) + letters + HIGH / 2.0);
    near(
        said(&ops, "d").x,
        col(1) + numbers + PAD,
        "a cell beside them",
    );
}

/// What is on one side of a page's edge is cut there, and the rest is on the next page.
#[test]
fn what_goes_over_a_pages_edge_is_on_both() {
    // Six columns are 6 in, and the seventh would leave the paper's 6.27.
    let framed = r##"<style:table-cell-properties fo:border="1pt solid #000000" fo:background-color="#ffcc00"/>"##;
    let app = sheet(&[("f", framed)], "|||||f:merged|\n||||||", "", "");
    app.merge(0, Pos::new(0, 5), Pos::new(0, 6)).unwrap();
    let made = pages(&app);
    assert_eq!(made.len(), 2);
    let clipped = |ops: &[Op]| -> Vec<[f32; 4]> {
        (ops.iter())
            .filter_map(|op| match op {
                Op::Clip {
                    x,
                    y,
                    width,
                    height,
                } => Some([*x, *y, x + width, y + height]),
                _ => None,
            })
            .collect()
    };
    let rect = |ops: &[Op]| {
        ops.iter().find_map(|op| match op {
            Op::Rect {
                x,
                y,
                width,
                height,
                ..
            } => Some([*x, *y, x + width, y + height]),
            _ => None,
        })
    };
    same_box(rect(&made[0]), cell(0, 5), "its fill");
    same_box(rect(&made[1]), cell(0, 0), "the rest of its fill");
    let [left, top, right, bottom] = cell(0, 5);
    same_box(
        clipped(&made[0]).first().copied(),
        [MARGIN, top, right, bottom],
        "borders",
    );
    let long = |x: f32| [x, top, x + 2.0 * WIDE, top];
    let top_edge = |ops: &[Op]| {
        let all = lines(ops);
        all.iter()
            .map(|line| line.0)
            .find(|at| at[1] == at[3] && (at[1] - top).abs() < 0.1)
    };
    same_box(top_edge(&made[0]), long(left), "its top");
    same_box(top_edge(&made[1]), long(MARGIN - WIDE), "its top again");
}

#[test]
fn a_chart_is_where_it_was_put_and_goes_on_over_the_edge() {
    let app = sheet(&[], ":=1|:=2|:=3", "charts", "");
    let mut spec = Spec::new(ChartKind::Bar);
    spec.series = vec![("A1:C1".to_owned(), None)];
    spec.title = Some("Three".to_owned());
    app.add_chart(0, &spec, "5in", "2in", "2in", "1in").unwrap();
    let made = pages(&app);
    let image = |ops: &[Op]| {
        ops.iter().find_map(|op| match op {
            Op::Image {
                x,
                y,
                width,
                height,
                ..
            } => Some([*x, *y, x + width, y + height]),
            _ => None,
        })
    };
    assert_eq!(made.len(), 2);
    let put = [
        MARGIN + 360.0,
        MARGIN + 144.0,
        MARGIN + 504.0,
        MARGIN + 216.0,
    ];
    same_box(image(&made[0]), put, "the chart");
    let [x0, y0, x1, y1] = put;
    let before = 6.0 * WIDE;
    same_box(
        image(&made[1]),
        [x0 - before, y0, x1 - before, y1],
        "the rest of it",
    );
    for ops in &made {
        let at = ops
            .iter()
            .position(|op| matches!(op, Op::Image { .. }))
            .unwrap();
        assert!(matches!(ops[at - 1], Op::Clip { .. }), "cut at the edge");
        assert_eq!(ops[at + 1], Op::Restore);
    }

    // Whole on its page it is not cut, and it is on no other.
    app.remove_chart(0, 0).unwrap();
    app.add_chart(0, &spec, "1in", "2in", "2in", "1in").unwrap();
    let ops = page(&app);
    same_box(image(&ops), [x0 - 288.0, y0, x1 - 288.0, y1], "moved");
    assert!(!ops.iter().any(|op| matches!(op, Op::Clip { .. })));
}

/// Nothing but fills on it, and a page is left out; a border alone is something.
#[test]
fn a_page_needs_something_on_it() {
    let filled = r##"<style:table-cell-properties fo:background-color="#ffcc00"/>"##;
    let framed = r#"<style:table-cell-properties fo:border="1pt solid #000000"/>"#;
    let styles = [("f", filled), ("b", framed)];
    let count = |cells: &str, shows: &str| pages(&sheet(&styles, cells, shows, "")).len();
    assert_eq!(count(":x|||||||f:", ""), 1);
    assert_eq!(count(":x|||||||b:", ""), 2);
    assert_eq!(count(":x|||||||:=0", "zero-values"), 2);
    assert_eq!(
        count(":x|||||||:=0", "grid"),
        1,
        "a zero the page leaves out"
    );
}

/// Twice as big or half, everything is, and in the middle of what the margins leave.
#[test]
fn a_scaled_and_centred_page_is_scaled_from_its_corner() {
    let app = sheet(
        &[],
        ":a|:b",
        "grid",
        r#"style:scale-to="50%" style:table-centering="horizontal""#,
    );
    let ops = page(&app);
    let paper = 21.0 / 2.54 * 72.0;
    let left = (paper - WIDE) / 2.0;
    let [from, ..] = lines(&ops)[0].0;
    near(from, left, "the grid's left edge");
    let (one, two) = (said(&ops, "a"), said(&ops, "b"));
    near(one.size, 5.0, "half of 10 pt");
    near(two.x - one.x, WIDE / 2.0, "a column");
    near(one.x, left + PAD / 2.0, "the first cell");
}

/// How many columns and how much height print, by the gridlines round them.
fn grid(app: &App) -> (f32, f32) {
    let drawn = lines(&page(app));
    let ([_, top, right, bottom], ..) = drawn.last().expect("a grid");
    ((right - MARGIN) / WIDE, bottom - top)
}

/// A sheet prints as far as anything on it shows, and text that runs on counts as far as it goes.
#[test]
fn a_sheet_prints_as_far_as_anything_shows() {
    // 194 pt and its padding is two columns more to one side, and one to each of two.
    let long = "twenty-eight letters and a little more of them";
    let wrapping = r#"<style:table-cell-properties fo:wrap-option="wrap"/>"#;
    let framed = r#"<style:table-cell-properties fo:border="1pt solid #000000"/>"#;
    let styles = [
        ("l", LEFT),
        ("c", CENTER),
        ("r", RIGHT),
        ("w", wrapping),
        ("b", framed),
    ];
    let wide = {
        let ops = page(&sheet(&styles, &format!("l:{long}|||"), "", ""));
        said(&ops, long).wide
    };
    assert!((190.0..210.0).contains(&wide), "{wide}");
    for (cells, cols, rows) in [
        (":a".to_owned(), 1.0, 1.0),
        (format!("l:{long}"), 3.0, 1.0),
        (format!("|c:{long}"), 3.0, 1.0),
        (format!("|r:{long}"), 2.0, 1.0),
        (format!("w:{long}"), 1.0, 1.0),
        ("l:=123456789012345".to_owned(), 1.0, 1.0),
        // Looked for from the right: an empty cell with a look, and one with none.
        (":a|||\n||b:|".to_owned(), 3.0, 2.0),
        (":a|||l:".to_owned(), 1.0, 1.0),
        (format!("l:{long}|:x||"), 2.0, 1.0),
    ] {
        let app = sheet(&styles, &cells, "grid", "");
        let is = grid(&app);
        near(is.0, cols, &format!("the columns of {cells}"));
        near(is.1, rows * HIGH, &format!("the rows of {cells}"));
    }
    let app = sheet(&styles, &format!("l:{long}\n:a"), "grid", "");
    app.merge(0, Pos::new(0, 0), Pos::new(1, 0)).unwrap();
    assert_eq!(
        grid(&app),
        (1.0, 2.0 * HIGH),
        "merged text has its own cells"
    );
    let app = sheet(&styles, ":a|||\n|||", "grid", "");
    app.set_checkbox(0, Pos::new(1, 2), Some(Checkbox::default()))
        .unwrap();
    assert_eq!(grid(&app), (3.0, 2.0 * HIGH), "a checkbox");
}

/// Text runs on once it and the padding on both its sides are wider than its column.
#[test]
fn text_needs_its_padding_before_it_runs_on() {
    let text = "a few words";
    let source = source(&[("l", LEFT)], &format!("l:{text}"), "grid", "");
    let wide = said(&page(&open(&source)), text).wide;
    for (spare, cols) in [(0.2, 1.0), (-0.2, 2.0)] {
        let column = wide + 2.0 * PAD + spare;
        let sized = format!(r#"style:column-width="{column}pt""#);
        let app = open(&source.replace(r#"style:column-width="1in""#, &sized));
        near(grid(&app).0 * WIDE / column, cols, &sized);
    }
}

/// The rows below a sheet's last are 256 twips high, and there are as many as a chart needs.
#[test]
fn a_chart_prints_with_the_cells_under_it() {
    let below = 256.0 / 20.0;
    let mut spec = Spec::new(ChartKind::Bar);
    spec.series = vec![("A1:A1".to_owned(), None)];
    for (height, rows) in [
        // Up to the edge of the first row and one point over it; and 256 pt down.
        ("0.5in", 0.0),
        ("37pt", 1.0),
        ("256pt", 18.0),
    ] {
        let app = sheet(&[], ":=1", "grid charts", "");
        app.add_chart(0, &spec, "0in", "0in", "2in", height)
            .unwrap();
        let (cols, tall) = grid(&app);
        near(cols, 2.0, height);
        near(tall, HIGH + rows * below, height);
    }
}

/// A range the file states prints whole, empty cells and all; of a whole column as far as there
/// is anything.
#[test]
fn a_stated_range_prints_whole() {
    let with = |range: &str| {
        let named = r#"table:name="S""#;
        let source = source(&[], ":a|:b\n:c|:d\n:e|:f", "grid", "");
        open(&source.replace(named, &format!(r#"{named} table:print-ranges="S.{range}""#)))
    };
    let below = 256.0 / 20.0;
    let (cols, tall) = grid(&with("A1:S.B9"));
    near(cols, 2.0, "columns");
    near(tall, 3.0 * HIGH + 6.0 * below, "nine rows");
    assert_eq!(grid(&with("B1:S.B1048576")), (1.0, 3.0 * HIGH));
    assert_eq!(grid(&with("A2:S.XFD2")), (2.0, HIGH));
    // Wider than all it measures by itself, on paper three metres wide.
    let source = source(&[], ":a", "grid", "")
        .replace(
            r#"table:name="S""#,
            r#"table:name="S" table:print-ranges="S.A1:S.CV1""#,
        )
        .replace(r#"table:number-columns-repeated="26""#, "")
        .replace(r#"fo:page-width="21cm""#, r#"fo:page-width="300cm""#);
    // One of an inch and 99 of the 1280 twips a column with no width has.
    near(
        grid(&open(&source)).0 * WIDE,
        WIDE + 99.0 * 64.0,
        "a hundred columns",
    );
}

/// Letters and numbers take their room from the cells, and at a scale as much less.
#[test]
fn headings_leave_less_room_for_cells() {
    // 6.27 in between the margins: six columns, and five beside the numbers.
    let ends = |cells: usize, shows: &str, layout: &str| {
        let app = sheet(&[], &vec![":x"; cells].join("|"), shows, layout);
        let pages = pages(&app);
        let texts = pages[0]
            .iter()
            .filter(|op| matches!(op, Op::Text { text, .. } if text == "x"));
        texts.count()
    };
    assert_eq!(ends(9, "", ""), 6);
    assert_eq!(ends(9, "headers", ""), 5);
    let half = r#"style:scale-to="50%""#;
    assert_eq!(ends(20, "", half), 12);
    assert_eq!(ends(20, "headers", half), 12);
    let more = r#"style:scale-to="47%""#;
    assert_eq!(ends(20, "", more), 13);
    assert_eq!(ends(20, "headers", more), 12);
}

/// A row nobody sized is as high as its text needs on paper.
#[test]
fn a_row_with_no_height_of_its_own_fits_its_wrapped_text() {
    let wrapping = r#"<style:table-cell-properties fo:wrap-option="wrap"/>"#;
    let cells = "w:wrapped behaviour throughout\n:next";
    let source = source(&[("w", wrapping)], cells, "", "").replace(r#" table:style-name="ro""#, "");
    let ops = page(&open(&source));
    let (ascent, tall) = line(10.0);
    let [first, last, next] = ["wrapped", "throughout", "next"].map(|word| said(&ops, word));
    near(last.y - first.y, 2.0 * tall, "three lines");
    assert_eq!(clip_of(&ops, "wrapped"), None);
    // Three lines and 26 twips, to a whole twip; then a row of 256 with its text at the bottom.
    let high = (60.0 * tall + 26.0).ceil() / 20.0;
    let below = 256.0 / 20.0 - PAD - tall + ascent;
    near(next.y, MARGIN + high + below, "the row after it");
}

/// A sheet on another page style starts with its first page, at 1 or where its layout says
/// (`doc/ods-format.md` §3.8).
#[test]
fn another_page_style_starts_with_its_own_first_page() {
    let footer = r#"<style:footer-style><style:header-footer-properties fo:min-height="0.5in"/></style:footer-style>"#;
    let numbered = |tag: &str, word: &str| {
        format!(
            "<style:{tag}><text:p>{word}<text:page-number>1</text:page-number></text:p></style:{tag}>"
        )
    };
    let other = format!(
        r#"<style:master-page style:name="Other" style:page-layout-name="pm1">{}{}</style:master-page></office:master-styles>"#,
        numbered("footer", "Page "),
        numbered("footer-first", "First ")
    );
    let two = "|||||:x||\n||||||:y";
    let source = source(&[], two, "", "");
    let start = source.find("<table:table ").unwrap();
    let end = source.find("</office:spreadsheet>").unwrap();
    let second = source[start..end]
        .replace(r#"table:name="S""#, r#"table:name="T""#)
        .replace(r#""ta""#, r#""tb""#);
    let style = r#"<style:style style:name="tb" style:family="table" style:master-page-name="Other"/><style:page-layout "#;
    let source = source
        .replace(
            "</office:spreadsheet>",
            &format!("{second}</office:spreadsheet>"),
        )
        .replace("<style:page-layout ", style)
        .replace(
            "</style:page-layout>",
            &format!("{footer}</style:page-layout>"),
        )
        .replace("</office:master-styles>", &other);
    for (first, said) in [
        ("", ["", "", "First 1", "Page 2"]),
        (
            r#"style:first-page-number="continue""#,
            ["", "", "First 3", "Page 4"],
        ),
        (
            r#"style:first-page-number="8""#,
            ["", "", "First 8", "Page 9"],
        ),
    ] {
        let source = source.replace(
            "<style:page-layout-properties ",
            &format!("<style:page-layout-properties {first} "),
        );
        let made = pages(&open(&source));
        assert_eq!(made.len(), 4);
        let footers: Vec<String> = (made.iter())
            .map(|ops| {
                let texts = ops.iter().filter_map(|op| match op {
                    Op::Text { text, .. } if text != "x" && text != "y" => Some(text.as_str()),
                    _ => None,
                });
                texts.collect()
            })
            .collect();
        assert_eq!(footers, said);
    }
}

/// Paper asked for lies down where the file's page does, or where it was asked to.
#[test]
fn paper_lies_as_the_file_or_the_asker_says() {
    use grind_core::page::PageGeometry;
    let a5 = PageGeometry::paper("a5").unwrap();
    let size = |layout: &str, paper: PageGeometry| {
        let source = source(&[], ":a", "", "")
            .replace(r#"fo:page-width="21cm" fo:page-height="29.7cm""#, layout);
        let options = Options {
            paper: Some(paper),
            ..Options::default()
        };
        let doc = typeset_sheets(&open(&source), &setter(), &options, None).unwrap();
        doc.pages[0].width > doc.pages[0].height
    };
    let upright = r#"fo:page-width="21cm" fo:page-height="29.7cm""#;
    let lying = r#"fo:page-width="29.7cm" fo:page-height="21cm""#;
    let square = r#"fo:page-width="20cm" fo:page-height="20cm""#;
    assert!(!size(upright, a5));
    assert!(size(lying, a5));
    assert!(!size(square, a5));
    assert!(size(upright, a5.turned(true)));
}

/// Every data bar: where it is, and the colours of its ends.
fn shades(ops: &[Op]) -> Vec<([f32; 4], Rgb, Rgb)> {
    (ops.iter())
        .filter_map(|op| match op {
            Op::Shade {
                x,
                y,
                width,
                height,
                left,
                right,
            } => Some(([*x, *y, x + width, y + height], *left, *right)),
            _ => None,
        })
        .collect()
}

/// Every filled rectangle.
fn rects(ops: &[Op]) -> Vec<([f32; 4], Rgb)> {
    (ops.iter())
        .filter_map(|op| match op {
            Op::Rect {
                x,
                y,
                width,
                height,
                color,
            } => Some(([*x, *y, x + width, y + height], *color)),
            _ => None,
        })
        .collect()
}

/// A bar is kept to an eighth of a window's pixel, 0.09 pt, so that near is near enough.
#[track_caller]
fn about(is: [f32; 4], should: [f32; 4], what: &str) {
    for (a, b) in is.into_iter().zip(should) {
        assert!((a - b).abs() < 0.1, "{what}: {is:?}, not {should:?}");
    }
}

#[test]
fn a_data_bar_goes_from_the_axis_and_has_a_border() {
    let bar = DataBar {
        negative: Some("#c00000".to_owned()),
        axis_color: Some("#008000".to_owned()),
        gradient: false,
        show_value: false,
        ..DataBar::over(Pos::new(1, 1), Pos::new(2, 1), "#0000c0")
    };
    let app = sheet(&[], "\n|:=-1\n|:=2", "", "");
    app.set_bars(0, vec![bar]).unwrap();
    let ops = page(&app);

    // Two of a window's pixels inside the cell, and a pixel is three quarters of a point.
    let (space, pixel) = (1.5, 0.75);
    let inside = |row: u8| {
        let [x0, y0, x1, y1] = cell(row, 1);
        [x0 + space, y0 + space, x1 - space, y1 - space]
    };
    let [left, _, right, _] = inside(1);
    // From -1 to 2, nothing is a third along.
    let axis = left + (right - left) / 3.0;
    let ([_, top, _, bottom], [_, top2, _, bottom2]) = (inside(1), inside(2));
    let bars = [[left, top, axis, bottom], [axis, top2, right, bottom2]];
    let (red, blue) = (Rgb(0xc0, 0, 0), Rgb(0, 0, 0xc0));

    let is = shades(&ops);
    assert_eq!(is.len(), 2, "{is:?}");
    let mut should = Vec::new();
    for ((row, color), (at, (is, from, to))) in [(1, red), (2, blue)]
        .into_iter()
        .zip(bars.into_iter().zip(is))
    {
        about(is, at, "a bar");
        assert_eq!((from, to), (color, color));
        let [x0, y0, x1, y1] = at;
        should.extend([
            ([x0, y0, x1, y0 + pixel], color),
            ([x0, y1 - pixel, x1, y1], color),
            ([x0, y0, x0 + pixel, y1], color),
            ([x1 - pixel, y0, x1, y1], color),
            // The axis is as high as the cell.
            (
                [axis, cell(row, 1)[1], axis + pixel, cell(row, 1)[3]],
                Rgb(0, 0x80, 0),
            ),
        ]);
    }
    let is = rects(&ops);
    assert_eq!(is.len(), should.len(), "{is:?}");
    for ((is, own), (at, color)) in is.into_iter().zip(should) {
        about(is, at, "a line of a bar");
        assert_eq!(own, color);
    }
}

#[test]
fn a_data_bar_takes_its_cells_colours_and_goes_on_over_the_edge() {
    let night = r##"<style:table-cell-properties fo:background-color="#000000"/><style:text-properties fo:color="#ffffff"/>"##;
    let bar = DataBar {
        gradient: false,
        show_value: false,
        ..DataBar::over(Pos::new(0, 5), Pos::new(1, 5), "#000000")
    };
    let app = sheet(&[("n", night)], "|||||n:=-1\n|||||:=1\n||||||:x", "", "");
    app.merge(0, Pos::new(0, 5), Pos::new(0, 6)).unwrap();
    app.set_bars(0, vec![bar]).unwrap();
    let made = pages(&app);
    assert_eq!(made.len(), 2);

    // Six columns are on the first page, and the merge's second is on the next.
    let [left, top, right, bottom] = cell(0, 5);
    let middle = right;
    let first = shades(&made[0]);
    assert_eq!(first.len(), 2);
    let bar = [left + 1.5, top + 1.5, middle, bottom - 1.5];
    // A merge is drawn after the cells that are none.
    about(first[1].0, bar, "the merge's bar");
    let again = shades(&made[1]);
    assert_eq!(again.len(), 1);
    about(
        again[0].0,
        [MARGIN - WIDE + 1.5, top + 1.5, MARGIN, bottom - 1.5],
        "the merge's bar on the next page",
    );

    // Cut to the cells of its page, and the one that is whole in its cell is not cut.
    let cut: Vec<Option<[f32; 4]>> = {
        let mut open = None;
        let mut out = Vec::new();
        for op in &made[0] {
            match op {
                Op::Clip {
                    x,
                    y,
                    width,
                    height,
                } => open = Some([*x, *y, x + width, y + height]),
                Op::Restore => open = None,
                Op::Shade { .. } => out.push(open),
                _ => {}
            }
        }
        assert_eq!(open, None, "every cut ends");
        out
    };
    assert_eq!(cut.len(), 2);
    same_box(
        cut[1],
        [MARGIN, MARGIN, right, MARGIN + 3.0 * HIGH],
        "its bar",
    );
    assert_eq!(cut[0], None);

    // A black bar's border, and the axis, are seen on the black cell, and are dark on the white one.
    let lines = rects(&made[0]);
    let bright = |Rgb(r, g, b): Rgb| u32::from(r) + u32::from(g) + u32::from(b);
    let on = |row: u8| -> Vec<u32> {
        let [_, top, _, bottom] = cell(row, 5);
        (lines.iter())
            .filter(|(at, _)| at[2] - at[0] < 1.0 && at[1] > top - 0.1 && at[3] < bottom + 0.1)
            .map(|(_, color)| bright(*color))
            .collect()
    };
    let (night, day) = (on(0), on(1));
    assert_eq!((night.len(), day.len()), (3, 3), "{lines:?}");
    assert!(night.iter().all(|light| *light > 250), "{night:?}");
    assert!(day.iter().all(|light| *light < 400), "{day:?}");
}

/// These are two million pages, and drawing each to find it empty takes minutes.
#[test]
fn a_cell_in_the_last_row_does_not_draw_every_page_above_it() {
    let app = sheet(&[], ":x", "", "");
    let (row, col) = (grind_sheet::MAX_ROWS - 1, 599);
    for (at, says) in [(Pos::new(row, 0), "low"), (Pos::new(0, col), "far")] {
        app.set_cell(0, at, CellValue::Text(says.into())).unwrap();
    }
    let made = pages(&app);
    assert_eq!(made.len(), 3);
    for (ops, says) in made.iter().zip(["x", "low", "far"]) {
        said(ops, says);
    }
}

/// Text beside a checkbox starts past the box, and is centred in what the box leaves.
#[test]
fn text_leaves_room_for_a_checkbox() {
    let app = sheet(
        &[("l", LEFT), ("c", CENTER), ("r", RIGHT)],
        "l:one|c:two|r:three",
        "",
        "",
    );
    for col in 0..3 {
        app.set_checkbox(0, Pos::new(0, col), Some(Checkbox::default()))
            .unwrap();
    }
    let ops = page(&app);
    let lead = 8.5 + PAD;
    for (col, what, share) in [(0, "one", 0.0), (1, "two", 0.5), (2, "three", 1.0)] {
        let [left, ..] = cell(0, col);
        let text = said(&ops, what);
        let pad = PAD * (1.0 - 2.0 * share);
        near(
            text.x,
            left + lead + pad + share * (WIDE - lead - text.wide),
            what,
        );
    }
}

/// What fits the column, but not beside the cell's indent, does not fit.
#[test]
fn an_indent_leaves_a_number_less_room() {
    let big = r#"<style:text-properties fo:font-size="21.2pt"/>"#;
    let indented =
        format!(r#"<style:paragraph-properties fo:text-align="end" fo:margin-left="0.1in"/>{big}"#);
    let huge = r#"<style:text-properties fo:font-size="60pt"/>"#;
    let styles = [("b", big), ("i", &*indented), ("h", huge)];
    let ops = page(&sheet(
        &styles,
        "b:=123456\ni:=123456\n|h:=123456|:x",
        "",
        "",
    ));
    said(&ops, "123456");
    let whole = (ops.iter())
        .filter(|op| matches!(op, Op::Text { text, .. } if text == "123456"))
        .count();
    assert_eq!(whole, 1);
    // Hashes too wide for it are cut to the cell, though the one before it is empty.
    let hashes: Vec<f32> = (ops.iter())
        .filter_map(|op| match op {
            Op::Text { text, size, .. } if text == "###" => Some(*size),
            _ => None,
        })
        .collect();
    assert!(hashes.contains(&60.0), "{hashes:?}");
    let last = ops
        .iter()
        .rposition(|op| matches!(op, Op::Clip { .. }))
        .unwrap();
    let [x0, y0, x1, y1] = cell(2, 1);
    assert_eq!(
        ops[last],
        Op::Clip {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0
        }
    );
}

/// Words stay on a line as long as they and the padding either side fit the column.
#[test]
fn a_line_wraps_when_its_padding_no_longer_fits() {
    let wrapping = r#"<style:table-cell-properties fo:wrap-option="wrap"/>"#;
    let source = source(
        &[("l", LEFT), ("w", wrapping)],
        "w:a few words\n:below",
        "",
        "",
    );
    let wide = {
        let plain = source.replace(wrapping, "");
        said(&page(&open(&plain)), "a few words").wide
    };
    // A row nobody sized has room for the lines there are.
    let source = source.replace(r#" table:style-name="ro""#, "");
    let (_, tall) = line(10.0);
    for (spare, lines) in [(0.06, 1), (-0.2, 2)] {
        let column = wide + 2.0 * PAD + spare;
        let sized = format!(r#"style:column-width="{column}pt""#);
        let ops = page(&open(
            &source.replace(r#"style:column-width="1in""#, &sized),
        ));
        let texts = ops.iter().filter(|op| matches!(op, Op::Text { .. }));
        assert_eq!(texts.count(), lines + 1, "{sized}");
        let high = 256.0_f32.max((lines as f32 * 20.0 * tall + 26.0).ceil()) / 20.0;
        let (ascent, _) = line(10.0);
        let below = said(&ops, "below").y;
        near(
            below,
            MARGIN + high + 256.0 / 20.0 - PAD - tall + ascent,
            "the next row",
        );
    }
}

/// A line may reach into its padding, above and below, and is cut once it is higher than its row.
#[test]
fn text_is_cut_when_it_is_higher_than_its_row() {
    for (size, whole) in [(31.0_f32, true), (31.6, false)] {
        let (_, tall) = line(size);
        assert!(tall > HIGH - PAD && (tall < HIGH) == whole, "{tall}");
        let looks = |at: &str| {
            format!(
                r#"<style:table-cell-properties style:vertical-align="{at}"/><style:text-properties fo:font-size="{size}pt"/>"#
            )
        };
        let styles = [("t", &*looks("top")), ("b", &*looks("bottom"))];
        let ops = page(&sheet(&styles, "|\nt:top|b:low", "", ""));
        for (col, what) in [(0, "top"), (1, "low")] {
            match clip_of(&ops, what) {
                None => assert!(whole, "{what} at {size}"),
                is => {
                    assert!(!whole, "{what} at {size}");
                    same_box(is, cell(1, col), what);
                }
            }
        }
    }
}

/// Nothing in a hidden row or column prints: no text, no checkbox, no merge, no gridline of its own.
#[test]
fn hidden_rows_and_columns_print_nothing() {
    let cells = ":a|:gone|:b\n:gone|:gone|:gone\n:c|:gone|:d\n:x|:x|:x";
    let all = |ops: &[Op]| -> Vec<String> {
        (ops.iter())
            .filter_map(|op| match op {
                Op::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    };
    let hidden = |merges: &[(Pos, Pos)], boxes: &[Pos], shows: &str| {
        let app = sheet(&[], cells, shows, "");
        for (from, to) in merges {
            app.merge(0, *from, *to).unwrap();
        }
        for at in boxes {
            app.set_checkbox(0, *at, Some(Checkbox::default())).unwrap();
        }
        app.set_col_hidden(0, 1..2, true).unwrap();
        app.set_row_hidden(0, 1..2, true).unwrap();
        page(&app)
    };
    let boxes = [Pos::new(0, 1), Pos::new(1, 0), Pos::new(1, 1)];
    let ops = hidden(&[], &boxes, "");
    assert_eq!(all(&ops), ["a", "b", "c", "d", "x", "x"]);
    assert_eq!(lines(&ops), []);
    for (from, to) in [
        (Pos::new(1, 0), Pos::new(1, 2)),
        (Pos::new(0, 1), Pos::new(2, 1)),
    ] {
        let ops = hidden(&[(from, to)], &[], "");
        assert!(!all(&ops).contains(&"gone".to_owned()), "{:?}", all(&ops));
    }
    // Three rows and two columns are left, with a line on each side of every one.
    assert_eq!(lines(&hidden(&[], &[], "grid")).len(), 4 + 3);
}

/// A merge in the middle has its own edges, and one that goes on over a page's edge has a line there.
#[test]
fn gridlines_end_at_a_merge() {
    let app = sheet(&[], ":a|||\n|||\n|||\n|||:z", "grid", "");
    app.merge(0, Pos::new(1, 1), Pos::new(2, 2)).unwrap();
    let col = |line: u8| MARGIN + f32::from(line) * WIDE;
    let row = |line: u8| MARGIN + f32::from(line) * HIGH;
    same_lines(
        &lines(&page(&app)),
        &[
            [col(0), row(0), col(4), row(0)],
            [col(0), row(1), col(4), row(1)],
            [col(0), row(2), col(1), row(2)],
            [col(3), row(2), col(4), row(2)],
            [col(0), row(3), col(4), row(3)],
            [col(0), row(0), col(0), row(4)],
            [col(1), row(0), col(1), row(4)],
            [col(2), row(0), col(2), row(1)],
            [col(2), row(3), col(2), row(4)],
            [col(3), row(0), col(3), row(4)],
            [col(0), row(4), col(4), row(4)],
            [col(4), row(0), col(4), row(4)],
        ],
    );

    // Six columns are on the first page, and nineteen rows.
    let app = sheet(&[], ":x|||||:y|", "grid", "");
    app.merge(0, Pos::new(0, 5), Pos::new(0, 6)).unwrap();
    let made = pages(&app);
    assert_eq!(made.len(), 2);
    same_lines(
        &lines(&made[1]),
        &[
            [col(0), row(0), col(1), row(0)],
            [col(0), row(0), col(0), row(1)],
            [col(0), row(1), col(1), row(1)],
            [col(1), row(0), col(1), row(1)],
        ],
    );
    let app = sheet(&[], &format!(":x{}", "\n:y".repeat(19)), "grid", "");
    app.merge(0, Pos::new(18, 0), Pos::new(19, 0)).unwrap();
    let made = pages(&app);
    assert_eq!(made.len(), 2);
    same_lines(
        &lines(&made[1]),
        &[
            [col(0), row(0), col(1), row(0)],
            [col(0), row(0), col(0), row(1)],
            [col(0), row(1), col(1), row(1)],
            [col(1), row(0), col(1), row(1)],
        ],
    );
}

/// The letters go on over the next page, each over its column.
#[test]
fn headings_go_on_on_the_next_page() {
    let ops = pages(&sheet(&[], ":a||||||:b", "headers", "")).remove(1);
    let numbers = 567.0 / 20.0;
    for (i, what) in (0u8..).zip(["F", "G"]) {
        let text = said(&ops, what);
        let middle = MARGIN + numbers + (f32::from(i) + 0.5) * WIDE;
        near(text.x + text.wide / 2.0, middle, what);
    }
}

/// A checkbox is something to print, and a page beside a chart has none of it.
#[test]
fn a_page_has_what_is_on_it_alone() {
    let app = sheet(&[], ":x|||||||", "", "");
    app.set_checkbox(0, Pos::new(0, 7), Some(Checkbox::default()))
        .unwrap();
    let made = pages(&app);
    assert_eq!(made.len(), 2);
    assert_eq!(lines(&made[1]).len(), 4);

    let app = sheet(
        &[],
        &format!(":=1||||||:y{}", "\n:z".repeat(20)),
        "charts",
        "",
    );
    let mut spec = Spec::new(ChartKind::Bar);
    spec.series = vec![("A1:A1".to_owned(), None)];
    spec.title = Some("One".to_owned());
    app.add_chart(0, &spec, "1in", "1in", "2in", "1in").unwrap();
    let doc = typeset_sheets(&app, &setter(), &Options::default(), None).unwrap();
    let mut marks = Vec::new();
    for page in &doc.pages {
        marks.push(Vec::from_iter(page.ops.iter().filter_map(|op| match op {
            Op::Image { mark, .. } => Some(*mark),
            _ => None,
        })));
    }
    let [first, rest @ ..] = &marks[..] else {
        panic!("no pages")
    };
    assert_eq!(rest, [[], []]);
    let [Mark::Content(at)] = first[..] else {
        panic!("{first:?}")
    };
    // What a reader is told of it is the chart.
    assert!(
        matches!(&doc.structure[at], Element::Figure { alt, .. } if alt.as_deref() == Some("One")),
        "{:?}",
        doc.structure
    );
}

/// The middle of a page is the middle of what its header leaves, at the scale both have.
#[test]
fn a_page_is_centred_under_its_header() {
    let header = r#"<style:header-style><style:header-footer-properties fo:min-height="0.5in"/></style:header-style></style:page-layout>"#;
    let master = r#"style:page-layout-name="pm1"><style:header><text:p/></style:header></style:master-page>"#;
    for (says, scale) in [("", 1.0), (r#"style:scale-to="50%""#, 0.5)] {
        for (centred, share) in [("", 0.0), (r#"style:table-centering="vertical""#, 0.5)] {
            let source = source(&[], ":a", "grid", &format!("{says} {centred}"))
                .replace("</style:page-layout>", header)
                .replace(r#"style:page-layout-name="pm1"/>"#, master);
            let [_, top, ..] = lines(&page(&open(&source)))[0].0;
            let high = 29.7 / 2.54 * 72.0 - 2.0 * MARGIN - 36.0 * scale;
            let should = MARGIN + 36.0 * scale + share * (high - HIGH * scale);
            near(top, should, &format!("{says} {centred}"));
        }
    }
}
