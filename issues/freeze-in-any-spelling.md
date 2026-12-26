<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A freeze is saved into view settings spelled any legal way

## Problem

Freezing rows or columns changes LibreOffice's view settings in the file, and
`sheet/src/odf/settings.rs` finds its place in them by searching for text such as
`<config:config-item-set config:name="ooo:view-settings"`. In a file that spells the same thing with
spaces round the `=`, or with another prefix than `config`, the save is refused: *the frozen rows and
columns (this file's view settings are not spelled as LibreOffice writes them)*. Nothing is lost, and
every other edit of such a file is saved (`sheet/tests/never_worse.rs`).

No file by LibreOffice, Excel or grind is spelled this way.

## Proposal

`patch` walks the elements with `grind_core::odf::xml`'s `children` and `attributes`, as the rest of
the writer does.

## To do

- [ ] `patch`, `entries_renamed`, `said` and `without_owned` over the elements rather than the text.
- [ ] `never_worse.rs`: `freeze` is no longer left out of
      `a_document_with_its_attributes_spelled_apart_takes_every_edit`.
