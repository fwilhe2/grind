<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Every reader of bytes from outside is fuzzed

## Problem

Ten fuzz targets cover the documents, formulas, CSV, Markdown and the import filters
(`fuzz/fuzz_targets/`). Five readers of outside bytes have none:

| Reader | Where bytes come from | Entry |
|---|---|---|
| the `.grind` projection, sheet and text | a file, or the text being typed (`grind lsp`) | `projection::read` in both crates |
| pasted HTML | the clipboard | `grind_core::table_from_html` |
| WMF, EMF and the bitmaps in them | a picture in a document | `print/src/metafile/` |
| the language server's messages and positions | an editor | `lsp/` |
| the server's requests | a browser | `server/src/lib.rs` |

A throwaway fuzzer over the first three ran for under a minute on 2026-12-25:

- **the projection**: the first seed ran out of memory at a 1.5 GB cap (`projection-range-limits.md`);
- **pasted HTML and metafiles**: about 5,600 inputs of each kind over two seeds, no panic. That is a
  small number, and says only that nothing is wrong near the surface.

**Evaluation is not fuzzed either.** The `formula` target parses, displays and lays out a formula and
never computes one (`property::formula`, `sheet/tests/fuzz/mod.rs:15`). Loop E computes generated
formulas, but only well-formed ones it knows how to write. By reading, this turned up:
`=INDIRECT("R[9223372036854775807]C1";0)` panics a debug build with *attempt to add with overflow*
(`sheet/src/formula/eval.rs:1209`). A release build wraps the sum instead.

## Proposal

A target each for the projection, HTML, metafiles, and evaluation, in the shape of the ten there are:
the property in the crate's `tests/fuzz/mod.rs`, the target a few lines over it, a corpus from
vendored files, each finding a fixture in `fuzz_findings.rs`. The language server and the server
follow only if the first four pay for themselves (`doc/simplicity.md` rule 7).

Evaluation gets a ceiling on time and memory, since a legal formula may be slow: what it looks for is
a panic, not a slow answer.

## To do

- [ ] `r1c1` adds with `checked_add`; the formula above goes into `sheet/tests/fuzz_findings.rs`.
- [ ] Look through the other arithmetic on numbers a document supplies in `sheet/src/formula/`
      (`cargo clippy -- -W clippy::arithmetic_side_effects` lists 903 places in the crate, most of
      them on indices that are already bounded).
- [ ] Targets `sheet_projection` and `text_projection`, after `projection-range-limits.md`.
- [ ] Target `evaluate`: a small document, one generated formula, `recalc`.
- [ ] Target `html`: `table_from_html`, and what a paste makes of it.
- [ ] Target `metafile`, with the metafiles the tests build as its corpus.
- [ ] `fuzz.yml` runs them; `doc/differential-fuzz.md` part II lists them.
- [ ] After a month: did each find something? Say so here, then decide about the two servers.

## Caveats

- `fuzz.yml` runs each target for half an hour: four more are two more hours of a weekly run.
