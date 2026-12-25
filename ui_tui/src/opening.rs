// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A file opened on a worker thread, so the terminal is drawn and answers while a large one is
//! read. The document already open stays until the new one is there, and is what an open that
//! fails or is given up goes back to.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use grind_core::DocumentKind;
use grind_open::{Document, Imported, Opened, Unopened};
use grind_print::session::Prepared;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::widgets::{Clear, Paragraph};

use crate::app::RedrawFlag;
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
    answer: Receiver<Result<Ready, Unopened>>,
}

/// What the worker hands over: everything slow is done.
enum Ready {
    Sheet(Box<sheet::app::App>),
    /// The pages belong to the thread that draws them, so the pane is made there.
    Text {
        app: Box<grind_text::App>,
        pages: Box<Prepared>,
        imported: Option<Imported>,
    },
}

impl Opening {
    /// Start opening `path`, as a document of the kind `asked` for if one was.
    pub fn start(path: PathBuf, asked: Option<DocumentKind>) -> Self {
        let (send, answer) = channel();
        let given = path.clone();
        let worker = std::thread::Builder::new()
            .name(WORKER.to_owned())
            .stack_size(STACK)
            // Nobody listens once the open was given up; what it read is then dropped here.
            .spawn(move || drop(send.send(ready(&given, asked))));
        // A thread that could not start leaves no sender, which `wait` reports.
        drop(worker);
        Opening {
            path,
            asked,
            answer,
        }
    }

    /// The pane, or why there is none, if either is there within `time`.
    pub fn wait(&self, time: Duration) -> Option<Result<Pane, String>> {
        let answer = match self.answer.recv_timeout(time) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => Err(Unopened::Failed(
                "the file was too much for the reader".to_owned(),
            )),
        };
        Some(match answer {
            Ok(ready) => {
                crate::recent::note(&self.path);
                Ok(ready.pane(&self.path))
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
        format!("stopped opening {}", self.name())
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
        let said = format!(" Opening {} \u{2014} Esc stops", self.name());
        frame.render_widget(Clear, row);
        frame.render_widget(Paragraph::new(said).style(chrome::status_style()), row);
    }
}

fn ready(path: &Path, asked: Option<DocumentKind>) -> Result<Ready, Unopened> {
    let Opened { document, imported } = grind_open::open(path, asked)?;
    Ok(match document {
        Document::Sheet(document) => {
            let core = grind_sheet::App::new();
            core.open_document(*document)
                .map_err(|error| Unopened::Failed(error.to_string()))?;
            let path = saves_to(path, imported.as_ref());
            Ready::Sheet(Box::new(crate::sheet_pane(core, path, imported)))
        }
        Document::Text(app) => {
            let pages = Box::new(Prepared::new(&app, false));
            Ready::Text {
                app,
                pages,
                imported,
            }
        }
    })
}

/// The path `:w` writes to: none for an import, which must be told where the ODF document goes
/// and cannot write over the file it came from.
fn saves_to(path: &Path, imported: Option<&Imported>) -> Option<PathBuf> {
    imported.is_none().then(|| path.to_owned())
}

impl Ready {
    fn pane(self, path: &Path) -> Pane {
        match self {
            Ready::Sheet(pane) => Pane::Sheet(pane),
            Ready::Text {
                app,
                pages,
                imported,
            } => {
                let redraw = Arc::new(RedrawFlag::default());
                redraw.raise();
                let path = saves_to(path, imported.as_ref());
                let pane = text::app::App::new(Arc::new(*app), redraw, path)
                    .spelling()
                    .grammar()
                    .recalling()
                    .noticed(imported)
                    .paged_with(*pages)
                    .warned();
                Pane::Text(Box::new(pane))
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
