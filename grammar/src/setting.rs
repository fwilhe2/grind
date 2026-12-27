// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The `grammar` section of the settings (`doc/settings.md`, `doc/grammar.md` decision 5).

use grind_core::Settings;

/// Whether the checker runs, with which rules, and what is left alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub check: bool,
    /// The style rules too.
    pub style: bool,
    /// Rule ids the person ignores, as findings carry them (`builtin:…`).
    pub ignored: Vec<String>,
}

impl Default for Setting {
    fn default() -> Self {
        Setting::of(&Settings::of_text("", None, |_| true))
    }
}

impl Setting {
    #[must_use]
    pub fn of(settings: &Settings) -> Setting {
        Setting {
            check: settings.on("grammar.check"),
            style: settings.on("grammar.style"),
            ignored: settings.answer("grammar.ignore").values.clone(),
        }
    }

    /// The remembered setting.
    #[must_use]
    pub fn load() -> Setting {
        Setting::of(&Settings::here())
    }

    /// What is different in `new`, as [`Settings::changed`] takes it.
    #[must_use]
    pub fn changes(&self, new: &Setting) -> Vec<(&'static str, Option<Vec<String>>)> {
        let flag = |on: bool| Some(vec![if on { "on" } else { "off" }.to_owned()]);
        let mut out = Vec::new();
        if new.check != self.check {
            out.push(("grammar.check", flag(new.check)));
        }
        if new.style != self.style {
            out.push(("grammar.style", flag(new.style)));
        }
        if new.ignored != self.ignored {
            out.push(("grammar.ignore", Some(new.ignored.clone())));
        }
        out
    }

    /// Make `change` to this setting, and remember what it changed. The ignored rules are read
    /// again first, as another window may have added one.
    ///
    /// # Errors
    /// As [`Settings::remember`], to be said as it is. The change is made either way.
    pub fn change(&mut self, change: impl FnOnce(&mut Setting)) -> Result<(), String> {
        self.ignored = Setting::load().ignored;
        let before = self.clone();
        change(self);
        Settings::remember(&before.changes(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_written_and_it_reads_back() {
        let before = Setting::default();
        assert!(before.check && !before.style && before.ignored.is_empty());
        let after = Setting {
            check: false,
            ignored: vec!["builtin:double-space".into(), "builtin:a-an".into()],
            ..before.clone()
        };
        let changes = before.changes(&after);
        assert_eq!(changes.len(), 2);
        let text = Settings::changed("locale de-DE\n", &changes, |_| true).expect("values");
        assert_eq!(
            Setting::of(&Settings::of_text(&text, None, |_| true)),
            after
        );
        assert_eq!(after.changes(&after).len(), 0);
    }
}
