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

- [x] Take decisions 2 and 3: `--strict` is on all four, `info` and `chart-export` stay ODF only.
- [x] CLI: one function that opens a file for reading only, ODF or Office, used by these four commands.
      Every command that saves keeps refusing an Office file.
- [x] Tests in `cli/tests/cli.rs`: each command gives the same bytes from the Office file as from the ODF
      file `import` makes of it; a lossy file warns on standard error; a damaged one exits with 3.
- [x] `cli/tests/data/commands.txt` and `po/de.po`, if `--strict` or a new sentence is added.
- [x] Measure the large workbook again: 0.71 s and 69 MiB, against 1.81 s and 232 MiB in two steps and
      LibreOffice's 1.07 s, on the same day in the same container.
- [x] `doc/headless.md`: the new figures, one command on each side, which leaves the table above nothing to
      add. Its commands are one line each.
- [x] `examples/headless/` uses the one command where it only exports; `batch.sh` also asks `info`, and
      `pull-request.yml` runs `lint`, so those keep their import. A line in `examples/sample-sheet.sh` and
      `sample-text.sh`.
- [x] `CHANGELOG.md`, *Changes*; the user guide's section on importing, via `grind text`.
- [ ] The component's column in `doc/headless.md`, with one command. It wants a build of the component, which
      runs out of memory on a computer with 4 GB: take the one CI makes (`artifacts.yml`, `wasi`).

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
