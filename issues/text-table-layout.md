<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A table in a text document can be shaped, and prints across pages

## Problem

Tables in text documents are read, written, projected and drawn (`doc/text-core.md`), but their
merged cells can only be kept, never made:

- **Merged cells.** A merge read from a file is kept, projected and drawn, but no client merges or
  splits cells (`doc/feature-matrix.md` §7 ᵗ, gap 3).

A table people write by hand (a price list, a schedule, a comparison) needs a heading cell across
two columns. The other two things it needs are built: a header that stays on every page
(`App::set_header_rows`) and a narrow first column (`App::set_column_width`).

## Proposal

**Merge and split cells**: over a rectangular selection of cells, as
`table:number-columns-spanned` / `number-rows-spanned` and covered cells. Merging joins the cells'
blocks in reading order; splitting leaves the content in the first cell.

Decisions:

- **Facts first.** How Writer writes covered cells goes into `doc/odt-format.md` with citations
  before code.
- **Table styles stay out.** Borders, shading and the table's own style definition remain read and
  kept, not edited (`doc/not-doing.md`). Column widths are the one property taken.
- **`table:formula` stays out**, gated on `doc/odt-format.md` §5's open question.

## To do

- [x] Facts: how header rows repeat (`doc/odt-format.md` §5c fact 99).
- [x] Facts: column widths (`doc/odt-format.md` §5c fact 100).
- [ ] Facts: merges, in `doc/odt-format.md`, measured against the pinned LibreOffice.
- [x] Print: repeat header rows across pages (`print/tests/data/pages/tables.fodt`).
- [x] Header rows: mark and unmark, core, CLI, clients.
- [x] Widths: core action, new column styles copied from the table's own, CLI, drag in GNOME,
      Windows, Mac and the browser; the terminal by a command.
- [ ] Merge and split: core action and its inverse, ODT write, CLI, clients.
- [ ] Loop C for merges (heading rows and widths have theirs); `doc/cli-parity-text.md`; a line in `examples/sample-text.sh`.
- [ ] `doc/not-doing.md` row and `doc/feature-matrix.md` gap 3 updated; user guide via
      `grind text`; `CHANGELOG.md` per part.

## Caveats

- **Merges and the caret.** Moving through a merged cell, and selecting across one, need rules in
  the core's caret (`caret::Editor`). That is most of the work.
- **Importing `.docx`** already brings widths and merges in as ODF; this issue makes them editable,
  not newly imported.
- **Out of scope:** table styles, table formulas, nested tables (`doc/not-doing.md`).
