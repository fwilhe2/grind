<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Block quotes, rules and task lists in, out and typed

## Problem

The Markdown reader flattens what a README commonly uses (`text/src/commonmark/mod.rs`, "named
losses"): a block quote becomes plain paragraphs, a thematic break (`---`) is dropped, a task
list item (`- [ ] …`) is a bullet with `[ ]` as text, and a soft break becomes a space. None of
them can be typed either (`markdown::block_prefix` knows `#` and `- `).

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
- [ ] `commonmark/mod.rs` in and out; its "named losses" comment shrinks.
- [ ] Typed prefixes in `markdown::block_prefix`, with Enter on an empty quote or task item
      leaving it (`App::enter`).
- [ ] CLI verbs, `doc/cli-parity-text.md`, a line in `examples/sample-text.sh`.
- [ ] Every window and the terminal: shown and toggled; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`, the user guide (via `grind text`).

## Caveats

- Numbered lists are `issues/numbered-lists.md`.
- Each construct is independent; they can land one at a time.
