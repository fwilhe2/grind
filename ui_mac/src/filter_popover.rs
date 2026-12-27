// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a filter button opens: a popover with a search field over the column's values, a tick
//! each, and Clear and Apply. What is listed, ticked and kept is `grind_sheet::filter::Picker`'s.

use std::cell::{Cell, RefCell};
use std::rc::Weak;

use grind_core::{tr, tr_n};
use grind_sheet::Filter;
use grind_sheet::filter::{Picker, Ticked};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSButton, NSColor, NSControl, NSControlStateValueMixed, NSControlStateValueOff,
    NSControlStateValueOn, NSControlTextEditingDelegate, NSFont, NSLineBreakMode, NSPopover,
    NSPopoverBehavior, NSScrollView, NSSearchField, NSTextField, NSTextFieldDelegate, NSTextView,
    NSView, NSViewController,
};
use objc2_foundation::{
    NSNotification, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString,
};

use crate::grid_view::Pane;

const WIDTH: f64 = 260.0;
const PAD: f64 = 12.0;
const GAP: f64 = 8.0;
const ROW_H: f64 = 20.0;
const LIST_H: f64 = 240.0;
const BUTTON_H: f64 = 28.0;

struct Parts {
    popover: Retained<NSPopover>,
    search: Retained<NSSearchField>,
    all: Retained<NSButton>,
    scroll: Retained<NSScrollView>,
    /// How many values there was no room for.
    more: Retained<NSTextField>,
    /// *Add to what is shown*, there only when a search has something to add to.
    add: Retained<NSButton>,
    apply: Retained<NSButton>,
}

/// One field's list while it is open: the pane and its controls.
pub struct Held {
    pane: Weak<Pane>,
    sheet: Cell<usize>,
    picker: RefCell<Picker>,
    parts: RefCell<Option<Parts>>,
}

// SAFETY: `NSObject` is the real superclass, each `#[unsafe(method)]` below has the Rust types of
// its selector's Objective-C signature, and each delegate method is the protocol's own.
define_class!(
    /// The popover's controls' target, and its search field's delegate. The pane keeps it.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindFilterPopover"]
    #[ivars = Held]
    pub struct FilterPopover;

    unsafe impl NSObjectProtocol for FilterPopover {}

    unsafe impl NSControlTextEditingDelegate for FilterPopover {
        #[unsafe(method(controlTextDidChange:))]
        fn typed(&self, _notification: &NSNotification) {
            let typed = self.with(|parts| parts.search.stringValue().to_string());
            self.ivars()
                .picker
                .borrow_mut()
                .search(&typed.unwrap_or_default());
            self.list();
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, _control: &NSControl, _text: &NSTextView, selector: Sel) -> bool {
            match selector.name().to_str().unwrap_or_default() {
                "insertNewline:" => self.finish(Picker::apply),
                "cancelOperation:" => self.close(),
                "moveDown:" => self.enter_list(),
                _ => return false.into(),
            }
            true
        }
    }

    unsafe impl NSTextFieldDelegate for FilterPopover {}

    impl FilterPopover {
        #[unsafe(method(filterTicked:))]
        fn ticked(&self, sender: &NSButton) {
            if let Ok(at) = usize::try_from(sender.tag()) {
                let on = sender.state() == NSControlStateValueOn;
                self.ivars().picker.borrow_mut().tick(at, on);
            }
            self.settle();
        }

        /// A click on the mixed box ticks everything; the state AppKit moved it to is ignored.
        #[unsafe(method(filterAll:))]
        fn all(&self, _sender: Option<&AnyObject>) {
            {
                let mut picker = self.ivars().picker.borrow_mut();
                let on = picker.ticked() != Ticked::All;
                picker.tick_all(on);
            }
            self.list();
        }

        #[unsafe(method(filterAdd:))]
        fn add(&self, sender: &NSButton) {
            let on = sender.state() == NSControlStateValueOn;
            self.ivars().picker.borrow_mut().add(on);
        }

        #[unsafe(method(filterClear:))]
        fn clear(&self, _sender: Option<&AnyObject>) {
            self.finish(|picker| Some(picker.clear()));
        }

        #[unsafe(method(filterApply:))]
        fn apply(&self, _sender: Option<&AnyObject>) {
            self.finish(Picker::apply);
        }
    }
);

impl FilterPopover {
    fn with<T>(&self, f: impl FnOnce(&Parts) -> T) -> Option<T> {
        self.ivars().parts.borrow().as_ref().map(f)
    }

    fn close(&self) {
        self.with(|parts| parts.popover.close());
    }

    /// The keyboard goes from the search field to the first value.
    fn enter_list(&self) {
        self.with(|parts| {
            let first =
                (parts.scroll.documentView()).and_then(|list| list.subviews().firstObject());
            if let (Some(window), Some(first)) = (parts.search.window(), first) {
                window.makeFirstResponder(Some(&first));
            }
        });
    }

    /// Close with the filter `make` makes, one undo step, or stay open when it makes none.
    fn finish(&self, make: impl FnOnce(&Picker) -> Option<Filter>) {
        let held = self.ivars();
        let next = make(&held.picker.borrow());
        let Some(next) = next else { return };
        self.close();
        if let Some(pane) = held.pane.upgrade()
            && let Err(error) = pane.app.set_filter(held.sheet.get(), Some(next))
        {
            pane.say(Some((&error.to_string(), None)));
        }
    }

    /// Draw the rows the picker lists, a check box each, from the top.
    fn list(&self) {
        let mtm = self.mtm();
        let picker = self.ivars().picker.borrow();
        let rows = picker.rows().count();
        let height = (rows as f64 * ROW_H).max(LIST_H);
        let width = WIDTH - 2.0 * PAD - 4.0;
        let list = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, width, height));
        for (index, row) in picker.rows().enumerate() {
            let check = check(row.label, sel!(filterTicked:), self, mtm);
            check.setTag(row.at as isize);
            check.setState(if row.ticked {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            let y = height - (index as f64 + 1.0) * ROW_H;
            check.setFrame(rect(4.0, y, width - 4.0, ROW_H));
            list.addSubview(&check);
        }
        let more = picker.unlisted();
        self.with(|parts| {
            parts.scroll.setDocumentView(Some(&list));
            list.scrollPoint(NSPoint::new(0.0, height));
            parts.more.setHidden(more == 0);
            parts.more.setStringValue(&NSString::from_str(&tr_n!(
                "{count} more value, search to find it",
                "{count} more values, search to find them",
                more
            )));
            parts.add.setHidden(!picker.can_add());
        });
        drop(picker);
        self.settle();
    }

    /// Select All as the rows are, and no Apply with nothing ticked, which would hide every row.
    fn settle(&self) {
        let picker = self.ivars().picker.borrow();
        let ticked = picker.ticked();
        self.with(|parts| {
            parts.all.setAllowsMixedState(ticked == Ticked::Some);
            parts.all.setState(match ticked {
                Ticked::All => NSControlStateValueOn,
                Ticked::Some => NSControlStateValueMixed,
                Ticked::None => NSControlStateValueOff,
            });
            parts.apply.setEnabled(picker.can_apply());
        });
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn check(
    title: &str,
    action: Sel,
    target: &FilterPopover,
    mtm: MainThreadMarker,
) -> Retained<NSButton> {
    let title = NSString::from_str(title);
    // SAFETY: the target answers `action`, and the pane keeps it while the popover is up.
    let check = unsafe {
        NSButton::checkboxWithTitle_target_action(&title, Some(target), Some(action), mtm)
    };
    check.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    check
}

/// Open the list of `picker`'s field under `button`, a rectangle of `view`. The caller keeps what
/// it is given for as long as the popover may be up.
pub fn open(
    pane: Weak<Pane>,
    sheet: usize,
    picker: Picker,
    view: &NSView,
    button: NSRect,
) -> Retained<FilterPopover> {
    let mtm = view.mtm();
    let (typed, hint) = (picker.typed(), picker.hint());
    let target: Retained<FilterPopover> = {
        let this = FilterPopover::alloc(mtm).set_ivars(Held {
            pane,
            sheet: Cell::new(sheet),
            picker: RefCell::new(picker),
            parts: RefCell::new(None),
        });
        // SAFETY: `init` is `NSObject`'s designated initialiser.
        unsafe { msg_send![super(this), init] }
    };
    let inner = WIDTH - 2.0 * PAD;
    // Bottom up: the buttons, Add, how many more, the list, Select All, the search field.
    let push = |title: &str, action: Sel, x: f64| {
        let title = NSString::from_str(title);
        // SAFETY: the target answers `action`, and the pane keeps it while the popover is up.
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(&title, Some(&target), Some(action), mtm)
        };
        button.setFrame(rect(x, PAD, (inner - GAP) / 2.0, BUTTON_H));
        button
    };
    let clear = push(tr!("Clear"), sel!(filterClear:), PAD);
    let apply = push(
        tr!("Apply"),
        sel!(filterApply:),
        PAD + f64::midpoint(inner, GAP),
    );
    let mut y = PAD + BUTTON_H + GAP;
    let add = check(tr!("Add to What Is Shown"), sel!(filterAdd:), &target, mtm);
    add.setFrame(rect(PAD, y, inner, ROW_H));
    y += ROW_H;
    let more = NSTextField::labelWithString(&NSString::from_str(""), mtm);
    more.setFrame(rect(PAD, y, inner, ROW_H));
    more.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    more.setTextColor(Some(&NSColor::secondaryLabelColor()));
    y += ROW_H + GAP / 2.0;
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(PAD, y, inner, LIST_H));
    scroll.setHasVerticalScroller(true);
    scroll.setDrawsBackground(false);
    y += LIST_H + GAP;
    let all = check(tr!("Select All"), sel!(filterAll:), &target, mtm);
    all.setFrame(rect(PAD + 4.0, y, inner - 4.0, ROW_H));
    y += ROW_H + GAP;
    let search = NSSearchField::initWithFrame(NSSearchField::alloc(mtm), rect(PAD, y, inner, 24.0));
    search.setPlaceholderString(Some(&NSString::from_str(&hint)));
    search.setStringValue(&NSString::from_str(&typed));
    y += 24.0 + PAD;

    let content = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, WIDTH, y));
    for view in [
        &*search as &NSView,
        &all,
        &scroll,
        &more,
        &add,
        &clear,
        &apply,
    ] {
        content.addSubview(view);
    }
    let delegate: &ProtocolObject<dyn NSTextFieldDelegate> = ProtocolObject::from_ref(&*target);
    // SAFETY: the delegate is a weak reference, and the pane keeps it while the popover is up.
    unsafe {
        let field: &NSTextField = &search;
        field.setDelegate(Some(delegate));
    }
    let controller = NSViewController::new(mtm);
    controller.setView(&content);
    let popover = NSPopover::new(mtm);
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(NSSize::new(WIDTH, y));
    popover.setBehavior(NSPopoverBehavior::Transient);
    *target.ivars().parts.borrow_mut() = Some(Parts {
        popover: popover.clone(),
        search: search.clone(),
        all,
        scroll,
        more,
        add,
        apply,
    });
    target.list();
    popover.showRelativeToRect_ofView_preferredEdge(button, view, NSRectEdge::MaxY);
    if let Some(window) = search.window() {
        window.makeFirstResponder(Some(&search));
    }
    target
}
