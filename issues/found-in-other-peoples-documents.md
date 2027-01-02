<!--
SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# What other people's documents broke

## Problem

About 1,400 documents and Markdown files from elsewhere went through grind on 2027-01-02. None
made it panic or hang, and these went wrong:

1. **No PDF** for four of the documents: `export-pdf` stops with `MissingCMYKProfile` and writes
   nothing. Suspected, not confirmed: a picture in CMYK, which PDF/A-2b wants a profile for.
2. **Markdown with a control character is refused**: `import-md` of a line with U+0001 in it says
   "not saved: the file would not read back as the document … this is a bug". XML cannot hold the
   character.
3. **Raw HTML over two lines gains a backslash** each time it is imported and exported: the line
   break inside `<!--⏎ignore -->` is written as a hard break.
4. **A nested list loses its level on export**: after a code block, the second bullet inside a
   numbered item is indented by two spaces, not three, and reads back at the top level.

   ````markdown
   1. a
      - b

        ```
        x
        ```
      - c
   ````
5. **A well-formed `.ods` is not read**: one whose `content.xml` uses a default namespace, from
   odftoolkit's test files, "is not a well-formed document". `xmllint` takes it.
6. **Slow**: 44 s to export the ODF 1.4 schema part (`.odt`) as PDF, 23 s to convert a 4.7 MB
   `.ods` of climate data; a release build, two at a time on a busy machine.
7. `grind text import-md --help` says an ordered list becomes a bulleted one. It stays numbered.

## Proposal

One fix, one test each, with a small document written for it. 3 and 4 lose what was written, so
they come first.

## To do

- [x] Raw HTML over two lines comes back as it was
- [x] A nested list keeps its level after a code block
- [ ] A control character in Markdown is left out or replaced, and the import goes through
- [ ] Find what `MissingCMYKProfile` is about, and export the PDF
- [ ] Read a `content.xml` with a default namespace
- [ ] Measure the two slow documents alone, and find where the time goes
- [ ] The help of `import-md`
