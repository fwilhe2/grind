<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A column of numbers can show data bars

## Problem

A data bar is a bar behind a cell's number, as long as the number is large within its range. Excel and
LibreOffice both have them, and they make a column comparable at a glance without a chart. In grind:

- An `.xlsx` with data bars imports without them, counted as a dropped conditional format
  (`xlsx/src/rules.rs`, `cf-databar` in `doc/craft-corpus.md`).
- An `.ods` with them keeps them on save, but no window draws them.
- Nothing can add one. `doc/conditional-format.md` §1 and `doc/not-doing.md` decided against them, together
  with colour scales and icon sets.

## What ODF and LibreOffice do

Measured with LibreOffice 26.8.4; `doc/ods-format.md` §3.6 has all of it.

ODF 1.4 has no data bar. LibreOffice writes its own extension, inside the `table:table` it belongs to:

```xml
<calcext:conditional-formats>
 <calcext:conditional-format calcext:target-range-address="S.C2:S.C12">
  <calcext:data-bar calcext:min-length="10" calcext:max-length="90" calcext:axis-position="none"
      calcext:positive-color="#63be7b" calcext:negative-color="#ff0000" calcext:axis-color="#000000">
   <calcext:formatting-entry calcext:value="0" calcext:type="minimum"/>
   <calcext:formatting-entry calcext:value="0" calcext:type="maximum"/>
  </calcext:data-bar>
 </calcext:conditional-format>
</calcext:conditional-formats>
```

- The two entries are the shortest and longest bar's values. Types seen: `minimum`, `maximum`, `auto-minimum`,
  `auto-maximum`, `number`, `percent`, `percentile`, `formula`.
- With `axis-position="none"` every bar starts at the left edge. Without the attribute, a range with negative
  numbers gets an axis, and negative bars grow left from it in their own colour. `middle` is the third value seen.
- LibreOffice reads Excel's data bars into this and writes them back to `.xlsx`, so they survive both ways.
- A program that does not know the extension shows the plain numbers.

## Proposal

Data bars become a second kind of conditional format. Colour scales and icon sets stay out.

Decisions:

- **`calcext:data-bar` is written, as R4's second item.** The element is not in the ODF schema, so a
  document with a data bar does not validate strictly (R2). There is no standard spelling, which is the
  case R4 is for. Only a document with a data bar carries it; every other one stays valid.
- **Once a document has such a block, its plain rules are written in both spellings**, `style:map` and
  `calcext:condition`, or LibreOffice loses them. Built (`sheet/src/odf/conditional.rs`); it asks which blocks
  the file keeps, and has to ask for the document's data bars too once grind makes them.
- **A data bar is not a `Rule`.** It has no condition and no style, and is drawn together with a rule on the same
  cell, so it is a list of its own beside `Sheet::rules`.
- **The core works out the bar, the shells paint it.** `App::get_viewport` hands over each cell's start, length
  and colour as fractions of the cell. The range's smallest and largest value come from the whole range,
  not the visible part.
- **A new bar starts at zero.** It uses the automatic ends and axis, so twice the number is twice the bar and a
  negative one points the other way. Excel's older bars, from the smallest value to the largest, are
  drawn as the file says: there a 0 can have half a bar.
- **grind makes them itself**, on the command line and in every window, and not only keeps the ones a file has.
- **A new bar is a gradient**, as both programs draw by default. A solid one in a file
  (`calcext:gradient="false"`) is drawn solid.
- **The lengths need `axis-position="none"`**: LibreOffice ignores `min-length` and `max-length` with an axis, so a
  window offers them only without one.
- **Everything about a bar can be edited**: its colours, the axis, the shortest and longest length
  (`calcext:min-length`, `max-length`), and both ends, each automatic, the smallest or largest value, a number, a
  percent, a percentile or a formula. A new bar needs only a range; the rest has defaults.

### How it looks

It should look really nice, not only be correct. A first proposal, to be judged on pictures:

- **The end of a bar is always visible.** LibreOffice's gradient fades to white, so the end, which is what
  carries the value, cannot be seen. Excel's thin border in the bar's colour shows it. grind's gradient stops at a
  light tint and has that border.
- **A little space around the bar**, the same on all sides, so that the bars of a column stay apart and the grid
  lines stay whole.
- **The number comes first**: readable on the darkest part of the bar, in the light and the dark theme.
- **A small set of colours chosen to go together**, with a dark variant of each, and any other colour by hand. The
  negative colour differs in more than red against green.
- **Sharp at every zoom and display scale**: edges on whole pixels, a thin axis line, no bar for zero.
- **The same picture in every window and in the PDF**: the core decides the colours and the geometry. The
  terminal uses eighth blocks, so its bars are finer than a character.

## To do

- [x] The measurements in `doc/ods-format.md` §3.6: defaults, solid fills, bars without the number, percent
      against percentile, text, blank and error cells, two bars on one cell, and a bar with a rule.
- [x] Fix the bug: a rule beside a kept `calcext:` block is written there too, with a loop C test over several sheets.
      A second format on the same cells, which LibreOffice says only there, is read as well.
- [x] Move data bars out of the "not doing" rows of `doc/not-doing.md` and `doc/conditional-format.md`; add the
      item to R4 in `doc/plan.md`.
- [x] Core: the model, undo, the bar in the viewport, and ranges that move when rows or columns are inserted.
- [x] Read and write `.ods`, leaving a bar nobody changed as its own bytes; loop C. `sheet/src/merge.rs` knows
      the element.
- [x] `grind sheet data-bar` to add, edit, list and remove, with a flag for each property; the projection's node and loop F; the parity file.
- [x] Agree on the look first: one window drawn with `--render-to`, light and dark, positive and negative, narrow and
      wide columns, beside Excel's and LibreOffice's pictures, and approved by the author.
- [x] Draw it in every window, in the PDF and in the terminal, with the number readable on top in dark mode too.
- [x] Add, edit and remove it in every window, beside the conditional-format rules: a range and a colour first, the
      lengths, ends and axis behind them. What a dialog's fields mean is decided once, in the core.
- [x] Import from `.xlsx`, the 2007 form and the `x14` extension, with the facts in `doc/xlsx-format.md`; then
      `cf-databar` in `scripts/craft-corpus/expected.json`.
- [x] `examples/sample-sheet.sh`, whose output is held to the schema: the bar needs a sample of its own or a named
      exception there.
- [x] The user guide, `doc/feature-matrix.md`, `CHANGELOG.md`.

### Making bars, again

The look is approved; the one line of text every window asked for is not. In its place, the same choices in
each platform's own controls:

- **One cell in a table is its whole column**, without the heading and the totals row; a selection over
  several columns, or a row across them, is each of those columns, with a bar and a scale of its own.
  *One scale for all columns* measures them together.
- **Colours are pictures of bars**, positive and negative, with any other colour behind *Custom*. A click
  draws the bars at once and is one undo step; the choices stay open beside the cells.
- **The rest is behind it**: solid or gradient, with or without the number, the start, the two ends, the
  lengths, the colour of negative numbers, the cells.

- [x] Core: the columns a selection means, and one change to all of its bars as one undo step.
- [x] `grind sheet data-bar --by-column`.
- [x] GTK: a popover beside the cells, from the format bar, the cell menu, the column menu and the palette.
- [x] Browser: the same in a popover.
- [x] Windows: colours as pictures and the rest in a dialog beside the cells.
- [x] macOS: colours as pictures and the rest in a popover beside the cells.
- [ ] Terminal: a pane that shows each choice in the sheet as the cursor moves over it.
- [ ] The user guide, `doc/feature-matrix.md`, `CHANGELOG.md`.

## Caveats

- **Strict validation.** A document with a data bar fails `jing -i`. That is accepted: the
  alternative was to draw and keep the bars of files that have them and never write one.
- **The look is grind's own.** The file holds the colours and lengths but not the border or the tint, so
  LibreOffice draws the same bar in its own way.
- **LibreOffice may change its extension.** It is not a standard, so loop C is what notices.
- **Scrolling.** The range's ends must not be worked out again for every frame of a long column.
- **Out of scope:** colour scales, icon sets, sparklines, and data bars from a `grind build` script.
