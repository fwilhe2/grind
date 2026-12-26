<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The two longest drawing functions decide and draw at once

## Problem

`cli/tests/simplicity.rs` counts the functions of more than 200 lines and holds the longest one, so
none grows unnoticed. The two longest mix deciding what a cell looks like with drawing it, which
nothing can test without a window or a terminal:

| Function | Lines |
|---|---|
| `paint`, `ui_win32/src/sheet/draw.rs` | 1,048 |
| `draw`, `ui_tui/src/sheet/app.rs` | 741 |

Length alone is not the fault. `apply` in `sheet/src/action.rs` is one arm per action and `actions` in
the GTK windows a table, and they stay as they are.

## Proposal

Split `paint` and `draw` only while something else is done to them. What a cell looks like becomes a
function that returns it, the drawing one that takes it. `paint` is proved by byte-identical
`--render-to` frames, `draw` by the terminal shell's tests.

## To do

- [ ] `paint`, when a change touches it, and the ceilings in `cli/tests/simplicity.rs` with it.
- [ ] `draw`, the same.

## Caveats

- No behaviour changes in a commit that moves code, so a reviewer can read it as a move.
- `ui_win32/src/win.rs` waits for `windows-window-tested-in-ci.md`.
