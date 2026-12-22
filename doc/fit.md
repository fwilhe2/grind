<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Fitting a sheet gently

*Fit Content to Cells*, *Fit Column Width*, `:fit`, `grind sheet fit` and `grind build`'s widening
all ask `grind_sheet::fit::plan` what to write. There is one fit, and it is gentle: it makes room
for what a column has to show, not for its longest text. LibreOffice's optimal width is the other
answer, and it makes a sheet unreadable as often as not: one note in a column of names, or a
title in A1, and column A is as wide as the window.

## Columns

A column holds:

1. **Every number** (a date or a boolean too). A number that does not fit is hashes.
2. **The labels a cell beside them would cut.** Text runs on into an empty neighbour (left-aligned
   to the right, right-aligned to the left, centred either way), and text that can run on asks for
   no width at all. A title in A1, a note under a table, the last column's descriptions: none of
   them widen anything.
3. **Within reason.** The first label in the column is its header, and fits up to five default
   columns. Every other label fits up to twice the median of the labels below the header, or a
   default column where that is wider: the rest of a note far longer than its neighbours is cut.
4. **Text that may wrap** is a label like any other, without a header's due, since it wraps
   rather than being cut. Its longest word always fits. A table styled to wrap throughout keeps
   its short labels on one line, and its wrapped headers wrap over the numbers.
5. **A title on a band.** A label that runs on over cells sharing its fill, such as a white title
   on a coloured row, widens the band's fitted columns evenly until the band holds it. Text run
   off its backdrop is often unreadable.

A cell's indent is part of what each of these measures.

A merge and turned text ask for no width. A column that shows nothing keeps its width: a spacer
column stays a spacer. A column whose text may all run on goes back to the default.

## Rows

An ODF row without a height of its own takes its content's (`style:use-optimal-row-height`), so
fitting a row means removing its height. The gentle fit removes only the heights that no longer
suit their text, once the columns have their new widths. A cell that wraps or breaks its line
needs more lines than the height holds, or two fewer. It counts lines rather than lengths because
every window sets text at its own size. Every other height is the document's choice and stays:
a tall title row, a tight one, a spacer.

A row named on purpose is different: *Fit Row Height* on a selection, `:fit rows`, `grind sheet
fit book.ods 3:7` and a double-click on a row's edge remove the height whatever it was.

## What a shell supplies

The core has no font. Each shell passes its `Metrics` and a `fit::Room`: millimetres per unit
both ways (the terminal's cell is a tenth of an inch across and a default row down), the padding a
cell keeps either side and above and below, and a stretch for a caller measuring in another face
(the CLI measures in Liberation and leaves a quarter more).

## On opening

The setting `view.fit-on-open` (`doc/settings.md`), or *Fit on Open* in any window, makes every
window fit each sheet of a document as it opens it, and
only on screen: `App::show_fit` holds the plan beside the document, the size getters answer with
it, and the writer never sees it. Opening a file therefore changes nothing and marks nothing as
changed. The view lasts until the window's *Fit on Open* is turned off, until *Keep These Sizes*
writes it as one fit, or until a column, a row or a sheet changes: a width set by hand, rows
inserted under it. Off is the default, since a document's own sizes are its author's.
