<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Converting your own documents in CI or a container is a file to copy

## Problem

Somebody who wants the documents of a repository or a folder converted finds pieces, not a file to copy:

- **GitHub**: `doc/github-action.md` has recipes, each a few steps out of a workflow. The only whole
  workflow in `examples/headless/` is `pull-request.yml`, which checks documents from strangers.
- **GitLab**: one job in the user guide (9.6), which converts one file whose name is written into it.
- **Docker**: single `docker run` commands in the same section.
- **Shell**: `examples/headless/batch.sh` converts a folder, but in the WebAssembly sandbox. It needs Python
  and Wasmtime, and `doc/headless.md` itself sends your own documents to the native binary.

No test runs the recipes in the user guide or in `doc/github-action.md` as they are written.

## Proposal

Three samples in `examples/headless/` (MIT), for documents you trust, all doing the same: every `.odt`,
`.fodt` and `.docx` becomes a PDF, every `.ods`, `.fods` and `.xlsx` a PDF and a CSV file of its first sheet.

- **`convert.sh`**: a folder in, a folder out, with the `grind` on `PATH`, or with Docker or Podman and the
  published image when told so. One script rather than two, since only the command differs.
- **`github-convert.yml`**: on a push, the results as an artifact of the run, through the Action.
- **`gitlab-ci.yml`**: the same as a GitLab job in the `debian` image.

Decisions:

1. **The workflows call `convert.sh` or repeat its loop.** Recommended: repeat it in a few lines, so each
   sample is one file to copy.
2. **A document that loses something in the import.** Recommended: a warning, with `--strict` named in a
   comment. A document that cannot be read fails the job after the others are converted, as in `batch.sh`.
3. **Versions.** The samples pin a release, as `pull-request.yml` does. They export Office files directly
   (`issues/export-office-files-directly.md`), so the release has to be the first with that.

## To do

- [ ] Take the decisions.
- [ ] `convert.sh`, native and in a container. Names with spaces, a leading `-` and capitals in the
      extension work; two documents that differ only in their extension do not overwrite each other.
- [ ] `github-convert.yml` and `gitlab-ci.yml`.
- [ ] CI runs each one. The steps are taken out of the YAML and run, as `.github/scripts/wasi-smoke.sh` does
      with `pull-request.yml`: GitLab's in the `debian` image, beside `.github/scripts/cli-image-check.sh`.
- [ ] `doc/headless.md`: its first table names the sample for each row. `doc/github-action.md` links to
      the workflow and keeps the recipes it does not cover.
- [ ] The user guide, 9.6, via `grind text`: a pointer. `CHANGELOG.md`, *Changes*.

## Caveats

- **Pinned versions are moved by hand**: Dependabot does not read `examples/`.
- **GitLab itself is not tested**, only its script in its image. The YAML's own keys want one look on
  gitlab.com.
- **Documents from strangers** stay with `batch.sh`, `service.py` and `pull-request.yml`.
- **Out of scope:** Jenkins, CircleCI and others. A CI system that runs jobs in an image takes the GitLab
  job's script as it is.
