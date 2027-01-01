<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Clean-Room ODF Text (ODT) Notes

The `doc/ods-format.md` of the word processor. Same job, same rules, and deliberately much
shorter — because §§1, 8, 8.1 and 10 of that document are marked `[GENERIC]`, are already
extracted into `grind-core`, and apply here **unchanged**. Nothing about packaging, namespace
resolution or the element-context stack is restated below; read it there.

What is here is the part that differs: the `office:text` content model, the style families a
text document uses, and the observations about real files that the schema does not carry.

**The rules this document is written under** (`CONTRIBUTING.md`):

1. Facts come from the OASIS specifications first. Every claim below that is *structural*
   cites `doc/OpenDocument-v1.4-schema.rng` by line number, so it can be re-checked against
   the file in this repository rather than believed.
2. LibreOffice may be **read** and **cited by `file:line`**, never copied. A fact learned that
   way goes here before it reaches code.
3. **A claim with no citation is marked `UNVERIFIED` and may not be implemented.** That marker
   is the whole value of this document — it separates what is known from what is assumed. §5
   is the assumptions; §5a and §5b are what loops A and C have since **measured**, and two of
   §5's questions are struck through because §5b answers them.

Line numbers are for the vendored `OpenDocument-v1.4-schema.rng` at the revision in this
repository.

---

## 1. Container — unchanged, and the one string that differs

`doc/ods-format.md` §1 in full: the package form (`mimetype` first, stored, byte-exact), the
flat form, `META-INF/manifest.xml`, minimality. `grind_core::odf::package` already implements
it and does not care what is inside.

The only difference is the media type:

| | Spreadsheet | Text |
|---|---|---|
| media type | `application/vnd.oasis.opendocument.spreadsheet` | `application/vnd.oasis.opendocument.text` |
| body element | `office:spreadsheet` (rng:7711) | `office:text` (rng:7693) |
| package extension | `.ods` | `.odt` |
| flat extension | `.fods` | `.fodt` |

`grind_core::kind` reads exactly this, from the `mimetype` entry or the flat root's
`office:mimetype`, and both strings are already in `core/src/kind.rs`.

**The `-flat-xml` suffixed media types are not written into files.** `doc/ods-format.md` §1.2
established this for spreadsheets — the suffixed spelling is LibreOffice's internal
type-detection label. The same is assumed for text and is **UNVERIFIED**; confirm against
`filter/source/config/fragments/types/writer_ODT_FlatXML.xcu` before relying on it for
anything but a `.desktop` file's `MimeType=` line, where the suffixed forms *are* correct.

---

## 2. The body content model

`office:text` is `office-text-content-prelude`, `-main`, `-epilogue` (rng:7693-7698). The
prelude and epilogue carry declarations (variables, sequences, user fields) and are outside
the scope line; **`office-text-content-main` is the document** (rng:8352).

It is `zeroOrMore text-content`, and `text-content` is a flat choice of sixteen (rng:16938):

```
text:h · text:p · text:list · text:numbered-paragraph · table:table · text:section
text:soft-page-break · text:table-of-content · text:illustration-index · text:table-index
text:object-index · text:user-index · text:alphabetical-index · text:bibliography
shape · change-marks
```

**That list is the whole decision this phase has to make**, and it is why `doc/text-core.md`
exists rather than being folded in here: this document records what ODF *says*, that one
records what this build *does*. Six of the sixteen are index machinery, one is change
tracking, one is a drawing canvas.

Two structural facts worth stating because they shape the model:

**A text document's body is a flat sequence, not a tree.** Headings do not contain the
paragraphs beneath them — outline structure is implied by `text:outline-level` on each
`text:h` and nothing else. So "move section 3.2" is an operation over a *range* of the flat
sequence, computed from outline levels, rather than a subtree move. That is the single
biggest structural difference from what a person expects a word processor's model to be, and
it is what makes `grind_text::loc`'s `§2.1.3` addressing a derived view rather than a
container path.

**Lists nest through their items, not through themselves.** `text:list` holds
`text:list-item`s (rng:17494); a `text:list-item` holds `text-list-item-content`, which is
where a nested `text:list` appears. So depth is structural and the model has to carry it.

---

## 3. Paragraphs, headings, spans

### 3.1 `text:p` (rng:17950)

```
<rng:element name="text:p">
  <rng:ref name="paragraph-attrs"/>
  <rng:zeroOrMore><rng:ref name="paragraph-content-or-hyperlink"/></rng:zeroOrMore>
</rng:element>
```

`paragraph-attrs` (rng:8373) is `text:style-name` (optional), `text:class-names`,
`text:cond-style-name`, `xml:id` / `text:id`, and in-content metadata. **Only
`text:style-name` is in scope**; the rest are read and preserved by R6's splice, which is the
whole point of R6.

### 3.2 `text:h` (rng:17095)

```
<rng:element name="text:h">
  <rng:ref name="heading-attrs"/>
  <rng:ref name="paragraph-attrs"/>
  <rng:optional><rng:ref name="text-number"/></rng:optional>
  <rng:zeroOrMore><rng:ref name="paragraph-content-or-hyperlink"/></rng:zeroOrMore>
</rng:element>
```

A heading is **a paragraph plus `heading-attrs`** — same content model, same style attribute.
`heading-attrs` (rng:6867) is:

| Attribute | Required | Type |
|---|---|---|
| `text:outline-level` | **yes** | `positiveInteger` |
| `text:restart-numbering` | no | `boolean` |
| `text:start-value` | no | `nonNegativeInteger` |
| `text:is-list-header` | no | `boolean` |

**`text:outline-level` is required and is a `positiveInteger` with no upper bound in the
schema.** The familiar 1–6 limit is a convention, not a constraint. Tolerance therefore means
accepting level 9 and level 400 on the way in; the scope line caps only what this build can
*author* (`doc/text-core.md`).

`text-number` is a rendered copy of the heading's number, for readers that do not compute
numbering. Read and preserved, never authored — authoring one means owning list numbering.

### 3.3 `paragraph-content` (rng:8405)

The inline model, which is a flat choice including bare `<rng:text/>`:

| | Element | Notes |
|---|---|---|
| text | `<rng:text/>` | Character data |
| spaces | `text:s` | Optional `text:c` (`nonNegativeInteger`) — a **run count**, absent meaning one |
| tab | `text:tab` | `text-tab-attr` |
| break | `text:line-break` | `rng:empty` |
| page break | `text:soft-page-break` | A *rendered* artifact of a previous layout |
| span | `text:span` | `text:style-name`, `text:class-names`, then nested `paragraph-content-or-hyperlink` |
| metadata | `text:meta` | And a long tail of fields, bookmarks, notes, references |

Three consequences:

**`text:s` is ODF's run-length encoding of spaces, and it is a correctness trap in the same
family as `table:number-columns-repeated`.** A single leading space is `<text:s/>`;
`<text:s text:c="4"/>` is four. The reader must expand it and the writer must re-encode it,
because XML collapses whitespace and a document that round-trips through naive text loses its
indentation. `Attrs::count` in `grind_core::odf::context` already exists for exactly this
shape of attribute and applies unchanged.

The trap is **wider than spaces**, and §5b is where that was measured rather than guessed:
`text:tab` and `text:line-break` are the same mechanism for the other two whitespace
characters, and a tab or a newline written as itself in character data comes back from
LibreOffice as one space. So the rule is not "re-encode space runs" but *every* piece of
significant whitespace is an element — three elements, one reader expansion, one writer
re-encoding.

**`text:span` nests.** Its content is `paragraph-content-or-hyperlink`, so a span inside a
span inside a hyperlink is legal and appears in real files. A model of flat runs must
therefore *flatten on read* — composing the style stack down each branch — or carry the tree.
Flattening is lossy for the style names but not for the rendering, and which one this build
does is a `doc/text-core.md` decision, not a schema one.

**`text:a` (rng:16453) is inline and contains `paragraph-content`** — note: *not*
`paragraph-content-or-hyperlink`, so a hyperlink cannot nest inside a hyperlink. Its
attributes are `text-a-attlist` (rng:16463), where `xlink:href` carries the target.

### 3.4 `text:bookmark` (rng:16801)

```
<rng:element name="text:bookmark">
  <rng:ref name="text-bookmark-attlist"/>
  <rng:empty/>
</rng:element>
```

`text:name` is required (`string`), `xml:id` optional. Empty element, positioned inline.
`text:bookmark-start` / `-end` are the range form.

**This is the named-range analogue**, and the reason `grind_text::loc` can offer `#intro` as
an address that survives editing: the anchor moves with the text because it *is* in the text.
Nothing has to be kept in step, which is the same argument `sheet/src/filter.rs` makes for not
storing which rows a filter hides.

---

## 4. Styles

The families differ; the properties do not. `grind_core::style` already holds the pieces —
`fo:` values kept verbatim, ODF lengths, three-part borders — because they are the same
XSL-FO vocabulary a cell style is made of. That was the S1 bet and this section is where it
pays.

| Family | `style:family` | Property element | Used by |
|---|---|---|---|
| paragraph | `paragraph` | `style:paragraph-properties` | `text:p`, `text:h` |
| text | `text` | `style:text-properties` | `text:span` |
| list | — | `text:list-style` | `text:list` |
| page layout | — | `style:page-layout-properties` | `style:master-page` |

`style:text-properties` is **the same element a cell style uses** for weight, style, size,
colour and background — so `grind_sheet::style::CellStyle`'s fields and a text span's are the
same `fo:` attributes on the same element, reached from a different family. This is the one
place the suite genuinely shares code rather than merely shape.

`style:paragraph-properties` adds what a cell has no use for: `fo:margin-left/right/top/bottom`,
`fo:text-indent`, `fo:line-height`, `fo:break-before` / `-after`, `fo:keep-together`.

**`style:parent-style-name` matters far more here than it does for spreadsheets.** A cell
style not following its parent loses a number format (`doc/not-doing.md` §3 records that
limit). A *paragraph* style not following its parent loses most of its formatting, because
text documents are built on a named-style hierarchy — `Text_20_body` inheriting from
`Standard` is the ordinary case, not an edge one. Whatever the reader does about it has to be
decided before S4 rather than discovered at S8.

**Decided:** a parent is *read and kept, never resolved*. An automatic text style's
`style:parent-style-name` becomes the run's style name, so the hierarchy is preserved as a
reference and not flattened into properties. The reader resolves an automatic style's own
`style:text-properties` into direct formatting and nothing else — see `doc/text-core.md`'s
Styles section for the line between a generated name and a document's own.

---

## 5. What LibreOffice actually does — UNVERIFIED

**Nothing in this section has been checked** except where a row is struck through, which means
§5b answers it. It is the list of questions a text reader will run into, written down so the
answers land here with citations rather than in code as folklore. `doc/ods-format.md` §§5.4, 6
and 9 are what this section should look like once it has been done, and until then **no
unanswered item below may be implemented**.

| Question | Why it matters | How to settle it |
|---|---|---|
| Do ODT table cells use OpenFormula in `table:formula`, or a vendor dialect? | Decides whether `grind-text` can reuse the whole formula engine or must treat a table formula as opaque text | Write a Writer table with a sum, save `.fodt`, read the attribute. Cite the filter that produced it |
| ~~Which `text:` elements does Writer write for a plain document?~~ | The gap between "the schema permits" and "real files contain" is where §5.4's spreadsheet equivalent lives | **Partly answered — §5b** |
| Does Writer re-quantise paragraph measurements the way it re-quantises border widths? | Loop C compares round-tripped values; a re-quantised `fo:text-indent` needs the same numeric comparison borders got | Round-trip a document with known indents through `soffice --convert-to` |
| ~~How is `fo:font-family` handled?~~ | `doc/ods-format.md` §5.4 measured that LO rewrites it into an `office:font-face-decls` reference. Fonts matter *far* more in a text document than in a spreadsheet | **Answered — §5b** |
| ~~What does Writer do with a `text:s` run of one?~~ | Decides whether the writer's re-encoding round-trips byte-identically or merely semantically | **Answered — §5b** |
| Is `text:soft-page-break` preserved, dropped, or recomputed on save? | It is a layout artifact in a content file; if LO recomputes it, loop C has to ignore it | Round-trip and diff |

---

## 5a. What loop A measured — VERIFIED

The first section of this document that is not a claim. Loop A (`text/tests/corpus_read.rs`)
was pointed at LibreOffice's Writer corpus, `sw/qa`, and read everything in it.

```
1763 documents, 1755 read, 4 password-protected, 4 not documents at all, 0 failed
```

**Tolerance held by construction, with no file special-cased.** That is §8's claim and this is
the first evidence for it in a second document type: 1,755 real Writer documents — two decades
of regression fixtures in `sw/qa/extras/` — loaded through a reader that models ten elements.

The four that are not documents are named in the test with the reason for each, and **each was
confirmed by a parser that is not ours** before being written down, because "our reader rejects
it" is not evidence that a file is bad:

| File | Independent verdict |
|---|---|
| `forcepoint-dtor-1.odt` | `zipfile`: bad CRC-32 for `content.xml`. LibreOffice files it under `sw/qa/core/data/odt/**fail**/` |
| `CVE-2012-4233-1.odt` | Not a zip and not XML — 9021 bytes of binary noise, a fuzzed crash reproducer |
| `forcepoint108.fodt` | `xml.etree`: mismatched tag at line 66 |
| `threadedException.fodt` | `xml.etree`: unbound namespace prefix at line 403 |

Refusing these is correct and is not a tolerance failure. §8's tolerance is about
*unrecognised* content; `Error::Xml` is the separate **structural** case (§8.2), and a
container that will not decompress is `Error::Package`.

**A finding worth keeping.** The first of those four came back as `Error::Io` — "the filesystem
failed" — because `zip` reports a bad CRC-32 as an `io::Error` and `content_xml` let it convert.
It is now `Error::Package`, which is what a caller needs in order to tell "I could not read the
file" from "the file is damaged". Loop A found that within a minute of first running, over a
document type it was not even testing: `content_xml` is shared, so the spreadsheet had the same
wrong answer.

**`sw/qa/core/data/odt/` has `pass/`, `fail/` and `indeterminate/` subdirectories** — a
convention worth knowing before reading any result from that corpus, since a file under `fail/`
is one LibreOffice's own harness expects *not* to import.

---

## 5b. What loop C measured — VERIFIED

The second measured section, and the one that checks the **writer**. Loop C
(`text/tests/roundtrip.rs`) writes a document, has LibreOffice convert it, reads the result
back, and asserts it is the same document — then does it the other way round, starting from a
Writer-authored file out of `sw/qa`.

```
loop C (text, out):  14 documents (7 cases x 2 physical forms), 0 differences
loop C (text, back): 20 documents, 5095 blocks,                 0 differences
```

Measured against LibreOffice 26.2.5.2. First measured against a full install of that version
rather than the pinned image, which had no Writer in it; re-measured against the pin once it was
rebuilt, with the same figures. See "the oracle" at the end of this section.

### The bug it found in the first run

**A tab or a newline inside a run's text was written as itself, and came back as a space.**
The model has had `Run::Tab` and `Run::Break` since S4, so *structured* tabs were fine — but a
paragraph whose text merely *contained* `\t`, which is what `grind text set` produces, wrote the
character literally. XML character data is whitespace, and an ODF consumer collapses a run of it
to one space, so the user's tab was silently gone.

This is §3.3's trap, and the point is that the reasoning behind `text:s` had been done and then
*not carried across the other two characters it applies to* — which is exactly the kind of gap
that survives a self-consistent round trip, because our own reader was collapsing nothing (it
follows §5c fact 97 since).
`odf::write::characters` re-encodes all three now.

`\r` and `\r\n` are both written as one `text:line-break` and therefore read back as `\n`. That
is not a choice: XML line-ending normalisation (XML 1.0 §2.11) hands a parser's caller `\n` for
either, so writing anything else would only be a lie about what a reader will see.

### A Writer document cannot be empty

The degenerate document — an `office:text` with nothing in it — comes back holding **one empty
paragraph**. Writer's model has no body without a paragraph in it.

Loop C allows for exactly that and nothing more, and
`a_document_with_no_blocks_comes_back_holding_one` pins the fact, so the allowance goes red if
LibreOffice ever stops doing it. An allowance that nothing checks is indistinguishable from a
bug.

**This suite now says the same thing about a *new* document, and it did not always.**
`grind_text::Document::default()` — what `grind text new` writes and what every shell offers as
an empty document — used to have **zero** blocks, and that made it a document nobody could type
into: a caret lives *in* a block (`loc.rs`), so `p1` named nothing and the first keystroke failed
with *no block p1*. The oracle had been giving the answer since this section was written. A new
document is one empty paragraph now, and `Document::empty()` is the separate constructor the
readers use, since a document read from a file has exactly the blocks the file has — including
none, which is still the case this section is about and still what the test above writes.

### What Writer does with a table — VERIFIED

Measured against LibreOffice 26.2.6.1 by writing a minimal flat ODT with a table in it,
converting it with `soffice --headless --convert-to fodt`, and reading what came out. Six facts,
and every one of them is load-bearing for `text/src/odf/read.rs` or its writer:

| What was written | What came back |
|---|---|
| `table:name="Prices"` | **`table:name="Prices"`**, verbatim, plus a generated `table:style-name="Prices"` |
| `<table:table-column table:number-columns-repeated="3"/>` | the same, with a `table:style-name` added |
| `<table:table-cell><text:p>Item</text:p></table:table-cell>` | the same, plus `office:value-type="string"` |
| `<table:table-cell/>` — an **empty** cell | `<table:table-cell office:value-type="string"><text:p/></table:table-cell>` — **a paragraph materialised in it** |
| `table:number-columns-spanned="2"` with a `table:covered-table-cell` beside it | both, verbatim. `table:number-rows-spanned="1"` was dropped, being the default |
| a `table:table` at the very **end** of the body | the table, and **an empty `text:p` after it** |
| a `table:table` inside a `table:table-cell` | the same, nested, unchanged |
| `<text:h text:outline-level="2">` inside a cell | the same, with `text:style-name="Heading_20_2"` |

Two of those are the reason this build reads a table the way it does. **The empty cell** is why
`TableCell::end` materialises a paragraph: a model that left the cell blockless would gain a
block on its first round trip and loop C would fail for a difference that is not one — so both
sides normalise, and reading stays idempotent. **The trailing paragraph** is why
`allowing_libreoffices_paragraph` has a second arm: a Writer document cannot *end* with a table,
because there would be nowhere to put the cursor. `a_document_ending_with_a_table_comes_back_with_a_paragraph_after_it`
pins it, exactly as its sibling pins the empty document.

The name surviving verbatim is what makes the model's fold safe at all: a table *is* the maximal
run of consecutive blocks naming it (`text/src/model.rs`), so a converter that renamed tables
would split every one of them in half on the way back.

### What happens to a `text:style-name`

Six cases, measured together because only the contrast makes the rule legible:

| What the document says | Comes back as | |
|---|---|---|
| A name LibreOffice itself defines (`Quotations`) | `Quotations` | kept |
| `office:styles`, with a property | `NamedWith` | kept |
| `office:styles`, with no properties at all | `NamedBare` | kept |
| `office:automatic-styles`, with a property | **`P1`** | formatting kept, *name* renumbered |
| `office:automatic-styles`, with no properties | `Standard` | dropped |
| Declared nowhere | `Standard` | dropped |

So the rule is not "LibreOffice mangles style names". It is ODF's own distinction applied
exactly: a **named** style is an identity and keeps its name; an **automatic** style is
anonymous direct formatting by definition, so its name is not identity and LibreOffice
renumbers it into its own sequence; a name that resolves to nothing is not formatting at all and
goes.

**The last row is this build's gap**, and it is loop C's one documented loosening for text —
the comparison checks structure and text but not style names. The writer is minimal by intent
(R3) and emits no `office:styles`, and the model carries a **named** style's name but never its
properties (`doc/text-core.md`), so a **regenerated** document refers to styles that are not
there: `grind text style p1 --style Mine` on a document this build authored means nothing to
LibreOffice. R6 keeps that off the common path — a document *read from a file* splices, so its
own `office:styles` is still in the bytes and its names still resolve — but a document authored
from nothing carries no formatting out.

**The fourth row is what this build now uses**, and it is the reason a formatting UI is
possible at all. An automatic style is anonymous by ODF's own definition, so nothing is lost
when its generated name changes — the *properties* are the fact. That is exactly what the reader
does with one (resolve it onto the run, forget the name) and what the writer does in reverse
(pool the properties, hand out a fresh `T1`, `T2`, …), which is why `grind text format p1+0:p1+4
--bold` survives a regenerate where `--style Mine` does not.

### Three of §5's questions, answered

**A `text:s` run of one round-trips byte-identically.** `<text:s/>` comes back `<text:s/>` and
`<text:s text:c="2"/>` comes back `<text:s text:c="2"/>`, so the convention this writer follows
— keep the first space of a run literal, encode the rest — is LibreOffice's own and the
re-encoding is not merely semantic.

**What Writer writes for a plain document**, beyond what it was given: a `text:sequence-decls`
block of five `text:sequence-decl`s, a `text:style-name` on *every* paragraph and heading
(`Standard`, `Heading_20_1`, `P1`, …), a `text:style-name` on every `text:list`, an
`office:automatic-styles` holding a `style:page-layout`, and an `office:master-styles`. On a
`text:a` it also adds `xlink:type="simple"`, `text:style-name="Internet_20_link"` and
`text:visited-style-name`. All of it is inert to our reader — §8's default-ignore — which is why
the round trip is clean despite the file coming back several times the size it went in.

**`fo:font-family` comes back as a `style:font-name` reference, and a bare family comes back
quoted.** Two separate rewrites, measured together on a document written with
`fo:font-family="Cambria"`:

```xml
<!-- what we wrote -->
<style:style style:name="T1" style:family="text">
 <style:text-properties fo:font-family="Cambria"/></style:style>

<!-- what came back -->
<style:font-face style:name="Cambria" svg:font-family="Cambria"/>
<style:style style:name="T1" style:family="text">
 <style:text-properties style:font-name="Cambria"/></style:style>
```

The same rewrite `doc/ods-format.md` §5.4 measured for cells, and the reason the *spreadsheet*
carries no font at all. A text document has to draw text, so the reader resolves the
indirection instead of declining it: `style:font-name` is looked up in `office:font-face-decls`
and the model holds the family. The family's **quoting** is the second half — a name containing
a space comes back `'Liberation Serif'`, because `fo:font-family` is an XSL-FO font *list* and
the quotes are the list's syntax rather than part of the name. So the reader strips them and the
writer puts them back, the same decode/re-encode trade `text:s` gets, and a comma-separated list
is left exactly as written.

**A character style covering a whole paragraph is hoisted onto the paragraph.** Given two
paragraphs both set in Cambria — the first with one span over all of it, the second with a plain
word between two Cambria ones — LibreOffice returns the first with **no `text:span` at all** and
a `style:family="paragraph"` automatic style carrying `style:font-name="Cambria"`, and returns
the second's spans untouched. Nothing is lost from the *document*; the formatting moved to a
place this build reads only a name from (`doc/text-core.md` gates the paragraph family). It is
the single largest source of apparent formatting loss over the corpus, because most real
paragraphs are uniform. Pinned by
`a_character_style_over_a_whole_paragraph_is_hoisted_into_it`.

### What loop C compares, and what it does not

The comparison is **structure, text and direct character formatting**: block count, each block's
kind (paragraph, heading with its level, list item with its depth), each block's plain text, the
set of bookmark names, and — in the **out** direction — the `CharStyle` of every character.
Per character rather than per run, because a run is a serialisation detail and LibreOffice is
free to split or merge spans; what must survive is *which characters are bold*.

Style **names** are not compared in either direction: see the style rule above. Formatting is
not compared in the **back** direction either, and that is the hoist immediately above rather
than a second loosening — a regenerated document has lost its `office:styles`, so LibreOffice
reorganises what is left and most paragraphs hoist. When the writer learns to declare styles and
the reader to read paragraph properties, both exclusions go and the comparison is total.

### An inserted image is a frame inside a frame — VERIFIED

Not from the corpus — from a `.fodt` LibreOffice 26.2.5.2 wrote for a single pasted picture,
one heading and nothing else. Insert Image produces:

```xml
<text:p text:style-name="P1">
 <draw:frame draw:name="Frame1" text:anchor-type="char" svg:width="13.229cm">
  <draw:text-box fo:min-height="13.229cm">
   <text:p text:style-name="Figure">
    <draw:frame draw:name="Image1" text:anchor-type="paragraph"
                svg:width="13.229cm" svg:height="13.229cm"
                style:rel-width="100%" style:rel-height="scale">
     <draw:image draw:mime-type="image/jpeg"><office:binary-data>…</office:binary-data></draw:image>
    </draw:frame>
   </text:p>
  </draw:text-box>
 </draw:frame>
</text:p>
```

An **outer** `draw:frame` (rng:5089) anchored `char` — the resizable object a person sees and
drags — wrapping a `draw:text-box` (rng:5939, itself just a `text:p` sequence, empty here) that
holds a **second, inner** frame anchored `paragraph`, which is the one actually holding the
`draw:image`. The outer frame carries a width and no height; the inner carries both. Nothing
here is undocumented by the schema — `draw-frame`'s content is `zeroOrMore` over a choice that
includes both `draw-text-box` and `draw-image` (so a bare `draw:frame` holding `draw:image`
directly, with no text-box, is equally valid) — but which shape a real Insert Image menu item
produces is not, and it is this one, not the simpler one.

`grind_text`'s reader (`text/src/odf/read.rs`) tunnels through the text-box looking for a
nested frame, taking the outer frame's `svg:width`/`svg:height` and falling back to the inner
frame's for whichever the outer did not say — reading the fixture above back gives one
`Run::Image` sized `13.229cm × 13.229cm`, matching what Writer actually draws. The writer never
reproduces the nesting: R3 (minimal boilerplate) says the flat shape — one `draw:frame`, no
text-box — and the schema above says that shape is equally valid ODF, so a document with an
image this build *edited* comes back simpler than one LibreOffice would have written, and loads
back into LibreOffice unchanged; see `text/tests/image.rs`. An *unedited* image keeps the exact
bytes above, nested frame and all, through R6.

**The `draw:text-box`'s own paragraph is not always empty.** A picture inserted with a caption —
*Insert → Caption* rather than the bare *Insert → Image* above — puts the frame *and* a caption
into the same paragraph the text-box wraps around the inner frame:

```xml
<text:p text:style-name="Figure">
 <draw:frame draw:name="Image1" …>…</draw:frame>Figure
 <text:sequence text:ref-name="refFigure0" text:name="Figure"
                text:formula="ooow:Figure+1" style:num-format="1">1</text:sequence>:
 a photograph.
</text:p>
```

measured from a real `Earthrise.fodt`/`Earthrise.odt` pair (a NASA photograph, public domain,
captioned by hand — not from the corpus). `text:sequence` (rng:8655) is a field: `<rng:text/>`
is its own computed display value, "1" here, standing for a figure number LibreOffice
maintains. Fields are out of scope (`doc/text-core.md`), but the plain text around this one is
not, and dropping the whole paragraph silently — an earlier build of this reader did — loses a
caption a person wrote on purpose. `TextBoxSearch` (`text/src/odf/read.rs`) reads the caption
paragraph's own text nodes, including a `text:sequence`'s, and the outermost frame's `end`
appends it as a second `Run::Text`, right after the `Run::Image` — after, never before,
regardless of the order its pieces arrived while the text-box was still open.

**The image itself may be a reference rather than bytes.** `draw:image`'s content is a *choice*
(rng:5382): `common-draw-data-attlist` (rng:1621, `xlink:href` into the package's own files —
what `Earthrise.odt`, the package form of the same document, actually has: `xlink:href=
"Pictures/10000000000001F4000001F4E8BF0916.jpg"`) or `office-binary-data` (rng:5383, inline
base64 — the flat form's only option, and what a package *may* choose too). Both are read: an
`xlink:href` is resolved eagerly, against the archive `odf::read` was handed
(`grind_core::odf::package::part`, a generic zip-entry fetch alongside `content_xml` and
`styles_xml`), the moment `draw:image`'s own attributes are seen — before `Frame::start_child`
returns, so there is no child element to wait for. Losing the picture rather than the document
if the path is not actually in the zip, the same "keep the document, drop the one thing that
did not resolve" rule `styles_xml` already followed.

### An embedded formula in the flat form is bare MathML — VERIFIED

Measured on `sw/qa/core/exportdata/ooxml/pass/tdf89191-1.odt`, converted to `.fodt` by
LibreOffice 26.8: the package's `Object 1/` holds a `content.xml` whose root is MathML's
`<math>`, not `office:document-content`, plus a `settings.xml` (the formula's base font
height and the rest) and `Configurations2/`. The flat file writes the `draw:object` with that
`<math>` element as its only child — rng:5306's `math:math` choice, not an `office:document`
— and the object's settings appear nowhere in it. `grind_core::odf::forms` moves a formula
into the flat form the same way, and so lets those settings go: there is no place in that
shape to put them.

### The oracle: the pin had no Writer in it, and now does

**`ci/libreoffice-image` could not serve `grind-text`.** The image these figures were first
measured against held `calc.xcd` and no `writer.xcd` in its `share/registry/`, so that build
imported a `.fodt` *as a spreadsheet* and had no `fodt` export filter to convert one back with.
The figures therefore came from a full LibreOffice 26.2.5.2 — the same version as the pin, but
not the same install.

Rather than hard-code a skip or drop the pin, `oracle_ready` in `text/tests/roundtrip.rs`
**probes the capability by doing it**: convert a one-paragraph document, and see whether output
appears. Against a Calc-only `soffice` the four soffice-backed tests skipped with a notice;
against a full one they ran.

The image has since been rebuilt with Writer in it
(`sha256:adb88646…`), and loop C for text **began gating CI's `oracle` and `corpus` jobs
without a line of any file changing** — which is the whole argument for detecting a capability
over hard-coding a skip. Every figure in this section now comes from the pin itself, and
`FLOOR` in `sheet/tests/loop_e.rs` was re-read against the new image as the upgrade procedure
demands: 913, unchanged, so the rebuild added Writer and moved nothing else. The probe stays,
because a developer with `libreoffice-calc` and no `libreoffice-writer` is a normal thing to be.

A second, unrelated finding on the way there: the shim that runs the pinned image
(`scripts/soffice-docker/soffice`) could not write to its own bind mount on an SELinux-enforcing
host, so `soffice` could not create its `UserInstallation` profile and **every** loop C and
loop E test failed on Fedora and RHEL for a reason unconnected to the code. Fixed with
`--security-opt label=disable`, which is scoped to the container; the alternative, `:z`,
relabels the host's whole temp directory as a side effect of running a test.

---

## 5c. Pages — what Writer does — MEASURED (2026-10-04)

`doc/pdf-export.md`. Each fact below was measured by converting a document written for the
purpose to PDF and reading the PDF back (`pdfinfo`, `pdftotext -bbox`), never by reading
LibreOffice's source. Two builds were used, and which one is named per fact, because the pinned
oracle turned out to be unable to answer the font questions (fact 4).

1. **A document that states no page gets the locale's paper, with 2 cm margins.** A flat
   document with no `style:page-layout` and no master page prints on **A4** under the pinned
   image (26.2.5.2, and 26.8.3.1 on 2026-12-24, whose locale is POSIX) and on **US Letter** under a desktop build
   (26.8.1.1, en-US); both use `0.7874in` margins all round, and both write that page into the
   document on save (`fo:page-width="8.2681in"` / `"8.5in"`). This build always uses A4
   (`doc/pdf-export.md`, decision 7), so for a document stating no page **it agrees with the
   pinned oracle and differs from a US desktop by design**. Every document Writer itself saved
   states its page, so the difference only reaches documents another producer wrote.
2. **One line of Liberation Serif at 12 pt is 13.8 pt**, line top to line top, with the first
   line's top at the page's top margin (26.8.1.1, Liberation 2.1.5, single spacing, no paragraph
   spacing). That is the face's ascent plus descent plus line gap, scaled: (1825 + 443 + 87) /
   2048 × 12 = 13.799 — the rule `grind_print::metrics` already uses. A 2 cm-margined A4 page
   holds 52 such lines and a Letter page 49. Only Liberation Serif was measured; whether Writer
   takes `hhea` or `OS/2` metrics for a face where they differ is **not** settled here.
3. **With `fo:widows` and `fo:orphans` stated nowhere, no widow or orphan control is applied.**
   A 53-line paragraph on a page holding 52 leaves **one** line on the next page (26.8.1.1); with
   `fo:widows="2" fo:orphans="2"` on its paragraph style it leaves two (51 + 2), and with both
   `"0"` it behaves as with neither. A document Writer creates states `2` and `2` on its
   **default paragraph style** (`style:default-style style:family="paragraph"`) —
   `text/tests/data/edited-default-paragraph-style.fodt` does — which is where a reader that does
   not yet resolve named paragraph styles finds them.
5. **Paragraph spacing adds; it does not collapse.** A paragraph with `fo:margin-bottom="1cm"`
   followed by one with `fo:margin-top="0.5cm"` puts 42.52 pt between the first's line and the
   second's beyond the line itself — 28.35 + 14.17, not the larger of the two (26.8.1.1). A
   screen's habit of collapsing adjacent margins is not Writer's.
6. **The first paragraph's space above is applied at the top of the first page** (its line
   starts 28.35 pt below the top margin for a 1 cm `fo:margin-top`), and **a paragraph that
   starts a later page drops its space above**: its line sits on the top margin (26.8.1.1).
8. **Alignment** (26.8.1.1): `fo:text-align="justify"` stretches every line of a paragraph from
   margin to margin **except the paragraph's last**, which stays at the start — and a line that
   ends in a `text:line-break` **is** stretched (two words on it went one to each margin).
   `center` centres a line between the margins and `end` puts it against the right one.
9. **Headers and footers** (26.8.1.1): a master page's `style:header` is set from the page's
   **top margin** down, and the body starts below it by the header's own height (its content's,
   or `fo:min-height` less the spacing when that is more — fact 47) plus its `fo:margin-bottom` from
   `style:header-style/style:header-footer-properties`; a `style:footer` ends at the **bottom
   margin**, and the body ends above it by its height plus its `fo:margin-top`. With 2 cm
   margins, one 12 pt line in each and 0.5 cm spacing, an A4 page holds 48 body lines where it
   held 52. Their paragraphs take their own paragraph styles (a centred footer is centred), and
   `text:page-number` is the page it is printed on and `text:page-count` the document's pages
   (`pg 1 of 3`, `pg 2 of 3`). The text written inside either field is only its cached value.
   Both are written in the page's `style:num-format` (`iii`) unless the field states its own
   (`MEASURED` 2026-12-22, 26.8). Where page numbers restart, Writer still counts the whole
   document, the blank pages it leaves out of a PDF included (three letters each starting at 1
   say `No 1 of 5`); grind counts the numbering run, so that each letter says `1 of 1`.
10. **Line height** (26.8.1.1, Liberation Serif 12 pt, natural line 13.8 pt). A proportional
   `fo:line-height="200%"` makes every line 27.6 pt — the natural line times the share — with
   **all** the extra *below* the text: the first line's glyphs sit exactly where a single-spaced
   line's would, and the paragraph's last line keeps its full height. A fixed length makes every
   line exactly that tall (0.6 cm, 1 cm and 2 cm give pitches of 17.01, 28.35 and 56.69 pt);
   where its baseline sits inside it is **only approximately** known: the extra over the natural
   height splits above and below the baseline close to the face's ascent : descent (1825 : 443),
   which predicts the baseline 0.2–0.4 pt lower than measured. Measured: 13.09, 22.14 and
   44.84 pt below the line's top for the three lengths.
11. **A first-line indent** (`fo:text-indent="2cm"`) starts only the paragraph's first line
   56.69 pt in; the line breaks shorter by as much and the rest start at the margin (26.8.1.1).
12. **An unstyled hyperlink** — a `text:a` naming no character style — is drawn navy and
   underlined (26.8.1.1, observed in its rendering of a generated sample: the colour of
   Writer's own *Internet Link* style, which it applies to a link nothing else styles). A
   `text:a` naming a style that states nothing is drawn as the paragraph's text, black and not
   underlined (26.8.3.1, 2026-12-11, the two side by side). The printer goes by the run's named
   style, so an unstyled link around a span with a named style is drawn plain, where Writer
   draws it navy.
13. **Tabs** — `MEASURED` (2026-10-06, 26.8.1.1, a generated sample converted to PDF and read
   back with `pdftotext -bbox`). A tab goes to the first of the paragraph's own `style:tab-stop`s
   past the text before it — `Name:` and its tab reach a 5 cm stop, not the 1.25 cm default
   before it — and past the last of them to the next whole `style:tab-stop-distance` (on the
   default paragraph style). Both are measured **from the paragraph's left margin**: with
   `fo:margin-left="2cm"` the first default stop is at 3.25 cm from the page's text edge. A
   `style:type="right"` stop at 17 cm ends the text after the tab at 17 cm. A tab with no stop
   left on its line costs nothing there and the text after it starts the next line. A child
   style's `style:tab-stops` is taken as the whole set (rng:13896's element is one list).
15. **List labels** — `MEASURED` (2026-10-06, 26.8.1.1, a generated list converted to PDF). An
   item's label is its level's `style:num-prefix`, then the numbers of the last
   `text:display-levels` levels — each in **its own** level's `style:num-format`, joined by `.` —
   then its level's `style:num-suffix`: `1.a)` for a second level of `a` and `)` showing two
   levels under a first of `1` and `.`. `1`, `a`, `A`, `i`, `I` are arabic, letters and roman. A
   `text:list-header` neither shows a label nor counts; an item's second paragraph shows none.
   Every top-level `text:list` numbers from the start again, even with the same style right
   after the last; `text:continue-numbering="true"` continues it. `text:start-value` on an item
   sets that item's number (the next counts on from it) and on a level that level's first. An
   item at level two under a level-one item holding no paragraph still shows `1.a)`. A
   `text:list-level-style-bullet` shows its `text:bullet-char`. A list naming no style, at any
   depth, shows **no mark** at all.
16. **A table of contents** — `MEASURED` (2026-10-06, 26.8.1.1, `sw/qa/extras/uiwriter/data/
   DUMMY1.odt` converted to PDF). Its entries' right-aligned stop (`Contents 1`'s
   `style:tab-stop` with `style:leader-style="dotted" style:leader-text="."`) fills the gap
   between the heading's text and its page number with dots. Each entry is a `text:a` styled
   `Index Link`, a character style declaring nothing, and is drawn in the paragraph's own black
   with no underline — not fact 12's navy.
   How many (2026-12-22, 26.8, five words and four leaders at a left and a right stop): as many
   as fit in the gap, starting where the text before ends and spread evenly to where the text
   after starts — 54 dots of 3 pt in a 164.75 pt gap, the pitch 3.04 pt. Of an underscore there
   is one more than fits, 28 of 6 pt in the same gap, so the line has no break.
17. **A first page of its own** — `MEASURED` (2026-10-06, 26.8.1.1). A document whose first
   paragraph's style names `style:master-page-name="First_20_Page"`, a master page with no
   header whose `style:next-style-name` is `Standard`, prints page 1 with no header and its text
   from the top margin, and every later page with `Standard`'s header. (`fdo114306_2.odt` is the
   same shape with a Russian first-page master.)
18. **A table's borders and the room they take** — `MEASURED` (2026-10-09, 26.8.1.1, generated
   two-column tables with 0.1 cm padding and 0.5, 6 and 12 pt borders, converted to PDF and read
   back with `pdftotext -bbox` and a 720 dpi raster). **Down the page a border takes room**: a
   row is its top border, its padding, its content and its padding, and the table's last row
   adds its bottom border — a one-line row under 6 pt borders is 13.8 + 6 + 2 × 2.835 pt. Between
   two rows there is **one** band, as thick as the thicker of the upper row's bottom border and
   the lower row's top (6 pt over 1 pt gives 6). **Across the page it takes none**: text starts a
   column's edge plus its padding, the same under a 0.5 pt border as under a 12 pt one, and a
   vertical border is centred on the column's edge. The next paragraph starts at the table's
   bottom edge, with nothing added. A cell's paragraphs keep their own margins, inside its
   padding: `fo:margin-top` above the first, both between two, `fo:margin-bottom` below the
   last. A **`double`** border is as thick as its three `style:border-line-width`s together (a
   `2.6pt double` with `0.002cm 0.088cm 0.002cm` takes 0.092 cm), and its lines lie in that band
   in an order that depends on the side: with `0.05cm 0.05cm 0.1cm`, the 0.1 cm line is
   outermost across the top and the bottom, and the 0.05 cm one down the left and the right.
19. **A paragraph's trailing spaces count when it is aligned** — `MEASURED` (2026-10-09,
   26.8.1.1, Liberation Serif 12 pt, whose space is 3 pt). A centred `X ` starts 1.5 pt left of a
   centred `X`, and with three spaces 4.5 pt; a right-aligned `X ` ends 3 pt short of the margin,
   and with three spaces 9 pt. `rhbz739252-3.odt`'s table headings (`Directory or File `) are
   that case. A line ended by a `text:line-break` counts them as well (2026-12-22: three spaces
   before one put a centred line 4.5 pt further left); a space a line *breaks* at hangs (fact 14).
20. **Numbered headings** — `MEASURED` (2026-10-09, 26.8.1.1, a generated document whose
   `text:outline-style` numbers five levels, read back with `pdftotext -bbox`). Every `text:h`
   is numbered by the document's outline style at its `text:outline-level`, counted through
   the whole document as fact 15 counts a list: `2` after `1`, `2.1` after it, and a level a
   heading skips counts as `1` (`(3.1.A)` for a level-3 heading straight under `3`). A level
   whose `style:num-format` is empty shows nothing, and then no tab or space follows either —
   its text starts where the label would have. `text:is-list-header="true"` on a heading
   neither shows a number nor counts one, and its text starts at its level's `fo:margin-left`.
   Where the label and text go is the level's `style:list-level-label-alignment`, **not** the
   heading's paragraph style: a style stating `fo:margin-left="2cm" fo:text-indent="0cm"` was
   set exactly as the level said. The label starts at `fo:margin-left` plus `fo:text-indent`
   (1 cm and −1 cm put it on the page margin), wrapped lines start at `fo:margin-left`, and the
   first line's text starts — for `text:label-followed-by="listtab"` — at
   `text:list-tab-stop-position`, measured from the page's text edge; a label that runs past
   that stop sends the text to the next `style:tab-stop-distance` stop counted from
   `fo:margin-left` (a 27 pt label with the stop at 0.3 cm and the margin at 0.3 cm put the
   text at 1.55 cm). `space` puts one space of the heading's face after the label and
   `nothing` none. The label is set in the heading's own face.
21. **`loext:num-list-format`** — `MEASURED` (2026-10-09, 26.8.1.1). LibreOffice writes this
   attribute beside ODF's on every numbered list level and outline level — `%1%.%2%.` on a
   level whose ODF spelling is `style:num-suffix="."` with no `text:display-levels`, which
   alone would show `A.` — and Writer shows **the template**: each `%N%` replaced by level N's
   number in level N's own `style:num-format`, every other character kept, and the level's
   prefix, suffix and `text:display-levels` ignored. Measured: `%1%.%2%.` → `I.A.`;
   `[%1%-%3%] x` (prefix `Q`, suffix `Z`, display 3) → `[I-1] x`; `%4%%4%` → `aa`; a template
   with no `%N%` (`no number`) → itself; `%6%.` on a level with an empty format → `.`;
   `%5%/%7%` → `1/i`. A `text:list-style` level's template is honoured the same way (`%1%)` →
   `a)`, `%1%-%2%` → `a-1`). `sw/qa/extras/odfexport/data/tdf144578.odt`'s headings
   (`II.A.`, `III.A.1.`) are the case in the corpus.
22. **A list item's place** — `MEASURED` (2026-10-09, 26.8.1.1). A list level's
   `style:list-level-label-alignment` places its items exactly as fact 20 places a heading: a
   level with `fo:margin-left="1.27cm" fo:text-indent="-0.635cm"` and its tab at 1.27 cm puts
   the label at 0.635 cm, the text at 1.27 cm and every wrapped line at 1.27 cm; the level
   below, a bullet, at 1.27 cm and 1.905 cm. An item's second paragraph shows no label and
   starts at the level's `fo:margin-left`. A **named** paragraph style's `fo:margin-left`
   (4 cm) is ignored, as for a heading — but an **automatic** paragraph style's own
   `fo:margin-left="3cm" fo:text-indent="-1cm"` wins: label at 2 cm, and, the level's tab stop
   being behind the label, the text at the next stop, which here is the margin itself (3 cm).
23. **A heading inside a list** — `MEASURED` (2026-10-29, the pinned image, a generated
   document with an outline style `I)`/`A)` and a list style `1.`/`a)`, read with `pdftotext`).
   A `text:h` in a `text:list-item` is numbered by **the list**, not the outline: at the list's
   depth, whatever its `text:outline-level` (a level-2 heading as a list's first-level item showed
   `3.`, one in a nested list `a)`), counted with the list's paragraphs as one more item (`1.`
   heading, `2.` paragraph, `3.` heading), and through `text:continue-list` (`4.`). It does
   **not** count in the outline: `I)`, then three headings in a list, then `II)`; a level-2
   heading after them showed `A)`. A heading in a list naming no style shows no number at all,
   neither the outline's nor a bullet. Word's paragraph numbering arrives this way when a
   numbered style is based on a heading style (`doc/docx-import.md`).
24. **A first page's own header and footer** — `MEASURED` (2026-10-29, the pinned image, a
   generated document of two runs on one master with another master between them). A master's
   `style:header-first` and `style:footer-first` are printed on the first page of **every run**
   of pages that opens on it — page 1, and the page a paragraph naming the master again opens
   after another master's page — and `style:header`/`style:footer` on the rest. Where a master
   has either variant, a first page with no `-first` counterpart for the other carries none:
   with only `style:header-first` stated, the first page had that header and **no** footer.
   Which pages count as first is fact 37.
   Word's `w:titlePg` arrives this way (`doc/docx-import.md`).
25. **A table row splits across pages** — `MEASURED` (2026-10-29, the pinned image, a
   two-cell bordered row of 25 and 3 one-line paragraphs after 30 paragraphs). A row that does
   not fit in what is left of a page is **split between lines**, not moved: page 1 took `A1`–`A21`
   and all of `B1`–`B3`, page 2 `A22`–`A25` — though the whole row would have fitted on page 2.
   Each part is drawn as a closed box: the cells' borders close under the last line taken and
   open again at the top of the next page. Stated `fo:keep-together="auto"` and no
   `style:table-row-properties` at all behave alike; `fo:keep-together="always"` on the row
   moves it whole to the next page.
26. **Where a table sits across the page** — `MEASURED` (2026-10-29, 26.8, a generated document
   of two-column tables on a 17 cm text area, columns half the stated `style:width` each). With
   `table:align="left"` the table is `style:width` wide and starts `fo:margin-left` in from the
   text area's left edge — a negative margin puts it in the page margin (−2 cm and 20 cm wide
   ran from the paper's edge to 1 cm past the right margin). `"right"` ends it at the right edge
   (10 cm wide started at 7 cm); `"center"` centres it on the text area, overflowing both sides
   when wider (20 cm started 1.5 cm left of it). Both ignore the margins: a 2 cm
   `fo:margin-right` did not move a right-aligned table, nor a 3 cm `fo:margin-left` a centred one. `"margins"`, and no `table:align` at all, ignore
   `style:width`: the table runs from `fo:margin-left` to `fo:margin-right` in from the edges
   (1 cm and 3 cm gave 13 cm; −1 cm and none gave 18 cm), its columns scaled to fill. A table
   wider than the text area is never shrunk to it.
27. **A picture in a header or footer** — `MEASURED` (2026-10-29, 26.8, a 4 × 2 cm picture
   anchored `paragraph` in the second paragraph of a header, page margins 2 cm left and right,
   1 cm top). With `style:wrap` `run-through` or `parallel` it **takes no room**: the header's
   paragraphs and the body sat exactly where they did without it. Where it goes is its graphic
   style's: across, `style:horizontal-rel` `page` measures from the paper's edge,
   `page-content` and `paragraph` from the text area's (a paragraph's own 3 cm indent did not
   move it); `from-left` adds `svg:x`, `left`/`right`/`center` align it in that box. Down,
   `paragraph` measures from the anchoring paragraph's top, `page` from the paper's, and
   `page-content` from the **body's** text area — in a header and in a footer alike (1 cm top
   margin, 2.48 cm of header and spacing: `svg:y="0.5cm"` put it at 2.98 cm); `from-top` adds
   `svg:y`, `top`/`bottom`/`middle` align it in that box (`middle` of a paragraph centres it on
   the paragraph's line). `style:wrap="none"` grew the header by less than the picture
   overlapped it, which is not understood; an `as-char` picture is a character of its line.
   Nor does any wrap move a header's text: six paragraphs after a 2 cm picture ran over it.
28. **A header's paragraphs are spaced as the body's** — `MEASURED` (2026-10-29, 26.8). A
   header paragraph's `fo:margin-top` and `fo:margin-bottom` add (fact 5), a 150 %
   `fo:line-height` makes its line half as tall again, `fo:margin-left` sets it in, and an empty
   paragraph is one line tall: 0.3 cm, 0.5 cm and 150 % put the second of two such paragraphs
   at 1.83 cm below the first's top, and an empty one after them pushed the next 0.49 cm down.
29. **A picture set as a character in a header** — `MEASURED` (2026-10-29, 26.8). An `as-char`
   picture is a character of its line, standing on the baseline: a centred paragraph holding
   only a 4 × 2 cm and a 3 × 1 cm picture set them side by side, the pair centred (7 cm on a
   17 cm text area started 5 cm in), their feet level, and the paragraph exactly 2 cm tall. A
   space between them added the line's descent under them (0.09 cm at 12 pt); with words
   around a picture the words stand on the same baseline.
30. **A paragraph's border and background** — `MEASURED` (2026-10-29, 26.8, Liberation Sans
   12 pt, a 0.49 cm line, on a 17 cm text area). A paragraph's box runs across from
   `fo:margin-left` to `fo:margin-right` and down from below its `fo:margin-top`; its borders
   and `fo:padding` take room on every side, inside the margins: `fo:border="2pt solid"` with
   0.2 cm padding made a 1.03 cm box round one line, its text 0.27 cm in from the box's left
   edge, and the next paragraph started below the box and the paragraph's margin-bottom. A side
   with no border takes only its padding (a top border alone and no padding moved the line down
   by the border's 2 pt and nothing else). `fo:background-color` fills the box inside the
   borders, padding included. **Consecutive paragraphs join into one box** when their borders,
   padding and left and right margins are equal: no border or padding between them, the first's
   margin-bottom and the second's margin-top inside the box (two joined one-line paragraphs made
   a 1.51 cm box, and with 0.5 cm margins round each, 2.51 cm). A differing background does not
   prevent the join, nor a differing margin-top; a differing left or right margin does, and so
   does `style:join-border="false"` — two boxes, each closed, the second right under the first.
31. **Space above and below is inherited as one, with contextual spacing** — `MEASURED`
   (2026-10-30, 26.8, Liberation Sans 12 pt, styles under a parent `N` with
   `fo:margin-top="0.5cm" fo:margin-bottom="1cm"`). A style stating any of `fo:margin-top`,
   `fo:margin-bottom` and `style:contextual-spacing` replaces all three of its parent's: a child
   stating only `fo:margin-top="0.3cm"` had **no** space below, and one stating only
   `style:contextual-spacing="true"` had none above or below. `fo:margin-left`, `fo:margin-right`
   and `fo:text-indent` are inherited one by one (a child stating only a left margin kept its
   parent's right margin and first-line indent). With contextual spacing, two consecutive
   paragraphs **of the same named style** — an automatic style counts as its parent — lose space
   between them: the first's space below goes when the first states it, and the second's space
   above goes only when both do (`true` then `false`: 0.5 cm left between them; `false` then
   `true`: all 1.5 cm). Paragraphs of different named styles keep their space, even with equal
   properties or one the other's parent. The first of a run keeps its space above, the last its
   space below.
32. **A tab stop past the paragraph's right edge** — `MEASURED` (2026-12-12, 26.8.3.1, A4 with
   2 cm margins, 12 pt, and a 100 mm area at 10 pt; settings from LibreOffice's own written copy
   of each file, since a hand-written `office:settings` was not read back). Without the setting
   `TabOverMargin`, or with it `false`: a **right** stop past the edge stands at the edge —
   `Guidance<tab>2` under stops at 175, 180, 190 and 250 mm in a 170 mm area all ended the `2` at
   538.7 pt, the edge, leader or none; with more text after the tab than the line holds, the line
   fills up to the edge, right-aligned, and the rest wraps. A **left** stop past the edge sends
   the text after the tab to the next line. With `TabOverMargin` `true`, which LibreOffice writes
   for a Word document: a stop is kept where it is out to the paper's edge (stops 6.89 and
   7.09 in ended the `2` at 552.9 and 567.3 pt, 9.84 in at 596.5 pt, the paper's 595.3), a left
   stop's text starting there on the same line. Text after a stop *inside* the line wraps at
   the edge under either setting (2026-12-15, 26.8.3.1, a zipped `.odt` with the setting `true`
   and `false`, A4 with 2 cm margins, 11 pt, stops every 36 pt: a tab then two lines of words,
   and twelve tabs then a few words, broke at 534.5 and 535.2 pt in a 538.6 pt area both
   times). An earlier reading of
   a fixed 16.8 pt reach (2026-10-30, 26.8.1.1) does not reproduce under either setting.
33. **A cell's text down its row** — `MEASURED` (2026-10-30, 26.8, a 3 cm row of three cells
   with 0.2 cm padding). `style:vertical-align="top"` sets the text from the top padding, `middle`
   halfway down the room the text leaves, and `bottom` with its last line on the bottom padding
   (two paragraphs ended 0.2 cm above the row's foot).
34. **What stays above a paragraph that starts a page** — `MEASURED` (2026-10-30, 26.8, 0.5 cm
   `fo:margin-top`, 2 pt border, 0.2 cm padding). A paragraph the text simply flowed onto a new
   page loses its margin above (fact 6) but keeps its border and padding: its box started on the
   top margin and its line 0.27 cm below. After a page break — `fo:break-before="page"` on it or
   `fo:break-after="page"` on the paragraph before — it keeps its margin too: its line, or its
   box, started 0.5 cm below the top margin, boxed or not.
35. **Left and right pages** — `MEASURED` (2026-11-08, 26.8, generated documents on a page
   layout with 4 cm left and 1 cm right margins, a master with `style:footer`,
   `style:footer-left` and `style:footer-first`, pages forced by `fo:break-before="page"`). A
   page is a **right page when its number is odd** and a left page when it is even — its
   number, not its place in the file: a page restarted at 1 in the second place was a right
   page. A left page wears the master's `style:footer-left` (and `style:header-left`) whatever
   the layout's `style:page-usage`; each one a master does not state is its plain counterpart
   (with `style:header-left` stated and no `style:footer-left`, page 2 wore the left header and
   the plain footer) — unlike fact 24's first page, where a missing one is none. With
   `style:page-usage="mirrored"` a left page also swaps the left and right margins (its text
   started 1 cm in); with `all`, the default, it keeps them.
36. **A page of the wrong hand skips a number** — `MEASURED` (2026-11-08, 26.8, as fact 35). On
   a layout with `style:page-usage="right"` every page is numbered odd — three pages showed 1, 3
   and 5 — and on `left` every page even, the first 2. A paragraph opening a `right` master on
   what would be page 2 opened page 3, and the page after it, back on a mirrored master, was 4.
   The PDF holds only the printed pages: the skipped numbers are blank pages Writer leaves out
   of it.
37. **Which page is a first page** — `MEASURED` (2026-11-08, 26.8, as fact 35), refining fact
   24. A page wears its master's `style:footer-first` when it is the document's first page or
   the page before it was on another master — reached by a paragraph naming the master or by
   the previous master's `style:next-style-name` alike (a master `A` whose next is `B` gave page
   2 `B`'s first-page footer). A paragraph naming the master **its own page is already on**
   opens a new page, but not a first one: it wore `style:footer` (or, on page 2,
   `style:footer-left`), restarted page number or not. A first page that is a left page wears
   the first-page footer and still has its margins mirrored.
38. **A header's or footer's paragraph box** — `MEASURED` (2026-11-08, 26.8, a footer paragraph
   with `fo:border-top="2pt solid"`, 4 cm and 1 cm page margins). It is drawn as fact 30 draws
   the body's: the rule ran from the text area's left edge to its right (16 cm), the border and
   `fo:padding` take room inside the footer, and the footer still ends on the bottom margin —
   the line sat where it sat with no border, the rule 2 pt above it, and with 0.3 cm padding
   both moved up by the bottom padding.
39. **A hyperlink's own character style** — `MEASURED` (2026-11-08, 26.8). The `text:style-name`
   on a `text:a` styles its text as a span's would: a style stating `fo:color="#ff0000"` and
   `style:text-underline-style="none"` drew the link red and not underlined. Fact 12's navy and
   underline are only what a link gets where nothing states them.
40. **A captioned picture** — `MEASURED` (2026-11-08, 26.2, the LibreOffice Calc Guide's own
   PDF, read with `pdftotext -bbox` and a 50 dpi raster). Writer's captioned picture is an
   `as-char` `draw:frame` holding a `draw:text-box` of two paragraphs — the picture, `as-char`,
   and the caption — all three paragraphs styled `Figure` (`fo:text-align="center"`,
   `fo:margin-bottom="0.21cm"`, italic). A 4.4 cm picture and its caption were each centred on
   the text area (both centres within 2 pt of it), and the caption's line started about 6 pt
   below the picture: the picture's paragraph is the picture's height (fact 29) and its
   margin-bottom lies between it and the caption.
41. **A picture bullet** — `MEASURED` (2026-11-08, 26.8, a generated list whose level is a
   `text:list-level-style-image` holding a 10 × 10 px PNG as `office:binary-data`, with
   `style:vertical-pos="middle" style:vertical-rel="char"`, Liberation Sans 12 pt). The picture
   is drawn `fo:width` × `fo:height` (0.688 cm and 0.2 cm both kept) where a label starts, and
   with `text:label-followed-by="nothing"` the text starts straight after it (20.5 pt after a
   0.688 cm picture — about 1 pt more than its width, not understood). It is centred on the
   middle of the text: its centre 4.2–4.5 pt above the baseline. A picture taller than the line
   makes it taller: the 0.688 cm one made a 20.5 pt line where the others were 13.8 pt, the
   text 3.4 pt lower in it; the 0.2 cm one changed nothing.
   How it stands in its line depends on `style:vertical-rel` (2026-12-22, pictures 0.2, 0.6 and
   1.2 cm tall beside 12 pt text whose line is 13.8 pt). With `line`, as most files say, or
   nothing at all, a picture taller than the line starts at the line's top beside the text, and
   the line is 1 pt taller than the picture; a smaller one is at the line's top, middle (the
   default) or bottom as `style:vertical-pos` says. With `char` the text moves instead, so that
   the picture is at its top, middle or bottom. With `baseline`, `bottom` stands the picture on
   the baseline and `middle` centres it there. Only the item's first line is made taller.
42. **A paragraph style naming the list style** — `MEASURED` (2026-11-08, 26.8, fact 22's
   sample). Where a named paragraph style states `style:list-style-name` itself, its
   `fo:margin-left` and `fo:text-indent` win over the list level's, as an automatic style's do in
   fact 22: a level placing its label at 1 cm, under a style stating the list and a 5 cm margin
   with no indent, put `1.` at 5 cm, while the same list under a named style stating only the
   5 cm margin put it at 1 cm. A picture bullet's level stating no margin at all, under a style
   naming it with a 1 cm margin, drew the picture 1 cm in; named only by the `text:list`, at the
   margin. The Calc Guide's Note, Tip and Caution headings are set this way.
43. **A chapter field in a footer** — `MEASURED` (2026-11-08, 26.8, level-1 and level-2
   headings over three pages, a footer holding `text:chapter` with `text:display="name"` at
   `text:outline-level="1"` and with `number-and-name` at level 2). It shows the text of the
   **last** heading of that outline level or above that starts on the page or before it: page 1
   showed the level-1 heading 2.4 cm down it, and a page holding two level-1 headings the second.
   A level-2 field showed a level-1 heading until a level-2 one came. A `text:line-break` in the
   heading shows as a space. With no outline numbering, `number-and-name` showed the name alone.
   The Calc Guide's odd-page footer holds its field in an `as-char` frame with no `svg:width`
   whose text box is printed in the footer's line.
44. **A page's background picture** — `MEASURED` (2026-11-08, 26.2, the LibreOffice Calc
   Guide's own PDF, `pdfimages -list` and a 72 dpi raster). A page layout with
   `draw:fill="bitmap"` and a `style:background-image` (its `draw:fill-image-name` naming the
   same picture) prints it behind the page. With `style:repeat="stretch"` it covers the whole
   paper, margins included (the cover's 2480 × 3507 px at 300 ppi on A4). With `no-repeat`,
   `draw:fill-image-width` and `-height` of 9.999 cm and `draw:fill-image-ref-point="bottom-right"`
   it is drawn 10 cm square (1181 px at 300 ppi) with its corner on the **paper's** bottom-right
   corner, not the margins'. Tiling and the other reference points were not measured.
45. **The automatic font colour in a paragraph style** — `MEASURED` (2026-11-08, 26.2, the
   Calc Guide's own PDF). Its `Subtitle` style states `style:use-window-font-color="true"` and no
   `fo:color` under a `Heading` parent stating `fo:color="#007c3c"`; its text printed black, not
   the parent's green. The stated automatic colour replaces an inherited one, as in a cell
   style (`doc/ods-format.md`); on white paper it is black.
46. **`AddParaTableSpacing` off: the larger space, not both** — `MEASURED` (2026-11-08, 26.8, the
   Calc Guide's own styles under a body of a few paragraphs, the setting flipped in its
   `settings.xml`; the Guide's own 26.2 PDF agrees). With
   `<config:config-item config:name="AddParaTableSpacing">false</config:config-item>` in
   `ooo:configuration-settings`, the space between two paragraphs is the **larger** of the first's
   `fo:margin-bottom` and the second's `fo:margin-top`, not their sum (fact 5): 6 pt below and
   11.9 pt above left 11.9 pt; a paragraph's border and padding still take their room besides.
   With `true` — and with the setting absent, as fact 5 measured — they add. Between a paragraph
   and a table, and between two paragraphs of one cell (`MEASURED`, 2026-12-22), either way,
   they add.
47. **A header's or footer's `fo:min-height` counts its spacing** — `MEASURED` (2026-11-08, 26.8,
   2 cm margins, one 12 pt line in a footer with `fo:min-height="2cm" fo:margin-top="0.5cm"`, and
   the same as a header with `fo:margin-bottom`). The footer and its spacing together took the
   2 cm: its line started 2 cm above the bottom margin plus the 0.5 cm spacing (26.2 cm down A4),
   and the body ended 2 cm above the bottom margin; the header's body started 4 cm down, not
   4.5 cm. Content taller than the minimum less the spacing grows it as fact 9 says.
48. **Where a list label's tab goes, and a label aligned to its end** — `MEASURED` (2026-11-08,
   26.8, one-level lists in `label-alignment` mode followed by `listtab`, Liberation Sans 12 pt,
   positions from the text area's left edge). The label is placed at `fo:margin-left` plus
   `fo:text-indent` by the level's `fo:text-align` on `style:list-level-properties`: `start` begins
   it there, `end` ends it there (`1)` ran 0.88–1.25 cm for 1.5 cm and −0.25 cm) and `center`
   centres it (1.07–1.44 cm). The text after it starts at `text:list-tab-stop-position` when that
   is past the label's end (a 4 cm stop with a 3 cm margin: 4 cm); else at the paragraph's
   `fo:margin-left` when that is past it (a 0.25 cm stop: 3 cm, 1.5 cm, 1 cm); else at the next
   default stop counted from the margin (a `start` label ending at 1.63 cm past a 1.5 cm margin:
   2.75 cm). The Calc Guide's numbered lists end their labels at the indent so.
49. **Where a line in a header is measured from** — `MEASURED` (2026-11-14, 26.8.2.2, three
   `draw:line`s with `text:anchor-type="page"` in the third paragraph of a header, `svg:x1`
   0.4 cm and `svg:y1` 10.5, 14.85 and 21 cm; page margins 2.5 cm left and 1 cm top, the body
   starting 4.5 cm down, the third paragraph's top 2.7 cm down). A line is placed by its graphic
   style as fact 27's picture is, its `svg:` coordinates counted from the box the style names.
   With `style:horizontal-rel` and `style:vertical-rel` `page` they count from the paper's corner
   (0.4 cm across; 10.5, 14.85 and 21 cm down, DIN 5008's marks). With `page-content`, from the
   text area's left edge and the body's top (2.9 cm across; 15, 19.35 and 25.5 cm down). **A
   style that states neither is `paragraph`**, whatever the anchor type says: from the anchoring
   paragraph's left and top (2.9 cm across; 13.2, 17.55 and 23.7 cm down), the same places a
   style stating `paragraph` gave.
50. **A picture's frame that states no size** — `MEASURED` (2026-11-14, 26.8.2.2, a 200 × 100
   pixel PNG in a `draw:frame` anchored `paragraph` with no graphic style, between two
   paragraphs, on the default page). Without `svg:width` and `svg:height` the picture is drawn
   as a **16 pt square** (0.57 cm), whatever its pixels. With `svg:width="5.292cm"
   svg:height="2.646cm"` — its pixels at 96 to the inch — it is drawn that size. So
   `App::insert_image` states the size of a picture given none.
   Either way the frame **takes no room and is centred** across the text area: the paragraph
   after it started where it did with no picture, beside it. That is the default of a frame
   with no graphic style, and is not what this suite draws for the frame it writes (the picture
   at the left, the text below it). So a picture with no anchor of its own is written `as-char`:
   in a table cell of a row, LibreOffice then makes the row as tall as the picture, and text
   after it starts below (`MEASURED`, 2027-01-01, two pictures side by side in two rows).
51. **Kerning is on unless a style turns it off** — `MEASURED` (2026-11-14, 26.8.2.2, Liberation
   Serif 24 pt, `AVATAR x office x` in paragraphs whose automatic styles differ only in
   `style:letter-kerning`, rng:13705). With the attribute absent — and no default style stating
   it — `AVATAR` is 89.16 pt wide, the same as with `"true"`; with `"false"` it is 99.91 pt, the
   six advances unkerned. The PDF's text operators carry the face's pair adjustments only in the
   first two (`A`–`V` −130/1000 em). No ligature is formed in any of them: `office` is six
   glyphs in every paragraph, so Liberation Serif's ligatures are not a question here.
52. **Letter spacing follows every character, the last and a space too, and keeps the kerning**
   — `MEASURED` (2026-11-14, the same document and build, `fo:letter-spacing="0.1cm"`,
   rng:13532). Each glyph of `AVATAR x` is followed by 2.835 pt more than without: the `x` after
   `AVATAR ` starts 19.85 pt (7 × 2.835) right of where it starts in the kerned paragraph, and
   the pair adjustments are those of the kerned paragraph plus the spacing (`A`–`V`: −130/1000 em
   of kerning and +118 of spacing, −12 in all). With `style:letter-kerning="true"` as well, the PDF is the same.
53. **Justification, measured again** — `MEASURED` (2026-11-14, 26.8.2.2, Liberation Serif 12 pt,
   A4 with 2 cm margins stated, `pdftotext -bbox`). A **no-break space** in a stretched line is
   not stretched: its gap stays 3.0 pt while the line's ordinary spaces grow to 3.7.
   `fo:text-align-last` (rng:12490) sets a justified paragraph's **last line**: `center` centres
   `one two three` between the margins, `justify` puts `one` on the left margin and `three`
   against the right with `two` between. A last line of **one word** under `justify` stays at the
   start, unless `style:justify-single-word="true"` (rng:12499): then its letters are spread
   from margin to margin, an equal gap after every one but the last.
54. **The default tab interval is 1.25 cm** — `MEASURED` (2026-11-14, the same document and
   build). In a document stating `style:tab-stop-distance` nowhere — no default paragraph style
   at all — a tab after `Lorem` sends the next word to 1.25 cm from the paragraph's left margin
   (35.45 pt), justified or not.
55. **Hyphenation** — `MEASURED` (2026-11-14, 26.8.2.2, Liberation Serif 12 pt, `fo:language="en"
   fo:country="US"`, a 5 cm measure, the same sentence of long words three times). Without
   `fo:hyphenate` (rng:13773) no word is broken. With `fo:hyphenate="true"` every line is filled
   greedily and a word that does not fit is broken at the **last** of its hyphenation points that
   does, a hyphen drawn at the line's end: `characteris-`, `extraordi-`, `considera-`, `in-`,
   `accumu-`. With no counts stated a break may leave **two** letters before it (`in-`); with
   `fo:hyphenation-remain-char-count="4"` and `fo:hyphenation-push-char-count="4"` (rng:13777,
   13781) it may not — `incomprehensibilities` went whole to the next line — and `accu-mulate`
   kept four on either side. The points are libhyphen's patterns for the language
   (`print/hyphenation/`), with their own minimums (two and three letters for English).
56. **Superscript and subscript** — `MEASURED` (2026-11-14, 26.8.2.2, Liberation Serif at 12 and
   at 10 pt, `bB` in a span between `aA` and `c`, sizes and baselines read from the PDF's text
   operators). `style:text-position` (rng:13379) is a position and a size. The **size** is the
   second percentage, and **58 %** where there is none — after `super`, `sub` or a lone
   percentage alike (5.8 pt at 10 pt). A **percentage position** moves the baseline by that share
   of the line's natural height at the paragraph's size, up for a positive one: `33%` raised it
   4.55 pt at 12 pt (13.8 × 0.33) and 3.8 at 10, `-33%` lowered it as far. **`super`** raises it
   by the face's ascent plus line gap at the full size less the same at the small one — so the
   tops line up — 4.70 pt at 12 and 3.9 at 10 for Liberation Serif ((1825 + 87) / 2048 of the
   difference in size); **`sub`** lowers it by the face's descent at the full size less at the
   small one (1.09 and 0.9 pt, 443 / 2048). The paragraph's lines stayed 13.8 pt apart.
   `fo:font-variant="small-caps"` (rng:13316) sets each lowercase letter as its capital at
   **80 %** of the size, and capitals and spaces at the full size. The text after a stretch of
   small capitals starts about 0.35 pt sooner than the capitals' own advances end (`MALL` at
   9.6 pt: 27.14 pt of advances, the space after it 26.8 pt from its start) — not explained by
   the operators' pair adjustments, and not followed here.
57. **Where Writer breaks a line, beside UAX #14** — `MEASURED` (2026-11-14, 26.8.2.2, Liberation
   Serif 12 pt, `fo:language="en"`; 64 paragraphs per construct, each the same lead and the
   construct, their right margins 0.5 mm apart, the first line's last word read from the PDF).
   Of 64 constructs, Writer agrees with UAX #14 on all but three. There is **no break after a
   solidus** (`and/or`, `x/y`, `€1,234/month`, `https://example.org/a`, `/usr/local/bin` stay
   whole). There is one **between a space and a solidus**, which UAX #14 forbids (× SY), but
   Writer does not take it when the solidus is the first character past the measure: then the
   line ends at the opportunity before (`tempor /usr/local/bin` broke after `tempor` at 38
   measures, after `eiusmod` at the 7 where the solidus overflowed). An **en dash** (U+2013) breaks before as
   well as after, as an em dash does (`2019` | `–2020`, `a` | `–b`). A **hyphen-minus between
   digits** breaks after it (`10-` | `12`, `3-` | `4`), which UAX #14 forbids (HY × NU); after a
   letter or a space it does not (`A-1`, `x -5` stay whole), as UAX #14 says.
   And **a line whose first character past the measure is a space breaks after the spaces**,
   whatever follows them: `tempor a ! b` broke as `tempor a` | `! b` at the two measures where
   the space after `a` was the first thing not to fit, and as `tempor` | `a ! b` at the two
   wider ones, where the `!` was, though UAX #14 has no break before `!`. The same with `?`, `)`,
   `]`, `;`, `:` and `,` after a space. So Writer's line ends are not monotonic in the measure
   there.
58. **What Ctrl+Enter writes** — `MEASURED` (2026-11-15, 26.8.2.2, Writer driven over UNO:
   `.uno:InsertPagebreak` between two `insertString`s, saved as Flat XML). The paragraph is split
   at the caret and the second part starts the page: it is given an **automatic paragraph style
   parented on the paragraph's own style** whose only property is `fo:break-before="page"`
   (rng:1297) — `<style:style style:name="P1" style:family="paragraph"
   style:parent-style-name="Standard"><style:paragraph-properties fo:break-before="page"/>`. In a
   heading both halves stay headings of its level, the second's style parented on
   `Heading_20_1`. **Backspace at the front of that paragraph** joins the two again, the first
   one's style kept, and the break is gone with the join.
59. **What a page setup writes** — `MEASURED` (2026-11-15, 26.8.2.2, over UNO: the `Standard`
   page style of a saved document set to A5 landscape with 1.5 cm margins, saved again as Flat
   XML). Writer rewrites the attributes of the master page's own `style:page-layout-properties`
   (rng:12791) **in place** and nothing else: `fo:page-width` and `fo:page-height` are the page
   as it lies — landscape is the wider one first (`8.2681in` × `5.8272in`) —
   `style:print-orientation` says `landscape`, and the four `fo:margin-*` are the new margins.
   `style:num-format`, `style:writing-mode`, the footnote settings and `loext:margin-gutter` are
   kept as they were, and so is the layout's name.
60. **Where a list label goes in `label-width-and-position` mode** — `MEASURED` (2026-11-15,
   26.8.2.2, one-level numbered lists whose `style:list-level-properties` states no
   `text:list-level-position-and-space-mode` and `text:space-before="1cm"
   text:min-label-width="0.8cm"`, Liberation Serif 12 pt, positions from the text area's left
   edge). The paragraph's own `fo:margin-left` and `fo:text-indent` stay in force, and the level
   adds to them: the label starts at margin plus first-line indent plus `text:space-before` (no
   margin: 1 cm; a 1 cm margin: 2 cm; a 1 cm margin and −0.5 cm indent: 1.5 cm). The first
   line's text starts `text:min-label-width` past the label's start (1.8, 2.8 and 2.3 cm), or
   `text:min-label-distance` past its end where that is further (`Article 1.` from 1 cm, ending
   at 2.6 cm, with a 0.3 cm distance: 2.9 cm). Every later line starts at the margin plus
   `text:space-before` plus `text:min-label-width` (1.8, 2.8 and 2.8 cm), the first-line indent
   not applying to it. An item's second paragraph has no label and starts there too, whatever its
   own indent (2026-12-22: −0.5, 0, 0.2 and 0.6 cm alike). Word documents converted by LibreOffice and older Writer files are in
   this mode.
61. **A word wider than the line** — `MEASURED` (2026-11-15, 26.8.2.2, Liberation Serif 12 pt
   on a 3 cm measure, hyphenation off). A word that does not fit on a line of its own is broken
   inside it, after as many characters as fit: `Supercalifragilisticexpialidocious` sets as
   `Supercalifragilist` (2.91 cm; one more `i` would pass 3 cm) over `icexpialidocious`. The word
   first takes a line of its own — `a Supercalifragilisticexpialidocious b` leaves `a` alone on
   the first line — and what follows its last piece is set on as usual: `icexpia a b c` shares a
   line. The same in a justified paragraph, and in a table cell narrower than one letter, where
   every line holds one.
62. **`fo:text-transform`** — `MEASURED` (2026-11-15, 26.8.2.2, Liberation Serif 12 pt, English;
   `pdftotext` of the PDF and its rendering). Writer shows the text cased, character by
   character, and the document keeps it as typed. `uppercase`: `straße` shows `STRAẞE` (the
   capital sharp s, not `SS`), `ǆemal` `ǄEMAL`, `ﬁne` `FINE`. `lowercase`: `ΣΟΦΟΣ` shows
   `σοφος`, the sigma ending the word the final one, and `İSTANBUL` shows `İstanbul` (the
   dotted capital kept). `capitalize`: the first character of
   each word, when it is a letter, as its capital — `o'neil` `O'neil`, `e-mail` `E-mail`, `x.y`
   `X.y`, `wORLD` `WORLD`, `ǆemal` `Ǆemal` — and a word beginning with anything else as it is:
   `3rd`, `(paren)`, `«quote»`. A word is what follows a space; a span starting inside one does
   not start another (`hel<span>lo</span>` shows `Hello`). `none` in a style undoes its
   parent's. A run in `fo:font-variant="small-caps"` as well shows small capitals: every letter
   of `small caps upper` came out at the small size.
63. **A picture the body's text runs through** — `MEASURED` (2026-11-17, 26.8.2.2, Liberation
   Sans 12 pt, a 4 × 2 cm picture anchored `paragraph` with `style:wrap="run-through"`, page
   margins 2 cm; the picture's place read off a 200 dpi raster of the PDF). As in a header
   (fact 27) it **takes no room**: a paragraph holding only the picture was one empty line tall,
   and with words beside it the words stood where they would without it (5.00 cm in, for a
   3 cm left margin). Across, `style:horizontal-rel="paragraph"` measures from the **text
   area's** edge — the paragraph's 3 cm margin did not move it — and `page` from the paper's:
   `svg:x="1cm"` put it at 3.00 and 0.99 cm. Down, `paragraph` measures from the paragraph's
   top **before its space above**: with 1 cm of `fo:margin-top`, `svg:y="0.5cm"` put the
   picture 0.5 cm below where the margin began (2.98 cm, the paragraph's text at 3.49), and a
   negative `svg:y` raised it above the paragraph. `page` measured from the paper's top. 33 of
   257 gov.uk documents carry such a picture in their body, nearly always the department's
   logo; drawn in the line, it pushed every page of them down. Not measured: one in a table
   cell, one anchored `char`, `style:wrap="parallel"` in the body, and the `middle` and `bottom`
   of a paragraph — each of those stays in its line.
64. **A cropped picture** (`fo:clip` on the frame's graphic style) — `MEASURED` (2026-11-17,
   26.8.2.2; a 400 × 200 px picture striped blue, red and green in 100, 200 and 100 px, set
   `as-char`, each stripe's extent read off a 200 dpi raster of the PDF). `rect(top, right,
   bottom, left)`, spelled with commas or, as older files do, with spaces only, gives four
   lengths **cut from the picture's own edges**, not the coordinates CSS 2 means: at 100 dpi,
   `rect(0in, 1in, 0in, 1in)` showed the red stripe alone, and `rect(0cm, 0cm, 0cm, 2.54cm)`
   red and green. What is left is **stretched to the frame**: the same cut in a 4 × 1 in frame
   drew red 3.96 × 1.00 in. The lengths are in the picture's **own size**: its pixels at the
   density it states — a PNG's `pHYs` per metre, a JPEG's JFIF per inch or per centimetre (40
   per cm cut as 101.6 dpi) — and at **96 to the inch** when it states none or only an aspect
   ratio (`pHYs` or JFIF unit 0), which held for PNG, JPEG and GIF: a 1 in cut left 4 px of
   blue each side. The g1 logo checks it: 680 × 386 px at 220 dpi less its four cuts is
   exactly the frame's `svg:width` and `svg:height`. A **negative** length adds empty room on
   that side (`rect(0in, -1in, 0in, 0in)` in a 5 in frame drew the picture at its 4 in and
   nothing beside it), and a rect with **any `auto`** is ignored whole — the picture showed
   uncut. Of the 84 corpus documents with a cut, 562 of the 621 pictures are `as-char`, and
   the rest anchored to a paragraph, character or page. Not measured: a JPEG without a JFIF
   segment, and the other formats, which stay uncut. Both offsets and size follow the frame's
   graphic style down its parents, as every graphic property does.
65. **A picture the text runs through, in a table cell** — `MEASURED` (2026-11-17, 26.8.2.2,
   fact 63's set-up in the first cell of a two-column table at the left margin, cells padded
   0.5 cm). It is fact 63 with the **cell's box inside its padding** for the text area: the
   picture takes no room (the cell's next paragraph stood one empty line down, and words beside
   it stood at the cell's 2.50 cm edge), `svg:x="1cm"` from `paragraph` put it at 3.50 cm, and
   `svg:y="0.5cm"` 0.5 cm below the paragraph's top before its space above — a paragraph
   indented 1 cm with 0.5 cm above did not move it. It is **not held to the cell**: `-1cm` and
   `-1.5cm` put it over the cell's top-left corner, and `svg:x="7cm"` past the cell's right
   edge into the next. `page` measured from the paper as in the body.
66. **A picture set as a character among words** — `MEASURED` (2026-11-17, 26.8.2.2, Liberation
   Sans 12 pt, `aaa ` + a 2 × 1 cm `as-char` picture + ` bbb` in the body). Fact 29's rule holds
   in the body, and the graphic style's `style:vertical-pos` and `-rel` move it: with neither,
   or `top` of `baseline`, the picture's **foot is on the baseline**, its top the line's, and
   the line is the picture and the font's descent (1.09 cm); `middle` of `text` **centres it on
   the text's height** — ascent and descent — and the line is the picture's 1.01 cm;
   `middle` of `baseline` centres it on the baseline, the line again the picture's height. Only
   **its own line** grows: the words before and after stood on the same baseline, and the next
   paragraph followed the taller line. 218 of the 529 such pictures in the corpus are `middle`
   of `text`, 215 state nothing and 81 `top` of `baseline`. Not built: `from-top` (11, its top
   on the baseline with no `svg:y`, other offsets not measured) and every other pairing, each
   still drawn as the placeholder character; and a paragraph that *starts* with the picture,
   which reads as a picture with a caption.
   **`paragraph` reads as `baseline`** for such a picture — `MEASURED` (2026-12-16, 26.2.5.2,
   `text/tests/data/picture.fodt`, a 1 × 1 cm picture between words, 12 pt): `top` of
   `paragraph`, stated in the frame's style or inherited from the `Graphics` style LibreOffice
   writes for every picture, put the picture and every line where `top` of `baseline` did, to
   the hundredth of a point; `middle` of `paragraph` where `middle` of `baseline` did. `bottom`
   of `paragraph` set the line otherwise and is not built.
67. **Footnotes and endnotes on paper** — `MEASURED` (2026-11-17, 26.8.2.2, Liberation Sans 12 pt
   body, a `Footnote` style of 10 pt with a 0.598 cm hanging indent, A4 with 2 cm margins). A
   page's footnotes stand at the **foot of its body**, stacked up from it with nothing between
   them: the last line of two notes ended at 27.70 cm, the bottom margin. Over them is the
   page layout's `style:footnote-sep`: a rule `style:width` thick, `style:rel-width` of the text
   area long, placed by `style:adjustment`, in `style:color`, `style:distance-after-sep` above the
   first note (0.018 cm at 26.365 cm, 2.00–6.25 cm, for 0.101 cm, 25%, `left`); 0.1 cm, 50%,
   `center`, red and 0.3 cm drew a red rule from 6.25 to 14.75 cm ending 0.3 cm above the
   notes. A page layout stating none drew exactly the first, which is LibreOffice's default.
   The rule and its distances before and after are room the page's body gives up once; a
   note stands on the page of the **line that cites it**, not of its paragraph's first line (a
   list item begun on one page and citing on the next put its note on the next), and a line
   whose note did not fit moved to the next page with it. Between two notes both their spaces
   count (0.5 cm below and 0.3 cm above made 0.8 cm), but **no space below the page's last
   note** is given: its last line ended at the foot of the body still.
   In front of a note's first paragraph is its **citation**, in the class's
   `text:citation-style-name` (plain, at the note's size, when none is stated), at the start of
   the first line; with a hanging indent the note's text starts at the indent (2.60 cm, as do
   its later lines), without one straight after the number (`1Firstnote`). Where it is cited,
   the citation is in `text:citation-body-style-name`, and **raised to 58%** when the
   configuration states none — the same with no `text:notes-configuration` at all, and with a
   superscript `text:span` around the note, which does not raise it twice. **Endnotes** go on a
   page of their own after the body, with no header though the body's pages had one, from the
   top margin and one after another; a note's later paragraph starts at its line's start. Not
   built: a footnote cited in a table cell, which the cut gives no room and which is not drawn;
   a note longer than the room left, which LibreOffice continues on the next page;
   `text:footnotes-position="document"`; and endnote citations numbered by the configuration
   rather than as the file spells them (LibreOffice wrote `i` for a stored `1`).
68. **Nothing is given below a header's or footer's last paragraph** — `MEASURED` (2026-11-18,
   26.8.2.2, Liberation Sans 12 pt, no spacing to the body). Proportional spacing goes below a
   line — a header's first line stood at the top margin — and every line of a header got it but
   the **last**: one paragraph `A` at 150% put the body one plain line (0.487 cm) under it, two
   put the second 0.73 cm under the first and the body 0.487 cm under the second, and an empty
   third paragraph took the plain line in turn. Nor is the last paragraph's **margin below**
   given: an empty header paragraph with `fo:margin-bottom="9pt"` put the body one line under
   the top margin, two paragraphs with it on the second the same, while 9 pt below the first or
   above the only one counted; a footer paragraph with 9 pt below sat that much lower, its own
   foot at the page's bottom margin. The corpus's g137 has a 150% header on every page, the body
   0.24 cm lower than LibreOffice's for want of this; Word documents' empty header paragraphs
   with space after are the common case. Its border and padding below still count. Not
   measured: a note, and the last line of the body or of a table cell.
69. **Endnotes after the text: `ContinuousEndnotes`** — `MEASURED` (2026-11-18, 26.8.2.2). The
   `ooo:configuration-settings` item LibreOffice writes `true` when it saves a Word document as
   ODT; flipping it to `false` in its own ODT of the corpus's x15 took that document from 9
   pages to 10. With it, the endnotes **follow the body's last line** on its page: fact 67's
   two-endnote document, its body three 12 pt lines, came out on one page, a rule 0.289 cm under
   the last line — **5.08 cm long** (two inches, not the separator's 25%), the separator's
   thickness and colour — and the first note's line 0.18 cm under the rule, the notes one after
   another as on a page of their own. Not measured: what does not fit, taken to go on as fact 67's
   pages do, and other distances or line sizes — one document's figures are the rule here.
70. **Each line is as tall as what is on it** — `MEASURED` (2026-11-18, 26.8.2.2, the corpus's
   g4: a table cell's paragraph of 8 pt bold words, a `text:line-break` in a 12 pt span, then
   24 pt *Rule 1.38*, at a 1 cm top margin). The first line's words stood at 1.01 cm, their
   8 pt ascent under the margin — neither the 24 pt line after it nor the 12 pt break ending it
   made the line taller. A line's ascent and descent are the largest of the runs it shows
   characters of; a line showing none — an empty paragraph, a line of a break alone — is set by
   the runs it touches. Every paragraph of one size is as before.
71. **A cell spanning rows grows the last of them** — `MEASURED` (2026-11-18, 26.8.2.2, a cell
   spanning three rows beside three one-line cells, Liberation Sans 12 pt, no padding). The
   rows were as tall as their own cells — the one-line cells at 2.03, 2.54 and 3.04 cm — and
   the spanning cell's ten lines took what they needed beyond that from the **last** row: the
   paragraph after the table stood under its tenth line. Two lines needed nothing more. The
   corpus's gov.uk forms span their side notes over several rows this way; five more of them
   came out at LibreOffice's page count.
72. **Text exactly as wide as its cell fits** — `MEASURED` (2026-11-18, 26.8.2.2, the corpus's g4).
   A cell three columns wide — 0.0645, 0.2208 and 0.1423 in — with 0.075 in of padding each
   side leaves 19.987 pt by exact sums, and *No:* in Liberation Sans Bold 12 pt is 19.992 pt;
   LibreOffice set it on one line. In whole twips the columns are 93, 318 and 205, the room
   400 twips — 20 pt — and the text fits; so a line here may come out a twentieth of a point
   over its room rather than break, the most such rounding can give.
73. **A cell with no style has no padding** — `MEASURED` (2026-11-18, 26.8.2.2). A
   `table:table-cell` naming no style, beside one styled with `fo:padding="0in"`, set its text
   at the column's very edge (10.504 cm for a column starting at 10.5) and its row exactly its
   lines tall, top and bottom; the document's default cell style stated no padding. Word-made
   ODTs leave a table's last cells unstyled: g4's rows each grew a line for the 4 pt a side a
   screen gives such a cell, and the form went onto a second page. The page counts of g46 and
   g220, which matched with that padding, now come out one page short; their other difference
   is not yet found.
74. **A tab is set in its span's font** — `MEASURED` (2026-11-18, 26.8.2.2, the corpus's g135
   table of contents: entries of 11 pt runs in a 12 pt, 120% paragraph style, each `Entry` then
   `<text:tab/>4` in an 11 pt span). The entries stood 0.746 cm apart with the tab and without
   it — an 11 pt line at 120% and the space below — where a tab measured in the paragraph's
   12 pt made each 0.796. The model keeps no formatting on a tab or a field kept as its text,
   so either takes the nearest text run's look, the one after it first: the tab opens the span
   the text after it is in, as this one does.
75. **Keeping with a paragraph that starts a page anyway keeps nothing** — `MEASURED`
   (2026-11-28, 26.8.3.1). An A4 page of 20 pt lines filled to one line short, then a paragraph
   with `fo:keep-with-next="always"` on that last line, then one more. With nothing else said,
   both go to page 2. When the last one has `fo:break-before="page"`, or a
   `style:master-page-name` of its own, or the kept one has `fo:break-after="page"`, the kept
   paragraph stays on page 1 and the document has two pages, not three: it would be on a
   page without its next one either way. The Legislation Act 2003 compilation on
   legislation.gov.au, three empty kept `Header` paragraphs before a new section's table of
   contents, is where it showed — a page with nothing on it.
76. **A hanging first line tabs to the paragraph's edge** — `MEASURED` (2026-11-28, 26.8.3.1,
   Liberation Serif 10 pt, `fo:margin-left="3cm" fo:text-indent="-1cm"`, so the first line
   starts at −1 cm and the others at 0, read back with `pdftotext -bbox`). `N<tab>W<tab>33`
   with one dotted right stop at 12 cm puts `W` at 0 and `33` against 12 cm; with a left stop of
   its own at −0.5 cm, `W` at −0.5; with one at +1 cm, `W` at 0 still. So left of the edge the
   edge is a left stop, in order with the paragraph's own. A table of contents in Word's shape
   is made of this — a section number hanging out, a tab, the entry's text at the edge where
   its later lines start, and a dotted tab to the page number: the Legislation Act 2003
   compilation's `toc 5` entries.
77. **A header's or footer's table is a table** — `MEASURED` (2026-11-28, 26.8.3.1, Liberation
   Serif 12 pt, A4 with 2 cm margins, a footer of one unstyled table, read back with
   `pdftotext -bbox`). Three equal columns of two rows put `20 Title R1` at 56.8, 217.4 and
   378.1 pt and `Left Mid Right` under them at the same x, 13.8 pt lower; five columns with
   `Title` spanning three of them put it at 153.2 and `R1`, after the covered cells, at 442.2.
   So the cells go where a body table's do — the columns' stated widths scaled to the table's
   width, a merged cell across what it spans, the padding inside — and a row is as tall as its
   tallest cell. The Legislation Act 2003 compilation's footer is such a table, two rows of
   page number, title and dates; set one cell under another it took twice its height from the
   body on every page. And a header table is drawn as a body one (2026-12-06, 26.8.3.1): a
   header of one row, `style:min-row-height="3cm"`, its cell filled red with a 1 pt border and
   no padding, on a 1 cm top margin with no header height or spacing — the fill runs from 29 to
   112 pt down and from 57 to 537 across, the whole text width, and `body` sets at 114.9, as
   `head` does 1.5 pt into the cell. The row is as tall as its style says, the fill covers the
   cell, and the body starts straight under it. The FedRAMP templates' running header is such
   a row: a dark blue band holding a white logo and light text, which drawn without its fill
   was white on white.
78. **A table of contents written here, through LibreOffice** — `MEASURED` (2026-11-29, 26.2
   pinned image, a three-heading document with `grind text contents`, converted to PDF and to
   `.fodt`). It is drawn as written: the title, each level's indent, the dotted leader up to a
   right-aligned page number. Saved again it is still a `text:table-of-content` with its name
   and `text:outline-level`; the entries keep their links and text, their automatic styles are
   renamed (`Cgrind1` → `P2`), the templates are rewritten for all ten levels naming
   `Contents_20_N` (styles the file then does not declare), every link gains
   `text:style-name="Internet_20_link"` and a `text:visited-style-name`, the index title a
   section style, and each heading's point bookmark becomes a `text:bookmark-start` before
   its text and a `text:bookmark-end` after it.
79. **A table of contents is not made again on opening** — `MEASURED` (2026-11-29, 26.2). The
   same document with one entry's page number changed from 2 to 9 by hand converted to a PDF
   showing 9: LibreOffice prints the entries the file holds.
80. **A page number is written as its page layout says** — `MEASURED` (2026-12-06, 26.8.3.1).
   A footer `text:page-number` on a master whose `style:page-layout-properties` carries
   `style:num-format="i"` prints `i`, `ii` on two pages; the same field with its own
   `style:num-format="A"` prints `A`, `B`. An empty or absent format is arabic. A table of
   contents writes each entry's page in its page's format.
81. **A zero-padded list number** — `MEASURED` (2026-12-12, 26.8.3.1). `style:num-format` is
   any string (rng:2164). A list level whose format is `001, 002, 003, ...` and which starts at 9
   numbers its items `009`, `010`; `0001, 0002, 0003, ...` gives `0009`, `00001, 00002, 00003,
   ...` gives `00009`. Past the width nothing is cut: from 999 the first format gives `999`,
   `1000`. `01, 02, 03, ...` pads to two the same way: `09`, `10`, and from 99, `99`, `100`.
   LibreOffice writes the two-digit string for Word's `decimalZero` and the other three for
   Word's custom formats (`doc/docx-format.md` §4.8).
82. **A font face's family is a list** — `SPEC`, `MEASURED` (2026-12-12, 26.8.3.1).
   `svg:font-family` is SVG's `font-family`, a comma-separated list of family names, quoted or
   not, and generic names. A paragraph set in a face declared `'Nowhere Face', monospace` prints
   in the machine's monospace face; `'Nowhere Face', 'Liberation Sans', serif` in Liberation
   Sans; `'Liberation Mono', 'Liberation Sans'` in Liberation Mono: the first family there is,
   a generic name meaning its kind of face. LibreOffice 7.3 writes such a list for text pasted
   from a web page (`'Droid Sans Mono', monospace, monospace`).
83. **A chapter field in a header, and how it shows a number** — `MEASURED` (2026-12-12,
   26.8.3.1, a 10 cm page with level-1 and level-2 headings, an outline numbering `1.` at level
   1 and `(1.2)` at level 2 — `style:num-prefix="("`, `style:num-suffix=")"`,
   `text:display-levels="2"` —, the same fields in header and footer). A **header** shows the
   heading in force at the top of the page: the last of the level or above before the page, or
   the page's first block when that is one — a page opening with a level-1 heading and then a
   level-2 one showed the level-1 heading in a level-2 field. A **footer** shows fact 43's last
   heading on the page. `text:display`: `name` is the text alone; `number` the outline label,
   prefix and suffix included, `(1.2)`; `number-and-name` the label, a space and the text,
   `(1.2) Alpha two`; `plain-number` the label without prefix and suffix, `1.2`;
   `plain-number-and-name` `1.2 Beta`. No `text:display` is `number-and-name`, no
   `text:outline-level` level 1.
84. **A header's fixed height** — `MEASURED` (2026-12-12, 26.8.3.1, a 15 cm page with a 15 mm
   top margin, 10 pt lines). `style:header-footer-properties` with `svg:height="23mm"`,
   `fo:margin-bottom="5mm"` and no `fo:min-height` starts the body 23 mm under the top margin,
   spacing included as with `fo:min-height` (fact 47), whether the header holds one line or
   eight; of eight one-line paragraphs the five that start inside the 18 mm box print and the
   three below it do not. The LibreOffice Thesis Template states its headers so.
85. **A label's character style** — `MEASURED` (2026-12-12, 26.8.3.1, 12 pt Liberation Serif
   headings, an outline level 1 `1.` with `text:style-name` naming a text style of
   `fo:font-size="48pt"` and `fo:color="#b2b2b2"`, label-alignment at 2 cm, a list tab at 2 cm).
   The label prints in that style, 48 pt grey, its text at the size and colour of the
   paragraph. The line is as tall as the label's: the heading took 55.2 pt rather than 13.8,
   label and text on one baseline. The label is 36 pt wide, past the 2 cm tab, so the text
   goes to the next default stop past the margin, 4.5 cm from the page margin. The same
   holds for `text:list-level-style-number`. The LibreOffice Thesis Template numbers its
   chapters so, at 96 pt.
86. **A numbered list made from scratch** — `MEASURED` (2026-12-13, 26.8.3.1, a new document
   driven with `.uno:DefaultNumbering`). One automatic `text:list-style` of ten
   `text:list-level-style-number`, every level `style:num-format="1" style:num-suffix="."` and
   no `text:display-levels` — a nested item is `1.`, never `1.1.` — with
   `text:style-name="Numbering_20_Symbols"`, the template of fact 21 and label-alignment places:
   `fo:margin-left` and the tab at a quarter inch times the level plus one, `fo:text-indent` a
   quarter inch back. The `text:list` carries the style's name (and an `xml:id`), a nested one
   no attributes, and an item neither number nor start value.
87. **Where numbering starts over** — `MEASURED` (2026-12-13, 26.8.3.1 and the pinned image,
   generated lists read with `pdftotext`). Every nested `text:list` starts over, one straight
   after another in the same item included, whether the two share a style or not; an outer
   item's count is not disturbed by what is nested in it, nor by bullets nested beside numbers.
   A nested list naming another style wears that one. Outer lists side by side each start over.
   `text:continue-numbering="true"` continues only the **last** outer list, and only when that
   has the same style: with a list of bullets or of another numbered style between them it
   counts from the start, paragraphs between or not. `text:start-value="0"` shows `0.`
88. **A level its list style leaves out** — `MEASURED` (2026-12-13, both again). It is numbered
   `1.` at fact 86's place — every level of an empty `text:list-style`, and the levels below the
   one a style of a single bullet declares. A list naming a style nobody declared shows no mark.
89. **A page's border frames its header, body and footer** — `MEASURED` (2026-12-15, 26.8.3.1,
   A4 with 2 cm margins, Liberation Serif 12 pt; `fo:border-top` 2 pt, the other sides 1 pt,
   `fo:padding-top` 1 cm and 0.5 cm on the others; read back with `pdftotext -bbox` and a
   144 dpi raster). `style:page-layout-properties`' `fo:border-*` is drawn just inside the
   margins: the top line from 56.7 to 58.7 pt, the left from 56.7 to 57.7, the bottom ending at
   785.2. The text starts its border and padding further in, 87.0 pt down and 71.9 pt across, and
   a header and a footer are inside the frame as well: a header's line took that place and the
   body followed it, and a footer's line ended at 770.0 pt, 1 pt and 0.5 cm above the frame's
   foot.
90. **An item that holds only a nested list, and a list that continues another** — `MEASURED`
   (2026-12-17, the pinned image, generated three-level lists `1.`/`1.1.`/`1.1.1.` read with
   `pdftotext`). An item holding nothing but a nested `text:list` counts as an item only where
   nothing came before it in its list (its nested item `1.1.`, the next item `2.`); after an item
   its nested list belongs to that item (`1.` then `1.1.`, the next item `2.`). Its
   `text:start-value` is ignored, the next item's number included. A list with
   `text:continue-numbering="true"` (fact 87's conditions) continues **every** level, not only
   the outermost: after `1.3.`, a heading outside the lists and such a list whose outer and middle
   items hold only the next level, its innermost item shows `1.3.1.`, a second-level item after it
   `1.4.` and a first-level one `2.`; a continued list opening at the second level shows `1.3.`
   after `1.2.`.
91. **A paragraph that names its style by the display name** — `MEASURED` (2026-12-17, the
   pinned image, a generated document converted to PDF and to `.fodt`). A `text:style-name` on a
   `text:p` or `text:h` that no `style:name` answers to finds the paragraph style whose
   `style:display-name` is that text exactly: `My Grey` takes `My_20_Grey`'s indent and size, and
   `My Plain` takes the style named `Other` that displays as it. An encoded form is not matched
   against display names (`My_20_Plain` finds nothing), and a name nothing answers to is
   `Standard`. Writer saves each found reference under the style's name, `Other` renamed after its
   display name (`My_20_Plain`). LibreOffice's own `Broken indent demo.odt` names its heading's
   style `R Section heading numbered` this way.
92. **How notes are numbered** — `MEASURED` (2026-12-17, the pinned image, generated documents
   whose stored citations were all `9` for footnotes and `7` for endnotes, read with `pdftotext`).
   Writer **counts every note itself** and shows none of the stored citations: per class, in
   document order. With no `text:notes-configuration`, footnotes are `1`, `2`, … and endnotes
   `i`, `ii`, …. A note whose `text:note-citation` has `text:label` shows that label (`*`) and
   takes **no number**: the next note goes on from the one before it. A `text:note-ref` with
   `text:reference-format="text"` shows its note's number as counted, not its own stored text.
   The configuration, per class: `style:num-format` (`a`, `I`); `text:start-value` counted
   **from 0** (`3` made the first footnote `d`, `1` the first endnote `II`); `style:num-prefix`
   and `style:num-suffix` only in front of the note (`(d)`), the citation in the text and a
   `text:note-ref` bare (`d`); `text:start-numbering-at="page"` starts again on every page (a
   footnote on page 2 was `1`). **Writer applies a `text:notes-configuration` only in a
   document that has an `office:master-styles`**, even an empty one: without one every
   configuration above was ignored and the defaults counted. Saved, every citation is the number
   counted (the stored `9`s came back `1`, `2`, `3`, `4`, the `7`s `i`, `ii`) and a label stays.
   Not measured: `text:start-numbering-at="chapter"`.
93. **What the word count counts of a note** — `MEASURED` (2026-12-18, the pinned image, three
   generated `.fodt` converted to `.odt`, `meta:document-statistic` read from `meta.xml`). The
   paragraph `One two three four five.` alone: 5 words, 24 characters, 20 not whitespace, 1
   paragraph. The same with a footnote citing `Alpha beta gamma.` after `five`: **8 words**,
   **42 characters**, 36 not whitespace, **2 paragraphs** — the note's text is counted, and its
   mark in the sentence is one character more (24 + 1 + 17). An endnote counted the same.
94. **The styles of a note the file says nothing about** — `MEASURED` (2026-12-18, the pinned
   image, generated `.fodt` with no `office:styles` converted to `.fodt`, and an HTML page with
   a footnote converted with Writer's HTML import). A note's `text:p` **with no
   `text:style-name`** comes back with `text:style-name="Footnote"` (an endnote's
   `"Endnote"`), and one naming `Footnote` that the file does not declare keeps the name. Either
   way Writer declares its built-in style in the saved file: `Footnote` and `Endnote` both
   `style:parent-style-name="Standard"` and `style:class="extra"`, `fo:margin-left="0.2362in"`
   and `fo:text-indent="-0.2362in"` (0.6 cm, hanging), `fo:font-size="10pt"`. It adds
   `Footnote Symbol` (no properties) and `Footnote anchor` (`style:text-position="super 58%"`) as
   the `text:notes-configuration`'s citation and citation-body styles (`Endnote Symbol` and
   `Endnote anchor` for endnotes, which also name `text:master-page-name="Endnote"`). A note
   the HTML import made has an automatic paragraph style whose parent is `Footnote`. So a note
   written as `<text:p text:style-name="Footnote">` with no definition is set as Writer's own
   footnotes are.
95. **`Preformatted Text` the file does not declare** — `MEASURED` (2026-12-19, the pinned
   image; a generated `.fodt` with no `office:styles` converted to PDF and to `.fodt`, and an
   HTML page with a `<pre>` converted with Writer's HTML import). Unlike a note's style
   (fact 94), Writer does **not** set an undeclared `Preformatted_20_Text` as its built-in: the
   paragraph comes out in the body's face (DejaVu Serif in the PDF), and the saved `.fodt` names
   it `Standard`, the style lost. A run with `fo:font-family="monospace"` in the same document
   comes out in DejaVu Sans Mono, so the generic family resolves. Writer's own, as its HTML
   import declares it: `style:name="Preformatted_20_Text"`,
   `style:display-name="Preformatted Text"`, parent `Standard`, `style:class="html"`,
   `fo:margin-top="0in"` and `fo:margin-bottom="0in"`, and the system's fixed-pitch face
   (`style:font-family-generic="modern"`, `style:font-pitch="fixed"`) at `fo:font-size="10pt"`.
   So a document wearing the style has to declare it to keep it, in look and in name.
96. **A line at least so tall** — `MEASURED` (2026-12-22, 26.8, Liberation Serif 12 pt, a 13.8 pt
   line). `style:line-height-at-least="0.9cm"` makes every line of the paragraph 25.5 pt, an empty
   paragraph's too, the extra **above** the text: the next paragraph's line follows 13.8 pt below.
   A line naturally taller (a 30 pt word) stays as it is. It and `fo:line-height` are one
   property to inheritance: a child stating either replaces its parent's, whichever that was,
   and `0cm`, `normal` or `100%` gives the natural line back. In one style that states both, the
   attribute written last wins; LibreOffice and Word's documents state one, and grind takes
   `fo:line-height`. `style:line-spacing="0.3cm"` adds 8.5 pt above and below every paragraph
   and between its lines; six of 7,000 collected documents use it, and grind does not read it.
97. **White space among a paragraph's words** — `SPEC` (Part 3 §6.1.2), `MEASURED` (2026-12-22,
   26.8, thirty generated paragraphs converted to text and to `.fodt`). A run of spaces, tabs
   and line ends in character data is one space, and none at the start of a paragraph, whether or
   not a `text:span`, `text:a` or bookmark stands inside the run; a paragraph wrapped over
   several lines of the file is one line of words. A field, a note, a picture, a comment, a
   `text:s`, `text:tab` or `text:line-break` ends the run: a space on either side of one is two
   spaces. The specification drops the space at a paragraph's end; LibreOffice keeps one, and
   writes it so, and grind keeps it. A field's cached value is taken as it is. No-break and
   ideographic spaces are characters like any other. A spreadsheet **cell's** text is taken as
   written, line ends and all: Calc collapses nothing.
98. **A box cut by a page break is closed on both pages** — `MEASURED` (2026-12-22, 26.8, sixteen
   generated cases on a page ten 13.8 pt lines tall, 2 pt borders and 8 pt padding). The last
   line on a page leaves room below it for the bottom padding and border, and the first line of
   the next page stands below the top ones: every boxed line starts 10 pt lower than a plain one
   would. That holds between two joined paragraphs as well — the box they share is closed at
   the foot of the page and opened again at the top of the next — and for a box that would
   otherwise fit whole but for its bottom border. The background of joined paragraphs runs
   through the space between them. A `double` border of a paragraph or a page has its outer
   line (the third width of `style:border-line-width`) outermost on all four sides, unlike a
   table cell's (fact 18), and its inner line stops at the inner lines across it. Not followed:
   a style stating only a border, or only padding, loses its parent's other half in Writer.
99. **How heading rows repeat** — `MEASURED` (2026-12-23, 26.8, some thirty generated tables on a
   page twelve 14 pt lines tall, cells without padding or border). The leading rows inside
   `table:table-header-rows` repeat together at the top of every page the table goes on over.
   Heading rows further down do not repeat, and Writer drops their mark when it saves. The
   heading rows move together, and are not left at the foot of a page: the first line of the row
   under them stays with them, or the whole of a row that keeps together. Of a table that is
   heading rows throughout, only the first repeats. Heading rows taller than a page together
   split as any row does and are not repeated; as tall as the page, they are, and one line of
   the row under them overflows each page. A row stating `fo:keep-together="always"` that is
   taller than a page splits, starting where it stands. A repeated heading cell that spans down
   out of the heading rows is drawn as one row tall. Not followed: Writer loses the rest of a
   row split under headings as tall as the page, and all but the first page of a one-row table
   whose only row is a heading taller than a page.
100. **How a table's width divides among its columns** — `MEASURED` (2026-12-23, 26.8, two dozen
   generated tables on an 18 cm text area). Where every column states
   `style:rel-column-width`, the shares are those, and `style:column-width` is ignored: 4 cm with
   `10000*` beside 4 cm with `30000*` came out 1 : 3, in a table 8 cm wide as in one as wide as
   the text. Where only some columns state a relative width, all come out equal. Without any, the
   shares are the fixed widths scaled to the table's width, and a column stating none is as
   narrow as the narrowest that does (2 cm, 6 cm and none gave 1 : 3 : 1). On saving, Writer
   states both on every column, the relative ones adding up to 65535. Not followed: a relative
   width of a few units (`1*` beside `3*`) comes out equal, as if too narrow to set.
101. **How cells are merged and split** — `MEASURED` (2026-12-23, 26.8, nine generated tables
   merged and split through the UNO API, one read from a file). A merge writes
   `table:number-columns-spanned` and `table:number-rows-spanned` on its top-left cell, which
   holds every merged cell's paragraphs in reading order, and an empty
   `table:covered-table-cell` at every other position. Splitting leaves the paragraphs in the
   first cell and an empty paragraph in each of the others. Rows and columns a merge covers
   from edge to edge are taken out of the table: 2×2 cells of a table two wide leave one row.
   Rows wholly of covered cells that a file already has are kept, and drawn no taller for them.
   Not followed: grind keeps such rows on a merge, so unmerging brings every cell back; and it
   leaves out cells that hold only an empty paragraph, which the API keeps.
102. **One border between two cells** — `MEASURED` (2026-12-23, 26.8, thirty-six pairs of cells
   that disagree about the border between them and ten mixed tables, read back as vector lines).
   Writer draws one of the two: the thicker, whatever its style; of two as thick, a `double` one
   over a single line; otherwise the lower cell's or the right one's, and dotted, dashed and solid
   count alike. It is decided for each stretch where two cells meet, so a cell over two columns
   can have two borders under it. The band between two rows (fact 18) is as thick as the thickest
   border anywhere in it, thinner ones lie at its top, and every cell of the row under it starts
   level, below the band; the borders under the last row likewise share one band. Where a page
   break parts two rows each draws its own.
   With `table:border-model="separating"` both borders are drawn, one after the other, and take
   room across the page too; without the attribute they collapse. Not followed: `separating` is
   drawn as collapsing.
103. **A cell over several rows, cut by a page break** — `MEASURED` (2026-12-23, 26.8, two tables).
   Each page's part is a closed box from the first of its rows there to the last, with its
   borders and padding all round. Its text fills the part on the page and goes on at the top of the
   part on the next, beside the rows that follow; what is left at the last of its rows makes
   that row taller, over a further page if need be. Not followed: under repeated heading rows
   Writer gives a row the room of the heading's border, grind that of the row above it.
104. **Rows and columns put into a table and taken out** — `MEASURED` (2026-12-23, 26.8,
   twenty-seven tables edited through the commands of Writer's Table menu). A new row or column
   copies the cells beside it — cell style, column spans, paragraph style, even a heading's kind —
   each with an empty paragraph, and as many are put in as are selected. A cell spanning the place
   grows. A new column is as wide as its neighbour and all are scaled to keep the table's width; a
   deleted column's width goes half to each neighbour, or all to the only one. Heading rows are a
   count that stays: a row above the heading becomes the heading and the old one no longer is, and
   once the heading is deleted the next row is one. A row put in below the heading copies its look and
   is none. Deleting the row a spanning cell starts in loses its text; deleting a later one
   shrinks it. The table goes with its last row, leaving a paragraph. "After" a cell spanning rows is
   after its first row.
   Not followed: a cell that goes on past a deleted row keeps its text; a heading row stays one, so
   a row above it is one too and a deleted one is gone; a row under the heading looks like the
   body row below it; "after" a spanning cell is after its last row; a new cell beside a heading or
   a list item is a plain paragraph; and equal columns stay equal when one is deleted.
14. **A line's trailing spaces hang past the margin** — `MEASURED` (2026-10-06, 26.8.1.1).
   Liberation Mono 10 pt (6 pt a cell) on a 63 pt measure: `aaaa bbbbb ccc` breaks after
   `bbbbb`, whose 60 pt fit and whose following space (to 66 pt) does not — the space stays on
   the line, past the margin, rather than taking `bbbbb` down with it.
7. **The oracle image's fonts are its own.** 26.2.5.2's (`sha256:adb88646…`) has no Liberation
   fonts: a document set in Liberation Serif comes out in **DejaVu Serif** (`pdffonts`), so line
   breaks and page breaks measured there are DejaVu's. 26.8.3.1's (`sha256:d0833cd0…`,
   2026-12-24) has Liberation Serif, Sans and Mono and OpenSymbol, and nothing else: the same
   document embeds Liberation Serif, `monospace` is Liberation Mono, and so is a face it does not
   have, Calibri among them. Loop G (`doc/pdf-export.md` §6) can compare a document set in
   Liberation there, and no other.

## 6. What the reader gets for free

Worth stating, because it is the return on the architecture and it means S4 is smaller than it
looks:

- **Tolerance.** `context::Ignore` swallows any unrecognised subtree, so the ten of sixteen
  `text-content` alternatives outside the scope line cost *no code at all* — not a match arm,
  not a skip list. That is §8's whole design, and it is why loop A can be pointed at Writer's
  corpus on the day the reader exists.
- **Whitespace.** `Context::text` defaults to a no-op, so pretty-printer indentation between
  elements is discarded without a pass. Only the paragraph contexts override it — which is
  exactly the set of elements that *should* collect character data.
- **Prefixes.** Dispatch is on `(uri, local-name)`, so a document using `ns0:` for the text
  namespace reads identically. Already true, already tested.
- **The diff.** R6's retain-and-splice is per-element and the element registry is the only
  spreadsheet-shaped part; a text document splices per `text:p`, which is what makes a `.fodt`
  live in git.

---

## 7. Sources

1. **ODF 1.4 Part 3** — `doc/OpenDocument-v1.4-schema.rng`, cited by line throughout.
2. **`doc/ods-format.md`** — §§1, 8, 8.1, 10 apply here unchanged and are not restated.
3. **LibreOffice** — as an oracle and a corpus, never as a source. §5 is where its
   observations will land, each cited `file:line`; §5a and §5b are the ones the loops have
   already measured, cited by the test that measures them.
