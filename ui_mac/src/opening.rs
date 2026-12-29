// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A file read on a worker thread, so the windows answer while a large one is read
//! (`doc/macos-shell.md`, decision 5). [`read`] is everything slow and touches no window; the
//! AppKit half has the document controller wait for it before it makes the document as ever.

use std::path::Path;
use std::sync::Arc;

use grind_core::DocumentKind;
use grind_open::{Imported, Unopened};
use grind_print::session::Prepared;

/// What a document holds: one of the suite's two `App`s.
pub enum Content {
    Sheet(Arc<grind_sheet::App>),
    Text(Arc<grind_text::App>),
}

impl Content {
    pub fn kind(&self) -> DocumentKind {
        match self {
            Content::Sheet(_) => DocumentKind::Spreadsheet,
            Content::Text(_) => DocumentKind::Text,
        }
    }
}

/// A file read, everything slow done.
pub struct Read {
    pub content: Content,
    /// A text document's pages, set.
    pub pages: Option<Box<Prepared>>,
    pub imported: Option<Imported>,
}

/// Read the file at `path`, whose bytes say what it is.
pub fn read(path: &Path) -> Result<Read, String> {
    let name = path.display().to_string();
    let opened = grind_open::open(path, None).map_err(|why| match why {
        Unopened::Other(_) => crate::document::presentation(&name),
        Unopened::Failed(why) => format!("{name}: {why}"),
    })?;
    let (content, pages) = match opened.document {
        grind_open::Document::Sheet(document) => {
            let app = grind_sheet::App::new();
            app.open_document(*document)
                .map_err(|error| format!("{name}: {error}"))?;
            (Content::Sheet(Arc::new(app)), None)
        }
        grind_open::Document::Text(app) => {
            // Spelling, in the document's own language (`doc/spelling.md`).
            #[cfg(target_os = "macos")]
            grind_spell::ensure(&*app);
            let pages = Prepared::new(&app, false);
            (Content::Text(Arc::from(app)), Some(Box::new(pages)))
        }
    };
    Ok(Read {
        content,
        pages,
        imported: opened.imported,
    })
}

#[cfg(target_os = "macos")]
pub use mac::{Done, Openings};

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::{Cell, RefCell};
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;
    use std::time::Duration;

    use block2::{DynBlock, RcBlock};
    use dispatch2::{DispatchQueue, DispatchTime};
    use grind_core::tr;
    use objc2::rc::Retained;
    use objc2::runtime::Bool;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send, sel};
    use objc2_app_kit::{
        NSBackingStoreType, NSButton, NSDocument, NSDocumentController, NSProgressIndicator,
        NSTextField, NSView, NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{NSError, NSPoint, NSRect, NSSize, NSString, NSURL};

    use super::{Read, read};
    use crate::document::{Controller, error_of};
    use crate::prompt;

    /// How long an open may take before a window says so: most files are there sooner, and would
    /// only make it flicker.
    const SOON: Duration = Duration::from_millis(400);

    /// The main thread's stack: the readers recurse into nested elements, and a thread has 2 MiB
    /// unless told otherwise.
    const STACK: usize = 8 << 20;

    /// `NSUserCancelledError`, which AppKit shows nobody.
    const CANCELLED: isize = 3072;

    /// What AppKit wants told when a file is open: the document, whether it was open before, and
    /// why there is none.
    pub type Done = DynBlock<Told>;
    type Told = dyn Fn(*mut NSDocument, Bool, *mut NSError);

    /// The files being opened.
    #[derive(Default)]
    pub struct Openings {
        count: Cell<isize>,
        under_way: RefCell<Vec<UnderWay>>,
        /// What a worker read, until the document is made of it.
        read: RefCell<Vec<(PathBuf, Read)>>,
    }

    struct UnderWay {
        id: isize,
        path: PathBuf,
        url: Retained<NSURL>,
        display: bool,
        done: Option<RcBlock<Told>>,
        /// The window saying so, once it takes long.
        window: Option<Retained<NSWindow>>,
    }

    impl UnderWay {
        fn finish(&self, code: isize, why: &str) {
            if let Some(window) = &self.window {
                window.close();
            }
            tell(self.done.as_deref(), code, why);
        }
    }

    fn tell(done: Option<&Done>, code: isize, why: &str) {
        if let Some(done) = done {
            let error = error_of(code, why);
            done.call((null_mut(), Bool::NO, Retained::as_ptr(&error).cast_mut()));
        }
    }

    /// Run `then` on the main thread, with the document controller.
    fn on_main(then: impl FnOnce(&Controller)) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let shared = NSDocumentController::sharedDocumentController(mtm);
        if let Ok(controller) = shared.downcast::<Controller>() {
            then(&controller);
        }
    }

    impl Controller {
        /// Open the file at `path` and show it, or say why not, without waiting for either.
        pub fn open_later(&self, path: &Path) {
            let mtm = self.mtm();
            let Some(url) = NSURL::from_file_path(path) else {
                return;
            };
            let done = RcBlock::new(move |_: *mut NSDocument, _: Bool, error: *mut NSError| {
                // SAFETY: AppKit's error or ours, alive for the call, or null.
                let Some(error) = (unsafe { error.as_ref() }) else {
                    return;
                };
                if error.code() != CANCELLED {
                    let why = error.localizedDescription().to_string();
                    prompt::tell(mtm, tr!("The document could not be opened."), &why);
                }
            });
            self.openDocumentWithContentsOfURL_display_completionHandler(&url, true, &done);
        }

        /// `openDocumentWithContentsOfURL:display:completionHandler:`: the file read on a worker,
        /// and then AppKit's own, which finds it read ([`Controller::take_read`]).
        pub fn open_aside(&self, url: &NSURL, display: bool, done: Option<&Done>) {
            let openings = self.ivars();
            let unopened = |_: &PathBuf| self.documentForURL(url).is_none();
            let Some(path) = url.to_file_path().filter(unopened) else {
                self.open_now(url, display, done);
                return;
            };
            if (openings.under_way.borrow().iter()).any(|other| other.path == path) {
                tell(done, CANCELLED, "");
                return;
            }
            let id = openings.count.get() + 1;
            openings.count.set(id);
            openings.under_way.borrow_mut().push(UnderWay {
                id,
                path: path.clone(),
                url: url.retain(),
                display,
                done: done.map(DynBlock::copy),
                window: None,
            });
            let too_much = || tr!("the file was too much for the reader").to_owned();
            let worker = std::thread::Builder::new()
                .name("opening".to_owned())
                .stack_size(STACK)
                .spawn(move || {
                    let answer = std::panic::catch_unwind(|| read(&path))
                        .unwrap_or_else(|_| Err(too_much()));
                    DispatchQueue::main().exec_async(move || {
                        on_main(|controller| controller.arrived(id, answer));
                    });
                });
            if worker.is_err() {
                self.arrived(id, Err(too_much()));
                return;
            }
            if let Ok(soon) = DispatchTime::try_from(SOON) {
                let say = move || on_main(|controller| controller.say_opening(id));
                let _ = DispatchQueue::main().after(soon, say);
            }
        }

        /// AppKit's own way of opening a file, on this thread.
        fn open_now(&self, url: &NSURL, display: bool, done: Option<&Done>) {
            // SAFETY: the superclass's own method, with its own signature.
            unsafe {
                let () = msg_send![super(self), openDocumentWithContentsOfURL: url, display: display, completionHandler: done];
            }
        }

        fn arrived(&self, id: isize, answer: Result<Read, String>) {
            let Some(opening) = self.take_opening(id) else {
                // Given up, and a large document takes a while to let go of as well.
                std::thread::spawn(move || drop(answer));
                return;
            };
            match answer {
                Ok(read) => {
                    self.ivars()
                        .read
                        .borrow_mut()
                        .push((opening.path.clone(), read));
                    let (path, done) = (opening.path, opening.done);
                    let done = RcBlock::new(
                        move |document: *mut NSDocument, already: Bool, error: *mut NSError| {
                            on_main(|controller| drop(controller.take_read(&path)));
                            if let Some(done) = &done {
                                done.call((document, already, error));
                            }
                        },
                    );
                    self.open_now(&opening.url, opening.display, Some(&done));
                    if let Some(window) = opening.window {
                        window.close();
                    }
                }
                Err(why) => opening.finish(0, &why),
            }
        }

        fn take_opening(&self, id: isize) -> Option<UnderWay> {
            let mut under_way = self.ivars().under_way.borrow_mut();
            let at = under_way.iter().position(|opening| opening.id == id)?;
            Some(under_way.remove(at))
        }

        /// What a worker read of the file at `path`, once.
        pub fn take_read(&self, path: &Path) -> Option<Read> {
            let mut read = self.ivars().read.borrow_mut();
            let at = read.iter().position(|(other, _)| other == path)?;
            Some(read.remove(at).1)
        }

        /// The kind of what a worker read of the file at `path`.
        pub fn kind_read(&self, path: &Path) -> Option<grind_core::DocumentKind> {
            let read = self.ivars().read.borrow();
            let (_, read) = read.iter().find(|(other, _)| other == path)?;
            Some(read.content.kind())
        }

        /// Whether a file is being opened, and whether a window says so.
        pub fn is_opening(&self) -> Option<bool> {
            let under_way = self.ivars().under_way.borrow();
            under_way.last().map(|opening| opening.window.is_some())
        }

        /// Give up the opening whose window's Cancel was pressed, or the last one.
        pub fn give_up(&self, id: Option<isize>) {
            let last = || self.ivars().under_way.borrow().last().map(|last| last.id);
            if let Some(opening) = id.or_else(last).and_then(|id| self.take_opening(id)) {
                opening.finish(CANCELLED, "");
            }
        }

        fn say_opening(&self, id: isize) {
            let name = {
                let under_way = self.ivars().under_way.borrow();
                let Some(opening) = under_way.iter().find(|opening| opening.id == id) else {
                    return;
                };
                let name = opening.path.file_name().unwrap_or_default();
                name.to_string_lossy().into_owned()
            };
            let window = self.opening_window(id, &name);
            window.makeKeyAndOrderFront(None);
            let mut under_way = self.ivars().under_way.borrow_mut();
            if let Some(opening) = under_way.iter_mut().find(|opening| opening.id == id) {
                opening.window = Some(window);
            }
        }

        /// A small window with the file's name, a bar that moves and Cancel. It holds up no other
        /// window.
        fn opening_window(&self, id: isize, name: &str) -> Retained<NSWindow> {
            const WIDTH: f64 = 380.0;
            const PAD: f64 = 20.0;
            let mtm = self.mtm();
            let rect = |x, y, w, h| NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
            // SAFETY: a titled, buffered window is the ordinary kind.
            let window = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    rect(0.0, 0.0, WIDTH, 118.0),
                    NSWindowStyleMask::Titled,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            // SAFETY: the window is owned here, so AppKit must not also release it on close.
            unsafe { window.setReleasedWhenClosed(false) };
            let said = NSString::from_str(&tr!("Opening {name}…", name = name));
            window.setTitle(&said);
            let label = NSTextField::labelWithString(&said, mtm);
            label.setFrame(rect(PAD, 82.0, WIDTH - 2.0 * PAD, 18.0));
            label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingMiddle);
            let bar = NSProgressIndicator::initWithFrame(
                NSProgressIndicator::alloc(mtm),
                rect(PAD, 56.0, WIDTH - 2.0 * PAD, 20.0),
            );
            bar.setIndeterminate(true);
            // SAFETY: an action, and a nil sender is allowed.
            unsafe { bar.startAnimation(None) };
            // SAFETY: the controller answers the selector and outlives every window.
            let cancel = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(tr!("Cancel")),
                    Some(self),
                    Some(sel!(giveUpOpening:)),
                    mtm,
                )
            };
            cancel.setTag(id);
            cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
            cancel.setFrame(rect(WIDTH - PAD - 100.0, 14.0, 100.0, 30.0));
            if let Some(content) = window.contentView() {
                let views: [&NSView; 3] = [&label, &bar, &cancel];
                for view in views {
                    content.addSubview(view);
                }
            }
            window.center();
            window
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name)
    }

    #[test]
    fn a_spreadsheet_and_a_text_are_read_on_another_thread() {
        let read = |name| std::thread::spawn(move || read(&at(name))).join().unwrap();
        let sheet = read("sheet/tests/data/kb/filter.fods").unwrap();
        assert_eq!(sheet.content.kind(), DocumentKind::Spreadsheet);
        assert!(sheet.pages.is_none() && sheet.imported.is_none());

        let text = read("doc/user-guide.fodt").unwrap();
        let Content::Text(app) = text.content else {
            panic!("a text document")
        };
        let session = grind_print::session::Session::new(false);
        session.adopt(*text.pages.unwrap());
        assert!(session.document(&app).pages.len() > 10);
    }

    #[test]
    fn what_cannot_be_read_says_which_file_and_why() {
        for name in ["no such file.fods", "Cargo.toml"] {
            let why = read(&at(name)).err().unwrap();
            let file = at(name).display().to_string();
            assert!(
                why.strip_prefix(&file).is_some_and(|why| why.len() > 4),
                "{why}"
            );
        }
    }
}
