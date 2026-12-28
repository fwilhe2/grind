<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A screen reader can read and edit a spreadsheet

## Problem

The grid is drawn by grind in every window, so a screen reader finds only what grind tells it. Since 2026-12-28 that
is a table of rows and cells with their headings in the browser (`doc/web-shell.md`, "Read aloud"), GNOME
(`doc/sheet-shell.md`, "Theme, accessibility"), Windows (`doc/windows-shell.md`, "Accessibility") and on the Mac
(`doc/macos-shell.md`, decision 10).

What is missing is proof: the Mac's has compiled and never run, and nobody has listened to any of them.

## Proposal

What a cell says is decided once, in `grind-sheet` (`place`): row and column heading, text, formula, comment, links
and findings. Each client hands that to its platform.

Decisions:

- **The order**: the browser, whose platform does most of it (`role="grid"`), then GNOME, Windows and the Mac.
- **How Windows and the Mac do it**, decided: UI Automation and `NSAccessibility` by hand. AccessKit was allowed, and
  turned out to have no tables on either (`doc/windows-shell.md`, "Accessibility").
- **What a heading is**, decided: the last frozen row, else a filter's, else the row the core recognises as one; the
  first frozen column (`grind_sheet::place::Headings`).

## To do

- [ ] Write down what each platform's grid pattern asks for, and what its screen reader does with it. The browser's
      is in `doc/web-shell.md`, without the second half.
- [x] Decide between AccessKit and the platforms' own interfaces.
- [x] The description in `grind-sheet` (`place`), with tests; the GNOME and Mac announcements are made from it.
- [x] Browser: grid, row, cell and heading roles, the active cell and the selection; `ui_web/smoke.js` reads them.
- [x] Browser: what the assist band says while a formula is typed.
- [x] GNOME and Mac: the heading said when a move goes to another column.
- [x] GNOME: the cells in view as accessible children, read back over AT-SPI in a test.
- [x] Windows: the grid and its cells in UI Automation, read back in CI.
- [ ] Mac: the same in `NSAccessibility`, read back by a drive's `a11y` step. Built; done when
      `.github/scripts/mac-frames.sh` has passed on a Mac runner ("a screen reader does not find B1" is its failure).
- [ ] Windows on arm64: the drive passes. Its runner keeps the window behind, so it reads the selected cell and not
      the focused one; x64 has passed.
- [ ] Someone who works with a screen reader uses it, and what they find becomes issues.
- [x] `doc/feature-matrix.md` (*Accessibility floor*), the shell documents, the user guide and `CHANGELOG.md`.

## Caveats

- Passing a test that reads the tree back is not the same as being usable; only a person can say that.
- A sheet has a million rows. Only the cells in view, and those a reader asks for, are described.
- Out of scope: the word processor's pages in GNOME, Windows and the browser, which want an issue of their own.
