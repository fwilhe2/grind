// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The language of a drive's script, which `grind-mac` and `grind-win32` both read: one step a
//! line, parsed with no window, so a mistaken script fails on its line before anything is opened.
//! `#` starts a comment and blank lines are nothing.
//!
//! ```text
//! key cmd+b            a key, with its modifiers; cmd is the Mac's alone
//! type Total           text, a character at a time
//! click 120,40         a click where the grid shows that point, from its top left cell
//! menu Format/Bold     a menu item, by its English titles
//! wait 0.5             nothing, for that many seconds
//! snap bold            a picture of the window, under that name in the output directory
//! save                 File ▸ Save
//! mark ´               an input method's marked text (Mac)
//! commit é             an input method's commit (Mac)
//! sidebar Data.C3      the sidebar row whose title holds this, chosen (Mac)
//! open /tmp/big.fods   that file opened as File ▸ Open does, and how the windows answered (Mac)
//! giveup /tmp/big.fods the same, and Cancel pressed when a window says it takes long (Mac)
//! meanwhile 22 33      each typed, with Return, once a long recalculation runs (Mac)
//! a11y                 what the document tells a screen reader, printed
//! ```

/// One step of a drive.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Key(Key),
    /// Typed text, one key event per character.
    Type(String),
    /// A click in the grid view, in points from its top left.
    Click {
        x: f64,
        y: f64,
    },
    /// A menu item, by the titles from the menu bar down.
    Menu(Vec<String>),
    Wait(f64),
    /// A snapshot of the window, under this name.
    Snap(String),
    Save,
    /// Marked text, all of it the input method's selection's end — what a dead key leaves.
    Mark(String),
    /// Text an input method commits.
    Commit(String),
    /// The sidebar row whose title holds this text, chosen.
    Sidebar(String),
    /// The file at this path opened; with `true`, given up on the way.
    Open(String, bool),
    /// Each typed, with Return after it, once the next long recalculation is running.
    Meanwhile(Vec<String>),
    /// The key view's accessibility attributes and the grid's last announcement, printed as an
    /// `a11y:` line — decision 10's floor, asserted rather than hoped for.
    Accessibility,
}

/// The modifier keys held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
}

/// A key and its modifiers: one of [`NAMED`], or the character it types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub mods: Mods,
    pub name: String,
}

/// The keys a script calls by name. `delete` is the one above Return, Windows' Backspace.
pub const NAMED: &[&str] = &[
    "return",
    "tab",
    "space",
    "delete",
    "escape",
    "forwarddelete",
    "left",
    "right",
    "down",
    "up",
    "home",
    "end",
    "pageup",
    "pagedown",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
];

/// `cmd+shift+z`, `left`, `f2`, `a` — modifiers joined with `+`, the key last.
fn parse_key(spec: &str) -> Result<Key, String> {
    let mut mods = Mods::default();
    let mut parts: Vec<&str> = spec.split('+').collect();
    let key = parts.pop().filter(|key| !key.is_empty()).ok_or("no key")?;
    for part in parts {
        match part.to_ascii_lowercase().as_str() {
            "cmd" | "command" => mods.command = true,
            "shift" => mods.shift = true,
            "opt" | "option" | "alt" => mods.option = true,
            "ctrl" | "control" => mods.control = true,
            other => return Err(format!("`{other}` is not a modifier")),
        }
    }
    let lower = key.to_ascii_lowercase();
    if NAMED.contains(&lower.as_str()) {
        return Ok(Key { mods, name: lower });
    }
    if key.chars().count() == 1 {
        return Ok(Key {
            mods,
            name: key.to_owned(),
        });
    }
    Err(format!("`{key}` is not a key"))
}

/// A script, parsed — or the first line that is not a step, 1-based, and why.
pub fn parse(script: &str) -> Result<Vec<Step>, (usize, String)> {
    let mut steps = Vec::new();
    for (index, line) in script.lines().enumerate() {
        let line = line
            .split_once('#')
            .map_or(line, |(before, _)| before)
            .trim();
        if line.is_empty() {
            continue;
        }
        let fail = |message: String| (index + 1, message);
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        let step = match verb {
            "key" => Step::Key(parse_key(rest).map_err(fail)?),
            "type" if !rest.is_empty() => Step::Type(rest.to_owned()),
            "click" => {
                let (x, y) = rest
                    .split_once(',')
                    .and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)))
                    .ok_or_else(|| fail(format!("`{rest}` is not a point like 120,40")))?;
                Step::Click { x, y }
            }
            "menu" if !rest.is_empty() => Step::Menu(
                rest.split('/')
                    .map(|title| title.trim().to_owned())
                    .collect(),
            ),
            "wait" => Step::Wait(
                rest.parse::<f64>()
                    .ok()
                    .filter(|seconds| (0.0..=60.0).contains(seconds))
                    .ok_or_else(|| fail(format!("`{rest}` is not a number of seconds")))?,
            ),
            "snap" if is_name(rest) => Step::Snap(rest.to_owned()),
            "snap" => return Err(fail(format!("`{rest}` is not a snapshot name"))),
            "save" if rest.is_empty() => Step::Save,
            "mark" if !rest.is_empty() => Step::Mark(rest.to_owned()),
            "commit" if !rest.is_empty() => Step::Commit(rest.to_owned()),
            "sidebar" if !rest.is_empty() => Step::Sidebar(rest.to_owned()),
            "open" | "giveup" if !rest.is_empty() => Step::Open(rest.to_owned(), verb == "giveup"),
            "meanwhile" if !rest.is_empty() => {
                Step::Meanwhile(rest.split_whitespace().map(str::to_owned).collect())
            }
            "a11y" if rest.is_empty() => Step::Accessibility,
            other => return Err(fail(format!("`{other}` is not a step"))),
        };
        steps.push(step);
    }
    Ok(steps)
}

/// What a drive prints of a recalculation: how long it took, how long the window went without
/// looking at its events, and how many of them waited for it.
#[cfg(any(windows, target_os = "macos"))]
pub fn recalculated(
    took: std::time::Duration,
    longest: std::time::Duration,
    held: usize,
) -> String {
    let (took, longest) = (took.as_millis(), longest.as_millis());
    format!("recalculated: {took} ms, without an answer {longest} ms, {held} held")
}

/// A snapshot's name becomes a file name, so it is letters, digits, `-` and `_` only.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_is_one_step_a_line() {
        let script = "\
            # make the label bold\n\
            click 120,40\n\
            key cmd+b\n\
            \n\
            type Total   # and retype it\n\
            menu Format/Bold\n\
            wait 0.5\n\
            snap bold\n\
            save\n";
        let steps = parse(script).unwrap();
        assert_eq!(steps.len(), 7);
        assert_eq!(steps[0], Step::Click { x: 120.0, y: 40.0 });
        assert_eq!(
            steps[1],
            Step::Key(Key {
                mods: Mods {
                    command: true,
                    ..Mods::default()
                },
                name: "b".into()
            })
        );
        assert_eq!(steps[2], Step::Type("Total".into()));
        assert_eq!(steps[3], Step::Menu(vec!["Format".into(), "Bold".into()]));
        assert_eq!(steps[4], Step::Wait(0.5));
        assert_eq!(steps[5], Step::Snap("bold".into()));
        assert_eq!(steps[6], Step::Save);
    }

    #[test]
    fn cells_are_typed_during_a_recalculation() {
        assert_eq!(
            parse("meanwhile 22 33").unwrap(),
            [Step::Meanwhile(vec!["22".into(), "33".into()])]
        );
    }

    #[test]
    fn an_input_method_marks_and_commits() {
        assert_eq!(
            parse("mark \u{b4}\ncommit \u{e9}").unwrap(),
            [Step::Mark("\u{b4}".into()), Step::Commit("\u{e9}".into())]
        );
    }

    /// A mistake fails on its own line, before a runner launches anything.
    #[test]
    fn a_mistake_names_its_line() {
        assert_eq!(parse("key cmd+b\nclick here").unwrap_err().0, 2);
        assert_eq!(parse("frobnicate").unwrap_err().0, 1);
        assert!(parse("key hyper+b").unwrap_err().1.contains("modifier"));
        assert!(parse("key banana").is_err());
        assert!(parse("wait forever").is_err());
        assert!(
            parse("wait 600").is_err(),
            "a drive is not allowed to sleep"
        );
        assert!(parse("snap ../escape").is_err(), "a name, not a path");
        assert!(parse("save now").is_err());
        assert!(parse("type").is_err());
        assert!(parse("mark").is_err(), "marked text is some text");
        assert!(parse("sidebar").is_err(), "a row is named by some text");
        assert_eq!(parse("a11y").unwrap(), [Step::Accessibility]);
        assert_eq!(
            parse("open a b.fods\ngiveup c.fods").unwrap(),
            [
                Step::Open("a b.fods".into(), false),
                Step::Open("c.fods".into(), true)
            ]
        );
        assert!(parse("a11y now").is_err());
        assert_eq!(
            parse("sidebar Data.C3").unwrap(),
            [Step::Sidebar("Data.C3".into())]
        );
        assert_eq!(parse("# only a comment\n\n").unwrap(), vec![]);
    }
}
