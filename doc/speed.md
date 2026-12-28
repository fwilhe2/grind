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
([run](https://github.com/fwilhe2/grind/actions/runs/52286891069)). `grind --version` starts and ends in 2.1.

| Spreadsheet | 100 rows, 101 formulas | 50,000 rows, 50,001 formulas |
|---|--:|--:|
| Open | 0.5 | 251 |
| Type a number two sums use | 0.13 | **74** |
| Type a word no formula uses | 0.13 | **74** |
| Undo | under 0.01 | under 0.01 |
| Read the next screen, 50 rows of 20 columns | 0.14 | 0.16 |
| Save, flat | 2.2 | **1,148** |

| Text | 2 pages | 187 pages |
|---|--:|--:|
| Open | 0.03 | 2.8 |
| Set every page | 1.0 | 124 |
| Type a letter in a paragraph | 0.11 | 0.45 |
| Type a letter in a heading | 0.16 | 6.3 |
| Draw a page at 96 dpi, the first time | 3.1 | 3.5 |
| Draw a page again | 0.8 | 1.0 |
| Save, flat | 0.13 | 6.5 |

A screen shows a new picture every 16 ms, so what follows a key should take less. In text it does, and
so does scrolling in both. These are the core alone: a window adds its own drawing, which is not measured.

## 2. What is too slow

- **Typing in a large sheet.** Each edit calculates every formula again, whether or not it depends on
  the cell: the word nobody reads costs what the number does. `issues/typing-in-a-large-sheet.md`.
- **Saving a large sheet** takes over four times as long as opening it. Why is not known; the same issue.

## 3. The limits

Each is at least five times what CI measured, and never under a millisecond. The time taken is the least of
several goes, since a busy machine only ever adds. A limit is there to catch what no noise explains, a step that has
begun to grow with the document; the table shows the rest. A laptop with other work on it took five times as long as
CI, so `--check` is for CI.

A change that makes something faster lowers its limit in the same commit. One that goes past a limit is made
faster, or raises it and says why.

The generated text has no two paragraphs alike: what is kept from setting one would otherwise answer for the rest,
and 167 pages of repeated text seemed to be set ten times as fast.
