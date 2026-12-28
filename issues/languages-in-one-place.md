<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Every language setting is in one place, called Languages

## Problem

Somebody who wants grind in another language, or their text checked in another one, has to know which of
several places holds which.

- The settings are in three groups of Preferences: `language`; `spelling.text` and `spelling.spreadsheet`;
  `grammar.check`, `grammar.style` and `grammar.ignore` (`doc/settings.md`,
  `ui_sheet_gtk/src/preferences.rs`).
- The way to them differs by client. The GNOME windows and the browser have *Interface Language…*, which opens
  the whole of Preferences (`ui_web/src/lib.rs`, `doc.language`). Windows and the Mac have it in Preferences
  alone, and in the terminal it is `:set language`. The spelling language is a submenu in GNOME, *Spelling Language…* on
  Windows and the Mac, and one palette entry per language in the browser.
- The picker on the status bar chooses the spelling language only. Grammar is switched in a menu, and nothing in
  the interface says that it knows English and German where spelling knows seven languages, or that it
  leaves spreadsheets alone (`doc/grammar.md` §1).

The two languages already have names that cannot be mistaken for each other, and the picker says `Spelling:`
(`doc/spelling.md`, *The picker on the status bar*). What is missing is one place that has both.

## Proposal

A **Languages** page in Preferences, the same in every window, in this order:

1. **Menus and messages**: System, English or Deutsch, with *from the next start* beside it, and where the
   system's came from.
2. **Spelling**: one row for text documents and one for spreadsheets, then *Personal Dictionary…*.
3. **Grammar**: checked or not, style suggestions, and the rules never reported, under a line saying that it covers
   text documents in English and German.

*Languages…* opens Preferences at that page. It replaces *Interface Language…* and the *Spelling Language* entries
of the menus and the palette. The status bar's picker keeps its quick choice of spelling language and ends with
*Languages…*. *Check Spelling* (Shift+F7), *Check Grammar* and going to the next finding stay where they are.

Decided:

- **A page of Preferences, not a dialog of its own**, so that no setting is shown in two places.
- **Text documents and spreadsheets keep a spelling language each.** No setting is renamed, so `grind settings`,
  the variables and the scripts that use them are untouched, and the CLI needs nothing new (R9).
- **The interface language takes effect from the next start**, and the page says so.

- **Windows keeps its one list**, with a heading over each section; *Languages…* puts the language sections first, and
  so does the browser.
- **The terminal has `:languages`**, which lists the settings with the `:set` that changes each.

## To do

Built in every client, and looked at in English and German in the GNOME windows, Windows (under Wine), the browser and
the terminal.

- [ ] The Mac's Settings looked at in English and German: two tabs, *General* and *Languages*, with *Personal
      Dictionary…* beside *Save*, and *Languages…* at the end of the picker. Only the compiler has seen it, since a
      drive script cannot reach a dialog that waits for an answer.

## Caveats

- **The two must not blur again.** The picker was once a flag, which read as the window's language and changed the
  text's. On one page the headings have to keep them apart: *Menus and messages* is about grind, *Spelling* and
  *Grammar* about what you write.
- A setting decided by a variable is shown and cannot be changed (`GRIND_LANGUAGE`, `GRIND_SPELLING_TEXT`), here as in the
  rest of Preferences.
- In the browser *All languages* means the dictionaries it has fetched so far (`doc/spelling.md`); the page should not
  promise more.
- **Out of scope:** changing the interface language without a restart, which means rebuilding every menu and label
  of an open window; one spelling language for both kinds of document; setting the language a document states; more
  languages for spelling, grammar or the interface (`issues/interface-language.md`).
