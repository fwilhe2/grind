// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Breaking a document into pages — pure arithmetic over the flow (`doc/pdf-export.md`). Pages are
//! derived for an export or a preview and thrown away; the editor stays one continuous column.
//!
//! Built on [`flow::lay_out`], so the spacing rules exist once: the flow is walked top to bottom
//! and each page takes what fits, splitting a paragraph between lines and never a table row. The
//! unit is the caller's (the PDF uses points). Three rules:
//!
//! * *orphans*: a split paragraph leaves at least this many lines at the foot of the page, or
//!   moves whole;
//! * *widows*: and carries at least this many to the next;
//! * a heading is kept with what follows it.
//!
//! Space above a block at the top of a page is dropped, but for what its face keeps
//! ([`Faces::kept`]).
//!
//! A table row that does not fit splits between lines, each part drawn as a closed row
//! (`doc/odt-format.md` §5c fact 25) — unless it keeps together or is a heading row, which move
//! whole and overflow a page they are taller than.

use std::collections::HashMap;
use std::ops::Range;

use crate::flow::{self, CellBox, Spacing};
use crate::{App, BlockView, Faces, Metrics};

/// How hard the cut tries to keep a paragraph together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// Fewest lines a split paragraph leaves at the foot of a page.
    pub orphans: usize,
    /// Fewest lines it carries to the head of the next.
    pub widows: usize,
}

impl Default for Rules {
    /// Two and two, the usual minimum and Writer's default. A real document passes its own
    /// (`grind_print` does, and none where it states none, `doc/odt-format.md` §5c).
    fn default() -> Self {
        Rules {
            orphans: 2,
            widows: 2,
        }
    }
}

/// What a document's paragraph style says about page breaks around a block (`fo:break-before`,
/// `fo:break-after`, `fo:keep-with-next`; rng:2073, rng:2110), asked through [`Faces::breaks`]; a
/// screen answers nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Breaks {
    /// `fo:break-before="page"`: the block starts a page.
    pub page_before: bool,
    /// `fo:break-after="page"`: the block ends one.
    pub page_after: bool,
    /// `fo:keep-with-next`, overriding the rule that keeps only a heading with what follows.
    pub keep_with_next: Option<bool>,
}

/// Some of one block's lines, placed on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// The block, by index.
    pub index: usize,
    /// Which of its laid-out lines are on this page — all of them, unless it was split.
    pub lines: Range<usize>,
    /// Distance from the top of the page's text area to the top of the first of those lines.
    pub top: f64,
    /// Distance from the text area's left edge — a list's indent, or a table cell's own.
    pub left: f64,
    /// The measure its lines were broken at.
    pub width: f64,
    /// Whether this is a table's heading row repeated at the top of a continuing page: drawn
    /// again, not part of the reading order.
    pub repeat: bool,
}

/// One page: what is on it, in the text area's coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub pieces: Vec<Piece>,
    /// The table cells on this page, for the rules drawn round them.
    pub cells: Vec<CellBox>,
    /// Which [`Slot`] the page is set on — `0` for a document with one kind of page.
    pub slot: usize,
    /// Set when this page starts a run of page numbers again: the number it is counted as.
    pub restart: Option<u32>,
    /// The number the page is printed as, from 1; it decides whether it is a left page.
    pub number: u32,
}

/// A kind of page for cutting purposes: its text area's height, the kind of page after it — a
/// master page after its header and footer take their share (`grind-print`) — and which of
/// [`paginate_slots`]'s measures its text is set at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub height: f64,
    pub next: usize,
    pub measure: usize,
    /// Which master page it is: a block naming the master its page is already on opens a page
    /// that is not a first one (`doc/odt-format.md` §5c fact 37) — the slot `plain`.
    pub master: usize,
    pub plain: usize,
    /// The same kind of page on a left page — an even number (fact 35) — itself where they
    /// do not differ.
    pub left: usize,
    /// The only hand it may be on, if one: a page of the other hand skips a number (fact 36).
    pub hand: Option<Hand>,
}

/// A page's hand: `Right` pages are odd-numbered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    Left,
    Right,
}

impl Slot {
    /// A kind of page with no hand and no variants: itself as its first, plain and left page.
    #[must_use]
    pub fn single(at: usize, height: f64, next: usize, measure: usize) -> Self {
        Slot {
            height,
            next,
            measure,
            master: at,
            plain: at,
            left: at,
            hand: None,
        }
    }
}

/// Where a block starts a page of its own kind: its [`Slot`], and the number it restarts counting
/// at, if any.
pub type Starts = std::collections::HashMap<usize, (usize, Option<u32>)>;

/// Break the document into pages with a text area `column` wide and `height` tall. `faces` and
/// `picture` are [`flow::lay_out`]'s, since the cut needs each block's lines measured the same
/// way.
pub fn paginate(
    app: &App,
    faces: &dyn Faces,
    column: f64,
    height: f64,
    spacing: &Spacing,
    rules: Rules,
    picture: &dyn Fn(&BlockView, f64) -> Option<f64>,
) -> Vec<Page> {
    paginate_first(
        app,
        faces,
        column,
        (height, height),
        spacing,
        rules,
        picture,
    )
}

/// [`paginate`] with the first page's text area `heights.0` tall and the rest `heights.1` — a
/// first page on its own master.
pub(crate) fn paginate_first(
    app: &App,
    faces: &dyn Faces,
    column: f64,
    (first, height): (f64, f64),
    spacing: &Spacing,
    rules: Rules,
    picture: &dyn Fn(&BlockView, f64) -> Option<f64>,
) -> Vec<Page> {
    let slots = [Slot::single(0, first, 1, 0), Slot::single(1, height, 1, 0)];
    let viewport = app.get_viewport(0..app.block_count());
    paginate_slots(
        (app, &viewport),
        &[(faces, column)],
        &slots,
        (0, &Starts::new()),
        None,
        spacing,
        rules,
        picture,
    )
    .pages
}

/// [`paginate_slots`]'s pages, and each block's layout as the cut measured it — `None` for a
/// picture — for a caller that would compare a block laid out again with how it was cut.
pub struct Paginated {
    pub pages: Vec<Page>,
    pub layouts: Vec<Option<grind_core::layout::Layout>>,
}

/// [`paginate`] over several kinds of page: the first on `slots[start]`, each next on the previous
/// one's `next`, and a block in `starts` beginning a new page on its own slot — how a series of
/// letters on one letterhead paginates.
///
/// `measures` are the widths text is set at, each with the faces that measure at it: a run of
/// pages opened by a block in `starts` is laid out at its slot's measure — a landscape section's
/// text as wide as its page.
///
/// With `after`, the cut goes on from pages cut before: `viewport` begins with the first block
/// of a page, and `after` is the page before that one and how far down its text area that
/// block's first line was. The pages answered are the ones from there.
#[expect(clippy::too_many_arguments, reason = "each is one input of the cut")]
pub fn paginate_slots(
    (app, viewport): (&App, &crate::Viewport),
    measures: &[(&dyn Faces, f64)],
    slots: &[Slot],
    (start, starts): (usize, &Starts),
    after: Option<(&Page, f64)>,
    spacing: &Spacing,
    rules: Rules,
    picture: &dyn Fn(&BlockView, f64) -> Option<f64>,
) -> Paginated {
    // The flow from a top of zero; the page's own top margin is the page's business.
    let spacing = Spacing {
        top: 0.0,
        ..*spacing
    };
    // One flow, each block set at the measure of its run of pages. A run opens on a page of its
    // own, so no page mixes two.
    let mixed = Mixed::new(
        measures,
        viewport,
        |slot| slots.get(slot).map_or(0, |s| s.measure),
        (start, starts),
    );
    let column = measures.first().map_or(0.0, |&(_, column)| column);
    let (laid, layouts) = flow::lay_out_over(app, viewport, &mixed, column, &spacing, picture);
    let mut units = units(&layouts, &mixed, &laid, viewport, &spacing);
    settle_rows(&mut units, slots);
    let mut cut = Cut {
        pages: vec![Page {
            slot: start,
            ..Page::default()
        }],
        origin: 0.0,
        slots,
        reserved: 0.0,
        rule: mixed.footnote_rule(),
    };
    cut.set_slot(start, None);
    if let Some((before, top)) = after {
        cut.pages = vec![before.clone()];
        cut.turn(units.first().map_or(0.0, Unit::top) - top);
    }
    // A page break after the block before: the next unit starts a page wherever it is.
    let mut break_pending = false;
    let mut heading: Vec<&Row> = Vec::new();
    let mut open: Vec<Open<'_>> = Vec::new();
    let mut last_table: Option<&str> = None;
    for (at, unit) in units.iter().enumerate() {
        if std::mem::take(&mut break_pending) && !cut.fresh() {
            cut.turn(unit.broken_top());
        }
        match unit {
            Unit::Block {
                slot,
                lines,
                keep,
                breaks,
                notes,
                kept,
            } => {
                // A block opening a page on its own master: a new page unless this one is empty,
                // set on that master.
                if let Some(&(slot_of, restart)) = starts.get(&slot.index) {
                    if !cut.fresh() {
                        cut.turn(unit.broken_top());
                    }
                    cut.set_slot(slot_of, restart);
                }
                if breaks.page_before && !cut.fresh() {
                    cut.turn(unit.broken_top());
                }
                break_pending = breaks.page_after;
                // Kept with a next block that opens a page anyway, it stays: moving it would only
                // leave it alone on a page of its own (`doc/odt-format.md` §5c fact 75).
                if *keep
                    && !cut.fresh()
                    && !breaks.page_after
                    && let (Some(last), Some(next)) = (lines.last(), units.get(at + 1))
                    && !next.opens_page(starts)
                    && !fits(
                        next.lead(rules.orphans).max(last.bottom()),
                        cut.origin + cut.page_height(),
                    )
                {
                    cut.turn(lines[0].top - kept.flowed);
                }
                cut.block(slot, lines, rules, notes, *kept);
            }
            Unit::Row(row) => {
                if last_table != Some(row.table.as_str()) {
                    heading.clear();
                    open.clear();
                    last_table = Some(row.table.as_str());
                }
                if row.header {
                    // The heading rows go together, and with the start of the row under them.
                    if heading.is_empty() {
                        let under = units[at..]
                            .iter()
                            .map_while(|unit| match unit {
                                Unit::Row(under) if under.table == row.table => Some(under),
                                _ => None,
                            })
                            .find(|under| !under.header)
                            .map_or(row.bottom, Row::lead);
                        if !fits(under, cut.limit()) && !cut.fresh() {
                            cut.turn(row.top);
                        }
                    }
                    heading.push(row);
                }
                cut.row(row, &heading, &mut open);
            }
        }
    }
    let mut pages = cut.pages;
    if after.is_some() {
        pages.remove(0);
    }
    // A cell over several rows is placed once its part on the page is known, after the rows
    // beside it.
    for page in &mut pages {
        page.pieces.sort_by_key(|piece| piece.index);
        page.cells.sort_by_key(|cell| cell.first);
    }
    Paginated { pages, layouts }
}

/// Several measures' faces as one: each block answered by the measure its run of pages is set
/// at, and each table by its first block's.
struct Mixed<'a> {
    measures: &'a [(&'a dyn Faces, f64)],
    /// Each block's measure, by index.
    of: Vec<usize>,
    tables: HashMap<&'a str, usize>,
}

impl<'a> Mixed<'a> {
    fn new(
        measures: &'a [(&'a dyn Faces, f64)],
        viewport: &'a crate::Viewport,
        measure_of: impl Fn(usize) -> usize,
        (start, starts): (usize, &Starts),
    ) -> Self {
        let last = measures.len().saturating_sub(1);
        let mut measure = measure_of(start).min(last);
        let mut of = Vec::new();
        let mut tables = HashMap::new();
        for view in viewport.iter() {
            if view.cell.is_none()
                && let Some(&(slot, _)) = starts.get(&view.index)
            {
                measure = measure_of(slot).min(last);
            }
            if let Some(cell) = &view.cell {
                tables.entry(cell.table.as_str()).or_insert(measure);
            }
            of.resize(view.index + 1, measure);
            of[view.index] = measure;
        }
        Mixed {
            measures,
            of,
            tables,
        }
    }

    fn at(&self, index: usize) -> &(&'a dyn Faces, f64) {
        &self.measures[self.of.get(index).copied().unwrap_or(0)]
    }

    fn table(&self, table: &str) -> &'a dyn Faces {
        self.measures[self.tables.get(table).copied().unwrap_or(0)].0
    }
}

impl Faces for Mixed<'_> {
    fn of(
        &self,
        index: usize,
        kind: &crate::BlockKind,
        style: Option<&str>,
    ) -> (f32, &dyn Metrics) {
        self.at(index).0.of(index, kind, style)
    }
    fn spacing(&self, index: usize) -> Option<flow::Space> {
        self.at(index).0.spacing(index)
    }
    fn breaks(&self, index: usize) -> Option<Breaks> {
        self.at(index).0.breaks(index)
    }
    fn setting(&self, index: usize) -> crate::layout::Setting {
        self.at(index).0.setting(index)
    }
    fn columns(&self, table: &str) -> Option<Vec<f64>> {
        self.table(table).columns(table)
    }
    fn table_span(&self, table: &str, column: f64) -> Option<(f64, f64)> {
        self.table(table).table_span(table, column)
    }
    fn cell_pad(&self, cell: &crate::Cell) -> Option<[f64; 4]> {
        self.table(&cell.table).cell_pad(cell)
    }
    fn cell_drop(&self, table: &str, row: u32, column: u32) -> f64 {
        self.table(table).cell_drop(table, row, column)
    }
    fn kept(&self, index: usize) -> Kept {
        self.at(index).0.kept(index)
    }
    fn footnotes(&self, index: usize) -> Vec<(usize, f64)> {
        self.at(index).0.footnotes(index)
    }
    fn footnote_rule(&self) -> f64 {
        self.measures
            .first()
            .map_or(0.0, |(faces, _)| faces.footnote_rule())
    }
    fn header_row(&self, table: &str, row: u32) -> bool {
        self.table(table).header_row(table, row)
    }
    fn row_height(&self, table: &str, row: u32) -> Option<f64> {
        self.table(table).row_height(table, row)
    }
    fn row_kept(&self, table: &str, row: u32) -> bool {
        self.table(table).row_kept(table, row)
    }
    fn measure(&self, index: usize) -> Option<f64> {
        Some(self.at(index).1)
    }
}

/// Slack for comparing positions that are sums of floats.
const EPS: f64 = 1e-9;

/// Whether what ends at `bottom` is within `limit`.
fn fits(bottom: f64, limit: f64) -> bool {
    bottom <= limit + EPS
}

/// The room a block keeps where a page cuts it off (`doc/odt-format.md` §5c facts 34 and 98).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kept {
    /// Above it at the top of a page the text flowed onto: its box's border and padding.
    pub flowed: f64,
    /// Above it at the top of a page after a break: its whole space above.
    pub broken: f64,
    /// Below its last line on a page: its box's border and padding.
    pub foot: f64,
}

/// One line of a block, in the flow's coordinates.
#[derive(Clone, Copy, Debug)]
struct Line {
    top: f64,
    height: f64,
    /// The characters on it, first and one past the last, for the footnotes it cites.
    chars: (usize, usize),
}

impl Line {
    fn bottom(&self) -> f64 {
        self.top + self.height
    }
}

/// One block of a table cell and its lines.
struct CellText {
    slot: flow::Slot,
    lines: Vec<Line>,
    column: u32,
    /// What stays above its first line and below its last on a page: the cell's padding, and the
    /// block's own box where it has one.
    above: f64,
    below: f64,
}

/// How many lines of each of `texts` are on the pages up to the one ending at `limit`, of which
/// `from` were on the pages before.
fn fitting(texts: &[CellText], from: &[usize], limit: f64) -> Vec<usize> {
    let fitting = texts.iter().zip(from).map(|(text, &start)| {
        let more = (text.lines[start..].iter())
            .take_while(|line| fits(line.bottom() + text.below, limit))
            .count();
        start + more
    });
    fitting.collect()
}

/// Where the lines of `texts` between `from` and `to` end, with the room kept below them.
fn foot(texts: &[CellText], from: &[usize], to: &[usize]) -> Option<f64> {
    (texts.iter().zip(from.iter().zip(to)))
        .filter(|(_, (from, to))| from < to)
        .filter_map(|(text, (_, &to))| Some(text.lines[..to].last()?.bottom() + text.below))
        .reduce(f64::max)
}

/// Where the lines of `texts` after `from` start, with the room kept above them.
fn rest(texts: &[CellText], from: &[usize]) -> Option<f64> {
    (texts.iter().zip(from))
        .filter_map(|(text, &from)| Some(text.lines.get(from)?.top - text.above))
        .reduce(f64::min)
}

/// A table's row.
struct Row {
    /// The table it is a row of, and which.
    table: String,
    at: u32,
    top: f64,
    bottom: f64,
    /// Where its own cells end, before a cell over several rows ending in it makes it taller.
    own: f64,
    /// Whether it is one of the heading rows repeated on every page the table goes on over
    /// ([`settle_rows`]).
    header: bool,
    /// Whether it moves whole rather than splitting between lines.
    kept: bool,
    /// The blocks and boxes of the cells in this row alone.
    texts: Vec<CellText>,
    cells: Vec<CellBox>,
    /// The cells over this row and more below it.
    spans: Vec<Span>,
}

impl Row {
    /// Where its first line in each cell ends, or the whole of a row that does not split.
    fn lead(&self) -> f64 {
        if self.header || self.kept {
            return self.bottom;
        }
        let spans = self.spans.iter().filter_map(|span| span.texts.first());
        (self.texts.iter().enumerate())
            .filter(|&(at, text)| at == 0 || self.texts[at - 1].column != text.column)
            .map(|(_, text)| text)
            .chain(spans)
            .filter_map(|text| Some(text.lines.first()?.bottom() + text.below))
            .reduce(f64::max)
            .map_or(self.bottom, |lead| lead.min(self.bottom))
    }

    /// Whether the block is in a cell of this row that ends above the row `under`.
    fn holds(&self, index: usize, under: u32) -> bool {
        let spans = self.spans.iter().filter(|span| span.end <= under);
        (self.texts.iter())
            .chain(spans.flat_map(|span| &span.texts))
            .any(|text| text.slot.index == index)
    }
}

/// A cell over more than one row.
struct Span {
    texts: Vec<CellText>,
    cell: CellBox,
    /// The row after its last.
    end: u32,
    /// The space its last block leaves below itself.
    after: f64,
}

/// A cell over several rows that a page has begun and not ended: a page break closes its box
/// there and goes on with it beside the next rows (`doc/odt-format.md` §5c fact 103).
struct Open<'a> {
    span: &'a Span,
    /// How many lines of each block are on the pages before.
    from: Vec<usize>,
    /// Where its part on the page starts, from the page's top.
    top: f64,
    /// The flow's y its lines are placed from, at the page's top.
    base: f64,
}

impl<'a> Open<'a> {
    fn new(span: &'a Span, origin: f64) -> Self {
        Open {
            span,
            from: vec![0; span.texts.len()],
            top: span.cell.top - origin,
            base: origin,
        }
    }

    /// Go on with it on a new page, `top` down it.
    fn go_on(&mut self, top: f64) {
        self.top = top;
        if let Some(rest) = rest(&self.span.texts, &self.from) {
            self.base = rest - top;
        }
    }

    fn done(&self) -> bool {
        rest(&self.span.texts, &self.from).is_none()
    }

    /// Where on the page it would end with all that is left of it there.
    fn bottom(&self) -> f64 {
        let whole: Vec<usize> = (self.span.texts.iter())
            .map(|text| text.lines.len())
            .collect();
        foot(&self.span.texts, &self.from, &whole)
            .map_or(self.top, |foot| foot + self.span.after - self.base)
    }
}

/// What the cut walks: a block, which may split between lines, or a table row, which may not.
enum Unit {
    Block {
        slot: flow::Slot,
        /// Never empty: what has no lines of its own is one, as tall as its slot.
        lines: Vec<Line>,
        /// Its footnotes: the character each is cited at, and the room it takes at the foot of
        /// the page that line is on.
        notes: Vec<(usize, f64)>,
        /// Whether a page may not end on it: a heading, unless its style says otherwise.
        keep: bool,
        breaks: Breaks,
        kept: Kept,
    },
    Row(Row),
}

impl Unit {
    /// Where the unit starts in the flow: the top of its first line, or of its row.
    fn top(&self) -> f64 {
        match self {
            Unit::Block { lines, .. } => lines[0].top,
            Unit::Row(row) => row.top,
        }
    }

    /// Whether it begins a page whatever fits: a break before it, or a page style of its own.
    fn opens_page(&self, starts: &Starts) -> bool {
        match self {
            Unit::Block { slot, breaks, .. } => {
                breaks.page_before || starts.contains_key(&slot.index)
            }
            Unit::Row(row) => {
                (row.texts.first()).is_some_and(|text| starts.contains_key(&text.slot.index))
            }
        }
    }

    /// Where a page it starts after a page break begins in the flow: above it by what of its
    /// space above stays.
    fn broken_top(&self) -> f64 {
        match self {
            Unit::Block { kept, .. } => self.top() - kept.broken,
            Unit::Row(row) => row.top,
        }
    }

    /// Where the part of this unit a heading above it must stay with ends: its first `orphans`
    /// lines, a row's first line in each cell, or the whole of a row that does not split.
    fn lead(&self, orphans: usize) -> f64 {
        match self {
            Unit::Block { lines, kept, .. } => {
                lines[orphans.clamp(1, lines.len()) - 1].bottom() + kept.foot
            }
            Unit::Row(row) => row.lead(),
        }
    }
}

/// The flow as units, in order: every stacked block with its lines, and every table row whole.
fn units(
    layouts: &[Option<grind_core::layout::Layout>],
    faces: &dyn Faces,
    laid: &flow::Flow,
    viewport: &crate::Viewport,
    spacing: &Spacing,
) -> Vec<Unit> {
    // A block's lines in flow coordinates; a picture is one line as tall as its slot.
    let lines_of = |slot: &flow::Slot| -> Vec<Line> {
        let Some(layout) = &layouts[slot.index] else {
            return vec![Line {
                top: slot.top,
                height: slot.height,
                chars: (0, usize::MAX),
            }];
        };
        layout
            .lines()
            .iter()
            .map(|line| Line {
                top: slot.top + f64::from(line.top),
                height: f64::from(line.height),
                chars: (line.start, line.end),
            })
            .collect()
    };

    let mut out: Vec<Unit> = Vec::new();
    // The table of the last unit, and which row of it is where in `out`.
    let mut table: Option<(&str, (u32, usize))> = None;
    let boxes: HashMap<usize, &CellBox> = (laid.cells().iter())
        .map(|cell| (cell.first, cell))
        .collect();
    for slot in laid.slots() {
        let Some(view) = viewport.get(slot.index) else {
            continue;
        };
        let lines = lines_of(slot);
        match &view.cell {
            None => {
                table = None;
                let breaks = faces.breaks(slot.index).unwrap_or_default();
                let heading = matches!(view.kind, crate::BlockKind::Heading { .. });
                out.push(Unit::Block {
                    kept: faces.kept(slot.index),
                    notes: faces.footnotes(slot.index),
                    slot: *slot,
                    keep: breaks.keep_with_next.unwrap_or(heading),
                    breaks,
                    lines,
                });
            }
            Some(cell) => {
                let (first, start) = match table {
                    Some((name, first)) if name == cell.table => first,
                    _ => {
                        // From the first row there is text of: a cut going on from a page before
                        // may start inside a table.
                        let first = (cell.row, out.len());
                        table = Some((&cell.table, first));
                        let rows = laid.rows().iter().filter(|row| row.table == slot.index);
                        let rows = (0..).zip(rows).skip(cell.row as usize);
                        out.extend(rows.map(|(at, row)| {
                            Unit::Row(Row {
                                table: cell.table.clone(),
                                at,
                                top: row.top,
                                bottom: row.top + row.height,
                                own: row.top + row.own,
                                header: faces.header_row(&cell.table, at),
                                kept: faces.row_kept(&cell.table, at),
                                texts: Vec::new(),
                                cells: Vec::new(),
                                spans: Vec::new(),
                            })
                        }));
                        first
                    }
                };
                let at = cell.row.checked_sub(first).map(|row| start + row as usize);
                let Some(Unit::Row(row)) = at.and_then(|at| out.get_mut(at)) else {
                    continue;
                };
                let [above, _, below, _] = flow::padding(faces, cell, spacing);
                let kept = faces.kept(slot.index);
                let text = CellText {
                    slot: *slot,
                    lines,
                    column: cell.column,
                    above: above + kept.flowed,
                    below: below + kept.foot,
                };
                let starts = boxes.get(&slot.index).copied().copied();
                let end = cell.row.saturating_add(cell.rows_spanned);
                if end <= cell.row + 1 {
                    let bottom = text.lines.iter().map(Line::bottom);
                    row.bottom = bottom.fold(row.bottom, f64::max);
                    row.texts.push(text);
                    row.cells.extend(starts);
                    continue;
                }
                let after = faces.spacing(slot.index).map_or(0.0, |space| space.below);
                if let Some(cell) = starts {
                    row.spans.push(Span {
                        texts: Vec::new(),
                        cell,
                        end,
                        after,
                    });
                }
                if let Some(span) = row.spans.last_mut() {
                    span.texts.push(text);
                    span.after = after;
                }
            }
        }
    }
    out
}

/// Which rows are repeated headings and which keep together, as Writer has it
/// (`doc/odt-format.md` §5c fact 99): a table's leading heading rows, or only the first where
/// every row is one, and neither where no page is tall enough for them.
fn settle_rows(units: &mut [Unit], slots: &[Slot]) {
    let page = slots.iter().map(|slot| slot.height).fold(0.0, f64::max);
    let mut at = 0;
    while at < units.len() {
        let Unit::Row(first) = &units[at] else {
            at += 1;
            continue;
        };
        let rows: Vec<&Row> = (units[at..].iter())
            .map_while(|unit| match unit {
                Unit::Row(row) if row.table == first.table => Some(row),
                _ => None,
            })
            .collect();
        let count = rows.len();
        let mut headings = rows.iter().take_while(|row| row.header).count();
        if headings == count {
            headings = 1;
        }
        if headings > 0 && !fits(rows[headings - 1].bottom - first.top, page) {
            headings = 0;
        }
        for (at, unit) in units[at..at + count].iter_mut().enumerate() {
            if let Unit::Row(row) = unit {
                row.header = at < headings;
                row.kept &= fits(row.own - row.top, page);
            }
        }
        at += count;
    }
}

/// The cut in progress: the pages so far, and where in the flow the current one begins.
struct Cut<'a> {
    pages: Vec<Page>,
    /// The flow's y at the top of the current page.
    origin: f64,
    /// The kinds of page there are: each page's text area, and what follows it.
    slots: &'a [Slot],
    /// What the footnotes cited on the current page take from the foot of it.
    reserved: f64,
    /// What the rule over them takes, on a page with any.
    rule: f64,
}

impl Cut<'_> {
    fn page(&mut self) -> &mut Page {
        self.pages.last_mut().expect("there is always a page")
    }

    /// Whether nothing is on the current page yet — when something too big goes on anyway, since
    /// the next page would be no different.
    fn fresh(&self) -> bool {
        self.pages.last().is_none_or(|page| page.pieces.is_empty())
    }

    /// Start a new page whose top is the flow's `at`.
    fn turn(&mut self, at: f64) {
        let next = self.slots[self.pages.last().map_or(0, |page| page.slot)].next;
        self.pages.push(Page::default());
        self.set_slot(next, None);
        self.origin = at;
        self.reserved = 0.0;
    }

    /// Set the current page, which has nothing on it, on another kind of page, numbered on from
    /// the page before it or from `restart`: a first page only after another master's, a left
    /// page's variant on an even number, and a number skipped for a page of the wrong hand.
    fn set_slot(&mut self, slot: usize, restart: Option<u32>) {
        let before = self.pages.len().checked_sub(2).map(|at| &self.pages[at]);
        let slot = match before {
            Some(before) if self.slots[before.slot].master == self.slots[slot].master => {
                self.slots[slot].plain
            }
            _ => slot,
        };
        let mut number = restart.unwrap_or_else(|| before.map_or(1, |page| page.number + 1));
        let hand = |number: u32| {
            if number.is_multiple_of(2) {
                Hand::Left
            } else {
                Hand::Right
            }
        };
        if self.slots[slot]
            .hand
            .is_some_and(|only| only != hand(number))
        {
            number += 1;
        }
        let slot = match hand(number) {
            Hand::Left => self.slots[slot].left,
            Hand::Right => slot,
        };
        let page = self.page();
        page.slot = slot;
        page.restart = restart;
        page.number = number;
    }

    /// How tall the current page's text area is.
    fn page_height(&self) -> f64 {
        self.slots[self.pages.last().map_or(0, |page| page.slot)].height
    }

    /// Where in the flow the current page's body ends, its footnotes' room taken out.
    fn limit(&self) -> f64 {
        self.origin + self.page_height() - self.reserved
    }

    /// Put the lines of `texts` between `from` and `to` on the page, its top the flow's `origin`.
    fn place(
        &mut self,
        texts: &[CellText],
        from: &[usize],
        to: Option<&[usize]>,
        origin: f64,
        repeat: bool,
    ) {
        let page = self.page();
        for (at, CellText { slot, lines, .. }) in texts.iter().enumerate() {
            let start = from[at];
            let end = to.map_or(lines.len(), |to| to[at]);
            if start == end {
                continue;
            }
            page.pieces.push(Piece {
                index: slot.index,
                lines: start..end,
                top: lines[start].top - origin,
                left: slot.indent,
                width: slot.width,
                repeat,
            });
        }
    }

    /// Draw a row's cells from `top` in the flow to `foot`, or each to its own bottom.
    fn boxes(&mut self, cells: &[CellBox], top: f64, foot: Option<f64>, origin: f64) {
        self.page().cells.extend(cells.iter().map(|cell| {
            let from = cell.top.max(top);
            let to = foot.unwrap_or_else(|| cell.bottom());
            CellBox {
                top: from - origin,
                height: (to - from).max(0.0),
                ..*cell
            }
        }));
    }

    /// Put `open`'s lines up to `to` on the page and close its box there, `foot` down the page.
    fn close(&mut self, open: &mut Open<'_>, to: Vec<usize>, foot: f64) {
        self.place(&open.span.texts, &open.from, Some(&to), open.base, false);
        self.page().cells.push(CellBox {
            top: open.top,
            height: (foot - open.top).max(0.0),
            ..open.span.cell
        });
        open.from = to;
    }

    /// Whether the page has nothing on it but its table's headings: what does not fit here fits
    /// on no page.
    fn bare(&self, row: &Row, heading: &[&Row]) -> bool {
        let under = heading.last().map_or(0, |last| last.at + 1);
        let headed = |index: usize| {
            (heading.iter()).any(|head| head.at != row.at && head.holds(index, under))
        };
        self.pages.last().is_none_or(|page| {
            (page.pieces.iter()).all(|piece| piece.repeat || headed(piece.index))
        })
    }

    /// A new page for `row` from the flow's `at` on, its table's heading rows repeated above it
    /// and the cells over several rows going on beside it.
    fn turn_row(&mut self, at: f64, row: &Row, heading: &[&Row], open: &mut [Open<'_>]) {
        self.turn(at);
        if let (false, Some(first), Some(last)) = (row.header, heading.first(), heading.last()) {
            let origin = first.top;
            for head in heading {
                self.place(&head.texts, &vec![0; head.texts.len()], None, origin, true);
                self.boxes(&head.cells, origin, None, origin);
                for span in &head.spans {
                    let from = vec![0; span.texts.len()];
                    let to = fitting(&span.texts, &from, last.bottom);
                    self.place(&span.texts, &from, Some(&to), origin, true);
                    let foot = span.cell.bottom().min(last.bottom);
                    self.boxes(&[span.cell], origin, Some(foot), origin);
                }
            }
            self.origin = at - (last.bottom - origin);
        }
        for open in open {
            open.go_on(at - self.origin);
        }
    }

    /// Where `row`, going on from `part` in the flow, ends: as tall as its own cells and what is
    /// left of the cells over several rows ending in it.
    fn row_bottom(&self, row: &Row, part: f64, open: &[Open<'_>]) -> f64 {
        let ending = || open.iter().filter(|open| open.span.end == row.at + 1);
        if ending().all(|open| open.base == self.origin) {
            return row.bottom;
        }
        let lines = row
            .texts
            .iter()
            .filter_map(|text| Some(text.lines.last()?.bottom() + text.below));
        let spans = ending().map(|open| open.bottom() + self.origin);
        lines.chain(spans).fold(row.own.max(part), f64::max)
    }

    /// Cut a table's row into pages, with the cells over several rows it is beside: `open` holds
    /// those of the rows above, and then of this one too.
    fn row<'a>(&mut self, row: &'a Row, heading: &[&Row], open: &mut Vec<Open<'a>>) {
        let before = open.len();
        let ends = |open: &Open<'_>| open.span.end == row.at + 1;
        // Each block's first line not yet placed, and where the row's part on the current page
        // starts in the flow.
        let mut from = vec![0; row.texts.len()];
        let mut part = row.top;
        let mut begun = false;
        loop {
            if !begun {
                open.extend(row.spans.iter().map(|span| Open::new(span, self.origin)));
            }
            let bottom = self.row_bottom(row, part, open);
            let limit = self.limit();
            if fits(bottom, limit) {
                let foot = (bottom != row.bottom).then_some(bottom);
                self.place(&row.texts, &from, None, self.origin, false);
                self.boxes(&row.cells, part, foot, self.origin);
                for open in open.extract_if(.., |open| ends(open)) {
                    let mut open = open;
                    let lines = open.span.texts.iter().map(|text| text.lines.len());
                    self.close(&mut open, lines.collect(), bottom - self.origin);
                }
                // The rows under it, moved with its bottom.
                self.origin += row.bottom - bottom;
                return;
            }
            let bare = self.bare(row, heading);
            let mut to = fitting(&row.texts, &from, limit);
            let page = limit - self.origin;
            let mut tos: Vec<Vec<usize>> = (open.iter())
                .map(|open| fitting(&open.span.texts, &open.from, page + open.base))
                .collect();
            // A row starts on the page where some line of a cell of its own fits.
            let nothing_of_its_own = row.texts.is_empty() && row.spans.is_empty();
            let advances = to != from
                || (open.iter().zip(&tos).enumerate()).any(|(at, (open, to))| {
                    let counts = at >= before || (ends(open) && (bare || nothing_of_its_own));
                    counts && *to != open.from
                });
            if !bare && (row.kept || !advances) {
                if nothing_of_its_own && open.is_empty() {
                    return;
                }
                open.truncate(before);
                let foot = row.top - self.origin;
                for open in &mut *open {
                    let to = fitting(&open.span.texts, &open.from, foot + open.base);
                    self.close(open, to, foot);
                }
                self.turn_row(row.top, row, heading, open);
                continue;
            }
            if !advances {
                // Not one line fits even on a page of its own: one in each cell overflows.
                let mut column = None;
                for (text, to) in row.texts.iter().zip(&mut to) {
                    if column != Some(text.column) && *to < text.lines.len() {
                        column = Some(text.column);
                        *to += 1;
                    }
                }
                for (open, to) in open.iter().zip(&mut tos) {
                    let mut left = open.span.texts.iter().zip(to);
                    if let Some((_, to)) = left.find(|(text, to)| **to < text.lines.len()) {
                        *to += 1;
                    }
                }
            }
            let feet = (open.iter().zip(&tos)).filter_map(|(open, to)| {
                Some(foot(&open.span.texts, &open.from, to)? - open.base + self.origin)
            });
            let foot = (foot(&row.texts, &from, &to).into_iter())
                .chain(feet)
                .fold(part, f64::max);
            begun = true;
            self.place(&row.texts, &from, Some(&to), self.origin, false);
            self.boxes(&row.cells, part, Some(foot), self.origin);
            for (open, to) in open.iter_mut().zip(tos) {
                self.close(open, to, foot - self.origin);
            }
            from = to;
            let rest = rest(&row.texts, &from);
            if rest.is_none() && open.iter().all(|open| !ends(open) || open.done()) {
                // Every line placed; what is left is the row's own height, which a page break may
                // end.
                open.retain(|open| !ends(open));
                if open.is_empty() {
                    self.origin += row.bottom - bottom;
                } else {
                    self.turn_row(row.bottom, row, heading, open);
                }
                return;
            }
            part = match rest {
                None => row.own,
                Some(_) if from.iter().all(|&start| start == 0) => row.top,
                Some(rest) => rest,
            };
            self.turn_row(part, row, heading, open);
        }
    }

    /// Cut a block's lines into pages; a page it moves to whole starts `kept` above its first.
    /// A footnote goes on the page of the line citing it, and the room it takes there is the
    /// room that line and every line after it on the page have less (`doc/odt-format.md` §5c
    /// fact 67).
    fn block(
        &mut self,
        slot: &flow::Slot,
        lines: &[Line],
        rules: Rules,
        notes: &[(usize, f64)],
        kept: Kept,
    ) {
        // What the notes cited on a line take of a page whose notes have `reserved` so far: their
        // room, and the rule over the first of them.
        let rule = self.rule;
        let needs = |reserved: f64, line: &Line| -> f64 {
            let room = notes
                .iter()
                .filter(|(at, _)| (line.chars.0..line.chars.1).contains(at))
                .map(|(_, room)| room)
                .sum();
            if room > 0.0 && reserved == 0.0 {
                room + rule
            } else {
                room
            }
        };
        let mut start = 0;
        while start < lines.len() {
            let remaining = lines.len() - start;
            // Lines fit while each, with what the notes of it and the lines before it on the
            // page take, does. `reserved` ends with the first that does not.
            let end = self.origin + self.page_height();
            let mut reserved = vec![self.reserved];
            let mut fitting = 0;
            for line in &lines[start..] {
                let before = reserved[fitting];
                reserved.push(before + needs(before, line));
                if !fits(line.bottom() + kept.foot + reserved[fitting + 1], end) {
                    break;
                }
                fitting += 1;
            }
            let mut take = fitting;
            if take < remaining {
                take = take.min(remaining.saturating_sub(rules.widows));
                if take < rules.orphans {
                    take = 0;
                }
                if take == 0 && self.fresh() {
                    take = fitting.max(1);
                }
            }
            if take > 0 {
                let top = lines[start].top - self.origin;
                self.page().pieces.push(Piece {
                    index: slot.index,
                    lines: start..start + take,
                    top,
                    left: slot.indent,
                    width: slot.width,
                    repeat: false,
                });
                self.reserved = reserved[take];
                start += take;
            }
            if start < lines.len() {
                self.turn(lines[start].top - kept.flowed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockKind, Caret, Fixed, Uniform};
    use std::collections::HashMap;

    /// Every gap zero, so a line is exactly one unit and every number below is a line count.
    const TIGHT: Spacing = Spacing {
        top: 0.0,
        gap: 0.0,
        heading: 0.0,
        indent: 2.0,
        cell_pad: 0.0,
    };

    /// At `Fixed` and a measure of 10, `"xxxxxxxx "` is one line, so `n` of them are `n` lines.
    fn lines(n: usize) -> String {
        "xxxxxxxx ".repeat(n)
    }

    /// A document of these paragraphs, in order, and nothing else.
    fn doc(blocks: &[(BlockKind, String)]) -> App {
        let app = App::new();
        for (at, (kind, text)) in blocks.iter().enumerate() {
            app.insert(at, kind.clone(), text).unwrap();
        }
        // `App::new()`'s own empty paragraph is last, and is no part of these tests.
        app.delete(blocks.len()..blocks.len() + 1).unwrap();
        app
    }

    fn para(n: usize) -> (BlockKind, String) {
        (BlockKind::Paragraph, lines(n))
    }

    fn cut(app: &App, height: f64, spacing: &Spacing) -> Vec<Page> {
        let faces = Uniform::new(10.0, &Fixed);
        paginate(
            app,
            &faces,
            10.0,
            height,
            spacing,
            Rules::default(),
            &|_, _| None,
        )
    }

    /// Each page as `(block, lines)` pairs — what almost every assertion is about.
    fn shape(pages: &[Page]) -> Vec<Vec<(usize, Range<usize>)>> {
        pages
            .iter()
            .map(|page| {
                page.pieces
                    .iter()
                    .map(|p| (p.index, p.lines.clone()))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_short_document_is_one_page_stacked_as_the_flow_stacks_it() {
        let app = doc(&[para(1), para(2), para(1)]);
        let pages = cut(&app, 50.0, &TIGHT);
        assert_eq!(shape(&pages), vec![vec![(0, 0..1), (1, 0..2), (2, 0..1)]]);
        let tops: Vec<f64> = pages[0].pieces.iter().map(|p| p.top).collect();
        assert_eq!(tops, vec![0.0, 1.0, 3.0]);
        assert_eq!(pages[0].pieces[0].width, 10.0);
    }

    #[test]
    fn a_document_with_no_blocks_is_one_empty_page() {
        let app = doc(&[]);
        assert_eq!(app.block_count(), 0);
        assert_eq!(
            cut(&app, 5.0, &TIGHT),
            vec![Page {
                number: 1,
                ..Page::default()
            }]
        );
    }

    #[test]
    fn a_long_paragraph_continues_at_the_top_of_the_next_page() {
        let app = doc(&[para(7)]);
        let pages = cut(&app, 5.0, &TIGHT);
        assert_eq!(shape(&pages), vec![vec![(0, 0..5)], vec![(0, 5..7)]]);
        assert_eq!(pages[1].pieces[0].top, 0.0, "the rest starts at the top");
    }

    #[test]
    fn a_single_last_line_is_not_left_alone_at_the_top_of_a_page() {
        // Five lines fit; the sixth would be a widow, so the fifth goes over with it.
        let app = doc(&[para(6)]);
        assert_eq!(
            shape(&cut(&app, 5.0, &TIGHT)),
            vec![vec![(0, 0..4)], vec![(0, 4..6)]]
        );
    }

    #[test]
    fn a_single_first_line_is_not_left_alone_at_the_foot_of_a_page() {
        // Four lines, then one line of a three-line paragraph would fit: an orphan, so the
        // paragraph moves whole.
        let app = doc(&[para(4), para(3)]);
        assert_eq!(
            shape(&cut(&app, 5.0, &TIGHT)),
            vec![vec![(0, 0..4)], vec![(1, 0..3)]]
        );
    }

    #[test]
    fn a_heading_is_kept_with_what_follows_it() {
        // The heading would fit as the fifth line, and nothing of its paragraph after it.
        let heading = (BlockKind::Heading { level: 1 }, "Title".to_owned());
        let app = doc(&[para(4), heading, para(3)]);
        assert_eq!(
            shape(&cut(&app, 5.0, &TIGHT)),
            vec![vec![(0, 0..4)], vec![(1, 0..1), (2, 0..3)]]
        );
    }

    #[test]
    fn space_above_a_block_is_dropped_at_the_top_of_a_page() {
        let spaced = Spacing { gap: 1.0, ..TIGHT };
        // Three lines, a gap, then room for one line of three: the second paragraph moves,
        // starting at the very top.
        let app = doc(&[para(3), para(3)]);
        let pages = cut(&app, 5.0, &spaced);
        assert_eq!(shape(&pages), vec![vec![(0, 0..3)], vec![(1, 0..3)]]);
        assert_eq!(pages[1].pieces[0].top, 0.0);
    }

    #[test]
    fn a_page_shorter_than_a_line_still_takes_one_so_the_cut_ends() {
        let app = doc(&[para(3)]);
        let pages = cut(&app, 0.5, &TIGHT);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[2].pieces[0].lines, 2..3);
    }

    #[test]
    fn a_list_item_keeps_its_indent_on_the_page() {
        let item = (BlockKind::bullet(1), "item".to_owned());
        let app = doc(&[item]);
        let pages = cut(&app, 5.0, &TIGHT);
        assert_eq!(pages[0].pieces[0].left, 2.0);
    }

    #[test]
    fn a_row_of_one_line_cells_moves_whole_with_its_cells() {
        // Four lines, then a two-by-two table of one-line cells: the first row fits, the second
        // moves whole.
        let app = doc(&[para(4)]);
        app.insert_table(1, 2, 2, Some("T".into())).unwrap();
        for index in 1..5 {
            app.insert_text(
                Caret {
                    block: index,
                    offset: 0,
                },
                "c",
            )
            .unwrap();
        }
        let pages = cut(&app, 5.0, &TIGHT);
        assert_eq!(
            shape(&pages),
            vec![
                vec![(0, 0..4), (1, 0..1), (2, 0..1)],
                vec![(3, 0..1), (4, 0..1)]
            ]
        );
        assert_eq!(pages[0].cells.len(), 2);
        assert_eq!(pages[1].cells.len(), 2);
        assert_eq!(
            pages[1].cells[0].top, 0.0,
            "a row carried over starts at the top"
        );
        assert_eq!(pages[1].pieces[0].top, 0.0);
    }

    /// A one-row table after `before` lines: a cell of four lines beside one of one.
    fn tall_row(before: usize) -> App {
        let app = doc(&[para(before)]);
        app.insert_table(1, 1, 2, Some("T".into())).unwrap();
        for (block, text) in [(1, lines(4)), (2, "e".to_owned())] {
            app.insert_text(Caret { block, offset: 0 }, &text).unwrap();
        }
        app
    }

    /// `doc/odt-format.md` §5c fact 25: a row that does not fit splits between lines, though it
    /// would fit whole on the next page, and each part's cells close under it.
    #[test]
    fn a_row_that_does_not_fit_splits_between_lines() {
        let pages = cut(&tall_row(3), 5.0, &TIGHT);
        assert_eq!(
            shape(&pages),
            vec![vec![(0, 0..3), (1, 0..2), (2, 0..1)], vec![(1, 2..4)]]
        );
        let boxes = |page: &Page| -> Vec<(f64, f64)> {
            page.cells.iter().map(|c| (c.top, c.height)).collect()
        };
        assert_eq!(boxes(&pages[0]), vec![(3.0, 2.0), (3.0, 2.0)]);
        // The cell whose lines all fitted is drawn empty beside the rest, as Writer draws it.
        assert_eq!(boxes(&pages[1]), vec![(0.0, 2.0), (0.0, 2.0)]);
        assert_eq!(pages[1].pieces[0].top, 0.0);
    }

    /// A face whose every table row keeps together.
    struct WholeRows;

    impl Faces for WholeRows {
        fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn crate::Metrics) {
            (10.0, &Fixed)
        }
        fn row_kept(&self, _table: &str, _row: u32) -> bool {
            true
        }
    }

    #[test]
    fn a_row_that_keeps_together_moves_whole() {
        let pages = paginate(
            &tall_row(3),
            &WholeRows,
            10.0,
            5.0,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        );
        assert_eq!(
            shape(&pages),
            vec![vec![(0, 0..3)], vec![(1, 0..4), (2, 0..1)]]
        );
    }

    /// A face that answers [`Faces::breaks`] for some blocks.
    struct Breaking(HashMap<usize, Breaks>);

    impl Faces for Breaking {
        fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn crate::Metrics) {
            (10.0, &Fixed)
        }
        fn breaks(&self, index: usize) -> Option<Breaks> {
            self.0.get(&index).copied()
        }
    }

    fn broken(app: &App, height: f64, breaks: &[(usize, Breaks)]) -> Vec<Page> {
        let faces = Breaking(breaks.iter().copied().collect());
        paginate(
            app,
            &faces,
            10.0,
            height,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        )
    }

    #[test]
    fn a_page_break_before_or_after_a_block_starts_a_new_page() {
        let app = doc(&[para(1), para(1), para(1)]);
        let before = Breaks {
            page_before: true,
            ..Breaks::default()
        };
        assert_eq!(
            shape(&broken(&app, 50.0, &[(1, before)])),
            vec![vec![(0, 0..1)], vec![(1, 0..1), (2, 0..1)]]
        );
        let after = Breaks {
            page_after: true,
            ..Breaks::default()
        };
        assert_eq!(
            shape(&broken(&app, 50.0, &[(1, after)])),
            vec![vec![(0, 0..1), (1, 0..1)], vec![(2, 0..1)]]
        );
        // A break before the very first block has nothing to break away from.
        assert_eq!(shape(&broken(&app, 50.0, &[(0, before)])).len(), 1);
    }

    #[test]
    fn a_style_keeping_a_paragraph_with_the_next_is_honoured_and_one_not_keeping_a_heading_is_too()
    {
        // A paragraph that keeps with the next behaves as a heading does…
        let app = doc(&[para(4), para(1), para(3)]);
        let keep = Breaks {
            keep_with_next: Some(true),
            ..Breaks::default()
        };
        assert_eq!(
            shape(&broken(&app, 5.0, &[(1, keep)])),
            vec![vec![(0, 0..4)], vec![(1, 0..1), (2, 0..3)]]
        );
        // …and a heading whose style says it does not, stays on the page it fits on.
        let heading = (BlockKind::Heading { level: 1 }, "Title".to_owned());
        let app = doc(&[para(4), heading, para(3)]);
        let loose = Breaks {
            keep_with_next: Some(false),
            ..Breaks::default()
        };
        assert_eq!(
            shape(&broken(&app, 5.0, &[(1, loose)])),
            vec![vec![(0, 0..4), (1, 0..1)], vec![(2, 0..3)]]
        );
    }

    /// `doc/odt-format.md` §5c fact 75: a paragraph kept with the next stays where it is when
    /// that next one starts a page anyway — by a break before it or after the kept one, or as
    /// the first of a new page style.
    #[test]
    fn keeping_with_a_block_that_starts_a_page_anyway_moves_nothing() {
        let app = doc(&[para(4), para(1), para(3)]);
        let kept = |more: Breaks| Breaks {
            keep_with_next: Some(true),
            ..more
        };
        let together = vec![vec![(0, 0..4), (1, 0..1)], vec![(2, 0..3)]];
        let before = Breaks {
            page_before: true,
            ..Breaks::default()
        };
        assert_eq!(
            shape(&broken(
                &app,
                5.0,
                &[(1, kept(Breaks::default())), (2, before)]
            )),
            together
        );
        let after = Breaks {
            page_after: true,
            ..Breaks::default()
        };
        assert_eq!(shape(&broken(&app, 5.0, &[(1, kept(after))])), together);

        let faces = Breaking([(1, kept(Breaks::default()))].into_iter().collect());
        let slots = [Slot::single(0, 5.0, 0, 0), Slot::single(1, 5.0, 1, 0)];
        let viewport = app.get_viewport(0..app.block_count());
        let starts: Starts = [(2, (1, None))].into_iter().collect();
        let pages = paginate_slots(
            (&app, &viewport),
            &[(&faces, 10.0)],
            &slots,
            (0, &starts),
            None,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        )
        .pages;
        assert_eq!(shape(&pages), together, "a new page style");
    }

    /// A face that marks row 0 of every table as its heading.
    struct Headed;

    impl Faces for Headed {
        fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn crate::Metrics) {
            (10.0, &Fixed)
        }
        fn header_row(&self, _table: &str, row: u32) -> bool {
            row == 0
        }
    }

    #[test]
    fn a_tables_heading_rows_repeat_at_the_top_of_every_page_it_continues_on() {
        let app = App::new();
        app.insert_table(0, 7, 1, Some("T".into())).unwrap();
        let count = app.block_count();
        for index in 0..count {
            app.insert_text(
                Caret {
                    block: index,
                    offset: 0,
                },
                "c",
            )
            .unwrap();
        }
        let pages = paginate(
            &app,
            &Headed,
            10.0,
            3.0,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        );
        let shaped: Vec<Vec<(usize, bool)>> = pages
            .iter()
            .map(|page| {
                page.pieces
                    .iter()
                    .filter(|p| p.index < 7)
                    .map(|p| (p.index, p.repeat))
                    .collect()
            })
            .collect();
        // Three rows a page: the heading and two rows, then the heading again on every page.
        assert_eq!(shaped[0], vec![(0, false), (1, false), (2, false)]);
        assert_eq!(shaped[1], vec![(0, true), (3, false), (4, false)]);
        assert_eq!(shaped[2], vec![(0, true), (5, false), (6, false)]);
        assert_eq!(pages[1].pieces[0].top, 0.0, "the heading at the top");
        assert_eq!(pages[1].pieces[1].top, 1.0, "the next row under it");
    }

    #[test]
    fn a_second_table_repeats_its_heading_row_as_the_first_does() {
        let app = App::new();
        app.insert_table(0, 7, 1, Some("B".into())).unwrap();
        app.insert_table(0, 2, 1, Some("A".into())).unwrap();
        for index in 0..app.block_count() {
            app.insert_text(
                Caret {
                    block: index,
                    offset: 0,
                },
                "c",
            )
            .unwrap();
        }
        let pages = paginate(
            &app,
            &Headed,
            10.0,
            4.0,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        );
        // Table A's two rows and B's heading and first row, then B's heading again over the rest.
        let opening: Vec<(usize, bool)> = pages[1..]
            .iter()
            .map(|page| (page.pieces[0].index, page.pieces[0].repeat))
            .collect();
        assert_eq!(opening, vec![(2, true), (2, true)]);
    }

    /// A face whose block 1 cites a footnote two units tall.
    struct Footnoted;

    impl Faces for Footnoted {
        fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn crate::Metrics) {
            (10.0, &Fixed)
        }
        fn footnotes(&self, index: usize) -> Vec<(usize, f64)> {
            if index == 1 {
                vec![(0, 2.0)]
            } else {
                Vec::new()
            }
        }
    }

    #[test]
    fn a_footnote_takes_its_room_from_the_page_its_citation_starts_on() {
        // Five units a page: block 0 two lines, block 1 one line citing a two-unit note (2 + 1 + 2
        // = 5), and block 2's two lines then do not fit.
        let app = doc(&[para(2), para(1), para(2)]);
        let pages = paginate(
            &app,
            &Footnoted,
            10.0,
            5.0,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        );
        assert_eq!(
            shape(&pages),
            vec![vec![(0, 0..2), (1, 0..1)], vec![(2, 0..2)]]
        );
        // Without the note, all five lines share one page.
        assert_eq!(cut(&app, 5.0, &TIGHT).len(), 1);
    }

    /// Block 1 cites a one-unit note on its last line.
    struct CitedLate;

    impl Faces for CitedLate {
        fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn crate::Metrics) {
            (10.0, &Fixed)
        }
        fn footnotes(&self, index: usize) -> Vec<(usize, f64)> {
            // Each line is nine characters; the fourth starts at 27.
            if index == 1 {
                vec![(30, 1.0)]
            } else {
                Vec::new()
            }
        }
    }

    #[test]
    fn a_footnote_takes_its_room_from_the_page_of_the_line_citing_it() {
        // Five units a page: block 0's three lines and two of block 1's fit, its note cited on
        // its fourth line going over with that line.
        let app = doc(&[para(3), para(4)]);
        let pages = paginate(
            &app,
            &CitedLate,
            10.0,
            5.0,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        );
        assert_eq!(
            shape(&pages),
            vec![vec![(0, 0..3), (1, 0..2)], vec![(1, 2..4)]]
        );
    }

    /// Blocks 1 and 2 each cite a one-unit note, under a rule of one unit taken once a page.
    struct Ruled;

    impl Faces for Ruled {
        fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn crate::Metrics) {
            (10.0, &Fixed)
        }
        fn footnotes(&self, index: usize) -> Vec<(usize, f64)> {
            if (1..=2).contains(&index) {
                vec![(0, 1.0)]
            } else {
                Vec::new()
            }
        }
        fn footnote_rule(&self) -> f64 {
            1.0
        }
    }

    #[test]
    fn a_pages_footnote_rule_is_room_given_once() {
        // Six units a page: one line each for blocks 0–2, their two notes and one rule.
        let app = doc(&[para(1), para(1), para(1), para(1)]);
        let pages = paginate(
            &app,
            &Ruled,
            10.0,
            6.0,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        );
        assert_eq!(
            shape(&pages),
            vec![vec![(0, 0..1), (1, 0..1), (2, 0..1)], vec![(3, 0..1)]]
        );
    }

    /// The pages cut again from the one `at` on, over only the blocks from there.
    #[test]
    fn a_cut_taken_up_again_gives_the_same_pages() {
        let app = doc(&[para(3), para(4), para(7), para(2)]);
        app.insert_table(3, 3, 2, Some("T".into())).unwrap();
        let spacing = Spacing { gap: 0.5, ..TIGHT };
        let faces = faces_kept(0.25);
        let slots = [Slot::single(0, 5.0, 0, 0)];
        let cut = |from: usize, after: Option<(&Page, f64)>| {
            let viewport = app.get_viewport(from..app.block_count());
            paginate_slots(
                (&app, &viewport),
                &[(&faces, 10.0)],
                &slots,
                (0, &Starts::new()),
                after,
                &spacing,
                Rules::default(),
                &|_, _| None,
            )
            .pages
        };
        let whole = cut(0, None);
        let mut tried = 0;
        for at in 1..whole.len() {
            let first = &whole[at].pieces[0];
            if first.lines.start == 0 {
                tried += 1;
                let again = cut(first.index, Some((&whole[at - 1], first.top)));
                assert_eq!(again, whole[at..], "from page {}", at + 1);
            }
        }
        assert!(tried > 1, "{:?}", shape(&whole));
    }

    #[test]
    fn a_picture_is_one_unit_that_moves_whole() {
        let app = doc(&[para(4), para(1)]);
        let pages = {
            let faces = Uniform::new(10.0, &Fixed);
            // Block 1 is a "picture" three units tall: it cannot fit under four lines.
            let picture = |view: &BlockView, _: f64| (view.text == lines(1)).then_some(3.0);
            paginate(&app, &faces, 10.0, 5.0, &TIGHT, Rules::default(), &picture)
        };
        assert_eq!(shape(&pages), vec![vec![(0, 0..4)], vec![(1, 0..1)]]);
    }

    /// A face stating whatever a test wants of it.
    #[derive(Default)]
    struct Stated {
        breaks: HashMap<usize, Breaks>,
        notes: HashMap<usize, Vec<(usize, f64)>>,
        rule: f64,
        kept: Kept,
        /// How many of a table's rows are heading rows.
        headings: u32,
        /// The rows that keep together.
        together: Vec<u32>,
        /// The space below every block.
        below: f64,
        /// The padding below a cell in each column.
        pads: Vec<f64>,
    }

    impl Faces for Stated {
        fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn crate::Metrics) {
            (10.0, &Fixed)
        }
        fn breaks(&self, index: usize) -> Option<Breaks> {
            self.breaks.get(&index).copied()
        }
        fn footnotes(&self, index: usize) -> Vec<(usize, f64)> {
            self.notes.get(&index).cloned().unwrap_or_default()
        }
        fn footnote_rule(&self) -> f64 {
            self.rule
        }
        fn kept(&self, _: usize) -> Kept {
            self.kept
        }
        fn header_row(&self, _: &str, row: u32) -> bool {
            row < self.headings
        }
        fn row_kept(&self, _: &str, row: u32) -> bool {
            self.together.contains(&row)
        }
        fn spacing(&self, _: usize) -> Option<flow::Space> {
            (self.below > 0.0).then_some(flow::Space {
                above: 0.0,
                below: self.below,
                left: 0.0,
            })
        }
        fn cell_pad(&self, cell: &crate::Cell) -> Option<[f64; 4]> {
            let below = self.pads.get(cell.column as usize)?;
            Some([0.0, 0.0, *below, 0.0])
        }
    }

    fn stated(app: &App, faces: &Stated, height: f64, spacing: &Spacing) -> Vec<Page> {
        paginate(
            app,
            faces,
            10.0,
            height,
            spacing,
            Rules::default(),
            &|_, _| None,
        )
    }

    /// The pages over `slots`, opening on `start`, with a run of its own for each of `starts`.
    fn over(app: &App, slots: &[Slot], start: usize, starts: &Starts) -> Vec<Page> {
        let viewport = app.get_viewport(0..app.block_count());
        paginate_slots(
            (app, &viewport),
            &[(&Uniform::new(10.0, &Fixed), 10.0)],
            slots,
            (start, starts),
            None,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        )
        .pages
    }

    /// The top of every piece, page by page.
    fn tops(pages: &[Page]) -> Vec<Vec<f64>> {
        let page = |page: &Page| page.pieces.iter().map(|piece| piece.top).collect();
        pages.iter().map(page).collect()
    }

    /// The top and height of every cell box, page by page.
    fn boxes(pages: &[Page]) -> Vec<Vec<(f64, f64)>> {
        let page = |page: &Page| page.cells.iter().map(|c| (c.top, c.height)).collect();
        pages.iter().map(page).collect()
    }

    /// A table at the end of `app`, a row for each of `rows` and a cell for each count of lines.
    fn table(app: &App, rows: &[&[usize]]) {
        let first = app.block_count();
        app.insert_table(first, rows.len() as u32, rows[0].len() as u32, None)
            .unwrap();
        for (at, &count) in rows.iter().copied().flatten().enumerate() {
            let block = first + at;
            app.insert_text(Caret { block, offset: 0 }, &lines(count))
                .unwrap();
        }
    }

    /// A table of `rows`, the cells of its first column over the rows of `spans`, one after the
    /// other.
    fn spanned(rows: &[&[usize]], spans: &[(u32, u32)]) -> App {
        let app = App::new();
        table(&app, rows);
        app.delete(0..1).unwrap();
        let block = |row: u32| {
            let viewport = app.get_viewport(0..app.block_count());
            viewport.iter().position(|view| {
                (view.cell.as_ref()).is_some_and(|cell| (cell.row, cell.column) == (row, 0))
            })
        };
        for &(first, last) in spans {
            let ends = (block(first).unwrap(), block(last).unwrap());
            app.merge_cells(ends.0, ends.1).unwrap();
        }
        app
    }

    /// What is on each page: every piece's block and lines, and every cell's top and bottom.
    type Shown = (Vec<(usize, Range<usize>, f64)>, Vec<(f64, f64)>);
    fn shown(pages: &[Page]) -> Vec<Shown> {
        let page = |page: &Page| {
            let pieces = page.pieces.iter();
            let cells = page.cells.iter();
            (
                pieces.map(|p| (p.index, p.lines.clone(), p.top)).collect(),
                cells.map(|c| (c.top, c.bottom())).collect(),
            )
        };
        pages.iter().map(page).collect()
    }

    /// Seven lines beside rows of one line, two and one, on pages of five: the last of the rows
    /// is as tall as what is left, on this page and the next.
    #[test]
    fn a_cell_over_several_rows_goes_on_beside_them_on_the_next_page() {
        let app = spanned(&[&[7, 1], &[0, 2], &[0, 1], &[1, 1]], &[(0, 2)]);
        let pages = cut(&app, 5.0, &TIGHT);
        let one = (
            vec![
                (0, 0..5, 0.0),
                (1, 0..1, 0.0),
                (2, 0..2, 1.0),
                (3, 0..1, 3.0),
            ],
            vec![(0.0, 5.0), (0.0, 1.0), (1.0, 3.0), (3.0, 5.0)],
        );
        let two = (
            vec![(0, 5..7, 0.0), (4, 0..1, 2.0), (5, 0..1, 2.0)],
            vec![(0.0, 2.0), (0.0, 2.0), (2.0, 3.0), (2.0, 3.0)],
        );
        assert_eq!(shown(&pages), [one, two]);
    }

    /// A row that moves whole ends the cell's part above it, and the next part starts beside it;
    /// a row whose own text is shorter than what the cell still needs is made taller there.
    #[test]
    fn a_cell_over_several_rows_ends_a_page_with_the_last_of_them_there() {
        let app = spanned(&[&[6, 1], &[0, 3], &[1, 1]], &[(0, 1)]);
        let faces = Stated {
            together: vec![1],
            headings: 0,
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 3.0, &TIGHT);
        let one = (vec![(0, 0..1, 0.0), (1, 0..1, 0.0)], vec![(0.0, 1.0); 2]);
        let two = (vec![(0, 1..4, 0.0), (2, 0..3, 0.0)], vec![(0.0, 3.0); 2]);
        let three = (
            vec![(0, 4..6, 0.0), (3, 0..1, 2.0), (4, 0..1, 2.0)],
            vec![(0.0, 2.0), (0.0, 2.0), (2.0, 3.0), (2.0, 3.0)],
        );
        assert_eq!(shown(&pages), [one, two, three]);
    }

    /// A cell over two rows whose lines all went on the first page has an empty box as tall as the
    /// rest of the second row on the next.
    #[test]
    fn a_cell_over_several_rows_that_is_done_goes_on_as_an_empty_box() {
        let app = spanned(&[&[4, 1], &[0, 6]], &[(0, 1)]);
        let pages = cut(&app, 5.0, &TIGHT);
        let one = (
            vec![(0, 0..4, 0.0), (1, 0..1, 0.0), (2, 0..4, 1.0)],
            vec![(0.0, 5.0), (0.0, 1.0), (1.0, 5.0)],
        );
        let two = (vec![(2, 4..6, 0.0)], vec![(0.0, 2.0); 2]);
        assert_eq!(shown(&pages), [one, two]);
    }

    /// The space below a cell's last block is in the cell on the page it ends on.
    #[test]
    fn a_cell_over_several_rows_ends_below_the_space_of_its_last_block() {
        let app = spanned(&[&[7, 1], &[0, 1]], &[(0, 1)]);
        let faces = Stated {
            below: 1.0,
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        assert_eq!(shown(&pages)[1].1, [(0.0, 3.0); 2]);
    }

    /// A cell said to go on past the table's last row ends with the table, wherever that starts.
    #[test]
    fn a_cell_over_rows_there_are_not_ends_with_the_table() {
        let file = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text><text:p>xxxxxxxx</text:p><table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row><table:table-cell table:number-rows-spanned="9"><text:p>xxxxxxxx xxxxxxxx</text:p></table:table-cell><table:table-cell><text:p>xxxxxxxx</text:p></table:table-cell></table:table-row><table:table-row><table:covered-table-cell/><table:table-cell><text:p>xxxxxxxx</text:p></table:table-cell></table:table-row></table:table></office:text></office:body></office:document>"#;
        let app = App::new();
        app.open_bytes("long.fodt", file.as_bytes()).unwrap();
        let pages = cut(&app, 5.0, &TIGHT);
        let one = (
            vec![
                (0, 0..1, 0.0),
                (1, 0..2, 1.0),
                (2, 0..1, 1.0),
                (3, 0..1, 2.0),
            ],
            vec![(1.0, 3.0), (1.0, 2.0), (2.0, 3.0)],
        );
        assert_eq!(shown(&pages), [one]);
    }

    /// §5c fact 98 in a table: a boxed paragraph of a cell keeps the room of its box above and
    /// below the page's part of it.
    #[test]
    fn a_boxed_paragraph_in_a_cell_keeps_its_room_at_a_page_break() {
        let app = doc(&[para(1)]);
        table(&app, &[&[6]]);
        let faces = Stated {
            kept: Kept {
                flowed: 1.0,
                foot: 1.0,
                ..Kept::default()
            },
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        assert_eq!(
            shape(&pages),
            [vec![(0, 0..1), (1, 0..3)], vec![(1, 3..6)],]
        );
        assert_eq!(tops(&pages), [vec![0.0, 1.0], vec![1.0]]);
        assert_eq!(boxes(&pages), [[(1.0, 4.0)], [(0.0, 4.0)]]);
    }

    /// The box of a boxed paragraph is closed on the page its text ends on too, beside a cell over
    /// several rows that was done before: the row under it starts below that.
    #[test]
    fn a_boxed_paragraph_ending_beside_a_cell_over_several_rows_keeps_its_room() {
        let app = spanned(&[&[3, 1], &[0, 6], &[1, 1]], &[(0, 1)]);
        let faces = Stated {
            kept: Kept {
                foot: 1.0,
                ..Kept::default()
            },
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        let one = (
            vec![(0, 0..3, 0.0), (1, 0..1, 0.0), (2, 0..3, 1.0)],
            vec![(0.0, 5.0), (0.0, 1.0), (1.0, 5.0)],
        );
        let two = (
            vec![(2, 3..6, 0.0), (3, 0..1, 4.0), (4, 0..1, 4.0)],
            vec![(0.0, 4.0), (0.0, 4.0), (4.0, 5.0), (4.0, 5.0)],
        );
        assert_eq!(shown(&pages), [one, two]);
    }

    /// A row that moves to the next page whole leaves the cell beside it the lines there was room
    /// for, on a page the table did not start on.
    #[test]
    fn a_row_that_moves_whole_ends_the_cell_beside_it_where_the_row_would_start() {
        let app = spanned(&[&[2, 4], &[0, 0], &[1, 1]], &[(0, 1)]);
        app.insert(0, BlockKind::Paragraph, &lines(2)).unwrap();
        let pages = cut(&app, 3.0, &TIGHT);
        let one = (
            vec![(0, 0..2, 0.0), (1, 0..1, 2.0), (2, 0..1, 2.0)],
            vec![(2.0, 3.0); 2],
        );
        let two = (vec![(1, 1..2, 0.0), (2, 1..4, 0.0)], vec![(0.0, 3.0); 2]);
        let three = (
            vec![(3, 0..1, 0.0), (4, 0..1, 1.0), (5, 0..1, 1.0)],
            vec![(0.0, 1.0), (0.0, 1.0), (1.0, 2.0), (1.0, 2.0)],
        );
        assert_eq!(shown(&pages), [one, two, three]);
    }

    /// The space below a cell's last line that the page has no room for is left out, and the next
    /// row starts on the next page.
    #[test]
    fn a_page_ends_the_space_below_a_cell_over_several_rows() {
        let app = spanned(&[&[6, 1], &[0, 0], &[1, 1]], &[(0, 1)]);
        let faces = Stated {
            below: 1.0,
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 3.0, &TIGHT);
        let one = (
            vec![(0, 0..3, 0.0), (1, 0..1, 0.0), (2, 0..1, 2.0)],
            vec![(0.0, 3.0), (0.0, 2.0), (2.0, 3.0)],
        );
        let two = (vec![(0, 3..6, 0.0)], vec![(0.0, 3.0); 2]);
        let three = (vec![(3, 0..1, 0.0), (4, 0..1, 0.0)], vec![(0.0, 2.0); 2]);
        assert_eq!(shown(&pages), [one, two, three]);

        let app = spanned(&[&[2, 1], &[0, 0], &[1, 1]], &[(0, 1)]);
        let faces = Stated {
            pads: vec![1.5, 0.0],
            ..faces
        };
        let pages = stated(&app, &faces, 3.0, &TIGHT);
        let one = (
            vec![(0, 0..1, 0.0), (1, 0..1, 0.0), (2, 0..1, 2.0)],
            vec![(0.0, 3.0), (0.0, 2.0), (2.0, 3.0)],
        );
        let two = (vec![(0, 1..2, 0.0)], vec![(0.0, 2.5); 2]);
        let three = (vec![(3, 0..1, 0.0), (4, 0..1, 0.0)], vec![(0.0, 2.5); 2]);
        assert_eq!(shown(&pages), [one, two, three]);
    }

    /// A row none of whose own lines is placed yet goes on from its top, without the room kept
    /// above a paragraph that goes on.
    #[test]
    fn a_row_only_the_cell_beside_it_has_begun_goes_on_from_its_top() {
        let app = spanned(&[&[1, 1], &[0, 0], &[1, 1]], &[(0, 1)]);
        app.insert(0, BlockKind::Paragraph, &lines(2)).unwrap();
        let faces = Stated {
            kept: Kept {
                flowed: 1.0,
                ..Kept::default()
            },
            pads: vec![0.0, 1.5],
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 3.0, &TIGHT);
        let one = (vec![(0, 0..2, 0.0), (1, 0..1, 2.0)], vec![(2.0, 3.0); 2]);
        let two = (vec![(2, 0..1, 0.0)], vec![(0.0, 2.5); 2]);
        assert_eq!(shown(&pages)[..2], [one, two]);
    }

    /// The rows of a table stop above the footnotes of their page.
    #[test]
    fn a_table_leaves_a_pages_footnotes_their_room() {
        let app = doc(&[para(2)]);
        table(&app, &[&[1], &[3]]);
        let faces = Stated {
            notes: HashMap::from([(0, vec![(0, 1.0)])]),
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&app, &faces, 5.0, &TIGHT)),
            [vec![(0, 0..2), (1, 0..1), (2, 0..1)], vec![(2, 1..3)]]
        );
    }

    /// Whatever the page's height, every line is on one page, inside it, and no two lines of a
    /// column share a place; it is in the box of its cell, and the boxes of a column are one under
    /// the other from where the table starts on the page to where every column of it ends.
    #[test]
    fn cells_over_several_rows_lose_no_line_on_any_page() {
        type Spanned<'a> = (&'a [&'a [usize]], &'a [(u32, u32)]);
        let tables: [Spanned<'_>; 5] = [
            (&[&[9, 1], &[0, 2], &[0, 1], &[1, 1]], &[(0, 2)]),
            (
                &[&[1, 4], &[12, 1], &[0, 0], &[3, 5], &[0, 1]],
                &[(1, 2), (3, 4)],
            ),
            (&[&[2, 9], &[0, 9], &[2, 2]], &[(0, 1)]),
            (&[&[20, 1], &[0, 1], &[4, 1], &[0, 6]], &[(0, 1), (2, 3)]),
            (&[&[1, 1], &[7, 1], &[0, 1], &[0, 1]], &[(1, 3)]),
        ];
        for ((rows, spans), before) in (tables.into_iter()).flat_map(|t| [(t, 0), (t, 2)]) {
            let app = spanned(rows, spans);
            if before > 0 {
                app.insert(0, BlockKind::Paragraph, &self::lines(before))
                    .unwrap();
            }
            let viewport = app.get_viewport(0..app.block_count());
            let whole = cut(&app, 1000.0, &TIGHT);
            for (height, headings) in (1..24).flat_map(|height| [(height, 0), (height, 1)]) {
                let faces = Stated {
                    headings,
                    ..Stated::default()
                };
                let head = match rows[0] {
                    _ if headings == 0 => 0.0,
                    [_, beside] if spans[0].0 == 0 => *beside as f64,
                    cells => cells.iter().copied().max().unwrap_or(0) as f64,
                };
                let height = f64::from(height);
                let pages = stated(&app, &faces, height, &TIGHT);
                let mut lines: Vec<Vec<usize>> = vec![Vec::new(); app.block_count()];
                for page in &pages {
                    let mut taken = Vec::new();
                    for piece in &page.pieces {
                        if !piece.repeat {
                            lines[piece.index].extend(piece.lines.clone());
                        }
                        let cell = viewport.get(piece.index).unwrap().cell.as_ref();
                        let column = cell.map_or(0, |cell| cell.column);
                        for line in 0..piece.lines.len() {
                            let at = piece.top + line as f64;
                            // Headings as tall as the page push a line past its end.
                            let end = height.max(head + 1.0);
                            assert!(at >= 0.0 && at < end, "{at} of {height}: {rows:?}");
                            let place = (column, at as usize);
                            assert!(!taken.contains(&place), "{place:?} of {height}: {rows:?}");
                            taken.push(place);
                        }
                        let (top, bottom) = (piece.top, piece.top + piece.lines.len() as f64);
                        let holds = |c: &CellBox| {
                            c.left == piece.left && c.top <= top && c.bottom() >= bottom
                        };
                        assert!(
                            cell.is_none() || page.cells.iter().any(holds),
                            "{piece:?} is in no box of {height}: {rows:?}"
                        );
                    }
                    let ends = [0.0, 5.0].map(|left| {
                        let column = page.cells.iter().filter(|c| c.left == left);
                        let mut column: Vec<_> = column.map(|c| (c.top, c.bottom())).collect();
                        column.sort_by(|a, b| a.partial_cmp(b).unwrap());
                        for two in column.windows(2) {
                            assert_eq!(two[0].1, two[1].0, "{column:?} of {height}: {rows:?}");
                        }
                        Some((column.first()?.0, column.last()?.1))
                    });
                    assert_eq!(ends[0], ends[1], "of {height}: {rows:?}");
                }
                for piece in &whole[0].pieces {
                    let all: Vec<_> = piece.lines.clone().collect();
                    assert_eq!(lines[piece.index], all, "of {height}: {rows:?}");
                }
            }
        }
    }

    /// A face that answers everything the flow asks.
    struct Everything;

    impl Faces for Everything {
        fn of(&self, _: usize, _: &BlockKind, _: Option<&str>) -> (f32, &dyn crate::Metrics) {
            (20.0, &Fixed)
        }
        fn spacing(&self, index: usize) -> Option<flow::Space> {
            Some(flow::Space {
                above: 1.0,
                below: index as f64,
                left: 0.5,
            })
        }
        fn setting(&self, _: usize) -> crate::layout::Setting {
            crate::layout::Setting {
                first: 5.0,
                ..Default::default()
            }
        }
        fn columns(&self, _: &str) -> Option<Vec<f64>> {
            Some(vec![4.0, 12.0])
        }
        fn table_span(&self, _: &str, column: f64) -> Option<(f64, f64)> {
            Some((2.0, column - 3.0))
        }
        fn cell_pad(&self, cell: &crate::Cell) -> Option<[f64; 4]> {
            let column = cell.column;
            Some([0.25, 0.5, 0.75, f64::from(column) + 1.0])
        }
        fn cell_drop(&self, _: &str, _: u32, _: u32) -> f64 {
            0.5
        }
        fn row_height(&self, _: &str, row: u32) -> Option<f64> {
            Some(6.0 + f64::from(row))
        }
    }

    #[test]
    fn a_page_is_the_flow_of_the_measure_its_run_is_set_at() {
        let app = doc(&[para(5)]);
        table(&app, &[&[3, 1], &[1, 2]]);
        app.insert(app.block_count(), BlockKind::Paragraph, "last")
            .unwrap();
        let viewport = app.get_viewport(0..app.block_count());
        let narrow = Uniform::new(10.0, &Fixed);
        let pages = paginate_slots(
            (&app, &viewport),
            &[(&narrow, 10.0), (&Everything, 20.0)],
            &[Slot::single(0, 500.0, 0, 1)],
            (0, &Starts::new()),
            None,
            &TIGHT,
            Rules::default(),
            &|_, _| None,
        )
        .pages;
        let flow = flow::lay_out(&app, &Everything, 20.0, &TIGHT, &|_, _| None);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].cells, flow.cells());
        let placed: Vec<_> = (pages[0].pieces.iter())
            .map(|p| (p.index, p.top, p.left, p.width, p.lines.len() as f64))
            .collect();
        let slots: Vec<_> = (flow.slots().iter())
            .map(|s| (s.index, s.top, s.indent, s.width, s.height))
            .collect();
        // Rows are walked cell by cell, as the flow places them.
        assert_eq!(placed, slots);
    }

    #[test]
    fn a_page_has_no_top_margin_of_its_own() {
        let spaced = Spacing { top: 3.0, ..TIGHT };
        assert_eq!(tops(&cut(&doc(&[para(1)]), 5.0, &spaced)), [[0.0]]);
    }

    #[test]
    fn a_run_opens_on_its_own_page_unless_it_is_already_on_an_empty_one() {
        let slots = [Slot::single(0, 9.0, 0, 0), Slot::single(1, 9.0, 1, 0)];
        let app = doc(&[para(1), para(1)]);
        let kinds = |starts: Starts| -> Vec<(usize, usize, Option<u32>)> {
            let pages = over(&app, &slots, 0, &starts);
            (pages.iter())
                .map(|page| (page.slot, page.pieces.len(), page.restart))
                .collect()
        };
        assert_eq!(
            kinds(Starts::from([(0, (1, Some(4)))])),
            [(1, 2, Some(4))],
            "the first block's own page is the first page"
        );
        assert_eq!(
            kinds(Starts::from([(1, (1, None))])),
            [(0, 1, None), (1, 1, None)]
        );
    }

    #[test]
    fn a_heading_that_fits_with_what_follows_stays_on_any_page() {
        let heading = (BlockKind::Heading { level: 1 }, "Title".to_owned());
        // The second page: two lines, the heading, and the two lines the rules ask for.
        let app = doc(&[para(5), para(2), heading.clone(), para(4)]);
        assert_eq!(
            shape(&cut(&app, 5.0, &TIGHT)),
            vec![
                vec![(0, 0..5)],
                vec![(1, 0..2), (2, 0..1), (3, 0..2)],
                vec![(3, 2..4)]
            ]
        );
        // One line more above it, and it goes with them.
        let app = doc(&[para(5), para(3), heading, para(4)]);
        assert_eq!(
            shape(&cut(&app, 5.0, &TIGHT)),
            vec![vec![(0, 0..5)], vec![(1, 0..3)], vec![(2, 0..1), (3, 0..4)]]
        );
    }

    #[test]
    fn a_heading_before_a_table_needs_room_for_its_rows_first_lines() {
        let heading = (BlockKind::Heading { level: 1 }, "Title".to_owned());
        let app = doc(&[para(3), heading]);
        table(&app, &[&[3, 1]]);
        assert_eq!(
            shape(&cut(&app, 5.0, &TIGHT)),
            vec![
                vec![(0, 0..3), (1, 0..1), (2, 0..1), (3, 0..1)],
                vec![(2, 1..3)]
            ]
        );
        // A row that moves whole takes the heading with it.
        let whole = Stated {
            together: vec![0],
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&app, &whole, 5.0, &TIGHT)),
            vec![vec![(0, 0..3)], vec![(1, 0..1), (2, 0..3), (3, 0..1)]]
        );
    }

    #[test]
    fn space_kept_above_a_page_differs_after_a_break() {
        let app = doc(&[para(4), para(3), para(1)]);
        let page_before = Breaks {
            page_before: true,
            ..Breaks::default()
        };
        let faces = Stated {
            kept: Kept {
                flowed: 0.25,
                broken: 0.5,
                foot: 0.0,
            },
            breaks: HashMap::from([(2, page_before)]),
            ..Stated::default()
        };
        assert_eq!(
            tops(&stated(&app, &faces, 5.0, &TIGHT)),
            [[0.0], [0.25], [0.5]]
        );
        // A heading moving to stay with what follows is flowed onto its page.
        let heading = (BlockKind::Heading { level: 1 }, "Title".to_owned());
        let app = doc(&[para(4), heading, para(3)]);
        assert_eq!(
            tops(&stated(&app, &faces_kept(0.25), 5.0, &TIGHT)),
            [vec![0.0], vec![0.25, 1.25]]
        );
        // The rest of a split paragraph starts below its box's border again, and leaves room for
        // the one at the foot.
        let app = doc(&[para(2), para(9)]);
        let faces = Stated {
            kept: Kept {
                flowed: 0.25,
                broken: 9.0,
                foot: 0.75,
            },
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        assert_eq!(tops(&pages), [vec![0.0, 2.0], vec![0.25], vec![0.25]]);
        assert_eq!(
            shape(&pages),
            [vec![(0, 0..2), (1, 0..2)], vec![(1, 2..6)], vec![(1, 6..9)]]
        );
        // A heading does not stay above a box whose first lines fit only without their border.
        let heading = (BlockKind::Heading { level: 1 }, "Title".to_owned());
        let app = doc(&[para(2), heading, para(4)]);
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        assert_eq!(
            shape(&pages),
            [vec![(0, 0..2)], vec![(1, 0..1), (2, 0..2)], vec![(2, 2..4)]]
        );
    }

    fn faces_kept(flowed: f64) -> Stated {
        Stated {
            kept: Kept {
                flowed,
                broken: 9.0,
                foot: 0.0,
            },
            ..Stated::default()
        }
    }

    #[test]
    fn every_heading_row_repeats_and_the_row_under_them_starts_below() {
        let app = doc(&[para(1)]);
        table(&app, &[&[1], &[2], &[1], &[1], &[1]]);
        let faces = Stated {
            headings: 2,
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        assert_eq!(
            shape(&pages),
            vec![
                vec![(0, 0..1), (1, 0..1), (2, 0..2), (3, 0..1)],
                vec![(1, 0..1), (2, 0..2), (4, 0..1), (5, 0..1)]
            ]
        );
        assert_eq!(tops(&pages)[1], [0.0, 1.0, 3.0, 4.0]);
        assert_eq!(
            boxes(&pages)[1],
            [(0.0, 1.0), (1.0, 2.0), (3.0, 1.0), (4.0, 1.0)]
        );
    }

    /// A row begins at the foot of a page where a line of one of its own cells fits, be it a cell
    /// that goes on over the rows under it.
    #[test]
    fn a_row_begins_where_a_line_of_its_cell_over_several_rows_fits() {
        let app = spanned(&[&[1, 1], &[3, 1], &[0, 1]], &[(1, 2)]);
        let faces = Stated {
            pads: vec![0.0, 2.0],
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        assert_eq!(
            shape(&pages)[0],
            [(0, 0..1), (1, 0..1), (2, 0..2)],
            "{:?}",
            shape(&pages)
        );
    }

    /// A row none of whose own text fits begins on the next page, though a cell from the rows above
    /// that ends in it has lines to fill this one with.
    #[test]
    fn a_row_does_not_begin_for_a_cell_from_the_rows_above() {
        let app = spanned(&[&[6, 1], &[0, 1]], &[(0, 1)]);
        let faces = Stated {
            pads: vec![0.0, 2.0],
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&app, &faces, 5.0, &TIGHT)),
            [vec![(0, 0..3), (1, 0..1)], vec![(0, 3..6), (2, 0..1)]]
        );
    }

    /// Nothing but headings above a row is an empty page to it, a cell over all of them included.
    #[test]
    fn a_row_under_a_heading_cell_over_two_rows_begins_beneath_it() {
        let app = spanned(&[&[2, 1], &[0, 1], &[4, 4]], &[(0, 1)]);
        let faces = Stated {
            headings: 2,
            together: vec![2],
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        assert_eq!(
            shape(&pages)[0],
            [(0, 0..2), (1, 0..1), (2, 0..1), (3, 0..3), (4, 0..3)]
        );
        assert_eq!(pages.len(), 2);
    }

    /// A heading row alone in its table stays with no row of the table after it.
    #[test]
    fn a_heading_row_stays_with_rows_of_its_own_table_only() {
        let app = doc(&[para(4)]);
        table(&app, &[&[1]]);
        table(&app, &[&[1], &[1]]);
        let faces = Stated {
            headings: 1,
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&app, &faces, 5.0, &TIGHT)),
            [vec![(0, 0..4), (1, 0..1)], vec![(2, 0..1), (3, 0..1)]]
        );
    }

    /// What a heading stays with is the first line of every cell and the padding under it.
    #[test]
    fn a_heading_stays_with_the_first_line_of_the_cell_that_needs_most_room() {
        let heading = (BlockKind::Heading { level: 1 }, "Title".to_owned());
        let app = doc(&[para(2), heading]);
        table(&app, &[&[4, 4]]);
        let with = |pads: [f64; 2]| {
            let faces = Stated {
                pads: pads.to_vec(),
                ..Stated::default()
            };
            shape(&stated(&app, &faces, 5.0, &TIGHT))[0].len()
        };
        assert_eq!(with([0.0, 0.0]), 4, "the heading and both cells begin");
        assert_eq!(with([0.0, 2.0]), 1);
        assert_eq!(with([2.0, 0.0]), 1);
    }

    #[test]
    fn heading_rows_that_do_not_fit_move_together() {
        let app = doc(&[para(3)]);
        table(&app, &[&[1], &[2], &[1]]);
        let faces = Stated {
            headings: 2,
            ..Stated::default()
        };
        let pages = stated(&app, &faces, 5.0, &TIGHT);
        assert_eq!(
            shape(&pages),
            vec![vec![(0, 0..3)], vec![(1, 0..1), (2, 0..2), (3, 0..1)]]
        );
        assert_eq!(tops(&pages)[1], [0.0, 1.0, 3.0]);
    }

    /// `doc/odt-format.md` §5c fact 99, a table of `rows` under `above` lines, `headings` of them
    /// heading rows, on pages of five lines.
    fn headed(above: usize, headings: u32, rows: &[&[usize]]) -> Vec<Vec<(usize, Range<usize>)>> {
        let app = doc(&[para(above)]);
        table(&app, rows);
        let faces = Stated {
            headings,
            ..Stated::default()
        };
        shape(&stated(&app, &faces, 5.0, &TIGHT))
    }

    #[test]
    fn a_heading_row_is_not_left_at_the_foot_of_a_page() {
        assert_eq!(
            headed(4, 1, &[&[1], &[1]]),
            vec![vec![(0, 0..4)], vec![(1, 0..1), (2, 0..1)]]
        );
        // The first line of the row under it is enough to stay with.
        assert_eq!(
            headed(3, 1, &[&[1], &[3]]),
            vec![
                vec![(0, 0..3), (1, 0..1), (2, 0..1)],
                vec![(1, 0..1), (2, 1..3)]
            ]
        );
    }

    #[test]
    fn a_heading_row_taller_than_a_page_splits_and_is_not_repeated() {
        assert_eq!(
            headed(1, 1, &[&[7], &[1], &[3]]),
            vec![
                vec![(0, 0..1), (1, 0..4)],
                vec![(1, 4..7), (2, 0..1), (3, 0..1)],
                vec![(3, 1..3)]
            ]
        );
        // As tall as the page, it is repeated, and each row under it overflows.
        assert_eq!(
            headed(1, 1, &[&[5], &[2]]),
            vec![
                vec![(0, 0..1)],
                vec![(1, 0..5), (2, 0..1)],
                vec![(1, 0..5), (2, 1..2)]
            ]
        );
    }

    #[test]
    fn a_table_that_is_heading_rows_throughout_repeats_the_first() {
        assert_eq!(
            headed(1, 3, &[&[1], &[2], &[2]]),
            vec![
                vec![(0, 0..1), (1, 0..1), (2, 0..2), (3, 0..1)],
                vec![(1, 0..1), (3, 1..2)]
            ]
        );
    }

    #[test]
    fn a_row_kept_together_that_no_page_holds_splits() {
        let app = doc(&[para(3)]);
        table(&app, &[&[6]]);
        let faces = Stated {
            together: vec![0],
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&app, &faces, 5.0, &TIGHT)),
            vec![vec![(0, 0..3), (1, 0..2)], vec![(1, 2..6)]]
        );
    }

    /// A cell of several paragraphs: the row starts with the first of them, and what overflows a
    /// page is one line of the cell, not one of each paragraph.
    #[test]
    fn a_cell_of_several_paragraphs_starts_with_its_first() {
        let app = doc(&[para(3)]);
        table(&app, &[&[1, 1], &[1, 1]]);
        for _ in 0..2 {
            app.split_block(Caret {
                block: 3,
                offset: 0,
            })
            .unwrap();
        }
        let faces = Stated {
            headings: 1,
            ..Stated::default()
        };
        let on = |height| -> Vec<Vec<usize>> {
            (stated(&app, &faces, height, &TIGHT).iter())
                .map(|page| page.pieces.iter().map(|piece| piece.index).collect())
                .collect()
        };
        assert_eq!(on(5.0), [vec![0, 1, 2, 3, 6], vec![1, 2, 4, 5]]);
        assert_eq!(
            on(1.0)[3..],
            [vec![1, 2, 3, 6], vec![1, 2, 4], vec![1, 2, 5]]
        );
    }

    #[test]
    fn a_row_kept_together_fits_a_later_page_as_it_does_the_first() {
        let app = doc(&[para(5), para(2)]);
        table(&app, &[&[3], &[2]]);
        let faces = Stated {
            together: vec![0, 1],
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&app, &faces, 5.0, &TIGHT)),
            vec![vec![(0, 0..5)], vec![(1, 0..2), (2, 0..3)], vec![(3, 0..2)]]
        );
    }

    #[test]
    fn a_row_splits_over_as_many_pages_as_it_needs() {
        let app = doc(&[para(2)]);
        table(&app, &[&[12, 1]]);
        let pages = cut(&app, 5.0, &TIGHT);
        assert_eq!(
            shape(&pages),
            vec![
                vec![(0, 0..2), (1, 0..3), (2, 0..1)],
                vec![(1, 3..8)],
                vec![(1, 8..12)]
            ]
        );
        assert_eq!(
            boxes(&pages),
            [
                [(2.0, 3.0), (2.0, 3.0)],
                [(0.0, 5.0), (0.0, 5.0)],
                [(0.0, 4.0), (0.0, 4.0)]
            ]
        );
    }

    #[test]
    fn each_part_of_a_split_row_is_padded_as_a_closed_one() {
        let padded = Spacing {
            cell_pad: 0.5,
            ..TIGHT
        };
        let app = doc(&[para(2)]);
        table(&app, &[&[4, 1]]);
        // Two lines and their padding take the three units left.
        let pages = cut(&app, 5.0, &padded);
        assert_eq!(
            shape(&pages),
            vec![vec![(0, 0..2), (1, 0..2), (2, 0..1)], vec![(1, 2..4)]]
        );
        assert_eq!(tops(&pages), [vec![0.0, 2.5, 2.5], vec![0.5]]);
        assert_eq!(
            boxes(&pages),
            [[(2.0, 3.0), (2.0, 3.0)], [(0.0, 3.0), (0.0, 3.0)]]
        );
        // A row none of which fits starts its page at its own top, padding and all.
        let app = doc(&[para(4)]);
        table(&app, &[&[4, 1]]);
        let pages = cut(&app, 5.0, &padded);
        assert_eq!(tops(&pages), [vec![0.0], vec![0.5, 0.5]]);
        assert_eq!(boxes(&pages)[1], [(0.0, 5.0), (0.0, 5.0)]);
    }

    #[test]
    fn a_row_no_page_has_room_for_overflows_a_line_at_a_time() {
        let app = App::new();
        app.insert_table(0, 1, 1, None).unwrap();
        app.insert_text(
            Caret {
                block: 0,
                offset: 0,
            },
            &lines(2),
        )
        .unwrap();
        app.delete(1..2).unwrap();
        assert_eq!(
            shape(&cut(&app, 0.5, &TIGHT)),
            vec![vec![(0, 0..1)], vec![(0, 1..2)]]
        );
        // Under its table's heading row as well, though the page is not empty then.
        let app = doc(&[]);
        table(&app, &[&[2], &[2]]);
        let faces = Stated {
            headings: 1,
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&app, &faces, 2.5, &TIGHT)),
            vec![vec![(0, 0..2), (1, 0..1)], vec![(0, 0..2), (1, 1..2)]]
        );
    }

    /// Three masters: one with a plain page and a left one, one for right pages only and one for
    /// either hand, both followed by the first.
    fn masters() -> [Slot; 5] {
        let first = Slot {
            plain: 1,
            left: 2,
            ..Slot::single(0, 1.0, 1, 0)
        };
        [
            first,
            Slot { plain: 1, ..first },
            Slot {
                plain: 1,
                left: 2,
                ..first
            },
            Slot {
                hand: Some(Hand::Right),
                ..Slot::single(3, 1.0, 0, 0)
            },
            Slot::single(4, 1.0, 0, 0),
        ]
    }

    fn numbered(app: &App, starts: &Starts) -> Vec<(usize, u32)> {
        let pages = over(app, &masters(), 0, starts);
        pages.iter().map(|page| (page.slot, page.number)).collect()
    }

    #[test]
    fn a_page_takes_its_masters_plain_or_left_variant() {
        let app = doc(&[para(1), para(1), para(1), para(1)]);
        assert_eq!(
            numbered(&app, &Starts::new()),
            [(0, 1), (2, 2), (1, 3), (2, 4)]
        );
        // Naming the master its page follows opens no first page; another master's does.
        assert_eq!(
            numbered(&app, &Starts::from([(2, (0, None))])),
            [(0, 1), (2, 2), (1, 3), (2, 4)]
        );
        assert_eq!(
            numbered(&app, &Starts::from([(2, (3, None))])),
            [(0, 1), (2, 2), (3, 3), (2, 4)]
        );
        assert_eq!(
            numbered(&app, &Starts::from([(1, (4, None))])),
            [(0, 1), (4, 2), (0, 3), (2, 4)]
        );
    }

    #[test]
    fn a_page_of_one_hand_skips_the_number_of_the_other() {
        let app = doc(&[para(1), para(1), para(1), para(1)]);
        assert_eq!(
            numbered(&app, &Starts::from([(1, (3, None))])),
            [(0, 1), (3, 3), (2, 4), (1, 5)]
        );
        assert_eq!(
            numbered(&app, &Starts::from([(1, (3, Some(8)))])),
            [(0, 1), (3, 9), (2, 10), (1, 11)]
        );
        assert_eq!(
            numbered(&app, &Starts::from([(1, (3, Some(7)))])),
            [(0, 1), (3, 7), (2, 8), (1, 9)]
        );
    }

    #[test]
    fn a_page_citing_no_note_gives_the_rule_no_room() {
        let faces = Stated {
            rule: 1.0,
            ..Stated::default()
        };
        assert_eq!(stated(&doc(&[para(5)]), &faces, 5.0, &TIGHT).len(), 1);
    }

    #[test]
    fn notes_and_their_rule_take_room_on_every_page_that_cites_one() {
        // Notes cited on the first and the sixth line; each page gives one unit to the note and
        // one to the rule.
        let faces = Stated {
            notes: HashMap::from([(0, vec![(0, 1.0), (45, 1.0)])]),
            rule: 1.0,
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&doc(&[para(10)]), &faces, 6.0, &TIGHT)),
            vec![vec![(0, 0..4)], vec![(0, 4..8)], vec![(0, 8..10)]]
        );
        // A line that fits without its note does not fit with it.
        let faces = Stated {
            notes: HashMap::from([(0, vec![(27, 1.0)])]),
            ..Stated::default()
        };
        assert_eq!(
            shape(&stated(&doc(&[para(4)]), &faces, 4.5, &TIGHT)),
            vec![vec![(0, 0..2)], vec![(0, 2..4)]]
        );
    }

    #[test]
    fn a_line_too_tall_for_its_page_still_gives_its_notes_room() {
        // Alone the first line and its note overflow; the next line finds nothing left.
        let faces = Stated {
            notes: HashMap::from([(0, vec![(0, 2.0)])]),
            rule: 1.0,
            ..Stated::default()
        };
        let app = doc(&[para(1), para(1)]);
        assert_eq!(
            shape(&stated(&app, &faces, 3.0, &TIGHT)),
            vec![vec![(0, 0..1)], vec![(1, 0..1)]]
        );
    }

    #[test]
    fn a_widow_takes_company_from_a_later_page_too() {
        assert_eq!(
            shape(&cut(&doc(&[para(11)]), 5.0, &TIGHT)),
            vec![vec![(0, 0..5)], vec![(0, 5..9)], vec![(0, 9..11)]]
        );
        // Where the rules leave a page nothing, it takes what fits.
        assert_eq!(
            shape(&cut(&doc(&[para(3)]), 2.0, &TIGHT)),
            vec![vec![(0, 0..2)], vec![(0, 2..3)]]
        );
    }
}
