<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Lint flags direct formatting a named style should carry

## Problem

Writing apart from style only works while the text names its styles instead of spelling a look
by hand: a "heading" that is a bold 14 pt paragraph, a caption in italics, a paragraph indented
to look like a quote. A template swap (`text-template-swap.md`) then misses all of them. grind
can show this but never says so:

- `grind text formatting` prints every block carrying a style of its own, and `Block` knows
  whether a run carries direct formatting (`text/src/model.rs`), but that is a list, not a finding.
- `grind lint`'s text rules (`text/src/lint.rs`, `RULES`; `doc/dsl.md` §4.3) cover heading
  skips, bookmarks, undeclared styles, palette, spelling and grammar, and none of these.

## Proposal

Two hint-level rules, off unless asked for, like `off-palette`, since direct formatting is
legitimate in a letter:

- **`direct-heading`**: a whole paragraph made larger or bold by direct formatting, standing
  alone between paragraphs. It reads as a heading and is not one: the outline, the table of
  contents and the template never see it.
- **`direct-formatting`**: a paragraph whose direct formatting covers all of it. It says the
  same thing as a named style would and will not follow a template.

Decision: **which thresholds** make "looks like a heading" (larger than the body, bold, short, no
final full stop). They are chosen against the vendored documents so the rules stay quiet on what
the authors meant.

## To do

- [ ] Decide the thresholds, measured over `text/tests/data/` and the R7 documents.
- [ ] The two rules in `text/src/lint.rs` and `doc/dsl.md` §4.3's table (`cli/tests/lint.rs`
      holds them together).
- [ ] Every window shows them as it shows lint findings; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`, the user guide (via `grind text`).

## Caveats

- A fix ("make this a heading") would be a natural follow-up, but it needs the template to say
  which style; it is left out of this issue.
