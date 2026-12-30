<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Freeze and filter are switched on and off by the core

## Problem

Two commands that switch something on or off are decided again in GTK, the browser, Windows, the Mac and the
terminal:

- **Freeze**: with nothing frozen, freeze above and left of the cursor; otherwise unfreeze. Read
  `App::frozen`, choose, call `App::set_frozen`.
- **Filter**: with a filter, remove it; otherwise make one over the selection. Read `App::filter`, choose,
  call `Filter::over_selection` and `App::set_filter`.

They agree today. Freeze with the cursor in A1 does nothing and says nothing in the windows, and the
terminal says "unfrozen".

## Proposal

`verbs::toggle_freeze` and `verbs::toggle_filter` in `sheet/src/verbs.rs`, beside `freeze_first_row` and
`toggle_print_range`. Each answers what it did, so a client can say it.

## To do

- [ ] Both in the core, tested, with A1 answered by a sentence.
- [ ] Five clients call them; the Mac's `filter::range` and `filter::NAME` go.

## Caveats

- The terminal's `:freeze 2` takes a count and keeps calling `App::set_frozen`.
