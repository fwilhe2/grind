<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# Run the Windows shell under Wine on arm64 Linux

## Problem

`scripts/run.sh win32` links `grind-win32.exe` for `x86_64-pc-windows-msvc` and runs it under
Wine. Wine is not an emulator: on an arm64 Linux machine (a Linux VM on an Apple Silicon Mac,
a Raspberry Pi, an arm64 laptop) it runs arm64 Windows programs only, so the x86_64 `.exe`
does not start there. That leaves the "look at it under Wine" loop (`doc/windows-shell.md`,
*Driving it on Linux*) available on amd64 hosts only. `doc/claude-vm.md` says the same:
"Wine 10 (amd64 hosts only)".

## Proposal

Build the Windows shell for `aarch64-pc-windows-msvc` on arm64 hosts and run it under the
distribution's native arm64 Wine. No x86 emulation (FEX, box64, Hangover) is involved.

Much of this is in place already:

- `scripts/run.sh` takes the target from `GRIND_WIN32_TARGET`, so the invocation would be
  `GRIND_WIN32_TARGET=aarch64-pc-windows-msvc scripts/run.sh win32`.
- `.cargo/config.toml` has a `[target.aarch64-pc-windows-msvc]` section with the same
  `+crt-static` and 8 MB `/STACK` as the x86_64 one.
- `release.yml` builds `grind` and `grind-tui` for `aarch64-pc-windows-msvc` on
  `windows-11-arm`, so the shared crates compile for that target.
- cargo-xwin can link aarch64 msvc binaries (`xwin` fetches the arm64 CRT and SDK).
- Fedora and Debian package Wine for arm64.

## To do

- [x] `cargo check -p grind-win32 --target aarch64-pc-windows-msvc` and the clippy run: does the
      shell itself compile for arm64 Windows (`windows` crate features, any x86-only code)?
- [x] `cargo xwin build -p grind-win32 --target aarch64-pc-windows-msvc` links, `build.rs`'s
      resource step included (`llvm-windres` with an arm64 target).
- [ ] It starts under arm64 Wine and `--render-to` produces a frame identical to the x86_64
      one's, in both palettes.
- [x] `scripts/run.sh`: default `GRIND_WIN32_TARGET` to the host's architecture
      (`uname -m` → `aarch64-pc-windows-msvc` on `aarch64`), so `scripts/run.sh win32` just works.
- [x] Docs: `doc/windows-shell.md` (*Driving it on Linux*), `doc/claude-vm.md` ("amd64 hosts
      only"), and the target list in `CLAUDE.md` / `doc/rust-idioms.md` if one is kept there.
- [x] Optional: a `cargo check`/clippy line for the arm64 target in `win32.yml`, so it keeps
      compiling.

## Progress

Checked and linted clean for `aarch64-pc-windows-msvc`; links with cargo-xwin from an x86_64 host
(an ARM64 PE). This host has no `llvm-rc`, so the resource step was not attempted here, as for
x64. `artifacts.yml` now builds and checks the arm64 shell on `windows-11-arm` (resource,
manifest, imports, stack, renders) and the release attaches it. Running under arm64 Wine is
`win32.yml`'s dispatch-only `arm64-wine` job on `ubuntu-24.04-arm`. Its last run (48855532988,
2026-12-11) built and linked, created the Wine prefix, and was ended by its five-minute `timeout`
(exit 124) before a frame came back.

## Caveats

- **Page size.** Wine on arm64 needs a 4K-page kernel. Linux VMs on a Mac (UTM, Lima,
  Parallels) normally have one. The Raspberry Pi 5 kernel in Raspberry Pi OS and Asahi Linux
  use 16K pages, and Wine fails there unless the 4K kernel is booted.
- This stays an inspection aid, never a build path, the same as the x86_64 Wine run. Shipping
  an arm64 Windows shell is a separate decision for `artifacts.yml`.

## Outside this repository

`fwilhe2/system-automation`'s `grind_dev` role installs Wine and the Rust targets for this loop.
Today it installs Wine on x86_64 only and adds `x86_64-pc-windows-msvc`. Once this works, it
should add `aarch64-pc-windows-msvc` and install Wine on arm64 too.
