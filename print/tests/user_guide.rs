// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The user guide's table of contents is up to date, its pages set in the bundled fonts so the
//! numbers are the same on every machine.

use grind_print::{Fonts, Options, update_contents};
use grind_text::App;

#[test]
fn the_user_guides_table_of_contents_is_up_to_date() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../doc/user-guide.fodt");
    let app = App::new();
    app.open_file(std::path::Path::new(path)).unwrap();
    assert!(app.has_contents(), "the guide has a table of contents");
    assert!(
        !update_contents(&app, Fonts::bundled(), &Options::default()).unwrap(),
        "doc/user-guide.fodt's table of contents is out of date: run \
         `grind text contents doc/user-guide.fodt --bundled-fonts`, then export the Markdown"
    );
}
