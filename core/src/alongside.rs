// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Two pieces of work at once, where the machine has threads. **\[GENERIC\]**

use std::thread;

/// What both give, `aside` run on a thread of its own while `here` runs on this one. Where no
/// thread can be had, as in a browser, one runs after the other.
pub fn alongside<A: Send, B>(aside: impl Fn() -> A + Sync, here: impl FnOnce() -> B) -> (A, B) {
    thread::scope(|scope| {
        let other = thread::Builder::new().spawn_scoped(scope, &aside);
        let here = here();
        let aside = other.map_or_else(
            |_| aside(),
            |other| {
                other
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            },
        );
        (aside, here)
    })
}

#[cfg(test)]
mod tests {
    use super::alongside;

    #[test]
    fn both_answers_come_back_each_in_its_place() {
        let words = ["one".to_owned(), "two".to_owned()];
        assert_eq!(
            alongside(|| words.len(), || words.concat()),
            (2, "onetwo".to_owned())
        );
    }

    #[test]
    #[should_panic(expected = "the reason")]
    fn a_panic_on_the_other_thread_keeps_its_message() {
        alongside(|| panic!("the reason"), || ());
    }
}
