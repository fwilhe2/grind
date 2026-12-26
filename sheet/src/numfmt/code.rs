// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A number format **code** — `#,##0.00;[Red]-#,##0.00;"—";@`, the language Excel's files and
//! LibreOffice's own dialog spell a format in — read into a [`Format`]'s parts. Nothing stores a
//! code: the import translates each workbook format once, and `TEXT` reads its argument.
//!
//! One reading of the code answers two questions, so they cannot disagree: **is this a date, a
//! time or neither** ([`classify`]) and **what does a value display** ([`of_code`]).
//!
//! **What cannot be spelled is named** ([`Unspellable`]), never approximated. A fraction
//! with no place in the format refuses the whole of it, since `3.75` shown as `4` misstates it; a
//! lost fill character or colour is named and the rest kept. [`Unspellable::refuses`] is that line.
//!
//! The shapes are ECMA-376 §18.8.31's, the one written definition of the language; how they meet
//! ODF's parts is measured against the oracle in `doc/xlsx-format.md` §3.

use grind_core::tr_later;
use std::collections::BTreeSet;

use super::{Denominator, Format, Kind, Map, Op, Part};
use crate::model::NumberKind;

/// A piece of an Excel format this model cannot express — not one this filter has not got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unspellable {
    /// A fraction ODF's `number:fraction` has no place for: in a percentage or a currency, after
    /// text that splits it, or over more than four digits.
    Fraction,
    /// An exponent beside grouping or a trailing comma.
    Scientific,
    /// `h:[mm]`, `yyyy [h]` — an elapsed count that is not a time's first unit, or beside a date.
    Elapsed,
    /// Four trailing `,` or more: a thousand per comma, past what `number:display-factor`'s
    /// field holds.
    Scaling,
    /// A `General` section beside others: the model has no "as many digits as it takes" part,
    /// and guessing a decimal count would round a value the file shows in full.
    General,
    /// A currency whose symbol is the *reader's* locale and appears nowhere in the format — a
    /// workbook's built-in currency formats. Putting a `$` on it would put dollars on euros.
    LocaleCurrency,
    /// A format known only by a number nothing documents, or one that means a date in one
    /// language and a time in another (`doc/xlsx-format.md` §3.1).
    UnknownBuiltin,
    /// A section with no branch left for it — a condition past the two-plus-default shape, or a
    /// fifth section.
    Section,
    /// `[Color N]` — an entry of the workbook's palette, which the oracle resolves against a
    /// table of its own rather than the palette (`doc/xlsx-format.md` §3.7). The eight named
    /// colours are carried, as the branch's `Format::color`.
    Colour,
    /// `*-` — the fill character that repeats to the width of the column.
    FillCharacter,
    /// `_)` — a blank as wide as the character after it, which is how Excel lines a bracketed
    /// negative up under a positive one.
    BlankWidth,
    /// `?` as a digit placeholder: a blank-padded digit, where `#` simply drops it.
    BlankDigit,
    /// `mmmmm`, the one-letter month. The oracle loses this one too, rendering `Mar`.
    NarrowMonth,
    /// `A/P`, the one-letter meridiem marker. `number:am-pm` has one spelling.
    NarrowAmPm,
    /// `[$€-407]`'s LCID: which decimal and grouping characters to use. The symbol comes through;
    /// the locale does not, since a `Format`'s locale is the document's and no LCID table has been
    /// measured.
    Locale,
}

impl Unspellable {
    /// Whether losing this piece would **misstate the number**, and so costs the cell its
    /// whole format rather than one part of it.
    #[must_use]
    pub fn refuses(self) -> bool {
        matches!(
            self,
            Unspellable::Fraction
                | Unspellable::Scientific
                | Unspellable::Elapsed
                | Unspellable::Scaling
                | Unspellable::General
                | Unspellable::LocaleCurrency
                | Unspellable::UnknownBuiltin
        )
    }

    /// A plain-English name, for a report a person reads.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Unspellable::Fraction => tr_later!("fraction format"),
            Unspellable::Scientific => tr_later!("scientific format"),
            Unspellable::Elapsed => tr_later!("elapsed-time format"),
            Unspellable::Scaling => tr_later!("thousands display factor"),
            Unspellable::General => tr_later!("a General section beside others"),
            Unspellable::LocaleCurrency => {
                tr_later!("built-in currency format (a locale's own symbol)")
            }
            Unspellable::UnknownBuiltin => tr_later!("undocumented built-in format id"),
            Unspellable::Section => tr_later!("number-format section"),
            Unspellable::Colour => tr_later!("number-format palette colour ([Color N])"),
            Unspellable::FillCharacter => tr_later!("fill character"),
            Unspellable::BlankWidth => tr_later!("blank-width padding"),
            Unspellable::BlankDigit => tr_later!("blank-padded digit"),
            Unspellable::NarrowMonth => tr_later!("one-letter month"),
            Unspellable::NarrowAmPm => tr_later!("one-letter AM/PM marker"),
            Unspellable::Locale => tr_later!("number-format locale"),
        }
    }
}

/// What one Excel format becomes.
#[derive(Clone, Debug, Default)]
pub struct Translation {
    /// The format to put on a cell, or `None` when there is none to put — `General`, or a
    /// code carrying a piece [`Unspellable::refuses`].
    pub format: Option<Format>,
    /// Whether this format makes a number a date or a time — answered for a refused code too, so
    /// an elapsed-time cell is still a time though nothing formats it.
    pub kind: Option<NumberKind>,
    /// Everything about the code that did not come through, by class — sorted and each
    /// class named once, however many pieces of the code fell in it.
    pub lost: Vec<Unspellable>,
}

impl Translation {
    /// No format, for the reasons in `lost`; still a date or a time when `kind` says so.
    #[must_use]
    pub fn refused(kind: Option<NumberKind>, lost: Vec<Unspellable>) -> Self {
        Translation {
            format: None,
            kind,
            lost,
        }
    }
}

/// What a custom format code means, for the value reader (§18.8.31). Only the first section is
/// read, the one a positive number is shown in.
///
/// - any `y` or `d`, or an `m` that is a month → a **date**. `e` is not counted: in a code it is
///   an exponent before it is an era year.
/// - otherwise any `h`, `s`, an `m` that is minutes, an elapsed bracket or `AM/PM` → a **time**.
/// - otherwise, a number.
///
/// Which `m` is which is positional: `m` and `mm` are minutes when the nearest token before is an
/// hour or the nearest after is a second (`h:mm`, `mm:ss`), a month everywhere else, and `mmm` and
/// longer are always months (`doc/xlsx-format.md` §3.2; `numfmt/datetime-codes.xlsx` has one cell
/// per spelling). Case-insensitive, as Excel reads them.
#[must_use]
pub fn classify(code: &str) -> Option<NumberKind> {
    let first = sections(code).into_iter().next().unwrap_or_default();
    section(&first).kind()
}

/// One Excel format code, translated.
pub fn of_code(code: &str) -> Translation {
    if code.trim().is_empty() || code.trim().eq_ignore_ascii_case("general") {
        return Translation::default();
    }
    let mut parsed: Vec<Section> = sections(code).iter().map(|s| section(s)).collect();
    let kind = parsed.first().and_then(Section::kind);
    let mut lost: BTreeSet<Unspellable> = parsed.iter().flat_map(|s| s.lost.clone()).collect();
    if parsed.len() > 4 {
        parsed.truncate(4);
        lost.insert(Unspellable::Section);
    }
    if lost.iter().copied().any(Unspellable::refuses) {
        return Translation::refused(kind, lost.into_iter().collect());
    }
    let format = assemble(&parsed, &mut lost);
    Translation {
        format,
        kind,
        lost: lost.into_iter().collect(),
    }
}

/// The sections of a code, as ODF's one style plus its `style:map` branches — the shape
/// LibreOffice writes for the same workbook, measured (`doc/xlsx-format.md` §3.4). The style is
/// always the fallback section and every other is a map, which is what §16.3's first-match-wins
/// means:
///
/// | sections | the style | the maps |
/// |---|---|---|
/// | `pos` | `pos` | — |
/// | `pos;neg` | `neg` | `value()>=0` → `pos` |
/// | `pos;neg;zero` | `zero` | `value()>0` → `pos`, `value()<0` → `neg` |
/// | `pos;neg;zero;text` | `text` | the three above, plus `value()=0` → `zero` |
/// | any with `[>=100]`-style conditions | the last section carrying none | each conditioned section, in order |
fn assemble(parsed: &[Section], lost: &mut BTreeSet<Unspellable>) -> Option<Format> {
    if parsed.is_empty() {
        return None;
    }
    let conditioned = parsed.iter().any(|s| s.cond.is_some());
    let (base, maps): (usize, Vec<(Op, String, usize)>) = if conditioned {
        // The fallback is the last section with no condition of its own; a code where every
        // section carries one has no fallback to be, and the last one stands in for it.
        let base = parsed
            .iter()
            .rposition(|s| s.cond.is_none())
            .unwrap_or(parsed.len() - 1);
        let maps = parsed
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != base && s.cond.is_some())
            .map(|(i, s)| {
                let (op, value) = s.cond.clone().expect("filtered");
                (op, value, i)
            })
            .collect();
        // A section that is neither the fallback nor a condition has nothing to be reached by.
        if parsed
            .iter()
            .enumerate()
            .any(|(i, s)| i != base && s.cond.is_none())
        {
            lost.insert(Unspellable::Section);
        }
        (base, maps)
    } else {
        match parsed.len() {
            1 => (0, Vec::new()),
            2 => (1, vec![(Op::Ge, "0".to_owned(), 0)]),
            3 => (
                2,
                vec![(Op::Gt, "0".to_owned(), 0), (Op::Lt, "0".to_owned(), 1)],
            ),
            _ => (
                3,
                vec![
                    (Op::Gt, "0".to_owned(), 0),
                    (Op::Lt, "0".to_owned(), 1),
                    (Op::Eq, "0".to_owned(), 2),
                ],
            ),
        }
    };
    let mut format = parsed[base].format();
    format.maps = maps
        .into_iter()
        .map(|(op, value, i)| Map {
            op,
            value,
            format: parsed[i].format(),
        })
        .collect();
    Some(format)
}

/// One section of a code, parsed.
#[derive(Debug, Default)]
struct Section {
    /// `[>=100]` — the condition this section applies under, where it states one.
    cond: Option<(Op, String)>,
    parts: Vec<Part>,
    date: bool,
    time: bool,
    percent: bool,
    currency: bool,
    text: bool,
    /// `[h]` before any other unit: the time is counted rather than read off a clock.
    elapsed: bool,
    /// `[Red]` — the colour this section draws its value in, as `#rrggbb`.
    color: Option<String>,
    lost: BTreeSet<Unspellable>,
    /// Whether the section's number has had its decimal point yet — what decides whether text
    /// after it, before more placeholders, sits among the whole digits or the decimals.
    point: bool,
}

impl Section {
    /// Whether this section makes a number a date or a time.
    fn kind(&self) -> Option<NumberKind> {
        match (self.date, self.time) {
            (true, _) => Some(NumberKind::Date),
            (false, true) => Some(NumberKind::Time),
            (false, false) => None,
        }
    }

    /// The family this section belongs to. A date wins over a time because a value carrying
    /// both is a point in time (§4.3.4), and `%` wins over a currency symbol because it is
    /// the one that changes the *value* the parts see.
    fn family(&self) -> Kind {
        match self {
            _ if self.date => Kind::Date,
            _ if self.time => Kind::Time,
            _ if self.percent => Kind::Percentage,
            _ if self.currency => Kind::Currency,
            _ if self.text => Kind::Text,
            _ => Kind::Number,
        }
    }

    fn format(&self) -> Format {
        let mut format = Format::new(self.family());
        format.parts.clone_from(&self.parts);
        format.color.clone_from(&self.color);
        format.elapsed = self.elapsed;
        format
    }
}

/// A date or time token of a format code, with everything between them — separators, digits,
/// literals — already gone, so "the token before" is a question about this list.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Year,
    /// A run of `m`, and its length: the one letter whose meaning depends on its neighbours.
    M(usize),
    Day,
    Hour,
    Second,
    /// `[h]`, `[mm]`, `[ss]` — an elapsed count, which is a duration however it is spelled.
    Elapsed,
    /// `AM/PM` or `A/P`, consumed whole so that their `M` and `P` are not read as tokens.
    AmPm,
}

/// Whether the `m` run at `index` is **minutes** rather than a month: the positional rule,
/// in one place, so `classify` and the part builder cannot read it two ways.
fn minutes(tokens: &[Token], index: usize, len: usize) -> bool {
    len <= 2
        && (matches!(
            tokens.get(index.wrapping_sub(1)),
            Some(Token::Hour | Token::Elapsed)
        ) || matches!(tokens.get(index + 1), Some(Token::Second)))
}

/// Split a code into its sections at top-level `;`, leaving quoted text, escapes and
/// bracketed modifiers alone.
fn sections(code: &str) -> Vec<String> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = vec![String::new()];
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ';' => {
                out.push(String::new());
                i += 1;
            }
            '"' | '[' => {
                let (_, end) = enclosed(&chars, i, if c == '[' { ']' } else { c });
                out.last_mut().expect("never empty").extend(&chars[i..end]);
                i = end;
            }
            '\\' | '_' | '*' => {
                out.last_mut()
                    .expect("never empty")
                    .extend(&chars[i..(i + 2).min(chars.len())]);
                i += 2;
            }
            _ => {
                out.last_mut().expect("never empty").push(c);
                i += 1;
            }
        }
    }
    out
}

/// What stands between the opening mark at `open` and the next `close`, or the end, and the index
/// past it.
fn enclosed(chars: &[char], open: usize, close: char) -> (String, usize) {
    let inner: String = chars[open + 1..]
        .iter()
        .take_while(|&&c| c != close)
        .collect();
    let end = (open + inner.chars().count() + 2).min(chars.len());
    (inner, end)
}

/// Parse one section into parts, the family it belongs to, and what it lost.
fn section(code: &str) -> Section {
    let chars: Vec<char> = code.chars().collect();
    let mut out = Section::default();
    let mut literal = String::new();
    let mut tokens: Vec<Token> = Vec::new();
    // Where each `m` run landed: (index in `parts`, index in `tokens`, how many `m`).
    let mut months: Vec<(usize, usize, usize)> = Vec::new();
    let mut i = 0;

    macro_rules! flush {
        () => {
            if !literal.is_empty() {
                out.parts.push(Part::Text(std::mem::take(&mut literal)));
            }
        };
    }

    while i < chars.len() {
        let c = chars[i];
        let lower = c.to_ascii_lowercase();
        match lower {
            '"' => {
                let (quoted, end) = enclosed(&chars, i, '"');
                literal.push_str(&quoted);
                i = end;
            }
            '\\' => {
                if let Some(&next) = chars.get(i + 1) {
                    literal.push(next);
                }
                i += 2;
            }
            // `_x` is a blank as wide as `x`, `*x` fills the column with `x`. Both are about
            // where the ink sits rather than what it says, and neither has a `Part`.
            '_' | '*' => {
                out.lost.insert(match lower {
                    '_' => Unspellable::BlankWidth,
                    _ => Unspellable::FillCharacter,
                });
                i += 2;
            }
            '[' => {
                let (inner, end) = enclosed(&chars, i, ']');
                i = end;
                bracket(&inner, &mut out, &mut literal, &mut tokens);
                seconds_decimals(&chars, &mut i, &mut out);
            }
            '%' => {
                out.percent = true;
                literal.push('%');
                i += 1;
            }
            '@' => {
                flush!();
                out.text = true;
                out.parts.push(Part::Content);
                i += 1;
            }
            '#' | '0' | '?' => {
                flush!();
                i = match fraction(&chars, i) {
                    Some((part, end)) if !out.date && !out.time => {
                        out.parts.push(part);
                        end
                    }
                    _ => number(&chars, i, &mut out),
                };
            }
            // `.00`: a number with no digit asked for before its point.
            '.' if matches!(chars.get(i + 1), Some('#' | '0' | '?'))
                && !out.parts.iter().any(|p| matches!(p, Part::Number { .. })) =>
            {
                flush!();
                i = number(&chars, i, &mut out);
            }
            'y' | 'd' | 'h' | 's' | 'm' => {
                let len = run(&chars, i, lower);
                flush!();
                letters(
                    lower,
                    len,
                    &chars,
                    &mut i,
                    &mut out,
                    &mut tokens,
                    &mut months,
                );
            }
            'a' => {
                let rest: String = chars[i..]
                    .iter()
                    .take(5)
                    .collect::<String>()
                    .to_ascii_lowercase();
                let eaten = match () {
                    () if rest.starts_with("am/pm") => 5,
                    () if rest.starts_with("a/p") => {
                        out.lost.insert(Unspellable::NarrowAmPm);
                        3
                    }
                    () => 0,
                };
                if eaten == 0 {
                    literal.push(c);
                } else {
                    flush!();
                    out.time = true;
                    tokens.push(Token::AmPm);
                    out.parts.push(Part::AmPm);
                }
                i += eaten.max(1);
            }
            'g' if chars[i..]
                .iter()
                .take(7)
                .collect::<String>()
                .eq_ignore_ascii_case("general") =>
            {
                out.lost.insert(Unspellable::General);
                i += 7;
            }
            _ => {
                literal.push(c);
                i += 1;
            }
        }
    }
    flush!();

    // The `m` runs, decided now that their neighbours are known.
    for (part, token, len) in months {
        if minutes(&tokens, token, len) {
            out.time = true;
            out.parts[part] = Part::Minutes { long: len >= 2 };
        } else {
            out.date = true;
        }
    }
    // ODF counts past a day in a time style only.
    if out.elapsed && out.date {
        out.lost.insert(Unspellable::Elapsed);
    }
    let fractions = |p: &Part| matches!(p, Part::Fraction { .. });
    if out.parts.iter().any(fractions)
        && (out.percent
            || out.parts.iter().filter(|p| draws_digits(p)).count() > 1
            || out.family() != Kind::Number)
    {
        out.lost.insert(Unspellable::Fraction);
    }
    out
}

fn draws_digits(part: &Part) -> bool {
    matches!(
        part,
        Part::Number { .. } | Part::Scientific { .. } | Part::Fraction { .. }
    )
}

/// `# ?/?`, `?/?`, `#,##0 ??/16` starting at `from`, and the index past it. A `0` in the fraction
/// is read as `?`: the digits are the same, and only a whole number differs, blank rather than
/// `0/1` (`doc/ods-format.md` §5.2).
fn fraction(chars: &[char], from: usize) -> Option<(Part, usize)> {
    let digit = |c: &char| matches!(c, '#' | '0' | '?');
    let placeholders = |at: usize| chars[at..].iter().take_while(|c| digit(c)).count();
    // How many digits a run of placeholders keeps blank when it has none.
    let kept = |at: usize, len: usize| {
        chars[at..at + len]
            .iter()
            .filter(|c| **c != '#')
            .count()
            .min(MOST_DIGITS) as u8
    };
    let end_of_first = from
        + chars[from..]
            .iter()
            .take_while(|c| digit(c) || **c == ',')
            .count();
    let first = &chars[from..end_of_first];
    let (whole, num) = match (first.contains(&','), chars.get(end_of_first)) {
        (false, Some('/')) => (None, from),
        (_, Some(' ')) if first.last() != Some(&',') => (Some(first), end_of_first + 1),
        _ => return None,
    };
    let num_len = placeholders(num);
    let slash = num + num_len;
    if num_len == 0 || chars.get(slash) != Some(&'/') {
        return None;
    }
    let den = slash + 1;
    let written: String = chars[den..]
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let fixed = written.parse::<u32>().ok().filter(|n| *n > 0);
    let (denominator, min_den, end) = if let Some(fixed) = fixed {
        (Denominator::Fixed(fixed), 0, den + written.len())
    } else {
        let len = placeholders(den);
        if !(1..=MOST_DIGITS).contains(&len) {
            return None;
        }
        let most = 10_u32.pow(len as u32) - 1;
        (Denominator::UpTo(most), kept(den, len), den + len)
    };
    let part = Part::Fraction {
        min_int: whole.map(|w| w.iter().filter(|c| **c == '0').count().min(255) as u8),
        grouping: whole.is_some_and(|w| w.contains(&',')),
        min_num: kept(num, num_len),
        min_den,
        denominator,
    };
    Some((part, end))
}

/// The most digits a denominator is searched for in.
const MOST_DIGITS: usize = 4;

/// `.000` after a seconds token: the point and the zeros are that part's precision.
fn seconds_decimals(chars: &[char], i: &mut usize, out: &mut Section) {
    if let Some(Part::Seconds { decimals, .. }) = out.parts.last_mut()
        && chars.get(*i) == Some(&'.')
        && chars.get(*i + 1) == Some(&'0')
    {
        *decimals = u8::try_from(run(chars, *i + 1, '0')).unwrap_or(u8::MAX);
        *i += 1 + usize::from(*decimals);
    }
}

/// How long the run of `letter` starting at `i` is.
fn run(chars: &[char], i: usize, letter: char) -> usize {
    chars[i..]
        .iter()
        .take_while(|c| c.to_ascii_lowercase() == letter)
        .count()
}

/// One `[…]` modifier: a currency tag, an elapsed-time token, a condition, or a colour.
fn bracket(inner: &str, out: &mut Section, literal: &mut String, tokens: &mut Vec<Token>) {
    let lower = inner.to_ascii_lowercase();
    if let Some(tag) = inner.strip_prefix('$') {
        // `[$€-407]`: the symbol, then the LCID that says how to punctuate it.
        let (symbol, locale) = match tag.split_once('-') {
            Some((symbol, locale)) => (symbol, Some(locale)),
            None => (tag, None),
        };
        if locale.is_some_and(|l| !l.is_empty()) {
            out.lost.insert(Unspellable::Locale);
        }
        if !symbol.is_empty() {
            if !literal.is_empty() {
                out.parts.push(Part::Text(std::mem::take(literal)));
            }
            out.currency = true;
            out.parts.push(Part::Currency(symbol.to_owned()));
        }
        return;
    }
    if !lower.is_empty() && lower.chars().all(|c| matches!(c, 'h' | 'm' | 's')) {
        // The unit that counts is the first, and one unit: `h:[mm]` has no spelling in ODF.
        let unit = lower.chars().next().expect("not empty");
        if tokens.iter().any(|t| *t != Token::AmPm)
            || lower.len() > 2
            || lower.chars().any(|c| c != unit)
        {
            out.lost.insert(Unspellable::Elapsed);
        }
        if !literal.is_empty() {
            out.parts.push(Part::Text(std::mem::take(literal)));
        }
        let long = lower.len() == 2;
        out.parts.push(match unit {
            'h' => Part::Hours { long },
            'm' => Part::Minutes { long },
            _ => Part::Seconds { long, decimals: 0 },
        });
        out.time = true;
        out.elapsed = true;
        tokens.push(Token::Elapsed);
        return;
    }
    if let Some((op, value)) = condition(&lower) {
        out.cond = Some((op, value));
        return;
    }
    match colour(&lower) {
        Some(hex) => out.color = Some(hex.to_owned()),
        None if lower.starts_with("color") => {
            out.lost.insert(Unspellable::Colour);
        }
        None => {}
    }
}

/// `[>=100]` as the `style:condition` it becomes. The operators are the same six.
fn condition(inner: &str) -> Option<(Op, String)> {
    let (text, op) = Op::SPELLINGS
        .iter()
        .find(|(text, _)| inner.starts_with(text))?;
    let value = inner[text.len()..].trim();
    value.parse::<f64>().ok()?;
    Some((*op, value.to_owned()))
}

/// The eight colour names §18.8.31 allows, as the colours the oracle draws them in
/// (`doc/xlsx-format.md` §3.7, measured). `[Color N]` is not one: it names an entry of the
/// workbook's palette, which the oracle resolves against its own table instead, and is counted.
fn colour(inner: &str) -> Option<&'static str> {
    Some(match inner {
        "black" => "#000000",
        "blue" => "#0000ff",
        "cyan" => "#00ffff",
        "green" => "#00ff00",
        "magenta" => "#ff00ff",
        "red" => "#ff0000",
        "white" => "#ffffff",
        "yellow" => "#ffff00",
        _ => return None,
    })
}

/// A run of digit placeholders — `#`, `0`, `?`, grouping commas and the decimal point — as one
/// `Part::Number`, and the index past it. `min_int` counts the `0`s before the point, `decimals`
/// every placeholder after it, `min_decimals` the `0`s among those, so `#.###` shows 3.7 as `3.7`
/// and `0.000` as `3.700`.
fn number(chars: &[char], from: usize, out: &mut Section) -> usize {
    let mut i = from;
    let (mut min_int, mut decimals, mut min_decimals) = (0u8, 0u8, 0u8);
    let (mut point, mut grouping) = (false, false);
    let mut whole = 0u8;
    let mut trailing_commas = 0u32;
    while i < chars.len() {
        match chars[i] {
            c @ ('#' | '0' | '?') => {
                if c == '?' {
                    out.lost.insert(Unspellable::BlankDigit);
                }
                // A comma that turned out to have placeholders after it was grouping, not a
                // scaling factor.
                if trailing_commas > 0 {
                    grouping = true;
                    trailing_commas = 0;
                }
                match point {
                    true => {
                        decimals = decimals.saturating_add(1);
                        if c == '0' {
                            min_decimals = min_decimals.saturating_add(1);
                        }
                    }
                    false if c == '0' => {
                        min_int = min_int.saturating_add(1);
                        whole = whole.saturating_add(1);
                    }
                    false => whole = whole.saturating_add(1),
                }
                i += 1;
            }
            // Never first: a run starts at a digit, or at a point before one.
            ',' => {
                trailing_commas += 1;
                i += 1;
            }
            '.' if !point => {
                point = true;
                i += 1;
            }
            _ => break,
        }
    }
    // A comma with no placeholder after it divides by a thousand (`number:display-factor`),
    // past what a factor holds refused.
    let display_factor = match trailing_commas {
        0 => None,
        n => 1000_u32.checked_pow(n),
    };
    if trailing_commas > 0 && display_factor.is_none() {
        out.lost.insert(Unspellable::Scaling);
    }
    // An exponent makes the run a mantissa: `0.00E+00`, or `##0.0E+0` whose exponent moves in
    // threes, one step per placeholder before the point (`doc/ods-format.md` §5.2). Grouping or
    // a factor beside one is a shape LibreOffice does not draw consistently.
    let next = chars.get(i).map(char::to_ascii_lowercase);
    if next == Some('e') && matches!(chars.get(i + 1), Some('+' | '-')) {
        let plus = chars.get(i + 1) == Some(&'+');
        let exponent = chars[i + 2..]
            .iter()
            .take_while(|c| matches!(c, '0' | '#'))
            .count();
        match u8::try_from(exponent) {
            Ok(min_exp @ 1..) if !grouping && display_factor.is_none() => {
                out.point = point;
                out.parts.push(Part::Scientific {
                    decimals,
                    min_decimals,
                    min_int,
                    min_exp,
                    interval: Some(whole.max(1)),
                    plus: Some(plus),
                });
                return i + 2 + exponent;
            }
            _ => {
                out.lost.insert(Unspellable::Scientific);
            }
        }
    }
    if next == Some('/') {
        out.lost.insert(Unspellable::Fraction);
    }
    // Excel's section has **one** number: a run of placeholders after an earlier one, with only
    // literal text between them, is more of the same number, and the text is set among its
    // digits — `#,##0.000" "###" "###` is 6,543,210.123 456 78, `000-00-0000` one nine-digit
    // number (`doc/xlsx-format.md` §3.8). ODF spells that `number:embedded-text`.
    let earlier = out
        .parts
        .iter()
        .rposition(|part| matches!(part, Part::Number { .. }))
        .filter(|at| {
            !out.date
                && !out.time
                && out.parts[at + 1..]
                    .iter()
                    .all(|part| matches!(part, Part::Text(_)))
        });
    let Some(at) = earlier else {
        out.point = point;
        out.parts.push(Part::Number {
            decimals,
            min_decimals,
            min_int,
            grouping,
            embedded: Vec::new(),
            display_factor,
        });
        return i;
    };
    let between: String = out
        .parts
        .drain(at + 1..)
        .map(|part| match part {
            Part::Text(text) => text,
            _ => String::new(),
        })
        .collect();
    let had_point = out.point;
    if let Some(Part::Number {
        decimals: d,
        min_decimals: md,
        min_int: mi,
        grouping: g,
        embedded,
        ..
    }) = out.parts.get_mut(at)
    {
        *g |= grouping;
        if had_point {
            embedded.push(super::Embedded {
                position: -i32::from(*d) - 1,
                text: between,
            });
            let more = whole.saturating_add(decimals);
            if min_int + min_decimals > 0 {
                *md = d.saturating_add(min_int + min_decimals);
            }
            *d = d.saturating_add(more);
        } else {
            for e in embedded.iter_mut().filter(|e| e.position >= 0) {
                e.position += i32::from(whole);
            }
            embedded.push(super::Embedded {
                position: i32::from(whole),
                text: between,
            });
            // A `0` already seen forces every digit to its right as well.
            *mi = match *mi {
                0 => min_int,
                zeros => zeros.saturating_add(whole),
            };
            (*d, *md) = (decimals, min_decimals);
            out.point = point;
        }
    }
    i
}

/// One run of `y`, `m`, `d`, `h` or `s`, as the part and the token it is.
///
/// The lengths are §18.8.31's and the parts LibreOffice's, measured from its conversion of
/// `numfmt/datetime-codes.xlsx` (`doc/xlsx-format.md` §3.5): `ddd` is a weekday rather than a
/// long day, `mmm` a month's name rather than a wide number, and a `.0` after a seconds run
/// belongs to the seconds rather than being a literal point.
fn letters(
    letter: char,
    len: usize,
    chars: &[char],
    i: &mut usize,
    out: &mut Section,
    tokens: &mut Vec<Token>,
    months: &mut Vec<(usize, usize, usize)>,
) {
    *i += len;
    match letter {
        'y' => {
            out.date = true;
            tokens.push(Token::Year);
            out.parts.push(Part::Year { long: len >= 3 });
        }
        'd' => {
            out.date = true;
            tokens.push(Token::Day);
            out.parts.push(match len {
                1 => Part::Day { long: false },
                2 => Part::Day { long: true },
                3 => Part::DayOfWeek { long: false },
                _ => Part::DayOfWeek { long: true },
            });
        }
        'h' => {
            out.time = true;
            tokens.push(Token::Hour);
            out.parts.push(Part::Hours { long: len >= 2 });
        }
        's' => {
            out.time = true;
            tokens.push(Token::Second);
            out.parts.push(Part::Seconds {
                long: len >= 2,
                decimals: 0,
            });
            seconds_decimals(chars, i, out);
        }
        // A month, provisionally: whether this run is minutes instead is a question about the
        // tokens on either side of it, and the one after it has not been read yet.
        _ => {
            if len >= 5 {
                out.lost.insert(Unspellable::NarrowMonth);
            }
            months.push((out.parts.len(), tokens.len(), len));
            tokens.push(Token::M(len));
            out.parts.push(Part::Month {
                // `mmmmm` is the month's *initial*, which `number:month` has no spelling for;
                // the oracle loses it the same way, rendering the short name.
                long: len == 2 || len == 4,
                textual: len >= 3,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::formula::date::DEFAULT_NULL_DATE as EPOCH;
    use crate::model::CellValue;

    /// What a code displays for a number — the whole point of the translation, checked the
    /// way a person would check it.
    fn shows(code: &str, value: f64) -> String {
        of_code(code)
            .format
            .unwrap_or_else(|| panic!("{code} has a format"))
            .render(&CellValue::Number(value), EPOCH)
    }

    fn lost(code: &str) -> Vec<Unspellable> {
        of_code(code).lost
    }

    /// `doc/xlsx-format.md` §3.8: a section has one number, and a literal between two runs of
    /// placeholders is set among its digits — what LibreOffice shows for these.
    #[test]
    fn text_between_placeholders_is_set_among_one_numbers_digits() {
        assert_eq!(
            shows("#,##0.000\" \"###\" \"###", 6_543_210.123_456_78),
            "6,543,210.123 456 78"
        );
        assert_eq!(shows("000-00-0000", 123_456_789.0), "123-45-6789");
        assert_eq!(shows("000-00-0000", 1234.0), "000-00-1234");
        assert_eq!(shows("(###) ###-####", 5_551_234_567.0), "(555) 123-4567");
        assert_eq!(
            shows("0.00 \"kg\"", 2.5),
            "2.50 kg",
            "text after the number stays text"
        );
    }

    #[test]
    fn a_code_is_a_date_when_it_has_a_year_or_a_day() {
        assert_eq!(classify("yyyy-mm-dd"), Some(NumberKind::Date));
        assert_eq!(classify("yyyy-mm-dd hh:mm:ss"), Some(NumberKind::Date));
        assert_eq!(classify("DD.MM.YYYY"), Some(NumberKind::Date));
        assert_eq!(classify("mmm-yy"), Some(NumberKind::Date));
    }

    #[test]
    fn a_code_is_a_time_when_it_only_has_a_clock() {
        assert_eq!(classify("hh:mm:ss"), Some(NumberKind::Time));
        assert_eq!(classify("[h]:mm:ss"), Some(NumberKind::Time));
        assert_eq!(classify("[mm]:ss"), Some(NumberKind::Time));
        assert_eq!(classify("h AM/PM"), Some(NumberKind::Time));
        assert_eq!(classify("h:mm A/P"), Some(NumberKind::Time));
        assert_eq!(
            classify("mm:ss.0"),
            Some(NumberKind::Time),
            "minutes, before a second"
        );
        assert_eq!(
            classify("h:mm"),
            Some(NumberKind::Time),
            "minutes, after an hour"
        );
        assert_eq!(
            classify("[h]:mm"),
            Some(NumberKind::Time),
            "after an elapsed hour"
        );
    }

    /// The positional rule, over `numfmt/datetime-codes.xlsx`'s own spellings: an `m` with no
    /// hour before it and no second after it is a month, at any length.
    #[test]
    fn an_m_on_its_own_is_a_month() {
        for code in [
            "m",
            "mm",
            "mmm",
            "mmmm",
            "mmmmm",
            "[$-409]mmmm\\ d\\,\\ yyyy",
        ] {
            assert_eq!(classify(code), Some(NumberKind::Date), "{code}");
        }
        // German letters for day and year are not tokens, so what is left is a lone `MM`.
        assert_eq!(classify("[$-407]TT.MM.JJJJ"), Some(NumberKind::Date));
        // A month, however long, is never minutes — even after an hour.
        assert_eq!(classify("h mmm"), Some(NumberKind::Date));
    }

    #[test]
    fn literals_and_modifiers_are_not_tokens() {
        assert_eq!(classify("General"), None);
        assert_eq!(classify("0.00"), None);
        assert_eq!(classify("#,##0.00;[Red]-#,##0.00"), None);
        assert_eq!(classify("0.00E+00"), None, "an exponent, not an era");
        assert_eq!(classify(r#""days: "0"#), None, "a quoted d is a letter");
        assert_eq!(classify(r"0\d"), None, "an escaped d is a letter");
        assert_eq!(classify("[$€-407] #,##0.00"), None, "a currency bracket");
        assert_eq!(
            classify("_(* #,##0_);_(* (#,##0)"),
            None,
            "widths and fills"
        );
        assert_eq!(classify("@"), None);
    }

    #[test]
    fn only_the_first_section_decides() {
        assert_eq!(classify(r#"0;"d""#), None);
        assert_eq!(classify("yyyy;0"), Some(NumberKind::Date));
    }

    /// `numfmt/custom-numeric.xlsx`'s own claims, cell by cell.
    #[test]
    fn the_digit_placeholders_are_what_they_say() {
        assert_eq!(shows("0", 3.7), "4", "rounded for display, not changed");
        assert_eq!(shows("0.000", 3.7), "3.700", "trailing zeros are forced");
        assert_eq!(
            shows("#.###", 3.7),
            "3.7",
            "`#` drops a digit that is not there"
        );
        assert_eq!(shows("#,##0", 1_234_567.0), "1,234,567");
        assert_eq!(shows("000000", 42.0), "000042");
        assert_eq!(shows("0%", 0.1234), "12%");
        assert_eq!(shows("0.00%", 0.1234), "12.34%");
        assert_eq!(shows(r"\$0.00", 5.0), "$5.00", "an escaped literal");
        assert_eq!(shows(r#""total: "0"#, 5.0), "total: 5", "a quoted one");
        // A number under a text format shows its own plain spelling, which is what the
        // oracle renders for a cell formatted `@` and what `Part::Content` now says.
        assert_eq!(shows(r#""<"@">""#, 0.0), "<0>", "literals around the text");
        assert_eq!(shows("@", -1234.5), "-1234.5", "its own sign, once");
    }

    /// The text placeholder renders the *string* a cell holds, which is the one case where a
    /// number format is not about a number.
    #[test]
    fn the_text_section_shows_the_string() {
        let format = of_code(r#""<"@">""#).format.expect("a format");
        assert_eq!(format.kind, Kind::Text);
        assert_eq!(
            format.render(&CellValue::Text("x".into()), EPOCH),
            "<x>",
            "literals around the text placeholder"
        );
    }

    /// `numfmt/sections.xlsx`, which is the fixture the map shape comes from.
    #[test]
    fn sections_become_a_style_and_its_branches() {
        assert_eq!(shows("0.00", 1234.5), "1234.50");
        assert_eq!(
            shows("0.00", -1234.5),
            "-1234.50",
            "the renderer's own sign"
        );
        assert_eq!(shows("0.00", 0.0), "0.00");

        assert_eq!(shows("0.00;(0.00)", 1234.5), "1234.50");
        assert_eq!(
            shows("0.00;(0.00)", -1234.5),
            "(1234.50)",
            "the negative section spells its own sign, brackets and all"
        );

        let three = r#"#,##0.00;[Red](#,##0.00);"—""#;
        assert_eq!(shows(three, 1234.5), "1,234.50");
        assert_eq!(shows(three, -1234.5), "(1,234.50)");
        assert_eq!(shows(three, 0.0), "—");
        assert!(lost(three).is_empty(), "the red is carried");
        let red = of_code(three).format.expect("a format");
        assert_eq!(
            red.color_of(&CellValue::Number(-1.0)),
            Some("#ff0000"),
            "on the negative branch only"
        );
        assert_eq!(red.color_of(&CellValue::Number(1.0)), None);
        assert_eq!(lost("[Color10]0"), [Unspellable::Colour]);

        let four = r#"#,##0.00;[Red](#,##0.00);"—";[Blue]@"#;
        assert_eq!(shows(four, 0.0), "—");
        let format = of_code(four).format.expect("a format");
        assert_eq!(format.kind, Kind::Text, "the fourth section is the style");
        assert_eq!(
            format.render(&CellValue::Text("text".into()), EPOCH),
            "text"
        );

        // Empty sections hide what they cover, which is a format with no parts at all.
        assert_eq!(shows("0.0;;", 0.0), "");
        assert_eq!(shows("0.0;;", 1.25), "1.3");
    }

    /// `numfmt/conditions.xlsx`. The plan expected to lose these; `style:map` turns out to
    /// spell them exactly, because §16.3's condition is the same six operators.
    #[test]
    fn a_condition_becomes_the_map_it_already_is() {
        assert_eq!(shows("[>=100]#,##0;0.00", 50.0), "50.00");
        assert_eq!(shows("[>=100]#,##0;0.00", 500.0), "500");
        // A style carrying maps spells its own sign, so the fallback shows −50 unsigned, as the
        // oracle renders its own conversion (`doc/xlsx-format.md` §3.4). Excel signs it; ODF's
        // renderers do not.
        assert_eq!(shows("[>=100]#,##0;0.00", -50.0), "50.00");
        assert!(lost("[>=100]#,##0;0.00").is_empty(), "nothing is lost");

        let two = r#"[>=100]"big";[<=-100]"small";0.00"#;
        assert_eq!(shows(two, 500.0), "big");
        assert_eq!(shows(two, -500.0), "small");
        assert_eq!(shows(two, 50.0), "50.00");

        // A `General` section has no spelling, so the cell keeps its plain display.
        let general = r#"[=0]"zero";General"#;
        assert!(of_code(general).format.is_none());
        assert_eq!(lost(general), [Unspellable::General]);
    }

    /// `numfmt/datetime-codes.xlsx`, one claim per spelling, against the serial that fixture
    /// uses: 2024-03-17 18:05:59.
    #[test]
    fn the_date_and_time_pieces() {
        let when = 45_368.0 + (18.0 * 3600.0 + 5.0 * 60.0 + 59.0) / 86_400.0;
        for (code, want) in [
            ("yyyy", "2024"),
            ("yy", "24"),
            ("m", "3"),
            ("mm", "03"),
            ("mmm", "Mar"),
            ("mmmm", "March"),
            ("d", "17"),
            ("dd", "17"),
            ("ddd", "Sun"),
            ("dddd", "Sunday"),
            ("yyyy-mm-dd", "2024-03-17"),
            ("h", "18"),
            ("hh", "18"),
            ("h:mm", "18:05"),
            ("mm:ss", "05:59"),
            ("h:mm:ss", "18:05:59"),
            ("h:mm AM/PM", "6:05 PM"),
            ("ss.0", "59.0"),
            ("ss.000", "59.000"),
            ("yyyy-mm-dd hh:mm:ss", "2024-03-17 18:05:59"),
        ] {
            assert_eq!(shows(code, when), want, "{code}");
        }
    }

    /// A currency tag gives the symbol a `Part` of its own; a quoted one is a literal, which
    /// renders the same and says less.
    #[test]
    fn a_currency_tag_carries_its_symbol_and_loses_its_locale() {
        assert_eq!(shows(r##""$"#,##0.00"##, 1234.5), "$1,234.50");
        assert_eq!(shows("[$$-409]#,##0.00", 1234.5), "$1,234.50");
        assert_eq!(shows("[$€-407]#,##0.00", 1234.5), "€1,234.50");
        assert_eq!(shows(r"#,##0.00\ [$€-407]", 1234.5), "1,234.50 €");
        assert_eq!(shows(r"[$CHF-807]\ #,##0.00", 1234.5), "CHF 1,234.50");
        assert_eq!(
            of_code("[$€-407]#,##0.00").format.expect("a format").kind,
            Kind::Currency
        );
        assert_eq!(lost("[$€-407]#,##0.00"), [Unspellable::Locale]);
    }

    /// The classes that cost a cell its whole format, because carrying half of one would
    /// misstate the number it shows.
    #[test]
    fn what_cannot_be_spelled_is_refused_whole() {
        for (code, class) in [
            ("# ?/?%", Unspellable::Fraction),
            ("[$€]# ?/?", Unspellable::Fraction),
            ("0 # ?/?", Unspellable::Fraction),
            ("# ?????/?????", Unspellable::Fraction),
            ("#,##0.00E+00", Unspellable::Scientific),
            ("h:[mm]", Unspellable::Elapsed),
            ("[hhh]:mm", Unspellable::Elapsed),
            ("[hm]", Unspellable::Elapsed),
            ("yyyy-mm-dd [h]:mm", Unspellable::Elapsed),
        ] {
            let got = of_code(code);
            assert!(got.format.is_none(), "{code} keeps a format");
            assert!(got.lost.contains(&class), "{code}: {:?}", got.lost);
            assert!(class.refuses());
        }
        // And the kind survives the refusal: an elapsed-time cell is still a time.
        assert_eq!(of_code("h:[mm]").kind, Some(NumberKind::Time));
    }

    /// Excel's bracketed units, as LibreOffice shows them (`doc/ods-format.md` §5.2).
    #[test]
    fn a_bracketed_unit_counts_the_whole_time() {
        let values = [1.5625, 0.5, 0.0, -0.25, 2.999_999_9, 0.012_345_67];
        for (code, shown) in [
            (
                "[h]:mm",
                ["37:30", "12:00", "0:00", "-6:00", "72:00", "0:17"],
            ),
            (
                "[hh]:mm",
                ["37:30", "12:00", "00:00", "-06:00", "72:00", "00:17"],
            ),
            (
                "[h]:mm:ss",
                [
                    "37:30:00", "12:00:00", "0:00:00", "-6:00:00", "72:00:00", "0:17:47",
                ],
            ),
            (
                "[mm]:ss",
                ["2250:00", "720:00", "00:00", "-360:00", "4320:00", "17:47"],
            ),
            ("[m]", ["2250", "720", "0", "-360", "4320", "17"]),
            (
                "[ss]",
                ["135000", "43200", "00", "-21600", "259200", "1067"],
            ),
            (
                "[h]:mm:ss.00",
                [
                    "37:30:00.00",
                    "12:00:00.00",
                    "0:00:00.00",
                    "-6:00:00.00",
                    "71:59:59.99",
                    "0:17:46.67",
                ],
            ),
            (
                "[s].00",
                [
                    "135000.00",
                    "43200.00",
                    "0.00",
                    "-21600.00",
                    "259199.99",
                    "1066.67",
                ],
            ),
            (
                "[h]:mm AM/PM",
                [
                    "25:30 PM", "12:00 PM", "12:00 AM", "-6:00 AM", "60:00 PM", "12:17 AM",
                ],
            ),
            (
                "[h]:mm;-[h]:mm",
                ["37:30", "12:00", "0:00", "-6:00", "72:00", "0:17"],
            ),
            (
                "[h]\"h\" mm\"m\"",
                [
                    "37h 30m", "12h 00m", "0h 00m", "-6h 00m", "72h 00m", "0h 17m",
                ],
            ),
        ] {
            assert_eq!(values.map(|v| shows(code, v)), shown, "{code}");
            assert_eq!(lost(code), [], "{code}");
        }
    }

    /// Excel's fractions, as LibreOffice shows them (`doc/ods-format.md` §5.2), `_` standing for
    /// a blank as wide as a digit.
    #[test]
    fn a_fraction_is_the_nearest_one_its_digits_allow() {
        let values = [
            0.5,
            3.75,
            std::f64::consts::PI,
            -0.5,
            0.0,
            0.001,
            12.0625,
            0.99999,
        ];
        for (code, shown) in [
            (
                "# ?/?",
                [
                    " 1/2", "3 3/4", "3 1/7", "- 1/2", "0 _ _", "0 _ _", "12 1/9", "1 _ _",
                ],
            ),
            (
                "# ??/??",
                [
                    " _1/2_", "3 _3/4_", "3 14/99", "- _1/2_", "0 __ __", "0 __ __", "12 _1/16",
                    "1 __ __",
                ],
            ),
            (
                "# ???/???",
                [
                    " __1/2__",
                    "3 __3/4__",
                    "3 _16/113",
                    "- __1/2__",
                    "0 ___ ___",
                    " __1/999",
                    "12 __1/16_",
                    "1 ___ ___",
                ],
            ),
            (
                "?/?",
                ["1/2", "15/4", "22/7", "-1/2", "0/1", "0/1", "109/9", "1/1"],
            ),
            (
                "# #/#",
                ["1/2", "3 3/4", "3 1/7", "-1/2", "0", "0", "12 1/9", "1"],
            ),
            (
                "# ?/8",
                [
                    " 4/8", "3 6/8", "3 1/8", "- 4/8", "0 _ ", "0 _ ", "12 _ ", "1 _ ",
                ],
            ),
            (
                "# ??/16",
                [
                    " _8/16", "3 12/16", "3 _2/16", "- _8/16", "0 __ ", "0 __ ", "12 _1/16",
                    "1 __ ",
                ],
            ),
            (
                "0/8",
                ["4/8", "30/8", "25/8", "-4/8", "0/8", "0/8", "96/8", "8/8"],
            ),
            (
                "#,##0 ?/?",
                [
                    "0 1/2", "3 3/4", "3 1/7", "-0 1/2", "0 _ _", "0 _ _", "12 1/9", "1 _ _",
                ],
            ),
            (
                "# ?/? \"in\"",
                [
                    " 1/2 in",
                    "3 3/4 in",
                    "3 1/7 in",
                    "- 1/2 in",
                    "0 _ _ in",
                    "0 _ _ in",
                    "12 1/9 in",
                    "1 _ _ in",
                ],
            ),
        ] {
            let got = values.map(|v| shows(code, v).replace(super::super::BLANK, "_"));
            assert_eq!(got, shown, "{code}");
            assert_eq!(lost(code), [], "{code}");
        }
        assert_eq!(shows("#,##0 ?/?", 1234.5), "1,234 1/2");
        assert_eq!(shows("# ???/???", -0.001), "- \u{2007}\u{2007}1/999");
        assert_eq!(shows("# ?/?;(# ?/?)", -0.25), "( 1/4)");
        assert_eq!(shows("# ?/2", 0.75), " 1/2", "a half goes down");
    }

    /// Two runs of placeholders with no slash are one number.
    #[test]
    fn placeholders_with_no_slash_after_them_are_no_fraction() {
        assert_eq!(shows("# ##", 1234.0), "12 34");
    }

    /// An exponent makes the run a scientific part, its interval the placeholders before the
    /// point, as LibreOffice converts `0.00E+00` and `##0.0E+0` (`doc/ods-format.md` §5.2).
    #[test]
    fn an_exponent_is_scientific() {
        assert_eq!(shows("0.00E+00", 0.000_012_3), "1.23E-05");
        assert_eq!(shows("0.00E+00", 12345.678), "1.23E+04");
        assert_eq!(shows("##0.0E+0", 0.000_012_3), "12.3E-6");
        assert_eq!(shows("0.00E-00", 12345.678), "1.23E04");
        assert_eq!(shows(r#"0.0E+00" m""#, 1500.0), "1.5E+03 m");
        assert_eq!(lost("0.00E+00"), []);
    }

    /// A trailing comma divides what is shown by a thousand, one thousand per comma — a table
    /// of figures in thousands (`number:display-factor`, `doc/xlsx-format.md` §3.6).
    #[test]
    fn a_trailing_comma_shows_thousands() {
        assert_eq!(shows("#,##0,", 26_232_074.646), "26,232");
        assert_eq!(shows(r#"#,##0,," M""#, 1_234_567_890.0), "1,235 M");
        assert_eq!(shows("0.0,", 1_250.0), "1.3");
        assert_eq!(lost("#,##0,"), []);
        assert_eq!(
            shows("#,##0", 1_250.0),
            "1,250",
            "a comma among digits only groups"
        );
    }

    /// The classes that cost a piece and not the format.
    #[test]
    fn a_cosmetic_loss_keeps_the_format() {
        assert_eq!(shows("*-0", 5.0), "5");
        assert_eq!(lost("*-0"), [Unspellable::FillCharacter]);
        assert_eq!(shows("0.00_);(0.00)", 5.0), "5.00");
        assert_eq!(shows("0.00_);(0.00)", -5.0), "(5.00)");
        assert_eq!(lost("0.00_);(0.00)"), [Unspellable::BlankWidth]);
        assert_eq!(shows("mmmmm", 45_368.0), "Mar", "the oracle loses this too");
        assert_eq!(lost("mmmmm"), [Unspellable::NarrowMonth]);
        assert_eq!(shows("h:mm A/P", 0.75), "6:00 PM");
        assert_eq!(lost("h:mm A/P"), [Unspellable::NarrowAmPm]);
    }

    /// Every class is either a refusal or an approximation, and says which.
    #[test]
    fn every_class_has_a_label_and_a_severity() {
        for class in [
            Unspellable::Fraction,
            Unspellable::Scientific,
            Unspellable::Elapsed,
            Unspellable::Scaling,
            Unspellable::General,
            Unspellable::LocaleCurrency,
            Unspellable::UnknownBuiltin,
            Unspellable::Section,
            Unspellable::Colour,
            Unspellable::FillCharacter,
            Unspellable::BlankWidth,
            Unspellable::BlankDigit,
            Unspellable::NarrowMonth,
            Unspellable::NarrowAmPm,
            Unspellable::Locale,
        ] {
            assert!(!class.label().is_empty(), "{class:?} has no label");
        }
    }

    #[test]
    fn a_code_that_says_nothing_is_no_format_and_no_loss() {
        for code in ["", "   ", "General", "GENERAL"] {
            let got = of_code(code);
            assert!(got.format.is_none(), "{code}");
            assert!(got.lost.is_empty(), "{code}");
        }
    }
}
