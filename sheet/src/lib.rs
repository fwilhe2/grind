// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! ODF spreadsheet core.
//!
//! All state and all logic live here; every front-end is a renderer and an event forwarder
//! that owns nothing. Reads go through [`App::get_viewport`] — no getter hands out the whole
//! document. `doc/ods-format.md` is the clean-room notes on the format.

#![warn(unreachable_pub)]

use grind_core::{tr, tr_n};
use std::fmt;
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, RwLock};

mod app;
mod calc;
mod day;
mod duration;
mod kinds;
mod notebook;

// The document and what changes it.
pub mod a1;
mod action;
mod bar;
pub mod calendar;
pub mod chart;
pub mod filter;
pub mod formula;
pub mod graph;
mod grid;
pub mod model;
pub mod numfmt;
#[cfg(test)]
mod properties;
pub mod rule;
mod sort;
pub mod style;
mod table_format;

// In and out: ODF, CSV, the projection, and lint.
pub mod csv;
pub mod diff;
pub mod lint;
pub(crate) mod locale_fix;
mod merge;
pub mod odf;
pub mod projection;

// What every shell would otherwise work out for itself, decided here so that no two disagree.
pub mod autoheight;
pub mod chart_frame;
pub mod chart_paint;
mod chart_svg;
pub mod clip;
mod condition;
pub mod find;
pub mod fit;
pub mod format;
pub mod inspect;
pub mod look;
pub mod nav;
mod pick;
pub mod place;
mod print;
mod reading;
mod recalc;
mod series;
pub mod spell;
mod summary;
pub mod tracks;
pub mod validation;
pub mod verbs;
pub mod view;

/// What this crate takes from `grind-core` and hands on, so a spreadsheet-only shell says
/// `grind_sheet::` for everything.
pub use grind_core::{
    Clash, DocumentKind, Form, Observer, Outcome, Side, build_info, kind, locale,
};

pub use action::{Action, Footprint};
pub use app::{ErrorCause, Sorted, Turned};
pub use bar::{
    Axis as BarAxis, BarChoice, DataBar, Drawn as Bar, End as BarEnd, Paint as BarPaint,
    Which as BarSide, bar_columns, set_bar_line,
};
pub use calc::{Tape, TapeInk, TapeLine, TapeSpan};
pub use chart::{
    Axis as ChartAxis, Chart, ChartData, ChartKind, Guess as ChartGuess, Legend as ChartLegend,
    Scale as ChartScale, Series as ChartSeries, Shape as ChartShape, Slice, Spec as ChartSpec,
    Ticks, effective_color, series_color,
};
pub(crate) use chart::{axis_ticks, pie_slice_at, pie_slices};
pub use chart_svg::{Words as ChartWords, svg as chart_svg};
pub use filter::Filter;
pub use locale_fix::Normalized;
pub use model::{CellValue, Checkbox, Comment, Document, Hyperlink, Link, Pos, Sheet, Span};
pub use notebook::{Done, Key, Notebook, Row, Step, TapeEditor};
pub use print::{Marginal, PageStyle, Piece, Print, Printing, Regions, Said, Scale as PrintScale};
pub use reading::{Offer, Reading};
pub use sort::{SortKey, SortOrder};
pub use spell::{Lexicon, Misspelling};
pub use table_format::{TableOptions, TotalsFunction};

/// What can go wrong with a spreadsheet. The failures any document can have — a zip, XML,
/// encryption, the filesystem — are [`grind_core::Error`], reached through [`Error::Odf`] (R8).
#[derive(Debug)]
pub enum Error {
    /// Something true of any ODF document, not just a spreadsheet.
    Odf(grind_core::Error),
    NoSuchSheet(usize),
    /// A request whose size is the problem: `asked` against the `limit` it passed —
    /// [`MAX_EDITED_CELLS`], [`MAX_TRACK_RUN`] or [`MAX_VIEWPORT_CELLS`].
    TooLarge {
        asked: u64,
        limit: u64,
    },
    /// A sheet operation ODF has no spelling for: a name another sheet already has, an
    /// empty one, or removing the document's last sheet.
    BadSheet(String),
    /// A formula or a name that is not what §5 says one is, rejected when defined
    /// ([`App::set_name`]).
    Formula(String),
    /// A correction aimed at a cell that no longer holds the word it names ([`App::correct`]).
    Stale(String),
    /// An entry the cell's rule does not accept, in the rule's own words ([`validation`]).
    NotAccepted(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Odf(e) => write!(f, "{e}"),
            Error::NoSuchSheet(i) => f.write_str(&tr!("no such sheet: {name}", name = i)),
            Error::TooLarge { asked, limit } => f.write_str(&tr!(
                "{asked} is more than one request may cover at once (at most {limit})",
                asked = asked,
                limit = limit
            )),
            Error::BadSheet(e) | Error::Formula(e) | Error::Stale(e) | Error::NotAccepted(e) => {
                write!(f, "{e}")
            }
        }
    }
}

impl std::error::Error for Error {}

impl From<grind_core::Error> for Error {
    fn from(e: grind_core::Error) -> Self {
        Error::Odf(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Odf(grind_core::Error::Io(e))
    }
}

impl Error {
    /// Whether this is `Error::Odf(Encrypted)`, without the nesting at every call site.
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        matches!(self, Error::Odf(grind_core::Error::Encrypted))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Refuse a request for more than `limit`.
fn at_most(asked: u64, limit: u64) -> Result<()> {
    if asked > limit {
        return Err(Error::TooLarge { asked, limit });
    }
    Ok(())
}

/// How big a sheet is: the bounds every other spreadsheet uses, and what the reader clamps a
/// repeat count to. Not a limit on what [`formula::lex`] parses — a foreign file may name a cell
/// past the end and must still load (R5) — but on where an address becomes a place, in
/// [`a1::resolve`].
pub const MAX_ROWS: u32 = 1_048_576;
pub const MAX_COLS: u32 = 16_384;

/// How many cells one edit may cover: one whole column. Each is stored and undone by itself, so this
/// bounds the memory one command can ask for.
pub const MAX_EDITED_CELLS: u64 = MAX_ROWS as u64;

/// How many columns or rows one [`App::set_col_width`] may cover, and on reading how long a run of
/// equally sized tracks is still layout rather than background. A
/// `table:number-columns-repeated="16368"` column says "the rest of the sheet is the default
/// width", so the reader's cap and the writer's limit are one number.
///
/// ponytail: a document that really sizes 2000 columns loses them past the cap. A per-sheet
/// default size would keep them, when a file needs it.
pub const MAX_TRACK_RUN: u32 = 1024;

/// How many cells one [`App::get_viewport`] may read: one whole column, the largest read the core
/// makes itself (a column fit, a filter's values, a chart series). A screen is a few thousand.
pub const MAX_VIEWPORT_CELLS: u64 = MAX_ROWS as u64;

/// One calculated cell, as an explorer lists it ([`App::calculations`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calculation {
    pub sheet: usize,
    pub sheet_name: String,
    pub pos: Pos,
    /// The formula in display form — `=SUM(B2:B4)`, what a formula bar shows.
    pub formula: String,
    /// What the cell shows now: the cached result with its number format applied.
    pub value: String,
    /// The functions it calls, outermost first. Empty for plain arithmetic, and for a
    /// formula that will not parse.
    pub functions: Vec<String>,
}

impl Calculation {
    /// The cell as an address a user can type back in: `Sheet1.B2`, ODF's own spelling.
    #[must_use]
    pub fn address(&self) -> String {
        format!("{}.{}", self.sheet_name, a1::format(None, self.pos))
    }

    /// Whether a search finds this one — its sheet, address, formula or a function it calls,
    /// case-insensitively; everything for an empty needle.
    #[must_use]
    pub fn matches(&self, needle: &str) -> bool {
        let needle = needle.trim().to_uppercase();
        needle.is_empty()
            || self.address().to_uppercase().contains(&needle)
            || self.formula.to_uppercase().contains(&needle)
            || self.functions.iter().any(|f| f.contains(&needle))
    }
}

/// Which functions a set of calculations uses, commonest first, ties alphabetical.
#[must_use]
pub fn function_tally(calculations: &[Calculation]) -> Vec<(String, usize)> {
    let mut tally: Vec<(String, usize)> = Vec::new();
    for name in calculations.iter().flat_map(|calc| &calc.functions) {
        match tally.iter_mut().find(|(n, _)| n == name) {
            Some((_, count)) => *count += 1,
            None => tally.push((name.clone(), 1)),
        }
    }
    tally.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    tally
}

/// A rectangle of values, already resolved — what a renderer draws. Rows and columns past the end
/// of the sheet come back empty, since scrolling into blank space is normal.
#[derive(Clone, Debug, PartialEq)]
pub struct Viewport {
    pub rows: Range<u32>,
    pub cols: Range<u32>,
    cells: Vec<CellValue>, // row-major
    /// What each cell displays, its number format applied (`doc/ods-format.md` §5), since a shell
    /// has neither the format nor the epoch.
    texts: Vec<String>,
    /// How each cell looks (`style.rs`), carried beside the text so a renderer takes the lock
    /// once.
    ///
    /// ponytail: a `CellStyle` of nine `Option<String>`s is cloned per visible cell; interning
    /// them is the upgrade once a profile says it matters.
    styles: Vec<Option<style::CellStyle>>,
    /// What each cell is — `doc/view-modes.md`'s role overlay, row-major. `None` unless the read
    /// asked for it ([`view::Overlays`]): roles need a document-wide analysis.
    roles: Option<Vec<view::CellRole>>,
    /// The name anchors intersecting this rectangle — a list, since a name binds a range as often
    /// as a cell.
    names: Vec<view::NameAnchor>,
    /// The merges intersecting this rectangle, each with its top-left cell's text and look, since
    /// a merge half scrolled out of view is drawn from a cell outside the rectangle.
    merges: Vec<Merged>,
    /// The checkboxes drawn in this rectangle and whether each is ticked — a linked one's state is
    /// another cell's value, perhaps off screen.
    checkboxes: Vec<(Pos, bool)>,
    /// The comments on the cells of this rectangle, in address order.
    comments: Vec<(Pos, Comment)>,
    links: Vec<(Pos, Vec<Hyperlink>)>,
    /// Which cells hold a plain number in the General format, the only ones that narrow to fit a
    /// column ([`Viewport::narrower`]).
    general: Vec<bool>,
    locale: Option<locale::Locale>,
    /// The misspelt words of each cell drawn here that has any, as character ranges into what it
    /// displays — empty without a dictionary ([`App::set_lexicon`]).
    misspelt: Vec<(Pos, Vec<Range<usize>>)>,
    /// What `grind lint` finds wrong with each cell drawn here that has anything, worst first —
    /// empty unless the read asked for it ([`view::Overlays::findings`]).
    findings: Vec<(Pos, Vec<lint::Finding>)>,
    /// The data bars of the cells that have one, in address order.
    bars: Vec<(Pos, bar::Drawn)>,
}

/// One merged range as a renderer draws it: the whole area, with what its top-left cell shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Merged {
    /// The top-left cell, which holds the value.
    pub anchor: Pos,
    /// The bottom-right cell, inclusive.
    pub end: Pos,
    /// The top-left cell's value, which decides which side of the merge an unaligned text sits on.
    pub value: CellValue,
    /// What the top-left cell displays.
    pub text: String,
    /// How the top-left cell looks — the look of the whole area.
    pub style: Option<style::CellStyle>,
    /// The top-left cell's data bar, as wide as the whole area.
    pub bar: Option<bar::Drawn>,
}

impl Merged {
    /// Whether this merge takes in `(row, col)`.
    #[must_use]
    pub fn contains(&self, row: u32, col: u32) -> bool {
        (self.anchor.row..=self.end.row).contains(&row)
            && (self.anchor.col..=self.end.col).contains(&col)
    }
}

impl Viewport {
    /// The index of one cell in the row-major vectors, or `None` if it is outside.
    fn at(&self, row: u32, col: u32) -> Option<usize> {
        if !self.rows.contains(&row) || !self.cols.contains(&col) {
            return None;
        }
        let width = (self.cols.end - self.cols.start) as usize;
        let r = (row - self.rows.start) as usize;
        let c = (col - self.cols.start) as usize;
        Some(r * width + c)
    }

    #[must_use]
    pub fn get(&self, row: u32, col: u32) -> Option<&CellValue> {
        self.cells.get(self.at(row, col)?)
    }

    /// The display text of one cell — what a renderer draws.
    pub fn text(&self, row: u32, col: u32) -> Option<&str> {
        self.texts.get(self.at(row, col)?).map(String::as_str)
    }

    /// The shorter spellings to try, in order, when a cell's [`Viewport::text`] does not fit its
    /// column ([`numfmt::narrower`]). Empty except for a plain number in the General format; any
    /// other number that does not fit is `###` (`doc/ods-format.md` §5.2).
    #[must_use]
    pub fn narrower(&self, row: u32, col: u32) -> Vec<String> {
        let Some(at) = self.at(row, col) else {
            return Vec::new();
        };
        match (self.general.get(at), self.cells.get(at)) {
            (Some(true), Some(CellValue::Number(n))) => numfmt::narrower(*n, self.locale.as_ref()),
            _ => Vec::new(),
        }
    }

    /// How one cell looks, or `None` for a plain cell and for one outside the viewport alike. Its
    /// font size is relative to the document's default, as 10pt is to a shell's own font.
    #[must_use]
    pub fn style(&self, row: u32, col: u32) -> Option<&style::CellStyle> {
        self.styles.get(self.at(row, col)?)?.as_ref()
    }

    /// What one cell is, or `None` when the read did not ask for roles or the cell is outside the
    /// viewport.
    #[must_use]
    pub fn role(&self, row: u32, col: u32) -> Option<view::CellRole> {
        self.roles.as_ref()?.get(self.at(row, col)?).copied()
    }

    /// Every name anchor intersecting this rectangle; empty when not asked for.
    #[must_use]
    pub fn names(&self) -> &[view::NameAnchor] {
        &self.names
    }

    /// The name bound to one cell, if any.
    #[must_use]
    pub fn name_at(&self, row: u32, col: u32) -> Option<&str> {
        self.names
            .iter()
            .find(|a| a.rows.contains(&row) && a.cols.contains(&col))
            .map(|a| a.name.as_str())
    }

    /// Every merge intersecting this rectangle, in address order of its top-left cell.
    #[must_use]
    pub fn merges(&self) -> &[Merged] {
        &self.merges
    }

    /// The merge one cell is part of, its top-left or a covered cell. A renderer draws the
    /// top-left cell over the whole area.
    #[must_use]
    pub fn merge_at(&self, row: u32, col: u32) -> Option<&Merged> {
        self.merges.iter().find(|m| m.contains(row, col))
    }

    /// Whether a checkbox is drawn in this cell, and if so whether it is ticked.
    #[must_use]
    pub fn checkbox(&self, row: u32, col: u32) -> Option<bool> {
        self.checkboxes
            .iter()
            .find(|(pos, _)| *pos == Pos::new(row, col))
            .map(|(_, ticked)| *ticked)
    }

    /// The data bar behind this cell's number, drawn over its fill.
    #[must_use]
    pub fn bar(&self, row: u32, col: u32) -> Option<&bar::Drawn> {
        let at = Pos::new(row, col);
        let i = self.bars.binary_search_by_key(&at, |(pos, _)| *pos);
        Some(&self.bars[i.ok()?].1)
    }

    /// Every checkbox in this rectangle, with whether it is ticked.
    #[must_use]
    pub fn checkboxes(&self) -> &[(Pos, bool)] {
        &self.checkboxes
    }

    /// The comment on this cell, if it has one.
    #[must_use]
    pub fn comment(&self, row: u32, col: u32) -> Option<&Comment> {
        let at = Pos::new(row, col);
        let i = self.comments.binary_search_by_key(&at, |(pos, _)| *pos);
        Some(&self.comments[i.ok()?].1)
    }

    /// The links in this cell's text, in the order they stand; a merge's are its top-left cell's.
    #[must_use]
    pub fn links(&self, row: u32, col: u32) -> &[Hyperlink] {
        let at = Pos::new(row, col);
        match self.links.binary_search_by_key(&at, |(pos, _)| *pos) {
            Ok(i) => &self.links[i].1,
            Err(_) => &[],
        }
    }

    /// Where a window marks a comment, in the cell's top trailing corner: the cell, and the merge
    /// when it is one. A role that is a problem has that corner, and keeps it.
    pub fn comment_marks(&self) -> impl Iterator<Item = (Pos, Option<&Merged>)> {
        self.comments
            .iter()
            .map(|(pos, _)| *pos)
            .filter(|pos| {
                self.role(pos.row, pos.col)
                    .is_none_or(|role| !role.is_diagnostic())
            })
            .map(|pos| (pos, self.merge_at(pos.row, pos.col)))
    }

    /// The misspelt words in what one cell displays, as character ranges into [`Viewport::text`].
    /// A merge's words are its top-left cell's.
    #[must_use]
    pub fn misspelt(&self, row: u32, col: u32) -> &[Range<usize>] {
        self.misspelt
            .iter()
            .find(|(pos, _)| *pos == Pos::new(row, col))
            .map_or(&[], |(_, ranges)| ranges.as_slice())
    }

    /// What `grind lint` finds wrong with one cell, worst first; empty unless the read asked for
    /// [`view::Overlays::findings`].
    #[must_use]
    pub fn findings(&self, row: u32, col: u32) -> &[lint::Finding] {
        self.findings
            .iter()
            .find(|(pos, _)| *pos == Pos::new(row, col))
            .map_or(&[], |(_, found)| found.as_slice())
    }

    /// Whether one cell is hidden under a merge — inside one and not its top-left cell.
    #[must_use]
    pub fn covered(&self, row: u32, col: u32) -> bool {
        self.merge_at(row, col)
            .is_some_and(|m| m.anchor != Pos::new(row, col))
    }

    /// One row of the viewport, left to right. `None` if the row is outside it.
    #[must_use]
    pub fn row(&self, row: u32) -> Option<&[CellValue]> {
        if !self.rows.contains(&row) {
            return None;
        }
        let width = (self.cols.end - self.cols.start) as usize;
        let r = (row - self.rows.start) as usize;
        self.cells.get(r * width..(r + 1) * width)
    }
}

/// Several rectangles of one sheet read together: a sheet with frozen rows or columns shows the
/// frozen ones beside the ones scrolled to, which are not one rectangle ([`App::get_viewports`]).
/// Asked about a cell, the rectangle holding it answers; asked about a merge, a name or a
/// checkbox, the first that knows it.
#[derive(Clone, Debug)]
pub struct Viewports {
    parts: Vec<Viewport>,
}

impl Viewports {
    fn part(&self, row: u32, col: u32) -> Option<&Viewport> {
        self.parts.iter().find(|part| part.at(row, col).is_some())
    }

    #[must_use]
    pub fn get(&self, row: u32, col: u32) -> Option<&CellValue> {
        self.part(row, col)?.get(row, col)
    }

    /// [`Viewport::text`].
    #[must_use]
    pub fn text(&self, row: u32, col: u32) -> Option<&str> {
        self.part(row, col)?.text(row, col)
    }

    /// [`Viewport::narrower`].
    #[must_use]
    pub fn narrower(&self, row: u32, col: u32) -> Vec<String> {
        self.part(row, col)
            .map_or_default(|part| part.narrower(row, col))
    }

    /// [`Viewport::style`].
    #[must_use]
    pub fn style(&self, row: u32, col: u32) -> Option<&style::CellStyle> {
        self.part(row, col)?.style(row, col)
    }

    /// [`Viewport::role`].
    #[must_use]
    pub fn role(&self, row: u32, col: u32) -> Option<view::CellRole> {
        self.part(row, col)?.role(row, col)
    }

    /// [`Viewport::name_at`].
    #[must_use]
    pub fn name_at(&self, row: u32, col: u32) -> Option<&str> {
        self.part(row, col)?.name_at(row, col)
    }

    /// Every name anchor meeting any of the rectangles, each once.
    #[must_use]
    pub fn names(&self) -> Vec<&view::NameAnchor> {
        let mut names: Vec<&view::NameAnchor> = Vec::new();
        for anchor in self.parts.iter().flat_map(Viewport::names) {
            if !names.contains(&anchor) {
                names.push(anchor);
            }
        }
        names
    }

    /// [`Viewport::merge_at`].
    #[must_use]
    pub fn merge_at(&self, row: u32, col: u32) -> Option<&Merged> {
        self.parts.iter().find_map(|part| part.merge_at(row, col))
    }

    /// [`Viewport::checkbox`].
    #[must_use]
    pub fn checkbox(&self, row: u32, col: u32) -> Option<bool> {
        self.parts.iter().find_map(|part| part.checkbox(row, col))
    }

    /// [`Viewport::bar`].
    #[must_use]
    pub fn bar(&self, row: u32, col: u32) -> Option<&bar::Drawn> {
        self.part(row, col)?.bar(row, col)
    }

    /// [`Viewport::comment`].
    #[must_use]
    pub fn comment(&self, row: u32, col: u32) -> Option<&Comment> {
        self.parts.iter().find_map(|part| part.comment(row, col))
    }

    /// [`Viewport::links`].
    #[must_use]
    pub fn links(&self, row: u32, col: u32) -> &[Hyperlink] {
        (self.parts.iter())
            .map(|part| part.links(row, col))
            .find(|links| !links.is_empty())
            .unwrap_or_default()
    }

    /// [`Viewport::comment_marks`]; a merge meeting several of the rectangles comes once for each.
    pub fn comment_marks(&self) -> impl Iterator<Item = (Pos, Option<&Merged>)> {
        self.parts.iter().flat_map(Viewport::comment_marks)
    }

    /// [`Viewport::misspelt`].
    #[must_use]
    pub fn misspelt(&self, row: u32, col: u32) -> &[Range<usize>] {
        self.parts
            .iter()
            .map(|part| part.misspelt(row, col))
            .find(|ranges| !ranges.is_empty())
            .unwrap_or_default()
    }

    /// [`Viewport::findings`].
    #[must_use]
    pub fn findings(&self, row: u32, col: u32) -> &[lint::Finding] {
        self.part(row, col)
            .map_or(&[], |part| part.findings(row, col))
    }

    /// [`Viewport::covered`].
    #[must_use]
    pub fn covered(&self, row: u32, col: u32) -> bool {
        self.merge_at(row, col)
            .is_some_and(|m| m.anchor != Pos::new(row, col))
    }
}

/// [`App::undo_offer`]: what a destructive edit did, as a message with *Undo* says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoOffer {
    pub said: String,
    /// The document's version the edit made, which tells two offers saying the same apart.
    version: u64,
}

/// What the ends of a sheet's data bars stand for, one for each bar ([`bar::DataBar::measured`]).
type BarEnds = Arc<[Option<(f64, f64)>]>;

/// What an [`App::mutate`] closure returns, as its `Err`, when it changed nothing.
struct Unchanged;

#[derive(Default)]
struct State {
    doc: Document,
    undo: Vec<Action>,
    redo: Vec<Action>,
    /// Where the last undo or redo landed, with the [`State::version`] it made ([`App::touched`]).
    touched: Option<(u64, Footprint)>,
    /// What the last destructive edit did, with the [`State::version`] it made ([`App::undo_offer`]).
    offer: Option<UndoOffer>,
    /// Another reading of the last entry, where it is, and the [`State::version`] it made
    /// ([`App::entry_offer`]).
    reread: Option<(u64, usize, Pos, Offer)>,
    /// Bumped by every [`App::mutate`], so work done under a read lock can tell the document moved
    /// before it writes.
    version: u64,
    /// [`App::defer_recalc`]: `RecalcMode::Document` records that a recalculation is owed
    /// instead of doing it.
    defer_recalc: bool,
    /// A recalculation was deferred and nobody has done it yet ([`App::take_recalc_owed`]).
    recalc_owed: bool,
    /// The recalculation being done in turns ([`App::recalc_in_turns`]).
    turns: Option<app::turns::Turns>,
    /// [`App::show_fit`]'s, per sheet, with the [`model::Edits::tracks`] it was shown at.
    shown_fits: std::collections::BTreeMap<usize, (fit::Plan, u64)>,
}

/// The application. Shells hold an `Arc<App>` and call these methods; every method takes `&self`
/// and the lock lives inside. Editing, history, the document and reading it are below; charts,
/// names, formatting, a sheet's structure and spelling are in `app/`.
#[derive(Default)]
pub struct App {
    state: RwLock<State>,
    observer: RwLock<Option<Arc<dyn Observer>>>,
    /// The reference index ([`graph::RefIndex`]), built on first use and dropped as the analysis
    /// is, which shares it; locked before it.
    refs: RwLock<Option<Arc<graph::RefIndex>>>,
    /// `doc/view-modes.md`'s document-wide analysis, computed on first use and dropped in
    /// [`App::mutate`], the one place a document changes. Its own lock, so a read can fill it
    /// without the write lock; the order is always state, then analysis.
    analysis: RwLock<Option<Arc<view::Analysis>>>,
    /// [`lint::marks`], cached and dropped as the analysis is; locked after it.
    marks: RwLock<Option<Arc<lint::Marks>>>,
    /// What the ends of each sheet's data bars stand for, cached and dropped as the analysis is: a
    /// bar's range is read whole, and every frame of a long column asks.
    bar_ends: RwLock<std::collections::HashMap<usize, BarEnds>>,
    /// The dictionary spelling is checked against ([`App::set_lexicon`]) — beside the document
    /// rather than in it, since it is never written (`doc/spelling.md`, decision 5). Locked after
    /// `state`.
    lexicon: RwLock<Option<Arc<dyn spell::Lexicon>>>,
    /// Whether saving scrubs names, times and machine settings ([`App::set_anonymous`]).
    anonymous: std::sync::atomic::AtomicBool,
}

impl App {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_observer(&self, observer: Arc<dyn Observer>) {
        *self.observer.write().unwrap() = Some(observer);
    }

    /// Mutate, then notify with the write lock released: an observer calls straight back in to
    /// re-read (`an_observer_may_read_the_app_without_deadlocking`). `Err` from `f` means it left
    /// the state as it was, so nothing is bumped, dropped or notified; `Ok` is a change.
    fn mutate<T, E>(
        &self,
        f: impl FnOnce(&mut State) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.finish_recalc();
        let result = {
            let mut state = self.state.write().unwrap();
            let result = f(&mut state);
            if result.is_ok() {
                state.version += 1;
                // Under the write lock, so no reader of the new document is handed the old one's.
                *self.refs.write().unwrap() = None;
                *self.analysis.write().unwrap() = None;
                *self.marks.write().unwrap() = None;
                self.bar_ends.write().unwrap().clear();
            }
            result
        };
        if result.is_ok() {
            self.notify();
        }
        result
    }

    fn notify(&self) {
        // Clone the Arc out and drop the lock before calling, for the same reason.
        let observer = self.observer.read().unwrap().clone();
        if let Some(observer) = observer {
            observer.changed();
        }
    }

    // --- editing ---

    pub fn set_cell(&self, sheet: usize, pos: Pos, value: impl Into<CellValue>) -> Result<()> {
        let value = value.into();
        self.mutate(|state| {
            let edit = Action::SetCell { sheet, pos, value };
            whole_arrays(&state.doc, std::slice::from_ref(&edit))?;
            let inverse = state.doc.apply(edit).ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    /// Set a formula and its cached value together (`doc/ods-format.md` §4): a formula saved
    /// without a value renders blank in LibreOffice.
    pub fn set_formula(&self, sheet: usize, pos: Pos, formula: &str) -> Result<()> {
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let value = formula::eval::to_cell(
                formula::eval::Engine::new(&state.doc)
                    .eval(formula, formula::eval::Address::new(sheet, pos)),
            );
            let edit = Action::SetFormula {
                sheet,
                pos,
                formula: Some(formula.to_owned()),
                value,
            };
            whole_arrays(&state.doc, std::slice::from_ref(&edit))?;
            let inverse = state.doc.apply(edit).ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    /// What pressing Enter means — the typing rule. A leading `=` is a formula in canonical syntax
    /// (a shell converts display form first, [`formula::display::from_display`]), a leading `'`
    /// forces text, an empty string clears the cell, and anything else is a number, a logical or
    /// text. One [`Action`], so typing a number over a formula removes the formula.
    ///
    /// With [`RecalcMode::Document`] the dependents are recalculated in the same undo entry —
    /// unless that would spoil a cell (a cached value this build cannot reproduce, not an error the
    /// edit itself brings): then the edit
    /// commits, the recalculation is skipped, and [`EnterOutcome::recalc`] says so.
    ///
    /// What the cell's rule does not accept is [`Error::NotAccepted`], or goes in with
    /// [`EnterOutcome::objection`] where the rule only warns ([`validation`]). Emptying a cell is
    /// never refused, and nothing but this asks: a paste, a fill and an import go in as they are.
    pub fn enter(
        &self,
        sheet: usize,
        pos: Pos,
        input: &str,
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        let outcome = self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            check_formula(&state.doc, input)?;
            let at = formula::eval::Address::new(sheet, pos);
            let formula = input.starts_with('=').then_some(input);
            let value = formula.and_then(|f| recalc::preview(&mut state.doc, at, f));
            let (kind, edits, reading) = match value {
                Some(value) => {
                    let formula = formula.map(str::to_owned);
                    let edit = Action::SetFormula {
                        sheet,
                        pos,
                        formula,
                        value,
                    };
                    (Entered::Formula, vec![edit], None)
                }
                None => typed_edits(&state.doc, sheet, pos, input, None),
            };
            let objection = match objection(&state.doc, sheet, pos, kind, &edits) {
                Some((validation::Severity::Stop, why)) => return Err(Error::NotAccepted(why)),
                other => other.map(|(_, why)| why),
            };
            let recalc = commit(state, sheet, edits, recalc)?;
            Ok(EnterOutcome {
                kind,
                cells: 1,
                recalc,
                readings: usize::from(reading.is_some()),
                reading,
                objection,
            })
        })?;
        if let Some(offer) = outcome.reading.as_ref().and_then(Reading::offer) {
            let mut state = self.state.write().unwrap();
            state.reread = Some((state.version, sheet, pos, offer));
        }
        Ok(outcome)
    }

    /// Fill a rectangle from `anchor`, one row per row — the core half of a paste. Every cell goes
    /// through [`App::enter`]'s rule, and the whole paste and its recalculation are one undo step.
    /// Ragged rows are fine. Bounded by [`MAX_EDITED_CELLS`].
    pub fn enter_range(
        &self,
        sheet: usize,
        anchor: Pos,
        rows: &[Vec<String>],
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0) as u32;
        let last = Pos::new(
            anchor.row + rows.len().saturating_sub(1) as u32,
            anchor.col + width.saturating_sub(1),
        );
        // For the size check only; the cells themselves come from `rows`.
        let _bounded = Self::rectangle(anchor, last)?;
        let lines: Vec<u32> = (anchor.row..=last.row).collect();
        self.enter_on(sheet, &lines, anchor.col, rows, recalc)
    }

    /// [`App::enter_range`], each of `rows` on its own of `lines`.
    fn enter_on(
        &self,
        sheet: usize,
        lines: &[u32],
        first_col: u32,
        rows: &[Vec<String>],
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let mut kind = Entered::Cleared;
            let mut edits = Vec::new();
            let (mut reading, mut readings) = (None, 0);
            let orders = day::Order::of_columns(rows);
            for (r, (row, line)) in rows.iter().zip(lines).enumerate() {
                for (c, input) in row.iter().enumerate() {
                    let pos = Pos::new(*line, first_col + c as u32);
                    check_formula(&state.doc, input)
                        .map_err(|e| Error::Formula(format!("{}: {e}", a1::format(None, pos))))?;
                    let (this, edit, read) = typed_edits(&state.doc, sheet, pos, input, orders[c]);
                    if (r, c) == (0, 0) {
                        kind = this;
                    }
                    if read.is_some() {
                        readings += 1;
                        reading = reading.or(read);
                    }
                    edits.extend(edit);
                }
            }
            let cells = rows.iter().map(Vec::len).sum();
            let recalc = commit(state, sheet, edits, recalc)?;
            Ok(EnterOutcome {
                kind,
                cells,
                recalc,
                reading,
                readings,
                objection: None,
            })
        })
    }

    /// Read a CSV or TSV file into the sheet, starting at `anchor`: a paste with a parser in
    /// front. [`csv::parse`] cuts the fields, [`csv::input`] says what a person would have typed
    /// to mean each one, and the typing rule decides the rest.
    ///
    /// [`csv::Import::dates`] formats the target cells as dates first, because the typing rule
    /// reads an ISO date only into a cell formatted as one; then the fields are read, and both
    /// passes are one undo entry. Bounded by [`MAX_EDITED_CELLS`] like any paste; bulk data
    /// wants a generator.
    pub fn import_csv(
        &self,
        sheet: usize,
        anchor: Pos,
        text: &str,
        options: &csv::Import,
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        let fields = csv::parse(text, &options.dialect);
        let width = fields.iter().map(Vec::len).max().unwrap_or(0) as u32;
        let last = Pos::new(
            anchor.row + fields.len().saturating_sub(1) as u32,
            anchor.col + width.saturating_sub(1),
        );
        // For the size check only, exactly as `enter_range` does it.
        let _bounded = Self::rectangle(anchor, last)?;
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let at =
                |row: usize, col: usize| Pos::new(anchor.row + row as u32, anchor.col + col as u32);

            // Asked before anything is applied: a refusal leaves the document as it was.
            let cleared: Vec<Action> = (fields.iter().enumerate())
                .flat_map(|(row, line)| (0..line.len()).map(move |col| at(row, col)))
                .map(|pos| Action::SetCell {
                    sheet,
                    pos,
                    value: CellValue::Empty,
                })
                .collect();
            whole_arrays(&state.doc, &cleared)?;

            // Pass one: the formats date and duration fields need, applied now, since `typed`
            // reads the document rather than the batch. `--text` outranks it.
            let mut inverses = Vec::new();
            if !options.text {
                let null_date = state.doc.null_date;
                let formats: Vec<Action> = fields
                    .iter()
                    .enumerate()
                    .flat_map(|(row, line)| {
                        line.iter().enumerate().filter_map(move |(col, field)| {
                            let format = options
                                .dates
                                .then(|| csv::dated(field, null_date))
                                .flatten()
                                .or_else(|| {
                                    csv::lasting(field, options).map(|_| duration::format())
                                })?;
                            Some(Action::SetFormat {
                                sheet,
                                pos: at(row, col),
                                format: Some(Arc::new(format)),
                            })
                        })
                    })
                    .collect();
                if !formats.is_empty() {
                    inverses.push(
                        state
                            .doc
                            .apply(Action::Batch(formats))
                            .ok_or(Error::NoSuchSheet(sheet))?,
                    );
                }
            }

            // Pass two: the values, through the rule a keystroke uses.
            let mut kind = Entered::Cleared;
            let (mut reading, mut readings) = (None, 0);
            let mut edits = Vec::new();
            for (row, line) in fields.iter().enumerate() {
                for (col, field) in line.iter().enumerate() {
                    let pos = at(row, col);
                    // `csv::input` spells a number the ISO way, whatever the file or the
                    // document spell one, so it is read the ISO way too.
                    let (this, edit, read) = typed_in(
                        &state.doc,
                        sheet,
                        pos,
                        &csv::input(field, options),
                        None,
                        true,
                    );
                    if (row, col) == (0, 0) {
                        kind = this;
                    }
                    if let Some(long @ Reading::TooLong { .. }) = read {
                        readings += 1;
                        reading.get_or_insert(long);
                    }
                    edits.push(edit);
                }
            }
            let cells = edits.len();
            let recalc = commit_after(state, sheet, inverses, edits, recalc)?;
            Ok(EnterOutcome {
                kind,
                cells,
                recalc,
                reading,
                readings,
                objection: None,
            })
        })
    }

    /// Write a rectangle out as CSV or TSV: what each cell shows, so a date leaves as a date — the
    /// format is the only place a document says which a number is. [`csv::Export::formulas`]
    /// writes formulas instead, in display form. Hands back text, not cells (rule 1).
    pub fn export_csv(
        &self,
        sheet: usize,
        start: Pos,
        end: Pos,
        options: &csv::Export,
    ) -> Result<String> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        let mut rows = Vec::with_capacity((end.row.saturating_sub(start.row) + 1) as usize);
        for row in start.row..=end.row {
            let mut fields = Vec::with_capacity((end.col.saturating_sub(start.col) + 1) as usize);
            for col in start.col..=end.col {
                let pos = Pos::new(row, col);
                let formula = options.formulas.then(|| s.formula(pos)).flatten();
                fields.push(match formula {
                    // A formula that will not parse goes out as stored.
                    Some(formula) => {
                        formula::display::to_display(formula).unwrap_or_else(|_| formula.to_owned())
                    }
                    None => render_in(s, pos, state.doc.null_date, state.doc.locale.as_ref()),
                });
            }
            rows.push(fields);
        }
        Ok(csv::write(&rows, options))
    }

    /// Replicate `source` across a rectangle, as a drag handle or Ctrl+D/Ctrl+R does: relative
    /// references shift by each target's offset ([`formula::shift`]), absolute ones do not, and a
    /// plain value is copied. One undo step, bounded by [`MAX_EDITED_CELLS`].
    pub fn fill(
        &self,
        sheet: usize,
        source: Pos,
        start: Pos,
        end: Pos,
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        let targets = Self::rectangle(start, end)?.collect();
        self.fill_into(sheet, &[(source, targets)], recalc)
    }

    /// [`App::fill`] from each source into its own cells, as one undo step.
    fn fill_into(
        &self,
        sheet: usize,
        fills: &[(Pos, Vec<Pos>)],
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let mut first = None;
            let mut edits = Vec::new();
            for (source, targets) in fills {
                let (formula, held) = (s.formula(*source), s.get(*source));
                // A formula that will not parse is copied verbatim.
                let parsed = formula.and_then(|f| formula::parse::parse(f).ok());
                for pos in targets.iter().copied() {
                    let formula = match &parsed {
                        Some(expr) => {
                            let shifted = formula::shift::shift(
                                expr,
                                i64::from(pos.row) - i64::from(source.row),
                                i64::from(pos.col) - i64::from(source.col),
                            );
                            Some(format!("={shifted}"))
                        }
                        None => formula.map(str::to_owned),
                    };
                    let (kind, value) = match &formula {
                        Some(text) => (
                            Entered::Formula,
                            formula::eval::to_cell(
                                formula::eval::Engine::new(&state.doc)
                                    .eval(text, formula::eval::Address::new(sheet, pos)),
                            ),
                        ),
                        None => (entered_kind(&held), held.clone()),
                    };
                    first.get_or_insert(kind);
                    edits.push(Action::SetFormula {
                        sheet,
                        pos,
                        formula,
                        value,
                    });
                }
            }
            let cells = edits.len();
            let recalc = commit(state, sheet, edits, recalc)?;
            Ok(EnterOutcome {
                kind: first.unwrap_or(Entered::Cleared),
                cells,
                recalc,
                reading: None,
                readings: 0,
                objection: None,
            })
        })
    }

    /// Whether [`App::enter`] would take `formula` as typed: `Err` says why not, as entering it
    /// would.
    pub fn check_formula(&self, formula: &str) -> Result<()> {
        check_formula(&self.state.read().unwrap().doc, formula)
    }

    /// What a formula would evaluate to, without storing anything: a read lock only, no observer
    /// notified and no undo entry, so a live result or a status-bar sum can be recomputed while
    /// someone types.
    pub fn preview(&self, sheet: usize, pos: Pos, formula: &str) -> Result<CellValue> {
        let state = self.state.read().unwrap();
        if state.doc.sheet(sheet).is_none() {
            return Err(Error::NoSuchSheet(sheet));
        }
        Ok(formula::eval::to_cell(
            formula::eval::Engine::new(&state.doc)
                .eval(formula, formula::eval::Address::new(sheet, pos)),
        ))
    }

    /// A formula taken apart: every sub-expression of `formula` (display syntax, `=` optional) and
    /// what it comes to at `pos`, nothing stored (`doc/formula-workbench.md` §3.2).
    /// [`App::preview`]'s guarantees, as the workbench asks on every keystroke.
    ///
    /// `overlay` holds cells that read differently for this trace only ([`App::overlay`] builds
    /// one); `&Overlay::default()` traces the document as it is.
    pub fn trace(
        &self,
        sheet: usize,
        pos: Pos,
        formula: &str,
        overlay: &formula::trace::Overlay,
    ) -> Result<formula::trace::Trace> {
        let state = self.state.read().unwrap();
        if state.doc.sheet(sheet).is_none() {
            return Err(Error::NoSuchSheet(sheet));
        }
        formula::trace::trace(&state.doc, sheet, pos, formula, overlay)
            .map_err(|e| Error::Formula(e.to_string()))
    }

    /// An [`formula::trace::Overlay`] from what a person typed for each cell, each read by
    /// [`App::enter`]'s rule for that cell. A formula is evaluated to its value. Nothing is
    /// stored.
    pub fn overlay(&self, entries: &[(usize, Pos, &str)]) -> Result<formula::trace::Overlay> {
        let state = self.state.read().unwrap();
        let mut overlay = formula::trace::Overlay::default();
        for &(sheet, pos, input) in entries {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            check_formula(&state.doc, input)?;
            let Action::SetFormula { value, .. } = typed(&state.doc, sheet, pos, input).1 else {
                unreachable!("the typing rule only ever sets a cell");
            };
            overlay.set(sheet, pos, formula::eval::from_cell(value));
        }
        Ok(overlay)
    }

    /// Empty every cell in a rectangle, formulas included, as one undo step bounded by
    /// [`MAX_EDITED_CELLS`]; already empty cells are left out. Returns how many were not
    /// already empty.
    pub fn clear_range(&self, sheet: usize, start: Pos, end: Pos) -> Result<usize> {
        self.clear_but(sheet, start, end, &[])
    }

    /// [`App::clear_range`], leaving the rows of `but` as they are.
    fn clear_but(&self, sheet: usize, start: Pos, end: Pos, but: &[u32]) -> Result<usize> {
        let cells = Self::rectangle_but(start, end, but)?;
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let updates = cells
                .filter(|pos| {
                    state
                        .doc
                        .sheet(sheet)
                        .is_some_and(|s| !s.get(*pos).is_empty() || s.formula(*pos).is_some())
                })
                .map(|pos| Action::SetFormula {
                    sheet,
                    pos,
                    formula: None,
                    value: CellValue::Empty,
                })
                .collect::<Vec<_>>();
            // An array formula wholly inside goes with its cells.
            let (first, span) = Span::between(start, end);
            let last = span.end(first);
            let arrays = state.doc.sheets[sheet]
                .matrices_within(first, last)
                .into_iter()
                .filter(|(anchor, span)| {
                    let end = span.end(*anchor);
                    anchor.row >= first.row
                        && anchor.col >= first.col
                        && end.row <= last.row
                        && end.col <= last.col
                        && !(anchor.row..=end.row).any(|row| but.binary_search(&row).is_ok())
                })
                .map(|(anchor, _)| Action::SetMatrix {
                    sheet,
                    anchor,
                    span: None,
                });
            let updates = updates.into_iter().chain(arrays).collect();
            self::apply_batch(state, sheet, updates)
        })
    }

    /// Drop a cell's formula, keeping the value it last computed.
    pub fn clear_formula(&self, sheet: usize, pos: Pos) -> Result<()> {
        self.mutate(|state| {
            let value = state
                .doc
                .sheet(sheet)
                .ok_or(Error::NoSuchSheet(sheet))?
                .get(pos);
            let edit = Action::SetFormula {
                sheet,
                pos,
                formula: None,
                value,
            };
            whole_arrays(&state.doc, std::slice::from_ref(&edit))?;
            let inverse = state.doc.apply(edit).ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    // --- find and replace ---

    /// Every cell a [`find::Search`] matches, in reading order — sheet by sheet, row by row —
    /// searching each cell's [`App::input_text`] within its sheet's used extent.
    pub fn find(&self, search: &find::Search) -> Result<Vec<find::Hit>> {
        let state = self.state.read().unwrap();
        hits(&state.doc, search)
    }

    /// Replace every occurrence [`App::find`] would report, as one undo step. Each rewritten cell
    /// goes back through the typing rule: a formula stays a formula, a date cell reads its ISO
    /// spelling, and `12` replaced into `123` is a number. A cell whose result is a formula that
    /// will not parse is left alone and listed in [`find::Replaced::refused`]. Bounded by
    /// [`MAX_EDITED_CELLS`] changed cells; with [`RecalcMode::Document`] the recalculation
    /// lands in the same entry.
    pub fn replace(
        &self,
        search: &find::Search,
        with: &str,
        recalc: RecalcMode,
    ) -> Result<find::Replaced> {
        self.mutate(|state| {
            let mut refused = Vec::new();
            let mut edits = Vec::new();
            let mut cells = 0usize;
            for hit in hits(&state.doc, search)? {
                let Some(input) = search.replaced(&hit.text, with) else {
                    continue;
                };
                let input = match formula::display::to_input(&input) {
                    Ok(input) => input,
                    Err(e) => {
                        refused.push((hit, e.to_string()));
                        continue;
                    }
                };
                edits.extend(typed_edits(&state.doc, hit.sheet, hit.pos, &input, None).1);
                cells += 1;
            }
            at_most(cells as u64, MAX_EDITED_CELLS)?;
            let recalc = match cells {
                0 => None,
                _ => commit(state, search.sheet.unwrap_or(0), edits, recalc)?,
            };
            Ok(find::Replaced {
                cells,
                refused,
                recalc,
            })
        })
    }

    // --- sheets ---
    //
    // Adding or removing a sheet shifts every later index; the undo stack survives because it is
    // strictly ordered (`Document::apply`).

    /// The name a new sheet is offered: the first `SheetN` no sheet has, compared without regard
    /// to case.
    pub fn fresh_sheet_name(&self) -> String {
        let taken: Vec<String> = (0..self.sheet_count())
            .filter_map(|i| self.sheet_name(i).ok())
            .collect();
        (1..=u32::MAX)
            .map(|n| format!("Sheet{n}"))
            .find(|name| !taken.iter().any(|t| t.eq_ignore_ascii_case(name)))
            .expect("there is always a free number")
    }

    /// Append an empty sheet, returning its index.
    pub fn add_sheet(&self, name: &str) -> Result<usize> {
        self.mutate(|state| {
            check_sheet_name(&state.doc, name, None)?;
            let index = state.doc.sheets.len();
            let inverse = state
                .doc
                .apply(Action::InsertSheet {
                    index,
                    sheet: Box::new(Sheet::new(name)),
                })
                .expect("appending is always in range");
            state.undo.push(inverse);
            state.redo.clear();
            Ok(index)
        })
    }

    /// Rename a sheet, and every formula, named expression and chart range that names it, as one
    /// undo step (`doc/dsl.md` §6.5). Returns how many references were rewritten.
    ///
    /// The rewrite is an AST substitution ([`formula::rename`]), never a textual one. A formula
    /// that will not parse is left as it was and not counted; `grind sheet lint`'s
    /// `unreadable-formula` finds it.
    pub fn rename_sheet(&self, sheet: usize, name: &str) -> Result<usize> {
        self.mutate(|state| {
            check_sheet_name(&state.doc, name, Some(sheet))?;
            let from = state
                .doc
                .sheet(sheet)
                .ok_or(Error::NoSuchSheet(sheet))?
                .name
                .clone();
            let mut actions = vec![Action::RenameSheet {
                index: sheet,
                name: name.to_owned(),
            }];
            actions.extend(references_renamed(&state.doc, &from, name));
            let rewritten = actions.len() - 1;
            let inverse = state
                .doc
                .apply(Action::Batch(actions))
                .ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(rewritten)
        })
    }

    /// Remove a sheet and everything on it; undo brings it back. The last sheet is refused. A range
    /// across sheets that ends on this one narrows to the next sheet inward; other formulas naming
    /// it are left as they are, and recalculate to `#REF!`.
    pub fn remove_sheet(&self, sheet: usize) -> Result<()> {
        self.mutate(|state| {
            if state.doc.sheets.len() <= 1 {
                return Err(Error::BadSheet(
                    tr!("a document needs a sheet; this is the last one").to_owned(),
                ));
            }
            let shown = state.doc.sheets.iter().filter(|s| !s.hidden()).count();
            if shown <= 1 && state.doc.sheet(sheet).is_some_and(|s| !s.hidden()) {
                return Err(Error::BadSheet(
                    tr!("a document has to show a sheet; this is the last one shown").to_owned(),
                ));
            }
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            // The sheet goes first, so the inverse's rewrites name sheets that exist before it
            // brings the sheet back: a batch is checked whole before it applies.
            let mut actions = vec![Action::RemoveSheet { index: sheet }];
            actions.extend(ranges_narrowed(&state.doc, sheet));
            let inverse = state
                .doc
                .apply(Action::Batch(actions))
                .ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    /// Move a sheet so it is at index `to`, one undo step. Formulas name sheets, so none is
    /// rewritten; a range across sheets covers whichever lie between its ends afterwards.
    pub fn move_sheet(&self, sheet: usize, to: usize) -> Result<()> {
        self.mutate(|state| {
            let count = state.doc.sheets.len();
            if sheet >= count {
                return Err(Error::NoSuchSheet(sheet));
            }
            if to >= count {
                return Err(Error::NoSuchSheet(to));
            }
            if sheet != to {
                let inverse = state
                    .doc
                    .apply(Action::MoveSheet { from: sheet, to })
                    .ok_or(Error::NoSuchSheet(sheet))?;
                state.undo.push(inverse);
                state.redo.clear();
            }
            Ok(())
        })
    }

    /// Hide a sheet or show it again, one undo step. The last sheet shown cannot be hidden: a
    /// window has to open on something, as in Excel and LibreOffice.
    pub fn set_sheet_hidden(&self, sheet: usize, hidden: bool) -> Result<()> {
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            if s.hidden() == hidden {
                return Ok(());
            }
            let shown = state.doc.sheets.iter().filter(|s| !s.hidden()).count();
            if hidden && shown <= 1 {
                return Err(Error::BadSheet(
                    tr!("a document has to show a sheet; this is the last one shown").to_owned(),
                ));
            }
            let inverse = state
                .doc
                .apply(Action::SetSheetHidden {
                    index: sheet,
                    hidden,
                })
                .ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    /// Freeze the first `rows` rows and `cols` columns of a sheet, so they stay put while the rest
    /// scrolls; `(0, 0)` unfreezes it. One undo step.
    pub fn set_frozen(&self, sheet: usize, rows: u32, cols: u32) -> Result<()> {
        if rows >= MAX_ROWS || cols >= MAX_COLS {
            return Err(Error::TooLarge {
                asked: u64::from(rows.max(cols)),
                limit: u64::from(MAX_COLS.min(MAX_ROWS)),
            });
        }
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            if s.frozen() == (rows, cols) {
                return Ok(());
            }
            let inverse = state
                .doc
                .apply(Action::SetFrozen { sheet, rows, cols })
                .ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    /// Print only these ranges of a sheet, each on pages of its own; none is the whole sheet. One
    /// undo step. Returns whether that is a change.
    pub fn set_print_ranges(&self, sheet: usize, ranges: Vec<(Pos, Pos)>) -> Result<bool> {
        self.change_print(sheet, |print| {
            // A sheet the file withholds prints once somebody asks for it.
            print.withheld = false;
            print.ranges = ranges;
        })
    }

    /// Print these rows, first to last, again on every page after theirs. One undo step. Returns
    /// whether that is a change.
    pub fn set_repeated_rows(&self, sheet: usize, rows: Option<(u32, u32)>) -> Result<bool> {
        self.change_print(sheet, |print| print.repeat_rows = rows)
    }

    /// [`App::set_repeated_rows`], for columns.
    pub fn set_repeated_cols(&self, sheet: usize, cols: Option<(u32, u32)>) -> Result<bool> {
        self.change_print(sheet, |print| print.repeat_cols = cols)
    }

    fn change_print(&self, sheet: usize, change: impl FnOnce(&mut print::Print)) -> Result<bool> {
        self.mutate(|state| {
            let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            let mut print = s.print().clone();
            change(&mut print);
            if print == *s.print() {
                return Ok(false);
            }
            let print = Box::new(print);
            let inverse = (state.doc)
                .apply(Action::SetPrint { sheet, print })
                .ok_or(Error::NoSuchSheet(sheet))?;
            state.undo.push(inverse);
            state.redo.clear();
            Ok(true)
        })
    }

    /// Every position in an inclusive rectangle, once its size has been checked.
    fn rectangle(start: Pos, end: Pos) -> Result<impl Iterator<Item = Pos> + use<>> {
        let rows = u64::from(end.row.saturating_sub(start.row)) + 1;
        let cols = u64::from(end.col.saturating_sub(start.col)) + 1;
        at_most(rows.saturating_mul(cols), MAX_EDITED_CELLS)?;
        Ok((start.row..=end.row)
            .flat_map(move |row| (start.col..=end.col).map(move |col| Pos::new(row, col))))
    }

    /// [`Self::rectangle`] without the rows of `but`, which are in order.
    fn rectangle_but(
        start: Pos,
        end: Pos,
        but: &[u32],
    ) -> Result<impl Iterator<Item = Pos> + use<'_>> {
        let cells = Self::rectangle(start, end)?;
        Ok(cells.filter(|pos| but.binary_search(&pos.row).is_err()))
    }

    /// Recalculate every formula in the document, storing the results as one undo step; only
    /// changed cells go in, so recalculating a current document leaves the history alone.
    ///
    /// [`Recalc::spoiled`] counts cached values replaced by an error — usually `#NAME?` for a
    /// function this build lacks. That is data loss, which a shell must be able to tell the user
    /// about.
    pub fn recalc(&self) -> Result<Recalc> {
        self.mutate(|state| {
            state.recalc_owed = false;
            let done = recalc::calculate(&state.doc, None, |_, _| {});
            let (changed, spoiled) = (done.differences.len(), done.errors().len());
            if let Some(inverse) = done.store(&mut state.doc, None) {
                state.undo.push(inverse);
                state.redo.clear();
            }
            Ok(Recalc { changed, spoiled })
        })
    }

    /// Make `RecalcMode::Document` owe a recalculation that would take long rather than perform it.
    /// A full one takes as long as the document is big — a minute for 600,000 formulas — and
    /// [`App::enter`] holds the write lock while it runs. A shell that cannot wait learns one is
    /// owed from [`App::take_recalc_owed`] and runs [`App::recalc_in_place`] off its UI thread.
    pub fn defer_recalc(&self, on: bool) {
        let mut state = self.state.write().unwrap();
        state.defer_recalc = on;
        if !on {
            state.recalc_owed = false;
        }
    }

    /// Whether a recalculation was deferred ([`App::defer_recalc`]) since the last one, clearing
    /// the answer.
    pub fn take_recalc_owed(&self) -> bool {
        std::mem::take(&mut self.state.write().unwrap().recalc_owed)
    }

    /// [`App::recalc`] computed under a read lock, so the document can still be read and drawn
    /// meanwhile, and written only if nothing changed in between. `progress` gets `(formulas done,
    /// formulas in all)`.
    ///
    /// `merge` adds the result to the top undo entry, so a deferred recalculation belongs to the
    /// edit that owed it; `force` writes even when it would spoil cached values, which an error the
    /// last edit itself brought does not. `Ok(None)` means
    /// the document changed meanwhile and nothing was written. The caller must not write to the
    /// document while this runs.
    pub fn recalc_in_place(
        &self,
        merge: bool,
        force: bool,
        progress: impl FnMut(usize, usize),
    ) -> Result<Option<Recalc>> {
        let (version, done, spoiled) = {
            let state = self.state.read().unwrap();
            // One asked for goes through every formula.
            let settled = state
                .doc
                .edits
                .settled
                .as_deref()
                .filter(|_| merge && !force);
            let due = settled.and_then(|settled| Some((settled, settled.due(&state.doc)?)));
            let due = due.as_ref().map(|(settled, due)| (*settled, due));
            let done = recalc::calculate(&state.doc, due, progress).reading(&state.doc);
            let spoiled = recalc::beyond_this_build(&state.doc, state.undo.last(), &done.errors());
            (state.version, done, spoiled)
        };
        Ok(self.store_recalc(version, done, spoiled, merge, force))
    }

    /// Write what was calculated from the document at `version`, unless it has changed since.
    fn store_recalc(
        &self,
        version: u64,
        done: recalc::Calculated,
        spoiled: usize,
        merge: bool,
        force: bool,
    ) -> Option<Recalc> {
        let written = self.mutate(|state| {
            if state.version != version {
                return Err(Unchanged);
            }
            state.recalc_owed = false;
            let changed = done.differences.len();
            let settled = state.doc.edits.settled.take().map(|settled| *settled);
            if (spoiled == 0 || force)
                && let Some(inverse) = done.store(&mut state.doc, settled)
            {
                match state.undo.pop() {
                    Some(edit) if merge => state.undo.push(Action::Batch(vec![inverse, edit])),
                    Some(edit) => {
                        state.undo.push(edit);
                        state.undo.push(inverse);
                    }
                    None => state.undo.push(inverse),
                }
                state.redo.clear();
            }
            Ok(Recalc { changed, spoiled })
        });
        written.ok()
    }

    /// How many formula cells hold a value that recalculating would change, and how many of those
    /// would break. Editing a cell a formula reads leaves the formula's cached value wrong, and
    /// ODF has no dirty bit, so a shell needs this to tell the user. The same walk [`App::recalc`]
    /// does, without writing; it costs a full recalculation. `spoiled` is as on [`Recalc`].
    pub fn stale(&self) -> Recalc {
        let state = self.state.read().unwrap();
        let done = recalc::calculate(&state.doc, None, |_, _| {});
        Recalc {
            changed: done.differences.len(),
            spoiled: done.errors().len(),
        }
    }

    /// Undo the last change. `false` if there was nothing to undo.
    pub fn undo(&self) -> bool {
        self.mutate(|state| {
            let Some(action) = state.undo.pop() else {
                return Err(Unchanged);
            };
            // The inverse of an inverse is the original, so this is also the redo entry.
            // An entry that no longer applies is dropped: the history changed, the document not.
            let footprint = action.footprint();
            Ok(match state.doc.apply(action) {
                Some(inverse) => {
                    state.touched = footprint.map(|f| (state.version + 1, f));
                    state.redo.push(inverse);
                    true
                }
                None => false,
            })
        })
        .unwrap_or(false)
    }

    /// Redo the last undone change. `false` if there was nothing to redo.
    pub fn redo(&self) -> bool {
        self.mutate(|state| {
            let Some(action) = state.redo.pop() else {
                return Err(Unchanged);
            };
            let footprint = action.footprint();
            Ok(match state.doc.apply(action) {
                Some(inverse) => {
                    state.touched = footprint.map(|f| (state.version + 1, f));
                    state.undo.push(inverse);
                    true
                }
                None => false,
            })
        })
        .unwrap_or(false)
    }

    /// The cells the last change touched, if that change was an undo or a redo — what a shell
    /// lights up so the user sees what came back.
    pub fn touched(&self) -> Option<Footprint> {
        let state = self.state.read().unwrap();
        state
            .touched
            .filter(|(version, _)| *version == state.version)
            .map(|(_, footprint)| footprint)
    }

    /// What the last change did, when it was one a user may regret — rows or columns deleted, a
    /// sort, a locale normalized, a fit — for a passing message that carries *Undo*. It stands
    /// until the next change; a shell says each one once, telling them apart by equality.
    pub fn undo_offer(&self) -> Option<UndoOffer> {
        let state = self.state.read().unwrap();
        state
            .offer
            .clone()
            .filter(|offer| offer.version == state.version)
    }

    /// Record [`App::undo_offer`] for the change just made.
    fn offer_undo(&self, said: String) {
        let mut state = self.state.write().unwrap();
        let version = state.version;
        state.offer = Some(UndoOffer { said, version });
    }

    /// The other thing the last entry may have been meant as, for a button beside
    /// [`EnterOutcome::note`]: a date with a year of two digits, a number too long to keep its
    /// digits. It stands until the next change.
    pub fn entry_offer(&self) -> Option<Offer> {
        let state = self.state.read().unwrap();
        let (version, _, _, offer) = state.reread.as_ref()?;
        (*version == state.version).then(|| offer.clone())
    }

    /// Enter [`App::entry_offer`] in the cell it is about; `None` when there is none.
    pub fn take_entry_offer(&self, recalc: RecalcMode) -> Option<Result<EnterOutcome>> {
        let offer = self.entry_offer()?;
        let (_, sheet, pos, _) = self.state.write().unwrap().reread.take()?;
        Some(self.enter(sheet, pos, &offer.input, recalc))
    }

    /// What [`App::undo`] would take back, as a menu names it after *Undo* — `Typing in B4`.
    pub fn undo_name(&self) -> Option<String> {
        self.state.read().unwrap().undo.last().map(|a| a.name(true))
    }

    /// What [`App::redo`] would bring back, as a menu names it after *Redo*.
    pub fn redo_name(&self) -> Option<String> {
        self.state
            .read()
            .unwrap()
            .redo
            .last()
            .map(|a| a.name(false))
    }

    pub fn can_undo(&self) -> bool {
        !self.state.read().unwrap().undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.state.read().unwrap().redo.is_empty()
    }

    // --- documents ---

    /// Replace the document. History is dropped: an undo would apply to a document that no longer
    /// exists.
    pub fn open_bytes(&self, name: &str, bytes: &[u8]) -> Result<()> {
        self.open_document(read_bytes(name, bytes)?)
    }

    /// Hold a document already read — [`read_bytes`] is the slow half and takes no `App`, so a
    /// shell can run it on a worker thread.
    pub fn open_document(&self, doc: Document) -> Result<()> {
        // The document that is going needs no recalculation.
        self.state.write().unwrap().turns = None;
        self.mutate(|state| {
            state.doc = doc;
            // Whoever had it may have changed it past `Document::apply`.
            state.doc.edits.settled = None;
            state.undo.clear();
            state.redo.clear();
            state.shown_fits.clear();
            Ok(())
        })
    }

    /// Whether the file this document was read from ended in the middle, so that this is only its
    /// beginning. A shell says so on opening it (`grind_open::cut_short`).
    pub fn is_cut_short(&self) -> bool {
        self.state.read().unwrap().doc.cut_short
    }

    pub fn open_file(&self, path: &Path) -> Result<()> {
        self.open_bytes(&path.display().to_string(), &std::fs::read(path)?)
    }

    /// Serialise the current document. The browser has no filesystem (rule 5), and saving is an
    /// operation, never a getter for the document.
    pub fn save_bytes(&self, form: Form) -> Result<Vec<u8>> {
        let bytes = write_bytes(&self.state.read().unwrap().doc, form)?;
        if form == Form::Projection || !self.anonymous.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(bytes);
        }
        let moment = grind_core::Moment::fixed(|name| std::env::var_os(name));
        Ok(grind_core::odf::scrub(&bytes, &moment)?)
    }

    /// Take the document as it is now, to be written out on another thread while this one is
    /// edited: what a recovery copy is made of, in the form it was read in, or a package where
    /// that is none or cannot hold it.
    /// `None` once a panic has left an edit half made.
    pub fn copy_to_write(&self) -> Option<impl FnOnce() -> Result<Vec<u8>> + Send + use<>> {
        let form = self.state.read().is_ok().then(|| self.source_form())?;
        let form = form.unwrap_or(Form::Package);
        let doc = self.state.read().ok()?.doc.clone();
        Some(move || write_bytes(&doc, form).or_else(|_| write_bytes(&doc, Form::Package)))
    }

    /// The form the document was read in, or `None` for one that was not read from a file.
    pub fn source_form(&self) -> Option<Form> {
        let state = self.state.read().unwrap();
        match &state.doc.projection_source {
            Some(_) => Some(Form::Projection),
            None => state.doc.source.as_deref().map(|source| source.form),
        }
    }

    /// Save to `path`, in the form [`Form::for_saving`] says, `in_doubt` where neither the name
    /// nor a file already there does.
    pub fn save_file(&self, path: &Path, in_doubt: Form) -> Result<()> {
        grind_core::atomic::write(path, &self.save_bytes(Form::for_saving(path, in_doubt))?)?;
        Ok(())
    }

    /// What the document says about itself (`office:meta`): the file it was read from, with the
    /// properties [`App::set_meta`] set since.
    pub fn meta(&self) -> grind_core::odf::Meta {
        meta_of(&self.state.read().unwrap().doc)
    }

    /// Set some of the document's properties, as one undo step; every save writes them. Fields
    /// `changes` leaves `None` keep what they say, and changes that change nothing do nothing.
    pub fn set_meta(&self, changes: &grind_core::odf::MetaChanges) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        self.mutate(|state| {
            let meta = state.doc.meta.then(changes);
            let inverse = state
                .doc
                .apply(Action::SetMeta { meta })
                .expect("a document-level action names no sheet");
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    /// Save with no name, no time and no machine's settings in the file, whatever it carried
    /// (`grind_core::odf::scrub`); off until set.
    pub fn set_anonymous(&self, on: bool) {
        self.anonymous
            .store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// The document as its projection — plain text, with the token and span maps beside it
    /// (`doc/dsl.md` §3): what a `.grind` file holds and what every shell's source view shows.
    /// Whole-document, so a source view reads all of it. Nothing is written.
    pub fn project(&self) -> projection::Projection {
        projection::project(&self.state.read().unwrap().doc)
    }

    /// Where each address is in the projection this document was read from — the file as written,
    /// comments and alignment included — in file order; empty unless it was read from a `.grind`.
    /// What a language server hovers over. After an unsaved edit it still describes the file on
    /// disk.
    pub fn source_anchors(&self) -> Vec<grind_core::projection::Anchor> {
        self.state
            .read()
            .unwrap()
            .doc
            .projection_source
            .as_deref()
            .map_or_default(grind_core::projection::Source::anchors)
    }

    // --- reading ---

    /// Read a rectangle — the only way anything outside the crate reads cells, one cell being a
    /// 1×1 rectangle: `get_viewport_with(…, Overlays::NONE)`.
    pub fn get_viewport(
        &self,
        sheet: usize,
        rows: Range<u32>,
        cols: Range<u32>,
    ) -> Result<Viewport> {
        self.get_viewport_with(sheet, rows, cols, view::Overlays::NONE)
    }

    /// [`App::get_viewport_with`] for every pair of a `rows` range and a `cols` range at once —
    /// the frozen tracks of a sheet and the ones scrolled to ([`Viewports`]).
    pub fn get_viewports(
        &self,
        sheet: usize,
        rows: &[Range<u32>],
        cols: &[Range<u32>],
        overlays: view::Overlays,
    ) -> Result<Viewports> {
        let mut parts = Vec::with_capacity(rows.len() * cols.len());
        for rows in rows {
            for cols in cols {
                parts.push(self.get_viewport_with(sheet, rows.clone(), cols.clone(), overlays)?);
            }
        }
        Ok(Viewports { parts })
    }

    /// Read a rectangle with `doc/view-modes.md`'s derived overlays. Roles and name anchors need a
    /// document-wide analysis, built once per document state and cached, so a shell that draws
    /// neither does not pay. Nothing is written (`sheet/tests/view_modes.rs` asserts it on the
    /// bytes). More than [`MAX_VIEWPORT_CELLS`] is [`Error::TooLarge`], checked before anything is
    /// allocated; an inverted range is empty.
    pub fn get_viewport_with(
        &self,
        sheet: usize,
        rows: Range<u32>,
        cols: Range<u32>,
        overlays: view::Overlays,
    ) -> Result<Viewport> {
        self.read_viewport(sheet, rows, cols, overlays, true)
    }

    /// [`App::get_viewport`] with no misspellings marked: for a caller that measures many cells
    /// rather than drawing them, which would otherwise check the spelling of every word in them.
    pub fn get_viewport_to_measure(
        &self,
        sheet: usize,
        rows: Range<u32>,
        cols: Range<u32>,
    ) -> Result<Viewport> {
        self.read_viewport(sheet, rows, cols, view::Overlays::NONE, false)
    }

    fn read_viewport(
        &self,
        sheet: usize,
        rows: Range<u32>,
        cols: Range<u32>,
        overlays: view::Overlays,
        spelling: bool,
    ) -> Result<Viewport> {
        // An inverted range is a caller bug, not a panic: normalise it to empty.
        let rows = rows.start..rows.end.max(rows.start);
        let cols = cols.start..cols.end.max(cols.start);
        // Both spans fit in 32 bits, so the product cannot overflow 64.
        let asked = u64::from(rows.end - rows.start) * u64::from(cols.end - cols.start);
        at_most(asked, MAX_VIEWPORT_CELLS)?;
        // Not truncating: `MAX_VIEWPORT_CELLS` fits in a 32-bit `usize`.
        let size = asked as usize;
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        let mut cells = Vec::with_capacity(size);
        let mut texts = Vec::with_capacity(size);
        let mut styles = Vec::with_capacity(size);
        let mut general = Vec::with_capacity(size);
        let analysis = overlays.any().then(|| self.analysis(&state.doc));
        let mut roles = overlays.roles.then(|| Vec::with_capacity(size));
        // Conditional formats are evaluated here, against what the cells show, so no shell
        // evaluates a rule (`doc/conditional-format.md` §2).
        let mut engine =
            (!s.rules().is_empty()).then(|| formula::eval::Engine::over_cached(&state.doc));
        let bar_ends = self.bar_ends(&state.doc, sheet);
        let bar = |pos: Pos| {
            let (bar, ends) = (s.bars().iter().zip(&*bar_ends)).find(|(bar, _)| bar.covers(pos))?;
            bar.drawn(&s.get(pos), (*ends)?)
        };
        let mut bars = Vec::new();
        let default_pt = default_font_pt(&state.doc);
        let mut look = |pos: Pos| -> Option<style::CellStyle> {
            let own = s.style(pos);
            let applied = engine
                .as_mut()
                .and_then(|engine| rule::applied(&state.doc, engine, sheet, pos));
            let mut look = match applied {
                Some(rule) => Some(rule.over(own)),
                None => own.cloned(),
            };
            // ponytail: a cell with a link on part of its text is drawn as one altogether, since
            // a cell's text has one look; one per run would be every shell's text drawing.
            if !s.links_at(pos).is_empty() {
                let look = look.get_or_insert_with(Default::default);
                (look.color).get_or_insert_with(|| view::LINK_INK.to_owned());
                (look.underline).get_or_insert_with(|| "solid".to_owned());
            }
            // A number format's own colour (a red negative's red) is drawn over the cell's
            // (`doc/ods-format.md` §5.2).
            if let Some(color) = s.format(pos).and_then(|f| f.color_of(&s.get(pos))) {
                look.get_or_insert_with(Default::default).color = Some(color.to_owned());
            }
            // A shell sets a cell naming no size in its own font, and a size relative to 10pt
            // in it (`look::font_scale`), so a document whose default is not 10pt has its sizes
            // handed out relative to its own default (`doc/ods-format.md` §5.2).
            if default_pt != look::DEFAULT_FONT_PT
                && let Some(style) = look.as_mut()
                && let Some(scale) = look::font_scale(style.font_size.as_deref())
            {
                style.font_size = Some(format!(
                    "{}pt",
                    scale * look::DEFAULT_FONT_PT * look::DEFAULT_FONT_PT / default_pt
                ));
            }
            look
        };
        for row in rows.clone() {
            for col in cols.clone() {
                let pos = Pos::new(row, col);
                let value = s.get(pos);
                texts.push(render_in(
                    s,
                    pos,
                    state.doc.null_date,
                    state.doc.locale.as_ref(),
                ));
                bars.extend(bar(pos).map(|bar| (pos, bar)));
                styles.push(look(pos));
                general.push(
                    matches!(value, CellValue::Number(_))
                        && s.format(pos).is_none()
                        && s.kind(pos).is_none(),
                );
                cells.push(value);
                if let Some(roles) = roles.as_mut() {
                    let at = formula::eval::Address::new(sheet, pos);
                    roles.push(analysis.as_ref().expect("requested").role(s, at));
                }
            }
        }
        let names = match (overlays.names, &analysis) {
            (true, Some(analysis)) => analysis
                .anchors_in(sheet, rows.clone(), cols.clone())
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        let merges = if rows.is_empty() || cols.is_empty() {
            Vec::new()
        } else {
            let (first, last) = (
                Pos::new(rows.start, cols.start),
                Pos::new(rows.end - 1, cols.end - 1),
            );
            s.merges_within(first, last)
                .into_iter()
                .map(|(anchor, span)| Merged {
                    anchor,
                    end: span.end(anchor),
                    value: s.get(anchor),
                    text: render_in(s, anchor, state.doc.null_date, state.doc.locale.as_ref()),
                    bar: bar(anchor),
                    style: look(anchor),
                })
                .collect()
        };
        let checkboxes = s
            .checkboxes()
            .filter(|(pos, _)| rows.contains(&pos.row) && cols.contains(&pos.col))
            .map(|(pos, c)| (pos, checkbox_state(&state.doc, sheet, c)))
            .collect();
        let comments = s
            .comments()
            .filter(|(pos, _)| {
                rows.contains(&pos.row) && cols.contains(&pos.col)
                    || merges.iter().any(|m: &Merged| m.anchor == *pos)
            })
            .map(|(pos, c)| (pos, c.clone()))
            .collect();
        let links = s
            .links()
            .filter(|(pos, _)| {
                rows.contains(&pos.row) && cols.contains(&pos.col)
                    || merges.iter().any(|m: &Merged| m.anchor == *pos)
            })
            .map(|(pos, links)| (pos, links.to_vec()))
            .collect();
        // Cloned out, so the lexicon's lock is not held across the checking.
        let lexicon = spelling
            .then(|| self.lexicon.read().unwrap().clone())
            .flatten();
        let misspelt = match lexicon {
            None => Vec::new(),
            Some(lexicon) => {
                let anchors = merges.iter().map(|m: &Merged| m.anchor);
                let cells = rows
                    .clone()
                    .flat_map(|row| cols.clone().map(move |col| Pos::new(row, col)));
                cells
                    .chain(anchors)
                    .filter_map(|pos| {
                        let ranges = misspelt_shown(&state.doc, s, pos, lexicon.as_ref());
                        (!ranges.is_empty()).then_some((pos, ranges))
                    })
                    .collect()
            }
        };
        let findings = if overlays.findings {
            let marks = self.marks(&state.doc);
            marks
                .within(sheet, rows.clone(), cols.clone())
                .map(|(pos, found)| (pos, found.to_vec()))
                .collect()
        } else {
            Vec::new()
        };
        Ok(Viewport {
            rows,
            cols,
            cells,
            texts,
            styles,
            roles,
            names,
            merges,
            checkboxes,
            comments,
            links,
            general,
            locale: state.doc.locale.clone(),
            misspelt,
            findings,
            bars,
        })
    }

    /// [`bar::DataBar::measured`] of each of a sheet's data bars, measured if missing.
    fn bar_ends(&self, doc: &Document, sheet: usize) -> BarEnds {
        if let Some(ends) = self.bar_ends.read().unwrap().get(&sheet) {
            return ends.clone();
        }
        let bars = doc.sheet(sheet).map_or(&[][..], Sheet::bars);
        let mut engine = formula::eval::Engine::over_cached(doc);
        let ends: BarEnds = (bars.iter())
            .map(|bar| bar.measured(doc, &mut engine, sheet))
            .collect();
        (self.bar_ends.write().unwrap()).insert(sheet, ends.clone());
        ends
    }

    /// The document-wide analysis, built if missing. `doc` is passed in because every caller
    /// already holds the read lock.
    fn marks(&self, doc: &Document) -> Arc<lint::Marks> {
        if let Some(marks) = self.marks.read().unwrap().clone() {
            return marks;
        }
        let fresh = Arc::new(lint::marks(doc, &lint::Options::default()));
        *self.marks.write().unwrap() = Some(fresh.clone());
        fresh
    }

    fn analysis(&self, doc: &Document) -> Arc<view::Analysis> {
        if let Some(analysis) = self.analysis.read().unwrap().clone() {
            return analysis;
        }
        // Two threads may both build one; that duplicates a walk but cannot give a wrong answer,
        // and beats holding a write lock across the build.
        let fresh = Arc::new(view::Analysis::with_refs(doc, self.refs(doc)));
        *self.analysis.write().unwrap() = Some(fresh.clone());
        fresh
    }

    /// The reference index, built if missing, as [`App::analysis`] is.
    fn refs(&self, doc: &Document) -> Arc<graph::RefIndex> {
        if let Some(refs) = self.refs.read().unwrap().clone() {
            return refs;
        }
        let fresh = Arc::new(graph::RefIndex::build(doc));
        *self.refs.write().unwrap() = Some(fresh.clone());
        fresh
    }

    pub fn sheet_count(&self) -> usize {
        self.state.read().unwrap().doc.sheets.len()
    }

    pub fn sheet_name(&self, sheet: usize) -> Result<String> {
        let state = self.state.read().unwrap();
        state
            .doc
            .sheet(sheet)
            .map(|s| s.name.clone())
            .ok_or(Error::NoSuchSheet(sheet))
    }

    /// Whether a sheet is left out of the tabs ([`Sheet::hidden`]).
    pub fn sheet_hidden(&self, sheet: usize) -> Result<bool> {
        let state = self.state.read().unwrap();
        state
            .doc
            .sheet(sheet)
            .map(Sheet::hidden)
            .ok_or(Error::NoSuchSheet(sheet))
    }

    /// How many rows and columns of a sheet stay put while the rest scrolls, as `(rows, cols)`
    /// ([`Sheet::frozen`]).
    pub fn frozen(&self, sheet: usize) -> Result<(u32, u32)> {
        let state = self.state.read().unwrap();
        state
            .doc
            .sheet(sheet)
            .map(Sheet::frozen)
            .ok_or(Error::NoSuchSheet(sheet))
    }

    /// What a sheet prints, and on which page.
    pub fn printing(&self, sheet: usize) -> Result<print::Printing> {
        let state = self.state.read().unwrap();
        let doc = &state.doc;
        let s = doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(print::Printing::of(s, &doc.page_styles))
    }

    /// The sheet a window opens on: the first one not hidden, or the first when all are.
    pub fn first_shown_sheet(&self) -> usize {
        let state = self.state.read().unwrap();
        state
            .doc
            .sheets
            .iter()
            .position(|sheet| !sheet.hidden())
            .unwrap_or(0)
    }

    /// One past the last used row and column of a sheet.
    pub fn used_extent(&self, sheet: usize) -> Result<(u32, u32)> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok((s.used_rows(), s.used_cols()))
    }

    /// The rows of a sheet with anything in them, a value, a format or a style, as the runs they
    /// make: what to read of a sheet whose last cell is a million rows down.
    pub fn rows_in_use(&self, sheet: usize) -> Result<Vec<Range<u32>>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.rows_in_use())
    }

    /// What an editor puts in front of a user for one cell: the text that, entered back unchanged,
    /// leaves the cell as it is — [`App::enter`]'s inverse. Text that would otherwise read as a
    /// number, a logical or a formula gets a leading `'`. A formula comes back in display form
    /// (`=SUM(B2:B4)`), which a shell converts with [`formula::display::from_display`] on the way
    /// back in. A date or time comes back in ISO, which reads back in: `date_kind` decides a cell
    /// is one by its format, else by its [`model::NumberKind`].
    ///
    /// What waits for a recalculation ([`App::enter_after`]) is in the cell already.
    pub fn input_text(&self, sheet: usize, pos: Pos) -> Result<String> {
        let state = self.state.read().unwrap();
        if let Some(input) = state.turns.as_ref().and_then(|t| t.typed_in(sheet, pos)) {
            let formula = input.starts_with('=').then_some(input);
            let shown = formula.and_then(|f| formula::display::to_display(f).ok());
            return Ok(shown.unwrap_or_else(|| input.to_owned()));
        }
        input_of(&state.doc, sheet, pos)
    }

    /// What the cell displays — a formula's result, formatted; what "Copy Value" copies.
    pub fn value_text(&self, sheet: usize, pos: Pos) -> Result<String> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(render_in(
            s,
            pos,
            state.doc.null_date,
            state.doc.locale.as_ref(),
        ))
    }

    /// What a cell naming no font size is set in, in points (`Document::default_font_size`).
    pub fn default_font_pt(&self) -> f64 {
        default_font_pt(&self.state.read().unwrap().doc)
    }

    /// How one cell looks, or `None` for a plain one — what a toolbar reads before
    /// [`App::set_style`], which replaces rather than merges.
    pub fn style_at(&self, sheet: usize, pos: Pos) -> Result<Option<style::CellStyle>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.style(pos).cloned())
    }

    /// How one cell's value is spelled, or `None` for the general format — what a format picker
    /// shows.
    pub fn format_at(&self, sheet: usize, pos: Pos) -> Result<Option<numfmt::Format>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.format(pos).cloned())
    }

    /// What one cell would show under `format` (`None` being general), in the document's locale,
    /// with nothing written — a format picker's live sample.
    pub fn shown_as(
        &self,
        sheet: usize,
        pos: Pos,
        format: Option<&numfmt::Format>,
    ) -> Result<String> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        let value = s.get(pos);
        let locale = state.doc.locale.as_ref();
        Ok(match format {
            Some(format) => format.render_in(&value, state.doc.null_date, locale),
            None => numfmt::general_in(&value, s.kind(pos), state.doc.null_date, locale),
        })
    }

    /// A cell's formula in display form with the document's names substituted (`doc/view-modes.md`
    /// §3.3); `None` for a plain value. For showing only: typing it back would store the names. A
    /// formula that will not parse comes back as stored.
    pub fn named_formula(&self, sheet: usize, pos: Pos) -> Result<Option<String>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        let Some(formula) = s.formula(pos) else {
            return Ok(None);
        };
        let at = formula::eval::Address::new(sheet, pos);
        // `view::Names` rather than the cached analysis: this needs only the name anchors, one
        // parse per name, where an analysis recalculates the document.
        Ok(Some(
            view::Names::build(&state.doc)
                .display(&state.doc, at, formula)
                .unwrap_or_else(|_| formula.to_owned()),
        ))
    }

    /// A cell's formula source, or `None` if it holds a plain value.
    pub fn formula(&self, sheet: usize, pos: Pos) -> Result<Option<String>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.formula(pos).map(str::to_owned))
    }

    /// Check the document against [`lint`]'s rules (`doc/dsl.md` §4.3). A read: nothing is stored.
    /// With a [`spell::Lexicon`] attached the `misspelt` rule runs too. A document read from a
    /// `.grind` gets each finding's line and column in that file
    /// ([`grind_core::lint::Report::locate_in`]).
    pub fn lint(&self, options: &grind_core::lint::Options) -> grind_core::lint::Report {
        let lexicon = self.lexicon.read().unwrap().clone();
        lint::located(&self.state.read().unwrap().doc, options, lexicon.as_deref())
    }

    /// [`App::lint`] of the document as it is now, to be run on another thread: from a copy, so
    /// that the document can be edited meanwhile.
    pub fn lint_apart(
        &self,
    ) -> impl FnOnce(&grind_core::lint::Options) -> grind_core::lint::Report + Send + use<> {
        let lexicon = self.lexicon.read().unwrap().clone();
        let doc = self.state.read().unwrap().doc.clone();
        move |options| lint::located(&doc, options, lexicon.as_deref())
    }

    /// What changed from `before` to this document, cell by cell ([`diff`]). A read of both.
    pub fn diff(&self, before: &App) -> diff::Diff {
        if std::ptr::eq(self, before) {
            return diff::Diff::default();
        }
        let after = self.state.read().unwrap();
        let earlier = before.state.read().unwrap();
        diff::diff(&earlier.doc, &after.doc)
    }

    /// Bring in what `mine` changed since `base`, the version both this document and `mine` were
    /// made from (`doc/merge.md`), as one undo step. `settle` is asked about everything both
    /// changed differently; where it leaves one open nothing is changed, and
    /// [`Outcome::clashes`] says what there is to settle.
    ///
    /// The document stays the one its file has, so it saves over that file. Only a clash about
    /// all of it, settled for `mine`, puts `mine`'s in its place and drops the history.
    pub fn merge_changes(
        &self,
        base: &App,
        mine: &App,
        settle: &dyn Fn(&Clash) -> Option<Side>,
    ) -> Result<Outcome> {
        let of = |app: &App| app.state.read().unwrap().doc.clone();
        let (base, mine) = (of(base), of(mine));
        let mut outcome = Outcome::default();
        let merged = self.mutate(|state| {
            let merged = merge::merge(&base, &mine, &state.doc, settle).map_err(Some)?;
            outcome = merged.outcome;
            if !outcome.changed {
                return Err(None);
            }
            if let Some(instead) = merged.instead {
                state.doc = instead;
                state.undo.clear();
                state.redo.clear();
                state.shown_fits.clear();
            }
            let Some(action) = merged.action else {
                return Ok(());
            };
            let inverse = (state.doc.apply(action)).ok_or_else(|| {
                Some(Error::BadSheet(
                    "the merge does not fit the document".to_owned(),
                ))
            })?;
            let done = recalc::calculate(&state.doc, None, |_, _| {});
            let spoiled = recalc::beyond_this_build(&state.doc, [&inverse], &done.errors());
            let mut inverses = vec![inverse];
            if spoiled > 0 {
                outcome.stale.push(tr!("{spoiled} cells hold results this program cannot compute, so no formula was recalculated", spoiled = spoiled));
            } else if let Some(inverse) = done.store(&mut state.doc, None) {
                inverses.insert(0, inverse);
            }
            state.undo.push(Action::Batch(inverses));
            state.redo.clear();
            Ok(())
        });
        match merged {
            Err(Some(error)) => Err(error),
            _ => Ok(outcome),
        }
    }

    /// Every calculated cell in the document, sheet by sheet and address by address — plain
    /// arithmetic included (`=[.A1]/2`), with an empty [`Calculation::functions`]. Filtering is
    /// the caller's.
    pub fn calculations(&self) -> Vec<Calculation> {
        let state = self.state.read().unwrap();
        let null_date = state.doc.null_date;
        let locale = state.doc.locale.clone();
        let locale = locale.as_ref();
        state
            .doc
            .sheets
            .iter()
            .enumerate()
            .flat_map(|(index, s)| {
                s.formulas().map(move |(pos, formula)| Calculation {
                    sheet: index,
                    sheet_name: s.name.clone(),
                    pos,
                    // Display form, as the formula bar shows it; one that will not parse as
                    // stored.
                    formula: formula::display::to_display(formula)
                        .unwrap_or_else(|_| formula.to_owned()),
                    value: render_in(s, pos, null_date, locale),
                    functions: formula::funcs::used(formula).unwrap_or_default(),
                })
            })
            .collect()
    }

    pub fn formula_count(&self, sheet: usize) -> Result<usize> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.formula_count())
    }

    /// The document's own locale ([`Document::locale`]) — how it spells its numbers.
    pub fn locale(&self) -> Option<locale::Locale> {
        self.state.read().unwrap().doc.locale.clone()
    }

    /// Set the document's own locale, or with `None` remove it, as one undo step. Every number
    /// shown through a format without a locale of its own is spelled the new way at once, and
    /// typing is read the new way. No cell changes.
    pub fn set_locale(&self, locale: Option<locale::Locale>) -> Result<()> {
        self.mutate(|state| {
            if state.doc.locale == locale {
                return Ok(());
            }
            let inverse = state
                .doc
                .apply(Action::SetLocale { locale })
                .expect("a document-level action names no sheet");
            state.undo.push(inverse);
            state.redo.clear();
            Ok(())
        })
    }

    /// A number spelled the way this document spells an unformatted one ([`numfmt::spell_number`])
    /// — for a status bar's sum.
    pub fn display_number(&self, n: f64) -> String {
        numfmt::spell_number(n, self.state.read().unwrap().doc.locale.as_ref())
    }

    // --- history across processes ---

    /// The undo and redo stacks, for a shell that cannot stay running.
    pub fn session(&self) -> Session {
        let state = self.state.read().unwrap();
        Session {
            undo: state.undo.clone(),
            redo: state.redo.clone(),
        }
    }

    /// Restore stacks taken from [`App::session`]. Safe against a separately loaded document: an
    /// inverse carries the value it restores, and one naming a missing sheet fails to apply
    /// ([`App::undo`] returns `false`).
    pub fn restore_session(&self, session: Session) {
        let _ = self.mutate(|state| {
            state.undo = session.undo;
            state.redo = session.redo;
            Ok::<_, Unchanged>(())
        });
    }
}

/// [`App::meta`] of a document.
pub(crate) fn meta_of(doc: &Document) -> grind_core::odf::Meta {
    let read = doc
        .source
        .as_deref()
        .and_then(|source| {
            grind_core::odf::Meta::read(source.package.as_deref().unwrap_or(&source.bytes)).ok()
        })
        .unwrap_or_default();
    doc.meta.onto(read)
}

/// Whether an edit recalculates the document behind it (`doc/sheet-shell.md` C3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecalcMode {
    /// Leave the rest of the document alone; [`App::stale`] is how a caller finds out.
    #[default]
    No,
    /// Recalculate what depends on the edit, in the same undo entry: every formula, unless they
    /// were all up to date before.
    Document,
}

/// What [`App::enter`] made of the text it was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entered {
    Formula,
    Number,
    Bool,
    Text,
    Cleared,
}

/// What one [`App::enter`] or [`App::enter_range`] did.
#[derive(Clone, Debug, PartialEq)]
pub struct EnterOutcome {
    /// What the input became — the anchor cell's, for a range.
    pub kind: Entered,
    /// How many cells were written.
    pub cells: usize,
    /// The recalculation, when asked for. `spoiled > 0` means it was skipped, and `changed` is
    /// what it would have changed — what a banner offers.
    pub recalc: Option<Recalc>,
    /// The first entry read in a way worth telling the person about — the other decimal sign, an
    /// ambiguous thousands separator, a date that could be two days (`reading`). A shell shows its
    /// [`Reading::sentence`] once.
    pub reading: Option<Reading>,
    /// How many cells were read that way, of which `reading` is the first.
    pub readings: usize,
    /// What the cell's rule says to an entry it only warns about.
    pub objection: Option<String>,
}

impl EnterOutcome {
    /// What a shell says after the entry in a document spelled the `locale` way, or `None` when
    /// every number was read the document's way and no rule has anything to say.
    #[must_use]
    pub fn note(&self, locale: Option<&locale::Locale>) -> Option<String> {
        let read = self.read_note(locale);
        match (self.objection.clone(), read) {
            (Some(objection), Some(read)) => Some(format!("{objection} {read}")),
            (objection, read) => objection.or(read),
        }
    }

    /// `said`, and [`EnterOutcome::note`] after it where there is one.
    #[must_use]
    pub fn noted(&self, said: String, locale: Option<&locale::Locale>) -> String {
        match self.note(locale) {
            Some(note) => format!("{said} {note}"),
            None => said,
        }
    }

    fn read_note(&self, locale: Option<&locale::Locale>) -> Option<String> {
        let sentence = self.reading.as_ref()?.sentence(locale);
        Some(match self.readings {
            0 | 1 => sentence,
            n => tr_n!(
                "{sentence} ({count} more cell was read the same way.)",
                "{sentence} ({count} more cells were read the same way.)",
                n - 1,
                sentence = sentence
            ),
        })
    }
}

/// What one cell displays: its number format applied, or the general one (§5.2). Public so
/// `grind-xlsx`'s tests ask this rather than answering themselves.
#[must_use]
pub fn render(sheet: &Sheet, pos: Pos, null_date: i64) -> String {
    render_in(sheet, pos, null_date, None)
}

/// [`render`] in a document whose own locale is `locale` ([`Document::locale`]).
#[must_use]
pub(crate) fn render_in(
    sheet: &Sheet,
    pos: Pos,
    null_date: i64,
    locale: Option<&locale::Locale>,
) -> String {
    let value = sheet.get(pos);
    match sheet.format(pos) {
        Some(format) => format.render_in(&value, null_date, locale),
        None => numfmt::general_in(&value, sheet.kind(pos), null_date, locale),
    }
}

/// Whether a cell counts as a date or a time: its format, if it has one, else the
/// [`model::NumberKind`] the reader left (§4.3.3). The format wins because the user can see it.
pub(crate) fn date_kind(sheet: &Sheet, pos: Pos) -> Option<model::NumberKind> {
    match sheet.format(pos).map(|f| f.kind) {
        Some(numfmt::Kind::Date) => Some(model::NumberKind::Date),
        Some(numfmt::Kind::Time) => Some(model::NumberKind::Time),
        _ => sheet.kind(pos),
    }
}

/// What kind of thing a value already stored in a cell is — [`App::fill`]'s answer for a source
/// cell without a formula, which has no typed text to classify.
fn entered_kind(value: &CellValue) -> Entered {
    match value {
        CellValue::Empty => Entered::Cleared,
        CellValue::Number(_) => Entered::Number,
        CellValue::Bool(_) => Entered::Bool,
        CellValue::Text(_) => Entered::Text,
    }
}

/// The misspelt words of one cell, as character ranges into what it displays — its own text found
/// inside a text format's surrounding words (`"Item: "@`). Empty for a cell that is not typed text
/// ([`Sheet::text_cells`]), and for one whose display does not contain its text.
fn misspelt_shown(
    doc: &Document,
    s: &Sheet,
    pos: Pos,
    lexicon: &dyn spell::Lexicon,
) -> Vec<Range<usize>> {
    let CellValue::Text(text) = s.get(pos) else {
        return Vec::new();
    };
    if s.formula(pos).is_some() {
        return Vec::new();
    }
    let unknown = spell::unknown(&text, lexicon);
    if unknown.is_empty() {
        return Vec::new();
    }
    let shown = render_in(s, pos, doc.null_date, doc.locale.as_ref());
    let Some(byte) = shown.find(text.as_str()) else {
        return Vec::new();
    };
    let shift = shown[..byte].chars().count();
    unknown
        .into_iter()
        .map(|(range, _)| range.start + shift..range.end + shift)
        .collect()
}

/// [`App::find`] under a lock the caller already holds.
fn hits(doc: &Document, search: &find::Search) -> Result<Vec<find::Hit>> {
    let sheets = match search.sheet {
        Some(sheet) => {
            doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
            sheet..sheet + 1
        }
        None => 0..doc.sheets.len(),
    };
    let mut hits = Vec::new();
    if search.needle.is_empty() {
        return Ok(hits);
    }
    for sheet in sheets {
        let s = &doc.sheets[sheet];
        // The used extent, narrowed to the search's range when it has one — never widened, so
        // a range past the end of the sheet walks nothing that is not there.
        let (mut rows, mut cols) = (0..s.used_rows(), 0..s.used_cols());
        if let Some((start, end)) = search.range {
            rows = rows.start.max(start.row)..rows.end.min(end.row.saturating_add(1));
            cols = cols.start.max(start.col)..cols.end.min(end.col.saturating_add(1));
        }
        for row in rows {
            for col in cols.clone() {
                let pos = Pos::new(row, col);
                let text = input_of(doc, sheet, pos)?;
                if !search.occurrences(&text).is_empty() {
                    hits.push(find::Hit {
                        sheet,
                        sheet_name: s.name.clone(),
                        pos,
                        text,
                    });
                }
            }
        }
    }
    Ok(hits)
}

/// [`App::input_text`] under a lock the caller already holds, for [`App::find`] and
/// [`App::replace`], which ask it of every cell.
fn input_of(doc: &Document, sheet: usize, pos: Pos) -> Result<String> {
    let s = doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
    if let Some(formula) = s.formula(pos) {
        return Ok(formula::display::to_display(formula).unwrap_or_else(|_| formula.to_owned()));
    }
    Ok(match s.get(pos) {
        CellValue::Empty => String::new(),
        CellValue::Number(n) => match date_kind(s, pos) {
            Some(kind) => numfmt::general(&CellValue::Number(n), Some(kind), doc.null_date),
            // A share typed as one (`per_cent`) is read back the way it was typed. Rounded, or
            // 0.07 would come back as 7.000000000000001%.
            None if s
                .format(pos)
                .is_some_and(|f| f.kind == numfmt::Kind::Percentage) =>
            {
                let hundred: f64 = format!("{:.10}", n * 100.0)
                    .parse()
                    .expect("a number as Rust writes it");
                format!("{}%", numfmt::spell_number(hundred, doc.locale.as_ref()))
            }
            // In the document's own spelling, which the typing rule reads back as the same number.
            None => numfmt::spell_number(n, doc.locale.as_ref()),
        },
        CellValue::Bool(true) => "TRUE".to_owned(),
        CellValue::Bool(false) => "FALSE".to_owned(),
        // The typing rule itself decides whether the `'` is needed.
        CellValue::Text(text) => match typed(doc, sheet, pos, &text).0 {
            Entered::Text => text,
            _ => format!("'{text}"),
        },
    })
}

/// [`formula::check`] against this document's names.
fn check_formula(doc: &Document, input: &str) -> Result<()> {
    formula::check(input, |name| doc.name(name).is_some()).map_err(Error::Formula)
}

/// What the rule of `pos` has against typing `edits` there, `kind` being what they make of it.
fn objection(
    doc: &Document,
    sheet: usize,
    pos: Pos,
    kind: Entered,
    edits: &[Action],
) -> Option<(validation::Severity, String)> {
    let s = doc.sheet(sheet)?;
    if kind == Entered::Cleared || s.validations().is_empty() {
        return None;
    }
    let value = edits.iter().find_map(|edit| match edit {
        Action::SetFormula { value, .. } => Some(value),
        _ => None,
    })?;
    let format = edits.iter().find_map(|edit| match edit {
        Action::SetFormat { format, .. } => format.as_ref(),
        _ => None,
    });
    let shown = match format.map(|format| format.kind) {
        Some(numfmt::Kind::Date) => Some(model::NumberKind::Date),
        Some(numfmt::Kind::Time) => Some(model::NumberKind::Time),
        Some(_) => None,
        None => date_kind(s, pos),
    };
    validation::objection(doc, sheet, pos, value, shown)
}

/// The value of `text`, typed as it is into `pos`: one that would be a formula is text.
pub(crate) fn typed_value(doc: &Document, sheet: usize, pos: Pos, text: &str) -> CellValue {
    if text.starts_with(['=', '\'']) {
        return CellValue::Text(text.to_owned());
    }
    match typed(doc, sheet, pos, text).1 {
        Action::SetFormula { value, .. } => value,
        _ => CellValue::Empty,
    }
}

/// The typing rule: what a string a user typed means (`doc/sheet-shell.md` C3). One
/// [`Action::SetFormula`] whatever the answer, so typing `5` over `=SUM(A1:A4)` removes the formula.
/// A formula's cached value is computed against the document as it stands.
fn typed(
    doc: &Document,
    sheet: usize,
    pos: Pos,
    input: &str,
) -> (Entered, Action, Option<Reading>) {
    typed_as(doc, sheet, pos, input, None)
}

/// [`typed`], a date that could be two days read in `order`, or as the document's language has it.
fn typed_as(
    doc: &Document,
    sheet: usize,
    pos: Pos,
    input: &str,
    order: Option<day::Order>,
) -> (Entered, Action, Option<Reading>) {
    let locale = doc.locale.as_ref();
    let rule = |input: &str| typed_in(doc, sheet, pos, input, locale, false);
    let text = |reading| {
        let (kind, action, _) = rule(&format!("'{input}"));
        (kind, action, Some(reading))
    };
    let typed = || input.to_owned();
    let own = day::Order::of(locale);
    match day::read(input, order.unwrap_or(own)) {
        Some(day::Day::Read { iso, other }) => {
            let (kind, action, _) = rule(&iso);
            // Nothing to say where the dates beside it settled the order.
            let other = other.filter(|_| order.is_none());
            let reading = other.map(|other| Reading::Day {
                typed: typed(),
                month_first: own == day::Order::MonthFirst,
                iso,
                other,
            });
            (kind, action, reading)
        }
        Some(day::Day::Short { iso }) => text(Reading::ShortYear {
            typed: typed(),
            iso,
        }),
        Some(day::Day::Unknown) => text(Reading::BothOrders { typed: typed() }),
        None => rule(input),
    }
}

fn default_font_pt(doc: &Document) -> f64 {
    look::font_scale(doc.default_font_size.as_deref())
        .map_or(look::DEFAULT_FONT_PT, |scale| scale * look::DEFAULT_FONT_PT)
}

/// A typed number, read the way the document spells one — `reading` is its locale, or `None`
/// for the ISO spelling — and where that cannot be meant, the other way ([`reading::read`]);
/// `strict` reads only the first, for a value nobody typed.
fn typed_in(
    doc: &Document,
    sheet: usize,
    pos: Pos,
    input: &str,
    reading: Option<&locale::Locale>,
    strict: bool,
) -> (Entered, Action, Option<Reading>) {
    let cell = |kind, value| {
        (
            kind,
            Action::SetFormula {
                sheet,
                pos,
                formula: None,
                value,
            },
            None,
        )
    };
    // Without the `'` rule, `=x` and `123` could not be typed as text at all.
    if let Some(text) = input.strip_prefix('\'') {
        return cell(Entered::Text, CellValue::Text(text.to_owned()));
    }
    if input.starts_with('=') {
        let value = formula::eval::to_cell(
            formula::eval::Engine::new(doc).eval(input, formula::eval::Address::new(sheet, pos)),
        );
        return (
            Entered::Formula,
            Action::SetFormula {
                sheet,
                pos,
                formula: Some(input.to_owned()),
                value,
            },
            None,
        );
    }
    // A cell known to hold a date or time (`date_kind`) accepts its own ISO spelling back —
    // `input_text`'s inverse, not "anything that looks like a date" (`doc/sheet-shell.md` C3).
    if let Some(kind) = doc.sheet(sheet).and_then(|s| date_kind(s, pos)) {
        let parsed = match kind {
            model::NumberKind::Date => formula::date::parse_date(input, doc.null_date),
            model::NumberKind::Time => formula::date::parse_time(input),
        };
        if let Some(n) = parsed {
            return cell(Entered::Number, CellValue::Number(n));
        }
    }
    // An ISO 8601 date or a clock time, typed: no locale reads it another way. A CSV field has
    // its own switch for this (`csv::Import`'s dates).
    if !strict && let Some(n) = iso_typed(input, doc.null_date) {
        return cell(Entered::Number, CellValue::Number(n));
    }
    if !strict && let Some((n, _)) = per_cent(input, reading) {
        return cell(Entered::Number, CellValue::Number(n));
    }
    if !strict && let Some(days) = duration::read(input, reading) {
        return cell(Entered::Number, CellValue::Number(days));
    }
    if !strict
        && doc
            .sheet(sheet)
            .and_then(|s| s.format(pos))
            .is_some_and(numfmt::Format::is_fraction)
        && let Some(n) = fraction_typed(input)
    {
        return cell(Entered::Number, CellValue::Number(n));
    }
    if let Some((n, note)) = reading::read(input, reading, strict) {
        if let Some(note) = reading::too_long(input, n) {
            let (kind, action, _) = cell(Entered::Text, CellValue::Text(input.to_owned()));
            return (kind, action, Some(note));
        }
        let (kind, action, _) = cell(Entered::Number, CellValue::Number(n));
        return (kind, action, note);
    }
    match input {
        "TRUE" | "true" => cell(Entered::Bool, CellValue::Bool(true)),
        "FALSE" | "false" => cell(Entered::Bool, CellValue::Bool(false)),
        "" => cell(Entered::Cleared, CellValue::Empty),
        _ => cell(Entered::Text, CellValue::Text(input.to_owned())),
    }
}

/// What a typed date, date and time, or clock time is as a number: ISO 8601, or as `locale` has it.
fn date_typed(input: &str, locale: Option<&locale::Locale>, null_date: i64) -> Option<f64> {
    let iso = day::iso(input, None, locale);
    iso_typed(iso.as_deref().unwrap_or(input), null_date)
}

/// What a typed ISO 8601 date, date and time, or clock time is as a number.
fn iso_typed(input: &str, null_date: i64) -> Option<f64> {
    let format = csv::dated(input, null_date)?;
    match format.kind {
        numfmt::Kind::Time => formula::date::parse_time(input.trim()),
        _ => formula::date::parse_date(input.trim(), null_date),
    }
}

/// `3 1/2` or `-1/2`, which only a cell formatted as a fraction reads: anywhere else `1/2` may be
/// a day or a label.
fn fraction_typed(input: &str) -> Option<f64> {
    let count = |text: &str| -> Option<f64> {
        text.chars()
            .all(|c| c.is_ascii_digit())
            .then(|| text.parse().ok())?
    };
    let input = input.trim();
    let (sign, input) = match input.strip_prefix('-') {
        Some(rest) => (-1.0, rest.trim_start()),
        None => (1.0, input),
    };
    let (whole, part) = match input.split_once(' ') {
        Some((whole, part)) => (count(whole)?, part.trim_start()),
        None => (0.0, input),
    };
    let (num, den) = part.split_once('/')?;
    let den = count(den).filter(|d| *d > 0.0)?;
    Some(sign * (whole + count(num)? / den))
}

/// A typed percentage (`50%`, `12,5 %`) as its fraction, and how many decimals it was typed with.
fn per_cent(input: &str, locale: Option<&locale::Locale>) -> Option<(f64, u8)> {
    let number = input.trim().strip_suffix('%')?.trim_end();
    let (n, _) = reading::read(number, locale, false)?;
    let decimals = n
        .to_string()
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len());
    Some((n / 100.0, u8::try_from(decimals.min(10)).unwrap_or(0)))
}

/// The edits typing `input` at `pos` makes: the typing rule's, and a format for a typed date, time,
/// percentage or duration in a cell with no format of its own, so it shows as typed.
fn typed_edits(
    doc: &Document,
    sheet: usize,
    pos: Pos,
    input: &str,
    order: Option<day::Order>,
) -> (Entered, Vec<Action>, Option<Reading>) {
    let (kind, edit, reading) = typed_as(doc, sheet, pos, input, order);
    let date = day::iso(input, order, doc.locale.as_ref());
    let input = date.as_deref().unwrap_or(input);
    let mut edits = vec![edit];
    let unformatted = doc.sheet(sheet).is_some_and(|s| s.format(pos).is_none());
    let format = match input.starts_with(['\'', '=']) {
        true => None,
        false if iso_typed(input, doc.null_date).is_some() => csv::dated(input, doc.null_date),
        false => per_cent(input, doc.locale.as_ref())
            .map(|(_, decimals)| numfmt::preset(numfmt::Kind::Percentage, decimals, false, ""))
            .or_else(|| duration::read(input, doc.locale.as_ref()).map(|_| duration::format())),
    };
    if unformatted && let Some(format) = format {
        edits.insert(
            0,
            Action::SetFormat {
                sheet,
                pos,
                format: Some(Arc::new(format)),
            },
        );
    }
    (kind, edits, reading)
}

/// Apply an edit and, if asked, the recalculation behind it, as one undo entry: the edit first,
/// the recalculation against the result, and the inverses reversed so undo runs the recalculation
/// back first.
fn commit(
    state: &mut State,
    sheet: usize,
    edits: Vec<Action>,
    mode: RecalcMode,
) -> Result<Option<Recalc>> {
    commit_after(state, sheet, Vec::new(), edits, mode)
}

/// [`commit`] with edits already applied in front of it, for [`App::import_csv`], which must
/// format date columns before the typing rule reads the fields. `prior` is their inverses in
/// application order; everything is reversed so undo takes the values back before the formats.
fn commit_after(
    state: &mut State,
    sheet: usize,
    prior: Vec<Action>,
    edits: Vec<Action>,
    mode: RecalcMode,
) -> Result<Option<Recalc>> {
    whole_arrays(&state.doc, &edits)?;
    let mut inverses = prior;
    if !edits.is_empty() {
        inverses.push(
            state
                .doc
                .apply(Action::Batch(edits))
                .ok_or(Error::NoSuchSheet(sheet))?,
        );
    }
    let recalc = match mode {
        RecalcMode::No => None,
        RecalcMode::Document => {
            let mut settled = state.doc.edits.settled.take();
            let due = settled.as_mut().and_then(|settled| {
                settled.refresh(&state.doc);
                settled.due(&state.doc)
            });
            let due = settled.as_deref().zip(due.as_ref());
            if state.defer_recalc
                && !due.is_some_and(|(settled, due)| due.light(settled, &state.doc))
            {
                state.recalc_owed = true;
                state.doc.edits.settled = settled;
                None
            } else {
                let done = recalc::calculate(&state.doc, due, |_, _| {});
                let changed = done.differences.len();
                let spoiled =
                    recalc::beyond_this_build(&state.doc, inverses.iter().rev(), &done.errors());
                // Spoiling is the one case where the edit outlives its own recalculation.
                if spoiled == 0 {
                    inverses.extend(done.store(&mut state.doc, settled.map(|s| *s)));
                }
                Some(Recalc { changed, spoiled })
            }
        }
    };
    if !inverses.is_empty() {
        inverses.reverse();
        state.undo.push(Action::Batch(inverses));
        state.redo.clear();
    }
    Ok(recalc)
}

/// Refuse `edits` that change one cell of an array formula and leave the array: its cells change
/// together or not at all, as in LibreOffice. Clearing all of one takes it away in the same step.
fn whole_arrays(doc: &Document, edits: &[Action]) -> Result<()> {
    fn walk<'a>(edits: &'a [Action], out: &mut Vec<&'a Action>) {
        for edit in edits {
            match edit {
                Action::Batch(inner) => walk(inner, out),
                edit => out.push(edit),
            }
        }
    }
    let mut flat = Vec::new();
    walk(edits, &mut flat);
    let removed: std::collections::HashSet<(usize, Pos)> = flat
        .iter()
        .filter_map(|edit| match edit {
            Action::SetMatrix {
                sheet,
                anchor,
                span: None,
            } => Some((*sheet, *anchor)),
            _ => None,
        })
        .collect();
    for edit in flat {
        let (Action::SetCell { sheet, pos, .. } | Action::SetFormula { sheet, pos, .. }) = edit
        else {
            continue;
        };
        let Some((anchor, span)) = doc.sheet(*sheet).and_then(|s| s.matrix_at(*pos)) else {
            continue;
        };
        if !removed.contains(&(*sheet, anchor)) {
            return Err(Error::BadSheet(tr!(
                "{cell} is part of the array formula in {start}:{end}; clear all of it to change it",
                cell = a1::format(None, *pos),
                start = a1::format(None, anchor),
                end = a1::format(None, span.end(anchor))
            )));
        }
    }
    Ok(())
}

/// Apply a batch and record its inverse, or do nothing at all when it is empty.
fn apply_batch(state: &mut State, sheet: usize, updates: Vec<Action>) -> Result<usize> {
    whole_arrays(&state.doc, &updates)?;
    let changed = updates.len();
    if changed > 0 {
        let inverse = state
            .doc
            .apply(Action::Batch(updates))
            .ok_or(Error::NoSuchSheet(sheet))?;
        state.undo.push(inverse);
        state.redo.clear();
    }
    Ok(changed)
}

/// Whether a checkbox is ticked: its linked cell's value (`TRUE`, or a non-zero number), else its
/// own state.
#[must_use]
pub(crate) fn checkbox_state(doc: &Document, sheet: usize, checkbox: &Checkbox) -> bool {
    let Some(link) = &checkbox.link else {
        return checkbox.checked;
    };
    let target = match &link.sheet {
        Some(name) => doc.sheets.iter().find(|s| &s.name == name),
        None => doc.sheet(sheet),
    };
    match target.map(|s| s.get(link.pos)) {
        Some(CellValue::Bool(b)) => b,
        Some(CellValue::Number(n)) => n != 0.0,
        _ => false,
    }
}

/// What one [`App::recalc`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recalc {
    /// Cells whose stored value the recalculation replaced.
    pub changed: usize,
    /// Of those, how many held a real value and now hold an error — almost always a function this
    /// build lacks. Undoing the recalculation is one step.
    pub spoiled: usize,
}

/// Whether `name` can be sheet `except`'s name, or a new sheet's with `None`. Any characters are
/// allowed (`table:name` is a plain string, and the serialiser quotes as needed); empty is
/// refused, and so is a case-insensitive duplicate, since that is how a reference resolves (§5.8).
fn check_sheet_name(doc: &Document, name: &str, except: Option<usize>) -> Result<()> {
    if name.trim().is_empty() {
        return Err(Error::BadSheet(tr!("a sheet needs a name").to_owned()));
    }
    let taken = doc
        .sheets
        .iter()
        .enumerate()
        .any(|(i, s)| Some(i) != except && s.name.eq_ignore_ascii_case(name));
    if taken {
        Err(Error::BadSheet(tr!(
            "a sheet is already called \"{name}\"",
            name = name
        )))
    } else {
        Ok(())
    }
}

/// Whether a string is a name a formula could mention (§5.11 `Identifier`), checked when the name
/// is defined:
///
/// * it must lex as one [`formula::lex::Token::Name`], which rules out spaces, punctuation, a
///   leading digit and the empty string, and admits any Unicode letter;
/// * it must not also read as a cell address (`A1`, `$B$7`, `Q1`), as LibreOffice refuses;
///   past the last column or row (`RATE2026`) it cannot.
///
/// A column or row alone (`SALES` lexes as a whole column) is allowed: OpenFormula brackets every
/// reference, so `SUM(SALES)` is unambiguous.
pub(crate) fn validate_name(name: &str) -> Result<()> {
    let refused = |why: &str| {
        Err(Error::Formula(tr!(
            "\"{name}\" is not a valid name: {why}",
            name = name,
            why = why
        )))
    };
    match formula::lex::lex(name) {
        Ok(tokens) => match tokens.as_slice() {
            [formula::lex::Token::Name(n)] if n == name => {}
            _ => {
                return refused(tr!(
                    "a name is one identifier — a letter or _, then letters, digits or _"
                ));
            }
        },
        Err(_) => {
            return refused(tr!(
                "a name is one identifier — a letter or _, then letters, digits or _"
            ));
        }
    }
    // Lexing the name as `[.name]` asks a reader's question with the reader's own lexer; both axes
    // present makes it a cell.
    if let Ok(tokens) = formula::lex::lex(&format!("[.{name}]"))
        && let [formula::lex::Token::Ref(r)] = tokens.as_slice()
        && r.start.row.is_some()
        && r.start.col.is_some()
        && r.start.on_a_sheet()
    {
        return refused(tr!(
            "it is also a cell address, and everything reads that first"
        ));
    }
    Ok(())
}

/// Every formula, conditional-format rule and validation on another sheet whose range across sheets
/// ends on sheet `gone`, narrowed to end one sheet inward (`formula::rename::narrow_in_formula`), each
/// action addressed by the sheet's index once `gone` has gone.
fn ranges_narrowed(doc: &Document, gone: usize) -> Vec<Action> {
    let order: Vec<&str> = doc.sheets.iter().map(|s| s.name.as_str()).collect();
    let narrow =
        |own: usize, text: &str| formula::rename::narrow_in_formula(text, own, gone, &order);
    let mut actions = Vec::new();
    let staying = doc.sheets.iter().enumerate().filter(|(i, _)| *i != gone);
    for (after, (index, sheet)) in staying.enumerate() {
        for (pos, text) in sheet.formulas() {
            if let Some(formula) = narrow(index, text) {
                actions.push(Action::SetFormula {
                    sheet: after,
                    pos,
                    formula: Some(formula),
                    value: sheet.get(pos),
                });
            }
        }
        actions.extend(conditions_rewritten(sheet, after, |c| narrow(index, c)));
    }
    actions
}

/// Every edit a sheet rename implies besides the rename: each cell's formula, each named
/// expression's definition, and each chart's ranges (address strings, through
/// `chart::rename_sheet_in_range`). Takes the document rather than the lock, so it is testable.
fn references_renamed(doc: &Document, from: &str, to: &str) -> Vec<Action> {
    let mut actions = Vec::new();
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for (pos, text) in sheet.formulas() {
            if let Some(formula) = formula::rename::rename_in_formula(text, from, to) {
                actions.push(Action::SetFormula {
                    sheet: index,
                    pos,
                    formula: Some(formula),
                    // The cached value stands: a renamed reference reads the same cells.
                    value: sheet.get(pos),
                });
            }
        }
    }
    for (index, sheet) in doc.sheets.iter().enumerate() {
        actions.extend(conditions_rewritten(sheet, index, |condition| {
            formula::rename::rename_in_formula(condition, from, to)
        }));
    }
    // A checkbox linked to a cell on the renamed sheet follows it.
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for (pos, checkbox) in sheet.checkboxes() {
            if checkbox
                .link
                .as_ref()
                .is_some_and(|link| link.sheet.as_deref() == Some(from))
            {
                let mut renamed = checkbox.clone();
                if let Some(link) = renamed.link.as_mut() {
                    link.sheet = Some(to.to_owned());
                }
                actions.push(Action::SetCheckbox {
                    sheet: index,
                    pos,
                    checkbox: Some(Box::new(renamed)),
                });
            }
        }
    }
    for (name, expression) in &doc.names {
        if let Some(expression) = formula::rename::rename_in_formula(expression, from, to) {
            actions.push(Action::SetName {
                name: doc.name_spelling(name).to_owned(),
                expression: Some(expression),
            });
        }
    }
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for (position, chart) in sheet.charts().iter().enumerate() {
            let mut renamed = chart.clone();
            let mut changed = false;
            let mut retarget = |addr: &mut String| {
                if let Some(new) = chart::rename_sheet_in_range(addr, from, to) {
                    *addr = new;
                    changed = true;
                }
            };
            if let Some(categories) = renamed.categories.as_mut() {
                retarget(categories);
            }
            for series in &mut renamed.series {
                retarget(&mut series.values);
                if let Some(label) = series.label.as_mut() {
                    retarget(label);
                }
            }
            if changed {
                actions.push(Action::ReplaceChart {
                    sheet: index,
                    index: position,
                    chart: Box::new(renamed),
                });
            }
        }
    }
    actions
}

/// A sheet's rules with every condition `rewrite` changes changed — `None` when it changes none.
/// How a rename reaches a rule: its condition is a formula, rewritten the way a cell's is.
fn rules_rewritten(
    sheet: &Sheet,
    rewrite: impl Fn(&str) -> Option<String>,
) -> Option<Vec<rule::Rule>> {
    let mut changed = false;
    let rules = sheet
        .rules()
        .iter()
        .map(|r| {
            let mut r = r.clone();
            if let Some(condition) = rewrite(&r.condition) {
                r.condition = condition;
                changed = true;
            }
            r
        })
        .collect();
    changed.then_some(rules)
}

/// The edits that `rewrite` the formulas in the conditions of a sheet, the one now at `index`: its
/// conditional formats', its data bars' ends and those of what its cells accept.
fn conditions_rewritten(
    sheet: &Sheet,
    index: usize,
    rewrite: impl Fn(&str) -> Option<String>,
) -> Vec<Action> {
    let mut actions = Vec::new();
    if let Some(rules) = rules_rewritten(sheet, &rewrite) {
        actions.push(Action::SetRules {
            sheet: index,
            rules,
        });
    }
    let bars: Vec<_> = (sheet.bars().iter())
        .map(|bar| bar.rewritten(&rewrite).unwrap_or_else(|| bar.clone()))
        .collect();
    if bars != sheet.bars() {
        actions.push(Action::SetBars { sheet: index, bars });
    }
    let mut changed = false;
    let validations = (sheet.validations().iter())
        .map(|v| {
            let accepts = v.accepts.rewritten(&rewrite);
            changed |= accepts.is_some();
            validation::Validation {
                accepts: accepts.unwrap_or_else(|| v.accepts.clone()),
                ..v.clone()
            }
        })
        .collect();
    if changed {
        actions.push(Action::SetValidations {
            sheet: index,
            validations,
        });
    }
    actions
}

/// The cells [`lint::STALE_VALUE`] reports: the differences this build can settle, the spoiled
/// ones dropped.
fn stale_cells(doc: &Document) -> Vec<(usize, Pos, CellValue)> {
    recalc::calculate(doc, None, |_, _| {})
        .differences
        .into_iter()
        .filter(|cell| !cell.error)
        .map(|cell| (cell.sheet, cell.pos, cell.value))
        .collect()
}

/// Whether a cell holds one of §4.6's error names, which is how an error is stored
/// ([`formula::eval::to_cell`]).
fn is_error(value: &CellValue) -> bool {
    match value {
        CellValue::Text(s) => formula::value::FormulaError::from_name(s).is_some(),
        _ => false,
    }
}

/// Undo history, serialised to outlive the process. The document is not part of it: a stateless
/// shell re-reads the file.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Session {
    /// `#[serde(default)]` on both, so an older session file still loads.
    #[serde(default)]
    pub undo: Vec<Action>,
    #[serde(default)]
    pub redo: Vec<Action>,
}

/// Read an `.ods` (package) or `.fods` (flat) document.
pub fn read_file(path: &Path) -> Result<Document> {
    read_bytes(&path.display().to_string(), &std::fs::read(path)?)
}

/// Read a document from bytes, in any form — package, flat XML or projection — sniffed from the
/// bytes; `name` is only a label.
pub fn read_bytes(_name: &str, bytes: &[u8]) -> Result<Document> {
    // The projection is recognised by its first line.
    if grind_core::projection::is_projection(bytes).is_some() {
        let text =
            std::str::from_utf8(bytes).map_err(|e| grind_core::Error::Projection(e.to_string()))?;
        return projection::read(text);
    }
    odf::read(bytes)
}

/// [`read_bytes`] for a thread that has more to do than read, such as a browser page's only one:
/// `pause` is awaited every so often, and ends at once or when the thread is ready to go on.
pub async fn read_bytes_in_turns(
    name: &str,
    bytes: &[u8],
    pause: &mut impl AsyncFnMut(),
) -> Result<Document> {
    if grind_core::projection::is_projection(bytes).is_some() {
        return read_bytes(name, bytes);
    }
    odf::read_in_turns(bytes, pause).await
}

/// Serialise a document. See [`Form`].
pub fn write_bytes(doc: &Document, form: Form) -> Result<Vec<u8>> {
    let bytes = odf::write(doc, form)?;
    if form == Form::Projection || doc.meta.is_empty() {
        return Ok(bytes);
    }
    Ok(doc.meta.apply(&bytes)?)
}

/// Write a document, choosing the form from the extension, `in_doubt` where it says nothing
/// ([`Form::for_saving`], `doc/flat-first.md`). Reading never looks at the name; writing has to
/// choose.
pub fn write_file(doc: &Document, path: &Path, in_doubt: Form) -> Result<()> {
    grind_core::atomic::write(path, &write_bytes(doc, Form::for_saving(path, in_doubt))?)?;
    Ok(())
}

/// What `grind-spell` chooses a language through: a spreadsheet states its language in its locale
/// (`Document::locale`).
impl grind_core::spell::Spelled for App {
    fn set_lexicon(&self, lexicon: Option<Arc<dyn spell::Lexicon>>) {
        App::set_lexicon(self, lexicon);
    }

    fn spelling_language(&self) -> Option<String> {
        App::spelling_language(self)
    }

    fn stated_language(&self) -> Option<String> {
        self.state
            .read()
            .unwrap()
            .doc
            .locale
            .as_ref()
            .map(locale::Locale::tag)
    }

    fn sample(&self) -> Vec<String> {
        spell::sample(&self.state.read().unwrap().doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(app: &App) -> u64 {
        app.state.read().unwrap().version
    }

    fn analysis(app: &App) -> Option<Arc<view::Analysis>> {
        app.analysis.read().unwrap().clone()
    }

    /// The findings come with a read that asks for them, and an edit that mends the cell takes its
    /// mark away.
    #[test]
    fn a_read_asking_for_findings_marks_the_cells() {
        let app = App::new();
        for row in 0..4 {
            app.set_cell(0, Pos::new(row, 0), f64::from(row)).unwrap();
        }
        app.set_cell(0, Pos::new(4, 0), "1,5").unwrap();
        let rule = |app: &App| {
            let view = app
                .get_viewport_with(0, 0..6, 0..2, view::Overlays::FINDINGS)
                .unwrap();
            view.findings(4, 0)
                .iter()
                .map(|f| f.rule)
                .collect::<Vec<_>>()
        };
        assert_eq!(rule(&app), ["number-as-text"]);
        let plain = app.get_viewport(0, 0..6, 0..2).unwrap();
        assert_eq!(plain.findings(4, 0), []);
        app.set_cell(0, Pos::new(4, 0), 1.5).unwrap();
        assert_eq!(rule(&app), Vec::<&str>::new());
    }

    /// `recalc_in_place` writes only when the version did not move, and the analysis is rebuilt
    /// only when it was dropped: an edit that changed nothing must touch neither.
    #[test]
    fn a_failed_edit_leaves_the_version_and_the_analysis_alone() {
        let app = App::new();
        app.set_cell(0, Pos::new(0, 0), 1.0).unwrap();
        app.get_viewport_with(0, 0..2, 0..2, view::Overlays::ALL)
            .unwrap();
        let (before, cached) = (version(&app), analysis(&app).expect("built by the read"));

        assert!(app.set_cell(9, Pos::new(0, 0), 2.0).is_err());
        assert!(app.set_formula(9, Pos::new(0, 0), "=1").is_err());
        assert!(app.rename_sheet(0, "").is_err());
        assert!(!app.redo());
        assert!(!app.clear_name("absent"));

        assert_eq!(version(&app), before);
        assert!(Arc::ptr_eq(&cached, &analysis(&app).unwrap()));

        assert!(app.undo());
        assert_eq!(version(&app), before + 1);
        assert!(analysis(&app).is_none());
    }

    /// A trace builds the index once per document state, and the analysis reads the same one.
    #[test]
    fn the_reference_index_is_built_once_shared_and_dropped_on_an_edit() {
        let refs = |app: &App| app.refs.read().unwrap().clone();
        let app = App::new();
        app.set_cell(0, Pos::new(0, 0), 1.0).unwrap();
        app.set_formula(0, Pos::new(1, 0), "=[.A1]").unwrap();
        app.dependencies(0, Pos::new(0, 0), 1).unwrap();
        let built = refs(&app).expect("built by the trace");
        app.dependencies(0, Pos::new(1, 0), 2).unwrap();
        assert!(Arc::ptr_eq(&built, &refs(&app).unwrap()));
        app.get_viewport_with(0, 0..2, 0..1, view::Overlays::ROLES)
            .unwrap();
        let shared = analysis(&app).unwrap();
        assert!(std::ptr::eq(shared.refs(), &raw const *built));

        app.set_cell(0, Pos::new(0, 0), 2.0).unwrap();
        assert!(refs(&app).is_none());
        let after = app.dependencies(0, Pos::new(0, 0), 1).unwrap();
        assert_eq!(after.read_by.len(), 1);
    }
}
