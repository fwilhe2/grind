<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Code that no test runs is listed beside code whose result no test checks

## Problem

Mutation testing (`issues/adopt-cargo-mutants.md`) lists the changes no test noticed, but not why
a test missed each one. A miss can mean that no test runs the line at all, or that a test runs it
and never checks the result. The two need different fixes: the first a new test, the second a
stronger assertion in an existing one. The full run takes hours on 128 shards. A coverage report
of the same crates takes minutes and answers the first question for every line.

The first full mutants run found thousands of misses, concentrated in a few files:
`print/src/metafile/`, `print/src/text/mod.rs`, `print/src/raster.rs`,
`sheet/src/chart_paint.rs` and `docx/src/emit.rs`. Coverage would show which of those files are
simply not reached by any test.

## Proposal

[cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) over the library crates, as a weekly
report next to `mutants.yml`, never a gate:

- **What it measures**: line and region coverage from the same default-member tests CI runs. The
  loops that need `soffice` or a LibreOffice checkout skip themselves without one, so the report
  says what the always-on tests reach.
- **What it shows**: a table per crate and per file in the job summary, and the HTML report as an
  artifact.
- **No percentage target and no badge.** A number to reach would reward tests that run code
  without checking it, which is exactly the gap mutation testing exposes.
- **Read with the mutants report**: a file with many misses and little coverage needs tests; one
  with many misses and high coverage needs better assertions.

## To do

- [x] One local run over the library crates (`scripts/coverage.sh`), soffice hidden as on CI's
      runners: 7 minutes with the instrumented build, 3 once built. 94 % of 93,693 lines run;
      `build` lowest at 84 %, `sheet` the most lines not run (1,939), then `print` (1,146).
- [x] Held against the mutants run (103 of 128 shards reported). Two kinds:
      - **not reached**: the metafile reader — `print/src/metafile/emf.rs` 35 % run (225
        misses), `wmf.rs` 51 % (104), `dib.rs` 65 % (133), `mod.rs` 72 % (327). These want EMF
        and WMF fixtures that reach the records not yet tested.
      - **run, not checked**: `print/src/text/mod.rs` 99 % run with 294 misses, `docx/src/emit.rs`
        95 % (129), `core/src/odf/envelope.rs` 95 % (112), `sheet/src/formula/funcs/fin.rs` 95 %
        (86), `text/src/flow.rs` 97 % (72), `core/src/layout.rs` 99 % (71). These want tests
        that check what the code produced, not new tests that only run it.
      - `sheet/src/chart_paint.rs` is both: 82 % run, 399 misses.
- [x] A weekly `coverage.yml`, Sundays before `mutants.yml`: the table in the summary, the HTML
      report as the `coverage-report` artifact.
- [x] `CLAUDE.md`, under *The loops*: next to the mutants line, saying it is a report.
- [ ] After a month: did anyone read it, and did it lead to a test? If not, remove it
      (`doc/simplicity.md` rule 7).
