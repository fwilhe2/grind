// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The grid inside an `NSScrollView` — the spreadsheet's document view, the one place this shell
//! draws a sheet (decision 3: AppKit draws the chrome, this the document).
//!
//! Four flipped views over one [`Pane`]: the grid as the scroll view's document view, as large as
//! the part of the sheet worth scrolling to; the column and row header bands as subviews
//! of the scroll view, scrolled and zoomed by their bounds so each stays put along its own axis; and the corner over both. The scroll view
//! scrolls, elastic, with the system's scrollers, and every view draws through `sheet::paint` and
//! [`crate::render::draw`], `--render-to`'s path too.
//!
//! **The selection is the pane's**, and every input asks `sheet::select` what it becomes: a key
//! through `interpretKeyEvents:` and `doCommandBySelector:` (the user's own bindings, read by
//! `keys.rs`), a click or drag on the grid, a click on a band. A change redraws the four views,
//! scrolls the active cell into sight beside the bands, and tells the name box and status
//! read-out.
//!
//! The grid view's coordinates put the sheet's top-left cell at `(HEADER_W, HEADER_H)`; the bands
//! float over that margin.

use grind_core::{said, tr, tr_later};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak as RcWeak};
use std::sync::Arc;

use grind_core::color::{self, Rgb};
use grind_sheet::nav::Selection;
use grind_sheet::{ChartKind, ChartLegend};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
    NSAccessibilityPostNotificationWithUserInfo, NSAccessibilityTableRole,
    NSAutoresizingMaskOptions, NSBeep, NSColor, NSColorPanel, NSColorSpace, NSControlStateValueOn,
    NSCursor, NSCursorFrameResizeDirections, NSCursorFrameResizePosition, NSDragOperation,
    NSDraggingInfo, NSEvent, NSEventModifierFlags, NSFontManager, NSGraphicsContext, NSMenu,
    NSMenuItem, NSPopUpButton, NSScrollView, NSScrollViewDidEndLiveMagnifyNotification,
    NSTextField, NSView, NSViewBoundsDidChangeNotification, NSViewFrameDidChangeNotification,
};
use objc2_core_graphics::CGContext;
use objc2_foundation::{
    NSArray, NSAttributedString, NSDictionary, NSNotificationCenter, NSObject, NSPoint, NSRect,
    NSSize, NSString, NSTimer,
};

use crate::banner::Banner;
use crate::editor::Edit;
use crate::find_bar::FindBar;
use crate::keys;
use crate::metrics::{BASE_PT, CoreText};
use crate::render;
use crate::sheet::chart::Change;
use crate::sheet::geom::{Grid, HEADER_H, HEADER_W, Rect};
use crate::sheet::paint::{self, Look, Op, Palette};
use crate::sheet::resize::{self, Axis, Drag};
use crate::sheet::select;
use crate::sheet::state::{self, Mode, Seed};
use crate::watch::Turn;

/// Something told the new selection whenever it changes.
type Listener = Box<dyn Fn(Selection)>;
/// Something told the text being edited, or the active cell's, whenever it changes.
type TextListener = Box<dyn Fn(&str)>;

/// Edit ▸ Undo or Redo titled with what it would do — *Undo Typing in B4* — as macOS's own
/// applications title them; `verb` alone when there is nothing.
pub(crate) fn name_history(item: &NSMenuItem, verb: &str, name: Option<&str>) {
    let title = match name {
        Some(name) => tr!("{verb} {step}", verb = verb, step = name),
        None => verb.to_owned(),
    };
    item.setTitle(&NSString::from_str(&title));
}

/// What every view of one spreadsheet window draws from and answers to: the document, which sheet
/// is showing, where its cells are, the fonts it is measured in, and the selection.
pub struct Pane {
    /// This pane, weakly — what an object the pane creates (the editor's delegate) holds.
    me: RcWeak<Pane>,
    pub app: Arc<grind_sheet::App>,
    pub sheet: Cell<usize>,
    pub grid: RefCell<Grid>,
    pub text: CoreText,
    pub selection: Cell<Selection>,
    /// The four views, held weakly — each holds the pane, and the scroll view holds them.
    views: RefCell<Vec<Weak<NSView>>>,
    /// The grid view itself, which is what scrolls a cell into sight.
    grid_view: RefCell<Option<Weak<GridView>>>,
    /// Told the new selection whenever it changes: the name box and the status bar.
    listeners: RefCell<Vec<Listener>>,
    /// Objects nothing else holds strongly — a control's target, which the control holds weakly.
    kept: RefCell<Vec<Retained<NSObject>>>,
    /// The name box, once the window has one — what Go To puts the keyboard in.
    name_box: RefCell<Option<Weak<NSTextField>>>,
    /// The titlebar's spelling-language picker (`accessory.rs`), kept so a choice made in the
    /// Edit menu shows in it too.
    spelling_picker: RefCell<Option<Weak<NSPopUpButton>>>,
    /// The two bands, which change size with the sheet.
    bands: RefCell<Option<(Weak<ColumnHeader>, Weak<RowHeader>)>>,
    corner: RefCell<Option<Weak<Corner>>>,
    /// The cell being edited, if one is (`editor.rs`).
    pub(crate) edit: RefCell<Option<Edit>>,
    /// The notice banner, once the window has one (`banner.rs`).
    pub(crate) banner: RefCell<Option<Banner>>,
    /// The last `App::undo_offer` the banner said, so each is said once.
    offered: RefCell<Option<grind_sheet::UndoOffer>>,
    /// Sheets already offered a header freeze in this window, so each is offered once.
    freeze_offered: RefCell<std::collections::HashSet<String>>,
    /// Told the text being edited as it changes: the formula read-out.
    text_listeners: RefCell<Vec<TextListener>>,
    /// Told that the document changed — which is what marks it edited, and what autosave reads.
    on_change: crate::watch::OnChange,
    /// Which way the change being made goes — set around an undo or a redo.
    turn: Cell<Turn>,
    /// What the last undo or redo changed, and when — lit while it fades.
    touched: Cell<Option<(grind_sheet::Footprint, std::time::Instant)>>,
    /// The timer that repaints the fade, while one runs.
    flasher: RefCell<Option<Retained<NSTimer>>>,
    /// Told when the document or the sheet showing changed — the sidebar, which lists the
    /// sheets and what `grind lint` finds, and has nothing to say about a move of the cursor.
    document_listeners: RefCell<Vec<Box<dyn Fn()>>>,
    /// The find bar, once the window has one (`find_bar.rs`).
    pub(crate) find_bar: RefCell<Option<Retained<FindBar>>>,
    /// The filter list opened last.
    filter_popover: RefCell<Option<Retained<crate::filter_popover::FilterPopover>>>,
    date_popover: RefCell<Option<Retained<crate::date_popover::DatePopover>>>,
    /// The data bars' popover opened last.
    bars_popover: RefCell<Option<Retained<crate::bars_popover::BarsPopover>>>,
    /// Whether formulas are read in plain English — View ▸ Friendly Formulas.
    pub friendly: Cell<bool>,
    /// What the last move announced (decision 10) — kept so a drive can read back what
    /// VoiceOver was told.
    pub announced: RefCell<String>,
    /// The sheet and the cell it was about.
    announced_at: Cell<Option<(usize, grind_sheet::Pos)>>,
    /// The rows and cells VoiceOver has asked for (`explore.rs`).
    pub explored: RefCell<crate::explore::Explored>,
    /// Which of `doc/view-modes.md`'s overlays are drawn — View ▸ Cell Roles and Names. Asked for
    /// on every paint, never written.
    pub overlays: Cell<grind_sheet::view::Overlays>,
    /// A track picked up by its edge in a header band, until the button comes up (`resize.rs`).
    resizing: Cell<Option<Drag>>,
    /// Where a drag of the fill handle has got to, while one is under way.
    filling: Cell<Option<grind_sheet::Pos>>,
    /// View ▸ Formulas: every formula shown rather than its value. Drawn, never written.
    pub formulas: Cell<bool>,
    /// View ▸ Calculations…: what the sidebar's Calculations section is narrowed to, while it
    /// is shown.
    pub calculations: RefCell<Option<String>>,
    /// Data ▸ Trace Dependencies: the traced cell, as its sheet and place, while it is marked.
    pub trace: Cell<Option<(usize, grind_sheet::Pos)>>,
    /// The sheet and range Format ▸ Copy Style took.
    pub style_source: Cell<Option<(usize, grind_sheet::Pos, grind_sheet::Pos)>>,
    /// The selected chart, as the sheet it is on and its index there (`doc/chart-handling.md`):
    /// outlined and handled, and what ⌫, the arrows and Return mean. Read through
    /// [`Pane::chart_now`], which lets go of one on another sheet or one deleted away.
    chart_selected: Cell<Option<(usize, usize)>>,
    /// A chart held by the pointer — drawn where the drag has it until the button comes up, which
    /// is one `App::reshape_chart`.
    chart_grab: Cell<Option<crate::sheet::chart::Grab>>,
    /// Spelling: the person's remembered choice (so *Check Spelling While Typing* off here is off
    /// in every spreadsheet), the last choice that was not Off, the dictionary *Ignore Spelling*
    /// adds to, the word and suggestions a context menu opened on, and the word *Check Document
    /// Now* last stopped on.
    pub(crate) spelling: Cell<grind_spell::Setting>,
    pub(crate) spelling_on: Cell<grind_spell::Setting>,
    pub(crate) speller: RefCell<Option<Arc<grind_spell::Speller>>>,
    pub(crate) offers: RefCell<Option<(grind_sheet::Misspelling, Vec<String>)>>,
    pub(crate) spell_stop: RefCell<Option<grind_sheet::Misspelling>>,
}

impl Pane {
    pub fn new(app: Arc<grind_sheet::App>) -> Rc<Pane> {
        let text = CoreText::new(BASE_PT);
        let first = app.first_shown_sheet();
        if grind_sheet::fit::on_open() {
            grind_sheet::fit::show_all(&app, |sheet, tracks| {
                resize::fit_plan(&app, sheet, tracks, &text)
            });
        }
        let grid = Grid::measured(&app, first, &text);
        let remembered = grind_spell::preference::load(grind_core::DocumentKind::Spreadsheet);
        let pane = Rc::new_cyclic(|me| Pane {
            me: me.clone(),
            app,
            sheet: Cell::new(first),
            grid: RefCell::new(grid),
            text,
            selection: Cell::new(Selection::default()),
            views: RefCell::new(Vec::new()),
            grid_view: RefCell::new(None),
            listeners: RefCell::new(Vec::new()),
            kept: RefCell::new(Vec::new()),
            name_box: RefCell::new(None),
            spelling_picker: RefCell::new(None),
            bands: RefCell::new(None),
            corner: RefCell::new(None),
            edit: RefCell::new(None),
            banner: RefCell::new(None),
            offered: RefCell::new(None),
            freeze_offered: RefCell::new(std::collections::HashSet::new()),
            text_listeners: RefCell::new(Vec::new()),
            on_change: RefCell::new(None),
            turn: Cell::new(Turn::Done),
            touched: Cell::new(None),
            flasher: RefCell::new(None),
            document_listeners: RefCell::new(Vec::new()),
            find_bar: RefCell::new(None),
            filter_popover: RefCell::new(None),
            date_popover: RefCell::new(None),
            bars_popover: RefCell::new(None),
            friendly: Cell::new(true),
            overlays: Cell::new(grind_sheet::view::Overlays::NONE),
            announced: RefCell::new(String::new()),
            announced_at: Cell::new(None),
            explored: RefCell::default(),
            resizing: Cell::new(None),
            filling: Cell::new(None),
            formulas: Cell::new(false),
            calculations: RefCell::new(None),
            trace: Cell::new(None),
            style_source: Cell::new(None),
            chart_selected: Cell::new(None),
            chart_grab: Cell::new(None),
            spelling: Cell::new(remembered),
            spelling_on: Cell::new(match remembered {
                grind_spell::Setting::Off => grind_spell::Setting::Automatic,
                on => on,
            }),
            speller: RefCell::new(None),
            offers: RefCell::new(None),
            spell_stop: RefCell::new(None),
        });
        pane.check_spelling();
        pane
    }

    /// The selected cells' data bars, in a popover beside the active one.
    pub(crate) fn data_bars(&self) -> grind_sheet::Result<()> {
        let selection = self.selection.get();
        let choice = grind_sheet::BarChoice::at(&self.app, self.sheet.get(), selection)?;
        let Some(view) = self.grid_view.borrow().as_ref().and_then(Weak::load) else {
            return Ok(());
        };
        let beside = {
            let grid = self.grid.borrow();
            let cell = grid.cell(selection.active.row, selection.active.col);
            let shown = rect(view.visibleRect());
            let (x, y) = grid.frozen_at((cell.x, cell.y), (shown.x, shown.y));
            let cell = Rect::new(x + HEADER_W, y + HEADER_H, cell.w, cell.h);
            let seen = cell.intersection(&shown);
            if seen.is_empty() { shown } else { seen }
        };
        let opened = crate::bars_popover::open(self.me.clone(), choice, &view, ns_rect(beside));
        *self.bars_popover.borrow_mut() = Some(opened);
        Ok(())
    }

    /// Undo, or with `back` false redo, and light up what came back.
    pub(crate) fn step_back(&self, back: bool) {
        self.turn
            .set(if back { Turn::Undone } else { Turn::Redone });
        let stepped = if back {
            self.app.undo()
        } else {
            self.app.redo()
        };
        self.turn.set(Turn::Done);
        let Some(footprint) = self.app.touched().filter(|_| stepped) else {
            return;
        };
        self.touched
            .set(Some((footprint, std::time::Instant::now())));
        let Some(view) = self.grid_view.borrow().as_ref().and_then(Weak::load) else {
            return;
        };
        if footprint.sheet == self.sheet.get()
            && let Some(at) = footprint.reveal(self.selection.get().active)
        {
            let cell = self.grid.borrow().cell(at.row, at.col);
            view.scrollRectToVisible(ns_rect(cell.offset(HEADER_W, HEADER_H)));
        }
        if self.flasher.borrow().is_none() {
            // SAFETY: `flashTick:` is the grid view's own method, taking the timer; the timer
            // holds the view until `flash_tick` invalidates it once the light is out.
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
            self.touched.set(None);
            if let Some(timer) = self.flasher.borrow_mut().take() {
                timer.invalidate();
            }
        }
        self.repaint();
    }

    /// What is lit on the sheet showing, and how strongly.
    fn flash(&self) -> Option<(grind_sheet::Footprint, f64)> {
        let (footprint, at) = self.touched.get()?;
        let ms = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
        let strength = grind_core::color::flash(ms)?;
        (footprint.sheet == self.sheet.get()).then_some((footprint, strength))
    }

    /// Ask every view of this pane to draw again — after a change the document did not make,
    /// such as spelling switched on or off.
    pub(crate) fn repaint(&self) {
        for view in self.views.borrow().iter().filter_map(Weak::load) {
            view.setNeedsDisplay(true);
        }
    }

    /// The selected chart's index, if it is on the sheet showing and still exists.
    pub(crate) fn chart_now(&self) -> Option<usize> {
        let (sheet, index) = self.chart_selected.get()?;
        let count = self
            .app
            .charts(self.sheet.get())
            .map_or(0, |charts| charts.len());
        (sheet == self.sheet.get() && index < count).then_some(index)
    }

    /// Select a chart, or let go of one; the listeners hear of it, since a chart is what the
    /// inspector then describes.
    fn select_chart(&self, index: Option<usize>) {
        let chosen = index.map(|index| (self.sheet.get(), index));
        if self.chart_selected.replace(chosen) == chosen {
            return;
        }
        let selection = self.selection.get();
        for listener in self.listeners.borrow().iter() {
            listener(selection);
        }
    }

    /// The window's find bar.
    pub fn set_find_bar(&self, bar: Retained<FindBar>) {
        *self.find_bar.borrow_mut() = Some(bar);
    }

    /// `performFindPanelAction:` — which of Find's items, by its tag (`find_bar.rs`).
    pub fn find_panel_action(&self, tag: isize) {
        let bar = self.find_bar.borrow().clone();
        if let Some(bar) = bar {
            bar.action(tag);
        }
    }

    /// Call `listener` whenever the document or the sheet showing changes.
    pub fn listen_document(&self, listener: impl Fn() + 'static) {
        self.document_listeners
            .borrow_mut()
            .push(Box::new(listener));
    }

    fn tell_document(&self) {
        for listener in self.document_listeners.borrow().iter() {
            listener();
        }
    }

    /// This pane, weakly.
    pub fn me(&self) -> RcWeak<Pane> {
        self.me.clone()
    }

    /// The grid view, while it exists.
    pub fn grid_view(&self) -> Option<Retained<GridView>> {
        self.grid_view.borrow().as_ref().and_then(Weak::load)
    }

    /// The active cell, when it has a list to offer and is not being edited.
    fn offered(&self) -> Option<grind_sheet::Pos> {
        if self.is_editing() {
            return None;
        }
        grind_sheet::validation::offered_at(&self.app, self.sheet.get(), self.selection.get())
    }

    /// The window's banner.
    pub fn set_banner(&self, banner: Banner) {
        *self.banner.borrow_mut() = Some(banner);
    }

    /// Call `listener` with the text being edited — or the active cell's — from now on.
    pub fn listen_text(&self, listener: impl Fn(&str) + 'static) {
        listener(&self.edit_text());
        self.text_listeners.borrow_mut().push(Box::new(listener));
    }

    /// Tell the text listeners what the edit, or the active cell, now says.
    pub fn edit_changed(&self) {
        // With View ▸ Names on, a formula is read through the names it uses — `=rate*subtotal`
        // where the file stores `=[.B2]*[.B7]` (`App::named_formula`, `doc/view-modes.md` §3.3).
        let named = (!self.is_editing() && self.overlays.get().names)
            .then(|| {
                self.app
                    .named_formula(self.sheet.get(), self.selection.get().active)
                    .ok()
                    .flatten()
            })
            .flatten();
        let text = crate::sheet::assist::read_out(
            &named.unwrap_or_else(|| self.edit_text()),
            self.is_editing(),
            self.friendly.get(),
        );
        for listener in self.text_listeners.borrow().iter() {
            listener(&text);
        }
    }

    /// What to do when the document changes — the document marks itself edited.
    pub fn on_change(&self, callback: impl Fn(Turn) + 'static) {
        *self.on_change.borrow_mut() = Some(Box::new(callback));
    }

    /// The selection continued to `to`, a series where it defines one (`App::extend_shown`), and
    /// selected with what it filled — the fill handle let go there.
    pub(crate) fn fill_to(&self, to: grind_sheet::Pos) {
        let (start, end) = self.selection.get().rect();
        let grown = Selection {
            anchor: grind_sheet::Pos::new(start.row.min(to.row), start.col.min(to.col)),
            active: grind_sheet::Pos::new(end.row.max(to.row), end.col.max(to.col)),
        };
        match self.app.extend_shown(
            self.sheet.get(),
            start,
            end,
            to,
            grind_sheet::RecalcMode::Document,
        ) {
            Ok(_) => self.select(grown),
            Err(error) => self.say(Some((&error.to_string(), None))),
        }
    }

    /// The fill handle double-clicked: down as far as the filled column beside it goes
    /// (`nav::fill_down_to`).
    pub(crate) fn fill_down_beside(&self) {
        let sheet = self.sheet.get();
        let (start, end) = self.selection.get().rect();
        let (rows, _) = self.app.used_extent(sheet).unwrap_or((0, 0));
        let occupied = grind_sheet::nav::occupied(&self.app, sheet);
        match grind_sheet::nav::fill_down_to(start, end, rows, occupied) {
            Some(to) => self.fill_to(to),
            None => self.say(Some((
                tr!("Nothing beside the selection to fill along"),
                None,
            ))),
        }
    }

    /// The core said the document changed (architecture rule 3: it pushes, shells never poll):
    /// read the sheet's axes again — an edit may have widened the used extent — resize the views,
    /// redraw them, tell the listeners, and mark the document edited.
    fn changed(&self) {
        self.reread();
        self.tell_change();
    }

    fn reread(&self) {
        // A sheet deleted — or one taken back by an undo — may be the one showing.
        let count = self.app.sheet_count().max(1);
        if self.sheet.get() >= count {
            self.sheet.set(count - 1);
            self.selection.set(Selection::default());
        }
        match self.app.undo_offer() {
            Some(offer) if self.offered.borrow().as_ref() != Some(&offer) => {
                self.say(Some((&offer.said, Some(crate::banner::Action::Undo))));
                self.offered.replace(Some(offer));
            }
            Some(_) => {}
            // An Undo button left up would take back some other edit now.
            None => {
                let action = self.banner.borrow().as_ref().and_then(Banner::action);
                if action == Some(crate::banner::Action::Undo) {
                    self.say(None);
                }
            }
        }
        self.tell_document();
        self.remeasure();
        let selection = self.selection.get();
        for listener in self.listeners.borrow().iter() {
            listener(selection);
        }
        self.edit_changed();
    }

    /// The document as a recalculation left it. One that belongs to the edit before it is no change
    /// of its own.
    pub(crate) fn recalculated(&self, change: bool) {
        self.reread();
        if change {
            self.tell_change();
        }
    }

    fn tell_change(&self) {
        if let Some(callback) = self.on_change.borrow().as_ref() {
            callback(self.turn.get());
        }
    }

    /// The window the grid is in.
    pub(crate) fn window(&self) -> Option<Retained<objc2_app_kit::NSWindow>> {
        self.grid_view
            .borrow()
            .as_ref()
            .and_then(Weak::load)?
            .window()
    }

    pub(crate) fn banner_hidden(&self) -> bool {
        (self.banner.borrow().as_ref()).is_none_or(Banner::is_hidden)
    }

    /// Offer once per sheet to freeze row 1 when the user scrolls past a heading row.
    pub(crate) fn maybe_offer_freeze_header(&self) {
        let row0 = self.grid.borrow().rows.size_of(0);
        if row0 <= 0.0 || self.scrolled().1 < row0 {
            return;
        }
        if self
            .banner
            .borrow()
            .as_ref()
            .is_some_and(|banner| !banner.is_hidden())
        {
            return;
        }
        let sheet = self.sheet.get();
        if grind_sheet::verbs::should_offer_freeze_header(&self.app, sheet)
            && let Ok(name) = self.app.sheet_name(sheet)
            && self.freeze_offered.borrow_mut().insert(name)
        {
            self.say(Some((
                grind_sheet::verbs::FREEZE_HEADER_OFFER,
                Some(crate::banner::Action::FreezeHeader),
            )));
        }
    }

    /// The views and bands sized to the grid as it stands, the bands' cursors placed again, and
    /// all of it drawn — after a drag changed a track's size on screen without the document
    /// knowing yet.
    fn relayout(&self) {
        let (w, h) = self.grid.borrow().size();
        if let Some(view) = self.grid_view() {
            view.setFrameSize(NSSize::new(HEADER_W + w, HEADER_H + h));
        }
        self.fit_bands();
        self.reset_band_cursors();
        for view in self.views.borrow().iter().filter_map(Weak::load) {
            view.setNeedsDisplay(true);
        }
    }

    /// The bands and the corner at the scroll view's magnification, over the clip view's top and
    /// left edges, scrolled with it by their bounds.
    pub fn fit_bands(&self) {
        let Some(view) = self.grid_view() else { return };
        let Some(scroll) = view.enclosingScrollView() else {
            return;
        };
        let m = scroll.magnification();
        let clip = scroll.contentView();
        let (at, shown) = (clip.bounds().origin, clip.frame());
        let (bw, bh) = (HEADER_W * m, HEADER_H * m);
        // Where the clip view's top is in the scroll view, flipped or not.
        let (top_y, below) = if scroll.isFlipped() {
            (shown.origin.y, shown.origin.y + bh)
        } else {
            (shown.origin.y + shown.size.height - bh, shown.origin.y)
        };
        let x0 = shown.origin.x;
        let place = |band: &NSView, f: NSRect, origin: NSPoint| {
            band.setFrame(f);
            band.setBoundsSize(NSSize::new(f.size.width / m, f.size.height / m));
            band.setBoundsOrigin(origin);
            band.setNeedsDisplay(true);
        };
        if let Some((columns, rows)) = self.bands.borrow().as_ref() {
            if let Some(columns) = columns.load() {
                let w = (shown.size.width - bw).max(0.0);
                place(
                    &columns,
                    frame(x0 + bw, top_y, w, bh),
                    NSPoint::new(at.x, 0.0),
                );
            }
            if let Some(rows) = rows.load() {
                let h = (shown.size.height - bh).max(0.0);
                place(&rows, frame(x0, below, bw, h), NSPoint::new(0.0, at.y));
            }
        }
        if let Some(corner) = self.corner.borrow().as_ref().and_then(Weak::load) {
            place(&corner, frame(x0, top_y, bw, bh), NSPoint::new(0.0, 0.0));
        }
    }

    /// The bands' resize cursors, placed again over edges that may have moved.
    fn reset_band_cursors(&self) {
        if let Some((columns, rows)) = self.bands.borrow().as_ref() {
            for band in [
                columns.load().map(Retained::into_super),
                rows.load().map(Retained::into_super),
            ]
            .into_iter()
            .flatten()
            {
                if let Some(window) = band.window() {
                    window.invalidateCursorRectsForView(&band);
                }
            }
        }
    }

    /// The pointer at `at` along a band: a track picked up when it is on an edge — and fitted
    /// instead, on a double-click — answering whether it was.
    fn grab_edge(&self, axis: Axis, at: f64, clicks: isize) -> bool {
        let track = {
            let grid = self.grid.borrow();
            match axis {
                Axis::Columns => resize::edge(&grid.cols, grid.shown_cols, at),
                Axis::Rows => resize::edge(&grid.rows, grid.shown_rows, at),
            }
        };
        let Some(track) = track else {
            return false;
        };
        if clicks >= 2 {
            self.resizing.set(None);
            self.fit_track(axis, track);
            return true;
        }
        let size = {
            let grid = self.grid.borrow();
            match axis {
                Axis::Columns => grid.cols.size_of(track),
                Axis::Rows => grid.rows.size_of(track),
            }
        };
        self.resizing.set(Some(Drag {
            axis,
            track,
            from: at,
            size,
        }));
        true
    }

    /// A drag under way: the track drawn at its new size, and nothing written. Answers whether a
    /// track was being dragged at all.
    fn drag_edge(&self, at: f64) -> bool {
        let Some(drag) = self.resizing.get() else {
            return false;
        };
        let size = drag.size_at(at);
        {
            let mut grid = self.grid.borrow_mut();
            match drag.axis {
                Axis::Columns => grid.cols = grid.cols.with(drag.track, size),
                Axis::Rows => grid.rows = grid.rows.with(drag.track, size),
            }
        }
        self.relayout();
        true
    }

    /// The button up: the size the drag ended at, written over every track it sizes as one
    /// undo step — or, when the pointer never moved, nothing.
    fn drop_edge(&self, at: f64) -> bool {
        let Some(drag) = self.resizing.take() else {
            return false;
        };
        if at == drag.from {
            return true;
        }
        let tracks = resize::tracks(self.selection.get(), drag.axis, drag.track);
        let length = Some(resize::length(drag.size_at(at)));
        let sheet = self.sheet.get();
        let done = match drag.axis {
            Axis::Columns => self.app.set_col_width(sheet, tracks, length),
            Axis::Rows => self.app.set_row_height(sheet, tracks, length),
        };
        if let Err(error) = done {
            self.say(Some((&error.to_string(), None)));
            // What the drag drew is not what the document holds; draw what it does.
            *self.grid.borrow_mut() = Grid::measured(&self.app, sheet, &self.text);
            self.relayout();
        }
        true
    }

    /// A double-click on an edge: a column as wide as what it holds, a row given back to its
    /// content — its own height taken away, as the GNOME window does.
    fn fit_track(&self, axis: Axis, track: u32) {
        let sheet = self.sheet.get();
        let tracks = resize::tracks(self.selection.get(), axis, track);
        let done = match axis {
            Axis::Columns => self.fit(tracks, 0..0),
            Axis::Rows => self.app.set_row_height(sheet, tracks, None).map(|_| ()),
        };
        if let Err(error) = done {
            self.say(Some((&error.to_string(), None)));
        }
    }

    /// Each of `cols` as wide as what it holds and each row of `rows` whose height no longer suits
    /// its text given it back, as one undo step — a double-click on an edge, Format ▸ Column ▸
    /// Fit Width to Content and Format ▸ Fit Content to Cells (`App::fit`).
    /// Every sheet fitted, shown and not written: Fit on Open.
    pub fn show_fit(&self) {
        grind_sheet::fit::show_all(&self.app, |sheet, tracks| {
            resize::fit_plan(&self.app, sheet, tracks, &self.text)
        });
        self.remeasure();
    }

    /// Every sheet back at the document's own sizes.
    pub fn hide_fit(&self) {
        for sheet in 0..self.app.sheet_count() {
            self.app.hide_fit(sheet);
        }
        self.remeasure();
    }

    /// The grid measured again, still reaching the cursor, and drawn.
    fn remeasure(&self) {
        let mut grid = Grid::measured(&self.app, self.sheet.get(), &self.text);
        grid.reach(self.selection.get().active);
        *self.grid.borrow_mut() = grid;
        self.relayout();
    }

    /// Where the sheet is scrolled to: the sheet point at the top left of the cells showing.
    fn scrolled(&self) -> (f64, f64) {
        self.grid_view().map_or((0.0, 0.0), |grid| {
            let shown = grid.visibleRect().origin;
            (shown.x, shown.y)
        })
    }

    pub fn fit(
        &self,
        cols: std::ops::Range<u32>,
        rows: std::ops::Range<u32>,
    ) -> Result<(), grind_sheet::Error> {
        let sheet = self.sheet.get();
        let plan = resize::fit_plan(&self.app, sheet, (cols, rows), &self.text);
        self.app.fit(sheet, plan).map(|_| ())
    }

    /// Where the bands' resize cursors go: a strip [`resize::GRAB`] either side of every shown
    /// edge inside `visible`, in the band's own coordinates.
    fn edge_strips(&self, axis: Axis, visible: Rect) -> Vec<Rect> {
        let grid = self.grid.borrow();
        let (sizes, range) = match axis {
            Axis::Columns => (&grid.cols, grid.cols_in(visible.x, visible.w)),
            Axis::Rows => (&grid.rows, grid.rows_in(visible.y, visible.h)),
        };
        range
            .filter(|track| sizes.size_of(*track) > 0.0)
            .map(|track| {
                let end = sizes.offset_of(track) + sizes.size_of(track) - resize::GRAB;
                match axis {
                    Axis::Columns => Rect::new(end, visible.y, 2.0 * resize::GRAB, visible.h),
                    Axis::Rows => Rect::new(visible.x, end, visible.w, 2.0 * resize::GRAB),
                }
            })
            .collect()
    }

    /// Follow the link of the cell at `at` (`place::follow`): to its cells, or with the program the
    /// Mac opens web and mail addresses with. Whether it has one.
    pub fn follow_link(&self, at: grind_sheet::Pos) -> bool {
        use grind_sheet::place::Goes;
        match grind_sheet::place::follow(&self.app, self.sheet.get(), at) {
            None => return false,
            Some(Err(why)) => self.say(Some((&why, None))),
            Some(Ok(Goes::Here(sheet, selection))) => {
                self.show_sheet(sheet);
                self.select(selection);
            }
            Some(Ok(Goes::Out(address))) => {
                let url = objc2_foundation::NSURL::URLWithString(&NSString::from_str(&address));
                let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
                if !url.is_some_and(|url| workspace.openURL(&url)) {
                    self.say(Some((tr!("The Mac could not open the link"), None)));
                }
            }
        }
        true
    }

    /// Show another sheet: its own axes, the views resized to them, the cursor home and the view
    /// at the top left — what choosing a sheet in the sidebar does.
    pub fn show_sheet(&self, sheet: usize) {
        if sheet == self.sheet.get() || sheet >= self.app.sheet_count() {
            return;
        }
        if self.banner.borrow().as_ref().and_then(Banner::action)
            == Some(crate::banner::Action::FreezeHeader)
        {
            self.say(None);
        }
        self.sheet.set(sheet);
        let grid = Grid::measured(&self.app, sheet, &self.text);
        let (w, h) = grid.size();
        *self.grid.borrow_mut() = grid;
        if let Some(view) = self.grid_view.borrow().as_ref().and_then(Weak::load) {
            view.setFrameSize(NSSize::new(HEADER_W + w, HEADER_H + h));
            view.scrollPoint(NSPoint::new(0.0, 0.0));
        }
        self.fit_bands();
        self.tell_document();
        // Another sheet is another selection, even when both are at A1: the listeners' words
        // depend on the sheet, so they are told whether or not the cell moved.
        self.selection.set(Selection::default());
        for view in self.views.borrow().iter().filter_map(Weak::load) {
            view.setNeedsDisplay(true);
        }
        for listener in self.listeners.borrow().iter() {
            listener(Selection::default());
        }
    }

    /// View ▸ Calculations…: the sidebar's Calculations section narrowed to `needle` — every
    /// formula when it is empty — or, with `None`, gone.
    pub fn show_calculations(&self, needle: Option<String>) {
        *self.calculations.borrow_mut() = needle;
        self.tell_document();
    }

    /// Data ▸ Trace Dependencies on the active cell — marked on the grid and listed in the
    /// sidebar — or, on the traced cell again, off.
    pub fn toggle_trace(&self) {
        let here = (self.sheet.get(), self.selection.get().active);
        self.trace
            .set((self.trace.get() != Some(here)).then_some(here));
        self.tell_document();
        for view in self.views.borrow().iter().filter_map(Weak::load) {
            view.setNeedsDisplay(true);
        }
    }

    /// The trace's levels, read again on every paint and every sidebar fill.
    pub fn traced(&self) -> Option<grind_sheet::graph::Dependencies> {
        let (sheet, at) = self.trace.get()?;
        self.app.dependencies(sheet, at, TRACE_DEPTH).ok()
    }

    /// What the trace marks on the sheet showing.
    pub fn trace_marks(&self) -> Vec<(grind_sheet::formula::eval::Area, grind_sheet::graph::Mark)> {
        self.traced()
            .map_or_else(Vec::new, |found| found.marks(self.sheet.get()))
    }

    /// View ▸ Formulas, on or off — a redraw and nothing else.
    pub fn toggle_formulas(&self) {
        self.formulas.set(!self.formulas.get());
        for view in self.views.borrow().iter().filter_map(Weak::load) {
            view.setNeedsDisplay(true);
        }
    }

    /// One overlay on or off — a redraw and nothing else: an overlay is read fresh on every paint
    /// and never stored in the document.
    pub fn toggle_overlay(&self, flag: fn(&mut grind_sheet::view::Overlays) -> &mut bool) {
        let mut overlays = self.overlays.get();
        let on = flag(&mut overlays);
        *on = !*on;
        self.overlays.set(overlays);
        for view in self.views.borrow().iter().filter_map(Weak::load) {
            view.setNeedsDisplay(true);
        }
        self.edit_changed();
    }

    /// Remember the window's name box, for Go To.
    pub fn set_name_box(&self, field: &Retained<NSTextField>) {
        *self.name_box.borrow_mut() = Some(Weak::from_retained(field));
    }

    pub fn set_spelling_picker(&self, picker: &Retained<NSPopUpButton>) {
        *self.spelling_picker.borrow_mut() = Some(Weak::from_retained(picker));
        self.show_spelling_setting();
    }

    /// Put the spelling setting on the titlebar's picker, whichever way it was chosen.
    pub(crate) fn show_spelling_setting(&self) {
        let picker = self.spelling_picker.borrow().as_ref().and_then(Weak::load);
        if let Some(picker) = picker {
            let at = grind_spell::Setting::ALL
                .iter()
                .position(|s| *s == self.spelling.get())
                .unwrap_or(0);
            picker.selectItemAtIndex(at as isize);
        }
    }

    /// Go To: the keyboard into the name box, whose text a field selects as it takes focus, so
    /// what is typed replaces it.
    pub fn focus_name_box(&self) {
        let Some(field) = self.name_box.borrow().as_ref().and_then(Weak::load) else {
            return;
        };
        if let Some(window) = field.window() {
            window.makeFirstResponder(Some(&field));
        }
    }

    /// Keep `object` alive for as long as the pane is.
    pub fn keep(&self, object: Retained<NSObject>) {
        self.kept.borrow_mut().push(object);
    }

    /// Give the keyboard back to the grid — after the name box has sent the selection somewhere.
    pub fn focus_grid(&self) {
        let Some(grid) = self.grid_view.borrow().as_ref().and_then(Weak::load) else {
            return;
        };
        if let Some(window) = grid.window() {
            window.makeFirstResponder(Some(&grid));
        }
    }

    /// Call `listener` with every new selection from now on, and once with the current one.
    pub fn listen(&self, listener: impl Fn(Selection) + 'static) {
        listener(self.selection.get());
        self.listeners.borrow_mut().push(Box::new(listener));
    }

    /// Make `selection` the selection: redraw, scroll the active cell into sight, and say so.
    pub fn select(&self, selection: Selection) {
        // A single cell inside a merge is the merge — its top-left cell — however it was
        // reached: a click, a go-to, a sidebar row.
        let merges = grind_sheet::nav::merges(&self.app, self.sheet.get());
        let selection = grind_sheet::nav::onto_merge(selection, &merges);
        if selection == self.selection.get() {
            return;
        }
        self.selection.set(selection);
        let grew = self.grid.borrow_mut().reach(selection.active);
        if grew {
            self.relayout();
        }
        for view in self.views.borrow().iter().filter_map(Weak::load) {
            view.setNeedsDisplay(true);
        }
        if let Some(grid) = self.grid_view.borrow().as_ref().and_then(Weak::load) {
            let reveal = select::reveal(&self.grid.borrow(), selection, rect(grid.visibleRect()));
            grid.scrollRectToVisible(ns_rect(reveal));
        }
        for listener in self.listeners.borrow().iter() {
            listener(selection);
        }
        self.edit_changed();
        self.announce(selection);
    }

    /// Say where the cursor went and what the cell shows — the accessibility floor's grid half.
    fn announce(&self, selection: Selection) {
        let sheet = self.sheet.get();
        let before = self.announced_at.replace(Some((sheet, selection.active)));
        let said = grind_sheet::place::announcement(
            &self.app,
            sheet,
            before
                .filter(|before| before.0 == sheet)
                .map(|before| before.1),
            selection,
            self.overlays.get(),
        );
        if let Some(grid) = self.grid_view() {
            let text = NSString::from_str(&said);
            let value: &AnyObject = &text;
            // SAFETY: the key is a constant AppKit exports, and its value a string.
            let key: &NSString = unsafe { NSAccessibilityAnnouncementKey };
            let info = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[value]);
            // SAFETY: the grid view is an accessibility element; the name is AppKit's own, and
            // the user info the dictionary its documentation asks for.
            unsafe {
                NSAccessibilityPostNotificationWithUserInfo(
                    &grid,
                    NSAccessibilityAnnouncementRequestedNotification,
                    Some(&info),
                );
            };
        }
        *self.announced.borrow_mut() = said;
    }
}

/// How many levels Data ▸ Trace Dependencies follows each way.
const TRACE_DEPTH: usize = 3;

/// What a cell's list menu acts on: the pane, the cell, and what each row types, by its tag.
pub struct Entries {
    pane: RcWeak<Pane>,
    sheet: usize,
    at: grind_sheet::Pos,
    inputs: Vec<String>,
}

// SAFETY: `NSObject` is the real superclass and each `#[unsafe(method)]` below has the Rust types
// of its selector's Objective-C signature.
define_class!(
    /// A cell's list menu's target: a row types its entry.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindEntryChoice"]
    #[ivars = Entries]
    pub struct EntryChoice;

    impl EntryChoice {
        #[unsafe(method(entryChose:))]
        fn chose(&self, sender: &NSMenuItem) {
            let entries = self.ivars();
            let input = (usize::try_from(sender.tag()).ok()).and_then(|at| entries.inputs.get(at));
            let (Some(pane), Some(input)) = (entries.pane.upgrade(), input) else {
                return;
            };
            let mode = grind_sheet::RecalcMode::Document;
            match pane.app.enter(entries.sheet, entries.at, input, mode) {
                Ok(_) => pane.say(None),
                Err(error) => pane.say(Some((&error.to_string(), None))),
            }
        }
    }
);

/// A chart menu's tags: the title, a change in words, `ChartKind::ALL` from [`CHART_KIND`], the
/// five legends from [`CHART_LEGEND`], export and removal.
const CHART_TITLE: isize = 0;
const CHART_WORDS: isize = 1;
const CHART_KIND: isize = 10;
const CHART_LEGEND: isize = 20;
const CHART_DELETE: isize = 30;
const CHART_EXPORT: isize = 31;

const CHART_LEGENDS: [(&str, Option<ChartLegend>); 5] = [
    (tr_later!("No Legend"), None),
    (tr_later!("Legend on the Right"), Some(ChartLegend::End)),
    (tr_later!("Legend at the Bottom"), Some(ChartLegend::Bottom)),
    (tr_later!("Legend at the Top"), Some(ChartLegend::Top)),
    (tr_later!("Legend on the Left"), Some(ChartLegend::Start)),
];

/// Export Chart…: the chart as a picture where the save panel says, SVG or PNG by the name's ending
/// (`grind_print::export_chart`).
fn export_chart(mtm: MainThreadMarker, pane: &Pane, index: usize) {
    use objc2_app_kit::{NSModalResponseOK, NSSavePanel};
    let sheet = pane.sheet.get();
    let panel = NSSavePanel::savePanel(mtm);
    let name = grind_print::chart_name(&pane.app, sheet, index);
    panel.setNameFieldStringValue(&NSString::from_str(&name));
    if panel.runModal() != NSModalResponseOK {
        return;
    }
    let Some(path) = panel.URL().and_then(|url| url.to_file_path()) else {
        return;
    };
    let fonts = grind_print::Fonts::bundled();
    let name = path.to_string_lossy();
    let written =
        grind_print::export_chart(&pane.app, sheet, index, &name, fonts).and_then(|bytes| {
            grind_core::atomic::write(&path, bytes)
                .map_err(|error| format!("{}: {error}", path.display()))
        });
    if let Err(why) = written {
        crate::prompt::tell(mtm, tr!("That could not be exported."), &why);
    }
}

// SAFETY: `NSObject` is the real superclass and each `#[unsafe(method)]` below has the Rust types
// of its selector's Objective-C signature.
define_class!(
    /// A chart's context menu's target: the pane and which chart.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindChartChoice"]
    #[ivars = (RcWeak<Pane>, usize)]
    pub struct ChartChoice;

    impl ChartChoice {
        #[unsafe(method(chartChose:))]
        fn chose(&self, sender: &NSMenuItem) {
            self.choose(sender.tag());
        }
    }
);

impl ChartChoice {
    fn choose(&self, tag: isize) {
        let (pane, index) = self.ivars();
        let Some(pane) = pane.upgrade() else {
            return;
        };
        let sheet = pane.sheet.get();
        let Some(chart) = pane
            .app
            .charts(sheet)
            .ok()
            .and_then(|charts| charts.get(*index).cloned())
        else {
            return;
        };
        let change = match tag {
            CHART_EXPORT => return export_chart(self.mtm(), &pane, *index),
            CHART_DELETE => {
                if let Err(error) = pane.app.remove_chart(sheet, *index) {
                    pane.say(Some((&error.to_string(), None)));
                }
                return;
            }
            CHART_WORDS => {
                let Some(words) = crate::prompt::ask(
                    self.mtm(),
                    tr!("Change Chart"),
                    said(grind_sheet::verbs::CHART_HINT),
                    tr!("Change"),
                    "",
                ) else {
                    return;
                };
                let said = match grind_sheet::verbs::restyle_chart(&pane.app, sheet, *index, &words)
                {
                    Ok(said) => tr!("{said} ⌘Z takes it back.", said = said),
                    Err(why) => why,
                };
                pane.say(Some((&said, None)));
                return;
            }
            CHART_TITLE => {
                let Some(title) = crate::prompt::ask(
                    self.mtm(),
                    tr!("Chart Title"),
                    tr!("What the chart is called, over it — or nothing for no title."),
                    tr!("Set"),
                    chart.title.as_deref().unwrap_or_default(),
                ) else {
                    return;
                };
                Change::Title(Some(title))
            }
            tag if (CHART_KIND..CHART_KIND + ChartKind::ALL.len() as isize).contains(&tag) => {
                Change::Kind(ChartKind::ALL[(tag - CHART_KIND) as usize])
            }
            tag if (CHART_LEGEND..CHART_LEGEND + 5).contains(&tag) => {
                Change::Legend(CHART_LEGENDS[(tag - CHART_LEGEND) as usize].1)
            }
            _ => return,
        };
        let spec = crate::sheet::chart::changed(&chart, change);
        if let Err(error) = pane.app.edit_chart(sheet, *index, &spec) {
            pane.say(Some((&error.to_string(), None)));
        }
    }
}

/// The cursor a selected chart's handle shows: AppKit's own for resizing a rectangular frame from
/// that edge or corner, both ways — the view is flipped, so north is the top.
fn frame_cursor(grip: grind_core::Grip) -> Retained<NSCursor> {
    use grind_core::Grip;
    let position = match grip {
        Grip::North | Grip::Body => NSCursorFrameResizePosition::Top,
        Grip::NorthEast => NSCursorFrameResizePosition::TopRight,
        Grip::East => NSCursorFrameResizePosition::Right,
        Grip::SouthEast => NSCursorFrameResizePosition::BottomRight,
        Grip::South => NSCursorFrameResizePosition::Bottom,
        Grip::SouthWest => NSCursorFrameResizePosition::BottomLeft,
        Grip::West => NSCursorFrameResizePosition::Left,
        Grip::NorthWest => NSCursorFrameResizePosition::TopLeft,
    };
    NSCursor::frameResizeCursorFromPosition_inDirections(
        position,
        NSCursorFrameResizeDirections::All,
    )
}

/// Have the core tell `pane` about every change to its document from now on.
pub fn watch(pane: &Rc<Pane>) {
    pane.app.set_observer(crate::watch::observer(pane));
    pane.app.defer_recalc(true);
}

/// A colour AppKit resolves for the current drawing appearance, as three bytes. A colour with no
/// sRGB form — a pattern — is a mid grey, which reads on either appearance.
pub(crate) fn rgb(color: &NSColor) -> Rgb {
    let Some(srgb) = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()) else {
        return (0x80, 0x80, 0x80);
    };
    let byte = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    (
        byte(srgb.redComponent()),
        byte(srgb.greenComponent()),
        byte(srgb.blueComponent()),
    )
}

/// The system's semantic colours, resolved in the appearance AppKit is drawing in: `drawRect:`
/// runs with the view's `effectiveAppearance` current, so dark mode, high contrast, the accent and
/// a forced appearance follow (decision 8).
pub(crate) fn palette() -> Palette {
    let page = rgb(&NSColor::textBackgroundColor());
    Palette {
        page,
        ink: rgb(&NSColor::textColor()),
        grid: rgb(&NSColor::gridColor()),
        header: rgb(&NSColor::controlBackgroundColor()),
        header_ink: rgb(&NSColor::secondaryLabelColor()),
        accent: rgb(&NSColor::controlAccentColor()),
        dark: color::luminance(page) < 0.5,
        misspelt: rgb(&NSColor::systemRedColor()),
    }
}

/// One device pixel, in points — how thin a grid line is on the screen `view` is on.
fn hairline(view: &NSView) -> f64 {
    view.window()
        .map_or(1.0, |window| window.backingScaleFactor())
        .max(1.0)
        .recip()
}

pub(crate) fn rect(frame: NSRect) -> Rect {
    Rect::new(
        frame.origin.x,
        frame.origin.y,
        frame.size.width,
        frame.size.height,
    )
}

pub(crate) fn ns_rect(rect: Rect) -> NSRect {
    NSRect::new(NSPoint::new(rect.x, rect.y), NSSize::new(rect.w, rect.h))
}

/// The context AppKit is drawing into right now, and `ops` put down on it.
fn draw(ops: &[Op], pane: &Pane) {
    let Some(context) = NSGraphicsContext::currentContext() else {
        return;
    };
    let cg: Retained<CGContext> = context.CGContext();
    render::draw(&cg, ops, &pane.text);
}

/// Where a mouse event happened, in `view`'s own coordinates.
pub(crate) fn located(view: &NSView, event: &NSEvent) -> NSPoint {
    view.convertPoint_fromView(event.locationInWindow(), None)
}

pub(crate) fn shifted(event: &NSEvent) -> bool {
    event.modifierFlags().contains(NSEventModifierFlags::Shift)
}

// SAFETY: `NSView` is the real superclass and each `#[unsafe(method)]` below has the Rust types of
// its selector's Objective-C signature.
define_class!(
    /// The cells, as the scroll view's document view.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindGridView"]
    #[ivars = Rc<Pane>]
    pub struct GridView;

    impl GridView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// The grid is a table to a screen reader, whose rows and cells are `explore.rs`'s.
        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        #[unsafe(method_id(accessibilityRole))]
        fn accessibility_role(&self) -> Option<Retained<NSString>> {
            // SAFETY: a constant AppKit exports.
            Some(unsafe { NSAccessibilityTableRole }.retain())
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn accessibility_label(&self) -> Option<Retained<NSString>> {
            let name = self.scene(|scene| scene.name(grind_sheet::place::Part::Grid));
            Some(NSString::from_str(&name))
        }

        /// The rows, and after them the views in the grid: the editor, while there is one.
        #[unsafe(method_id(accessibilityChildren))]
        fn accessibility_children(&self) -> Option<Retained<NSArray>> {
            // SAFETY: the superclass's own answer to the selector, which is an array or nothing.
            let views: Option<Retained<NSArray>> =
                unsafe { msg_send![super(self), accessibilityChildren] };
            let rows = self.explored_rows();
            Some(match views {
                Some(views) => rows.arrayByAddingObjectsFromArray(&views),
                None => rows,
            })
        }

        #[unsafe(method_id(accessibilityRows))]
        fn accessibility_rows(&self) -> Option<Retained<NSArray>> {
            Some(self.explored_rows())
        }

        #[unsafe(method_id(accessibilityVisibleRows))]
        fn accessibility_visible_rows(&self) -> Option<Retained<NSArray>> {
            Some(self.explored_rows())
        }

        #[unsafe(method_id(accessibilitySelectedCells))]
        fn accessibility_selected_cells(&self) -> Option<Retained<NSArray>> {
            Some(self.explored_selection())
        }

        #[unsafe(method(accessibilityRowCount))]
        fn accessibility_row_count(&self) -> isize {
            grind_sheet::MAX_ROWS as isize
        }

        #[unsafe(method(accessibilityColumnCount))]
        fn accessibility_column_count(&self) -> isize {
            grind_sheet::MAX_COLS as isize
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(
            &self,
            info: &ProtocolObject<dyn NSDraggingInfo>,
        ) -> NSDragOperation {
            crate::dropping::operation(info)
        }

        /// A file dropped on the grid (`dropping.rs`): a document opens in its own window.
        #[unsafe(method(performDragOperation:))]
        fn perform_drag_operation(
            &self,
            info: &ProtocolObject<dyn NSDraggingInfo>,
        ) -> bool {
            crate::dropping::perform(info, grind_core::DocumentKind::Spreadsheet, |_| {}, self.mtm())
        }

        #[unsafe(method(isOpaque))]
        fn is_opaque(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            let pane = self.ivars();
            let palette = palette();
            let trace = pane.trace_marks();
            let look = Look {
                palette: &palette,
                metrics: &pane.text,
                hairline: hairline(self),
                overlays: pane.overlays.get(),
                formulas: pane.formulas.get(),
                trace: &trace,
            };
            // The dirty rectangle in the sheet's own coordinates: the view keeps a margin the
            // header bands float over.
            let view = rect(dirty).offset(-HEADER_W, -HEADER_H);
            // The filter's buttons sit in their heading cells; the charts float over everything —
            // in the frozen pieces too.
            let filter = pane.app.filter(pane.sheet.get()).ok().flatten();
            let offered = pane.offered();
            let over = |view: &Rect| -> Vec<Op> {
                let list = offered.map_or_default(|at| {
                    crate::sheet::filter::list_ops(&pane.grid.borrow(), at, view, &palette)
                });
                let buttons = filter.as_ref().map_or_default(|filter| {
                    crate::sheet::filter::ops(filter, &pane.grid.borrow(), view, &palette)
                });
                let charts = crate::sheet::chart::charts(
                    &pane.app,
                    pane.sheet.get(),
                    view,
                    &palette,
                    &pane.text,
                    crate::sheet::chart::Held {
                        selected: pane.chart_now(),
                        grab: pane.chart_grab.get(),
                    },
                );
                buttons.into_iter().chain(charts).chain(list).collect()
            };
            let ops: Vec<Op> = paint::cells(
                &pane.app,
                pane.sheet.get(),
                &pane.grid.borrow(),
                view,
                pane.selection.get(),
                &look,
            )
            .into_iter()
            .chain(pane.flash().into_iter().flat_map(|(footprint, strength)| {
                paint::flash(
                    &pane.grid.borrow(),
                    &view,
                    footprint,
                    strength,
                    palette.accent,
                )
            }))
            .chain(over(&view))
            // The cells a formula being typed is pointing at, over everything.
            .chain(pane.pointed().into_iter().flat_map(|pointed| {
                paint::selection_outline(
                    &pane.grid.borrow(),
                    &view,
                    pointed,
                    crate::editor::POINTED,
                )
            }))
            .map(|op| op.shifted(HEADER_W, HEADER_H))
            // The frozen rows and columns over the rest, where the window's top left is now —
            // `paint::frozen` places them in a frame whose origin that is.
            .chain({
                let visible = rect(self.visibleRect());
                paint::frozen(
                    &pane.app,
                    pane.sheet.get(),
                    &pane.grid.borrow(),
                    (visible.w - HEADER_W, visible.h - HEADER_H),
                    (visible.x, visible.y),
                    pane.selection.get(),
                    &look,
                    &over,
                )
                .into_iter()
                .map(move |op| op.shifted(visible.x, visible.y))
            })
            .collect();
            draw(&ops, pane);
        }

        /// A key goes to the text system, which answers with a selector (handled below) or text
        /// (which starts an edit). Two of Excel for Mac's keys are read here first: ⌃U, which edits
        /// the active cell and is bound to nothing in the standard bindings, and ⌥↓, which opens
        /// its list and there means the end of a paragraph.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            crate::drive::hear("keyDown:");
            let modifiers = event.modifierFlags();
            let keys = (event.charactersIgnoringModifiers()).map_or_default(|keys| keys.to_string());
            if modifiers.contains(NSEventModifierFlags::Control) && keys == "u" {
                self.ivars().begin_edit(Seed::Cell);
                return;
            }
            let plain_option = modifiers.contains(NSEventModifierFlags::Option)
                && !modifiers.intersects(NSEventModifierFlags::Shift | NSEventModifierFlags::Command);
            if plain_option && keys == crate::menu::DOWN {
                self.ivars()
                    .structure(crate::menu::Command::ChooseEntry, self.mtm());
                return;
            }
            self.interpretKeyEvents(&NSArray::from_slice(&[event]));
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command_by_selector(&self, selector: Sel) {
            let name = selector.name().to_str().unwrap_or_default();
            crate::drive::hear(name);
            // A selected chart has the keys it uses before the grid does.
            if self.chart_key(name) {
                return;
            }
            match keys::grid_action(name) {
                Some(action) => self.act(action),
                // A key with no meaning here is the platform's beep, as in every other view.
                None => NSBeep(),
            }
        }

        /// Text typed on the grid starts an edit, seeded with it — whatever an input method
        /// committed, which may be a word.
        #[unsafe(method(insertText:))]
        fn insert_text(&self, text: &AnyObject) {
            let typed = text
                .downcast_ref::<NSString>()
                .map(std::string::ToString::to_string)
                .or_else(|| {
                    text.downcast_ref::<NSAttributedString>()
                        .map(|text| text.string().to_string())
                })
                .unwrap_or_default();
            crate::drive::hear(format!("insertText:{typed:?}"));
            // Typing lets go of a selected chart and means what it always means.
            if self.ivars().chart_now().is_some() {
                self.ivars().select_chart(None);
                self.chart_changed();
            }
            // Space on a checkbox's cell ticks it, rather than starting an edit with a space.
            let pane = self.ivars();
            let selection = pane.selection.get();
            if typed == " "
                && selection.is_single()
                && pane
                    .app
                    .checkboxes(pane.sheet.get())
                    .is_ok_and(|b| b.iter().any(|(p, _)| *p == selection.active))
            {
                let _ = pane.app.toggle_checkbox(pane.sheet.get(), selection.active);
                return;
            }
            if let Some(seed) = state::typed(Mode::Ready, &typed) {
                self.ivars().begin_edit(seed);
            }
        }

        /// A click selects; a double-click opens the cell to amend it; a press on a chart picks
        /// it up to be dragged somewhere else.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if self.list_button(event) || self.filter_button(event) || self.grab_chart(event) || self.grab_fill(event) {
                return;
            }
            self.click(event, shifted(event));
            if event.clickCount() == 2 {
                self.ivars().begin_edit(Seed::Cell);
            } else if event.modifierFlags().contains(NSEventModifierFlags::Command)
                && !self.ivars().is_editing()
                && self.ivars().selection.get().is_single()
            {
                let at = self.ivars().selection.get().active;
                self.ivars().follow_link(at);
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

        /// Edit ▸ Copy, Cut, Paste and Delete — `clipboard.rs`.
        #[unsafe(method(copy:))]
        fn copy(&self, _sender: Option<&AnyObject>) {
            self.ivars().copy();
        }

        #[unsafe(method(cut:))]
        fn cut(&self, _sender: Option<&AnyObject>) {
            self.ivars().cut();
        }

        #[unsafe(method(paste:))]
        fn paste(&self, _sender: Option<&AnyObject>) {
            self.ivars().paste();
        }

        #[unsafe(method(delete:))]
        fn delete(&self, _sender: Option<&AnyObject>) {
            self.ivars().clear();
        }

        /// Edit ▸ Select All: everything the sheet uses, the view going home.
        #[unsafe(method(selectAll:))]
        fn select_all(&self, _sender: Option<&AnyObject>) {
            let pane = self.ivars();
            pane.select(grind_sheet::nav::all(&pane.app, pane.sheet.get(), pane.selection.get()));
        }

        /// Edit ▸ Find's four items, told apart by the sender's tag (`find_bar.rs`).
        #[unsafe(method(performFindPanelAction:))]
        fn perform_find_panel_action(&self, sender: Option<&AnyObject>) {
            let tag = sender
                .and_then(|sender| sender.downcast_ref::<NSMenuItem>())
                .map_or(0, objc2_app_kit::NSMenuItem::tag);
            self.ivars().find_panel_action(tag);
        }

        /// Edit ▸ Undo — the core's history, never AppKit's (architecture rule 2).
        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            self.ivars().step_back(true);
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            self.ivars().step_back(false);
        }

        #[unsafe(method(flashTick:))]
        fn flash_tick(&self, _timer: &NSTimer) {
            self.ivars().flash_tick();
        }

        /// Undo and Redo are grey when the core has nothing to take back or bring back.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let app = &self.ivars().app;
            match item.action().map(|action| action.name().to_str().unwrap_or_default().to_owned()) {
                Some(name) if name == "undo:" => {
                    name_history(item, tr!("Undo"), app.undo_name().as_deref());
                    app.can_undo()
                }
                Some(name) if name == "redo:" => {
                    name_history(item, tr!("Redo"), app.redo_name().as_deref());
                    app.can_redo()
                }
                Some(name) if name == "paste:" => Pane::can_paste(),
                _ => true,
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if !self.drag_chart(event) && !self.drag_fill(event) {
                self.click(event, true);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            if let Some(to) = self.ivars().filling.take() {
                self.ivars().fill_to(to);
            }
            self.drop_chart();
        }

        /// Over a chart the pointer says what a drag there does: the open hand on its body, a
        /// resize cursor on each of the selected one's handles.
        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let pane = self.ivars();
            let sheet = pane.sheet.get();
            let frames = crate::sheet::chart::frames(&pane.app, sheet);
            let at = |r: grind_core::Frame| {
                ns_rect(Rect::new(r.x + HEADER_W, r.y + HEADER_H, r.w, r.h))
            };
            let hand = NSCursor::openHandCursor();
            for frame in frames.iter().flatten() {
                self.addCursorRect_cursor(at(*frame), &hand);
            }
            if let Some(Some(frame)) = pane.chart_now().map(|index| frames.get(index).copied().flatten())
            {
                let reach = grind_core::Frame::HANDLE + 2.0 * grind_core::Frame::HANDLE_SLOP;
                for (grip, square) in grind_core::Frame::handles(&frame, reach) {
                    self.addCursorRect_cursor(at(square), &frame_cursor(grip));
                }
            }
        }

        /// A right-click, or a Control-click: the cells' context menu, from `menu.rs`'s table.
        /// A click outside the selection moves it there first, as every Mac grid does, so the
        /// menu acts on what was clicked.
        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.menu_for(event)
        }
    }
);

impl GridView {
    /// A click on the button beside the active cell: its list. Answers whether the click was on it.
    fn list_button(&self, event: &NSEvent) -> bool {
        let pane = self.ivars();
        let Some(at) = pane.offered() else {
            return false;
        };
        let (x, y) = self.sheet_point(event);
        let button = crate::sheet::filter::list_button(&pane.grid.borrow(), at);
        let hit = x >= button.x && x < button.right() && y >= button.y && y < button.bottom();
        hit && self.offer_list()
    }

    /// The entries the active cell's list offers as a menu under the cell, the one it holds ticked.
    /// `false` when it has no list.
    pub fn offer_list(&self) -> bool {
        let pane = self.ivars();
        let Some(at) = pane.offered() else {
            return false;
        };
        let sheet = pane.sheet.get();
        let choices = grind_sheet::validation::choices(&pane.app, sheet, at);
        let now = pane.app.input_text(sheet, at).unwrap_or_default();
        let mtm = self.mtm();
        let target: Retained<EntryChoice> = {
            let this = EntryChoice::alloc(mtm).set_ivars(Entries {
                pane: pane.me.clone(),
                sheet,
                at,
                inputs: choices.iter().map(|choice| choice.input.clone()).collect(),
            });
            // SAFETY: `init` is `NSObject`'s designated initialiser.
            unsafe { msg_send![super(this), init] }
        };
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        for (index, choice) in choices.iter().enumerate() {
            // SAFETY: an item made with its title, the target's own action and no key.
            let row = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(&choice.shown),
                    Some(sel!(entryChose:)),
                    &NSString::from_str(""),
                )
            };
            // SAFETY: the target outlives the menu, which is shown and closed within this call.
            unsafe { row.setTarget(Some(&target)) };
            row.setTag(index as isize);
            if choice.input == now {
                row.setState(NSControlStateValueOn);
            }
            menu.addItem(&row);
        }
        let cell = self.cell_frame(at);
        let below = NSPoint::new(cell.origin.x, cell.origin.y + cell.size.height);
        menu.popUpMenuPositioningItem_atLocation_inView(None, below, Some(self));
        true
    }

    /// Where the cell at `at` is drawn in this view.
    fn cell_frame(&self, at: grind_sheet::Pos) -> NSRect {
        let grid = self.ivars().grid.borrow();
        let cell = grid.cell(at.row, at.col);
        let scroll = rect(self.visibleRect());
        let (x, y) = grid.frozen_at((cell.x, cell.y), (scroll.x, scroll.y));
        NSRect::new(
            NSPoint::new(x + HEADER_W, y + HEADER_H),
            NSSize::new(cell.w, cell.h),
        )
    }

    /// A calendar under the active cell, on its date or on today.
    pub fn pick_date(&self) {
        let pane = self.ivars();
        let (sheet, at) = (pane.sheet.get(), pane.selection.get().active);
        let day = grind_sheet::calendar::opens_on(&pane.app, sheet, at);
        let under = self.cell_frame(at);
        let opened = crate::date_popover::open(pane.me.clone(), sheet, at, day, self, under);
        *pane.date_popover.borrow_mut() = Some(opened);
    }

    /// A click on one of the filter's buttons opens the field's list under it
    /// (`filter_popover.rs`). Answers whether the click was on a button.
    fn filter_button(&self, event: &NSEvent) -> bool {
        let pane = self.ivars();
        let sheet = pane.sheet.get();
        let Some(filter) = pane.app.filter(sheet).ok().flatten() else {
            return false;
        };
        let at = located(self, event);
        let (x, y) = self.sheet_point(event);
        let grid = pane.grid.borrow().clone();
        let Some(field) = crate::sheet::filter::button_at(&filter, &grid, x, y) else {
            return false;
        };
        let Ok(Some(picker)) = pane.app.filter_list(sheet, field) else {
            return true;
        };
        let under = crate::sheet::filter::buttons(&filter, &grid)
            .into_iter()
            .find(|(at, _)| *at == field)
            .map_or(NSRect::new(at, NSSize::new(1.0, 1.0)), |(_, button)| {
                let scroll = rect(self.visibleRect());
                let (x, y) = grid.frozen_at((button.x, button.y), (scroll.x, scroll.y));
                NSRect::new(
                    NSPoint::new(x + HEADER_W, y + HEADER_H),
                    NSSize::new(button.w, button.h),
                )
            });
        let opened = crate::filter_popover::open(pane.me.clone(), sheet, picker, self, under);
        *pane.filter_popover.borrow_mut() = Some(opened);
        true
    }

    /// A right-click on a chart: its own menu — its title, its kind, its legend, and taking it
    /// away — each one `App::edit_chart` or `App::remove_chart`, one undo step.
    /// It selects the chart first, so what the menu acts on is the chart that is outlined.
    fn chart_menu(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
        let pane = self.ivars();
        let sheet = pane.sheet.get();
        let at = located(self, event);
        let (index, _) = crate::sheet::chart::hit(
            &pane.app,
            sheet,
            pane.chart_now(),
            at.x - HEADER_W,
            at.y - HEADER_H,
        )?;
        pane.select_chart(Some(index));
        self.chart_changed();
        self.chart_menu_for(index)
    }

    fn chart_menu_for(&self, index: usize) -> Option<Retained<NSMenu>> {
        let pane = self.ivars();
        let sheet = pane.sheet.get();
        let chart = pane.app.charts(sheet).ok()?.get(index)?.clone();
        let mtm = self.mtm();
        let target: Retained<ChartChoice> = {
            let this = ChartChoice::alloc(mtm).set_ivars((pane.me.clone(), index));
            // SAFETY: `init` is `NSObject`'s designated initialiser.
            unsafe { msg_send![super(this), init] }
        };
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        let item = |title: &str, tag: isize, on: bool| {
            // SAFETY: an item made with its title, the target's own action and no key.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(sel!(chartChose:)),
                    &NSString::from_str(""),
                )
            };
            // SAFETY: an item holds its target weakly, so it holds it as its represented object
            // too — strongly, for exactly as long as the menu lives.
            unsafe {
                item.setTarget(Some(&target));
                item.setRepresentedObject(Some(&target));
            }
            item.setTag(tag);
            if on {
                item.setState(NSControlStateValueOn);
            }
            menu.addItem(&item);
        };
        item(tr!("Title…"), CHART_TITLE, false);
        item(tr!("Change…"), CHART_WORDS, false);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        for (offset, kind) in ChartKind::ALL.into_iter().enumerate() {
            let title = said(&format!("{} Chart", kind.name())).to_owned();
            item(&title, CHART_KIND + offset as isize, chart.kind == kind);
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        for (offset, (title, legend)) in CHART_LEGENDS.iter().enumerate() {
            item(
                title,
                CHART_LEGEND + offset as isize,
                chart.legend == *legend,
            );
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        item(tr!("Export Chart…"), CHART_EXPORT, false);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        item(tr!("Delete Chart"), CHART_DELETE, false);
        // The key that does the same to a selected chart, shown beside it as every Mac menu
        // shows one: ⌫, with no modifier.
        if let Some(delete) = menu.itemWithTag(CHART_DELETE) {
            delete.setKeyEquivalent(&NSString::from_str("\u{8}"));
            delete.setKeyEquivalentModifierMask(NSEventModifierFlags::empty());
        }
        Some(menu)
    }

    /// A press on a chart (`doc/chart-handling.md`): it is selected and picked up — its body to
    /// move it, a handle of the selected one to resize it. A double click on one changes it.
    /// Answers whether there was a chart there; a press anywhere else lets go of one.
    fn grab_chart(&self, event: &NSEvent) -> bool {
        let pane = self.ivars();
        let sheet = pane.sheet.get();
        let at = located(self, event);
        let (x, y) = (at.x - HEADER_W, at.y - HEADER_H);
        let Some((index, grip)) =
            crate::sheet::chart::hit(&pane.app, sheet, pane.chart_now(), x, y)
        else {
            if pane.chart_now().is_some() {
                pane.select_chart(None);
                self.chart_changed();
            }
            return false;
        };
        pane.select_chart(Some(index));
        if event.clickCount() == 2 {
            self.change_chart(index);
            return true;
        }
        pane.chart_grab.set(crate::sheet::chart::Grab::new(
            &pane.app, sheet, index, grip, x, y,
        ));
        self.chart_changed();
        true
    }

    /// The chart being dragged drawn where the pointer has it; nothing written yet. ⇧ on a
    /// corner keeps its proportions.
    fn drag_chart(&self, event: &NSEvent) -> bool {
        let pane = self.ivars();
        let Some(mut grab) = pane.chart_grab.get() else {
            return false;
        };
        let at = located(self, event);
        let keep = event.modifierFlags().contains(NSEventModifierFlags::Shift);
        grab.follow(at.x - HEADER_W, at.y - HEADER_H, keep);
        pane.chart_grab.set(Some(grab));
        self.setNeedsDisplay(true);
        true
    }

    /// The button up over a held chart: a press that barely moved only selected it; any other
    /// writes its new frame once, one undo step.
    fn drop_chart(&self) {
        let pane = self.ivars();
        let Some(grab) = pane.chart_grab.take() else {
            return;
        };
        if !grab.is_click() {
            self.write_chart(grab.index, grab.now);
        }
        self.chart_changed();
    }

    /// A chart's frame, in the sheet's points, written back — one `App::reshape_chart`.
    fn write_chart(&self, index: usize, frame: grind_core::Frame) {
        let pane = self.ivars();
        let [x, y, w, h] = crate::sheet::chart::lengths(frame);
        if let Err(error) = pane
            .app
            .reshape_chart(pane.sheet.get(), index, &x, &y, &w, &h)
        {
            pane.say(Some((&error.to_string(), None)));
        }
    }

    /// The selection of a chart changed: drawn again, and the cursor rects placed again, since
    /// a selected chart's handles have cursors of their own.
    fn chart_changed(&self) {
        self.setNeedsDisplay(true);
        if let Some(window) = self.window() {
            window.invalidateCursorRectsForView(self);
        }
    }

    /// A selector while a chart is selected (`sheet::chart::key`): ⌫ deletes it, Escape lets go,
    /// the arrows nudge it (⇧ for a large step), Return opens its menu. Any other lets go of it and
    /// means what it always means — `false`.
    fn chart_key(&self, selector: &str) -> bool {
        use crate::sheet::chart::KeyAction;
        use grind_sheet::chart_frame::Key;
        let pane = self.ivars();
        let Some(index) = pane.chart_now() else {
            return false;
        };
        match crate::sheet::chart::key(selector) {
            None => {
                pane.select_chart(None);
                self.chart_changed();
                false
            }
            Some(KeyAction::Change) => {
                self.change_chart(index);
                true
            }
            Some(KeyAction::Key(Key::Delete)) => {
                pane.select_chart(None);
                match pane.app.remove_chart(pane.sheet.get(), index) {
                    Ok(()) => {
                        let said = grind_sheet::chart_frame::deleted_sentence("⌘Z");
                        pane.say(Some((&said, None)));
                    }
                    Err(error) => pane.say(Some((&error.to_string(), None))),
                }
                self.chart_changed();
                true
            }
            Some(KeyAction::Key(Key::Deselect)) => {
                pane.select_chart(None);
                self.chart_changed();
                true
            }
            Some(KeyAction::Key(Key::Nudge(dx, dy))) => {
                let frames = crate::sheet::chart::frames(&pane.app, pane.sheet.get());
                if let Some(Some(mut frame)) = frames.get(index).copied() {
                    frame.x += dx;
                    frame.y += dy;
                    self.write_chart(index, frame);
                }
                self.chart_changed();
                true
            }
        }
    }

    /// Return on a selected chart, or a double click on one: its own menu, under its top-left
    /// corner — the title, the kinds, the legends and Delete.
    fn change_chart(&self, index: usize) {
        let pane = self.ivars();
        let Some(Some(frame)) = crate::sheet::chart::frames(&pane.app, pane.sheet.get())
            .get(index)
            .copied()
        else {
            return;
        };
        let Some(menu) = self.chart_menu_for(index) else {
            return;
        };
        let at = NSPoint::new(frame.x + HEADER_W, frame.y + HEADER_H);
        menu.popUpMenuPositioningItem_atLocation_inView(None, at, Some(self));
    }

    /// A chart's own menu over a chart, and the cells' otherwise.
    fn menu_for(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
        if let Some(menu) = self.chart_menu(event) {
            return Some(menu);
        }
        let cell = self.context(event);
        let menu = crate::app::context_menu(&crate::menu::GRID_CONTEXT, self.mtm());
        // Over a misspelt word the menu leads with what it might have been, as on the page.
        crate::spelling::lead_grid_menu(self.ivars(), &menu, cell, self.mtm());
        Some(menu)
    }

    /// Move the selection to the clicked cell unless it is already inside it, and answer which
    /// cell was clicked.
    fn context(&self, event: &NSEvent) -> grind_sheet::Pos {
        let pane = self.ivars();
        let (x, y) = self.sheet_point(event);
        let clicked = select::click(&pane.grid.borrow(), Selection::default(), x, y, false);
        let selection = pane.selection.get();
        let wanted = selection.or_clicked(clicked);
        if wanted != selection {
            pane.select(wanted);
        }
        clicked.active
    }

    fn act(&self, action: keys::GridAction) {
        let pane = self.ivars();
        let visible = rect(self.visibleRect());
        let grid = pane.grid.borrow();
        let page = select::page(&grid, visible.y, visible.h - HEADER_H);
        // The Delete keys empty the selection; every other action moves it.
        if action == keys::GridAction::Clear {
            drop(grid);
            pane.clear();
            return;
        }
        let next = select::apply(
            &pane.app,
            pane.sheet.get(),
            &grid,
            pane.selection.get(),
            action,
            page,
        );
        drop(grid);
        pane.select(next);
    }

    /// Where an event is on the sheet, the frozen tracks taken into account
    /// (`Grid::unfrozen`).
    fn sheet_point(&self, event: &NSEvent) -> (f64, f64) {
        let at = located(self, event);
        let visible = rect(self.visibleRect());
        self.ivars()
            .grid
            .borrow()
            .unfrozen((at.x - HEADER_W, at.y - HEADER_H), (visible.x, visible.y))
    }

    /// A press on the fill handle: held to be dragged, or on a double-click filled down as far
    /// as the column beside it goes. Answers whether it was on the handle.
    fn grab_fill(&self, event: &NSEvent) -> bool {
        let pane = self.ivars();
        if pane.is_editing() {
            return false;
        }
        let (x, y) = self.sheet_point(event);
        let selection = pane.selection.get();
        if !paint::on_fill_handle(&pane.grid.borrow(), selection, x, y) {
            return false;
        }
        if event.clickCount() >= 2 {
            pane.filling.set(None);
            pane.fill_down_beside();
        } else {
            pane.filling.set(Some(selection.rect().1));
        }
        true
    }

    /// A drag of the fill handle under way: the banner says where it would fill to.
    fn drag_fill(&self, event: &NSEvent) -> bool {
        let pane = self.ivars();
        let Some(was) = pane.filling.get() else {
            return false;
        };
        let (x, y) = self.sheet_point(event);
        let to = select::click(&pane.grid.borrow(), Selection::default(), x, y, false).active;
        if to != was {
            pane.filling.set(Some(to));
            pane.say(Some((
                &tr!("Fill to {cell}", cell = grind_sheet::a1::format(None, to)),
                None,
            )));
        }
        true
    }

    fn click(&self, event: &NSEvent, extend: bool) {
        let pane = self.ivars();
        let (x, y) = self.sheet_point(event);
        // A plain click on a checkbox's box ticks it — the linked cell's value — and selects it.
        if !extend
            && !pane.is_editing()
            && let Some(cell) =
                select::checkbox_click(&pane.app, pane.sheet.get(), &pane.grid.borrow(), x, y)
        {
            pane.select(Selection::at(cell));
            let _ = pane.app.toggle_checkbox(pane.sheet.get(), cell);
            return;
        }
        let next = select::click(&pane.grid.borrow(), pane.selection.get(), x, y, extend);
        // While a cell is being edited a click points at a cell or commits the edit first.
        if pane.is_editing() && !pane.click_while_editing(next, extend) {
            return;
        }
        pane.select(next);
    }
}

// SAFETY: `NSView` is the real superclass and each `#[unsafe(method)]` below has the Rust types of
// its selector's Objective-C signature.
define_class!(
    /// The column letters, over the grid's top margin. A click selects the column; one
    /// on a column's right edge picks it up to be dragged wider or narrower, and a double-click
    /// there fits it to what it holds.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindColumnHeader"]
    #[ivars = Rc<Pane>]
    pub struct ColumnHeader;

    impl ColumnHeader {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            let pane = self.ivars();
            let dirty = rect(dirty);
            let palette = palette();
            let look = Look {
                palette: &palette,
                metrics: &pane.text,
                hairline: hairline(self),
                overlays: pane.overlays.get(),
                formulas: pane.formulas.get(),
                trace: &[],
            };
            let grid = pane.grid.borrow();
            let mut ops = paint::column_header(&grid, dirty.x, dirty.w, pane.selection.get(), &look);
            // The frozen columns' letters stay where the frozen columns are drawn.
            let (frozen_w, _) = grid.frozen_size();
            if frozen_w > 0.0 {
                let (x, _) = pane.scrolled();
                let band = Rect::new(x, 0.0, frozen_w, HEADER_H);
                for op in paint::column_header(&grid, 0.0, frozen_w, pane.selection.get(), &look) {
                    ops.extend(op.placed(x, 0.0, &band));
                }
            }
            drop(grid);
            draw(&ops, pane);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let at = located(self, event).x;
            if !self.ivars().grab_edge(Axis::Columns, at, event.clickCount()) {
                self.click(event, shifted(event));
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if !self.ivars().drag_edge(located(self, event).x) {
                self.click(event, true);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.ivars().drop_edge(located(self, event).x);
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.context(event);
            Some(crate::app::context_menu(
                &crate::menu::COLUMN_CONTEXT,
                self.mtm(),
            ))
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let cursor = NSCursor::columnResizeCursor();
            for strip in self.ivars().edge_strips(Axis::Columns, rect(self.visibleRect())) {
                self.addCursorRect_cursor(ns_rect(strip), &cursor);
            }
        }
    }
);

impl ColumnHeader {
    fn click(&self, event: &NSEvent, extend: bool) {
        let pane = self.ivars();
        let at = located(self, event);
        let grid = pane.grid.borrow();
        let (x, _) = grid.unfrozen((at.x, 0.0), pane.scrolled());
        let next = select::column_click(&grid, pane.selection.get(), x, extend);
        drop(grid);
        pane.select(next);
    }

    /// Move the selection to the column under a right click unless it is one of those selected.
    fn context(&self, event: &NSEvent) {
        let pane = self.ivars();
        let at = located(self, event);
        let grid = pane.grid.borrow();
        let (x, _) = grid.unfrozen((at.x, 0.0), pane.scrolled());
        let selection = pane.selection.get();
        let next = selection.or_clicked(select::column_click(&grid, selection, x, false));
        drop(grid);
        pane.select(next);
    }
}

// SAFETY: `NSView` is the real superclass and each `#[unsafe(method)]` below has the Rust types of
// its selector's Objective-C signature.
define_class!(
    /// The row numbers, over the grid's left margin. A click selects the row; one on a
    /// row's bottom edge picks it up to be dragged, and a double-click there gives the row back
    /// to its content.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindRowHeader"]
    #[ivars = Rc<Pane>]
    pub struct RowHeader;

    impl RowHeader {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            let pane = self.ivars();
            let dirty = rect(dirty);
            let palette = palette();
            let look = Look {
                palette: &palette,
                metrics: &pane.text,
                hairline: hairline(self),
                overlays: pane.overlays.get(),
                formulas: pane.formulas.get(),
                trace: &[],
            };
            let grid = pane.grid.borrow();
            let mut ops = paint::row_header(&grid, dirty.y, dirty.h, pane.selection.get(), &look);
            let (_, frozen_h) = grid.frozen_size();
            if frozen_h > 0.0 {
                let (_, y) = pane.scrolled();
                let band = Rect::new(0.0, y, HEADER_W, frozen_h);
                for op in paint::row_header(&grid, 0.0, frozen_h, pane.selection.get(), &look) {
                    ops.extend(op.placed(0.0, y, &band));
                }
            }
            drop(grid);
            draw(&ops, pane);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let at = located(self, event).y;
            if !self.ivars().grab_edge(Axis::Rows, at, event.clickCount()) {
                self.click(event, shifted(event));
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if !self.ivars().drag_edge(located(self, event).y) {
                self.click(event, true);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.ivars().drop_edge(located(self, event).y);
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.context(event);
            Some(crate::app::context_menu(
                &crate::menu::ROW_CONTEXT,
                self.mtm(),
            ))
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let cursor = NSCursor::rowResizeCursor();
            for strip in self.ivars().edge_strips(Axis::Rows, rect(self.visibleRect())) {
                self.addCursorRect_cursor(ns_rect(strip), &cursor);
            }
        }
    }
);

impl RowHeader {
    fn click(&self, event: &NSEvent, extend: bool) {
        let pane = self.ivars();
        let at = located(self, event);
        let grid = pane.grid.borrow();
        let (_, y) = grid.unfrozen((0.0, at.y), pane.scrolled());
        let next = select::row_click(&grid, pane.selection.get(), y, extend);
        drop(grid);
        pane.select(next);
    }

    /// Move the selection to the row under a right click unless it is one of those selected.
    fn context(&self, event: &NSEvent) {
        let pane = self.ivars();
        let at = located(self, event);
        let grid = pane.grid.borrow();
        let (_, y) = grid.unfrozen((0.0, at.y), pane.scrolled());
        let selection = pane.selection.get();
        let next = selection.or_clicked(select::row_click(&grid, selection, y, false));
        drop(grid);
        pane.select(next);
    }
}

// SAFETY: `NSView` is the real superclass and each `#[unsafe(method)]` below has the Rust types of
// its selector's Objective-C signature.
define_class!(
    /// Where the two bands meet, over both, so neither's labels show through it.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindCorner"]
    #[ivars = Rc<Pane>]
    pub struct Corner;

    impl Corner {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let palette = palette();
            let line = hairline(self);
            let ops = [
                Op::Fill {
                    rect: Rect::new(0.0, 0.0, HEADER_W, HEADER_H),
                    color: palette.header,
                },
                Op::Fill {
                    rect: Rect::new(0.0, HEADER_H - line, HEADER_W, line),
                    color: palette.grid,
                },
                Op::Fill {
                    rect: Rect::new(HEADER_W - line, 0.0, line, HEADER_H),
                    color: palette.grid,
                },
            ];
            draw(&ops, self.ivars());
        }
    }
);

// SAFETY: `NSObject` is the real superclass and each `#[unsafe(method)]` below has the Rust types
// of its selector's Objective-C signature.
define_class!(
    /// Told when the grid scrolls: the frozen rows and columns are drawn where the window's top
    /// left is (`paint::frozen`), and a scroll moves what is already drawn, so with a freeze the
    /// views are drawn again.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindScrollWatch"]
    #[ivars = RcWeak<Pane>]
    pub struct ScrollWatch;

    impl ScrollWatch {
        #[unsafe(method(scrolled:))]
        fn scrolled(&self, _note: &AnyObject) {
            let Some(pane) = self.ivars().upgrade() else {
                return;
            };
            pane.fit_bands();
            pane.maybe_offer_freeze_header();
            if pane.grid.borrow().frozen == (0, 0) {
                return;
            }
            for view in pane.views.borrow().iter().filter_map(Weak::load) {
                view.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(magnified:))]
        fn magnified(&self, _note: &AnyObject) {
            if let Some(pane) = self.ivars().upgrade() {
                pane.fit_bands();
            }
        }
    }
);

fn frame(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

/// The spreadsheet's scroll view, with the grid in it and the bands over it. The views
/// hold `pane` between them, and the scroll view holds the views.
pub fn sheet_view(pane: &Rc<Pane>, size: NSSize, mtm: MainThreadMarker) -> Retained<NSScrollView> {
    let scroll = NSScrollView::initWithFrame(
        NSScrollView::alloc(mtm),
        frame(0.0, 0.0, size.width, size.height),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(true);
    // A pinch, and View ▸ Zoom's three items (`zoom.rs`).
    scroll.setAllowsMagnification(true);
    scroll.setMinMagnification(crate::zoom::STOPS[0]);
    scroll.setMaxMagnification(crate::zoom::STOPS[crate::zoom::STOPS.len() - 1]);
    scroll.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );

    let (w, h) = pane.grid.borrow().size();
    let grid: Retained<GridView> = {
        let this = GridView::alloc(mtm).set_ivars(pane.clone());
        // SAFETY: `initWithFrame:` is `NSView`'s designated initialiser.
        unsafe {
            msg_send![super(this), initWithFrame: frame(0.0, 0.0, HEADER_W + w, HEADER_H + h)]
        }
    };
    crate::dropping::accept(&grid);
    let columns: Retained<ColumnHeader> = {
        let this = ColumnHeader::alloc(mtm).set_ivars(pane.clone());
        // SAFETY: as above.
        unsafe { msg_send![super(this), initWithFrame: frame(HEADER_W, 0.0, w, HEADER_H)] }
    };
    let rows: Retained<RowHeader> = {
        let this = RowHeader::alloc(mtm).set_ivars(pane.clone());
        // SAFETY: as above.
        unsafe { msg_send![super(this), initWithFrame: frame(0.0, HEADER_H, HEADER_W, h)] }
    };
    let corner: Retained<Corner> = {
        let this = Corner::alloc(mtm).set_ivars(pane.clone());
        // SAFETY: as above.
        unsafe { msg_send![super(this), initWithFrame: frame(0.0, 0.0, HEADER_W, HEADER_H)] }
    };

    scroll.setDocumentView(Some(&grid));
    // The column band never moves down with the cells, and the row band never moves across.
    scroll.addSubview(&columns);
    scroll.addSubview(&rows);
    // The corner moves with neither: it is the scroll view's own, over its content's top left,
    // added last so it is over both bands. A scroll view need not be flipped, so where its top is
    // — and which margin stretches as it grows — is asked rather than assumed.
    scroll.addSubview(&corner);

    *pane.views.borrow_mut() = vec![
        Weak::from_retained(&grid.clone().into_super()),
        Weak::from_retained(&columns.clone().into_super()),
        Weak::from_retained(&rows.clone().into_super()),
    ];
    // A scroll is a bounds change of the clip view, which says so only when asked to.
    let clip = scroll.contentView();
    clip.setPostsBoundsChangedNotifications(true);
    clip.setPostsFrameChangedNotifications(true);
    let watch: Retained<ScrollWatch> = {
        let this = ScrollWatch::alloc(mtm).set_ivars(Rc::downgrade(pane));
        // SAFETY: `init` is `NSObject`'s designated initialiser.
        unsafe { msg_send![super(this), init] }
    };
    // SAFETY: `scrolled:` is the watcher's own method taking the notification; the pane keeps the
    // watcher alive as long as the clip view it watches.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &watch,
            sel!(scrolled:),
            Some(NSViewBoundsDidChangeNotification),
            Some(&clip),
        );
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &watch,
            sel!(scrolled:),
            Some(NSViewFrameDidChangeNotification),
            Some(&clip),
        );
    }
    let watch_magnify = watch.clone();
    pane.kept.borrow_mut().push(watch.into_super());
    *pane.grid_view.borrow_mut() = Some(Weak::from_retained(&grid));
    *pane.bands.borrow_mut() = Some((Weak::from_retained(&columns), Weak::from_retained(&rows)));
    *pane.corner.borrow_mut() = Some(Weak::from_retained(&corner));
    // A pinch ends here, and the View menu's zoom announces the same (`zoom::announce`).
    // SAFETY: as for `scrolled:` above.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
            &watch_magnify,
            sel!(magnified:),
            Some(NSScrollViewDidEndLiveMagnifyNotification),
            Some(&scroll),
        );
    }
    pane.kept.borrow_mut().push(watch_magnify.into_super());
    pane.fit_bands();
    scroll
}

impl crate::watch::Watched for Pane {
    fn document_changed(&self) {
        self.changed();
        if let Some(pane) = self.me.upgrade() {
            crate::recalculating::soon(&pane);
        }
    }
}
