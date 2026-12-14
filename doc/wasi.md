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
install it for your system instead.

| | Native `grind` | Container image | WASI component |
|---|---|---|---|
| Needs | nothing | Docker or Podman | a WASI 0.3 runtime |
| Sees | everything you can | the folders you mount | the folders you grant |
| Built for | one system each | Linux on x64 and Arm | all of them, one file |
| `serve`, `lsp` | yes | yes | no |

## Run it

Install [Wasmtime](https://wasmtime.dev), version 48 or newer: in 46 and 47 the component crashes.
Every build is tested with 51.0.1. Then, in the folder with your documents:

```sh
wasmtime run --dir . grind-X.Y.Z-wasi.wasm info book.ods
wasmtime run --dir . grind-X.Y.Z-wasi.wasm text import letter.docx letter.fodt
wasmtime run --dir . grind-X.Y.Z-wasi.wasm text export-pdf letter.fodt letter.pdf
```

What comes before the file's name is for Wasmtime, what comes after it is for `grind`. Standard
input, output, error and the exit statuses `grind --help` lists work as they always do.

The first run takes several seconds while Wasmtime compiles the component. It keeps the result, and
later runs start in well under a second. To keep it yourself, where there is no cache:

```sh
wasmtime compile -o grind.cwasm grind-X.Y.Z-wasi.wasm
wasmtime run --allow-precompiled --dir . grind.cwasm info book.ods
```

Only run a `.cwasm` you made: unlike the `.wasm`, it is machine code that Wasmtime trusts.

## What it can reach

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

## What is different

- **`grind serve` and `grind lsp` refuse**, with exit status 1. Both need threads, which Rust's
  `wasm32-wasip3` target does not have.
- **`grind init` does not set up git**, because a component can start no other program. It says so,
  and prints the one command to run yourself.
- **A file that is saved again gets default permissions.** WASI cannot copy them, so a file only
  you could read may become readable by others on the computer. Keep such files in a folder that is
  closed itself.
- **A long chain of formulas can end the run.** Recalculating a column of about 500 cells, each
  reading the one below it, overflows Wasmtime's stack. Give it more:

  ```sh
  wasmtime run -W max-wasm-stack=8388608 --dir . grind-X.Y.Z-wasi.wasm sheet recalc book.ods
  ```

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
