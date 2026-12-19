<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Footnotes and endnotes are inserted and edited in every window

Builds on `doc/text-core.md`, *Footnotes and endnotes*.

## Problem

`grind text note` inserts a footnote or an endnote, and `grind text set p12+40/p1 …` changes its
text, but no window can do either: a caret is a place in the body, and a note's paragraphs are
not among its blocks.

## Proposal

The simple way first: three commands that ask for text, where each window already asks for a
bookmark's name.

1. **Insert Footnote…** and **Insert Endnote…** ask for the note's text and cite it at the caret
   (`App::insert_note`). Where insertion is refused (a table cell, a Markdown document, numbering
   counted per page), the refusal is shown as any other.
2. **Edit Note…** offers the note cited at the caret or just before it (`App::note_near`), its
   paragraphs one per line, and gives the edited text back (`App::set_note_text`), which replaces
   only what differs, so formatting outside the edit stays. A window whose prompt holds one line
   joins and splits paragraphs at nothing: a note of several paragraphs is edited in a window
   with a multi-line field, or from the CLI.
3. **Deleting** a note is deleting its mark, as it is already.

Editing a note on the page itself, with the caret in it, is left for when someone asks: it needs
the caret to stand outside the body in every editor and `grind-print` to map points in notes.

## To do

- [x] Core: `App::note_near`, `App::set_note_text`; parity rows.
- [x] GNOME: the three commands in the main menu.
- [x] Browser: in the palette; `ui_web/smoke.sh`.
- [x] Windows: the Insert menu.
- [x] Mac: the Insert menu.
- [ ] Terminal: `:footnote`, `:endnote`, `:note`.
- [ ] `doc/feature-matrix.md`, `CHANGELOG.md`, the user guide §4.11 (via `grind text`).
