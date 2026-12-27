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
warning, with `--strict` named in a comment. They take the latest release instead of pinning one, because
0.10.0 does not export Excel and Word files.

## To do

- [ ] After the next release: the samples convert an Excel and a Word file with it. Then take *Those files
      need a grind newer than 0.10.0* out of the three, and decide whether they pin that release.
- [ ] `container.yml` passes with the new steps of `.github/scripts/cli-image-check.sh`. Both steps' commands
      were run by hand, in images made for that; the script itself was not run to its end, because its
      older steps do not work with a rootless Docker.
- [ ] `github-convert.yml` seen working once in a repository on GitHub, with its artifact.
- [ ] `gitlab-ci.yml` seen working once on gitlab.com, with its artifacts.
- [ ] `convert.sh` run once with Podman, and with a Docker that runs as root.

## Caveats

- **Versions are moved by hand** once they are pinned: Dependabot does not read `examples/`.
- **Documents from strangers** stay with `batch.sh`, `service.py` and `pull-request.yml`.
- **Out of scope:** Jenkins, CircleCI and others. A CI system that runs jobs in an image takes the GitLab
  job's script as it is.
