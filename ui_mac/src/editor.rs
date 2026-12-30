// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The cell editor: one `NSTextField` over the active cell, and what its keys mean. Everything
//! inside the field — caret, selection, dead keys, the emoji picker, every input method — is
//! AppKit's text system. What is this shell's is what `sheet/state.rs` decides about the selectors
//! its field editor hands the delegate: Return, Tab and their shifted twins commit and move, Esc
//! discards, and an arrow commits in Enter mode and moves the caret in Edit mode.
//!
//! A commit is `grind_sheet::formula::display::to_input` then `App::enter`, every shell's path.
//! **A formula that will not parse is not stored**: the edit stays open, the banner says why, and
//! the caret goes to the problem — a byte offset in the field's UTF-16 units
//! (`grind_core::utf16`).

use grind_core::tr;
use std::ops::Range;

use grind_core::color::Rgb;
use grind_core::utf16;
use grind_sheet::formula::display;
use grind_sheet::nav::{Dir, Motion, Selection};
use grind_sheet::{RecalcMode, a1};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSColor, NSControl, NSControlTextEditingDelegate, NSEventModifierFlags, NSFont,
    NSFontAttributeName, NSForegroundColorAttributeName, NSTextField, NSTextFieldDelegate,
    NSTextView,
};
use objc2_foundation::{
    NSAttributedString, NSAttributedStringKey, NSDictionary, NSMutableAttributedString,
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRange, NSRect, NSSize, NSString,
};

use crate::banner::{Action, Banner};
use crate::grid_view::Pane;
use crate::keys::GridAction;
use crate::notice;
use crate::sheet::assist::{self, Assist, Ink, Piece, Reply};
use crate::sheet::geom::{HEADER_H, HEADER_W};
use crate::sheet::select;
use crate::sheet::state::{self, Mode, Outcome, Seed, Where};

/// The narrowest the editor is, however narrow its column: room to see what is being typed.
const MIN_W: f64 = 90.0;

/// How tall the band under the editor is.
const HINT_H: f64 = 20.0;

/// The band's runs as one attributed line: the offer Tab would take and the argument being typed
/// in the accent and bold, separators and the rest quieter, the signature in the label's ink.
fn attributed(pieces: &[Piece]) -> Retained<NSAttributedString> {
    let line = NSMutableAttributedString::new();
    let size = NSFont::smallSystemFontSize();
    for piece in pieces {
        let (color, font) = match piece.ink {
            Ink::Strong => (
                NSColor::controlAccentColor(),
                NSFont::boldSystemFontOfSize(size),
            ),
            Ink::Muted => (
                NSColor::secondaryLabelColor(),
                NSFont::systemFontOfSize(size),
            ),
            Ink::Plain => (NSColor::labelColor(), NSFont::systemFontOfSize(size)),
        };
        let keys: [&NSAttributedStringKey; 2] =
            // SAFETY: both keys are constants AppKit exports.
            unsafe { [NSForegroundColorAttributeName, NSFontAttributeName] };
        let values: [&AnyObject; 2] = [&color, &font];
        let attributes = NSDictionary::from_slices(&keys, &values);
        // SAFETY: a dictionary of AppKit's own attribute keys to a colour and a font.
        let run = unsafe {
            NSAttributedString::new_with_attributes(&NSString::from_str(&piece.text), &attributes)
        };
        line.appendAttributedString(&run);
    }
    line.into_super()
}

/// An edit in progress: the field, its delegate (held weakly by the field), the mode, and the help
/// shown under it while a formula is typed.
pub struct Edit {
    field: Retained<NSTextField>,
    _delegate: Retained<EditorDelegate>,
    mode: Mode,
    assist: Assist,
    /// Matching text in the active column while ordinary text is being entered.
    text_completion: Option<String>,
    /// One line under the field: the offers for the word being typed, or the signature of the
    /// call the caret is in — `formula::assist::band`'s runs, hidden when there is nothing to say.
    hint: Retained<NSTextField>,
    /// The reference being pointed at, while one is (Point mode).
    pending: Option<Pending>,
    /// The editor is writing into its own field, and the change it reports is not the user's.
    applying: bool,
    /// The edit is in the formula bar (`accessory.rs`) rather than in a field over the cell —
    /// so ending it leaves the field where it is.
    in_bar: bool,
}

/// A reference written by pointing: where its text is in the field, as bytes, and the cells it
/// names — so the next arrow moves those cells and rewrites that text.
#[derive(Clone, Debug)]
struct Pending {
    span: Range<usize>,
    selection: Selection,
}

/// The pointed cells' outline — the system's orange, so it is never mistaken for the selection's
/// accent, as a pointed range in every spreadsheet is drawn in a colour of its own.
pub const POINTED: Rgb = (0xff, 0x95, 0x00);

// SAFETY: `NSObject` is the real superclass, each `#[unsafe(method)]` below has the Rust types of
// its selector's Objective-C signature, and each delegate method is the protocol's own.
define_class!(
    /// The cell editor's delegate: every selector its field editor would act on comes here
    /// first, and `sheet/state.rs` decides.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindCellEditor"]
    #[ivars = std::rc::Weak<Pane>]
    pub struct EditorDelegate;

    unsafe impl NSObjectProtocol for EditorDelegate {}

    unsafe impl NSControlTextEditingDelegate for EditorDelegate {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, _control: &NSControl, text_view: &NSTextView, selector: Sel) -> bool {
            let name = selector.name().to_str().unwrap_or_default();
            self.ivars()
                .upgrade()
                .is_some_and(|pane| pane.edit_command(name, selector, text_view))
        }

        #[unsafe(method(controlTextDidChange:))]
        fn did_change(&self, _notification: &NSNotification) {
            if let Some(pane) = self.ivars().upgrade() {
                pane.typed_over_pointing();
                pane.refresh_assist();
                pane.edit_changed();
            }
        }
    }

    unsafe impl NSTextFieldDelegate for EditorDelegate {}
);

/// Whether the key being handled is ⌃U.
/// Whether the key behind a `noop:` was F4 alone (`NSF4FunctionKey`).
fn f4(view: &NSTextView) -> bool {
    NSApplication::sharedApplication(view.mtm())
        .currentEvent()
        .is_some_and(|event| {
            !event.modifierFlags().intersects(
                NSEventModifierFlags::Command
                    | NSEventModifierFlags::Control
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Shift,
            ) && event
                .charactersIgnoringModifiers()
                .is_some_and(|keys| keys.to_string() == "\u{f707}")
        })
}

fn control_u(view: &NSTextView) -> bool {
    NSApplication::sharedApplication(view.mtm())
        .currentEvent()
        .is_some_and(|event| {
            event
                .modifierFlags()
                .contains(NSEventModifierFlags::Control)
                && event
                    .charactersIgnoringModifiers()
                    .is_some_and(|keys| keys.to_string() == "u")
        })
}

impl Pane {
    /// Whether a cell is being edited.
    pub fn is_editing(&self) -> bool {
        self.edit.borrow().is_some()
    }

    /// Open the editor over the active cell, seeded with typed text (Enter mode) or with the
    /// cell's own content (Edit mode).
    pub fn begin_edit(&self, seed: Seed) {
        if self.is_editing() {
            return;
        }
        let Some(view) = self.grid_view() else { return };
        let mtm = view.mtm();
        let active = self.selection.get().active;
        let text = match &seed {
            Seed::Text(text) => text.clone(),
            Seed::Cell => self
                .app
                .input_text(self.sheet.get(), active)
                .unwrap_or_default(),
        };
        let cell = self.grid.borrow().cell(active.row, active.col);
        let field = NSTextField::textFieldWithString(&NSString::from_str(&text), mtm);
        field.setFrame(NSRect::new(
            NSPoint::new(cell.x + HEADER_W, cell.y + HEADER_H),
            NSSize::new(cell.w.max(MIN_W), cell.h),
        ));
        let delegate: Retained<EditorDelegate> = {
            let this = EditorDelegate::alloc(mtm).set_ivars(self.me());
            // SAFETY: `init` is `NSObject`'s designated initialiser.
            unsafe { msg_send![super(this), init] }
        };
        // SAFETY: the delegate answers the protocol, and the edit keeps it alive for as long as
        // the field is.
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        view.addSubview(&field);
        let hint = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        hint.setFrame(NSRect::new(
            NSPoint::new(cell.x + HEADER_W, cell.y + HEADER_H + cell.h + 2.0),
            NSSize::new(cell.w.max(MIN_W), HINT_H),
        ));
        hint.setDrawsBackground(true);
        hint.setBackgroundColor(Some(&NSColor::controlBackgroundColor()));
        hint.setBordered(true);
        hint.setHidden(true);
        view.addSubview(&hint);
        if let Some(window) = view.window() {
            window.makeFirstResponder(Some(&field));
        }
        // The caret after what is there: a field selects its text as it takes focus, and the next
        // key would replace the seed.
        if let Some(editor) = field.currentEditor() {
            editor.setSelectedRange(NSRange::new(utf16::units_before(&text, text.len()), 0));
        }
        *self.edit.borrow_mut() = Some(Edit {
            field,
            _delegate: delegate,
            mode: seed.mode(),
            assist: Assist::default(),
            text_completion: None,
            hint,
            pending: None,
            applying: false,
            in_bar: false,
        });
        self.refresh_assist();
        self.edit_changed();
    }

    /// The formula bar took the keyboard: an edit of the active cell begun in it — Edit mode,
    /// seeded with the cell's own text — or, when one is already open over the cell, that edit
    /// moved into the bar with what it holds and the mode it is in. Called before the bar becomes
    /// first responder, so the text it starts editing is already the cell's (`accessory.rs`).
    pub fn begin_bar_edit(&self, bar: &NSTextField) {
        if self.edit.borrow().as_ref().is_some_and(|edit| edit.in_bar) {
            return;
        }
        let Some(view) = self.grid_view() else { return };
        let mtm = view.mtm();
        let (text, mode) = match self.edit.borrow_mut().take() {
            // The edit over the cell, carried across: its words and its mode.
            Some(open) => {
                open.field.removeFromSuperview();
                open.hint.removeFromSuperview();
                (open.field.stringValue().to_string(), open.mode)
            }
            None => (
                self.app
                    .input_text(self.sheet.get(), self.selection.get().active)
                    .unwrap_or_default(),
                Mode::Edit,
            ),
        };
        bar.setStringValue(&NSString::from_str(&text));
        let delegate: Retained<EditorDelegate> = {
            let this = EditorDelegate::alloc(mtm).set_ivars(self.me());
            // SAFETY: `init` is `NSObject`'s designated initialiser.
            unsafe { msg_send![super(this), init] }
        };
        // SAFETY: the delegate answers the protocol, and the edit keeps it alive until it ends,
        // when the bar is given no delegate again.
        unsafe { bar.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        let active = self.selection.get().active;
        let cell = self.grid.borrow().cell(active.row, active.col);
        let hint = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        hint.setFrame(NSRect::new(
            NSPoint::new(cell.x + HEADER_W, cell.y + HEADER_H + cell.h + 2.0),
            NSSize::new(cell.w.max(MIN_W), HINT_H),
        ));
        hint.setDrawsBackground(true);
        hint.setBackgroundColor(Some(&NSColor::controlBackgroundColor()));
        hint.setBordered(true);
        hint.setHidden(true);
        view.addSubview(&hint);
        *self.edit.borrow_mut() = Some(Edit {
            field: bar.retain(),
            _delegate: delegate,
            mode,
            assist: Assist::default(),
            text_completion: None,
            hint,
            pending: None,
            applying: false,
            in_bar: true,
        });
    }

    /// After the bar became first responder: the caret at the end of what it holds, as the cell
    /// editor puts it, rather than everything selected.
    pub fn bar_took_keyboard(&self) {
        let Some(field) = self.edit.borrow().as_ref().map(|edit| edit.field.clone()) else {
            return;
        };
        let text = field.stringValue().to_string();
        if let Some(editor) = field.currentEditor() {
            editor.setSelectedRange(NSRange::new(utf16::units_before(&text, text.len()), 0));
        }
        self.refresh_assist();
        self.edit_changed();
    }

    /// What a selector from the field editor does. `true` is "handled": the field editor does
    /// nothing more with it.
    fn edit_command(&self, selector: &str, sel: Sel, text_view: &NSTextView) -> bool {
        // ⌃U is bound to nothing in the standard bindings, so inside the field it arrives as
        // `noop:`; the event behind it says which key it was, and makes it the mode toggle the
        // grid's own ⌃U already is (`state::TOGGLE`).
        let selector = match selector {
            "noop:" if control_u(text_view) => state::TOGGLE,
            "noop:" if f4(text_view) => state::CYCLE,
            _ => selector,
        };
        let Some((mode, offering, text_completion, pending, field)) =
            self.edit.borrow().as_ref().map(|edit| {
                (
                    edit.mode,
                    edit.assist.is_offering(),
                    edit.text_completion.clone(),
                    edit.pending.is_some(),
                    edit.field.clone(),
                )
            })
        else {
            return false;
        };
        if selector == "insertTab:"
            && let Some(completion) = text_completion
        {
            if let Some(editor) = field.currentEditor() {
                let text = field.stringValue().to_string();
                let range = NSRange::new(0, utf16::units_before(&text, text.len()));
                editor.replaceCharactersInRange_withString(range, &NSString::from_str(&completion));
                editor.setSelectedRange(NSRange::new(
                    utf16::units_before(&completion, completion.len()),
                    0,
                ));
            }
            self.refresh_assist();
            self.edit_changed();
            return true;
        }
        // A list of offers claims Tab, the arrows and Esc before the edit machine sees them.
        if let Some(reply) = assist::on_selector(offering, selector) {
            self.assist_reply(reply);
            return true;
        }
        let text = field.stringValue().to_string();
        let caret = field.currentEditor().map_or(text.len(), |editor| {
            utf16::byte_of(&text, editor.selectedRange().location)
        });
        let at = Where {
            mode,
            text: &text,
            caret,
            pending,
        };
        match state::editing(at, selector) {
            // A caret move is made here rather than after: the field editor would move the caret
            // once this returns, and the signature band would read where it *was*.
            Outcome::Passthrough if selector.starts_with("move") => {
                // SAFETY: a selector the field editor itself just asked about, sent to it with no
                // argument, which every `move…:` action takes as its sender.
                let moved = unsafe { text_view.tryToPerform_with(sel, None) };
                if moved {
                    self.refresh_assist();
                }
                moved
            }
            Outcome::Passthrough => false,
            Outcome::Commit(dir) => {
                self.commit(dir);
                true
            }
            Outcome::Cancel => {
                self.end_edit();
                true
            }
            Outcome::ToggleMode => {
                if let Some(edit) = self.edit.borrow_mut().as_mut() {
                    edit.mode = edit.mode.toggled();
                }
                true
            }
            Outcome::Point { motion, extend } => {
                self.point(motion, extend);
                true
            }
            Outcome::CycleAbsolute => {
                self.cycle_absolute();
                true
            }
        }
    }

    /// F4: `B2` → `$B$2` → `B$2` → `$B2` → `B2`, on the reference being pointed at or the one
    /// under the caret, through the field editor so it is one step of the field's own undo.
    fn cycle_absolute(&self) {
        let Some((field, pending)) = self
            .edit
            .borrow()
            .as_ref()
            .map(|edit| (edit.field.clone(), edit.pending.clone()))
        else {
            return;
        };
        let Some(editor) = field.currentEditor() else {
            return;
        };
        let text = field.stringValue().to_string();
        let at = pending.as_ref().map_or_else(
            || utf16::byte_of(&text, editor.selectedRange().location),
            |pending| pending.span.end,
        );
        let Some((span, replacement)) = grind_sheet::formula::assist::cycle_absolute(&text, at)
        else {
            return;
        };
        let range = NSRange::new(
            utf16::units_before(&text, span.start),
            utf16::units_before(&text[span.start..], span.end - span.start),
        );
        if let Some(edit) = self.edit.borrow_mut().as_mut() {
            edit.applying = true;
        }
        editor.replaceCharactersInRange_withString(range, &NSString::from_str(&replacement));
        let placed = span.start..span.start + replacement.len();
        let now = field.stringValue().to_string();
        editor.setSelectedRange(NSRange::new(utf16::units_before(&now, placed.end), 0));
        if let Some(edit) = self.edit.borrow_mut().as_mut() {
            edit.applying = false;
            if let Some(pending) = edit.pending.as_mut() {
                pending.span = placed;
            }
        }
        self.refresh_assist();
        self.edit_changed();
    }

    /// Move — or start — the reference being pointed at. The first arrow points one cell away
    /// from the one being edited, which is where the eye already is.
    fn point(&self, motion: Motion, extend: bool) {
        let pending = self
            .edit
            .borrow()
            .as_ref()
            .and_then(|edit| edit.pending.clone());
        let from = pending.as_ref().map_or_else(
            || Selection::at(self.selection.get().active),
            |pending| pending.selection,
        );
        let moved = select::apply(
            &self.app,
            self.sheet.get(),
            &self.grid.borrow(),
            from,
            GridAction::Move { motion, extend },
            1,
        );
        self.set_pending(moved, pending.map(|pending| pending.span));
    }

    /// A click (or a drag, `extend`) on the grid while a cell is being edited: a reference pointed
    /// at where one could go — point mode by the mouse, every spreadsheet's rule — and otherwise
    /// the edit committed first. Answers whether the grid may move its selection to the click:
    /// not when it pointed, and not when the edit would not commit (a formula that does not
    /// parse keeps the edit, and the cell it is for).
    pub(crate) fn click_while_editing(&self, clicked: Selection, extend: bool) -> bool {
        let Some((field, pending)) = self
            .edit
            .borrow()
            .as_ref()
            .map(|edit| (edit.field.clone(), edit.pending.clone()))
        else {
            return true;
        };
        let text = field.stringValue().to_string();
        let caret = field.currentEditor().map_or(text.len(), |editor| {
            utf16::byte_of(&text, editor.selectedRange().location)
        });
        let pointing =
            pending.is_some() || grind_sheet::formula::assist::ref_eligible(&text, caret);
        if pointing {
            let selection = match (&pending, extend) {
                (Some(pending), true) => Selection {
                    anchor: pending.selection.anchor,
                    active: clicked.active,
                },
                _ => Selection::at(clicked.active),
            };
            // The field editor went with the click, so a first reference goes where the caret
            // was — at the end when there is no editor to say, which is where typing left it.
            let span = pending.map_or(caret..caret, |pending| pending.span);
            self.set_pending(selection, Some(span));
            return false;
        }
        self.settled()
    }

    /// Store an open edit and calculate what it owes, and answer whether none is left open — a
    /// formula that will not parse stays, and the cells under it must not move.
    pub(crate) fn settled(&self) -> bool {
        self.commit(None);
        if let Some(pane) = self.me().upgrade() {
            crate::recalculating::pay(&pane);
        }
        !self.is_editing()
    }

    /// Write the reference `selection` names into the field — over `span`, the text written for
    /// the last one, or at the caret for the first — through the field editor, so it is one step
    /// of the field's own undo.
    fn set_pending(&self, selection: Selection, span: Option<Range<usize>>) {
        let Some(field) = self.edit.borrow().as_ref().map(|edit| edit.field.clone()) else {
            return;
        };
        // A click on the grid took the keyboard from the field; pointing gives it back.
        if field.currentEditor().is_none()
            && let Some(window) = field.window()
        {
            window.makeFirstResponder(Some(&field));
        }
        let Some(editor) = field.currentEditor() else {
            return;
        };
        let text = field.stringValue().to_string();
        let (start, end) = selection.rect();
        let reference = display::reference_text(&a1::reference(None, start, end));
        let span = span.unwrap_or_else(|| {
            let caret = utf16::byte_of(&text, editor.selectedRange().location);
            caret..caret
        });
        let range = NSRange::new(
            utf16::units_before(&text, span.start),
            utf16::units_before(&text[span.start..], span.end - span.start),
        );
        if let Some(edit) = self.edit.borrow_mut().as_mut() {
            edit.applying = true;
        }
        editor.replaceCharactersInRange_withString(range, &NSString::from_str(&reference));
        let placed = span.start..span.start + reference.len();
        let now = field.stringValue().to_string();
        editor.setSelectedRange(NSRange::new(utf16::units_before(&now, placed.end), 0));
        if let Some(edit) = self.edit.borrow_mut().as_mut() {
            edit.applying = false;
            edit.pending = Some(Pending {
                span: placed,
                selection,
            });
        }
        // The cells pointed at are brought into sight, or pointing below the fold is typing
        // blind; and drawn, outlined in their own colour.
        if let Some(view) = self.grid_view() {
            view.scrollRectToVisible(crate::grid_view::ns_rect(select::reveal(
                &self.grid.borrow(),
                selection,
                crate::grid_view::rect(view.visibleRect()),
            )));
            view.setNeedsDisplay(true);
        }
        self.refresh_assist();
        self.edit_changed();
    }

    /// Text typed by the user ends pointing: the reference stays where it was written, and the
    /// next arrow starts a new one only if a reference could go after what was typed.
    pub(crate) fn typed_over_pointing(&self) {
        let ended = match self.edit.borrow_mut().as_mut() {
            Some(edit) if !edit.applying => edit.pending.take().is_some(),
            _ => false,
        };
        if ended && let Some(view) = self.grid_view() {
            view.setNeedsDisplay(true);
        }
    }

    /// The cells being pointed at, for the grid to outline.
    pub fn pointed(&self) -> Option<Selection> {
        self.edit
            .borrow()
            .as_ref()
            .and_then(|edit| edit.pending.as_ref())
            .map(|pending| pending.selection)
    }

    /// Store what the editor holds and move `dir` — or, for a formula that will not parse, keep
    /// the edit open with the caret on the problem.
    fn commit(&self, dir: Option<Dir>) {
        let Some(field) = self.edit.borrow().as_ref().map(|edit| edit.field.clone()) else {
            return;
        };
        let text = field.stringValue().to_string();
        let (sheet, active) = (self.sheet.get(), self.selection.get().active);
        // Unchanged is not an edit: nothing is written, and nothing is marked changed.
        if self
            .app
            .input_text(sheet, active)
            .is_ok_and(|before| before == text)
        {
            self.end_edit();
            self.step(dir);
            return;
        }
        let input = match display::to_input(&text) {
            Ok(input) => input,
            Err(error) => {
                self.say(Some((&notice::bad_formula(&error.message), None)));
                if let Some(editor) = field.currentEditor() {
                    editor.setSelectedRange(NSRange::new(utf16::units_before(&text, error.at), 0));
                }
                return;
            }
        };
        match self.app.enter(sheet, active, &input, RecalcMode::Document) {
            Ok(outcome) => {
                self.end_edit();
                match outcome.recalc.filter(|recalc| recalc.spoiled > 0) {
                    Some(recalc) => self.say(Some((
                        &notice::recalc_skipped(recalc.spoiled),
                        Some(Action::RecalculateAnyway),
                    ))),
                    // `1.5` in a German document was read as one and a half: the core's
                    // sentence, on the banner.
                    None => match outcome.note(self.app.locale().as_ref()) {
                        Some(note) => {
                            let offer = self.app.entry_offer();
                            self.say(Some((&note, offer.map(|o| Action::Reread(o.label)))));
                        }
                        None => self.say(None),
                    },
                }
                self.step(dir);
            }
            // The core refused — a cell it cannot hold, a sheet that is gone — and says why in
            // its own words; the edit stays open so nothing typed is lost.
            Err(error) => self.say(Some((&error.to_string(), None))),
        }
    }

    /// Close the editor without storing anything, and give the keyboard back to the grid.
    fn end_edit(&self) {
        let ended = self.edit.borrow_mut().take();
        if let Some(edit) = &ended {
            edit.hint.removeFromSuperview();
            if edit.in_bar {
                // SAFETY: clearing the weak reference before its target goes.
                unsafe { edit.field.setDelegate(None) }
            } else {
                edit.field.removeFromSuperview();
            }
        }
        self.focus_grid();
        self.edit_changed();
    }

    /// Whether the edit open is in the formula bar.
    pub fn editing_in_bar(&self) -> bool {
        self.edit.borrow().as_ref().is_some_and(|edit| edit.in_bar)
    }

    /// One cell onward after a commit, the way Return and Tab go.
    fn step(&self, dir: Option<Dir>) {
        let Some(dir) = dir else { return };
        let next = select::apply(
            &self.app,
            self.sheet.get(),
            &self.grid.borrow(),
            self.selection.get(),
            GridAction::Move {
                motion: Motion::By(dir),
                extend: false,
            },
            1,
        );
        self.select(next);
    }

    /// The text being edited, or the active cell's own when nothing is — what the formula
    /// read-out follows.
    pub fn edit_text(&self) -> String {
        match self.edit.borrow().as_ref() {
            Some(edit) => edit.field.stringValue().to_string(),
            None => self
                .app
                .input_text(self.sheet.get(), self.selection.get().active)
                .unwrap_or_default(),
        }
    }

    /// Read what the editor holds and where its caret is, and say what to offer or which
    /// argument the caret is in — asked afresh on every change, never stored between them.
    pub fn refresh_assist(&self) {
        let Some(field) = self.edit.borrow().as_ref().map(|edit| edit.field.clone()) else {
            return;
        };
        let text = field.stringValue().to_string();
        let caret = field.currentEditor().map_or(text.len(), |editor| {
            utf16::byte_of(&text, editor.selectedRange().location)
        });
        let names: Vec<String> = self.app.names().into_iter().map(|(name, _)| name).collect();
        if let Some(edit) = self.edit.borrow_mut().as_mut() {
            edit.text_completion = if !text.starts_with('=') && caret == text.len() {
                self.app
                    .text_completion(self.sheet.get(), self.selection.get().active, &text)
            } else {
                None
            };
            edit.assist.refresh(&text, caret, &names);
        }
        self.show_hint();
    }

    /// The band under the editor, or none.
    fn show_hint(&self) {
        let edit = self.edit.borrow();
        let Some(edit) = edit.as_ref() else { return };
        let pieces = edit.text_completion.as_ref().map_or_else(
            || assist::band(&edit.assist, self.friendly.get()),
            |completion| {
                vec![
                    Piece {
                        text: completion.clone(),
                        ink: Ink::Strong,
                    },
                    Piece {
                        text: tr!("   Tab accepts").to_owned(),
                        ink: Ink::Muted,
                    },
                ]
            },
        );
        if pieces.is_empty() {
            edit.hint.setHidden(true);
            return;
        }
        edit.hint.setAttributedStringValue(&attributed(&pieces));
        let width = edit
            .hint
            .fittingSize()
            .width
            .max(edit.field.frame().size.width);
        let mut frame = edit.hint.frame();
        frame.size.width = width;
        edit.hint.setFrame(frame);
        edit.hint.setHidden(false);
    }

    /// Tab, an arrow or Esc with a list up: take the offer, step through the list, or close it.
    fn assist_reply(&self, reply: Reply) {
        let accepted = {
            let mut edit = self.edit.borrow_mut();
            let Some(edit) = edit.as_mut() else { return };
            match reply {
                Reply::Accept => edit
                    .assist
                    .accept()
                    .map(|taken| (edit.field.clone(), taken)),
                Reply::Step(by) => {
                    edit.assist.step(by);
                    None
                }
                Reply::Dismiss => {
                    edit.assist.dismiss();
                    None
                }
            }
        };
        if let Some((field, (span, with))) = accepted {
            let text = field.stringValue().to_string();
            let (_, caret) = assist::replaced(&text, span.clone(), &with);
            if let Some(editor) = field.currentEditor() {
                // Through the field editor rather than the field's value, so the replacement is
                // one step of the field's own undo.
                let range = NSRange::new(
                    utf16::units_before(&text, span.start),
                    utf16::units_before(&text[span.start..], span.end - span.start),
                );
                editor.replaceCharactersInRange_withString(range, &NSString::from_str(&with));
                let now = field.stringValue().to_string();
                editor.setSelectedRange(NSRange::new(utf16::units_before(&now, caret), 0));
            }
            self.refresh_assist();
            self.edit_changed();
            return;
        }
        self.show_hint();
    }

    /// View ▸ Friendly Formulas: the read-out and the band in plain English, or not.
    pub fn toggle_friendly(&self) {
        self.friendly.set(!self.friendly.get());
        self.show_hint();
        self.edit_changed();
    }

    /// View ▸ Explain Formula's text: the active cell's formula unfolded a call at a time, or why
    /// there is nothing to unfold.
    pub fn explanation(&self) -> String {
        let text = self
            .app
            .input_text(self.sheet.get(), self.selection.get().active)
            .unwrap_or_default();
        if !text.starts_with('=') {
            return tr!("The active cell holds no formula.").to_owned();
        }
        match grind_sheet::formula::friendly::explain(&text) {
            Ok(explained) => explained,
            Err(error) => notice::bad_formula(&error.message),
        }
    }

    /// Insert ▸ Function…'s choice written in: `NAME(` at the caret when a cell is being edited,
    /// or an edit of the active cell begun with `=NAME(` when not.
    pub fn insert_function(&self, at: usize) {
        let editing = self.is_editing();
        let Some(call) = assist::function_insert(at, editing) else {
            return;
        };
        if !editing {
            self.begin_edit(Seed::Text(call));
            return;
        }
        self.insert_at_caret(|_| call);
    }

    /// Put what `text` makes of the text before the caret there, in place of what is selected.
    fn insert_at_caret(&self, text: impl FnOnce(&str) -> String) {
        let Some(field) = self.edit.borrow().as_ref().map(|edit| edit.field.clone()) else {
            return;
        };
        if let Some(editor) = field.currentEditor() {
            let range = editor.selectedRange();
            let typed = field.stringValue().to_string();
            let text = text(&typed[..utf16::byte_of(&typed, range.location)]);
            editor.replaceCharactersInRange_withString(range, &NSString::from_str(&text));
            let caret = range.location + text.encode_utf16().count();
            editor.setSelectedRange(NSRange::new(caret, 0));
        }
        self.refresh_assist();
        self.edit_changed();
    }

    /// Today's date: in the active cell, or at the caret of the one being edited.
    pub fn insert_today(&self) {
        use grind_sheet::calendar;
        if self.is_editing() {
            self.insert_at_caret(calendar::today_after);
            return;
        }
        let (sheet, at) = (self.sheet.get(), self.selection.get().active);
        let today = calendar::Day::today().iso();
        let entered = self.app.enter(sheet, at, &today, RecalcMode::Document);
        let said = entered.err().map(|error| error.to_string());
        self.say(said.as_deref().map(|why| (why, None)));
    }

    /// Say a sentence in the banner, with a button when it offers one — or hide it.
    pub fn say(&self, said: Option<(&str, Option<Action>)>) {
        if let Some(banner) = self.banner.borrow().as_ref() {
            banner.say(said);
        }
    }

    /// The banner's button, whichever it is now.
    pub fn banner_pressed(&self) {
        let action = self.banner.borrow().as_ref().and_then(Banner::action);
        match action {
            Some(Action::RecalculateAnyway) => self.recalculate_anyway(),
            Some(Action::Undo) => {
                self.say(None);
                self.step_back(true);
            }
            Some(Action::FreezeHeader) => {
                self.say(None);
                let _ = grind_sheet::verbs::freeze_first_row(&self.app, self.sheet.get());
            }
            Some(Action::Reread(_)) => {
                self.say(None);
                if let Some(Err(error)) = self.app.take_entry_offer(RecalcMode::Document) {
                    self.say(Some((&error.to_string(), None)));
                }
            }
            None => {}
        }
    }

    /// Recalculate after all, and say what that did.
    pub fn recalculate_anyway(&self) {
        if let Some(pane) = self.me().upgrade() {
            crate::recalculating::recalculate(&pane);
        }
    }
}
