#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: MIT
#
# Build a sample document that uses **every feature this build supports**, through the CLI
# and nothing else. The document itself is a small household budget — obviously made-up
# numbers, but shaped the way a real one is: a category table with a running total, a
# transaction pasted in after the fact, and a journal sheet that reaches back across to it.
#
#   examples/sample-sheet.sh [output-directory]        # default: ./sample
#   GRIND=target/debug/grind examples/sample-sheet.sh  # a binary other than the one on PATH
#
# This is a living inventory, not a demo: `cli/tests/cli.rs` runs it and fails the build if
# it stops working, and a feature that lands without a line here is a feature nobody can
# see. When you add one, add it below — that is the whole maintenance rule.
#
# What it deliberately cannot show, because nothing can do it yet: moving a sheet; cell
# fonts; sort; find/replace.

set -euo pipefail

# Numbers are spelled en-US on every machine, whatever its LANG or the settings say.
export GRIND_LOCALE=en-US

GRIND=${GRIND:-grind}
# Where this script is, so the generator's source next to it can be found whatever the
# working directory is.
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
out=${1:-sample}
mkdir -p "$out"
book="$out/sample.ods"
session="$out/session.json"
rm -f "$book" "$session" "$out/sample.fods" "$out/sample-copy"

say() { printf '\n=== %s\n' "$1"; }

# The suite is one binary with an app under it, so every spreadsheet verb is `grind sheet
# <verb>`. Wrapped in functions rather than a variable so a path with a space in it still
# works, and so the two levels read as what they are.
sheet() { "$GRIND" sheet "$@"; }
run() { sheet "$@" >/dev/null; }

# --- the document ------------------------------------------------------------------------

say "a new document"
run new "$book" --force
run rename "$book" Sheet1 Budget

say "values: every type a cell can hold, one row per budget category"
run set "$book" A1 'Category'
run set "$book" B1 'Budgeted'
run set "$book" C1 'Actual'
run set "$book" D1 'Difference'
run set "$book" E1 '% of Total'
run set "$book" F1 'Paid'
run set "$book" G1 'Ref'
run set "$book" H1 'Notes'
# Dates typed the way people write them, and a number too long to be one, which stays text.
run set "$book" I1 '30.12.2026'
run set "$book" I1 --today
run set "$book" J1 '2026/12/30'
run set "$book" K1 '12345678901234567890'
run clear "$book" I1:K1
run set "$book" A2 'Housing'
run set "$book" A3 'Groceries'
run set "$book" A4 'Transport'
run set "$book" A5 'Utilities'
run set "$book" A6 'Entertainment'
run set "$book" A7 'Savings'
run set "$book" B2 1800
run set "$book" B3 500
run set "$book" B4 220
run set "$book" B5 260
run set "$book" B6 80
run set "$book" B7 400
run set "$book" C2 1825.50
run set "$book" C3 612.34
run set "$book" C4 179.85
run set "$book" C5 238.10
run set "$book" C6 -12.50          # a cash-back refund; a leading hyphen is a number, not a flag
run set "$book" C7 400
run set "$book" F2 FALSE           # a logical: rent not fully settled yet
run set "$book" F3 TRUE
run set "$book" F4 TRUE
run set "$book" F5 TRUE
run set "$book" F6 TRUE
run set "$book" F7 TRUE
run set "$book" G2 '2091' --text   # forced to text, or it would be the number 2091
printf 'rent increase\nstarting July' | run set "$book" H2 -   # from stdin, newline and all

say "paste: tab-separated rows into a rectangle, in one undo step"
printf 'Subscriptions\t45\nCharity\t25\n' | run paste "$book" A21 -
sheet view "$book" A21:B22 --raw
# Paste Special's Transpose: a row on the clipboard lands as a column.
printf 'Q1\tQ2\tQ3\tQ4\n' | run paste "$book" P1 - --transpose
# Paste Special's Multiply: every number under the paste scaled in place, a formula wrapped.
run set "$book" Q1 100
run set "$book" Q2 '=[.Q1]*2'
run paste "$book" Q1:Q2 1.05 --op multiply --recalc
sheet get "$book" Q2 --formula
# A pasted duration is a number of days, shown with its unit, so a column of them adds up.
printf 'Effort\n2 days\n90 min\n1 week\n' | run paste "$book" R1 -
run set "$book" R5 '=SUM([.R2:.R4])'
sheet view "$book" R2:R4
# An HTML table, as a web page or a word processor puts one on the clipboard, pastes as cells.
printf '<table><tr><th>Supplier</th></tr><tr><td>North<br>Mill</td></tr></table>' |
    run paste "$book" S1 -
sheet view "$book" S1:S2

say "formulas: OpenFormula syntax, stored verbatim"
run set "$book" A8 'Total'
run set "$book" B8 '=SUM([.B2:.B7])'                        # math
run set "$book" C8 '=SUM([.C2:.C7])'
run set "$book" D8 '=[.B8]-[.C8]'
run set "$book" D2 '=[.B2]-[.C2]'                            # per-category over/under, filled below
run set "$book" E2 '=[.C2]/[.$C$8]'                          # an absolute reference to the total
run set "$book" A9 'Largest expense'
run set "$book" B9 '=MAX([.C2:.C7])'                         # statistical
run set "$book" A10 'Groceries actual'
run set "$book" B10 '=VLOOKUP("Groceries";[.A2:.C7];3;FALSE())' # lookup, unsorted
run set "$book" A11 'Categories paid'
run set "$book" B11 '=COUNTIF([.F2:.F7];TRUE())'             # a criterion
run set "$book" A12 'Paid so far'
run set "$book" B12 '=SUMIF([.F2:.F7];TRUE();[.C2:.C7])'     # a criterion over a sum range
run set "$book" A13 'Average spend'
run set "$book" B13 '=AVERAGE([.C2:.C7])'
run set "$book" A14 'Label'
run set "$book" B14 '=[.A2]&" & "&[.A3]'                     # text, via the concatenation operator
run set "$book" A15 'Spend ratio'
run set "$book" B15 '=IF([.B8]=0;0;[.C8]/[.B8])'             # short-circuit
run set "$book" A16 'Mortgage payment'
run set "$book" B16 '=ROUND(PMT(0.0625/12;360;-350000);2)'   # financial, rounded
run set "$book" A17 'Statement date'
run set "$book" B17 '=DATE(2026;8;16)'                       # a date, as a serial number
run set "$book" A18 'Statement time'
run set "$book" B18 '=TIME(9;30;0)'
run set "$book" A19 'Is category text'
run set "$book" B19 '=ISTEXT([.A2])'                         # information

# A rate two formulas multiply by, and nobody wrote down what it is. Left unnamed on purpose:
# it is what `view --roles` calls a `constant-unnamed`, and the point of finding one is that
# `grind sheet name` is the fix. See doc/view-modes.md §4.2.
run set "$book" B20 0.19
run set "$book" C20 '=[.C8]*[.B20]'                          # tax on what was spent
run set "$book" D20 '=[.B8]*[.B20]'                          # tax on what was budgeted

# The twin of paste: replicate one cell's formula across a rectangle, the way a drag handle
# or Ctrl+D does. Relative references shift with the target; `$`-anchored ones do not — D2's
# [.B2]-[.C2] becomes [.B5]-[.C5] at row 5, but E2's [.$C$8] stays pinned to the total row
# wherever it lands.
say "fill: replicate a formula down a column, relative refs shifting and $ ones pinned"
run fill "$book" D2 D3:D7
run fill "$book" E2 E3:E7
sheet get "$book" D5 --formula
sheet get "$book" E5 --formula

# A fill-handle drag continues what the range starts: 1, 2 goes on as 3, 4, …, and two dates on
# months' last days go on by months, staying on them. Each new cell takes its seed's format.
say "extend: a fill-handle drag, continuing a series"
run set "$book" N1 'Week'
run set "$book" N2 1
run set "$book" N3 2
run set "$book" O1 'Month end'
run format "$book" O2:O3 date
run set "$book" O2 2026-01-31
run set "$book" O3 2026-02-28
run extend "$book" N2:O3 N13
sheet get "$book" N13
sheet get "$book" O13

# Beyond the Small Group: functions moved in one decision at a time, each with the evidence
# for it written down (doc/small-group.md's second half, doc/function-coverage.md).
say "functions beyond the Small Group: the classic band every real spreadsheet calls"
run set "$book" L1 'Over budget, unpaid'
run set "$book" M1 '=COUNTIFS([.D2:.D7];"<0";[.F2:.F7];FALSE())'   # several criteria at once
run set "$book" L2 'Second largest expense'
run set "$book" M2 '=LARGE([.C2:.C7];2)'
run set "$book" L3 'Median spend'
run set "$book" M3 '=MEDIAN([.C2:.C7])'
run set "$book" L4 'Rent, to the hundred'
run set "$book" M4 '=ROUNDUP([.C2];-2)'
run set "$book" L5 'Month end'
run set "$book" M5 '=EOMONTH([.B17];0)'
run set "$book" L6 'Working days left'
run set "$book" M6 '=NETWORKDAYS([.B17];[.M5])'
run set "$book" L7 'First month'"'"'s interest'
run set "$book" M7 '=ROUND(IPMT(0.0625/12;1;360;-350000);2)'     # the PMT above, split
run set "$book" L8 'Where the total is'
run set "$book" M8 '=ADDRESS(ROW([.B8]);COLUMN([.B8]))'
run set "$book" L9 'Travel, if budgeted'
run set "$book" M9 '=IFERROR(VLOOKUP("Travel";[.A2:.C7];3;FALSE());0)'   # a miss, caught
run set "$book" L10 'Label'
run set "$book" M10 '=CONCATENATE([.A2];" and ";LOWER([.A3]))'
run set "$book" L11 'Rent, to the next 250'
run set "$book" M11 '=CEILING([.C2];250)'
run set "$book" L13 'Food and fares, the old way'
run set "$book" M13 '=SUMPRODUCT(([.A2:.A7]="Groceries")+([.A2:.A7]="Transport");[.C2:.C7])'   # SUMIFS before there was one
run set "$book" L14 'Biggest spend after housing'
run set "$book" M14 '=COM.MICROSOFT.MAXIFS([.C2:.C7];[.A2:.A7];"<>Housing")'   # Excel's MAXIFS, as ODF spells it
run set "$book" L15 'Smallest spend'
run set "$book" M15 '=COM.MICROSOFT.MINIFS([.C2:.C7];[.C2:.C7];">0")'          # the refund is not spending
run set "$book" L16 'Rent, for a letter'
run set "$book" M16 '="Rent: "&FIXED([.C2];2)'                               # a number as text, with separators
run set "$book" L17 'A tenth of months spend more than'
run set "$book" M17 '=AVERAGE([.C2:.C7])+LEGACY.NORMSINV(0.9)*STDEV([.C2:.C7])'   # if spending were normal
run set "$book" L18 'Share of spending below rent'
run set "$book" M18 '=COM.MICROSOFT.NORM.S.DIST(([.C2]-AVERAGE([.C2:.C7]))/STDEV([.C2:.C7]);TRUE())'
run set "$book" L19 'Chance a bill is at most 30'
run set "$book" M19 '=COM.MICROSOFT.GAMMA.DIST(30;4;5;TRUE())'           # Excel's GAMMA.DIST, shape 4, scale 5
run set "$book" L20 'The last three actuals'
run set "$book" M20 '=SUM(OFFSET([.C7];-2;0;3))'                          # a reference, moved and sized
run set "$book" L21 'An actual, by address'
run set "$book" M21 '=INDIRECT("C"&3)'                                    # a reference spelled as text
run set "$book" L22 'Transport, looked up'
run set "$book" M22 '=COM.MICROSOFT.XLOOKUP("Transport";[.A2:.A7];[.C2:.C7];"none")'   # Excel's XLOOKUP
run set "$book" L23 'Every category'
run set "$book" M23 '=COM.MICROSOFT.TEXTJOIN(", ";TRUE();[.A2:.A7])'      # Excel's TEXTJOIN
run set "$book" L24 'Rent ranks, ties shared'
run set "$book" M24 '=COM.MICROSOFT.RANK.AVG([.C2];[.C2:.C7])'           # Excel's RANK.AVG
run set "$book" L25 'Rent, up to a step of 50'
run set "$book" M25 '=COM.MICROSOFT.CEILING.MATH([.C2];50)'              # Excel's CEILING.MATH
run set "$book" L26 'Months of the year so far'
run set "$book" M26 '=DATEDIF(DATE(2026;1;1);DATE(2026;9;30);"m")'      # whole months between dates
sheet view "$book" L1:M26

say "number formats: display only, the value never moves"
run format "$book" B2:C8 currency --symbol '€' --grouping --decimals 2
run format "$book" E2:E7 percent --decimals 1
run format "$book" B17 date
run format "$book" B18 time
run format "$book" F2:F7 boolean
run format "$book" B9 general                               # back to the plain value
run format "$book" B11 number --decimals 0                   # a count, not money
run format "$book" B12 currency --symbol '€' --grouping --decimals 2
run format "$book" B13 currency --symbol '€' --grouping --decimals 2
run format "$book" B15 percent --decimals 1
run format "$book" B16 currency --symbol '€' --grouping --decimals 2 --locale de-DE  # 2.155,01 €
run set "$book" T1 37:30                                    # a length of time, past a day
run format "$book" T2 duration
run format "$book" T3 fraction
run set "$book" T3 '3 1/2'                                  # typed as it is shown
sheet view "$book" T1:T3

# Colours may be named as well as spelled in hex: the names are the palette in
# `style::PALETTE`, which lives in the core so that a name here and a swatch in a GUI write
# the same attribute. Anything outside it is still a plain #rrggbb.
say "cell styling"
run style "$book" A1:H1 --bold --background silver --align center --border '0.5pt solid navy'
run style "$book" A2:A7 --italic --color navy
run style "$book" H2 --wrap --valign top --size 9pt
run style "$book" B8 --bold --align right
run clone-format "$book" B8 C8:E8                           # B8's look across the row, values kept

# A length is ODF's own, in whatever unit it was written — LibreOffice respells them all in
# centimetres on the way through, which is its business rather than the document's.
say "column widths and row heights"
run width "$book" A:A 4cm
run width "$book" H:H 3.5cm
run height "$book" 1:1 8mm
# The rest fitted to what they show, measured in the bundled Liberation faces — the window's
# double-click on a header edge, from the command line.
run fit "$book" B:G

# A chart tracks ranges, not values, the way a formula does — moving the data it points at
# moves the chart with no separate step. `--from` reads a table the way the window's Insert
# Chart does: the heading row names the two series, the Category column the bars, and each
# column of figures is a series because the figures are taller than they are wide. A bar or a
# line is one colour per series, a pie one per slice (`series_color`'s own cycle); a colour
# picked by hand — `--point-color`/`--series-color` — is a sticky override that survives every
# later save, which is what `chart-style` is for.
say "chart: bar, line, pie and area, tracking ranges rather than values"
run chart-add "$book" --from A1:C7 --title "Budget against actual" \
  --x-axis-label Category --y-axis-label Budgeted --y-gridlines true \
  --x 1cm --y 30cm --width 12cm --height 8cm
sheet chart-list "$book"
run chart-style "$book" 0 --point-color 0.0=red   # Housing's budgeted bar, picked by hand
run chart-reshape "$book" 0 --x 1cm --y 30cm --width 14cm --height 9cm

# An axis draws its own tick labels — the categories along x, the value scale up y — and
# either can be switched off. `chart-edit` changes what a chart *is* after the fact: its type,
# its ranges and its axes, in one undo step, keeping a colour picked by hand on any series
# still pointing at the same range.
say "chart: edit what one is after the fact, and switch an axis' own labels off"
run chart-edit "$book" 0 --x-tick-labels false --x-axis-label ""

# The value axis starts at zero and ends above the largest value unless told otherwise. `auto`
# hands an end back to the data; `--y-log true` counts in powers of ten.
say "chart: where the value axis starts and ends"
run chart-edit "$book" 0 --y-min 50 --y-max 1000
run chart-edit "$book" 0 --y-min auto --y-max auto

# Spelled out in full, which is how to say anything `--from` would read differently: a pie
# runs clockwise from twelve o'clock unless told `--clockwise false`, and says so in the file,
# and its legend names each slice — at the bottom here, rather than a new chart's end.
say "chart: a pie of the same categories, coloured per slice by default"
run chart-add "$book" --type pie --categories A2:A7 --series C2:C7 --legend bottom \
  --x 16cm --y 30cm --width 10cm --height 8cm

# A chart as a picture for a slide or a web page: the ending says SVG or PNG.
say "chart: saved as a picture"
run chart-export "$book" 0 "$out/chart.svg"
run chart-export "$book" 1 "$out/chart.png"

say "export-pdf: every sheet on the paper it asks for, and one of them on A5 landscape"
run export-pdf "$book" "$out/sample-sheet.pdf"
run export-pdf "$book" "$out/sample-sheet-a5.pdf" --sheet Budget --paper a5-landscape

# Bands of an area chart, one series over the next as the figures run down the categories.
say "chart: an area chart of budget and actual"
run chart-add "$book" --type area --categories A2:A7 --series B2:B7=B1 --series C2:C7=C1 \
  --legend bottom --x 27cm --y 30cm --width 12cm --height 8cm

# A table listed newest first is drawn from the right, so time still runs left to right;
# `--from` does that on its own when the dates run downwards, and `--reversed` says it by hand.
say "chart: the same bars, drawn from the right"
run chart-add "$book" --type bar --categories A2:A7 --series B2:B7=B1 --reversed true \
  --x 40cm --y 30cm --width 10cm --height 8cm

say "hide: a column or row by hand"
run hide "$book" D
sheet hide "$book"
# Left hidden, so the GTK shell's own marker over D has something to show and unhide.

# A merge draws its top-left cell over the whole range; what the others hold stays, out of
# sight, and comes back on `--unmerge`.
say "merge: one note across the width of the table"
run set "$book" A24 'Budget figures are monthly; actuals are paid to date.'
run merge "$book" A24:H24
sheet merge "$book"

# What a window's details pane or inspector says about a selection, and the verbs it offers.
say "inspect: what the table is and what can be done with it"
sheet inspect "$book" A1:H8

# What a cell reads and what reads it, two levels deep: the total of what was spent, and the
# share of it each category's percentage divides by.
say "dependencies: where the total comes from and what it feeds"
sheet dependencies "$book" C8 --depth 2

# A checkbox's state is the cell it is linked to: ticking writes TRUE there, so a formula can
# count the ticks.
say "checkbox: one per category, ticked once it is paid"
run set "$book" I2 TRUE
run checkbox "$book" J2 --link I2
run checkbox "$book" J3 --link I3
run checkbox "$book" J3 --toggle
sheet checkbox "$book"

# A comment is read by pointing at its cell. Nothing signs or dates one unless it is told to.
say "comment: a question on a cell, signed, dated and kept open, and another taken away"
run comment "$book" C5 'Is the deposit in this?
Ask the landlord.' --author Ana --date 2026-08-20T09:30:00 --show
run comment "$book" C6 'Checked'
run comment "$book" C6 --remove
sheet comment "$book"

# A link is on a cell's text. grind keeps it and says where it goes; it opens nothing by itself.
say "link: a cell that goes to a web page, one that goes to another cell, and one taken away"
run link "$book" M28 'https://example.org/?a=1&b=2' --text 'Tariffs'
run link "$book" M29 '#Budget.B3'
run link "$book" M29 --remove
sheet link "$book"

# A conditional-format rule: a formula that is true at a cell draws it differently. Written from
# the range's top-left and moved down it the way a fill moves a formula, so `$I2` reads each
# row's own tick — and a paid category turns green, which is what the checkbox is *for*.
say "rule: a ticked category's row turns green"
run rule "$book" A2:C7 '[.$I2]=TRUE()' --background green
sheet rule "$book"

# What may be typed into a cell: a list, offered by every window, and a number with a bound of its
# own. What the cells hold already stays, and an entry that is not accepted is refused in the
# rule's words, which is what the `if` shows.
say "validate: a list, a whole number with a message, a warning, and one taken away"
run validate "$book" N2:N9 --list Cash Card Transfer --help-text 'How it was paid'
run validate "$book" O2:O9 --whole 1..5 --error-title Rating --error 'One to five'
run validate "$book" P2:P9 --date '>=2026-01-01' --warn --no-empty
run validate "$book" Q2:Q9 --from A2:A7 --sorted
run validate "$book" Q2:Q9 --clear
run set "$book" N2 Card
if sheet set "$book" O2 6; then
    echo "a rating of 6 was accepted" >&2
    exit 1
fi
sheet validate "$book"

say "recalculate the whole document"
run recalc "$book"

# --- reading it back ---------------------------------------------------------------------

say "view: what a person sees"
sheet view "$book" A1:H8

say "view --raw: what the file stores"
sheet view "$book" B2:C4 --raw

say "get: one cell, its stored value, and its formula"
sheet get "$book" B17
sheet get "$book" B17 --raw
sheet get "$book" B8 --formula
sheet get "$book" B8 --input                              # what an editor would show
sheet get "$book" G2 --input                               # and the ' that keeps 2091 text

# Setting a style replaces it, so "bold as well" is a read, a field and a write — which is
# exactly what a toolbar's bold button does, and it needs this to read first.
say "--show: how a cell looks, and how its value is spelled"
sheet style "$book" A1 --show
sheet format "$book" B16 --show                           # the flags that recreate it
sheet width "$book" A:H                                    # only the columns that were sized

# A name is what makes a formula say what it means: `SUM(budgeted)` rather than
# `SUM([.B2:.B7])`. An address becomes a named *range*, written absolute and
# sheet-qualified so it means the same thing read from anywhere; a target starting with `=`
# becomes a named *expression* instead, and one name may build on another.

say "name: a named range, and an expression over it"
run name "$book" budgeted B2:B7
sheet name "$book" budgeted
run name "$book" biggestBudget '=MAX(budgeted)'
run set "$book" J1 '=SUM(budgeted)'
run set "$book" J2 '=biggestBudget'
sheet view "$book" J1:J2 --raw

# Which rows a filter hides is derived from the values, never stored — so it follows an
# edit without anyone recomputing it, and the file's `table:visibility="filter"` marks are
# written from the same answer a shell draws from.

say "filter: keep a set of values in one column, hide the other rows"
run filter "$book" A1:H7 A=Groceries A=Transport
sheet filter "$book"
run filter "$book" --clear
# Put it back, so the document this script leaves behind actually has one to look at: the
# GTK shell draws a dropdown button in every heading cell of the range.
run filter "$book" A1:H7 A=Groceries A=Transport

say "filter: numbers above one bound and below another, whatever they turn out to be"
amounts="$out/amounts.fods"
run new "$amounts" --force
printf '%s\n' 'Who,Amount' 'Rent,6000' 'Food,200' 'Car,1500' | sheet import-csv "$amounts" -
run filter "$amounts" A1:B4 'B>1000<5000'
sheet filter "$amounts"

# A subtotal steps over the rows the filter hides, where a SUM counts them all.
run set "$book" L12 'Spend shown'
run set "$book" M12 '=SUBTOTAL(109;[.C2:.C7])'
sheet get "$book" M12
# Excel's AGGREGATE says what to skip: 5 is hidden rows, filtered or not, but not errors.
run set "$book" L27 'Spend shown, Excel'"'"'s way'
run set "$book" M27 '=COM.MICROSOFT.AGGREGATE(9;5;[.C2:.C7])'

# Format as table: Excel's own feature, built from constructs this build already writes on
# their own — the filter above, alternating `style:style` shading, an ordinary `SUM` formula
# for the totals row, and a `table:named-expressions` entry. One undo step, and — since ODF
# has nothing resembling a persisted table object — no "un-format" to match: clearing the
# effects means clearing the filter, restyling the cells and deleting the name by hand, same
# as after LibreOffice's own Table ▸ AutoFormat. Run on a copy, on a table big enough that the
# banding and the totals row are actually visible — six rows barely alternates — rather than
# on the eight-column budget above, so the filter it leaves on "$book" for the GTK shell to
# draw is also not disturbed.

say "a new spreadsheet from a starter: shared expenses, worked out — who owes whom"
run new "$out/expenses.fods" --from shared-expenses --force
sheet get "$out/expenses.fods" H5

say "format-table: autofilter, banding, a totals row and a name — over a table with some size"
cp "$book" "$out/table.fods"
run add "$out/table.fods" Inventory
cat > "$out/inventory.csv" <<'CSV'
SKU,Item,Category,Qty,Unit Price
A-1001,Oak board 2m,Lumber,12,34.50
A-1002,Oak board 3m,Lumber,8,49.90
A-1003,Pine board 2m,Lumber,20,18.75
A-1004,Pine board 3m,Lumber,15,26.40
B-2010,Wood glue 750ml,Adhesives,24,11.25
B-2011,Wood glue 5l,Adhesives,3,62.00
B-2012,Epoxy resin kit,Adhesives,6,28.40
C-3300,Sanding disc 120g,Abrasives,15,18.75
C-3301,Sanding disc 240g,Abrasives,18,17.10
C-3302,Sanding block,Abrasives,30,4.25
D-4010,Router bit set,Tools,4,89.00
D-4011,Chisel set,Tools,7,54.50
D-4012,Hand plane,Tools,5,72.00
D-4013,Clamp 300mm,Tools,16,9.80
E-5001,Oak dowel 8mm,Lumber,50,0.65
E-5002,Oak dowel 10mm,Lumber,40,0.85
F-6000,Finish oil 1l,Finishing,10,15.20
F-6001,Polyurethane 1l,Finishing,9,16.90
F-6002,Wax paste,Finishing,14,7.40
G-7000,Safety glasses,Safety,25,3.10
CSV
run import-csv "$out/table.fods" "$out/inventory.csv" --at Inventory.A1
run format-table "$out/table.fods" Inventory.A1:E21 --totals
sheet name "$out/table.fods" Table1
sheet view "$out/table.fods" Inventory.A1:E22
sheet view "$out/table.fods" Inventory.D22:E22 --formulas   # the totals row's SUM, over 20 rows

# The totals row is not only a sum: `--totals FUNC` picks any of Excel's own totals-row
# aggregates, each of which is a Small Group function (`TotalsFunction`), one for the whole
# row, with the function's own word in the leftmost column instead of "Total". A column the
# aggregate has no answer for — `AVERAGE` over a column of SKUs — is left blank, rather than
# given a formula whose cached value would have to be an error.

say "format-table --totals average: the same composite, a different aggregate"
cp "$book" "$out/averages.fods"
run add "$out/averages.fods" Inventory
run import-csv "$out/averages.fods" "$out/inventory.csv" --at Inventory.A1
run format-table "$out/averages.fods" Inventory.A1:E21 --totals average --name Stock
sheet view "$out/averages.fods" Inventory.A22:E22               # "Average", then the answers
sheet view "$out/averages.fods" Inventory.D22:E22 --formulas    # AVERAGE, not SUM

# A second sheet, and a formula on it reaching across to the first. Renaming rewrites the
# formulas that mention the old name. Deleting leaves a formula naming the deleted sheet to go
# stale, which the warning on stderr says out loud and `sheet recalc` turns into an error — but a
# range across sheets that ends on it narrows to the next sheet inward. Deleting is undoable: the
# inverse carries the whole sheet, so the cells come back.

say "sheets: add, write across one, sum a cell across both, count by two criteria, by band and over two ranges, rename, and delete"
run add "$book" Journal
run set "$book" Journal.A1 'category count check'
run set "$book" Journal.B1 '=COUNT([$Budget.$B$2:.$B$7])'
run rename "$book" Journal Archive
run set "$book" Archive.B2 200
run set "$book" Archive.B3 '=SUM([$Budget.$B$2:$Archive.$B$2])'
run set "$book" Archive.B4 '=SUM(COUNTIF([$Budget.$B$2:.$B$7];{">300";">1000"}))'
run set "$book" Archive.B5 '=INDEX(FREQUENCY([$Budget.$B$2:.$B$7];{250;1000});2)'
run set "$book" Archive.B6 '=COUNT([$Budget.$B$2:.$B$7]~[.B2:.B5])'
sheet view "$book" Archive.A1:B6 --raw
run --session "$session" remove "$book" Archive
run --session "$session" undo "$book"
run move "$book" Archive 1
run move "$book" Budget 1

# A sheet put out of sight keeps its cells and its formulas; the heading row stays put while the
# rest of the budget scrolls.
say "sheets: hide one, and freeze the heading row"
run hide-sheet "$book" Archive
sheet hide-sheet "$book"
run freeze "$book" Budget.A2
sheet freeze "$book"

say "printing: the budget's own columns, its heading row at the top of every page"
run print-range "$book" Budget.A:D
run print-repeat "$book" Budget.1
sheet print-range "$book"
sheet print-repeat "$book"

# Rows made and taken away in the middle of a table, every reference following
# (doc/insert-rows.md): the total grows over the new rows, and a deleted cell's reader is #REF!.
# A checkbox moves with its cell and its link follows; a chart's ranges follow too.
say "rows: insert and delete, references, checkboxes and charts following"
run new "$out/rows.fods" --force
printf '10\n20\n30\n' | run paste "$out/rows.fods" A1 -
run set "$out/rows.fods" B1 '=SUM([.A1:.A3])'
run set "$out/rows.fods" C1 '=[.A3]'
run checkbox "$out/rows.fods" E4 --link F4
run chart-add "$out/rows.fods" --series A1:A3
run insert-rows "$out/rows.fods" A2 --count 2
sheet checkbox "$out/rows.fods"
sheet get "$out/rows.fods" B1 --formula
run delete-rows "$out/rows.fods" A5
sheet get "$out/rows.fods" C1 --formula
run insert-cols "$out/rows.fods" A1      # the same sideways: C1 now reads from B
sheet get "$out/rows.fods" D1 --formula
run delete-cols "$out/rows.fods" A1

# Rows ordered by a column, ties broken by another (doc/sort.md): the heading stays, text goes
# in the locale's order, and each row's formula moves with it.
say "sort: by score, largest first, then by name"
run new "$out/sorted.fods" --force
printf 'Name\tScore\tDouble\nbanana\t3\nÄpfel\t1\napple\t3\nzebra\t2\n' | run paste "$out/sorted.fods" A1 -
run set "$out/sorted.fods" C2 '=[.B2]*2'
run fill "$out/sorted.fods" C2 C3:C5
run sort "$out/sorted.fods" A1:C5 B:desc A --header
sheet view "$out/sorted.fods"

# Words with a rank of their own, ordered by a list that says it: best first, and what the list
# does not have after it.
say "sort --order: by a rating, best first"
run new "$out/rated.fods" --force
printf 'Tool\tRating\nsaw\tgood\nfile\tnot rated\nplane\texcellent\nrasp\tslow\n' | run paste "$out/rated.fods" A1 -
printf 'slow\nusable\ngood\nexcellent\n' | run paste "$out/rated.fods" D1 -
run name "$out/rated.fods" Ratings D1:D4
run sort "$out/rated.fods" A1:B5 B:desc --order B=Ratings --header
sheet view "$out/rated.fods"

say "info: what kind of document it is, sheets, extents, formula counts, names"
"$GRIND" info "$book"          # suite level: it reads the kind out of the file

say "json: every command is machine-readable"
sheet --format json get "$book" E2

say "fmt: the stored form, the display form a formula bar shows, and back"
sheet fmt '=SUM([.A1:.A2])*-2^2'
sheet fmt --display '=SUM([.A1:.A2])*-2^2'
sheet fmt --from-display '=SUM(A1:A2)*-2^2'
sheet fmt --friendly '=RATE([.A1];-100;1000;0;0;0.05)'   # read-only: full names, labelled args
sheet fmt --friendly --inline '=RATE([.A1];-100;1000;0;0;0.05)'  # the same, on one line

say "eval: what a formula would say at a cell, storing nothing"
sheet eval "$book" B25 '=SUM([.B2:.B4])*2'
say "eval --trace: the same formula taken apart, every sub-expression and what it comes to"
sheet eval "$book" B25 '=IF([.B2]>0;SUM([.B2:.B4])*2;0)' --trace
say "eval --with: what if a cell held something else — for this evaluation only"
sheet eval "$book" B25 '=IF([.B2]>0;SUM([.B2:.B4])*2;0)' --with B2=-1 --trace
say "eval --pretty: a long formula laid over lines, each line's answer beside it"
sheet eval "$book" B25 '=IF([.B2]>0;ROUND(SUM([.B2:.B4])*1.19;2)&" incl. VAT";"nothing")' --pretty --width 30 --trace

say "calculations: everything the document computes, and what it calls to do it"
sheet calculations "$book"
sheet calculations "$book" --filter sum    # by function name, address, sheet or formula text

say "functions: what this build implements"
sheet functions | tail -1
sheet functions --long --filter vlookup    # spec signature, friendly one, category, summary

# --- editing safely ----------------------------------------------------------------------

say "dry run: apply and report, write nothing"
sheet --dry-run set "$book" B2 0

say "session: undo across invocations"
run --session "$session" set "$book" B2 0
sheet --session "$session" get "$book" B2
run --session "$session" undo "$book"
sheet --session "$session" get "$book" B2
run --session "$session" redo "$book"
run --session "$session" undo "$book"

say "clear: a cell, a whole rectangle, and a formula while keeping its value"
run set "$book" J3 'scratch'
run clear "$book" J3
run clear "$book" A21:B22                                   # the pasted rows, in one step
run clear "$book" B9 --formula-only

say "find and replace: every cell holding some text, then one category renamed"
sheet find "$book" 'sum('                                  # the formula bar's text, so a formula
run replace "$book" Entertainment Leisure --whole-cell      # one undo step, however many cells

say "meta: a title and an author, which travel with every copy"
"$GRIND" meta "$book" --title "Household budget" --author "Sample Author"

say "convert: the same document as flat XML"
"$GRIND" convert "$book" "$out/sample.fods" >/dev/null   # suite level, like info
"$GRIND" --anonymous meta "$out/sample.fods"              # and the author out of that copy
# A name that says nothing gets the form the setting document-form chooses: here the package.
GRIND_DOCUMENT_FORM=package "$GRIND" convert "$book" "$out/sample-copy" >/dev/null

# --- CSV and TSV: the one non-ODF format, in and out ---------------------------------------
# The delimiter is read out of the file rather than out of its name, so the German export
# below — semicolons, and `1.234,50` for a number — opens with no more than a `--locale`. What
# a field *means* is the same typing rule `set` uses, with the four guards that keep a file's
# own data: `007` stays a product code, `NaN` stays a name, a leading `=` stays text unless
# asked for, and an ISO date becomes a date only under `--dates`.

say "import-csv: a supplier's export, semicolons and German numbers"
cat > "$out/supplier.csv" <<'CSV'
Artikel;Bestellnr;Menge;Preis
Schraube;007;120;1.234,50
Mutter;A-15;80;0,75
"Winkel, gross";B-2;12;19,99
CSV
run import-csv "$out/sample.fods" "$out/supplier.csv" --at 'Archive.A10' --locale de-DE
sheet view "$out/sample.fods" Archive.A10:D13

say "import-csv: dates, ISO only, from standard input"
printf 'Datum;Betrag\n2026-03-15;100\n2026-04-01;250\n' \
  | run import-csv "$out/sample.fods" - --at 'Archive.F10' --dates --delimiter semicolon
sheet view "$out/sample.fods" Archive.F10:G12

say "export-csv: what each cell shows, quoted only where it must be"
sheet export-csv "$out/sample.fods" Archive.A10:D13

say "export-csv: a tab file, and the formulas rather than their answers"
sheet export-csv "$out/sample.fods" A1:D3 --delimiter tab
sheet export-csv "$out/sample.fods" B8:E8 --formulas

# --- the document's own locale: how it spells its numbers ----------------------------------
# A document may say what language it is in (`doc/ods-format.md` §5.2). One that says German
# shows `1234,5` for a number with no format, reads `1,5` typed into it as one and a half — and
# `2.5` as two and a half too, saying so, since German could not have meant it — and
# gives a format made in it German separators that it keeps wherever it is opened. No cell's
# value changes: this is how the document speaks, not what it holds. A document of its own, so
# the budget above keeps the spelling every other line of this script prints.

say "locale: a document born German, typed into and shown the German way"
german="$out/german.fods"
run new "$german" --force --locale de-DE
sheet locale "$german"
run set "$german" A1 '1,5'                                  # one and a half
run set "$german" A2 '1.234,5'
run set "$german" A4 '2.5'                                  # the other spelling: read as 2,5, and said
run set "$german" A3 '=[.A1]+[.A2]'
run format "$german" A3 number --grouping --decimals 2      # 1.236,00, and German for good
sheet view "$german" A1:A4
sheet get "$german" A3 --raw                                # the value is the same number

say "locale: taken away again — the plain numbers follow, the format keeps its own"
run locale "$german" --clear
sheet view "$german" A1:A3

say "locale: one spelling again — the German format follows the document, text numbers count"
run set "$german" A5 "'7,25"                                # text, spelled the German way
"$GRIND" lint "$german" || true                             # mixed-locale, number-as-text
sheet view "$german" A1:A5 --findings                       # the same, on each cell it is about
run normalize-locale "$german" --recalc 2>/dev/null
sheet view "$german" A1:A5

# --- R6: a flat document edits in place ---------------------------------------------------
# Editing a `.fods` rewrites the one element that changed and leaves every other byte alone,
# which is what makes these files live in git the way source files do. Shown against a copy,
# with `diff` counting the lines rather than a claim in a comment.

say "minimal diff: one cell changed, one element rewritten"
cp "$out/sample.fods" "$out/before.fods"
run set "$out/sample.fods" B2 2200                          # a rent increase, mid-year
printf 'changed lines: %s of %s\n' \
  "$(diff "$out/before.fods" "$out/sample.fods" | grep -c '^[<>]')" \
  "$(wc -l < "$out/before.fods")"

# What the edit *means*, rather than which lines moved: `grind diff` reads both versions.
say "diff: the same edit, as the cell it changed"
"$GRIND" diff "$out/before.fods" "$out/sample.fods"

# Somebody else changed another cell of the version before: both changes in one file.
say "merge: the rent increase and somebody else's note, from the version before both"
cp "$out/before.fods" "$out/theirs.fods"
run set "$out/theirs.fods" H40 'Checked by the landlord'
"$GRIND" merge "$out/before.fods" "$out/sample.fods" "$out/theirs.fods" -o "$out/merged.fods"
"$GRIND" diff "$out/sample.fods" "$out/merged.fods"

# B8 is `=SUM([.B2:.B7])`, so the edit above left the document disagreeing with itself: the
# formula is one claim and its cached value is another, and ODF has no dirty bit to write.
# The warning on stderr is the only thing standing between that and a file everyone —
# LibreOffice included — displays a stale total from. Recalculating is a separate command on
# purpose: this build implements the Small Group, and a document using anything outside it
# would lose good cached values to #NAME?.

say "stale: the edit above invalidated a total, and said so"
sheet get "$out/sample.fods" B8 --raw
run recalc "$out/sample.fods"
sheet get "$out/sample.fods" B8 --raw

# What a GUI does on every commit, and what the CLI does only when asked: the edit and the
# recalculation it causes land as one change, so one `undo` takes back both. It is skipped
# — with a warning — when recalculating would replace a cached value this build cannot
# reproduce, which is the same honesty `recalc` prints.

say "set --recalc: the edit and its ripple, in one step"
run set "$out/sample.fods" B2 2250 --recalc                 # a further adjustment
sheet get "$out/sample.fods" B8 --raw

# --- view modes: what the document means, derived ------------------------------------------
# `doc/view-modes.md`. Every cell already *has* a role — an input, a computed value, a label,
# an unnamed constant three formulas multiply by — and the document implies which without
# anybody applying a style by hand. None of this is written to the file: the three flags below
# are readings of it, and the same document saved after them is byte-identical. That is why
# they are here rather than in a GUI's menu, and it is the accessible surface for a feature
# whose entire output in a window is colour.

say "roles: what each cell is, derived and never stored"
sheet view "$book" A1:D8 --roles
sheet view "$book" B20:D20 --roles          # the unnamed rate two formulas multiply by

say "names: where a named expression lives, shown in the grid"
sheet view "$book" A1:D8 --names

say "formulas: the source rather than the value"
sheet view "$book" B8:E8 --formulas

# The larger half of inline names: a formula bar that says what a formula *means*. The file
# stores `[$Sheet1.$B$2:.$B$7]` and the reading says `budgeted`, and it is one option on the
# same printer rather than a second grammar — what it prints reads back in.

say "formulas --names: the same formulas, read through the names"
sheet view "$book" B8:E8 --formulas --names

# --- the projection: the whole document as plain text --------------------------------------
# `doc/dsl.md` layer 0. The same document a third way — after the package and the flat form —
# spelled as something a person writes in any editor and a diff can read. It is a *file format*
# and a *view*: this is what a `.grind` holds and what a shell's code view will show, from one
# function. The token map and the span map come from the writer rather than from a highlighter,
# which is why `--tokens` and `--anchors` exist here before any window draws them.

say "project: the document as its projection"
sheet project "$book"

say "project --anchors: which cell each piece of that text is"
sheet project "$book" --anchors

# It is a *form* as much as a view, so the verb that moves a document between forms reaches it
# — no `export` verb, because an export is one-way and this is not (`doc/dsl.md` §3).
say "convert: the same document a third way"
"$GRIND" convert "$book" "$out/sample.grind" >/dev/null   # suite level, like info

# And it reads back: the form is sniffed from the first line, never from the name, so every
# command already takes one.
say "every command takes a projection, because kind decides and nothing else does"
sheet view "$out/sample.grind" A1:D8

# R6 for the third form (D5). Editing one cell of a `.grind` rewrites one *value* and leaves the
# rest of the file — its comments, its blank lines, the columns somebody lined up by eye — byte
# for byte as it was. That is the same promise a `.fods` gets from `odf/source.rs`, and it is why
# a projection is worth keeping in git.
say "one cell edited is one line of diff"
cp "$out/sample.grind" "$out/sample-before.grind"
sheet set "$out/sample.grind" B2 9999 >/dev/null
diff -u "$out/sample-before.grind" "$out/sample.grind" | tail -n +3 || true

# --- rename: a refactoring, not a relabelling ----------------------------------------------
# `doc/dsl.md` §6.5's first row. Renaming a sheet used to leave every formula naming it
# pointing at nothing; now the rename carries them — formulas, named expressions and chart
# ranges alike — in one undo step. It is an AST rewrite re-serialised by the printer, never a
# textual substitution, so a name that needs quoting comes back quoted and a string that happens
# to spell the old name is left alone.

say "rename: the sheet, and everything that named it"
cp "$book" "$out/renamed.fods"
sheet rename "$out/renamed.fods" Budget Ledger >/dev/null
sheet view "$out/renamed.fods" B8:B8 --formulas
sheet name "$out/renamed.fods" budgeted   # the named expression followed too

# The same refactoring for a *name*: `budgeted` becomes `planned`, and `SUM(budgeted)` in J1,
# `biggestBudget`'s own definition and every other use follow — an AST rewrite again, so the
# function `RATE(…)` or a string spelling the old name would be left alone.
say "rename: a name, and every formula and name that uses it"
sheet name "$out/renamed.fods" budgeted --rename planned >/dev/null
sheet view "$out/renamed.fods" J1:J1 --formulas
sheet name "$out/renamed.fods" biggestBudget

# And the inverse of extracting one: `biggestBudget` written back into J2 as the `MAX(planned)`
# it stood for, and the name deleted — one undo step, and the answer is the same.
say "inline: a name, written into every formula that used it"
sheet name "$out/renamed.fods" biggestBudget --inline >/dev/null
sheet view "$out/renamed.fods" J2:J2 --formulas

# Extract a constant, the other direction: the 1.19 in K1 moves into the empty K2, K2 is named
# `vat`, and K1 reads `vat` — one undo step, refused if the answer would change.
say "extract: a number in a formula becomes a named input cell"
sheet set "$out/renamed.fods" K1 '=[.J1]*1.19' >/dev/null
sheet extract "$out/renamed.fods" K1 1.19 --to K2 --name vat >/dev/null
sheet view "$out/renamed.fods" K1:K2 --formulas

# The tape (experimental): a scratch calculator whose lines read each other by #n or by name,
# and which saves as a spreadsheet — one row per line, names as named ranges.
say "calc: scratch lines, saved as a spreadsheet"
"$GRIND" calc 'vat = 19%' 'net = 1200' 'net * (1 + vat)' '#3 / 12' --save "$out/tape.fods" --force
sheet view "$out/tape.fods" A1:B4

# --- lint: what the document says about itself ---------------------------------------------
# `doc/dsl.md` §4.3. The rules are about *documents*, which is why no third-party linter can
# have them: a cached value that disagrees with its formula, a formula naming a sheet that is
# gone or reading a cell that is empty, and — the row that earns the feature — anything a
# `.grind` of this document would not carry, by name and by address. Nothing is written.

say "lint --rules: what it checks"
sheet lint "$book" --rules

say "lint: this document — the two charts are the projection's one named gap, by name"
sheet lint "$book"

# A stale cached value is the case worth showing, so one is made on purpose: setting a cell a
# formula reads, without recalculating, leaves the document saying two different things about
# the same cell. `grind lint` is how a script finds that out; `grind sheet recalc` fixes it.
say "lint: a cached value that no longer agrees with its formula"
cp "$book" "$out/stale.fods"
sheet set "$out/stale.fods" B2 1 >/dev/null
sheet lint "$out/stale.fods" || true       # an error exits non-zero, so CI can gate on it

# The two mistakes that survive every review: a number typed over one cell of a filled formula,
# and a total whose range stops a row short. Each finding names the formula that was meant.
say "lint: a number typed over a filled formula, and a sum one row short"
cp "$book" "$out/mistakes.fods"
sheet set "$out/mistakes.fods" D4 250 >/dev/null
sheet set "$out/mistakes.fods" C8 '=SUM([.C2:.C6])' >/dev/null
sheet lint "$out/mistakes.fods" --off misspelt --off unspellable --off stale-value

# --- spelling: the words in text cells -------------------------------------------------------
# `doc/spelling.md`, "In a spreadsheet". Only typed text is checked — never a number, a date or a
# formula's result — and every misspelt word comes with its cell and where in it the word starts,
# so the correction is a second command fed by the first. `grind settings set spelling.spreadsheet off`
# turns it off for every spreadsheet, which this script leaves alone: it is the person's, not the sample's.

say "spell: the misspelt words in text cells, with what they might have been"
spelling="$out/spelling.fods"
run new "$spelling" --force
run set "$spelling" A1 'Quarterly reveneu'
run set "$spelling" A2 'Recieved from customers'
run set "$spelling" B2 1200
run set "$spelling" A3 '="not checked: wrogn"'
sheet spell "$spelling" --suggest
say "correct: the cell, the word and its replacement — one undo step, still text"
run correct "$spelling" A2 Recieved Received
sheet get "$spelling" A2

# --- build: the same table, generated ------------------------------------------------------
# `doc/dsl.md` layer 1. The document above was written a cell at a time; `examples/budget.rhai`
# says the same table once, with the categories as data and a loop for the rows. The arrow
# points one way — a script produces a document and is never recovered from one — which is why
# this is `build` and not a form `convert` reaches.
#
# A script cannot open a file, reach the network, ask the clock or use a random number, and it
# is bounded: the same source produces the same bytes on every machine, and one that does not
# terminate is an error with a line number. It runs when a person types this, never when
# somebody opens the result.

say "build: a document generated from a script"
"$GRIND" build "$here/budget.rhai" -o "$out/generated.fods"
sheet view "$out/generated.fods" A1:E9
sheet view "$out/generated.fods" B8:E8 --formulas   # the totals the loop wrote

# D8: the same script's own checks. `grind test` builds the document again, recalculates it, and
# calls each `test_` function at the bottom of `budget.rhai` with it — the totals, what they
# display, the second sheet reaching back — and fails if any assertion does. Nothing is written.
say "test: the generated document's totals, checked"
"$GRIND" test "$here/budget.rhai"

# Data and code, separated: `examples/prices/prices.rhai` says what the document *is* and
# `examples/prices/prices.json` beside it says what is *in* it, which somebody who has never read a
# line of Rhai can edit. A script reads JSON and nothing else, from one directory a person
# named — the script's own, or `--data` — with `..`, absolute paths and symlinks pointing out
# all refused (doc/generator-spec.md §3.5).

say "build: the numbers in a JSON file, the shape in the script"
"$GRIND" build "$here/prices/prices.rhai" -o "$out/prices.fods"
sheet view "$out/prices.fods" A1:F9
sheet view "$out/prices.fods" F7:F9 --formulas

# Reading Excel (doc/xlsx-import.md, phase 11). One way in and never out — which is why this
# is the one step that cannot build its own input: nothing in this suite writes `.xlsx`, so
# the workbook is vendored at `xlsx/tests/data/sample.xlsx` (made with the oracle; REUSE.toml
# has the command). Built through **X5**, so what arrives is the sheet list, every cell's value
# — Excel's cached value, since nothing is evaluated on import — every cell's formula,
# translated into OpenFormula (`B2*2` is stored as `[.B2]*2`, brackets, leading dot and all),
# its number format, its look, the sheet's column widths — this one's stated default,
# carried onto the columns it uses — and the document level: defined names, autofilters, and a
# report counting every construct that had nowhere to go.
say "import: an Excel workbook becomes an ODF document"
# `--strict` fails, and writes nothing, if anything at all was lost. This workbook loses
# nothing, which is the claim the flag makes on its behalf. `--force` because this directory
# is rebuilt on every run (`scripts/run.sh`), and `import`, rightly, will not replace a
# document it did not write unless it is told to.
"$GRIND" sheet import --strict --force "$here/../xlsx/tests/data/sample.xlsx" "$out/imported.fods"
"$GRIND" --format json info "$out/imported.fods"
sheet view "$out/imported.fods" A1:B3
sheet view "$out/imported.fods" B3 --formulas
# And it is an ODF document from that moment on: every other verb takes it, and the
# workbook is never consulted again.
"$GRIND" lint "$out/imported.fods"
# To export a workbook there is no need for that file.
"$GRIND" sheet export-csv --strict "$here/../xlsx/tests/data/sample.xlsx"

# Data bars: a column compared at a glance. ODF has no spelling for them, so they are written the
# way LibreOffice writes them, and in a document of their own: the one above stays valid ODF.
say "data-bar: how each month went, up or down"
bars="$out/bars.fods"
"$GRIND" sheet new "$bars" --force
"$GRIND" sheet paste "$bars" A1 - <<'TSV'
Month	Sold	Saved	Rate
January	420	-35	0.62
February	510	60	0.71
March	380	-80	0.55
April	640	145	0.83
TSV
"$GRIND" sheet data-bar "$bars" B2:B5
"$GRIND" sheet data-bar "$bars" C2:C5 --color teal
"$GRIND" sheet data-bar "$bars" C2:C5 --edit 2 --negative orange --solid
"$GRIND" sheet data-bar "$bars" D2:D5 --from 0 --to 1 --axis none --shortest 5 --no-number
"$GRIND" sheet data-bar "$bars" --remove 3
"$GRIND" sheet data-bar "$bars"

# It is an ordinary document from here on: it lints, it projects, every verb takes it.
say "the generated document is a document like any other"
"$GRIND" lint "$out/generated.fods"
"$GRIND" convert "$out/generated.fods" "$out/generated.grind" >/dev/null

# A place to write scripts like these (doc/init.md): a starter that builds a spreadsheet, its
# data and its tests, and around it VS Code's settings, tasks and snippets, an .editorconfig, a
# .gitignore and a .gitattributes. Run twice, it writes nothing the second time — nothing that
# exists is ever overwritten. `--force` here only because this directory is rebuilt every run.
say "init: a directory set up for writing scripts in an editor"
"$GRIND" init "$out/project" --force
"$GRIND" test "$out/project/model.rhai"

printf '\n%s and %s\n' "$book" "$out/sample.fods"
