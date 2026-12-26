<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Inserting and deleting rows and columns

Every spreadsheet can make room in the middle of a table, and take a row out of it, with every
formula still pointing at the same cells afterwards. ODF says nothing about this: it is an edit,
not a format. What a reference does when rows move is LibreOffice's behaviour, measured below and
held by tests, and Excel's is the same in every case here.

## 1. What a reference does

Measured against LibreOffice 26.8.3 through its UNO API (`XTableRows::insertByIndex`,
`removeByIndex`), on a sheet with numbers in A1:A10, formulas in column D, and a second sheet
and two named ranges pointing at the first. Two rows inserted before row 5; then, from the same
start, rows 5 and 6 deleted.

| Before | Insert 2 before row 5 | Delete rows 5:6 |
|---|---|---|
| `=A5` | `=A7` | `#REF!` |
| `=SUM(A1:A10)` | `=SUM(A1:A12)` | `=SUM(A1:A8)` |
| `=$A$7` | `=$A$9` | `=$A$5` |
| `=SUM(A3:A4)` | unchanged | unchanged |
| `=SUM(A5:A6)` | `=SUM(A7:A8)` | `#REF!` |
| `=SUM(A4:A6)` | `=SUM(A4:A8)` | `=SUM(A4:A4)` |
| `=SUM(A5:A7)` | `=SUM(A7:A9)` | `=SUM(A5:A5)` |
| `=SUM(A6:A8)` | `=SUM(A8:A10)` | `=SUM(A5:A6)` |
| `=SUM(A:A)` | unchanged | unchanged |
| `=SUM(5:6)` | `=SUM(7:8)` | `#REF!` |
| `=SUM(A11:A12)` | `=SUM(A13:A14)` | `=SUM(A9:A10)` |
| `=SUM($A$5:$A$9)` | `=SUM($A$7:$A$11)` | `=SUM($A$5:$A$7)` |
| `=A$5+$A6` | `=A$7+$A8` | `#REF!` |
| `Sheet2: =Sheet1.A6` | `=Sheet1.A8` | `#REF!` |
| `Sheet2: =SUM(Sheet1.A4:A6)` | `=SUM(Sheet1.A4:A8)` | `=SUM(Sheet1.A4:A4)` |
| `Sheet2: =A6` (its own sheet) | unchanged | unchanged |
| name `$Sheet1.$A$4:$A$6` | `$Sheet1.$A$4:$A$8` | `$Sheet1.$A$4:$A$4` |

The rule, one end of a reference at a time, absolute or not:

- **Insert `n` rows before row `at`**: an end at or after `at` moves down `n`. So a range that
  starts before `at` and ends at or after it grows, one that ends just before `at` does not, and
  one that starts at `at` moves whole.
- **Delete rows `at..at+n`**: an end after them moves up `n`. A single cell inside them is
  `#REF!`. A range's start inside them becomes the first row after them, its end the last row
  before them; a range wholly inside them is `#REF!`.
- A whole-column reference (`A:A`) has no row and never moves. A reference to another sheet
  moves only when that sheet is the one edited.

**Columns are the same rule turned sideways**, measured the same way with two columns inserted
before E and E:F deleted: `=E1` → `=G1` / `#REF!`, `=SUM(D1:F1)` → `=SUM(D1:H1)` /
`=SUM(D1:D1)`, `=SUM(E:F)` → `=SUM(G:H)` / `#REF!`, a whole row (`1:1`) never moves.

Things that span rows follow the same rule, measured the same way:

- **A filter's range** grows over rows inserted inside it (not just below it), shrinks with rows
  deleted from it, and goes with the last of them.
- **A merge** grows over rows inserted inside it and shrinks with rows deleted from it, one row
  wide if need be — except that deleting its **first** row ends it, and the cell that was
  covered below shows.

LibreOffice keeps the column of a deleted reference (`=A#REF!`); here the whole reference is
`#REF!`, which evaluates the same. The formulas inside the deleted rows go with them.

Checkboxes, charts and array formulas, measured 2026-12-05 the same way on a file grind wrote:
checkboxes in E2, E3, E4, E5, E9 and E10 linked to F3, F3, F5, nothing, F9 and F10, one on a second
sheet linked to `Sheet1.F4`; a chart over A2:A7 with series B2:B7 and C2:C7 named by B1 and C1,
one over A3:A4 and B3:B4, and one on the second sheet over A2:A7 and B2:B7; array formulas over
C1:C4 and D1:E2, or C3:C6, C3 and C3:D3.

| What | LibreOffice | This build |
|---|---|---|
| a checkbox | moves with its cell: inserting 2 before row 3 puts E3's in E5 | as measured |
| what a cell accepts | as a conditional format: its ranges move and grow, and its formulas follow the reference rule from its base | not measured |
| a checkbox's link, on any sheet | follows the reference rule: F3 → F5, `Sheet1.F4` → `Sheet1.F6` | as measured |
| a link into deleted rows | stays as written: deleting rows 3:4 leaves E2's link F3 and the other sheet's F4 | as measured |
| a checkbox in deleted rows | goes when its box lies inside them; E4's 0.5 cm box reaches into row 5, so it moves to E3 | goes with its cell: a checkbox belongs to the cell it is drawn in |
| a chart's ranges, on any sheet | follow the reference rule: A2:A7 → A2:A9, B1 → B1, A3:A4 → A5:A6 | as measured |
| a chart range whose lines are all deleted | stays as written: A3:A4 after deleting rows 3:4; B2:B7 after deleting column B, now reading what was C | as measured |
| a chart's place | unchanged: a chart in `table:shapes`, as grind writes every one, is placed on the page | as measured |
| an array formula | above or left of the edit stays; below or right of it moves whole, its references following | as measured |
| inserting lines strictly inside an array, or deleting some of its lines | refused | refused |
| inserting lines at an array's first line | moves a one-line array; refuses one of more lines (C3:C6, rows before row 3) | moves it whole, whichever its size |
| deleting every line of an array | it goes | as measured |

## 2. How it is built

- **Two structural actions that only move**: `Action::InsertRows` shifts everything a sheet holds
  by position down, and `Action::RemoveRows` shifts it up over rows that are already empty. Each
  is the other's inverse. Deleting is therefore a batch: clear the rows (ordinary set-actions,
  whose inverses bring the contents back), remove them, then rewrite every reference. Undo is
  the batch's inverse and needs nothing of its own.
- **References are rewritten as `SetFormula`, `SetName`, … actions** after the move, by one pure
  function over the parsed formula (`formula::rows`), the way renaming a sheet rewrites them.
- **Saving**: the same rows and columns are first put into and taken out of the file's own XML
  (`odf::moved`), and the save then goes into that as into any file (`odf::source`). A cell that
  only moved keeps its element and what the model does not hold — a text's formatting, a
  validation — and an inserted row is one element more. A picture drawn in a cell keeps reaching
  the same cells (`table:end-cell-address`), a group that lost everything in it goes, and what
  the repeated row at the end stood for past the last row a sheet has is let go of.
  `sheet/tests/saved.rs` holds each as the difference it makes to the file.

## 3. In layers

1. Values, formulas, formats, styles, row heights and hidden rows; references in formulas and
   names — built.
2. The filter, merges and conditional formats — built: a rule's ranges move as ranges and its
   condition as a formula at its base, on any sheet that reads the edited one.
3. Columns, the same way — built: `App::insert_cols`/`delete_cols`, `Action::InsertCols`/
   `RemoveCols`, and a filter's fields renumbered to stay on their columns (a deleted column's
   field goes with it).
4. The CLI (`grind sheet insert-rows`, `delete-rows`, `insert-cols`, `delete-cols`) and every
   window — built. What "insert on this side of the selection" means is one function for all of
   them, `grind_sheet::nav::insert`: as many as are selected, past the whole of a lone merged cell,
   the selection moving onto the new lines. The key is Alt+Shift+arrow, the arrow being the side;
   Ctrl++, Excel's and LibreOffice's, is zoom in here. On the Mac it is ⌥⌘+arrow, since ⌥⇧+arrow
   selects by word in a text field.
5. Checkboxes, charts and array formulas, by the table in §1 — built. A file's chart whose
   ranges are all that changed, here or by renaming a sheet, keeps its own XML with only its
   addresses spelled again (`doc/chart-format.md`, Ranges moved); any other change writes it
   again from the model, and a save that would drop what the file's chart carries beyond the
   model (a date axis, its own number styles) is refused, naming it.
