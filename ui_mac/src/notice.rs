// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every sentence the notice banner says, as a pure function, tested on any host. The banner
//! (decision 3) is for **a state the document is in**, never an event: a declined recalculation
//! stays true until somebody recalculates, so it stays; a save error is over once read, and is an
//! alert. Every key is spelled ⌘, ⌥, ⇧ or ⌃, never "Ctrl", which a test holds, and every sentence
//! ends by naming the way out.

use grind_core::{tr, tr_later, tr_n};

/// A recalculation **not** performed, because it would have replaced saved values grind cannot
/// reproduce (`grind_sheet::Recalc::spoiled`). The button is [`RECALCULATE_ANYWAY`]; the edit
/// itself committed, since refusing it would make such a document read-only.
pub fn recalc_skipped(spoiled: usize) -> String {
    tr_n!(
        "{count} formula uses a function this build does not have — recalculating would replace \
         its saved value.",
        "{count} formulas use functions this build does not have — recalculating would replace \
         their saved values.",
        spoiled
    )
}

/// The banner's button when a recalculation was skipped.
pub const RECALCULATE_ANYWAY: &str = tr_later!("Recalculate Anyway");

/// What a recalculation asked for did.
pub fn recalculated(changed: usize, spoiled: usize) -> String {
    match (changed, spoiled) {
        (0, 0) => tr!("Every formula was already up to date.").to_owned(),
        (_, 0) => tr_n!(
            "{count} cell recalculated. ⌘Z takes it back.",
            "{count} cells recalculated. ⌘Z takes it back.",
            changed
        ),
        (_, spoiled) => tr_n!(
            "{count} cell became an error — ⌘Z takes the recalculation back.",
            "{count} cells became errors — ⌘Z takes the recalculation back.",
            spoiled
        ),
    }
}

/// A formula that would not parse. Nothing was stored, the edit is still open with the caret on
/// the problem, and this says both.
pub fn bad_formula(message: &str) -> String {
    tr!(
        "That formula does not parse: {message}. Fix it, or press Esc to put the cell back.",
        message = message
    )
}

/// A sheet renamed, and every reference that named it rewritten with it (`App::rename_sheet`).
pub fn references_renamed(count: usize) -> String {
    tr_n!(
        "{count} reference rewritten to follow the rename. ⌘Z takes it back.",
        "{count} references rewritten to follow the rename. ⌘Z takes it back.",
        count
    )
}

/// A defined name renamed, and every use of it respelled with it (`App::rename_name`).
pub fn name_renamed(count: usize) -> String {
    tr_n!(
        "{count} use rewritten to follow the rename. ⌘Z takes it back.",
        "{count} uses rewritten to follow the rename. ⌘Z takes it back.",
        count
    )
}

/// A defined name inlined into every use and taken away (`App::inline_name`).
pub fn name_inlined(name: &str, count: usize) -> String {
    tr_n!(
        "{name} written out in {count} place and removed. ⌘Z takes it back.",
        "{name} written out in {count} places and removed. ⌘Z takes it back.",
        count,
        name = name
    )
}

/// A delimited file read in at the cursor (`App::import_csv`).
pub fn imported(cells: usize, at: grind_sheet::Pos) -> String {
    tr_n!(
        "{count} cell imported at {place}. ⌘Z takes it back.",
        "{count} cells imported at {place}. ⌘Z takes it back.",
        cells,
        place = grind_sheet::a1::format(None, at)
    )
}

/// A sheet that cannot be deleted because it is the only one — a spreadsheet has at least one.
pub fn last_sheet() -> String {
    tr!("A spreadsheet keeps at least one sheet. Add another first, then delete this one.")
        .to_owned()
}

/// Where a find landed: which of how many, and the keys that go on from here.
pub fn found(index: usize, count: usize, needle: &str) -> String {
    tr_n!(
        "{at} of {count} cell holding “{needle}”. ⌘G finds the next, ⇧⌘G the previous.",
        "{at} of {count} cells holding “{needle}”. ⌘G finds the next, ⇧⌘G the previous.",
        count,
        at = index + 1,
        needle = needle
    )
}

/// A find with nothing to land on. Names the way out, which is the word itself.
pub fn not_found(needle: &str) -> String {
    tr!(
        "No cell holds “{needle}”. ⌘F asks for another word.",
        needle = needle
    )
}

/// What Replace All did. `refused` is the first formula it left alone and how many it left —
/// a cell that matched and did not change is worth a sentence, or it reads as a replace that
/// missed one.
pub fn replaced(cells: usize, refused: Option<(&str, usize)>) -> String {
    let done = match cells {
        0 => tr!("Nothing replaced").to_owned(),
        n => tr_n!("Replaced in {count} cell", "Replaced in {count} cells", n),
    };
    let done = match refused {
        None => done,
        Some((first, 1)) => tr!(
            "{replaced}; {place} was left alone, since its formula would not parse",
            replaced = done,
            place = first
        ),
        Some((first, n)) => tr!(
            "{replaced}; {n} formulas were left alone, since they would not parse (first {place})",
            replaced = done,
            n = n,
            place = first
        ),
    };
    if cells == 0 {
        format!("{done}.")
    } else {
        tr!("{done}. ⌘Z takes it back.", done = done)
    }
}

/// A page's counts, for its window's subtitle — what every word processor keeps in sight — and,
/// once there is something to read, how long it takes to; then how much is selected, in words,
/// or in characters when the selection holds no word.
pub fn counted_words(counts: &grind_text::Counts, selected: &grind_text::Counts) -> String {
    let words = |n| tr_n!("{count} word", "{count} words", n);
    let characters = |n| tr_n!("{count} character", "{count} characters", n);
    let mut said = format!("{}, {}", words(counts.words), characters(counts.characters));
    if counts.reading_minutes() > 0 {
        said.push_str(" · ");
        said.push_str(&tr!(
            "{minutes} min read",
            minutes = counts.reading_minutes()
        ));
    }
    let marked = match (selected.words, selected.characters) {
        (_, 0) => return said,
        (0, n) => characters(n),
        (n, _) => words(n),
    };
    said.push_str(" · ");
    said.push_str(&tr!("{what} selected", what = marked));
    said
}

/// A find on a page that landed: which of how many, and how to go on.
pub fn found_text(index: usize, count: usize, needle: &str) -> String {
    tr_n!(
        "{at} of {count} occurrence of “{needle}”. ⌘G finds the next, ⇧⌘G the previous.",
        "{at} of {count} occurrences of “{needle}”. ⌘G finds the next, ⇧⌘G the previous.",
        count,
        at = index + 1,
        needle = needle
    )
}

/// A find on a page with nothing to land on.
pub fn not_found_text(needle: &str) -> String {
    tr!(
        "Nothing in this document reads “{needle}”. ⌘F asks for another word.",
        needle = needle
    )
}

/// What Replace All did on a page — one ⌘Z for every one of them.
pub fn replaced_text(count: usize) -> String {
    match count {
        0 => tr!("Nothing replaced.").to_owned(),
        n => tr_n!(
            "Replaced {count} occurrence. ⌘Z takes it back.",
            "Replaced {count} occurrences. ⌘Z takes it back.",
            n
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_sentence() -> Vec<String> {
        vec![
            recalc_skipped(1),
            recalc_skipped(3),
            recalculated(0, 0),
            recalculated(4, 0),
            recalculated(4, 2),
            bad_formula("expected ) at byte 7"),
            references_renamed(1),
            references_renamed(4),
            last_sheet(),
            found(0, 3, "rent"),
            not_found("rent"),
            replaced(0, None),
            replaced(4, Some(("B7", 2))),
            found_text(1, 3, "rent"),
            not_found_text("rent"),
            replaced_text(0),
            replaced_text(1),
        ]
    }

    #[test]
    fn one_and_many_read_right() {
        assert_eq!(
            recalc_skipped(1),
            "1 formula uses a function this build does not have — recalculating would replace \
             its saved value."
        );
        assert!(recalc_skipped(3).starts_with("3 formulas use functions"));
        assert!(recalc_skipped(3).ends_with("their saved values."));
        assert!(recalculated(1, 0).starts_with("1 cell recalculated"));
        assert!(references_renamed(4).starts_with("4 references"));
        assert_eq!(
            found_text(1, 3, "rent"),
            "2 of 3 occurrences of “rent”. ⌘G finds the next, ⇧⌘G the previous."
        );
        assert_eq!(replaced_text(1), "Replaced 1 occurrence. ⌘Z takes it back.");
        let note = grind_text::Counts {
            words: 1,
            characters: 5,
            ..Default::default()
        };
        let none = grind_text::Counts::default();
        assert_eq!(
            counted_words(&note, &none),
            "1 word, 5 characters · 1 min read"
        );
        assert_eq!(counted_words(&none, &none), "0 words, 0 characters");
        let three = grind_text::Counts {
            words: 3,
            characters: 14,
            ..Default::default()
        };
        assert!(counted_words(&note, &three).ends_with(" · 3 words selected"));
        let space = grind_text::Counts {
            characters: 1,
            ..Default::default()
        };
        assert!(counted_words(&note, &space).ends_with(" · 1 character selected"));
    }

    /// A Mac spells its keys with its own symbols.
    #[test]
    fn every_key_is_spelled_the_mac_way() {
        for sentence in every_sentence() {
            for pc in ["Ctrl", "Alt+", "F9", "Backspace"] {
                assert!(!sentence.contains(pc), "{sentence}");
            }
        }
    }

    #[test]
    fn every_sentence_ends_as_a_sentence() {
        for sentence in every_sentence() {
            assert!(sentence.ends_with('.'), "{sentence}");
            assert!(sentence.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()));
        }
    }
}
