<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Native chrome — each platform's best app, the same underneath

**Status: decided 2026-12-06, being built in §6's order.** Where a milestone has not landed, the
shells' own chrome sections (`doc/sheet-shell.md` "Four surfaces", `doc/windows-shell.md`
decision 4, `doc/macos-shell.md` decision 3) still describe what is there.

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
| **Header bar** | As built: a handful of buttons and the primary menu, nothing about the selection. |
| **Format bar** | The top bar of the window's `AdwToolbarView`, as built, admission test unchanged. Under a narrow breakpoint it moves to the **bottom** bar, where a thumb reaches it. |
| **Utility pane** | The HIG's pattern for a pane subordinate to the main view: trailing, `AdwOverlaySplitView`, overlaying the document when narrow. Shows the inspection as boxed lists. **Off at first**, toggled from the header bar. Its key is the one unsettled item: the HIG gives F9, which is Recalculate in a spreadsheet. |
| **Command palette** | Ctrl+K, as built: GNOME has no menu bar, so this is where the long tail of verbs is searched. |
| **Context menus** | Popover menus from the inspection's verbs, as built. |

The HIG's *selection mode* (an action bar of verbs along the bottom while items are selected) is
for collections of items, not for cells, and is not borrowed.

### 4.4 The terminal and the browser

Outside this pass. Both can read the inspection if a use appears.

## 5. What the first draft got wrong, kept as a warning

- A pane with one name, one place and one default on three platforms is a cross-platform pane,
  however native each widget in it is.
- "Contextual" was treated as a goal. It is a property some platforms' apps have, and only those
  should have it.
- A shared verb list rendered as the same *With this selection* block everywhere would have made
  every window read like the same app. The verbs are shared; the block is not.

## 6. Order of work

Each platform is independent; nothing waits for another to match it.

| | Milestone | Done when |
|---|---|---|
| C0 | `grind_sheet::inspect` | tested with no display; every verb a shell offers is named by a subject or by a document-wide menu |
| W1 | Windows menus regrouped | `menu.rs`'s tests; checked under Wine, both panes |
| W2 | Windows command bar, replacing the format strip (built for both panes) | `--render-to` frames for a range, a cell, a column and a chart |
| W3 | Windows Details pane (built for both panes) | the same frames with the pane open |
| M1 | Mac toolbar made customizable; B/I/U to the inspector; Font and Colors panels (built) | `scripts/mac-remote.sh renders` |
| M2 | Mac inspector (built) | the same |
| G1 | GNOME utility pane, and the format bar's narrow layout (built for both windows; no key yet) | `--render-to` frames, wide and narrow |
| T* | `grind_text::inspect` (built, with `grind text inspect`), then the text windows in the same order: Windows and GNOME built | as above |

## 7. Open

- The GNOME pane's key.
- Whether the Windows command bar shows labels beside its icons by default (WinUI's default is
  labels below or to the side; Explorer shows them to the side).
- The user guide, which today describes the windows together, would describe each platform's
  surfaces on their own terms.
