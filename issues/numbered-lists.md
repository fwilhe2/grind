<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Numbered lists: type them, import them, write them

## Problem

grind shows numbered lists but cannot make one. A list item is `BlockKind::ListItem { depth }`;
its label (`1.`, `2.a)`, `(iv)`) is derived on reading from the file's `text:list-style`
(`text/src/numbering.rs`, `doc/odt-format.md` §5c fact 15), and a list grind opens itself always
gets the writer's bullet style (`text/src/odf/write.rs`, `BULLETS`). So:

- Typing `1. ` at the start of a paragraph does nothing. `- `, `* ` and `+ ` start a bulleted
  item (`markdown::block_prefix`); `doc/delight.md` item 13 is built except for this.
- `grind text import-md` turns an ordered list into a bulleted one (`text/src/commonmark/mod.rs`,
  "named losses"), and the Markdown export writes every item as `- `, a numbered one included.
- No window, the terminal or the CLI can turn a bulleted list into a numbered one or back.

## Proposal

A list item can be numbered, and everything that makes or writes lists can say so:

- The model: whether a list grind makes is numbered. Either a field on `ListItem` or the list's
  style; which one is the first decision, weighed against `numbering.rs`'s `ListMark`, which
  already says which style an item read from a file belongs to.
- The writer: a numbered list style beside `BULLETS`, written only when a numbered list needs it
  (R3, R6), and valid against the schema (R2).
- Typing: `1. ` (and `1) `) at the start of a paragraph makes a numbered item.
- Markdown: an ordered list imports as one, keeping its start number, and exports as `1.`.
- The CLI: `grind text insert --list --numbered`, and a verb to switch a list between bullets and
  numbers (R9); then the same switch in every window and the terminal.

## To do

- [ ] Measure how LibreOffice writes a numbered list it makes from scratch (its list style and
      the `text:list` attributes) and cite it in `doc/odt-format.md` before any code. Anything
      not measured is `UNVERIFIED` and is not implemented.
- [ ] Decide where "numbered" lives in the model; write the decision into `doc/text-core.md`.
- [ ] Writer: the numbered list style; loop C (write → `soffice` → read back) keeps the numbers.
- [ ] `markdown::block_prefix`: `1. ` and `1) `; a test beside the `- ` one.
- [ ] `commonmark/mod.rs`: ordered lists in and out, the start number included; update its "named
      losses" doc comment.
- [ ] CLI verbs, `doc/cli-parity-text.md`, a line in `examples/sample-text.sh`.
- [ ] The switch in GNOME, Windows, Mac, the browser and the terminal; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`, the user guide (via `grind text`), and `doc/delight.md` item 13's status.

## Caveats

- Enter on an empty item already leaves the list (`App::enter`); that must hold for numbered
  items too, and numbering after the list ends must restart, not continue.
- `text:continue-numbering` and `text:continue-list` are read today; a list grind makes should
  not continue an unrelated list from the file by accident.
