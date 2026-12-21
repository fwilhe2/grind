<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The GNOME text window follows the four-surfaces rule

## Problem

The GNOME word processor's main menu has grown into the place every verb goes. `primary_menu` in
`ui_text_gtk/src/main.rs` holds about forty entries in eight sections, with submenus for starters,
spelling and grammar, and each new feature adds another.

- **It breaks its own rule.** The comment above its insert section says the menu holds "the
  document and the window, nothing about the selection" (`doc/sheet-shell.md`, "Four surfaces").
  Yet Insert Picture, Table, Link, Footnote and Endnote, Picture Alt Text and Edit Note all act at
  the caret. Alt Text is in the page's right-click menu as well (`view::context_menu_model`).
- **View state is mixed in with tools.** Outline, Details, Focus Mode, Show Bookmarks and Show
  Source sit beside Find, Word Count and Check Document. Zoom alone has its own menu, in the
  status bar.
- **Unrelated neighbours.** Document Properties and Import Report sit in the Markdown section.
- **No command palette.** The spreadsheet window answered the same growth with a palette over its
  table of actions (`ui_sheet_gtk/src/palette.rs`, Ctrl+K), so a verb always has a home that is
  allowed to grow. `doc/sheet-shell.md` "Why this cannot rot" explains why that table cannot be
  bypassed. The text window has no such home, so its main menu takes every verb.

## Proposal

Apply the spreadsheet's four surfaces (`doc/sheet-shell.md`, "The rule") to the text window, with
one difference for a word processor: Insert gets a button.

| Surface | Holds | Grows? |
|---|---|---|
| **Header bar** | Outline · Open · Save · Undo/Redo · Go to · **Insert (+)** · **View** · ☰ | No |
| **Format bar** | unchanged: what reads and writes a property of the selection | No |
| **Right-click menu** | what acts on the thing at the caret or under the pointer | Slowly |
| **Command palette** + the menus | everything else | Yes |

Decisions:

- **Insert is a header-bar menu button** (`list-add-symbolic`): Picture…, Table…, Link…,
  Footnote…, Endnote…. Inserting at the caret is what a writer does most after typing, and a
  right-click alone hides it. The same verbs are also in the right-click menu's Insert submenu
  and the palette. This is the one exception to the spreadsheet's rule. It is recorded in the
  doc, so the next verb does not use it as precedent.
- **A View menu button**, as the spreadsheet has (`ui_sheet_gtk/src/chrome.rs`, `view_menu`):
  the zoom group, then Outline, Details, Focus Mode, Show Bookmarks and Show Source as check items
  over their stateful actions. The status bar keeps its zoom button.
- **The right-click menu gains the caret's verbs**: Edit Note… on a note, Alt Text… and Replace
  Picture… on a picture (already there), Link…, and the Insert submenu.
- **A command palette**, built from the window's table of actions, so a verb cannot be added
  without appearing in it. It is reached with **Ctrl+Shift+P**, *Find a Command…* in the main menu,
  and a search button in the header bar. Ctrl+K stays Insert Link, as in every word processor.
  The spreadsheet adds Ctrl+Shift+P beside its Ctrl+K, so one key works in both windows.
- **Print Preview moves to Ctrl+Shift+O**, LibreOffice Writer's key: its global accelerator
  `O_SHIFT_MOD1` is `.uno:PrintPreview`, and Writer's module does not rebind it (26.8.3.1,
  `share/registry/main.xcd`). The Outline toggle loses Ctrl+Shift+O and keeps F9.
- **The palette's code is shared, not copied.** `palette.rs` moves to a place both GNOME
  windows use; the ranking is already `grind_core::search::score`. If a shared GTK crate is more
  than this is worth, the file is copied the way `sibling.rs` is, with a note saying so.
- **The main menu becomes about fifteen items in four sections**: New, New from Starter, Open,
  Save, Save As · Import and Export (Markdown, PDF), Print…, Page Setup…, Document Properties… ·
  Find a Command…, Check Document, Spelling ▸, Grammar ▸, Word Count · Preferences, Keyboard
  Shortcuts, User Guide, About. Import Report stays reachable from its toast and the palette.

## To do

- [x] Check LibreOffice Writer's key for print preview; on a different key, choose again before
      going on. Ctrl+Shift+O, as planned.
- [ ] Palette: share or copy `palette.rs`, feed it from the text window's actions table, and add
      Ctrl+Shift+P and a header button; Ctrl+Shift+P in the spreadsheet as well.
- [ ] Header bar: the Insert and View menu buttons; each menu a function returning a `gio::Menu`,
      so the chrome tests can walk it.
- [ ] Right-click menu: the caret's verbs and the Insert submenu, shown only where they apply.
- [ ] Main menu cut to the four sections; Print Preview to Ctrl+Shift+O; the shortcuts window
      rows to match.
- [ ] Chrome tests, the spreadsheet's set: every verb in the palette; a verb in one menu only, with
      Insert's header-and-context exception listed by name; nothing in the main menu acts on the
      selection; every menu's actions exist.
- [ ] `doc/text-shell.md`: the four surfaces for this window, with the Insert exception;
      `doc/native-chrome.md` §4.3 and §5.1; `doc/sheet-shell.md` for the second palette key.
- [ ] A frame with `--render-to`, or a Broadway screenshot, of the header bar and each menu, wide
      and narrow (below 640sp the header must still fit).
- [ ] User guide via `grind text` (the GNOME window's menus and the palette key, with a new
      picture through `scripts/user-guide-pictures.py`); `CHANGELOG.md`, *Changes*.

## Caveats

- **Only the GNOME text window.** The Windows and Mac text windows have menu bars, which are
  their growth surfaces (`doc/native-chrome.md` §4.1, §4.2). The spreadsheet window changes only
  by its second palette key.
- **Moving a key breaks a habit.** Anyone who learned Ctrl+Shift+P for Print Preview or
  Ctrl+Shift+O for the Outline has to relearn it; the CHANGELOG line says so.
- **A narrow header bar.** Two more buttons must still fit at the narrow breakpoint; if they do
  not, View folds into the main menu there, not Insert.
- **Decided against:** inserting from the format bar (it fails the bar's admission test); a menu
  bar (not GNOME's, `doc/native-chrome.md` §4.3); a ribbon (§3).
