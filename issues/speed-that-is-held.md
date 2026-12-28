<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Typing, scrolling and starting stay fast

## Problem

Import and export are timed every week (`scripts/craft-corpus/`, `doc/craft-corpus.md`). What a person feels most is not: a
keystroke, the next screenful, a window that opens. The numbers for those are notes of one day
(`doc/page-model.md`, `doc/headless.md`), which also say that a page drawn from scratch misses a 16 ms frame. A
change that made each keystroke ten times slower would pass every check.

## Proposal

Time what the core does for each of these, on a small and a large document, and hold it.

Decisions:

- **The core is timed, not the windows**: an edit with its recalculation, a viewport, a page set again after a
  keystroke, a page's raster, the CLI's start. A window adds its own drawing, which is not measured here.
- **Limits come from a measurement**, not from a wish.
- **CI machines are noisy.** A push fails only on a slowdown no noise explains; the exact figures are a weekly
  report.

## To do

- [ ] Measure, on a small and a large spreadsheet and text document.
- [ ] The check that fails, and the report.
- [ ] What misses its limit today, each with an issue or a reason.
- [ ] A document with the figures, the machine and how to repeat them; `CLAUDE.md` names it.

## Caveats

- A limit that fails now and then teaches people to ignore it. In doubt it is a report.
- Out of scope: making anything faster, and timing the windows themselves.
