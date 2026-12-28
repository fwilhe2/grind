<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Converting your own documents in CI or a container is a file to copy

## Problem

`examples/headless/` has the three samples: `convert.sh`, `github-convert.yml` and `gitlab-ci.yml`
(`doc/headless.md`, *Your own documents*). `cli/tests/conversion_samples.rs` runs all three with the `grind`
of the checkout. What only a release, a CI run or an account can show is open.

## Proposal

Each workflow repeats the loop of `convert.sh`, so a sample is one file to copy. What an import loses is a
warning, with `--strict` named in a comment.

Decided: they take the latest release instead of pinning one, so a copied file keeps up without anyone moving a
version. Whoever wants a fixed one writes it where the file names the image or the release.

## To do

- [x] `convert.sh` converts an Excel and a Word file with 0.11.0, from its archive and its image.
- [x] `container.yml` passes with the new steps of `.github/scripts/cli-image-check.sh`.
- [ ] `github-convert.yml` seen working once in a repository on GitHub, with its artifact.
- [ ] `gitlab-ci.yml` seen working once on gitlab.com, with its artifacts.
- [x] `convert.sh` run once with Podman, and with a Docker that runs as root (`container.yml`).

## Caveats

- **Documents from strangers** stay with `batch.sh`, `service.py` and `pull-request.yml`.
- **Out of scope:** Jenkins, CircleCI and others. A CI system that runs jobs in an image takes the GitLab
  job's script as it is.
