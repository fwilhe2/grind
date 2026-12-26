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

`grind-wasi` can stop a run that takes too long or too much memory (`--timeout`, `--memory`;
`doc/wasi.md`, "Limits"), which the samples are to use.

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

- [x] Measure what a run that hits `-W timeout` or `-W max-memory-size` prints and exits with, so
      it can be told from grind's own exit statuses, and which limits an ordinary import and PDF
      export need. Record it in `doc/wasi.md`.
- [x] `scripts/grind-wasi`: `--timeout` and `--memory`, with their help text and cases in
      `scripts/grind-wasi-test.py`. Add both to the option table in `doc/wasi.md`.
- [x] `examples/headless/batch.sh`.
- [x] `examples/headless/service.py`, with a limit on the size of an upload.
- [x] `examples/headless/pull-request.yml`. It runs Wasmtime itself rather than `grind-wasi`, whose limits
      no release has yet.
- [x] `.github/scripts/wasi-smoke.sh` runs `batch.sh` and `service.py` against the component
      just built. The inbox holds a damaged file and the limits stop at least one run; both must be
      reported and the other documents converted.
- [x] CI runs the steps of `pull-request.yml`: a workflow in `examples/` never starts by itself.
      `wasi-smoke.sh`, in the job that builds the component, takes the checking step out of the
      sample and runs it over a made-up pull request, so there is no second copy to keep equal.
- [ ] Measure the comparison with LibreOffice, and add it to `doc/headless.md`. It wants a computer that
      runs the oracle image.
- [x] `doc/headless.md`: the choice and the samples explained. Link to it from
      `doc/wasi.md` and `doc/github-action.md`, and add it to the table in `CLAUDE.md`.
- [x] User guide: a short pointer in sections 9.6 and 9.7 of `doc/user-guide.fodt` through
      `grind text`, then the table of contents and the Markdown export.
- [x] `CHANGELOG.md`, *Changes*: there are samples for processing documents from strangers.

## Caveats

- **The component is slower than the native binary** (`doc/wasi.md`: 2.5 s against 1.5 s for
  500,000 cells), and its first run compiles for several seconds. The guide says so and sends
  trusted documents to the native binary.
- **The sandbox protects the computer, not the reader of the result.** A converted document still
  says what its author wrote, so the workflow must not put its text into a shell command.
- **The time limit covers `grind`'s own code**, not the download and the first compilation, and not a
  wait for standard input. `service.py` needs a limit of its own around the process as well.
- **Someone moves `pull-request.yml`'s pinned versions by hand**: Dependabot does not read `examples/`.
- **Out of scope:** `grind serve` in the sandbox, which needs threads (`doc/wasi.md`); the registry
  (`issues/wasi-on-ghcr.md`), which this does not wait for; embedding the component through a
  language's Wasmtime library instead of a process.
- **Decided against:** repeating the native recipes with `grind-wasi`, where it is slower and needs
  more installed for no gain.
