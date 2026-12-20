<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# A document takes its look from a template, and the text is written apart from it

## Problem

A paper, a thesis or a report is written once and set many times: a draft look, the journal's,
the department's. LaTeX does this with a document class, Typst with show rules, Word with a
template's styles. In grind the writing half is there and the look half is not:

- A paragraph carries a named style's *name* and never its properties (`doc/text-core.md`), and
  the writer emits no `office:styles` (`doc/odt-format.md` §5b). So a document grind creates
  names `Heading 1` or `Caption` without saying what they look like, and LibreOffice drops a name
  that is declared nowhere (the table in §5b, last row). `grind lint` reports each one as
  `undeclared-style`.
- `doc/not-doing.md` §2 gates "Style *definitions* — writing `office:styles` back" on
  `style:parent-style-name`, which `grind_text::paragraph` now follows for showing.
- Heading numbering (`text:outline-style`, rng:17530) is read and drawn
  (`text/src/numbering.rs`, `Document::outline_style`) but never written, so `1`, `1.1`, `1.1.1`
  cannot be turned on in a document that lacks it.
- A template (`.ott`, media type `application/vnd.oasis.opendocument.text-template`) is not a kind
  `grind_core::kind` knows.

## Proposal

**Swap the look wholesale; never edit it property by property.** `grind text restyle <doc>
--template <file>` replaces the document's `office:styles`, `office:master-styles`, the page
layouts they name, `office:font-face-decls` and `text:outline-style` with the template's, carried
as the template's own bytes (`grind_core::odf::envelope`). The body is not touched: every
paragraph keeps its style name, and a name the template does not declare is reported, not
invented. A style editor stays out; whoever wants a different look edits the template in
LibreOffice or in grind.

Decisions:

1. **What a template is.** Any text document, `.ott`, `.odt` or `.fodt`, read for its styles
   alone. `.ott`/`.fott` become a kind the sniffer knows, opened as a text document.
2. **What is swapped.** The list above. Automatic styles stay the document's, since they are its
   direct formatting; one whose parent the template lacks is reported.
3. **Rule 7, saving never worse.** A restyle replaces on purpose, so it is not a loss; it is one
   undo step in a window and a `--session` step on the CLI. What it drops (a style only the old
   set declared and the body still uses) is listed before the save, the way `Error::WouldLose`
   names things.
4. **New documents.** `grind text new --template <file>` and `grind init`'s seeds start from one,
   so a new document declares the styles it names. A small bundled default (headings 1–6 numbered
   or not, `Caption`, `Quotations`, `Text body`, A4) is the one `new` uses without `--template`,
   which ends `undeclared-style` for documents grind creates.
5. **Markdown and the projection.** A `.md` has no styles to swap; `export-pdf --template`
   sets a Markdown or projected document in a template's look without writing it back.

## To do

- [ ] Measure what LibreOffice does with a document whose `office:styles` and master pages are
      replaced (Format ▸ Styles ▸ Load Styles from Template… is the oracle), and which parts
      it carries along: cite it in `doc/odt-format.md`; unmeasured is `UNVERIFIED`.
- [ ] Decide the swapped set and the report for names the template lacks; move the row in
      `doc/not-doing.md` §2 and update `doc/text-core.md`.
- [ ] `grind_core::kind`: the template media types, sniffed by bytes as ever.
- [ ] The swap in `grind-text` over `envelope`, both forms (`.odt`, `.fodt`), one action with
      its inverse; loop C keeps the styles; `text/tests/never_worse.rs` holds the body
      byte for byte.
- [ ] Writing `text:outline-style`, so numbered headings come with a template.
- [ ] The bundled default template, R2-valid, used by `grind text new`; `undeclared-style` no
      longer fires on a new document.
- [ ] CLI: `grind text restyle`, `new --template`, `export-pdf --template`;
      `doc/cli-parity-text.md`, a line in `examples/sample-text.sh`.
- [ ] Every window and the terminal: an *Apply Template…* command; `doc/feature-matrix.md`.
- [ ] `CHANGELOG.md`, the user guide (via `grind text`).

## Caveats

- Not a style editor, and not a way to define one style by hand: that is the larger gate in
  `doc/not-doing.md` §2, and a template edited elsewhere covers it.
- Numbered captions and cross-references are their own issue (`text-captions-cross-references.md`).
- Equations were weighed for this pass and left out: ODF holds them as embedded MathML objects,
  which need their own layout engine.
- Bibliography stays in `doc/not-doing.md` §1.
