// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Number formats — ODF 1.4 Part 3 §16.27, and `doc/ods-format.md` §5.2. **\[ODS\]**
//!
//! Display only: the cell's value is the value, so a formatted cell still sums, compares and
//! round-trips as its number. A format is the spec's own shape, an ordered sequence of literal and
//! value-bearing pieces; a format-code string (`"#,##0.00"`) is never stored, only read into parts
//! ([`of_code`]). No XML here: `odf::read` builds these and `odf::write` puts them back.
//!
//! Not modelled: month and weekday names are English whatever the locale (a name table wants
//! CLDR).

mod code;

pub use code::{Translation, Unspellable, classify, of_code};

use grind_core::tr_later;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

use crate::formula::date;
use crate::formula::value::format_number;
use crate::kinds::Currency;
use crate::locale::{self, Locale};
use crate::model::CellValue;

/// Which `number:*-style` element this is. The family decides how the value reaches the parts: a
/// percentage style renders 0.5 as `50`, with `%` an ordinary text part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Number,
    Percentage,
    Currency,
    Date,
    Time,
    Boolean,
    Text,
}

/// One `number:embedded-text`: text placed among a number's digits (rng:7242). `position` is ODF's
/// count, measured (`doc/ods-format.md` §5.2): zero or more is how many integer digits stand to
/// its right, and a negative one reaches into the decimals, `-p` standing after `p - 1` of them
/// (LibreOffice's extension).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Embedded {
    pub position: i32,
    pub text: String,
}

/// What a [`Part::Fraction`] may stand over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Denominator {
    /// `number:max-denominator-value`: the nearest fraction with a denominator up to this.
    UpTo(u32),
    /// `number:denominator-value`: always this one, never reduced (`4/8`).
    Fixed(u32),
}

/// One piece of a format, in document order.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Part {
    /// `number:text` — a literal separator, unit or currency word.
    Text(String),
    /// `number:number` — the numeric value itself.
    Number {
        /// `number:decimal-places`: how many fraction digits at most.
        decimals: u8,
        /// `number:min-decimal-places`: how many are kept even when they are zeros.
        min_decimals: u8,
        /// `number:min-integer-digits`: left-padded with zeros to reach this.
        min_int: u8,
        /// `number:grouping`: thousands separators.
        grouping: bool,
        /// `number:embedded-text` — text set among the digits themselves, as a telephone
        /// number's `(###) ###-####` or `#,##0.000" "###` sets it (`doc/ods-format.md` §5.2).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        embedded: Vec<Embedded>,
        /// `number:display-factor`: what the value is divided by before it is shown — 1000 for a
        /// table in thousands. Whole factors only; `None` divides by nothing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_factor: Option<u32>,
    },
    /// `number:scientific-number` — a mantissa and a power of ten (`doc/ods-format.md` §5.2).
    Scientific {
        decimals: u8,
        min_decimals: u8,
        /// The mantissa's whole part, padded with zeros to this many digits.
        min_int: u8,
        /// `number:min-exponent-digits`.
        min_exp: u8,
        /// `number:exponent-interval`: the exponent is a multiple of it, or of `min_int` where
        /// that is larger.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        interval: Option<u8>,
        /// `number:forced-exponent-sign`: `false` drops a positive exponent's plus.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plus: Option<bool>,
    },
    /// `number:fraction` — `3 1/2` (`doc/ods-format.md` §5.2).
    Fraction {
        /// `number:min-integer-digits` of the whole number in front; `None` draws an improper
        /// fraction, `7/2`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_int: Option<u8>,
        grouping: bool,
        /// `number:min-numerator-digits`: blank-padded to this, zero blanking nothing.
        min_num: u8,
        /// `number:min-denominator-digits`, the same way; unused beside a fixed denominator.
        min_den: u8,
        denominator: Denominator,
    },
    /// `number:currency-symbol` — the symbol is the element's content.
    Currency(String),
    /// `number:year`, long being four digits.
    Year {
        long: bool,
    },
    /// `number:month`; `textual` is `number:textual="true"`, a name rather than a number.
    Month {
        long: bool,
        textual: bool,
    },
    /// `number:day`, long being two digits.
    Day {
        long: bool,
    },
    /// `number:day-of-week`, long being the full name.
    DayOfWeek {
        long: bool,
    },
    Hours {
        long: bool,
    },
    Minutes {
        long: bool,
    },
    /// `number:seconds`, with `number:decimal-places` for sub-second precision.
    Seconds {
        long: bool,
        decimals: u8,
    },
    /// `number:am-pm` — its presence is what makes the hours a 12-hour clock.
    AmPm,
    /// `number:boolean` — the logical value as a word.
    Boolean,
    /// `number:text-content` — where the string value goes in a `number:text-style`.
    Content,
}

/// How a [`Map`] decides whether its branch applies — `style:condition="value()>=0"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

/// One `style:map`: a condition and the format to use when it holds (§5.1) — how ODF spells a
/// two-branch format such as a red negative or a dash for zero.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Map {
    pub op: Op,
    /// The value compared against, as text, so `Format` stays `Eq` and `Hash`.
    pub value: String,
    pub format: Format,
}

impl Map {
    /// Whether this condition says by itself that the value is negative — `value()<0` and
    /// `value()<=0`, the spelling a negative branch is written in. The branch it points at
    /// then spells the sign, or chooses not to (see [`Format::render_as`]).
    fn negative(&self) -> bool {
        matches!(self.op, Op::Lt | Op::Le)
            && self.value.trim().parse::<f64>().is_ok_and(|v| v <= 0.0)
    }

    fn holds(&self, n: f64) -> bool {
        let Ok(against) = self.value.trim().parse::<f64>() else {
            return false;
        };
        match self.op {
            Op::Lt => n < against,
            Op::Le => n <= against,
            Op::Gt => n > against,
            Op::Ge => n >= against,
            Op::Eq => n == against,
            Op::Ne => n != against,
        }
    }
}

impl Op {
    /// The spelling in a projection and in an Excel code. Two characters before one, or `<`
    /// would swallow `<=` and `<>`.
    pub(crate) const SPELLINGS: [(&'static str, Op); 6] = [
        ("<=", Op::Le),
        (">=", Op::Ge),
        ("<>", Op::Ne),
        ("<", Op::Lt),
        (">", Op::Gt),
        ("=", Op::Eq),
    ];

    #[must_use]
    pub fn spelling(self) -> &'static str {
        Op::SPELLINGS
            .iter()
            .find(|(_, op)| *op == self)
            .map(|(text, _)| *text)
            .expect("every operator has a spelling")
    }

    /// The operator a file or a projection spells so; `!=` and `<>` are one.
    #[must_use]
    pub fn of(spelling: &str) -> Option<Self> {
        let spelling = if spelling == "!=" { "<>" } else { spelling };
        Op::SPELLINGS
            .iter()
            .find(|(text, _)| *text == spelling)
            .map(|(_, op)| *op)
    }

    /// The spelling in `style:condition` (§16.3).
    pub(crate) fn in_odf(self) -> &'static str {
        match self {
            Op::Ne => "!=",
            op => op.spelling(),
        }
    }
}

/// `style:condition="value()>=0"` as an operator and its operand's text. Anything else is `None`
/// and the map is dropped, rather than evaluating a condition this does not model. `<>` is read
/// as `!=`, since files grind saved before spell it so.
#[must_use]
pub(crate) fn parse_condition(condition: &str) -> Option<(Op, String)> {
    let rest = condition.trim().strip_prefix("value()")?.trim_start();
    if let Some(value) = rest.strip_prefix("!=") {
        return Some((Op::Ne, value.trim().to_owned()));
    }
    let (text, op) = Op::SPELLINGS
        .iter()
        .find(|(text, _)| rest.starts_with(text))?;
    Some((*op, rest[text.len()..].trim().to_owned()))
}

/// One `number:*-style`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Format {
    pub kind: Kind,
    pub parts: Vec<Part>,
    /// `number:language` / `number:country` — which decides the decimal and grouping
    /// characters, and nothing else here (see `locale.rs`). `None` is an unmarked format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<Locale>,
    /// `style:map` branches, in document order — the first whose condition holds wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maps: Vec<Map>,
    /// `fo:color` on the style's own `style:text-properties`: the colour a value is drawn in
    /// through this format, over the cell's own — the red of a red negative belongs to the branch
    /// (`doc/ods-format.md` §5.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// `number:truncate-on-overflow="false"` on a time style: its first unit counts the whole
    /// time rather than starting again at a day, an hour or a minute — `37:30`, not `13:30`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub elapsed: bool,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Indexed by `date::weekday`, Sunday first.
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

impl Format {
    #[must_use]
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            parts: Vec::new(),
            locale: None,
            maps: Vec::new(),
            color: None,
            elapsed: false,
        }
    }

    /// The colour `value` is drawn in through this format, if it says one: the branch's own for a
    /// number a `style:map` sends elsewhere, this style's otherwise. A text value takes only a
    /// text format's colour.
    #[must_use]
    pub fn color_of(&self, value: &CellValue) -> Option<&str> {
        match value {
            CellValue::Number(n) => match self.branch(*n) {
                Some(map) => map.format.color.as_deref(),
                None => self.color.as_deref(),
            },
            CellValue::Text(_) if self.kind == Kind::Text => self.color.as_deref(),
            _ => None,
        }
    }

    /// The same format, in a locale — `1,234.50` becomes `1.234,50` without another part.
    #[must_use]
    pub fn in_locale(mut self, locale: Option<Locale>) -> Self {
        self.locale = locale;
        self
    }

    pub fn push(&mut self, part: Part) {
        self.parts.push(part);
    }

    /// The [`preset`] arguments closest to this format — its kind, its first `number:number`'s
    /// digits and grouping, its currency symbol — which a format picker and `sheet format --show`
    /// both show. A format with no numeric part reports `(0, false)`.
    #[must_use]
    pub fn preset_params(&self) -> (Kind, u8, bool, String) {
        let (decimals, grouping) = self
            .parts
            .iter()
            .find_map(|part| match part {
                Part::Number {
                    decimals, grouping, ..
                } => Some((*decimals, *grouping)),
                _ => None,
            })
            .unwrap_or((0, false));
        let symbol = self
            .parts
            .iter()
            .find_map(|part| match part {
                Part::Currency(symbol) => Some(symbol.clone()),
                _ => None,
            })
            .unwrap_or_default();
        (self.kind, decimals, grouping, symbol)
    }

    /// Whether [`preset`] (or [`datetime_preset`]) built from [`Format::preset_params`] is this
    /// format. False for a document's format the vocabulary cannot spell (`DD.MM.YYYY`, a
    /// two-branch currency), which a picker must show as such rather than offer parameters that
    /// would replace it.
    #[must_use]
    pub fn is_preset(&self) -> bool {
        let (kind, decimals, grouping, symbol) = self.preset_params();
        let same = |built: Format| built.in_locale(self.locale.clone()) == *self;
        // A dollar written after the amount is how older saves spelled it; still one of ours, and
        // re-applying it writes the leading form.
        let written_trailing = || {
            let mut old = preset(kind, decimals, grouping, &symbol);
            if let Some(Part::Number { .. }) = old.parts.get(1) {
                old.parts = trailing_currency(old.parts[1].clone(), &symbol);
            }
            old
        };
        same(preset(kind, decimals, grouping, &symbol))
            || (kind == Kind::Currency && symbol_leads(&symbol) && same(written_trailing()))
            || same(datetime_preset())
    }

    /// Whether a value in this format shows as a fraction, `3 1/2`.
    pub(crate) fn is_fraction(&self) -> bool {
        let fraction = |part: &Part| matches!(part, Part::Fraction { .. });
        self.parts.iter().any(fraction)
    }

    /// Whether the hours in this format are a 12-hour clock (§16.27.19: `number:am-pm`).
    fn twelve_hour(&self) -> bool {
        self.parts.contains(&Part::AmPm)
    }

    /// The branch that applies to `n` — the first `style:map` whose condition holds, one level
    /// deep, as LibreOffice writes them.
    fn branch(&self, n: f64) -> Option<&Map> {
        self.maps.iter().find(|map| map.holds(n))
    }

    /// The number `n` is shown as: rounded to the decimals this format draws. A date, a time and a
    /// fraction are `n` itself.
    #[must_use]
    pub(crate) fn as_shown(&self, n: f64) -> f64 {
        if let Some(map) = self.branch(n) {
            return map.format.as_shown(n);
        }
        let unit = match self.kind {
            Kind::Date | Kind::Time => return n,
            Kind::Percentage => 100.0,
            _ => 1.0,
        };
        let shown = self.parts.iter().find_map(|part| match part {
            Part::Number {
                decimals,
                display_factor,
                ..
            } => {
                let factor = f64::from(display_factor.unwrap_or(1));
                let shown: f64 = fixed(n.abs() * unit / factor, usize::from(*decimals))
                    .parse()
                    .ok()?;
                Some(shown * factor / unit)
            }
            Part::Scientific { decimals, .. } => {
                let shown = format!("{:.*e}", usize::from(*decimals), n.abs());
                shown.parse().ok()
            }
            _ => None,
        });
        shown.map_or(n, |shown| shown.copysign(n))
    }

    /// The display text for `value`. Never fails: a format that does not fit its value falls back
    /// to the value's plain spelling, since a `date` style on a string is a real document.
    #[must_use]
    pub fn render(&self, value: &CellValue, null_date: i64) -> String {
        self.render_as(value, null_date, false, None)
    }

    /// [`Format::render`] in a document whose locale is `fallback`, which a format with no locale
    /// of its own uses ([`crate::Document::locale`]).
    #[must_use]
    pub(crate) fn render_in(
        &self,
        value: &CellValue,
        null_date: i64,
        fallback: Option<&Locale>,
    ) -> String {
        self.render_as(value, null_date, false, fallback)
    }

    /// [`Format::render`], plus whether this format was reached through a negative `style:map` —
    /// one whose condition says on its own that the value is not positive. Such a branch supplies
    /// no sign; it spells its own `-`, brackets, or nothing.
    ///
    /// Measured (`doc/ods-format.md` §5.2): LibreOffice converts Excel's
    /// `#,##0.00;[Red](#,##0.00);"—"` with the zero section as the style and maps to the other
    /// two, and renders −1234.5 as `(1,234.50)`, not `-(1,234.50)`. A branch reached by any other
    /// condition keeps its sign: `[<50][Red]0;[>500][Blue]0;[Green]0` renders −50 as `-50`.
    fn render_as(
        &self,
        value: &CellValue,
        null_date: i64,
        branch: bool,
        fallback: Option<&Locale>,
    ) -> String {
        // A branch with no locale of its own speaks this style's, and this style the
        // document's.
        let fallback = self.locale.as_ref().or(fallback);
        if let CellValue::Number(n) = value
            && let Some(map) = self.branch(*n)
        {
            return map
                .format
                .render_as(value, null_date, map.negative(), fallback);
        }
        match (self.kind, value) {
            (_, CellValue::Empty) => String::new(),
            (Kind::Text, _) => self.render_parts(value, null_date, branch, fallback),
            (_, CellValue::Text(s)) => s.clone(),
            (Kind::Boolean, CellValue::Bool(_)) | (_, CellValue::Number(_)) => {
                self.render_parts(value, null_date, branch, fallback)
            }
            (_, CellValue::Bool(b)) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        }
    }

    fn render_parts(
        &self,
        value: &CellValue,
        null_date: i64,
        branch: bool,
        locale: Option<&Locale>,
    ) -> String {
        let n = match value {
            CellValue::Number(n) => *n,
            CellValue::Bool(b) => f64::from(u8::from(*b)),
            _ => 0.0,
        };
        // The value the numeric parts see. §16.27.11: a percentage style displays the value
        // multiplied by 100, and the `%` beside it is an ordinary literal.
        let scaled = match self.kind {
            Kind::Percentage => n * 100.0,
            _ => n,
        };
        // The minus is supplied only by a format with no branches, reached directly. A style with
        // a `style:map` spells its own sign (§5.1's red-negative currency has a literal `-`), and
        // one reached as a branch had its sign decided by its condition ([`Format::render_as`]).
        let mut out = String::new();
        let signed = !branch && self.maps.is_empty() && sign_carrying(&self.parts);
        let minus = scaled.is_sign_negative()
            && signed
            && !matches!(self.kind, Kind::Date | Kind::Time | Kind::Text);
        let mut elapsed = (self.elapsed && self.kind == Kind::Time).then(|| Elapsed::of(self, n));
        if minus
            || !branch
                && self.maps.is_empty()
                && !opens_with_minus(&self.parts)
                && elapsed.as_ref().is_some_and(|e| e.negative)
        {
            out.push('-');
        }
        // Whether a number part shows a digit other than zero: a negative number rounded to
        // nothing is shown without its minus (`doc/ods-format.md` §5.2).
        let mut any_nonzero = false;

        let (y, m, d) = date::ymd(n, null_date);
        let seconds = date::seconds_of_day(n);
        for part in &self.parts {
            if let Some(shown) = elapsed.as_mut().and_then(|e| e.draw(part, locale)) {
                out.push_str(&shown);
                continue;
            }
            match part {
                Part::Text(t) => out.push_str(t),
                Part::Currency(symbol) => out.push_str(symbol),
                Part::Number {
                    decimals,
                    min_decimals,
                    min_int,
                    grouping,
                    embedded,
                    display_factor,
                } => {
                    let shown = digits(
                        scaled.abs() / f64::from(display_factor.unwrap_or(1)),
                        *decimals,
                        *min_decimals,
                        *min_int,
                        // Text among or in front of the whole digits takes their grouping's place:
                        // LibreOffice draws `1234567G890` for a grouped format with text at
                        // position 3, and `1,234,567X` with it at 0, after them.
                        *grouping && embedded.iter().all(|e| e.position <= 0),
                        locale::separators(locale),
                    );
                    any_nonzero |= nonzero_digit(&shown);
                    out.push_str(&embed(&shown, embedded, locale::separators(locale).0));
                }
                Part::Scientific {
                    decimals,
                    min_decimals,
                    min_int,
                    min_exp,
                    interval,
                    plus,
                } => {
                    let shown = scientific(
                        scaled.abs(),
                        (*decimals, *min_decimals, *min_int),
                        (
                            *min_exp,
                            interval.unwrap_or(1).max(*min_int),
                            plus.unwrap_or(true),
                        ),
                        locale::separators(locale).0,
                    );
                    let mantissa = shown.split_once('E').map_or(shown.as_str(), |(m, _)| m);
                    any_nonzero |= nonzero_digit(mantissa);
                    out.push_str(&shown);
                }
                Part::Fraction {
                    min_int,
                    grouping,
                    min_num,
                    min_den,
                    denominator,
                } => {
                    let shown = fraction(
                        scaled.abs(),
                        (*min_int, *grouping),
                        (*min_num, *min_den),
                        *denominator,
                        locale::separators(locale),
                    );
                    any_nonzero |= nonzero_numerator(&shown);
                    out.push_str(&shown);
                }
                Part::Year { long } => {
                    let _ = if *long {
                        write!(out, "{y:04}")
                    } else {
                        write!(out, "{:02}", y.rem_euclid(100))
                    };
                }
                Part::Month { long, textual } => {
                    let index = (m.clamp(1, 12) - 1) as usize;
                    match (textual, long) {
                        (true, true) => out.push_str(MONTHS[index]),
                        (true, false) => out.push_str(&MONTHS[index][..3]),
                        (false, true) => {
                            let _ = write!(out, "{m:02}");
                        }
                        (false, false) => out.push_str(&m.to_string()),
                    }
                }
                Part::Day { long } => out.push_str(&pad(d, *long)),
                Part::DayOfWeek { long } => {
                    // `weekday` counts from Sunday as 0, as the table does.
                    let name = WEEKDAYS[date::weekday(n, null_date).rem_euclid(7) as usize];
                    out.push_str(if *long { name } else { &name[..3] });
                }
                Part::Hours { long } => {
                    let h = seconds.div_euclid(3600).rem_euclid(24);
                    let h = match self.twelve_hour() {
                        true if h % 12 == 0 => 12,
                        true => h % 12,
                        false => h,
                    };
                    out.push_str(&pad(h, *long));
                }
                Part::Minutes { long } => {
                    out.push_str(&pad(seconds.div_euclid(60).rem_euclid(60), *long));
                }
                Part::Seconds { long, decimals } => {
                    // Whole seconds come from the same rounded total as the hours and minutes
                    // (`date::seconds_of_day`), or `09:15:00` stored as 46113.385416666664 prints
                    // its seconds as 60. A format asking for fractional seconds keeps the
                    // unrounded remainder, the digit it exists to show.
                    let s = if decimals == &0 {
                        seconds.rem_euclid(60) as f64
                    } else {
                        // A whole day before the null date leaves -0.0.
                        (n.rem_euclid(1.0).abs() * 86_400.0).rem_euclid(60.0)
                    };
                    let width = usize::from(*long)
                        + 1
                        + usize::from(*decimals > 0)
                        + usize::from(*decimals);
                    let _ = write!(
                        out,
                        "{s:0width$.decimals$}",
                        decimals = usize::from(*decimals)
                    );
                }
                Part::AmPm => out.push_str(if seconds.rem_euclid(86_400) < 43_200 {
                    "AM"
                } else {
                    "PM"
                }),
                Part::Boolean => out.push_str(if n == 0.0 { "FALSE" } else { "TRUE" }),
                // §16.27.28's text content is the cell's own text, and a number has one: 1234.5678
                // under a `number:text-style` shows 1234.5678, as the oracle renders a cell
                // formatted `@` (`doc/ods-format.md` §5.2).
                Part::Content => match value {
                    CellValue::Text(s) => out.push_str(s),
                    other => out.push_str(&general(other, None, null_date)),
                },
            }
        }
        if minus && !any_nonzero {
            out.remove(0);
        }
        out
    }
}

/// Whether `shown` has a digit other than zero.
fn nonzero_digit(shown: &str) -> bool {
    shown.chars().any(|c| c.is_ascii_digit() && c != '0')
}

/// Whether a format leaves its sign to the renderer: when it draws digits, and not when it opens
/// with a literal `-`, as a negative branch named directly on a cell does.
fn sign_carrying(parts: &[Part]) -> bool {
    parts.iter().any(|part| {
        matches!(
            part,
            Part::Number { .. } | Part::Scientific { .. } | Part::Fraction { .. }
        )
    }) && !opens_with_minus(parts)
}

fn opens_with_minus(parts: &[Part]) -> bool {
    matches!(parts.first(), Some(Part::Text(text)) if text.starts_with('-'))
}

/// A time counted rather than read off a clock (`doc/ods-format.md` §5.2): rounded to the last
/// decimal its seconds show, then cut into units.
struct Elapsed {
    negative: bool,
    /// The time still to draw, in units of `10^-decimals` seconds: all of it until the first
    /// part takes its whole units, and what that left over from then on.
    left: i128,
    decimals: u32,
    started: bool,
    twelve_hour: bool,
    afternoon: bool,
}

impl Elapsed {
    fn of(format: &Format, days: f64) -> Self {
        let decimals = format
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::Seconds { decimals, .. } => Some(u32::from(*decimals).min(9)),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let left = (days.abs() * 86_400.0 * f64::from(10_u32.pow(decimals))).round() as i128;
        Elapsed {
            negative: days < 0.0 && left > 0,
            left,
            decimals,
            started: false,
            twelve_hour: format.twelve_hour(),
            afternoon: left >= 43_200 * 10_i128.pow(decimals),
        }
    }

    /// What `part` shows, when it is a unit of time.
    fn draw(&mut self, part: &Part, locale: Option<&Locale>) -> Option<String> {
        let second = 10_i128.pow(self.decimals);
        let (unit, wraps, long) = match part {
            Part::Hours { long } => (3600, 24, long),
            Part::Minutes { long } => (60, 60, long),
            Part::Seconds { long, .. } => (1, 60, long),
            Part::AmPm => return Some(if self.afternoon { "PM" } else { "AM" }.to_owned()),
            _ => return None,
        };
        let mut count = self.left / (unit * second);
        let rest = self.left % (unit * second);
        if self.started {
            count %= wraps;
        } else {
            self.started = true;
            self.left = rest;
        }
        if self.twelve_hour && unit == 3600 {
            count = match count {
                0 => 12,
                1..=12 => count,
                _ => count - 12,
            };
        }
        let mut shown = if *long {
            format!("{count:02}")
        } else {
            count.to_string()
        };
        if let Part::Seconds { decimals, .. } = part
            && *decimals > 0
        {
            let places = usize::from(*decimals);
            let fraction = format!("{rest:0width$}", width = self.decimals as usize);
            shown.push(locale::separators(locale).0);
            let _ = write!(
                shown,
                "{:0<places$}",
                &fraction[..places.min(fraction.len())]
            );
        }
        Some(shown)
    }
}

/// The blank a missing digit of a fraction leaves, as wide as a digit.
const BLANK: char = '\u{2007}';

/// The largest denominator searched for: four digits, `# ????/????`.
const MAX_DENOMINATOR: u32 = 9_999;

/// `n` (not negative) as the nearest whole number of parts, spelled as LibreOffice spells it:
/// `3 1/2`, `7/2`, and blanks where a whole number has no fraction, so a column lines up.
fn fraction(
    n: f64,
    (min_int, grouping): (Option<u8>, bool),
    (min_num, min_den): (u8, u8),
    denominator: Denominator,
    separators: (char, char),
) -> String {
    let mut whole = n.trunc();
    let part = n - whole;
    let (mut num, den) = match denominator {
        // A half goes down, as measured: 12.0625 in eighths is 12.
        Denominator::Fixed(d) => {
            let d = d.max(1);
            ((part * f64::from(d) - 0.5).ceil().max(0.0) as u32, d)
        }
        Denominator::UpTo(most) => nearest(part, most.clamp(1, MAX_DENOMINATOR)),
    };
    if num == den {
        whole += 1.0;
        num = 0;
    }
    let numerator = match min_int {
        Some(_) => num.to_string(),
        None => fixed(whole * f64::from(den) + f64::from(num), 0),
    };
    let blanks = |n: usize| BLANK.to_string().repeat(n);
    let (min_num, min_den) = (usize::from(min_num), usize::from(min_den));
    let shown_whole = min_int.map(|min| {
        // The whole number is there when there is nothing else to show.
        let min = if num == 0 { min.max(1) } else { min };
        digits(whole, 0, 0, min, grouping, separators)
    });
    let fixed_denominator = matches!(denominator, Denominator::Fixed(_));
    if let Some(whole) = &shown_whole
        && num == 0
    {
        if min_num == 0 {
            return whole.clone();
        }
        let den = if fixed_denominator { 0 } else { min_den };
        return format!("{whole} {} {}", blanks(min_num), blanks(den));
    }
    let gap = match &shown_whole {
        Some(whole) if min_num > 0 || !whole.is_empty() => " ",
        _ => "",
    };
    let den = den.to_string();
    let after = if fixed_denominator {
        0
    } else {
        min_den.saturating_sub(den.len())
    };
    format!(
        "{}{gap}{}{numerator}/{den}{}",
        shown_whole.unwrap_or_default(),
        blanks(min_num.saturating_sub(numerator.len())),
        blanks(after),
    )
}

/// The fraction nearest `part` (0 to 1) with a denominator of at most `most`, the smallest
/// denominator among equals.
fn nearest(part: f64, most: u32) -> (u32, u32) {
    let mut best = (0, 1);
    let mut error = f64::INFINITY;
    for den in 1..=most {
        let num = (part * f64::from(den)).round();
        let off = (part - num / f64::from(den)).abs();
        // The same fraction over a larger denominator differs only by the division's rounding.
        if off < error - 1e-15 {
            (best, error) = ((num as u32, den), off);
        }
    }
    best
}

/// Whether a drawn fraction is anything but zero: its denominator's digits say nothing.
fn nonzero_numerator(shown: &str) -> bool {
    nonzero_digit(shown.split('/').next().unwrap_or(shown))
}

fn pad(n: i64, long: bool) -> String {
    if long {
        format!("{n:02}")
    } else {
        n.to_string()
    }
}

/// `number`, as [`digits`] spelled it, with each embedded text set among its digits at the
/// position ODF counts ([`Embedded`]).
fn embed(number: &str, embedded: &[Embedded], decimal_point: char) -> String {
    if embedded.is_empty() {
        return number.to_owned();
    }
    let (whole, fraction) = match number.split_once(decimal_point) {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (number, None),
    };
    let mut whole: Vec<String> = whole.chars().map(String::from).collect();
    let digits = whole.len();
    // Inserted from the right, so an earlier insertion never moves a later one's index; texts at
    // one position keep their document order.
    let mut ahead: Vec<(usize, usize, &str)> = embedded
        .iter()
        .enumerate()
        .filter(|(_, e)| e.position >= 0)
        .map(|(i, e)| {
            (
                digits.saturating_sub(e.position as usize),
                i,
                e.text.as_str(),
            )
        })
        .collect();
    ahead.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    for (at, _, text) in ahead {
        whole.insert(at, text.to_owned());
    }
    let mut out = whole.concat();
    if let Some(fraction) = fraction {
        let mut fraction: Vec<String> = fraction.chars().map(String::from).collect();
        let shown = fraction.len();
        let mut behind: Vec<(usize, usize, &str)> = embedded
            .iter()
            .enumerate()
            .filter(|(_, e)| e.position < 0)
            .map(|(i, e)| (((-e.position - 1) as usize).min(shown), i, e.text.as_str()))
            .collect();
        behind.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        for (at, _, text) in behind {
            fraction.insert(at, text.to_owned());
        }
        out.push(decimal_point);
        out.push_str(&fraction.concat());
    }
    out
}

/// The `number:number` piece: round to `decimals`, keep at least `min_decimals` of them,
/// pad the integer part to `min_int`, and group it if asked. With no digit asked for before the
/// point, a zero there is not drawn: `.75`, and nothing for 0 (`doc/ods-format.md` §5.2).
fn digits(
    n: f64,
    decimals: u8,
    min_decimals: u8,
    min_int: u8,
    grouping: bool,
    (decimal_point, thousands): (char, char),
) -> String {
    let decimals = decimals.max(min_decimals);
    let text = fixed(n, usize::from(decimals));
    let (whole, fraction) = text.split_once('.').unwrap_or((text.as_str(), ""));

    // Trailing zeros come off only down to the minimum the style asks for.
    let keep = fraction
        .trim_end_matches('0')
        .len()
        .max(usize::from(min_decimals));
    let fraction = &fraction[..keep.min(fraction.len())];

    let mut whole = match whole {
        "0" => String::new(),
        whole => whole.to_owned(),
    };
    while whole.len() < usize::from(min_int) {
        whole.insert(0, '0');
    }
    if grouping {
        let mut i = whole.len();
        while i > 3 {
            i -= 3;
            whole.insert(i, thousands);
        }
    }
    if fraction.is_empty() {
        whole
    } else {
        format!("{whole}{decimal_point}{fraction}")
    }
}

/// `n` (not negative) as a mantissa and an exponent that is a multiple of `step`, the mantissa's
/// whole part padded to `min_int` digits — drawn as one when zero — and the exponent to
/// `min_exp`, measured against LibreOffice (`doc/ods-format.md` §5.2).
fn scientific(
    n: f64,
    (decimals, min_decimals, min_int): (u8, u8, u8),
    (min_exp, step, plus): (u8, u8, bool),
    decimal_point: char,
) -> String {
    let step = i32::from(step.max(1));
    let places = usize::from(decimals.max(min_decimals));
    let rounded = |m: f64| fixed(m, places).parse().unwrap_or(m);
    let mut exponent = if n > 0.0 && n.is_finite() {
        (n.log10().floor() as i32).div_euclid(step) * step
    } else {
        0
    };
    let mut mantissa = rounded(n / 10f64.powi(exponent));
    // Rounding can reach the next power: 9.999 under two decimals is 1.00E+01.
    if mantissa >= 10f64.powi(step) {
        exponent += step;
        mantissa = rounded(n / 10f64.powi(exponent));
    }
    let mantissa = digits(
        mantissa,
        decimals,
        min_decimals,
        min_int.max(1),
        false,
        (decimal_point, ','),
    );
    let sign = match (exponent < 0, plus) {
        (true, _) => "-",
        (false, true) => "+",
        (false, false) => "",
    };
    let width = usize::from(min_exp);
    format!("{mantissa}E{sign}{:0width$}", exponent.unsigned_abs())
}

/// The currency a format gets when nobody named one: the euro, by the project's decision — one
/// constant for the CLI, every shell's currency button and the generator.
pub const DEFAULT_CURRENCY: &str = "€";

/// The currencies a window lists, as (symbol, name): the three most common first, the others by
/// name. A cell may have any other.
pub const CURRENCIES: [(&str, &str); 39] = [
    ("€", tr_later!("Euro")),
    ("$", tr_later!("US dollar")),
    ("£", tr_later!("Pound sterling")),
    ("AUD", tr_later!("Australian dollar")),
    ("BRL", tr_later!("Brazilian real")),
    ("CAD", tr_later!("Canadian dollar")),
    ("CLP", tr_later!("Chilean peso")),
    ("CNY", tr_later!("Chinese yuan")),
    ("COP", tr_later!("Colombian peso")),
    ("CZK", tr_later!("Czech koruna")),
    ("DKK", tr_later!("Danish krone")),
    ("EGP", tr_later!("Egyptian pound")),
    ("HKD", tr_later!("Hong Kong dollar")),
    ("HUF", tr_later!("Hungarian forint")),
    ("ISK", tr_later!("Icelandic króna")),
    ("INR", tr_later!("Indian rupee")),
    ("IDR", tr_later!("Indonesian rupiah")),
    ("ILS", tr_later!("Israeli new shekel")),
    ("¥", tr_later!("Japanese yen")),
    ("MYR", tr_later!("Malaysian ringgit")),
    ("MXN", tr_later!("Mexican peso")),
    ("NZD", tr_later!("New Zealand dollar")),
    ("NGN", tr_later!("Nigerian naira")),
    ("NOK", tr_later!("Norwegian krone")),
    ("PHP", tr_later!("Philippine peso")),
    ("PLN", tr_later!("Polish złoty")),
    ("RON", tr_later!("Romanian leu")),
    ("SAR", tr_later!("Saudi riyal")),
    ("SGD", tr_later!("Singapore dollar")),
    ("ZAR", tr_later!("South African rand")),
    ("KRW", tr_later!("South Korean won")),
    ("SEK", tr_later!("Swedish krona")),
    ("CHF", tr_later!("Swiss franc")),
    ("TWD", tr_later!("Taiwan dollar")),
    ("THB", tr_later!("Thai baht")),
    ("TRY", tr_later!("Turkish lira")),
    ("AED", tr_later!("UAE dirham")),
    ("UAH", tr_later!("Ukrainian hryvnia")),
    ("VND", tr_later!("Vietnamese dong")),
];

/// The symbol of the currency a word names — any ISO 4217 code, `euro`, `dollar`, `pound`, or one
/// of `€ $ £ ¥` — ignoring case; anything else is `None`.
#[must_use]
pub fn currency_named(word: &str) -> Option<&'static str> {
    match word.to_lowercase().as_str() {
        "euro" | "euros" => Some("€"),
        "dollar" | "dollars" => Some("$"),
        "pound" | "pounds" => Some("£"),
        code => Currency::named(code).map(|currency| currency.symbol),
    }
}

/// Whether a currency symbol goes before the amount (`$1,234.50`, `£1,234.50`) rather than after
/// it with a no-break space (`1,234.50 €`), as every other symbol is spelled here.
#[must_use]
pub(crate) fn symbol_leads(symbol: &str) -> bool {
    matches!(symbol, "$" | "£")
}

/// Build one of the formats a shell can ask for by name — the whole "set a format" vocabulary, so
/// a GUI's picker and `sheet format` produce the same `Format`. Dates and times are ISO, which
/// reads the same in every locale; a caller wanting `DD.MM.YYYY` builds the parts.
#[must_use]
pub fn preset(kind: Kind, decimals: u8, grouping: bool, symbol: &str) -> Format {
    // Two decimals means two, always; `min_decimals` short of `decimals` is the "up to" form.
    let number = Part::Number {
        decimals,
        min_decimals: decimals,
        min_int: 1,
        grouping,
        embedded: Vec::new(),
        display_factor: None,
    };
    let date = || {
        vec![
            Part::Year { long: true },
            Part::Text("-".into()),
            Part::Month {
                long: true,
                textual: false,
            },
            Part::Text("-".into()),
            Part::Day { long: true },
        ]
    };
    let time = || {
        vec![
            Part::Hours { long: true },
            Part::Text(":".into()),
            Part::Minutes { long: true },
            Part::Text(":".into()),
            Part::Seconds {
                long: true,
                decimals: 0,
            },
        ]
    };

    let parts = match kind {
        Kind::Number => vec![number],
        Kind::Percentage => vec![number, Part::Text("%".into())],
        // `$1,234.50`: the symbol against the amount, as it is written.
        Kind::Currency if symbol_leads(symbol) => vec![Part::Currency(symbol.to_owned()), number],
        // A no-break space before the symbol, so the amount and its unit never wrap apart.
        Kind::Currency => trailing_currency(number, symbol),
        Kind::Date => date(),
        Kind::Time => time(),
        Kind::Boolean => vec![Part::Boolean],
        Kind::Text => vec![Part::Content],
    };
    Format {
        kind,
        parts,
        locale: None,
        maps: Vec::new(),
        color: None,
        elapsed: false,
    }
}

/// `1,234.50 €` — the amount, a no-break space, the symbol.
fn trailing_currency(number: Part, symbol: &str) -> Vec<Part> {
    vec![
        number,
        Part::Text("\u{a0}".into()),
        Part::Currency(symbol.to_owned()),
    ]
}

/// The ISO date-and-time format: [`preset`]'s `Date` with a clock after it. A `DateTime` is a Date
/// whose value carries a fraction (§4.3.4), so the style differs and the kind does not.
#[must_use]
pub fn datetime_preset() -> Format {
    let mut format = preset(Kind::Date, 0, false, "");
    format.push(Part::Text(" ".into()));
    format.parts.extend(preset(Kind::Time, 0, false, "").parts);
    format
}

/// The format of a length of time: hours, minutes and seconds, the hours counting past a day.
#[must_use]
pub fn duration_preset() -> Format {
    let mut format = preset(Kind::Time, 0, false, "");
    format.parts[0] = Part::Hours { long: false };
    format.elapsed = true;
    format
}

/// A number as a whole and a fraction of up to two digits, Excel's `# ??/??`.
#[must_use]
pub fn fraction_preset() -> Format {
    let mut format = Format::new(Kind::Number);
    format.push(Part::Fraction {
        min_int: Some(0),
        grouping: false,
        min_num: 2,
        min_den: 2,
        denominator: Denominator::UpTo(99),
    });
    format
}

/// The display text for a cell with no format of its own. A date prints as a date from its value
/// type alone (§4.3.3), in the ISO spelling the reader accepts back.
#[must_use]
pub fn general(
    value: &CellValue,
    kind: Option<crate::model::NumberKind>,
    null_date: i64,
) -> String {
    general_in(value, kind, null_date, None)
}

/// [`general`] in a document whose locale is `locale`: numbers take its decimal separator
/// ([`spell_number`]); dates and times stay ISO.
#[must_use]
pub(crate) fn general_in(
    value: &CellValue,
    kind: Option<crate::model::NumberKind>,
    null_date: i64,
    locale: Option<&Locale>,
) -> String {
    match (value, kind) {
        (CellValue::Number(n), Some(crate::model::NumberKind::Date)) => {
            let (y, m, d) = date::ymd(*n, null_date);
            let day = format!("{y:04}-{m:02}-{d:02}");
            // A Date with a fraction is a DateTime (§4.3.4); shown with a space rather than `T`.
            if n.fract() == 0.0 {
                day
            } else {
                format!("{day} {}", clock(date::seconds_of_day(*n)))
            }
        }
        // The clock, not the `xsd:duration` the file stores — `PT12H00M00S` is a
        // serialisation, not something to show a user. Past a day it goes on counting, or what
        // an editor shows would read back as another time.
        (CellValue::Number(n), Some(crate::model::NumberKind::Time)) => {
            let seconds = (n.abs() * 86_400.0).round() as i64;
            let sign = if *n < 0.0 && seconds > 0 { "-" } else { "" };
            format!("{sign}{}", clock(seconds))
        }
        (CellValue::Number(n), None) => spell_number(*n, locale),
        (CellValue::Text(s), _) => s.clone(),
        (CellValue::Bool(b), _) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        (CellValue::Empty, _) => String::new(),
    }
}

/// A number with no format, spelled in `locale`: [`format_number`]'s shortest round-trip spelling
/// with the locale's decimal separator, and no grouping. Both shown and put in front of somebody
/// editing it (`App::input_text`), so what is shown can be typed back.
#[must_use]
pub fn spell_number(n: f64, locale: Option<&Locale>) -> String {
    let plain = format_number(n);
    match locale::separators(locale).0 {
        '.' => plain,
        decimal => plain.replace('.', &decimal.to_string()),
    }
}

/// `09:15:00`, for a number of seconds that is not negative.
fn clock(seconds: i64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// The shorter spellings a shell tries, in order, when [`spell_number`]'s does not fit the column
/// (`doc/ods-format.md` §5.2, measured): one decimal fewer each time, rounded, then scientific
/// notation from five decimals down to none. When none fits, [`overflow`]'s hashes are drawn. Only
/// a number in the General format narrows; one whose format states its decimals shows `###`
/// instead ([`crate::Viewport::narrower`]).
#[must_use]
pub fn narrower(n: f64, locale: Option<&Locale>) -> Vec<String> {
    let decimal = locale::separators(locale).0;
    let spell = |text: String| match decimal {
        '.' => text,
        decimal => text.replace('.', &decimal.to_string()),
    };
    let mut out: Vec<String> = Vec::new();
    if !n.is_finite() || n == 0.0 {
        return out;
    }
    let mut push = |text: String| {
        if !out.contains(&text) {
            out.push(text);
        }
    };
    let full = crate::formula::value::format_number(n);
    if !full.contains('E') {
        let decimals = full
            .split_once('.')
            .map_or(0, |(_, fraction)| fraction.len());
        for keep in (0..decimals).rev() {
            let rounded = fixed(n, keep);
            // A small number rounded away to nothing is not a shorter spelling of it.
            if rounded
                .trim_start_matches('-')
                .bytes()
                .all(|b| b == b'0' || b == b'.')
            {
                break;
            }
            push(spell(trim_fraction(&rounded).to_owned()));
        }
    }
    for keep in (0..=5).rev() {
        let mut exponent = n.abs().log10().floor() as i32;
        let mut mantissa = fixed(n / 10f64.powi(exponent), keep);
        // `9.999996` at five decimals is `10.00000`, which is `1E+01` and not `10E+00`.
        if mantissa.trim_start_matches('-').starts_with("10") {
            exponent += 1;
            mantissa = fixed(n / 10f64.powi(exponent), keep);
        }
        let sign = if exponent < 0 { '-' } else { '+' };
        push(spell(format!(
            "{}E{sign}{:02}",
            trim_fraction(&mantissa),
            exponent.abs()
        )));
    }
    out
}

/// `n` with `decimals` decimals, rounded half away from zero at the fifteen digits a number stands
/// for: `1.005`, a little less in binary, is `1.01`, and no digit past the fifteenth is a leftover
/// of the conversion. A whole number below 2^53 is exact, as LibreOffice draws it
/// (`doc/ods-format.md` §5.2).
fn fixed(n: f64, decimals: usize) -> String {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        return format!("{n:.decimals$}");
    }
    let spelled = format!("{:.14e}", n.abs());
    let (mantissa, exponent) = spelled.split_once('e').unwrap_or((&spelled, "0"));
    let mut digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
    // How many of the digits stand before the place to round at: none, or fewer, for a number
    // smaller than that place.
    let places = exponent.parse::<i64>().unwrap_or(0) + 1 + decimals as i64;
    let keep = usize::try_from(places).unwrap_or(0);
    if places < 0 {
        digits.clear();
    }
    digits.resize(keep.max(digits.len()), b'0');
    let up = digits.get(keep).is_some_and(|&digit| digit >= b'5');
    digits.truncate(keep);
    if up {
        if let Some(at) = digits.iter().rposition(|&digit| digit != b'9') {
            digits[at] += 1;
            digits[at + 1..].fill(b'0');
        } else {
            digits.fill(b'0');
            digits.insert(0, b'1');
        }
    }
    let mut text: String = digits.into_iter().map(char::from).collect();
    if text.len() <= decimals {
        text.insert_str(0, &"0".repeat(decimals + 1 - text.len()));
    }
    if decimals > 0 {
        text.insert(text.len() - decimals, '.');
    }
    if n.is_sign_negative() {
        text.insert(0, '-');
    }
    text
}

/// A decimal's trailing zeros taken off, and its point with them when nothing is left after it.
fn trim_fraction(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

/// What a number that does not fit its column is drawn as, in every shell: as many `#` as the room
/// holds, never part of the number. A cut number is a different value (`2026-08-1`, `3,710.00`
/// without its currency); `###` is what LibreOffice and Excel draw. Text is not covered: a word
/// cut short is still the start of the right word.
///
/// `room` and `hash` (one `#`'s width in the cell's font) are in the shell's own unit. At least
/// one `#`, and bounded for a pathological width.
#[must_use]
pub fn overflow(room: f64, hash: f64) -> String {
    let count = if hash > 0.0 && room.is_finite() {
        (room / hash).floor().clamp(1.0, 256.0) as usize
    } else {
        1
    };
    "#".repeat(count)
}

/// Whether a cell's value is one [`overflow`] covers: a number, which includes every date, time,
/// percentage and currency, since the model holds all of them as one.
#[must_use]
pub fn is_number(value: &CellValue) -> bool {
    matches!(value, CellValue::Number(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPOCH: i64 = date::DEFAULT_NULL_DATE;

    /// A number past every calendar is still a number: rendering it computes no date to overflow.
    #[test]
    fn a_huge_number_renders_without_a_calendar() {
        let f = number(0, 0, true);
        assert_eq!(
            f.render(&CellValue::Number(1e20), EPOCH),
            "100,000,000,000,000,000,000"
        );
    }

    /// Scientific formats as LibreOffice draws them (`doc/ods-format.md` §5.2): each row a
    /// format's (decimals, min decimals, min integer digits, min exponent digits, interval,
    /// plus) and what it shows for each of [`SCIENTIFIC_VALUES`].
    #[test]
    fn a_scientific_format_shows_what_libreoffice_shows() {
        type Row = (
            (u8, u8, u8, u8, Option<u8>, Option<bool>),
            [&'static str; 9],
        );
        let rows: [Row; 7] = [
            (
                (2, 2, 1, 2, Some(1), Some(true)),
                [
                    "1.23E-05",
                    "1.23E+04",
                    "-1.23E+04",
                    "0.00E+00",
                    "1.00E+100",
                    "1.00E-100",
                    "5.00E-01",
                    "1.00E+01",
                    "1.00E-03",
                ],
            ),
            (
                (1, 1, 1, 1, Some(3), Some(true)),
                [
                    "12.3E-6",
                    "12.3E+3",
                    "-12.3E+3",
                    "0.0E+0",
                    "10.0E+99",
                    "100.0E-102",
                    "500.0E-3",
                    "10.0E+0",
                    "1.0E-3",
                ],
            ),
            (
                (2, 2, 1, 3, None, None),
                [
                    "1.23E-005",
                    "1.23E+004",
                    "-1.23E+004",
                    "0.00E+000",
                    "1.00E+100",
                    "1.00E-100",
                    "5.00E-001",
                    "1.00E+001",
                    "1.00E-003",
                ],
            ),
            (
                (2, 2, 1, 2, None, Some(false)),
                [
                    "1.23E-05",
                    "1.23E04",
                    "-1.23E04",
                    "0.00E00",
                    "1.00E100",
                    "1.00E-100",
                    "5.00E-01",
                    "1.00E01",
                    "1.00E-03",
                ],
            ),
            (
                (1, 1, 2, 1, None, None),
                [
                    "12.3E-6",
                    "01.2E+4",
                    "-01.2E+4",
                    "00.0E+0",
                    "01.0E+100",
                    "01.0E-100",
                    "50.0E-2",
                    "10.0E+0",
                    "10.0E-4",
                ],
            ),
            (
                (3, 1, 1, 2, None, None),
                [
                    "1.23E-05",
                    "1.235E+04",
                    "-1.235E+04",
                    "0.0E+00",
                    "1.0E+100",
                    "1.0E-100",
                    "5.0E-01",
                    "9.999E+00",
                    "1.0E-03",
                ],
            ),
            (
                (2, 2, 3, 2, Some(3), None),
                [
                    "012.30E-06",
                    "012.35E+03",
                    "-012.35E+03",
                    "000.00E+00",
                    "010.00E+99",
                    "100.00E-102",
                    "500.00E-03",
                    "010.00E+00",
                    "001.00E-03",
                ],
            ),
        ];
        for ((decimals, min_decimals, min_int, min_exp, interval, plus), shown) in rows {
            let mut f = Format::new(Kind::Number);
            f.push(Part::Scientific {
                decimals,
                min_decimals,
                min_int,
                min_exp,
                interval,
                plus,
            });
            let got: Vec<String> = SCIENTIFIC_VALUES
                .iter()
                .map(|n| f.render(&CellValue::Number(*n), EPOCH))
                .collect();
            assert_eq!(got, shown, "{:?}", f.parts);
        }
    }

    const SCIENTIFIC_VALUES: [f64; 9] = [
        0.000_012_3,
        12345.678,
        -12345.678,
        0.0,
        1e100,
        1e-100,
        0.5,
        9.999,
        0.000_999_999,
    ];

    #[test]
    fn a_number_is_rounded_at_the_place_asked_for() {
        for (n, decimals, text) in [
            (0.6, 0, "1"),
            (0.4, 0, "0"),
            (5.4, 0, "5"),
            (9.96, 1, "10.0"),
            (-0.25, 1, "-0.3"),
            (0.04, 1, "0.0"),
            (0.0, 2, "0.00"),
        ] {
            assert_eq!(fixed(n, decimals), text, "{n}");
        }
        let mut f = Format::new(Kind::Number);
        f.push(Part::Number {
            decimals: 1,
            min_decimals: 1,
            min_int: 1,
            grouping: false,
            display_factor: None,
            embedded: Vec::new(),
        });
        assert_eq!(f.render(&CellValue::Number(-0.0), EPOCH), "0.0");
    }

    /// The mantissa's decimal separator is the format's locale's; the `E` is every locale's.
    #[test]
    fn a_scientific_format_spells_its_decimals_in_its_locale() {
        let mut f = Format::new(Kind::Number).in_locale(Locale::parse("de-DE"));
        f.push(Part::Scientific {
            decimals: 2,
            min_decimals: 2,
            min_int: 1,
            min_exp: 2,
            interval: None,
            plus: None,
        });
        assert_eq!(f.render(&CellValue::Number(12345.678), EPOCH), "1,23E+04");
    }

    /// A negative number shown as zero has no minus: LibreOffice renders -0.3 under `0` as `0`,
    /// -0.04 under `0.0` as `0.0`, -0.3% as `0%` and -0.6 as `-1` (`doc/ods-format.md` §5.2).
    #[test]
    fn a_negative_number_shown_as_zero_has_no_minus() {
        let shown = |f: &Format, n: f64| f.render(&CellValue::Number(n), EPOCH);
        assert_eq!(shown(&number(0, 0, false), -0.3), "0");
        assert_eq!(shown(&number(1, 1, false), -0.04), "0.0");
        assert_eq!(shown(&number(0, 0, false), -0.6), "-1");
        let mut percent = number(0, 0, false);
        percent.kind = Kind::Percentage;
        percent.push(Part::Text("%".into()));
        assert_eq!(shown(&percent, -0.003), "0%");
    }

    fn number(decimals: u8, min_decimals: u8, grouping: bool) -> Format {
        let mut f = Format::new(Kind::Number);
        f.push(Part::Number {
            decimals,
            min_decimals,
            min_int: 1,
            grouping,
            embedded: Vec::new(),
            display_factor: None,
        });
        f
    }

    fn iso_date() -> Format {
        let mut f = Format::new(Kind::Date);
        f.push(Part::Year { long: true });
        f.push(Part::Text("-".into()));
        f.push(Part::Month {
            long: true,
            textual: false,
        });
        f.push(Part::Text("-".into()));
        f.push(Part::Day { long: true });
        f
    }

    fn render(f: &Format, n: f64) -> String {
        f.render(&CellValue::Number(n), EPOCH)
    }

    #[test]
    fn decimal_places_round_and_min_decimal_places_pad() {
        assert_eq!(render(&number(2, 2, false), 1.239), "1.24");
        assert_eq!(render(&number(2, 2, false), 3.0), "3.00");
        // Half away from zero, which is what a spreadsheet does — Rust's own formatter
        // would round this to 2.
        assert_eq!(render(&number(0, 0, false), 2.5), "3");
        // Two allowed, none required: the zeros come off but a real digit stays.
        assert_eq!(render(&number(2, 0, false), 3.0), "3");
        assert_eq!(render(&number(2, 0, false), 3.5), "3.5");
        assert_eq!(render(&number(0, 0, false), 3.7), "4");
    }

    #[test]
    fn grouping_starts_above_a_thousand_and_the_sign_stays_outside() {
        assert_eq!(render(&number(2, 2, true), 1_234_567.5), "1,234,567.50");
        assert_eq!(render(&number(0, 0, true), 1000.0), "1,000");
        assert_eq!(render(&number(0, 0, true), 999.0), "999");
        assert_eq!(render(&number(2, 2, true), -1234.5), "-1,234.50");
    }

    /// §5.2: the locale is on the style, and the same parts print differently under it.
    #[test]
    fn the_locale_swaps_the_decimal_and_grouping_characters() {
        let format = number(2, 2, true);
        assert_eq!(render(&format, 1234.5), "1,234.50");
        let german = format.clone().in_locale(Locale::parse("de-DE"));
        assert_eq!(render(&german, 1234.5), "1.234,50");
        assert_eq!(render(&german, -1234.5), "-1.234,50");
        // A locale the table does not know keeps the default separators rather than failing.
        assert_eq!(
            render(&format.in_locale(Locale::parse("zz")), 1234.5),
            "1,234.50"
        );
    }

    #[test]
    fn a_percentage_style_shows_the_value_times_a_hundred() {
        let mut f = Format::new(Kind::Percentage);
        f.push(Part::Number {
            decimals: 1,
            min_decimals: 1,
            min_int: 1,
            grouping: false,
            embedded: Vec::new(),
            display_factor: None,
        });
        f.push(Part::Text("%".into()));
        assert_eq!(render(&f, 0.075), "7.5%");
    }

    #[test]
    fn a_date_style_walks_the_calendar_not_the_serial() {
        let serial = date::serial(1983, 1, 31, EPOCH).unwrap();
        assert_eq!(render(&iso_date(), serial), "1983-01-31");
        // The epoch itself, and the 1900 non-leap-year that an off-by-one lands on.
        assert_eq!(render(&iso_date(), 0.0), "1899-12-30");
        assert_eq!(
            render(&iso_date(), date::serial(1900, 3, 1, EPOCH).unwrap()),
            "1900-03-01"
        );
    }

    #[test]
    fn textual_months_and_weekdays_come_from_the_calendar() {
        let mut f = Format::new(Kind::Date);
        f.push(Part::DayOfWeek { long: false });
        f.push(Part::Text(", ".into()));
        f.push(Part::Month {
            long: true,
            textual: true,
        });
        f.push(Part::Text(" ".into()));
        f.push(Part::Day { long: false });
        // 2026-08-16 is a Sunday.
        assert_eq!(
            render(&f, date::serial(2026, 8, 16, EPOCH).unwrap()),
            "Sun, August 16"
        );
    }

    /// Every day of a week by its own name — 2026-08-16 to 2026-08-22 run Sunday to Saturday.
    #[test]
    fn each_day_of_a_week_has_its_own_name() {
        let mut f = Format::new(Kind::Date);
        f.push(Part::DayOfWeek { long: true });
        let names: Vec<String> = (16..=22)
            .map(|day| render(&f, date::serial(2026, 8, day, EPOCH).unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                "Sunday",
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday"
            ]
        );
    }

    #[test]
    fn am_pm_makes_the_hours_a_twelve_hour_clock() {
        let mut f = Format::new(Kind::Time);
        f.push(Part::Hours { long: false });
        f.push(Part::Text(":".into()));
        f.push(Part::Minutes { long: true });
        f.push(Part::Text(" ".into()));
        f.push(Part::AmPm);
        assert_eq!(render(&f, 0.5), "12:00 PM");
        assert_eq!(render(&f, 0.0), "12:00 AM");
        assert_eq!(render(&f, 13.0 / 24.0), "1:00 PM");
    }

    #[test]
    fn seconds_keep_the_fraction_the_style_asks_for() {
        let mut f = Format::new(Kind::Time);
        f.push(Part::Seconds {
            long: true,
            decimals: 1,
        });
        assert_eq!(render(&f, (35.0 * 60.0 + 31.25) / 86_400.0), "31.2");
    }

    /// §5.1's two-branch format: the base style is the negative one, with its own literal minus,
    /// and a `style:map` switches to the plain one otherwise. A renderer that also supplied the
    /// sign would print `--19.99`.
    #[test]
    fn a_style_map_picks_the_branch_and_the_branch_spells_its_own_sign() {
        let plain = number(2, 2, false);
        let mut negative = Format::new(Kind::Number);
        negative.push(Part::Text("-".into()));
        negative.push(Part::Number {
            decimals: 2,
            min_decimals: 2,
            min_int: 1,
            grouping: false,
            embedded: Vec::new(),
            display_factor: None,
        });
        negative.maps.push(Map {
            op: Op::Ge,
            value: "0".into(),
            format: plain,
        });

        assert_eq!(render(&negative, -19.99), "-19.99");
        assert_eq!(render(&negative, 19.99), "19.99");
        assert_eq!(render(&negative, 0.0), "0.00");
        // Reached directly, without a map, the negative branch still must not double its
        // sign — a document may name it on a cell.
        let mut bare = Format::new(Kind::Number);
        bare.push(Part::Text("-".into()));
        bare.push(Part::Number {
            decimals: 0,
            min_decimals: 0,
            min_int: 1,
            grouping: false,
            embedded: Vec::new(),
            display_factor: None,
        });
        assert_eq!(render(&bare, -5.0), "-5");
    }

    /// The three-branch shape: the base is the zero style and both other branches are reached
    /// through maps, so the negative branch's brackets are all the sign there is. LibreOffice's
    /// conversion of `xlsx/tests/data/corpus/numfmt/sections.xlsx`, rendered to CSV
    /// (`doc/ods-format.md` §5.2); a renderer that signed it would print `-(1,234.50)`.
    #[test]
    fn a_negative_branch_supplies_no_sign_of_its_own() {
        let mut bracketed = Format::new(Kind::Number);
        bracketed.push(Part::Text("(".into()));
        bracketed.push(Part::Number {
            decimals: 2,
            min_decimals: 2,
            min_int: 1,
            grouping: true,
            embedded: Vec::new(),
            display_factor: None,
        });
        bracketed.push(Part::Text(")".into()));

        let mut zero = Format::new(Kind::Number);
        zero.push(Part::Text("—".into()));
        zero.maps.push(Map {
            op: Op::Gt,
            value: "0".into(),
            format: number(2, 2, true),
        });
        zero.maps.push(Map {
            op: Op::Lt,
            value: "0".into(),
            format: bracketed,
        });

        assert_eq!(render(&zero, 1234.5), "1,234.50");
        assert_eq!(render(&zero, -1234.5), "(1,234.50)");
        assert_eq!(render(&zero, 0.0), "—");
    }

    /// A branch whose condition is not about the sign keeps it:
    /// `[<50][Red]0;[>500][Blue]0;[Green]0` shows −50 as `-50`.
    #[test]
    fn a_branch_reached_by_any_other_condition_keeps_its_sign() {
        let mut format = number(0, 0, false);
        format.maps.push(Map {
            op: Op::Lt,
            value: "50".into(),
            format: number(0, 0, false),
        });
        assert_eq!(render(&format, -50.0), "-50");
        // And the style itself, reached because no condition held, does not sign: it is the
        // branch its own maps left over.
        assert_eq!(render(&format, 500.0), "500");
    }

    #[test]
    fn a_condition_parses_only_the_shapes_it_can_evaluate() {
        assert_eq!(
            parse_condition("value()>=0"),
            Some((Op::Ge, "0".to_owned()))
        );
        // Two-character operators must win over their first character.
        assert_eq!(
            parse_condition("value()<>0"),
            Some((Op::Ne, "0".to_owned()))
        );
        assert_eq!(
            parse_condition("value()<-1.5"),
            Some((Op::Lt, "-1.5".to_owned()))
        );
        assert_eq!(parse_condition("cellcontent()>0"), None);
        assert_eq!(parse_condition("value()"), None);
    }

    #[test]
    fn a_value_the_style_cannot_take_falls_back_to_its_own_spelling() {
        assert_eq!(
            iso_date().render(&CellValue::Text("#N/A".into()), EPOCH),
            "#N/A"
        );
        assert_eq!(iso_date().render(&CellValue::Empty, EPOCH), "");
    }

    #[test]
    fn without_a_format_a_date_still_prints_as_a_date() {
        use crate::model::NumberKind;
        let serial = date::serial(2026, 8, 16, EPOCH).unwrap();
        assert_eq!(
            general(&CellValue::Number(serial), Some(NumberKind::Date), EPOCH),
            "2026-08-16"
        );
        assert_eq!(
            general(&CellValue::Number(0.75), Some(NumberKind::Time), EPOCH),
            "18:00:00"
        );
        assert_eq!(general(&CellValue::Number(1.5), None, EPOCH), "1.5");
    }

    #[test]
    fn a_currency_is_written_where_it_is_read() {
        let shown = |symbol: &str, n: f64| {
            preset(Kind::Currency, 2, true, symbol).render(&CellValue::Number(n), 0)
        };
        assert_eq!(shown("€", 1234.5), "1,234.50\u{a0}€");
        assert_eq!(shown("$", 1234.5), "$1,234.50");
        assert_eq!(
            shown("$", -1234.5),
            "-$1,234.50",
            "the sign before the symbol"
        );
        assert_eq!(shown("£", 0.5), "£0.50");
        assert_eq!(shown("CHF", 10.0), "10.00\u{a0}CHF");
        assert!(symbol_leads("$") && symbol_leads("£") && !symbol_leads("€"));
        assert_eq!(currency_named("USD"), Some("$"));
        assert_eq!(currency_named("euro"), Some("€"));
        assert_eq!(currency_named("£"), Some("£"));
        assert_eq!(currency_named("chf"), Some("CHF"));
        assert_eq!(currency_named("jpy"), Some("¥"));
        assert_eq!(currency_named("franc"), None);
        for (symbol, name) in CURRENCIES {
            assert_eq!(currency_named(symbol), Some(symbol), "{name}");
        }
        assert!(CURRENCIES[3..].is_sorted_by_key(|(_, name)| name.to_lowercase()));
        assert_eq!(CURRENCIES[0].0, DEFAULT_CURRENCY);
        // A dollar written after the amount is still one of ours.
        let mut old = preset(Kind::Currency, 2, true, "$");
        let number = old.parts[1].clone();
        old.parts = trailing_currency(number, "$");
        assert!(old.is_preset());
    }

    #[test]
    fn a_number_that_does_not_fit_is_hashes_as_wide_as_the_room() {
        assert_eq!(overflow(9.0, 1.0), "#########");
        // `number:embedded-text`, by LibreOffice's own renderings (`doc/ods-format.md` §5.2).
        let embedded = |min_int: u8, decimals: u8, grouping: bool, at: &[(i32, &str)]| {
            let mut f = Format::new(Kind::Number);
            f.push(Part::Number {
                decimals,
                min_decimals: decimals,
                min_int,
                grouping,
                embedded: at
                    .iter()
                    .map(|(position, text)| Embedded {
                        position: *position,
                        text: (*text).to_owned(),
                    })
                    .collect(),
                display_factor: None,
            });
            f
        };
        let shows = |f: Format, n: f64| f.render(&CellValue::Number(n), EPOCH);
        let big = 1_234_567_890.0;
        assert_eq!(
            shows(embedded(1, 0, false, &[(0, "A")]), big),
            "1234567890A"
        );
        assert_eq!(
            shows(embedded(1, 0, true, &[(0, "X")]), 1_234_567.0),
            "1,234,567X",
            "after the whole digits, the grouping stays"
        );
        assert_eq!(
            shows(embedded(1, 0, true, &[(9, "X")]), 1_234_567.0),
            "X1234567"
        );
        assert_eq!(
            shows(embedded(1, 0, false, &[(1, "B")]), big),
            "123456789B0"
        );
        assert_eq!(
            shows(embedded(1, 0, false, &[(3, "C"), (6, "D")]), big),
            "1234D567C890"
        );
        assert_eq!(
            shows(embedded(10, 0, false, &[(4, "-"), (7, ") ")]), big),
            "123) 456-7890"
        );
        assert_eq!(
            shows(embedded(1, 4, false, &[(-2, "E")]), 1.2345),
            "1.2E345"
        );
        assert_eq!(
            shows(embedded(1, 0, false, &[(12, "F")]), big),
            "F1234567890"
        );
        assert_eq!(shows(embedded(1, 0, true, &[(3, "G")]), big), "1234567G890");
        assert_eq!(
            narrower(154.719066107646, None)[..3],
            ["154.71906610765", "154.7190661076", "154.719066108"]
        );
        let all = narrower(154.719066107646, None);
        assert!(all.contains(&"154.719".to_owned()) && all.contains(&"155".to_owned()));
        assert_eq!(all.last().map(String::as_str), Some("2E+02"));
        assert_eq!(
            narrower(123_456_789_012.0, None),
            [
                "1.23457E+11",
                "1.2346E+11",
                "1.235E+11",
                "1.23E+11",
                "1.2E+11",
                "1E+11"
            ]
        );
        let small = narrower(0.000123456, None);
        assert_eq!(
            small[..5],
            ["0.00012346", "0.0001235", "0.000123", "0.00012", "0.0001"]
        );
        assert!(
            !small.contains(&"0".to_owned()),
            "never rounded away to nothing"
        );
        assert_eq!(narrower(-4.56789123, None)[3], "-4.5679");
        let de = crate::locale::Locale::new("de", "DE");
        assert_eq!(narrower(1.25, Some(&de))[0], "1,3");
        assert!(narrower(0.0, None).is_empty() && narrower(5.0, None)[0] == "5E+00");
        assert_eq!(overflow(50.0, 7.0), "#######", "whole hashes only");
        assert_eq!(overflow(3.0, 7.0), "#", "never nothing");
        assert_eq!(overflow(1e9, 1.0).len(), 256, "never unbounded");
        assert_eq!(overflow(10.0, 0.0), "#", "a font that measured nothing");
        assert!(is_number(&CellValue::Number(45000.0)));
        assert!(!is_number(&CellValue::Text("3,710.00".into())));
    }
}
