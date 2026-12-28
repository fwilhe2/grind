// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! *Preferences* — the person's settings for every document (`doc/settings.md`), as
//! `grind_spell::preference::sections` lists them, on two pages: General, and Languages, which
//! *Languages…* opens. A change is written at once; a setting a variable decides is shown with the
//! variable's name and cannot be changed here. *Document Settings* is about one document and stays
//! apart.
//!
//! Both GNOME windows compile this one file (`#[path]`, `doc/suite.md`).

use std::rc::Rc;

use grind_core::tr;
use libadwaita as adw;
use libadwaita::gtk;
use libadwaita::prelude::*;

pub use grind_spell::preference::Page;
use grind_spell::preference::{Control, Preference, prefer, sections};

/// The setting that nothing on the screen follows until the next start.
const LANGUAGE: &str = "language";

/// Open Preferences over `window` at `shown`. `changed` is told the key of each setting that was
/// written, for the window to follow it.
pub fn present(window: &impl IsA<gtk::Widget>, shown: Page, changed: impl Fn(&str) + 'static) {
    let dialog = adw::PreferencesDialog::builder()
        .title(tr!("Preferences"))
        .search_enabled(false)
        .build();
    let changed: Rc<dyn Fn(&str)> = Rc::new(changed);
    let mut sections = sections();
    for (page, title, icon) in [
        (Page::General, tr!("General"), "preferences-system-symbolic"),
        (
            Page::Languages,
            tr!("Languages"),
            "preferences-desktop-locale-symbolic",
        ),
    ] {
        let into = adw::PreferencesPage::builder()
            .title(title)
            .icon_name(icon)
            .build();
        for section in sections.extract_if(.., |one| one.page == page) {
            let group = adw::PreferencesGroup::builder()
                .title(section.title)
                .description(section.about.unwrap_or_default())
                .build();
            for preference in &section.rows {
                group.add(&row(preference, &dialog, &changed));
            }
            if section.dictionary {
                let words = adw::ActionRow::builder()
                    .title(tr!("Personal Dictionary…"))
                    .activatable(true)
                    .action_name("win.personal-dictionary")
                    .build();
                words.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                group.add(&words);
            }
            into.add(&group);
        }
        dialog.add(&into);
        if page == shown {
            dialog.set_visible_page(&into);
        }
    }
    dialog.present(Some(window));
}

/// One setting's row, writing what it is given and saying on `dialog` when that fails.
fn row(
    preference: &Preference,
    dialog: &adw::PreferencesDialog,
    changed: &Rc<dyn Fn(&str)>,
) -> gtk::Widget {
    let key = preference.key;
    let toast = {
        let dialog = dialog.downgrade();
        move |said: &str| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.add_toast(adw::Toast::new(said));
            }
        }
    };
    let write = {
        let changed = changed.clone();
        move |value: &str| match prefer(key, value) {
            Ok(()) => {
                if key == LANGUAGE {
                    toast(tr!(
                        "Close every window and start again to see the language."
                    ));
                }
                changed(key);
            }
            Err(why) => toast(&why),
        }
    };
    if let Some(variable) = &preference.locked {
        return adw::ActionRow::builder()
            .title(preference.title)
            .subtitle(tr!(
                "{value} — {variable} is set and decides",
                value = preference.shown(),
                variable = variable
            ))
            .build()
            .upcast();
    }
    let row: gtk::Widget = match &preference.control {
        Control::Switch => {
            let row = adw::SwitchRow::builder()
                .title(preference.title)
                .active(preference.value == "on")
                .build();
            row.connect_active_notify(move |row| {
                write(if row.is_active() { "on" } else { "off" });
            });
            row.upcast()
        }
        Control::Choice(choices) => {
            let labels: Vec<&str> = (choices.iter())
                .map(|(_, label)| grind_core::said(label))
                .collect();
            let at = choices
                .iter()
                .position(|(value, _)| *value == preference.value)
                .unwrap_or(0);
            let row = adw::ComboRow::builder()
                .title(preference.title)
                .subtitle(preference.under().unwrap_or_default())
                .model(&gtk::StringList::new(&labels))
                .selected(u32::try_from(at).unwrap_or(0))
                .build();
            let values: Vec<&'static str> = choices.iter().map(|(value, _)| *value).collect();
            row.connect_selected_notify(move |row| {
                if let Some(value) = usize::try_from(row.selected())
                    .ok()
                    .and_then(|at| values.get(at))
                {
                    write(value);
                }
            });
            row.upcast()
        }
        Control::Text => {
            let row = adw::EntryRow::builder()
                .title(preference.title)
                .text(preference.value.as_str())
                .show_apply_button(true)
                .build();
            row.connect_apply(move |row| write(&row.text()));
            row.upcast()
        }
    };
    row
}
