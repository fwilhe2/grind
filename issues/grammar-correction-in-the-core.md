<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Correcting a grammar finding is one call, and notices changed text

## Problem

To replace what the grammar checker found, every client reads the text the finding covers and passes it to
`App::correct` (`covered` in `ui_web/src/text/mod.rs`, `ui_win32/src/win.rs` and `ui_mac/src/grammar.rs`,
the same lines inline in `ui_text_gtk/src/view.rs` and `ui_tui/src/text/app.rs`).

`App::correct` refuses when the text has changed since. Here it cannot: the text is read from the document
just before the replacement, so it always matches. GTK's comment on `correct_grammar` promises the refusal.
A finding kept from before an edit would replace whatever stands at that place now.

Which finding the caret is in is worked out separately as well, in the browser, on Windows and on the Mac.

## Proposal

In `grind-text`:

- `Flag` carries the text it covers, from when the checker found it.
- `App::correct_flag(&flag, with)` replaces it and answers where the caret goes.
- `App::grammar_at(caret)` answers the finding there.

## To do

- [ ] Core: the three, with a test that a finding is refused after its text changed.
- [ ] Every client calls them, and the copies go.
- [ ] `doc/cli-parity-text.md`.

## Caveats

- No case was found in which a client does this today, so this is a guard that does not work rather than a
  bug somebody has seen.
