// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Asking the other GNOME window of the suite to do something, over the session bus, through the
//! `org.freedesktop.Application` interface every `GApplication` answers on. The bus starts it
//! when it is not running — from its D-Bus service file, and from its Flatpak, where its program
//! is not this one's to start — and a running one opens the file in a window of its own rather
//! than raising the window it had. The same file is in `ui_sheet_gtk` and `ui_text_gtk`, but for
//! [`activate`], which only the spreadsheet asks of the word processor.

use std::collections::HashMap;
use std::path::Path;

use libadwaita::gtk::{gio, glib};
use libadwaita::prelude::*;

/// Open `path` in the application `id`.
pub fn open(id: &'static str, path: &Path, fallback: impl FnOnce() + 'static) {
    let uri = gio::File::for_path(path).uri().to_string();
    let parameters = (vec![uri], HashMap::<String, glib::Variant>::new());
    call(id, "Open", parameters.to_variant(), fallback);
}

/// Run the application action `action` of the application `id`.
pub fn activate(id: &'static str, action: &str, fallback: impl FnOnce() + 'static) {
    let parameters = (
        action.to_owned(),
        Vec::<glib::Variant>::new(),
        HashMap::<String, glib::Variant>::new(),
    );
    call(id, "ActivateAction", parameters.to_variant(), fallback);
}

/// `fallback` runs when the bus has no such application to start: a build run from the source
/// tree, whose service file is not installed.
fn call(
    id: &'static str,
    method: &'static str,
    parameters: glib::Variant,
    fallback: impl FnOnce() + 'static,
) {
    let path = format!("/{}", id.replace('.', "/"));
    glib::spawn_future_local(async move {
        let asked = async {
            let bus = gio::bus_get_future(gio::BusType::Session).await?;
            bus.call_future(
                Some(id),
                &path,
                "org.freedesktop.Application",
                method,
                Some(&parameters),
                None,
                gio::DBusCallFlags::NONE,
                30_000,
            )
            .await
        };
        if asked.await.is_err() {
            fallback();
        }
    });
}
