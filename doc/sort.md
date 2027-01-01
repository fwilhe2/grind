<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Sort

Sorting a range's rows by one or more of its columns: `App::sort`, `grind sheet sort`, and Data ▸
Sort in every window. Behaviour is LibreOffice's Data ▸ Sort with its defaults, measured through
UNO against LibreOffice 26.8 (`XSortable::sort` with a `TableSortField` per key); what was read out
of its source instead is cited where it stands.

## 1. What was measured

1. **Order of kinds, ascending:** numbers, then text, then errors, then empty cells. A truth value
   is a number there (`FALSE` sorts as 0, `TRUE` as 1, between −1 and 3). A formula's empty text
   `=""` is text and sorts first among it.
2. **Descending reverses the kinds and the order inside them** — errors, text Z→A, numbers
   high→low — **except empty cells, which stay last.**
3. **Equal keys keep their order**, descending too: the sort is stable.
4. **Text is collated by the locale, not compared by code point.** `e < é < f`, `ä` sorts with
   `a` (`Ä < a10`, a shorter string first on equal letters), `"B" < "banana"`, `a10 < a2` (no
   natural sort). Swedish puts `å ä ö` after `z`, Czech `ch` after `h`, English and German neither:
   Unicode collation with the locale's tailoring.
5. **Case:** off by default, when `Apple` and `apple` are equal (and so keep their order) but `e`
   and `é` are not — accents count, case does not. With case on, lower case sorts first
   (`apple < Apple`, `ä < Ä`).
6. **A moved formula moves as a copy does:** every relative reference shifts by the rows it moved
   (`=A2` moving from row 1 to row 3 reads `=A4`), absolute ones stay, and one moved off the sheet
   is `#REF!`. **Nothing outside the range is rewritten:** `=A1` elsewhere still reads `A1`, which
   now holds another row's value.
7. **Number formats and cell styles move with their cells.**
8. **A hidden row moves with its content; row heights stay where they are.**
9. **A range with a merged cell in it is not sorted** (the call returns and nothing moves).
10. **More than one key:** the second decides between rows the first calls equal. A header row is
    left in place.

## 2. Decisions

1. **The collator is ICU4X's** (`icu_collator`), with the document's locale, root collation
   without one, secondary strength with case off and tertiary with it on — §1.4 and §1.5 are the
   Unicode Collation Algorithm's levels exactly. Data, not semantics: the one format-neutral
   library that holds the tailorings. The formula engine's own comparison (`eval.rs`'s
   `compare_text`) keeps its case folding; whether `<` collates too is a separate question.
2. **One undo step of per-cell actions**, not a structural one: a cell whose content changes is
   set, so undo and the save's carrying of untouched cells need nothing new. A cell's date or time
   kind moves with it (`Action::SetKind`).
3. **A comment moves with its cell**, as a format does. Not measured: the pinned image has no
   scripting to sort with. The links in a cell's text go with the text.
4. **Refused, rather than half done:** a merged cell or an array formula overlapping the range
   (§1.9 — LibreOffice silently does nothing with a merge), a checkbox in it, a key outside it,
   more than `MAX_EDITED_CELLS` cells.
5. **The header is guessed unless the caller says** (`--header`, `--no-header`): the first row is
   one when it is a filter's range, whose first row holds the buttons, or when it holds text —
   typed, not computed — and nothing else, over rows where some cell is not text. A list of names
   alone has no header by that rule, and its first name is sorted with the rest.
6. **One cell sorts the block around it** — grown while the line next to it holds anything, as
   Insert ▸ Chart does — **and with no key, the column of the first cell is the key**: a window's
   Sort Ascending sorts by the column the cursor is in.
7. **A window offers Sort Ascending and Sort Descending** on its selection, by the cursor's
   column. More keys, case and a list's order (§3) are the CLI's.

## 3. The order a list gives

`slow < usable < good < excellent` is no alphabet's order. `grind sheet sort book.ods A1:D20 C:desc
--order C=Ratings` takes it from cells: a named range or an address, whose texts are read row by row
before any row moves, so the list may lie in the range sorted.

Measured in LibreOffice 26.8.4.1 through UNO (`IsUserListEnabled`), with the list
`slow,usable,good,excellent`:

- ascending `7, Slow, usable, good, excellent, not rated, zebra`, then the empty cells;
- descending `zebra, not rated, excellent, good, usable, Slow, 7`, then the empty cells;
- a value is looked up by its exact spelling first, then ignoring case
  (`sc/source/core/tool/userlist.cxx:60`);
- it saves `table:data-type="UserList6"`, a place in the user's own settings, without the values; any
  other name comes back as `automatic`.

Decisions:

1. **The order is asked for, never guessed.** A validation list says what may be typed, not what
   ranks above what: countries have no rank, and `not rated` has to be in the list to be accepted.
   The list behind a filter's button does follow it, unasked, since that changes only what is shown.
2. **Text that is not in the list comes after what is, ascending and descending**, collated among
   itself in the sort's direction. LibreOffice puts it first when descending, which would head a
   best-first sort with `not rated`; this is a deliberate difference.
3. **Exact spelling first, then ignoring case**, as LibreOffice; with `--case` the exact one only. A
   text twice in the list has its first place.
4. **The list orders text.** Numbers, errors and empty cells keep their place among the kinds (§1.1),
   in the list as in the column; a list with no text in it is refused.
5. **Nothing is stored.** ODF lets `table:sort-by` name a user-defined order but leaves it
   "implementation-dependent" (Part 3, 19.615.3), with no place for its values.
