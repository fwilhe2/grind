// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind calc`: the tape (`doc/calc.md`) from the command line, one-shot or interactive.

use grind_core::{said, tr, tr_later};
use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use grind_sheet::Tape;
use grind_sheet::locale::Locale;

use crate::failure::{DONE, REFUSED, UNREADABLE, USAGE};
use crate::report::Format;

pub(crate) struct Options<'a> {
    pub lines: &'a [String],
    pub locale: Option<Locale>,
    pub open: Option<&'a Path>,
    pub save: Option<&'a Path>,
    pub force: bool,
    pub extract: Option<&'a [String]>,
    pub nth: Option<usize>,
    pub format: Format,
}

pub(crate) fn run(options: &Options) -> u8 {
    let mut tape = match options.open {
        Some(path) => match Tape::open_file(path) {
            Ok(tape) => tape,
            Err(e) => {
                eprintln!("grind calc: {}: {e}", path.display());
                return UNREADABLE;
            }
        },
        None => Tape::new(options.locale.clone()),
    };
    let stdin = std::io::stdin();
    if options.lines.is_empty() && stdin.is_terminal() {
        return interactive(&mut tape, stdin.lock());
    }
    let lines: Vec<String> = if options.lines.is_empty() {
        stdin
            .lock()
            .lines()
            .map_while(Result::ok)
            .filter(|l| !l.trim().is_empty())
            .collect()
    } else {
        options.lines.to_vec()
    };
    let before = tape.len();
    for (i, line) in lines.iter().enumerate() {
        if let Err(e) = tape.push(line) {
            eprintln!(
                "grind calc: {}",
                tr!("line {line}: {why}", line = before + i + 1, why = e)
            );
            return USAGE;
        }
    }
    if let Some([line, number, name]) = options.extract {
        let Some(at) = handle(line, tape.len()) else {
            eprintln!(
                "grind calc: --extract: {}",
                tr!("there is no line {line}", line = line)
            );
            return USAGE;
        };
        if let Err(e) = tape.extract(at, number, options.nth, name) {
            eprintln!("grind calc: --extract: {e}");
            return REFUSED;
        }
    }
    if let Some(path) = options.save
        && let Err(message) = save(&tape, path, options.force)
    {
        eprintln!("grind calc: {message}");
        return REFUSED;
    }
    match options.format {
        Format::Json => println!("{}", json(&tape)),
        Format::Text if tape.len() == 1 && options.extract.is_none() => {
            println!("{}", tape.lines()[0].value);
        }
        Format::Text => print!("{}", rows(&tape)),
    }
    if let Some(circles) = tape.circles() {
        eprintln!("grind calc: {circles}");
    }
    DONE
}

const HELP: &str = tr_later!(
    "\
A line is a formula without its leading =. #3 reads line 3; `vat = 0.19` names a line.
  :list                          show the tape
  :edit N <line>                 replace line N
  :insert N <line>               put a line before line N
  :del N                         delete line N
  :extract N <number> <name> [K] move a number in line N into a named line before it
  :undo  :redo
  :save <file> [!]               write the tape as a spreadsheet; ! overwrites
  :open <file> [!]               read a tape saved so back; ! drops an unsaved one
  :q                             quit"
);

fn interactive(tape: &mut Tape, input: impl BufRead) -> u8 {
    eprintln!("grind calc — {}", tr!(":help for commands, :q to quit"));
    let prompt = || {
        print!("> ");
        let _ = std::io::stdout().flush();
    };
    prompt();
    let mut saved = true;
    for line in input.lines().map_while(Result::ok) {
        let line = line.trim();
        match command(tape, line, &mut saved) {
            Step::Quit => return DONE,
            Step::Show(text) => print!("{text}"),
            Step::Refused(message) => eprintln!("{message}"),
        }
        prompt();
    }
    if !saved && !tape.is_empty() {
        eprintln!("{}", tr!("the tape was not saved"));
    }
    DONE
}

enum Step {
    Show(String),
    Refused(String),
    Quit,
}

fn command(tape: &mut Tape, line: &str, saved: &mut bool) -> Step {
    if line.is_empty() {
        return Step::Show(String::new());
    }
    let Some(rest) = line.strip_prefix(':') else {
        return match tape.push(line) {
            Ok(n) => {
                *saved = false;
                let shown = &tape.lines()[n - 1];
                Step::Show(format!("#{n}  {}\n", shown.value))
            }
            Err(e) => Step::Refused(e.to_string()),
        };
    };
    let (verb, args) = rest.split_once(' ').unwrap_or((rest, ""));
    let args = args.trim();
    let len = tape.len();
    let edited = |result: grind_sheet::Result<()>, tape: &Tape, saved: &mut bool| match result {
        Ok(()) => {
            *saved = false;
            Step::Show(rows(tape))
        }
        Err(e) => Step::Refused(e.to_string()),
    };
    match verb {
        "q" | "quit" if !*saved && len > 0 => {
            Step::Refused(tr!("the tape is not saved: :save <file>, or :q! to quit anyway").into())
        }
        "q" | "quit" | "q!" => Step::Quit,
        "help" | "h" => Step::Show(format!("{}\n", said(HELP))),
        "list" | "l" => Step::Show(rows(tape)),
        "undo" | "u" => edited(
            tape.undo()
                .then_some(())
                .ok_or(grind_sheet::Error::Formula(tr!("nothing to undo").into())),
            tape,
            saved,
        ),
        "redo" => edited(
            tape.redo()
                .then_some(())
                .ok_or(grind_sheet::Error::Formula(tr!("nothing to redo").into())),
            tape,
            saved,
        ),
        "del" | "d" => match handle(args, len) {
            Some(at) => edited(tape.delete(at), tape, saved),
            None => Step::Refused(tr!("there is no line {line}", line = args)),
        },
        "edit" | "e" | "insert" | "i" => {
            let (n, text) = args.split_once(' ').unwrap_or((args, ""));
            let limit = if verb.starts_with('i') { len + 1 } else { len };
            match handle(n, limit) {
                Some(at) if verb.starts_with('i') => edited(tape.insert(at, text), tape, saved),
                Some(at) => edited(tape.edit(at, text), tape, saved),
                None => Step::Refused(tr!("there is no line {line}", line = n)),
            }
        }
        "extract" | "x" => {
            let words: Vec<&str> = args.split_whitespace().collect();
            let (n, number, name, nth) = match words.as_slice() {
                [n, number, name] => (n, number, name, None),
                [n, number, name, k] => (n, number, name, k.parse().ok()),
                _ => return Step::Refused(tr!(":extract N <number> <name> [K]").into()),
            };
            match handle(n, len) {
                Some(at) => edited(tape.extract(at, number, nth, name), tape, saved),
                None => Step::Refused(tr!("there is no line {line}", line = n)),
            }
        }
        "save" | "w" | "promote" => {
            let (file, force) = match args.strip_suffix('!') {
                Some(file) => (file.trim(), true),
                None => (args, false),
            };
            if file.is_empty() {
                return Step::Refused(tr!(":save <file>").into());
            }
            match save(tape, &PathBuf::from(file), force) {
                Ok(()) => {
                    *saved = true;
                    Step::Show(format!("{}\n", tr!("saved {file}", file = file)))
                }
                Err(message) => Step::Refused(message),
            }
        }
        "open" | "o" => {
            let (file, force) = match args.strip_suffix('!') {
                Some(file) => (file.trim(), true),
                None => (args, false),
            };
            if file.is_empty() {
                return Step::Refused(tr!(":open <file>").into());
            }
            if !*saved && len > 0 && !force {
                return Step::Refused(tr!(
                    "the tape is not saved: :save <file>, or :open {file} ! to drop it",
                    file = file
                ));
            }
            match Tape::open_file(Path::new(file)) {
                Ok(opened) => {
                    tape.replace(opened);
                    *saved = true;
                    Step::Show(rows(tape))
                }
                Err(e) => Step::Refused(format!("{file}: {e}")),
            }
        }
        _ => Step::Refused(tr!("no command :{verb}; :help lists them", verb = verb)),
    }
}

/// `#3` or `3`, 1-based, as a 0-based index below `limit`.
fn handle(text: &str, limit: usize) -> Option<usize> {
    let n: usize = text.trim().trim_start_matches('#').parse().ok()?;
    (1..=limit).contains(&n).then(|| n - 1)
}

fn save(tape: &Tape, path: &Path, force: bool) -> Result<(), String> {
    if path.exists() && !force {
        return Err(tr!(
            "{file} exists; --force (or :save {file} !) overwrites it",
            file = path.display()
        ));
    }
    crate::write::nobody_has_open(path)?;
    tape.save(path, crate::in_doubt())
        .map_err(|e| e.to_string())
}

fn rows(tape: &Tape) -> String {
    let lines = tape.lines();
    let width = lines
        .iter()
        .map(|l| l.text.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for line in lines {
        let handle = format!("#{}", line.handle);
        let _ = writeln!(out, "{handle:<4} {:<width$}  {}", line.text, line.value);
    }
    out
}

fn json(tape: &Tape) -> String {
    let lines: Vec<serde_json::Value> = tape
        .lines()
        .into_iter()
        .map(|l| {
            serde_json::json!({
                "handle": l.handle,
                "name": l.name,
                "text": l.text,
                "value": l.value,
                "error": l.error,
            })
        })
        .collect();
    serde_json::json!({ "lines": lines, "cycles": tape.cycles() }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `:open` at the interactive tape: refused over unsaved lines without `!`, then the saved
    /// tape replaces them, and a later `:q` needs no save.
    #[test]
    fn open_replaces_the_tape_and_guards_unsaved_lines() {
        let path =
            std::env::temp_dir().join(format!("grind-calc-open-{}.fods", std::process::id()));
        let mut saved = Tape::new(None);
        saved.push("a = 2").unwrap();
        saved.push("a * 21").unwrap();
        saved.save(&path, grind_sheet::Form::Flat).unwrap();

        let mut tape = Tape::new(None);
        let mut clean = true;
        assert!(matches!(command(&mut tape, "5", &mut clean), Step::Show(_)));
        let open = format!(":open {}", path.display());
        assert!(matches!(
            command(&mut tape, &open, &mut clean),
            Step::Refused(_)
        ));
        let Step::Show(rows) = command(&mut tape, &format!("{open} !"), &mut clean) else {
            panic!("not opened");
        };
        assert!(rows.contains("a = 2") && rows.contains("42"), "{rows}");
        assert!(matches!(command(&mut tape, ":q", &mut clean), Step::Quit));
        let _ = std::fs::remove_file(path);
    }
}
