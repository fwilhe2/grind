<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The arithmetic is checked against exact results, not only against LibreOffice

## Problem

Loop E compares generated formulas with LibreOffice and allows a relative difference of 1e-14. That misses a mistake
both programs make, and it never asks how far either is from the true answer. `MOD(1E17;3)` was wrong until somebody
tried it by hand (`mod-is-exact.md`).

The proofs (`doc/differential-fuzz.md`, part III) cover dates, column letters and moving references. They leave out
arithmetic, since "floats, whose right answer is LibreOffice's rather than a specification of ours".

## Proposal

Two checks, each for what it can really say:

- **Tests against exact fractions** for what has an exact answer: `+`, `-`, `*`, `/`, `MOD`, `QUOTIENT`, `ROUND` and its
  relatives, `SUM`, `AVERAGE`, `SUMPRODUCT`. Generated numbers, the exact result as a fraction, and a stated limit on
  the difference. For `MOD` of two whole numbers the limit is zero.
- **Proofs with Kani** where a rule is short: no function returns an infinite value or NaN as a number, `MOD` lies
  between zero and its divisor, and `=`, `<` and `>` never contradict each other.

## To do

- [ ] Choose how fractions are computed: a crate for tests only, its licence read first, or a few lines of our own.
- [ ] The tests, beside `sheet/src/properties.rs`, with many more cases in the weekly job.
- [ ] Try one Kani proof with floats and write down how long it takes. If it does not finish in minutes, say so in part
      III and stop there.
- [ ] A table in `doc/` of how exact each group of functions is, linked from the user guide.
- [ ] Each finding a named test.

## Caveats

- All of the arithmetic cannot be proved right. `SIN`, `LN` or `NORMSDIST` are approximations, for which one can only
  state how large the error gets, and that is measured rather than proved.
- After `mod-is-exact.md`, `sum-keeps-small-amounts.md` and `nearly-equal-numbers-are-equal.md`, or it reports what is
  known already.
