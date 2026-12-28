<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# How fast grind is where a person waits

A keystroke, the next screenful, a page drawn, a start. `print/examples/speed.rs` times what the core does for each,
on a small and a large document of each kind that it makes itself, and CI fails when one goes past its limit
(`craft-corpus.yml`; the table is in every run's summary). Importing Office files is timed in
`doc/craft-corpus.md`.

```sh
cargo build --release -p grind-cli
GRIND_BIN=target/release/grind cargo run --release -p grind-print --example speed              # the table
cargo run --release -p grind-print --example speed -- --check                                  # and fail past a limit
cargo run --release -p grind-print --example speed -- report.odt                               # a text document of yours
```

## 1. The figures

Milliseconds, 2026-12-28, on GitHub's `ubuntu-latest` (x86-64), a release build
([run](https://github.com/fwilhe2/grind/actions/runs/52310456936)). `grind --version` starts and ends in 2.0.

| Spreadsheet | 100 rows, 101 formulas | 50,000 rows, 50,001 formulas |
|---|--:|--:|
| Open | 0.4 | 181 |
| Type a number two sums use | 0.01 | 2.1 |
| Type a word no formula uses | under 0.01 | 0.09 |
| Type a sum of a whole column | 0.01 | 3.0 |
| Undo | under 0.01 | under 0.01 |
| Read the next screen, 50 rows of 20 columns | 0.09 | 0.12 |
| Save, flat | 1.5 | **800** |

| Text | 2 pages | 187 pages |
|---|--:|--:|
| Open | 0.02 | 2.2 |
| Set every page | 0.8 | 94 |
| Type a letter in a paragraph | 0.08 | 0.46 |
| Type a letter in a heading | 0.12 | 9.1 |
| Draw a page at 96 dpi, the first time | 2.3 | 2.8 |
| Draw a page again | 0.6 | 0.7 |
| Save, flat | 0.08 | 5.7 |

A screen shows a new picture every 16 ms, so what follows a key should take less. It does, and so
does scrolling. These are the core alone: a window adds its own drawing, which is not measured.

## 2. An edit calculates what depends on it

Once every formula has been calculated, an edit calculates the formulas that read the cell, directly or through
others, and takes every other cell as it stands (`sheet/src/recalc.rs`). It finds them by going through a list of
what each formula reads, one pass for a whole chain down the sheet: a reverse index would find them sooner, but would
have to be kept right through every edit, and the pass takes a fraction of a millisecond.

A wrong value is far worse than a slow one, so in doubt a formula is calculated:

- The first edit after opening calculates everything, since what a file holds may not be what its formulas come to.
  So does the first after a change to names, the language, sheets, rows, columns or an array formula.
- What cannot be told from the text of a formula is always calculated: `INDIRECT`, `OFFSET`, `NOW`, `TODAY`, `RAND`,
  `SUBTOTAL` and `AGGREGATE`, which leave out hidden rows, a `SUMIF` that sums a range of another size than it tests,
  and a range with an end that is itself calculated.
- A whole row or column depends on how far the sheet goes, so those are calculated when that changes.
- Asking for a recalculation (F9) calculates everything.

Three tests hold it: after generated edits and undos every value equals a full recalculation's to the last bit
(`sheet/src/properties.rs`), no formula in the test documents or LibreOffice's reads a cell the list does not name
(`recalc.rs`), and a debug build checks each edit of a small sheet against a full recalculation.

**Saving a large sheet** takes over four times as long as opening it, most of it checking that nothing is lost:
`issues/saving-a-large-sheet.md`.

## 3. The limits

Each is at least five times what CI measured, and never under a millisecond. The time taken is the least of
several goes, since a busy machine only ever adds. A limit is there to catch what no noise explains, a step that has
begun to grow with the document; the table shows the rest. A laptop with other work on it took five times as long as
CI, so `--check` is for CI.

A change that makes something faster lowers its limit in the same commit. One that goes past a limit is made
faster, or raises it and says why.

The generated text has no two paragraphs alike: what is kept from setting one would otherwise answer for the rest,
and 167 pages of repeated text seemed to be set ten times as fast.
