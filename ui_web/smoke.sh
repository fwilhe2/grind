#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Run the browser-boundary smoke test (ui_web/smoke.js), then the built page with nothing but its
# files behind it (ui_web/smoke-static.js) and with a real `grind serve` (ui_web/smoke-server.js),
# and two pages in one document of it (ui_web/smoke-merge.js).
#
# Builds the module for node rather than the web — the same `.wasm`, different glue
# — and drives it against index.html in jsdom. No browser involved, so this runs
# anywhere, which is what makes it usable as a CI gate.
#
#   ui_web/smoke.sh [debug|release]

set -euo pipefail

profile="${1:-release}"
root="$(cd "$(dirname "$0")/.." && pwd)"
work="$root/ui_web/.smoke"
# `CARGO_TARGET_DIR` when it is set, for `build.sh`'s reason: a smoke test of a stale module
# passes and proves nothing.
module="${CARGO_TARGET_DIR:-$root/target}/wasm32-unknown-unknown/$profile/grind_web.wasm"

if [ ! -f "$module" ]; then
    echo "missing $module — run: ui_web/build.sh $profile" >&2
    exit 1
fi

mkdir -p "$work"
wasm-bindgen --target nodejs --no-typescript --out-dir "$work" --out-name grind_web "$module"
# The second module, PDF export and print preview (doc/pdf-export.md), checked on its own below.
wasm-bindgen --target nodejs --no-typescript --out-dir "$work" --out-name grind_web_print \
    "$(dirname "$module")/grind_web_print.wasm"

# Pinned, and installed next to the shell rather than in the repo root: this is
# test scaffolding, not something the app ships.
if [ ! -d "$root/ui_web/node_modules/jsdom" ]; then
    npm install --silent --no-save --no-fund --no-audit --prefix "$root/ui_web" jsdom@24
fi

node "$root/ui_web/smoke.js"
# The page in a frame with `?doc=`, as an embedding page opens it: once arriving, once not.
node "$root/ui_web/smoke-embed.js" opens
node "$root/ui_web/smoke-embed.js" fails
# In the browser's language, and in the one the settings name.
node "$root/ui_web/smoke-german.js" browser
node "$root/ui_web/smoke-german.js" setting

# What is shipped, over HTTP from a server that has nothing but the files: the page must never
# need the one below. container.yml runs the same check against the grind-web-static image.
if [ ! -f "$root/ui_web/dist/index.html" ]; then
    echo "missing ui_web/dist — run: ui_web/build.sh $profile" >&2
    exit 1
fi
node "$root/ui_web/smoke-static.js" "$root/ui_web/dist"

# The same page with `grind serve` behind it (doc/server.md), over a git repository so its
# history is exercised too. `--user-header` because smoke-server.js is also the proxy with the login.
cargo build -q -p grind-cli
grind="${CARGO_TARGET_DIR:-$root/target}/debug/grind"
# The page talks only to a server of its own commit. A debug build's stamp can lag `HEAD`
# (core/build.rs), so two builds made at different commits disagree here, not in the page.
commit="$("$grind" --version | sed -n 's/^commit: \([0-9a-f]*\).*/\1/p')"
if ! grep -qa "$commit" "$module"; then
    echo "the page and grind carry different commits; run: touch core/build.rs && ui_web/build.sh $profile" >&2
    exit 1
fi
store="$(mktemp -d)"
log="$store.log"
trap 'kill "${server:-0}" 2>/dev/null; rm -rf "$store" "$log"' EXIT
git -C "$store" init -q
git -C "$store" config user.name Smoke
git -C "$store" config user.email smoke@example.invalid
git -C "$store" config commit.gpgsign false
cp "$root/sheet/tests/data/kb/minimal-with-styles.fods" "$store/budget.fods"
git -C "$store" add budget.fods
git -C "$store" commit -q -m "Add budget.fods"
"$grind" serve "$store" --port 0 --user-header Remote-User 2>"$log" &
server=$!
for _ in $(seq 100); do
    port="$(sed -n 's|.*http://127.0.0.1:\([0-9]*\)/.*|\1|p' "$log")"
    [ -n "$port" ] && break
    sleep 0.1
done
if [ -z "$port" ]; then
    cat "$log" >&2
    exit 1
fi
export GRIND_SMOKE_PORT="$port" GRIND_SMOKE_DIR="$store"
node "$root/ui_web/smoke-link.js" opens
node "$root/ui_web/smoke-link.js" gone
node "$root/ui_web/smoke-server.js"
node "$root/ui_web/smoke-merge.js"
