<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# How exact the arithmetic is

A cell holds a number in 64 bits: about sixteen digits, and in binary, so 0.1 is stored as the nearest number that can
be. "Exact" below means exact for the numbers *as they are stored*. **One rounding** is the nearest number that can be
stored, off by at most 1.1E-16 of the result.

Three rules decide everything else:

- Whole numbers up to 9,007,199,254,740,992 are stored exactly, and calculated with exactly.
- Two numbers a rounding error apart (less than 5E-15 of the smaller, `doc/ods-format.md` §4.9) are equal, and `+` and
  `-` give 0 where nothing else is left of them.
- A result too large to store is `#NUM!`.

| What | How far from the exact answer | Held by |
|---|---|---|
| `+`, `-` | one rounding, or 0 for a rounding error | exact fractions |
| `=`, `<`, `>` and their like | never contradict each other, nor `A1-B1=0` | generated pairs |
| `*`, `/` | one rounding | exact fractions |
| `MOD` of whole numbers | exact, one rounding where the divisor is too large for it | exact fractions |
| `MOD` with fractions | one rounding, or 0 for a rounding error | exact fractions |
| `QUOTIENT`, `ROUND`, `ROUNDUP`, `ROUNDDOWN`, `TRUNC` | the number is read to fifteen digits first, so 434.99999999999994 is 435; then right to the last digit | exact fractions |
| `SUM`, `AVERAGE` | two roundings, however many numbers, and a trace of the sizes added up (one part in 10³¹ times the square of how many) | exact fractions |
| `SUMPRODUCT` | one rounding for each product, and then as `SUM` | exact fractions |
| `VAR`, `STDEV`, `SUMSQ`, `CORREL`, `SLOPE`, `MMULT`, `NPV` and their like | not stated: a few roundings for each number, added up as `SUM` does | LibreOffice |
| `SQRT` | one rounding | the processor |
| `SIN`, `LN`, `EXP`, `^` and the other elementary functions | approximations, off by about one in the last digit stored; it differs between systems | LibreOffice |
| `NORMSDIST`, `GAMMALN`, `BETADIST` and the other distributions | approximations | LibreOffice |
| `IRR`, `RATE`, `XIRR` and what else is found by trying | as near as the search stops | LibreOffice |

*Exact fractions*: `sheet/src/properties/arithmetic.rs` generates numbers, works out the exact answer as a fraction and
holds grind's to the limit in this table; weekly with 100,000 cases (`doc/differential-fuzz.md` part II).
*LibreOffice*: loop E compares generated formulas to one part in 10¹⁴, which misses a mistake that both make.
