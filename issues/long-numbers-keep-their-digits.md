<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A number too long to store keeps its digits

## Problem

Typing `12345678901234567890` stores 12345678901234567000 and shows `1.23456789012346E+19`. The last digits are gone
and nothing says so. For a card number, an account or an ID that destroys the entry. A whole number is exact only up
to 9,007,199,254,740,992.

## Proposal

Decided on 2026-12-30: **a typed whole number that cannot be stored exactly stays text, and a message says why.** The
message offers to make it a number after all, in one step.

## To do

- [ ] Core: in the typing rule (`typed_in`, `sheet/src/lib.rs`), a whole number written out in digits whose stored
      value is another number is text, with a message beside `Reading`'s.
- [ ] Decide on numbers that are stored exactly but show rounded: a 16-digit card number shows as `1.23456789012346E+15`.
      It is right in the file and unreadable in the cell.
- [ ] Every window shows the message with its button; the terminal and `grind sheet set` say it.
- [ ] CSV import and pasting keep the digits by the same rule, and the import's report counts them.
- [ ] Tests: the largest exact number and the one after it, a long number that happens to be exact, signs, grouped
      digits (`12.345.678.901.234.567.890`), decimals (rounded as now), `1E20` (a number as now).
- [ ] `CHANGELOG.md`, *Breaking changes*: such an entry was a number before. User guide section 3.3.

## Caveats

- A file that holds such a number is read as before; only what somebody types, pastes or imports as text changes.
- Decimals with too many digits, such as pi to 20 places, go on being rounded: nobody uses them as an ID.
