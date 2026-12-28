// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The titlebar accessory: the name box, the formula read-out and the status read-out — *where*
//! and *what* (decision 3). An `NSTitlebarAccessoryViewController` at the title bar's bottom edge,
//! so it takes on the window's material and, on macOS 26, its Liquid Glass.
//!
//! The formula read-out shows the active cell as it would be typed back in, or what the editor
//! holds while one is open; clicked, it is an editor — `FormulaBar` opens the cell's edit here, or
//! carries an open one into it. The name box and status read-out are `grind_sheet::place`'s words:
//! a name over exactly the selection or the active cell's address, and **typing a place into it
//! goes there** (`g20`, `Data.B2:C9`, a defined name) through `place::locate`; the status says
//! nothing for one cell and the sum, count and average for more.

use grind_core::tr;
use std::rc::{Rc, Weak};

use grind_sheet::place;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBeep, NSButton, NSColor, NSLayoutAttribute, NSMenuItem,
    NSPopUpButton, NSTextAlignment, NSTextField, NSTitlebarAccessoryViewController, NSView,
    NSWindow,
};
use objc2_foundation::{NSArray, NSObject, NSPoint, NSRect, NSSize, NSString};

use crate::grid_view::Pane;
use crate::menu::{Command, Item, Menu, Role, command};

/// The status bar's arithmetic, Control-clicked.
static TOTALS: Menu = Menu {
    title: "Totals",
    role: Role::Plain,
    items: &[
        command("Copy the Selection's Total", None, Command::CopyTotal),
        Item::Separator,
        command(
            "Insert Sum Below",
            None,
            Command::InsertTotal(grind_sheet::inspect::Total::Sum),
        ),
        command(
            "Insert Count Below",
            None,
            Command::InsertTotal(grind_sheet::inspect::Total::Count),
        ),
        command(
            "Insert Average Below",
            None,
            Command::InsertTotal(grind_sheet::inspect::Total::Average),
        ),
    ],
};

/// The bar's height, the name box's width — room for `AA1048576` or a short name — and the
/// status read-out's, room for a sum, a count and an average and then the number spelling
/// (`1.234,5 · de-DE`).
const BAR_H: f64 = 30.0;
const NAME_W: f64 = 120.0;
const STATUS_W: f64 = 400.0;
/// The spelling-language picker's width — `🇵🇹  Português`, the longest row, and its arrows.
const PICK_W: f64 = 210.0;

// SAFETY: `NSObject` is the real superclass and each `#[unsafe(method)]` below has the Rust types
// of its selector's Objective-C signature.
define_class!(
    /// The name box's target: what Return in the box does. A control holds its target weakly, so
    /// the pane keeps this alive.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindNameBox"]
    #[ivars = Weak<Pane>]
    pub struct NameBox;

    impl NameBox {
        /// Go where the box says, or put back what it said: a place this sheet does not have is
        /// not a place to move to.
        #[unsafe(method(nameBoxEntered:))]
        fn entered(&self, sender: &AnyObject) {
            let (Some(pane), Some(field)) = (
                self.ivars().upgrade(),
                sender.downcast_ref::<NSTextField>(),
            ) else {
                return;
            };
            let text = field.stringValue().to_string();
            if let Some(selection) = place::locate(&pane.app, pane.sheet.get(), &text) {
                pane.select(selection);
                // Back to the grid, where the next key belongs.
                pane.focus_grid();
            } else {
                NSBeep();
                let shown = place::name_box(&pane.app, pane.sheet.get(), pane.selection.get());
                field.setStringValue(&NSString::from_str(&shown));
            }
        }
    }
);

// SAFETY: `NSObject` is the real superclass and each `#[unsafe(method)]` below has the Rust types
// of its selector's Objective-C signature.
define_class!(
    /// The spelling picker's target: a row chosen is a setting chosen, remembered for every
    /// spreadsheet as Settings does.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindSpellingPicker"]
    #[ivars = Weak<dyn SpellingHost>]
    pub struct SpellingPicker;

    impl SpellingPicker {
        #[unsafe(method(spellingPicked:))]
        fn picked(&self, sender: &AnyObject) {
            let (Some(pane), Some(popup)) = (
                self.ivars().upgrade(),
                sender.downcast_ref::<NSPopUpButton>(),
            ) else {
                return;
            };
            let Some(setting) = usize::try_from(popup.indexOfSelectedItem())
                .ok()
                .and_then(|at| grind_spell::Setting::ALL.get(at))
            else {
                return;
            };
            pane.choose_spelling(*setting, self.mtm());
        }
    }
);

/// What the spelling picker answers to — the grid's pane and the page's alike, so one picker
/// serves both windows.
pub trait SpellingHost {
    /// Choose a setting, remember it, and apply it.
    fn choose_spelling(&self, setting: grind_spell::Setting, mtm: MainThreadMarker);
    /// Keep the picker, so a choice made elsewhere (the Edit menu) shows in it too, and the
    /// target the picker holds only weakly.
    fn hold_spelling_picker(&self, picker: &Retained<NSPopUpButton>, target: Retained<NSObject>);
}

impl SpellingHost for Pane {
    fn choose_spelling(&self, setting: grind_spell::Setting, mtm: MainThreadMarker) {
        self.set_spelling(setting, mtm);
    }

    fn hold_spelling_picker(&self, picker: &Retained<NSPopUpButton>, target: Retained<NSObject>) {
        self.set_spelling_picker(picker);
        self.keep(target);
    }
}

/// The spelling picker: `Spelling: Deutsch` in an `NSPopUpButton`, whose closed button is the
/// chosen row and so has to say what language it is about, at `frame`, answering to `host`.
pub fn spelling_picker<H: SpellingHost + 'static>(
    host: &Rc<H>,
    frame: NSRect,
    mtm: MainThreadMarker,
) -> Retained<NSPopUpButton> {
    let picker = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), frame, false);
    let rows: Vec<Retained<NSString>> = grind_spell::Setting::ALL
        .iter()
        .map(|setting| {
            let row = tr!("Spelling: {language}", language = setting.label());
            NSString::from_str(&row)
        })
        .collect();
    picker.addItemsWithTitles(&NSArray::from_retained_slice(&rows));
    // For every other setting about languages; the picker is put back once Settings closes.
    if let Some(menu) = picker.menu() {
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let more = Some(Command::Languages);
        menu.addItem(&crate::spelling::item(tr!("Languages…"), more, mtm));
    }
    picker.setBordered(false);
    picker.setToolTip(Some(&NSString::from_str(tr!(
        "Which language spelling is checked in"
    ))));
    picker.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
    let weak: Weak<dyn SpellingHost> = Rc::downgrade(host) as Weak<dyn SpellingHost>;
    let chooser: Retained<SpellingPicker> = {
        let this = SpellingPicker::alloc(mtm).set_ivars(weak);
        // SAFETY: `init` is `NSObject`'s designated initialiser.
        unsafe { msg_send![super(this), init] }
    };
    // SAFETY: the target answers the action's selector and outlives the control: the host
    // keeps it, for the name box's reason.
    unsafe {
        picker.setTarget(Some(&chooser));
        picker.setAction(Some(sel!(spellingPicked:)));
    }
    host.hold_spelling_picker(&picker, chooser.into_super());
    picker
}

/// The page's titlebar accessory: only the spelling picker, at the right — a text window has no
/// name box or read-out, and this is where the grid's picker sits, so the two windows answer
/// *which language* in the same place.
pub fn attach_page(
    window: &NSWindow,
    pane: &Rc<crate::page_view::TextPane>,
    mtm: MainThreadMarker,
) {
    let width = window.frame().size.width;
    let bar = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, width, BAR_H));
    bar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    let picker = spelling_picker(pane, rect(width - PICK_W - 8.0, 3.0, PICK_W, 24.0), mtm);
    bar.addSubview(&picker);
    let controller = NSTitlebarAccessoryViewController::new(mtm);
    controller.setView(&bar);
    controller.setLayoutAttribute(NSLayoutAttribute::Bottom);
    window.addTitlebarAccessoryViewController(&controller);
}

// SAFETY: `NSTextField` is the real superclass and each `#[unsafe(method)]` below has the Rust
// types of its selector's Objective-C signature.
define_class!(
    /// The formula bar: a read-out of the active cell at rest, and an editor of it once clicked —
    /// the same edit the cell editor is (`editor.rs`), in this field rather than over the cell.
    #[unsafe(super(NSTextField))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindFormulaBar"]
    #[ivars = Weak<Pane>]
    pub struct FormulaBar;

    impl FormulaBar {
        /// Taking the keyboard begins the edit: the cell's own text put in first, so what the
        /// field starts editing is the formula and not its plain-English reading.
        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let pane = self.ivars().upgrade();
            if let Some(pane) = &pane {
                pane.begin_bar_edit(self);
            }
            // SAFETY: the superclass's own method, with its own signature.
            let took: bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            if let (true, Some(pane)) = (took, pane) {
                pane.bar_took_keyboard();
            }
            took
        }
    }
);

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

/// Put the name box and the read-out under `window`'s title, answering to `pane`.
pub fn attach(window: &NSWindow, pane: &Rc<Pane>, mtm: MainThreadMarker) {
    let width = window.frame().size.width;
    let bar = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, width, BAR_H));
    bar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);

    let name = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    name.setFrame(rect(8.0, 4.0, NAME_W, 22.0));
    let target: Retained<NameBox> = {
        let this = NameBox::alloc(mtm).set_ivars(Rc::downgrade(pane));
        // SAFETY: `init` is `NSObject`'s designated initialiser.
        unsafe { msg_send![super(this), init] }
    };
    // SAFETY: the target answers the action's selector, and outlives the field (the pane keeps
    // it for as long as its views exist).
    unsafe {
        name.setTarget(Some(&target));
        name.setAction(Some(sel!(nameBoxEntered:)));
    }
    bar.addSubview(&name);
    pane.set_name_box(&name);

    let formula: Retained<FormulaBar> = {
        let this = FormulaBar::alloc(mtm).set_ivars(Rc::downgrade(pane));
        // SAFETY: `initWithFrame:` is `NSTextField`'s designated initialiser.
        unsafe {
            msg_send![super(this), initWithFrame: rect(
                NAME_W + 16.0,
                4.0,
                (width - NAME_W - STATUS_W - PICK_W - 40.0).max(0.0),
                22.0,
            )]
        }
    };
    // A label to look at, and a field to click into.
    formula.setBezeled(false);
    formula.setDrawsBackground(false);
    formula.setEditable(true);
    formula.setSelectable(true);
    formula.setPlaceholderString(Some(&NSString::from_str(tr!("Click to edit the cell"))));
    formula.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    bar.addSubview(&formula);

    // The arithmetic is a button: pressed, it copies the total; its menu writes totals in.
    // SAFETY: a nil target sends the action down the responder chain, which ends at the
    // application's delegate; the selector takes one sender.
    let status = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(""),
            None,
            Some(crate::app::selector(crate::menu::COMMAND_SELECTOR)),
            mtm,
        )
    };
    status.setTag(Command::CopyTotal.tag());
    status.setBordered(false);
    status.setFrame(rect(width - STATUS_W - PICK_W - 16.0, 5.0, STATUS_W, 20.0));
    status.setAlignment(NSTextAlignment::Right);
    status.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    status.setToolTip(Some(&NSString::from_str(tr!(
        "Click to copy the total; Control-click to insert totals below"
    ))));
    // SAFETY: the menu is a fresh one the button retains; its items' nil targets go down the
    // responder chain as the main menu's do.
    unsafe { status.setMenu(Some(&crate::app::context_menu(&TOTALS, mtm))) };
    status.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
    bar.addSubview(&status);

    // Beside the read-out and its number spelling, which language spelling is checked in.
    let picker = spelling_picker(pane, rect(width - PICK_W - 8.0, 3.0, PICK_W, 24.0), mtm);
    bar.addSubview(&picker);

    let controller = NSTitlebarAccessoryViewController::new(mtm);
    controller.setView(&bar);
    controller.setLayoutAttribute(NSLayoutAttribute::Bottom);
    window.addTitlebarAccessoryViewController(&controller);

    pane.keep(target.into_super());
    // What the read-out says — except while the edit is in the bar itself, whose text is the
    // edit's and must not be written over under its caret.
    let reading = Rc::downgrade(pane);
    pane.listen_text(move |text| {
        if !reading.upgrade().is_some_and(|pane| pane.editing_in_bar()) {
            formula.setStringValue(&NSString::from_str(text));
        }
    });
    let weak = Rc::downgrade(pane);
    pane.listen(move |selection| {
        let Some(pane) = weak.upgrade() else { return };
        let sheet = pane.sheet.get();
        name.setStringValue(&NSString::from_str(&place::name_box(
            &pane.app, sheet, selection,
        )));
        // The arithmetic, then how the document spells a number — `1.234,5 · de-DE` — so
        // which sign is the decimal one is never a guess.
        status.setTitle(&NSString::from_str(&place::status_and_numbers(
            &pane.app, sheet, selection,
        )));
    });
}
