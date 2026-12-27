<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Changed code is checked for tests that would miss a bug in it

## Problem

Nothing says whether a test would notice a bug in the code it runs. The loops compare grind with
LibreOffice over thousands of documents, and still a line can be wrong without any of them failing.

[cargo-mutants](https://mutants.rs) answers that: it makes one small change at a time (`>` to `>=`,
a function that returns nothing), runs the tests, and lists the changes no test noticed. A trial on
2026-12-13, version 27.1.0, over `text/src/loc.rs` and the first half of `text/src/numbering.rs`:
117 changes, 14 of which did not compile, 91 noticed, 12 missed.

- **One was a whole behaviour nobody tested**: `ListStyle::complete`, which numbers the levels a
  list style leaves out (`doc/odt-format.md` §5c fact 88), could be emptied and every test of
  `grind-text` passed. `text/tests/numbering.rs` has a test for it since.
- Others are small and real: an address of `+12` with nothing before it, the text of an address
  error, where a new list's items are indented.
- Two can never be noticed, because the changed code does the same: `>` and `>=` in
  `outline_index` and `outline_path`.

The trial ran three of `grind-text`'s test targets, so some of the other misses may be caught by
the rest.

## Proposal

Run it on **what changed**, never on everything, and read the list: it is a report, not a gate.

The whole workspace is about 49,000 changes, 21,000 of them in `core`, `sheet` and `text`. At the
trial's 5.5 seconds each, with few tests, those three take 32 hours; `--in-diff` takes a
diff and tries only the lines in it. Numbered lists (f85b31b7, a large commit) are about 400
changes, the `.grind` formatting fix (68a3957f) is 37.

Decisions:

1. **Which crates.** `core`, `sheet` and `text` first: the semantics are there. The shells draw,
   and their tests are not where a drawing bug is caught.
2. **Where it runs.** A weekly workflow over the week's diff, with the list in its summary, or a
   script run by hand before a large commit, or both. Not on every push: the large commit above
   would take more than half an hour with few tests and hours with all of them.
3. **Which tests.** Those that take seconds. The loops that need `soffice` or the corpus skip by
   themselves without one; what is slow beside them is left out by name.
4. **What cannot be noticed** goes into `.cargo/mutants.toml` with its reason, not into the code as
   an attribute, which would take a dependency.

## To do

- [x] Decision 1 in the script's diff, 3 in `.cargo/mutants.toml`, and the time for one real commit measured with them:
      68a3957f, 37 changes, 7 minutes at `-j 3`. Its four misses (`CharStyle::carrying` dropping
      letter spacing, kerning, small capitals and case) have a test since.
- [x] `scripts/mutants.sh [BASE]`: the diff from `BASE`, through `--in-diff`. Git is told
      `--default-prefix`, since a person's `diff.noprefix` gives paths the tool may not match.
- [x] The rest of `numbering.rs` and of `loc.rs`'s list run: 231 changes in 40 minutes at `-j 3`,
      26 missed. Tests since for the address error's text, an empty character range, where a new
      list's items sit (`ours`) and letters at multiples of 26; `loc::is_heading`, which nothing
      called, removed.
- [x] The 16 misses left in `numbering.rs`: tests for a template label, a level no item opened,
      `%%` and `%11%` in a template, a new item inside a file's list, a list nested in a switched
      item, and headings inside a list; `count` and `places` fill the levels above without index
      arithmetic, which left two changes no test could see; the chain-0 guard is in the
      configuration. Run again: 150 changes, none missed.
- [x] Decision 2: both, `mutants.yml` on Sundays and the script by hand. A workflow installs the
      released binary, as the others do their tools, and never fails on a miss.
- [x] `CLAUDE.md`: one line under *The loops*, saying it is a report.
- [x] Every library crate's changes, not only core, sheet and text; `scripts/mutants.sh all`
      and `mutants.yml`'s `scope: all` try every line of them, about 30,000 changes on 128
      shards, with a table of misses by crate.
- [x] The first run of everything, read (run 50821494412, 2026-12-21: 90 runner hours, six and a
      half hours end to end). 6,191 missed against 20,483 caught, 354 timeouts. By crate, caught
      of noticed or missed: print 56%, spell 69%, docx 72%, lsp 72%, build 75%, core 78%, sheet
      81%, text 81%, xlsx 81%, grammar 82%, ooxml 85%, open 97%. Most misses change a number or a
      comparison (3,600 of 6,191): sizes and positions that run and are never compared. The
      largest files: `sheet/src/chart_paint.rs` 399, the metafile reader in `print/src/metafile/`
      about 800 (its tests reach only half of it), `print/src/text/mod.rs` 294, `raster.rs` 229.
      Shards 21 and 117 lost their runners (grammar, lsp, part of text), and `grind-server`
      tested nothing: with the copies under `target/`, its tests' directories were inside this
      work tree, which `grind serve` keeps history in (`scripts/mutants.sh` sets
      `GIT_CEILING_DIRECTORIES` since). Proposed from it: not weekly whole, which costs 90 runner
      hours for a list nobody reads at once; a crate at a time, by hand
      (`scripts/mutants.sh all grind-print`), when that crate is being worked on, starting with
      the metafile reader and `chart_paint.rs`. Every file with a miss was run again by
      2026-12-25, and each miss answered with a test, simpler code or a line in
      `.cargo/mutants.toml`.
- [ ] After a month: is the list read, and did it find something? If not, take it out again
      (`doc/simplicity.md` rule 7).

## Caveats

- `--in-diff` wants the diff's new side to be the code checked out, and refuses otherwise. An older
  commit needs a worktree of its own.
- It copies the tree and builds in it: 2 GB in the trial, which filled much of a `/tmp` in memory.
  `TMPDIR` moves it.
- A diff that touches only tests tries nothing.
- A week of changes can be 1,600 mutants: one runner at it was lost after four and a half hours
  with no report, so the workflow runs eight shards, each reporting on its own, built without
  debug info (`[profile.mutants]`, a quarter of the disk).
- A change that loops forever while pushing onto a list fills memory before any timeout ends it,
  and the runner goes with the whole shard (shard 3, twice). The workflow caps each process at
  6 GiB, and the loop that did it is now a `split_inclusive` with no index to get wrong.
- `examine_globs` in the configuration adds to `--file` rather than giving way to it, so the
  crates are the script's diff, not the configuration's.
- A miss is a question, not a bug. A score to reach is not a goal here: it would reward tests that
  repeat the code.
- Out of scope: proving code correct (Anneal, Kani, Verus, Creusot). Looked at on the same day;
  what grind most needs to know is whether it agrees with ODF and LibreOffice, which no proof about
  the code says.
- Decided against: [Parrot](https://github.com/ghassan-gaidi/parrot) 1.2.0, looked at on 2026-12-27.
  Its mutation testing of a diff has no way to pass the tests to skip, the profile or `tested_by`.
  Its static rules for weak tests gave 303 findings over the whole tree; of 55 read, one was a
  loose test (`an_entry_cannot_be_typed_into`, tightened since). The rest were mostly checks made in a
  helper, `assert!` on a yes or no, and tests that the same input gives the same result twice.
