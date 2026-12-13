<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Every setting is in one text file, and a variable can override it

## Problem

What a person chose for all their documents is in five files in `~/.config/grind/`, each with its
own syntax, reader, writer and command:

| File | Holds | Set with | Read by |
|---|---|---|---|
| `locale` | one bare word | `grind locale` | `core/src/locale.rs` |
| `fit-on-open` | one bare word | `grind sheet fit-on-open` | `sheet/src/fit.rs` |
| `spelling` | `text en-US`, a line per kind of document | `grind text spelling`, `grind sheet spelling` | `spell/src/lib.rs`, `preference` |
| `grammar` | `key value`, and ignored rules | `grind grammar` | `grammar/src/setting.rs` |
| `identity` | `key value` | `grind identity` | `core/src/person.rs` |

- Adding a setting means another file, parser, command and browser storage key.
- Nothing lists the settings, or says which are in force and why.
- A line grind cannot read is ignored in silence. A misspelt `anonymous on` puts the person's name
  back into their files.
- Only the locale has a variable (`GRIND_LOCALE`), so a script or a container has to write files
  to set anything else. A wrong one is ignored too: `GRIND_LOCALE=nonsense!` falls through to the
  system's locale with exit code 0.
- `grind grammar` is a setting and `grind text grammar` is the checker.

## Proposal

One file, `~/.config/grind/settings.kdl` (`%APPDATA%\grind\settings.kdl` on Windows):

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
}
view {
    fit-on-open on
}
```

Decisions:

1. **KDL.** It is what `.grind` is written in, so `grind-core` has the parser already, and it keeps
   comments and formatting when grind rewrites the file. TOML is better known and would be another
   dependency.
2. **One list in the core** has each setting's key, the values it takes, its default and its
   description. The reader, the command, the variables, the Preferences windows and the
   documentation come from it. A new setting is an entry there and the code that asks for it.
3. **Every setting has a variable, named by its key**: `identity.anonymous` is
   `GRIND_IDENTITY_ANONYMOUS`, `spelling.text` is `GRIND_SPELLING_TEXT`, `locale` is still
   `GRIND_LOCALE`. A list is separated by commas (`GRIND_GRAMMAR_IGNORE=a,b`) and replaces the
   file's. An empty variable is one not set.
4. **Order, strongest first**: a command's option, the variable, the file, the system (the locale,
   the account's name), the default.
5. **Nothing unreadable is ignored in silence.** An invalid variable or value ends a command with
   an error naming where it is. A window says so and takes the next source's answer.
6. **Anonymity fails closed.** An invalid `identity.anonymous`, from either source, and a file that
   does not parse both mean anonymous until they are put right.
7. **grind never overwrites a file it cannot parse**, and keeps every entry it does not know, so an
   older and a newer version share one file.
8. **A key never changes what it means.** A different meaning is a new key.
9. **One command**: `grind settings` lists every setting, its value and which source gave it;
   `get`, `set` and `unset` take a key; `--format json` as everywhere. It warns about an entry it
   does not know, and about a `GRIND_` variable close to a setting's name. `set` says when a
   variable still overrides what it wrote.
10. **The old commands go**, with no aliases: `grind locale`, `grind identity`, `grind grammar`,
    `grind text spelling`, `grind sheet spelling`, `grind sheet fit-on-open`.
11. **The old files are read while `settings.kdl` does not exist.** The first change writes it from
    them and deletes them. Dropping them outright would turn anonymous saving off for whoever
    relies on it.
12. **Only choices go in.** The personal dictionary (`words`) is a list that grows by itself and
    stays a file of its own, with `grind words`. Window sizes, recent files and recent commands are
    state and stay where they are (`core/src/window.rs`).

## To do

- [ ] `doc/settings.md`: the file, the order, the variables and the decisions above; a row in
      `CLAUDE.md`'s table.
- [ ] Core: the list of settings; reading the file and the variables with what is wrong and where;
      writing it through `atomic::write` with everything else in it unchanged. The variables come
      in as a function, as `config_home` takes them.
- [ ] Core tests: each source outranks the next; every key's variable is unique and is no other
      `GRIND_` name in the tree; comments and unknown entries survive a `set`; a broken file is
      never written; anonymity fails closed.
- [ ] Move `locale`, `person`, `spell::preference`, the grammar settings and `fit::on_open` onto
      it, and delete their readers and writers. The second fallback in `locale.rs`, `sheet/locale`,
      goes as well.
- [ ] Reading the old files, with a test from one of each to the new file. An old `grammar` file
      may hold a `languagetool` line, which is dropped.
- [ ] CLI: `grind settings`; the old commands removed from `cli/src/args.rs`, the guide, the parity
      documents, `examples/` and `ui_web/`'s and the shells' texts that name them.
- [ ] An invalid variable ends a command with an error, `GRIND_LOCALE` included.
- [ ] Every window: read through it, and a notice when something is wrong with the file or a
      variable.
- [ ] Browser: the same text under one `localStorage` key, read from the old ones once. A page has
      no variables.
- [ ] A test that `doc/settings.md`'s table of keys, variables and defaults is the core's list.
- [ ] Containers: an example with variables and one with the file mounted, in the user guide §9.6.
- [ ] `CHANGELOG.md`, under *Breaking changes*, with the new command for each old one; the user
      guide (via `grind text`); `doc/metadata.md`, `doc/spelling.md`, `doc/grammar.md`,
      `doc/fit.md`.

## Caveats

- No document type's vocabulary reaches `grind-core` (R8, `core/tests/generic.rs`). The list may
  name kinds of document, as `DocumentKind` does, but a setting's values that only one crate
  understands, such as the languages with a dictionary, have to be checked there.
- A program started from the desktop does not see the variables of a shell, and a Flatpak sees
  those of its sandbox. The file is the answer there; `config_home` finds the host's.
- Two windows changing different settings at once must not lose one: read again just before
  writing.
- Reading the old files is a fallback with an end: remove it a release or two later.
- Out of scope: settings for one folder or project, a system-wide file, synchronising between
  machines, and a variable for the dictionary.
