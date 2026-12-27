// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The rows of the filter dialog's list box: *Select all*, *Add to what is shown* when a search
//! has something to add to, then the values. What is listed, ticked and kept is
//! `grind_sheet::filter::Picker`'s.

use grind_core::{tr, tr_n};
use grind_sheet::filter::{Picker, Ticked};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    On,
    /// Some of what the row speaks for.
    Mixed,
    Off,
    /// A row that only says something.
    Without,
}

#[derive(Clone, Copy)]
enum Means {
    All,
    Add,
    Value(usize),
    More,
}

pub struct FilterList {
    pub picker: Picker,
    adds: bool,
    rows: Vec<(Means, String)>,
}

impl FilterList {
    pub fn new(picker: Picker) -> Self {
        let mut list = Self {
            picker,
            adds: false,
            rows: Vec::new(),
        };
        list.list();
        list
    }

    pub fn search(&mut self, typed: &str) {
        self.picker.search(typed);
        self.list();
    }

    fn list(&mut self) {
        self.rows = vec![(Means::All, tr!("Select all").to_owned())];
        if self.picker.can_add() {
            let add = tr!("Add to what is shown").to_owned();
            self.rows.push((Means::Add, add));
        }
        let values = self.picker.rows();
        self.rows
            .extend(values.map(|row| (Means::Value(row.at), row.label.to_owned())));
        let more = self.picker.unlisted();
        if more > 0 {
            let more = tr_n!(
                "{count} more value, search to find it",
                "{count} more values, search to find them",
                more
            );
            self.rows.push((Means::More, more));
        }
    }

    pub fn labels(&self) -> Vec<String> {
        self.rows.iter().map(|(_, label)| label.clone()).collect()
    }

    /// Every row's tick, in order.
    pub fn ticks(&self) -> Vec<Tick> {
        let on = |on: bool| if on { Tick::On } else { Tick::Off };
        let mut values = self.picker.rows();
        self.rows
            .iter()
            .map(|(means, _)| match means {
                Means::All => match self.picker.ticked() {
                    Ticked::All => Tick::On,
                    Ticked::Some => Tick::Mixed,
                    Ticked::None => Tick::Off,
                },
                Means::Add => on(self.adds),
                Means::Value(_) => on(values.next().is_some_and(|row| row.ticked)),
                Means::More => Tick::Without,
            })
            .collect()
    }

    /// A click or Space on a row.
    pub fn toggle(&mut self, row: usize) {
        let now = self.ticks().get(row).copied();
        match self.rows.get(row) {
            Some((Means::All, _)) => self.picker.tick_all(now != Some(Tick::On)),
            Some((Means::Add, _)) => {
                self.adds = !self.adds;
                self.picker.add(self.adds);
            }
            Some((Means::Value(at), _)) => self.picker.tick(*at, now != Some(Tick::On)),
            Some((Means::More, _)) | None => {}
        }
    }

    /// Whether there is anything to say OK to: nothing ticked would hide every row.
    pub fn is_answer(&self) -> bool {
        self.picker.ticked() != Ticked::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_sheet::{App, CellValue, Filter, Pos};

    fn list(keep: Option<&str>) -> (Filter, FilterList) {
        let app = App::new();
        for (row, text) in ["Shop", "Bakery", "Grocer", "Baker"].iter().enumerate() {
            let value = CellValue::Text((*text).to_owned());
            app.set_cell(0, Pos::new(row as u32, 0), value).unwrap();
        }
        let mut filter = Filter::new("f", Pos::new(0, 0), Pos::new(3, 0));
        if let Some(keep) = keep {
            filter.keep.insert(0, [keep.to_owned()].into());
        }
        let cells = app.get_viewport(0, 0..4, 0..1).unwrap();
        let picker = Picker::new(&cells, &filter, 0, None);
        (filter, FilterList::new(picker))
    }

    #[test]
    fn the_first_row_ticks_every_value() {
        let (filter, mut list) = list(None);
        assert_eq!(list.labels(), ["Select all", "Baker", "Bakery", "Grocer"]);
        assert_eq!(list.ticks(), [Tick::On; 4]);
        list.toggle(1);
        assert_eq!(list.ticks(), [Tick::Mixed, Tick::Off, Tick::On, Tick::On]);
        list.toggle(0);
        assert_eq!(list.ticks(), [Tick::On; 4]);
        list.toggle(0);
        assert_eq!(list.ticks(), [Tick::Off; 4]);
        assert!(!list.is_answer());
        list.toggle(3);
        list.toggle(99);
        let next = list.picker.apply(&filter).unwrap();
        assert_eq!(next.keep[&0], ["Grocer".to_owned()].into());
    }

    #[test]
    fn a_search_in_a_filtered_field_offers_to_add() {
        let (filter, mut list) = list(Some("Grocer"));
        list.search("bak");
        let labels = ["Select all", "Add to what is shown", "Baker", "Bakery"];
        assert_eq!(list.labels(), labels);
        assert_eq!(list.ticks(), [Tick::On, Tick::Off, Tick::On, Tick::On]);
        assert_eq!(list.picker.apply(&filter).unwrap().keep[&0].len(), 2);
        list.toggle(1);
        assert_eq!(list.ticks()[1], Tick::On);
        assert!(list.picker.apply(&filter).unwrap().keep.is_empty());
    }
}
