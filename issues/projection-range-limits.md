<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A mistyped range in a `.grind` file is refused, not expanded until memory runs out

## Problem

A `style` or `format` line in a spreadsheet projection covers a range, and the reader turns the
range into a list of every cell in it: `cells_of` in `sheet/src/projection/read.rs:734`. `span`,
which reads the range, checks only that it does not run backwards. Nothing checks that it lies on
the sheet or how many cells it has.

Measured on 2026-12-25 with a debug build, one line changed in `examples/quote.grind`, and memory
capped at 1.5 GB:

| Range | `grind lint` |
|---|---|
| `A1:LABOC1` (a slip while typing `A1:C1`) | killed at the cap, after 6 s |
| `A1:C1048576` (three whole columns) | killed at the cap, after 6 s |
| `A1:Z100000` | *no problems found*, 3.3 s and 1.3 GB |
| `A1:ZZZ1` (past `XFD`, the last column) | *no problems found* |

- **It runs while somebody types.** The language server reads the text through the same
  `App::open_bytes` (`lsp/src/grind.rs:58`), so a half-typed range can use up the memory of the
  machine it is typed on.
- **The out-of-range sheet does not survive a save.** `grind convert` wrote a sheet 18,278 columns
  wide for `A1:ZZZ1`, and grind read that file back as one column: the formatting was gone.
- Every other way in refuses both. `grind sheet style FILE A1:LABOC1` says *column 5503033 is past
  the end of the sheet* (`sheet/src/a1.rs:100`), and a request over `MAX_FORMATTED_CELLS`
  (`sheet/src/lib.rs:176`) is `Error::TooLarge`.

`cell`, `at`, `rule`, `row` and `col` lines read addresses through the same functions or
`track_index`, and were not tried.

## Proposal

The projection reader holds a range to the same limits as the rest of the core, and says which line
is wrong.

Decisions:

- **Off the sheet is an error**, at the line, with the words `a1::resolve` uses. One function in
  `a1.rs` holds the check and both callers use it.
- **How large a styled range may be.** Recommended: `MAX_FORMATTED_CELLS` for one line, as for one
  request, and a ceiling for the file, so that many lines cannot add up to the same thing. The
  projection writer has to stay under the first one: a document grind can hold must still project
  and read back (loop F).

## To do

- [ ] Try the other nodes that take an address (`cell`, `at`, `row`, `col`, `rule`, `merge`,
      `filter`, `comment`, `link`, `checkbox`) with a position off the sheet, and list which accept
      it.
- [ ] Core: the bounds check in `span` and `track_index`; the size check in `cells_of`.
- [ ] Core: a test per refused line with its message, and one that the largest range the writer
      emits reads back.
- [ ] Language server: a test that a half-typed `A1:C10485760` answers with a diagnostic.
- [ ] `doc/projection-sheet.md` states the limits; `CHANGELOG.md` under *Fixes*.
- [ ] The projection reader becomes a fuzz target (`fuzz-the-other-readers.md`), which is how this
      was found.

## Caveats

- A file that opened before may now be refused: one with a range past `XFD`, or one line styling
  more cells than the limit. Read `CLAUDE.md`'s rule on release-note headings before choosing one.
