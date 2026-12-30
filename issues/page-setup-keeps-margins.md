<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Page Setup keeps margins that differ

## Problem

In the browser (`page_setup`, `ui_web/src/text/mod.rs`), on Windows (`text_page_setup`,
`ui_win32/src/win.rs`) and on the Mac (`Command::PageSetup`, `ui_mac/src/structure.rs`), Page Setup offers
the page as words to edit, such as `a4 portrait 20mm`. The length is the top margin alone, and
`PageGeometry::set_up` (`core/src/page.rs`) gives a length to all four. A letter with 45 mm at the top and
20 mm at the sides gets 45 mm all round when somebody opens Page Setup and presses OK.

GTK has a field for each margin, and the terminal offers nothing to confirm.

## Proposal

`PageGeometry::words()` in `grind-core`, beside `set_up`, which reads it back: the paper, how it lies, and
the margin only when all four are the same. The three clients build the same string by hand today, and
those copies go.

## To do

- [ ] Core: `words()`, and a test that `page.set_up(&page.words())` is `page`, with margins that differ and
      with a paper that has no ISO name.
- [ ] Browser, Windows and Mac offer it.
- [ ] `CHANGELOG.md`, under *Fixes*.

## Caveats

- Typing four different margins is another request; GTK's fields and `grind text page-setup` set them.
