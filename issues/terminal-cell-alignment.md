<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The terminal aligns cells as the core says

## Problem

`grind_sheet::look::align` decides where a cell's text sits: as its style says, otherwise numbers right,
text left, and TRUE, FALSE and errors centred. The terminal has a rule of its own (`alignment`,
`ui_tui/src/sheet/app.rs`) that knows only numbers and the rest:

- TRUE, FALSE and `#DIV/0!` sit left, where the windows centre them.
- A number whose style says `justify`, which a grid does not draw, sits left, where the core keeps it right.

## Proposal

The terminal asks `look::align`, and `alignment` goes.

## To do

- [ ] The three places that call `alignment`, merged cells among them, and `indent_cells`.
- [ ] Tests: a boolean, an error and a justified number.
- [ ] The browser's merged cells, which take their alignment from `css_of` (`ui_web/src/sheet/mod.rs`) and not
      from `look::align`: check a merged TRUE, and fix it the same way.
- [ ] `CHANGELOG.md`, under *Fixes*.
