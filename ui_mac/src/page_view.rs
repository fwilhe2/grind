// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The page inside an `NSScrollView` — the word processor's document view, the one place this
//! shell draws a text document. One flipped view over one [`TextPane`]: the document's printed
//! pages as `grind_print` sets them (`doc/page-model.md`), placed in a strip as wide as the
//! scroll view and as tall as the pages; the scroll view scrolls and magnifies. It draws through
//! `text::pages` and [`crate::render::draw`], as `--render-to` does.
//!
//! **Keys arrive as an input method's**: the view is an `NSTextInputClient`, so a key goes to
//! `interpretKeyEvents:` and comes back as `insertText:replacementRange:`, as a selector through
//! `doCommandBySelector:` (read by `keys.rs`'s page table, so a `DefaultKeyBinding.dict` works as
//! in TextEdit), or as **marked text**, which `grind_text::caret::Editor` holds and `text/pages.rs` draws at
//! the caret until committed. Every range an input method names is converted in `text/input.rs`.
//!
//! **The core pushes** (rule 3): an edit's notification lays the document out again, and an edit
//! the view makes itself runs with the pane busy, so the notification arriving mid-edit waits
//! rather than borrowing the state the edit holds.

use grind_core::tr;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use grind_core::color;
use grind_print::strip::{ColumnGrip, Strip};
use grind_print::view::Shown;
use grind_text::{App, Caret};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibilityPostNotification, NSAccessibilitySelectedTextChangedNotification,
    NSAccessibilityTextAreaRole, NSAccessibilityValueChangedNotification,
    NSAutoresizingMaskOptions, NSBeep, NSColor, NSColorPanel, NSCursor, NSDragOperation,
    NSDraggingInfo, NSEvent, NSFontManager, NSGraphicsContext, NSMenu, NSMenuItem, NSScrollView,
    NSTextInputClient, NSView, NSWindow,
};
use objc2_core_graphics::CGContext;
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSCopying, NSInteger, NSPoint, NSRange,
    NSRect, NSSize, NSString, NSTimer, NSUInteger,
};

use crate::a11y;
use crate::clipboard;
use crate::grid_view::{located, ns_rect, rect, rgb, shifted};
use crate::keys::{self, PageAction, Scroll};
use crate::metrics::{BASE_PT, CoreText};
use crate::render;
use crate::sheet::geom::Rect;
use crate::text::blink::{Blink, PERIOD};
use crate::text::geom;
use crate::text::input::{self, NOT_FOUND};
use crate::text::pages::Palette;
use crate::text::pages::{self, Frame, Raster};
use crate::watch::Turn;
use grind_text::caret::{Editor, Lines};

/// One page's raster as last drawn: kept until the page or the scale it is seen at changes.
struct Tile {
    page: Arc<grind_print::ops::Page>,
    scale: u64,
    raster: Raster,
}

/// What the page view draws from and answers to: the document, its pages as set and drawn, the
/// fonts the chrome's labels are set in, and the caret.
pub struct TextPane {
    pub app: Arc<App>,
    pub text: CoreText,
    pub state: RefCell<Editor>,
    /// The document's pages, set again when the core says it changed.
    session: grind_print::session::Session,
    /// The table column's edge being dragged, and where across the view the pointer took it.
    column: Cell<Option<(ColumnGrip, f64)>>,
    /// Each page's raster as last drawn, and the rasteriser that keeps glyphs between them.
    tiles: RefCell<HashMap<usize, Tile>>,
    rasteriser: RefCell<Option<(Rc<grind_print::Typesetter>, grind_print::raster::Rasteriser)>>,
    /// The width the pages are placed across — what the scroll view shows.
    width: Cell<f64>,
    view: RefCell<Option<Weak<PageView>>>,
    /// Told that the document changed — what marks it edited.
    on_change: crate::watch::OnChange,
    /// Which way the change being made goes — set around an undo or a redo.
    turn: Cell<Turn>,
    /// An edit of the view's own is running, and the core's notification must wait for it.
    busy: Cell<bool>,
    /// A notification arrived while busy.
    stale: Cell<bool>,
    /// Told whenever the caret, the selection or the document changed — the toolbar.
    listeners: RefCell<Vec<Box<dyn Fn()>>>,
    /// View ▸ Names: each bookmark named in the margin. Drawn, never written.
    pub names: Cell<bool>,
    /// Focus mode: the caret's line is kept at the middle of what shows.
    centred: Cell<bool>,
    /// Told when the document changed, and not when the caret moved — the sidebar.
    document_listeners: RefCell<Vec<Box<dyn Fn()>>>,
    /// The window's find bar (`find_bar.rs`).
    find_bar: RefCell<Option<Retained<crate::find_bar::FindBar>>>,
    /// Whether the caret is lit (`text/blink.rs`), and the timer that blinks it while the page
    /// has the keyboard.
    blink: Cell<Blink>,
    blinker: RefCell<Option<Retained<NSTimer>>>,
    /// The blocks the last undo or redo wrote, and when — lit while they fade — and the timer
    /// that repaints the fade.
    touched: RefCell<Option<(std::ops::Range<usize>, std::time::Instant)>>,
    flasher: RefCell<Option<Retained<NSTimer>>>,
    /// Spelling (`doc/spelling.md`, `spelling.rs`): the session's choice in Edit ▸ Spelling, the
    /// dictionary *Ignore Spelling* adds to, and the misspelt word the context menu was opened
    /// over with what it might have been — what a `Spell::Correct(n)` row means.
    pub(crate) spelling: Cell<grind_spell::Setting>,
    pub(crate) speller: RefCell<Option<Arc<grind_spell::Speller>>>,
    pub(crate) offers: RefCell<Option<(grind_text::Misspelling, Vec<String>)>>,
    /// The titlebar's spelling picker (`accessory::attach_page`), and the target it holds only
    /// weakly — kept so a choice made in the Edit menu shows in it too.
    pub(crate) spelling_picker: RefCell<
        Option<(
            Weak<objc2_app_kit::NSPopUpButton>,
            Retained<objc2::runtime::NSObject>,
        )>,
    >,
    /// Grammar (`grammar.rs`): the remembered setting, and the finding the context menu was
    /// opened over.
    pub(crate) grammar: RefCell<grind_grammar::setting::Setting>,
    pub(crate) grammar_offer: RefCell<Option<grind_text::grammar::Flag>>,
}

/// Set for a drive, whose snapshots must not depend on when they were taken: the caret stays lit
/// and no timer is started.
pub static STEADY: AtomicBool = AtomicBool::new(false);

/// The time since the first caret woke — what [`Blink`] counts in.
fn now() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

impl TextPane {
    /// A page view of `app`, whose pages are set already where `pages` has them.
    pub fn new(app: Arc<App>, pages: Option<Box<grind_print::session::Prepared>>) -> Rc<TextPane> {
        let pane = Rc::new(TextPane {
            app,
            text: CoreText::new(BASE_PT),
            state: RefCell::new(Editor::default()),
            session: grind_print::session::Session::new(false),
            tiles: RefCell::default(),
            rasteriser: RefCell::default(),
            width: Cell::new(0.0),
            view: RefCell::new(None),
            on_change: RefCell::new(None),
            turn: Cell::new(Turn::Done),
            busy: Cell::new(false),
            stale: Cell::new(false),
            listeners: RefCell::new(Vec::new()),
            names: Cell::new(false),
            centred: Cell::new(false),
            document_listeners: RefCell::new(Vec::new()),
            find_bar: RefCell::new(None),
            blink: Cell::new(Blink::default()),
            blinker: RefCell::new(None),
            column: Cell::new(None),
            touched: RefCell::new(None),
            flasher: RefCell::new(None),
            // Remembered for every text document (`grind_spell::preference`), as the grid's is
            // for every spreadsheet.
            spelling: Cell::new(grind_spell::preference::load(
                grind_core::DocumentKind::Text,
            )),
            speller: RefCell::new(None),
            offers: RefCell::new(None),
            spelling_picker: RefCell::new(None),
            grammar: RefCell::new(grind_grammar::setting::Setting::load()),
            grammar_offer: RefCell::new(None),
        });
        if let Some(pages) = pages {
            pane.session.adopt(*pages);
        }
        pane.check_grammar();
        pane
    }

    /// What to do when the document changes — the document marks itself edited.
    pub fn on_change(&self, callback: impl Fn(Turn) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(callback));
    }

    /// Call `listener` whenever the caret, the selection or the document changes.
    pub fn listen(&self, listener: impl Fn() + 'static) {
        self.listeners.borrow_mut().push(Box::new(listener));
    }

    /// The window's find bar.
    pub fn set_find_bar(&self, bar: Retained<crate::find_bar::FindBar>) {
        *self.find_bar.borrow_mut() = Some(bar);
    }

    /// `performFindPanelAction:` — Edit ▸ Find's four items, over the page.
    pub fn find_panel_action(&self, tag: isize) {
        let bar = self.find_bar.borrow().clone();
        if let Some(bar) = bar {
            bar.action(tag);
        }
    }

    /// Call `listener` whenever the document changes.
    pub fn listen_document(&self, listener: impl Fn() + 'static) {
        self.document_listeners
            .borrow_mut()
            .push(Box::new(listener));
    }

    fn tell(&self) {
        for listener in self.listeners.borrow().iter() {
            listener();
        }
    }

    pub fn view(&self) -> Option<Retained<PageView>> {
        self.view.borrow().as_ref().and_then(Weak::load)
    }

    /// The pages as they are now, placed across the view: a view point is a page's point, and
    /// the scroll view's magnification is the zoom.
    pub fn shown(&self) -> Shown {
        self.session.set_room(Strip::room(1.0, self.width.get()));
        Shown::new(self.session.document(&self.app), 1.0, self.width.get())
    }

    /// Size the page to its scroll view: as wide as what shows, and as tall as the pages, or
    /// the view when they are shorter.
    pub fn fit(&self) {
        let Some(view) = self.view() else {
            return;
        };
        // SAFETY: `superview` is an ordinary read of the view hierarchy.
        let visible =
            unsafe { view.superview() }.map_or(view.frame().size, |clip| clip.bounds().size);
        // A column wraps anew at another width; the line at the top stays there.
        let top = view.visibleRect().origin.y;
        let held = Some(self.shown())
            .filter(|old| old.set.continuous && self.width.get() != visible.width)
            .and_then(|old| grind_print::view::line_at(&old.set, &old.strip, top));
        self.width.set(visible.width);
        let shown = self.shown();
        let (width, height) = shown.strip.size();
        let size = NSSize::new(
            width.max(visible.width),
            geom::page_height(height, visible.height),
        );
        if view.frame().size != size {
            view.setFrameSize(size);
        }
        if let Some(top) =
            held.and_then(|held| grind_print::view::top_with(&shown.set, &shown.strip, held))
        {
            view.scrollPoint(NSPoint::new(0.0, top));
        }
    }

    /// Page `page`'s raster at `scale` device pixels a point: kept, or drawn and kept.
    fn raster(&self, page: usize, scale: f64) -> Option<Raster> {
        let set = self.session.document(&self.app);
        let page_ops = set.pages.get(page)?;
        if let Some(tile) = self.tiles.borrow().get(&page)
            && tile.scale == scale.to_bits()
            && (Arc::ptr_eq(&tile.page, page_ops) || tile.page == *page_ops)
        {
            return Some(tile.raster.clone());
        }
        let setter = self.session.typesetter(&self.app);
        let mut rasteriser = self.rasteriser.borrow_mut();
        if !rasteriser
            .as_ref()
            .is_some_and(|(kept, _)| Rc::ptr_eq(kept, &setter))
        {
            *rasteriser = Some((setter.clone(), grind_print::raster::Rasteriser::default()));
            self.tiles.borrow_mut().clear();
        }
        let (_, rasteriser) = rasteriser.as_mut()?;
        let drawn = rasteriser.render(page_ops, setter.fonts(), scale as f32);
        let raster = Raster {
            width: drawn.width,
            height: drawn.height,
            rgba: Rc::from(drawn.rgba),
        };
        self.tiles.borrow_mut().insert(
            page,
            Tile {
                page: Arc::clone(page_ops),
                scale: scale.to_bits(),
                raster: raster.clone(),
            },
        );
        Some(raster)
    }

    /// The document changed and nothing is holding the state: put the caret somewhere real, lay
    /// out, resize, redraw, and mark the document edited.
    fn settle(&self) {
        self.state.borrow_mut().clamp(&self.app);
        self.fit();
        self.redraw();
        if let Some(view) = self.view()
            && let Some(window) = view.window()
        {
            window.invalidateCursorRectsForView(&view);
        }
        if let Some(callback) = self.on_change.borrow().as_ref() {
            callback(self.turn.get());
        }
        for listener in self.document_listeners.borrow().iter() {
            listener();
        }
        self.tell();
        if let Some(view) = self.view() {
            // SAFETY: as in `act_on`.
            unsafe {
                NSAccessibilityPostNotification(&view, NSAccessibilityValueChangedNotification);
            };
        }
    }

    /// Go to `caret` — a sidebar row, a Problems finding — and give the page the keyboard.
    pub fn go_to(&self, caret: Caret) {
        self.act_on(|page, _, _| {
            page.place(caret, false);
            Ok(())
        });
        if let Some(view) = self.view()
            && let Some(window) = view.window()
        {
            window.makeFirstResponder(Some(&view));
        }
    }

    /// View ▸ Names, on or off.
    pub fn toggle_names(&self) {
        self.names.set(!self.names.get());
        self.redraw();
    }

    fn redraw(&self) {
        self.wake_caret();
        if let Some(view) = self.view() {
            view.setNeedsDisplay(true);
        }
    }

    /// The caret lit at once and held lit a while, because the user did something.
    fn wake_caret(&self) {
        let mut blink = self.blink.get();
        blink.wake(now());
        self.blink.set(blink);
    }

    /// Undo, or with `back` false redo, and light up what came back.
    fn step_back(&self, back: bool) {
        self.turn
            .set(if back { Turn::Undone } else { Turn::Redone });
        let mut stepped = false;
        self.act_on(|page, app, _| {
            stepped = page.history(app, back);
            Ok(())
        });
        self.turn.set(Turn::Done);
        let Some(blocks) = self.app.touched().filter(|_| stepped) else {
            return;
        };
        *self.touched.borrow_mut() = Some((blocks, std::time::Instant::now()));
        let Some(view) = self.view() else { return };
        if self.flasher.borrow().is_none() {
            // SAFETY: `flashTick:` is the view's own method, taking the timer; the timer holds
            // the view until `flash_tick` invalidates it once the light is out.
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    1.0 / 30.0,
                    &view,
                    sel!(flashTick:),
                    None,
                    true,
                )
            };
            *self.flasher.borrow_mut() = Some(timer);
        }
    }

    /// One step of the fade: repaint, and stop the timer once nothing is lit.
    fn flash_tick(&self) {
        if self.flash().is_none() {
            self.touched.replace(None);
            if let Some(timer) = self.flasher.borrow_mut().take() {
                timer.invalidate();
            }
        }
        self.redraw();
    }

    /// What is lit, and how strongly.
    fn flash(&self) -> Option<(std::ops::Range<usize>, f64)> {
        let (blocks, at) = self.touched.borrow().clone()?;
        let ms = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
        Some((blocks, grind_core::color::flash(ms)?))
    }

    /// The blink timer, started when the page takes the keyboard — never under a drive.
    fn start_blinking(&self, view: &PageView) {
        self.wake_caret();
        if STEADY.load(Ordering::Relaxed) || self.blinker.borrow().is_some() {
            return;
        }
        // SAFETY: `blinkCaret:` is the view's own method, taking the timer; the timer holds the
        // view until `stop_blinking` invalidates it, which losing the keyboard or the window does.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                PERIOD.as_secs_f64(),
                view,
                sel!(blinkCaret:),
                None,
                true,
            )
        };
        *self.blinker.borrow_mut() = Some(timer);
    }

    fn stop_blinking(&self) {
        if let Some(timer) = self.blinker.borrow_mut().take() {
            timer.invalidate();
        }
        self.wake_caret();
    }

    /// A tick: the caret's rectangle drawn again when it went out or came back — that rectangle
    /// only, so a long document is not repainted twice a second.
    fn blink_caret(&self) {
        let mut blink = self.blink.get();
        if !blink.tick(now()) {
            return;
        }
        self.blink.set(blink);
        if let (Some(view), Some(caret)) = (self.view(), self.caret_rect(&self.state.borrow())) {
            let room = Rect::new(caret.x - 2.0, caret.y - 2.0, caret.w + 4.0, caret.h + 4.0);
            view.setNeedsDisplayInRect(ns_rect(room));
        }
    }

    /// Where the caret is drawn, in the page's own coordinates.
    fn caret_rect(&self, state: &Editor) -> Option<Rect> {
        pages::caret_rect(&self.shown(), state)
    }

    /// The caret scrolled into sight, and the input method told its characters may have moved.
    fn reveal(&self) {
        self.wake_caret();
        let Some(view) = self.view() else {
            return;
        };
        if self.centred.get() {
            self.center();
        } else if let Some(caret) = self.caret_rect(&self.state.borrow()) {
            // A little room either side, so the caret is never flush with the edge.
            let room = Rect::new(caret.x - 8.0, caret.y - 8.0, caret.w + 16.0, caret.h + 16.0);
            view.scrollRectToVisible(ns_rect(room));
        }
        if let Some(context) = view.inputContext() {
            context.invalidateCharacterCoordinates();
        }
    }

    /// How many lines a page is: what shows, in the caret's lines, less one kept for context.
    fn page_lines(&self) -> isize {
        let line = self
            .shown()
            .stroke(self.state.borrow().caret)
            .map_or(16.0, |stroke| stroke.height)
            .max(1.0);
        let shown = self
            .view()
            .map_or(0.0, |view| view.visibleRect().size.height);
        ((shown / line).floor() as isize - 1).max(1)
    }

    /// Run `f` over the page's state and the document — a motion or an edit — then show where
    /// the caret went. The core's notification of an edit waits until `f` is done.
    pub(crate) fn act_on(
        &self,
        f: impl FnOnce(&mut Editor, &App, &dyn Lines) -> Result<(), String>,
    ) {
        self.busy.set(true);
        let done = {
            let set = self.session.document(&self.app);
            let mut state = self.state.borrow_mut();
            f(&mut state, &self.app, &*set)
        };
        self.busy.set(false);
        if self.stale.replace(false) {
            self.settle();
        }
        if done.is_err() {
            // An edit the core refused — a caret in a block that has gone — is the platform's
            // beep, as a key with no meaning is.
            NSBeep();
        }
        self.redraw();
        self.reveal();
        self.tell();
        if let Some(view) = self.view() {
            // SAFETY: the view is an accessibility element, and the name a constant AppKit
            // exports.
            unsafe {
                NSAccessibilityPostNotification(
                    &view,
                    NSAccessibilitySelectedTextChangedNotification,
                );
            };
        }
    }

    /// What a selector does.
    fn act(&self, action: PageAction) {
        let lines = self.page_lines();
        match action {
            PageAction::Move { motion, extend } => self.act_on(|page, app, faces| {
                page.navigate(app, faces, motion, extend, lines);
                Ok(())
            }),
            PageAction::Collapse => self.act_on(|page, _, _| {
                page.place(page.caret, false);
                Ok(())
            }),
            PageAction::Erase { unit, forward } => {
                self.act_on(|page, app, faces| page.erase(app, faces, unit, forward));
            }
            PageAction::Split => self.act_on(|page, app, _| page.split(app)),
            PageAction::PageBreak => self.act_on(|page, app, _| page.break_page(app)),
            PageAction::LineBreak => self.act_on(|page, app, _| page.insert_plain(app, "\n")),
            PageAction::Tab { back } => self.act_on(|page, app, _| page.tab(app, back)),
            PageAction::LiteralTab => self.act_on(|page, app, _| page.insert_plain(app, "\t")),
            PageAction::Scroll(to) => self.scroll(to),
            PageAction::Center => self.center(),
        }
    }

    /// Scroll without moving the caret — fn↑, fn↓, Home and End, as on every Mac.
    fn scroll(&self, to: Scroll) {
        let Some(view) = self.view() else {
            return;
        };
        let shown = view.visibleRect();
        let (y, h) = (shown.origin.y, shown.size.height);
        let last = (view.frame().size.height - h).max(0.0);
        let y = match to {
            Scroll::PageUp => y - h,
            Scroll::PageDown => y + h,
            Scroll::Top => 0.0,
            Scroll::Bottom => last,
        };
        view.scrollPoint(NSPoint::new(0.0, y.clamp(0.0, last)));
    }

    /// ⌃L: the caret's line in the middle of what shows.
    fn center(&self) {
        let (Some(view), Some(caret)) = (self.view(), self.caret_rect(&self.state.borrow())) else {
            return;
        };
        let h = view.visibleRect().size.height;
        let y = grind_text::layout::centre(h, view.frame().size.height, caret.y, caret.h);
        view.scrollPoint(NSPoint::new(0.0, y));
    }

    /// Keep the caret's line at the middle of what shows, or only in sight — focus mode's half
    /// here.
    pub fn set_centred(&self, centred: bool) {
        self.centred.set(centred);
        if centred {
            self.center();
        }
    }

    /// The caret a point on the page lands on — nearest, never nothing.
    fn hit(&self, at: NSPoint) -> Option<Caret> {
        self.shown().hit(at.x, at.y)
    }

    /// Take hold of the table column's edge at `at`; `false` when there is none.
    fn hold_column(&self, at: NSPoint) -> bool {
        let shown = self.shown();
        let grip = ColumnGrip::at(&self.app, &shown.set, &shown.strip, at.x, at.y);
        self.column.set(grip.map(|grip| (grip, at.x)));
        grip.is_some()
    }

    /// The held edge follows the pointer; `false` when none is held.
    fn drag_column(&self, at: NSPoint) -> bool {
        let Some((mut grip, from)) = self.column.get() else {
            return false;
        };
        grip.follow(&self.shown().strip, at.x - from);
        self.column.set(Some((grip, from)));
        self.redraw();
        true
    }

    /// Let go of a held edge: the column is as wide as it says.
    fn drop_column(&self) {
        let Some((grip, _)) = self.column.take() else {
            return;
        };
        if grip.drop(&self.app).is_err() {
            NSBeep();
        }
        self.redraw();
    }

    /// A click: the caret there, a word on a double-click, the block on a triple — and marked
    /// text committed first, as it is when a Mac text view is clicked.
    fn click(&self, at: NSPoint, count: isize, extend: bool) {
        let Some(caret) = self.hit(at) else {
            return;
        };
        self.act_on(|page, app, _| {
            page.unmark(app)?;
            match count {
                ..=1 => page.place(caret, extend),
                2 => page.select_word(app, caret),
                _ => page.select_block(app, caret),
            }
            Ok(())
        });
    }

    /// Edit ▸ Copy: the selection as plain text, a block break a newline, and across a table's
    /// cells an HTML table beside it.
    fn copy(&self) {
        let state = self.state.borrow();
        if let Some(text) = state.selected_text(&self.app) {
            let html = state.selected_html(&self.app);
            clipboard::write(&text, false, html.as_deref());
        }
    }

    /// The palette the page is drawn in, resolved in the view's own appearance (decision 8).
    fn palette() -> Palette {
        let page = rgb(&NSColor::textBackgroundColor());
        Palette {
            page,
            ink: rgb(&NSColor::textColor()),
            accent: rgb(&NSColor::controlAccentColor()),
            dark: color::luminance(page) < 0.5,
            misspelt: rgb(&NSColor::systemRedColor()),
            grammar: rgb(&NSColor::systemGreenColor()),
        }
    }

    /// Where the caret is, for a drive's transcript: its address, or the selection's two.
    pub fn caret_text(&self) -> String {
        let state = self.state.borrow();
        let at = |caret: Caret| grind_text::loc::format_offset(caret.block, caret.offset);
        match state.selection() {
            Some((from, to)) => format!("{} to {}", at(from), at(to)),
            None => at(state.shown_caret()),
        }
    }
}

impl crate::watch::Watched for TextPane {
    fn document_changed(&self) {
        self.session.changed();
        if self.busy.get() {
            self.stale.set(true);
        } else {
            self.settle();
        }
    }
}

/// Have the core tell `pane` about every change to its document from now on.
pub fn watch(pane: &Rc<TextPane>) {
    pane.app.set_observer(crate::watch::observer(pane));
}

/// A string an input method handed over, which is an `NSString` or an `NSAttributedString`.
fn string_of(object: &AnyObject) -> String {
    object
        .downcast_ref::<NSString>()
        .map(std::string::ToString::to_string)
        .or_else(|| {
            object
                .downcast_ref::<NSAttributedString>()
                .map(|text| text.string().to_string())
        })
        .unwrap_or_default()
}

fn range(range: NSRange) -> std::ops::Range<usize> {
    match range.location {
        NOT_FOUND => NOT_FOUND..NOT_FOUND,
        start => start..start.saturating_add(range.length),
    }
}

fn ns_range(range: std::ops::Range<usize>) -> NSRange {
    NSRange::new(range.start, range.end.saturating_sub(range.start))
}

// SAFETY: `NSView` is the real superclass, each `#[unsafe(method)]` below has the Rust types of its
// selector's Objective-C signature, and each delegate method is the protocol's own.
define_class!(
    /// The page, as the scroll view's document view.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindPageView"]
    #[ivars = Rc<TextPane>]
    pub struct PageView;

    impl PageView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            crate::dropping::operation(info)
        }

        /// A file dropped on the page (`dropping.rs`): a picture goes in below the caret.
        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let pane = self.ivars().clone();
            crate::dropping::perform(
                info,
                grind_core::DocumentKind::Text,
                |path| pane.insert_picture_from(path, self.mtm()),
                self.mtm(),
            )
        }

        #[unsafe(method(isOpaque))]
        fn is_opaque(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        /// The caret shows only while the page has the keyboard, so gaining or losing it
        /// redraws.
        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            self.ivars().start_blinking(self);
            self.setNeedsDisplay(true);
            true
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            self.ivars().stop_blinking();
            self.setNeedsDisplay(true);
            true
        }

        /// Leaving the window — a closed document — stops the timer, which holds the view.
        #[unsafe(method(viewWillMoveToWindow:))]
        fn view_will_move_to_window(&self, window: Option<&NSWindow>) {
            if window.is_none() {
                self.ivars().stop_blinking();
            }
        }

        #[unsafe(method(blinkCaret:))]
        fn blink_caret(&self, _timer: &NSTimer) {
            self.ivars().blink_caret();
        }

        /// The scroll view changed size: the page follows it across, and is laid out again when
        /// its width changed.
        #[unsafe(method(resizeWithOldSuperviewSize:))]
        fn resize_with_old_superview_size(&self, _old: NSSize) {
            self.ivars().fit();
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            let pane = self.ivars();
            let palette = TextPane::palette();
            let window = self.window();
            let focused = window.as_ref().is_some_and(|window| {
                window.isKeyWindow()
                    && window.firstResponder().is_some_and(|responder| {
                        std::ptr::eq(
                            Retained::as_ptr(&responder).cast::<()>(),
                            std::ptr::from_ref::<Self>(self).cast::<()>(),
                        )
                    })
            });
            let state = pane.state.borrow();
            // The pages as sharp as they are seen: the screen's own pixels, times the zoom.
            let backing = window.as_ref().map_or(1.0, |window| window.backingScaleFactor());
            let magnified = self
                .enclosingScrollView()
                .map_or(1.0, |scroll| scroll.magnification());
            let scale = backing * magnified;
            let shown = pane.shown();
            let raster = |page: usize| pane.raster(page, scale);
            let mut ops = pages::frame(&Frame {
                app: &pane.app,
                shown: &shown,
                view: rect(dirty),
                raster: &raster,
                state: &state,
                caret: focused && pane.blink.get().lit,
                names: pane.names.get(),
                palette: &palette,
                ignored: &pane.grammar.borrow().ignored,
                touched: pane.flash(),
            });
            let held = pane.column.get().and_then(|(grip, _)| grip.line(&shown.strip));
            if let Some((x, top, bottom)) = held {
                ops.push(crate::ops::Op::Fill {
                    rect: Rect::new(x - 1.0, top, 2.0, bottom - top),
                    color: palette.accent,
                });
            }
            let Some(context) = NSGraphicsContext::currentContext() else {
                return;
            };
            let cg: Retained<CGContext> = context.CGContext();
            render::draw(&cg, &ops, &pane.text);
        }

        /// A key goes to the text system, which answers through the input client below.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.interpretKeyEvents(&NSArray::from_slice(&[event]));
        }

        /// The accessibility floor (decision 10): the page is a text area whose value is the
        /// document, a line a block, with the selection and the caret's line in it
        /// (`a11y.rs`).
        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        #[unsafe(method_id(accessibilityRole))]
        fn accessibility_role(&self) -> Option<Retained<NSString>> {
            // SAFETY: a constant AppKit exports.
            Some(unsafe { NSAccessibilityTextAreaRole }.copy())
        }

        #[unsafe(method_id(accessibilityValue))]
        fn accessibility_value(&self) -> Option<Retained<AnyObject>> {
            let value = NSString::from_str(&a11y::page_value(&self.ivars().app));
            Some(value.into_super().into())
        }

        #[unsafe(method(accessibilityNumberOfCharacters))]
        fn accessibility_number_of_characters(&self) -> NSInteger {
            a11y::page_value(&self.ivars().app).encode_utf16().count() as NSInteger
        }

        #[unsafe(method(accessibilitySelectedTextRange))]
        fn accessibility_selected_text_range(&self) -> NSRange {
            let pane = self.ivars();
            ns_range(a11y::page_range(&pane.app, &pane.state.borrow()))
        }

        #[unsafe(method(accessibilityInsertionPointLineNumber))]
        fn accessibility_insertion_point_line_number(&self) -> NSInteger {
            a11y::page_line(&self.ivars().state.borrow()) as NSInteger
        }

        /// `NSResponder`'s older `insertText:`, which some senders still use — a Services menu
        /// item, a script — rather than the input client's form below.
        #[unsafe(method(insertText:))]
        fn insert_text(&self, string: &AnyObject) {
            let text = string_of(string);
            self.ivars().act_on(|page, app, _| {
                input::insert(app, page, &text, NOT_FOUND..NOT_FOUND)
            });
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            let at = located(self, event);
            if event.clickCount() == 1 && !shifted(event) && self.ivars().hold_column(at) {
                return;
            }
            self.ivars().click(at, event.clickCount(), shifted(event));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            self.ivars().drop_column();
        }

        /// Over a table column's edge, the pointer that says it can be dragged.
        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let pane = self.ivars();
            if pane.app.is_read_only() {
                return;
            }
            let cursor = NSCursor::columnResizeCursor();
            let seen = rect(self.visibleRect());
            let shown = pane.shown();
            for page in shown.visible(seen.y, seen.y + seen.h) {
                for edge in shown.set.pages.get(page).map_or(&[][..], |page| &page.columns) {
                    if let Some((x, y)) = shown.strip.in_strip(page, edge.x, edge.top) {
                        let scale = shown.strip.scale();
                        let reach = 3.0 * scale;
                        let height = f64::from(edge.height) * scale;
                        let at = Rect::new(x - reach, y, 2.0 * reach, height);
                        self.addCursorRect_cursor(ns_rect(at), &cursor);
                    }
                }
            }
        }

        /// A right-click: the page's context menu, from `menu.rs`'s table. Outside the
        /// selection it puts the caret there first, so the menu acts on what was clicked.
        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            let pane = self.ivars();
            if let Some(caret) = pane.hit(located(self, event)) {
                let inside = pane
                    .state
                    .borrow()
                    .selection()
                    .is_some_and(|(from, to)| from <= caret && caret <= to);
                if !inside {
                    pane.go_to(caret);
                }
            }
            let menu = crate::app::context_menu(&crate::menu::PAGE_CONTEXT, self.mtm());
            // Over a misspelt word, what it might have been leads the menu, as in every Mac
            // text view (`spelling.rs`).
            let caret = pane.state.borrow().caret;
            crate::spelling::lead_menu(pane, &menu, caret, self.mtm());
            // A grammar finding there leads, ahead of a misspelling inside it.
            crate::grammar::lead_menu(pane, &menu, caret, self.mtm());
            Some(menu)
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let at = located(self, event);
            if self.ivars().drag_column(at) {
                return;
            }
            if let Some(caret) = self.ivars().hit(at) {
                self.ivars().act_on(|page, _, _| {
                    page.place(caret, true);
                    Ok(())
                });
            }
        }

        /// Format ▸ Font ▸ Show Fonts: the panel told what the selection is set in first, so it
        /// opens on it.
        #[unsafe(method(orderFrontFontPanel:))]
        fn order_front_font_panel(&self, sender: Option<&AnyObject>) {
            self.ivars().show_font(self.mtm());
            // SAFETY: the sender is whatever sent this action, which is what the font
            // manager's own action takes.
            unsafe { NSFontManager::sharedFontManager(self.mtm()).orderFrontFontPanel(sender) };
        }

        /// The font panel's answer (`formatting.rs`).
        #[unsafe(method(changeFont:))]
        fn change_font(&self, _sender: Option<&AnyObject>) {
            self.ivars().change_font(self.mtm());
        }

        /// The colour panel's colour, as the text's.
        #[unsafe(method(changeColor:))]
        fn change_color(&self, sender: Option<&AnyObject>) {
            let color = sender
                .and_then(|sender| sender.downcast_ref::<NSColorPanel>()).map_or_else(|| NSColorPanel::sharedColorPanel(self.mtm()).color(), NSColorPanel::color);
            self.ivars().change_color(&color);
        }

        #[unsafe(method(copy:))]
        fn copy(&self, _sender: Option<&AnyObject>) {
            self.ivars().copy();
        }

        /// Edit ▸ Find's four items, told apart by the sender's tag (`find_bar.rs`).
        #[unsafe(method(performFindPanelAction:))]
        fn perform_find_panel_action(&self, sender: Option<&AnyObject>) {
            let tag = sender
                .and_then(|sender| sender.downcast_ref::<NSMenuItem>())
                .map_or(0, objc2_app_kit::NSMenuItem::tag);
            self.ivars().find_panel_action(tag);
        }

        #[unsafe(method(cut:))]
        fn cut(&self, _sender: Option<&AnyObject>) {
            let pane = self.ivars();
            pane.copy();
            pane.act_on(|page, app, _| page.drop_selection(app).map(|_| ()));
        }

        /// Edit ▸ Paste: the pasteboard's HTML table as a table, otherwise its plain text, a
        /// newline a new block.
        #[unsafe(method(paste:))]
        fn paste(&self, _sender: Option<&AnyObject>) {
            let (text, html) = (clipboard::read(), clipboard::read_html());
            if text.is_some() || html.is_some() {
                self.ivars().act_on(|page, app, _| {
                    page.paste_rich(app, text.as_deref().unwrap_or_default(), html.as_deref())
                });
            }
        }

        #[unsafe(method(delete:))]
        fn delete(&self, _sender: Option<&AnyObject>) {
            self.ivars()
                .act_on(|page, app, _| page.drop_selection(app).map(|_| ()));
        }

        #[unsafe(method(selectAll:))]
        fn select_all(&self, _sender: Option<&AnyObject>) {
            self.ivars().act_on(|page, app, _| {
                page.select_all(app);
                Ok(())
            });
        }

        /// Edit ▸ Undo — the core's history, never AppKit's (architecture rule 2).
        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            self.ivars().step_back(true);
        }

        #[unsafe(method(flashTick:))]
        fn flash_tick(&self, _timer: &NSTimer) {
            self.ivars().flash_tick();
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            self.ivars().step_back(false);
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let pane = self.ivars();
            let selected = pane.state.borrow().selection().is_some();
            let action = item
                .action()
                .map(|action| action.name().to_str().unwrap_or_default().to_owned());
            match action.as_deref() {
                Some("undo:") => {
                    crate::grid_view::name_history(item, tr!("Undo"), pane.app.undo_name());
                    pane.app.can_undo()
                }
                Some("redo:") => {
                    crate::grid_view::name_history(item, tr!("Redo"), pane.app.redo_name());
                    pane.app.can_redo()
                }
                Some("paste:") => clipboard::can_paste(),
                Some("copy:" | "cut:" | "delete:") => selected,
                _ => true,
            }
        }
    }

    unsafe impl NSObjectProtocol for PageView {}

    /// The input client: what the text system says a key means, and what an input method is
    /// composing (`text/input.rs` for every range).
    unsafe impl NSTextInputClient for PageView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text_replacement_range(&self, string: &AnyObject, replacement: NSRange) {
            let text = string_of(string);
            self.ivars()
                .act_on(|page, app, _| input::insert(app, page, &text, range(replacement)));
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command_by_selector(&self, selector: Sel) {
            let name = selector.name().to_str().unwrap_or_default();
            match keys::page_action(name) {
                Some(action) => self.ivars().act(action),
                None => NSBeep(),
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, string: &AnyObject, selected: NSRange, replacement: NSRange) {
            let text = string_of(string);
            self.ivars().act_on(|page, app, _| {
                input::mark(app, page, &text, range(selected), range(replacement))
            });
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.ivars().act_on(|page, app, _| page.unmark(app));
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            let pane = self.ivars();
            ns_range(input::selected_range(&pane.app, &pane.state.borrow()))
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            let pane = self.ivars();
            input::marked_range(&pane.app, &pane.state.borrow())
                .map_or(NSRange::new(NOT_FOUND, 0), ns_range)
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.ivars().state.borrow().composing.is_some()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(
            &self,
            proposed: NSRange,
            actual: *mut NSRange,
        ) -> Option<Retained<NSAttributedString>> {
            // A `method_id` body may not return early, so the work is a function's.
            substring(self.ivars(), proposed, actual)
        }

        /// No attributes are taken from marked text: it is drawn in the run's own face and
        /// underlined, the Mac convention, whatever the input method suggests.
        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes_for_marked_text(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        /// Where a range is on the screen — the candidate window goes under it.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect_for_character_range(&self, wanted: NSRange, actual: *mut NSRange) -> NSRect {
            let pane = self.ivars();
            let state = pane.state.borrow();
            let at = range(wanted);
            let units = if at.start == NOT_FOUND { 0 } else { at.start };
            let caret = input::caret_at(&pane.app, &state, units);
            // The same state with its caret at that unit — inside the marked text when there is
            // some, so the rectangle comes from the laid-out composition.
            let mut probe = state.clone();
            match &mut probe.composing {
                Some(composing) => {
                    let inside = caret.offset.saturating_sub(state.caret.offset);
                    composing.selected = inside..inside;
                }
                None => probe.caret = caret,
            }
            drop(state);
            if !actual.is_null() {
                // SAFETY: a non-null `actualRange` is an out-pointer the caller owns.
                unsafe { *actual = NSRange::new(units, 0) };
            }
            let Some(place) = pane.caret_rect(&probe) else {
                return NSRect::ZERO;
            };
            let in_window = self.convertRect_toView(ns_rect(place), None);
            self.window()
                .map_or(in_window, |window| window.convertRectToScreen(in_window))
        }

        /// Which unit of the caret's block a point on the screen is over, or nothing when it is
        /// over another block.
        #[unsafe(method(characterIndexForPoint:))]
        fn character_index_for_point(&self, point: NSPoint) -> NSUInteger {
            let Some(window) = self.window() else {
                return NOT_FOUND;
            };
            let at = self.convertPoint_fromView(window.convertPointFromScreen(point), None);
            let pane = self.ivars();
            let state = pane.state.borrow();
            match pane.hit(at) {
                Some(caret) if caret.block == state.caret.block => {
                    input::units(&input::seen(&pane.app, &state), caret.offset)
                }
                _ => NOT_FOUND,
            }
        }
    }
);

/// `attributedSubstringForProposedRange:actualRange:`'s answer.
fn substring(
    pane: &TextPane,
    proposed: NSRange,
    actual: *mut NSRange,
) -> Option<Retained<NSAttributedString>> {
    let (text, covered) = input::substring(&pane.app, &pane.state.borrow(), range(proposed))?;
    if !actual.is_null() {
        // SAFETY: a non-null `actualRange` is an out-pointer the caller owns.
        unsafe { *actual = ns_range(covered) };
    }
    Some(NSAttributedString::from_nsstring(&NSString::from_str(
        &text,
    )))
}

fn frame(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

/// The word processor's scroll view, with the page in it. The view holds `pane`, and the scroll
/// view holds the view.
pub fn page_view(
    pane: &Rc<TextPane>,
    size: NSSize,
    mtm: MainThreadMarker,
) -> Retained<NSScrollView> {
    let scroll = NSScrollView::initWithFrame(
        NSScrollView::alloc(mtm),
        frame(0.0, 0.0, size.width, size.height),
    );
    scroll.setHasVerticalScroller(true);
    // A pinch, and View ▸ Zoom's three items (`zoom.rs`).
    scroll.setAllowsMagnification(true);
    scroll.setMinMagnification(crate::zoom::STOPS[0]);
    scroll.setMaxMagnification(crate::zoom::STOPS[crate::zoom::STOPS.len() - 1]);
    scroll.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    let page: Retained<PageView> = {
        let this = PageView::alloc(mtm).set_ivars(pane.clone());
        // SAFETY: `initWithFrame:` is `NSView`'s designated initialiser.
        unsafe { msg_send![super(this), initWithFrame: frame(0.0, 0.0, size.width, size.height)] }
    };
    crate::dropping::accept(&page);
    scroll.setDocumentView(Some(&page));
    *pane.view.borrow_mut() = Some(Weak::from_retained(&page));
    pane.fit();
    scroll
}
