// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A typed duration (`2 days`, `90 min`, `1w`, `2 days 4 hours`) as a number of days, the unit a
//! sheet's dates and times count in (`doc/sheet-shell.md` C3).

use crate::locale::Locale;
use crate::numfmt::{self, Format, Part};
use crate::reading;

/// `input` as a number of days, or `None` when it is not a duration: one or more terms of a number
/// in `locale`'s spelling and a unit, or `half day`. Units without a fixed length in days (months,
/// years, business days) are not durations.
pub(crate) fn read(input: &str, locale: Option<&Locale>) -> Option<f64> {
    let input = input.trim();
    if input.eq_ignore_ascii_case("half day") {
        return Some(0.5);
    }
    let mut words = input.split_whitespace();
    let mut days = 0.0;
    let mut terms = 0;
    while let Some(word) = words.next() {
        let (number, unit) = match word.find(char::is_alphabetic) {
            Some(0) => return None,
            Some(at) => word.split_at(at),
            None => (word, words.next()?),
        };
        // Only the first term carries a sign: `2 days -4 hours` is not a duration.
        if terms > 0 && number.starts_with(['+', '-']) {
            return None;
        }
        let (n, _) = reading::read(number, locale, false)?;
        days += n * in_days(unit)?;
        terms += 1;
    }
    (terms > 0 && days.is_finite()).then_some(days)
}

/// How many days one `unit` is.
fn in_days(unit: &str) -> Option<f64> {
    Some(match unit.to_ascii_lowercase().as_str() {
        "w" | "week" | "weeks" => 7.0,
        "d" | "day" | "days" => 1.0,
        "h" | "hour" | "hours" => 1.0 / 24.0,
        "min" | "minute" | "minutes" => 1.0 / 1440.0,
        _ => return None,
    })
}

/// The format a cell typed as a duration gets: days, up to two decimals, `7 days`.
pub(crate) fn format() -> Format {
    let mut format = Format::new(numfmt::Kind::Number);
    format.parts = vec![
        Part::Number {
            decimals: 2,
            min_decimals: 0,
            min_int: 1,
            grouping: false,
            embedded: Vec::new(),
            display_factor: None,
        },
        Part::Text(" days".into()),
    ];
    format
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_reads_as_days() {
        let rows = [
            ("1 day", 1.0),
            ("3 days", 3.0),
            ("2d", 2.0),
            ("0.5 day", 0.5),
            ("0.5d", 0.5),
            ("1 week", 7.0),
            ("2W", 14.0),
            ("90 min", 90.0 / 1440.0),
            ("1 minute", 1.0 / 1440.0),
            ("12 h", 0.5),
            ("6 Hours", 0.25),
            ("half day", 0.5),
            ("Half Day", 0.5),
            ("2 days 4 hours", 2.0 + 4.0 / 24.0),
            ("1w 2d", 9.0),
            ("  3 DAYS  ", 3.0),
            ("-2 days", -2.0),
        ];
        for (typed, days) in rows {
            let read = read(typed, None).unwrap_or_else(|| panic!("{typed:?} is not read"));
            assert!(
                (read - days).abs() < 1e-12,
                "{typed:?} read as {read}, not {days}"
            );
        }
    }

    #[test]
    fn the_number_is_spelled_the_documents_way() {
        let german = Locale::parse("de-DE");
        assert_eq!(read("1,5 days", german.as_ref()), Some(1.5));
        assert_eq!(read("1,5d", german.as_ref()), Some(1.5));
    }

    #[test]
    fn anything_else_stays_text() {
        for typed in [
            "1 month",
            "1 year",
            "3 business days",
            "14 Tage",
            "days",
            "d2",
            "2",
            "",
            "2 days and 4 hours",
            "2 days -4 hours",
            "5 min read",
            "3 kg",
            "1:30",
            "half",
            "2 days 4",
        ] {
            assert_eq!(read(typed, None), None, "{typed:?}");
        }
    }

    #[test]
    fn a_week_shows_as_seven_days() {
        let shown = |days| format().render(&crate::CellValue::Number(days), 0);
        assert_eq!(shown(7.0), "7 days");
        assert_eq!(shown(0.5), "0.5 days");
        assert_eq!(shown(2.0 + 4.0 / 24.0), "2.17 days");
    }
}
