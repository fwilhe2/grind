<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Running grind unattended

`grind` needs no display, no office program and no configuration, so it runs in a CI job, a cron
job or a service as it does in a terminal. What to install depends on whose documents they are:

| Your documents | Use |
|---|---|
| Your own, on GitHub | the Action ([`github-action.md`](github-action.md), with recipes) |
| Your own, on a CI system that runs jobs in an image | the `debian` container image (user guide, 9.6) |
| Your own, anywhere else | the native binary |
| From strangers: uploads, attachments, pull requests from forks | the WASI component ([`wasi.md`](wasi.md)) |

The native binary is the fastest and does everything. The component is slower and its first run
compiles for several seconds, so it is worth it only for documents you do not trust.

## What a script can rely on

- **Exit statuses**: `grind --help` lists them. 0 is success, and a file that cannot be read is not
  the same as a command that is wrong.
- **`--format json`** before the command makes its answer one to parse. Messages for people can change
  with a release and with the language; `GRIND_LANGUAGE=en` keeps them in English.
- **Settings from the environment**: every setting has a variable ([`settings.md`](settings.md)), so a
  job needs no settings file. `GRIND_LOCALE` decides how a document without a language of its own
  writes numbers.
- **A document is written whole or not at all**, so a job that is stopped leaves the old file as it was.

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
`pull-request.yml` pins the versions of Wasmtime and `grind` it downloads, and moving them is up to you,
because Dependabot does not read them there.

**The sandbox protects the computer, not whoever reads the result.** A converted document still says
what a stranger wrote. Do not put its text into a shell command, and show it to people the way you
would show the original.

CI runs all three against each build of the component, with a damaged document and one that needs more
memory than it may have (`.github/scripts/wasi-smoke.sh`).
