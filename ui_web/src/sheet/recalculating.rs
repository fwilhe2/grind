// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A long recalculation in turns, so that the page scrolls, selects and takes what is typed
//! meanwhile (`doc/web-shell.md`, "A long recalculation").

use std::cell::Cell;

use grind_core::{tr, tr_n};
use grind_sheet::Recalc;
use wasm_bindgen_futures::spawn_local;

use super::Ui;
use crate::{opening, with_rc_shell};

/// How long one runs, in milliseconds, before the message line says how far it has got.
const WORTH_SAYING: f64 = 300.0;

/// Whether one is running, and whether every formula is to be recalculated next.
#[derive(Debug, Default)]
pub(super) struct Recalculating {
    running: Cell<bool>,
    asked: Cell<bool>,
}

/// Recalculate what an edit owes once the code that made it has returned, before the page is
/// painted.
pub(crate) fn after_a_change() {
    with_rc_shell(|shell| {
        spawn_local(async move { shell.sheet.recalculate().await });
    });
}

impl Ui {
    /// Recalculate every formula: F9.
    pub(super) fn recalc(&self) {
        self.recalculating.asked.set(true);
        after_a_change();
    }

    pub(crate) fn is_recalculating(&self) -> bool {
        self.recalculating.running.get()
    }

    async fn recalculate(&self) {
        if self.recalculating.running.replace(true) {
            return;
        }
        loop {
            let asked = self.recalculating.asked.take();
            if !self.app.take_recalc_owed() && !asked {
                break;
            }
            self.recalculate_once(asked).await;
        }
        self.recalculating.running.set(false);
    }

    async fn recalculate_once(&self, asked: bool) {
        let began = js_sys::Date::now();
        // The message line's own text, given back afterwards, and what it says meanwhile.
        let (mut before, mut said) = (String::new(), None::<String>);
        let mut pause = async |done: usize, total: usize| {
            if js_sys::Date::now() - began >= WORTH_SAYING {
                let now = match (done * 100).checked_div(total) {
                    Some(percent) => tr!("Recalculating… {percent}%", percent = percent),
                    None => tr!("Recalculating…").to_owned(),
                };
                let was = self.message.replace(now.clone());
                if said.replace(now) != Some(was.clone()) {
                    before = was;
                }
                self.request_repaint();
            }
            opening::next_turn().await;
        };
        let turned = (self.app)
            .recalc_in_turns(asked, &js_sys::Date::now, &mut pause)
            .await;
        if said.is_some_and(|said| *self.message.borrow() == said) {
            self.message.replace(before);
            self.request_repaint();
        }
        let Some(turned) = turned else {
            return;
        };
        if let Some(refused) = turned.refused {
            self.set_message(refused.to_string());
        } else if asked {
            self.set_message(recalculated(turned.recalc));
        } else if turned.recalc.spoiled > 0 {
            self.set_message(skipped(turned.recalc.spoiled));
        }
    }
}

/// What F9 says it did.
fn recalculated(recalc: Recalc) -> String {
    let done = tr_n!(
        "Recalculated {count} cell",
        "Recalculated {count} cells",
        recalc.changed
    );
    match recalc.spoiled {
        0 => done,
        spoiled => tr!(
            "{done}; {spoiled} left alone, since grind does not have their functions",
            done = done,
            spoiled = spoiled
        ),
    }
}

/// What is said of an edit after which some cells keep the value they were saved with.
pub(super) fn skipped(cells: usize) -> String {
    tr_n!(
        "{count} cell skipped recalculating — press Recalc",
        "{count} cells skipped recalculating — press Recalc",
        cells
    )
}
