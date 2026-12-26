<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Every reader of bytes from outside is fuzzed

## Problem

Fifteen fuzz targets cover the documents, formulas and their evaluation, CSV, Markdown, HTML,
projections, metafiles and the import filters (`fuzz/fuzz_targets/`). Two readers of outside bytes
have none:

| Reader | Where bytes come from | Entry |
|---|---|---|
| the language server's messages and positions | an editor | `lsp/` |
| the server's requests | a browser | `server/src/lib.rs` |

What the five targets of 2026-12-26 found before their first run in CI is in
`doc/differential-fuzz.md` part II: overflows and endless counts in evaluation, metafiles that took
minutes or panicked, and a text projection that did not read back. HTML had nothing.

## Proposal

The language server and the server follow only if the first five pay for themselves
(`doc/simplicity.md` rule 7).

## To do

- [x] `r1c1` adds with `checked_add`; the formula above goes into `sheet/tests/fuzz_findings.rs`.
- [x] Look through the other arithmetic on numbers a document supplies in `sheet/src/formula/`
      (`cargo clippy -- -W clippy::arithmetic_side_effects` lists 903 places in the crate, most of
      them on indices that are already bounded).
- [x] Targets `sheet_projection` and `text_projection`, after `projection-range-limits.md`.
- [x] Target `evaluate`: a small document, one generated formula, `recalc`.
- [x] Target `html`: `table_from_html`, and what a paste makes of it.
- [x] Target `metafile`, with the metafiles the tests build as its corpus.
- [x] `fuzz.yml` runs them; `doc/differential-fuzz.md` part II lists them.
- [ ] After a month: did each find something? Say so here, then decide about the two servers.

## Caveats

- `fuzz.yml` runs every target side by side for half an hour, so fifteen share a runner's four cores.
