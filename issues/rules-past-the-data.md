<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A conditional-format rule keeps the range it was given

## Problem

A rule drawn past the last filled cell is cut to the filled rectangle on save, without a word. A
rule over `A1:A10` in a sheet with three rows is `A1:A3` in the file, and over an empty sheet it is
gone. Someone who sets up the rules first and types the numbers later loses them, and a rule over
a whole column stops at today's last row.

`Sheet::ruled_rows` (`sheet/src/model.rs`) says why: a rule is carried by the cells it covers, and
`A1:A1048576` must not become a million rows. Saving otherwise refuses what it cannot keep
(`Error::WouldLose`); this one loss is silent.

## Proposal

Declare the rule where ODF has a place for cells that are not there: a repeated empty cell in a
repeated row costs one element, however many cells it stands for, and a whole column has
`table:default-cell-style-name` (`doc/ods-format.md` §3).

Decision: whether the used rectangle grows with a rule (it decides printing, fitting and what
`Ctrl+End` reaches, so it should not), or only the writer looks further than it.

## To do

- [ ] Measure what LibreOffice writes for a rule over blank cells, over a whole column and over an
      empty sheet, and what it reads back of ours. Into `doc/ods-format.md`.
- [ ] The writer declares every cell a rule covers, as repeated cells and rows; `used_rows` and
      `used_cols` stay as they are.
- [ ] The reader gives the range back whole.
- [ ] `sheet/tests/never_worse.rs`: a file's own rule over blank rows is kept when another cell is
      edited.
- [ ] Loop C with a rule past the data; `CHANGELOG.md`.

## Caveats

A file with a rule over every row must not make the grid, the printed pages or `grind info` a
million rows long.
