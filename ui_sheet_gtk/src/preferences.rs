// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! *Preferences* — the person's settings for every document (`doc/settings.md`), one row each
//! from `grind_spell::preference::preferences`: a switch, a list of choices or a text field. A
//! change is written at once; a setting a variable decides is shown with the variable's name and
//! cannot be changed here. *Document Settings* is about one document and stays apart.
//!
//! Both GNOME windows compile this one file (`#[path]`, `doc/suite.md`).

use grind_core::tr;
use libadwaita as adw;
use libadwaita::gtk;
use libadwaita::prelude::*;

use grind_spell::preference::{Control, Preference, prefer, preferences};

/// Open Preferences over `window`.
pub fn present(window: &impl IsA<gtk::Widget>) {
    let dialog = adw::PreferencesDialog::builder()
        .title(tr!("Preferences"))
        .search_enabled(false)
        .build();
    let page = adw::PreferencesPage::new();
    let mut groups: Vec<(&str, adw::PreferencesGroup)> = Vec::new();
    for preference in preferences() {
        let section = preference
            .key
            .split_once('.')
            .map_or("", |(section, _)| section);
        let group = if let Some((_, group)) = groups.iter().find(|(name, _)| *name == section) {
            group.clone()
        } else {
            let group = adw::PreferencesGroup::builder()
                .title(title(section))
                .build();
            page.add(&group);
            groups.push((section, group.clone()));
            group
        };
        group.add(&row(&preference, &dialog));
    }
    dialog.add(&page);
    dialog.present(Some(window));
}

/// What a group of settings is called: the section of the file, or *Documents* for the
/// settings with none.
fn title(section: &str) -> &str {
    match section {
        "" => tr!("Documents"),
        "identity" => tr!("You"),
        "spelling" => tr!("Spelling"),
        "grammar" => tr!("Grammar"),
        "view" => tr!("View"),
        other => other,
    }
}

/// One setting's row, writing what it is given and saying on `dialog` when that fails.
fn row(preference: &Preference, dialog: &adw::PreferencesDialog) -> gtk::Widget {
    let key = preference.key;
    let say = {
        let dialog = dialog.downgrade();
        move |result: Result<(), String>| {
            if let (Err(why), Some(dialog)) = (result, dialog.upgrade()) {
                dialog.add_toast(adw::Toast::new(&why));
            }
        }
    };
    if let Some(variable) = &preference.locked {
        return adw::ActionRow::builder()
            .title(grind_core::said(preference.about))
            .subtitle(tr!(
                "{value} — {variable} is set and decides",
                value = preference.value,
                variable = variable
            ))
            .build()
            .upcast();
    }
    let row: gtk::Widget = match &preference.control {
        Control::Switch => {
            let row = adw::SwitchRow::builder()
                .title(grind_core::said(preference.about))
                .active(preference.value == "on")
                .build();
            row.connect_active_notify(move |row| {
                say(prefer(key, if row.is_active() { "on" } else { "off" }));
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
                .title(grind_core::said(preference.about))
                .model(&gtk::StringList::new(&labels))
                .selected(u32::try_from(at).unwrap_or(0))
                .build();
            let values: Vec<&'static str> = choices.iter().map(|(value, _)| *value).collect();
            row.connect_selected_notify(move |row| {
                if let Some(value) = usize::try_from(row.selected())
                    .ok()
                    .and_then(|at| values.get(at))
                {
                    say(prefer(key, value));
                }
            });
            row.upcast()
        }
        Control::Text => {
            let row = adw::EntryRow::builder()
                .title(grind_core::said(preference.about))
                .text(preference.value.as_str())
                .show_apply_button(true)
                .build();
            row.connect_apply(move |row| say(prefer(key, &row.text())));
            row.upcast()
        }
    };
    row
}
