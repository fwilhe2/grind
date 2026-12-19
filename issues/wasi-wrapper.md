<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Run the WASI component as easily as a container

## Problem

Every release carries `grind` as a WASI component, `grind-X.Y.Z-wasi.wasm` with its `.sha256`
(`release.yml`, the step that renames `grind.wasm`). To use it, a person finds the release, downloads
the file, checks it, and writes the Wasmtime command themselves (`doc/wasi.md`, "Run it"; the user
guide says the same):

```sh
wasmtime run --dir . --dir ~/.config/grind-wasi::/home --env HOME=/home \
    grind-X.Y.Z-wasi.wasm settings set locale de-DE
```

That is several manual steps before the first command, and a version number in every command.
It also means knowing Wasmtime's `HOST::GUEST` syntax, the one-level guest-name limit `grind build`
needs, and the `HOME` trick for settings. The container image takes one line by comparison
(`docker run -v "$PWD:/work" …`), and the sandbox's guarantee is no weaker.

## Proposal

A wrapper, `scripts/grind-wasi`, in Python with the standard library only, that downloads the
component and runs it under the Wasmtime on `PATH`:

```sh
grind-wasi info book.ods                          # latest release, the current folder granted
grind-wasi --version v0.8.1 text export-pdf a.fodt a.pdf
grind-wasi -v ~/Documents:/docs info /docs/book.ods
grind-wasi --home ~/.config/grind-wasi settings set locale de-DE
```

Its own options come before the first argument it does not know, or before `--`. Everything after
that goes to `grind` unchanged. Standard input and output, and the exit status, pass through.

Decisions:

- **Wasmtime is required, not fetched.** The wrapper checks that `wasmtime` is on `PATH` and is 48
  or newer (`doc/wasi.md`: 46 and 47 crash). If it is missing or too old, the wrapper prints how to
  install it and exits. Fetching Wasmtime would add a download per system and architecture, and a
  second thing to trust.
- **Versions.** `--version vX.Y.Z`, or `GRIND_WASI_VERSION`, pins a release; the default is
  `latest`. `latest` is resolved like `action.yml` does it: from the redirect of
  `releases/latest`, with no API, token or rate limit. The resolved tag is remembered for 24 hours.
  When the network is unavailable, the wrapper uses the newest cached version and says so on
  standard error.
- **Download and cache.** Components are stored once per version under the user's cache folder
  (`$XDG_CACHE_HOME/grind-wasi`, `~/Library/Caches/grind-wasi` on macOS and
  `%LOCALAPPDATA%\grind-wasi` on Windows). Each one is checked against the release's `.sha256`
  before first use. A file that fails the check is deleted, never run. Wasmtime's own compilation
  cache does the rest, so the wrapper keeps no `.cwasm`.
- **Mounts.** The current folder is granted as `.` by default, as in `doc/wasi.md`, and `--no-cwd`
  turns that off. `-v HOST[:GUEST]` grants another folder, read-write, under `GUEST` (default: the
  folder's own name under `/`). A guest name deeper than one level is refused with the reason
  (`grind build`). `-e NAME[=VALUE]` passes an environment variable. `--home DIR` grants `DIR` as
  `/home` and sets `HOME`, so settings persist. On Windows a drive letter (`C:\…`) is not read as
  the `:` separator.
- **Nothing is granted implicitly.** The wrapper does not grant the folders of the paths in
  `grind`'s arguments. The sandbox exists to keep an untrusted document away from its neighbours,
  and a wrapper that quietly widened access would undo that.
- **A local build.** `--wasm PATH` runs that file instead of a release, with no download or
  checksum, for development and CI.
- **Shipping.** The script lives in the repository and is attached to every release with a
  `.sha256` and an attestation, next to the component. It is MIT, since it is meant to be copied,
  and is listed on `OURS_OTHERWISE` in `core/tests/third_party.rs` if it counts as shipped.

## To do

- [ ] `scripts/grind-wasi`: option parsing, Wasmtime version check, version resolution with the
      24-hour memory and offline fallback, download and checksum into the cache, mounts, `--home`,
      `-e`, `--wasm`; MIT header; `python3 -I`-safe (no imports from beside the script).
- [ ] Unit tests for the parts that need no network: argument splitting, mount spelling (including
      Windows drive letters), refusing a deep guest name, cache layout, checksum failure.
- [ ] CI: in `artifacts.yml`'s `wasi` job, run a few of `wasi-smoke.sh`'s commands through
      `scripts/grind-wasi --wasm "$WASM"` as well, so the wrapper is tested against each build.
- [ ] `release.yml`: attach `grind-wasi` and its `.sha256`, and include both in the attestation step.
- [ ] `doc/wasi.md`: lead "Run it" with the wrapper and keep the raw Wasmtime commands below it
      for those who want them; describe `-v`, `--home` and the cache.
- [ ] User guide: the WASI section in `doc/user-guide.fodt` through `grind text`, then the Markdown
      export (`CLAUDE.md`, "The README is the author's").
- [ ] `CHANGELOG.md`, *Changes*: one line, e.g. "A small script, attached to every release, downloads
      and runs the sandboxed command, like a container."
- [ ] `reuse lint` passes; `REUSE.toml` or the header covers the MIT licence.

## Caveats

- **R12 is untouched.** The wrapper uses the network to download the component, but `grind` still
  never does. It is in the same position as `action.yml` and the container images: it delivers
  grind and is not part of it. `cli/tests/local_only.rs` does not need to change.
- **Python is a prerequisite.** It is everywhere `grind`'s other scripts already run, but not on a
  stock Windows. There the raw Wasmtime command in `doc/wasi.md` remains the way.
- **Trust.** The checksum comes from the same release as the component, so it guards against a
  broken download, not a compromised release. `gh attestation verify` is the stronger check, and the
  docs should name it. The wrapper does not run it, since that would need `gh` and a network call
  per new version.
- **No existing tool does this** (searched 2026-12-19). `wasmtime run` takes only a local file.
  `wkg oci pull` (wasm-pkg-tools) fetches a component from an OCI registry but does not run it,
  and would need the component published to ghcr.io as well. Podman's `--platform wasi/wasm`
  needs a crun built with a Wasm handler, mostly on Linux, and it is unclear whether `-v` becomes
  a preopened folder or whether it runs WASI 0.3 components. Docker Desktop's Wasm workloads are
  deprecated. Wasmer runs from its own registry, and its WASI 0.3 component support is
  unconfirmed. If one of these later covers pinning, mounts and WASI 0.3, document it instead.
- **Decided against:** fetching Wasmtime; granting the folders of path arguments automatically;
  keeping precompiled `.cwasm` files; a `pull` verb.
