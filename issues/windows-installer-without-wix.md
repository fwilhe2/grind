<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The Windows installer is built with tools whose terms are plain

## Problem

The release builds `grind-X.Y.Z-x86_64.msi` with the WiX Toolset 5.0.2 (`release.yml`, *WiX*;
`packaging/windows/grind.wxs`, `associations.wxs`; `.github/scripts/win-msi.ps1`). WiX began at
Microsoft but is maintained outside it today, and since version 6 its README says that using it
and downloading its releases needs an "Open Source Maintenance Fee", owed for use that generates
revenue (<https://github.com/wixtoolset/wix>, `OSMFEULA.txt`). grind generates none, so the fee
very likely does not apply. Still, a release pipeline should not depend on a reading of an
unusual EULA, and the pin to 5.0.2 only defers the question: 5 gets no fixes, and nobody has
checked whether the same terms already cover 5.0.2 as `dotnet tool install` fetches it today.

What the installer does (`doc/windows-shell.md`, *The installer*):
- it installs per user, with no elevation: the window, `grind` and `grind-tui` into
  `%LOCALAPPDATA%\Programs\Grind`, that folder on `PATH`, a Start menu entry, an entry in
  Installed apps, and the file associations;
- a later package replaces the installed one, and an earlier one is refused;
- the release job checks all of it: install an older build, upgrade, reinstall, refuse the
  downgrade, uninstall without a restart.

The window registers its associations itself (`--register`, `--unregister`, `assoc.rs`). So the
installer's own contribution is `PATH`, the Start menu entry, the Installed apps entry and clean
removal.

## Proposal

Research, then one decision, then the migration.

Candidates, each held against the release job's checks:

- **wixl** (GNOME's msitools, LGPL): builds an MSI from a subset of WiX's XML, on Linux. Check
  per-user installs, `PATH`, shortcuts, major upgrades and the registry values
  `associations.wxs` writes.
- **WiX built from its source**, if the source licence (MS-RL) applies without the binary
  releases' EULA.
- **NSIS or Inno Setup**: an `.exe` installer instead of an MSI.
- **MSIX**: needs a signing certificate.
- **No installer**: a zip, the window's own registration, and possibly a winget manifest.

Decision: **which one**. wixl is the preferred candidate, since it keeps the MSI and most of the
`.wxs` files, and it is tried first; the others are the fallback if it cannot keep what the
release job checks. The reasons are written in `doc/windows-shell.md` and the rejected
candidates in *Caveats* here.

## To do

- [x] Decide, with the user: wixl. The other candidates were not tried.
- [x] wixl builds the package from `grind.wxs` and `associations.wxs` on Linux. What it lacks, and
      the way round each: no `RemoveRegistryKey` (a Registry row named `-` deletes the key tree on
      uninstall), no `RemoveFolder/@Directory` (a component in the folder it removes), no
      `Environment` before msitools 0.106 (the build runs in Fedora 43), and `Permanent` inverted
      in every release so far (`msi-build.sh` picks the value that gives `=-PATH`).
- [x] Migrate: `grind.wxs` in WiX 3's dialect, `assoc.rs`'s test rendering `associations.wxs`
      the same way, `.github/scripts/msi-build.sh`, `win-msi.ps1` checking what it built,
      `release.yml`'s `installer-build` (Linux) and `installer` (Windows) jobs. Install, upgrade,
      refused downgrade and clean uninstall pass under Wine.
- [ ] A release dry run: `installer` green on `windows-latest`.
- [x] `doc/windows-shell.md`. No `CHANGELOG.md` line: the package a person downloads is the same.

## Caveats

- **Changing format breaks the upgrade path.** An `.exe` or MSIX installer does not replace an
  installed MSI by itself. The migration has to say what happens to an existing install, at the
  least: uninstall the old one first, said in the release notes.
- **Code signing** is out of scope here; MSIX would pull it in.
- WiX came in with 10deb7d7 (2026-11-28) without its terms being checked or the user asked. The
  rule since is in `CLAUDE.md`, *Conventions*: a new tool or dependency with terms beyond an
  ordinary open-source licence is the user's call.
- The package is no longer ICE-validated: that was `wix msi validate`, and wixl has no
  validator. The install, upgrade, downgrade and uninstall checks on Windows stay.
