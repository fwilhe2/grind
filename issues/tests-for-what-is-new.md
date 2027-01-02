<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Merging, printing and recovery have tests that would notice a bug

## Problem

The first full mutants run was answered to the last file by 2026-12-24, and lines no test runs fell from
6,006 of 93,693 (`coverage.yml`, 2026-12-21) to 3,621 of 118,115 (run 52121206404, 2026-12-27). What was
built since then has gaps of its own, and three of them can cost somebody their work:

- **`grind merge` is tested for cells and paragraphs, and hardly for the rest.** In
  `sheet/src/merge.rs` 245 lines are never run (72 % run, the lowest of any large file): `charts` and
  `paired` (which chart is which), most of `tracks` (column widths, row heights, hidden rows), of `area`
  (merged cells and arrays that clash), and the arms for number formats, checkboxes, comments,
  filters, frozen rows and hidden sheets. In `text/src/merge.rs` it is 105: `moved_apart` (a block both
  moved), page setup and properties, sections. A mistake there loses one person's change without a word.
- **What decides that a merge would lose something is loose.** `core/src/odf/unread.rs` finds what a file
  says and the model does not read. 53 of its changes went unnoticed, and `carried_elsewhere` is never
  run. The merge tests in `sheet` and `text` cover part of it, but mutants tries `core` with its own tests.
- **Recovery after a crash**: `open/src/recovery.rs` has 18 misses, among them how old a copy may
  be (`is_stale`) and which document it belongs to (`Left::is_of`).

Then there is what is run and never checked. `print/src/sheet/body.rs` has 12 unrun lines and 276 misses:
`print/tests/sheet.rs` prints sheets, and nothing compares where text, borders and checkboxes land.

**The weekly run also lost most of its own report.** Run 52084159478 (2026-12-27) had about 10,800 changes
on eight shards. Shard 6 could not download cargo-mutants (HTTP 403). Shards 2 to 5 were stopped by the step's
270 minutes, and since `scripts/mutants.sh` gathers its lists only at the end, they uploaded nothing; the run
was still green for them. The numbers above are from the three shards that reported.

## Proposal

Work down the list below, what can lose data first. The files with their current lines:

- Not run: `scripts/coverage.sh --html`, or the `coverage-report` artifact of the last `coverage.yml` run.
- Not noticed: the `mutants-report` artifact of the last `mutants.yml` run. One file again:
  `scripts/mutants.sh all grind-print --file print/src/sheet/body.rs -j 2`.

Each miss gets one of three answers: a test that says what the code is for, simpler code in which the change
cannot be made, or a line in `.cargo/mutants.toml` with the reason no test can see it.

Decisions:

1. **Merge is tested as a table of cases.** For each thing a merge carries: changed by me alone, by them alone,
   by both alike, and by both differently, which is a clash that each `prefer` settles. One helper in
   `sheet/tests/merged.rs` and one in `text/tests/merged.rs`, a row per thing, the result read back
   from the saved bytes.
2. **`unread.rs` is tested in `core`**, over small documents and a vocabulary made for the test. Running
   the tests of `sheet` and `text` for every change to `core` would make each one minutes.
3. **Printing is checked by positions in the `Op`s**, against numbers worked out from the sheet's own widths and
   heights. No golden pictures: they say that something moved, not whether it was right.
4. **Left alone**, because a test would only repeat the code: names for undo (`noun` and `deed` in
   `sheet/src/action.rs`), the wording of errors, `Default` and `Debug`, functions that only read this
   machine's settings, fonts or folders. The last kind goes into `.cargo/mutants.toml`.

## To do

The report first, since the rest is read from it:

- [x] `scripts/mutants.sh` gathers its lists when it is stopped as well (a `trap`), and `mutants.yml` says in
      the summary which shards were cut short and how many changes were not tried.
- [x] `mutants.yml` takes its shard count from the number of changes (`cargo mutants --list` with the same
      diff in `plan`), at most 450 a shard: 1,350 took between 88 minutes and more than 270.
- [x] `plan` works out the base once and hands it to every shard: `7 days ago` is counted anew in a rerun, so
      a shard run again tries a slice of another diff.
- [x] A failed download does not lose a shard: `runner-retry.yml` covers `mutants` and a 403, or the install is
      tried a second time in the job.
- [ ] A whole week's run read, and each file of it with more than five misses added below. Run 52121392575
      was cancelled half an hour in.

What can lose data:

- [x] `sheet/tests/merged.rs`: charts (moved, changed, new on both sides, taken out on one), column widths,
      row heights and hidden rows.
- [x] `sheet/tests/merged.rs`: number format, look, checkbox, comment, link, conditional format, validation,
      filter, frozen rows and hidden sheet, each in the four cases.
- [x] `sheet/tests/merged.rs`: merged ranges and arrays that overlap between the two sides.
- [x] `text/tests/merged.rs`: a block both moved, page setup, properties, and a paragraph brought into a section
      the other side does not have.
- [x] `core/src/odf/unread.rs`: its misses answered, `carried_elsewhere` with an entry of each kind.
- [x] `open/src/recovery.rs`: `is_stale`, `is_of`, `left_behind` and the wait in `keep`; `recovery_folder` in
      `.cargo/mutants.toml`.
- [x] `text/src/app/table_lines.rs` (14) and `text/src/app/structure.rs` (7): widths and spans after rows and
      columns go in and come out. No bug found.

- [x] Found by the merge tests and fixed: a cell formatted twice in a file binding no `fo:` got its automatic style
      as a parent, and `grind diff` did not see frozen lines, a hidden sheet or what is printed.
- [x] A file binding `style:` or `fo:` to another prefix lost what the model does not read of a cell's style when
      the cell was formatted, and got two `display` attributes when a sheet was hidden: the old style is respelled
      before it is patched (`envelope::respelled`).
- [x] What a sheet prints was asked about as something a merge cannot carry, though the model reads it: print
      ranges, repeated lines and page breaks arrive like any other change. A page style's name stays the file's.

What comes out wrong on paper:

- [x] `print/src/sheet/body.rs` (276): `text_of` (57), `turned` (50), `free` (33), then `ruled`, `checkbox`,
      `fill_in`. No bug found.
- [x] `print/src/sheet/mod.rs` (63): `extent` (21), `tracks` (11), `pages`. No bug found.
- [x] `text/src/page.rs` (17): where a table row is cut between pages. No bug found.

What an import may drop:

- [x] `xlsx/src/comments.rs`, `links.rs` and `validations.rs` (23), with threaded comments and their persons
      (`persons` is hardly run).
- [x] `xlsx/src/styles.rs`: `dxf` and `dxf_look`, the looks of conditional formats, 20 lines not run.

At the end:

- [ ] `mutants.yml` dispatched over the same base with every shard reporting, and no miss without an answer.
- [ ] A bug found on the way has its line in `CHANGELOG.md`, or this list says that none was found.
- [ ] The last boxes of `issues/adopt-cargo-mutants.md` and `issues/coverage-report.md` are answered with what
      this found.

## Caveats

- **No percentage to reach.** A box is done when its misses are answered, not when a number has moved.
- **A test that fails is a bug found**: fix the code, never the expectation, and look at `doc/merge.md` for what
  a merge promises.
- **The `merge.rs` of `sheet` and of `text` were tried by no shard that reported**, so their misses are still unknown; what is said of it here
  is lines not run.
- **Memory**: `-j 2` on a 16 GB machine, and `scripts/mutants.sh` caps the run at 8 GB.
- **Out of scope**: the shells and the CLI, which mutants does not try, and another run over every line of
  every crate (90 runner hours).
