<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Typing finds an entry in a filter's list

## Problem

A heading's filter button opens a list of every value in the column, to be scrolled. In a table of bank
statements the counterparties run to hundreds, and the one looked for is somewhere among them. No client
has a way to type: not GNOME, the browser, Windows or the Mac.

The list also stops at 500 values, without saying so (`MAX_VALUES` in `ui_sheet_gtk/src/filter_ui.rs` and
`ui_web/src/sheet/filter_ui.rs`, `FILTER_VALUES` in `ui_mac/src/grid_view.rs`). That is more than a missing
entry. *Apply* keeps exactly the values that are listed and ticked, so in a column with 600 of them, unticking
one hides the rows of 101. Both files mark it as a `ponytail:` whose upgrade is a search field "when a real
document wants it". One does.

## Proposal

A search field over the list, with the keyboard in it when the list opens. Typing narrows the list, Enter
applies. The matching is `grind_core::search::score`, which ranks the command palettes already; which entries
are found and ticked is decided in `sheet/src/filter.rs`, once for every shell.

Decisions:

1. **What a loose match may do.** `score` finds letters in order with anything between them, which suits
   finding and not choosing: `rewe` is also in a long payment text that happens to hold those letters.
   Recommended: entries that contain what was typed come first and are ticked; looser ones follow, unticked.
2. **What Apply keeps after a search.** Recommended: what is listed and ticked, so that typing `rewe` and
   pressing Enter shows Rewe alone. To collect several, *Add to what is shown* appears when the column is
   filtered already, and keeps the earlier values too.
3. **Accents.** `score` ignores case only. Recommended: `muller` finds `Müller` here, and in the palettes with it.
4. **Values past the limit.** The limit is on what is drawn, never on what is kept: values not listed stay as
   they were, and the list says how many more there are to search for.
5. **The Mac.** Its list is an `NSMenu` that applies at each click, which has no place for a field.
   Recommended: a popover with a field, a list and *Apply*, like the others.
6. **The terminal** draws no list (`:filter` in `ui_tui/src/sheet/app.rs`). Recommended: `:filter rewe` keeps
   the entries containing the word in the selected cell's column, which is this feature without a list.

## To do

- [ ] Fix the limit first, as it hides rows today: an entry not listed keeps its state. Test with 600 values, one
      unticked, in the core and in each window's code that builds the choice.
- [ ] Windows lists the values by their text (`open_filter_menu` in `ui_win32/src/win.rs`), so `1,000` comes before
      `20`: use `filter::offered` like the rest.
- [ ] Take the decisions.
- [ ] Core: what a list shows for what is typed, what is ticked, and what Apply keeps, with tests; accents in
      `grind_core::search::score`.
- [ ] GNOME: the field, Enter, Escape, arrow keys into the list, *Select all* over what is found.
- [ ] Browser, the same.
- [ ] Windows: a field above the list in `dialog::choose_multi`.
- [ ] Mac: the popover.
- [ ] Terminal: `:filter` with a word.
- [ ] A column of 50,000 different values opens and narrows without a pause: build rows only for what is drawn,
      measured in GNOME and the browser.
- [ ] German for the new words, `doc/feature-matrix.md`, `CHANGELOG.md`, the user guide's 3.20 and its picture.

## Caveats

- Nothing changes in the file: a search ends as a set of values, which is what a filter holds now.
- The command line needs nothing new: `grind sheet filter` names its values.
- A field that also takes `> 5000` is `issues/filter-by-a-condition.md`. This one comes first and is useful
  alone; the field is designed for both.
