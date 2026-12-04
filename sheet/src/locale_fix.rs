// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Numbers spelled in more than one locale: a format whose own locale is not the document's, and
//! text that is a number. What the `mixed-locale`, `number-as-text` and `ambiguous-number` lint
//! rules find.

use crate::locale::Locale;
use crate::model::{CellValue, Document};
use crate::numfmt::Format;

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
        let other = if (joined - value).abs() < f64::EPSILON * joined.abs().max(1.0) {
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

fn foreign_to(format: &Format, locale: Option<&Locale>, null_date: i64) -> Option<String> {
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

impl crate::App {
    /// Spell every number one way, as one undo step: the document's locale set to `to` when
    /// given, every format whose own locale spells numbers differently given the document's, and
    /// every text cell `number-as-text` reports made the number it is. Ambiguous text is listed,
    /// never guessed.
    ///
    /// # Errors
    /// Only what recalculating can return.
    pub fn normalize_locale(
        &self,
        to: Option<Option<Locale>>,
        recalc: crate::RecalcMode,
    ) -> crate::Result<Normalized> {
        use crate::action::Action;
        self.mutate(|state| {
            let doc = &state.doc;
            let locale = to.clone().unwrap_or_else(|| doc.locale.clone());
            let mut edits = Vec::new();
            if locale != doc.locale {
                edits.push(Action::SetLocale {
                    locale: locale.clone(),
                });
            }
            let mut done = Normalized::default();
            for (index, sheet) in doc.sheets.iter().enumerate() {
                for (pos, format) in sheet.formats() {
                    if foreign_to(format, locale.as_ref(), doc.null_date).is_some() {
                        let format = format.clone().in_locale(locale.clone());
                        edits.push(Action::SetFormat {
                            sheet: index,
                            pos,
                            format: Some(Box::new(format)),
                        });
                        done.formats += 1;
                    }
                }
                for found in crate::lint::misplaced(sheet, locale.as_ref()) {
                    if let Spelled::Ambiguous(_) = found.spelled {
                        let at = crate::a1::format(Some(&sheet.name), found.pos);
                        done.ambiguous.push(at);
                        continue;
                    }
                    edits.push(Action::SetFormula {
                        sheet: index,
                        pos: found.pos,
                        formula: None,
                        value: CellValue::Number(found.value),
                    });
                    done.converted += 1;
                }
            }
            if edits.is_empty() {
                return Ok(done);
            }
            done.changed = true;
            done.recalc = crate::commit(state, 0, edits, recalc)?;
            Ok(done)
        })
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
        // Identifiers, headings, scientific notation and words are not.
        for not in [
            "007",
            "2024",
            "1e5",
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
