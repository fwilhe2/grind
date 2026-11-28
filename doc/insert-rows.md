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

## 2. How it is built

- **Two structural actions that only move**: `Action::InsertRows` shifts everything a sheet holds
  by position down, and `Action::RemoveRows` shifts it up over rows that are already empty. Each
  is the other's inverse. Deleting is therefore a batch: clear the rows (ordinary set-actions,
  whose inverses bring the contents back), remove them, then rewrite every reference. Undo is
  the batch's inverse and needs nothing of its own.
- **References are rewritten as `SetFormula`, `SetName`, … actions** after the move, by one pure
  function over the parsed formula (`formula::rows`), the way renaming a sheet rewrites them.
- **Saving**: every row from the edit down is written again from the model. What the file held
  there that the model does not own — an annotation, a hyperlink — is caught by the save's loss
  check and refused (`Error::WouldLose`), never dropped.

## 3. In layers

1. Values, formulas, formats, styles, row heights and hidden rows; references in formulas and
   names — built. A sheet holding what a later layer moves is refused by name.
2. The filter, merges and conditional formats — built: a rule's ranges move as ranges and its
   condition as a formula at its base, on any sheet that reads the edited one. Then checkboxes
   and charts, each by §1; until then a sheet holding one, or read by one on another sheet, is
   refused.
3. Columns, the same way — built: `App::insert_cols`/`delete_cols`, `Action::InsertCols`/
   `RemoveCols`, and a filter's fields renumbered to stay on their columns (a deleted column's
   field goes with it).
4. The CLI (`grind sheet insert-rows`, `delete-rows`, `insert-cols`, `delete-cols`) and every
   window — built.
5. Checkboxes and charts: a checkbox's cell and link, a chart's ranges and anchor.
