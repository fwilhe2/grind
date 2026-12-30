<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# SUM does not lose small amounts beside large ones

## Problem

`=SUM(1E16;1;-1E16)` gives 0 and should give 1. Ten times `0.1` do not add up to exactly 1 either. `SUM`, `SUMIF`,
`SUBTOTAL`, `AVERAGE`, the totals row and the database functions each add up plainly (`iter().sum()` in
`sheet/src/formula/funcs/` and `sheet/src/table_format.rs`), so each addition can lose a little and the losses pile up.

An empty sum is also written as `-0` (`doc/ods-format.md`, *Found in passing*).

## Proposal

One `sum` in the core that carries the lost part along and adds it at the end (Neumaier's version of Kahan's sum),
used wherever numbers are added up. It starts at 0, not at -0.

## To do

- [ ] Measure what LibreOffice answers for the examples above, for `SUM`, `AVERAGE` and `SUMPRODUCT`, and write it in
      `doc/ods-format.md`.
- [ ] The function, with tests against exact fractions.
- [ ] `SUM`, `SUMIF`, `SUMIFS`, `SUBTOTAL`, `AGGREGATE`, `AVERAGE`, the database functions, the totals row, the
      statistics and the sums in the status bar use it.
- [ ] The time for a large recalculation before and after (`doc/speed.md`).
- [ ] `CHANGELOG.md`, *Fixes*.

## Caveats

- `=A1+A2+A3` stays as it is: only a function sees all its numbers at once.
- An infinite value on the way must still give `#NUM!`, not a wrong number.
