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

**A bug beside it, there today.** LibreOffice ignores every `style:map` rule in a document that has a
`calcext:conditional-formats` block on any sheet. `grind sheet rule` writes only the `style:map`, and leaves the
block where it holds a data bar, colour scale or icon set. So a rule added with grind to such a file is
drawn by grind and missing in LibreOffice, on the other sheets too.

## What ODF and LibreOffice do

Measured with LibreOffice 26.8.4; to be written into `doc/ods-format.md` §3.6 before any code.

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
  `calcext:condition`, or LibreOffice loses them. This fixes the bug above, and comes first.
- **A data bar is not a `Rule`.** It has no condition and no style, and is drawn together with a rule on the same
  cell, so it is a list of its own beside `Sheet::rules`.
- **The core works out the bar, the shells paint it.** `App::get_viewport` hands over each cell's start, length
  and colour as fractions of the cell. The range's smallest and largest value come from the whole range,
  not the visible part.
- **A new bar starts at zero.** It uses the automatic ends and axis, so twice the number is twice the bar and a
  negative one points the other way. Excel's older bars, from the smallest value to the largest, are
  drawn as the file says: there a 0 can have half a bar.
- **grind makes them itself**, on the command line and in every window, and not only keeps the ones a file has.
- **A new bar is a gradient**, as both programs draw by default. A solid one in a file is drawn solid; how
  LibreOffice spells it is not measured.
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

- [ ] Write the measurements above into `doc/ods-format.md` §3.6. Measure what is missing: the defaults of absent
      attributes, solid fills, bars without the number, percent against percentile, text, blank and
      error cells, two bars on one cell, and a bar with a rule.
- [ ] Fix the bug: a rule beside a kept `calcext:` block is written there too, with a loop C test over two sheets.
- [ ] Move data bars out of the "not doing" rows of `doc/not-doing.md` and `doc/conditional-format.md`; add the
      item to R4 in `doc/plan.md`.
- [ ] Core: the model, undo, the bar in the viewport, and ranges that move when rows or columns are inserted.
- [ ] Read and write `.ods`, leaving a bar nobody changed as its own bytes; loop C. `sheet/src/merge.rs` knows
      the element.
- [ ] `grind sheet data-bar` to add, edit, list and remove, with a flag for each property; the projection's node and loop F; the parity file.
- [ ] Agree on the look first: one window drawn with `--render-to`, light and dark, positive and negative, narrow and
      wide columns, beside Excel's and LibreOffice's pictures, and approved by the author.
- [ ] Draw it in every window, in the PDF and in the terminal, with the number readable on top in dark mode too.
- [ ] Add, edit and remove it in every window, beside the conditional-format rules: a range and a colour first, the
      lengths, ends and axis behind them. What a dialog's fields mean is decided once, in the core.
- [ ] Import from `.xlsx`, the 2007 form and the `x14` extension, with the facts in `doc/xlsx-format.md`; then
      `cf-databar` in `scripts/craft-corpus/expected.json`.
- [ ] `examples/sample-sheet.sh`, whose output is held to the schema: the bar needs a sample of its own or a named
      exception there.
- [ ] The user guide, `doc/feature-matrix.md`, `CHANGELOG.md`.

## Caveats

- **Strict validation.** A document with a data bar fails `jing -i`. That is accepted: the
  alternative was to draw and keep the bars of files that have them and never write one.
- **The look is grind's own.** The file holds the colours and lengths but not the border or the tint, so
  LibreOffice draws the same bar in its own way.
- **LibreOffice may change its extension.** It is not a standard, so loop C is what notices.
- **Scrolling.** The range's ends must not be worked out again for every frame of a long column.
- **Out of scope:** colour scales, icon sets, sparklines, and data bars from a `grind build` script.
