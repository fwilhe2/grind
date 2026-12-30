<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Fill Down and Fill Right are one undo step and the same everywhere

## Problem

**A single cell.** With one cell selected, Ctrl+D in the GTK window copies it into the cell below, over
whatever is there (`fill_span`, `ui_sheet_gtk/src/keymap.rs`). Everywhere else nothing is filled
(`grind_sheet::nav::fill_lines`): Windows, the browser and the terminal say to select more, and the Mac
says nothing. Ctrl+R is the same.

**Undo.** A fill over five columns is five undo steps in every client, one `App::fill_shown` each. The user
guide says a fill is undone in one step. Comments marked `ponytail:` in `sheet/src/nav.rs`, GTK, the Mac and
the terminal name the way out: a fill in the core with several sources.

## Proposal

One method in `grind-sheet` that fills a selection down or right, over the rows that show, as one undo step,
and says how many cells it filled.

To decide: what a single cell does. Proposed: nothing, with the sentence that asks for a larger selection,
since filling the cell below can overwrite something that was never selected.

## To do

- [ ] Decide the single cell.
- [ ] Core: the method, with tests for one undo step and for rows a filter hides.
- [ ] GTK, Windows, Mac, browser and terminal call it; `fill_span`, `nav::fills` and `nav::fill_lines` go,
      and the `ponytail:` comments with them.
- [ ] The Mac says so too when there is nothing to fill.
- [ ] `doc/cli-parity-sheet.md`, `CHANGELOG.md`.

## Caveats

- The fill handle continues a series and stays as it is (`App::extend_shown`).
- `verbs::formulas_to_values` has the same one-step-per-cell limit, and is not part of this.
