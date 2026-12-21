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

- [ ] One local run over the library crates: how long it takes, and the per-crate table.
- [ ] Hold it against the full mutants run's per-file misses and note which of the top files are
      not reached at all.
- [ ] A weekly `coverage.yml` (or a job in `mutants.yml`): the table in the summary, the HTML
      report as an artifact.
- [ ] `CLAUDE.md`, under *The loops*: one line next to the mutants line, saying it is a report.
- [ ] After a month: did anyone read it, and did it lead to a test? If not, remove it
      (`doc/simplicity.md` rule 7).
