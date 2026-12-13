<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Three corpus tests pass again, and CI runs them

## Problem

Three tests over LibreOffice's own Writer documents fail on `main`. They need a checkout
(`GRIND_LO_CORPUS`) and skip without one, and `ci.yml`'s `corpus` job, which has one, does not
run them. Counted on 2026-12-13, at f85b31b7; each has its own cause.

1. **A `.grind` text document loses five kinds of character formatting.** Superscript and
   subscript, small capitals, letter spacing, kerning and text case (`CharStyle`'s
   `text_position`, `font_variant`, `letter_spacing`, `letter_kerning`, `text_transform`) are in
   the model since November, and `text/src/projection/inline.rs` has no spelling for them. A `2`
   in superscript is written `x[2]{}` and comes back as `x2`, and `grind lint` says nothing of it.
   `text/tests/loop_f.rs` `the_corpus_projects`: 1,749 documents against a floor of 1,755; 40
   differ, every one of them in these properties.
2. **A page kept after an edit is not the page set from nothing.**
   `print/tests/incremental.rs`, `copied_pages_equal_drawn_ones_in_the_libreoffice_corpus`: page 2
   of `sw/qa/core/layout/data/inline-endnote-and-section.odt` after edit 5, which turns the last
   block but one into a heading. One document of 1,144: two paragraphs, the first citing an
   endnote. The cause is not known; the endnote is the suspect.
3. **A character no font has is blank on the screen and a box on paper.** The PDF draws a box for
   it (`print/src/pdf.rs`, `missing`); `print/src/raster.rs` draws the face's own glyph 0, which
   is empty in the fonts that were tried. Someone reading Chinese without a font for it sees an
   empty page in the window. `print/tests/screen_is_paper.rs`,
   `every_corpus_page_on_screen_is_its_page_in_the_pdf`: 21 documents of 1,149 differ, and 20 of
   them hold such characters. The last, `sw/qa/extras/htmlexport/data/URLs.odt`, shows a picture in
   another mean colour; it is a small one scaled up, so how each side resamples is the suspect.

## Proposal

Fix each, then have the `corpus` job run the three, so the next one is found the day it lands.
The parts are independent and can land one at a time; the first loses what someone wrote, so it
goes first.

Decisions:

1. How the five properties are spelled in the attribute form (`doc/projection-text.md`, the
   inline notation). `kerning` and the rest follow `CharStyle`'s names without their prefixes
   unless one reads badly; a superscript is worth a short spelling of its own only if the long one
   is bad to type.
2. What a missing character looks like: the box, on the screen as on paper.
3. Where CI runs them. `screen_is_paper` takes about 12 to 15 minutes in a debug build here and
   `incremental` about 3; `loop_f` under one. A slow one can run weekly, or on a sample of
   documents.

## To do

- [ ] Projection: the five properties written and read, `doc/projection-text.md` and
      `doc/projection-guide.md`; `the_corpus_projects` passes and its `FLOOR` goes up.
- [ ] The projection test compares `CharStyle` field by field, so a property added to the model
      without a spelling fails without a corpus.
- [ ] `incremental`: find why the page is kept, fix it, and add a small document of our own with an
      endnote to the vendored half.
- [ ] `raster.rs` draws the PDF's box for glyph 0, and the two share its shape; the same document
      with a missing character in the vendored half.
- [ ] `URLs.odt`: the picture's mean colour explained, then fixed or the test's tolerance said to
      cover it.
- [ ] `ci.yml`: the three tests where decision 3 puts them.
- [ ] `CHANGELOG.md`: formatting kept in `.grind` files, and missing characters shown as boxes.

## Caveats

- The floor is a ratchet: it is not lowered to make the test pass.
- A corpus file is never special-cased by name.
- Drawing the characters, with a font from the machine, is another matter: these tests use only
  the fonts grind carries.
