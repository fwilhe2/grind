<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The interface can be translated

## Problem

Every client's interface was English: the GNOME, Windows and Mac windows, the terminal, the browser and the
CLI's help and errors. Each speaks German now; what is open is under *To do*.

Numbers and dates already follow the locale (`locale` in
`doc/settings.md`), spelling has seven languages, and grammar has English and German
(`doc/grammar.md`), so a German user gets German number formats and a German spell check inside
an English window. `doc/not-doing.md` §3 records one related choice: month and weekday names in
number formats are English whatever the document's locale says.

The decision gets more expensive every release. Each feature adds strings to six clients, and
retrofitting translation later means touching every one of them.

## Proposal

Decided for 1.0: the interface is **translatable**, with German as the first translation. English
only, the smaller answer, was turned down.

`doc/translation.md` is the design: the English sentence stays in the code as the key, a language is
a `.po` file, the core looks it up, and one client after another is moved over.

## To do

- [x] Decide between English only and translatable.
- [x] A design document.
- [x] The mechanism in `grind-core`: the macros, the `.po` reader, the plural rule, the language chosen;
      the setting `language` and `GRIND_LANGUAGE`.
- [x] The CLI's short help (`-h`) and `po/de.po`, with the tests that hold the catalogue.
- [x] The CLI's long help.
- [x] The CLI's own sentences. `SENTENCES_LEFT` in `cli/src/words.rs` counts what a script reads, which stays.
- [ ] Someone who works in German reads `po/de.po` through.
- [x] The language macOS and Windows are set to, for their windows.
- [ ] Decide whether the CLI on Windows asks Windows for its language: it would need the `windows` crate and an
      `unsafe` call. In a Mac's terminal `LANG` says it.
- [x] The sentences the core crates hand to clients. Left in English: what a function does, the syntax errors of a
      projection or a script, and what is wrong inside a damaged file.
- [x] GNOME, both windows.
- [x] Windows. Not looked at in German: whether the longer words fit the command bar and the start screen.
- [x] Mac. Type-checked and unit-tested only: nobody has looked at it in German, nor at macOS's own panels, which
      follow the system's language and the bundle's `CFBundleLocalizations`.
- [x] Browser. Not looked at in a real one: whether the longer words fit the toolbar on a narrow window.
- [x] Terminal.
- [x] The feature matrix, the user guide and `CHANGELOG.md`.

## Caveats

- **Translated CLI help** changes what a script that parses it sees. `--format json` is what
  scripts should parse; the stability document says so either way.
- **A German catalogue needs a reader** who uses office programs in German, for the words as much as the
  grammar.
- **Out of scope:** month and weekday names in number formats (`doc/not-doing.md` §3); the user
  guide's language.
