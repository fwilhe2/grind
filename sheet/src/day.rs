// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A date typed the way people write one, turned into its ISO 8601 form (`doc/sheet-shell.md` C3).
//!
//! * With points the day comes first: `30.12.2026`.
//! * With slashes or hyphens it is whichever day there is: `12/30/2026` and `30/12/2026`. Where
//!   both are one (`1/5/2026`), the [`Order`] decides.
//! * The year may come first, with any of the three: `2026/12/30`.
//! * A year of two digits is no date, but [`Day::Short`] knows which was meant.

use crate::formula::date;
use crate::locale::Locale;

/// Which of two numbers is the month where either could be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Order {
    MonthFirst,
    DayFirst,
    /// Neither: the dates beside it are written both ways, so nothing says which.
    Unknown,
}

impl Order {
    /// How people write a date in `locale`: the month first in the United States and where no
    /// language is stated.
    pub(crate) fn of(locale: Option<&Locale>) -> Order {
        match locale.map(|l| (l.language.as_str(), l.country.as_str())) {
            None | Some((_, "US") | ("en", "")) => Order::MonthFirst,
            Some(_) => Order::DayFirst,
        }
    }

    /// The order of each column of pasted `rows`, where a date that only one order can read settles
    /// it.
    pub(crate) fn of_columns(rows: &[Vec<String>]) -> Vec<Option<Order>> {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        let column = |c: usize| {
            let settled = |order| {
                (rows.iter().filter_map(|row| row.get(c))).any(|field| only(field) == Some(order))
            };
            match (settled(Order::MonthFirst), settled(Order::DayFirst)) {
                (true, true) => Some(Order::Unknown),
                (true, false) => Some(Order::MonthFirst),
                (false, true) => Some(Order::DayFirst),
                (false, false) => None,
            }
        };
        (0..width).map(column).collect()
    }
}

/// What a typed date is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Day {
    /// The date, in ISO 8601 with whatever clock time followed it, and the other date it could
    /// have been.
    Read { iso: String, other: Option<String> },
    /// A date but for its year of two digits, and what it is with four.
    Short { iso: String },
    /// A date in a column written both ways, all of which stays text.
    Unknown,
}

/// `input` in ISO 8601 where it is a date, read in `order` or as `locale` has it.
pub(crate) fn iso(input: &str, order: Option<Order>, locale: Option<&Locale>) -> Option<String> {
    match read(input, order.unwrap_or(Order::of(locale)))? {
        Day::Read { iso, .. } => Some(iso),
        Day::Short { .. } | Day::Unknown => None,
    }
}

/// `input` as a date in one of the spellings above, or `None`: an ISO 8601 date is not one of
/// them, and a day its month does not have is no date.
pub(crate) fn read(input: &str, order: Order) -> Option<Day> {
    let input = input.trim();
    let (day, clock) = match input.split_once(' ') {
        Some((day, clock)) => (day, Some(clock.trim_start())),
        None => (input, None),
    };
    let iso = |[year, month, day]: [&str; 3]| {
        let clock = clock.map_or_default(|c| format!(" {c}"));
        let iso = format!("{year}-{month:0>2}-{day:0>2}{clock}");
        date::parse_date(&iso, 0).is_some().then_some(iso)
    };
    let (sign, [a, b, c]) = parts(day)?;
    match [a.len(), b.len(), c.len()] {
        [4, 1..=2, 1..=2] if sign != '-' => {
            let iso = iso([a, b, c])?;
            Some(Day::Read { iso, other: None })
        }
        [1..=2, 1..=2, 4] => {
            let (month_first, day_first) = (iso([c, a, b]), iso([c, b, a]));
            let (iso, other) = match (month_first, day_first) {
                (_, day_first) if sign == '.' => (day_first?, None),
                (Some(_), _) | (_, Some(_)) if order == Order::Unknown => {
                    return Some(Day::Unknown);
                }
                (Some(m), Some(d)) if m == d => (m, None),
                (Some(m), Some(d)) => match order {
                    Order::MonthFirst => (m, Some(d)),
                    Order::DayFirst | Order::Unknown => (d, Some(m)),
                },
                (Some(one), None) | (None, Some(one)) => (one, None),
                (None, None) => return None,
            };
            Some(Day::Read { iso, other })
        }
        [1..=2, 1..=2, 2] => {
            let year = century(c.parse().ok()?);
            let long = format!("{a}{sign}{b}{sign}{year}{}", &input[day.len()..]);
            match read(&long, order)? {
                Day::Read { iso, .. } => Some(Day::Short { iso }),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The year two digits stand for, from 1930 to 2029 as elsewhere in a spreadsheet.
fn century(short: u32) -> u32 {
    if short < 30 {
        2000 + short
    } else {
        1900 + short
    }
}

/// Three runs of digits with the same sign between them.
fn parts(day: &str) -> Option<(char, [&str; 3])> {
    let sign = day.chars().find(|c| !c.is_ascii_digit())?;
    if !matches!(sign, '.' | '/' | '-') {
        return None;
    }
    let mut fields = day.split(sign);
    let three = [fields.next()?, fields.next()?, fields.next()?];
    let digits = |s: &&str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    (fields.next().is_none() && three.iter().all(digits)).then_some((sign, three))
}

/// The only order that reads `field`, if one does and the other does not.
fn only(field: &str) -> Option<Order> {
    let Some(Day::Read { iso, other: None }) = read(field, Order::MonthFirst) else {
        return None;
    };
    let (sign, [first, second, year]) = parts(field.trim().split(' ').next()?)?;
    if sign == '.' || year.len() != 4 || first.parse::<u32>() == second.parse::<u32>() {
        return None;
    }
    let month = iso.split('-').nth(1)?;
    Some(if month.parse::<u32>() == first.parse::<u32>() {
        Order::MonthFirst
    } else {
        Order::DayFirst
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn us() -> Order {
        Order::of(Some(&Locale::new("en", "US")))
    }

    fn gb() -> Order {
        Order::of(Some(&Locale::new("en", "GB")))
    }

    fn de() -> Order {
        Order::of(Some(&Locale::new("de", "DE")))
    }

    fn day(input: &str, order: Order) -> Option<String> {
        match read(input, order) {
            Some(Day::Read { iso, .. }) => Some(iso),
            _ => None,
        }
    }

    #[test]
    fn a_date_only_one_day_can_be_is_that_day_in_every_language() {
        for order in [us(), gb(), de(), Order::of(None)] {
            for typed in [
                "30.12.2026",
                "30/12/2026",
                "12/30/2026",
                "30-12-2026",
                "12-30-2026",
                "2026/12/30",
                "2026.12.30",
                " 30.12.2026 ",
            ] {
                let read = read(typed, order);
                let iso = "2026-12-30".to_owned();
                assert_eq!(read, Some(Day::Read { iso, other: None }), "{typed}");
            }
            assert_eq!(day("1.5.2026", order).as_deref(), Some("2026-05-01"));
            assert_eq!(day("5/5/2026", order).as_deref(), Some("2026-05-05"));
            assert_eq!(day("2026/1/5", order).as_deref(), Some("2026-01-05"));
        }
    }

    #[test]
    fn a_date_that_could_be_two_days_is_the_documents_and_names_the_other() {
        let (jan, may) = ("2026-01-05".to_owned(), "2026-05-01".to_owned());
        for typed in ["1/5/2026", "01-05-2026"] {
            for order in [
                us(),
                Order::of(None),
                Order::of(Some(&Locale::new("en", ""))),
            ] {
                let (iso, other) = (jan.clone(), Some(may.clone()));
                assert_eq!(read(typed, order), Some(Day::Read { iso, other }));
            }
            for order in [gb(), de()] {
                let (iso, other) = (may.clone(), Some(jan.clone()));
                assert_eq!(read(typed, order), Some(Day::Read { iso, other }));
            }
            assert_eq!(read(typed, Order::Unknown), Some(Day::Unknown));
        }
    }

    #[test]
    fn a_year_of_two_digits_is_no_date_but_says_which() {
        let short = |typed: &str, order| match read(typed, order) {
            Some(Day::Short { iso }) => iso,
            other => panic!("{typed} is {other:?}"),
        };
        assert_eq!(short("30.12.26", de()), "2026-12-30");
        assert_eq!(short("1.2.10", us()), "2010-02-01");
        assert_eq!(short("1/2/10", us()), "2010-01-02");
        assert_eq!(short("1/2/10", gb()), "2010-02-01");
        assert_eq!(short("1.1.29", de()), "2029-01-01");
        assert_eq!(short("1.1.30", de()), "1930-01-01");
        assert_eq!(read("40.12.26", de()), None);
    }

    #[test]
    fn what_is_no_date_is_left_alone() {
        for typed in [
            "31.02.2026",
            "29.2.2027",
            "2026/02/30",
            "13/13/2026",
            "0/1/2026",
            "1.2.3",
            "1.5",
            "1/2",
            "17.10.",
            "31/1",
            "MARCH1",
            "SEPT2",
            "1.2.2026.4",
            "1.2/2026",
            "1..2026",
            "192.168.1.10",
            "1.234.567",
            "2026-12-30",
            "123/4/2026",
            "1/5/20261",
            "",
            "/",
            "é/1/2026",
            "30.12.2026 noon",
        ] {
            for order in [us(), de()] {
                assert_eq!(read(typed, order), None, "{typed}");
            }
        }
        assert_eq!(day("29.2.2028", de()).as_deref(), Some("2028-02-29"));
    }

    #[test]
    fn a_clock_time_may_follow() {
        assert_eq!(
            day("30.12.2026 14:05", de()).as_deref(),
            Some("2026-12-30 14:05")
        );
    }

    #[test]
    fn a_pasted_column_is_read_in_the_one_order_its_dates_allow() {
        let column = |fields: &[&str]| {
            let rows: Vec<Vec<String>> = fields.iter().map(|f| vec![(*f).to_owned()]).collect();
            Order::of_columns(&rows)[0]
        };
        assert_eq!(column(&["1/5/2026", "13/5/2026"]), Some(Order::DayFirst));
        assert_eq!(column(&["1/5/2026", "5/13/2026"]), Some(Order::MonthFirst));
        assert_eq!(column(&["1/5/2026", "2/6/2026"]), None);
        assert_eq!(column(&["13/5/2026", "5/13/2026"]), Some(Order::Unknown));
        // Neither a date with points nor one of a doubled number says anything of the rest.
        let beside = ["Day", "30.12.2026", "5/5/2026", "2026/12/30", "x/y/2026"];
        assert_eq!(column(&beside), None);
    }
}
