// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Typography as you type: straight quotes become the paragraph language's quotation marks, `--`
//! an en dash and `...` an ellipsis. [`crate::App::type_markdown`] applies it; a pure function
//! over a block's text, as [`crate::markdown`] is.

/// What the character just typed, the one before `caret`, turns into: the first character of the
/// span it replaces, ending at `caret`, and what goes there. `None` inside an unclosed
/// `` `code` `` span.
pub(crate) fn substitution(
    text: &str,
    caret: usize,
    language: Option<&str>,
) -> Option<(usize, &'static str)> {
    let before: Vec<char> = text.chars().take(caret).collect();
    let (&typed, earlier) = before.split_last()?;
    if earlier.iter().filter(|&&c| c == '`').count() % 2 == 1 {
        return None;
    }
    let previous = earlier.last().copied();
    let marks = marks(language);
    match typed {
        '-' if previous == Some('-') => Some((caret - 2, "\u{2013}")),
        '.' if earlier.ends_with(&['.', '.']) => Some((caret - 3, "\u{2026}")),
        '"' => Some((caret - 1, if opens(previous) { marks.0 } else { marks.1 })),
        '\'' => Some((
            caret - 1,
            match previous {
                // An apostrophe: `don't`, `'90s` aside.
                Some(c) if c.is_alphanumeric() => "\u{2019}",
                _ if opens(previous) => marks.2,
                _ => marks.3,
            },
        )),
        _ => None,
    }
}

/// Whether a quote after `previous` opens a quotation: at the start of a paragraph, after a space,
/// a bracket, a dash or another opening mark.
fn opens(previous: Option<char>) -> bool {
    previous.is_none_or(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '(' | '['
                    | '{'
                    | '\u{2013}'
                    | '\u{2014}'
                    | '/'
                    | '\u{201c}'
                    | '\u{201e}'
                    | '\u{ab}'
                    | '\u{2018}'
                    | '\u{201a}'
            )
    })
}

/// A language's quotation marks: double opening and closing, then single opening and closing.
/// By the primary subtag of a BCP 47 tag; English's for any language not listed.
fn marks(language: Option<&str>) -> (&'static str, &'static str, &'static str, &'static str) {
    let primary = language
        .and_then(|tag| tag.split(['-', '_']).next())
        .unwrap_or("en")
        .to_ascii_lowercase();
    match primary.as_str() {
        "de" | "cs" | "sk" | "sl" | "lt" | "is" => ("\u{201e}", "\u{201c}", "\u{201a}", "\u{2018}"),
        "pl" | "hu" | "ro" => ("\u{201e}", "\u{201d}", "\u{201a}", "\u{2019}"),
        "fr" => ("\u{ab}", "\u{bb}", "\u{2039}", "\u{203a}"),
        "es" | "it" | "ru" | "uk" | "nb" | "nn" | "no" | "el" => {
            ("\u{ab}", "\u{bb}", "\u{201c}", "\u{201d}")
        }
        "sv" | "fi" => ("\u{201d}", "\u{201d}", "\u{2019}", "\u{2019}"),
        _ => ("\u{201c}", "\u{201d}", "\u{2018}", "\u{2019}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str, language: Option<&str>) -> Option<(usize, &'static str)> {
        substitution(text, text.chars().count(), language)
    }

    #[test]
    fn dashes_and_dots() {
        assert_eq!(typed("pages 4--", None), Some((7, "\u{2013}")));
        assert_eq!(typed("well...", None), Some((4, "\u{2026}")));
        assert_eq!(typed("a-", None), None);
        assert_eq!(typed("a..", None), None);
    }

    #[test]
    fn quotes_open_and_close_in_the_language() {
        assert_eq!(typed("\"", None), Some((0, "\u{201c}")));
        assert_eq!(typed("so \u{201c}yes\"", None), Some((7, "\u{201d}")));
        assert_eq!(typed("er sagte \"", Some("de-DE")), Some((9, "\u{201e}")));
        assert_eq!(typed("\u{201e}ja\"", Some("de")), Some((3, "\u{201c}")));
        assert_eq!(typed("il dit \"", Some("fr-FR")), Some((7, "\u{ab}")));
        assert_eq!(typed("(\"", Some("en-GB")), Some((1, "\u{201c}")));
        let opening = |language| typed("\"", Some(language)).map(|(_, mark)| mark);
        assert_eq!(opening("pl-PL"), Some("\u{201e}"));
        assert_eq!(opening("es"), Some("\u{ab}"));
        assert_eq!(opening("sv_SE"), Some("\u{201d}"));
        assert_eq!(typed("say '", None), Some((4, "\u{2018}")));
        assert_eq!(typed("es '", Some("es")), Some((3, "\u{201c}")));
    }

    #[test]
    fn an_apostrophe_inside_a_word() {
        assert_eq!(typed("don'", None), Some((3, "\u{2019}")));
        assert_eq!(
            typed("geht's'", Some("de")).map(|(_, s)| s),
            Some("\u{2019}")
        );
        assert_eq!(typed("'", Some("de")), Some((0, "\u{201a}")));
        assert_eq!(typed("say 'hi!'", None), Some((8, "\u{2019}")));
    }

    #[test]
    fn code_is_left_alone() {
        assert_eq!(typed("run `ls --", None), None);
        assert_eq!(typed("run `ls` --", None), Some((9, "\u{2013}")));
    }
}
