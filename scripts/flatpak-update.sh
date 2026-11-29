#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Install grind's GNOME windows as Flatpaks from the latest GitHub release, or bring them up to
# it — for Fedora Silverblue and any other desktop with Flatpak (doc/flatpak.md).
#
#   scripts/flatpak-update.sh            install or upgrade, once
#   scripts/flatpak-update.sh --timer    the same, and keep them up to date: copies this script
#                                        to ~/.local/bin and runs it daily as a systemd user timer
#   scripts/flatpak-update.sh --remove   uninstall both, and the timer
#
# Without a checkout: curl -fsSL https://raw.githubusercontent.com/fwilhe2/grind/main/scripts/flatpak-update.sh | bash -s -- --timer
#
# Everything is per user: no root, nothing layered onto the OS image. A release's bundles are
# checked against the SHA-256 GitHub records for each file, and against its build attestation
# when the GitHub CLI is installed. A release already installed is not downloaded again.

set -euo pipefail

repo="${GRIND_REPO:-fwilhe2/grind}"
apps=(io.github.fwilhe2.Sheet io.github.fwilhe2.Text)
state="${XDG_STATE_HOME:-$HOME/.local/state}/grind"
installed="$state/flatpak-release"
unit=grind-flatpak-update
units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"

say() { printf 'grind: %s\n' "$*"; }
die() {
    printf 'grind: %s\n' "$*" >&2
    exit 1
}

timer() {
    local bin="$HOME/.local/bin/$unit"
    mkdir -p "$(dirname "$bin")" "$units"
    # The script itself, or — piped from curl — the copy on main.
    if [ -f "${BASH_SOURCE[0]:-}" ]; then
        install -m 755 "${BASH_SOURCE[0]}" "$bin"
    else
        curl -fsSL "https://raw.githubusercontent.com/$repo/main/scripts/flatpak-update.sh" -o "$bin"
        chmod 755 "$bin"
    fi
    cat >"$units/$unit.service" <<EOF
[Unit]
Description=Bring grind's Flatpaks up to its latest release
Wants=network-online.target
After=network-online.target

[Service]
Type=oneshot
ExecStart=$bin
EOF
    cat >"$units/$unit.timer" <<EOF
[Unit]
Description=Check daily for a new release of grind

[Timer]
OnCalendar=daily
RandomizedDelaySec=1h
Persistent=true

[Install]
WantedBy=timers.target
EOF
    systemctl --user daemon-reload
    systemctl --user enable --now "$unit.timer"
    say "checking daily: systemctl --user list-timers $unit.timer; journalctl --user -u $unit"
}

remove() {
    systemctl --user disable --now "$unit.timer" 2>/dev/null || true
    rm -f "$units/$unit.service" "$units/$unit.timer" "$HOME/.local/bin/$unit" "$installed"
    systemctl --user daemon-reload 2>/dev/null || true
    for app in "${apps[@]}"; do
        flatpak uninstall --user --noninteractive "$app" 2>/dev/null || true
    done
    say "removed; your documents and ~/.config/grind are untouched"
}

update() {
    command -v flatpak >/dev/null || die "flatpak is not installed"
    local arch
    arch=$(uname -m)
    [ "$arch" = x86_64 ] || die "the Flatpaks are built for x86_64 only, not $arch"

    # The GNOME runtime the windows run on comes from Flathub.
    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo

    local release
    release=$(curl -fsSL -H 'Accept: application/vnd.github+json' \
        "https://api.github.com/repos/$repo/releases/latest") ||
        die "could not ask GitHub for the latest release"
    # Each wanted bundle as `name url sha256`, and the tag, read with the Python every Fedora has.
    local listing
    listing=$(python3 -c '
import json, sys
release = json.load(sys.stdin)
print(release["tag_name"])
for asset in release["assets"]:
    name = asset["name"]
    if name.endswith("-x86_64.flatpak"):
        digest = (asset.get("digest") or "").removeprefix("sha256:")
        print(name, asset["browser_download_url"], digest or "-")
' <<<"$release")
    local tag
    tag=$(head -n1 <<<"$listing")

    local missing=0
    for app in "${apps[@]}"; do
        flatpak info --user "$app" >/dev/null 2>&1 || missing=1
    done
    if [ "$missing" = 0 ] && [ "$(cat "$installed" 2>/dev/null)" = "$tag" ]; then
        say "up to date: $tag"
        return
    fi

    local dir
    dir=$(mktemp -d)
    trap 'rm -rf "$dir"' RETURN
    for app in "${apps[@]}"; do
        local name="" url="" digest=""
        read -r name url digest < <(grep "^$app-" <<<"$listing") || true
        [ -n "${url:-}" ] || die "$tag has no $app bundle"
        say "downloading $name"
        curl -fsSL "$url" -o "$dir/$name"
        [ "$digest" != - ] || die "GitHub records no checksum for $name; not installing it"
        echo "$digest  $dir/$name" | sha256sum --check --quiet - ||
            die "$name does not match the checksum GitHub records for it"
        if command -v gh >/dev/null; then
            gh attestation verify "$dir/$name" -R "$repo" >/dev/null ||
                die "$name is not attested as built by $repo's release workflow"
        fi
        flatpak install --user --noninteractive --reinstall "$dir/$name"
    done
    mkdir -p "$state"
    echo "$tag" >"$installed"
    say "installed $tag: Sheet and Text are in the application menu"
}

case "${1:-}" in
"") update ;;
--timer)
    update
    timer
    ;;
--remove) remove ;;
*)
    sed -n '6,14p' "$0" >&2
    exit 2
    ;;
esac
