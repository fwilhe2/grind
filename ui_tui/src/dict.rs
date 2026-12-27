// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `:dict` — the personal dictionary, in both halves (`grind_spell::personal`): the words every
//! spelling check accepts. `:dict` lists them in a [`crate::pick`] pane where `Enter` removes one;
//! `:dict add WORD` and `:dict rm WORD` do the rest. The list itself is `grind_spell`'s; this file
//! is the wording.

use grind_core::tr;
use grind_spell::{Speller, personal};

use crate::pick::{Pick, Row};

/// Open `pane` on the list.
pub fn open(pane: &mut Pick, here: Option<&str>) {
    let rows = personal::words()
        .into_iter()
        .map(|word| Row {
            address: word,
            label: String::new(),
            depth: 0,
        })
        .collect();
    pane.open(tr!("personal dictionary"), rows, here);
    pane.says(
        tr!("No words yet — :dict add WORD adds one, :spell add the misspelt one at the cursor."),
        tr!("Enter removes it"),
    );
}

/// `:dict <rest>`: `add WORD` or `rm WORD`, with the running speller told at once so what is
/// underlined changes without reopening anything. The sentence for the status line.
pub fn command(rest: &str, speller: Option<&Speller>) -> String {
    let (verb, word) = rest.split_once(' ').unwrap_or((rest, ""));
    match verb {
        "add" => add(word, speller),
        "rm" | "remove" => remove(word, speller),
        _ => tr!("usage: :dict, :dict add WORD, :dict rm WORD").to_owned(),
    }
}

pub fn add(typed: &str, speller: Option<&Speller>) -> String {
    let word = match personal::word(typed) {
        Ok(word) => word,
        Err(why) => return why.to_owned(),
    };
    match personal::add(&word) {
        Ok(_) => {
            if let Some(speller) = speller {
                speller.accept(&word);
            }
            tr!("{word} added to your dictionary", word = word)
        }
        Err(e) => tr!("{word} was not added: {why}", word = word, why = e),
    }
}

pub fn remove(word: &str, speller: Option<&Speller>) -> String {
    let word = word.trim();
    match personal::remove(word) {
        Ok(true) => {
            if let Some(speller) = speller {
                speller.forget(word);
            }
            tr!(
                "{word} removed — :dict add {word} puts it back",
                word = word
            )
        }
        Ok(false) => tr!("{word} is not in your dictionary", word = word),
        Err(e) => tr!("{word} was not removed: {why}", word = word, why = e),
    }
}
