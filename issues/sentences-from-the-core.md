<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Sentences about a document are written once

## Problem

Several clients build the same sentences about a document, so each is translated more than once and a change
has to be made in every copy:

| Sentence | Written in |
|---|---|
| A trace's lines, "closes a cycle", "refers to nothing", "Chart 1 on Sheet1.B2" | browser and Windows (`problems.rs`), Mac (`places.rs`) |
| What is selected, "Cells A1:B4", "Columns B to C", and its facts | GTK (`utility.rs`), Windows (`sheet/details.rs`), Mac (`sheet/about.rs`) |
| Word counts and reading time | GTK (`length`), browser (`length`), Windows (`text/status.rs`), Mac (`counted_words`) |
| What a replace did and which formulas it left alone | GTK (`find.rs`), browser (`replaced`), Windows and Mac (`notice.rs`), terminal |

## Proposal

The core writes each sentence, and takes the spelling of a shortcut as an argument, as
`chart_frame::deleted_sentence` does. One kind of sentence at a time.

Decision: **a client keeps wording its platform asks for**, such as *On* and *Off* against *Yes* and *No* in
the Details pane. Only what is the same everywhere moves.

## To do

- [ ] Trace lines: a line's label, and whether choosing it goes anywhere, on `graph::Line`.
- [ ] What a replace did, from `find::Replaced`.
- [ ] The selection's title, from `inspect::Inspection`.
- [ ] Word counts, from `grind_text::Counts`, as parts a client joins.
- [ ] `po/`: the messages that are gone, after each.

## Caveats

- The terminal's status line is short on purpose and may keep a shorter form.
