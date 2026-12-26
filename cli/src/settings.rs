// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind settings`: what holds for every document, and where each value comes from
//! (`doc/settings.md`).

use std::fmt::Write as _;

use grind_core::{Settings, said, tr};
use grind_spell::preference;

use crate::args::SettingsCommand;
use crate::env;
use crate::failure::Failure;
use crate::report::{Report, SettingReport, SettingsReport};

/// Every setting, under `grind settings --help`.
pub(crate) fn help() -> String {
    let mut out = format!("{}\n", tr!("Settings:"));
    for setting in &grind_core::SETTINGS {
        let default = match setting.default {
            "" => String::new(),
            default => tr!("; {default} when not set", default = default),
        };
        let _ = write!(
            out,
            "  {}\n      {}\n      {}{default}\n",
            setting.key,
            said(setting.about),
            setting.takes.says()
        );
    }
    let languages: Vec<&str> = grind_spell::Language::ALL
        .iter()
        .map(|language| language.tag())
        .collect();
    out.push('\n');
    out.push_str(&tr!(
        "The languages with a dictionary are {languages}.",
        languages = languages.join(", ")
    ));
    out
}

pub(crate) fn run(command: Option<&SettingsCommand>, dry_run: bool) -> Result<Report, Failure> {
    match command {
        None => Ok(Report::Settings(list())),
        Some(SettingsCommand::Get { key }) => get(key),
        Some(SettingsCommand::Set { key, values }) => change(key, Some(values.clone()), dry_run),
        Some(SettingsCommand::Unset { key }) => change(key, None, dry_run),
    }
}

fn list() -> SettingsReport {
    let settings = preference::settings();
    let names = std::env::vars_os().filter_map(|(name, _)| name.into_string().ok());
    SettingsReport {
        file: settings
            .file
            .as_ref()
            .map(|path| path.display().to_string()),
        settings: settings.answers.iter().map(SettingReport::from).collect(),
        problems: settings.problems.iter().map(ToString::to_string).collect(),
        warnings: settings
            .unknown
            .iter()
            .chain(&Settings::stray_variables(names))
            .map(ToString::to_string)
            .collect(),
    }
}

fn get(key: &str) -> Result<Report, Failure> {
    // No change to the key is the check that there is such a key.
    Settings::changed("", &[(key, None)], preference::has_dictionary)?;
    let settings = preference::settings();
    let wrong: Vec<String> = settings.problems_of(key).map(ToString::to_string).collect();
    if !wrong.is_empty() {
        return Err(wrong.join("\n").into());
    }
    Ok(Report::Setting(SettingReport {
        bare: true,
        ..SettingReport::from(settings.answer(key))
    }))
}

fn change(key: &str, values: Option<Vec<String>>, dry_run: bool) -> Result<Report, Failure> {
    let wanted = [(key, values)];
    let settings = Settings::change(env, &wanted, preference::has_dictionary, dry_run)?;
    if let Some(name) = Settings::outranked(env, key) {
        eprintln!(
            "grind: {}",
            tr!(
                "{name} is set, and still decides instead of the file",
                name = name
            )
        );
    }
    Ok(Report::Setting(SettingReport::from(settings.answer(key))))
}
