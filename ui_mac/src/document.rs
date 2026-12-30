// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The document — an `NSDocument` holding an `App` (decision 5) — and the controller deciding
//! which kind a file is. AppKit's document architecture supplies Open, Open Recent, Close, the
//! window list, Revert, Duplicate, Rename, Move To and Versions through standard selectors
//! (`menu.rs`). What is this shell's:
//!
//! - **The bytes decide the kind, not the name.** `Controller` answers
//!   `typeForContentsOfURL:error:` by reading the file — `grind_core::kind`, and the workbook and
//!   CSV sniffs.
//! - **An import is untitled.** A workbook or a CSV is read to flat ODF and left with no file URL,
//!   so neither Save nor autosave has anything to write into.
//! - **Undo is the core's** (rule 2): `undo:` and `redo:` forward to `App`.
//!
//! Which form a document is saved in comes from its file name (`Form::from_path`), and the
//! setting `document-form` when it has none (`doc/flat-first.md`).

use grind_core::DocumentKind;
use grind_core::tr;

/// The document type names this shell reads and writes.
pub const SHEET: &str = "org.oasis-open.opendocument.spreadsheet";
pub const TEXT: &str = "org.oasis-open.opendocument.text";

/// The type name a document kind is known by, when this shell opens that kind.
pub fn type_name(kind: DocumentKind) -> Option<&'static str> {
    match kind {
        DocumentKind::Spreadsheet => Some(SHEET),
        DocumentKind::Text => Some(TEXT),
        DocumentKind::Presentation => None,
    }
}

/// The kind a type name is.
pub fn kind_of(type_name: &str) -> Option<DocumentKind> {
    match type_name {
        SHEET => Some(DocumentKind::Spreadsheet),
        TEXT => Some(DocumentKind::Text),
        _ => None,
    }
}

/// Recognised and refused, which is better than an empty document of some other kind.
pub fn presentation(name: &str) -> String {
    tr!(
        "{name} is a presentation, and grind opens spreadsheets and text documents",
        name = name
    )
}

/// The kind some bytes are, as the controller answers it: an ODF document's own, or the kind its
/// import makes.
pub fn sniff(name: &str, bytes: &[u8]) -> Result<DocumentKind, String> {
    match grind_open::kind(name, bytes) {
        Some(DocumentKind::Presentation) => Err(presentation(name)),
        Some(kind) => Ok(kind),
        None => Err(tr!(
            "{file}: not an ODF spreadsheet or text document",
            file = name
        )),
    }
}

#[cfg(target_os = "macos")]
pub use mac::{Controller, Document, error_of};

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;

    use grind_core::{DocumentKind, Form};
    use objc2::rc::{Allocated, Retained, Weak as ObjcWeak};
    use objc2::runtime::{AnyClass, AnyObject, Bool, MessageReceiver, Sel};
    use objc2::{
        ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    };
    use objc2_app_kit::{
        NSBackingStoreType, NSButton, NSDocument, NSDocumentChangeType, NSDocumentController,
        NSOpenPanel, NSSaveOperationType, NSSavePanel, NSSplitViewController, NSSplitViewItem,
        NSTextField, NSView, NSWindow, NSWindowController, NSWindowStyleMask,
    };
    use objc2_foundation::{
        NSArray, NSCocoaErrorDomain, NSData, NSDictionary, NSError, NSInteger,
        NSLocalizedDescriptionKey, NSPoint, NSRect, NSSize, NSString, NSURL,
    };

    use super::{SHEET, TEXT, kind_of, sniff};
    use crate::formatting::Formats;
    use crate::grid_view::{Pane, sheet_view};
    use crate::inspector::{self, Inspector};
    use crate::opening::{Content, Done, Openings};
    use crate::page_view::{self, TextPane, page_view};
    use crate::sidebar::{Places, Sidebar};
    use crate::source_pane::{self, SourcePane};
    use crate::toolbar::{self, Toolbar};
    use crate::{accessory, banner, find_bar, grid_view, sidebar};
    use grind_core::tr;

    impl Content {
        /// The document as the file at `path` asks for it: Markdown for a Markdown name, with any
        /// new picture written beside it; ODF in `form` otherwise.
        fn save(&self, form: Form, path: Option<&Path>) -> Result<Vec<u8>, String> {
            let markdown =
                path.filter(|p| grind_text::commonmark::is_markdown_name(&p.display().to_string()));
            if let (Content::Text(app), Some(path)) = (self, markdown) {
                let name = path.display().to_string();
                let pictures = grind_text::commonmark::Pictures::beside(&name);
                let exported = app.save_markdown(&pictures).map_err(|e| e.to_string())?;
                let base = path.parent().unwrap_or(Path::new(""));
                for picture in &exported.pictures {
                    let target = base.join(&picture.path);
                    if let Some(dir) = target.parent() {
                        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                    }
                    grind_core::atomic::write(&target, &picture.data).map_err(|e| e.to_string())?;
                }
                return Ok(exported.markdown.into_bytes());
            }
            match self {
                Content::Sheet(app) => {
                    app.set_anonymous(grind_core::Person::remembered().anonymous);
                    // An autosave comes when it likes, and the file gets no stale value.
                    if app.take_recalc_owed() || crate::recalculating::running() {
                        app.recalc_in_place(true, false, |_, _| ())
                            .map_err(|e| e.to_string())?;
                    }
                    app.save_bytes(form).map_err(|e| e.to_string())
                }
                Content::Text(app) => {
                    app.set_anonymous(grind_core::Person::remembered().anonymous);
                    app.save_bytes(form).map_err(|e| e.to_string())
                }
            }
        }
    }

    #[derive(Default)]
    pub struct State {
        content: RefCell<Option<Content>>,
        /// A text document's pages as they were set while it was read, until its window has them.
        pages: RefCell<Option<Box<grind_print::session::Prepared>>>,
        /// The spreadsheet's views' shared state, once its window exists.
        pane: RefCell<Option<Rc<Pane>>>,
        /// The text document's page, once its window exists.
        page: RefCell<Option<Rc<TextPane>>>,
        /// The toolbar's delegate, which the toolbar holds only weakly.
        toolbar: RefCell<Option<Retained<Toolbar>>>,
        /// The sidebar's list, which its table holds only weakly.
        sidebar: RefCell<Option<Retained<Sidebar>>>,
        /// The inspector's split item and its controller.
        inspector: RefCell<Option<(Retained<NSSplitViewItem>, Retained<Inspector>)>>,
        /// The source pane's split item and its delegate.
        source: RefCell<Option<(Retained<NSSplitViewItem>, Retained<SourcePane>)>>,
        /// For an import: the ODF name it would be saved under, and the window's subtitle — a
        /// loss, or empty for a clean import.
        imported: RefCell<Option<(String, String)>>,
        /// The full report of the import this document came from; `None` for one that was not.
        import_report: RefCell<Option<String>>,
        /// Focus mode, while it is on: what it hid, to show again.
        focused: Cell<Option<Focused>>,
    }

    /// What focus mode found: whether the sidebar, the inspector and the source pane were
    /// collapsed, and whether it was focus mode that made the window full screen.
    #[derive(Clone, Copy)]
    struct Focused {
        sidebar: bool,
        inspector: bool,
        source: bool,
        full_screen: bool,
    }

    /// Write `message` into an `NSError **` a method was handed, if it was handed one.
    fn set_error(error: *mut *mut NSError, message: &str) {
        if error.is_null() {
            return;
        }
        // SAFETY: `error` is a valid out-pointer the caller owns, and an out-parameter error is
        // returned autoreleased by convention.
        unsafe { *error = Retained::autorelease_ptr(error_of(0, message)) };
    }

    /// An error of Cocoa's domain that says `message`.
    pub fn error_of(code: NSInteger, message: &str) -> Retained<NSError> {
        let description = NSString::from_str(message);
        let value: &AnyObject = &description;
        // SAFETY: the key is a Foundation constant.
        let key: &NSString = unsafe { NSLocalizedDescriptionKey };
        let info = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[value]);
        // SAFETY: the domain is a Foundation constant, and a dictionary of strings is a valid
        // user-info dictionary.
        unsafe { NSError::errorWithDomain_code_userInfo(NSCocoaErrorDomain, code, Some(&info)) }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    // SAFETY: `NSDocument` is the real superclass and each `#[unsafe(method)]` below has the Rust
    // types of its selector's Objective-C signature.
    define_class!(
        /// One open document, in one window.
        #[unsafe(super(NSDocument))]
        #[thread_kind = MainThreadOnly]
        #[name = "GrindDocument"]
        #[ivars = State]
        pub struct Document;

        impl Document {
            #[unsafe(method_id(init))]
            fn init(this: Allocated<Self>) -> Retained<Self> {
                let this = this.set_ivars(State::default());
                // SAFETY: `init` is `NSDocument`'s designated initialiser.
                unsafe { msg_send![super(this), init] }
            }

            /// Read the file itself rather than taking its bytes, because an import needs the name
            /// the bytes came under.
            #[unsafe(method(readFromURL:ofType:error:))]
            fn read_from_url(
                &self,
                url: &NSURL,
                _type_name: &NSString,
                error: *mut *mut NSError,
            ) -> bool {
                match self.read(url) {
                    Ok(()) => true,
                    Err(message) => {
                        set_error(error, &message);
                        false
                    }
                }
            }

            #[unsafe(method_id(dataOfType:error:))]
            fn data_of_type(
                &self,
                _type_name: &NSString,
                error: *mut *mut NSError,
            ) -> Option<Retained<NSData>> {
                // The form the file name asks for, and the setting `document-form` when there
                // is none: an untitled document, or an import.
                let path = self.fileURL().and_then(|url| url.to_file_path());
                let in_doubt = grind_core::Settings::here().document_form();
                let form = path
                    .as_deref()
                    .map_or(in_doubt, |path| Form::from_path(path, in_doubt));
                let saved = match self.ivars().content.borrow().as_ref() {
                    Some(content) => content.save(form, path.as_deref()),
                    None => Err(tr!("nothing is open").to_owned()),
                };
                match saved {
                    Ok(bytes) => Some(NSData::with_bytes(&bytes)),
                    Err(message) => {
                        set_error(error, &message);
                        None
                    }
                }
            }

            /// The window shown, and then the grid or the page given the keyboard once more — by
            /// now it is certainly inside the window, which `makeWindowControllers` could not be
            /// sure of.
            #[unsafe(method(showWindows))]
            fn show_windows(&self) {
                // SAFETY: the superclass's own method, with its own signature.
                let () = unsafe { msg_send![super(self), showWindows] };
                self.recall_window();
                self.take_keyboard();
            }

            /// A cell still being typed goes into the file too.
            #[unsafe(method(saveDocument:))]
            fn save_document(&self, sender: Option<&AnyObject>) {
                if self.settled() {
                    // SAFETY: the superclass's own method, with its own signature.
                    let () = unsafe { msg_send![super(self), saveDocument: sender] };
                }
            }

            #[unsafe(method(saveDocumentAs:))]
            fn save_document_as(&self, sender: Option<&AnyObject>) {
                if self.settled() {
                    // SAFETY: the superclass's own method, with its own signature.
                    let () = unsafe { msg_send![super(self), saveDocumentAs: sender] };
                }
            }

            /// `NSDocument` asks, or saves, only when the document is marked edited, so a cell being
            /// typed is stored first. One that cannot be stored keeps the window open.
            #[unsafe(method(canCloseDocumentWithDelegate:shouldCloseSelector:contextInfo:))]
            fn can_close(&self, delegate: &AnyObject, answer: Option<Sel>, context: *mut c_void) {
                if self.settled() {
                    // SAFETY: the superclass's own method, with its own signature.
                    unsafe {
                        let () = msg_send![super(self), canCloseDocumentWithDelegate: delegate, shouldCloseSelector: answer, contextInfo: context];
                    }
                } else if let Some(answer) = answer {
                    // SAFETY: the signature AppKit documents for this selector,
                    // `document:shouldClose:contextInfo:`, and the context it came with.
                    let () = unsafe { delegate.send_message(answer, (self, Bool::NO, context)) };
                }
            }

            /// The window's size, inspector and zoom kept for this file before it goes.
            #[unsafe(method(close))]
            fn close(&self) {
                self.remember_window();
                // SAFETY: the superclass's own method, with its own signature.
                let () = unsafe { msg_send![super(self), close] };
            }

            #[unsafe(method(makeWindowControllers))]
            fn make_window_controllers(&self) {
                let mtm = self.mtm();
                let window = window(mtm);
                if let Some(screen) = window.screen() {
                    window.setFrame_display(screen.visibleFrame(), false);
                }
                match self.ivars().content.borrow().as_ref() {
                    Some(Content::Sheet(app)) => {
                        let pane = Pane::new(app.clone());
                        let size = window.frame().size;
                        let scroll = sheet_view(&pane, size, mtm);
                        let places: Rc<dyn Places> = pane.clone();
                        let (code, source) = source_pane::make(pane.clone(), mtm);
                        let formats: Rc<dyn Formats> = pane.clone();
                        let bar = toolbar::attach(&window, DocumentKind::Spreadsheet, formats, mtm);
                        let (inspector_view, inspector) =
                            inspector::make(&bar, DocumentKind::Spreadsheet, mtm);
                        let (split, list, inspecting, item) = sidebar::split(
                            places,
                            &scroll,
                            &inspector_view,
                            &code,
                            size.height,
                            mtm,
                        );
                        *self.ivars().toolbar.borrow_mut() = Some(bar);
                        *self.ivars().inspector.borrow_mut() = Some((inspecting, inspector));
                        *self.ivars().sidebar.borrow_mut() = Some(list);
                        *self.ivars().source.borrow_mut() = Some((item, source));
                        window.setContentViewController(Some(&split));
                        // A content view controller sizes the window to its view; this is the size
                        // the window was made at.
                        window.setContentSize(size);
                        window.center();
                        // The grid takes the keyboard from the start, asked twice: now, and as the
                        // window's initial responder for when it is first made key — the split
                        // view may not hold the grid yet, and a responder outside the window is
                        // refused silently.
                        let grid = scroll.documentView();
                        window.setInitialFirstResponder(grid.as_deref());
                        window.makeFirstResponder(grid.as_deref().map(|view| &**view));
                        accessory::attach(&window, &pane, mtm);
                        pane.set_banner(banner::attach(&window, &pane, mtm));
                        pane.set_find_bar(find_bar::attach(&window, &pane, mtm));
                        // Every change the core reports marks the document edited, which is what
                        // the Edited dot and the autosave timer read. An open is not a change: the
                        // observer is attached after the document was read.
                        let me = ObjcWeak::new(self);
                        pane.on_change(move |turn| {
                            if let Some(document) = me.load() {
                                document.updateChangeCount(change_type(turn));
                            }
                        });
                        grid_view::watch(&pane);
                        *self.ivars().pane.borrow_mut() = Some(pane);
                    }
                    Some(Content::Text(app)) => {
                        let pane = TextPane::new(app.clone(), self.ivars().pages.take());
                        let size = window.frame().size;
                        let scroll = page_view(&pane, size, mtm);
                        let places: Rc<dyn Places> = pane.clone();
                        let (code, source) = source_pane::make(pane.clone(), mtm);
                        let formats: Rc<dyn Formats> = pane.clone();
                        let bar = toolbar::attach(&window, DocumentKind::Text, formats, mtm);
                        let (inspector_view, inspector) =
                            inspector::make(&bar, DocumentKind::Text, mtm);
                        let (split, list, inspecting, item) = sidebar::split(
                            places,
                            &scroll,
                            &inspector_view,
                            &code,
                            size.height,
                            mtm,
                        );
                        *self.ivars().toolbar.borrow_mut() = Some(bar);
                        *self.ivars().inspector.borrow_mut() = Some((inspecting, inspector));
                        *self.ivars().sidebar.borrow_mut() = Some(list);
                        *self.ivars().source.borrow_mut() = Some((item, source));
                        window.setContentViewController(Some(&split));
                        window.setContentSize(size);
                        window.center();
                        // The page takes the keyboard from the start, caret at the top.
                        let page = scroll.documentView();
                        window.setInitialFirstResponder(page.as_deref());
                        window.makeFirstResponder(page.as_deref().map(|view| &**view));
                        let me = ObjcWeak::new(self);
                        pane.on_change(move |turn| {
                            if let Some(document) = me.load() {
                                document.updateChangeCount(change_type(turn));
                            }
                        });
                        pane.set_find_bar(find_bar::attach(&window, &pane, mtm));
                        // Which language spelling is checked in, where the grid has it.
                        accessory::attach_page(&window, &pane, mtm);
                        // The window's subtitle counts the words and the selection's, as
                        // either changes.
                        let counted = {
                            let page = Rc::downgrade(&pane);
                            let window = ObjcWeak::new(&*window);
                            move || {
                                let (Some(page), Some(window)) = (page.upgrade(), window.load())
                                else {
                                    return;
                                };
                                let selected = page.state.borrow().selection().map_or_default(
                                    |(from, to)| page.app.counts_between(from, to),
                                );
                                window.setSubtitle(&NSString::from_str(
                                    &crate::notice::counted_words(&page.app.counts(), &selected),
                                ));
                            }
                        };
                        counted();
                        pane.listen(counted);
                        page_view::watch(&pane);
                        *self.ivars().page.borrow_mut() = Some(pane);
                    }
                    None => {
                        let label = NSTextField::labelWithString(
                            &NSString::from_str(tr!("Nothing is open.")),
                            mtm,
                        );
                        window.setContentView(Some(&label));
                    }
                }
                if let Some((_, subtitle)) = self.ivars().imported.borrow().as_ref()
                    && !subtitle.is_empty()
                {
                    window.setSubtitle(&NSString::from_str(subtitle));
                }
                let cut = match self.ivars().content.borrow().as_ref() {
                    Some(Content::Sheet(app)) => app.is_cut_short(),
                    Some(Content::Text(app)) => app.is_cut_short(),
                    None => false,
                };
                if cut {
                    let name = self.displayName().to_string();
                    window.setSubtitle(&NSString::from_str(&grind_open::cut_short(&name)));
                }
                let controller =
                    NSWindowController::initWithWindow(NSWindowController::alloc(mtm), Some(&window));
                self.addWindowController(&controller);
            }

            /// An import is untitled, but not "Untitled": it goes by the ODF name it would be
            /// saved under, which is what Save offers too.
            #[unsafe(method_id(displayName))]
            fn display_name(&self) -> Retained<NSString> {
                match self.imported_name() {
                    Some(name) => NSString::from_str(&name),
                    // SAFETY: `displayName` is `NSDocument`'s own, with this signature.
                    None => unsafe { msg_send![super(self), displayName] },
                }
            }

            /// **Autosave in place** — the Mac convention since 10.7 (decision 5). Safe because an
            /// untouched document is never written (only a change the core reports marks it
            /// edited), an import is untitled so its autosave goes to `~/Library/Autosave
            /// Information`, and every save is `App::save_bytes`, so an autosave is one line of
            /// diff like any save.
            #[unsafe(method(autosavesInPlace))]
            fn autosaves_in_place() -> bool {
                true
            }

            /// Every write on the main thread, where `App` is used. `NSDocument` says NO by
            /// default; this says it on purpose, so a changed default cannot move a save off the
            /// main thread unnoticed. R6's splicing keeps a main-thread save fast.
            #[unsafe(method(canAsynchronouslyWriteToURL:ofType:forSaveOperation:))]
            fn can_asynchronously_write(
                &self,
                _url: &NSURL,
                _type_name: &NSString,
                _operation: NSSaveOperationType,
            ) -> bool {
                false
            }

            /// No `NSUndoManager`: undo is the core's (architecture rule 2), and the grid answers
            /// `undo:` and `redo:` itself.
            #[unsafe(method(hasUndoManager))]
            fn has_undo_manager(&self) -> bool {
                false
            }

            /// The extension a save gives the file: its own when it has one, and the setting
            /// `document-form`'s for an untitled document, which the declared type (a package's
            /// identifier for either kind) would otherwise overrule.
            #[unsafe(method_id(fileNameExtensionForType:saveOperation:))]
            fn file_name_extension(
                &self,
                _type_name: &NSString,
                _operation: NSSaveOperationType,
            ) -> Option<Retained<NSString>> {
                Some(NSString::from_str(&self.extension()))
            }

            /// The panel keeps the extension a person typed — `.ods`, `.fods`, `.grind` — since
            /// the form is read from the name (`Form::from_path`), not from a type pop-up.
            #[unsafe(method(prepareSavePanel:))]
            fn prepare_save_panel(&self, panel: &NSSavePanel) -> bool {
                panel.setAllowsOtherFileTypes(true);
                // A document nobody has named is offered what it calls itself.
                if self.fileURL().is_none()
                    && self.imported_name().is_none()
                    && let Some(name) = self.named_after()
                {
                    panel.setNameFieldStringValue(&NSString::from_str(&name));
                }
                true
            }

            #[unsafe(method_id(readableTypes))]
            fn readable_types() -> Retained<NSArray<NSString>> {
                NSArray::from_retained_slice(&[NSString::from_str(SHEET), NSString::from_str(TEXT)])
            }

            #[unsafe(method_id(writableTypes))]
            fn writable_types() -> Retained<NSArray<NSString>> {
                NSArray::from_retained_slice(&[NSString::from_str(SHEET), NSString::from_str(TEXT)])
            }

            #[unsafe(method(isNativeType:))]
            fn is_native_type(type_name: &NSString) -> bool {
                kind_of(&type_name.to_string()).is_some()
            }
        }
    );

    impl Document {
        fn read(&self, url: &NSURL) -> Result<(), String> {
            let path = url.to_file_path().ok_or(tr!("only a file can be opened"))?;
            let shared = NSDocumentController::sharedDocumentController(self.mtm());
            let read = (shared.downcast::<Controller>().ok())
                .and_then(|controller| controller.take_read(&path));
            let read = read.map_or_else(|| crate::opening::read(&path), Ok)?;
            let state = self.ivars();
            if let Some(imported) = &read.imported {
                *state.import_report.borrow_mut() = Some(imported.report.clone());
            }
            *state.imported.borrow_mut() = (read.imported)
                .map(|imported| (imported.name, imported.warning.unwrap_or_default()));
            *state.pages.borrow_mut() = read.pages;
            *state.content.borrow_mut() = Some(read.content);
            Ok(())
        }

        /// The file name an import goes by, which is the ODF name it would be saved under.
        fn imported_name(&self) -> Option<String> {
            let imported = self.ivars().imported.borrow();
            let (name, _) = imported.as_ref()?;
            Some(
                Path::new(name)
                    .file_name()
                    .map_or(name.clone(), |file| file.to_string_lossy().into_owned()),
            )
        }

        /// The file name a new document gets from its title or its beginning.
        fn named_after(&self) -> Option<String> {
            let name = match self.ivars().content.borrow().as_ref()? {
                Content::Sheet(app) => grind_open::named_after_sheet(app),
                Content::Text(app) => grind_open::named_after_text(app),
            }?;
            Some(format!("{name}.{}", self.extension()))
        }

        /// The spreadsheet's pane, when this document is one with a window.
        pub fn pane(&self) -> Option<Rc<Pane>> {
            self.ivars().pane.borrow().clone()
        }

        /// The extension a save gives the file (`fileNameExtensionForType:saveOperation:`).
        fn extension(&self) -> String {
            let own = self
                .fileURL()
                .and_then(|url| url.to_file_path())
                .and_then(|path| {
                    path.extension()
                        .map(|ext| ext.to_string_lossy().into_owned())
                });
            own.unwrap_or_else(|| {
                let kind = self.kind().unwrap_or(DocumentKind::Spreadsheet);
                grind_core::Settings::here()
                    .document_form()
                    .extension(kind)
                    .to_owned()
            })
        }

        /// Whether this is a Markdown document, which saves as Markdown.
        pub fn is_markdown(&self) -> bool {
            matches!(
                self.ivars().content.borrow().as_ref(),
                Some(Content::Text(app)) if app.is_markdown()
            )
        }

        /// Which kind of document this is.
        pub fn kind(&self) -> Option<DocumentKind> {
            match self.ivars().content.borrow().as_ref()? {
                Content::Sheet(_) => Some(DocumentKind::Spreadsheet),
                Content::Text(_) => Some(DocumentKind::Text),
            }
        }

        /// A Format command, on whichever pane this document has.
        pub fn format(&self, command: crate::menu::Command) {
            if let Some(pane) = self.pane() {
                pane.format(command);
            } else if let Some(page) = self.page() {
                page.format(command);
            }
        }

        /// A Format ▸ Number item's live sample, over the grid's active cell.
        pub fn number_sample(&self, command: crate::menu::Command) -> Option<String> {
            self.pane()?.number_sample(command)
        }

        /// View ▸ Cell Roles, Mark Cells with Findings and Names, on whichever pane this
        /// document has; a page has only names.
        pub fn toggle_overlay(&self, command: crate::menu::Command) {
            use crate::menu::Command;
            if let Some(pane) = self.pane() {
                pane.toggle_overlay(match command {
                    Command::CellRoles => |o| &mut o.roles,
                    Command::Findings => |o| &mut o.findings,
                    _ => |o| &mut o.names,
                });
            } else if let (Some(page), Command::Names) = (self.page(), command) {
                page.toggle_names();
            }
        }

        /// What the grid last announced, for a drive's `a11y` step.
        pub fn announced(&self) -> Option<String> {
            self.pane().map(|pane| pane.announced.borrow().clone())
        }

        /// Choose the sidebar row whose title holds `text` — a drive's `sidebar` step.
        pub fn choose_place(&self, text: &str) -> Result<(), String> {
            match self.ivars().sidebar.borrow().as_ref() {
                Some(list) => list.choose(text),
                None => Err("this window has no sidebar".into()),
            }
        }

        /// View ▸ Zoom In, Zoom Out or Actual Size, on whichever document view this window has.
        pub fn zoom(&self, step: i8) {
            let Some((view, _)) = self.click_target() else {
                return;
            };
            if let Some(scroll) = view.enclosingScrollView() {
                scroll.setMagnification(crate::zoom::stepped(scroll.magnification(), step));
                crate::zoom::announce(&scroll);
            }
        }

        /// The file this document was read from or saved to, with its window and the view that
        /// zooms.
        fn shown(&self) -> Option<(std::path::PathBuf, Retained<NSWindow>, Retained<NSView>)> {
            let path = self.fileURL()?.to_file_path()?;
            let (view, _) = self.click_target()?;
            let window = view.window()?;
            Some((path, window, view))
        }

        /// Keep this window's size, inspector and zoom for the file it shows.
        fn remember_window(&self) {
            let Some((path, window, view)) = self.shown() else {
                return;
            };
            let frame = window.frame();
            let zoom = view
                .enclosingScrollView()
                .map_or(1.0, |scroll| scroll.magnification());
            let _ = grind_core::remember_window(
                &path,
                grind_core::Remembered {
                    width: frame.size.width.round() as i32,
                    height: frame.size.height.round() as i32,
                    maximized: window.isZoomed(),
                    details: self.format_checked(crate::menu::Command::ShowInspector),
                    zoom,
                },
            );
        }

        /// Show the file as a window last showed it, if one did.
        fn recall_window(&self) {
            let Some((path, window, view)) = self.shown() else {
                return;
            };
            let Some(seen) = grind_core::recall_window(&path) else {
                return;
            };
            if seen.details != self.format_checked(crate::menu::Command::ShowInspector) {
                self.toggle_inspector();
            }
            if let Some(scroll) = view.enclosingScrollView() {
                scroll.setMagnification(seen.zoom);
                crate::zoom::announce(&scroll);
            }
            if !seen.maximized {
                let mut frame = window.frame();
                frame.size = NSSize::new(f64::from(seen.width), f64::from(seen.height));
                window.setFrame_display(frame, true);
                window.center();
            }
        }

        /// View ▸ Show Source: the source pane opened, in the inspector's place, or closed.
        pub fn toggle_source(&self) {
            if let Some((item, pane)) = self.ivars().source.borrow().as_ref() {
                let shown = item.isCollapsed();
                if shown {
                    self.close_inspector();
                }
                item.setCollapsed(!shown);
                pane.shown(shown);
            }
        }

        /// View ▸ Show Inspector: the inspector opened, in the source pane's place, or closed.
        pub fn toggle_inspector(&self) {
            let opening = self
                .ivars()
                .inspector
                .borrow()
                .as_ref()
                .is_some_and(|(item, _)| item.isCollapsed());
            if opening && self.format_checked(crate::menu::Command::ShowSource) {
                self.toggle_source();
            }
            if let Some((item, inspector)) = self.ivars().inspector.borrow().as_ref() {
                item.setCollapsed(!opening);
                if opening {
                    inspector.refresh();
                }
            }
        }

        /// Store a cell still being typed; whether none is left open.
        pub fn settled(&self) -> bool {
            let pane = self.ivars().pane.borrow().clone();
            pane.is_none_or(|pane| pane.settled())
        }

        /// Whether a cell is being typed into.
        pub fn is_editing(&self) -> bool {
            let pane = self.ivars().pane.borrow().clone();
            pane.is_some_and(|pane| pane.is_editing())
        }

        /// View ▸ Focus Mode: the toolbar and every pane go, the window fills the screen and the
        /// line being typed stays at the middle of it. Again, everything comes back as it was.
        pub fn toggle_focus(&self) {
            let Some(page) = self.page() else {
                return;
            };
            let Some(window) = self.windowForSheet() else {
                return;
            };
            let sidebar = window
                .contentViewController()
                .and_then(|controller| controller.downcast::<NSSplitViewController>().ok())
                .and_then(|split| split.splitViewItems().firstObject());
            let inspector = self
                .ivars()
                .inspector
                .borrow()
                .as_ref()
                .map(|(item, _)| item.clone());
            let source = self
                .ivars()
                .source
                .borrow()
                .as_ref()
                .map(|(item, _)| item.clone());
            let full_screen = window.styleMask().contains(NSWindowStyleMask::FullScreen);
            if let Some(was) = self.ivars().focused.take() {
                for (item, collapsed) in [
                    (&sidebar, was.sidebar),
                    (&inspector, was.inspector),
                    (&source, was.source),
                ] {
                    if let Some(item) = item {
                        item.setCollapsed(collapsed);
                    }
                }
                if let Some(toolbar) = window.toolbar() {
                    toolbar.setVisible(true);
                }
                if was.full_screen && full_screen {
                    window.toggleFullScreen(None);
                }
                page.set_centred(false);
                return;
            }
            let collapsed = |item: &Option<Retained<NSSplitViewItem>>| {
                item.as_ref().is_none_or(|item| item.isCollapsed())
            };
            self.ivars().focused.set(Some(Focused {
                sidebar: collapsed(&sidebar),
                inspector: collapsed(&inspector),
                source: collapsed(&source),
                full_screen: !full_screen,
            }));
            for item in [&sidebar, &inspector, &source].into_iter().flatten() {
                item.setCollapsed(true);
            }
            if let Some(toolbar) = window.toolbar() {
                toolbar.setVisible(false);
            }
            if !full_screen {
                window.toggleFullScreen(None);
            }
            page.set_centred(true);
        }

        fn close_inspector(&self) {
            if let Some((item, _)) = self.ivars().inspector.borrow().as_ref() {
                item.setCollapsed(true);
            }
        }

        /// What the document says about itself (`office:meta`).
        pub fn meta(&self) -> Option<grind_core::odf::Meta> {
            match self.ivars().content.borrow().as_ref()? {
                Content::Sheet(app) => Some(app.meta()),
                Content::Text(app) => Some(app.meta()),
            }
        }

        /// Set some of its properties, as one undo step.
        pub fn set_meta(&self, changes: &grind_core::odf::MetaChanges) -> Result<(), String> {
            match self.ivars().content.borrow().as_ref() {
                Some(Content::Sheet(app)) => app.set_meta(changes).map_err(|e| e.to_string()),
                Some(Content::Text(app)) => app.set_meta(changes).map_err(|e| e.to_string()),
                None => Ok(()),
            }
        }

        /// The report of the import this document came from, if it came from one.
        pub fn import_report(&self) -> Option<String> {
            self.ivars().import_report.borrow().clone()
        }

        /// Whether a Format or View command's item is ticked here.
        pub fn format_checked(&self, command: crate::menu::Command) -> bool {
            if command == crate::menu::Command::ShowSource {
                return self
                    .ivars()
                    .source
                    .borrow()
                    .as_ref()
                    .is_some_and(|(item, _)| !item.isCollapsed());
            }
            if command == crate::menu::Command::FocusMode {
                return self.ivars().focused.get().is_some();
            }
            if command == crate::menu::Command::ShowInspector {
                return self
                    .ivars()
                    .inspector
                    .borrow()
                    .as_ref()
                    .is_some_and(|(item, _)| !item.isCollapsed());
            }
            match (self.pane(), self.page()) {
                (Some(pane), _) => pane.format_checked(command),
                (_, Some(page)) => page.format_checked(command),
                _ => false,
            }
        }

        /// The text document's page, when this document is one with a window.
        pub fn page(&self) -> Option<Rc<TextPane>> {
            self.ivars().page.borrow().clone()
        }

        /// The view a drive's click lands in — the grid or the page — and how far its own
        /// origin is from the one a script counts from: a script's points are where the cells
        /// show, past the header bands and however far the grid is scrolled.
        pub fn click_target(&self) -> Option<(Retained<NSView>, (f64, f64))> {
            if let Some(grid) = self.pane().and_then(|pane| pane.grid_view()) {
                let shown = grid.visibleRect().origin;
                let origin = (
                    shown.x + crate::sheet::geom::HEADER_W,
                    shown.y + crate::sheet::geom::HEADER_H,
                );
                return Some((grid.into_super(), origin));
            }
            let page = self.page()?.view()?;
            Some((page.into_super(), (0.0, 0.0)))
        }

        /// Give the grid or the page the keyboard, when the window has neither — a sheet's
        /// cursor and a page's caret answer the keys from the moment a document opens.
        pub fn take_keyboard(&self) {
            let Some((view, _)) = self.click_target() else {
                return;
            };
            let Some(window) = view.window() else {
                return;
            };
            let holds = window
                .firstResponder()
                .is_some_and(|responder| std::ptr::eq(&raw const *responder, view.as_super()));
            if !holds {
                window.makeFirstResponder(Some(&view));
            }
        }

        /// Where the selection is, for a drive's transcript: the name box's word, and the range
        /// when there is more than one cell — or on a page, the caret's address.
        pub fn selection_text(&self) -> String {
            if let Some(page) = self.page() {
                return page.caret_text();
            }
            let Some(pane) = self.pane() else {
                return "no grid".to_owned();
            };
            let selection = pane.selection.get();
            let (start, end) = selection.rect();
            let named = grind_sheet::place::name_box(&pane.app, pane.sheet.get(), selection);
            if selection.is_single() {
                named
            } else {
                format!(
                    "{}:{} (active {named})",
                    grind_sheet::a1::format(None, start),
                    grind_sheet::a1::format(None, end)
                )
            }
        }

        /// Whether this document came from a workbook or a CSV, and so must stay untitled.
        pub fn is_import(&self) -> bool {
            self.ivars().imported.borrow().is_some()
        }

        /// An empty document of `kind`, for New — `Document::default()` for either type, which is
        /// one empty sheet or one empty paragraph.
        pub fn start(&self, kind: DocumentKind) {
            let content = if kind == DocumentKind::Text {
                let app = grind_text::App::new();
                grind_spell::ensure(&app);
                Content::Text(Arc::new(app))
            } else {
                let app = grind_sheet::App::new();
                let doc = grind_sheet::Document {
                    locale: crate::formatting::locale(),
                    ..Default::default()
                };
                // An empty document always opens.
                let _ = app.open_document(doc);
                Content::Sheet(Arc::new(app))
            };
            *self.ivars().content.borrow_mut() = Some(content);
        }
    }

    /// A document window: titled, closable, miniaturisable and resizable, and not released on
    /// close, since the window controller owns it.
    fn window(mtm: MainThreadMarker) -> Retained<NSWindow> {
        // SAFETY: a titled, buffered window is the ordinary kind.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(0.0, 0.0, 900.0, 600.0),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the window is owned by Rust and its controller, so AppKit must not also
        // release it on close — objc2's documented rule for windows created from Rust.
        unsafe { window.setReleasedWhenClosed(false) };
        window.center();
        window
    }

    // SAFETY: `NSDocumentController` is the real superclass and each `#[unsafe(method)]` below has
    // the Rust types of its selector's Objective-C signature.
    define_class!(
        /// The shared document controller — the first one made is the shared one, which is why
        /// `app.rs` makes it before anything asks for it.
        #[unsafe(super(NSDocumentController))]
        #[thread_kind = MainThreadOnly]
        #[name = "GrindDocumentController"]
        #[ivars = Openings]
        pub struct Controller;

        impl Controller {
            #[unsafe(method(documentClassForType:))]
            fn document_class_for_type(&self, _type_name: &NSString) -> &'static AnyClass {
                Document::class()
            }

            #[unsafe(method_id(documentClassNames))]
            fn document_class_names(&self) -> Retained<NSArray<NSString>> {
                NSArray::from_retained_slice(&[NSString::from_str("GrindDocument")])
            }

            #[unsafe(method_id(defaultType))]
            fn default_type(&self) -> Option<Retained<NSString>> {
                Some(NSString::from_str(SHEET))
            }

            /// The kind a file is, **read from its bytes** — never from its name.
            #[unsafe(method_id(typeForContentsOfURL:error:))]
            fn type_for_contents(
                &self,
                url: &NSURL,
                error: *mut *mut NSError,
            ) -> Option<Retained<NSString>> {
                let read = (url.to_file_path()).and_then(|path| self.kind_read(&path));
                match read.and_then(super::type_name) {
                    Some(name) => Some(NSString::from_str(name)),
                    None => type_of(url, error),
                }
            }

            /// Opened as usual, and then an import is made untitled: it has no file of its own to
            /// be saved back to.
            #[unsafe(method_id(makeDocumentWithContentsOfURL:ofType:error:))]
            fn make_document(
                &self,
                url: &NSURL,
                type_name: &NSString,
                error: *mut *mut NSError,
            ) -> Option<Retained<NSDocument>> {
                // SAFETY: the superclass's own method, with its own signature.
                let document: Option<Retained<NSDocument>> = unsafe {
                    msg_send![super(self), makeDocumentWithContentsOfURL: url, ofType: type_name, error: error]
                };
                document.map(untitled_if_imported)
            }

            /// What File ▸ Open, Open Recent and the Finder come through.
            #[unsafe(method(openDocumentWithContentsOfURL:display:completionHandler:))]
            fn open_document(&self, url: &NSURL, display: bool, done: Option<&Done>) {
                self.open_aside(url, display, done);
            }

            #[unsafe(method(giveUpOpening:))]
            fn give_up_opening(&self, sender: &NSButton) {
                self.give_up(Some(sender.tag()));
            }

            /// Every file, not only the types the system has heard of: a flat `.fods`, a
            /// projection or a CSV is declared by no framework, and the bytes decide anyway.
            #[unsafe(method(runModalOpenPanel:forTypes:))]
            fn run_modal_open_panel(
                &self,
                panel: &NSOpenPanel,
                _types: Option<&NSArray<NSString>>,
            ) -> NSInteger {
                let none: Option<&NSArray<NSString>> = None;
                // SAFETY: the superclass's own method; nil types means "any file".
                unsafe { msg_send![super(self), runModalOpenPanel: panel, forTypes: none] }
            }
        }
    );

    /// Which way a change went, as `NSDocument`'s change count is told it — an undo counts back
    /// towards the saved state rather than away from it.
    fn change_type(turn: crate::watch::Turn) -> NSDocumentChangeType {
        match turn {
            crate::watch::Turn::Done => NSDocumentChangeType::ChangeDone,
            crate::watch::Turn::Undone => NSDocumentChangeType::ChangeUndone,
            crate::watch::Turn::Redone => NSDocumentChangeType::ChangeRedone,
        }
    }

    /// The type name of the file at `url`, read from its bytes, or an error said into `error`.
    fn type_of(url: &NSURL, error: *mut *mut NSError) -> Option<Retained<NSString>> {
        let kind = url
            .to_file_path()
            .ok_or_else(|| tr!("only a file can be opened").to_owned())
            .and_then(|path| {
                let name = path.display().to_string();
                let bytes = std::fs::read(&path).map_err(|error| format!("{name}: {error}"))?;
                sniff(&name, &bytes)
            });
        match kind.map(super::type_name) {
            Ok(Some(name)) => Some(NSString::from_str(name)),
            Ok(None) => {
                set_error(error, tr!("grind does not open that kind of document"));
                None
            }
            Err(message) => {
                set_error(error, &message);
                None
            }
        }
    }

    /// `document`, with its file URL taken away when it is an import — so it is untitled, and
    /// has no file of its own to be saved back to.
    fn untitled_if_imported(document: Retained<NSDocument>) -> Retained<NSDocument> {
        if let Ok(ours) = document.clone().downcast::<Document>()
            && ours.is_import()
        {
            document.setFileURL(None);
        }
        document
    }

    impl Controller {
        /// Make the shared document controller. Called once, before anything asks for
        /// `NSDocumentController::sharedDocumentController`.
        pub fn install(mtm: MainThreadMarker) -> Retained<Controller> {
            let this = Controller::alloc(mtm).set_ivars(Openings::default());
            // SAFETY: `init` is `NSDocumentController`'s designated initialiser.
            unsafe { msg_send![super(this), init] }
        }

        /// An empty document of `kind`, shown.
        pub fn new_document(&self, kind: DocumentKind) -> Result<Retained<NSDocument>, String> {
            let type_name = super::type_name(kind).ok_or("not a kind this build makes")?;
            let document = self
                .makeUntitledDocumentOfType_error(&NSString::from_str(type_name))
                .map_err(|error| error.localizedDescription().to_string())?;
            if let Ok(ours) = document.clone().downcast::<Document>() {
                ours.start(kind);
            }
            self.addDocument(&document);
            document.makeWindowControllers();
            document.showWindows();
            Ok(document)
        }

        /// `doc` as a new spreadsheet, shown: untitled, edited, and going by `name` until it is
        /// saved, the way an import does.
        pub fn new_sheet(
            &self,
            doc: grind_sheet::Document,
            name: &str,
        ) -> Result<Retained<NSDocument>, String> {
            let type_name =
                super::type_name(DocumentKind::Spreadsheet).ok_or("not a kind this build makes")?;
            let document = self
                .makeUntitledDocumentOfType_error(&NSString::from_str(type_name))
                .map_err(|error| error.localizedDescription().to_string())?;
            let ours = document
                .clone()
                .downcast::<Document>()
                .map_err(|_| "not a grind document")?;
            let app = grind_sheet::App::new();
            app.open_document(doc).map_err(|error| error.to_string())?;
            *ours.ivars().content.borrow_mut() = Some(Content::Sheet(Arc::new(app)));
            *ours.ivars().imported.borrow_mut() = Some((
                name.to_owned(),
                tr!("From the scratch calculator").to_owned(),
            ));
            self.addDocument(&document);
            document.makeWindowControllers();
            document.showWindows();
            document.updateChangeCount(NSDocumentChangeType::ChangeDone);
            Ok(document)
        }

        /// A new document from `starter`, shown: untitled, unedited, and going by the starter's
        /// name until it is saved.
        pub fn start_from(
            &self,
            starter: &grind_open::Starter,
        ) -> Result<Retained<NSDocument>, String> {
            let bytes = starter.document(crate::formatting::locale())?;
            let type_name = super::type_name(starter.kind).ok_or("not a kind this build makes")?;
            let document = self
                .makeUntitledDocumentOfType_error(&NSString::from_str(type_name))
                .map_err(|error| error.localizedDescription().to_string())?;
            let ours = document
                .clone()
                .downcast::<Document>()
                .map_err(|_| "not a grind document")?;
            let content = if starter.kind == DocumentKind::Spreadsheet {
                let app = grind_sheet::App::new();
                app.open_bytes(starter.name, &bytes)
                    .map_err(|error| error.to_string())?;
                Content::Sheet(Arc::new(app))
            } else {
                let app = grind_text::App::new();
                app.open_bytes(starter.name, &bytes)
                    .map_err(|error| error.to_string())?;
                Content::Text(Arc::new(app))
            };
            *ours.ivars().content.borrow_mut() = Some(content);
            *ours.ivars().imported.borrow_mut() =
                Some((starter.name.to_owned(), tr!("From a starter").to_owned()));
            self.addDocument(&document);
            document.makeWindowControllers();
            document.showWindows();
            Ok(document)
        }

        /// The user guide as a new text document, shown: untitled, unedited, going by the guide's
        /// name, and read-only, so it is never autosaved.
        pub fn user_guide(&self) -> Result<Retained<NSDocument>, String> {
            let type_name =
                super::type_name(DocumentKind::Text).ok_or("not a kind this build makes")?;
            let document = self
                .makeUntitledDocumentOfType_error(&NSString::from_str(type_name))
                .map_err(|error| error.localizedDescription().to_string())?;
            let ours = document
                .clone()
                .downcast::<Document>()
                .map_err(|_| "not a grind document")?;
            let app = grind_text::App::new();
            app.open_read_only(grind_open::USER_GUIDE_NAME, grind_open::USER_GUIDE)
                .map_err(|error| error.to_string())?;
            *ours.ivars().content.borrow_mut() = Some(Content::Text(Arc::new(app)));
            *ours.ivars().imported.borrow_mut() = Some((
                grind_open::USER_GUIDE_NAME.to_owned(),
                tr!("Read-only").to_owned(),
            ));
            self.addDocument(&document);
            document.makeWindowControllers();
            document.showWindows();
            Ok(document)
        }

        /// The document at `path`, opened and shown before this returns, for whoever goes on with
        /// it. A person's open is [`Controller::open_later`].
        pub fn open_path(&self, path: &Path) -> Result<Retained<NSDocument>, String> {
            let url = NSURL::from_file_path(path).ok_or("not a file path")?;
            let type_name = self
                .typeForContentsOfURL_error(&url)
                .map_err(|error| error.localizedDescription().to_string())?;
            let document = self
                .makeDocumentWithContentsOfURL_ofType_error(&url, &type_name)
                .map_err(|error| error.localizedDescription().to_string())?;
            self.addDocument(&document);
            document.makeWindowControllers();
            document.showWindows();
            Ok(document)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_kinds_have_a_type_name_each_and_back() {
        for kind in [DocumentKind::Spreadsheet, DocumentKind::Text] {
            let name = type_name(kind).unwrap();
            assert_eq!(kind_of(name), Some(kind));
        }
        assert_eq!(type_name(DocumentKind::Presentation), None);
        assert_eq!(kind_of("public.plain-text"), None);
    }

    /// The bytes decide: a text document under a spreadsheet's name is a text document.
    #[test]
    fn the_bytes_decide_the_kind() {
        let text =
            grind_text::write_bytes(&grind_text::Document::default(), grind_core::Form::Flat)
                .unwrap();
        assert_eq!(sniff("lying.fods", &text), Ok(DocumentKind::Text));
        assert_eq!(
            sniff("prices.csv", b"item,price\n"),
            Ok(DocumentKind::Spreadsheet),
            "a CSV is a spreadsheet this shell imports"
        );
        assert!(sniff("notes.txt", b"hello").is_err());
    }
}
