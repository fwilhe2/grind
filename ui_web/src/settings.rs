// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The person's settings in the browser (`doc/settings.md`): the text of the settings file, kept
//! in `localStorage`. A page has no variables.

use grind_core::tr;
use grind_core::{Changes, Settings};
use grind_spell::preference::has_dictionary;

const KEY: &str = "grind.settings";

fn text() -> String {
    crate::local(KEY).unwrap_or_default()
}

/// What is kept, or the defaults when the browser will not say (a private window, blocked site
/// data).
pub(crate) fn load() -> Settings {
    let asked = web_sys::window().and_then(|window| window.navigator().language());
    Settings::of_text(&text(), asked.as_deref(), has_dictionary)
}

/// Remember `changes`. The error is said as it is.
pub(crate) fn remember(changes: Changes<'_>) -> Result<(), String> {
    let kept = || {
        let text = Settings::changed(&text(), changes, has_dictionary)?;
        crate::storage()
            .ok_or(tr!("the browser keeps nothing for this page"))?
            .set_item(KEY, &text)
            .map_err(|_| tr!("the browser refused to keep it").to_owned())
    };
    kept().map_err(|why: String| tr!("The setting was not remembered: {why}", why = why))
}

/// Every setting as Preferences shows it; no variable decides one in a page.
pub(crate) fn preferences() -> Vec<grind_spell::preference::Preference> {
    grind_spell::preference::preferences_of(&load(), |_| None)
}
