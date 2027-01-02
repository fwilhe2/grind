<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Markdown as itself

A `.md` file is a text document in its own right: it opens as itself, Save writes Markdown back
to the same path, and a save changes only the bytes of what was edited. It is rule 7 (saving
never makes a file worse) applied to Markdown, the twin of the ODF splice in
`grind_core::odf::envelope`. The code is `text/src/commonmark/`; `text/tests/markdown.rs` holds
the rule against every Markdown file in the repository.

## 1. The flavour

CommonMark with GitHub's extensions, as `pulldown-cmark` reads them: tables, strikethrough, task
lists, footnotes and autolinks, plus YAML front matter (`---` … `---` at the top). Headings,
paragraphs, lists (bulleted and numbered, nested), quotes, fenced and indented code, pipe tables,
emphasis, strong, strike, code spans, links and pictures map onto the block model. An item's later
paragraph is part of the item, and a list is one numbering whatever stands inside its items. `<br>`
in a table cell, which has no other way to hold two lines, is a line break.

## 2. Opaque constructs

What the model cannot hold is carried as its source, never dropped:

| Construct | Carried as |
|---|---|
| HTML block, front matter, footnote definition, thematic break | Paragraphs in the style `Markdown Source`, one per source line |
| Link reference definitions, empty list items, anything else between two blocks that is not blank | The same, taken from the gap between them |
| Inline HTML (but `<br>` in a table cell), a footnote reference, a task marker (`[ ] `, `[x] `), a picture that cannot be found | A run in the character style `Markdown Source` |

`Markdown Source` is shown as code (`look::Role::Code`), is not spelling-checked, and is written
back verbatim, its text being its source. grind does not parse, render or validate HTML. Editing
inside one is editing its text.

## 3. The save rule

Reading keeps, beside the blocks, a `commonmark::Source`: the file's text, and for each *span* —
one block's whole lines, or a table, a fence, or blocks that share a line — the blocks it was read
as and a few hints (the list marker as spelled, the column a nested block starts in, the quote
depth, a fence's lines, a table's delimiter row).

On save, the document is walked against the spans:

- A span whose blocks are still in the document, consecutive and equal to what was read, is
  written as its own bytes.
- Every other block goes through the writer, at the place and depth its neighbours give it: the
  same column and next marker as a sibling, nested under its parent, or out of the list.
- Between two kept spans that were adjacent in the file, the file's own separator is kept.
  Otherwise one blank line separates blocks, and none separates two items of one list.

A save with no edits is byte-identical, BOM and final newline included.

### The writer follows the file's habits

What the writer spells, it spells as the file does where the file shows it: the emphasis and
strong markers (`*` or `_`) and bullet by majority, the line width paragraphs are wrapped at
(nearly the longest line a paragraph was broken after; none when fewer than half
of those breaks are where that width ran out, as in a file with one sentence per line), links to a URL
the file names by reference as `[text][label]`, and a picture's original path. A picture
inserted from the file's directory or below it is linked there (`App::link_picture`); any other is written as a
copy in `<name>.images/`. A new document
writes `*`, `**`, `-` and no wrapping.

## 4. The three decisions

1. **The source lives in a side table** — `Document::markdown`, which only the Markdown reader
   sets, as the ODF envelope does for ODF. Blocks stay format-neutral and nothing in the model
   knows where it came from. Saving as ODF drops the table, and a `.md` saved from that document
   again is written whole.
2. **Opaque content is a style, not a new kind of block or run.** `Markdown Source` is a plain
   paragraph and character style name; an ODF save writes it as one, so the source text survives
   as text in a monospace face and LibreOffice shows it as such. The style is undeclared in
   Markdown, so lint does not report it there.
3. **"Edited" is found by comparison**, not tracked by the editor. A span is kept when its blocks
   are unchanged and in order, whichever verb, undo or shell got them there; no command needs to
   know about Markdown for its edits to be saved correctly.

## 5. What Markdown cannot say

Formatting Markdown has no spelling for is refused, not dropped on save: `Error::Unsayable`
("Markdown has no way to say underline: save a copy as OpenDocument to use it"). It covers
underline, colour, highlight, size, font, letter spacing, raised and lowered text, small
capitals and case, a named paragraph style, a page break, page setup, a bookmark, a table of
contents and a picture's size. The windows hide or grey those buttons for a Markdown document;
typed `__x__`, which is underline in an ODF document (`doc/text-core.md`), is strong in a
Markdown one, as Markdown reads it.

An export of an ODF document leaves out the same, and says the rest as nearly as Markdown can:

| In the document | In the Markdown, and read back from it |
|---|---|
| Underline, colour, highlight, size, font, spacing, position, small capitals, case | The plain words |
| A weight other than bold | Bold, from 600 up |
| A paragraph or character style, a section, a page break, a bookmark, an empty paragraph, spaces a paragraph starts with | Left out |
| A table of contents | Left out: the headings are there |
| A heading below level 6 | Level 6 |
| A heading's number from a list, a line break in a heading | Left out; a space |
| A field | The words it shows |
| A merged cell | Its text in the first cell, the others empty |
| Several paragraphs or a list in a cell | Lines of one paragraph, with `<br>` |
| Code or a table before a nested list item | Inside the item above it, or the nested one would lose its level |
| A table's first row | The heading row, which reads back bold |
| A picture's size, and text beside it | The picture, its own size on a line |
| A picture's description with no title | Its alternative text, which reads back as the title |
| A footnote or an endnote | `[^1]` and its text at the end, which reads back as its source (§2) |

Everything else is kept both ways. `text/tests/markdown_parity.rs` is the whole list, a row for
each thing the model has, and fails when one of them starts or stops to survive.

## 6. Limits

- An edited block is re-spelled by the writer: its escapes, its emphasis and its line breaks are
  the writer's, following the habits above, not a character-for-character copy.
- A table and a fence are one unit: editing one cell rewrites the table.
- An ordered list's numbers after an inserted item are not renumbered in kept lines; Markdown
  renders them in sequence regardless.
- Markdown has no pages, so the windows show it in one column (`doc/page-model.md` §2.5). PDF export
  and printing set it on A4 pages.
