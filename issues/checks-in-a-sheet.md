<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A spreadsheet says when something that must be true no longer is

**Nothing here is decided.** The facts are from 2027-01-02, and the decisions are open.

## Problem

Somebody who knows that a total must equal the bank statement, or that shares must add up to 100%, has no
simple way to have grind watch it.

Most of the parts are there:

- **A cell can state what it accepts**, a formula that must be true among the choices, with a message. It is
  ODF's own `table:content-validation` (`doc/ods-format.md` §3.11). Every window sets it with *Accepted
  Entries…*, the terminal with `:accept`, the command line with `grind sheet validate`.
- **Problems can be shown**: Check the Document (F8), Mark Cells with Findings (Shift+F8), and `grind lint`,
  which exits with status 4 on an error.

They are not connected. A rule is asked only when somebody types into its cell (`App::enter`); "nothing
already in a cell is changed or hidden" (`sheet/src/validation.rs`), and no lint rule reads it that way. So a
rule on a formula's cell never says anything:

```console
$ grind sheet set book.fods A3 '=SUM([.A1:.A2])'      # 30, and B3 holds 31
$ grind sheet validate book.fods A3 --formula '[.A3]=[.B3]' --error 'The total must match the statement'
$ grind lint book.fods
book.fods: no problems found
```

In the windows, *Accepted Entries…* is also worded for typing, and leaves the message to the command line
(`doc/feature-matrix.md`, ᵛᵈ). `grind test` runs assertions, but only on what a script builds.

## Proposal

A check is a validation, asked of what a cell holds as well as of what is typed. No new file format, and no
language for tests.

1. **Judge what is there.** A lint rule reports each cell whose value its own validation does not accept, with the
   validation's message as the text. Check the Document, the marks, `grind lint` and a script's `d.lint()` then
   have it from the one place.
2. **Add Check…** on the selected cell: what must be true, why, and whether it is true now. It offers what fits
   the cell: equal to another total, between two values, not empty.
3. **Notice without asking.** A cell whose check fails is marked, and the status bar says "1 of 7 checks fails".
   That opens the list of all checks, to go to, change or take away.

The first is small and useful alone. The other two reach every window and the terminal.

Decisions:

1. **Whether a check is a validation**, as above, or something of its own. A validation is read by LibreOffice and
   comes in from Excel. Against it: a cell has only one, so a second condition is joined to the first by hand.
2. **Whether failed checks always show**, or only with F8 and Shift+F8 like other findings. Always is the
   recommendation: the author of the sheet asked for them, so they are not noise.
3. **How bad a failed check is.** An error makes `grind lint` exit with 4, which is what a script wants. The
   validation's own stop, warning and information could decide it.
4. **What Add Check… is to Accepted Entries…**: the same dialog with a message field, or a second one.
   `doc/simplicity.md` speaks for one.
5. **Tests that try other inputs** ("with no hours, the total is 0"): in, out, or an issue of their own.
   `App::overlay` can already try values without changing the sheet (`doc/formula-workbench.md` §3.3), but ODF has
   no place for such a test, and it is close to the scenarios `doc/not-doing.md` §1 rules out.

## To do

- [ ] Take the five decisions, and write them into a design note in `doc/`.
- [ ] The lint rule in `sheet/src/lint.rs`, with tests over the cases measured in `doc/ods-format.md` §3.11: an
      empty cell, text, an error, a list, a formula.
- [ ] The cost on a large sheet with a rule over a whole column, held to `doc/speed.md`'s limits before anything is
      judged after every edit.
- [ ] How many checks there are, how many fail and the list of them, from the core (R9: the command line too).
- [ ] What a check offers for a cell, in the core, with tests.
- [ ] The dialog, the mark and the status bar in the four windows; `:check` or `:accept` in the terminal.
- [ ] `doc/feature-matrix.md`, `doc/cli-parity-sheet.md`, the user guide's section on checking, a line in
      `examples/sample-sheet.sh`, and `CHANGELOG.md`.

## Caveats

- **Files that pass `grind lint` today may fail**, those with values their own rules refuse, imported workbooks above
  all. If a failed check is an error, that is a breaking change.
- **LibreOffice judges what is there only when asked**, with *Mark Invalid Data*. The rule travels; the notice
  does not.
- **A check reads the values the file has.** One nobody recalculated is judged on its old value, and reported as
  `stale-value` beside it.
- **A check can be wrong, too**: a total compared with itself is always right. What is offered should compare two
  cells that were worked out in different ways.
- Scripts cannot set a validation yet (`issues/generator-validations-filters-rules.md`).
