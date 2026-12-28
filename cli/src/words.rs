// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The command line in the person's language: which catalogue is spoken, and clap's help with every
//! text looked up in it (`doc/translation.md`). The sentences themselves stand where they are said.

use clap::{Arg, Command, CommandFactory as _, FromArgMatches as _, Parser as _};
use grind_core::{said, tr};

use crate::args::Cli;

/// The command line, and with a `language` its help and everything grind says in it. English is what
/// the code says already.
pub(crate) fn parse(
    args: &[std::ffi::OsString],
    language: Option<&str>,
) -> Result<Cli, clap::Error> {
    if !grind_open::speak(language) {
        return Cli::try_parse_from(args);
    }
    let mut command = Cli::command();
    // Makes the texts clap adds itself: --help, --version and the verb `help`.
    command.build();
    let mut matches = translated(command).try_get_matches_from(args)?;
    Cli::from_arg_matches_mut(&mut matches)
}

/// `command` and every verb under it, with their texts looked up.
fn translated(mut command: Command) -> Command {
    let texts = [
        command.get_about(),
        command.get_long_about(),
        command.get_after_long_help(),
    ];
    let [about, long, after] =
        texts.map(|text| text.map(|text| said(&text.to_string()).to_owned()));
    if let Some(about) = about {
        command = command.about(about);
    }
    if let Some(long) = long {
        command = command.long_about(long);
    }
    if let Some(after) = after {
        command = command.after_long_help(after);
    }
    command
        .subcommand_help_heading(tr!("Commands"))
        .help_template(format!(
            "{{before-help}}{{about-with-newline}}\n{} {{usage}}\n\n{{all-args}}{{after-help}}",
            tr!("Usage:")
        ))
        .mut_args(argument)
        .mut_subcommands(translated)
}

fn argument(mut arg: Arg) -> Arg {
    let texts = [arg.get_help(), arg.get_long_help()];
    let [help, long] = texts.map(|text| text.map(|text| said(&text.to_string()).to_owned()));
    if let Some(help) = help {
        arg = arg.help(help);
    }
    if let Some(long) = long {
        arg = arg.long_help(long);
    }
    // Under a heading of their own, clap would list the positions by name.
    match arg.get_index() {
        Some(at) => arg.help_heading(tr!("Arguments")).display_order(at),
        None => arg.help_heading(tr!("Options")),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use grind_core::Catalogue;

    use super::*;

    const GERMAN: &str = include_str!("../../po/de.po");

    /// Texts said in English only: of the help, where the settings are looked up one by one; of the
    /// rest of this crate, where they are what a script reads or a file holds; and of the GNOME
    /// windows. They only go down.
    const HELP_LEFT: usize = 1;
    const SENTENCES_LEFT: usize = 87;
    const WINDOWS_LEFT: usize = 226;

    /// The crates of the clients with a screen, and the ones under them that say something.
    const WINDOWS: [&str; 7] = [
        "ui_sheet_gtk",
        "ui_text_gtk",
        "ui_tui",
        "ui_web",
        "ui_web_print",
        "ui_win32",
        "ui_mac",
    ];
    const UNDER: [&str; 10] = [
        "core", "sheet", "text", "open", "spell", "print", "ooxml", "xlsx", "docx", "grammar",
    ];

    /// Every text of the help that a person can be shown in another language.
    fn help() -> BTreeSet<String> {
        fn collect(command: &Command, out: &mut BTreeSet<String>) {
            let own = [
                command.get_about(),
                command.get_long_about(),
                command.get_after_long_help(),
            ];
            let args = command
                .get_arguments()
                .flat_map(|arg| [arg.get_help(), arg.get_long_help()]);
            out.extend(
                own.into_iter()
                    .chain(args)
                    .flatten()
                    .map(ToString::to_string),
            );
            for verb in command.get_subcommands() {
                collect(verb, out);
            }
        }
        // clap builds every verb in one frame, which a debug build's test thread has no room for.
        std::thread::Builder::new()
            .stack_size(32 << 20)
            .spawn(|| {
                let mut command = Cli::command();
                command.build();
                let mut out = BTreeSet::new();
                collect(&command, &mut out);
                out
            })
            .unwrap()
            .join()
            .unwrap()
    }

    /// The string literals of `source` outside its tests, and whether each is given to `tr!` or is
    /// a title or a group of a table that looks them up: the browser's commands, Windows' menus.
    fn literals(source: &str) -> Vec<(String, bool)> {
        let source = source.replace("#[cfg(test)]\npub mod ", "#[cfg(test)]\nmod ");
        let mut parts = source.split("#[cfg(test)]\nmod ");
        let mut source = parts.next().unwrap().to_owned();
        for part in parts {
            source.push_str(part.split_once("\n}\n").map_or("", |(_, after)| after));
        }
        let mut out = Vec::new();
        let mut rest = source.as_str();
        let mut more = 0;
        while let Some(at) = rest.find(['"', '/', '\'']) {
            let (before, from) = rest.split_at(at);
            if from.starts_with("//") {
                rest = from.split_once('\n').map_or("", |(_, next)| next);
                continue;
            }
            // A quote as a character is not the start of a text.
            if let Some(after) = ["'\"'", "'\\\"'"].iter().find_map(|q| from.strip_prefix(q)) {
                rest = after;
                continue;
            }
            if !from.starts_with('"') {
                rest = &from[1..];
                continue;
            }
            let mut text = String::new();
            let mut chars = from[1..].char_indices();
            let mut end = from.len();
            while let Some((at, c)) = chars.next() {
                match c {
                    '"' => {
                        end = at + 2;
                        break;
                    }
                    '\\' => match chars.next().unwrap().1 {
                        'n' => text.push('\n'),
                        't' => text.push_str("\\t"),
                        '\n' => {
                            let left = chars.as_str();
                            let blank = left.len() - left.trim_start().len();
                            for _ in 0..left[..blank].chars().count() {
                                chars.next();
                            }
                        }
                        other => text.push(other),
                    },
                    c => text.push(c),
                }
            }
            let before = before.trim_end();
            let given_to = |name: &str| {
                before
                    .strip_suffix(name)
                    .is_some_and(|b| !b.ends_with(|c: char| c.is_alphanumeric() || c == '_'))
            };
            let plural = given_to("tr_n!(");
            let one = ["tr!(", "tr_later!(", "command(", "standard(", "tagged("]
                .into_iter()
                .any(given_to);
            // Windows' menu labels hold the keyboard's letter and the shortcut as well.
            let label = ["label:", "title:", "spoken("].into_iter().any(given_to);
            if given_to("reason =") {
                // A lint's, for whoever reads the code.
            } else if label && text.contains('&') {
                let name = text
                    .split_once("\\t")
                    .map_or(text.as_str(), |(name, _)| name);
                out.push((name.replace('&', ""), true));
            } else {
                out.push((text, plural || one || more > 0));
            }
            more = if plural {
                1
            } else if given_to("cmd(") {
                2
            } else {
                usize::saturating_sub(more, 1)
            };
            rest = &from[end..];
        }
        out
    }

    /// What a person reads in the browser's page: its texts, and the labels of its elements.
    fn page() -> BTreeSet<String> {
        let mut page = include_str!("../../ui_web/index.html").to_owned();
        for (from, to) in [("<!--", "-->"), ("<script", "</script>")] {
            while let Some(at) = page.find(from) {
                let end = page[at..].find(to).unwrap();
                page.replace_range(at..at + end + to.len(), "");
            }
        }
        let mut out = Vec::new();
        for part in page.split('<').skip(1) {
            let (tag, text) = part.split_once('>').unwrap();
            out.push(text);
            for name in [
                " title=\"",
                " aria-label=\"",
                " placeholder=\"",
                " label=\"",
            ] {
                let tag = tag.split_once(name).map(|(_, label)| label);
                out.extend(tag.and_then(|label| label.split_once('"')).map(|(l, _)| l));
            }
        }
        out.into_iter()
            .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|text| text.chars().filter(|c| c.is_alphabetic()).count() > 2)
            .filter(|text| text != "grind")
            .collect()
    }

    /// Two words in a row, which is what tells a sentence from a name. A tag of HTML has none.
    fn is_sentence(text: &str) -> bool {
        let mut inside = false;
        let text: String = (text.chars())
            .filter(|c| {
                let was = inside;
                inside = *c == '<' || (inside && *c != '>');
                !was && !inside
            })
            .collect();
        let words: Vec<&str> = text.split(' ').collect();
        let word = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count() > 1;
        words.array_windows().any(|[a, b]| word(a) && word(b))
    }

    /// Each literal of the crate in the directory `name`, but for the help's, which is asked of
    /// clap instead.
    fn said_in(name: &str) -> Vec<(String, bool)> {
        fn collect(dir: &Path, out: &mut Vec<(String, bool)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && !path.ends_with("cli/src/args.rs")
                {
                    let found = literals(&std::fs::read_to_string(&path).unwrap());
                    // A drive speaks to whoever wrote its script, in the script's language.
                    let drive = path.ends_with("drive.rs") || path.ends_with("script.rs");
                    out.extend(found.into_iter().filter(|(_, wrapped)| *wrapped || !drive));
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut out = Vec::new();
        collect(&root.join(name).join("src"), &mut out);
        out
    }

    /// How many of `said` a person reads and `tr!` does not have.
    fn left(said: &[(String, bool)], is_read: impl Fn(&str) -> bool) -> usize {
        let left: BTreeSet<&str> = (said.iter())
            .filter(|(text, wrapped)| !wrapped && is_read(text))
            .map(|(text, _)| text.as_str())
            .collect();
        left.len()
    }

    /// The names in a sentence that a value replaces.
    fn names(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|rest| rest.split_once('}'))
            .map(|(name, _)| name)
            .collect()
    }

    /// The catalogue holds what the program says and nothing else, a translation names the same
    /// values as its sentence, and what is not translated is counted.
    #[test]
    fn the_german_is_that_of_the_program() {
        let german = Catalogue::read(GERMAN).unwrap();
        let help = help();
        let here = said_in("cli");
        let windows: Vec<_> = WINDOWS.into_iter().flat_map(said_in).collect();
        let under: Vec<_> = UNDER.into_iter().flat_map(said_in).collect();
        let all = || here.iter().chain(&windows).chain(&under);
        let page = page();
        let wrapped: BTreeSet<&str> = all()
            .filter(|(_, wrapped)| *wrapped)
            .map(|(text, _)| text.as_str())
            .chain(page.iter().map(String::as_str))
            .collect();
        // Under the windows are lists whose labels a window looks up itself.
        let known: BTreeSet<&str> = (all().map(|(text, _)| text.as_str()))
            .chain(page.iter().map(String::as_str))
            .collect();
        for english in german.sentences() {
            assert!(
                help.contains(english) || known.contains(english),
                "po/de.po translates what grind does not say: {english:?}"
            );
            if wrapped.contains(english) {
                for form in german.of(english).unwrap() {
                    let count = BTreeSet::from(["count"]);
                    let (form, english) = (names(form), names(english));
                    assert_eq!(&form - &count, &english - &count, "{form:?}");
                }
            }
        }
        // The second of a pair is found by its first.
        let plurals: BTreeSet<String> = (GERMAN.lines())
            .filter_map(|line| line.strip_prefix("msgid_plural \"")?.strip_suffix('"'))
            .map(|text| text.replace("\\\"", "\""))
            .collect();
        let missing: Vec<&&str> = (wrapped.iter())
            .filter(|text| german.of(text).is_none() && !plurals.contains(**text))
            .collect();
        assert!(missing.is_empty(), "not in po/de.po: {missing:#?}");

        let help_left = help.iter().filter(|text| german.of(text).is_none());
        assert_eq!(
            (
                help_left.count(),
                left(&here, is_sentence),
                left(&windows, is_sentence)
            ),
            (HELP_LEFT, SENTENCES_LEFT, WINDOWS_LEFT),
            "wrap new sentences in tr! and translate them in po/de.po; where the counts went down, \
             lower them here"
        );
    }

    #[test]
    fn a_literal_is_told_from_a_comment_and_a_character() {
        let source = "// \"no\"\nlet a = '\"'; f(\"one \\\n   two\"); tr!(\"a \\\"b\\\"\"); \
                      tr_n!(\"x\", \"y\", 2); include_str!(\"z\"); \
                      cmd(\"id\", \"Go\", \"View\", \"F5\"); \
                      label: \"Go &On\\tF6\"";
        let found = literals(source);
        let found: Vec<(&str, bool)> = found.iter().map(|(t, w)| (t.as_str(), *w)).collect();
        let wanted = [
            ("one two", false),
            ("a \"b\"", true),
            ("x", true),
            ("y", true),
            ("z", false),
            ("id", false),
            ("Go", true),
            ("View", true),
            ("F5", false),
            ("Go On", true),
        ];
        assert_eq!(found, wanted);
    }
}
