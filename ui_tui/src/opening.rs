// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A file opened on a worker thread, so the terminal is drawn and answers while a large one is
//! read. The document already open stays until the new one is there, and is what an open that
//! fails or is given up goes back to.

use grind_core::tr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use grind_core::DocumentKind;
use grind_open::{Document, Imported, Left, Opened, Unopened};
use grind_print::session::Prepared;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::widgets::{Clear, Paragraph};

use crate::app::RedrawFlag;
use crate::recovery::Recovered;
use crate::{Pane, chrome, sheet, text};

/// How long an open may take before the screen says so: most files are there sooner, and would
/// only make it flicker.
pub const SOON: Duration = Duration::from_millis(400);

/// The worker's name, by which the panic hook leaves the terminal to the thread that has it.
pub const WORKER: &str = "opening";

/// The main thread's stack on Linux and macOS, and what the Windows build links with: the
/// readers recurse into nested elements, and a thread has 2 MiB unless told otherwise.
const STACK: usize = 8 << 20;

/// A file being opened.
pub struct Opening {
    path: PathBuf,
    asked: Option<DocumentKind>,
    /// Whether it is work left behind, which no file of this name holds.
    recovered: bool,
    answer: Receiver<Result<Ready, Unopened>>,
}

/// What the worker hands over: everything slow is done.
enum Ready {
    Sheet(Box<sheet::app::App>),
    /// The pages belong to the thread that draws them, so the pane is made there.
    Text {
        app: Box<grind_text::App>,
        pages: Box<Prepared>,
        path: Option<PathBuf>,
        imported: Option<Imported>,
        recovered: Option<Box<Recovered>>,
    },
}

impl Opening {
    /// Start opening `path`, as a document of the kind `asked` for if one was.
    pub fn start(path: PathBuf, asked: Option<DocumentKind>) -> Self {
        let given = path.clone();
        Self::on_worker(path, asked, false, move || ready(&given, asked))
    }

    /// Start opening work left behind.
    pub fn recover(left: Left) -> Self {
        let name = PathBuf::from(left.name());
        Self::on_worker(name, None, true, move || recovered(&left))
    }

    fn on_worker(
        path: PathBuf,
        asked: Option<DocumentKind>,
        recovered: bool,
        ready: impl FnOnce() -> Result<Ready, Unopened> + Send + 'static,
    ) -> Self {
        let (send, answer) = channel();
        let worker = std::thread::Builder::new()
            .name(WORKER.to_owned())
            .stack_size(STACK)
            // Nobody listens once the open was given up; what it read is then dropped here.
            .spawn(move || drop(send.send(ready())));
        // A thread that could not start leaves no sender, which `wait` reports.
        drop(worker);
        Opening {
            path,
            asked,
            recovered,
            answer,
        }
    }

    /// The pane, or why there is none, if either is there within `time`.
    pub fn wait(&self, time: Duration) -> Option<Result<Pane, String>> {
        let answer = match self.answer.recv_timeout(time) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => Err(Unopened::Failed(
                tr!("the file was too much for the reader").to_owned(),
            )),
        };
        Some(match answer {
            Ok(ready) if self.recovered => Ok(ready.pane()),
            Ok(ready) => {
                crate::recent::note(&self.path);
                let mut pane = ready.pane();
                if let Some(notice) = crate::recovery::notice(&self.path) {
                    pane.shell().say(notice);
                }
                Ok(pane)
            }
            Err(why) => Err(self.explain(&why)),
        })
    }

    fn explain(&self, why: &Unopened) -> String {
        let shown = self.path.display().to_string();
        if let Unopened::Other(found) = why
            && let Err(disagreement) = grind_core::kind::reconcile(self.asked, *found, &shown)
        {
            return disagreement;
        }
        format!("{shown}: {why}")
    }

    fn name(&self) -> String {
        chrome::file_name(Some(&self.path))
    }

    /// What the document gone back to says once the open was given up.
    pub fn given_up(&self) -> String {
        tr!("stopped opening {name}", name = self.name())
    }

    /// Whether `key` gives the open up. Every other key is refused meanwhile.
    pub fn stops(key: &KeyEvent) -> bool {
        key.kind == KeyEventKind::Press
            && (key.code == KeyCode::Esc
                || key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
    }

    /// Say what is being waited for, on the row where every pane has its status.
    pub fn draw(&self, frame: &mut Frame<'_>) {
        let area = frame.area();
        let row = Rect {
            y: area.bottom().saturating_sub(1),
            height: area.height.min(1),
            ..area
        };
        let said = tr!(" Opening {name} — Esc stops", name = self.name());
        frame.render_widget(Clear, row);
        frame.render_widget(Paragraph::new(said).style(chrome::status_style()), row);
    }
}

fn load(core: &grind_sheet::App, document: grind_sheet::Document) -> Result<(), Unopened> {
    core.open_document(document)
        .map_err(|error| Unopened::Failed(error.to_string()))
}

/// Work left behind, as it was: unsaved, and written where it was before unless that file has
/// been written since.
fn recovered(left: &Left) -> Result<Ready, Unopened> {
    let (document, taken) = left.open()?;
    let path = left.saves_to().map(Path::to_owned);
    let said = if left.is_overtaken() {
        tr!("recovered — its file was changed since: :w a new name to save it")
    } else {
        tr!("recovered — :w to save it")
    };
    let recovered = Recovered {
        name: left.title(),
        taken,
        said: said.to_owned(),
    };
    Ok(match document {
        Document::Sheet(document) => {
            let core = grind_sheet::App::new();
            load(&core, *document)?;
            let pane = crate::sheet_pane(core, path, None).recovered(recovered);
            Ready::Sheet(Box::new(pane))
        }
        Document::Text(app) => Ready::Text {
            pages: Box::new(Prepared::new(&app, false)),
            app,
            path,
            imported: None,
            recovered: Some(Box::new(recovered)),
        },
    })
}

fn ready(path: &Path, asked: Option<DocumentKind>) -> Result<Ready, Unopened> {
    let Opened { document, imported } = grind_open::open(path, asked)?;
    let path = saves_to(path, imported.as_ref());
    Ok(match document {
        Document::Sheet(document) => {
            let core = grind_sheet::App::new();
            load(&core, *document)?;
            let cut = path
                .as_deref()
                .filter(|_| core.is_cut_short())
                .map(cut_short);
            let mut pane = crate::sheet_pane(core, path, imported);
            if let Some(cut) = cut {
                pane.say(cut);
            }
            Ready::Sheet(Box::new(pane))
        }
        Document::Text(app) => {
            let pages = Box::new(Prepared::new(&app, false));
            Ready::Text {
                app,
                pages,
                path,
                imported,
                recovered: None,
            }
        }
    })
}

/// The path `:w` writes to: none for an import, which must be told where the ODF document goes
/// and cannot write over the file it came from.
/// What the status bar says over a document whose file ended in the middle.
fn cut_short(path: &Path) -> String {
    grind_open::cut_short(&path.display().to_string())
}

fn saves_to(path: &Path, imported: Option<&Imported>) -> Option<PathBuf> {
    imported.is_none().then(|| path.to_owned())
}

impl Ready {
    fn pane(self) -> Pane {
        match self {
            Ready::Sheet(pane) => Pane::Sheet(pane),
            Ready::Text {
                app,
                pages,
                path,
                imported,
                recovered,
            } => {
                let redraw = Arc::new(RedrawFlag::default());
                redraw.raise();
                let cut = path
                    .as_deref()
                    .filter(|_| app.is_cut_short())
                    .map(cut_short);
                let mut pane = text::app::App::new(Arc::new(*app), redraw, path)
                    .spelling()
                    .grammar()
                    .recalling()
                    .noticed(imported)
                    .paged_with(*pages)
                    .warned();
                if let Some(cut) = cut {
                    pane.say(cut);
                }
                Pane::Text(Box::new(match recovered {
                    Some(recovered) => pane.recovered(*recovered),
                    None => pane,
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    const LONG: Duration = Duration::from_mins(1);

    fn sample(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name)
    }

    fn open(path: PathBuf, asked: Option<DocumentKind>) -> Result<Pane, String> {
        let opening = Opening::start(path, asked);
        opening.wait(LONG).expect("the worker finishes")
    }

    #[test]
    fn a_file_opens_in_the_pane_of_its_kind() {
        let sheet = open(sample("sheet/tests/data/kb/fizzbuzz.fods"), None);
        assert!(matches!(sheet, Ok(Pane::Sheet(_))));
        let word = open(sample("docx/tests/data/sample.docx"), None);
        assert!(matches!(word, Ok(Pane::Text(_))));
    }

    #[test]
    fn a_file_that_does_not_open_says_why_with_its_name() {
        let why = |path, asked| open(path, asked).err().expect("it does not open");
        let missing = why(PathBuf::from("/no/such/file.fods"), None);
        assert!(missing.starts_with("/no/such/file.fods: "), "{missing}");
        let sheet = sample("sheet/tests/data/kb/fizzbuzz.fods");
        let other = why(sheet, Some(DocumentKind::Text));
        assert!(
            other.ends_with("fizzbuzz.fods is a spreadsheet, not a text document"),
            "{other}"
        );
    }

    #[test]
    fn waiting_is_said_on_the_last_row_over_whatever_is_open() {
        let opening = Opening::start(sample("sheet/tests/data/kb/fizzbuzz.fods"), None);
        let mut terminal = Terminal::new(TestBackend::new(60, 3)).unwrap();
        let behind = Paragraph::new([&*"x".repeat(60); 3].join("\n"));
        terminal
            .draw(|frame| {
                frame.render_widget(behind, frame.area());
                opening.draw(frame);
            })
            .unwrap();
        let cells = terminal.backend().buffer().content();
        let row = |at: usize| -> String {
            let cells = &cells[at * 60..(at + 1) * 60];
            cells.iter().map(ratatui::buffer::Cell::symbol).collect()
        };
        assert_eq!(row(1), "x".repeat(60), "the document stays in sight");
        assert_eq!(
            row(2).trim_end(),
            " Opening fizzbuzz.fods \u{2014} Esc stops"
        );
    }

    #[test]
    fn only_esc_and_ctrl_c_give_an_open_up() {
        let key = |code, modifiers| KeyEvent::new(code, modifiers);
        assert!(Opening::stops(&key(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(Opening::stops(&key(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL
        )));
        for code in [KeyCode::Char('c'), KeyCode::Char('q'), KeyCode::Enter] {
            assert!(!Opening::stops(&key(code, KeyModifiers::NONE)));
        }
    }
}
