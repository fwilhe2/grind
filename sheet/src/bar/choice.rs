// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a window offers for a selection: the columns it means, and one change to all of their bars.

use std::collections::BTreeMap;

use super::{DataBar, number};
use crate::chart::{read_shape, region};
use crate::formula::lex::{Token, lex};
use crate::model::{CellValue, Pos, Sheet};
use crate::nav::Selection;
use crate::{App, Error, Result, date_kind};

type Area = (Pos, Pos);

/// The data bars a selection is about: those there are, and one for each column that has none.
///
/// One cell, a row or a whole column stands for the columns of the table it is in, without their
/// headings and totals; any other rectangle for its own cells.
#[derive(Clone, Debug, PartialEq)]
pub struct BarChoice {
    sheet: usize,
    selection: Selection,
    /// How the first of them looks, or a new one would, over the cells of all.
    pub look: DataBar,
    /// Whether one of them exists.
    pub there: bool,
    /// Their cells, for a person.
    pub cells: String,
    /// Whether any of the cells holds a number.
    pub numbers: bool,
    /// How many columns they are.
    pub columns: usize,
    /// Whether several columns are measured together.
    pub together: bool,
}

impl BarChoice {
    pub fn at(app: &App, sheet: usize, selection: Selection) -> Result<Self> {
        let (bars, touched, new) = found(app, sheet, selection)?;
        let own = || touched.iter().map(|at| &bars[*at]);
        let ranges: Vec<Area> = (own().flat_map(|bar| &bar.ranges).chain(&new))
            .copied()
            .collect();
        let columns = by_column(&ranges).len();
        let cells = ranges
            .iter()
            .map(|(start, end)| crate::rule::range_hint(*start, *end));
        let cells = cells.collect::<Vec<_>>().join(" ");
        let state = app.state.read().unwrap();
        let numbers = (state.doc.sheet(sheet)).is_some_and(|s| {
            let any = |area: &Area| any_number(s, *area);
            ranges.iter().any(any)
        });
        let mut look = own().next().cloned().unwrap_or_else(fresh);
        look.ranges = ranges;
        Ok(BarChoice {
            sheet,
            selection,
            look,
            there: !touched.is_empty(),
            cells,
            numbers,
            columns,
            together: columns > 1 && touched.len() + new.len() == 1,
        })
    }

    /// The same selection as the document is now.
    pub fn again(&self, app: &App) -> Result<Self> {
        Self::at(app, self.sheet, self.selection)
    }

    /// Change every one of them, adding those there are not, as one undo step.
    pub fn change(&self, app: &App, change: impl Fn(&mut DataBar)) -> Result<()> {
        let (mut bars, touched, new) = found(app, self.sheet, self.selection)?;
        let look = touched.first().map_or_else(fresh, |at| bars[*at].clone());
        for at in touched {
            change(&mut bars[at]);
        }
        for area in new {
            let mut bar = DataBar {
                ranges: vec![area],
                ..look.clone()
            };
            change(&mut bar);
            bars.push(bar);
        }
        app.set_bars(self.sheet, bars)
    }

    /// How they look in words, as [`super::set_bar_line`] takes them for the same selection.
    #[must_use]
    pub fn line(&self) -> String {
        self.look.line()
    }

    /// Measure the columns together, or each by itself.
    pub fn together(&self, app: &App, together: bool) -> Result<()> {
        let now = self.again(app)?;
        let ranges = if together {
            vec![joined(&now.look.ranges)]
        } else {
            by_column(&now.look.ranges)
        };
        now.replace(app, ranges)
    }

    /// Give them other cells: `B2:B9 D2:D9`.
    pub fn over(&self, app: &App, cells: &str) -> Result<()> {
        let now = self.again(app)?;
        let areas = super::areas(app, self.sheet, cells)?;
        let apart = now.columns > 1 && !now.together;
        now.replace(
            app,
            if apart {
                by_column(&areas)
            } else {
                vec![areas]
            },
        )
    }

    /// One bar in place of all of them.
    pub(super) fn become_one(&self, app: &App, bar: &DataBar) -> Result<()> {
        let (mut bars, touched, _) = found(app, self.sheet, self.selection)?;
        let place = touched.first().copied().unwrap_or(bars.len());
        for at in touched.into_iter().rev() {
            bars.remove(at);
        }
        bars.insert(place, bar.clone());
        app.set_bars(self.sheet, bars)
    }

    /// Take them away.
    pub fn remove(&self, app: &App) -> Result<()> {
        self.replace(app, Vec::new())
    }

    /// Bars like the first of them over each of `ranges`, in place of all of them.
    fn replace(&self, app: &App, ranges: Vec<Vec<Area>>) -> Result<()> {
        let (mut bars, touched, _) = found(app, self.sheet, self.selection)?;
        let look = touched.first().map_or_else(fresh, |at| bars[*at].clone());
        let place = touched.first().copied().unwrap_or(bars.len());
        for at in touched.into_iter().rev() {
            bars.remove(at);
        }
        let new = ranges.into_iter().map(|ranges| DataBar {
            ranges,
            ..look.clone()
        });
        bars.splice(place..place, new);
        app.set_bars(self.sheet, bars)
    }
}

/// A new bar, over no cells.
fn fresh() -> DataBar {
    DataBar {
        ranges: Vec::new(),
        ..DataBar::over(Pos::new(0, 0), Pos::new(0, 0), DataBar::COLORS[0].1)
    }
}

/// The sheet's bars, which of them the selection is about, and its columns without one.
fn found(
    app: &App,
    sheet: usize,
    selection: Selection,
) -> Result<(Vec<DataBar>, Vec<usize>, Vec<Area>)> {
    let bars = app.bars(sheet)?;
    let state = app.state.read().unwrap();
    let mut areas = state
        .doc
        .sheet(sheet)
        .map_or_default(|s| columns(s, selection.rect()));
    let all = areas.iter().copied().chain([selection.rect()]);
    let all: Vec<Area> = all.collect();
    let touched: Vec<usize> = (0..bars.len())
        .filter(|at| all.iter().any(|area| bars[*at].touches(*area)))
        .collect();
    areas.retain(|area| !touched.iter().any(|at| bars[*at].touches(*area)));
    Ok((bars, touched, areas))
}

/// The cells of each column with numbers in `area`, as [`BarChoice`] finds them.
pub fn bar_columns(app: &App, sheet: usize, area: (Pos, Pos)) -> Result<Vec<(Pos, Pos)>> {
    let state = app.state.read().unwrap();
    let s = state.doc.sheet(sheet);
    Ok(columns(s.ok_or(Error::NoSuchSheet(sheet))?, area))
}

/// The columns bars from a selection are drawn in, and the selection itself where that has no number.
fn columns(s: &Sheet, (start, end): Area) -> Vec<Area> {
    let (rows, cols) = (s.used_rows(), s.used_cols());
    let cut = Pos::new(
        end.row.min(rows.saturating_sub(1)).max(start.row),
        end.col.min(cols.saturating_sub(1)).max(start.col),
    );
    let table = if start.row == 0 && end.row + 1 >= rows {
        None
    } else if start.row == end.row {
        Some(body(s, table_at(s, start)))
    } else {
        Some(body(s, (start, cut)))
    };
    let several = start.col != cut.col;
    let mut dates = Vec::new();
    let mut out = Vec::new();
    for col in start.col..=cut.col {
        let body = table.or_else(|| tallest(s, col));
        let Some(area) = body.and_then(|body| body.column(s, col)) else {
            continue;
        };
        if several && (body.is_some_and(|b| b.names == Some(col)) || dated(s, area)) {
            dates.push(area);
        } else {
            out.push(area);
        }
    }
    if out.is_empty() {
        out = dates;
    }
    if out.is_empty() {
        out.push((start, end));
    }
    out
}

/// The rows of a table between its heading and its totals.
#[derive(Clone, Copy)]
struct Body {
    first: u32,
    last: u32,
    /// The column that names the rows.
    names: Option<u32>,
}

impl Body {
    /// Its cells in one column, `None` without a number in them.
    fn column(self, s: &Sheet, col: u32) -> Option<Area> {
        let text = |row: &u32| matches!(s.get(Pos::new(*row, col)), CellValue::Text(_));
        let first = (self.first..=self.last).find(|row| !text(row))?;
        let area = (Pos::new(first, col), Pos::new(self.last, col));
        any_number(s, area).then_some(area)
    }
}

fn body(s: &Sheet, (start, end): Area) -> Body {
    let shape = read_shape(s, start, end);
    let filter = s
        .filter()
        .is_some_and(|f| f.start == start && f.contains_header);
    let header = start.row < end.row && (shape.header_row || filter);
    let first = start.row + u32::from(header);
    let mut last = end.row;
    while last > first && (start.col..=end.col).any(|col| sums_up(s, Pos::new(last, col), first)) {
        last -= 1;
    }
    Body {
        first,
        last,
        names: shape.label_column.then_some(start.col),
    }
}

/// Whether a cell's formula is over its own column from the table's first row: `SUM([.B2:.B9])`.
fn sums_up(s: &Sheet, pos: Pos, first: u32) -> bool {
    let Some(tokens) = s.formula(pos).and_then(|formula| lex(formula).ok()) else {
        return false;
    };
    tokens.iter().any(|token| {
        let Token::Ref(reference) = token else {
            return false;
        };
        let Some(end) = &reference.end else {
            return false;
        };
        let own = |col: Option<crate::formula::lex::Axis>| col.is_some_and(|c| c.index == pos.col);
        let start = &reference.start;
        let from = start.row.is_some_and(|row| row.index <= first);
        let to = (end.row).is_some_and(|row| row.index > first && row.index < pos.row);
        start.sheet.is_none() && own(start.col) && own(end.col) && from && to
    })
}

/// The table a cell is in: the filtered one, or the filled cells around it.
fn table_at(s: &Sheet, at: Pos) -> Area {
    match s.filter() {
        Some(f) if crate::rule::within(at, f.start, f.end) => (f.start, f.end),
        _ => region(s, at),
    }
}

/// Of the tables a column goes through, the one with the most rows of numbers.
fn tallest(s: &Sheet, col: u32) -> Option<Body> {
    let mut tallest: Option<Body> = None;
    let mut row = 0;
    while row < s.used_rows() {
        if number(&s.get(Pos::new(row, col))).is_none() {
            row += 1;
            continue;
        }
        let area = table_at(s, Pos::new(row, col));
        let table = body(s, area);
        if tallest.is_none_or(|most| table.last - table.first > most.last - most.first) {
            tallest = Some(table);
        }
        row = area.1.row + 1;
    }
    tallest
}

fn rows_of(s: &Sheet, (start, end): Area) -> impl Iterator<Item = Pos> {
    let last = end.row.saturating_add(1).min(s.used_rows());
    let cols = start.col..end.col.saturating_add(1).min(s.used_cols());
    cols.flat_map(move |col| (start.row..last).map(move |row| Pos::new(row, col)))
}

fn any_number(s: &Sheet, area: Area) -> bool {
    rows_of(s, area).any(|pos| number(&s.get(pos)).is_some())
}

/// Whether its numbers are dates or times.
fn dated(s: &Sheet, area: Area) -> bool {
    let first = rows_of(s, area).find(|pos| number(&s.get(*pos)).is_some());
    first.is_some_and(|pos| date_kind(s, pos).is_some())
}

/// The cells of each column by themselves, from the left.
fn by_column(areas: &[Area]) -> Vec<Vec<Area>> {
    let mut columns: BTreeMap<u32, Vec<Area>> = BTreeMap::new();
    for (start, end) in areas {
        for col in start.col..=end.col {
            let area = (Pos::new(start.row, col), Pos::new(end.row, col));
            columns.entry(col).or_default().push(area);
        }
    }
    columns.into_values().collect()
}

/// Areas side by side over the same rows as one.
fn joined(areas: &[Area]) -> Vec<Area> {
    let mut sorted = areas.to_vec();
    sorted.sort_unstable_by_key(|(start, end)| (start.row, end.row, start.col));
    let mut out: Vec<Area> = Vec::new();
    for (start, end) in sorted {
        match out.last_mut() {
            Some((s, e)) if (s.row, e.row) == (start.row, end.row) && e.col + 1 == start.col => {
                e.col = end.col;
            }
            _ => out.push((start, end)),
        }
    }
    out
}
