// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A chart: bar, line, pie or area (`doc/chart-format.md`). In ODF a chart is an embedded document of
//! its own (`draw:frame`/`draw:object`, rng:5088/5539); this is the part of it that is read and
//! written. It holds ranges rather than values, so editing the data moves the chart.

use grind_core::tr;
use grind_core::tr_later;
use serde::{Deserialize, Serialize};

use crate::{App, CellValue, Pos, Result, a1};

/// The shapes drawn (`doc/chart-format.md`), each a `chart:class` token checked against
/// `soffice` (the schema leaves the attribute free, rng:487-489).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartKind {
    Bar,
    Line,
    Pie,
    Area,
}

impl ChartKind {
    /// The kinds a picker offers, in its order.
    pub const ALL: [ChartKind; 4] = [
        ChartKind::Bar,
        ChartKind::Line,
        ChartKind::Pie,
        ChartKind::Area,
    ];

    /// The kind's name as a control shows it — `Bar`, `Line`, `Pie`, `Area`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ChartKind::Bar => tr_later!("Bar"),
            ChartKind::Line => tr_later!("Line"),
            ChartKind::Pie => tr_later!("Pie"),
            ChartKind::Area => tr_later!("Area"),
        }
    }

    /// The `chart:class` this kind is spelled as.
    #[must_use]
    pub fn class(self) -> &'static str {
        match self {
            ChartKind::Bar => "chart:bar",
            ChartKind::Line => "chart:line",
            // ODF's name for a pie chart (`doc/chart-format.md`).
            ChartKind::Pie => "chart:circle",
            ChartKind::Area => "chart:area",
        }
    }

    /// The kind a `chart:class` names; anything not drawn here is `None` (§9).
    #[must_use]
    pub(crate) fn from_class(class: &str) -> Option<Self> {
        match class {
            "chart:bar" => Some(ChartKind::Bar),
            "chart:line" => Some(ChartKind::Line),
            "chart:circle" => Some(ChartKind::Pie),
            "chart:area" => Some(ChartKind::Area),
            _ => None,
        }
    }
}

/// One `chart:series` (rng:857): a range of values and optionally one naming it
/// (`chart:label-cell-address`), both address strings kept verbatim and resolved only when the
/// chart's data is read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Series {
    pub values: String,
    pub label: Option<String>,
    /// This series' colour (`"#rrggbb"`), for a bar or line; `None` is the default cycle
    /// ([`effective_color`]).
    #[serde(default)]
    pub color: Option<String>,
    /// Per-point overrides by position in the series — one bar, or one pie slice. A missing or
    /// `None` entry is no override ([`effective_color`]).
    #[serde(default)]
    pub point_colors: Vec<Option<String>>,
    /// The series' name as text no cell holds — Excel's `c:tx/c:v`, LibreOffice's
    /// `loext:label-string`; [`Series::label`] wins when both are there.
    #[serde(default)]
    pub name: Option<String>,
    /// This series' own `chart:class` (rng:892) where it differs from the chart's — a line among
    /// an area chart's bands; `None` is the chart's.
    #[serde(default)]
    pub kind: Option<ChartKind>,
}

/// One axis of a chart: its title, whether its tick labels are drawn, and whether it rules
/// gridlines. The chart's own title and legend are [`Chart::title`] and [`Chart::legend`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Axis {
    /// This axis' own `chart:title` (rng:422-434), plain text.
    pub label: Option<String>,
    /// Whether the tick labels are drawn — categories on x, the value scale on y:
    /// `chart:display-label` (rng:10069), on the axis' style rather than the axis element.
    pub tick_labels: bool,
    /// Whether this axis rules major gridlines: `chart:grid chart:class="major"` (rng:672-693).
    pub gridlines: bool,
    /// The value axis' scale; a category axis has none.
    #[serde(default)]
    pub scale: Scale,
}

/// What a chart says about its value axis' scale (`doc/chart-format.md`, The value axis' scale);
/// what it leaves unsaid comes from the data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scale {
    /// `chart:minimum` (rng:10012): where the axis starts.
    pub min: Option<f64>,
    /// `chart:maximum` (rng:10007): where it ends. Not above the minimum, it is ignored.
    pub max: Option<f64>,
    /// `chart:logarithmic` (rng:10002).
    pub log: bool,
}

impl Scale {
    /// One end of the scale as a person types it; nothing is `None`, an end the data decides.
    pub fn parse(text: &str) -> std::result::Result<Option<f64>, String> {
        let text = text.trim();
        if text.is_empty() || text == "auto" {
            return Ok(None);
        }
        match text.parse::<f64>() {
            Ok(value) if value.is_finite() => Ok(Some(value)),
            _ => Err(tr!("“{text}” is not a number", text = text)),
        }
    }

    /// What it says, in a phrase: `from 90 to 100, logarithmic`. Empty when it says nothing.
    #[must_use]
    pub fn summary(&self) -> String {
        let ends = match (self.min, self.max) {
            (Some(min), Some(max)) => tr!("from {min} to {max}", min = min, max = max),
            (Some(min), None) => tr!("from {min}", min = min),
            (None, Some(max)) => tr!("to {max}", max = max),
            (None, None) => String::new(),
        };
        match (self.log, ends.is_empty()) {
            (false, _) => ends,
            (true, true) => "logarithmic".to_owned(),
            (true, false) => tr!("{ends}, logarithmic", ends = ends),
        }
    }
}

impl Default for Axis {
    /// A new axis: tick labels on, no gridlines, no title. An axis a file says nothing about is
    /// [`Axis::bare`] instead.
    fn default() -> Self {
        Axis {
            label: None,
            tick_labels: true,
            gridlines: false,
            scale: Scale::default(),
        }
    }
}

impl Axis {
    /// An axis carrying nothing: how an axis a file says nothing about reads. The schema gives
    /// `chart:display-label` no default (rng:10069), and LibreOffice draws no tick labels when it
    /// is absent (measured, `doc/chart-format.md`). Both writers always state it, so this covers
    /// files neither wrote.
    #[must_use]
    pub fn bare() -> Self {
        Axis {
            label: None,
            tick_labels: false,
            gridlines: false,
            scale: Scale::default(),
        }
    }
}

/// Where a chart's legend sits — `chart:legend-position` (rng:700-707), in ODF's writing-direction
/// words: `End` is the right of a left-to-right chart. The corner positions (rng:718-725) read as
/// the edge they are on, and no position reads as `End`, as LibreOffice places one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Legend {
    Start,
    End,
    Top,
    Bottom,
}

impl Legend {
    /// Every position, in the order a picker offers them — the one a new chart gets first.
    pub const ALL: [Legend; 4] = [Legend::End, Legend::Bottom, Legend::Top, Legend::Start];

    /// The `chart:legend-position` token.
    #[must_use]
    pub fn token(self) -> &'static str {
        match self {
            Legend::Start => "start",
            Legend::End => "end",
            Legend::Top => "top",
            Legend::Bottom => "bottom",
        }
    }

    /// The position a `chart:legend-position` token names; unrecognised is `End` (§9).
    #[must_use]
    pub(crate) fn from_token(token: &str) -> Self {
        match token {
            "start" => Legend::Start,
            "top" | "top-start" | "top-end" => Legend::Top,
            "bottom" | "bottom-start" | "bottom-end" => Legend::Bottom,
            _ => Legend::End,
        }
    }
}

/// A chart, as modelled: no subtitle or footer, one categories range and one values range per
/// series (`doc/chart-format.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    pub kind: ChartKind,
    /// `chart:categories`' own range (rng:454) — the axis labels, shared by every series.
    pub categories: Option<String>,
    pub series: Vec<Series>,
    /// `draw:frame`'s `svg:x`/`svg:y`/`svg:width`/`svg:height` (rng:1722, rng:1778), verbatim.
    pub x: String,
    pub y: String,
    pub width: String,
    pub height: String,
    /// The category axis.
    #[serde(default)]
    pub x_axis: Axis,
    /// The value axis.
    #[serde(default)]
    pub y_axis: Axis,
    /// Which way a pie's slices run from twelve o'clock — the angle axis'
    /// `chart:reverse-direction` (rng:10064), `true` meaning clockwise; meaningless for a bar or
    /// line. A new chart is clockwise; a pie a file says nothing about reads counter-clockwise, as
    /// LibreOffice draws it (`doc/chart-format.md`, Direction). A serialised chart without the
    /// field reads as `true`.
    #[serde(default = "clockwise_by_default")]
    pub clockwise: bool,
    /// The chart's own `chart:title` (rng:466, rng:934), plain text.
    #[serde(default)]
    pub title: Option<String>,
    /// The chart's `chart:legend` (rng:475, rng:694), and where it sits; `None` is no legend.
    #[serde(default)]
    pub legend: Option<Legend>,
    /// `chart:stacked` on the plot area's style (rng:9978): the series of the chart's own kind
    /// stand on one another, and a series of another kind at its own values, as LibreOffice
    /// draws them (`doc/chart-format.md`, Area); a pie has nothing to stack.
    #[serde(default)]
    pub stacked: bool,
    /// The categories run from the right, the value axis on that side — the category axis'
    /// `chart:reverse-direction` (rng:10064), as LibreOffice draws it (`doc/chart-format.md`,
    /// Direction); a pie has no category axis.
    #[serde(default)]
    pub reversed: bool,
}

fn clockwise_by_default() -> bool {
    true
}

impl Chart {
    /// A new chart at a given position, with no series yet — `App::add_chart` fills them in.
    #[must_use]
    pub fn new(kind: ChartKind, x: String, y: String, width: String, height: String) -> Self {
        Chart {
            kind,
            categories: None,
            series: Vec::new(),
            x,
            y,
            width,
            height,
            x_axis: Axis::default(),
            y_axis: Axis::default(),
            clockwise: clockwise_by_default(),
            title: None,
            legend: None,
            stacked: false,
            reversed: false,
        }
    }

    /// The kind series `n` is drawn as: its own, else the chart's.
    #[must_use]
    pub fn series_kind(&self, n: usize) -> ChartKind {
        self.series
            .get(n)
            .and_then(|series| series.kind)
            .unwrap_or(self.kind)
    }
}

/// What a chart is, in the words a person types — what [`crate::App::add_chart`] and
/// [`crate::App::edit_chart`] take and [`guess`] produces. Ranges are typed ranges (`A2:A5`,
/// `Data.A2:A5`) resolved by [`parse_range`] against the chart's sheet; a stored range is one too,
/// so [`Spec::of`] can hand an existing chart to a dialog. A series is `RANGE[=LABEL]`. Position
/// is not here ([`crate::App::reshape_chart`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub kind: ChartKind,
    pub categories: Option<String>,
    pub series: Vec<(String, Option<String>)>,
    pub x_axis: Axis,
    pub y_axis: Axis,
    /// A pie's direction, kept whatever the kind so a pie turned into a bar and back keeps it.
    pub clockwise: bool,
    /// The categories' direction ([`Chart::reversed`]), kept whatever the kind for the same reason.
    pub reversed: bool,
    /// The chart's own title ([`Chart::title`]).
    pub title: Option<String>,
    /// Its legend ([`Chart::legend`]).
    pub legend: Option<Legend>,
}

impl Spec {
    /// A new chart of `kind` pointing at nothing yet — every other field a new chart's default.
    #[must_use]
    pub fn new(kind: ChartKind) -> Self {
        Spec {
            kind,
            categories: None,
            series: Vec::new(),
            x_axis: Axis::default(),
            y_axis: Axis::default(),
            clockwise: clockwise_by_default(),
            reversed: false,
            title: None,
            legend: None,
        }
    }

    /// The legend a chart gets when nobody said: one when there is more than one thing to tell
    /// apart (two series, or a pie's slices), none for a single bar or line series, which the
    /// title names.
    #[must_use]
    pub fn default_legend(&self) -> Option<Legend> {
        (self.kind == ChartKind::Pie || self.series.len() > 1).then_some(Legend::End)
    }

    /// An existing chart, as the spec that would make it — what an *Edit Chart* dialog opens on.
    #[must_use]
    pub fn of(chart: &Chart) -> Self {
        Spec {
            kind: chart.kind,
            categories: chart.categories.clone(),
            series: chart
                .series
                .iter()
                .map(|s| (s.values.clone(), s.label.clone()))
                .collect(),
            x_axis: chart.x_axis.clone(),
            y_axis: chart.y_axis.clone(),
            clockwise: chart.clockwise,
            reversed: chart.reversed,
            title: chart.title.clone(),
            legend: chart.legend,
        }
    }
}

/// How a block of cells is read as a chart — the questions [`guess`] answers from the cells, and
/// a person may overrule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Each **row** of values is a series, rather than each column.
    pub by_rows: bool,
    /// The block's first row names things — the series, or the categories when `by_rows`.
    pub header_row: bool,
    /// The block's first column names things — the categories, or the series when `by_rows`.
    pub label_column: bool,
    /// The categories are drawn from the right ([`Spec::reversed`]): the table lists the latest
    /// first, and time still runs left to right.
    pub reversed: bool,
}

/// What [`guess`] read: the block (one cell grows into its table), the [`Shape`] it read it as,
/// and the chart that makes.
#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    pub start: Pos,
    pub end: Pos,
    pub shape: Shape,
    pub spec: Spec,
}

/// A chart of a block of cells, guessed from what they hold, for every shell and `chart-add
/// --from`:
///
/// - One cell grows into the block around it — every row and column touching a non-empty cell.
/// - A first row of text over numbers names the series; a first column of text, dates or a
///   counting sequence (`2021, 2022, 2023`) names the categories.
/// - The values run in columns unless the block is wider than it is tall: twelve months across and
///   two rows of figures is two series of twelve.
/// - A line when the categories are dates or times, else a bar. Never a pie: the cells cannot say
///   whether parts make a whole.
/// - Dates or a counting sequence that run downwards, newest first, are drawn from the right, so
///   the oldest is still on the left.
///
/// `shape`, when given, replaces the answers about the block.
#[must_use]
pub fn guess(
    sheet: &crate::Sheet,
    start: Pos,
    end: Pos,
    shape: Option<Shape>,
    null_date: i64,
) -> Guess {
    let (start, end) = if start == end {
        region(sheet, start)
    } else {
        (start, end)
    };
    let shape = shape.unwrap_or_else(|| read_shape(sheet, start, end));
    let body = Pos::new(
        start.row + u32::from(shape.header_row),
        start.col + u32::from(shape.label_column),
    );
    let range = |from: Pos, to: Pos| {
        if from == to {
            a1::format(None, from)
        } else {
            format!("{}:{}", a1::format(None, from), a1::format(None, to))
        }
    };
    let mut spec = Spec::new(ChartKind::Bar);
    spec.reversed = shape.reversed;
    // Nothing to chart — the labels took the block, or nothing left is a number: an empty spec,
    // which a dialog can report.
    let figures = (body.row..=end.row).any(|row| {
        (body.col..=end.col).any(|col| {
            let pos = Pos::new(row, col);
            matches!(sheet.get(pos), CellValue::Number(_)) && crate::date_kind(sheet, pos).is_none()
        })
    });
    if !figures {
        return Guess {
            start,
            end,
            shape,
            spec,
        };
    }
    let category_cells: Vec<Pos> = if shape.by_rows {
        (body.col..=end.col)
            .map(|col| Pos::new(start.row, col))
            .collect()
    } else {
        (body.row..=end.row)
            .map(|row| Pos::new(row, start.col))
            .collect()
    };
    let has_categories = if shape.by_rows {
        shape.header_row
    } else {
        shape.label_column
    };
    if has_categories
        && let (Some(first), Some(last)) = (category_cells.first(), category_cells.last())
    {
        spec.categories = Some(range(*first, *last));
        if category_cells
            .iter()
            .any(|pos| crate::date_kind(sheet, *pos).is_some())
        {
            spec.kind = ChartKind::Line;
        }
    }
    if shape.by_rows {
        for row in body.row..=end.row {
            let values = range(Pos::new(row, body.col), Pos::new(row, end.col));
            let label = shape
                .label_column
                .then(|| a1::format(None, Pos::new(row, start.col)));
            spec.series.push((values, label));
        }
    } else {
        for col in body.col..=end.col {
            let values = range(Pos::new(body.row, col), Pos::new(end.row, col));
            let label = shape
                .header_row
                .then(|| a1::format(None, Pos::new(start.row, col)));
            spec.series.push((values, label));
        }
    }
    // One series needs no legend, and its name is the chart's title.
    if let [(_, Some(label))] = spec.series.as_slice() {
        let pos = a1::parse(label).ok().and_then(|reference| {
            Some(Pos::new(
                reference.start.row?.index,
                reference.start.col?.index,
            ))
        });
        if let Some(pos) = pos {
            let text = crate::render(sheet, pos, null_date);
            spec.title = (!text.trim().is_empty()).then(|| text.trim().to_owned());
        }
    }
    spec.legend = spec.default_legend();
    Guess {
        start,
        end,
        shape,
        spec,
    }
}

/// The block around one cell: grown a row or column at a time while the line just outside it,
/// corners included, holds anything, never past what the sheet uses.
pub(crate) fn region(sheet: &crate::Sheet, at: Pos) -> (Pos, Pos) {
    region_around(sheet, at, at)
}

/// [`region`], grown from a rectangle rather than one cell.
pub(crate) fn region_around(sheet: &crate::Sheet, start: Pos, end: Pos) -> (Pos, Pos) {
    let (rows, cols) = (sheet.used_rows(), sheet.used_cols());
    if end.row >= rows || end.col >= cols {
        return (start, end);
    }
    let filled = |row: u32, col: u32| !matches!(sheet.get(Pos::new(row, col)), CellValue::Empty);
    let (mut top, mut left, mut bottom, mut right) = (start.row, start.col, end.row, end.col);
    loop {
        let was = (top, left, bottom, right);
        // Rows as far as they go before a look at the sides, which reads every row.
        let across = left.saturating_sub(1)..=right + 1;
        while top > 0 && across.clone().any(|col| filled(top - 1, col)) {
            top -= 1;
        }
        while across.clone().any(|col| filled(bottom + 1, col)) {
            bottom += 1;
        }
        let down = top.saturating_sub(1)..=bottom + 1;
        left -= u32::from(left > 0 && down.clone().any(|row| filled(row, left - 1)));
        right += u32::from(down.clone().any(|row| filled(row, right + 1)));
        if was == (top, left, bottom, right) {
            return (Pos::new(top, left), Pos::new(bottom, right));
        }
    }
}

/// The three answers [`guess`] reads out of a block, when nobody gave them.
pub(crate) fn read_shape(sheet: &crate::Sheet, start: Pos, end: Pos) -> Shape {
    let value = |pos: Pos| sheet.get(pos);
    let is_text = |pos: Pos| matches!(value(pos), CellValue::Text(ref t) if !t.is_empty());
    let is_number = |pos: Pos| {
        matches!(value(pos), CellValue::Number(_)) && crate::date_kind(sheet, pos).is_none()
    };
    let cols = start.col..=end.col;
    let any_number_in = |mut rows: std::ops::RangeInclusive<u32>,
                         cols: std::ops::RangeInclusive<u32>| {
        rows.any(|row| cols.clone().any(|col| is_number(Pos::new(row, col))))
    };

    // A first row of text, over rows that hold numbers. What numbers it has are headings too when
    // they are years, or count up beside an empty corner: `a 1 2 3` is a row of figures.
    let numbers: Vec<CellValue> = (cols.clone())
        .map(|col| Pos::new(start.row, col))
        .filter(|pos| is_number(*pos))
        .map(value)
        .collect();
    let headings = if numbers.is_empty() {
        cols.clone().any(|col| is_text(Pos::new(start.row, col)))
    } else {
        !is_number(start)
            && (years(&numbers) || value(start) == CellValue::Empty && counts(&numbers))
    };
    let header_row = headings && any_number_in(start.row + 1..=end.row, cols);
    let first_body_row = start.row + u32::from(header_row);

    // A first column of names: text or dates, or a counting sequence — beside columns that hold
    // numbers of their own.
    let column: Vec<Pos> = (first_body_row..=end.row)
        .map(|row| Pos::new(row, start.col))
        .collect();
    let names = column.iter().all(|pos| {
        is_text(*pos) || crate::date_kind(sheet, *pos).is_some() || value(*pos) == CellValue::Empty
    }) && column
        .iter()
        .any(|pos| !matches!(value(*pos), CellValue::Empty));
    let label_column = (names || counts(&column.iter().map(|pos| value(*pos)).collect::<Vec<_>>()))
        && any_number_in(first_body_row..=end.row, start.col + 1..=end.col);

    let body_rows = end.row - first_body_row + 1;
    let first_body_col = start.col + u32::from(label_column);
    let body_cols = end.col - first_body_col + 1;
    let by_rows = body_cols > body_rows;
    let categories: Vec<Pos> = match (by_rows, header_row, label_column) {
        (false, _, true) => column,
        (true, true, _) => (first_body_col..=end.col)
            .map(|col| Pos::new(start.row, col))
            .collect(),
        _ => Vec::new(),
    };
    Shape {
        by_rows,
        header_row,
        label_column,
        reversed: newest_first(sheet, &categories),
    }
}

/// Whether categories run backwards in time: dates, or a counting sequence, each before the last.
fn newest_first(sheet: &crate::Sheet, cells: &[Pos]) -> bool {
    let values: Vec<CellValue> = cells.iter().map(|pos| sheet.get(*pos)).collect();
    let dated = cells
        .iter()
        .all(|pos| crate::date_kind(sheet, *pos).is_some());
    let numbers: Option<Vec<f64>> = values
        .iter()
        .map(|value| match value {
            CellValue::Number(n) => Some(*n),
            _ => None,
        })
        .collect();
    let Some(numbers) = numbers else {
        return false;
    };
    numbers.len() >= 2
        && (dated || counts(&values))
        && numbers.array_windows().all(|[prev, next]| next < prev)
}

/// Whether a run of cells is a counting sequence — at least three whole numbers with one constant
/// step (`2021, 2022, 2023`) — which labels rows rather than measuring anything.
fn counts(cells: &[CellValue]) -> bool {
    cells.len() >= 3 && evenly_apart(cells)
}

/// Whether a run of cells is years: two of them are enough, where two other numbers are not.
fn years(cells: &[CellValue]) -> bool {
    let year =
        |cell: &CellValue| matches!(cell, CellValue::Number(n) if (1900.0..=2100.0).contains(n));
    cells.len() >= 2 && cells.iter().all(year) && evenly_apart(cells)
}

/// Whole numbers, each as far from the one before as the first two are.
fn evenly_apart(cells: &[CellValue]) -> bool {
    let whole = |cell: &CellValue| match cell {
        CellValue::Number(n) if n.fract() == 0.0 => Some(*n),
        _ => None,
    };
    let Some(numbers) = cells.iter().map(whole).collect::<Option<Vec<f64>>>() else {
        return false;
    };
    let mut steps = numbers.array_windows().map(|[prev, next]| next - prev);
    steps
        .next()
        .is_some_and(|step| step != 0.0 && steps.all(|other| other == step))
}

/// The colour a mark gets — the one place the writer and every shell's painter resolve it. A bar
/// or line series is one colour ([`Series::color`], else the default cycle at its position), so a
/// legend can name it; a bar may override it per point when `point` is `Some`. A pie colours per
/// slice: an override, else the cycle at the slice's position; `point` must be `Some`.
#[must_use]
pub fn effective_color(chart: &Chart, series: usize, point: Option<usize>) -> String {
    let s = &chart.series[series];
    let own = |point: usize| s.point_colors.get(point).cloned().flatten();
    match chart.kind {
        ChartKind::Pie => {
            let point = point.expect("a pie's marks are its slices");
            own(point).unwrap_or_else(|| series_color(point).to_owned())
        }
        ChartKind::Bar => point
            .and_then(own)
            .unwrap_or_else(|| series_own_color(chart, series)),
        ChartKind::Line | ChartKind::Area => series_own_color(chart, series),
    }
}

/// A bar, line or area series' own colour: its override, else the default cycle at its position.
fn series_own_color(chart: &Chart, series: usize) -> String {
    chart.series[series]
        .color
        .clone()
        .unwrap_or_else(|| series_color(series).to_owned())
}

/// A fill `opacity` (0 to 1) of `color` over the chart's white, as the one opaque colour it shows:
/// how a translucent band is carried (`doc/chart-format.md`, Area). `None` for a colour that is
/// not `#rrggbb`.
#[must_use]
pub(crate) fn over_white(color: &str, opacity: f64) -> Option<String> {
    let (r, g, b) =
        grind_core::color::mix((255, 255, 255), grind_core::color::parse(color)?, opacity);
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// A typed range (`B3:B9`, `Data.B3:B9`) as the address string a chart stores
/// (`Sheet1.B3:Sheet1.B9`), through `a1::parse` and resolved like a formula's reference. An
/// unqualified range means `sheet`, the chart's own.
pub fn parse_range(app: &App, sheet: usize, addr: &str) -> Result<String> {
    let mut reference = a1::parse(addr)?;
    let name = app.sheet_name(sheet)?;
    if reference.start.sheet.is_none() {
        reference.start.sheet = Some(name.clone());
    }
    if let Some(end) = reference.end.as_mut()
        && end.sheet.is_none()
    {
        end.sheet = Some(name);
    }
    let (resolved, start, stop) = a1::resolve(app, &reference)?;
    let resolved_name = app.sheet_name(resolved)?;
    Ok(format!(
        "{}:{}",
        a1::address(&resolved_name, start),
        a1::address(&resolved_name, stop)
    ))
}

/// One stored range with a sheet renamed (`doc/dsl.md` §6.5): read as [`resolve_range`] reads it,
/// the sheet replaced by `formula::rename`, printed as [`parse_range`] prints. `None` when nothing
/// changed, when it will not parse, or when an end lacks an axis.
pub(crate) fn rename_sheet_in_range(addr: &str, from: &str, to: &str) -> Option<String> {
    respelled(addr, |reference| {
        Some(crate::formula::rename::rename_in_reference(
            reference, from, to,
        ))
    })
}

/// One stored range of a chart on sheet `own` after lines of sheet `edited` are inserted or
/// deleted (`doc/insert-rows.md` §1). `None` when nothing changed — and when every line it covered
/// is deleted, where it stays as written, as the oracle keeps it.
pub(crate) fn moved_range(
    addr: &str,
    own: &str,
    edited: &str,
    edit: crate::formula::rows::Edit,
) -> Option<String> {
    respelled(addr, |reference| {
        crate::formula::rows::moved_reference(reference, Some(own), edited, edit)
    })
}

/// `addr` read as a reference, changed by `change`, and spelled again as [`parse_range`] spells
/// it; `None` when `change` declines or changes nothing, or an end lacks an axis.
fn respelled(
    addr: &str,
    change: impl FnOnce(&crate::formula::lex::Reference) -> Option<crate::formula::lex::Reference>,
) -> Option<String> {
    let reference = a1::parse_bracketed(&format!("[{addr}]")).ok()?;
    let renamed = change(&reference)?;
    if renamed == reference {
        return None;
    }
    let end = renamed.end.clone().unwrap_or_else(|| renamed.start.clone());
    let spell = |cell: &crate::formula::lex::CellRef| {
        let pos = crate::Pos::new(cell.row?.index, cell.col?.index);
        Some(match cell.sheet.as_deref() {
            Some(sheet) => a1::address(sheet, pos),
            None => a1::format(None, pos),
        })
    };
    let (start, stop) = (spell(&renamed.start)?, spell(&end)?);
    // A one-cell label address stays one cell.
    Some(if renamed.end.is_some() {
        format!("{start}:{stop}")
    } else {
        start
    })
}

/// The colours a regenerated chart assigns: one per series for a bar or line, one per slice for a
/// pie. [`grind_core::style::PALETTE`] without its neutrals, which read as "no data". A chart that
/// was only read keeps its file's colours.
pub(crate) const SERIES_COLORS: [&str; 12] = [
    "blue", "green", "orange", "red", "purple", "teal", "maroon", "olive", "fuchsia", "navy",
    "aqua", "yellow",
];

/// The `n`th colour a regenerated chart assigns, cycling past the end of the table.
#[must_use]
pub fn series_color(n: usize) -> &'static str {
    let name = SERIES_COLORS[n % SERIES_COLORS.len()];
    crate::style::palette(name).expect("every name in SERIES_COLORS is in PALETTE")
}

/// The value axis as it is drawn: where it starts and ends, where its ticks sit and how to spell
/// one, computed here so every shell draws the same axis.
#[derive(Clone, Debug, PartialEq)]
pub struct Ticks {
    /// The distance between two ticks — 1, 2 or 5 times a power of ten. On a logarithmic axis
    /// each tick is ten, or a power of ten, times the one before, and this is 1.
    pub step: f64,
    /// Every tick, in order.
    pub values: Vec<f64>,
    low: f64,
    high: f64,
    log: bool,
}

impl Ticks {
    /// How far up the axis `value` stands: 0 at its lower end, 1 at its upper, outside those
    /// beyond an end. `None` for a value a logarithmic axis has no place for.
    pub(crate) fn place(&self, value: f64) -> Option<f64> {
        if !self.log {
            return Some((value - self.low) / (self.high - self.low));
        }
        (value > 0.0)
            .then(|| (value.log10() - self.low.log10()) / (self.high.log10() - self.low.log10()))
    }

    /// Where a bar or an area stands: zero, or the axis' end nearest to it.
    pub(crate) fn base(&self) -> f64 {
        self.place(0.0).unwrap_or(0.0).clamp(0.0, 1.0)
    }

    /// Whether the axis runs through zero, with room below it.
    pub(crate) fn crosses_zero(&self) -> bool {
        self.low < 0.0 && self.high > 0.0
    }

    /// One tick spelled for an axis, rounded to the decimals the ticks need (`0.3`, not
    /// `0.30000000000000004`).
    #[must_use]
    pub fn label(&self, value: f64) -> String {
        if self.log && value >= 1e15 {
            return format!("{value:e}");
        }
        let needed = |value: f64| {
            let decimals = |n: &i32| {
                let scaled = value * 10f64.powi(*n);
                (scaled - scaled.round()).abs() <= 1e-9 * scaled.abs()
            };
            (0..=6).find(decimals).unwrap_or(6) as usize
        };
        let decimals = if self.log {
            // Rounded, a tick under a millionth would be zero.
            match needed(value) {
                6 if value < 1e-5 => return format!("{value:e}"),
                decimals => decimals,
            }
        } else {
            needed(self.step).max(needed(self.low))
        };
        format!("{value:.decimals$}")
    }
}

/// The value axis for data running from `lowest` to `highest`, as `scale` says or the data does
/// (`doc/chart-format.md`, The value axis' scale). `lowest` is the smallest value above zero on a
/// logarithmic axis.
#[must_use]
pub(crate) fn axis_ticks(lowest: f64, highest: f64, scale: Scale) -> Ticks {
    let finite = |value: f64| if value.is_finite() { value } else { 0.0 };
    let (lowest, highest) = (finite(lowest), finite(highest));
    if scale.log {
        return log_ticks(lowest, highest, scale);
    }
    let (lowest, highest) = (lowest.min(0.0), highest.max(0.0));
    // The end nobody set: at least one past the other, whatever the data.
    let low = scale
        .min
        .or(scale.max.filter(|max| *max <= lowest).map(|max| max - 1.0));
    let start = low.unwrap_or(lowest);
    let max = scale.max.filter(|max| *max > start);
    let end = max.unwrap_or(if highest > start {
        highest
    } else {
        start + 1.0_f64.max(start.abs() * 1e-9)
    });
    let rough = (end - start) / TICK_TARGET;
    let magnitude = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 5.0]
        .into_iter()
        .map(|multiple| multiple * magnitude)
        .find(|step| *step >= rough)
        .unwrap_or(magnitude * 10.0);
    let low = low.unwrap_or_else(|| (start / step).floor() * step);
    let count = (end - low) / step;
    // Multiplied rather than accumulated: adding `step` to itself `count` times drifts.
    let count = match max {
        Some(_) => (count + 1e-9).floor(),
        None => count.ceil().max(1.0),
    } as usize;
    let tick = |i: usize| {
        let value = low + i as f64 * step;
        // Counted up from below zero, zero itself comes out a hair beside it.
        if value.abs() < step * 1e-9 {
            0.0
        } else {
            value
        }
    };
    let values: Vec<f64> = (0..=count).map(tick).collect();
    Ticks {
        step,
        low,
        high: max.unwrap_or_else(|| tick(count)),
        values,
        log: false,
    }
}

/// [`axis_ticks`] on a logarithmic axis: powers of ten, or ten times and ten times again what the
/// axis starts at.
fn log_ticks(lowest: f64, highest: f64, scale: Scale) -> Ticks {
    // The decade a value is in, and for a power of ten that decade itself.
    let decade = |value: f64| value.log10() + 1e-9;
    let any = lowest > 0.0 && highest > 0.0;
    let min = scale.min.filter(|min| *min > 0.0);
    let max = scale.max.filter(|max| *max > min.unwrap_or(0.0));
    let low = min.unwrap_or_else(|| {
        let mut bottom = if any { decade(lowest).floor() } else { 0.0 };
        if any && max.is_none() && (highest.log10() - 1e-9).ceil() - bottom <= 1.0 {
            bottom -= 1.0;
        }
        if let Some(max) = max
            && 10f64.powf(bottom) >= max
        {
            bottom = (max.log10() - 1e-9).ceil() - 1.0;
        }
        10f64.powf(bottom)
    });
    let decades = match max {
        Some(max) => max.log10() - low.log10(),
        None if any => (highest.log10() - low.log10() - 1e-9).ceil().max(1.0),
        None => 1.0,
    };
    let every = (decades / LOG_TICKS).ceil().max(1.0);
    let ticks = (decades / every + 1e-9).floor() as usize;
    let tick = |i: usize| low * 10f64.powf(i as f64 * every);
    Ticks {
        step: 1.0,
        values: (0..=ticks).map(tick).collect(),
        low,
        high: max.unwrap_or_else(|| low * 10f64.powf(decades)),
        log: true,
    }
}

/// The most decades a logarithmic axis gives a tick each, as LibreOffice does.
const LOG_TICKS: f64 = 10.0;

/// The most intervals [`axis_ticks`] aims for. Six rather than five: at five, 100,679 needs a
/// step of 50,000 and an axis to 150,000, a third of the plot empty; at six it is 20,000s to
/// 120,000.
const TICK_TARGET: f64 = 6.0;

/// One pie slice's arc in screen radians — 0 at three o'clock, positive clockwise on a y-down
/// surface. `sweep` is signed by the pie's direction. `point` is the slice's position in the
/// series, for its colour and category, which differs from the slice's own index since a
/// non-positive value takes no slice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub point: usize,
    pub start: f64,
    pub sweep: f64,
}

/// Where a pie's first slice starts, in either direction: twelve o'clock (`doc/chart-format.md`,
/// Direction).
const TWELVE: f64 = -std::f64::consts::FRAC_PI_2;

/// A pie's slices, in order, from its first series' values; a non-positive value takes no slice.
/// Computed here so every shell draws the same pie. Empty when there is nothing to draw.
#[must_use]
pub(crate) fn pie_slices(data: &ChartData, clockwise: bool) -> Vec<Slice> {
    let Some((_, values)) = data.series.first() else {
        return Vec::new();
    };
    let total: f64 = values.iter().map(|v| v.max(0.0)).sum();
    if !total.is_finite() {
        return Vec::new();
    }
    let direction = if clockwise { 1.0 } else { -1.0 };
    let mut start = TWELVE;
    let mut slices = Vec::new();
    for (point, &value) in values.iter().enumerate() {
        if value.is_nan() || value <= 0.0 {
            continue;
        }
        let sweep = direction * (value / total) * std::f64::consts::TAU;
        slices.push(Slice {
            point,
            start,
            sweep,
        });
        start += sweep;
    }
    slices
}

/// Which slice a screen angle (`atan2(dy, dx)` from the centre) falls in, sharing [`pie_slices`]'
/// arithmetic. `None` for a pie without slices; whether the point is inside the circle is the
/// caller's question.
#[must_use]
pub(crate) fn pie_slice_at(data: &ChartData, clockwise: bool, angle: f64) -> Option<usize> {
    let slices = pie_slices(data, clockwise);
    // How far round from twelve o'clock the point is, travelling the way this pie runs.
    let travelled = if clockwise {
        angle - TWELVE
    } else {
        TWELVE - angle
    }
    .rem_euclid(std::f64::consts::TAU);
    let mut reached = 0.0;
    for slice in &slices {
        reached += slice.sweep.abs();
        if travelled < reached {
            return Some(slice.point);
        }
    }
    // Rounding at the very end of the last slice lands just past the total.
    slices.last().map(|slice| slice.point)
}

/// A stored range read back to the place it names — the reverse of [`parse_range`].
pub fn resolve_range(app: &App, addr: &str) -> Result<(usize, crate::Pos, crate::Pos)> {
    a1::resolve(app, &a1::parse_bracketed(&format!("[{addr}]"))?)
}

/// A chart's data, resolved against the sheet — what a shell draws from. Categories are their
/// displayed text; a series is its label (empty if none) and its values, a non-number counting as
/// `0.0`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChartData {
    pub kind: ChartKind,
    pub categories: Vec<String>,
    pub series: Vec<(String, Vec<f64>)>,
    /// How the value axis spells a tick: the first series' own number format, in the document's
    /// locale, as LibreOffice links an axis to its source — `150,000`, not `150000`. `None` for
    /// general, a date or a time, and `ChartData::tick_label`'s plain spelling stands.
    pub value_format: Option<(crate::numfmt::Format, Option<crate::locale::Locale>)>,
    /// Each series' kind ([`Chart::series_kind`]); a series past its end is the chart's kind.
    pub kinds: Vec<ChartKind>,
    /// [`Chart::stacked`], for anything but a pie.
    pub stacked: bool,
    /// [`Chart::reversed`], for anything but a pie.
    pub reversed: bool,
}

impl ChartData {
    /// Read straight from the live sheet — see [`crate::App::chart_data`], the one caller.
    pub fn read(app: &App, chart: &Chart) -> Result<Self> {
        let categories = match &chart.categories {
            Some(range) => strip(app, range)?,
            None => Vec::new(),
        };
        let mut series = Vec::with_capacity(chart.series.len());
        for s in &chart.series {
            let (sheet, start, stop) = resolve_range(app, &s.values)?;
            let viewport =
                app.get_viewport(sheet, start.row..stop.row + 1, start.col..stop.col + 1)?;
            let mut values = Vec::new();
            for row in start.row..=stop.row {
                for col in start.col..=stop.col {
                    values.push(match viewport.get(row, col) {
                        Some(crate::model::CellValue::Number(n)) => *n,
                        Some(crate::model::CellValue::Bool(true)) => 1.0,
                        _ => 0.0,
                    });
                }
            }
            let label = match &s.label {
                Some(range) => strip(app, range)?.into_iter().next().unwrap_or_default(),
                None => s.name.clone().unwrap_or_default(),
            };
            series.push((label, values));
        }
        let value_format = match chart.series.first() {
            Some(first) => value_format(app, &first.values)?,
            None => None,
        };
        Ok(ChartData {
            kind: chart.kind,
            categories,
            series,
            value_format,
            kinds: (0..chart.series.len())
                .map(|n| chart.series_kind(n))
                .collect(),
            stacked: chart.stacked && chart.kind != ChartKind::Pie,
            reversed: chart.reversed && chart.kind != ChartKind::Pie,
        })
    }

    /// The kind series `n` is drawn as.
    #[must_use]
    pub fn series_kind(&self, n: usize) -> ChartKind {
        self.kinds.get(n).copied().unwrap_or(self.kind)
    }

    /// The value at which series `n`'s mark at `point` ends: its own, or on a stacked chart the
    /// total of it and every series of the chart's kind before it, where a value below zero adds
    /// nothing.
    #[must_use]
    pub(crate) fn top(&self, n: usize, point: usize) -> f64 {
        let own = |s: usize| {
            self.series
                .get(s)
                .and_then(|(_, values)| values.get(point))
                .copied()
                .unwrap_or(0.0)
        };
        if !self.stacked || self.series_kind(n) != self.kind {
            return own(n);
        }
        (0..=n)
            .filter(|&s| self.series_kind(s) == self.kind)
            .map(|s| own(s).max(0.0))
            .sum()
    }

    /// One tick of the value axis, spelled in [`ChartData::value_format`] when that tells every
    /// tick apart — a format with no decimals would spell 0.5-steps `0, 1, 1, 2` — else as
    /// [`Ticks::label`] does.
    #[must_use]
    pub(crate) fn tick_label(&self, ticks: &Ticks, value: f64) -> String {
        let Some((format, locale)) = &self.value_format else {
            return ticks.label(value);
        };
        let spell = |v: f64| format.render_in(&CellValue::Number(v), 0, locale.as_ref());
        let distinct = ticks
            .values
            .array_windows()
            .all(|&[prev, next]| spell(prev) != spell(next));
        if distinct {
            spell(value)
        } else {
            ticks.label(value)
        }
    }
}

/// The number format of a range's first number, for [`ChartData::value_format`].
fn value_format(
    app: &App,
    range: &str,
) -> Result<Option<(crate::numfmt::Format, Option<crate::locale::Locale>)>> {
    use crate::numfmt::Kind;
    let (sheet, start, stop) = resolve_range(app, range)?;
    let viewport = app.get_viewport(sheet, start.row..stop.row + 1, start.col..stop.col + 1)?;
    let first = (start.row..=stop.row)
        .flat_map(|row| (start.col..=stop.col).map(move |col| Pos::new(row, col)))
        .find(|pos| matches!(viewport.get(pos.row, pos.col), Some(CellValue::Number(_))));
    let Some(pos) = first else { return Ok(None) };
    Ok(app
        .format_at(sheet, pos)?
        .filter(|format| {
            matches!(
                format.kind,
                Kind::Number | Kind::Percentage | Kind::Currency
            )
        })
        .map(|format| (format, app.locale())))
}

/// A range's displayed text, one entry per cell in reading order.
fn strip(app: &App, range: &str) -> Result<Vec<String>> {
    let (sheet, start, stop) = resolve_range(app, range)?;
    let viewport = app.get_viewport(sheet, start.row..stop.row + 1, start.col..stop.col + 1)?;
    let mut out = Vec::new();
    for row in start.row..=stop.row {
        for col in start.col..=stop.col {
            out.push(viewport.text(row, col).unwrap_or_default().to_owned());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_round_trips_through_its_own_class() {
        for kind in [
            ChartKind::Bar,
            ChartKind::Line,
            ChartKind::Pie,
            ChartKind::Area,
        ] {
            assert_eq!(ChartKind::from_class(kind.class()), Some(kind));
        }
    }

    #[test]
    fn a_pie_cuts_what_has_a_size() {
        let pie = |values: &[f64]| ChartData {
            kind: ChartKind::Pie,
            categories: Vec::new(),
            series: vec![(String::new(), values.to_vec())],
            value_format: None,
            kinds: Vec::new(),
            stacked: false,
            reversed: false,
        };
        assert_eq!(pie_slices(&pie(&[f64::INFINITY, 1.0]), true), Vec::new());
        assert_eq!(pie_slices(&pie(&[0.0, -1.0, f64::NAN]), true), Vec::new());
        let quarters = pie(&[1.0, 0.0, 1.0, 1.0, 1.0]);
        // Three o'clock is where the second quarter starts, and the third ends the other way.
        assert_eq!(pie_slice_at(&quarters, true, 0.0), Some(2));
        assert_eq!(pie_slice_at(&quarters, false, 0.0), Some(4));
    }

    #[test]
    fn a_pie_neither_stacks_nor_runs_backwards() {
        let app = App::new();
        app.set_cell(0, Pos::new(0, 0), 1.0).expect("sets");
        let mut spec = Spec::new(ChartKind::Bar);
        spec.series.push(("A1".to_owned(), None));
        spec.reversed = true;
        let (mut chart, _) = app.preview_chart(0, &spec, None).expect("a chart");
        chart.stacked = true;
        let bar = ChartData::read(&app, &chart).expect("reads");
        assert!(bar.stacked && bar.reversed);
        chart.kind = ChartKind::Pie;
        let pie = ChartData::read(&app, &chart).expect("reads");
        assert!(!pie.stacked && !pie.reversed);
    }

    #[test]
    fn an_unrecognised_class_is_tolerated_as_nothing() {
        assert_eq!(ChartKind::from_class("chart:stock"), None);
    }

    #[test]
    fn the_colour_table_cycles_rather_than_panics_past_its_own_length() {
        let first = series_color(0);
        assert_eq!(series_color(SERIES_COLORS.len()), first);
    }

    fn series(values: &str) -> Series {
        Series {
            values: values.to_owned(),
            label: None,
            color: None,
            point_colors: Vec::new(),
            name: None,
            kind: None,
        }
    }

    /// `doc/chart-format.md`, Colour: two series side by side are two colours, and every bar of
    /// one is the same colour.
    #[test]
    fn a_bar_colours_per_series_so_two_series_are_two_colours() {
        let mut chart = Chart::new(
            ChartKind::Bar,
            "0cm".into(),
            "0cm".into(),
            "1cm".into(),
            "1cm".into(),
        );
        chart.series = vec![series("B1:B3"), series("C1:C3")];
        assert_eq!(
            effective_color(&chart, 0, Some(0)),
            effective_color(&chart, 0, Some(2)),
            "every bar of one series is one colour"
        );
        assert_ne!(
            effective_color(&chart, 0, Some(0)),
            effective_color(&chart, 1, Some(0)),
            "two series in the same group are told apart"
        );
        assert_eq!(effective_color(&chart, 1, None), series_color(1));
        // A bar picked by hand still wins over its series, and only that bar.
        chart.series[0].point_colors = vec![None, Some("#123456".to_owned())];
        assert_eq!(effective_color(&chart, 0, Some(1)), "#123456");
        assert_eq!(effective_color(&chart, 0, Some(0)), series_color(0));
        // A whole series picked by hand colours every bar in it.
        chart.series[1].color = Some("#abcdef".to_owned());
        assert_eq!(effective_color(&chart, 1, Some(2)), "#abcdef");
    }

    /// A sheet from rows of cells, `""` being empty and anything that parses a number.
    fn table(rows: &[&[&str]]) -> crate::Sheet {
        let mut sheet = crate::Sheet::new("S");
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let value = match (cell.is_empty(), cell.parse::<f64>()) {
                    (true, _) => continue,
                    (false, Ok(n)) => CellValue::Number(n),
                    (false, Err(_)) => CellValue::Text((*cell).to_owned()),
                };
                sheet.set(Pos::new(r as u32, c as u32), value);
            }
        }
        sheet
    }

    fn series_of(spec: &Spec) -> Vec<(&str, Option<&str>)> {
        spec.series
            .iter()
            .map(|(values, label)| (values.as_str(), label.as_deref()))
            .collect()
    }

    const DOWN: &[&[&str]] = &[
        &["Month", "Sales", "Costs"],
        &["Jan", "10", "4"],
        &["Feb", "20", "6"],
        &["Mar", "30", "9"],
        &["Apr", "40", "12"],
    ];

    const ACROSS: &[&[&str]] = &[
        &["", "Jan", "Feb", "Mar", "Apr", "May"],
        &["Sales", "10", "20", "30", "40", "50"],
        &["Costs", "4", "6", "9", "12", "15"],
    ];

    /// The shape every spreadsheet's first chart has: a column of names, a row of headings,
    /// and a column of figures per series.
    #[test]
    fn a_table_down_the_page_is_a_series_per_column() {
        let guessed = guess(&table(DOWN), Pos::new(0, 0), Pos::new(4, 2), None, 0);
        assert_eq!(
            guessed.shape,
            Shape {
                by_rows: false,
                header_row: true,
                label_column: true,
                reversed: false,
            }
        );
        assert_eq!(guessed.spec.kind, ChartKind::Bar);
        assert_eq!(guessed.spec.categories.as_deref(), Some("A2:A5"));
        assert_eq!(
            series_of(&guessed.spec),
            [("B2:B5", Some("B1")), ("C2:C5", Some("C1"))]
        );
        // Two series are told apart by a legend, and no one of them is the title.
        assert_eq!(guessed.spec.legend, Some(Legend::End));
        assert_eq!(guessed.spec.title, None);
    }

    /// Years across the top are headings, a total beside them included; numbers that only count
    /// are when the corner is empty, and otherwise the row is one of figures.
    #[test]
    fn years_in_the_first_row_are_headings() {
        let header = |first: &[&str]| {
            let second = ["North", "10", "20", "30", "60"];
            let rows = [first, &second[..first.len()]];
            let end = Pos::new(1, u32::try_from(first.len()).unwrap() - 1);
            guess(&table(&rows), Pos::new(0, 0), end, None, 0)
                .shape
                .header_row
        };
        assert!(header(&["Region", "2024", "2025", "2026"]));
        assert!(header(&["Region", "2024", "2025", "2026", "Total"]));
        assert!(header(&["Region", "2025", "2024"]));
        assert!(header(&["", "1900", "2100"]));
        assert!(header(&["", "1", "2", "3"]));
        assert!(!header(&["", "1", "2"]));
        assert!(!header(&["a", "1", "2", "3"]));
        assert!(!header(&["Region", "1899", "1900"]));
        assert!(!header(&["Region", "2100", "2101"]));
        assert!(!header(&["Region", "2024", "2024"]));
        assert!(!header(&["Region", "2024", "2025", "2027"]));
        assert!(!header(&["Region", "2024", "2024.5"]));
        assert!(!header(&["Region", "2024"]));
        assert!(!header(&["2023", "2024", "2025"]));
    }

    /// Months across the top are the categories, and each row of figures is a series.
    #[test]
    fn a_table_across_the_page_is_a_series_per_row() {
        let guessed = guess(&table(ACROSS), Pos::new(0, 0), Pos::new(2, 5), None, 0);
        assert!(guessed.shape.by_rows);
        assert_eq!(guessed.spec.categories.as_deref(), Some("B1:F1"));
        assert_eq!(
            series_of(&guessed.spec),
            [("B2:F2", Some("A2")), ("B3:F3", Some("A3"))]
        );
    }

    /// Clicking anywhere in a table means the table.
    #[test]
    fn one_cell_grows_into_the_table_around_it() {
        let mut rows: Vec<&[&str]> = ACROSS.to_vec();
        rows.push(&[]);
        rows.push(&["", "", "", "", "", "", "", "unrelated"]);
        let guessed = guess(&table(&rows), Pos::new(1, 3), Pos::new(1, 3), None, 0);
        assert_eq!(
            (guessed.start, guessed.end),
            (Pos::new(0, 0), Pos::new(2, 5))
        );
    }

    #[test]
    fn dates_along_the_categories_make_a_line() {
        let mut sheet = table(DOWN);
        for row in 1..=4 {
            sheet.set(
                Pos::new(row, 0),
                CellValue::Number(46000.0 + f64::from(row)),
            );
            sheet.set_kind(Pos::new(row, 0), crate::model::NumberKind::Date);
        }
        let guessed = guess(&sheet, Pos::new(0, 0), Pos::new(4, 2), None, 0);
        assert!(guessed.shape.label_column, "a date column names its rows");
        assert_eq!(guessed.spec.kind, ChartKind::Line);
        assert_eq!(guessed.spec.series.len(), 2);
        assert!(!guessed.spec.reversed);
        // A statement's order: the latest day first.
        for row in 1..=4 {
            sheet.set(
                Pos::new(row, 0),
                CellValue::Number(46010.0 - f64::from(row)),
            );
        }
        let guessed = guess(&sheet, Pos::new(0, 0), Pos::new(4, 2), None, 0);
        assert!(guessed.spec.reversed, "time still runs left to right");
    }

    /// A column that counts labels the rows beside it — a year is not a measurement.
    #[test]
    fn a_counting_column_labels_its_rows_rather_than_being_charted() {
        let rows: &[&[&str]] = &[
            &["Year", "Revenue"],
            &["2021", "5"],
            &["2022", "7"],
            &["2023", "6"],
        ];
        let guessed = guess(&table(rows), Pos::new(0, 0), Pos::new(3, 1), None, 0);
        assert!(guessed.shape.label_column);
        assert_eq!(guessed.spec.categories.as_deref(), Some("A2:A4"));
        assert_eq!(series_of(&guessed.spec), [("B2:B4", Some("B1"))]);
        // One series is what the chart is of: its name is the title, and it needs no legend.
        assert_eq!(guessed.spec.title.as_deref(), Some("Revenue"));
        assert_eq!(guessed.spec.legend, None);
        // Figures that do not count are figures.
        let rows: &[&[&str]] = &[&["A", "B"], &["3", "5"], &["1", "7"], &["8", "6"]];
        let guessed = guess(&table(rows), Pos::new(0, 0), Pos::new(3, 1), None, 0);
        assert!(!guessed.shape.label_column);
        assert_eq!(guessed.spec.series.len(), 2);
    }

    /// A table that lists the latest year first is drawn from the right, so the years still
    /// run left to right; one listed oldest first is not.
    #[test]
    fn newest_first_is_drawn_from_the_right() {
        let rows: &[&[&str]] = &[
            &["Year", "Revenue"],
            &["2023", "6"],
            &["2022", "7"],
            &["2021", "5"],
        ];
        let guessed = guess(&table(rows), Pos::new(0, 0), Pos::new(3, 1), None, 0);
        assert!(guessed.shape.reversed);
        assert!(guessed.spec.reversed);
        let rows: &[&[&str]] = &[
            &["Year", "Revenue"],
            &["2021", "5"],
            &["2022", "7"],
            &["2023", "6"],
        ];
        let guessed = guess(&table(rows), Pos::new(0, 0), Pos::new(3, 1), None, 0);
        assert!(!guessed.spec.reversed);
        // Names say nothing about order.
        let guessed = guess(&table(DOWN), Pos::new(0, 0), Pos::new(4, 2), None, 0);
        assert!(!guessed.spec.reversed);
    }

    #[test]
    fn a_bare_column_of_figures_is_one_series_with_nothing_naming_it() {
        let rows: &[&[&str]] = &[&["3"], &["1"], &["4"]];
        let guessed = guess(&table(rows), Pos::new(0, 0), Pos::new(2, 0), None, 0);
        assert_eq!(guessed.spec.categories, None);
        assert_eq!(series_of(&guessed.spec), [("A1:A3", None)]);
    }

    /// A person overruling the guess gets exactly what they said, and the rest follows.
    #[test]
    fn a_shape_given_is_a_shape_obeyed() {
        let columns = Shape {
            by_rows: false,
            header_row: true,
            label_column: true,
            reversed: false,
        };
        let guessed = guess(
            &table(ACROSS),
            Pos::new(0, 0),
            Pos::new(2, 5),
            Some(columns),
            0,
        );
        assert_eq!(guessed.shape, columns);
        assert_eq!(guessed.spec.categories.as_deref(), Some("A2:A3"));
        assert_eq!(guessed.spec.series.len(), 5);
        assert_eq!(guessed.spec.series[0], ("B2:B3".into(), Some("B1".into())));
    }

    #[test]
    fn a_block_with_no_figures_in_it_charts_nothing() {
        let rows: &[&[&str]] = &[&["a", "b"], &["c", "d"]];
        let guessed = guess(&table(rows), Pos::new(0, 0), Pos::new(1, 1), None, 0);
        assert!(guessed.spec.series.is_empty(), "{:?}", guessed.spec.series);
        assert_eq!(guessed.spec.categories, None);
    }

    /// The value axis is spelled as its source is — grouped thousands, a percentage — unless that
    /// spelling would show two ticks the same.
    #[test]
    fn a_tick_is_spelled_in_the_series_own_format() {
        use crate::numfmt::{Kind, preset};
        let with = |format| ChartData {
            value_format: Some((format, None)),
            ..pie_of(&[1.0])
        };
        let ticks = axis_ticks(0.0, 150_000.0, Scale::default());
        assert_eq!(pie_of(&[1.0]).tick_label(&ticks, 150_000.0), "150000");
        let grouped = with(preset(Kind::Number, 0, true, ""));
        assert_eq!(grouped.tick_label(&ticks, 150_000.0), "150,000");
        let share = with(preset(Kind::Percentage, 0, false, ""));
        assert_eq!(
            share.tick_label(&axis_ticks(0.0, 0.5, Scale::default()), 0.2),
            "20%"
        );
        // Halves in a format with no decimals would read 0, 1, 1, 2.
        let halves = axis_ticks(0.0, 2.0, Scale::default());
        assert_eq!(halves.step, 0.5);
        assert_eq!(grouped.tick_label(&halves, 1.5), "1.5");
    }

    fn pie_of(values: &[f64]) -> ChartData {
        ChartData {
            kind: ChartKind::Pie,
            categories: Vec::new(),
            series: vec![(String::new(), values.to_vec())],
            value_format: None,
            kinds: Vec::new(),
            stacked: false,
            reversed: false,
        }
    }

    /// Both directions start at twelve o'clock and cover the whole turn; only the sign of the
    /// sweep differs, which is the whole of what `chart:reverse-direction` changes.
    #[test]
    fn a_pie_runs_from_twelve_either_way_round() {
        let data = pie_of(&[1.0, 3.0]);
        for clockwise in [true, false] {
            let slices = pie_slices(&data, clockwise);
            assert_eq!(slices.len(), 2);
            assert_eq!(slices[0].start, TWELVE);
            let turned: f64 = slices.iter().map(|s| s.sweep.abs()).sum();
            assert!((turned - std::f64::consts::TAU).abs() < 1e-9);
            assert_eq!(slices[0].sweep > 0.0, clockwise);
            assert!((slices[1].start - (TWELVE + slices[0].sweep)).abs() < 1e-12);
        }
    }

    /// A point just clockwise of twelve is in the first slice of a clockwise pie and the last of a
    /// counter-clockwise one.
    #[test]
    fn a_hit_just_right_of_twelve_depends_on_which_way_the_pie_runs() {
        let data = pie_of(&[1.0, 1.0, 1.0, 1.0]);
        let just_right_of_twelve = TWELVE + 0.1;
        let just_left_of_twelve = TWELVE - 0.1;
        assert_eq!(pie_slice_at(&data, true, just_right_of_twelve), Some(0));
        assert_eq!(pie_slice_at(&data, false, just_right_of_twelve), Some(3));
        assert_eq!(pie_slice_at(&data, false, just_left_of_twelve), Some(0));
        assert_eq!(pie_slice_at(&data, true, just_left_of_twelve), Some(3));
        // Six o'clock is the boundary between the second and third quarters either way; just
        // past it, travelling each way, is the third slice.
        let six = std::f64::consts::FRAC_PI_2;
        assert_eq!(pie_slice_at(&data, true, six + 0.1), Some(2));
        assert_eq!(pie_slice_at(&data, false, six - 0.1), Some(2));
    }

    /// A value that takes no slice is skipped, but the slices after it keep their own positions
    /// — a colour and a category name are looked up by position, not by slice.
    #[test]
    fn a_zero_takes_no_slice_and_moves_nobody_elses_position() {
        let slices = pie_slices(&pie_of(&[2.0, 0.0, -1.0, 2.0]), true);
        let points: Vec<usize> = slices.iter().map(|s| s.point).collect();
        assert_eq!(points, [0, 3]);
        assert!(
            pie_slices(&pie_of(&[0.0, 0.0]), true).is_empty(),
            "{:?}",
            pie_slices(&pie_of(&[0.0, 0.0]), true)
        );
        assert!(
            pie_slices(&pie_of(&[f64::NAN]), true).is_empty(),
            "{:?}",
            pie_slices(&pie_of(&[f64::NAN]), true)
        );
    }

    #[test]
    fn a_line_colours_per_series_by_default() {
        let mut chart = Chart::new(
            ChartKind::Line,
            "0cm".into(),
            "0cm".into(),
            "1cm".into(),
            "1cm".into(),
        );
        chart.series = vec![series("B1:B3"), series("C1:C3")];
        assert_eq!(effective_color(&chart, 0, None), series_color(0));
        assert_eq!(effective_color(&chart, 1, None), series_color(1));
    }

    #[test]
    fn a_point_override_beats_the_default_cycle() {
        let mut chart = Chart::new(
            ChartKind::Pie,
            "0cm".into(),
            "0cm".into(),
            "1cm".into(),
            "1cm".into(),
        );
        let mut s = series("B1:B3");
        s.point_colors = vec![None, Some("#123456".to_owned())];
        chart.series = vec![s];
        assert_eq!(effective_color(&chart, 0, Some(0)), series_color(0));
        assert_eq!(effective_color(&chart, 0, Some(1)), "#123456");
    }

    #[test]
    fn an_axis_does_not_waste_a_third_of_its_plot() {
        let ticks = axis_ticks(0.0, 100_679.0, Scale::default());
        assert_eq!((ticks.step, ticks.high), (20_000.0, 120_000.0));
    }

    #[test]
    fn ticks_run_from_zero_to_at_least_the_largest_value() {
        for max in [1.0, 7.0, 99.0, 100.0, 1234.0, 0.37] {
            let ticks = axis_ticks(0.0, max, Scale::default());
            assert_eq!(ticks.values.first(), Some(&0.0), "max {max}");
            assert!(ticks.high >= max, "max {max} ticked to {}", ticks.high);
            // Near enough to the target that the axis reads as a scale rather than a ladder
            // or a pair of endpoints.
            assert!(
                (3..=11).contains(&ticks.values.len()),
                "max {max} gave {} ticks",
                ticks.values.len()
            );
        }
    }

    #[test]
    fn a_tick_is_spelled_with_the_decimals_its_own_step_needs() {
        assert_eq!(
            axis_ticks(0.0, 1000.0, Scale::default()).label(400.0),
            "400"
        );
        let tenths = axis_ticks(0.0, 0.5, Scale::default());
        assert_eq!(tenths.label(tenths.values[3]), "0.3");
    }

    #[test]
    fn an_axis_of_nothing_still_has_a_scale_rather_than_dividing_by_zero() {
        let ticks = axis_ticks(0.0, 0.0, Scale::default());
        assert!(ticks.high > 0.0);
        assert_eq!(axis_ticks(0.0, f64::NAN, Scale::default()).high, 1.0);
    }

    fn scale(min: Option<f64>, max: Option<f64>, log: bool) -> Scale {
        Scale { min, max, log }
    }

    #[test]
    fn a_stated_end_is_where_the_axis_ends_and_its_ticks_count_from_the_lower_one() {
        let ticks = axis_ticks(85.0, 120.0, scale(Some(90.0), None, false));
        assert_eq!(
            ticks.values,
            [90.0, 95.0, 100.0, 105.0, 110.0, 115.0, 120.0]
        );
        assert_eq!((ticks.low, ticks.high), (90.0, 120.0));
        let ticks = axis_ticks(85.0, 120.0, scale(Some(91.5), None, false));
        assert_eq!(ticks.values[..2], [91.5, 96.5]);
        assert_eq!(ticks.label(ticks.values[1]), "96.5");
        // A maximum no tick falls on is still the end.
        let ticks = axis_ticks(10.0, 80.0, scale(Some(7.0), Some(93.0), false));
        assert_eq!(ticks.high, 93.0);
        assert_eq!(ticks.values.last(), Some(&87.0));
        // With only a maximum the axis still starts at zero, and one below the data still has room.
        assert_eq!(
            axis_ticks(85.0, 120.0, scale(None, Some(125.0), false)).low,
            0.0
        );
        let below = axis_ticks(5.0, 20.0, scale(None, Some(-5.0), false));
        assert_eq!((below.low, below.high), (-6.0, -5.0));
        // Not above the minimum, a maximum is ignored.
        let crossed = axis_ticks(10.0, 80.0, scale(Some(50.0), Some(20.0), false));
        assert_eq!((crossed.low, crossed.high), (50.0, 80.0));
    }

    #[test]
    fn an_axis_reaches_below_zero_for_values_that_do() {
        let ticks = axis_ticks(-35.0, 50.0, Scale::default());
        assert_eq!(ticks.values, [-40.0, -20.0, 0.0, 20.0, 40.0, 60.0]);
        assert!(ticks.crosses_zero());
        assert_eq!(ticks.base(), 0.4);
        let all = axis_ticks(-80.0, -20.0, Scale::default());
        assert_eq!((all.low, all.high, all.base()), (-80.0, 0.0, 1.0));
        assert!(!all.crosses_zero());
    }

    #[test]
    fn a_logarithmic_axis_ticks_at_tenfolds_around_its_data() {
        let log = |lowest, highest, min, max| axis_ticks(lowest, highest, scale(min, max, true));
        let ticks = log(2_000.0, 80_000.0, None, None);
        assert_eq!(ticks.values, [1_000.0, 10_000.0, 100_000.0]);
        assert!((ticks.place(10_000.0).unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(ticks.place(0.0), None);
        assert_eq!(ticks.place(-3.0), None);
        assert_eq!(ticks.base(), 0.0);
        // Data inside one decade gets the one below as well.
        assert_eq!(log(200.0, 500.0, None, None).values, [10.0, 100.0, 1_000.0]);
        assert_eq!(log(20.0, 400.0, Some(5.0), None).values, [5.0, 50.0, 500.0]);
        // A minimum it has no place for is ignored.
        assert_eq!(log(200.0, 500.0, Some(0.0), None).low, 10.0);
        // More than ten decades take a tick every second one.
        let wide = log(1.0, 1e12, None, None);
        assert_eq!(wide.values.len(), 7);
        assert!((wide.values[1] - 100.0).abs() < 1e-9);
        assert_eq!(wide.label(100.0), "100");
        // Nothing it could show still is a scale.
        assert_eq!(log(0.0, 0.0, None, None).values, [1.0, 10.0]);
    }

    #[test]
    fn a_scale_says_what_it_carries() {
        assert_eq!(scale(None, None, false).summary(), "");
        assert_eq!(scale(Some(90.0), None, false).summary(), "from 90");
        assert_eq!(scale(None, Some(1.5), false).summary(), "to 1.5");
        assert_eq!(scale(None, None, true).summary(), "logarithmic");
        assert_eq!(
            scale(Some(1.0), Some(100.0), true).summary(),
            "from 1 to 100, logarithmic"
        );
        assert_eq!(Scale::parse(" 90 "), Ok(Some(90.0)));
        assert_eq!(Scale::parse("auto"), Ok(None));
        assert_eq!(Scale::parse(""), Ok(None));
        assert!(Scale::parse("inf").is_err());
        assert!(Scale::parse("ninety").unwrap_err().contains("ninety"));
    }

    #[test]
    fn a_series_colour_override_beats_the_default_cycle_for_a_line() {
        let mut chart = Chart::new(
            ChartKind::Line,
            "0cm".into(),
            "0cm".into(),
            "1cm".into(),
            "1cm".into(),
        );
        let mut s = series("B1:B3");
        s.color = Some("#abcdef".to_owned());
        chart.series = vec![s];
        assert_eq!(effective_color(&chart, 0, None), "#abcdef");
    }
}
