#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2027 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# unversioned.sh <version> <dir> — the installers most people want, copied in <dir> to names with no
# version in them, so that one link fetches the newest release's for good:
#
#   https://github.com/fwilhe2/grind/releases/latest/download/grind-x86_64.msi
#
# Such a link is on other people's pages: a name here is never changed (doc/releasing.md §2).
# scripts/release-notes-test.py tests it.

set -euo pipefail

version="${1:?usage: unversioned.sh <version> <dir>}"
cd "${2:?usage: unversioned.sh <version> <dir>}"

cp "grind-$version-x86_64.msi" grind-x86_64.msi
cp "Grind-$version.pkg" Grind.pkg
for app in sheet text; do
    cp "grind-$app-gtk_$version-1_amd64.deb" "grind-$app-gtk_amd64.deb"
    cp "grind-$app-gtk-$version-1.x86_64.rpm" "grind-$app-gtk.x86_64.rpm"
done
