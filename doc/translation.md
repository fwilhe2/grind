<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# An interface in more than one language

**Status:** the mechanism, the command line with its help, what the core crates say, the terminal, both GNOME
windows, the Windows and Mac windows and the browser are built, with German.
What is left is `issues/interface-language.md`.

By 1.0 the interface can be translated, and German is the first translation. This is about what
grind says: menus, notices, errors, help. How numbers and dates are written follows the locale
(`doc/settings.md`), the language text is checked in follows the document (`doc/spelling.md`), and
neither changes.

## 1. How much there is

A rough count on 2026-12-26 of string literals with two words in a row, tests left out: 3,200 in the
clients (874 browser, 503 terminal, 473 Mac, 367 Windows, 363 and 252 GNOME, 351 CLI) and 3,300 in
the core crates, where many are never shown. The CLI's help is on top, since it is written as doc
comments. So the way in must be gradual: one client at a time, with what is not translated yet
shown in English.

## 2. The English stays in the code

`tr!("Could not open {name}")`: the English sentence is the key, as in gettext, and a language is one
`.po` file. A sentence with no translation is shown in English.

| | gettext's way | Fluent (Apache-2.0 or MIT) |
|---|---|---|
| Moving a string | wrap it where it stands | invent an id, move the sentence to a file |
| Reading the code | the sentence is there | an id is there |
| A changed sentence | loses its translation until someone looks | keeps one that may be wrong |
| Plurals | one form per count, by the language's rule | the same, and any other case split |
| Translators' tools | nearly all of them | few |

Fluent's extra power is for sentences that vary by gender or case, which an office suite's short
labels hardly have. Its cost is an id for each of several thousand strings.

grind reads the `.po` file itself, when it starts in another language than English: the part it needs
(a sentence and its plural forms) is small, and no crate is added. Rust's `format!` takes no
translated sentence, so `tr!` fills the values in by name, and rustc still checks the names against
the English.

## 3. The parts

- **`grind-core` holds the mechanism** (`core/src/words.rs`): the macros `tr!` and `tr_n!`,
  `tr_later!` for a table that cannot look a sentence up where it stands, the lookup and the choice of
  language. It holds no sentence of a document type (R8), so the catalogue is given
  to it once, when a program starts.
- **`po/de.po` is one catalogue** for everything, and `grind_open::speak` hands it over, since every
  client depends on `grind-open`. Where platforms use different words for one thing,
  the shells already write different English, so they have different keys. A word that means two
  things will need a context, gettext's `msgctxt`; none has so far.
- **The language** is the setting `language`, over it `GRIND_LANGUAGE`, and else the system's:
  `LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`, or what Windows, macOS or the browser says. It is
  separate from `locale`: German numbers in an English window stay possible.
- **A grammar rule for one language** says what it found in that language; a rule for all of them says it in
  the interface's.
- **A window looks labels up itself** (`grind_core::said`) where a crate's list is also what a file or a
  command spells, as a chart's kinds and the fields of a document's properties are.
- **The terminal's help pages** are one text each, since their columns are set by hand: a changed line is
  changed in `po/de.po` too, in both languages. The words of a command stay English.
- **Windows' menu** marks the keyboard's letter in the English label. A translated one takes the first letter
  of a word that nothing else in its menu answers to (`menu::spoken`), so no translator picks letters.
- **The browser's page** is written in English, and `ui_web/src/page.rs` looks up each text and label of
  `index.html` once, as the page starts. The language is the setting's, else the browser's own. The print
  module is a program of its own and is handed the catalogue when it loads.
- **The Mac's drive scripts** find a menu item by its English title, so `--drive` speaks English whatever the
  setting says. macOS's own panels and menu rows follow the system, in the languages
  `CFBundleLocalizations` lists.
- **GTK's own words**, Ctrl and Shift in a menu and the buttons of a file dialog, are translated by GTK, in
  the system's language whatever `language` says.
- **The CLI's help** is translated as the command tree is built, by looking up each text clap was
  given (`cli/src/words.rs`). No doc comment changes. What clap has no way to replace stays
  English: the refusal of a wrong command line, `[default: …]`, and what each value of an option means.

## 4. What stays English

- With `--format json`, everything, the message of a failure too. Rule ids, verbs, flags, exit statuses, and
  the columns on standard output: what a script reads. A sentence standing in one, a `lint` finding's or
  a refusal's, is translated.
- What a function does, the syntax errors of a projection or a script, and what is wrong inside a
  damaged file: read beside English syntax or the ODF names, or by whoever reports the bug.
- Function names in formulas, and month and weekday names in number formats (`doc/not-doing.md` §3).
- What is written into a document, apart from what a person asked for by name.
- The user guide, the release notes and `doc/`. A translated guide is a decision of its own.

A script that reads the CLI's plain messages sets `GRIND_LANGUAGE=en`. The tests do.

## 5. What holds it

- **A test per crate counts the sentences not yet wrapped**, a number that only goes down
  (`cli/src/words.rs` for the command line).
- **A test per catalogue**: each key is a sentence the code still has, and a translation names the
  same `{placeholders}`.
- **A sentence is wrapped whole.** One put together from pieces cannot be translated, so wrapping it
  rewrites it, plural forms included.

## 6. The order

1. The mechanism, the setting and the CLI's errors and help, with German. It proves every part, and
   its output is easy to test.
2. The sentences the core crates hand to every client.
3. The GNOME windows, then Windows, the Mac, the browser and the terminal. Layouts are looked at in
   German, whose words are longer.
