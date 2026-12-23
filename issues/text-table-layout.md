<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A table in a text document can be shaped, and prints across pages

## Problem

Tables in text documents are read, written, projected and drawn (`doc/text-core.md`), but their
shape can only be kept, never changed:

- **Column widths.** The table's style (its widths, borders and background) is read for showing
  (`text/src/table_look.rs`) and carried through every save as the file spelled it
  (`doc/not-doing.md` §2, *A table's own style, and its formulas*). No client and no CLI verb sets
  a width. A table made in grind has equal columns for life.
- **Merged cells.** A merge read from a file is kept, projected and drawn, but no client merges or
  splits cells (`doc/feature-matrix.md` §7 ᵗ, gap 3).

A table people write by hand (a price list, a schedule, a comparison) needs both: a narrow first
column, and a heading cell across two columns. The third thing it needs, a header that stays on
every page, is built (`App::set_header_rows`).

## Proposal

Two parts, each landing whole (core, ODT, CLI, clients) before the next:

1. **Column widths**: set by dragging a column edge in every window that has a pointer, by a
   width in the CLI (`grind text table-width ADDR COL WIDTH`), and *equal widths* as a verb.
   Written as `style:column-width` / `style:rel-column-width` on the table's column styles,
   spliced into the table's existing style (`envelope::patch_style`), never a regenerated table.
2. **Merge and split cells**: over a rectangular selection of cells, as
   `table:number-columns-spanned` / `number-rows-spanned` and covered cells. Merging joins the
   cells' blocks in reading order; splitting leaves the content in the first cell.

Decisions:

- **Facts first.** Which width attribute Writer writes and reads first, and how it
  writes covered cells go into `doc/odt-format.md` with citations before code.
- **Table styles stay out.** Borders, shading and the table's own style definition remain read and
  kept, not edited (`doc/not-doing.md`). Widths are the one property taken.
- **`table:formula` stays out**, gated on `doc/odt-format.md` §5's open question.

## To do

- [x] Facts: how header rows repeat (`doc/odt-format.md` §5c fact 99).
- [ ] Facts: column widths, merges, in `doc/odt-format.md`, measured
      against the pinned LibreOffice.
- [x] Print: repeat header rows across pages (`print/tests/data/pages/tables.fodt`).
- [x] Header rows: mark and unmark, core, CLI, clients.
- [ ] Widths: core action, splice into the table's style, CLI, drag in GNOME, Windows, Mac and the
      browser; the terminal by a command.
- [ ] Merge and split: core action and its inverse, ODT write, CLI, clients.
- [ ] Loop C for each; `doc/cli-parity-text.md`; a line in `examples/sample-text.sh`.
- [ ] `doc/not-doing.md` row and `doc/feature-matrix.md` gap 3 updated; user guide via
      `grind text`; `CHANGELOG.md` per part.

## Caveats

- **Merges and the caret.** Moving through a merged cell, and selecting across one, need rules in
  the core's caret (`caret::Editor`). That is most of part 2's work.
- **Importing `.docx`** already brings widths and merges in as ODF; this issue makes them editable,
  not newly imported.
- **Out of scope:** table styles, table formulas, nested tables (`doc/not-doing.md`).
