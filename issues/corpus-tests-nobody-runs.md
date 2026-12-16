<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The corpus tests pass, and CI runs them

## Problem

Two tests over LibreOffice's own Writer documents fail on `main`. They need a checkout
(`GRIND_LO_CORPUS`) and skip without one, and `ci.yml`'s `corpus` job, which has one, runs neither
them nor `text/tests/loop_f.rs`, which passes. Counted on 2026-12-13, at f85b31b7; each has its own
cause.

1. **A page kept after an edit is not the page set from nothing.**
   `print/tests/incremental.rs`, `copied_pages_equal_drawn_ones_in_the_libreoffice_corpus`: page 2
   of `sw/qa/core/layout/data/inline-endnote-and-section.odt` after edit 5, which turns the last
   block but one into a heading. One document of 1,144: two paragraphs, the first citing an
   endnote. The cause is not known; the endnote is the suspect.
2. **A character no font has is blank on the screen and a box on paper.** The PDF draws a box for
   it (`print/src/pdf.rs`, `missing`); `print/src/raster.rs` draws the face's own glyph 0, which
   is empty in the fonts that were tried. Someone reading Chinese without a font for it sees an
   empty page in the window. `print/tests/screen_is_paper.rs`,
   `every_corpus_page_on_screen_is_its_page_in_the_pdf`: 21 documents of 1,149 differ, and 20 of
   them hold such characters. The last, `sw/qa/extras/htmlexport/data/URLs.odt`, shows a picture in
   another mean colour; it is a small one scaled up, so how each side resamples is the suspect.
   Since 2026-12-16 the screen draws the box too, and every corpus page agrees.

## Proposal

Fix each, then have the `corpus` job run the three, so the next one is found the day it lands.
The parts are independent and can land one at a time.

Decisions:

1. What a missing character looks like: the box, on the screen as on paper.
2. Where CI runs them. `screen_is_paper` takes about 12 to 15 minutes in a debug build here and
   `incremental` about 3; `loop_f` under one. A slow one can run weekly, or on a sample of
   documents.

## To do

- [x] `incremental`: find why the page is kept, fix it, and add a small document of our own with an
      endnote to the vendored half. The document has `ContinuousEndnotes`: the endnotes were set
      on the body's last page, which kept the body's key and was copied with them next time.
- [x] `raster.rs` draws the PDF's box for glyph 0, and the two share its shape; the same document
      with a missing character in the vendored half.
- [x] `URLs.odt`: the picture's mean colour explained, then fixed or the test's tolerance said to
      cover it. The screen puts a picture's corner on the nearest pixel and the PDF renderer
      does not: the test takes the PDF's mean a pixel either way as well.
- [ ] `ci.yml`: the three tests where decision 2 puts them.
- [x] `CHANGELOG.md`: missing characters shown as boxes.

## Caveats

- A corpus file is never special-cased by name.
- Drawing the characters, with a font from the machine, is another matter: these tests use only
  the fonts grind carries.
