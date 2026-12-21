<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Native chrome — each platform's best app, the same underneath

**Status: decided and built 2026-12-06, every milestone of §7.** §5 is what that came to on each
platform. The shells' own documents (`doc/windows-shell.md`, `doc/macos-shell.md`,
`doc/sheet-shell.md`, `doc/text-shell.md`) carry the implementation.

An earlier draft of this document proposed one inspector, drawn three ways. The author turned it
down for equalizing the platforms: **the Windows program should feel like a great Windows program
first, not like part of a cross-platform suite.** This draft starts from that.

## 1. The rule

**Same capabilities, same facts, native everything else.** What a person can do, and what grind
knows about their selection, is the core's and is equal everywhere (R9 still holds: the CLI can do
it all). How it is reached, where it sits, what it is called, which keys open it and whether it is
shown by default are each platform's own, decided from that platform's best apps and guidelines.
A shell that does something differently from another shell needs no justification beyond "this is
how it is done here".

What that means in practice:

- No surface exists in every shell because it exists in one. Each platform gets the surfaces its
  own apps use, and only those.
- Words follow the platform: *Details pane* on Windows, *Inspector* on a Mac, a pane named by what
  it shows on GNOME.
- Defaults follow the platform: a pane off at first where the platform's apps start with it off.
- Keys follow the platform, and inside it the habits of spreadsheets and word processors (F9 is
  Recalculate, F2 edits a cell) outrank a guideline's general advice.

## 2. What the platforms share, invisibly

The part worth keeping from the first draft is underneath the chrome: for a selection, the
document crate answers *what is this, what can be set on it, what can be done with it*:

```text
Inspection
  subject      Range | Cell | Column | Row | Chart | Picture | Paragraph | Table | …
  facts        "2 columns × 5 rows", "10 numbers", "all in euros", "adds up D2:D6"
  properties   [Property { id, value | mixed }]       read off the selection, written back by id
  verbs        [Verb]                                 the ones that apply, most likely first
```

It lives in `grind_sheet::inspect` and `grind_text::inspect` (R8 keeps it out of `grind-core`).
It is data, not chrome: no labels, no layout, no icons. Each shell decides which of it to show,
where, and in what words. A shell may show the facts as one sentence, as rows of a pane or not at
all.

Contextual chrome is no longer a goal in itself. A platform whose apps change their commands with
the selection gets that; one whose apps keep them still does not.

## 3. The ribbon

Unchanged from the first draft and still a design rule, not a legal opinion: no tab strip of
labelled groups of large and small buttons, no tabs that appear when something is selected, no
galleries that change the document on hover, no floating toolbar fading in near the selection, no
large application button opening a file screen. Diverge, rather than rely on anything having
expired.

The Windows command bar below changes some of its commands with the selection. Its precedent is
Windows' own File Explorer, whose command bar has done this since Vista: one row, no tabs, no
group labels.

## 4. Per platform

### 4.1 Windows — a Windows 11 productivity app

The references are File Explorer, Notepad and Paint as Windows 11 ships them, and the WinUI
guidance: a **menu bar for the bulk of the commands, a command bar for the frequent ones**, a
context menu everywhere. Drawn in GDI as everything here is (`doc/windows-shell.md` decision 10).

| Surface | What it is |
|---|---|
| **Menu bar** | The full index, grouped the way Windows programs group it: File · Edit · View · Insert · Format · Sheet (Table) · Data · Tools · Help, with submenus. Mnemonics on every item, Alt and F10 walk it. This is the Windows answer to growth, as it was. |
| **Command bar** | One row under the menu bar in WinUI's `CommandBar` shape: icon and label buttons, a `…` overflow at the end, commands moving into the overflow as the window narrows. A fixed leading part (undo, the clipboard, bold, italic, underline, the number format or paragraph style), then **commands for what is selected**, as Explorer's bar does: Sort and Filter over a range, Insert Chart over numbers, the chart kind and Edit Chart over a chart, Alt Text over a picture. Replaces the format strip. |
| **Details pane** | Explorer's: on the right, **Alt+Shift+P**, View ▸ Details Pane, and a toggle at the far end of the command bar. **Off at first**, as Explorer's is. Shows the inspection's facts and properties for the selection; a Properties-sheet look, not a Mac inspector. |
| **Context menus** | Windows 11's shape: a row of icons for Cut, Copy, Paste and Delete at the top, then the subject's verbs, by the menu bar's own labels. |
| **Title bar** | The window's, with the document name. Nothing else: the command search Office puts there is Office's, not Windows'. |

### 4.2 macOS — a Mac document app

The references are Apple's own document apps and the HIG on toolbars, sidebars and inspectors.
AppKit draws all of it (`doc/macos-shell.md` decision 3).

| Surface | What it is |
|---|---|
| **Menu bar** | Complete, with Help ▸ Search finding every item. The growth surface, as now. |
| **Toolbar** | A unified `NSToolbar`, **customizable** (View ▸ Customize Toolbar…): the HIG's answer for apps with many commands that people use for long sessions. Leading: the sidebar toggle. Centre, which people rearrange: Insert pull-downs (chart, table, picture), Sort, Filter, zoom. Trailing, always visible: the inspector toggle. Bold and friends leave it: on a Mac they live in the inspector and the Font panel. |
| **Inspector** | Trailing, `NSSplitViewItem` with inspector behaviour, the toolbar's trailing toggle and View ▸ Show Inspector (⌥⌘I). **On at first**, as document apps on the Mac have it. Its sections follow the selection, with a segmented control across the top when there is more than one kind of thing to set (for a cell: its text, its number, its box). |
| **System panels** | Format ▸ Font ▸ Show Fonts (⌘T) is the system's `NSFontPanel`; Show Colors (⇧⌘C) the system's `NSColorPanel`. A Mac user knows both already. |
| **Sidebar** | Leading, *where you can go*: sheets and names, or headings and bookmarks, and Problems. As built. |
| **Popovers** | For a small edit anchored to the thing: a chart's kind, a link. |

### 4.3 GNOME — an adaptive libadwaita app

The references are the GNOME HIG and the core apps: few controls at rest, a header bar and a
primary menu instead of a menu bar, popovers, and layouts that adapt down to a phone.

| Surface | What it is |
|---|---|
| **Header bar** | As built: a handful of buttons, a View menu and the primary menu, nothing about the selection; the word processor's also has an Insert menu, the one exception (`doc/text-shell.md`, "Four surfaces"). |
| **Format bar** | The top bar of the window's `AdwToolbarView`, as built, admission test unchanged. Under a narrow breakpoint it moves to the **bottom** bar, where a thumb reaches it. |
| **Utility pane** | The HIG's pattern for a pane subordinate to the main view: trailing, `AdwOverlaySplitView`, overlaying the document when narrow. Shows the inspection as boxed lists. **Off at first**, toggled from the header bar. Its key is Alt+Return, the HIG's *Properties*: F9, the HIG's sidebar key, is Recalculate in a spreadsheet and the outline in the word processor. |
| **Command palette** | Ctrl+Shift+P in both windows, and Ctrl+K in the spreadsheet, as built: GNOME has no menu bar, so this is where the long tail of verbs is searched. |
| **Context menus** | Popover menus from the inspection's verbs, as built. |

The HIG's *selection mode* (an action bar of verbs along the bottom while items are selected) is
for collections of items, not for cells, and is not borrowed.

### 4.4 The terminal and the browser

Outside this pass. Both can read the inspection if a use appears.

## 5. As built: one selection, three windows

The same selection, asked the same question by `grind_sheet::inspect` or `grind_text::inspect`,
answered by three different surfaces. What each shows is the inspection: the subject in words, its
facts, its properties and the verbs a surface has room for.

### 5.1 Where things are

| | Windows | macOS | GNOME |
|---|---|---|---|
| The long tail of commands | menu bar: File · Edit · View · Insert · Format · Sheet · Data · Tools · Help (no Sheet or Data over text) | menu bar, searched by Help | the command palette (Ctrl+Shift+P; Ctrl+K in the spreadsheet) and the primary menu |
| Frequent commands | the **command bar**, one row under the menu bar | the **toolbar**, customizable | the **header bar**, a few buttons and the View menu, never about the selection but the word processor's Insert |
| Formatting the selection | the command bar's fixed part, the rest in `…` and the Format menu | the **inspector** (and the system's Font and Colors panels) | the **format bar** under the header bar |
| What the selection is | the **Details pane** | the top of the **inspector** | the **utility pane** |
| Shown at first | Details pane closed, as Explorer's | inspector open, as a Mac document app's | utility pane closed |
| Opened with | Alt+Shift+P, View ▸ Details Pane, the toggle at the bar's far end | ⌥⌘I, View ▸ Show Inspector, the toolbar's trailing button | the header bar's *Details* toggle; *Details* in the palette, and in the word processor's View menu; Alt+Return, the HIG's key for an item's properties |
| A document window opens | maximised (a second `ShowWindow`, since the first takes the launcher's) | zoomed to the screen's visible frame | maximised |
| A narrow window | commands move into `…`, latest first | the toolbar's own overflow | the format bar moves to the bottom; the panes overlay the document; the word processor's header hides what its main menu has, and takes View into it |

### 5.2 Verbs that follow the selection

Only Windows changes its commands with the selection, because File Explorer does. A Mac toolbar
and a GNOME header bar keep theirs still; on those platforms the verbs are in menus, context menus
and the palette.

| Selected | Windows command bar, after its fixed part |
|---|---|
| a range of cells | Sort A–Z, Sort Z–A, Filter, Chart, Merge |
| whole columns | Insert, Delete, Hide, Width… |
| whole rows | Insert, Delete, Hide, Height… |
| a chart | the other chart kinds, Edit, Delete |
| the text cursor | Table, Picture, Bookmark… |
| the text cursor on a link | Link…, Remove Link, Table, Picture |
| a picture | Describe… |
| a span of text | Link… (Cut, Copy and Paste are fixed, Clear Formatting is in `…`) |

The fixed part is Save, Undo · Cut, Copy, Paste · B, I, U · the number format over cells, the font and
size over text. `…` always holds the formatting the bar leaves out: strikethrough, alignment,
indent, wrapping, the colours, decimals, thousands and Clear Formatting over cells; strikethrough,
monospace, the two colours and Clear Formatting over text. Icons are Segoe Fluent Icons or Segoe
MDL2 Assets; without either (Wine) each button says its word.

### 5.3 The facts, in each platform's words

| Fact | Windows (Details pane) | macOS (inspector heading) | GNOME (utility pane) |
|---|---|---|---|
| subject, cells | *Cells A1:B3*, *Columns B:C*, *All of Sheet1*, *Chart* | *Cells A1:B3*, *Columns B–C*, *Whole Sheet* | *Cells A1:B3*, *Columns B to C*, *The Whole Sheet* |
| subject, text | *Insertion point*, *Selected text*, *Picture* | *Insertion Point*, *Selected Text*, *Picture* | *Insertion Point*, *Selected Text*, *Picture* |
| size | *2 columns by 3 rows* | *2 columns × 3 rows* | *2 columns by 3 rows* |
| totals | Filled cells, Sum, Average, Formulas, Merged | Filled, Sum, Average, Formulas, Merged | Filled Cells, Sum, Average, Formulas, Merged |
| text | Paragraph, Words, Characters, Paragraphs, Table cell, Link, Description | Words, Characters, Paragraphs, Table Cell, Link, Description; the paragraph is the pop-up under it | Paragraph, Words, Characters, Paragraphs, Table Cell, Link, Description |
| properties | rows of *Yes*, *No*, *Some cells* / *Some text* | not listed: the inspector's controls show them, pressed or not | boxed rows of *On*, *Off*, *Some Cells* / *Some Text* |
| layout | a Properties sheet: label and value side by side, *Contents* then *Formatting* | a bold title, small grey labels, then the controls; for cells, *Text*, *Number* and *Cell* tabs | an `AdwPreferencesPage`: a group per heading, a property row per fact |

Capitalisation follows the platform: sentence case on Windows, title case on the Mac and GNOME.
A Mac inspector over a chart or a picture shows only its heading, since neither has formatting the
inspector sets.

### 5.4 What a platform has that the others do not

- **Windows**: verbs that change with the selection (§5.2), and the `…` overflow, a
  `CommandBar`'s secondary commands, holding the formatting the bar has no room for.
- **macOS**: a toolbar a person rearranges (View ▸ Customize Toolbar…, where the formatting
  controls also live); the system's Font and Colors panels; the inspector open from the start and
  shared with Show Source, one or the other.
- **GNOME**: an adaptive layout below 640sp, where the format bar moves to the bottom and the
  outline and the utility pane lie over the page.

## 6. What the first draft got wrong, kept as a warning

- A pane with one name, one place and one default on three platforms is a cross-platform pane,
  however native each widget in it is.
- "Contextual" was treated as a goal. It is a property some platforms' apps have, and only those
  should have it.
- A shared verb list rendered as the same *With this selection* block everywhere would have made
  every window read like the same app. The verbs are shared; the block is not.

## 7. Order of work

Each platform is independent; nothing waits for another to match it.

| | Milestone | Done when |
|---|---|---|
| C0 | `grind_sheet::inspect` | tested with no display; every verb a shell offers is named by a subject or by a document-wide menu |
| W1 | Windows menus regrouped | `menu.rs`'s tests; checked under Wine, both panes |
| W2 | Windows command bar, replacing the format strip (built for both panes) | `--render-to` frames for a range, a cell, a column and a chart |
| W3 | Windows Details pane (built for both panes) | the same frames with the pane open |
| M1 | Mac toolbar made customizable; B/I/U to the inspector; Font and Colors panels (built) | `scripts/mac-remote.sh renders` |
| M2 | Mac inspector (built) | the same |
| G1 | GNOME utility pane, and the format bar's narrow layout (built for both windows) | `--render-to` frames, wide and narrow |
| T* | `grind_text::inspect` (built, with `grind text inspect`), then the text windows in the same order (built) | as above |

## 8. Open

- Whether the Windows command bar shows labels beside its icons by default (WinUI's default is
  labels below or to the side; Explorer shows them to the side).
