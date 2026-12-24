<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Metadata and anonymous saving

**Decided 2026-11-29.** What a document says about itself (`office:meta`, Part 3 rng:7954),
who grind says wrote it, and how to save with nothing that leads back to a person or a machine.

## Decisions

1. **Written only when asked.** A save leaves `meta.xml` as the file had it, and a new document
   has none, so saving an unchanged file still gives the same bytes. grind never stamps an
   author, a date, an editing time or itself as generator on its own. `grind meta` sets
   metadata.
2. **The author is a name the person chose or the account's.** The setting
   `identity.name` (`doc/settings.md`) holds a name; without one it is the GECOS full name from
   `/etc/passwd`, up to its first comma. Nothing else is asked: `getent` could query a directory
   server over the network (R12), and Windows and macOS have no `/etc/passwd` entry, so there the
   name is only the remembered one. Setting an author writes it as `meta:initial-creator` and
   `dc:creator`, so the two cannot name different people.
3. **Anonymous mode scrubs.** Turned on for one command (`--anonymous`) or for every save
   (the setting `identity.anonymous`, read by every window at each save and export; one that
   cannot be read counts as on). A save then takes
   out, whatever the file carried:
   - in `office:meta`: `meta:initial-creator`, `dc:creator`, `meta:printed-by`,
     `meta:creation-date`, `dc:date`, `meta:print-date`, `meta:editing-cycles`,
     `meta:editing-duration`, `meta:generator`, `meta:template` (a path on someone's disk),
     `meta:user-defined` and `meta:auto-reload`. Title, subject, description, keywords,
     language and statistics stay: they are the document's, not the person's;
   - in `office:annotation`: `dc:creator`, `dc:date`, `meta:creator-initials`,
     `meta:date-string` and `loext:sender-initials`, all optional there (rng:7619);
   - in `office:change-info`, where the schema requires both (rng:7732): `dc:creator` becomes
     empty and `dc:date` the fixed moment;
   - in `settings.xml`: every `config:config-item` named `Printer…`, `CurrentDatabase…` or
     `PrintFaxName` — the printer and database the file was last used with, as LibreOffice
     writes them;
   - signatures (`META-INF/*signatures*`), which name the signer and no longer hold anyway;
   - every package entry's time, which becomes the fixed moment.
4. **The fixed moment** is `SOURCE_DATE_EPOCH` when set (the reproducible-builds convention),
   else 2026-01-01T00:00:00. A zip entry holds nothing earlier than 1980, so an earlier setting
   is dated 1980-01-01, which is also what grind's zip writer stamps on every entry it writes.
5. **A PDF carries the document's metadata**: title (else the file's name), author, subject
   (else the description), keywords, language, and `meta:creation-date` as its date. Anonymous,
   it has no author and the fixed moment as its date. Without properties
   (`grind_print::Properties::Without`, `--without-properties`), it has none of them, not even
   the file's name as a title, and the fixed moment. Every export asks which of the three.
6. **The browser shell cannot read the setting.** A page has no `~/.config`; `grind serve`
   scrubs what the page saves when it runs anonymous.

The scrub works on the bytes of a whole file after the writer has made it
(`grind_core::odf::scrub`), so both document types share it and neither model changed: every
other byte is the writer's.

A window edits the title, subject, description, keywords and author (`Meta::editable`) the same
way: `App::set_meta` keeps what was set since the document was read as a `MetaChanges` in the
model, one undo step, and `write_bytes` applies it to the file the writer made, before a scrub.
`App::meta` is the file's metadata with those changes on top.

## Not covered

- No window changes the anonymous setting, which is `grind settings`' to change, or the fields that
  are not `Meta::editable`: language, who saved it, the dates and the generator.
- `officeooo:rsid` and `officeooo:paragraph-rsid`, LibreOffice's per-session edit ids, stay. They
  name no one, but two documents edited in the same session share them.
- Fields in the body that show an author (`text:author-name`, `text:creator`) keep their text:
  that is content the person can see and edit.
- `grind serve`'s history is a git repository, and its commits carry git's own identity, and with
  `--user-header` the name of who saved, also when it saves anonymously.
- A picture keeps whatever its own file says (EXIF).
