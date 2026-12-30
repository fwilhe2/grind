<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Making paragraphs a heading does the same in every client

## Problem

A paragraph becomes a heading, body text or a title through `App::set_kind` and `App::set_style`, and each
client combines the two itself. For a selection of paragraphs wearing a document's own style, `Quotations`,
the answers differ:

| Client | Paragraphs changed | `Quotations` | `Title` |
|---|---|---|---|
| GTK (`set_kind`, `ui_text_gtk/src/main.rs`) | the caret's | kept | removed |
| Windows (`text_set_kind`, `ui_win32/src/win.rs`) | the caret's | kept | removed |
| Mac (`format`, `ui_mac/src/formatting.rs`) | all | kept | removed |
| Browser (`set_kind`, `ui_web/src/text/mod.rs`) | all | **lost** | removed |
| Terminal (`cmd_kind`, `ui_tui/src/text/app.rs`) | the caret's | kept | **stays on the heading** |

It is also up to two undo steps for each paragraph. `App::set_list` already does all of this right for lists,
and `grind_text::named_style_for` is the rule for the style; only Windows and `set_list` call it.

## Proposal

`App::set_kind` takes a range of blocks and the named style asked for, applies `named_style_for` to each
block, and is one undo step.

Decisions:

- **Every paragraph the selection touches changes**, as with a list.
- **A document's own style stays**; only `Title` and `Subtitle` are taken off.

## To do

- [ ] Core: `App::set_kind` over a range with a style, and tests for the table above and for one undo step.
- [ ] GTK, Windows, Mac, browser and terminal call it, and their own copies go, `OURS` in
      `ui_mac/src/text/format.rs` among them.
- [ ] `grind text kind` takes a range.
- [ ] `doc/cli-parity-text.md`, `CHANGELOG.md`, the user guide.

## Caveats

- A list item asked to be a list item again keeps its depth, as on the Mac today.
- `grind text kind` leaves a `Title` on today. Taking it off changes what a script gets, so the release note
  goes under *Breaking changes*.
