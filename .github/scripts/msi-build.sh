#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later

# msi-build.sh <X.Y.Z[-dev]> <bin> <out-dir>
#
# The Windows installer, packaging/windows/grind.wxs and associations.wxs, built with wixl
# (GNOME's msitools) around grind-win32.exe, grind.exe and grind-tui.exe in <bin>. Writes
# <out-dir>/grind-<version>-x86_64.msi, and grind-older.msi at 0.0.1 for win-msi.ps1's upgrade
# and downgrade checks. Runs on Linux; win-msi.ps1 installs and checks them on Windows.
set -euo pipefail
cd "$(dirname "$0")/../.."

version=$1 bin=$2 out=$3
number=${version%%-*}
mkdir -p "$out"

build() { # number permanent msi
    wixl -a x64 -D "Version=$1" -D "Bin=$bin" -D "Data=ui_win32/data" -D "Permanent=$2" \
        packaging/windows/grind.wxs packaging/windows/associations.wxs -o "$3"
}

# The PATH entry must go on uninstall: `=-PATH` in the Environment table. Released wixl turns
# Permanent="no" into a permanent entry and "yes" into a removed one (fixed in msitools'
# 28ad4bc5, after 0.106), so take whichever value gives the `-`.
removes_path() { msiinfo export "$1" Environment | grep -q $'\t=-PATH\t'; }

msi=$out/grind-$version-x86_64.msi
permanent=no
build "$number" "$permanent" "$msi"
if ! removes_path "$msi"; then
    permanent=yes
    build "$number" "$permanent" "$msi"
    removes_path "$msi" || { echo "wixl wrote no remove-on-uninstall PATH entry" >&2; exit 1; }
fi
build 0.0.1 "$permanent" "$out/grind-older.msi"

wixl --version
msiinfo export "$msi" Environment | tail -1
