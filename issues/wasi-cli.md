<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# grind runs in a sandbox that sees only the folders you give it

## Problem

Every `grind` there is to download can read and write whatever the person running it can. Someone
who wants to look into a document they do not trust, or to run `grind` from a service over files
other people upload, has only a container to put around it.

A WebAssembly component gives that without one: a WASI runtime such as Wasmtime shows a program the
folders it is told to and no others.

```sh
wasmtime run --dir . grind.wasm info book.ods
```

Portability is not the reason. The releases already carry native binaries for Linux (static), macOS
and Windows, on x64 and Arm (`release.yml`, `binaries`), and those need no runtime.

### What was measured

On 2026-12-14, at `ae22ed5c`, with Rust 1.100.0, its `wasm32-wasip3` target and Wasmtime 51.0.1 on
x86-64 Linux:

- **`grind-cli` compiles for the target as it is**, all of it, into a component of 37 MB (12 MB with
  gzip). It needs no new dependency, no WIT, no wasi-sdk and no cargo feature.
- **Reading works, and nothing can be saved.** Both causes are in `core/src/atomic.rs`:
  `std::process::id()` in `temp_name` panics, because WASI has no process ids, and
  `set_permissions`, used when a file is replaced, is "Function not implemented".
- **With those two worked around in a copy**, these ran: `info`, `convert`, `lint`, `project`,
  `diff`, `build`, `test`, `init`, `calc` (from stdin too), `user-guide`, `sheet` `new`, `set`,
  `get`, `recalc`, `import` and `spelling`, `text` `import`, `spell`, `export-pdf` and `export-md`.
  The other verbs were not tried.
- **The sandbox holds**: `/etc/passwd` and `../../build.log` could not be read with only `--dir .`
  given.
- **Exit status 3 arrives as 1**, and 4 would too: WASI's `run` returns only success or failure. 2
  arrives when clap exits by itself, through `std::process::exit`.
- **`serve` and `lsp` panic.** Both start threads, which the target refuses. `serve` got that far
  with `-S inherit-network`; without it the port is refused.
- **`init` cannot run git**, and its message for that is "git is not on PATH": no program can be
  started at all.
- **Settings need a folder**: with `--dir home::/home --env HOME=/home` they are kept, and without
  it `settings set locale de-DE` says "no home directory".
- **Speed**: the first start takes about 7 s while Wasmtime compiles the component, and later ones
  0.4 s from its cache. Importing a workbook of 500,000 cells took 2.5 s, where the native binary
  took 1.5 s, and both wrote the same bytes.

## Proposal

The CLI as a WASI component, `grind.wasm`: one more asset on each release, built and tested in CI.
The native binaries and the container images stay as they are.

Decisions:

1. **The sandbox is what it is for**, and the documentation says so first. Someone who only wants
   `grind` on their computer is sent to the native binary.
2. **`wasm32-wasip3` through plain cargo**, with Wasmtime as the runtime it is tested on, pinned to
   a stable release.
3. **The same commands as everywhere.** `serve` and `lsp` stay in `--help` and refuse in one
   sentence that names the native `grind`. No cargo feature (`doc/simplicity.md` rule 3).
4. **What WASI lacks is handled where it is used**: in `core/src/atomic.rs` and at the edges of the
   CLI, nowhere in the document code.

## To do

- [x] `core/src/atomic.rs`: a temporary name without a process id, which `create_new` still keeps
      from overwriting anything, and no permissions copied where there are none. Native saving does
      not change.
- [x] CLI: the statuses `grind --help` documents arrive, by leaving through `std::process::exit`.
- [x] CLI: `serve` and `lsp` refuse, before either opens a port or starts a thread.
- [x] CLI: `init` says that git could not be run, not that it is missing.
- [x] `.cargo/config.toml`: the 8 MB stack for `wasm32-wasip3` that `wasm32-unknown-unknown` has.
- [x] CI: build it, and run it under Wasmtime: `--version`, the exit statuses, `new`, `set` twice on
      one file, both imports, a PDF, the two refusals, and a path outside the folder refused. Then
      the verbs nobody tried, by running `examples/sample-sheet.sh` and `examples/sample-text.sh`
      through it.
- [x] CI: `cargo clippy` for the target.
- [x] Release: `grind.wasm` beside the archives, named as a WASI component, with a `.sha256`, held to
      its version by `.github/scripts/check-version.sh` and attested like the rest.
- [ ] A dry run of the release (`release.yml`, `dry_run`). No release has run since the component
      was added.
- [x] `doc/wasi.md`: what it is for, installing Wasmtime, the folders and settings to grant, what
      does not work and why, building it. A row in `CLAUDE.md`'s table and one in
      `doc/feature-matrix.md`.
- [x] `CHANGELOG.md`; the user guide (via `grind text`).

## Caveats

- **Long chains of formulas crash it sooner than the native binary**
  (`issues/long-formula-chains.md`): between 450 and 1,000 cells on Wasmtime's default stack. The
  linker's 8 MB alone do not help; with `-W max-wasm-stack=8388608` as well, 3,900 cells worked.
  Until that issue is done, `doc/wasi.md` gives the flag.
- A folder is granted with everything in it, for reading and writing. The sandbox protects the rest
  of the disk, not the other documents in that folder.
- A file replaced under WASI cannot keep its permissions, so one that was private may become
  readable by others. `doc/wasi.md` says so.
- Rust expects cooperative threads on this target. Whether `lsp` and `serve` can then work is a
  question for that day; refusing stays right until somebody asks.
- Out of scope: `grind-tui`, a container image with Wasmtime in it, a package registry for
  components, WASI 0.2.
- Writing `.xlsx` and `.docx` is not part of this or of anything else (`doc/not-doing.md` §1).
