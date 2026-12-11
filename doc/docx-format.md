<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# WordprocessingML, as measured

Clean-room notes on `.docx` for the Word import filter (`docx/`, crate `grind-docx`) — the
`doc/xlsx-format.md` of that filter, under the same rule: **every fact carries `MEASURED`,
`SPEC` or `UNVERIFIED`, and an `UNVERIFIED` fact may not be implemented.** A measurement names
the file and the command; a `SPEC` fact names the ECMA-376 section. LibreOffice is the oracle
(`soffice --headless --convert-to fodt`) and is never a source: nothing below was learned by
reading its code.

`doc/docx-import.md` is the plan these facts serve.

---

## 1. The package

### 1.1 Transitional — `MEASURED`

LibreOffice's own `.docx` (from `odtgen`'s `01-text-and-formatting.odt`, 2026-10-05) and every
Word-written file in `sw/qa/extras/ooxmlimport/data`:

| | URI |
|---|---|
| `w:` | `http://schemas.openxmlformats.org/wordprocessingml/2006/main` |
| `r:` | `http://schemas.openxmlformats.org/officeDocument/2006/relationships` |
| `wp:` | `http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing` |
| `a:` | `http://schemas.openxmlformats.org/drawingml/2006/main` |
| `pic:` | `http://schemas.openxmlformats.org/drawingml/2006/picture` |

The main part is found from `_rels/.rels` by the **same** relationship type a workbook's is
(`…/relationships/officeDocument`), so the type cannot tell the two apart: the main part's root
element does (`w:document` against `workbook`). `grind_xlsx::sniff` asks the same question
since this filter landed.

LibreOffice's minimal output declares fourteen namespaces on `w:document` and uses five.

### 1.2 Strict — `MEASURED`

From `sw/qa/extras/ooxmlexport/data/strict.docx` and the five other Strict files in that tree
(found by grepping `[Content_Types].xml` and `_rels/.rels` for `purl`), 2026-10-05:

| | URI |
|---|---|
| `w:` | `http://purl.oclc.org/ooxml/wordprocessingml/main` |
| `r:` | `http://purl.oclc.org/ooxml/officeDocument/relationships` |
| `wp:` | `http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing` |
| `a:` | `http://purl.oclc.org/ooxml/drawingml/main` |
| `pic:` | `http://purl.oclc.org/ooxml/drawingml/picture` |

Relationship types take the `…/ooxml/officeDocument/relationships/` prefix, as in a Strict
workbook; the package relationships and content types do not vary. `strict.docx`'s own
`_rels/.rels` mixes a Transitional core-properties type with Strict ones. The root carries
`w:conformance="strict"`. The DrawingML Strict URI is the first one this project measured —
no workbook it holds had a Strict theme — and `grind_ooxml::names` now recognises it for both
filters.

### 1.3 The parts — `MEASURED`

Relationship types from the main part in the first 400 Word documents of `sw/qa`, by count:
`styles` 395, `fontTable` 394, `settings` 393, `theme` 354, `webSettings` 323, `header` 211,
`footer` 199, `customXml` 162, `footnotes` 130, `numbering` 127, `endnotes` 127, `image` 82,
`hyperlink` 77, `chart` 21, `oleObject` 8, `comments` 6. Comments share their relationship
type with a workbook's.

### 1.4 Attributes are namespaced — `MEASURED`

Unlike SpreadsheetML, whose attributes are unprefixed (`<c r="A1" t="s">`), almost every
WordprocessingML attribute is in the `w:` namespace: `<w:sz w:val="24"/>`, `<w:pStyle
w:val="Heading1"/>`. DrawingML's are not (`<wp:extent cx="…" cy="…"/>`, `<a:latin
typeface="…"/>`). `docx/src/xml.rs` is the reader for each.

### 1.5 A part that stops being XML — `MEASURED`

`sw/qa/extras/ooxmlimport/data/math-malformed_xml.docx` closes `<m:t>` with `</m:sPre>`.
The oracle opens it. This filter keeps every block read before the damage and counts the rest
(`Dropped::Damaged`).

### 1.6 Files that are not Word documents — `MEASURED`

Four `.docx` in `sw/qa` are ODF text packages wearing the extension (`file` says
"OpenDocument Text": `odfimport/data/tdf76322_columnBreakInHeader.docx`,
`ooxmlexport/data/tdf171025_pageAfter.docx`, `tdf171038_pageAfter.docx`,
`uiwriter/data/tdf132596.docx`). Four are password-protected (CFB). Loop A″ counts both.

---

## 2. Text

### 2.1 `ST_OnOff` — `SPEC`

§17.17.4: `<w:b/>` is on; `w:val` of `0`, `false` or `off` is off; `1`, `true`, `on` are on.

### 2.2 Whitespace in `w:t` — `MEASURED`

`ooxmlimport/data/xml_space.docx` and `tdf108806.docx`, against the oracle, 2026-10-05:

- With `xml:space="preserve"`, tabs and spaces are kept as written, and a line ending in the
  character data (`tdf108806.docx` has a literal CRLF) is a **space**, not a line break — a
  break is `w:br`.
- Without it, every run of whitespace, tabs included, is one space. A `w:t` holding a single
  space between two words (`tdf124670.docx` writes every character in its own run) is kept,
  so the collapsing does not trim; the oracle drops a space left at the start of a line, which
  this filter does not imitate.

### 2.3 Fields — `MEASURED`

- A complex field (`w:fldChar begin` … `separate` … `end`) shows the runs between `separate`
  and `end`; the runs before `separate` are its instruction (`w:instrText`).
- **A paragraph mark inside an instruction is part of the instruction.**
  `ooxmlimport/data/tdf125038b.docx` spreads one `IF` instruction over two paragraphs; the
  oracle shows its result as one paragraph. This filter joins what such a paragraph shows to
  the next.
- `ASK` sets a bookmark and shows nothing: `n751017.docx`'s `ASK foo` has cached result `bar`
  inside the bookmark `foo`, and the oracle shows only the `REF` to it. `SET` is the same kind
  of field (§17.16.5.56, `SPEC`).
- `PAGE`, `NUMPAGES` and `SECTIONPAGES` become ODF's `text:page-number` / `text:page-count`.
  `HYPERLINK "url"` and `HYPERLINK \l "anchor"` become a link around the result. Every other
  field keeps its cached result as text, counted (`Dropped::Field`).

### 2.4 Page breaks — `SPEC`

`w:br w:type="page"` (§17.3.3.1) ends the page wherever it stands in a paragraph. ODF has no
break element inside a paragraph — a page starts at a paragraph, `fo:break-before="page"` — so
this filter splits the paragraph at the break.

**A break after everything else — `MEASURED`.** A gov.uk letter template (2026-11-17, not
vendored) ends its body with `<w:r><w:t/></w:r><w:r><w:br w:type="page"/></w:r>`: nothing
visible follows the break, and no block either. The oracle prints two pages, the second holding
only the paragraph mark. This filter likewise gives the body an empty paragraph after such a
break, with the same paragraph properties, starting a page. A header, a note or a comment has
no page to start, and gets none.

### 2.5 Footnote marks — `MEASURED`

`ooxmlimport/data/tdf129912.docx`: a reference with `w:customMarkFollows="1"` is followed by
the mark itself — a `w:sym` there — and takes **no number**: the next ordinary footnote is 1.
The custom mark becomes the citation (`text:note-citation text:label`).

**How notes count** — `MEASURED`. `word/settings.xml` can state each kind's numbering
format: `<w:endnotePr><w:numFmt w:val="decimal"/>`, and the same under `w:footnotePr`.
`ooxmlimport/data/tdf129659.docx` states decimal for its endnotes. LibreOffice and Euro-Office
both cite them `1` and `2`, not the lower-case Roman numerals Word uses when nothing is stated.
This filter counts each kind in its stated format, or else in decimal for footnotes and
lower-case Roman for endnotes. As for list labels (§4), a format with no spelling here counts in
decimal.

The same file also states `w:endnotePr` in its `w:sectPr`, with the same value. Which one wins
when the section and the settings differ is `UNVERIFIED`, and the section's is not read.

### 2.6 A document ends in a paragraph — `MEASURED`

The oracle, reading this filter's ODF of `ooxmlimport/data/table_width.docx` (whose body ends in
a table) and of `math-malformed_xml.docx` (whose body, after the damage, holds nothing), adds an
empty paragraph at the end of each; Word, for its part, never ends a document in a table. This
filter writes that paragraph itself, so the document the oracle reads back is the one written.

### 2.7 Comments — `MEASURED`

`ooxmlexport/data/CommentDone.docx`: a comment is `w:commentRangeStart`/`w:commentRangeEnd` around
the text and a `w:commentReference` after it, with the comment itself — author, date, paragraphs
— in `word/comments.xml`. This filter writes an `office:annotation` named after the comment at
the start and an `office:annotation-end` at the end; the oracle, saving our ODF of the file back
to Word, writes the same comments with the same paragraphs. An annotation holds only paragraphs
and lists (rng:7787), so a table in a comment gives up its grid and keeps its text.

### 2.8 Tracked changes — `MEASURED`

`ooxmlexport/data/n830205.docx` (32 insertions, 309 deletions — most of the latter on paragraph
marks, `w:pPr/w:rPr/w:del`, which this filter does not carry): an insertion inside a paragraph
becomes ODF's `text:change-start` … `text:change-end` around the text, a deletion a
`text:change` mark with the deleted text in its `text:changed-region`, all regions in
`text:tracked-changes` ahead of the body (rng:15730). The oracle, saving our ODF back to Word,
writes 29 insertions and 77 deletions — tracked changes still, merged where adjacent. In
`grind_text` the marks are kept runs and the deleted text is not shown: the document reads as
with every change accepted, and a save keeps the history. `office:change-info` requires a
`dc:date` (rng:7652); a change Word did not date gets the epoch.

---

### 2.9 Endnotes follow the text — `MEASURED`

Word sets endnotes after the last line of the document, not on a page of their own, and
LibreOffice's import says so: the ODT it writes of a Word document carries `ContinuousEndnotes`
true (`doc/odt-format.md` §5c fact 69). This filter writes the same item when the document has
an endnote.

## 3. Paragraphs and styles

### 3.1 `start` and `end` — `MEASURED`

LibreOffice writes the second edition's `w:ind w:start="…" w:end="…"` and `w:jc w:val="end"`
(seen in its own `.docx`, §1.1's file), where Word writes `w:left`/`w:right`/`right`. Both are
read; `start`/`end` are taken as left/right since bidirectional layout is out of scope
(`doc/text-layout.md`).

### 3.2 Headings — `MEASURED`

A paragraph is a heading when `w:outlineLvl` (0–8; 9 is body text, §17.3.1.20 `SPEC`) is stated
on it or anywhere up its style's `w:basedOn` chain. A style *named* `heading 1` that states no
level is **not** one: `ooxmlimport/data/tdf104167.docx`'s style `12` is called `heading 1`, has
no `w:outlineLvl`, and the oracle reads its paragraph as a paragraph. Word's own saves write the
level into every heading style (seen in every Word document in the corpus with headings that
this filter reads as headings), so the name is never needed.

**An `w:outlineLvl` outside 0–9 is ignored, not body text** — `MEASURED`.
`sw/qa/extras/ooxmlexport/data/tdf143692_outlineLevelTortureTest.docx`: the style
`illegal-3Heading1` states `-3` over `Heading1`, a paragraph in `Heading1` states `-2` directly,
and `illegal25CN3` states `25` over a style at level 2. LibreOffice and Euro-Office both read
the first two as level-1 headings and the third as a level-3 one. LibreOffice's test for the file
says so in its comments: "illegal value is ignored, so inherit from Heading 1", "illegal does not
mean body level, it means inherit from style" (`sw/qa/extras/ooxmlexport/ooxmlexport16.cxx:364`, `:368`).
So the level is the nearest *legal* one, stated on the paragraph or up the style chain.

### 3.3 The defaults when there are none — `MEASURED`

A document with no styles part at all, converted by the oracle (a hand-made one-table
document, 2026-10-06): the default paragraph style is 11-point Calibri. This filter states the
same, since ODF leaves an unstated default to the reader (and LibreOffice's ODF default is 12).
Word's own behaviour with no styles part was not measured.

### 3.4 Tab stops — `SPEC`

§17.3.1.37: a tab stop's `w:pos` is measured from the page's text margin. ODF's
`style:tab-stop/@style:position` is measured from the paragraph's left indent (ODF 1.4 Part 3
§17.8). This filter subtracts the paragraph's resolved left indent, and drops a stop that would
fall before it.

---

## 4. Numbering

### 4.1 The indirection — `SPEC`

§17.9: a paragraph names a `w:num` by `w:numId`; the `w:num` names a `w:abstractNum`, may
replace any of its levels (`w:lvlOverride/w:lvl`) and restart any count
(`w:lvlOverride/w:startOverride`). `w:numId="0"` is "no numbering", stated (§17.9.18).

### 4.2 Two `numId`s, one abstract — `UNVERIFIED`

Whether Word counts on across two `w:num`s that share an abstract definition, absent an
override. Not implemented: each `numId` is its own list, continued across interruptions with
`text:continue-list`.

### 4.3 Bullets in symbol fonts — `MEASURED`

`numbering.xml` in LibreOffice's own `.docx` and in Word's: a bullet level's `w:lvlText` is very
often a private-use code point in *Symbol* (`U+F0B7`, the round bullet) or *Wingdings*
(`U+F0A7`, the square), drawn in that font. In any other font it is nothing. This filter maps
the handful seen (`U+F0B7`, `U+F06C` → •; `o` → ◦; `U+F0A7`, `U+F06E`, `U+F0A8` → ▪; `U+F0D8` →
➢; `U+F0FC` → ✓; `U+F076` → ❖; `U+F0A1` → ○) and any other private-use bullet to •.

The same glyphs are as often written as the font's low character: Word's PDF of `[MS-DOCX]`
(§3.5's) draws a level whose `w:lvlText` is `§` in Wingdings as a small square, with Wingdings
embedded — its glyph for `0xA7`, which `U+F0A7` names. In Symbol, Wingdings and Webdings a
`w:lvlText` character from `U+0020` to `U+00FF` is read as the one `U+F000` above it, then
mapped as above; in any other font it is itself.

### 4.4 A style's numbering resolves in halves — `MEASURED`

`sw/qa/extras/uiwriter/data/tdf76817.docx`: the `Heading2` style states `w:numPr` with only
`w:ilvl="1"`; its `w:numId` comes from `Heading1`, the style it is based on. The oracle numbers
its paragraphs `1.1` and `2.1`. So `w:numId` and `w:ilvl` are each taken from the nearest style
that states *it*, not from the nearest that states either. A level stated nowhere is the one
whose `w:lvl/w:pStyle` names the paragraph's style (§17.9.24, `SPEC`), else the first.

### 4.5 Numbered headings — `MEASURED`

The same file, converted by the oracle to text: `1 Should be 1`, `1.1 Should be 1.1`. This
filter writes the list that numbers the headings — the one most of them are numbered by, every
one of them at the list level of its outline level — as ODF's `text:outline-style`, and the
oracle's text of *our* ODF reads the same. A heading at a numbered level that Word left
unnumbered is written `text:is-list-header="true"`.

### 4.6 Body level stops the headings' numbering — `MEASURED`

A paragraph style can inherit a heading style's numbering through `w:basedOn` and still state
body level, `w:outlineLvl w:val="9"`:
- `tdf143692_outlineLevelTortureTest.docx`'s `noInheritCN3`, over `ListParagraph`, which
  states list 18 and level 2;
- `tdf154319-ToC_with_s_and_d.docx`'s `TOCHeading` ("Contents"), over the numbered `Heading1`.

Neither states a `w:numPr` of its own. LibreOffice and Euro-Office both read such a paragraph
as a plain paragraph, neither heading nor list item. So when a style's nearest legal level is 9
and the style its `w:numId` comes from is a heading, the style gives no numbering at all.
Numbering stated on the paragraph itself still counts.

### 4.7 The tab after a label goes to the paragraph's indent — `MEASURED`

FedRAMP's SAR template (2026-12-06, 26.8.3.1): a bullet level with `w:ind w:left="720"
w:hanging="360"` and no `w:tabs`, used by paragraphs stating `w:ind w:left="426"
w:hanging="360"`. The oracle's own import writes the level with no
`text:list-tab-stop-position` and the paragraph with `fo:margin-left="0.2957in"`, and its PDF
starts each item's text at 426 twips, wrapped lines under it: Word's hanging indent is where
the label's tab stops. This filter writes every level without a tab stop, so the text goes to
the paragraph's indent, whichever states it (`doc/odt-format.md` §5c fact 48). A level's own
`w:tabs` is not read.

Inheritance without body level is unchanged: `tdf141966_chapterNumberTortureTest.docx`'s
`InheritOnly42` states no `w:numPr` and is numbered, "2nd.ii in MS Word 2010/2016"
(`ooxmlexport16.cxx:332`). Whether body level stops numbering inherited from a style that is *not* a heading is
`UNVERIFIED`: no corpus document has one.

---

## 5. Sections and the page

### 5.1 The page when none is stated — `MEASURED`

The same styleless document as §3.3: the oracle sets it on US Letter with one-inch margins.

### 5.2 Header distance — `MEASURED`

`ooxmlimport/data/text-copy.docx` (`w:top="2574" w:header="1985"`), against the oracle: the ODF
page's `fo:margin-top` is `w:header` (1.3783 in), and the header's `fo:min-height` is `w:top −
w:header` (0.4091 in). The oracle adds spacing of its own below the header with
`style:dynamic-spacing`; this filter writes none.

### 5.3 The paragraph that closes a section — `MEASURED`

`ooxmlimport/data/unbalanced-columns-compat.docx`: an empty paragraph holding nothing but a
`w:sectPr`, followed by a `continuous` section, is not a paragraph in the oracle's document. Nor
is it before a section that starts a new page (2026-11-28, LibreOffice 26.8.3.1): hand-made
documents of two sections — the second `nextPage` and `continuous`, its page the first's or a
different one, the closing paragraph styled, kept with the next, with `w:titlePg` either side —
all come back from `soffice --convert-to fodt` as two paragraphs, and so does the Legislation Act
2003 compilation on legislation.gov.au, whose three empty kept-with-next paragraphs before such a
paragraph would otherwise push the table of contents a page on. Two counter-examples bound the
rule: `text-copy.docx` and `tdf103931.docx`, where such a paragraph is the *whole* of its
section, keep it. This filter drops it whenever its section has other blocks; loop D″ agrees
with the oracle on the same documents either way.

### 5.4 Pages per section, and their marginals — `MEASURED`

`sw/qa/extras/uiwriter/data/tdf168157.docx` has an A4 section and a Letter one. The oracle's PDF
of the document and its PDF of *this filter's* ODF of it have the same page sizes, page by page:
each distinct section page is a master page, started by its section's first paragraph.

A hand-made document with a default and an even-page footer and `w:evenAndOddHeaders` (2026-10-06):
the oracle prints `ODD`, `EVEN`, `ODD` on three pages, from the `.docx` and from our ODF alike —
the even variant is ODF's `style:footer-left`. Without the setting Word shows no even variant
(§17.10.1, `SPEC`), and neither does a first-page variant without `w:titlePg`, so neither is a
loss. A section with no reference of a kind shows the previous section's (§17.10.5, `SPEC`);
where no section before it named one, a first-page variant under `w:titlePg` and an even-page
one under `w:evenAndOddHeaders` are blank rather than the default (same clause): a title page
shows no running header. Blank is one empty line — `MEASURED` 2026-12-06 (26.8.3.1, hand-made
documents with `w:top="0" w:header="0"` and a default header of one or three lines): under
`w:titlePg` the body starts at 15.9 pt either way, where a one-line header puts it and a
three-line one at 42.8 pt. `w:pgNumType w:start` numbers the section's first page so
(§17.6.12, `SPEC`): `style:page-number` on its first block, which names its master page for it;
the oracle writes the same for FedRAMP's SSP template (`w:start="0"` → `style:page-number="0"`).

The schema allows a left or first-page variant only after the default one (rng:12140); a
document with only a first-page header gets a default `style:header style:display="false"`.

---

## 6. Tables

### 6.1 Merges — `SPEC`

`w:gridSpan` (§17.4.17) spans grid columns; `w:vMerge w:val="restart"` (§17.4.85) starts a
vertical merge and a `w:vMerge` with no value continues the one above. A row may skip grid
columns at either end (`w:gridBefore`, `w:gridAfter`).

### 6.2 Cell margins when none are stated — `MEASURED`

§3.3's document: the oracle pads a cell 0.075 in (108 twips) left and right, and nothing above
and below.

### 6.3 Floating tables — `MEASURED`

A table with `w:tblpPr` is converted by the oracle into a table inside a frame; thirteen of
`ooxmlimport/data`'s documents have one. This filter keeps it as a table in the flow and counts
the position (`Dropped::Frame`).

### 6.4 A table style's paragraph spacing — `MEASURED`

A table style's `w:pPr` (§17.7.6) reaches the paragraphs in its cells. Measured 2026-10-29 on the
pinned oracle with three one-column tables on a style stating `w:spacing w:after="0" w:line="240"`,
over document defaults of `w:after="200" w:line="276"`: a cell paragraph in `Normal`, which states
no spacing, is set single-spaced with nothing after (12.15 pt apart at 10 pt); one whose style
states `w:after="400"` keeps its 20 pt after and still takes the table style's single line; one
whose style states `w:after="200"` — the defaults' own value — keeps its 10 pt. Attribute by
attribute, the table style's spacing is under the paragraph's style chain and over the document
defaults. Only spacing was measured.

### 6.5 Rows and cells inside content controls — `SPEC`

A `w:sdt` can stand where a row or a cell would: between `w:tbl` and `w:tr`, and between `w:tr`
and `w:tc` (§17.5.2, the row- and cell-level structured document tags). Their `w:sdtContent`
holds rows or cells, and can hold further `w:sdt`. A repeating section does this: in
`ooxmlimport/data/tdf168567.docx`, a `w15:repeatingSection` control holds a
`w15:repeatingSectionItem` control, which holds the row. This filter reads the rows and cells
through any depth of them.

## 7. Pictures

### 7.1 A cropped picture — `SPEC`, `MEASURED`

`a:srcRect` in a picture's `a:blipFill` (ECMA-376 Part 1 §20.1.8.55) gives each edge of the part
shown as an offset from the picture's own edge, as a fraction of its width or height: positive
cuts, negative adds room. Strict spells the fraction `12.5%` (`ST_Percentage`, §22.9.2.9);
every cropped picture in the corpus spells it as Transitional does, an integer in thousandths
of a percent (`l="18918"`), and an empty `<a:srcRect/>` (143 of the 146 seen) cuts nothing.
LibreOffice 26.8.2.2 drew `l="25000" r="25000"` on a picture striped blue, red and green in
quarters, half and quarter as the red alone across the 4 cm frame, and `r="-25000"` as the
whole picture in 3.2 cm of it — four fifths — with the rest empty. ODF's `fo:clip` says the
same in lengths of the picture's own size (`doc/odt-format.md` §5c fact 64), so the fraction
is written as that length; a picture whose own size is not known there is written uncut.

### 7.2 A picture the text runs through — `SPEC`, `MEASURED`

A `wp:anchor` (§20.4.2.3) with `wp:wrapNone` (§20.4.2.15) takes no room; `wp:positionH` and
`wp:positionV` (§20.4.2.10, §20.4.2.11) place it from the box `relativeFrom` names
(`ST_RelFromH`, `ST_RelFromV`, §20.4.3.4–5) by a `wp:posOffset` in EMU or a `wp:align`.
Measured in LibreOffice 26.8.2.2 with a 2 × 1 cm picture on A4 with 2 cm margins: across,
`margin` and `column` are the text area (`posOffset` 1 cm at 3.01 cm, `center` at 9.50, `right`
ending at 19.00) and `page` the paper (3 cm at 3.01, `left` at 0); down, `paragraph` is the top
of the paragraph holding the anchor (0.5 cm under its top, at 2.97), `margin` the top margin
(`top` at 1.99, 2 cm at 3.99) and `page` the paper (5 cm at 4.99, `bottom` ending at 29.71); the
paragraphs around stood where they would without it. In a header, `page` both ways put it at
1.00, 0.99 cm. These are ODF's `paragraph`, `page-content` and `page` relations of a
`style:wrap="run-through"` frame anchored to its paragraph (`doc/odt-format.md` §5c fact 63).
Not carried: any other wrap — the text flows round those, which the text model cannot — and
the other boxes (`character`, `line`, `leftMargin`, `insideMargin`, …), each still counted as
a floating picture's position.
