<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Numbers that differ only by a rounding error are equal

## Problem

`=0.1+0.2=0.3` is FALSE. LibreOffice says TRUE to `0.1*3=0.3` (`doc/ods-format.md`, *Found in passing*). grind also
disagrees with itself: conditional formats and accepted entries already allow for such errors, once each with a tolerance
of its own and now with one (`nearly` in `sheet/src/formula/value.rs`), and formulas do not (`compare` in
`sheet/src/formula/eval.rs`).

## Proposal

Decided on 2026-12-30: **TRUE, as in LibreOffice.** One function in the core says whether two numbers are the same,
and all three places use it. `<`, `<=`, `>`, `>=` and `<>` follow, so that no two of them contradict each other:
where `=` is TRUE, `<` is FALSE and `<=` is TRUE.

Also decided on 2026-12-30: **`+` and `-` give 0 where only a rounding error is left**, as LibreOffice does, so
`=0.1+0.2-0.3` is 0 and `A1-B1=0` agrees with `A1=B1`.

## To do

- [ ] Measure in LibreOffice: how close two numbers must be, for each comparison, and also near zero (`0.1+0.2-0.3=0`)
      and for large whole numbers. Write it in `doc/ods-format.md` before any code.
- [ ] Measure which functions compare the same way: `MATCH`, `VLOOKUP`, `XLOOKUP`, `COUNTIF`, `SWITCH`. They share
      `order` in `eval.rs`, and sorting and a binary search need a strict order.
- [ ] `+` and `-` give 0 for what is only a rounding error, by the same measure.
- [x] One function, with `same` and `near` deleted: `nearly`, within 2⁻⁴⁸.
- [ ] Tests for each comparison on either side of the limit, and loop E without a new exception.
- [ ] `CHANGELOG.md`, *Breaking changes*: a formula that compares, adds or subtracts such numbers can give another answer. User guide.

## Caveats

- "Nearly equal" does not carry over: a can equal b and b equal c while a does not equal c. That is why sorting must
  not use it.
