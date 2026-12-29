// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A page as data: everything decided, nothing drawn (`doc/pdf-export.md`, "The display list is
//! the seam"). The PDF and the preview's raster execute the same list, so the preview is the PDF
//! by construction.
//!
//! Coordinates are **points from the page's top-left corner, y growing down**, as every layout in
//! the suite measures; a backend whose y grows up (a PDF's user space) flips once.

use std::sync::Arc;

use crate::fonts::FaceId;
use crate::metrics::Glyph;

/// An opaque colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0, 0, 0);

    /// `#rrggbb`, ODF's only spelling of a colour (`fo:color`). Anything else is `None`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Rgb> {
        let hex = value.trim().strip_prefix('#')?;
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
        Some(Rgb(channel(0)?, channel(2)?, channel(4)?))
    }
}

/// What a piece of content *is*, for a tagged PDF's structure: part of a block's text, the
/// label in front of a list item, or decoration a reader should skip (a table's rule, a
/// highlight behind a word).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Content(usize),
    Label(usize),
    Decoration,
}

impl Mark {
    fn shifted(self, by: isize) -> Mark {
        match self {
            Mark::Content(block) => Mark::Content(block.saturating_add_signed(by)),
            Mark::Label(block) => Mark::Label(block.saturating_add_signed(by)),
            Mark::Decoration => Mark::Decoration,
        }
    }
}

/// One block's place in the document's structure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Element {
    Paragraph {
        block: usize,
    },
    Heading {
        block: usize,
        level: u32,
        title: String,
    },
    ListItem {
        block: usize,
        depth: u32,
        numbered: bool,
    },
    Figure {
        block: usize,
        alt: Option<String>,
    },
    /// A block in a table cell. `table` is the table's name, which is what tells one table from
    /// the next in a flat sequence of blocks.
    Cell {
        block: usize,
        table: String,
        row: u32,
        column: u32,
    },
}

impl Element {
    #[must_use]
    pub fn block(&self) -> usize {
        match self {
            Element::Paragraph { block }
            | Element::Heading { block, .. }
            | Element::ListItem { block, .. }
            | Element::Figure { block, .. }
            | Element::Cell { block, .. } => *block,
        }
    }

    /// This element `by` blocks further on.
    pub(crate) fn shifted(&self, by: isize) -> Element {
        let mut element = self.clone();
        let (Element::Paragraph { block }
        | Element::Heading { block, .. }
        | Element::ListItem { block, .. }
        | Element::Figure { block, .. }
        | Element::Cell { block, .. }) = &mut element;
        *block = block.saturating_add_signed(by);
        element
    }
}

/// One thing to put on a page.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Shaped glyphs on a baseline starting at `(x, y)`. `text` is what they were shaped from,
    /// and each glyph's `text` range indexes into it.
    Text {
        x: f32,
        y: f32,
        face: FaceId,
        size: f32,
        glyphs: Vec<Glyph>,
        text: String,
        color: Rgb,
        mark: Mark,
    },
    /// A filled rectangle: a highlight behind text.
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: Rgb,
    },
    /// A rectangle going from one colour at its left edge to another at its right: a data bar.
    Shade {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        left: Rgb,
        right: Rgb,
    },
    /// A straight stroke: an underline, a strike-through, a table's rule.
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: Rgb,
    },
    /// Where a link is: `href` as the document spells it, a web address or `#` a bookmark.
    /// Nothing is drawn; a PDF makes it something to click.
    Link {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        href: String,
    },
    /// A picture, scaled into its box.
    Image {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        mime: String,
        data: Arc<Vec<u8>>,
        /// The fractions of its height and width cut from its top, right, bottom and left, what
        /// is left stretched to the box; a negative one is empty room on that side.
        crop: [f32; 4],
        mark: Mark,
        /// Where it is in the text, for a picture of the document's own text: what a click on
        /// it selects. `None` for a bullet, a page's background, a header's picture.
        at: Option<grind_text::Caret>,
    },
    /// What follows, up to its [`Op::Restore`], shows only within this box.
    Clip {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    },
    /// What follows, up to its [`Op::Restore`], is turned anticlockwise about this point.
    Turn { degrees: f32, about: (f32, f32) },
    /// The end of the last [`Op::Clip`] or [`Op::Turn`] still open.
    Restore,
}

impl Op {
    /// It `scale` times as big, and that moved by `(dx, dy)`.
    pub(crate) fn placed(mut self, scale: f32, (dx, dy): (f32, f32)) -> Op {
        let right = |x: &mut f32| *x = *x * scale + dx;
        let down = |y: &mut f32| *y = *y * scale + dy;
        match &mut self {
            Op::Text {
                x, y, size, glyphs, ..
            } => {
                right(x);
                down(y);
                *size *= scale;
                for glyph in glyphs {
                    glyph.x_advance *= scale;
                    glyph.x_offset *= scale;
                    glyph.y_offset *= scale;
                    glyph.size = glyph.size.map(|size| size * scale);
                }
            }
            Op::Rect {
                x,
                y,
                width,
                height,
                ..
            }
            | Op::Shade {
                x,
                y,
                width,
                height,
                ..
            }
            | Op::Link {
                x,
                y,
                width,
                height,
                ..
            }
            | Op::Image {
                x,
                y,
                width,
                height,
                ..
            }
            | Op::Clip {
                x,
                y,
                width,
                height,
            } => {
                right(x);
                down(y);
                *width *= scale;
                *height *= scale;
            }
            Op::Line {
                from, to, width, ..
            } => {
                for (x, y) in [from, to] {
                    right(x);
                    down(y);
                }
                *width *= scale;
            }
            Op::Turn { about, .. } => {
                right(&mut about.0);
                down(&mut about.1);
            }
            Op::Restore => {}
        }
        self
    }
}

/// One page, its size and what is on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub width: f32,
    pub height: f32,
    pub ops: Vec<Op>,
    /// Where each line of text on the page is, for carets and clicks ([`crate::place`]).
    pub lines: Vec<crate::place::LineBox>,
    /// Where each table column on the page ends, one for each cell ending there.
    pub columns: Vec<crate::place::ColumnEdge>,
    /// Each table cell on the page.
    pub cells: Vec<crate::place::CellArea>,
    /// The first character on the page, and one past the last — `None` on a page with no text
    /// at all. A page that ends where the next begins is the cut `grind text pages` prints.
    pub start: Option<grind_text::Caret>,
    pub end: Option<grind_text::Caret>,
}

impl Page {
    /// Its size as paper, with no margins of its own to state.
    #[must_use]
    pub fn paper(&self) -> grind_core::page::PageGeometry {
        let mm = |points: f32| f64::from(points) * 25.4 / 72.0;
        grind_core::page::PageGeometry {
            width: mm(self.width),
            height: mm(self.height),
            ..grind_core::page::PageGeometry::a4()
        }
    }

    /// This page with every block it holds `by` further on: what it is after blocks were added
    /// or taken out before it.
    pub(crate) fn shifted(&self, by: isize) -> Page {
        let mut page = self.clone();
        for op in &mut page.ops {
            if let Op::Text { mark, .. } | Op::Image { mark, .. } = op {
                *mark = mark.shifted(by);
            }
            if let Op::Image { at: Some(at), .. } = op {
                at.block = at.block.saturating_add_signed(by);
            }
        }
        for line in &mut page.lines {
            line.block = line.block.saturating_add_signed(by);
        }
        for edge in &mut page.columns {
            edge.block = edge.block.saturating_add_signed(by);
        }
        for cell in &mut page.cells {
            cell.blocks.start = cell.blocks.start.saturating_add_signed(by);
            cell.blocks.end = cell.blocks.end.saturating_add_signed(by);
        }
        for caret in [&mut page.start, &mut page.end].into_iter().flatten() {
            caret.block = caret.block.saturating_add_signed(by);
        }
        page
    }
}

/// A heading, for the PDF's outline (its bookmarks pane).
#[derive(Clone, Debug, PartialEq)]
pub struct Heading {
    pub level: u32,
    pub title: String,
    /// Which block it is, and the number its page is printed with, as its page writes numbers —
    /// what a table of contents lists.
    pub block: grind_text::model::BlockId,
    pub shown: String,
    /// 0-based.
    pub page: usize,
    /// The top of its first line, from the top of the page.
    pub y: f32,
}

/// A whole document, typeset.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Document {
    /// Shared, so a page a later setting finds unchanged is that page again, not a copy.
    pub pages: Vec<std::sync::Arc<Page>>,
    pub outline: Vec<Heading>,
    /// Every block that printed, in document order, as what it is.
    pub structure: Vec<Element>,
    /// Each page's fingerprint: a hash of everything its drawing read, so a page whose
    /// fingerprint a later setting finds again is that page and need not be drawn
    /// (`crate::text::typeset_after`). Empty for a document not set here.
    pub keys: Vec<u64>,
    /// Whether the pages are bands of one column, each right under the one before, and not paper.
    pub continuous: bool,
    /// How the pages were cut, for the next setting to start from.
    pub(crate) cut: Option<std::sync::Arc<crate::text::Cut>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_read_as_odf_spells_it_and_nothing_else_is() {
        assert_eq!(Rgb::parse("#1a2B3c"), Some(Rgb(0x1a, 0x2b, 0x3c)));
        assert_eq!(Rgb::parse("1a2b3c"), None);
        assert_eq!(Rgb::parse("#fff"), None);
        assert_eq!(Rgb::parse("red"), None);
        assert_eq!(Rgb::parse("#ééé"), None);
    }
}
