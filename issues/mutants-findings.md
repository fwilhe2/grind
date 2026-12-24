<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Every change no test noticed in the first full mutants run is answered

## Problem

The first run of `scripts/mutants.sh all` over every library crate (`mutants.yml` with
`scope: all`, run 50821494412 at 372edfcd, 2026-12-21) left 6,191 changes that no test noticed,
in 207 files. Most change a number or a comparison (arithmetic 2,373, comparison 1,256): sizes,
positions and offsets that are computed and never compared. 645 replace a whole function's result
and every test still passed, 295 functions in all; each of those is one missing test.

Three parts of the run tested nothing, so their misses are not on the list below:

- shard 21 (grammar and lsp, about 235 changes) and shard 117 (text, about 235) lost their runners;
- `grind-server`'s 213 changes: its baseline failed, now fixed (9d6566eb).

## Proposal

A file at a time, when that file is being worked on or when there is time for tests. Get the
file's current list, since line numbers have moved since the run:

```sh
scripts/mutants.sh all grind-print --file print/src/raster.rs -j 2
```

Each miss gets one of three answers:

- a test that notices it, asserting what the code is for, never a copy of the code;
- simpler code in which the change cannot be made, as in `numbering.rs`;
- a line in `.cargo/mutants.toml` saying why no test can see it.

A file's box is ticked when its run shows no miss left unanswered. The run's own list, line by line,
is the artifact `mutants-report` of run 50821494412, kept until 2027-03-21.

Where to start: whole functions first (the count in brackets), since each is one test; then the
files whose code is not even run (`print/src/metafile/`: EMF 35%, WMF 51%, DIB 65% of lines run,
`scripts/coverage.sh`); then those run and never checked (`chart_paint.rs`, `print/src/text/mod.rs`,
`sheet/src/odf/write.rs`, `core/src/odf/envelope.rs`).

## To do

- [x] The shards that tested nothing, all answered: text's share of shard 117 with the whole of
      `text/src/odf/write.rs` (679 tested), grind-server (198), grind-lsp (196, its 11 misses with
      the lsp files below) and grind-grammar (317, the five in `tokens.rs`).

### `sheet`: 2177 missed in 82 files, 82 functions whole

- [x] `sheet/src/chart_paint.rs`: 399 (6 whole)
- [ ] `sheet/src/odf/write.rs`: 194 (10 whole)
- [x] `sheet/src/odf/read.rs`: 93 (2 whole)
- [x] `sheet/src/formula/funcs/fin.rs`: 86 (1 whole)
- [x] `sheet/src/calc.rs`: 69 (6 whole)
- [x] `sheet/src/lib.rs`: 62 (8 whole)
- [x] `sheet/src/model.rs`: 56 (4 whole)
- [x] `sheet/src/chart.rs`: 49 (3 whole)
- [x] `sheet/src/formula/funcs/dist.rs`: 49
- [x] `sheet/src/lint.rs`: 48 (2 whole)
- [x] `sheet/src/formula/funcs/datetime.rs`: 46
- [x] `sheet/src/numfmt/code.rs`: 45 (2 whole)
- [x] `sheet/src/formula/funcs/lookup.rs`: 43
- [x] `sheet/src/formula/array.rs`: 41
- [x] `sheet/src/projection/read.rs`: 41 (1 whole)
- [x] `sheet/src/odf/settings.rs`: 39 (2 whole)
- [x] `sheet/src/rule.rs`: 36 (2 whole)
- [x] `sheet/src/formula/funcs/text.rs`: 35
- [x] `sheet/src/fit.rs`: 34
- [x] `sheet/src/view.rs`: 30 (6 whole)
- [x] `sheet/src/formula/parse.rs`: 29 (1 whole)
- [x] `sheet/src/formula/funcs/math.rs`: 28 (1 whole)
- [x] `sheet/src/look.rs`: 27 (1 whole)
- [x] `sheet/src/notebook.rs`: 26 (3 whole)
- [x] `sheet/src/projection/write.rs`: 25
- [x] `sheet/src/action.rs`: 24 (1 whole)
- [x] `sheet/src/app/formatting.rs`: 23
- [x] `sheet/src/app/structure.rs`: 23 (1 whole)
- [x] `sheet/src/formula/list.rs`: 23 (1 whole)
- [x] `sheet/src/numfmt/mod.rs`: 23 (1 whole)
- [x] `sheet/src/formula/display.rs`: 22
- [x] `sheet/src/formula/funcs/matrix.rs`: 22
- [x] `sheet/src/app/rows.rs`: 21
- [x] `sheet/src/verbs.rs`: 18 (1 whole)
- [x] `sheet/src/csv.rs`: 16
- [x] `sheet/src/formula/eval.rs`: 16
- [x] `sheet/src/graph.rs`: 15
- [x] `sheet/src/a1.rs`: 14 (2 whole)
- [x] `sheet/src/filter.rs`: 13 (2 whole)
- [x] `sheet/src/formula/funcs/convert.rs`: 13
- [x] `sheet/src/formula/lex.rs`: 12
- [x] `sheet/src/kinds.rs`: 12
- [x] `sheet/src/tracks.rs`: 12 (1 whole)
- [x] `sheet/src/app/paste.rs`: 11
- [x] `sheet/src/app/sort.rs`: 11
- [x] `sheet/src/formula/funcs/db.rs`: 11
- [x] `sheet/src/formula/funcs/info.rs`: 11
- [x] `sheet/src/inspect.rs`: 11
- [x] `sheet/src/autoheight.rs`: 10
- [x] `sheet/src/locale_fix.rs`: 9
- [x] `sheet/src/formula/friendly.rs`: 8
- [x] `sheet/src/formula/funcs/logical.rs`: 8
- [x] `sheet/src/formula/funcs/stat.rs`: 8
- [x] `sheet/src/nav.rs`: 8
- [x] `sheet/src/sort.rs`: 8
- [x] `sheet/src/diff.rs`: 7 (2 whole)
- [x] `sheet/src/formula/assist.rs`: 7 (1 whole)
- [x] `sheet/src/formula/mod.rs`: 7
- [x] `sheet/src/formula/trace.rs`: 7 (1 whole)
- [x] `sheet/src/formula/date.rs`: 6
- [x] `sheet/src/summary.rs`: 6 (1 whole)
- [x] `sheet/src/app/names.rs`: 5 (2 whole)
- [x] `sheet/src/clip.rs`: 5
- [x] `sheet/src/formula/funcs/catalog.rs`: 5
- [x] `sheet/src/formula/funcs/criterion.rs`: 5
- [x] `sheet/src/formula/rows.rs`: 5
- [x] `sheet/src/formula/serialize.rs`: 5
- [x] `sheet/src/app/fill.rs`: 4
- [x] `sheet/src/odf/charts.rs`: 4
- [x] `sheet/src/odf/source.rs`: 4 (2 whole)
- [x] `sheet/src/series.rs`: 4 (1 whole)
- [x] `sheet/src/style.rs`: 4
- [x] `sheet/src/app/spelling.rs`: 3 (1 whole)
- [x] `sheet/src/format.rs`: 3
- [x] `sheet/src/formula/funcs/mod.rs`: 3
- [x] `sheet/src/formula/value.rs`: 3
- [x] `sheet/src/grid.rs`: 3
- [x] `sheet/src/table_format.rs`: 2
- [x] `sheet/src/formula/rename.rs`: 1
- [x] `sheet/src/formula/wildcard.rs`: 1
- [x] `sheet/src/reading.rs`: 1
- [x] `sheet/src/spell.rs`: 1

### `print`: 1592 missed in 18 files, 41 functions whole

- [x] `print/src/metafile/mod.rs`: 327 (4 whole)
- [x] `print/src/text/mod.rs`: 294 (4 whole)
- [x] `print/src/raster.rs`: 229 (6 whole)
- [x] `print/src/metafile/emf.rs`: 225 (4 whole)
- [x] `print/src/metafile/dib.rs`: 133
- [x] `print/src/metafile/wmf.rs`: 104
- [x] `print/src/metrics.rs`: 57 (3 whole)
- [x] `print/src/pdf.rs`: 51 (1 whole)
- [x] `print/src/text/marginal.rs`: 42 (1 whole)
- [x] `print/src/place.rs`: 27 (3 whole)
- [x] `print/src/faces.rs`: 25
- [x] `print/src/lib.rs`: 20 (7 whole)
- [x] `print/src/fonts.rs`: 19 (4 whole)
- [x] `print/src/strip.rs`: 13 (1 whole)
- [x] `print/src/hyphen.rs`: 10 (1 whole)
- [x] `print/src/view.rs`: 8 (1 whole)
- [x] `print/src/session.rs`: 6 (1 whole)
- [x] `print/src/svg.rs`: 2

### `text`: 975 missed in 39 files, 56 functions whole

- [x] `text/src/commonmark/mod.rs`: 122 (3 whole)
- [x] `text/src/page.rs`: 102
- [x] `text/src/lib.rs`: 99 (22 whole)
- [x] `text/src/odf/read.rs`: 75 (2 whole)
- [x] `text/src/flow.rs`: 72 (2 whole)
- [x] `text/src/diff.rs`: 60 (2 whole)
- [x] `text/src/app/contents.rs`: 42 (4 whole)
- [x] `text/src/projection/inline.rs`: 40
- [x] `text/src/marginal.rs`: 38 (3 whole)
- [x] `text/src/projection/write.rs`: 38 (1 whole)
- [x] `text/src/odf/write.rs`: 36 (1 whole)
- [x] `text/src/picture.rs`: 32 (1 whole)
- [x] `text/src/caret/editor.rs`: 28 (3 whole)
- [x] `text/src/app/styles.rs`: 22 (7 whole)
- [x] `text/src/paragraph.rs`: 21 (1 whole)
- [x] `text/src/app/structure.rs`: 17
- [x] `text/src/caret.rs`: 17
- [x] `text/src/commonmark/source.rs`: 15
- [x] `text/src/spell.rs`: 15 (2 whole)
- [x] `text/src/markdown.rs`: 11
- [x] `text/src/app/layout.rs`: 9
- [x] `text/src/app/formatting.rs`: 8
- [x] `text/src/lint.rs`: 7
- [x] `text/src/projection/read.rs`: 6
- [x] `text/src/table_look.rs`: 5
- [x] `text/src/word.rs`: 5
- [x] `text/src/action.rs`: 4
- [x] `text/src/inspect.rs`: 4
- [x] `text/src/typography.rs`: 4
- [x] `text/src/app/spelling.rs`: 3
- [x] `text/src/blocks.rs`: 3
- [x] `text/src/model.rs`: 3 (1 whole)
- [x] `text/src/caret/keys.rs`: 2
- [x] `text/src/changes.rs`: 2
- [x] `text/src/format.rs`: 2 (1 whole)
- [x] `text/src/style.rs`: 2
- [x] `text/src/table.rs`: 2
- [x] `text/src/numbering.rs`: 1
- [x] `text/src/odf/source.rs`: 1

### `core`: 560 missed in 27 files, 61 functions whole

- [x] `core/src/odf/envelope.rs`: 112 (9 whole)
- [x] `core/src/layout.rs`: 71 (7 whole)
- [x] `core/src/odf/forms.rs`: 49 (2 whole)
- [x] `core/src/odf/meta.rs`: 39 (4 whole)
- [x] `core/src/odf/package.rs`: 30 (5 whole)
- [x] `core/src/frame.rs`: 28
- [x] `core/src/odf/context.rs`: 28 (5 whole)
- [x] `core/src/color.rs`: 24 (1 whole)
- [x] `core/src/page.rs`: 24 (2 whole)
- [x] `core/src/projection/mod.rs`: 19 (2 whole)
- [x] `core/src/spell.rs`: 18
- [x] `core/src/odf/names.rs`: 17 (1 whole)
- [x] `core/src/search.rs`: 16 (4 whole)
- [x] `core/src/window.rs`: 10 (3 whole)
- [x] `core/src/html.rs`: 9 (1 whole)
- [x] `core/src/kind.rs`: 8 (1 whole)
- [x] `core/src/person.rs`: 8
- [x] `core/src/style.rs`: 8 (2 whole)
- [x] `core/src/odf/xml.rs`: 7 (1 whole)
- [x] `core/src/projection/source.rs`: 7 (3 whole)
- [x] `core/src/third_party/mod.rs`: 7 (3 whole)
- [x] `core/src/atomic.rs`: 4
- [x] `core/src/build_info.rs`: 4 (2 whole)
- [x] `core/src/locale.rs`: 4 (1 whole)
- [x] `core/src/grammar.rs`: 3 (1 whole)
- [x] `core/src/lint.rs`: 3 (1 whole)
- [x] `core/src/projection/emit.rs`: 3

### `docx`: 396 missed in 8 files, 11 functions whole

- [x] `docx/src/emit.rs`: 129 (4 whole)
- [x] `docx/src/body.rs`: 101 (3 whole)
- [x] `docx/src/props.rs`: 94
- [x] `docx/src/styles.rs`: 42 (1 whole)
- [x] `docx/src/numbering.rs`: 12
- [x] `docx/src/section.rs`: 9 (2 whole)
- [x] `docx/src/lib.rs`: 8 (1 whole)
- [x] `docx/src/report.rs`: 1

### `xlsx`: 270 missed in 14 files, 12 functions whole

- [x] `xlsx/src/sheet.rs`: 63 (1 whole)
- [x] `xlsx/src/drawing.rs`: 59 (1 whole)
- [x] `xlsx/src/formula.rs`: 29 (2 whole)
- [x] `xlsx/src/styles.rs`: 28 (5 whole)
- [x] `xlsx/src/tables.rs`: 24
- [x] `xlsx/src/numfmt.rs`: 23 (1 whole)
- [x] `xlsx/src/color.rs`: 19 (1 whole)
- [x] `xlsx/src/controls.rs`: 6
- [x] `xlsx/src/report.rs`: 6
- [x] `xlsx/src/rules.rs`: 6
- [x] `xlsx/src/lib.rs`: 4 (1 whole)
- [x] `xlsx/src/strings.rs`: 1
- [x] `xlsx/src/theme.rs`: 1
- [x] `xlsx/src/workbook.rs`: 1

### `build`: 73 missed in 7 files, 12 functions whole

- [x] `build/src/sheet.rs`: 26 (2 whole)
- [x] `build/src/text.rs`: 16 (3 whole)
- [x] `build/src/lib.rs`: 12 (2 whole)
- [x] `build/src/test.rs`: 10 (4 whole)
- [x] `build/src/data.rs`: 7 (1 whole)
- [x] `build/src/chart.rs`: 1
- [x] `build/src/numbers.rs`: 1

### `spell`: 56 missed in 1 file, 16 functions whole

- [x] `spell/src/lib.rs`: 56 (16 whole)

### `lsp`: 36 missed in 3 files

- [x] `lsp/src/grind.rs`: 23
- [x] `lsp/src/script.rs`: 12
- [x] `lsp/src/lines.rs`: 1

### `ooxml`: 32 missed in 4 files, 2 functions whole

- [x] `ooxml/src/names.rs`: 12 (1 whole)
- [x] `ooxml/src/package.rs`: 10
- [x] `ooxml/src/xml.rs`: 8
- [x] `ooxml/src/lib.rs`: 2 (1 whole)

### `grammar`: 23 missed in 3 files, 1 function whole

- [x] `grammar/src/neutral.rs`: 14 (1 whole)
- [x] `grammar/src/english.rs`: 8
- [x] `grammar/src/german.rs`: 1

### `open`: 1 missed in 1 file, 1 function whole

- [x] `open/src/lib.rs`: 1 (1 whole)

## Caveats

- A miss is a question, not a bug, and no percentage is a target (`issues/adopt-cargo-mutants.md`).
- Counts are of changes, not of problems: one missing assertion often answers ten misses in a row.
- Shells and the CLI were not run; they are not in `scripts/mutants.sh`'s crates.
- A change that only times out (`i += 1` made `i *= 1`) is a loop that never ends: the tests did notice.
