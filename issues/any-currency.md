<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Every client sets any currency

## Problem

`doc/feature-matrix.md` §8, gap 5. Every client but the CLI offers the three currencies of
`numfmt::CURRENCIES` (euro, US dollar, pound) and no other symbol; the GNOME spreadsheet window
keeps another one a cell already has, and does not offer it. A user in Switzerland, Sweden or
Japan cannot set their own currency from a window, the terminal or the browser.

Elapsed time and fractions, the other half of this issue, are built.

## Proposal

Every client offers a list of currencies in its own control (a menu, a searchable list, a palette
verb), the three first. The tape already knows currencies by their ISO code
(`sheet/src/kinds.rs`), which is where the list can come from.

Decision: `ui_sheet_gtk/src/formatting.rs` says a currency is **picked, never typed**, so a cell
cannot end up in `EURO`. A longer list keeps that; a free text field does not.

## To do

- [ ] Decide: a longer list, and which currencies, or a typed symbol.
- [ ] Core: the list, with each currency's symbol, name and side of the number.
- [ ] Every client; `doc/feature-matrix.md` §5 and §8; user guide; `CHANGELOG.md`.

## Caveats

- **Fill characters and padding stay out** (`doc/not-doing.md` §3): an accounting format's amounts
  do not line up as Excel's do. ODF has the fill character.
- **Out of scope:** month and weekday names in the locale's language (`doc/not-doing.md` §3).
