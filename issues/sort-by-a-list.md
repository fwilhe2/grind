<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Rows are sorted in the order a list gives

## Problem

A column of ratings (`slow < usable < good < excellent`) sorts A to Z, which puts `excellent` first and
`usable` last. `doc/not-doing.md` §3 names the limit: "no custom orders (Monday before Tuesday)". The
way round it is a helper column, `=IFERROR(MATCH([.C2];Ratings;0);0)`, sorted in place of the ratings.

The list behind a filter's button has the same fault: `offered` (`sheet/src/filter.rs`) gives text in
A to Z order, even where the cells have a validation list with an order of its own.

## Proposal

**First, the sort.** The command names the order, for a column it sorts by:

```sh
grind sheet sort book.ods A1:D20 C:desc --order C=Ratings
```

`Ratings` is a named range, or a range of cells (`Lists.A1:A4`), as `sheet validate --from` takes one.
Cells stay plain text and the file gets no new markup.

Decisions:

- **The order is asked for, never guessed.** A validation list says what may be typed, not what ranks above
  what: countries have no rank, and `not rated` has to be in the list to be accepted. One column of cells
  can serve both, with a name over all of it for the validation and one over the ranked part for the order.
- **Text that is not in the list comes after what is, ascending and descending**, A to Z among itself in
  the sort's direction; empty cells stay last. LibreOffice puts it *first* when descending
  (measured, below), which would head a best-first sort with `not rated`. This is a deliberate difference.
- **A value is found by its exact spelling first, then ignoring case**, as LibreOffice does
  (`sc/source/core/tool/userlist.cxx:60`); `--case` takes the exact one only.
- **The list orders text.** Numbers and errors keep their place among the kinds (`doc/sort.md` §1.1).
- **Nothing is stored.** ODF lets `table:sort-by` name a user-defined order but leaves it
  "implementation-dependent" (Part 3, 19.615.3), with no place for its values.

**Then, the filter's list.** Where one validation list covers every cell of the filtered column below its
heading, the filter's list shows its values in that order, then the others as now. It only changes what
is shown, so it needs no asking, and every window takes its list from `offered`. A validation list
offered alphabetically (`table:display-list="sort-ascending"`) changes nothing.

## To do

- [ ] `doc/sort.md`: what LibreOffice 26.8.4.1 was measured to do (Caveats), and the decisions above.
- [ ] `sheet/src/sort.rs`, `sheet/src/app/sort.rs`: a key with an order. The values are read before any row
      moves, since the list may lie in the range sorted.
- [ ] `grind sheet sort --order <COLUMN>=<NAME|RANGE>`, repeatable. An error for a column that is not a key
      and for a name that is not a range of cells.
- [ ] Tests: both directions with unlisted, empty and numeric cells; case; two keys with an order each; undo.
- [ ] `doc/cli-parity-sheet.md`, the *Sort* row of `doc/not-doing.md`, a line in
      `examples/sample-sheet.sh`, the user guide and `CHANGELOG.md`.
- [ ] The filter's list: `offered`, tests in `sheet/tests/filter.rs`, the user guide and `CHANGELOG.md`.

## Caveats

- **Measured through UNO, LibreOffice 26.8.4.1**, with the list `slow,usable,good,excellent`. Ascending:
  `7, Slow, usable, good, excellent, not rated, zebra`, empty. Descending:
  `zebra, not rated, excellent, good, usable, Slow, 7`, empty. It saves `table:data-type="UserList6"`, a place
  in the user's own settings, without the values; any other name comes back as `automatic`.
- **A renamed value** leaves cells with the old text, which are then not in the list and sort below it.
  `grind lint` does not flag them.
- **Out of scope until somebody misses them:** *Sort by List Order* in the windows, and `C>=usable` in a
  filter. `C=usable C=good C=excellent` keeps the same rows today.
- **Decided against: a value type of its own.** ODF has no place for one, so it would be a private extension
  for what plain text and a named range already say.
