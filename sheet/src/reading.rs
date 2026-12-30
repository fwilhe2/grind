// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! How a typed number is read: in the document's own spelling first, then, where that cannot be
//! meant, the other one, with a [`Reading`] whenever the answer might surprise
//! (`doc/ods-format.md` §5.2).
//!
//! * The document's spelling wins wherever it reads: `1,5` and `1.234,5` in German.
//! * The other spelling is read where the document's cannot be meant — `1.5`, `3.14159`, `1,234.5`
//!   in German, `1,5` and `1.234,5` in English — as [`Reading::Other`].
//! * One separator with exactly three digits after it (`1.234`, `1,234`) is a thousand one way and
//!   a little over one the other. It is read the document's way, as [`Reading::Ambiguous`].
//!
//! A date that could be two days, a year of two digits (`day`) and a whole number with more digits
//! than a number keeps are said the same way.
//!
//! A leading `'` keeps text as text, by the typing rule (`App::enter`), ahead of this.

use crate::csv;
use crate::locale::{self, Locale};
use crate::numfmt;
use grind_core::tr;

/// An entry read in a way the person typing it should be told about.
#[derive(Clone, Debug, PartialEq)]
pub enum Reading {
    /// Read with the separators the document does not use, since its own could not mean it.
    Other { typed: String, value: f64 },
    /// One separator and three digits: read the document's way, though the other way would be a
    /// thousand times different.
    Ambiguous { typed: String, value: f64 },
    /// A date that could be two days, both in ISO 8601: read as `iso`, the document's way.
    Day {
        typed: String,
        month_first: bool,
        iso: String,
        other: String,
    },
    /// A date with a year of two digits, which stays text, and what it is with four.
    ShortYear { typed: String, iso: String },
    /// A date that stays text, since the dates pasted beside it are written both ways.
    BothOrders { typed: String },
    /// A whole number no number holds exactly, which stays text, and the one it would become.
    TooLong { typed: String, value: f64 },
}

/// Another reading of what was typed, for a button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub label: &'static str,
    /// What to type into the cell for it.
    pub input: String,
}

impl Reading {
    /// The entry the person may have meant, where the cell holds text instead.
    #[must_use]
    pub fn offer(&self) -> Option<Offer> {
        Some(match self {
            Reading::ShortYear { iso, .. } => Offer {
                label: tr!("Make It a Date"),
                input: iso.clone(),
            },
            Reading::TooLong { value, .. } => Offer {
                label: tr!("Make It a Number"),
                input: digits(*value),
            },
            _ => return None,
        })
    }

    /// The sentence every shell shows after the entry.
    #[must_use]
    pub fn sentence(&self, locale: Option<&Locale>) -> String {
        let (decimal, group) = locale::separators(locale);
        let decimal_name = locale::separator_name(decimal);
        match self {
            Reading::Day {
                typed,
                month_first: true,
                iso,
                other,
            } => tr!(
                "Read {typed} as {shown}: in this document the month comes first. For the other day, type {instead}.",
                typed = typed,
                shown = iso,
                instead = other
            ),
            Reading::Day {
                typed, iso, other, ..
            } => tr!(
                "Read {typed} as {shown}: in this document the day comes first. For the other day, type {instead}.",
                typed = typed,
                shown = iso,
                instead = other
            ),
            Reading::ShortYear { typed, iso } => tr!(
                "{typed} stays text, since its year has two digits. For the date, type {instead}.",
                typed = typed,
                instead = iso
            ),
            Reading::BothOrders { typed } => tr!(
                "{typed} stays text: some dates in this column have the day first and some the month. Write them like 2026-12-30.",
                typed = typed
            ),
            Reading::TooLong { typed, value } => tr!(
                "{typed} stays text, which keeps every digit. As a number it would be {shown}.",
                typed = typed,
                shown = digits(*value)
            ),
            Reading::Other { typed, value } => tr!(
                "Read {typed} as {shown}: this document writes decimals with a {sign}. Type '{typed} to keep it as text.",
                typed = typed,
                shown = numfmt::spell_number(*value, locale),
                sign = decimal_name
            ),
            Reading::Ambiguous { typed, value } => {
                let shown = numfmt::spell_number(*value, locale);
                if typed.contains(decimal) {
                    tr!(
                        "Read {typed} as {shown}, a decimal: this document writes decimals with a {sign}. For a thousand and more, type {instead}.",
                        typed = typed,
                        shown = shown,
                        sign = decimal_name,
                        instead = typed.replace(decimal, "")
                    )
                } else {
                    tr!(
                        "Read {typed} as {shown}: in this document a {sign} groups thousands. For a decimal, type {instead}.",
                        typed = typed,
                        shown = shown,
                        sign = locale::separator_name(group),
                        instead = typed.replace(group, &decimal.to_string())
                    )
                }
            }
        }
    }
}

/// `input` as a number, and what is worth saying about how it was read; `None` when it is not one.
/// `strict` reads only the document's own spelling, for a value nobody typed (a CSV field, spelled
/// the ISO way).
pub(crate) fn read(
    input: &str,
    locale: Option<&Locale>,
    strict: bool,
) -> Option<(f64, Option<Reading>)> {
    let plain = |n: f64| Some((n, None));
    // With no locale, a typed number is Rust's own reading.
    if locale.is_none()
        && let Ok(n) = input.parse::<f64>()
    {
        return plain(n);
    }
    let (decimal, group) = locale::separators(locale);
    if let Some(n) = csv::number(input, decimal, group).and_then(|iso| iso.parse().ok()) {
        let note = (!strict && ambiguous(input)).then(|| Reading::Ambiguous {
            typed: input.to_owned(),
            value: n,
        });
        return Some((n, note));
    }
    // Without a separator the locale could mean otherwise (`007`, `1e5`), a number is still a
    // number.
    if !input.contains(['.', ',', ' ', '\u{a0}', '\u{202f}']) {
        return input.parse().ok().map(|n| (n, None));
    }
    if strict {
        return None;
    }
    // The other spelling: the point and the comma swapped, whatever the document groups with.
    let other = match decimal {
        ',' => '.',
        '.' => ',',
        _ => return None,
    };
    let n: f64 = csv::number(input, other, decimal)?.parse().ok()?;
    Some((
        n,
        Some(Reading::Other {
            typed: input.to_owned(),
            value: n,
        }),
    ))
}

/// What to say of `input`, read as `n`, when it is a whole number written out in digits and `n` is
/// another one.
pub(crate) fn too_long(input: &str, n: f64) -> Option<Reading> {
    if n.abs() < (1u64 << 53) as f64 || input.contains(char::is_alphabetic) {
        return None;
    }
    let typed: String = input.chars().filter(char::is_ascii_digit).collect();
    // A decimal point makes the digits in a row another number altogether.
    let whole = typed.parse() == Ok(n.abs());
    (whole && typed.trim_start_matches('0') != digits(n.abs())).then(|| Reading::TooLong {
        typed: input.to_owned(),
        value: n,
    })
}

/// A whole number with every digit it is stored with.
fn digits(n: f64) -> String {
    format!("{n:.0}")
}

/// One point or comma with one to three digits before it (not a lone `0`) and exactly three after:
/// `1.234`, `-12,500`.
pub(crate) fn ambiguous(input: &str) -> bool {
    let unsigned = input.trim_prefix(['+', '-']);
    let mut parts = unsigned.split(['.', ',']);
    let (Some(whole), Some(rest), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    (1..=3).contains(&whole.len())
        && digits(whole)
        && whole != "0"
        && rest.len() == 3
        && digits(rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    fn de() -> Option<Locale> {
        Some(Locale::new("de", "DE"))
    }

    fn en() -> Option<Locale> {
        Some(Locale::new("en", "US"))
    }

    fn value(input: &str, locale: Option<Locale>) -> Option<f64> {
        read(input, locale.as_ref(), false).map(|(n, _)| n)
    }

    fn note(input: &str, locale: Option<Locale>) -> Option<Reading> {
        read(input, locale.as_ref(), false).and_then(|(_, r)| r)
    }

    #[test]
    fn the_document_spelling_wins_and_is_said_nothing_about() {
        assert_eq!(read("1,5", de().as_ref(), false), Some((1.5, None)));
        assert_eq!(read("1.234,5", de().as_ref(), false), Some((1234.5, None)));
        assert_eq!(read("1.5", en().as_ref(), false), Some((1.5, None)));
        assert_eq!(read("1,234.5", en().as_ref(), false), Some((1234.5, None)));
        assert_eq!(read("007", de().as_ref(), false), Some((7.0, None)));
        assert_eq!(read("1e5", de().as_ref(), false), Some((1e5, None)));
        assert_eq!(read("1.5", None, false), Some((1.5, None)));
    }

    #[test]
    fn the_other_spelling_is_read_where_the_documents_cannot_be_meant() {
        for (typed, n) in [
            ("1.5", 1.5),
            ("3.25", 3.25),
            ("1,234.5", 1234.5),
            ("-0.5", -0.5),
        ] {
            assert_eq!(value(typed, de()), Some(n), "{typed}");
            assert_matches!(note(typed, de()), Some(Reading::Other { .. }), "{typed}");
        }
        assert_eq!(value("1,5", en()), Some(1.5));
        assert_eq!(value("1.234,5", en()), Some(1234.5));
        assert_eq!(value("1,5", None), Some(1.5));
        let french = Some(Locale::new("fr", "FR"));
        assert_eq!(value("2.5", french), Some(2.5));
    }

    #[test]
    fn what_neither_spelling_reads_stays_text() {
        for typed in ["1.2.3", "17.10.2026", "1,2,3", "1.5.", "a.5", "1. 5"] {
            assert_eq!(value(typed, de()), None, "{typed}");
            assert_eq!(value(typed, en()), None, "{typed}");
        }
    }

    #[test]
    fn one_separator_and_three_digits_is_read_the_documents_way_and_said() {
        assert_eq!(value("1.234", de()), Some(1234.0));
        assert_eq!(value("1,234", de()), Some(1.234));
        assert_eq!(value("1,234", en()), Some(1234.0));
        assert_eq!(value("1.234", en()), Some(1.234));
        for (typed, locale) in [("1.234", de()), ("1,234", de()), ("-12,500", en())] {
            assert_matches!(
                note(typed, locale),
                Some(Reading::Ambiguous { .. }),
                "{typed}"
            );
        }
        // Two groups, a leading zero or four digits are not ambiguous.
        assert_eq!(note("1.234.567", de()), None);
        assert_eq!(note("0,500", de()), None);
        assert_eq!(note("1,2345", de()), None);
        assert_eq!(note("1,23", de()), None);
    }

    #[test]
    fn strict_reads_the_document_spelling_and_says_nothing() {
        assert_eq!(read("1.5", de().as_ref(), true), None);
        assert_eq!(read("1.234", de().as_ref(), true), Some((1234.0, None)));
    }

    #[test]
    fn every_reading_is_explained_in_one_sentence() {
        let de = de();
        assert_eq!(
            note("1.5", de.clone()).unwrap().sentence(de.as_ref()),
            "Read 1.5 as 1,5: this document writes decimals with a comma. Type '1.5 to keep \
             it as text."
        );
        assert_eq!(
            note("1.234", de.clone()).unwrap().sentence(de.as_ref()),
            "Read 1.234 as 1234: in this document a point groups thousands. For a decimal, \
             type 1,234."
        );
        assert_eq!(
            note("1,234", de.clone()).unwrap().sentence(de.as_ref()),
            "Read 1,234 as 1,234, a decimal: this document writes decimals with a comma. For a \
             thousand and more, type 1234."
        );
    }

    #[test]
    fn one_separator_and_three_digits_could_be_either() {
        for either in ["1.234", "-12,500", "+999.999"] {
            assert!(ambiguous(either), "{either}");
        }
        for one in [
            "0.123",
            ".123",
            "1234.567",
            "1.23",
            "1.2345",
            "1.234.567",
            "x.234",
            "1.23x",
            "123",
            "",
        ] {
            assert!(!ambiguous(one), "{one}");
        }
    }
}
