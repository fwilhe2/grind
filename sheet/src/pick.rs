// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The list behind a filter's button: a column's values with a tick each, narrowed by what is
//! typed over it, a search or a [`Condition`], and the filter it makes. A window draws [`Picker::rows`] and forwards the ticks.

use grind_core::locale::Locale;
use grind_core::search::{fold, score};
use grind_core::tr;
use std::collections::BTreeSet;

use crate::condition::{Condition, is_unfinished};
use crate::filter::{Filter, offered};
use crate::model::{CellValue, Document, NumberKind, Pos};

/// How many rows a window draws at once; the rest are said to be there ([`Picker::unlisted`]) and
/// count like any other.
const LISTED: usize = 500;

/// How many letters a loose match takes: fewer are in almost everything.
const LOOSE: usize = 3;

/// One value of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// What [`Picker::tick`] calls it.
    pub at: usize,
    /// The value, or `(empty)`; `empty` says which.
    pub label: &'a str,
    pub empty: bool,
    pub ticked: bool,
}

/// How many of the values the list is about are ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ticked {
    All,
    Some,
    None,
}

struct Value {
    text: String,
    number: Option<f64>,
    /// What is searched.
    folded: String,
    ticked: bool,
}

/// One field's list while it is open.
pub struct Picker {
    /// The filter as it was when the list was opened.
    filter: Filter,
    field: u32,
    values: Vec<Value>,
    /// What the field keeps that its column does not hold just now.
    absent: BTreeSet<String>,
    /// The rows a search finds, by their place in `values`, each with a tick of its own.
    found: Option<Vec<(usize, bool)>>,
    /// What was typed, where it is a condition.
    condition: Option<Condition>,
    /// Whether what was typed stops at an operator.
    unfinished: bool,
    adds: bool,
    locale: Option<Locale>,
    null_date: i64,
    /// Whether the column's numbers are dates or times.
    kind: Option<NumberKind>,
}

impl Picker {
    /// The list of `field`. One nobody has filtered keeps every value it has, so all of them are
    /// ticked, and one with a condition opens with it typed.
    pub(crate) fn open(doc: &Document, sheet: usize, filter: &Filter, field: u32) -> Self {
        let kept = filter.keep.get(&field);
        let values: Vec<Value> = offered(doc, sheet, filter, field)
            .into_iter()
            .map(|value| Value {
                folded: fold(label(&value.text)),
                ticked: kept.is_none_or(|kept| kept.contains(&value.text)),
                text: value.text,
                number: value.number,
            })
            .collect();
        let sheet = &doc.sheets[sheet];
        let mut absent = kept.cloned().unwrap_or_default();
        for value in &values {
            absent.remove(&value.text);
        }
        let col = filter.column(field);
        let kind = (filter.first_data_row()..=filter.end.row)
            .map(|row| Pos::new(row, col))
            .find(|pos| matches!(sheet.get(*pos), CellValue::Number(_)))
            .and_then(|pos| crate::date_kind(sheet, pos));
        let mut picker = Self {
            filter: filter.clone(),
            field,
            values,
            absent,
            found: None,
            condition: None,
            unfinished: false,
            adds: false,
            locale: doc.locale.clone(),
            null_date: doc.null_date,
            kind,
        };
        picker.search(&picker.typed());
        picker
    }

    /// What the search field holds as the list opens: the field's condition, if it has one.
    #[must_use]
    pub fn typed(&self) -> String {
        let spell = |n: f64| {
            let (value, locale) = (CellValue::Number(n), self.locale.as_ref());
            crate::numfmt::general_in(&value, self.kind, self.null_date, locale)
        };
        (self.filter.when.get(&self.field)).map_or_default(|when| when.typed(spell))
    }

    /// What the empty search field says can be typed, with an example of a condition where the
    /// column holds numbers.
    #[must_use]
    pub fn hint(&self) -> String {
        let numbers = self.values.iter().filter(|v| v.number.is_some()).count();
        let example = match self.kind {
            _ if numbers * 2 <= self.values.len() => return tr!("Search").to_owned(),
            Some(NumberKind::Date) => "> 2026-01-01",
            Some(NumberKind::Time) => "> 08:00",
            None => "> 5000",
        };
        tr!("Search, or {example}", example = example)
    }

    /// Narrow the list to what `typed` finds, or show all of it again for nothing. A value holding
    /// every word typed is ticked; under those come the ones holding its letters in order, which
    /// is a guess, so they are not. Capitals and accents make no difference. A condition lists what
    /// it keeps, all ticked.
    pub fn search(&mut self, typed: &str) {
        self.unfinished = is_unfinished(typed);
        self.condition = Condition::read(typed, self.locale.as_ref(), self.null_date);
        if let Some(condition) = &self.condition {
            let keeps =
                |value: &Value| condition.keeps(value.number, &value.text, self.locale.as_ref());
            let kept = self.values.iter().enumerate().filter(|(_, v)| keeps(v));
            self.found = Some(kept.map(|(at, _)| (at, true)).collect());
            return;
        }
        let typed = if self.unfinished {
            String::new()
        } else {
            fold(typed)
        };
        let words: Vec<&str> = typed.split_whitespace().collect();
        if words.is_empty() {
            self.found = None;
            return;
        }
        let mut rows = Vec::new();
        let mut loose = Vec::new();
        let letters: usize = words.iter().map(|word| word.chars().count()).sum();
        for (at, value) in self.values.iter().enumerate() {
            if words.iter().all(|word| value.folded.contains(word)) {
                rows.push((at, true));
            } else if letters >= LOOSE
                && let Some((score, _)) = score(&value.folded, &typed)
            {
                loose.push((score, at));
            }
        }
        // The better guess first, and equal ones in the list's order.
        loose.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        rows.extend(loose.into_iter().map(|(_, at)| (at, false)));
        self.found = Some(rows);
    }

    /// Every row the list is about: its value's place and its tick.
    fn all(&self) -> Box<dyn Iterator<Item = (usize, bool)> + '_> {
        match &self.found {
            Some(found) => Box::new(found.iter().copied()),
            None => Box::new(self.values.iter().map(|value| value.ticked).enumerate()),
        }
    }

    /// The rows to draw, the first 500 of what was found.
    pub fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        self.all().take(LISTED).map(|(at, ticked)| {
            let text = &self.values[at].text;
            Row {
                at,
                label: label(text),
                empty: text.is_empty(),
                ticked,
            }
        })
    }

    /// How many more there are than [`Picker::rows`] gives.
    #[must_use]
    pub fn unlisted(&self) -> usize {
        self.all().count().saturating_sub(LISTED)
    }

    /// Tick the value `at`, or take its tick away.
    pub fn tick(&mut self, at: usize, ticked: bool) {
        match &mut self.found {
            Some(found) => {
                for row in found.iter_mut().filter(|row| row.0 == at) {
                    row.1 = ticked;
                }
            }
            None => {
                if let Some(value) = self.values.get_mut(at) {
                    value.ticked = ticked;
                }
            }
        }
    }

    /// *Select all*: every value the list is about, the ones not drawn too.
    pub fn tick_all(&mut self, ticked: bool) {
        match &mut self.found {
            Some(found) => found.iter_mut().for_each(|row| row.1 = ticked),
            None => self.values.iter_mut().for_each(|v| v.ticked = ticked),
        }
    }

    #[must_use]
    pub fn ticked(&self) -> Ticked {
        let ticked = self.all().filter(|(_, ticked)| *ticked).count();
        match ticked {
            0 => Ticked::None,
            n if n == self.all().count() => Ticked::All,
            _ => Ticked::Some,
        }
    }

    /// Whether *Add to what is shown* means anything: a search for words, in a field that keeps
    /// some values already.
    #[must_use]
    pub fn can_add(&self) -> bool {
        self.filter.keep.contains_key(&self.field)
            && self.found.is_some()
            && self.condition.is_none()
    }

    /// *Add to what is shown*: keep what the field keeps besides what is found and ticked.
    pub fn add(&mut self, adds: bool) {
        self.adds = adds;
    }

    /// Whether [`Picker::apply`] makes a filter.
    #[must_use]
    pub fn can_apply(&self) -> bool {
        self.ticked() != Ticked::None && !self.unfinished
    }

    /// The filter keeping the ticked values in this field, or `None` with nothing ticked, which
    /// would hide every row, or half a condition typed. After a search that is what was found and
    /// ticked, and nothing else unless [`Picker::add`] says so. A condition whose values are all
    /// ticked is kept as itself, so it judges what comes later; every value ticked is no condition
    /// at all.
    #[must_use]
    pub fn apply(&self) -> Option<Filter> {
        if !self.can_apply() {
            return None;
        }
        let mut next = self.clear();
        if let Some(condition) = &self.condition
            && self.ticked() == Ticked::All
        {
            next.when.insert(self.field, condition.clone());
            return Some(next);
        }
        let mut ticks: Vec<bool> = vec![false; self.values.len()];
        for (at, ticked) in self.all() {
            ticks[at] = ticked;
        }
        let adds = self.adds && self.can_add();
        if adds {
            for (tick, value) in ticks.iter_mut().zip(&self.values) {
                *tick |= value.ticked;
            }
        }
        if ticks.iter().all(|ticked| *ticked) {
            return Some(next);
        }
        let mut keep = if adds || self.found.is_none() {
            self.absent.clone()
        } else {
            BTreeSet::new()
        };
        let ticked = self.values.iter().zip(ticks).filter(|(_, ticked)| *ticked);
        keep.extend(ticked.map(|(value, _)| value.text.clone()));
        next.keep.insert(self.field, keep);
        Some(next)
    }

    /// The filter with every value of this field shown again.
    #[must_use]
    pub fn clear(&self) -> Filter {
        let mut next = self.filter.clone();
        next.clear(self.field);
        next
    }
}

/// What a value is called in the list: a blank row would read as a mistake.
fn label(value: &str) -> &str {
    if value.is_empty() {
        tr!("(empty)")
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

    /// A heading over `values`, filtered over all of them, and its list with `keep` ticked.
    fn picker(values: &[&str], keep: Option<&[&str]>) -> Picker {
        let app = App::new();
        for (row, value) in ["Who"].iter().chain(values).enumerate() {
            let value = CellValue::Text((*value).to_owned());
            app.set_cell(0, Pos::new(row as u32, 0), value).unwrap();
        }
        let rows = values.len() as u32;
        let mut filter = Filter::new("f", Pos::new(0, 0), Pos::new(rows, 0));
        if let Some(keep) = keep {
            let keep = keep.iter().map(|value| (*value).to_owned()).collect();
            filter.keep.insert(0, keep);
        }
        app.set_filter(0, Some(filter)).unwrap();
        app.filter_list(0, 0).unwrap().unwrap()
    }

    fn rows(picker: &Picker) -> Vec<(&str, bool)> {
        picker.rows().map(|row| (row.label, row.ticked)).collect()
    }

    fn kept(picker: &Picker) -> Option<Vec<String>> {
        let keep = picker.apply().expect("something is ticked").keep;
        keep.get(&0).map(|keep| keep.iter().cloned().collect())
    }

    const SHOPS: &[&str] = &[
        "Cafe Markt",
        "Bakery",
        "Bücher",
        "",
        "Carla Felder",
        "CAFE To Go",
    ];

    #[test]
    fn a_list_opens_with_what_the_column_shows() {
        let list = picker(SHOPS, None);
        assert_eq!(list.ticked(), Ticked::All);
        assert_eq!(list.rows().next().unwrap().label, "(empty)");
        assert!(list.rows().next().unwrap().empty);
        assert_eq!(kept(&list), None, "everything is no condition");

        let mut list = picker(SHOPS, Some(&["Bakery", "Gone"]));
        assert_eq!(list.ticked(), Ticked::Some);
        assert!(!list.can_add(), "nothing is searched for");
        // A value whose last row went keeps its place in the condition.
        assert_eq!(kept(&list).unwrap(), ["Bakery", "Gone"]);
        list.tick_all(false);
        assert_eq!(list.ticked(), Ticked::None);
        assert!(list.apply().is_none());
        assert_eq!(list.clear().keep.len(), 0);
    }

    #[test]
    fn typing_ticks_what_holds_it_and_offers_what_might() {
        let mut list = picker(SHOPS, None);
        list.search("cafe");
        assert_eq!(
            rows(&list),
            [
                ("Cafe Markt", true),
                ("CAFE To Go", true),
                ("Carla Felder", false)
            ]
        );
        assert_eq!(kept(&list).unwrap(), ["CAFE To Go", "Cafe Markt"]);
        // The words in any order, and one of them not there.
        list.search(" go  cafe");
        assert_eq!(rows(&list), [("CAFE To Go", true)]);
        list.search("bucher");
        assert_eq!(rows(&list), [("Bücher", true)]);
        list.search("BÜCHER");
        assert_eq!(rows(&list), [("Bücher", true)]);
        // Two letters are looked for as they stand.
        list.search("rw");
        assert_eq!(rows(&list), []);
        assert_eq!(list.ticked(), Ticked::None);
        assert!(list.apply().is_none());
        list.search("");
        assert_eq!(list.ticked(), Ticked::All, "as it was before the search");
    }

    #[test]
    fn ticks_made_in_a_search_count_and_stay_in_it() {
        let mut list = picker(SHOPS, None);
        list.search("cafe");
        let at = |list: &Picker, label: &str| {
            let row = list.rows().find(|row| row.label == label);
            row.unwrap().at
        };
        list.tick(at(&list, "Carla Felder"), true);
        list.tick(at(&list, "Cafe Markt"), false);
        assert_eq!(list.ticked(), Ticked::Some);
        let two = ["CAFE To Go", "Carla Felder"];
        assert_eq!(kept(&list).unwrap(), two);
        list.tick_all(true);
        assert_eq!(list.ticked(), Ticked::All);
        assert_eq!(kept(&list).unwrap().len(), 3, "all that was found");
        list.search("");
        list.tick(at(&list, "Bakery"), false);
        assert_eq!(kept(&list).unwrap().len(), SHOPS.len() - 1);
    }

    #[test]
    fn a_second_search_replaces_or_adds() {
        let mut list = picker(SHOPS, Some(&["Bakery", "Gone"]));
        list.search("cafe");
        assert!(list.can_add());
        let found = ["CAFE To Go", "Cafe Markt"];
        assert_eq!(kept(&list).unwrap(), found);
        list.add(true);
        let both = ["Bakery", "CAFE To Go", "Cafe Markt", "Gone"];
        assert_eq!(kept(&list).unwrap(), both);
        // Without a search there is nothing to add to.
        list.search("");
        assert_eq!(kept(&list).unwrap(), ["Bakery", "Gone"]);

        let mut list = picker(SHOPS, None);
        list.search("bakery");
        assert!(!list.can_add(), "everything shows already");
        list.add(true);
        assert_eq!(kept(&list).unwrap(), ["Bakery"]);
    }

    /// A value the list has no room for keeps its state: unticking one of 600 hides one.
    #[test]
    fn what_is_not_listed_is_not_lost() {
        let names: Vec<String> = (0..600).map(|n| format!("Shop {n:03}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut list = picker(&names, None);
        assert_eq!((list.rows().count(), list.unlisted()), (LISTED, 100));
        list.tick(3, false);
        let keep = kept(&list).unwrap();
        assert_eq!(keep.len(), 599);
        assert!(keep.contains(&"Shop 599".to_owned()));
        list.search("shop 59");
        // `Shop 059` … hold both words as well, and `Shop 509` … their letters in order.
        assert_eq!(list.rows().filter(|row| row.ticked).count(), 16);
        assert_eq!((list.rows().count(), list.unlisted()), (24, 0));
        list.search("shop");
        list.tick_all(false);
        list.tick(0, true);
        assert_eq!(kept(&list).unwrap(), ["Shop 000"]);
    }

    /// Amounts and a word under a heading, the days beside them, filtered.
    fn amounts() -> App {
        let app = App::new();
        let rows = [
            ("Amount", "Day"),
            ("1000", "2026-01-01"),
            ("6000", "2026-01-15"),
            ("5000", "2026-02-01"),
            ("open", "2026-02-02"),
        ];
        for (row, (amount, day)) in rows.into_iter().enumerate() {
            for (col, typed) in [amount, day].into_iter().enumerate() {
                let pos = Pos::new(row as u32, col as u32);
                app.enter(0, pos, typed, crate::RecalcMode::Document)
                    .unwrap();
            }
        }
        let filter = Filter::new("f", Pos::new(0, 0), Pos::new(4, 1));
        app.set_filter(0, Some(filter)).unwrap();
        app
    }

    fn list(app: &App, field: u32) -> Picker {
        app.filter_list(0, field).unwrap().unwrap()
    }

    #[test]
    fn a_comparison_lists_what_it_keeps_and_is_kept_itself() {
        let app = amounts();
        let mut amount = list(&app, 0);
        assert_eq!(amount.hint(), "Search, or > 5000");
        assert_eq!(amount.typed(), "");
        amount.search("> 1000");
        assert_eq!(rows(&amount), [("5000", true), ("6000", true)]);
        assert!(!amount.can_add());
        let next = amount.apply().unwrap();
        assert!(next.keep.is_empty());
        app.set_filter(0, Some(next)).unwrap();
        assert_eq!(app.hidden_rows(0).unwrap(), [1, 4]);

        // Opened again it stands there, and taking the text away takes the condition away.
        let mut amount = list(&app, 0);
        assert_eq!(amount.typed(), "> 1000");
        assert_eq!(rows(&amount), [("5000", true), ("6000", true)]);
        assert_eq!(amount.apply().unwrap(), app.filter(0).unwrap().unwrap());
        amount.search("");
        assert_eq!((amount.rows().count(), amount.ticked()), (4, Ticked::All));
        assert!(amount.apply().unwrap().when.is_empty());
        assert!(amount.clear().when.is_empty());

        // The other field's condition stays.
        let mut day = list(&app, 1);
        assert_eq!(day.hint(), "Search, or > 2026-01-01");
        day.search("< 2026-02-01");
        app.set_filter(0, day.apply()).unwrap();
        assert_eq!(app.hidden_rows(0).unwrap(), [1, 3, 4]);
        assert_eq!(list(&app, 1).typed(), "< 2026-02-01");
    }

    #[test]
    fn some_of_what_a_comparison_keeps_is_a_set_of_values() {
        let app = amounts();
        let mut amount = list(&app, 0);
        amount.search(">= 1000");
        let first = amount.rows().next().unwrap().at;
        amount.tick(first, false);
        assert_eq!(kept(&amount).unwrap(), ["5000", "6000"]);
        assert!(amount.apply().unwrap().when.is_empty());
        // One that keeps all there is today judges what comes tomorrow.
        amount.search("<> 7");
        assert_eq!(amount.apply().unwrap().when.len(), 1);
    }

    #[test]
    fn half_a_comparison_lists_everything_and_filters_nothing() {
        let app = amounts();
        let mut amount = list(&app, 0);
        amount.search("> 1000 <");
        assert_eq!(amount.rows().count(), 4);
        assert!(amount.apply().is_none());
        amount.search("> 9000");
        assert_eq!((amount.rows().count(), amount.ticked()), (0, Ticked::None));
        assert!(amount.apply().is_none());
        assert_eq!(picker(SHOPS, None).hint(), "Search");
    }
}
