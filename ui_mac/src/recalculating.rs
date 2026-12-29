// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A spreadsheet recalculated on a worker while the windows go on being drawn. The worker holds a
//! read lock, so nothing may be written meanwhile: keys, clicks and scrolling are taken off the
//! queue and put back at its front afterwards (`doc/macos-shell.md`, decision 5).

/// Whether an event waits for the recalculation, by `NSEventType`'s number. The pointer passing
/// over, and what AppKit and the system tell each other, do not.
fn waits(event: usize) -> bool {
    // Buttons and drags, keys, the wheel, the other buttons, and the trackpad's gestures.
    matches!(event, 1..=4 | 6 | 7 | 10..=12 | 18..=20 | 22 | 25..=27 | 29..=34)
}

/// Whether an event is meant for whatever was under the pointer.
fn points(event: usize) -> bool {
    waits(event) && !matches!(event, 10..=12)
}

#[cfg(target_os = "macos")]
pub use mac::{pay, recalculate, running, soon};

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use grind_open::{Recalculated, Recalculating};
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSWindow};
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSString, NSTimer};

    use super::{points, waits};
    use crate::banner::Action;
    use crate::grid_view::Pane;
    use crate::notice;

    /// How long each turn waits for an event, in seconds.
    const TICK: f64 = 0.01;
    /// How long a recalculation may take before the title bar says so, and how often it says how
    /// far it has got.
    const SOON: Duration = Duration::from_millis(400);
    const SAID: Duration = Duration::from_millis(150);

    thread_local! {
        static RUNNING: Cell<bool> = const { Cell::new(false) };
    }

    /// Whether a worker is recalculating.
    pub fn running() -> bool {
        RUNNING.get()
    }

    /// Pay what `pane`'s document owes once whatever changed it is over: a change is told from
    /// inside the change, where nothing may wait.
    pub fn soon(pane: &Rc<Pane>) {
        later(pane, 0.0);
    }

    fn later(pane: &Rc<Pane>, seconds: f64) {
        let pane = Rc::downgrade(pane);
        let block = RcBlock::new(move |_| {
            let Some(pane) = pane.upgrade() else {
                return;
            };
            if running() {
                later(&pane, 0.1);
            } else {
                pay(&pane);
            }
        });
        // SAFETY: the timer is this thread's run loop's, the main one, so the block stays on it.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, false, &block) };
    }

    /// Recalculate what the last edits owe, as part of the last one's undo step.
    pub fn pay(pane: &Rc<Pane>) {
        while !running() && pane.app.take_recalc_owed() {
            run(pane, false);
        }
    }

    /// ⌘=: every formula, as an undo step of its own.
    pub fn recalculate(pane: &Rc<Pane>) {
        if !running() {
            run(pane, true);
        }
    }

    fn run(pane: &Rc<Pane>, asked: bool) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let window = pane.window();
        let subtitle = window.as_ref().map(|window| window.subtitle());
        let mut held = Vec::new();
        let result = loop {
            RUNNING.set(true);
            let work = Recalculating::start(pane.app.clone(), asked);
            let done = wait(&app, window.as_deref(), &work, &mut held);
            RUNNING.set(false);
            match done.result {
                // The document changed meanwhile, as a screen reader's request can.
                Ok(None) => {}
                Ok(Some(recalc)) => break Ok(recalc),
                Err(error) => break Err(error),
            }
        };
        if let (Some(window), Some(subtitle)) = (&window, &subtitle) {
            window.setSubtitle(subtitle);
        }
        // The core told the worker's thread, which has no windows.
        pane.recalculated(asked && matches!(&result, Ok(recalc) if recalc.changed > 0));
        let hidden = pane.banner_hidden();
        match result {
            Ok(recalc) if asked => pane.say(Some((
                &notice::recalculated(recalc.changed, recalc.spoiled),
                None,
            ))),
            Ok(recalc) if recalc.spoiled > 0 => pane.say(Some((
                &notice::recalc_skipped(recalc.spoiled),
                Some(Action::RecalculateAnyway),
            ))),
            Ok(_) => {}
            Err(error) => pane.say(Some((&error, None))),
        }
        // The banner has moved the cells under the pointer: a click held would land on another,
        // and what was typed after it with it.
        if hidden
            && !pane.banner_hidden()
            && let Some(at) = held.iter().position(|event| points(event.r#type().0))
        {
            held.truncate(at);
        }
        for event in held.iter().rev() {
            app.postEvent_atStart(event, true);
        }
    }

    fn wait(
        app: &NSApplication,
        window: Option<&NSWindow>,
        work: &Recalculating,
        held: &mut Vec<Retained<NSEvent>>,
    ) -> Recalculated {
        // A dialog that waits for an answer has the events to itself.
        let turn = if app.modalWindow().is_some() {
            Duration::from_secs(60)
        } else {
            Duration::ZERO
        };
        let started = Instant::now();
        let (mut said, mut longest) = (started, Duration::ZERO);
        loop {
            if let Some(done) = work.wait(turn) {
                crate::drive::recalculated(started.elapsed(), longest, held.len());
                return done;
            }
            if !turn.is_zero() {
                continue;
            }
            crate::drive::meanwhile(app);
            let since = Instant::now();
            handle_waiting(app, held);
            if let Some(window) = window
                && started.elapsed() > SOON
                && said.elapsed() > SAID
            {
                said = Instant::now();
                window.setSubtitle(&NSString::from_str(&work.progress()));
            }
            longest = longest.max(since.elapsed());
        }
    }

    /// Hand on the events that can be handled, and hold the others.
    fn handle_waiting(app: &NSApplication, held: &mut Vec<Retained<NSEvent>>) {
        let until = NSDate::dateWithTimeIntervalSinceNow(TICK);
        // SAFETY: the default run-loop mode is a constant Foundation exports.
        let mode = unsafe { NSDefaultRunLoopMode };
        while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            Some(&until),
            mode,
            true,
        ) {
            if waits(event.r#type().0) {
                held.push(event);
            } else {
                app.sendEvent(&event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_clicks_wait_and_the_rest_does_not() {
        // A button down, a drag, a key, a modifier, the wheel, a pinch.
        for event in [1, 6, 10, 12, 22, 30] {
            assert!(waits(event), "{event}");
        }
        // The pointer moving, entering, leaving; AppKit's, the system's, the application's own.
        for event in [5, 8, 9, 13, 14, 15] {
            assert!(!waits(event), "{event}");
        }
        assert!(points(1) && points(22) && !points(10) && !points(5));
    }
}
