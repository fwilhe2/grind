<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A script writes a date or a time as one

## Problem

A generated cell cannot hold a date or a time. `doc/generator-spec.md` §7 sends a script to
`=DATE(2026;8;16)` under `format("date")`, so:

- a date read from JSON (`"2026-08-16"`) has to be split and put together again as a formula;
- the cell is a formula where the author meant a constant, and the file says `office:value-type="float"`
  with a serial number. A program that reads the file without knowing its styles sees `46250`.

The model and the writer have what is needed: `NumberKind` (`sheet/src/model.rs`) is written as
`office:date-value` and `office:time-value` (`sheet/src/odf/write.rs`).

## Proposal

Two functions that give a cell, as `formula(…)` does: `date("2026-08-16")` and `time("19:03:00")`.

Decisions:

- **A call, not a guess.** A string stays text exactly as written (`doc/generator-spec.md` §3.1).
- **ISO only**, as `import-csv --dates` reads them. Anything else is an error at the script's line.
- **The ISO format comes with it**, unless the script gives the cell another.
- To decide: whether `date("2026-08-16T10:30")` is a date with a time, or needs a third function.

## To do

- [ ] Decide the date with a time.
- [ ] `build/src/sheet.rs`: the two functions, and a cell that carries its `NumberKind`; the same parser as
      `import-csv --dates`.
- [ ] `doc/generator-spec.md` §3.1, §4.1 and the row in §7, `doc/generator-guide.md`, `examples/grind.d.rhai`.
- [ ] Tests: the saved cell has `office:date-value` or `office:time-value`, and a bad date names its line.
- [ ] An example that uses `=DATE(…)` for a constant uses `date(…)`; the user guide and `CHANGELOG.md`.

## Caveats

- **What a formula computes is out of scope**: `=DATE(…)` still has no kind (the `ponytail:` note on
  `NumberKind`).
- **`=DATE(…)` keeps working** in scripts that use it.
