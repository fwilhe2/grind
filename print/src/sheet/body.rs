// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The cells of one page, in points from their own corner: fills, borders, text, checkboxes,
//! charts, gridlines and headings, in that order.

use std::ops::Range;
use std::sync::Arc;

use grind_core::color::document_ink;
use grind_core::layout::{Fragment, Metrics, wrap};
use grind_core::style::TextStyle;
use grind_sheet::look::{self, Align, VAlign};
use grind_sheet::style::CellStyle;
use grind_sheet::{CellValue, PageStyle, Pos, Viewport, numfmt};

use super::marginal::Room;
use super::paging::Run;
use super::{Face, PAD, Placed, Sheet, points};
use crate::ops::{Element, Mark, Op, Rgb};

const WHITE: (u8, u8, u8) = (255, 255, 255);
const BLACK: (u8, u8, u8) = (0, 0, 0);
/// The width of a gridline.
const HAIRLINE: f64 = 0.1;
/// The side of a checkbox, 3 mm.
const CHECKBOX: f64 = 8.5;

/// A page's cells as drawn, and how big: across and down in points before they are scaled.
pub(super) struct Body {
    pub ops: Vec<Op>,
    pub size: (f64, f64),
    pub scale: f64,
}

impl Body {
    pub(super) const EMPTY: Body = Body {
        ops: Vec::new(),
        size: (0.0, 0.0),
        scale: 1.0,
    };

    /// Its ops where they go on the page: in the corner its margins and header leave, or centred.
    pub(super) fn placed(self, page: &PageStyle, room: &Room) -> impl Iterator<Item = Op> + use<> {
        let scale = self.scale;
        let (across, down) = room.body(scale);
        let free = |on: bool, all: f64, own: f64| {
            if on {
                ((all - own * scale) / 2.0).max(0.0)
            } else {
                0.0
            }
        };
        let x = room.left + free(page.centred.0, across, self.size.0);
        let y = room.top + room.header * scale + free(page.centred.1, down, self.size.1);
        let at = (x as f32, y as f32);
        (self.ops.into_iter()).map(move |op| op.placed(scale as f32, at))
    }
}

/// A rectangle in points: left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

impl Rect {
    fn width(self) -> f64 {
        self.x1 - self.x0
    }

    fn height(self) -> f64 {
        self.y1 - self.y0
    }

    fn within(self, other: Rect) -> bool {
        self.x0 >= other.x0 && self.x1 <= other.x1 && self.y0 >= other.y0 && self.y1 <= other.y1
    }

    fn cut(self, by: Rect) -> Rect {
        Rect {
            x0: self.x0.max(by.x0),
            y0: self.y0.max(by.y0),
            x1: self.x1.min(by.x1).max(self.x0.max(by.x0)),
            y1: self.y1.min(by.y1).max(self.y0.max(by.y0)),
        }
    }

    fn clip(self) -> Op {
        Op::Clip {
            x: self.x0 as f32,
            y: self.y0 as f32,
            width: self.width() as f32,
            height: self.height() as f32,
        }
    }

    fn filled(self, color: (u8, u8, u8)) -> Op {
        Op::Rect {
            x: self.x0 as f32,
            y: self.y0 as f32,
            width: self.width() as f32,
            height: self.height() as f32,
            color: Rgb(color.0, color.1, color.2),
        }
    }
}

/// How a piece of text looks.
pub(super) struct Look {
    pub text: TextStyle,
    ink: Rgb,
    under: bool,
    through: bool,
}

impl Look {
    pub(super) fn of(style: &CellStyle) -> Self {
        let own = style.color.as_deref().and_then(grind_core::color::parse);
        let (r, g, b) = document_ink(own, fill(style), WHITE, BLACK, false);
        Look {
            text: look::text_style(Some(style)),
            ink: Rgb(r, g, b),
            under: style.is_underlined(),
            through: (style.line_through.as_deref()).is_some_and(|line| line != "none"),
        }
    }
}

/// The fill of a cell, where it has one.
fn fill(style: &CellStyle) -> Option<(u8, u8, u8)> {
    grind_core::color::parse(style.background.as_deref()?)
}

fn strokes(cell: Rect, style: &CellStyle) -> Vec<look::Stroke> {
    let at = (cell.x0, cell.y0, cell.width(), cell.height());
    look::border_strokes(at, style, WHITE, false, 0.0)
}

/// A border's stroke as a line, which a rasteriser keeps to a pixel at least.
fn ruled(stroke: look::Stroke) -> Op {
    let (x, y, w, h) = stroke.rect;
    let (from, to) = if w < h {
        ((x + w / 2.0, y), (x + w / 2.0, y + h))
    } else {
        ((x, y + h / 2.0), (x + w, y + h / 2.0))
    };
    let (r, g, b) = stroke.color;
    Op::Line {
        from: (from.0 as f32, from.1 as f32),
        to: (to.0 as f32, to.1 as f32),
        width: w.min(h) as f32,
        color: Rgb(r, g, b),
    }
}

/// Fill `rect`, as one with the cell before it where they are alike: two rectangles side by side
/// show a seam.
fn fill_in(out: &mut Vec<Op>, rect: Rect, color: (u8, u8, u8)) {
    let new = rect.filled(color);
    if let (
        Some(Op::Rect {
            x: left,
            y: top,
            width: wide,
            height: tall,
            color: before,
        }),
        Op::Rect {
            x,
            y,
            width,
            height,
            color,
        },
    ) = (out.last_mut(), &new)
        && (*top, *tall, *before) == (*y, *height, *color)
        && (*left + *wide - x).abs() < 0.01
    {
        *wide = x + width - *left;
        return;
    }
    out.push(new);
}

/// The bar behind a number in `cell`: filled, bordered, and the line it starts from.
fn bar_in(out: &mut Vec<Op>, cell: Rect, style: Option<&CellStyle>, bar: &grind_sheet::Bar) {
    // A window's pixels, of which 4 are 3 points.
    const PIXEL: f64 = 0.75;
    let at = [cell.x0, cell.y0, cell.width(), cell.height()].map(|at| at / PIXEL);
    let ground = style.and_then(fill).unwrap_or(WHITE);
    let own = style.and_then(|style| grind_core::color::parse(style.color.as_deref()?));
    let ink = document_ink(own, style.and_then(fill), WHITE, BLACK, false);
    let paint = bar.paint(at, ground, ink, 8.0);
    let filled = |[x, y, w, h]: [f64; 4], color| {
        let [x0, y0, x1, y1] = [x, y, x + w, y + h].map(|at| at * PIXEL);
        Rect { x0, y0, x1, y1 }.filled(color)
    };
    if let Some([x, y, w, h]) = paint.bar {
        let line = paint.line;
        let ((r, g, b), (r2, g2, b2)) = paint.fill;
        out.push(Op::Shade {
            x: (x * PIXEL) as f32,
            y: (y * PIXEL) as f32,
            width: (w * PIXEL) as f32,
            height: (h * PIXEL) as f32,
            left: Rgb(r, g, b),
            right: Rgb(r2, g2, b2),
        });
        let edges = [
            [x, y, w, line],
            [x, y + h - line, w, line],
            [x, y, line, h],
            [x + w - line, y, line, h],
        ];
        out.extend(edges.map(|edge| filled(edge, paint.border)));
    }
    out.extend((paint.axis).map(|(line, ink)| filled(line, ink)));
}

fn has_border(style: &CellStyle) -> bool {
    let cell = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: 1.0,
        y1: 1.0,
    };
    !strokes(cell, style).is_empty()
}

/// Whether a cell with this style and nothing in it shows.
pub(super) fn is_drawn(style: &CellStyle) -> bool {
    fill(style).is_some() || has_border(style)
}

/// Draw `text` from `at`, the start of its baseline, and say how wide it is.
pub(super) fn set(
    out: &mut Vec<Op>,
    face: &Face,
    text: &str,
    look: &Look,
    at: (f64, f64),
    mark: Mark,
) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let shaped = face.setter.shape(text, &face.style(&look.text));
    let (x, y) = (at.0 as f32, at.1 as f32);
    let run: f32 = shaped.glyphs.iter().map(|glyph| glyph.x_advance).sum();
    let size = shaped.size;
    out.push(Op::Text {
        x,
        y,
        face: shaped.face,
        size,
        glyphs: shaped.glyphs,
        text: text.to_owned(),
        color: look.ink,
        mark,
    });
    // Where the word processor's pages have them.
    for (on, drop) in [(look.under, 0.12), (look.through, -0.3)] {
        if on {
            out.push(Op::Line {
                from: (x, y + size * drop),
                to: (x + run, y + size * drop),
                width: size * 0.06,
                color: look.ink,
            });
        }
    }
    f64::from(run)
}

/// Rows and columns that lie side by side on the page, and what is in them.
struct Block<'a> {
    sheet: &'a Sheet<'a>,
    rows: Run,
    cols: Run,
    cells: Viewport,
    /// Whether it is here for the first time, and not repeated from an earlier page.
    own: bool,
    /// What of the page's corner the headings take.
    corner: (u32, u32),
}

impl Block<'_> {
    /// Where the cells from `from` to `to` are, some of them perhaps out of the block.
    fn rect(&self, from: Pos, to: Pos) -> Rect {
        let edge = |axis: &super::Axis, run: &Run, corner: u32, line: u32| {
            let inside = f64::from(axis.start(line)) - f64::from(axis.start(run.lines.start));
            (f64::from(corner + run.at) + inside) / 20.0
        };
        let tracks = &self.sheet.tracks;
        let across = |line| edge(&tracks.cols, &self.cols, self.corner.0, line);
        let down = |line| edge(&tracks.rows, &self.rows, self.corner.1, line);
        Rect {
            x0: across(from.col),
            y0: down(from.row),
            x1: across(to.col + 1),
            y1: down(to.row + 1),
        }
    }

    fn bounds(&self) -> Rect {
        let (rows, cols) = (&self.rows.lines, &self.cols.lines);
        self.rect(
            Pos::new(rows.start, cols.start),
            Pos::new(rows.end - 1, cols.end - 1),
        )
    }

    /// Every cell and merge that shows, with where it is.
    fn each(&self, mut draw: impl FnMut(Pos, &CellValue, &str, Option<&CellStyle>, Rect, bool)) {
        for (row, col) in super::positions(&self.cells.rows, &self.cells.cols) {
            let at = Pos::new(row, col);
            let rect = self.rect(at, at);
            if rect.width() <= 0.0
                || rect.height() <= 0.0
                || self.cells.merge_at(row, col).is_some()
            {
                continue;
            }
            let value = self.cells.get(row, col).unwrap_or(&CellValue::Empty);
            let text = self.cells.text(row, col).unwrap_or_default();
            draw(at, value, text, self.cells.style(row, col), rect, false);
        }
        for merge in self.cells.merges() {
            let rect = self.rect(merge.anchor, merge.end);
            if rect.width() > 0.0 && rect.height() > 0.0 {
                let style = merge.style.as_ref();
                draw(merge.anchor, &merge.value, &merge.text, style, rect, true);
            }
        }
    }

    /// The data bar of the cell or merge at `at`.
    fn bar(&self, at: Pos) -> Option<&grind_sheet::Bar> {
        match self.cells.merge_at(at.row, at.col) {
            Some(merge) => merge.bar.as_ref(),
            None => self.cells.bar(at.row, at.col),
        }
    }

    /// The room `text`, `wide` and placed by `align`, has in the cell at `at` and the empty ones
    /// beside it.
    fn free(&self, at: Pos, cell: Rect, wide: f64, align: Align) -> Rect {
        let mut out = cell;
        let empty = |col: u32| {
            self.cells.text(at.row, col).is_some_and(str::is_empty)
                && self.cells.merge_at(at.row, col).is_none()
        };
        let over = wide + 2.0 * PAD - cell.width();
        let (left, right) = match align {
            Align::Left => (0.0, over),
            Align::Center => (over / 2.0, over / 2.0),
            Align::Right => (over, 0.0),
        };
        let mut col = at.col + 1;
        while out.x1 < cell.x1 + right && empty(col) {
            out.x1 = self.rect(at, Pos::new(at.row, col)).x1;
            col += 1;
        }
        let mut col = at.col;
        while out.x0 > cell.x0 - left && col > 0 && empty(col - 1) {
            col -= 1;
            out.x0 = self.rect(Pos::new(at.row, col), at).x0;
        }
        out
    }
}

/// Draw a page of these runs of rows and columns, or `None` when there is nothing of its own on it
/// but fills.
pub(super) fn draw(
    sheet: &Sheet,
    page: &PageStyle,
    (rows, cols): (&[Run], &[Run]),
    corner: (u32, u32),
    structure: &mut Vec<Element>,
) -> grind_sheet::Result<Option<Body>> {
    let before = structure.len();
    let mut blocks = Vec::new();
    for (i, row_run) in (1..).zip(rows) {
        for (j, col_run) in (1..).zip(cols) {
            blocks.push(Block {
                sheet,
                rows: row_run.clone(),
                cols: col_run.clone(),
                cells: sheet.app.get_viewport_to_measure(
                    sheet.index,
                    row_run.lines.clone(),
                    col_run.lines.clone(),
                )?,
                own: i == rows.len() && j == cols.len(),
                corner,
            });
        }
    }
    let mut out = Vec::new();
    let mut shows = false;
    for block in &blocks {
        let bounds = block.bounds();
        block.each(|_, _, _, style, rect, _| {
            if let Some(color) = style.and_then(fill) {
                fill_in(&mut out, rect.cut(bounds), color);
            }
        });
    }
    for block in &blocks {
        let bounds = block.bounds();
        block.each(|at, _, _, style, rect, _| {
            let Some(bar) = block.bar(at) else { return };
            shows |= block.own;
            let cut = !rect.within(bounds);
            out.extend(cut.then(|| bounds.clip()));
            bar_in(&mut out, rect, style, bar);
            out.extend(cut.then_some(Op::Restore));
        });
    }
    for block in &blocks {
        let bounds = block.bounds();
        block.each(|_, _, _, style, rect, _| {
            let strokes = style.map_or_default(|style| strokes(rect, style));
            shows |= block.own && !strokes.is_empty();
            let cut = !rect.within(bounds);
            out.extend(cut.then(|| bounds.clip()));
            out.extend(strokes.into_iter().map(ruled));
            out.extend(cut.then_some(Op::Restore));
        });
    }
    // Each page is a table of its own to a reader, repeated cells left out of all but the first.
    let table = format!("{} {}", sheet.name, structure.len());
    for block in &blocks {
        block.each(|at, value, text, style, rect, merged| {
            let blank = !page.shows.zeros && matches!(value, CellValue::Number(0.0));
            let alone = block.bar(at).is_some_and(|bar| !bar.show_value);
            if text.is_empty() || blank || alone {
                return;
            }
            shows |= block.own;
            let mark = if block.own {
                structure.push(Element::Cell {
                    block: structure.len(),
                    table: table.clone(),
                    row: at.row,
                    column: at.col,
                });
                Mark::Content(structure.len() - 1)
            } else {
                Mark::Decoration
            };
            let cell = Cell {
                at,
                value,
                text,
                rect,
                merged,
                ticks: block.cells.checkbox(at.row, at.col).is_some(),
            };
            text_of(
                &mut out,
                block,
                &cell,
                style.unwrap_or(&CellStyle::default()),
                mark,
            );
        });
        for &(at, ticked) in block.cells.checkboxes() {
            let cell = block.rect(at, at);
            if cell.width() > 0.0 && cell.height() > 0.0 {
                shows |= block.own;
                checkbox(&mut out, cell, ticked);
            }
        }
    }
    for block in &blocks {
        for chart in &sheet.charts {
            shows |= chart_in(&mut out, block, chart, structure) && block.own;
        }
    }
    if !shows {
        structure.truncate(before);
        return Ok(None);
    }
    if page.shows.grid {
        for block in &blocks {
            grid(&mut out, block);
        }
    }
    if page.shows.headings {
        for (runs, across) in [(cols, true), (rows, false)] {
            for run in runs {
                headings(&mut out, sheet, run, across, corner);
            }
        }
    }
    let end = |runs: &[Run], axis: &super::Axis, corner: u32| {
        let last = runs.last().expect("one at least");
        points(corner + last.at + axis.size(&last.lines))
    };
    Ok(Some(Body {
        ops: out,
        size: (
            end(cols, &sheet.tracks.cols, corner.0),
            end(rows, &sheet.tracks.rows, corner.1),
        ),
        scale: 1.0,
    }))
}

/// A cell with something to say.
struct Cell<'a> {
    at: Pos,
    value: &'a CellValue,
    text: &'a str,
    rect: Rect,
    merged: bool,
    ticks: bool,
}

fn text_of(out: &mut Vec<Op>, block: &Block, cell: &Cell, style: &CellStyle, mark: Mark) {
    let face = &block.sheet.face;
    let look = Look::of(style);
    let rect = cell.rect;
    let align = look::align(cell.value, Some(style));
    let number = numfmt::is_number(cell.value);
    let turn = style.rotation_degrees();
    let indent = style.indent_mm().map_or(0.0, grind_core::page::pt);
    let lead = if cell.ticks { CHECKBOX + PAD } else { 0.0 };
    let (left, right) = match align {
        Align::Left => (indent + lead, 0.0),
        Align::Center => (lead, 0.0),
        Align::Right => (lead, indent),
    };
    let wide = |text: &str| face.width(text, &look.text);
    let room = rect.width() - left - right;

    let mut text = cell.text.to_owned();
    let mut pad = PAD;
    if number && turn.is_none() {
        let fits = |text: &str| wide(text) <= room + 0.01;
        if !fits(&text) {
            let shorter = block.cells.narrower(cell.at.row, cell.at.col);
            text =
                (shorter.into_iter().find(|text| fits(text))).unwrap_or_else(|| "###".to_owned());
        }
        pad = look::number_pad(wide(&text), room, PAD, 0.0);
    }
    let wraps = look::wraps(Some(style)) && !number && turn.is_none();
    let fragment = Fragment {
        text: &text,
        style: &look.text,
    };
    // Width zero does not wrap.
    let width = if wraps {
        (room - 2.0 * pad).max(1.0) as f32
    } else {
        0.0
    };
    let laid = wrap(std::slice::from_ref(&fragment), width, face);
    let chars: Vec<char> = text.chars().collect();
    let lines: Vec<(String, f64)> = laid
        .lines()
        .iter()
        .map(|line| {
            let (end, _) = line.ends(&chars, true);
            let said: String = chars[line.start..end].iter().collect();
            let width = wide(&said);
            (said, width)
        })
        .collect();
    let widest = lines.iter().map(|(_, width)| *width).fold(0.0, f64::max);
    let tall = f64::from(laid.height());

    if let Some(degrees) = turn {
        turned(
            out,
            block,
            cell,
            (&lines, widest, tall),
            style,
            degrees,
            mark,
        );
        return;
    }
    let free = if cell.merged || number || wraps {
        rect
    } else {
        block.free(cell.at, rect, widest + left + right, align)
    };
    let free = free.cut(block.bounds());
    let top = match look::valign(Some(style)) {
        VAlign::Top => rect.y0 + PAD,
        VAlign::Middle => rect.y0 + (rect.height() - tall) / 2.0,
        VAlign::Bottom => rect.y1 - PAD - tall,
    };
    let start = |width: f64| match align {
        Align::Left => rect.x0 + left + pad,
        Align::Center => rect.x0 + left + (room - width) / 2.0,
        Align::Right => rect.x1 - right - pad - width,
    };
    let text_box = Rect {
        x0: start(widest),
        x1: start(widest) + widest,
        y0: top,
        y1: top + tall,
    };
    // A line a hair taller than its row is not cut: a default row is that tall.
    let slack = Rect {
        y0: free.y0 - PAD,
        y1: free.y1 + PAD,
        ..free
    };
    let cut = !text_box.within(slack);
    out.extend(cut.then(|| free.clip()));
    for ((said, width), line) in lines.iter().zip(laid.lines()) {
        let baseline = top + f64::from(line.top + laid.baseline_of(line));
        set(out, face, said, &look, (start(*width), baseline), mark);
    }
    out.extend(cut.then_some(Op::Restore));
}

/// Turned text: its box turned about its middle, and the box round that put in the cell as text is.
fn turned(
    out: &mut Vec<Op>,
    block: &Block,
    cell: &Cell,
    (lines, widest, tall): (&[(String, f64)], f64, f64),
    style: &CellStyle,
    degrees: f64,
    mark: Mark,
) {
    let face = &block.sheet.face;
    let look = Look::of(style);
    let rect = cell.rect;
    let (sin, cos) = degrees.to_radians().sin_cos();
    let across = widest * cos.abs() + tall * sin.abs();
    let down = widest * sin.abs() + tall * cos.abs();
    let x = match look::align(cell.value, Some(style)) {
        Align::Left => rect.x0 + PAD + across / 2.0,
        Align::Center => f64::midpoint(rect.x0, rect.x1),
        Align::Right => rect.x1 - PAD - across / 2.0,
    };
    let y = match look::valign(Some(style)) {
        VAlign::Top => rect.y0 + PAD + down / 2.0,
        VAlign::Middle => f64::midpoint(rect.y0, rect.y1),
        VAlign::Bottom => rect.y1 - PAD - down / 2.0,
    };
    out.push(rect.cut(block.bounds()).clip());
    out.push(Op::Turn {
        degrees: degrees as f32,
        about: (x as f32, y as f32),
    });
    let line = tall / lines.len().max(1) as f64;
    let mut baseline = y - tall / 2.0 + f64::from(face.ascent(&look.text));
    for (said, width) in lines {
        set(out, face, said, &look, (x - width / 2.0, baseline), mark);
        baseline += line;
    }
    out.extend([Op::Restore, Op::Restore]);
}

/// A box at the cell's leading edge, ticked with two strokes.
fn checkbox(out: &mut Vec<Op>, cell: Rect, ticked: bool) {
    let side = CHECKBOX.min(cell.height()).min(cell.width());
    let y = cell.y0 + (cell.height() - side) / 2.0;
    let at = |x: f64, down: f64| ((cell.x0 + PAD + x * side) as f32, (y + down * side) as f32);
    let mut line = |from, to, width: f64| {
        out.push(Op::Line {
            from,
            to,
            width: width as f32,
            color: Rgb::BLACK,
        });
    };
    let corners = [at(0.0, 0.0), at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)];
    for i in 0..4 {
        line(corners[i], corners[(i + 1) % 4], 0.6);
    }
    if ticked {
        line(at(0.2, 0.5), at(0.42, 0.75), 1.0);
        line(at(0.42, 0.75), at(0.8, 0.25), 1.0);
    }
}

/// What of a chart is in this block; whether any is.
fn chart_in(
    out: &mut Vec<Op>,
    block: &Block,
    chart: &Placed,
    structure: &mut Vec<Element>,
) -> bool {
    let tracks = &block.sheet.tracks;
    let (cols, rows) = (&block.cols.lines, &block.rows.lines);
    let bounds = block.bounds();
    let from = |axis: &super::Axis, lines: &Range<u32>, at: u32| {
        points(at) - points(axis.start(lines.start))
    };
    let x0 = bounds.x0 + from(&tracks.cols, cols, chart.at[0]);
    let y0 = bounds.y0 + from(&tracks.rows, rows, chart.at[1]);
    let whole = Rect {
        x0,
        y0,
        x1: x0 + points(chart.size[0]),
        y1: y0 + points(chart.size[1]),
    };
    let seen = whole.cut(bounds);
    if seen.width() <= 0.0 || seen.height() <= 0.0 {
        return false;
    }
    let sheet = block.sheet;
    let fonts = sheet.face.setter.fonts().clone();
    let Ok((svg, ..)) = crate::chart::svg(sheet.app, sheet.index, chart.index, fonts) else {
        return false;
    };
    structure.push(Element::Figure {
        block: structure.len(),
        alt: chart.title.clone(),
    });
    let cut = !whole.within(bounds);
    out.extend(cut.then(|| bounds.clip()));
    out.push(Op::Image {
        x: whole.x0 as f32,
        y: whole.y0 as f32,
        width: whole.width() as f32,
        height: whole.height() as f32,
        mime: "image/svg+xml".to_owned(),
        data: Arc::new(svg.into_bytes()),
        crop: [0.0; 4],
        mark: Mark::Content(structure.len() - 1),
        at: None,
    });
    out.extend(cut.then_some(Op::Restore));
    true
}

/// A hairline round every cell, none through a merge.
fn grid(out: &mut Vec<Op>, block: &Block) {
    let tracks = &block.sheet.tracks;
    let shown = |axis: &super::Axis, lines: &Range<u32>| -> Vec<u32> {
        (lines.clone())
            .filter(|line| axis.size(&(*line..line + 1)) > 0)
            .collect()
    };
    let rows = shown(&tracks.rows, &block.rows.lines);
    let cols = shown(&tracks.cols, &block.cols.lines);
    let mut line = |from: (f64, f64), to: (f64, f64)| {
        out.push(Op::Line {
            from: (from.0 as f32, from.1 as f32),
            to: (to.0 as f32, to.1 as f32),
            width: HAIRLINE as f32,
            color: Rgb::BLACK,
        });
    };
    let bounds = block.bounds();
    let merges = block.cells.merges();
    // The line above each row, and the one left of each column, in the stretches no merge spans.
    for &row in &rows {
        let y = block.rect(Pos::new(row, 0), Pos::new(row, 0)).y0;
        let spanned = |col: u32| {
            (merges.iter()).any(|m| m.contains(row, col) && m.anchor.row < row && y > bounds.y0)
        };
        for run in cols.chunk_by(|a, b| spanned(*a) == spanned(*b)) {
            if !spanned(run[0]) {
                let at = |col| block.rect(Pos::new(row, col), Pos::new(row, col));
                line((at(run[0]).x0, y), (at(run[run.len() - 1]).x1, y));
            }
        }
    }
    for &col in &cols {
        let x = block.rect(Pos::new(0, col), Pos::new(0, col)).x0;
        let spanned = |row: u32| {
            (merges.iter()).any(|m| m.contains(row, col) && m.anchor.col < col && x > bounds.x0)
        };
        for run in rows.chunk_by(|a, b| spanned(*a) == spanned(*b)) {
            if !spanned(run[0]) {
                let at = |row| block.rect(Pos::new(row, col), Pos::new(row, col));
                line((x, at(run[0]).y0), (x, at(run[run.len() - 1]).y1));
            }
        }
    }
    line((bounds.x0, bounds.y1), (bounds.x1, bounds.y1));
    line((bounds.x1, bounds.y0), (bounds.x1, bounds.y1));
}

/// The letters over a run of columns, or the numbers beside a run of rows.
fn headings(out: &mut Vec<Op>, sheet: &Sheet, run: &Run, across: bool, corner: (u32, u32)) {
    let axis = if across {
        &sheet.tracks.cols
    } else {
        &sheet.tracks.rows
    };
    let look = Look::of(&CellStyle::default());
    let tall = f64::from(sheet.face.line_height(&look.text));
    let ascent = f64::from(sheet.face.ascent(&look.text));
    let first = axis.start(run.lines.start);
    for line in run.lines.clone() {
        let size = axis.size(&(line..line + 1));
        if size == 0 {
            continue;
        }
        let from = run.at + axis.start(line) - first;
        let middle = points(from) + points(size) / 2.0;
        let (text, x, y) = if across {
            let name = grind_sheet::formula::lex::column_name(line);
            (name, points(corner.0) + middle, points(corner.1) / 2.0)
        } else {
            let name = (line + 1).to_string();
            (name, points(corner.0) / 2.0, points(corner.1) + middle)
        };
        let width = sheet.face.width(&text, &look.text);
        let at = (x - width / 2.0, y - tall / 2.0 + ascent);
        set(out, &sheet.face, &text, &look, at, Mark::Decoration);
    }
}
