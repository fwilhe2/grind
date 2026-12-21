#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build a shell and run it on the sample document — the "see it working" loop.
#
#   scripts/run.sh sheet-gtk|text-gtk|tui|web|win32 [document]
#   scripts/run.sh serve [directory]
#
# `sheet-gtk` is the spreadsheet's window and `text-gtk` the word processor's — two
# binaries because a `.desktop` file's MimeType= is per application (doc/suite.md).
# `tui` and `web` are one shell each and open whichever document type they are given.
# `win32` is the Windows shell, linked with `cargo xwin` and run under Wine — an
# **inspection aid and never a build path**: the artifact that ships comes off
# `windows-latest` in `artifacts.yml` and nowhere else (doc/windows-shell.md, Verification).
# It earns its place anyway, because every bug W1 had was one glance at this and none
# of them was visible in review — and W5a's three were the same. Since W5a it opens
# either document type, so `scripts/run.sh win32 /tmp/grind-demo/sample.fodt` is the
# text pane; with no document it gets the sample spreadsheet, like the other shells.
#
# With no document it builds one with `examples/sample-sheet.sh` — or `examples/sample-text.sh`
# for the word processor — which uses every feature this build supports, so whatever was
# just changed is on screen somewhere. The
# document goes to $GRIND_DEMO (default /tmp/grind-demo) and is rebuilt every run:
# it is disposable, and a stale one is worse than no demo at all.
#
# The web shell has no filesystem, so its copy is served next to the page and opened
# with `?doc=` — the browser's own way of being told which document to load.
#
# `serve` is the same page with `grind serve` behind it (doc/server.md). With no directory it
# builds a library of demo documents in $GRIND_DEMO/library, a git work tree whose budget
# already has earlier versions. That is rebuilt every run too; to keep what was saved in it,
# pass it: `scripts/run.sh serve /tmp/grind-demo/library`.
#
# In a GitHub codespace (doc/hosting.md) `serve` also tells grind the name GitHub forwards the
# port under, and prints that address. The library is then `grind-documents` beside the checkout,
# made once and kept, a rebuild of the container included.
#
# With $GRIND set `serve` builds nothing: it runs that binary with the page installed beside it.

set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
shell="${1:-sheet-gtk}"
demo="${GRIND_DEMO:-/tmp/grind-demo}"
port="${PORT:-8000}"
# Where cargo puts what it builds — `CARGO_TARGET_DIR` when it is set (as it is in
# `scripts/claude-vm.sh`'s VM), `target/` beside the workspace otherwise.
target_dir="${CARGO_TARGET_DIR:-$root/target}"

# The demo library: both samples, finished examples in a subdirectory, and one document with a past.
build_library() {
    local library="$1" work
    # Only ever what an earlier run made: $GRIND_DEMO may be a directory of somebody's own.
    if [ -e "$library" ] && [ ! -e "$library/.git/grind-demo" ]; then
        echo "$(basename "$0"): $library is not a demo library; not replacing it." >&2
        exit 1
    fi
    rm -rf "$library"
    mkdir -p "$library/examples"
    git init -q "$library"
    touch "$library/.git/grind-demo"
    # `grind serve` commits under this repository's settings: no name of the developer's, and
    # no prompt for a signing key in the middle of a save.
    git -C "$library" config user.name "grind demo"
    git -C "$library" config user.email "demo@localhost"
    git -C "$library" config commit.gpgsign false

    work="$(mktemp -d)"
    GRIND="$grind" "$root/examples/sample-sheet.sh" "$work" >/dev/null
    GRIND="$grind" "$root/examples/sample-text.sh" "$work" >/dev/null
    cp "$work/sample.fods" "$work/sample.fodt" "$library/"
    rm -rf "$work"
    cp "$root/examples/letters/brief-din5008.fodt" "$root/examples/typesetting/satz.fodt" \
        "$root/examples/loc/loc.fods" "$root/examples/tapes/trip.fods" "$library/examples/"
    "$grind" build "$root/examples/timesheet/timesheet.rhai" \
        -o "$library/examples/timesheet.fods" >/dev/null

    local budget="$library/budget.fods"
    "$grind" sheet new "$budget" >/dev/null
    "$grind" sheet set "$budget" A1 Rent >/dev/null
    "$grind" sheet set "$budget" B1 900 >/dev/null
    "$grind" sheet set "$budget" A2 Food >/dev/null
    "$grind" sheet set "$budget" B2 350 >/dev/null
    commit_library "$library" "Add the demo documents"
    "$grind" sheet set "$budget" B1 950 >/dev/null
    commit_library "$library" "The rent went up"
    "$grind" sheet set "$budget" A3 Total >/dev/null
    "$grind" sheet set "$budget" B3 '=SUM([.B1:.B2])' >/dev/null
    commit_library "$library" "Add a total"
}

commit_library() {
    git -C "$1" add -A
    git -C "$1" commit -q -m "$2"
}

if [ "$shell" = serve ]; then
    library="${2:-}"
    flags=(--port "$port")
    page=debug
    grind="${GRIND:-}"
    if [ -z "$grind" ]; then
        cargo build -p grind-cli
        grind="$target_dir/debug/grind"
    fi
    if [ -n "${CODESPACE_NAME:-}" ]; then
        name="$CODESPACE_NAME-$port.${GITHUB_CODESPACES_PORT_FORWARDING_DOMAIN:-app.github.dev}"
        flags+=(--host "$name")
        # 3 MB over the forwarded port rather than 37, for a minute more of building.
        page=release
        library="${library:-$(dirname "$root")/grind-documents}"
        if [ ! -e "$library" ]; then
            # Under its name only when whole: whatever is there is kept.
            build_library "$library.part"
            mv "$library.part" "$library"
        fi
    elif [ -z "$library" ]; then
        library="$demo/library"
        build_library "$library"
    fi
    if [ -z "${GRIND:-}" ]; then
        [ -z "${name:-}" ] || "$root/scripts/wasm-bindgen.sh"
        "$root/ui_web/build.sh" "$page"
        flags+=(--page "$root/ui_web/dist")
    fi
    [ -z "${name:-}" ] || echo "  open https://$name/"
    # The binary itself, so Ctrl+C stops the server and not a cargo in front of it.
    exec "$grind" serve "$library" "${flags[@]}"
fi

document="${2:-}"
if [ -z "$document" ]; then
    cargo build -p grind-cli
    # Quietly: the sample script narrates every feature it uses, which is worth
    # reading when it is the subject and noise when it is the fixture.
    case "$shell" in
        text-gtk)
            GRIND="$target_dir/debug/grind" "$root/examples/sample-text.sh" "$demo" >/dev/null
            document="$demo/sample.fodt"
            ;;
        *)
            GRIND="$target_dir/debug/grind" "$root/examples/sample-sheet.sh" "$demo" >/dev/null
            document="$demo/sample.fods"
            ;;
    esac
fi

case "$shell" in
    sheet-gtk)
        exec cargo run -p grind-sheet-gtk -- "$document"
        ;;
    text-gtk)
        exec cargo run -p grind-text-gtk -- "$document"
        ;;
    tui)
        exec cargo run -p grind-tui -- "$document"
        ;;
    web)
        "$root/ui_web/build.sh" debug
        cp "$document" "$root/ui_web/dist/"
        echo "  http://localhost:$port/?doc=$(basename "$document")"
        exec python3 -m http.server --directory "$root/ui_web/dist" "$port"
        ;;
    win32)
        # Linux only, deliberately: on Windows there is nothing to arrange — `cargo run
        # -p grind-win32 -- <document>` is the whole of it.
        for tool in cargo-xwin wine; do
            if ! command -v "$tool" >/dev/null; then
                echo "$(basename "$0"): $tool is not on PATH." >&2
                echo "  cargo install cargo-xwin      # links a real msvc binary with lld-link;" >&2
                echo "                                # using it accepts Microsoft's CRT/SDK licence" >&2
                echo "  sudo dnf install wine         # runs it" >&2
                exit 1
            fi
        done
        # Wine runs Windows programs of the host's own architecture, so an arm64 Linux host
        # builds for arm64 Windows. `GRIND_WIN32_TARGET` overrides it.
        case "$(uname -m)" in
            aarch64 | arm64) native=aarch64-pc-windows-msvc ;;
            *) native=x86_64-pc-windows-msvc ;;
        esac
        target="${GRIND_WIN32_TARGET:-$native}"
        # `cargo build` cannot link here and `cargo xwin build` can: it supplies Microsoft's
        # own CRT and SDK to `lld-link`. A debug build is fine under Wine *because*
        # `.cargo/config.toml` reserves 8 MB of stack — with the MSVC default of 1 MB it
        # overflowed before `main` did anything (doc/windows-shell.md, W0).
        cargo xwin build -p grind-win32 --target "$target"
        exe="$target_dir/$target/debug/grind-win32.exe"
        # Quiet Wine down: no Mono or Gecko prompt on a fresh prefix, and no debug channel
        # chatter over the top of whatever the shell itself has to say.
        export WINEDLLOVERRIDES="${WINEDLLOVERRIDES:-mscoree,mshtml=}"
        export WINEDEBUG="${WINEDEBUG:--all}"
        # A Unix path is passed through as it is — Wine resolves one, and this avoids
        # `winepath` for a file that is right there.
        exec wine "$exe" "$document"
        ;;
    *)
        echo "usage: $(basename "$0") sheet-gtk|text-gtk|tui|web|win32 [document]" >&2
        echo "       $(basename "$0") serve [directory]" >&2
        exit 2
        ;;
esac
