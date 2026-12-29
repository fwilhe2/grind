// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The document model: values, addresses, sheets, and the document itself. Positions are 0-based;
//! `a1.rs` is the only conversion.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::grid::Column;
use crate::numfmt::Format;
use crate::print::{PageStyle, Print};
use crate::style::CellStyle;

/// A cell's value. A formula's source is a side table on [`Sheet`], and an error is stored as its
/// name in text ([`crate::formula::eval::to_cell`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum CellValue {
    #[default]
    Empty,
    Number(f64),
    Text(String),
    Bool(bool),
}

impl CellValue {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        matches!(self, CellValue::Empty)
    }
}

impl From<f64> for CellValue {
    fn from(n: f64) -> Self {
        CellValue::Number(n)
    }
}

impl From<&str> for CellValue {
    fn from(s: &str) -> Self {
        CellValue::Text(s.to_owned())
    }
}

impl From<bool> for CellValue {
    fn from(b: bool) -> Self {
        CellValue::Bool(b)
    }
}

/// The Number subtype a cell was written as — §4.3.2 Time and §4.3.3 Date — so the writer spells a
/// date back as a date rather than a bare serial. The value is an ordinary number either way, and
/// the display is [`Sheet::format`]'s (§5.2); a date with no format gets the ISO default on
/// writing, so LibreOffice does not invent a locale one.
///
/// ponytail: a date a formula computes has no kind, because the evaluator's `Value` has no Date
/// subtype, so `=DATE(2026;8;16)` shows its serial until formatted. Part 4 §4.3.3 puts the subtype
/// in the value model, where the fix belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NumberKind {
    Date,
    Time,
}

/// A cell address within one sheet, 0-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Pos {
    pub row: u32,
    pub col: u32,
}

impl Pos {
    #[must_use]
    pub fn new(row: u32, col: u32) -> Self {
        Self { row, col }
    }
}

/// A `BTreeMap` keyed by [`Pos`], written as a list of pairs, since JSON (the session file) has
/// only string keys.
mod pairs {
    use super::Pos;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;

    pub(crate) fn serialize<S: Serializer, V: Serialize>(
        map: &BTreeMap<Pos, V>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        map.iter().collect::<Vec<_>>().serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>, V: Deserialize<'de>>(
        d: D,
    ) -> Result<BTreeMap<Pos, V>, D::Error> {
        Ok(Vec::<(Pos, V)>::deserialize(d)?.into_iter().collect())
    }
}

/// Where a sheet came from and what has been done to it since, for a save that writes it back into
/// the table it was read from. Kept on the sheet, because deleting and undeleting a sheet moves it
/// and its touched rows must move with it. Over-reporting is safe (a touched cell is rewritten
/// from the model); under-reporting is not. Every `Provenance` is equal to every other, so sheet
/// equality is about content alone.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(crate) struct Provenance {
    /// Which `table:table` of the file the sheet was read from.
    pub table: Option<usize>,
    /// Cells whose value, formula, format or style has been written since.
    pub cells: BTreeSet<Pos>,
    /// Of those, the ones whose format or style was written, whose `table:style-name` a save
    /// replaces.
    pub looks: BTreeSet<Pos>,
    /// The ones whose value or formula was written. A cell only restyled keeps the file's own
    /// element (a hyperlink, rich text, an annotation) with a new style name.
    pub values: BTreeSet<Pos>,
    /// The ones whose comment was, which a save replaces inside the file's own element.
    #[serde(default)]
    pub comments: BTreeSet<Pos>,
    /// The ones whose links were, whose text a save writes again.
    #[serde(default)]
    pub links: BTreeSet<Pos>,
    /// The rows and columns put in and taken out since, in order.
    #[serde(default)]
    pub moves: Vec<Move>,
    /// Rows whose height has changed since, which takes a style of its own.
    #[serde(default)]
    pub heights: BTreeSet<u32>,
    /// Rows whose hidden flag has.
    pub rows: BTreeSet<u32>,
    /// Whether a column's width or hidden flag has changed since.
    pub columns: bool,
    /// Whether a chart has been added, removed or changed since.
    pub charts: bool,
    /// Whether the filter has changed since — which moves `table:visibility` on any row.
    pub filter: bool,
    /// Rows a merge was added to or taken from, written again whole.
    #[serde(default)]
    pub merges: BTreeSet<u32>,
    /// Whether a checkbox was added, changed or removed, which rewrites the sheet's
    /// `office:forms`.
    #[serde(default)]
    pub checkboxes: bool,
    /// Whether the conditional-format rules changed, which makes LibreOffice's
    /// `calcext:conditional-formats` copy stale.
    #[serde(default)]
    pub rules: bool,
    /// Whether the data bars changed.
    #[serde(default)]
    pub bars: bool,
    /// The ranges of the rules replaced since: a save takes their conditions off the file's cells.
    #[serde(default)]
    pub ruled: Vec<(Pos, Pos)>,
    /// Whether what the cells accept changed since, or a sheet it is written from got a new name.
    #[serde(default)]
    pub validations: bool,
    /// Whether the sheet was hidden or shown since, which points its table at another style.
    #[serde(default)]
    pub table_style: bool,
}

/// What the style of a row or a column says: its size, whether that measures the content, and
/// whether a page starts at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct TrackLook<'a> {
    pub size: Option<&'a str>,
    pub measured: bool,
    pub breaks: bool,
}

/// Rows or columns put in or taken out.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Move {
    pub columns: bool,
    pub at: u32,
    pub count: u32,
    pub inserted: bool,
}

impl Move {
    /// Where row or column `line` is after it, or `None` for one it took out.
    fn after(self, line: u32) -> Option<u32> {
        match line {
            line if line < self.at => Some(line),
            line if self.inserted => Some(line + self.count),
            line => line.checked_sub(self.count).filter(|l| *l >= self.at),
        }
    }

    /// [`Move::after`] of a cell.
    pub(crate) fn carries(self, p: Pos) -> Option<Pos> {
        Some(if self.columns {
            Pos::new(p.row, self.after(p.col)?)
        } else {
            Pos::new(self.after(p.row)?, p.col)
        })
    }
}

impl Provenance {
    /// What was touched goes where its rows and columns go.
    fn shift(&mut self, m: Move) {
        let cell = |p: &Pos| m.carries(*p);
        for cells in [
            &mut self.cells,
            &mut self.looks,
            &mut self.values,
            &mut self.comments,
            &mut self.links,
        ] {
            *cells = cells.iter().filter_map(cell).collect();
        }
        // A corner taken out goes to where the hole closed, which can only report too much.
        let corner = |p: Pos| {
            let (at, line) = (m.at, if m.columns { p.col } else { p.row });
            let line = m.after(line).unwrap_or(at);
            if m.columns {
                Pos::new(p.row, line)
            } else {
                Pos::new(line, p.col)
            }
        };
        for (start, end) in &mut self.ruled {
            (*start, *end) = (corner(*start), corner(*end));
        }
        if !m.columns {
            for rows in [&mut self.heights, &mut self.rows, &mut self.merges] {
                *rows = rows.iter().filter_map(|row| m.after(*row)).collect();
            }
        }
        self.moves.push(m);
    }
}

impl PartialEq for Provenance {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// One sheet: a sparse set of columns, so `used_cols` is the real extent rather than a high-water
/// mark. Serialisable because [`crate::Action::InsertSheet`] carries a whole one for undo, and the
/// undo stack can be saved (`--session`).
///
/// ponytail: that puts a deleted sheet's every cell into the session file; keep removed sheets in
/// a side arena if that ever matters.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub name: String,
    cols: Vec<Column>,
    /// Formula source text, kept verbatim beside the cached value, which is an ordinary
    /// [`CellValue`].
    #[serde(with = "pairs")]
    formulas: BTreeMap<Pos, String>,
    /// Which cells hold a date or a time rather than a plain number ([`NumberKind`]).
    #[serde(with = "pairs")]
    kinds: BTreeMap<Pos, NumberKind>,
    /// How each cell is displayed (`doc/ods-format.md` §5.2). Shared, so the cells one repeated
    /// element covers hold one format between them ([`Sheet::set_format_shared`]); pooling into
    /// styles happens on write (§5.3).
    #[serde(with = "pairs")]
    formats: BTreeMap<Pos, Arc<Format>>,
    /// How each cell looks (§5.1), shared the same way.
    #[serde(with = "pairs")]
    styles: BTreeMap<Pos, Arc<CellStyle>>,
    /// `style:column-width` per column as the document spelled it (`"2.258cm"`), parsed only by
    /// [`crate::style::length_mm`]. Sparse, and bounded on reading by `MAX_TRACK_RUN`: a long
    /// repeated run is the sheet's background width, not layout.
    #[serde(default)]
    col_widths: BTreeMap<u32, String>,
    /// `style:row-height` per row — the twin of `col_widths`, same rules.
    #[serde(default)]
    row_heights: BTreeMap<u32, String>,
    /// The rows of `row_heights` whose height measures what they hold rather than being chosen
    /// (`style:use-optimal-row-height`, rng:12938): drawn at least that tall, and taller when what
    /// they hold needs it, as LibreOffice re-measures them (`doc/ods-format.md` §5.4).
    #[serde(default)]
    measured_rows: BTreeSet<u32>,
    /// Columns hidden by hand (`table:visibility="collapse"`, §5.4); a column has no filter.
    #[serde(default)]
    hidden_cols: BTreeSet<u32>,
    /// Rows hidden by hand — kept apart from what the filter hides ([`Sheet::hidden_rows`]), so
    /// each reason stays known.
    #[serde(default)]
    manually_hidden_rows: BTreeSet<u32>,
    /// The sheet's autofilter (`table:database-range`, §9.4), one per sheet. The rows it hides are
    /// derived, not stored ([`crate::filter`]).
    #[serde(default)]
    filter: Option<crate::filter::Filter>,
    /// The sheet's charts (`table:shapes`, rng:15678) in document order (`doc/chart-format.md`).
    #[serde(default)]
    charts: Vec<crate::chart::Chart>,
    /// Merged ranges — `table:number-columns-spanned`/`table:number-rows-spanned` on the top-left
    /// cell (rng:16102), keyed by that cell ([`Span`]). A covered cell keeps its own value and
    /// style, as LibreOffice keeps them, and is simply not drawn. No two merges overlap:
    /// [`Sheet::set_merge`] is only told about one that does not.
    #[serde(default)]
    merges: Spans,
    /// Array formulas — `table:number-matrix-columns-spanned`/`-rows-spanned` on the cell holding
    /// the formula (rng:16102), keyed by that cell. Every cell of the span holds one element of
    /// the formula's result; the others carry it as their value and no formula of their own.
    #[serde(default)]
    matrices: Spans,
    /// Checkboxes, keyed by the cell each is drawn in (`doc/ods-format.md` §3.5) — the one form
    /// control this model carries ([`Checkbox`]).
    #[serde(default, with = "pairs")]
    checkboxes: BTreeMap<Pos, Checkbox>,
    /// Comments, keyed by the cell each is on (`doc/ods-format.md` §3.9). Shared, so the cells one
    /// repeated element covers hold one between them.
    #[serde(default, with = "pairs")]
    comments: BTreeMap<Pos, Arc<Comment>>,
    /// The links in a text cell's text, keyed by the cell (`doc/ods-format.md` §3.10).
    #[serde(default, with = "pairs")]
    links: BTreeMap<Pos, Arc<[Hyperlink]>>,
    /// Conditional-format rules in priority order: the first that holds at a cell is drawn
    /// (`doc/conditional-format.md`, [`crate::rule`]).
    #[serde(default)]
    rules: Vec<crate::rule::Rule>,
    /// Its data bars; a cell in several has the first ([`crate::DataBar`]).
    #[serde(default)]
    bars: Vec<crate::bar::DataBar>,
    /// What its cells accept (`doc/ods-format.md` §3.11), no cell in two of them.
    #[serde(default)]
    validations: Vec<crate::validation::Validation>,
    /// Whether the sheet is left out of the tabs (`table:display="false"` on its table style,
    /// rng:13244). Its cells still count: a hidden sheet is commonly a lookup table.
    #[serde(default)]
    hidden: bool,
    /// How many rows and columns stay put at the top and left while the rest scrolls — a view
    /// setting of LibreOffice's, not ODF's (`doc/ods-format.md` §3.7).
    #[serde(default)]
    frozen: (u32, u32),
    /// What it prints of itself, and on which page style.
    #[serde(default)]
    print: Print,
    /// Which `table:table` of the file this sheet was read from, so a regenerating save writes
    /// into that element and keeps what nobody touched (`odf::write`). Bookkeeping: never written,
    /// never projected, and ignored by equality ([`Provenance`]).
    #[serde(default)]
    pub(crate) origin: Provenance,
}

impl Sheet {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            cols: Vec::new(),
            formulas: BTreeMap::new(),
            kinds: BTreeMap::new(),
            formats: BTreeMap::new(),
            styles: BTreeMap::new(),
            col_widths: BTreeMap::new(),
            row_heights: BTreeMap::new(),
            measured_rows: BTreeSet::new(),
            hidden_cols: BTreeSet::new(),
            manually_hidden_rows: BTreeSet::new(),
            filter: None,
            charts: Vec::new(),
            merges: Spans::default(),
            matrices: Spans::default(),
            checkboxes: BTreeMap::new(),
            comments: BTreeMap::new(),
            links: BTreeMap::new(),
            rules: Vec::new(),
            bars: Vec::new(),
            validations: Vec::new(),
            hidden: false,
            frozen: (0, 0),
            print: Print::default(),
            origin: Provenance::default(),
        }
    }

    /// Whether the sheet is left out of the tabs.
    #[must_use]
    pub fn hidden(&self) -> bool {
        self.hidden
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    /// The rows and columns that stay put, as `(rows, cols)` counted from the top and left.
    #[must_use]
    pub fn frozen(&self) -> (u32, u32) {
        self.frozen
    }

    pub fn set_frozen(&mut self, rows: u32, cols: u32) {
        self.frozen = (rows, cols);
    }

    /// What it prints of itself, and on which page style.
    #[must_use]
    pub fn print(&self) -> &Print {
        &self.print
    }

    pub fn set_print(&mut self, print: Print) {
        self.print = print;
    }

    /// The row a point `offset_mm` below the top of `row` falls in — where a control whose offset
    /// carries it past its anchor cell is drawn (`doc/ods-format.md` §3.5). A row with no height
    /// is [`DEFAULT_ROW_MM`] tall.
    #[must_use]
    pub fn row_holding(&self, mut row: u32, mut offset_mm: f64) -> u32 {
        let height = |row: u32| {
            self.row_height(row)
                .and_then(grind_core::style::length_mm)
                .filter(|mm| *mm > 0.0)
                .unwrap_or(DEFAULT_ROW_MM)
        };
        for _ in 0..1_000 {
            let h = height(row);
            if offset_mm < h || row + 1 >= crate::MAX_ROWS {
                break;
            }
            offset_mm -= h;
            row += 1;
        }
        row
    }

    /// The conditional-format rules, first-holding-wins order.
    #[must_use]
    pub fn rules(&self) -> &[crate::rule::Rule] {
        &self.rules
    }

    /// Replace the whole list, since reordering one rule changes what the others mean
    /// ([`crate::Action::SetRules`]).
    pub fn set_rules(&mut self, rules: Vec<crate::rule::Rule>) {
        self.rules = rules;
    }

    /// The data bars; a cell in several has the first.
    #[must_use]
    pub fn bars(&self) -> &[crate::bar::DataBar] {
        &self.bars
    }

    pub fn set_bars(&mut self, bars: Vec<crate::bar::DataBar>) {
        self.bars = bars;
    }

    /// Note that the rules are written again, on every cell they cover now.
    pub(crate) fn touch_rules(&mut self) {
        for range in self.rules.iter().flat_map(|rule| &rule.ranges) {
            if !self.origin.ruled.contains(range) {
                self.origin.ruled.push(*range);
            }
        }
        self.origin.rules = true;
    }

    /// What the cells accept ([`crate::validation`]).
    #[must_use]
    pub fn validations(&self) -> &[crate::validation::Validation] {
        &self.validations
    }

    /// The rule for what is typed into `pos`.
    #[must_use]
    pub fn validation_at(&self, pos: Pos) -> Option<&crate::validation::Validation> {
        self.validations.iter().find(|v| v.covers(pos))
    }

    /// Replace the whole list; no cell may be in two of them ([`crate::validation::placed`]).
    pub fn set_validations(&mut self, validations: Vec<crate::validation::Validation>) {
        self.validations = validations;
    }

    /// Every comment, by the cell it is on, in address order.
    pub fn comments(&self) -> impl Iterator<Item = (Pos, &Comment)> {
        self.comments.iter().map(|(pos, c)| (*pos, &**c))
    }

    /// The comment on `pos`, if there is one.
    #[must_use]
    pub fn comment(&self, pos: Pos) -> Option<&Comment> {
        self.comments.get(&pos).map(|c| &**c)
    }

    /// Put a comment on `pos`, replacing whatever one was there, or (with `None`) take it away. One
    /// that says nothing is none, as LibreOffice reads it.
    pub fn set_comment(&mut self, pos: Pos, comment: Option<Arc<Comment>>) {
        match comment.filter(|c| !c.text.is_empty()) {
            Some(c) => self.comments.insert(pos, c),
            None => self.comments.remove(&pos),
        };
    }

    /// Every cell with links in its text, in address order, and the links in the order they stand.
    pub fn links(&self) -> impl Iterator<Item = (Pos, &[Hyperlink])> {
        self.links.iter().map(|(pos, links)| (*pos, &**links))
    }

    /// The links in one cell's text.
    #[must_use]
    pub fn links_at(&self, pos: Pos) -> &[Hyperlink] {
        self.links.get(&pos).map_or(&[], |links| links)
    }

    /// Give a cell's text these links and no others. Only text has links, so another value or a
    /// formula takes none ([`Hyperlink::on`]).
    pub fn set_links(&mut self, pos: Pos, links: &[Hyperlink]) {
        let kept = match self.get(pos) {
            CellValue::Text(text) if self.formula(pos).is_none() => Hyperlink::on(&text, links),
            _ => Vec::new(),
        };
        if kept.is_empty() {
            self.links.remove(&pos);
        } else {
            self.links.insert(pos, kept.into());
        }
    }

    /// Take the links off a cell about to hold `value`, unless that is the text they are on.
    pub(crate) fn take_links(&mut self, pos: Pos, value: &CellValue) -> Vec<Hyperlink> {
        if !self.links.contains_key(&pos) || self.get(pos) == *value {
            return Vec::new();
        }
        self.links
            .remove(&pos)
            .map_or_default(|links| links.to_vec())
    }

    /// Every checkbox, by the cell it is drawn in, in address order.
    pub fn checkboxes(&self) -> impl Iterator<Item = (Pos, &Checkbox)> {
        self.checkboxes.iter().map(|(pos, c)| (*pos, c))
    }

    /// The checkbox drawn in `pos`, if there is one.
    #[must_use]
    pub fn checkbox(&self, pos: Pos) -> Option<&Checkbox> {
        self.checkboxes.get(&pos)
    }

    /// Put a checkbox in `pos`, replacing whatever one was there, or (with `None`) take it away.
    pub fn set_checkbox(&mut self, pos: Pos, checkbox: Option<Checkbox>) {
        match checkbox {
            Some(c) => self.checkboxes.insert(pos, c),
            None => self.checkboxes.remove(&pos),
        };
    }

    /// Every merged range, in address order of its top-left cell.
    pub fn merges(&self) -> impl Iterator<Item = (Pos, Span)> + '_ {
        self.merges
            .by_anchor
            .iter()
            .map(|(pos, span)| (*pos, *span))
    }

    /// The merge `pos` is part of, as its top-left or a covered cell, with that merge's top-left
    /// cell. Only anchors in the rows the tallest merge could reach down from are looked at.
    #[must_use]
    pub fn merge_at(&self, pos: Pos) -> Option<(Pos, Span)> {
        self.merges.at(pos)
    }

    /// Whether `pos` is hidden under a merge: inside one, and not its top-left cell.
    #[must_use]
    pub fn covered(&self, pos: Pos) -> bool {
        self.merge_at(pos).is_some_and(|(anchor, _)| anchor != pos)
    }

    /// Merge the range starting at `anchor`, or with `None` remove the merge there. A one-cell
    /// span is stored as none. The caller has already removed any merge the new one overlaps
    /// ([`Sheet::merges_within`]).
    pub fn set_merge(&mut self, anchor: Pos, span: Option<Span>) {
        self.merges
            .set(anchor, span.filter(|span| !span.is_single()));
    }

    /// Every merge that overlaps the rectangle `start..=end`, by its top-left cell.
    #[must_use]
    pub fn merges_within(&self, start: Pos, end: Pos) -> Vec<(Pos, Span)> {
        self.merges.within(start, end)
    }

    /// Every array formula, in address order of the cell holding its formula.
    pub fn matrices(&self) -> impl Iterator<Item = (Pos, Span)> + '_ {
        self.matrices
            .by_anchor
            .iter()
            .map(|(pos, span)| (*pos, *span))
    }

    /// The array formula `pos` holds an element of, with the cell holding its formula.
    #[must_use]
    pub fn matrix_at(&self, pos: Pos) -> Option<(Pos, Span)> {
        self.matrices.at(pos)
    }

    /// Make the formula in `anchor` an array formula over `span`, or with `None` a plain one. One
    /// cell is an array formula too. The caller has removed any it overlaps.
    pub fn set_matrix(&mut self, anchor: Pos, span: Option<Span>) {
        self.matrices.set(anchor, span);
    }

    /// Every array formula that overlaps the rectangle `start..=end`, by the cell holding it.
    #[must_use]
    pub fn matrices_within(&self, start: Pos, end: Pos) -> Vec<(Pos, Span)> {
        self.matrices.within(start, end)
    }

    /// Every chart on this sheet, in document order.
    #[must_use]
    pub fn charts(&self) -> &[crate::chart::Chart] {
        &self.charts
    }

    /// Remove the chart at `index`, or `None` if there is none there.
    pub(crate) fn remove_chart(&mut self, index: usize) -> Option<crate::chart::Chart> {
        (index < self.charts.len()).then(|| self.charts.remove(index))
    }

    /// Insert `chart` at `index` — one a reader found, or one taken out by an undo.
    pub fn insert_chart(&mut self, index: usize, chart: crate::chart::Chart) {
        let index = index.min(self.charts.len());
        self.charts.insert(index, chart);
    }

    /// The chart at `index`, for [`Action::ReshapeChart`](crate::action::Action::ReshapeChart) to
    /// change its position and size in place.
    pub(crate) fn chart_mut(&mut self, index: usize) -> Option<&mut crate::chart::Chart> {
        self.charts.get_mut(index)
    }

    /// The sheet's autofilter, or `None` when it has none (§9.4).
    #[must_use]
    pub fn filter(&self) -> Option<&crate::filter::Filter> {
        self.filter.as_ref()
    }

    /// Set or, with `None`, remove it — replaced rather than merged.
    pub fn set_filter(&mut self, filter: Option<crate::filter::Filter>) {
        self.filter = filter;
    }

    /// Every row the filter hides, in order; empty without a filter. Matching is on what a cell
    /// displays, which needs the epoch and the document's locale.
    #[must_use]
    pub fn hidden_rows(
        &self,
        null_date: i64,
        locale: Option<&grind_core::locale::Locale>,
    ) -> Vec<u32> {
        self.filter
            .as_ref()
            .map_or_default(|f| f.hidden_rows(self, null_date, locale))
    }

    /// Whether one row is hidden by the filter, without building the whole list.
    #[must_use]
    pub(crate) fn row_hidden(
        &self,
        row: u32,
        null_date: i64,
        locale: Option<&grind_core::locale::Locale>,
    ) -> bool {
        self.filter
            .as_ref()
            .is_some_and(|f| f.hides(self, row, null_date, locale))
    }

    /// The column's width, or `None` when it is drawn at the shell's default.
    pub fn col_width(&self, col: u32) -> Option<&str> {
        self.col_widths.get(&col).map(String::as_str)
    }

    pub fn row_height(&self, row: u32) -> Option<&str> {
        self.row_heights.get(&row).map(String::as_str)
    }

    /// Set or, with `None`, clear a column's width; an empty string clears too.
    pub fn set_col_width(&mut self, col: u32, width: Option<String>) {
        match width {
            Some(w) => self.col_widths.insert(col, w),
            None => self.col_widths.remove(&col),
        };
    }

    /// Set a height chosen for the row, or with `None` clear it.
    pub fn set_row_height(&mut self, row: u32, height: Option<String>) {
        self.measured_rows.remove(&row);
        match height {
            Some(h) => self.row_heights.insert(row, h),
            None => self.row_heights.remove(&row),
        };
    }

    /// Give the row a height that measures its content ([`Sheet::row_measured`]).
    pub fn set_row_measured(&mut self, row: u32, height: String) {
        self.row_heights.insert(row, height);
        self.measured_rows.insert(row);
    }

    /// What a row's style says of it, as a writer pools them; `None` where it needs none.
    #[must_use]
    pub(crate) fn row_look(&self, row: u32) -> Option<TrackLook<'_>> {
        let look = TrackLook {
            size: self.row_height(row),
            measured: self.row_measured(row),
            breaks: self.print.row_breaks.contains(&row),
        };
        (look.size.is_some() || look.breaks).then_some(look)
    }

    /// [`Sheet::row_look`] of a column.
    #[must_use]
    pub(crate) fn col_look(&self, col: u32) -> Option<TrackLook<'_>> {
        let look = TrackLook {
            size: self.col_width(col),
            measured: false,
            breaks: self.print.col_breaks.contains(&col),
        };
        (look.size.is_some() || look.breaks).then_some(look)
    }

    /// Whether the row's height measures its content, which may outgrow it.
    #[must_use]
    pub fn row_measured(&self, row: u32) -> bool {
        self.measured_rows.contains(&row)
    }

    /// Every row whose height measures its content, in order.
    pub fn measured_rows(&self) -> impl Iterator<Item = u32> + '_ {
        self.measured_rows.iter().copied()
    }

    /// Every sized column, in order — what a renderer's prefix sums and the writer's pool
    /// both walk.
    pub fn col_widths(&self) -> impl Iterator<Item = (u32, &str)> {
        self.col_widths.iter().map(|(c, w)| (*c, w.as_str()))
    }

    pub fn row_heights(&self) -> impl Iterator<Item = (u32, &str)> {
        self.row_heights.iter().map(|(r, h)| (*r, h.as_str()))
    }

    /// Whether this column is hidden by hand.
    #[must_use]
    pub fn col_hidden(&self, col: u32) -> bool {
        self.hidden_cols.contains(&col)
    }

    /// Set or clear a column's manual hidden state.
    pub fn set_col_hidden(&mut self, col: u32, hidden: bool) {
        if hidden {
            self.hidden_cols.insert(col)
        } else {
            self.hidden_cols.remove(&col)
        };
    }

    /// Every column hidden by hand, in order.
    pub fn hidden_cols(&self) -> impl Iterator<Item = u32> + '_ {
        self.hidden_cols.iter().copied()
    }

    /// Whether this row is hidden by hand, as distinct from `Sheet::row_hidden`'s filter answer.
    #[must_use]
    pub fn row_manually_hidden(&self, row: u32) -> bool {
        self.manually_hidden_rows.contains(&row)
    }

    /// Set or clear a row's manual hidden state.
    pub fn set_row_hidden(&mut self, row: u32, hidden: bool) {
        if hidden {
            self.manually_hidden_rows.insert(row)
        } else {
            self.manually_hidden_rows.remove(&row)
        };
    }

    /// Every row hidden by hand, in order.
    pub fn manually_hidden_rows(&self) -> impl Iterator<Item = u32> + '_ {
        self.manually_hidden_rows.iter().copied()
    }

    pub fn formula(&self, pos: Pos) -> Option<&str> {
        self.formulas.get(&pos).map(String::as_str)
    }

    pub fn set_formula(&mut self, pos: Pos, formula: String) {
        self.formulas.insert(pos, formula);
    }

    /// Leave the cached value, drop the formula — the cell becomes an ordinary value cell.
    pub fn clear_formula(&mut self, pos: Pos) {
        self.formulas.remove(&pos);
    }

    #[must_use]
    pub fn formula_count(&self) -> usize {
        self.formulas.len()
    }

    /// Every formula in the sheet, in address order — what a full recalculation walks.
    pub fn formulas(&self) -> impl Iterator<Item = (Pos, &str)> {
        self.formulas.iter().map(|(pos, f)| (*pos, f.as_str()))
    }

    #[must_use]
    pub fn kind(&self, pos: Pos) -> Option<NumberKind> {
        self.kinds.get(&pos).copied()
    }

    pub fn set_kind(&mut self, pos: Pos, kind: NumberKind) {
        self.kinds.insert(pos, kind);
    }

    /// Set or, with `None`, remove a cell's kind.
    pub fn put_kind(&mut self, pos: Pos, kind: Option<NumberKind>) {
        match kind {
            Some(kind) => self.kinds.insert(pos, kind),
            None => self.kinds.remove(&pos),
        };
    }

    /// Every date or time cell, in address order.
    pub fn kinds(&self) -> impl Iterator<Item = (Pos, NumberKind)> {
        self.kinds.iter().map(|(pos, kind)| (*pos, *kind))
    }

    /// The cell's number format, or `None` when it is displayed as its plain value.
    #[must_use]
    pub fn format(&self, pos: Pos) -> Option<&Format> {
        self.formats.get(&pos).map(|f| &**f)
    }

    /// [`Sheet::format`] to give to other cells.
    pub(crate) fn format_shared(&self, pos: Pos) -> Option<Arc<Format>> {
        self.formats.get(&pos).cloned()
    }

    pub fn set_format(&mut self, pos: Pos, format: Format) {
        self.formats.insert(pos, Arc::new(format));
    }

    /// [`Sheet::set_format`] with a format other cells may hold too.
    pub fn set_format_shared(&mut self, pos: Pos, format: Arc<Format>) {
        self.formats.insert(pos, format);
    }

    /// Back to the plain spelling of the value — ODF's "General", which is no data style at all.
    pub(crate) fn clear_format(&mut self, pos: Pos) {
        self.formats.remove(&pos);
    }

    /// The cell's styling, or `None` when it is drawn plainly.
    #[must_use]
    pub fn style(&self, pos: Pos) -> Option<&CellStyle> {
        self.styles.get(&pos).map(|s| &**s)
    }

    /// [`Sheet::style`] to give to other cells.
    pub(crate) fn style_shared(&self, pos: Pos) -> Option<Arc<CellStyle>> {
        self.styles.get(&pos).cloned()
    }

    /// A style that sets nothing is stored as none, so "plain" has one spelling.
    pub fn set_style(&mut self, pos: Pos, style: CellStyle) {
        self.set_style_shared(pos, Arc::new(style));
    }

    /// [`Sheet::set_style`] with a style other cells may hold too.
    pub fn set_style_shared(&mut self, pos: Pos, style: Arc<CellStyle>) {
        if style.is_plain() {
            self.styles.remove(&pos)
        } else {
            self.styles.insert(pos, style)
        };
    }

    pub(crate) fn clear_style(&mut self, pos: Pos) {
        self.styles.remove(&pos);
    }

    /// Every styled cell, in address order.
    pub fn styles(&self) -> impl Iterator<Item = (Pos, &CellStyle)> {
        self.styles.iter().map(|(pos, s)| (*pos, &**s))
    }

    /// Every formatted cell, in address order — what the writer pools into styles.
    pub fn formats(&self) -> impl Iterator<Item = (Pos, &Format)> {
        self.formats.iter().map(|(pos, f)| (*pos, &**f))
    }

    #[must_use]
    pub fn get(&self, pos: Pos) -> CellValue {
        self.cols
            .get(pos.col as usize)
            .map_or(CellValue::Empty, |c| c.get(pos.row))
    }

    pub fn set(&mut self, pos: Pos, value: CellValue) {
        let col = pos.col as usize;
        // Clearing a cell in a column that does not exist writes nothing.
        if value.is_empty() && col >= self.cols.len() {
            return;
        }
        if col >= self.cols.len() {
            self.cols.resize_with(col + 1, Column::default);
        }
        self.cols[col].set(pos.row, value);
        while self.cols.last().is_some_and(Column::is_empty) {
            self.cols.pop();
        }
    }

    /// `count` empty rows before row `at`: every cell, formula, format, style, comment and row
    /// setting from there down moves with its row. Merges, array formulas, checkboxes and the filter are moved
    /// by the caller's own actions.
    pub fn insert_rows(&mut self, at: u32, count: u32) {
        let moved = Move {
            columns: false,
            at,
            count,
            inserted: true,
        };
        self.origin.shift(moved);
        for column in &mut self.cols {
            column.insert_rows(at, count);
        }
        let down = |row: u32| moved.after(row);
        shift_keys(&mut self.formulas, |p| Some(Pos::new(down(p.row)?, p.col)));
        shift_keys(&mut self.kinds, |p| Some(Pos::new(down(p.row)?, p.col)));
        shift_keys(&mut self.formats, |p| Some(Pos::new(down(p.row)?, p.col)));
        shift_keys(&mut self.styles, |p| Some(Pos::new(down(p.row)?, p.col)));
        shift_keys(&mut self.comments, |p| Some(Pos::new(down(p.row)?, p.col)));
        shift_keys(&mut self.links, |p| Some(Pos::new(down(p.row)?, p.col)));
        shift_keys(&mut self.row_heights, down);
        self.measured_rows = self.measured_rows.iter().filter_map(|r| down(*r)).collect();
        self.manually_hidden_rows = (self.manually_hidden_rows.iter())
            .filter_map(|r| down(*r))
            .collect();
    }

    /// Rows `at..at + count` taken out, everything after them moved up. What the rows held is
    /// dropped, so the caller clears them first; the dates and times read from the file without a
    /// format of their own (`kinds`) have no edit of their own, so they come back to be restored
    /// on undo.
    pub fn remove_rows(&mut self, at: u32, count: u32) -> Vec<(Pos, NumberKind)> {
        let moved = Move {
            columns: false,
            at,
            count,
            inserted: false,
        };
        self.origin.shift(moved);
        let after = at.saturating_add(count);
        let gone: Vec<(Pos, NumberKind)> = self
            .kinds
            .iter()
            .filter(|(p, _)| (at..after).contains(&p.row))
            .map(|(p, k)| (*p, *k))
            .collect();
        for column in &mut self.cols {
            column.remove_rows(at, count);
        }
        let up = |row: u32| moved.after(row);
        shift_keys(&mut self.formulas, |p| Some(Pos::new(up(p.row)?, p.col)));
        shift_keys(&mut self.kinds, |p| Some(Pos::new(up(p.row)?, p.col)));
        shift_keys(&mut self.formats, |p| Some(Pos::new(up(p.row)?, p.col)));
        shift_keys(&mut self.styles, |p| Some(Pos::new(up(p.row)?, p.col)));
        shift_keys(&mut self.comments, |p| Some(Pos::new(up(p.row)?, p.col)));
        shift_keys(&mut self.links, |p| Some(Pos::new(up(p.row)?, p.col)));
        shift_keys(&mut self.row_heights, up);
        self.measured_rows = self.measured_rows.iter().filter_map(|r| up(*r)).collect();
        self.manually_hidden_rows = self
            .manually_hidden_rows
            .iter()
            .filter_map(|r| up(*r))
            .collect();
        gone
    }

    /// `count` empty columns before column `at`: [`Sheet::insert_rows`] sideways.
    pub fn insert_cols(&mut self, at: u32, count: u32) {
        let moved = Move {
            columns: true,
            at,
            count,
            inserted: true,
        };
        self.origin.shift(moved);
        let index = at as usize;
        if index < self.cols.len() {
            let empty = std::iter::repeat_with(Column::default).take(count as usize);
            self.cols.splice(index..index, empty);
        }
        let right = |col: u32| moved.after(col);
        shift_keys(&mut self.formulas, |p| Some(Pos::new(p.row, right(p.col)?)));
        shift_keys(&mut self.kinds, |p| Some(Pos::new(p.row, right(p.col)?)));
        shift_keys(&mut self.formats, |p| Some(Pos::new(p.row, right(p.col)?)));
        shift_keys(&mut self.styles, |p| Some(Pos::new(p.row, right(p.col)?)));
        shift_keys(&mut self.comments, |p| Some(Pos::new(p.row, right(p.col)?)));
        shift_keys(&mut self.links, |p| Some(Pos::new(p.row, right(p.col)?)));
        shift_keys(&mut self.col_widths, right);
        self.hidden_cols = self.hidden_cols.iter().filter_map(|c| right(*c)).collect();
    }

    /// Columns `at..at + count` taken out: [`Sheet::remove_rows`] sideways.
    pub fn remove_cols(&mut self, at: u32, count: u32) -> Vec<(Pos, NumberKind)> {
        let moved = Move {
            columns: true,
            at,
            count,
            inserted: false,
        };
        self.origin.shift(moved);
        let after = at.saturating_add(count);
        let gone: Vec<(Pos, NumberKind)> = self
            .kinds
            .iter()
            .filter(|(p, _)| (at..after).contains(&p.col))
            .map(|(p, k)| (*p, *k))
            .collect();
        let len = self.cols.len();
        self.cols
            .drain((at as usize).min(len)..(after as usize).min(len));
        let left = |col: u32| moved.after(col);
        shift_keys(&mut self.formulas, |p| Some(Pos::new(p.row, left(p.col)?)));
        shift_keys(&mut self.kinds, |p| Some(Pos::new(p.row, left(p.col)?)));
        shift_keys(&mut self.formats, |p| Some(Pos::new(p.row, left(p.col)?)));
        shift_keys(&mut self.styles, |p| Some(Pos::new(p.row, left(p.col)?)));
        shift_keys(&mut self.comments, |p| Some(Pos::new(p.row, left(p.col)?)));
        shift_keys(&mut self.links, |p| Some(Pos::new(p.row, left(p.col)?)));
        shift_keys(&mut self.col_widths, left);
        self.hidden_cols = self.hidden_cols.iter().filter_map(|c| left(*c)).collect();
        gone
    }

    /// One past the last row holding anything — a value, a formula, a date kind, a number format
    /// or a cell style. `odf::write` emits exactly this rectangle, so a narrower answer would drop
    /// a style or a formula past the last value on save (a styled blank, or a hand-written `cell
    /// B5 "=SUM(…)"` with no cached value). Each side table is ordered by row, so its last key
    /// gives its last row.
    pub fn used_rows(&self) -> u32 {
        let values = self.cols.iter().map(Column::len).max().unwrap_or(0);
        let extra = self
            .side_tables()
            .filter_map(|last| last.map(|pos| pos.row + 1))
            .max()
            .unwrap_or(0);
        values.max(extra)
    }

    /// The rows [`Sheet::used_rows`] counts up to that hold anything themselves, as runs.
    pub(crate) fn rows_in_use(&self) -> Vec<std::ops::Range<u32>> {
        let positions = (self.formulas.keys())
            .chain(self.kinds.keys())
            .chain(self.formats.keys())
            .chain(self.styles.keys())
            .chain(self.checkboxes.keys())
            .chain(self.comments.keys())
            .map(|pos| pos.row..pos.row + 1);
        let merges = self.merges();
        let merges = merges.map(|(anchor, span)| anchor.row..span.end(anchor).row + 1);
        let values = self.cols.iter().flat_map(Column::occupied);
        let mut rows: Vec<_> = positions.chain(merges).chain(values).collect();
        rows.sort_unstable_by_key(|run| run.start);
        let mut out: Vec<std::ops::Range<u32>> = Vec::new();
        for run in rows {
            match out.last_mut() {
                Some(last) if run.start <= last.end => last.end = last.end.max(run.end),
                _ => out.push(run),
            }
        }
        out
    }

    /// One past the last column holding anything — [`Sheet::used_rows`]'s twin, same reason.
    #[must_use]
    pub fn used_cols(&self) -> u32 {
        let extra = [
            self.formulas.keys().map(|pos| pos.col).max(),
            self.kinds.keys().map(|pos| pos.col).max(),
            self.formats.keys().map(|pos| pos.col).max(),
            self.styles.keys().map(|pos| pos.col).max(),
            self.merges()
                .map(|(anchor, span)| span.end(anchor).col)
                .max(),
            self.checkboxes.keys().map(|pos| pos.col).max(),
            self.comments.keys().map(|pos| pos.col).max(),
        ]
        .into_iter()
        .flatten()
        .max()
        .map_or(0, |col| col + 1);
        (self.cols.len() as u32).max(extra)
    }

    /// One past the last row and column holding a value or a formula, an array formula's whole
    /// span included — what `Engine::area` bounds an open reference (`A:A`) by. Narrower than
    /// [`Sheet::used_rows`] because a styled blank contributes nothing to a function:
    /// `fdo67682-2.ods` has 94,868 of them past its data, and counting them took its
    /// recalculation from 1.8 to 8.3 seconds.
    pub(crate) fn cell_extent(&self) -> (u32, u32) {
        let values = self.cols.iter().map(Column::len).max().unwrap_or(0);
        let spans = self.matrices().map(|(anchor, span)| span.end(anchor));
        let (span_rows, span_cols) = spans.fold((0, 0), |(rows, cols), end| {
            (rows.max(end.row + 1), cols.max(end.col + 1))
        });
        let rows = self
            .formulas
            .keys()
            .next_back()
            .map_or(0, |pos| pos.row + 1)
            .max(values)
            .max(span_rows);
        let cols = self
            .formulas
            .keys()
            .map(|pos| pos.col + 1)
            .max()
            .unwrap_or(0)
            .max(self.cols.len() as u32)
            .max(span_cols);
        (rows, cols)
    }

    /// Every cell holding a value or a formula.
    pub(crate) fn holding(&self) -> BTreeSet<Pos> {
        let mut out: BTreeSet<Pos> = self.formulas.keys().copied().collect();
        for (col, column) in self.cols.iter().enumerate() {
            for row in column.occupied().flatten() {
                if !column.get(row).is_empty() {
                    out.insert(Pos::new(row, col as u32));
                }
            }
        }
        out
    }

    /// Every cell holding typed text — a text value and no formula — in reading order: what
    /// spelling checks (`doc/spelling.md`). One step per occupied cell.
    #[must_use]
    pub fn text_cells(&self) -> Vec<(Pos, String)> {
        let mut out = Vec::new();
        for (col, column) in self.cols.iter().enumerate() {
            for rows in column.occupied() {
                for row in rows {
                    let pos = Pos::new(row, col as u32);
                    if let CellValue::Text(text) = column.get(row)
                        && !self.formulas.contains_key(&pos)
                    {
                        out.push((pos, text));
                    }
                }
            }
        }
        out.sort_by_key(|(pos, _)| (pos.row, pos.col));
        out
    }

    /// Typed text in one column, for `AutoInput`'s lookup without walking unrelated columns.
    pub(crate) fn text_cells_in_column(&self, col: u32) -> Vec<(Pos, String)> {
        let Some(column) = self.cols.get(col as usize) else {
            return Vec::new();
        };
        column
            .occupied()
            .flatten()
            .filter_map(|row| {
                let pos = Pos::new(row, col);
                if self.formulas.contains_key(&pos) {
                    return None;
                }
                match column.get(row) {
                    CellValue::Text(text) => Some((pos, text)),
                    _ => None,
                }
            })
            .collect()
    }

    /// Every row holding anything ([`Sheet::used_rows`]'s rule) as sorted, disjoint ranges. The
    /// writer asks this rather than every cell: a sheet with cells at `A1` and `XFD1048576` has a
    /// used rectangle of seventeen billion cells. One step per value block and per side-table
    /// entry.
    pub fn rows_carrying(&self) -> Vec<std::ops::Range<u32>> {
        let mut ranges: Vec<std::ops::Range<u32>> = self
            .cols
            .iter()
            .flat_map(Column::occupied)
            .chain(
                self.formulas
                    .keys()
                    .chain(self.kinds.keys())
                    .chain(self.formats.keys())
                    .chain(self.styles.keys())
                    .map(|pos| pos.row..pos.row + 1),
            )
            // A checkbox's cell is written to hold its control, and a commented one its comment.
            .chain(self.checkboxes.keys().map(|pos| pos.row..pos.row + 1))
            .chain(self.comments.keys().map(|pos| pos.row..pos.row + 1))
            // A merge's every row is written, covered cells and all.
            .chain(
                self.merges()
                    .map(|(anchor, span)| anchor.row..span.end(anchor).row + 1),
            )
            // A blank a rule covers is written to carry it, inside the rectangle the rest of the
            // sheet spans.
            .chain(self.ruled_rows())
            .collect();
        ranges.sort_unstable_by_key(|range| range.start);
        let mut merged: Vec<std::ops::Range<u32>> = Vec::with_capacity(ranges.len());
        for range in ranges {
            match merged.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => merged.push(range),
            }
        }
        merged
    }

    /// The rows a rule covers inside the rectangle the sheet's content spans, as ranges. The
    /// writer spells the cells past it as repeated ones (`doc/ods-format.md` §3.6).
    fn ruled_rows(&self) -> Vec<std::ops::Range<u32>> {
        if self.rules.is_empty() {
            return Vec::new();
        }
        let (rows, cols) = (self.used_rows(), self.used_cols());
        self.rules
            .iter()
            .flat_map(|rule| &rule.ranges)
            .filter(|(start, _)| start.col < cols)
            .map(|(start, end)| start.row..(end.row + 1).min(rows))
            .filter(|range| !range.is_empty())
            .collect()
    }

    /// The last `Pos` of each cell-keyed side table, which is its last row.
    fn side_tables(&self) -> impl Iterator<Item = Option<Pos>> {
        [
            self.formulas.keys().next_back().copied(),
            self.kinds.keys().next_back().copied(),
            self.formats.keys().next_back().copied(),
            self.styles.keys().next_back().copied(),
            self.merges()
                .map(|(anchor, span)| span.end(anchor))
                .max_by_key(|pos| pos.row),
            self.checkboxes.keys().next_back().copied(),
            self.comments.keys().next_back().copied(),
        ]
        .into_iter()
    }
}

/// A row's height when it states none: `0.452cm`, what LibreOffice writes for its default 10pt
/// font.
pub const DEFAULT_ROW_MM: f64 = 4.52;

/// A column's width when it states none: LibreOffice's `2.258cm`.
pub const DEFAULT_COL_MM: f64 = 22.58;

/// `line`, cut at the most characters one thing said of a cell takes of a status bar.
fn cut(line: String) -> String {
    match line.char_indices().nth(80) {
        Some((cut, _)) => format!("{}\u{2026}", line[..cut].trim_end()),
        None => line,
    }
}

/// A link in a cell's text: ODF's `text:a` (`doc/ods-format.md` §3.10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hyperlink {
    /// The characters it is on.
    pub chars: std::ops::Range<usize>,
    /// Where it goes, as the file spells it: an address, or `#Data.B2` for a place in the document.
    pub href: String,
}

impl Hyperlink {
    /// The address as one line of a status bar, cut where it is long: what a person sees before
    /// following it.
    #[must_use]
    pub fn line(&self) -> String {
        format!("\u{2192} {}", cut(self.href.clone()))
    }

    /// `links` as `text` can hold them. One that goes nowhere, is on no characters, reaches past
    /// the end or is over another is left out. One over a line break, a tab or spaces ODF writes as
    /// an element is split there: LibreOffice loses an element in a link
    /// (`doc/ods-format.md` §3.10).
    #[must_use]
    pub fn on(text: &str, links: &[Hyperlink]) -> Vec<Hyperlink> {
        let chars: Vec<char> = text.chars().collect();
        let length = chars.len();
        let is = |at: Option<usize>, c: char| at.and_then(|at| chars.get(at)) == Some(&c);
        let edge = |at: Option<usize>| at.is_none_or(|at| at >= length) || is(at, '\n');
        let breaks: Vec<usize> = (0..length)
            .filter(|&at| match chars[at] {
                '\n' | '\t' => true,
                ' ' => [at.checked_sub(1), Some(at + 1)]
                    .into_iter()
                    .any(|beside| edge(beside) || is(beside, ' ')),
                _ => false,
            })
            .collect();
        let mut end = 0;
        let mut kept = Vec::new();
        for link in links {
            let (start, stop) = (link.chars.start, link.chars.end);
            if start < end || start >= stop || stop > length || link.href.is_empty() {
                continue;
            }
            end = stop;
            let mut from = start;
            let inside = breaks
                .iter()
                .copied()
                .filter(|at| (start..stop).contains(at));
            for at in inside.chain([stop]) {
                if from < at {
                    kept.push(Self {
                        chars: from..at,
                        href: link.href.clone(),
                    });
                }
                from = at + 1;
            }
        }
        kept
    }
}

/// A comment on a cell: ODF's `office:annotation` (`doc/ods-format.md` §3.9).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    /// What it says, a line per paragraph.
    pub text: String,
    /// `dc:creator`.
    pub author: Option<String>,
    /// `dc:date`, as the file spells it: an `xsd:dateTime` ([`Comment::is_date`]).
    pub date: Option<String>,
    /// `office:display`: drawn beside the cell always, rather than when it is pointed at.
    pub shown: bool,
}

impl Comment {
    /// Who wrote it and when, over what it says: a tooltip.
    #[must_use]
    pub fn said(&self) -> String {
        let when = self.date.as_ref().map(|date| {
            let minute: String = date.chars().take("2026-03-04T09:30".len()).collect();
            minute.replace('T', " ")
        });
        let signed: Vec<&str> = [self.author.as_deref(), when.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        if signed.is_empty() {
            return self.text.clone();
        }
        format!("{}\n{}", signed.join(", "), self.text)
    }

    /// The comment as one line of a status bar, cut where it is long: `Ada: check the rate`.
    #[must_use]
    pub fn line(&self) -> String {
        let text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let line = match &self.author {
            Some(author) => format!("{author}: {text}"),
            None => text,
        };
        cut(line)
    }

    /// Without what a file cannot hold: a carriage return is part of a line's end, and XML has no
    /// other control character but the tab.
    pub(crate) fn storable(self) -> Self {
        let clean = |text: &str| -> String {
            text.replace("\r\n", "\n")
                .replace('\r', "\n")
                .chars()
                .filter(|c| {
                    matches!(c, '\n' | '\t') || *c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}')
                })
                .collect()
        };
        let author = self.author.map(|author| clean(&author));
        Self {
            text: clean(&self.text),
            author: author.filter(|author| !author.is_empty()),
            ..self
        }
    }

    /// Whether `text` is a moment as `dc:date` spells one, `2026-03-04T09:30:00` with an optional
    /// fraction and zone — the only spelling the schema takes.
    #[must_use]
    pub fn is_date(text: &str) -> bool {
        let Some((day, time)) = text.split_once('T') else {
            return false;
        };
        let number = |s: &str, len: usize, range: std::ops::RangeInclusive<u32>| {
            s.len() == len
                && s.bytes().all(|b| b.is_ascii_digit())
                && s.parse().is_ok_and(|n: u32| range.contains(&n))
        };
        let clock = |s: &str| {
            s.split_once(':')
                .is_some_and(|(h, m)| number(h, 2, 0..=23) && number(m, 2, 0..=59))
        };
        let time = match time.strip_suffix('Z') {
            Some(local) => local,
            None => match time.rsplit_once(['+', '-']) {
                Some((local, zone)) if clock(zone) => local,
                Some(_) => return false,
                None => time,
            },
        };
        let Some((minutes, seconds)) = time.rsplit_once(':') else {
            return false;
        };
        let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, "0"));
        let mut parts = day.splitn(3, '-');
        let mut next = |len, range| parts.next().is_some_and(|s| number(s, len, range));
        next(4, 1..=9999)
            && next(2, 1..=12)
            && next(2, 1..=31)
            && crate::formula::date::parse_date(day, 0)
                .is_some_and(|serial| crate::formula::date::format_date(serial, 0) == day)
            && clock(minutes)
            && number(whole, 2, 0..=59)
            && !fraction.is_empty()
            && fraction.bytes().all(|b| b.is_ascii_digit())
    }
}

/// A checkbox drawn in a cell: ODF's `form:checkbox`, cut down to a checklist (`doc/ods-format.md`
/// §3.5). Linked, its state is the linked cell's value — ticking writes `TRUE` — and `checked` is
/// its own state only when it is linked to nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkbox {
    /// `form:linked-cell` — the cell whose value it shows and sets.
    pub link: Option<Link>,
    /// `form:current-state`, for a checkbox with no linked cell.
    pub checked: bool,
    /// `form:name`.
    pub name: Option<String>,
    /// `form:label` — the text drawn beside the box.
    pub label: Option<String>,
}

/// A cell a checkbox is linked to: on its own sheet, or on another one named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    /// The sheet, when it is not the checkbox's own.
    pub sheet: Option<String>,
    pub pos: Pos,
}

impl Link {
    /// An ODF cell address — `Checkliste.E5` — with the checkbox's own sheet folded away.
    #[must_use]
    pub fn parse(address: &str, own_sheet: &str) -> Option<Self> {
        let reference = crate::a1::parse_bracketed(&format!("[{address}]")).ok()?;
        if reference.end.is_some() {
            return None;
        }
        let cell = reference.start;
        let pos = Pos::new(cell.row?.index, cell.col?.index);
        let sheet = cell.sheet.filter(|name| name != own_sheet);
        Some(Self { sheet, pos })
    }

    /// The address as ODF writes it, always with its sheet: `Checkliste.E5`.
    #[must_use]
    pub fn address(&self, own_sheet: &str) -> String {
        let sheet = self.sheet.as_deref().unwrap_or(own_sheet);
        let mut cell = crate::a1::reference(Some(sheet), self.pos, self.pos).start;
        cell.sheet_absolute = false;
        cell.to_string()
    }
}

/// Rectangles that do not overlap, by top-left cell — a sheet's merges or its array formulas —
/// with the most rows any of them has spanned: an upper bound, never lowered on removal, so a
/// lookup reads only anchors close enough above to reach.
#[derive(Clone, Debug, Default)]
struct Spans {
    by_anchor: BTreeMap<Pos, Span>,
    tallest: u32,
}

impl Spans {
    /// The anchors from the first row a span reaching `row` could start in, up to `last`.
    fn reaching_down_to(
        &self,
        row: u32,
        last: Pos,
    ) -> std::collections::btree_map::Range<'_, Pos, Span> {
        let first = row.saturating_sub(self.tallest.saturating_sub(1));
        self.by_anchor.range(Pos::new(first, 0)..=last)
    }

    fn at(&self, pos: Pos) -> Option<(Pos, Span)> {
        self.reaching_down_to(pos.row, pos)
            .rev()
            .find(|(anchor, span)| span.contains(**anchor, pos))
            .map(|(anchor, span)| (*anchor, *span))
    }

    fn set(&mut self, anchor: Pos, span: Option<Span>) {
        match span {
            Some(span) => {
                self.tallest = self.tallest.max(span.rows);
                self.by_anchor.insert(anchor, span)
            }
            None => self.by_anchor.remove(&anchor),
        };
    }

    fn within(&self, start: Pos, end: Pos) -> Vec<(Pos, Span)> {
        self.reaching_down_to(start.row, Pos::new(end.row, u32::MAX))
            .map(|(anchor, span)| (*anchor, *span))
            .filter(|(anchor, span)| {
                let last = span.end(*anchor);
                anchor.row <= end.row
                    && last.row >= start.row
                    && anchor.col <= end.col
                    && last.col >= start.col
            })
            .collect()
    }
}

impl PartialEq for Spans {
    fn eq(&self, other: &Self) -> bool {
        self.by_anchor == other.by_anchor
    }
}

impl Serialize for Spans {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        pairs::serialize(&self.by_anchor, s)
    }
}

impl<'de> Deserialize<'de> for Spans {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let by_anchor: BTreeMap<Pos, Span> = pairs::deserialize(d)?;
        let tallest = by_anchor.values().map(|span| span.rows).max().unwrap_or(0);
        Ok(Spans { by_anchor, tallest })
    }
}

/// How far a merged range reaches from its top-left cell (rng:16102), each at least one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub cols: u32,
    pub rows: u32,
}

impl Span {
    /// The span from `start` to `end`, both inclusive, in either order.
    #[must_use]
    pub fn between(start: Pos, end: Pos) -> (Pos, Self) {
        let anchor = Pos::new(start.row.min(end.row), start.col.min(end.col));
        let span = Self {
            cols: start.col.abs_diff(end.col) + 1,
            rows: start.row.abs_diff(end.row) + 1,
        };
        (anchor, span)
    }

    /// One cell, which is no merge at all.
    #[must_use]
    pub fn is_single(&self) -> bool {
        self.cols <= 1 && self.rows <= 1
    }

    /// The bottom-right cell of the merge starting at `anchor`.
    #[must_use]
    pub fn end(&self, anchor: Pos) -> Pos {
        Pos::new(
            anchor.row.saturating_add(self.rows.max(1) - 1),
            anchor.col.saturating_add(self.cols.max(1) - 1),
        )
    }

    /// Whether the merge starting at `anchor` takes in `pos`.
    #[must_use]
    pub fn contains(&self, anchor: Pos, pos: Pos) -> bool {
        let end = self.end(anchor);
        (anchor.row..=end.row).contains(&pos.row) && (anchor.col..=end.col).contains(&pos.col)
    }
}

/// A whole spreadsheet document.
#[derive(Debug, Clone)]
pub struct Document {
    pub sheets: Vec<Sheet>,
    /// `table:named-expressions` — a name to the formula text it stands for (§5.11), keyed
    /// lower-case since names match case-insensitively. A named range is stored as its reference
    /// (`[$Sheet1.$A$1]`), so one lookup serves both.
    ///
    /// ponytail: one flat map, so a sheet-local name is visible document-wide; two colliding
    /// sheet-local names are what this gets wrong.
    pub names: BTreeMap<String, String>,
    /// How a name in [`Document::names`] was spelled, where that is not its lower-case key —
    /// what a name is written as, so `TaxRate` stays `TaxRate`.
    pub name_spellings: BTreeMap<String, String>,
    /// `HOST-NULL-DATE` (Part 4 §3.4 item 8): the epoch, as days from 1970-01-01, from
    /// `table:null-date`. Document-wide, as the spec says.
    pub null_date: i64,
    /// `HOST-NULL-YEAR` (Part 4 §3.4 item 7), from `table:null-year` — a corpus document sets
    /// 1919.
    pub null_year: i64,
    /// The document's own locale: `fo:language`/`fo:country` on the default cell style
    /// (`doc/ods-format.md` §5.2), or `None`. It decides the separators of every number shown
    /// without a locale of its own, and how typed numbers are read; a format naming a locale keeps
    /// it. LibreOffice uses the opening machine's locale instead (measured), so this is
    /// deliberately where the two differ.
    pub locale: Option<grind_core::locale::Locale>,
    /// `fo:font-size` on the default cell style — what a cell naming no size is set in — when it
    /// is not [`crate::look::DEFAULT_FONT_PT`] (`doc/ods-format.md` §5.2).
    pub default_font_size: Option<String>,
    /// Every `style:master-page` by name, as it was read: what the sheets print on.
    pub page_styles: BTreeMap<String, PageStyle>,
    /// The properties set since it was read (`App::set_meta`), applied to the file each save
    /// writes; what the file already says is read from it, not held here.
    pub meta: grind_core::odf::MetaChanges,
    /// The bytes this document was read from, if any (R6). Boxed: large and usually absent.
    pub source: Option<Box<crate::odf::source::Source>>,
    /// The projection this document was read from, if it was one (`doc/dsl.md` §3.1). A second
    /// slot because the two keep different things — XML elements beside
    /// `odf::source::Source`, an address-to-range map here — and a document has at most
    /// one.
    pub projection_source: Option<Box<grind_core::projection::Source>>,
    /// Whether the file ended in the middle, so that this is only its beginning.
    pub cut_short: bool,
    /// What has changed since. See [`Edits`].
    pub edits: Edits,
}

/// What has changed since the document was read (R6); `Provenance` says more of each sheet.
/// Filled in by [`Document::apply`], the only way a document changes.
///
/// ponytail: an undone edit stays in `cells`, so saving rewrites that cell in our spelling:
/// correct, one element of diff instead of none.
#[derive(Clone, Debug)]
pub struct Edits {
    /// Every `(sheet, position)` written to.
    pub cells: std::collections::BTreeSet<(usize, Pos)>,
    /// Whether every edit so far was a value or a formula, which is all a projection's own text
    /// can take in place.
    pub only_values: bool,
    /// Whether a named expression was added, changed or removed, so a regenerating save writes
    /// `table:named-expressions`.
    pub names: bool,
    /// Bumped by every change to a sheet's columns, rows or the sheets themselves: a shown fit
    /// ([`crate::App::show_fit`]) lasts until the next.
    pub tracks: u64,
    /// Whether the formula cells hold what they compute ([`crate::recalc`]).
    pub(crate) settled: Option<Box<crate::recalc::Settled>>,
}

impl Edits {
    /// Whether nothing in the sheets, the names or the locale was touched.
    pub(crate) fn none(&self) -> bool {
        self.only_values && self.cells.is_empty()
    }
}

impl Default for Edits {
    fn default() -> Self {
        Self {
            cells: BTreeSet::default(),
            only_values: true,
            names: false,
            tracks: 0,
            settled: None,
        }
    }
}

/// One empty sheet, for a new document. A reader builds its sheets from the file, and a file
/// declaring none stays empty.
impl Default for Document {
    fn default() -> Self {
        Self {
            sheets: vec![Sheet::new("Sheet1")],
            names: BTreeMap::new(),
            name_spellings: BTreeMap::new(),
            null_date: crate::formula::date::DEFAULT_NULL_DATE,
            null_year: crate::formula::date::DEFAULT_NULL_YEAR,
            locale: None,
            default_font_size: None,
            page_styles: BTreeMap::new(),
            meta: grind_core::odf::MetaChanges::default(),
            source: None,
            projection_source: None,
            cut_short: false,
            edits: Edits::default(),
        }
    }
}

impl Document {
    /// Resolve a named expression (§5.11), case-insensitively.
    pub fn name(&self, name: &str) -> Option<&str> {
        self.names.get(&name.to_lowercase()).map(String::as_str)
    }

    /// Remember how `name` is spelled, when that is not its key.
    pub fn name_spell(&mut self, name: &str) {
        let key = name.to_lowercase();
        if key == name {
            self.name_spellings.remove(&key);
        } else {
            self.name_spellings.insert(key, name.to_owned());
        }
    }

    /// A [`Document::names`] key as the name was spelled.
    #[must_use]
    pub(crate) fn name_spelling<'a>(&'a self, key: &'a str) -> &'a str {
        self.name_spellings.get(key).map_or(key, String::as_str)
    }

    #[must_use]
    pub fn sheet(&self, i: usize) -> Option<&Sheet> {
        self.sheets.get(i)
    }

    pub fn sheet_mut(&mut self, i: usize) -> Option<&mut Sheet> {
        self.sheets.get_mut(i)
    }

    /// The whole document as plain text, for search rather than display: each sheet's name on a
    /// line, then a line per row holding a value, its values as they display, separated by tabs.
    /// Only cells holding a value are visited, so a wide, sparse sheet costs what it holds.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        for sheet in &self.sheets {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&sheet.name);
            let mut rows: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
            for (col, column) in sheet.cols.iter().enumerate() {
                for row in column.occupied().flatten() {
                    rows.entry(row).or_default().push(col as u32);
                }
            }
            for (row, cols) in rows {
                out.push('\n');
                for (i, col) in cols.into_iter().enumerate() {
                    if i > 0 {
                        out.push('\t');
                    }
                    let pos = Pos::new(row, col);
                    out.push_str(&crate::render_in(
                        sheet,
                        pos,
                        self.null_date,
                        self.locale.as_ref(),
                    ));
                }
            }
        }
        out
    }
}

/// Re-key `map` by `to`, dropping what it maps to `None`.
fn shift_keys<K: Ord + Copy, V>(map: &mut BTreeMap<K, V>, to: impl Fn(K) -> Option<K>) {
    *map = std::mem::take(map)
        .into_iter()
        .filter_map(|(k, v)| Some((to(k)?, v)))
        .collect();
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn a_link_reads_and_writes_libreoffices_spelling() {
        let own = Link::parse("Checkliste.E5", "Checkliste").unwrap();
        assert_eq!(
            own,
            Link {
                sheet: None,
                pos: Pos::new(4, 4)
            }
        );
        assert_eq!(own.address("Checkliste"), "Checkliste.E5");
        let other = Link::parse("'Q3 Actuals'.B2", "Checkliste").unwrap();
        assert_eq!(other.sheet.as_deref(), Some("Q3 Actuals"));
        assert_eq!(other.address("Checkliste"), "'Q3 Actuals'.B2");
        assert_eq!(Link::parse("Checkliste.E5:E6", "x"), None);
    }
}
