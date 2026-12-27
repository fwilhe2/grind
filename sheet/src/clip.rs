// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The codec between a rectangle of cells and the tab-separated text a clipboard carries — the
//! shape every spreadsheet reads, so a copy round-trips through Excel and LibreOffice Calc — and
//! the HTML table beside it, which a word processor or a web page reads and writes. What a
//! clipboard is (`CF_UNICODETEXT`, a `gdk::Clipboard`, `navigator.clipboard`, a vi register, an
//! `NSPasteboard`) stays a shell's.

use crate::formula::display;
use crate::{App, Pos, Result};

/// Every cell in a rectangle that no filter hides ([`App::shown_rows`]), tab-separated, one row per
/// line joined by `eol` (`"\r\n"` on Windows), read through `get`. For a copy `get` is [`App::input_text`] — the raw number or the
/// formula in display form, which pastes back exactly — and for a copy of values
/// [`App::value_text`]. A cell `get` cannot read is empty.
///
/// ponytail: tabs and newlines inside a cell become spaces; quoting, here and nowhere else, is the
/// upgrade.
pub fn rect_text(
    app: &App,
    sheet: usize,
    start: Pos,
    end: Pos,
    get: impl Fn(&App, usize, Pos) -> Result<String>,
    eol: &str,
) -> String {
    rows(app, sheet, start, end)
        .into_iter()
        .map(|row| {
            (start.col..=end.col)
                .map(|col| {
                    get(app, sheet, Pos::new(row, col))
                        .unwrap_or_default()
                        .replace(['\t', '\n', '\r'], " ")
                })
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join(eol)
}

/// Clipboard text back to the rows [`App::enter_range`] wants, display syntax converted to
/// canonical cell by cell. A formula that will not parse stays text, its characters kept (`'=(`), as
/// [`crate::csv::input`] keeps one. `\r\n` and `\n`
/// read alike, and a trailing line ending is not an extra row.
#[must_use]
pub fn parse_rows(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .map(|line| {
            line.split('\t')
                .map(|cell| {
                    if cell.starts_with('=') {
                        display::from_display(cell).unwrap_or_else(|_| format!("'{cell}"))
                    } else {
                        cell.to_owned()
                    }
                })
                .collect()
        })
        .collect()
}

fn rows(app: &App, sheet: usize, start: Pos, end: Pos) -> Vec<u32> {
    app.shown_rows(sheet, start.row, end.row)
        .unwrap_or_default()
}

/// The same cells as an HTML table of what they display, for the clipboard beside
/// [`rect_text`]: a word processor pastes it as a table.
#[must_use]
pub fn rect_html(app: &App, sheet: usize, start: Pos, end: Pos) -> String {
    let rows: Vec<Vec<String>> = rows(app, sheet, start, end)
        .into_iter()
        .map(|row| {
            (start.col..=end.col)
                .map(|col| {
                    app.value_text(sheet, Pos::new(row, col))
                        .unwrap_or_default()
                })
                .collect()
        })
        .collect();
    grind_core::table_to_html(&rows)
}

/// The rows a paste brings, from the clipboard's plain text and its HTML. Tab-separated text is a
/// spreadsheet's and carries its formulas, so it wins; otherwise an HTML table, whose cells are
/// text as it showed, and failing that the plain text as [`parse_rows`] reads it.
#[must_use]
pub fn pasted(plain: Option<&str>, html: Option<&str>) -> Vec<Vec<String>> {
    let plain = plain.unwrap_or_default();
    if !plain.contains('\t')
        && let Some(rows) = html.and_then(grind_core::table_from_html)
    {
        return rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|cell| {
                        if cell.starts_with('=') {
                            format!("'{cell}")
                        } else {
                            cell
                        }
                    })
                    .collect()
            })
            .collect();
    }
    parse_rows(plain)
}

/// What Paste Special does with each pasted number and the cell under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Operation {
    /// `cell` combined with `pasted`.
    #[must_use]
    pub fn of(self, cell: f64, pasted: f64) -> f64 {
        match self {
            Operation::Add => cell + pasted,
            Operation::Subtract => cell - pasted,
            Operation::Multiply => cell * pasted,
            Operation::Divide => cell / pasted,
        }
    }

    /// The operator and the pasted number, to follow a formula: `*1.05`.
    pub(crate) fn applied(self, pasted: f64) -> String {
        let operator = match self {
            Operation::Add => '+',
            Operation::Subtract => '-',
            Operation::Multiply => '*',
            Operation::Divide => '/',
        };
        format!("{operator}{}", literal(pasted))
    }
}

/// A number as an OpenFormula literal, a negative one in parentheses so it can follow an
/// operator.
pub(crate) fn literal(n: f64) -> String {
    if n < 0.0 {
        format!("({n})")
    } else {
        format!("{n}")
    }
}

/// Rows turned into columns — Paste Special's *Transpose*. A short row's missing cells become
/// empty ones, so the result is a rectangle.
#[must_use]
pub fn transpose(rows: &[Vec<String>]) -> Vec<Vec<String>> {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    (0..width)
        .map(|col| {
            rows.iter()
                .map(|row| row.get(col).cloned().unwrap_or_default())
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RecalcMode;

    fn sample() -> App {
        let app = App::new();
        app.enter(0, Pos::new(0, 0), "1", RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(0, 1), "=[.A1]*2", RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(1, 0), "hi\tthere", RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(1, 1), "2", RecalcMode::Document)
            .unwrap();
        app
    }

    #[test]
    fn a_copy_carries_an_html_table_of_what_shows() {
        let html = rect_html(&sample(), 0, Pos::new(0, 0), Pos::new(1, 1));
        let rows = grind_core::table_from_html(&html).unwrap();
        assert_eq!(rows[0], ["1", "2"], "the formula's value, not the formula");
        assert_eq!(rows[1], ["hi there", "2"], "a tab is whitespace in HTML");
    }

    #[test]
    fn a_paste_takes_tabs_first_then_an_html_table() {
        let html = "<table><tr><td>=not a formula</td><td>two\nlines</td></tr></table>";
        assert_eq!(
            pasted(Some("a\tb"), Some(html)),
            [["a", "b"]],
            "a spreadsheet's tabs carry its formulas"
        );
        assert_eq!(
            pasted(Some("=not a formula two lines"), Some(html)),
            [["'=not a formula", "two lines"]]
        );
        assert_eq!(pasted(Some("plain"), Some("<p>no table</p>")), [["plain"]]);
        assert_eq!(pasted(None, None), Vec::<Vec<String>>::new());
    }

    #[test]
    fn transposing_turns_rows_into_columns() {
        let rows = |cells: &[&[&str]]| -> Vec<Vec<String>> {
            cells
                .iter()
                .map(|row| row.iter().map(|c| (*c).to_owned()).collect())
                .collect()
        };
        assert_eq!(
            transpose(&rows(&[&["a", "b", "c"], &["1", "2"]])),
            rows(&[&["a", "1"], &["b", "2"], &["c", ""]])
        );
        assert_eq!(transpose(&[]), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_rectangle_becomes_tab_and_line_separated_text() {
        let app = sample();
        let (a, b) = (Pos::new(0, 0), Pos::new(1, 1));
        assert_eq!(
            rect_text(&app, 0, a, b, App::input_text, "\r\n"),
            "1\t=A1*2\r\nhi there\t2"
        );
        assert_eq!(
            rect_text(&app, 0, a, b, App::input_text, "\n"),
            "1\t=A1*2\nhi there\t2"
        );
        assert_eq!(
            rect_text(&app, 0, a, b, App::value_text, "\n"),
            "1\t2\nhi there\t2"
        );
    }

    /// A copied formula pastes back as a formula, not `#NAME?`: display syntax is converted on the
    /// way in.
    #[test]
    fn a_pasted_formula_is_a_formula_again() {
        let app = sample();
        let text = rect_text(
            &app,
            0,
            Pos::new(0, 0),
            Pos::new(1, 1),
            App::input_text,
            "\n",
        );
        app.enter_range(0, Pos::new(3, 0), &parse_rows(&text), RecalcMode::Document)
            .unwrap();
        assert_eq!(app.input_text(0, Pos::new(3, 1)).unwrap(), "=A1*2");
        assert_eq!(app.value_text(0, Pos::new(3, 1)).unwrap(), "2");
    }

    /// A clipboard from another application arrives with CRLF line endings, and usually a
    /// trailing one.
    #[test]
    fn crlf_lf_and_a_trailing_line_end_parse_the_same() {
        let rows = parse_rows("1\t2\n3\t4");
        assert_eq!(parse_rows("1\t2\r\n3\t4"), rows);
        assert_eq!(parse_rows("1\t2\r\n3\t4\r\n"), rows);
        assert_eq!(rows.len(), 2);
    }

    /// Not a formula at all, or one this build cannot read: kept as its characters.
    #[test]
    fn what_will_not_parse_stays_text() {
        assert_eq!(parse_rows("=(\tplain"), vec![vec!["'=(", "plain"]]);
    }

    #[test]
    fn an_operation_is_the_cell_and_then_what_is_pasted() {
        use Operation::{Add, Divide, Multiply, Subtract};
        let all = [Add, Subtract, Multiply, Divide];
        assert_eq!(all.map(|o| o.of(7.0, 2.0)), [9.0, 5.0, 14.0, 3.5]);
        assert_eq!(all.map(|o| o.applied(2.0)), ["+2", "-2", "*2", "/2"]);
        assert_eq!(
            all.map(|o| o.applied(-2.0)),
            ["+(-2)", "-(-2)", "*(-2)", "/(-2)"]
        );
        assert_eq!(Add.applied(0.0), "+0");
    }
}
