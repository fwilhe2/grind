<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Open a Markdown file, edit it, save it as Markdown, and diff only what changed

## Problem

`grind text` can be a Markdown editor only through ODF today:

- Opening a `.md` file imports it into a new, unsaved document (`open/src/lib.rs`; user guide
  §4.7). Save asks for a `.fodt`; getting Markdown back is Export Markdown (Ctrl+Alt+S) or
  `grind text export-md`, a separate step to a separate file.
- The export is a fold over the block model (`text/src/commonmark.rs`), so it rewrites every
  block: list markers become `- `, emphasis, escapes, line wrapping, reference links and table
  alignment come out the way the writer spells them. Saving a README without touching it
  produces a diff over the whole file.
- Raw HTML is dropped on the way in (`commonmark.rs`, "named losses"). A README with
  `<p align="center">`, `<details>` or `<img width=…>` loses it.
- `doc/not-doing.md` §1 makes CommonMark an export only: "Anything that is not ODF, for
  writing".

## Proposal

A Markdown file is a document in its own right: it opens as itself, Save writes it back as
Markdown to the same path, and a save changes only the bytes of the blocks that were edited.

- **Source-preserving save.** Each block read from Markdown keeps its source span (pulldown-cmark
  gives offset ranges). On save, an untouched block is written as its original bytes, separators
  between blocks included; only an edited, inserted or moved block goes through the writer. A
  save with no edits is byte-identical. This is rule 7 (saving never makes a file worse) applied
  to Markdown, the analog of the ODF splice in `grind_core::odf::envelope`.
- **Raw HTML is opaque.** An HTML block becomes a block whose text is its source, shown as
  source in a monospace face and written back verbatim; inline HTML becomes a run carried the
  same way. grind does not parse HTML, render it or validate it. Editing inside one is editing
  its text.
- **Flavour.** CommonMark plus GitHub's extensions: tables, strikethrough, task lists and
  autolinks (pulldown-cmark's options; `ENABLE_TABLES | ENABLE_STRIKETHROUGH` are on already).
  Anything the model cannot hold (front matter, footnote definitions, link reference
  definitions) is carried as an opaque block like HTML rather than dropped.
- **What Save means.** Save on a Markdown document writes Markdown; Save As offers ODF as a
  conversion, with the named losses going the other way (opaque blocks stay text). Formatting
  Markdown cannot say (underline, colour, size) is unavailable in a Markdown document's toolbar
  and refused by the CLI, not dropped silently on save.

Decisions to take first, each written into a new `doc/markdown.md`:

1. Where the source span lives: on the block, or in a side table the Markdown reader returns
   and the writer consults (as the ODF envelope does). The second keeps the block model
   format-neutral.
2. How an opaque block and an opaque inline run appear in the model, and what ODF writes for
   them when a Markdown document is saved as `.fodt`.
3. Whether "edited" is tracked per block by the editor or found by comparing the block with what
   its source would read as.

## To do

- [ ] `doc/markdown.md`: the flavour, the opaque constructs, the save rule, the three decisions.
- [ ] `doc/not-doing.md` §1: Markdown becomes a format grind writes in place, with its limits.
- [ ] Reader: GFM options on; source spans kept; HTML, front matter and reference definitions
      as opaque blocks and runs.
- [ ] Writer: untouched blocks as their bytes. A test that open → save of every Markdown file in
      the repository is byte-identical, and that editing one block changes only its lines.
- [ ] Opaque blocks and runs: shown as source, editable as text, written verbatim.
- [ ] `grind-open`: a `.md` opens as a Markdown document, not an import; Save writes it back.
- [ ] CLI: the text verbs (`set`, `insert`, `split`, …) work on a `.md` in place (R9);
      `doc/cli-parity-text.md`; a line in `examples/sample-text.sh`.
- [ ] Every window and the terminal: title, Save and Save As for a Markdown document;
      formatting Markdown cannot say is unavailable; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`, the user guide §4.7 (via `grind text`).

## Caveats

- Edited blocks are still re-spelled by the writer. It should follow the file's own habits where
  it can see them (the bullet character and emphasis marker the file uses most), but a fully
  style-preserving writer is out of scope.
- A block's source can span lazy continuation lines and indentation that depend on its parent
  (list items, block quotes); spans must be taken at the level that round-trips, which may be
  the whole list or quote rather than one item.
- The repository's own README is the author's: a test may read it, nothing writes it.
- Related: `issues/markdown-view.md` (no pages for Markdown), `issues/markdown-constructs.md`
  (quotes, rules, task lists), `issues/numbered-lists.md`.
