<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Block quotes, rules and task lists in, out and typed

## Problem

A Markdown file keeps its quotes, rules and task lists when grind saves it, but grind does not
understand them (`doc/markdown.md` §2, §3): a block quote reads as plain paragraphs, with the `>`
only in the kept source; a thematic break (`---`) is a paragraph in the style `Markdown Source`;
a task marker (`- [ ] …`) is a bullet with `[ ]` as a run of source. So none of them looks like
what it is, `grind text import-md` into an ODF document loses the quote and carries the other two
as source text, and none can be typed (`markdown::block_prefix` knows `#`, `- ` and `1. `).

## Proposal

Each construct gets a place in the block model, an ODF spelling that LibreOffice reads back
(loop C), a Markdown spelling, and a typed prefix:

- **Block quote**: `> ` at the start of a paragraph; nested quotes as depth.
- **Rule**: `---` alone on a line; whatever LibreOffice's own horizontal-line paragraph is,
  measured.
- **Task list item**: `- [ ] ` and `- [x] `; a checkbox the caret can toggle.

## To do

- [ ] Measure how LibreOffice writes and reads each (the Quotations style, the Horizontal Line
      style, a checkbox in a list item) and cite it in `doc/odt-format.md`; unmeasured is
      `UNVERIFIED`.
- [ ] Model and ODF writer for each; loop C keeps them.
- [ ] `commonmark/` in and out, the kept source (`doc/markdown.md` §3) still byte for byte; the
      opaque-constructs table there shrinks.
- [ ] Typed prefixes in `markdown::block_prefix`, with Enter on an empty quote or task item
      leaving it (`App::enter`).
- [ ] CLI verbs, `doc/cli-parity-text.md`, a line in `examples/sample-text.sh`.
- [ ] Every window and the terminal: shown and toggled; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`, the user guide (via `grind text`).

## Caveats

- Each construct is independent; they can land one at a time.
