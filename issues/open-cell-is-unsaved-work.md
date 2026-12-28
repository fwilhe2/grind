<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A cell still being typed counts as unsaved work in the browser and on the Mac

## Problem

What is typed into a cell reaches the document when the edit is stored. Closing or saving before that
leaves it out. The Windows and GNOME spreadsheets store the open cell first; the other two graphical clients
do not. Both were found by reading the code, and neither has been reproduced:

- **Browser**: `beforeunload` (`ui_web/src/lib.rs`) asks `unsaved`, which looks at the undo history alone, so a
  tab closed in the middle of the first edit goes without a question. `Shell::save` (`ui_web/src/save.rs`)
  does not store the open cell.
- **Mac**: `dataOfType` (`ui_mac/src/document.rs`) writes the document as it is, and an open cell editor does
  not mark the `NSDocument` changed, so a close would not ask.

## Proposal

As in the GNOME window (`Ui::settle`): a save stores the open cell first, and is not made when the cell
holds a formula that cannot be read. A close asks when the open cell differs from what is stored.

## To do

- [ ] Browser: the save and the question before leaving, with a check in the jsdom smoke test, and a line in
      `CHANGELOG.md`.
- [ ] Mac: store the open cell before a save and a close, with a script in `ui_mac`'s drive, and a line in
      `CHANGELOG.md`.

## Caveats

`beforeunload` cannot wait for anything: it can only ask, so the cell is compared there and not stored.
A cell opened and left as it was is no work, and must not bring up the question.
