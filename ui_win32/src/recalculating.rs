// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A spreadsheet recalculated on a worker while the window goes on being drawn and answering
//! Windows. The worker holds a read lock, so nothing may be written meanwhile: what was typed and
//! clicked is held, in order and with the keys that were down, and handled afterwards.

/// What becomes of a message that comes while a recalculation runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Now,
    Later,
    /// Out of date by the time it could be handled.
    Never,
}

/// By `winuser.h`'s numbers, so that this is tested on any host.
fn fate(message: u32, wparam: usize) -> Fate {
    const LEFT_BUTTON: usize = 1;
    const MENU_BAR: usize = 5;
    match message {
        // WM_MOUSEMOVE, which counts only while something is dragged.
        0x0200 if wparam & LEFT_BUTTON == 0 => Fate::Never,
        // WM_NCLBUTTONDOWN: a menu opened late would open under a pointer long gone.
        0x00a1 if wparam == MENU_BAR => Fate::Never,
        // The keyboard, the mouse, WM_CLOSE, WM_COMMAND and WM_DROPFILES.
        0x0100..=0x0109 | 0x0200..=0x020e | 0x0010 | 0x0111 | 0x0233 => Fate::Later,
        _ => Fate::Now,
    }
}

fn is_mouse(message: u32) -> bool {
    (0x0200..=0x020e).contains(&message)
}

#[cfg(windows)]
pub use window::{hold_back, pay, recalculate, replay};

#[cfg(windows)]
mod window {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::time::{Duration, Instant};

    use grind_open::{Recalculated, Recalculating};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::Graphics::Gdi::InvalidateRect;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetFocus, GetKeyboardState, IsWindowEnabled, SetKeyboardState,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, IsChild, IsWindow, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage,
        WM_CHAR, WM_DEADCHAR, WM_ENABLE, WM_KEYDOWN, WM_QUIT, WM_SYSCHAR, WM_SYSCOMMAND,
        WM_SYSDEADCHAR, WM_SYSKEYDOWN,
    };

    use super::{Fate, fate, is_mouse};
    use crate::notice;
    use crate::win::{heed_changes, refresh, with_sheet};

    /// How long the window may go without looking at its messages.
    const TICK: Duration = Duration::from_millis(10);
    /// How often the status bar says how far it has got.
    const SAID: Duration = Duration::from_millis(150);

    type Keys = [u8; 256];

    thread_local! {
        static RUNNING: Cell<bool> = const { Cell::new(false) };
        static HELD: RefCell<VecDeque<(MSG, Keys)>> = const { RefCell::new(VecDeque::new()) };
        /// The keys that are down, while a held message is handled with those that were.
        static DOWN: Cell<Option<Keys>> = const { Cell::new(None) };
    }

    fn keys() -> Keys {
        let mut keys = [0; 256];
        // SAFETY: a buffer of the 256 bytes the call wants.
        let _ = unsafe { GetKeyboardState(&mut keys) };
        keys
    }

    fn hold_down(keys: &Keys) {
        // SAFETY: the same.
        let _ = unsafe { SetKeyboardState(keys) };
    }

    /// Go back to the keys that are down.
    fn let_go() {
        if let Some(keys) = DOWN.take() {
            hold_down(&keys);
        }
    }

    fn hold(message: MSG) {
        HELD.with_borrow_mut(|held| held.push_back((message, keys())));
    }

    /// Whether a message sent straight to the window was put off, for the recalculation it would
    /// otherwise wait for.
    pub fn hold_back(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
        // A dialog is opening, and would run its own loop with the Ctrl of a held Ctrl+O down.
        if message == WM_ENABLE && wparam.0 == 0 {
            let_go();
        }
        // A control's own `WM_COMMAND` has its handle, and says what has already happened.
        let late = RUNNING.get() && lparam.0 == 0 && fate(message, wparam.0) == Fate::Later;
        if late {
            hold(MSG {
                hwnd,
                message,
                wParam: wparam,
                lParam: lparam,
                ..Default::default()
            });
        }
        late
    }

    /// Recalculate what the last edits owe, as part of the last one's undo step.
    pub fn pay(hwnd: HWND) {
        while !RUNNING.get() && with_sheet(hwnd, |state| state.app.take_recalc_owed()) == Some(true)
        {
            run(hwnd, false);
        }
    }

    /// F9: every formula, as an undo step of its own.
    pub fn recalculate(hwnd: HWND) {
        run(hwnd, true);
    }

    fn run(hwnd: HWND, asked: bool) {
        let result = loop {
            let Some(app) = with_sheet(hwnd, |state| state.app.clone()) else {
                return;
            };
            RUNNING.set(true);
            let done = wait(hwnd, &Recalculating::start(app, asked));
            RUNNING.set(false);
            match done.map(|done| done.result) {
                None => return,
                // The document changed meanwhile, as a screen reader's request can.
                Some(Ok(None)) => {}
                Some(Ok(Some(recalc))) => break Ok(recalc),
                Some(Err(error)) => break Err(error),
            }
        };
        let said = match result {
            Ok(recalc) if asked => Some(notice::recalculated(recalc.changed, recalc.spoiled)),
            Ok(recalc) if recalc.spoiled > 0 => Some(notice::recalc_skipped(recalc.spoiled)),
            Ok(_) => None,
            Err(error) => Some(error),
        };
        with_sheet(hwnd, |state| {
            state.recalculating = None;
            if said.is_some() {
                let before = state.geom.banner_h;
                state.say(said);
                if state.geom.banner_h != before {
                    forget_clicks();
                }
            }
        });
        refresh(hwnd);
    }

    /// The cells have moved under the pointer: a click held would land on another, and what was
    /// typed after it with it.
    fn forget_clicks() {
        HELD.with_borrow_mut(|held| {
            if let Some(at) = held.iter().position(|(held, _)| is_mouse(held.message)) {
                held.truncate(at);
            }
        });
    }

    /// What `work` comes to; `None` when the program ends first.
    fn wait(hwnd: HWND, work: &Recalculating) -> Option<Recalculated> {
        // SAFETY: a live window. Under a dialog it is disabled, and the messages are the dialog's.
        if !unsafe { IsWindowEnabled(hwnd) }.as_bool() {
            loop {
                if let Some(done) = work.wait(Duration::from_secs(60)) {
                    return Some(done);
                }
            }
        }
        let started = Instant::now();
        let mut said = started;
        let mut longest = Duration::ZERO;
        loop {
            let turn = Instant::now();
            if let Some(done) = work.wait(TICK) {
                let held = HELD.with_borrow(VecDeque::len);
                crate::drive::recalculated(started.elapsed(), longest, held);
                return Some(done);
            }
            if !handle_waiting(hwnd) {
                return None;
            }
            if said.elapsed() > SAID && started.elapsed() > crate::opening::SOON {
                said = Instant::now();
                with_sheet(hwnd, |state| state.recalculating = Some(work.progress()));
                // SAFETY: a live window, all of it.
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            longest = longest.max(turn.elapsed());
        }
    }

    /// Handle the messages that can be, and hold the others; `false` when the program is to end.
    fn handle_waiting(hwnd: HWND) -> bool {
        let mut message = MSG::default();
        // SAFETY: a live local, and nothing is borrowed while a message is dispatched.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    PostQuitMessage(message.wParam.0 as i32);
                    return false;
                }
                let ours = message.hwnd == hwnd || IsChild(hwnd, message.hwnd).as_bool();
                match fate(message.message, message.wParam.0) {
                    Fate::Later if ours => hold(message),
                    Fate::Never if ours => {}
                    _ => {
                        DispatchMessageW(&raw const message);
                    }
                }
            }
        }
        true
    }

    /// Give `handle` what was held, each with the keys that were down when it came. An edit among
    /// them may owe a recalculation of its own, which is paid before the next.
    pub fn replay(hwnd: HWND, handle: impl Fn(&MSG)) {
        while let Some((mut message, held)) = HELD.with_borrow_mut(VecDeque::pop_front) {
            // SAFETY: neither call dispatches, and a window that is gone is an answer.
            let (there, focus) = unsafe { (IsWindow(Some(message.hwnd)).as_bool(), GetFocus()) };
            let key = (WM_KEYDOWN..=WM_SYSDEADCHAR).contains(&message.message);
            // What was typed goes where the keyboard is by now: the first letter opens the editor.
            if key && !focus.is_invalid() {
                message.hwnd = focus;
            } else if !there {
                continue;
            }
            DOWN.set(Some(keys()));
            hold_down(&held);
            handle(&message);
            if matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                follow_ups(&handle);
            }
            let_go();
            heed_changes(hwnd);
        }
    }

    /// Handle what a key was just turned into, a character or Alt+F4's close, before whatever was
    /// held after it.
    fn follow_ups(handle: &impl Fn(&MSG)) {
        let mut message = MSG::default();
        for (first, last) in [
            (WM_CHAR, WM_DEADCHAR),
            (WM_SYSCHAR, WM_SYSDEADCHAR),
            (WM_SYSCOMMAND, WM_SYSCOMMAND),
        ] {
            // SAFETY: a live local; nothing is borrowed.
            while unsafe { PeekMessageW(&raw mut message, None, first, last, PM_REMOVE) }.as_bool()
            {
                handle(&message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_clicks_wait_and_drawing_does_not() {
        for (message, wparam, expected) in [
            (0x0100, 0x41, Fate::Later), // WM_KEYDOWN
            (0x0102, 0x61, Fate::Later), // WM_CHAR
            (0x0201, 1, Fate::Later),    // WM_LBUTTONDOWN
            (0x0200, 1, Fate::Later),    // WM_MOUSEMOVE, dragging
            (0x0200, 0, Fate::Never),    // and not
            (0x020a, 0, Fate::Later),    // WM_MOUSEWHEEL
            (0x0010, 0, Fate::Later),    // WM_CLOSE
            (0x0111, 7, Fate::Later),    // WM_COMMAND
            (0x00a1, 5, Fate::Never),    // the menu bar
            (0x00a1, 2, Fate::Now),      // the title, which moves the window
            (0x000f, 0, Fate::Now),      // WM_PAINT
            (0x0005, 0, Fate::Now),      // WM_SIZE
            (0x0113, 1, Fate::Now),      // WM_TIMER
            (0x8002, 0, Fate::Now),      // the document has changed
        ] {
            assert_eq!(fate(message, wparam), expected, "{message:#06x} {wparam}");
        }
        assert!(is_mouse(0x0201) && !is_mouse(0x0100));
    }
}
