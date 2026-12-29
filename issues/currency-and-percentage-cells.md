<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A currency or percentage cell says so in the file

## Problem

grind writes every number that is not a date or a time as `office:value-type="float"`
(`sheet/src/odf/write.rs`), also under a currency or percentage format. The reader takes `currency` and
`percentage` as plain numbers (`sheet/src/odf/read.rs`), and `office:currency` is dropped when a cell is
written again (`DROP` in `sheet/src/odf/source.rs`).

LibreOffice shows such a cell correctly, since it goes by the format. A program that reads only the cells
cannot tell 3 € from 3, and changing the amount in a file LibreOffice made turns its `currency` cell
into a `float` one. `doc/ods-format.md` says to keep the type and the style consistent.

## Proposal

The writer takes the type from the cell's number format: a currency format gives `currency`, a percentage format
`percentage`. The model stays as it is.

Decisions:

- **Derived, not stored.** The format already says it, and a second place could disagree.
- To decide: where `office:currency` comes from. It is an ISO 4217 code and a format holds a symbol: `€` is EUR,
  but `$` is several currencies. It is optional, so leaving it out is right wherever the code is not certain.
  When only the amount changes, the file's own code could be kept.

## To do

- [ ] Measure what LibreOffice writes for each of these, and note it in `doc/ods-format.md`: a currency format
      with and without a country, a percentage, and a formula's result under either.
- [ ] Decide `office:currency`.
- [ ] The writer, for values and for the cached results of formulas.
- [ ] Changing the amount in a currency cell keeps its type (`sheet/tests/never_worse.rs`).
- [ ] The R2 schema check and loop C; `CHANGELOG.md`.

## Caveats

- **Only cells grind writes anyway change.** Untouched cells are carried as the file's own bytes (R6).
- **More files differ from what grind wrote before**, so tests that compare bytes will need a look each.
