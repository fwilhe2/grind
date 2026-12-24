<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A spreadsheet can be printed and exported to PDF

## Problem

No client can print a spreadsheet or export one to PDF, and neither can the CLI
(`doc/feature-matrix.md` §9, "Absent from every client"). `doc/not-doing.md` §2 keeps it under
*Not yet*, "When somebody asks", and `doc/pdf-export.md` puts it out of scope "on purpose: printing
a spreadsheet is rarer, and its page model (print ranges, repeated rows, scaling to fit) is a
different program".

For a 1.0 that is a hard gap. A budget, a timesheet or an invoice list is printed or sent as a PDF
at the end of its life, and the only way out of grind today is to open the file in LibreOffice.

What exists to build on:

- `grind-print` writes the word processor's PDF in the core, so every client and the CLI produce
  the same bytes, and its raster is the text window's screen (`doc/page-model.md`). `doc/pdf-export.md`
  names where a sheet would go: `grind sheet export-pdf`, "a `sheet.rs` beside it".
- Page geometry (`grind_core::page::PageGeometry`) is generic and read from ODF lengths.
- `grind_sheet::fit` already decides column widths for what a column has to show (`doc/fit.md`).
- The viewport (`App::get_viewport`) carries values as displayed, styles and spans.

## Proposal

Print a sheet the way LibreOffice reads the same file, so a document set up in LibreOffice prints
the same in grind. That makes this a facts problem first.

Decisions:

- **Facts before code.** How ODF says what to print, and how LibreOffice applies it, goes into
  `doc/ods-format.md` with citations before anything is built: the page style of each table
  (`style:master-page-name` on its table style), `table:print-ranges`, repeated rows and columns
  (`table:table-header-rows`, `table:table-header-columns`), `style:scale-to`,
  `style:scale-to-pages` (and LibreOffice's `X`/`Y` variants), page order, and the header and
  footer fields a sheet uses (sheet name, page n of N). Anything not measured is `UNVERIFIED` and
  not built.
- **The first version prints what the file says.** Print ranges, repeated header rows and
  columns, scaling, the page and its header and footer, read and honoured. Editing these from a
  window is a second step, one setting at a time, and the CLI gets each first.
- **One PDF in the core.** `grind-print` gains the sheet: paging columns and rows, drawing cells as
  the viewport has them (values as displayed, borders, fills, merges, alignment, rotation),
  charts through the existing chart painter. Every client prints through it, and its raster is
  print preview.
- **Gridlines and headers off by default**, as LibreOffice prints, unless the file says otherwise
  (to be measured).
- **Paper is ISO 216**, A4 by default (`doc/pdf-export.md` §8).

## To do

- [x] Facts: the attributes above in `doc/ods-format.md`, each measured against the pinned
      LibreOffice (print a vendored document to PDF and compare page breaks), with citations. — §3.8.
- [x] `grind-sheet`: read the print settings into the model; carry them on save (rule 7).
- [ ] `grind-print`: page a sheet; draw a page; tests against LibreOffice's page breaks for the
      vendored documents, and `print/tests/screen_is_paper.rs` over sheets.
- [ ] CLI: `grind sheet export-pdf book.fods out.pdf [--sheet NAME] [--paper a4]`;
      `doc/cli-parity-sheet.md`; a line in `examples/sample-sheet.sh`.
- [ ] Each client: Export PDF… and Print… (and print preview where the text window has one):
      GNOME, Windows, Mac, browser (`grind-web-print`), terminal (`:print`).
- [ ] CLI then clients: setting a print range and repeated rows, one verb each.
- [ ] `doc/not-doing.md` row moved to built; `doc/pdf-export.md`; `doc/feature-matrix.md`; user
      guide via `grind text`; `CHANGELOG.md`.

## Caveats

- **This is large.** A sheet's paging is its own layout problem (very wide sheets, page order,
  scale to N pages), and every client needs the commands. The facts step may show the first
  version should be smaller still: one sheet, its print range, A4, scaled to width.
- **Charts and pictures on a sheet** are drawn as they are on screen; anything the screen does not
  draw (`doc/not-doing.md` §1, draw objects) does not print either.
- **Decided against:** printing through each platform's own print system as the source of truth;
  the PDF is the core's, and a platform only sends it to a printer.
