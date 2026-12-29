<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# ARABIC reads a Roman numeral

## Problem

`=ARABIC("MCMIII")` shows `#NAME?`. grind has `ROMAN` (`sheet/src/formula/funcs/convert.rs`) and not its
reverse. The formula is kept, and LibreOffice calculates it.

## Proposal

`ARABIC` as Part 4 §6.19.2 defines it: upper and lower case, a smaller numeral left of a larger one
subtracted, and 0 for an empty string.

## To do

- [ ] Samples from the oracle (`scripts/function-samples.sh`): each level of `ROMAN`, lower case, an empty string,
      spaces around the text, letters that are no numeral, and numerals in an order `ROMAN` never writes.
- [ ] The function beside `roman`, its entry in the catalog and its name in `friendly.rs`.
- [ ] A test of the identity §6.19.2 asks for: `ARABIC(ROMAN(x; level)) = x` for 1 to 3999 at every level.
- [ ] `doc/function-coverage.md`, `CHANGELOG.md`.

## Caveats

- **What is refused is measured**, not guessed: the standard only says that the text shall be a Roman numeral.
