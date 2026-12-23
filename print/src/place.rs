// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where a caret is on a page, and which caret a point on a page means (`doc/page-model.md`).
//! Lookups over the [`LineBox`]es typesetting leaves on each [`Page`]: no font, no layout.
//! In points from the page's top-left corner, as the display list is.

use grind_text::Caret;

use crate::ops::{Document, Page};

/// One line of a block as it was placed on a page: the caret offsets it holds and the x of
/// each. A picture is one line as tall as itself.
#[derive(Clone, Debug, PartialEq)]
pub struct LineBox {
    pub block: usize,
    /// First caret offset on the line.
    pub start: usize,
    /// The last, which a soft-broken line shares with the start of the next.
    pub end: usize,
    pub top: f32,
    pub height: f32,
    pub baseline: f32,
    /// The x of every caret offset `start..=end`.
    pub xs: Vec<f32>,
    /// Whether this is the block's last line.
    pub last: bool,
}

impl LineBox {
    /// The x of a caret offset on this line; one outside it is its nearer end.
    #[must_use]
    pub fn x(&self, offset: usize) -> f32 {
        let at = offset.clamp(self.start, self.end) - self.start;
        self.xs.get(at).copied().unwrap_or(0.0)
    }

    /// The caret offset nearest `x`, the first of two equally near.
    #[must_use]
    pub fn offset_at(&self, x: f32) -> usize {
        let nearest = self
            .xs
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (*a - x).abs().total_cmp(&(*b - x).abs()))
            .map_or(0, |(at, _)| at);
        self.start + nearest
    }

    fn holds(&self, at: Caret) -> bool {
        self.block == at.block && (self.start..=self.end).contains(&at.offset)
    }

    /// How far `(x, y)` is from the line, down and then across; zero inside it.
    fn distance(&self, x: f32, y: f32) -> (f32, f32) {
        let outside = |value: f32, from: f32, to: f32| (from - value).max(value - to).max(0.0);
        let (left, right) = (self.x(self.start), self.x(self.end));
        (
            outside(y, self.top, self.top + self.height),
            outside(x, left.min(right), left.max(right)),
        )
    }
}

/// Where a caret is drawn: a page, 0-based, and the vertical stroke on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub page: usize,
    pub x: f32,
    pub top: f32,
    pub height: f32,
}

/// A rectangle on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn holds(&self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

/// The right edge of a table cell with another column after it: what a pointer drags to make the
/// column wider or narrower ([`grind_text::table::ColumnDrag`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnEdge {
    /// A block of the table.
    pub block: usize,
    /// The column ending here, from 0.
    pub column: u32,
    pub x: f32,
    pub top: f32,
    pub height: f32,
}

/// A table cell's box on a page, and the blocks of the document in it.
#[derive(Clone, Debug, PartialEq)]
pub struct CellArea {
    pub blocks: std::ops::Range<usize>,
    pub area: Rect,
}

/// The table column's edge within three points of `(x, y)` on `page`.
#[must_use]
pub fn column_edge(doc: &Document, page: usize, x: f32, y: f32) -> Option<ColumnEdge> {
    let near = |edge: &&ColumnEdge| {
        (edge.x - x).abs() <= 3.0 && (edge.top..edge.top + edge.height).contains(&y)
    };
    let edges = doc.pages.get(page)?.columns.iter().filter(near);
    edges
        .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
        .copied()
}

/// Where `at` is. At a soft break it is the start of the later line, as
/// [`grind_core::layout::Layout::line_at`] has it; `None` for a caret in text that is on no page.
#[must_use]
pub fn locate(doc: &Document, at: Caret) -> Option<Spot> {
    let (page, line) = lines(doc).rev().find(|(_, line)| line.holds(at))?;
    Some(Spot {
        page,
        x: line.x(at.offset),
        top: line.top,
        height: line.height,
    })
}

/// The caret a point on `page` means: on the nearest line, nearest first down and then across —
/// a click in a margin, under the last line or between two paragraphs is the text beside it, and
/// one in a table cell is in that cell.
/// `None` for a page with no text or no such page.
#[must_use]
pub fn hit(doc: &Document, page: usize, x: f32, y: f32) -> Option<Caret> {
    let page = doc.pages.get(page)?;
    let cell = page.cells.iter().find(|cell| cell.area.holds(x, y));
    let within = |line: &&LineBox| cell.is_some_and(|cell| cell.blocks.contains(&line.block));
    let nearest = |a: &&LineBox, b: &&LineBox| {
        let (a, b) = (a.distance(x, y), b.distance(x, y));
        a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
    };
    let line = (page.lines.iter().filter(within).min_by(nearest))
        .or_else(|| page.lines.iter().min_by(nearest))?;
    Some(Caret {
        block: line.block,
        offset: line.offset_at(x),
    })
}

/// Every line of the document in reading order, with its page.
fn lines(doc: &Document) -> impl DoubleEndedIterator<Item = (usize, &LineBox)> {
    doc.pages
        .iter()
        .enumerate()
        .flat_map(|(number, page)| page.lines.iter().map(move |line| (number, line)))
}

/// Which line of [`lines`] a caret is on — at a soft break the later one, as [`locate`] has it.
fn line_of(doc: &Document, at: Caret) -> Option<usize> {
    lines(doc)
        .enumerate()
        .filter(|(_, (_, line))| line.holds(at))
        .last()
        .map(|(index, _)| index)
}

/// Move a caret `delta` lines — Down and Up, and a screenful with a bigger number — keeping as
/// near `goal_x` as each line allows, across paragraphs, table cells and pages. It stops at
/// the document's first and last line. `goal_x` is a page x, a [`Spot::x`] the caller keeps
/// until the caret moves sideways.
#[must_use]
pub fn step(doc: &Document, at: Caret, delta: isize, goal_x: f32) -> Caret {
    let Some(from) = line_of(doc, at) else {
        return at;
    };
    let to = from.saturating_add_signed(delta);
    let to = lines(doc).nth(to).or_else(|| lines(doc).next_back());
    to.map_or(at, |(_, line)| Caret {
        block: line.block,
        offset: line.offset_at(goal_x),
    })
}

/// The picture of the text drawn under `(x, y)` on `page`, topmost first: its caret and its box.
#[must_use]
pub fn picture_at(doc: &Document, page: usize, x: f32, y: f32) -> Option<(Caret, Rect)> {
    pictures(doc.pages.get(page)?)
        .rev()
        .find(|(_, rect)| rect.holds(x, y))
}

/// Where the picture at `at` is drawn: its page and its box. `None` for a caret in front of
/// anything else, or a picture on no page.
#[must_use]
pub fn picture_box(doc: &Document, at: Caret) -> Option<(usize, Rect)> {
    doc.pages.iter().enumerate().find_map(|(number, page)| {
        pictures(page).find_map(|(caret, rect)| (caret == at).then_some((number, rect)))
    })
}

/// The pictures of the text on `page`, in the order they are drawn.
fn pictures(page: &Page) -> impl DoubleEndedIterator<Item = (Caret, Rect)> + '_ {
    page.ops.iter().filter_map(|op| match op {
        crate::ops::Op::Image {
            x,
            y,
            width,
            height,
            at: Some(at),
            ..
        } => Some((
            *at,
            Rect {
                x: *x,
                y: *y,
                width: *width,
                height: *height,
            },
        )),
        _ => None,
    })
}

/// The two ends of the caret's own line — Home and End.
#[must_use]
pub fn line_bounds(doc: &Document, at: Caret) -> Option<(Caret, Caret)> {
    let (_, line) = lines(doc).nth(line_of(doc, at)?)?;
    let caret = |offset| Caret {
        block: line.block,
        offset,
    };
    Some((caret(line.start), caret(line.end)))
}

/// The blocks with a line on `pages`, lowest to highest — table cells can put blocks out of order
/// on a page. `None` when those pages have no text.
#[must_use]
pub fn blocks_on(doc: &Document, pages: std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
    let blocks = doc
        .pages
        .get(pages)?
        .iter()
        .flat_map(|page| &page.lines)
        .map(|line| line.block);
    let (low, high) = blocks.fold(None, |range: Option<(usize, usize)>, block| {
        Some(range.map_or((block, block), |(low, high)| {
            (low.min(block), high.max(block))
        }))
    })?;
    Some(low..high + 1)
}

/// The rectangles covering the text between two carets, in either order: one per line, on its
/// page. What a selection, a find hit or a misspelt word's underline is drawn from.
#[must_use]
pub fn selection(doc: &Document, from: Caret, to: Caret) -> Vec<(usize, Rect)> {
    selection_on(doc, 0..doc.pages.len(), from, to)
}

/// [`selection`] on `pages` alone — what a window showing a few of them draws.
#[must_use]
pub fn selection_on(
    doc: &Document,
    pages: std::ops::Range<usize>,
    from: Caret,
    to: Caret,
) -> Vec<(usize, Rect)> {
    let (from, to) = (from.min(to), from.max(to));
    let mut out = Vec::new();
    let skip = pages.start;
    let pages = doc.pages.get(pages).unwrap_or_default();
    for (number, page) in pages.iter().enumerate().map(|(at, page)| (at + skip, page)) {
        for line in &page.lines {
            let caret = |offset| Caret {
                block: line.block,
                offset,
            };
            let (lo, hi) = (from.max(caret(line.start)), to.min(caret(line.end)));
            if lo >= hi {
                continue;
            }
            let (left, right) = (line.x(lo.offset), line.x(hi.offset));
            out.push((
                number,
                Rect {
                    x: left.min(right),
                    y: line.top,
                    width: (right - left).abs(),
                    height: line.height,
                },
            ));
        }
    }
    out
}

/// The printed pages are what a window's caret moves over by lines.
impl grind_text::caret::Lines for Document {
    fn x(&self, at: Caret) -> Option<f32> {
        locate(self, at).map(|spot| spot.x)
    }

    fn step(&self, at: Caret, delta: isize, goal: f32) -> Caret {
        step(self, at, delta, goal)
    }

    fn bounds(&self, at: Caret) -> Option<(Caret, Caret)> {
        line_bounds(self, at)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Fonts, Typesetter, text};
    use grind_text::App;

    fn set(app: &App) -> Document {
        text::typeset(
            app,
            &Typesetter::new(Fonts::bundled()),
            &text::Options::default(),
        )
    }

    fn fodt(styles: &str, body: &str) -> App {
        let bytes = format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:mimetype="application/vnd.oasis.opendocument.text">
            <office:automatic-styles>{styles}</office:automatic-styles>
            <office:body><office:text>{body}</office:text></office:body></office:document>"#
        );
        let app = App::new();
        app.open_bytes("a.fodt", bytes.as_bytes()).unwrap();
        app
    }

    const STYLES: &str = r#"<style:style style:name="J" style:family="paragraph"><style:paragraph-properties fo:text-align="justify" fo:text-indent="1cm"/></style:style>
        <style:style style:name="C" style:family="paragraph"><style:paragraph-properties fo:text-align="center"/></style:style>
        <style:style style:name="B" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>"#;

    /// Paragraphs enough for three pages: justified with an indent, centred, plain with a bold
    /// word, and a table.
    fn long() -> App {
        let words = "AVATAR To office waffle ".repeat(30);
        let one = format!(
            r#"<text:p text:style-name="J">{words}</text:p><text:p text:style-name="C">middle of it</text:p><text:p>plain <text:span text:style-name="B">bold</text:span> plain {words}</text:p>"#
        );
        let mut body = one.repeat(12);
        body.push_str(
            r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell><text:p>left cell</text:p></table:table-cell><table:table-cell><text:p>right cell</text:p></table:table-cell></table:table-row></table:table><text:p>after</text:p>"#,
        );
        fodt(STYLES, &body)
    }

    /// Two pages of 100 by 100: block 1's two lines, the second half of it on the next page with
    /// block 2, and two pictures there, one over the other.
    pub(crate) fn drawn_by_hand() -> Document {
        let line = |block, start: usize, xs: &[f32], top: f32, last| LineBox {
            block,
            start,
            end: start + xs.len() - 1,
            top,
            height: 10.0,
            baseline: top + 8.0,
            xs: xs.to_vec(),
            last,
        };
        let picture = |x: f32, offset| crate::ops::Op::Image {
            x,
            y: 50.0,
            width: 20.0,
            height: 10.0,
            mime: "image/png".into(),
            data: std::sync::Arc::default(),
            crop: [0.0; 4],
            mark: crate::ops::Mark::Decoration,
            at: Some(Caret { block: 2, offset }),
        };
        let page = |ops, lines| {
            std::sync::Arc::new(Page {
                width: 100.0,
                height: 100.0,
                ops,
                lines,
                columns: vec![],
                cells: vec![],
                start: None,
                end: None,
            })
        };
        Document {
            pages: vec![
                page(
                    vec![],
                    vec![
                        line(1, 0, &[10.0, 20.0, 30.0], 10.0, false),
                        line(1, 2, &[12.0, 22.0], 20.0, false),
                    ],
                ),
                page(
                    vec![picture(10.0, 0), picture(20.0, 1)],
                    vec![
                        line(1, 3, &[14.0, 24.0], 10.0, true),
                        line(2, 0, &[40.0, 50.0, 60.0], 50.0, true),
                    ],
                ),
            ],
            ..Document::default()
        }
    }

    fn at(block: usize, offset: usize) -> Caret {
        Caret { block, offset }
    }

    /// Three columns, the first two of the second row one cell: an edge for each cell ending
    /// before the table does, found from either side of it and in its own row alone.
    #[test]
    fn a_columns_edge_is_found_beside_it() {
        let cell =
            |text: &str| format!("<table:table-cell><text:p>{text}</text:p></table:table-cell>");
        let app = fodt(
            "",
            &format!(
                r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="3"/><table:table-row>{}{}{}</table:table-row><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>wide</text:p></table:table-cell><table:covered-table-cell/>{}</table:table-row></table:table><text:p>after</text:p>"#,
                cell("a"),
                cell("b"),
                cell("c"),
                cell("d")
            ),
        );
        let doc = set(&app);
        let edges = &doc.pages[0].columns;
        let columns: Vec<_> = edges.iter().map(|edge| (edge.block, edge.column)).collect();
        assert_eq!(columns, [(0, 0), (1, 1), (3, 1)]);
        let [first, second, merged] = edges[..] else {
            panic!("{edges:?}")
        };
        let third = 170.0 * 72.0 / 25.4 / 3.0;
        assert!((second.x - first.x - third).abs() < 0.1, "{edges:?}");
        assert!((merged.x - second.x).abs() < 0.1 && merged.top > second.top);
        let at = |x: f32, edge: ColumnEdge| column_edge(&doc, 0, x, edge.top + 2.0);
        assert_eq!(at(first.x - 2.5, first), Some(first));
        assert_eq!(at(first.x + 2.5, first), Some(first));
        assert_eq!(at(first.x + 3.5, first), None);
        assert_eq!(
            at(first.x, merged),
            None,
            "a merged cell has no edge inside it"
        );
        assert_eq!(at(merged.x, merged), Some(merged));
        assert_eq!(column_edge(&doc, 0, first.x, first.top - 1.0), None);
        assert_eq!(column_edge(&doc, 7, first.x, first.top), None);
    }

    /// Beside short text and under it, a click is in the cell it is on, not on the nearer line of
    /// the next one.
    #[test]
    fn a_click_in_a_cell_stays_in_it() {
        let app = fodt(
            "",
            r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>one</text:p><text:p>two</text:p><text:p>three</text:p></table:table-cell></table:table-row></table:table><text:p>after</text:p>"#,
        );
        let doc = set(&app);
        let edge = doc.pages[0].columns[0];
        let bottom = edge.top + edge.height;
        assert_eq!(hit(&doc, 0, edge.x - 3.0, edge.top + 8.0), Some(at(0, 1)));
        assert_eq!(hit(&doc, 0, edge.x - 200.0, bottom - 3.0), Some(at(0, 1)));
        assert_eq!(hit(&doc, 0, edge.x + 1.0, bottom - 3.0), Some(at(3, 0)));
        assert_eq!(hit(&doc, 0, edge.x - 3.0, bottom + 8.0), Some(at(4, 5)));
        let cells: Vec<_> = (doc.pages[0].cells.iter())
            .map(|cell| cell.blocks.clone())
            .collect();
        assert_eq!(cells, [0..1, 1..4]);
    }

    #[test]
    fn a_caret_is_on_the_last_line_holding_it() {
        let doc = drawn_by_hand();
        let spot =
            |block, offset| locate(&doc, at(block, offset)).map(|s| (s.page, s.x, s.top, s.height));
        assert_eq!(spot(1, 0), Some((0, 10.0, 10.0, 10.0)));
        assert_eq!(spot(1, 1), Some((0, 20.0, 10.0, 10.0)));
        assert_eq!(spot(1, 2), Some((0, 12.0, 20.0, 10.0)), "a soft break");
        assert_eq!(spot(1, 3), Some((1, 14.0, 10.0, 10.0)), "over a page");
        assert_eq!(spot(1, 4), Some((1, 24.0, 10.0, 10.0)));
        assert_eq!(spot(2, 2), Some((1, 60.0, 50.0, 10.0)));
        assert_eq!((spot(1, 5), spot(0, 0)), (None, None));

        use grind_text::caret::Lines;
        assert_eq!(doc.x(at(1, 3)), Some(14.0));
        assert_eq!(doc.bounds(at(1, 3)), Some((at(1, 3), at(1, 4))));
        assert_eq!(doc.bounds(at(1, 1)), Some((at(1, 0), at(1, 2))));
        assert_eq!(Lines::step(&doc, at(1, 1), 1, 20.0), at(1, 3));
    }

    /// A point between lines is on the nearest; beside one, at its nearer end.
    #[test]
    fn a_point_is_on_the_nearest_line_then_the_nearest_character() {
        let doc = drawn_by_hand();
        for ((page, x, y), meant) in [
            ((0, 16.0, 12.0), (1, 1)),
            ((0, 14.0, 12.0), (1, 0)),
            ((0, 14.0, 24.0), (1, 2)),
            ((0, 90.0, 0.0), (1, 2)),
            ((0, 0.0, 99.0), (1, 2)),
            ((1, 0.0, 34.0), (1, 3)),
            ((1, 0.0, 36.0), (2, 0)),
            ((1, 99.0, 55.0), (2, 2)),
        ] {
            let meant = Some(at(meant.0, meant.1));
            assert_eq!(hit(&doc, page, x, y), meant, "{page} {x} {y}");
        }
        // Two cells' lines at one height: the nearer across.
        let beside = |x: f32| {
            let mut doc = drawn_by_hand();
            std::sync::Arc::make_mut(&mut doc.pages[1]).lines[0].top = 50.0;
            hit(&doc, 1, x, 55.0).map(|caret| caret.block)
        };
        assert_eq!((beside(30.0), beside(34.0)), (Some(1), Some(2)));
        assert_eq!((beside(20.0), beside(45.0)), (Some(1), Some(2)));
    }

    #[test]
    fn a_selection_and_its_blocks_are_the_ones_on_the_pages_asked_about() {
        let doc = drawn_by_hand();
        let rect = |x, y, width| Rect {
            x,
            y,
            width,
            height: 10.0,
        };
        let all = [
            (0, rect(20.0, 10.0, 10.0)),
            (0, rect(12.0, 20.0, 10.0)),
            (1, rect(14.0, 10.0, 10.0)),
            (1, rect(40.0, 50.0, 10.0)),
        ];
        assert_eq!(selection(&doc, at(2, 1), at(1, 1)), all);
        assert_eq!(selection_on(&doc, 1..2, at(1, 1), at(2, 1)), all[2..]);
        assert_eq!(selection_on(&doc, 0..1, at(1, 1), at(2, 1)), all[..2]);
        assert_eq!(blocks_on(&doc, 0..1), Some(1..2));
        assert_eq!(blocks_on(&doc, 0..2), Some(1..3));
        assert_eq!(blocks_on(&Document::default(), 0..0), None);
    }

    #[test]
    fn a_picture_is_found_under_a_point_the_topmost_first() {
        let doc = drawn_by_hand();
        let under = |x, y| picture_at(&doc, 1, x, y).map(|(caret, rect)| (caret.offset, rect.x));
        assert_eq!(under(10.0, 50.0), Some((0, 10.0)));
        assert_eq!(under(25.0, 55.0), Some((1, 20.0)), "over the first");
        assert_eq!(under(39.0, 59.0), Some((1, 20.0)));
        for (x, y) in [(9.0, 55.0), (40.0, 55.0), (25.0, 49.0), (25.0, 60.0)] {
            assert_eq!(under(x, y), None, "{x} {y}");
        }
        assert_eq!(picture_at(&doc, 0, 25.0, 55.0), None);
        assert_eq!(picture_at(&doc, 7, 25.0, 55.0), None);
        let place = picture_box(&doc, at(2, 1)).map(|(page, rect)| (page, rect.x));
        assert_eq!(place, Some((1, 20.0)));
        assert_eq!(picture_box(&doc, at(2, 2)), None);
    }

    #[test]
    fn a_click_where_a_caret_is_drawn_is_that_caret() {
        let app = long();
        let doc = set(&app);
        assert!(doc.pages.len() >= 3, "{} pages", doc.pages.len());
        let mut checked = 0;
        for view in app.get_viewport(0..app.block_count()).iter() {
            for offset in 0..=view.text.chars().count() {
                let at = Caret {
                    block: view.index,
                    offset,
                };
                let spot = locate(&doc, at).unwrap_or_else(|| panic!("{at:?} is on no page"));
                let back = hit(&doc, spot.page, spot.x, spot.top + spot.height / 2.0);
                // Two offsets can share an x: a space the line broke at hangs at zero width
                // only when it is not there, so the first of them is what a click means.
                let same_x = back.is_some_and(|back| {
                    back.block == at.block
                        && locate(&doc, back).is_some_and(|other| {
                            other.page == spot.page
                                && (other.x - spot.x).abs() < 1e-3
                                && other.top == spot.top
                        })
                });
                assert!(back == Some(at) || same_x, "{at:?} came back as {back:?}");
                checked += 1;
            }
        }
        assert!(checked > 5000, "{checked}");
    }

    #[test]
    fn a_caret_at_a_soft_break_is_at_the_start_of_the_later_line() {
        let app = fodt("", &format!("<text:p>{}</text:p>", "word ".repeat(40)));
        let doc = set(&app);
        let lines = &doc.pages[0].lines;
        assert!(lines.len() >= 2);
        let shared = lines[0].end;
        assert_eq!(shared, lines[1].start);
        let spot = locate(
            &doc,
            Caret {
                block: 0,
                offset: shared,
            },
        )
        .unwrap();
        assert_eq!(spot.top, lines[1].top);
        assert_eq!(spot.x, lines[1].x(shared));
        // The paragraph's very end has no later line.
        let end = lines.last().unwrap();
        let spot = locate(
            &doc,
            Caret {
                block: 0,
                offset: end.end,
            },
        )
        .unwrap();
        assert_eq!((spot.top, spot.x), (end.top, end.x(end.end)));
    }

    #[test]
    fn a_click_off_the_text_is_the_text_beside_it() {
        let app = fodt("", "<text:p>one two</text:p><text:p>three</text:p>");
        let doc = set(&app);
        let (first, second) = (&doc.pages[0].lines[0], &doc.pages[0].lines[1]);
        let middle = first.top + first.height / 2.0;
        assert_eq!(
            hit(&doc, 0, 0.0, middle),
            Some(Caret {
                block: 0,
                offset: 0
            })
        );
        assert_eq!(
            hit(&doc, 0, 590.0, middle),
            Some(Caret {
                block: 0,
                offset: 7
            })
        );
        assert_eq!(
            hit(&doc, 0, 590.0, 800.0),
            Some(Caret {
                block: 1,
                offset: 5
            })
        );
        assert_eq!(
            hit(&doc, 0, 0.0, 0.0),
            Some(Caret {
                block: 0,
                offset: 0
            })
        );
        assert_eq!(
            hit(&doc, 0, second.x(2) + 0.1, second.top + 1.0),
            Some(Caret {
                block: 1,
                offset: 2
            })
        );
        assert_eq!(hit(&doc, 7, 10.0, 10.0), None);
    }

    #[test]
    fn a_click_in_a_table_cell_is_in_that_cell() {
        let app = long();
        let doc = set(&app);
        let views = app.get_viewport(0..app.block_count());
        let right = views.iter().find(|view| view.text == "right cell").unwrap();
        let spot = locate(
            &doc,
            Caret {
                block: right.index,
                offset: 3,
            },
        )
        .unwrap();
        let line = doc.pages[spot.page]
            .lines
            .iter()
            .find(|line| line.block == right.index)
            .unwrap();
        // Past the end of the right cell's text, on its line.
        assert_eq!(
            hit(&doc, spot.page, line.x(line.end) + 40.0, spot.top + 2.0),
            Some(Caret {
                block: right.index,
                offset: 10
            })
        );
    }

    #[test]
    fn down_and_up_walk_the_lines_across_paragraphs_and_pages() {
        let app = long();
        let doc = set(&app);
        let all: Vec<(usize, &LineBox)> = lines(&doc).collect();
        // From the first line down to the last, one line at a time, never skipping one.
        let mut at = Caret {
            block: 0,
            offset: 0,
        };
        let goal = locate(&doc, at).unwrap().x;
        for (index, (_, line)) in all.iter().enumerate().skip(1) {
            at = step(&doc, at, 1, goal);
            assert_eq!(line_of(&doc, at), Some(index), "{at:?}");
            assert_eq!(at.block, line.block);
        }
        assert_eq!(
            step(&doc, at, 1, goal),
            at,
            "the last line is where Down stops"
        );
        // A screenful up, and back to the top however far is asked.
        let up = step(&doc, at, -30, goal);
        assert_eq!(line_of(&doc, up), Some(all.len() - 31));
        let top = step(&doc, at, -100_000, goal);
        assert_eq!(line_of(&doc, top), Some(0));
        assert_eq!(step(&doc, top, -1, goal), top);
    }

    #[test]
    fn down_keeps_its_column_through_a_short_line() {
        let app = fodt(
            "",
            "<text:p>a long line of some text</text:p><text:p>x</text:p><text:p>a long line of some text</text:p>",
        );
        let doc = set(&app);
        let from = Caret {
            block: 0,
            offset: 20,
        };
        let goal = locate(&doc, from).unwrap().x;
        let short = step(&doc, from, 1, goal);
        assert_eq!(
            short,
            Caret {
                block: 1,
                offset: 1
            }
        );
        assert_eq!(
            step(&doc, short, 1, goal),
            Caret {
                block: 2,
                offset: 20
            }
        );
    }

    #[test]
    fn home_and_end_are_the_ends_of_the_carets_own_line() {
        let app = fodt("", &format!("<text:p>{}</text:p>", "word ".repeat(40)));
        let doc = set(&app);
        let lines = &doc.pages[0].lines;
        let second = &lines[1];
        let inside = Caret {
            block: 0,
            offset: second.start + 3,
        };
        let ends = line_bounds(&doc, inside).unwrap();
        assert_eq!((ends.0.offset, ends.1.offset), (second.start, second.end));
        // The offset two lines share is the later line's start.
        let shared = Caret {
            block: 0,
            offset: second.start,
        };
        assert_eq!(line_bounds(&doc, shared).unwrap().0.offset, second.start);
        assert_eq!(
            line_bounds(
                &doc,
                Caret {
                    block: 9,
                    offset: 0
                }
            ),
            None
        );
    }

    #[test]
    fn a_selection_is_one_rectangle_a_line() {
        let app = fodt(
            "",
            &format!(
                "<text:p>{}</text:p><text:p>next</text:p>",
                "word ".repeat(40)
            ),
        );
        let doc = set(&app);
        let lines = &doc.pages[0].lines;
        let from = Caret {
            block: 0,
            offset: 2,
        };
        let to = Caret {
            block: 1,
            offset: 2,
        };
        let rects = selection(&doc, from, to);
        assert_eq!(rects.len(), lines.len(), "every line is touched");
        assert_eq!(rects, selection(&doc, to, from), "in either order");
        let (page, first) = rects[0];
        assert_eq!(page, 0);
        assert_eq!(first.x, lines[0].x(2));
        assert_eq!(first.x + first.width, lines[0].x(lines[0].end));
        let (_, last) = rects[rects.len() - 1];
        let next = lines.last().unwrap();
        assert_eq!((last.x, last.width), (next.x(0), next.x(2) - next.x(0)));
        assert_eq!(selection(&doc, from, from), vec![]);
    }

    #[test]
    fn a_caret_across_a_page_break_is_on_the_page_its_line_is_on() {
        let app = long();
        let doc = set(&app);
        for (number, page) in doc.pages.iter().enumerate().skip(1) {
            let first = &page.lines[0];
            let at = Caret {
                block: first.block,
                offset: first.start,
            };
            let spot = locate(&doc, at).unwrap();
            assert_eq!((spot.page, spot.top), (number, first.top), "{at:?}");
        }
    }
}
