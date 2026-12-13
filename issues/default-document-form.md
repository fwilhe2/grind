<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# You choose whether new documents are flat or packages

Needs `issues/settings-in-one-file.md`.

## Problem

A new document is flat XML (`.fods`, `.fodt`) unless its name says otherwise, so that it can be
read in a diff (`doc/flat-first.md`). Someone who keeps no documents in git, or shares them with
people who expect `.ods` and `.odt`, has to change the type in the Save dialog every time.

No window has a place for a choice like this either. The choices that hold for every document are
spread over menus and commands.

**Saving can change a file's form by itself.** The form comes from the name alone
(`Form::from_path`, called by `save_file` in `sheet/src/lib.rs` and `text/src/lib.rs`). A package
whose name has no extension, changed in one cell, is written back as flat XML. `doc/flat-first.md`
says no document is ever converted behind somebody's back.

## Proposal

A setting, `document-form`, `flat` or `package`, with the variable `GRIND_DOCUMENT_FORM`. Flat stays
the default. And a Preferences window for it and every other setting.

Decisions:

1. **It decides only where the name does not.** `book.ods` is a package and `book.fods` is flat,
   whatever the setting.
2. **Windows propose it**: the Save dialog's name, extension and first file type, and the name of a
   browser's download. An imported document is a new one.
3. **The CLI follows it too**: `grind sheet new book` writes the form the setting says. A script
   that has to write the same file everywhere sets the variable, as it does with `GRIND_LOCALE`.
4. **An existing file keeps its form**, with or without an extension and whatever the setting.
5. **One setting for both document types.** A second one waits for someone who needs the two to
   differ (`doc/simplicity.md` rule 3).
6. **`.grind` is not a value.** Only grind reads it, and a new document should open elsewhere.
7. **Preferences is made from the core's list of settings**: a switch, a list of choices or a text
   field for each. One overridden by a variable is shown locked, with the variable's name. Changes
   apply at once and are kept for every window.
8. **A switch that is already in a menu stays there** (Fit on Open, spelling's language) and changes
   the same setting.

## To do

- [ ] Core: saving over a file keeps the form it has when its name has no extension that says one;
      tests for a package and a flat file named without one, in both document types. This does not
      need the setting and can land first.
- [ ] Core: `document-form` in the list; the form a name asks for, given what to do in doubt, with
      the setting read by the caller and not inside `Form::from_path`.
- [ ] CLI: `new`, `import`, `build`, `convert` and every other verb that names a new file; a test
      with the variable for each value; a line in `examples/sample-sheet.sh`.
- [ ] GNOME: the Save dialog, and Preferences (`AdwPreferencesDialog`) in both windows' menus. The
      sheet's *Document Settings* is about one document and stays apart.
- [ ] Windows: the Save dialog's name, extension and first type (`save_path`,
      `ui_win32/src/dialog.rs`); Preferences.
- [ ] Mac: the save panel's type; Settings… under ⌘,.
- [ ] Browser: download names (`UNTITLED_SHEET`, `UNTITLED_TEXT`); Preferences.
- [ ] Terminal: `:set <key> <value>`, with the values completed.
- [ ] `doc/flat-first.md`: the setting, and decisions 1 to 4; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`; the user guide §2.6 and §7.2 (via `grind text`).

## Caveats

- `doc/flat-first.md` argues that a preference nobody finds is no differentiator. That is why flat
  stays the default and the setting only moves it for those who ask.
- Its section on what a package loses when saved ("one place the package is genuinely worse") may
  be older than the code: `text/tests/never_worse.rs` holds both forms now. Check it before the
  setting makes packages more common, and correct whichever is wrong.
- Documents grind opens for itself, such as an empty window's or an import's, stay flat in memory
  (`fresh_document`). What is saved is what matters, and the first save must write the form the
  name says.
- Out of scope: converting existing documents, which is `grind convert`.
