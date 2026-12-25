<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Cell comments, links and validation are shown and kept

## Problem

Three things real spreadsheets carry have no place in grind's spreadsheet model:

- **Comments** on a cell (`office:annotation` in a `table:table-cell`). Done: read, kept, shown and
  edited in every client.
- **Hyperlinks** in a cell (`text:a` in the cell's paragraph). Read, kept, imported and set from the
  CLI; no window shows one.
- **Validation**: a cell restricted to a list, a range of numbers or dates
  (`table:content-validations`, `table:content-validation-name` on the cell; `doc/ods-format.md`
  mentions both only by name).

**From ODF** they survive a save untouched: an edited cell keeps its element and its annotation or
link (`sheet/src/model.rs`, the splice note; `doc/not-doing.md` §2, *Saving never makes an existing
file worse*). But no window shows the other two. A link is drawn as plain text, and a validated
cell accepts anything.

**From Excel** validations are dropped: `grind sheet import` counts each
(`xlsx/src/report.rs`, `Dropped::DataValidation`). The import corpus at X5 had 40 validations (`doc/xlsx-import.md`).

Validation has no row in `doc/not-doing.md`, so it is neither decided against nor planned.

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
- [ ] Links in every client: drawn as links, the address shown, opened with Ctrl+click after the
      address was shown; then adding and changing one.
- [ ] Validation: the same steps; xlsx `Dropped::DataValidation` gone; refusal on entry in
      `App::enter`, so every client and the CLI refuse the same way.
- [ ] `doc/cli-parity-sheet.md`, `doc/feature-matrix.md`, user guide via `grind text`,
      `CHANGELOG.md` per part.

## Caveats

- **Comments are not review.** Replies, resolving and threads are Excel's newer *threaded
  comments* and a collaboration feature, which `doc/server.md` §9 keeps out. A threaded comment
  imports as its first text, which is in its own part and not in `comments1.xml`
  (`doc/xlsx-format.md` §4.17). Comments in text documents are a separate question.
- **Validation is not protection.** Sheet protection is a separate feature and stays out.
- **The `HYPERLINK` function** is a formula and a separate decision (`doc/small-group.md`).
