<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Table borders and page breaks are drawn as Writer draws them

## Problem

`print/tests/data/pages/tables.fodt` and `boxes.fodt` set beside LibreOffice 26.8's PDF of the same
files (2026-12-22) differ in these places. None loses text; each can move a line or draw a
border that the reader of the same file elsewhere does not see.

- **Two rows that disagree about the border between them.** Writer draws the upper row's bottom
  border (a 3 pt blue one over a 4 pt double one); grind draws both, one over the other.
- **Room under a row's top border.** Every cell of a row starts below the row's thickest top border
  in Writer; in grind each starts below its own (`print/src/faces.rs`, the cell's insets).
- **A cell over several rows, cut by a page break.** Writer draws it on through the second row and
  again on the next page; grind draws only the first part.
- **Two cells side by side with a double border of unequal lines** draw both borders in grind.
- **A bordered paragraph in a table cell** cut by a page break does not take the room fact 98
  (`doc/odt-format.md` §5c) gives it outside a table.

## Proposal

Decide the border between two cells once, where the table's rows are laid out, rather than letting
each cell draw its own four (`print/src/text/mod.rs`, `styled_cell`). That is the first, second
and fourth point; the third and fifth are the paginator's.

## To do

- [ ] Facts: which border wins between two rows and between two columns, over widths, styles and
      colours, measured and added to fact 18.
- [ ] One border between two cells; cells of a row start level.
- [ ] A cell over several rows goes on over a page break.
- [ ] A boxed paragraph in a cell keeps its room at a page break.
- [ ] `print/tests/data/pages/*.out` read again for each; `CHANGELOG.md`.

## Caveats

A table no style describes keeps grind's own rules and padding, which Writer draws bare: a table
made in grind has to show its cells.
