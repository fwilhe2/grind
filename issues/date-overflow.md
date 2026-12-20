<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A date function given a huge argument answers with an error, never a crash or a nonsense date

## Problem

`date::serial` and `date::days_from_civil` (`sheet/src/formula/date.rs`) do unchecked `i64`
arithmetic on what a formula hands them. `DATE` bounds the year from below only (`MIN_YEAR`,
`sheet/src/formula/funcs/datetime.rs`), and `EDATE` and `EOMONTH` add an unbounded month count.
Measured on 2026-12-20 with `grind calc`:

| Formula | Debug build | Release build |
|---|---|---|
| `=EDATE(1;1E18)` | panics, "attempt to multiply with overflow" | `-6456613147419100000` |
| `=EOMONTH(1;9E18)` | panics | `-2769286105643270000` |
| `=DATE(2000;9E18;1)` | panics | `-2769286105643240000` |
| `=DATE(1E15;1;1)` | `365242499999306000` | the same |
| `=DATE(2000;1;9E18)` | `9000000000000040000` | the same |

A release build wraps around silently and answers with a date that cannot exist; a debug build
takes the window down with it. A model checker found ten overflow paths through `serial` in three
seconds (`issues/formal-proofs.md`).

`WORKDAY` already refuses a day past year 9999 with `#NUM!` (`datetime.rs`, "Past year 9999").
`DATE` and the others have no such limit.

## Proposal

Measure first, then bound every entry to the date arithmetic the same way.

Decisions:

1. **What the answer is.** What LibreOffice returns for each formula above, measured against the
   pinned oracle and filed in `doc/ods-format.md` beside the other measured errors. Expected,
   and still `UNVERIFIED`: `Err:502`, which grind spells `#VALUE!` or `#NUM!` as the neighbouring
   rows of that table do.
2. **Where the bound lives.** In `date.rs`, once: `serial` returns `Option` (or checks a year
   range it documents) so no caller can skip it, rather than a check in each function.
3. **The upper year.** 9999, as `WORKDAY` already has it, unless the oracle says otherwise.

## To do

- [ ] Measure the formulas above, and `=DATE(10000;1;1)`, against the oracle; file the facts in
      `doc/ods-format.md`.
- [ ] Bound the arithmetic in `date.rs`; every caller in `funcs/datetime.rs`, `funcs/beyond.rs`
      and `series.rs` answers with the measured error.
- [ ] A test per formula in the table, and the function samples where they apply.
- [ ] `CHANGELOG.md`, *Fixes*: a date function given an absurd argument answers with an error.

## Caveats

- A serial far outside the calendar can also arrive as a cell's value, not an argument: `ymd`
  saturates already, so reading one names some day rather than crashing. Whether it should be an
  error instead is the measurement's question too.
- The `DATE(1E15;1;1)` and `DATE(2000;1;9E18)` answers do not crash but are no dates either;
  they belong to the same fix.
