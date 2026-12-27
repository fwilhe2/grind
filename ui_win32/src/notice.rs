// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every sentence the notice bar says, as a pure function — tested on any host, since whether a
//! message reads well, counts right and says what to do next needs no window.
//!
//! The bar is for a **state the document is in**, never an event: a state stays true until
//! something changes it, so it belongs in a surface that stays. A failed save is a message box
//! (over once read); a recalculation grind refused to perform is a banner (true until F9). Every
//! sentence ends by naming the way out.

use grind_core::{tr, tr_later, tr_n};

/// A recalculation **not** performed, because it would have replaced cached values grind cannot
/// reproduce (`grind_sheet::Recalc::spoiled`): the document uses a function outside those
/// implemented, so recalculating would turn a good saved number into `#NAME?`. Refusing the *edit*
/// would make the document read-only, so the edit commits and this says what was skipped.
pub fn recalc_skipped(spoiled: usize) -> String {
    tr_n!(
        "{count} formula uses a function this build does not have — recalculating would replace \
         its saved value. F9 does it anyway; Ctrl+Z takes it back.",
        "{count} formulas use functions this build does not have — recalculating would replace \
         their saved values. F9 does it anyway; Ctrl+Z takes it back.",
        spoiled
    )
}

/// What a recalculation did, once one has been asked for.
pub fn recalculated(changed: usize, spoiled: usize) -> String {
    if spoiled > 0 {
        return tr_n!(
            "{count} cell became an error — Ctrl+Z takes the recalculation back.",
            "{count} cells became errors — Ctrl+Z takes the recalculation back.",
            spoiled
        );
    }
    match changed {
        0 => tr!("Every formula already holds what it computes.").to_owned(),
        n => tr_n!(
            "{count} cell recalculated. Ctrl+Z takes it back.",
            "{count} cells recalculated. Ctrl+Z takes it back.",
            n
        ),
    }
}

/// A rename that carried references with it: renaming a sheet rewrites every formula, named
/// expression and chart range that named it — an edit reaching past what was edited — and a user
/// who did not expect that needs to know it is one Ctrl+Z.
pub fn references_renamed(count: usize) -> String {
    tr_n!(
        "{count} reference rewritten to follow the rename. Ctrl+Z takes it back.",
        "{count} references rewritten to follow the rename. Ctrl+Z takes it back.",
        count
    )
}

/// A formula the parser would not take. The edit stays open, which is what the sentence has to
/// make obvious — otherwise it reads as though the cell had been stored broken.
pub fn bad_formula(message: &str) -> String {
    tr!(
        "Not a formula: {message}. Esc leaves the cell as it was.",
        message = message
    )
}

/// An import that lost something: the filter's sentence, and where the whole report is.
pub fn import_warning(warning: &str) -> String {
    tr!(
        "{warning} File ▸ Import Report lists everything.",
        warning = warning
    )
}

/// A CSV that landed. Says **where**, because an import goes to the cursor rather than to the
/// top-left corner, and somebody who meant the other one needs to see that in one glance.
pub fn imported(cells: usize, at: &str) -> String {
    tr_n!(
        "{count} cell imported at {place}. Ctrl+Z takes it back.",
        "{count} cells imported at {place}. Ctrl+Z takes it back.",
        cells,
        place = at
    )
}

/// A range that went out as one. The odd sentence in this file: it names no way out because
/// there is nothing to undo — exporting writes a *file* and leaves the document exactly as it
/// was, which is the thing worth saying about it.
pub fn exported(start: &str, end: &str, name: &str) -> String {
    tr!(
        "{start}:{end} exported to {name}. The document is unchanged.",
        start = start,
        end = end,
        name = name
    )
}

/// Data ▸ Explain Formula on a cell with no formula, or one that will not parse — the same to the
/// reader: no reading to show. A notice, since the question was about the cell this bar talks
/// about.
pub fn nothing_to_explain(address: &str) -> String {
    tr!(
        "{address} holds no formula to explain. F2 opens the cell to write one.",
        address = address
    )
}

/// Where a find landed: which of how many, and the two keys that go on from here.
pub fn found(index: usize, count: usize, needle: &str) -> String {
    tr_n!(
        "{at} of {count} cell holding “{needle}”. F3 finds the next, Shift+F3 the previous.",
        "{at} of {count} cells holding “{needle}”. F3 finds the next, Shift+F3 the previous.",
        count,
        at = index + 1,
        needle = needle
    )
}

/// A find with nothing to land on. Names the way out, which is the word itself.
pub fn not_found(needle: &str) -> String {
    tr!(
        "No cell holds “{needle}”. Ctrl+F asks for another word.",
        needle = needle
    )
}

/// What a replace did. `refused` is the first formula it left alone and how many it left, when
/// it left any — a cell that matched and did not change is worth a sentence, since otherwise it
/// reads as a replace that missed one.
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
        tr!("{done}. Ctrl+Z takes it back.", done = done)
    }
}

/// What a fill did, or why it did nothing — a selection one cell deep along the fill has no
/// cell to copy *into*, and says so rather than staying silent.
pub fn filled(cells: u64, down: bool) -> String {
    match (cells, down) {
        (0, true) => tr!("Select more than one row to fill down.").to_owned(),
        (0, false) => tr!("Select more than one column to fill right.").to_owned(),
        (n, _) => tr_n!(
            "Filled {count} cell. Ctrl+Z takes it back.",
            "Filled {count} cells. Ctrl+Z takes it back.",
            n as usize
        ),
    }
}

/// Paste Formatting with nothing copied.
pub const FORMAT_FIRST: &str =
    tr_later!("Copy Formatting first, from the cells whose look you want.");

/// What Formula to Value did.
pub fn formulas_dropped(count: usize) -> String {
    match count {
        0 => tr!("There was no formula in the selection.").to_owned(),
        n => tr_n!(
            "{count} formula is now a plain value. Ctrl+Z takes each back.",
            "{count} formulas are now a plain value. Ctrl+Z takes each back.",
            n
        ),
    }
}

/// What hiding or showing a run of rows or columns did.
pub fn tracks_hidden(count: usize, rows: bool, hidden: bool) -> String {
    match (count, rows, hidden) {
        (0, _, true) => tr!("Those are hidden already.").to_owned(),
        (0, _, false) => tr!("Nothing there was hidden.").to_owned(),
        (n, true, true) => tr_n!(
            "Hid {count} row. Show brings it back.",
            "Hid {count} rows. Show brings them back.",
            n
        ),
        (n, false, true) => tr_n!(
            "Hid {count} column. Show brings it back.",
            "Hid {count} columns. Show brings them back.",
            n
        ),
        (n, true, false) => tr_n!("Showed {count} row.", "Showed {count} rows.", n),
        (n, false, false) => tr_n!("Showed {count} column.", "Showed {count} columns.", n),
    }
}

/// What a row height or column width did.
pub fn track_sized(count: usize, rows: bool) -> String {
    match (count, rows) {
        (0, _) => tr!("That was the size already.").to_owned(),
        (n, true) => tr_n!(
            "Resized {count} row. Ctrl+Z takes it back.",
            "Resized {count} rows. Ctrl+Z takes it back.",
            n
        ),
        (n, false) => tr_n!(
            "Resized {count} column. Ctrl+Z takes it back.",
            "Resized {count} columns. Ctrl+Z takes it back.",
            n
        ),
    }
}

/// A name defined over the selection.
pub fn name_defined(name: &str, target: &str) -> String {
    tr!(
        "“{name}” now means {target}. Use it in a formula instead of the address.",
        name = name,
        target = target
    )
}

/// A conditional-format rule added; `index` is where it sits in the order rules are tried.
pub fn rule_added(index: usize, look: &str) -> String {
    tr!(
        "Rule {n} added: {look} where the condition holds. Ctrl+Z takes it back.",
        n = index + 1,
        look = look
    )
}

/// A conditional-format rule taken away.
pub fn rule_removed(index: usize) -> String {
    tr!("Rule {n} removed. Ctrl+Z brings it back.", n = index + 1)
}

/// Remove Conditional Format… on a sheet with none.
pub fn no_rules() -> String {
    tr!("This sheet has no conditional formats. Format ▸ Add Conditional Format… makes one.")
        .to_owned()
}

/// What an evaluated formula came to — said, never stored.
pub fn evaluated(formula: &str, value: &str) -> String {
    tr!(
        "{formula} = {value} (nothing was stored)",
        formula = formula,
        value = value
    )
}

/// [`found`] for the word processor: which of how many occurrences the selection is on.
pub fn text_found(index: usize, count: usize, needle: &str) -> String {
    tr!(
        "{at} of {count} of “{needle}”. F3 finds the next, Shift+F3 the previous.",
        at = index + 1,
        count = count,
        needle = needle
    )
}

/// [`not_found`] for the word processor.
pub fn text_not_found(needle: &str) -> String {
    tr!(
        "“{needle}” is not in the document. Ctrl+F asks for another word.",
        needle = needle
    )
}

/// Where F7 landed: which misspelt word of how many, and what to do about it.
pub fn misspelt(index: usize, count: usize, word: &str) -> String {
    tr!(
        "{at} of {count}: “{word}” is not in the dictionary. Pick a spelling, or F7 for the next.",
        at = index + 1,
        count = count,
        word = word
    )
}

/// F7 over a document with nothing misspelt in it.
pub fn none_misspelt(language: &str) -> String {
    tr!(
        "No misspelt words — checked in {language}.",
        language = language
    )
}

/// F7, or a right click, with spelling turned off.
pub fn spelling_off() -> String {
    tr!("Spelling is off. Tools ▸ Check Spelling (Shift+F7) turns it on.").to_owned()
}

/// Check Spelling turned off over a spreadsheet — which is remembered, and says so, since a
/// switch that outlives the window is one somebody should know they have flipped.
pub fn spelling_turned_off() -> String {
    tr!("Spelling is off in every spreadsheet until Shift+F7 turns it back on.").to_owned()
}

/// Keep These Sizes with no fit showing.
pub fn no_fit_to_keep() -> String {
    tr!("No fitted sizes to keep: View ▸ Fit on Open shows them.").to_owned()
}

/// Why a document is not being checked at all (`grind_spell::Unchecked`).
pub fn spelling_unchecked(why: &str) -> String {
    tr!("Spelling is not checked: {why}.", why = why)
}

/// A word accepted from the spelling popup.
pub fn accepted(word: &str, saved: Option<&str>) -> String {
    if let Some(path) = saved {
        tr!(
            "“{word}” is in your dictionary now ({path}).",
            word = word,
            path = path
        )
    } else {
        tr!("“{word}” is ignored until the window closes.", word = word)
    }
}

/// What a replace did over the page: how many paragraphs changed.
pub fn text_replaced(blocks: usize, needle: &str) -> String {
    match blocks {
        0 => text_not_found(needle),
        n => tr_n!(
            "Replaced in {count} paragraph. Ctrl+Z takes it back.",
            "Replaced in {count} paragraphs. Ctrl+Z takes it back.",
            n
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_find_says_where_it_is_and_how_to_go_on() {
        assert_eq!(
            found(1, 7, "tax"),
            "2 of 7 cells holding “tax”. F3 finds the next, Shift+F3 the previous."
        );
        assert_eq!(
            found(0, 1, "tax"),
            "1 of 1 cell holding “tax”. F3 finds the next, Shift+F3 the previous."
        );
        assert_eq!(
            not_found("tax"),
            "No cell holds “tax”. Ctrl+F asks for another word."
        );
    }

    #[test]
    fn a_replace_counts_and_names_what_it_left_alone() {
        assert_eq!(
            replaced(3, None),
            "Replaced in 3 cells. Ctrl+Z takes it back."
        );
        assert_eq!(
            replaced(1, Some(("Sheet1.B3", 1))),
            "Replaced in 1 cell; Sheet1.B3 was left alone, since its formula would not parse. \
             Ctrl+Z takes it back."
        );
        assert_eq!(
            replaced(0, Some(("Sheet1.B3", 2))),
            "Nothing replaced; 2 formulas were left alone, since they would not parse \
             (first Sheet1.B3)."
        );
    }

    #[test]
    fn one_is_singular_and_everything_else_is_not() {
        assert!(recalc_skipped(1).starts_with("1 formula uses a function"));
        assert!(recalc_skipped(3).starts_with("3 formulas use functions"));
        assert!(recalc_skipped(1).contains("its saved value."));
        assert!(recalc_skipped(3).contains("their saved values."));
        assert!(recalculated(1, 0).starts_with("1 cell recalculated."));
        assert!(recalculated(7, 0).starts_with("7 cells recalculated."));
        assert!(recalculated(9, 1).starts_with("1 cell became an error"));
        assert!(recalculated(9, 4).starts_with("4 cells became errors"));
        assert!(references_renamed(1).starts_with("1 reference rewritten"));
        assert!(references_renamed(9).starts_with("9 references rewritten"));
        assert!(imported(1, "A1").starts_with("1 cell imported at A1."));
        assert!(imported(84, "B3").starts_with("84 cells imported at B3."));
    }

    /// Exporting is the one verb here that writes a file and not the document, and the notice
    /// is where that is said: there is nothing to undo, so the sentence that would name Ctrl+Z
    /// names the absence instead. This is why the rule below has to allow it by name.
    #[test]
    fn an_export_says_the_document_was_not_touched() {
        assert_eq!(
            exported("A1", "D20", "budget.csv"),
            "A1:D20 exported to budget.csv. The document is unchanged."
        );
    }

    /// F9 on an up-to-date document must not look like a key that did nothing. It is the **one**
    /// notice with no action, which is why the rule below names it.
    #[test]
    fn a_recalculation_that_changed_nothing_still_says_so() {
        assert_eq!(
            recalculated(0, 0),
            "Every formula already holds what it computes."
        );
    }

    /// Every notice names the key that resolves it — a banner the reader can only stare at is one
    /// they learn to ignore. The two exceptions have tests of their own: a recalculation that
    /// changed nothing, and an export, which leaves nothing to act on.
    #[test]
    fn every_notice_names_the_way_out() {
        for text in [
            recalc_skipped(2),
            recalculated(3, 0),
            recalculated(3, 1),
            bad_formula("unexpected end of input"),
            references_renamed(4),
            nothing_to_explain("B3"),
            imported(12, "A1"),
        ] {
            assert!(
                text.contains("F9")
                    || text.contains("Ctrl+Z")
                    || text.contains("Esc")
                    || text.contains("F2"),
                "{text}"
            );
            assert!(text.ends_with('.'), "{text}");
        }
    }

    /// A loss names where the whole report is, since the sentence names only the largest three.
    #[test]
    fn an_import_warning_points_at_the_report() {
        let text = import_warning("Not everything in a.xlsx came across: chart ×1.");
        assert!(
            text.ends_with("File ▸ Import Report lists everything."),
            "{text}"
        );
    }

    #[test]
    fn a_broken_formula_says_the_cell_is_untouched() {
        let text = bad_formula("unexpected end of input");
        assert!(
            text.starts_with("Not a formula: unexpected end of input"),
            "{text}"
        );
        assert!(text.contains("leaves the cell as it was"), "{text}");
    }

    #[test]
    fn the_pages_find_sentences_name_the_word_and_the_way_out() {
        assert!(text_found(0, 3, "tax").starts_with("1 of 3 of “tax”"));
        assert!(text_not_found("tax").contains("Ctrl+F"));
        assert!(text_replaced(1, "tax").contains("1 paragraph."));
        assert_eq!(text_replaced(0, "tax"), text_not_found("tax"));
    }

    #[test]
    fn a_fill_says_what_it_copied_or_what_to_select() {
        assert!(filled(6, true).starts_with("Filled 6 cells"));
        assert!(filled(1, false).starts_with("Filled 1 cell."));
        assert!(filled(0, true).contains("more than one row"));
        assert!(filled(0, false).contains("more than one column"));
    }

    #[test]
    fn the_structure_sentences_count_what_they_changed() {
        assert!(tracks_hidden(3, true, true).starts_with("Hid 3 rows"));
        assert!(tracks_hidden(1, false, true).contains("brings it back"));
        assert_eq!(tracks_hidden(0, true, false), "Nothing there was hidden.");
        assert!(track_sized(2, false).starts_with("Resized 2 columns"));
        assert!(name_defined("tax", "Sheet1.B2").contains("Sheet1.B2"));
        assert!(evaluated("=1+1", "2").contains("nothing was stored"));
    }
}
