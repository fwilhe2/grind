// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Spelling in a spreadsheet (`doc/spelling.md`): what a word is is `grind_core::spell`'s,
//! re-exported; which cells are prose is this: text somebody typed — a heading, a label, a note.
//! Numbers, dates and booleans have no words, and a formula's result is data, so a text cell with
//! a formula is never checked.

pub use grind_core::spell::{GUESS_SAMPLE, Lexicon, normalise};

use crate::a1;
use crate::model::{Document, Pos, Sheet};

/// One word a [`Lexicon`] does not know, and its cell. `offset` and `len` count characters into
/// the cell's text, as [`crate::App::input_text`] shows it and [`crate::App::correct`] takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misspelling {
    pub sheet: usize,
    pub pos: Pos,
    pub offset: usize,
    pub len: usize,
    pub word: String,
}

impl Misspelling {
    /// `Sheet1.B12` — the cell, as `grind sheet get`, a go-to box and a problems pane take it.
    #[must_use]
    pub fn address(&self, sheet_name: &str) -> String {
        a1::format(Some(sheet_name), self.pos)
    }
}

/// The words of `text` that `lexicon` does not know, as `(range, word)` in characters, beyond what
/// `grind_core::spell` skips.
pub fn unknown(text: &str, lexicon: &dyn Lexicon) -> Vec<(std::ops::Range<usize>, String)> {
    grind_core::spell::unknown(text, &[], lexicon)
}

/// Every misspelt word on one sheet in reading order, or only within `within`'s corners,
/// inclusive.
pub(crate) fn check_sheet(
    sheet: usize,
    s: &Sheet,
    within: Option<(Pos, Pos)>,
    lexicon: &dyn Lexicon,
) -> Vec<Misspelling> {
    let inside = |pos: Pos| {
        within.is_none_or(|(start, end)| {
            (start.row..=end.row).contains(&pos.row) && (start.col..=end.col).contains(&pos.col)
        })
    };
    s.text_cells()
        .into_iter()
        .filter(|(pos, _)| inside(*pos))
        .flat_map(|(pos, text)| {
            unknown(&text, lexicon)
                .into_iter()
                .map(move |(range, word)| Misspelling {
                    sheet,
                    pos,
                    offset: range.start,
                    len: range.len(),
                    word,
                })
        })
        .collect()
}

/// The first [`GUESS_SAMPLE`] checkable words, sheet by sheet in reading order, for a guess at the
/// language. A cell of one word is a label or a code, counted once however often it recurs: a
/// column of `en` is a list of locales, not Spanish.
#[must_use]
pub fn sample(doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    let mut labels = std::collections::HashSet::new();
    for s in &doc.sheets {
        for (_, text) in s.text_cells() {
            let words = grind_core::spell::candidates(&text, &[]);
            if let [(_, word)] = words.as_slice()
                && !labels.insert(word.clone())
            {
                continue;
            }
            for (_, word) in words {
                out.push(word);
                if out.len() == GUESS_SAMPLE {
                    return out;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{App, CellValue, RecalcMode};
    use std::sync::Arc;

    /// A lexicon over a fixed list, lower-casing the way Hunspell accepts a capitalised word at
    /// the start of a sentence.
    struct List(&'static [&'static str]);

    impl Lexicon for List {
        fn knows(&self, word: &str) -> bool {
            self.0.contains(&word) || self.0.contains(&word.to_lowercase().as_str())
        }
        fn suggest(&self, word: &str) -> Vec<String> {
            self.0
                .iter()
                .filter(|w| w.len() == word.len() && w.chars().next() == word.chars().next())
                .map(|w| (*w).to_owned())
                .collect()
        }
        fn language(&self) -> &'static str {
            "en-US"
        }
    }

    const WORDS: &[&str] = &["total", "received", "receive", "we", "the", "goods"];

    fn app(cells: &[(&str, &str)]) -> App {
        let app = App::new();
        for (address, input) in cells {
            app.enter(0, at(address), input, RecalcMode::Document)
                .unwrap();
        }
        app
    }

    fn at(a: &str) -> Pos {
        let app = App::new();
        crate::a1::resolve(&app, &crate::a1::parse(a).unwrap())
            .unwrap()
            .1
    }

    #[test]
    fn only_typed_text_is_checked_never_a_number_a_date_or_a_formula() {
        let app = app(&[
            ("A1", "Totl recieved"),
            ("A2", "42"),
            ("A3", "2026-10-10"),
            ("A4", "=\"wrogn\""),
            ("B1", "We recieve the goods"),
            ("B2", "ODF https://exmaple.org e.g."),
        ]);
        assert!(
            app.misspellings(None, None).unwrap().is_empty(),
            "nothing attached"
        );
        app.set_lexicon(Some(Arc::new(List(WORDS))));
        let found: Vec<(String, usize, String)> = app
            .misspellings(None, None)
            .unwrap()
            .into_iter()
            .map(|m| (m.address("Sheet1"), m.offset, m.word))
            .collect();
        assert_eq!(
            found,
            [
                ("Sheet1.A1".to_owned(), 0, "Totl".to_owned()),
                ("Sheet1.A1".to_owned(), 5, "recieved".to_owned()),
                ("Sheet1.B1".to_owned(), 3, "recieve".to_owned()),
            ]
        );
        let within = |sheet, a: (u32, u32), b: (u32, u32)| {
            let area = (Pos::new(a.0, a.1), Pos::new(b.0, b.1));
            app.misspellings(sheet, Some(area)).unwrap().len()
        };
        assert_eq!(within(None, (0, 1), (3, 1)), 1, "column B alone");
        assert_eq!(within(Some(0), (0, 0), (0, 0)), 2);
        assert_eq!(within(Some(0), (1, 0), (3, 5)), 0);
        app.add_sheet("Other").unwrap();
        app.enter(1, Pos::new(0, 0), "Totl", RecalcMode::Document)
            .unwrap();
        assert_eq!(app.misspellings(Some(0), None).unwrap().len(), 3);
        assert_eq!(app.misspellings(Some(1), None).unwrap().len(), 1);
        app.remove_sheet(1).unwrap();
        assert_eq!(app.spelling_language().as_deref(), Some("en-US"));
        assert_eq!(app.suggest("recieve"), ["receive"]);
        let report = app.lint(&grind_core::lint::Options::default());
        let misspelt: Vec<&str> = report
            .diagnostics
            .iter()
            .filter(|d| d.rule == "misspelt")
            .map(|d| d.at.as_str())
            .collect();
        assert_eq!(misspelt, ["Sheet1.A1", "Sheet1.A1", "Sheet1.B1"]);
    }

    #[test]
    fn the_viewport_carries_the_ranges_a_shell_underlines_and_nothing_when_off() {
        let app = app(&[("A1", "Totl recieved"), ("B1", "the goods")]);
        let view = |app: &App| app.get_viewport(0, 0..2, 0..2).unwrap();
        assert!(
            view(&app).misspelt(0, 0).is_empty(),
            "{:?}",
            view(&app).misspelt(0, 0)
        );
        app.set_lexicon(Some(Arc::new(List(WORDS))));
        assert_eq!(view(&app).misspelt(0, 0), [0..4, 5..13]);
        assert!(
            view(&app).misspelt(0, 1).is_empty(),
            "{:?}",
            view(&app).misspelt(0, 1)
        );
        app.set_lexicon(None);
        assert!(view(&app).misspelt(0, 0).is_empty(), "off is off");
        assert_eq!(app.spelling_language(), None);
    }

    #[test]
    fn a_correction_is_one_undo_stays_text_and_refuses_a_stale_word() {
        let app = app(&[("A1", "We recieve 12"), ("B1", "=LEN([.A1])")]);
        app.set_lexicon(Some(Arc::new(List(WORDS))));
        assert!(app.correct(0, at("A1"), 3, "recieved", "received").is_err());
        assert!(app.correct(0, at("B1"), 0, "x", "y").is_err(), "not text");
        app.correct(0, at("A1"), 3, "recieve", "receive").unwrap();
        assert_eq!(
            value_at(&app, 0, at("A1")).unwrap(),
            CellValue::Text("We receive 12".to_owned())
        );
        assert_eq!(
            value_at(&app, 0, at("B1")).unwrap(),
            CellValue::Number(13.0)
        );
        app.undo();
        assert_eq!(
            value_at(&app, 0, at("A1")).unwrap(),
            CellValue::Text("We recieve 12".to_owned())
        );
        // A correction that looks like a number stays the text it was typed as.
        let app = app_with_text("Twelv");
        app.correct(0, at("A1"), 0, "Twelv", "12").unwrap();
        assert_eq!(
            value_at(&app, 0, at("A1")).unwrap(),
            CellValue::Text("12".to_owned())
        );
    }

    fn app_with_text(text: &str) -> App {
        app(&[("A1", text)])
    }

    #[test]
    fn the_stated_language_is_the_documents_locale_and_the_sample_reads_text_cells() {
        use grind_core::spell::Spelled;
        let app = app(&[("A1", "Das Haus"), ("A2", "7"), ("B1", "ist rot")]);
        assert_eq!(app.stated_language(), None);
        assert_eq!(app.sample(), ["Das", "Haus", "ist", "rot"]);
        app.set_locale(crate::locale::Locale::parse("de-DE"))
            .unwrap();
        assert_eq!(app.stated_language().as_deref(), Some("de-DE"));
    }

    #[test]
    fn a_recurring_one_word_cell_is_sampled_once() {
        use grind_core::spell::Spelled;
        let app = app(&[
            ("A1", "en"),
            ("A2", "en"),
            ("A3", "de"),
            ("B1", "with a note"),
            ("B2", "with a note"),
        ]);
        assert_eq!(app.sample(), ["en", "with", "note", "with", "note", "de"]);
    }

    /// One cell's value, read as everything outside the core reads cells: a 1×1 viewport.
    fn value_at(
        app: &crate::App,
        sheet: usize,
        pos: crate::Pos,
    ) -> crate::Result<crate::CellValue> {
        let view = app.get_viewport(sheet, pos.row..pos.row + 1, pos.col..pos.col + 1)?;
        Ok(view.get(pos.row, pos.col).cloned().unwrap_or_default())
    }
}
