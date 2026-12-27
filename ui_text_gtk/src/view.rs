// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The document view: the pages as they will print, on a desk, with a caret, and owning
//! neither. The pages are [`grind_print`]'s, set by a [`grind_print::session::Session`] and
//! drawn from the very raster Print Preview shows; what is drawn over them — caret, selection,
//! underlines — and every question about a point or a line is [`grind_print::place`]'s, over the
//! line boxes the pages were set with (`doc/page-model.md`).
//!
//! **Not `GtkTextView`**, whose `GtkTextBuffer` would be a second copy of the document with its
//! own undo stack and no notion of a `text:h`.
//!
//! Every edit is the core's: typing [`App::insert_text`], Enter [`App::split_block`],
//! Backspace at a block's front [`App::erase`] across the boundary.
//!
//! Typing goes through `GtkIMMulticontext`, so dead keys, compose sequences and input methods
//! work; the key table (`grind_text::caret::intent_for`) never sees a printable character.

use grind_core::tr;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use libadwaita::gtk;
use libadwaita::prelude::*;
use libadwaita::subclass::prelude::ObjectSubclassIsExt;

use grind_text::caret::{Editor, Unit};
use grind_text::{App, Caret};
use gtk::glib;

glib::wrapper! {
    pub struct Doc(ObjectSubclass<imp::Doc>)
        @extends gtk::Widget,
        @implements gtk::Scrollable, gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn millis(elapsed: std::time::Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

impl Doc {
    pub fn new(app: Arc<App>) -> Self {
        let doc: Self = glib::Object::builder().build();
        doc.imp().app.replace(Some(app));
        doc
    }

    /// Show the pages a worker thread set of the document the `App` now holds.
    pub fn adopt(&self, pages: grind_print::session::Prepared) {
        self.imp().session.adopt(pages);
    }

    /// Draw underlines under the words `speller` does not know — the same speller the window
    /// attached to the `App` — or with `None` none at all.
    pub fn set_speller(&self, speller: Option<Arc<grind_spell::Speller>>) {
        self.imp().speller.replace(speller);
        self.queue_draw();
    }

    /// The document changed: forget everything measured from it and repaint. Called from the
    /// observer, so it covers this widget's own edits too (rule 3).
    pub fn invalidate(&self) {
        self.imp().session.changed();
        self.imp().refind();
        self.imp().clamp_caret();
        // The observer runs *after* the edit's own caret move, which followed the caret
        // through the layout as it was before the edit — so Enter on the last line left the
        // new one below the fold. Follow it again through the layout as it is now.
        self.imp().scroll_into_view();
        // The document's height changed, so the scrollbar has to be sized again — which is
        // what allocation does, and it has the width and height to do it with.
        self.queue_allocate();
        self.queue_draw();
    }

    /// A different document: back to the top, with no goal column carried over.
    pub fn reset(&self) {
        let imp = self.imp();
        imp.editor.replace(Editor::default());
        if let Some(adjustment) = imp.vadjustment.borrow().as_ref() {
            adjustment.set_value(0.0);
        }
        self.invalidate();
    }

    pub fn caret(&self) -> Caret {
        self.imp().caret()
    }

    /// Whether the bookmark anchors are drawn — `doc/view-modes.md` §3.6.
    pub fn names(&self) -> bool {
        self.imp().names.get()
    }

    /// Draw them, or stop. A reading of the document rather than a change to it: the file is
    /// byte-identical either way, which is why this needs no confirmation and leaves no undo
    /// entry behind it.
    pub fn set_names(&self, on: bool) {
        self.imp().names.set(on);
        self.queue_draw();
    }

    /// The selected range, normalised to document order — `None` when the anchor and the
    /// caret coincide, which is what makes an empty selection and no selection the same case
    /// everywhere else in this file.
    pub fn selection(&self) -> Option<(Caret, Caret)> {
        self.imp().selection()
    }

    /// Select `from..to` with the caret at `to` — a found word, say. Scrolled into view like
    /// any other caret move.
    pub fn select(&self, from: Caret, to: Caret) {
        self.imp().edit(|editor, _| {
            editor.select(from, to);
            Ok(())
        });
    }

    /// Select the whole document, first block to last.
    pub fn select_all(&self) {
        self.imp().edit(|editor, app| {
            editor.select_all(app);
            Ok(())
        });
    }

    /// One of the editor's own edits, or its refusal said.
    pub fn edit(&self, edit: impl FnOnce(&mut Editor, &App) -> Result<(), String>) {
        self.imp().edit(edit);
    }

    /// The style the next character typed will carry, when one is pending — a markdown span
    /// that just closed, or a formatting control pressed with nothing selected.
    pub fn pending(&self) -> Option<grind_text::CharStyle> {
        self.imp().editor.borrow().resume.clone()
    }

    /// Hold `style` for the next character typed at the caret. Forgotten as soon as the caret
    /// moves anywhere but forward by typing.
    pub fn set_pending(&self, style: grind_text::CharStyle) {
        self.imp().editor.borrow_mut().resume = Some(style);
        let caret = self.caret();
        for hook in self.imp().on_moved.borrow().iter() {
            hook(caret);
        }
    }

    /// Told whenever the caret moves — the status bar's readout.
    pub fn connect_moved(&self, f: impl Fn(Caret) + 'static) {
        self.imp().on_moved.borrow_mut().push(Box::new(f));
    }

    /// Told when an edit was refused, with the core's own message. A toast, never a dialog:
    /// nothing here is a question.
    pub fn connect_notice(&self, f: impl Fn(String) + 'static) {
        self.imp().on_notice.borrow_mut().push(Box::new(f));
    }

    /// Told a link's target when somebody follows it — Ctrl+click. Where it goes is the
    /// window's business: a URL opens outside, a `#name` is a jump inside.
    pub fn connect_link(&self, f: impl Fn(String) + 'static) {
        self.imp().on_link.borrow_mut().push(Box::new(f));
    }

    /// The caret's rectangle in this widget's coordinates — what a popover about the caret
    /// points at. `None` before the first allocation.
    pub fn caret_rect(&self) -> Option<gtk::gdk::Rectangle> {
        self.imp().caret_rect()
    }

    /// The caret's page and how many there are, counted from one for a reader; `None` in a
    /// document without paper.
    pub fn page_of_caret(&self) -> Option<(usize, usize)> {
        let shown = self.imp().shown()?;
        let spot = grind_print::place::locate(&shown.set, self.caret())
            .filter(|_| !shown.set.continuous)?;
        Some((spot.page + 1, shown.set.pages.len()))
    }

    /// How large the pages are drawn: 1.0 is their printed size.
    /// Keep the caret's line at the middle of the view, or only in it — focus mode's half here.
    pub fn set_centred(&self, centred: bool) {
        let imp = self.imp();
        imp.centred.set(centred);
        imp.scroll_into_view();
    }

    pub fn zoom(&self) -> f64 {
        self.imp().zoom.get()
    }

    /// Draw the pages at `zoom`, keeping what is under `anchor` (a point in the widget, its
    /// middle when `None`) where it is. Never written to the document.
    pub fn set_zoom(&self, zoom: f64, anchor: Option<(f64, f64)>) {
        let imp = self.imp();
        let levels = grind_print::strip::ZOOMS;
        let zoom = zoom.clamp(levels[0], levels[levels.len() - 1]);
        let (width, height) = (self.width(), self.height());
        let (ax, ay) = anchor.unwrap_or((f64::from(width) / 2.0, f64::from(height) / 2.0));
        let (left, top) = imp.scrolled();
        let line = imp
            .shown()
            .filter(|shown| shown.set.continuous)
            .and_then(|shown| grind_print::view::line_at(&shown.set, &shown.strip, ay + top));
        let held = imp.shown().and_then(|shown| {
            let page = shown.strip.page_at(ay + top)?;
            Some((page, shown.strip.on_page(page, ax + left, ay + top)?))
        });
        if zoom != imp.zoom.get() {
            imp.zoomed.set(Some(std::time::Instant::now()));
        }
        imp.zoom.set(zoom);
        imp.size_scrollbars(width, height);
        if let (Some((page, (x, y))), Some(shown)) = (held, imp.shown())
            && let Some((x, y)) = shown.strip.in_strip(page, x, y)
        {
            if let Some(adjustment) = imp.hadjustment.borrow().as_ref() {
                adjustment.set_value(x - ax);
            }
            if let Some(adjustment) = imp.vadjustment.borrow().as_ref() {
                adjustment.set_value(y - ay);
            }
        }
        if let (Some(line), Some(shown), Some(down)) =
            (line, imp.shown(), imp.vadjustment.borrow().clone())
            && let Some(y) = grind_print::view::top_with(&shown.set, &shown.strip, line)
        {
            down.set_value(y - ay);
        }
        self.queue_draw();
        for hook in imp.on_zoomed.borrow().iter() {
            hook(zoom);
        }
    }

    /// One zoom level in or out, about the caret when it is in view.
    pub fn zoom_step(&self, inward: bool) {
        let anchor = self
            .imp()
            .point_of(self.caret())
            .filter(|&(x, y, _)| {
                (0.0..f64::from(self.width())).contains(&x)
                    && (0.0..f64::from(self.height())).contains(&y)
            })
            .map(|(x, y, _)| (x, y));
        self.set_zoom(grind_print::strip::zoom_step(self.zoom(), inward), anchor);
    }

    /// The zoom at which the widest page fills the window's width.
    pub fn fit_width(&self) {
        let Some(shown) = self.imp().shown() else {
            return;
        };
        let widest = shown
            .set
            .pages
            .iter()
            .map(|page| f64::from(page.width))
            .fold(0.0, f64::max);
        let scale = f64::from(crate::print::pixels_per_point(1.0, 1.0));
        let zoom = grind_print::strip::fit_width(widest, f64::from(self.width()), scale);
        self.set_zoom(zoom, None);
    }

    /// The zoom at which the caret's page, or the first, fits the window whole.
    pub fn fit_page(&self) {
        let Some(shown) = self.imp().shown() else {
            return;
        };
        let at = self.page_of_caret().map_or(0, |(page, _)| page - 1);
        let Some(page) = shown.set.pages.get(at) else {
            return;
        };
        let scale = f64::from(crate::print::pixels_per_point(1.0, 1.0));
        let zoom = grind_print::strip::fit_page(
            (f64::from(page.width), f64::from(page.height)),
            (f64::from(self.width()), f64::from(self.height())),
            scale,
        );
        self.set_zoom(zoom, None);
        self.show_page(at);
    }

    /// Scroll page `page`, from 0, to the top of the view — now, or once the view has a size.
    pub fn show_page(&self, page: usize) {
        let imp = self.imp();
        if self.width() == 0 {
            imp.pending_page.set(Some(page));
            return;
        }
        let (Some(shown), Some(adjustment)) = (imp.shown(), imp.vadjustment.borrow().clone())
        else {
            return;
        };
        if let Some(sheet) = shown.strip.sheet(page) {
            adjustment.set_value(sheet.y - grind_print::strip::PAD);
        }
    }

    /// Mark every occurrence of `needle`, ignoring case, as the find bar finds them — or, with
    /// `None`, none. Kept up to date as the document changes.
    /// Light up the blocks an undo or a redo just wrote, fading out over
    /// [`grind_core::color::FLASH_MS`], and scroll the first into view.
    pub fn flash(&self, blocks: Range<usize>) {
        let imp = self.imp();
        imp.reveal(Caret {
            block: blocks.start,
            offset: 0,
        });
        let ticking = imp
            .flash
            .replace(Some((blocks, std::time::Instant::now())))
            .is_some();
        if !ticking {
            self.add_tick_callback(|doc, _| {
                doc.queue_draw();
                let imp = doc.imp();
                let alive = imp.flash.borrow().as_ref().is_some_and(|(_, when)| {
                    grind_core::color::flash(millis(when.elapsed())).is_some()
                });
                if alive {
                    glib::ControlFlow::Continue
                } else {
                    imp.flash.replace(None);
                    glib::ControlFlow::Break
                }
            });
        }
    }

    pub fn set_found(&self, needle: Option<&str>) {
        let imp = self.imp();
        imp.needle
            .replace(needle.filter(|n| !n.is_empty()).map(str::to_owned));
        imp.refind();
        self.queue_draw();
    }

    /// Told the zoom whenever it changes — the status bar's readout.
    pub fn connect_zoomed(&self, f: impl Fn(f64) + 'static) {
        self.imp().on_zoomed.borrow_mut().push(Box::new(f));
    }

    /// Set the caret from an address the user typed — `p12`, `#intro`, `§2.1.3`. A jump
    /// replaces the caret rather than extending anything, so any selection goes with it.
    pub fn go_to(&self, caret: Caret) {
        self.imp().move_caret(caret);
    }

    /// [`Doc::go_to`], scrolled so the caret's line is at the top of the view rather than just in
    /// it: where a jump to a heading is expected to land.
    pub fn go_to_top(&self, caret: Caret) {
        let imp = self.imp();
        imp.move_caret(caret);
        imp.scroll_to_top();
    }

    /// One step deeper into a list, or one step out of it. `false` when the caret's block is
    /// not a list item and this was not the gesture that makes one — see [`imp::Doc::indent`].
    pub fn indent(&self, by: i32) -> bool {
        self.imp().indent(by)
    }

    /// Put the selection on the system clipboard; `false` when nothing is selected. Plain text,
    /// and beside it an HTML table when the selection spans a table's cells.
    pub fn copy(&self) -> bool {
        let Some(text) = self.imp().selected_text() else {
            return false;
        };
        let html = self
            .imp()
            .app()
            .and_then(|app| self.imp().editor.borrow().selected_html(&app));
        match html {
            Some(html) => {
                let provider = gtk::gdk::ContentProvider::new_union(&[
                    gtk::gdk::ContentProvider::for_value(&text.to_value()),
                    gtk::gdk::ContentProvider::for_bytes(
                        "text/html",
                        &glib::Bytes::from(html.as_bytes()),
                    ),
                ]);
                let _ = self.clipboard().set_content(Some(&provider));
            }
            None => self.clipboard().set_text(&text),
        }
        true
    }

    /// Copy, then erase what was copied.
    pub fn cut(&self) -> bool {
        if !self.copy() {
            return false;
        }
        self.imp().erase(Unit::Char, false);
        true
    }

    /// Read the clipboard and put it in at the caret, replacing the selection — an HTML table as
    /// a table, anything else as its text — asynchronously, since the bytes may come from
    /// another process.
    pub fn paste(&self) {
        let clipboard = self.clipboard();
        let doc = self.downgrade();
        glib::spawn_future_local(async move {
            let text = clipboard.read_text_future().await.ok().flatten();
            let html = read_html(&clipboard).await;
            let Some(doc) = doc.upgrade() else { return };
            if text.is_some() || html.is_some() {
                doc.imp()
                    .paste_rich(text.as_deref().unwrap_or_default(), html.as_deref());
            }
        });
    }
}

/// The clipboard's `text/html`, when it offers one.
async fn read_html(clipboard: &gtk::gdk::Clipboard) -> Option<String> {
    if !clipboard.formats().contain_mime_type("text/html") {
        return None;
    }
    let (stream, _) = clipboard
        .read_future(&["text/html"], glib::Priority::DEFAULT)
        .await
        .ok()?;
    let out = gtk::gio::MemoryOutputStream::new_resizable();
    out.splice_future(
        &stream,
        gtk::gio::OutputStreamSpliceFlags::CLOSE_SOURCE
            | gtk::gio::OutputStreamSpliceFlags::CLOSE_TARGET,
        glib::Priority::DEFAULT,
    )
    .await
    .ok()?;
    Some(String::from_utf8_lossy(&out.steal_as_bytes()).into_owned())
}

/// How many suggestions the right-click menu offers for a misspelt word. Hunspell ranks them,
/// and past the first few they are rarely the word that was meant.
pub const SUGGESTIONS: usize = 6;

/// The spelling section leading the right-click menu over a misspelt word: the suggestions, each
/// `spell.correct` with the word as its target, then Ignore All and Add to Dictionary.
pub fn spelling_menu_model(suggestions: &[String]) -> gtk::gio::Menu {
    let model = gtk::gio::Menu::new();
    let offered = gtk::gio::Menu::new();
    for word in suggestions.iter().take(SUGGESTIONS) {
        let item = gtk::gio::MenuItem::new(Some(word), None);
        item.set_action_and_target_value(Some("spell.correct"), Some(&word.to_variant()));
        offered.append_item(&item);
    }
    if suggestions.is_empty() {
        let none = gtk::gio::MenuItem::new(Some(tr!("No Suggestions")), Some("spell.none"));
        offered.append_item(&none);
    }
    model.append_section(None, &offered);
    let keep = gtk::gio::Menu::new();
    keep.append(Some(tr!("Ignore All")), Some("spell.ignore"));
    keep.append(Some(tr!("Add to Dictionary")), Some("spell.add"));
    model.append_section(None, &keep);
    model
}

/// The grammar section leading the right-click menu over a finding: what is wrong (not an action),
/// each replacement as `grammar.correct` with it as the target, then Ignore Rule.
pub fn grammar_menu_model(finding: &grind_text::grammar::Finding) -> gtk::gio::Menu {
    let model = gtk::gio::Menu::new();
    let what = gtk::gio::Menu::new();
    what.append(Some(&finding.message), Some("grammar.none"));
    model.append_section(None, &what);
    let offered = gtk::gio::Menu::new();
    for with in finding.replacements.iter().take(SUGGESTIONS) {
        let label = match with.trim().is_empty() {
            true if with.is_empty() => tr!("Remove").to_owned(),
            true => tr!("One Space").to_owned(),
            false => with.clone(),
        };
        let item = gtk::gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some("grammar.correct"), Some(&with.to_variant()));
        offered.append_item(&item);
    }
    if offered.n_items() > 0 {
        model.append_section(None, &offered);
    }
    let keep = gtk::gio::Menu::new();
    keep.append(Some(tr!("Ignore Rule")), Some("grammar.ignore"));
    model.append_section(None, &keep);
    model
}

/// A picture's bytes decoded for painting — what the page draws, and what the Alt Text dialog
/// shows.
pub fn texture(image: &grind_text::ImageView) -> Option<gtk::gdk::Texture> {
    gtk::gdk::Texture::from_bytes(&glib::Bytes::from(&image.data)).ok()
}

/// What is at the caret, for the right-click menu's verbs that act only on such a thing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Here {
    pub picture: bool,
    pub note: bool,
    pub table: bool,
}

/// The right-click menu on the page: what acts on the thing at the caret, and nothing about the
/// document as a whole, which is the main menu's. A free function so a test walks it without a
/// display.
pub fn context_menu_model(here: Here) -> gtk::gio::Menu {
    let model = gtk::gio::Menu::new();
    let clipboard = gtk::gio::Menu::new();
    clipboard.append(Some(tr!("Cut")), Some("win.cut"));
    clipboard.append(Some(tr!("Copy")), Some("win.copy"));
    clipboard.append(Some(tr!("Paste")), Some("win.paste"));
    model.append_section(None, &clipboard);
    let selection = gtk::gio::Menu::new();
    selection.append(Some(tr!("Select All")), Some("win.select-all"));
    model.append_section(None, &selection);
    let caret = gtk::gio::Menu::new();
    caret.append(Some(tr!("Link…")), Some("win.link"));
    if here.note {
        caret.append(Some(tr!("Edit Note…")), Some("win.edit-note"));
    }
    if here.picture {
        caret.append(Some(tr!("Alt Text…")), Some("win.alt-text"));
        caret.append(Some(tr!("Replace Picture…")), Some("win.replace-picture"));
    }
    if here.table {
        caret.append(Some(tr!("Repeat Header Row")), Some("win.header-row"));
        caret.append(Some(tr!("Equal Column Widths")), Some("win.equal-columns"));
        caret.append(Some(tr!("Merge Cells")), Some("win.merge-cells"));
        caret.append(Some(tr!("Unmerge Cells")), Some("win.unmerge-cells"));
        let lines = gtk::gio::Menu::new();
        lines.append(Some(tr!("Insert Rows Above")), Some("win.insert-rows"));
        lines.append(
            Some(tr!("Insert Rows Below")),
            Some("win.insert-rows-below"),
        );
        lines.append(Some(tr!("Insert Columns Left")), Some("win.insert-cols"));
        lines.append(
            Some(tr!("Insert Columns Right")),
            Some("win.insert-cols-right"),
        );
        lines.append(Some(tr!("Delete Rows")), Some("win.delete-rows"));
        lines.append(Some(tr!("Delete Columns")), Some("win.delete-cols"));
        caret.append_submenu(Some(tr!("Rows and Columns")), &lines);
    }
    caret.append_submenu(Some(tr!("Insert")), &crate::menus::insert_menu_model(false));
    model.append_section(None, &caret);
    let paragraph = gtk::gio::Menu::new();
    paragraph.append(Some(tr!("Move Paragraph Up")), Some("win.paragraph-up"));
    paragraph.append(Some(tr!("Move Paragraph Down")), Some("win.paragraph-down"));
    paragraph.append(Some(tr!("Delete Paragraph")), Some("win.paragraph-delete"));
    paragraph.append(Some(tr!("Bookmark Here…")), Some("win.bookmark"));
    paragraph.append(Some(tr!("Paragraph Style Name…")), Some("win.style-name"));
    model.append_section(None, &paragraph);
    model
}

mod imp {
    #[allow(
        clippy::wildcard_imports,
        reason = "a subclass sees what its wrapper sees, the prelude's traits included"
    )]
    use super::*;

    use std::collections::HashMap;
    use std::time::Duration;

    use grind_print::place;
    use grind_text::{BlockKind, loc};
    use gtk::subclass::prelude::*;
    use gtk::{gdk, graphene, gsk};

    use crate::theme::Palette;
    use grind_core::{Frame, Grip};
    use grind_print::strip::{self, Strip};
    use grind_text::caret::{Editor, Intent, Key, Motion, Unit, intent_for};

    type NoticeHook = Box<dyn Fn(String)>;
    type MovedHook = Box<dyn Fn(Caret)>;
    type ZoomedHook = Box<dyn Fn(f64)>;

    /// How thick the caret is, in pixels.
    const CARET: f64 = 1.5;

    /// How long the zoom must stay still before the pages are drawn sharp at it.
    const ZOOM_SETTLE: Duration = Duration::from_millis(150);

    /// How long one paint may spend drawing pages before the rest wait for the next.
    const FRAME_BUDGET: Duration = Duration::from_millis(12);

    pub struct Doc {
        pub app: RefCell<Option<Arc<App>>>,
        /// The caret, the selection, the goal column, the style pending for the next character
        /// and the input method's composition, and every edit at them.
        pub editor: RefCell<Editor>,
        /// The document's pages, kept set between paints and told of every change.
        pub session: grind_print::session::Session,
        /// The pages and where each sits, at the zoom and width they were last asked for.
        pub shown: RefCell<Option<Rc<Shown>>>,
        /// Each page's pixels, kept until the page or the scale changes.
        pub tiles: RefCell<HashMap<usize, Tile>>,
        /// What drawing the pages has learnt — glyphs and pictures — for the typesetter whose
        /// fonts it was learnt in.
        pub rasteriser:
            RefCell<Option<(Rc<grind_print::Typesetter>, grind_print::raster::Rasteriser)>>,
        /// 1.0 is a page at its printed size on the screen.
        pub zoom: Cell<f64>,
        pub palette: Cell<Option<Palette>>,
        /// Whether bookmark anchors are drawn (`doc/view-modes.md` §3.6) — a reading of the
        /// document, so turning it off puts the page back with nothing to save or undo.
        pub names: Cell<bool>,
        pub hadjustment: RefCell<Option<gtk::Adjustment>>,
        pub vadjustment: RefCell<Option<gtk::Adjustment>>,
        pub hscroll_policy: Cell<gtk::ScrollablePolicy>,
        pub vscroll_policy: Cell<gtk::ScrollablePolicy>,
        pub im: gtk::IMMulticontext,
        pub on_notice: RefCell<Vec<NoticeHook>>,
        /// Told a link's target when it is followed — Ctrl+click on one.
        pub on_link: RefCell<Vec<NoticeHook>>,
        pub on_moved: RefCell<Vec<MovedHook>>,
        pub on_zoomed: RefCell<Vec<ZoomedHook>>,
        /// The zoom a pinch started from, while one is under way.
        pub pinched: Cell<Option<f64>>,
        /// The picture being dragged, while the button is down.
        pub grab: Cell<Option<Grab>>,
        /// The table column's edge being dragged, while the button is down.
        pub column: Cell<Option<grind_print::strip::ColumnGrip>>,
        /// When the zoom last changed: until [`ZOOM_SETTLE`] after it, pages are their old
        /// rasters stretched rather than drawn again at every step of a pinch.
        pub zoomed: Cell<Option<std::time::Instant>>,
        /// Whether a paint is already owed ([`Doc::owe`]), and whether the pages beside the view
        /// are being drawn ahead ([`Doc::read_ahead`]).
        pub owed: Cell<bool>,
        pub reading_ahead: Cell<bool>,
        /// A page asked for before the view had a size to scroll it into.
        pub pending_page: Cell<Option<usize>>,
        /// A jump to the top of the view asked for before the view had a size.
        pub pending_top: Cell<bool>,
        /// Whether the caret is in the shown half of a blink, and the timer turning it.
        pub lit: Cell<bool>,
        pub blinking: RefCell<Option<glib::SourceId>>,
        /// The last press — its time, where, and how many in a row — so a second press on the same
        /// spot is a double-click. Counted here rather than by a second gesture, since the drag
        /// planting the caret and a click gesture would both answer one press in an order GTK does
        /// not promise.
        pub presses: Cell<Option<(u32, f64, f64, u8)>>,
        /// The right-click menu, built once, parented on this widget and unparented in `dispose`.
        pub menu: std::cell::OnceCell<gtk::PopoverMenu>,
        /// The dictionary the window attached to the `App`, kept here too so Ignore All and Add
        /// to Dictionary can teach it a word (`doc/spelling.md`). `None` draws no underlines.
        pub speller: RefCell<Option<Arc<grind_spell::Speller>>>,
        /// The misspelt word the right-click menu was opened on — what `spell.correct`,
        /// `spell.ignore` and `spell.add` act on.
        pub spot: RefCell<Option<grind_text::Misspelling>>,
        /// The grammar finding the right-click menu was opened on — what `grammar.correct` and
        /// `grammar.ignore` act on.
        pub grammar_spot: RefCell<Option<grind_text::grammar::Flag>>,
        /// What the find bar looks for, and where it is, in document order.
        pub needle: RefCell<Option<String>>,
        pub found: RefCell<Vec<(Caret, Caret)>>,
        /// The blocks the last undo or redo wrote, and when ([`super::Doc::flash`]).
        pub flash: RefCell<Option<(Range<usize>, std::time::Instant)>>,
        /// Focus mode: the caret's line is kept at the middle of the view.
        pub centred: Cell<bool>,
    }

    // Spelled out rather than derived: neither `Caret` nor `ScrollablePolicy` has a
    // `Default`, and the caret's is a decision anyway — a new view starts at the top of the
    // document, which is the one position every document has.
    impl Default for Doc {
        fn default() -> Self {
            Doc {
                app: RefCell::new(None),
                editor: RefCell::default(),
                session: grind_print::session::Session::new(false),
                shown: RefCell::new(None),
                tiles: RefCell::new(HashMap::new()),
                rasteriser: RefCell::new(None),
                zoom: Cell::new(1.0),
                palette: Cell::new(None),
                names: Cell::new(false),
                hadjustment: RefCell::new(None),
                vadjustment: RefCell::new(None),
                hscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                vscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                im: gtk::IMMulticontext::new(),
                on_notice: RefCell::new(Vec::new()),
                on_link: RefCell::new(Vec::new()),
                on_moved: RefCell::new(Vec::new()),
                on_zoomed: RefCell::new(Vec::new()),
                pinched: Cell::new(None),
                grab: Cell::new(None),
                column: Cell::new(None),
                zoomed: Cell::new(None),
                owed: Cell::new(false),
                reading_ahead: Cell::new(false),
                pending_page: Cell::new(None),
                pending_top: Cell::new(false),
                lit: Cell::new(true),
                blinking: RefCell::new(None),
                presses: Cell::new(None),
                menu: std::cell::OnceCell::new(),
                speller: RefCell::new(None),
                spot: RefCell::new(None),
                grammar_spot: RefCell::new(None),
                needle: RefCell::new(None),
                found: RefCell::new(Vec::new()),
                flash: RefCell::new(None),
                centred: Cell::new(false),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Doc {
        const NAME: &'static str = "GrindTextDoc";
        type Type = super::Doc;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("grinddoc");
            // `TextBox` is the role for an editable region of text, which is what this is
            // even though it draws itself.
            klass.set_accessible_role(gtk::AccessibleRole::TextBox);
        }
    }

    impl ObjectImpl for Doc {
        // The four properties `GtkScrollable` requires, overridden by hand: the `Properties`
        // derive's spelling has churned between gtk4-rs releases.
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: std::sync::OnceLock<Vec<glib::ParamSpec>> =
                std::sync::OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("hadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("vadjustment"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("hscroll-policy"),
                    glib::ParamSpecOverride::for_interface::<gtk::Scrollable>("vscroll-policy"),
                ]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                name @ ("hadjustment" | "vadjustment") => {
                    let adjustment: Option<gtk::Adjustment> = value.get().ok();
                    // A scroll changes nothing in the document, so nothing else would ask
                    // for the repaint that draws the page it moved to.
                    if let Some(adjustment) = &adjustment {
                        adjustment.connect_value_changed(glib::clone!(
                            #[weak(rename_to = doc)]
                            self.obj(),
                            move |_| doc.queue_draw()
                        ));
                    }
                    match name {
                        "hadjustment" => self.hadjustment.replace(adjustment),
                        _ => self.vadjustment.replace(adjustment),
                    };
                }
                "hscroll-policy" => self.hscroll_policy.set(value.get().unwrap()),
                "vscroll-policy" => self.vscroll_policy.set(value.get().unwrap()),
                other => unimplemented!("property {other}"),
            }
            self.obj().queue_allocate();
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "hadjustment" => self.hadjustment.borrow().to_value(),
                "vadjustment" => self.vadjustment.borrow().to_value(),
                "hscroll-policy" => self.hscroll_policy.get().to_value(),
                "vscroll-policy" => self.vscroll_policy.get().to_value(),
                other => unimplemented!("property {other}"),
            }
        }

        /// The one child — the right-click menu — has to be unparented, or GTK complains at
        /// teardown.
        fn dispose(&self) {
            if let Some(menu) = self.menu.get() {
                menu.unparent();
            }
            self.stop_blinking();
        }

        fn constructed(&self) {
            self.parent_constructed();
            let widget = self.obj();
            widget.set_focusable(true);

            self.im.set_client_widget(Some(&*widget));
            self.im.connect_commit(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_, text| doc.imp().type_text(text)
            ));
            self.im.connect_preedit_changed(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |im| {
                    let (text, _, cursor) = im.preedit_string();
                    doc.imp()
                        .compose(&text, usize::try_from(cursor).unwrap_or(0));
                }
            ));
            self.im.connect_preedit_end(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_| doc.imp().compose("", 0)
            ));

            let keys = gtk::EventControllerKey::new();
            // Everything this shell does not claim travels on to the input method, which is
            // what turns a keystroke into the text that was actually meant.
            keys.set_im_context(Some(&self.im));
            keys.connect_key_pressed(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, keyval, _, state| doc.imp().key_pressed(keyval, state)
            ));
            widget.add_controller(keys);

            // The input method has to be told about focus, or a compose sequence started in
            // another window finishes in this one.
            let focus = gtk::EventControllerFocus::new();
            focus.connect_enter(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_| {
                    doc.imp().im.focus_in();
                    doc.imp().blink();
                }
            ));
            focus.connect_leave(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_| {
                    doc.imp().im.focus_out();
                    doc.imp().stop_blinking();
                    doc.queue_draw();
                }
            ));
            widget.add_controller(focus);

            // A drag rather than a click: dragging with the button down is how a mouse
            // selects, and a plain click is just a drag whose `drag-update` never fires —
            // one gesture serves both instead of two that would have to agree.
            let drag = gtk::GestureDrag::new();
            drag.connect_drag_begin(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |gesture, x, y| {
                    doc.grab_focus();
                    let shift = gesture
                        .current_event_state()
                        .contains(gtk::gdk::ModifierType::SHIFT_MASK);
                    let count = doc.imp().count_press(gesture.current_event_time(), x, y);
                    let ctrl = gesture
                        .current_event_state()
                        .contains(gtk::gdk::ModifierType::CONTROL_MASK);
                    // Ctrl+click on a link follows it rather than putting the caret in it — a
                    // plain click has to stay a click, or a linked word could not be edited.
                    if count == 1 && ctrl && !shift && doc.imp().follow(x, y) {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                        return;
                    }
                    if count == 1 && !shift && doc.imp().take_hold(x, y) {
                        return;
                    }
                    match count {
                        1 => doc.imp().click(x, y, shift),
                        // A double-click is the word, a triple-click the paragraph — what every
                        // text field on the desktop does, and so what a hand already expects.
                        2 => doc.imp().select_around(x, y, false),
                        _ => doc.imp().select_around(x, y, true),
                    }
                }
            ));
            drag.connect_drag_update(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |gesture, offset_x, offset_y| {
                    let shift = gesture
                        .current_event_state()
                        .contains(gtk::gdk::ModifierType::SHIFT_MASK);
                    if doc.imp().drag_hold(offset_x, offset_y, shift) {
                        return;
                    }
                    // A word or a paragraph just selected by a multi-click stays selected: the
                    // pointer's jitter between the presses is not a drag.
                    if doc.imp().presses.get().is_some_and(|(.., count)| count > 1) {
                        return;
                    }
                    if let Some((start_x, start_y)) = gesture.start_point() {
                        doc.imp().drag_to(start_x + offset_x, start_y + offset_y);
                    }
                }
            ));
            drag.connect_drag_end(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_, _, _| {
                    doc.imp().let_go();
                }
            ));
            widget.add_controller(drag);

            // Ctrl+wheel zooms about the pointer, a notch a level; a plain wheel goes on to the
            // scrolled window.
            let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            wheel.connect_scroll(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |wheel, _, dy| {
                    let ctrl = wheel
                        .current_event_state()
                        .contains(gtk::gdk::ModifierType::CONTROL_MASK);
                    if !ctrl || dy == 0.0 {
                        return glib::Propagation::Proceed;
                    }
                    let anchor = wheel
                        .current_event()
                        .and_then(|event| event.position())
                        .and_then(|(x, y)| {
                            let native = doc.native()?;
                            let (dx, dy) = native.surface_transform();
                            let point = gtk::graphene::Point::new((x - dx) as f32, (y - dy) as f32);
                            let point = native.compute_point(&doc, &point)?;
                            Some((f64::from(point.x()), f64::from(point.y())))
                        });
                    let zoom = grind_print::strip::zoom_step(doc.zoom(), dy < 0.0);
                    doc.set_zoom(zoom, anchor);
                    glib::Propagation::Stop
                }
            ));
            widget.add_controller(wheel);

            // A touchpad's pinch, about its middle.
            let pinch = gtk::GestureZoom::new();
            pinch.connect_begin(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_, _| doc.imp().pinched.set(Some(doc.zoom()))
            ));
            pinch.connect_scale_changed(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |pinch, scale| {
                    let Some(from) = doc.imp().pinched.get() else {
                        return;
                    };
                    doc.set_zoom(from * scale, pinch.bounding_box_center());
                }
            ));
            pinch.connect_end(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_, _| doc.imp().pinched.set(None)
            ));
            widget.add_controller(pinch);

            // The pointer's shape says what a click there does: an I-beam over a page, the hand
            // over a link, the plain arrow over the desk.
            let motion = gtk::EventControllerMotion::new();
            motion.connect_motion(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_, x, y| {
                    let shape = doc.imp().pointer_over(x, y);
                    if doc.cursor().and_then(|c| c.name()).as_deref() != Some(shape) {
                        doc.set_cursor_from_name(Some(shape));
                    }
                }
            ));
            widget.add_controller(motion);

            // A link says where it goes when the pointer rests on it, and how to get there —
            // the target is otherwise invisible, since the text is what is drawn.
            widget.set_has_tooltip(true);
            widget.connect_query_tooltip(|doc, x, y, _, tooltip| {
                let Some(link) = doc.imp().link_under(f64::from(x), f64::from(y)) else {
                    return false;
                };
                tooltip.set_text(Some(&tr!(
                    "{address}\nCtrl+click to open",
                    address = link.href
                )));
                true
            });

            // The right-click menu. A secondary press outside the selection moves the caret there
            // first, so the menu acts on what is under the pointer.
            let menu =
                gtk::PopoverMenu::from_model(Some(&super::context_menu_model(Here::default())));
            menu.set_parent(&*widget);
            menu.set_has_arrow(false);
            menu.set_halign(gtk::Align::Start);
            let _ = self.menu.set(menu);
            let secondary = gtk::GestureClick::new();
            secondary.set_button(gtk::gdk::BUTTON_SECONDARY);
            secondary.connect_pressed(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |gesture, _, x, y| {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    doc.grab_focus();
                    doc.imp().open_menu(x, y);
                }
            ));
            widget.add_controller(secondary);

            // The spelling half of that menu: its own action group on this widget, because
            // the word it acts on is this widget's state (`spot`) rather than the window's.
            let spell = gtk::gio::SimpleActionGroup::new();
            let correct = gtk::gio::SimpleAction::new("correct", Some(glib::VariantTy::STRING));
            correct.connect_activate(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_, with| {
                    if let Some(with) = with.and_then(gtk::glib::Variant::get::<String>) {
                        doc.imp().correct(&with);
                    }
                }
            ));
            spell.add_action(&correct);
            for (name, add) in [("ignore", false), ("add", true)] {
                let action = gtk::gio::SimpleAction::new(name, None);
                action.connect_activate(glib::clone!(
                    #[weak(rename_to = doc)]
                    widget,
                    move |_, _| doc.imp().keep(add)
                ));
                spell.add_action(&action);
            }
            let none = gtk::gio::SimpleAction::new("none", None);
            none.set_enabled(false);
            spell.add_action(&none);
            widget.insert_action_group("spell", Some(&spell));

            // The grammar half, the same way: the finding is this widget's (`grammar_spot`).
            let grammar = gtk::gio::SimpleActionGroup::new();
            let correct = gtk::gio::SimpleAction::new("correct", Some(glib::VariantTy::STRING));
            correct.connect_activate(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_, with| {
                    if let Some(with) = with.and_then(gtk::glib::Variant::get::<String>) {
                        doc.imp().correct_grammar(&with);
                    }
                }
            ));
            grammar.add_action(&correct);
            let ignore = gtk::gio::SimpleAction::new("ignore", None);
            ignore.connect_activate(glib::clone!(
                #[weak(rename_to = doc)]
                widget,
                move |_, _| doc.imp().ignore_grammar_rule()
            ));
            grammar.add_action(&ignore);
            let none = gtk::gio::SimpleAction::new("none", None);
            none.set_enabled(false);
            grammar.add_action(&none);
            widget.insert_action_group("grammar", Some(&grammar));
        }
    }

    impl WidgetImpl for Doc {
        /// A scrollable asks for nothing and takes what it is given.
        fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            // A column wraps anew at another width; the line at the top stays there.
            let old = self.shown.borrow().clone();
            let top = self.scrolled().1;
            let held = old
                .filter(|shown| shown.set.continuous)
                .and_then(|shown| grind_print::view::line_at(&shown.set, &shown.strip, top));
            self.size_scrollbars(width, height);
            if let (Some(held), Some(shown), Some(down)) =
                (held, self.shown(), self.vadjustment.borrow().clone())
                && let Some(top) = grind_print::view::top_with(&shown.set, &shown.strip, held)
            {
                down.set_value(top);
            }
            if let Some(page) = self.pending_page.take() {
                self.obj().show_page(page);
            }
            if self.pending_top.take() {
                self.scroll_to_top();
            }
            // Going full screen moves the middle of the view.
            if self.centred.get() {
                self.reveal(self.caret());
            }
        }

        fn realize(&self) {
            self.parent_realize();
            self.restyle();
        }

        /// A theme switch: every colour drawn round and over the pages is read again.
        fn system_setting_changed(&self, setting: &gtk::SystemSetting) {
            self.parent_system_setting_changed(setting);
            self.restyle();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            let palette = self.palette();
            let all = rect(0.0, 0.0, width, height);
            snapshot.append_color(&palette.background, &all);
            snapshot.append_color(&palette.desk, &all);
            let (Some(app), Some(shown)) = (self.app(), self.shown()) else {
                return;
            };
            if shown.set.continuous {
                snapshot.append_color(&gdk::RGBA::WHITE, &all);
            }
            let (left, top) = self.scrolled();
            snapshot.save();
            // Whole pixels, or every page would be resampled between two.
            snapshot.translate(&graphene::Point::new(
                -left.round() as f32,
                -top.round() as f32,
            ));
            let pages = shown.strip.visible(top, top + height);
            self.draw_pages(snapshot, &app, &shown, pages.clone());
            self.draw_marks(snapshot, &app, &shown, pages);
            snapshot.restore();
        }
    }

    impl ScrollableImpl for Doc {}

    impl Doc {
        pub fn app(&self) -> Option<Arc<App>> {
            self.app.borrow().clone()
        }

        /// How far the view is scrolled, across and down, in pixels.
        pub(super) fn scrolled(&self) -> (f64, f64) {
            let value = |adjustment: &RefCell<Option<gtk::Adjustment>>| {
                adjustment
                    .borrow()
                    .as_ref()
                    .map_or(0.0, gtk::prelude::AdjustmentExt::value)
            };
            (value(&self.hadjustment), value(&self.vadjustment))
        }

        fn palette(&self) -> Palette {
            if let Some(palette) = self.palette.get() {
                return palette;
            }
            let palette = Palette::of(&*self.obj());
            self.palette.set(Some(palette));
            palette
        }

        /// Drop everything derived from the style and derive it again.
        fn restyle(&self) {
            self.palette.set(None);
            self.obj().queue_allocate();
            self.obj().queue_draw();
        }

        /// The document's pages as they are now and where each sits in this window — rebuilt
        /// when the pages, the zoom or the width changed, and otherwise the same pair, so that
        /// a click and the paint before it read one layout.
        pub fn shown(&self) -> Option<Rc<Shown>> {
            let app = self.app()?;
            let window = f64::from(self.obj().width());
            let scale = f64::from(crate::print::pixels_per_point(self.zoom.get(), 1.0));
            self.session.set_room(Strip::room(scale, window));
            let set = self.session.document(&app);
            let key = (window.to_bits(), scale.to_bits());
            if let Some(shown) = self.shown.borrow().as_ref()
                && Rc::ptr_eq(&shown.set, &set)
                && shown.key == key
            {
                return Some(shown.clone());
            }
            let strip = Strip::of(&set, scale, window);
            let shown = Rc::new(Shown { set, strip, key });
            self.shown.replace(Some(shown.clone()));
            Some(shown)
        }

        /// Each page in `pages`, paper on its shadow, from its kept raster or a new one. While the
        /// zoom is moving, or once this frame has spent [`FRAME_BUDGET`] drawing, a page with a
        /// raster at another zoom is that raster stretched, and one with none is blank paper;
        /// either is drawn properly a moment later ([`Doc::owe`]).
        fn draw_pages(
            &self,
            snapshot: &gtk::Snapshot,
            app: &App,
            shown: &Shown,
            pages: Range<usize>,
        ) {
            let palette = self.palette();
            let scale = self.raster_scale();
            let started = std::time::Instant::now();
            let settling = self
                .zoomed
                .get()
                .is_some_and(|when| when.elapsed() < ZOOM_SETTLE);
            let mut owed = false;
            // The pages in view and one either side, which a scroll reaches first.
            let keep = pages.start.saturating_sub(1)..pages.end + 1;
            self.tiles
                .borrow_mut()
                .retain(|number, _| keep.contains(number));
            for number in pages {
                let (Some(page), Some(sheet)) =
                    (shown.set.pages.get(number), shown.strip.sheet(number))
                else {
                    continue;
                };
                let area = rect(sheet.x, sheet.y, sheet.width, sheet.height);
                if !shown.set.continuous {
                    snapshot.append_outset_shadow(
                        &gsk::RoundedRect::from_rect(area, 0.0),
                        &palette.shadow,
                        0.0,
                        1.0,
                        0.0,
                        4.0,
                    );
                }
                let held = self
                    .tiles
                    .borrow()
                    .get(&number)
                    .and_then(|tile| tile.holds(page).then_some(tile.scale == scale.to_bits()));
                let spent = started.elapsed() >= FRAME_BUDGET;
                if held != Some(true) {
                    if (settling && held.is_some()) || spent {
                        owed = true;
                    } else {
                        self.render(app, number, page, scale);
                    }
                }
                match self.tiles.borrow().get(&number) {
                    Some(tile) if tile.holds(page) => snapshot.append_texture(&tile.texture, &area),
                    _ => snapshot.append_color(&gdk::RGBA::WHITE, &area),
                }
            }
            if owed {
                self.owe(if settling {
                    ZOOM_SETTLE
                } else {
                    Duration::ZERO
                });
            } else {
                self.read_ahead(keep);
            }
        }

        /// Pixels per point a page is drawn at: the zoom, in the screen's own pixels, so a HiDPI
        /// screen gets its extra ones as sharpness.
        fn raster_scale(&self) -> f32 {
            let screen = f64::from(self.obj().scale_factor().max(1));
            crate::print::pixels_per_point(self.zoom.get(), screen)
        }

        /// Draw `page`, number `number`, at `scale` and keep it.
        fn render(&self, app: &App, number: usize, page: &Arc<grind_print::ops::Page>, scale: f32) {
            let setter = self.session.typesetter(app);
            let mut rasteriser = self.rasteriser.borrow_mut();
            if !rasteriser
                .as_ref()
                .is_some_and(|(kept, _)| Rc::ptr_eq(kept, &setter))
            {
                *rasteriser = Some((setter.clone(), grind_print::raster::Rasteriser::default()));
            }
            let Some((_, rasteriser)) = rasteriser.as_mut() else {
                return;
            };
            let raster = rasteriser.render(page, setter.fonts(), scale);
            let texture = gdk::MemoryTexture::new(
                raster.width as i32,
                raster.height as i32,
                gdk::MemoryFormat::R8g8b8a8Premultiplied,
                &glib::Bytes::from_owned(raster.rgba),
                raster.width as usize * 4,
            );
            self.tiles.borrow_mut().insert(
                number,
                Tile {
                    page: Arc::clone(page),
                    scale: scale.to_bits(),
                    texture: texture.upcast(),
                },
            );
        }

        /// Paint again after `wait`, once, however often a frame asks before then.
        fn owe(&self, wait: Duration) {
            if self.owed.get() {
                return;
            }
            self.owed.set(true);
            let widget = self.obj();
            glib::timeout_add_local_once(
                wait,
                glib::clone!(
                    #[weak(rename_to = doc)]
                    widget,
                    move || {
                        doc.imp().owed.set(false);
                        doc.queue_draw();
                    }
                ),
            );
        }

        /// When nothing else wants the main loop, draw the pages either side of the view that
        /// have no raster at this zoom, one a turn, so that a scroll finds them ready.
        fn read_ahead(&self, keep: Range<usize>) {
            if self.reading_ahead.get() {
                return;
            }
            self.reading_ahead.set(true);
            let widget = self.obj();
            glib::idle_add_local_full(
                glib::Priority::LOW,
                glib::clone!(
                    #[weak(rename_to = doc)]
                    widget,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        let imp = doc.imp();
                        let (Some(app), Some(shown)) = (imp.app(), imp.shown()) else {
                            imp.reading_ahead.set(false);
                            return glib::ControlFlow::Break;
                        };
                        let scale = imp.raster_scale();
                        let missing = keep.clone().find(|number| {
                            shown.set.pages.get(*number).is_some_and(|page| {
                                !imp.tiles.borrow().get(number).is_some_and(|tile| {
                                    tile.holds(page) && tile.scale == scale.to_bits()
                                })
                            })
                        });
                        let Some(number) = missing else {
                            imp.reading_ahead.set(false);
                            return glib::ControlFlow::Break;
                        };
                        imp.render(&app, number, &shown.set.pages[number], scale);
                        glib::ControlFlow::Continue
                    }
                ),
            );
        }

        /// What is drawn over the pages and is not on them: the selection, spelling and grammar
        /// underlines, bookmark names and the caret.
        fn draw_marks(
            &self,
            snapshot: &gtk::Snapshot,
            app: &App,
            shown: &Shown,
            pages: Range<usize>,
        ) {
            let palette = self.palette();
            let (set, strip) = (&shown.set, &shown.strip);
            let (caret, composing) = {
                let editor = self.editor.borrow();
                // Inside a composition the caret is where the input method says.
                let composing = editor.composing.as_ref().map(|composing| {
                    let end = Caret {
                        offset: editor.caret.offset + composing.text.chars().count(),
                        ..editor.caret
                    };
                    (editor.caret, end)
                });
                (editor.shown_caret(), composing)
            };
            let selection = self.selection();
            // A run of text as rectangles in the strip, one per line it crosses.
            let bands = |from: Caret, to: Caret| {
                place::selection_on(set, pages.clone(), from, to)
                    .into_iter()
                    .filter_map(|(number, band)| {
                        let (x, y) = strip.in_strip(number, band.x, band.y)?;
                        let scale = strip.scale();
                        Some((
                            x,
                            y,
                            f64::from(band.width) * scale,
                            f64::from(band.height) * scale,
                        ))
                    })
            };
            let Some(blocks) = place::blocks_on(set, pages.clone()) else {
                return;
            };
            let found = self.found.borrow();
            let first = found.partition_point(|(from, _)| from.block < blocks.start);
            for &(from, to) in found[first..]
                .iter()
                .take_while(|(from, _)| from.block < blocks.end)
            {
                for (x, y, w, h) in bands(from, to) {
                    snapshot.append_color(&palette.found, &rect(x, y, w, h));
                }
            }
            let held = self.held_picture(shown);
            if let Some((from, to)) = selection
                && held.is_none()
            {
                for (x, y, w, h) in bands(from, to) {
                    snapshot.append_color(&palette.selection, &rect(x, y, w, h));
                }
            }
            if let Some((_, frame)) = held {
                let frame = self.grab.get().map_or(frame, |grab| grab.now);
                outline(snapshot, &frame, palette.accent);
                for (_, square) in Frame::handles(&frame, Frame::HANDLE) {
                    snapshot.append_color(
                        &palette.accent,
                        &rect(square.x, square.y, square.w, square.h),
                    );
                    snapshot.append_color(
                        &gdk::RGBA::WHITE,
                        &rect(
                            square.x + 1.5,
                            square.y + 1.5,
                            square.w - 3.0,
                            square.h - 3.0,
                        ),
                    );
                }
                // Where a picture dragged by its body would land.
                if let Some(grab) = self.grab.get()
                    && grab.grip == Grip::Body
                    && grab.moved
                    && let Some(to) = Self::drop_caret(shown, &grab)
                    && let Some((x, y, h)) = spot_of(shown, to)
                {
                    snapshot.append_color(&palette.accent, &rect(x - 1.0, y, 2.0 * CARET, h));
                }
            }
            // A table column's edge, where letting go puts it.
            if let Some((x, top, bottom)) = self.column.get().and_then(|c| c.line(&shown.strip)) {
                let x = x.round() - 1.0;
                snapshot.append_color(&palette.accent, &rect(x, top, 2.0, bottom - top));
            }
            if let Some((touched, when)) = self.flash.borrow().clone()
                && let Some(strength) = grind_core::color::flash(super::millis(when.elapsed()))
            {
                #[expect(clippy::cast_possible_truncation, reason = "a strength in 0..=1")]
                let wash = crate::theme::with_alpha(
                    palette.selection,
                    palette.selection.alpha() * strength as f32,
                );
                let from = Caret {
                    block: touched.start,
                    offset: 0,
                };
                let to = Caret {
                    block: touched.end,
                    offset: 0,
                };
                for (x, y, w, h) in bands(from, to) {
                    snapshot.append_color(&wash, &rect(x, y, w, h));
                }
            }
            // The composition is underlined until it is committed.
            if let Some((start, end)) = composing {
                for (x, y, w, h) in bands(start, end) {
                    snapshot.append_color(&palette.on_paper, &rect(x, y + h - 2.0, w, 1.0));
                }
            }
            let at = |block: usize, offset: usize| Caret { block, offset };

            // The word still being typed is not underlined: the caret at its end with nothing
            // selected is somebody halfway through it, and every word processor waits.
            if self.speller.borrow().is_some() {
                for wrong in app.misspellings(blocks.clone()) {
                    if selection.is_none() && wrong.being_typed(caret) {
                        continue;
                    }
                    let (from, to) = (wrong.offset, wrong.offset + wrong.len);
                    for (x, y, w, h) in bands(at(wrong.block, from), at(wrong.block, to)) {
                        squiggle(snapshot, x, x + w, y + h - 2.0, palette.misspelt);
                    }
                }
            }

            // A grammar finding: a wavy line in the accent for grammar and punctuation, a
            // dotted one in the dimmed ink for typography and style (`doc/grammar.md`
            // decision 2). An empty one (a missing comma) is marked across its neighbours. Not
            // one ending at the caret: that is still being typed.
            for flag in self.grammar_flags(blocks.clone()) {
                let range = &flag.finding.range;
                if selection.is_none() && flag.block == caret.block && range.end == caret.offset {
                    continue;
                }
                let (from, to) = if range.is_empty() {
                    (range.start.saturating_sub(1), range.end + 1)
                } else {
                    (range.start, range.end)
                };
                let quiet = matches!(
                    flag.finding.kind,
                    grind_text::grammar::Kind::Typography | grind_text::grammar::Kind::Style
                );
                for (x, y, w, h) in bands(at(flag.block, from), at(flag.block, to)) {
                    if quiet {
                        dotted(snapshot, x, x + w, y + h - 1.0, palette.on_paper);
                    } else {
                        squiggle(snapshot, x, x + w, y + h - 2.0, palette.grammar);
                    }
                }
            }

            // A bookmark contributes no characters, so it is the one part of a text document a
            // reader cannot see (`doc/view-modes.md` §3.6): a tick at its offset, and its name
            // past the end of its line, where it cannot cover the text.
            if self.names.get() {
                let viewport = app.get_viewport(blocks.clone());
                for index in blocks {
                    let Some(block) = viewport.get(index) else {
                        continue;
                    };
                    for (offset, name) in &block.marks {
                        let anchor = at(index, *offset);
                        let Some((x, y, h)) = spot_of(shown, anchor) else {
                            continue;
                        };
                        snapshot.append_color(&palette.on_paper, &rect(x - 1.0, y, 2.0, h));
                        let end = place::line_bounds(set, anchor)
                            .and_then(|(_, end)| spot_of(shown, end))
                            .map_or(x, |(x, ..)| x);
                        let label = self
                            .obj()
                            .create_pango_layout(Some(&format!("  \u{2039}{name}\u{203a}")));
                        snapshot.save();
                        snapshot.translate(&graphene::Point::new(end as f32, y as f32));
                        snapshot.append_layout(&label, &palette.on_paper);
                        snapshot.restore();
                    }
                }
            }

            let Some((x, y, h)) = spot_of(shown, caret) else {
                return;
            };
            // The input method's candidate window goes under the caret wherever a scroll or a
            // zoom put it, and this paint is where both have been settled.
            let (left, top) = self.scrolled();
            self.im.set_cursor_location(&gdk::Rectangle::new(
                (x - left) as i32,
                (y - top) as i32,
                1,
                h as i32,
            ));
            if composing.is_some() {
                snapshot.append_color(&palette.accent, &rect(x, y, CARET, h));
                return;
            }
            if selection.is_none() && self.obj().is_focus() && self.lit.get() {
                snapshot.append_color(&palette.accent, &rect(x, y, CARET, h));
            }
        }

        // --- pictures ---

        /// The picture the selection is, when it is exactly one, and its frame in the strip.
        pub(super) fn held_picture(&self, shown: &Shown) -> Option<(Caret, Frame)> {
            let (from, to) = self.selection()?;
            if from.block != to.block || to.offset != from.offset + 1 {
                return None;
            }
            Some((from, picture_frame(shown, from)?))
        }

        /// What a press at a point in the widget takes hold of: a handle of the selected
        /// picture, else the body of the picture under it.
        fn grip_at(&self, x: f64, y: f64) -> Option<(Caret, Grip, Frame)> {
            let shown = self.shown()?;
            let (left, top) = self.scrolled();
            let (x, y) = (x + left, y + top);
            if let Some((at, frame)) = self.held_picture(&shown)
                && let Some(grip) =
                    Frame::grip_at(&frame, true, x, y, Frame::HANDLE, Frame::HANDLE_SLOP)
            {
                return Some((at, grip, frame));
            }
            let page = shown.strip.page_at(y)?;
            let (px, py) = shown.strip.on_page(page, x, y)?;
            let (at, _) = place::picture_at(&shown.set, page, px, py)?;
            Some((at, Grip::Body, picture_frame(&shown, at)?))
        }

        /// The table column's edge at a point in the widget.
        fn column_at(&self, x: f64, y: f64) -> Option<grind_print::strip::ColumnGrip> {
            let shown = self.shown()?;
            let (left, top) = self.scrolled();
            let (x, y) = (x + left, y + top);
            grind_print::strip::ColumnGrip::at(&*self.app()?, &shown.set, &shown.strip, x, y)
        }

        /// A press on a picture selects it, and the drag that follows moves or resizes it; one on
        /// a table column's edge takes hold of that. `false` when there is neither, and the press
        /// is the text's.
        pub fn take_hold(&self, x: f64, y: f64) -> bool {
            let Some((at, grip, start)) = self.grip_at(x, y) else {
                self.column.set(self.column_at(x, y));
                return self.column.get().is_some();
            };
            self.end_composition();
            self.edit(|editor, _| {
                editor.place(at, false);
                editor.place(
                    Caret {
                        offset: at.offset + 1,
                        ..at
                    },
                    true,
                );
                Ok(())
            });
            self.grab.set(Some(Grab {
                at,
                grip,
                start,
                now: start,
                moved: false,
            }));
            true
        }

        /// The pointer `(dx, dy)` from where it pressed: the frame follows. A corner keeps the
        /// picture's proportions unless Shift is held.
        pub fn drag_hold(&self, dx: f64, dy: f64, shift: bool) -> bool {
            if let Some(mut column) = self.column.get()
                && let Some(shown) = self.shown()
            {
                column.follow(&shown.strip, dx);
                self.column.set(Some(column));
                self.obj().queue_draw();
                return true;
            }
            let Some(mut grab) = self.grab.get() else {
                return false;
            };
            grab.moved |= !Frame::is_click(dx, dy, Frame::CLICK_SLOP);
            if grab.moved {
                let keep = grab.grip.is_corner() != shift;
                grab.now = Frame::dragged(&grab.start, grab.grip, dx, dy, Frame::MIN_SIZE, keep);
            }
            self.grab.set(Some(grab));
            self.obj().queue_draw();
            true
        }

        /// The button came up: the drag is written, as one undo step, and the picture stays
        /// selected where it now is.
        pub fn let_go(&self) -> bool {
            if let Some(column) = self.column.take() {
                self.obj().queue_draw();
                self.edit(|_, app| column.drop(app).map_err(|e| e.to_string()));
                return true;
            }
            let Some(grab) = self.grab.take() else {
                return false;
            };
            self.obj().queue_draw();
            let Some(shown) = self.shown() else {
                return true;
            };
            if !grab.moved {
                return true;
            }
            let at = grab.at;
            if grab.grip == Grip::Body {
                let Some(to) = Self::drop_caret(&shown, &grab) else {
                    return true;
                };
                self.edit(|editor, app| {
                    let now = app.move_image(at, to).map_err(|e| e.to_string())?;
                    editor.place(now, false);
                    editor.place(
                        Caret {
                            offset: now.offset + 1,
                            ..now
                        },
                        true,
                    );
                    Ok(())
                });
            } else {
                // Pixels in the strip to centimetres on paper.
                let cm =
                    |pixels: f64| format!("{:.3}cm", pixels / shown.strip.scale() / 72.0 * 2.54);
                let (width, height) = (cm(grab.now.w), cm(grab.now.h));
                self.edit(|_, app| {
                    app.resize_image(at, width, height)
                        .map_err(|e| e.to_string())
                });
            }
            true
        }

        /// The caret a picture dragged by its body would go to: under the middle of its left
        /// edge, where the pointer put it. `None` where it already is.
        fn drop_caret(shown: &Shown, grab: &Grab) -> Option<Caret> {
            let (x, y) = (grab.now.x, grab.now.y + grab.now.h / 2.0);
            let page = shown.strip.page_at(y)?;
            let (x, y) = shown.strip.on_page(page, x, y)?;
            let to = place::hit(&shown.set, page, x, y)?;
            let after = Caret {
                offset: grab.at.offset + 1,
                ..grab.at
            };
            (to != grab.at && to != after).then_some(to)
        }

        // --- input ---

        fn key_pressed(
            &self,
            keyval: gtk::gdk::Key,
            state: gtk::gdk::ModifierType,
        ) -> glib::Propagation {
            let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            // A key the table does not claim travels on — to the window's actions (Ctrl+S,
            // Ctrl+Z) and to the input method, which turns a keystroke into the text meant.
            let Some(intent) = key_of(keyval).and_then(|key| intent_for(key, ctrl, shift)) else {
                return glib::Propagation::Proceed;
            };
            match intent {
                Intent::Move { motion, extend } => self.go(motion, extend),
                Intent::Split => self.split(),
                Intent::PageBreak => self.page_break(),
                Intent::Erase { unit, forward } => self.erase(unit, forward),
                // Tab is structural where there is structure to change — it nests a list item, it
                // indents a block from its front — and a `text:tab` mid-sentence. Shift+Tab with
                // nothing to un-nest does nothing.
                Intent::Tab { back } => {
                    self.edit(|editor, app| editor.tab(app, back));
                }
            }
            glib::Propagation::Stop
        }

        /// Change the caret block's list depth, or make a list item of a block the caret is at the
        /// front of ([`grind_text::indent_kind`]). `false` when neither applied, leaving Tab to
        /// mean a tab character.
        pub fn indent(&self, by: i32) -> bool {
            let Some(app) = self.app() else { return false };
            let caret = self.caret();
            let index = caret.block;
            let viewport = app.get_viewport(index..index + 1);
            let Some(block) = viewport.get(index) else {
                return false;
            };
            let Some(kind) = grind_text::indent_kind(&block.kind, caret.offset, by) else {
                return false;
            };
            if let Err(error) = app.set_kind(index, kind) {
                self.notice(error.to_string());
            }
            true
        }

        /// Every motion, routed to the core's editor over the pages. `extend` is Shift: it grows
        /// the selection from wherever the caret was. A page is however many of the caret's lines
        /// fit, less one, so the line you were reading is still on screen after the jump.
        pub fn go(&self, motion: Motion, extend: bool) {
            let Some(shown) = self.shown() else { return };
            let page = place::locate(&shown.set, self.caret()).map_or(1, |spot| {
                let line = f64::from(spot.height) * shown.strip.scale();
                ((f64::from(self.obj().height()) / line.max(1.0)) as isize - 1).max(1)
            });
            self.end_composition();
            self.edit(|editor, app| {
                editor.navigate(app, &*shown.set, motion, extend, page);
                Ok(())
            });
        }

        /// The caret, where an edit lands.
        pub fn caret(&self) -> Caret {
            self.editor.borrow().caret
        }

        /// One change to the editor, then everything a changed caret asks for ([`Doc::settle`]);
        /// a refusal is the core's sentence, told to the listeners.
        pub fn edit<T>(
            &self,
            change: impl FnOnce(&mut Editor, &App) -> Result<T, String>,
        ) -> Option<T> {
            let app = self.app()?;
            let result = change(&mut self.editor.borrow_mut(), &app);
            match result {
                Ok(value) => {
                    self.settle(&app);
                    Some(value)
                }
                Err(error) => {
                    self.notice(error);
                    None
                }
            }
        }

        /// The caret a point in the widget means: the page under it, or the nearer of two, and
        /// on that page [`place::hit`] — a click in a margin is the text beside it.
        pub(super) fn caret_at(&self, x: f64, y: f64) -> Option<Caret> {
            let shown = self.shown()?;
            let (left, top) = self.scrolled();
            let (x, y) = (x + left, y + top);
            let page = shown.strip.page_at(y)?;
            let (x, y) = shown.strip.on_page(page, x, y)?;
            place::hit(&shown.set, page, x, y)
        }

        /// The press that starts a click or a drag — no telling which yet, so both are seeded
        /// alike. Shift extends the selection from the caret, as Shift+arrow does; a plain press
        /// anchors a fresh one here, which [`Doc::drag_to`] grows and which costs nothing when the
        /// button comes back up in place (an empty selection is [`Doc::selection`]'s none).
        pub fn click(&self, x: f64, y: f64, shift: bool) {
            let Some(caret) = self.caret_at(x, y) else {
                return;
            };
            self.end_composition();
            self.edit(|editor, _| {
                editor.place(caret, shift);
                Ok(())
            });
        }

        /// How many presses in a row this one makes: one more than the last when it came within
        /// the desktop's double-click time and a few pixels of it, and one otherwise.
        pub fn count_press(&self, time: u32, x: f64, y: f64) -> u8 {
            let settings = gtk::Settings::default();
            let window = settings
                .as_ref()
                .map_or(400, gtk::Settings::gtk_double_click_time)
                .max(1) as u32;
            let distance = f64::from(
                settings
                    .as_ref()
                    .map_or(5, gtk::Settings::gtk_double_click_distance)
                    .max(1),
            );
            let count = match self.presses.get() {
                Some((then, px, py, count))
                    if time.wrapping_sub(then) <= window
                        && (x - px).abs() <= distance
                        && (y - py).abs() <= distance =>
                {
                    // Past three it starts again at the word, the way a text field cycles.
                    count % 3 + 1
                }
                _ => 1,
            };
            self.presses.set(Some((time, x, y, count)));
            count
        }

        /// Select the word under a point — or, with `block`, its whole paragraph. The word is
        /// [`grind_text::word::around`]'s, so every shell that selects one agrees on where it
        /// ends.
        pub fn select_around(&self, x: f64, y: f64, block: bool) {
            let Some(caret) = self.caret_at(x, y) else {
                return;
            };
            self.end_composition();
            self.edit(|editor, app| {
                if block {
                    editor.select_block(app, caret);
                } else {
                    editor.select_word(app, caret);
                }
                Ok(())
            });
        }

        /// Open the right-click menu at a point, moving the caret there first unless the point
        /// is inside the selection — a right-click on selected text is about that text.
        fn open_menu(&self, x: f64, y: f64) {
            let Some(menu) = self.menu.get() else { return };
            // Over a misspelt word the menu leads with what it might have been. Asked for here,
            // one word at a time, because a suggestion costs tens of milliseconds.
            let spot = self.misspelling_at(x, y);
            if let Some(caret) = self.caret_at(x, y) {
                let inside = self
                    .selection()
                    .is_some_and(|(from, to)| from <= caret && caret <= to);
                if !inside {
                    self.move_caret(caret);
                }
            }
            let model = super::context_menu_model(self.here());
            if let (Some(wrong), Some(app)) = (&spot, self.app()) {
                let spelling = super::spelling_menu_model(&app.suggest(&wrong.word));
                model.insert_section(0, None, &spelling);
            }
            // A grammar finding under the point leads, ahead of a misspelling inside it.
            let finding = self.caret_at(x, y).and_then(|caret| self.grammar_at(caret));
            if let Some(flag) = &finding {
                model.insert_section(0, None, &super::grammar_menu_model(&flag.finding));
            }
            menu.set_menu_model(Some(&model));
            self.spot.replace(spot);
            self.grammar_spot.replace(finding);
            menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            menu.popup();
        }

        /// What the caret is at: a picture, a note's citation, a table.
        fn here(&self) -> Here {
            let Some(app) = self.app() else {
                return Here::default();
            };
            let caret = self.caret();
            let viewport = app.get_viewport(caret.block..caret.block + 1);
            Here {
                picture: viewport
                    .get(caret.block)
                    .and_then(|block| grind_text::picture::at(block, caret.offset))
                    .is_some(),
                note: app.note_near(caret).is_some(),
                table: app.table(caret.block).is_some(),
            }
        }

        /// The misspelt word under a point, if there is one.
        fn misspelling_at(&self, x: f64, y: f64) -> Option<grind_text::Misspelling> {
            self.speller.borrow().as_ref()?;
            let caret = self.caret_at(x, y)?;
            self.app()?
                .misspellings(caret.block..caret.block + 1)
                .into_iter()
                .find(|m| m.offset <= caret.offset && caret.offset <= m.offset + m.len)
        }

        /// Every grammar finding in `blocks`; the checker leaves out the ignored rules.
        pub fn grammar_flags(
            &self,
            blocks: std::ops::Range<usize>,
        ) -> Vec<grind_text::grammar::Flag> {
            self.app().map_or_else(Vec::new, |app| app.grammar(blocks))
        }

        /// The grammar finding at a caret, if one covers it.
        pub fn grammar_at(&self, caret: Caret) -> Option<grind_text::grammar::Flag> {
            self.grammar_flags(caret.block..caret.block + 1)
                .into_iter()
                .find(|flag| {
                    flag.finding.range.start <= caret.offset
                        && caret.offset <= flag.finding.range.end
                })
        }

        /// Replace the finding the menu was opened on with `with` — one undo step, in the core,
        /// refused if its text has changed since.
        pub fn correct_grammar(&self, with: &str) {
            let Some(flag) = self.grammar_spot.take() else {
                return;
            };
            let Some(app) = self.app() else { return };
            let range = flag.finding.range.clone();
            let covered: String = app
                .get_viewport(flag.block..flag.block + 1)
                .get(flag.block)
                .map_or_default(|view| {
                    view.text
                        .chars()
                        .skip(range.start)
                        .take(range.len())
                        .collect()
                });
            match app.correct(flag.caret(), &covered, with) {
                Ok(()) => self.move_caret(Caret {
                    offset: range.start + with.chars().count(),
                    ..flag.caret()
                }),
                Err(error) => self.notice(error.to_string()),
            }
        }

        /// Stop drawing the rule of the finding the menu was opened on, and remember that.
        fn ignore_grammar_rule(&self) {
            let Some(flag) = self.grammar_spot.take() else {
                return;
            };
            let rule = flag.finding.rule;
            let mut setting = grind_grammar::setting::Setting::load();
            if !setting.ignored.contains(&rule)
                && let Err(why) = setting.change(|setting| setting.ignored.push(rule))
            {
                self.notice(why);
            }
            if let Some(app) = self.app() {
                app.set_checker(grind_grammar::checker(&setting));
            }
            self.obj().queue_draw();
        }

        /// Replace the word the menu was opened on with `with` — one undo step, in the core.
        fn correct(&self, with: &str) {
            let Some(wrong) = self.spot.take() else {
                return;
            };
            let Some(app) = self.app() else { return };
            let at = Caret {
                block: wrong.block,
                offset: wrong.offset,
            };
            match app.correct(at, &wrong.word, with) {
                Ok(()) => self.move_caret(Caret {
                    offset: wrong.offset + with.chars().count(),
                    ..at
                }),
                Err(error) => self.notice(error.to_string()),
            }
        }

        /// Accept the word the menu was opened on: for this session (Ignore All), or in the
        /// person's own word list as well (Add to Dictionary).
        fn keep(&self, add: bool) {
            let Some(wrong) = self.spot.take() else {
                return;
            };
            let Some(speller) = self.speller.borrow().clone() else {
                return;
            };
            speller.accept(&wrong.word);
            if add && let Err(error) = grind_spell::personal::add(&wrong.word) {
                self.notice(tr!(
                    "Could not add {word} to your word list: {error}",
                    word = format!("{:?}", wrong.word),
                    error = error
                ));
            }
            self.obj().queue_draw();
        }

        /// The link under a point, if the point is on one — its characters, not merely next to
        /// them, so a click just past a link's end is a click in the plain text after it.
        pub fn link_under(&self, x: f64, y: f64) -> Option<grind_text::Link> {
            let caret = self.caret_at(x, y)?;
            let link = self.app()?.link_at(caret).ok()??;
            (link.from <= caret && caret <= link.to).then_some(link)
        }

        /// Follow the link under a point, if there is one: tell the listeners its target.
        pub fn follow(&self, x: f64, y: f64) -> bool {
            let Some(link) = self.link_under(x, y) else {
                return false;
            };
            for hook in self.on_link.borrow().iter() {
                hook(link.href.clone());
            }
            true
        }

        pub fn caret_rect(&self) -> Option<gtk::gdk::Rectangle> {
            let (x, y, height) = self.point_of(self.caret())?;
            Some(gtk::gdk::Rectangle::new(
                x as i32,
                y as i32,
                1,
                height as i32,
            ))
        }

        /// Where a caret is drawn in the widget: its x, its top and its height, in pixels.
        /// `None` before the first allocation, or for a caret in text on no page.
        pub fn point_of(&self, caret: Caret) -> Option<(f64, f64, f64)> {
            if self.obj().width() == 0 {
                return None;
            }
            let (x, y, height) = spot_of(&*self.shown()?, caret)?;
            let (left, top) = self.scrolled();
            Some((x - left, y - top, height))
        }

        /// Dragging with the button down: the anchor [`Doc::click`] planted stays put and
        /// only the caret follows the pointer, which is what grows the highlighted band.
        pub fn drag_to(&self, x: f64, y: f64) {
            let Some(caret) = self.caret_at(x, y) else {
                return;
            };
            self.edit(|editor, _| {
                editor.place(caret, true);
                Ok(())
            });
        }

        // --- selection ---

        /// The selected range in document order, or `None` when nothing is selected.
        pub fn selection(&self) -> Option<(Caret, Caret)> {
            self.editor.borrow().selection()
        }

        // --- the clipboard ---

        /// The selected text, blocks joined by a newline — a document has no character for a
        /// block boundary, and `\n` is what every other application means by one.
        pub fn selected_text(&self) -> Option<String> {
            let app = self.app()?;
            self.editor.borrow().selected_text(&app)
        }

        /// Text in at the caret, replacing the selection; a newline splits a block, as pasting two
        /// paragraphs must. Pasted text is **not** read as markdown, unlike [`Doc::type_text`]:
        /// turning somebody's asterisks into bold would be editing what it was handed.
        pub fn paste_text(&self, text: &str) {
            self.end_composition();
            self.edit(|editor, app| editor.paste(app, text));
        }

        /// [`Self::paste_text`] with the clipboard's HTML beside it, whose table becomes a table.
        pub fn paste_rich(&self, text: &str, html: Option<&str>) {
            self.end_composition();
            self.edit(|editor, app| editor.paste_rich(app, text, html));
        }

        // --- editing ---

        /// A typed character, read as markdown-shaped notation as it lands
        /// (`grind_text::markdown`): `**bold**` becomes bold and its markers go, `# ` makes a
        /// heading, three backticks fence a code paragraph. One `App::type_markdown` action, so one
        /// Ctrl+Z takes back the whole of `**bold**`. The input method's commit arrives here too,
        /// and its typing takes the composition out of the document.
        pub fn type_text(&self, text: &str) {
            let Some(app) = self.app() else { return };
            // A document with no blocks at all has nowhere to put a character, and the first
            // thing anybody does with an empty window is type into it.
            if app.block_count() == 0
                && let Err(error) = app.insert(0, BlockKind::Paragraph, "")
            {
                return self.notice(error.to_string());
            }
            self.edit(|editor, app| editor.type_text(app, text));
        }

        pub fn split(&self) {
            self.edit(Editor::split);
        }

        /// Ctrl+Enter: the split Enter makes, the second part starting a page
        /// (`App::break_page`). Backspace at the front of that page joins them again.
        pub fn page_break(&self) {
            self.edit(Editor::break_page);
        }

        /// Backspace and Delete, by a character or a word: the selection if there is one,
        /// otherwise as far as that motion goes — and at a block's edge the boundary itself.
        pub fn erase(&self, unit: Unit, forward: bool) {
            let Some(shown) = self.shown() else { return };
            self.end_composition();
            self.edit(|editor, app| editor.erase(app, &*shown.set, unit, forward));
        }

        // --- the caret ---

        /// Put the caret somewhere with nothing selected, and forget any style it was holding for
        /// the next character: a pending Bold belongs to where it was pressed.
        pub fn move_caret(&self, caret: Caret) {
            self.end_composition();
            self.edit(|editor, _| {
                editor.place(caret, false);
                Ok(())
            });
        }

        /// The input method's text, `cursor` characters into it, set into the document at the
        /// caret — a selection there is replaced first, as the commit would — or taken out
        /// again when `text` is empty.
        pub(super) fn compose(&self, text: &str, cursor: usize) {
            let Some(app) = self.app() else { return };
            let result = self.editor.borrow_mut().mark(&app, text, cursor..cursor);
            match result {
                Ok(()) => {
                    self.scroll_into_view();
                    self.obj().queue_draw();
                }
                Err(error) => self.notice(error),
            }
        }

        /// A composition the caret leaves is dropped, here and in the input method.
        fn end_composition(&self) {
            if self.editor.borrow().composing.is_none() {
                return;
            }
            self.im.reset();
            if let Some(app) = self.app() {
                self.editor.borrow_mut().end_composing(&app);
            }
        }

        /// Everything a changed caret asks for: inside the document, scrolled into view, told to
        /// assistive technology and the listeners, blinking again, repainted.
        fn settle(&self, app: &App) {
            self.editor.borrow_mut().clamp(app);
            self.scroll_into_view();
            self.announce();
            self.blink();
            self.obj().queue_draw();
            let caret = self.caret();
            for hook in self.on_moved.borrow().iter() {
                hook(caret);
            }
        }

        /// The pointer's shape at a point in the widget, by its CSS name.
        pub(super) fn pointer_over(&self, x: f64, y: f64) -> &'static str {
            let Some(shown) = self.shown() else {
                return "default";
            };
            let (left, top) = self.scrolled();
            let on_paper = shown.strip.page_at(y + top).and_then(|page| {
                let sheet = shown.strip.sheet(page)?;
                let (x, y) = (x + left - sheet.x, y + top - sheet.y);
                ((0.0..sheet.width).contains(&x) && (0.0..sheet.height).contains(&y)).then_some(())
            });
            if let Some((_, grip, _)) = self.grip_at(x, y) {
                return grip.cursor();
            }
            if self.column.get().or_else(|| self.column_at(x, y)).is_some() {
                return "col-resize";
            }
            match on_paper {
                None => "default",
                Some(()) if self.link_under(x, y).is_some() => "pointer",
                Some(()) => "text",
            }
        }

        /// Find the needle again, in the document as it is now.
        pub fn refind(&self) {
            let found = match (self.needle.borrow().as_deref(), self.app()) {
                (Some(needle), Some(app)) => grind_text::find::hits(&app, needle)
                    .into_iter()
                    .map(|from| (from, grind_text::find::end_of(from, needle)))
                    .collect(),
                _ => Vec::new(),
            };
            self.found.replace(found);
        }

        /// Show the caret and start it blinking again, as the desktop's settings say: a full
        /// blink every `gtk-cursor-blink-time`, and still after `gtk-cursor-blink-timeout`
        /// seconds of it, so an idle window stops repainting.
        pub fn blink(&self) {
            self.stop_blinking();
            self.lit.set(true);
            let Some(settings) = gtk::Settings::default() else {
                return;
            };
            if !settings.is_gtk_cursor_blink() || !self.obj().is_focus() {
                return;
            }
            let half = u64::try_from(settings.gtk_cursor_blink_time().max(200) / 2).unwrap_or(600);
            let turns = u64::try_from(settings.gtk_cursor_blink_timeout().max(1))
                .unwrap_or(10)
                .saturating_mul(1000)
                / half;
            let left = Cell::new(turns);
            let source = glib::timeout_add_local(
                std::time::Duration::from_millis(half),
                glib::clone!(
                    #[weak(rename_to = doc)]
                    self.obj(),
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        let imp = doc.imp();
                        left.set(left.get().saturating_sub(1));
                        let done = left.get() == 0 && imp.lit.get();
                        imp.lit.set(!imp.lit.get() || done);
                        doc.queue_draw();
                        if done {
                            imp.blinking.replace(None);
                            return glib::ControlFlow::Break;
                        }
                        glib::ControlFlow::Continue
                    }
                ),
            );
            self.blinking.replace(Some(source));
        }

        pub fn stop_blinking(&self) {
            if let Some(source) = self.blinking.take() {
                source.remove();
            }
            self.lit.set(true);
        }

        /// History and edits move blocks around underneath the caret, so put it somewhere
        /// that exists.
        pub fn clamp_caret(&self) {
            let Some(app) = self.app() else { return };
            self.editor.borrow_mut().clamp(&app);
        }

        pub(super) fn scroll_into_view(&self) {
            let widget = self.obj();
            // Before the first allocation there is no view to scroll into.
            if widget.width() == 0 || widget.height() == 0 {
                return;
            }
            // An edit that grew the document (Enter on the last line) is followed before the
            // next allocation sizes the scrollbar for it, and an adjustment clamps a value past
            // its old end — so the caret stopped a line short of the view. Size it now.
            self.size_scrollbars(widget.width(), widget.height());
            self.reveal(self.caret());
        }

        /// Scroll so `at` is in view, a little room either side.
        pub(super) fn reveal(&self, at: Caret) {
            let widget = self.obj();
            let Some(shown) = self.shown() else { return };
            let Some((x, y, height)) = spot_of(&shown, at) else {
                return;
            };
            let (across, down) = shown.strip.size();
            if let Some(adjustment) = self.vadjustment.borrow().as_ref() {
                let view = f64::from(widget.height());
                adjustment.set_value(if self.centred.get() {
                    grind_text::layout::centre(view, down, y, height)
                } else {
                    strip::follow(adjustment.value(), view, down, y, height)
                });
            }
            // A little room either side, so the caret is not on the window's very edge.
            if let Some(adjustment) = self.hadjustment.borrow().as_ref() {
                let view = f64::from(widget.width());
                let room = strip::GAP;
                let to = strip::follow(adjustment.value(), view, across, x - room, 2.0 * room);
                adjustment.set_value(to);
            }
        }

        /// Scroll so the caret's line is at the top of the view, a little room above it; the
        /// adjustment holds it back at the end of the document.
        pub(super) fn scroll_to_top(&self) {
            if self.obj().width() == 0 {
                self.pending_top.set(true);
                return;
            }
            let Some(shown) = self.shown() else { return };
            let Some((_, y, _)) = spot_of(&shown, self.caret()) else {
                return;
            };
            if let Some(adjustment) = self.vadjustment.borrow().as_ref() {
                adjustment.set_value((y - strip::GAP).max(0.0));
            }
        }

        /// Size both scrollbars to the strip of pages in a window this big.
        pub(super) fn size_scrollbars(&self, width: i32, height: i32) {
            let Some(shown) = self.shown() else { return };
            let (across, down) = shown.strip.size();
            // A line of twelve-point text, which is what a wheel notch is counted in.
            let line = 16.0 * shown.strip.scale();
            configure(
                self.hadjustment.borrow().as_ref(),
                f64::from(width).max(1.0),
                across,
                line,
            );
            configure(
                self.vadjustment.borrow().as_ref(),
                f64::from(height).max(1.0),
                down,
                line,
            );
        }

        /// The accessibility floor: a custom-drawn document has no other way to tell assistive
        /// technology the caret moved, so every move speaks the block's address and text.
        fn announce(&self) {
            let Some(app) = self.app() else { return };
            let caret = self.caret();
            let address = loc::format_offset(caret.block, caret.offset);
            let message = match app.input_text(caret.block) {
                Ok(text) if !text.is_empty() => format!("{address}: {text}"),
                _ => address,
            };
            if !crate::theme::heard(&*self.obj()) {
                return;
            }
            self.obj()
                .announce(&message, gtk::AccessibleAnnouncementPriority::Medium);
        }

        fn notice(&self, message: String) {
            for hook in self.on_notice.borrow().iter() {
                hook(message.clone());
            }
        }
    }

    /// The pages as set, and where each sits at one zoom in one window.
    pub struct Shown {
        pub set: Rc<grind_print::ops::Document>,
        pub strip: Strip,
        /// The window's width and the scale, as bits: what the strip was built for.
        key: (u64, u64),
    }

    /// One page's pixels, and the page and scale they were drawn from.
    /// A picture taken hold of (`doc/chart-handling.md`'s rules, on a page): its place in the
    /// text, which part of it the pointer has, and its frame in the strip where the press found
    /// it and where the drag has put it. Nothing is written until the button comes up.
    #[derive(Clone, Copy, Debug)]
    pub struct Grab {
        at: Caret,
        grip: Grip,
        start: Frame,
        now: Frame,
        /// Whether the pointer has gone further than a click.
        moved: bool,
    }

    pub struct Tile {
        page: Arc<grind_print::ops::Page>,
        scale: u32,
        texture: gdk::Texture,
    }

    impl Tile {
        /// Whether this is a raster of `page`, at whatever zoom.
        fn holds(&self, page: &Arc<grind_print::ops::Page>) -> bool {
            Arc::ptr_eq(&self.page, page) || *self.page == **page
        }
    }

    /// Where the picture at `at` is drawn in the strip, in pixels.
    pub(super) fn picture_frame(shown: &Shown, at: Caret) -> Option<Frame> {
        let (page, drawn) = place::picture_box(&shown.set, at)?;
        let (x, y) = shown.strip.in_strip(page, drawn.x, drawn.y)?;
        let scale = shown.strip.scale();
        Some(Frame::new(
            x,
            y,
            f64::from(drawn.width) * scale,
            f64::from(drawn.height) * scale,
        ))
    }

    /// A selected object's outline: two pixels in the accent, just outside it.
    fn outline(snapshot: &gtk::Snapshot, frame: &Frame, ink: gdk::RGBA) {
        let (x, y, w, h) = (frame.x - 2.0, frame.y - 2.0, frame.w + 4.0, frame.h + 4.0);
        for (x, y, w, h) in [
            (x, y, w, 2.0),
            (x, y + h - 2.0, w, 2.0),
            (x, y, 2.0, h),
            (x + w - 2.0, y, 2.0, h),
        ] {
            snapshot.append_color(&ink, &rect(x, y, w, h));
        }
    }

    /// Where a caret is drawn in the strip: its x, its top and its height, in pixels.
    fn spot_of(shown: &Shown, caret: Caret) -> Option<(f64, f64, f64)> {
        let spot = place::locate(&shown.set, caret)?;
        let (x, y) = shown.strip.in_strip(spot.page, spot.x, spot.top)?;
        Some((x, y, f64::from(spot.height) * shown.strip.scale()))
    }

    /// A wavy underline from `left` to `right` with its troughs on `y` — a misspelt word's mark,
    /// which every word processor draws this way so that it cannot be mistaken for underlined text.
    fn squiggle(snapshot: &gtk::Snapshot, left: f64, right: f64, y: f64, ink: gtk::gdk::RGBA) {
        const STEP: f32 = 2.0;
        if right - left < 1.0 {
            return;
        }
        let path = gtk::gsk::PathBuilder::new();
        let (left, right, y) = (left as f32, right as f32, y as f32);
        path.move_to(left, y);
        let mut at = left;
        let mut up = true;
        while at < right {
            at = (at + STEP).min(right);
            path.line_to(at, if up { y - STEP } else { y });
            up = !up;
        }
        snapshot.append_stroke(&path.to_path(), &gtk::gsk::Stroke::new(1.0), &ink);
    }

    /// A dotted underline from `left` to `right` on `y` — a typography or style finding's mark,
    /// quieter than a squiggle.
    fn dotted(snapshot: &gtk::Snapshot, left: f64, right: f64, y: f64, ink: gtk::gdk::RGBA) {
        let mut at = left;
        while at + 1.0 <= right {
            snapshot.append_color(&ink, &rect(at, y, 1.5, 1.5));
            at += 3.0;
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> graphene::Rect {
        graphene::Rect::new(x as f32, y as f32, w as f32, h as f32)
    }

    /// Size a scrollbar. Unlike a spreadsheet's, a document has an end, so `upper` is
    /// simply how big it is.
    fn configure(adjustment: Option<&gtk::Adjustment>, page: f64, height: f64, step: f64) {
        let Some(adjustment) = adjustment else { return };
        let upper = height.max(page);
        adjustment.configure(
            adjustment.value().clamp(0.0, (upper - page).max(0.0)),
            0.0,
            upper,
            // A wheel notch is three lines, which is what every other document view does.
            step * 3.0,
            (page - step).max(step),
            page,
        );
    }

    /// A GDK keyval as `grind_text::caret::Key`, or `None` for one a text view does not claim.
    /// The keypad duplicates matter: a numeric-keypad arrow with Num Lock off is a different
    /// keyval and the same intent.
    fn key_of(keyval: gtk::gdk::Key) -> Option<Key> {
        use gtk::gdk::Key as K;
        match keyval {
            K::Left | K::KP_Left => Some(Key::Left),
            K::Right | K::KP_Right => Some(Key::Right),
            K::Up | K::KP_Up => Some(Key::Up),
            K::Down | K::KP_Down => Some(Key::Down),
            K::Home | K::KP_Home => Some(Key::Home),
            K::End | K::KP_End => Some(Key::End),
            K::Page_Up | K::KP_Page_Up => Some(Key::PageUp),
            K::Page_Down | K::KP_Page_Down => Some(Key::PageDown),
            K::Return | K::KP_Enter => Some(Key::Return),
            // `ISO_Left_Tab` is what a keyboard sends for Shift+Tab, and a shell that only
            // matched `Tab` would leave Shift+Tab moving the focus out of the document.
            K::Tab | K::KP_Tab | K::ISO_Left_Tab => Some(Key::Tab),
            K::BackSpace => Some(Key::Backspace),
            K::Delete | K::KP_Delete => Some(Key::Delete),
            _ => None,
        }
    }
}

/// Resolve a typed address — `p12`, `#intro`, `§2.1.3` — against the document as it is. `#intro`
/// and `§2.1` survive edits above them where a line number does not, which is why this window has
/// a Go to box.
pub fn caret_of(app: &App, address: &str) -> Result<Caret, String> {
    app.caret_of(address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_print::place;
    use grind_text::BlockKind;

    /// **Every case that needs a widget, in one test, on one thread — on purpose.** GTK may be
    /// initialised once and used only from that thread, and the test harness gives every `#[test]`
    /// a thread of its own, even at `--test-threads=1`. So the cases are plain functions with this
    /// one entry point, each naming itself as it starts.
    ///
    /// **With no display it skips**; `gtk.yml` gives it one. Everything decidable without one is in `strip.rs`, `grind_text::caret` and
    /// `grind_print::place`.
    #[test]
    fn the_widget() {
        if gtk::init().is_err() {
            eprintln!("no display — skipping the widget cases");
            return;
        }
        for (name, case) in CASES {
            eprintln!("  widget case: {name}");
            case();
        }
    }

    /// The cases, in the order they run. A new one is added here and nowhere else — a
    /// function with `#[test]` on it would be a second thread and would take GTK down with it.
    const CASES: &[(&str, fn())] = &[
        (
            "typing, Enter and Backspace reach the document",
            typing_enter_and_backspace_reach_the_document,
        ),
        (
            "Shift extends a selection and typing replaces it",
            shift_extends_a_selection_and_typing_replaces_it,
        ),
        (
            "dragging the mouse selects text",
            dragging_the_mouse_selects_text,
        ),
        (
            "a picture is selected, resized by a handle and moved by its body",
            a_picture_is_selected_resized_and_moved,
        ),
        (
            "a table column's edge is dragged to make it wider",
            a_columns_edge_is_dragged,
        ),
        (
            "a click then two keystrokes types both",
            a_click_then_two_keystrokes_types_both,
        ),
        (
            "a double-click selects a word and a triple-click the paragraph",
            a_double_click_selects_a_word_and_a_triple_click_the_paragraph,
        ),
        (
            "a style pressed at a bare caret is what is typed next",
            a_style_pressed_at_a_bare_caret_is_what_is_typed_next,
        ),
        (
            "Ctrl+arrows move by word and Ctrl+Backspace erases one",
            ctrl_arrows_move_by_word_and_ctrl_backspace_erases_one,
        ),
        (
            "the find bar selects each hit in turn, ignoring case",
            the_find_bar_selects_each_hit_in_turn,
        ),
        (
            "the find bar replaces every exact occurrence",
            the_find_bar_replaces_every_exact_occurrence,
        ),
        (
            "a Title style is set on a taller line than the body",
            a_title_style_is_set_on_a_taller_line_than_the_body,
        ),
        (
            "a grammar finding is offered in the menu and corrected",
            a_grammar_finding_is_offered_in_the_menu_and_corrected,
        ),
        (
            "the paragraph after a picture starts below it",
            the_paragraph_after_a_picture_starts_below_it,
        ),
        (
            "Down moves by a wrapped line, not by a block",
            down_moves_by_a_wrapped_line_not_by_a_block,
        ),
        (
            "markdown as it is typed reaches the document",
            typing_markdown_formats_the_span,
        ),
        (
            "the pages are drawn on the desk, one under the other",
            the_pages_are_drawn_on_the_desk,
        ),
        (
            "a Markdown document is one column, as wide as the window lets it be",
            a_markdown_document_is_one_column,
        ),
        (
            "a composition is set in the line, and is no edit",
            a_composition_is_set_in_the_line,
        ),
        (
            "a zoom keeps the point under the pointer where it was",
            a_zoom_keeps_the_point_under_the_pointer,
        ),
        (
            "a page in the window is the preview's pixels",
            a_page_in_the_window_is_the_previews_pixels,
        ),
        (
            "Tab nests a list item and Shift+Tab ends the list",
            tab_nests_a_list_item_and_shift_tab_ends_the_list,
        ),
        (
            "the clipboard's two halves are plain text and blocks",
            the_clipboards_two_halves_are_plain_text_and_blocks,
        ),
        (
            "the code view shows the projection, tagged and marked",
            the_code_view_shows_the_projection,
        ),
        (
            "Enter on the last line scrolls the new one into view",
            enter_on_the_last_line_scrolls_the_new_one_into_view,
        ),
        (
            "a link is followed, and edited from Ctrl+K",
            a_link_is_followed_and_edited,
        ),
        (
            "the problems dialog builds from a document's findings",
            the_problems_dialog_builds,
        ),
    ];

    /// The findings dialog, built against a document with a finding — a skipped heading level.
    /// Here because every widget call in `lint.rs` needs the GTK thread, and pure tests cannot
    /// catch a dialog that panics on its first row.
    fn the_problems_dialog_builds() {
        let app = Arc::new(App::new());
        app.insert(0, BlockKind::Heading { level: 1 }, "One")
            .expect("inserts");
        app.insert(1, BlockKind::Heading { level: 3 }, "Too deep")
            .expect("inserts");
        let report = app.lint(&grind_text::lint::Options::default());
        assert!(
            report.diagnostics.iter().any(|d| d.rule == "heading-skip"),
            "the document really does have something to report: {:?}",
            report.diagnostics
        );

        let went = Rc::new(std::cell::RefCell::new(String::new()));
        let dialog = crate::lint::dialog(
            move |options| app.lint(options),
            move |address: &str| {
                went.borrow_mut().push_str(address);
                true
            },
        );
        assert_eq!(dialog.title().as_str(), "Check Document");
        assert!(dialog.child().is_some(), "it has content to show");
    }

    /// The other page of the window: the buffer holds the projection exactly, every token carries
    /// the tag the writer named it with, and the marked line is the one the cursor reports. Here
    /// because it needs a `gtk::TextView` and the GTK thread.
    fn the_code_view_shows_the_projection() {
        let app = Arc::new(App::new());
        app.insert(0, BlockKind::Heading { level: 1 }, "Addresses")
            .expect("inserts");
        app.insert(1, BlockKind::Paragraph, "A paragraph.")
            .expect("inserts");
        let projection = app.project();

        let view = crate::code::build();
        crate::code::fill(&view, &projection, projection.line_of("p2"));
        let buffer = view.buffer();
        let text = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        assert_eq!(
            text,
            projection.text().trim_end_matches('\n'),
            "the buffer is the projection"
        );

        // The node name of the first line carries the writer's own tag, which is the whole of
        // "highlighting comes from the writer" made checkable.
        let at = buffer.iter_at_offset(text.find('h').expect("a heading node") as i32);
        assert!(
            at.has_tag(&buffer.tag_table().lookup("node").expect("the tag exists")),
            "`h` is tagged as a node"
        );

        // And the mark is where the caret's block is, both ways round.
        let line = projection.line_of("p2").expect("the paragraph is anchored");
        assert_eq!(crate::code::line_at_cursor(&view), line);
        crate::code::go_to(&view, 0);
        assert_eq!(crate::code::line_at_cursor(&view), 0);

        // `mark` must not move the cursor — it runs from the handler the cursor's move fired — so
        // marking a different line leaves the cursor where it was.
        crate::code::mark(&view, line);
        assert_eq!(
            crate::code::line_at_cursor(&view),
            0,
            "`mark` tags a line and moves nothing"
        );
    }

    /// A widget with a document in it and a size to lay it out at. Only ever called from
    /// [`the_widget`], which has already decided there is a display to build one on.
    fn shell(paragraphs: &[&str]) -> (Doc, Arc<App>) {
        let app = Arc::new(App::new());
        // The first paragraph goes into the one a new document already has (`Document::default`),
        // not in front of it.
        for (index, text) in paragraphs.iter().enumerate() {
            match index {
                0 => app.set_text(0, text).expect("sets"),
                _ => app
                    .insert(index, BlockKind::Paragraph, text)
                    .expect("inserts"),
            }
        }
        let doc = Doc::new(app.clone());
        // Unparented widgets have no size, and a caret motion measured at a width of zero
        // wraps every paragraph one character to the line.
        doc.allocate(600, 400, -1, None);
        (doc, app)
    }

    fn text(app: &App) -> String {
        app.get_viewport(0..app.block_count())
            .iter()
            .map(|block| block.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The shell's whole editing surface, driven the way the input method and the key
    /// controller drive it. What this proves is the wiring: every one of these is a core
    /// call, and getting the caret wrong afterwards is this file's own bug.
    fn typing_enter_and_backspace_reach_the_document() {
        let (doc, app) = shell(&["hello world"]);
        let imp = doc.imp();
        imp.move_caret(Caret {
            block: 0,
            offset: 5,
        });
        imp.type_text(" there");
        assert_eq!(text(&app), "hello there world");
        assert_eq!(doc.caret().offset, 11, "the caret follows what was typed");

        imp.split();
        assert_eq!(text(&app), "hello there\n world");
        assert_eq!(
            doc.caret(),
            Caret {
                block: 1,
                offset: 0
            }
        );

        // Backspace at the front of a block joins it back onto the one above.
        imp.erase(Unit::Char, false);
        assert_eq!(text(&app), "hello there world");
        assert_eq!(doc.caret().offset, 11);

        // And undo takes the three of them back out, in the core — this shell has no
        // history of its own and never will (doc/plan.md rule 2).
        for _ in 0..3 {
            assert!(app.undo());
        }
        assert_eq!(text(&app), "hello world");
    }

    /// Links: a Ctrl+click on one hands its target over (and a click beside it does not), and
    /// Ctrl+K links a selection, edits the link at a bare caret, inserts a target as its own text
    /// when there is neither, and removes one. How one is drawn is the raster's.
    fn a_link_is_followed_and_edited() {
        let (doc, app) = shell(&["read the spec today"]);
        let imp = doc.imp();
        let at = |offset| Caret { block: 0, offset };
        app.set_link(at(9), at(13), Some("https://x.org")).unwrap();
        doc.invalidate();

        // A point on "spec" is on the link; one on "read" is not.
        let followed = Rc::new(RefCell::new(Vec::new()));
        doc.connect_link(glib::clone!(
            #[strong]
            followed,
            move |href| followed.borrow_mut().push(href)
        ));
        let (x, y) = point_of(&doc, 10);
        assert!(imp.follow(x, y));
        let (x, y) = point_of(&doc, 1);
        assert!(!imp.follow(x, y));
        assert_eq!(*followed.borrow(), ["https://x.org"]);
        assert_eq!(imp.pointer_over(x, y), "text");
        let (x, y) = point_of(&doc, 10);
        assert_eq!(imp.pointer_over(x, y), "pointer", "a hand over the link");
        assert_eq!(imp.pointer_over(2.0, 2.0), "default", "the desk");

        let editor = crate::link::Editor::new(&app, &doc);
        // A selection is what gets linked.
        doc.select(at(0), at(4));
        editor.prepare();
        editor.link_to("#top").unwrap();
        assert_eq!(app.link(at(0), at(4)).unwrap().as_deref(), Some("#top"));
        // A bare caret inside a link edits the whole of it.
        doc.go_to(at(11));
        editor.prepare();
        editor.link_to("https://y.org").unwrap();
        let edited = app.link_at(at(11)).unwrap().unwrap();
        assert_eq!((edited.from, edited.to), (at(9), at(13)));
        assert_eq!(edited.href, "https://y.org");
        // With neither, the target is inserted as its own linked text.
        doc.go_to(at(19));
        editor.prepare();
        editor.link_to("https://z").unwrap();
        assert_eq!(text(&app), "read the spec todayhttps://z");
        assert_eq!(
            app.link_at(at(25)).unwrap().map(|l| l.href).as_deref(),
            Some("https://z")
        );
        assert!(editor.link_to("").is_err(), "an empty target is refused");
        // And Remove takes the link at the caret away, leaving the text.
        doc.go_to(at(10));
        editor.prepare();
        editor.unlink();
        assert_eq!(app.link_at(at(10)).unwrap(), None);
        assert_eq!(text(&app), "read the spec todayhttps://z");
    }

    /// Enter at the bottom of the window keeps the caret on screen: the caret move must follow a
    /// layout with the new line in it, and the scrollbar's range the longer document.
    fn enter_on_the_last_line_scrolls_the_new_one_into_view() {
        let (doc, app) = shell(&["first"]);
        let adjustment = gtk::Adjustment::default();
        doc.set_vadjustment(Some(&adjustment));
        doc.allocate(600, 400, -1, None);
        let imp = doc.imp();
        for _ in 0..60 {
            let last = app.block_count() - 1;
            imp.move_caret(Caret {
                block: last,
                offset: 0,
            });
            imp.split();
            // What the window's observer does once the edit has released the lock.
            doc.invalidate();
        }
        assert_eq!(app.block_count(), 61);
        assert!(adjustment.value() > 0.0, "the view scrolled at all");
        let (_, top, height) = imp.point_of(doc.caret()).expect("the caret is on a page");
        assert!(
            top >= 0.0 && top + height <= adjustment.page_size() + 0.5,
            "the caret's line ({top}..{}) is inside the view (..{})",
            top + height,
            adjustment.page_size()
        );
    }

    /// Shift+arrow grows a selection from wherever the caret started, and typing over one
    /// replaces it — the two behaviours every other editor's Shift key has, neither of which
    /// existed before this file grew an anchor.
    fn shift_extends_a_selection_and_typing_replaces_it() {
        let (doc, app) = shell(&["hello world"]);
        let imp = doc.imp();
        imp.move_caret(Caret {
            block: 0,
            offset: 0,
        });
        assert_eq!(doc.selection(), None, "no selection yet");

        for _ in 0..5 {
            imp.go(grind_text::caret::Motion::Char(1), true);
        }
        assert_eq!(
            doc.selection(),
            Some((
                Caret {
                    block: 0,
                    offset: 0
                },
                Caret {
                    block: 0,
                    offset: 5
                }
            )),
            "\"hello\" is selected"
        );

        // A plain (non-Shift) move drops the selection rather than replacing it with a new
        // one-character one.
        imp.go(grind_text::caret::Motion::Char(1), false);
        assert_eq!(doc.selection(), None);

        // Re-select "hello" and type over it: the selection is erased first, same as every
        // other editor's Shift+arrow-then-type.
        imp.move_caret(Caret {
            block: 0,
            offset: 5,
        });
        for _ in 0..5 {
            imp.go(grind_text::caret::Motion::Char(-1), true);
        }
        imp.type_text("goodbye");
        assert_eq!(text(&app), "goodbye world");
        assert_eq!(doc.selection(), None, "typing collapses the selection");
        assert_eq!(doc.caret().offset, 7);
    }

    /// A picture taken hold of the way `GestureDrag` drives it: the press selects it, a corner
    /// resizes it keeping its shape, the body moves it into the text, each one undo step.
    fn a_picture_is_selected_resized_and_moved() {
        let (doc, app) = shell(&["hello world", ""]);
        let at = Caret {
            block: 1,
            offset: 0,
        };
        app.insert_image(
            at,
            "image/png".to_owned(),
            b"png".to_vec(),
            Some("4cm".to_owned()),
            Some("2cm".to_owned()),
        )
        .unwrap();
        doc.invalidate();
        let imp = doc.imp();
        let shown = imp.shown().unwrap();
        let (_, frame) = (at, super::imp::picture_frame(&shown, at).unwrap());
        let (left, top) = imp.scrolled();
        let (x, y) = (frame.x - left, frame.y - top);

        let written = app.save_bytes(grind_text::Form::Flat).unwrap();
        assert!(
            imp.take_hold(x + 10.0, y + 10.0),
            "a press on it takes hold"
        );
        assert_eq!(doc.selection(), Some((at, Caret { offset: 1, ..at })));
        assert!(imp.let_go(), "a click selects and writes nothing");
        assert_eq!(app.save_bytes(grind_text::Form::Flat).unwrap(), written);

        // Its bottom-right handle, dragged right by half its width: half as tall again too.
        assert!(imp.take_hold(x + frame.w, y + frame.h));
        imp.drag_hold(frame.w / 2.0, 0.0, false);
        imp.let_go();
        let image = |app: &App| {
            let view = app.get_viewport(0..app.block_count());
            view.iter()
                .flat_map(|block| block.runs.iter().map(move |run| (block.index, run)))
                .find_map(|(block, run)| {
                    let image = run.image.as_ref()?;
                    Some((block, run.start, image.width.clone(), image.height.clone()))
                })
                .unwrap()
        };
        assert_eq!(
            image(&app),
            (1, 0, Some("6.000cm".to_owned()), Some("3.000cm".to_owned()))
        );
        assert_eq!(doc.selection(), Some((at, Caret { offset: 1, ..at })));

        // Its body, dragged up into the first line after "hello".
        let to = point_of(&doc, 5);
        let shown = imp.shown().unwrap();
        let frame = super::imp::picture_frame(&shown, at).unwrap();
        let (left, top) = imp.scrolled();
        let (x, y) = (frame.x - left, frame.y - top);
        let (cx, cy) = (x + frame.w / 2.0, y + frame.h / 2.0);
        assert!(imp.take_hold(cx, cy));
        imp.drag_hold(to.0 - x, to.1 - cy, false);
        imp.let_go();
        assert_eq!((image(&app).0, image(&app).1), (0, 5), "{}", text(&app));
        assert_eq!(
            text(&app),
            "hello\u{fffc} world",
            "the empty paragraph went with it"
        );
        assert!(app.undo());
        assert_eq!(image(&app).0, 1, "one undo puts it back");
    }

    /// A table column's edge pressed and dragged makes the column wider, as one undo step, and the
    /// caret stays where it was.
    fn a_columns_edge_is_dragged() {
        let (doc, app) = shell(&["before", ""]);
        app.insert_table(1, 1, 2, None).unwrap();
        doc.invalidate();
        let imp = doc.imp();
        let shown = imp.shown().unwrap();
        let edge = shown.set.pages[0].columns[0];
        let (left, top) = imp.scrolled();
        let (x, y) = shown.strip.in_strip(0, edge.x, edge.top + 2.0).unwrap();
        let (x, y) = (x - left, y - top);
        assert_eq!(imp.pointer_over(x, y), "col-resize");
        let caret = doc.caret();
        assert!(imp.take_hold(x, y));
        imp.drag_hold(72.0 / 2.54 * shown.strip.scale(), 0.0, false);
        imp.let_go();
        let widths = app.column_widths(1).unwrap();
        assert!((widths[0] - 95.0).abs() < 0.01, "{widths:?}");
        assert_eq!(doc.caret(), caret);
        assert!(app.undo());
        assert!((app.column_widths(1).unwrap()[0] - 85.0).abs() < 0.01);
    }

    /// A mouse selects by dragging: the press plants the anchor, and the drag's own updates
    /// move the caret without disturbing it — the two halves `GestureDrag` was wired to
    /// drive, exercised here without one.
    fn dragging_the_mouse_selects_text() {
        let (doc, _app) = shell(&["hello world"]);
        let imp = doc.imp();
        let y = point_of(&doc, 0).1;
        let x_of = |offset: usize| point_of(&doc, offset).0;

        imp.click(x_of(0), y, false);
        assert_eq!(
            doc.selection(),
            None,
            "a press alone is not yet a selection"
        );

        imp.drag_to(x_of(5), y);
        assert_eq!(
            doc.selection(),
            Some((
                Caret {
                    block: 0,
                    offset: 0
                },
                Caret {
                    block: 0,
                    offset: 5
                }
            )),
            "dragging from before \"h\" to just past \"hello\" selects it"
        );

        // Dragging back past where the press started still reports one range in document
        // order, whichever end the pointer is actually over.
        imp.drag_to(x_of(0), y);
        assert_eq!(
            doc.selection(),
            None,
            "back where the press started, nothing is selected"
        );
    }

    /// Where `offset` in block 0 of a [`shell`] is on screen — the point a click there lands on.
    fn point_of(doc: &Doc, offset: usize) -> (f64, f64) {
        let (x, top, _) = doc
            .imp()
            .point_of(Caret { block: 0, offset })
            .expect("the block is on a page");
        (x, top + 1.0)
    }

    /// A click plants the selection's anchor at the caret for a drag to grow from; typing must
    /// clear it, or clicking and typing `xy` writes `y`, and two Backspaces after a click erase a
    /// character each side.
    fn a_click_then_two_keystrokes_types_both() {
        let (doc, app) = shell(&["hello world"]);
        let imp = doc.imp();
        let (x, y) = point_of(&doc, 5);
        imp.click(x, y, false);
        imp.type_text("x");
        imp.type_text("y");
        assert_eq!(text(&app), "helloxy world");
        assert_eq!(doc.selection(), None, "typing leaves nothing selected");

        let (x, y) = point_of(&doc, 5);
        imp.click(x, y, false);
        imp.erase(Unit::Char, false);
        imp.erase(Unit::Char, false);
        assert_eq!(text(&app), "helxy world", "both Backspaces erase backwards");
    }

    /// A double-click is the word under the pointer — [`grind_text::word::around`]'s — and a
    /// triple-click the whole paragraph, the way every text field on the desktop behaves.
    fn a_double_click_selects_a_word_and_a_triple_click_the_paragraph() {
        let (doc, _app) = shell(&["don't panic now"]);
        let imp = doc.imp();
        let at = |offset| Caret { block: 0, offset };
        let (x, y) = point_of(&doc, 8);
        imp.select_around(x, y, false);
        assert_eq!(doc.selection(), Some((at(6), at(11))), "`panic`");
        let (x, y) = point_of(&doc, 2);
        imp.select_around(x, y, false);
        assert_eq!(
            doc.selection(),
            Some((at(0), at(5))),
            "`don't`, apostrophe and all"
        );
        imp.select_around(x, y, true);
        assert_eq!(doc.selection(), Some((at(0), at(15))), "the paragraph");

        // And the press counting that tells the two apart: close in time and place counts up,
        // anything else starts again.
        assert_eq!(imp.count_press(1000, x, y), 1);
        assert_eq!(imp.count_press(1100, x + 1.0, y), 2);
        assert_eq!(imp.count_press(1200, x, y), 3);
        assert_eq!(
            imp.count_press(5000, x, y),
            1,
            "too late to be a double-click"
        );
    }

    /// Bold with nothing selected, then typing, is bold — the pending style
    /// ([`Doc::set_pending`]) is what the next character carries — and moving the caret first
    /// is changing one's mind, so it goes.
    fn a_style_pressed_at_a_bare_caret_is_what_is_typed_next() {
        let (doc, app) = shell(&["plain"]);
        let imp = doc.imp();
        let end = Caret {
            block: 0,
            offset: 5,
        };
        imp.move_caret(end);
        let mut bold = grind_text::CharStyle::default();
        bold.set_bold(true);
        doc.set_pending(bold.clone());
        assert_eq!(doc.pending(), Some(bold));
        imp.type_text("B");
        imp.type_text("b");
        let view = app.get_viewport(0..1);
        let run = view
            .get(0)
            .expect("the block")
            .runs
            .iter()
            .find(|run| run.text == "Bb")
            .expect("both typed characters are one run");
        assert!(run.props.is_bold(), "and it is bold");

        let mut italic = grind_text::CharStyle::default();
        italic.set_italic(true);
        doc.set_pending(italic);
        imp.move_caret(Caret {
            block: 0,
            offset: 0,
        });
        assert_eq!(doc.pending(), None, "a caret that moves forgets it");
    }

    /// Ctrl+Right to the end of each word, across into the next block, and Ctrl+Backspace
    /// taking back exactly the word before the caret.
    fn ctrl_arrows_move_by_word_and_ctrl_backspace_erases_one() {
        use grind_text::caret::Motion;
        let (doc, app) = shell(&["don't panic", "now"]);
        let imp = doc.imp();
        imp.move_caret(Caret {
            block: 0,
            offset: 0,
        });
        let at = |block, offset| Caret { block, offset };
        let mut seen = Vec::new();
        for _ in 0..4 {
            imp.go(Motion::Word(1), false);
            seen.push(doc.caret());
        }
        assert_eq!(seen, [at(0, 5), at(0, 11), at(1, 0), at(1, 3)]);
        imp.go(Motion::Word(-1), true);
        assert_eq!(
            doc.selection(),
            Some((at(1, 0), at(1, 3))),
            "Shift extends by word"
        );

        doc.go_to(at(0, 11));
        imp.erase(Unit::Word, false);
        assert_eq!(text(&app), "don't \nnow");
    }

    /// Ctrl+F, typed lowercase, finds the capitalised word, and Enter walks on and wraps.
    fn the_find_bar_selects_each_hit_in_turn() {
        let (doc, app) = shell(&["Appendix one", "see the appendix", "APPENDIX"]);
        let find = crate::find::Find::new(&app, &doc);
        find.open();
        find.search("appendix");
        let at = |block, offset| Caret { block, offset };
        assert_eq!(doc.selection(), Some((at(0, 0), at(0, 8))));
        find.next();
        assert_eq!(doc.selection(), Some((at(1, 8), at(1, 16))));
        find.next();
        find.next();
        assert_eq!(doc.selection(), Some((at(0, 0), at(0, 8))), "wrapped");

        // Every hit is marked, and stays marked as the document changes under it.
        assert_eq!(doc.imp().found.borrow().len(), 3);
        app.insert(0, BlockKind::Paragraph, "an appendix first")
            .unwrap();
        doc.invalidate();
        assert_eq!(doc.imp().found.borrow()[0], (at(0, 3), at(0, 11)));
        assert_eq!(doc.imp().found.borrow().len(), 4);
        find.bar.set_search_mode(false);
        assert!(
            doc.imp().found.borrow().is_empty(),
            "closing the bar clears them"
        );
    }

    /// Replace All writes exactly what was typed, over every block, and says how many changed.
    fn the_find_bar_replaces_every_exact_occurrence() {
        let (doc, app) = shell(&["tax and tax", "no match", "Tax"]);
        let find = crate::find::Find::new(&app, &doc);
        find.open();
        find.search("tax");
        find.replace_with("VAT");
        assert_eq!(text(&app), "VAT and VAT\nno match\nTax");
    }

    /// A `Title`-styled paragraph is set larger than the body — keyed off the block's *name*,
    /// because `Title` is `BlockKind::Paragraph` with nothing else to tell it apart.
    fn a_title_style_is_set_on_a_taller_line_than_the_body() {
        let (doc, app) = shell(&["Report", "body text"]);
        app.set_style(0..1, Some("Title".to_owned()))
            .expect("sets the style");
        doc.invalidate();
        let imp = doc.imp();
        let height = |block| {
            imp.point_of(Caret { block, offset: 0 })
                .expect("on a page")
                .2
        };
        assert!(
            height(0) > height(1),
            "a title reads larger than a plain paragraph"
        );
    }

    /// The built-in checker's finding under the caret leads the right-click menu with its message,
    /// its replacement and Ignore Rule; taking the replacement is one edit in the core, and an
    /// ignored rule is not drawn (`doc/grammar.md` §7).
    fn a_grammar_finding_is_offered_in_the_menu_and_corrected() {
        let (doc, app) = shell(&["I saw the the cat on the mat."]);
        app.set_checker(Some(std::sync::Arc::new(grind_grammar::Builtin::default())));
        let imp = doc.imp();
        let flag = imp
            .grammar_at(Caret {
                block: 0,
                offset: 11,
            })
            .expect("the finding under the caret");
        assert_eq!(flag.finding.rule, "builtin:repeated-word");
        let model = grammar_menu_model(&flag.finding);
        let actions: Vec<String> = (0..model.n_items())
            .flat_map(|section| {
                let items = model.item_link(section, "section").expect("a section");
                (0..items.n_items())
                    .filter_map(|i| {
                        items
                            .item_attribute_value(i, "action", Some(glib::VariantTy::STRING))
                            .and_then(|v| v.get::<String>())
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(
            actions,
            ["grammar.none", "grammar.correct", "grammar.ignore"]
        );
        app.set_checker(Some(std::sync::Arc::new(grind_grammar::Builtin {
            ignored: vec!["builtin:repeated-word".to_owned()],
            ..grind_grammar::Builtin::default()
        })));
        assert!(
            imp.grammar_at(Caret {
                block: 0,
                offset: 11
            })
            .is_none(),
            "ignored"
        );
        app.set_checker(Some(std::sync::Arc::new(grind_grammar::Builtin::default())));
        imp.grammar_spot.replace(Some(flag));
        imp.correct_grammar("");
        assert_eq!(
            app.get_viewport(0..1)
                .get(0)
                .map(|v| v.text.clone())
                .as_deref(),
            Some("I saw the cat on the mat.")
        );
    }

    /// A 4×4 red PNG — small enough to embed, and square, so a correct fit-to-column scale
    /// keeps its height equal to its width.
    const DOT_PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4, 0, 0, 0, 4, 8, 2,
        0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 71,
        12, 196, 113, 0, 174, 147, 15, 241, 208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
        96, 130,
    ];

    /// A picture is one line as tall as itself, and the paragraph after it starts below it
    /// rather than over it.
    fn the_paragraph_after_a_picture_starts_below_it() {
        let (doc, app) = shell(&["", "after"]);
        let start = Caret {
            block: 0,
            offset: 0,
        };
        app.insert_image(start, "image/png".to_owned(), DOT_PNG.to_vec(), None, None)
            .expect("inserts");
        // No observer is wired up in this harness, so nothing tells the view on its own the
        // way a real window's bridge would.
        doc.invalidate();
        let imp = doc.imp();
        let (_, top, height) = imp.point_of(start).expect("the picture is placed");
        let (_, after, _) = imp
            .point_of(Caret {
                block: 1,
                offset: 0,
            })
            .expect("the paragraph is placed");
        assert!(height > 0.0);
        assert!(after >= top + height, "{after} is below {top} + {height}");
    }

    /// Down is the next *line*, not the next block — the line boxes the page was set with.
    fn down_moves_by_a_wrapped_line_not_by_a_block() {
        let long = "the cat sat on the mat and then it slept for a very long time indeed \
                    while the rain kept on falling outside the window all afternoon, and on \
                    into the evening, until the lamps were lit along the whole of the street";
        let (doc, app) = shell(&[long, "after"]);
        let imp = doc.imp();
        let shown = imp.shown().expect("the pages are set");
        let lines = shown.set.pages[0]
            .lines
            .iter()
            .filter(|line| line.block == 0)
            .count();
        assert!(
            lines > 1,
            "the fixture has to actually wrap or this proves nothing"
        );

        imp.go(grind_text::caret::Motion::Line(1), false);
        assert_eq!(doc.caret().block, 0, "still inside the same paragraph");
        assert!(doc.caret().offset > 0, "but further down it");

        // Off the end of the last line, the same key carries into the next block — a
        // document is one flow, not a list of boxes.
        for _ in 1..lines {
            imp.go(grind_text::caret::Motion::Line(1), false);
        }
        assert_eq!(doc.caret().block, 1);
        assert_eq!(app.block_count(), 2, "and nothing was edited on the way");

        // Home and End are the ends of the placed line.
        imp.go(grind_text::caret::Motion::LineEnd, false);
        assert_eq!(doc.caret().offset, 5);
        let start = place::line_bounds(&shown.set, doc.caret()).map(|(start, _)| start);
        imp.go(grind_text::caret::Motion::LineStart, false);
        assert_eq!(Some(doc.caret()), start);
    }

    /// The notation is `grind_text::markdown`'s and the edit is `App::type_markdown`'s, so
    /// what this checks is the *wiring*: a key that reaches `type_text` reaches the reading.
    fn typing_markdown_formats_the_span() {
        let (doc, app) = shell(&[""]);
        let imp = doc.imp();
        imp.move_caret(Caret {
            block: 0,
            offset: 0,
        });
        for c in "say **this** now".chars() {
            imp.type_text(&c.to_string());
        }
        assert_eq!(text(&app), "say this now", "the markers are gone");
        let view = app.get_viewport(0..1);
        let bold = view
            .get(0)
            .expect("the block")
            .runs
            .iter()
            .find(|run| run.props.is_bold())
            .expect("a bold run");
        assert_eq!(bold.text, "this");
    }

    /// The view is pages on a desk: the second page starts below the first, a point in the
    /// gap between them is the nearer page's, and a paint draws without a panic.
    fn the_pages_are_drawn_on_the_desk() {
        let paragraph = "All work and no play makes a dull document. ".repeat(40);
        let paragraphs: Vec<&str> = (0..8).map(|_| paragraph.as_str()).collect();
        let (doc, app) = shell(&paragraphs);
        let imp = doc.imp();
        let shown = imp.shown().expect("the pages are set");
        assert!(shown.set.pages.len() >= 2, "the fixture spans pages");
        let (first, second) = (
            shown.strip.sheet(0).expect("a first page"),
            shown.strip.sheet(1).expect("a second page"),
        );
        assert!(second.y >= first.y + first.height + grind_print::strip::GAP);
        // Below the first page's last line, in its bottom margin: still the first page's text.
        let caret = imp
            .caret_at(first.x + 100.0, first.y + first.height - 2.0)
            .expect("a caret");
        assert!(caret.block < app.block_count());
        let spot = place::locate(&shown.set, caret).expect("placed");
        assert_eq!(spot.page, 0);

        let snapshot = gtk::Snapshot::new();
        gtk::subclass::prelude::WidgetImpl::snapshot(imp, &snapshot);
        assert!(snapshot.to_node().is_some(), "something was drawn");
        assert!(!imp.tiles.borrow().is_empty(), "and the page kept");
    }

    /// A Markdown document has no paper: its bands touch, a point low in one is the text there,
    /// and a narrow window wraps it sooner.
    fn a_markdown_document_is_one_column() {
        let app = Arc::new(App::new());
        let text = "All work and no play makes a dull document. ".repeat(40);
        app.open_bytes("a.md", format!("{text}\n\n").repeat(9).as_bytes())
            .expect("opens");
        let doc = Doc::new(app);
        doc.allocate(900, 600, -1, None);
        let imp = doc.imp();
        let shown = imp.shown().expect("set");
        assert!(shown.set.continuous && shown.set.pages.len() > 1);
        assert_eq!(doc.page_of_caret(), None);
        let sheet = |page| shown.strip.sheet(page).expect("a band");
        assert_eq!(sheet(1).y, sheet(0).y + sheet(0).height);
        let snapshot = gtk::Snapshot::new();
        gtk::subclass::prelude::WidgetImpl::snapshot(imp, &snapshot);
        assert!(snapshot.to_node().is_some(), "something was drawn");

        doc.allocate(360, 600, -1, None);
        let narrow = imp.shown().expect("set");
        assert!(narrow.strip.size().1 > shown.strip.size().1);
        assert!(narrow.strip.size().0 <= 360.0, "nothing to scroll across");
    }

    /// Text an input method is composing is set in the line, pushing what follows along, and is
    /// no edit until it is committed; moving the caret drops it.
    fn a_composition_is_set_in_the_line() {
        let (doc, app) = shell(&["one two"]);
        let imp = doc.imp();
        let x_of = |offset: usize| {
            let shown = imp.shown().expect("set");
            place::locate(&shown.set, Caret { block: 0, offset })
                .expect("placed")
                .x
        };
        let two = x_of(4);
        imp.move_caret(Caret {
            block: 0,
            offset: 4,
        });
        imp.compose("かな", 1);
        assert_eq!(text(&app), "one かなtwo");
        assert!(x_of(6) > two, "what follows moved along");
        let snapshot = gtk::Snapshot::new();
        gtk::subclass::prelude::WidgetImpl::snapshot(imp, &snapshot);
        assert!(snapshot.to_node().is_some());

        imp.type_text("かな");
        assert_eq!(text(&app), "one かなtwo", "committed once");
        assert_eq!(
            imp.caret(),
            Caret {
                block: 0,
                offset: 6
            }
        );

        imp.compose("x", 1);
        imp.move_caret(Caret {
            block: 0,
            offset: 0,
        });
        assert_eq!(text(&app), "one かなtwo", "dropped");
        assert!(imp.editor.borrow().composing.is_none());
    }

    /// Zooming in about a point leaves the same spot of the same page under it, and the
    /// caret's line grows with the zoom.
    fn a_zoom_keeps_the_point_under_the_pointer() {
        let paragraph = "All work and no play makes a dull document. ".repeat(40);
        let paragraphs: Vec<&str> = (0..8).map(|_| paragraph.as_str()).collect();
        let (doc, _app) = shell(&paragraphs);
        let (across, down) = (gtk::Adjustment::default(), gtk::Adjustment::default());
        doc.set_hadjustment(Some(&across));
        doc.set_vadjustment(Some(&down));
        doc.allocate(600, 400, -1, None);
        let imp = doc.imp();
        down.set_value(300.0);
        let under = |x: f64, y: f64| {
            let shown = imp.shown().expect("set");
            let (left, top) = imp.scrolled();
            let page = shown.strip.page_at(y + top).expect("a page");
            (
                page,
                shown.strip.on_page(page, x + left, y + top).expect("on it"),
            )
        };
        let before = under(250.0, 150.0);
        let line = imp.point_of(doc.caret()).expect("placed").2;
        doc.set_zoom(2.0, Some((250.0, 150.0)));
        assert_eq!(doc.zoom(), 2.0);
        let after = under(250.0, 150.0);
        assert_eq!(before.0, after.0, "the same page");
        assert!((before.1.0 - after.1.0).abs() < 1.0 && (before.1.1 - after.1.1).abs() < 1.0);
        let grown = imp.point_of(doc.caret()).expect("placed").2;
        assert!(
            (grown - 2.0 * line).abs() < 0.5,
            "{line} at 100%, {grown} at 200%"
        );

        doc.zoom_step(false);
        assert!(doc.zoom() < 2.0);
        doc.set_zoom(99.0, None);
        assert_eq!(doc.zoom(), 4.0, "held inside the levels");

        // A whole page fits a 400-pixel-tall view, and the next is scrolled to the top.
        doc.fit_page();
        let sheet = imp.shown().expect("set").strip.sheet(0).expect("a page");
        assert!(
            sheet.height + 2.0 * grind_print::strip::PAD <= 400.5,
            "{sheet:?}"
        );
        doc.show_page(1);
        let second = imp
            .shown()
            .expect("set")
            .strip
            .sheet(1)
            .expect("a second page");
        assert_eq!(down.value(), second.y - grind_print::strip::PAD);
    }

    /// With nothing drawn over it, a page as the window shows it is, pixel for pixel, the preview
    /// of that page at the same scale.
    fn a_page_in_the_window_is_the_previews_pixels() {
        let (doc, app) = shell(&[
            "A heading of sorts",
            "And a paragraph under it, long enough to wrap \
            onto a second line at the width of a page, which it does.",
        ]);
        app.set_kind(0, BlockKind::Heading { level: 1 }).unwrap();
        doc.invalidate();
        let imp = doc.imp();
        let shown = imp.shown().expect("set");
        let sheet = shown.strip.sheet(0).expect("a page");

        let snapshot = gtk::Snapshot::new();
        gtk::subclass::prelude::WidgetImpl::snapshot(imp, &snapshot);
        let node = snapshot.to_node().expect("drawn");
        let renderer = gtk::gsk::CairoRenderer::new();
        renderer
            .realize(None::<&gtk::gdk::Surface>)
            .expect("an offscreen renderer");
        let area = gtk::graphene::Rect::new(
            sheet.x as f32,
            sheet.y as f32,
            sheet.width as f32,
            sheet.height.min(f64::from(doc.height()) - sheet.y) as f32,
        );
        let texture = renderer.render_texture(&node, Some(&area));
        renderer.unrealize();
        let mut downloader = gtk::gdk::TextureDownloader::new(&texture);
        downloader.set_format(gtk::gdk::MemoryFormat::R8g8b8a8Premultiplied);
        let (window, stride) = downloader.download_bytes();

        let scale = crate::print::pixels_per_point(1.0, 1.0);
        let setter = imp.session.typesetter(&app);
        let preview = grind_print::raster::render(&shown.set.pages[0], setter.fonts(), scale);
        let (width, height) = (texture.width() as usize, texture.height() as usize);
        let apart = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let ours = &window[y * stride + x * 4..y * stride + x * 4 + 4];
                let theirs = preview.pixel(x as u32, y as u32);
                ours != theirs
            })
            .count();
        assert!(
            preview.rgba.chunks(4).any(|p| p[0] < 128),
            "there is ink to compare"
        );
        assert_eq!(apart, 0, "{apart} of {} pixels differ", width * height);
    }

    /// Authoring a list, which this window could not do at all: Tab at the front of a
    /// paragraph starts one, Tab again nests it, and Shift+Tab out of the first level ends it.
    fn tab_nests_a_list_item_and_shift_tab_ends_the_list() {
        let (doc, app) = shell(&["an item"]);
        let imp = doc.imp();
        let kind = || {
            app.get_viewport(0..1)
                .get(0)
                .expect("the block")
                .kind
                .clone()
        };

        assert!(imp.indent(1), "the front of a paragraph starts a list");
        assert_eq!(kind(), BlockKind::bullet(1));
        assert!(imp.indent(1));
        assert_eq!(kind(), BlockKind::bullet(2));
        assert!(imp.indent(-1));
        assert_eq!(kind(), BlockKind::bullet(1));
        assert!(imp.indent(-1), "out of the first level");
        assert_eq!(
            kind(),
            BlockKind::Paragraph,
            "a list item at depth 0 is not one"
        );

        // Mid-word there is nothing structural to do, and the caller types a tab instead.
        imp.move_caret(Caret {
            block: 0,
            offset: 3,
        });
        assert!(!imp.indent(1));
        assert_eq!(kind(), BlockKind::Paragraph);
    }

    /// The two halves either side of `gdk::Clipboard` — a selection as plain text, and plain text
    /// back into blocks; the clipboard itself is asynchronous and the display server's.
    fn the_clipboards_two_halves_are_plain_text_and_blocks() {
        let (doc, app) = shell(&["first line", "second line"]);
        let imp = doc.imp();
        doc.select(
            Caret {
                block: 0,
                offset: 6,
            },
            Caret {
                block: 1,
                offset: 6,
            },
        );
        assert_eq!(
            imp.selected_text().as_deref(),
            Some("line\nsecond"),
            "across a block boundary, joined by the newline a block boundary is"
        );

        // And back: a newline is a block, not a character.
        let (doc, app2) = shell(&[""]);
        let imp = doc.imp();
        imp.paste_text("one\r\ntwo");
        assert_eq!(text(&app2), "one\ntwo");
        assert_eq!(
            app2.block_count(),
            2,
            "two paragraphs, not one with a break"
        );
        assert_eq!(doc.caret().offset, 3, "the caret is after what was pasted");
        // Nothing was read as markdown on the way in.
        let (doc, app3) = shell(&[""]);
        doc.imp().paste_text("**not bold**");
        assert_eq!(text(&app3), "**not bold**");
        drop(app);
    }

    #[test]
    fn an_address_resolves_to_a_caret_and_a_bad_one_says_so() {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "hello")
            .expect("inserts");
        app.insert(1, BlockKind::Paragraph, "there")
            .expect("inserts");
        assert_eq!(
            caret_of(&app, "p2+3"),
            Ok(Caret {
                block: 1,
                offset: 3
            })
        );
        assert!(caret_of(&app, "nowhere").is_err());
    }
}
