<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# What was built on 2026-12-27 has been seen working

## Problem

Three changes are on main with something left that no test here can do: it needs the repository
owner's account, a real Windows machine, or a person who works in German.

- **The WASI component on ghcr.io** (`issues/wasi-on-ghcr.md`). `.github/scripts/wasi-push.sh` was run
  only against a registry on 127.0.0.1. The `wasi-registry` jobs in `artifacts.yml` and
  `release.yml` are new, and `release.yml` grants `artifacts.yml` more permissions than before.
- **Opening a large file on Windows** (`issues/open-off-the-ui-thread.md`). The worker
  (`ui_win32/src/opening.rs`) is tested on Linux and the window's half is only type-checked: nobody
  has seen the dialog.
- **The German interface** (`issues/interface-language.md`). `po/de.po` has not been read through by
  anyone who works in German.

## Proposal

One list to work through. Each step names what to look for. The issues above stay the home of their
features: a step done here ticks its box there in the same commit.

## To do

- [x] Push main (`6d95a989`).
- [x] That push's `artifacts` run is green, `wasi-registry` included: it pushes `grind-wasi:dev`, pulls it
      back, compares it and attests it.
- [x] Make the package public, once that job has pushed it: GitHub, the `grind-wasi` package, Package
      settings, Change visibility. Check there that it is linked to the repository. Then, logged out of
      ghcr.io, `wkg oci pull ghcr.io/fwilhe2/grind-wasi:dev -o grind.wasm` works, and so does
      `gh attestation verify oci://ghcr.io/fwilhe2/grind-wasi:dev -R fwilhe2/grind`.
- [x] Actions → Release with `dry_run`: it is green to the end (run 52089169923, on `bfa8ab72`). This
      checks the changed permissions. It skips the release's own `wasi-registry` job.
- [ ] At the next real release: `grind-wasi:<version>` and `:latest` exist and are one digest.
- [ ] On Windows, with File ▸ Open rather than a file named on the command line:
      - a small file opens as before, with no dialog flashing up;
      - a large one (a workbook of a million cells, a long `.docx`) shows the dialog after a moment, and
        the window under it still redraws and is not marked "Not responding";
      - Cancel leaves the document that was open, and opening another file afterwards works.
- [ ] Someone who works in German reads `po/de.po` through, best with the windows open beside it
      (`grind settings set language de`, then start them again).

## Caveats

- **A step that fails is a bug of its feature**: note it in that feature's issue, not here.
- **The dry run cannot show the release's push to ghcr.io.** `publish` waits for that job, so if it
  fails, the release stays a draft; `doc/releasing.md` says how to go on.
- **Out of scope**: the Mac and the browser, which still open files on their UI thread
  (`issues/open-off-the-ui-thread.md`), and driving the Windows window in CI
  (`issues/windows-window-tested-in-ci.md`), which would replace part of the look by hand.
