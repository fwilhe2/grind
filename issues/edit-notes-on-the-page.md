<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Footnotes and endnotes are edited where they are printed

Builds on `doc/text-core.md`, *Footnotes and endnotes*.

## Problem

Every graphical shell edits text on the printed pages (`doc/page-model.md`), and a footnote stands
at the foot of its page there, but a click on it cannot put the caret in it. A caret is a block of
the body and an offset (`Caret`, `text/src/loc.rs`), and a note's paragraphs are not among those
blocks. No window can insert a note either.

## Proposal

The note is edited on the page: click its text and type. The shared editor (`caret::Editor`,
`text/src/caret/editor.rs`) learns to stand in a note, so typing, selection, formatting, paste,
spelling and undo work there as they do in the body, in every window at once.

Decisions:

1. **A caret says which text it is in**: the body or one note. Motions stay inside that text: an
   arrow at the end of a note goes nowhere.
2. **A selection stays within one text.** A drag from the body into a note stops at the edge of
   the body. A selection in the body that covers a mark covers its note.
3. **Going between the two**: activating a mark goes to its note, and Escape goes back to just
   after the mark.
4. **Insert Footnote and Insert Endnote** put the caret in the new note. Where insertion is refused
   (a table cell, a note, a Markdown document), the command is not offered.
5. **Deleting the mark deletes the note.** Backspace in an empty note deletes both and puts the
   caret where the mark was. Each is one undo step.
6. **The terminal has no pages**, so it shows the note being edited below the text, through the
   same editor.

## To do

- [ ] `doc/page-model.md`: the decisions above, and decision 6 there narrowed to headers and
      footers.
- [ ] Core: the caret's text, and every motion, selection and edit of `caret::Editor` in a note;
      `clamp` when an undo takes away the note the caret is in.
- [ ] `grind-print`: a point in a note gives a caret in it, and a caret in a note gives its
      rectangle and its selection's, for footnotes, for endnotes on their own pages and for those
      following the text (facts 67 and 69).
- [ ] `grind-print`: typing in a note sets only the pages it changes; today a document with
      endnotes is set whole after every edit (`typeset_after`). `print/tests/incremental.rs` with
      edits in notes.
- [ ] `grind text hit` and `grind text locate` answer for a place in a note.
- [ ] Find steps into notes: every find bar drops `Match::note` hits (`grind_text::find::hits`,
      the Mac's, the browser palette's and the terminal's) while a caret cannot stand there.
- [ ] GNOME: click, mark to note and back, the two insert commands in the menu and the palette.
- [ ] Browser; `ui_web/smoke.sh`.
- [ ] Windows.
- [ ] Mac.
- [ ] Terminal.
- [ ] Screen readers: a mark is announced with its note, and entering and leaving a note is said,
      where the platform's shell speaks already.
- [ ] `doc/feature-matrix.md`, `doc/text-shell.md`, `doc/tui-shell.md`, `doc/web-shell.md`,
      `CHANGELOG.md`, the user guide §4.11 (via `grind text`) with a picture.

## Caveats

- A footnote's height takes room from the body, so typing in it can push the line citing it, and
  the note with it, to the next page. The caret has to stay in the note and in view.
- A note longer than the room left is not continued on the next page (`doc/odt-format.md` §5c fact
  67). Editing makes that easy to reach: see what is drawn then, and never lose the caret there.
- Ctrl+click follows a link; a mark needs a gesture that a plain click placing the caret beside it
  does not take.
- Decided against: a notes pane, which needs a second editor in every window, and a dialog, which
  cannot edit formatting.
- Out of scope: editing headers and footers, though the caret's notion of which text it is in
  should not rule it out.
