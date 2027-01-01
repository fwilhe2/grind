// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a cell accepts (`doc/ods-format.md` §3.11): a [`Validation`] is a condition on what is
//! typed into the cells of its ranges, and what to say to whoever types something else. No cell has
//! two. [`crate::App::enter`] asks it; nothing already in a cell is changed or hidden.

use grind_core::{tr, tr_later};
use std::collections::HashMap;
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::formula::eval::{Address, Engine, from_cell, order};
use crate::formula::parse::{Expr, parse};
use crate::formula::shift::shift;
use crate::formula::value::{Value, nearly};
use crate::locale::Locale;
use crate::model::{CellValue, Document, NumberKind, Pos};
use crate::rule::{call, split_pair};

/// A rectangle, by its first and last cell.
type Area = (Pos, Pos);

/// What the cells of some ranges accept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Validation {
    pub ranges: Vec<Area>,
    /// The cell the relative references in `accepts` are written from.
    pub base: Pos,
    pub accepts: Accepts,
    /// Whether a cell may be left empty. Taking out what a cell holds is never refused.
    pub allow_empty: bool,
    pub listing: Listing,
    /// What to say while the cell is selected.
    pub help: Option<Message>,
    /// What to say to an entry it does not accept. Without one that is shown, every entry goes in.
    pub error: Option<Message>,
    pub severity: Severity,
}

/// How the values of a list are offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Listing {
    #[default]
    Unsorted,
    Sorted,
    /// Not at all: the list only says what may be typed.
    Hidden,
}

/// What happens to an entry that is not accepted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    /// It is refused.
    #[default]
    Stop,
    Warning,
    Information,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub title: String,
    pub text: String,
    pub shown: bool,
}

/// The condition. Every formula is ODF syntax without an intro, written from [`Validation::base`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Accepts {
    Anything,
    /// A number, a date, a time or a length of text that passes a test.
    Measured(Measure, Test),
    /// One of these, each as somebody would type it.
    OneOf(Vec<String>),
    /// One of the values this formula has: a range, a named one, an array.
    From(String),
    /// Anything while this formula is true.
    While(String),
    /// A condition of the file's that is not understood, kept as it is. It accepts everything.
    Unread(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Measure {
    Whole,
    Decimal,
    Date,
    Time,
    Length,
}

/// A comparison with one formula or two.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Test {
    pub is: Is,
    pub bound: String,
    /// The other bound, for [`Is::Between`] and [`Is::NotBetween`].
    pub to: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Is {
    Equal,
    NotEqual,
    Less,
    AtMost,
    Greater,
    AtLeast,
    Between,
    NotBetween,
}

impl Is {
    /// The comparisons with one bound and their signs, `<=` ahead of `<`.
    const SIGNS: [(&'static str, Is); 6] = [
        ("<=", Is::AtMost),
        (">=", Is::AtLeast),
        ("!=", Is::NotEqual),
        ("<", Is::Less),
        (">", Is::Greater),
        ("=", Is::Equal),
    ];
}

const TYPES: [(&str, Measure); 4] = [
    ("cell-content-is-whole-number()", Measure::Whole),
    ("cell-content-is-decimal-number()", Measure::Decimal),
    ("cell-content-is-date()", Measure::Date),
    ("cell-content-is-time()", Measure::Time),
];

impl Test {
    /// A test as somebody types one: `1..5`, `not 1..5`, `>=18`, `!=0`, and `7` for `=7`. A bound
    /// is a date or a time as a cell reads one, or a formula, which `formula` reads into ODF syntax.
    /// The `Err` is a sentence.
    pub fn typed(
        text: &str,
        null_date: i64,
        locale: Option<&Locale>,
        formula: impl Fn(&str) -> Result<String, String>,
    ) -> Result<Test, String> {
        let bound = |text: &str| -> Result<String, String> {
            let text = text.trim();
            if text.is_empty() {
                return Err(tr!("a test needs a value: 1..5, >=18, !=0").to_owned());
            }
            match crate::date_typed(text, locale, null_date) {
                Some(serial) => Ok(Expr::Number(serial).to_string()),
                None => formula(text),
            }
        };
        let text = text.trim();
        let (is, range) = match text.strip_prefix("not ") {
            Some(range) => (Is::NotBetween, range),
            None => (Is::Between, text),
        };
        if let Some((low, high)) = range.split_once("..") {
            let to = Some(bound(high)?);
            let bound = bound(low)?;
            return Ok(Test { is, bound, to });
        }
        if is == Is::NotBetween {
            return Err(tr!("`not` takes two values: not 1..5").to_owned());
        }
        let signs = Is::SIGNS.iter().chain(&[("<>", Is::NotEqual)]);
        let (is, rest) = signs
            .filter_map(|(sign, is)| Some((*is, text.strip_prefix(sign)?, sign.len())))
            .max_by_key(|(_, _, len)| *len)
            .map_or((Is::Equal, text), |(is, rest, _)| (is, rest));
        Ok(Test {
            is,
            bound: bound(rest)?,
            to: None,
        })
    }

    /// `content` followed by a comparison: `()>5`, `-is-between(1,5)`.
    fn from_odf(text: &str, content: &str) -> Option<Test> {
        let rest = text.trim().strip_prefix(content)?;
        for (name, is) in [
            ("-is-between", Is::Between),
            ("-is-not-between", Is::NotBetween),
        ] {
            if let Some(bounds) = call(rest, name) {
                let (low, high) = split_pair(bounds)?;
                parse(low).ok()?;
                parse(high).ok()?;
                return Some(Test {
                    is,
                    bound: low.to_owned(),
                    to: Some(high.to_owned()),
                });
            }
        }
        Test::compared(rest.strip_prefix("()")?)
    }

    /// `>5`.
    fn compared(text: &str) -> Option<Test> {
        let text = text.trim();
        let (bound, is) = (Is::SIGNS.iter())
            .find_map(|(sign, is)| Some((text.strip_prefix(sign)?.trim(), *is)))?;
        parse(bound).ok()?;
        Some(Test {
            is,
            bound: bound.to_owned(),
            to: None,
        })
    }

    fn to_odf(&self, content: &str) -> String {
        let to = self.to.as_deref().unwrap_or(&self.bound);
        match self.is {
            Is::Between => format!("{content}-is-between({},{to})", self.bound),
            Is::NotBetween => format!("{content}-is-not-between({},{to})", self.bound),
            is => {
                let sign = Is::SIGNS.iter().find(|(_, sign)| *sign == is);
                let sign = sign.map_or("=", |(sign, _)| *sign);
                format!("{content}(){sign}{}", self.bound)
            }
        }
    }

    /// Whether `n` passes. A bound that is an error counts as 0 and one that is text lets nothing
    /// through, as in LibreOffice, which also takes two bounds in either order.
    fn passes(&self, n: f64, mut value: impl FnMut(&str) -> Value) -> bool {
        let mut bound = |formula: &str| match value(formula) {
            Value::Number(n) => Some(n),
            Value::Bool(b) => Some(f64::from(u8::from(b))),
            Value::Text(_) => None,
            Value::Empty | Value::Error(_) => Some(0.0),
        };
        let Some(a) = bound(&self.bound) else {
            return false;
        };
        let b = match &self.to {
            Some(to) => bound(to),
            None => Some(a),
        };
        let Some(b) = b else { return false };
        let within = || {
            let (low, high) = (a.min(b), a.max(b));
            (n > low || nearly(n, low)) && (n < high || nearly(n, high))
        };
        match self.is {
            Is::Equal => nearly(n, a),
            Is::NotEqual => !nearly(n, a),
            Is::Less => n < a && !nearly(n, a),
            Is::AtMost => n < a || nearly(n, a),
            Is::Greater => n > a && !nearly(n, a),
            Is::AtLeast => n > a || nearly(n, a),
            Is::Between => within(),
            Is::NotBetween => !within(),
        }
    }

    /// `from 1 to 5`, `at least 5`; of dates and times, `no earlier than 2026-01-01`.
    fn words(&self, measure: Measure, null_date: i64) -> String {
        let kind = match measure {
            Measure::Date => Some(NumberKind::Date),
            Measure::Time => Some(NumberKind::Time),
            _ => None,
        };
        let shown = |formula: &str| match parse(formula) {
            Ok(Expr::Number(n)) => crate::numfmt::general(&CellValue::Number(n), kind, null_date),
            _ => displayed(formula),
        };
        match (self.is, kind.is_some()) {
            (Is::Between | Is::NotBetween, _) => {
                let min = shown(&self.bound);
                let max = shown(self.to.as_deref().unwrap_or(&self.bound));
                if self.is == Is::Between {
                    tr!("from {min} to {max}", min = min, max = max)
                } else {
                    tr!("not from {min} to {max}", min = min, max = max)
                }
            }
            (Is::Equal, true) => tr!("on {value}", value = shown(&self.bound)),
            (Is::Equal, false) => tr!("equal to {value}", value = shown(&self.bound)),
            (Is::NotEqual, _) => tr!("other than {value}", value = shown(&self.bound)),
            (Is::Less, true) => tr!("before {value}", value = shown(&self.bound)),
            (Is::Less, false) => tr!("less than {value}", value = shown(&self.bound)),
            (Is::AtMost, true) => tr!("no later than {value}", value = shown(&self.bound)),
            (Is::AtMost, false) => tr!("at most {value}", value = shown(&self.bound)),
            (Is::Greater, true) => tr!("after {value}", value = shown(&self.bound)),
            (Is::Greater, false) => tr!("greater than {value}", value = shown(&self.bound)),
            (Is::AtLeast, true) => tr!("no earlier than {value}", value = shown(&self.bound)),
            (Is::AtLeast, false) => tr!("at least {value}", value = shown(&self.bound)),
        }
    }
}

/// A formula as a person reads one, `B1>C1`.
fn displayed(formula: &str) -> String {
    crate::formula::display::to_display(formula).map_or_else(
        |_| formula.to_owned(),
        |shown| shown.trim_prefix('=').to_owned(),
    )
}

impl Accepts {
    /// A `table:condition`.
    #[must_use]
    pub fn from_odf(condition: &str) -> Accepts {
        let text = condition.trim();
        let text = text.trim_prefix("of:").trim_prefix("oooc:").trim();
        if text.is_empty() {
            return Accepts::Anything;
        }
        Accepts::read(text).unwrap_or_else(|| Accepts::Unread(text.to_owned()))
    }

    fn read(text: &str) -> Option<Accepts> {
        if let Some(formula) = call(text, "is-true-formula") {
            let formula = formula.trim().trim_prefix('=');
            parse(formula).ok()?;
            return Some(Accepts::While(formula.to_owned()));
        }
        if let Some(list) = call(text, "cell-content-is-in-list") {
            let list = list.trim();
            return match quoted(list) {
                Some(entries) => Some(Accepts::OneOf(entries)),
                None => (parse(list).ok()).map(|_| Accepts::From(list.to_owned())),
            };
        }
        if let Some(test) = Test::from_odf(text, "cell-content-text-length") {
            return Some(Accepts::Measured(Measure::Length, test));
        }
        TYPES.iter().find_map(|(name, measure)| {
            let test = text.strip_prefix(name)?.trim_start().strip_prefix("and")?;
            let test = Test::from_odf(test, "cell-content")?;
            Some(Accepts::Measured(*measure, test))
        })
    }

    /// Its `table:condition`, without a prefix; empty for [`Accepts::Anything`].
    #[must_use]
    pub fn to_odf(&self) -> String {
        match self {
            Accepts::Anything => String::new(),
            Accepts::Measured(Measure::Length, test) => test.to_odf("cell-content-text-length"),
            Accepts::Measured(measure, test) => {
                let name = TYPES.iter().find(|(_, of)| of == measure);
                let name = name.map_or_default(|(name, _)| *name);
                format!("{name} and {}", test.to_odf("cell-content"))
            }
            Accepts::OneOf(entries) => {
                let quoted = entries.iter().map(|e| Expr::Text(e.clone()).to_string());
                let quoted: Vec<_> = quoted.collect();
                format!("cell-content-is-in-list({})", quoted.join(";"))
            }
            Accepts::From(formula) => format!("cell-content-is-in-list({formula})"),
            Accepts::While(formula) => format!("is-true-formula({formula})"),
            Accepts::Unread(text) => text.clone(),
        }
    }

    /// What it accepts, to go after "accepts": `a whole number from 1 to 5`.
    #[must_use]
    pub fn words(&self, null_date: i64) -> String {
        match self {
            Accepts::Anything => tr!("anything").to_owned(),
            Accepts::Measured(measure, test) => {
                let what = match measure {
                    Measure::Whole => tr!("a whole number"),
                    Measure::Decimal => tr!("a number"),
                    Measure::Date => tr!("a date"),
                    Measure::Time => tr!("a time"),
                    Measure::Length => tr!("text whose length is"),
                };
                format!("{what} {}", test.words(*measure, null_date))
            }
            Accepts::OneOf(entries) => {
                const SHOWN: usize = 8;
                let more = match entries.len() {
                    0..=SHOWN => String::new(),
                    n => tr!(" or {count} more", count = n - SHOWN),
                };
                let first = &entries[..entries.len().min(SHOWN)];
                tr!(
                    "one of {entries}{more}",
                    entries = first.join(", "),
                    more = more
                )
            }
            Accepts::From(formula) => {
                // Cells are the same ones everywhere, which `$` says to a formula alone.
                let cells = match parse(formula) {
                    Ok(Expr::Ref(mut cells)) => {
                        for cell in std::iter::once(&mut cells.start).chain(&mut cells.end) {
                            cell.sheet_absolute = false;
                            for axis in cell.row.iter_mut().chain(&mut cell.col) {
                                axis.absolute = false;
                            }
                        }
                        displayed(&Expr::Ref(cells).to_string())
                    }
                    _ => displayed(formula),
                };
                tr!("one of the values of {cells}", cells = cells)
            }
            Accepts::While(formula) => {
                tr!(
                    "anything for which {formula} is true",
                    formula = displayed(formula)
                )
            }
            Accepts::Unread(_) => tr!("anything (its condition is not understood)").to_owned(),
        }
    }

    /// The formulas in it.
    pub fn formulas(&self) -> impl Iterator<Item = &str> {
        let (one, two) = match self {
            Accepts::Measured(_, test) => (Some(&test.bound), test.to.as_ref()),
            Accepts::From(formula) | Accepts::While(formula) => (Some(formula), None),
            Accepts::Anything | Accepts::OneOf(_) | Accepts::Unread(_) => (None, None),
        };
        one.into_iter().chain(two).map(String::as_str)
    }

    /// It with every formula `rewrite` changes changed, or `None` when it changes none.
    pub(crate) fn rewritten(&self, rewrite: impl Fn(&str) -> Option<String>) -> Option<Accepts> {
        let mut out = self.clone();
        let mut changed = false;
        let mut each = |formula: &mut String| {
            if let Some(new) = rewrite(formula) {
                *formula = new;
                changed = true;
            }
        };
        match &mut out {
            Accepts::Measured(_, test) => {
                each(&mut test.bound);
                test.to.iter_mut().for_each(each);
            }
            Accepts::From(formula) | Accepts::While(formula) => each(formula),
            Accepts::Anything | Accepts::OneOf(_) | Accepts::Unread(_) => {}
        }
        changed.then_some(out)
    }
}

/// `"red";"a;b"` as its entries, when every one is in quotes.
fn quoted(list: &str) -> Option<Vec<String>> {
    let mut entries = Vec::new();
    let mut rest = list;
    loop {
        let mut entry = String::new();
        rest = rest.trim_start().strip_prefix('"')?;
        loop {
            let (text, after) = rest.split_once('"')?;
            entry.push_str(text);
            rest = after;
            match rest.strip_prefix('"') {
                Some(after) => {
                    entry.push('"');
                    rest = after;
                }
                None => break,
            }
        }
        entries.push(entry);
        rest = rest.trim_start();
        if rest.is_empty() {
            return Some(entries);
        }
        rest = rest.strip_prefix(';')?;
    }
}

/// A rule as a person reads it: the cells, what they accept, what happens to anything else.
#[must_use]
pub fn summary(rule: &Validation, null_date: i64) -> String {
    let ranges = rule.ranges.iter();
    let ranges: Vec<_> = ranges
        .map(|(a, b)| crate::rule::range_hint(*a, *b))
        .collect();
    let shown = rule.error.as_ref().filter(|error| error.shown);
    let said = shown.map_or_default(|error| {
        let said = [error.title.trim(), error.text.trim()];
        said.into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(": ")
    });
    let otherwise = match (shown, rule.severity) {
        (None, _) => tr!("nothing is refused"),
        (_, Severity::Stop) => tr!("refused"),
        (_, Severity::Warning) => tr!("warned about"),
        (_, Severity::Information) => tr!("remarked on"),
    };
    let accepts = rule.accepts.words(null_date);
    let mut out = format!("{}\t{accepts}\t{otherwise}", ranges.join(" "));
    if !said.is_empty() {
        out.push('\t');
        out.push_str(&said);
    }
    out
}

impl Validation {
    /// One over a single range, written from its top-left cell, that refuses what `accepts` does
    /// not.
    #[must_use]
    pub fn over(start: Pos, end: Pos, accepts: Accepts) -> Self {
        Validation {
            ranges: vec![(start, end)],
            base: start,
            accepts,
            allow_empty: true,
            listing: Listing::default(),
            help: None,
            error: Some(Message {
                shown: true,
                ..Message::default()
            }),
            severity: Severity::default(),
        }
    }

    #[must_use]
    pub fn covers(&self, pos: Pos) -> bool {
        self.touches((pos, pos))
    }

    /// Whether any cell of `area` is one of its.
    #[must_use]
    pub fn touches(&self, area: Area) -> bool {
        self.ranges.iter().any(|own| overlap(*own, area).is_some())
    }

    /// What it accepts at `pos`: its relative references moved there.
    fn at(&self, pos: Pos) -> Accepts {
        let rows = i64::from(pos.row) - i64::from(self.base.row);
        let cols = i64::from(pos.col) - i64::from(self.base.col);
        let moved =
            (self.accepts).rewritten(|f| Some(shift(&parse(f).ok()?, rows, cols).to_string()));
        moved.unwrap_or_else(|| self.accepts.clone())
    }

    /// Whether the cell at `pos` has the same rule from `other`, wherever each is written from.
    pub(crate) fn agrees(&self, other: &Validation, pos: Pos) -> bool {
        let rest = |v: &Validation| Validation {
            ranges: Vec::new(),
            base: pos,
            accepts: v.at(pos),
            ..v.clone()
        };
        rest(self) == rest(other)
    }

    /// The one way to say it: a message that says nothing and is not shown is none.
    pub(crate) fn settled(mut self) -> Validation {
        self.help.take_if(|m| *m == Message::default());
        self.error.take_if(|m| *m == Message::default());
        if self.error.is_none() {
            self.severity = Severity::default();
        }
        self
    }
}

/// The cells a rule is asked to cover: `B2:B9`, and all of a column or a row (`B:B`), the part with
/// nothing in it yet included.
pub fn cells_of(app: &crate::App, sheet: usize, text: &str) -> crate::Result<(usize, Area)> {
    let reference = crate::a1::parse(text)?;
    let (sheet, mut start, mut end) = crate::a1::resolve_in(app, sheet, &reference)?;
    if reference.start.row.is_none() {
        (start.row, end.row) = (0, crate::MAX_ROWS - 1);
    }
    if reference.start.col.is_none() {
        (start.col, end.col) = (0, crate::MAX_COLS - 1);
    }
    Ok((sheet, (start, end)))
}

/// A list taken from cells (`D1:D9`, `Data.A1:A20`), the same ones wherever it is offered, or from
/// one of the document's names.
pub fn list_from(app: &crate::App, text: &str) -> crate::Result<Accepts> {
    let text = text.trim();
    if app
        .names()
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case(text))
    {
        return Ok(Accepts::From(text.to_owned()));
    }
    let mut reference = crate::a1::parse(text)?;
    for cell in std::iter::once(&mut reference.start).chain(&mut reference.end) {
        cell.sheet_absolute = cell.sheet.is_some();
        for axis in cell.row.iter_mut().chain(&mut cell.col) {
            axis.absolute = true;
        }
    }
    Ok(Accepts::From(Expr::Ref(reference).to_string()))
}

/// What two rectangles share.
pub(crate) fn overlap(a: Area, b: Area) -> Option<Area> {
    let start = Pos::new(a.0.row.max(b.0.row), a.0.col.max(b.0.col));
    let end = Pos::new(a.1.row.min(b.1.row), a.1.col.min(b.1.col));
    (start.row <= end.row && start.col <= end.col).then_some((start, end))
}

/// `area` without what it shares with `hole`: the rows above and below, and what is beside it.
fn without(area: Area, hole: Area) -> Vec<Area> {
    let Some((from, to)) = overlap(area, hole) else {
        return vec![area];
    };
    let (start, end) = area;
    let mut out = Vec::new();
    if start.row < from.row {
        out.push((start, Pos::new(from.row - 1, end.col)));
    }
    if start.col < from.col {
        out.push((
            Pos::new(from.row, start.col),
            Pos::new(to.row, from.col - 1),
        ));
    }
    if to.col < end.col {
        out.push((Pos::new(from.row, to.col + 1), Pos::new(to.row, end.col)));
    }
    if to.row < end.row {
        out.push((Pos::new(to.row + 1, start.col), end));
    }
    out
}

/// `held` with the cells of `area` having no rule any more.
#[must_use]
pub(crate) fn cleared(held: &[Validation], area: Area) -> Vec<Validation> {
    let left = held.iter().map(|v| Validation {
        ranges: (v.ranges.iter())
            .flat_map(|range| without(*range, area))
            .collect(),
        ..v.clone()
    });
    left.filter(|v| !v.ranges.is_empty()).collect()
}

/// `held` with `new` as the rule of its cells, in place of what they had.
#[must_use]
pub fn placed(held: &[Validation], new: Validation) -> Vec<Validation> {
    let mut out = held.to_vec();
    for area in &new.ranges {
        out = cleared(&out, *area);
    }
    out.push(new.settled());
    out
}

/// Whether every cell has the same rule in both, however each cuts its ranges.
#[must_use]
pub fn same(a: &[Validation], b: &[Validation]) -> bool {
    if a == b {
        return true;
    }
    let size = |(start, end): Area| {
        u64::from(end.row - start.row + 1) * u64::from(end.col - start.col + 1)
    };
    let cells = |all: &[Validation]| -> u64 {
        let ranges = all.iter().flat_map(|v| &v.ranges);
        ranges.map(|range| size(*range)).sum()
    };
    // No cell has two rules in either, so the parts they share add up to all of both.
    let mut shared = 0;
    for v in a {
        for w in b {
            let both = (v.ranges.iter())
                .flat_map(|x| w.ranges.iter().filter_map(|y| overlap(*x, *y)))
                .collect::<Vec<_>>();
            if both.first().is_some_and(|(at, _)| !v.agrees(w, *at)) {
                return false;
            }
            shared += both.into_iter().map(size).sum::<u64>();
        }
    }
    shared == cells(a) && shared == cells(b)
}

/// Rectangles in a file's order, row by row, joined where one goes on from another.
pub(crate) fn joined(rects: impl IntoIterator<Item = Area>) -> Vec<Area> {
    let mut beside: Vec<Area> = Vec::new();
    for (start, end) in rects {
        match beside.last_mut() {
            Some((a, b)) if a.row == start.row && b.row == end.row && b.col + 1 == start.col => {
                b.col = end.col;
            }
            _ => beside.push((start, end)),
        }
    }
    let mut out: Vec<Area> = Vec::new();
    let mut open: HashMap<(u32, u32), usize> = HashMap::new();
    for (start, end) in beside {
        let cols = (start.col, end.col);
        let above = (open.get(&cols)).filter(|at| out[**at].1.row + 1 == start.row);
        if let Some(at) = above {
            out[*at].1.row = end.row;
        } else {
            open.insert(cols, out.len());
            out.push((start, end));
        }
    }
    out
}

/// What the rule of the cell at `pos` has against `value` typed there, and how strongly: `None` for
/// a cell with no rule, an accepted value, the value it already holds, and a rule that says nothing.
/// `kind` is how the cell
/// shows the value.
pub(crate) fn objection(
    doc: &Document,
    sheet: usize,
    pos: Pos,
    value: &CellValue,
    kind: Option<NumberKind>,
) -> Option<(Severity, String)> {
    let cells = doc.sheet(sheet)?;
    let rule = cells.validation_at(pos)?;
    if !value.is_empty() && cells.get(pos) == *value {
        return None;
    }
    let error = rule.error.as_ref().filter(|error| error.shown)?;
    if accepted(doc, rule, sheet, pos, value, kind) {
        return None;
    }
    let text = if error.text.trim().is_empty() {
        let at = crate::a1::format(None, pos);
        tr!(
            "{cell} accepts {what}",
            cell = at,
            what = rule.accepts.words(doc.null_date)
        )
    } else {
        error.text.clone()
    };
    Some(match error.title.trim() {
        "" => (rule.severity, text),
        title => (rule.severity, format!("{title}: {text}")),
    })
}

fn accepted(
    doc: &Document,
    rule: &Validation,
    sheet: usize,
    pos: Pos,
    value: &CellValue,
    kind: Option<NumberKind>,
) -> bool {
    if value.is_empty() {
        return rule.allow_empty;
    }
    let at = Address::new(sheet, pos);
    // The formulas read the cell as it would be.
    let overlay = HashMap::from([(at, from_cell(value.clone()))]);
    let mut engine = Engine::with_overlay(doc, &overlay);
    let number = match value {
        CellValue::Number(n) => Some(*n),
        CellValue::Bool(b) => Some(f64::from(u8::from(*b))),
        CellValue::Empty | CellValue::Text(_) => None,
    };
    match rule.at(pos) {
        Accepts::Anything | Accepts::Unread(_) => true,
        Accepts::Measured(measure, test) => {
            let n = match measure {
                Measure::Length => {
                    let typed =
                        crate::numfmt::general_in(value, kind, doc.null_date, doc.locale.as_ref());
                    Some(typed.encode_utf16().count() as f64)
                }
                Measure::Whole => number.filter(|n| nearly(*n, n.round())),
                Measure::Decimal | Measure::Date | Measure::Time => number,
            };
            n.is_some_and(|n| test.passes(n, |formula| engine.eval(formula, at)))
        }
        Accepts::OneOf(entries) => entries.iter().any(|entry| {
            let entry = crate::typed_value(doc, sheet, pos, entry);
            !entry.is_empty() && alike(&from_cell(entry), &from_cell(value.clone()))
        }),
        Accepts::From(formula) => parse(&formula).is_ok_and(|expr| {
            let offered = engine.matrix(&expr, at);
            let value = from_cell(value.clone());
            offered.values().iter().any(|one| alike(one, &value))
        }),
        Accepts::While(formula) => match engine.eval(&formula, at) {
            Value::Bool(holds) => holds,
            Value::Number(n) => n != 0.0,
            Value::Text(_) | Value::Empty | Value::Error(_) => false,
        },
    }
}

/// Whether a value of a list is the one typed: text without regard to case, a number and a text
/// that reads like it never.
fn alike(offered: &Value, typed: &Value) -> bool {
    match (offered, typed) {
        (Value::Number(a), Value::Number(b)) => nearly(*a, *b),
        (Value::Error(_), _) => false,
        _ => order(offered, typed) == Some(std::cmp::Ordering::Equal),
    }
}

/// An entry a cell's list offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// As a list shows it.
    pub shown: String,
    /// What typing it takes: a text that reads like a number has a `'` in front.
    pub input: String,
}

/// The cell a list is offered for: a lone selected one whose rule has a list that is not hidden.
#[must_use]
pub fn offered_at(app: &crate::App, sheet: usize, selection: crate::nav::Selection) -> Option<Pos> {
    let at = selection.rect().0;
    let rule = selection.is_single().then(|| app.validation_at(sheet, at));
    let rule = rule?.ok()??;
    let list = matches!(rule.accepts, Accepts::OneOf(_) | Accepts::From(_));
    (list && rule.listing != Listing::Hidden).then_some(at)
}

/// The values of a list for the cell at `pos`, in the list's order; `None` for what is no list.
fn values_of(doc: &Document, sheet: usize, pos: Pos, accepts: &Accepts) -> Option<Vec<Value>> {
    match accepts {
        Accepts::OneOf(entries) => Some(
            (entries.iter())
                .map(|entry| from_cell(crate::typed_value(doc, sheet, pos, entry)))
                .collect(),
        ),
        Accepts::From(formula) => {
            let expr = parse(formula).ok()?;
            let found = Engine::new(doc).matrix(&expr, Address::new(sheet, pos));
            Some(found.values().to_vec())
        }
        _ => None,
    }
}

/// The values of the one list that all of these rows of a column take theirs from, in its order;
/// `None` without one, and for a list offered A to Z.
pub(crate) fn order_of(
    doc: &Document,
    sheet: usize,
    col: u32,
    mut rows: RangeInclusive<u32>,
) -> Option<Vec<Value>> {
    let (first, last) = (Pos::new(*rows.start(), col), Pos::new(*rows.end(), col));
    let rule = doc.sheet(sheet)?.validation_at(first)?;
    let accepts = rule.at(first);
    let one = rule.listing != Listing::Sorted
        && rows.all(|row| rule.covers(Pos::new(row, col)))
        && accepts == rule.at(last);
    values_of(doc, sheet, first, &accepts).filter(|_| one)
}

/// What the list of the cell at `pos` offers, each entry once; nothing without a list.
#[must_use]
pub fn choices(app: &crate::App, sheet: usize, pos: Pos) -> Vec<Choice> {
    let Some(rule) = app.validation_at(sheet, pos).ok().flatten() else {
        return Vec::new();
    };
    let accepts = rule.at(pos);
    let kind = match &accepts {
        Accepts::From(formula) => source_kind(app, sheet, formula),
        _ => None,
    };
    let state = app.state.read().unwrap();
    let doc = &state.doc;
    let Some(listed) = values_of(doc, sheet, pos, &accepts) else {
        return Vec::new();
    };
    let mut values: Vec<(Value, String)> = if let Accepts::OneOf(entries) = &accepts {
        listed.into_iter().zip(entries.iter().cloned()).collect()
    } else {
        let spelled = |value: &Value| {
            let cell = match value {
                Value::Number(n) => CellValue::Number(*n),
                Value::Bool(b) => CellValue::Bool(*b),
                Value::Text(text) => CellValue::Text(text.clone()),
                Value::Empty | Value::Error(_) => return String::new(),
            };
            crate::numfmt::general_in(&cell, kind, doc.null_date, doc.locale.as_ref())
        };
        (listed.into_iter())
            .map(|value| {
                let shown = spelled(&value);
                (value, shown)
            })
            .collect()
    };
    values.retain(|(_, shown)| !shown.is_empty());
    if rule.listing == Listing::Sorted {
        values.sort_by(|a, b| match (&a.0, &b.0) {
            (Value::Number(a), Value::Number(b)) => a.total_cmp(b),
            (a, b) => order(a, b).unwrap_or(std::cmp::Ordering::Equal),
        });
    }
    let mut seen = std::collections::HashSet::new();
    (values.into_iter())
        .filter(|(_, shown)| seen.insert(shown.clone()))
        .map(|(value, shown)| {
            let read = from_cell(crate::typed_value(doc, sheet, pos, &shown));
            let quoted = matches!(value, Value::Text(_)) && !matches!(read, Value::Text(_))
                || shown.starts_with(['=', '\'']);
            let input = if quoted {
                format!("'{shown}")
            } else {
                shown.clone()
            };
            Choice { shown, input }
        })
        .collect()
}

/// Whether the cells a list is taken from hold dates or times, by the first of them.
fn source_kind(app: &crate::App, sheet: usize, formula: &str) -> Option<NumberKind> {
    let cells = crate::a1::referred(app, formula)?;
    let (sheet, start, end) = crate::a1::resolve_in(app, sheet, &cells).ok()?;
    let state = app.state.read().unwrap();
    let sheet = state.doc.sheet(sheet)?;
    // Under a heading, the second.
    let first = Pos::new((start.row + 1).min(end.row), start.col);
    crate::date_kind(sheet, start).or_else(|| crate::date_kind(sheet, first))
}

/// What a window says beside the field [`accept`] reads.
pub const LINE_HELP: &str = tr_later!(
    "A list such as red, green, blue, cells to take one from such as =D1:D9, or bounds such as 1..5 or >=2026-01-01. Leave it empty to accept anything."
);

/// What the selection's first cell accepts, as [`accept`] takes it: empty without a rule, and for
/// one a line cannot say.
#[must_use]
pub fn accepted_line(app: &crate::App, sheet: usize, selection: crate::nav::Selection) -> String {
    let at = selection.rect().0;
    let Some(rule) = app.validation_at(sheet, at).ok().flatten() else {
        return String::new();
    };
    let accepts = rule.at(at);
    let line = line_of(&accepts, app.null_date());
    let same = from_line(app, &line).is_ok_and(|read| read.as_ref() == Some(&accepts));
    if same { line } else { String::new() }
}

/// Say what the selected cells accept, from one line: entries with commas (or semicolons) between
/// them; `=D1:D9` for a list in cells or `=colours` for a named one; a test, `1..5` or `>=2026-01-01`,
/// with `whole`, `date`, `time` or `length` in front where that is meant; any other formula for a
/// condition. An empty line takes the rule away. The messages of a rule that was there stay. What
/// to say about it.
pub fn accept(
    app: &crate::App,
    sheet: usize,
    selection: crate::nav::Selection,
    line: &str,
) -> crate::Result<&'static str> {
    let (start, end) = selection.rect();
    let was = app.validation_at(sheet, start)?;
    if line.trim() == accepted_line(app, sheet, selection) {
        return Ok(match was {
            None => tr!("No rule here"),
            Some(_) => tr!("The rule stays as it was"),
        });
    }
    let Some(accepts) = from_line(app, line)? else {
        app.clear_validation(sheet, start, end)?;
        return Ok(tr!("Rule removed: anything may be typed here"));
    };
    let new = Validation::over(start, end, accepts);
    let rule = match was {
        None => new,
        Some(was) => Validation {
            ranges: new.ranges,
            base: new.base,
            accepts: new.accepts,
            error: was.error.filter(|error| error.shown).or(new.error),
            ..was
        },
    };
    app.set_validation(sheet, rule)?;
    Ok(tr!("Rule set for what is typed here"))
}

const WORDS: [(&str, Measure); 4] = [
    ("whole ", Measure::Whole),
    ("date ", Measure::Date),
    ("time ", Measure::Time),
    ("length ", Measure::Length),
];

fn line_of(accepts: &Accepts, null_date: i64) -> String {
    match accepts {
        Accepts::Anything | Accepts::Unread(_) => String::new(),
        Accepts::OneOf(entries) => {
            let comma = entries.iter().any(|entry| entry.contains(','));
            entries.join(if comma { "; " } else { ", " })
        }
        Accepts::From(formula) | Accepts::While(formula) => format!("={}", displayed(formula)),
        Accepts::Measured(measure, test) => {
            let word = WORDS.iter().find(|(_, of)| of == measure);
            let kind = match measure {
                Measure::Date => Some(NumberKind::Date),
                Measure::Time => Some(NumberKind::Time),
                _ => None,
            };
            let bound = |formula: &str| match (parse(formula), kind) {
                (Ok(Expr::Number(n)), Some(_)) => {
                    crate::numfmt::general(&CellValue::Number(n), kind, null_date)
                }
                _ => displayed(formula),
            };
            let low = bound(&test.bound);
            let to = test.to.as_deref().map_or_else(|| low.clone(), bound);
            let test = match test.is {
                Is::Between => format!("{low}..{to}"),
                Is::NotBetween => format!("not {low}..{to}"),
                is => {
                    let sign = Is::SIGNS.iter().find(|(_, sign)| *sign == is);
                    format!("{}{low}", sign.map_or("=", |(sign, _)| sign))
                }
            };
            format!("{}{test}", word.map_or("", |(word, _)| word))
        }
    }
}

/// `None` for an empty line.
fn from_line(app: &crate::App, line: &str) -> crate::Result<Option<Accepts>> {
    let line = line.trim();
    let bad = crate::Error::Formula;
    let canonical = |text: &str| -> Result<String, String> {
        let typed = format!("={text}");
        let read = crate::formula::display::from_display(&typed).map_err(|e| e.message)?;
        app.check_formula(&read).map_err(|e| e.to_string())?;
        Ok(read.trim_prefix('=').to_owned())
    };
    if line.is_empty() {
        return Ok(None);
    }
    let is_test = |text: &str| {
        text.starts_with(['<', '>', '=', '!'])
            || (text.contains("..") && !text.contains([',', ';']))
    };
    let worded = WORDS.iter().find_map(|(word, measure)| {
        let (head, rest) = line.split_at_checked(word.len())?;
        (head.eq_ignore_ascii_case(word) && is_test(rest.trim())).then_some((*measure, rest))
    });
    if worded.is_none()
        && let Some(formula) = line.strip_prefix('=')
    {
        if let Ok(from) = list_from(app, formula) {
            return Ok(Some(from));
        }
        return canonical(formula)
            .map(|f| Some(Accepts::While(f)))
            .map_err(bad);
    }
    if let Some((measure, test)) =
        worded.or_else(|| is_test(line).then_some((Measure::Decimal, line)))
    {
        let (null_date, locale) = (app.null_date(), app.locale());
        let test = Test::typed(test, null_date, locale.as_ref(), canonical).map_err(bad)?;
        return Ok(Some(Accepts::Measured(
            implied(measure, line, null_date, locale.as_ref()),
            test,
        )));
    }
    let between = if line.contains(';') { ';' } else { ',' };
    let entries = line.split(between).map(str::trim).filter(|e| !e.is_empty());
    Ok(Some(Accepts::OneOf(entries.map(str::to_owned).collect())))
}

/// A test with no word in front is of dates or times when its first bound is one.
fn implied(measure: Measure, line: &str, null_date: i64, locale: Option<&Locale>) -> Measure {
    if measure != Measure::Decimal {
        return measure;
    }
    let first = line
        .trim_prefix("not ")
        .trim_start_matches(['<', '>', '=', '!']);
    let first = first.split("..").next().unwrap_or(first).trim();
    let iso = crate::day::iso(first, None, locale);
    let first = iso.as_deref().unwrap_or(first);
    match crate::csv::dated(first, null_date).map(|format| format.kind) {
        Some(crate::numfmt::Kind::Date) => Measure::Date,
        Some(crate::numfmt::Kind::Time) => Measure::Time,
        _ => Measure::Decimal,
    }
}
