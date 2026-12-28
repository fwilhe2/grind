<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Running grind unattended

`grind` needs no display, no office program and no configuration, so it runs in a CI job, a cron
job or a service as it does in a terminal. What to install depends on whose documents they are:

| Your documents | Use |
|---|---|
| Your own, on GitHub | the Action ([`github-action.md`](github-action.md), with recipes): [`github-convert.yml`](../examples/headless/github-convert.yml) |
| Your own, on a CI system that runs jobs in an image | the `debian` container image (user guide, 9.6): [`gitlab-ci.yml`](../examples/headless/gitlab-ci.yml) |
| Your own, anywhere else | the native binary, or the container image: [`convert.sh`](../examples/headless/convert.sh) |
| From strangers: uploads, attachments, pull requests from forks | the WASI component ([`wasi.md`](wasi.md)) |

The native binary is the fastest and does everything. The component is slower and its first run
compiles for several seconds, so it is worth it only for documents you do not trust.

## What a script can rely on

- **Exit statuses**: `grind --help` lists them. 0 is success, and a file that cannot be read is not
  the same as a command that is wrong.
- **An Excel or Word file is exported as it is**: `grind sheet export-csv book.xlsx`,
  `grind text export-pdf letter.docx letter.pdf`. What did not come across is a warning on standard error,
  and with `--strict` exit status 4 and no output.
- **`--format json`** before the command makes its answer one to parse. Messages for people can change
  with a release and with the language; `GRIND_LANGUAGE=en` keeps them in English.
- **Settings from the environment**: every setting has a variable ([`settings.md`](settings.md)), so a
  job needs no settings file. `GRIND_LOCALE` decides how a document without a language of its own
  writes numbers.
- **A document is written whole or not at all**, so a job that is stopped leaves the old file as it was.

## Your own documents

Three samples in [`examples/headless/`](../examples/headless/) do the same work in three places. Every text
document becomes a PDF, every spreadsheet a PDF and a CSV file of its first sheet, and `letters/may.docx`
becomes `letters/may.docx.pdf` in a folder of results. A document that cannot be converted is a failure
at the end, after the others are converted.

| Sample | Where |
|---|---|
| [`convert.sh`](../examples/headless/convert.sh) | a folder on any computer, with the `grind` on `PATH`, or with Docker or Podman and nothing to install |
| [`github-convert.yml`](../examples/headless/github-convert.yml) | a GitHub repository, on every push; the results are the run's artifact |
| [`gitlab-ci.yml`](../examples/headless/gitlab-ci.yml) | the same on GitLab. Another CI system that runs jobs in an image can take its script as it is |

```sh
examples/headless/convert.sh documents results
CONTAINER=docker examples/headless/convert.sh documents results
```

They are MIT-licensed, to be copied and changed. They take the latest release, and say where to name
one instead. CI runs all three with each change (`cli/tests/conversion_samples.rs`), and the
script and the GitLab job in the container images too (`.github/scripts/cli-image-check.sh`). GitLab itself
is not part of that.

## Documents from strangers

A damaged or hostile document can try to crash the program that reads it, take all the time or memory
there is, or use a fault in it to reach other files. The samples in
[`examples/headless/`](../examples/headless/) answer each of these the same way:

- **One document, one sandbox.** Documents in one granted folder are not protected from each other, so
  each is copied into a folder of its own, and `grind` is given that folder and nothing else.
- **A name of our own.** The file is called `in.docx` whatever it was called: a name can look like an
  option or a path.
- **A limit on time and memory**, with `--timeout` and `--memory`. A run that hits one exits with 134.
- **No link is followed**, neither in what comes in nor in what the sandbox leaves behind.
- **One that fails is reported**, and the others are still converted.

| Sample | What it does |
|---|---|
| [`batch.sh`](../examples/headless/batch.sh) | a folder of documents becomes PDF, CSV and JSON files; what failed is listed at the end, with exit status 1 |
| [`service.py`](../examples/headless/service.py) | a small HTTP program that answers an uploaded document with its PDF |
| [`pull-request.yml`](../examples/headless/pull-request.yml) | a GitHub workflow that checks the documents a pull request changes, one from a fork included, with read-only permissions and no secrets |

```sh
examples/headless/batch.sh inbox results

examples/headless/service.py 8000 &
curl --data-binary @letter.docx -o letter.pdf http://127.0.0.1:8000/letter.docx
```

The samples are MIT-licensed and meant to be copied and changed. The first two need `grind-wasi`
and Wasmtime on `PATH`. `service.py` uses Python's standard library alone, and answers its own
computer only: to offer it to others, put it behind a server that knows who they are.
[`serverless.md`](serverless.md) does that on Knative, Cloud Run, Lambda and Azure, with files to copy.
`pull-request.yml` pins the versions of Wasmtime and `grind` it downloads, and moving them is up to you,
because Dependabot does not read them there.

**The sandbox protects the computer, not whoever reads the result.** A converted document still says
what a stranger wrote. Do not put its text into a shell command, and show it to people the way you
would show the original.

CI runs all three against each build of the component, with a damaged document and one that needs more
memory than it may have (`.github/scripts/wasi-smoke.sh`).

## Compared with LibreOffice

`soffice --headless --convert-to pdf letter.docx` does this work too, and reads many more formats than
`grind`. If you have it installed and trust the documents, it may be all you need. Measured on
2026-12-27, `grind` 0.10.1-dev and Wasmtime 51.0.1 against LibreOffice 26.8.3 from the image pinned in
`ci/libreoffice-image`:

| | `grind` | `grind`, WASI component | LibreOffice |
|---|---|---|---|
| Installed | 43 MiB, one file | 42 MiB, and Wasmtime's 66 | 423 MiB, 157 Debian packages |
| Starting, and doing nothing | 2 ms | 7 ms | 93 ms |
| A letter, `.docx` to PDF | 0.01 s, 17 MiB | 0.05 s, 43 MiB | 0.29 s, 190 MiB |
| 20 letters | 0.23 s | 0.75 s | 0.87 s, in one process |
| A guide of 46 pages, `.docx` to PDF | 0.17 s, 55 MiB | 0.70 s, 75 MiB | 1.5 s, 253 MiB |
| A workbook of 500,000 cells, `.xlsx` to CSV | 0.71 s, 69 MiB | 5.1 s, 252 MiB | 1.1 s, 210 MiB |

- **The component's times are of two commands**, an import into an ODF file and an export of that, which is
  what it took before `grind` exported an Office file directly. They are to be measured again.
- **Much of LibreOffice's time for a letter is starting.** Each of the 20 after the first takes it about
  30 ms. A service that keeps it running does not pay for the start every time.
- **A new container is a new profile**: LibreOffice's first run makes one, and the letter then takes
  0.47 s. The component has to be compiled once, which took 7 s and is not in the table.
- **What each can reach.** LibreOffice and the native `grind` run with your rights: every file you can
  read, and the network. Neither used them for a linked picture: given an `.fodt` whose picture is
  a file elsewhere or an address on a web server, both left it out and asked the server for nothing.
  That is how the programs behave, not something that stops them if a document finds a fault in them. The
  component is stopped: it has the folder it was given and no network.

Each time is the median of three to seven runs, one after another in one container, on four cores of an
i7-1165G7 with 4 GB of memory; the memory is the largest process's peak. LibreOffice's size is that of
`libreoffice-writer-nogui` and `libreoffice-calc-nogui` with what they depend on, beyond Debian's base
system; its times are those of the image's ordinary packages. The letter is `docx/tests/data/sample.docx`, the workbook
`xlsx/tests/data/corpus/scale/large-sheet.xlsx`, and the guide `doc/user-guide.fodt`, which LibreOffice
saved as `.docx`. The commands:

```sh
soffice --headless --convert-to pdf --outdir out letter.docx      # and guide.docx, or all 20 letters at once
soffice --headless --convert-to csv --outdir out large-sheet.xlsx

grind text export-pdf letter.docx letter.pdf
grind sheet export-csv large-sheet.xlsx --out large.csv

wasmtime compile -o grind.cwasm grind.wasm
wasmtime run --allow-precompiled --dir . grind.cwasm text import letter.docx letter.fodt
wasmtime run --allow-precompiled --dir . grind.cwasm text export-pdf letter.fodt letter.pdf
```
