<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Markdown documents edit without pages

## Problem

Every graphical shell edits text on the printed pages (`doc/page-model.md`): `grind-print` sets
them and its raster is the screen. A Markdown file has no paper, margins, headers or page
breaks; a README shown as A4 sheets wastes the window and suggests a layout the file does not
have.

## Proposal

A Markdown document opens in a continuous view: one column, the window's width up to a reading
measure, no page edges, no page breaks. ODF documents keep pages. The view follows the document's
kind; there is no setting.

Decisions:

1. Where the continuous layout comes from. `grind-print` sets lines already; the continuous view
   is one page with an unbounded height and the window's width, so the screen stays the raster
   of the same layout engine rather than a second one (`doc/text-layout.md`, Path C).
2. What the page-only commands (page setup, page breaks, headers, print preview) do in a
   Markdown document: absent, not greyed.

## To do

- [ ] Decision 1 checked against `doc/page-model.md` and written there.
- [ ] Core: a layout with no page height for a Markdown document; incremental re-layout holds
      (`print/tests/incremental.rs`).
- [ ] GNOME, Windows, Mac and the browser: the continuous view for Markdown; the terminal is
      continuous already.
- [ ] Page-only commands hidden for Markdown in every window; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`, the user guide (via `grind text`).

## Caveats

- `App::is_markdown` says which kind a document is (`doc/markdown.md`); the windows already ask
  it to hide the formatting Markdown cannot say.
- PDF export of a Markdown document still sets pages; only the editing view drops them.
