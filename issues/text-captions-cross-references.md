<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Numbered captions, and references to them and to headings, kept up to date

## Problem

A report says "Figure 3 shows…" and "see §2.1"; when a figure is added or a section moved, every
number has to follow. Writer does this with `text:sequence` (rng:8655) for captions and
`text:sequence-ref`, `text:reference-ref` and `text:bookmark-ref` for references. grind reads
them and authors none:

- A caption's `text:sequence` is read only as its computed text, flattened into the picture's
  caption run (`doc/odt-format.md`, the `draw:text-box` caption fact; `text/src/odf/read.rs`,
  `TextBoxSearch`).
- `sequence-ref`, `reference-ref` and `bookmark-ref` are on the reader's list of fields
  (`text/src/odf/read.rs`), and editing a paragraph that holds a field is refused
  (`doc/not-doing.md` §2, "Saving never makes an existing file worse").
- Bookmarks and outline paths already find a place again after edits (`grind text --help`), and
  a link can point at a bookmark (`grind text link`), but a link shows the words it was given,
  never a number.
- A table has no caption at all.

## Proposal

Two new kinds of run, each carrying what it means rather than what it shows, with the number
derived as `grind_text::numbering` derives list and heading numbers, never stored as truth:

- **A numbered caption**: a sequence name (`Figure`, `Table`, or one the document declares in
  `text:sequence-decls`), counted in document order, under a picture or above or below a table.
- **A reference**: to a caption (its number, or "Figure 3", or its page) or to a heading or a
  bookmark (its number, text or page), shown as it would print.

Decisions:

1. **Which reference formats.** Writer's `text:reference-format` has several values; take the
   ones a report uses (number, category and number, text, page), measured.
2. **What the file holds.** A field's cached text is written as Writer would compute it, so
   LibreOffice and any reader without field support show the right number.
3. **A reference to nothing** is a lint error, like `unknown-bookmark`.
4. **Markdown and the projection.** The projection gets a spelling for both. Markdown has none;
   export writes the shown text, as it does for a table of contents.

## To do

- [ ] Measure how Writer writes, numbers and updates `text:sequence` and the three reference
      fields, including per-chapter numbering and a table's caption: cite each fact in
      `doc/odt-format.md`; unmeasured is `UNVERIFIED`.
- [ ] The two runs in the model, the reader and writer; editing a paragraph holding one no longer
      refused; loop C keeps them; `text/tests/never_worse.rs`'s `REFUSED` shrinks.
- [ ] Numbering and the reference's shown text derived in the core, recomputed on edit;
      `grind-print` draws them.
- [ ] Lint: a reference to nothing.
- [ ] Projection spelling (`doc/projection-text.md`, `projection_scope.rs`); Markdown export.
- [ ] CLI: `grind text caption`, `grind text ref`; `doc/cli-parity-text.md`, a line in
      `examples/sample-text.sh`.
- [ ] Every window and the terminal: insert a caption, insert a reference with a list of
      targets; `doc/feature-matrix.md`.
- [ ] `doc/text-core.md`, `doc/not-doing.md` §2's fields row; `CHANGELOG.md`, the user guide (via
      `grind text`).

## Caveats

- A list of figures or of tables is a generated index, which `doc/not-doing.md` §1 keeps out;
  it would be a separate decision, like the table of contents was (`doc/table-of-contents.md`).
- Captions and references to equations wait on equations, which are out of scope.
- Numbered headings come with `text-template-swap.md`.
