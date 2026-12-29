// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Data bars: a bar behind a cell's number, as long as the number is large within its range
//! (`doc/ods-format.md` §3.6, LibreOffice's `calcext:data-bar`, measured).
//!
//! A sheet keeps its [`DataBar`]s beside its rules, and a cell in several has the first. What a cell's
//! bar looks like is worked out here as fractions of the cell ([`Drawn`]).

mod choice;

pub use choice::{BarChoice, bar_columns};

use grind_core::color::{self, Rgb};
use grind_core::{said, tr, tr_later};
use serde::{Deserialize, Serialize};

use crate::formula::display;
use crate::formula::eval::{Address, Engine};
use crate::model::{CellValue, Document, Pos, Sheet};
use crate::nav::Selection;
use crate::{Error, Result};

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

    /// What a window lists to choose an end from; [`End::kind`] is the place in it.
    #[must_use]
    pub fn kinds(which: Which) -> [&'static str; 6] {
        let extreme = match which {
            Which::Shortest => tr!("Smallest number"),
            Which::Longest => tr!("Largest number"),
        };
        let own = [tr!("Automatic"), extreme, tr!("Number")];
        let [automatic, extreme, number] = own;
        let rest = [tr!("Percent"), tr!("Percentile"), tr!("Formula")];
        let [percent, percentile, formula] = rest;
        [automatic, extreme, number, percent, percentile, formula]
    }

    #[must_use]
    pub fn kind(&self) -> usize {
        match self {
            End::Automatic => 0,
            End::Extreme => 1,
            End::Number(_) => 2,
            End::Percent(_) => 3,
            End::Percentile(_) => 4,
            End::Formula(_) => 5,
        }
    }

    /// What is in the field beside the list, empty where there is none.
    #[must_use]
    pub fn value(&self) -> String {
        match self {
            End::Automatic | End::Extreme => String::new(),
            End::Number(n) | End::Percent(n) | End::Percentile(n) => n.to_string(),
            End::Formula(formula) => {
                display::to_display(formula).unwrap_or_else(|_| format!("={formula}"))
            }
        }
    }

    /// What one just chosen from the list is, `None` for a formula, which has to be typed.
    #[must_use]
    pub fn first(kind: usize, which: Which) -> Option<End> {
        let (percent, number) = match which {
            Which::Shortest => (10.0, 0.0),
            Which::Longest => (90.0, 100.0),
        };
        [
            End::Automatic,
            End::Extreme,
            End::Number(number),
            End::Percent(percent),
            End::Percentile(percent),
        ]
        .into_iter()
        .nth(kind)
    }

    /// One from the list with what was typed beside it.
    pub fn typed(kind: usize, text: &str, which: Which) -> Result<End> {
        let text = text.trim();
        let number = || {
            let number = text.trim_end_matches('%').trim_end().parse();
            number.map_err(|_| Error::Formula(tr!("“{text}” is not a number", text = text)))
        };
        let end = match kind {
            0 => End::Automatic,
            1 => End::Extreme,
            2 => End::Number(number()?),
            3 => End::Percent(number()?),
            4 => End::Percentile(number()?),
            _ => return end_of(&format!("={}", text.trim_start_matches('=')), which),
        };
        end.wrong().map_or(Ok(end), |why| Err(Error::Formula(why)))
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

    /// What a window calls it.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Axis::Automatic => tr!("At zero"),
            Axis::Middle => tr!("In the middle"),
            Axis::None => tr!("At the left edge"),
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
    /// Whether a window draws the number too. A cell's text says it either way.
    pub show_value: bool,
}

impl DataBar {
    /// What a window offers: a name, the colour, and that of negative numbers beside it, apart from
    /// it for an eye that does not tell red from green. A new bar has the first.
    pub const COLORS: [(&str, &str, &str); 6] = [
        (tr_later!("Blue"), "#4a86c8", "#e0853a"),
        (tr_later!("Teal"), "#2f9e8f", "#c8649b"),
        (tr_later!("Green"), "#6aa84f", "#9a6fc4"),
        (tr_later!("Purple"), "#8e6fc4", "#d9a02b"),
        (tr_later!("Orange"), "#e0853a", "#4a86c8"),
        (tr_later!("Grey"), "#7d8a99", "#c26a4a"),
    ];

    /// Change its colour, and the negative one with it unless that was chosen apart.
    pub fn set_color(&mut self, color: impl Into<String>) {
        let color = color.into();
        if self.negative == beside(&self.color) {
            self.negative = beside(&color);
        }
        self.color = color;
    }

    /// Three bars like it in another colour, for a picture to choose that by: a long one, a short
    /// one and a negative one.
    #[must_use]
    pub fn sample(&self, color: &str) -> [Drawn; 3] {
        let negative = beside(color).unwrap_or_else(|| color.to_owned());
        let bar = |to: f64, color: &str| Drawn {
            from: 0.3,
            to,
            axis: Some(0.3),
            color: color.to_owned(),
            axis_color: None,
            gradient: self.gradient,
            show_value: false,
        };
        [bar(1.0, color), bar(0.65, color), bar(0.05, &negative)]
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

    fn touches(&self, (from, to): (Pos, Pos)) -> bool {
        self.ranges.iter().any(|(start, end)| {
            start.row <= to.row && from.row <= end.row && start.col <= to.col && from.col <= end.col
        })
    }

    /// Its ranges, colour, and what differs from a new bar: `B2:B9 #3366cc, to 90%, solid`.
    #[must_use]
    pub fn words(&self) -> String {
        let negative = self.negative.as_deref();
        self.said(&self.color, negative, End::words)
    }

    /// [`DataBar::words`] as [`set_bar_line`] reads them back: the colours a window offers by name,
    /// and formulas as a formula bar shows them.
    fn line(&self) -> String {
        let named = |color: &str| {
            let one = (DataBar::COLORS.iter()).find(|(_, one, _)| *one == color);
            one.map_or_else(
                || color.to_owned(),
                |(name, _, _)| said(name).to_lowercase(),
            )
        };
        let negative = (self.negative != beside(&self.color))
            .then(|| (self.negative.as_deref()).map_or_else(|| "same".to_owned(), named));
        self.said(
            &named(&self.color),
            negative.as_deref(),
            |end, which| match end {
                End::Formula(formula) => {
                    display::to_display(formula).unwrap_or_else(|_| end.words(which))
                }
                _ => end.words(which),
            },
        )
    }

    fn said(
        &self,
        color: &str,
        negative: Option<&str>,
        end: impl Fn(&End, Which) -> String,
    ) -> String {
        let ranges: Vec<String> = (self.ranges.iter())
            .map(|(start, end)| crate::rule::range_hint(*start, *end))
            .collect();
        let mut out = format!("{} {color}", ranges.join(" "));
        let mut say = |words: &str| {
            out.push_str(", ");
            out.push_str(words);
        };
        if let Some(negative) = negative {
            say(&format!("negative {negative}"));
        }
        if self.ends.0 != End::Automatic {
            say(&format!("from {}", end(&self.ends.0, Which::Shortest)));
        }
        if self.ends.1 != End::Automatic {
            say(&format!("to {}", end(&self.ends.1, Which::Longest)));
        }
        let lengths = self.lengths != (0.0, 100.0);
        if self.axis != Axis::Automatic || lengths {
            say(&format!("axis {}", self.axis.word()));
        }
        if let Some(color) = &self.axis_color {
            say(&format!("axis colour {color}"));
        }
        if lengths {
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
            if color::parse(color).is_none() {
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

/// What a window says beside the field [`set_bar_line`] reads.
pub const BAR_LINE_HELP: &str = tr_later!(
    "The cells and a colour: blue, teal, green, purple, orange, grey or one like #3366cc. After commas, only what should be different: from 10%, to 500, to =D1, axis middle, axis none, 10 to 90% long, negative orange, solid, no number. Leave it empty for no bars."
);

/// The data bar the selection touches, as [`set_bar_line`] takes it; without one, a new one over the
/// selection.
#[must_use]
pub fn bar_line(app: &crate::App, sheet: usize, selection: Selection) -> String {
    let bars = app.bars(sheet).unwrap_or_default();
    if let Some(at) = touched(&bars, selection) {
        return bars[at].line();
    }
    let (start, end) = selection.rect();
    DataBar::over(start, end, DataBar::COLORS[0].1).line()
}

/// Change the data bar the selection touches, or add one, from one line: cells and a colour, then
/// after commas what a new bar has otherwise. Cells left out are those of [`BarChoice`]. An empty
/// line takes the bars away. What to say about it.
pub fn set_bar_line(
    app: &crate::App,
    sheet: usize,
    selection: Selection,
    line: &str,
) -> Result<&'static str> {
    let choice = BarChoice::at(app, sheet, selection)?;
    if line.trim().is_empty() {
        choice.remove(app)?;
        return Ok(if choice.there {
            tr!("Data bars removed")
        } else {
            tr!("No data bars here")
        });
    }
    let was = app.bars(sheet)?;
    let bar = from_line(app, sheet, line)?;
    if bar.ranges.is_empty() {
        choice.change(app, |one| {
            let ranges = std::mem::take(&mut one.ranges);
            *one = DataBar {
                ranges,
                ..bar.clone()
            };
        })?;
    } else {
        choice.become_one(app, &bar)?;
    }
    Ok(if app.bars(sheet)? == was {
        tr!("The data bars stay as they were")
    } else if choice.there {
        tr!("Data bars changed")
    } else {
        tr!("Data bars added")
    })
}

/// The first bar with a cell in the selection.
fn touched(bars: &[DataBar], selection: Selection) -> Option<usize> {
    (bars.iter()).position(|bar| bar.touches(selection.rect()))
}

/// The cells `text` names, an error where they are on another sheet, `None` where it names none.
fn area_of(app: &crate::App, sheet: usize, text: &str) -> Option<Result<(Pos, Pos)>> {
    let (on, area) = crate::validation::cells_of(app, sheet, text).ok()?;
    Some(if on == sheet {
        Ok(area)
    } else {
        let why = tr!("the ranges of a data bar are on one sheet");
        Err(Error::Formula(why.to_owned()))
    })
}

/// Cells with spaces, commas or semicolons between them.
fn areas(app: &crate::App, sheet: usize, text: &str) -> Result<Vec<(Pos, Pos)>> {
    let words = split(text, |c| c.is_whitespace() || c == ',' || c == ';');
    let area = |word: &str| {
        area_of(app, sheet, word).unwrap_or_else(|| {
            Err(Error::Formula(tr!(
                "\"{text}\" names no cells",
                text = word
            )))
        })
    };
    words.into_iter().map(area).collect()
}

/// The bar a line says, over no cells where it names none.
fn from_line(app: &crate::App, sheet: usize, line: &str) -> Result<DataBar> {
    let pieces = split(line, |c| c == ',');
    let (head, rest) = pieces.split_first().unwrap_or((&"", &[]));
    let mut said = Vec::new();
    let mut color = None;
    for word in split(head, char::is_whitespace) {
        if let Some(named) = colored(word) {
            color = Some(named);
        } else {
            // `red` is a column's letters too, which are only meant as cells in `RED:RED`.
            let area = area_of(app, sheet, word)
                .filter(|_| word.contains(|c: char| c == ':' || c.is_ascii_digit()));
            let area = area.ok_or_else(|| {
                Error::Formula(tr!(
                    "\"{text}\" is neither cells nor a colour: write blue, teal, green, purple, orange, grey or one like #3366cc",
                    text = word
                ))
            })??;
            said.push(area);
        }
    }
    let color = color.unwrap_or_else(|| DataBar::COLORS[0].1.to_owned());
    let mut bar = DataBar::over(Pos::new(0, 0), Pos::new(0, 0), color);
    bar.ranges = said;
    let mut axis = None;
    for piece in rest {
        let lower = piece.to_lowercase();
        let (word, what) = piece.split_once(char::is_whitespace).unwrap_or((piece, ""));
        let what = what.trim();
        match (word.to_lowercase().as_str(), what) {
            _ if lower == "solid" => bar.gradient = false,
            _ if lower == "no number" => bar.show_value = false,
            ("negative", "same") => bar.negative = None,
            ("negative", _) => bar.negative = Some(color_of(what)?),
            ("from", _) => bar.ends.0 = end_of(what, Which::Shortest)?,
            ("to", _) => bar.ends.1 = end_of(what, Which::Longest)?,
            ("axis", _) if let Some(color) = lower.strip_prefix("axis colour") => {
                bar.axis_color = Some(color_of(color.trim())?);
            }
            ("axis", _) if let Some(named) = Axis::named(&what.to_lowercase()) => {
                axis = Some(named);
            }
            _ => bar.lengths = lengths_of(&lower).ok_or_else(|| not_of_a_bar(piece))?,
        }
    }
    // Lengths are for bars without an axis, so naming them alone asks for such bars.
    bar.axis = axis.unwrap_or(match bar.lengths {
        (0.0, 100.0) => Axis::Automatic,
        _ => Axis::None,
    });
    Ok(bar)
}

fn not_of_a_bar(text: &str) -> Error {
    Error::Formula(tr!(
        "\"{text}\" says nothing about a data bar: write to 90%, axis middle, 10 to 90% long, negative orange, solid or no number",
        text = text
    ))
}

/// `10 to 90% long`.
fn lengths_of(text: &str) -> Option<(f64, f64)> {
    let (short, long) = text.strip_suffix("long")?.split_once(" to ")?;
    let percent = |text: &str| text.trim().trim_end_matches('%').trim().parse().ok();
    Some((percent(short)?, percent(long)?))
}

fn end_of(text: &str, which: Which) -> Result<End> {
    if !text.starts_with('=') {
        return End::read(text, which);
    }
    let formula = display::from_display(text).map_err(|why| {
        Error::Formula(tr!(
            "\"{text}\" is not a formula: {why}",
            text = text,
            why = why.message
        ))
    })?;
    End::read(&formula, which)
}

/// One of [`DataBar::COLORS`] by its name, in English or as the window says it, or `#rrggbb`.
fn colored(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let named = (DataBar::COLORS.iter())
        .find(|(name, _, _)| name.to_lowercase() == lower || said(name).to_lowercase() == lower);
    if let Some((_, color, _)) = named {
        return Some((*color).to_owned());
    }
    color::parse(text).map(|_| text.to_owned())
}

fn color_of(text: &str) -> Result<String> {
    colored(text)
        .ok_or_else(|| Error::Formula(tr!("\"{text}\" is not a colour like #3366cc", text = text)))
}

/// The pieces of `text` between separators outside quotes and brackets, without the empty ones.
fn split(text: &str, separates: impl Fn(char) -> bool) -> Vec<&str> {
    let (mut quote, mut depth) = (None, 0_u32);
    let pieces = text.split(|c: char| {
        match (quote, c) {
            (Some(open), _) if open == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') => depth = depth.saturating_sub(1),
            (None, _) => return depth == 0 && separates(c),
        }
        false
    });
    pieces
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
        .collect()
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

/// A bar ready to fill in: rectangles as `[x, y, width, height]` on whole device pixels, and the
/// colours of [`Drawn`] on the ground it has.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    /// The bar with its border, `None` where the number has none.
    pub bar: Option<[f64; 4]>,
    /// The colours of its left and right end, the same in a solid one.
    pub fill: (Rgb, Rgb),
    /// Drawn inside the bar's edges, [`Paint::line`] thick.
    pub border: Rgb,
    pub line: f64,
    /// The line where the bars start, from top to bottom of the cell.
    pub axis: Option<([f64; 4], Rgb)>,
}

impl Paint {
    /// The four rectangles of a bar's border.
    #[must_use]
    pub fn edges(&self) -> Vec<[f64; 4]> {
        let line = self.line;
        let edges = self.bar.map(|[x, y, w, h]| {
            [
                [x, y, w, line],
                [x, y + h - line, w, line],
                [x, y, line, h],
                [x + w - line, y, line, h],
            ]
        });
        edges.into_iter().flatten().collect()
    }

    /// All of it as rectangles of one colour each, in the order they are filled: the gradient as
    /// strips of whole pixels. For a painter without gradients.
    #[must_use]
    pub fn fills(&self, scale: f64) -> Vec<([f64; 4], Rgb)> {
        let mut out = Vec::new();
        if let Some([x, y, w, h]) = self.bar {
            let pixels = (w * scale).round();
            let strips = if self.fill.0 == self.fill.1 {
                1
            } else {
                pixels.clamp(1.0, 64.0) as u32
            };
            let at = |strip: u32| (pixels * f64::from(strip) / f64::from(strips)).round() / scale;
            out.extend((0..strips).map(|strip| {
                let along = (f64::from(strip) + 0.5) / f64::from(strips);
                let color = color::mix(self.fill.0, self.fill.1, along);
                ([x + at(strip), y, at(strip + 1) - at(strip), h], color)
            }));
        }
        out.extend(self.edges().into_iter().map(|edge| (edge, self.border)));
        out.extend(self.axis);
        out
    }
}

/// Between a bar and its cell's edges.
const SPACE: f64 = 2.0;

impl Drawn {
    /// How it is painted in the box `cell`, whose fill is `ground` and whose text `ink`, on a display
    /// with `scale` device pixels to one of the box's.
    #[must_use]
    pub fn paint(&self, cell: [f64; 4], ground: Rgb, ink: Rgb, scale: f64) -> Paint {
        let [x, y, w, h] = cell;
        let snap = |at: f64| (at * scale).round() / scale;
        let line = scale.round().max(1.0) / scale;
        let (left, right) = (snap(x + SPACE), snap(x + w - SPACE).max(snap(x + SPACE)));
        let across = |at: f64| snap(left + (right - left) * at.clamp(0.0, 1.0));
        let (top, bottom) = (snap(y + SPACE), snap(y + h - SPACE));
        let (from, to) = (across(self.from), across(self.to));
        // Two lines wide at least, or a small number looks like none.
        let bar = (self.from != self.to && bottom > top).then(|| {
            let width = (to - from).abs().max(2.0 * line);
            let start = if self.to < self.from {
                from - width
            } else {
                from
            };
            [start, top, width, bottom - top]
        });
        let color = color::parse(&self.color).unwrap_or(ink);
        // As much of the ground in it as the number needs to be read.
        let tint = |least: u32| {
            let mut tints = (least..=100)
                .step_by(2)
                .map(|t| color::mix(color, ground, f64::from(t) / 100.0));
            let reads = |tint: &Rgb| !self.show_value || color::contrast(ink, *tint) >= color::TEXT;
            tints.find(reads).unwrap_or(ground)
        };
        let fill = if self.gradient {
            let (strong, light) = (tint(20), tint(76));
            if self.to < self.from {
                (light, strong)
            } else {
                (strong, light)
            }
        } else {
            (tint(0), tint(0))
        };
        let axis_ink = self.axis_color.as_deref().and_then(color::parse);
        let axis_ink = axis_ink.map_or_else(
            || color::mix(ink, ground, 0.35),
            |own| color::legible(own, ground, color::VISIBLE),
        );
        Paint {
            bar,
            fill,
            border: color::legible(color, ground, color::VISIBLE),
            line,
            axis: self.axis.map(|at| ([across(at), y, line, h], axis_ink)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEMES: [(Rgb, Rgb); 3] = [
        ((255, 255, 255), (0, 0, 0)),
        ((250, 250, 250), (46, 52, 54)),
        ((30, 30, 30), (238, 238, 236)),
    ];

    fn drawn(from: f64, to: f64, color: &str, gradient: bool) -> Drawn {
        Drawn {
            from,
            to,
            axis: Some(from),
            color: color.into(),
            axis_color: None,
            gradient,
            show_value: true,
        }
    }

    #[test]
    fn a_number_reads_on_every_bar_and_the_bars_end_is_seen() {
        let set = DataBar::COLORS
            .iter()
            .flat_map(|(_, one, other)| [*one, *other]);
        for color in set.chain(["#000000", "#ffffff", "#ff0000", "#638ec6"]) {
            for (ground, ink) in THEMES {
                for gradient in [true, false] {
                    let paint = drawn(0.0, 0.7, color, gradient).paint(
                        [0.0, 0.0, 80.0, 20.0],
                        ground,
                        ink,
                        1.0,
                    );
                    let at = format!("{color} on {ground:?}, {paint:?}");
                    assert!(color::contrast(ink, paint.fill.0) >= color::TEXT, "{at}");
                    assert!(color::contrast(ink, paint.fill.1) >= color::TEXT, "{at}");
                    assert!(
                        color::contrast(paint.border, ground) >= color::VISIBLE,
                        "{at}"
                    );
                    let seen = gradient && color != "#ffffff";
                    assert!(paint.fill.0 != paint.fill.1 || !seen, "{at}");
                    assert!(paint.fill.0 == paint.fill.1 || gradient, "{at}");
                }
            }
        }
    }

    #[test]
    fn a_bar_is_on_whole_pixels_with_the_same_space_on_every_side() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for (x, w) in [(10.0, 64.0), (33.4, 71.3), (0.0, 9.0)] {
                let cell = [x, 7.2, w, 17.0];
                let paint =
                    drawn(0.0, 1.0, "#4a86c8", true).paint(cell, (255, 255, 255), (0, 0, 0), scale);
                let [bx, by, bw, bh] = paint.bar.unwrap();
                for edge in [bx, by, bx + bw, by + bh, paint.line] {
                    let pixels = edge * scale;
                    assert!(
                        (pixels - pixels.round()).abs() < 1e-6,
                        "{scale} {cell:?}: {paint:?}"
                    );
                }
                let gaps = [bx - x, by - 7.2, x + w - bx - bw, 7.2 + 17.0 - by - bh];
                for gap in gaps {
                    assert!((0.5..=3.0).contains(&gap), "{scale} {cell:?}: {gaps:?}");
                }
            }
        }
    }

    #[test]
    fn a_bars_strips_cover_it_without_a_seam() {
        let paint = drawn(0.0, 1.0, "#4a86c8", true);
        let paint = paint.paint([3.0, 0.0, 200.0, 20.0], (255, 255, 255), (0, 0, 0), 1.5);
        let [x, y, w, h] = paint.bar.unwrap();
        let fills = paint.fills(1.5);
        let (strips, rest) = fills.split_at(fills.len() - 5);
        assert!(strips.len() > 20);
        let mut at = x;
        for ([sx, sy, sw, sh], _) in strips {
            assert!((sx - at).abs() < 1e-9 && *sw > 0.0 && (*sy, *sh) == (y, h));
            assert!((sx * 1.5 - (sx * 1.5).round()).abs() < 1e-6);
            at = sx + sw;
        }
        assert!((at - x - w).abs() < 1e-9);
        assert!(color::luminance(strips[0].1) < color::luminance(strips[strips.len() - 1].1));
        assert!(rest[..4].iter().all(|(_, color)| *color == paint.border));
        let solid = drawn(0.0, 1.0, "#4a86c8", false);
        let solid = solid.paint([0.0, 0.0, 200.0, 20.0], (255, 255, 255), (0, 0, 0), 1.0);
        assert_eq!(solid.fills(1.0).len(), 6);
    }

    #[test]
    fn a_negative_bar_is_strongest_at_the_axis_and_a_small_one_is_seen() {
        let page = ((255, 255, 255), (0, 0, 0));
        let paint = |bar: Drawn| bar.paint([0.0, 0.0, 104.0, 20.0], page.0, page.1, 1.0);
        let left = paint(drawn(0.5, 0.1, "#4a86c8", true));
        assert!(color::luminance(left.fill.1) < color::luminance(left.fill.0));
        assert_eq!(left.bar, Some([12.0, 2.0, 40.0, 16.0]));
        let (axis, _) = left.axis.unwrap();
        assert_eq!(axis, [52.0, 0.0, 1.0, 20.0]);
        assert_eq!(paint(drawn(0.5, 0.5, "#4a86c8", true)).bar, None);
        let [_, _, sliver, _] = paint(drawn(0.5, 0.5001, "#4a86c8", true)).bar.unwrap();
        assert_eq!(sliver, 2.0);
    }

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
