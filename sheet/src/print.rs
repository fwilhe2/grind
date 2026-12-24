// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a sheet prints of itself and on what page, as the file says it (`doc/ods-format.md` §3.8).
//! Where its pages end is a printer's question (`grind-print`), since it needs a font.

use std::collections::{BTreeMap, BTreeSet};

use grind_core::page::PageGeometry;
use serde::{Deserialize, Serialize};

use crate::formula::lex::Axis;
use crate::formula::rows::{self, Edit, Line};
use crate::model::{Pos, Sheet};
use crate::style::CellStyle;
use crate::{MAX_COLS, MAX_ROWS};

/// A sheet's own half of it: which cells print, what repeats, and where a page has to start.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Print {
    /// `table:print-ranges`, corner to corner, each on pages of its own. None is the whole sheet.
    pub ranges: Vec<(Pos, Pos)>,
    /// `table:print="false"`: a sheet with no range does not print.
    pub withheld: bool,
    /// The first and last row printed again on every page after theirs
    /// (`table:table-header-rows`).
    pub repeat_rows: Option<(u32, u32)>,
    /// The same of columns.
    pub repeat_cols: Option<(u32, u32)>,
    /// The rows a page starts at whatever fits (`fo:break-before="page"`).
    pub row_breaks: BTreeSet<u32>,
    pub col_breaks: BTreeSet<u32>,
    /// `style:master-page-name` on the table's style: a key of
    /// [`Document::page_styles`](crate::Document::page_styles).
    pub page: Option<String>,
}

/// The addresses in a list of them: apart at each space outside a quoted sheet name.
pub(crate) fn addresses(list: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    list.split(move |c: char| {
        quoted ^= c == '\'';
        !quoted && c.is_whitespace()
    })
    .filter(|one| !one.is_empty())
}

/// One of `table:print-ranges`' addresses, a whole column or row reaching to the sheet's end.
pub(crate) fn print_range(address: &str) -> Option<(Pos, Pos)> {
    let reference = crate::a1::parse_bracketed(&format!("[{address}]")).ok()?;
    let start = &reference.start;
    let end = reference.end.as_ref().unwrap_or(start);
    let index = |axis: &Option<Axis>, or: u32| axis.as_ref().map_or(or, |axis| axis.index);
    let rows = [index(&start.row, 0), index(&end.row, MAX_ROWS - 1)];
    let cols = [index(&start.col, 0), index(&end.col, MAX_COLS - 1)];
    Some((
        Pos::new(rows[0].min(rows[1]), cols[0].min(cols[1])),
        Pos::new(rows[0].max(rows[1]), cols[0].max(cols[1])),
    ))
}

impl Print {
    /// It after rows or columns were put in or taken out: each run follows the rule for
    /// references, and goes with the last of its lines.
    pub(crate) fn moved(&self, edit: Edit) -> Self {
        let mut out = self.clone();
        let run = |run: Option<(u32, u32)>| run.and_then(|(a, b)| rows::range(a, b, edit));
        let breaks =
            |at: &BTreeSet<u32>| at.iter().filter_map(|i| rows::single(*i, edit)).collect();
        match edit.line() {
            Line::Row => {
                out.repeat_rows = run(self.repeat_rows);
                out.row_breaks = breaks(&self.row_breaks);
            }
            Line::Col => {
                out.repeat_cols = run(self.repeat_cols);
                out.col_breaks = breaks(&self.col_breaks);
            }
        }
        out.ranges = (self.ranges.iter())
            .filter_map(|&(start, end)| {
                Some(match edit.line() {
                    Line::Row => {
                        let (first, last) = rows::range(start.row, end.row, edit)?;
                        (Pos::new(first, start.col), Pos::new(last, end.col))
                    }
                    Line::Col => {
                        let (first, last) = rows::range(start.col, end.col, edit)?;
                        (Pos::new(start.row, first), Pos::new(end.row, last))
                    }
                })
            })
            .collect();
        out
    }
}

/// What a sheet prints on: the page style its table names, or the one named `Default`.
#[derive(Clone, Debug, PartialEq)]
pub struct Printing {
    pub print: Print,
    /// The name of the page style, by which the numbers of a run of sheets go on.
    pub name: String,
    pub page: PageStyle,
}

impl Printing {
    pub(crate) fn of(sheet: &Sheet, styles: &BTreeMap<String, PageStyle>) -> Self {
        let own = sheet.print().page.as_deref();
        let name = own.filter(|name| styles.contains_key(*name));
        let name = name.unwrap_or("Default");
        Printing {
            print: sheet.print().clone(),
            name: name.to_owned(),
            page: styles
                .get(name)
                .map_or_else(PageStyle::built_in, Clone::clone),
        }
    }
}

/// A master page and its page layout, read for printing and never written.
#[derive(Clone, Debug, PartialEq)]
pub struct PageStyle {
    pub geometry: PageGeometry,
    pub scale: Scale,
    /// `style:print-page-order="ltr"`: across and then down.
    pub across_first: bool,
    /// Centred between the side margins, and between the top and bottom ones.
    pub centred: (bool, bool),
    pub shows: Shows,
    /// The number of the first page of a sheet that changes to this style; `None` counts on.
    pub first_page: Option<u32>,
    /// How its pages are numbered (`style:num-format`): `1`, `i`, `A`.
    pub number_format: String,
    pub header: Option<Marginal>,
    pub footer: Option<Marginal>,
}

impl PageStyle {
    /// LibreOffice's own, where a file has none: the sheet's name above and the page's number below.
    fn built_in() -> Self {
        let marginal = |pieces: Vec<Said>| Marginal {
            height: 7.5,
            fixed: false,
            spacing: 2.5,
            left: 0.0,
            right: 0.0,
            regions: Regions {
                center: vec![pieces.into_iter().map(Piece::plain).collect()],
                ..Regions::default()
            },
            first: None,
            even: None,
        };
        PageStyle {
            header: Some(marginal(vec![Said::SheetName])),
            footer: Some(marginal(vec![Said::Text("Page ".to_owned()), Said::Page])),
            ..PageStyle::default()
        }
    }
}

impl Default for PageStyle {
    fn default() -> Self {
        PageStyle {
            geometry: PageGeometry::a4(),
            scale: Scale::Percent(100),
            across_first: false,
            centred: (false, false),
            shows: Shows::default(),
            first_page: Some(1),
            number_format: "1".to_owned(),
            header: None,
            footer: None,
        }
    }
}

/// How big everything on a page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    Percent(u32),
    /// As big as a print range can be on this many pages, up to its own size.
    Pages(u32),
    /// As big as it can be on so many pages across and down, `None` being any number.
    Across(Option<u32>, Option<u32>),
}

/// What is printed beside the cells (`style:print`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shows {
    pub grid: bool,
    /// The column letters and row numbers.
    pub headings: bool,
    pub charts: bool,
    pub zeros: bool,
}

impl Default for Shows {
    fn default() -> Self {
        Shows {
            grid: false,
            headings: false,
            charts: true,
            zeros: true,
        }
    }
}

/// A header or a footer, its lengths in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub struct Marginal {
    /// What it takes of the page, [`Marginal::spacing`] included: at least, or exactly when
    /// [`Marginal::fixed`].
    pub height: f64,
    pub fixed: bool,
    /// Between it and the cells.
    pub spacing: f64,
    pub left: f64,
    pub right: f64,
    pub regions: Regions,
    /// What the first page of a run of pages on this style says instead.
    pub first: Option<Regions>,
    /// What an even page says instead.
    pub even: Option<Regions>,
}

/// The three parts of a header, each its paragraphs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Regions {
    pub left: Vec<Vec<Piece>>,
    pub center: Vec<Vec<Piece>>,
    pub right: Vec<Vec<Piece>>,
}

/// A run of a header's text and how it looks: a cell style's font size, weight, slant, colour and
/// lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub said: Said,
    pub style: CellStyle,
}

impl Piece {
    fn plain(said: Said) -> Self {
        Piece {
            said,
            style: CellStyle::default(),
        }
    }
}

/// What a piece says: text, or something the page it is on fills in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Text(String),
    SheetName,
    Page,
    Pages,
    Title,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the lengths of the names before a space.
    #[test]
    fn a_list_of_addresses_parts_at_the_spaces_outside_quotes() {
        for list in ["A.B1 'My own sheet'.C1:.D2  E.F1", "AB.B1 'It''s'.C1 E.F1"] {
            let apart: Vec<_> = addresses(list).collect();
            assert_eq!(apart.len(), 3, "{list}");
            assert!(
                apart[1].starts_with('\'') && apart[1].contains("'.C1"),
                "{list}"
            );
        }
    }
}
