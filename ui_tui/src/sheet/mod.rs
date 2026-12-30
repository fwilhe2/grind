// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The spreadsheet half of the terminal shell. Its sibling is [`crate::text`]; `main.rs` picks
//! between them by asking `grind_core::kind` what the file is.

use grind_core::{said, tr_later};

pub mod app;
pub mod assist;
mod barpane;
pub mod chartpane;
pub mod chartview;
mod datepane;
pub mod geom;
pub mod keymap;

/// The spreadsheet's own keys and commands — `--help` prints it, `:help` shows it.
pub const HELP: &str = tr_later!(
    "\
Spreadsheet:
  i, a  edit the cell     c  edit from empty
  x, d  clear the cell, or everything selected
  o, O  a new row below / above; Alt+Shift+arrow new rows or columns on that side
  n, N  the next / previous match of the last :find
  ]  [  the next / previous misspelt word, underlined in red, with suggestions
  w b } {  jump to the next edge of the data (Ctrl+arrows too)
  V  select the row   Ctrl+V  the column   Ctrl+A  everything the sheet uses
  While typing a formula: Tab accepts a completion, Up/Down pick one, Esc dismisses
  After `=`, an operator or `(` the arrows point at a cell and write its address (point mode);
  they keep moving it until you type something else; F4 cycles its $ markers
  :bold  :italic  :underline  :strike  :wrap  :border  :plain
  :indent  :outdent       — one indent level in or out (> and < in Visual mode)
  :rotate 45|up|down|none — text turned anticlockwise; saved, drawn level here
  :align l|c|r            :color <name|#rrggbb>   :fill <name|#rrggbb>
  :format general|int|number [n]|percent|currency|date|time|datetime|duration|fraction
  :general                :recalc
  :group                  — thousands grouped, or not, over the selection
  :find <text>            — every cell whose text or formula holds it; n / N step
  :fix N  :fix <word>     — the misspelt word ] stopped on, replaced by suggestion N or that
  :spell [auto|<lang>|off] — check text cells in en de fr es it pt pl, or not; remembered for
                            every spreadsheet. :spell ignore and :spell add accept a word
  :dict  :dict add|rm WORD — your own dictionary: Enter on a word removes it
  :s/old/new/             — replace it in every cell, one undo step
  :down  :right           — fill the selection from its first cell (references shift)
  :across                 — the cell the selection grew from, into all of it; one undo step
  :value                  — formulas in the selection become the values they show
  :yank-values            — the selection as shown (results, not formulas) into the register
  :yank-format            — remember the selection's look (cell style and number format)
  :put-format             — that look over the selection, repeated to fill it
  :extend  :extend B20    — continue the selection, a series where it is one, as far as the
                            column beside it goes, or to that cell
  :put-transposed         — what y yanked, its rows as columns
  :put-add  :put-subtract  :put-multiply  :put-divide
                          — its numbers combined with the cells under the selection
  :chart  :chart!         — a chart of the table here (drawn by the other windows); drop the chart
  :chart <words>          — change the chart: line|bar|pie  title=…|no-title  legend=top|…|none
                            width=12cm  height=8cm  range=A1:C9
  :chart here             — move the chart so it starts at the cursor's cell
  :chart export <path>    — save the chart as a picture, .svg or .png
                            (the chart: the one :charts selected, else the sheet's last)
  :calc [text]            — every formula in the document, searchable; Enter jumps to its cell
  :functions [text]       — the functions, with plain names; Enter starts a formula with one
  :locale [tag|none]      — the document's own locale (de-DE): how it spells numbers
  :normalize-locale       — every number spelled that way, text that is a number made one
  :explain                — the active cell's formula unfolded in plain words, in a pane
  :dependencies [n]       — what the cell reads and what reads it, n levels (3); Enter jumps,
                            and the grid marks them, < reads and > read by, until :dependencies!
  :friendly               — the formula line in plain words at rest, or as stored
  :filter                 — an autofilter over the selection (or the table around one cell); again to drop
  :filter <words>         — keep the rows with these words in the cursor's column, or for
                            :filter > 5000 those with a number above 5000
  :eval <formula>         — what it would come to, storing nothing
  :charts   — the sheet's charts: j/k choose one, drawn in characters below the list;
              d delete · m move here · HJKL nudge · +/- size · Enter change · Esc let go
  :rule <look> <condition> — draw the selection differently while a formula is true:
                            :rule red =B2>100; looks are red, yellow, green, blue,
                            red-text, green-text, bold and strike
  :rules  :rule! [n]      — the sheet's rules (Enter jumps), or drop rule n / every
                            rule touching the selection
  :data-bar [line]        — choose bars behind the numbers in a pane, or say them:
                            teal, or B2:B9 teal, to 90%, solid; :data-bar! removes them
  :width [n|auto]  :fit  :height [n]   :hide  :show   — the columns the selection covers
  :fit rows  :fit all     — the selected rows back to their content, or every column and row
  :fit open  :fit keep    — open every document fitted, on screen only (again: stop), or
                            write the fitted sizes
  :merge  :unmerge        — the selection into one cell, or every merge in it undone
  :comment [text]         — the comment on this cell, or put one there; :comment! removes it
  :accept [entries]       — what may be typed here: red, green or 1..5; :accept! anything
  :choose                 — pick from this cell's list, or from the calendar of a date (Alt+Down)
  :today                  — today's date in this cell, for good; =TODAY() changes every day
  :date                   — a calendar for this cell: arrows a day or a week, PgUp/PgDn a
                            month, { } a year, t today, Enter types it
  :link [address]         — where this cell links to, or link it; :link! removes it, :follow goes
  :total                  — yank the selection's sum (or its count)
  :cause                  — to the cell that made the error under the cursor
  :sum-below  :count-below  :average-below
                          — each selected column's total in the row under it
  :sort  :sort desc       — the selection, or the table around the cursor, by the
                            cursor's column; a heading row stays put
  :insert-rows  :insert-rows-below  :delete-rows
                          — as many rows as selected, above it, below it or taken away
  :insert-cols  :insert-cols-right  :delete-cols
                          — the same for columns, left of it, right of it or taken away
  :name <name>  :name!    — define a name over the selection, or drop the one on it
  :rename <old> <new>     — rename a name, every formula that uses it following
  :inline <name>          — write a name's definition into every use and drop it
  :format-table [--no-header] [--totals [FUNC]] [--name NAME]
                           — autofilter, banding, an optional totals row and a name;
                             FUNC is sum (the default), average, count, count-numbers,
                             min, max, stdev or var
  :csv-in <file> [with delimiter=semicolon locale=de-DE text formulas trim no-dates]
  :csv-out <file>
  :pdf <file>             — every sheet as a PDF, ready to print, on the pages the file asks
                            for; --anonymous before the name leaves out the author, and
                            --without-properties everything the document says about itself
  :print                  — that PDF, sent to the printer through lp
  :print-range            — print only the selection; again, the whole sheet
  :print-repeat           — the selection's rows, or whole columns, on every printed page;
                            again, none
  :formulas               — show each formula instead of its result (a reading; the same word undoes it)
  :roles  :names          — what each cell is, and what it is called (a reading;
                            nothing is written, and the same word turns it off)
  :source                 — the document as its projection, read-only; j/k moves and
                            selects the cell that line is
  :lint  :lint hints      — what the document says about itself; Enter goes to a finding
  :findings               — mark each cell :lint finds something wrong with; the cursor's
                            finding is on the formula line (the same word turns it off)
  :sheet <name>  :sheet-new  :sheet-rename <name>  :sheet-delete
  :sheet-move <place>  :sheet-hide  :sheet-show <name>
  :freeze [rows] (at the cursor or this many rows; again to unfreeze)
  :<address>              — a cell, a range or a defined name, e.g. B12, Data.A1, tax_rate
"
);

/// What `:help` shows: what this shell shares with the other, then its own.
pub fn help() -> String {
    format!("{}\n{}", said(crate::help::COMMON), said(HELP))
}

use grind_sheet::{MAX_COLS, MAX_ROWS};
