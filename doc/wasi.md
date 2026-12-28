<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# grind in a WebAssembly sandbox

Each release carries the `grind` command as a WebAssembly component, `grind-X.Y.Z-wasi.wasm`. A
WASI runtime runs it and shows it the folders you name and nothing else: not your home directory,
not the network, no other program. It is for opening a document you do not trust, or for running
`grind` in a service over files other people upload.

It is not a program by itself, and it is slower than one. To use `grind` on your own documents,
install it for your system instead. Samples that process many documents from strangers, and which
build to use when, are in [`headless.md`](headless.md).

| | Native `grind` | Container image | WASI component |
|---|---|---|---|
| Needs | nothing | Docker or Podman | a WASI 0.3 runtime |
| Sees | everything you can | the folders you mount | the folders you grant |
| Built for | one system each | Linux on x64 and Arm | all of them, one file |
| `serve`, `lsp` | yes | yes | no |

## Run it

Install [Wasmtime](https://wasmtime.dev), version 48 or newer: in 46 and 47 the component crashes.
Every build is tested with 51.0.1. Then take `grind-wasi` from the
[latest release](https://github.com/fwilhe2/grind/releases/latest), a Python script that needs
nothing else, make it executable (`chmod +x grind-wasi`), and in the folder with your documents:

```sh
grind-wasi info book.ods
grind-wasi text import letter.docx letter.fodt
grind-wasi --version v0.9.0 text export-pdf letter.fodt letter.pdf
```

The current folder is what `grind` sees. The script's own options come first, and everything from
the first argument that is not one of them, or after `--`, is for `grind`: `grind-wasi --help` is
the script's help and `grind-wasi -- --help` is `grind`'s. Standard input, output, error and the
exit statuses `grind --help` lists work as they always do; 125 means `grind` was not started, and
134 that a limit stopped it, or that it crashed.

| | |
|---|---|
| `-v HOST[:GUEST]` | grant another folder too, as `/its-name` or as `GUEST` |
| `--no-cwd` | do not grant the current folder |
| `-e NAME[=VALUE]` | pass an environment variable |
| `--timeout SECONDS` | stop a run that computes for longer than this, `0.5` or `60` |
| `--memory MB` | give it no more memory than this, 64 at the least |
| `--home DIR` | keep settings in this folder |
| `--version vX.Y.Z` | this release; `GRIND_WASI_VERSION` says it for every run |
| `--wasm FILE` | a component of your own, with no download |

The first run of a release downloads its component, about 40 MB, into your cache folder
(`~/.cache/grind-wasi`; `~/Library/Caches/grind-wasi` on macOS, `%LOCALAPPDATA%\grind-wasi` on
Windows) and refuses it when it does not match the release's checksum. The latest release is looked
up once a day, and without a network the newest one in the cache runs. Delete the folder to start
again.

The checksum comes from the same place as the component, so it catches a broken download, not a
release somebody tampered with. For that, ask GitHub who built the files:
`gh attestation verify grind-wasi -R fwilhe2/grind`, and the same for the component in the cache.

### With Wasmtime alone

Where there is no Python, download `grind-X.Y.Z-wasi.wasm` from the release and say it all yourself:

```sh
wasmtime run --dir . grind-X.Y.Z-wasi.wasm info book.ods
wasmtime run --dir . grind-X.Y.Z-wasi.wasm text import letter.docx letter.fodt
wasmtime run --dir . grind-X.Y.Z-wasi.wasm text export-pdf letter.fodt letter.pdf
```

What comes before the file's name is for Wasmtime, what comes after it is for `grind`.

The first run takes several seconds while Wasmtime compiles the component. It keeps the result, and
later runs start in well under a second. To keep it yourself, where there is no cache:

```sh
wasmtime compile -o grind.cwasm grind-X.Y.Z-wasi.wasm
wasmtime run --allow-precompiled --dir . grind.cwasm info book.ods
```

Only run a `.cwasm` you made: unlike the `.wasm`, it is machine code that Wasmtime trusts.
`grind-wasi --wasm grind.cwasm` runs one too. It fits the Wasmtime that compiled it, and what it was
compiled for (measured 2026-12-28, Wasmtime 52.0.1):

- **Another computer.** Compiled as above it uses what this processor can do and is refused by an older
  one (`compilation setting "has_avx" is enabled, but not available on the host`). With
  `--target x86_64-unknown-linux-gnu`, or `aarch64-…`, it runs on all of them, a large workbook 4% slower.
- **A time limit** (`--timeout`, or Wasmtime's `-W timeout`) needs `-W epoch-interruption=y` when compiling,
  and a component compiled so runs only with a limit.

### From a registry

The same bytes are on ghcr.io as a Wasm OCI artifact, for tools that fetch components from a
registry: Spin, wasmCloud, containerd's Wasm shim, or [`wkg`](https://github.com/bytecodealliance/wasm-pkg-tools):

```sh
wkg oci pull ghcr.io/fwilhe2/grind-wasi:latest -o grind.wasm
wasmtime run --dir . grind.wasm info book.ods
```

It is not a container image, so `docker pull` does not take it. `latest` is the newest release, a
version such as `0.11.0` stays that release's, and `dev` is the newest build of main. To pin the bytes,
name the digest: `ghcr.io/fwilhe2/grind-wasi@sha256:…`. Who built them:
`gh attestation verify oci://ghcr.io/fwilhe2/grind-wasi:latest -R fwilhe2/grind`.

## What it can reach

Each of these is what Wasmtime is told; `grind-wasi` says the same with the options above, and
grants nothing you did not name: a path in a command does not open its folder.

- **Folders.** `--dir .` grants the folder you are in and everything below it, for reading and
  writing. `--dir ~/Documents::/docs` grants another one under the name `/docs`, which is then what
  you write: `grind … info /docs/book.ods`. Keep that name one level deep; `grind build` does not
  find its data under a deeper one.
- **Not the rest.** A path outside is refused, `../` included. The other documents in a folder you
  granted are not protected from each other, so give an untrusted document a folder of its own.
- **Settings.** Without a home directory there are none, and a command that would save one says so.
  To keep your language, identity and dictionary, grant a folder for them:

  ```sh
  wasmtime run --dir . --dir ~/.config/grind-wasi::/home --env HOME=/home \
      grind-X.Y.Z-wasi.wasm settings set locale de-DE
  ```

- **Environment variables** are passed one by one: `--env GRIND_LOCALE=en-US`, or `--env
  GRIND_LOCALE` for the value it has now. Every setting has one (`doc/settings.md`), so a run can
  be told all it needs without a folder.
- **The network** is not granted, and nothing in `grind` asks for it (`doc/local-only.md`).

## Limits

A document can be made to keep `grind` busy, or to need more memory than the computer has. Neither
option has a default, so a service that opens other people's documents sets both:

```sh
grind-wasi --timeout 60 --memory 1024 text import upload.docx upload.fodt < /dev/null
```

Wasmtime alone takes them as `-W timeout=60s` and `-W max-memory-size=1073741824`, in bytes. Measured
on 2026-12-26 with Wasmtime 51.0.1:

| | Exit status | Standard error |
|---|---|---|
| `--timeout` | 134 | `wasm trap: interrupt` |
| `--memory` | 134 | `memory allocation of … bytes failed` |
| `--memory`, while the file is read in | 3, or 1 for an import | `out of memory` or `not enough memory` |

- **A document is written whole or not at all**: it is written under another name and renamed. A run
  stopped in between can leave that other file, `.….grind-….tmp`, behind.
- **The time is `grind`'s own.** Compiling the component on the first run is not counted. A run that
  waits for standard input is stopped only when the read returns, so close it, as above, or put
  `timeout` (GNU) around the whole command.
- **How much is enough.** An ordinary letter or workbook imports in 32 MB, and exporting the 56 pages
  of the user guide as a PDF takes 64 MB and under a second. A workbook of 500,000 cells takes 192 MB.

## What is different

- **`grind serve` and `grind lsp` refuse**, with exit status 1. Both need threads, which Rust's
  `wasm32-wasip3` target does not have.
- **`grind init` does not set up git**, because a component can start no other program. It says so,
  and prints the one command to run yourself.
- **A file that is saved again gets default permissions.** WASI cannot copy them, so a file only
  you could read may become readable by others on the computer. Keep such files in a folder that is
  closed itself.
- **A PDF uses only the fonts built into `grind`**, because the component cannot see the ones installed
  on the computer. It is the PDF the native binary writes with `--bundled-fonts`, byte for byte. A
  character those fonts lack prints as an empty box.
- **It is slower**: measured on 2026-12-14, importing a workbook of 500,000 cells took 2.5 s, and
  1.5 s with the native binary. Both wrote the same bytes.

## Build it

```sh
rustup target add wasm32-wasip3
cargo build --release --locked --bin grind --target wasm32-wasip3
.github/scripts/wasi-smoke.sh target/wasm32-wasip3/release/grind.wasm
```

Rust 1.100 or newer, and nothing else to compile it: no wasi-sdk, no `cargo-component`, no
interface definitions. The last line needs `wasmtime` on `PATH`. It checks saving, importing, exit
statuses and the refusals, then runs both sample scripts, and CI runs the same on every push
(`artifacts.yml`, `wasi`).

What WASI lacks is handled where it is used, behind `target_os = "wasi"`: the temporary name and
the permissions in `core/src/atomic.rs`, and the two refusals in `cli/src/main.rs`. There is no
cargo feature: the component carries everything the native command does (`doc/simplicity.md`).
