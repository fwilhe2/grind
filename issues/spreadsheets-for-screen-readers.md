<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A screen reader can read and edit a spreadsheet

## Problem

The grid is drawn by grind in every window, so a screen reader sees only what grind tells it, and that is
little:

- **GNOME** gives the grid the role of one and speaks the active cell on each move
  (`ui_sheet_gtk/src/grid.rs`, `announce_active_cell`): address, text, name, comment, links and findings. There are no
  cells to explore. `doc/sheet-shell.md` calls the rest "a future milestone of its own".
- **The Mac** announces the same kind of thing (`ui_mac/src/a11y.rs`). Its text page is a real text area.
- **Windows** has the system caret and no UI Automation tree (`doc/windows-shell.md`, *Accessibility*).
- **The browser** labels its buttons, but the sheet has no grid roles (`ui_web/src/sheet/mod.rs`).

So somebody who does not see the screen can hear where they are, and cannot read a row, learn which
heading a number belongs to, or review what they selected.

## Proposal

What a cell says is decided once, in `grind-sheet`: address, row and column heading, text, formula, whether it
can be edited, selection and findings, for the cells of a viewport. `announce_active_cell` already collects most of it.
Each client hands that to its platform.

Decisions:

- **The order**: the browser, whose platform does most of it (`role="grid"`), then GNOME, Windows and the Mac.
- **How Windows and the Mac do it**: AccessKit (MIT OR Apache-2.0), a new dependency for both, or UI Automation
  and `NSAccessibility` by hand. The dependency needs the author's yes.
- **What a heading is**: the frozen rows and columns, else the row the core already recognises as one.

## To do

- [ ] Write down what each platform's grid pattern asks for, and what its screen reader does with it.
- [ ] Decide between AccessKit and the platforms' own interfaces.
- [ ] The description in `grind-sheet`, with tests, and `announce_active_cell` and `ui_mac/src/a11y.rs` made from it.
- [ ] Browser: grid, row, cell and heading roles, the active cell and the selection; `ui_web/smoke.js` reads them.
- [ ] GNOME: the cells in view as accessible children, read back over AT-SPI in a test.
- [ ] Windows: the grid and its cells in UI Automation, read back in CI.
- [ ] Mac: the same in `NSAccessibility`, read back by a drive's `a11y` step.
- [ ] Someone who works with a screen reader uses it, and what they find becomes issues.
- [ ] `doc/feature-matrix.md` (*Accessibility floor*), the shell documents, the user guide and `CHANGELOG.md`.

## Caveats

- Passing a test that reads the tree back is not the same as being usable; only a person can say that.
- A sheet has a million rows. Only the cells in view, and those a reader asks for, are described.
- Out of scope: the word processor's pages in GNOME, Windows and the browser, which want an issue of their own.
