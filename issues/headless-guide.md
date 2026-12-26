<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# One guide shows how to run grind unattended, with samples that CI runs

## Problem

grind can process documents in a CI job or a service without a display, but what says so is in
three places, and none of them helps a reader choose:

- `doc/github-action.md` has recipes for the native binary: PDFs, tests, lint, diff, Office
  import, Markdown, CSV and JSON.
- The user guide, section 9.6, covers the container images and a GitLab job.
- `doc/wasi.md` and section 9.7 say the sandboxed component is for documents you do not trust, or
  a service over files other people upload, and then show single commands on one folder.

The case the component exists for has no sample: many documents from strangers, each kept from the
others, with a bad one reported and the rest still processed.

There is also a gap. Wasmtime can stop a run that takes too long or too much memory
(`-W timeout=`, `-W max-memory-size=`), but `scripts/grind-wasi` has no option for either, so a
document that makes grind loop would hang the job that opened it.

## Proposal

A guide, `doc/headless.md`, with samples in `examples/headless/` (MIT, as all of `examples/`).

The guide starts with the choice and links to the recipes that exist rather than repeating them:

| Your documents | Use |
|---|---|
| Your own, on GitHub | the Action (`doc/github-action.md`) |
| Your own, on a CI system that runs jobs in an image | the `debian` container image |
| Your own, anywhere else | the native binary |
| From strangers: uploads, attachments, pull requests from forks | the WASI component |

The samples are for the last row:

- **`batch.sh`**: an inbox of `.docx`, `.xlsx` and ODF files becomes PDF, CSV and JSON. Each
  document is copied into a folder of its own and processed in a sandbox that sees only that
  folder. A file that fails or runs out of time is listed at the end with its exit status, and
  the others are still converted.
- **`pull-request.yml`**: a GitHub Actions workflow that checks the documents in a pull request,
  one from a fork included. It has read-only permissions and no secrets, and pins Wasmtime by
  checksum and grind by release.
- **`service.py`**: a small HTTP program that converts each upload in its own sandbox.

Decisions:

- **`grind-wasi` gains `--timeout` and `--memory`**, which it passes to Wasmtime. The samples then
  use the command people are told to use. Neither has a default: without them a run behaves as it
  does today.
- **The service is Python's standard library and a `wasmtime` process per upload.** It adds no
  dependency, and `grind-wasi` needs Python already. It listens on 127.0.0.1 and says in its header
  that it is a sample, not a server to put on the internet.
- **LibreOffice is compared by measurement only.** `soffice --headless --convert-to` exists and
  works (loop C uses it), so the guide does not say otherwise. It gives install size, start-up
  time, the time to convert the same documents, and what each process can reach, against the image
  pinned in `ci/libreoffice-image`, with the date and the commands. Numbers that favour
  LibreOffice are given too.

## To do

- [ ] Measure what a run that hits `-W timeout` or `-W max-memory-size` prints and exits with, so
      it can be told from grind's own exit statuses, and which limits an ordinary import and PDF
      export need. Record it in `doc/wasi.md`.
- [ ] `scripts/grind-wasi`: `--timeout` and `--memory`, with their help text and cases in
      `scripts/grind-wasi-test.py`. Add both to the option table in `doc/wasi.md`.
- [ ] `examples/headless/batch.sh`.
- [ ] `examples/headless/service.py`, with a limit on the size of an upload.
- [ ] `examples/headless/pull-request.yml`.
- [ ] `.github/scripts/wasi-smoke.sh` runs `batch.sh` and `service.py` against the component just
      built. The inbox holds a damaged file and the limits stop at least one run; both must be
      reported and the other documents converted.
- [ ] CI runs the steps of `pull-request.yml`: a workflow in `examples/` never starts by itself.
      Decide whether a job repeats them or a test holds the two files equal.
- [ ] Measure the comparison with LibreOffice.
- [ ] `doc/headless.md`: the choice, the samples explained, the comparison. Link to it from
      `doc/wasi.md` and `doc/github-action.md`, and add it to the table in `CLAUDE.md`.
- [ ] User guide: a short pointer in sections 9.6 and 9.7 of `doc/user-guide.fodt` through
      `grind text`, then the table of contents and the Markdown export.
- [ ] `CHANGELOG.md`, *Changes*: `grind-wasi` can limit the time and memory of a run, and there
      are samples for processing documents from strangers.

## Caveats

- **The component is slower than the native binary** (`doc/wasi.md`: 2.5 s against 1.5 s for
  500,000 cells), and its first run compiles for several seconds. The guide says so and sends
  trusted documents to the native binary.
- **The sandbox protects the computer, not the reader of the result.** A converted document still
  says what its author wrote, so the workflow must not put its text into a shell command.
- **The time limit covers the WebAssembly code**, by Wasmtime's own description. Whether it also
  covers the download and the first compilation is part of the first measurement.
- **Needs a release for the wrapper's new options.** `pull-request.yml` pins one, so it can only
  name a release made after they land.
- **Out of scope:** `grind serve` in the sandbox, which needs threads (`doc/wasi.md`); the registry
  (`issues/wasi-on-ghcr.md`), which this does not wait for; embedding the component through a
  language's Wasmtime library instead of a process.
- **Decided against:** repeating the native recipes with `grind-wasi`, where it is slower and needs
  more installed for no gain.
