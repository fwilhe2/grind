<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Copy, cut and delete in a filtered table take only the rows that show

## Problem

Filter a table, select a few of the rows that are left, copy, and paste into a new spreadsheet: every
hidden row in between arrives as well. Seen in the GNOME window; every client does it, since all of them
copy through `grind_sheet::clip::rect_text` and `rect_html` (`sheet/src/clip.rs`), which go over every row
from the first selected to the last and ask nobody what is hidden.

The same selection does worse on the way out. **Cut** copies the rectangle and then empties it with
`App::clear_range` (`ui_sheet_gtk/src/grid.rs`, `copy`; `ui_win32/src/win.rs`, `copy`), hidden rows
included, so rows nobody saw are emptied. It is one undo step, but nothing says that it happened.

The status bar has the same blind spot: `summary::summarise` (`sheet/src/summary.rs`) adds up the hidden
rows, so the sum of what a filter left is the sum of everything between the first and the last of it.

## Proposal

An action on a selection is about the rows that show. The rule lives in the core, once, and the shells ask
it: the rows of `start..=end` that `App::hidden_rows` does not name.

Decisions:

1. **Which hidden rows.** A row the filter hides is left out. A row or column hidden by hand is a different
   act, and what LibreOffice and Excel copy of one is not measured here. Recommended: measure, then do as
   LibreOffice does.
2. **What the command line does.** `grind sheet clear book.ods A2:A9` names its cells, and a script relies on
   all of them. Recommended: `App::clear_range` stays as it is, and leaving rows out is for a selection.
3. **The status bar.** Recommended: sum, count and average of what shows, as `SUBTOTAL` leaves out filtered
   rows (`doc/ods-format.md`). The totals the summary's menu writes into a cell are `SUM` today; they
   either become `SUBTOTAL(9;…)` in a filtered table or keep a number that differs from the one clicked.
4. **What else.** Fill, formatting and pasting over a filtered selection reach hidden rows too. Pasting is
   the hard one: rows pasted onto a filtered table either skip the hidden ones or overwrite them. Recommended:
   measure all three with the first step, and give pasting an issue of its own if the answer is to skip.

## To do

- [ ] Measure LibreOffice: copy, cut, delete, fill, format and paste over a selection holding rows hidden by a
      filter and by hand. Into `doc/ods-format.md` or `doc/sheet-shell.md`, cited.
- [ ] Take the four decisions.
- [ ] Core: the rows of a selection that show, and `clip::rect_text` and `rect_html` over them. Tests: a gap in
      the middle, the heading selected, nothing left showing, no filter.
- [ ] Core: emptying those rows only, as one undo step. Test: cut in a filtered table, clear the filter, and the
      hidden rows are as they were, before and after undo.
- [ ] Core: `summarise` over the rows that show, and what the summary's menu inserts.
- [ ] Every shell: Copy, Copy Value, Cut, Delete and dragging or `:yank`/`:yank-values` go through it (GNOME,
      Windows, Mac, browser, terminal).
- [ ] Fill and formatting, as decided.
- [ ] `CHANGELOG.md` and the user guide's 3.20, which says that calculations still use hidden rows: formulas do,
      the status bar no longer.

## Caveats

- A copied formula keeps its references, so one that reads the row above it reads another row once the rows
  between are left out. That is so in every spreadsheet; Copy Value is the way round it.
- A selection whose rows are all hidden copies nothing, and says so rather than clearing the clipboard.
- Not a multiple selection: it stays one rectangle, and only what is read from it changes.
