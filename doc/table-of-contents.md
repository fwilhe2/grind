<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A table of contents

`doc/text-core.md` put authoring generated content behind a gate: "authoring one means owning
the derivation, the numbering, and the update policy". This is the table of contents through
that gate, and only it — an alphabetical index, a list of figures or a bibliography is still read
and carried, never made.

## What it is

A title, then one entry per heading down to a depth, each the heading's text (its outline
number in front, when it has one), a dotted tab and the number of the page the heading is
printed on — the whole entry a link to the heading. It is the shape LibreOffice writes
(`doc/odt-format.md` §5c fact 16, and the Calc Guide's own tables), so a table made here is one
LibreOffice shows, updates and keeps.

## The derivation: generated blocks, made again whole

The entries are blocks, so every shell shows and prints them with nothing new, and a page is cut
with them in it. Each is marked `Block::generated` with its index's identity and how to make it
(`model::Contents`): depth, title, the style of the title and of each level, and which element
of the file it came from.

- **Made, never typed.** `App::insert_contents` puts one in; `App::update_contents` makes every
  table again from the outline. An edit to an entry is refused (`block_at`); a change over a
  range — select all, then Bold — passes the entries by.
- **One undo step.** Making one is a batch of block actions, so undo takes it back whole,
  bookmarks included.
- **Links by bookmark.** A heading an entry points to gets a bookmark if it has none, named as
  LibreOffice names its own (`__RefHeading___Toc…`), and the entry links `#` to it. Those names
  are nobody's, so no list a person picks a bookmark from shows them.
- **Styles.** A table made here wears automatic paragraph styles, `Cgrind0` (the title) and
  `Cgrind1`… (each level): a bold title, each level indented 0.5 cm, a dotted right tab at the
  text's edge, level 1 bold. The writer declares them when the file does not. A table read from
  a file keeps, level by level, the style its old entries wore — found through the heading each
  linked to, since a file's templates may name styles the file never declares.
- **The link's style.** A level's `text:index-entry-link-start` may name a character style
  (`text:style-name`, rng:17302) — Writer's templates name `Internet_20_link`, navy and
  underlined. A table made again dresses each entry's heading text in it; the chapter number and
  the page number stay plain, as Writer's own template keeps them outside the link's style.

## The numbering: the pages are the caller's

Page numbers exist where pages are cut, which is where text is measured: `grind-print`.
`App::update_contents` takes a function from a heading to the number it is printed with;
`grind_print::update_contents` typesets, hands that over, and typesets again until nothing
changes — a table that grows by a page moves every heading after it.

## The update policy: when asked, and before anything is printed

LibreOffice does not make a table again when it opens a file (fact 79): what was saved is what
it shows. So:

- `grind text contents FILE AT` inserts one and numbers it; `grind text contents FILE` makes
  every table again. That is the update.
- `export-pdf`, `preview`, `pages`, `locate` and `hit` update a document in memory before they
  typeset it, so a PDF is always right, and save nothing.
- Nothing else updates one: an edit leaves the table as it was until it is updated, as in
  LibreOffice.

## Writing and reading

A table read from a file and never made again goes back as the file's bytes (R6). One made again
is written from its blocks: the file's own start tag and `text:table-of-content-source` when it
came from one, else this writer's — LibreOffice's entry template, a link around chapter, text,
right tab and page number for each level. What a made-again table replaced is not counted as
lost by the never-worse check (`envelope::losses_allowing`): it was generated. Reading one
back finds its depth in `text:outline-level`, its styles in the templates, and its title in
`text:index-title`.

## Not done

- Shells insert and update one only through the CLI so far (`doc/feature-matrix.md`).
- A heading whose bookmark is a range (`text:bookmark-start`…`end`, what LibreOffice turns the
  anchors into on saving) cannot be retyped: the model keeps a bookmark as a point, and the save
  would drop the range. The table updates; the heading's text does not change.
- No other index is made: an alphabetical index needs index marks, a list of figures captions
  with sequence fields, and neither is modelled.
