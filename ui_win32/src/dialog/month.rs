// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Windows' month calendar in a modal: a click on a day answers it, and so does Enter once the
//! arrows have moved to it.

use grind_core::tr;
use grind_sheet::calendar::{Day, Step};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::UI::Controls::{
    ICC_DATE_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, MCM_GETCURSEL, MCM_GETMINREQRECT,
    MCM_SETCOLOR, MCM_SETCURSEL, MCN_SELECT, MCSC_BACKGROUND, MCSC_MONTHBK, MCSC_TEXT,
    MCSC_TITLEBK, MCSC_TITLETEXT, MCSC_TRAILINGTEXT, NMHDR, SetWindowTheme,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_DOWN, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_SETFONT,
    WS_CHILD, WS_TABSTOP,
};
use windows::core::w;

use super::{Body, IDCANCEL, IDOK, Modal, Role, Spec, run, with_modal};
use crate::gdi::{self, Font};
use crate::sheet::geom::Rect;
use crate::theme::{Mode, Theme};

const CLASS: &str = "SysMonthCal32";
const ID_MONTH: usize = 290;

/// Offer a calendar open on `day`; the day chosen, or `None` when cancelled.
pub fn pick_date(owner: HWND, day: Day) -> Option<Day> {
    let classes = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_DATE_CLASSES,
    };
    // SAFETY: a live local, read for the length of the call.
    unsafe {
        let _ = InitCommonControlsEx(&raw const classes);
    }
    run(
        Spec {
            owner,
            title: tr!("Pick a Date"),
            body: Body::Month(day),
            buttons: vec![
                (IDOK.0, tr!("OK"), Role::Default),
                (IDCANCEL.0, tr!("Cancel"), Role::Answer),
            ],
        },
        |modal| {
            let picked = modal.answer == Some(IDOK.0);
            picked.then(|| selected(modal.control)).flatten()
        },
    )
    .flatten()
}

/// The day the control has selected.
fn selected(month: HWND) -> Option<Day> {
    let mut at = SYSTEMTIME::default();
    // SAFETY: the control is this modal's own, and the out-parameter a live local.
    let read = unsafe {
        SendMessageW(
            month,
            MCM_GETCURSEL,
            None,
            Some(LPARAM(&raw mut at as isize)),
        )
    };
    (read.0 != 0).then(|| Day::new(at.wYear.into(), at.wMonth.into(), at.wDay.into()))?
}

/// How much room one month takes in `font`, asked of a control nobody sees.
pub(super) fn size(owner: HWND, font: &Font) -> (f64, f64) {
    let mut room = RECT::default();
    let class = gdi::wide(CLASS);
    // SAFETY: the control lives within this call, on a live window; the rectangle is a live local.
    unsafe {
        let Ok(probe) = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::PCWSTR(class.as_ptr()),
            w!(""),
            WS_CHILD,
            0,
            0,
            0,
            0,
            Some(owner),
            None,
            None,
            None,
        ) else {
            return (0.0, 0.0);
        };
        set_font(probe, font);
        SendMessageW(
            probe,
            MCM_GETMINREQRECT,
            None,
            Some(LPARAM(&raw mut room as isize)),
        );
        let _ = DestroyWindow(probe);
    }
    (f64::from(room.right), f64::from(room.bottom))
}

fn set_font(control: HWND, font: &Font) {
    // SAFETY: the font outlives the control: the modal owns both, and the probe is gone first.
    unsafe {
        SendMessageW(
            control,
            WM_SETFONT,
            Some(WPARAM(font.handle().0 as usize)),
            Some(LPARAM(0)),
        );
    }
}

/// The calendar itself, in the middle of `body`.
pub(super) fn control(
    popup: HWND,
    make: &dyn Fn(&str, &str, WINDOW_STYLE, usize, RECT) -> HWND,
    body: Rect,
    theme: Theme,
) -> HWND {
    let Some((day, wide)) = with_modal(popup, |modal| {
        let day = match modal.body {
            Body::Month(day) => day,
            _ => Day::today(),
        };
        (day, size(popup, &modal.body_font).0)
    }) else {
        return HWND::default();
    };
    let left = body.x + ((body.w - wide) / 2.0).max(0.0);
    let rect = RECT {
        left: left.round() as i32,
        top: body.y.round() as i32,
        right: (left + wide.min(body.w)).round() as i32,
        bottom: (body.y + body.h).round() as i32,
    };
    let month = make(CLASS, "", WS_TABSTOP, ID_MONTH, rect);
    with_modal(popup, |modal| set_font(month, &modal.body_font));
    if theme.mode == Mode::Dark {
        // The control's own theme has no dark colours, and draws over any it is given.
        let colors = [
            (MCSC_BACKGROUND, theme.card),
            (MCSC_MONTHBK, theme.card),
            (MCSC_TITLEBK, theme.background),
            (MCSC_TITLETEXT, theme.text),
            (MCSC_TEXT, theme.text),
            (MCSC_TRAILINGTEXT, theme.text_secondary),
        ];
        // SAFETY: the control was just made; both strings are static.
        unsafe {
            let _ = SetWindowTheme(month, w!(""), w!(""));
            for (part, color) in colors {
                SendMessageW(
                    month,
                    MCM_SETCOLOR,
                    Some(WPARAM(part as usize)),
                    Some(LPARAM(color.colorref() as isize)),
                );
            }
        }
    }
    show(month, day);
    month
}

/// Select `day` and turn to its month. A year the control does not have changes nothing.
fn show(month: HWND, day: Day) {
    let (year, number, of_month) = day.ymd();
    let at = SYSTEMTIME {
        wYear: year as u16,
        wMonth: number as u16,
        wDay: of_month as u16,
        ..SYSTEMTIME::default()
    };
    // SAFETY: a live local, read for the length of the call.
    unsafe {
        SendMessageW(
            month,
            MCM_SETCURSEL,
            None,
            Some(LPARAM(&raw const at as isize)),
        );
    }
}

/// The arrows move by day and by week, Page Up and Page Down by month and with Ctrl by year.
/// Whether the key was the calendar's.
pub(super) fn key(popup: HWND, to: HWND, key: u16) -> bool {
    let month = with_modal(popup, |modal| {
        matches!(modal.body, Body::Month(_)).then_some(modal.control)
    });
    if month.flatten() != Some(to) {
        return false;
    }
    // SAFETY: no arguments but a key; the answer is a copy.
    let year = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
    let months = if year { 12 } else { 1 };
    let step = match VIRTUAL_KEY(key) {
        VK_LEFT => Step::Days(-1),
        VK_RIGHT => Step::Days(1),
        VK_UP => Step::Days(-7),
        VK_DOWN => Step::Days(7),
        VK_PRIOR => Step::Months(-months),
        VK_NEXT => Step::Months(months),
        _ => return false,
    };
    if let Some(day) = selected(to) {
        show(to, day.moved(step));
    }
    true
}

/// A day clicked ends the modal with it. Whether `WM_NOTIFY` was the calendar's.
pub(super) fn notify(popup: HWND, lparam: LPARAM) -> bool {
    // SAFETY: `lparam` is a `WM_NOTIFY`'s, which starts with an `NMHDR`.
    let header = unsafe { &*(lparam.0 as *const NMHDR) };
    if header.idFrom != ID_MONTH {
        return false;
    }
    if header.code == MCN_SELECT {
        with_modal(popup, |modal: &mut Modal| {
            modal.answer = Some(IDOK.0);
            modal.finished = true;
        });
    }
    true
}
