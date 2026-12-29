// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The data bars of the selected cells in a modal beside them: the colours as small bars, and a
//! control for everything else. Every choice is made in the document at once, so the cells are the
//! preview; which cells they are is [`BarChoice`]'s to say.

use std::sync::Arc;

use grind_core::{color, said, tr};
use grind_sheet::{App, BarAxis, BarChoice, BarEnd, BarSide, DataBar};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, DRAWITEMSTRUCT, ODS_FOCUS, ODS_NOFOCUSRECT, SetWindowTheme,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_OWNERDRAW, CB_ADDSTRING,
    CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST, EN_KILLFOCUS, EN_SETFOCUS,
    ES_AUTOHSCROLL, SendMessageW, SetWindowTextW, WINDOW_STYLE, WS_TABSTOP, WS_VSCROLL,
};
use windows::core::{PCWSTR, w};

use super::{
    Body, IDCANCEL, Modal, Role, Spec, focus_ring, hovered, rect_of, run, text_box, window_text,
    with_modal,
};
use crate::gdi;
use crate::sheet::geom::{Rect, scale};
use crate::theme::{Interaction, Theme};

const ID_REMOVE: i32 = 240;
const ID_CELLS: i32 = 241;
const ID_WRONG: i32 = 242;
const ID_CUSTOM: i32 = 243;
const ID_NEGATIVE: i32 = 244;
const ID_AXIS: i32 = 245;
const ID_KINDS: [i32; 2] = [246, 247];
const ID_VALUES: [i32; 2] = [248, 249];
const ID_LENGTHS: [i32; 2] = [250, 251];
const ID_RANGE: i32 = 252;
/// The check boxes, and the label beside each [`LABEL`] further on.
const ID_GRADIENT: i32 = 253;
const ID_NUMBER: i32 = 254;
const ID_TOGETHER: i32 = 255;
const LABEL: i32 = 20;
/// The first of the colours.
const ID_TILE: i32 = 280;

const SIDES: [BarSide; 2] = [BarSide::Shortest, BarSide::Longest];

/// The body's size in points of the design.
pub(super) const SIZE: (f64, f64) = (400.0, 510.0);

pub(super) struct BarsBody {
    app: Arc<App>,
    choice: BarChoice,
    controls: Vec<(i32, HWND)>,
    /// The frame drawn round each field.
    wells: Vec<(i32, RECT)>,
    /// What the fields held when they were filled in, to know a typed one by.
    filled: Vec<(i32, String)>,
}

impl BarsBody {
    fn control(&self, id: i32) -> HWND {
        let found = self.controls.iter().find(|(of, _)| *of == id);
        found.map_or(HWND::default(), |(_, hwnd)| *hwnd)
    }
}

/// Offer the bars `choice` is about until the modal closes.
pub fn data_bars(owner: HWND, app: Arc<App>, choice: BarChoice) {
    let body = BarsBody {
        app,
        choice,
        controls: Vec::new(),
        wells: Vec::new(),
        filled: Vec::new(),
    };
    let _ = run(
        Spec {
            owner,
            title: tr!("Data Bars"),
            body: Body::Bars(Box::new(body)),
            buttons: vec![
                (ID_REMOVE, tr!("Remove Data Bars"), Role::Leading),
                (IDCANCEL.0, tr!("Close"), Role::Default),
            ],
        },
        |_| (),
    );
}

fn with_bars<T>(popup: HWND, f: impl FnOnce(&mut BarsBody) -> T) -> Option<T> {
    with_modal(popup, |modal| match &mut modal.body {
        Body::Bars(body) => Some(f(body)),
        _ => None,
    })
    .flatten()
}

/// The body's controls from the top down, which is the order Tab goes. The first of them.
pub(super) fn controls(
    popup: HWND,
    make: &dyn Fn(&str, &str, WINDOW_STYLE, usize, RECT) -> HWND,
    set_font: &dyn Fn(HWND),
    subclass: &dyn Fn(HWND),
    body: Rect,
    dpi: u32,
    dark: bool,
) -> HWND {
    let s = |v: f64| scale(v, dpi);
    let at = |x: f64, y: f64, w: f64, h: f64| {
        rect_of(Rect {
            x: body.x + s(x),
            y: body.y + s(y),
            w: s(w),
            h: s(h),
        })
    };
    let wide = SIZE.0;
    let mut made = Vec::new();
    let mut wells = Vec::new();
    let mut add = |class: &str, text: &str, style: WINDOW_STYLE, id: i32, rect: RECT| {
        let hwnd = make(class, text, style, id as usize, rect);
        set_font(hwnd);
        if dark {
            let theme = if class == "COMBOBOX" {
                w!("DarkMode_CFD")
            } else {
                w!("DarkMode_Explorer")
            };
            // SAFETY: a control just made, and two strings that live as long as the program.
            unsafe {
                let _ = SetWindowTheme(hwnd, theme, PCWSTR::null());
            }
        }
        made.push((id, hwnd));
        hwnd
    };
    let plain = WINDOW_STYLE(SS_ENDELLIPSIS);
    let drawn = WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_TABSTOP;

    add("STATIC", "", plain, ID_CELLS, at(0.0, 0.0, wide, 18.0));
    let mut first = HWND::default();
    for (i, (name, _, _)) in DataBar::COLORS.into_iter().enumerate() {
        let (col, row) = ((i % 3) as f64, (i / 3) as f64);
        let tile = at(col * 136.0, 26.0 + row * 56.0, 128.0, 50.0);
        let tile = add("BUTTON", said(name), drawn, ID_TILE + i as i32, tile);
        subclass(tile);
        if i == 0 {
            first = tile;
        }
    }
    let mut y = 142.0;
    for (id, text) in [
        (ID_GRADIENT, tr!("Gradient")),
        (ID_NUMBER, tr!("Show the Numbers")),
        (ID_TOGETHER, tr!("One Scale for All Columns")),
    ] {
        // Only the box is the control's: a themed one draws its text black in a dark window.
        let check = WINDOW_STYLE(BS_AUTOCHECKBOX as u32) | WS_TABSTOP;
        add("BUTTON", text, check, id, at(0.0, y + 3.0, 18.0, 18.0));
        let label = plain | WINDOW_STYLE(SS_NOTIFY);
        add(
            "STATIC",
            text,
            label,
            id + LABEL,
            at(26.0, y + 3.0, wide - 26.0, 20.0),
        );
        y += 26.0;
    }
    y += 6.0;
    let mut row = |text: &str| {
        let top = y;
        add("STATIC", text, plain, 0, at(0.0, top + 6.0, 150.0, 20.0));
        y += 35.0;
        top
    };
    let tops = [
        row(tr!("Custom Colour")),
        row(tr!("Negative Numbers")),
        row(tr!("Bars Start")),
        row(tr!("Shortest Bar")),
        row(tr!("Longest Bar")),
        row(tr!("Lengths in Percent")),
        row(tr!("Cells")),
    ];
    let last = y;
    let mut add_field = |id: i32, x: f64, y: f64, w: f64| {
        wells.push((id, at(x, y, w, 30.0)));
        let line = WINDOW_STYLE(ES_AUTOHSCROLL as u32) | WS_TABSTOP;
        add("EDIT", "", line, id, at(x + 9.0, y + 6.0, w - 18.0, 18.0));
    };
    for (at_y, id) in [(tops[5], ID_LENGTHS[0]), (tops[6], ID_RANGE)] {
        if id == ID_RANGE {
            add_field(id, 160.0, at_y, 240.0);
        } else {
            add_field(id, 160.0, at_y, 72.0);
            add_field(ID_LENGTHS[1], 240.0, at_y, 72.0);
        }
    }
    for (i, id) in ID_VALUES.into_iter().enumerate() {
        add_field(id, 318.0, tops[3 + i], 82.0);
    }
    for (i, id) in [ID_CUSTOM, ID_NEGATIVE].into_iter().enumerate() {
        let swatch = add("BUTTON", "", drawn, id, at(160.0, tops[i], 72.0, 30.0));
        subclass(swatch);
    }
    let list = WINDOW_STYLE(CBS_DROPDOWNLIST as u32) | WS_TABSTOP | WS_VSCROLL;
    // A combo box is as tall as what it opens.
    let axis = add(
        "COMBOBOX",
        "",
        list,
        ID_AXIS,
        at(160.0, tops[2], 240.0, 220.0),
    );
    fill(axis, &BarAxis::ALL.map(BarAxis::label));
    for (i, id) in ID_KINDS.into_iter().enumerate() {
        let kinds = add(
            "COMBOBOX",
            "",
            list,
            id,
            at(160.0, tops[3 + i], 150.0, 260.0),
        );
        fill(kinds, &BarEnd::kinds(SIDES[i]));
    }
    add(
        "STATIC",
        "",
        WINDOW_STYLE(0),
        ID_WRONG,
        at(0.0, last + 2.0, wide, 36.0),
    );
    with_bars(popup, |body| {
        body.controls = made;
        body.wells = wells;
    });
    first
}

fn fill(list: HWND, rows: &[&str]) {
    for row in rows {
        let row = gdi::wide(row);
        // SAFETY: a list just made, and a string that outlives the message.
        unsafe {
            SendMessageW(
                list,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(row.as_ptr() as isize)),
            );
        }
    }
}

fn set_text(control: HWND, text: &str) {
    let text = gdi::wide(text);
    // SAFETY: a live control, and a string that outlives the call.
    unsafe {
        let _ = SetWindowTextW(control, PCWSTR(text.as_ptr()));
    }
}

/// Show what the document has now.
pub(super) fn sync(popup: HWND) {
    let Some(choice) = with_bars(popup, |body| body.choice.clone()) else {
        return;
    };
    let look = &choice.look;
    let ends = [&look.ends.0, &look.ends.1];
    let lengths = [look.lengths.0, look.lengths.1];
    let edge = look.axis == BarAxis::None;
    let mut fields = vec![(ID_RANGE, choice.cells.clone(), true)];
    for i in 0..2 {
        fields.push((ID_VALUES[i], ends[i].value(), ends[i].kind() > 1));
        fields.push((ID_LENGTHS[i], lengths[i].to_string(), edge));
    }
    let filled = fields.iter().map(|(id, text, _)| (*id, text.clone()));
    let filled: Vec<_> = filled.collect();
    let Some(controls) = with_bars(popup, |body| {
        body.filled = filled;
        body.controls.clone()
    }) else {
        return;
    };
    let control = |id: i32| {
        let found = controls.iter().find(|(of, _)| *of == id);
        found.map_or(HWND::default(), |(_, hwnd)| *hwnd)
    };
    let cells = if choice.numbers {
        choice.cells.clone()
    } else {
        tr!("{cells}: no numbers yet", cells = choice.cells)
    };
    set_text(control(ID_CELLS), &cells);
    set_text(control(ID_WRONG), "");
    for (id, text, on) in fields {
        set_text(control(id), &text);
        // SAFETY: the modal's own control.
        unsafe {
            let _ = EnableWindow(control(id), on);
        }
    }
    let axis = BarAxis::ALL.iter().position(|axis| *axis == look.axis);
    let chosen = [
        (ID_AXIS, axis.unwrap_or(0)),
        (ID_KINDS[0], ends[0].kind()),
        (ID_KINDS[1], ends[1].kind()),
    ];
    let checks = [
        (ID_GRADIENT, look.gradient),
        (ID_NUMBER, look.show_value),
        (ID_TOGETHER, choice.together),
    ];
    // SAFETY: messages to the modal's own controls, with no borrow held.
    unsafe {
        for (id, row) in chosen {
            SendMessageW(control(id), CB_SETCURSEL, Some(WPARAM(row)), None);
        }
        for (id, on) in checks {
            let on = if on { BST_CHECKED } else { BST_UNCHECKED };
            SendMessageW(control(id), BM_SETCHECK, Some(WPARAM(on.0 as usize)), None);
        }
        let several = choice.columns > 1;
        let _ = EnableWindow(control(ID_TOGETHER), several);
        let _ = EnableWindow(control(ID_TOGETHER + LABEL), several);
        let remove = with_modal(popup, |modal| {
            let mut buttons = modal.buttons.iter();
            buttons.find(|b| b.id == ID_REMOVE).map(|b| b.hwnd)
        });
        if let Some(remove) = remove.flatten() {
            let _ = EnableWindow(remove, choice.there);
        }
        let _ = InvalidateRect(Some(popup), None, false);
        for (id, hwnd) in &controls {
            if *id >= ID_TILE || *id == ID_CUSTOM || *id == ID_NEGATIVE {
                let _ = InvalidateRect(Some(*hwnd), None, false);
            }
        }
    }
}

/// Do `act`, and show what the document has then, or why not.
fn apply(popup: HWND, act: impl FnOnce(&App, &BarChoice) -> grind_sheet::Result<()>) {
    let Some((app, choice)) = with_bars(popup, |body| (body.app.clone(), body.choice.clone()))
    else {
        return;
    };
    match act(&app, &choice).and_then(|()| choice.again(&app)) {
        Ok(now) => {
            with_bars(popup, |body| body.choice = now);
            sync(popup);
            // SAFETY: a lookup of the window the modal is over.
            if let Ok(owner) = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetWindow(
                    popup,
                    windows::Win32::UI::WindowsAndMessaging::GW_OWNER,
                )
            } {
                crate::win::refresh(owner);
            }
        }
        Err(why) => refuse(popup, &why.to_string()),
    }
}

fn change(popup: HWND, change: impl Fn(&mut DataBar)) {
    apply(popup, |app, choice| choice.change(app, change));
}

fn refuse(popup: HWND, why: &str) {
    if let Some(wrong) = with_bars(popup, |body| body.control(ID_WRONG)) {
        set_text(wrong, why);
    }
}

fn ask(popup: HWND, id: i32, message: u32) -> usize {
    let control = with_bars(popup, |body| body.control(id)).unwrap_or_default();
    // SAFETY: a question to the modal's own control, with no borrow held.
    unsafe { SendMessageW(control, message, None, None) }
        .0
        .max(0) as usize
}

fn side(bar: &mut DataBar, i: usize) -> &mut BarEnd {
    if i == 0 {
        &mut bar.ends.0
    } else {
        &mut bar.ends.1
    }
}

/// The modal's share of `WM_COMMAND`: `true` when it was one of these controls'.
pub(super) fn command(popup: HWND, id: i32, code: u32) -> bool {
    let Some(finished) = with_modal(popup, |modal| {
        matches!(modal.body, Body::Bars(_)).then_some(modal.finished)
    })
    .flatten() else {
        return false;
    };
    if finished {
        return true;
    }
    let tile = usize::try_from(id - ID_TILE).ok();
    match id {
        ID_REMOVE => {
            apply(popup, |app, choice| choice.remove(app));
            with_modal(popup, |modal| modal.finished = true);
        }
        ID_CUSTOM | ID_NEGATIVE if code == BN_CLICKED => pick(popup, id == ID_NEGATIVE),
        ID_GRADIENT | ID_NUMBER | ID_TOGETHER if code == BN_CLICKED => check(popup, id),
        _ if code == BN_CLICKED && (ID_GRADIENT..=ID_TOGETHER).contains(&(id - LABEL)) => {
            let id = id - LABEL;
            let on = ask(popup, id, BM_GETCHECK) == BST_CHECKED.0 as usize;
            let now = if on { BST_UNCHECKED } else { BST_CHECKED };
            let control = with_bars(popup, |body| body.control(id)).unwrap_or_default();
            // SAFETY: a message to the modal's own control.
            unsafe {
                SendMessageW(control, BM_SETCHECK, Some(WPARAM(now.0 as usize)), None);
            }
            check(popup, id);
        }
        ID_AXIS if code == CBN_SELCHANGE => {
            let axis = BarAxis::ALL.get(ask(popup, id, CB_GETCURSEL));
            let axis = axis.copied().unwrap_or(BarAxis::Automatic);
            change(popup, |bar| bar.axis = axis);
        }
        _ if ID_KINDS.contains(&id) && code == CBN_SELCHANGE => {
            let i = (id - ID_KINDS[0]) as usize;
            if let Some(end) = BarEnd::first(ask(popup, id, CB_GETCURSEL), SIDES[i]) {
                change(popup, |bar| *side(bar, i) = end.clone());
            } else {
                // A formula is there once it is typed.
                let field = with_bars(popup, |body| body.control(ID_VALUES[i]));
                let field = field.unwrap_or_default();
                set_text(field, "=");
                // SAFETY: the modal's own field.
                unsafe {
                    let _ = EnableWindow(field, true);
                    let _ = SetFocus(Some(field));
                }
            }
        }
        _ if code == EN_KILLFOCUS || code == EN_SETFOCUS => {
            let found = with_bars(popup, |body| {
                let well = body.wells.iter().find(|(of, _)| *of == id)?.1;
                Some((well, body.control(id)))
            });
            let Some(Some((well, field))) = found else {
                return true;
            };
            // SAFETY: the modal's own window and field.
            unsafe {
                let _ = InvalidateRect(Some(popup), Some(&raw const well), false);
                let _ = InvalidateRect(Some(field), None, true);
            }
            if code == EN_KILLFOCUS {
                typed(popup, id);
            }
        }
        _ => {
            let Some((_, color, _)) = tile.and_then(|at| DataBar::COLORS.get(at)) else {
                return false;
            };
            if code == BN_CLICKED {
                change(popup, |bar| bar.set_color(*color));
            }
        }
    }
    true
}

fn check(popup: HWND, id: i32) {
    let on = ask(popup, id, BM_GETCHECK) == BST_CHECKED.0 as usize;
    match id {
        ID_GRADIENT => change(popup, |bar| bar.gradient = on),
        ID_NUMBER => change(popup, |bar| bar.show_value = on),
        _ => apply(popup, |app, choice| choice.together(app, on)),
    }
}

/// What a field holds, where it is not what was filled in.
fn typed(popup: HWND, id: i32) {
    let Some(field) = with_bars(popup, |body| body.control(id)) else {
        return;
    };
    let text = window_text(field);
    let same = with_bars(popup, |body| {
        body.filled
            .iter()
            .any(|(of, was)| *of == id && *was == text)
    });
    if same != Some(false) {
        return;
    }
    if id == ID_RANGE {
        apply(popup, |app, choice| choice.over(app, &text));
    } else if let Some(i) = ID_LENGTHS.iter().position(|of| *of == id) {
        let length = text.trim().parse().unwrap_or(f64::NAN);
        change(popup, |bar| {
            let lengths = [&mut bar.lengths.0, &mut bar.lengths.1];
            *lengths[i] = length;
        });
    } else if let Some(i) = ID_VALUES.iter().position(|of| *of == id) {
        let kind = ask(popup, ID_KINDS[i], CB_GETCURSEL);
        match BarEnd::typed(kind, &text, SIDES[i]) {
            Ok(end) => change(popup, |bar| *side(bar, i) = end.clone()),
            Err(why) => refuse(popup, &why.to_string()),
        }
    }
}

/// Enter in a field is what was typed, before the dialog manager makes it *Close*.
pub(super) fn key(popup: HWND, target: HWND, vk: u16) -> bool {
    let field = with_bars(popup, |body| {
        let found = body.controls.iter().find(|(_, hwnd)| *hwnd == target)?;
        body.wells
            .iter()
            .any(|(id, _)| *id == found.0)
            .then_some(found.0)
    });
    match field.flatten() {
        Some(id) if vk == VK_RETURN.0 => {
            typed(popup, id);
            true
        }
        _ => false,
    }
}

/// Any other colour, from the system's dialog.
fn pick(popup: HWND, negative: bool) {
    let shown = with_bars(popup, |body| colour(&body.choice.look, negative));
    let (r, g, b) = shown.unwrap_or_default();
    let mut kept = [COLORREF(0x00ff_ffff); 16];
    let mut asked = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: popup,
        rgbResult: COLORREF(u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16),
        lpCustColors: kept.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    // SAFETY: the structure and its sixteen colours outlive the call, which runs its own loop with
    // no borrow held.
    if !unsafe { ChooseColorW(&raw mut asked) }.as_bool() {
        return;
    }
    let [r, g, b, _] = asked.rgbResult.0.to_le_bytes();
    let color = format!("#{r:02x}{g:02x}{b:02x}");
    change(popup, |bar| {
        if negative {
            bar.negative = Some(color.clone());
        } else {
            bar.set_color(color.clone());
        }
    });
}

fn colour(look: &DataBar, negative: bool) -> color::Rgb {
    let own = look.negative.as_ref().filter(|_| negative);
    color::parse(own.unwrap_or(&look.color)).unwrap_or_default()
}

/// Whether `hwnd` is one of the fields, which ask for a label's colours while they are off.
pub(super) fn is_field(modal: &Modal, hwnd: HWND) -> bool {
    let Body::Bars(body) = &modal.body else {
        return false;
    };
    let mut wells = body.wells.iter();
    wells.any(|(id, _)| body.control(*id) == hwnd)
}

/// The frames round the fields.
pub(super) fn paint(modal: &Modal, out: windows::Win32::Graphics::Gdi::HDC) {
    let Body::Bars(body) = &modal.body else {
        return;
    };
    // SAFETY: a lookup.
    let focus = unsafe { GetFocus() };
    for (id, well) in &body.wells {
        text_box(modal, out, *well, body.control(*id) == focus);
    }
}

/// A colour's three small bars, or the colour of a swatch. `true` when the button was one of these.
pub(super) fn draw(modal: &Modal, item: &DRAWITEMSTRUCT) -> bool {
    let Body::Bars(body) = &modal.body else {
        return false;
    };
    let id = item.CtlID as i32;
    let theme: Theme = modal.theme;
    let (dc, rect) = (item.hDC, item.rcItem);
    let radius = modal.px(crate::theme::space::RADIUS);
    let look = &body.choice.look;
    let known = usize::try_from(id - ID_TILE).ok();
    let known = known.and_then(|at| DataBar::COLORS.get(at));
    let state = if hovered(item.hwndItem) {
        Interaction::Hover
    } else {
        Interaction::Rest
    };
    let page = theme.background;
    gdi::fill(dc, rect.left, rect.top, rect.right, rect.bottom, page);
    if let Some((_, color, _)) = known {
        let chosen = body.choice.there && look.color == *color;
        let fill = crate::theme::control_fill(theme, state, chosen, true).unwrap_or(page);
        let border = if chosen { theme.accent } else { theme.stroke };
        gdi::round_rect(dc, rect, radius, fill, border);
        let scale = scale(1.0, modal.dpi);
        let inside = 5.0;
        let (left, top) = (
            f64::from(rect.left) / scale + 10.0,
            f64::from(rect.top) / scale,
        );
        let wide = f64::from(rect.right - rect.left) / scale - 20.0;
        let row = (f64::from(rect.bottom - rect.top) / scale - 2.0 * inside) / 3.0;
        for (at, bar) in look.sample(color).iter().enumerate() {
            let cell = [left, top + inside + row * at as f64, wide, row];
            let paint = bar.paint(cell, fill.into(), theme.text.into(), scale);
            for ([x, y, w, h], colour) in paint.fills(scale) {
                let [x0, y0, x1, y1] = [x, y, x + w, y + h].map(|at| (at * scale).round() as i32);
                gdi::fill(dc, x0, y0, x1.max(x0 + 1), y1.max(y0 + 1), colour.into());
            }
        }
    } else if id == ID_CUSTOM || id == ID_NEGATIVE {
        let fill = crate::theme::control_fill(theme, state, false, true).unwrap_or(theme.card);
        gdi::round_rect(dc, rect, radius, fill, theme.stroke);
        let inset = modal.px(6.0);
        let inner = RECT {
            left: rect.left + inset,
            top: rect.top + inset,
            right: rect.right - inset,
            bottom: rect.bottom - inset,
        };
        let shown = colour(look, id == ID_NEGATIVE).into();
        gdi::round_rect(dc, inner, radius / 2, shown, theme.stroke);
    } else {
        return false;
    }
    let state = item.itemState.0;
    if state & ODS_FOCUS.0 != 0 && state & ODS_NOFOCUSRECT.0 == 0 {
        focus_ring(dc, rect, radius, theme);
    }
    true
}

/// `SS_NOTIFY` and `SS_ENDELLIPSIS`, which the bindings leave out of the style's type.
const SS_NOTIFY: u32 = 0x0100;
const SS_ENDELLIPSIS: u32 = 0x4000;
