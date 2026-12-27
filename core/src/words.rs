// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What grind says, in the language of the person it says it to (`doc/translation.md`). The English
//! sentence stands in the code as its own key, in [`tr!`](crate::tr) or [`tr_n!`](crate::tr_n), and
//! a program that starts in another language hands its catalogue to [`speak`].

use crate::tr_later;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt::{Display, Write as _};
use std::sync::OnceLock;

/// The languages the interface can be in, as the setting `language` names them.
pub(crate) const LANGUAGES: &[&str] = &["en", "de"];

/// One language's sentences, read from a gettext `.po` file.
#[derive(Debug, Default)]
pub struct Catalogue {
    /// By the English; one that depends on a number has two forms, the first for one of a thing.
    said: HashMap<String, Vec<String>>,
}

static SPOKEN: OnceLock<Catalogue> = OnceLock::new();

/// Say everything in `catalogue` from now on. The first call decides.
pub fn speak(catalogue: Catalogue) {
    let _ = SPOKEN.set(catalogue);
}

/// `english` in the language spoken, or as it is when nobody has translated it. For a text that is
/// not a literal, such as clap's; a literal goes through [`tr!`](crate::tr).
#[must_use]
pub fn said(english: &str) -> &str {
    SPOKEN
        .get()
        .and_then(|catalogue| catalogue.of(english))
        .and_then(|forms| forms.first())
        .map_or(english, String::as_str)
}

/// The sentence for `count` of a thing, of the English `one` and `many`.
#[must_use]
pub fn said_of<'a>(one: &'a str, many: &'a str, count: usize) -> &'a str {
    let form = usize::from(count != 1);
    SPOKEN
        .get()
        .and_then(|catalogue| catalogue.of(one))
        .and_then(|forms| forms.get(form))
        .map_or([one, many][form], String::as_str)
}

/// The keys another keyboard calls something else, a longer name before one it holds.
const KEYS: [&str; 15] = [
    tr_later!("Ctrl"),
    tr_later!("Shift"),
    tr_later!("Page Up"),
    tr_later!("Page Down"),
    tr_later!("Home"),
    tr_later!("End"),
    tr_later!("Enter"),
    tr_later!("Escape"),
    tr_later!("Arrows"),
    tr_later!("Del"),
    tr_later!("Plus"),
    tr_later!("Up"),
    tr_later!("Down"),
    tr_later!("Left"),
    tr_later!("Right"),
];

/// A shortcut as the person's keyboard spells it: `Ctrl+Shift+Z`, `Strg+Umschalt+Z`.
#[must_use]
pub fn said_keys(keys: &str) -> String {
    (KEYS.iter()).fold(keys.to_owned(), |keys, name| keys.replace(name, said(name)))
}

/// `sentence` with each `{name}` replaced by its value; `{{` is a brace.
#[must_use]
pub fn fill(sentence: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(sentence.len());
    let mut rest = sentence;
    while let Some((before, after)) = rest.split_once(['{', '}']) {
        out.push_str(before);
        let brace = &rest[before.len()..=before.len()];
        if let Some(after) = after.strip_prefix(brace) {
            out.push_str(brace);
            rest = after;
            continue;
        }
        let Some((name, after)) = after.split_once('}') else {
            out.push_str(brace);
            rest = after;
            continue;
        };
        if let Some((_, value)) = values.iter().find(|(known, _)| *known == name) {
            let _ = write!(out, "{value}");
        }
        rest = after;
    }
    out + rest
}

/// A sentence in the person's language: `tr!("Nothing to undo")`, or with values,
/// `tr!("cannot read {file}", file = path.display())`. rustc holds the names to the sentence.
#[macro_export]
macro_rules! tr {
    ($sentence:literal) => {
        $crate::said($sentence)
    };
    ($sentence:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        if false {
            let _ = ::std::format!($sentence, $($name = $value),+);
        }
        $crate::fill(
            $crate::said($sentence),
            &[$((::std::stringify!($name), &$value as &dyn ::std::fmt::Display)),+],
        )
    }};
}

/// A sentence said later, by [`said`](crate::said), for a table that cannot call one.
#[macro_export]
macro_rules! tr_later {
    ($sentence:literal) => {
        $sentence
    };
}

/// [`tr!`] for a number of things, which either sentence may call `{count}`:
/// `tr_n!("{count} row", "{count} rows", rows)`.
#[macro_export]
macro_rules! tr_n {
    ($one:literal, $many:literal, $count:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        let count: usize = $count;
        if false {
            let _ = ::std::format!(::std::concat!($one, "{count}"), count = count, $($name = $value),*);
            let _ = ::std::format!(::std::concat!($many, "{count}"), count = count, $($name = $value),*);
        }
        $crate::fill(
            $crate::said_of($one, $many, count),
            &[("count", &count as &dyn ::std::fmt::Display)
              $(, (::std::stringify!($name), &$value as &dyn ::std::fmt::Display))*],
        )
    }};
}

/// The entry of a `.po` file being read, and which of its texts a further line belongs to.
#[derive(Default)]
struct Entry {
    id: String,
    plural: Option<String>,
    forms: Vec<String>,
}

impl Catalogue {
    /// Read a `.po` file.
    ///
    /// # Errors
    /// With the line, when it is not one, or uses what grind has no need of (a context, a rule for
    /// plurals other than one and many).
    pub fn read(po: &str) -> Result<Catalogue, String> {
        let mut catalogue = Catalogue::default();
        let mut entry = Entry::default();
        for (at, line) in po.lines().enumerate() {
            let wrong = |why: &str| format!("line {}: {why}", at + 1);
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (word, text) = line
                .split_once('"')
                .ok_or_else(|| wrong("a text in quotes is missing"))?;
            let text = text
                .strip_suffix('"')
                .and_then(unquoted)
                .ok_or_else(|| wrong("the quotes do not close"))?;
            match word.trim() {
                "msgid" => {
                    catalogue
                        .keep(std::mem::take(&mut entry))
                        .map_err(|why| wrong(&why))?;
                    entry.id = text;
                }
                "msgid_plural" => entry.plural = Some(text),
                "msgstr" | "msgstr[0]" | "msgstr[1]" => entry.forms.push(text),
                "" => match (entry.forms.last_mut(), &mut entry.plural) {
                    (Some(form), _) => form.push_str(&text),
                    (None, Some(plural)) => plural.push_str(&text),
                    (None, None) => entry.id.push_str(&text),
                },
                other => return Err(wrong(&format!("{other} is not known here"))),
            }
        }
        catalogue.keep(entry)?;
        Ok(catalogue)
    }

    fn keep(&mut self, entry: Entry) -> Result<(), String> {
        if entry.id.is_empty() {
            let header = entry.forms.concat();
            return match header.split_once("Plural-Forms:") {
                Some((_, rule))
                    if !rule
                        .trim_start()
                        .starts_with("nplurals=2; plural=(n != 1);") =>
                {
                    Err("the rule for plurals is not one and many".to_owned())
                }
                _ => Ok(()),
            };
        }
        if entry.forms.len() != 1 + usize::from(entry.plural.is_some()) {
            return Err(format!("{:?} has {} forms", entry.id, entry.forms.len()));
        }
        // An empty translation is one still to be made.
        if entry.forms.iter().any(String::is_empty) {
            return Ok(());
        }
        match self.said.insert(entry.id.clone(), entry.forms) {
            None => Ok(()),
            Some(_) => Err(format!("{:?} is there twice", entry.id)),
        }
    }

    /// The translation of `english`: one form, or two for a sentence that depends on a number.
    #[must_use]
    pub fn of(&self, english: &str) -> Option<&[String]> {
        self.said.get(english).map(Vec::as_slice)
    }

    /// Every English sentence it translates.
    pub fn sentences(&self) -> impl Iterator<Item = &str> {
        self.said.keys().map(String::as_str)
    }
}

/// The text between two quotes, its escapes read; `None` for one that ends too early.
fn unquoted(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return None,
            '\\' => out.push(match chars.next()? {
                'n' => '\n',
                't' => '\t',
                other => other,
            }),
            c => out.push(c),
        }
    }
    Some(out)
}

/// The language the system asks for, if grind speaks it, and the variable that said so: gettext's
/// order, in which `LANGUAGE` is a list and says nothing where the locale is `C`.
pub(crate) fn of_system(
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Option<(&'static str, &'static str)> {
    let get = |name: &'static str| {
        let value = var(name)?.into_string().ok()?;
        (!value.is_empty()).then_some((value, name))
    };
    let (locale, name) = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(get)?;
    if untranslated(&locale) {
        return None;
    }
    if let Some((list, name)) = get("LANGUAGE") {
        return list
            .split(':')
            .take_while(|locale| !untranslated(locale))
            .find_map(spoken)
            .map(|language| (language, name));
    }
    spoken(&locale).map(|language| (language, name))
}

/// Whether a locale's name asks for the words as the program has them.
fn untranslated(locale: &str) -> bool {
    matches!(locale.split('.').next(), Some("C" | "POSIX"))
}

/// The language of a locale's name, when there is an interface in it.
fn spoken(locale: &str) -> Option<&'static str> {
    let language = locale.split(['_', '-', '.', '@']).next()?;
    LANGUAGES.iter().find(|known| **known == language).copied()
}

/// The language to speak: the setting's or a variable's, else that of the locale `platform` gives,
/// where the system says it another way than by a variable.
#[must_use]
pub fn language_or(platform: impl FnOnce() -> Option<String>) -> Option<String> {
    let settings = crate::Settings::here();
    match settings.answer("language").source {
        crate::Source::Default => platform().as_deref().and_then(spoken).map(str::to_owned),
        _ => settings.value("language").map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PO: &str = "# A comment\nmsgid \"\"\nmsgstr \"\"\n\"Language: de\\n\"\n\
        \"Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n\n\
        msgid \"cannot read \"\n\"{file}\"\nmsgstr \"{file} ist \\\"nicht\\\" lesbar\"\n\n\
        msgid \"{count} row\"\nmsgid_plural \"{count} rows\"\n\
        msgstr[0] \"{count} Zeile\"\nmsgstr[1] \"{count} Zeilen\"\n\n\
        msgid \"later\"\nmsgstr \"\"\n";

    #[test]
    fn a_locales_name_has_a_language_spoken_or_not() {
        assert_eq!(spoken("de-AT"), Some("de"));
        assert_eq!(spoken("en"), Some("en"));
        assert_eq!(spoken("fr-FR"), None);
        assert_eq!(spoken(""), None);
    }

    #[test]
    fn a_po_file_is_read_and_a_bad_one_refused_with_its_line() {
        let read = Catalogue::read(PO).unwrap();
        assert_eq!(
            read.of("cannot read {file}").unwrap(),
            ["{file} ist \"nicht\" lesbar"]
        );
        assert_eq!(
            read.of("{count} row").unwrap(),
            ["{count} Zeile", "{count} Zeilen"]
        );
        assert_eq!(read.of("later"), None, "an empty translation is none");
        assert_eq!(read.sentences().count(), 2);
        for (po, why) in [
            ("msgid \"a", "line 1: the quotes"),
            ("msgid \"a\"\nmsgctxt \"b\"", "line 2: msgctxt"),
            (
                "msgid \"a\"\nmsgstr \"b\"\nmsgid \"a\"\nmsgstr \"c\"",
                "\"a\" is there twice",
            ),
            (
                "msgid \"a\"\nmsgid_plural \"b\"\nmsgstr[0] \"c\"",
                "\"a\" has 1 forms",
            ),
            (
                "msgid \"\"\nmsgstr \"Plural-Forms: nplurals=3;\"\nmsgid \"a\"",
                "line 3: the rule",
            ),
        ] {
            let said = Catalogue::read(po).unwrap_err();
            assert!(said.starts_with(why), "{po}: {said}");
        }
    }

    #[test]
    fn a_sentence_is_filled_by_name_in_any_order() {
        let filled = |sentence| fill(sentence, &[("a", &1), ("b", &"{a}")]);
        assert_eq!(filled("{b} then {a}, {{a}}"), "{a} then 1, {a}");
        assert_eq!(filled("ends in {"), "ends in {");
    }

    #[test]
    fn without_a_catalogue_the_english_is_said() {
        assert_eq!(tr!("Nothing to undo"), "Nothing to undo");
        assert_eq!(tr!("cannot read {file}", file = "a b"), "cannot read a b");
        let rows = |n| {
            tr_n!(
                "{count} row in {file}",
                "{count} rows in {file}",
                n,
                file = "x"
            )
        };
        assert_eq!(
            [rows(0), rows(1), rows(2)],
            ["0 rows in x", "1 row in x", "2 rows in x"]
        );
    }

    #[test]
    fn the_system_names_the_language_as_gettext_reads_it() {
        let ask = |set: &[(&str, &str)]| {
            of_system(&|name| {
                let found = set.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| OsString::from(value))
            })
        };
        assert_eq!(ask(&[("LANG", "de_AT.UTF-8")]), Some(("de", "LANG")));
        assert_eq!(
            ask(&[("LANG", "de_DE"), ("LC_ALL", "en_US")]),
            Some(("en", "LC_ALL"))
        );
        assert_eq!(
            ask(&[("LANG", "en_US"), ("LANGUAGE", "fr:de")]),
            Some(("de", "LANGUAGE"))
        );
        // An English machine's list with German behind it.
        for english in ["en_US:de", "en_GB:en:de_DE"] {
            assert_eq!(
                ask(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", english)]),
                Some(("en", "LANGUAGE"))
            );
        }
        for untranslated in ["C:de", "C.UTF-8:de", "POSIX:de", "fr:C:de"] {
            assert_eq!(
                ask(&[("LANG", "en_US.UTF-8"), ("LANGUAGE", untranslated)]),
                None,
                "{untranslated}"
            );
        }
        for none in ["C", "C.UTF-8", "fr_FR", ""] {
            assert_eq!(ask(&[("LANG", none), ("LC_ALL", "")]), None, "{none}");
        }
        assert_eq!(ask(&[("LANG", "C"), ("LANGUAGE", "de")]), None);
    }
}
