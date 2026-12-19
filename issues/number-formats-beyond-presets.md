<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Number formats cover elapsed time and fractions, and every client sets any currency

## Problem

Two gaps, one in the model and one in the clients.

**The model has no part for two common formats** (`sheet/src/numfmt/code.rs`, `Unspellable`):

- **Elapsed time**, `[h]:mm`: hours that count past 24, as a timesheet or a duration total needs.
  ODF spells it `number:truncate-on-overflow="false"` on the hours; the core names that attribute
  and deliberately does not model it.
- **Fractions**, `# ?/?`: ODF's `number:fraction`. `TEXT(0.5;"# ?/?")` is `#VALUE!` in grind
  and `1/2` in LibreOffice (`doc/ods-format.md`, the `TEXT` row, measured 2026-11-22).

Either one in an `.xlsx` drops the cell's **whole** format, because losing that piece would
misstate the number (`doc/xlsx-format.md` §3.6). A timesheet's `[h]:mm` total imports as a plain
fraction of a day, such as `1.5625` instead of `37:30`.

A third, smaller loss: **fill characters and padding** (`*`, `_)`, Excel's accounting formats) are
dropped and the rest of the format kept, so columns of amounts lose their alignment.

**Most clients offer only the presets** (`doc/feature-matrix.md` §5, gap 5). Every client but
the CLI and the GNOME spreadsheet window offers decimal steps and the three currencies of
`numfmt::CURRENCIES`, and no other symbol. A user in Switzerland, Sweden or Japan cannot set their
own currency from Windows, the Mac, the terminal or the browser.

## Proposal

Decisions:

- **Elapsed time is a `Part` flag**, carried as ODF spells it (`number:truncate-on-overflow` on
  `number:hours`, and minutes and seconds where they lead). Facts first: how LibreOffice reads and
  writes it, including minutes and seconds past 60, in `doc/ods-format.md`.
- **Fractions are a `Part`**: `number:fraction` with its digits and an optional fixed denominator,
  displayed by the core, typed back (`3 1/2`), and spelled by `TEXT`. Facts first, measured
  against the oracle, including how a fraction rounds.
- **Fill and padding stay out**, named in `doc/not-doing.md`: an accounting format's alignment
  depends on the column width at display time, which ODF has no attribute for that LibreOffice
  agrees on (to be confirmed in the facts step; if ODF has one, reconsider).
- **Every client offers any currency**: the list the GNOME spreadsheet window and the CLI already
  use, in each platform's own control (a menu, a searchable list, a palette verb). The core
  already has the list; this is chrome.
- **Import follows the model**: with the two parts in, `Unspellable::Elapsed` and
  `Unspellable::Fraction` leave the list, and `xlsx/tests/ooxmlgen.rs`'s `UNSPELLABLE` table
  shrinks with them.

## To do

- [ ] Facts: elapsed time and fractions in `doc/ods-format.md`, measured; fill and padding
      checked against ODF.
- [ ] Core: elapsed time in `numfmt` (read, write, display, typing); `sheet/tests/function_samples.rs`
      cover `TEXT` with it.
- [ ] Core: fractions, the same steps.
- [ ] xlsx import: both carried; `UNSPELLABLE` updated; `doc/xlsx-format.md` §3.6.
- [ ] CLI: both formats settable (`grind sheet format`), `doc/cli-parity-sheet.md`, a line in
      `examples/sample-sheet.sh`.
- [ ] Clients: elapsed time and fraction among the formats offered; any currency in Windows, Mac,
      terminal and browser; `doc/feature-matrix.md` §5.
- [ ] Loop C for both; `doc/not-doing.md` row for fill and padding; user guide via `grind text`;
      `CHANGELOG.md`.

## Caveats

- **Two independent model changes and a chrome change.** Split into three issues if one of them
  stalls on its facts.
- **Typing a fraction** (`1/2`) clashes with typing a date in some locales; the typing rule
  (`App::enter`) has to decide, and the decision is measured against what LibreOffice does with a
  fraction-formatted cell.
- **Out of scope:** month and weekday names in the locale's language (`doc/not-doing.md` §3).
