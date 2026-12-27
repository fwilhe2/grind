// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a selection adds up to — the Sum, Count and Average a status bar shows. Computed through
//! [`App::preview`] over generated `SUM`, `COUNTA` and `AVERAGE` formulas, so the status bar and a
//! cell holding `=SUM(…)` cannot differ; `grind sheet eval` reaches the same numbers.

use crate::model::CellValue;
use crate::{App, Pos, a1};
use grind_core::tr;

/// What a range holding something adds up to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    /// How many cells hold anything — `COUNTA`, since a status bar's Count is non-empty cells.
    pub count: f64,
    /// `SUM` and `AVERAGE`, together or not at all: no numbers have no average (`#DIV/0!`).
    pub totals: Option<(f64, f64)>,
}

/// What the rectangle `start..=end` of `sheet` adds up to, without the rows a filter hides, or
/// `None` when it holds nothing.
/// Clamped to the used extent first, since a header click selects a million rows.
pub fn summarise(app: &App, sheet: usize, start: Pos, end: Pos) -> Option<Summary> {
    let (rows, cols) = app.used_extent(sheet).ok()?;
    let (start, end) = clamp(start, end, rows, cols)?;
    // The runs of rows that show, each a range of its own: `SUBTOTAL` would also leave out a cell
    // that holds one.
    let shown = app.shown_rows(sheet, start.row, end.row).ok()?;
    let runs: Vec<String> = (shown.chunk_by(|a, b| a + 1 == *b))
        .filter_map(|run| {
            let top = a1::format(None, Pos::new(*run.first()?, start.col));
            let bottom = a1::format(None, Pos::new(*run.last()?, end.col));
            Some(format!("[.{top}:.{bottom}]"))
        })
        .collect();
    if runs.is_empty() {
        return None;
    }
    let range = runs.join(";");
    // Evaluated as if one past the used extent; inside the range would be a circular reference.
    let at = Pos::new(rows, 0);
    let of = |formula: String| match app.preview(sheet, at, &formula) {
        Ok(CellValue::Number(n)) => Some(n),
        _ => None,
    };
    let count = of(format!("=COUNTA({range})")).unwrap_or(0.0);
    if count == 0.0 {
        return None;
    }
    let totals = of(format!("=SUM({range})")).zip(of(format!("=AVERAGE({range})")));
    Some(Summary { count, totals })
}

/// `B2:C4  ·  Sum 21215.51  ·  Count 6  ·  Average 3535.9`, or the address alone for a range
/// holding nothing, with numbers spelled the document's way ([`App::display_number`]). Whether one
/// cell gets a sentence is the shell's decision.
pub(crate) fn status_text(app: &App, sheet: usize, start: Pos, end: Pos) -> String {
    let address = format!("{}:{}", a1::format(None, start), a1::format(None, end));
    let Some(summary) = summarise(app, sheet, start, end) else {
        return address;
    };
    let mut parts = vec![address];
    if let Some((sum, _)) = summary.totals {
        parts.push(tr!("Sum {number}", number = app.display_number(sum)));
    }
    parts.push(tr!(
        "Count {number}",
        number = app.display_number(summary.count)
    ));
    if let Some((_, average)) = summary.totals {
        parts.push(tr!(
            "Average {number}",
            number = app.display_number(average)
        ));
    }
    parts.join("  \u{00b7}  ")
}

/// What the status bar's summary copies when clicked: the sum spelled the document's way, or the
/// count for a range with no numbers in it.
pub fn copied(app: &App, sheet: usize, start: Pos, end: Pos) -> Option<String> {
    let summary = summarise(app, sheet, start, end)?;
    let number = summary.totals.map_or(summary.count, |(sum, _)| sum);
    Some(app.display_number(number))
}

/// An aggregate the summary's menu writes into the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Total {
    Sum,
    Count,
    Average,
}

impl Total {
    pub const ALL: [Self; 3] = [Self::Sum, Self::Count, Self::Average];

    /// The menu's words: *Insert Sum Below*.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Sum => "Insert Sum Below",
            Self::Count => "Insert Count Below",
            Self::Average => "Insert Average Below",
        }
    }

    fn function(self) -> &'static str {
        match self {
            Self::Sum => "SUM",
            Self::Count => "COUNTA",
            Self::Average => "AVERAGE",
        }
    }

    /// The same total as `SUBTOTAL` numbers it.
    fn number(self) -> u8 {
        match self {
            Self::Sum => 9,
            Self::Count => 3,
            Self::Average => 1,
        }
    }
}

/// Write `total` of each column of the selection into the row under it, as one undo step, and
/// return that row's first cell. The selection is cut to the used extent first; `None` when it
/// holds nothing. Over rows a filter hides it is a `SUBTOTAL`, which adds up what shows.
pub fn insert_below(
    app: &App,
    sheet: usize,
    start: Pos,
    end: Pos,
    total: Total,
) -> crate::Result<Option<Pos>> {
    let (rows, cols) = app.used_extent(sheet)?;
    let Some((start, end)) = clamp(start, end, rows, cols) else {
        return Ok(None);
    };
    let filtered = !app.filtered_out(sheet, start.row, end.row)?.is_empty();
    let row: Vec<String> = (start.col..=end.col)
        .map(|col| {
            let top = a1::format(None, Pos::new(start.row, col));
            let bottom = a1::format(None, Pos::new(end.row, col));
            if filtered {
                format!("=SUBTOTAL({};[.{top}:.{bottom}])", total.number())
            } else {
                format!("={}([.{top}:.{bottom}])", total.function())
            }
        })
        .collect();
    let at = Pos::new(end.row + 1, start.col);
    app.enter_range(sheet, at, &[row], crate::RecalcMode::Document)?;
    Ok(Some(at))
}

/// The rectangle `start..=end` cut to what the sheet uses, or `None` when they do not overlap.
/// `rows` and `cols` are one past the last used track; an empty sheet gives zero for both.
#[must_use]
pub(crate) fn clamp(start: Pos, end: Pos, rows: u32, cols: u32) -> Option<(Pos, Pos)> {
    let end = Pos::new(
        end.row.min(rows.checked_sub(1)?),
        end.col.min(cols.checked_sub(1)?),
    );
    (end.row >= start.row && end.col >= start.col).then_some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MAX_ROWS, RecalcMode};

    /// A three-by-one block of numbers with a label over it, which is enough for every aggregate
    /// and for the clamp.
    fn book() -> App {
        let app = App::new();
        let recalc = RecalcMode::Document;
        app.enter(0, Pos::new(0, 1), "Widgets", recalc).unwrap();
        for (row, value) in [(1, "10"), (2, "20"), (3, "30")] {
            app.enter(0, Pos::new(row, 1), value, recalc).unwrap();
        }
        app
    }

    fn text(app: &App, a: (u32, u32), b: (u32, u32)) -> String {
        status_text(app, 0, Pos::new(a.0, a.1), Pos::new(b.0, b.1))
    }

    /// A click copies the sum; the menu writes each column's total under it, one undo step.
    #[test]
    fn the_summary_copies_its_sum_and_inserts_it_below() {
        let app = book();
        let (top, bottom) = (Pos::new(0, 1), Pos::new(MAX_ROWS - 1, 1));
        assert_eq!(copied(&app, 0, top, bottom).as_deref(), Some("60"));
        assert_eq!(
            copied(&app, 0, top, top).as_deref(),
            Some("1"),
            "text has a count"
        );

        let at = insert_below(&app, 0, top, bottom, Total::Average).unwrap();
        assert_eq!(at, Some(Pos::new(4, 1)));
        assert_eq!(
            app.formula(0, Pos::new(4, 1)).unwrap().as_deref(),
            Some("=AVERAGE([.B1:.B4])")
        );
        assert_eq!(app.value_text(0, Pos::new(4, 1)).unwrap(), "20");
        assert!(app.undo());
        assert_eq!(app.formula(0, Pos::new(4, 1)).unwrap(), None);
    }

    #[test]
    fn a_range_of_numbers_is_summed_counted_and_averaged() {
        let app = book();
        assert_eq!(
            text(&app, (1, 1), (3, 1)),
            "B2:B4  \u{b7}  Sum 60  \u{b7}  Count 3  \u{b7}  Average 20"
        );
    }

    /// A label is counted (`COUNTA`) and not summed.
    #[test]
    fn a_label_is_counted_and_not_summed() {
        let app = book();
        assert_eq!(
            summarise(&app, 0, Pos::new(0, 1), Pos::new(3, 1)),
            Some(Summary {
                count: 4.0,
                totals: Some((60.0, 20.0))
            })
        );
    }

    /// Text alone has a count and no totals — not a sum of zero.
    #[test]
    fn a_range_of_labels_has_a_count_and_nothing_to_add() {
        let app = book();
        assert_eq!(text(&app, (0, 1), (0, 1)), "B1:B1  \u{b7}  Count 1");
    }

    /// A German document's sum is spelled the way its cells are.
    #[test]
    fn a_german_document_adds_up_in_german() {
        let app = book();
        app.enter(0, Pos::new(4, 1), "0.5", RecalcMode::Document)
            .unwrap();
        app.set_locale(crate::locale::Locale::parse("de-DE"))
            .unwrap();
        assert_eq!(
            text(&app, (1, 1), (4, 1)),
            "B2:B5  \u{b7}  Sum 60,5  \u{b7}  Count 4  \u{b7}  Average 15,125"
        );
    }

    #[test]
    fn a_range_holding_nothing_is_just_an_address() {
        let app = book();
        assert_eq!(text(&app, (6, 4), (8, 5)), "E7:F9");
        assert_eq!(summarise(&app, 0, Pos::new(6, 4), Pos::new(8, 5)), None);
    }

    /// A header click selects a million rows; the evaluator gets the used extent.
    #[test]
    fn a_whole_column_selection_is_clamped_to_what_is_used() {
        let app = book();
        let text = text(&app, (0, 1), (MAX_ROWS - 1, 1));
        assert!(text.starts_with("B1:B1048576"), "{text}");
        assert!(text.contains("Sum 60"), "{text}");
    }

    #[test]
    fn the_clamp_answers_nothing_when_the_selection_is_past_the_end() {
        assert_eq!(
            clamp(Pos::new(0, 0), Pos::new(9, 9), 4, 2),
            Some((Pos::new(0, 0), Pos::new(3, 1)))
        );
        assert_eq!(clamp(Pos::new(4, 0), Pos::new(9, 9), 4, 2), None);
        assert_eq!(clamp(Pos::new(0, 2), Pos::new(9, 9), 4, 2), None);
        assert_eq!(clamp(Pos::new(0, 0), Pos::new(9, 9), 0, 0), None);
    }

    #[test]
    fn each_total_is_named_by_what_it_writes() {
        assert_eq!(
            Total::ALL.map(Total::label),
            [
                "Insert Sum Below",
                "Insert Count Below",
                "Insert Average Below"
            ]
        );
    }
}
