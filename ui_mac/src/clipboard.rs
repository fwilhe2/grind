// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The pasteboard: Copy, Cut, Paste and Delete over the grid — the page's are in `page_view.rs`,
//! over [`write()`] and [`read()`] — and the one file that touches `NSPasteboard`.
//!
//! What travels is `grind_sheet::clip`'s: each cell's input text, tab-separated, a row a line, put
//! on the pasteboard as plain text and as `NSPasteboardTypeTabularText`, so a text editor and a
//! spreadsheet each take their flavour; Numbers and Excel read the rectangle back as one. An HTML
//! table of what the cells show goes beside them, for a word processor. A paste reads plain text,
//! or an HTML table when the text has no tabs (`clip::pasted`), and goes in through
//! `App::enter_range` — one ⌘Z, formulas turned back into ODF's syntax.

use grind_sheet::{App, RecalcMode, clip};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypeHTML, NSPasteboardTypeString, NSPasteboardTypeTabularText,
};
use objc2_foundation::NSString;

use crate::banner::Action;
use crate::grid_view::Pane;
use crate::notice;

impl Pane {
    /// Edit ▸ Copy: the selection on the pasteboard.
    pub fn copy(&self) {
        // A whole row or column is cut to what the sheet uses, or a copied column would be a
        // million lines (`nav::target`).
        let used = self.app.used_extent(self.sheet.get()).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(self.selection.get(), used);
        let text = clip::rect_text(
            &self.app,
            self.sheet.get(),
            start,
            end,
            App::input_text,
            "\n",
        );
        let html = clip::rect_html(&self.app, self.sheet.get(), start, end);
        write(&text, true, Some(&html));
    }

    /// Edit ▸ Copy Value: the selection as it is *shown* — a formula's formatted result rather
    /// than its source (`App::value_text`), for pasting into something that is not a spreadsheet.
    pub fn copy_value(&self) {
        let used = self.app.used_extent(self.sheet.get()).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(self.selection.get(), used);
        let text = clip::rect_text(
            &self.app,
            self.sheet.get(),
            start,
            end,
            App::value_text,
            "\n",
        );
        let html = clip::rect_html(&self.app, self.sheet.get(), start, end);
        write(&text, true, Some(&html));
    }

    /// The status bar's arithmetic, clicked: its total on the pasteboard — or, where it names
    /// what made a lone cell's error (`place::error_cause`), the selection to that cell.
    pub fn copy_total(&self) {
        if let Some((_, sheet, pos)) =
            grind_sheet::place::error_cause(&self.app, self.sheet.get(), self.selection.get())
        {
            self.show_sheet(sheet);
            self.select(grind_sheet::nav::Selection::at(pos));
            return;
        }
        let (start, end) = self.selection.get().rect();
        if let Some(number) = grind_sheet::inspect::copied(&self.app, self.sheet.get(), start, end)
        {
            write(&number, true, None);
        }
    }

    /// Edit ▸ Cut: the selection on the pasteboard, then emptied — one ⌘Z brings it back.
    pub fn cut(&self) {
        self.copy();
        self.clear();
    }

    /// Edit ▸ Delete, and the Delete keys: the selected cells emptied, their formatting kept.
    pub fn clear(&self) {
        let (start, end) = self.selection.get().rect();
        if let Err(error) = self.app.clear_shown(self.sheet.get(), start, end) {
            self.say(Some((&error.to_string(), None)));
        }
    }

    /// Edit ▸ Paste: the pasteboard's text or table as a rectangle from the active cell. Nothing
    /// happens when it holds neither — pasting a picture writes no garbage into a cell.
    pub fn paste(&self) {
        if let Some(rows) = pasted_rows() {
            self.paste_rows(&rows);
        }
    }

    /// Edit ▸ Paste Special: the pasteboard transposed at the active cell, or its numbers
    /// combined with the cells under the selection, a whole row or column cut to the part in use.
    pub fn paste_special(&self, operation: Option<clip::Operation>) {
        let Some(rows) = pasted_rows() else {
            return;
        };
        let Some(operation) = operation else {
            return self.paste_rows(&clip::transpose(&rows));
        };
        let sheet = self.sheet.get();
        let used = self.app.used_extent(sheet).unwrap_or((0, 0));
        let (start, end) = grind_sheet::nav::target(self.selection.get(), used);
        match self.app.paste_operation_shown(
            sheet,
            start,
            end,
            &rows,
            operation,
            RecalcMode::Document,
        ) {
            Ok(_) => self.say(None),
            Err(error) => self.say(Some((&error.to_string(), None))),
        }
    }

    fn paste_rows(&self, rows: &[Vec<String>]) {
        if rows.is_empty() {
            return;
        }
        let active = self.selection.get().active;
        match self
            .app
            .paste_shown(self.sheet.get(), active, rows, RecalcMode::Document)
        {
            Ok((outcome, _)) => match outcome.recalc.filter(|recalc| recalc.spoiled > 0) {
                Some(recalc) => self.say(Some((
                    &notice::recalc_skipped(recalc.spoiled),
                    Some(Action::RecalculateAnyway),
                ))),
                None => match outcome.note(self.app.locale().as_ref()) {
                    Some(note) => self.say(Some((&note, None))),
                    None => self.say(None),
                },
            },
            Err(error) => self.say(Some((&error.to_string(), None))),
        }
    }

    /// Whether Paste has anything to paste — what greys it when it has not.
    pub fn can_paste() -> bool {
        can_paste()
    }
}

/// `text` on the general pasteboard as plain text — and as tab-separated text too when it is a
/// rectangle of cells, so a spreadsheet reads it back as one — with `html` beside it.
pub fn write(text: &str, tabular: bool, html: Option<&str>) {
    let text = NSString::from_str(text);
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY: the types are constants AppKit exports.
    unsafe {
        board.setString_forType(&text, NSPasteboardTypeString);
        if tabular {
            board.setString_forType(&text, NSPasteboardTypeTabularText);
        }
        if let Some(html) = html {
            board.setString_forType(&NSString::from_str(html), NSPasteboardTypeHTML);
        }
    }
}

/// The general pasteboard's HTML, when it holds some.
pub fn read_html() -> Option<String> {
    // SAFETY: the type is a constant AppKit exports.
    let html = unsafe { NSPasteboard::generalPasteboard().stringForType(NSPasteboardTypeHTML) };
    html.map(|html| html.to_string())
}

/// The pasteboard's rows, from its text or its HTML table as `clip::pasted` chooses.
fn pasted_rows() -> Option<Vec<Vec<String>>> {
    let (text, html) = (read(), read_html());
    (text.is_some() || html.is_some()).then(|| clip::pasted(text.as_deref(), html.as_deref()))
}

/// The general pasteboard's plain text, when it holds some.
pub fn read() -> Option<String> {
    // SAFETY: the type is a constant AppKit exports.
    let text = unsafe { NSPasteboard::generalPasteboard().stringForType(NSPasteboardTypeString) };
    text.map(|text| text.to_string())
}

/// Whether Paste has anything to paste — what greys it when it has not.
pub fn can_paste() -> bool {
    read().is_some_and(|text| !text.is_empty()) || read_html().is_some()
}
