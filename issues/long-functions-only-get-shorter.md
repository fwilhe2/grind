<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The longest functions only get shorter

## Problem

`doc/simplicity.md` phase 6 names four big files to split. Below the files, single functions have
grown past what anyone can hold in their head, and nothing notices when one grows further: clippy's
`too_many_lines` is allowed for the whole workspace (`Cargo.toml:71`), and
`cli/tests/simplicity.rs` counts modules, features and milestone tags only.

On 2026-12-25, of 9,163 functions 189 have more than 100 lines, 46 more than 200 and ten more than
400:

| Function | Lines |
|---|---|
| `run_sheet`, `cli/src/sheet.rs:27` | 1,970 |
| `run_text`, `cli/src/text.rs:145` | 1,140 |
| `paint`, `ui_win32/src/sheet/draw.rs:384` | 1,048 |
| `draw`, `ui_tui/src/sheet/app.rs:3657` | 734 |
| `actions`, `ui_sheet_gtk/src/main.rs:3340` | 517 |
| `structure`, `ui_mac/src/structure.rs:55` | 488 |
| `wrap_set`, `core/src/layout.rs:577` | 435 |
| `apply`, `sheet/src/action.rs:594` | 411 |

Length alone is not the fault. `apply` is one arm per action and `actions` a table, and both read
well. `run_sheet` holds the logic of its verbs in the arms, so none of it can be called or tested
without the command line, and two people adding a verb each edit the same function. `paint` and `draw`
mix deciding what a cell looks like with drawing it.

## Proposal

- **A ratchet first.** `cli/tests/simplicity.rs` counts the functions over 200 lines and the longest
  one, each equal to its ceiling, as it does for `pub mod`. Then no split is needed for its own sake,
  and none is undone.
- **`run_sheet` and `run_text` next**: one function per verb, moved and not rewritten, the `match`
  left as a table. This is the cheapest of them and carries the least risk, because `cli/tests/`
  runs the verbs.
- **`paint` and `draw` only while something else is done to them**, each proved by byte-identical
  `--render-to` frames.

`apply`, `actions` and `structure` stay as they are.

## To do

- [ ] The ratchet, and how it counts: text, as the other guards do, or `clippy.toml`'s
      `too-many-lines-threshold` set to the longest one and lowered.
- [ ] `run_sheet`: one function per verb, a commit per group of verbs.
- [ ] `run_text`: the same.
- [ ] `paint`, `draw`: when a change touches them; a line here on what was split out.
- [ ] `doc/simplicity.md` phase 6 names the ratchet.

## Caveats

- No behaviour changes in a commit that moves code, so a reviewer can read it as a move.
- `ui_win32/src/win.rs` waits for `windows-window-tested-in-ci.md`.
