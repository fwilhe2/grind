<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Typing in a large sheet answers at once

## Problem

An edit in a sheet of 50,000 formulas takes the core 74 ms on CI's machine, whether or not any formula reads the
cell (`doc/speed.md`), and several times that on a busy laptop. `commit_after` (`sheet/src/lib.rs`) calculates every
formula in the document again after each edit, and in the GNOME window that happens on the thread that draws
(`ui_sheet_gtk/src/grid.rs`).

Saving the same sheet takes 1.1 s, where opening it takes 0.25 s. It has not been profiled.

## Proposal

After an edit, calculate only the formulas that depend on it, directly or through others. `doc/not-doing.md` §2 left
this until whole-document recalculation felt slow; this is the measurement. The core already knows what reads a cell
(`RefIndex::dependents`, `sheet/src/graph.rs`), but the index is built anew after every change, so building it for
each edit could cost as much as it saves.

Decision: whether the index is kept up to date through edits, or something cheaper will do, such as giving an
edit no formula reads no recalculation at all.

## To do

- [x] Profile an edit and a save of the 50,000-row sheet: where the time goes.
- [x] Decide how the index lives through an edit.
- [x] An edit calculates what depends on it. What cannot be known from the text of a formula (`INDIRECT`, `OFFSET`,
      `NOW`, `RAND`) is always calculated.
- [x] A property test: after any sequence of edits, the values equal those of a full recalculation.
- [x] What the profile says about saving, done or its own issue: `issues/saving-a-large-sheet.md`.
- [ ] Lower limits in `print/examples/speed.rs`, new figures in `doc/speed.md`, a line in `CHANGELOG.md`.

## Caveats

- A wrong value is far worse than a slow one. In doubt a formula is calculated.
- A formula whose stored value came from a program that knows more functions stays as it is (`beyond_this_build`).
