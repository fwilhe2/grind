<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The browser's outdent command ends a list, as Shift+Tab does

## Problem

On a list item of the first level, Shift+Tab makes it a paragraph again in every window
(`grind_text::indent_kind`). The browser's own outdent command does nothing there: `renest`
(`ui_web/src/text/mod.rs`) works the depth out itself and stops at 1. Two ways to do one thing in one window
give two answers.

## Proposal

`renest` asks `indent_kind`, which also knows the deepest level.

## To do

- [ ] `renest` uses it, with the first and the deepest level tested.
- [ ] `CHANGELOG.md`, under *Fixes*.

## Caveats

- `indent_kind` starts a list from a paragraph when the caret is at its front. The command says "Only a list
  item is nested" there today; keep that sentence for everything `indent_kind` answers nothing to.
