<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# MOD is right for large numbers

## Problem

`=MOD(1E17;3)` gives 0. The answer is 1, and 1E17 is stored exactly, so nothing excuses it. `modulo` in
`sheet/src/formula/funcs/math.rs` computes `a - b * (a / b).floor()`, and the division rounds.

## Proposal

Take the remainder with Rust's `%`, which is exact, and add the divisor when the signs differ, so that the result
keeps the sign of the divisor as §6.16.42 asks.

## To do

- [ ] Look at what LibreOffice answers for large operands and for `MOD(0.3;0.1)`, and write it in
      `doc/ods-format.md` §4.1.
- [ ] The fix, and tests: large operands, all four combinations of signs, a result of zero, fractions, and a divisor
      much larger than the number.
- [ ] Other functions that divide and round down (`QUOTIENT`, `GCD`, `LCM`, `EVEN`, `ISODD` and their like) looked at
      for the same mistake.
- [ ] `CHANGELOG.md`, *Fixes*.

## Caveats

- `MOD(0.3;0.1)` gives 0.1 and goes on doing so: the stored 0.3 is a little less than three times the stored 0.1.
  If LibreOffice gives 0 there, that is a decision of its own.
