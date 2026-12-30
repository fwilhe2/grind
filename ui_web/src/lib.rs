// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind-web` — the browser shell, over **both** document types: Rust compiled to
//! `wasm32-unknown-unknown`, talking to the page through `wasm-bindgen`, with the cores as
//! ordinary dependencies.
//!
//! **The honest test of rule 5** (no filesystem): a document arrives from the File API as bytes
//! and leaves as a download, through `App::open_bytes` and `App::save_bytes`; the shell never
//! learns a path. Neither core needed a change to run here.
//!
//! **One bundle, two document types**: a document from a file picker has no path and no mime
//! association, so there is nothing for a second bundle to be associated with. `grind_core::kind`
//! reads the bytes and the shell shows that pane.
//!
//! This file is the chrome both panes share (open, save, undo, redo, the palette, the colour grid,
//! the clipboard, the document's name), the dispatch and the frame scheduling; a grid is
//! [`sheet`], a document [`text`]. **A web page, not a window** (`doc/web-shell.md`): one bar of
//! verbs, one tool row, and [`command`]'s palette for the rest, going somewhere included. A
//! dropped file opens; the clipboard is the browser's own.

pub mod about;
pub mod code;
pub mod command;
mod disk;
mod draft;
pub mod grammar;
pub mod ink;
mod keys;
mod menu;
mod merge;
mod opening;
mod page;
pub mod palette;
pub mod problems;
mod recent;
mod save;
mod server;
mod settings;
pub mod sheet;
pub mod spelling;
pub mod swatch;
mod tape;
pub mod text;

use grind_core::{tr, tr_n};
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use grind_core::{DocumentKind, Form, Observer};
use grind_sheet::clip::Operation;
use grind_sheet::csv;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    ClipboardEvent, Document, DragEvent, Element, Event, File, HtmlAnchorElement,
    HtmlButtonElement, HtmlElement, HtmlInputElement, KeyboardEvent, MouseEvent,
};

use command::Entry;

/// What a document nobody has named downloads as: `untitled`, with the extension of the form the
/// setting `document-form` chooses, flat unless someone chose the package (`doc/flat-first.md`).
/// Nothing for the welcome pane.
fn untitled(mode: Mode) -> String {
    mode.kind().map_or_else(String::new, |kind| {
        grind_open::save_name("untitled", kind, settings::load().document_form())
    })
}

/// What the file picker offers, per [`Pick`], set on the input each time it is raised. Both
/// document types and all three forms in one list, since the kind is read from the bytes; a CSV or
/// TSV too, opened as a new spreadsheet (the sheet pane's *Import CSV* puts fields into the open
/// one); and an Excel workbook or Word document, imported on arrival.
const DOCUMENT_TYPES: &str =
    ".fods,.ods,.fodt,.odt,.xml,.grind,.csv,.tsv,.tab,.md,.markdown,.xlsx,.xlsm,.docx,.docm,.dotx";
/// Delimited text, including `.txt`, which is what a great many exports are called — the
/// delimiter is sniffed from the content, so the name never has to carry it.
const IMAGE_TYPES: &str = "image/*";
const MARKDOWN_TYPES: &str = ".md,.markdown,.mdown,.txt,text/markdown";
const CSV_TYPES: &str = ".csv,.tsv,.tab,.txt,text/csv";

/// What a tape is saved as: a spreadsheet, in any of the three forms.
const TAPE_TYPES: &str = ".fods,.ods,.grind";

thread_local! {
    /// The live shell, so an animation-frame callback can find its way back. The page owns
    /// it until the tab closes; nothing ever takes it out again.
    static SHELL: RefCell<Option<Rc<Shell>>> = const { RefCell::new(None) };
}

/// Which document type is open, or **neither** — a page nobody has handed a document shows
/// [`Mode::Welcome`], where the choice is made, rather than a bundle of two applications picking
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// No document: the welcome pane, offering a new spreadsheet, a new text document, or one
    /// that already exists. The only mode with no `Ui` behind it — there is nothing to draw from
    /// a core, so the pane is the markup in `index.html` and nothing else.
    Welcome,
    Sheet,
    Text,
}

impl Mode {
    /// The document type this mode edits, or `None` on the welcome pane. Every "which app is
    /// this" question goes through here rather than matching on the mode a second time.
    fn kind(self) -> Option<DocumentKind> {
        match self {
            Mode::Welcome => None,
            Mode::Sheet => Some(DocumentKind::Spreadsheet),
            Mode::Text => Some(DocumentKind::Text),
        }
    }

    /// The word an embedding page is told the document is: `sheet` or `text`.
    fn kind_name(self) -> &'static str {
        match self {
            Mode::Welcome => "",
            Mode::Sheet => "sheet",
            Mode::Text => "text",
        }
    }
}

/// Called by the generated glue as soon as the module is instantiated, in `worker.js` too, which
/// has no page.
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    let Some(window) = web_sys::window() else {
        return Ok(());
    };
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("no document"))?;

    page::speak(&document)?;

    // One flag for both panes: it says "a repaint is owed", and which pane owes it is
    // whichever one is showing.
    let pending = Arc::new(AtomicBool::new(false));
    // How many times either document has changed — what a cache of something read from one is
    // keyed on.
    let changes = Arc::new(AtomicU64::new(0));
    let sheet_app = Arc::new(grind_sheet::App::new());
    sheet_app.defer_recalc(true);
    let text_app = Arc::new(grind_text::App::new());

    // The core pushes, the shell never polls (doc/plan.md rule 3) — the same contract
    // `grind-tui` implements with a flag and the GTK shells with a channel.
    sheet_app.set_observer(Arc::new(Notifier(pending.clone(), changes.clone())));
    text_app.set_observer(Arc::new(Notifier(pending.clone(), changes.clone())));

    let shell = Rc::new(Shell {
        sheet: sheet::Ui::new(&document, sheet_app, pending.clone(), changes.clone())?,
        text: text::Ui::new(&document, text_app, pending.clone(), changes)?,
        dom: Chrome::find(&document)?,
        saving: save::Saving::find(&document)?,
        meeting: merge::Meeting::find(&document)?,
        opening: opening::Opening::find(&document)?,
        drafts: draft::Drafts::new(),
        palette: palette::Palette::find(&document)?,
        menu: menu::ContextMenu::find(&document)?,
        lately: RefCell::new(grind_core::search::Lately::read(
            &local(LATELY).unwrap_or_default(),
        )),
        swatches: Rc::new(swatch::Swatches::find(&document)?),
        tape: tape::TapeDialog::find(&document)?,
        pending,
        mode: Cell::new(Mode::Welcome),
        dirty_told: Cell::new(false),
        saved: Cell::new(None),
        name: RefCell::new(String::new()),
        source: RefCell::new(None),
        problems: RefCell::new(None),
        import_report: RefCell::new(None),
        previewing: Cell::new(false),
        focused: Cell::new(false),
        pages_asked: Cell::new(false),
        fonts: RefCell::new(None),
        pick: Cell::new(Pick::Document),
        csv_words: RefCell::new(String::new()),
        sheet_speller: RefCell::new(None),
        text_speller: RefCell::new(None),
        offers: RefCell::new(None),
        backend: RefCell::new(save::Backend::Local),
        library: RefCell::new(Vec::new()),
        found: RefCell::new(None),
        versions: RefCell::new(Vec::new()),
    });

    // The page's own two "declared in Rust, used in CSS" numbers — see each function.

    wire_toolbar(&shell)?;
    save::wire(&shell)?;
    merge::wire(&shell)?;
    menu::wire(&shell)?;
    draft::wire(&shell)?;
    wire_file_input(&shell)?;
    wire_palette(&shell)?;
    wire_code(&shell)?;
    wire_problems(&shell)?;
    wire_swatches(&shell)?;
    wire_clipboard(&shell, &document)?;
    wire_dropping(&shell, &document)?;
    wire_window(&shell, &window)?;

    SHELL.with(|slot| *slot.borrow_mut() = Some(shell.clone()));

    // The welcome pane, which is what a page with no document shows. With `?doc=` it stays
    // hidden while the document loads (`index.html`'s `data-opening`), and shows only when that
    // fails.
    shell.show(Mode::Welcome)?;

    let search = window.location().search().unwrap_or_default();
    // A server is asked for, never assumed: with none this is the static page it always was.
    // `?open=<id>`, a server's link to one of its documents, waits for its answer.
    let linked = query_param(&search, "open").map(str::to_owned);
    let named = doc_param(&search);
    let coming = linked.is_some() || named.is_some();
    spawn_local(shell.clone().probe(linked));

    // `?doc=<url>` opens that document at startup — the page's own address is the only way
    // to point this shell at a file without a picker.
    if let Some(url) = named {
        spawn_local(shell.clone().fetch(url));
    }
    // `index.html` hid the welcome pane for any `doc` in the URL; one this will not fetch shows
    // it after all.
    if !coming {
        opening_over();
    }

    shell.refresh();
    Ok(())
}

/// Take off the mark `index.html` puts on a page whose URL names a document, which hides the
/// welcome pane while that document loads.
fn opening_over() {
    if let Some(root) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
    {
        let _ = root.remove_attribute("data-opening");
    }
}

/// The document a `?doc=` URL names: its last path segment, percent-decoded for the header, the
/// tab and a download — `My%20budget.ods` is *My budget.ods* — or as it is when it does not
/// decode. The URL itself is fetched as it is.
fn document_name(url: &str) -> String {
    let segment = url.rsplit('/').next().unwrap_or(url);
    js_sys::decode_uri_component(segment)
        .ok()
        .and_then(|name| name.as_string())
        .unwrap_or_else(|| segment.to_owned())
}

/// Tell the page this one is embedded in what happened (`doc/web-shell.md`, "Embedded"): a
/// `postMessage` to the parent, at this page's own origin so nothing reaches another site, and
/// nothing at all when the page is not embedded.
fn tell_parent(fields: &[(&str, JsValue)]) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(Some(parent)) = window.parent() else {
        return;
    };
    if !embedded() {
        return;
    }
    let Ok(origin) = window.location().origin() else {
        return;
    };
    let message = js_sys::Object::new();
    for (key, value) in fields {
        let _ = js_sys::Reflect::set(&message, &JsValue::from_str(key), value);
    }
    let _ = parent.post_message(&message, &origin);
}

/// Whether this page is a frame of another.
fn embedded() -> bool {
    web_sys::window().is_some_and(|window| {
        window
            .parent()
            .is_ok_and(|parent| parent.is_some_and(|parent| !js_sys::Object::is(&parent, &window)))
    })
}

/// What a query string says for `name`, as it is written there. Nothing for an empty one.
fn query_param<'a>(search: &'a str, name: &str) -> Option<&'a str> {
    search
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
        .filter(|value| !value.is_empty())
}

/// The address of the server's document `id`, seen from the page at `page`.
fn link_to(page: &str, id: &str) -> String {
    let address = page.split(['?', '#']).next().unwrap_or(page);
    let directory = address.rsplit_once('/').map_or(address, |(dir, _)| dir);
    format!("{directory}/d/{id}")
}

/// The `doc` parameter of a query string, still percent-encoded — which is the form `fetch`
/// wants, so nothing here decodes it. Only a path beside the page: never another host
/// (`doc/local-only.md`).
fn doc_param(search: &str) -> Option<String> {
    query_param(search, "doc")
        .filter(|url| !url.contains(':') && !url.starts_with(['/', '\\']))
        .map(str::to_owned)
}

/// The chrome above the panes: the same buttons whichever document is open.
struct Chrome {
    document: Document,
    sheet_pane: HtmlElement,
    text_pane: HtmlElement,
    formula_bar: HtmlElement,
    /// The bar the two tool rows live in, hidden whole when neither applies — an empty bar is
    /// still a band of chrome, and the welcome pane is the one surface with no tools at all.
    tools: HtmlElement,
    /// The two tool rows — one per document type, and only one of them ever on screen.
    sheet_tools: HtmlElement,
    text_tools: HtmlElement,
    /// The sheet tabs and their `+`. A document has no sheets, so both go with the grid.
    tabs: HtmlElement,
    sheet_add: HtmlButtonElement,
    /// The status bar's number spelling — `1.234,5 · de-DE` — on a spreadsheet only.
    numbers: HtmlButtonElement,
    /// Beside it, the spelling language as a flag (`spelling::chip`), for either document.
    pub(crate) spelling_picker: HtmlButtonElement,
    name: HtmlButtonElement,
    save: HtmlButtonElement,
    close: HtmlButtonElement,
    /// The separator between the file verbs and the history ones, which goes with them.
    verb_rule: HtmlElement,
    undo: HtmlButtonElement,
    redo: HtmlButtonElement,
    recalc: HtmlButtonElement,
    tape: HtmlButtonElement,
    palette_open: HtmlButtonElement,
    file_input: HtmlInputElement,
    /// The code view — a third pane, shown instead of whichever of the two is open
    /// (`doc/dsl.md` §6).
    code_pane: HtmlElement,
    /// The problems pane — a fourth, and the same rule.
    problems_pane: HtmlElement,
    /// The print preview — a sixth, and the same rule again.
    preview_pane: HtmlElement,
    preview_title: HtmlElement,
    preview_pages: HtmlElement,
    /// The welcome pane — a fifth, and the one shown when there is **no** document: three
    /// choices, and the page's whole content until one of them is made.
    welcome_pane: HtmlElement,
    /// The welcome pane's recent documents (`recent`), and the list they are drawn into.
    welcome_recent: HtmlElement,
    welcome_recent_list: HtmlElement,
    /// The server's library, when `grind serve` answered (`server.rs`), and the line under the
    /// cards, which says where documents go.
    welcome_server: HtmlElement,
    welcome_server_list: HtmlElement,
    welcome_server_who: HtmlElement,
    /// What was found in the library, in words, and the way back to all of it.
    welcome_server_found: HtmlElement,
    welcome_server_back: HtmlElement,
    welcome_server_search: HtmlInputElement,
    /// Open…'s dialog when there is a server (`Shell::ask_where_from`), its name field and list.
    open_from: web_sys::HtmlDialogElement,
    open_from_filter: web_sys::HtmlInputElement,
    open_from_list: HtmlElement,
    welcome_hint: HtmlElement,
    /// The status bar's own line. Written straight to only on the welcome pane, which has no
    /// `Ui` to hold a message and repaint it; both document panes write theirs in their render.
    message: HtmlElement,
    /// The selection's arithmetic, which is the grid's alone and empty on the other panes.
    summary: HtmlElement,
    /// The overlay shown while a file is being dragged across the page.
    drop: HtmlElement,
}

impl Chrome {
    fn find(document: &Document) -> Result<Self, JsValue> {
        Ok(Chrome {
            document: document.clone(),
            sheet_pane: element(document, "surface")?,
            text_pane: element(document, "page")?,
            code_pane: element(document, "code")?,
            problems_pane: element(document, "problems")?,
            welcome_pane: element(document, "welcome")?,
            welcome_recent: element(document, "welcome-recent")?,
            welcome_recent_list: element(document, "welcome-recent-list")?,
            welcome_server: element(document, "welcome-server")?,
            welcome_server_list: element(document, "welcome-server-list")?,
            welcome_server_who: element(document, "welcome-server-who")?,
            welcome_server_found: element(document, "welcome-server-found")?,
            welcome_server_back: element(document, "welcome-server-back")?,
            welcome_server_search: element(document, "welcome-server-search")?,
            open_from: element(document, "open-from")?,
            open_from_filter: element(document, "open-from-filter")?,
            open_from_list: element(document, "open-from-list")?,
            welcome_hint: element(document, "welcome-hint")?,
            preview_pane: element(document, "preview")?,
            preview_title: element(document, "preview-title")?,
            preview_pages: element(document, "preview-pages")?,
            message: element(document, "message")?,
            summary: element(document, "summary")?,
            formula_bar: element(document, "formula-bar")?,
            tools: element(document, "tools")?,
            sheet_tools: element(document, "sheet-tools")?,
            text_tools: element(document, "text-tools")?,
            tabs: element(document, "tabs")?,
            sheet_add: element(document, "sheet-add")?,
            numbers: element(document, "numbers")?,
            spelling_picker: element(document, "spelling-picker")?,
            name: element(document, "name")?,
            save: element(document, "save")?,
            close: element(document, "close")?,
            verb_rule: element(document, "verb-rule")?,
            undo: element(document, "undo")?,
            redo: element(document, "redo")?,
            recalc: element(document, "recalc")?,
            tape: element(document, "tape-button")?,
            palette_open: element(document, "palette-open")?,
            file_input: element(document, "file-input")?,
            drop: element(document, "drop")?,
        })
    }
}

/// The whole shell: two panes, one chrome, one document open at a time.
struct Shell {
    sheet: Rc<sheet::Ui>,
    text: Rc<text::Ui>,
    dom: Chrome,
    saving: save::Saving,
    meeting: merge::Meeting,
    opening: opening::Opening,
    drafts: draft::Drafts,
    palette: palette::Palette,
    menu: menu::ContextMenu,
    /// What the palette ran lately, kept in `localStorage` ([`LATELY`]).
    lately: RefCell<grind_core::search::Lately>,
    swatches: Rc<swatch::Swatches>,
    /// The scratch calculator (`doc/calc.md`), one for the visit.
    tape: Rc<tape::TapeDialog>,
    /// Set by either observer, cleared by the repaint it asked for.
    pending: Arc<AtomicBool>,
    mode: Cell<Mode>,
    /// Whether there was something to undo when an embedding page was last told
    /// (`grind:dirty`, [`tell_parent`]).
    dirty_told: Cell<bool>,
    /// The pane last saved from, and its count of edits then ([`Shell::unsaved`]).
    saved: Cell<Option<(Mode, u64)>>,
    /// The name the document arrived under, so a download has something to be called. Not a
    /// path — there are none here.
    name: RefCell<String>,
    /// The projection the code view shows, while it is open — projected on opening, dropped on
    /// closing. `Some` *is* "the pane is open": one fact rather than two.
    source: RefCell<Option<grind_core::projection::Projection>>,
    /// The findings the problems pane shows, while it is open — a snapshot, since linting costs a
    /// recalculation. `Some` *is* "the pane is open".
    problems: RefCell<Option<problems::Listing>>,
    /// The full report of the import the open document came from; `None` for one that was not.
    import_report: RefCell<Option<String>>,
    /// Whether the print preview is the surface on screen (`doc/pdf-export.md` §4).
    previewing: Cell<bool>,
    /// Focus mode: the bars hidden, the page full screen, the line being typed at its middle.
    focused: Cell<bool>,
    /// Whether the page view has been asked for — once a visit.
    pages_asked: Cell<bool>,
    /// The bundled faces as `Uint8Array`s, fetched from `fonts/` the first time anything is put
    /// on paper and kept for the rest of the visit — megabytes nobody pays for who never exports.
    fonts: RefCell<Option<js_sys::Array>>,
    /// What the one file input was raised for, since the page has exactly one and the pick
    /// comes back as a `change` event with no memory of the click that caused it.
    pick: Cell<Pick>,
    /// What a person typed for the next CSV import (`Pick::CsvWith`), taken by it.
    csv_words: RefCell<String>,
    /// The speller attached to each pane's document, so "Ignore" and "Add to your dictionary"
    /// can teach it a word (`spelling.rs`). `None` while spelling is off or its dictionary is
    /// still arriving.
    sheet_speller: RefCell<Option<Arc<grind_spell::Speller>>>,
    text_speller: RefCell<Option<Arc<grind_spell::Speller>>>,
    /// What `grind serve` offers, once its probe answered; `None` is the page on its own.
    offers: RefCell<Option<server::Offers>>,
    /// Where the open document came from, so Save knows where it goes.
    backend: RefCell<save::Backend>,
    /// The server's documents, as last listed.
    library: RefCell<Vec<server::Doc>>,
    /// The places in them the library pane lists instead, once asked for.
    found: RefCell<Option<server::Found>>,
    /// The open document's earlier versions, once asked for.
    versions: RefCell<Vec<server::Version>>,
}

/// The bundled fonts' file names under `fonts/`: `grind_print::fonts::BUNDLED_NAMES`, which
/// this module does not link — the print module does — and a test keeps the two the same.
const FONT_FILES: [&str; 12] = [
    "LiberationSerif-Regular.ttf",
    "LiberationSerif-Bold.ttf",
    "LiberationSerif-Italic.ttf",
    "LiberationSerif-BoldItalic.ttf",
    "LiberationSans-Regular.ttf",
    "LiberationSans-Bold.ttf",
    "LiberationSans-Italic.ttf",
    "LiberationSans-BoldItalic.ttf",
    "LiberationMono-Regular.ttf",
    "LiberationMono-Bold.ttf",
    "LiberationMono-Italic.ttf",
    "LiberationMono-BoldItalic.ttf",
];

/// What putting the document on paper is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Paper {
    /// The properties the PDF carries: an index into the print module's `pdf_choices`.
    Export(u32),
    Print,
    Preview,
}

/// Which of the two things a picked file is. One `<input type="file">`, since only the `accept`
/// list differs, and a `change` event gives no clue what it was for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    /// A document to open — the shell's own verb, either document type.
    Document,
    /// A delimited file to read into the open spreadsheet at the cursor.
    Csv,
    /// The same, with options a person typed first (`csv::Import::amended`).
    CsvWith,
    /// A picture to put below the caret's paragraph.
    Image,
    /// A picture to put in place of the one beside the caret.
    Replacement,
    /// Markdown to read into the open text document, before the caret's block.
    Markdown,
    /// A saved tape, over the tape dialog's.
    Tape,
}

impl Shell {
    /// Repaint the pane that is showing, and the chrome above it.
    fn refresh(&self) {
        self.pending.store(false, Ordering::SeqCst);
        match self.mode.get() {
            Mode::Sheet => self.sheet.refresh(),
            Mode::Text => self.text.refresh(),
            // Nothing to draw from a core: the welcome pane is markup, and the chrome below is
            // the whole of what a repaint changes while it is up.
            Mode::Welcome => {}
        }
        if self.source.borrow().is_some() {
            self.render_source();
        }
        if let Err(error) = self.refresh_chrome() {
            web_sys::console::error_1(&error);
        }
    }

    fn refresh_chrome(&self) -> Result<(), JsValue> {
        let name = self.document_name();
        self.refresh_saving();
        let dirty = self.can_undo();
        self.dom.undo.set_disabled(!dirty);
        if self.dirty_told.replace(dirty) != dirty {
            tell_parent(&[("type", "grind:dirty".into()), ("dirty", dirty.into())]);
        }
        self.dom.redo.set_disabled(!self.can_redo());
        let (undo, redo) = self.history_names();
        let (undo, redo) = (
            match undo {
                Some(what) => tr!("Undo {what} (Ctrl+Z)", what = what),
                None => tr!("Undo (Ctrl+Z)").to_owned(),
            },
            match redo {
                Some(what) => tr!("Redo {what} (Ctrl+Shift+Z)", what = what),
                None => tr!("Redo (Ctrl+Shift+Z)").to_owned(),
            },
        );
        let _ = self.dom.undo.set_attribute("title", &undo);
        let _ = self.dom.redo.set_attribute("title", &redo);
        let what = match self.mode.get() {
            Mode::Sheet => tr!("sheet"),
            Mode::Text => tr!("text"),
            Mode::Welcome => "",
        };
        // The tab says the application's name on its own with nothing open, rather than the name
        // of a document there isn't one of.
        self.dom.document.set_title(&if what.is_empty() {
            "grind".to_owned()
        } else {
            format!("{name} — {what}")
        });
        // The tool row shows what the *selection* already is, so pressing Bold on bold text
        // reads as "this is bold" rather than as "make it bold again".
        match self.mode.get() {
            Mode::Sheet => self.sheet.refresh_tools(),
            Mode::Text => self.text.refresh_tools(),
            Mode::Welcome => Ok(()),
        }
    }

    /// Put one pane on screen and take the others off — `hidden` rather than a class, since an
    /// invisible pane would still take the keyboard.
    fn show(&self, mode: Mode) -> Result<(), JsValue> {
        if mode != Mode::Text && self.focused.get() {
            self.toggle_focus();
        }
        self.mode.set(mode);
        if mode == Mode::Text {
            self.load_pages();
        }
        let sheet = mode == Mode::Sheet;
        let welcome = mode == Mode::Welcome;
        // **Five panes, one on screen.** The code view and the problems pane are not modes: the
        // document is still a spreadsheet or a text document while its source shows, and the tool
        // row still applies. So the mode decides the chrome and the open pane the surface, in one
        // function so the two agree. The welcome pane is a mode, being the absence of a document:
        // no tool row applies and nothing can be open over it.
        let code = self.source.borrow().is_some();
        let problems = self.problems.borrow().is_some();
        let preview = self.previewing.get() && !welcome;
        let document_pane = !code && !problems && !preview && !welcome;
        self.dom.preview_pane.set_hidden(!preview);
        self.dom.sheet_pane.set_hidden(!sheet || !document_pane);
        self.dom.text_pane.set_hidden(sheet || !document_pane);
        self.dom.code_pane.set_hidden(!code || welcome);
        self.dom.problems_pane.set_hidden(!problems || welcome);
        self.dom.welcome_pane.set_hidden(!welcome);
        if welcome {
            self.fill_recent()?;
            self.fill_library()?;
            with_rc_shell(|shell| spawn_local(shell.offer_drafts()));
        }
        self.dom.formula_bar.set_hidden(!sheet);
        self.dom.tabs.set_hidden(!sheet);
        self.dom.sheet_add.set_hidden(!sheet);
        self.dom.numbers.set_hidden(!sheet);
        self.dom.spelling_picker.set_hidden(welcome);
        self.show_spelling_chip();
        self.dom.sheet_tools.set_hidden(!sheet);
        self.dom.text_tools.set_hidden(sheet || welcome);
        self.dom.tools.set_hidden(welcome);
        // Recalculation is a spreadsheet's word. The button goes rather than greying out:
        // there is no such thing as an unrecalculated paragraph.
        self.dom.recalc.set_hidden(!sheet);
        self.dom.tape.set_hidden(!sheet);
        // Saving and the two history buttons need a document; with none they go the same way the
        // sheet-only verbs do over a text document, rather than staying and doing nothing.
        self.dom.save.set_hidden(welcome);
        self.dom.close.set_hidden(welcome);
        self.dom.verb_rule.set_hidden(welcome);
        self.dom.undo.set_hidden(welcome);
        self.dom.redo.set_hidden(welcome);
        if welcome {
            self.dom.summary.set_text_content(None);
        }
        if preview {
            return self.dom.preview_pane.focus();
        }
        match (welcome, code, problems, sheet) {
            (true, ..) => self.dom.welcome_pane.focus(),
            (_, true, _, _) => self.dom.code_pane.focus(),
            (_, _, true, _) => self.dom.problems_pane.focus(),
            (false, false, false, true) => self.sheet.focus(),
            (false, false, false, false) => self.text.focus(),
        }
    }

    // --- the command palette ---

    /// What the palette shows for a query: where the pane can go, then the verbs — someone who
    /// typed `B12` meant the cell, and `bold` gets no targets.
    fn entries(&self, query: &str) -> Vec<Entry> {
        let (table, mut entries) = match self.mode.get() {
            Mode::Sheet => (command::SHEET, self.sheet.targets(query)),
            Mode::Text => (command::TEXT, self.text.targets(query)),
            // Three verbs and no targets: there is no document to go anywhere in.
            Mode::Welcome => (command::WELCOME, Vec::new()),
        };
        let verbs_from = entries.len();
        entries.extend(command::filter_lately(table, query, &self.lately.borrow()));
        if self.mode.get() == Mode::Text && self.text.paperless() {
            entries.retain(|entry| !command::FOR_PAPER.contains(&entry.id.as_str()));
        }
        self.fit_saving_rows(&mut entries);
        // A number-format row says what the active cell would show under it, in the slot a
        // shortcut would take: nothing to press, and a sample is what picking it is for.
        if self.mode.get() == Mode::Sheet {
            for entry in &mut entries[verbs_from..] {
                if let Some(sample) = self.sheet.number_sample(&entry.id) {
                    entry.keys = format!("\u{2192} {sample}");
                }
            }
        }
        let welcome = self.mode.get() == Mode::Welcome;
        entries.extend(self.server_entries(query, welcome));
        entries.extend(starter_entries(query, welcome));
        entries.extend(recent::entries(query, &recent::names(), welcome));
        // The personal dictionary's words, once the query reaches for them (`spelling::forget`).
        entries.extend(
            spelling::forget(query, &spelling::words())
                .into_iter()
                .map(|(id, title)| Entry::target(id, title, "Spelling")),
        );
        // The cells holding the query, *after* the verbs (`sheet::Ui::found` says why).
        match self.mode.get() {
            Mode::Sheet => {
                entries.extend(self.sheet.found(query));
                entries.extend(self.sheet.functions(query));
            }
            Mode::Text => entries.extend(self.text.found(query)),
            Mode::Welcome => {}
        }
        entries
    }

    fn open_palette(&self) {
        self.menu.close();
        self.swatches.close();
        self.sheet.close_filter_menu();
        if let Err(error) = self.palette.open(self.entries("")) {
            web_sys::console::error_1(&error);
        }
    }

    /// The palette with `query` typed into it, and the entries for it.
    pub(crate) fn open_palette_with(&self, query: &str) {
        self.swatches.close();
        self.sheet.close_filter_menu();
        if let Err(error) = self.palette.open_with(query, self.entries(query)) {
            web_sys::console::error_1(&error);
        }
    }

    fn close_palette(&self) {
        self.palette.close();
        let _ = self.show(self.mode.get());
    }

    /// Run a row the palette offered, remembering it when it is one of the verbs, so it leads
    /// the list next time.
    fn run_chosen(self: &Rc<Self>, id: &str) {
        self.close_palette();
        let verb = [command::SHEET, command::TEXT, command::WELCOME]
            .iter()
            .any(|table| table.iter().any(|command| command.id == id));
        if verb {
            let mut lately = self.lately.borrow_mut();
            lately.ran(id);
            if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten())
            {
                let _ = storage.set_item(LATELY, &lately.write());
            }
        }
        self.run(id);
    }

    /// Run whatever the palette, a toolbar button or a shortcut asked for: the chrome's own verbs
    /// here, the rest to the pane showing. A command id is the one vocabulary all three speak.
    fn run(self: &Rc<Self>, id: &str) {
        // An open edit is stored before anything acts on the document. One that will not parse
        // stays open and has said why; only a verb about the whole document goes on past it. Today's
        // date goes into it.
        if self.mode.get() == Mode::Sheet
            && id != "sheet.today"
            && !self.sheet.settled()
            && (!id.starts_with("doc.") || matches!(id, "doc.undo" | "doc.redo"))
        {
            let _ = self.sheet.focus();
            return;
        }
        match id {
            // With a server there are two places to open from; without one, only the picker.
            "doc.open" if self.offers.borrow().is_some() => self.ask_where_from(),
            "doc.open" if disk::available() => spawn_local(self.clone().open_from_disk()),
            "doc.open" | "doc.open-here" => self.open_picker(),
            // The welcome pane's cards and their palette rows, reachable from every pane: "start a
            // new one of the other kind".
            "doc.new-sheet" => self.new_document(Mode::Sheet),
            "doc.new-text" => self.new_document(Mode::Text),
            "doc.close" => self.close_document(),
            "doc.save" => self.save(),
            "doc.save-as" => self.save_as(),
            "doc.download" => self.download_copy(),
            "doc.rename" => self.rename(),
            "server.delete" => spawn_local(self.clone().delete_remote()),
            "server.history" => spawn_local(self.clone().history()),
            "server.link" => self.copy_link(),
            "server.check" => spawn_local(self.clone().check_library()),
            "server.library" => {
                self.dom.welcome_server_search.set_value("");
                self.show_found(None);
            }
            "server.search" => {
                let _ = self.dom.welcome_server_search.focus();
            }
            id if id.starts_with("server.") => self.run_server(id),
            "doc.forget-recent" => {
                recent::forget();
                let _ = self.fill_recent();
                self.set_message(tr!("Forgot the recent documents").to_owned());
            }
            id if id.starts_with("doc.starter:") => {
                if let Ok(at) = id["doc.starter:".len()..].parse() {
                    self.start_from(at);
                }
            }
            id if id.starts_with("doc.recent:") => {
                match id["doc.recent:".len()..]
                    .parse()
                    .ok()
                    .and_then(recent::bytes)
                {
                    Some((name, bytes)) => {
                        let shell = self.clone();
                        spawn_local(async move {
                            let _ = shell.open(name, &bytes).await;
                        });
                    }
                    None => self.set_message(tr!("That document is no longer kept").to_owned()),
                }
            }
            "doc.guide" => self.open_guide(),
            "doc.keys" => {
                if let Err(error) = self.shortcuts() {
                    self.set_message(tr!(
                        "Could not show the shortcuts: {why}",
                        why = said_by(&error)
                    ));
                }
            }
            "doc.properties" => {
                if let Err(error) = self.show_properties() {
                    self.set_message(tr!(
                        "Could not show the properties: {why}",
                        why = said_by(&error)
                    ));
                }
            }
            "doc.import-report" => {
                if let Err(error) = self.show_import_report() {
                    self.set_message(tr!(
                        "Could not show the import report: {why}",
                        why = said_by(&error)
                    ));
                }
            }
            "doc.preferences" | "doc.languages" | "spell.languages" => {
                if let Err(error) = self.show_preferences(id != "doc.preferences") {
                    self.set_message(tr!(
                        "Could not show the preferences: {why}",
                        why = said_by(&error)
                    ));
                }
            }
            "doc.about" => {
                if let Err(error) = self.about() {
                    self.set_message(tr!("Could not show About: {why}", why = said_by(&error)));
                }
            }
            // Only in `command::SHEET`, so the text pane never offers them — but the ids are
            // answered here rather than in the pane, because a file and a download are the
            // chrome's and the pane has neither.
            "doc.import-csv" => self.import_picker(),
            "doc.import-csv-with" => {
                // The options are asked first, the file second: a picker cannot be asked
                // anything once it is open. Remembered for the one import that follows.
                let Some(window) = web_sys::window() else {
                    return;
                };
                let Ok(Some(words)) = window.prompt_with_message_and_default(
                    tr!("Import options — delimiter=semicolon locale=de-DE text formulas trim no-dates"),
                    "",
                ) else {
                    return;
                };
                *self.csv_words.borrow_mut() = words;
                self.raise_picker(Pick::CsvWith, CSV_TYPES);
            }
            "block.picture" => self.raise_picker(Pick::Image, IMAGE_TYPES),
            "block.replace-picture" => self.raise_picker(Pick::Replacement, IMAGE_TYPES),
            "doc.import-markdown" => self.raise_picker(Pick::Markdown, MARKDOWN_TYPES),
            "doc.export-markdown" => self.export_markdown(),
            "doc.export-pdf" if self.mode.get() != Mode::Welcome => {
                spawn_local(self.clone().ask_pdf_options());
            }
            "doc.print-pdf" => spawn_local(self.clone().paper(Paper::Print)),
            "chart.save-png" => spawn_local(self.clone().save_chart("png")),
            "chart.save-svg" => spawn_local(self.clone().save_chart("svg")),
            "doc.print-preview" => {
                if self.previewing.get() {
                    self.previewing.set(false);
                    let _ = self.show(self.mode.get());
                } else {
                    spawn_local(self.clone().paper(Paper::Preview));
                }
            }
            "doc.export-csv" => self.export_csv("csv"),
            "doc.export-tsv" => self.export_csv("tsv"),
            "doc.undo" => self.undo(),
            "doc.redo" => self.redo(),
            "edit.copy" => self.copy_out(false),
            "edit.cut" => self.copy_out(true),
            "edit.copy-value" => self.copy_value(),
            "edit.paste" => self.paste_in(None),
            "edit.paste-transposed" => self.paste_in(Some(sheet::Special::Transposed)),
            "edit.paste-add" => self.paste_in(Some(sheet::Special::Combined(Operation::Add))),
            "edit.paste-subtract" => {
                self.paste_in(Some(sheet::Special::Combined(Operation::Subtract)));
            }
            "edit.paste-multiply" => {
                self.paste_in(Some(sheet::Special::Combined(Operation::Multiply)));
            }
            "edit.paste-divide" => {
                self.paste_in(Some(sheet::Special::Combined(Operation::Divide)));
            }
            id if id.starts_with("spell.") => self.run_spelling(id),
            id if id.starts_with("grammar.") => self.run_grammar(id),
            "view.source" => self.toggle_source(),
            "view.focus" => self.toggle_focus(),
            "view.problems" => self.toggle_problems(),
            "sheet.calculations" => self.find_calculations(),
            "sheet.dependencies" => self.trace_dependencies(),
            "sheet.tape" => self.tape.open(self.sheet.app.locale()),
            "sheet.tape-open" => self.open_tape_sheet(),
            "sheet.tape-load" => self.raise_picker(Pick::Tape, TAPE_TYPES),
            _ => match self.mode.get() {
                Mode::Sheet => self.sheet.run(id),
                Mode::Text => self.text.run(id),
                // Everything else needs a document. Nothing offers these here — the palette's
                // welcome table is three rows — so this is the answer to a stale id only.
                Mode::Welcome => {}
            },
        }
    }

    // --- the code view ---

    /// The version, the commit, and every third-party component's licence (`about.rs`) —
    /// `grind_core::build_info` and `grind_core::third_party`. Filled the first time it opens.
    /// The showing pane's keys, made each time: the two panes answer different ones.
    fn shortcuts(&self) -> Result<(), JsValue> {
        let dialog: web_sys::HtmlDialogElement = element(&self.dom.document, "keys")?;
        let html = match self.mode.get() {
            Mode::Text => keys::html(command::TEXT, false),
            _ => keys::html(command::SHEET, true),
        };
        dialog.set_inner_html(&html);
        dialog.show_modal()
    }

    /// An imported document's report kept for the palette's *Import report*, and a loss on the
    /// notice strip, where it stays until closed; a clean import says nothing.
    fn adopt_import(&self, warning: Option<String>, report: String) {
        *self.import_report.borrow_mut() = Some(report);
        self.show_import_notice(warning.as_deref());
    }

    /// The notice strip under the toolbar, saying `warning`, or hidden for `None`.
    fn show_import_notice(&self, warning: Option<&str>) {
        let (Ok(notice), Ok(text)) = (
            element::<HtmlElement>(&self.dom.document, "import-notice"),
            element::<HtmlElement>(&self.dom.document, "import-notice-text"),
        ) else {
            return;
        };
        text.set_text_content(warning);
        notice.set_hidden(warning.is_none());
    }

    /// *Import report*: everything the import of the open document carried and did not.
    fn show_import_report(&self) -> Result<(), JsValue> {
        let Some(report) = self.import_report.borrow().clone() else {
            self.set_message(tr!("This document was not imported").to_owned());
            return Ok(());
        };
        let dialog: web_sys::HtmlDialogElement = element(&self.dom.document, "import-report")?;
        dialog.set_inner_html(&format!(
            "<h2>{}</h2><pre class=\"import-report-text\">{}</pre>{}",
            tr!("Import report"),
            about::escape(&report),
            about::closing()
        ));
        dialog.show_modal()
    }

    /// *Document properties*: the editable ones as fields, the rest read-only; the dialog's
    /// `close` sets what changed, when Save closed it.
    fn show_properties(&self) -> Result<(), JsValue> {
        let meta = match self.mode.get() {
            Mode::Sheet => self.sheet.app.meta(),
            Mode::Text => self.text.app.meta(),
            Mode::Welcome => return Ok(()),
        };
        let mut body = String::new();
        for (at, (label, value)) in meta.editable().iter().enumerate() {
            let _ = write!(
                body,
                "<label class=\"alt-label\" for=\"property-{at}\">{}</label>\
                 <input id=\"property-{at}\" type=\"text\" autocomplete=\"off\" value=\"{}\">",
                about::escape(grind_core::said(label)),
                about::escape(value)
            );
        }
        let rows = meta.read_only_rows();
        if !rows.is_empty() {
            body.push_str("<dl class=\"properties\">");
            for (label, value) in rows {
                let _ = write!(
                    body,
                    "<dt>{}</dt><dd>{}</dd>",
                    about::escape(grind_core::said(label)),
                    about::escape(&value)
                );
            }
            body.push_str("</dl>");
        }
        let dialog: web_sys::HtmlDialogElement = element(&self.dom.document, "properties")?;
        dialog.set_inner_html(&format!(
            "<form method=\"dialog\"><h2>{}</h2>{body}{}</form>",
            tr!("Document properties"),
            about::asking(tr!("Save"), "save")
        ));
        dialog.show_modal()
    }

    /// The fields [`Shell::show_properties`] closed with, set as one undo step.
    fn properties_closed(&self) {
        let Ok(dialog) = element::<web_sys::HtmlDialogElement>(&self.dom.document, "properties")
        else {
            return;
        };
        if dialog.return_value() != "save" {
            return;
        }
        let fields: [String; 5] = std::array::from_fn(|at| {
            element::<web_sys::HtmlInputElement>(&self.dom.document, &format!("property-{at}"))
                .map_or_else(|_| String::new(), |input| input.value())
        });
        let set = match self.mode.get() {
            Mode::Sheet => {
                let changes = grind_core::odf::MetaChanges::edited(&self.sheet.app.meta(), fields);
                self.sheet.app.set_meta(&changes).map_err(|e| e.to_string())
            }
            Mode::Text => {
                let changes = grind_core::odf::MetaChanges::edited(&self.text.app.meta(), fields);
                self.text.app.set_meta(&changes).map_err(|e| e.to_string())
            }
            Mode::Welcome => Ok(()),
        };
        if let Err(why) = set {
            self.set_message(tr!("Could not set the properties: {why}", why = why));
        }
    }

    /// *Preferences*: every setting beside its label under its section's heading, a choice for a
    /// switch or one of several values and a field for the rest, the `languages` first and with the
    /// keyboard where those were asked for. The dialog's `close` remembers what changed.
    fn show_preferences(&self, languages: bool) -> Result<(), JsValue> {
        use grind_spell::preference::{Control, Page};
        let mut body = String::new();
        let mut all = settings::sections();
        all.sort_by_key(|section| (section.page == Page::Languages) != languages);
        for section in all {
            let _ = write!(body, "<h3>{}</h3>", about::escape(section.title));
            if let Some(about) = section.about {
                let _ = write!(body, "<p class=\"alt-hint\">{}</p>", about::escape(about));
            }
            for one in &section.rows {
                let key = one.key;
                let _ = write!(
                    body,
                    "<label class=\"alt-label\" for=\"preference-{key}\">{}</label>",
                    about::escape(one.title)
                );
                let choices: Vec<(&str, &str)> = match &one.control {
                    Control::Switch => vec![("on", tr!("On")), ("off", tr!("Off"))],
                    Control::Choice(choices) => choices.clone(),
                    Control::Text => {
                        let _ = write!(
                            body,
                            "<input id=\"preference-{key}\" type=\"text\" autocomplete=\"off\" \
                             value=\"{}\">",
                            about::escape(&one.value)
                        );
                        continue;
                    }
                };
                let _ = write!(body, "<select id=\"preference-{key}\">");
                for (value, label) in choices {
                    let chosen = if value == one.value { " selected" } else { "" };
                    let _ = write!(
                        body,
                        "<option value=\"{}\"{chosen}>{}</option>",
                        about::escape(value),
                        about::escape(grind_core::said(label))
                    );
                }
                body.push_str("</select>");
            }
            if section.dictionary {
                let _ = write!(
                    body,
                    "<button value=\"words\">{}</button>",
                    about::escape(tr!("Personal Dictionary…"))
                );
            }
        }
        let dialog: web_sys::HtmlDialogElement = element(&self.dom.document, "preferences")?;
        // The default button first, since Enter in a field presses a form's first one.
        dialog.set_inner_html(&format!(
            "<form method=\"dialog\"><button value=\"save\" hidden></button>\
             <h2>{}</h2>{body}{}</form>",
            tr!("Preferences"),
            about::asking(tr!("Save"), "save")
        ));
        dialog.show_modal()?;
        if languages {
            element::<HtmlElement>(&self.dom.document, "preference-language")?.focus()?;
        }
        Ok(())
    }

    /// The values [`Shell::show_preferences`] closed with, the changed ones remembered and followed.
    fn preferences_closed(self: &Rc<Self>) {
        let document = &self.dom.document;
        let Ok(dialog) = element::<web_sys::HtmlDialogElement>(document, "preferences") else {
            return;
        };
        let words = dialog.return_value() == "words";
        if dialog.return_value() != "save" && !words {
            return;
        }
        let rows = (settings::sections().into_iter()).flat_map(|section| section.rows);
        for one in rows {
            let id = format!("preference-{}", one.key);
            let typed = element::<web_sys::HtmlInputElement>(document, &id)
                .map(|input| input.value())
                .or_else(|_| {
                    element::<web_sys::HtmlSelectElement>(document, &id).map(|s| s.value())
                });
            let Ok(typed) = typed else { continue };
            if typed.trim() == one.value {
                continue;
            }
            let values = grind_spell::preference::typed_values(&typed);
            if let Err(why) = settings::remember(&[(one.key, values)]) {
                self.set_message(why);
                return;
            }
            self.follow_setting(one.key);
        }
        if words {
            self.run_spelling("spell.words");
        }
    }

    /// Do here what a setting changed in Preferences now says.
    fn follow_setting(&self, key: &str) {
        let kind = self.mode.get().kind();
        if kind.and_then(grind_spell::preference::key) == Some(key) {
            spelling::spawn(kind, true);
        } else if key.starts_with("grammar.") {
            self.text
                .apply_grammar(&grind_grammar::setting::Setting::of(&settings::load()));
            request_repaint(&self.pending);
        } else if key == "language" {
            self.set_message(tr!("Reload the page to see the language.").to_owned());
        }
    }

    /// File ▸ Export PDF asks first how much of the document's properties go with it, in the
    /// print module's words; the dialog's `close` exports, when Export closed it.
    async fn ask_pdf_options(self: Rc<Self>) {
        let Some(module) = self.print_module().await else {
            return;
        };
        let call = |name: &str| -> Option<JsValue> {
            let function: js_sys::Function = js_sys::Reflect::get(&module, &name.into())
                .ok()?
                .dyn_into()
                .ok()?;
            function.call0(&JsValue::NULL).ok()
        };
        let question = call("pdf_question")
            .and_then(|q| q.as_string())
            .unwrap_or_default();
        let labels: Vec<String> = call("pdf_choices").map_or_else(Vec::new, |labels| {
            js_sys::Array::from(&labels)
                .iter()
                .filter_map(|l| l.as_string())
                .collect()
        });
        let mut choices = String::new();
        for (at, label) in labels.iter().enumerate() {
            let _ = write!(
                choices,
                "<label class=\"pdf-choice\"><input type=\"radio\" name=\"pdf-properties\" \
                 value=\"{at}\"{}> {}</label>",
                if at == 0 { " checked" } else { "" },
                about::escape(label)
            );
        }
        let Ok(dialog) = element::<web_sys::HtmlDialogElement>(&self.dom.document, "pdf-options")
        else {
            return;
        };
        dialog.set_inner_html(&format!(
            "<form method=\"dialog\"><h2 id=\"pdf-options-heading\">{}</h2>\
             <p class=\"alt-hint\">{}</p>{choices}{}</form>",
            tr!("Export PDF"),
            about::escape(&question),
            about::asking(tr!("Export"), "export")
        ));
        let _ = dialog.show_modal();
    }

    /// The choice [`Shell::ask_pdf_options`] closed with, exported; nothing when cancelled.
    fn pdf_options_closed(self: &Rc<Self>) {
        let Ok(dialog) = element::<web_sys::HtmlDialogElement>(&self.dom.document, "pdf-options")
        else {
            return;
        };
        if dialog.return_value() != "export" {
            return;
        }
        let chosen = self
            .dom
            .document
            .query_selector("input[name=pdf-properties]:checked")
            .ok()
            .flatten()
            .and_then(|input| input.get_attribute("value"))
            .and_then(|at| at.parse::<u32>().ok())
            .unwrap_or_default();
        spawn_local(self.clone().paper(Paper::Export(chosen)));
    }

    fn about(&self) -> Result<(), JsValue> {
        let dialog: web_sys::HtmlDialogElement = element(&self.dom.document, "about")?;
        if dialog.child_element_count() == 0 {
            dialog.set_inner_html(&about::html());
        }
        dialog.show_modal()
    }

    /// Show the document as its projection, or put the document back. A pane rather than a split,
    /// which would be two viewports to keep in step: the line the selection is on is drawn as
    /// current, and clicking a line selects what it projects.
    /// Focus mode, on or off: the bars go, the page fills the screen and the line being typed
    /// stays at the middle of it. The browser's own way out of full screen leaves it too.
    fn toggle_focus(&self) {
        let on = !self.focused.get();
        self.focused.set(on);
        if let Some(body) = self.dom.document.body() {
            let _ = body.class_list().toggle_with_force("focus", on);
        }
        self.text.set_centred(on);
        if on {
            if let Some(root) = self.dom.document.document_element() {
                let _ = root.request_fullscreen();
            }
        } else if self.dom.document.fullscreen_element().is_some() {
            self.dom.document.exit_fullscreen();
        }
    }

    fn toggle_source(&self) {
        let open = self.source.borrow().is_some();
        *self.source.borrow_mut() = if open {
            None
        } else {
            match self.mode.get() {
                Mode::Sheet => Some(self.sheet.project()),
                Mode::Text => Some(self.text.project()),
                // Nothing to project. Unreachable — `command::WELCOME` has no such row — and
                // answered rather than unwrapped, so a stale id leaves the pane as it was.
                Mode::Welcome => None,
            }
        };
        if !open {
            self.render_source();
        }
        let _ = self.show(self.mode.get());
    }

    /// Paint it, with the selection's own line current.
    fn render_source(&self) {
        let borrowed = self.source.borrow();
        let Some(projection) = borrowed.as_ref() else {
            return;
        };
        let cursor = self
            .projection_address()
            .and_then(|address| projection.line_of(&address));
        self.dom
            .code_pane
            .set_inner_html(&code::html(projection, cursor));
    }

    // --- the problems pane ---

    /// Check the document and show what it says about itself, or put the document back. A pane
    /// rather than a dialog: a tab has no window manager to keep a second window in front. The
    /// code view's shape, with a list where the projection is.
    fn toggle_problems(&self) {
        let open = self.problems.borrow().is_some();
        *self.problems.borrow_mut() = if open {
            None
        } else {
            match self.mode.get() {
                Mode::Sheet => Some(problems::Listing::Lint(self.sheet.lint())),
                Mode::Text => Some(problems::Listing::Lint(self.text.lint())),
                Mode::Welcome => None,
            }
        };
        if !open {
            self.render_problems();
        }
        let _ = self.show(self.mode.get());
    }

    /// *Find a calculation…* — a word (empty for every one), then every formula whose sheet,
    /// address, formula or function has it (`Calculation::matches`), in the problems pane's
    /// shape: each row a jump, and the pane closed by the jump or by asking again.
    fn find_calculations(&self) {
        if self.mode.get() != Mode::Sheet {
            return;
        }
        let Some(found) = self.sheet.find_calculations() else {
            return;
        };
        *self.problems.borrow_mut() = Some(problems::Listing::Calculations(found));
        self.render_problems();
        let _ = self.show(self.mode.get());
    }

    /// *Trace dependencies* — the active cell's, listed in the problems pane and marked on the
    /// grid; asked again while the list shows, both go.
    fn trace_dependencies(&self) {
        if self.mode.get() != Mode::Sheet {
            return;
        }
        let showing = matches!(
            self.problems.borrow().as_ref(),
            Some(problems::Listing::Trace { .. })
        );
        *self.problems.borrow_mut() = if showing {
            self.sheet.stop_tracing();
            None
        } else {
            self.sheet
                .trace()
                .map(|(title, lines)| problems::Listing::Trace { title, lines })
        };
        self.render_problems();
        let _ = self.show(self.mode.get());
    }

    fn render_problems(&self) {
        let borrowed = self.problems.borrow();
        let Some(listing) = borrowed.as_ref() else {
            return;
        };
        self.dom.problems_pane.set_inner_html(&listing.html());
    }

    /// A click on a finding: select what it is about, and put the document back — the pane is
    /// consulted and acted on, and what the reader wants next is the place it named.
    fn problem_clicked(&self, address: &str) {
        if address.is_empty() {
            return;
        }
        match self.mode.get() {
            Mode::Sheet => self.sheet.select_projected(address),
            Mode::Text => self.text.select_projected(address),
            Mode::Welcome => {}
        }
        *self.problems.borrow_mut() = None;
        let _ = self.show(self.mode.get());
    }

    /// Where the showing pane's selection is, in the span map's own spelling.
    fn projection_address(&self) -> Option<String> {
        match self.mode.get() {
            Mode::Sheet => self.sheet.projection_address(),
            Mode::Text => self.text.projection_address(),
            Mode::Welcome => None,
        }
    }

    /// A click on a line of the code view: select what it projects. The document underneath moves
    /// though it is not on screen, so closing the pane lands the reader where they were looking.
    fn source_clicked(&self, line: usize) {
        let address = {
            let borrowed = self.source.borrow();
            let Some(projection) = borrowed.as_ref() else {
                return;
            };
            projection.address_on_line(line).map(str::to_owned)
        };
        let Some(address) = address.as_deref() else {
            return;
        };
        match self.mode.get() {
            Mode::Sheet => self.sheet.select_projected(address),
            Mode::Text => self.text.select_projected(address),
            Mode::Welcome => {}
        }
        self.render_source();
    }

    // --- the clipboard ---

    /// What the showing pane would put on the clipboard, as plain text. `None` when there is
    /// nothing to copy.
    fn clipboard_text(&self) -> Option<String> {
        match self.mode.get() {
            Mode::Sheet => self.sheet.clipboard_text(),
            Mode::Text => self.text.clipboard_text(),
            // Nothing selected anywhere, so Ctrl+C on the welcome pane is the browser's own
            // copy of whatever the page has selected rather than a document's.
            Mode::Welcome => None,
        }
    }

    /// The table beside [`Self::clipboard_text`], as HTML, when the selection is one.
    fn clipboard_html(&self) -> Option<String> {
        match self.mode.get() {
            Mode::Sheet => Some(self.sheet.clipboard_html()),
            Mode::Text => self.text.clipboard_html(),
            Mode::Welcome => None,
        }
    }

    /// The clipboard's text and its HTML, whose table pastes as cells or as a table.
    fn paste_text(&self, text: &str, html: Option<&str>) {
        match self.mode.get() {
            Mode::Sheet => self.sheet.paste_text(text, html),
            Mode::Text => self.text.paste_text(text, html),
            Mode::Welcome => {}
        }
    }

    fn delete_selection(&self) {
        match self.mode.get() {
            Mode::Sheet => self.sheet.run("edit.clear"),
            Mode::Text => {
                self.text.erase_selection();
            }
            Mode::Welcome => {}
        }
    }

    /// Copy or cut from a command rather than the browser's event: `navigator.clipboard.writeText`
    /// needs the user gesture a palette row or button is. The `copy`/`cut` events handle Ctrl+C
    /// and Ctrl+X; both end in the same two calls.
    fn copy_out(&self, cut: bool) {
        let Some(text) = self.clipboard_text() else {
            return self.set_message(tr!("Nothing to copy").to_owned());
        };
        let Some(clipboard) = clipboard() else {
            return self.set_message(tr!("Press Ctrl+C to copy").to_owned());
        };
        let _ = clipboard.write_text(&text);
        if cut {
            self.delete_selection();
        }
        self.set_message(if cut {
            tr!("Cut").to_owned()
        } else {
            tr!("Copied").to_owned()
        });
    }

    /// *Copy as shown* — the selection's displayed values rather than its formulas.
    fn copy_value(&self) {
        let Some(clipboard) = clipboard() else {
            return self
                .set_message(tr!("The browser's clipboard is not available here").to_owned());
        };
        let _ = clipboard.write_text(&self.sheet.value_text());
        self.set_message(tr!("Copied the values as shown").to_owned());
    }

    /// Paste from a command. Reading the clipboard is the half browsers guard: it may prompt,
    /// and in some it is not there at all — so a failure says which key does work rather than
    /// leaving the command looking broken.
    /// `special` is Paste Special's, over a spreadsheet only.
    fn paste_in(self: &Rc<Self>, special: Option<sheet::Special>) {
        let Some(clipboard) = clipboard() else {
            return self.set_message(tr!("Press Ctrl+V to paste").to_owned());
        };
        let shell = self.clone();
        spawn_local(async move {
            match JsFuture::from(clipboard.read_text()).await {
                Ok(text) => {
                    let text = text.as_string().unwrap_or_default();
                    match special {
                        Some(how) if shell.mode.get() == Mode::Sheet => {
                            shell.sheet.paste_special(&text, how);
                        }
                        _ => shell.paste_text(&text, None),
                    }
                }
                Err(_) => shell.set_message(tr!("Press Ctrl+V to paste").to_owned()),
            }
        });
    }

    /// Whether `mode`'s document has changes that were not saved.
    fn unsaved(&self, mode: Mode) -> bool {
        // Undoing past a save differs from what was saved, with nothing left to undo.
        if let Some((saved, edits)) = self.saved.get()
            && saved == mode
        {
            return self.edits(mode) != Some((mode, edits));
        }
        match mode {
            Mode::Sheet => self.sheet.app.can_undo(),
            Mode::Text => self.text.app.can_undo(),
            Mode::Welcome => false,
        }
    }

    /// Whether leaving the document loses something: unsaved changes, or a cell still being typed.
    fn would_lose(&self, mode: Mode) -> bool {
        self.unsaved(mode) || (mode == Mode::Sheet && self.sheet.is_typed_in())
    }

    /// What is on screen is kept nowhere, however little was edited.
    fn nowhere_saved(&self) {
        self.saved.set(Some((self.mode.get(), u64::MAX)));
    }

    fn edits(&self, mode: Mode) -> Option<(Mode, u64)> {
        match mode {
            Mode::Sheet => Some((mode, self.sheet.edits())),
            Mode::Text => Some((mode, self.text.edits())),
            Mode::Welcome => None,
        }
    }

    fn can_undo(&self) -> bool {
        match self.mode.get() {
            Mode::Sheet => self.sheet.app.can_undo(),
            Mode::Text => self.text.app.can_undo(),
            Mode::Welcome => false,
        }
    }

    fn can_redo(&self) -> bool {
        match self.mode.get() {
            Mode::Sheet => self.sheet.app.can_redo(),
            Mode::Text => self.text.app.can_redo(),
            Mode::Welcome => false,
        }
    }

    /// What an undo and a redo would do, as the buttons' tooltips name them.
    fn history_names(&self) -> (Option<String>, Option<String>) {
        match self.mode.get() {
            Mode::Sheet => (self.sheet.app.undo_name(), self.sheet.app.redo_name()),
            Mode::Text => (
                self.text.app.undo_name().map(str::to_owned),
                self.text.app.redo_name().map(str::to_owned),
            ),
            Mode::Welcome => (None, None),
        }
    }

    fn undo(&self) {
        let moved = match self.mode.get() {
            Mode::Sheet => self.sheet.step_back(true),
            Mode::Text => self.text.step_back(true),
            Mode::Welcome => false,
        };
        if !moved {
            self.set_message(tr!("Nothing to undo").to_owned());
        }
    }

    fn redo(&self) {
        let moved = match self.mode.get() {
            Mode::Sheet => self.sheet.step_back(false),
            Mode::Text => self.text.step_back(false),
            Mode::Welcome => false,
        };
        if !moved {
            self.set_message(tr!("Nothing to redo").to_owned());
        }
    }

    fn set_message(&self, message: String) {
        match self.mode.get() {
            Mode::Sheet => self.sheet.set_message(message),
            Mode::Text => self.text.set_message(message),
            // Straight to the status bar: the welcome pane has no `Ui` holding a message and no
            // render to put one there, so this is the one place the element is written directly.
            Mode::Welcome => self.dom.message.set_text_content(Some(&message)),
        }
    }

    // --- documents ---

    fn open_picker(&self) {
        self.raise_picker(Pick::Document, DOCUMENT_TYPES);
    }

    /// The same picker, raised for a delimited file instead.
    fn import_picker(&self) {
        self.raise_picker(Pick::Csv, CSV_TYPES);
    }

    fn raise_picker(&self, pick: Pick, accept: &str) {
        self.pick.set(pick);
        self.dom.file_input.set_accept(accept);
        // Cleared first, or picking the same file twice fires no change event and the second
        // open silently does nothing.
        self.dom.file_input.set_value("");
        self.dom.file_input.click();
    }

    /// Read a picked file into the core — **bytes, not text**, since an `.ods` is a zip. The name
    /// travels only so a download has something to be called.
    async fn load(self: Rc<Self>, file: File) {
        let name = file.name();
        let Ok(buffer) = JsFuture::from(file.array_buffer()).await else {
            return self.set_message(tr!("Could not read {name}", name = name));
        };
        let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
        let _ = self.open(name, &bytes).await;
    }

    /// A file dropped on the page: a document opens, a picture goes into the text document at the
    /// caret (`grind_open::dropped`), and anything else is refused in words.
    async fn load_dropped(self: Rc<Self>, file: File, handle: Option<js_sys::Promise>) {
        let name = file.name();
        let Ok(buffer) = JsFuture::from(file.array_buffer()).await else {
            return self.set_message(tr!("Could not read {name}", name = name));
        };
        let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
        let onto = match self.mode.get() {
            Mode::Sheet => Some(DocumentKind::Spreadsheet),
            Mode::Text => Some(DocumentKind::Text),
            Mode::Welcome => None,
        };
        match grind_open::dropped(&name, &bytes, onto) {
            grind_open::Dropped::Open => {
                let on_disk = match handle {
                    Some(handle) => disk::taken(handle).await,
                    None => None,
                };
                let backend = on_disk.map_or(save::Backend::Local, save::Backend::Disk);
                let _ = self.open_from(name, &bytes, backend).await;
            }
            grind_open::Dropped::Insert => self.text.insert_picture(bytes),
            grind_open::Dropped::Refuse => self.set_message(grind_open::refusal(&name, onto)),
        }
    }

    /// The same read for a data file, decoded by the core (`csv::decode`): "this file is not
    /// UTF-8" is a rule about CSV, said in the same words by every client.
    async fn load_csv(self: Rc<Self>, file: File) {
        let name = file.name();
        let Ok(buffer) = JsFuture::from(file.array_buffer()).await else {
            return self.set_message(tr!("Could not read {name}", name = name));
        };
        let words = self.csv_words.take();
        match csv::decode(js_sys::Uint8Array::new(&buffer).to_vec()) {
            Ok(text) => self.sheet.import_csv(&text, &words),
            Err(why) => self.set_message(format!("{name}: {why}")),
        }
    }

    /// The same read, for markdown to go into the open text document.
    async fn load_tape(self: Rc<Self>, file: File) {
        let name = file.name();
        let Ok(buffer) = JsFuture::from(file.array_buffer()).await else {
            return self.set_message(tr!("Could not read {name}", name = name));
        };
        self.tape
            .load(&name, &js_sys::Uint8Array::new(&buffer).to_vec());
    }

    async fn load_markdown(self: Rc<Self>, file: File) {
        let name = file.name();
        let Ok(buffer) = JsFuture::from(file.array_buffer()).await else {
            return self.set_message(tr!("Could not read {name}", name = name));
        };
        match String::from_utf8(js_sys::Uint8Array::new(&buffer).to_vec()) {
            Ok(text) => self.text.import_markdown(&text),
            Err(_) => self.set_message(tr!("{name}: not UTF-8", name = name)),
        }
    }

    /// Hand the selection, or the whole document, to a download as CommonMark.
    fn export_markdown(&self) {
        let stem = std::path::Path::new(&self.document_name())
            .file_stem()
            .map_or_else(
                || "untitled".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            );
        let name = format!("{stem}.md");
        let Some(text) = self.text.export_markdown() else {
            return;
        };
        match self.download(&name, text.as_bytes()) {
            Ok(()) => self.set_message(tr!("Saved {name} to your downloads", name = name)),
            Err(_) => self.set_message(tr!("The browser refused to download {name}", name = name)),
        }
    }

    /// The bundled faces, fetched once from `fonts/`, where `build.sh` puts `print/fonts/` (the
    /// names are `grind_print::fonts::BUNDLED_NAMES`, which this bundle does not link: the list is
    /// held to it by a test). `None`, with the reason on the status line, when any will not load.
    async fn fonts(&self) -> Option<js_sys::Array> {
        if let Some(fonts) = self.fonts.borrow().clone() {
            return Some(fonts);
        }
        let window = web_sys::window()?;
        self.set_message(tr!("Fetching fonts…").to_owned());
        let fonts = js_sys::Array::new();
        for name in FONT_FILES {
            let url = format!("fonts/{name}");
            let fetched = async {
                let response = web_sys::Response::from(
                    JsFuture::from(window.fetch_with_str(&url)).await.ok()?,
                );
                if !response.ok() {
                    return None;
                }
                let buffer = JsFuture::from(response.array_buffer().ok()?).await.ok()?;
                Some(js_sys::Uint8Array::new(&buffer))
            };
            if let Some(bytes) = fetched.await {
                fonts.push(&bytes);
            } else {
                self.set_message(tr!("Could not load {url}", url = url));
                return None;
            }
        }
        *self.fonts.borrow_mut() = Some(fonts.clone());
        Some(fonts)
    }

    /// Start showing text documents as their printed pages, once: the print module and the fonts
    /// are fetched the first time a text document is on screen (`doc/page-model.md` decision 3).
    fn load_pages(&self) {
        let can = web_sys::window()
            .and_then(|window| js_sys::Reflect::get(&window, &"grindPrint".into()).ok())
            .is_some_and(|loader| loader.is_function());
        if !can || self.pages_asked.replace(true) {
            return;
        }
        let Some(shell) = SHELL.with(|shell| shell.borrow().clone()) else {
            return;
        };
        wasm_bindgen_futures::spawn_local(async move {
            let Some(fonts) = shell.fonts().await else {
                return;
            };
            let Some(module) = shell.print_module().await else {
                return;
            };
            let setter = js_sys::Reflect::get(&module, &"pages_in_turns".into())
                .and_then(JsCast::dyn_into::<js_sys::Function>);
            match setter {
                Ok(setter) => {
                    shell.text.attach(setter, fonts);
                    shell.set_message(String::new());
                }
                Err(error) => web_sys::console::error_1(&error),
            }
        });
    }

    /// The print module (`ui_web_print`), loaded by `index.html`'s `grindPrint` on first use.
    async fn print_module(&self) -> Option<JsValue> {
        let window = web_sys::window()?;
        let loader: js_sys::Function = js_sys::Reflect::get(&window, &"grindPrint".into())
            .ok()?
            .dyn_into()
            .ok()?;
        let promise: js_sys::Promise = loader.call0(&window).ok()?.dyn_into().ok()?;
        if let Ok(module) = JsFuture::from(promise).await {
            // It is a program of its own, which starts in English.
            let language = settings::load()
                .value("language")
                .unwrap_or_default()
                .to_owned();
            if let Some(catalogue) = grind_open::catalogue(&language)
                && let Ok(speak) = js_sys::Reflect::get(&module, &"speak".into())
                && let Some(speak) = speak.dyn_ref::<js_sys::Function>()
            {
                let _ = speak.call1(&JsValue::NULL, &catalogue.into());
            }
            Some(module)
        } else {
            self.set_message(tr!("Could not load the PDF module").to_owned());
            None
        }
    }

    /// The document on paper, three ways — one typesetting for all of them, in the print module.
    async fn paper(self: Rc<Self>, what: Paper) {
        if self.mode.get() == Mode::Welcome {
            return;
        }
        let Some(fonts) = self.fonts().await else {
            return;
        };
        let Some(module) = self.print_module().await else {
            return;
        };
        let bytes = if self.mode.get() == Mode::Sheet {
            self.sheet.save_bytes(grind_sheet::Form::Flat).ok()
        } else {
            self.text.app.save_bytes(grind_text::Form::Flat).ok()
        };
        let Some(document) = bytes else {
            return self.set_message(tr!("Could not put the document on paper").to_owned());
        };
        let document = js_sys::Uint8Array::from(document.as_slice());
        let stem = std::path::Path::new(&self.document_name())
            .file_stem()
            .map_or_else(
                || "untitled".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            );
        let call = |name: &str, args: &js_sys::Array| -> Result<JsValue, JsValue> {
            let function: js_sys::Function =
                js_sys::Reflect::get(&module, &name.into())?.dyn_into()?;
            function.apply(&JsValue::NULL, args)
        };
        let get = |value: &JsValue, name: &str| js_sys::Reflect::get(value, &name.into());
        match what {
            Paper::Preview => {
                let ratio = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
                // 96 dpi at 100%, times the screen's density: a page at its printed size, sharp.
                let scale = 96.0 / 72.0 * ratio;
                let args = js_sys::Array::of3(&document, &fonts, &scale.into());
                match call("preview", &args) {
                    Ok(pages) => self.preview(&js_sys::Array::from(&pages), ratio),
                    Err(error) => {
                        self.set_message(tr!("Could not preview: {why}", why = said_by(&error)));
                    }
                }
            }
            Paper::Export(_) | Paper::Print => {
                let choice = match what {
                    Paper::Export(choice) => choice,
                    _ => 0,
                };
                let args =
                    js_sys::Array::of4(&document, &stem.clone().into(), &choice.into(), &fonts);
                let printed = call("export_pdf", &args);
                let pdf = printed
                    .as_ref()
                    .ok()
                    .and_then(|p| get(p, "pdf").ok())
                    .map(|bytes| js_sys::Uint8Array::new(&bytes).to_vec());
                let summary = printed
                    .as_ref()
                    .ok()
                    .and_then(|p| get(p, "summary").ok()?.as_string())
                    .unwrap_or_default();
                let Some(pdf) = pdf else {
                    return self.set_message(tr!(
                        "Could not export: {why}",
                        why = printed.as_ref().err().map_or_default(said_by)
                    ));
                };
                if what == Paper::Print {
                    if Self::open_pdf(&pdf).is_err() {
                        self.set_message(tr!("The browser would not open the PDF").to_owned());
                    }
                    return;
                }
                let name = format!("{stem}.pdf");
                match self.download(&name, &pdf) {
                    Ok(()) => self.set_message(tr!(
                        "Saved {name} — {summary}",
                        name = name,
                        summary = summary
                    )),
                    Err(_) => {
                        self.set_message(tr!(
                            "The browser refused to download {name}",
                            name = name
                        ));
                    }
                }
            }
        }
    }

    /// The selected chart, else the last, handed to a download as a picture: the print module
    /// has the font stack that draws one.
    async fn save_chart(self: Rc<Self>, ending: &'static str) {
        let Some((sheet, index)) = self.sheet.chart_to_save() else {
            return self.set_message(tr!("This sheet has no chart").to_owned());
        };
        let Some(fonts) = self.fonts().await else {
            return;
        };
        let Some(module) = self.print_module().await else {
            return;
        };
        let Ok(document) = self.sheet.save_bytes(grind_sheet::Form::Flat) else {
            return self.set_message(tr!("Could not save the chart").to_owned());
        };
        let document = js_sys::Uint8Array::from(document.as_slice());
        let picture = js_sys::Reflect::get(&module, &"export_chart".into())
            .and_then(JsCast::dyn_into::<js_sys::Function>)
            .and_then(|function| {
                let index = (index as u32).into();
                let args = js_sys::Array::of5(
                    &document,
                    &(sheet as u32).into(),
                    &index,
                    &ending.into(),
                    &fonts,
                );
                function.apply(&JsValue::NULL, &args)
            });
        let get = |name: &str| js_sys::Reflect::get(picture.as_ref().ok()?, &name.into()).ok();
        let (Some(name), Some(bytes)) = (get("name").and_then(|n| n.as_string()), get("bytes"))
        else {
            return self.set_message(tr!(
                "Could not save the chart: {why}",
                why = picture.as_ref().err().map_or_default(said_by)
            ));
        };
        match self.download(&name, &js_sys::Uint8Array::new(&bytes).to_vec()) {
            Ok(()) => self.set_message(tr!("Saved {name} to your downloads", name = name)),
            Err(_) => self.set_message(tr!("The browser refused to download {name}", name = name)),
        }
    }

    /// Every page the print module rasterised, onto a canvas each.
    fn preview(&self, pages: &js_sys::Array, ratio: f64) {
        let count = pages.length();
        // Each of a spreadsheet's sheets has a paper of its own.
        let name = if self.mode.get() == Mode::Text {
            let paper = self.text.app.page().unwrap_or_default();
            let name = paper.iso_name().unwrap_or_else(|| tr!("custom").to_owned());
            format!(" · {name}")
        } else {
            String::new()
        };
        let pages_said = tr_n!("{count} page", "{count} pages", count as usize);
        (self.dom.preview_title).set_text_content(Some(&format!(
            "{} · {pages_said}{name}",
            tr!("Print preview")
        )));
        self.dom.preview_pages.set_inner_html("");
        for page in pages.iter() {
            let number = |name: &str| {
                js_sys::Reflect::get(&page, &name.into())
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0) as u32
            };
            let rgba = js_sys::Reflect::get(&page, &"rgba".into())
                .map_or_default(|bytes| js_sys::Uint8Array::new(&bytes).to_vec());
            let _ = self.put_page(number("width"), number("height"), &rgba, ratio);
        }
        self.previewing.set(true);
        self.set_message(String::new());
        let _ = self.show(self.mode.get());
    }

    fn put_page(&self, width: u32, height: u32, rgba: &[u8], ratio: f64) -> Result<(), JsValue> {
        let canvas: web_sys::HtmlCanvasElement = self
            .dom
            .document
            .create_element("canvas")?
            .dyn_into()
            .map_err(|_| JsValue::from_str("a canvas is not a canvas"))?;
        canvas.set_width(width);
        canvas.set_height(height);
        canvas.set_class_name("preview-page");
        let style = canvas.style();
        style.set_property("width", &format!("{}px", f64::from(width) / ratio))?;
        style.set_property("height", &format!("{}px", f64::from(height) / ratio))?;
        let context: web_sys::CanvasRenderingContext2d = canvas
            .get_context("2d")?
            .ok_or_else(|| JsValue::from_str("no 2d context"))?
            .dyn_into()
            .map_err(|_| JsValue::from_str("not a 2d context"))?;
        // A page is opaque — white paper under everything — so its premultiplied pixels are the
        // straight ones a canvas expects.
        let image = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(rgba),
            width,
            height,
        )?;
        context.put_image_data(&image, 0.0, 0.0)?;
        self.dom.preview_pages.append_child(&canvas)?;
        Ok(())
    }

    /// The PDF in a tab of its own, where the browser's viewer prints it.
    fn open_pdf(bytes: &[u8]) -> Result<(), JsValue> {
        let parts = js_sys::Array::new();
        parts.push(&js_sys::Uint8Array::from(bytes));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type("application/pdf");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
        window.open_with_url_and_target(&url, "_blank")?;
        Ok(())
    }

    /// The same read, for a picture to go below the caret's paragraph. The type is read from the
    /// bytes' signature (`grind_text::picture::mime`) rather than from the name, which a browser
    /// may get wrong or leave empty.
    /// A picked picture, inserted, or put in place of the one beside the caret.
    async fn load_image(self: Rc<Self>, file: File, replace: bool) {
        let name = file.name();
        let Ok(buffer) = JsFuture::from(file.array_buffer()).await else {
            return self.set_message(tr!("Could not read {name}", name = name));
        };
        let data = js_sys::Uint8Array::new(&buffer).to_vec();
        if replace {
            self.text.replace_picture(data);
        } else {
            self.text.insert_picture(data);
        }
    }

    /// Hand the selection to a download as delimited text. The name carries the dialect
    /// (`csv::Dialect::for_name`), so there are two verbs: a download names itself before it
    /// exists.
    fn export_csv(&self, extension: &str) {
        let stem = std::path::Path::new(&self.document_name())
            .file_stem()
            .map_or_else(
                || "untitled".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            );
        let name = format!("{stem}.{extension}");
        let Some(text) = self.sheet.export_csv(csv::Dialect::for_name(&name)) else {
            return;
        };
        match self.download(&name, text.as_bytes()) {
            Ok(()) => self.set_message(tr!("Saved {name} to your downloads", name = name)),
            Err(_) => self.set_message(tr!("The browser refused to download {name}", name = name)),
        }
    }

    /// A document named in the page's URL — `?doc=sample.fodt` — fetched and opened as if picked.
    /// A page cannot preload the file picker, so a document served beside the page has no other
    /// way in; `scripts/run.sh web` puts a sample in `dist/` and prints the URL. Either way the
    /// bytes reach `App::open_bytes`.
    ///
    /// While it loads the page shows no welcome pane (`index.html` marks it as opening before any
    /// script runs); once it is open or has failed, the mark comes off, and a page this one is
    /// embedded in is told which ([`tell_parent`]).
    async fn fetch(self: Rc<Self>, url: String) {
        let opened = self.fetch_and_open(&url).await;
        opening_over();
        match opened {
            Ok(mode) => tell_parent(&[
                ("type", "grind:opened".into()),
                ("name", self.name.borrow().as_str().into()),
                ("kind", mode.kind_name().into()),
            ]),
            Err(message) => {
                self.set_message(message.clone());
                tell_parent(&[("type", "grind:failed".into()), ("message", message.into())]);
            }
        }
    }

    /// [`Shell::fetch`]'s fetching and opening, and why it did not.
    async fn fetch_and_open(&self, url: &str) -> Result<Mode, String> {
        let window = web_sys::window().ok_or_else(|| tr!("No window").to_owned())?;
        let failed = || tr!("Could not load {url}", url = url);
        let response = match JsFuture::from(window.fetch_with_str(url)).await {
            Ok(response) => web_sys::Response::from(response),
            Err(_) => return Err(failed()),
        };
        if !response.ok() {
            return Err(format!("{url}: {} {}", response.status(), failed()));
        }
        let buffer = match response.array_buffer() {
            Ok(promise) => JsFuture::from(promise).await,
            Err(error) => Err(error),
        };
        let buffer = buffer.map_err(|_| failed())?;
        self.open(
            document_name(url),
            &js_sys::Uint8Array::new(&buffer).to_vec(),
        )
        .await
    }

    /// Bytes in, and the pane that can show them. **The kind decides, not the extension**
    /// (`grind_core::kind`): both readers are tolerant, and a spreadsheet handed to the text
    /// reader would be an empty document rather than an error.
    async fn open(&self, name: String, bytes: &[u8]) -> Result<Mode, String> {
        self.open_from(name, bytes, save::Backend::Local).await
    }

    /// [`Shell::open`], saying where Save will put it. Answers the pane it opened in, or why it
    /// did not, which the status bar says either way.
    async fn open_from(
        &self,
        name: String,
        bytes: &[u8],
        backend: save::Backend,
    ) -> Result<Mode, String> {
        let unopened = tr!("{name} was not opened", name = name);
        if !self.may_replace(&tr!("Open {name}", name = name)) {
            return Err(unopened);
        }
        let given_up = || {
            self.set_message(unopened.clone());
            unopened.clone()
        };
        // One at a time: this one would arrive in the middle of the other.
        let waiting = self.opening.begin(&name).ok_or_else(given_up)?;
        let imported = waiting.import(bytes).await.map_err(|_| given_up())?;
        // An import arrives as the flat ODF document it became, under the name it will
        // be saved as.
        let (name, bytes, imported) = match imported {
            Some(Ok(imported)) => (
                imported.name,
                Cow::Owned(imported.odf),
                Some((imported.warning, imported.report)),
            ),
            Some(Err(error)) => {
                self.set_message(error.clone());
                return Err(error);
            }
            None => (name, Cow::Borrowed(bytes), None),
        };
        let bytes = &*bytes;
        let opened = match grind_open::kind(&name, bytes) {
            Some(DocumentKind::Spreadsheet) => {
                let read = waiting.read_sheet(&name, bytes).await;
                let read = read.map_err(|_| given_up())?;
                self.sheet.hold(read).map(|()| Mode::Sheet)
            }
            Some(DocumentKind::Text) => self.text.open(&name, bytes).map(|()| Mode::Text),
            // A presentation is a document type this suite reserves and does not have
            // (`doc/suite.md`); anything else is not an ODF document at all.
            other => Err(if let Some(kind) = other {
                tr!(
                    "{name} is a {kind} — grind does not open those",
                    name = name,
                    kind = format!("{kind:?}")
                )
            } else {
                tr!("{name} is not an OpenDocument file", name = name)
            }),
        };
        // Closed, the dialog hands the focus back; the document takes it after.
        drop(waiting);
        match opened {
            Ok(mode) => {
                // A server's document is kept by the server, not copied into this browser.
                if !matches!(backend, save::Backend::Remote { .. }) {
                    recent::note(&name, bytes);
                }
                let backend = backend.for_document(mode, &name, imported.is_some());
                let message = tr!("Opened {name}", name = name);
                let cut = match mode {
                    Mode::Sheet => self.sheet.app.is_cut_short(),
                    Mode::Text => self.text.app.is_cut_short(),
                    Mode::Welcome => false,
                };
                let cut = cut.then(|| grind_open::cut_short(&name));
                self.arrived(mode, name, backend, message);
                if let Some((warning, report)) = imported {
                    self.adopt_import(warning, report);
                } else {
                    self.show_import_notice(cut.as_deref());
                }
                Ok(mode)
            }
            // Tolerance is the reader's job, not the shell's: if the core will not take it,
            // saying why is all there is to do.
            Err(error) => {
                self.set_message(error.clone());
                Err(error)
            }
        }
    }

    /// The user guide, read-only, in the text pane. Not a recent document: it is always here.
    fn open_guide(&self) {
        let name = grind_open::USER_GUIDE_NAME;
        match self.text.open_read_only(name, grind_open::USER_GUIDE) {
            Ok(()) => self.arrived(
                Mode::Text,
                name.to_owned(),
                save::Backend::Local,
                tr!("The user guide is read-only").to_owned(),
            ),
            Err(error) => self.set_message(error),
        }
    }

    /// Everything a document that has just been read into its pane changes in the chrome.
    fn arrived(&self, mode: Mode, name: String, backend: save::Backend, message: String) {
        self.drop_draft();
        self.lives_in(backend);
        self.saved.set(None);
        self.versions.borrow_mut().clear();
        *self.name.borrow_mut() = name;
        // A document arriving closes the code view: what is on screen is a projection of the
        // document that just went away. Its import report goes with it.
        *self.source.borrow_mut() = None;
        *self.import_report.borrow_mut() = None;
        self.show_import_notice(None);
        if let Err(error) = self.show(mode) {
            web_sys::console::error_1(&error);
        }
        self.set_message(settings::load().notice().unwrap_or(message));
        // The language is the person's remembered choice, or the document's own — and its
        // dictionary is fetched the first time it is wanted.
        spelling::spawn(mode.kind(), false);
    }

    fn download(&self, name: &str, bytes: &[u8]) -> Result<(), JsValue> {
        let parts = js_sys::Array::new();
        parts.push(&js_sys::Uint8Array::from(bytes));
        let blob = web_sys::Blob::new_with_u8_array_sequence(&parts)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;

        let anchor: HtmlAnchorElement = self
            .dom
            .document
            .create_element("a")?
            .dyn_into()
            .map_err(|_| JsValue::from_str("an anchor is not an anchor"))?;
        anchor.set_href(&url);
        anchor.set_download(name);
        anchor.click();

        // The blob would otherwise be held until the tab closes.
        web_sys::Url::revoke_object_url(&url)
    }

    /// One button a recent document on the welcome pane, each running `doc.recent:<n>`.
    fn fill_recent(&self) -> Result<(), JsValue> {
        let names = recent::names();
        self.dom.welcome_recent.set_hidden(names.is_empty());
        self.dom.welcome_recent_list.set_inner_html("");
        for (n, name) in names.iter().enumerate() {
            let button: HtmlButtonElement =
                self.dom.document.create_element("button")?.dyn_into()?;
            button.set_type("button");
            button.set_text_content(Some(name));
            button
                .dataset()
                .set("command", &format!("doc.recent:{n}"))?;
            self.dom.welcome_recent_list.append_child(&button)?;
        }
        Ok(())
    }

    fn document_name(&self) -> String {
        let name = self.name.borrow();
        if !name.is_empty() {
            return name.clone();
        }
        untitled(self.mode.get())
    }

    /// Whether another document may take the place of this one. **Asked first**: it is the one
    /// thing that throws a document away.
    fn may_replace(&self, what: &str) -> bool {
        !self.would_lose(self.mode.get())
            || confirm(&tr!(
                "{what}? Unsaved changes to the document you have will be lost.",
                what = what
            ))
    }

    /// A new document from one of `grind_open::STARTERS`, named after it until it is saved.
    fn start_from(&self, at: usize) {
        let Some(starter) = grind_open::STARTERS.get(at) else {
            return;
        };
        let mode = match starter.kind {
            DocumentKind::Spreadsheet => Mode::Sheet,
            _ => Mode::Text,
        };
        if !self.may_replace(tr!("Start a new document")) {
            return;
        }
        match starter.document(None) {
            Ok(bytes) => self.adopt(mode, starter.name, &bytes, starter.name),
            Err(error) => self.set_message(error),
        }
    }

    /// One card for each of `grind_open::STARTERS` on the welcome pane, each running
    /// `doc.starter:<n>`.
    fn fill_starters(&self) -> Result<(), JsValue> {
        let list: HtmlElement = element(&self.dom.document, "welcome-starters-list")?;
        for (n, starter) in grind_open::STARTERS.iter().enumerate() {
            let button: HtmlButtonElement =
                self.dom.document.create_element("button")?.dyn_into()?;
            button.set_type("button");
            button.set_class_name("welcome-card");
            button
                .dataset()
                .set("command", &format!("doc.starter:{n}"))?;
            for (class, text) in [
                ("welcome-card-title", starter_name(starter).as_str()),
                ("welcome-card-detail", grind_core::said(starter.detail)),
            ] {
                let span = self.dom.document.create_element("span")?;
                span.set_class_name(class);
                span.set_text_content(Some(text));
                button.append_child(&span)?;
            }
            list.append_child(&button)?;
        }
        Ok(())
    }

    /// Start a new, empty document of one kind — the welcome cards and their palette rows.
    /// **Written and read back**: a pane owns one `App` for the page's life (its observer
    /// registered once, every closure holding an `Rc`), so a new document has to go into that app,
    /// and `App::open_bytes` is the door that replaces one and clears its undo history. An
    /// `App::new_document` would be a capability every other shell owed the CLI (rule 4) for a
    /// case none has, since native shells open a window per document.
    fn new_document(&self, mode: Mode) {
        if !self.may_replace(tr!("Start a new document")) {
            return;
        }
        let Some((name, bytes)) = blank(mode) else {
            return;
        };
        match bytes {
            // Untitled, so a download names itself after the kind (`untitled`).
            Ok(bytes) => self.adopt(mode, &name, &bytes, ""),
            Err(error) => self.set_message(error),
        }
    }

    /// Close the document and go back to the welcome pane. The pane is left with an empty one, so
    /// nothing of the closed document is still there to ask about or to come back to.
    fn close_document(self: &Rc<Self>) {
        let mode = self.mode.get();
        let Some((name, Ok(bytes))) = blank(mode) else {
            return;
        };
        let closing = self.document_name();
        if self.would_lose(mode)
            && !confirm(&tr!(
                "Close {closing}? The changes you have not saved will be lost.",
                closing = closing
            ))
        {
            return;
        }
        self.show_import_notice(None);
        *self.import_report.borrow_mut() = None;
        self.adopt(mode, &name, &bytes, "");
        if let Err(error) = self.show(Mode::Welcome) {
            web_sys::console::error_1(&error);
        }
        self.set_message(tr!("Closed {closing}", closing = closing));
        if self.offers.borrow().is_some() {
            // Somebody else may have added to it since it was last listed.
            spawn_local({
                let shell = self.clone();
                async move { shell.refresh_library().await }
            });
        }
    }

    /// The tape's lines as a new spreadsheet, the way a new one arrives, downloading as
    /// `tape.fods`.
    fn open_tape_sheet(&self) {
        let Some(doc) = self.tape.promote() else {
            return;
        };
        let bytes = match grind_sheet::write_bytes(&doc, Form::Flat) {
            Ok(bytes) => bytes,
            Err(error) => return self.set_message(error.to_string()),
        };
        if !self.may_replace(tr!("Open the tape as a new spreadsheet")) {
            return;
        }
        self.tape.close();
        self.adopt(Mode::Sheet, "tape.fods", &bytes, "tape.fods");
    }

    /// `bytes` open in `mode`'s pane as a document that is no file yet, named `name` for the
    /// pane and `download` for Save — empty for one named after its kind.
    fn adopt(&self, mode: Mode, name: &str, bytes: &[u8], download: &str) {
        let Some(kind) = mode.kind() else { return };
        let opened = match mode {
            Mode::Sheet => self.sheet.open(name, bytes),
            _ => self.text.open(name, bytes),
        };
        if let Err(error) = opened {
            return self.set_message(error);
        }
        download.clone_into(&mut self.name.borrow_mut());
        self.drop_draft();
        self.lives_in(save::Backend::Local);
        self.saved.set(None);
        self.versions.borrow_mut().clear();
        // Both readings close with the document they were of.
        *self.source.borrow_mut() = None;
        *self.problems.borrow_mut() = None;
        if let Err(error) = self.show(mode) {
            web_sys::console::error_1(&error);
        }
        self.set_message(String::new());
        spelling::spawn(Some(kind), false);
    }
}

/// An empty document for `mode`'s pane, and the name it goes under; none for the welcome pane.
fn blank(mode: Mode) -> Option<(String, Result<Vec<u8>, String>)> {
    match mode {
        Mode::Sheet => Some((
            untitled(mode),
            grind_sheet::write_bytes(&grind_sheet::Document::default(), Form::Flat)
                .map_err(|error| error.to_string()),
        )),
        Mode::Text => Some((
            untitled(mode),
            grind_text::write_bytes(&grind_text::Document::default(), Form::Flat)
                .map_err(|error| error.to_string()),
        )),
        Mode::Welcome => None,
    }
}

/// What `grind serve` adds (`server.rs`). Nothing here runs unless its probe answered.
impl Shell {
    /// Ask for a server, and open its document `linked` when the page's URL names one.
    async fn probe(self: Rc<Self>, linked: Option<String>) {
        let opening = linked.is_some();
        match server::probe().await {
            Ok(Some(offers)) => {
                *self.offers.borrow_mut() = Some(offers);
                if let Err(error) = keep_saying_it_is_open(&self) {
                    web_sys::console::error_1(&error);
                }
                self.refresh_saving();
                self.dom.welcome_hint.set_text_content(Some(tr!(
                    "Or drop a file anywhere on this page. A document from this server is saved \
                     back to it; anything else stays in this tab until you save it to the server."
                )));
                self.refresh_library().await;
                if let Some(id) = linked {
                    self.clone().open_linked(&id).await;
                }
            }
            Ok(None) if linked.is_some() => {
                self.set_message(tr!("There is no server here to open that link from").to_owned());
            }
            Ok(None) => {}
            Err(skew) => self.set_message(skew),
        }
        if opening {
            opening_over();
        }
    }

    async fn open_linked(self: Rc<Self>, id: &str) {
        let doc = self.library.borrow().iter().find(|d| d.id == id).cloned();
        match doc {
            Some(doc) => self.open_remote(doc).await,
            None => {
                self.set_message(
                    tr!("The document this link opens is gone from the server").to_owned(),
                );
            }
        }
    }

    /// The open document's address, for somebody else who can reach this server.
    fn copy_link(&self) {
        let Some((id, _)) = self.remote() else {
            return;
        };
        let Some(page) = web_sys::window().and_then(|w| w.location().href().ok()) else {
            return;
        };
        let link = link_to(&page, &id);
        match clipboard() {
            Some(clipboard) => {
                let _ = clipboard.write_text(&link);
                self.set_message(tr!("Copied {link}", link = link));
            }
            // Without the clipboard, the link is still there to be read.
            None => self.set_message(link),
        }
    }

    /// List the server's documents again. Never inside [`Shell::undisturbed`], where the next thing
    /// asked for would be refused until the list is there.
    async fn refresh_library(&self) {
        if self.offers.borrow().is_none() {
            return;
        }
        match server::list().await {
            Ok(docs) => *self.library.borrow_mut() = docs,
            Err(error) => self.set_message(tr!("The server's documents: {error}", error = error)),
        }
        let shown = match self.mode.get() {
            Mode::Welcome => self.fill_library(),
            _ => Ok(()),
        };
        if let Err(error) = shown.and_then(|()| self.fill_open_from()) {
            web_sys::console::error_1(&error);
        }
    }

    /// Open…, with a server: a file of this computer, or a document of the server's.
    fn ask_where_from(self: &Rc<Self>) {
        self.dom.open_from_filter.set_value("");
        let shown = self
            .fill_open_from()
            .and_then(|()| self.dom.open_from.show_modal());
        if let Err(error) = shown {
            web_sys::console::error_1(&error);
        }
        let shell = self.clone();
        spawn_local(async move { shell.refresh_library().await });
    }

    /// The server's documents whose name holds what the dialog's field says.
    fn fill_open_from(&self) -> Result<(), JsValue> {
        let needle = self.dom.open_from_filter.value().trim().to_lowercase();
        let library = self.library.borrow();
        let list = &self.dom.open_from_list;
        list.set_inner_html("");
        for (n, doc) in library.iter().enumerate() {
            if doc.name.to_lowercase().contains(&needle) {
                list.append_child(&*self.library_button(n, doc)?)?;
            }
        }
        if list.child_element_count() == 0 {
            list.set_text_content(Some(if library.is_empty() {
                tr!("No documents yet.")
            } else {
                tr!("No document has that in its name.")
            }));
        }
        Ok(())
    }

    /// A document of the library as a button that opens it.
    fn library_button(&self, n: usize, doc: &server::Doc) -> Result<HtmlButtonElement, JsValue> {
        let button: HtmlButtonElement = self.dom.document.create_element("button")?.dyn_into()?;
        button.set_type("button");
        button.set_text_content(Some(&doc.name));
        button
            .dataset()
            .set("command", &format!("server.open:{n}"))?;
        Ok(button)
    }

    /// One button a document on the server, each running `server.open:<n>`.
    fn fill_library(&self) -> Result<(), JsValue> {
        let library = self.library.borrow();
        self.dom
            .welcome_server
            .set_hidden(self.offers.borrow().is_none());
        let settings = settings::load();
        let who = (self.offers.borrow().as_ref())
            .and_then(|offers| offers.who.line(settings.value("identity.name")));
        self.dom.welcome_server_who.set_hidden(who.is_none());
        self.dom.welcome_server_who.set_text_content(who.as_deref());
        self.dom.welcome_server_list.set_inner_html("");
        let found = self.found.borrow();
        self.dom.welcome_server_found.set_hidden(found.is_none());
        self.dom.welcome_server_back.set_hidden(found.is_none());
        if let Some(found) = &*found {
            self.dom
                .welcome_server_found
                .set_text_content(Some(&found.summary));
            return self.fill_found(&found.places);
        }
        if library.is_empty() {
            let empty = self.dom.document.create_element("p")?;
            empty.set_class_name("welcome-server-empty");
            empty.set_text_content(Some(tr!(
                "No documents yet — start one above, then save it to the server."
            )));
            self.dom.welcome_server_list.append_child(&empty)?;
        }
        // The top's own documents first, then each folder's under its name.
        let folder_of = |doc: &server::Doc| {
            let (folder, _) = doc.name.rsplit_once('/').unwrap_or(("", ""));
            folder.to_owned()
        };
        let mut folders: Vec<String> = library.iter().map(folder_of).collect();
        folders.sort();
        folders.dedup();
        for folder in folders {
            if !folder.is_empty() {
                self.library_heading(&folder)?;
            }
            for (n, doc) in library.iter().enumerate() {
                if folder_of(doc) == folder {
                    let button = self.library_button(n, doc)?;
                    button.set_text_content(doc.name.rsplit('/').next());
                    self.dom.welcome_server_list.append_child(&button)?;
                }
            }
        }
        Ok(())
    }

    fn library_heading(&self, text: &str) -> Result<(), JsValue> {
        let heading = self.dom.document.create_element("h3")?;
        heading.set_class_name("welcome-server-folder");
        heading.set_text_content(Some(text));
        self.dom.welcome_server_list.append_child(&heading)?;
        Ok(())
    }

    /// The places found, under the name of the document each is in: `server.place:<n>` opens it
    /// there.
    fn fill_found(&self, places: &[server::Place]) -> Result<(), JsValue> {
        let mut under = "";
        for (n, place) in places.iter().enumerate() {
            if place.id != under {
                self.library_heading(&place.name)?;
                under = &place.id;
            }
            let button: HtmlButtonElement =
                self.dom.document.create_element("button")?.dyn_into()?;
            button.set_type("button");
            let text = match place.at.as_str() {
                "" => place.says.clone(),
                at => format!("{at} — {}", place.says),
            };
            button.set_text_content(Some(&text));
            button
                .dataset()
                .set("command", &format!("server.place:{n}"))?;
            self.dom.welcome_server_list.append_child(&button)?;
        }
        Ok(())
    }

    /// List `found` in the library pane, or the library itself again.
    fn show_found(&self, found: Option<server::Found>) {
        *self.found.borrow_mut() = found;
        if let Err(error) = self.fill_library() {
            web_sys::console::error_1(&error);
        }
    }

    /// Search the library for what its field says; nothing in it is the library itself.
    async fn search_library(self: Rc<Self>) {
        let field = &self.dom.welcome_server_search;
        let query = field.value().trim().to_owned();
        if query.is_empty() {
            return self.show_found(None);
        }
        let found = server::search(&query).await;
        // An answer to what the field no longer says is for nobody.
        if field.value().trim() != query {
            return;
        }
        match found {
            Ok(found) => self.show_found(Some(found)),
            Err(why) => self.set_message(tr!("Not searched: {why}", why = why)),
        }
    }

    async fn check_library(self: Rc<Self>) {
        self.set_message(tr!("Checking every document…").to_owned());
        match server::lint().await {
            Ok(found) => {
                self.set_message(found.summary.clone());
                self.show_found(Some(found));
            }
            Err(why) => self.set_message(tr!("Not checked: {why}", why = why)),
        }
    }

    /// The palette's server rows: the verbs that apply, the library, and the open document's
    /// versions once they were asked for.
    fn server_entries(&self, query: &str, welcome: bool) -> Vec<Entry> {
        let Some(offers) = self.offers.borrow().clone() else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        if welcome {
            entries.extend(command::filter(command::SERVER_LIBRARY, query));
        }
        if !welcome && self.remote().is_some() {
            entries.extend(command::filter(command::SERVER_LINKED, query));
            if offers.history {
                entries.extend(command::filter(command::SERVER_HISTORY, query));
            }
        }
        let needle = query.trim().to_lowercase();
        if welcome || !needle.is_empty() {
            for (n, doc) in self.library.borrow().iter().enumerate() {
                let title = tr!("Open {name}", name = doc.name);
                if title.to_lowercase().contains(&needle) {
                    entries.push(Entry::target(format!("server.open:{n}"), title, "Server"));
                }
            }
        }
        for (n, version) in self.versions.borrow().iter().enumerate() {
            let described = server::describe(version);
            for (id, verb) in [
                ("server.version", tr!("Version")),
                ("server.restore", tr!("Restore")),
            ] {
                let title = format!("{verb}: {described}");
                if title.to_lowercase().contains(&needle) {
                    entries.push(Entry::target(format!("{id}:{n}"), title, "Server"));
                }
            }
        }
        entries
    }

    /// The open document's place on the server, if it has one.
    fn remote(&self) -> Option<(String, String)> {
        match &*self.backend.borrow() {
            save::Backend::Remote { id, etag, .. } => Some((id.clone(), etag.clone())),
            save::Backend::Local | save::Backend::Disk(_) => None,
        }
    }

    /// The rows that carry an index: a library document, a version, a restore.
    fn run_server(self: &Rc<Self>, id: &str) {
        let Some((verb, n)) = id.split_once(':') else {
            return;
        };
        let Ok(n) = n.parse::<usize>() else { return };
        match verb {
            "server.open" => {
                let doc = self.library.borrow().get(n).cloned();
                match doc {
                    Some(doc) => spawn_local(self.clone().open_remote(doc)),
                    None => self.set_message(tr!("That document is no longer listed").to_owned()),
                }
            }
            "server.place" => {
                let place = (self.found.borrow().as_ref()).and_then(|f| f.places.get(n).cloned());
                if let Some(place) = place {
                    spawn_local(self.clone().open_place(place));
                }
            }
            "server.version" | "server.restore" => {
                let version = self.versions.borrow().get(n).cloned();
                let Some(version) = version else { return };
                match verb {
                    "server.version" => spawn_local(self.clone().open_version(version)),
                    _ => spawn_local(self.clone().restore_version(version)),
                }
            }
            _ => {}
        }
    }

    async fn open_remote(self: Rc<Self>, doc: server::Doc) {
        self.open_by_id(doc.id, doc.name).await;
    }

    /// Whether the document is open now.
    async fn open_by_id(&self, id: String, name: String) -> bool {
        match server::get(&id).await {
            Ok((bytes, etag)) => {
                let base = Some(bytes.as_slice().into());
                self.open_from(name, &bytes, save::Backend::Remote { id, etag, base })
                    .await
                    .is_ok()
            }
            Err(refused) => {
                self.set_message(format!("{name}: {}", refused.why()));
                false
            }
        }
    }

    /// Open the document a place is in, with the place selected.
    async fn open_place(self: Rc<Self>, place: server::Place) {
        if self.open_by_id(place.id, place.name).await {
            self.problem_clicked(&place.at);
        }
    }

    /// Delete the document from the server. What is on screen stays, as a document of this tab.
    async fn delete_remote(self: Rc<Self>) {
        let Some((id, etag)) = self.remote() else {
            return;
        };
        let name = self.document_name();
        if !confirm(&tr!(
            "Delete {name} from the server? It stays open here until you close the tab.",
            name = name
        )) {
            return;
        }
        let deleted = self.undisturbed(async {
            let deleted = server::delete(&id, &etag).await;
            if deleted.is_ok() {
                self.lives_in(save::Backend::Local);
                self.nowhere_saved();
                self.versions.borrow_mut().clear();
                self.set_message(tr!("Deleted {name} from the server", name = name));
            }
            deleted
        });
        match deleted.await {
            Some(Ok(())) => self.refresh_library().await,
            Some(Err(server::Refused::Stale)) => self.set_message(tr!(
                "Somebody saved {name} since you opened it, so it was not deleted",
                name = name
            )),
            Some(Err(server::Refused::Gone)) => self.gone(tr!("somebody")),
            Some(Err(server::Refused::Said(why))) => {
                self.set_message(tr!("Not deleted: {why}", why = why));
            }
            None => self.set_message(tr!("Still busy with the server; try again").to_owned()),
        }
    }

    /// Fetch the open document's versions, then show them in the palette.
    async fn history(self: Rc<Self>) {
        let Some((id, _)) = self.remote() else {
            return;
        };
        match server::history(&id).await {
            Ok(versions) if versions.is_empty() => {
                self.set_message(
                    tr!("The server has no earlier versions of this document").to_owned(),
                );
            }
            Ok(versions) => {
                *self.versions.borrow_mut() = versions;
                self.open_palette_with(&format!("{}: ", tr!("Version")));
            }
            Err(why) => self.set_message(tr!("Earlier versions: {why}", why = why)),
        }
    }

    /// An earlier version, opened as a document of this tab: saving it downloads it, and putting
    /// it back is Restore.
    async fn open_version(self: Rc<Self>, version: server::Version) {
        let Some((id, _)) = self.remote() else {
            return;
        };
        let name = server::version_name(&self.document_name(), &version.rev);
        match server::at(&id, &version.rev).await {
            Ok(bytes) => {
                let _ = self.open_from(name, &bytes, save::Backend::Local).await;
            }
            Err(why) => self.set_message(format!("{name}: {why}")),
        }
    }

    async fn restore_version(self: Rc<Self>, version: server::Version) {
        let Some((id, etag)) = self.remote() else {
            return;
        };
        let name = self.document_name();
        if !confirm(&tr!(
            "Put back {name} as it was at {version}? Unsaved changes here are replaced.",
            name = name,
            version = server::describe(&version)
        )) {
            return;
        }
        let work = self.undisturbed(self.restore_and_show(&id, &etag, &version.rev, &name));
        if work.await.is_none() {
            return self.set_message(tr!("Still busy with the server; try again").to_owned());
        }
        self.refresh_library().await;
    }

    async fn restore_and_show(&self, id: &str, etag: &str, rev: &str, name: &str) {
        let document = self.drafts.document();
        let edits = self.edits(self.mode.get());
        let restored = match server::restore(id, etag, rev).await {
            Ok(doc) => doc,
            Err(server::Refused::Stale) => {
                return self.set_message(tr!(
                    "Somebody saved {name} since you opened it; open it again to restore a version",
                    name = name
                ));
            }
            Err(refused) => {
                return self.set_message(tr!("Not restored: {why}", why = refused.why()));
            }
        };
        if self.drafts.document() != document {
            return;
        }
        // Agreed to before; what was typed since was not.
        self.saved.set(edits);
        match server::get(&restored.id).await {
            Ok((bytes, etag)) => {
                let backend = save::Backend::Remote {
                    id: restored.id,
                    etag,
                    base: Some(bytes.as_slice().into()),
                };
                let _ = self.open_from(restored.name.clone(), &bytes, backend).await;
                self.set_message(tr!("Restored {name}", name = restored.name));
            }
            Err(refused) => self.set_message(format!("{}: {}", restored.name, refused.why())),
        }
    }
}

/// Run a command from a pane — the same path a palette row and a toolbar button take.
///
/// A pane cannot hold an `Rc<Shell>` (a cycle that never drops), and `Shell::run` needs one
/// because pasting is asynchronous, so this reaches the live shell and hands the id over.
pub(crate) fn run_command(id: &str) {
    let shell = SHELL.with(|slot| slot.borrow().clone());
    if let Some(shell) = shell {
        shell.run(id);
    }
}

/// Reach the live shell from a pane — the chrome's actions belong to it, and a pane that
/// held an `Rc` to its owner would be a cycle that never drops.
pub(crate) fn with_shell(f: impl FnOnce(&Shell)) {
    let shell = SHELL.with(|slot| slot.borrow().clone());
    if let Some(shell) = shell {
        f(&shell);
    }
}

/// Reach the live shell *as an `Rc`*, for work that has to outlive the call — a fetch.
pub(crate) fn with_rc_shell(f: impl FnOnce(Rc<Shell>)) {
    let shell = SHELL.with(|slot| slot.borrow().clone());
    if let Some(shell) = shell {
        f(shell);
    }
}

/// Ask for a repaint the core will not send: a scroll, a selection, a resize — anything that
/// changes the picture without changing the document.
pub(crate) fn request_repaint(pending: &AtomicBool) {
    if !pending.swap(true, Ordering::SeqCst) {
        request_frame();
    }
}

/// Raises a repaint when a core changes, and schedules the frame that draws it.
///
/// [`Observer`] is `Send + Sync`, so this may not hold anything from the page — a wasm module
/// is single-threaded but the trait does not know that. It holds a flag instead, which
/// doubles as "a frame is already scheduled": an edit that notifies twice still repaints once.
struct Notifier(Arc<AtomicBool>, Arc<AtomicU64>);

impl Observer for Notifier {
    fn changed(&self) {
        self.1.fetch_add(1, Ordering::SeqCst);
        request_repaint(&self.0);
        sheet::recalculating::after_a_change();
    }
}

pub(crate) fn request_frame() {
    let Some(window) = web_sys::window() else {
        return;
    };
    // `once_into_js` hands the closure to JS and frees it after the call, which is what makes
    // a per-frame allocation acceptable.
    let callback = Closure::once_into_js(move || with_shell(Shell::refresh));
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

/// Repaint once, `ms` from now — the paint after a fade, which drops what faded.
pub(crate) fn refresh_after(ms: u64) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || with_shell(Shell::refresh));
    let ms = i32::try_from(ms).unwrap_or(i32::MAX);
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), ms);
}

/// Ask the reader a yes/no question, the one modal a page gets without building one. **`true` when
/// the browser will not ask**: a sandboxed frame without `allow-modals`, and every headless
/// runtime including `ui_web/smoke.js`'s, answer `confirm` with nothing, and refusing there would
/// be a button that silently does nothing. Reached through `Reflect`, since the typed binding
/// turns a missing `confirm`'s `undefined` into `false`, which must not be confused with Cancel.
fn confirm(question: &str) -> bool {
    let Some(window) = web_sys::window() else {
        return true;
    };
    let Ok(ask) = js_sys::Reflect::get(&window, &JsValue::from_str("confirm")) else {
        return true;
    };
    let Some(ask) = ask.dyn_ref::<js_sys::Function>() else {
        return true;
    };
    match ask.call1(&window, &JsValue::from_str(question)) {
        Ok(answer) => answer.as_bool().unwrap_or(true),
        Err(_) => true,
    }
}

/// The `localStorage` key the palette's [`grind_core::search::Lately`] is kept under.
const LATELY: &str = "grind.palette";

/// `localStorage`, if the browser keeps anything for this page.
/// What a promise or a call of the browser's was refused with, in its words.
pub(crate) fn said_by(error: &JsValue) -> String {
    let message = js_sys::Reflect::get(error, &"message".into()).ok();
    error
        .as_string()
        .or_else(|| message.and_then(|message| message.as_string()))
        .unwrap_or_else(|| format!("{error:?}"))
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn local(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

/// The palette's rows for `grind_open::STARTERS`: on the welcome pane all of them, elsewhere
/// those the query finds.
fn starter_name(starter: &grind_open::Starter) -> String {
    let title = grind_core::said(starter.title);
    if title == starter.title {
        sentence_case(title)
    } else {
        title.to_owned()
    }
}

/// A title as this page spells its own: only the first word capitalised, `Monthly Budget` as
/// `Monthly budget`.
fn sentence_case(title: &str) -> String {
    match title.split_once(' ') {
        Some((first, rest)) => format!("{first} {}", rest.to_lowercase()),
        None => title.to_owned(),
    }
}

fn starter_entries(query: &str, welcome: bool) -> Vec<Entry> {
    let query = query.trim().to_lowercase();
    if query.is_empty() && !welcome {
        return Vec::new();
    }
    grind_open::STARTERS
        .iter()
        .enumerate()
        .map(|(n, starter)| {
            (n, {
                let name = starter_name(starter);
                tr!("New from “{name}”", name = name)
            })
        })
        .filter(|(_, title)| title.to_lowercase().contains(&query))
        .map(|(n, title)| Entry::target(format!("doc.starter:{n}"), title, "Start"))
        .collect()
}

/// `navigator.clipboard`, if this browser has one.
///
/// Looked up by property rather than through `Navigator::clipboard`, which assumes it is
/// there — it is absent in some browsers and in every headless runtime, and calling a method
/// on `undefined` would throw out of wasm rather than come back as `None`.
fn clipboard() -> Option<web_sys::Clipboard> {
    let navigator = web_sys::window()?.navigator();
    let value = js_sys::Reflect::get(&navigator, &JsValue::from_str("clipboard")).ok()?;
    (!value.is_undefined() && !value.is_null()).then(|| value.unchecked_into())
}

/// Show a toolbar toggle as pressed or not.
///
/// `aria-pressed` rather than a class: it is what a screen reader reads, the stylesheet keys
/// off the same attribute, and there is then one answer to "is this on" rather than two.
pub(crate) fn set_pressed(document: &Document, id: &str, on: bool) {
    if let Some(button) = document.get_element_by_id(id) {
        let _ = button.set_attribute("aria-pressed", if on { "true" } else { "false" });
    }
}

/// Show the colour a swatch button would apply, in the bar under its glyph. `None` paints the
/// page's own text colour, which is what "no colour of its own" looks like.
pub(crate) fn set_swatch(document: &Document, id: &str, color: Option<&str>) {
    if let Some(bar) = document.get_element_by_id(id) {
        let _ = bar.set_attribute(
            "style",
            &match color {
                Some(hex) => format!("background:{hex}"),
                None => "background:currentColor".to_owned(),
            },
        );
    }
}

/// Point a `<select>` at one of its options, without firing `change` — this is the toolbar
/// *reporting* what the selection already is, not asking for it to change.
pub(crate) fn set_select(document: &Document, id: &str, value: &str) {
    if let Some(select) = document
        .get_element_by_id(id)
        .and_then(|e| e.dyn_into::<web_sys::HtmlSelectElement>().ok())
        && select.value() != value
    {
        select.set_value(value);
    }
}

pub(crate) fn element<T: JsCast>(document: &Document, id: &str) -> Result<T, JsValue> {
    document
        .get_element_by_id(id)
        .ok_or_else(|| JsValue::from_str(&format!("index.html is missing #{id}")))?
        .dyn_into::<T>()
        .map_err(|_| JsValue::from_str(&format!("#{id} is not the element this shell expects")))
}

/// Which ODF form to save under `name`: the one it asks for by the core's rule, else the one the
/// document was `opened` in, else flat.
pub(crate) fn form_of(name: &str, opened: Option<Form>) -> Form {
    Form::named_by(std::path::Path::new(name))
        .or(opened)
        .unwrap_or(Form::Flat)
}

pub(crate) fn js(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

// --- wiring ---

/// Every button in the chrome and either tool row. **All of them run a command id**: a button is a
/// way to say a verb, never a second implementation, which `every_button_names_a_command` checks.
fn wire_toolbar(shell: &Rc<Shell>) -> Result<(), JsValue> {
    // `(element id, command id, does it keep the focus)`. Opening is the one that keeps it:
    // the focus belongs in the file picker it just raised. Everything else hands the keyboard
    // straight back, or the next keystroke goes to a button instead of the document.
    const BUTTONS: &[(&str, &str, bool)] = &[
        ("open", "doc.open", true),
        // The welcome pane's three cards. They are in this table rather than wired on their own
        // for the rule the table exists to enforce: a button *says a verb*, and these three say
        // the same three the palette does.
        ("welcome-sheet", "doc.new-sheet", false),
        ("welcome-text", "doc.new-text", false),
        ("welcome-open", "doc.open", true),
        ("welcome-server-check", "server.check", true),
        ("welcome-server-back", "server.library", true),
        ("save", "doc.save", false),
        ("name", "doc.rename", false),
        ("close", "doc.close", false),
        ("undo", "doc.undo", false),
        ("redo", "doc.redo", false),
        ("message-undo", "doc.undo", false),
        ("message-freeze", "sheet.freeze-row", false),
        ("message-reread", "sheet.reread", false),
        ("error-cause", "sheet.error-cause", false),
        ("recalc", "sheet.recalc", false),
        // Keeps the focus: it belongs in the dialog's entry.
        ("tape-button", "sheet.tape", true),
        ("tape-open", "sheet.tape-open", false),
        ("tape-load", "sheet.tape-load", false),
        ("sheet-add", "sheet.add", false),
        ("numbers", "doc.locale", false),
        // Keeps the focus: it belongs in the palette the flag opens.
        ("spelling-picker", "spell.choose", true),
        ("s-bold", "style.bold", false),
        ("s-italic", "style.italic", false),
        ("s-underline", "style.underline", false),
        ("s-strike", "style.strike", false),
        ("s-align-left", "style.align-left", false),
        ("s-align-center", "style.align-center", false),
        ("s-align-right", "style.align-right", false),
        ("s-outdent", "style.indent-less", false),
        ("s-indent", "style.indent-more", false),
        ("s-wrap", "style.wrap", false),
        ("s-border", "style.border", false),
        ("s-bars", "bar.edit", true),
        ("s-fewer", "format.fewer", false),
        ("s-more", "format.more", false),
        ("t-bold", "char.bold", false),
        ("t-italic", "char.italic", false),
        ("t-underline", "char.underline", false),
        ("t-strike", "char.strike", false),
        ("t-clear", "char.clear", false),
        ("preview-export", "doc.export-pdf", false),
        ("preview-print", "doc.print-pdf", false),
        ("preview-close", "doc.print-preview", false),
        ("import-notice-details", "doc.import-report", false),
    ];
    for (id, command, keeps_focus) in BUTTONS {
        let button: HtmlButtonElement = element(&shell.dom.document, id)?;
        // **`click`, not `mousedown`**: Enter and Space on a focused button fire only `click`, and
        // this row must work without a pointer.
        let shell = shell.clone();
        let command = (*command).to_owned();
        let keeps_focus = *keeps_focus;
        listen(&button, "click", move |_: Event| {
            shell.swatches.close();
            shell.sheet.close_filter_menu();
            shell.run(&command);
            if !keeps_focus {
                let _ = shell.show(shell.mode.get());
            }
        })?;
        // Refusing the *press* is what keeps the button from taking the focus off the
        // document first, which is the reason `mousedown` was tempting above.
        keep_focus(&button)?;
    }

    // The summary: a click copies the total.
    let summary: HtmlElement = element(&shell.dom.document, "summary")?;
    let copying = shell.clone();
    listen(&summary, "click", move |_: Event| {
        if copying.mode.get() == Mode::Sheet {
            copying.run("edit.copy-total");
        }
    })?;
    // Where to open from: a click on either kind of button runs its command, and Return in the
    // field opens the first document left.
    let from = shell.clone();
    listen(&shell.dom.open_from, "click", move |event: Event| {
        let button = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest("button").ok().flatten());
        if let Some(button) = button {
            from.dom.open_from.close();
            if let Some(command) = button.get_attribute("data-command") {
                from.run(&command);
            }
        }
    })?;
    let finding = shell.clone();
    listen(&shell.dom.open_from_filter, "input", move |_: Event| {
        if let Err(error) = finding.fill_open_from() {
            web_sys::console::error_1(&error);
        }
    })?;
    let first = shell.clone();
    listen(
        &shell.dom.open_from_filter,
        "keydown",
        move |event: KeyboardEvent| {
            if event.key() == "Enter" {
                event.prevent_default();
                let button = first.dom.open_from_list.first_element_child();
                if let Some(button) = button.and_then(|b| b.dyn_into::<HtmlElement>().ok()) {
                    button.click();
                }
            }
        },
    )?;
    // The import notice's ×: closing it is the strip's own business, not a verb the palette has.
    let close: HtmlButtonElement = element(&shell.dom.document, "import-notice-close")?;
    let closing = shell.clone();
    listen(&close, "click", move |_: Event| {
        closing.show_import_notice(None);
        let _ = closing.show(closing.mode.get());
    })?;

    let properties: HtmlElement = element(&shell.dom.document, "properties")?;
    let setting = shell.clone();
    listen(&properties, "close", move |_: Event| {
        setting.properties_closed();
    })?;

    let preferences: HtmlElement = element(&shell.dom.document, "preferences")?;
    let preferring = shell.clone();
    listen(&preferences, "close", move |_: Event| {
        preferring.preferences_closed();
    })?;

    let pdf_options: HtmlElement = element(&shell.dom.document, "pdf-options")?;
    let exporting = shell.clone();
    listen(&pdf_options, "close", move |_: Event| {
        exporting.pdf_options_closed();
    })?;

    let currencies: HtmlElement = element(&shell.dom.document, "s-currencies")?;
    for (symbol, name) in grind_sheet::numfmt::CURRENCIES {
        let option = shell.dom.document.create_element("option")?;
        option.set_attribute("value", &sheet::currency_id(symbol))?;
        option.set_text_content(Some(&format!("{} ({symbol})", grind_core::said(name))));
        currencies.append_child(&option)?;
    }

    // The two `<select>`s are the same thing with more than two states, so they run the
    // command their chosen option names.
    for id in ["s-format", "t-block"] {
        let select: HtmlElement = element(&shell.dom.document, id)?;
        let shell = shell.clone();
        listen(&select, "change", move |event: Event| {
            let Some(select) = event
                .target()
                .and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok())
            else {
                return;
            };
            shell.run(&select.value());
            let _ = shell.show(shell.mode.get());
        })?;
    }

    shell.fill_starters()?;
    let starters: HtmlElement = element(&shell.dom.document, "welcome-starters-list")?;
    let on_starters = shell.clone();
    listen(&starters, "click", move |event: Event| {
        let command = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest("button").ok().flatten())
            .and_then(|t| t.dyn_into::<HtmlElement>().ok())
            .and_then(|button| button.dataset().get("command"));
        if let Some(command) = command {
            on_starters.run(&command);
        }
    })?;

    // The recent documents are made on every visit to the welcome pane, so their list listens
    // for them.
    let list = shell.dom.welcome_recent_list.clone();
    let on_list = shell.clone();
    listen(&list, "click", move |event: Event| {
        let command = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest("button").ok().flatten())
            .and_then(|t| t.dyn_into::<HtmlElement>().ok())
            .and_then(|button| button.dataset().get("command"));
        if let Some(command) = command {
            on_list.run(&command);
        }
    })?;

    let library = shell.dom.welcome_server_list.clone();
    let on_library = shell.clone();
    listen(&library, "click", move |event: Event| {
        let command = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|t| t.closest("button").ok().flatten())
            .and_then(|t| t.dyn_into::<HtmlElement>().ok())
            .and_then(|button| button.dataset().get("command"));
        if let Some(command) = command {
            on_library.run(&command);
        }
    })?;

    // Every search reads the whole library, so it waits for Return. An emptied field does not.
    let searching = shell.clone();
    listen(
        &shell.dom.welcome_server_search,
        "keydown",
        move |event: KeyboardEvent| {
            if event.key() == "Enter" {
                event.prevent_default();
                spawn_local(searching.clone().search_library());
            }
        },
    )?;
    let emptied = shell.clone();
    listen(
        &shell.dom.welcome_server_search,
        "input",
        move |_: Event| {
            if emptied.dom.welcome_server_search.value().is_empty() {
                emptied.show_found(None);
            }
        },
    )?;

    // The palette's own button is not a command: it opens the list of them.
    Ok(())
}

/// The palette: opening it, typing in it, and choosing a row.
///
/// Its own keys are handled here rather than in a keymap because they are the palette's, not
/// the document's — a list has Up, Down, Enter and Escape whatever is in it.
fn wire_palette(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let open = shell.clone();
    listen(&shell.dom.palette_open, "click", move |_: Event| {
        open.open_palette();
    })?;

    // Ctrl+K from anywhere, including from inside the panes' own key handlers, because this
    // listens on the document in the capture phase — a palette a pane could swallow would be
    // a palette that works in some places and not others.
    let keys = shell.clone();
    let listener = Closure::wrap(Box::new(move |event: KeyboardEvent| {
        let primary = event.ctrl_key() || event.meta_key();
        match event.key().as_str() {
            // Ctrl+F is the palette too, over a spreadsheet or a page: typing a word there lists the
            // cells or paragraphs holding it (`sheet::Ui::found`, `text::Ui::found`), where the browser's own find would only ever
            // see the cells that happen to be on screen.
            "f" | "F"
                if primary
                    && matches!(keys.mode.get(), Mode::Sheet | Mode::Text)
                    && !keys.palette.is_open() =>
            {
                event.prevent_default();
                event.stop_propagation();
                keys.open_palette();
            }
            "F1" if matches!(keys.mode.get(), Mode::Sheet | Mode::Text) => {
                event.prevent_default();
                event.stop_propagation();
                keys.run("doc.keys");
            }
            "k" | "K" if primary => {
                event.prevent_default();
                event.stop_propagation();
                if keys.palette.is_open() {
                    keys.close_palette();
                } else {
                    keys.open_palette();
                }
            }
            "Escape" if keys.palette.is_open() => {
                event.prevent_default();
                event.stop_propagation();
                keys.close_palette();
            }
            "Escape" if keys.swatches.is_open() => keys.swatches.close(),
            "Escape" if keys.sheet.is_filter_open() => keys.sheet.close_filter_menu(),
            _ => {}
        }
    }) as Box<dyn FnMut(KeyboardEvent)>);
    shell
        .dom
        .document
        .add_event_listener_with_callback_and_bool(
            "keydown",
            listener.as_ref().unchecked_ref(),
            true,
        )?;
    listener.forget();

    let typed = shell.clone();
    listen(&shell.palette.input, "input", move |_: Event| {
        let entries = typed.entries(&typed.palette.query());
        if let Err(error) = typed.palette.show(entries) {
            web_sys::console::error_1(&error);
        }
    })?;

    let moved = shell.clone();
    listen(
        &shell.palette.input,
        "keydown",
        move |event: KeyboardEvent| {
            let step = match event.key().as_str() {
                "ArrowDown" => 1,
                "ArrowUp" => -1,
                "Enter" => {
                    event.prevent_default();
                    if let Some(id) = moved.palette.chosen() {
                        moved.run_chosen(&id);
                    }
                    return;
                }
                _ => return,
            };
            event.prevent_default();
            let _ = moved.palette.step(step);
        },
    )?;

    // Pointing at the palette: hovering picks, pressing runs. `mousedown` rather than `click`,
    // so the row does not have to survive the input losing focus first.
    let list: HtmlElement = element(&shell.dom.document, "palette-list")?;
    let over = shell.clone();
    listen(&list, "mousemove", move |event: MouseEvent| {
        if let Some(index) = row_index(&event) {
            let _ = over.palette.pick(index);
        }
    })?;
    let hit = shell.clone();
    listen(&list, "mousedown", move |event: MouseEvent| {
        let Some(index) = row_index(&event) else {
            return;
        };
        event.prevent_default();
        let _ = hit.palette.pick(index);
        if let Some(id) = hit.palette.chosen() {
            hit.run_chosen(&id);
        }
    })?;

    // Clicking the backdrop closes it, which is what every overlay on the web does.
    let away = shell.clone();
    listen(&shell.palette.input, "blur", move |_: Event| {
        // Only when the pointer went somewhere else entirely — a click *inside* the list
        // refocuses through the handlers above.
        if away.palette.is_open() {
            away.close_palette();
        }
    })
}

fn row_index(event: &MouseEvent) -> Option<usize> {
    let target = event.target()?.dyn_into::<Element>().ok()?;
    target
        .closest("li")
        .ok()??
        .get_attribute("data-index")?
        .parse()
        .ok()
}

/// The colour grid: which button opens it, and what a pick means.
fn wire_swatches(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let owner = shell.clone();
    swatch::wire(&shell.swatches, move |target, hex| {
        match owner.mode.get() {
            Mode::Sheet => owner.sheet.set_color(&target, hex),
            Mode::Text => owner.text.set_color(&target, hex),
            // Both tool rows are off the bar on the welcome pane, so no swatch can be open over
            // it — and nothing to colour if one somehow were.
            Mode::Welcome => {}
        }
        let _ = owner.show(owner.mode.get());
    })?;

    // Every swatch button in either tool row, and which property its grid sets.
    for (id, target) in [
        ("s-color", "color"),
        ("s-fill", "fill"),
        ("t-color", "color"),
        ("t-highlight", "highlight"),
    ] {
        let button: HtmlButtonElement = element(&shell.dom.document, id)?;
        let shell = shell.clone();
        let target = target.to_owned();
        let anchor = button.clone();
        listen(&button, "click", move |_: Event| {
            if shell.swatches.target().as_deref() == Some(target.as_str()) {
                shell.swatches.close();
            } else if let Err(error) = shell.swatches.open(&anchor, target.clone()) {
                web_sys::console::error_1(&error);
            }
        })?;
        keep_focus(&button)?;
    }
    Ok(())
}

/// Stop a button taking the focus when it is pressed with the pointer.
///
/// The document being edited has to keep the keyboard: a toolbar that steals it leaves the
/// user typing into a button. Refusing `mousedown`'s default is the web's way to say so, and
/// it leaves `click` — and therefore the keyboard — untouched.
fn keep_focus(button: &HtmlButtonElement) -> Result<(), JsValue> {
    listen(button, "mousedown", move |event: MouseEvent| {
        event.prevent_default();
    })
}

/// Copy, cut and paste through the browser's own events — **the path Ctrl+C takes**, since a
/// `copy` event needs no permission. Listened for on the document, as the event fires at whatever
/// has the focus and both panes are `tabindex` divs.
fn wire_clipboard(shell: &Rc<Shell>, document: &Document) -> Result<(), JsValue> {
    // An edit in progress belongs to its `<input>`: the browser's own copy of a selected
    // formula is right, and ours would replace it with the cell underneath.
    let editing = |shell: &Shell| shell.mode.get() == Mode::Sheet && shell.sheet.is_editing();

    let copy = shell.clone();
    listen(document, "copy", move |event: ClipboardEvent| {
        if editing(&copy) || copy.palette.is_open() {
            return;
        }
        let (Some(data), Some(text)) = (event.clipboard_data(), copy.clipboard_text()) else {
            return;
        };
        event.prevent_default();
        let _ = data.set_data("text/plain", &text);
        if let Some(html) = copy.clipboard_html() {
            let _ = data.set_data("text/html", &html);
        }
    })?;

    let cut = shell.clone();
    listen(document, "cut", move |event: ClipboardEvent| {
        if editing(&cut) || cut.palette.is_open() {
            return;
        }
        let (Some(data), Some(text)) = (event.clipboard_data(), cut.clipboard_text()) else {
            return;
        };
        event.prevent_default();
        let _ = data.set_data("text/plain", &text);
        if let Some(html) = cut.clipboard_html() {
            let _ = data.set_data("text/html", &html);
        }
        cut.delete_selection();
    })?;

    let paste = shell.clone();
    listen(document, "paste", move |event: ClipboardEvent| {
        if editing(&paste) || paste.palette.is_open() {
            return;
        }
        let Some(data) = event.clipboard_data() else {
            return;
        };
        let text = data.get_data("text/plain").unwrap_or_default();
        let html = data
            .get_data("text/html")
            .ok()
            .filter(|html| !html.is_empty());
        if text.is_empty() && html.is_none() {
            return;
        }
        event.prevent_default();
        paste.paste_text(&text, html.as_deref());
    })
}

/// Dropping a document on the page opens it — the gesture a browser has and a file dialog is
/// the long way round. The same bytes reach `Shell::open` either way.
fn wire_dropping(shell: &Rc<Shell>, document: &Document) -> Result<(), JsValue> {
    let over = shell.clone();
    listen(document, "dragover", move |event: DragEvent| {
        // Without this the browser navigates to the file, which loses the page.
        event.prevent_default();
        over.dom.drop.set_hidden(false);
    })?;

    let left = shell.clone();
    listen(document, "dragleave", move |event: DragEvent| {
        // Only when the pointer left the *page*, not one element inside it.
        if event.related_target().is_none() {
            left.dom.drop.set_hidden(true);
        }
    })?;

    let dropped = shell.clone();
    listen(document, "drop", move |event: DragEvent| {
        event.prevent_default();
        dropped.dom.drop.set_hidden(true);
        let Some(data) = event.data_transfer() else {
            return;
        };
        let Some(file) = data.files().and_then(|files| files.get(0)) else {
            return;
        };
        // With a server, that is where Save puts a document.
        let handle = if dropped.offers.borrow().is_some() {
            None
        } else {
            disk::dropped(&data)
        };
        spawn_local(dropped.clone().load_dropped(file, handle));
    })
}

fn wire_file_input(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let input = shell.dom.file_input.clone();
    let shell = shell.clone();
    listen(&input, "change", move |_: Event| {
        let Some(file) = shell.dom.file_input.files().and_then(|files| files.get(0)) else {
            return;
        };
        // Reading a file is a promise; nothing else in this shell is async. A pick is spent on
        // the file it picked: the next one is a document unless a picker says otherwise.
        match shell.pick.replace(Pick::Document) {
            Pick::Document => spawn_local(shell.clone().load(file)),
            Pick::Csv | Pick::CsvWith => spawn_local(shell.clone().load_csv(file)),
            Pick::Image => spawn_local(shell.clone().load_image(file, false)),
            Pick::Replacement => spawn_local(shell.clone().load_image(file, true)),
            Pick::Markdown => spawn_local(shell.clone().load_markdown(file)),
            Pick::Tape => spawn_local(shell.clone().load_tape(file)),
        }
    })
}

/// Clicking a line of the code view selects what it projects. One listener on the pane, which is
/// rebuilt every repaint; `data-line` is what [`code::html`] wrote on each row.
fn wire_code(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let pane = shell.dom.code_pane.clone();
    let shell = shell.clone();
    listen(&pane, "click", move |event: MouseEvent| {
        let Some(target) = event.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
            return;
        };
        let Some(line) = target
            .closest(".code-line")
            .ok()
            .flatten()
            .and_then(|row| row.get_attribute("data-line"))
            .and_then(|value| value.parse::<usize>().ok())
        else {
            return;
        };
        shell.source_clicked(line);
    })
}

/// Clicking a finding goes to its place. One listener on the pane, for `wire_code`'s reason;
/// `data-address` is what [`problems::html`] wrote — the address `grind lint` prints.
fn wire_problems(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let pane = shell.dom.problems_pane.clone();
    let shell = shell.clone();
    listen(&pane, "click", move |event: MouseEvent| {
        let Some(target) = event.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
            return;
        };
        let Some(address) = target
            .closest(".problem")
            .ok()
            .flatten()
            .and_then(|row| row.get_attribute("data-address"))
        else {
            return;
        };
        shell.problem_clicked(&address);
    })
}

fn wire_window(shell: &Rc<Shell>, window: &web_sys::Window) -> Result<(), JsValue> {
    // A resize changes how much fits and, for a document, where every line breaks — which
    // only a repaint can discover.
    let resize = shell.clone();
    listen(window, "resize", move |_: Event| {
        request_repaint(&resize.pending);
    })?;

    // A switch between light and dark while the page is open. The stylesheet follows by itself;
    // a colour the *document* chose is computed against the page it lands on (`ink.rs`), so it
    // has to be drawn again to follow.
    if let Ok(Some(scheme)) = window.match_media("(prefers-color-scheme: dark)") {
        let flip = shell.clone();
        listen(&scheme, "change", move |_: Event| {
            request_repaint(&flip.pending);
        })?;
    }

    // Full screen ends by the browser's own key as well as by the palette: focus mode ends with
    // it. Entering it moves the middle of the page, so the caret is centred again.
    let screen = shell.clone();
    listen(&shell.dom.document, "fullscreenchange", move |_: Event| {
        if !screen.focused.get() {
            return;
        }
        if screen.dom.document.fullscreen_element().is_none() {
            screen.toggle_focus();
        } else {
            screen.text.set_centred(true);
        }
    })?;

    // The browser's answer to "save before closing?". A page may ask for the prompt but not
    // word it, so there is nothing to phrase here.
    let unload = shell.clone();
    listen(window, "beforeunload", move |event: Event| {
        if !unload.would_lose(unload.mode.get()) {
            return;
        }
        event.prevent_default();
        // Chrome still wants the legacy property set as well.
        let _ = js_sys::Reflect::set(
            &event,
            &JsValue::from_str("returnValue"),
            &JsValue::from_str(""),
        );
    })
}

/// While the page is there, tell the server again and again which document it has open.
fn keep_saying_it_is_open(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let ticking = shell.clone();
    let tick = Closure::<dyn FnMut()>::new(move || ticking.say_it_is_open());
    window.set_interval_with_callback_and_timeout_and_arguments_0(
        tick.as_ref().unchecked_ref(),
        server::STILL_OPEN,
    )?;
    tick.forget();
    let leaving = shell.clone();
    listen(&window, "pagehide", move |_: Event| {
        // The browser keeps no page it can come back to with a stream open.
        leaving.stop_listening();
        if let Some((id, _)) = leaving.remote() {
            spawn_local(server::closed(id));
        }
    })?;
    // Back from the browser's own store of pages left.
    let back = shell.clone();
    listen(&window, "pageshow", move |_: Event| back.say_it_is_open())
}

/// Attach a listener for the lifetime of the page.
///
/// The closure is deliberately leaked: it lives exactly as long as the element it is attached
/// to, and both die with the tab.
pub(crate) fn listen<E, F>(
    target: &web_sys::EventTarget,
    event: &str,
    handler: F,
) -> Result<(), JsValue>
where
    // Any DOM event type: `FromWasmAbi` is what lets JS hand it to a Rust closure.
    E: wasm_bindgen::convert::FromWasmAbi + 'static,
    F: FnMut(E) + 'static,
{
    let closure = Closure::wrap(Box::new(handler) as Box<dyn FnMut(E)>);
    target.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())?;
    closure.forget();
    Ok(())
}

#[cfg(test)]
mod tests {
    /// The fonts this page fetches are the ones the print module sets text in.
    #[test]
    fn the_fonts_fetched_are_the_ones_the_print_module_expects() {
        assert_eq!(super::FONT_FILES, grind_print::fonts::BUNDLED_NAMES);
    }

    use super::*;

    #[test]
    fn a_starters_title_is_spelt_as_this_page_spells_its_own() {
        assert_eq!(sentence_case("Monthly Budget"), "Monthly budget");
        assert_eq!(sentence_case("Letter"), "Letter");
        let rows: Vec<String> = starter_entries("", true)
            .into_iter()
            .map(|entry| entry.title)
            .collect();
        assert!(
            rows.contains(&"New from “Meeting notes”".to_owned()),
            "{rows:?}"
        );
    }

    #[test]
    fn the_page_can_be_told_which_document_to_open() {
        assert_eq!(
            doc_param("?doc=sample.fods").as_deref(),
            Some("sample.fods")
        );
        assert_eq!(
            doc_param("?x=1&doc=a%20b.ods").as_deref(),
            Some("a%20b.ods")
        );
        assert_eq!(doc_param(""), None);
        assert_eq!(doc_param("?doc="), None);
        for elsewhere in [
            "https://example.org/a.ods",
            "//example.org/a.ods",
            "\\\\host/a.ods",
        ] {
            assert_eq!(doc_param(&format!("?doc={elsewhere}")), None, "{elsewhere}");
        }
    }

    #[test]
    fn a_link_is_beside_the_page_whatever_its_url_says() {
        for (page, link) in [
            (
                "http://localhost:8080/",
                "http://localhost:8080/d/0a1b2c3d4e5f",
            ),
            (
                "https://office.example/grind/index.html?open=9/9#top",
                "https://office.example/grind/d/0a1b2c3d4e5f",
            ),
        ] {
            assert_eq!(link_to(page, "0a1b2c3d4e5f"), link);
        }
    }

    /// One rule for both document types: flat XML is named by an `f`, everything else is a
    /// package.
    #[test]
    fn the_download_form_follows_the_name() {
        assert_eq!(form_of("book.fods", None), Form::Flat);
        assert_eq!(form_of("BOOK.FODS", None), Form::Flat);
        assert_eq!(form_of("report.fodt", None), Form::Flat);
        assert_eq!(form_of("book.ods", None), Form::Package);
        assert_eq!(form_of("report.odt", None), Form::Package);
        // A projection goes back as one: a `.grind` downloads as KDL, not as XML under the same
        // name.
        assert_eq!(form_of("book.grind", None), Form::Projection);
        // A name that asks for nothing gets the form that diffs — `doc/flat-first.md`, decided
        // once in `Form::named_by` and reached from here rather than restated.
        assert_eq!(form_of("book", None), Form::Flat);
        // Unless it was opened in another, which a save does not change; a name that asks still
        // gets what it asks for.
        assert_eq!(form_of("book", Some(Form::Package)), Form::Package);
        assert_eq!(form_of("book.fods", Some(Form::Package)), Form::Flat);
    }
}
