<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A long line of Markdown opens in time proportional to its length

## Problem

Opening Markdown takes four times as long when a paragraph has twice as many separate pieces of text.
Measured on 2026-12-25, debug build, one paragraph:

| Paragraph | pieces | `pulldown-cmark` alone | `grind_text::commonmark::read` |
|---|---|---|---|
| `*a _b ` 2,000 times | 8,002 | 1.9 ms | 0.34 s |
| `*a _b ` 4,000 times | 16,002 | 3.9 ms | 1.46 s |
| `*a _b ` 8,000 times | 32,002 | 7.7 ms | 7.42 s |
| `[` and `](` 8,000 times each | 24,003 | 8.4 ms | 3.65 s |

The cause is `coalesce` in `text/src/model.rs:380`, which joins neighbouring runs that look the same.
For each pair it writes the joined text anew and moves every later run down by one place, 400 bytes
each. Alone, it takes 0.13 s, 0.58 s and 3.48 s for 6,000, 12,000 and 24,000 equal runs.

An ordinary document does not notice. A generated file, a pasted log or a table of minified text on
one line can: a 48 kB paragraph took seven seconds, and the window that opens it stands still unless it
opens off its thread (`open-off-the-ui-thread.md`). The same function runs after each edit of a
paragraph; ordinary paragraphs are short, so that was not measured.

## Proposal

`coalesce` goes through the runs once and keeps what it has joined: the text is appended to the run
before it, and no run is moved more than once. Its result does not change.

## To do

- [ ] `coalesce` in one pass (`Vec::dedup_by` hands over the pair and lets one be dropped).
- [ ] A property test: the same result as the present function for generated runs, empty ones and
      those that are not text included.
- [ ] Measure the table above again, in a release build too. If something else is then the slowest
      part, write it here.
- [ ] A test that opens a paragraph of 100,000 pieces, in the `markdown` fuzz target's corpus rather
      than with a time limit in the test suite.
- [ ] `CHANGELOG.md` under *Fixes*.
