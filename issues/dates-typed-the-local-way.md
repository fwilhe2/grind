<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A date can be typed the way people write it, and shows as 2026-12-30

## Problem

Only a date written year first is read (`csv::dated`, used by `iso_typed` in `sheet/src/lib.rs`).
`30.12.2026`, `12/30/2026` and `2026/12/30` stay text in every document language, so they do not sort,
calculate or chart as dates, and nothing says so.

Also, `2026-02-30` becomes 2 March without a word: `parse_date` in `sheet/src/formula/date.rs` checks that the
day is at most 31, not that the month has it. Its own comment says a date in text does not roll over.

## Proposal

A local spelling is turned into its ISO form in the core, and then goes the way an ISO date goes today. Decided
on 2026-12-30:

- **A date always shows as `2026-12-30`**, unless the cell has a date format of its own.
- **With points the day is first**: `30.12.2026`, in every document language.
- **With slashes or hyphens, whatever is possible**: `12/30/2026` and `30/12/2026` are each only one day.
- **Where both are possible (`1/5/2026`), the document's language decides**: month first in a US document and in one
  with no language, day first in any other. A message says how it was read and how to type the other day, as
  `Reading` does for `1.234`.
- **Year first with any of the three**: `2026/12/30`, `2026.12.30`.
- **A two-digit year stays text** (`30.12.26`), since `1.2.10` is more often a version or a section. A message says
  so and offers to make it a date in one step.
- **A day that does not exist stays text**: `31.02.2026`, `2026-02-30`.
- **In a paste, the column decides**: where another date in the pasted column allows only one order, all of them follow
  it. Otherwise the document's language decides, and the message says how many were read that way. A column whose
  dates contradict each other stays text.
- A date without a year (`31/1`, `MARCH1`) stays text without a message, as the user guide promises.

## To do

- [ ] `parse_date` refuses a day its month does not have, with a test for leap years.
- [ ] Core: the local spellings, beside `reading::read`, answering the ISO text and what is worth saying about it.
- [ ] Core: the typing rule and the format it sets, conditional formats and accepted entries (`condition.rs`,
      `validation.rs`) all read dates through it.
- [ ] Core: the message for a two-digit year, with the ISO date it offers.
- [ ] Core: a paste reads a column's dates in one order.
- [ ] Every window: the message, and one button or key that makes it a date. The terminal and `grind sheet set` say
      what to type.
- [ ] Tests: each spelling above in a US, a German and a British document and in one with no language; the message
      or its absence; leap days; the first and last year; `1.2.3`, `1.5`, `1/2` and `17.10.` unchanged; text that
      looks like a date survives editing the cell; undo takes back value and format together.
- [ ] `CHANGELOG.md` (*Breaking changes*: a script that typed `30.12.2026` with `grind sheet set` to get text now
      gets a date; `--text` keeps text), user guide section 3.3, `doc/sheet-shell.md` C3, `doc/not-doing.md`,
      `examples/sample-sheet.sh`.

## Caveats

- **CSV import does not change.** Nobody typed those fields, and the file does not say which order it uses
  (`doc/not-doing.md`).
- **Formulas do not change**: `"30.12.2026"` inside a formula stays text (`doc/not-doing.md`, *Text to number*).
- Month names (`30 Dec 2026`) are left out.
