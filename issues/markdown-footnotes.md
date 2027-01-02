<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A footnote in a Markdown file is a footnote

## Problem

An export writes a document's notes as `[^1]` with their text at the end, and grind does not read them back. In a
Markdown file `[^1]` and `[^1]: The note.` are carried as source (`doc/markdown.md` §2): every window shows them as
typed, in monospace, and saving as ODF or exporting a PDF keeps them so. A document taken to Markdown and back has lost
its notes, though the words are there. The rows are in `text/tests/markdown_parity.rs`.

## Proposal

The reader makes the note the document model has (`Run::Note`), from a reference and its definition.

Decisions:

- To decide: whether that holds for a Markdown file as well, or only where Markdown goes into ODF (Import Markdown,
  saving as ODF). The first needs the save rule (`doc/markdown.md` §3) to cover a definition that stands apart from the
  block that cites it, and its label (`[^name]`) kept.
- A definition nothing cites, a reference with no definition, and a note cited twice stay source. So does a note
  holding what a note cannot: a list, a table, code.
- An endnote comes back as a footnote: Markdown has one kind.

## To do

- [ ] The decision.
- [ ] The reader, and for a Markdown file the save rule; an untouched file stays byte for byte.
- [ ] The rows in `text/tests/markdown_parity.rs`, and a note in `print/tests/markdown_layout.rs`.
- [ ] Insert Footnote… in a Markdown document, refused today (`doc/text-core.md`, *Footnotes and endnotes*, decision 5).
- [ ] `doc/markdown.md` §2 and §5, the user guide (via `grind text`), `CHANGELOG.md`.
