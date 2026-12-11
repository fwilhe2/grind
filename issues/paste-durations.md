<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A pasted or typed duration (`2 days`, `90 min`) is a number of days

## Problem

A column of durations copied from a web page or another program pastes as text, so a `SUM` over
it is 0. Paste, typing and CSV import share one rule for what a string means (`typed_in`,
`sheet/src/lib.rs`; `doc/sheet-shell.md` C3, reached through `clip::parse_rows` →
`App::enter_range` for a paste and `csv::input` for an import). That rule reads plain numbers in
the document's locale, ISO dates, clock times and percentages (`per_cent`), and nothing else:
`1 day`, `3 days`, `2d`, `0.5 day`, `1 week`, `90 min`, `0.5d`, `half day` and `2 days 4 hours`
all stay text. The `number-with-unit` lint (`doc/spreadsheet-habits.md` §2.4) points at such
cells after the fact, but nothing turns them into numbers.

A typical source is a project tracker or a time log exported as a table: a *Duration* column
whose cells are a number and a unit, written inconsistently.

## Proposal

Teach the typing rule to read a duration, so every client and the CLI get it at once.

- **What is read**: a number (in the document's locale, as `reading::read` reads one) followed by
  a unit, with or without a space — `d`, `day`, `days`, `w`, `week`, `weeks`, `h`, `hour`,
  `hours`, `min`, `minute`, `minutes` — in any case; several such terms in a row
  (`2 days 4 hours`); and `half day`. Anything else stays text.
- **Decision: the value is a number of days**, the unit a spreadsheet's dates and times already
  count in, so durations add to each other and to dates.
- **Decision: shown as days with a unit.** A cell with no format of its own gets a number format
  with a literal, `0.## "days"` (built from existing `numfmt` parts, the way `typed_edits` gives a
  typed percentage its format): `1 week` shows `7 days`. No elapsed-time `[HH]:MM`;
  `number:truncate-on-overflow="false"` stays unmodelled (`sheet/src/numfmt/mod.rs`).
- **Decision: units that are not a fixed number of days stay text**: `1 month`, `1 year`,
  `3 business days`.
- **Decision: a clock time stays a clock time.** `1:30` and `00:45` keep reading as times of day,
  as now.
- **Decision: English unit words only.** `14 Tage` stays text; other languages are a later step
  if wanted.
- A leading `'` keeps any of these as text, as for every other value.

## To do

- [ ] Describe durations in `doc/sheet-shell.md` C3, with the unit list and the decisions above.
- [ ] The parser in `grind-sheet`, beside `per_cent`, and its format in `typed_edits`; unit tests
      for every spelling above and for the ones that stay text.
- [ ] Tests that a paste (`enter_range`), a typed cell and a CSV import each read a duration, and
      that `SUM` over a pasted column is the total in days.
- [ ] Check that the `number-with-unit` lint no longer has anything to say about a column of
      read durations, and still flags units it does not read.
- [ ] Loop C: a duration cell and its format survive a LibreOffice round-trip.
- [ ] A line in `examples/sample-sheet.sh` that enters a duration.
- [ ] The user guide (`doc/user-guide.fodt` via `grind text`, then the Markdown export).
- [ ] `CHANGELOG.md`, under *Changes*.

## Caveats

- A total is a plain number: `=SUM(D2:D9)` shows `8.5`, not `8.5 days`, since a formula's result
  takes no format from its arguments in a sheet (only the tape infers one, `sheet/src/kinds.rs`).
  Formatting the total cell is the user's step.
- Short durations read badly in days: `90 min` shows `0.06 days`.
- LibreOffice Calc and Excel keep all of these as text, so a document typed in grind holds
  numbers where theirs would hold text; the file itself is ordinary ODF.
- Out of scope, each its own issue if wanted: currency amounts (`€ 1.476,20`, `$850.00`),
  dates in spellings other than ISO (`15/12/2026`, `17 Dec 2026`), and accounting negatives
  (`(42.10)`).
