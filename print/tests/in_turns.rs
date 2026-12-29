// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `typeset_in_turns` sets the pages `typeset` does, and pauses for every paragraph and page.

use std::pin::pin;
use std::task::{Context, Poll, Waker};

use grind_print::text::{Options, typeset, typeset_in_turns};
use grind_print::{Fonts, Typesetter};
use grind_text::App;

#[test]
fn pages_set_in_turns_are_the_same() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    for (file, options) in [
        ("doc/user-guide.fodt", Options::default()),
        ("doc/user-guide.md", Options::in_room(500.0)),
        ("text/tests/data/numbered-list.fodt", Options::default()),
    ] {
        let app = App::new();
        let bytes = std::fs::read(format!("{root}/{file}")).unwrap();
        app.open_bytes(file, &bytes).unwrap();
        let whole = typeset(&app, &Typesetter::new(Fonts::bundled()), &options);

        let setter = Typesetter::new(Fonts::bundled());
        let mut pauses = 0;
        let set = {
            // Not ready the first time it is asked, as a turn given away is not.
            let mut pause = async || {
                pauses += 1;
                let mut asked = false;
                std::future::poll_fn(|_| {
                    if std::mem::replace(&mut asked, true) {
                        Poll::Ready(())
                    } else {
                        Poll::Pending
                    }
                })
                .await;
            };
            let mut setting = pin!(typeset_in_turns(&app, &setter, &options, &mut pause));
            loop {
                let mut context = Context::from_waker(Waker::noop());
                if let Poll::Ready(set) = setting.as_mut().poll(&mut context) {
                    break set;
                }
            }
        };
        assert!(set.pages == whole.pages, "{file}: other pages");
        assert_eq!(set.outline, whole.outline, "{file}");
        assert!(pauses >= app.block_count() + set.pages.len(), "{file}");
    }
}
