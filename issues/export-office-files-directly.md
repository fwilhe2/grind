<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# An Excel or Word file is exported by one command

## Problem

`grind sheet export-csv book.xlsx` answers "not an OpenDocument file". A script has to import the
workbook into an ODF file first and export that (`examples/headless/batch.sh`, `service.py`, the user
guide). It is two commands and a file nobody wanted, and it is why `grind` loses to LibreOffice on a
large workbook in `doc/headless.md`, "Compared with LibreOffice".

Measured on 2026-12-27 with a release build, over `xlsx/tests/data/corpus/scale/large-sheet.xlsx`
(500,000 cells), against LibreOffice 26.8.3:

| Step | `grind` | LibreOffice |
|---|---|---|
| `.xlsx` to `.fods` | 0.97 s | 5.9 s |
| `.fods` to CSV | 0.83 s | 2.4 s |
| `.xlsx` to CSV | 1.8 s, as the two steps above | 1.04 s |

So neither reading the workbook nor writing the CSV is slow. Of the second step, about 0.65 s is reading
51 MB of XML that the first had just written (`grind info` on the same file takes that long).

Word is not a different case, only a smaller one. A letter's lead over LibreOffice is mostly LibreOffice
starting: twenty letters in one process cost it about 30 ms for each one after the first, and `grind` 24 ms.

## Proposal

The commands that export and write no document take an `.xlsx` or a `.docx` as they take ODF:
`grind sheet export-csv` and `export-pdf`, `grind text export-pdf` and `export-md`. The file is imported
in memory.

- **A workbook skips the ODF.** `grind_xlsx::import_bytes` returns a `Document`, and
  `App::open_document` (`sheet/src/lib.rs`) holds one. That the document is the same as one written and
  read back is what loop A′ asserts.
- **A Word document does not.** `grind_docx::convert` makes flat ODF for `grind-text` to read. It gains
  the single command, and little time.

Decisions:

1. **What was lost is said.** The import's findings go to standard error as one sentence
   (`Report::warning`), so `export-csv` to standard output stays a CSV. `--format json` carries them as
   `import` does.
2. **`--strict` on these commands**, as on `import`: something lost means nothing written, and the same
   exit status. Recommended, since a script that drops the import step would otherwise lose the check.
3. **`chart-export` and `info`.** Recommended: leave both out until someone asks.

## To do

- [ ] Take decisions 2 and 3.
- [ ] CLI: one function that opens a file for reading only, ODF or Office, used by these four commands.
      Every command that saves keeps refusing an Office file.
- [ ] Tests in `cli/tests/cli.rs`: each command gives the same bytes from the Office file as from the ODF
      file `import` makes of it; a lossy file warns on standard error; a damaged one exits with 3.
- [ ] `cli/tests/data/commands.txt` and `po/de.po`, if `--strict` or a new sentence is added.
- [ ] Measure the large workbook again. About 0.7 s is expected and not measured: half of the import,
      which `doc/craft-corpus.md` found to be reading, and the CSV itself.
- [ ] `doc/headless.md`: the new figures, and the table above, so that it compares the same step on both
      sides. Its commands become one line each.
- [ ] `examples/headless/` uses the one command where it only exports; `batch.sh` also asks `info`, and
      `pull-request.yml` runs `lint`, so those keep their import. A line in `examples/sample-sheet.sh` and
      `sample-text.sh`.
- [ ] `CHANGELOG.md`, *Changes*; the user guide's section on importing, via `grind text`.

## Caveats

- **An Office file is still never written.** These commands read it and write something else.
- **The PDF's title** comes from the file's name when the document has none, so it may differ between the
  two ways. The test names its files alike.
- **Out of scope: the windows.** They open a workbook through ODF bytes as well (`grind_xlsx::open`), at
  about 1.5 s for half a million cells by its own comment. Saving relies on the bytes a document was read
  from, so leaving them out needs a design of its own.
- **Out of scope: making the import itself faster.** Nothing here was profiled. The two known
  shortcuts, an allocation per attribute in `core/src/odf/context.rs` and `ooxml/src/xml.rs`, wait for a
  profile that blames them.
