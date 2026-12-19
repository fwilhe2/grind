<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The WASI component is published to ghcr.io

## Problem

The WASI component (`doc/wasi.md`) is only a file attached to each release,
`grind-X.Y.Z-wasi.wasm` (`release.yml`). The tools of the component ecosystem fetch components
from OCI registries by tag or digest: `wkg oci pull`, Spin, wasmCloud, and containerd's Wasm shim.
None of them can reach grind's component. The container images, by contrast, are on
`ghcr.io/fwilhe2/grind` with `dev`, version and `latest` tags and an attestation
(`container.yml`). Main's newest component also has no stable address: it exists only as a
workflow artifact (`artifacts.yml`, `wasi`).

## Proposal

Push the component to `ghcr.io/fwilhe2/grind-wasi` as a Wasm OCI artifact, in the CNCF TAG Runtime
layout (<https://tag-runtime.cncf.io/wgs/wasm/deliverables/wasm-oci-artifact/>): one
`application/wasm` layer, config `application/vnd.wasm.config.v0+json`. It is not a container
image.

```sh
wkg oci pull ghcr.io/fwilhe2/grind-wasi:latest -o grind.wasm
wasmtime run --dir . grind.wasm info book.ods
```

Decisions:

- **The artifact layout, not a `wasi/wasm` container image.** `podman run --platform wasi/wasm`
  needs a crun built with a Wasm handler. Whether that handler runs WASI 0.3 components and turns
  `-v` into a folder the component can see is unmeasured. An image would come only after that is
  measured, as an issue of its own.
- **Its own package name**, `grind-wasi`, rather than another platform in `ghcr.io/fwilhe2/grind`'s
  index. The artifact is a different kind of thing from the Linux images. Mixing it into their
  index would confuse `docker pull` and the size reports in `container.yml`.
- **Tags as the images have them.** `dev` is the newest build of main. A release adds its version
  (`0.8.2`, matching the image tags) and `latest`. The digest is the pin, and the docs name it.
- **The bytes are the release's bytes.** The artifact is the same `grind.wasm` the `wasi` job
  built, tested with `wasi-smoke.sh` and attached to the release. Nothing is rebuilt for the
  registry.
- **The push tool.** `wkg oci push` is pinned like every other tool in CI and installed prebuilt.
  Use `oras` only if `wkg` cannot set the annotations the layout asks for.
- **Where the push lives.** Main's `dev` is pushed from `artifacts.yml`'s `wasi` job, guarded like
  every push (`push` only on `main`). The release tags come from `release.yml`, next to the step
  that names `grind-X.Y.Z-wasi.wasm`, so the version, the file and the tag are set in one place.
  Both use `.github/scripts/retry.sh`.
- **Attested.** `actions/attest-build-provenance` with `push-to-registry`, so that
  `gh attestation verify oci://ghcr.io/fwilhe2/grind-wasi:<version> -R fwilhe2/grind` holds, as
  it does for the images.

## To do

- [ ] Measure: push a test artifact with the pinned `wkg` to a scratch package. Check that
      `wkg oci pull` gets the same bytes back, and note the manifest's media types and annotations
      against the CNCF layout.
- [ ] `artifacts.yml`, `wasi` job: log in to ghcr.io, push `grind-wasi:dev` on main, attest.
- [ ] `release.yml`: push `grind-wasi:<version>` and `:latest` from the release's
      `grind-X.Y.Z-wasi.wasm`, and attest. Run a dry run, which must push nothing.
- [ ] After the first push, make the `grind-wasi` package public and link it to the repository.
      This is a one-time step in the package settings, done by the owner.
- [ ] CI check: pull `grind-wasi:dev` by digest after the push, compare it with the built file
      byte for byte, and run one command from it.
- [ ] `doc/wasi.md`: a "From the registry" part with the two commands above, the tags, pinning by
      digest, and the attestation check. Add a line to `CLAUDE.md`'s CI section on what `dev` and
      `latest` mean for `grind-wasi`.
- [ ] User guide: the WASI section in `doc/user-guide.fodt` through `grind text`, then the
      Markdown export.
- [ ] `CHANGELOG.md`, *Changes*: "The sandboxed command is also published to ghcr.io, for tools
      that fetch WebAssembly components from a registry."

## Caveats

- **R12 is untouched**: publishing is CI's business, and `grind` itself fetches nothing.
- **The run command stays two steps.** No tool found on 2026-12-19 pulls and runs a WASI 0.3
  component with mounts in one command (`issues/wasi-wrapper.md`, Caveats). This issue makes the
  component reachable; it does not make it more convenient to run.
- **The wrapper keeps reading GitHub releases.** `issues/wasi-wrapper.md` downloads with the
  standard library and checks a `.sha256`. Reading a registry would need the OCI distribution API
  and token negotiation, which does not stay small. Switch only if the release files go away.
- **ghcr.io keeps every `dev` push.** Old untagged versions pile up as they do for the images;
  any cleanup should cover both at once.
- **Decided against:** a `wasi/wasm` container image (unmeasured, above); the Wasmer registry
  (its WASI 0.3 component support is unconfirmed); publishing to any registry besides ghcr.io.
