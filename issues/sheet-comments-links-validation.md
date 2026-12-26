<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Cell comments, links and validation are shown and kept

## Problem

Three things real spreadsheets carry have no place in grind's spreadsheet model:

- **Comments** on a cell (`office:annotation` in a `table:table-cell`). Done: read, kept, shown and
  edited in every client.
- **Hyperlinks** in a cell (`text:a` in the cell's paragraph). Done: read, kept, imported, shown,
  followed and edited in every client.
- **Validation**: a cell restricted to a list, a range of numbers or dates
  (`table:content-validations`, `table:content-validation-name` on the cell; `doc/ods-format.md`
  §3.11). Read, kept, imported, asked of what is typed, and set with `grind sheet validate`. Still
  open: the clients.

**From ODF** they survive a save untouched: an edited cell keeps its element and its annotation or
link (`sheet/src/model.rs`, the splice note; `doc/not-doing.md` §2, *Saving never makes an existing
file worse*). Every client says a refusal, but none offers a cell's list, shows its help text or sets
a rule, and the windows throw a refused entry away where the terminal keeps it in the editor.

## Proposal

Bring each into the model, read and written as ODF spells it, shown in every client, and imported
from `.xlsx`. Editing comes second.

Decisions:

- **Three parts, in this order: comments, links, validation.** Comments are the most common in
  files people share and the simplest to show. Each part lands whole (model, ODS, xlsx, CLI,
  clients) before the next starts; split this issue if a part grows.
- **Facts first.** Each element's attributes, and how LibreOffice writes and reads them, go into
  `doc/ods-format.md` with citations: an annotation's author, date and paragraphs, and whether
  it is shown; a link's `xlink:href` and its text; a validation's condition grammar (it is a
  formula-like string, so the grammar is measured and cited, `UNVERIFIED` until then). The xlsx
  side goes into `doc/xlsx-format.md`.
- **Comments**: a marker in the cell's corner in every client, the text on hover or selection,
  author and date. Then add, edit and delete. `grind sheet comment CELL [TEXT|--remove]`.
- **Links**: drawn as links; opened with the platform's usual gesture (Ctrl+click in the windows),
  with the address shown first. Then insert and edit, the way the text window does it
  (`App::link_span`). `grind sheet link CELL URL [TEXT]`.
- **Validation**: a list becomes a dropdown on the cell; an entry outside the rule is refused with
  the rule's own message, or warned about, as the file says. Then setting a rule, list and
  number range first. `grind sheet validate RANGE …`. A rule's condition is evaluated by the
  formula engine, not by a second parser.
- **R12 holds for links.** Following a link hands the address to the platform; grind fetches
  nothing.

## To do

- [x] Facts for comments: `doc/ods-format.md` §3.9 and `doc/xlsx-format.md` §4.17, measured against
      the pinned LibreOffice.
- [x] Facts for links and validations: `doc/ods-format.md` §3.10 and §3.11, `doc/xlsx-format.md`
      §4.18 and §4.19, measured the same way.
- [x] Comments in the core and the CLI: model, ODS read/write (splice), xlsx import (replies alone
      are `Dropped::Comment`), viewport (`Viewport::comment`), projection, `grind sheet comment`,
      loop C, samples line.
- [x] Comments in every client: a marker in the cell's corner and the text on hover or selection;
      then adding, editing and deleting.
- [x] Links in the core and the CLI: model (`Sheet::links`, dropped with the text they are on), ODS
      read/write (splice), xlsx import (`Dropped::Hyperlink` only where the cell holds no text),
      `Viewport::links`, projection, `grind sheet link`, loop C, samples line.
- [x] Links in every client: drawn as links, the address shown, followed with Ctrl+click; then adding
      and changing one.
- [x] Validation in the core and the CLI: model (`Sheet::validations`), ODS read/write (a pass of its
      own over the saved XML, `sheet/src/odf/validations.rs`), xlsx import (`Dropped::DataValidation`
      only where a formula will not translate), asked in `App::enter`, projection, `grind sheet
      validate`, loop C, samples line.
- [ ] Validation in every client: a cell's list as a dropdown (one function in the core gives the
      entries, sorted or none as the rule says), the help text of the selected cell, a refused entry
      kept in the editor; then setting a list and a number range.
- [ ] `doc/feature-matrix.md`, user guide via `grind text` and `CHANGELOG.md` for the clients.

## Caveats

- **Comments are not review.** Replies, resolving and threads are Excel's newer *threaded
  comments* and a collaboration feature, which `doc/server.md` §9 keeps out. A threaded comment
  imports as its first text, which is in its own part and not in `comments1.xml`
  (`doc/xlsx-format.md` §4.17). Comments in text documents are a separate question.
- **Validation is not protection.** Sheet protection is a separate feature and stays out.
- **The `HYPERLINK` function** is a formula and a separate decision (`doc/small-group.md`).
