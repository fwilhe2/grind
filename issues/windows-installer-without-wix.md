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

- [ ] Facts: the terms that apply to WiX 5.0.2 as fetched from NuGet, and to 6 and 7, quoted with
      links, in `doc/windows-shell.md` or `doc/third-party.md`.
- [ ] wixl first: build the package from `grind.wxs` and `associations.wxs` on Linux, and note
      every element it does not support.
- [ ] Each candidate tried far enough to fill one table: per-user install, `PATH`, Start menu,
      Installed apps, associations, upgrade, downgrade refused, clean uninstall, builds on Linux
      or Windows, licence.
- [ ] Decide, with the user.
- [ ] Migrate: the package definition, `assoc.rs`'s test that renders `associations.wxs`,
      `win-msi.ps1` and its checks, `release.yml` and a release dry run, `cli/tests/packaging.rs`
      if it names the MSI.
- [ ] `doc/windows-shell.md`, the user guide's install section (via `grind text`),
      `CHANGELOG.md` if what a person downloads or how it upgrades changes.

## Caveats

- **Changing format breaks the upgrade path.** An `.exe` or MSIX installer does not replace an
  installed MSI by itself. The migration has to say what happens to an existing install, at the
  least: uninstall the old one first, said in the release notes.
- **Code signing** is out of scope here; MSIX would pull it in.
- WiX came in with 10deb7d7 (2026-11-28) without its terms being checked or the user asked. The
  rule since is in `CLAUDE.md`, *Conventions*: a new tool or dependency with terms beyond an
  ordinary open-source licence is the user's call.
- Staying on WiX 5 remains possible if the facts show its terms are the old ones. Then this
  issue ends with that written down.
