<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# One command starts a fresh Windows with grind in it

## Problem

The Windows program is developed on Linux and looked at under Wine (`scripts/run.sh win32`) or in CI, where
`win32-drive.sh` plays scripts into its window. Nobody can sit down in front of it on a real Windows without
installing one by hand, which is half an hour of clicking, and a Windows that has been used once no longer shows
what somebody meets who installs grind for the first time.

One check already waits for this: File ▸ Open with a small and a large file, in
`issues/checks-only-the-owner-can-do.md`.

## Proposal

`scripts/windows-vm.sh`, with its answer file and logon script in `scripts/windows-vm/`:

```sh
scripts/windows-vm.sh install Win10.iso              # once, with nobody clicking
scripts/windows-vm.sh start                          # a clean Windows with the newest release
scripts/windows-vm.sh start path/to/grind-win32.exe  # the same with a build of one's own, or an .msi
scripts/windows-vm.sh remove                         # the base image and everything made from it
```

Decisions:

- **A base image once, a copy of it each time.** `install` lets Windows install itself from an `autounattend.xml` on
  a second CD and shuts it down. `start` makes a qcow2 overlay on that image, which takes no time and little room.
  The base is never started again itself.
- **Thrown away.** Shutting the machine down deletes the overlay, so every start is a first start.
- **grind comes on a CD made at each start**, so that a new build never needs a new Windows. At logon a script from
  the base installs what is on it and puts a few documents from `examples/` on the desktop. grind is not started.
- **Installed as a person would have it.** A release is its `.msi`. An `.exe` is copied into place and
  run once with `--register`, so that a double-click opens its files (`doc/windows-shell.md`, "The window registers
  itself").
- **The user's own libvirt session** (`qemu:///session`), where Boxes looks: no root, no system network. The script
  touches only machines with its own name.
- **Only devices Windows 10 has drivers for** (a SATA disk, an e1000e network card), slower than virtio but with no
  driver CD to download.
- **Windows 10.** Its ISO is the user's; neither it nor the image goes into the repository or anywhere else.
- **The licence is the user's to accept.** An unattended installation accepts Microsoft's terms for whoever starts it,
  so `install` says so and asks first. It takes no product key, and Windows runs unactivated.

What it needs is in Fedora: libvirt, QEMU and `genisoimage`. The script names what is missing, as `scripts/run.sh` does.

## To do

- [ ] The answer file: Windows 10 22H2 installs from the ISO to a desktop with a local account that logs on by itself,
      with no question asked. Note how long it takes and how large the image is.
- [ ] `install`, with the question about the licence, and `remove`.
- [ ] `start` with the newest release's `.msi`, an `.msi` or an `.exe`, and the samples on the desktop.
- [ ] See whether Boxes shows a machine that exists only while it runs, and what it does when that is shut down. If
      it does not work, `start` opens a window of its own.
- [ ] `doc/windows-shell.md`: a short section, with the time and the size measured.
- [ ] The File ▸ Open check of `issues/checks-only-the-owner-can-do.md`, done in it.

## Caveats

- **The answer file depends on the ISO**: its language and the edition's name have to match. The first is
  a 22H2 in English (International); another one may need a line changed.
- **Unactivated**, Windows shows a watermark and refuses to change the wallpaper and colours in Settings. Whether dark
  mode, which grind follows, can still be switched on has to be seen.
- **Memory**: 4 GB for the machine, on a laptop with 16.
- **`start` without a file downloads the newest release** from GitHub, with `gh`. The script does that; grind itself still talks
  to no other computer (R12).
- **Out of scope**: Windows 11, whose TPM and Secure Boot can be emulated and which can follow; arm64; clicking through
  grind by script, which `win32-drive.sh` does; running in CI; and getting files back out of the machine.
- **No line in `CHANGELOG.md` or the user guide**: this is for working on grind.
