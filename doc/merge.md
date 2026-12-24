<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Merging two versions of a document

`merge(base, mine, theirs)`: two people changed one document, `base`, and `mine` is brought into
`theirs`. `App::merge_changes` in `grind-sheet` and `grind-text` does it, on `theirs`, as one undo
step; `grind merge` is the CLI's.

## The rule

One thing changed on one side is taken from that side; changed to the same on both, it stays;
changed differently on both, it is a **clash**, which is asked about and never guessed. While one
clash is open nothing is changed at all.

| | what is compared |
|---|---|
| Spreadsheet | each cell's content, number format, look and checkbox; each column's and row's size and hiding; each name and chart; a sheet's rules, filter, frozen lines and visibility; the locale; the document properties |
| Text | each paragraph, heading, list item and table cell; the page setup; the document properties |

A formula's value is not compared. The merged document is recalculated, unless it holds results
grind cannot compute, which are then left as they are and reported.

Merged cells and array formulas are compared as whole rectangles.

## What makes the whole document one clash

**A sheet's rows, columns or sheets moved.** An address no longer means the same cell in both
versions. The file does not say that a row was put in, so this is found by looking: values that
stand once in both versions and are now, line by line, in another row or column; or a last line
that is the same one further along. A sort counts. It errs towards asking.

**Something a merge cannot carry.** grind keeps what it does not understand in a file by leaving
the file's bytes alone, and that works for `theirs`, whose bytes the result is saved over. A comment
or a letter spacing that `mine` added is in `mine`'s bytes only. To find it, everything the
model holds of `mine`'s changes is made to `base`, that is saved, and the file is compared with
`mine`'s: what is still different (`grind_core::odf::Unread`) is named in the clash. Settled for
`mine`, the result is built on `mine`'s file and `theirs`' changes are brought into it instead.

Where only one side changed at all there is nothing to ask, whatever it did: that side is taken.

## Text

A paragraph is known again by where it stands among the ones that did not change, and one that was
moved by its text. A table is one thing as long as both versions kept its shape: its cells are then
merged one by one, and otherwise a table both changed is a clash.

What both put in one place is all kept, one version's after the other's, unless it stands for
something both took out: two rewritings of one paragraph are a clash.

A table of contents is left as `theirs` has it, and the merge says it wants updating. Markdown is
refused: it is plain text, which git merges by itself.

## The result

`theirs` is changed by the same actions an edit is made of, so it is saved over its own bytes and
stays, where `mine` changed nothing, byte for byte what it was.
