<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The CLI image is easy to use in scripts and in other images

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
- **Nobody is told.** `doc/user-guide.fodt` §7.5 covers `grind-web-static` and
  `grind-web-server` and not this image, and §9, *Automating work*, does not mention containers.

## Proposal

Make the one image good at both uses, and say how.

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
- [ ] The user guide, §9 *Automating work*: running the image on a folder, copying grind into
      another image, and pinning a version rather than `latest`. Edit `doc/user-guide.fodt` with
      `grind text`, bring its contents up to date, then export the Markdown.
- [ ] `CHANGELOG.md`: the entrypoint under *Breaking changes*; running on Alpine and the smaller
      image under *Changes*.

## Caveats

- **File ownership.** The image runs as root, so with Docker on Linux the files it writes into a
  mounted folder belong to root. The guide's recipe needs `--user "$(id -u):$(id -g)"` there;
  with rootless Podman they belong to the person running it. SELinux hosts need `:z` on the
  mount.
- **No shell in the image.** A CI system that starts its steps in the image named by `image:`,
  such as GitLab CI, needs a base of its own with grind copied in. On GitHub the action does this
  (`doc/github-action.md`).
- **Decided against: ready-made Debian and Fedora images.** Each is another image per
  architecture to build, test, attest and rebuild when its base has a security fix, and somebody
  automating work usually needs `git`, `jq` or Python beside grind, so a base of their own. If
  people turn out to need an image with a shell, one Debian-based tag is the answer, for `apt`.
- **Decided against: kaetzli as that image.** grind runs on it unchanged, but it has no package
  manager, `git` or `jq`, and no stable versions. An example of grind on kaetzli belongs in
  kaetzli's `examples/`.
