#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build the browser shell into ui_web/dist.
#
# Two steps, because the Rust compiler only produces half of what a page needs: a
# `.wasm` module, and then the `wasm-bindgen` CLI to write the JavaScript glue that
# loads it and marshals values across. The CLI's version must match the
# `wasm-bindgen` crate the module was compiled against — a mismatch fails with a
# schema error, which is why this script checks first.
#
#   ui_web/build.sh [debug|release]
#
# Prerequisites (see .github/workflows/artifacts.yml's `wasm` job for the CI equivalent):
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version <the version printed below>

set -euo pipefail

profile="${1:-release}"
root="$(cd "$(dirname "$0")/.." && pwd)"
dist="$root/ui_web/dist"

case "$profile" in
    debug)   cargo_flags=() ;;
    release) cargo_flags=(--release) ;;
    *) echo "usage: $(basename "$0") [debug|release]" >&2; exit 2 ;;
esac

# The version cargo actually resolved, so the check below is never out of date.
# The exact-match pattern is what keeps wasm-bindgen-futures from answering.
wanted="$(grep -A1 '^name = "wasm-bindgen"$' "$root/Cargo.lock" \
    | sed -n 's/^version = "\(.*\)"/\1/p' | head -n1)"

if ! command -v wasm-bindgen >/dev/null 2>&1; then
    echo "wasm-bindgen CLI not found — run: cargo install wasm-bindgen-cli --version $wanted" >&2
    exit 1
fi

have="$(wasm-bindgen --version | awk '{print $2}')"
if [ "$have" != "$wanted" ]; then
    echo "wasm-bindgen CLI is $have but the crate is $wanted; the glue would not load." >&2
    echo "run: cargo install wasm-bindgen-cli --version $wanted" >&2
    exit 1
fi

cargo build -p grind-web -p grind-web-print --target wasm32-unknown-unknown "${cargo_flags[@]}"

# Where cargo put it — `CARGO_TARGET_DIR` when it is set, as it is in `scripts/claude-vm.sh`'s VM.
# Reading `target/` regardless bundled whatever wasm was last built *there*, which in the VM is
# a stale one from the host: the page loaded, every check passed, and none of the change was in it.
target_dir="${CARGO_TARGET_DIR:-$root/target}"

rm -rf "$dist"
mkdir -p "$dist"

wasm-bindgen \
    --target web \
    --no-typescript \
    --out-dir "$dist" \
    --out-name grind_web \
    "$target_dir/wasm32-unknown-unknown/$profile/grind_web.wasm"

# The second module: PDF export and print preview (doc/pdf-export.md), which `index.html` imports
# the first time anything is put on paper.
wasm-bindgen \
    --target web \
    --no-typescript \
    --out-dir "$dist" \
    --out-name grind_web_print \
    "$target_dir/wasm32-unknown-unknown/$profile/grind_web_print.wasm"

# The page is static; it only ever needed the module next to it.
cp "$root/ui_web/index.html" "$root/ui_web/style.css" "$root/ui_web/worker.js" "$dist/"

# The faces a PDF is set in (doc/pdf-export.md), fetched by the page the first time anything is
# exported or previewed rather than carried in the module — `grind_print::fonts::BUNDLED_NAMES`.
mkdir -p "$dist/fonts"
cp "$root"/print/fonts/*.ttf "$dist/fonts/"

# The dictionaries spelling is checked with (doc/spelling.md), fetched one language at a time the
# first time a document in it is open with spelling on — twelve megabytes the page should not
# carry. `grind_web` links `grind-spell` without its bundled lists and asks for these.
mkdir -p "$dist/dictionaries"
cp "$root"/spell/dictionaries/*.aff "$root"/spell/dictionaries/*.dic "$dist/dictionaries/"

# A gzip twin of every text and module file, which `grind serve` sends to a browser that takes
# it: the release module is about a quarter of its size compressed.
if [ "$profile" = release ]; then
    find "$dist" -type f \( -name '*.wasm' -o -name '*.js' -o -name '*.html' -o -name '*.css' \
        -o -name '*.ttf' -o -name '*.aff' -o -name '*.dic' \) -exec gzip -9 -k -n {} +
fi

echo "ui_web/dist is ready — serve it, do not open index.html from disk:"
echo "  python3 -m http.server --directory ui_web/dist 8000"
