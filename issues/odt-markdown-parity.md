<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A text document looks the same as ODT and as Markdown, and tests hold it

## Problem

Markdown goes in and out of a text document (`text/src/commonmark/`), and nothing says as a whole which formatting
survives which way. What is tested today compares grind's own model only:

- `text/src/properties.rs`, `markdown_says_the_same_after_one_round`: what was exported reads back as it was.
- `text/src/commonmark/mod.rs` and `text/tests/markdown.rs`: single constructs, and the save rule of `doc/markdown.md` §3.
- `what_markdown_cannot_say_is_named`: the character formatting a Markdown document refuses.

Loop C (`text/tests/roundtrip.rs`) has no document that came from Markdown. So two pictures side by side in a Markdown
table were thumbnails in LibreOffice, and the rows ran into each other, with every test green: the model was right, and
the ODT left out what LibreOffice needs to draw it (`doc/odt-format.md` §5c fact 50).

## Proposal

Two halves, which can land apart.

- **A table of constructs.** One list, in a test, of every kind of block, character format and inline element the model
  has: its ODT, its Markdown, and what each direction does, *kept*, *changed* (to what) or *dropped*. The test makes the
  document, goes ODT → Markdown → ODT and Markdown → ODT → Markdown, and holds the outcome to the list both ways, so a
  construct that starts to survive has to be moved as well as one that stops. Decision: matched exhaustively over the
  model's enums and `CharStyle`'s fields, so that a new one does not compile until it has a row.
- **What LibreOffice makes of it.** Documents written in Markdown, saved as ODT and taken through the pinned LibreOffice:
  read back they are the same model (loop C), and laid out by it, pictures, table columns and list indents are where
  grind has them. Decision: compared by position and size from the PDF, with a tolerance, never by pixels: the fonts
  and line breaks differ for reasons that are not this one's.

A difference the tests find is fixed when it is small, and is otherwise a row in the list and an issue of its own.

## To do

- [ ] The list and its test, in `text/tests/`, with pictures (sizes, alternative text), tables (spans, widths, several
      paragraphs in a cell), lists (nested, numbered, a start number), code, links, notes and breaks in it.
- [ ] `doc/markdown.md` §5 says what an export drops, next to what an edit is refused for, from that list.
- [ ] Markdown documents in loop C: one of everything Markdown has, and the repository's own Markdown files, which
      `text/tests/markdown.rs` already finds.
- [ ] The layout comparison, with the gallery (pictures in a table) first. Shown to fail with the sizes or the
      `as-char` anchor taken out again.
- [ ] `CLAUDE.md`'s table of loops.

## Caveats

- **Reasonable means what Markdown can say.** Colour, size, underline, page setup and merged cells are dropped by
  design (`doc/markdown.md` §5); the list records them and does not ask for a spelling, and HTML is not one.
- **The layout half needs LibreOffice**, so it skips with a notice without one, as loops C, D and E do.
- **Table borders**: a table grind makes has no borders in LibreOffice, while grind draws some. That is ODT against
  grind's own windows rather than against Markdown, and not decided here.
- **Out of scope**: quotes, rules and task lists as constructs of their own (`issues/markdown-constructs.md`), and the
  alignment of table columns (`issues/table-column-alignment.md`); both are rows in the list until they are built.
