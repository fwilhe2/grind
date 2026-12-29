// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The data bars of the selected cells in a popover beside them: the colours as small bars, and a
//! control for everything else. Every choice is made in the document at once, so the cells are the
//! preview; which cells they are is [`BarChoice`]'s to say.

use std::cell::RefCell;
use std::rc::Weak;

use grind_core::{said, tr};
use grind_sheet::{App, BarAxis, BarChoice, BarEnd, BarSide, DataBar};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSButtonType, NSColor, NSColorWell, NSColorWellStyle,
    NSControlStateValueOff, NSControlStateValueOn, NSControlTextEditingDelegate, NSFont,
    NSGraphicsContext, NSLineBreakMode, NSPopUpButton, NSPopover, NSPopoverBehavior, NSRectFill,
    NSTextField, NSTextFieldDelegate, NSView, NSViewController,
};
use objc2_foundation::{
    NSNotification, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString,
};

use crate::formatting::hex;
use crate::grid_view::{Pane, palette, rgb};
use crate::metrics::{BASE_PT, CoreText};
use crate::ops::Op;
use crate::render;
use crate::sheet::geom::Rect;
use crate::toolbar::ns_color;

const WIDTH: f64 = 348.0;
const PAD: f64 = 16.0;
const INNER: f64 = WIDTH - 2.0 * PAD;
const GAP: f64 = 8.0;
const TILE_W: f64 = (INNER - 2.0 * GAP) / 3.0;
const TILE_H: f64 = 42.0;
const CHECK_H: f64 = 24.0;
const ROW_H: f64 = 32.0;
const FIELD_H: f64 = 24.0;
/// Where a row's control starts, after its label.
const CONTROL_X: f64 = PAD + 128.0;
const CONTROL_W: f64 = WIDTH - PAD - CONTROL_X;
const VALUE_W: f64 = 64.0;

const SIDES: [BarSide; 2] = [BarSide::Shortest, BarSide::Longest];

/// The fields, by their tags: the ends' values, the lengths, and the cells.
const VALUES: usize = 0;
const LENGTHS: usize = 2;
const RANGE: usize = 4;
/// The check boxes, by theirs.
const GRADIENT: usize = 0;
const NUMBER: usize = 1;
const TOGETHER: usize = 2;
/// The pop-up buttons, by theirs: the two ends first.
const AXIS: usize = 2;
/// The well of negative numbers; the other one's tag is 0.
const NEGATIVE: isize = 1;

// SAFETY: `NSButton` is the real superclass, and each `#[unsafe(method)]` below has the Rust types
// of its selector's Objective-C signature.
define_class!(
    /// One colour, drawn as the bars it would make. A radio button to everything but the eye.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindBarTile"]
    #[ivars = (&'static str, RefCell<DataBar>)]
    struct BarTile;

    unsafe impl NSObjectProtocol for BarTile {}

    impl BarTile {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let size = self.bounds().size;
            let chosen = self.state() == NSControlStateValueOn;
            let (color, look) = self.ivars();
            let ops = tile(&look.borrow(), color, (size.width, size.height), chosen);
            if let Some(context) = NSGraphicsContext::currentContext() {
                render::draw(&context.CGContext(), &ops, &CoreText::new(BASE_PT));
            }
        }

        #[unsafe(method(drawFocusRingMask))]
        fn focus_ring(&self) {
            NSRectFill(self.bounds());
        }

        #[unsafe(method(focusRingMaskBounds))]
        fn focus_ring_bounds(&self) -> NSRect {
            self.bounds()
        }
    }
);

/// A tile `w` by `h`: three bars on the sheet's own ground, in a frame that says it is chosen.
fn tile(look: &DataBar, color: &str, (w, h): (f64, f64), chosen: bool) -> Vec<Op> {
    let colors = palette();
    let frame = if chosen { colors.accent } else { colors.grid };
    let line = if chosen { 2.0 } else { 1.0 };
    let mut ops = vec![
        rounded(Rect::new(0.0, 0.0, w, h), 6.0, frame),
        rounded(
            Rect::new(line, line, w - 2.0 * line, h - 2.0 * line),
            6.0 - line,
            colors.page,
        ),
    ];
    let row = (h - 10.0) / 3.0;
    for (at, bar) in look.sample(color).iter().enumerate() {
        let cell = [6.0, 5.0 + at as f64 * row, w - 12.0, row];
        let fills = bar.paint(cell, colors.page, colors.ink, 1.0).fills(1.0);
        ops.extend(fills.into_iter().map(|([x, y, w, h], color)| Op::Fill {
            rect: Rect::new(x, y, w, h),
            color,
        }));
    }
    ops
}

fn rounded(rect: Rect, radius: f64, color: grind_core::color::Rgb) -> Op {
    let corners = [
        (rect.right() - radius, rect.y + radius, -90.0),
        (rect.right() - radius, rect.bottom() - radius, 0.0),
        (rect.x + radius, rect.bottom() - radius, 90.0),
        (rect.x + radius, rect.y + radius, 180.0),
    ];
    let points = corners.into_iter().flat_map(|(x, y, from)| {
        (0..=6).map(move |step| {
            let (sin, cos) = f64::to_radians(from + 15.0 * f64::from(step)).sin_cos();
            (x + radius * cos, y + radius * sin)
        })
    });
    Op::Path {
        points: points.collect(),
        fill: Some(color),
        stroke: None,
    }
}

struct Parts {
    popover: Retained<NSPopover>,
    cells: Retained<NSTextField>,
    tiles: Vec<Retained<BarTile>>,
    checks: Vec<Retained<NSButton>>,
    wells: [Retained<NSColorWell>; 2],
    lists: Vec<Retained<NSPopUpButton>>,
    fields: Vec<Retained<NSTextField>>,
    /// Why the last choice was not made.
    wrong: Retained<NSTextField>,
    remove: Retained<NSButton>,
}

pub struct Held {
    pane: Weak<Pane>,
    choice: RefCell<BarChoice>,
    /// What each field held when it was filled in, to know a typed one by.
    filled: RefCell<Vec<String>>,
    parts: RefCell<Option<Parts>>,
}

// SAFETY: `NSObject` is the real superclass, each `#[unsafe(method)]` below has the Rust types of
// its selector's Objective-C signature, and the delegate method is the protocol's own.
define_class!(
    /// The controls' target, and the fields' delegate. The pane keeps it.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindBarsPopover"]
    #[ivars = Held]
    pub struct BarsPopover;

    unsafe impl NSObjectProtocol for BarsPopover {}

    unsafe impl NSControlTextEditingDelegate for BarsPopover {
        /// Return, Tab and a click elsewhere all end a field's editing.
        #[unsafe(method(controlTextDidEndEditing:))]
        fn ended(&self, _notification: &NSNotification) {
            self.typed();
        }
    }

    unsafe impl NSTextFieldDelegate for BarsPopover {}

    impl BarsPopover {
        #[unsafe(method(barsColor:))]
        fn color(&self, sender: &NSButton) {
            if let Some((_, color, _)) = DataBar::COLORS.get(tag(sender.tag())) {
                self.change(|bar| bar.set_color(*color));
            }
        }

        #[unsafe(method(barsWell:))]
        fn well(&self, sender: &NSColorWell) {
            let color = hex(rgb(&sender.color()));
            if sender.tag() == NEGATIVE {
                self.change(|bar| bar.negative = Some(color.clone()));
            } else {
                self.change(|bar| bar.set_color(color.clone()));
            }
        }

        #[unsafe(method(barsCheck:))]
        fn check(&self, sender: &NSButton) {
            let on = sender.state() == NSControlStateValueOn;
            match tag(sender.tag()) {
                GRADIENT => self.change(|bar| bar.gradient = on),
                NUMBER => self.change(|bar| bar.show_value = on),
                _ => self.apply(|app, choice| choice.together(app, on)),
            }
        }

        #[unsafe(method(barsList:))]
        fn list(&self, sender: &NSPopUpButton) {
            let (list, row) = (tag(sender.tag()), tag(sender.indexOfSelectedItem()));
            if list == AXIS {
                let axis = BarAxis::ALL.get(row).copied().unwrap_or(BarAxis::Automatic);
                self.change(|bar| bar.axis = axis);
            } else if let Some(end) = BarEnd::first(row, SIDES[list]) {
                self.change(|bar| *side(bar, list) = end.clone());
            } else {
                // A formula is there once it is typed.
                let field = self.with(|parts| parts.fields[VALUES + list].clone());
                if let Some(field) = field {
                    field.setEnabled(true);
                    field.setStringValue(&NSString::from_str("="));
                    if let Some(window) = field.window() {
                        window.makeFirstResponder(Some(&field));
                    }
                }
            }
        }

        #[unsafe(method(barsRemove:))]
        fn remove(&self, _sender: Option<&AnyObject>) {
            self.apply(|app, choice| choice.remove(app));
            let popover = self.with(|parts| parts.popover.clone());
            if let Some(popover) = popover {
                popover.close();
            }
        }
    }
);

fn tag(tag: isize) -> usize {
    usize::try_from(tag).unwrap_or(0)
}

fn side(bar: &mut DataBar, at: usize) -> &mut BarEnd {
    if at == 0 {
        &mut bar.ends.0
    } else {
        &mut bar.ends.1
    }
}

impl BarsPopover {
    fn with<T>(&self, f: impl FnOnce(&Parts) -> T) -> Option<T> {
        self.ivars().parts.borrow().as_ref().map(f)
    }

    fn change(&self, change: impl Fn(&mut DataBar)) {
        self.apply(|app, choice| choice.change(app, change));
    }

    /// Do `act`, and show what the document has then, or why not.
    fn apply(&self, act: impl FnOnce(&App, &BarChoice) -> grind_sheet::Result<()>) {
        let held = self.ivars();
        let Some(pane) = held.pane.upgrade() else {
            return;
        };
        let choice = held.choice.borrow().clone();
        match act(&pane.app, &choice).and_then(|()| choice.again(&pane.app)) {
            Ok(now) => {
                *held.choice.borrow_mut() = now;
                self.sync();
            }
            Err(why) => self.refuse(&why.to_string()),
        }
    }

    fn refuse(&self, why: &str) {
        self.with(|parts| parts.wrong.setStringValue(&NSString::from_str(why)));
    }

    /// What the first field that differs from what was filled in holds.
    fn typed(&self) {
        let texts = self.with(|parts| {
            let texts = parts
                .fields
                .iter()
                .map(|field| field.stringValue().to_string());
            texts.collect::<Vec<_>>()
        });
        let texts = texts.unwrap_or_default();
        let changed = {
            let filled = self.ivars().filled.borrow();
            texts.iter().zip(&*filled).position(|(now, was)| now != was)
        };
        let Some(at) = changed else { return };
        let text = &texts[at];
        if at == RANGE {
            self.apply(|app, choice| choice.over(app, text));
        } else if at >= LENGTHS {
            let length = text.trim().parse().unwrap_or(f64::NAN);
            self.change(|bar| {
                let lengths = [&mut bar.lengths.0, &mut bar.lengths.1];
                *lengths[at - LENGTHS] = length;
            });
        } else {
            let kind = self.with(|parts| tag(parts.lists[at].indexOfSelectedItem()));
            match BarEnd::typed(kind.unwrap_or(0), text, SIDES[at]) {
                Ok(end) => self.change(|bar| *side(bar, at) = end.clone()),
                Err(why) => self.refuse(&why.to_string()),
            }
        }
    }

    /// Show what the document has now.
    fn sync(&self) {
        let choice = self.ivars().choice.borrow().clone();
        let look = &choice.look;
        let ends = [&look.ends.0, &look.ends.1];
        let texts = vec![
            ends[0].value(),
            ends[1].value(),
            look.lengths.0.to_string(),
            look.lengths.1.to_string(),
            choice.cells.clone(),
        ];
        (*self.ivars().filled.borrow_mut()).clone_from(&texts);
        let edge = look.axis == BarAxis::None;
        let on = [ends[0].kind() > 1, ends[1].kind() > 1, edge, edge, true];
        let axis = BarAxis::ALL.iter().position(|axis| *axis == look.axis);
        let rows = [ends[0].kind(), ends[1].kind(), axis.unwrap_or(0)];
        let checks = [look.gradient, look.show_value, choice.together];
        let state = |on: bool| {
            if on {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            }
        };
        let cells = if choice.numbers {
            choice.cells.clone()
        } else {
            tr!("{cells}: no numbers yet", cells = choice.cells)
        };
        self.with(|parts| {
            parts.cells.setStringValue(&NSString::from_str(&cells));
            parts.wrong.setStringValue(&NSString::from_str(""));
            for tile in &parts.tiles {
                let (color, shown) = tile.ivars();
                shown.replace(look.clone());
                tile.setState(state(choice.there && look.color == *color));
                let view: &NSView = tile;
                view.setNeedsDisplay(true);
            }
            for (check, on) in parts.checks.iter().zip(checks) {
                check.setState(state(on));
            }
            parts.checks[TOGETHER].setEnabled(choice.columns > 1);
            let color = ns_color(Some(&look.color), NSColor::textColor());
            parts.wells[0].setColor(&color);
            parts.wells[1].setColor(&ns_color(look.negative.as_deref(), color));
            for (list, row) in parts.lists.iter().zip(rows) {
                list.selectItemAtIndex(row as isize);
            }
            for ((field, text), on) in parts.fields.iter().zip(&texts).zip(on) {
                field.setStringValue(&NSString::from_str(text));
                field.setEnabled(on);
            }
            parts.remove.setEnabled(choice.there);
        });
    }
}

/// The controls as they are made, from the top down.
struct Maker<'a> {
    target: &'a BarsPopover,
    content: Retained<NSView>,
    height: f64,
    mtm: MainThreadMarker,
}

impl Maker<'_> {
    fn put(&self, view: &NSView, x: f64, top: f64, w: f64, h: f64) {
        view.setFrame(rect(x, self.height - top - h, w, h));
        self.content.addSubview(view);
    }

    fn label(&self, text: &str, x: f64, top: f64, w: f64) -> Retained<NSTextField> {
        let label = NSTextField::labelWithString(&NSString::from_str(text), self.mtm);
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        self.put(&label, x, top, w, 17.0);
        label
    }

    fn tile(&self, at: usize, look: &DataBar) -> Retained<BarTile> {
        let (name, color, _) = DataBar::COLORS[at];
        let tile = BarTile::alloc(self.mtm).set_ivars((color, RefCell::new(look.clone())));
        // SAFETY: `initWithFrame:` is `NSButton`'s designated initialiser.
        let tile: Retained<BarTile> =
            unsafe { msg_send![super(tile), initWithFrame: rect(0.0, 0.0, TILE_W, TILE_H)] };
        tile.setButtonType(NSButtonType::Radio);
        let name = NSString::from_str(said(name));
        tile.setTitle(&name);
        tile.setToolTip(Some(&name));
        self.acts(&tile, sel!(barsColor:), at);
        let (col, row) = ((at % 3) as f64, (at / 3) as f64);
        self.put(
            &tile,
            PAD + col * (TILE_W + GAP),
            42.0 + row * (TILE_H + GAP),
            TILE_W,
            TILE_H,
        );
        tile
    }

    fn acts(&self, control: &objc2_app_kit::NSControl, action: Sel, tag: usize) {
        // SAFETY: the target answers `action`, and the pane keeps it while the popover is up.
        unsafe {
            control.setTarget(Some(self.target));
            control.setAction(Some(action));
        }
        control.setTag(tag as isize);
    }

    fn check(&self, text: &str, at: usize, top: f64) -> Retained<NSButton> {
        // SAFETY: as in `acts`.
        let check = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str(text),
                Some(self.target),
                Some(sel!(barsCheck:)),
                self.mtm,
            )
        };
        check.setTag(at as isize);
        self.put(&check, PAD, top, INNER, 20.0);
        check
    }

    fn well(&self, text: &str, at: usize, top: f64) -> Retained<NSColorWell> {
        let well = NSColorWell::colorWellWithStyle(NSColorWellStyle::Default, self.mtm);
        // One change to the document for a drag through the colours.
        well.setContinuous(false);
        self.acts(&well, sel!(barsWell:), at);
        named(&well, text);
        self.put(&well, CONTROL_X, top, 44.0, FIELD_H);
        well
    }

    fn list(
        &self,
        text: &str,
        rows: &[&str],
        at: usize,
        top: f64,
        w: f64,
    ) -> Retained<NSPopUpButton> {
        let frame = rect(0.0, 0.0, w, FIELD_H);
        let alloc = NSPopUpButton::alloc(self.mtm);
        let list = NSPopUpButton::initWithFrame_pullsDown(alloc, frame, false);
        for row in rows {
            list.addItemWithTitle(&NSString::from_str(row));
        }
        self.acts(&list, sel!(barsList:), at);
        named(&list, text);
        self.put(&list, CONTROL_X, top, w, FIELD_H);
        list
    }

    fn field(&self, text: &str, x: f64, top: f64, w: f64) -> Retained<NSTextField> {
        let field = NSTextField::textFieldWithString(&NSString::from_str(""), self.mtm);
        let delegate: &ProtocolObject<dyn NSTextFieldDelegate> =
            ProtocolObject::from_ref(self.target);
        // SAFETY: the delegate is a weak reference, and the pane keeps it while the popover is up.
        unsafe { field.setDelegate(Some(delegate)) };
        named(&field, text);
        self.put(&field, x, top, w, FIELD_H);
        field
    }
}

/// What a screen reader calls a control whose label is beside it.
fn named(control: &NSView, text: &str) {
    control.setAccessibilityLabel(Some(&NSString::from_str(text)));
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

/// Offer the bars `choice` is about beside `cell`, a rectangle of `view`. The caller keeps what it
/// is given for as long as the popover may be up.
pub fn open(
    pane: Weak<Pane>,
    choice: BarChoice,
    view: &NSView,
    cell: NSRect,
) -> Retained<BarsPopover> {
    let mtm = view.mtm();
    let look = choice.look.clone();
    let target: Retained<BarsPopover> = {
        let this = BarsPopover::alloc(mtm).set_ivars(Held {
            pane,
            choice: RefCell::new(choice),
            filled: RefCell::default(),
            parts: RefCell::new(None),
        });
        // SAFETY: `init` is `NSObject`'s designated initialiser.
        unsafe { msg_send![super(this), init] }
    };
    let checks_top = 42.0 + 2.0 * (TILE_H + GAP) + 4.0;
    let rows_top = checks_top + 3.0 * CHECK_H + GAP;
    let row = |at: usize| rows_top + at as f64 * ROW_H;
    let wrong_top = row(7);
    let height = wrong_top + 34.0 + 28.0 + PAD;
    let make = Maker {
        target: &target,
        content: NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, WIDTH, height)),
        height,
        mtm,
    };
    let cells = make.label("", PAD, 14.0, INNER);
    cells.setFont(Some(
        &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
    ));
    let tiles = (0..DataBar::COLORS.len()).map(|at| make.tile(at, &look));
    let tiles = tiles.collect();
    let checks = [
        tr!("Gradient"),
        tr!("Show the Numbers"),
        tr!("One Scale for All Columns"),
    ];
    let checks = checks.into_iter().enumerate();
    let checks = checks.map(|(at, text)| make.check(text, at, checks_top + at as f64 * CHECK_H));
    let checks = checks.collect();
    let labels = [
        tr!("Custom Colour"),
        tr!("Negative Numbers"),
        tr!("Bars Start"),
        tr!("Shortest Bar"),
        tr!("Longest Bar"),
        tr!("Lengths in Percent"),
        tr!("Cells"),
    ];
    for (at, text) in labels.into_iter().enumerate() {
        make.label(text, PAD, row(at) + 4.0, CONTROL_X - PAD - GAP);
    }
    let wells = [0, 1].map(|at| make.well(labels[at], at, row(at)));
    let kinds_w = CONTROL_W - VALUE_W - GAP;
    let axes = BarAxis::ALL.map(BarAxis::label);
    let axis = make.list(labels[2], &axes, AXIS, row(2), CONTROL_W);
    let value_x = WIDTH - PAD - VALUE_W;
    let (mut lists, mut fields) = (Vec::new(), Vec::new());
    for (at, side) in SIDES.into_iter().enumerate() {
        let (text, top) = (labels[3 + at], row(3 + at));
        lists.push(make.list(text, &BarEnd::kinds(side), at, top, kinds_w));
        fields.push(make.field(text, value_x, top, VALUE_W));
    }
    lists.push(axis);
    for at in [0.0, 1.0] {
        let x = CONTROL_X + at * (VALUE_W + GAP);
        fields.push(make.field(labels[5], x, row(5), VALUE_W));
    }
    fields.push(make.field(labels[6], CONTROL_X, row(6), CONTROL_W));
    let wrong = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
    wrong.setFont(Some(&NSFont::systemFontOfSize(
        NSFont::smallSystemFontSize(),
    )));
    wrong.setTextColor(Some(&NSColor::systemRedColor()));
    make.put(&wrong, PAD, wrong_top, INNER, 30.0);
    let title = NSString::from_str(tr!("Remove Data Bars"));
    // SAFETY: the target answers the action, and the pane keeps it while the popover is up.
    let remove = unsafe {
        NSButton::buttonWithTitle_target_action(&title, Some(&target), Some(sel!(barsRemove:)), mtm)
    };
    make.put(&remove, PAD, height - PAD - 28.0, INNER, 28.0);

    let controller = NSViewController::new(mtm);
    controller.setView(&make.content);
    let popover = NSPopover::new(mtm);
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(NSSize::new(WIDTH, height));
    // Not `Transient`, which a click in the colour panel would close.
    popover.setBehavior(NSPopoverBehavior::Semitransient);
    let parts = Parts {
        popover: popover.clone(),
        cells,
        tiles,
        checks,
        wells,
        lists,
        fields,
        wrong,
        remove,
    };
    *target.ivars().parts.borrow_mut() = Some(parts);
    target.sync();
    popover.showRelativeToRect_ofView_preferredEdge(cell, view, NSRectEdge::MaxX);
    target
}
