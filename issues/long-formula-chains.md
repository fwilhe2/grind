<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A long chain of formulas never crashes grind

## Problem

In a column where each cell reads the one below it (`A1` is `=[.A2]+1`, `A2` is `=[.A3]+1`, and so
on), `grind sheet recalc` evaluates the first cell by evaluating the second inside it, and so on to
the end. If the column is long enough, the stack runs out and the program aborts.

The evaluator has a limit against this, `MAX_DEPTH` in `sheet/src/formula/eval.rs`, "so a
pathological document cannot take the stack with it". It is 4,096, and the stack is gone before
that. Measured on 2026-12-14 with release builds on x86-64 Linux:

| Chain | Native, 8 MB stack | WASI component, Wasmtime's default stack |
|---|---|---|
| 450 cells | works | works |
| 1,000 | works | crashes |
| 3,000 | works | crashes |
| 3,900 | **crashes** | crashes |

The native build was 0.6.3-dev (`10fbfe21`); nothing under `sheet/src/formula` has changed since. A
column in which each cell reads the one *above* it, like a running balance, worked at 5,000 cells,
because each cell finds the one before it done.

The windows share the evaluator, and a crash there would take unsaved work with it. That was not
tried, and neither was a debug build. Nor is the limit a good answer where the stack does hold: past
it, a cell that has a value becomes an error.

## Proposal

A chain of any length is recalculated to its right values, whatever the size of the stack.

Decisions:

1. **Evaluate what a cell reads before the cell, from a list on the heap**, rather than lower the
   limit. A lower one would refuse chains that work today, and no one number suits 8 MB, a browser
   and a WASI runtime.
2. **The limits on one formula's own nesting stay** (`MAX_NESTING` and `MAX_DEPTH` in
   `sheet/src/formula/parse.rs`): they bound a single formula, not a chain.

## To do

- [x] A failing test in `sheet/`: a chain of 100,000 cells, each reading the next, run on a thread
      with a small stack of a stated size. The same through a range (`SUM([.A2:.A3])`), a named
      expression, another sheet and an array formula.
- [x] Find every way one cell's evaluation starts another's, and what is known of a cell's
      references before it is evaluated.
- [x] Evaluate dependencies first. Cycles keep the error they have now.
- [x] References known only while evaluating (`INDIRECT`, `OFFSET`) may still recurse: give that
      path a limit that the smallest stack we ship on can hold, and test it.
- [x] `MAX_DEPTH` in `eval.rs` also stops a named expression defined by itself (`X` as `X+1`), which
      `visiting` never sees. Give that its own check, then remove the limit.
- [ ] Loop B over the LibreOffice checkout and loop E.
- [x] The time `recalc` takes on the corpus's large workbooks, before and after.
- [x] `doc/wasi.md` no longer asks for `-W max-wasm-stack`; `CHANGELOG.md`.

## Caveats

- `IF` and the other functions that skip an argument must not turn into an error, or into a cycle,
  because the skipped branch was evaluated first.
- The browser shell's stack is set to 8 MB (`.cargo/config.toml`), but the browser has a limit of its
  own. Its threshold was not measured.
- How LibreOffice computes such a chain was not measured. Its values are the oracle here, as
  everywhere.
