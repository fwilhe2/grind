<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# grind decides what language its interface speaks

## Problem

Every client's interface is English: the GNOME, Windows and Mac windows, the terminal, the
browser, the CLI's help and errors, and the user guide. The strings are written into each shell's
code, and there is no way to translate them.

That is a choice nobody has written down. Numbers and dates already follow the locale (`locale` in
`doc/settings.md`), spelling has seven languages, and grammar has English and German
(`doc/grammar.md`), so a German user gets German number formats and a German spell check inside
an English window. `doc/not-doing.md` §3 records one related choice: month and weekday names in
number formats are English whatever the document's locale says.

The decision gets more expensive every release. Each feature adds strings to six clients, and
retrofitting translation later means touching every one of them.

## Proposal

Decide, for 1.0, one of two things, and write it down in `doc/not-doing.md` or a design document:

- **A. English only, on purpose.** The interface stays English; locale governs documents, not
  chrome. Stated in `doc/not-doing.md` with the reason and what would reopen it. Nothing else
  changes.
- **B. Translatable.** One mechanism shared by every client, chosen once:
  - **Where the strings live.** Each shell's strings in one catalogue, or (better) the ones the
    shells share, such as verb names, inspection facts and error messages, in the core, which
    `doc/native-chrome.md` §1 already treats as shared facts.
  - **The format.** Fluent (`fluent-rs`) or gettext `.po`. Fluent handles plurals and grammatical
    case without code; gettext has the translator tooling. Either goes in `doc/third-party.md`.
  - **The language chosen**: the system's, overridable by a setting `language` and `GRIND_LANGUAGE`
    (`doc/settings.md`), separate from `locale`.
  - **The user guide** in more than one language is a separate, larger decision.
  - **A test** that every string in a shell is in the catalogue, the same ratchet shape as
    `cli/tests/parity.rs`.

Recommendation: **A for 1.0**, stated plainly, with B's design noted as what reopening means. The
user base is small and German is the only other language with grammar support. B is worth it once
someone will translate and keep a catalogue current.

## To do

- [ ] Decide A or B.
- [ ] A: a row in `doc/not-doing.md` (*A translated interface*) with the reason, what reopens it
      and B's outline; the stability document (`issues/what-1-0-promises.md`) says the CLI's
      messages are English.
- [ ] B: a design document; the mechanism in the core; the CLI first (help and errors), then
      each client; a German catalogue as the proof; the setting; the ratchet test; `CHANGELOG.md`.

## Caveats

- **Translated CLI help** changes what a script that parses it sees. `--format json` is what
  scripts should parse; the stability document says so either way.
- **Platform words** differ per language as they do per platform (`doc/native-chrome.md`): a
  catalogue per shell, not one for all, if B is chosen.
- **Out of scope:** month and weekday names in number formats (`doc/not-doing.md` §3); the user
  guide's language.
