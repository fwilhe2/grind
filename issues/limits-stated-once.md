<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The sheet's limits and the zoom range are stated once

## Problem

Numbers the core has, or should have, are written again in the clients:

- `MAX_ROWS` and `MAX_COLS` in `ui_tui/src/sheet/mod.rs` and `ui_web/src/sheet/mod.rs`, beside
  `grind_sheet::MAX_ROWS` and `MAX_COLS`.
- The spreadsheet's zoom range, 25 to 400 per cent: `ZOOM_RANGE` in GTK, typed out once in the browser and
  twice on Windows. Pages have theirs in `grind_print::strip::ZOOMS`.
- `MAX_LIST_DEPTH` in `ui_win32/src/win.rs` is 4, how many levels the Block Kind dialog offers, under the name
  of `grind_text::MAX_LIST_DEPTH`, which is 9 and how deep a list may go.

## Proposal

The clients use the core's sheet limits. The zoom range becomes a constant in `grind-sheet`. Windows' constant
gets a name that says what it is.

## To do

- [ ] The sheet limits in the terminal and the browser.
- [ ] The zoom range, in the core and in the three clients.
- [ ] Windows' constant.

## Caveats

- How far one zoom step goes differs by platform and stays so. The Mac zooms between stops of its own.
