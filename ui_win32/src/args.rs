// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The command line, decided without a window — portable, so tested on Linux. The terminal shell's
//! rules: **a file decides its own type**, `--sheet`/`--text` answer only the empty case, and
//! asking for one when the file is the other is an error, since a spreadsheet opened as a document
//! would show an empty one. No file and no flag is the welcome screen (`crate::welcome`); the
//! flags skip it.

use grind_core::tr;
use std::path::PathBuf;

use grind_core::DocumentKind;

/// A drive: the script to play, and where its pictures go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub script: PathBuf,
    pub out: PathBuf,
}

/// What the process was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Open a window. `path` is `None` for an empty document of `kind`'s type, and `kind` is
    /// `None` when nobody named one — the welcome screen, which is what a window with no document
    /// shows.
    Open {
        kind: Option<DocumentKind>,
        path: Option<PathBuf>,
        /// `--render-to <file>`: draw one frame, write it, exit. Not a user feature — it is how
        /// custom drawing gets an assertable output (`doc/windows-shell.md`, decision 5).
        render_to: Option<PathBuf>,
        /// `--dark`: which palette the `--render-to` frame is drawn in. A flag rather than a
        /// registry read keeps a render deterministic — the same command gives the same bytes on
        /// any machine — and lets the dark palette be looked at without a Windows machine set to
        /// dark.
        dark: bool,
        /// `--drive <script> --out <dir>`: play a script into the window and exit.
        drive: Option<Drive>,
    },
    Help,
    Version,
    /// `--register`: offer this executable for every type it opens, and exit. The window does
    /// the same on start (`crate::assoc`), so this is for a script that wants it done without
    /// one.
    Register,
    /// `--unregister`: withdraw every offer `--register` makes, and exit.
    Unregister,
    /// Something was wrong with the arguments. The string is the whole message.
    Error(String),
}

/// What `--help` prints, and what the message box shows when there is no console.
pub const USAGE: &str = grind_core::tr_later!(
    "usage: grind-win32 [--sheet|--text] [file] [--render-to <bmp> [--dark]]
                   [--drive <script> --out <dir>]
       grind-win32 --register | --unregister [--quiet]

One window, both document types. Which one opens is read out of the file, not guessed
from its name; with no file and no flag the window shows the welcome screen, where a
spreadsheet, a text document or an existing file can be chosen.

  --sheet          start an empty spreadsheet, skipping the welcome screen
  --text           start an empty text document, skipping the welcome screen
  --render-to <f>  draw one frame to a BMP and exit
  --dark           draw that frame in the dark palette
  --drive <s>      open a window, play the script's keys and clicks into it, and exit
  --out <dir>      where a drive's pictures are written
  --register       offer Grind in \"Open with\" for ODF and Excel files, and exit;
                   the window does this itself when it starts, and never changes
                   which program a double-click opens
  --unregister     withdraw that offer, and exit
  --quiet          with --register or --unregister: show no message, for a script;
                   with --version: print to stderr, not a message box
  -h, --help       this text
  -V, --version    version and build stamp
"
);

/// Parse the arguments, after the executable's own name.
pub fn parse(args: impl IntoIterator<Item = String>) -> Command {
    let mut kind: Option<DocumentKind> = None;
    let mut path: Option<PathBuf> = None;
    let mut render_to: Option<PathBuf> = None;
    let mut dark = false;
    let mut script: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut quiet = false;
    let mut args = args.into_iter();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Command::Help,
            "-V" | "--version" => return Command::Version,
            "--register" => return Command::Register,
            "--unregister" => return Command::Unregister,
            "--quiet" => quiet = true,
            "--sheet" => kind = Some(DocumentKind::Spreadsheet),
            "--text" => kind = Some(DocumentKind::Text),
            "--render-to" => match args.next() {
                Some(target) => render_to = Some(PathBuf::from(target)),
                None => return Command::Error(tr!("--render-to needs a file to write").into()),
            },
            "--dark" => dark = true,
            "--drive" => match args.next() {
                Some(path) => script = Some(PathBuf::from(path)),
                None => return Command::Error(tr!("--drive needs a script to replay").into()),
            },
            "--out" => match args.next() {
                Some(dir) => out = Some(PathBuf::from(dir)),
                None => return Command::Error(tr!("--out needs a directory").into()),
            },
            other if other.starts_with("--") => {
                return Command::Error(tr!("unknown option {option}", option = other));
            }
            // A single `-` is not a flag and not a file: this shell has no stdin to read a
            // document from, unlike the CLI, because a window cannot be handed a pipe.
            "-" => {
                return Command::Error(tr!("this shell cannot read a document from stdin").into());
            }
            other => {
                if path.is_some() {
                    return Command::Error(tr!(
                        "one file at a time, and {file} is a second",
                        file = other
                    ));
                }
                path = Some(PathBuf::from(other));
            }
        }
    }

    if quiet {
        return Command::Error(
            tr!("--quiet only means something with --register or --unregister").into(),
        );
    }
    if dark && render_to.is_none() {
        // Refused rather than ignored: a window follows the user's own theme, and a flag that
        // silently did nothing there would read as this shell failing to honour it.
        return Command::Error(tr!("--dark only means something with --render-to").into());
    }
    let drive = match (script, out) {
        (Some(script), Some(out)) => Some(Drive { script, out }),
        (Some(_), None) => return Command::Error(tr!("--drive needs --out <dir>").into()),
        (None, Some(_)) => {
            return Command::Error(tr!("--out only means something with --drive").into());
        }
        (None, None) => None,
    };
    if drive.is_some() && render_to.is_some() {
        return Command::Error(
            tr!("a render draws without a window and a drive needs one; ask for one").into(),
        );
    }
    Command::Open {
        kind,
        path,
        render_to,
        dark,
        drive,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::assert_matches;

    fn parse_str(args: &[&str]) -> Command {
        parse(args.iter().map(std::string::ToString::to_string))
    }

    fn open(args: &[&str]) -> (Option<DocumentKind>, Option<PathBuf>, Option<PathBuf>) {
        match parse_str(args) {
            Command::Open {
                kind,
                path,
                render_to,
                ..
            } => (kind, path, render_to),
            other => panic!("expected an open, got {other:?}"),
        }
    }

    /// Which palette a render was asked for.
    fn dark(args: &[&str]) -> bool {
        match parse_str(args) {
            Command::Open { dark, .. } => dark,
            other => panic!("expected an open, got {other:?}"),
        }
    }

    /// `--dark` is a property of a *render*, and on a window it is refused rather than ignored —
    /// a window follows the user's own theme, and a flag that silently did nothing there would
    /// read as this shell failing to honour it.
    #[test]
    fn dark_belongs_to_a_render_and_nowhere_else() {
        assert!(!dark(&["book.fods", "--render-to", "shot.bmp"]));
        assert!(dark(&["book.fods", "--render-to", "shot.bmp", "--dark"]));
        assert!(dark(&["--dark", "--render-to", "shot.bmp"]), "either order");
        assert_matches!(
            parse_str(&["book.fods", "--dark"]),
            Command::Error(message) if message.contains("--render-to")
        );
    }

    #[test]
    fn registering_is_a_command_of_its_own() {
        assert_eq!(parse_str(&["--register"]), Command::Register);
        assert_eq!(parse_str(&["--unregister"]), Command::Unregister);
    }

    /// An installer's spelling, and a release check's, either way round; on its own it is
    /// refused, as `--dark` is.
    #[test]
    fn quiet_goes_with_registering_and_version_only() {
        assert_eq!(parse_str(&["--register", "--quiet"]), Command::Register);
        assert_eq!(parse_str(&["--quiet", "--unregister"]), Command::Unregister);
        assert_eq!(parse_str(&["--quiet", "--version"]), Command::Version);
        assert_eq!(parse_str(&["--version", "--quiet"]), Command::Version);
        assert_matches!(parse_str(&["--quiet"]), Command::Error(_));
        assert_matches!(parse_str(&["--quiet", "book.ods"]), Command::Error(_));
    }

    /// `None` for both, and neither is a default waiting to be filled in: no path is the start
    /// screen, and no kind is nobody having said which application they wanted. `main.rs`'s
    /// `resolve` is where the two meet.
    #[test]
    fn no_arguments_names_no_document_at_all() {
        assert_eq!(open(&[]), (None, None, None));
    }

    #[test]
    fn a_file_is_taken_as_a_path() {
        assert_eq!(
            open(&["book.fods"]),
            (None, Some(PathBuf::from("book.fods")), None)
        );
    }

    #[test]
    fn the_type_flags_are_recorded_but_not_resolved_here() {
        assert_eq!(open(&["--text"]), (Some(DocumentKind::Text), None, None));
        assert_eq!(
            open(&["--sheet"]),
            (Some(DocumentKind::Spreadsheet), None, None)
        );
    }

    #[test]
    fn render_to_takes_the_next_argument() {
        let (_, path, render) = open(&["book.fods", "--render-to", "shot.bmp"]);
        assert_eq!(path, Some(PathBuf::from("book.fods")));
        assert_eq!(render, Some(PathBuf::from("shot.bmp")));
    }

    #[test]
    fn a_drive_names_its_script_and_where_its_pictures_go() {
        let Command::Open { drive, .. } =
            parse_str(&["b.fods", "--drive", "a.drive", "--out", "o"])
        else {
            panic!("expected an open");
        };
        let wanted = Drive {
            script: "a.drive".into(),
            out: "o".into(),
        };
        assert_eq!(drive, Some(wanted));
        assert_matches!(parse_str(&["--drive", "a.drive"]), Command::Error(_));
        assert_matches!(parse_str(&["--out", "o"]), Command::Error(_));
        assert_matches!(
            parse_str(&["--drive", "a", "--out", "b", "--render-to", "c.bmp"]),
            Command::Error(_)
        );
    }

    #[test]
    fn render_to_without_a_target_is_an_error() {
        assert_matches!(
            parse_str(&["--render-to"]),
            Command::Error(message) if message.contains("needs a file")
        );
    }

    #[test]
    fn help_and_version_win_wherever_they_appear() {
        assert_eq!(parse_str(&["book.fods", "--help"]), Command::Help);
        assert_eq!(parse_str(&["-h"]), Command::Help);
        assert_eq!(parse_str(&["--text", "-V"]), Command::Version);
    }

    #[test]
    fn an_unknown_option_is_refused_rather_than_ignored() {
        assert_matches!(
            parse_str(&["--fluent"]),
            Command::Error(message) if message.contains("--fluent")
        );
    }

    /// A window opens one document. Silently dropping the second would be the kind of
    /// almost-worked that costs somebody an afternoon.
    #[test]
    fn two_files_is_an_error() {
        assert_matches!(
            parse_str(&["one.fods", "two.fodt"]),
            Command::Error(message) if message.contains("second")
        );
    }

    /// Windows passes `"C:\Users\...\My Book.fods"` as one argument, already unquoted, and a
    /// path beginning with a drive letter must not look like a flag.
    #[test]
    fn a_windows_path_is_a_path() {
        let (_, path, _) = open(&["C:\\Users\\florian\\My Book.fods"]);
        assert_eq!(
            path,
            Some(PathBuf::from("C:\\Users\\florian\\My Book.fods"))
        );
    }
}
