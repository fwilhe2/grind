// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a person chose for all their documents: one KDL file, `grind/settings.kdl` in
//! [`config_home`], and a variable for each entry (`doc/settings.md`).
//!
//! [`LIST`] is the one place a setting is declared. Everything asks [`Settings`], which holds an
//! answer for each of them and what was wrong with the places it looked.

use crate::tr;
use crate::tr_later;
use std::ffi::OsString;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

use kdl::{KdlDocument, KdlNode, KdlValue};

use crate::locale::Locale;
use crate::projection::emit::repr;
use crate::projection::{entry_span, node_span};

/// What a setting can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    OnOff,
    /// A language and optionally a country, or `none`.
    Locale,
    Name,
    /// `auto`, `off`, or a language there is a dictionary for.
    Spelling,
    /// Any number of rule ids.
    Rules,
    /// `flat` or `package`.
    Form,
    /// A language the interface can be in.
    Language,
}

impl Takes {
    /// The values, as the documentation and an error say them.
    #[must_use]
    pub fn says(self) -> &'static str {
        match self {
            Takes::OnOff => tr!("on or off"),
            Takes::Locale => tr!("a locale such as de-DE, or none"),
            Takes::Name => tr!("a name"),
            Takes::Spelling => tr!("auto, off, or a language with a dictionary"),
            Takes::Rules => tr!("grammar rules, separated by commas"),
            Takes::Form => tr!("flat or package"),
            Takes::Language => tr!("en or de"),
        }
    }

    /// The words it takes from a fixed list, for completing or choosing one; empty where it
    /// takes anything (a name, a rule) or more than a list says (a dictionary's language).
    #[must_use]
    pub fn choices(self) -> &'static [&'static str] {
        match self {
            Takes::OnOff => &["on", "off"],
            Takes::Form => &["flat", "package"],
            Takes::Language => crate::words::LANGUAGES,
            Takes::Spelling => &["auto", "off"],
            Takes::Locale => &["none"],
            Takes::Name | Takes::Rules => &[],
        }
    }

    /// `words` as the value they spell, or `None` when they spell none.
    fn read(self, words: &[String], dictionary: HasDictionary) -> Option<Vec<String>> {
        if self == Takes::Rules {
            return Some(
                words
                    .iter()
                    .flat_map(|word| word.split(','))
                    .map(str::trim)
                    .filter(|rule| !rule.is_empty())
                    .map(str::to_owned)
                    .collect(),
            );
        }
        let [word] = words else { return None };
        let word = word.trim();
        let value = match self {
            Takes::OnOff => matches!(word, "on" | "off").then(|| word.to_owned()),
            Takes::Locale => Locale::parse(word).map(|locale| locale.tag()),
            Takes::Name => {
                let name = word.split_whitespace().collect::<Vec<_>>().join(" ");
                (!name.is_empty()).then_some(name)
            }
            Takes::Spelling => {
                (matches!(word, "auto" | "off") || dictionary(word)).then(|| word.to_owned())
            }
            Takes::Form => matches!(word, "flat" | "package").then(|| word.to_owned()),
            Takes::Language => (crate::words::LANGUAGES.contains(&word)).then(|| word.to_owned()),
            Takes::Rules => None,
        }?;
        Some(vec![value])
    }
}

/// Whether there is a dictionary for a language tag, which only the crate holding them knows.
pub type HasDictionary = fn(&str) -> bool;

/// One setting: an entry of [`LIST`].
#[derive(Debug)]
pub struct Setting {
    /// `identity.anonymous`: the section of the file, then the entry in it.
    pub key: &'static str,
    pub takes: Takes,
    /// Empty when there is none.
    pub default: &'static str,
    pub about: &'static str,
}

impl Setting {
    /// The variable that outranks the file: `GRIND_IDENTITY_ANONYMOUS`.
    #[must_use]
    pub fn variable(&self) -> String {
        format!("GRIND_{}", self.key.to_uppercase().replace(['.', '-'], "_"))
    }

    fn named(key: &str) -> Option<&'static Setting> {
        LIST.iter().find(|setting| setting.key == key)
    }

    fn wrong(&self, words: &[String]) -> String {
        let shown = words.join(" ");
        tr!(
            "{key}: {shown} is not {wanted}",
            key = self.key,
            shown = format!("{shown:?}"),
            wanted = self.takes.says()
        )
    }
}

const ANONYMOUS: &str = "identity.anonymous";

const DOCUMENT_FORM: &str = "document-form";

/// Every setting there is, in the order they are listed.
pub static LIST: [Setting; 11] = [
    Setting {
        key: "locale",
        takes: Takes::Locale,
        default: "none",
        about: tr_later!(
            "How new documents, number formats, CSV imports and the tape spell numbers"
        ),
    },
    Setting {
        key: "language",
        takes: Takes::Language,
        default: "en",
        about: tr_later!(
            "The language of the command line, the terminal, the GNOME and Windows windows and the browser, from their next start"
        ),
    },
    Setting {
        key: DOCUMENT_FORM,
        takes: Takes::Form,
        default: "flat",
        about: tr_later!(
            "What a new document is saved as when its name does not say: one XML file, or the zip package"
        ),
    },
    Setting {
        key: "identity.name",
        takes: Takes::Name,
        default: "",
        about: tr_later!("The name written as an author when one is asked for"),
    },
    Setting {
        key: ANONYMOUS,
        takes: Takes::OnOff,
        default: "off",
        about: tr_later!("Save and export with no name, no time and no printer"),
    },
    Setting {
        key: "spelling.spreadsheet",
        takes: Takes::Spelling,
        default: "auto",
        about: tr_later!("The language spreadsheets are spell-checked in"),
    },
    Setting {
        key: "spelling.text",
        takes: Takes::Spelling,
        default: "auto",
        about: tr_later!("The language text documents are spell-checked in"),
    },
    Setting {
        key: "grammar.check",
        takes: Takes::OnOff,
        default: "on",
        about: tr_later!("Check grammar in text documents"),
    },
    Setting {
        key: "grammar.style",
        takes: Takes::OnOff,
        default: "off",
        about: tr_later!("Make style suggestions as well"),
    },
    Setting {
        key: "grammar.ignore",
        takes: Takes::Rules,
        default: "",
        about: tr_later!("Grammar rules never reported"),
    },
    Setting {
        key: "view.fit-on-open",
        takes: Takes::OnOff,
        default: "off",
        about: tr_later!("Show every spreadsheet fitted to its content as it opens"),
    },
];

/// Which place answered for a setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Variable(String),
    File(PathBuf),
    /// The system: the variable of its own that said so, or the account.
    System(&'static str),
    Default,
    /// None: something that could have said so cannot be read, and the safe value stands in.
    Unreadable,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Variable(name) => f.write_str(name),
            Source::File(path) => write!(f, "{}", path.display()),
            Source::System(name) => f.write_str(name),
            Source::Default => f.write_str("default"),
            Source::Unreadable => f.write_str("on until the settings can be read"),
        }
    }
}

/// One setting's value and where it comes from.
#[derive(Debug)]
pub struct Answer {
    pub setting: &'static Setting,
    pub values: Vec<String>,
    pub source: Source,
}

/// Something in the file or a variable that cannot be read, or that names nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The setting, the section, or nothing for the whole file.
    key: String,
    /// The variable, or the file and line.
    pub place: String,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.message)
    }
}

/// The value wanted for each of several settings, `None` to take the entry out of the file.
pub type Changes<'a> = &'a [(&'a str, Option<Vec<String>>)];

/// The value of every setting, strongest source first: its variable, the file, the system, the
/// default.
#[derive(Debug)]
pub struct Settings {
    /// Where the file is, whether or not there is one; `None` with no home directory.
    pub file: Option<PathBuf>,
    /// One for each of [`LIST`], in its order.
    pub answers: Vec<Answer>,
    /// What cannot be read. Each was passed over for the next source.
    pub problems: Vec<Problem>,
    /// Entries of the file that name no setting. A newer grind's, or a typing mistake.
    pub unknown: Vec<Problem>,
}

impl Settings {
    /// The settings `var` and the file it leads to give. `dictionary` judges the languages.
    #[must_use]
    pub fn read(var: impl Fn(&str) -> Option<OsString>, dictionary: HasDictionary) -> Settings {
        let file = path(&var);
        let text = file.as_deref().map_or(Ok(String::new()), text_of);
        Settings::gather(file, text, &var, dictionary)
    }

    /// The settings a file's text alone gives, for a page in a browser, which asks for `language`.
    #[must_use]
    pub fn of_text(text: &str, language: Option<&str>, dictionary: HasDictionary) -> Settings {
        let asked = |name: &str| language.filter(|_| name == "LC_MESSAGES").map(Into::into);
        Settings::gather(None, Ok(text.to_owned()), &asked, dictionary)
    }

    /// This process's settings, languages taken as they are written.
    #[must_use]
    pub fn here() -> Settings {
        Settings::read(|name| std::env::var_os(name), |_| true)
    }

    fn gather(
        file: Option<PathBuf>,
        text: Result<String, String>,
        var: &dyn Fn(&str) -> Option<OsString>,
        dictionary: HasDictionary,
    ) -> Settings {
        let place = file
            .as_ref()
            .map_or_else(|| "settings".to_owned(), |path| path.display().to_string());
        let mut filed = match text {
            Ok(text) => Filed::read(&text, &place, dictionary),
            Err(message) => Filed::broken(place, message),
        };
        let mut problems = Vec::new();
        let answers = LIST
            .iter()
            .enumerate()
            .map(|(at, setting)| {
                let answer = |values, source| Answer {
                    setting,
                    values,
                    source,
                };
                let name = setting.variable();
                if let Some(value) = var(&name).filter(|value| !value.is_empty()) {
                    let words = [value.to_string_lossy().into_owned()];
                    let read = setting.takes.read(&words, dictionary);
                    if let Some(values) = read.filter(|_| value.to_str().is_some()) {
                        return answer(values, Source::Variable(name));
                    }
                    problems.push(Problem {
                        key: setting.key.to_owned(),
                        message: setting.wrong(&words),
                        place: name,
                    });
                }
                if let Some(values) = filed.values[at].take() {
                    let path = file.clone().unwrap_or_default();
                    return answer(values, Source::File(path));
                }
                let system = match setting.key {
                    "locale" => crate::locale::of_system(var).map(|(l, name)| (l.tag(), name)),
                    "language" => crate::words::of_system(var)
                        .map(|(language, name)| (language.to_owned(), name)),
                    "identity.name" => crate::person::account_name(var).map(|n| (n, "account")),
                    _ => None,
                };
                if let Some((value, name)) = system {
                    return answer(vec![value], Source::System(name));
                }
                let default = Some(setting.default).filter(|value| !value.is_empty());
                answer(
                    default.into_iter().map(str::to_owned).collect(),
                    Source::Default,
                )
            })
            .collect();
        problems.append(&mut filed.problems);
        let mut settings = Settings {
            file,
            answers,
            problems,
            unknown: filed.unknown,
        };
        settings.close();
        settings
    }

    /// Anything unreadable that could have asked for anonymity counts as having asked.
    fn close(&mut self) {
        if self.problems_of(ANONYMOUS).next().is_some() {
            for answer in &mut self.answers {
                if answer.setting.key == ANONYMOUS && answer.values != ["on"] {
                    answer.values = vec!["on".to_owned()];
                    answer.source = Source::Unreadable;
                }
            }
        }
    }

    /// The answer for `key`.
    ///
    /// # Panics
    /// When `key` is not on [`LIST`].
    #[must_use]
    pub fn answer(&self, key: &str) -> &Answer {
        self.answers
            .iter()
            .find(|answer| answer.setting.key == key)
            .unwrap_or_else(|| panic!("{key} is no setting"))
    }

    /// The one value `key` has, if it has any.
    #[must_use]
    pub fn value(&self, key: &str) -> Option<&str> {
        self.answer(key).values.first().map(String::as_str)
    }

    /// Whether `key` is `on`.
    #[must_use]
    pub fn on(&self, key: &str) -> bool {
        self.value(key) == Some("on")
    }

    /// The form a document is saved in when its name does not say ([`Form::from_path`]).
    ///
    /// [`Form::from_path`]: crate::odf::Form::from_path
    #[must_use]
    pub fn document_form(&self) -> crate::odf::Form {
        match self.value(DOCUMENT_FORM) {
            Some("package") => crate::odf::Form::Package,
            _ => crate::odf::Form::Flat,
        }
    }

    /// What is wrong that could have given `key` another value: with the setting, the section it
    /// is in, or the whole file.
    pub fn problems_of(&self, key: &str) -> impl Iterator<Item = &Problem> {
        let section = key.split_once('.').map_or(key, |(section, _)| section);
        self.problems
            .iter()
            .filter(move |problem| ["", section, key].contains(&problem.key.as_str()))
    }

    /// Whether saves and exports carry no name and no time.
    #[must_use]
    pub fn anonymous(&self) -> bool {
        self.on(ANONYMOUS)
    }

    /// What is wrong, as a window says it; `None` when nothing is.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        let (first, more) = self.problems.split_first()?;
        Some(match more.len() {
            0 => tr!("A setting was not used. {first}", first = first),
            more => tr!(
                "Some settings were not used. {first} (and {more} more)",
                first = first,
                more = more
            ),
        })
    }

    /// Write `changes` into the file `var` leads to, everything else in it unchanged, and give
    /// the settings that makes. A `dry_run` gives them and writes nothing.
    ///
    /// # Errors
    /// When a key or value is not one, when the file cannot be read or parsed — it is left as it
    /// is — and when it cannot be written.
    pub fn change(
        var: impl Fn(&str) -> Option<OsString>,
        changes: Changes<'_>,
        dictionary: HasDictionary,
        dry_run: bool,
    ) -> Result<Settings, String> {
        // A key or value that is wrong is wrong in any file.
        Settings::changed("", changes, dictionary)?;
        let path = path(&var).ok_or(tr!("no home directory to keep settings in"))?;
        let said = |why: &dyn fmt::Display| format!("{}: {why}", path.display());
        let old = text_of(&path).map_err(|why| said(&why))?;
        let new = Settings::changed(&old, changes, dictionary).map_err(|why| said(&why))?;
        if !dry_run && new != old {
            path.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| crate::atomic::write(&path, &new))
                .map_err(|why| said(&why))?;
        }
        Ok(Settings::gather(Some(path), Ok(new), &var, dictionary))
    }

    /// Remember `changes` for every window. What comes back as an error is said to the person as
    /// it is.
    ///
    /// # Errors
    /// As [`Settings::change`], and when a variable decides, which writing the file would not
    /// alter.
    pub fn remember(changes: Changes<'_>) -> Result<(), String> {
        let var = |name: &str| std::env::var_os(name);
        if let Some(name) = changes
            .iter()
            .find_map(|(key, _)| Settings::outranked(var, key))
        {
            return Err(tr!(
                "The setting was not remembered: {name} is set and decides",
                name = name
            ));
        }
        Settings::change(var, changes, |_| true, false)
            .map(|_| ())
            .map_err(|why| tr!("The setting was not remembered: {why}", why = why))
    }
}

impl Settings {
    /// `text` with `changes` made in it and every other byte as it was.
    ///
    /// # Errors
    /// When a key or value is not one, or `text` cannot be parsed.
    pub fn changed(
        text: &str,
        changes: Changes<'_>,
        dictionary: HasDictionary,
    ) -> Result<String, String> {
        let mut text = text.to_owned();
        for (key, values) in changes {
            let setting = Setting::named(key).ok_or_else(|| {
                let near = nearest(key, |setting| setting.key.to_owned())
                    .map_or_else(String::new, |near| {
                        tr!("; did you mean {near}?", near = near)
                    });
                tr!("{key} is no setting{near}", key = key, near = near)
            })?;
            let values = match values {
                Some(words) => Some(
                    setting
                        .takes
                        .read(words, dictionary)
                        .ok_or_else(|| setting.wrong(words))?,
                ),
                None => None,
            };
            let document = parse(&text).map_err(|(line, why)| {
                tr!("line {line} cannot be read: {why}", line = line, why = why)
            })?;
            let at = LIST.iter().position(|one| one.key == *key).unwrap_or(0);
            let new = match &values {
                Some(values) => with(&text, &document, key, values),
                None => without(&text, &document, key),
            };
            // The edit is made in the text, so what it came to is read back before it is believed.
            let filed = Filed::read(&new, "", dictionary);
            let broken = filed.problems.iter().any(|problem| problem.key.is_empty());
            if broken || filed.values[at] != values {
                return Err(tr!(
                    "{key} cannot be changed here; edit the file",
                    key = key
                ));
            }
            text = new;
        }
        Ok(text)
    }

    /// The variable that is set and outranks the file for `key`.
    #[must_use]
    pub fn outranked(var: impl Fn(&str) -> Option<OsString>, key: &str) -> Option<String> {
        let name = Setting::named(key)?.variable();
        var(&name)
            .is_some_and(|value| !value.is_empty())
            .then_some(name)
    }

    /// The variables among `names` that look like a setting's and are none.
    #[must_use]
    pub fn stray_variables(names: impl IntoIterator<Item = String>) -> Vec<Problem> {
        names
            .into_iter()
            .filter(|name| name.starts_with("GRIND_"))
            .filter(|name| LIST.iter().all(|setting| setting.variable() != *name))
            .filter_map(|name| {
                let near = nearest(&name, Setting::variable)?;
                Some(Problem {
                    key: String::new(),
                    message: tr!(
                        "no setting has this variable; did you mean {near}?",
                        near = near
                    ),
                    place: name,
                })
            })
            .collect()
    }
}

/// The setting whose `spelling` is nearest to `name`: at most two edits away, or the same but for
/// its section.
fn nearest(name: &str, spelling: impl Fn(&Setting) -> String) -> Option<String> {
    let last = |key: &str| key.rsplit('.').next().map(str::to_owned);
    LIST.iter()
        .map(|setting| {
            let full = spelling(setting);
            let section_left_out = last(setting.key).is_some_and(|entry| {
                let entry = entry.to_uppercase().replace('-', "_");
                let name = name.to_uppercase().replace(['.', '-'], "_");
                name.trim_prefix("GRIND_") == entry
            });
            let far = if section_left_out {
                0
            } else {
                distance(name, &full)
            };
            (far, full)
        })
        .filter(|(far, _)| *far <= 2)
        .min_by_key(|(far, _)| *far)
        .map(|(_, full)| full)
}

/// Edits between two names.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.chars().enumerate() {
            let replaced = previous + usize::from(ca != cb);
            previous = row[j + 1];
            row[j + 1] = replaced.min(row[j] + 1).min(previous + 1);
        }
    }
    row.last().copied().unwrap_or_default()
}

/// Where a person's settings live — `$XDG_CONFIG_HOME`, `~/.config`, or `%APPDATA%` on Windows —
/// which every program of the suite shares, `grind/` in it. In a Flatpak `XDG_CONFIG_HOME` is the
/// sandbox's own, so the host's is used, which the sandbox is given (`packaging/flatpak/`).
pub fn config_home(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let own = if var("FLATPAK_ID").is_some() {
        "HOST_XDG_CONFIG_HOME"
    } else {
        "XDG_CONFIG_HOME"
    };
    let set = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    set(own)
        .or_else(|| set("HOME").map(|home| home.join(".config")))
        .or_else(|| set("APPDATA"))
}

fn path(var: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    Some(config_home(var)?.join("grind").join("settings.kdl"))
}

/// The file's text, empty when there is none.
fn text_of(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        read => read.map_err(|error| tr!("cannot be read: {error}", error = error)),
    }
}

/// What the file alone says.
struct Filed {
    /// For each of [`LIST`], in its order.
    values: [Option<Vec<String>>; LIST.len()],
    problems: Vec<Problem>,
    unknown: Vec<Problem>,
}

impl Filed {
    fn broken(place: String, message: String) -> Filed {
        Filed {
            values: std::array::from_fn(|_| None),
            problems: vec![Problem {
                key: String::new(),
                place,
                message,
            }],
            unknown: Vec::new(),
        }
    }

    fn read(text: &str, place: &str, dictionary: HasDictionary) -> Filed {
        let document = match parse(text) {
            Ok(document) => document,
            Err((line, why)) => {
                return Filed::broken(
                    format!("{place}:{line}"),
                    tr!("cannot be read: {why}", why = why),
                );
            }
        };
        let mut filed = Filed {
            values: std::array::from_fn(|_| None),
            problems: Vec::new(),
            unknown: Vec::new(),
        };
        let mut seen = [false; LIST.len()];
        for (key, node) in entries(&document) {
            let problem = |message| Problem {
                key: key.clone(),
                place: format!("{place}:{}", line_of(text, node_span(node).start)),
                message,
            };
            if let Some(at) = LIST.iter().position(|setting| setting.key == key) {
                let setting = &LIST[at];
                if std::mem::replace(&mut seen[at], true) {
                    filed.values[at] = None;
                    filed
                        .problems
                        .push(problem(tr!("{key} is there more than once", key = key)));
                    continue;
                }
                let words = words(node);
                let value = words.and_then(|words| setting.takes.read(&words, dictionary));
                if value.is_none() {
                    let shown: Vec<String> = node
                        .entries()
                        .iter()
                        .map(|entry| entry.to_string().trim().to_owned())
                        .collect();
                    filed.problems.push(problem(setting.wrong(&shown)));
                }
                filed.values[at] = value;
            } else if is_section(&key) {
                filed
                    .problems
                    .push(problem(format!("{key} takes its entries in {{ }}")));
            } else {
                let near = nearest(&key, |setting| setting.key.to_owned())
                    .map_or_else(String::new, |near| {
                        tr!("; did you mean {near}?", near = near)
                    });
                filed.unknown.push(problem(tr!(
                    "{key} is no setting{near}",
                    key = key,
                    near = near
                )));
            }
        }
        filed
    }
}

fn parse(text: &str) -> Result<KdlDocument, (usize, String)> {
    KdlDocument::parse(text).map_err(|error| {
        let Some(first) = error.diagnostics.first() else {
            return (1, "it is not KDL".to_owned());
        };
        let what = first.message.as_deref().or(first.help.as_deref());
        (
            line_of(text, first.span.offset()),
            what.unwrap_or("it is not KDL").to_owned(),
        )
    })
}

fn line_of(text: &str, offset: usize) -> usize {
    text.get(..offset).unwrap_or(text).matches('\n').count() + 1
}

fn is_section(name: &str) -> bool {
    LIST.iter()
        .any(|setting| setting.key.split_once('.').is_some_and(|(s, _)| s == name))
}

/// Every entry with its key. A section is not one of them, unless something is written on it that
/// belongs inside.
fn entries(document: &KdlDocument) -> Vec<(String, &KdlNode)> {
    let mut out = Vec::new();
    for node in document.nodes() {
        let name = node.name().value();
        if !is_section(name) {
            out.push((name.to_owned(), node));
            continue;
        }
        if !node.entries().is_empty() {
            out.push((name.to_owned(), node));
        }
        for child in node.iter_children() {
            out.push((format!("{name}.{}", child.name().value()), child));
        }
    }
    out
}

/// What is written after an entry's name, when it is words and nothing else.
fn words(node: &KdlNode) -> Option<Vec<String>> {
    if node.children().is_some() {
        return None;
    }
    node.entries()
        .iter()
        .map(|entry| {
            entry
                .name()
                .is_none()
                .then(|| entry.value().as_string().map(str::to_owned))?
        })
        .collect()
}

/// Where `node` sits in `text`, the space before a closing brace left out.
fn spanned(text: &str, node: &KdlNode) -> Range<usize> {
    let span = node_span(node);
    span.start..span.start + text[span].trim_end().len()
}

fn splice(text: &str, range: Range<usize>, with: &str) -> String {
    format!("{}{with}{}", &text[..range.start], &text[range.end..])
}

/// The last entry for `key`.
fn find<'a>(document: &'a KdlDocument, key: &str) -> Option<&'a KdlNode> {
    entries(document)
        .into_iter()
        .rev()
        .find_map(|(one, node)| (one == key).then_some(node))
}

fn with(text: &str, document: &KdlDocument, key: &str, values: &[String]) -> String {
    let (section, name) = match key.split_once('.') {
        Some((section, name)) => (Some(section), name),
        None => (None, key),
    };
    let words: Vec<String> = values
        .iter()
        .map(|value| repr(&KdlValue::String(value.clone())))
        .collect();
    let words = words.join(" ");
    let line = format!("{name} {words}").trim_end().to_owned();
    if let Some(node) = find(document, key) {
        return match (node.entries().first(), node.entries().last()) {
            (Some(first), Some(last)) if node.children().is_none() && !words.is_empty() => {
                splice(text, entry_span(first).start..entry_span(last).end, &words)
            }
            _ => splice(text, spanned(text, node), &line),
        };
    }
    let break_before = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let Some(section) = section else {
        return format!("{text}{break_before}{line}\n");
    };
    let Some(block) = document
        .nodes()
        .iter()
        .rfind(|node| node.name().value() == section)
    else {
        return format!("{text}{break_before}{section} {{\n    {line}\n}}\n");
    };
    let span = spanned(text, block);
    let Some(children) = block.children() else {
        return splice(text, span.end..span.end, &format!(" {{\n    {line}\n}}"));
    };
    let Some(last) = children.nodes().last() else {
        let open = text[span.clone()]
            .rfind('{')
            .map_or(span.end, |at| span.start + at + 1);
        let close = if text[open..span.end].contains('\n') {
            ""
        } else {
            "\n"
        };
        return splice(text, open..open, &format!("\n    {line}{close}"));
    };
    let last = spanned(text, last);
    match text[last.end..span.end].find('\n') {
        Some(newline) => {
            let start = text[..last.start].rfind('\n').map_or(0, |at| at + 1);
            let indent: String = text[start..last.start]
                .chars()
                .take_while(|c| c.is_whitespace())
                .collect();
            let at = last.end + newline + 1;
            splice(text, at..at, &format!("{indent}{line}\n"))
        }
        None => splice(text, last.end..last.end, &format!("; {line}")),
    }
}

fn without(text: &str, document: &KdlDocument, key: &str) -> String {
    let Some(node) = find(document, key) else {
        return text.to_owned();
    };
    let mut new = cut(text, spanned(text, node));
    // A section with nothing left in it goes too.
    if let Some((section, _)) = key.split_once('.')
        && let Ok(document) = parse(&new)
        && let Some(block) = document
            .nodes()
            .iter()
            .rfind(|node| node.name().value() == section)
    {
        let span = spanned(&new, block);
        let inside = new[span.clone()]
            .split_once('{')
            .map_or("", |(_, inside)| inside.trim_end_matches('}'));
        if block.entries().is_empty() && inside.trim().is_empty() {
            new = cut(&new, span);
        }
    }
    new
}

/// `text` without the node at `span`, and without its line when nothing else is on it.
fn cut(text: &str, span: Range<usize>) -> String {
    let start = text[..span.start].rfind('\n').map_or(0, |at| at + 1);
    let rest = &text[span.end..];
    let end = rest.find('\n').map_or(text.len(), |at| span.end + at + 1);
    let alone =
        text[start..span.start].trim().is_empty() && matches!(text[span.end..end].trim(), "" | ";");
    if alone {
        return splice(text, start..end, "");
    }
    let terminator = usize::from(rest.starts_with(';'));
    splice(text, span.start..span.end + terminator, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
// mine
locale de-DE // numbers

identity {
    name \"Ada Example\" // me
    anonymous off
}
colour blue
spelling { text auto }
";

    fn german(tag: &str) -> bool {
        tag == "de"
    }

    fn set(text: &str, key: &str, values: &[&str]) -> Result<String, String> {
        let values = values.iter().map(|value| (*value).to_owned()).collect();
        Settings::changed(text, &[(key, Some(values))], german)
    }

    fn unset(text: &str, key: &str) -> String {
        Settings::changed(text, &[(key, None)], german).unwrap()
    }

    /// A directory holding `text` as its settings, and the variables that lead to it.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str, text: Option<&str>) -> Home {
            let dir = std::env::temp_dir().join(format!("grind-{name}-{}", std::process::id()));
            std::fs::create_dir_all(dir.join("grind")).unwrap();
            if let Some(text) = text {
                std::fs::write(dir.join("grind/settings.kdl"), text).unwrap();
            }
            Home(dir)
        }

        fn var(
            &self,
            pairs: &'static [(&'static str, &'static str)],
        ) -> impl Fn(&str) -> Option<OsString> {
            let dir = self.0.clone();
            move |name| {
                if name == "XDG_CONFIG_HOME" {
                    return Some(dir.clone().into_os_string());
                }
                let (_, value) = pairs.iter().find(|(one, _)| *one == name)?;
                Some(value.into())
            }
        }

        fn read(&self, pairs: &'static [(&'static str, &'static str)]) -> Settings {
            Settings::read(self.var(pairs), german)
        }

        fn text(&self) -> String {
            std::fs::read_to_string(self.0.join("grind/settings.kdl")).unwrap()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn every_choice_offered_is_a_value_the_setting_takes() {
        for setting in &LIST {
            for choice in setting.takes.choices() {
                let words = [(*choice).to_owned()];
                assert!(
                    setting.takes.read(&words, german).is_some(),
                    "{}: {choice}",
                    setting.key
                );
            }
        }
    }

    #[test]
    fn a_setting_of_a_fixed_list_offers_it() {
        for setting in &LIST {
            if matches!(setting.takes, Takes::OnOff | Takes::Form) {
                assert!(!setting.takes.choices().is_empty(), "{}", setting.key);
            }
        }
        let none = Takes::Locale.read(&["None".to_owned()], german);
        assert_eq!(none, Some(vec!["none".to_owned()]));
    }

    #[test]
    fn a_variable_that_decides_is_named() {
        let var = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                let (_, value) = pairs.iter().find(|(one, _)| *one == name)?;
                Some(OsString::from(value))
            }
        };
        let set = var(&[("GRIND_LOCALE", "de-DE")]);
        assert_eq!(
            Settings::outranked(set, "locale").as_deref(),
            Some("GRIND_LOCALE")
        );
        assert_eq!(
            Settings::outranked(var(&[("GRIND_LOCALE", "")]), "locale"),
            None
        );
        assert_eq!(Settings::outranked(var(&[]), "locale"), None);
    }

    #[test]
    fn a_settings_file_that_cannot_be_read_is_not_an_empty_one() {
        let home = Home::new("settings-unreadable", None);
        assert_eq!(text_of(&home.0.join("absent.kdl")), Ok(String::new()));
        assert!(text_of(&home.0).is_err(), "a directory");
    }

    #[test]
    fn a_new_documents_form_is_flat_unless_the_package_is_chosen() {
        use crate::odf::Form;
        let home = Home::new("settings-form", Some("document-form package\n"));
        assert_eq!(home.read(&[]).document_form(), Form::Package);
        let flat = home.read(&[("GRIND_DOCUMENT_FORM", "flat")]);
        assert_eq!(flat.document_form(), Form::Flat);
        assert_eq!(
            flat.answer("document-form").source.to_string(),
            "GRIND_DOCUMENT_FORM"
        );
        let wrong = home.read(&[("GRIND_DOCUMENT_FORM", "zip")]);
        assert_eq!(
            wrong.document_form(),
            Form::Package,
            "passed over for the file"
        );
        assert_eq!(wrong.problems.len(), 1);
        let none = Home::new("settings-form-none", None);
        assert_eq!(none.read(&[]).document_form(), Form::Flat);
    }

    #[test]
    fn each_source_outranks_the_next() {
        let home = Home::new("settings-order", Some("locale fr-FR\n"));
        let both = home.read(&[("GRIND_LOCALE", "de_de"), ("LANG", "it_IT.UTF-8")]);
        assert_eq!(both.value("locale"), Some("de-DE"));
        assert_eq!(both.answer("locale").source.to_string(), "GRIND_LOCALE");
        let file = home.read(&[("GRIND_LOCALE", ""), ("LANG", "it_IT.UTF-8")]);
        assert_eq!(file.value("locale"), Some("fr-FR"));
        assert!(matches!(file.answer("locale").source, Source::File(_)));
        let none = Home::new("settings-order-none", None);
        let system = none.read(&[("LANG", "it_IT.UTF-8")]);
        assert_eq!(system.value("locale"), Some("it-IT"));
        assert_eq!(system.answer("locale").source, Source::System("LANG"));
        let default = none.read(&[]);
        assert_eq!(default.value("locale"), Some("none"));
        assert_eq!(default.answer("locale").source, Source::Default);
        assert!(default.problems.is_empty() && default.on("grammar.check"));
    }

    #[test]
    fn a_variable_holding_a_list_replaces_the_files() {
        let home = Home::new("settings-list", Some("grammar { ignore a b }\n"));
        assert_eq!(home.read(&[]).answer("grammar.ignore").values, ["a", "b"]);
        let settings = home.read(&[("GRIND_GRAMMAR_IGNORE", "c, d")]);
        assert_eq!(settings.answer("grammar.ignore").values, ["c", "d"]);
    }

    #[test]
    fn every_variable_is_one_settings() {
        let mut names: Vec<String> = LIST.iter().map(Setting::variable).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), LIST.len());
        assert!(names.contains(&"GRIND_VIEW_FIT_ON_OPEN".to_owned()));
    }

    #[test]
    fn every_default_is_a_value_the_setting_takes() {
        for setting in &LIST {
            if !setting.default.is_empty() {
                let read = setting.takes.read(&[setting.default.to_owned()], german);
                assert_eq!(read, Some(vec![setting.default.to_owned()]));
            }
        }
    }

    #[test]
    fn what_cannot_be_read_is_said_and_the_next_source_asked() {
        let home = Home::new(
            "settings-wrong",
            Some("locale fr-FR\nspelling {\n    text klingon\n}\ngrammar style=on\n"),
        );
        let settings = home.read(&[("GRIND_LOCALE", "nonsense!")]);
        assert_eq!(settings.value("locale"), Some("fr-FR"));
        assert_eq!(settings.value("spelling.text"), Some("auto"));
        let said: Vec<String> = settings.problems.iter().map(ToString::to_string).collect();
        assert_eq!(said.len(), 3, "{said:?}");
        assert_eq!(
            said[0],
            "GRIND_LOCALE: locale: \"nonsense!\" is not a locale such as de-DE, or none"
        );
        assert!(said[1].contains("settings.kdl:3: spelling.text: \"klingon\" is not auto"));
        assert!(said[2].contains("settings.kdl:5: grammar takes its entries in { }"));
        assert!(!settings.anonymous());
        assert!(settings.notice().unwrap().contains("and 2 more"));
    }

    #[test]
    fn anonymity_fails_closed() {
        let closed = |text: &str, pairs| {
            let home = Home::new("settings-closed", Some(text));
            home.read(pairs).anonymous()
        };
        assert!(closed("identity { anonymous on }", &[]));
        assert!(closed("identity { anonymous yes }", &[]));
        assert!(closed("identity { anonymous }", &[]));
        assert!(closed("identity anonymous", &[]));
        assert!(closed("identity { anonymous on; anonymous off }", &[]));
        assert!(closed("identity { anonymous off", &[]));
        assert!(closed("", &[("GRIND_IDENTITY_ANONYMOUS", "yes")]));
        assert!(closed("locale {", &[("GRIND_IDENTITY_ANONYMOUS", "off")]));
        assert!(!closed("identity { anonymous off }", &[]));
        assert!(!closed(
            "identity { anonymous on }",
            &[("GRIND_IDENTITY_ANONYMOUS", "off")]
        ));
        assert!(!closed("locale 1", &[]));
        let home = Home::new(
            "settings-closed-rest",
            Some("identity { anonymous yes }\nlocale fr-FR\n"),
        );
        assert_eq!(
            home.read(&[]).value("locale"),
            Some("fr-FR"),
            "the rest is as read"
        );
    }

    #[test]
    fn a_change_leaves_everything_else_as_it_was() {
        let changed = set(FILE, "locale", &["fr-FR"]).unwrap();
        assert_eq!(changed, FILE.replace("de-DE", "fr-FR"));
        let changed = set(FILE, "identity.anonymous", &["on"]).unwrap();
        assert_eq!(changed, FILE.replace("anonymous off", "anonymous on"));
        let changed = set(FILE, "identity.name", &["  Max   Example "]).unwrap();
        assert_eq!(changed, FILE.replace("Ada", "Max"));
        let changed = set(FILE, "spelling.spreadsheet", &["off"]).unwrap();
        assert_eq!(
            changed,
            FILE.replace("text auto", "text auto; spreadsheet off")
        );
        let changed = set(FILE, "view.fit-on-open", &["on"]).unwrap();
        assert_eq!(changed, format!("{FILE}view {{\n    fit-on-open on\n}}\n"));
        assert_eq!(set("", "locale", &["none"]).unwrap(), "locale none\n");
        for start in [
            "identity",
            "identity {}",
            "identity {\n    // me\n}",
            "identity {\n    anonymous off // no\n}\n",
        ] {
            let changed = set(start, "identity.name", &["Ada"]).unwrap();
            assert!(changed.contains("    name Ada\n"), "{changed}");
            assert_eq!(changed.contains("// "), start.contains("// "), "{changed}");
        }
        assert_eq!(
            set(
                "identity {\n    anonymous off // no\n}\n",
                "identity.name",
                &["Ada"]
            )
            .unwrap(),
            "identity {\n    anonymous off // no\n    name Ada\n}\n"
        );
        assert_eq!(
            set("locale   de-DE\n", "locale", &["fr-FR"]).unwrap(),
            "locale   fr-FR\n",
            "only the value is rewritten"
        );
        let rules = set("grammar { ignore a }\n", "grammar.ignore", &["a", "b:c"]).unwrap();
        assert_eq!(rules, "grammar { ignore a b:c }\n");
        assert_eq!(
            set(&rules, "grammar.ignore", &[]).unwrap(),
            "grammar { ignore }\n"
        );
    }

    #[test]
    fn an_entry_taken_out_takes_its_empty_section_along() {
        assert_eq!(
            unset(FILE, "spelling.text"),
            FILE.replace("spelling { text auto }\n", "")
        );
        assert_eq!(
            unset(FILE, "identity.anonymous"),
            FILE.replace("    anonymous off\n", "")
        );
        assert_eq!(unset(FILE, "view.fit-on-open"), FILE);
        assert!(unset(FILE, "locale").contains("// numbers"));
    }

    #[test]
    fn a_value_or_key_that_is_none_is_refused() {
        assert!(
            set(FILE, "spelling.text", &["klingon"])
                .unwrap_err()
                .contains("klingon")
        );
        assert!(set(FILE, "identity.name", &[" "]).is_err());
        assert!(set(FILE, "locale", &["de-DE", "fr-FR"]).is_err());
        assert!(
            set("locale de-DE\nlocale it-IT\n", "locale", &["fr-FR"]).is_err(),
            "an edit the file would not read back"
        );
        let said = set(FILE, "identity.anonymos", &["on"]).unwrap_err();
        assert!(said.ends_with("did you mean identity.anonymous?"), "{said}");
    }

    #[test]
    fn a_file_that_does_not_parse_is_never_written() {
        let broken = "locale de-DE\nidentity {\n";
        let home = Home::new("settings-broken", Some(broken));
        let wanted = [("locale", Some(vec!["fr-FR".to_owned()]))];
        let said = Settings::change(home.var(&[]), &wanted, german, false).unwrap_err();
        assert!(said.contains("settings.kdl: line "), "{said}");
        assert_eq!(home.text(), broken);
    }

    #[test]
    fn a_dry_run_writes_nothing_and_a_change_reads_the_file_again() {
        let home = Home::new("settings-change", Some("locale de-DE\n"));
        let on = || Some(vec!["on".to_owned()]);
        let change = |key, dry| Settings::change(home.var(&[]), &[(key, on())], german, dry);
        assert!(change("identity.anonymous", true).unwrap().anonymous());
        assert_eq!(home.text(), "locale de-DE\n");
        change("identity.anonymous", false).unwrap();
        change("grammar.style", false).unwrap();
        let settings = home.read(&[]);
        assert!(settings.anonymous() && settings.on("grammar.style"));
        assert_eq!(settings.value("locale"), Some("de-DE"));
    }

    #[test]
    fn a_node_sharing_its_line_goes_with_its_semicolon() {
        assert_eq!(cut("a 1; b 2\n", 0..3), " b 2\n");
        assert_eq!(cut("b 2 // x\na 1\n", 9..12), "b 2 // x\n");
    }

    #[test]
    fn a_name_close_to_a_settings_is_pointed_out() {
        let settings = Settings::of_text("identity { anonymos on }\ncolour blue\n", None, german);
        let said: Vec<String> = settings.unknown.iter().map(ToString::to_string).collect();
        assert_eq!(
            said,
            [
                "settings:1: identity.anonymos is no setting; did you mean identity.anonymous?",
                "settings:2: colour is no setting",
            ]
        );
        let names = [
            "GRIND_ANONYMOUS",
            "GRIND_LOCAL",
            "GRIND_HOST",
            "GRIND_LOCALE",
            "LOCALE",
        ];
        assert_eq!(distance("abc", ""), 3);
        assert_eq!(distance("a", "ab"), 1);
        assert_eq!(distance("a", "abc"), 2);
        assert_eq!(distance("abc", "a"), 2);
        assert_eq!(distance("kitten", "sitting"), 3);
        let stray = Settings::stray_variables(names.map(str::to_owned));
        let said: Vec<&str> = stray.iter().map(|problem| problem.place.as_str()).collect();
        assert_eq!(said, ["GRIND_ANONYMOUS", "GRIND_LOCAL"]);
    }

    /// A Flatpak's own configuration directory is not where the suite's settings are: the host's
    /// is, as `HOST_XDG_CONFIG_HOME` says, else the home directory's.
    #[test]
    fn a_flatpak_reads_the_hosts_settings() {
        let var = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| OsString::from(v))
            }
        };
        let plain = var(&[("XDG_CONFIG_HOME", "/c"), ("HOME", "/h")]);
        assert_eq!(config_home(plain), Some("/c".into()));
        let sandboxed = var(&[
            ("FLATPAK_ID", "io.github.fwilhe2.Text"),
            (
                "XDG_CONFIG_HOME",
                "/h/.var/app/io.github.fwilhe2.Text/config",
            ),
            ("HOME", "/h"),
        ]);
        assert_eq!(config_home(sandboxed), Some("/h/.config".into()));
        let told = var(&[("FLATPAK_ID", "x"), ("HOST_XDG_CONFIG_HOME", "/elsewhere")]);
        assert_eq!(config_home(told), Some("/elsewhere".into()));
    }
}
