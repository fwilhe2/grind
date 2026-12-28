<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Settings

What a person chose for all their documents. Nothing here is ever written into a document. The
code is `core/src/settings.rs`.

## The file

`$XDG_CONFIG_HOME/grind/settings.kdl`: `~/.config/grind/settings.kdl`, or
`%APPDATA%\grind\settings.kdl` on Windows. A Flatpak uses the host's, not its sandbox's. The
browser keeps the same text in `localStorage`, under `grind.settings`.

```kdl
locale de-DE
identity {
    name "Ada Example"
    anonymous off
}
spelling {
    spreadsheet off
    text auto
}
grammar {
    check on
    style off
    ignore "builtin:double-space"
}
view {
    fit-on-open on
}
```

It is [KDL](https://kdl.dev), which `.grind` is written in too. It may be edited by hand: grind
changes the one value it is asked to change and leaves every other byte as it was, comments
included.

## The settings

| Key | Variable | Takes | Default | What it decides |
|---|---|---|---|---|
| `language` | `GRIND_LANGUAGE` | en or de | `en` | The language of menus, buttons and messages, from the next start |
| `locale` | `GRIND_LOCALE` | a locale such as de-DE, or none | `none` | How new documents, number formats, CSV imports and the tape spell numbers |
| `document-form` | `GRIND_DOCUMENT_FORM` | flat or package | `flat` | What a new document is saved as when its name does not say: one XML file, or the zip package |
| `identity.name` | `GRIND_IDENTITY_NAME` | a name | none | The name written as an author when one is asked for |
| `identity.anonymous` | `GRIND_IDENTITY_ANONYMOUS` | on or off | `off` | Save and export with no name, no time and no printer |
| `spelling.spreadsheet` | `GRIND_SPELLING_SPREADSHEET` | auto, off, or a language with a dictionary | `auto` | The language spreadsheets are spell-checked in |
| `spelling.text` | `GRIND_SPELLING_TEXT` | auto, off, or a language with a dictionary | `auto` | The language text documents are spell-checked in |
| `grammar.check` | `GRIND_GRAMMAR_CHECK` | on or off | `on` | Check grammar in text documents |
| `grammar.style` | `GRIND_GRAMMAR_STYLE` | on or off | `off` | Make style suggestions as well |
| `grammar.ignore` | `GRIND_GRAMMAR_IGNORE` | grammar rules, separated by commas | none | Grammar rules never reported |
| `view.fit-on-open` | `GRIND_VIEW_FIT_ON_OPEN` | on or off | `off` | Show every spreadsheet fitted to its content as it opens |

With no `locale`, the system's counts before the default: `LC_ALL`, `LC_NUMERIC`, `LANG`, and on
Windows and the Mac the region the person chose. With no `identity.name`, it is the account's full
name, from `/etc/passwd`.

With no `language`, it is the first of the system's that grind speaks: `LANGUAGE`, a list, then
`LC_ALL`, `LC_MESSAGES` or `LANG`, as gettext reads them (`doc/translation.md`). Windows sets none of
them, so there it is the language Windows itself is shown in. A `C` in the list stands for English and ends
it. Preferences offers *System* beside the two, which takes the entry out of the file. It has two pages, *General*
and *Languages*, the second with this, spelling and grammar (`grind_spell::preference`).

## Which value counts

Strongest first:

1. a command's option, such as `--locale` or `--anonymous`;
2. the variable, unless it is empty. `GRIND_GRAMMAR_IGNORE=a,b` replaces the file's list;
3. the file;
4. the system;
5. the default.

A program started from the desktop does not see a shell's variables, and a Flatpak sees only those
of its sandbox. The file is the answer there.

## When something cannot be read

- **An invalid variable or value ends a command** with exit status 1 and an error naming the
  variable, or the file and line. `grind settings` is the exception, since it is what mends it: it
  lists everything, says what is wrong, and ends with status 4.
- **A window says so** when it opens, and takes the next source's answer.
- **Anonymity fails closed.** An `identity.anonymous` that cannot be read, from the file or the
  variable, an `identity` section that is not one, and a file that does not parse all mean
  anonymous until they are put right.
- **A setting that is there twice** is one that cannot be read: which was meant is a guess.
- **A name that is no setting** is left alone, because a newer grind may have written it.
  `grind settings` points it out, and a `GRIND_` variable that is close to a setting's.
- **A file that does not parse is never written.**

## The command

```sh
grind settings                              # every setting, its value and where that comes from
grind settings get spelling.text
grind settings set spelling.text de-DE
grind settings set grammar.ignore builtin:double-space builtin:a-an
grind settings unset spelling.text          # the system or the default answers again
grind --format json settings
```

`set` says so when a variable still decides instead of what it wrote. A window that changes a
setting whose variable is set changes it for itself only, and says that it was not remembered.

## Decisions

- **One list.** `SETTINGS` in the core has each setting's key, the values it takes, its default
  and its description. The reader, the command and its help, the variables and the table above come
  from it, the table held to it by `cli/tests/settings.rs`. A new setting is an entry there and the
  code that asks for it.
- **KDL and not TOML**, which is better known and would be another dependency.
- **The edit is a splice in the text**, read back before it is believed, so that "every other byte"
  is true rather than likely.
- **A key never changes what it means.** A different meaning is a new key.
- **Two windows changing different settings do not lose one**: the file is read again just before
  it is written, and only what changed is written.
- **The languages with a dictionary** are known to `grind-spell` alone, so the core is handed the
  check (`HasDictionary`).
- **No migration.** The five files that held these before (`locale`, `identity`, `spelling`,
  `grammar`, `fit-on-open`) are not read.
- **Only choices.** The personal dictionary (`words`, `grind words`) is a list that grows by
  itself and is a file of its own. Window sizes, recent files and recent commands are state
  (`core/src/window.rs`).
- **Not covered**: settings for one folder or project, a system-wide file, synchronising between
  computers, and a variable for the dictionary.
