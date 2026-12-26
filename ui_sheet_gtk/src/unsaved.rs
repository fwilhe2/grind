// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The two questions asked before unsaved work is lost: when another document takes its place,
//! and when its window closes. Both GNOME windows compile this one file (`#[path]`,
//! `doc/suite.md`); whether there is anything to lose, and what saving is, stays with the window.

use grind_core::{tr, tr_later};
use libadwaita as adw;
use libadwaita::gtk;
use libadwaita::prelude::*;

use gtk::gio;

const BODY: &str = tr_later!("This document has changes that have not been saved.");

/// Ask whether the changes may be discarded; `then` runs when they may.
pub fn discard(window: &adw::ApplicationWindow, then: impl Fn() + 'static) {
    let dialog = adw::AlertDialog::new(
        Some(tr!("Discard unsaved changes?")),
        Some(grind_core::said(BODY)),
    );
    dialog.add_response("cancel", tr!("Cancel"));
    dialog.add_response("discard", tr!("Discard"));
    dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");
    dialog.choose(Some(window), gio::Cancellable::NONE, move |response| {
        if response == "discard" {
            then();
        }
    });
}

/// Ask what to do with the changes before closing; one of the two runs, or neither on Cancel.
pub fn close(
    window: &adw::ApplicationWindow,
    save: impl Fn() + 'static,
    discard: impl Fn() + 'static,
) {
    let dialog = adw::AlertDialog::new(
        Some(tr!("Save changes before closing?")),
        Some(grind_core::said(BODY)),
    );
    dialog.add_response("cancel", tr!("Cancel"));
    dialog.add_response("discard", tr!("Discard"));
    dialog.add_response("save", tr!("Save"));
    dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    dialog.choose(
        Some(window),
        gio::Cancellable::NONE,
        move |response| match response.as_str() {
            "save" => save(),
            "discard" => discard(),
            _ => {}
        },
    );
}
