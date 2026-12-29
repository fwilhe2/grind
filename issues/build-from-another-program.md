<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Another program can use `grind build` without temporary files

## Problem

A program in any language can make a spreadsheet by running `grind build`, but only through files: it writes its
data as JSON into a folder, names that folder with `--data`, and reads the result back from disk.

- The script cannot come from standard input: `grind build -` looks for a file called `-`.
- The data cannot either. Other commands read `-` from standard input (`sheet paste`, `sheet import-csv`).
- `--out -` writes a file named `-` into the current folder and reports success.
- A data file may be 8 MiB at most (`MAX_BYTES`, `build/src/data.rs`). 50,000 rows with an object for each
  of five numbers came to 11 MB.

## Proposal

The script stays a file, since it is written once. The data comes in and the document goes out through pipes:

```sh
my-program | grind build report.rhai --data - --out - --as ods > report.ods
```

Decisions:

- To decide: how a script names what came in. `json("-")` is the spelling the command line has already.
- To decide: whether the folder of the script can still be read beside it. It should, so `--data -` may be the
  wrong flag, and an option of its own the right one.
- **`--out -` needs `--as`**, because no extension says the format. The report goes to standard error then.
- To decide: a larger `MAX_BYTES`. It bounds what a strange script can make grind read, so a new value comes
  with a measurement of the memory it takes.

## To do

- [ ] The three decisions.
- [ ] `--out -` is refused with what to write instead, until it works.
- [ ] Data from standard input, held to the same bounds as a file.
- [ ] The document to standard output, and a series refused there.
- [ ] `doc/generator-spec.md` §3.5, `doc/headless.md` with an example, `grind build --help`, `CHANGELOG.md`.
- [ ] Tests in `cli/tests/cli.rs`, and the same through the WASI component (`.github/scripts/wasi-smoke.sh`).

## Caveats

- **No library for Node or any other language**: one command serves them all, and nobody has asked for more.
- **A script still builds the same document from the same data** (`doc/generator-spec.md` §2.5). What came
  through a pipe is not kept, so repeating a build is up to the program that sent it.
