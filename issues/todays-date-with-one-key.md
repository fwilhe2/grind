<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# One key enters today's date, and it stays that date

## Problem

`=TODAY()` changes every day. To enter today's date for good, it has to be typed in full: no window has a key or
a command for it. Excel and LibreOffice use Ctrl+;.

`TODAY` and `NOW` also use UTC, not local time (`date::now`, `doc/not-doing.md`). In Germany that is yesterday's
date until one or two in the morning.

## Proposal

**Ctrl+; enters today's date in the active cell**, as if typed as `2026-12-30`: a fixed value, one undo step. While
a cell is being edited, it puts the date at the caret. It is in the menu and the command palette as
*Insert Today's Date*, and `:today` in the terminal.

## To do

- [ ] Decide how the core learns the local day, for this and for `TODAY` and `NOW` alike: from the shell, or from a
      time zone crate. A crate needs its licence read first.
- [ ] Core: today's date as ISO text, from one clock with `TODAY`.
- [ ] Every window: the key, the menu entry, the palette and the list of shortcuts.
- [ ] The key on a German keyboard, where `;` is Shift+`,`, on Linux, Windows, the Mac and in the browser.
- [ ] CLI: `grind sheet set` has to reach the same thing (R9), so decide on a spelling.
- [ ] Tests: the value is a number with a date format and no formula; one undo; a cell's own date format is kept; the
      day around midnight in a time zone other than UTC.
- [ ] `CHANGELOG.md`, user guide section 3.3 with `TODAY()` beside it, `po/de.po`.

## Caveats

- `TODAY()` and the key must never disagree, so the local day has to come first or change both together.
