<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Pasting into a filtered table does not overwrite rows nobody sees

## Problem

Every other action on a selection leaves out the rows a filter hides (`doc/sheet-shell.md`, "A selection in a
filtered table"). Pasting does not: three rows pasted at a cell go into the three rows below it, hidden ones
included (`App::enter_range`), so part of the paste vanishes from sight and what was there is gone. One undo
takes it back, if it is noticed.

Paste Special, `grind_sheet::clip::Operation`, and pasted formatting (`App::clone_formatting`) do the same.

## Proposal

Measured in the same section: LibreOffice refuses to paste several rows over a range with filtered rows in it,
and pastes one cell into the rows of the selection that show.

Decision: refuse, or paste into the rows that show, one after the other. Recommended: the second. It is what
copying from a filtered table and pasting back over the same selection needs to change nothing, and refusing
leaves no way to do that. Where the paste runs past the table's end it goes on in the rows below, as now.

## To do

- [ ] Take the decision.
- [ ] Core: `enter_range`'s twin in `sheet/src/app/shown.rs`, with Paste Special and pasted formatting. Tests: a
      copy pasted back over itself changes nothing; hidden rows stay as they are, also after undo; formulas.
- [ ] Every shell's paste goes through it, and its selection afterwards covers what was written.
- [ ] The command line keeps naming its cells: `grind sheet paste` and `import-csv` stay as they are.
- [ ] `doc/sheet-shell.md`, `doc/cli-parity-sheet.md`, `CHANGELOG.md` and the user guide's 3.20.

## Caveats

- A paste elsewhere on the sheet, beside the table but in its rows, meets the same hidden rows: a filter hides
  whole rows, so the same rule holds.
