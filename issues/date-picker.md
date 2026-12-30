<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A date can be picked from a calendar

## Problem

A date can only be typed. Finding "the second Tuesday in March" needs a calendar somewhere else.

## Proposal

***Pick a Date…*** opens a small calendar at the active cell, on the cell's own date or on today. Choosing a day
enters it as if typed as `2026-12-30`, in one undo step. Each window uses its platform's own calendar:

| Window | Calendar |
|---|---|
| Linux | `gtk::Calendar` in a popover |
| Windows | the common controls' month calendar |
| Mac | `NSDatePicker` in a popover |
| Browser | `<input type="date">` |
| Terminal | a month drawn from the core, moved with the arrow keys |

Alt+Down opens it on a cell that holds a date and has no list to choose from; with a list, it opens the list as now.

## To do

- [ ] Core: the day the calendar opens on, and whether Alt+Down means the list or the calendar.
- [ ] Core: a month as weeks for the terminal, Monday first, with the moves by day, week, month and year.
- [ ] Each window's calendar, in the menu, the context menu and the palette.
- [ ] Tests: the day it opens on for a date, a text, an empty cell and a formula; months that start on each weekday;
      February in a leap year; the first and last day grind can hold; one undo step.
- [ ] Look at each one in a running window, not only through the compiler.
- [ ] `CHANGELOG.md`, user guide section 3.3, `doc/feature-matrix.md`, `po/de.po`.

## Caveats

- The browser and the Mac show the day in the person's own order while picking. The cell shows ISO all the same.
- A rule that accepts only some dates (`grind sheet validate --date`) refuses a picked one as it does a typed one.
- The command line needs nothing new: `grind sheet set` enters a date already.
- After `dates-typed-the-local-way.md` and `todays-date-with-one-key.md`, which are more useful sooner.
