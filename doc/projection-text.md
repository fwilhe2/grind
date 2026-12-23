<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The projection's grammar — `grind text`

> **1:1 with the subset this build supports — and the subset is still evolving.**
> — `doc/dsl.md` §3.7

The twin of `doc/projection-sheet.md`, one per application by **R9**, and the one where §3.7's
promise is kept *literally*. That section says the projection's vocabulary is checked "against
the same two lists"; the spreadsheet turned out to have neither, and is checked against its
model instead. A text document has one: `doc/text-core.md`'s element table is a real scope line,
already parsed by `text/tests/scope.rs` and already held against `grind_text::implemented()`.
So the rule here is the one §3.7 actually wrote down —

> An element that enters the scope line without a projection spelling fails the build, and a
> projection spelling with no element behind it fails it too.

`text/tests/projection_scope.rs` is that test, four ways:

1. **Every element `grind_text::implemented()` returns has a spelling here** — a node, a piece
   of inline notation, or a `gap:` with a reason. Nothing may be absent.
2. **Every node this document names is one the writer emits**, read out of
   `text/src/projection/write.rs`, and every node the writer emits is named here.
3. **Every example parses**, with a `grind text` header on it.
4. **Every example still holds its spelling after a round trip** — read it, project the model it
   produced, and the spelling has to come back. This is what separates *accepted* from
   *carried*: something the reader parses and then throws away passes (3) and fails here.

## The blocks

One node per block, and the body is **flat** — `model.rs`'s founding schema fact (rng:16938): a
`text:h` does not contain the paragraphs under it, so a heading's level and a list item's depth
are numbers rather than nesting.

| Node | Carries | Example |
|---|---|---|
| `p` | `BlockKind::Paragraph`, with the block's runs as its string | `p "an ordinary paragraph"` |
| `h` | `BlockKind::Heading`, its `text:outline-level` as the first argument | `h 2 "Addresses"` |
| `li` | `BlockKind::ListItem`, its nesting depth as the first argument. `numbered=#true` numbers it instead of giving it a bullet; the number itself is where the item stands, and is not written | `li 2 "a nested item"`, `li 1 "first" numbered=#true` |
| `list` | **read only** — the authoring spelling for a run of `li`, which supplies their depth by nesting. The writer never emits one, because the model is flat | `list { li "in a list" }` |
| `table` | one `table:table`, its `table:name` as its argument. A table is the maximal run of consecutive blocks naming it (`model::Cell`), so this node *is* that run. `columns=` is each column's share of the table's width, written in percent and left out when they are equal | `table "Prices" { row { cell { p "Item" } } }`, `table "Prices" columns="30 70" { row { cell { p "Item" } } }` |
| `row` | one `table:table-row`. It carries no number: a row is the *n*th row because *n* rows came before it, exactly as a `list`'s nesting supplies a depth. `header=#true` puts it in `table:table-header-rows`, repeated on every page | `table "T" { row { cell { p "a" } }; row { cell { p "b" } } }` |
| `cell` | one `table:table-cell`, holding blocks — its content is the body's own production (rng:16126), so a cell holds paragraphs, headings and lists. Its column is how many columns came before it; `span=` and `rows=` are `table:number-columns-spanned` and `table:number-rows-spanned` | `table "T" { row { cell span=2 { p "wide" } } }` |

**Two of the five table elements are spelled by implication rather than by a node**, which is
what a coordinate model buys and is worth stating: `table:table-column` is the *width* of the
widest row, so the writer counts the cells rather than being told; and
`table:covered-table-cell` is every position a `span=`/`rows=` reaches over, so the reader steps
past those positions instead of reading a placeholder for each. Both are written back into the
ODF the model implies, which is why `text/tests/loop_f.rs` compares `Block::cell` whole — a span
this file got wrong moves every cell after it and nothing else would notice.

A table's own `table:style-name` — its borders, its background — has no
spelling here because the model does not carry one (`doc/text-core.md`), and neither does a
table **nested inside a cell**, whose paragraphs are read as paragraphs of the cell that holds
it. Both are that document's decisions rather than this one's.

`style=` on any of the three is `Block::style`, the block's `text:style-name` kept as a *name*:
`p "code" style="Preformatted Text"`.

## The inline notation

Inside the string. `text/src/projection/inline.rs` is normative for it, and its marker table is
`markdown.rs`'s — `**` means bold in this file format because it already means bold while you
type, and a fourth reading of `**` is exactly what `doc/text-core.md` argues against.

| Element | Spelling | Example |
|---|---|---|
| character data | the characters | `p "words"` |
| `text:span` | one emphasis as markers, anything else as `[text]{…}` | `p "a **bold** word"` |
| `text:s` | interior spaces, kept — KDL does not collapse whitespace and XML does | `p "two  spaces"` |
| `text:tab` | `\t` | `p "name\tvalue"` |
| `text:line-break` | `\n` — visibly different from a new *block*, which is a new node | `p "one\ntwo"` |
| `text:a` | `[text](url)`, or `href=` in the attribute form when the run is formatted too | `p "the [site](https://example.org)"` |
| `text:bookmark` | `{#name}` — an anchor, zero characters wide | `p "{#intro}the introduction"` |
| `draw:frame` | gap: **images**, and the section below is why | |
| `text:note` | `^[text]`, Pandoc's inline note, its text in this same notation; `{endnote=#true}` and `{mark="*"}` after it; see below | `p "cited^[A source.] here"` |

The attribute form spells every property `CharStyle` carries. The switch-shaped ones are `#true` when they hold the value the markers would have produced and a string otherwise, so an
unusual weight is still expressible rather than unreachable:

```
[x]{bold=#true italic=#true underline=#true strike=#true}
[x]{weight=600 slant=oblique underline=dotted}
[x]{family="Liberation Serif" size=14pt color=#ff4136 background=#ffff00}
[x]{super=#true}  [x]{sub=#true}  [x]{position="super 70%"}
[x]{variant=small-caps case=uppercase spacing=0.05cm kerning=#true}
[x]{style=Emphasis href=https://example.org}
```

A **raw** KDL string turns the whole notation off — `p #"a literal ** stays literal"#` — which
is how a paragraph *about* markdown is written (`doc/dsl.md` §3.5). It is the one place in this
project where how a value was *spelled* carries meaning and not only how it reads.

### Footnotes and endnotes

`^[…]` is a footnote where it stands. Inside it, the note's text is written as a paragraph's is,
with three differences:

- **A newline starts the note's next paragraph**, so a line break in one is a backslash and a
  newline (`\\\n` in the KDL string).
- **A `]` is escaped** as well as a `[`, so the note's own bracket is the one that closes it.
- **A paragraph names its style first**, `{style=P5}`, when it is not its class's own
  (`Footnote` or `Endnote`, `doc/odt-format.md` §5c fact 94), and a lone empty paragraph always
  does, since `^[]` is a note with none.

After the bracket, `{endnote=#true}` makes it an endnote and `{mark="*"}` gives it a mark of its
own (`text:label`). A note's **number is not written**: reading counts it, per class in document
order (fact 92), in the default formats, since a projection carries no
`text:notes-configuration`. Loop F compares a note's class, its own mark and its paragraphs'
styles and text, and not the number reading counts — the one loosening notes bring, and the
reason is the configuration this format does not hold.

```
p "Alpha^[First note, with **bold**.\nIts second paragraph.] beta."
p "Gamma^[{style=P9}At the end.]{endnote=#true} delta."
```

## Images — the one named gap

`doc/dsl.md` §3.8 answered this one before it was built: write `image "figures/plot.png"` and
keep the bytes in a **sidecar directory** beside the file, because base64 in a format whose
selling point is that a human reads it is absurd. That answer was correct when it was written
and is not available now, for a reason that arrived after it:

**D4 made the projection a `Form`.** A form is reached through `write_bytes` and `read_bytes` —
**bytes, and no path**. Rule 5 is that every `*_file` has a `*_bytes` twin, and `grind-web` is
that rule's honest test: a browser tab has no filesystem, so it cannot write a sidecar and
cannot read one. A physical form that only works when there is a directory to put things next
to is not a form this project can have.

So the choices are all real ones — a `data:` URI (honest and unreadable, and §3.8 rejected it),
a sidecar (needs a path), or a form that is bytes-only and drops images (this one) — and none of
them is obviously right. Choosing between them is a design question **D2 reopens rather than
answers**, and until it is answered a paragraph's image is dropped and the prose around it is
not. `text/tests/loop_f.rs`'s `images_are_the_one_named_gap` fails the day that changes.

## Generated index entries: the second named gap

A table of contents', list of figures' or other index's `text:index-body` paragraphs are read as
blocks marked `generated` — shown in every view and printed, never written as blocks, since a
save puts the index element back as the file had it. A projection has no index element to put
them back in, so it leaves them out, and loop F compares both sides without them. Converting
such a document to `.grind` drops its indexes' last generated entries — which is what they are:
generated, and Writer's *Update Index* writes them again.

## Fields and comments: the third named gap

A field (`text:date`, `text:page-number`, …) and a comment
(`office:annotation`, and the `office:annotation-end` closing its range) and a tracked change's
marks (`text:change`, `text:change-start`, `text:change-end`) — the last four show nothing — are read as
**kept runs** (`Run::Kept`): the element, verbatim, shown as the text it shows — the field's
cached value — so an edit beside one writes it back rather than refusing the
save. A projection has no notation for an element it does not model, so it spells a kept run as
that text, which is what it said of one before kept runs existed; read back, it is text. Loop F
compares a kept run as the text it shows, on both sides. Converting such a document to `.grind`
keeps every word and number a reader saw and drops the field's live value. A field, a list or a
picture inside a note is dropped with it: the note keeps its paragraphs' text.

## What a projection does not carry, and why that is not a gap

`Document::styles` — the set of style names the file this document was read from *declares* —
has no node here and needs none. It is read and never written, by anything: this build carries
style names and not style definitions (`doc/text-core.md`), so a `.grind` has nothing to declare
and an `.fodt` this build regenerates declares nothing either. The set exists so that
`grind text lint`'s `undeclared-style` rule can ask whether a name points at anything
(`doc/dsl.md` §4.3), and a document read back from its own projection reporting every style as
undeclared is that known loss stated out loud rather than a round-trip failure — loop F compares
blocks, runs and bookmarks, which is what the projection is bijective with.

`Document::page` — the page the document's master page names — and `Document::default_paragraph`
and `Document::paragraph_styles` — the paragraph styles a page is laid out by — and
`Document::font_generics` — what kind of face each declared family is — and `Document::header`
and `Document::footer` — the master page's — and `Document::char_styles` and
`Document::table_looks` — named character styles and each table's look — have no node either, for the
same reason: it is read and never written. The envelope carries `office:master-styles` and the
page layouts out of an `.fodt` byte for byte, a `.grind` has no envelope, and a document read
from one prints on A4 like any document that states no page (`doc/pdf-export.md`). The page
can be set now (`App::set_page`, `grind text page-setup`, `doc/page-model.md`), and a `.grind`
still has no `page` node: what a page setup writes is the master page's layout, which a projection
has no envelope to carry, and a page set on a document saved as a projection is not kept. The node
waits for the day a script or a hand-written `.grind` needs to choose its paper.

## What this document is not

It is not the *design* — `doc/dsl.md` is, and it outranks this file on every question of why.
It is not the scope line either: `doc/text-core.md` is, and this document is checked against it
rather than the other way round. And it is not a place to record what the projection *will*
spell: a row here is a spelling that exists, and a gap is a row with a reason on it.
