<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A chart can be saved as SVG or PNG

## Problem

A chart can only be seen inside grind. To put one in a slide deck, an email or a web page, you
have to take a screenshot, or open the file in LibreOffice and export it there.

The pieces mostly exist:

- `grind_sheet::chart_paint` places every mark of a chart as a list of `Mark`s that no shell
  owns; every client draws from it.
- The browser already turns those marks into an `<svg>` (`ui_web/src/sheet/chart.rs`), but it
  lives in the shell and **estimates** text widths (`Estimate`, a fixed width per character),
  because the markup is written before the browser lays anything out.
- `grind-print` has the font stack (the only crate with one), `usvg`/`resvg` and PNG encoding
  (`print/src/svg.rs`, `print/src/raster.rs`).

## Proposal

`grind-print` writes a chart as an SVG with real text metrics, and as a PNG rasterised from
that SVG. Every client and the CLI call it, so they all write the same bytes.

Decisions:

- **The format comes from the file extension**: `.svg` or `.png`. Anything else is refused,
  with the two that are accepted named.
- **A PNG is 2× the chart's size on the sheet.** No `--dpi` or `--width` until someone needs a
  different answer (`doc/simplicity.md`).
- **Always the light scheme**, whatever the window is showing: an exported file is read
  somewhere else.
- **Text is set in the bundled faces**, as the PDF is, so the same file looks the same from every
  machine. In the SVG, text stays text (selectable, searchable), with the family named.
- **Chosen by index** in the CLI, as `chart-list`, `chart-reshape` and `chart-remove` already
  are; a window exports the selected chart (`doc/chart-handling.md` rule 10).

## To do

- [ ] `grind-print`: a chart to SVG from `chart_paint`'s marks, text measured with the bundled
      faces; a chart to PNG through `resvg` at 2×; tests that the PNG's raster matches the
      SVG's and that the SVG parses.
- [ ] CLI: `grind sheet chart-export <file> <index> <out.svg|out.png> [--sheet NAME]`;
      `doc/cli-parity-sheet.md`; a line in `examples/sample-sheet.sh`.
- [ ] Clients: *Export Chart…* on a chart's right-click menu (and the palette or menu verb that
      means the selected chart), with a save dialog. GNOME, Windows, Mac; the browser downloads
      the file; the terminal has `:chart export <path>`.
- [ ] Browser: draw charts with this SVG instead of `ui_web/src/sheet/chart.rs`'s estimate if
      `grind-web-print` can carry it without slowing the first paint; otherwise keep the estimate
      for the grid and name it as a gap in `doc/feature-matrix.md`.
- [ ] `doc/chart-format.md` (export), `doc/feature-matrix.md`, user guide via `grind text`,
      `CHANGELOG.md`.

## Caveats

- **The browser's fonts live in the print module**, which is loaded on first use
  (`doc/pdf-export.md` §7). Exporting from the browser loads it, like a PDF export does.
- **Out of scope:** copying a chart to the clipboard as a picture, inserting a sheet's chart into
  a text document, PDF of a single chart, and exporting every chart at once. Each can follow on
  the same function.
- **A pie with many slices or long category names** is laid out by `chart_paint` as on screen;
  the export does not lay it out again for a different size.
