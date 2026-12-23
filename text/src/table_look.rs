// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a table looks like — its column widths, its cells' styles and its heading rows — read for
//! showing and printing (`doc/pdf-export.md`): a side table by table name beside the model's
//! blocks. The heading rows, the column shares and which rows and columns there are can be set and
//! are written; a save carries the file's own table styles out (R6).
//!
//! Read from `style:table-properties`' width, margins and `table:align`,
//! `style:table-column-properties`' `style:column-width` (rng:13627),
//! `style:table-cell-properties`' `fo:background-color`, borders, padding,
//! `style:border-line-width*` and `style:vertical-align` (rng:13710), and
//! `table:table-header-rows` (rng:13931). Where a border is drawn and what room it takes is
//! Writer's, measured (`doc/odt-format.md` §5c fact 18).

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

/// One cell's style: its fill, four borders (top, right, bottom, left; ODF's three-part form
/// verbatim), padding in millimetres in the same order, and vertical alignment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellLook {
    pub background: Option<String>,
    pub border: [Option<String>; 4],
    /// A `double` border's three widths in millimetres per side — `style:border-line-width`: inner
    /// line, gap, outer line.
    pub line_widths: [Option<[f64; 3]>; 4],
    pub padding: [f64; 4],
    pub vertical_align: Option<String>,
}

/// One table's look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableLook {
    /// Each declared column's share of the table's width, in no unit ([`shares`]).
    pub columns: Vec<f64>,
    /// The rows inside `table:table-header-rows`, repeated at the top of every page the table
    /// continues on.
    pub header_rows: BTreeSet<u32>,
    /// Each styled cell's look, by `(row, column)`.
    pub cells: HashMap<(u32, u32), CellLook>,
    /// The rows whose style says `fo:keep-together="always"`: never split across pages
    /// (`doc/odt-format.md` §5c fact 25).
    pub kept_rows: BTreeSet<u32>,
    /// Each row's least height in millimetres, where its style states one. A stated exact height
    /// (`style:row-height`) is taken as a least one: text a row cannot hold is shown, not clipped.
    pub row_heights: HashMap<u32, f64>,
    /// How many rows the table has, which is where its bottom border goes.
    pub rows: u32,
    /// The room each border across the table takes, in points, from the one above its first row
    /// to the one under its last ([`TableLook::settle_bands`]).
    pub bands: Vec<f64>,
    /// Where its table style places it across the page, if it has one.
    pub placement: Option<Placement>,
    /// Where its rows and columns are in its file, once some were put in or taken out.
    pub lines: Option<Lines>,
}

/// A table style's `style:table-properties`: `table:align`, `style:width` and the side margins,
/// lengths in millimetres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placement {
    /// `table:align` as spelled; absent reads as `margins`.
    pub align: Option<String>,
    pub width: Option<f64>,
    pub margin_left: f64,
    pub margin_right: f64,
}

impl Placement {
    /// The table's left edge from the text area's and its width, in points, across a text area
    /// `column` points wide (`doc/odt-format.md` §5c fact 26). `None` for `margins` with nothing
    /// to say, which is the whole text area.
    #[must_use]
    pub fn span(&self, column: f64) -> Option<(f64, f64)> {
        let pt = grind_core::page::pt;
        let width = self.width.map(pt).filter(|w| *w > 0.0);
        match (self.align.as_deref(), width) {
            (Some("left"), Some(width)) => Some((pt(self.margin_left), width)),
            (Some("right"), Some(width)) => Some((column - width, width)),
            (Some("center"), Some(width)) => Some(((column - width) / 2.0, width)),
            _ if self.margin_left == 0.0 && self.margin_right == 0.0 => None,
            _ => {
                let left = pt(self.margin_left);
                Some((left, (column - left - pt(self.margin_right)).max(1.0)))
            }
        }
    }
}

/// The width a column style states: `style:column-width` in millimetres, and the number before the
/// `*` of `style:rel-column-width`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColumnWidth {
    pub fixed: Option<f64>,
    pub relative: Option<f64>,
}

/// The columns' shares of their table's width, as Writer divides it (`doc/odt-format.md` §5c fact
/// 100): by their relative widths where every column states one, equally where only some do, else
/// by the fixed ones, a column stating none as narrow as the narrowest.
#[must_use]
pub fn shares(columns: &[ColumnWidth]) -> Vec<f64> {
    if columns.iter().any(|column| column.relative.is_some()) {
        let relative: Option<Vec<f64>> = columns.iter().map(|column| column.relative).collect();
        return relative.unwrap_or_else(|| vec![1.0; columns.len()]);
    }
    let least = columns
        .iter()
        .filter_map(|column| column.fixed)
        .reduce(f64::min)
        .unwrap_or(1.0);
    columns
        .iter()
        .map(|column| column.fixed.unwrap_or(least))
        .collect()
}

/// Whether two tables' columns divide them alike, to within what `style:rel-column-width`'s whole
/// numbers can say. No shares are equal ones.
#[must_use]
pub fn same_shares(one: &[f64], other: &[f64]) -> bool {
    let count = one.len().max(other.len());
    let part = |shares: &[f64], i: usize| {
        let total: f64 = shares.iter().sum();
        if total > 0.0 {
            shares.get(i).copied().unwrap_or(0.0) / total
        } else {
            1.0 / count as f64
        }
    };
    (0..count).all(|i| (part(one, i) - part(other, i)).abs() < 1e-4)
}

/// The four sides of a cell, in [`CellLook::border`]'s order.
pub const TOP: usize = 0;
pub const RIGHT: usize = 1;
pub const BOTTOM: usize = 2;
pub const LEFT: usize = 3;

/// One side of a cell's border as Writer draws it, in points: the band it occupies and its lines,
/// each `(offset, width)` from the band's outside edge, the outer line first.
#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub color: String,
    pub thickness: f64,
    pub lines: Vec<(f64, f64)>,
}

impl Edge {
    /// This border with its lines the other way round, as Writer draws a cell's down its sides
    /// (§5c fact 18).
    #[must_use]
    pub fn turned(mut self) -> Edge {
        self.lines = (self.lines.iter().rev())
            .map(|&(offset, width)| (self.thickness - offset - width, width))
            .collect();
        self
    }
}

impl CellLook {
    /// `side`'s border, or `None` where nothing is drawn (`none`, zero width, or not ODF's three
    /// parts). A `double` border is as thick as its three widths together, three equal thirds
    /// where it states none.
    #[must_use]
    pub fn edge(&self, side: usize) -> Option<Edge> {
        let border = self.border.get(side)?.as_deref()?;
        let (width, style, color) = grind_core::style::border_parts(border)?;
        if width <= 0.0 || style == "none" || style == "hidden" {
            return None;
        }
        let pt = |mm: f64| mm * 72.0 / 25.4;
        let (thickness, lines) = match (style, self.line_widths.get(side).copied().flatten()) {
            ("double", Some([inner, gap, outer])) => {
                let (inner, gap, outer) = (pt(inner), pt(gap), pt(outer));
                (
                    outer + gap + inner,
                    vec![(0.0, outer), (outer + gap, inner)],
                )
            }
            ("double", None) => (
                width,
                vec![(0.0, width / 3.0), (width * 2.0 / 3.0, width / 3.0)],
            ),
            _ => (width, vec![(0.0, width)]),
        };
        Some(Edge {
            color: color.to_owned(),
            thickness,
            lines,
        })
    }
}

impl TableLook {
    /// The look of the cell at `row`, `column`, if its style says anything.
    #[must_use]
    pub fn cell(&self, row: u32, column: u32) -> Option<&CellLook> {
        self.cells.get(&(row, column))
    }

    /// Work out [`bands`](Self::bands) for a table of `cells`: Writer draws one band between two
    /// rows, as thick as the thickest border of a cell that ends or starts there, and starts every
    /// cell under it level (`doc/odt-format.md` §5c facts 18 and 102).
    pub fn settle_bands<'a>(&mut self, cells: impl Iterator<Item = &'a crate::Cell>) {
        let mut bands: Vec<f64> = Vec::new();
        for cell in cells {
            let end = cell.row.saturating_add(cell.rows_spanned.max(1)) as usize;
            if bands.len() <= end {
                bands.resize(end + 1, 0.0);
            }
            let look = self.cells.get(&(cell.row, cell.column));
            for (at, side) in [(cell.row as usize, TOP), (end, BOTTOM)] {
                if let Some(edge) = look.and_then(|look| look.edge(side)) {
                    bands[at] = bands[at].max(edge.thickness);
                }
            }
        }
        self.bands = bands;
    }

    /// The room for borders inside `cell` above its text and below it: the band above its row,
    /// and in the table's last row the one under the table.
    #[must_use]
    pub fn room(&self, cell: &crate::Cell) -> (f64, Option<f64>) {
        let end = cell.row.saturating_add(cell.rows_spanned.max(1)) as usize;
        let above = self.bands.get(cell.row as usize).copied();
        let below = (end + 1 >= self.bands.len()).then(|| self.bands.get(end).copied());
        (above.unwrap_or(0.0), below.map(Option::unwrap_or_default))
    }

    /// Make the lines along `axis` be `lines`, each one there was, or, `true`, a new one like it;
    /// `heading` says whether the new ones are heading rows.
    pub(crate) fn set_lines(&mut self, axis: Axis, lines: &[(u32, bool)], heading: bool) {
        /// What each position held, where it is now.
        fn moved<V: Clone>(
            held: &HashMap<(u32, u32), V>,
            axis: Axis,
            lines: &[(u32, bool)],
        ) -> HashMap<(u32, u32), V> {
            let mut by_line: HashMap<u32, Vec<(u32, &V)>> = HashMap::new();
            for (at, value) in held {
                let (along, across) = axis.turn(*at);
                by_line.entry(along).or_default().push((across, value));
            }
            (0..)
                .zip(lines)
                .flat_map(|(now, (old, _))| {
                    let held = by_line.get(old).into_iter().flatten();
                    held.map(move |(across, value)| (axis.turn((now, *across)), (*value).clone()))
                })
                .collect()
        }
        let mut held = self.lines.take().unwrap_or_default();
        let own = match axis {
            Axis::Rows => &mut held.rows,
            Axis::Columns => &mut held.columns,
        };
        *own = (lines.iter())
            .map(|(old, new)| {
                let line = Lines::line(own, *old);
                Line {
                    new: line.new || *new,
                    ..line
                }
            })
            .collect();
        held.cells = moved(&held.cells, axis, lines);
        self.lines = Some(held);
        self.cells = moved(&self.cells, axis, lines);
        if axis == Axis::Rows {
            let of = |held: &dyn Fn(u32) -> bool, new: Option<bool>| {
                let now = (0..).zip(lines);
                now.filter(|(_, (old, is_new))| match new {
                    Some(new) if *is_new => new,
                    _ => held(*old),
                })
                .map(|(now, _)| now)
                .collect::<BTreeSet<u32>>()
            };
            let header_rows = of(&|row| self.header_rows.contains(&row), Some(heading));
            let kept_rows = of(&|row| self.kept_rows.contains(&row), None);
            (self.header_rows, self.kept_rows) = (header_rows, kept_rows);
            self.row_heights = (0..)
                .zip(lines)
                .filter_map(|(now, (old, _))| Some((now, *self.row_heights.get(old)?)))
                .collect();
            self.rows = lines.len() as u32;
        }
    }

    /// Have the cell at `to` look as the one at `from` does, and be it in the file.
    pub(crate) fn stand_in(&mut self, from: (u32, u32), to: (u32, u32)) {
        match self.cells.get(&from).cloned() {
            Some(look) => self.cells.insert(to, look),
            None => self.cells.remove(&to),
        };
        let held = self.lines.get_or_insert_default();
        let (at, _) = held.cell(from.0, from.1);
        held.cells.insert(to, at);
    }
}

/// Whether an edit is about a table's rows or its columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Rows,
    Columns,
}

impl Axis {
    /// The rows or columns `cell` covers, and then those of the other kind.
    pub(crate) fn of(self, cell: &crate::Cell) -> [Range<u32>; 2] {
        let rows = cell.row..cell.row + cell.rows_spanned.max(1);
        let columns = cell.column..cell.column + cell.columns_spanned.max(1);
        match self {
            Axis::Rows => [rows, columns],
            Axis::Columns => [columns, rows],
        }
    }

    /// The cell of `table` covering those.
    pub(crate) fn cell(self, table: &str, [along, across]: [Range<u32>; 2]) -> crate::Cell {
        let (rows, columns) = match self {
            Axis::Rows => (along, across),
            Axis::Columns => (across, along),
        };
        crate::Cell {
            rows_spanned: rows.len() as u32,
            columns_spanned: columns.len() as u32,
            ..crate::Cell::new(table, rows.start, columns.start)
        }
    }

    /// A row and a column as the line along the axis and the one across it, and back.
    pub(crate) fn turn(self, (one, other): (u32, u32)) -> (u32, u32) {
        match self {
            Axis::Rows => (one, other),
            Axis::Columns => (other, one),
        }
    }
}

/// A row or column of a table: the one of the file it is, or, `new`, the one it looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub like: u32,
    pub new: bool,
}

/// Where the rows and columns of a table that was given some, or lost some, are in its file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lines {
    rows: Vec<Line>,
    columns: Vec<Line>,
    /// The cells that are not where their row and column were.
    cells: HashMap<(u32, u32), (u32, u32)>,
}

impl Lines {
    #[must_use]
    pub fn row(&self, at: u32) -> Line {
        Self::line(&self.rows, at)
    }

    #[must_use]
    pub fn column(&self, at: u32) -> Line {
        Self::line(&self.columns, at)
    }

    /// The position in the file of the cell at `row`, `column`, and whether that one is new.
    #[must_use]
    pub fn cell(&self, row: u32, column: u32) -> ((u32, u32), bool) {
        let (down, right) = (self.row(row), self.column(column));
        let at = self.cells.get(&(row, column)).copied();
        (at.unwrap_or((down.like, right.like)), down.new || right.new)
    }

    /// Whether columns, and not only rows, came or went.
    pub(crate) fn has_columns(&self) -> bool {
        !self.columns.is_empty()
    }

    fn line(lines: &[Line], at: u32) -> Line {
        let own = Line {
            like: at,
            new: false,
        };
        lines.get(at as usize).copied().unwrap_or(own)
    }
}

#[cfg(test)]
mod tests {
    use super::{CellLook, ColumnWidth, Edge, LEFT, Placement, RIGHT, TOP, same_shares, shares};

    #[test]
    fn columns_divide_the_table_as_writer_divides_it() {
        let fixed = |mm: f64| ColumnWidth {
            fixed: Some(mm),
            relative: None,
        };
        let both = |mm: f64, share: f64| ColumnWidth {
            fixed: Some(mm),
            relative: Some(share),
        };
        let none = ColumnWidth::default();
        assert_eq!(shares(&[none, none]), [1.0, 1.0]);
        assert_eq!(
            shares(&[fixed(20.0), fixed(60.0), none]),
            [20.0, 60.0, 20.0]
        );
        assert_eq!(
            shares(&[none, fixed(60.0), fixed(20.0)]),
            [20.0, 60.0, 20.0]
        );
        assert_eq!(
            shares(&[both(40.0, 100.0), both(40.0, 300.0)]),
            [100.0, 300.0]
        );
        assert_eq!(shares(&[both(40.0, 100.0), fixed(80.0)]), [1.0, 1.0]);
    }

    #[test]
    fn shares_are_the_same_in_any_unit() {
        assert!(same_shares(&[1.0, 3.0], &[42.5, 127.5]));
        assert!(same_shares(&[], &[2.0, 2.0]) && same_shares(&[], &[]));
        assert!(!same_shares(&[1.0, 3.0], &[1.0, 2.0]) && !same_shares(&[], &[1.0, 2.0]));
        assert!(!same_shares(&[1.0, 1.0], &[1.0, 1.0, 1.0]));
    }

    /// §5c fact 26's tables, on its 17 cm text area: each one's left edge and width in cm.
    #[test]
    fn a_table_sits_where_writer_puts_it() {
        let cm = |pt: f64| (pt * 2.54 / 72.0 * 100.0).round() / 100.0;
        let area = grind_core::page::pt(170.0);
        let at = |align: Option<&str>, width: f64, left: f64, right: f64| {
            let placement = Placement {
                align: align.map(str::to_owned),
                width: Some(width * 10.0),
                margin_left: left * 10.0,
                margin_right: right * 10.0,
            };
            placement.span(area).map(|(x, w)| (cm(x), cm(w)))
        };
        assert_eq!(at(Some("left"), 10.0, 2.0, 0.0), Some((2.0, 10.0)));
        assert_eq!(at(Some("left"), 20.0, -2.0, 0.0), Some((-2.0, 20.0)));
        assert_eq!(at(Some("center"), 10.0, 3.0, 0.0), Some((3.5, 10.0)));
        assert_eq!(at(Some("center"), 20.0, 0.0, 0.0), Some((-1.5, 20.0)));
        assert_eq!(at(Some("right"), 10.0, 0.0, 2.0), Some((7.0, 10.0)));
        assert_eq!(at(Some("margins"), 10.0, 1.0, 3.0), Some((1.0, 13.0)));
        assert_eq!(at(None, 20.0, -1.0, 0.0), Some((-1.0, 18.0)));
        assert_eq!(at(None, 10.0, 0.0, 0.0), None, "the whole area");
        assert_eq!(
            at(Some("left"), 0.0, 2.0, 0.0),
            Some((2.0, 15.0)),
            "no width is the margins"
        );
    }

    fn cell(border: &str, widths: Option<[f64; 3]>) -> CellLook {
        CellLook {
            border: std::array::from_fn(|_| Some(border.to_owned())),
            line_widths: [widths; 4],
            ..CellLook::default()
        }
    }

    #[test]
    fn nothing_is_drawn_for_no_border() {
        for border in [
            "0.5pt none #000000",
            "0.5pt hidden #000000",
            "0pt solid #000000",
            "none",
        ] {
            assert_eq!(cell(border, None).edge(TOP), None, "{border}");
        }
        assert_eq!(
            cell("1pt solid #ff0000", None).edge(LEFT),
            Some(Edge {
                color: "#ff0000".into(),
                thickness: 1.0,
                lines: vec![(0.0, 1.0)]
            })
        );
    }

    /// Across the top and bottom the outer line is outermost, down the sides the inner one; a
    /// `double` with no widths is three thirds.
    #[test]
    fn a_double_border_puts_its_lines_by_side() {
        let mm = 25.4 / 72.0;
        let lines = |look: &CellLook, side| {
            look.edge(side)
                .unwrap()
                .lines
                .iter()
                .map(|(at, width)| ((at * 1e6).round() / 1e6, (width * 1e6).round() / 1e6))
                .collect::<Vec<_>>()
        };
        let double = cell("3pt double #000000", Some([1.0 * mm, 2.0 * mm, 3.0 * mm]));
        assert_eq!(lines(&double, TOP), [(0.0, 3.0), (5.0, 1.0)]);
        assert_eq!(lines(&double, RIGHT), [(0.0, 3.0), (5.0, 1.0)]);
        let turned = double.edge(LEFT).unwrap().turned();
        assert_eq!(turned.lines.len(), 2);
        for ((at, width), wanted) in turned.lines.iter().zip([(0.0, 1.0), (3.0, 3.0)]) {
            assert!((at - wanted.0).abs() < 1e-6 && (width - wanted.1).abs() < 1e-6);
        }
        let thirds = cell("3pt double #000000", None);
        assert_eq!(lines(&thirds, TOP), [(0.0, 1.0), (2.0, 1.0)]);
    }
}
