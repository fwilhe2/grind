// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The command line in the person's language: which catalogue is spoken, and clap's help with every
//! text looked up in it (`doc/translation.md`). The sentences themselves stand where they are said.

use clap::{Arg, Command, CommandFactory as _, FromArgMatches as _, Parser as _};
use grind_core::{Catalogue, said, speak, tr};

use crate::args::Cli;

const GERMAN: &str = include_str!("../../po/de.po");

/// The command line, and with a `language` its help and everything grind says in it. English is what
/// the code says already.
pub(crate) fn parse(
    args: &[std::ffi::OsString],
    language: Option<&str>,
) -> Result<Cli, clap::Error> {
    let catalogue = match language {
        Some("de") => GERMAN,
        _ => return Cli::try_parse_from(args),
    };
    // A test reads each catalogue, so one that is built in can be read.
    speak(Catalogue::read(catalogue).unwrap_or_default());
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

    use super::*;

    /// Help texts and sentences of this crate still said in English only. Both only go down.
    const HELP_LEFT: usize = 135;
    const SENTENCES_LEFT: usize = 192;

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

    /// The string literals of `source` before its tests, and whether each is given to `tr!`.
    fn literals(source: &str) -> Vec<(String, bool)> {
        let source = source.split("#[cfg(test)]\nmod ").next().unwrap();
        let mut out = Vec::new();
        let mut rest = source;
        let mut second = false;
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
            out.push((text, plural || second || given_to("tr!(")));
            second = plural;
            rest = &from[end..];
        }
        out
    }

    /// Two words in a row, which is what tells a sentence from a name.
    fn is_sentence(text: &str) -> bool {
        let words: Vec<&str> = text.split(' ').collect();
        let word = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count() > 1;
        words.array_windows().any(|[a, b]| word(a) && word(b))
    }

    /// Each literal of this crate but the help's, which is asked of clap instead.
    fn said_here() -> Vec<(String, bool)> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "rs") && !path.ends_with("args.rs") {
                out.extend(literals(&std::fs::read_to_string(path).unwrap()));
            }
        }
        out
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
        let here = said_here();
        let wrapped: BTreeSet<&str> = (here.iter())
            .filter(|(_, wrapped)| *wrapped)
            .map(|(text, _)| text.as_str())
            .collect();
        for english in german.sentences() {
            assert!(
                help.contains(english) || wrapped.contains(english),
                "po/de.po translates what grind does not say: {english:?}"
            );
            if wrapped.contains(english) {
                for form in german.of(english).unwrap() {
                    assert_eq!(names(form), names(english), "{form:?}");
                }
            }
        }
        // The second of a pair is found by its first.
        let plurals = GERMAN.matches("\nmsgid_plural ").count();
        let missing: Vec<&&str> = (wrapped.iter())
            .filter(|text| german.of(text).is_none())
            .collect();
        assert_eq!(missing.len(), plurals, "not in po/de.po: {missing:#?}");

        let help_left = help.iter().filter(|text| german.of(text).is_none()).count();
        let sentences: BTreeSet<&str> = (here.iter())
            .filter(|(text, wrapped)| !wrapped && is_sentence(text))
            .map(|(text, _)| text.as_str())
            .collect();
        assert_eq!(
            (help_left, sentences.len()),
            (HELP_LEFT, SENTENCES_LEFT),
            "wrap new sentences in tr! and translate them in po/de.po; where the counts went down, \
             lower them here"
        );
    }

    #[test]
    fn a_literal_is_told_from_a_comment_and_a_character() {
        let source = "// \"no\"\nlet a = '\"'; f(\"one \\\n   two\"); tr!(\"a \\\"b\\\"\"); \
                      tr_n!(\"x\", \"y\", 2); include_str!(\"z\")";
        let found = literals(source);
        let found: Vec<(&str, bool)> = found.iter().map(|(t, w)| (t.as_str(), *w)).collect();
        let wanted = [
            ("one two", false),
            ("a \"b\"", true),
            ("x", true),
            ("y", true),
            ("z", false),
        ];
        assert_eq!(found, wanted);
    }
}
