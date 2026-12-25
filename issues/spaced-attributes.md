<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A document that spells its attributes unusually can still be edited

## Problem

Writing changes as little XML as possible (R6), so the writers edit a start tag as text. They find an
attribute by searching for `name="`, and two legal spellings break that. Tried on 2026-12-25 on a
small `.fods`:

| In the file | Command | Answer |
|---|---|---|
| `style:name = "ce1"`, spaces around `=` | `sheet style FILE A1 --bold` | *refusing to write a broken document: a malformed attribute* |
| `table:style-name = "ce1"` | the same | the same |
| a sheet named `A table:print-ranges="q"` | `sheet print-range FILE A1:B1` | the same |

The file is left alone: the check in `core/src/odf/envelope.rs` catches it, so nothing is damaged.
But the document cannot be given that edit at all, and the message blames the document for what is
grind's doing. Other edits of the same files work, and so did setting text, formatting and page
setup in a `.fodt` spelled that way.

Three functions search as text, and about 45 places call them:

- `set_attributes`, `core/src/odf/envelope.rs:1081`. It misses `name =`, adds the attribute a second
  time, and that is the malformed result. It also matches inside another attribute's value.
- `tag_attr` and `suffix_attr`, `sheet/src/odf/write.rs:983` and `:994`. A miss is a silent `None`, so
  the caller goes on as if the attribute were not there. Not every caller was tried.
- `attribute_of`, `text/src/odf/write.rs:1763`, the same for the text document's tables.

No file by LibreOffice, Excel or grind is spelled this way. Hand-written files and other tools'
output can be, and R5 and R6 promise them the same care.

## Proposal

One function in `core/src/odf/` walks a start tag's attributes and gives each one's name, value and
place, quotes and spaces included. The four functions above become calls to it, and the two copies
outside the core go.

## To do

- [ ] Core: the walk, with tests for spaces and line breaks around `=`, both quotes, `>` in a value,
      and a value that looks like an attribute.
- [ ] `set_attributes` on top of it; every byte it does not change stays, spaces included.
- [ ] `tag_attr`, `suffix_attr` and `attribute_of` replaced and deleted.
- [ ] `never_worse.rs` in both crates: a vendored document respelled with spaces takes each edit the
      original takes.
- [ ] Time a save of the largest R7 document before and after.
- [ ] `CHANGELOG.md` under *Fixes*.

## Caveats

- The frames and files of every existing test must stay byte-identical: this changes how an attribute
  is found, not how it is written.
