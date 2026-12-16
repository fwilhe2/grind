<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Any cell can show what it reads and what reads it

## Problem

Nothing in grind answers "where does this value come from?" or "what changes if I change this
cell?" for a cell at hand. What is near it answers something else:

- *Explain* unfolds one formula and shows no cell outside it.
- *Go to Error Cause* (`App::error_cause`, `sheet/src/app/structure.rs`) jumps to one text cell
  behind an error.
- The GNOME grid outlines the ranges a formula names only while that formula is being edited, and
  only those on the visible sheet (`draw_references`, `ui_sheet_gtk/src/grid.rs`).

The answer is already computed. `RefIndex` (`sheet/src/graph.rs`) holds the areas every formula
reads and the formulas reading every cell, across sheets, through ranges, names and the reference
operators, resolved by the evaluator's own `Engine::area`. No shell can ask it: `App` has no call
for it, and `RefIndex::dependents` is compiled for tests only.

## Proposal

**Trace Dependencies** on any cell, with a formula or without: an input's dependents are half the
point.

- **On the grid**, precedents and dependents are outlined in two styles that differ by more than
  colour (`doc/view-modes.md` §4.6), direct ones stronger than indirect ones.
- **Beside the grid**, a list of two trees, *Reads* and *Read by*. An entry shows its address, its
  sheet and its value; choosing it goes there, on whichever sheet it is; opening it shows the next
  level. Indirect cells are outlined as far as the list is opened.
- The trace **stays on its cell** while its entries are visited, until another cell is traced or
  the trace is closed. An edit refreshes it.
- A range is one entry: `=SUM(A1:A5000)` reads one thing. Opening it lists the formula cells in it.
- A cycle is marked at the entry that closes it and not followed. A broken reference (`#REF!`, a
  sheet that does not exist) or an unknown name is listed as what it is.
- The list says when it is incomplete: a formula calling `OFFSET` or `INDIRECT` reads cells only
  evaluation knows (`doc/small-group.md`), and the index stops at `MAX_EDGES`.

Decisions:

1. **One core query, one level at a time.** It answers what one cell reads and what reads it;
   trees, depth and outlines are built from it, the cycle check included, once and in the core.
   It is built on `RefIndex`. The evaluator does not change.
2. **The index is cached apart from `view::Analysis`.** Building an `Analysis` recalculates the
   whole document; a trace needs only the walk of the formulas. `Analysis` takes the same cached
   index rather than building a second one.
3. **Conditional formats and charts are named under *Read by*, and not traced further.** Both read
   cells, and leaving them out would make "nothing reads this" false. `RefIndex` knows only that
   some rule reads a cell (`read_by_a_rule`), not which; it does not look at charts.
4. **The CLI verb is `grind sheet dependencies <file> <cell> [--depth N]`**, with `--format json`.
   Not `trace`: `grind sheet eval --trace` takes one formula apart.
5. **Derived, never stored** (`doc/view-modes.md` §1). Nothing about a trace reaches the document.

## To do

- [x] `doc/view-modes.md`: a part for the trace, with the decisions above and how the two
      directions and the two strengths are told apart without colour.
- [x] Core: the reference index cached on its own, dropped on every mutation, shared with
      `Analysis`.
- [x] Core: the index records which rules read a cell, and which charts do.
- [x] Core: the index records the references and names that resolve to nothing.
- [x] Core: the query on `App`, the tree over it with its cycle check, and what makes an answer
      incomplete.
- [x] Core tests: ranges, names, other sheets, 3D references, an input with no formula, a cell
      reading itself, a longer cycle, broken references, the index limit, rules and charts.
- [x] Over the R7 documents: *Reads* and *Read by* are each other's transpose, and tracing then
      saving gives back the same bytes (beside the checks in `sheet/tests/view_modes.rs`).
- [x] CLI: `grind sheet dependencies`; `doc/cli-parity-sheet.md`; a line in
      `examples/sample-sheet.sh`.
- [x] GNOME: outlines, the command in the menu and the palette; a `--render-to` frame
      (`--trace B3`).
- [x] GNOME: the list beside the grid.
- [x] Browser; `ui_web/smoke.sh`.
- [x] Windows.
- [ ] Mac.
- [x] Terminal: the list as a pane.
- [x] Terminal: the cells marked in the grid.
- [ ] `doc/feature-matrix.md`, `CHANGELOG.md`, the user guide (§3.12, via `grind text`) with a
      picture.

## Caveats

- The index is rebuilt after every edit, so an open trace walks every formula once per edit.
  Measure it on a large workbook (`scripts/craft-corpus/`) before making the index incremental,
  which is out of scope.
- A cell may have thousands of dependents. The list and the outlines need a bound, and must say
  when they reach it.
- Cell roles own the cell's text colour and the references of a formula being edited own their
  outlines. A trace must stay readable with the first on and give way to the second.
- Decided against: arrows. They cannot reach another sheet or a cell off the screen, they tangle,
  and each graphical shell would draw them for itself.
- Out of scope: a graph editor, the cells `OFFSET` and `INDIRECT` reach at run time, and a general
  *Back* command.
