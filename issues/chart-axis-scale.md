<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A chart's value axis can start at a chosen value and can be logarithmic

## Problem

A chart's value scale is always computed from its data: `grind_sheet::axis_ticks` picks a step
of 1, 2 or 5 times a power of ten and starts at zero. Two common needs cannot be met:

- **Starting the axis at a chosen value.** A series moving between 92 and 98 is a flat band
  at the top of a chart that starts at zero. There is no way to say "start at 90".
- **A logarithmic axis.** Values spanning several orders of magnitude (populations, growth,
  latencies) squash everything but the largest into the baseline.

`doc/chart-format.md` (the axis section) puts both out of scope: "no manual minimum or maximum
(the scale is computed from the data …), no logarithmic axis". `grind_sheet::chart::Axis`
(`sheet/src/chart.rs`) carries only a title, tick labels and gridlines.

ODF says all three on the style the axis names, in `style:chart-properties`:
`chart:minimum`, `chart:maximum` (rng:10007-10016) and `chart:logarithmic` (rng:10002). A file
LibreOffice wrote with any of them set is drawn with grind's computed scale today, so it does not
look the way it does in LibreOffice.

## Proposal

Read, write and draw a fixed minimum, a fixed maximum and a logarithmic scale on the **value
axis** (the y axis of a bar, line or area chart; a pie has none).

Decisions:

- **Facts first.** Measure against the pinned LibreOffice and record in `doc/chart-format.md`,
  with citations, before code:
  - a minimum above zero: where a bar's or an area's base is drawn (at the minimum, or clipped
    at the plot's edge), and what happens to a value below the minimum or above the maximum;
  - a minimum or maximum with no other attribute: how the ticks are placed between them;
  - a logarithmic axis: where its ticks go (powers of ten only, or 2 and 5 between them), what
    it draws for zero and negative values, where a bar starts, and what an unset minimum
    becomes.
  Anything not measured is `UNVERIFIED` and not built.
- **The maximum comes with the minimum.** They are the same pair of attributes, the same
  question in the same dialog field; building one alone would leave the other read and dropped.
- **Unset stays computed.** Either bound left empty keeps today's automatic scale on that side.
- **The scale stays in `grind-sheet`** (`axis_ticks`), as it is today, so every client draws the
  same ticks.

## To do

- [ ] Facts: the measurements above in `doc/chart-format.md`, each against the pinned LibreOffice
      (a vendored test document per case, its PDF compared), with citations.
- [ ] `grind-sheet`: `Axis` gains a minimum, a maximum and a logarithmic flag; read from and
      written to the axis' style; carried on save (rule 7) and through a LibreOffice round trip
      (loop C).
- [ ] `grind-sheet`: `axis_ticks` and `chart_paint` honour them, including the measured cases
      (values outside the range, a non-positive value on a log axis).
- [ ] CLI: flags on `chart-add` and `chart-edit` (`--y-min`, `--y-max`, `--y-log`), and words
      for *Change the chart* (`verbs::restyle_chart`: `y-min=90`, `y-max=…`, `y-log`,
      `no-y-log`); `doc/cli-parity-sheet.md`.
- [ ] Clients: the value axis' part of each chart dialog or menu. GNOME (the chart dialog's
      y-axis expander), browser, Windows, Mac, terminal (`:chart` words).
- [ ] `doc/chart-format.md` scope line updated; `doc/feature-matrix.md`; user guide via
      `grind text`; `CHANGELOG.md`; a line in `examples/sample-sheet.sh`.

## Caveats

- **A bar chart that does not start at zero misleads.** That is the user's choice to make, but
  the facts step should say what LibreOffice does, and grind should draw the same.
- **Out of scope:** a minimum or maximum on the category axis (bar, line and area charts have
  categories, not a numeric x), a secondary axis, the major and minor interval
  (`chart:interval-major`), and the axis' crossing point (`chart:origin`). Each is its own
  attribute, to be added when a document needs it.
- **Decided against: a broken axis** (the zigzag gap). ODF has no way to say it and LibreOffice
  cannot draw it, so a file would look different in LibreOffice (R1, loop C). A chosen
  minimum covers the same need.
