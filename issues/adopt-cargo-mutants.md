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
- [ ] The 16 misses left in `numbering.rs` (`cargo mutants -p grind-text --file text/src/numbering.rs`,
      about 25 minutes), each a test or a line in the configuration:
  - [ ] `places`: the guard choosing the style of the list around a new item (`numbers(..) ==
        numbered`), the `mark.chain != 0` guard (three), and `open[..level - 1]` as `level / 1` on
        the `around` line. Which edits tell them apart is not found yet: a probe of switched and
        nested lists was cut short.
  - [ ] `heading`: `!mark.header && mark.first` (two) — a heading that is an item's later
        paragraph, or a list header, has no label.
  - [ ] `compose` with a template (three): no test composes a `%1%.%2%` label at all.
  - [ ] `count`'s `start_of(i + 1)`: a level above that no item opened, in a style whose start is
        not 1.
  - [ ] `template_affixes`' `digits > 0 &&` (`%%` is no placeholder) and `fill`'s `1..=10` guard
        (`%11%` is kept).
  - [ ] Equivalent, for the configuration or a rewrite: `count`'s `take(level - 1)` as `level + 1`
        and `level / 1`, and `places`' `open[..level - 1]` as `level / 1` before the levels between
        are filled — the extra slot is already set, or set straight after.
- [x] Decision 2: both, `mutants.yml` on Sundays and the script by hand. A workflow installs the
      released binary, as the others do their tools, and never fails on a miss.
- [x] `CLAUDE.md`: one line under *The loops*, saying it is a report.
- [ ] After a month: is the list read, and did it find something? If not, take it out again
      (`doc/simplicity.md` rule 7).

## Caveats

- `--in-diff` wants the diff's new side to be the code checked out, and refuses otherwise. An older
  commit needs a worktree of its own.
- It copies the tree and builds in it: 2 GB in the trial, which filled much of a `/tmp` in memory.
  `TMPDIR` moves it.
- A diff that touches only tests tries nothing.
- `examine_globs` in the configuration adds to `--file` rather than giving way to it, so the
  crates are the script's diff, not the configuration's.
- A miss is a question, not a bug. A score to reach is not a goal here: it would reward tests that
  repeat the code.
- Out of scope: proving code correct (Anneal, Kani, Verus, Creusot). Looked at on the same day;
  what grind most needs to know is whether it agrees with ODF and LibreOffice, which no proof about
  the code says.
