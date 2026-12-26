// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A window's recovery copy, and how work left behind is offered (`doc/recovery.md`). Both GNOME
//! windows compile this one file (`#[path]`, `doc/suite.md`); putting the document into a window
//! stays with the window.

use grind_core::tr;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::SystemTime;

use libadwaita as adw;
use libadwaita::gtk;
use libadwaita::prelude::*;

use grind_core::DocumentKind;
use grind_open::{Copier, Keeper, Left, Taken};
use gtk::{gio, glib};

/// The copy of the document one window has open.
pub struct Recovery(RefCell<Option<Keeper>>);

impl Recovery {
    pub fn new(copier: Copier) -> Recovery {
        let folder = grind_open::recovery_folder();
        Recovery(RefCell::new(
            folder.map(|folder| Keeper::new(folder, copier)),
        ))
    }

    /// The document, called `name` and saved at `path`, was edited.
    pub fn edited(&self, name: &str, path: Option<&Path>) {
        if let Some(keeper) = &*self.0.borrow() {
            keeper.belongs(name, path);
            keeper.edited();
        }
    }

    /// The document was saved, or another took its place.
    pub fn let_go(&self) {
        if let Some(keeper) = &*self.0.borrow() {
            keeper.let_go();
        }
    }

    /// The window now shows what was left behind, and goes on with that copy.
    pub fn resume(&self, taken: Taken, copier: Copier) {
        self.let_go();
        self.0.replace(Some(Keeper::resume(taken, copier)));
    }

    /// The window closes, its document saved or given up.
    pub fn close(&self) {
        self.let_go();
        self.0.take();
    }
}

/// What to say once `left` is in a window.
pub fn said(left: &Left) -> &'static str {
    if left.is_overtaken() {
        tr!("Recovered. The file was changed since, so Save asks for a new name")
    } else {
        tr!("Recovered. Save to keep it")
    }
}

/// Offer what is there to recover: for a window on the file at `path` its own work, as a toast;
/// for an empty one everything of its `kind`, as a list.
pub fn offer(
    window: &adw::ApplicationWindow,
    toasts: &adw::ToastOverlay,
    kind: DocumentKind,
    path: Option<&Path>,
    recover: impl Fn(Left) + 'static,
) {
    let folder = grind_open::recovery_folder();
    let mut found = folder.map_or_default(|folder| grind_open::left_behind(&folder));
    found.retain(|left| left.kind == kind && path.is_none_or(|path| left.is_of(path)));
    match (path, found.is_empty()) {
        (_, true) => {}
        (None, false) => list(found, recover).present(Some(window)),
        (Some(_), false) => {
            let left = found.swap_remove(0);
            let ago = left.ago(SystemTime::now());
            let toast = adw::Toast::builder()
                .title(tr!("Unsaved work on this file was kept {ago}", ago = ago))
                .button_label(tr!("Recover"))
                .timeout(0)
                .build();
            toast.connect_button_clicked(move |_| recover(left.clone()));
            toasts.add_toast(toast);
        }
    }
}

/// The dialog: a row for each, which opens it, with a button that discards it.
fn list(found: Vec<Left>, recover: impl Fn(Left) + 'static) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(
        Some(tr!("Recover Unsaved Work?")),
        Some(tr!(
            "grind ended before this was saved. Choose a document to go on with it."
        )),
    );
    dialog.add_response("later", tr!("Later"));
    dialog.set_close_response("later");
    let rows = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let recover = Rc::new(recover);
    for left in found {
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(left.name())
            .subtitle(left.ago(SystemTime::now()))
            .activatable(true)
            .build();
        let discard = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text(tr!("Discard {name}", name = left.name()))
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        discard.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            #[weak]
            rows,
            #[weak]
            row,
            #[strong]
            left,
            move |_| {
                let (left, over) = (left.clone(), dialog.clone());
                confirm(&over, move || {
                    left.discard();
                    rows.remove(&row);
                    if rows.first_child().is_none() {
                        dialog.close();
                    }
                });
            }
        ));
        row.add_suffix(&discard);
        row.connect_activated(glib::clone!(
            #[weak]
            dialog,
            #[strong]
            recover,
            move |_| {
                dialog.close();
                recover(left.clone());
            }
        ));
        rows.append(&row);
    }
    dialog.set_extra_child(Some(&rows));
    dialog
}

fn confirm(over: &adw::AlertDialog, then: impl FnOnce() + 'static) {
    let dialog = adw::AlertDialog::new(
        Some(tr!("Discard This Work?")),
        Some(tr!("It is kept nowhere else.")),
    );
    dialog.add_responses(&[("cancel", tr!("Cancel")), ("discard", tr!("Discard"))]);
    dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");
    dialog.choose(Some(over), gio::Cancellable::NONE, move |response| {
        if response == "discard" {
            then();
        }
    });
}

#[cfg(test)]
pub mod tests {
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};

    /// Which part a test process started by [`killed_and_recovered`] plays.
    const PART: &str = "GRIND_TEST_RECOVERY";
    /// What such a process ends with when it has no display.
    const NO_DISPLAY: i32 = 77;

    fn part(test: &str, part: &str, home: &Path) -> Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env(PART, part)
            .env("XDG_STATE_HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .env("XDG_DATA_HOME", home)
            .spawn()
            .unwrap()
    }

    pub fn copies() -> usize {
        copies_in(&grind_open::recovery_folder().unwrap())
    }

    fn copies_in(folder: &Path) -> usize {
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let copy = |path: PathBuf| path.extension().is_some_and(|kind| kind == "copy");
        files.filter(|file| copy(file.path())).count()
    }

    /// Run `edit` in a process with a window, kill it once there is a copy, and run `recover` in
    /// another. `test` is the calling test, which each of them runs again.
    pub fn killed_and_recovered(test: &str, edit: impl FnOnce(), recover: impl FnOnce()) {
        if let Ok(part) = std::env::var(PART) {
            if super::gtk::init().is_err() || super::adw::init().is_err() {
                std::process::exit(NO_DISPLAY);
            }
            return if part == "edit" { edit() } else { recover() };
        }
        // The other window's test may be running beside this one.
        let home = std::env::temp_dir().join(concat!(env!("CARGO_PKG_NAME"), "-recovery"));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let mut first = part(test, "edit", &home);
        let began = Instant::now();
        while copies_in(&home.join("grind/recovery")) == 0 {
            assert!(began.elapsed() < Duration::from_mins(1), "no copy");
            if let Some(ended) = first.try_wait().unwrap() {
                assert_eq!(ended.code(), Some(NO_DISPLAY), "it ended by itself");
                return eprintln!("skipped: no display");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        first.kill().unwrap();
        first.wait().unwrap();
        assert!(part(test, "recover", &home).wait().unwrap().success());
    }
}
