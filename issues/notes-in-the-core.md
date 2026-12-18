<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Footnotes and endnotes are part of the text: they follow edits, count themselves, and `grind text` writes them

## Problem

A footnote or endnote is read, shown, set on its page and printed (`doc/odt-format.md` §5c facts 67
and 69), and `grind text notes` lists them. In the text it is a kept run (`Run::Kept`,
`text/src/model.rs`): the file's own bytes, one unit that moves with the text. Typing beside it,
splitting, moving and erasing all save correctly (`typing_beside_a_footnote_keeps_it`,
`text/tests/diffable.rs`).

Nothing can write one. There is no way to insert a note or change its text, and nothing counts
them: erase note 1 and the next one still says `2`.

**An open document goes wrong after an edit.** What is drawn at the foot of the page does not come
from the run but from `Document::notes`, whose `block` and `offset` are set when the file is read
and never again. Compared with the same document saved and opened again:

- a footnote whose mark was erased stays at the foot of the page;
- after typing before a mark, its note is looked up at the old offset, so the mark loses its raised
  style (`citation`, `text/src/lib.rs`) and the note's room is reserved at the wrong character
  (`print/src/text/mod.rs`);
- after splitting the paragraph before a mark, the note stays with the first half.

`print/tests/incremental.rs` cannot see this: both of the layouts it compares read the same stale
list.

Since 2026-12-16 a note is found by its run, so these three are fixed (`text/tests/notes.rs`);
since 2026-12-18 the run is the note (`Run::Note`), holding its class, mark and paragraphs.

**The rest of grind does not see a note's text.** Search, spelling and the word count skip it.
Converting to `.grind` drops it and leaves a bare `1` in the sentence (`doc/projection-text.md`,
the third named gap); `grind text export-md` writes `[^1]` and the note's text after the
document's.

## Proposal

A note becomes a run that owns its class, its mark and its paragraphs. `Document::notes` and its
stored positions go; where a note is cited is where its run is.

Decisions:

1. **A note's paragraphs are blocks**, edited by the same actions as the body's, so formatting and
   undo are not built twice. How an action and an address name a place inside a note is decided
   here, since the windows build on it (`issues/edit-notes-on-the-page.md`). Decided 2026-12-18:
   a note is named by its mark's place in the body, and a place in it after that, so
   `p12+40/p1+3` is the note's first paragraph, character 3, of the note marked at `p12+40`.
   `App::in_note(mark, edit)` runs any of the body's actions on the note's paragraphs as blocks,
   and what they leave becomes the note in one undo step; the note keeps its printed paragraphs,
   converted each way.
2. **An untouched note keeps its bytes** (R6), with its `text:id`. A new one gets an id no other
   element has.
3. **A note holding what the model cannot write back** (a picture, a table, a field) is not
   edited, and the refusal names what is in the way. It still moves, is deleted and is counted.
4. **Marks are counted from document order**, per class, and change in the same undo step as the
   edit that moved them. A custom mark (`text:label` on the citation) stays as it is and takes no
   number. Opening a document changes no mark, and an edit that changes no note's place rewrites
   none.
5. **Insertion is refused** in a table cell, whose footnotes are not drawn (fact 67); inside
   another note; and in a Markdown document, which keeps its footnotes as source
   (`doc/markdown.md`).
6. **The CLI**: `grind text note insert|set|delete`, beside `grind text notes`, which goes on
   listing them.
7. **`.grind` has a notation for a note**, so a conversion keeps it. A kept field stays the text it
   shows.
8. **Markdown export writes `[^1]`** and the definition after the text.

## To do

- [x] Facts, measured against LibreOffice and written in `doc/odt-format.md` before code: what it
      reads of `text:notes-configuration` (format, prefix and suffix, `text:start-value`,
      `text:start-numbering-at`); what counts endnotes when nothing is configured (fact 67 saw `i`
      for a stored `1`); whether a custom mark takes a number; what a `text:note-ref` shows after
      its note's number changes.
      Fact 92; `chapter` numbering is left unmeasured.
- [ ] Facts: which paragraph and character styles LibreOffice gives a new note, and what it makes
      of a note whose `Footnote` style the file does not declare. A document from
      `grind text new` declares none, and grind writes no style definitions (`doc/not-doing.md`).
      A new note needs LibreOffice to insert one: the pinned image has no Python UNO, and a
      Basic macro run headless from a profile (`macro:///Standard.Module1.Main`) hung without
      output on 2026-12-17.
- [x] Model and reader: the note run; `Document::notes` removed, with `print` and `App::notes`
      reading the runs. `Run::Note` holds the element, its class, mark and paragraphs as a header's
      are read; decision 1's blocks come with editing a note.
- [ ] Writer: an edited or new note, the rest of its paragraph spliced as before; the schema check
      (R2) over a document with new notes. Edited notes are written (`jing` clean by hand on
      2026-12-18, loop C in `edited_notes_survive_libreoffice`); new ones wait for the facts.
- [x] `print/tests/incremental.rs`: steps that erase a mark, type before one and split before one.
      Each step's pages are held to the document saved and opened again already.
- [ ] Actions: insert, edit and delete a note, each with its inverse; counting in the same step;
      the undo names. Edit is `App::in_note`, named Typing or Formatting; delete is erasing the
      mark; an action that moves, takes out or adds a note counts them all in its own undo step
      (`App::commit`, `note::recounted`, fact 92), an untouched note's citation spliced into its
      bytes. Open: insert; a `text:note-ref` still shows the number it was saved with, where
      Writer shows the one counted; `start-numbering-at` page and chapter are left as stored.
- [ ] CLI verbs; an address for a place in a note (`text/src/loc.rs`); `doc/cli-parity-text.md`; a
      line in `examples/sample-text.sh`. `get`, `set`, `type`, `erase`, `split` and `format` take
      `p12+40/p1+3` (the CLI splits at the slash and runs the verb through `App::in_note`), and
      the parity file says so. Open: `note insert`, and the sample's line, which needs a note to
      edit and so waits for insert.
- [x] Search and replace read notes: a hit in one is `p12+40/p1+3` (`Match::note`); replace
      leaves a note holding a field as it is.
- [x] Spelling, grammar and `lint` read notes and say where a finding is, as search does
      (`App::note_misspellings`, `App::note_grammar`); `correct` takes the place; a window's
      Go to and Problems go to the mark (`App::caret_of`).
- [x] The word count reads notes' words and characters (fact 93); blocks stay the body's.
- [ ] The projection notation (`doc/projection-text.md`), held by loop F.
- [x] Markdown export.
- [x] `text/tests/never_worse.rs`: typing in a note, bold in it and erasing its mark.
- [ ] Round trips: loop C both ways with footnotes and endnotes inserted (edited and deleted
      are held by `edited_notes_survive_libreoffice`); an undo back to the file's own bytes.
- [ ] `CHANGELOG.md`; the user guide §4.11 (via `grind text`); `doc/not-doing.md`,
      `doc/text-core.md` and `doc/feature-matrix.md`.

## Caveats

- A `text:note-ref` elsewhere shows a note's number as cached text. Once marks are counted, a
  stale one is grind's doing: it is updated in the same step, or `lint` reports it, as the
  measurement allows.
- Numbering that restarts on every page needs the pages, which `grind-text` does not have. If
  LibreOffice writes such documents, their marks are left as read, and the CLI says so.
- Whether the word count should include notes is LibreOffice's answer to measure, not to guess.
- Out of scope: drawing a footnote cited in a table cell, one note continued on the next page
  (both in fact 67), a dialog for the notes' settings, bibliographies and citations, and turning
  Markdown's `[^1]` into notes on import.
