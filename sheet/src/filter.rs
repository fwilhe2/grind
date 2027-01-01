// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The autofilter: `table:database-range` and its `table:filter` (ODF 1.4 Part 3 §9.4).
//!
//! One filter per sheet, over one rectangle, keeping a set of values per column — the shape
//! `sheet/tests/data/samples/table.fods` uses and every dropdown offers: `table:filter-condition`
//! with `table:operator="="` and `table:filter-set-item` children. Any other condition (`<`,
//! `begins-with`, top-10) is dropped on reading rather than half-applied.
//!
//! Which rows are hidden is derived, never stored. A file says it twice — the conditions, and
//! `table:visibility="filter"` on each excluded row — so [`Filter::hides`] answers from the
//! conditions, the writer paints the attribute from that, and the reader ignores it.
//! `filter_matches_libreoffice` (`sheet/tests/filter.rs`) holds the computed rows to the ones
//! LibreOffice marked. Matching is exact, on display text: set membership needs no collation.

use grind_core::tr;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use crate::condition::{Condition, Test};
use crate::formula::value::{Value, nearly};
use crate::model::{CellValue, Document, Pos, Sheet};
pub use crate::numfmt::Op;
pub use crate::pick::{Picker, Row, Ticked};
use crate::sort::Places;
use crate::validation::order_of;

/// A value a field's column holds.
pub(crate) struct Offered {
    /// What it shows, which [`Filter::keep`] matches.
    pub(crate) text: String,
    /// The number it shows, which [`Filter::when`] compares.
    pub(crate) number: Option<f64>,
}

/// The distinct values a field's column holds, in the order a dropdown lists them, including the
/// ones currently hidden, the heading excluded. First the values of the list the column's cells
/// take theirs from, in its order ([`order_of`]). Of the others the empty cell comes first, then
/// numbers (dates and times among them) by value, then everything else as a sort orders it in the
/// document's locale (`doc/sort.md`), so `ä` lists with `a` — numbers by their text would put
/// `2,250.00 €` before `220.00 €`.
pub(crate) fn offered(doc: &Document, sheet: usize, filter: &Filter, field: u32) -> Vec<Offered> {
    let listed = order_of(
        doc,
        sheet,
        filter.column(field),
        filter.first_data_row()..=filter.end.row,
    )
    .unwrap_or_default();
    let texts = (listed.iter().enumerate()).filter_map(|(at, value)| match value {
        Value::Text(text) => Some((at, text.clone())),
        _ => None,
    });
    let places = Places::new(texts, false);
    let place = |value: &CellValue| match value {
        CellValue::Text(text) => places.of(text),
        CellValue::Number(n) => (listed.iter())
            .position(|one| matches!(one, Value::Number(listed) if nearly(*listed, *n))),
        CellValue::Bool(b) => listed.iter().position(|one| *one == Value::Bool(*b)),
        CellValue::Empty => None,
    };
    let sheet = &doc.sheets[sheet];
    let locale = doc.locale.as_ref();
    let collator = crate::sort::collator(locale, false);
    let col = filter.column(field);
    // Near the order wanted, which spares the collator most of its comparisons.
    let mut distinct: BTreeMap<String, (usize, u8, f64, Option<f64>)> = BTreeMap::new();
    for row in filter.first_data_row()..=filter.end.row {
        let pos = Pos::new(row, col);
        let text = crate::render_in(sheet, pos, doc.null_date, locale);
        let empty = text.is_empty();
        distinct.entry(text).or_insert_with(|| {
            let value = sheet.get(pos);
            let number = number_shown(sheet, pos, &value);
            let (kind, n) = match value {
                _ if empty => (0, 0.0),
                CellValue::Number(n) => (1, n),
                _ => (2, 0.0),
            };
            let place = place(&value).filter(|_| !empty);
            (place.unwrap_or(usize::MAX), kind, n, number)
        });
    }
    let mut values: Vec<_> = distinct.into_iter().collect();
    values.sort_by(|(a, x), (b, y)| {
        x.0.cmp(&y.0)
            .then(x.1.cmp(&y.1))
            .then(x.2.total_cmp(&y.2))
            .then_with(|| collator.compare(a, b))
            .then_with(|| a.cmp(b))
    });
    (values.into_iter())
        .map(|(text, (_, _, _, number))| Offered { text, number })
        .collect()
}

/// The number a cell shows, for a comparison.
fn number_shown(sheet: &Sheet, pos: Pos, value: &CellValue) -> Option<f64> {
    match value {
        CellValue::Number(n) => Some(sheet.format(pos).map_or(*n, |format| format.as_shown(*n))),
        CellValue::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// An autofilter over a rectangle of one sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    /// `table:name`, kept as given; LibreOffice calls an unnamed autofilter
    /// `__Anonymous_Sheet_DB__0`.
    pub name: String,
    /// `table:target-range-address`, header row included, both ends inclusive.
    pub start: Pos,
    pub end: Pos,
    /// `table:contains-header`: [`Filter::start`]'s row is a heading and never hidden, even though
    /// its text is not among the values kept.
    pub contains_header: bool,
    /// `table:display-filter-buttons` — whether the dropdown buttons are drawn.
    pub buttons: bool,
    /// The values each field keeps, by field number from [`Filter::start`]'s column (§9.4's
    /// `table:field-number`). A field with no entry is unfiltered; the empty string keeps empty
    /// cells.
    pub keep: BTreeMap<u32, BTreeSet<String>>,
    /// The comparison each field keeps by, the same way. A field with values as well keeps what
    /// both allow.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub when: BTreeMap<u32, Condition>,
    /// The fields the file keeps by something not read — a colour, a pattern, the top ten — which
    /// hides nothing here and which writing this filter would lose.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unread: BTreeSet<u32>,
}

/// LibreOffice's name for an unnamed autofilter, which `grind sheet filter` writes too.
pub const ANONYMOUS: &str = "__Anonymous_Sheet_DB__0";

impl Filter {
    /// The filter Data ▸ Filter turns on over `start..=end`: the selection, or from a single cell
    /// the used table from there to the sheet's last used row and column (`used` is
    /// [`crate::App::used_extent`]). `Err` with the sentence to say when there is no heading with
    /// a row under it.
    pub fn over_selection(
        start: Pos,
        end: Pos,
        used: (u32, u32),
    ) -> std::result::Result<Self, &'static str> {
        let end = if start == end {
            Pos::new(used.0.saturating_sub(1), used.1.saturating_sub(1))
        } else {
            end
        };
        if end.row > start.row && end.col >= start.col {
            Ok(Self::new(ANONYMOUS, start, end))
        } else {
            Err(tr!("Select the rows to filter, including their headings."))
        }
    }

    /// A filter over `start..=end` that hides nothing yet.
    pub fn new(name: impl Into<String>, start: Pos, end: Pos) -> Self {
        Self {
            name: name.into(),
            start,
            end,
            contains_header: true,
            buttons: true,
            keep: BTreeMap::new(),
            when: BTreeMap::new(),
            unread: BTreeSet::new(),
        }
    }

    /// Every row of this field shows again.
    pub fn clear(&mut self, field: u32) {
        self.keep.remove(&field);
        self.when.remove(&field);
        self.unread.remove(&field);
    }

    /// Whether the file keeps some rows by this field, read or not: what a filled button says.
    #[must_use]
    pub fn is_filtered(&self, field: u32) -> bool {
        self.judges(field) || self.unread.contains(&field)
    }

    fn judges(&self, field: u32) -> bool {
        self.keep.contains_key(&field) || self.when.contains_key(&field)
    }

    /// What of this filter is not read, for a refusal to say; `None` when all of it is.
    pub(crate) fn unread_said(&self) -> Option<String> {
        let columns: Vec<String> = (self.unread.iter())
            .map(|field| crate::formula::lex::column_name(self.column(*field)))
            .collect();
        (!columns.is_empty()).then(|| {
            tr!(
                "the filter's condition on column {columns}, which grind does not read",
                columns = columns.join(", ")
            )
        })
    }

    /// The sheet column a field number names.
    #[must_use]
    pub fn column(&self, field: u32) -> u32 {
        self.start.col.saturating_add(field)
    }

    /// The first row the filter may hide — past the heading, if there is one.
    #[must_use]
    pub fn first_data_row(&self) -> u32 {
        if self.contains_header {
            self.start.row.saturating_add(1)
        } else {
            self.start.row
        }
    }

    /// Whether this row is excluded: inside the range, with at least one field's value not among
    /// the ones it keeps (conditions are an and, §9.4's `table:filter-and`). Values are matched as
    /// shown in `locale`, so a German document's `1234,5` matches what a German LibreOffice saved.
    #[must_use]
    pub fn hides(
        &self,
        sheet: &Sheet,
        row: u32,
        null_date: i64,
        locale: Option<&crate::locale::Locale>,
    ) -> bool {
        if row < self.first_data_row() || row > self.end.row {
            return false;
        }
        let judged = |field: &u32| {
            let pos = Pos::new(row, self.column(*field));
            (pos.col <= self.end.col).then_some(pos)
        };
        let shown = |pos| crate::render_in(sheet, pos, null_date, locale);
        self.keep
            .iter()
            .any(|(field, keep)| judged(field).is_some_and(|pos| !keep.contains(&shown(pos))))
            || self.when.iter().any(|(field, when)| {
                judged(field).is_some_and(|pos| {
                    let number = number_shown(sheet, pos, &sheet.get(pos));
                    !when.keeps(number, &shown(pos), locale)
                })
            })
    }

    /// Whether writing to this cell could change which rows are hidden. The splicing writer asks,
    /// because `table:visibility` is on the row.
    #[must_use]
    pub fn affects(&self, pos: Pos) -> bool {
        pos.row >= self.first_data_row()
            && pos.row <= self.end.row
            && pos.col >= self.start.col
            && self.judges(pos.col - self.start.col)
    }

    /// Every row this filter hides, in order.
    #[must_use]
    pub fn hidden_rows(
        &self,
        sheet: &Sheet,
        null_date: i64,
        locale: Option<&crate::locale::Locale>,
    ) -> Vec<u32> {
        if self.keep.is_empty() && self.when.is_empty() {
            return Vec::new();
        }
        (self.first_data_row()..=self.end.row)
            .filter(|row| self.hides(sheet, *row, null_date, locale))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CellValue;

    fn sheet() -> Sheet {
        let mut sheet = Sheet::new("Sheet1");
        for (row, product) in ["Product", "Chair", "Desk", "Lamp"].iter().enumerate() {
            sheet.set(
                Pos::new(row as u32, 1),
                CellValue::Text((*product).to_owned()),
            );
        }
        sheet
    }

    fn filter(keep: &[&str]) -> Filter {
        let mut filter = Filter::new("f", Pos::new(0, 1), Pos::new(3, 1));
        filter
            .keep
            .insert(0, keep.iter().map(|s| (*s).to_owned()).collect());
        filter
    }

    /// The rule, in one: a value in the set stays, one that is not goes, and the heading is
    /// never judged even though its own text is not in the set.
    #[test]
    fn a_row_survives_when_every_field_is_one_of_the_kept_values() {
        let (sheet, filter) = (sheet(), filter(&["Chair", "Desk"]));
        assert_eq!(filter.hidden_rows(&sheet, 0, None), vec![3]);
        assert!(!filter.hides(&sheet, 0, 0, None), "the heading row");
        // Past the range: outside a filter's business entirely.
        assert!(!filter.hides(&sheet, 9, 0, None));
    }

    /// `kb/filter.fods` has dropdowns and nothing chosen, and must hide nothing.
    #[test]
    fn a_filter_with_no_conditions_hides_nothing() {
        let mut filter = filter(&[]);
        filter.keep.clear();
        assert!(
            filter.hidden_rows(&sheet(), 0, None).is_empty(),
            "{:?}",
            filter.hidden_rows(&sheet(), 0, None)
        );
    }

    /// An empty cell is the value `""`, LibreOffice's "(empty)", so the sample's totals row
    /// survives its own filter.
    #[test]
    fn the_empty_string_keeps_empty_cells() {
        let mut sheet = sheet();
        sheet.set(Pos::new(2, 1), CellValue::Empty);
        assert_eq!(filter(&["Chair", ""]).hidden_rows(&sheet, 0, None), vec![3]);
        assert_eq!(filter(&["Chair"]).hidden_rows(&sheet, 0, None), vec![2, 3]);
    }

    /// Two fields are an `and`: a row has to satisfy both to stay.
    #[test]
    fn every_condition_has_to_hold() {
        let mut sheet = sheet();
        for row in 1..4u32 {
            sheet.set(Pos::new(row, 2), CellValue::Text("Office".to_owned()));
        }
        sheet.set(Pos::new(2, 2), CellValue::Text("Home".to_owned()));
        let mut filter = filter(&["Chair", "Desk", "Lamp"]);
        filter.end.col = 2;
        filter.keep.insert(1, ["Office".to_owned()].into());
        assert_eq!(filter.hidden_rows(&sheet, 0, None), vec![2]);
    }

    #[test]
    fn a_filter_over_one_cell_takes_the_used_table_and_over_one_row_nothing() {
        let (a1, c9) = (Pos::new(0, 0), Pos::new(8, 2));
        let whole = Filter::over_selection(a1, a1, (9, 3)).unwrap();
        assert_eq!((whole.start, whole.end), (a1, c9));
        assert_eq!(whole.name, ANONYMOUS);
        let picked = Filter::over_selection(a1, Pos::new(3, 1), (9, 3)).unwrap();
        assert_eq!(picked.end, Pos::new(3, 1), "the selection as it was made");
        assert!(Filter::over_selection(a1, Pos::new(0, 2), (9, 3)).is_err());
        assert!(
            Filter::over_selection(a1, a1, (1, 1)).is_err(),
            "a lone heading"
        );
    }

    /// The rows a filter reaches are the ones it may hide, and the columns the ones it keeps
    /// values of.
    #[test]
    fn a_write_affects_a_filter_where_it_judges() {
        let mut filter = filter(&["Desk"]);
        filter.start.col = 0;
        filter.keep = [(1, BTreeSet::from(["Desk".to_owned()]))].into();
        let affects = |filter: &Filter, row, col| filter.affects(Pos::new(row, col));
        for (row, col, does) in [
            (0, 1, false),
            (1, 1, true),
            (3, 1, true),
            (4, 1, false),
            (2, 0, false),
            (2, 2, false),
        ] {
            assert_eq!(affects(&filter, row, col), does, "row {row}, column {col}");
        }
        filter.start.col = 1;
        assert!(affects(&filter, 1, 2) && !affects(&filter, 1, 1) && !affects(&filter, 1, 0));

        // With no heading the first row is judged as any other.
        assert_eq!(filter.first_data_row(), 1);
        filter.contains_header = false;
        assert_eq!(filter.first_data_row(), 0);
        assert!(affects(&filter, 0, 2));
        filter.keep = [(0, BTreeSet::from(["Desk".to_owned()]))].into();
        assert_eq!(filter.hidden_rows(&sheet(), 0, None), [0, 1, 3]);
    }

    /// Each value once, the empty cell first, numbers by value whatever their text, then words in
    /// their language's order; the heading and what stands past the range are not among them.
    #[test]
    fn values_are_offered_in_the_order_people_look_for_them() {
        let app = crate::App::new();
        let column: [crate::CellValue; 10] = [
            "Heading".into(),
            "b".into(),
            10.0.into(),
            "ä".into(),
            CellValue::Empty,
            9.0.into(),
            "a".into(),
            (-1.0).into(),
            "b".into(),
            "outside".into(),
        ];
        for (row, value) in column.into_iter().enumerate() {
            app.set_cell(0, Pos::new(row as u32, 1), value).unwrap();
        }
        let mut filter = Filter::new("f", Pos::new(0, 1), Pos::new(8, 1));
        let offer = |filter: &Filter| {
            let doc = &app.state.read().unwrap().doc;
            let values = offered(doc, 0, filter, 0);
            values.into_iter().map(|v| v.text).collect::<Vec<_>>()
        };
        assert_eq!(offer(&filter), ["", "-1", "9", "10", "a", "ä", "b"]);
        filter.contains_header = false;
        assert_eq!(offer(&filter).last().unwrap(), "Heading");
    }

    /// `doc/ods-format.md` §5.5: a number is compared as its format rounds it.
    #[test]
    fn a_number_is_compared_as_it_is_shown() {
        use crate::numfmt::{Kind, preset};
        let null_date = crate::formula::date::DEFAULT_NULL_DATE;
        let (percent, date) = (Kind::Percentage, Kind::Date);
        for (n, format, shown) in [
            (0.124, preset(percent, 0, false, ""), 0.12),
            (-1.005_1, preset(Kind::Number, 2, false, ""), -1.01),
            (1_234.4, preset(Kind::Number, 0, true, ""), 1_234.0),
            (46_023.5, preset(date, 0, false, ""), 46_023.5),
        ] {
            assert!((format.as_shown(n) - shown).abs() < 1e-12, "{n} as {shown}");
        }
        let app = crate::App::new();
        for (row, n) in [4_999.6, 5_000.4, 5_001.0].into_iter().enumerate() {
            let pos = Pos::new(row as u32 + 1, 0);
            app.set_cell(0, pos, CellValue::Number(n)).unwrap();
            let format = preset(Kind::Number, 0, true, "");
            app.set_format(0, pos, pos, Some(format)).unwrap();
        }
        let mut filter = Filter::new("f", Pos::new(0, 0), Pos::new(3, 0));
        let mut hidden = |typed: &str| {
            let when = Condition::read(typed, None, null_date).unwrap();
            filter.when.insert(0, when);
            app.set_filter(0, Some(filter.clone())).unwrap();
            app.hidden_rows(0).unwrap()
        };
        assert_eq!(hidden("> 5000"), [1, 2]);
        assert_eq!(hidden("= 5000"), [3]);
        assert_eq!(hidden("< 5000"), [1, 2, 3]);
    }
}
