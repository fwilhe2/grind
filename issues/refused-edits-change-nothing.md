<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# An edit that is refused leaves the document as it was

## Problem

`App::mutate` in both cores trusts its closure: an `Err` must leave the state untouched
(`sheet/src/lib.rs:653`, Architecture rule 3), because nothing is bumped, repainted or put on the
undo stack for one. Nothing checks that a closure keeps the promise, and one does not.

**Importing a CSV over part of an array formula.** `App::import_csv` (`sheet/src/lib.rs:819`) applies
the date formats first, then builds the values and hands them to `commit_after`, which refuses to
change part of an array (`whole_arrays`, `sheet/src/lib.rs:2774`). The formats are already applied by
then. Reproduced on 2026-12-25 with the document of `sheet/tests/arrays.rs`, a CSV of two ISO dates
imported at C1, and the options every window uses (`csv::Import::sniffed`, dates on):

- the import is refused: *C1 is part of the array formula in C1:C4*;
- C1 and C2 now show `1899-12-30` where they showed `0`;
- there is nothing to undo, and no observer was told, so a window goes on showing the old text
  until something else repaints it;
- the next save writes the changed formats.

With dates off (the CLI's default) nothing changes. The CLI writes no file after a refusal, so only
the windows and the terminal can lose something here.

A script looked for the same shape elsewhere, an error return after a possible change. It named three
more places, and reading them found no fault: `App::extract_constant` applies its inverse before it
returns the error; `App::type_markdown` and `App::move_image` can only fail on a block they have
already read. `Action::Batch` in the spreadsheet checks every part before it applies the first; the
text document's was not read for this.

## Proposal

Fix the import, then hold the rule with a test, so the next closure that breaks it is found.

- **The import asks first.** `whole_arrays` runs over the rectangle before the formats are applied.
- **The rule is a property.** `sheet/src/properties.rs` and `text/src/properties.rs` already
  generate edits; each edit that returns `Err` must leave the saved bytes and the undo stack equal to
  those before it, and tell no observer. The generated documents need what refuses edits: array
  formulas, merged cells, tables.

## To do

- [ ] Core: `import_csv` checks for arrays before its first pass; a test in `sheet/tests/arrays.rs`
      that compares the saved bytes, `can_undo` and the observer count.
- [ ] Read `Action::Batch` in `text/src/action.rs`: what happens when a later part does not apply.
- [ ] Properties: *a refused edit changes nothing*, in both crates, with documents that refuse some.
- [ ] `CHANGELOG.md` under *Fixes*.

## Caveats

- Cloning the document to be safe in every `mutate` is not the answer: it costs a copy of the whole
  document per keystroke.
