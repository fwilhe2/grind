<!--
SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>

SPDX-License-Identifier: CC-BY-4.0
-->

# The GNOME windows as Flatpaks

For a desktop that installs applications as Flatpaks — Fedora Silverblue and the other atomic
desktops, or anyone who prefers them — the two GNOME windows are two Flatpaks,
`io.github.fwilhe2.Sheet` and `io.github.fwilhe2.Text`: the same application ids, desktop
entries, AppStream data and icons the `.deb` and `.rpm` packages install, so nothing about them is
Flatpak-specific but the manifests in `packaging/flatpak/`.

## Installing and staying up to date

The release is the channel: every release attaches both bundles
(`io.github.fwilhe2.Text-X.Y.Z-x86_64.flatpak`), and `scripts/flatpak-update.sh` installs or
upgrades them from the latest one, per user, with no root and nothing layered onto an atomic
desktop's image:

```sh
curl -fsSL https://raw.githubusercontent.com/fwilhe2/grind/main/scripts/flatpak-update.sh | bash -s -- --timer
```

`--timer` also keeps them current: it copies the script to `~/.local/bin/grind-flatpak-update`
and runs it daily from a systemd user timer (`systemctl --user list-timers
grind-flatpak-update.timer`, `journalctl --user -u grind-flatpak-update`), which downloads
nothing while the installed release is the latest. Without it the script runs once; `--remove`
uninstalls both and the timer, and leaves the documents and `~/.config/grind` alone.

A bundle is checked before it is installed: against the SHA-256 GitHub records for the release
file, and — when the GitHub CLI is there — against the release workflow's build attestation
(`gh attestation verify`). The GNOME runtime comes from Flathub, which the script adds as a
user remote if it is missing.

A bundle belongs to no Flatpak repository, so `flatpak update` and GNOME Software do not see a
new release; the timer is what does. Publishing a signed Flatpak repository would hand updates to
them instead, and needs a host for it, which releases alone are not.

## Building one

```sh
flatpak install --user flathub org.flatpak.Builder org.gnome.Sdk//51 org.gnome.Platform//51
flatpak run org.flatpak.Builder --user --install --force-clean build-text \
    packaging/flatpak/io.github.fwilhe2.Text.yml
flatpak run io.github.fwilhe2.Text
```

`bwrap: Can't find source path /run/user/1000/doc/by-app/org.flatpak.Builder` means the document
portal is not mounted where this shell runs — a container, a sandboxed terminal, a session the
portal did not start in. `flatpak run --no-documents-portal org.flatpak.Builder …
--disable-rofiles-fuse` builds without it and without FUSE; the applications themselves want it,
which `systemctl --user restart xdg-document-portal.service` in the desktop session brings back.

A manifest builds the checkout it is in (a `dir` source, `target/` left out), on the GNOME
51 runtime, which carries GTK 4 and libadwaita. `artifacts.yml`'s `flatpak` job builds both with
`flatpak-builder` on the runner, the SDK from Flathub, and keeps each as a bundle; a release attaches them
(`io.github.fwilhe2.Text-X.Y.Z-x86_64.flatpak`), installed with `flatpak install --user <file>`
or the script above. They need nothing beyond the runtime: the dictionaries, the hyphenation
patterns and the fonts are compiled in.

The build installs the Rust `rust-toolchain.toml` names with rustup and lets cargo fetch the crates,
both over the network — `doc/rust-idioms.md` keeps the tree on the newest stable, which the SDK's
`rust-stable` extension trails. Flathub's builders have no network, so publishing there waits for
the extension to catch up and for the crates to be vendored (`flatpak-cargo-generator`).

## The sandbox

| Permission | Why |
|---|---|
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc`, `--device=dri` | A GTK window |
| `--filesystem=home` | A document is opened, kept in the recent files and handed to the other window by its path. A file chooser portal's path is the asking application's alone, and the other window could not open it |
| `--filesystem=xdg-config/grind:create` | The settings and the personal dictionary in `~/.config/grind`, which both windows and the command line share (`grind_core::locale::config_home` reads the host's directory inside a Flatpak) |
| `--talk-name=` the other window | Handing a document over, and asking the word processor for the user guide |

No network: grind talks to no other computer (R12).

## The two windows find each other on the session bus

The spreadsheet hands a text document to the word processor, and asks it for the user guide; the
word processor hands a spreadsheet back. Inside a Flatpak the other window's program is not this
one's to start, so neither starts it: each asks the other's application id on the session bus
through `org.freedesktop.Application` — `Open` with the file, `ActivateAction` with `user-guide`
(`ui_sheet_gtk/src/sibling.rs`). The bus starts the other from its D-Bus service file, which the
Flatpak exports and the packages install in `/usr/share/dbus-1/services/`; a running one opens
the file in a window of its own. Without a service file — a build run from the source tree — the
program is started as before.

The same interface is why a second start with a file, from a file manager or a terminal, opens
it in the running application rather than raising the window it had: the second process forwards
the file and exits.

The machine's fonts are under `/run/host/fonts` in a Flatpak, and the person's under
`/run/host/user-fonts`; the PDF export and the pages look there too (`print/src/fonts.rs`).
