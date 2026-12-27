<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A filter takes a condition, such as more than 5000

## Problem

To see the payments over 5,000 in a table, every amount over 5,000 has to be ticked one by one, and a new row
with a new amount is hidden until it is ticked as well. A filter is a set of displayed texts per column
(`Filter::keep`, `sheet/src/filter.rs`) and nothing else.

ODF has had such conditions all along: `table:filter-condition` carries an operator and a value, with
`table:data-type="number"`. A file that uses one is read without it. Tried on 2026-12-27 with a filter
`table:operator="&gt;" table:value="5000"` on the second column:

- The file opens with every row showing, those the file hides too, and nothing says so.
- An edit elsewhere keeps the condition in the file.
- Choosing a value in *another* column writes a new filter without it. The condition is gone, with no word and
  exit status 0: `envelope`'s vocabulary counts the whole `table:filter` as the model's (`sheet/src/odf/write.rs`).

An Excel workbook loses its conditions as well, but says so (`Appearance::FilterCriterion`, `xlsx/src/sheet.rs`).

## Proposal

A column keeps either a set of values, as now, or a comparison with a number: `>`, `>=`, `<`, `<=`, `=`, `<>`,
or two of them together, for amounts between two bounds. The number behind the cell is compared, not
the text it shows, so `5,000.00 €` is not more than 5000 and a rounded display changes nothing.

It is typed into the field that searches the list (`issues/search-a-filter-list.md`): `> 5000` is a condition,
`rewe` a search. The list shows what the condition leaves, before it is applied.

Decisions:

1. **How two bounds are typed.** Recommended: `> 1000 < 5000`, both holding, with no word to translate.
2. **How a number is typed.** Recommended: as into a cell of the document, so `> 1.000,50` in a German one, and
   `> 2026-01-01` in a column of dates. `€` is allowed and ignored.
3. **Text and empty cells** under a numeric condition. Measured first; expected to be hidden by all but `<>`.
4. **Finding it without knowing the syntax.** Recommended: in a column of numbers the empty field's hint says
   `Search, or > 5000`. No second dialog.
5. **What is still not read**: text conditions (`begins-with`, patterns), the top ten, colours, an *or* across
   columns. They stay in the file as now, but a change to the filter that would drop one is refused
   (`Error::WouldLose`), and opening says that a filter was not applied.

## To do

- [ ] Changing a filter that holds a condition grind does not read is refused, not written without it. This is
      independent of the rest and loses data today. Test in `sheet/tests/never_worse.rs`.
- [ ] Measure LibreOffice into `doc/ods-format.md`: the spelling of each operator, two conditions on one column,
      `table:data-type`, how a date is written, text and empty cells, equality on a rounded display, and what a
      round trip gives back.
- [ ] Take the decisions.
- [ ] Core: the condition in `Filter`, `hides`, and the reading of what was typed, shared by every client. Tests by
      the measured document, as `filter_matches_libreoffice` does for values.
- [ ] ODF reader and writer, valid against the schema, and loop C both ways.
- [ ] `.grind`: a node beside `keep`, in `doc/projection-sheet.md`, reader, writer and loop F.
- [ ] `grind diff`, `grind merge` and inserted or deleted columns carry it as they carry `keep`.
- [ ] CLI: `grind sheet filter book.ods A1:F90 'C>5000'` beside `C=Desk`, and reading a filter prints its
      conditions; `doc/cli-parity-sheet.md` and a line in `examples/sample-sheet.sh`.
- [ ] Excel's numeric conditions are imported, and only the others counted as lost.
- [ ] The field in GNOME, the browser, Windows and the Mac; `:filter > 5000` in the terminal.
- [ ] German for the new words, `doc/feature-matrix.md`, `CHANGELOG.md` and the user guide's 3.20.

## Caveats

- `C=5000` on the command line means the displayed text `5000` today, and stays so.
- Hidden rows are derived on every read, so a condition over a formula column changes what shows after a
  recalculation. That is wanted; a save has to mark the rows anew, as it does for values.
- Not an advanced filter with criteria in cells, and not a query language: one comparison or two, per column.
