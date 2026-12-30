// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! *Pick a Date…*: `NSDatePicker`'s calendar in a popover under the cell. A click on a day enters
//! it, and so does Return once the arrows have moved to it.

use std::cell::Cell;
use std::rc::Weak;

use grind_core::tr;
use grind_sheet::calendar::Day;
use grind_sheet::{Pos, RecalcMode};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSButton, NSDatePicker, NSDatePickerElementFlags, NSDatePickerStyle,
    NSEventType, NSPopover, NSPopoverBehavior, NSView, NSViewController,
};
use objc2_foundation::{
    NSCalendar, NSCalendarIdentifierGregorian, NSDate, NSObjectProtocol, NSPoint, NSRect,
    NSRectEdge, NSSize, NSString, NSTimeZone,
};

use crate::grid_view::Pane;

const PAD: f64 = 12.0;
const BUTTON_H: f64 = 28.0;
const DAY: f64 = 86_400.0;

/// The calendar while it is open, and the cell it is for.
pub struct Held {
    pane: Weak<Pane>,
    sheet: usize,
    at: Pos,
    day: Cell<Day>,
    picker: Retained<NSDatePicker>,
    popover: Retained<NSPopover>,
}

// SAFETY: `NSObject` is the real superclass, and each `#[unsafe(method)]` below has the Rust types
// of its selector's Objective-C signature.
define_class!(
    /// The calendar's and its button's target. The pane keeps it.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindDatePopover"]
    #[ivars = Held]
    pub struct DatePopover;

    unsafe impl NSObjectProtocol for DatePopover {}

    impl DatePopover {
        /// Another day is selected: with the mouse it is the answer, with the arrows not yet.
        #[unsafe(method(dateMoved:))]
        fn moved(&self, _sender: Option<&AnyObject>) {
            let held = self.ivars();
            let day = shown(&held.picker);
            let before = held.day.replace(day);
            let clicked = NSApplication::sharedApplication(self.mtm())
                .currentEvent()
                .is_some_and(|event| {
                    matches!(
                        event.r#type(),
                        NSEventType::LeftMouseDown | NSEventType::LeftMouseUp
                    )
                });
            if clicked && day != before {
                self.enter();
            }
        }

        #[unsafe(method(dateChosen:))]
        fn chosen(&self, _sender: Option<&AnyObject>) {
            self.enter();
        }
    }
);

impl DatePopover {
    fn enter(&self) {
        let held = self.ivars();
        let input = shown(&held.picker).iso();
        held.popover.close();
        let Some(pane) = held.pane.upgrade() else {
            return;
        };
        let entered = (pane.app).enter(held.sheet, held.at, &input, RecalcMode::Document);
        let said = entered.err().map(|error| error.to_string());
        pane.say(said.as_deref().map(|why| (why, None)));
    }
}

/// The day the calendar has selected. It is kept in UTC, where a day is always as long.
fn shown(picker: &NSDatePicker) -> Day {
    let seconds = picker.dateValue().timeIntervalSince1970();
    Day::from_unix((seconds / DAY).floor() as i64)
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

/// Open the calendar for the cell `at` under `cell`, a rectangle of `view`. The caller keeps what
/// it is given for as long as the popover may be up.
pub fn open(
    pane: Weak<Pane>,
    sheet: usize,
    at: Pos,
    day: Day,
    view: &NSView,
    cell: NSRect,
) -> Retained<DatePopover> {
    let mtm = view.mtm();
    let picker = NSDatePicker::new(mtm);
    picker.setDatePickerStyle(NSDatePickerStyle::ClockAndCalendar);
    picker.setDatePickerElements(NSDatePickerElementFlags::YearMonthDay);
    picker.setBordered(false);
    picker.setDrawsBackground(false);
    // SAFETY: a constant string of Foundation's.
    let gregorian = unsafe { NSCalendarIdentifierGregorian };
    picker.setCalendar(NSCalendar::calendarWithIdentifier(gregorian).as_deref());
    picker.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
    picker.setDateValue(&NSDate::dateWithTimeIntervalSince1970(
        day.unix() as f64 * DAY,
    ));
    let size = picker.fittingSize();
    let above = PAD + BUTTON_H + PAD;
    picker.setFrame(rect(PAD, above, size.width, size.height));

    let popover = NSPopover::new(mtm);
    let target: Retained<DatePopover> = {
        let this = DatePopover::alloc(mtm).set_ivars(Held {
            pane,
            sheet,
            at,
            day: Cell::new(day),
            picker: picker.clone(),
            popover: popover.clone(),
        });
        // SAFETY: `init` is `NSObject`'s designated initialiser.
        unsafe { msg_send![super(this), init] }
    };
    // SAFETY: the target answers both actions, and the pane keeps it while the popover is up.
    let set = unsafe {
        picker.setTarget(Some(&target));
        picker.setAction(Some(sel!(dateMoved:)));
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(tr!("Set")),
            Some(&target),
            Some(sel!(dateChosen:)),
            mtm,
        )
    };
    set.setKeyEquivalent(&NSString::from_str("\r"));
    set.setFrame(rect(PAD, PAD, size.width, BUTTON_H));

    let whole = NSSize::new(size.width + 2.0 * PAD, above + size.height + PAD);
    let content = NSView::initWithFrame(
        NSView::alloc(mtm),
        rect(0.0, 0.0, whole.width, whole.height),
    );
    content.addSubview(&picker);
    content.addSubview(&set);
    let controller = NSViewController::new(mtm);
    controller.setView(&content);
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(whole);
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.showRelativeToRect_ofView_preferredEdge(cell, view, NSRectEdge::MaxY);
    if let Some(window) = picker.window() {
        window.makeFirstResponder(Some(&picker));
    }
    target
}
