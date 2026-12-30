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

Decided on 2026-12-30: **a remainder that is only a rounding error is 0**, as in LibreOffice, so `MOD(1;0.1)` stays 0
and `MOD(0.3;0.1)` becomes 0. Between whole numbers the remainder is exact, also where LibreOffice's is not: it gives
0 for `MOD(1E17;3)`.

## To do

- [ ] Look at what LibreOffice answers for large operands and for `MOD(0.3;0.1)`, and write it in
      `doc/ods-format.md` §4.1.
- [ ] The fix, and tests: large operands, all four combinations of signs, a result of zero, fractions, and a divisor
      much larger than the number.
- [ ] Other functions that divide and round down (`QUOTIENT`, `GCD`, `LCM`, `EVEN`, `ISODD` and their like) looked at
      for the same mistake.
- [ ] `CHANGELOG.md`, *Fixes*.

## Caveats

- Loop E compares with LibreOffice, which is wrong for large operands: a documented loosening, not a special case.
