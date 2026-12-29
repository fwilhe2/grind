// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Data bars: a bar behind a cell's number, as long as the number is large within its range
//! (`doc/ods-format.md` §3.6, LibreOffice's `calcext:data-bar`, measured).
//!
//! A sheet keeps its [`DataBar`]s beside its rules, and a cell in several has the first. What a cell's
//! bar looks like is worked out here as fractions of the cell ([`Drawn`]).

use grind_core::tr;
use serde::{Deserialize, Serialize};

use crate::formula::eval::{Address, Engine};
use crate::model::{CellValue, Document, Pos, Sheet};
use crate::{Error, Result, a1};

/// The value the shortest or the longest bar stands for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum End {
    /// The smallest or largest number of the range, or 0 where that is further out.
    Automatic,
    /// The smallest or largest number of the range.
    Extreme,
    Number(f64),
    /// So many percent of the way from the smallest number to the largest.
    Percent(f64),
    /// The number so many percent of the range's numbers are below.
    Percentile(f64),
    /// OpenFormula in ODF syntax, read from the first range's top-left cell.
    Formula(String),
}

/// Which of a data bar's two ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Shortest,
    Longest,
}

impl End {
    /// It in the few words [`End::read`] reads: `auto`, `smallest` or `largest`, `5`, `10%`,
    /// `percentile 90` or `=[.C1]*2`.
    #[must_use]
    pub fn words(&self, which: Which) -> String {
        match self {
            End::Automatic => "auto".to_owned(),
            End::Extreme => which.extreme().to_owned(),
            End::Number(n) => n.to_string(),
            End::Percent(p) => format!("{p}%"),
            End::Percentile(p) => format!("percentile {p}"),
            End::Formula(formula) => format!("={formula}"),
        }
    }

    pub fn read(text: &str, which: Which) -> Result<End> {
        let text = text.trim();
        let number = |text: &str| text.trim().parse().ok().filter(|n: &f64| n.is_finite());
        let lower = text.to_ascii_lowercase();
        let read = if let Some(formula) = text.strip_prefix('=') {
            Some(End::Formula(formula.trim().to_owned()))
        } else if lower == "auto" {
            Some(End::Automatic)
        } else if lower == which.extreme() {
            Some(End::Extreme)
        } else if let Some(percent) = text.strip_suffix('%') {
            number(percent).map(End::Percent)
        } else if let Some(percent) = lower.strip_prefix("percentile") {
            number(percent).map(End::Percentile)
        } else {
            number(text).map(End::Number)
        };
        let read = read.ok_or_else(|| {
            Error::Formula(tr!(
                "\"{text}\" is not where a bar ends: write auto, {extreme}, a number, 10%, percentile 10 or a formula",
                text = text,
                extreme = which.extreme()
            ))
        })?;
        read.wrong()
            .map_or(Ok(read), |why| Err(Error::Formula(why)))
    }

    /// Why it stands for nothing, for a person.
    pub(crate) fn wrong(&self) -> Option<String> {
        match self {
            End::Number(n) if !n.is_finite() => Some(tr!("“{text}” is not a number", text = n)),
            End::Percent(p) | End::Percentile(p) if !(0.0..=100.0).contains(p) => {
                Some(tr!("a percentage is from 0 to 100").to_owned())
            }
            End::Formula(formula) => {
                let why = crate::formula::parse::parse(formula).err()?;
                Some(tr!(
                    "\"{text}\" is not a formula: {why}",
                    text = formula,
                    why = why
                ))
            }
            _ => None,
        }
    }
}

impl Which {
    fn extreme(self) -> &'static str {
        match self {
            Which::Shortest => "smallest",
            Which::Longest => "largest",
        }
    }
}

/// Where the bars start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    /// At zero, wherever that is between the ends.
    Automatic,
    /// In the middle of the cell, both sides to one measure.
    Middle,
    /// At the left edge, negative numbers too. The only one [`DataBar::lengths`] are for.
    None,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::Automatic, Axis::Middle, Axis::None];

    /// Its word on the command line and in a projection.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Axis::Automatic => "automatic",
            Axis::Middle => "middle",
            Axis::None => "none",
        }
    }

    #[must_use]
    pub fn named(word: &str) -> Option<Axis> {
        Self::ALL.into_iter().find(|axis| axis.word() == word)
    }
}

/// A data bar over some ranges.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DataBar {
    /// Each top-left and bottom-right inclusive; their numbers are measured together.
    pub ranges: Vec<(Pos, Pos)>,
    /// `#rrggbb`.
    pub color: String,
    /// The bars of negative numbers; `None` is [`DataBar::color`].
    pub negative: Option<String>,
    /// `None` is black, which a dark window draws light.
    pub axis_color: Option<String>,
    pub axis: Axis,
    /// The shortest and longest bar in percent of the cell, where there is no axis.
    pub lengths: (f64, f64),
    /// What the shortest and the longest bar stand for.
    pub ends: (End, End),
    pub gradient: bool,
    /// Whether the number is drawn too.
    pub show_value: bool,
}

/// One cell's bar. Places are fractions of the cell's width from its left edge.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    /// Where the bar starts, and where it ends: left of the start for a negative number's. The
    /// same where the number has none.
    pub from: f64,
    pub to: f64,
    /// Where the axis is drawn, in a range with numbers on both sides of it.
    pub axis: Option<f64>,
    pub color: String,
    pub axis_color: Option<String>,
    pub gradient: bool,
    pub show_value: bool,
}

impl DataBar {
    /// What a window offers: a name, the colour, and that of negative numbers beside it, apart from
    /// it for an eye that does not tell red from green. A new bar has the first.
    pub const COLORS: [(&str, &str, &str); 6] = [
        ("Blue", "#4a86c8", "#e0853a"),
        ("Teal", "#2f9e8f", "#c8649b"),
        ("Green", "#6aa84f", "#9a6fc4"),
        ("Purple", "#8e6fc4", "#d9a02b"),
        ("Orange", "#e0853a", "#4a86c8"),
        ("Grey", "#7d8a99", "#c26a4a"),
    ];

    /// Change its colour, and the negative one with it unless that was chosen apart.
    pub fn set_color(&mut self, color: impl Into<String>) {
        let color = color.into();
        if self.negative == beside(&self.color) {
            self.negative = beside(&color);
        }
        self.color = color;
    }

    /// A bar over one range with everything else as a new one has it.
    #[must_use]
    pub fn over(start: Pos, end: Pos, color: impl Into<String>) -> Self {
        let color = color.into();
        DataBar {
            ranges: vec![(start, end)],
            negative: beside(&color),
            color,
            axis_color: None,
            axis: Axis::Automatic,
            lengths: (0.0, 100.0),
            ends: (End::Automatic, End::Automatic),
            gradient: true,
            show_value: true,
        }
    }

    /// Whether `pos` is in one of its ranges.
    #[must_use]
    pub fn covers(&self, pos: Pos) -> bool {
        (self.ranges.iter()).any(|(start, end)| crate::rule::within(pos, *start, *end))
    }

    /// Its ranges, colour, and what differs from a new bar: `B2:B9 #3366cc, to 90%, solid`.
    #[must_use]
    pub fn words(&self) -> String {
        let ranges: Vec<String> = (self.ranges.iter())
            .map(|(start, end)| format!("{}:{}", a1::format(None, *start), a1::format(None, *end)))
            .collect();
        let mut out = format!("{} {}", ranges.join(" "), self.color);
        let mut say = |words: &str| {
            out.push_str(", ");
            out.push_str(words);
        };
        if let Some(negative) = &self.negative {
            say(&format!("negative {negative}"));
        }
        if self.ends.0 != End::Automatic {
            say(&format!("from {}", self.ends.0.words(Which::Shortest)));
        }
        if self.ends.1 != End::Automatic {
            say(&format!("to {}", self.ends.1.words(Which::Longest)));
        }
        if self.axis != Axis::Automatic {
            say(&format!("axis {}", self.axis.word()));
        }
        if let Some(color) = &self.axis_color {
            say(&format!("axis colour {color}"));
        }
        if self.lengths != (0.0, 100.0) {
            say(&format!("{} to {}% long", self.lengths.0, self.lengths.1));
        }
        if !self.gradient {
            say("solid");
        }
        if !self.show_value {
            say("no number");
        }
        out
    }

    /// It with the formulas among its ends as `rewrite` has them, `None` when that changes none.
    pub(crate) fn rewritten(&self, rewrite: impl Fn(&str) -> Option<String>) -> Option<DataBar> {
        let end = |end: &End| match end {
            End::Formula(formula) => rewrite(formula).map(End::Formula),
            _ => None,
        };
        let ends = (end(&self.ends.0), end(&self.ends.1));
        (ends.0.is_some() || ends.1.is_some()).then(|| DataBar {
            ends: (
                ends.0.unwrap_or_else(|| self.ends.0.clone()),
                ends.1.unwrap_or_else(|| self.ends.1.clone()),
            ),
            ..self.clone()
        })
    }

    /// Why it cannot be drawn, for a person.
    pub(crate) fn wrong(&self) -> Option<String> {
        if self.ranges.is_empty() {
            return Some(tr!("a data bar needs a range to apply to").to_owned());
        }
        let colors = [
            Some(&self.color),
            self.negative.as_ref(),
            self.axis_color.as_ref(),
        ];
        for color in colors.into_iter().flatten() {
            if grind_core::color::parse(color).is_none() {
                return Some(tr!("\"{text}\" is not a colour like #3366cc", text = color));
            }
        }
        if let Some(why) = self.ends.0.wrong().or_else(|| self.ends.1.wrong()) {
            return Some(why);
        }
        let (short, long) = self.lengths;
        if !(0.0 <= short && short <= long && long <= 100.0) {
            return Some(
                tr!("the shortest and longest bar are percentages of the cell, the shortest first")
                    .to_owned(),
            );
        }
        None
    }

    /// The values its ends stand for on `sheet` now. `None` where the range has no number, or an
    /// end's formula gives none.
    pub(crate) fn measured(
        &self,
        doc: &Document,
        engine: &mut Engine,
        sheet: usize,
    ) -> Option<(f64, f64)> {
        let cells = doc.sheet(sheet)?;
        let mut numbers = self.numbers(cells);
        let (low, high) = (numbers.iter()).fold(None, |span: Option<(f64, f64)>, n| {
            let (low, high) = span.unwrap_or((*n, *n));
            Some((low.min(*n), high.max(*n)))
        })?;
        let base = Address::new(sheet, self.ranges.first()?.0);
        let mut end = |end: &End, extreme: f64, automatic: f64| match end {
            End::Automatic => Some(automatic),
            End::Extreme => Some(extreme),
            End::Number(n) => Some(*n),
            End::Percent(p) => Some(low + (high - low) * p / 100.0),
            End::Percentile(p) => Some(percentile(&mut numbers, *p)),
            End::Formula(formula) => {
                number(&crate::formula::eval::to_cell(engine.eval(formula, base)))
            }
        };
        let ends = (
            end(&self.ends.0, low, low.min(0.0))?,
            end(&self.ends.1, high, high.max(0.0))?,
        );
        (ends.0.is_finite() && ends.1.is_finite()).then_some(ends)
    }

    /// Every number in its ranges.
    fn numbers(&self, sheet: &Sheet) -> Vec<f64> {
        let (rows, cols) = (sheet.used_rows(), sheet.used_cols());
        let mut out = Vec::new();
        for (start, end) in &self.ranges {
            for col in start.col..cols.min(end.col.saturating_add(1)) {
                for row in start.row..rows.min(end.row.saturating_add(1)) {
                    out.extend(number(&sheet.get(Pos::new(row, col))));
                }
            }
        }
        out
    }

    /// The bar of a cell holding `value`, between `ends` as [`DataBar::measured`] found them.
    /// `None` for what is no number.
    #[must_use]
    pub(crate) fn drawn(&self, value: &CellValue, (low, high): (f64, f64)) -> Option<Drawn> {
        let value = number(value)?;
        let along = if low < high {
            ((value - low) / (high - low)).clamp(0.0, 1.0)
        } else {
            f64::from(u8::from(value > high))
        };
        let (from, to, axis) = match self.axis {
            Axis::None => {
                let (short, long) = (self.lengths.0 / 100.0, self.lengths.1 / 100.0);
                (0.0, short + along * (long - short), None)
            }
            Axis::Middle => {
                let most = low.abs().max(high.abs());
                let side = if most > 0.0 { value / most } else { 0.0 };
                (0.5, 0.5 + side.clamp(-1.0, 1.0) / 2.0, Some(0.5))
            }
            Axis::Automatic if low >= 0.0 => (0.0, along, None),
            Axis::Automatic if high <= 0.0 => (1.0, along, None),
            Axis::Automatic => {
                let zero = -low / (high - low);
                (zero, along, Some(zero))
            }
        };
        let color = self.negative.as_ref().filter(|_| value < 0.0);
        Some(Drawn {
            from,
            to,
            axis,
            color: color.unwrap_or(&self.color).clone(),
            axis_color: self.axis_color.clone(),
            gradient: self.gradient,
            show_value: self.show_value,
        })
    }
}

/// The negative colour that goes with one of [`DataBar::COLORS`].
fn beside(color: &str) -> Option<String> {
    let mut all = DataBar::COLORS.iter();
    let (_, _, negative) = all.find(|(_, one, _)| *one == color)?;
    Some((*negative).to_owned())
}

/// A value as a bar measures it: `TRUE` is 1, and text is no number.
fn number(value: &CellValue) -> Option<f64> {
    match value {
        CellValue::Number(n) => Some(*n),
        CellValue::Bool(b) => Some(f64::from(u8::from(*b))),
        CellValue::Empty | CellValue::Text(_) => None,
    }
}

/// `PERCENTILE` of some numbers, at least one.
fn percentile(numbers: &mut [f64], percent: f64) -> f64 {
    numbers.sort_unstable_by(f64::total_cmp);
    let last = numbers.len() - 1;
    let at = (percent / 100.0).clamp(0.0, 1.0) * last as f64;
    let below = at.floor() as usize;
    let above = (below + 1).min(last);
    numbers[below] + (numbers[above] - numbers[below]) * at.fract()
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: [f64; 5] = [1.0, 2.0, 3.0, 4.0, 5.0];
    const N: [f64; 5] = [-1.0, 0.0, 1.0, 2.0, 4.0];
    const AUTO: (End, End) = (End::Automatic, End::Automatic);
    const EXTREME: (End, End) = (End::Extreme, End::Extreme);

    /// Start and end of each cell's bar in whole percent, as measured off LibreOffice's page, `None`
    /// for no bar.
    fn bars(values: &[f64], change: impl Fn(&mut DataBar)) -> Vec<Option<(i32, i32)>> {
        let mut doc = Document {
            sheets: vec![Sheet::new("S")],
            ..Default::default()
        };
        for (row, value) in values.iter().enumerate() {
            doc.sheets[0].set(Pos::new(row as u32, 0), CellValue::Number(*value));
        }
        let end = Pos::new(values.len() as u32 - 1, 0);
        let mut bar = DataBar::over(Pos::new(0, 0), end, "#3366cc");
        change(&mut bar);
        let ends = bar.measured(&doc, &mut Engine::over_cached(&doc), 0);
        (values.iter())
            .map(|value| {
                let drawn = bar
                    .drawn(&CellValue::Number(*value), ends.unwrap())
                    .unwrap();
                let percent = |at: f64| (at * 100.0).round() as i32;
                (drawn.from != drawn.to).then(|| (percent(drawn.from), percent(drawn.to)))
            })
            .collect()
    }

    fn from_left(tips: &[i32]) -> Vec<Option<(i32, i32)>> {
        tips.iter()
            .map(|tip| (*tip != 0).then_some((0, *tip)))
            .collect()
    }

    #[test]
    fn bars_start_at_zero_unless_told_otherwise() {
        assert_eq!(bars(&V, |_| {}), from_left(&[20, 40, 60, 80, 100]));
        assert_eq!(
            bars(&V, |b| b.ends = EXTREME),
            from_left(&[0, 25, 50, 75, 100])
        );
        assert_eq!(
            bars(&N, |_| {}),
            [
                Some((20, 0)),
                None,
                Some((20, 40)),
                Some((20, 60)),
                Some((20, 100))
            ]
        );
        assert_eq!(
            bars(&[-1.0, -2.0, -4.0], |_| {}),
            [Some((100, 75)), Some((100, 50)), Some((100, 0))]
        );
    }

    #[test]
    fn a_middle_axis_measures_both_sides_alike() {
        let middle = |b: &mut DataBar| b.axis = Axis::Middle;
        assert_eq!(
            bars(&N, middle),
            [
                Some((50, 38)),
                None,
                Some((50, 63)),
                Some((50, 75)),
                Some((50, 100))
            ]
        );
        assert_eq!(bars(&V, middle)[0], Some((50, 60)));
        assert_eq!(bars(&[-1.0, -2.0, -4.0], middle)[2], Some((50, 0)));
    }

    #[test]
    fn lengths_count_only_without_an_axis() {
        let short = |b: &mut DataBar| {
            b.lengths = (10.0, 90.0);
            b.ends = EXTREME;
        };
        assert_eq!(bars(&V, short), from_left(&[0, 25, 50, 75, 100]));
        let without = |b: &mut DataBar| {
            short(b);
            b.axis = Axis::None;
        };
        assert_eq!(bars(&V, without), from_left(&[10, 30, 50, 70, 90]));
        assert_eq!(bars(&N, without), from_left(&[10, 26, 42, 58, 90]));
        assert_eq!(bars(&[3.0; 3], without), from_left(&[10, 10, 10]));
        let within = |b: &mut DataBar| {
            without(b);
            b.ends = (End::Number(2.0), End::Number(4.0));
        };
        assert_eq!(bars(&V, within), from_left(&[10, 10, 50, 90, 90]));
    }

    #[test]
    fn ends_are_measured_over_the_range() {
        let skewed = [0.0, 1.0, 2.0, 3.0, 100.0];
        let to = |values: &[f64], low: End, high: End| {
            bars(values, |b| b.ends = (low.clone(), high.clone()))
        };
        let percent = to(&skewed, End::Percent(10.0), End::Percent(50.0));
        assert_eq!(percent, from_left(&[0, 0, 0, 0, 100]));
        let percentile = to(&skewed, End::Percentile(10.0), End::Percentile(75.0));
        assert_eq!(percentile, from_left(&[0, 23, 62, 100, 100]));
        let formula = |text: &str| End::Formula(text.into());
        let formulas = to(&V, formula("1+1"), formula("[.$A$4]"));
        assert_eq!(formulas, from_left(&[0, 0, 50, 100, 100]));
        // Past zero at one end only.
        let past = to(&[-6.0, -1.0, 1.0, 8.0], End::Number(-2.0), End::Number(4.0));
        let zero = 33;
        assert_eq!(past[0], Some((zero, 0)));
        assert_eq!(past[1], Some((zero, 17)));
        assert_eq!(past[2], Some((zero, 50)));
        assert_eq!(past[3], Some((zero, 100)));
        assert_eq!(to(&[3.0; 2], End::Extreme, End::Extreme), [None, None]);
        assert_eq!(to(&[3.0; 2], AUTO.0, AUTO.1), from_left(&[100, 100]));
    }

    #[test]
    fn only_numbers_have_a_bar_and_count() {
        let mut doc = Document {
            sheets: vec![Sheet::new("S")],
            ..Default::default()
        };
        let bar = DataBar {
            negative: Some("#cc0000".into()),
            ..DataBar::over(Pos::new(0, 0), Pos::new(9, 0), "#3366cc")
        };
        let measured = |doc: &Document| bar.measured(doc, &mut Engine::over_cached(doc), 0);
        assert_eq!(measured(&doc), None, "nothing to measure");
        for (row, value) in [
            CellValue::Number(2.0),
            CellValue::Text("9".into()),
            CellValue::Bool(true),
            CellValue::Number(4.0),
        ]
        .into_iter()
        .enumerate()
        {
            doc.sheets[0].set(Pos::new(row as u32, 0), value);
        }
        let ends = measured(&doc).unwrap();
        assert_eq!(ends, (0.0, 4.0));
        assert_eq!(bar.drawn(&CellValue::Text("9".into()), ends), None);
        assert_eq!(bar.drawn(&CellValue::Empty, ends), None);
        let ticked = bar.drawn(&CellValue::Bool(true), ends).unwrap();
        assert_eq!((ticked.from, ticked.to, ticked.axis), (0.0, 0.25, None));
        let below = bar.drawn(&CellValue::Number(-1.0), (-1.0, 4.0)).unwrap();
        assert_eq!((below.color.as_str(), below.axis), ("#cc0000", Some(0.2)));
    }
}
