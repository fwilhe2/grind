<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The CLI images work in scripts, in other images and on any CI system

## Problem

`ghcr.io/fwilhe2/grind` (`Containerfile.distroless-cli`, built by `container.yml`'s `cli-image`
job) carries the command line for amd64 and arm64, and someone automating work with grind has
little chance of using it. Measured with the 0.6.3 image on amd64:

- **Running it is awkward.** The image has a `CMD` and no entrypoint, so
  `docker run ghcr.io/fwilhe2/grind info x.ods` fails with `executable file 'info' not found`.
  It has to be `docker run ghcr.io/fwilhe2/grind /grind info x.ods`.
- **Copying out of it works on some bases only.** `COPY --from=ghcr.io/fwilhe2/grind /grind …`
  gives a working grind on Debian stable and bookworm, Ubuntu 22.04 and Fedora, with nothing
  else to install. On Alpine it fails with `grind: not found`: the binary is linked against
  glibc.
- **A CI system cannot use it as a job's image.** GitLab CI's `image:`, GitHub's `container:` and
  their like start the job's script in a shell inside the image, and this one has none. On GitHub
  the action covers it (`doc/github-action.md`); everywhere else someone has to build and host an
  image of their own first.
- **Nobody is told.** `doc/user-guide.fodt` §7.5 covers `grind-web-static` and
  `grind-web-server` and not this image, and §9, *Automating work*, does not mention containers.

## Proposal

Two images from one binary: the small one for `docker run` and `COPY --from`, and one with a
shell for CI. Then say how to use them.

- **Decision: the static binary, in an empty image.** `release.yml` already ships a musl build
  with mimalloc that needs nothing from the system it runs on. The 0.6.3 one, in an image
  `FROM scratch`, creates a document and exports a PDF, works when copied into Alpine, Debian
  and Fedora, and makes the image 42 MB instead of 66 MB (uncompressed).
- **Decision: `ENTRYPOINT ["/grind"]` and `WORKDIR /work`**, so a folder is one mount away:

  ```sh
  docker run --rm -v "$PWD":/work ghcr.io/fwilhe2/grind text export-pdf report.fodt report.pdf
  ```

  This breaks a command that spells out `/grind` today; the changelog says so.
- **Decision: the binary stays at `/grind`**, so a `COPY --from` written today keeps working:

  ```dockerfile
  FROM debian:stable-slim
  COPY --from=ghcr.io/fwilhe2/grind:latest /grind /usr/local/bin/grind
  ```

- **Decision: a second tag, `debian`, for CI.** Debian stable slim with `grind`, `git` (for
  `grind diff` against an earlier commit) and `jq` (for `--format json`), and no entrypoint, so a
  CI system can start its shell. Anything else is an `apt-get install` away. A job is then:

  ```yaml
  pdf:
    image: ghcr.io/fwilhe2/grind:debian
    script:
      - grind text export-pdf report.fodt report.pdf
    artifacts:
      paths: [report.pdf]
  ```

- **Decision: its tags follow the small image's**: `debian` is the newest release,
  `<version>-debian` a release, `dev-debian` the newest build of main.
- **Decision: it is rebuilt between releases**, on a schedule, from the newest release's binary
  and a fresh Debian, so it does not go stale while grind stands still. Nothing is compiled.

## To do

- [ ] The container file builds `grind-cli` for the musl target of the architecture it runs on,
      with `musl-tools` as `release.yml` does, and ends in `FROM scratch` with the entrypoint and
      working directory above. It is not distroless any more: rename it, with its mentions in
      `container.yml`, `core/tests/third_party.rs` and `doc/suite.md`, and say in `REUSE.toml` or
      its header what still comes from the distroless example.
- [ ] `container.yml`: the *What grind says it is* step drops `/grind` from its command.
- [ ] `container.yml` runs both recipes with the image just built, before it is pushed: a
      document written and exported to PDF through a mounted folder, and the binary copied into
      Debian, Fedora and Alpine and run there.
- [ ] The `debian` image: the binary of the small image copied onto Debian stable slim, for both
      architectures, with the tags above, its size measured and a release's attested as the other
      images are.
- [ ] `container.yml` runs a script in the `debian` image the way CI systems do, before it is
      pushed: `sh -c` and `bash -c` with the checkout mounted as the working directory, writing a
      PDF, reading `grind --format json` with `jq`, and comparing two commits with `git` and
      `grind diff`.
- [ ] The scheduled rebuild of the `debian` image, through the same checks.
- [ ] One real GitLab CI job run with the published image, and what it showed written down here:
      no CI system other than GitHub's has been tried.
- [ ] The user guide, §9 *Automating work*: running the image on a folder, copying grind into
      another image, a GitLab CI job, and pinning a version rather than `latest` or `debian`.
      Edit `doc/user-guide.fodt` with `grind text`, bring its contents up to date, then export the
      Markdown.
- [ ] `CHANGELOG.md`: the entrypoint under *Breaking changes*; the image for CI, running on Alpine
      and the smaller image under *Changes*.

## Caveats

- **File ownership.** The small image runs as root, so with Docker on Linux the files it writes
  into a mounted folder belong to root. The guide's recipe needs `--user "$(id -u):$(id -g)"` there;
  with rootless Podman they belong to the person running it. SELinux hosts need `:z` on the
  mount.
- **Git and a checkout owned by somebody else.** git refuses a repository whose owner is not the
  user running it, which is common when a CI system mounts the checkout. The test above has to
  cover it, and `safe.directory` set in the image, as `deploy/Dockerfile` does, is the way out.
- **Decided against: a Fedora image.** It would be another image per architecture to build, test
  and rebuild, and covers no CI system the Debian one does not.
- **Decided against: kaetzli as the CI image.** grind runs on it unchanged, but it has no package
  manager, `git` or `jq`, and no stable versions. An example of grind on kaetzli belongs in
  kaetzli's `examples/`.
