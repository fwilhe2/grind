<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# An edited document is what it will be when opened again

## Problem

After an edit, the pages a window shows should be the pages the same document has once it is saved
and opened again. Where they differ, either the open document is wrong or saving changes the file.

`print/tests/incremental.rs` compares the pages set after each edit with the pages set from
nothing, both from the same open document, so it cannot see this. Holding each of its steps to the
document saved and opened again as well (an `if step.saved` beside its other assertions; the
input method's composition is never saved) found, on 2026-12-16, 66 of LibreOffice's Writer
documents apart. Fixed since: notes left at their old place (#130), a picture's look lost in a split
(#131), headings in a list saved outside it (#132) and restarting their numbers (#134), empty
cells losing their paragraph's style and bookmarks (#133), the continuous endnotes (#128).

With those, 11 were left, in four kinds:

1. **A page break made here is spaced otherwise once read back.** `set_page_break` sets
   `Block::page_break`; the writer spells it as an automatic style over the block's own (fact 58),
   which reads back as that style. A block with no style then wears `P1`, declared and with no
   parent, and print spaces it by `P1`'s margins (none) instead of grind's own for an unstyled
   paragraph (`paragraph_spacing`, `print/src/text/mod.rs`): the next lines move up 6 pt or more.
   `long` (the test's own document), `space.odt`, `fdo55939.odt`,
   `redline-notification-during-save.odt`, `tdf141957.odt`, `c2dfc5bd-….odt`.
2. **Splitting a heading that sits in a list** left the second half outside the list. Fixed: the
   second half wears a copy of the first's `ListMark` as an item of its own (`App::commit_split`).
   `tdf106541_noinheritChapterNumbering.odt` now agrees at every step; `empty-svg-family-name.odt`
   gets as far as kind 3.
3. **A nested item after an item made a heading** counted on in the open document (`2.1.1`) and
   from the start once read back (`1.1.1`). Measured (`doc/odt-format.md` §5c fact 90): Writer
   reads it as the open document shows it when the list written after the heading continues the
   one before. Fixed: the writer says so. `listformat.odt`, `tdf156105_percentSuffix.odt` and
   `empty-svg-family-name.odt` now agree at every step.
4. **A style named by its display name** (`text:style-name="R Section heading numbered"`, not a
   valid style name) was not found in the open document and was once written with its encoded
   name. Measured (`doc/odt-format.md` §5c fact 91): Writer finds it by display name. Fixed: the
   reader does too. `Broken indent demo.odt` now agrees at every step.

## Proposal

Fix each kind, then add the comparison to `incremental.rs` for good.

Decisions:

1. Kind 1: read a page break back as one, or space an automatic style with no named ancestor as
   an unstyled paragraph? Reading it back as `page_break` is the inverse of what the writer does,
   and `set_page_break(false)` treats such a style as a break already; it must not drop a property
   the model does not read when that paragraph is written again. Spacing it as unstyled changes
   `Resolved::declared`, which print reads in several places.
2. Kind 2: list marks follow a split and a join, as part of the action and its inverse.
3. Kind 3: which of the two LibreOffice shows, measured, before either is changed. Done: the
   open document's count, which a continued list keeps.

## To do

- [ ] Kind 1, decided and fixed, with a test of a page break set on an unstyled paragraph.
- [x] Kind 2: a split heading's second half in its list, undo included.
- [x] Kind 3: measured against LibreOffice, then fixed.
- [x] Kind 4: the open document finds a style by its display name as the reader of the saved one
      does, or neither does.
- [ ] `print/tests/incremental.rs` holds every saved step to the document opened again, over the
      vendored documents and the corpus. This is also a box of `issues/notes-in-the-core.md`.

## Caveats

- A save that is refused (`Error::WouldLose`) has nothing to compare; that is the refusal working.
