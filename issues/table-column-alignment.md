<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A table's columns can be centred and right-aligned

## Problem

Markdown says how a table's column is aligned (`:-:`, `--:`), and grind has no place for it. In a Markdown file the
rule line is kept as it was spelled (`Hints::delimiter` in `text/src/commonmark/source.rs`), so it survives a save, but
no window shows it. `grind text import-md` and saving as ODT lose it, and an export writes `---` for every column
(`table` in `text/src/commonmark/mod.rs`), whatever the document has.

The model has no direct paragraph alignment at all: it comes from a named style only
(`ParagraphProps::text_align`, `text/src/paragraph.rs`).

## Proposal

A cell's paragraphs carry their alignment, and a column is aligned when its cells are.

- **Decision: where it lives.** Alignment as direct formatting of a paragraph, which is what ODF has (`fo:text-align` in
  an automatic style), or of table cells only. The first is the larger feature and the one people look for outside
  tables too; to be settled first.
- **Decision: what an export says of a column whose cells differ.** Recommended: the alignment of the cells below the
  header when they all agree, else none.

## To do

- [ ] Both decisions.
- [ ] Measure what LibreOffice writes for an aligned cell; cite it in `doc/odt-format.md`.
- [ ] Model, ODT reader and writer, undo; loop C keeps it.
- [ ] Markdown in and out; an untouched table stays byte for byte.
- [ ] CLI verb, `doc/cli-parity-text.md`, a line in `examples/sample-text.sh`.
- [ ] Every window and the terminal: shown and set; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`, the user guide (via `grind text`), and the row in the list of `issues/odt-markdown-parity.md`.

## Caveats

- Markdown aligns columns, never cells or paragraphs: alignment outside a table is refused in a Markdown document, like
  underline (`doc/markdown.md` §5).
