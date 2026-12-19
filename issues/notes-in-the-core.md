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
- [x] Facts: which paragraph and character styles LibreOffice gives a new note, and what it makes
      of a note whose `Footnote` style the file does not declare. Fact 94: an unstyled note
      paragraph is `Footnote` (`Endnote`), and an undeclared one is Writer's built-in style, so a
      new note names `Footnote` and declares nothing. Read and printed so since 2026-12-18.
- [x] Model and reader: the note run; `Document::notes` removed, with `print` and `App::notes`
      reading the runs. `Run::Note` holds the element, its class, mark and paragraphs as a header's
      are read; decision 1's blocks come with editing a note.
- [x] Writer: an edited or new note, the rest of its paragraph spliced as before; the schema check
      (R2) over a document with new notes (`jing` clean over `examples/sample-text.sh`'s output on
      2026-12-18).
- [x] `print/tests/incremental.rs`: steps that erase a mark, type before one and split before one.
      Each step's pages are held to the document saved and opened again already.
- [x] Actions: insert, edit and delete a note, each with its inverse; counting in the same step;
      the undo names. Insert is `App::insert_note` (Insert Footnote, Insert Endnote), refused in
      a table cell, a Markdown document and where its class restarts per page or chapter; edit
      is `App::in_note`; delete is erasing the mark; every one counts the marks (fact 92).
- [x] A `text:note-ref` with `text:reference-format="text"` shows the number counted, changed in
      the same step (`note::recounted`); other formats, and a note with a mark of its own, are
      left as stored (unmeasured).
- [ ] `start-numbering-at` page and chapter are left as stored, and inserting a note of such a
      class is refused: counting them needs the pages.
- [x] CLI verbs; an address for a place in a note; `doc/cli-parity-text.md`; a line in
      `examples/sample-text.sh`. `grind text note <at> <text> [--endnote]` inserts; the caret
      verbs take `p12+40/p1+3`; erasing the mark deletes. Decision 6's `note set` and `note
      delete` would only repeat those.
- [x] Search and replace read notes: a hit in one is `p12+40/p1+3` (`Match::note`); replace
      leaves a note holding a field as it is.
- [x] Spelling, grammar and `lint` read notes and say where a finding is, as search does
      (`App::note_misspellings`, `App::note_grammar`); `correct` takes the place; a window's
      Go to and Problems go to the mark (`App::caret_of`).
- [x] The word count reads notes' words and characters (fact 93); blocks stay the body's.
- [x] The projection notation (`doc/projection-text.md`), held by loop F: `^[text]`, a newline
      between paragraphs, `{endnote=#true}` and `{mark="*"}` after it; the number is counted on
      read. `text:note` is in `doc/text-core.md`'s scope line.
- [x] Markdown export.
- [x] `text/tests/never_worse.rs`: typing in a note, bold in it and erasing its mark.
- [x] Round trips: loop C with footnotes and endnotes inserted (`inserted_notes_survive_libreoffice`)
      and edited (`edited_notes_survive_libreoffice`).
- [ ] An undo back to the file's own bytes: the body has no such mechanism either.
- [x] `CHANGELOG.md`; the user guide §4.11 (via `grind text`); `doc/not-doing.md` and
      `doc/feature-matrix.md`. `doc/text-core.md` moves `text:note` into *In* with the projection.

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
