// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Today's date and a calendar to pick one from: which day it opens on, a month as weeks, and the
//! text a chosen day is entered as.

use crate::formula::date;
use crate::model::NumberKind;
use crate::nav::Selection;
use crate::{App, CellValue, Pos, validation};
use grind_core::{said, tr, tr_later};

/// A day grind can hold, as the calendar has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    /// Counted from 1970-01-01.
    days: i64,
}

/// How far an arrow moves in the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Days(i64),
    Months(i64),
}

/// The years a calendar offers: those every spreadsheet reads a date of (§7.4 "Year 1583").
const YEARS: std::ops::RangeInclusive<i64> = 1583..=9999;

impl Day {
    /// The day of this year, month and day of the month; `None` where there is none.
    #[must_use]
    pub fn new(year: i64, month: i64, day: i64) -> Option<Day> {
        let days = date::serial(year, month, day, 0)? as i64;
        let there = Day { days };
        (there.ymd() == (year, month, day) && YEARS.contains(&year)).then_some(there)
    }

    /// Today by this computer's clock, in its time zone.
    #[must_use]
    pub fn today() -> Day {
        Day {
            days: date::now(0).floor() as i64,
        }
    }

    /// The day this many days after 1970-01-01, or the nearest the calendar has.
    #[must_use]
    pub fn from_unix(days: i64) -> Day {
        Day { days }.moved(Step::Days(0))
    }

    /// Days since 1970-01-01.
    #[must_use]
    pub fn unix(self) -> i64 {
        self.days
    }

    /// The year, the month from 1 and the day of the month.
    #[must_use]
    pub fn ymd(self) -> (i64, i64, i64) {
        date::ymd(self.days as f64, 0)
    }

    /// The day as it is typed: `2026-12-30`.
    #[must_use]
    pub fn iso(self) -> String {
        date::format_date(self.days as f64, 0)
    }

    /// The month this day is in, for a heading: `December 2026`.
    #[must_use]
    pub fn month(self) -> String {
        const MONTHS: [&str; 12] = [
            tr_later!("January"),
            tr_later!("February"),
            tr_later!("March"),
            tr_later!("April"),
            tr_later!("May"),
            tr_later!("June"),
            tr_later!("July"),
            tr_later!("August"),
            tr_later!("September"),
            tr_later!("October"),
            tr_later!("November"),
            tr_later!("December"),
        ];
        let (year, month, _) = self.ymd();
        tr!(
            "{month} {year}",
            month = said(MONTHS[month as usize - 1]),
            year = year
        )
    }

    /// The day `step` away: the 31st becomes the last day of a shorter month. The calendar's first
    /// and last day hold.
    #[must_use]
    pub fn moved(self, step: Step) -> Day {
        let days = match step {
            Step::Days(by) => self.days.saturating_add(by),
            Step::Months(by) => {
                let (year, month, day) = self.ymd();
                let months = (year * 12 + month - 1).saturating_add(by);
                let first = |months: i64| {
                    date::days_from_civil(months.div_euclid(12), months.rem_euclid(12) + 1, 1)
                };
                let months = months.clamp(YEARS.start() * 12, YEARS.end() * 12 + 11);
                first(months) + (day - 1).min(first(months + 1) - first(months) - 1)
            }
        };
        let first = date::days_from_civil(*YEARS.start(), 1, 1);
        let last = date::days_from_civil(*YEARS.end(), 12, 31);
        Day {
            days: days.clamp(first, last),
        }
    }

    /// The weeks of this day's month, Monday first, with the days of the months beside it that fill
    /// the first and the last.
    #[must_use]
    pub fn weeks(self) -> Vec<[Day; 7]> {
        let (year, month, _) = self.ymd();
        let first = date::days_from_civil(year, month, 1);
        let monday = first - (date::weekday(first as f64, 0) + 6) % 7;
        (0..6)
            .map(|week| {
                std::array::from_fn(|day| Day {
                    days: monday + week * 7 + day as i64,
                })
            })
            .filter(|week: &[Day; 7]| week.iter().any(|day| day.ymd().1 == month))
            .collect()
    }
}

/// Today's date as it is put at the caret of a cell being edited, after `before`: in a formula it
/// is `DATE(2026;12;30)`, since `2026-12-30` there is a subtraction.
#[must_use]
pub fn today_after(before: &str) -> String {
    typed_after(Day::today(), before)
}

fn typed_after(day: Day, before: &str) -> String {
    if before.starts_with('=') && before.matches('"').count() % 2 == 0 {
        let (year, month, day) = day.ymd();
        format!("DATE({year};{month};{day})")
    } else {
        day.iso()
    }
}

/// The date the cell at `pos` shows, typed or calculated.
fn date_at(app: &App, sheet: usize, pos: Pos) -> Option<Day> {
    let state = app.state.read().unwrap();
    let cells = state.doc.sheet(sheet)?;
    if crate::date_kind(cells, pos) != Some(NumberKind::Date) {
        return None;
    }
    let CellValue::Number(serial) = cells.get(pos) else {
        return None;
    };
    let (year, month, day) = date::ymd(serial, state.doc.null_date);
    Day::new(year, month, day)
}

/// The day the calendar opens on: the one the cell shows, or today.
#[must_use]
pub fn opens_on(app: &App, sheet: usize, pos: Pos) -> Day {
    date_at(app, sheet, pos).unwrap_or_else(Day::today)
}

/// What Alt+Down opens at the active cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// The entries of its list, or that it has none.
    List,
    Calendar,
}

/// A cell with a list offers that, and another that holds a date a calendar.
#[must_use]
pub fn drops(app: &App, sheet: usize, selection: Selection) -> Drop {
    let listed = validation::offered_at(app, sheet, selection).is_some();
    if !listed && date_at(app, sheet, selection.active).is_some() {
        Drop::Calendar
    } else {
        Drop::List
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RecalcMode;

    fn day(iso: &str) -> Day {
        let parts: Vec<i64> = iso.split('-').map(|n| n.parse().unwrap()).collect();
        Day::new(parts[0], parts[1], parts[2]).unwrap()
    }

    #[test]
    fn a_month_is_whole_weeks_from_monday() {
        let december = day("2026-12-30").weeks();
        assert_eq!(december.len(), 5);
        assert_eq!(december[0][0], day("2026-11-30"));
        assert_eq!(december[4][6], day("2027-01-03"));
        // Four weeks exactly, six weeks, and a leap day.
        assert_eq!(day("2027-02-10").weeks().len(), 4);
        assert_eq!(day("2026-08-01").weeks().len(), 6);
        assert!(day("2028-02-01").weeks()[4].contains(&day("2028-02-29")));
    }

    #[test]
    fn every_month_holds_all_its_days_and_nothing_twice() {
        let mut month = day("1999-01-15");
        for _ in 0..400 {
            let days = month.weeks().concat();
            assert!(days.windows(2).all(|two| two[0].days + 1 == two[1].days));
            let (year, number, _) = month.ymd();
            let own = days.iter().filter(|d| d.ymd().1 == number).count();
            let next = month.moved(Step::Months(1)).ymd();
            let first = |y, m| Day::new(y, m, 1).unwrap().days;
            assert_eq!(own as i64, first(next.0, next.1) - first(year, number));
            month = month.moved(Step::Months(1));
        }
    }

    #[test]
    fn a_move_by_months_stays_in_the_month_it_reaches() {
        let moved = |from: &str, by| day(from).moved(Step::Months(by)).iso();
        assert_eq!(moved("2026-12-31", 2), "2027-02-28");
        assert_eq!(moved("2028-02-29", -12), "2027-02-28");
        assert_eq!(moved("2026-01-05", -1), "2025-12-05");
        assert_eq!(day("2026-12-31").moved(Step::Days(1)).iso(), "2027-01-01");
    }

    #[test]
    fn the_calendar_ends_at_its_first_and_last_day() {
        let (first, last) = (day("1583-01-01"), day("9999-12-31"));
        for step in [Step::Days(-1), Step::Months(-1), Step::Days(i64::MIN)] {
            assert_eq!(first.moved(step), first);
        }
        for step in [Step::Days(1), Step::Months(1), Step::Months(i64::MAX)] {
            assert_eq!(last.moved(step), last);
        }
        assert_eq!(first.weeks().len(), 6);
        assert_eq!(last.weeks().len(), 5);
        assert_eq!(Day::new(2027, 2, 29), None);
        assert_eq!(Day::new(1200, 1, 1), None);
    }

    #[test]
    fn a_formula_being_typed_gets_a_date_it_can_calculate_with() {
        let day = day("2026-12-30");
        assert_eq!(typed_after(day, ""), "2026-12-30");
        assert_eq!(typed_after(day, "Paid on "), "2026-12-30");
        assert_eq!(typed_after(day, "=A1-"), "DATE(2026;12;30)");
        assert_eq!(typed_after(day, "=\"Paid on "), "2026-12-30");
        assert_eq!(typed_after(day, "=\"Paid\"&"), "DATE(2026;12;30)");
    }

    #[test]
    fn it_opens_on_the_date_the_cell_shows_or_on_today() {
        let app = App::new();
        let typed = |row, input: &str| {
            let pos = Pos::new(row, 0);
            app.enter(0, pos, input, RecalcMode::Document).unwrap();
            (
                opens_on(&app, 0, pos),
                drops(&app, 0, Selection::at(pos)) == Drop::Calendar,
            )
        };
        assert_eq!(typed(0, "2026-12-30"), (day("2026-12-30"), true));
        assert_eq!(typed(1, "2026-12-30 14:05"), (day("2026-12-30"), true));
        assert_eq!(typed(3, "Rent"), (Day::today(), false));
        assert_eq!(typed(4, "46000"), (Day::today(), false));
        assert_eq!(typed(5, ""), (Day::today(), false));

        // A formula's date is one once it is shown as one.
        let formula = Pos::new(6, 0);
        assert_eq!(typed(6, "=DATE(2026;2;28)+1"), (Day::today(), false));
        let shown = crate::numfmt::preset(crate::numfmt::Kind::Date, 0, false, "");
        app.set_format(0, formula, formula, Some(shown)).unwrap();
        assert_eq!(opens_on(&app, 0, formula), day("2026-03-01"));

        // A cell with a list drops that, whatever it holds.
        validation::accept(
            &app,
            0,
            Selection::at(Pos::new(0, 0)),
            "2026-12-30, 2026-12-31",
        )
        .unwrap();
        assert_eq!(drops(&app, 0, Selection::at(Pos::new(0, 0))), Drop::List);
    }

    #[test]
    fn today_is_entered_as_a_date_that_stays() {
        let app = App::new();
        let pos = Pos::new(0, 0);
        app.enter(0, pos, &Day::today().iso(), RecalcMode::Document)
            .unwrap();
        assert_eq!(app.input_text(0, pos).unwrap(), Day::today().iso());
        assert_eq!(opens_on(&app, 0, pos), Day::today());
        assert!(app.undo());
        assert_eq!(app.input_text(0, pos).unwrap(), "");
    }
}
