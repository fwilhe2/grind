<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A number format can show negative numbers in red

## Problem

Red negative numbers are common in accounts, and a file that has them is read, shown and saved
(`numfmt::Map`, `sheet/src/numfmt/mod.rs`). grind cannot make such a format: `numfmt::preset` has no word
for it, so neither `grind sheet format`, nor a script's `format(…)`, nor a window's format picker offers it.

A conditional-format rule draws the same picture, but it is a rule on a range and not part of the
format, and a script cannot write one (`doc/generator-spec.md` §7).

## Proposal

One more choice for the number, currency and percentage presets: negative numbers in red, with the minus sign
kept. It is written as the two-branch style LibreOffice writes, a `style:map` and a `fo:color`.

Decisions:

- **The sign stays.** Red alone says nothing to somebody who cannot tell the colour, or on a grey print.
- **Off unless asked for**, so no document changes.
- To decide: whether the windows' format pickers offer it at once, or the command line and scripts first.

## To do

- [ ] Decide the windows.
- [ ] Core: the preset, and `preset_params` reading it back, so a picker shows what a cell has.
- [ ] `grind sheet format --negative-red`, and `f.negative_red()` in a script.
- [ ] `doc/generator-spec.md` §4.6, `examples/sample-sheet.sh`, the parity file, the user guide, `CHANGELOG.md`.
- [ ] Tests: loop C keeps it, and a red negative made by LibreOffice is recognised as the preset.

## Caveats

- **One colour.** Other colours and brackets for negatives are other requests.
