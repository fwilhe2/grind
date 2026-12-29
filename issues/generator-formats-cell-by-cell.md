<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Formatting cell by cell in a script is not slow

## Problem

`grind build` slows down sharply when a script formats single cells. Five numbers a row, release build,
2026-12-29, one run each:

| Script | 5,000 rows | 10,000 rows |
|---|---|---|
| `s.push([…])`, no format | 0.3 s | 0.5 s |
| `s.push(row([…]).format("number"))` | 0.9 s | 2.7 s |
| `s.format(s.at(i, c), "number")` for each cell | 2.2 s | 14.2 s |

Twice the rows take six times as long in the last line. That is the script somebody writes when the data
says what each cell is. One `s.format("B:F", "number")` over 50,000 such rows took 3.7 s in all.

## Proposal

Find what grows, then fix it there. Nothing has been profiled yet. Two suspects:

- `decoration` in `build/src/sheet.rs` calls `App::set_format` once for each request, each an edit with an undo
  step of its own. Styles are already gathered first (`Layered`) and applied by runs of cells that agree.
- What the core stores a cell's format in, or notes about each edit, may cost more the more there is.

If it is the first, formats are gathered as styles are. If it is the second, the fix is the core's and helps
every client.

## To do

- [ ] Profile the third script and write the cause here.
- [ ] Fix it: twice the rows take about twice the time in all three.
- [ ] A test that holds it by counting edits or steps, not seconds.
- [ ] The figures in `doc/speed.md`; `CHANGELOG.md`.

## Caveats

- **The order of a script's formats still decides**: a later one over the same cells wins
  (`doc/generator-spec.md` §6).
