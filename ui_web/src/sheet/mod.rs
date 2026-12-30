// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The spreadsheet half of the browser shell. **The DOM is a renderer**, not the document: no
//! `contenteditable`; every visible cell is rebuilt from [`App::get_viewport`] each repaint and
//! thrown away. The one editable element is the formula bar's `<input>`, whose text is not a cell
//! until [`App::enter`] says so. Hit-testing is the DOM's: every cell carries
//! `data-row`/`data-col`, read back off a click's target.

mod assist;
mod bars;
mod chart;
mod grab;
pub mod keymap;
mod layout;
pub(crate) mod recalculating;
mod touch;

use grind_core::color::{self, Rgb};
use grind_core::{tr, tr_n};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use grind_core::utf16;
use grind_sheet::calendar;
use grind_sheet::filter::{Picker, Ticked};
use grind_sheet::find::{self, Search, Towards};
use grind_sheet::format::{self, Preset, Toggle};
use grind_sheet::formula::{display, lex};
use grind_sheet::look::{self, Align, VAlign};
use grind_sheet::nav::{self, Selection};
use grind_sheet::numfmt::{self, Kind};
use grind_sheet::place::Headings;
use grind_sheet::style::{CellStyle, EDGES};
use grind_sheet::{
    App, BarChoice, CellValue, ChartKind, Filter, Form, Pos, RecalcMode, a1, csv, validation,
};
use wasm_bindgen::prelude::*;
use web_sys::{
    Document, Element, Event, HtmlButtonElement, HtmlElement, HtmlInputElement, KeyboardEvent,
    MouseEvent, PointerEvent, WheelEvent,
};

use crate::command::{self, Entry};
use crate::menu::{self, Row, Section};
use crate::{element, js, listen, request_frame, set_pressed, set_select, set_swatch};
use keymap::{Action, Chord, Dir, Motion};
use layout::{PX_PER_MM, Tracks};

use grind_sheet::{MAX_COLS, MAX_ROWS};

/// Hand the page the cell size the viewport arithmetic assumes. The stylesheet declares the same
/// numbers so the empty page has a shape before the module loads, and this overwrites them, so the
/// two cannot disagree.
fn declare_cell_size(document: &Document) -> Result<(), JsValue> {
    let Some(root) = document
        .document_element()
        .and_then(|e| e.dyn_into::<HtmlElement>().ok())
    else {
        return Ok(());
    };
    let style = root.style();
    style.set_property("--cell-w", &format!("{}px", layout::CELL.cell_w))?;
    style.set_property("--cell-h", &format!("{}px", layout::CELL.cell_h))
}

/// What a press in the grid began selecting. A drag along a header band that dips into the cells
/// still selects whole columns, or whole rows.
#[derive(Clone, Copy, Debug)]
enum Drag {
    Cells,
    Cols,
    Rows,
}

/// A column being sized: which, where the pointer was and how wide the column was, the `<col>`
/// element that draws it (its index in the colgroup), and the width the pointer has made it.
#[derive(Clone, Copy, Debug)]
struct Sizing {
    col: u32,
    from: f64,
    width: f64,
    index: u32,
    now: f64,
}

/// The id of a cell's element.
fn cell_id(pos: Pos) -> String {
    format!("cell-{}", grind_sheet::a1::format(None, pos))
}

/// How near a header's right edge a press is taken as grabbing it, in CSS pixels.
const EDGE_GRAB: f64 = 5.0;

/// The elements this pane writes to; no document state. The shared chrome — toolbar, file input,
/// the document's name — is [`crate::Shell`]'s, the same whichever document is open.
struct Dom {
    document: Document,
    /// The scrolling box.
    surface: HtmlElement,
    /// The table in it, which holds the keyboard: what a screen reader reads as the grid.
    grid: HtmlElement,
    /// The `<colgroup>`: where a document's own column widths land.
    cols: Element,
    head: Element,
    body: Element,
    /// An `<input>`, not a label — typing an address in it goes there.
    address: HtmlInputElement,
    formula: HtmlInputElement,
    /// The assist band under the formula bar — autocomplete offers or a signature hint
    /// (`assist.rs`).
    assist: HtmlElement,
    /// The same for a screen reader, in fewer words.
    assist_said: HtmlElement,
    tabs: HtmlElement,
    /// The layer charts float in, over the cells they sit above.
    charts: HtmlElement,
    message: HtmlElement,
    /// *Undo* beside a message that says a destructive edit (`App::undo_offer`).
    message_undo: HtmlElement,
    /// *Freeze Row 1* beside a message offering to keep a heading row in view.
    message_freeze: HtmlElement,
    message_reread: HtmlElement,
    error_cause: HtmlElement,
    summary: HtmlElement,
    /// `grind_sheet::locale::badge` — which sign is this document's decimal one.
    numbers: HtmlElement,
    /// The autofilter's dropdown: one popover, reused for every field
    /// and moved under whichever button opened it — the same technique `swatch.rs` uses.
    filter_menu: HtmlElement,
    /// What the active cell's list offers, a button an entry.
    list_menu: HtmlElement,
    date_menu: HtmlElement,
    date_input: HtmlInputElement,
    date_set: HtmlElement,
    filter_search: HtmlInputElement,
    filter_list: Element,
    /// How many values there was no room for.
    filter_more: HtmlElement,
    /// *Add to what is shown*, and the row it is in.
    filter_add: HtmlInputElement,
    filter_add_row: HtmlElement,
    filter_all: HtmlInputElement,
    filter_clear: HtmlButtonElement,
    filter_apply: HtmlButtonElement,
}

impl Dom {
    /// Give the grid the keyboard; scrolling is this shell's own, never the browser's.
    fn focus_grid(&self) -> Result<(), JsValue> {
        let options = web_sys::FocusOptions::new();
        options.set_prevent_scroll(true);
        self.grid.focus_with_options(&options)
    }

    fn find(document: &Document) -> Result<Self, JsValue> {
        Ok(Dom {
            document: document.clone(),
            surface: element(document, "surface")?,
            grid: element(document, "grid")?,
            cols: element(document, "cols")?,
            head: element(document, "head-row")?,
            body: element(document, "body")?,
            address: element(document, "address")?,
            formula: element(document, "formula")?,
            assist: element(document, "assist")?,
            assist_said: element(document, "assist-said")?,
            tabs: element(document, "tabs")?,
            charts: element(document, "charts")?,
            message: element(document, "message")?,
            message_undo: element(document, "message-undo")?,
            message_freeze: element(document, "message-freeze")?,
            message_reread: element(document, "message-reread")?,
            error_cause: element(document, "error-cause")?,
            summary: element(document, "summary")?,
            numbers: element(document, "numbers")?,
            filter_menu: element(document, "filter-menu")?,
            list_menu: element(document, "list-menu")?,
            date_menu: element(document, "date-menu")?,
            date_input: element(document, "date-input")?,
            date_set: element(document, "date-set")?,
            filter_search: element(document, "filter-search")?,
            filter_list: element(document, "filter-list")?,
            filter_more: element(document, "filter-more")?,
            filter_add: element(document, "filter-add")?,
            filter_add_row: element(document, "filter-add-row")?,
            filter_all: element(document, "filter-select-all")?,
            filter_clear: element(document, "filter-clear")?,
            filter_apply: element(document, "filter-apply")?,
        })
    }
}

/// The grown rows, measured when there had been this many changes, on this sheet.
type Grown = ((u64, usize), Vec<(u32, f64)>);

pub struct Ui {
    pub app: Arc<App>,
    dom: Dom,
    /// Set by the observer, cleared by the repaint it asked for.
    pending: Arc<AtomicBool>,
    /// Counted by the observer: what [`Ui::grown`] is keyed on.
    changes: Arc<AtomicU64>,
    /// [`Ui::headings`], for a count of `changes` and a sheet.
    headings: Cell<Option<((u64, usize), Headings)>>,
    /// The rows a cell's content grows (`grind_sheet::autoheight`), for a count of `changes` and a
    /// sheet — measured once per change, not per frame.
    grown: RefCell<Option<Grown>>,
    // Everything below is *presentation*: which part of the document is on screen
    // and what the user has picked out. None of it is the document, which is why
    // the core neither knows nor keeps it.
    sheet: Cell<usize>,
    selection: Cell<Selection>,
    /// What the last undo or redo changed, and when by `Date.now()` ([`Ui::step_back`]).
    touched: Cell<Option<(grind_sheet::Footprint, f64)>>,
    /// The range *Copy formatting* took, whose look *Paste formatting* lays on the selection.
    format_source: Cell<Option<(usize, Pos, Pos)>>,
    /// The reference being pointed at while a formula is typed (point mode): where its text is in
    /// the formula bar, as bytes, and the cell it names.
    pointing: RefCell<Option<(std::ops::Range<usize>, Pos)>>,
    /// The cell *Trace dependencies* is on and how deep, kept while its cells are visited so the
    /// grid marks them, and asked of the core again at each render.
    trace: Cell<Option<(usize, Pos, usize)>>,
    scroll: Cell<Pos>,
    editing: Cell<bool>,
    /// The column a run of Tabs started in, which Enter returns to ([`nav::walk`]).
    tab_origin: Cell<Option<u32>>,
    /// What the held pointer is dragging out, if anything.
    dragging: Cell<Option<Drag>>,
    /// Where a drag of the fill handle has got to, while one is under way.
    filling: Cell<Option<Pos>>,
    /// The sheet whose tab the pointer went down on, until it comes up on another.
    tab_held: Cell<Option<usize>>,
    /// Whether the last press was a finger: a tap on the cell already selected edits it.
    touch: Cell<bool>,
    /// The fingers on the grid by pointer id, and what they are doing (`touch.rs`).
    fingers: RefCell<Vec<(i32, (f64, f64))>>,
    gesture: Cell<Option<touch::Gesture>>,
    /// A column header's right edge being dragged to size the column; the document is written
    /// once, when the button comes up.
    sizing: Cell<Option<Sizing>>,
    /// The formula assist band's own state — autocomplete offers or a signature hint,
    /// recomputed from the formula bar's text and caret on every change (`assist.rs`).
    assist: RefCell<assist::Assist>,
    /// Matching text in the active column while ordinary text is being entered.
    text_completion: RefCell<Option<String>>,
    /// Which of `doc/view-modes.md`'s overlays this pane draws. Presentation state, like
    /// everything else here: a view mode is a reading of the document and never a change to
    /// it, so turning one off puts the page back exactly.
    overlays: Cell<grind_sheet::view::Overlays>,
    /// Whether a formula cell shows its formula instead of its result (`grind sheet view
    /// --formulas`). A reading, like the overlays: nothing is written.
    formulas: Cell<bool>,
    /// Whether a formula at rest is also read in plain words beside the bar (`view.friendly`).
    friendly: Cell<bool>,
    /// The zoom, as a factor on how big the grid is drawn — a reading, never stored (nothing
    /// measured is stored zoomed). The browser scales the table and the charts over it with CSS
    /// `zoom`; hit-testing is the DOM's, so only how many cells fit needs to know.
    zoom: Cell<f64>,
    message: RefCell<String>,
    recalculating: recalculating::Recalculating,
    /// The last `App::undo_offer` the message said.
    offered: RefCell<Option<grind_sheet::UndoOffer>>,
    /// Sheets already offered a header freeze in this document, so each is offered once.
    freeze_offered: RefCell<HashSet<String>>,
    /// Whether `#message` is currently showing a header-freeze offer with its button.
    freeze_offering: Cell<bool>,
    /// The word the last cell picked from the palette was found by — what F3 and Shift+F3 step
    /// through and *Replace in every cell…* offers.
    needle: RefCell<String>,
    /// The list the autofilter's popover shows, while it is open, and the filter it opened with.
    filter_open: RefCell<Option<Picker>>,
    bars: bars::BarsMenu,
    /// The chart that is selected — outlined and handled, and what the keys and the chart verbs
    /// mean (`grab.rs`). Presentation, like the cell selection.
    chart_selected: Cell<Option<usize>>,
    /// A chart held by the pointer; the document is written once, when the button comes up.
    chart_grab: Cell<Option<grab::Grab>>,
}

impl Ui {
    /// Build the pane and wire the events that belong to it. The shared chrome is
    /// the shell's — see `crate`.
    pub fn new(
        document: &Document,
        app: Arc<App>,
        pending: Arc<AtomicBool>,
        changes: Arc<AtomicU64>,
    ) -> Result<Rc<Self>, JsValue> {
        declare_cell_size(document)?;
        let ui = Rc::new(Ui {
            app,
            dom: Dom::find(document)?,
            pending,
            changes,
            headings: Cell::new(None),
            grown: RefCell::new(None),
            sheet: Cell::new(0),
            touched: Cell::new(None),
            format_source: Cell::new(None),
            selection: Cell::new(Selection::default()),
            pointing: RefCell::new(None),
            trace: Cell::new(None),
            scroll: Cell::new(Pos::new(0, 0)),
            editing: Cell::new(false),
            dragging: Cell::new(None),
            filling: Cell::new(None),
            tab_held: Cell::new(None),
            tab_origin: Cell::new(None),
            touch: Cell::new(false),
            fingers: RefCell::new(Vec::new()),
            gesture: Cell::new(None),
            sizing: Cell::new(None),
            assist: RefCell::new(assist::Assist::default()),
            text_completion: RefCell::new(None),
            overlays: Cell::new(grind_sheet::view::Overlays::NONE),
            formulas: Cell::new(false),
            friendly: Cell::new(true),
            zoom: Cell::new(1.0),
            message: RefCell::new(String::new()),
            recalculating: recalculating::Recalculating::default(),
            offered: RefCell::new(None),
            freeze_offered: RefCell::new(HashSet::new()),
            freeze_offering: Cell::new(false),
            needle: RefCell::new(String::new()),
            filter_open: RefCell::new(None),
            bars: bars::BarsMenu::find(document)?,
            chart_selected: Cell::new(None),
            chart_grab: Cell::new(None),
        });
        wire_grid(&ui)?;
        wire_editor(&ui)?;
        wire_filter_menu(&ui)?;
        bars::wire(&ui)?;
        wire_list_menu(&ui)?;
        wire_date_menu(&ui)?;
        Ok(ui)
    }

    /// Take the keyboard, into the bar while an edit is open there.
    pub fn focus(&self) -> Result<(), JsValue> {
        if self.editing.get() {
            return self.dom.formula.focus();
        }
        self.dom.focus_grid()
    }

    /// A document arrived: into the core, and the presentation state a new one resets.
    pub fn open(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.hold(grind_sheet::read_bytes(name, bytes))
    }

    /// [`Ui::open`] for a document already read.
    pub fn hold(&self, read: grind_sheet::Result<grind_sheet::Document>) -> Result<(), String> {
        read.and_then(|document| self.app.open_document(document))
            .map_err(|e| e.to_string())?;
        self.sheet.set(self.app.first_shown_sheet());
        self.scroll.set(Pos::new(0, 0));
        self.freeze_offered.borrow_mut().clear();
        self.freeze_offering.set(false);
        self.selection.set(Selection::default());
        self.tab_origin.set(None);
        self.editing.set(false);
        self.assist.borrow_mut().clear();
        self.close_filter_menu();
        self.chart_selected.set(None);
        self.chart_grab.set(None);
        if fit_on_open() {
            self.show_fit();
        }
        Ok(())
    }

    /// [`Ui::open`] for another version of the open document, shown where this one was.
    pub fn open_again(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let was = self.app.sheet_name(self.sheet.get()).ok();
        let (selection, scroll) = (self.selection.get(), self.scroll.get());
        self.open(name, bytes)?;
        let same = (0..self.app.sheet_count()).find(|&sheet| {
            self.app.sheet_name(sheet).ok() == was && !self.app.sheet_hidden(sheet).unwrap_or(true)
        });
        if let Some(sheet) = same {
            self.sheet.set(sheet);
            self.selection.set(selection);
            self.scroll.set(scroll);
        }
        Ok(())
    }

    /// Every sheet fitted, shown and not written: Fit on Open.
    fn show_fit(&self) {
        grind_sheet::fit::show_all(&self.app, |sheet, tracks| {
            layout::fit_plan(&self.app, sheet, tracks)
        });
    }

    /// *Fit on open*: remembered, and applied to the document open now.
    fn toggle_fit_on_open(&self) {
        let on = !fit_on_open();
        let value = if on { "on" } else { "off" };
        let wanted = [(grind_sheet::fit::ON_OPEN, Some(vec![value.to_owned()]))];
        let kept = crate::settings::remember(&wanted);
        if on {
            self.show_fit();
        } else {
            for sheet in 0..self.app.sheet_count() {
                self.app.hide_fit(sheet);
            }
        }
        self.set_message(match (on, kept) {
            (_, Err(why)) => why,
            (true, Ok(())) => {
                tr!("Fit on open: on — shown, not written; Keep these sizes writes them").to_owned()
            }
            (false, Ok(())) => tr!("Fit on open: off — the document's own sizes").to_owned(),
        });
        self.refresh();
    }

    /// *Keep these sizes*: the fit shown, written, one undo step per sheet.
    fn keep_fit(&self) {
        let sheets = 0..self.app.sheet_count();
        if !sheets.clone().any(|sheet| self.app.shows_fit(sheet)) {
            return self
                .set_message(tr!("No fitted sizes to keep: turn on Fit on open").to_owned());
        }
        for sheet in sheets {
            if let Err(error) = self.app.keep_fit(sheet) {
                return self.set_message(error.to_string());
            }
        }
    }

    /// What a download is made of. An operation, not a getter — see [`App::save_bytes`].
    pub fn save_bytes(&self, form: Form) -> Result<Vec<u8>, String> {
        self.app.settle();
        self.app.save_bytes(form).map_err(|e| e.to_string())
    }

    pub fn refresh(&self) {
        self.pending.store(false, Ordering::SeqCst);
        if let Err(error) = self.render() {
            web_sys::console::error_1(&error);
        }
    }

    fn render(&self) -> Result<(), JsValue> {
        let sheet = self.sheet.get();
        let widths = self.widths();
        let heights = self.heights();
        let scroll = self.scrolled();
        let visible = self.visible_with(&widths, &heights);
        // Frozen rows and columns first, whatever the scroll, then the ones scrolled to.
        let (frozen_rows, frozen_cols) = self.frozen();
        let row_spans = [
            0..frozen_rows,
            scroll.row..scroll.row.saturating_add(visible.0),
        ];
        let col_spans = [
            0..frozen_cols,
            scroll.col..scroll.col.saturating_add(visible.1),
        ];
        let rows: Vec<u32> = row_spans.iter().flat_map(Clone::clone).collect();
        let cols = col_spans.iter().flat_map(Clone::clone);
        let overlays = self.overlays.get();
        let traced = self
            .trace
            .get()
            .and_then(|(at_sheet, at, depth)| self.app.dependencies(at_sheet, at, depth).ok())
            .map_or_else(Vec::new, |found| found.marks(sheet));
        let nonempty = |spans: &[std::ops::Range<u32>]| -> Vec<std::ops::Range<u32>> {
            spans
                .iter()
                .filter(|span| !span.is_empty())
                .cloned()
                .collect()
        };
        let viewport = self
            .app
            .get_viewports(
                sheet,
                &nonempty(&row_spans),
                &nonempty(&col_spans),
                overlays,
            )
            .map_err(js)?;
        // Filtered *and* manually hidden, which is what `hidden_rows` already unions —
        // a row with no height is one the document says is not there.
        let hidden = self.app.hidden_rows(sheet).unwrap_or_default();
        let hidden_cols = self.app.hidden_cols(sheet).unwrap_or_default();
        // The autofilter, read once and reused for the heading row's dropdown buttons below
        //.
        let filter = self.filter();

        let selection = self.selection.get();
        let editing = self.editing.get();
        let dark = crate::ink::page_is_dark();

        // The column widths the document chose, as `<col>` elements: one declaration per
        // column, which is what `table-layout: fixed` sizes from.
        self.dom.cols.set_text_content(None);
        let corner_col = self.dom.document.create_element("col")?;
        corner_col.set_attribute("style", "width:3.5rem")?;
        self.dom.cols.append_child(&corner_col)?;
        // A hidden column is **left out** of the `<col>`s, the header and the cells. A zero-width
        // `<col>` in a `max-content` table is sized from its content, so the hidden column showed
        // at full width.
        let shown: Vec<u32> = cols.filter(|col| !hidden_cols.contains(col)).collect();
        for &col in &shown {
            let declaration = self.dom.document.create_element("col")?;
            declaration.set_attribute("style", &format!("width:{:.1}px", widths.size(col)))?;
            self.dom.cols.append_child(&declaration)?;
        }
        // **The table is as wide as its columns add up to**, stated: `table-layout: fixed` sizes
        // columns from the `<col>`s only when the table has a width, and with `max-content` the
        // browser sized them from their content, ignoring the document's widths. With it, content
        // is clipped at the document's width, and a number that no longer fits is `###`
        // (`hash_overflowing`).
        let total: f64 = shown.iter().map(|&col| widths.size(col)).sum();
        // The width alone: the table's style also carries the zoom (`zoom_to`).
        self.dom
            .grid
            .style()
            .set_property("width", &format!("calc(3.5rem + {total:.1}px)"))?;
        let name = self.app.sheet_name(sheet).unwrap_or_default();
        self.dom.grid.set_attribute("aria-label", &name)?;
        let headings = self.headings();

        // Column headers. Rebuilt with the body, because a horizontal scroll
        // changes which letters are over which cells.
        self.dom.head.set_text_content(None);
        let corner = self.corner()?;
        self.dom.head.append_child(&corner)?;
        for &col in &shown {
            let cell = self.dom.document.create_element("th")?;
            cell.set_class_name(if selection.contains(selection.active.row, col) {
                "head col current"
            } else {
                "head col"
            });
            // The one trace a hidden run leaves: an accent edge on the heading after it, with
            // a tooltip saying what is there and how to have it back.
            if col > 0 && hidden_cols.contains(&(col - 1)) {
                cell.class_list().add_1("after-hidden")?;
                cell.set_attribute(
                    "title",
                    &tr!(
                        "Column {column} is hidden — Ctrl+K, Unhide columns",
                        column = lex::column_name(col - 1)
                    ),
                )?;
            }
            cell.set_attribute("data-col", &col.to_string())?;
            cell.set_attribute("role", "columnheader")?;
            cell.set_attribute("aria-colindex", &(col + 1).to_string())?;
            cell.set_attribute("aria-label", &headings.column(&self.app, sheet, col))?;
            if frozen_cols > 0 && col + 1 == frozen_cols {
                cell.class_list().add_1("frozen-right")?;
            }
            cell.set_text_content(Some(&lex::column_name(col)));
            self.append_head_menu(&cell, col == selection.active.col, tr!("Column menu"))?;
            self.dom.head.append_child(&cell)?;
        }

        // One element per visible cell, thrown away and rebuilt each frame. The
        // cost is bounded by the window rather than the document, which is what the
        // viewport is for.
        self.dom.body.set_text_content(None);
        // Every number drawn, to be checked once the rows are in the page — only then has the
        // browser laid them out and can say whether one overflows (`hash_overflowing`).
        let mut numbers: Vec<(web_sys::Element, Vec<String>)> = Vec::new();
        // And every plain text cell, which may run into its empty neighbours (`spill`).
        let mut texts: Vec<(web_sys::Element, Align, VAlign)> = Vec::new();
        let commented: Vec<Pos> = viewport.comment_marks().map(|(pos, _)| pos).collect();
        for &row in &rows {
            let line = self.dom.document.create_element("tr")?;
            line.set_attribute("aria-rowindex", &(row + 1).to_string())?;
            if hidden.contains(&row) {
                // Drawn at no height rather than left out: the rows around it keep their
                // addresses, and the run reads as a fold rather than as a gap.
                line.set_attribute("style", "display:none")?;
            } else if heights.is_sized(row) {
                line.set_attribute("style", &format!("height:{:.1}px", heights.size(row)))?;
            }
            let header = self.dom.document.create_element("th")?;
            header.set_class_name(if selection.contains(row, selection.active.col) {
                "head row current"
            } else {
                "head row"
            });
            header.set_attribute("data-row", &row.to_string())?;
            header.set_attribute("role", "rowheader")?;
            header.set_attribute("aria-label", &headings.row(&self.app, sheet, row))?;
            if frozen_rows > 0 && row + 1 == frozen_rows {
                header.class_list().add_1("frozen-below")?;
            }
            header.set_text_content(Some(&(row + 1).to_string()));
            self.append_head_menu(&header, row == selection.active.row, tr!("Row menu"))?;
            line.append_child(&header)?;

            for &col in &shown {
                // A merge is one `<td>`, spanning what of it is on screen, written where its
                // first row and column on screen meet; the cells it covers are not written.
                let merge = viewport.merge_at(row, col);
                if let Some(m) = merge {
                    let top = rows
                        .iter()
                        .copied()
                        .find(|r| (m.anchor.row..=m.end.row).contains(r))
                        .unwrap_or(row);
                    let left = shown
                        .iter()
                        .copied()
                        .find(|c| (m.anchor.col..=m.end.col).contains(c));
                    if row != top || Some(col) != left {
                        continue;
                    }
                }
                let pos = merge.map_or(Pos::new(row, col), |m| m.anchor);
                let cell = self.dom.document.create_element("td")?;
                if let Some(m) = merge {
                    let span = shown
                        .iter()
                        .filter(|c| (m.anchor.col..=m.end.col).contains(*c))
                        .count();
                    let down = rows
                        .iter()
                        .filter(|r| (m.anchor.row..=m.end.row).contains(*r))
                        .count();
                    cell.set_attribute("colspan", &span.to_string())?;
                    cell.set_attribute("rowspan", &down.to_string())?;
                }
                let active = pos == selection.active;
                let selected = active || selection.contains(pos.row, pos.col);
                cell.set_class_name(match (active, selected) {
                    (true, _) => "cell active",
                    (_, true) => "cell selected",
                    _ => "cell",
                });
                cell.set_id(&cell_id(pos));
                cell.set_attribute("aria-colindex", &(pos.col + 1).to_string())?;
                cell.set_attribute("aria-selected", if selected { "true" } else { "false" })?;
                cell.set_attribute("data-row", &pos.row.to_string())?;
                cell.set_attribute("data-col", &pos.col.to_string())?;
                // Trace dependencies: solid what the traced cell reads, dashed what reads it,
                // heavier one level away (the stylesheet's `data-trace`).
                if let Some(mark) = grind_sheet::graph::Mark::at(
                    &traced,
                    grind_sheet::formula::eval::Address::new(sheet, pos),
                ) {
                    cell.set_attribute("data-trace", if mark.reads { "reads" } else { "read-by" })?;
                    if mark.direct {
                        cell.set_attribute("data-trace-direct", "")?;
                    }
                }
                // Where the frozen tracks end, a line (the stylesheet's `frozen-*`).
                if frozen_cols > 0 && col + 1 == frozen_cols {
                    cell.class_list().add_1("frozen-right")?;
                }
                if frozen_rows > 0 && row + 1 == frozen_rows {
                    cell.class_list().add_1("frozen-below")?;
                }
                // While editing, the active cell shows what is being typed. The
                // text still comes from the one `<input>` that holds it — this is a
                // second *view*, never a second copy.
                let text = if active && editing {
                    self.dom.formula.value()
                } else {
                    self.formulas
                        .get()
                        .then(|| self.app.formula(self.sheet.get(), pos).ok().flatten())
                        .flatten()
                        .and_then(|_| self.app.input_text(self.sheet.get(), pos).ok())
                        .unwrap_or_else(|| match merge {
                            Some(m) => m.text.clone(),
                            None => viewport.text(row, col).unwrap_or_default().to_owned(),
                        })
                };
                // The words the checker underlines, in what the cell *shows*: not while it is
                // being edited, and not under a formula's own text.
                let wrong = match (active && editing, self.formulas.get()) {
                    (false, false) => viewport.misspelt(pos.row, pos.col),
                    _ => &[],
                };
                match (active && editing, wrong.is_empty()) {
                    (true, _) => self.append_with_caret(&cell, &text)?,
                    (false, true) => cell.set_text_content(Some(&text)),
                    (false, false) => self.append_spelled(&cell, &text, wrong)?,
                }
                let style = match merge {
                    Some(m) => m.style.as_ref(),
                    None => viewport.style(row, col),
                };
                // Turned text is turned about the cell's middle and kept inside it, as the GNOME
                // grid draws it.
                if let Some(degrees) = style.and_then(CellStyle::rotation_degrees)
                    && !(active && editing)
                {
                    let turned = self.dom.document.create_element("span")?;
                    turned.set_class_name("turned");
                    turned.set_attribute("style", &format!("transform:rotate({}deg)", -degrees))?;
                    while let Some(child) = cell.first_child() {
                        turned.append_child(&child)?;
                    }
                    cell.append_child(&turned)?;
                }
                // A checkbox: a real `<input type=checkbox>` ahead of the text, so the browser
                // draws it in the platform's own look and a screen reader announces it as one.
                // A click on it is handled by `on_click`, which writes the linked cell.
                if let Some(ticked) = viewport.checkbox(pos.row, pos.col) {
                    let input = self
                        .dom
                        .document
                        .create_element("input")?
                        .dyn_into::<web_sys::HtmlInputElement>()?;
                    input.set_type("checkbox");
                    input.set_class_name("cell-check");
                    input.set_checked(ticked);
                    input.set_tab_index(-1);
                    cell.prepend_with_node_1(&input)?;
                }
                let value = match merge {
                    Some(m) => &m.value,
                    None => viewport.get(row, col).unwrap_or(&CellValue::Empty),
                };
                let numeric = matches!(value, CellValue::Number(_));
                if numeric && !(active && editing) {
                    // A plain number's shorter spellings, when the cell shows its value rather
                    // than its formula (`Viewport::narrower`).
                    let shown = cell.text_content();
                    let narrower = match (merge, shown.as_deref() == viewport.text(row, col)) {
                        (None, true) => viewport.narrower(row, col),
                        _ => Vec::new(),
                    };
                    numbers.push((cell.clone(), narrower));
                }
                let filtered = filter.as_ref().is_some_and(|filter| {
                    filter.buttons
                        && row == filter.start.row
                        && (filter.start.col..=filter.end.col).contains(&col)
                });
                if !(numeric
                    || merge.is_some()
                    || filtered
                    || text.is_empty()
                    || look::wraps(style)
                    || active && editing)
                    && style.and_then(CellStyle::rotation_degrees).is_none()
                    && viewport.checkbox(pos.row, pos.col).is_none()
                {
                    texts.push((cell.clone(), look::align(value, style), look::valign(style)));
                }
                // Both overlays as two attributes and no extra elements: the stylesheet draws the
                // marker and the hint with `content: attr(…)`. In role mode the document's own
                // colours are suppressed (`doc/view-modes.md` §4.5).
                if let Some(role) = viewport.role(row, col) {
                    cell.set_attribute("data-role", role.name())?;
                    if !role.marker().is_empty() {
                        cell.set_attribute("data-mark", role.marker())?;
                    }
                } else {
                    let mut css = css_of(style, value, dark);
                    let bar = match merge {
                        Some(m) => m.bar.as_ref(),
                        None => viewport.bar(row, col),
                    };
                    if let Some(bar) = bar
                        && !self.formulas.get()
                        && !(active && editing)
                    {
                        css.push_str(&bar_css(bar, style, dark));
                    }
                    if !css.is_empty() {
                        cell.set_attribute("style", &css)?;
                    }
                }
                // The fill handle, on the selection's last cell: dragged, it continues the
                // selection; double-clicked, it fills down beside the next column's cells.
                if pos == selection.rect().1 && !editing {
                    let handle = self.dom.document.create_element("span")?;
                    handle.set_class_name("fill-handle");
                    handle.set_attribute("aria-hidden", "true")?;
                    handle
                        .set_attribute("title", tr!("Drag to fill; double-click to fill down"))?;
                    cell.append_child(&handle)?;
                }
                // A cell is made anew each paint, so its fade starts as far in as time has run.
                if let Some(ago) = self.flash_ago(sheet, pos) {
                    cell.class_list().add_1("touched")?;
                    let css = cell.get_attribute("style").unwrap_or_default();
                    cell.set_attribute("style", &format!("{css};animation-delay:-{ago}ms"))?;
                }
                // The worst finding's severity colours one corner and a comment the other; the
                // comment and every message are the tooltip.
                let mut said: Vec<String> = Vec::new();
                if let Some(comment) = viewport.comment(pos.row, pos.col) {
                    said.push(comment.said());
                    if commented.contains(&pos) {
                        let mark = self.dom.document.create_element("span")?;
                        mark.set_class_name("comment-mark");
                        cell.append_child(&mark)?;
                    }
                }
                said.extend(
                    (viewport.links(pos.row, pos.col).iter()).map(grind_sheet::Hyperlink::line),
                );
                let findings = viewport.findings(row, col);
                if let Some(worst) = findings.first() {
                    cell.set_attribute("data-finding", worst.severity.label())?;
                    said.extend(
                        findings
                            .iter()
                            .map(|f| format!("{} [{}]", f.message, f.rule)),
                    );
                }
                if !said.is_empty() {
                    cell.set_attribute("title", &said.join("\n"))?;
                }
                // In words what the marks and colours show, and only where there may be some.
                if active || !text.is_empty() || !said.is_empty() {
                    let about = grind_sheet::place::about(&self.app, sheet, &viewport, pos);
                    if !about.is_empty() {
                        cell.set_attribute("aria-description", &about.join(". "))?;
                    }
                }
                if overlays.names {
                    if let Some(name) = viewport.name_at(row, col)
                        && hint_here(&viewport.names(), (&rows, &shown), &hidden, (row, col))
                    {
                        cell.set_attribute("data-name", name)?;
                    }
                    let edges = anchor_edges(&viewport.names(), row, col);
                    if !edges.is_empty() {
                        cell.set_attribute("data-anchor", &edges)?;
                    }
                }
                // The autofilter's dropdown button, one per field on the range's heading row —
                // appended last, since `set_text_content` would discard it.
                // `table:display-filter-buttons="false"` is honoured; `run("sheet.filter")` still
                // reaches the filter.
                if let Some(filter) = &filter
                    && filter.buttons
                    && row == filter.start.row
                    && (filter.start.col..=filter.end.col).contains(&col)
                {
                    let field = col - filter.start.col;
                    // Room for the button at the cell's end, so the heading is clipped before
                    // it rather than running underneath (`Differenc▾e`).
                    cell.class_list().add_1("has-filter")?;
                    let button = self.dom.document.create_element("button")?;
                    button.set_attribute("type", "button")?;
                    button.set_class_name(if filter.is_filtered(field) {
                        "filter-btn on"
                    } else {
                        "filter-btn"
                    });
                    button.set_attribute("data-field", &field.to_string())?;
                    button.set_attribute("title", tr!("Filter this column"))?;
                    let label = self.dom.document.create_element("span")?;
                    label.set_class_name("sr");
                    label.set_text_content(Some(tr!("Filter this column")));
                    button.append_child(&label)?;
                    cell.append_child(&button)?;
                }
                line.append_child(&cell)?;
            }
            self.dom.body.append_child(&line)?;
        }
        hash_overflowing(&numbers)?;
        spill(&texts)?;
        self.name_active(selection.active)?;

        self.render_charts(&widths, &heights)?;
        self.render_list_button()?;
        self.render_tabs()?;
        self.render_chrome(&selection)?;
        Ok(())
    }

    /// The sheet's headings, found again only after a change: finding them may read every row.
    fn headings(&self) -> Headings {
        let key = (self.changes.load(Ordering::SeqCst), self.sheet.get());
        if let Some((found, headings)) = self.headings.get()
            && found == key
        {
            return headings;
        }
        let headings = Headings::of(&self.app, self.sheet.get());
        self.headings.set(Some((key, headings)));
        headings
    }

    /// Say which cell the grid's keys are at, while it is on screen. Written only when it is
    /// another: a screen reader takes it as a move.
    fn name_active(&self, active: Pos) -> Result<(), JsValue> {
        let id = cell_id(active);
        let grid = &self.dom.grid;
        if self.dom.document.get_element_by_id(&id).is_none() {
            return grid.remove_attribute("aria-activedescendant");
        }
        if grid.get_attribute("aria-activedescendant").as_ref() != Some(&id) {
            grid.set_attribute("aria-activedescendant", &id)?;
        }
        Ok(())
    }

    /// The button that offers the active cell's list, beside the cell while it is not edited.
    fn render_list_button(&self) -> Result<(), JsValue> {
        if self.editing.get()
            || validation::offered_at(&self.app, self.sheet.get(), self.selection.get()).is_none()
        {
            return Ok(());
        }
        let Some(cell) = self.dom.body.query_selector("td.active")? else {
            return Ok(());
        };
        let (at, layer) = (
            cell.get_bounding_client_rect(),
            self.dom.charts.get_bounding_client_rect(),
        );
        let button = self.dom.document.create_element("button")?;
        button.set_attribute("type", "button")?;
        button.set_attribute("tabindex", "-1")?;
        button.set_class_name("list-btn");
        button.set_attribute("title", tr!("Choose from list (Alt+↓)"))?;
        button.set_attribute("aria-label", tr!("Choose from list"))?;
        let (left, top) = (
            at.right() - layer.left() + 1.0,
            at.top() - layer.top() + 1.0,
        );
        button.set_attribute("style", &format!("left:{left:.1}px;top:{top:.1}px"))?;
        self.dom.charts.append_child(&button)?;
        Ok(())
    }

    /// *Choose from list* — the entries of the active cell's list under it, the one it holds with
    /// the focus, or the calendar of a cell that holds a date.
    fn open_list_menu(&self) -> Result<(), JsValue> {
        let sheet = self.sheet.get();
        if calendar::drops(&self.app, sheet, self.selection.get()) == calendar::Drop::Calendar {
            return self.open_date_menu();
        }
        let Some(at) = validation::offered_at(&self.app, sheet, self.selection.get()) else {
            self.set_message(tr!("No list for this cell").to_owned());
            return Ok(());
        };
        let menu = &self.dom.list_menu;
        menu.set_text_content(None);
        let now = self.app.input_text(sheet, at).unwrap_or_default();
        let mut focused: Option<HtmlElement> = None;
        for choice in validation::choices(&self.app, sheet, at) {
            let row: HtmlElement = (self.dom.document.create_element("button")?)
                .dyn_into()
                .map_err(|_| JsValue::from_str("a button is not an element"))?;
            row.set_attribute("type", "button")?;
            row.set_attribute("role", "option")?;
            row.set_attribute("data-input", &choice.input)?;
            row.set_text_content(Some(&choice.shown));
            let current = choice.input == now;
            row.set_attribute("aria-selected", if current { "true" } else { "false" })?;
            menu.append_child(&row)?;
            if current || focused.is_none() {
                focused = Some(row);
            }
        }
        let Some(focused) = focused else {
            self.set_message(tr!("The cells of this list are empty").to_owned());
            return Ok(());
        };
        self.open_under_cell(menu)?;
        focused.focus()
    }

    /// Show a menu at the active cell.
    fn open_under_cell(&self, menu: &HtmlElement) -> Result<(), JsValue> {
        menu.set_hidden(false);
        if let Some(cell) = self.dom.body.query_selector("td.active")? {
            let (at, size) = (
                cell.get_bounding_client_rect(),
                menu.get_bounding_client_rect(),
            );
            let tall = web_sys::window()
                .and_then(|window| window.inner_height().ok()?.as_f64())
                .unwrap_or(f64::MAX);
            // Above the cell where there is no room below it.
            let below = at.bottom() + 2.0;
            let top = if below + size.height() > tall {
                (at.top() - size.height() - 2.0).max(4.0)
            } else {
                below
            };
            menu.style()
                .set_property("left", &format!("{}px", at.left()))?;
            menu.style().set_property("top", &format!("{top}px"))?;
        }
        Ok(())
    }

    /// *Pick a date* — the browser's calendar under the active cell, on its date or on today.
    fn open_date_menu(&self) -> Result<(), JsValue> {
        let day = calendar::opens_on(&self.app, self.sheet.get(), self.selection.get().active);
        let input = &self.dom.date_input;
        input.set_value(&day.iso());
        self.open_under_cell(&self.dom.date_menu)?;
        input.focus()?;
        // Not every browser has it, and then the field itself is there to pick in.
        let _ = input.show_picker();
        Ok(())
    }

    /// The day in the date field, typed into the active cell. An unfinished one is not.
    fn choose_date(&self) {
        let day = self.dom.date_input.value();
        if !day.is_empty() {
            self.choose(&day);
        }
    }

    /// *Insert today's date* — in the active cell, or at the caret of the one being edited.
    fn insert_today(&self) -> Result<(), JsValue> {
        if !self.editing.get() {
            self.choose(&calendar::Day::today().iso());
            return Ok(());
        }
        let formula = &self.dom.formula;
        let mut text = formula.value();
        let units = |at: Option<u32>| utf16::byte_of(&text, at.unwrap_or(0) as usize);
        let (from, to) = (
            units(formula.selection_start()?),
            units(formula.selection_end()?),
        );
        let today = calendar::today_after(&text[..from]);
        text.replace_range(from..to, &today);
        formula.set_value(&text);
        let caret = utf16::units_before(&text, from + today.len()) as u32;
        formula.set_selection_range(caret, caret)?;
        self.pointing.replace(None);
        self.request_repaint();
        self.refresh_assist()
    }

    /// An entry of the open list typed into its cell.
    fn choose(&self, input: &str) {
        self.close_filter_menu();
        let (sheet, at) = (self.sheet.get(), self.selection.get().active);
        self.set_message(
            match self.app.enter(sheet, at, input, RecalcMode::Document) {
                Ok(_) => String::new(),
                Err(error) => error.to_string(),
            },
        );
        self.request_repaint();
    }

    /// *Accepted entries…* — what may be typed into the selected cells; emptied, anything.
    fn edit_accepted(&self) {
        let (sheet, selection) = (self.sheet.get(), self.selection.get());
        let was = validation::accepted_line(&self.app, sheet, selection);
        let ask = tr!("Accepted entries. {hint}", hint = validation::LINE_HELP);
        let Some(line) = Self::ask(&ask, &was) else {
            return;
        };
        let said = validation::accept(&self.app, sheet, selection, &line);
        self.set_message(said.map_or_else(|error| error.to_string(), str::to_owned));
        self.request_repaint();
    }

    /// *Data bars…* — the selected cells' bars, chosen beside them.
    fn edit_bars(&self) {
        let (sheet, selection) = (self.sheet.get(), self.selection.get());
        match BarChoice::at(&self.app, sheet, selection) {
            Ok(choice) => {
                if let Err(error) = self.bars.open(choice) {
                    web_sys::console::error_1(&error);
                }
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// Every chart on this sheet, over the cells it floats above, read fresh each repaint. A
    /// chart's position is an ODF length from the table's corner, so it is placed from that corner
    /// less what has been scrolled past.
    fn render_charts(&self, widths: &Tracks, heights: &Tracks) -> Result<(), JsValue> {
        self.dom.charts.set_text_content(None);
        let sheet = self.sheet.get();
        let Ok(charts) = self.app.charts(sheet) else {
            return Ok(());
        };
        let (frames, _) = self.chart_frames(widths, heights);
        let selected = self.selected_chart_now();
        let mut handled = None;
        for (index, chart) in charts.iter().enumerate() {
            // A length that will not parse is a chart not drawn.
            let Some(Some(frame)) = frames.get(index) else {
                continue;
            };
            let at = self.chart_drawn_at(index, *frame);
            let Ok(data) = self.app.chart_data(sheet, index) else {
                continue;
            };
            let element = self.dom.document.create_element("div")?;
            element.set_class_name(if selected == Some(index) {
                "chart selected"
            } else {
                "chart"
            });
            element.set_attribute("data-chart", &index.to_string())?;
            element.set_attribute(
                "style",
                &format!(
                    "left:{:.1}px;top:{:.1}px;width:{:.1}px;height:{:.1}px",
                    at.x, at.y, at.w, at.h
                ),
            )?;
            element.set_inner_html(&chart::svg(chart, &data, at.w, at.h));
            self.dom.charts.append_child(&element)?;
            if selected == Some(index) {
                handled = Some((index, at));
            }
        }
        // The selected chart's handles last, so they are over every chart rather than under a
        // later one that overlaps it.
        if let Some((index, at)) = handled {
            self.draw_handles(index, &at)?;
        }
        Ok(())
    }

    /// The ▾ on a header, which opens what a right click there does: shown under the pointer, and
    /// always on the active cell's own row and column, where it can be seen without looking.
    fn append_head_menu(&self, head: &Element, here: bool, says: &str) -> Result<(), JsValue> {
        let button = self.dom.document.create_element("button")?;
        button.set_class_name(if here { "head-menu here" } else { "head-menu" });
        button.set_attribute("type", "button")?;
        button.set_attribute("tabindex", "-1")?;
        button.set_attribute("title", &tr!("{menu} — insert, delete, hide…", menu = says))?;
        button.set_attribute("aria-label", says)?;
        head.append_child(&button)?;
        Ok(())
    }

    fn corner(&self) -> Result<Element, JsValue> {
        let corner = self.dom.document.create_element("th")?;
        corner.set_class_name("head corner");
        corner.set_attribute("aria-hidden", "true")?;
        Ok(corner)
    }

    fn render_tabs(&self) -> Result<(), JsValue> {
        self.dom.tabs.set_text_content(None);
        for index in 0..self.app.sheet_count() {
            let Ok(name) = self.app.sheet_name(index) else {
                continue;
            };
            // A hidden sheet has no tab unless something went to it by name.
            if index != self.sheet.get() && self.app.sheet_hidden(index).unwrap_or(false) {
                continue;
            }
            let tab = self.dom.document.create_element("button")?;
            tab.set_class_name(if index == self.sheet.get() {
                "tab current"
            } else {
                "tab"
            });
            tab.set_attribute("type", "button")?;
            tab.set_attribute("data-sheet", &index.to_string())?;
            if index == self.sheet.get() {
                tab.set_attribute("aria-current", "true")?;
            }
            tab.set_text_content(Some(&name));
            self.dom.tabs.append_child(&tab)?;
        }
        Ok(())
    }

    /// A cell's text with each misspelt word in a span the stylesheet underlines. `wrong` is
    /// character ranges into `text`, which is what [`grind_sheet::Viewport::misspelt`] answers.
    fn append_spelled(
        &self,
        cell: &Element,
        text: &str,
        wrong: &[std::ops::Range<usize>],
    ) -> Result<(), JsValue> {
        let chars: Vec<char> = text.chars().collect();
        let mut at = 0;
        let put = |from: usize, to: usize, wrong: bool| -> Result<(), JsValue> {
            if from >= to {
                return Ok(());
            }
            let piece: String = chars[from.min(chars.len())..to.min(chars.len())]
                .iter()
                .collect();
            if wrong {
                let span = self.dom.document.create_element("span")?;
                span.set_class_name("wrong");
                span.set_text_content(Some(&piece));
                cell.append_child(&span)?;
            } else {
                cell.append_child(&self.dom.document.create_text_node(&piece))?;
            }
            Ok(())
        };
        for range in wrong {
            put(at, range.start, false)?;
            put(range.start, range.end, true)?;
            at = range.end;
        }
        put(at, chars.len(), false)
    }

    fn render_chrome(&self, selection: &Selection) -> Result<(), JsValue> {
        let sheet = self.sheet.get();
        let active = selection.active;
        // Not while it is being typed into: the address box is an input, and rewriting it
        // under the caret would make it impossible to type a second character.
        if self.dom.document.active_element().as_ref() != Some(self.dom.address.as_ref()) {
            let (start, end) = selection.rect();
            self.dom.address.set_value(&if start == end {
                a1::format(None, active)
            } else {
                format!("{}:{}", a1::format(None, start), a1::format(None, end))
            });
        }

        // The formula bar shows the cell only when it is not the thing being
        // edited; overwriting it mid-edit would throw away what was typed.
        if !self.editing.get() {
            let text = self.app.input_text(sheet, active).unwrap_or_default();
            self.dom.formula.set_value(&text);
        }

        let offer = self.app.undo_offer();
        if let Some(new) = &offer
            && self.offered.borrow().as_ref() != Some(new)
        {
            self.message.borrow_mut().clone_from(&new.said);
            self.offered.borrow_mut().clone_from(&offer);
        }
        let undo_showing = offer.is_some() && *self.offered.borrow() == offer;
        if self.scrolled().row > 0
            && grind_sheet::verbs::should_offer_freeze_header(&self.app, sheet)
            && let Ok(name) = self.app.sheet_name(sheet)
            && self.freeze_offered.borrow_mut().insert(name)
        {
            if !undo_showing {
                grind_sheet::verbs::FREEZE_HEADER_OFFER.clone_into(&mut self.message.borrow_mut());
            }
            self.freeze_offering.set(true);
        }
        self.dom.message_undo.set_hidden(!undo_showing);
        self.dom.message_freeze.set_hidden(
            !self.freeze_offering.get()
                || !grind_sheet::verbs::should_offer_freeze_header(&self.app, sheet),
        );
        let reread = self.app.entry_offer();
        self.dom.message_reread.set_hidden(reread.is_none());
        self.dom
            .message_reread
            .set_text_content(reread.map(|offer| offer.label));
        self.dom
            .message
            .set_text_content(Some(&self.message.borrow()));

        let (start, end) = selection.rect();
        let mut summary = summary(&self.app, sheet, start, end);
        // A formula at rest in plain words (`assist::friendly_line`), and with the Names overlay
        // one using a defined name read through it (`grind_sheet::place::named_reading`) — beside
        // the arithmetic rather than in the bar, which is an input and keeps the text that would
        // be stored.
        if self.friendly.get() && !self.editing.get() {
            let shown = self.app.input_text(sheet, active).unwrap_or_default();
            if let Some(reading) = grind_sheet::formula::assist::friendly_line(&shown) {
                summary = format!("{reading}  \u{b7}  {summary}");
            }
        }
        if let Some(comment) = grind_sheet::place::note(&self.app, sheet, *selection) {
            summary = if summary.is_empty() {
                comment
            } else {
                format!("{comment}  \u{b7}  {summary}")
            };
        }
        if self.overlays.get().findings
            && let Ok(here) = self.app.get_viewport_with(
                sheet,
                active.row..active.row + 1,
                active.col..active.col + 1,
                grind_sheet::view::Overlays::FINDINGS,
            )
            && let Some(finding) = here.findings(active.row, active.col).first()
        {
            summary = format!("{}  \u{b7}  {summary}", finding.message);
        }
        if self.overlays.get().names {
            let shown = self.app.input_text(sheet, active).unwrap_or_default();
            if let Some(reading) =
                grind_sheet::place::named_reading(&self.app, sheet, active, &shown)
            {
                summary = format!("{reading}  \u{b7}  {summary}");
            }
        }
        self.dom.summary.set_text_content(Some(&summary));
        let why = self.error_cause();
        self.dom.error_cause.set_hidden(why.is_none());
        self.dom
            .error_cause
            .set_text_content(why.as_ref().map(|(text, ..)| text.as_str()));
        let _ = self.dom.summary.set_attribute(
            "title",
            tr!("Click to copy the total; right-click to insert totals below"),
        );
        self.dom
            .numbers
            .set_text_content(Some(&grind_sheet::locale::badge(
                self.app.locale().as_ref(),
            )));

        Ok(())
    }

    /// The column widths this sheet declares, over the default. Read per frame like
    /// everything else — a sheet sizes a handful of columns, and re-reading them is cheaper
    /// than knowing when they changed.
    fn widths(&self) -> Tracks {
        Tracks::new(
            layout::CELL.cell_w,
            self.app.col_widths(self.sheet.get()).unwrap_or_default(),
        )
    }

    /// The document's row heights, and under them the height a row's content grows it to — given
    /// to the row, so the rows counted onto the surface are the rows that fit on it.
    fn heights(&self) -> Tracks {
        Tracks::new(
            layout::CELL.cell_h,
            self.app.row_heights(self.sheet.get()).unwrap_or_default(),
        )
        .grown(
            &self.grown(),
            &self.app.measured_rows(self.sheet.get()).unwrap_or_default(),
        )
    }

    fn grown(&self) -> Vec<(u32, f64)> {
        let key = (self.changes.load(Ordering::SeqCst), self.sheet.get());
        if let Some((at, rows)) = &*self.grown.borrow()
            && *at == key
        {
            return rows.clone();
        }
        let widths = self.widths();
        let rows = grind_sheet::autoheight::grown_rows(
            &self.app,
            key.1,
            &|col| widths.size(col),
            layout::CELL_PAD_X,
            layout::ROW_PAD,
            layout::CELL.cell_h,
            &layout::Drawn,
        );
        *self.grown.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    /// How much of the sheet is on screen. A function of the surface and the document's own
    /// track sizes — never of the grid inside it, which is [`layout::CELL`]'s whole point.
    fn visible(&self) -> (u32, u32) {
        self.visible_with(&self.widths(), &self.heights())
    }

    ///
    /// With frozen rows or columns, the ones that scroll, in the room the frozen ones leave.
    fn visible_with(&self, widths: &Tracks, heights: &Tracks) -> (u32, u32) {
        let scroll = self.scrolled();
        let (frozen_rows, frozen_cols) = self.frozen();
        // The room is measured in the unit the tracks are, so a zoomed grid fits fewer cells.
        let zoom = self.zoom.get();
        let frozen_h: f64 = (0..frozen_rows).map(|row| heights.size(row)).sum();
        let frozen_w: f64 = (0..frozen_cols).map(|col| widths.size(col)).sum();
        (
            heights.fit(
                scroll.row,
                (f64::from(self.dom.surface.client_height()) / zoom - frozen_h).max(0.0),
            ),
            widths.fit(
                scroll.col,
                (f64::from(self.dom.surface.client_width()) / zoom - frozen_w).max(0.0),
            ),
        )
    }

    /// How many rows and columns of the sheet showing stay put.
    fn frozen(&self) -> (u32, u32) {
        self.app.frozen(self.sheet.get()).unwrap_or_default()
    }

    /// `scroll` moved past the frozen tracks, which never scroll: the first one that does is where
    /// the frozen ones end.
    fn past_frozen(&self, scroll: Pos) -> Pos {
        let (rows, cols) = self.frozen();
        Pos::new(scroll.row.max(rows), scroll.col.max(cols))
    }

    /// Where the view is scrolled to — past the frozen tracks, which a freeze made since the last
    /// scroll may have put it on.
    fn scrolled(&self) -> Pos {
        self.past_frozen(self.scroll.get())
    }

    // --- input ---

    fn on_key(&self, event: &KeyboardEvent) {
        // An input method's own: its Enter and Tab pick a word, and its Escape drops one.
        if event.is_composing() {
            return;
        }
        // A selected chart has the keys it uses before the grid does (`grab.rs`).
        if self.chart_key(event) {
            return;
        }
        let key = event.key();
        if self.editing.get()
            && key == "Tab"
            && !(event.ctrl_key() || event.meta_key() || event.alt_key() || event.shift_key())
            && let Some(completion) = self.text_completion.borrow_mut().take()
        {
            event.prevent_default();
            self.dom.formula.set_value(&completion);
            let end = utf16::units_before(&completion, completion.len()) as u32;
            let _ = self.dom.formula.set_selection_range(end, end);
            self.request_repaint();
            if let Err(error) = self.refresh_assist() {
                web_sys::console::error_1(&error);
            }
            return;
        }
        // The assist band gets first refusal on Tab, the arrows and Escape while it offers;
        // everything else stays with the `<input>`.
        let offering = self.editing.get() && self.assist.borrow().is_offering();
        if let Some(reply) = assist::on_key(
            offering,
            &key,
            event.ctrl_key() || event.meta_key(),
            event.alt_key(),
            event.shift_key(),
        ) {
            event.prevent_default();
            let result = match reply {
                assist::Reply::Accept => self.accept_assist(),
                assist::Reply::Step(delta) => {
                    self.assist.borrow_mut().step(delta);
                    self.render_assist()
                }
                assist::Reply::Dismiss => {
                    self.assist.borrow_mut().dismiss();
                    self.render_assist()
                }
            };
            if let Err(error) = result {
                web_sys::console::error_1(&error);
            }
            return;
        }
        // Point mode: where a reference could go, an arrow points at a cell and writes its address
        // (`assist::ref_eligible`, as the GNOME and Mac windows do); anything else ends it.
        let plain = !(event.ctrl_key() || event.meta_key() || event.alt_key() || event.shift_key());
        if self.editing.get()
            && plain
            && matches!(
                key.as_str(),
                "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight"
            )
            && self.point_at(&key).unwrap_or(false)
        {
            event.prevent_default();
            return;
        }
        if self.editing.get() && plain && key == "F4" {
            event.prevent_default();
            if let Err(error) = self.cycle_absolute() {
                web_sys::console::error_1(&error);
            }
            return;
        }
        if !matches!(key.as_str(), "Shift" | "Control" | "Alt" | "Meta") {
            self.pointing.replace(None);
        }
        // Space on a checkbox's cell ticks it, rather than starting an edit with a space.
        if key == " " && plain && !self.editing.get() {
            let selection = self.selection.get();
            let active = selection.active;
            let boxed = self
                .app
                .checkboxes(self.sheet.get())
                .is_ok_and(|boxes| boxes.iter().any(|(pos, _)| *pos == active));
            if boxed && selection.anchor == active {
                event.prevent_default();
                if let Err(error) = self.app.toggle_checkbox(self.sheet.get(), active) {
                    self.set_message(error.to_string());
                }
                return;
            }
        }
        let chord = Chord {
            key: &key,
            // ⌘ on macOS, Ctrl everywhere else, resolved here so the keymap never
            // asks what it is running on.
            primary: event.ctrl_key() || event.meta_key(),
            shift: event.shift_key(),
            alt: event.alt_key(),
        };
        let Some(action) = keymap::action_for(&chord, self.editing.get()) else {
            // Not ours: Ctrl+T and F5 still belong to the browser.
            return;
        };
        // A key this shell claimed must not also do its default — Tab moves focus,
        // Ctrl+S opens the browser's own save dialog.
        event.prevent_default();
        if let Err(error) = self.apply(action) {
            web_sys::console::error_1(&error);
        }
    }

    /// An arrow in the formula bar as point mode: start a reference one cell off the cell being
    /// edited, or move the one being pointed at. `Ok(false)` when a reference could not go here,
    /// and the arrow is the caret's.
    fn point_at(&self, key: &str) -> Result<bool, JsValue> {
        let text = self.dom.formula.value();
        let units = self.dom.formula.selection_start()?.unwrap_or(0) as usize;
        let caret = utf16::byte_of(&text, units);
        let pending = self.pointing.borrow().clone();
        if pending.is_none() && !grind_sheet::formula::assist::ref_eligible(&text, caret) {
            return Ok(false);
        }
        let from = pending
            .as_ref()
            .map_or(self.selection.get().active, |(_, cell)| *cell);
        let cell = match key {
            "ArrowUp" => Pos::new(from.row.saturating_sub(1), from.col),
            "ArrowDown" => Pos::new((from.row + 1).min(grind_sheet::MAX_ROWS - 1), from.col),
            "ArrowLeft" => Pos::new(from.row, from.col.saturating_sub(1)),
            _ => Pos::new(from.row, (from.col + 1).min(grind_sheet::MAX_COLS - 1)),
        };
        let reference = grind_sheet::a1::format(None, cell);
        let span = pending.map_or(caret..caret, |(span, _)| span);
        let end = span.start + reference.len();
        let mut next = text;
        next.replace_range(span.clone(), &reference);
        self.dom.formula.set_value(&next);
        let at = utf16::units_before(&next, end) as u32;
        self.dom.formula.set_selection_range(at, at)?;
        self.pointing.replace(Some((span.start..end, cell)));
        self.request_repaint();
        self.refresh_assist()?;
        Ok(true)
    }

    /// F4: `B2` → `$B$2` → `B$2` → `$B2` → `B2`, on the reference being pointed at or the one
    /// under the caret. The pointed reference keeps its cell; only its spelling changes.
    fn cycle_absolute(&self) -> Result<(), JsValue> {
        let text = self.dom.formula.value();
        let units = self.dom.formula.selection_start()?.unwrap_or(0) as usize;
        let pending = self.pointing.borrow().clone();
        let at = pending
            .as_ref()
            .map_or_else(|| utf16::byte_of(&text, units), |(span, _)| span.end);
        let Some((span, replacement)) = grind_sheet::formula::assist::cycle_absolute(&text, at)
        else {
            return Ok(());
        };
        let placed = span.start..span.start + replacement.len();
        let mut next = text;
        next.replace_range(span, &replacement);
        self.dom.formula.set_value(&next);
        let caret = utf16::units_before(&next, placed.end) as u32;
        self.dom.formula.set_selection_range(caret, caret)?;
        if let Some((_, cell)) = pending {
            self.pointing.replace(Some((placed, cell)));
        }
        self.refresh_assist()
    }

    pub fn apply(&self, action: Action) -> Result<(), JsValue> {
        match action {
            Action::Move { motion, extend } => self.move_to(motion, extend),
            Action::Begin(seed) => self.begin(seed)?,
            Action::Commit(direction) => self.commit(direction)?,
            Action::Cancel => self.cancel()?,
            // Everything else is a command, and takes the same path a palette row and a
            // toolbar button do — the chrome answers its own and hands the rest back here.
            Action::Run(id) => crate::run_command(id),
        }
        Ok(())
    }

    // --- commands ---

    /// Every verb this pane answers, by the id the palette, the toolbar and the keyboard all
    /// name it with ([`crate::command::SHEET`]).
    pub fn run(&self, id: &str) {
        let style = |write: fn(&CellStyle) -> Option<CellStyle>| self.merge_style(write);
        match id {
            "sheet.recalc" => self.recalc(),
            "view.roles" => self.overlay(
                |o| &mut o.roles,
                tr!("Cell colours say what each cell is"),
                tr!("Back to the document's own colours"),
            ),
            "view.names" => self.overlay(
                |o| &mut o.names,
                tr!("Names are shown where they live"),
                tr!("Names hidden again"),
            ),
            "view.findings" => self.overlay(
                |o| &mut o.findings,
                tr!("Each cell with a finding is marked in its corner"),
                tr!("Findings no longer marked"),
            ),
            "view.zoom-in" => self.zoom_by(1.25),
            "view.zoom-out" => self.zoom_by(0.8),
            "view.zoom-reset" => self.zoom_to(1.0),
            "view.friendly" => {
                self.friendly.set(!self.friendly.get());
                self.request_repaint();
                self.set_message(
                    if self.friendly.get() {
                        tr!("Formulas are read in plain words beside the bar")
                    } else {
                        tr!("Formulas are shown as stored only")
                    }
                    .to_owned(),
                );
            }
            "view.formulas" => {
                self.formulas.set(!self.formulas.get());
                self.request_repaint();
                self.set_message(if self.formulas.get() { tr!("Formulas are shown instead of their results — nothing was written; run it again to stop").to_owned() } else { tr!("Results are shown again").to_owned() });
            }
            "edit.clear" => self.clear(),
            "edit.fill-down" => self.fill(true),
            "edit.fill-right" => self.fill(false),
            "edit.copy-total" => self.copy_total(),
            "edit.insert-sum" => self.insert_total(grind_sheet::inspect::Total::Sum),
            "edit.insert-count" => self.insert_total(grind_sheet::inspect::Total::Count),
            "edit.insert-average" => self.insert_total(grind_sheet::inspect::Total::Average),
            "edit.sort-ascending" => self.sort(false),
            "edit.sort-descending" => self.sort(true),
            "edit.insert-rows" => self.insert_lines(nav::Dir::Up),
            "edit.insert-rows-below" => self.insert_lines(nav::Dir::Down),
            "edit.delete-rows" => self.delete_lines(false),
            "edit.insert-cols" => self.insert_lines(nav::Dir::Left),
            "edit.insert-cols-right" => self.insert_lines(nav::Dir::Right),
            "edit.delete-cols" => self.delete_lines(true),
            "edit.merge" => self.merge(true),
            "edit.unmerge" => self.merge(false),
            "edit.select-all" => self.select_all(),
            "sheet.hide-rows" => self.hide_rows(true),
            "sheet.unhide-rows" => self.hide_rows(false),
            "sheet.hide-cols" => self.hide_cols(true),
            "sheet.unhide-cols" => self.hide_cols(false),
            "sheet.row-height" => self.track_size(true),
            "sheet.col-width" => self.track_size(false),
            "sheet.fit-cols" => self.fit(true, false, false),
            "sheet.fit-rows" => self.fit(false, true, false),
            "sheet.fit-all" => self.fit(true, true, true),
            "sheet.fit-on-open" => self.toggle_fit_on_open(),
            "sheet.keep-fit" => self.keep_fit(),
            "sheet.comment" => self.edit_comment(),
            "sheet.choose" => {
                if let Err(error) = self.open_list_menu() {
                    web_sys::console::error_1(&error);
                }
            }
            "sheet.today" => {
                if let Err(error) = self.insert_today() {
                    web_sys::console::error_1(&error);
                }
            }
            "sheet.pick-date" => {
                if let Err(error) = self.open_date_menu() {
                    web_sys::console::error_1(&error);
                }
            }
            "sheet.accept" => self.edit_accepted(),
            "sheet.link" => self.edit_link(),
            "sheet.follow-link" => {
                if !self.follow_link(self.selection.get().active) {
                    self.set_message(tr!("No link in this cell").to_owned());
                }
            }
            "name.define" => self.define_name(),
            "name.rename" => self.rename_name(),
            "name.inline" => self.inline_name(),
            "name.delete" => self.delete_name(),
            "edit.evaluate" => self.evaluate(),
            "edit.explain" => self.explain(),
            "doc.locale" => self.document_locale(),
            "doc.normalize-locale" => self.normalize_locale(),
            "chart.insert" => self.insert_chart(None),
            "chart.insert-bar" => self.insert_chart(Some(ChartKind::Bar)),
            "chart.insert-line" => self.insert_chart(Some(ChartKind::Line)),
            "chart.insert-pie" => self.insert_chart(Some(ChartKind::Pie)),
            "chart.insert-area" => self.insert_chart(Some(ChartKind::Area)),
            "chart.kind-bar" => self.set_chart_kind(ChartKind::Bar),
            "chart.kind-line" => self.set_chart_kind(ChartKind::Line),
            "chart.kind-pie" => self.set_chart_kind(ChartKind::Pie),
            "chart.kind-area" => self.set_chart_kind(ChartKind::Area),
            "chart.preview" => self.preview_chart(),
            "chart.delete" => self.delete_chart(),
            "chart.restyle" => self.restyle_chart(),
            "chart.move" => self.move_chart(),
            "edit.fill-across" => self.fill_across(),
            "edit.formula-to-value" => self.formula_to_value(),
            "edit.copy-format" => self.copy_format(),
            "edit.paste-format" => self.paste_format(),
            "sheet.filter" => self.toggle_filter(),
            "sheet.format-table" => self.format_table(None),
            "sheet.format-table-totals" => self.format_table_with_totals(),
            "rule.add" => self.add_rule(),
            "bar.edit" => self.edit_bars(),
            "rule.remove" => self.remove_rule(),
            "rule.clear" => self.clear_rules(),

            "style.bold" => style(|s| Toggle::Bold.flipped(s)),
            "style.italic" => style(|s| Toggle::Italic.flipped(s)),
            "style.underline" => style(|s| Toggle::Underline.flipped(s)),
            "style.strike" => style(|s| Toggle::Strike.flipped(s)),
            // The alignments *set* rather than flip here, with a command of their own to clear
            // them, because a palette row has no pressed state to flip from.
            "style.align-left" => style(|s| Toggle::AlignStart.set(s, true)),
            "style.align-center" => style(|s| Toggle::AlignCenter.set(s, true)),
            "style.align-right" => style(|s| Toggle::AlignEnd.set(s, true)),
            "style.align-clear" => style(|s| format::restyled(s, |s| s.align = None)),
            "style.wrap" => style(|s| Toggle::Wrap.flipped(s)),
            "style.indent-less" => style(|s| format::indented(s, -1)),
            "style.indent-more" => style(|s| format::indented(s, 1)),
            id if id.starts_with("style.rotate-") => {
                let Some(&(degrees, _)) = id["style.rotate-".len()..]
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| format::ROTATIONS.get(n))
                else {
                    return;
                };
                self.merge_style(|s| format::rotated(s, degrees));
            }
            "style.border" => style(|s| {
                format::restyled(s, |s| {
                    s.set_border(Some(grind_sheet::format::BORDER.to_owned()));
                })
            }),
            "style.border-clear" => style(|s| format::restyled(s, |s| s.set_border(None))),
            "style.clear" => self.set_style_of_selection(None),

            id if preset_of(id).is_some() => {
                self.set_format_of_selection(preset_of(id).flatten());
            }
            "format.more" => self.step_decimals(1),
            "format.fewer" => self.step_decimals(-1),
            "format.grouping" => self.group_thousands(),

            "edit.find-next" => self.find_step(Towards::Next),
            "edit.find-previous" => self.find_step(Towards::Previous),
            "edit.replace" => self.replace(),

            "sheet.add" => self.add_sheet(),
            "sheet.rename" => self.rename_sheet(),
            "sheet.delete" => self.delete_sheet(),
            "sheet.hide" => self.hide_sheet(),
            "sheet.show" => self.show_sheet(),
            "sheet.freeze" => self.toggle_freeze(),
            "sheet.freeze-row" => self.freeze_first_row(),
            "sheet.reread" => self.reread(),
            "sheet.print-range" => self.say_printed(grind_sheet::verbs::toggle_print_range),
            "sheet.print-repeat" => self.say_printed(grind_sheet::verbs::toggle_print_repeat),
            "sheet.error-cause" => self.go_to_cause(),

            id => match (
                id.strip_prefix("goto:"),
                id.strip_prefix("find:"),
                id.strip_prefix("fn:"),
            ) {
                (Some(where_), _, _) => self.go_to(where_),
                (_, Some(found), _) => self.pick_found(found),
                (_, _, Some(name)) => {
                    if let Err(error) = self.begin_with(&format!("={name}(")) {
                        web_sys::console::error_1(&error);
                    }
                }
                _ => self.set_message(tr!("No such command: {id}", id = id)),
            },
        }
    }

    /// What the palette offers for a query that is not a verb: an address or range, a defined
    /// name, or a sheet — so there is no separate go-to dialog.
    pub fn targets(&self, query: &str) -> Vec<Entry> {
        let mut out = self.spelling_entries(query);
        let query = query.trim();
        if query.is_empty() {
            return out;
        }
        // An address only counts if it names a *cell* — `bol` lexes as the column BOL, and
        // offering "Go to BOL" above "Bold" would put a destination where a verb was meant.
        // Requiring a row is what tells a word from an address.
        let names_a_cell = a1::parse(query)
            .is_ok_and(|reference| reference.start.row.is_some() && reference.start.col.is_some());
        if names_a_cell {
            out.push(Entry::target(
                format!("goto:{query}"),
                tr!("Go to {place}", place = query.to_uppercase()),
                "Go",
            ));
        }
        let lower = query.to_lowercase();
        for (name, expression) in self.app.names() {
            if name.to_lowercase().contains(&lower) {
                out.push(Entry::target(
                    format!("goto:{name}"),
                    format!("{name} — {expression}"),
                    "Name",
                ));
            }
        }
        for index in 0..self.app.sheet_count() {
            let Ok(name) = self.app.sheet_name(index) else {
                continue;
            };
            if index != self.sheet.get() && name.to_lowercase().contains(&lower) {
                out.push(Entry::target(
                    format!("goto:{name}."),
                    tr!("Sheet {name}", name = name),
                    "Go",
                ));
            }
        }
        out.truncate(6);
        out
    }

    // --- the function list ---

    /// What the palette offers for a query naming a function: its name or plain-English name
    /// contains the query (the `grind sheet functions --long` catalog), five rows at most. Picking
    /// one starts an edit seeded `=NAME(` with the caret at the first argument.
    pub fn functions(&self, query: &str) -> Vec<Entry> {
        let query = query.trim().to_uppercase();
        if query.chars().count() < 2 {
            return Vec::new();
        }
        grind_sheet::formula::funcs::catalog()
            .iter()
            .filter_map(|info| {
                let friendly = grind_sheet::formula::friendly::signature(info.name)
                    .map_or_else(|| info.name.to_owned(), |(head, _)| head);
                (info.name.to_uppercase().contains(&query)
                    || friendly.to_uppercase().contains(&query))
                .then(|| {
                    Entry::target(
                        format!("fn:{}", info.name),
                        format!("{friendly} — {}", info.brief),
                        grind_sheet::formula::funcs::category(info),
                    )
                })
            })
            .take(5)
            .collect()
    }

    // --- find and replace (`grind_sheet::find`) ---

    /// What the palette offers *after* the verbs: the cells holding the query. After, since a
    /// typed word is far more often a verb — `bold` must still put *Bold* first. Two characters at
    /// least; past what fits, the last row is all of them, stepped through with F3. This is the
    /// page's whole find UI, one box, and why Ctrl+F opens it: the browser's own find sees only
    /// the cells on screen.
    pub fn found(&self, query: &str) -> Vec<Entry> {
        const SHOWN: usize = 5;
        let query = query.trim();
        if query.chars().count() < 2 {
            return Vec::new();
        }
        let Ok(hits) = self.app.find(&Search::new(query)) else {
            return Vec::new();
        };
        let mut out: Vec<Entry> = hits
            .iter()
            .take(SHOWN)
            .map(|hit| {
                let text: String = hit.text.chars().take(60).collect();
                Entry::target(
                    format!("find:{}\n{query}", hit.address()),
                    format!("{} — {text}", hit.address()),
                    "Cell",
                )
            })
            .collect();
        if hits.len() > SHOWN {
            out.push(Entry::target(
                format!("find:\n{query}"),
                tr!(
                    "All {n} cells holding “{query}” — F3 steps through them",
                    n = hits.len(),
                    query = query
                ),
                "Find",
            ));
        }
        out
    }

    /// A cell picked from [`Ui::found`]: go there and remember the word, so F3 carries on.
    /// No address means "the first hit from here", which is the *All N cells* row.
    fn pick_found(&self, found: &str) {
        let Some((address, needle)) = found.split_once('\n') else {
            return;
        };
        needle.clone_into(&mut self.needle.borrow_mut());
        if address.is_empty() {
            self.find_step(Towards::Here);
        } else {
            self.go_to(address);
            self.say_where();
        }
    }

    /// F3 and Shift+F3: the next or previous cell holding the remembered word, across every
    /// sheet, wrapping at either end. The hits are asked for again each time, since the
    /// document may have changed since the last press.
    fn find_step(&self, towards: Towards) {
        let needle = self.needle.borrow().clone();
        if needle.is_empty() {
            return self.set_message(tr!("Nothing to find yet — Ctrl+F, then type").to_owned());
        }
        let hits = self.hits(&needle);
        let here = (self.sheet.get(), self.selection.get().active);
        let Some(index) = find::step(&hits, here, towards) else {
            return self.set_message(tr!("No cell holds “{needle}”", needle = needle));
        };
        let (sheet, pos) = hits[index];
        if sheet != self.sheet.get() {
            self.sheet.set(sheet);
            self.scroll.set(Pos::new(0, 0));
            self.freeze_offered.borrow_mut().clear();
            self.freeze_offering.set(false);
        }
        self.set_selection(Selection::at(pos));
        let _ = self.dom.focus_grid();
        self.set_message(tr!(
            "{at} of {count} · F3 next, Shift+F3 previous",
            at = index + 1,
            count = hits.len()
        ));
    }

    /// "3 of 7" for the cell the selection is on, after a jump that was not a step.
    fn say_where(&self) {
        let needle = self.needle.borrow().clone();
        let hits = self.hits(&needle);
        let here = (self.sheet.get(), self.selection.get().active);
        if let Some(index) = hits.iter().position(|hit| *hit == here) {
            self.set_message(tr!(
                "{at} of {count} · F3 next, Shift+F3 previous",
                at = index + 1,
                count = hits.len()
            ));
        }
    }

    fn hits(&self, needle: &str) -> Vec<(usize, Pos)> {
        self.app
            .find(&Search::new(needle))
            .map_or_default(|hits| hits.into_iter().map(|hit| (hit.sheet, hit.pos)).collect())
    }

    /// *Replace in every cell…* — two questions, then `App::replace` over every sheet in one
    /// undo step. Prompts rather than a form, the way *Rename this sheet…* already asks: this
    /// page has no dialog surface, and a replace is two words.
    fn replace(&self) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let offered = self.needle.borrow().clone();
        let Ok(Some(what)) = window.prompt_with_message_and_default(tr!("Replace what?"), &offered)
        else {
            return;
        };
        if what.is_empty() {
            return;
        }
        let Ok(Some(with)) =
            window.prompt_with_message_and_default(&tr!("Replace “{what}” with", what = what), "")
        else {
            return;
        };
        (*self.needle.borrow_mut()).clone_from(&what);
        match self
            .app
            .replace(&Search::new(what.as_str()), &with, RecalcMode::Document)
        {
            Ok(done) => self.set_message(done.sentence(&what, "Ctrl+Z")),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    // --- the code view ---

    /// The document as its projection, for the code view.
    pub fn project(&self) -> grind_sheet::projection::Projection {
        self.app.project()
    }

    /// Where the selection is, spelled the way the span map spells it — sheet-qualified,
    /// because two sheets have an `A1` and the map has to tell them apart.
    pub fn projection_address(&self) -> Option<String> {
        let name = self.app.sheet_name(self.sheet.get()).ok()?;
        Some(a1::format(Some(&name), self.selection.get().active))
    }

    /// What the document says about itself — the core's rules, nothing decided here.
    pub fn lint(&self) -> grind_core::lint::Report {
        self.app.lint(&grind_core::lint::Options::default())
    }

    /// The calculations *Find a calculation…* lists: a word asked for (empty for every one),
    /// and every formula `Calculation::matches` finds with it. `None` when the question was
    /// dismissed.
    pub fn find_calculations(&self) -> Option<Vec<grind_sheet::Calculation>> {
        let needle = Self::ask(
            tr!(
                "Find a calculation — a word in its formula, its address or a function it calls (empty lists every one)"
            ),
            "",
        )?;
        Some(
            self.app
                .calculations()
                .into_iter()
                .filter(|calc| calc.matches(&needle))
                .collect(),
        )
    }

    /// Select whatever a code-view line projects. A **sheet's own name** is checked first: a bare
    /// name is also a cell address (`Sheet1` is column `SHEET`, row 1), and `sheet Sales {` should
    /// open the sheet.
    pub fn select_projected(&self, address: &str) {
        match a1::sheet(&self.app, address) {
            Ok(_) => self.go_to(&format!("{address}.")),
            Err(_) => self.go_to(address),
        }
    }

    // --- spelling ---

    /// The first misspelt word in the active cell, while it is not being edited.
    pub fn misspelt_here(&self) -> Option<grind_sheet::spell::Misspelling> {
        if self.editing.get() {
            return None;
        }
        let at = self.selection.get().active;
        let all = self
            .app
            .misspellings(Some(self.sheet.get()), Some((at, at)));
        all.ok()?.into_iter().next()
    }

    /// The palette's spelling rows for the active cell's misspelt word; empty without one.
    fn spelling_entries(&self, query: &str) -> Vec<Entry> {
        let Some(wrong) = self.misspelt_here() else {
            return Vec::new();
        };
        crate::spelling::offers(&wrong.word, &self.app.suggest(&wrong.word), query)
    }

    /// The same for the right-click menu.
    fn spelling_rows(&self) -> Vec<Row> {
        self.misspelt_here().map_or_default(|wrong| {
            crate::spelling::rows(&wrong.word, self.app.suggest(&wrong.word))
        })
    }

    /// Replace the active cell's misspelt word with the `n`th suggestion — one undo step, the
    /// cell staying text (`App::correct`).
    pub fn fix_misspelt(&self, n: usize) {
        let Some(wrong) = self.misspelt_here() else {
            return self.set_message(tr!("No misspelt word here").to_owned());
        };
        let Some(with) = self.app.suggest(&wrong.word).into_iter().nth(n) else {
            return self.set_message(tr!(
                "No suggestion {n} for {word}",
                n = n + 1,
                word = wrong.word
            ));
        };
        let said = match self
            .app
            .correct(wrong.sheet, wrong.pos, wrong.offset, &wrong.word, &with)
        {
            Ok(_) => format!("{} \u{2192} {with}", wrong.word),
            Err(error) => error.to_string(),
        };
        self.set_message(said);
    }

    /// Select the next cell with a misspelt word, in reading order across every sheet, wrapping
    /// round — and say what it might have been.
    pub fn next_misspelling(&self) {
        let Ok(all) = self.app.misspellings(None, None) else {
            return;
        };
        let here = (self.sheet.get(), self.selection.get().active);
        let key = |m: &grind_sheet::spell::Misspelling| (m.sheet, m.pos.row, m.pos.col);
        let after =
            |m: &&grind_sheet::spell::Misspelling| key(m) > (here.0, here.1.row, here.1.col);
        let Some(wrong) = all.iter().find(after).or_else(|| all.first()) else {
            return self.set_message(tr!("Nothing is misspelt").to_owned());
        };
        if wrong.sheet != self.sheet.get() {
            self.sheet.set(wrong.sheet);
            self.scroll.set(Pos::new(0, 0));
            self.freeze_offered.borrow_mut().clear();
            self.freeze_offering.set(false);
        }
        self.set_selection(Selection::at(wrong.pos));
        let suggestions: Vec<String> = self.app.suggest(&wrong.word).into_iter().take(3).collect();
        self.set_message(if suggestions.is_empty() {
            tr!("{word} — no suggestion", word = wrong.word)
        } else {
            format!("{} \u{2014} {}", wrong.word, suggestions.join(", "))
        });
    }

    /// Go where an address says. A trailing dot is a *sheet* with no cell — `Data.` means
    /// "that sheet, wherever I was" — which is the one spelling `a1` already refuses and the
    /// palette needs.
    fn go_to(&self, where_: &str) {
        if !self.settled() {
            let _ = self.focus();
            return;
        }
        if let Some(name) = where_.strip_suffix('.') {
            match a1::sheet(&self.app, name) {
                Ok(index) => {
                    let _ = self.switch_to(index);
                }
                Err(error) => self.set_message(error.to_string()),
            }
            return;
        }
        // A defined name resolves through the same parser a formula's reference does, so
        // `Totals` goes wherever the document says it is.
        let expression = self
            .app
            .names()
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(where_))
            .map(|(_, expression)| expression);
        let address = expression.as_deref().unwrap_or(where_);
        let parsed = if address.starts_with('[') {
            a1::parse_bracketed(address)
        } else {
            a1::parse(address)
        };
        let Ok(reference) = parsed else {
            return self.set_message(tr!("{place} is not an address", place = where_));
        };
        match a1::resolve_in(&self.app, self.sheet.get(), &reference) {
            Ok((sheet, start, end)) => {
                if sheet != self.sheet.get() {
                    self.sheet.set(sheet);
                    self.scroll.set(Pos::new(0, 0));
                    self.freeze_offered.borrow_mut().clear();
                    self.freeze_offering.set(false);
                }
                self.set_selection(Selection {
                    anchor: end,
                    active: start,
                });
                let _ = self.dom.focus_grid();
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    // --- formatting ---

    /// The selected rectangle, as the two corners every `App` call over a range takes.
    fn rect(&self) -> (Pos, Pos) {
        self.selection.get().rect()
    }

    /// Read the active cell's style, change one field, write the whole rectangle. `App::set_style`
    /// replaces, so the merge is here, from the cell under the cursor; `write` is one of
    /// `grind_sheet::format`'s, which answer `None` for a style that sets nothing, leaving no
    /// empty `style:style`.
    fn merge_style(&self, write: impl Fn(&CellStyle) -> Option<CellStyle>) {
        let style = self
            .app
            .style_at(self.sheet.get(), self.selection.get().active)
            .ok()
            .flatten()
            .unwrap_or_default();
        self.set_style_of_selection(write(&style));
    }

    fn set_style_of_selection(&self, style: Option<CellStyle>) {
        let (start, end) = self.rect();
        if let Err(error) = self.app.style_shown(self.sheet.get(), start, end, style) {
            self.set_message(error.to_string());
        }
    }

    fn set_format_of_selection(&self, format: Option<numfmt::Format>) {
        let (start, end) = self.rect();
        if let Err(error) = self.app.format_shown(self.sheet.get(), start, end, format) {
            self.set_message(error.to_string());
        }
    }

    /// What the active cell would show under the number-format command `id` — the palette row's
    /// live sample, `App::shown_as` and nothing written. `None` for a command that is not a
    /// preset, or for an empty cell.
    pub fn number_sample(&self, id: &str) -> Option<String> {
        let format = preset_of(id)?;
        let (sheet, at) = (self.sheet.get(), self.selection.get().active);
        self.app
            .shown_as(sheet, at, format.as_ref())
            .ok()
            .filter(|shown| !shown.is_empty())
    }

    /// More or fewer decimal places — `grind_sheet::format::stepped`, which keeps the cell's kind
    /// and starts a plain cell from the decimals it shows. A date, text or a format the presets
    /// cannot spell has none to step, and nothing is written.
    fn step_decimals(&self, by: i8) {
        let (sheet, at) = (self.sheet.get(), self.selection.get().active);
        let current = self.app.format_at(sheet, at).ok().flatten();
        let shown = self.app.value_text(sheet, at).unwrap_or_default();
        let shown = format::decimals_shown(&shown, self.app.locale().as_ref());
        if let Some(stepped) = format::stepped(current.as_ref(), by, shown, None) {
            self.set_format_of_selection(Some(stepped));
        }
    }

    /// *Group thousands* — the separator on, or off when the active cell has it
    /// (`format::grouped`), from what the cell shows when it has no format.
    fn group_thousands(&self) {
        let (sheet, at) = (self.sheet.get(), self.selection.get().active);
        let current = self.app.format_at(sheet, at).ok().flatten();
        let shown = self.app.value_text(sheet, at).unwrap_or_default();
        let shown = format::decimals_shown(&shown, self.app.locale().as_ref());
        match format::grouped(current.as_ref(), shown, None) {
            Some(grouped) => self.set_format_of_selection(Some(grouped)),
            None => self.set_message(
                tr!("Only a number, a percentage or a currency has thousands to group").to_owned(),
            ),
        }
    }

    /// A colour picked from the swatch grid — `"color"` for the text, `"fill"` for behind it.
    pub fn set_color(&self, target: &str, hex: Option<String>) {
        match target {
            "color" => self.merge_style(|s| format::coloured(s, false, hex.clone())),
            "fill" => self.merge_style(|s| format::coloured(s, true, hex.clone())),
            _ => {}
        }
    }

    /// Show what the active cell already is, on the tool row.
    pub fn refresh_tools(&self) -> Result<(), JsValue> {
        let document = &self.dom.document;
        let at = self.selection.get().active;
        let style = self
            .app
            .style_at(self.sheet.get(), at)
            .ok()
            .flatten()
            .unwrap_or_default();
        for (id, toggle) in [
            ("s-bold", Toggle::Bold),
            ("s-italic", Toggle::Italic),
            ("s-underline", Toggle::Underline),
            ("s-strike", Toggle::Strike),
            ("s-wrap", Toggle::Wrap),
            ("s-align-left", Toggle::AlignStart),
            ("s-align-center", Toggle::AlignCenter),
            ("s-align-right", Toggle::AlignEnd),
        ] {
            set_pressed(document, id, toggle.is_on(&style));
        }
        set_swatch(document, "s-color-bar", style.color.as_deref());
        set_swatch(document, "s-fill-bar", style.background.as_deref());

        // The format `<select>` shows the preset the cell's format is, and General for anything
        // the presets cannot spell — choosing a preset would overwrite a format the document
        // brought.
        let format = self.app.format_at(self.sheet.get(), at).ok().flatten();
        set_select(document, "s-format", &named_format(format.as_ref()));
        Ok(())
    }

    // --- the clipboard ---

    /// The selection as tab-separated text (`grind_sheet::clip`): each cell's *input* text, so a
    /// formula copies as a formula and `paste_text` feeds it back to `App::enter_range`
    /// losslessly.
    pub fn clipboard_text(&self) -> Option<String> {
        let (start, end) = self.rect();
        let text = grind_sheet::clip::rect_text(
            &self.app,
            self.sheet.get(),
            start,
            end,
            App::input_text,
            "\n",
        );
        Some(text)
    }

    /// The selection as an HTML table of what it shows, beside [`Self::clipboard_text`].
    pub fn clipboard_html(&self) -> String {
        let (start, end) = self.rect();
        grind_sheet::clip::rect_html(&self.app, self.sheet.get(), start, end)
    }

    /// The selection as it is *shown* — a formula's formatted result rather than its source
    /// (`App::value_text`), for pasting into something that is not a spreadsheet.
    pub fn value_text(&self) -> String {
        let (start, end) = self.rect();
        grind_sheet::clip::rect_text(
            &self.app,
            self.sheet.get(),
            start,
            end,
            App::value_text,
            "\n",
        )
    }

    /// The cell the selection grew from into the whole selection, references shifted — one
    /// `App::fill_shown`.
    fn fill_across(&self) {
        let (start, end) = self.rect();
        match self.app.fill_shown(
            self.sheet.get(),
            // The cell the selection grew from, which is the one somebody means.
            self.selection.get().anchor,
            start,
            end,
            RecalcMode::Document,
        ) {
            Ok(outcome) => self.set_message(tr_n!(
                "Filled {count} cell",
                "Filled {count} cells",
                outcome.cells
            )),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// Every formula in the selection dropped, each cell keeping the value it last computed.
    fn formula_to_value(&self) {
        let (start, end) = self.rect();
        match grind_sheet::verbs::formulas_to_values(&self.app, self.sheet.get(), start, end) {
            Ok(0) => self.set_message(tr!("There was no formula in the selection").to_owned()),
            Ok(n) => self.set_message(tr_n!(
                "{count} formula is a plain value now",
                "{count} formulas are plain values now",
                n
            )),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// The selection continued to `to`, a series where it defines one (`App::extend_shown`), and
    /// selected with what it filled.
    fn fill_to(&self, to: Pos) {
        let sheet = self.sheet.get();
        let (start, end) = self.selection.get().rect();
        match self
            .app
            .extend_shown(sheet, start, end, to, RecalcMode::Document)
        {
            Ok(outcome) if outcome.cells > 0 => {
                self.set_selection(Selection {
                    anchor: Pos::new(start.row.min(to.row), start.col.min(to.col)),
                    active: Pos::new(end.row.max(to.row), end.col.max(to.col)),
                });
                self.set_message(tr_n!(
                    "Filled {count} cell — Ctrl+Z takes it back",
                    "Filled {count} cells — Ctrl+Z takes it back",
                    outcome.cells
                ));
            }
            Ok(_) => self.set_message(String::new()),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// The fill handle double-clicked: down as far as the filled column beside it goes
    /// (`nav::fill_down_to`).
    fn fill_down_beside(&self) {
        let sheet = self.sheet.get();
        let (start, end) = self.selection.get().rect();
        let (rows, _) = self.app.used_extent(sheet).unwrap_or((0, 0));
        match grind_sheet::nav::fill_down_to(
            start,
            end,
            rows,
            grind_sheet::nav::occupied(&self.app, sheet),
        ) {
            Some(to) => self.fill_to(to),
            None => self.set_message(tr!("Nothing beside the selection to fill along").to_owned()),
        }
    }

    /// Paste Special: `text` transposed at the active cell, or its numbers combined with the
    /// cells under the selection (`App::paste_operation_shown`), a whole row or column cut to the part
    /// in use. One undo step either way.
    pub fn paste_special(&self, text: &str, how: Special) {
        let rows = grind_sheet::clip::parse_rows(text);
        if rows.is_empty() {
            return;
        }
        let sheet = self.sheet.get();
        let done = match how {
            Special::Transposed => {
                return self.paste_rows(&grind_sheet::clip::transpose(&rows));
            }
            Special::Combined(operation) => {
                let used = self.app.used_extent(sheet).unwrap_or((0, 0));
                let (start, end) = grind_sheet::nav::target(self.selection.get(), used);
                self.app.paste_operation_shown(
                    sheet,
                    start,
                    end,
                    &rows,
                    operation,
                    RecalcMode::Document,
                )
            }
        };
        self.set_message(match done {
            Ok(outcome) => tr_n!(
                "Pasted into {count} cell — Ctrl+Z takes it back",
                "Pasted into {count} cells — Ctrl+Z takes it back",
                outcome.cells
            ),
            Err(error) => error.to_string(),
        });
    }

    /// Tab-separated text, entered as a rectangle from the active cell — one undo step,
    /// because `App::paste_shown` is one action.
    /// The clipboard's text, or its HTML table, as `grind_sheet::clip::pasted` chooses — display
    /// syntax back to ODF's, without which a formula copied here pasted back as `#NAME?`.
    pub fn paste_text(&self, text: &str, html: Option<&str>) {
        self.paste_rows(&grind_sheet::clip::pasted(Some(text), html));
    }

    /// Enter what the last entry may have been meant as (`App::entry_offer`).
    fn reread(&self) {
        self.set_message(match self.app.take_entry_offer(RecalcMode::Document) {
            Some(Err(error)) => error.to_string(),
            Some(Ok(_)) => String::new(),
            None => tr!("The last entry is not a date or a number kept as text.").to_owned(),
        });
    }

    fn paste_rows(&self, rows: &[Vec<String>]) {
        if rows.is_empty() {
            return;
        }
        let anchor = self.selection.get().active;
        match self
            .app
            .paste_shown(self.sheet.get(), anchor, rows, RecalcMode::Document)
        {
            Ok((outcome, last)) => {
                // The pasted rectangle is selected, with the *active* cell back where the
                // paste started: what was just pasted is highlighted, and the next thing
                // typed replaces its first cell rather than its last.
                self.set_selection(Selection {
                    anchor: last,
                    active: anchor,
                });
                self.set_message(outcome.note(self.app.locale().as_ref()).unwrap_or_else(|| {
                    tr_n!("Pasted {count} cell", "Pasted {count} cells", outcome.cells)
                }));
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    pub fn is_editing(&self) -> bool {
        self.editing.get()
    }

    // --- the workbook ---

    fn add_sheet(&self) {
        let name = self.app.fresh_sheet_name();
        match self.app.add_sheet(&name) {
            Ok(index) => {
                let _ = self.switch_to(index);
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// `window.prompt` rather than a dialog of this shell's own: it is one line of input, the
    /// browser already has one, and a modal built here would be a second thing to keep
    /// accessible for no gain.
    fn rename_sheet(&self) {
        let sheet = self.sheet.get();
        let Ok(current) = self.app.sheet_name(sheet) else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(Some(name)) = window.prompt_with_message_and_default(tr!("Sheet name"), &current)
        else {
            return;
        };
        // A rename carries every formula, named expression and chart range that named the sheet,
        // in one undo step; saying how many makes the edit visible.
        match self.app.rename_sheet(sheet, name.trim()) {
            Ok(0) => {}
            Ok(rewritten) => self.set_message(tr_n!(
                "{count} reference rewritten",
                "{count} references rewritten",
                rewritten
            )),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    fn delete_sheet(&self) {
        let sheet = self.sheet.get();
        let name = self.app.sheet_name(sheet).unwrap_or_default();
        match self.app.remove_sheet(sheet) {
            Ok(()) => {
                let _ = self.switch_to(sheet.saturating_sub(1));
                self.set_message(tr!("Deleted “{name}” — Ctrl+Z brings it back", name = name));
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// This sheet loses its tab, and the nearest one still shown is shown.
    fn hide_sheet(&self) {
        let sheet = self.sheet.get();
        let name = self.app.sheet_name(sheet).unwrap_or_default();
        match self.app.set_sheet_hidden(sheet, true) {
            Ok(()) => {
                let shown = |i: &usize| !self.app.sheet_hidden(*i).unwrap_or(true);
                let next = (sheet + 1..self.app.sheet_count())
                    .find(shown)
                    .or_else(|| (0..sheet).rev().find(shown))
                    .unwrap_or(0);
                let _ = self.switch_to(next);
                self.set_message(tr!("Hid “{name}” — Ctrl+Z brings it back", name = name));
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// Ask which hidden sheet to show, by name, show it and go to it.
    fn show_sheet(&self) {
        let hidden: Vec<String> = (0..self.app.sheet_count())
            .filter(|&i| self.app.sheet_hidden(i).unwrap_or(false))
            .filter_map(|i| self.app.sheet_name(i).ok())
            .collect();
        let Some(first) = hidden.first() else {
            return self.set_message(tr!("No sheet is hidden").to_owned());
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let question = tr!(
            "Show which sheet? Hidden: {sheets}",
            sheets = hidden.join(", ")
        );
        let Ok(Some(name)) = window.prompt_with_message_and_default(&question, first) else {
            return;
        };
        let shown = grind_sheet::a1::sheet(&self.app, name.trim())
            .and_then(|sheet| self.app.set_sheet_hidden(sheet, false).map(|()| sheet));
        match shown {
            Ok(sheet) => {
                let _ = self.switch_to(sheet);
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// Change what the sheet prints by the selection, and say what `verb` says of it.
    fn say_printed(&self, verb: fn(&App, usize, Selection) -> grind_sheet::Result<String>) {
        let said = verb(&self.app, self.sheet.get(), self.selection.get());
        self.set_message(said.unwrap_or_else(|error| error.to_string()));
    }

    /// Freeze the rows above the active cell and the columns left of it, or lift the freeze a
    /// sheet has.
    fn toggle_freeze(&self) {
        let at = self.selection.get().active;
        if let Err(why) = grind_sheet::verbs::toggle_freeze(&self.app, self.sheet.get(), at) {
            self.set_message(why);
        }
    }

    /// What made the error in the one selected cell, and where that is.
    fn error_cause(&self) -> Option<(String, usize, Pos)> {
        grind_sheet::place::error_cause(&self.app, self.sheet.get(), self.selection.get())
    }

    /// The selection to the cell that made the selected cell's error.
    fn go_to_cause(&self) {
        let Some((_, sheet, pos)) = self.error_cause() else {
            return self.set_message(tr!("No traced cause for this cell").to_owned());
        };
        if sheet != self.sheet.get() {
            let _ = self.switch_to(sheet);
        }
        self.set_selection(Selection::at(pos));
    }

    /// Freeze row 1 of the active sheet while keeping any frozen columns.
    fn freeze_first_row(&self) {
        match grind_sheet::verbs::freeze_first_row(&self.app, self.sheet.get()) {
            Ok(()) => {
                self.freeze_offering.set(false);
                self.set_message(String::new());
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// Ctrl+A: the island around the active cell, then everything the sheet uses.
    fn select_all(&self) {
        self.set_selection(grind_sheet::nav::all(
            &self.app,
            self.sheet.get(),
            self.selection.get(),
        ));
    }

    /// Replicate each column's top cell down the selection, or each row's left cell across it.
    fn fill(&self, down: bool) {
        let (sheet, selection) = (self.sheet.get(), self.selection.get());
        self.set_message(
            match grind_sheet::verbs::fill(&self.app, sheet, selection, down) {
                Ok(cells) => tr_n!("Filled {count} cell", "Filled {count} cells", cells),
                Err(why) => why,
            },
        );
    }

    /// The summary, clicked: its number on the clipboard.
    fn copy_total(&self) {
        let (start, end) = self.selection.get().rect();
        let Some(number) = grind_sheet::inspect::copied(&self.app, self.sheet.get(), start, end)
        else {
            return self.set_message(tr!("Nothing in the selection to add up").to_owned());
        };
        let Some(clipboard) = crate::clipboard() else {
            return self
                .set_message(tr!("The browser's clipboard is not available here").to_owned());
        };
        let _ = clipboard.write_text(&number);
        self.set_message(tr!("Copied {number}", number = number));
    }

    /// Each selected column's total in the row under the selection, which is then selected.
    fn insert_total(&self, total: grind_sheet::inspect::Total) {
        let (start, end) = self.selection.get().rect();
        match grind_sheet::inspect::insert_below(&self.app, self.sheet.get(), start, end, total) {
            Ok(Some(at)) => self.set_selection(Selection::at(at)),
            Ok(None) => self.set_message(tr!("Nothing in the selection to add up").to_owned()),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// The selection, or the table around the cursor, by the cursor's column, a heading row kept in
    /// place (`grind_sheet::nav::sort`); the sorted range ends up selected.
    fn sort(&self, descending: bool) {
        let sheet = self.sheet.get();
        match grind_sheet::nav::sort(&self.app, sheet, self.selection.get(), descending) {
            // It says itself, with Undo, at the next paint.
            Ok(sorted) => self.set_selection(sorted),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// Store an open edit, and answer whether none is left open — a formula that will not parse
    /// stays, and the cells under it must not move.
    pub fn settled(&self) -> bool {
        if self.editing.get()
            && let Err(error) = self.commit(None)
        {
            web_sys::console::error_1(&error);
        }
        !self.editing.get()
    }

    /// Whether an open edit holds something its cell does not.
    pub fn is_typed_in(&self) -> bool {
        let stored = || {
            self.app
                .input_text(self.sheet.get(), self.selection.get().active)
        };
        self.editing.get() && stored().unwrap_or_default() != self.dom.formula.value()
    }

    /// Empty rows or columns on `side` of the selection (`nav::insert`), which moves onto them.
    fn insert_lines(&self, side: nav::Dir) {
        if !self.settled() {
            return;
        }
        let selection = self.selection.get();
        match nav::insert(&self.app, self.sheet.get(), selection, side) {
            Ok(inserted) => {
                self.set_selection(inserted);
                let (start, end) = inserted.rect();
                self.set_message(match side {
                    nav::Dir::Up | nav::Dir::Down => tr_n!(
                        "Inserted {count} row",
                        "Inserted {count} rows",
                        (end.row - start.row + 1) as usize
                    ),
                    nav::Dir::Left | nav::Dir::Right => tr_n!(
                        "Inserted {count} column",
                        "Inserted {count} columns",
                        (end.col - start.col + 1) as usize
                    ),
                });
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// The selected rows (or with `cols`, columns) taken away, every reference following.
    fn delete_lines(&self, cols: bool) {
        if !self.settled() {
            return;
        }
        let sheet = self.sheet.get();
        let (start, end) = self.selection.get().rect();
        let done = if cols {
            let count = end.col - start.col + 1;
            self.app.delete_cols(sheet, start.col, count)
        } else {
            let count = end.row - start.row + 1;
            self.app.delete_rows(sheet, start.row, count)
        };
        if let Err(error) = done {
            self.set_message(error.to_string());
        }
    }

    /// Merge the selection into one cell, or take every merge in it away — `grind sheet merge`'s
    /// twin, one undo step either way.
    fn merge(&self, merge: bool) {
        let sheet = self.sheet.get();
        // A whole row or column is cut to the part in use, as every verb over one is.
        let selection = self.selection.get();
        let used = self.app.used_extent(sheet).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(selection, used);
        let said = if merge {
            match self.app.merge(sheet, start, end) {
                Ok(_) => {
                    self.set_selection(Selection::at(start));
                    tr!("Merged — what the other cells held is kept, out of sight").to_owned()
                }
                Err(error) => error.to_string(),
            }
        } else {
            match self.app.unmerge(sheet, start, end) {
                Ok(0) => tr!("Nothing here is merged").to_owned(),
                Ok(n) => tr_n!("Unmerged {count} range", "Unmerged {count} ranges", n),
                Err(error) => error.to_string(),
            }
        };
        self.set_message(said);
    }

    /// Zoom by a factor, within the range where text is still text and a grid still a grid.
    fn zoom_by(&self, factor: f64) {
        self.zoom_to(self.zoom.get() * factor);
    }

    /// Set the zoom (25%–400%) and draw again. `CSS zoom` on the table and on the layer the charts
    /// float in, so both scale about the same corner and a chart stays over the cells it covers.
    fn zoom_to(&self, zoom: f64) {
        let zoom = look::within_zoom(zoom);
        self.zoom.set(zoom);
        for element in [
            self.dom.cols.parent_element(),
            Some(self.dom.charts.clone().into()),
        ]
        .into_iter()
        .flatten()
        {
            if let Ok(element) = element.dyn_into::<HtmlElement>() {
                let _ = element.style().set_property("zoom", &format!("{zoom:.3}"));
            }
        }
        self.set_message(format!("Zoom {:.0}%", zoom * 100.0));
        self.request_repaint();
    }

    /// A column let go: its width is written once, in the document's own unit, as one undo step.
    /// A press and release with no drag between them is a click on the edge, not a new width.
    fn size_column(&self, sizing: Sizing) {
        if (sizing.now - sizing.width).abs() < 0.5 {
            return;
        }
        let width = grind_sheet::style::mm_length(sizing.now / PX_PER_MM);
        if let Err(error) =
            self.app
                .set_col_width(self.sheet.get(), sizing.col..sizing.col + 1, Some(width))
        {
            self.set_message(error.to_string());
        }
        self.request_repaint();
    }

    /// A window prompt, or `None` when there is no window or the question was cancelled.
    fn ask(message: &str, default: &str) -> Option<String> {
        web_sys::window()?
            .prompt_with_message_and_default(message, default)
            .ok()
            .flatten()
    }

    /// *Row height…* / *Column width…* — a length (`2.5cm`, `1in`, `64pt`), set on every selected
    /// row or column in one undo step; empty puts the default back. `App` checks the length.
    fn track_size(&self, rows: bool) {
        let Some(answer) = Self::ask(
            if rows {
                tr!("Row height — 2.5cm, 1in or 64pt; empty for the default")
            } else {
                tr!("Column width — 2.5cm, 1in or 64pt; empty for the default")
            },
            "",
        ) else {
            return;
        };
        let size = Some(answer.trim().to_owned()).filter(|size| !size.is_empty());
        let selection = self.selection.get();
        let result = if rows {
            self.app
                .set_row_height(self.sheet.get(), grind_sheet::verbs::rows(selection), size)
        } else {
            self.app
                .set_col_width(self.sheet.get(), grind_sheet::verbs::cols(selection), size)
        };
        self.set_message(match result {
            Ok(0) => tr!("That was the size already").to_owned(),
            Ok(n) if rows => tr_n!(
                "Resized {count} row — Ctrl+Z takes it back",
                "Resized {count} rows — Ctrl+Z takes it back",
                n
            ),
            Ok(n) => tr_n!(
                "Resized {count} column — Ctrl+Z takes it back",
                "Resized {count} columns — Ctrl+Z takes it back",
                n
            ),
            Err(error) => error.to_string(),
        });
    }

    /// *Fit column width to text*, *Fit row height to content* and *Fit content to cells* — each
    /// selected column as wide as what it holds, estimated in CSS pixels (`layout::fit_plan`),
    /// the selected rows back to their content, or both over the sheet, where a row keeps a height
    /// its text suits; one `App::fit`, one undo step.
    fn fit(&self, cols: bool, rows: bool, whole: bool) {
        let sheet = self.sheet.get();
        let selection = self.selection.get();
        let plan = match (cols, rows, whole) {
            (_, _, true) => layout::fit_plan(
                &self.app,
                sheet,
                (grind_sheet::fit::all_columns(&self.app, sheet), 0..u32::MAX),
            ),
            (true, _, false) => layout::fit_plan(
                &self.app,
                sheet,
                (
                    grind_sheet::fit::columns_in_use(
                        &self.app,
                        sheet,
                        grind_sheet::verbs::cols(selection),
                    ),
                    0..0,
                ),
            ),
            (false, _, false) => {
                grind_sheet::fit::Plan::rows(&self.app, sheet, &grind_sheet::verbs::rows(selection))
            }
        };
        match self.app.fit(sheet, plan) {
            Ok(0) => self.set_message(tr!("Already fitted").to_owned()),
            Ok(_) => {}
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// *Link this cell…* — where the active cell's text links to; emptied, it is plain text.
    fn edit_link(&self) {
        let (sheet, at) = (self.sheet.get(), self.selection.get().active);
        let was = grind_sheet::verbs::link_at(&self.app, sheet, at).unwrap_or_default();
        let ask = tr!(
            "Link {cell}: a web or mail address, or #Sheet1.A1 for a cell",
            cell = a1::format(None, at)
        );
        let Some(address) = Self::ask(&ask, &was) else {
            return;
        };
        let said = grind_sheet::verbs::link_on(&self.app, sheet, at, &address);
        self.set_message(said.map_or_else(|error| error.to_string(), str::to_owned));
        self.request_repaint();
    }

    /// Follow the link of the cell at `at` (`place::follow`): to its cells, or in a tab of its own
    /// that is told nothing of this one. Whether the cell has one.
    fn follow_link(&self, at: Pos) -> bool {
        use grind_sheet::place::Goes;
        match grind_sheet::place::follow(&self.app, self.sheet.get(), at) {
            None => return false,
            Some(Err(why)) => self.set_message(why),
            Some(Ok(Goes::Here(sheet, selection))) => {
                if sheet != self.sheet.get()
                    && let Err(error) = self.switch_to(sheet)
                {
                    web_sys::console::error_1(&error);
                }
                self.set_selection(selection);
            }
            Some(Ok(Goes::Out(address))) => {
                let opened = web_sys::window().map(|window| {
                    window.open_with_url_and_target_and_features(
                        &address,
                        "_blank",
                        "noopener,noreferrer",
                    )
                });
                if let Some(Err(error)) = opened {
                    web_sys::console::error_1(&error);
                }
            }
        }
        true
    }

    /// *Comment on this cell…* — the text of the comment there, or of a new one; emptied, the
    /// comment goes.
    fn edit_comment(&self) {
        let (sheet, at) = (self.sheet.get(), self.selection.get().active);
        let was = grind_sheet::verbs::comment_at(&self.app, sheet, at);
        let address = a1::format(None, at);
        let was = was.map_or_default(|comment| comment.text);
        let Some(text) = Self::ask(&tr!("Comment on {address}", address = address), &was) else {
            return;
        };
        let said = grind_sheet::verbs::comment_on(&self.app, sheet, at, &text);
        self.set_message(said.map_or_else(|error| error.to_string(), str::to_owned));
        self.request_repaint();
    }

    /// *Define a name for the selection…* — sheet-qualified so it means the same place from every
    /// sheet (`grind_sheet::verbs::name_target`), read the way `grind sheet name` reads one.
    fn define_name(&self) {
        let sheet = self.app.sheet_name(self.sheet.get()).unwrap_or_default();
        let target = grind_sheet::verbs::name_target(&sheet, self.selection.get());
        let Some(name) = Self::ask(&tr!("A name for {target}", target = target), "") else {
            return;
        };
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let result = grind_sheet::a1::definition(&self.app, &target)
            .and_then(|expression| self.app.set_name(name, &expression));
        self.set_message(match result {
            Ok(()) => tr!("“{name}” now means {target}", name = name, target = target),
            Err(error) => error.to_string(),
        });
    }

    /// *Rename a name…* — every formula and every other name that uses it comes with it, in one
    /// undo step (`App::rename_name`, §6.5).
    fn rename_name(&self) {
        let Some(from) = Self::ask(tr!("Rename which name?"), "") else {
            return;
        };
        let Some(to) = Self::ask(&tr!("Rename “{name}” to", name = from.trim()), from.trim())
        else {
            return;
        };
        self.set_message(match self.app.rename_name(from.trim(), to.trim()) {
            Ok(n) => tr_n!(
                "Renamed — {count} use rewritten",
                "Renamed — {count} uses rewritten",
                n
            ),
            Err(error) => error.to_string(),
        });
    }

    /// *Inline a name into its uses…* — the name's definition written where it is used, and the
    /// name deleted, in one undo step (`App::inline_name`, §6.5).
    fn inline_name(&self) {
        let Some(name) = Self::ask(tr!("Inline which name?"), "") else {
            return;
        };
        self.set_message(match self.app.inline_name(name.trim()) {
            Ok(n) => tr_n!(
                "Inlined — {count} use rewritten, the name is gone",
                "Inlined — {count} uses rewritten, the name is gone",
                n
            ),
            Err(error) => error.to_string(),
        });
    }

    /// *Delete a name…* — the definition only; formulas that used it will say `#NAME?`.
    fn delete_name(&self) {
        let Some(name) = Self::ask(tr!("Delete which name?"), "") else {
            return;
        };
        self.set_message(if self.app.clear_name(name.trim()) {
            tr!("“{name}” deleted", name = name.trim())
        } else {
            tr!("There is no name “{name}”", name = name.trim())
        });
    }

    /// *Conditional format for the selection…* — the condition, written for the selection's
    /// first cell, then the look, by its word (`grind_sheet::rule::add_from_input`).
    fn add_rule(&self) {
        use grind_sheet::rule::{self, Look};
        let (start, end) = self.rect();
        let range = rule::range_hint(start, end);
        let Some(condition) = Self::ask(
            &tr!(
                "Draw {range} differently where this is true (written for its first cell)",
                range = range
            ),
            &rule::condition_hint(start),
        ) else {
            return;
        };
        let words: Vec<&str> = Look::ALL.iter().map(|look| look.word()).collect();
        let Some(word) = Self::ask(
            &tr!("Draw it how? {looks}", looks = words.join(", ")),
            Look::RedFill.word(),
        ) else {
            return;
        };
        let Some(look) = Look::from_word(&word) else {
            return self.set_message(tr!(
                "“{look}” is not a look — one of {looks}",
                look = word.trim(),
                looks = words.join(", ")
            ));
        };
        self.set_message(
            match rule::add_from_input(&self.app, self.sheet.get(), &range, &condition, look) {
                Ok((_, index)) => tr!(
                    "Rule {n} added: {rule} — Ctrl+Z takes it back",
                    n = index + 1,
                    rule = look.label()
                ),
                Err(error) => error,
            },
        );
    }

    /// *Remove a conditional format…* — the sheet's rules listed in the prompt, one taken away by
    /// its number. The first touching the selection is offered.
    fn remove_rule(&self) {
        use grind_sheet::rule;
        let sheet = self.sheet.get();
        let rules = self.app.rules(sheet).unwrap_or_default();
        if rules.is_empty() {
            return self.set_message(tr!("This sheet has no conditional formats").to_owned());
        }
        let (start, end) = self.rect();
        let listed: Vec<String> = rules
            .iter()
            .enumerate()
            .map(|(index, r)| format!("{}. {}", index + 1, rule::summary(r).replace('\t', "  ")))
            .collect();
        let offered = rules
            .iter()
            .position(|r| r.touches(start, end))
            .map_or(String::new(), |index| (index + 1).to_string());
        let Some(answer) = Self::ask(
            &tr!("Remove which rule?\n{rules}", rules = listed.join("\n")),
            &offered,
        ) else {
            return;
        };
        self.set_message(match answer.trim().parse::<usize>() {
            Ok(n) if (1..=rules.len()).contains(&n) => match self.app.remove_rule(sheet, n - 1) {
                Ok(_) => tr!("Rule {n} removed — Ctrl+Z brings it back", n = n),
                Err(error) => error.to_string(),
            },
            _ => tr!("There is no rule “{rule}”", rule = answer.trim()),
        });
    }

    /// *Remove conditional formats from the selection* — every rule touching it, one undo step.
    fn clear_rules(&self) {
        let sheet = self.sheet.get();
        let rules = self.app.rules(sheet).unwrap_or_default();
        let (start, end) = self.rect();
        let kept: Vec<_> = rules
            .iter()
            .filter(|r| !r.touches(start, end))
            .cloned()
            .collect();
        let dropped = rules.len() - kept.len();
        self.set_message(match dropped {
            0 => tr!("No conditional format touches the selection").to_owned(),
            n => match self.app.set_rules(sheet, kept) {
                Ok(()) => tr_n!(
                    "{count} rule removed — Ctrl+Z brings it back",
                    "{count} rules removed — Ctrl+Z brings them back",
                    n
                ),
                Err(error) => error.to_string(),
            },
        });
    }

    /// *Insert a chart from the selection* — `grind_sheet::verbs::insert_chart`, which reads the
    /// table the way the CLI and the GNOME window do; this shell says only where a column and a
    /// row sit. `kind` is the one asked for, `None` the one the cells want.
    fn insert_chart(&self, kind: Option<ChartKind>) {
        let (start, end) = self.rect();
        let (widths, heights) = (self.widths(), self.heights());
        match grind_sheet::verbs::insert_chart(
            &self.app,
            self.sheet.get(),
            start,
            end,
            kind,
            |col, row| {
                (
                    widths.span(0, col) / PX_PER_MM,
                    heights.span(0, row) / PX_PER_MM,
                )
            },
        ) {
            Ok(_) => {
                self.set_message(tr!("A chart beside the table — Ctrl+Z takes it back").to_owned());
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// *Preview the chart for the selection…* — the chart *Insert* would make, drawn by
    /// `chart::svg` in a dialog with **Insert**, **Cancel** and three kind buttons. Nothing is
    /// written until Insert (`verbs::preview_insert_chart`).
    fn preview_chart(&self) {
        let (start, end) = self.rect();
        let sheet = self.sheet.get();
        let guessed =
            match grind_sheet::verbs::preview_insert_chart(&self.app, sheet, start, end, None) {
                Ok((chart_, _)) => chart_.kind,
                Err(error) => return self.set_message(error.to_string()),
            };
        // One picture per kind, drawn now: a button only swaps which is shown.
        let mut pictures = Vec::new();
        for kind in ChartKind::ALL {
            match grind_sheet::verbs::preview_insert_chart(&self.app, sheet, start, end, Some(kind))
            {
                Ok((chart_, data)) => {
                    pictures.push((kind, chart::svg(&chart_, &data, 420.0, 260.0)));
                }
                Err(error) => return self.set_message(error.to_string()),
            }
        }
        if let Err(error) = self.show_chart_preview(pictures, guessed) {
            self.set_message(tr!(
                "The preview would not open: {why}",
                why = crate::said_by(&error)
            ));
        }
    }

    fn show_chart_preview(
        &self,
        pictures: Vec<(ChartKind, String)>,
        guessed: ChartKind,
    ) -> Result<(), JsValue> {
        let document = &self.dom.document;
        let overlay = document.create_element("div")?;
        overlay.set_class_name("palette chart-preview");
        overlay.set_attribute("data-chart-preview", "")?;
        let sheet = document.create_element("div")?;
        sheet.set_class_name("palette-sheet");
        sheet.set_attribute("role", "dialog")?;
        sheet.set_attribute("aria-label", tr!("Chart preview"))?;
        let picture = document.create_element("div")?;
        picture.set_class_name("chart");
        picture.set_attribute(
            "style",
            "position:static;width:420px;max-width:100%;height:260px;margin:1rem auto",
        )?;
        let shown = pictures
            .iter()
            .find(|(kind, _)| *kind == guessed)
            .map_or("", |(_, svg)| svg.as_str());
        picture.set_inner_html(shown);
        // The kinds, as GNOME's dialog stands them: one pressed, the picture following it.
        let kinds = document.create_element("div")?;
        kinds.set_attribute("role", "group")?;
        kinds.set_attribute("aria-label", tr!("Kind of chart"))?;
        kinds.set_attribute(
            "style",
            "display:flex;gap:.25rem;justify-content:center;padding:1rem 1rem 0",
        )?;
        let chosen = Rc::new(Cell::new(guessed));
        let mut buttons = Vec::new();
        for (kind, _) in &pictures {
            let button = document.create_element("button")?;
            button.set_class_name("toggle");
            button.set_attribute("type", "button")?;
            button.set_attribute("data-kind", &kind.name().to_lowercase())?;
            button.set_attribute(
                "aria-pressed",
                if *kind == guessed { "true" } else { "false" },
            )?;
            button.set_text_content(Some(grind_core::said(kind.name())));
            kinds.append_child(&button)?;
            buttons.push(button);
        }
        for (button, (kind, svg)) in buttons.iter().zip(&pictures) {
            let (kind, svg) = (*kind, svg.clone());
            let (picture, buttons, chosen) = (picture.clone(), buttons.clone(), chosen.clone());
            listen(button, "click", move |_: MouseEvent| {
                chosen.set(kind);
                picture.set_inner_html(&svg);
                for other in &buttons {
                    let pressed = other.get_attribute("data-kind").as_deref()
                        == Some(kind.name().to_lowercase().as_str());
                    let _ =
                        other.set_attribute("aria-pressed", if pressed { "true" } else { "false" });
                }
            })?;
        }
        let row = document.create_element("div")?;
        row.set_attribute(
            "style",
            "display:flex;gap:.5rem;justify-content:flex-end;padding:0 1rem 1rem",
        )?;
        let cancel = document.create_element("button")?;
        cancel.set_text_content(Some(tr!("Cancel")));
        cancel.set_attribute("type", "button")?;
        let insert = document.create_element("button")?;
        insert.set_text_content(Some(tr!("Insert")));
        insert.set_attribute("type", "button")?;
        row.append_child(&cancel)?;
        row.append_child(&insert)?;
        sheet.append_child(&kinds)?;
        sheet.append_child(&picture)?;
        sheet.append_child(&row)?;
        overlay.append_child(&sheet)?;
        document
            .body()
            .ok_or_else(|| JsValue::from_str("no body"))?
            .append_child(&overlay)?;
        let close = {
            let overlay = overlay.clone();
            move || overlay.remove()
        };
        let on_cancel = close.clone();
        listen(&cancel, "click", move |_: MouseEvent| on_cancel())?;
        let on_insert = close.clone();
        listen(&insert, "click", move |_: MouseEvent| {
            on_insert();
            crate::run_command(&format!(
                "chart.insert-{}",
                chosen.get().name().to_lowercase()
            ));
        })?;
        listen(&overlay, "keydown", move |event: KeyboardEvent| {
            if event.key() == "Escape" {
                close();
            }
        })?;
        insert.unchecked_into::<web_sys::HtmlElement>().focus()?;
        Ok(())
    }

    /// *Make the chart a bar/line/pie chart* — the selected one, else the last
    /// (`verbs::set_chart_kind`); the chart's own menu has the three as rows.
    fn set_chart_kind(&self, kind: ChartKind) {
        let sheet = self.sheet.get();
        let Some(index) = self.chart_target() else {
            return self.set_message(tr!("This sheet has no chart").to_owned());
        };
        self.set_message(
            match grind_sheet::verbs::set_chart_kind(&self.app, sheet, index, kind) {
                Ok(said) => tr!("{what} Ctrl+Z takes it back", what = said),
                Err(why) => why,
            },
        );
    }

    /// The chart *Save the chart* means, as its sheet and its index there.
    pub(crate) fn chart_to_save(&self) -> Option<(usize, usize)> {
        Some((self.sheet.get(), self.chart_target()?))
    }

    /// *Change the chart…* — the selected one, else the last, in words (`verbs::restyle_chart`).
    fn restyle_chart(&self) {
        let sheet = self.sheet.get();
        let Some(index) = self.chart_target() else {
            return self.set_message(tr!("This sheet has no chart").to_owned());
        };
        let Some(words) = Self::ask(
            &tr!(
                "Change the chart. {hint}",
                hint = grind_sheet::verbs::CHART_HINT
            ),
            "",
        ) else {
            return;
        };
        self.set_message(
            match grind_sheet::verbs::restyle_chart(&self.app, sheet, index, &words) {
                Ok(said) => tr!("{what} Ctrl+Z takes it back", what = said),
                Err(why) => why,
            },
        );
    }

    /// *Move the chart here* — the selected one, else the last: its corner to the active
    /// cell's, its size kept (`verbs::move_chart`), the column and row offsets this shell draws by.
    fn move_chart(&self) {
        let sheet = self.sheet.get();
        let Some(index) = self.chart_target() else {
            return self.set_message(tr!("This sheet has no chart").to_owned());
        };
        let (widths, heights) = (self.widths(), self.heights());
        let at = self.selection.get().active;
        self.set_message(
            match grind_sheet::verbs::move_chart(&self.app, sheet, index, at, |col, row| {
                (
                    widths.span(0, col) / PX_PER_MM,
                    heights.span(0, row) / PX_PER_MM,
                )
            }) {
                Ok(said) => tr!("{what} Ctrl+Z takes it back", what = said),
                Err(why) => why,
            },
        );
    }

    /// *Delete the chart* — the selected one (Delete, or its menu), else the last.
    fn delete_chart(&self) {
        let Some(index) = self.chart_target() else {
            return self.set_message(tr!("This sheet has no chart").to_owned());
        };
        self.chart_selected.set(None);
        match self.app.remove_chart(self.sheet.get(), index) {
            Ok(()) => self.set_message(grind_sheet::chart_frame::deleted_sentence("Ctrl+Z")),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// *Document locale…* — the document's own locale (`de-DE`, `fr`), which decides how every
    /// unmarked number is shown and how a typed one is read; empty takes it away. One undo step
    /// (`App::set_locale`, `grind sheet locale`'s call).
    fn document_locale(&self) {
        let now = self.app.locale().map_or_default(|l| l.tag());
        let Some(typed) = Self::ask(tr!("A locale tag such as de-DE; empty for none"), &now) else {
            return;
        };
        match grind_sheet::verbs::locale(&typed) {
            Ok(locale) => self.set_message(match self.app.set_locale(locale) {
                Ok(()) => tr!("The document's locale is set — Ctrl+Z takes it back").to_owned(),
                Err(error) => error.to_string(),
            }),
            Err(_) => self.set_message(tr!(
                "“{locale}” is not a locale — try de-DE",
                locale = typed.trim()
            )),
        }
    }

    /// *Copy formatting* — remember the selection, whose look *Paste formatting* repeats.
    fn copy_format(&self) {
        let (start, end) = self.rect();
        self.format_source.set(Some((self.sheet.get(), start, end)));
        self.set_message(tr!("Now select where it goes and Paste formatting").to_owned());
    }

    /// *Paste formatting* — the copied cell styles and number formats over the selection,
    /// repeated to fill it; one undo step.
    fn paste_format(&self) {
        let Some(source) = self.format_source.get() else {
            self.set_message(
                tr!("Copy formatting first, from the cells whose look you want").to_owned(),
            );
            return;
        };
        let (start, end) = self.rect();
        if let Err(error) = self
            .app
            .clone_formatting_shown(source, (self.sheet.get(), start, end))
        {
            self.set_message(error.to_string());
        }
    }

    /// *Normalize number locale* — every number spelled the document's way, one undo step
    /// (`App::normalize_locale`, `grind sheet normalize-locale`'s call).
    fn normalize_locale(&self) {
        self.set_message(
            match self
                .app
                .normalize_locale(None, grind_sheet::RecalcMode::Document)
            {
                // A change says itself, with Undo, at the next paint.
                Ok(done) if done.changed => return,
                Ok(done) => done.sentence(self.app.locale().as_ref()),
                Err(error) => error.to_string(),
            },
        );
    }

    /// *Explain this formula in words* — the active cell's formula unfolded, a call a line,
    /// functions by plain name and arguments labelled (`friendly::explain`), in a dialog read and
    /// dismissed. Nothing is written.
    fn explain(&self) {
        let at = self.selection.get().active;
        let text = self
            .app
            .input_text(self.sheet.get(), at)
            .unwrap_or_default();
        let address = grind_sheet::a1::format(None, at);
        let words = match grind_sheet::formula::friendly::explain(&text) {
            Ok(words) if text.starts_with('=') => words,
            _ => {
                return self.set_message(tr!(
                    "{address} holds no formula to explain",
                    address = address
                ));
            }
        };
        let Some(dialog) = self
            .dom
            .document
            .get_element_by_id("explain")
            .and_then(|e| e.dyn_into::<web_sys::HtmlDialogElement>().ok())
        else {
            return;
        };
        let escape = crate::about::escape;
        dialog.set_inner_html(&format!(
            "<h2>{}</h2><pre class=\"explain\">{}</pre>{}",
            tr!("{cell} explained", cell = address),
            escape(&words),
            crate::about::closing()
        ));
        let _ = dialog.show_modal();
    }

    /// Trace the active cell's dependencies, two levels deep: the list's heading and lines, the
    /// grid marking them from the next render.
    pub fn trace(&self) -> Option<(String, Vec<grind_sheet::graph::Line>)> {
        let (sheet, at) = (self.sheet.get(), self.selection.get().active);
        let found = match self.app.dependencies(sheet, at, 2) {
            Ok(found) => found,
            Err(error) => {
                self.set_message(error.to_string());
                return None;
            }
        };
        let lines = found.lines(&self.app).ok()?;
        self.trace.set(Some((sheet, at, 2)));
        self.refresh();
        let name = self.app.sheet_name(sheet).ok()?;
        Some((
            tr!(
                "{cell} — what it reads and what reads it",
                cell = a1::format(Some(&name), at)
            ),
            lines,
        ))
    }

    pub fn stop_tracing(&self) {
        self.trace.set(None);
        self.refresh();
    }

    /// *Evaluate a formula…* — worked out at the active cell and said, never stored
    /// (`grind_sheet::verbs::evaluated`).
    fn evaluate(&self) {
        let Some(typed) = Self::ask(tr!("A formula, worked out at the active cell"), "=") else {
            return;
        };
        let at = self.selection.get().active;
        self.set_message(
            match grind_sheet::verbs::evaluated(&self.app, self.sheet.get(), at, &typed) {
                Ok(value) => tr!(
                    "{formula} = {value} (nothing was stored)",
                    formula = typed.trim(),
                    value = value
                ),
                Err(why) => tr!("That cannot be worked out: {why}", why = why),
            },
        );
    }

    /// Hide — or with `hidden: false` unhide — the rows the selection spans
    /// (`App::set_row_hidden`). The selection's row span is the whole of "which rows": Shift+arrow
    /// through a hidden run still moves the selection across it.
    fn hide_rows(&self, hidden: bool) {
        let (start, end) = self.selection.get().rect();
        match self
            .app
            .set_row_hidden(self.sheet.get(), start.row..end.row + 1, hidden)
        {
            Ok(n) => self.set_message(if hidden {
                tr_n!("Hid {count} row", "Hid {count} rows", n)
            } else {
                tr_n!("Unhid {count} row", "Unhid {count} rows", n)
            }),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// The column twin of [`Ui::hide_rows`].
    fn hide_cols(&self, hidden: bool) {
        let (start, end) = self.selection.get().rect();
        match self
            .app
            .set_col_hidden(self.sheet.get(), start.col..end.col + 1, hidden)
        {
            Ok(n) => self.set_message(if hidden {
                tr_n!("Hid {count} column", "Hid {count} columns", n)
            } else {
                tr_n!("Unhid {count} column", "Unhid {count} columns", n)
            }),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    // --- the autofilter (§9.4) ---

    /// The sheet's filter, if it has one.
    fn filter(&self) -> Option<Filter> {
        self.app.filter(self.sheet.get()).ok().flatten()
    }

    pub fn is_filter_open(&self) -> bool {
        self.filter_open.borrow().is_some()
            || !self.dom.list_menu.hidden()
            || !self.dom.date_menu.hidden()
            || self.bars.is_open()
    }

    /// Close the autofilter's dropdown, a cell's list and the data bars, whichever is open.
    pub fn close_filter_menu(&self) {
        self.bars.close();
        for menu in [&self.dom.list_menu, &self.dom.date_menu] {
            if !menu.hidden() {
                menu.set_hidden(true);
                let _ = self.dom.focus_grid();
            }
        }
        if self.filter_open.take().is_some() {
            self.dom.filter_menu.set_hidden(true);
        }
    }

    /// Filter the selection, or clear the sheet's filter (`sheet.filter`): over a sheet with one
    /// this clears it; otherwise the selection becomes the range, its first row the heading.
    fn toggle_filter(&self) {
        self.close_filter_menu();
        let (sheet, selection) = (self.sheet.get(), self.selection.get());
        if let Err(why) = grind_sheet::verbs::toggle_filter(&self.app, sheet, selection) {
            self.set_message(why);
        }
    }

    /// Format the selection as a table (`sheet.format-table`). No dialog: the selection is the
    /// range, its first row the heading, the name `Table1`, `Table2`, …. There is no un-format:
    /// ODF keeps no table object, so this is a one-shot composite like LibreOffice's AutoFormat
    /// (`sheet/src/table_format.rs`).
    fn format_table(&self, totals: Option<grind_sheet::TotalsFunction>) {
        let sheet = self.sheet.get();
        let (start, mut end) = self.selection.get().rect();
        // A single cell is a click, not a range — the same rule `toggle_filter` uses.
        if start == end
            && let Ok((rows, cols)) = self.app.used_extent(sheet)
        {
            end = Pos::new(rows.saturating_sub(1), cols.saturating_sub(1));
        }
        if end.row <= start.row {
            return self.set_message(
                tr!("Select the rows to format, including their headings").to_owned(),
            );
        }
        let options = grind_sheet::TableOptions {
            header: true,
            totals,
            name: None,
        };
        match self.app.format_table(sheet, start, end, options) {
            Ok(name) => self.set_message(tr!("Formatted as table “{name}”", name = name)),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// *Format as table with totals…* — the same, having asked which aggregate the totals row
    /// carries, through `window.prompt` (one word of input). A second command so the plain one
    /// asks nothing; the palette has no submenus.
    fn format_table_with_totals(&self) {
        let Some(window) = web_sys::window() else {
            return;
        };
        let ask = tr!(
            "Totals row: {hint}",
            hint = grind_sheet::TotalsFunction::ids()
        );
        let Ok(Some(answer)) = window.prompt_with_message_and_default(&ask, "sum") else {
            return;
        };
        match answer.parse::<grind_sheet::TotalsFunction>() {
            Ok(function) => self.format_table(Some(function)),
            Err(say) => self.set_message(say),
        }
    }

    // --- CSV, the one non-ODF format (`doc/not-doing.md` §2) ---

    /// A delimited file read in **at the cursor**, one undo step. The shell hands over the text,
    /// being the one that can reach a file (`App::import_csv` takes a `&str`);
    /// `csv::Import::sniffed` decides how it is read, as in every window.
    pub fn import_csv(&self, text: &str, words: &str) {
        let sheet = self.sheet.get();
        let at = self.selection.get().active;
        let options = match csv::Import::sniffed(text).amended(words) {
            Ok(options) => options,
            Err(why) => return self.set_message(why),
        };
        match self
            .app
            .import_csv(sheet, at, text, &options, RecalcMode::Document)
        {
            Ok(outcome) => {
                let said = tr_n!(
                    "{count} cell imported at {place}",
                    "{count} cells imported at {place}",
                    outcome.cells,
                    place = a1::format(None, at)
                );
                self.set_message(outcome.noted(said, self.app.locale().as_ref()));
            }
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// The selection as delimited text, or everything the sheet uses when one cell is selected.
    /// `None` means nothing to write, already said on the message line — a sentence beats an empty
    /// download.
    pub fn export_csv(&self, dialect: csv::Dialect) -> Option<String> {
        let sheet = self.sheet.get();
        let (mut start, mut end) = self.selection.get().rect();
        if start == end {
            let (rows, cols) = self.app.used_extent(sheet).ok()?;
            if rows == 0 || cols == 0 {
                self.set_message(tr!("There is nothing in this sheet to export").to_owned());
                return None;
            }
            (start, end) = (Pos::new(0, 0), Pos::new(rows - 1, cols - 1));
        }
        let options = csv::Export {
            dialect,
            ..csv::Export::default()
        };
        match self.app.export_csv(sheet, start, end, &options) {
            Ok(text) => Some(text),
            Err(error) => {
                self.set_message(error.to_string());
                None
            }
        }
    }

    /// Open the popover for one field, under the button that asked for it.
    fn open_filter_menu(&self, field: u32, anchor: &Element) -> Result<(), JsValue> {
        let list = self.app.filter_list(self.sheet.get(), field);
        let Some(picker) = list.map_err(js)? else {
            return Ok(());
        };
        self.dom.filter_search.set_value(&picker.typed());
        self.dom.filter_search.set_placeholder(&picker.hint());
        *self.filter_open.borrow_mut() = Some(picker);
        self.dom.filter_add.set_checked(false);
        self.list_filter()?;

        let at = anchor.get_bounding_client_rect();
        let style = self.dom.filter_menu.style();
        style.set_property("left", &format!("{}px", at.left()))?;
        style.set_property("top", &format!("{}px", at.bottom() + 4.0))?;
        self.dom.filter_menu.set_hidden(false);
        self.dom.filter_search.focus()?;
        self.dom.filter_search.select();
        Ok(())
    }

    /// Change the open list.
    fn with_filter(&self, change: impl FnOnce(&mut Picker)) {
        if let Some(picker) = self.filter_open.borrow_mut().as_mut() {
            change(picker);
        }
    }

    /// Rebuild the popover's checkbox list out of the picker's rows.
    fn list_filter(&self) -> Result<(), JsValue> {
        let list = &self.dom.filter_list;
        list.set_text_content(None);
        if let Some(picker) = self.filter_open.borrow().as_ref() {
            for value in picker.rows() {
                let row = self.dom.document.create_element("label")?;
                row.set_class_name("filter-row");
                let check: HtmlInputElement = self
                    .dom
                    .document
                    .create_element("input")?
                    .dyn_into()
                    .map_err(|_| JsValue::from_str("an input is not an input"))?;
                check.set_type("checkbox");
                check.set_checked(value.ticked);
                check.set_attribute("data-at", &value.at.to_string())?;
                row.append_child(&check)?;
                let label = self.dom.document.create_element("span")?;
                if value.empty {
                    label.set_class_name("filter-empty");
                }
                label.set_text_content(Some(value.label));
                row.append_child(&label)?;
                list.append_child(&row)?;
            }
            let more = picker.unlisted();
            self.dom.filter_more.set_hidden(more == 0);
            self.dom.filter_more.set_text_content(Some(&tr_n!(
                "{count} more value, search to find it",
                "{count} more values, search to find them",
                more
            )));
            self.dom.filter_add_row.set_hidden(!picker.can_add());
        }
        self.sync_filter_all();
        Ok(())
    }

    /// The "Select all" box reflects the rows rather than driving them: all, none, or the
    /// inconsistent state in between.
    fn sync_filter_all(&self) {
        if let Some(picker) = self.filter_open.borrow().as_ref() {
            let ticked = picker.ticked();
            let all = &self.dom.filter_all;
            all.set_indeterminate(ticked == Ticked::Some);
            all.set_checked(ticked == Ticked::All);
        }
    }

    /// The filter `make` makes of the open list, as an undoable change. It makes none with nothing
    /// ticked — a document that has apparently emptied itself — and the popover stays open.
    fn apply_filter(&self, make: impl FnOnce(&Picker) -> Option<Filter>) {
        let next = match self.filter_open.borrow().as_ref() {
            Some(picker) => make(picker),
            None => return,
        };
        let Some(next) = next else {
            return self.set_message(
                tr!("Keep at least one value, or Clear to show every row").to_owned(),
            );
        };
        self.close_filter_menu();
        if let Err(error) = self.app.set_filter(self.sheet.get(), Some(next)) {
            self.set_message(error.to_string());
        }
        let _ = self.dom.focus_grid();
    }

    /// Every motion is `grind_sheet::nav`'s — the rule the GNOME, Windows and Mac grids share —
    /// and the cursor then steps over what is not drawn: a hidden row or column, or a row a filter
    /// folds away, takes no room, and a cursor parked on one is invisible (`nav::onto_visible`).
    /// The sheet's rows and columns, every one a unit long but the hidden ones: what a motion
    /// needs to step over those.
    fn tracks(&self) -> (grind_sheet::tracks::Sizes, grind_sheet::tracks::Sizes) {
        let sheet = self.sheet.get();
        let mut hidden_rows = self.app.manually_hidden_rows(sheet).unwrap_or_default();
        hidden_rows.extend(self.app.hidden_rows(sheet).unwrap_or_default());
        let hidden_cols = self.app.hidden_cols(sheet).unwrap_or_default();
        let none: Vec<(u32, String)> = Vec::new();
        let steps = |count, hidden: &[u32]| {
            grind_sheet::tracks::Sizes::from_lengths(1.0, count, &none, hidden, |mm| mm)
        };
        (steps(MAX_ROWS, &hidden_rows), steps(MAX_COLS, &hidden_cols))
    }

    fn move_to(&self, motion: Motion, extend: bool) {
        let page = self.visible().0.saturating_sub(1).max(1);
        let (rows, cols) = self.tracks();
        self.set_selection(grind_sheet::nav::apply(
            &self.app,
            self.sheet.get(),
            self.selection.get(),
            (motion, extend),
            page,
            (&rows, &cols),
        ));
    }

    /// Undo, or with `back` false redo, and light up what came back; `false` if there was
    /// nothing to step to.
    pub fn step_back(&self, back: bool) -> bool {
        let stepped = if back {
            self.app.undo()
        } else {
            self.app.redo()
        };
        let touched = self.app.touched().filter(|_| stepped);
        self.touched.set(touched.map(|t| (t, js_sys::Date::now())));
        if let Some(print) = touched.filter(|t| t.sheet == self.sheet.get()) {
            if let Some(at) = print.reveal(self.selection.get().active) {
                self.scroll.set(self.past_frozen(layout::follow(
                    self.scrolled(),
                    at,
                    self.visible(),
                )));
            }
            // A paint after it ends drops the class.
            crate::refresh_after(grind_core::color::FLASH_MS);
        }
        stepped
    }

    /// How long ago, in whole milliseconds, `pos` was lit by an undo — `None` if it was not, or
    /// the light is over.
    fn flash_ago(&self, sheet: usize, pos: Pos) -> Option<u64> {
        let (print, when) = self.touched.get()?;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a clock difference"
        )]
        let ago = (js_sys::Date::now() - when).max(0.0) as u64;
        (print.contains(sheet, pos.row, pos.col) && grind_core::color::flash(ago).is_some())
            .then_some(ago)
    }

    fn set_selection(&self, selection: Selection) {
        // A single cell inside a merge is the merge — its top-left cell — however it was
        // reached: a click, a go-to, a search.
        let selection = match self
            .app
            .merge_at(self.sheet.get(), selection.active)
            .ok()
            .flatten()
        {
            Some((anchor, _)) if selection.anchor == selection.active => Selection::at(anchor),
            _ => selection,
        };
        self.selection.set(selection);
        self.tab_origin.set(None);
        self.scroll.set(self.past_frozen(layout::follow(
            self.scrolled(),
            selection.active,
            self.visible(),
        )));
        // Nothing in the core changed, so nothing will tell the page to repaint.
        self.request_repaint();
    }

    /// The text being typed, with the formula bar's caret drawn where it is — so the cell reads as
    /// the place being typed in, though the one `<input>` holds the text.
    fn append_with_caret(&self, cell: &Element, text: &str) -> Result<(), JsValue> {
        let units = self.dom.formula.selection_start()?.unwrap_or(0) as usize;
        let at = utf16::byte_of(text, units);
        cell.set_text_content(Some(&text[..at]));
        let caret = self.dom.document.create_element("span")?;
        caret.set_class_name("caret");
        cell.append_child(&caret)?;
        if at < text.len() {
            cell.append_child(&self.dom.document.create_text_node(&text[at..]))?;
        }
        Ok(())
    }

    /// Start editing: `Some(c)` replaces the cell with that character, `None` keeps it — F2, and a
    /// double-click.
    fn begin(&self, seed: Option<char>) -> Result<(), JsValue> {
        let text = match seed {
            Some(c) => c.to_string(),
            None => self
                .app
                .input_text(self.sheet.get(), self.selection.get().active)
                .unwrap_or_default(),
        };
        self.begin_with(&text)
    }

    /// Start editing with `text` already in the bar and the caret after it.
    fn begin_with(&self, text: &str) -> Result<(), JsValue> {
        self.editing.set(true);
        self.dom.formula.set_value(text);
        self.dom.formula.focus()?;
        // Focusing an `<input>` selects it in some browsers, and the caret belongs after the seed
        // or the next keystroke deletes it.
        let end = utf16::units_before(text, text.len()) as u32;
        self.dom.formula.set_selection_range(end, end)?;
        self.set_message(String::new());
        self.refresh_assist()
    }

    /// Recompute the assist band from the formula bar's own text and caret, and draw it
    /// (`assist.rs`). Called on every keystroke and every caret move while editing, and
    /// clears the band the moment editing ends.
    fn refresh_assist(&self) -> Result<(), JsValue> {
        if !self.editing.get() {
            self.assist.borrow_mut().clear();
            self.text_completion.borrow_mut().take();
            return self.render_assist();
        }
        let text = self.dom.formula.value();
        // `selection_start` counts UTF-16 code units, as every DOM offset does, and the assist
        // counts bytes; `grind_core::utf16` converts, or every emoji before the caret puts it a
        // place off.
        let units = self.dom.formula.selection_start()?.unwrap_or(0) as usize;
        let caret = utf16::byte_of(&text, units);
        *self.text_completion.borrow_mut() = if !text.starts_with('=') && caret == text.len() {
            self.app
                .text_completion(self.sheet.get(), self.selection.get().active, &text)
        } else {
            None
        };
        let names: Vec<String> = self.app.names().into_iter().map(|(name, _)| name).collect();
        self.assist.borrow_mut().refresh(&text, caret, &names);
        self.render_assist()
    }

    /// Draw the band `assist::band` describes, one `<span>` per run — or hide it, when there
    /// is nothing to say.
    fn render_assist(&self) -> Result<(), JsValue> {
        let said = match self.text_completion.borrow().as_ref() {
            Some(completion) => format!("{completion}, {}", tr!("Tab accepts")),
            None => grind_sheet::formula::assist::said(&self.assist.borrow(), true),
        };
        // Written only when it is something else: writing it is what makes it heard.
        if self.dom.assist_said.text_content().as_ref() != Some(&said) {
            self.dom.assist_said.set_text_content(Some(&said));
        }
        if let Some(completion) = self.text_completion.borrow().as_ref() {
            self.dom.assist.set_text_content(None);
            self.dom.assist.set_hidden(false);
            for (class, text) in [
                ("strong", completion.as_str()),
                ("muted", "   "),
                ("muted", tr!("Tab accepts")),
            ] {
                let span = self.dom.document.create_element("span")?;
                span.set_class_name(class);
                span.set_text_content(Some(text));
                self.dom.assist.append_child(&span)?;
            }
            return Ok(());
        }
        let pieces = assist::band(&self.assist.borrow());
        self.dom.assist.set_text_content(None);
        self.dom.assist.set_hidden(pieces.is_empty());
        for piece in pieces {
            let span = self.dom.document.create_element("span")?;
            span.set_class_name(match piece.ink {
                assist::Ink::Plain => "plain",
                assist::Ink::Muted => "muted",
                assist::Ink::Strong => "strong",
            });
            span.set_text_content(Some(&piece.text));
            self.dom.assist.append_child(&span)?;
        }
        Ok(())
    }

    /// Put the highlighted offer into the formula bar and keep editing — Tab, while the band
    /// is offering.
    fn accept_assist(&self) -> Result<(), JsValue> {
        let Some((span, replacement)) = self.assist.borrow_mut().accept() else {
            return Ok(());
        };
        let text = self.dom.formula.value();
        let mut next = String::with_capacity(text.len() + replacement.len());
        next.push_str(&text[..span.start]);
        next.push_str(&replacement);
        next.push_str(&text[span.end..]);
        let caret_byte = span.start + replacement.len();
        let caret = utf16::units_before(&next, caret_byte) as u32;
        self.dom.formula.set_value(&next);
        self.dom.formula.focus()?;
        self.dom.formula.set_selection_range(caret, caret)?;
        self.request_repaint();
        self.refresh_assist()
    }

    /// Store what the formula bar holds, then move on: display form to canonical to
    /// [`App::enter`], and a formula that will not parse keeps the edit open.
    fn commit(&self, direction: Option<Dir>) -> Result<(), JsValue> {
        if !self.editing.get() {
            self.walk(direction);
            return Ok(());
        }
        let sheet = self.sheet.get();
        let active = self.selection.get().active;
        let text = self.dom.formula.value();
        let before = self.app.input_text(sheet, active).unwrap_or_default();

        if before != text {
            let input = match display::to_input(&text) {
                Ok(input) => input,
                Err(error) => {
                    // The edit stays open, with the caret on the problem.
                    self.set_message(tr!(
                        "{problem} (at {place})",
                        problem = error.message,
                        place = error.at
                    ));
                    let at = utf16::units_before(&text, error.at) as u32;
                    self.dom.formula.focus()?;
                    self.dom.formula.set_selection_range(at, at)?;
                    return Ok(());
                }
            };
            let waits = self.app.enter_after(sheet, active, &input);
            if let Ok(true) = waits {
                self.end_edit()?;
                self.walk(direction);
                return Ok(());
            }
            let entered =
                waits.and_then(|_| (self.app).enter(sheet, active, &input, RecalcMode::Document));
            match entered {
                Ok(outcome) => self.set_message(match outcome.recalc.filter(|r| r.spoiled > 0) {
                    Some(recalc) => recalculating::skipped(recalc.spoiled),
                    // `1.5` in a German document was read as one and a half: say so.
                    None => outcome.note(self.app.locale().as_ref()).unwrap_or_default(),
                }),
                Err(error) => {
                    self.set_message(error.to_string());
                    return Ok(());
                }
            }
        }
        self.end_edit()?;
        self.walk(direction);
        Ok(())
    }

    /// The cell Enter or Tab goes on to ([`nav::walk`]); with no direction, the one that was
    /// edited, alone.
    fn walk(&self, direction: Option<Dir>) {
        let from = self.selection.get().active;
        let Some(dir) = direction else {
            return self.set_selection(Selection::at(from));
        };
        let (rows, cols) = self.tracks();
        let origin = self.tab_origin.get();
        let (to, origin) = nav::walk(
            &self.app,
            self.sheet.get(),
            from,
            dir,
            origin,
            (&rows, &cols),
        );
        self.set_selection(to);
        self.tab_origin.set(origin);
    }

    fn cancel(&self) -> Result<(), JsValue> {
        if !self.editing.get() {
            return Ok(());
        }
        self.end_edit()?;
        self.set_message(String::new());
        Ok(())
    }

    /// Close the editor and hand the keyboard back, or the next keystroke goes
    /// nowhere.
    fn end_edit(&self) -> Result<(), JsValue> {
        self.editing.set(false);
        self.dom.focus_grid()?;
        self.request_repaint();
        self.refresh_assist()
    }

    /// Empty the selection. `App::enter` with nothing in it is what clearing *is*,
    /// so a whole rectangle goes through `clear_range` and lands as one undo step.
    fn clear(&self) {
        let (start, end) = self.selection.get().rect();
        match self.app.clear_shown(self.sheet.get(), start, end) {
            Ok(0) => self.set_message(String::new()),
            Ok(n) => self.set_message(tr_n!("Cleared {count} cell", "Cleared {count} cells", n)),
            Err(error) => self.set_message(error.to_string()),
        }
    }

    /// Turn one of the overlays on or off, and say which: role mode suppresses the document's
    /// colours (`doc/view-modes.md` §4.5), and §9 asks for the mode to say it is on.
    fn overlay(
        &self,
        flag: fn(&mut grind_sheet::view::Overlays) -> &mut bool,
        what: &str,
        off: &str,
    ) {
        let mut overlays = self.overlays.get();
        let on = flag(&mut overlays);
        *on = !*on;
        let on = *on;
        self.overlays.set(overlays);
        self.set_message(if on {
            tr!(
                "{what} — nothing was written; run it again to stop",
                what = what
            )
        } else {
            off.to_owned()
        });
    }

    fn on_click(&self, event: &MouseEvent) -> Result<(), JsValue> {
        let Some(target) = event.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
            return Ok(());
        };
        // A chart floats over the cells, so it answers before any of them (`grab.rs`).
        if self.chart_press(event, &target)? {
            return Ok(());
        }
        if let Some(sheet) = closest_number(&target, "button.tab", "data-sheet") {
            return self.switch_to(sheet as usize);
        }
        // A column header: its right edge is taken to size the column, anywhere else on it selects
        // the whole column; a row header selects the whole row. Either way it is not a cell.
        if let Some(head) = target.closest("th.head.col")?
            && let Some(col) = attribute(&head, "data-col")
        {
            self.dragging.set(None);
            if self.editing.get() {
                self.commit(None)?;
            }
            let width = head
                .clone()
                .dyn_into::<web_sys::HtmlElement>()
                .map_or(0.0, |head| f64::from(head.offset_width()));
            // (A width of zero is a page with no layout, where nothing is an edge.)
            if width > 0.0 && width - f64::from(event.offset_x()) <= EDGE_GRAB {
                let mut index = 0;
                let mut before = head.previous_element_sibling();
                while let Some(sibling) = before {
                    index += 1;
                    before = sibling.previous_element_sibling();
                }
                self.sizing.set(Some(Sizing {
                    col,
                    from: f64::from(event.client_x()),
                    width,
                    index,
                    now: width,
                }));
                return Ok(());
            }
            let mut whole = Selection::whole_col(col);
            if event.shift_key() {
                whole.anchor.col = self.selection.get().anchor.col;
            }
            self.dragging.set(Some(Drag::Cols));
            self.set_selection(whole);
            return self.dom.focus_grid();
        }
        if let Some(head) = target.closest("th.head.row")?
            && let Some(row) = attribute(&head, "data-row")
        {
            if self.editing.get() {
                self.commit(None)?;
            }
            let mut whole = Selection::whole_row(row);
            if event.shift_key() {
                whole.anchor.row = self.selection.get().anchor.row;
            }
            self.dragging.set(Some(Drag::Rows));
            self.set_selection(whole);
            return self.dom.focus_grid();
        }
        // A filter button beats the cell under it, for the same reason the fill handle would:
        // it sits over the corner of a cell that is also a click target for selecting it.
        if let Some(button) = target.closest("button.filter-btn")? {
            let field = attribute(&button, "data-field").unwrap_or(0);
            self.dragging.set(None);
            // The press would take the focus from the search field.
            event.prevent_default();
            return self.open_filter_menu(field, &button);
        }
        if target.closest("button.list-btn")?.is_some() {
            self.dragging.set(None);
            // The press would take the focus from the entry the list opens on.
            event.prevent_default();
            return self.open_list_menu();
        }
        // Clicking the grid while the popover is open is how every spreadsheet dismisses one
        // — there is no backdrop here to catch it, so the ordinary click path does instead.
        if self.is_filter_open() {
            self.close_filter_menu();
        }
        if target.class_list().contains("fill-handle") {
            event.prevent_default();
            self.dragging.set(None);
            if event.detail() >= 2 {
                self.filling.set(None);
                self.fill_down_beside();
            } else {
                self.filling.set(Some(self.selection.get().rect().1));
            }
            return Ok(());
        }
        // The DOM knows which box the pointer is in; the cell carries its address.
        let Some(cell) = target.closest("td.cell")? else {
            return Ok(());
        };
        // A checkbox's own box ticks it: the linked cell's value, one undo step. The page is
        // redrawn from the document, so the box shows what the cell now says.
        if target.class_list().contains("cell-check")
            && let (Some(row), Some(col)) =
                (attribute(&cell, "data-row"), attribute(&cell, "data-col"))
        {
            if self.editing.get() {
                self.commit(None)?;
            }
            event.prevent_default();
            let pos = Pos::new(row, col);
            self.set_selection(Selection::at(pos));
            if let Err(error) = self.app.toggle_checkbox(self.sheet.get(), pos) {
                self.set_message(error.to_string());
            }
            return self.dom.focus_grid();
        }
        let (Some(row), Some(col)) = (attribute(&cell, "data-row"), attribute(&cell, "data-col"))
        else {
            return Ok(());
        };
        let pos = Pos::new(row, col);
        // Clicking away from an open edit stores it, which is what every
        // spreadsheet does and what a user who clicks the next cell means.
        if self.editing.get() {
            self.commit(None)?;
        }
        // A finger has no double-click to spare: its second tap on a cell is the same.
        if event.detail() >= 2 || (self.touch.get() && self.selection.get() == Selection::at(pos)) {
            // The press's own default would focus the grid, its focusable ancestor, after this.
            event.prevent_default();
            self.set_selection(Selection::at(pos));
            self.begin(None)?;
        } else {
            let anchor = if event.shift_key() {
                self.selection.get().anchor
            } else {
                pos
            };
            self.set_selection(Selection {
                anchor,
                active: pos,
            });
            self.dom.focus_grid()?;
            if (event.ctrl_key() || event.meta_key()) && self.follow_link(pos) {
                // The press is spent: the button comes up over another tab or another cell.
                self.dragging.set(None);
            }
        }
        Ok(())
    }

    /// The menu for what a right click landed on — or, `by_key`, for what is selected — which it
    /// selects first unless it is already. `None` where the menu is the browser's: a field.
    pub(crate) fn context(
        &self,
        target: &Element,
        by_key: bool,
    ) -> Result<Option<Vec<Section>>, JsValue> {
        let tab = closest_number(target, "button.tab", "data-sheet");
        if tab.is_none() && !self.dom.surface.contains(Some(target)) {
            return Ok(None);
        }
        // As with any press outside it, an open edit is stored; one that will not parse stays
        // open, and there is nothing to choose until it does.
        if self.editing.get() {
            self.commit(None)?;
            if self.editing.get() {
                return Ok(Some(Vec::new()));
            }
        }
        if let Some(sheet) = tab {
            if sheet as usize != self.sheet.get() {
                self.switch_to(sheet as usize)?;
            }
            return Ok(Some(menu::sections(command::SHEET, menu::TABS)));
        }
        let chart = if by_key {
            self.selected_chart_now()
        } else {
            Self::chart_under(target).map(|(index, _)| index)
        };
        self.select_chart(chart);
        if let Some(index) = chart {
            return Ok(Some(self.chart_menu(index)));
        }

        let cell = closest_number(target, "td.cell", "data-row")
            .zip(closest_number(target, "td.cell", "data-col"));
        let col = closest_number(target, "th.head.col", "data-col");
        let row = closest_number(target, "th.head.row", "data-row");
        let selection = self.selection.get();
        if !by_key {
            let clicked = match (cell, col, row) {
                (Some((row, col)), ..) => Some(Selection::at(Pos::new(row, col))),
                (_, Some(col), _) => Some(Selection::whole_col(col)),
                (_, _, Some(row)) => Some(Selection::whole_row(row)),
                _ => None,
            };
            let wanted = clicked.map(|clicked| selection.or_clicked(clicked));
            if let Some(wanted) = wanted.filter(|wanted| *wanted != selection) {
                self.set_selection(wanted);
            }
        }
        let selection = self.selection.get();
        let ids = match (selection.is_rows(), selection.is_cols()) {
            (true, false) => menu::ROWS,
            (false, true) => menu::COLS,
            _ => menu::CELLS,
        };
        let mut found = menu::sections(command::SHEET, ids);
        let merged = self.app.merge_at(self.sheet.get(), selection.active);
        let merged = merged.ok().flatten().is_some();
        for section in &mut found {
            section.retain(|row| match row.id.as_str() {
                "edit.merge" => !selection.is_single(),
                "edit.unmerge" => merged,
                _ => true,
            });
        }
        // The spelling rows act on the active cell, so they are for a click on that one.
        let active = selection.active;
        if by_key || cell == Some((active.row, active.col)) {
            found.insert(0, self.spelling_rows());
        }
        Ok(Some(found))
    }

    /// Where the menu opens when a key asked: under the active cell.
    pub(crate) fn context_spot(&self) -> Option<(f64, f64)> {
        let cell = self.dom.body.query_selector("td.active").ok()??;
        Some(menu::below(&cell))
    }

    fn switch_to(&self, sheet: usize) -> Result<(), JsValue> {
        if sheet >= self.app.sheet_count() {
            return Ok(());
        }
        if self.editing.get() {
            self.commit(None)?;
        }
        self.sheet.set(sheet);
        self.scroll.set(Pos::new(0, 0));
        self.freeze_offered.borrow_mut().clear();
        self.freeze_offering.set(false);
        self.chart_selected.set(None);
        self.set_selection(Selection::default());
        Ok(())
    }

    fn on_wheel(&self, event: &WheelEvent) {
        // Ctrl+wheel zooms, as it does in every grid and in the browser's own page; claimed here
        // so the page does not zoom the whole window instead.
        if event.ctrl_key() || event.meta_key() {
            event.prevent_default();
            self.zoom_by(if event.delta_y() < 0.0 { 1.25 } else { 0.8 });
            return;
        }
        // The surface scrolls by whole cells rather than pixels: the viewport is
        // addressed in rows and columns, so anything else would ask the core for a
        // fraction of a cell it has no way to give.
        let (rows, cols) = if event.shift_key() {
            (0.0, event.delta_y() + event.delta_x())
        } else {
            (event.delta_y(), event.delta_x())
        };
        let step = |delta: f64| match delta {
            d if d > 0.0 => 3,
            d if d < 0.0 => -3,
            _ => 0,
        };
        let (rows, cols) = (step(rows), step(cols));
        if (rows, cols) == (0, 0) {
            return;
        }
        event.prevent_default();
        self.scroll
            .set(self.past_frozen(layout::scrolled_by(self.scrolled(), rows, cols)));
        self.request_repaint();
    }

    /// How many times the document has changed: only its equality with an earlier reading means
    /// anything.
    pub fn edits(&self) -> u64 {
        self.changes.load(Ordering::SeqCst)
    }

    /// Ask for a repaint the core will not send: a scroll, a selection, a resize —
    /// anything that changes the picture without changing the document. Coalesces
    /// exactly as the observer does, and for the same reason.
    pub fn request_repaint(&self) {
        if !self.pending.swap(true, Ordering::SeqCst) {
            request_frame();
        }
    }

    /// Change something only the shell knows about, and show it.
    pub fn set_message(&self, message: String) {
        *self.message.borrow_mut() = message;
        *self.offered.borrow_mut() = None;
        self.request_repaint();
    }
}

/// What Paste Special does with the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Transposed,
    Combined(grind_sheet::clip::Operation),
}

/// The symbol a preset without one is built with.
const CURRENCY: &str = grind_sheet::numfmt::DEFAULT_CURRENCY;

/// The format a `format.*` preset command writes: `Some(None)` is *General*, `None` is not a
/// preset. One table for the verb and its sample, so a row cannot promise one thing and write
/// another (`grind_sheet::numfmt::preset`).
fn preset_of(id: &str) -> Option<Option<grind_sheet::numfmt::Format>> {
    let preset = |kind: Kind, decimals: u8, symbol: &str| {
        let grouping = matches!(kind, Kind::Number | Kind::Currency) && decimals > 0;
        Some(Some(numfmt::preset(kind, decimals, grouping, symbol)))
    };
    match id {
        "format.general" => Some(None),
        "format.integer" => preset(Kind::Number, 0, CURRENCY),
        "format.number" => preset(Kind::Number, 2, CURRENCY),
        "format.percent" => preset(Kind::Percentage, 0, CURRENCY),
        "format.date" => preset(Kind::Date, 0, CURRENCY),
        "format.time" => preset(Kind::Time, 0, CURRENCY),
        "format.datetime" => Some(Some(numfmt::datetime_preset())),
        "format.duration" => Some(Some(numfmt::duration_preset())),
        "format.fraction" => Some(Some(numfmt::fraction_preset())),
        id => {
            let (symbol, _) = numfmt::CURRENCIES
                .iter()
                .find(|(symbol, _)| currency_id(symbol) == id)?;
            Some(Some(grind_sheet::format::currency(None, symbol, None)))
        }
    }
}

/// The command that formats a cell in the currency `symbol`.
pub(crate) fn currency_id(symbol: &str) -> String {
    match symbol {
        numfmt::DEFAULT_CURRENCY => "format.currency".to_owned(),
        symbol => format!("format.currency-{symbol}"),
    }
}

/// Which of the format `<select>`'s options a cell's format is — the command id, so the toolbar
/// reports in its own vocabulary. A format the presets cannot spell (`DD.MM.YYYY`) reports as
/// General: it is displayed faithfully and has no name here (`Format::is_preset`).
fn named_format(format: Option<&numfmt::Format>) -> String {
    let Some(format) = format else {
        return "format.general".to_owned();
    };
    let (_, decimals, _, symbol) = format.preset_params();
    match Preset::of(Some(format)) {
        Some(Preset::Number) if decimals == 0 => "format.integer",
        Some(Preset::Number) => "format.number",
        Some(Preset::Percent) => "format.percent",
        // A currency the list lacks is shown as it is and has no name here.
        Some(Preset::Currency) if grind_sheet::format::currency_chosen(Some(format)).is_some() => {
            return currency_id(&symbol);
        }
        Some(Preset::DateTime) => "format.datetime",
        Some(Preset::Date) => "format.date",
        Some(Preset::Time) => "format.time",
        Some(Preset::Duration) => "format.duration",
        Some(Preset::Fraction) => "format.fraction",
        _ => "format.general",
    }
    .to_owned()
}

/// Whether this cell carries its anchor's hint (`doc/view-modes.md` §3.2, "drawn once"): the first
/// cell of the anchor on screen, so scrolling moves the hint rather than losing it. Filtered and
/// hidden rows are skipped.
fn hint_here(
    names: &[&grind_sheet::view::NameAnchor],
    (rows, cols): (&[u32], &[u32]),
    hidden: &[u32],
    (row, col): (u32, u32),
) -> bool {
    names.iter().any(|anchor| {
        let first_col = cols.iter().find(|c| anchor.cols.contains(c));
        let first_row = rows
            .iter()
            .find(|r| anchor.rows.contains(r) && !hidden.contains(r));
        first_row == Some(&row) && first_col == Some(&col)
    })
}

/// Which edges of a name anchor's range this cell sits on, space-separated for `data-anchor`: a
/// range is outlined to say how far it reaches, and a single cell needs none. The stylesheet reads
/// each edge word with `~=` into a `border-*`, one attribute per boundary cell.
fn anchor_edges(names: &[&grind_sheet::view::NameAnchor], row: u32, col: u32) -> String {
    let mut edges = Vec::new();
    for anchor in names {
        if !anchor.is_range() || !anchor.rows.contains(&row) || !anchor.cols.contains(&col) {
            continue;
        }
        if row == anchor.rows.start {
            edges.push("top");
        }
        if row == anchor.rows.end - 1 {
            edges.push("bottom");
        }
        if col == anchor.cols.start {
            edges.push("left");
        }
        if col == anchor.cols.end - 1 {
            edges.push("right");
        }
    }
    edges.join(" ")
}

/// The status line's reading of a selection — `B8:C10 · Sum 9,391.13 · Count 4 · Average …`, the
/// range alone when it holds nothing, and **nothing for one cell**, which the address box already
/// shows. `App::preview` over generated formulas: `COUNTA`, since Count is of what is there, and
/// Sum and Average only when there is a number. The range is clamped to the used extent first.
fn summary(app: &App, sheet: usize, start: Pos, end: Pos) -> String {
    if start == end {
        return String::new();
    }
    let address = format!("{}:{}", a1::format(None, start), a1::format(None, end));
    let Ok((rows, cols)) = app.used_extent(sheet) else {
        return address;
    };
    let end = Pos::new(
        end.row.min(rows.saturating_sub(1)),
        end.col.min(cols.saturating_sub(1)),
    );
    if rows == 0 || cols == 0 || end.row < start.row || end.col < start.col {
        return address;
    }
    let range = format!("[.{}:.{}]", a1::format(None, start), a1::format(None, end));
    // Evaluated one row past the used extent, since somewhere inside the range would be a
    // circular reference.
    let at = Pos::new(rows, 0);
    let of = |formula: String| match app.preview(sheet, at, &formula) {
        Ok(CellValue::Number(n)) => Some(n),
        _ => None,
    };
    let count = of(format!("=COUNTA({range})")).unwrap_or(0.0);
    if count == 0.0 {
        return address;
    }
    let mut parts = vec![address];
    if let Some(sum) = of(format!("=SUM({range})"))
        && let Some(average) = of(format!("=AVERAGE({range})"))
    {
        parts.push(format!("Sum {}", app.display_number(sum)));
        parts.push(format!("Count {}", app.display_number(count)));
        parts.push(format!("Average {}", app.display_number(average)));
    } else {
        parts.push(format!("Count {}", app.display_number(count)));
    }
    parts.join(" · ")
}

/// A `CellStyle` as inline CSS. ODF's `fo:` vocabulary is CSS's near enough — both took it from
/// XSL — so values pass through as the document wrote them, and what this shell does not
/// understand goes to the browser rather than being dropped.
fn css_of(style: Option<&CellStyle>, value: &CellValue, dark: bool) -> String {
    let mut css = String::new();
    match look::align(value, style) {
        // The stylesheet's own.
        look::Align::Left => {}
        look::Align::Center => css.push_str("text-align:center;"),
        look::Align::Right => css.push_str("text-align:right;"),
    }
    let Some(style) = style else {
        return css;
    };
    fn set(css: &mut String, property: &str, value: Option<&String>) {
        if let Some(value) = value {
            let _ = write!(css, "{property}:{value};");
        }
    }
    set(&mut css, "font-weight", style.font_weight.as_ref());
    set(&mut css, "font-style", style.font_style.as_ref());
    set(&mut css, "font-size", style.font_size.as_ref());
    let lines: Vec<&str> = [
        (style.is_underlined(), "underline"),
        (style.is_struck(), "line-through"),
    ]
    .into_iter()
    .filter_map(|(on, line)| on.then_some(line))
    .collect();
    if !lines.is_empty() {
        let _ = write!(css, "text-decoration:{};", lines.join(" "));
    }
    // An indent is ODF's paragraph margin, which in a cell is CSS's first-line indent: the
    // cell's own padding stays where the grid put it.
    set(&mut css, "text-indent", style.indent.as_ref());
    // The document's colour, made to read on the page it lands on (`crate::ink`).
    let ink = crate::ink::color(style.color.as_deref(), style.background.as_deref(), dark);
    set(&mut css, "color", ink.as_ref());
    let fill = style
        .background
        .as_deref()
        .map(|fill| crate::ink::fill_color(fill, dark));
    set(&mut css, "background-color", fill.as_ref());
    // `automatic` is ODF's "you decide", which in CSS is saying nothing at all.
    if style
        .vertical_align
        .as_deref()
        .is_some_and(|v| v != "automatic")
    {
        set(&mut css, "vertical-align", style.vertical_align.as_ref());
    }
    if let Some(wrap) = &style.wrap {
        css.push_str(match wrap.as_str() {
            "wrap" => "white-space:normal;",
            _ => "white-space:nowrap;",
        });
    }
    for (edge, value) in EDGES.iter().zip(&style.borders) {
        set(&mut css, &format!("border-{edge}"), value.as_ref());
    }
    css
}

/// A cell's data bar as CSS: layers of its background, since its size on the page is the
/// browser's to know.
fn bar_css(bar: &grind_sheet::Bar, style: Option<&CellStyle>, dark: bool) -> String {
    // Only its colours are asked for here, whatever the size.
    let (page, ink) = crate::ink::page(dark);
    let (own, fill) = (
        style.and_then(|style| style.color.as_deref()),
        style.and_then(|style| style.background.as_deref()),
    );
    let fill_css = fill.map(|fill| crate::ink::fill_color(fill, dark));
    let ground = fill_css.as_deref().and_then(color::parse).unwrap_or(page);
    let own_css = crate::ink::color(own, fill, dark);
    let ink = own_css.as_deref().and_then(color::parse).unwrap_or(ink);
    let paint = bar.paint([0.0, 0.0, 100.0, 20.0], ground, ink, 1.0);
    let (first, wide) = (bar.from.min(bar.to), (bar.to - bar.from).abs());
    // Two pixels are left free on every side, so what is `at` along the rest is at
    // `2px + at * (100% - 4px)`. A background's position counts from what its own size leaves:
    // `pull` of that, and the pixels that then are missing.
    let pull = if wide < 1.0 {
        first / (1.0 - wide)
    } else {
        0.0
    };
    let layer = |colors: (Rgb, Rgb), inset: f64, least: f64| {
        let short = 4.0 * wide + 2.0 * inset;
        let (left, right) = (crate::ink::hex(colors.0), crate::ink::hex(colors.1));
        let place = pull * 100.0;
        let past = 2.0 + inset - 4.0 * first - pull * short;
        [
            &format!("linear-gradient(90deg,{left},{right})"),
            &format!("calc({place:.2}% + {past:.2}px)"),
            "50% /",
            &format!("max({least}px,calc({:.2}% - {short:.2}px))", wide * 100.0),
            &format!("calc(100% - {}px)", 4.0 + 2.0 * inset),
            "no-repeat",
        ]
        .join(" ")
    };
    let mut layers = Vec::new();
    if let Some((_, ink)) = paint.axis {
        let (at, ink) = (bar.axis.unwrap_or_default(), crate::ink::hex(ink));
        layers.push(
            [
                &format!("linear-gradient({ink},{ink})"),
                &format!("calc({:.2}% + {:.2}px)", at * 100.0, 2.0 - 3.0 * at),
                "0 / 1px 100%",
                "no-repeat",
            ]
            .join(" "),
        );
    }
    if paint.bar.is_some() {
        layers.push(layer(paint.fill, 1.0, 0.0));
        layers.push(layer((paint.border, paint.border), 0.0, 2.0));
    }
    let mut css = String::new();
    if !layers.is_empty() {
        let layers = layers.join(",");
        let _ = write!(css, "background:{layers};");
        if let Some(fill) = &fill_css {
            let _ = write!(css, "background-color:{fill};");
        }
    }
    if !bar.show_value {
        css.push_str("color:transparent;");
    }
    css
}

fn attribute(element: &Element, name: &str) -> Option<u32> {
    element.get_attribute(name)?.parse().ok()
}

fn closest_number(element: &Element, selector: &str, name: &str) -> Option<u32> {
    attribute(&element.closest(selector).ok()??, name)
}

// --- wiring ---

fn wire_grid(ui: &Rc<Ui>) -> Result<(), JsValue> {
    let keys = ui.clone();
    listen(&ui.dom.surface, "keydown", move |event: KeyboardEvent| {
        keys.on_key(&event);
    })?;

    // One listener for the whole grid rather than one per cell: the cells are
    // rebuilt every frame, and a listener each would be a listener each frame.
    let click = ui.clone();
    listen(&ui.dom.surface, "mousedown", move |event: MouseEvent| {
        if menu::opens(&event) {
            return;
        }
        // On the press: the repaint it asks for replaces the button before a click would come.
        let arrow = event
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|t| t.closest(".head-menu").ok().flatten());
        if let Some(arrow) = arrow {
            event.prevent_default();
            return crate::with_shell(|shell| shell.menu_under(&arrow));
        }
        click.dragging.set(Some(Drag::Cells));
        if let Err(error) = click.on_click(&event) {
            web_sys::console::error_1(&error);
        }
    })?;

    // Dragging a rectangle out: every move with the button down extends the
    // selection, which is the gesture every grid has and this one did not.
    let drag = ui.clone();
    listen(&ui.dom.surface, "mousemove", move |event: MouseEvent| {
        // A held chart follows the window's own listener below, which a drag off the grid
        // still reaches.
        if drag.chart_grab.get().is_some() {
            return;
        }
        // A column being sized follows the pointer by its `<col>` element, which is what a fixed
        // table lays its columns out from; the document waits for the button to come up.
        if let Some(mut sizing) = drag.sizing.get() {
            sizing.now = (sizing.width + f64::from(event.client_x()) - sizing.from).max(8.0);
            drag.sizing.set(Some(sizing));
            if let Some(col) = drag.dom.cols.children().item(sizing.index) {
                let _ = col.set_attribute("style", &format!("width:{:.1}px", sizing.now));
            }
            return;
        }
        if drag.filling.get().is_some() {
            if let Some(pos) = cell_at(&event) {
                drag.filling.set(Some(pos));
                drag.set_message(tr!(
                    "Fill to {cell}",
                    cell = grind_sheet::a1::format(None, pos)
                ));
            }
            return;
        }
        if drag.editing.get() {
            return;
        }
        let pos = match drag.dragging.get() {
            Some(Drag::Cells) => cell_at(&event),
            Some(Drag::Cols) => track_at(&event, "data-col").map(|col| Pos::new(0, col)),
            Some(Drag::Rows) => track_at(&event, "data-row").map(|row| Pos::new(row, 0)),
            None => None,
        };
        let Some(pos) = pos else { return };
        let anchor = drag.selection.get().anchor;
        if drag.selection.get().active != pos {
            drag.set_selection(Selection {
                anchor,
                active: pos,
            });
        }
    })?;

    // On the *window*, not the surface: a drag that ends outside it still ends.
    if let Some(window) = web_sys::window() {
        let held = ui.clone();
        listen(&window, "mousemove", move |event: MouseEvent| {
            held.chart_drag(&event);
        })?;
        let release = ui.clone();
        listen(&window, "mouseup", move |_: MouseEvent| {
            release.dragging.set(None);
            if let Some(to) = release.filling.take() {
                release.fill_to(to);
            }
            release.chart_release();
            if let Some(sizing) = release.sizing.take() {
                release.size_column(sizing);
            }
        })?;
    }

    // Double-clicking a chart changes it — the same as Return on a selected one.
    let change = ui.clone();
    listen(&ui.dom.charts, "dblclick", move |event: MouseEvent| {
        event.prevent_default();
        change.run("chart.restyle");
    })?;
    let tabs = ui.clone();
    listen(&ui.dom.tabs, "click", move |event: MouseEvent| {
        if let Err(error) = tabs.on_click(&event) {
            web_sys::console::error_1(&error);
        }
    })?;

    // A tab let go on another moves its sheet to that place.
    let held = ui.clone();
    listen(&ui.dom.tabs, "mousedown", move |event: MouseEvent| {
        let target = event.target().and_then(|t| t.dyn_into::<Element>().ok());
        let sheet = target.and_then(|t| closest_number(&t, "button.tab", "data-sheet"));
        held.tab_held.set(sheet.map(|s| s as usize));
    })?;
    let dropped = ui.clone();
    listen(&ui.dom.tabs, "mouseup", move |event: MouseEvent| {
        let target = event.target().and_then(|t| t.dyn_into::<Element>().ok());
        let onto = target.and_then(|t| closest_number(&t, "button.tab", "data-sheet"));
        if let (Some(from), Some(to)) = (dropped.tab_held.take(), onto) {
            let to = to as usize;
            if from != to && dropped.app.move_sheet(from, to).is_ok() {
                let _ = dropped.switch_to(to);
            }
        }
    })?;

    // Double-clicking a tab renames the sheet it names — the gesture every
    // spreadsheet's tab bar has, and the reason there is no rename button.
    let rename = ui.clone();
    listen(&ui.dom.tabs, "dblclick", move |event: MouseEvent| {
        rename.run("sheet.rename");
        event.prevent_default();
    })?;

    // The address box: type a cell, a range or a name and go there. Taking the keyboard selects
    // what it says, so what is typed replaces it.
    let chosen = ui.clone();
    listen(&ui.dom.address, "focus", move |_: Event| {
        chosen.dom.address.select();
    })?;
    let address = ui.clone();
    listen(&ui.dom.address, "keydown", move |event: KeyboardEvent| {
        match event.key().as_str() {
            "Enter" => {
                event.prevent_default();
                let where_ = address.dom.address.value();
                address.go_to(where_.trim());
            }
            "Escape" => {
                event.prevent_default();
                let _ = address.focus();
                address.request_repaint();
            }
            _ => {}
        }
        // Every other key belongs to the input, including the arrows — this is a
        // text field, and the grid's own keymap must not reach into it.
        event.stop_propagation();
    })?;

    let wheel = ui.clone();
    listen(&ui.dom.surface, "wheel", move |event: WheelEvent| {
        wheel.on_wheel(&event);
    })?;
    wire_touch(ui)
}

/// Fingers on the grid: one scrolls it, two zoom it. Pointer events rather than touch events,
/// because a repaint replaces the cell under the finger and a touch stays with the cell it began
/// on; a moving finger is captured by the grid instead. A tap moves nothing, so it stays the
/// browser's mouse events, as a click.
fn wire_touch(ui: &Rc<Ui>) -> Result<(), JsValue> {
    let pressed = ui.clone();
    listen(
        &ui.dom.surface,
        "pointerdown",
        move |event: PointerEvent| {
            let finger = event.pointer_type() != "mouse";
            pressed.touch.set(finger);
            if finger {
                let mut fingers = pressed.fingers.borrow_mut();
                fingers.retain(|(id, _)| *id != event.pointer_id());
                fingers.push((event.pointer_id(), point(&event)));
                pressed
                    .gesture
                    .set(gesture_of(&fingers, pressed.zoom.get()));
            }
        },
    )?;
    let moved = ui.clone();
    listen(
        &ui.dom.surface,
        "pointermove",
        move |event: PointerEvent| {
            let id = event.pointer_id();
            let points = {
                let mut fingers = moved.fingers.borrow_mut();
                let Some(finger) = fingers.iter_mut().find(|(at, _)| *at == id) else {
                    return;
                };
                finger.1 = point(&event);
                fingers.iter().map(|(_, at)| *at).collect::<Vec<_>>()
            };
            let Some(gesture) = moved.gesture.get() else {
                return;
            };
            let _ = moved.dom.surface.set_pointer_capture(id);
            match (gesture, points.as_slice()) {
                (touch::Gesture::Pan { .. }, &[at]) => {
                    let (widths, heights) = (moved.widths(), moved.heights());
                    let ((rows, cols), now) = touch::pan(
                        gesture,
                        at,
                        moved.scroll.get(),
                        moved.zoom.get(),
                        &widths,
                        &heights,
                    );
                    moved.gesture.set(Some(now));
                    if (rows, cols) != (0, 0) {
                        moved.scroll.set(moved.past_frozen(layout::scrolled_by(
                            moved.scrolled(),
                            rows,
                            cols,
                        )));
                        moved.request_repaint();
                    }
                }
                (touch::Gesture::Pinch { .. }, &[a, b]) => {
                    if let Some(zoom) = touch::pinch(gesture, distance(a, b)) {
                        moved.zoom_to(zoom);
                    }
                }
                _ => {}
            }
        },
    )?;
    for end in ["pointerup", "pointercancel"] {
        let ended = ui.clone();
        listen(&ui.dom.surface, end, move |event: PointerEvent| {
            let mut fingers = ended.fingers.borrow_mut();
            fingers.retain(|(id, _)| *id != event.pointer_id());
            ended.gesture.set(gesture_of(&fingers, ended.zoom.get()));
        })?;
    }
    Ok(())
}

fn point(event: &PointerEvent) -> (f64, f64) {
    (f64::from(event.client_x()), f64::from(event.client_y()))
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The gesture the fingers now down begin: none, a pan, or a pinch.
fn gesture_of(fingers: &[(i32, (f64, f64))], zoom: f64) -> Option<touch::Gesture> {
    match *fingers {
        [(_, at)] => Some(touch::Gesture::Pan {
            at,
            carry: (0.0, 0.0),
        }),
        [(_, a), (_, b)] => Some(touch::Gesture::Pinch {
            apart: distance(a, b),
            zoom,
        }),
        _ => None,
    }
}

/// The cell a pointer event landed on, from the address the cell carries.
fn cell_at(event: &MouseEvent) -> Option<Pos> {
    let target = event.target()?.dyn_into::<Element>().ok()?;
    let cell = target.closest("td.cell").ok()??;
    Some(Pos::new(
        attribute(&cell, "data-row")?,
        attribute(&cell, "data-col")?,
    ))
}

/// The column (`data-col`) or row (`data-row`) a pointer event is over, by its header or a cell.
fn track_at(event: &MouseEvent, name: &str) -> Option<u32> {
    let target = event.target()?.dyn_into::<Element>().ok()?;
    closest_number(&target, &format!("[{name}]"), name)
}

fn wire_editor(ui: &Rc<Ui>) -> Result<(), JsValue> {
    // The formula bar has its own key listener: the surface's does not see these,
    // because focus is in the `<input>`.
    let keys = ui.clone();
    listen(&ui.dom.formula, "keydown", move |event: KeyboardEvent| {
        keys.on_key(&event);
    })?;

    // The bar taking the keyboard opens the cell as it is, the caret left where the click put it:
    // without an edit its keys would be the grid's, and the first one typed replace the cell.
    let focused = ui.clone();
    listen(&ui.dom.formula, "focus", move |_: Event| {
        if !focused.editing.replace(true) {
            focused.set_message(String::new());
            focused.request_repaint();
            if let Err(error) = focused.refresh_assist() {
                web_sys::console::error_1(&error);
            }
        }
    })?;

    // Every keystroke repaints, which is what mirrors the text into the cell being edited.
    let input = ui.clone();
    listen(&ui.dom.formula, "input", move |_: Event| {
        input.editing.set(true);
        input.request_repaint();
        if let Err(error) = input.refresh_assist() {
            web_sys::console::error_1(&error);
        }
    })?;

    // Neither a click nor an arrow key changes the text, so `input` never fires for them —
    // and the band has to catch up to a caret the mouse or the browser's own text handling
    // just moved.
    let moved = ui.clone();
    listen(&ui.dom.formula, "keyup", move |_: Event| {
        moved.request_repaint();
        if let Err(error) = moved.refresh_assist() {
            web_sys::console::error_1(&error);
        }
    })?;
    let clicked = ui.clone();
    listen(&ui.dom.formula, "click", move |_: Event| {
        clicked.request_repaint();
        if let Err(error) = clicked.refresh_assist() {
            web_sys::console::error_1(&error);
        }
    })
}

/// The autofilter's popover: typing narrows the list, "Select all" and the values are ticked or
/// unticked, and Clear, Apply or Enter answers.
fn wire_filter_menu(ui: &Rc<Ui>) -> Result<(), JsValue> {
    let typed = ui.clone();
    listen(&ui.dom.filter_search, "input", move |_: Event| {
        let text = typed.dom.filter_search.value();
        typed.with_filter(|picker| picker.search(&text));
        let _ = typed.list_filter();
    })?;

    let keys = ui.clone();
    listen(
        &ui.dom.filter_menu,
        "keydown",
        move |event: KeyboardEvent| {
            event.stop_propagation();
            let target = event.target();
            let searching = target.as_ref() == Some(keys.dom.filter_search.as_ref());
            match event.key().as_str() {
                "Escape" => {
                    event.prevent_default();
                    keys.close_filter_menu();
                    let _ = keys.dom.focus_grid();
                }
                "Enter" if searching => {
                    event.prevent_default();
                    keys.apply_filter(Picker::apply);
                }
                "ArrowDown" if searching => {
                    event.prevent_default();
                    let first = keys.dom.filter_list.query_selector("input").ok().flatten();
                    if let Some(first) =
                        first.and_then(|first| first.dyn_into::<HtmlElement>().ok())
                    {
                        let _ = first.focus();
                    }
                }
                _ => {}
            }
        },
    )?;

    let all = ui.clone();
    listen(&ui.dom.filter_all, "change", move |_: Event| {
        let checked = all.dom.filter_all.checked();
        all.with_filter(|picker| picker.tick_all(checked));
        let _ = all.list_filter();
    })?;

    // One listener for the whole list rather than one per checkbox, since the list is
    // rebuilt with every letter typed.
    let list = ui.clone();
    listen(&ui.dom.filter_list, "change", move |event: Event| {
        let check = (event.target()).and_then(|at| at.dyn_into::<HtmlInputElement>().ok());
        if let Some(check) = check
            && let Some(at) = (check.get_attribute("data-at")).and_then(|at| at.parse().ok())
        {
            list.with_filter(|picker| picker.tick(at, check.checked()));
            list.sync_filter_all();
        }
    })?;

    let add = ui.clone();
    listen(&ui.dom.filter_add, "change", move |_: Event| {
        let adds = add.dom.filter_add.checked();
        add.with_filter(|picker| picker.add(adds));
    })?;

    let clear = ui.clone();
    listen(&ui.dom.filter_clear, "click", move |_: Event| {
        clear.apply_filter(|picker| Some(picker.clear()));
    })?;

    let apply = ui.clone();
    listen(&ui.dom.filter_apply, "click", move |_: Event| {
        apply.apply_filter(Picker::apply);
    })
}

/// A cell's list: the arrows move, Enter or a click types the entry, and anywhere else closes it.
fn wire_list_menu(ui: &Rc<Ui>) -> Result<(), JsValue> {
    let menu = &ui.dom.list_menu;
    // A press takes the focus from the list in some browsers, which closes it before the click.
    listen(menu, "mousedown", move |event: MouseEvent| {
        event.prevent_default();
    })?;
    let picked = ui.clone();
    listen(menu, "click", move |event: MouseEvent| {
        let row = (event.target())
            .and_then(|target| target.dyn_into::<Element>().ok())
            .and_then(|target| target.closest("[data-input]").ok()?);
        if let Some(input) = row.and_then(|row| row.get_attribute("data-input")) {
            picked.choose(&input);
        }
    })?;
    let moved = ui.clone();
    listen(menu, "keydown", move |event: KeyboardEvent| {
        if let Some(step) = crate::menu::Step::of(&event.key()) {
            event.prevent_default();
            crate::menu::step(&moved.dom.list_menu, step);
        } else if event.key() == "Tab" {
            event.prevent_default();
            moved.close_filter_menu();
        }
        event.stop_propagation();
    })?;
    let left = ui.clone();
    listen(menu, "focusout", move |event: web_sys::FocusEvent| {
        let to = event
            .related_target()
            .and_then(|to| to.dyn_into::<web_sys::Node>().ok());
        if !left.dom.list_menu.contains(to.as_ref()) {
            left.dom.list_menu.set_hidden(true);
        }
    })
}

/// The date field: a day picked in the browser's calendar is entered at once; one typed into the
/// field, which changes with every digit, with Enter or the button.
fn wire_date_menu(ui: &Rc<Ui>) -> Result<(), JsValue> {
    let typed = Rc::new(Cell::new(false));
    let (keys, on_key) = (ui.clone(), typed.clone());
    listen(&ui.dom.date_menu, "keydown", move |event: KeyboardEvent| {
        on_key.set(true);
        match event.key().as_str() {
            "Enter" => {
                event.prevent_default();
                keys.choose_date();
            }
            "Escape" => {
                event.prevent_default();
                keys.close_filter_menu();
            }
            _ => {}
        }
        event.stop_propagation();
    })?;
    let on_focus = typed.clone();
    listen(&ui.dom.date_input, "focus", move |_: Event| {
        on_focus.set(false);
    })?;
    let picked = ui.clone();
    listen(&ui.dom.date_input, "change", move |_: Event| {
        if !typed.get() {
            picked.choose_date();
        }
    })?;
    let set = ui.clone();
    listen(&ui.dom.date_set, "click", move |_: Event| set.choose_date())?;
    let left = ui.clone();
    listen(
        &ui.dom.date_menu,
        "focusout",
        move |event: web_sys::FocusEvent| {
            let to = event
                .related_target()
                .and_then(|to| to.dyn_into::<web_sys::Node>().ok());
            // The browser's calendar takes the focus to nowhere.
            if to.is_some() && !left.dom.date_menu.contains(to.as_ref()) {
                left.dom.date_menu.set_hidden(true);
            }
        },
    )
}

/// A plain number that does not fit narrows first, to the first shorter spelling that fits
/// (`Viewport::narrower`), else becomes **`###`** (`numfmt::overflow`) — the stylesheet clips, so
/// `3,710.00 €` in a narrow column would read `3,710.0`. Measured after the rows are laid out: a
/// cell whose content is wider than its box (`scrollWidth > clientWidth`) is measured once more
/// with ten hashes in its font and given as many as fit, padding taken off both. One that fits
/// with `td.tight`'s one pixel of padding is drawn so instead. jsdom reports
/// widths of zero, so the smoke test sees numbers unchanged.
fn hash_overflowing(cells: &[(web_sys::Element, Vec<String>)]) -> Result<(), JsValue> {
    /// `.grid td`'s `padding: 0 4px`, both sides.
    const PADDING: f64 = 8.0;
    for (cell, narrower) in cells {
        let (scroll, client) = (cell.scroll_width(), cell.client_width());
        if client <= 0 || scroll <= client {
            continue;
        }
        // Tight first: a number gives up its padding before it gives up being read.
        cell.class_list().add_1("tight")?;
        if cell.scroll_width() <= client {
            continue;
        }
        cell.class_list().remove_1("tight")?;
        // What is heard is the number, whatever there is room to show of it.
        cell.set_attribute("aria-label", &cell.text_content().unwrap_or_default())?;
        if narrower.iter().any(|shorter| {
            cell.set_text_content(Some(shorter));
            cell.scroll_width() <= client
        }) {
            continue;
        }
        cell.set_text_content(Some("##########"));
        let hash = (f64::from(cell.scroll_width()) - PADDING) / 10.0;
        let room = f64::from(client) - PADDING;
        cell.set_text_content(Some(&grind_sheet::numfmt::overflow(room, hash)));
    }
    Ok(())
}

/// Text too wide for its cell runs on into the empty cells beside it — rightwards from the start,
/// leftwards from the end, both ways from the middle — and stops at the first that is not, as
/// every other window draws it. A `<td>` clips, so the content moves into a `.spill` span placed
/// over that run; measured after layout like [`hash_overflowing`], and a no-op under jsdom.
fn spill(cells: &[(web_sys::Element, Align, VAlign)]) -> Result<(), JsValue> {
    /// `.grid td`'s `padding: 0 4px`, one side.
    const PAD: i32 = 4;
    /// How far the empty cells after (or before) `cell` reach, in pixels.
    fn run(cell: &web_sys::Element, forward: bool) -> i32 {
        let mut reach = 0;
        let mut next = if forward {
            cell.next_element_sibling()
        } else {
            cell.previous_element_sibling()
        };
        while let Some(neighbour) = next {
            let empty = neighbour.class_list().contains("cell")
                && neighbour.child_element_count() == 0
                && neighbour.text_content().unwrap_or_default().is_empty()
                && !neighbour.has_attribute("colspan");
            if !empty {
                break;
            }
            reach += neighbour
                .dyn_ref::<HtmlElement>()
                .map_or(0, HtmlElement::offset_width);
            next = if forward {
                neighbour.next_element_sibling()
            } else {
                neighbour.previous_element_sibling()
            };
        }
        reach
    }
    for (cell, align, valign) in cells {
        let (scroll, client) = (cell.scroll_width(), cell.client_width());
        if client <= 0 || scroll <= client {
            continue;
        }
        let room = client - 2 * PAD;
        let (left, width) = match align {
            Align::Left => (PAD, room + run(cell, true)),
            Align::Right => {
                let more = run(cell, false);
                (PAD - more, room + more)
            }
            Align::Center => {
                let more = run(cell, true).min(run(cell, false));
                (PAD - more, room + 2 * more)
            }
        };
        let document = cell.owner_document().ok_or("no document")?;
        let span = document.create_element("span")?;
        span.set_class_name("spill");
        span.set_attribute(
            "style",
            &format!(
                "left:{left}px;width:{width}px;align-items:{};justify-content:{}",
                match valign {
                    VAlign::Top => "flex-start",
                    VAlign::Middle => "center",
                    VAlign::Bottom => "flex-end",
                },
                match align {
                    Align::Left => "flex-start",
                    Align::Center => "center",
                    Align::Right => "flex-end",
                },
            ),
        )?;
        // One inline box inside the flex one, so the spaces around a misspelt word's own span
        // are not trimmed as the edges of separate flex items.
        let line = document.create_element("span")?;
        while let Some(child) = cell.first_child() {
            line.append_child(&child)?;
        }
        span.append_child(&line)?;
        cell.append_child(&span)?;
        cell.class_list().add_1("spilling")?;
    }
    Ok(())
}

fn fit_on_open() -> bool {
    crate::settings::load().on(grind_sheet::fit::ON_OPEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_is_a_rectangle_whichever_way_it_was_dragged() {
        let up = Selection {
            anchor: Pos::new(4, 4),
            active: Pos::new(1, 2),
        };
        assert_eq!(up.rect(), (Pos::new(1, 2), Pos::new(4, 4)));
        assert!(up.contains(2, 3));
        assert!(!up.contains(5, 3));
        assert_eq!(
            Selection::at(Pos::new(2, 2)).rect(),
            (Pos::new(2, 2), Pos::new(2, 2))
        );
    }

    #[test]
    fn the_status_line_adds_up_a_range_and_is_quiet_for_one_cell() {
        let app = App::new();
        for (row, value) in [(0, "10"), (1, "20.5"), (2, "Label")] {
            app.enter(0, Pos::new(row, 1), value, RecalcMode::Document)
                .expect("enters");
        }
        assert_eq!(summary(&app, 0, Pos::new(0, 1), Pos::new(0, 1)), "");
        assert_eq!(
            summary(&app, 0, Pos::new(0, 1), Pos::new(2, 1)),
            "B1:B3 · Sum 30.5 · Count 3 · Average 15.25"
        );
        assert_eq!(
            summary(&app, 0, Pos::new(2, 1), Pos::new(2, 2)),
            "B3:C3 · Count 1",
            "text counts and does not add"
        );
        assert_eq!(summary(&app, 0, Pos::new(5, 5), Pos::new(6, 6)), "F6:G7");
    }

    #[test]
    fn a_style_becomes_the_css_the_document_asked_for() {
        let style = CellStyle {
            font_weight: Some("bold".into()),
            background: Some("#ffdc00".into()),
            borders: [Some("0.06pt solid #000000".into()), None, None, None],
            ..CellStyle::default()
        };
        let css = css_of(Some(&style), &CellValue::Empty, false);
        assert!(css.contains("font-weight:bold;"), "{css}");
        assert!(css.contains("background-color:#ffdc00;"), "{css}");
        assert!(css.contains("border-left:0.06pt solid #000000;"), "{css}");
        assert!(!css.contains("border-right"), "{css}");
    }

    #[test]
    fn a_data_bar_is_a_layer_of_the_cells_background() {
        let bar = |from, to, show_value| grind_sheet::Bar {
            from,
            to,
            axis: (from > 0.0).then_some(from),
            color: "#4a86c8".into(),
            axis_color: None,
            gradient: true,
            show_value,
        };
        let css = bar_css(&bar(0.0, 0.25, true), None, false);
        assert!(css.contains("linear-gradient(90deg,#"), "{css}");
        assert!(css.contains("max(2px,calc(25.00% - 1.00px))"), "{css}");
        assert!(!css.contains("transparent"), "{css}");
        assert_eq!(css.matches("linear-gradient").count(), 2, "{css}");
        let css = bar_css(&bar(0.5, 0.25, false), None, true);
        assert_eq!(
            css.matches("linear-gradient").count(),
            3,
            "with the axis: {css}"
        );
        assert!(css.contains("color:transparent;"), "{css}");
        assert_eq!(bar_css(&bar(0.0, 0.0, true), None, false), "");
    }

    #[test]
    fn a_number_right_aligns_until_the_document_says_otherwise() {
        let number = CellValue::Number(1.0);
        assert_eq!(css_of(None, &number, false), "text-align:right;");
        assert_eq!(css_of(None, &CellValue::Empty, false), "");
        assert_eq!(
            css_of(None, &CellValue::Bool(true), false),
            "text-align:center;"
        );
        let centred = CellStyle {
            align: Some("center".into()),
            ..CellStyle::default()
        };
        let css = css_of(Some(&centred), &number, false);
        assert!(css.contains("text-align:center;"), "{css}");
        assert!(!css.contains("text-align:right;"), "{css}");
    }

    /// ODF says `automatic` where CSS has nothing to say, and `vertical-align` is
    /// the one property where passing the value through would be invalid.
    #[test]
    fn an_automatic_vertical_alignment_is_left_unsaid() {
        let style = CellStyle {
            vertical_align: Some("automatic".into()),
            ..CellStyle::default()
        };
        assert_eq!(css_of(Some(&style), &CellValue::Empty, false), "");
        let middle = CellStyle {
            vertical_align: Some("middle".into()),
            ..CellStyle::default()
        };
        assert_eq!(
            css_of(Some(&middle), &CellValue::Empty, false),
            "vertical-align:middle;"
        );
    }

    /// A range anchor is outlined on its boundary cells only; a single-cell name gets no edges
    /// (`NameAnchor::is_range`).
    #[test]
    fn a_range_anchor_is_outlined_on_its_boundary_cells_only() {
        let app = App::new();
        app.set_cell(0, Pos::new(0, 0), 1.0).unwrap();
        let sheet_name = app.sheet_name(0).unwrap();
        app.set_name("sales", &format!("[${sheet_name}.$A$1:.$B$3]"))
            .unwrap();
        let overlays = grind_sheet::view::Overlays {
            names: true,
            ..Default::default()
        };
        let viewport = app.get_viewport_with(0, 0..5, 0..5, overlays).unwrap();
        let names: Vec<_> = viewport.names().iter().collect();

        assert_eq!(anchor_edges(&names, 0, 0), "top left");
        assert_eq!(anchor_edges(&names, 0, 1), "top right");
        assert_eq!(anchor_edges(&names, 1, 0), "left");
        assert_eq!(anchor_edges(&names, 2, 1), "bottom right");
        assert_eq!(anchor_edges(&names, 3, 0), "");

        app.set_name("total", &format!("[${sheet_name}.$D$4]"))
            .unwrap();
        let viewport = app.get_viewport_with(0, 0..5, 0..5, overlays).unwrap();
        let names: Vec<_> = viewport.names().iter().collect();
        assert_eq!(anchor_edges(&names, 3, 3), "");
    }

    #[test]
    fn every_currency_is_a_command_that_writes_it_and_reads_back() {
        for (symbol, name) in numfmt::CURRENCIES {
            let id = currency_id(symbol);
            let row = crate::command::SHEET.iter().find(|c| c.id == id).unwrap();
            let title = format!("Number: currency, {name} ({symbol})");
            assert_eq!(row.title.to_lowercase(), title.to_lowercase());
            assert_eq!(named_format(preset_of(&id).unwrap().as_ref()), id);
        }
        let own = numfmt::preset(Kind::Currency, 2, true, "Fr.");
        assert_eq!(named_format(Some(&own)), "format.general");
    }
}
