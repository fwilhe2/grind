<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The core's round trips hold for generated inputs, not only written ones

## Problem

Several of grind's guarantees say that doing one thing and then its counterpart gives back what
was there. Each is tested on a few cases somebody wrote:

- **Undo.** `Document::apply` in `sheet/src/action.rs` and `text/src/action.rs` returns the
  action's inverse (Architecture rule 2), and applying that inverse must give back the document as
  it was. `sheet/tests/app.rs` checks this for chosen actions.
- **Inserting and deleting rows** (`doc/insert-rows.md`). Inserting rows and then deleting the
  same rows must leave every formula, chart range and reference unchanged.
- **Write, then read** gives the same model for a sheet, a text document and Markdown. Loop F
  checks this for projections, and the fuzz targets check it for whatever bytes reach a reader.
- **Addresses.** A1 notation (`sheet/src/a1.rs`) and text positions (`text/src/loc.rs`) convert
  there and back unchanged.
- **Setting pages after an edit** (`print/tests/incremental.rs`) gives the same pages as setting
  them from nothing, over the vendored documents and a fixed set of edits.

A bug that needs an unusual combination of steps, such as an action on the last column, a merged
cell next to an inserted row, or an undo after a style change, is missed unless someone thought to
write that exact case. The fuzz targets generate inputs, but they check only that nothing panics
and that a document reads back as written. None of them runs an action and its inverse.

## Proposal

Property-based tests with [proptest](https://proptest-rs.github.io/proptest/): generate a document
and a sequence of actions, then assert the round trip. When a case fails, proptest shrinks it to
the smallest failing sequence. That smallest sequence becomes an ordinary test, as each fuzz
finding becomes a fixture.

- They run inside `cargo test`, with a small number of cases so the suite stays fast. A weekly job
  can run many more cases.
- proptest is a dev-dependency only, so no binary carries it.
- The generators build actions through the public `App` interface, not by constructing the model
  directly, so the tests exercise what a shell can actually do.
- Mutation-testing misses (`issues/adopt-cargo-mutants.md`) in `action.rs` and the row-insertion
  code show where to start.

## To do

- [x] A generator for sheet actions on a small workbook, and the property that undo and redo give
      back every state on the way (`sheet/src/properties.rs`). Not generated yet: pasting and
      array formulas.
- [x] The same for text actions: inserting, deleting, splitting and joining blocks, and character
      formatting (`text/src/properties.rs`), with tables, lists, notes, links and page breaks.
- [x] Inserting rows and then deleting them leaves formulas and chart ranges as they were.
- [x] A sheet written, read, edited further and written again is the same model, in both forms.
- [x] A text document written and read back is the same model; Markdown export and import of the
      generated text is stable after one round.
- [x] `loc` positions convert there and back for every generated value in range. A1 notation is
      `doc/differential-fuzz.md` part III's, proved for every input rather than sampled.
- [x] Each shrunk failure kept as a named test: `sheet/tests/saved_again.rs`, `sheet/tests/app.rs`
      and `text/tests/saved_again.rs`.
- [x] A weekly run with many more cases (`fuzz.yml`'s `properties` job), reported, not gating.
- [ ] After a month (from 2027-01-22): did it find anything the fuzzing and the loops did not? If not, keep only the
      undo property (`doc/simplicity.md` rule 7).
