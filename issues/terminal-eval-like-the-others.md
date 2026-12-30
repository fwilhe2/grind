<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The terminal's `:eval` reads what the other clients read

## Problem

`:eval A1*2` is refused in the terminal: without a leading `=` the text is taken as ODF's stored spelling, in
which a cell is `[.A1]` (`cmd_eval`, `ui_tui/src/sheet/app.rs`). `:eval =A1*2` works. The Mac, Windows and the
browser accept both, through `grind_sheet::verbs::evaluated`.

Two smaller differences come from the same copy: a mistake's position is one less than the other clients
say, and an empty result reads `(empty)` rather than `nothing`. That `nothing` is not translated.

## Proposal

`cmd_eval` calls `verbs::evaluated`, and the terminal's own conversion goes.

## To do

- [ ] `cmd_eval` calls it, with a test of `eval A1*2`.
- [ ] `nothing` in `verbs::evaluated` goes through `tr!`.
- [ ] `show_value` in the terminal goes, if nothing else uses it.
- [ ] `CHANGELOG.md`, under *Fixes*.
