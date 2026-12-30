// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The grid: a custom widget that draws a rectangle of cells and owns no data. Every paint asks
//! [`App::get_viewport`] for exactly the cells on screen and throws them away, so a 1048576 ×
//! 16384 sheet costs a screenful.
//!
//! **Not `GtkColumnView`**, which is row-oriented, owns a list model, has no rectangular selection
//! and does not virtualise 16384 columns. A `GtkScrollable` drawing in `snapshot()` is more code
//! once and owns nothing.
//!
//! Layout arithmetic is [`crate::geom`]'s and colours [`crate::theme`]'s; this is the drawing.
//!
//! * **GTK 4 has no partial invalidation**, so every change redraws the widget — bounded by the
//!   cells on screen.
//! * **Text overflows into empty neighbours, numbers do not**: a label runs on until it meets
//!   something, a number that will not fit becomes `###` (see [`imp::Grid::draw_cells`]).
//!
//! The selection lives here, as presentation state — an anchor and an active cell, moved by
//! [`crate::keymap`]'s rules.

use grind_core::tr;
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;

use libadwaita::gtk;
use libadwaita::prelude::*;

use grind_sheet::{App, Pos, calendar};
use gtk::{gio, glib};
use libadwaita::subclass::prelude::ObjectSubclassIsExt;

use crate::geom::{GridGeom, MAX_COLS, MAX_ROWS, Sizes};
use crate::keymap::{Dir, Selection};

/// Pixels to an ODF millimetre at 96 dpi, the toolkit's notional density, for a widget whose
/// font is the document's ten points. `imp::Metrics::px_per_mm` is the one lengths are drawn at.
const PX_PER_MM: f64 = 96.0 / 25.4;

/// The gap between a new chart and the block it was made from, in millimetres — about a
/// third of a default column, enough to read as "beside" rather than "stuck to".
const CHART_MARGIN_MM: f64 = 6.0;

/// The narrowest a drag may make a track. Zero is legal in ODF and means *hidden*, which is
/// a feature with its own UI rather than something to arrive at by dragging past the edge.
const MIN_TRACK: f64 = 6.0;

use grind_core::Grip;
use grind_sheet::chart_frame;

/// What a filter button is marked with. A glyph rather than a drawn triangle: the layout is
/// already here for every other piece of text in the grid, and a path builder for one arrow
/// is a second way of drawing.
const CHEVRON: &str = "\u{25be}";

/// The bar under a filtered field's chevron, in pixels.
const UNDERLINE: f64 = 2.0;

/// One wheel notch or one press of the zoom keys, as a factor rather than a step: zooming
/// out and back in again lands where it started.
pub const ZOOM_STEP: f64 = 1.1;

/// Show `day` and its month.
fn show_day(month: &gtk::Calendar, day: calendar::Day) {
    let (y, m, d) = day.ymd();
    let date = glib::DateTime::from_local(y as i32, m as i32, d as i32, 0, 0, 0.0);
    month.select_day(&date.unwrap());
}

fn millis(elapsed: std::time::Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

glib::wrapper! {
    pub struct Grid(ObjectSubclass<imp::Grid>)
        @extends gtk::Widget,
        @implements gtk::Scrollable, gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Grid {
    pub fn new(app: Arc<App>) -> Self {
        let grid: Self = glib::Object::builder().build();
        grid.imp().app.replace(Some(app));
        grid
    }

    /// Which sheet is drawn. Sheet switching is a later milestone; this is how it will
    /// arrive.
    pub fn set_sheet(&self, sheet: usize) {
        self.imp().stop_glide();
        self.imp().scroll_to(0.0, 0.0);
        self.imp().last_scroll_y.set(0.0);
        self.imp().sheet.set(sheet);
        self.imp().selected_chart.set(None);
        self.set_selection(Selection::default());
        self.invalidate();
    }

    /// The document changed: repaint, and forget what was measured from it. Every write notifies
    /// the observer, this widget's own included, so this one call covers the shell.
    pub fn invalidate(&self) {
        let imp = self.imp();
        imp.auto_rows.replace(None);
        imp.explored_at.replace(None);
        // What the selection shows — the formula bar's text, the status bar's sum — reads the
        // document, which just changed under it. An open edit keeps what is being typed.
        if !imp.mode.get().is_editing() {
            imp.refresh_buffer();
            let selection = imp.selection.get();
            for hook in imp.on_selection.borrow().iter() {
                hook(selection);
            }
        }
        self.queue_draw();
    }

    /// Check spelling with `speller` — the one the window's setting attached — or, with `None`,
    /// stop: what the cell menu's Ignore All and Add to Dictionary teach. The underlines come from
    /// the core (`Viewport::misspelt`), so this only redraws.
    pub fn set_speller(&self, speller: Option<Arc<grind_spell::Speller>>) {
        self.imp().speller.replace(speller);
        self.queue_draw();
    }

    /// Which of `doc/view-modes.md`'s overlays this view draws.
    pub fn overlays(&self) -> grind_sheet::view::Overlays {
        self.imp().overlays.get()
    }

    /// Trace a cell's dependencies on the grid, `levels` deep, or with `None` stop.
    pub fn set_trace(&self, trace: Option<(usize, grind_sheet::Pos, usize)>) {
        self.imp().trace.set(trace);
        self.queue_draw();
    }

    pub fn trace(&self) -> Option<(usize, grind_sheet::Pos, usize)> {
        self.imp().trace.get()
    }

    /// Show each formula instead of its result (View ▸ Show Formulas).
    pub fn set_formulas(&self, on: bool) {
        self.imp().formulas.set(on);
        self.queue_draw();
    }

    pub fn formulas(&self) -> bool {
        self.imp().formulas.get()
    }

    /// Draw the overlays, or stop — a reading of the document, so this changes nothing but the
    /// paint, and turning one off restores exactly what was on screen.
    pub fn set_overlays(&self, overlays: grind_sheet::view::Overlays) {
        self.imp().overlays.set(overlays);
        self.queue_draw();
        for hook in self.imp().on_overlays.borrow().iter() {
            hook(overlays);
        }
    }

    /// Told whenever an overlay is switched on or off — the status bar's indication that
    /// role mode is on, which `doc/view-modes.md` §9 asks for by name.
    pub fn connect_overlays_changed(&self, f: impl Fn(grind_sheet::view::Overlays) + 'static) {
        self.imp().on_overlays.borrow_mut().push(Box::new(f));
    }

    pub fn zoom(&self) -> f64 {
        self.imp().zoom.get()
    }

    /// Scale the view. Kept within `grind_sheet::look::within_zoom`; a factor of 1 is the document at the
    /// toolkit's own idea of its size. Anchored on the centre of the view — the keyboard's
    /// zoom; the wheel and a pinch anchor on the pointer instead (`imp::Grid::rezoom`).
    pub fn set_zoom(&self, zoom: f64) {
        self.imp().rezoom(zoom, None);
    }

    /// Told whenever the zoom changes, with the new factor — the status bar's readout.
    pub fn connect_zoom_changed(&self, f: impl Fn(f64) + 'static) {
        self.imp().on_zoom.borrow_mut().push(Box::new(f));
    }

    /// Every used column fitted to what it holds and every row whose height cuts or wastes
    /// lines of its text given it back (`grind_sheet::fit::plan`).
    pub fn autofit_all(&self) {
        self.imp().autofit_all();
    }

    /// Every sheet fitted on screen and nothing written: the fit on opening (`doc/fit.md`).
    pub fn show_fit(&self) {
        let imp = self.imp();
        let Some(app) = imp.app.borrow().clone() else {
            return;
        };
        let room = imp.room();
        let metrics = SheetMetrics::of(self);
        grind_sheet::fit::show_all(&app, |sheet, tracks| {
            grind_sheet::fit::plan_drawn(&app, sheet, tracks, &metrics, room)
        });
        imp.auto_rows.replace(None);
        imp.explored_at.replace(None);
        self.queue_draw();
    }

    /// Every sheet back at the document's own sizes.
    pub fn hide_fit(&self) {
        let imp = self.imp();
        let Some(app) = imp.app.borrow().clone() else {
            return;
        };
        for sheet in 0..app.sheet_count() {
            app.hide_fit(sheet);
        }
        imp.auto_rows.replace(None);
        imp.explored_at.replace(None);
        self.queue_draw();
    }

    /// The selected columns fitted to what they hold (`rows: false`), or the selected rows given
    /// back to their content — the palette's two verbs, the double-click on an edge without
    /// the mouse.
    pub fn fit_selection(&self, rows: bool) {
        let imp = self.imp();
        let (start, end) = imp.selection.get().rect();
        if rows {
            imp.fit_rows(start.row..end.row + 1);
        } else {
            let Some(app) = imp.app.borrow().clone() else {
                return;
            };
            let cols =
                grind_sheet::fit::columns_in_use(&app, imp.sheet.get(), start.col..end.col + 1);
            imp.fit(cols, 0..0);
        }
    }

    /// The selection's calculated values on the clipboard, rather than its formulas.
    pub fn copy_value(&self) {
        self.imp().copy_value();
    }

    /// Fill down or right — the toolbar's twin of Ctrl+D / Ctrl+R.
    pub fn fill(&self, dir: Dir) {
        self.imp().fill(dir);
    }

    /// The clipboard four, as `win.` actions as well as keys — the one spelling a menu item, an
    /// accelerator and a palette row share.
    pub fn copy(&self, cut: bool) {
        self.imp().copy(cut);
    }

    pub fn paste(&self, transpose: bool) {
        self.imp().paste(transpose);
    }

    /// Paste Special's Add, Subtract, Multiply or Divide over the selection
    /// (`App::paste_operation`).
    pub fn paste_operation(&self, operation: grind_sheet::clip::Operation) {
        self.imp().paste_operation(operation);
    }

    /// Clear what is selected — Delete's twin, one undo step (`App::clear_shown`).
    pub fn clear(&self) {
        self.imp().clear();
    }

    /// Merge the selection into one cell, or take every merge in it away — `grind sheet merge`'s
    /// twin, one undo step either way. A whole row or column is cut to the part in use first
    /// (`nav::target`), so a header click followed by Merge is not a million-row merge.
    pub fn merge(&self, merge: bool) {
        let imp = self.imp();
        let Some(app) = imp.app.borrow().clone() else {
            return;
        };
        let sheet = imp.sheet.get();
        let used = app.used_extent(sheet).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(imp.selection.get(), used);
        match merge {
            true if app.merge(sheet, start, end).is_ok() => {
                self.set_selection(Selection::at(start));
            }
            true => {}
            false => {
                let _ = app.unmerge(sheet, start, end);
            }
        }
    }

    /// The selection, or the table around the cursor, sorted by the cursor's column, a heading
    /// row kept in place (`grind_sheet::nav::sort`); the sorted range ends up selected.
    pub fn sort(&self, descending: bool) {
        let imp = self.imp();
        let Some(app) = imp.app.borrow().clone() else {
            return;
        };
        match grind_sheet::nav::sort(&app, imp.sheet.get(), imp.selection.get(), descending) {
            Ok(sorted) => self.set_selection(sorted),
            Err(e) => imp.notice(Notice::Refused(e.to_string())),
        }
    }

    /// Empty rows or columns on `side` of the selection (`nav::insert`), which moves onto them; a
    /// sheet the core refuses says why.
    pub fn insert_lines(&self, side: crate::keymap::Dir) {
        let imp = self.imp();
        let Some(app) = imp.app.borrow().clone() else {
            return;
        };
        self.commit(None);
        if self.is_editing() {
            return;
        }
        match grind_sheet::nav::insert(&app, imp.sheet.get(), imp.selection.get(), side) {
            Ok(inserted) => self.set_selection(inserted),
            Err(e) => imp.notice(Notice::Refused(e.to_string())),
        }
    }

    /// The selected rows (or with `cols`, columns) taken away.
    pub fn delete_lines(&self, cols: bool) {
        self.change_lines(|app, sheet, selection| {
            let (start, end) = selection.rect();
            if cols {
                app.delete_cols(sheet, start.col, end.col - start.col + 1)
            } else {
                app.delete_rows(sheet, start.row, end.row - start.row + 1)
            }
        });
    }

    /// The selected rows (or with `cols`, columns) hidden, or the hidden ones among them shown.
    pub fn hide_lines(&self, cols: bool, hidden: bool) {
        self.change_lines(|app, sheet, selection| {
            if cols {
                let cols = grind_sheet::verbs::cols(selection);
                app.set_col_hidden(sheet, cols, hidden).map(drop)
            } else {
                let rows = grind_sheet::verbs::rows(selection);
                app.set_row_hidden(sheet, rows, hidden).map(drop)
            }
        });
    }

    fn change_lines(&self, change: impl Fn(&App, usize, Selection) -> grind_sheet::Result<()>) {
        let imp = self.imp();
        let Some(app) = imp.app.borrow().clone() else {
            return;
        };
        // What will not store stays open, and the cells under it must not move.
        self.commit(None);
        if self.is_editing() {
            return;
        }
        match change(&app, imp.sheet.get(), imp.selection.get()) {
            Ok(()) => self.queue_draw(),
            Err(e) => imp.notice(Notice::Refused(e.to_string())),
        }
    }

    /// Select the used extent — Ctrl+A's twin, `grind_sheet::nav::all`: the active cell stays
    /// at A1, so the view goes home rather than to the far corner.
    pub fn select_all(&self) {
        let Some(app) = self.imp().app.borrow().clone() else {
            return;
        };
        self.set_selection(grind_sheet::nav::all(
            &app,
            self.imp().sheet.get(),
            self.selection(),
        ));
    }

    /// Offer the active cell's list under it. Whether it has one.
    pub fn choose(&self) -> bool {
        self.imp().choose()
    }

    /// Enter today's date, or put it at the caret of the cell being edited.
    pub fn insert_today(&self) {
        self.imp().insert_today();
    }

    /// Offer a calendar under the active cell.
    pub fn pick_date(&self) {
        self.imp().pick_date();
    }

    /// Filter the selection, or clear the filter the sheet already has (§9.4) — the
    /// toolbar's twin of `sheet filter <range>` and `sheet filter --clear`.
    pub fn toggle_filter(&self) {
        self.imp().toggle_filter();
    }

    /// Whether the sheet has an autofilter, which is what the toolbar button labels itself
    /// from: the same button clears one and creates one, so it has to say which.
    pub fn has_filter(&self) -> bool {
        self.imp().filter().is_some()
    }

    /// Where a new chart of the block `start..=end` goes, as ODF lengths `(x, y)`: a column's gap
    /// to the right of its last column, level with its first row, so it never lands on its own
    /// figures. From the sheet's track sizes (hidden at zero), zoom removed: a chart's place is a
    /// length on the sheet.
    pub fn anchor_beside(&self, start: Pos, end: Pos) -> (String, String) {
        self.imp().anchor_beside(start, end)
    }

    /// Light up what an undo or a redo just changed, fading out over [`grind_core::color::FLASH_MS`],
    /// and scroll it into view if it is on this sheet.
    pub fn flash(&self, footprint: grind_sheet::Footprint) {
        let imp = self.imp();
        if footprint.sheet != imp.sheet.get() {
            return;
        }
        if let Some(at) = footprint.reveal(imp.selection.get().active) {
            imp.scroll_into_view(at);
        }
        let ticking = imp
            .flash
            .replace(Some((footprint, std::time::Instant::now())))
            .is_some();
        if !ticking {
            self.add_tick_callback(|grid, _| {
                grid.queue_draw();
                let imp = grid.imp();
                let alive = imp.flash.get().is_some_and(|(_, at)| {
                    grind_core::color::flash(millis(at.elapsed())).is_some()
                });
                if alive {
                    glib::ControlFlow::Continue
                } else {
                    imp.flash.set(None);
                    glib::ControlFlow::Break
                }
            });
        }
    }

    /// Scroll so the chart at `index` on this sheet is in view — its top-left corner, and as
    /// much of the rest as the window holds. What an Insert Chart does once it has inserted,
    /// since a chart that lands out of sight is one the user has to go looking for.
    pub fn reveal_chart(&self, index: usize) {
        self.imp().reveal_chart(index);
    }

    pub fn selection(&self) -> Selection {
        self.imp().selection.get()
    }

    pub fn sheet(&self) -> usize {
        self.imp().sheet.get()
    }

    /// The selected chart's index, if one is selected on the sheet showing.
    pub fn selected_chart(&self) -> Option<usize> {
        self.imp().selected_chart_now()
    }

    /// Move the selection from outside the widget — what the name box navigates with, and
    /// what primes the status bar before anything has been clicked.
    pub fn set_selection(&self, selection: Selection) {
        self.imp().set_selection(selection);
    }

    /// The text being edited, which the formula bar shares. **One buffer, two views**: the in-cell
    /// editor and the formula bar are both `GtkEditable`s over it, so their content agrees while
    /// each keeps its own caret. With no edit open it holds the active cell's `App::input_text`,
    /// which is what the formula bar shows.
    pub fn buffer(&self) -> gtk::EntryBuffer {
        self.imp().buffer.clone()
    }

    /// Start editing the active cell from outside — the formula bar taking focus.
    pub fn begin_edit(&self, focus_cell: bool) {
        self.imp().begin(crate::state::Seed::Cell, focus_cell);
    }

    /// Start an edit of the active cell with `text` already typed and the caret after it — the
    /// function list's `=SUM(`, ready for its first argument.
    pub fn begin_with(&self, text: &str) {
        self.imp().begin_with(text);
    }

    /// Store what the buffer holds and move on; the formula bar's Enter key.
    pub fn commit(&self, direction: Option<crate::keymap::Dir>) {
        self.imp().commit(direction);
    }

    /// Where the caret is in the shared buffer, as a byte offset — what the signature hint
    /// and the completion both key off.
    pub fn caret(&self) -> usize {
        self.imp().caret()
    }

    pub fn is_editing(&self) -> bool {
        self.imp().mode.get().is_editing()
    }

    /// Mirror the formula bar's caret into the in-cell editor's. [`Self::caret`] reads only the
    /// editor's, which point mode decides from; without this, typing `=SUM(` in the formula bar
    /// leaves the editor's caret where it was, and a click commits instead of pointing. The
    /// formula bar calls this on every caret move.
    pub fn set_caret(&self, position: i32) {
        self.imp().editor.set_position(position);
    }

    /// Throw the edit away and put the cell back the way it was.
    pub fn cancel_edit(&self) {
        self.imp().cancel();
    }

    /// Told whenever the caret moves without the text changing — an arrow through a formula, or
    /// this widget placing it after a reference. The signature hint depends on where the caret is.
    pub fn connect_caret_moved(&self, f: impl Fn() + 'static) {
        self.imp().on_caret.borrow_mut().push(Box::new(f));
    }

    /// Told whenever an edit opens or closes — the formula bar's ✓/✗ buttons, and anything
    /// else that only makes sense mid-edit.
    pub fn connect_editing_changed(&self, f: impl Fn(bool) + 'static) {
        self.imp().on_editing.borrow_mut().push(Box::new(f));
    }

    /// Told when something happened that a user has to hear about. Chrome turns these into
    /// a toast or a banner; the grid does not know which.
    pub fn connect_notice(&self, f: impl Fn(Notice) + 'static) {
        self.imp().on_notice.borrow_mut().push(Box::new(f));
    }

    /// Tell the chrome something, from a part of the chrome that has no toast of its own —
    /// the format strip, whose writes can be refused for the same reasons the grid's can.
    pub fn report(&self, notice: Notice) {
        self.imp().notice(notice);
    }

    /// The selection as a rectangle the core accepts: clamped to the used extent, never smaller
    /// than the anchor cell — a whole column is 1048576 rows.
    ///
    /// ponytail: so "format column A" formats the used part of A, where a spreadsheet would style
    /// the column itself. That needs column default styles, which the reader honours, to become
    /// writable in the model.
    pub fn target(&self) -> Option<(usize, Pos, Pos)> {
        let app = self.imp().app.borrow().clone()?;
        let sheet = self.sheet();
        let used = app.used_extent(sheet).ok()?;
        // Only a whole row or column is cut to what the sheet uses; a dragged rectangle is a
        // request for exactly those cells (`grind_sheet::nav::target`).
        let (start, end) = grind_sheet::nav::target(self.selection(), used);
        Some((sheet, start, end))
    }

    /// Offer the data bars of the selection, beside the part of it in sight.
    pub fn choose_bars(&self) {
        let imp = self.imp();
        let app = imp.app.borrow().clone();
        let (Some(app), Some(menu)) = (app, imp.bars_menu.get()) else {
            return;
        };
        let selection = self.selection();
        let (start, end) = selection.rect();
        // The selected columns, as far as they are in sight, at the active cell's height.
        let geom = imp.geom();
        let across = geom.range_rect((start.row, start.col), (start.row, end.col));
        let row = geom.cell_rect(selection.active.row, start.col);
        let (width, height) = (f64::from(self.width()), f64::from(self.height()));
        let left = across.x.clamp(0.0, width);
        let at = crate::geom::Rect {
            x: left,
            y: row.y.clamp(0.0, height - row.h),
            w: (across.x + across.w).clamp(left, width) - left,
            h: row.h,
        };
        menu.open(at, &app, self.sheet(), selection);
    }

    /// Told when the pointer lets go of a selection it dragged or clicked — where Clone
    /// Formatting lands.
    pub fn connect_selection_released(&self, f: impl Fn() + 'static) {
        self.imp().on_released.borrow_mut().push(Box::new(f));
    }

    /// Called after every selection change, with the selection that resulted — what the
    /// status bar and the formula bar are driven from. The grid does not know what they
    /// are; it reports, and chrome decides.
    pub fn connect_selection_changed(&self, f: impl Fn(Selection) + 'static) {
        self.imp().on_selection.borrow_mut().push(Box::new(f));
    }
}

/// Something the user has to be told, from an edit they made.
#[derive(Clone, Debug)]
pub enum Notice {
    /// The formula would not parse, so nothing was stored. Carries the message and the byte
    /// offset of the problem.
    BadFormula(String, usize),
    /// The edit landed, and the recalculation behind it was skipped because it would have
    /// replaced this many cached values with errors.
    RecalcSkipped(usize),
    /// The core refused, and said why — a rectangle too large to format, a sheet that is
    /// gone. Carries the core's own message rather than a rephrasing of it.
    Refused(String),
    /// The entry landed, but a number in it was read in a way worth saying — the other decimal
    /// sign, or a separator that could have meant a thousand. Carries the core's sentence
    /// (`grind_sheet::EnterOutcome::note`).
    Read(String),
    /// The user asked to change the chart at this index on the active sheet — a double-click
    /// on it, or *Edit Chart* from its context menu. The dialog lives in the window rather
    /// than here, so the grid says what was asked for instead of asking it.
    EditChart(usize),
    /// The user asked to save that chart as a picture, from the same menu.
    ExportChart(usize),
    /// The user asked to delete that chart, from the same menu.
    DeleteChart(usize),
    /// Scrolling past row 1 on a sheet whose first row reads as headings.
    FreezeHeader(usize),
    /// Ctrl+click on a cell: its link, when it has one, is to be followed.
    FollowLink(Pos),
}

impl Default for Grid {
    fn default() -> Self {
        glib::Object::builder().build()
    }
}

/// What clicking on something selects, as arithmetic — free of the widget so it can be
/// tested without a display. See `Grid::selection_for` for why the ends are this way round.
fn selection_for_hit(hit: crate::geom::Hit) -> Selection {
    use crate::geom::Hit;
    match hit {
        Hit::Cell { row, col } => Selection::at(Pos::new(row, col)),
        Hit::ColHeader(col) | Hit::ColEdge(col) => Selection {
            anchor: Pos::new(MAX_ROWS - 1, col),
            active: Pos::new(0, col),
        },
        Hit::RowHeader(row) | Hit::RowEdge(row) => Selection {
            anchor: Pos::new(row, MAX_COLS - 1),
            active: Pos::new(row, 0),
        },
        // Never actually reached: `Grid::press` unhides on this hit and returns before a
        // selection is ever asked for. Kept total anyway, the same shape as a header's.
        Hit::HiddenCols(from, _) => Selection {
            anchor: Pos::new(MAX_ROWS - 1, from),
            active: Pos::new(0, from),
        },
        Hit::HiddenRows(from, _) => Selection {
            anchor: Pos::new(from, MAX_COLS - 1),
            active: Pos::new(from, 0),
        },
        Hit::Corner => Selection {
            anchor: Pos::new(MAX_ROWS - 1, MAX_COLS - 1),
            active: Pos::new(0, 0),
        },
    }
}

/// What a right-click on a header acts on: whether it is a column's, and the tracks — all the
/// selected ones when it is one of them, else its own. `None` for no header.
fn header_selection(selection: Selection, hit: crate::geom::Hit) -> Option<(bool, Selection)> {
    use crate::geom::Hit;
    let cols = match hit {
        Hit::ColHeader(_) | Hit::ColEdge(_) => true,
        Hit::RowHeader(_) | Hit::RowEdge(_) => false,
        _ => return None,
    };
    Some((cols, selection.or_clicked(selection_for_hit(hit))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Hit;
    use gtk::pango;

    fn sized(size: &str) -> grind_sheet::style::CellStyle {
        grind_sheet::style::CellStyle {
            font_size: Some(size.to_owned()),
            ..Default::default()
        }
    }

    /// A LibreOffice sheet says `10pt` on the cells it styled and again in the
    /// `style:default-style` covering the rest, which grind does not read. A cell at the default
    /// size must be drawn exactly like a cell with no size, or one document shows in two sizes.
    #[test]
    fn a_cell_at_the_default_size_is_drawn_like_a_cell_with_no_size() {
        assert_eq!(imp::font_scale(&sized("10pt")), Some(1.0));
        let plain = imp::font(None, 1.0).to_str();
        assert_eq!(imp::font(Some(&sized("10pt")), 1.0).to_str(), plain);
    }

    /// Every other size is that one scaled, so the base stays the user's own UI font.
    #[test]
    fn a_cell_size_is_a_multiple_of_the_default_and_never_an_absolute() {
        assert_eq!(imp::font_scale(&sized("20pt")), Some(2.0));
        assert_eq!(imp::font_scale(&sized("5pt")), Some(0.5));
        assert_ne!(
            imp::font(Some(&sized("20pt")), 1.0).to_str(),
            imp::font(None, 1.0).to_str()
        );
        // Nothing this model can resolve against the right base: a percentage inherits from
        // a style that is not read, and no spreadsheet writes a font size in centimetres.
        assert_eq!(imp::font_scale(&sized("120%")), None);
        assert_eq!(imp::font_scale(&sized("0.35cm")), None);
        assert_eq!(imp::font_scale(&sized("0pt")), None);
    }

    fn text_style(
        size: Option<&str>,
        weight: Option<&str>,
        style: Option<&str>,
    ) -> grind_core::style::TextStyle {
        grind_core::style::TextStyle {
            font_family: None,
            font_size: size.map(str::to_owned),
            font_weight: weight.map(str::to_owned),
            font_style: style.map(str::to_owned),
            ..grind_core::style::TextStyle::default()
        }
    }

    /// Row auto-height resolves the same font size the cell is drawn at, so a row grown for a size
    /// does not then clip it.
    #[test]
    fn a_row_height_pass_resolves_the_same_size_the_cell_is_drawn_at() {
        let mut base = pango::FontDescription::new();
        base.set_size(10 * pango::SCALE);
        let doubled = imp::font_desc_for(&base, &text_style(Some("20pt"), None, None));
        assert_eq!(doubled.size(), 20 * pango::SCALE);
        // No size at all leaves the base untouched, the same "no attributes either way" the
        // drawn cell gets.
        let plain = imp::font_desc_for(&base, &text_style(None, None, None));
        assert_eq!(plain.size(), base.size());
    }

    #[test]
    fn a_row_height_pass_resolves_weight_and_slant_too() {
        let base = pango::FontDescription::new();
        let bold = imp::font_desc_for(&base, &text_style(None, Some("bold"), None));
        assert_eq!(bold.weight(), pango::Weight::Bold);
        let italic = imp::font_desc_for(&base, &text_style(None, None, Some("italic")));
        assert_eq!(italic.style(), pango::Style::Italic);
        // ODF's own numeric spelling, the same as the drawn cell's `font` accepts — 550 rather
        // than a multiple of 100, since every one of *those* is already a named Pango weight
        // and its getter normalises back to the name rather than staying `__Unknown`.
        let numeric = imp::font_desc_for(&base, &text_style(None, Some("550"), None));
        assert_eq!(numeric.weight(), pango::Weight::__Unknown(550));
    }

    /// The whole point of the anchor/active order: the cell the view scrolls to stays next
    /// to the header that was clicked, while the rectangle still covers the whole track.
    #[test]
    fn a_header_selects_its_whole_track_without_scrolling_off_the_sheet() {
        let row = selection_for_hit(Hit::RowHeader(4));
        assert_eq!(row.active, Pos::new(4, 0));
        assert_eq!(row.rect(), (Pos::new(4, 0), Pos::new(4, MAX_COLS - 1)));

        let col = selection_for_hit(Hit::ColHeader(2));
        assert_eq!(col.active, Pos::new(0, 2));
        assert_eq!(col.rect(), (Pos::new(0, 2), Pos::new(MAX_ROWS - 1, 2)));

        let all = selection_for_hit(Hit::Corner);
        assert_eq!(all.active, Pos::new(0, 0));
        assert_eq!(
            all.rect(),
            (Pos::new(0, 0), Pos::new(MAX_ROWS - 1, MAX_COLS - 1))
        );
    }

    /// Dragging down the row header keeps the far anchor, so the rectangle grows over rows
    /// and still spans every column.
    #[test]
    fn dragging_from_a_row_header_grows_the_row_range() {
        let start = selection_for_hit(Hit::RowHeader(4));
        let dragged = Selection {
            anchor: start.anchor,
            active: selection_for_hit(Hit::RowHeader(7)).active,
        };
        assert_eq!(dragged.rect(), (Pos::new(4, 0), Pos::new(7, MAX_COLS - 1)));
    }

    /// Right-clicking a header outside the selection selects its own track; one inside a run of
    /// selected tracks keeps the run.
    #[test]
    fn right_clicking_a_header_acts_on_its_run_or_on_itself() {
        let one = Selection::at(Pos::new(0, 0));
        assert_eq!(
            header_selection(one, Hit::ColHeader(3)),
            Some((true, selection_for_hit(Hit::ColHeader(3))))
        );
        assert_eq!(
            header_selection(one, Hit::RowHeader(5)),
            Some((false, selection_for_hit(Hit::RowHeader(5))))
        );
        let run = Selection {
            anchor: selection_for_hit(Hit::ColHeader(2)).anchor,
            active: selection_for_hit(Hit::ColHeader(5)).active,
        };
        assert_eq!(header_selection(run, Hit::ColHeader(4)), Some((true, run)));
        assert_eq!(
            header_selection(run, Hit::ColHeader(9)),
            Some((true, selection_for_hit(Hit::ColHeader(9))))
        );
        assert_eq!(header_selection(one, Hit::Cell { row: 1, col: 1 }), None);
    }
}

/// The right-click menu over the cells — **where a verb about the selection goes**
/// (`doc/sheet-shell.md`, "Four surfaces"). Every item is a `win.` action, so the grid lists these
/// verbs and owns none, and nothing can appear here that the palette and the shortcuts window do
/// not know. Three sections: the cells' content, the cells themselves, and the range. A free
/// function so `main.rs`'s check can walk it.
pub fn cell_menu_model() -> gio::Menu {
    let model = gio::Menu::new();
    let clipboard = gio::Menu::new();
    clipboard.append(Some(tr!("Cut")), Some("win.cut"));
    clipboard.append(Some(tr!("Copy")), Some("win.copy"));
    clipboard.append(Some(tr!("Copy Value")), Some("win.copy-value"));
    clipboard.append(Some(tr!("Paste")), Some("win.paste"));
    clipboard.append(Some(tr!("Copy Formatting")), Some("win.copy-formatting"));
    clipboard.append(Some(tr!("Paste Formatting")), Some("win.paste-formatting"));
    let special = gio::Menu::new();
    special.append(Some(tr!("Transposed")), Some("win.paste-transposed"));
    special.append(Some(tr!("Adding")), Some("win.paste-add"));
    special.append(Some(tr!("Subtracting")), Some("win.paste-subtract"));
    special.append(Some(tr!("Multiplying")), Some("win.paste-multiply"));
    special.append(Some(tr!("Dividing")), Some("win.paste-divide"));
    clipboard.append_submenu(Some(tr!("Paste Special")), &special);
    model.append_section(None, &clipboard);

    let edits = gio::Menu::new();
    edits.append(Some(tr!("Clear Contents")), Some("win.clear"));
    edits.append(Some(tr!("Fill Down")), Some("win.fill-down"));
    edits.append(Some(tr!("Fill Right")), Some("win.fill-right"));
    model.append_section(None, &edits);

    let rows = gio::Menu::new();
    rows.append(Some(tr!("Insert Rows Above")), Some("win.insert-rows"));
    rows.append(
        Some(tr!("Insert Rows Below")),
        Some("win.insert-rows-below"),
    );
    rows.append(Some(tr!("Delete Rows")), Some("win.delete-rows"));
    rows.append(Some(tr!("Insert Columns Left")), Some("win.insert-cols"));
    rows.append(
        Some(tr!("Insert Columns Right")),
        Some("win.insert-cols-right"),
    );
    rows.append(Some(tr!("Delete Columns")), Some("win.delete-cols"));
    model.append_section(None, &rows);

    let range = gio::Menu::new();
    range.append(Some(tr!("Merge Cells")), Some("win.merge"));
    range.append(Some(tr!("Unmerge Cells")), Some("win.unmerge"));
    range.append(Some(tr!("Comment on This Cell…")), Some("win.comment"));
    range.append(Some(tr!("Choose from List")), Some("win.choose"));
    range.append(Some(tr!("Insert Today's Date")), Some("win.today"));
    range.append(Some(tr!("Pick a Date…")), Some("win.pick-date"));
    range.append(Some(tr!("Accepted Entries…")), Some("win.accept"));
    range.append(Some(tr!("Link This Cell…")), Some("win.link"));
    range.append(Some(tr!("Open Link")), Some("win.follow-link"));
    range.append(Some(tr!("Name This Range…")), Some("win.names"));
    range.append(Some(tr!("Sort Ascending")), Some("win.sort-ascending"));
    range.append(Some(tr!("Sort Descending")), Some("win.sort-descending"));
    range.append(Some(tr!("Filter Rows")), Some("win.filter"));
    range.append(Some(tr!("Format as Table…")), Some("win.format-table"));
    range.append(
        Some(tr!("Conditional Formatting…")),
        Some("win.conditional-formats"),
    );
    range.append(Some(tr!("Data Bars…")), Some("win.data-bars"));
    range.append(Some(tr!("Insert Chart…")), Some("win.chart-insert"));
    model.append_section(None, &range);

    let reading = gio::Menu::new();
    reading.append(
        Some(tr!("Trace Dependencies")),
        Some("win.trace-dependencies"),
    );
    model.append_section(None, &reading);
    model
}

/// The right-click menu over a column's letter or a row's number, which the ▾ there opens too:
/// what is done to whole tracks, inserting first.
pub fn header_menu_model(cols: bool) -> gio::Menu {
    let sections: &[&[(&str, &str)]] = if cols {
        &[
            &[
                (tr!("Insert Columns Left"), "win.insert-cols"),
                (tr!("Insert Columns Right"), "win.insert-cols-right"),
                (tr!("Delete Columns"), "win.delete-cols"),
            ],
            &[
                (tr!("Hide Columns"), "win.hide-cols"),
                (tr!("Show Hidden Columns"), "win.show-cols"),
                (tr!("Fit Column Width"), "win.fit-cols"),
            ],
            &[
                (tr!("Sort Ascending"), "win.sort-ascending"),
                (tr!("Sort Descending"), "win.sort-descending"),
                (tr!("Data Bars…"), "win.data-bars"),
            ],
        ]
    } else {
        &[
            &[
                (tr!("Insert Rows Above"), "win.insert-rows"),
                (tr!("Insert Rows Below"), "win.insert-rows-below"),
                (tr!("Delete Rows"), "win.delete-rows"),
            ],
            &[
                (tr!("Hide Rows"), "win.hide-rows"),
                (tr!("Show Hidden Rows"), "win.show-rows"),
                (tr!("Fit Row Height"), "win.fit-rows"),
            ],
        ]
    };
    let clipboard: &[(&str, &str)] = &[
        (tr!("Cut"), "win.cut"),
        (tr!("Copy"), "win.copy"),
        (tr!("Paste"), "win.paste"),
        (tr!("Clear Contents"), "win.clear"),
    ];
    let model = gio::Menu::new();
    for section in sections.iter().copied().chain([clipboard]) {
        let rows = gio::Menu::new();
        for (label, action) in section {
            rows.append(Some(label), Some(action));
        }
        model.append_section(None, &rows);
    }
    model
}

/// How many suggestions the cell menu offers per misspelt word, and for how many words: past the
/// first few Hunspell's rarely help, and each costs tens of milliseconds a right click should not
/// wait on.
pub const SUGGESTIONS: usize = 5;
pub const SPELLING_WORDS: usize = 3;

/// The spelling sections leading the cell menu over a cell with misspelt words: for each, its
/// suggestions — `spell.correct` with `"<index>:<suggestion>"` as the target — then Ignore All and
/// Add to Dictionary. A free function so a test can walk it.
pub fn spelling_menu_model(words: &[(String, Vec<String>)]) -> gio::Menu {
    let model = gio::Menu::new();
    for (index, (word, suggestions)) in words.iter().enumerate() {
        let section = gio::Menu::new();
        for with in suggestions.iter().take(SUGGESTIONS) {
            let item = gio::MenuItem::new(Some(with), None);
            item.set_action_and_target_value(
                Some("spell.correct"),
                Some(&format!("{index}:{with}").to_variant()),
            );
            section.append_item(&item);
        }
        if suggestions.is_empty() {
            section.append(Some(tr!("No Suggestions")), Some("spell.none"));
        }
        for (label, action) in [
            (tr!("Ignore All"), "spell.ignore"),
            (tr!("Add to Dictionary"), "spell.add"),
        ] {
            let item = gio::MenuItem::new(Some(label), None);
            item.set_action_and_target_value(Some(action), Some(&index.to_string().to_variant()));
            section.append_item(&item);
        }
        // A section's label names the word it is about, which matters once a cell has two.
        model.append_section(Some(&format!("\u{201c}{word}\u{201d}")), &section);
    }
    model
}

pub(crate) use imp::SheetMetrics;

/// `text` and `html` on the clipboard at once: a spreadsheet takes the tab-separated text, a word
/// processor the table.
fn put(clipboard: &gtk::gdk::Clipboard, text: &str, html: &str) {
    let provider = gtk::gdk::ContentProvider::new_union(&[
        gtk::gdk::ContentProvider::for_value(&text.to_value()),
        gtk::gdk::ContentProvider::for_bytes("text/html", &glib::Bytes::from(html.as_bytes())),
    ]);
    let _ = clipboard.set_content(Some(&provider));
}

/// The rows the clipboard holds, as [`grind_sheet::clip::pasted`] chooses between its text and
/// its HTML; `None` when it holds neither.
async fn pasted_rows(clipboard: &gtk::gdk::Clipboard) -> Option<Vec<Vec<String>>> {
    let plain = clipboard.read_text_future().await.ok().flatten();
    let html = if plain.as_deref().is_some_and(|text| text.contains('\t')) {
        None
    } else {
        read_html(clipboard).await
    };
    if plain.is_none() && html.is_none() {
        return None;
    }
    Some(grind_sheet::clip::pasted(plain.as_deref(), html.as_deref()))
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
    let out = gio::MemoryOutputStream::new_resizable();
    out.splice_future(
        &stream,
        gio::OutputStreamSpliceFlags::CLOSE_SOURCE | gio::OutputStreamSpliceFlags::CLOSE_TARGET,
        glib::Priority::DEFAULT,
    )
    .await
    .ok()?;
    Some(String::from_utf8_lossy(&out.steal_as_bytes()).into_owned())
}

mod imp {
    #[allow(
        clippy::wildcard_imports,
        reason = "a subclass sees what its wrapper sees, the prelude's traits included"
    )]
    use super::*;

    use grind_sheet::Pos;
    use gtk::graphene;
    use gtk::gsk;
    use gtk::pango;
    use gtk::subclass::prelude::*;
    use std::collections::HashMap;
    use std::rc::Rc;

    use grind_sheet::RecalcMode;
    use grind_sheet::formula::display;
    use grind_sheet::nav;
    use grind_sheet::style;

    use crate::geom::{Hit, Rect};
    use crate::keymap::{self, Action, Dir, Extent, Key, Mods};
    use crate::state::{self, Mode, Outcome, Seed};
    use crate::theme::{Palette, with_alpha};

    use super::Notice;
    use crate::explore::Element;
    use grind_sheet::place::{Part, Scene};

    /// The rows and columns in view, the selection and the sheet.
    type Explored = (Vec<u32>, Vec<u32>, Selection, usize);

    // What the grid tells chrome. Lists rather than slots: the formula bar wants the
    // editing signal for its buttons *and* for its hint, and a `connect_` that quietly
    // replaced the previous subscriber would leave one of them never called.
    type SelectionHook = Box<dyn Fn(Selection)>;
    type NoticeHook = Box<dyn Fn(Notice)>;
    type EditingHook = Box<dyn Fn(bool)>;
    type CaretHook = Box<dyn Fn()>;
    type ZoomHook = Box<dyn Fn(f64)>;
    type OverlaysHook = Box<dyn Fn(grind_sheet::view::Overlays)>;

    /// Space either side of a cell's text.
    const PAD: f64 = 6.0;
    /// The least a number keeps either side when its column is tight (`look::number_pad`).
    const MIN_PAD: f64 = 1.0;
    /// A checkbox's box, unzoomed — a little under a line of the default font.
    const CHECKBOX: f64 = 14.0;
    /// The width reserved at a cell's leading edge for `doc/view-modes.md`'s role marker —
    /// §4.6's second channel, so the mode is usable with no colour discrimination at all.
    /// A distance on screen, so it zooms with everything else.
    const ROLE_MARK: f64 = 9.0;
    /// Slack on a measured autofit width: the text is measured unzoomed here and drawn at zoom,
    /// and Pango's sub-pixel rounding can make the second a pixel wider and trip the overflow
    /// rule.
    const FIT_SLACK: f64 = 2.0;
    /// Space above and below it, which is what makes the default row taller than a line.
    const ROW_PAD: f64 = 8.0;
    /// How much sheet is measured for natural row heights. A row above the view still
    /// displaces the ones below it, so this pass cannot be limited to what is on screen —
    /// past this much document every row keeps the default height instead.
    const AUTO_HEIGHT_CELLS: u64 = 200_000;
    /// How many columns are fetched beyond the visible ones, so that a label anchored just
    /// off-screen still overflows into view.
    const OVERFLOW_MARGIN: u32 = 12;
    /// How far a programmatic scroll may be, in default row heights, before it glides
    /// there instead of teleporting. Below this — an arrow key nudging the view a row —
    /// it stays instant, which is what a keyboard repeat rate needs.
    const GLIDE_AFTER: f64 = 3.0;
    /// How long the glide takes. Short enough that holding an arrow key never waits on it.
    const GLIDE_MS: u32 = 150;

    /// Font-derived sizes. Recomputed whenever the style changes, because a theme with a
    /// bigger font needs taller rows, not clipped text.
    #[derive(Clone, Copy, Debug)]
    pub struct Metrics {
        pub row_height: f64,
        pub col_width: f64,
        pub header_w: f64,
        pub header_h: f64,
        /// Pixels to a millimetre of the document. Its default text is drawn in the widget's
        /// font size rather than its own ten points, and its lengths grow by as much: a column
        /// fitted to its numbers elsewhere still holds them here.
        pub px_per_mm: f64,
    }

    impl Default for Metrics {
        fn default() -> Self {
            Self {
                row_height: 24.0,
                col_width: 96.0,
                header_w: 56.0,
                header_h: 24.0,
                px_per_mm: PX_PER_MM,
            }
        }
    }

    /// One paint: where the view is, what colours it uses, and which cells fall inside
    /// it. Passed around rather than six arguments, because every drawing step needs the
    /// same six and a seventh will arrive with the selection.
    struct Frame<'a> {
        snapshot: &'a gtk::Snapshot,
        geom: GridGeom,
        palette: Palette,
        width: f64,
        height: f64,
        rows: std::ops::Range<u32>,
        cols: std::ops::Range<u32>,
        /// The pane this frame draws, in widget space (`GridGeom::panes`).
        clip: Rect,
        selection: Selection,
        /// The cells this paint draws, read **once** for its three passes (backgrounds, borders,
        /// text). Wider than `cols` by [`OVERFLOW_MARGIN`] either side, so a label just off-screen
        /// reaches into view and "is the neighbour empty" needs no second read. `None` with no
        /// document.
        cells: Option<grind_sheet::Viewport>,
        /// The sheet's autofilter (§9.4), read once for the same reason as `cells`: the
        /// buttons pass asks about it per visible column, and that is one lock, not twelve.
        filter: Option<grind_sheet::Filter>,
    }

    pub struct Grid {
        pub app: RefCell<Option<Arc<App>>>,
        pub sheet: Cell<usize>,
        pub hadjustment: RefCell<Option<gtk::Adjustment>>,
        pub vadjustment: RefCell<Option<gtk::Adjustment>>,
        /// Previous vertical scroll offset, so only scrolling down past row 1 offers to freeze it.
        pub last_scroll_y: Cell<f64>,
        pub hscroll_policy: Cell<gtk::ScrollablePolicy>,
        pub vscroll_policy: Cell<gtk::ScrollablePolicy>,
        pub metrics: Cell<Metrics>,
        /// The view's scale, applied to every pixel this widget derives — metrics, the document's
        /// lengths, and the font as a Pango scale so a sized cell zooms too. Nothing measured is
        /// stored zoomed; only [`Grid::geom`] multiplies.
        pub zoom: Cell<f64>,
        /// Natural heights for rows the document did not size, measured from their content —
        /// `None` until the next paint measures.
        ///
        /// ponytail: the whole used extent is re-measured after any change; bounded by
        /// [`AUTO_HEIGHT_CELLS`] rather than cached.
        pub auto_rows: RefCell<Option<Vec<(u32, f64)>>>,
        pub palette: RefCell<Option<Palette>>,
        /// One reusable layout rather than one per cell.
        ///
        /// ponytail: `set_text` re-shapes every cell, where a `(row, col)` cache would re-shape
        /// only changes. Add one when a profiler blames shaping.
        pub layout: RefCell<Option<pango::Layout>>,
        /// Which of `doc/view-modes.md`'s overlays this view is drawing — a *reading* of
        /// the document, never a change to it, so it belongs with the presentation state
        /// rather than in the core's document.
        pub overlays: Cell<grind_sheet::view::Overlays>,
        /// The sheet and the cell a screen reader was told of last.
        pub announced_at: Cell<Option<(usize, Pos)>>,
        /// The headings and cells a screen reader has asked for (`explore.rs`), and the view that
        /// what they say is of; none until one asks.
        pub explored: RefCell<HashMap<Part, Element>>,
        pub explored_at: RefCell<Option<Explored>>,
        /// The cell Trace Dependencies is on, and how many levels it outlines: presentation, kept
        /// while the selection moves and asked of the core again each frame.
        pub trace: Cell<Option<(usize, grind_sheet::Pos, usize)>>,
        /// Whether a formula cell draws its formula instead of its result (`grind sheet view
        /// --formulas`) — a reading, like the overlays.
        pub formulas: Cell<bool>,
        pub on_overlays: RefCell<Vec<OverlaysHook>>,
        /// Presentation state, and the only state this widget has.
        pub selection: Cell<Selection>,
        /// What the last undo or redo changed, and when ([`super::Grid::flash`]).
        pub flash: Cell<Option<(grind_sheet::Footprint, std::time::Instant)>>,
        /// What a drag started on, so that dragging across headers selects whole columns
        /// rather than the cells the pointer happens to pass over.
        pub drag: Cell<Option<Hit>>,
        /// A track being resized, in pixels — presentation state until the pointer is
        /// released, at which point it becomes one core write and one undo entry.
        pub resize: Cell<Option<Resize>>,
        /// A chart being moved or resized, and which chart it is.
        pub chart_drag: Cell<Option<ChartDrag>>,
        /// The chart under the pointer, if any — outlined faintly, so a person can see it is a
        /// thing that can be picked up before they press.
        pub hovered_chart: Cell<Option<usize>>,
        /// The **selected** chart (`grind_sheet::chart_frame`): it wears an accent outline and
        /// eight handles, arrows nudge it, Delete and Backspace delete it, Escape lets go. `None`
        /// while the cells have the keyboard.
        pub selected_chart: Cell<Option<usize>>,
        /// Whether Shift is held during the chart drag in progress — a corner keeps the
        /// chart's proportions then.
        pub chart_shift: Cell<bool>,
        /// Where that drag currently puts the chart, in widget space — painted in its place
        /// until the pointer is released and it becomes `App::reshape_chart`.
        pub chart_drag_rect: Cell<Option<Rect>>,
        /// Whether the drag in progress started on the fill handle.
        pub filling: Cell<bool>,
        /// Where that drag is pointing ([`nav::fill_target`]), painted as an outline
        /// until the pointer is released and it becomes the fill.
        pub fill_to: Cell<Option<(Dir, u32)>>,
        pub on_selection: RefCell<Vec<SelectionHook>>,
        pub on_notice: RefCell<Vec<NoticeHook>>,
        pub on_editing: RefCell<Vec<EditingHook>>,
        pub on_caret: RefCell<Vec<CaretHook>>,
        /// Told when a pointer drag that selected cells, columns or rows lets go.
        pub on_released: RefCell<Vec<CaretHook>>,
        /// Ready, or an edit in progress. The whole editing state, since the text lives in
        /// the buffer and the cell in the selection.
        pub mode: Cell<Mode>,
        /// The in-cell editor: a real `gtk::Text` child over the active cell, which brings the
        /// input method — preedit, dead keys, CJK, Compose — with its caret, selection and
        /// clipboard.
        pub editor: gtk::Text,
        pub buffer: gtk::EntryBuffer,
        /// Where the editor was last put, so that a click inside it can be told from a
        /// click on the sheet. `WidgetExt::allocation` would answer the same question and
        /// is deprecated as of 4.12.
        pub editor_rect: Cell<Rect>,
        /// The reference being pointed at, if any: the cells, and the byte range of the
        /// text this widget last wrote for them.
        pub pending: RefCell<Option<Pending>>,
        /// Set while the buffer is being rewritten from here, so that the change signal can
        /// tell "the user typed" from "we wrote a reference".
        pub applying: Cell<bool>,
        /// Tab-column memory: the column a run of Tabs started in, so that Enter goes back
        /// to it. One integer, and disproportionately loved.
        pub tab_origin: Cell<Option<u32>>,
        /// Where the pointer last was, in widget coordinates — what Ctrl+wheel zooms
        /// around, so the cell under the cursor stays under the cursor.
        pub pointer: Cell<Option<(f64, f64)>>,
        /// The zoom when a pinch began; the gesture reports a scale relative to that.
        pub pinch_base: Cell<f64>,
        /// A programmatic scroll mid-glide, so a newer jump can stop it.
        pub glide: RefCell<Option<libadwaita::TimedAnimation>>,
        pub on_zoom: RefCell<Vec<ZoomHook>>,
        /// The autocomplete popover, parented to this widget so it appears under the cell
        /// being typed into rather than at the formula bar.
        pub completion: OnceCell<crate::formula_ux::Completion>,
        /// The autofilter dropdown (§9.4), parented here for the same reason: it belongs
        /// under the header cell's button, which only this widget knows the position of.
        pub filter_menu: OnceCell<std::rc::Rc<crate::filter_ui::FilterMenu>>,
        pub bars_menu: OnceCell<std::rc::Rc<crate::bars_ui::BarsMenu>>,
        /// [`super::header_menu_model`]'s, given its columns' or rows' model as it opens.
        pub header_menu: OnceCell<gtk::PopoverMenu>,
        /// The right-click menu over a chart — *Edit* and *Delete*, built once and
        /// repositioned per opening, exactly as `header_menu` is.
        pub chart_menu: OnceCell<gtk::Popover>,
        /// The right-click menu over the cells, built from a `gio::Menu` of `win.` actions so it
        /// lists the verbs the palette and the keyboard reach.
        pub cell_menu: OnceCell<gtk::PopoverMenu>,
        /// The speller the window attached, for the cell menu's Ignore All and Add to
        /// Dictionary — `None` while spelling is off.
        pub speller: RefCell<Option<Arc<grind_spell::Speller>>>,
        /// The misspelt words of the cell the cell menu is open over, in the order its
        /// spelling sections list them — what `spell.correct`, `spell.ignore` and `spell.add`
        /// act on.
        pub spell_target: RefCell<Vec<grind_sheet::Misspelling>>,
        /// Which chart that menu is currently open over.
        pub chart_menu_target: Cell<Option<usize>>,
        /// The header under the pointer, whose ▾ shows.
        pub hovered_header: Cell<Option<Hit>>,
    }

    /// A column or row being dragged wider.
    #[derive(Clone, Copy, Debug)]
    pub struct Resize {
        /// [`Hit::ColEdge`] or [`Hit::RowEdge`] — which boundary was grabbed.
        pub track: Hit,
        pub size: f64,
    }

    /// A chart being moved or resized by hand — presentation state until release, like [`Resize`]
    /// and the fill handle. Its live rect is painted instead of the document's geometry
    /// (`Grid::draw_charts`), so the drag is smooth and one write at the end.
    #[derive(Clone, Copy, Debug)]
    pub struct ChartDrag {
        pub index: usize,
        /// The body moves it; a handle resizes it from that edge or corner.
        pub grip: Grip,
        /// Where the chart was when the press picked it up, and where the press was.
        pub start: Rect,
        pub from_x: f64,
        pub from_y: f64,
        /// Whether it was already selected — a click on a selected chart's body is the colour
        /// popover's gesture; the first click only selects.
        pub was_selected: bool,
    }

    impl ChartDrag {
        fn index(self) -> usize {
            self.index
        }
    }

    /// A reference being pointed at.
    #[derive(Clone, Debug)]
    pub struct Pending {
        /// Byte range in the buffer holding the text this reference was rendered to.
        pub span: std::ops::Range<usize>,
        pub anchor: Pos,
        pub active: Pos,
    }

    impl Default for Grid {
        fn default() -> Self {
            Self {
                app: RefCell::new(None),
                sheet: Cell::new(0),
                hadjustment: RefCell::new(None),
                vadjustment: RefCell::new(None),
                last_scroll_y: Cell::new(0.0),
                hscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                vscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                metrics: Cell::new(Metrics::default()),
                zoom: Cell::new(1.0),
                auto_rows: RefCell::new(None),
                palette: RefCell::new(None),
                layout: RefCell::new(None),
                overlays: Cell::new(grind_sheet::view::Overlays::NONE),
                announced_at: Cell::new(None),
                explored: RefCell::default(),
                explored_at: RefCell::default(),
                trace: Cell::new(None),
                formulas: Cell::new(false),
                on_overlays: RefCell::new(Vec::new()),
                selection: Cell::new(Selection::default()),
                flash: Cell::new(None),
                drag: Cell::new(None),
                resize: Cell::new(None),
                chart_drag: Cell::new(None),
                hovered_chart: Cell::new(None),
                hovered_header: Cell::new(None),
                selected_chart: Cell::new(None),
                chart_shift: Cell::new(false),
                chart_drag_rect: Cell::new(None),
                filling: Cell::new(false),
                fill_to: Cell::new(None),
                on_selection: RefCell::new(Vec::new()),
                on_notice: RefCell::new(Vec::new()),
                on_editing: RefCell::new(Vec::new()),
                on_caret: RefCell::new(Vec::new()),
                on_released: RefCell::new(Vec::new()),
                mode: Cell::new(Mode::default()),
                editor: gtk::Text::new(),
                buffer: gtk::EntryBuffer::default(),
                editor_rect: Cell::new(Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                }),
                pending: RefCell::new(None),
                applying: Cell::new(false),
                tab_origin: Cell::new(None),
                pointer: Cell::new(None),
                pinch_base: Cell::new(1.0),
                glide: RefCell::new(None),
                on_zoom: RefCell::new(Vec::new()),
                completion: OnceCell::new(),
                filter_menu: OnceCell::new(),
                bars_menu: OnceCell::new(),
                header_menu: OnceCell::new(),
                chart_menu: OnceCell::new(),
                chart_menu_target: Cell::new(None),
                cell_menu: OnceCell::new(),
                speller: RefCell::new(None),
                spell_target: RefCell::new(Vec::new()),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Grid {
        const NAME: &'static str = "SheetGrid";
        type Type = super::Grid;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable, gtk::Accessible);

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("sheetgrid");
            klass.set_accessible_role(gtk::AccessibleRole::Grid);
        }
    }

    impl AccessibleImpl for Grid {
        fn first_accessible_child(&self) -> Option<gtk::Accessible> {
            let first = |scene: &Scene| Some(self.element(scene, scene.end(1)?));
            let first = self.scene(|scene, _| first(scene)).flatten();
            first.or_else(|| self.parent_first_accessible_child())
        }
    }

    impl ObjectImpl for Grid {
        // The four properties `GtkScrollable` requires. Overridden by hand rather than by
        // the `Properties` derive, whose `override_interface` spelling has churned between
        // gtk4-rs releases; this shape does not move.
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
                "hadjustment" => {
                    self.set_adjustment(gtk::Orientation::Horizontal, value.get().ok());
                }
                "vadjustment" => self.set_adjustment(gtk::Orientation::Vertical, value.get().ok()),
                "hscroll-policy" => self.hscroll_policy.set(value.get().unwrap()),
                "vscroll-policy" => self.vscroll_policy.set(value.get().unwrap()),
                other => unimplemented!("property {other}"),
            }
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

        /// A widget with children has to unparent them, or GTK complains at teardown — and
        /// a popover is a child too, even though it draws in its own surface.
        fn dispose(&self) {
            self.editor.unparent();
            if let Some(completion) = self.completion.get() {
                completion.dispose();
            }
            if let Some(menu) = self.filter_menu.get() {
                menu.dispose();
            }
            if let Some(menu) = self.bars_menu.get() {
                menu.dispose();
            }
            if let Some(menu) = self.header_menu.get() {
                menu.unparent();
            }
            if let Some(menu) = self.chart_menu.get() {
                menu.unparent();
            }
            if let Some(menu) = self.cell_menu.get() {
                menu.unparent();
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            let widget = self.obj();
            widget.set_focusable(true);

            // A chart names the mark under the pointer — `Sales · Feb: 20` — which is how a
            // reader gets a figure off a bar without a label on every one of them.
            widget.set_has_tooltip(true);
            widget.connect_query_tooltip(|grid, x, y, _keyboard, tooltip| {
                let (x, y) = (f64::from(x), f64::from(y));
                let imp = grid.imp();
                match imp.chart_tooltip(x, y).or_else(|| imp.cell_tooltip(x, y)) {
                    Some(text) => {
                        tooltip.set_text(Some(&text));
                        true
                    }
                    None => false,
                }
            });

            // The editor is a child of the grid rather than an overlay: an overlay
            // positions in widget coordinates and would re-derive the scroll arithmetic
            // every frame, where a child is allocated by the same `cell_rect` that draws.
            let _ = self
                .completion
                .set(crate::formula_ux::Completion::new(&*widget));

            // The dropdown decides which values to keep; turning that into an undoable
            // change is this widget's job, because it is the one holding the document.
            let menu = crate::filter_ui::FilterMenu::new(&*widget);
            menu.connect_apply(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |filter| grid.imp().apply_filter(filter)
            ));
            let _ = self.filter_menu.set(menu);
            let bars = crate::bars_ui::BarsMenu::new(&*widget);
            let _ = self.bars_menu.set(bars);

            let header_menu = gtk::PopoverMenu::from_model(gio::MenuModel::NONE);
            header_menu.set_parent(&*widget);
            header_menu.set_has_arrow(false);
            let _ = self.header_menu.set(header_menu);

            // The right-click menu over a chart. Its items hand the window a `Notice` rather
            // than doing the work here: a dialog and an undo toast are the window's, and the
            // grid's job is to say which chart was asked about.
            let chart_items = gtk::Box::new(gtk::Orientation::Vertical, 0);
            // Each row says its key beside it, so the menu teaches the keyboard: a selected
            // chart answers Return and Delete without the menu at all.
            for (label, key, notice) in [
                (
                    tr!("Edit Chart…"),
                    "Return",
                    Notice::EditChart as fn(usize) -> Notice,
                ),
                (
                    tr!("Export Chart…"),
                    "",
                    Notice::ExportChart as fn(usize) -> Notice,
                ),
                (
                    tr!("Delete Chart"),
                    tr!("Delete"),
                    Notice::DeleteChart as fn(usize) -> Notice,
                ),
            ] {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 24);
                row.append(
                    &gtk::Label::builder()
                        .label(label)
                        .hexpand(true)
                        .xalign(0.0)
                        .build(),
                );
                let shortcut = gtk::Label::new(Some(key));
                shortcut.add_css_class("dim-label");
                row.append(&shortcut);
                let button = gtk::Button::builder().child(&row).build();
                button.add_css_class("flat");
                if label == tr!("Delete Chart") {
                    button.add_css_class("destructive-action");
                }
                button.connect_clicked(glib::clone!(
                    #[weak(rename_to = grid)]
                    widget,
                    move |_| {
                        let imp = grid.imp();
                        if let Some(index) = imp.chart_menu_target.take() {
                            imp.notice(notice(index));
                        }
                        if let Some(menu) = imp.chart_menu.get() {
                            menu.popdown();
                        }
                    }
                ));
                chart_items.append(&button);
            }
            let chart_menu = gtk::Popover::builder()
                .child(&chart_items)
                .has_arrow(true)
                .position(gtk::PositionType::Bottom)
                .build();
            chart_menu.set_parent(&*widget);
            let _ = self.chart_menu.set(chart_menu);

            let cell_menu = gtk::PopoverMenu::from_model(Some(&super::cell_menu_model()));
            cell_menu.set_parent(&*widget);
            cell_menu.set_has_arrow(false);
            let _ = self.cell_menu.set(cell_menu);

            // The spelling half of that menu: its own action group on this widget, because the
            // words it acts on are this widget's state (`spell_target`) rather than the window's.
            let spell = gio::SimpleActionGroup::new();
            for name in ["correct", "ignore", "add"] {
                let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
                action.connect_activate(glib::clone!(
                    #[weak(rename_to = grid)]
                    widget,
                    move |_, target| {
                        if let Some(target) = target.and_then(gtk::glib::Variant::get::<String>) {
                            grid.imp().spell(name, &target);
                        }
                    }
                ));
                spell.add_action(&action);
            }
            let none = gio::SimpleAction::new("none", None);
            none.set_enabled(false);
            spell.add_action(&none);
            widget.insert_action_group("spell", Some(&spell));

            self.editor.set_buffer(&self.buffer);
            // The caret moving is its own event: the completion and the signature hint are
            // both questions about where it is, not about what the text says.
            self.editor.connect_cursor_position_notify(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |_| grid.imp().caret_moved()
            ));
            self.editor.set_parent(&*widget);
            self.editor.set_visible(false);
            self.editor.add_css_class("sheet-editor");

            // Anything the *user* types finalises the reference being pointed at: the next
            // arrow key then starts a new one rather than moving the last.
            self.buffer.connect_text_notify(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |_| {
                    let imp = grid.imp();
                    if !imp.applying.get() {
                        imp.pending.replace(None);
                    }
                    imp.restyle_formula();
                    imp.update_completion();
                    // The editor grows with what is typed into it.
                    grid.queue_allocate();
                    grid.queue_draw();
                }
            ));

            // **Capture phase**, so the grid decides before the editor child; every key it does
            // not claim travels on to the editor, keeping the input method working.
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            keys.connect_key_pressed(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, keyval, _, state| grid.imp().key_pressed(keyval, state)
            ));
            widget.add_controller(keys);

            // One gesture for click and drag alike: a click is a drag that never moved, and
            // writing them separately is how the two disagree about what shift means.
            let click = gtk::GestureClick::new();
            click.connect_pressed(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |_, presses, x, y| {
                    if presses != 2 {
                        return;
                    }
                    // A chart is over the cells, so a double-click on one means the chart —
                    // the same "open what was double-clicked" every object in a spreadsheet
                    // has, and the reason the cell editor never opens underneath it.
                    if let Some((index, _, _)) = grid.imp().chart_hit(x, y) {
                        grid.imp().notice(Notice::EditChart(index));
                        return;
                    }
                    let (_, corner) = grid.imp().selection.get().rect();
                    if grid
                        .imp()
                        .geom()
                        .fill_handle(corner.row, corner.col)
                        .contains(x, y)
                    {
                        grid.imp().fill_down_beside();
                        return;
                    }
                    // On a boundary the second click is a fit, not an edit — the boundary is
                    // in the header band, where there is nothing to type into anyway.
                    match grid.imp().geom().hit(x, y) {
                        Hit::ColEdge(col) => grid.imp().autofit(col),
                        Hit::RowEdge(row) => grid.imp().clear_height(row),
                        _ => grid.imp().begin(Seed::Cell, true),
                    }
                }
            ));
            widget.add_controller(click);

            let drag = gtk::GestureDrag::new();
            drag.connect_drag_begin(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |gesture, x, y| {
                    grid.grab_focus();
                    let imp = grid.imp();
                    let geom = imp.geom();
                    let hit = geom.hit(x, y);
                    if let Some(arrow) = Grid::header_arrow(&geom, hit)
                        && arrow.contains(x, y)
                    {
                        imp.open_header_menu(hit, arrow.x, arrow.y + arrow.h);
                        return;
                    }
                    let extend = gesture
                        .current_event_state()
                        .contains(gtk::gdk::ModifierType::SHIFT_MASK);
                    grid.imp().press(x, y, extend);
                }
            ));
            drag.connect_drag_update(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |gesture, dx, dy| {
                    grid.imp().chart_shift.set(
                        gesture
                            .current_event_state()
                            .contains(gtk::gdk::ModifierType::SHIFT_MASK),
                    );
                    if let Some((x, y)) = gesture.start_point() {
                        grid.imp().extend_to(x + dx, y + dy);
                    }
                }
            ));
            drag.connect_drag_end(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |gesture, offset_x, offset_y| {
                    let started = grid.imp().drag.take();
                    let ctrl = (gesture.current_event_state())
                        .contains(gtk::gdk::ModifierType::CONTROL_MASK);
                    let selected = !grid.imp().filling.get()
                        && !grid.imp().mode.get().is_editing()
                        && matches!(
                            started,
                            Some(Hit::Cell { .. } | Hit::RowHeader(_) | Hit::ColHeader(_))
                        );
                    grid.imp().commit_resize();
                    grid.imp().commit_fill();
                    grid.imp().commit_chart_drag(offset_x, offset_y);
                    if selected {
                        for hook in grid.imp().on_released.borrow().iter() {
                            hook();
                        }
                    }
                    if selected
                        && ctrl
                        && let Some(Hit::Cell { row, col }) = started
                        && grid.imp().selection.get() == Selection::at(Pos::new(row, col))
                    {
                        grid.imp().notice(Notice::FollowLink(Pos::new(row, col)));
                    }
                }
            ));
            widget.add_controller(drag);

            // Right-click, in the order the things under the pointer overlap: a chart floats
            // over the cells, a header means its whole column or row, and a cell means
            // the selection it is part of.
            let secondary = gtk::GestureClick::new();
            secondary.set_button(gtk::gdk::BUTTON_SECONDARY);
            secondary.connect_pressed(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |_, _, x, y| {
                    let imp = grid.imp();
                    if let Some((index, _, _)) = imp.chart_hit(x, y) {
                        // The menu acts on the chart it was opened over, and says so by
                        // selecting it first.
                        imp.select_chart(Some(index));
                        imp.open_chart_menu(index, x, y);
                        return;
                    }
                    let hit = imp.geom().hit(x, y);
                    if imp.open_header_menu(hit, x, y) {
                        return;
                    }
                    if let Hit::Cell { row, col } = hit {
                        imp.open_cell_menu(Pos::new(row, col), x, y);
                    }
                }
            ));
            widget.add_controller(secondary);

            // The pointer says what a press would do before it happens, which is the only
            // thing that makes a 4px target discoverable. Its position is also remembered,
            // because that is what a Ctrl+wheel zoom anchors on.
            let motion = gtk::EventControllerMotion::new();
            motion.connect_motion(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |_, x, y| {
                    grid.imp().pointer.set(Some((x, y)));
                    let chart = grid.imp().chart_hit(x, y);
                    let hovered = chart.map(|(index, _, _)| index);
                    if grid.imp().hovered_chart.replace(hovered) != hovered {
                        grid.queue_draw();
                    }
                    let geom = grid.imp().geom();
                    let (_, corner) = grid.imp().selection.get().rect();
                    let hit = geom.hit(x, y);
                    let header = Some(hit)
                        .filter(|hit| matches!(hit, Hit::ColHeader(_) | Hit::RowHeader(_)));
                    if grid.imp().hovered_header.replace(header) != header {
                        grid.queue_draw();
                    }
                    let cursor = match hit {
                        // A chart is over the cells, so it answers first: its corner resizes
                        // it and the rest of it moves it.
                        _ if chart.is_some() => chart.map(|(_, grip, _)| grip.cursor()),
                        Hit::ColEdge(_) => Some("col-resize"),
                        Hit::RowEdge(_) => Some("row-resize"),
                        Hit::HiddenCols(_, _) | Hit::HiddenRows(_, _) => Some("pointer"),
                        _ if geom.fill_handle(corner.row, corner.col).contains(x, y) => {
                            Some("crosshair")
                        }
                        _ if Grid::header_arrow(&geom, hit)
                            .is_some_and(|arrow| arrow.contains(x, y)) =>
                        {
                            Some("pointer")
                        }
                        // A 14px control nobody has been told about needs the cursor to say
                        // it is one, exactly like the resize boundaries above.
                        _ if grid.imp().filter_button_under(&geom, hit, x, y).is_some()
                            || (grid.imp().list_button())
                                .is_some_and(|(_, button)| button.contains(x, y)) =>
                        {
                            Some("pointer")
                        }
                        _ => None,
                    };
                    grid.set_cursor_from_name(cursor);
                }
            ));
            motion.connect_leave(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |_| {
                    grid.imp().pointer.set(None);
                    let header = grid.imp().hovered_header.take().is_some();
                    if grid.imp().hovered_chart.take().is_some() || header {
                        grid.queue_draw();
                    }
                }
            ));
            widget.add_controller(motion);

            // Ctrl+wheel zooms, anchored on the pointer — the cell under the cursor stays
            // under the cursor. Every other wheel event travels on to the scrolled window,
            // which is the one that knows how to scroll.
            let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            scroll.connect_scroll(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |controller, _, dy| {
                    if !controller
                        .current_event_state()
                        .contains(gtk::gdk::ModifierType::CONTROL_MASK)
                    {
                        return glib::Propagation::Proceed;
                    }
                    let imp = grid.imp();
                    imp.rezoom(grid.zoom() * ZOOM_STEP.powf(-dy), imp.pointer.get());
                    glib::Propagation::Stop
                }
            ));
            widget.add_controller(scroll);

            // A touchpad or touchscreen pinch is the same zoom, anchored on the gesture's centre;
            // it needs two touch points, so it cannot collide with the click and drag gestures.
            // Dark mode and the accent colour arrive as style-manager properties, and GTK does not
            // expose `css_changed`, so these two notifies repaint from a fresh palette. The accent
            // property is libadwaita ≥ 1.6; connecting by name is inert on 1.5.
            let style = libadwaita::StyleManager::default();
            style.connect_dark_notify(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |_| grid.imp().restyle()
            ));
            style.connect_notify_local(
                Some("accent-color"),
                glib::clone!(
                    #[weak(rename_to = grid)]
                    widget,
                    move |_, _| grid.imp().restyle()
                ),
            );

            let pinch = gtk::GestureZoom::new();
            pinch.connect_begin(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |_, _| grid.imp().pinch_base.set(grid.zoom())
            ));
            pinch.connect_scale_changed(glib::clone!(
                #[weak(rename_to = grid)]
                widget,
                move |gesture, scale| {
                    let imp = grid.imp();
                    imp.rezoom(imp.pinch_base.get() * scale, gesture.bounding_box_center());
                }
            ));
            widget.add_controller(pinch);
        }
    }

    impl ScrollableImpl for Grid {}

    impl Grid {
        /// Where the in-cell editor sits: over the active cell, grown to fit the text but
        /// never past the edge of the view.
        fn allocate_editor(&self, width: f64) {
            if !self.editor.is_visible() {
                return;
            }
            let active = self.selection.get().active;
            // Over the whole merge when the cell is one's top-left.
            let merge = self
                .app
                .borrow()
                .as_ref()
                .and_then(|app| app.merge_at(self.sheet.get(), active).ok().flatten());
            let cell = match merge {
                Some((start, end)) => self
                    .geom()
                    .range_rect((start.row, start.col), (end.row, end.col)),
                None => self.geom().cell_rect(active.row, active.col),
            };
            // Measured from the text, not from the widget: a `gtk::Text` asks for a width
            // in characters and knows nothing about what it is holding, so an unmeasured
            // editor clips a formula at the column's edge.
            let layout = self.layout();
            // Measured in what the editor actually draws with — the cell's font and the zoom
            // — or the editor is sized for text a different size to the text in it.
            layout.set_attributes(self.editor.attributes().as_ref());
            layout.set_width(-1);
            layout.set_text(&self.buffer.text());
            let wanted = f64::from(layout.pixel_size().0) + 4.0 * PAD;
            let w = wanted.max(cell.w).min((width - cell.x).max(cell.w));
            let rect = Rect { w, ..cell };
            self.editor_rect.set(rect);
            self.editor.size_allocate(
                &gtk::gdk::Rectangle::new(
                    rect.x as i32,
                    rect.y as i32,
                    rect.w as i32,
                    rect.h as i32,
                ),
                -1,
            );
        }
    }

    impl WidgetImpl for Grid {
        /// A scrollable asks for nothing and takes what it is given; the scrolled window
        /// decides the size and this decides what fits in it.
        fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            self.configure_adjustments(f64::from(width), f64::from(height));
            self.allocate_editor(f64::from(width));
        }

        /// The font and the metrics derived from it are only knowable once the widget has
        /// a display to ask.
        fn realize(&self) {
            self.parent_realize();
            self.restyle();
        }

        /// A theme switch, a font change or a new display: everything derived from the
        /// style is dropped and derived again.
        fn system_setting_changed(&self, setting: &gtk::SystemSetting) {
            self.parent_system_setting_changed(setting);
            self.restyle();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.explore_again();
            let widget = self.obj();
            let width = f64::from(widget.width());
            let height = f64::from(widget.height());
            let geom = self.geom();
            let palette = self.palette();
            let filter = self.filter();
            snapshot.append_color(&palette.background, &rect(0.0, 0.0, width, height));
            // With frozen rows or columns the sheet is drawn once per pane, each in its own
            // rectangle and with its own scroll (`GridGeom::panes`); without, there is one.
            let panes = geom.panes(width, height);
            let frames: Vec<Frame> = panes
                .into_iter()
                .map(|pane| Frame {
                    snapshot,
                    palette,
                    cells: self.read(&pane.rows, &pane.cols),
                    filter: filter.clone(),
                    rows: pane.rows,
                    cols: pane.cols,
                    geom: pane.geom,
                    clip: pane.clip,
                    width,
                    height,
                    selection: self.selection.get(),
                })
                .collect();
            for frame in &frames {
                self.draw_body(frame);
            }
            for frame in &frames {
                self.draw_headers(frame);
                self.draw_hidden_markers(frame);
            }
            let (frozen_w, frozen_h) = geom.frozen_size();
            let line = with_alpha(palette.header_text, 0.55);
            if geom.frozen_cols > 0 {
                let x = (geom.header_w + frozen_w).min(width) - 1.0;
                snapshot.append_color(&line, &rect(x, 0.0, 1.0, height));
            }
            if geom.frozen_rows > 0 {
                let y = (geom.header_h + frozen_h).min(height) - 1.0;
                snapshot.append_color(&line, &rect(0.0, y, width, 1.0));
            }
            if let Some(frame) = frames.last() {
                self.draw_resize_hint(frame);
            }
            // Last, and only while editing: a real child widget, drawn over its cell.
            if self.editor.is_visible() {
                widget.snapshot_child(&self.editor, snapshot);
            }
        }
    }

    impl Grid {
        /// One pane of the sheet body, in its own clip: everything but the headers.
        fn draw_body(&self, frame: &Frame) {
            let snapshot = frame.snapshot;
            snapshot.push_clip(&rect(
                frame.clip.x,
                frame.clip.y,
                frame.clip.w,
                frame.clip.h,
            ));
            // Cell backgrounds go **under** the selection wash: a tint over a yellow cell
            // still reads as selected, where a yellow cell over the tint hides it.
            self.draw_backgrounds(frame);
            Self::draw_selection(frame);
            self.draw_flash(frame);
            Self::draw_lines(frame);
            // And a cell's own borders over the grid lines, which is what makes a ruled
            // table look ruled rather than slightly darker.
            self.draw_borders(frame);
            self.draw_cells(frame);
            self.draw_checkboxes(frame);
            // The role marks go over the values for the same reason the hints do: both are
            // drawn in the room `draw_cells` left them.
            self.draw_roles(frame);
            self.draw_findings(frame);
            self.draw_comments(frame);
            // Over the values, because a hint is drawn in the room the value left and has
            // to be able to sit on the space an overflowing neighbour would otherwise use.
            self.draw_hints(frame);
            // Charts float over the sheet body (`table:shapes` is a sibling of the rows, not
            // inside one), so they are drawn over every cell's own text.
            self.draw_charts(frame);
            // Over the text, because the button sits on top of the heading's right-hand end
            // and the heading is what would otherwise run through it.
            self.draw_filter_buttons(frame);
            Self::draw_active(frame);
            self.draw_list_button(frame);
            self.draw_fill(frame);
            self.draw_trace(frame);
            self.draw_references(frame);
            snapshot.pop();
        }
    }

    /// `grind_core::layout::Metrics` over Pango, for [`Grid::measure_rows`] and a chart's text:
    /// the same line breaker the word processor uses. Built per pass, since a cell's weight,
    /// slant and size vary cell to cell, so `font_desc_for` answers per fragment.
    pub(crate) struct SheetMetrics {
        context: pango::Context,
        /// A layout of this measurement pass's own — never the widget's shared, cached one,
        /// so a row-height pass needs no "what was set for a measurement has to be unset"
        /// cleanup afterwards.
        layout: pango::Layout,
        /// The widget's own font at zoom 1 — a measurement is never zoomed, the same rule
        /// [`font`]'s own doc comment states for drawing.
        base: pango::FontDescription,
        /// What this pass has measured, by font and text: fitting a sheet asks about the same
        /// words in the same few fonts thousands of times, and Pango is the slow half of it.
        widths: RefCell<Vec<(FontKey, Widths)>>,
        heights: RefCell<Vec<(FontKey, f32)>>,
    }

    /// One style's font as a whole `pango::FontDescription`, size included — a spreadsheet's
    /// oversized-font row is exactly this field. A free function over `base`, testable with no
    /// Pango context, like [`font`] and [`font_scale`].
    pub(crate) fn font_desc_for(
        base: &pango::FontDescription,
        style: &grind_core::style::TextStyle,
    ) -> pango::FontDescription {
        let mut font = base.clone();
        if let Some(scale) = scale_of(style.font_size.as_deref()) {
            // In the base's own kind of size: an absolute one is device units, not points.
            let size = f64::from(base.size()) * scale;
            if base.is_size_absolute() {
                font.set_absolute_size(size.round());
            } else {
                font.set_size(size.round() as i32);
            }
        }
        match style.font_weight.as_deref() {
            Some("bold") => font.set_weight(pango::Weight::Bold),
            Some("normal") => font.set_weight(pango::Weight::Normal),
            Some(n) => {
                if let Ok(n) = n.parse::<i32>() {
                    font.set_weight(pango::Weight::__Unknown(n));
                }
            }
            None => {}
        }
        match style.font_style.as_deref() {
            Some("italic") => font.set_style(pango::Style::Italic),
            Some("oblique") => font.set_style(pango::Style::Oblique),
            Some("normal") => font.set_style(pango::Style::Normal),
            _ => {}
        }
        font
    }

    impl SheetMetrics {
        /// Measuring in `widget`'s own font, at zoom 1.
        pub(crate) fn of(widget: &impl IsA<gtk::Widget>) -> Self {
            let context = widget.pango_context();
            let base = context.font_description().unwrap_or_default();
            SheetMetrics {
                layout: {
                    let layout = pango::Layout::new(&context);
                    layout.set_attributes(Some(&tabular()));
                    layout
                },
                context,
                base,
                widths: RefCell::default(),
                heights: RefCell::default(),
            }
        }

        /// The widget's font in `style`.
        pub(crate) fn font(&self, style: &grind_core::style::TextStyle) -> pango::FontDescription {
            font_desc_for(&self.base, style)
        }
    }

    impl grind_core::layout::Metrics for SheetMetrics {
        /// `pango::LayoutLine::index_to_x` gives every cumulative advance from one shaping pass —
        /// `advance("a") + advance("b")` is not `advance("ab")` once kerning applies.
        fn advances(&self, text: &str, style: &grind_core::style::TextStyle, out: &mut Vec<f32>) {
            let mut widths = self.widths.borrow_mut();
            let at = if let Some(at) = widths.iter().position(|(font, _)| font.is(style)) {
                at
            } else {
                widths.push((FontKey::of(style), HashMap::new()));
                widths.len() - 1
            };
            let known = &mut widths[at].1;
            if let Some(known) = known.get(text) {
                out.extend_from_slice(known);
                return;
            }
            let from = out.len();
            self.measure(text, &font_desc_for(&self.base, style), out);
            if known.len() > 100_000 {
                known.clear();
            }
            known.insert(text.to_owned(), out[from..].to_vec());
        }

        fn line_height(&self, style: &grind_core::style::TextStyle) -> f32 {
            if let Some((_, height)) = self
                .heights
                .borrow()
                .iter()
                .find(|(font, _)| font.is(style))
            {
                return *height;
            }
            let font = font_desc_for(&self.base, style);
            let metrics = self.context.metrics(Some(&font), None);
            let scale = f64::from(pango::SCALE);
            let height = (f64::from(metrics.ascent() + metrics.descent()) / scale).max(1.0) as f32;
            self.heights.borrow_mut().push((FontKey::of(style), height));
            height
        }
    }

    /// Each text measured in one font, and its advances.
    type Widths = HashMap<String, Vec<f32>>;

    /// What [`font_desc_for`] reads of a style: two styles alike in these measure alike.
    struct FontKey {
        size: Option<String>,
        weight: Option<String>,
        slant: Option<String>,
    }

    impl FontKey {
        fn of(style: &grind_core::style::TextStyle) -> Self {
            FontKey {
                size: style.font_size.clone(),
                weight: style.font_weight.clone(),
                slant: style.font_style.clone(),
            }
        }

        fn is(&self, style: &grind_core::style::TextStyle) -> bool {
            self.size == style.font_size
                && self.weight == style.font_weight
                && self.slant == style.font_style
        }
    }

    impl SheetMetrics {
        /// [`grind_core::layout::Metrics::advances`] asked of Pango.
        fn measure(&self, text: &str, font: &pango::FontDescription, out: &mut Vec<f32>) {
            self.layout.set_font_description(Some(font));
            let scale = f64::from(pango::SCALE);
            let mut base = 0.0;
            for (index, segment) in text.split('\n').enumerate() {
                if index > 0 {
                    // The break itself: one advance, no width, because the line ends there —
                    // `wrap` breaks on it regardless of what this reports.
                    out.push(base as f32);
                }
                self.layout.set_text(segment);
                let Some(line) = self.layout.line(0) else {
                    continue;
                };
                let mut last = base;
                for (byte, _) in segment.char_indices() {
                    last = base + f64::from(line.index_to_x(byte as i32, true)) / scale;
                    out.push(last as f32);
                }
                base = last;
            }
        }
    }

    impl Grid {
        /// What the document says about one axis, in pixels.
        ///
        /// ponytail: read afresh every time; a document sizes a handful of tracks, so this is a
        /// short `BTreeMap` walk that cannot go stale. Cache it against a change token if a
        /// profiler blames it.
        fn track_lengths(&self, rows: bool) -> Vec<(u32, f64)> {
            let sheet = self.sheet.get();
            let app = self.app.borrow();
            let sizes = app
                .as_ref()
                .and_then(|app| {
                    if rows {
                        app.row_heights(sheet).ok()
                    } else {
                        app.col_widths(sheet).ok()
                    }
                })
                .unwrap_or_default();
            sizes
                .iter()
                .filter_map(|(i, len)| {
                    Some((*i, style::length_mm(len)? * self.metrics.get().px_per_mm))
                })
                .collect()
        }

        /// The columns, unzoomed — what a natural height is measured against.
        fn col_sizes(&self) -> Sizes {
            let mut widths = self.track_lengths(false);
            // Last, so a column hidden by hand is hidden whatever width it was given: zero,
            // which `Sizes` keeps as a track that displaces nothing — the column twin of
            // what filtering already does to a row's height in `geom` below.
            let sheet = self.sheet.get();
            if let Some(app) = self.app.borrow().as_ref() {
                widths.extend(
                    app.hidden_cols(sheet)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|col| (col, 0.0)),
                );
            }
            Sizes::new(self.metrics.get().col_width, MAX_COLS, widths)
        }

        pub(super) fn geom(&self) -> GridGeom {
            let m = self.metrics.get();
            let zoom = self.zoom.get();
            // The document's own heights are given *after* the measured ones, because
            // `Sizes::new` keeps the last entry for an index: a row the document sized keeps
            // that size and clips, which is what an explicit height means — unless the height
            // only measures the row, which its content may outgrow.
            let sheet = self.sheet.get();
            let measured = self
                .app
                .borrow()
                .as_ref()
                .and_then(|app| app.measured_rows(sheet).ok())
                .unwrap_or_default();
            let mut heights = grind_sheet::autoheight::heights(
                self.auto_heights(),
                self.track_lengths(true),
                &measured,
                m.row_height,
            );
            // Last, so a filtered or manually hidden row is hidden whatever height it was
            // given: zero, which `Sizes` keeps as a track that displaces nothing.
            if let Some(app) = self.app.borrow().as_ref() {
                heights.extend(
                    app.hidden_rows(sheet)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|row| (row, 0.0)),
                );
                heights.extend(
                    app.manually_hidden_rows(sheet)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|row| (row, 0.0)),
                );
            }
            let mut rows = Sizes::new(m.row_height, MAX_ROWS, heights)
                .scaled(zoom)
                .snapped();
            let mut cols = self.col_sizes().scaled(zoom).snapped();
            // A resize in progress is painted before it is stored, so the whole grid reflows
            // under the pointer rather than a guide line standing in for it. It arrives in
            // screen pixels, which is why it goes on after the zoom rather than before.
            match self.resize.get() {
                Some(Resize {
                    track: Hit::ColEdge(col),
                    size,
                }) => cols = cols.with(col, size),
                Some(Resize {
                    track: Hit::RowEdge(row),
                    size,
                }) => rows = rows.with(row, size),
                _ => {}
            }
            let (frozen_rows, frozen_cols) = self
                .app
                .borrow()
                .as_ref()
                .and_then(|app| app.frozen(sheet).ok())
                .unwrap_or_default();
            GridGeom {
                header_w: (m.header_w * zoom).round(),
                header_h: (m.header_h * zoom).round(),
                rows,
                cols,
                scroll_x: self
                    .hadjustment
                    .borrow()
                    .as_ref()
                    .map_or(0.0, |a| a.value().round()),
                scroll_y: self
                    .vadjustment
                    .borrow()
                    .as_ref()
                    .map_or(0.0, |a| a.value().round()),
                frozen_rows,
                frozen_cols,
            }
        }

        /// Natural heights for the rows that need one, measured once per document change. A row is
        /// only grown: the default fits a line of the widget's font, so only a cell
        /// `look::grows_row` names is laid out.
        fn auto_heights(&self) -> Vec<(u32, f64)> {
            if let Some(measured) = self.auto_rows.borrow().as_ref() {
                return measured.clone();
            }
            let measured = self.measure_rows();
            self.auto_rows.replace(Some(measured.clone()));
            measured
        }

        /// A wrapped cell's height comes from `grind_core::layout::wrap` through [`SheetMetrics`],
        /// the breaker paragraphs use, rather than from a Pango-only idea of where a line may end.
        fn measure_rows(&self) -> Vec<(u32, f64)> {
            let Some(app) = self.app.borrow().clone() else {
                return Vec::new();
            };
            let sheet = self.sheet.get();
            let Ok((used_rows, used_cols)) = app.used_extent(sheet) else {
                return Vec::new();
            };
            if used_rows == 0
                || used_cols == 0
                || u64::from(used_rows) * u64::from(used_cols) > AUTO_HEIGHT_CELLS
            {
                return Vec::new();
            }
            let Ok(viewport) = app.get_viewport_to_measure(sheet, 0..used_rows, 0..used_cols)
            else {
                return Vec::new();
            };

            let default = self.metrics.get().row_height;
            let cols = self.col_sizes();
            let metrics = SheetMetrics::of(&*self.obj());
            let mut measured = Vec::new();
            for row in 0..used_rows {
                let mut tallest: f32 = 0.0;
                for col in 0..used_cols {
                    // A merge on one row is measured as wide as its columns; a taller one
                    // grows none of its rows (`doc/ods-format.md` §5.4).
                    let mut span = col..col + 1;
                    if let Some(merge) = viewport.merge_at(row, col) {
                        if merge.anchor != Pos::new(row, col) || merge.end.row != row {
                            continue;
                        }
                        span = col..merge.end.col + 1;
                    }
                    let style = viewport.style(row, col);
                    let Some(text) = viewport
                        .text(row, col)
                        .filter(|text| look::grows_row(style, text))
                    else {
                        continue;
                    };
                    let wrapping = look::wraps(style)
                        && !viewport
                            .get(row, col)
                            .is_some_and(grind_sheet::numfmt::is_number);
                    let text_style = look::text_style(style);
                    // A width of zero is `wrap`'s own "do not wrap" sentinel — one line per
                    // mandatory break, which is what the un-wrapped case wants.
                    let width = if wrapping {
                        let across: f64 = span.map(|c| cols.size_of(c)).sum();
                        (across - 2.0 * PAD).max(1.0) as f32
                    } else {
                        0.0
                    };
                    let fragment = grind_core::layout::Fragment {
                        text,
                        style: &text_style,
                    };
                    let laid_out =
                        grind_core::layout::wrap(std::slice::from_ref(&fragment), width, &metrics);
                    tallest = tallest.max(look::needed_height(&laid_out, style));
                }
                if f64::from(tallest) + ROW_PAD > default {
                    measured.push((row, (f64::from(tallest) + ROW_PAD).ceil()));
                }
            }
            measured
        }

        /// The one read a paint makes — [`Frame::cells`].
        fn read(
            &self,
            rows: &std::ops::Range<u32>,
            cols: &std::ops::Range<u32>,
        ) -> Option<grind_sheet::Viewport> {
            let app = self.app.borrow();
            let app = app.as_ref()?;
            let fetch = cols.start.saturating_sub(OVERFLOW_MARGIN)
                ..(cols.end.saturating_add(OVERFLOW_MARGIN)).min(MAX_COLS);
            app.get_viewport_with(self.sheet.get(), rows.clone(), fetch, self.overlays.get())
                .ok()
        }

        fn palette(&self) -> Palette {
            if let Some(palette) = *self.palette.borrow() {
                return palette;
            }
            let palette = Palette::of(&*self.obj());
            self.palette.replace(Some(palette));
            palette
        }

        fn layout(&self) -> pango::Layout {
            if let Some(layout) = self.layout.borrow().as_ref() {
                return layout.clone();
            }
            let layout = self.obj().create_pango_layout(None);
            self.layout.replace(Some(layout.clone()));
            layout
        }

        /// What a *cell's* layout draws with — [`font`] at the current zoom.
        fn cell_attrs(&self, style: Option<&grind_sheet::style::CellStyle>) -> pango::AttrList {
            font(style, self.zoom.get())
        }

        /// What text this shell draws itself uses: `extra`, and `scale` on top of the zoom —
        /// both in one `scale` attribute, for the reason [`font`] gives. Nothing here is a
        /// cell, so nothing here is sized by the document.
        fn chrome(&self, extra: Option<pango::AttrList>, scale: f64) -> Option<pango::AttrList> {
            let scale = scale * self.zoom.get();
            if scale == 1.0 {
                return extra;
            }
            let attrs = extra.unwrap_or_default();
            attrs.insert(pango::AttrFloat::new_scale(scale));
            Some(attrs)
        }

        /// Drop everything derived from the style and derive it again.
        fn restyle(&self) {
            self.palette.replace(None);
            self.layout.replace(None);
            // Row heights are measured in the widget's font, so a new one remeasures them.
            self.auto_rows.replace(None);
            self.explored_at.replace(None);
            self.update_metrics();
            // The reference colouring picks its palette by light or dark, so an edit open
            // across a theme flip has to be recoloured with the new one.
            if self.mode.get().is_editing() {
                self.restyle_formula();
            }
            self.obj().queue_resize();
        }

        /// Row height, column width and the header band, all derived from the font — so a
        /// larger text size gives taller rows rather than clipped text.
        fn update_metrics(&self) {
            let metrics = self.obj().pango_context().metrics(None, None);
            let scale = f64::from(pango::SCALE);
            let line = f64::from(metrics.ascent() + metrics.descent()) / scale;
            let digit = (f64::from(metrics.approximate_digit_width()) / scale).max(1.0);
            let row_height = (line + ROW_PAD).ceil();
            let points = self.obj().pango_context().font_description().map_or(
                look::DEFAULT_FONT_PT,
                |font| {
                    let size = f64::from(font.size()) / scale;
                    // An absolute size is in pixels, 96 to the inch.
                    if font.is_size_absolute() {
                        size * 0.75
                    } else {
                        size
                    }
                },
            );
            let grown = if points > 0.0 {
                points / look::DEFAULT_FONT_PT
            } else {
                1.0
            };
            self.metrics.set(Metrics {
                px_per_mm: PX_PER_MM * grown,
                row_height,
                col_width: (digit * 11.0).ceil(),
                // Wide enough for the last row number, 1048576.
                header_w: (digit * 8.0).ceil(),
                header_h: row_height,
            });
        }

        fn set_adjustment(
            &self,
            orientation: gtk::Orientation,
            adjustment: Option<gtk::Adjustment>,
        ) {
            let adjustment = adjustment.unwrap_or_default();
            let vertical = !matches!(orientation, gtk::Orientation::Horizontal);
            adjustment.connect_value_changed(glib::clone!(
                #[weak(rename_to = grid)]
                self.obj(),
                move |adj| {
                    // The editor is allocated over a cell, so scrolling has to move it as
                    // well as repaint — otherwise it stays put while the sheet slides.
                    if grid.imp().editor.is_visible() {
                        grid.queue_allocate();
                    }
                    if vertical {
                        grid.imp().check_freeze_offer(adj.value());
                    }
                    grid.queue_draw();
                }
            ));
            match orientation {
                gtk::Orientation::Horizontal => self.hadjustment.replace(Some(adjustment)),
                _ => self.vadjustment.replace(Some(adjustment)),
            };
            self.obj().queue_allocate();
        }

        /// Size the scrollbars. `upper` is **not** the sheet's full extent, where a thumb is a few
        /// pixels and a click lands in row 800000: it is the used extent plus a screenful, growing
        /// as the view moves into it.
        fn configure_adjustments(&self, width: f64, height: f64) {
            let geom = self.geom();
            let (used_rows, used_cols) = self.used_extent();
            let page_w = (width - geom.header_w).max(1.0);
            let page_h = (height - geom.header_h).max(1.0);

            configure(
                self.hadjustment.borrow().as_ref(),
                page_w,
                geom.cols.offset_of(used_cols.min(MAX_COLS)),
                geom.cols.size_of(0),
                geom.cols.total(),
            );
            configure(
                self.vadjustment.borrow().as_ref(),
                page_h,
                geom.rows.offset_of(used_rows.min(MAX_ROWS)),
                geom.rows.size_of(0),
                geom.rows.total(),
            );
        }

        pub fn used_extent(&self) -> (u32, u32) {
            self.app
                .borrow()
                .as_ref()
                .and_then(|app| app.used_extent(self.sheet.get()).ok())
                .unwrap_or((0, 0))
        }

        fn check_freeze_offer(&self, value: f64) {
            let prev = self.last_scroll_y.replace(value);
            let row0 = self.geom().rows.size_of(0);
            if row0 > 0.0 && value > prev && value >= row0 {
                self.notice(Notice::FreezeHeader(self.sheet.get()));
            }
        }

        // --- events ---

        /// A key, in [`keymap`]'s vocabulary. `Proceed` for everything this shell does not
        /// claim, which is what keeps the toolkit's own bindings working.
        fn key_pressed(
            &self,
            keyval: gtk::gdk::Key,
            state: gtk::gdk::ModifierType,
        ) -> glib::Propagation {
            let mods = Mods {
                ctrl: state.contains(gtk::gdk::ModifierType::CONTROL_MASK),
                shift: state.contains(gtk::gdk::ModifierType::SHIFT_MASK),
                alt: state.contains(gtk::gdk::ModifierType::ALT_MASK),
            };
            // A selected chart has the keyboard: Delete deletes it, the arrows nudge it.
            if !self.mode.get().is_editing()
                && let Some(handled) = self.chart_key(keyval, mods)
            {
                return handled;
            }
            // While the list is up it owns the keys that pick from it, and nothing else —
            // typing keeps narrowing it, and every other key means what it always means.
            if let Some(completion) = self.completion.get().filter(|c| c.is_visible()) {
                match key_of(keyval) {
                    Key::Up => {
                        completion.step(-1);
                        return glib::Propagation::Stop;
                    }
                    Key::Down => {
                        completion.step(1);
                        return glib::Propagation::Stop;
                    }
                    Key::Tab | Key::Return => {
                        if let Some((span, insert)) = completion.accept() {
                            self.replace(span, &insert);
                            return glib::Propagation::Stop;
                        }
                    }
                    Key::Escape => {
                        completion.hide();
                        return glib::Propagation::Stop;
                    }
                    _ => {}
                }
            }

            // Space on a checkbox's cell ticks it, as it does in every spreadsheet that has them.
            if keyval == gtk::gdk::Key::space
                && !mods.ctrl
                && !mods.alt
                && !self.mode.get().is_editing()
                && self.selection.get().is_single()
            {
                let at = self.selection.get().active;
                if self.checkbox_box(at.row, at.col).is_some() {
                    self.toggle_checkbox(at);
                    return glib::Propagation::Stop;
                }
            }

            let text = self.buffer.text().to_string();
            let at = state::Where {
                mode: self.mode.get(),
                text: &text,
                caret: self.caret(),
                pending: self.pending.borrow().is_some(),
            };
            let action = match state::on_key(at, key_of(keyval), mods) {
                Outcome::Passthrough => return glib::Propagation::Proceed,
                Outcome::Navigate(action) => action,
                Outcome::Begin(seed) => {
                    self.begin(seed, true);
                    // The seeded character is already in the buffer, so the key must not
                    // also reach the editor and be typed a second time.
                    return glib::Propagation::Stop;
                }
                Outcome::Commit(direction) => {
                    self.commit(direction);
                    return glib::Propagation::Stop;
                }
                Outcome::Cancel => {
                    self.cancel();
                    return glib::Propagation::Stop;
                }
                Outcome::Clear => {
                    self.clear();
                    return glib::Propagation::Stop;
                }
                Outcome::ToggleMode => {
                    self.mode.set(match self.mode.get() {
                        Mode::Edit => Mode::Enter,
                        _ => Mode::Edit,
                    });
                    return glib::Propagation::Stop;
                }
                Outcome::Point { motion, extend } => {
                    self.point(motion, extend);
                    return glib::Propagation::Stop;
                }
                Outcome::CycleAbsolute => {
                    self.cycle_absolute();
                    return glib::Propagation::Stop;
                }
            };
            let selection = match action {
                Action::Move { motion, extend } => {
                    let Some(app) = self.app.borrow().clone() else {
                        return glib::Propagation::Stop;
                    };
                    let geom = self.geom();
                    grind_sheet::nav::apply(
                        &app,
                        self.sheet.get(),
                        self.selection.get(),
                        (motion, extend),
                        self.extent().page,
                        (&geom.rows, &geom.cols),
                    )
                }
                Action::SelectAll => {
                    let Some(app) = self.app.borrow().clone() else {
                        return glib::Propagation::Stop;
                    };
                    grind_sheet::nav::all(&app, self.sheet.get(), self.selection.get())
                }
                Action::Copy => {
                    self.copy(false);
                    return glib::Propagation::Stop;
                }
                Action::Cut => {
                    self.copy(true);
                    return glib::Propagation::Stop;
                }
                Action::Paste => {
                    self.paste(false);
                    return glib::Propagation::Stop;
                }
                Action::CopyValue => {
                    self.copy_value();
                    return glib::Propagation::Stop;
                }
                Action::Fill(dir) => {
                    self.fill(dir);
                    return glib::Propagation::Stop;
                }
            };
            self.set_selection(selection);
            glib::Propagation::Stop
        }

        /// Start editing the active cell. `Seed::Cell` needs no work: with no edit open the buffer
        /// already holds the cell's input text.
        pub fn begin(&self, seed: Seed, focus_cell: bool) {
            self.pending.replace(None);
            if let Seed::Char(c) = seed {
                self.buffer.set_text(c.to_string());
            }
            self.mode.set(match seed {
                Seed::Char(_) => Mode::Enter,
                Seed::Cell => Mode::Edit,
            });
            self.editor.set_visible(true);
            self.editing_changed(true);
            if focus_cell {
                self.editor.grab_focus();
                // Focusing selects everything, which would make the next keystroke delete
                // the seed; the caret belongs at the end of what is there.
                self.editor.set_position(-1);
            }
            self.restyle_formula();
            self.update_completion();
            self.obj().queue_allocate();
            self.obj().queue_draw();
        }

        /// An edit that begins with `text` typed: Enter mode, the buffer replaced, the caret last.
        pub fn begin_with(&self, text: &str) {
            self.pending.replace(None);
            self.buffer.set_text(text);
            self.mode.set(Mode::Enter);
            self.editor.set_visible(true);
            self.editing_changed(true);
            self.editor.grab_focus();
            self.editor.set_position(-1);
            self.restyle_formula();
            self.update_completion();
            self.obj().queue_allocate();
            self.obj().queue_draw();
        }

        // --- pointing (doc/sheet-shell.md's formula UX) ---

        /// Where the caret is, as a byte offset into the buffer: the in-cell editor's while an
        /// edit is open, and the end of the text otherwise. The formula bar reports its own caret,
        /// asking this only without the focus.
        pub fn caret(&self) -> usize {
            let text = self.buffer.text().to_string();
            if !self.editor.is_visible() {
                return text.len();
            }
            let position = self.editor.position().max(0) as usize;
            text.char_indices()
                .nth(position)
                .map_or(text.len(), |(byte, _)| byte)
        }

        /// Move — or start — the reference being pointed at.
        fn point(&self, motion: keymap::Motion, extend: bool) {
            let pending = self.pending.borrow().clone();
            let from = match &pending {
                Some(pending) => Selection {
                    anchor: pending.anchor,
                    active: pending.active,
                },
                // The first arrow points one cell away from the one being edited, which is
                // where the eye already is.
                None => Selection::at(self.selection.get().active),
            };
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let occupied = grind_sheet::nav::occupied(&app, self.sheet.get());
            let moved = keymap::moved(from, motion, extend, self.extent(), &occupied);
            self.set_pending(moved, pending.map(|p| p.span));
        }

        /// Write the reference `selection` names into the buffer, replacing whatever was
        /// written for it last time.
        fn set_pending(&self, selection: Selection, span: Option<std::ops::Range<usize>>) {
            let (start, end) = selection.rect();
            let text = display::reference_text(&grind_sheet::a1::reference(None, start, end));
            let span = span.unwrap_or_else(|| {
                let caret = self.caret();
                caret..caret
            });
            // A click here focuses the grid, not the editor, so reclaim it — every point-mode
            // update funnels through here. Before the replacement: focusing a `gtk::Text` selects
            // all its content, and `replace` ends by placing the caret, which collapses that
            // selection.
            self.editor.grab_focus();
            let placed = self.replace(span, &text);
            self.pending.replace(Some(Pending {
                span: placed,
                anchor: selection.anchor,
                active: selection.active,
            }));
            // The cells being pointed at have to be on screen, or pointing at a cell below
            // the fold means typing blind.
            self.scroll_into_view(selection.active);
            self.obj().queue_draw();
        }

        /// Replace a byte range of the buffer, leaving the caret after what was written.
        /// Returns the range the new text occupies.
        fn replace(&self, span: std::ops::Range<usize>, with: &str) -> std::ops::Range<usize> {
            let full = self.buffer.text().to_string();
            let (head, tail) = (&full[..span.start], &full[span.end.min(full.len())..]);
            let text = format!("{head}{with}{tail}");
            let placed = span.start..span.start + with.len();
            self.applying.set(true);
            self.buffer.set_text(&text);
            self.editor.set_position(caret_at(&text, placed.end));
            self.applying.set(false);
            self.restyle_formula();
            // The buffer's own change signal fired *inside* `set_text`, before the caret
            // moved — so anything that reads the caret has to be told again, now.
            self.caret_moved();
            placed
        }

        /// F4: `B2` → `$B$2` → `B$2` → `$B2` → `B2`, on the reference being pointed at or
        /// the one under the caret.
        fn cycle_absolute(&self) {
            let text = self.buffer.text().to_string();
            let at = self
                .pending
                .borrow()
                .as_ref()
                .map_or_else(|| self.caret(), |pending| pending.span.end);
            let Some((span, replacement)) = state::cycle_absolute(&text, at) else {
                return;
            };
            let placed = self.replace(span, &replacement);
            // The pending reference keeps pointing at the same cells; only its spelling and
            // therefore its length changed.
            if let Some(pending) = self.pending.borrow_mut().as_mut() {
                pending.span = placed;
            }
            self.obj().queue_draw();
        }

        /// Whether a click on the grid should point at cells rather than move the cursor.
        fn pointing(&self) -> bool {
            self.mode.get().is_editing()
                && (self.pending.borrow().is_some()
                    || state::ref_eligible(&self.buffer.text(), self.caret()))
        }

        /// Offer what could be typed next, under the cell being typed into.
        fn update_completion(&self) {
            let Some(completion) = self.completion.get() else {
                return;
            };
            if !self.mode.get().is_editing() {
                return completion.hide();
            }
            let text = self.buffer.text();
            if !text.starts_with('=')
                && self.caret() == text.len()
                && let Some(suggestion) = self.app.borrow().as_ref().and_then(|app| {
                    app.text_completion(self.sheet.get(), self.selection.get().active, &text)
                })
            {
                return completion.update_text(&text, &suggestion, self.editor_rect.get());
            }
            let names: Vec<String> = self
                .app
                .borrow()
                .as_ref()
                .map_or_default(|app| app.names().into_iter().map(|(name, _)| name).collect());
            completion.update(&text, self.caret(), &names, self.editor_rect.get());
        }

        /// Fan out a caret move: what can be offered and what the hint says both change.
        fn caret_moved(&self) {
            self.update_completion();
            for hook in self.on_caret.borrow().iter() {
                hook();
            }
        }

        /// What the in-cell editor draws with: the reference colouring (the formula bar colours
        /// its copy from the same function) over the cell's own font and the zoom. The editor is a
        /// real `gtk::Text`, so it is told as Pango attributes, the grid's own language for the
        /// cell. Font only: the colour stays the theme's, since the reference colouring owns the
        /// foreground.
        pub fn restyle_formula(&self) {
            let text = self.buffer.text().to_string();
            let dark = crate::theme::is_dark(&self.palette());
            let attrs = crate::theme::reference_attributes(&text, dark);
            let pos = self.selection.get().active;
            let style = self
                .app
                .borrow()
                .as_ref()
                .and_then(|app| app.style_at(self.sheet.get(), pos).ok().flatten());
            for attribute in self.cell_attrs(style.as_ref()).attributes() {
                attrs.insert(attribute);
            }
            self.editor.set_attributes(Some(&attrs));
        }

        /// Store what the buffer holds, then move. Display form goes back to canonical — the one
        /// step between the editor and `App::enter` — and a formula that will not parse **does not
        /// commit**: the edit stays open with the caret on the problem, rather than storing
        /// `=SUM(B2` as text.
        pub fn commit(&self, direction: Option<Dir>) {
            let app = self.app.borrow().clone();
            let (Some(app), true) = (app, self.mode.get().is_editing()) else {
                return;
            };
            let text = self.buffer.text().to_string();
            // Nothing typed, nothing stored: opening a cell and closing it again must not
            // push an undo entry or mark the document modified.
            let active = self.selection.get().active;
            if app
                .input_text(self.sheet.get(), active)
                .is_ok_and(|before| before == text)
            {
                self.end_edit();
                self.move_after_commit(active, direction);
                return;
            }
            let input = match display::to_input(&text) {
                Ok(input) => input,
                Err(e) => {
                    self.editor.set_position(caret_at(&text, e.at));
                    self.notice(Notice::BadFormula(e.message, e.at));
                    return;
                }
            };

            // `RecalcMode::Document` is what makes a GUI feel live: the ripple lands in the
            // same undo entry. It is skipped rather than refused when it would spoil a
            // cached value, and the notice is how that gets said out loud.
            match app.enter(self.sheet.get(), active, &input, RecalcMode::Document) {
                Ok(outcome) => {
                    if let Some(recalc) = outcome.recalc.filter(|r| r.spoiled > 0) {
                        self.notice(Notice::RecalcSkipped(recalc.spoiled));
                    }
                    if let Some(note) = outcome.note(app.locale().as_ref()) {
                        self.notice(Notice::Read(note));
                    }
                }
                Err(error) => {
                    self.notice(Notice::Refused(error.to_string()));
                    // What the cell's rule does not accept can be put right where it is.
                    if matches!(error, grind_sheet::Error::NotAccepted(_)) {
                        self.editor.grab_focus_without_selecting();
                        return;
                    }
                }
            }
            self.end_edit();
            self.move_after_commit(active, direction);
        }

        /// Where the cursor goes once an edit is stored. Committing moves the *cursor*,
        /// never extends a selection.
        fn move_after_commit(&self, from: Pos, direction: Option<Dir>) {
            let app = self.app.borrow().clone();
            let (Some(app), Some(dir)) = (app, direction) else {
                self.tab_origin.set(None);
                return self.set_selection(Selection::at(from));
            };
            let geom = self.geom();
            let (to, tab_origin) = grind_sheet::nav::walk(
                &app,
                self.sheet.get(),
                from,
                dir,
                self.tab_origin.get(),
                (&geom.rows, &geom.cols),
            );
            self.tab_origin.set(tab_origin);
            self.set_selection(to);
        }

        /// Throw the edit away. The document is never touched, so there is nothing to undo.
        pub fn cancel(&self) {
            self.end_edit();
            self.refresh_buffer();
            self.obj().grab_focus();
            self.obj().queue_draw();
        }

        fn end_edit(&self) {
            if let Some(completion) = self.completion.get() {
                completion.hide();
            }
            self.pending.replace(None);
            self.mode.set(Mode::Ready);
            self.editor.set_visible(false);
            self.editing_changed(false);
            self.obj().grab_focus();
        }

        fn editing_changed(&self, editing: bool) {
            for hook in self.on_editing.borrow().iter() {
                hook(editing);
            }
        }

        /// Put the active cell's editable text in the shared buffer — what the formula bar
        /// shows, and what F2 starts from.
        pub(super) fn refresh_buffer(&self) {
            let app = self.app.borrow().clone();
            let text = app
                .and_then(|app| {
                    app.input_text(self.sheet.get(), self.selection.get().active)
                        .ok()
                })
                .unwrap_or_default();
            self.buffer.set_text(text);
        }

        pub fn notice(&self, notice: Notice) {
            for hook in self.on_notice.borrow().iter() {
                hook(notice.clone());
            }
        }

        /// Put the selection on the clipboard as tab-separated rows and an HTML table, and with
        /// `cut`, empty it.
        /// What travels is each cell's `App::input_text` — the raw number, or a formula in display
        /// form — not what it displays: pasted back it reproduces the cells, and pasted elsewhere
        /// `1234.5` is a number where `1,234.50 €` is a locale guess. The codec, and its ponytail,
        /// is `grind_sheet::clip`'s.
        pub fn copy(&self, cut: bool) {
            let app = self.app.borrow().clone();
            let Some(app) = app else { return };
            let Some((start, end)) = self.clamped_selection() else {
                return;
            };
            let sheet = self.sheet.get();
            super::put(
                &self.obj().clipboard(),
                &self.rect_text(&app, start, end, App::input_text),
                &grind_sheet::clip::rect_html(&app, sheet, start, end),
            );
            if cut {
                let _ = app.clear_shown(sheet, start, end);
                self.obj().queue_draw();
            }
        }

        /// Put the selection's calculated values on the clipboard instead of their formulas
        /// — "Copy Value" (Ctrl+Shift+C), for pasting a result somewhere that should not
        /// follow the document if the source cell later changes.
        pub fn copy_value(&self) {
            let app = self.app.borrow().clone();
            let Some(app) = app else { return };
            let Some((start, end)) = self.clamped_selection() else {
                return;
            };
            super::put(
                &self.obj().clipboard(),
                &self.rect_text(&app, start, end, App::value_text),
                &grind_sheet::clip::rect_html(&app, self.sheet.get(), start, end),
            );
        }

        /// Every cell in a rectangle, tab- and newline-separated, by whatever `get` reads for
        /// one — `App::input_text` for `copy`, `App::value_text` for `copy_value`. The codec is
        /// `grind_sheet::clip`'s, shared with every other shell's clipboard.
        fn rect_text(
            &self,
            app: &App,
            start: Pos,
            end: Pos,
            get: impl Fn(&App, usize, Pos) -> grind_sheet::Result<String>,
        ) -> String {
            grind_sheet::clip::rect_text(app, self.sheet.get(), start, end, get, "\n")
        }

        /// Ctrl+D / Ctrl+R, the fill handle's keyboard twin (`grind_sheet::verbs::fill`).
        pub fn fill(&self, dir: Dir) {
            let app = self.app.borrow().clone();
            let Some(app) = app else { return };
            let (sheet, down) = (self.sheet.get(), dir == Dir::Down);
            if let Err(why) = grind_sheet::verbs::fill(&app, sheet, self.selection.get(), down) {
                self.notice(Notice::Refused(why));
            }
            self.obj().queue_draw();
        }

        /// The end of a fill-handle drag: the selection extended into the cells dragged over
        /// (`App::extend_shown`), a series where it defines one, and grown to cover them.
        fn commit_fill(&self) {
            self.filling.set(false);
            let Some((dir, line)) = self.fill_to.take() else {
                return;
            };
            let app = self.app.borrow().clone();
            let Some(app) = app else { return };
            let (start, end) = self.selection.get().rect();
            let (a, b) = nav::fill_rect(start, end, dir, line);
            let to = match dir {
                Dir::Down | Dir::Right => b,
                Dir::Up | Dir::Left => a,
            };
            let _ = app.extend_shown(self.sheet.get(), start, end, to, RecalcMode::Document);
            self.set_selection(Selection {
                anchor: a,
                active: b,
            });
            self.obj().queue_draw();
        }

        /// A double-click on the fill handle: the selection extended down as far as the filled
        /// column beside it goes (`nav::fill_down_to`), as a drag there would.
        pub fn fill_down_beside(&self) {
            let app = self.app.borrow().clone();
            let Some(app) = app else { return };
            let sheet = self.sheet.get();
            let (start, end) = self.selection.get().rect();
            let (rows, _) = app.used_extent(sheet).unwrap_or((0, 0));
            let Some(to) = nav::fill_down_to(start, end, rows, nav::occupied(&app, sheet)) else {
                return;
            };
            let _ = app.extend_shown(sheet, start, end, to, RecalcMode::Document);
            self.set_selection(Selection {
                anchor: start,
                active: Pos::new(to.row, end.col),
            });
            self.obj().queue_draw();
        }

        /// Read the clipboard and fill from the selection's top-left corner — asynchronously,
        /// since another process may own the data. Every cell goes through the typing rule in one
        /// `Action::Batch`, so a paste is one undo step.
        /// [`super::Grid::paste_operation`]: the clipboard read as [`Self::paste`] reads
        /// it, then combined with the cells under it, a whole row or column cut to the part in
        /// use.
        pub fn paste_operation(&self, operation: grind_sheet::clip::Operation) {
            let clipboard = self.obj().clipboard();
            let grid = self.obj().downgrade();
            glib::spawn_future_local(async move {
                let Some(rows) = super::pasted_rows(&clipboard).await else {
                    return;
                };
                let Some(grid) = grid.upgrade() else { return };
                let imp = grid.imp();
                let app = imp.app.borrow().clone();
                let Some(app) = app else { return };
                let sheet = imp.sheet.get();
                let used = app.used_extent(sheet).unwrap_or((0, 0));
                let (start, end) = nav::target(imp.selection.get(), used);
                match app.paste_operation_shown(
                    sheet,
                    start,
                    end,
                    &rows,
                    operation,
                    RecalcMode::Document,
                ) {
                    Ok(outcome) => {
                        if let Some(recalc) = outcome.recalc.filter(|r| r.spoiled > 0) {
                            imp.notice(Notice::RecalcSkipped(recalc.spoiled));
                        }
                    }
                    Err(e) => imp.notice(Notice::Refused(e.to_string())),
                }
                grid.queue_draw();
            });
        }

        pub fn paste(&self, transpose: bool) {
            let (start, _) = self.selection.get().rect();
            let clipboard = self.obj().clipboard();
            let grid = self.obj().downgrade();
            glib::spawn_future_local(async move {
                let Some(mut rows) = super::pasted_rows(&clipboard).await else {
                    return;
                };
                let Some(grid) = grid.upgrade() else { return };
                if transpose {
                    rows = grind_sheet::clip::transpose(&rows);
                }
                let imp = grid.imp();
                let app = imp.app.borrow().clone();
                let Some(app) = app else { return };
                match app.paste_shown(imp.sheet.get(), start, &rows, RecalcMode::Document) {
                    Ok((outcome, last)) => {
                        if let Some(recalc) = outcome.recalc.filter(|r| r.spoiled > 0) {
                            imp.notice(Notice::RecalcSkipped(recalc.spoiled));
                        }
                        if let Some(note) = outcome.note(app.locale().as_ref()) {
                            imp.notice(Notice::Read(note));
                        }
                        // Select what landed, which is what makes a paste visible
                        // and a second paste elsewhere obvious.
                        imp.set_selection(Selection {
                            anchor: start,
                            active: last,
                        });
                    }
                    Err(error) => imp.notice(Notice::BadFormula(error.to_string(), 0)),
                }
                grid.queue_draw();
            });
        }

        /// The selection, cut down to the cells that exist. A whole-column selection is
        /// 1048576 rows and every one of the operations here would otherwise be asked to
        /// walk them.
        fn clamped_selection(&self) -> Option<(Pos, Pos)> {
            let (start, end) = self.selection.get().rect();
            let (rows, cols) = self.used_extent();
            let end = Pos::new(
                end.row.min(rows.saturating_sub(1)),
                end.col.min(cols.saturating_sub(1)),
            );
            (rows > 0 && cols > 0 && end.row >= start.row && end.col >= start.col)
                .then_some((start, end))
        }

        /// Empty the selection — Delete, and one undo step whatever its size.
        pub fn clear(&self) {
            let app = self.app.borrow().clone();
            let (Some(app), Some((start, end))) = (app, self.clamped_selection()) else {
                return;
            };
            let _ = app.clear_shown(self.sheet.get(), start, end);
            self.obj().queue_draw();
        }

        /// The current size of the track a boundary belongs to, or `None` if this is not a
        /// boundary at all — which is also how `press` tells a resize from a selection.
        fn track_size_of(&self, hit: Hit) -> Option<f64> {
            let geom = self.geom();
            match hit {
                Hit::ColEdge(col) => Some(geom.cols.size_of(col)),
                Hit::RowEdge(row) => Some(geom.rows.size_of(row)),
                _ => None,
            }
        }

        /// The end of a resize drag: the pixels become an ODF length and one undo entry.
        fn commit_resize(&self) {
            let Some(resize) = self.resize.take() else {
                return;
            };
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let sheet = self.sheet.get();
            // The drag happened on screen, so the zoom comes back out before the pixels
            // become a physical length.
            let length = Some(style::mm_length(
                resize.size / self.zoom.get() / self.metrics.get().px_per_mm,
            ));
            let result = match resize.track {
                Hit::ColEdge(col) => app.set_col_width(sheet, col..col + 1, length),
                Hit::RowEdge(row) => app.set_row_height(sheet, row..row + 1, length),
                _ => return,
            };
            if let Err(error) = result {
                self.notice(Notice::Refused(error.to_string()));
            }
            self.obj().queue_draw();
        }

        /// A chart's `svg:x`/`svg:y`/`svg:width`/`svg:height` as on-screen pixels in widget space
        /// — `None` for a length that will not parse, a chart simply not drawn.
        fn chart_widget_rect(&self, geom: &GridGeom, chart: &grind_sheet::Chart) -> Option<Rect> {
            let zoom = self.zoom.get();
            let px = |length: &str| {
                Some(style::length_mm(length)? * self.metrics.get().px_per_mm * zoom)
            };
            Some(geom.chart_rect(
                px(&chart.x)?,
                px(&chart.y)?,
                px(&chart.width)?,
                px(&chart.height)?,
            ))
        }

        /// What a point hits among this sheet's charts (`grind_core::Frame::hit`): a selected chart's
        /// handle, which reaches outside its frame, before any body, and the last chart in
        /// `table:shapes` order before an earlier one, since it is drawn on top.
        fn chart_hit(&self, x: f64, y: f64) -> Option<(usize, Grip, Rect)> {
            let app = self.app.borrow().clone()?;
            let charts = app.charts(self.sheet.get()).ok()?;
            let geom = self.geom();
            let rects: Vec<Option<Rect>> = charts
                .iter()
                .map(|chart| self.chart_widget_rect(&geom, chart))
                .collect();
            let frames: Vec<Option<grind_core::Frame>> =
                rects.iter().map(|r| r.map(frame_of)).collect();
            let (index, grip) = grind_core::Frame::hit(
                &frames,
                self.selected_chart.get(),
                x,
                y,
                grind_core::Frame::HANDLE,
                grind_core::Frame::HANDLE_SLOP,
            )?;
            Some((index, grip, rects[index]?))
        }

        /// The selected chart, if it still exists — an index left over from a chart deleted or
        /// undone away is let go of rather than pointing at the next one.
        pub fn selected_chart_now(&self) -> Option<usize> {
            let index = self.selected_chart.get()?;
            let count = self
                .app
                .borrow()
                .as_ref()
                .and_then(|app| app.charts(self.sheet.get()).ok())
                .map_or(0, |charts| charts.len());
            if index >= count {
                self.selected_chart.set(None);
                return None;
            }
            Some(index)
        }

        /// Select a chart, or (with `None`) give the keyboard back to the cells.
        pub fn select_chart(&self, index: Option<usize>) {
            if self.selected_chart.replace(index) != index {
                self.obj().queue_draw();
                self.tell_selection();
            }
        }

        /// The selection hooks hear the selection again: a chart taken or let go of changes what
        /// is selected without moving the cells.
        fn tell_selection(&self) {
            let selection = self.selection.get();
            for hook in self.on_selection.borrow().iter() {
                hook(selection);
            }
        }

        /// A key while a chart is selected (`chart_frame::Key`): Delete and Backspace delete
        /// it, Escape lets go of it, the arrows nudge it (Shift for a large step), Return edits
        /// it. Any other key lets go of it and means what it always means.
        fn chart_key(&self, keyval: gtk::gdk::Key, mods: Mods) -> Option<glib::Propagation> {
            let index = self.selected_chart_now()?;
            use gtk::gdk::Key as K;
            let key = match keyval {
                K::Delete | K::KP_Delete | K::BackSpace => chart_frame::Key::Delete,
                K::Escape => chart_frame::Key::Deselect,
                K::Left => chart_frame::nudge(-1, 0, mods.shift),
                K::Right => chart_frame::nudge(1, 0, mods.shift),
                K::Up => chart_frame::nudge(0, -1, mods.shift),
                K::Down => chart_frame::nudge(0, 1, mods.shift),
                K::Return | K::KP_Enter => {
                    self.notice(Notice::EditChart(index));
                    return Some(glib::Propagation::Stop);
                }
                _ => {
                    self.select_chart(None);
                    return None;
                }
            };
            match key {
                chart_frame::Key::Delete => {
                    self.select_chart(None);
                    self.notice(Notice::DeleteChart(index));
                }
                chart_frame::Key::Deselect => self.select_chart(None),
                chart_frame::Key::Nudge(dx, dy) => {
                    let app = self.app.borrow().clone()?;
                    let chart = app.charts(self.sheet.get()).ok()?.get(index)?.clone();
                    let rect = self.chart_widget_rect(&self.geom(), &chart)?;
                    let zoom = self.zoom.get();
                    let moved = Rect {
                        x: rect.x + dx * zoom,
                        y: rect.y + dy * zoom,
                        ..rect
                    };
                    self.write_chart_rect(index, moved);
                }
            }
            Some(glib::Propagation::Stop)
        }

        /// Every chart on this sheet, read fresh and thrown away again like everything else
        /// this widget paints (doc/plan.md rule 1) — a sheet has a handful of charts at most,
        /// so re-resolving each one's live data every frame costs nothing worth caching.
        fn draw_charts(&self, f: &Frame) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let sheet = self.sheet.get();
            let Ok(charts) = app.charts(sheet) else {
                return;
            };
            let dragging = self.chart_drag.get().map(ChartDrag::index);
            let selected = self.selected_chart_now();
            for (index, chart) in charts.iter().enumerate() {
                let at = match (dragging, self.chart_drag_rect.get()) {
                    (Some(i), Some(at)) if i == index => at,
                    _ => match self.chart_widget_rect(&f.geom, chart) {
                        Some(at) => at,
                        None => continue,
                    },
                };
                if at.x + at.w < f.geom.header_w
                    || at.y + at.h < f.geom.header_h
                    || at.x > f.width
                    || at.y > f.height
                {
                    continue;
                }
                let Ok(data) = app.chart_data(sheet, index) else {
                    continue;
                };
                crate::chart::draw(&*self.obj(), f.snapshot, at, chart, &data, &f.palette);
                // Selected or being dragged: an accent outline and all eight handles. Under the
                // pointer and not selected: a faint outline, so it reads as something to pick up.
                if dragging == Some(index) || selected == Some(index) {
                    outline(f.snapshot, at, f.palette.accent, 2.0);
                    for (_, square) in
                        grind_core::Frame::handles(&frame_of(at), grind_core::Frame::HANDLE)
                    {
                        let square = rect(square.x, square.y, square.w, square.h);
                        f.snapshot.append_color(&f.palette.background, &square);
                        f.snapshot.append_border(
                            &gsk::RoundedRect::from_rect(square, 1.5),
                            &[1.5; 4],
                            &[f.palette.accent; 4],
                        );
                    }
                } else if self.hovered_chart.get() == Some(index) {
                    outline(f.snapshot, at, f.palette.accent, 1.0);
                }
            }
        }

        /// The end of a chart drag: the widget-space rect becomes ODF lengths in one
        /// `App::reshape_chart`. A press that never moved selected the chart; a second such click
        /// on a selected chart's body opens the colour popover for the mark under it.
        fn commit_chart_drag(&self, offset_x: f64, offset_y: f64) {
            let Some(drag) = self.chart_drag.take() else {
                return;
            };
            let Some(rect) = self.chart_drag_rect.take() else {
                return;
            };
            if grind_core::Frame::is_click(offset_x, offset_y, grind_core::Frame::CLICK_SLOP) {
                self.obj().queue_draw();
                if drag.was_selected && drag.grip == Grip::Body {
                    self.open_chart_color_popover(drag.index, drag.from_x, drag.from_y);
                }
                return;
            }
            self.write_chart_rect(drag.index, rect);
        }

        /// A chart's frame in widget space written back as ODF lengths, kept on the sheet —
        /// one `App::reshape_chart`, one undo step.
        fn write_chart_rect(&self, index: usize, rect: Rect) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let geom = self.geom();
            let zoom = self.zoom.get();
            let to_mm = |px: f64| px / zoom / self.metrics.get().px_per_mm;
            let on_sheet = chart_frame::kept_on_sheet(grind_core::Frame::new(
                to_mm(rect.x - geom.header_w + geom.scroll_x),
                to_mm(rect.y - geom.header_h + geom.scroll_y),
                to_mm(rect.w),
                to_mm(rect.h),
            ));
            let x = style::mm_length(on_sheet.x);
            let y = style::mm_length(on_sheet.y);
            let width = style::mm_length(on_sheet.w.max(0.1));
            let height = style::mm_length(on_sheet.h.max(0.1));
            let sheet = self.sheet.get();
            if let Err(error) = app.reshape_chart(sheet, index, &x, &y, &width, &height) {
                self.notice(Notice::Refused(error.to_string()));
            }
            self.obj().queue_draw();
        }

        /// The words for whatever chart mark is under `(x, y)`, if any — [`crate::chart::describe`]
        /// on the chart [`Self::chart_hit`] finds there.
        fn chart_tooltip(&self, x: f64, y: f64) -> Option<String> {
            let (index, _, rect) = self.chart_hit(x, y)?;
            let app = self.app.borrow().clone()?;
            let sheet = self.sheet.get();
            let chart = app.charts(sheet).ok()?.get(index)?.clone();
            let data = app.chart_data(sheet, index).ok()?;
            let palette = self.palette();
            crate::chart::describe(&*self.obj(), rect, &chart, &data, &palette, (x, y))
        }

        /// A click on a bar, a slice or a line: a palette popover at the click
        /// ([`crate::formatting::palette_grid`]) that writes the mark's colour through
        /// `App::set_chart_style`, one undo step. *Automatic* returns it to
        /// [`grind_sheet::series_color`]'s cycle.
        fn open_chart_color_popover(&self, chart_index: usize, x: f64, y: f64) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let sheet = self.sheet.get();
            let Ok(charts) = app.charts(sheet) else {
                return;
            };
            let Some(chart) = charts.get(chart_index) else {
                return;
            };
            let Some(rect) = self.chart_widget_rect(&self.geom(), chart) else {
                return;
            };
            let Ok(data) = app.chart_data(sheet, chart_index) else {
                return;
            };
            let palette = self.palette();
            let Some((series, point)) =
                crate::chart::mark_at(&*self.obj(), rect, chart, &data, &palette, (x, y))
            else {
                // A click on a chart's own background is not a click on anything — editing
                // it is a double-click or the context menu, which is what a user who did not
                // aim at a bar meant.
                return;
            };

            let shown = crate::chart::shown(chart, series, point);
            let chart = chart.clone();
            let x_axis = chart.x_axis.clone();
            let y_axis = chart.y_axis.clone();
            let series_vec = chart.series.clone();

            let popover = gtk::Popover::new();
            popover.set_parent(&*self.obj());
            popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.connect_closed(gtk::prelude::WidgetExt::unparent);

            // A colour is a series (`doc/chart-format.md`, Colour), so a click on a bar colours
            // its whole series — and the bar with it, if it had one of its own. One bar alone is
            // a deliberate exception, and a check box says so. A pie's slice is always its own.
            let only_this = gtk::CheckButton::with_label(tr!("Only this bar"));
            only_this.set_margin_start(6);
            only_this.set_margin_top(6);
            let bar = chart.kind == grind_sheet::ChartKind::Bar && point.is_some();
            only_this.set_visible(bar);
            let widget = self.obj().clone();
            let only = only_this.clone();
            let kind = chart.kind;
            let choices = crate::formatting::palette_grid(&popover, shown, move |picked| {
                let mut series_vec = series_vec.clone();
                let Some(s) = series_vec.get_mut(series) else {
                    return;
                };
                let one = match kind {
                    grind_sheet::ChartKind::Bar => point.filter(|_| only.is_active()),
                    _ => point,
                };
                if let Some(p) = one {
                    if s.point_colors.len() <= p {
                        s.point_colors.resize(p + 1, None);
                    }
                    s.point_colors[p] = picked;
                } else {
                    s.color = picked;
                    if let Some(p) = point
                        && let Some(own) = s.point_colors.get_mut(p)
                    {
                        *own = None;
                    }
                }
                if let Err(error) = app.set_chart_style(
                    sheet,
                    chart_index,
                    x_axis.clone(),
                    y_axis.clone(),
                    series_vec,
                ) {
                    widget.imp().notice(Notice::Refused(error.to_string()));
                }
                widget.queue_draw();
            });
            let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
            content.append(&only_this);
            content.append(&choices);
            popover.set_child(Some(&content));
            popover.popup();
        }

        /// Double-clicking a column boundary: wide enough for the widest thing in the column. A
        /// row needs no twin: an unsized row is already fitted ([`Grid::measure_rows`]), so
        /// double-clicking its boundary clears the explicit height.
        fn autofit(&self, col: u32) {
            self.fit(col..col + 1, 0..0);
        }

        /// Each of `cols` as wide as what it holds and each row of `rows` whose height no longer
        /// suits its text given it back (`grind_sheet::fit::plan`, measured in Pango unzoomed), as
        /// one undo step — a double-click on an edge, the palette's *Fit Column Width*, and *Fit
        /// Content to Cells*.
        pub fn fit(&self, cols: std::ops::Range<u32>, rows: std::ops::Range<u32>) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let metrics = SheetMetrics::of(&*self.obj());
            let plan = grind_sheet::fit::plan_drawn(
                &app,
                self.sheet.get(),
                (cols, rows),
                &metrics,
                self.room(),
            );
            self.apply_fit(&app, plan);
        }

        /// This window's measure, for a fit.
        pub fn room(&self) -> grind_sheet::fit::Room {
            grind_sheet::fit::Room::new(
                1.0 / self.metrics.get().px_per_mm,
                2.0 * PAD + FIT_SLACK,
                ROW_PAD,
            )
        }

        /// *Fit Row Height*: every selected row with a height of its own given it back.
        pub fn fit_rows(&self, rows: std::ops::Range<u32>) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let plan = grind_sheet::fit::Plan::rows(&app, self.sheet.get(), &rows);
            self.apply_fit(&app, plan);
        }

        fn apply_fit(&self, app: &App, plan: grind_sheet::fit::Plan) {
            if let Err(error) = app.fit(self.sheet.get(), plan) {
                self.notice(Notice::Refused(error.to_string()));
            }
            self.obj().queue_draw();
        }

        /// Every used column fitted and every row whose height no longer suits its text given it
        /// back, in one gesture and one undo step.
        pub fn autofit_all(&self) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let cols = grind_sheet::fit::all_columns(&app, self.sheet.get());
            self.fit(cols, 0..u32::MAX);
        }

        // --- the autofilter (§9.4) ---

        /// The sheet's filter, if it has one.
        pub fn filter(&self) -> Option<grind_sheet::Filter> {
            let app = self.app.borrow().clone()?;
            app.filter(self.sheet.get()).ok().flatten()
        }

        /// The dropdown button in one cell, when it is a filtered range's heading over a column
        /// the filter judges on — a button over a column it cannot act on would do nothing.
        fn filter_button_at(
            geom: &GridGeom,
            filter: &grind_sheet::Filter,
            row: u32,
            col: u32,
        ) -> Option<(u32, Rect)> {
            if row != filter.start.row || col < filter.start.col || col > filter.end.col {
                return None;
            }
            Some((col - filter.start.col, geom.filter_button(row, col)?))
        }

        /// The filter button a point is actually on, if any — what both the press and the
        /// cursor ask, so a button that looks clickable is one and vice versa.
        pub fn filter_button_under(
            &self,
            geom: &GridGeom,
            hit: Hit,
            x: f64,
            y: f64,
        ) -> Option<(u32, Rect)> {
            let Hit::Cell { row, col } = hit else {
                return None;
            };
            let filter = self.filter()?;
            if !filter.buttons {
                return None;
            }
            Self::filter_button_at(geom, &filter, row, col).filter(|(_, b)| b.contains(x, y))
        }

        /// Toggle a filter over the selection (`win.filter`): over a sheet that has one this
        /// clears it; otherwise the selection becomes the range, its first row the heading.
        pub fn toggle_filter(&self) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let done =
                grind_sheet::verbs::toggle_filter(&app, self.sheet.get(), self.selection.get());
            if let Err(why) = done {
                self.notice(Notice::Refused(why));
            }
            self.obj().queue_draw();
        }

        /// The cell whose list is offered and its button, while one is selected and not edited.
        fn list_button(&self) -> Option<(Pos, Rect)> {
            if self.mode.get().is_editing() {
                return None;
            }
            let app = self.app.borrow().clone()?;
            let sheet = self.sheet.get();
            let at = grind_sheet::validation::offered_at(&app, sheet, self.selection.get())?;
            let geom = self.geom();
            let cell = match app.merge_at(sheet, at).ok().flatten() {
                Some((start, end)) => geom.range_rect((start.row, start.col), (end.row, end.col)),
                None => geom.cell_rect(at.row, at.col),
            };
            Some((at, GridGeom::list_button(&cell)))
        }

        /// Offer the list of the active cell under it (`win.choose`), or the calendar where it holds
        /// a date: Enter or a click types the entry. Whether it has one.
        pub fn choose(&self) -> bool {
            let Some(app) = self.app.borrow().clone() else {
                return false;
            };
            let sheet = self.sheet.get();
            if calendar::drops(&app, sheet, self.selection.get()) == calendar::Drop::Calendar {
                self.pick_date();
                return true;
            }
            let Some((at, button)) = self.list_button() else {
                return false;
            };
            let choices = grind_sheet::validation::choices(&app, sheet, at);
            let now = app.input_text(sheet, at).unwrap_or_default();
            let list = gtk::ListBox::new();
            list.set_activate_on_single_click(true);
            for choice in &choices {
                let label = gtk::Label::builder()
                    .label(&choice.shown)
                    .xalign(0.0)
                    .margin_start(6)
                    .margin_end(6)
                    .margin_top(3)
                    .margin_bottom(3)
                    .build();
                list.append(&label);
            }
            let current = choices.iter().position(|choice| choice.input == now);
            let current = list.row_at_index(current.unwrap_or(0) as i32);
            list.select_row(current.as_ref());
            let scroller = gtk::ScrolledWindow::builder()
                .child(&list)
                .propagate_natural_height(true)
                .propagate_natural_width(true)
                .max_content_height(280)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .build();
            let popover = gtk::Popover::builder()
                .child(&scroller)
                .has_arrow(false)
                .position(gtk::PositionType::Bottom)
                .build();
            popover.set_parent(&*self.obj());
            popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
                button.x as i32,
                button.y as i32,
                button.w as i32,
                button.h as i32,
            )));
            list.connect_row_activated(glib::clone!(
                #[weak(rename_to = grid)]
                self.obj(),
                #[weak]
                popover,
                move |_, row| {
                    popover.popdown();
                    if let Some(choice) = choices.get(row.index() as usize) {
                        grid.imp().chose(sheet, at, &choice.input);
                    }
                }
            ));
            self.pop_up(&popover);
            if let Some(row) = current {
                row.grab_focus();
            }
            true
        }

        /// Show a popover at a cell; once it closes, the keyboard is the grid's again.
        fn pop_up(&self, popover: &gtk::Popover) {
            popover.connect_closed(glib::clone!(
                #[weak(rename_to = grid)]
                self.obj(),
                move |popover| {
                    grid.grab_focus();
                    // Closing is still under way, and an unparented popover cannot finish it.
                    glib::idle_add_local_once(glib::clone!(
                        #[weak]
                        popover,
                        move || popover.unparent()
                    ));
                }
            ));
            popover.popup();
        }

        /// A calendar under the active cell (`win.pick-date`): a click on a day enters it, and so
        /// does Enter once the arrows have moved to it.
        pub fn pick_date(&self) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            self.commit(None);
            if self.mode.get().is_editing() {
                return;
            }
            let (sheet, at) = (self.sheet.get(), self.selection.get().active);
            let day = Rc::new(Cell::new(calendar::opens_on(&app, sheet, at)));
            let month = gtk::Calendar::new();
            show_day(&month, day.get());
            let popover = gtk::Popover::builder()
                .child(&month)
                .has_arrow(false)
                .position(gtk::PositionType::Bottom)
                .build();
            popover.set_parent(&*self.obj());
            let cell = self.geom().cell_rect(at.row, at.col);
            popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
                cell.x as i32,
                cell.y as i32,
                cell.w as i32,
                cell.h as i32,
            )));
            let enter = Rc::new(glib::clone!(
                #[weak(rename_to = grid)]
                self.obj(),
                #[weak]
                popover,
                move |day: calendar::Day| {
                    popover.popdown();
                    grid.imp().chose(sheet, at, &day.iso());
                }
            ));
            month.connect_day_selected(glib::clone!(
                #[strong]
                day,
                move |month| {
                    let date = month.date();
                    let (y, m, d) = (date.year(), date.month(), date.day_of_month());
                    if let Some(now) = calendar::Day::new(y.into(), m.into(), d.into()) {
                        day.set(now);
                    }
                }
            ));
            // Not on `day-selected`: the heading's arrows select a day as well.
            let click = gtk::GestureClick::new();
            click.connect_released(glib::clone!(
                #[strong]
                day,
                #[strong]
                enter,
                #[weak]
                month,
                move |_, _, x, y| {
                    let under = month.pick(x, y, gtk::PickFlags::DEFAULT);
                    if under.is_some_and(|label| label.has_css_class("day-number")) {
                        enter(day.get());
                    }
                }
            ));
            month.add_controller(click);
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                month,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, mods| {
                    use calendar::Step;
                    use gtk::gdk::Key as K;
                    let year = mods.contains(gtk::gdk::ModifierType::CONTROL_MASK);
                    let months = if year { 12 } else { 1 };
                    let step = match key {
                        K::Left => Step::Days(-1),
                        K::Right => Step::Days(1),
                        K::Up => Step::Days(-7),
                        K::Down => Step::Days(7),
                        K::Page_Up => Step::Months(-months),
                        K::Page_Down => Step::Months(months),
                        K::Return | K::KP_Enter | K::space => {
                            enter(day.get());
                            return glib::Propagation::Stop;
                        }
                        _ => return glib::Propagation::Proceed,
                    };
                    show_day(&month, day.get().moved(step));
                    glib::Propagation::Stop
                }
            ));
            month.add_controller(keys);
            self.pop_up(&popover);
            month.grab_focus();
        }

        /// Today's date (`win.today`): in the active cell, or at the caret of the one being edited.
        pub fn insert_today(&self) {
            if self.mode.get().is_editing() {
                let text = self.buffer.text().to_string();
                let caret = self.caret();
                self.replace(caret..caret, &calendar::today_after(&text[..caret]));
            } else {
                let today = calendar::Day::today().iso();
                self.chose(self.sheet.get(), self.selection.get().active, &today);
            }
        }

        /// The entry picked from a list, typed into its cell.
        fn chose(&self, sheet: usize, at: Pos, input: &str) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            match app.enter(sheet, at, input, RecalcMode::Document) {
                Ok(outcome) => {
                    if let Some(recalc) = outcome.recalc.filter(|r| r.spoiled > 0) {
                        self.notice(Notice::RecalcSkipped(recalc.spoiled));
                    }
                }
                Err(error) => self.notice(Notice::Refused(error.to_string())),
            }
            self.refresh_buffer();
            self.obj().queue_draw();
        }

        /// Open the dropdown for one field, under its button.
        fn open_filter_menu(&self, field: u32, at: Rect) {
            let (Some(app), Some(menu)) = (self.app.borrow().clone(), self.filter_menu.get())
            else {
                return;
            };
            if let Ok(Some(picker)) = app.filter_list(self.sheet.get(), field) {
                menu.open(at, picker);
            }
        }

        /// The filter the dropdown made, as an undoable change.
        fn apply_filter(&self, filter: grind_sheet::Filter) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            if let Err(error) = app.set_filter(self.sheet.get(), Some(filter)) {
                self.notice(Notice::Refused(error.to_string()));
            }
            self.obj().queue_draw();
        }

        /// Double-clicking a row boundary: drop the explicit height and let the row fit
        /// itself again, which `autofit`'s doc comment explains.
        fn clear_height(&self, row: u32) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let sheet = self.sheet.get();
            if let Err(error) = app.set_row_height(sheet, row..row + 1, None) {
                self.notice(Notice::Refused(error.to_string()));
            }
            self.obj().queue_draw();
        }

        /// Clicking a hidden run's marker: show the whole run again, in one undo step.
        fn unhide_cols(&self, from: u32, to: u32) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let sheet = self.sheet.get();
            if let Err(error) = app.set_col_hidden(sheet, from..to, false) {
                self.notice(Notice::Refused(error.to_string()));
            }
            self.obj().queue_draw();
        }

        /// The row twin of [`Self::unhide_cols`].
        fn unhide_rows(&self, from: u32, to: u32) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let sheet = self.sheet.get();
            if let Err(error) = app.set_row_hidden(sheet, from..to, false) {
                self.notice(Notice::Refused(error.to_string()));
            }
            self.obj().queue_draw();
        }

        /// The menu of a column's or row's header at a point, over its track or the selected run it
        /// is in ([`super::header_selection`]). `false` when `hit` is no header.
        fn open_header_menu(&self, hit: Hit, x: f64, y: f64) -> bool {
            let Some(menu) = self.header_menu.get() else {
                return false;
            };
            if super::header_selection(self.selection.get(), hit).is_none() {
                return false;
            }
            if self.mode.get().is_editing() {
                self.commit(None);
                // What will not store stays open, where it was typed.
                if self.mode.get().is_editing() {
                    return false;
                }
            }
            let Some((cols, wanted)) = super::header_selection(self.selection.get(), hit) else {
                return false;
            };
            if wanted != self.selection.get() {
                self.set_selection(wanted);
            }
            menu.set_menu_model(Some(&super::header_menu_model(cols)));
            menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            menu.popup();
            true
        }

        /// Where the ▾ of a header is, if its track is wide enough to carry one beside its name.
        fn header_arrow(geom: &GridGeom, hit: Hit) -> Option<Rect> {
            const ARROW: f64 = 14.0;
            match hit {
                // Clear of the edge, which is taken to size the column.
                Hit::ColHeader(col) => {
                    let cell = geom.cell_rect(0, col);
                    (cell.w >= 4.0 * ARROW).then_some(Rect {
                        x: cell.x + cell.w - ARROW - 6.0,
                        y: 0.0,
                        w: ARROW,
                        h: geom.header_h,
                    })
                }
                // A number of five digits fills the band.
                Hit::RowHeader(row) => {
                    let cell = geom.cell_rect(row, 0);
                    (row < 9_999 && cell.h >= ARROW).then_some(Rect {
                        x: geom.header_w - ARROW - 2.0,
                        y: cell.y,
                        w: ARROW,
                        h: cell.h,
                    })
                }
                _ => None,
            }
        }

        /// The right-click menu over the cells, at the click. **A cell outside the selection
        /// becomes the selection first**: *Clear Contents* on a selection nobody can see any more
        /// is how a context menu destroys work.
        fn open_cell_menu(&self, pos: Pos, x: f64, y: f64) {
            let Some(menu) = self.cell_menu.get() else {
                return;
            };
            // An edit in progress is stored first, exactly as a left click elsewhere does —
            // the menu's verbs are about cells, and half-typed text is not in one yet.
            if self.mode.get().is_editing() {
                self.commit(None);
                // What will not store stays open, where it was typed.
                if self.mode.get().is_editing() {
                    return;
                }
            }
            let selection = self.selection.get();
            let wanted = selection.or_clicked(Selection::at(pos));
            if wanted != selection {
                self.set_selection(wanted);
            }
            menu.set_menu_model(Some(&self.cell_menu_for(pos)));
            menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            menu.popup();
        }

        /// The cell menu for one cell: its misspelt words' sections first, when spelling is on
        /// and it has any, then the menu every cell has.
        fn cell_menu_for(&self, pos: Pos) -> gio::Menu {
            let words = match (self.speller.borrow().is_some(), self.app.borrow().clone()) {
                (true, Some(app)) => app
                    .misspellings(Some(self.sheet.get()), Some((pos, pos)))
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            let words: Vec<grind_sheet::Misspelling> =
                words.into_iter().take(SPELLING_WORDS).collect();
            let model = gio::Menu::new();
            if let Some(app) = self.app.borrow().clone()
                && !words.is_empty()
            {
                let offers: Vec<(String, Vec<String>)> = words
                    .iter()
                    .map(|wrong| (wrong.word.clone(), app.suggest(&wrong.word)))
                    .collect();
                let spelling = super::spelling_menu_model(&offers);
                for section in 0..spelling.n_items() {
                    model.append_item(&gio::MenuItem::from_model(&spelling, section));
                }
            }
            let rest = super::cell_menu_model();
            for section in 0..rest.n_items() {
                model.append_item(&gio::MenuItem::from_model(&rest, section));
            }
            self.spell_target.replace(words);
            model
        }

        /// One of the cell menu's spelling items: `correct` with `"<index>:<suggestion>"`, or
        /// `ignore`/`add` with the index of the word they are about.
        fn spell(&self, verb: &str, target: &str) {
            let (index, with) = match verb {
                "correct" => match target.split_once(':') {
                    Some((index, with)) => (index, Some(with)),
                    None => return,
                },
                _ => (target, None),
            };
            let Some(wrong) = index
                .parse::<usize>()
                .ok()
                .and_then(|i| self.spell_target.borrow().get(i).cloned())
            else {
                return;
            };
            if let Some(with) = with {
                let Some(app) = self.app.borrow().clone() else {
                    return;
                };
                // Refused only when the cell changed under the open menu, and the cell then
                // shows what it holds.
                let _ = app.correct(wrong.sheet, wrong.pos, wrong.offset, &wrong.word, with);
            } else {
                if let Some(speller) = self.speller.borrow().as_ref() {
                    speller.accept(&wrong.word);
                }
                // Ignore All is this session's; Add to Dictionary is the person's list, so
                // the next window knows the word too (`doc/spelling.md`, decision 5).
                if verb == "add" {
                    let _ = grind_spell::personal::add(&wrong.word);
                }
                self.obj().queue_draw();
            }
        }

        /// The right-click menu over a chart, at the point it was clicked.
        fn open_chart_menu(&self, index: usize, x: f64, y: f64) {
            let Some(menu) = self.chart_menu.get() else {
                return;
            };
            self.chart_menu_target.set(Some(index));
            menu.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            menu.popup();
        }

        /// Press: a cell, or a whole column or row from its header.
        fn press(&self, x: f64, y: f64, extend: bool) {
            let hit = self.geom().hit(x, y);
            if self.mode.get().is_editing() {
                // A click *inside* the editor is a caret move, and the event reaches here
                // only because the editor is a child of this widget.
                if self.editor_rect.get().contains(x, y) {
                    return;
                }
                // A click where a reference could go points at cells instead of ending the
                // edit — `=SUM(` then clicking B2 is how most formulas get written.
                if self.pointing()
                    && let Hit::Cell { row, col } = hit
                {
                    self.drag.set(Some(hit));
                    let span = self.pending.borrow().as_ref().map(|p| p.span.clone());
                    self.set_pending(Selection::at(Pos::new(row, col)), span);
                    return;
                }
                // Clicking anywhere else stores the edit, which is what every spreadsheet
                // does and what a user who clicks the next cell means.
                self.commit(None);
                if self.mode.get().is_editing() {
                    return;
                }
            }
            // A click on a hidden run's marker unhides it outright — like a double-click on
            // a boundary, it has one unambiguous meaning of its own rather than starting a
            // selection.
            match hit {
                Hit::HiddenCols(from, to) => {
                    self.unhide_cols(from, to);
                    return;
                }
                Hit::HiddenRows(from, to) => {
                    self.unhide_rows(from, to);
                    return;
                }
                _ => {}
            }
            // A chart floats over its cells, so a press on one grabs the chart rather than
            // starting a selection — checked before the filter button and the fill handle, since a
            // chart is drawn over both.
            if let Some((index, grip, rect)) = self.chart_hit(x, y) {
                let was_selected = self.selected_chart_now() == Some(index);
                self.selected_chart.set(Some(index));
                if !was_selected {
                    self.tell_selection();
                }
                self.chart_drag.set(Some(ChartDrag {
                    index,
                    grip,
                    start: rect,
                    from_x: x,
                    from_y: y,
                    was_selected,
                }));
                self.chart_drag_rect.set(Some(rect));
                self.obj().grab_focus();
                self.obj().queue_draw();
                return;
            }
            // Anything else pressed lets go of a selected chart: the cells have the keyboard.
            self.select_chart(None);
            // A filter button beats the cell under it, for the same reason the fill handle
            // below does — and before the handle, because the two can overlap on a
            // one-cell selection sitting in the heading row.
            if let Some((field, button)) = self.filter_button_under(&self.geom(), hit, x, y) {
                self.open_filter_menu(field, button);
                return;
            }
            if (self.list_button()).is_some_and(|(_, button)| button.contains(x, y)) {
                self.choose();
                return;
            }
            // A click on a checkbox's box ticks it, and selects its cell.
            if !extend
                && let Hit::Cell { row, col } = hit
                && self
                    .checkbox_box(row, col)
                    .is_some_and(|b| b.contains(x, y))
            {
                self.set_selection(Selection::at(Pos::new(row, col)));
                self.toggle_checkbox(Pos::new(row, col));
                return;
            }
            // The fill handle beats the cell under it, for the same reason a boundary beats
            // its header: a 7px target that loses is unreachable.
            let (_, corner) = self.selection.get().rect();
            if self
                .geom()
                .fill_handle(corner.row, corner.col)
                .contains(x, y)
            {
                self.filling.set(true);
                return;
            }
            self.drag.set(Some(hit));
            // A press *on* a boundary is a resize rather than a selection — which is why
            // `Hit` distinguishes the two at all.
            if let Some(size) = self.track_size_of(hit) {
                self.resize.set(Some(Resize { track: hit, size }));
                return;
            }
            let Some(target) = Self::selection_for(hit) else {
                return;
            };
            self.set_selection(if extend {
                Selection {
                    anchor: self.selection.get().anchor,
                    active: target.active,
                }
            } else {
                target
            });
        }

        /// Drag: extend from the anchor, in whatever the press started on.
        fn extend_to(&self, x: f64, y: f64) {
            // A chart drag only ever repaints its own live rect — nothing is written to the
            // document until the pointer is released (`commit_chart_drag`), which is the
            // whole reason dragging a chart here does not feel like LibreOffice's own.
            if let Some(drag) = self.chart_drag.get() {
                let moved = grind_core::Frame::dragged(
                    &frame_of(drag.start),
                    drag.grip,
                    x - drag.from_x,
                    y - drag.from_y,
                    grind_core::Frame::MIN_SIZE * self.zoom.get(),
                    self.chart_shift.get(),
                );
                let rect = Rect {
                    x: moved.x,
                    y: moved.y,
                    w: moved.w,
                    h: moved.h,
                };
                self.chart_drag_rect.set(Some(rect));
                self.obj().queue_draw();
                return;
            }
            // A drag from the fill handle grows the *fill*, not the selection: it only
            // outlines where it is pointing until the pointer is released.
            if self.filling.get() {
                let (start, end) = self.selection.get().rect();
                if let Hit::Cell { row, col } = self.geom().hit(x, y) {
                    self.fill_to
                        .set(nav::fill_target(start, end, Pos::new(row, col)));
                    self.obj().queue_draw();
                }
                return;
            }
            let Some(start) = self.drag.get() else { return };
            // A resize drag moves the boundary itself. The track's *leading* edge does not
            // move, so measuring against it is stable however far the pointer has gone.
            if let Some(resize) = self.resize.get() {
                let geom = self.geom();
                let size = match resize.track {
                    Hit::ColEdge(col) => x - geom.cell_rect(0, col).x,
                    Hit::RowEdge(row) => y - geom.cell_rect(row, 0).y,
                    _ => return,
                };
                self.resize.set(Some(Resize {
                    size: size.max(MIN_TRACK),
                    ..resize
                }));
                self.obj().queue_draw();
                return;
            }
            let hit = self.geom().hit(x, y);
            // Dragging while pointing grows the reference, not the selection (`=SUM(` + drag
            // B2:B4). Cloned into its own binding, or the `Ref` would still be held when
            // `set_pending` borrows the same `RefCell` mutably.
            let pending = self.pending.borrow().clone();
            if let Some(pending) = pending
                && let Hit::Cell { row, col } = hit
            {
                self.set_pending(
                    Selection {
                        anchor: pending.anchor,
                        active: Pos::new(row, col),
                    },
                    Some(pending.span),
                );
                return;
            }
            // A drag that began on a column header keeps selecting columns even when the
            // pointer wanders into the cells.
            let hit = match (start, hit) {
                (Hit::ColHeader(_) | Hit::ColEdge(_), Hit::Cell { col, .. }) => Hit::ColHeader(col),
                (Hit::RowHeader(_) | Hit::RowEdge(_), Hit::Cell { row, .. }) => Hit::RowHeader(row),
                _ => hit,
            };
            let Some(target) = Self::selection_for(hit) else {
                return;
            };
            self.set_selection(Selection {
                anchor: self.selection.get().anchor,
                active: target.active,
            });
        }

        /// What clicking something selects. A header selects the whole column or row — the sheet's
        /// extent, not the used one, which is what "this column" means. The active cell is the
        /// **near** end and the anchor the far one: [`Self::set_selection`] scrolls the active
        /// cell into view, and a far active cell would fling the view sixteen thousand columns
        /// away. [`Selection::rect`] normalises either way.
        fn selection_for(hit: Hit) -> Option<Selection> {
            Some(selection_for_hit(hit))
        }

        /// The one place a selection changes: scroll it into view, repaint, and tell
        /// whoever is listening.
        pub fn set_selection(&self, selection: Selection) {
            // Wherever a single cell lands inside a merge — a click, a menu, a go-to — it
            // lands on the merge, which is to say on its top-left cell.
            let selection = match self.app.borrow().clone() {
                Some(app) => {
                    let merges = grind_sheet::nav::merges(&app, self.sheet.get());
                    grind_sheet::nav::onto_merge(selection, &merges)
                }
                None => selection,
            };
            self.selection.set(selection);
            self.refresh_buffer();
            self.scroll_into_view(selection.active);
            self.announce_active_cell(selection);
            self.obj().queue_draw();
            for hook in self.on_selection.borrow().iter() {
                hook(selection);
            }
        }

        /// The view as a screen reader explores it.
        fn scene<T>(&self, f: impl FnOnce(&Scene, &GridGeom) -> T) -> Option<T> {
            let app = self.app.borrow().clone()?;
            let geom = self.geom();
            let (width, height) = (
                f64::from(self.obj().width()),
                f64::from(self.obj().height()),
            );
            let rows = (0..geom.frozen_rows).chain(geom.visible_rows(height));
            let cols = (0..geom.frozen_cols).chain(geom.visible_cols(width));
            let view = (
                rows.filter(|&row| !geom.rows.is_hidden(row)).collect(),
                cols.filter(|&col| !geom.cols.is_hidden(col)).collect(),
            );
            let (selection, overlays) = (self.selection.get(), self.overlays.get());
            let scene = Scene::new(&app, self.sheet.get(), view, selection, overlays);
            Some(f(&scene, &geom))
        }

        /// The object for a part, made if it is new.
        fn element(&self, scene: &Scene, part: Part) -> gtk::Accessible {
            let mut explored = self.explored.borrow_mut();
            let element = explored.entry(part).or_insert_with(|| {
                let element = Element::new(&self.obj(), part);
                element.describe(scene);
                element
            });
            element.clone().upcast()
        }

        pub fn part_after(&self, part: Part) -> Option<gtk::Accessible> {
            let next = |scene: &Scene| Some(self.element(scene, scene.beside(part, 1)?));
            let next = self.scene(|scene, _| next(scene)).flatten();
            // The editor and the menus, which are widgets.
            next.or_else(|| self.parent_first_accessible_child())
        }

        pub fn selected_part(&self) -> Option<Part> {
            self.scene(|scene, _| scene.active())
        }

        /// Where a part is drawn; `None` when it is scrolled out of view.
        pub fn part_rect(&self, part: Part) -> Option<Rect> {
            self.scene(|scene, geom| {
                let seen = |row: u32, col: u32| {
                    (scene.rows.contains(&row) && scene.cols.contains(&col))
                        .then(|| geom.cell_rect(row, col))
                };
                Some(match part {
                    Part::Grid => return None,
                    Part::Column(col) => Rect {
                        y: 0.0,
                        h: geom.header_h,
                        ..seen(*scene.rows.first()?, col)?
                    },
                    Part::Row(row) => Rect {
                        x: 0.0,
                        w: geom.header_w,
                        ..seen(row, *scene.cols.first()?)?
                    },
                    Part::Cell(at) => {
                        seen(at.row, at.col)?;
                        let (rows, cols) = scene.span(at);
                        let end = (at.row + rows - 1, at.col + cols - 1);
                        geom.range_rect((at.row, at.col), end)
                    }
                })
            })
            .flatten()
        }

        /// What was asked for says what the sheet shows now, and is let go of once out of view.
        fn explore_again(&self) {
            if self.explored.borrow().is_empty() {
                return;
            }
            self.scene(|scene, _| {
                let now = (
                    scene.rows.clone(),
                    scene.cols.clone(),
                    scene.selection,
                    scene.sheet,
                );
                if self.explored_at.borrow().as_ref() == Some(&now) {
                    return;
                }
                self.explored_at.replace(Some(now));
                self.explored.borrow_mut().retain(|&part, element| {
                    let kept = match part {
                        Part::Grid => true,
                        Part::Column(col) => scene.cols.contains(&col),
                        Part::Row(row) => scene.rows.contains(&row),
                        Part::Cell(at) => {
                            scene.rows.contains(&at.row)
                                && scene.cols.contains(&at.col)
                                && scene.cell(at) == part
                        }
                    };
                    if kept {
                        element.describe(scene);
                    }
                    kept
                });
            });
        }

        /// The a11y floor (`doc/sheet-shell.md`): a custom-drawn grid has no other way to tell
        /// assistive technology the selection moved, so every move speaks.
        fn announce_active_cell(&self, selection: Selection) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            if !crate::theme::heard(&*self.obj()) {
                return;
            }
            let sheet = self.sheet.get();
            let before = self.announced_at.replace(Some((sheet, selection.active)));
            let said = grind_sheet::place::announcement(
                &app,
                sheet,
                before
                    .filter(|before| before.0 == sheet)
                    .map(|before| before.1),
                selection,
                self.overlays.get(),
            );
            self.obj()
                .announce(&said, gtk::AccessibleAnnouncementPriority::Medium);
        }

        pub fn anchor_beside(&self, start: Pos, end: Pos) -> (String, String) {
            let geom = self.geom();
            let zoom = self.zoom.get();
            let to_mm = |px: f64| px / zoom / self.metrics.get().px_per_mm;
            let x = to_mm(geom.cols.offset_of(end.col + 1)) + CHART_MARGIN_MM;
            let y = to_mm(geom.rows.offset_of(start.row));
            (style::mm_length(x), style::mm_length(y))
        }

        pub fn reveal_chart(&self, index: usize) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let Some(chart) = app
                .charts(self.sheet.get())
                .ok()
                .and_then(|charts| charts.get(index).cloned())
            else {
                return;
            };
            let geom = self.geom();
            let Some(at) = self.chart_widget_rect(&geom, &chart) else {
                return;
            };
            // Content space, where the adjustments live: the widget-space rectangle with the
            // scroll put back and the headers taken off.
            let (left, top) = (
                at.x - geom.header_w + geom.scroll_x,
                at.y - geom.header_h + geom.scroll_y,
            );
            let page_w = (f64::from(self.obj().width()) - geom.header_w).max(1.0);
            let page_h = (f64::from(self.obj().height()) - geom.header_h).max(1.0);
            let fit = |from: f64, size: f64, scroll: f64, page: f64| {
                if from < scroll {
                    from
                } else if from + size > scroll + page {
                    // As much as fits, and never the top-left corner scrolled away.
                    (from + size - page).min(from)
                } else {
                    scroll
                }
            };
            let x = fit(left, at.w, geom.scroll_x, page_w);
            let y = fit(top, at.h, geom.scroll_y, page_h);
            if (x, y) != (geom.scroll_x, geom.scroll_y) {
                self.stop_glide();
                self.scroll_to(x.max(0.0), y.max(0.0));
            }
        }

        pub fn scroll_into_view(&self, pos: Pos) {
            // Before the first allocation there is no view to scroll into, and pretending
            // otherwise leaves the document opened halfway down its first screen.
            if self.obj().width() == 0 || self.obj().height() == 0 {
                return;
            }
            let geom = self.geom();
            let zoom = self.zoom.get();
            let m = self.metrics.get();
            let page_w = (f64::from(self.obj().width()) - geom.header_w).max(1.0);
            let page_h = (f64::from(self.obj().height()) - geom.header_h).max(1.0);
            // One default track of context past the target, so a jump never lands with
            // the cursor flush against the edge and whatever comes next hidden.
            let (x, y) = geom.scroll_into_view(
                pos.row,
                pos.col,
                page_w,
                page_h,
                m.col_width * zoom,
                m.row_height * zoom,
            );
            // Never past the sheet's end; past the cells in use, `scroll_to` makes the room.
            let x = x.min((geom.cols.total() - page_w).max(0.0));
            let y = y.min((geom.rows.total() - page_h).max(0.0));
            let moved = (x - geom.scroll_x).abs().max((y - geom.scroll_y).abs());
            if moved == 0.0 {
                return;
            }
            self.stop_glide();
            // A long jump glides — Ctrl+arrow, the name box, "jump to cell" — and a short
            // one is instant. The setting is the user's word on motion, and it is final.
            let animate = self.obj().settings().is_gtk_enable_animations()
                && moved > m.row_height * zoom * GLIDE_AFTER;
            if !animate {
                self.scroll_to(x, y);
                return;
            }
            let (from_x, from_y) = (geom.scroll_x, geom.scroll_y);
            let target = libadwaita::CallbackAnimationTarget::new(glib::clone!(
                #[weak(rename_to = grid)]
                self.obj(),
                move |t| {
                    grid.imp()
                        .scroll_to(from_x + (x - from_x) * t, from_y + (y - from_y) * t);
                }
            ));
            let glide = libadwaita::TimedAnimation::new(&*self.obj(), 0.0, 1.0, GLIDE_MS, target);
            glide.set_easing(libadwaita::Easing::EaseOutCubic);
            glide.play();
            self.glide.replace(Some(glide));
        }

        /// Jump both adjustments. `upper` is grown first when the target lies past it —
        /// [`configure`] recovers the exact upper on the next allocation, and growing it
        /// here is what `configure` itself does with a value past the used extent.
        pub fn scroll_to(&self, x: f64, y: f64) {
            for (adjustment, value) in [
                (self.hadjustment.borrow(), x),
                (self.vadjustment.borrow(), y),
            ] {
                let Some(adjustment) = adjustment.as_ref() else {
                    continue;
                };
                if value + adjustment.page_size() > adjustment.upper() {
                    adjustment.set_upper(value + adjustment.page_size());
                }
                adjustment.set_value(value);
            }
        }

        /// A newer scroll or a zoom outranks a glide in flight.
        pub fn stop_glide(&self) {
            if let Some(glide) = self.glide.take() {
                glide.pause();
            }
        }

        /// Change the zoom, keeping the sheet point under `anchor` (widget coordinates)
        /// exactly there — the cell under the pointer stays under the pointer. With no
        /// anchor, the centre of the content area holds still instead.
        pub fn rezoom(&self, zoom: f64, anchor: Option<(f64, f64)>) {
            let zoom = grind_sheet::look::within_zoom(zoom);
            let old = self.zoom.get();
            if zoom == old {
                return;
            }
            self.stop_glide();
            let widget = self.obj();
            let (width, height) = (f64::from(widget.width()), f64::from(widget.height()));
            let geom = self.geom();
            let (ax, ay) = anchor.unwrap_or((
                f64::midpoint(geom.header_w, width),
                f64::midpoint(geom.header_h, height),
            ));
            // The sheet point under the anchor, in content space, at the old scale. An
            // anchor inside the header band pins the first visible track instead.
            let content_x = geom.scroll_x + (ax - geom.header_w).max(0.0);
            let content_y = geom.scroll_y + (ay - geom.header_h).max(0.0);
            self.zoom.set(zoom);
            // Row heights are measured unzoomed, so they survive; the scrollbars and the
            // editor are both sized in pixels and do not.
            if self.mode.get().is_editing() {
                self.restyle_formula();
            }
            // Every content distance scales by the factor — and so does the header band,
            // which is why the anchor's offset into the content is re-derived against the
            // *new* header size rather than reused.
            let factor = zoom / old;
            let m = self.metrics.get();
            self.scroll_to(
                (content_x * factor - (ax - m.header_w * zoom).max(0.0)).max(0.0),
                (content_y * factor - (ay - m.header_h * zoom).max(0.0)).max(0.0),
            );
            widget.queue_resize();
            widget.queue_draw();
            for hook in self.on_zoom.borrow().iter() {
                hook(zoom);
            }
        }

        /// The sheet's used extent plus how many rows a screenful is — what navigation
        /// needs to know about the document.
        fn extent(&self) -> Extent {
            let (rows, cols) = self.used_extent();
            let geom = self.geom();
            let visible = geom.visible_rows(f64::from(self.obj().height())).count() as u32;
            Extent {
                rows,
                cols,
                // A page keeps one row of context, which is what every other grid does.
                page: visible.saturating_sub(1).max(1),
            }
        }

        // --- drawing ---

        /// The selected rectangle, with the active cell left out of the wash so that it
        /// reads as the cell the cursor is in.
        fn draw_selection(f: &Frame) {
            if f.selection.is_single() {
                return;
            }
            let (start, end) = f.selection.rect();
            let top_left = f.geom.cell_rect(start.row, start.col);
            let bottom_right = f.geom.cell_rect(end.row, end.col);
            // Clamped to the widget: a whole-column selection is 20 million pixels tall,
            // which is past the point where an f32 rectangle still lands on a pixel.
            let x = top_left.x.max(f.geom.header_w);
            let y = top_left.y.max(f.geom.header_h);
            let w = (bottom_right.x + bottom_right.w).min(f.width) - x;
            let h = (bottom_right.y + bottom_right.h).min(f.height) - y;
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            f.snapshot
                .append_color(&with_alpha(f.palette.accent, 0.12), &rect(x, y, w, h));
            let active = Self::active_rect(f);
            f.snapshot.append_color(
                &f.palette.background,
                &rect(active.x, active.y, active.w, active.h),
            );
        }

        /// The wash over what an undo or a redo just changed, under the text like the selection's.
        fn draw_flash(&self, f: &Frame) {
            let Some((print, at)) = self.flash.get() else {
                return;
            };
            let Some(strength) = grind_core::color::flash(super::millis(at.elapsed())) else {
                return;
            };
            let top_left = f.geom.cell_rect(print.start.row, print.start.col);
            let bottom_right = f.geom.cell_rect(
                print.end.row.min(MAX_ROWS - 1),
                print.end.col.min(MAX_COLS - 1),
            );
            let x = top_left.x.max(f.geom.header_w);
            let y = top_left.y.max(f.geom.header_h);
            let w = (bottom_right.x + bottom_right.w).min(f.width) - x;
            let h = (bottom_right.y + bottom_right.h).min(f.height) - y;
            if w > 0.0 && h > 0.0 {
                #[expect(clippy::cast_possible_truncation, reason = "a strength in 0..=1")]
                let alpha = (0.35 * strength) as f32;
                f.snapshot
                    .append_color(&with_alpha(f.palette.accent, alpha), &rect(x, y, w, h));
            }
        }

        /// Outline what the traced cell reads, solid, and what reads it, dashed: two pixels one
        /// level away and a hairline further (`doc/view-modes.md` §4.7). A formula being edited
        /// owns the outlines while it is.
        fn draw_trace(&self, f: &Frame) {
            if self.mode.get().is_editing() {
                return;
            }
            let Some((sheet, pos, levels)) = self.trace.get() else {
                return;
            };
            let app = self.app.borrow().clone();
            let Some(app) = app else { return };
            let Ok(found) = app.dependencies(sheet, pos, levels) else {
                return;
            };
            for (area, mark) in found.marks(self.sheet.get()) {
                let (dashed, direct) = (!mark.reads, mark.direct);
                let top_left = f.geom.cell_rect(area.rows.start, area.cols.start);
                let bottom_right = f.geom.cell_rect(area.rows.end - 1, area.cols.end - 1);
                // Clamped as `draw_active` clamps a selection: a whole column is taller than an
                // f32 rectangle stays exact at.
                let x = top_left.x.max(f.geom.header_w - 1.0);
                let y = top_left.y.max(f.geom.header_h - 1.0);
                let right = (bottom_right.x + bottom_right.w).min(f.width + 1.0);
                let bottom = (bottom_right.y + bottom_right.h).min(f.height + 1.0);
                if right <= x || bottom <= y {
                    continue;
                }
                let r = Rect {
                    x,
                    y,
                    w: right - x,
                    h: bottom - y,
                };
                let thickness = if direct { 2.0 } else { 1.0 };
                if dashed {
                    dashed_outline(f.snapshot, r, f.palette.accent, thickness);
                } else {
                    outline(f.snapshot, r, f.palette.accent, thickness);
                }
            }
        }

        /// Outline the ranges the formula being edited mentions, in the colours the text
        /// is coloured with — which is the whole point: the same scanner assigns both, so
        /// a reference and its outline cannot disagree about what it covers.
        fn draw_references(&self, f: &Frame) {
            if !self.mode.get().is_editing() {
                return;
            }
            let app = self.app.borrow().clone();
            let Some(app) = app else { return };
            let text = self.buffer.text().to_string();
            let pending = self.pending.borrow().clone();
            for (range, color) in
                crate::theme::reference_colors(&text, crate::theme::is_dark(&f.palette))
            {
                let Ok(reference) = grind_sheet::a1::parse(&text[range.clone()]) else {
                    continue;
                };
                let Ok((sheet, start, end)) =
                    grind_sheet::a1::resolve_in(&app, self.sheet.get(), &reference)
                else {
                    continue;
                };
                if sheet != self.sheet.get() {
                    continue;
                }
                let top_left = f.geom.cell_rect(start.row, start.col);
                let bottom_right = f.geom.cell_rect(end.row, end.col);
                // The one being pointed at is thicker, so it is obvious which one an arrow
                // key will move.
                let thickness = match &pending {
                    Some(pending) if pending.span == range => 3.0,
                    _ => 2.0,
                };
                outline(
                    f.snapshot,
                    Rect {
                        x: top_left.x,
                        y: top_left.y,
                        w: bottom_right.x + bottom_right.w - top_left.x,
                        h: bottom_right.y + bottom_right.h - top_left.y,
                    },
                    color,
                    thickness,
                );
            }
        }

        /// The active cell's border, drawn after the text, and a hairline in the same accent round
        /// a range: a twelve per cent wash is hard to see on a filled table, and the edge says
        /// where a fill or a paste will stop.
        fn draw_active(f: &Frame) {
            if !f.selection.is_single() {
                let (start, end) = f.selection.rect();
                let top_left = f.geom.cell_rect(start.row, start.col);
                let bottom_right = f.geom.cell_rect(end.row, end.col);
                // Clamped for the reason `draw_selection` gives: a whole column is taller
                // than an f32 rectangle stays exact at.
                let x = top_left.x.max(f.geom.header_w - 1.0);
                let y = top_left.y.max(f.geom.header_h - 1.0);
                let right = (bottom_right.x + bottom_right.w).min(f.width + 1.0);
                let bottom = (bottom_right.y + bottom_right.h).min(f.height + 1.0);
                if right > x && bottom > y {
                    outline(
                        f.snapshot,
                        Rect {
                            x,
                            y,
                            w: right - x,
                            h: bottom - y,
                        },
                        f.palette.accent,
                        1.0,
                    );
                }
            }
            outline(f.snapshot, Self::active_rect(f), f.palette.accent, 2.0);
        }

        /// The active cell's rectangle — the whole merge when it is one's top-left cell.
        fn active_rect(f: &Frame) -> Rect {
            let active = f.selection.active;
            match f
                .cells
                .as_ref()
                .and_then(|cells| cells.merge_at(active.row, active.col))
            {
                Some(m) => f
                    .geom
                    .range_rect((m.anchor.row, m.anchor.col), (m.end.row, m.end.col)),
                None => f.geom.cell_rect(active.row, active.col),
            }
        }

        /// The fill handle on the selection's bottom-right corner, and the rectangle a drag from
        /// it points at. Nothing while editing: the in-cell editor is there, and a click on it
        /// means "put the caret here".
        fn draw_fill(&self, f: &Frame) {
            if self.mode.get().is_editing() {
                return;
            }
            let (start, end) = f.selection.rect();
            if let Some((dir, line)) = self.fill_to.get() {
                let (a, b) = nav::fill_rect(start, end, dir, line);
                let top_left = f.geom.cell_rect(a.row, a.col);
                let bottom_right = f.geom.cell_rect(b.row, b.col);
                outline(
                    f.snapshot,
                    Rect {
                        x: top_left.x,
                        y: top_left.y,
                        w: bottom_right.x + bottom_right.w - top_left.x,
                        h: bottom_right.y + bottom_right.h - top_left.y,
                    },
                    f.palette.accent,
                    1.0,
                );
            }
            let handle = f.geom.fill_handle(end.row, end.col);
            f.snapshot.append_color(
                &f.palette.accent,
                &rect(handle.x, handle.y, handle.w, handle.h),
            );
        }

        /// The grid lines — except through a merge, whose inside is one cell.
        fn draw_lines(f: &Frame) {
            let merges = f.cells.as_ref().map_or(&[][..], |cells| cells.merges());
            let area = |m: &grind_sheet::Merged| {
                f.geom
                    .range_rect((m.anchor.row, m.anchor.col), (m.end.row, m.end.col))
            };
            for row in f.rows.clone() {
                let y = f.geom.cell_rect(row, 0).y;
                let holes: Vec<(f64, f64)> = merges
                    .iter()
                    .filter(|m| m.anchor.row < row && row <= m.end.row)
                    .map(|m| {
                        let r = area(m);
                        (r.x + 1.0, r.x + r.w)
                    })
                    .collect();
                for (x0, x1) in crate::geom::segments(f.geom.header_w, f.width, &holes) {
                    f.snapshot
                        .append_color(&f.palette.lines, &rect(x0, y, x1 - x0, 1.0));
                }
            }
            for col in f.cols.clone() {
                let x = f.geom.cell_rect(0, col).x;
                let holes: Vec<(f64, f64)> = merges
                    .iter()
                    .filter(|m| m.anchor.col < col && col <= m.end.col)
                    .map(|m| {
                        let r = area(m);
                        (r.y + 1.0, r.y + r.h)
                    })
                    .collect();
                for (y0, y1) in crate::geom::segments(f.geom.header_h, f.height, &holes) {
                    f.snapshot
                        .append_color(&f.palette.lines, &rect(x, y0, 1.0, y1 - y0));
                }
            }
        }

        /// A cell's `fo:background-color`, and the reason it is a pass of its own: an *empty*
        /// cell can be filled too, so this cannot ride along with the text.
        fn draw_backgrounds(&self, f: &Frame) {
            let Some(cells) = &f.cells else { return };
            // **In role mode colour means role alone** (`doc/view-modes.md` §4.5), so the
            // document's fills are suppressed while it is on, and `draw_roles` marks the cells
            // that had one.
            if self.overlays.get().roles {
                return;
            }
            for row in f.rows.clone() {
                for col in f.cols.clone() {
                    // A merge is filled whole, below.
                    if cells.merge_at(row, col).is_none() {
                        let cell = || f.geom.cell_rect(row, col);
                        self.draw_ground(f, cells.style(row, col), cells.bar(row, col), cell);
                    }
                }
            }
            // A merge is one cell, filled with its top-left cell's fill.
            for m in cells.merges() {
                let area = || {
                    f.geom
                        .range_rect((m.anchor.row, m.anchor.col), (m.end.row, m.end.col))
                };
                self.draw_ground(f, m.style.as_ref(), m.bar.as_ref(), area);
            }
        }

        /// A cell's fill and its data bar over it.
        fn draw_ground(
            &self,
            f: &Frame,
            style: Option<&grind_sheet::style::CellStyle>,
            bar: Option<&grind_sheet::Bar>,
            cell: impl Fn() -> Rect,
        ) {
            // ODF's `"transparent"` is a colour that means "do not paint", and GDK parses it as
            // opaque black — which would be a very visible bug.
            let fill = (style.and_then(|s| s.background.as_deref()))
                .and_then(|fill| crate::theme::display_color(fill, &f.palette));
            let bar = bar.filter(|_| !self.formulas.get());
            if fill.is_none() && bar.is_none() {
                return;
            }
            let cell = cell();
            if let Some(color) = &fill {
                let area = rect(cell.x, cell.y, cell.w, cell.h);
                f.snapshot.append_color(color, &area);
            }
            let Some(bar) = bar else { return };
            let ink = crate::theme::ink(
                style.and_then(|s| s.color.as_deref()),
                style.and_then(|s| s.background.as_deref()),
                &f.palette,
            );
            let paint = bar.paint(
                [cell.x, cell.y, cell.w, cell.h],
                crate::theme::rgb8(fill.unwrap_or(f.palette.background)),
                crate::theme::rgb8(ink),
                f64::from(self.obj().scale_factor()),
            );
            if let Some([x, y, w, h]) = paint.bar {
                let stops = [
                    gsk::ColorStop::new(0.0, crate::theme::rgba(paint.fill.0)),
                    gsk::ColorStop::new(1.0, crate::theme::rgba(paint.fill.1)),
                ];
                let end = |x: f64| gtk::graphene::Point::new(x as f32, y as f32);
                let area = rect(x, y, w, h);
                (f.snapshot).append_linear_gradient(&area, &end(x), &end(x + w), &stops);
                let border = crate::theme::rgba(paint.border);
                for [x, y, w, h] in paint.edges() {
                    f.snapshot.append_color(&border, &rect(x, y, w, h));
                }
            }
            if let Some(([x, y, w, h], ink)) = paint.axis {
                let line = rect(x, y, w, h);
                f.snapshot.append_color(&crate::theme::rgba(ink), &line);
            }
        }

        /// The four `fo:border-*` edges, over the grid lines — `look::border_strokes`, every
        /// window's geometry, in points, so a cell goes in as points and a hairline is one pixel.
        fn draw_borders(&self, f: &Frame) {
            let Some(cells) = &f.cells else { return };
            let to_pt = 0.75 / self.zoom.get();
            let page = crate::theme::rgb8(f.palette.background);
            let dark = crate::theme::is_dark(&f.palette);
            // A merge is drawn with its top-left cell's borders round the whole of it, which
            // is the cell style LibreOffice draws a merge with.
            let merged = cells.merges().iter().filter_map(|m| {
                let area = f
                    .geom
                    .range_rect((m.anchor.row, m.anchor.col), (m.end.row, m.end.col));
                Some((m.style.as_ref()?, area))
            });
            let plain = f.rows.clone().flat_map(|row| {
                f.cols.clone().filter_map(move |col| {
                    if cells.merge_at(row, col).is_some() {
                        return None;
                    }
                    Some((cells.style(row, col)?, f.geom.cell_rect(row, col)))
                })
            });
            for (style, cell) in plain.chain(merged) {
                if style.borders.iter().all(Option::is_none) {
                    continue;
                }
                let points = (
                    cell.x * to_pt,
                    cell.y * to_pt,
                    cell.w * to_pt,
                    cell.h * to_pt,
                );
                for stroke in grind_sheet::look::border_strokes(points, style, page, dark, to_pt) {
                    let (x, y, w, h) = stroke.rect;
                    let edge = rect(x / to_pt, y / to_pt, w / to_pt, h / to_pt);
                    f.snapshot
                        .append_color(&crate::theme::rgba(stroke.color), &edge);
                }
            }
        }

        /// Draw the values, with the two overflow rules and each cell's text styling, over columns
        /// fetched with a margin either side (see [`Frame::cells`]).
        fn draw_cells(&self, f: &Frame) {
            let (geom, palette, rows) = (&f.geom, &f.palette, &f.rows);
            let Some(viewport) = &f.cells else { return };
            let fetch = viewport.cols.clone();

            // The cell being edited is drawn by the editor child, not here — otherwise its
            // stored value shows through the text being typed over it.
            let editing = self
                .mode
                .get()
                .is_editing()
                .then(|| self.selection.get().active);
            let layout = self.layout();
            // The padding is a distance on screen like everything else here, so it zooms.
            let pad = PAD * self.zoom.get();
            // Role mode puts a one-glyph marker at each cell's leading edge (§4.6), so
            // anything drawn from that edge starts after it. A right-aligned number is
            // untouched: it is at the other end.
            let roles = self.overlays.get().roles;
            let lead = if roles {
                pad + ROLE_MARK * self.zoom.get()
            } else {
                pad
            };
            for row in rows.clone() {
                for col in fetch.clone() {
                    if editing == Some(Pos::new(row, col)) {
                        continue;
                    }
                    // A merge is drawn whole, below; what its covered cells hold is not drawn.
                    if viewport.merge_at(row, col).is_some() {
                        continue;
                    }
                    let Some(value) = viewport.get(row, col) else {
                        continue;
                    };
                    if value.is_empty() {
                        continue;
                    }
                    // With formulas shown, a formula cell's own text stands in for its result.
                    let formula = self
                        .formulas
                        .get()
                        .then(|| {
                            let app = self.app.borrow().clone()?;
                            let pos = Pos::new(row, col);
                            app.formula(self.sheet.get(), pos).ok().flatten()?;
                            app.input_text(self.sheet.get(), pos).ok()
                        })
                        .flatten();
                    let text = formula
                        .as_deref()
                        .unwrap_or_else(|| viewport.text(row, col).unwrap_or_default());
                    let bar = viewport.bar(row, col).filter(|_| formula.is_none());
                    if text.is_empty() || bar.is_some_and(|bar| !bar.show_value) {
                        continue;
                    }
                    // The style decides the font and the colour, and may override where the
                    // text sits — but not the *fallbacks*, which stay the value's own rules.
                    let style = viewport.style(row, col);
                    // A formula shown in place of its result is not the text the core checked.
                    let misspelt = match formula {
                        None => viewport.misspelt(row, col),
                        Some(_) => &[],
                    };
                    layout.set_attributes(Some(&self.cell_attrs(style)));
                    // In role mode the colour says what the cell *is*, and the document's
                    // own text colour is suppressed with its fill (§4.5). The font is not:
                    // bold is structure a reader put there, not a second colour channel.
                    let role = roles.then(|| viewport.role(row, col)).flatten();
                    let color = role
                        .and_then(|role| crate::theme::role_color(role, palette))
                        .unwrap_or_else(|| {
                            crate::theme::ink(
                                style.and_then(|s| s.color.as_deref()),
                                style.and_then(|s| s.background.as_deref()),
                                palette,
                            )
                        });
                    let align = style
                        .and_then(|s| s.align.as_deref())
                        .and_then(look::by_style)
                        .unwrap_or_else(|| look::by_type(value));
                    let valign = look::valign(style);
                    // A number is never wrapped, wrapping or not: too wide, it is hashes, as
                    // LibreOffice draws it (`doc/ods-format.md` §5.2).
                    let wrapping = style.is_some_and(|s| s.wrap.as_deref() == Some("wrap"))
                        && !grind_sheet::numfmt::is_number(value);
                    // An indent (`fo:margin-left`) moves the text in from the leading edge.
                    let indent = style
                        .and_then(grind_sheet::style::CellStyle::indent_mm)
                        .map_or(0.0, |mm| {
                            mm * self.metrics.get().px_per_mm * self.zoom.get()
                        });

                    let mut cell = geom.cell_rect(row, col);
                    let mut capped = false;
                    // A filtered range's heading ends where its button begins, rather than running
                    // under it as `Budgete▾`; centred text centres in what is left.
                    if let Some(filter) = f.filter.as_ref().filter(|filter| filter.buttons)
                        && let Some((_, button)) = Self::filter_button_at(geom, filter, row, col)
                    {
                        cell.w = (button.x - cell.x).max(1.0);
                        capped = true;
                    }
                    // A wrapped cell is drawn inside its width, and its row was grown to fit
                    // (`measure_rows`) unless the document set the row a height, which still
                    // clips.
                    layout.set_width(if wrapping {
                        ((cell.w - 2.0 * pad).max(1.0) * f64::from(pango::SCALE)) as i32
                    } else {
                        -1
                    });
                    layout.set_text(text);
                    let (text_w, text_h) = layout.pixel_size();
                    let pad = if !wrapping && grind_sheet::numfmt::is_number(value) {
                        look::number_pad(f64::from(text_w), cell.w - indent, pad, MIN_PAD)
                    } else {
                        pad
                    };
                    let within = f64::from(text_w) <= cell.w - 2.0 * pad - indent;
                    let fits = wrapping || within;
                    // A heading too wide for the room its button leaves keeps its *start*:
                    // centred, it would lose a letter at each end and read as neither word. A
                    // wrapped one too, when a word in it is wider than the room.
                    let align = if capped && !within {
                        Align::Left
                    } else {
                        align
                    };
                    align_lines(&layout, wrapping, align, text_w);

                    // A number that does not fit is never truncated — a wrong magnitude read as
                    // right is worse than no reading. Decided by the value, not its alignment: as
                    // many whole hashes as the cell holds (`numfmt::overflow`).
                    if !fits && !wrapping && grind_sheet::numfmt::is_number(value) {
                        // A plain number first narrows to what fits — fewer decimals, then
                        // scientific — as LibreOffice's General format does
                        // (`Viewport::narrower`); only then is it hashes.
                        let room = cell.w - 2.0 * pad - indent;
                        let narrower = match formula {
                            None => viewport.narrower(row, col),
                            Some(_) => Vec::new(),
                        };
                        if narrower.iter().any(|shorter| {
                            layout.set_text(shorter);
                            f64::from(layout.pixel_size().0) <= room
                        }) {
                            let (w, h) = layout.pixel_size();
                            draw_text(
                                f.snapshot,
                                &layout,
                                color,
                                &cell,
                                cell,
                                w,
                                h,
                                (align, valign),
                                pad,
                            );
                            continue;
                        }
                        layout.set_text("#");
                        let hash = f64::from(layout.pixel_size().0).max(1.0);
                        layout.set_text(&grind_sheet::numfmt::overflow(cell.w - 2.0 * pad, hash));
                        let (w, h) = layout.pixel_size();
                        draw_text(
                            f.snapshot,
                            &layout,
                            color,
                            &cell,
                            cell,
                            w,
                            h,
                            (Align::Right, valign),
                            pad,
                        );
                        continue;
                    }

                    // Turned text (`style:rotation-angle`) is turned about the cell's middle and
                    // kept inside it — a rotated heading over a narrow column, the usual case.
                    if let Some(degrees) =
                        style.and_then(grind_sheet::style::CellStyle::rotation_degrees)
                    {
                        draw_turned(f.snapshot, &layout, color, &cell, text_w, text_h, degrees);
                        continue;
                    }

                    // Text keeps going until it meets something, which is the other half
                    // of the convention: rightwards from the start, leftwards from the end, and
                    // both ways from the middle, as LibreOffice draws it…
                    let mut paint = cell;
                    let blocked = |c: u32| {
                        viewport.get(row, c).is_some_and(|v| !v.is_empty())
                            || viewport.merge_at(row, c).is_some()
                    };
                    // …except past a filter button, which is a control in the way.
                    if !fits && align != Align::Right && !capped {
                        let stop = (col + 1..fetch.end)
                            .find(|c| blocked(*c))
                            .map_or(f.width + geom.scroll_x, |c| geom.cell_rect(row, c).x);
                        paint.w = (stop - cell.x).max(cell.w);
                    }
                    if !fits && align != Align::Left {
                        let start = (fetch.start..col)
                            .rev()
                            .find(|c| blocked(*c))
                            .map_or(geom.cell_rect(row, fetch.start).x, |c| {
                                let r = geom.cell_rect(row, c);
                                r.x + r.w
                            })
                            .min(cell.x);
                        paint.w += paint.x - start;
                        paint.x = start;
                    }
                    let pad = match align {
                        Align::Right => pad,
                        _ => lead + indent,
                    };
                    draw_text(
                        f.snapshot,
                        &layout,
                        color,
                        &cell,
                        paint,
                        text_w,
                        text_h,
                        (align, valign),
                        pad,
                    );
                    draw_squiggles(
                        f.snapshot,
                        &layout,
                        (&cell, paint),
                        (text_w, text_h),
                        (align, valign),
                        pad,
                        (text, misspelt),
                        palette.misspelt,
                    );
                }
            }
            self.draw_merged(f, &layout, editing, pad, lead);
            // The layout is shared and reused, so anything set for one cell has to be unset
            // or the headers inherit it.
            layout.set_attributes(None);
            layout.set_width(-1);
            layout.set_alignment(pango::Alignment::Left);
        }

        /// The box of the checkbox drawn in a cell, in widget space — `None` when there is none.
        fn checkbox_box(&self, row: u32, col: u32) -> Option<Rect> {
            let app = self.app.borrow().clone()?;
            app.checkboxes(self.sheet.get())
                .ok()?
                .iter()
                .any(|(pos, _)| *pos == Pos::new(row, col))
                .then(|| {
                    let zoom = self.zoom.get();
                    crate::geom::checkbox_rect(
                        self.geom().cell_rect(row, col),
                        CHECKBOX * zoom,
                        PAD * zoom,
                    )
                })
        }

        /// Tick or untick a checkbox — its linked cell's value, one undo step
        /// (`App::toggle_checkbox`).
        fn toggle_checkbox(&self, pos: Pos) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let _ = app.toggle_checkbox(self.sheet.get(), pos);
        }

        /// Every checkbox in view: a box in the theme's ink, filled with the accent and ticked
        /// when its linked cell says so.
        fn draw_checkboxes(&self, f: &Frame) {
            let Some(viewport) = &f.cells else { return };
            let zoom = self.zoom.get();
            let layout = self.layout();
            for &(pos, ticked) in viewport.checkboxes() {
                let cell = f.geom.cell_rect(pos.row, pos.col);
                let b = crate::geom::checkbox_rect(cell, CHECKBOX * zoom, PAD * zoom);
                if b.w < 4.0 {
                    continue;
                }
                let r = rect(b.x, b.y, b.w, b.h);
                if ticked {
                    f.snapshot.append_color(&f.palette.accent, &r);
                    layout.set_attributes(self.chrome(None, 0.9).as_ref());
                    layout.set_text("\u{2713}");
                    let (w, h) = layout.pixel_size();
                    f.snapshot.save();
                    f.snapshot.translate(&graphene::Point::new(
                        (b.x + (b.w - f64::from(w)) / 2.0) as f32,
                        (b.y + (b.h - f64::from(h)) / 2.0) as f32,
                    ));
                    f.snapshot.append_layout(&layout, &f.palette.background);
                    f.snapshot.restore();
                } else {
                    f.snapshot.append_color(&f.palette.background, &r);
                }
                outline(f.snapshot, b, f.palette.foreground, 1.0);
            }
            layout.set_attributes(None);
        }

        /// Each merge's text, laid out across the whole merge — its top-left cell's text and
        /// look, whether or not that cell is in view. Nothing spills out of a merge and
        /// nothing spills into one: it is a cell, as wide as it is.
        fn draw_merged(
            &self,
            f: &Frame,
            layout: &pango::Layout,
            editing: Option<Pos>,
            pad: f64,
            lead: f64,
        ) {
            let Some(viewport) = &f.cells else { return };
            for m in viewport.merges() {
                if editing == Some(m.anchor) {
                    continue;
                }
                let formula = self
                    .formulas
                    .get()
                    .then(|| {
                        let app = self.app.borrow().clone()?;
                        app.formula(self.sheet.get(), m.anchor).ok().flatten()?;
                        app.input_text(self.sheet.get(), m.anchor).ok()
                    })
                    .flatten();
                let text = formula.as_deref().unwrap_or(&m.text);
                let bar = m.bar.as_ref().filter(|_| formula.is_none());
                if text.is_empty() || bar.is_some_and(|bar| !bar.show_value) {
                    continue;
                }
                let style = m.style.as_ref();
                let misspelt = match formula {
                    None => viewport.misspelt(m.anchor.row, m.anchor.col),
                    Some(_) => &[],
                };
                layout.set_attributes(Some(&self.cell_attrs(style)));
                let role = self
                    .overlays
                    .get()
                    .roles
                    .then(|| viewport.role(m.anchor.row, m.anchor.col))
                    .flatten();
                let color = role
                    .and_then(|role| crate::theme::role_color(role, &f.palette))
                    .unwrap_or_else(|| {
                        crate::theme::ink(
                            style.and_then(|s| s.color.as_deref()),
                            style.and_then(|s| s.background.as_deref()),
                            &f.palette,
                        )
                    });
                let align = style
                    .and_then(|s| s.align.as_deref())
                    .and_then(look::by_style)
                    .unwrap_or_else(|| look::by_type(&m.value));
                let valign = look::valign(style);
                let wrapping = style.is_some_and(|s| s.wrap.as_deref() == Some("wrap"));
                let cell = f
                    .geom
                    .range_rect((m.anchor.row, m.anchor.col), (m.end.row, m.end.col));
                layout.set_width(if wrapping {
                    ((cell.w - 2.0 * pad).max(1.0) * f64::from(pango::SCALE)) as i32
                } else {
                    -1
                });
                layout.set_text(text);
                let (mut w, mut h) = layout.pixel_size();
                let fits = wrapping || f64::from(w) <= cell.w - 2.0 * pad;
                let mut align = align;
                // The same rule as any cell: a number that does not fit is never cut.
                if !fits && !wrapping && grind_sheet::numfmt::is_number(&m.value) {
                    layout.set_text("#");
                    let hash = f64::from(layout.pixel_size().0).max(1.0);
                    layout.set_text(&grind_sheet::numfmt::overflow(cell.w - 2.0 * pad, hash));
                    (w, h) = layout.pixel_size();
                    align = Align::Right;
                }
                align_lines(layout, wrapping, align, w);
                let pad = match align {
                    Align::Right => pad,
                    _ => lead,
                };
                draw_text(
                    f.snapshot,
                    layout,
                    color,
                    &cell,
                    cell,
                    w,
                    h,
                    (align, valign),
                    pad,
                );
                draw_squiggles(
                    f.snapshot,
                    layout,
                    (&cell, cell),
                    (w, h),
                    (align, valign),
                    pad,
                    (text, misspelt),
                    f.palette.misspelt,
                );
            }
        }

        /// `doc/view-modes.md` Part II in the grid: what every cell *is*, in more than colour. The
        /// colour is `draw_cells`' (a role is the text's colour, §4.5); a second channel is not
        /// optional (§4.6), or the mode excludes people.
        ///
        /// * **A one-glyph marker** at each cell's leading edge, in the role's colour but readable
        ///   without it; `draw_cells` leaves room for it.
        /// * **A corner triangle** for a role that is also a diagnostic — an error, a stale value,
        ///   an unnamed constant (§4.3): roles get colour, problems get a mark.
        /// * **A mark for suppressed styling**, bottom-left, on a cell whose own fill or ink the
        ///   mode hides.
        fn draw_roles(&self, f: &Frame) {
            if !self.overlays.get().roles {
                return;
            }
            let Some(viewport) = &f.cells else { return };
            let (geom, palette) = (&f.geom, &f.palette);
            let zoom = self.zoom.get();
            let layout = self.layout();
            layout.set_attributes(self.chrome(None, 0.7).as_ref());
            let muted = crate::theme::with_alpha(palette.foreground, 0.4);
            for row in f.rows.clone() {
                for col in f.cols.clone() {
                    let Some(role) = viewport.role(row, col) else {
                        continue;
                    };
                    let Some(color) = crate::theme::role_color(role, palette) else {
                        continue; // an empty cell is the one role drawn as nothing at all.
                    };
                    let cell = geom.cell_rect(row, col);
                    if cell.w <= 0.0 || cell.h <= 0.0 {
                        continue;
                    }
                    layout.set_text(role.marker());
                    let (glyph_w, glyph_h) = layout.pixel_size();
                    f.snapshot.push_clip(&rect(cell.x, cell.y, cell.w, cell.h));
                    f.snapshot.save();
                    f.snapshot.translate(&graphene::Point::new(
                        (cell.x + (ROLE_MARK * zoom - f64::from(glyph_w)).max(0.0) / 2.0) as f32,
                        (cell.y + (cell.h - f64::from(glyph_h)) / 2.0) as f32,
                    ));
                    f.snapshot.append_layout(&layout, &color);
                    f.snapshot.restore();
                    f.snapshot.pop();

                    if role.is_diagnostic() {
                        corner(f.snapshot, cell, color, (5.0 * zoom).min(cell.h / 2.0));
                    }
                    // Suppressed styling: a hairline along the bottom edge, so a reader can
                    // see that this cell looks different outside the mode.
                    let styled = viewport
                        .style(row, col)
                        .is_some_and(|s| s.background.is_some() || s.color.is_some());
                    if styled {
                        f.snapshot.append_color(
                            &muted,
                            &rect(cell.x, cell.y + cell.h - 1.0, cell.w, 1.0),
                        );
                    }
                }
            }
            layout.set_attributes(None);
        }

        /// A triangle in the top-left corner of each cell `grind lint` finds something wrong with,
        /// coloured by the worst finding; the role triangle has the other corner.
        fn draw_findings(&self, f: &Frame) {
            if !self.overlays.get().findings {
                return;
            }
            let Some(viewport) = &f.cells else { return };
            let size = 6.0 * self.zoom.get();
            for row in f.rows.clone() {
                for col in f.cols.clone() {
                    let Some(worst) = viewport.findings(row, col).first() else {
                        continue;
                    };
                    let cell = f.geom.cell_rect(row, col);
                    if cell.w <= 0.0 || cell.h <= 0.0 {
                        continue;
                    }
                    let hue = grind_sheet::view::finding_hue(worst.severity);
                    let Some(color) = crate::theme::hue_color(hue, &f.palette) else {
                        continue;
                    };
                    leading_corner(f.snapshot, cell, color, size.min(cell.h / 2.0));
                }
            }
        }

        /// A triangle in the top-right corner of each cell with a comment
        /// (`Viewport::comment_marks`).
        fn draw_comments(&self, f: &Frame) {
            let Some(viewport) = &f.cells else { return };
            let Some(color) = crate::theme::hue_color(grind_sheet::view::COMMENT_HUE, &f.palette)
            else {
                return;
            };
            let size = 6.0 * self.zoom.get();
            for (pos, merge) in viewport.comment_marks() {
                let end = merge.map_or(pos, |m| m.end);
                let cell = f.geom.range_rect((pos.row, pos.col), (end.row, end.col));
                if cell.w > 0.0 && cell.h > 0.0 {
                    corner(f.snapshot, cell, color, size.min(cell.h / 2.0));
                }
            }
        }

        /// The comment on the cell under `(x, y)`, where its links go, then what `grind lint` finds
        /// wrong with it, one finding a line, while the findings are marked.
        fn cell_tooltip(&self, x: f64, y: f64) -> Option<String> {
            let findings = self.overlays.get().findings;
            let crate::geom::Hit::Cell { row, col } = self.geom().hit(x, y) else {
                return None;
            };
            let app = self.app.borrow().clone()?;
            let viewport = app
                .get_viewport_with(
                    self.sheet.get(),
                    row..row + 1,
                    col..col + 1,
                    grind_sheet::view::Overlays {
                        findings,
                        ..Default::default()
                    },
                )
                .ok()?;
            let at = viewport
                .merge_at(row, col)
                .map_or(Pos::new(row, col), |m| m.anchor);
            let found = viewport.findings(row, col).iter();
            let lines: Vec<String> = viewport
                .comment(at.row, at.col)
                .map(grind_sheet::Comment::said)
                .into_iter()
                .chain(
                    viewport
                        .links(at.row, at.col)
                        .iter()
                        .map(grind_sheet::Hyperlink::line),
                )
                .chain(found.map(|f| format!("{} [{}]", f.message, f.rule)))
                .collect();
            (!lines.is_empty()).then(|| lines.join("\n"))
        }

        /// `doc/view-modes.md` Part I in the grid: a named expression drawn inside the cell it is
        /// bound to, so a model needs no label cell beside every constant. A reading that writes
        /// nothing. Three rules from §3.2: the hint sits at the end opposite the value, the value
        /// never yields ([`crate::geom::hint_rect`] elides then drops), and a range's hint is
        /// drawn once at its first visible cell with the rectangle outlined.
        fn draw_hints(&self, f: &Frame) {
            if !self.overlays.get().names {
                return;
            }
            let Some(viewport) = &f.cells else { return };
            if viewport.names().is_empty() {
                return;
            }
            let (geom, palette) = (&f.geom, &f.palette);
            let muted = crate::theme::with_alpha(palette.foreground, 0.55);
            let layout = self.layout();
            let pad = PAD * self.zoom.get();
            for anchor in viewport.names() {
                // A range says how far it reaches by being outlined; a single cell needs no
                // outline, since the hint is already inside the only cell it means.
                if anchor.is_range() {
                    let first = geom.cell_rect(anchor.rows.start, anchor.cols.start);
                    let last = geom.cell_rect(anchor.rows.end - 1, anchor.cols.end - 1);
                    outline(
                        f.snapshot,
                        Rect {
                            x: first.x,
                            y: first.y,
                            w: last.x + last.w - first.x,
                            h: last.y + last.h - first.y,
                        },
                        muted,
                        1.0,
                    );
                }
                let Some((row, col)) = geom.hint_cell(
                    (anchor.rows.clone(), anchor.cols.clone()),
                    (f.rows.clone(), f.cols.clone()),
                ) else {
                    continue;
                };
                // With role mode on as well, the leading edge is already spoken for by the
                // role marker, so the hint gets the cell minus that — the same rule the
                // value is drawn under, applied to the other thing sharing the cell.
                let mut cell = geom.cell_rect(row, col);
                if self.overlays.get().roles {
                    let lead = ROLE_MARK * self.zoom.get();
                    cell.x += lead;
                    cell.w -= lead;
                }
                // What the value takes is measured rather than guessed, because that is the
                // whole of "the value never yields".
                let value = viewport.get(row, col);
                let text = viewport.text(row, col).unwrap_or_default();
                layout.set_width(-1);
                layout.set_text(text);
                let value_w = f64::from(layout.pixel_size().0);
                let style = viewport.style(row, col);
                let align = style
                    .and_then(|s| s.align.as_deref())
                    .and_then(look::by_style)
                    .or_else(|| value.map(look::by_type))
                    .unwrap_or(Align::Right);
                layout.set_text(&anchor.name);
                let (hint_w, hint_h) = layout.pixel_size();
                let Some(at) = crate::geom::hint_rect(
                    cell,
                    value_w,
                    f64::from(hint_w),
                    align == Align::Right,
                    pad,
                ) else {
                    continue;
                };
                // Elided into whatever room it got — Pango's ellipsis rather than a second
                // opinion about where a word can be cut.
                layout.set_ellipsize(pango::EllipsizeMode::End);
                layout.set_width((at.w * f64::from(pango::SCALE)) as i32);
                f.snapshot.push_clip(&rect(at.x, at.y, at.w, at.h));
                f.snapshot.save();
                f.snapshot.translate(&graphene::Point::new(
                    at.x as f32,
                    (cell.y + (cell.h - f64::from(hint_h)) / 2.0) as f32,
                ));
                f.snapshot.append_layout(&layout, &muted);
                f.snapshot.restore();
                f.snapshot.pop();
            }
            layout.set_ellipsize(pango::EllipsizeMode::None);
            layout.set_width(-1);
        }

        fn draw_headers(&self, f: &Frame) {
            let (snapshot, geom, palette) = (f.snapshot, &f.geom, &f.palette);
            let (width, height, rows, cols) = (f.width, f.height, &f.rows, &f.cols);
            let layout = self.layout();
            // A selected track's label is bold and accented on top of its wash — where the
            // selection is, readable from the edges of the screen without looking for it.
            let plain = self.chrome(None, 1.0);
            let bold = self.chrome(
                Some({
                    let list = pango::AttrList::new();
                    list.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
                    list
                }),
                1.0,
            );
            // This pane's stretch of each band, so the panes' headers sit side by side.
            let pane = f.clip;
            let columns = rect(pane.x, 0.0, pane.w, geom.header_h);
            let rows_band = rect(0.0, pane.y, geom.header_w, pane.h);
            snapshot.append_color(
                &palette.header,
                &rect(0.0, 0.0, geom.header_w, geom.header_h),
            );
            snapshot.append_color(&palette.header, &columns);
            snapshot.append_color(&palette.header, &rows_band);

            let (start, end) = f.selection.rect();
            let wash = with_alpha(palette.accent, 0.30);

            snapshot.push_clip(&columns);
            for col in cols.clone() {
                let cell = geom.cell_rect(0, col);
                let head = Rect {
                    y: 0.0,
                    h: geom.header_h,
                    ..cell
                };
                // Which column am I in — the question a header answers, and the reason the
                // selection reaches up here at all.
                let selected = (start.col..=end.col).contains(&col);
                if selected {
                    snapshot.append_color(&wash, &rect(head.x, head.y, head.w, head.h));
                }
                layout.set_attributes(if selected { &bold } else { &plain }.as_ref());
                layout.set_text(&grind_sheet::formula::lex::column_name(col));
                let (w, h) = layout.pixel_size();
                draw_text(
                    snapshot,
                    &layout,
                    if selected {
                        palette.accent
                    } else {
                        palette.header_text
                    },
                    &head,
                    head,
                    w,
                    h,
                    (Align::Center, VAlign::Middle),
                    PAD,
                );
                self.draw_header_arrow(f, &layout, Hit::ColHeader(col));
            }
            snapshot.pop();

            snapshot.push_clip(&rows_band);
            for row in rows.clone() {
                let cell = geom.cell_rect(row, 0);
                let head = Rect {
                    x: 0.0,
                    w: geom.header_w,
                    ..cell
                };
                let selected = (start.row..=end.row).contains(&row);
                if selected {
                    snapshot.append_color(&wash, &rect(head.x, head.y, head.w, head.h));
                }
                layout.set_attributes(if selected { &bold } else { &plain }.as_ref());
                layout.set_text(&(row + 1).to_string());
                let (w, h) = layout.pixel_size();
                draw_text(
                    snapshot,
                    &layout,
                    if selected {
                        palette.accent
                    } else {
                        palette.header_text
                    },
                    &head,
                    head,
                    w,
                    h,
                    (Align::Center, VAlign::Middle),
                    PAD,
                );
                self.draw_header_arrow(f, &layout, Hit::RowHeader(row));
            }
            snapshot.pop();

            layout.set_attributes(None);
            let line = with_alpha(palette.lines, 1.0);
            snapshot.append_color(&line, &rect(0.0, geom.header_h - 1.0, width, 1.0));
            snapshot.append_color(&line, &rect(geom.header_w - 1.0, 0.0, 1.0, height));
        }

        /// The ▾ that opens a header's menu: under the pointer, and always on the active cell's own
        /// column and row, where it can be seen without looking for it.
        fn draw_header_arrow(&self, f: &Frame, layout: &pango::Layout, hit: Hit) {
            let active = f.selection.active;
            let here = hit == Hit::ColHeader(active.col) || hit == Hit::RowHeader(active.row);
            let hovered = self.hovered_header.get() == Some(hit);
            let Some(arrow) = Self::header_arrow(&f.geom, hit).filter(|_| here || hovered) else {
                return;
            };
            layout.set_text(CHEVRON);
            let (w, h) = layout.pixel_size();
            let align = (Align::Center, VAlign::Middle);
            let ink = with_alpha(f.palette.header_text, 0.8);
            draw_text(f.snapshot, layout, ink, &arrow, arrow, w, h, align, 0.0);
        }

        /// A run of columns or rows hidden by hand: a thin accent bar where it collapsed, between
        /// the headers either side — its one visible trace, and clicking it unhides the run
        /// (`Grid::press`). A row the filter hides gets none: its dropdown already says why.
        fn draw_hidden_markers(&self, f: &Frame) {
            let Some(app) = self.app.borrow().clone() else {
                return;
            };
            let sheet = self.sheet.get();
            let cols: std::collections::BTreeSet<u32> = app
                .hidden_cols(sheet)
                .unwrap_or_default()
                .into_iter()
                .collect();
            let rows: std::collections::BTreeSet<u32> = app
                .manually_hidden_rows(sheet)
                .unwrap_or_default()
                .into_iter()
                .collect();

            // One mark per run, at its first hidden index — every other index in the run
            // shares the same collapsed offset, so drawing all of them would stack the same
            // bar on itself.
            for col in f.cols.clone() {
                if cols.contains(&col) && (col == 0 || !cols.contains(&(col - 1))) {
                    let bar = f.geom.hidden_col_marker(col);
                    f.snapshot
                        .append_color(&f.palette.accent, &rect(bar.x, bar.y, bar.w, bar.h));
                }
            }
            for row in f.rows.clone() {
                if rows.contains(&row) && (row == 0 || !rows.contains(&(row - 1))) {
                    let bar = f.geom.hidden_row_marker(row);
                    f.snapshot
                        .append_color(&f.palette.accent, &rect(bar.x, bar.y, bar.w, bar.h));
                }
            }
        }

        /// The autofilter's dropdown buttons, one per field, in the range's heading row.
        ///
        /// The face is always the sheet's background, never the cell's: a heading is often
        /// strongly filled, and a matching button stops looking like a control. So the state is in
        /// the glyph — a filtered field gets an accent chevron over an accent underline — which
        /// survives an accent-coloured heading, and answers which column is why rows are missing.
        ///
        /// `table:display-filter-buttons="false"` is honoured; the Filter action still reaches the
        /// filter.
        fn draw_filter_buttons(&self, f: &Frame) {
            let Some(filter) = &f.filter else { return };
            if !filter.buttons {
                return;
            }
            let layout = self.layout();
            layout.set_attributes(self.chrome(None, 1.0).as_ref());
            layout.set_width(-1);
            layout.set_text(CHEVRON);

            for col in f.cols.clone() {
                let Some((field, button)) =
                    Self::filter_button_at(&f.geom, filter, filter.start.row, col)
                else {
                    continue;
                };
                let on = filter.is_filtered(field);
                Self::draw_button(f, &layout, &button, on);
            }
            layout.set_attributes(None);
        }

        /// The button of the active cell's list, while it has one.
        fn draw_list_button(&self, f: &Frame) {
            let Some((_, button)) = self.list_button() else {
                return;
            };
            let layout = self.layout();
            layout.set_attributes(self.chrome(None, 1.0).as_ref());
            layout.set_width(-1);
            layout.set_text(CHEVRON);
            Self::draw_button(f, &layout, &button, false);
            layout.set_attributes(None);
        }

        /// A button with the chevron `layout` holds, in the accent while `on`.
        fn draw_button(f: &Frame, layout: &pango::Layout, button: &Rect, on: bool) {
            let (text_w, text_h) = layout.pixel_size();
            let rounded =
                gsk::RoundedRect::from_rect(rect(button.x, button.y, button.w, button.h), 3.0);
            f.snapshot.push_rounded_clip(&rounded);
            f.snapshot.append_color(
                &f.palette.background,
                &rect(button.x, button.y, button.w, button.h),
            );
            // The filtered field's underline, inside the chip so the border keeps its
            // edge — the mark that survives any heading colour behind it.
            if on {
                f.snapshot.append_color(
                    &f.palette.accent,
                    &rect(
                        button.x,
                        button.y + button.h - UNDERLINE,
                        button.w,
                        UNDERLINE,
                    ),
                );
            }
            f.snapshot.pop();
            let edge = if on {
                f.palette.accent
            } else {
                f.palette.lines
            };
            f.snapshot.append_border(&rounded, &[1.0; 4], &[edge; 4]);
            draw_text(
                f.snapshot,
                layout,
                if on {
                    f.palette.accent
                } else {
                    f.palette.foreground
                },
                button,
                *button,
                text_w,
                // The glyph sits clear of the underline rather than on it.
                text_h,
                (Align::Center, VAlign::Middle),
                0.0,
            );
        }

        /// While a boundary is being dragged, the size it is choosing — as the document
        /// length that will be stored, beside the boundary, where the eye already is.
        fn draw_resize_hint(&self, f: &Frame) {
            let Some(resize) = self.resize.get() else {
                return;
            };
            // The same conversion `commit_resize` stores, shown in centimetres because
            // that is the unit the rest of the document's lengths speak.
            let mm = resize.size / self.zoom.get() / self.metrics.get().px_per_mm;
            let text = format!("{:.2} cm", mm / 10.0);
            let layout = self.layout();
            layout.set_attributes(self.chrome(None, 1.0).as_ref());
            layout.set_width(-1);
            layout.set_text(&text);
            let (w, h) = layout.pixel_size();
            let (w, h) = (f64::from(w), f64::from(h));
            // Just past the moving edge, clear of the header band — and clamped inside
            // the view, so dragging a track wider than the window keeps the number on it.
            let (x, y) = match resize.track {
                Hit::ColEdge(col) => (
                    self.geom().cell_rect(0, col).x + resize.size + 8.0,
                    f.geom.header_h + 8.0,
                ),
                Hit::RowEdge(row) => (
                    f.geom.header_w + 8.0,
                    self.geom().cell_rect(row, 0).y + resize.size + 8.0,
                ),
                _ => return,
            };
            let pad = 6.0;
            let bubble = Rect {
                x: x.min(f.width - w - 2.0 * pad - 4.0).max(f.geom.header_w),
                y: y.min(f.height - h - 2.0 * pad - 4.0).max(f.geom.header_h),
                w: w + 2.0 * pad,
                h: h + 2.0 * pad,
            };
            let rounded =
                gsk::RoundedRect::from_rect(rect(bubble.x, bubble.y, bubble.w, bubble.h), 6.0);
            f.snapshot.push_rounded_clip(&rounded);
            f.snapshot.append_color(
                &f.palette.header,
                &rect(bubble.x, bubble.y, bubble.w, bubble.h),
            );
            f.snapshot.pop();
            f.snapshot
                .append_border(&rounded, &[1.0; 4], &[f.palette.lines; 4]);
            f.snapshot.save();
            f.snapshot.translate(&graphene::Point::new(
                (bubble.x + pad) as f32,
                (bubble.y + pad) as f32,
            ));
            f.snapshot.append_layout(&layout, &f.palette.foreground);
            f.snapshot.restore();
            layout.set_attributes(None);
        }
    }

    // Where a cell's text sits — across by the style or else by the value's type, and down by
    // the style — is `grind_sheet::look`'s, shared with every shell that draws a grid.
    use grind_sheet::look::{self, Align, VAlign};

    /// A cell's font as Pango attributes: [`tabular`] figures, then weight, slant and size: the model carries no `fo:font-family`
    /// (`core/src/style.rs`).
    ///
    /// **The size is a multiple of [`look::DEFAULT_FONT_PT`], not an absolute**, so the base stays
    /// the user's UI font size, an accessibility setting. A document whose default cell style is
    /// not 10pt has that size spelled out on each cell by the viewport.
    ///
    /// `zoom` rides in the same attribute, since a second `scale` over a range replaces the first.
    /// A size larger than the row's default grows the row ([`imp::Grid::measure_rows`]), which is
    /// why a measurement passes a `zoom` of 1.
    pub(super) fn font(
        style: Option<&grind_sheet::style::CellStyle>,
        zoom: f64,
    ) -> pango::AttrList {
        let attrs = tabular();
        if let Some(weight) = style.and_then(|s| s.font_weight.as_deref()) {
            let weight = match weight {
                "bold" => Some(pango::Weight::Bold),
                "normal" => Some(pango::Weight::Normal),
                // ODF also allows a hundreds number, and that *is* Pango's scale — 700 is
                // `Bold` on both sides, so the number is passed through rather than mapped.
                n => n.parse::<i32>().ok().map(pango::Weight::__Unknown),
            };
            if let Some(weight) = weight {
                attrs.insert(pango::AttrInt::new_weight(weight));
            }
        }
        if let Some(slant) = style.and_then(|s| s.font_style.as_deref()) {
            let slant = match slant {
                "italic" => Some(pango::Style::Italic),
                "oblique" => Some(pango::Style::Oblique),
                "normal" => Some(pango::Style::Normal),
                _ => None,
            };
            if let Some(slant) = slant {
                attrs.insert(pango::AttrInt::new_style(slant));
            }
        }
        if style.is_some_and(grind_sheet::style::CellStyle::is_underlined) {
            attrs.insert(pango::AttrInt::new_underline(pango::Underline::Single));
        }
        if style.is_some_and(grind_sheet::style::CellStyle::is_struck) {
            attrs.insert(pango::AttrInt::new_strikethrough(true));
        }
        let scale = zoom * style.and_then(font_scale).unwrap_or(1.0);
        if scale != 1.0 {
            attrs.insert(pango::AttrFloat::new_scale(scale));
        }
        attrs
    }

    /// Tabular figures: every digit one width, so right-aligned numbers line up in a column.
    /// The UI font's digits are proportional by default.
    pub(super) fn tabular() -> pango::AttrList {
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrFontFeatures::new("tnum"));
        attrs
    }

    /// A cell's `fo:font-size` as a multiple of [`look::DEFAULT_FONT_PT`], or `None`. Only a
    /// length in points, what a spreadsheet's font size is; a percentage is relative to a style
    /// this model does not inherit from, so it is left alone, as is any other unit.
    pub(super) fn font_scale(style: &grind_sheet::style::CellStyle) -> Option<f64> {
        scale_of(style.font_size.as_deref())
    }

    /// [`font_scale`]'s parsing over the raw `fo:font-size` string, which [`SheetMetrics`] calls
    /// too, so a cell is drawn and measured at one size (`doc/text-layout.md` decision 3).
    pub(super) fn scale_of(font_size: Option<&str>) -> Option<f64> {
        look::font_scale(font_size)
    }

    /// Each line of a wrapped cell aligned as the cell is, inside the block [`draw_text`] places:
    /// narrowed to its widest line, `width` (which breaks the same lines), so the block's left
    /// edge is the layout's. Unwrapped text is one line and only resets the alignment.
    fn align_lines(layout: &pango::Layout, wrapping: bool, align: Align, width: i32) {
        layout.set_alignment(match (wrapping, align) {
            (true, Align::Center) => pango::Alignment::Center,
            (true, Align::Right) => pango::Alignment::Right,
            _ => pango::Alignment::Left,
        });
        if wrapping {
            layout.set_width(width.max(1) * pango::SCALE);
        }
    }

    /// Draw `layout` aligned within `cell`, clipped to `paint` — which is the same
    /// rectangle unless the text is overflowing into its neighbours.
    #[expect(
        clippy::too_many_arguments,
        reason = "a text and all that places it, for one draw call"
    )]
    fn draw_text(
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        color: gtk::gdk::RGBA,
        cell: &Rect,
        paint: Rect,
        text_w: i32,
        text_h: i32,
        align: (Align, VAlign),
        pad: f64,
    ) {
        let (x, y) = origin(cell, (text_w, text_h), align, pad);
        snapshot.push_clip(&rect(paint.x, paint.y, paint.w, paint.h));
        snapshot.save();
        snapshot.translate(&graphene::Point::new(x as f32, y as f32));
        snapshot.append_layout(layout, &color);
        snapshot.restore();
        snapshot.pop();
    }

    /// Where [`draw_text`] puts the top-left of a layout `size` big inside `cell`.
    fn origin(cell: &Rect, size: (i32, i32), align: (Align, VAlign), pad: f64) -> (f64, f64) {
        let (align, valign) = align;
        let (text_w, text_h) = (f64::from(size.0), f64::from(size.1));
        let x = match align {
            Align::Left => cell.x + pad,
            Align::Center => cell.x + (cell.w - text_w) / 2.0,
            Align::Right => cell.x + cell.w - pad - text_w,
        };
        let y = match valign {
            VAlign::Top => cell.y + pad / 2.0,
            VAlign::Middle => cell.y + (cell.h - text_h) / 2.0,
            VAlign::Bottom => cell.y + cell.h - pad / 2.0 - text_h,
        };
        // Track sizes are lengths (0.5cm is 18.9px), so cell edges fall between pixels; text
        // placed there is antialiased differently row to row and every other row looks bold.
        (x.round(), y.round())
    }

    /// The wavy underline under each misspelt word of a cell `draw_text` has just drawn with the
    /// same arguments — the word processor's mark. Placed from the layout's own lines, so wrapped
    /// text is marked on the right line and clipped as the text was; `misspelt` counts characters
    /// of `text`, as the core does.
    #[expect(
        clippy::too_many_arguments,
        reason = "what `draw_text` was given, and the words to mark"
    )]
    fn draw_squiggles(
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        (cell, paint): (&Rect, Rect),
        size: (i32, i32),
        align: (Align, VAlign),
        pad: f64,
        (text, misspelt): (&str, &[std::ops::Range<usize>]),
        ink: gtk::gdk::RGBA,
    ) {
        if misspelt.is_empty() {
            return;
        }
        let byte = |chars: usize| {
            text.char_indices()
                .nth(chars)
                .map_or(text.len(), |(at, _)| at) as i32
        };
        let (x, y) = origin(cell, size, align, pad);
        let scale = f64::from(pango::SCALE);
        snapshot.push_clip(&rect(paint.x, paint.y, paint.w, paint.h));
        let mut lines = layout.iter();
        loop {
            if let Some(line) = lines.line_readonly() {
                let (from, to) = (line.start_index(), line.start_index() + line.length());
                let (_, logical) = lines.line_extents();
                // The line's bottom less two, where the word processor puts it.
                let under = y + f64::from(logical.y() + logical.height()) / scale - 2.0;
                for range in misspelt {
                    let (start, end) = (byte(range.start).max(from), byte(range.end).min(to));
                    if start >= end {
                        continue;
                    }
                    let left = f64::from(logical.x() + line.index_to_x(start, false)) / scale;
                    let right = f64::from(logical.x() + line.index_to_x(end, false)) / scale;
                    squiggle(
                        snapshot,
                        x + left.min(right),
                        x + left.max(right),
                        under,
                        ink,
                    );
                }
            }
            if !lines.next_line() {
                break;
            }
        }
        snapshot.pop();
    }

    /// A wavy underline from `left` to `right` with its troughs on `y` — a misspelt word's mark,
    /// drawn the way `ui_text_gtk` draws it so it cannot be mistaken for underlined text.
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

    /// Draw `layout` turned `degrees` anticlockwise about the middle of `cell`, clipped to it.
    fn draw_turned(
        snapshot: &gtk::Snapshot,
        layout: &pango::Layout,
        color: gtk::gdk::RGBA,
        cell: &Rect,
        text_w: i32,
        text_h: i32,
        degrees: f64,
    ) {
        snapshot.push_clip(&rect(cell.x, cell.y, cell.w, cell.h));
        snapshot.save();
        snapshot.translate(&graphene::Point::new(
            (cell.x + cell.w / 2.0) as f32,
            (cell.y + cell.h / 2.0) as f32,
        ));
        // ODF turns anticlockwise; a snapshot's y runs down, so its positive angle is clockwise.
        snapshot.rotate(-degrees as f32);
        snapshot.translate(&graphene::Point::new(
            -(text_w as f32) / 2.0,
            -(text_h as f32) / 2.0,
        ));
        snapshot.append_layout(layout, &color);
        snapshot.restore();
        snapshot.pop();
    }

    /// A byte offset as `GtkEditable` counts positions: in characters.
    fn caret_at(text: &str, byte: usize) -> i32 {
        text.get(..byte)
            .map_or(-1, |head| head.chars().count() as i32)
    }

    /// A GDK keyval as [`keymap`] spells it. The keypad duplicates matter: a numeric-keypad
    /// arrow with Num Lock off is a different keyval and the same intent.
    fn key_of(keyval: gtk::gdk::Key) -> Key {
        use gtk::gdk::Key as K;
        match keyval {
            K::Left | K::KP_Left => Key::Left,
            K::Right | K::KP_Right => Key::Right,
            K::Up | K::KP_Up => Key::Up,
            K::Down | K::KP_Down => Key::Down,
            K::Home | K::KP_Home => Key::Home,
            K::End | K::KP_End => Key::End,
            K::Page_Up | K::KP_Page_Up => Key::PageUp,
            K::Page_Down | K::KP_Page_Down => Key::PageDown,
            // Shift+Tab arrives as its own keyval, not as Tab with a modifier.
            K::Tab | K::KP_Tab | K::ISO_Left_Tab => Key::Tab,
            K::Return | K::KP_Enter => Key::Return,
            K::Escape => Key::Escape,
            K::Delete | K::KP_Delete => Key::Delete,
            K::BackSpace => Key::Backspace,
            K::F2 => Key::F2,
            K::F4 => Key::F4,
            other => other.to_unicode().map_or(Key::Other, Key::Char),
        }
    }

    /// A filled triangle in a cell's top-right corner — §4.3's diagnostic mark, the spreadsheet's
    /// oldest "something is here".
    fn corner(snapshot: &gtk::Snapshot, cell: Rect, color: gtk::gdk::RGBA, size: f64) {
        let builder = gsk::PathBuilder::new();
        let (x, y) = ((cell.x + cell.w) as f32, cell.y as f32);
        builder.move_to(x - size as f32, y);
        builder.line_to(x, y);
        builder.line_to(x, y + size as f32);
        builder.close();
        snapshot.append_fill(&builder.to_path(), gsk::FillRule::Winding, &color);
    }

    /// [`corner`] on the cell's top-left.
    fn leading_corner(snapshot: &gtk::Snapshot, cell: Rect, color: gtk::gdk::RGBA, size: f64) {
        let builder = gsk::PathBuilder::new();
        let (x, y) = (cell.x as f32, cell.y as f32);
        builder.move_to(x, y);
        builder.line_to(x + size as f32, y);
        builder.line_to(x, y + size as f32);
        builder.close();
        snapshot.append_fill(&builder.to_path(), gsk::FillRule::Winding, &color);
    }

    /// An outlined rectangle with softened corners — the active cell and the reference
    /// outlines. The radius is small enough that it still reads as exactly the cells it covers.
    /// [`outline`]'s rectangle, square-cornered and dashed.
    fn dashed_outline(snapshot: &gtk::Snapshot, r: Rect, color: gtk::gdk::RGBA, t: f64) {
        let builder = gsk::PathBuilder::new();
        builder.add_rect(&rect(r.x - t / 2.0, r.y - t / 2.0, r.w + t, r.h + t));
        let stroke = gsk::Stroke::new(t as f32);
        stroke.set_dash(&[4.0, 3.0]);
        snapshot.append_stroke(&builder.to_path(), &stroke, &color);
    }

    fn outline(snapshot: &gtk::Snapshot, r: Rect, color: gtk::gdk::RGBA, t: f64) {
        let bounds =
            gsk::RoundedRect::from_rect(rect(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), 3.0);
        snapshot.append_border(&bounds, &[t as f32; 4], &[color; 4]);
    }

    /// A widget-space rect as `chart_frame`'s frame.
    fn frame_of(r: Rect) -> grind_core::Frame {
        grind_core::Frame::new(r.x, r.y, r.w, r.h)
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> graphene::Rect {
        graphene::Rect::new(x as f32, y as f32, w as f32, h as f32)
    }

    /// One `configure` call per adjustment, so a resize is one notification rather than
    /// six.
    fn configure(
        adjustment: Option<&gtk::Adjustment>,
        page: f64,
        used: f64,
        step: f64,
        limit: f64,
    ) {
        let Some(adjustment) = adjustment else { return };
        let upper = (used + page).max(adjustment.value() + page).min(limit);
        let value = adjustment.value().clamp(0.0, (upper - page).max(0.0));
        adjustment.configure(
            value,
            0.0,
            upper,
            // A wheel notch is three rows, which is what every other grid does.
            step * 3.0,
            (page - step).max(step),
            page,
        );
    }
}
