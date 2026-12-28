// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A file read on a worker thread, so the window is drawn and answers Windows while a large one
//! is read. What the window showed stays until the new document is there.

use grind_core::{DocumentKind, tr};
use grind_open::{Imported, Left, Taken, Unopened};
use grind_print::session::Prepared;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

/// How long an open may take before the window says so: most files are there sooner, and would
/// only make it flicker.
pub const SOON: Duration = Duration::from_millis(400);

/// The main thread's stack, which `.cargo/config.toml` links the program with: the readers recurse
/// into nested elements, and a thread has 2 MiB unless told otherwise.
const STACK: usize = 8 << 20;

/// A file read, everything slow done.
pub struct Read {
    pub document: Document,
    pub imported: Option<Imported>,
    /// The recovery copy it was read from, which its window goes on with.
    pub recovered: Option<Taken>,
}

pub enum Document {
    /// Recalculated.
    Sheet(Box<grind_sheet::App>),
    /// With its pages set.
    Text(Box<grind_text::App>, Box<Prepared>),
}

/// Read the file at `path` as a document of `kind`. The reason it could not be is without its name.
pub fn read(path: &Path, kind: DocumentKind) -> Result<Read, String> {
    let opened = grind_open::open(path, Some(kind)).map_err(|why| match why {
        Unopened::Other(DocumentKind::Presentation) => presentation(),
        why => why.to_string(),
    })?;
    Ok(Read {
        document: ready(opened.document)?,
        imported: opened.imported,
        recovered: None,
    })
}

/// The work left behind in `left`, read like a file.
fn recover(left: &Left) -> Result<Read, String> {
    let (document, taken) = left.open().map_err(|why| why.to_string())?;
    Ok(Read {
        document: ready(document)?,
        imported: None,
        recovered: Some(taken),
    })
}

fn ready(document: grind_open::Document) -> Result<Document, String> {
    Ok(match document {
        grind_open::Document::Sheet(document) => {
            let app = grind_sheet::App::new();
            app.open_document(*document)
                .map_err(|error| error.to_string())?;
            Document::Sheet(Box::new(app))
        }
        grind_open::Document::Text(app) => {
            let pages = Prepared::new(&app, false);
            Document::Text(app, Box::new(pages))
        }
    })
}

/// Recognised and refused, which is better than an empty document of some other kind.
pub fn presentation() -> String {
    tr!("This is a presentation, and the suite has no application for one.").to_owned()
}

/// A file being read. Dropped, it is given up: the worker's answer then goes nowhere.
pub struct Opening(Receiver<Result<Read, String>>);

impl Opening {
    pub fn start(path: PathBuf, kind: DocumentKind) -> Self {
        Self::on_worker(move || read(&path, kind))
    }

    pub fn recover(left: Left) -> Self {
        Self::on_worker(move || recover(&left))
    }

    fn on_worker(work: impl FnOnce() -> Result<Read, String> + Send + 'static) -> Self {
        let (send, answer) = channel();
        let worker = std::thread::Builder::new()
            .name("opening".to_owned())
            .stack_size(STACK)
            .spawn(move || drop(send.send(work())));
        // A thread that could not start leaves no sender, which both questions below report.
        drop(worker);
        Opening(answer)
    }

    /// The document, or why there is none, if either is there within `time`.
    pub fn within(&self, time: Duration) -> Option<Result<Read, String>> {
        match self.0.recv_timeout(time) {
            Ok(answer) => Some(answer),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Err(too_much())),
        }
    }

    /// The same without waiting.
    pub fn now(&self) -> Option<Result<Read, String>> {
        match self.0.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(too_much())),
        }
    }
}

/// The worker ended without an answer.
fn too_much() -> String {
    tr!("the file was too much for the reader").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    fn example(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../examples")
            .join(name)
    }

    #[test]
    fn a_spreadsheet_and_a_text_come_from_the_worker_ready_to_show() {
        let sheet = Opening::start(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../sheet/tests/data/kb/filter.fods"),
            DocumentKind::Spreadsheet,
        );
        let read = sheet.within(LONG).expect("an answer").expect("it opens");
        assert!(matches!(read.document, Document::Sheet(_)));
        assert!(read.imported.is_none());

        let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("../doc/user-guide.fodt");
        let text = Opening::start(guide, DocumentKind::Text);
        let read = text.within(LONG).expect("an answer").expect("it opens");
        let Document::Text(app, pages) = read.document else {
            panic!("a text document")
        };
        let session = grind_print::session::Session::new(false);
        session.adopt(*pages);
        assert!(session.document(&app).pages.len() > 10);
    }

    #[test]
    fn a_file_that_is_not_there_says_why_without_its_name() {
        let path = example("no such file.fods");
        let why = Opening::start(path, DocumentKind::Spreadsheet)
            .within(LONG)
            .expect("an answer")
            .err()
            .expect("no document");
        assert!(!why.is_empty() && !why.contains("no such file"), "{why}");
    }

    #[test]
    fn a_slow_file_has_no_answer_yet_and_one_afterwards() {
        let (go, wait) = channel::<()>();
        let slow = Opening::on_worker(move || {
            let _ = wait.recv();
            Err("read".to_owned())
        });
        assert!(slow.within(Duration::from_millis(1)).is_none());
        assert!(slow.now().is_none());
        go.send(()).expect("the worker waits");
        assert_eq!(
            slow.within(LONG).and_then(Result::err).as_deref(),
            Some("read")
        );
    }

    #[test]
    fn a_reader_that_dies_is_an_answer() {
        let dead = Opening::on_worker(|| std::panic::resume_unwind(Box::new(())));
        let why = dead.within(LONG).and_then(Result::err);
        assert_eq!(why.as_deref(), Some("the file was too much for the reader"));
        assert!(dead.now().is_some_and(|answer| answer.is_err()));
    }
}
