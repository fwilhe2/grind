<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The two GNOME windows share the dialogs they have in common

## Problem

`doc/suite.md` decided against a shared GTK crate because the two windows shared "three small copies"
that "are not yet a seam". There are nine now. A script that looks for the same twelve lines in two
places finds 782 lines that stand in both `ui_sheet_gtk/src` and `ui_text_gtk/src`, most of them here:

| File | Lines in common | Lines that differ |
|---|---|---|
| `main.rs` | 199 | the rest |
| `licences.rs` | 87 | 6 |
| `lint.rs` | 87 | 137 |
| `preferences.rs` | 83 | none |
| `code.rs` | 81 | 34 |
| `words.rs` | 75 | 2 |
| `report.rs` | 73 | none |
| `utility.rs`, `sibling.rs` | 54 | most of it |

A fix in one of these has to be remembered in the other, and no test says that it was. Two files are
already shared without a crate: the spreadsheet's `palette.rs` and the word processor's `print.rs`
are read by the other window through `#[path]`.

It is the largest copy in the repository: over all the code, 1.8 % of lines stand in a copy of twelve
lines or more.

## Proposal

Decision: **a crate, or `#[path]`.** Recommended: `#[path]`, as `palette.rs` and `print.rs` do it. It
needs no new crate, `doc/suite.md`'s decision stands, and the files that are the same but for a few
lines are most of the gain. The reason against a crate is brought up to date either way.

`preferences.rs`, `report.rs`, `licences.rs` and `words.rs` go first. `lint.rs` and `code.rs` follow
if what differs can be handed in. `main.rs` is left alone unless a piece of it has a name of its own.

## To do

- [ ] `preferences.rs` and `report.rs`: one file, read by both.
- [ ] `licences.rs` and `words.rs`: what differs becomes a constant or an argument.
- [ ] `lint.rs`, `code.rs`: read the differences; share, or write here why not.
- [ ] `main.rs`: which of the 199 lines are one thing (opening, closing, the title), and whether
      `core` or a shared file is their place.
- [ ] `--render-to` frames byte-identical before and after.
- [ ] `doc/suite.md`: the paragraph says what is shared, and how.

## Caveats

- Two crates that compile the same file each warn about what only the other uses. `palette.rs` and
  `print.rs` show how that is handled.
