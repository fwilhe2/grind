// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Numbers spelled in more than one locale: a format whose own locale is not the document's, and
//! text that is a number. What the `mixed-locale`, `number-as-text` and `ambiguous-number` lint
//! rules find.

use crate::locale::Locale;
use crate::model::{CellValue, Document};
use crate::numfmt::Format;
use grind_core::{tr, tr_n};

/// How a text cell spells the number it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Spelled {
    /// In the document's own spelling.
    Own,
    /// In the other one, which the document's cannot mean: `1,5` where decimals take a point.
    Other,
    /// One separator and three digits: read the document's way, and the value the other way.
    Ambiguous(f64),
}

/// `text` as the number it plainly is, and how it is spelled. Not a number with a leading zero
/// (`007`, an identifier), one longer than a double holds, nor digits with no separator in the
/// document's own spelling (`2024`, a heading as often as not).
pub(crate) fn text_number(text: &str, locale: Option<&Locale>) -> Option<(f64, Spelled)> {
    let text = text.trim();
    let digits = text.chars().filter(char::is_ascii_digit).count();
    let unsigned = text.trim_start_matches(['+', '-']);
    if digits == 0
        || digits > 15
        || unsigned
            .strip_prefix('0')
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    {
        return None;
    }
    let (value, reading) = crate::reading::read(text, locale, false)?;
    if !value.is_finite() || text.contains(['e', 'E']) {
        return None;
    }
    let separated = text.contains(['.', ',', ' ', '\u{a0}', '\u{202f}']);
    if crate::reading::ambiguous(text) {
        let joined: f64 = text.replace(['.', ','], "").parse().ok()?;
        let other = if value.abs() >= joined.abs() {
            joined / 1000.0
        } else {
            joined
        };
        return Some((value, Spelled::Ambiguous(other)));
    }
    match reading {
        Some(crate::reading::Reading::Other { .. }) => Some((value, Spelled::Other)),
        _ if separated => Some((value, Spelled::Own)),
        _ => None,
    }
}

/// What `format` shows a sample number as when its own locale spells it differently from the
/// document's; `None` when it has no locale or the two read alike (`en-GB` in `en-US`, a date).
pub(crate) fn foreign(format: &Format, doc: &Document) -> Option<String> {
    foreign_to(format, doc.locale.as_ref(), doc.null_date)
}

pub(crate) fn foreign_to(
    format: &Format,
    locale: Option<&Locale>,
    null_date: i64,
) -> Option<String> {
    format.locale.as_ref()?;
    let sample = CellValue::Number(1234.5678);
    let shown = format.render_in(&sample, null_date, locale);
    let followed = format
        .clone()
        .in_locale(None)
        .render_in(&sample, null_date, locale);
    (shown != followed).then_some(shown)
}

/// What [`crate::App::normalize_locale`] did.
#[derive(Debug, Default)]
pub struct Normalized {
    /// Cells whose format now follows the document's locale.
    pub formats: usize,
    /// Text cells now numbers.
    pub converted: usize,
    /// Cells left as they were, since only a person can say which number they mean.
    pub ambiguous: Vec<String>,
    /// Whether anything changed, the document's locale included.
    pub changed: bool,
    pub recalc: Option<crate::Recalc>,
}

impl Normalized {
    /// What every client says after it: how many formats and text cells changed, under `locale`
    /// (the document's, afterwards), and the ambiguous cells left alone.
    #[must_use]
    pub fn sentence(&self, locale: Option<&Locale>) -> String {
        if !self.changed && self.ambiguous.is_empty() {
            return tr!("Every number is already spelled one way.").to_owned();
        }
        let formats = if let Some(locale) = locale {
            tr_n!(
                "{count} cell now formats numbers as {locale} writes them",
                "{count} cells now format numbers as {locale} writes them",
                self.formats,
                locale = locale.tag()
            )
        } else {
            tr_n!(
                "{count} cell now formats numbers with no locale",
                "{count} cells now format numbers with no locale",
                self.formats
            )
        };
        let converted = tr_n!(
            "{count} cell of text is a number now",
            "{count} cells of text are numbers now",
            self.converted
        );
        let left = match self.ambiguous.as_slice() {
            [] => String::new(),
            [first, ..] => tr_n!(
                " {cell} is left as text: only you can say which number it means.",
                " {count} cells such as {cell} are left as text: only you can say which number they mean.",
                self.ambiguous.len(),
                cell = first
            ),
        };
        format!("{formats}; {converted}.{left}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::numfmt::{Kind, preset};
    use crate::{App, Pos, RecalcMode};

    fn de() -> Option<Locale> {
        Locale::parse("de-DE")
    }

    #[test]
    fn text_is_a_number_when_it_plainly_is_one() {
        assert_eq!(text_number("1,5", None), Some((1.5, Spelled::Other)));
        assert_eq!(text_number(" 12.5 ", None), Some((12.5, Spelled::Own)));
        assert_eq!(
            text_number("1.5", de().as_ref()),
            Some((1.5, Spelled::Other))
        );
        assert_eq!(
            text_number("1.234", de().as_ref()),
            Some((1234.0, Spelled::Ambiguous(1.234)))
        );
        assert_eq!(
            text_number("1,234", None),
            Some((1234.0, Spelled::Ambiguous(1.234)))
        );
        // Fifteen digits still; a point three digits from the end could be a separator, not after 0.
        assert_eq!(
            text_number("123456789012.345", None),
            Some((123_456_789_012.345, Spelled::Own))
        );
        assert_eq!(
            text_number("-1.234", None),
            Some((-1.234, Spelled::Ambiguous(-1234.0)))
        );
        assert_eq!(text_number("0.123", None), Some((0.123, Spelled::Own)));
        // Identifiers, headings, scientific notation and words are not.
        for not in [
            "007",
            "2024",
            "1e5",
            "1.5e3",
            "1234567890.123456",
            "00.5",
            "-01,5",
            "12345678901234567",
            "abc",
            "1.2.3",
            "",
            "-",
        ] {
            assert_eq!(text_number(not, None), None, "{not}");
        }
    }

    /// Formats follow the document, text numbers become numbers, ambiguous text and text formatted
    /// as text stay, and one undo takes all of it back.
    #[test]
    fn normalizing_is_one_undo_step() {
        let app = App::new();
        let at = |row, col| Pos::new(row, col);
        for (row, input) in ["100", "'1,5", "'3.75", "'1,234", "250"].iter().enumerate() {
            app.enter(0, at(row as u32, 0), input, RecalcMode::No)
                .unwrap();
        }
        app.enter(0, at(5, 0), "'2,5", RecalcMode::No).unwrap();
        let text = preset(Kind::Text, 0, false, "");
        app.set_format(0, at(5, 0), at(5, 0), Some(text)).unwrap();
        app.enter(0, at(0, 1), "1234.5", RecalcMode::No).unwrap();
        let german = preset(Kind::Number, 2, true, "").in_locale(de());
        app.set_format(0, at(0, 1), at(0, 1), Some(german)).unwrap();
        let before: Vec<String> = (0..6)
            .map(|r| app.input_text(0, at(r, 0)).unwrap())
            .collect();

        let done = app.normalize_locale(None, RecalcMode::No).unwrap();
        assert_eq!((done.formats, done.converted), (1, 2));
        assert_eq!(done.ambiguous, ["Sheet1.A4"]);
        assert_eq!(app.value_text(0, at(1, 0)).unwrap(), "1.5");
        assert_eq!(app.value_text(0, at(0, 1)).unwrap(), "1,234.50");
        assert_eq!(app.input_text(0, at(3, 0)).unwrap(), "'1,234");
        assert_eq!(app.input_text(0, at(5, 0)).unwrap(), "'2,5");

        assert!(app.undo());
        let after: Vec<String> = (0..6)
            .map(|r| app.input_text(0, at(r, 0)).unwrap())
            .collect();
        assert_eq!(before, after);
        assert_eq!(app.value_text(0, at(0, 1)).unwrap(), "1.234,50");
    }

    #[test]
    fn the_sentence_counts_and_names_what_is_left() {
        let done = Normalized {
            formats: 1,
            converted: 3,
            ambiguous: vec!["Sheet1.A4".to_owned()],
            changed: true,
            recalc: None,
        };
        assert_eq!(
            done.sentence(de().as_ref()),
            "1 cell now formats numbers as de-DE writes them; 3 cells of text are numbers now. \
             Sheet1.A4 is left as text: only you can say which number it means."
        );
        assert_eq!(
            Normalized::default().sentence(None),
            "Every number is already spelled one way."
        );
        let left = Normalized {
            ambiguous: vec!["A1".to_owned(), "A2".to_owned()],
            ..Normalized::default()
        };
        assert_eq!(
            left.sentence(None),
            "0 cells now format numbers with no locale; 0 cells of text are numbers now. \
             2 cells such as A1 are left as text: only you can say which number they mean."
        );
    }

    /// `to` sets the document's locale first, and everything follows that one.
    #[test]
    fn normalizing_to_a_locale_sets_it_first() {
        let app = App::new();
        app.enter(0, Pos::new(0, 0), "'1,5", RecalcMode::No)
            .unwrap();
        let done = app.normalize_locale(Some(de()), RecalcMode::No).unwrap();
        assert!(done.changed);
        assert_eq!(app.locale(), de());
        // Alone in its column, `1,5` is German now and no longer misplaced.
        assert_eq!(done.converted, 0);
        assert!(!app.normalize_locale(None, RecalcMode::No).unwrap().changed);
    }
}
