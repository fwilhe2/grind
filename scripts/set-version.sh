#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# scripts/set-version.sh <version> — the suite's version, everywhere it is written:
#
#   * the workspace version every crate inherits, through `cargo set-version` (cargo-edit);
#   * the meta-package's pins in suite/Cargo.toml, which no tool reads from the workspace:
#     the version as artifacts.yml packages it, `-dev` as `~dev` so that it sorts before the
#     release in dpkg and rpm alike, and the release `-1` both packagers append;
#   * the VS Code extension's, the number alone: the Marketplace takes no `-dev`;
#   * the release each GNOME window's AppStream metainfo names, which is the version Flatpak and
#     the software centres show: `-dev` as `~dev`, as the packages have it, and today's date;
#   * Cargo.lock, whose entries for the workspace's own crates carry the version too;
#   * the user guide's `#version` paragraph, through `grind text set`, its table of contents and
#     its Markdown export.
#
# cli/tests/packaging.rs fails when the pins and the workspace disagree, and
# text/tests/exported_docs.rs when the guide does.

set -euo pipefail

version="${1:?usage: scripts/set-version.sh <version>}"
cd "$(dirname "$0")/.."

cargo set-version --workspace "$version"
pinned="${version/-/\~}-1"
sed -i -E \
    -e "s/(grind-[a-z-]+ \(= )[^)]*\)/\1${pinned})/g" \
    -e "s/^(grind-[a-z-]+ = \"= )[^\"]*\"/\1${pinned}\"/" \
    suite/Cargo.toml
# The first "version" in package.json; the package's own two, the first two, in the lock.
number="${version%%-*}"
sed -i -E "0,/^    \"version\": /s/^(    \"version\": \")[^\"]*/\1${number}/" editors/vscode/package.json
sed -i -E "1,/^            \"version\": /s/^((    |            )\"version\": \")[^\"]*/\1${number}/" \
    editors/vscode/package-lock.json
sed -i -E "s/<release version=\"[^\"]*\" date=\"[^\"]*\"/<release version=\"${version/-/\~}\" date=\"$(date -u +%F)\"/" \
    ui_sheet_gtk/data/io.github.fwilhe2.Sheet.metainfo.xml \
    ui_text_gtk/data/io.github.fwilhe2.Text.metainfo.xml
cargo update --workspace
grind() { cargo run -q -p grind-cli -- "$@" > /dev/null; }
grind text set doc/user-guide.fodt '#version' "This guide describes grind ${version}."
grind text contents doc/user-guide.fodt --bundled-fonts
grind text export-md doc/user-guide.fodt --out doc/user-guide.md
