<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The inspector — chrome that follows the selection

**Status: proposed 2026-12-05, not decided, not built.** The author has not settled on it. Until
they do, the shells' own chrome sections (`doc/sheet-shell.md` "Four surfaces",
`doc/windows-shell.md` decision 4, `doc/macos-shell.md` decision 3) govern, and this document is
what would replace them. §6 records the recommendations for its open questions; §7 the order of
work if it goes ahead. A first cut of I0 is kept on the local branch `inspector-i0`.

## 1. The problem

"Four surfaces" gave every surface an admission test except one, and that one was told to grow:
the menus and the palette. It worked for the toolbar and moved the pile somewhere else. Measured
on 2026-12-05:

- The Windows shell has **155 commands** in one menu table. Each window shows only its own, but
  flat: the spreadsheet's Format menu is **23 items in one list** and its Sheet menu 23 more,
  the word processor's Format menu 25, with Insert Picture and Move Paragraph Up among them.
  There is no Insert menu, spelling sits under View, and Chart and Names are menus of their own.
- The GNOME sheet window's palette takes every verb, which keeps the chrome small and makes a
  feature findable only by someone who already knows its name.
- **No shell changes anything with the selection.** A chart, a column, a formula and a block of
  numbers are offered the same chrome, and the verbs that apply to each are found by reading
  menus.

## 2. What we take from the Office 2007 story, and what we do not

Office's own account (Jensen Harris's *Why the New UI?* series, 2006) is of a problem, not a
widget: menus built for a handful of items had grown to hundreds, toolbars to 31, and most
feature requests were for features that already existed. What carries over:

1. More places to put commands does not help unless something decides where a command belongs.
2. Show what applies to what is being worked on.
3. Decide from evidence. Office had telemetry; grind has none and will not (`doc/local-only.md`),
   so the evidence is task walk-throughs over the user guide's tasks and real documents.

What we build instead of a ribbon is a **property panel that follows the selection**. That form
has prior art older than and independent of the ribbon: NeXTSTEP's inspectors, Photoshop's options
bar (2000), InDesign's Control panel and Keynote's inspector (2003), LibreOffice's sidebar, and
Apple's Pages and Numbers today.

The elements distinctive to the ribbon stay out, as design rules:

- no tab strip of labelled groups of large and small buttons;
- no tabs that appear beside permanent ones when something is selected;
- no galleries that change the document on hover;
- no floating toolbar that fades in near the selection;
- no large application button opening a file screen.

This is not a legal opinion. The rule is the one `doc/sheet-shell.md` already states: diverge,
rather than rely on anything having expired.

## 3. The model: an inspection, computed in the core

For a selection, each document crate answers one question: *what is this, what can be set on it,
and what can be done with it?* The answer is data, so every shell draws the same thing and none
decides it (`doc/simplicity.md`: a decision two shells hold moves into the core).

```text
Inspection
  subject      what is selected      Range | Cell | Column | Row | Chart | Picture | Paragraph | …
  title        "B2:C6", "Column C", "Chart 1", "Heading 2"
  description  "2 columns × 5 rows · 10 numbers · all in euros"
  sections     [Section { name, fields: [Field] }]
  verbs        [Verb]               ranked, most likely first
```

- **The subject** is the document crate's own enum (`grind_sheet::inspect::Subject`,
  `grind_text::inspect::Subject`); R8 keeps it out of `grind-core`. What *is* generic, the shape
  of a field (a choice, a toggle, a stepper, a text, a colour) and of a section, may live in
  `grind-core` if both crates need the same shape.
- **A field reads and writes.** Its value is read off the selection. A change goes back through
  one `App` call with a property id, so the inspector cannot set something the CLI cannot (R9).
  A selection with mixed values shows the field as mixed, not as the active cell's value.
- **The description is a sentence**, not a status line: what the selection holds, in the words a
  person would use, from facts the core already has (`summary.rs`, `numfmt`, `kinds.rs`).
- **A verb is in the list only if it applies to this subject.** This is the growth rule's new
  form: a new verb names the subjects it applies to, and appears there, in the menus and in the
  palette, and nowhere else. A verb that applies to no subject is about the document and goes in
  a menu only.

The sections a subject has are fixed per subject. A section that does not apply to a selection is
absent; a field inside a section that cannot be set right now is disabled, not hidden, so a
section does not change shape under the pointer.

## 4. The surfaces, after

| Surface | Holds | Changes with the selection? |
|---|---|---|
| **Inspector** | the inspection: title, description, sections, *With this selection* verbs | its **contents** do; its place and width never |
| **Format bar** | the few properties used most: bold, italic, underline, number format, alignment, and the inspector's toggle | no |
| **Menus** | every verb, grouped by object, one set per document type | no (items enable and disable) |
| **Context menus** | clipboard first, then the subject's top verbs, from the same list | built per subject |
| **Palette / Help search** | search over every verb | no |

The menus stay the complete index: keyboard users, screen readers and the Mac's Help search
depend on that. They stop being the way a feature is discovered.

The menu bar's shape, for the platforms that have one, follows the long-standing office layout:
File · Edit · View · Insert · Format · Data (sheet) or Table (text) · Tools · Window (Mac) · Help.
Format has one submenu per kind of object (Cells, Text, Number, Chart; Text, Paragraph, Page,
Picture), and a spreadsheet window never lists a word processor's items.

## 5. Per platform

| | GNOME (GTK/libadwaita) | Windows (Win32, drawn) | macOS (AppKit) |
|---|---|---|---|
| Inspector | a utility pane at the window's end (the HIG's place for a pane subordinate to the main view); `adw::OverlaySplitView`, overlaying the document when narrow | a drawn pane at the right, named *Properties*, the platform's word | `NSSplitViewItem` with inspector behaviour, trailing |
| Toggle | header-bar button; **Ctrl+F9** in both windows | View ▸ Properties Pane; **Alt+Enter** outside cell editing | toolbar button at the trailing end; View ▸ Show Inspector, **⌥⌘I** |
| Format bar | the slim fixed bar under the header bar | the drawn format strip, slimmed | the `NSToolbar`, slimmed; every item keeps its menu twin |
| Growth | the palette (Ctrl+K) | the menu bar | the menu bar and Help ▸ Search |
| Context menu | `gio::Menu` from the inspection's verbs | a row of icons for Cut, Copy and Paste, then verbs (the pattern Windows 11's File Explorer uses) | `NSMenu` from the inspection's verbs |

The keys, and why each is not the platform's first choice:

- The GNOME HIG gives F9 to a utility pane, but **F9 is Recalculate** in every spreadsheet, and
  that habit is stronger. Ctrl+F9 serves both GTK windows, so one suite has one key.
- Alt+Enter is Windows' *Properties*. Inside a cell edit Excel users expect it to break the line,
  so it toggles the pane only when no cell is being edited.
- ⌥⌘I is the Finder's *Show Inspector*.

## 6. Recommendations for the open questions (2026-12-05, not yet decided)

1. **Open by default in a wide window, overlaying in a narrow one.** Wide is a document area of at
   least 1000 logical pixels with the pane open; the pane is 320 wide. Whether it is open is
   remembered per application.
2. **Verbs are in the inspector** (*With this selection*), as well as in the menus and palette.
   That list, not a menu, is where a new feature is found.
3. **The Windows Format menu is split first**, by document type and by object, as a fix that
   needs none of the rest.

## 7. Order of work

| | Milestone | Done when |
|---|---|---|
| I0 | Win32 menus regrouped: File · Edit · View · Insert · Format (Alignment, Number, Cells, Rows and Columns, Chart; Paragraph Style) · Sheet · Data · Tools · Help | `menu.rs`'s tests: every verb once, mnemonics per list, no empty submenu |
| I1 | `grind_sheet::inspect`: subject, description, sections, ranked verbs | tested with no display, every verb a shell offers named by some subject or by a document menu |
| I2 | GTK sheet window: the pane, the slimmed format bar, context menus from I1 | `--render-to` frames for a range, a cell, a column and a chart |
| I3 | macOS sheet window | the same four, through `scripts/mac-remote.sh renders` |
| I4 | Windows sheet window | the same four, under Wine |
| I5 | `grind_text::inspect` | as I1 |
| I6–I8 | the three text windows | as I2–I4 |
| I9 | the shells' chrome sections rewritten, the user guide and `doc/feature-matrix.md` | nothing in `doc/` describes the old surfaces as current |

## 8. Open

- Whether the terminal and browser shells take the inspection (they were outside this pass; the
  data is theirs to draw if they do).
- What the *With this selection* list is ranked by beyond a fixed order per subject. Not usage
  counts: nothing is recorded.
- A mockup of the GNOME, Windows and macOS sheet windows was made for the decision; it is not a
  specification of looks, which stay each platform's own.
