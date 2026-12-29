// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A spreadsheet recalculated on a worker thread, which holds only a read lock: the window is
//! drawn meanwhile. The keys pressed until it is done are the event loop's to keep, since a write
//! waiting behind that lock would stop the drawing.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

use grind_core::tr;
use grind_sheet::{App, Recalc};

/// The worker's name, by which a panic hook tells it from the thread that draws.
pub const RECALCULATION_WORKER: &str = "recalculating";

/// A recalculation on its way.
pub struct Recalculating {
    /// Whether it was asked for, rather than owed by an edit.
    asked: bool,
    answer: Receiver<Result<Option<Recalc>, String>>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
}

/// What a recalculation came to: `None` when the document changed while it was computed.
pub struct Recalculated {
    pub asked: bool,
    pub result: Result<Option<Recalc>, String>,
}

impl Recalculating {
    /// Start recalculating `app`. One an edit owed is part of that edit's undo step, and does not
    /// replace a saved value by an error; one `asked` for is a step of its own, and does.
    #[must_use]
    pub fn start(app: Arc<App>, asked: bool) -> Self {
        let (send, answer) = channel();
        let (done, total) = <(Arc<AtomicUsize>, Arc<AtomicUsize>)>::default();
        let (so_far, in_all) = (done.clone(), total.clone());
        let worker = std::thread::Builder::new()
            .name(RECALCULATION_WORKER.to_owned())
            .stack_size(crate::READER_STACK)
            .spawn(move || {
                let result = app.recalc_in_place(!asked, asked, |done, total| {
                    so_far.store(done, Ordering::Relaxed);
                    in_all.store(total, Ordering::Relaxed);
                });
                drop(send.send(result.map_err(|error| error.to_string())));
            });
        // A thread that could not start leaves no sender, which `wait` reports.
        drop(worker);
        Recalculating {
            asked,
            answer,
            done,
            total,
        }
    }

    /// What it came to, if it is done within `time`.
    #[must_use]
    pub fn wait(&self, time: Duration) -> Option<Recalculated> {
        let result = match self.answer.recv_timeout(time) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => Err(tr!("Recalculation failed").to_owned()),
        };
        Some(Recalculated {
            asked: self.asked,
            result,
        })
    }

    /// How far it has got, for the status row.
    #[must_use]
    pub fn progress(&self) -> String {
        let done = self.done.load(Ordering::Relaxed);
        match (done * 100).checked_div(self.total.load(Ordering::Relaxed)) {
            Some(percent) => tr!("Recalculating… {percent}%", percent = percent),
            None => tr!("Recalculating…").to_owned(),
        }
    }
}
