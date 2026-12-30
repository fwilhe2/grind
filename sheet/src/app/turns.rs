// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A recalculation done in turns, for a program whose one thread also draws and listens, such as a
//! browser's page (`doc/web-shell.md`, "A long recalculation"). It is calculated from a copy, so
//! the document can be read meanwhile. Cells typed wait for it ([`App::enter_after`]), and any
//! other edit finishes it first, so that every edit is applied to a calculated document and each
//! undo step gives one back.

use std::collections::VecDeque;

use super::super::{check_formula, recalc, typed_edits, whole_arrays};
use crate::{Action, App, CellValue, Error, Pos, Recalc, RecalcMode, Result};

/// What waits for the recalculation under way.
#[derive(Debug, Default)]
pub(crate) struct Turns {
    /// Every formula, as an undo step of its own, rather than what the last edit owes.
    asked: bool,
    typed: VecDeque<(usize, Pos, String)>,
}

impl Turns {
    /// What was last typed into a cell.
    pub(crate) fn typed_in(&self, sheet: usize, pos: Pos) -> Option<&str> {
        let mut last_first = self.typed.iter().rev();
        let cell = last_first.find(|(s, p, _)| (*s, *p) == (sheet, pos))?;
        Some(&cell.2)
    }
}

/// What [`App::recalc_in_turns`] did.
#[derive(Debug, Default)]
pub struct Turned {
    /// The recalculation asked for, or the last of those that edits owed.
    pub recalc: Recalc,
    /// Why a cell typed meanwhile was refused.
    pub refused: Option<Error>,
}

impl App {
    /// [`App::recalc`] when `asked`, or else what the last edit owes ([`App::defer_recalc`]), and
    /// then the cells typed meanwhile, with what they owe. `pause` is awaited every 40 ms by `now`,
    /// the time in milliseconds, with `(formulas done, formulas in all)`. `None` when another edit
    /// finished it.
    pub async fn recalc_in_turns(
        &self,
        asked: bool,
        now: &dyn Fn() -> f64,
        pause: &mut impl AsyncFnMut(usize, usize),
    ) -> Option<Turned> {
        let mut turned = Turned::default();
        let mut every = asked;
        loop {
            let (version, doc) = {
                let mut state = self.state.write().unwrap();
                state.recalc_owed = false;
                state.turns.get_or_insert_default().asked = every;
                (state.version, recalc::snapshot(&state.doc))
            };
            let settled = doc.edits.settled.as_deref().filter(|_| !every);
            let due = settled.and_then(|settled| Some((settled, settled.due(&doc)?)));
            let due = due.as_ref().map(|(settled, due)| (*settled, due));
            let mut formulas = 0;
            let done = recalc::calculate_in_turns(&doc, due, now, async |done, all| {
                formulas = all;
                pause(done, all).await;
            })
            .await;
            let done = done
                .reading_in_turns(&doc, now, &mut async || pause(formulas, formulas).await)
                .await;
            let spoiled = {
                let state = self.state.read().unwrap();
                if state.version != version {
                    return None;
                }
                recalc::beyond_this_build(&doc, state.undo.last(), &done.errors())
            };
            let recalc = self.aside(|| self.store_recalc(version, done, spoiled, !every, every))?;
            if every || !asked {
                turned.recalc = recalc;
            }
            every = false;
            while !self.take_recalc_owed() {
                let Some((sheet, pos, input)) = self.next_typed() else {
                    self.state.write().unwrap().turns = None;
                    return Some(turned);
                };
                let entered = self.aside(|| self.enter(sheet, pos, &input, RecalcMode::Document));
                turned.refused = entered.err().or(turned.refused);
            }
        }
    }

    /// [`App::enter`] once the recalculation in turns is done; `false` when there is none, and
    /// nothing was kept.
    pub fn enter_after(&self, sheet: usize, pos: Pos, input: &str) -> Result<bool> {
        let mut state = self.state.write().unwrap();
        if state.turns.is_none() {
            return Ok(false);
        }
        if state.doc.sheet(sheet).is_none() {
            return Err(Error::NoSuchSheet(sheet));
        }
        // Whoever typed it is told now of what is wrong with it, but for a formula's result.
        check_formula(&state.doc, input)?;
        let edits = if input.starts_with('=') {
            let value = CellValue::Empty;
            vec![Action::SetCell { sheet, pos, value }]
        } else {
            let (kind, edits, _) = typed_edits(&state.doc, sheet, pos, input, None);
            if let Some((crate::validation::Severity::Stop, why)) =
                crate::objection(&state.doc, sheet, pos, kind, &edits)
            {
                return Err(Error::NotAccepted(why));
            }
            edits
        };
        whole_arrays(&state.doc, &edits)?;
        if let Some(turns) = &mut state.turns {
            turns.typed.push_back((sheet, pos, input.to_owned()));
        }
        Ok(true)
    }

    /// Finish the recalculation being done in turns, and what waits for it, without a turn more.
    pub(crate) fn finish_recalc(&self) {
        let Some(turns) = self.state.write().unwrap().turns.take() else {
            return;
        };
        let pay = |asked: bool| {
            let _ = self.recalc_in_place(!asked, asked, |_, _| ());
        };
        pay(turns.asked);
        for (sheet, pos, input) in turns.typed {
            let _ = self.enter(sheet, pos, &input, RecalcMode::Document);
            if self.take_recalc_owed() {
                pay(false);
            }
        }
    }

    /// Calculate everything that is owed, now: before the document is written.
    pub fn settle(&self) {
        self.finish_recalc();
        if self.take_recalc_owed() {
            let _ = self.recalc_in_place(true, false, |_, _| ());
        }
    }

    fn next_typed(&self) -> Option<(usize, Pos, String)> {
        self.state
            .write()
            .unwrap()
            .turns
            .as_mut()?
            .typed
            .pop_front()
    }

    /// `edit`, which is the recalculation's own and does not finish it first.
    fn aside<T>(&self, edit: impl FnOnce() -> T) -> T {
        let turns = self.state.write().unwrap().turns.take();
        let came_to = edit();
        self.state.write().unwrap().turns = turns;
        came_to
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    fn at(address: &str) -> Pos {
        let start = crate::a1::parse(address).unwrap().start;
        Pos::new(start.row.unwrap().index, start.col.unwrap().index)
    }

    fn shown(app: &App, address: &str) -> String {
        app.input_text(0, at(address)).unwrap()
    }

    fn value(app: &App, address: &str) -> CellValue {
        app.state.read().unwrap().doc.sheets[0].get(at(address))
    }

    /// A1 is read by a formula in each row of B, which reads the one below it, so that B1 needs
    /// them all. Not settled, so that an edit owes them all.
    fn chain(rows: u32) -> App {
        let app = App::new();
        let enter = |address: &str, input: &str| {
            app.enter(0, at(address), input, RecalcMode::No).unwrap();
        };
        enter("A1", "1");
        for row in 1..=rows {
            enter(&format!("B{row}"), &format!("=[.B{}]+[.A1]", row + 1));
        }
        enter(&format!("B{}", rows + 1), "0");
        app.defer_recalc(true);
        app
    }

    /// Play `app`'s recalculation, with `meanwhile` at its first pause; how many pauses it took.
    fn play(app: &App, asked: bool, meanwhile: impl Fn(&App)) -> (usize, Option<Turned>) {
        // A clock on which each look takes a while.
        let time = Cell::new(0.0);
        let now = || {
            time.set(time.get() + 15.0);
            time.get()
        };
        let mut pauses = 0;
        let turned = {
            let mut pause = async |done: usize, all: usize| {
                assert!(done <= all);
                if pauses == 0 {
                    meanwhile(app);
                }
                pauses += 1;
            };
            let work = pin!(app.recalc_in_turns(asked, &now, &mut pause));
            match work.poll(&mut Context::from_waker(Waker::noop())) {
                Poll::Ready(turned) => turned,
                Poll::Pending => panic!("nothing here waits"),
            }
        };
        (pauses, turned)
    }

    fn owing(rows: u32) -> App {
        let app = chain(rows);
        app.enter(0, at("A1"), "2", RecalcMode::Document).unwrap();
        assert!(app.take_recalc_owed());
        app
    }

    #[test]
    fn a_chain_read_from_its_end_is_calculated_in_turns() {
        let app = owing(600);
        let (pauses, turned) = play(&app, false, |_| ());
        assert!(pauses > 5, "{pauses}");
        assert_eq!(value(&app, "B1"), CellValue::Number(1200.0));
        assert_eq!(value(&app, "B600"), CellValue::Number(2.0));
        assert!(turned.unwrap().refused.is_none());
        // It is part of the edit that owed it.
        assert!(app.undo());
        assert_eq!(shown(&app, "A1"), "1");
        assert_eq!(value(&app, "B1"), CellValue::Number(1.0));
    }

    #[test]
    fn what_is_typed_meanwhile_comes_after_it_in_order() {
        let app = owing(600);
        let (_, turned) = play(&app, false, |app| {
            assert!(app.enter_after(0, at("A1"), "3").unwrap());
            assert!(app.enter_after(0, at("A2"), "=[.B1]").unwrap());
            assert!(app.enter_after(0, at("A3"), "=1+").is_err());
            assert_eq!(shown(app, "A1"), "3");
            assert_eq!(value(app, "A1"), CellValue::Number(2.0));
            assert_eq!(shown(app, "A2"), "=B1");
        });
        assert!(turned.is_some());
        assert_eq!(value(&app, "B1"), CellValue::Number(1800.0));
        assert_eq!(value(&app, "A2"), CellValue::Number(1800.0));
        assert!(app.undo() && app.undo());
        assert_eq!(shown(&app, "A1"), "2");
        assert_eq!(value(&app, "B1"), CellValue::Number(1200.0));
        assert!(!app.enter_after(0, at("A1"), "9").unwrap());
    }

    #[test]
    fn another_edit_finishes_it_first() {
        let app = owing(600);
        let (_, turned) = play(&app, false, |app| {
            assert!(app.enter_after(0, at("A1"), "3").unwrap());
            app.insert_rows(0, 0, 1).unwrap();
            assert_eq!(value(app, "B2"), CellValue::Number(1800.0));
        });
        assert!(turned.is_none());
        assert_eq!(shown(&app, "A2"), "3");
        assert!(app.undo());
        assert_eq!(value(&app, "B1"), CellValue::Number(1800.0));
        assert!(app.undo());
        assert_eq!(value(&app, "B1"), CellValue::Number(1200.0));
    }

    #[test]
    fn one_asked_for_is_a_step_of_its_own() {
        let app = owing(600);
        let (_, turned) = play(&app, true, |_| ());
        assert_eq!(turned.unwrap().recalc.changed, 600);
        assert!(app.undo());
        assert_eq!(shown(&app, "A1"), "2");
    }

    #[test]
    fn a_document_opened_meanwhile_is_left_alone() {
        let app = owing(600);
        let (_, turned) = play(&app, false, |app| {
            app.open_document(crate::Document::default()).unwrap();
        });
        assert!(turned.is_none());
        assert_eq!(value(&app, "B1"), CellValue::Empty);
        assert!(!app.undo());
    }
}
